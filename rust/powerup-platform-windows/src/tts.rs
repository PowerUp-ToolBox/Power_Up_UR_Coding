//! Text to speech on Windows (#170, DESIGN v2.36): System.Speech (SAPI)
//! through PowerShell, one process per utterance, so stopping mid-sentence
//! is ending that process.
//!
//! The PowerShell script is a constant, sent as `-EncodedCommand`; the
//! text goes in on stdin and the voice, rate and speaker through the
//! environment, so nothing a person said is ever quoted onto a command
//! line. The host itself is portable ([`ProcessSynthesizer`]): the test
//! drives it with a fake speaker on every OS.
//!
//! The Output slot's speaker (#276, DESIGN v2.66 B): System.Speech can't
//! pick a device, so a routed utterance uses SAPI's COM voice
//! (`SAPI.SpVoice`), whose `GetAudioOutputs()` tokens are the speakers
//! and whose token ids are the uids. With no speaker set, the
//! System.Speech path runs exactly as before.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use powerup_core::platform::speaking::sapi_rate;
use powerup_core::platform::{
    AudioDevice, PlatformError, PlatformResult, SpeechSynthesizer, Voice,
};

/// Speaks the text from stdin in `$env:POWERUP_TTS_VOICE` at
/// `$env:POWERUP_TTS_RATE`. With `$env:POWERUP_TTS_OUTPUT` set it uses
/// SAPI's COM voice on that output token (a gone token keeps the default
/// output; the voice is matched by name in a loop, never through a query
/// string; flag 16, SVSFIsNotXML, so a reply starting with `<` is never
/// read as SAPI XML). Without it, System.Speech on the default output.
pub const SPEAK_SCRIPT: &str = "$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.Encoding]::UTF8
if ($env:POWERUP_TTS_OUTPUT) {
$v = New-Object -ComObject SAPI.SpVoice
if ($env:POWERUP_TTS_VOICE) { try { $all = $v.GetVoices(); for ($i = 0; $i -lt $all.Count; $i++) { $t = $all.Item($i); if ($t.GetAttribute('Name') -eq $env:POWERUP_TTS_VOICE) { $v.Voice = $t; break } } } catch { } }
try { $all = $v.GetAudioOutputs(); for ($i = 0; $i -lt $all.Count; $i++) { $t = $all.Item($i); if ($t.Id -eq $env:POWERUP_TTS_OUTPUT) { $v.AudioOutput = $t; break } } } catch { }
$v.Rate = [int]$env:POWERUP_TTS_RATE
[void]$v.Speak([Console]::In.ReadToEnd(), 16)
exit
}
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
if ($env:POWERUP_TTS_VOICE) { try { $s.SelectVoice($env:POWERUP_TTS_VOICE) } catch { } }
$s.Rate = [int]$env:POWERUP_TTS_RATE
$s.SetOutputToDefaultAudioDevice()
$s.Speak([Console]::In.ReadToEnd())
";

/// Lists the enabled voices, one `name<TAB>culture` line each.
pub const VOICES_SCRIPT: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object { $_.VoiceInfo.Name + \"`t\" + $_.VoiceInfo.Culture.Name }
";

/// Lists SAPI's audio outputs, one `id<TAB>default<TAB>description` line
/// each; `default` is 1 for the token a new voice reports before anything
/// is set (the system default), else 0.
pub const OUTPUTS_SCRIPT: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
$v = New-Object -ComObject SAPI.SpVoice
$default = try { $v.AudioOutput.Id } catch { '' }
$all = $v.GetAudioOutputs()
for ($i = 0; $i -lt $all.Count; $i++) { $t = $all.Item($i); $d = if ($t.Id -eq $default) { '1' } else { '0' }; $t.Id + \"`t\" + $d + \"`t\" + $t.GetDescription() }
";

/// PowerShell's `-EncodedCommand` form of a script: UTF-16LE, base64.
pub fn encoded_command(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                encoded.push(char::from(
                    ALPHABET[(triple >> (18 - 6 * index) & 0x3F) as usize],
                ));
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}

/// The `name<TAB>culture` lines as voices; the name is the id SAPI selects
/// by.
pub fn parse_voices(listing: &str) -> Vec<Voice> {
    listing
        .lines()
        .filter_map(|line| {
            let (name, culture) = line.trim_end_matches('\r').split_once('\t')?;
            let name = name.trim();
            (!name.is_empty()).then(|| Voice {
                id: name.to_owned(),
                name: name.to_owned(),
                language: culture.trim().to_owned(),
            })
        })
        .collect()
}

/// The `id<TAB>default<TAB>description` lines as speakers; the id is the
/// SAPI token id the speak script routes by. A line without an id or
/// without its three columns is left out.
pub fn parse_outputs(listing: &str) -> Vec<AudioDevice> {
    listing
        .lines()
        .filter_map(|line| {
            let mut columns = line.trim_end_matches('\r').splitn(3, '\t');
            let uid = columns.next()?.trim();
            let is_default = columns.next()?.trim() == "1";
            let name = columns.next()?.trim();
            (!uid.is_empty()).then(|| AudioDevice {
                uid: uid.to_owned(),
                name: if name.is_empty() { uid } else { name }.to_owned(),
                is_default,
            })
        })
        .collect()
}

/// A synthesizer that speaks by running a program: the text on stdin, the
/// voice in `POWERUP_TTS_VOICE`, SAPI's rate in `POWERUP_TTS_RATE` and the
/// speaker in `POWERUP_TTS_OUTPUT` (empty: the default).
pub struct ProcessSynthesizer {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// The program and arguments that print the voice list, if any.
    pub voices_command: Option<(PathBuf, Vec<String>)>,
    /// The program and arguments that print the speakers, if any
    /// ([`parse_outputs`]'s lines).
    pub outputs_command: Option<(PathBuf, Vec<String>)>,
    /// The speaker the next utterance goes to; `None`: the default.
    output: Option<String>,
    /// What is being said now; a Mutex so `is_speaking` can reap it.
    speaking: Mutex<Option<Child>>,
}

impl ProcessSynthesizer {
    pub fn new(
        program: PathBuf,
        arguments: Vec<String>,
        voices_command: Option<(PathBuf, Vec<String>)>,
    ) -> Self {
        ProcessSynthesizer {
            program,
            arguments,
            voices_command,
            outputs_command: None,
            output: None,
            speaking: Mutex::new(None),
        }
    }

    /// The same synthesizer, listing its speakers with this program.
    pub fn with_outputs_command(mut self, command: Option<(PathBuf, Vec<String>)>) -> Self {
        self.outputs_command = command;
        self
    }

    /// Windows: PowerShell and System.Speech.
    pub fn windows() -> Self {
        let powershell = PathBuf::from("powershell");
        let base = |script: &str| {
            vec![
                String::from("-NoProfile"),
                String::from("-NonInteractive"),
                String::from("-ExecutionPolicy"),
                String::from("Bypass"),
                String::from("-EncodedCommand"),
                encoded_command(script),
            ]
        };
        Self::new(
            powershell.clone(),
            base(SPEAK_SCRIPT),
            Some((powershell.clone(), base(VOICES_SCRIPT))),
        )
        .with_outputs_command(Some((powershell, base(OUTPUTS_SCRIPT))))
    }
}

impl Default for ProcessSynthesizer {
    fn default() -> Self {
        Self::windows()
    }
}

fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

impl SpeechSynthesizer for ProcessSynthesizer {
    fn voices(&self) -> Vec<Voice> {
        let Some((program, arguments)) = &self.voices_command else {
            return Vec::new();
        };
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        no_window(&mut command);
        command
            .output()
            .map(|output| parse_voices(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default()
    }

    /// Stops what is being said, then says `text`; returns at once.
    fn speak(&mut self, text: &str, voice: Option<&str>, rate: f64) -> PlatformResult<()> {
        self.stop();
        if text.trim().is_empty() {
            return Ok(());
        }
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .env("POWERUP_TTS_VOICE", voice.unwrap_or_default())
            .env("POWERUP_TTS_RATE", sapi_rate(rate).to_string())
            .env(
                "POWERUP_TTS_OUTPUT",
                self.output.as_deref().unwrap_or_default(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        no_window(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| PlatformError::Failed(format!("Couldn't start the voice: {error}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        if let Ok(mut speaking) = self.speaking.lock() {
            *speaking = Some(child);
        }
        Ok(())
    }

    fn stop(&mut self) {
        let child = self
            .speaking
            .lock()
            .ok()
            .and_then(|mut speaking| speaking.take());
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn is_speaking(&self) -> bool {
        let Ok(mut speaking) = self.speaking.lock() else {
            return false;
        };
        match speaking.as_mut().map(Child::try_wait) {
            Some(Ok(None)) => true,
            Some(_) => {
                *speaking = None;
                false
            }
            None => false,
        }
    }

    /// SAPI's audio outputs. With no outputs command the list is empty
    /// (the default only); a lister that can't run or fails is an error.
    fn outputs(&self) -> PlatformResult<Vec<AudioDevice>> {
        let Some((program, arguments)) = &self.outputs_command else {
            return Ok(Vec::new());
        };
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        no_window(&mut command);
        let output = command.output().map_err(|error| {
            PlatformError::Failed(format!("Couldn't list the speakers: {error}"))
        })?;
        if !output.status.success() {
            return Err(PlatformError::Failed(String::from(
                "Couldn't list the speakers",
            )));
        }
        Ok(parse_outputs(&String::from_utf8_lossy(&output.stdout)))
    }

    /// The next utterance goes to this SAPI token id; the speak script
    /// keeps the default when the token is gone.
    fn set_output(&mut self, uid: Option<&str>) {
        self.output = uid
            .map(str::trim)
            .filter(|uid| !uid.is_empty())
            .map(str::to_owned);
    }
}

impl Drop for ProcessSynthesizer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_encoded_command_is_utf16_base64() {
        // PowerShell's own example: "dir" → "ZABpAHIA".
        assert_eq!(encoded_command("dir"), "ZABpAHIA");
        assert_eq!(encoded_command(""), "");
        assert_eq!(encoded_command("é"), "6QA=");
    }

    #[test]
    fn voices_are_read_from_the_listing() {
        let voices = parse_voices(
            "Microsoft Zira Desktop\ten-US\r\nMicrosoft Huihui Desktop\tzh-CN\r\n\r\nbroken line\n",
        );
        assert_eq!(voices.len(), 2);
        assert_eq!(voices[1].id, "Microsoft Huihui Desktop");
        assert_eq!(voices[1].language, "zh-CN");
    }

    #[test]
    fn outputs_are_read_from_the_listing() {
        let outputs = parse_outputs(
            "HKLM\\Speech\\AudioOutput\\{0.0.0.1}\t0\tHeadset (USB Audio)\r\nHKLM\\Speech\\AudioOutput\\{0.0.0.2}\t1\tSpeakers (Realtek)\twith a tab\r\n\r\nbroken line\nonly\t1\n\t1\tno id\nbare\t0\t\n",
        );
        assert_eq!(
            outputs,
            [
                AudioDevice {
                    uid: String::from("HKLM\\Speech\\AudioOutput\\{0.0.0.1}"),
                    name: String::from("Headset (USB Audio)"),
                    is_default: false,
                },
                AudioDevice {
                    uid: String::from("HKLM\\Speech\\AudioOutput\\{0.0.0.2}"),
                    name: String::from("Speakers (Realtek)\twith a tab"),
                    is_default: true,
                },
                AudioDevice {
                    uid: String::from("bare"),
                    name: String::from("bare"),
                    is_default: false,
                },
            ]
        );
        assert!(parse_outputs("").is_empty());
    }

    /// The scripts' decoded form, as PowerShell reads `-EncodedCommand`.
    fn decoded(encoded: &str) -> String {
        const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = 0u32;
        let mut count = 0;
        let mut bytes = Vec::new();
        for c in encoded.chars().filter(|c| *c != '=') {
            let value = ALPHABET.find(c).unwrap_or_default() as u32;
            bits = (bits << 6) | value;
            count += 6;
            if count >= 8 {
                count -= 8;
                bytes.push((bits >> count) as u8);
            }
        }
        let units: Vec<u16> = bytes
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    }

    #[test]
    fn the_scripts_round_trip_and_the_routed_branch_reads_no_xml() {
        for script in [SPEAK_SCRIPT, VOICES_SCRIPT, OUTPUTS_SCRIPT] {
            assert_eq!(decoded(&encoded_command(script)), script);
        }
        let windows = ProcessSynthesizer::windows();
        let outputs = windows
            .outputs_command
            .as_ref()
            .map(|(_, arguments)| arguments.last().cloned().unwrap_or_default());
        assert_eq!(outputs, Some(encoded_command(OUTPUTS_SCRIPT)));

        // The routed branch: SpVoice, the token matched by id from the
        // environment, the voice by name in a loop, Speak flag 16.
        assert!(SPEAK_SCRIPT.contains("if ($env:POWERUP_TTS_OUTPUT) {"));
        assert!(SPEAK_SCRIPT.contains("$t.Id -eq $env:POWERUP_TTS_OUTPUT"));
        assert!(SPEAK_SCRIPT.contains("$t.GetAttribute('Name') -eq $env:POWERUP_TTS_VOICE"));
        assert!(SPEAK_SCRIPT.contains("$v.Speak([Console]::In.ReadToEnd(), 16)"));
        assert!(
            !SPEAK_SCRIPT.contains("GetVoices(\""),
            "no voice query string"
        );
        // Without a speaker: System.Speech on the default output, as before.
        let (routed, plain) = SPEAK_SCRIPT.split_once("exit\n}\n").unwrap_or_default();
        assert!(routed.contains("SAPI.SpVoice"));
        assert_eq!(
            plain,
            "Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
if ($env:POWERUP_TTS_VOICE) { try { $s.SelectVoice($env:POWERUP_TTS_VOICE) } catch { } }
$s.Rate = [int]$env:POWERUP_TTS_RATE
$s.SetOutputToDefaultAudioDevice()
$s.Speak([Console]::In.ReadToEnd())
"
        );
    }
}

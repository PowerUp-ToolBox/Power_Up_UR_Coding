//! Text to speech on Windows (#170, DESIGN v2.36): System.Speech (SAPI)
//! through PowerShell, one process per utterance, so stopping mid-sentence
//! is ending that process.
//!
//! The PowerShell script is a constant, sent as `-EncodedCommand`; the
//! text goes in on stdin and the voice and rate through the environment,
//! so nothing a person said is ever quoted onto a command line. The host
//! itself is portable ([`ProcessSynthesizer`]): the test drives it with a
//! fake speaker on every OS.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use powerup_core::platform::speaking::sapi_rate;
use powerup_core::platform::{PlatformError, PlatformResult, SpeechSynthesizer, Voice};

/// Speaks the text from stdin in `$env:POWERUP_TTS_VOICE` at
/// `$env:POWERUP_TTS_RATE` on the default output.
pub const SPEAK_SCRIPT: &str = "$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.Encoding]::UTF8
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

/// A synthesizer that speaks by running a program: the text on stdin, the
/// voice in `POWERUP_TTS_VOICE` and SAPI's rate in `POWERUP_TTS_RATE`.
pub struct ProcessSynthesizer {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// The program and arguments that print the voice list, if any.
    pub voices_command: Option<(PathBuf, Vec<String>)>,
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
            speaking: Mutex::new(None),
        }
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
            Some((powershell, base(VOICES_SCRIPT))),
        )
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
}

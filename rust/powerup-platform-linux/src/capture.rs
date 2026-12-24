//! Microphone capture on Linux (#181, DESIGN v2.47): 16-bit mono at the
//! asked rate from the Input slot's source, through the first recorder the
//! system has: PulseAudio's `parecord` (PipeWire answers it too), then
//! PipeWire's `pw-record`, then ALSA's `arecord`. One process per capture,
//! raw samples on its stdout, so nothing is linked and stopping is a kill.
//! The sources come from `pactl`; a source's uid is its Pulse name.
//!
//! The command lines, the source list and the sample conversion are pure
//! and tested on every OS; the programs are injectable, so the Linux CI
//! runner records from a scripted recorder.
//!
//! Settings → Devices' input level meter ([`LinuxInputMeter`], DESIGN
//! v2.53) runs the same recorder, but keeps only the loudest RMS level of
//! what it reads and drops the bytes.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use powerup_core::platform::voice::{rms, CAPTURE_RATE};
use powerup_core::platform::{AudioDevice, AudioInput, InputMeter, PlatformError, PlatformResult};

/// The recorders PowerUp knows, in the order it prefers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorder {
    Parecord,
    PwRecord,
    Arecord,
}

impl Recorder {
    pub const ALL: [Recorder; 3] = [Recorder::Parecord, Recorder::PwRecord, Recorder::Arecord];

    pub fn program(self) -> &'static str {
        match self {
            Recorder::Parecord => "parecord",
            Recorder::PwRecord => "pw-record",
            Recorder::Arecord => "arecord",
        }
    }

    /// The arguments for 16-bit little-endian mono at `rate` to stdout,
    /// from `device` or the default source.
    pub fn arguments(self, device: Option<&str>, rate: u32) -> Vec<String> {
        let mut arguments: Vec<String> = match self {
            Recorder::Parecord => vec![
                String::from("--raw"),
                String::from("--format=s16le"),
                format!("--rate={rate}"),
                String::from("--channels=1"),
            ],
            Recorder::PwRecord => vec![
                String::from("--rate"),
                rate.to_string(),
                String::from("--channels"),
                String::from("1"),
                String::from("--format"),
                String::from("s16"),
            ],
            Recorder::Arecord => vec![
                String::from("-q"),
                String::from("-t"),
                String::from("raw"),
                String::from("-f"),
                String::from("S16_LE"),
                String::from("-r"),
                rate.to_string(),
                String::from("-c"),
                String::from("1"),
            ],
        };
        if let Some(device) = device.filter(|device| !device.is_empty()) {
            match self {
                Recorder::Parecord => arguments.push(format!("--device={device}")),
                Recorder::PwRecord => {
                    arguments.extend([String::from("--target"), device.to_owned()])
                }
                Recorder::Arecord => arguments.extend([String::from("-D"), device.to_owned()]),
            }
        }
        if self == Recorder::PwRecord {
            arguments.push(String::from("-"));
        }
        arguments
    }
}

/// 16-bit little-endian samples as -1…1; an odd last byte is dropped.
pub fn samples_from_s16le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
        .collect()
}

/// The capture sources in `pactl list sources` (the long listing), with
/// the default one marked; monitors of outputs are left out.
pub fn parse_sources(listing: &str, default: &str) -> Vec<AudioDevice> {
    parse_pactl_blocks(listing, "Source #", default)
}

/// The speakers in `pactl list sinks` (the long listing), with the default
/// one marked (DESIGN v2.66 C); a sink's uid is its Pulse name, which
/// speech-dispatcher's `PULSE_SINK` takes.
pub fn parse_sinks(listing: &str, default: &str) -> Vec<AudioDevice> {
    parse_pactl_blocks(listing, "Sink #", default)
}

/// One device for each `<header>N` block's `Name:` and `Description:`;
/// a `.monitor` name and anything before the first header are left out.
fn parse_pactl_blocks(listing: &str, header: &str, default: &str) -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    let mut inside = false;
    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut flush = |name: &mut Option<String>, description: &mut Option<String>| {
        if let Some(uid) = name.take() {
            let shown = description.take().unwrap_or_else(|| uid.clone());
            if !uid.ends_with(".monitor") {
                devices.push(AudioDevice {
                    is_default: uid == default.trim(),
                    uid,
                    name: shown,
                });
            }
        }
        *description = None;
    };
    for line in listing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(header) {
            flush(&mut name, &mut description);
            inside = true;
        } else if !inside {
            continue;
        } else if let Some(value) = trimmed.strip_prefix("Name:") {
            name = Some(value.trim().to_owned());
        } else if let Some(value) = trimmed.strip_prefix("Description:") {
            description = Some(value.trim().to_owned());
        }
    }
    flush(&mut name, &mut description);
    devices
}

/// A program on the `PATH`.
pub(crate) fn find(program: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
}

pub(crate) fn run(program: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

struct Running {
    child: Child,
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

/// The Linux microphone. `recorders` and `pactl` are found on the `PATH`
/// unless given (tests give scripted ones).
pub struct LinuxAudioInput {
    recorders: Vec<(Recorder, PathBuf)>,
    pactl: Option<PathBuf>,
    running: Option<Running>,
}

impl Default for LinuxAudioInput {
    fn default() -> Self {
        LinuxAudioInput {
            recorders: Recorder::ALL
                .iter()
                .filter_map(|recorder| find(recorder.program()).map(|path| (*recorder, path)))
                .collect(),
            pactl: find("pactl"),
            running: None,
        }
    }
}

impl LinuxAudioInput {
    /// With these recorders (preferred first) and this `pactl`.
    pub fn with_programs(recorders: Vec<(Recorder, PathBuf)>, pactl: Option<PathBuf>) -> Self {
        LinuxAudioInput {
            recorders,
            pactl,
            running: None,
        }
    }
}

impl AudioInput for LinuxAudioInput {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        let Some(pactl) = &self.pactl else {
            return Ok(Vec::new());
        };
        let default = run(pactl, &["get-default-source"]).unwrap_or_default();
        let listing = run(pactl, &["list", "sources"]).ok_or_else(|| {
            PlatformError::Failed(String::from("pactl couldn't list the microphones"))
        })?;
        Ok(parse_sources(&listing, &default))
    }

    fn start(&mut self, device_uid: Option<&str>, sample_rate: u32) -> PlatformResult<()> {
        let _ = self.stop();
        let (child, mut stdout) = spawn_recorder(&self.recorders, device_uid, sample_rate)?;
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&bytes);
        let reader = std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                if let Ok(mut all) = sink.lock() {
                    all.extend_from_slice(&buffer[..read]);
                }
            }
        });
        self.running = Some(Running {
            child,
            bytes,
            reader,
        });
        Ok(())
    }

    fn stop(&mut self) -> Vec<f32> {
        let Some(mut running) = self.running.take() else {
            return Vec::new();
        };
        let _ = running.child.kill();
        let _ = running.child.wait();
        let _ = running.reader.join();
        let bytes = running
            .bytes
            .lock()
            .map(|bytes| bytes.clone())
            .unwrap_or_default();
        samples_from_s16le(&bytes)
    }
}

impl Drop for LinuxAudioInput {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// The first recorder, started on `device_uid` (or the default source)
/// at `rate`, with its stdout to read.
fn spawn_recorder(
    recorders: &[(Recorder, PathBuf)],
    device_uid: Option<&str>,
    rate: u32,
) -> PlatformResult<(Child, ChildStdout)> {
    let (recorder, program) = recorders.first().cloned().ok_or_else(|| {
        PlatformError::Unsupported(String::from(
            "a recorder for the microphone (parecord, pw-record or arecord; on Ubuntu, pulseaudio-utils)",
        ))
    })?;
    // A Pulse source name means nothing to ALSA: arecord takes the
    // default device.
    let device = if recorder == Recorder::Arecord {
        None
    } else {
        device_uid
    };
    let mut child = Command::new(&program)
        .args(recorder.arguments(device, rate))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            PlatformError::Failed(format!("Couldn't start the microphone: {error}"))
        })?;
    match child.stdout.take() {
        Some(stdout) => Ok((child, stdout)),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            Err(PlatformError::Failed(String::from(
                "the recorder has no output",
            )))
        }
    }
}

struct Metering {
    child: Child,
    /// The loudest level since the last read, as `f32` bits (`fetch_max`
    /// on the bits orders non-negative floats as their values).
    peak: Arc<AtomicU32>,
    /// The recorder's output ended: the microphone stopped.
    ended: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

/// Settings → Devices' input level meter on Linux: the Input slot's
/// recorder at the capture rate, read in small chunks, each one turned
/// into its RMS level and dropped (DESIGN v2.53). The programs are found
/// as [`LinuxAudioInput`] finds them, or given.
pub struct LinuxInputMeter {
    recorders: Vec<(Recorder, PathBuf)>,
    running: Option<Metering>,
}

impl Default for LinuxInputMeter {
    fn default() -> Self {
        LinuxInputMeter::with_programs(
            Recorder::ALL
                .iter()
                .filter_map(|recorder| find(recorder.program()).map(|path| (*recorder, path)))
                .collect(),
        )
    }
}

impl LinuxInputMeter {
    /// With these recorders, preferred first.
    pub fn with_programs(recorders: Vec<(Recorder, PathBuf)>) -> Self {
        LinuxInputMeter {
            recorders,
            running: None,
        }
    }
}

/// 1024 bytes at 16 kHz is 32 ms of audio: the bar moves with speech.
const METER_CHUNK: usize = 1024;

impl InputMeter for LinuxInputMeter {
    fn start(&mut self, device_uid: Option<&str>) -> PlatformResult<()> {
        self.stop();
        let (child, mut stdout) = spawn_recorder(&self.recorders, device_uid, CAPTURE_RATE)?;
        let peak = Arc::new(AtomicU32::new(0));
        let ended = Arc::new(AtomicBool::new(false));
        let loudest = Arc::clone(&peak);
        let over = Arc::clone(&ended);
        let reader = std::thread::spawn(move || {
            let mut buffer = [0u8; METER_CHUNK];
            // An odd byte waits for its pair, so samples never shift.
            let mut carried: Option<u8> = None;
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                let mut chunk = Vec::with_capacity(read + 1);
                chunk.extend(carried.take());
                chunk.extend_from_slice(&buffer[..read]);
                if chunk.len() % 2 == 1 {
                    carried = chunk.pop();
                }
                let level = rms(&samples_from_s16le(&chunk));
                loudest.fetch_max(level.to_bits(), Ordering::Relaxed);
            }
            over.store(true, Ordering::Relaxed);
        });
        self.running = Some(Metering {
            child,
            peak,
            ended,
            reader,
        });
        Ok(())
    }

    fn level(&mut self) -> PlatformResult<f32> {
        let Some(running) = &self.running else {
            return Err(PlatformError::Failed(String::from(
                "The meter isn't running.",
            )));
        };
        if running.ended.load(Ordering::Relaxed) {
            return Err(PlatformError::Failed(String::from(
                "The microphone stopped.",
            )));
        }
        Ok(f32::from_bits(running.peak.swap(0, Ordering::Relaxed)))
    }

    fn stop(&mut self) {
        let Some(mut running) = self.running.take() else {
            return;
        };
        let _ = running.child.kill();
        let _ = running.child.wait();
        let _ = running.reader.join();
    }
}

impl Drop for LinuxInputMeter {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_recorder_writes_raw_mono_to_stdout() {
        assert_eq!(
            Recorder::Parecord.arguments(Some("alsa_input.usb-mic"), 16000),
            [
                "--raw",
                "--format=s16le",
                "--rate=16000",
                "--channels=1",
                "--device=alsa_input.usb-mic"
            ]
        );
        assert_eq!(
            Recorder::PwRecord.arguments(None, 16000),
            ["--rate", "16000", "--channels", "1", "--format", "s16", "-"]
        );
        assert_eq!(
            Recorder::Arecord.arguments(Some(""), 16000),
            ["-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"],
            "a blank uid is the default source"
        );
    }

    #[test]
    fn samples_are_scaled_and_an_odd_byte_dropped() {
        assert_eq!(
            samples_from_s16le(&[0x00, 0x80, 0xff, 0x7f, 0x00, 0x00, 0x01]),
            [-1.0, 32767.0 / 32768.0, 0.0]
        );
    }

    #[test]
    fn sources_come_from_pactl_without_monitors() {
        let listing = "Source #0\n\tState: SUSPENDED\n\tName: alsa_output.pci.analog-stereo.monitor\n\tDescription: Monitor of Built-in Audio\nSource #1\n\tName: alsa_input.pci.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\nSource #2\n\tName: alsa_input.usb-Blue_Yeti\n\tDescription: Yeti Stereo Microphone\n";
        let sources = parse_sources(listing, "alsa_input.usb-Blue_Yeti\n");
        assert_eq!(
            sources,
            [
                AudioDevice {
                    uid: String::from("alsa_input.pci.analog-stereo"),
                    name: String::from("Built-in Audio Analog Stereo"),
                    is_default: false,
                },
                AudioDevice {
                    uid: String::from("alsa_input.usb-Blue_Yeti"),
                    name: String::from("Yeti Stereo Microphone"),
                    is_default: true,
                },
            ]
        );
        assert!(parse_sources("", "").is_empty());
    }

    #[test]
    fn sinks_come_from_pactl_with_the_default_marked() {
        let listing = "Sink #47\n\tState: RUNNING\n\tName: alsa_output.pci.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\n\tMonitor Source: alsa_output.pci.analog-stereo.monitor\n\tProperties:\n\t\tdevice.description = \"Built-in Audio\"\nSink #52\n\tName: bluez_output.AA_BB.1\n\tDescription: WH-1000XM4\nSink #53\n\tName: odd.monitor\n\tDescription: Not a speaker\nSink #54\n\tName: no-description\n";
        let sinks = parse_sinks(listing, "bluez_output.AA_BB.1\n");
        assert_eq!(
            sinks,
            [
                AudioDevice {
                    uid: String::from("alsa_output.pci.analog-stereo"),
                    name: String::from("Built-in Audio Analog Stereo"),
                    is_default: false,
                },
                AudioDevice {
                    uid: String::from("bluez_output.AA_BB.1"),
                    name: String::from("WH-1000XM4"),
                    is_default: true,
                },
                AudioDevice {
                    uid: String::from("no-description"),
                    name: String::from("no-description"),
                    is_default: false,
                },
            ]
        );
        assert!(
            parse_sinks("Source #1\n\tName: mic\n", "").is_empty(),
            "sources are not speakers"
        );
    }

    #[test]
    fn no_recorder_is_said_plainly() {
        let mut input = LinuxAudioInput::with_programs(Vec::new(), None);
        let error = input
            .start(None, 16000)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains("parecord"), "{error}");
        assert_eq!(
            input.devices(),
            Ok(Vec::new()),
            "no pactl: no list, no error"
        );
    }

    #[test]
    fn a_meter_with_no_recorder_is_said_plainly() {
        let mut meter = LinuxInputMeter::with_programs(Vec::new());
        let error = meter
            .start(None)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains("parecord"), "{error}");
        assert!(meter.level().is_err(), "not running: no level");
        meter.stop();
    }
}

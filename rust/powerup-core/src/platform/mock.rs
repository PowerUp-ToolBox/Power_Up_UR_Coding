//! Test doubles for every platform adapter (DESIGN v2.30). Each records
//! what it was asked to do and replays scripted events, so logic tests run
//! on every OS without hardware. They are part of the library so the
//! platform crates' tests can use them too.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use super::{
    AudioDevice, AudioInput, ConnectedDevice, ControllerEvent, ControllerHost, HookInstallerHost,
    InjectionTarget, Injector, InputMeter, KeyStep, ModelInfo, ModelStore, PlatformError,
    PlatformResult, ProcessEvent, ProcessHost, ProcessId, ProcessSpec, SocketEvent, SocketHost,
    SpeechRecognizer, SpeechSynthesizer, Voice,
};
use crate::protocol::listener::ConnectionId;

/// One thing an adapter was asked to do, as the mocks record it.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Light {
        device: String,
        rgb: [f64; 3],
    },
    Rumble {
        device: String,
        intensity: f64,
        seconds: f64,
    },
    CaptureStart {
        device: Option<String>,
        sample_rate: u32,
    },
    CaptureStop,
    MeterStart {
        device: Option<String>,
    },
    MeterStop,
    Transcribe {
        samples: usize,
        sample_rate: u32,
        locale: String,
    },
    Speak {
        text: String,
        voice: Option<String>,
        rate: f64,
    },
    StopSpeaking,
    /// The synthesizer's speaker was set (DESIGN v2.66 A).
    SetOutput {
        uid: Option<String>,
    },
    Perform {
        steps: Vec<KeyStep>,
        target: InjectionTarget,
    },
    Spawn(ProcessSpec),
    Write {
        process: ProcessId,
        bytes: Vec<u8>,
    },
    Terminate(ProcessId),
    CloseStdin(ProcessId),
    Listen {
        generation: u64,
        port: u16,
    },
    StopListening,
    Admit(ConnectionId),
    Refuse,
    Send {
        connection: ConnectionId,
        bytes: Vec<u8>,
    },
    Close(ConnectionId),
    Cancel(ConnectionId),
    ArmDeadline {
        connection: ConnectionId,
        seconds: f64,
    },
    ScheduleRetry {
        generation: u64,
        seconds: f64,
    },
    WriteSettings(Vec<u8>),
    Download(String),
}

/// Controllers: `devices` is what `connected` reports, `events` what `poll`
/// hands out next.
#[derive(Debug, Default)]
pub struct MockControllers {
    pub devices: Vec<ConnectedDevice>,
    pub events: VecDeque<ControllerEvent>,
    pub calls: Vec<Call>,
}

impl ControllerHost for MockControllers {
    fn connected(&self) -> Vec<ConnectedDevice> {
        self.devices.clone()
    }
    fn poll(&mut self) -> Vec<ControllerEvent> {
        self.events.drain(..).collect()
    }
    fn set_light(&mut self, device: &str, rgb: [f64; 3]) {
        self.calls.push(Call::Light {
            device: device.to_owned(),
            rgb,
        });
    }
    fn rumble(&mut self, device: &str, intensity: f64, seconds: f64) {
        self.calls.push(Call::Rumble {
            device: device.to_owned(),
            intensity,
            seconds,
        });
    }
}

/// A microphone that hands back `samples` when stopped. `fail_devices`
/// makes every listing fail with that text.
#[derive(Debug, Default)]
pub struct MockAudioInput {
    pub devices: Vec<AudioDevice>,
    pub samples: Vec<f32>,
    pub fail_start: Option<String>,
    pub fail_devices: Option<String>,
    pub calls: Vec<Call>,
}

impl AudioInput for MockAudioInput {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        match &self.fail_devices {
            Some(detail) => Err(PlatformError::Failed(detail.clone())),
            None => Ok(self.devices.clone()),
        }
    }
    fn start(&mut self, device_uid: Option<&str>, sample_rate: u32) -> PlatformResult<()> {
        self.calls.push(Call::CaptureStart {
            device: device_uid.map(str::to_owned),
            sample_rate,
        });
        match &self.fail_start {
            Some(detail) => Err(PlatformError::Failed(detail.clone())),
            None => Ok(()),
        }
    }
    fn stop(&mut self) -> Vec<f32> {
        self.calls.push(Call::CaptureStop);
        std::mem::take(&mut self.samples)
    }
}

/// An input level meter that reports `levels` in order, then silence.
/// `fail_start` makes every start fail with that text; `running` is
/// whether it was started and not stopped.
#[derive(Debug, Default)]
pub struct MockInputMeter {
    pub levels: VecDeque<f32>,
    pub fail_start: Option<String>,
    /// `level` fails with this once, as a microphone that went away.
    pub fail_level: Option<String>,
    pub running: bool,
    pub calls: Vec<Call>,
}

impl InputMeter for MockInputMeter {
    fn start(&mut self, device_uid: Option<&str>) -> PlatformResult<()> {
        self.calls.push(Call::MeterStart {
            device: device_uid.map(str::to_owned),
        });
        if let Some(detail) = &self.fail_start {
            return Err(PlatformError::Failed(detail.clone()));
        }
        self.running = true;
        Ok(())
    }
    fn level(&mut self) -> PlatformResult<f32> {
        if !self.running {
            return Err(PlatformError::Failed(String::from(
                "The meter isn't running.",
            )));
        }
        if let Some(detail) = self.fail_level.take() {
            return Err(PlatformError::Failed(detail));
        }
        Ok(self.levels.pop_front().unwrap_or(0.0))
    }
    fn stop(&mut self) {
        self.running = false;
        self.calls.push(Call::MeterStop);
    }
}

/// A recognizer that answers `transcript`.
#[derive(Debug, Default)]
pub struct MockRecognizer {
    pub transcript: String,
    pub calls: Vec<Call>,
}

impl SpeechRecognizer for MockRecognizer {
    fn transcribe(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        locale: &str,
    ) -> PlatformResult<String> {
        self.calls.push(Call::Transcribe {
            samples: samples.len(),
            sample_rate,
            locale: locale.to_owned(),
        });
        Ok(self.transcript.clone())
    }
}

/// A synthesizer that is speaking from `speak` until `stop`. It lists
/// `outputs` (or fails with `fail_outputs`) and keeps the speaker last set
/// in `output`.
#[derive(Debug, Default)]
pub struct MockSynthesizer {
    pub voices: Vec<Voice>,
    pub speaking: bool,
    pub outputs: Vec<AudioDevice>,
    pub fail_outputs: Option<String>,
    pub output: Option<String>,
    pub calls: Vec<Call>,
}

impl SpeechSynthesizer for MockSynthesizer {
    fn voices(&self) -> Vec<Voice> {
        self.voices.clone()
    }
    fn speak(&mut self, text: &str, voice: Option<&str>, rate: f64) -> PlatformResult<()> {
        self.speaking = true;
        self.calls.push(Call::Speak {
            text: text.to_owned(),
            voice: voice.map(str::to_owned),
            rate,
        });
        Ok(())
    }
    fn stop(&mut self) {
        self.speaking = false;
        self.calls.push(Call::StopSpeaking);
    }
    fn is_speaking(&self) -> bool {
        self.speaking
    }
    fn outputs(&self) -> PlatformResult<Vec<AudioDevice>> {
        match &self.fail_outputs {
            Some(message) => Err(PlatformError::Failed(message.clone())),
            None => Ok(self.outputs.clone()),
        }
    }
    fn set_output(&mut self, uid: Option<&str>) {
        self.output = uid.map(str::to_owned);
        self.calls.push(Call::SetOutput {
            uid: self.output.clone(),
        });
    }
}

/// An injector that records each plan.
#[derive(Debug, Default)]
pub struct MockInjector {
    pub shift_held: bool,
    pub calls: Vec<Call>,
}

impl Injector for MockInjector {
    fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()> {
        self.calls.push(Call::Perform {
            steps: steps.to_vec(),
            target: target.clone(),
        });
        Ok(())
    }
    fn shift_held(&self) -> bool {
        self.shift_held
    }
}

/// Processes: `programs` resolves names, `events` is what `poll` hands out,
/// and a write to a process in `exited` fails as a write to a gone child.
#[derive(Debug, Default)]
pub struct MockProcesses {
    pub programs: BTreeMap<String, PathBuf>,
    pub events: VecDeque<ProcessEvent>,
    pub exited: Vec<ProcessId>,
    pub next: ProcessId,
    pub calls: Vec<Call>,
}

impl ProcessHost for MockProcesses {
    fn resolve(&self, program: &str) -> Option<PathBuf> {
        self.programs.get(program).cloned()
    }
    fn spawn(&mut self, spec: &ProcessSpec) -> PlatformResult<ProcessId> {
        self.next += 1;
        self.calls.push(Call::Spawn(spec.clone()));
        Ok(self.next)
    }
    fn write(&mut self, process: ProcessId, bytes: &[u8]) -> PlatformResult<()> {
        if self.exited.contains(&process) {
            return Err(PlatformError::Failed(String::from(
                "The process has exited.",
            )));
        }
        self.calls.push(Call::Write {
            process,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }
    fn close_stdin(&mut self, process: ProcessId) {
        self.calls.push(Call::CloseStdin(process));
    }
    fn terminate(&mut self, process: ProcessId) {
        self.calls.push(Call::Terminate(process));
    }
    fn poll(&mut self) -> Vec<ProcessEvent> {
        self.events.drain(..).collect()
    }
}

/// Sockets that record what the listener asked for.
#[derive(Debug, Default)]
pub struct MockSockets {
    pub events: VecDeque<SocketEvent>,
    pub calls: Vec<Call>,
}

impl SocketHost for MockSockets {
    fn listen(&mut self, generation: u64, port: u16) {
        self.calls.push(Call::Listen { generation, port });
    }
    fn stop_listening(&mut self) {
        self.calls.push(Call::StopListening);
    }
    fn admit(&mut self, connection: ConnectionId) {
        self.calls.push(Call::Admit(connection));
    }
    fn refuse(&mut self) {
        self.calls.push(Call::Refuse);
    }
    fn send(&mut self, connection: ConnectionId, bytes: &[u8]) {
        self.calls.push(Call::Send {
            connection,
            bytes: bytes.to_vec(),
        });
    }
    fn close(&mut self, connection: ConnectionId) {
        self.calls.push(Call::Close(connection));
    }
    fn cancel(&mut self, connection: ConnectionId) {
        self.calls.push(Call::Cancel(connection));
    }
    fn arm_deadline(&mut self, connection: ConnectionId, seconds: f64) {
        self.calls.push(Call::ArmDeadline {
            connection,
            seconds,
        });
    }
    fn schedule_retry(&mut self, generation: u64, seconds: f64) {
        self.calls.push(Call::ScheduleRetry {
            generation,
            seconds,
        });
    }
    fn poll(&mut self) -> Vec<SocketEvent> {
        self.events.drain(..).collect()
    }
}

/// A settings file held in memory, never the real one.
#[derive(Debug, Default)]
pub struct MockHookHost {
    pub settings: Option<Vec<u8>>,
    pub calls: Vec<Call>,
}

impl HookInstallerHost for MockHookHost {
    fn settings_path(&self) -> PathBuf {
        PathBuf::from("mock/.claude/settings.json")
    }
    fn read_settings(&self) -> PlatformResult<Option<Vec<u8>>> {
        Ok(self.settings.clone())
    }
    fn write_settings(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        self.settings = Some(bytes.to_vec());
        self.calls.push(Call::WriteSettings(bytes.to_vec()));
        Ok(())
    }
    fn relay_command(&self) -> String {
        String::from("powerup hook-relay")
    }
}

/// Models that "download" by reporting their size once.
#[derive(Debug, Default)]
pub struct MockModels {
    pub models: Vec<ModelInfo>,
    pub calls: Vec<Call>,
}

impl ModelStore for MockModels {
    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }
    fn download(
        &mut self,
        id: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> PlatformResult<PathBuf> {
        self.calls.push(Call::Download(id.to_owned()));
        let Some(model) = self.models.iter_mut().find(|m| m.id == id) else {
            return Err(PlatformError::Failed(format!("No model named {id}.")));
        };
        progress(model.bytes, model.bytes);
        model.installed = true;
        Ok(PathBuf::from(format!("mock/models/{id}")))
    }
    fn path(&self, id: &str) -> Option<PathBuf> {
        self.models
            .iter()
            .find(|m| m.id == id && m.installed)
            .map(|m| PathBuf::from(format!("mock/models/{}", m.id)))
    }
}

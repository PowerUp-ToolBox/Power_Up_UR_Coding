//! Stub adapters: each says what it will be and answers `Unsupported` until
//! its ticket lands (#165 to #170).

use std::path::PathBuf;

use powerup_core::platform::{
    AudioDevice, AudioInput, ConnectedDevice, ControllerEvent, ControllerHost, HookInstallerHost,
    InjectionTarget, Injector, KeyStep, ModelInfo, ModelStore, PlatformError, PlatformResult,
    ProcessEvent, ProcessHost, ProcessId, ProcessSpec, SocketEvent, SocketHost, SpeechRecognizer,
    SpeechSynthesizer, Voice,
};
use powerup_core::protocol::listener::ConnectionId;

fn unsupported<T>(what: &str) -> PlatformResult<T> {
    Err(PlatformError::Unsupported(what.to_owned()))
}

/// The controller stack spike S4 picks (SDL3, or gilrs with raw HID).
#[derive(Debug, Default)]
pub struct WindowsControllers;

impl ControllerHost for WindowsControllers {
    fn connected(&self) -> Vec<ConnectedDevice> {
        Vec::new()
    }
    fn poll(&mut self) -> Vec<ControllerEvent> {
        Vec::new()
    }
    fn set_light(&mut self, _device: &str, _rgb: [f64; 3]) {}
    fn rumble(&mut self, _device: &str, _intensity: f64, _seconds: f64) {}
}

/// Capture at 16 kHz mono from the Input slot's device.
#[derive(Debug, Default)]
pub struct WindowsAudioInput;

impl AudioInput for WindowsAudioInput {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        crate::devices::audio_inputs()
    }
    fn start(&mut self, _device_uid: Option<&str>, _sample_rate: u32) -> PlatformResult<()> {
        unsupported("microphone capture")
    }
    fn stop(&mut self) -> Vec<f32> {
        Vec::new()
    }
}

/// The engine spike S5 picks (whisper.cpp small or the platform recognizer).
#[derive(Debug, Default)]
pub struct WindowsRecognizer;

impl SpeechRecognizer for WindowsRecognizer {
    fn transcribe(
        &mut self,
        _samples: &[f32],
        _sample_rate: u32,
        _locale: &str,
    ) -> PlatformResult<String> {
        unsupported("speech recognition")
    }
}

/// SAPI voices.
#[derive(Debug, Default)]
pub struct WindowsSynthesizer;

impl SpeechSynthesizer for WindowsSynthesizer {
    fn voices(&self) -> Vec<Voice> {
        Vec::new()
    }
    fn speak(&mut self, _text: &str, _voice: Option<&str>, _rate: f64) -> PlatformResult<()> {
        unsupported("text to speech")
    }
    fn stop(&mut self) {}
    fn is_speaking(&self) -> bool {
        false
    }
}

/// SendInput, one `KEYEVENTF_UNICODE` event per UTF-16 unit.
#[derive(Debug, Default)]
pub struct WindowsInjector;

impl Injector for WindowsInjector {
    fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
        unsupported("typing into a window")
    }
    fn shift_held(&self) -> bool {
        false
    }
}

/// The CLI and ACP agents as child processes, shims through `cmd /c`.
#[derive(Debug, Default)]
pub struct WindowsProcesses;

impl ProcessHost for WindowsProcesses {
    fn resolve(&self, _program: &str) -> Option<PathBuf> {
        None
    }
    fn spawn(&mut self, _spec: &ProcessSpec) -> PlatformResult<ProcessId> {
        unsupported("starting a harness")
    }
    fn write(&mut self, _process: ProcessId, _bytes: &[u8]) -> PlatformResult<()> {
        unsupported("writing to a harness")
    }
    fn terminate(&mut self, _process: ProcessId) {}
    fn poll(&mut self) -> Vec<ProcessEvent> {
        Vec::new()
    }
}

/// The loopback listener's sockets and timers.
#[derive(Debug, Default)]
pub struct WindowsSockets;

impl SocketHost for WindowsSockets {
    fn listen(&mut self, _generation: u64, _port: u16) {}
    fn stop_listening(&mut self) {}
    fn admit(&mut self, _connection: ConnectionId) {}
    fn refuse(&mut self) {}
    fn send(&mut self, _connection: ConnectionId, _bytes: &[u8]) {}
    fn close(&mut self, _connection: ConnectionId) {}
    fn cancel(&mut self, _connection: ConnectionId) {}
    fn arm_deadline(&mut self, _connection: ConnectionId, _seconds: f64) {}
    fn schedule_retry(&mut self, _generation: u64, _seconds: f64) {}
    fn poll(&mut self) -> Vec<SocketEvent> {
        Vec::new()
    }
}

/// `%USERPROFILE%\.claude\settings.json` and the `powerup hook-relay`
/// subcommand.
#[derive(Debug, Default)]
pub struct WindowsHookHost;

impl HookInstallerHost for WindowsHookHost {
    fn settings_path(&self) -> PathBuf {
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join(".claude").join("settings.json")
    }
    fn read_settings(&self) -> PlatformResult<Option<Vec<u8>>> {
        unsupported("reading Claude Code's settings")
    }
    fn write_settings(&mut self, _bytes: &[u8]) -> PlatformResult<()> {
        unsupported("installing hooks")
    }
    fn relay_command(&self) -> String {
        String::from("powerup.exe hook-relay")
    }
}

/// Speech models under the app's data directory.
#[derive(Debug, Default)]
pub struct WindowsModels;

impl ModelStore for WindowsModels {
    fn models(&self) -> Vec<ModelInfo> {
        Vec::new()
    }
    fn download(
        &mut self,
        _id: &str,
        _progress: &mut dyn FnMut(u64, u64),
    ) -> PlatformResult<PathBuf> {
        unsupported("downloading a speech model")
    }
    fn path(&self, _id: &str) -> Option<PathBuf> {
        None
    }
}

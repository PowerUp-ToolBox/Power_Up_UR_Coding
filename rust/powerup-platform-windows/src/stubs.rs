//! Stub adapters: each says what it will be and answers `Unsupported` until
//! its ticket lands (#165 to #170).

use std::path::PathBuf;

use powerup_core::platform::{
    AudioDevice, AudioInput, ModelInfo, ModelStore, PlatformError, PlatformResult, ProcessEvent,
    ProcessHost, ProcessId, ProcessSpec, SpeechRecognizer, SpeechSynthesizer, Voice,
};

fn unsupported<T>(what: &str) -> PlatformResult<T> {
    Err(PlatformError::Unsupported(what.to_owned()))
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

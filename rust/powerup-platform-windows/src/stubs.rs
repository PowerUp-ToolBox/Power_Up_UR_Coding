//! Stub adapters: each says what it will be and answers `Unsupported` until
//! its ticket lands (#165 to #170).

use powerup_core::platform::{PlatformError, PlatformResult, SpeechSynthesizer, Voice};

fn unsupported<T>(what: &str) -> PlatformResult<T> {
    Err(PlatformError::Unsupported(what.to_owned()))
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

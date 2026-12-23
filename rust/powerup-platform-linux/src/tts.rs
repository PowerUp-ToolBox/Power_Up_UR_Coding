//! Text to speech on Linux (#181, DESIGN v2.47): speech-dispatcher through
//! `spd-say`, which works with no setup on most desktops. One process per
//! utterance, waiting until it is said (`-w`), so "speaking" is that
//! process running; stopping kills it and cancels what speech-dispatcher
//! still has queued (`-C`). The text goes as one argument after `--`, so
//! nothing in it reads as an option.
//!
//! The arguments, the rate and the voice list are pure and tested on every
//! OS; the program is injectable, so the Linux CI runner speaks to a
//! scripted `spd-say` (a null output).

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use powerup_core::platform::{PlatformError, PlatformResult, SpeechSynthesizer, Voice};

/// speech-dispatcher's rate (-100…100) for the config's rate: 0.5 is the
/// voice's normal pace, 0 the slowest and 1 the fastest, as SAPI's -10…10
/// is on Windows.
pub fn spd_rate(rate: f64) -> i32 {
    if !rate.is_finite() {
        return 0;
    }
    ((rate.clamp(0.0, 1.0) - 0.5) * 200.0).round() as i32
}

/// The arguments that say `text` and wait until it is said.
pub fn speak_arguments(text: &str, voice: Option<&str>, rate: f64) -> Vec<String> {
    let mut arguments = vec![
        String::from("-w"),
        String::from("-r"),
        spd_rate(rate).to_string(),
    ];
    if let Some(voice) = voice.filter(|voice| !voice.trim().is_empty()) {
        arguments.extend([String::from("-y"), voice.to_owned()]);
    }
    arguments.extend([String::from("--"), text.to_owned()]);
    arguments
}

/// `spd-say -L`'s list: a header, then a name, a language and a variant
/// on each line. A name may hold spaces (espeak-ng's "English (America)"),
/// so the last two columns are the language and the variant.
pub fn parse_voices(listing: &str) -> Vec<Voice> {
    listing
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            if columns.len() < 3 || columns[0] == "NAME" {
                return None;
            }
            let name = columns[..columns.len() - 2].join(" ");
            let language = columns[columns.len() - 2].to_owned();
            Some(Voice {
                id: name.clone(),
                name,
                language,
            })
        })
        .collect()
}

/// The speech-dispatcher voice.
pub struct SpeechDispatcher {
    program: PathBuf,
    speaking: Mutex<Option<Child>>,
}

impl Default for SpeechDispatcher {
    fn default() -> Self {
        SpeechDispatcher::with_program(PathBuf::from("spd-say"))
    }
}

impl SpeechDispatcher {
    pub fn with_program(program: PathBuf) -> Self {
        SpeechDispatcher {
            program,
            speaking: Mutex::new(None),
        }
    }

    fn cancel_queue(&self) {
        let _ = Command::new(&self.program)
            .arg("-C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl SpeechSynthesizer for SpeechDispatcher {
    fn voices(&self) -> Vec<Voice> {
        Command::new(&self.program)
            .arg("-L")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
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
        let child = Command::new(&self.program)
            .args(speak_arguments(text, voice, rate))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                PlatformError::Failed(format!(
                    "Couldn't start speech-dispatcher's spd-say ({error}). On Ubuntu it is in the speech-dispatcher package."
                ))
            })?;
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
            let running = matches!(child.try_wait(), Ok(None));
            let _ = child.kill();
            let _ = child.wait();
            if running {
                self.cancel_queue();
            }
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

impl Drop for SpeechDispatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_maps_onto_speech_dispatchers_scale() {
        assert_eq!(spd_rate(0.5), 0);
        assert_eq!(spd_rate(0.0), -100);
        assert_eq!(spd_rate(1.0), 100);
        assert_eq!(spd_rate(0.6), 20);
        assert_eq!(spd_rate(7.0), 100);
        assert_eq!(spd_rate(f64::NAN), 0);
        assert_eq!(spd_rate(f64::INFINITY), 0, "as sapi_rate");
    }

    #[test]
    fn the_text_is_one_argument_after_the_options() {
        assert_eq!(
            speak_arguments("-r 100 --help", Some("English (America)"), 0.5),
            [
                "-w",
                "-r",
                "0",
                "-y",
                "English (America)",
                "--",
                "-r 100 --help"
            ]
        );
        assert_eq!(
            speak_arguments("hi", Some(" "), 0.5),
            ["-w", "-r", "0", "--", "hi"]
        );
    }

    #[test]
    fn voices_keep_names_with_spaces() {
        let listing = "     NAME                    LANGUAGE   VARIANT\n     English (America)       en-US      none\n     German                  de         none\n";
        assert_eq!(
            parse_voices(listing),
            [
                Voice {
                    id: String::from("English (America)"),
                    name: String::from("English (America)"),
                    language: String::from("en-US")
                },
                Voice {
                    id: String::from("German"),
                    name: String::from("German"),
                    language: String::from("de")
                },
            ]
        );
    }
}

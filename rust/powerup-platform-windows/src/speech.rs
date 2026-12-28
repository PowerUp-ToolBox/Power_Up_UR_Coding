//! Speech recognition through whisper.cpp's `whisper-cli` (#169, DESIGN
//! v2.35): one process per utterance, as spike S5 measures it. Portable;
//! the end-to-end test runs it against a fake CLI on every OS.
//!
//! The capture goes to a 16 kHz WAV beside the scratch folder, the CLI
//! writes `<prefix>.txt`, its stdout and stderr are drained at once (so a
//! chatty engine never blocks on a full pipe), and a run past the timeout
//! is killed. The rules (arguments, cleanup, too short) are the core's.
//! On Windows the kill ends the run's whole process tree (#287, DESIGN
//! v2.69 C).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use powerup_core::platform::voice::{
    clean_transcript, long_enough, pcm16_wav, to_capture_rate, whisper_arguments, whisper_language,
    CAPTURE_RATE,
};
use powerup_core::platform::{PlatformError, PlatformResult, SpeechRecognizer};

use crate::processes::ProcessTree;

static UTTERANCE: AtomicU64 = AtomicU64::new(0);

/// whisper.cpp as a subprocess.
#[derive(Debug, Clone)]
pub struct WhisperRecognizer {
    pub cli: PathBuf,
    pub model: PathBuf,
    pub threads: u32,
    pub timeout: Duration,
    /// Words to bias toward (identifiers), whisper's `--prompt`.
    pub prompt: Option<String>,
    /// Where the WAV and the text go for the run; removed after.
    pub scratch: PathBuf,
}

impl WhisperRecognizer {
    pub fn new(cli: PathBuf, model: PathBuf) -> Self {
        let threads =
            std::thread::available_parallelism().map_or(4, |count| count.get().min(8) as u32);
        WhisperRecognizer {
            cli,
            model,
            threads,
            timeout: Duration::from_secs(30),
            prompt: None,
            scratch: std::env::temp_dir(),
        }
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn last_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn run(
    recognizer: &WhisperRecognizer,
    wav: &Path,
    prefix: &Path,
    locale: &str,
) -> PlatformResult<String> {
    let arguments = whisper_arguments(
        &recognizer.model,
        wav,
        prefix,
        &whisper_language(locale),
        recognizer.threads,
        recognizer.prompt.as_deref(),
    );
    let mut command = Command::new(&recognizer.cli);
    command
        .args(&arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|error| {
        PlatformError::Failed(format!(
            "Couldn't start {}: {error}",
            recognizer.cli.display()
        ))
    })?;
    let tree = ProcessTree::contain(&child);
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let deadline = Instant::now() + recognizer.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                tree.kill(&mut child);
                let _ = child.wait();
                return Err(PlatformError::Failed(format!(
                    "Transcribing took longer than {} s and was stopped.",
                    recognizer.timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                return Err(PlatformError::Failed(format!(
                    "Couldn't wait for the recognizer: {error}"
                )))
            }
        }
    };
    let _ = stdout.map(|reader| reader.join());
    let stderr = stderr
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    if !status.success() {
        let detail = last_line(&stderr);
        return Err(PlatformError::Failed(if detail.is_empty() {
            format!("The recognizer stopped with {status}.")
        } else {
            detail
        }));
    }
    let text = std::fs::read(prefix.with_extension("txt")).unwrap_or_default();
    Ok(clean_transcript(&String::from_utf8_lossy(&text)))
}

impl SpeechRecognizer for WhisperRecognizer {
    /// The transcript of mono `samples`, empty for an utterance too short
    /// to run the engine on (the core then plays the error haptic).
    fn transcribe(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        locale: &str,
    ) -> PlatformResult<String> {
        let samples = to_capture_rate(samples, 1, sample_rate);
        if !long_enough(samples.len(), CAPTURE_RATE) {
            return Ok(String::new());
        }
        if !self.model.is_file() {
            return Err(PlatformError::Failed(String::from(
                "The speech model isn't downloaded yet. Download it first (Settings → Voice).",
            )));
        }
        let number = UTTERANCE.fetch_add(1, Ordering::Relaxed);
        let prefix = self
            .scratch
            .join(format!("powerup-utterance-{}-{number}", std::process::id()));
        let wav = prefix.with_extension("wav");
        std::fs::create_dir_all(&self.scratch)
            .and_then(|()| std::fs::write(&wav, pcm16_wav(&samples, CAPTURE_RATE)))
            .map_err(|error| {
                PlatformError::Failed(format!("Couldn't write the recording: {error}"))
            })?;
        let result = run(self, &wav, &prefix, locale);
        let _ = std::fs::remove_file(&wav);
        let _ = std::fs::remove_file(prefix.with_extension("txt"));
        result
    }
}

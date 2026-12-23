//! Speech recognition and the model store end to end (#169, DESIGN v2.35),
//! on every OS: the recognizer against a fake `whisper-cli` (never the
//! real engine or model), the store against a file served from 127.0.0.1.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use powerup_core::platform::voice::{capture_outcome, CaptureOutcome};
use powerup_core::platform::{ModelStore, SpeechRecognizer};
use powerup_platform_windows::{CurlModelStore, WhisperRecognizer};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder =
            std::env::temp_dir().join(format!("powerup-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        Sandbox(folder)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|name| {
        Command::new(name)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

/// The fake as an executable: a shebang script, or a `.cmd` shim on Windows.
fn install_fake(folder: &Path, python: &str) -> PathBuf {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fake_whisper.py");
    let body = std::fs::read_to_string(source).unwrap_or_else(|error| panic!("{error}"));
    if cfg!(windows) {
        std::fs::write(folder.join("fake_whisper.py"), body).unwrap_or_else(|e| panic!("{e}"));
        let shim = folder.join("whisper-cli.cmd");
        std::fs::write(&shim, format!("@{python} \"%~dp0fake_whisper.py\" %*\r\n"))
            .unwrap_or_else(|e| panic!("{e}"));
        shim
    } else {
        let script = folder.join("whisper-cli");
        std::fs::write(&script, format!("#!/usr/bin/env {python}\n{body}"))
            .unwrap_or_else(|e| panic!("{e}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        script
    }
}

fn recognizer(sandbox: &Sandbox) -> Option<WhisperRecognizer> {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        eprintln!("skipped: no Python for the fake whisper-cli");
        return None;
    };
    let folder = sandbox.0.join("tools with space");
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    let cli = install_fake(&folder, python);
    let model = sandbox.0.join("ggml-small.bin");
    std::fs::write(&model, b"not really a model").unwrap_or_else(|error| panic!("{error}"));
    let mut recognizer = WhisperRecognizer::new(cli, model);
    recognizer.scratch = sandbox.0.join("scratch");
    recognizer.timeout = Duration::from_secs(20);
    Some(recognizer)
}

#[test]
fn an_utterance_is_transcribed_and_cleaned() {
    let sandbox = Sandbox::new("whisper");
    let Some(mut recognizer) = recognizer(&sandbox) else {
        return;
    };
    // One second at 48 kHz: resampled to 16 kHz before the engine sees it.
    let samples = vec![0.1f32; 48_000];
    let text = recognizer
        .transcribe(&samples, 48_000, "zh-CN")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        text, "把 parseConfig 改成 async",
        "markers and the length note are not speech"
    );
    assert_eq!(
        capture_outcome(Some(&text)),
        CaptureOutcome::Send(text.clone())
    );

    let argv_file = recognizer.cli.with_file_name("whisper-argv.json");
    let argv: Vec<String> =
        serde_json::from_str(&std::fs::read_to_string(&argv_file).unwrap_or_default())
            .unwrap_or_default();
    assert_eq!(
        argv[argv.iter().position(|a| a == "-l").unwrap_or_default() + 1],
        "zh"
    );
    assert!(argv.contains(&String::from("-otxt")) && argv.contains(&String::from("-nt")));
    let leftovers: Vec<_> = std::fs::read_dir(&recognizer.scratch)
        .into_iter()
        .flatten()
        .collect();
    assert!(
        leftovers.is_empty(),
        "the WAV and text are removed: {leftovers:?}"
    );
}

#[test]
fn a_tap_never_starts_the_engine_and_is_nothing_heard() {
    let sandbox = Sandbox::new("whisper-tap");
    let Some(mut recognizer) = recognizer(&sandbox) else {
        return;
    };
    let text = recognizer
        .transcribe(&[0.0; 1600], 16_000, "en")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(text, "");
    assert!(
        !recognizer.cli.with_file_name("whisper-argv.json").exists(),
        "the engine never ran"
    );
    assert_eq!(capture_outcome(Some(&text)), CaptureOutcome::NothingHeard);
}

#[test]
fn a_hung_engine_is_stopped_at_the_timeout() {
    let sandbox = Sandbox::new("whisper-hang");
    let Some(mut recognizer) = recognizer(&sandbox) else {
        return;
    };
    std::fs::write(recognizer.cli.with_file_name("FAKE_WHISPER_SLEEP"), b"")
        .unwrap_or_else(|e| panic!("{e}"));
    recognizer.timeout = Duration::from_secs(2);
    let error = recognizer
        .transcribe(&[0.1; 16_000], 16_000, "en")
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(error.contains("longer than 2 s"), "{error}");
}

#[test]
fn a_missing_model_says_to_download_it() {
    let sandbox = Sandbox::new("whisper-nomodel");
    let Some(mut recognizer) = recognizer(&sandbox) else {
        return;
    };
    recognizer.model = sandbox.0.join("absent.bin");
    let error = recognizer
        .transcribe(&[0.1; 16_000], 16_000, "en")
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(error.contains("Download it"), "{error}");
}

/// Serves `/ggml-base.bin` as `size` bytes, sending only `send` of them.
fn serve(size: usize, send: usize) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap_or_else(|error| panic!("{error}"));
    let port = listener
        .local_addr()
        .map(|address| address.port())
        .unwrap_or_default();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            let _ = reader.read_line(&mut request);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).map_or(true, |read| read == 0) || line == "\r\n" {
                    break;
                }
            }
            let mut stream = reader.into_inner();
            let found = request.contains("/ggml-base.bin ");
            let status = if found { "200 OK" } else { "404 Not Found" };
            let length = if found { size } else { 0 };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            if found && request.starts_with("GET") {
                let chunk = vec![7u8; 16 * 1024];
                let mut sent = 0;
                while sent < send {
                    let now = chunk.len().min(send - sent);
                    if stream.write_all(&chunk[..now]).is_err() {
                        break;
                    }
                    sent += now;
                    std::thread::sleep(Duration::from_millis(3));
                }
            }
        }
    });
    port
}

fn store(sandbox: &Sandbox, port: u16) -> CurlModelStore {
    CurlModelStore {
        folder: sandbox.0.join("models"),
        base_url: format!("http://127.0.0.1:{port}/"),
        curl: PathBuf::from("curl"),
    }
}

#[test]
fn a_model_download_shows_its_size_and_progress() {
    let sandbox = Sandbox::new("models");
    let size = 600_000;
    let mut store = store(&sandbox, serve(size, size));
    assert_eq!(
        store.remote_size("base").ok(),
        Some(size as u64),
        "the size, before anything downloads"
    );
    assert!(!store.models().iter().any(|model| model.installed));

    let mut seen: Vec<(u64, u64)> = Vec::new();
    let path = store
        .download("base", &mut |done, total| seen.push((done, total)))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        std::fs::metadata(&path).map(|m| m.len()).ok(),
        Some(size as u64)
    );
    assert_eq!(seen.first(), Some(&(0, size as u64)));
    assert_eq!(seen.last(), Some(&(size as u64, size as u64)));
    assert!(
        seen.windows(2).all(|pair| pair[0].0 <= pair[1].0),
        "progress never goes back: {seen:?}"
    );
    assert_eq!(store.path("base"), Some(path));
    assert!(store
        .models()
        .iter()
        .any(|model| model.id == "base" && model.installed && model.bytes == size as u64));
}

#[test]
fn a_cut_download_leaves_nothing_behind() {
    let sandbox = Sandbox::new("models-cut");
    let mut store = store(&sandbox, serve(600_000, 200_000));
    let error = store
        .download("base", &mut |_, _| {})
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(error.contains("stopped at"), "{error}");
    assert_eq!(store.path("base"), None);
    let leftovers: Vec<_> = std::fs::read_dir(&store.folder)
        .into_iter()
        .flatten()
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

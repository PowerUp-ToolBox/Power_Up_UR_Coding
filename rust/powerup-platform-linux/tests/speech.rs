//! The Linux speech adapters' processes for real (#181): a scripted
//! recorder and a scripted `spd-say`, so the Linux CI runner covers the
//! software paths with no sound card (TTS to a null output). Unix only:
//! the scripts are `sh`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use powerup_core::platform::{AudioInput, InputMeter, SpeechSynthesizer};
use powerup_platform_linux::capture::Recorder;
use powerup_platform_linux::{LinuxAudioInput, LinuxInputMeter, SpeechDispatcher};

/// One test at a time. Each test writes a script and then runs it. On Linux,
/// another test's fork can briefly hold that script open for writing, so the
/// exec fails with ETXTBSY ("Text file busy"). Taking turns avoids the race.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("powerup-speech-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));
    path
}

#[test]
fn a_capture_is_the_recorders_samples_until_stop() {
    let _turn = turn();
    let dir = folder("capture");
    let args = dir.join("args");
    // Two samples (0x4000 = 0.5, 0xC000 = -0.5), then a recorder that runs
    // until it is stopped.
    let recorder = script(
        &dir,
        "parecord",
        &format!(
            "echo \"$@\" > '{}'\nprintf '\\000\\100\\000\\300'\nexec sleep 30",
            args.display()
        ),
    );
    let mut input = LinuxAudioInput::with_programs(vec![(Recorder::Parecord, recorder)], None);
    input
        .start(Some("alsa_input.usb-mic"), 16000)
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !args.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(150));
    let started = Instant::now();
    assert_eq!(input.stop(), [0.5, -0.5]);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop kills the recorder"
    );
    let recorded = std::fs::read_to_string(&args).unwrap_or_default();
    assert_eq!(
        recorded.trim(),
        "--raw --format=s16le --rate=16000 --channels=1 --device=alsa_input.usb-mic"
    );
    assert!(input.stop().is_empty(), "nothing running: nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_meter_reports_the_recorders_level_and_keeps_nothing() {
    let _turn = turn();
    let dir = folder("meter");
    let args = dir.join("args");
    // Four samples of 0x4000 (0.5), then a recorder that runs until it is
    // stopped.
    let recorder = script(
        &dir,
        "parecord",
        &format!(
            "echo \"$@\" > '{}'\nprintf '\\000\\100\\000\\100\\000\\100\\000\\100'\nexec sleep 30",
            args.display()
        ),
    );
    let mut meter = LinuxInputMeter::with_programs(vec![(Recorder::Parecord, recorder)]);
    meter
        .start(Some("alsa_input.usb-mic"))
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut level = 0.0;
    while level == 0.0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        level = meter.level().unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(
        (level - 0.5).abs() < 1e-4,
        "the loudest RMS so far: {level}"
    );
    assert_eq!(
        meter.level(),
        Ok(0.0),
        "a read resets the peak; nothing more was heard"
    );
    let recorded = std::fs::read_to_string(&args).unwrap_or_default();
    assert_eq!(
        recorded.trim(),
        "--raw --format=s16le --rate=16000 --channels=1 --device=alsa_input.usb-mic"
    );
    let started = Instant::now();
    meter.stop();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop kills the recorder"
    );
    assert!(meter.level().is_err(), "stopped: no level");

    // A recorder that exits: the microphone stopped.
    let quitter = script(&dir, "parecord-quits", "printf '\\000\\100'");
    let mut meter = LinuxInputMeter::with_programs(vec![(Recorder::Parecord, quitter)]);
    meter.start(None).unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ended = false;
    while !ended && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        ended = meter.level().is_err();
    }
    assert!(ended, "a recorder that exits is an error, not silence");
    meter.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn speaking_runs_spd_say_until_it_is_said_and_stop_cancels_the_queue() {
    let _turn = turn();
    let dir = folder("tts");
    let log = dir.join("log");
    let spd = script(
        &dir,
        "spd-say",
        &format!(
            "echo \"$*\" >> '{log}'\ncase \"$1\" in\n  -L) printf '  NAME  LANGUAGE  VARIANT\\n  English (America)  en-US  none\\n' ;;\n  -C) ;;\n  *) exec sleep 30 ;;\nesac",
            log = log.display()
        ),
    );
    let mut voice = SpeechDispatcher::with_program(spd);
    assert_eq!(
        voice.voices().first().map(|v| v.language.clone()),
        Some(String::from("en-US"))
    );
    voice
        .speak("Tests pass.", Some("English (America)"), 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(voice.is_speaking());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !std::fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("Tests pass.")
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    voice.stop();
    assert!(!voice.is_speaking());
    let lines = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        lines.contains("-w -r 0 -y English (America) -- Tests pass."),
        "{lines}"
    );
    assert!(
        lines.lines().last().is_some_and(|line| line.trim() == "-C"),
        "the queue is cancelled: {lines}"
    );
    voice
        .speak("  ", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!voice.is_speaking(), "blank text says nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

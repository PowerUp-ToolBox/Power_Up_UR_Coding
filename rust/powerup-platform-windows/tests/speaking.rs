//! The speaking host end to end (#170, DESIGN v2.36), on every OS: a fake
//! speaker program, never a real voice. The text goes in on stdin (never
//! onto a command line), the voice and rate through the environment, and
//! a new utterance or stop ends the one playing.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use powerup_core::platform::SpeechSynthesizer;
use powerup_platform_windows::ProcessSynthesizer;

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|name| {
        Command::new(name)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

fn sandbox() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let folder =
        std::env::temp_dir().join(format!("powerup-speaking-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    folder
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn spoken(folder: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(folder.join("spoken.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

#[test]
fn text_voice_and_rate_reach_the_speaker_and_stop_ends_it() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        eprintln!("skipped: no Python for the fake speaker");
        return;
    };
    let folder = sandbox();
    let script = folder.join("fake_speaker.py");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fake_speaker.py");
    std::fs::copy(source, &script).unwrap_or_else(|error| panic!("{error}"));
    let mut speaker = ProcessSynthesizer::new(
        PathBuf::from(python),
        vec![
            script.to_string_lossy().into_owned(),
            script.to_string_lossy().into_owned(),
        ],
        None,
    );
    assert!(
        speaker.voices().is_empty(),
        "no voice list command, no voices"
    );

    // Quotes, a dollar sign and CJK: nothing is quoted onto a command line.
    let tricky = "Say \"hi\" & $env:PATH; 你好 — long";
    speaker
        .speak(tricky, Some("Microsoft Huihui Desktop"), 0.6)
        .unwrap_or_else(|error| panic!("{error}"));
    wait_for("the first utterance", || spoken(&folder).len() == 1);
    assert!(speaker.is_speaking());
    let first = &spoken(&folder)[0];
    assert_eq!(first["text"], tricky);
    assert_eq!(first["voice"], "Microsoft Huihui Desktop");
    assert_eq!(first["rate"], "2", "ttsRate 0.6 is SAPI +2");

    // A new utterance cuts off the one playing.
    speaker
        .speak("short one", None, 0.5)
        .unwrap_or_else(|error| panic!("{error}"));
    wait_for("the second utterance", || spoken(&folder).len() == 2);
    assert_eq!(spoken(&folder)[1]["voice"], "");
    assert_eq!(spoken(&folder)[1]["rate"], "0");
    wait_for("the short one to finish", || !speaker.is_speaking());

    speaker
        .speak("long again", None, 0.5)
        .unwrap_or_else(|error| panic!("{error}"));
    wait_for("the third utterance", || spoken(&folder).len() == 3);
    let started = Instant::now();
    speaker.stop();
    assert!(!speaker.is_speaking());
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop doesn't wait for the sentence"
    );

    speaker
        .speak("   ", None, 0.5)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(!speaker.is_speaking(), "blank text says nothing");
    let _ = std::fs::remove_dir_all(&folder);
}

/// On the Windows runner: System.Speech lists at least one voice, and the
/// real PowerShell host starts and stops (to no audio device is fine:
/// SAPI then speaks to nothing, and stop still ends it).
#[cfg(windows)]
#[test]
fn sapi_lists_voices_and_starts_and_stops() {
    let mut speaker = ProcessSynthesizer::windows();
    let voices = speaker.voices();
    assert!(!voices.is_empty(), "Windows ships at least one SAPI voice");
    assert!(
        voices.iter().all(|voice| !voice.language.is_empty()),
        "{voices:?}"
    );
    speaker
        .speak(
            "PowerUp speaking test, this sentence is long enough to still be playing.",
            Some(&voices[0].id),
            0.5,
        )
        .unwrap_or_else(|error| panic!("{error}"));
    speaker.stop();
    assert!(!speaker.is_speaking());
}

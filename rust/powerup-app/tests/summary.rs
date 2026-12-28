//! Spoken summaries in the Windows and Linux app (#275, DESIGN v2.65).
//!
//! The runtime half runs against the core's mocks: which replies are sent
//! to the summary worker, the "Summary: …" entry, every fallback to the
//! full reply and every cancel point. The process half runs
//! `summary::run` against a fake `claude` this test writes to a temp
//! folder (`support/fake_summarizer.py`; on Windows an npm-style
//! `claude.cmd` beside it): never a real claude, never the network, and
//! never the app's own lookup (`StdProcesses::resolve`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, Platform, Runtime};
use powerup_app::summary::{self, summary_arguments, SummaryJob, SUMMARY_TIMEOUT};
use powerup_core::config::AppConfig;
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::Voice;
use powerup_core::speech::{spoken_reply, summary_prompt};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

/// 443 Characters (the session trims a reply): past the 350 threshold; a
/// usable summary is under 221.
fn long_reply() -> String {
    "The parser now handles nested lists. "
        .repeat(12)
        .trim_end()
        .to_owned()
}

const SHORT_SUMMARY: &str = "**Fixed** the `parser`; run the tests.";

// MARK: The runtime

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-summary-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        speak_summaries: true,
        summary_model: String::from("haiku"),
        claude_path: Some(String::from("/fake/summarizer")),
        max_spoken_chars: 120,
        ..AppConfig::default()
    };
    configure(&mut config);
    let platform = Platform {
        processes: MockProcesses {
            programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
            ..Default::default()
        },
        audio: MockAudioInput {
            samples: vec![0.1; 16_000],
            ..Default::default()
        },
        controllers: MockControllers::default(),
        speech: MockSynthesizer {
            voices: vec![Voice {
                id: String::from("en-voice"),
                name: String::from("Zira"),
                language: String::from("en-US"),
            }],
            ..Default::default()
        },
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, None);
    runtime.launch();
    runtime
}

fn turn(text: &str) -> HarnessEvent {
    HarnessEvent::TurnCompleted {
        result_text: Some(text.to_owned()),
        cost_usd: None,
        is_error: false,
        detail: String::new(),
    }
}

fn command(runtime: &mut Test, json: Value) -> Vec<UiEvent> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    runtime.command(command)
}

fn spoken(runtime: &Test) -> Vec<String> {
    runtime
        .speech
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Speak { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn summary_entries(runtime: &Test) -> Vec<String> {
    runtime
        .snapshot()
        .entries
        .into_iter()
        .filter(|entry| entry.kind == "system" && entry.text.starts_with("Summary: "))
        .map(|entry| entry.text)
        .collect()
}

fn full(reply: &str) -> String {
    spoken_reply(reply, 120).text
}

/// A long reply with summaries on: the one job it queued.
fn summarizing(runtime: &mut Test) -> SummaryJob {
    let before = spoken(runtime).len();
    runtime.harness_event(turn(&long_reply()));
    assert_eq!(spoken(runtime).len(), before, "nothing is spoken yet");
    let mut jobs = runtime.take_summary_jobs();
    assert_eq!(jobs.len(), 1, "one summary asked for");
    jobs.remove(0)
}

#[test]
fn a_short_reply_is_spoken_in_full_with_no_summary() {
    let mut runtime = runtime("short", |_| {});
    let reply = "Done. The tests pass.";
    runtime.harness_event(turn(reply));
    assert_eq!(spoken(&runtime).last(), Some(&full(reply)));
    assert!(runtime.take_summary_jobs().is_empty());
}

#[test]
fn with_summaries_off_a_long_reply_is_spoken_in_full() {
    let mut runtime = runtime("off", |config| config.speak_summaries = false);
    runtime.harness_event(turn(&long_reply()));
    assert_eq!(spoken(&runtime).last(), Some(&full(&long_reply())));
    assert!(runtime.take_summary_jobs().is_empty());
}

#[test]
fn a_long_reply_asks_for_a_summary_as_the_config_says() {
    let mut runtime = runtime("job", |_| {});
    let job = summarizing(&mut runtime);
    assert_eq!(job.prompt, summary_prompt(&long_reply()));
    assert_eq!(job.model, "haiku");
    assert_eq!(job.claude_path.as_deref(), Some("/fake/summarizer"));
    assert!(!job.cancel.load(Ordering::SeqCst));
    assert_eq!(
        runtime.last_reply(),
        long_reply(),
        "the card keeps the full reply"
    );
}

#[test]
fn a_usable_summary_is_an_entry_and_is_spoken_never_cut() {
    let mut runtime = runtime("usable", |config| config.max_spoken_chars = 10);
    let job = summarizing(&mut runtime);
    runtime.summarized(job.generation, Some(format!("  {SHORT_SUMMARY}\n")));
    assert_eq!(
        summary_entries(&runtime),
        [format!("Summary: {SHORT_SUMMARY}")]
    );
    let expected = spoken_reply(SHORT_SUMMARY, 0).text;
    assert!(expected.len() > 10, "longer than the cut it ignores");
    assert_eq!(spoken(&runtime), [expected]);
    assert!(
        runtime.speech.calls.iter().any(
            |call| matches!(call, Call::Speak { voice: Some(voice), .. } if voice == "en-voice")
        ),
        "a voice for its language"
    );
}

#[test]
fn every_failed_summary_speaks_the_full_reply() {
    let not_shorter = "s".repeat(221);
    let answers = [
        None,
        Some(String::new()),
        Some(String::from(" \n ")),
        Some(not_shorter),
    ];
    for (index, answer) in answers.into_iter().enumerate() {
        let mut runtime = runtime(&format!("fallback-{index}"), |_| {});
        let job = summarizing(&mut runtime);
        runtime.summarized(job.generation, answer.clone());
        assert_eq!(
            spoken(&runtime),
            [full(&long_reply())],
            "{answer:?}: the full reply, cut as set"
        );
        assert!(summary_entries(&runtime).is_empty(), "{answer:?}");
    }
}

#[test]
fn a_summary_that_reads_as_nothing_speaks_the_full_reply() {
    let mut runtime = runtime("markup", |_| {});
    let job = summarizing(&mut runtime);
    runtime.summarized(job.generation, Some(String::from("**")));
    assert_eq!(spoken(&runtime), [full(&long_reply())]);
}

/// The answer arrives after its moment: nothing is spoken (no fallback
/// either), and the job's process was told to stop.
fn assert_dropped(runtime: &mut Test, job: &SummaryJob, what: &str) {
    let before = spoken(runtime).len();
    runtime.summarized(job.generation, Some(String::from(SHORT_SUMMARY)));
    assert_eq!(spoken(runtime).len(), before, "{what}: nothing spoken");
    assert!(summary_entries(runtime).is_empty(), "{what}: no entry");
    assert!(job.cancel.load(Ordering::SeqCst), "{what}: cancelled");
}

#[test]
fn a_summary_is_dropped_after_its_moment() {
    let cases: [(&str, Value); 4] = [
        (
            "a new turn",
            json!({"type": "intent", "name": "sendPrompt", "text": "next"}),
        ),
        (
            "new session",
            json!({"type": "intent", "name": "newSession"}),
        ),
        (
            "stop speaking",
            json!({"type": "intent", "name": "stopSpeaking"}),
        ),
        ("a capture", json!({"type": "toggleVoice", "mode": "send"})),
    ];
    for (index, (what, json)) in cases.into_iter().enumerate() {
        let mut runtime = runtime(&format!("dropped-{index}"), |_| {});
        let job = summarizing(&mut runtime);
        command(&mut runtime, json);
        assert_dropped(&mut runtime, &job, what);
    }
}

#[test]
fn spoken_replies_turned_off_drop_the_summary() {
    let mut settings = runtime("tts-off", |_| {});
    let job = summarizing(&mut settings);
    command(
        &mut settings,
        json!({"type": "updateSettings", "changes": [{"key": "ttsEnabled", "value": false}]}),
    );
    assert_dropped(&mut settings, &job, "settings");

    let mut toggled = runtime("toggle-tts", |_| {});
    let job = summarizing(&mut toggled);
    command(&mut toggled, json!({"type": "intent", "name": "toggleTTS"}));
    assert_dropped(&mut toggled, &job, "toggle speech");
}

#[test]
fn a_newer_long_reply_supersedes_the_older_summary() {
    let mut runtime = runtime("stale", |_| {});
    let first = summarizing(&mut runtime);
    let second = summarizing(&mut runtime);
    assert!(first.cancel.load(Ordering::SeqCst), "the first is stopped");
    assert_dropped(&mut runtime, &first, "stale");
    runtime.summarized(second.generation, Some(String::from("Second.")));
    assert_eq!(summary_entries(&runtime), ["Summary: Second."]);
    // Answered once: a repeat does nothing.
    let before = spoken(&runtime).len();
    runtime.summarized(second.generation, Some(String::from("Second.")));
    assert_eq!(spoken(&runtime).len(), before);
}

#[test]
fn replay_reads_the_full_reply_and_asks_for_no_summary() {
    let mut runtime = runtime("replay", |_| {});
    let job = summarizing(&mut runtime);
    runtime.summarized(job.generation, Some(String::from("Short.")));
    command(
        &mut runtime,
        json!({"type": "intent", "name": "replayLastReply"}),
    );
    assert_eq!(spoken(&runtime).last(), Some(&full(&long_reply())));
    assert!(runtime.take_summary_jobs().is_empty());
}

#[test]
fn the_setting_is_read_and_written_through_settings() {
    let mut runtime = runtime("setting", |config| config.speak_summaries = false);
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "speakSummaries", "value": true}]}),
    );
    assert!(runtime.config().speak_summaries);
    let values =
        serde_json::to_value(runtime.settings(Vec::new()).values).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(values["speakSummaries"], true);
    let wrong: Result<UiCommand, _> = serde_json::from_value(
        json!({"type": "updateSettings", "changes": [{"key": "speakSummaries", "value": "yes"}]}),
    );
    assert!(wrong.is_err(), "a toggle takes a boolean");
}

#[test]
fn the_shutdown_stops_a_running_summary() {
    let mut runtime = runtime("shutdown", |_| {});
    let job = summarizing(&mut runtime);
    runtime.shutdown();
    assert!(job.cancel.load(Ordering::SeqCst));
}

// MARK: The process

/// One process test at a time. Each writes a script and then runs one. On
/// Linux, another test's fork can briefly hold that script open for
/// writing, so the exec fails with ETXTBSY. Taking turns avoids the race.
static TURN: Mutex<()> = Mutex::new(());

fn turn_lock() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Sandbox(PathBuf);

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

/// The fake as `claude` in a fresh folder, in `mode`: a script with a
/// shebang, or on Windows a batch shim beside the Python file, as npm
/// installs one. `None` without Python (never on CI).
fn install(name: &str, mode: &str, summary: &str) -> Option<(Sandbox, PathBuf)> {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        return None;
    };
    let folder = std::env::temp_dir().join(format!(
        "powerup-app-summarizer-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/support/fake_summarizer.py"
    );
    let body = std::fs::read_to_string(source).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(folder.join("mode.txt"), mode).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(folder.join("summary.txt"), summary).unwrap_or_else(|e| panic!("{e}"));
    let binary = if cfg!(windows) {
        std::fs::write(folder.join("fake_summarizer.py"), body).unwrap_or_else(|e| panic!("{e}"));
        let shim = folder.join("claude.cmd");
        std::fs::write(
            &shim,
            format!("@{python} \"%~dp0fake_summarizer.py\" %*\r\n"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        shim
    } else {
        let script = folder.join("claude");
        std::fs::write(&script, format!("#!/usr/bin/env {python}\n{body}"))
            .unwrap_or_else(|e| panic!("{e}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        script
    };
    Some((Sandbox(folder), binary))
}

fn job(binary: &Path, prompt: &str, model: &str) -> SummaryJob {
    SummaryJob {
        generation: 1,
        prompt: prompt.to_owned(),
        model: model.to_owned(),
        // Padded, as a hand-edited config might hold it.
        claude_path: Some(format!(" {} ", binary.display())),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

/// Never the real lookup: a test that reaches it fails.
fn no_lookup() -> Option<PathBuf> {
    panic!("a summary test never looks claude up")
}

fn read(folder: &Path, name: &str) -> String {
    std::fs::read_to_string(folder.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[cfg(unix)]
fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid.trim()])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Whether `pid` still runs after up to 5 s. On Windows it is the python
/// under `claude.cmd`, ended through the summary's Job Object (DESIGN
/// v2.69 C), and a job's kill finishes asynchronously, so it is polled.
#[cfg(windows)]
fn alive(pid: &str) -> bool {
    let pid = pid.trim();
    let filter = format!("PID eq {pid}");
    let quoted = format!("\"{pid}\"");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let listed = Command::new("tasklist")
            .args(["/FI", &filter, "/NH", "/FO", "CSV"])
            .output()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains(&quoted));
        if !listed || Instant::now() >= deadline {
            return listed;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_summary_is_the_fakes_answer_to_the_prompt() {
    let _turn = turn_lock();
    let Some((sandbox, binary)) = install("ok", "ok", "Fixed the parser — 测试通过。")
    else {
        return;
    };
    let prompt = summary_prompt(&format!("{}\n\u{2014} 完成", long_reply()));
    let answer = summary::run(&job(&binary, &prompt, "haiku"), no_lookup, SUMMARY_TIMEOUT);
    assert_eq!(answer.as_deref(), Some("Fixed the parser — 测试通过。"));
    let argv: Vec<String> =
        serde_json::from_str(&read(&sandbox.0, "argv.json")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(argv, summary_arguments("haiku"));
    assert_eq!(read(&sandbox.0, "stdin.txt"), prompt, "byte for byte");
    let cwd = PathBuf::from(read(&sandbox.0, "cwd.txt"));
    let temp = std::env::temp_dir();
    let same = |a: &Path, b: &Path| {
        a.canonicalize()
            .ok()
            .zip(b.canonicalize().ok())
            .is_some_and(|(a, b)| a == b)
    };
    assert!(same(&cwd, &temp), "in the temp folder: {}", cwd.display());
}

#[test]
fn a_failed_exit_is_no_summary() {
    let _turn = turn_lock();
    let Some((_sandbox, binary)) = install("fail", "fail", "Half a summary") else {
        return;
    };
    assert_eq!(
        summary::run(&job(&binary, "p", "haiku"), no_lookup, SUMMARY_TIMEOUT),
        None
    );
}

#[test]
fn an_empty_answer_reaches_the_runtimes_check() {
    let _turn = turn_lock();
    let Some((_sandbox, binary)) = install("empty", "empty", "") else {
        return;
    };
    assert_eq!(
        summary::run(&job(&binary, "p", "haiku"), no_lookup, SUMMARY_TIMEOUT).as_deref(),
        Some("")
    );
}

#[test]
fn no_binary_is_no_summary() {
    let missing = SummaryJob {
        claude_path: Some(String::from("/no/such/claude")),
        ..job(Path::new("/no/such/claude"), "p", "haiku")
    };
    assert_eq!(summary::run(&missing, || None, SUMMARY_TIMEOUT), None);
    let unset = SummaryJob {
        claude_path: None,
        ..missing
    };
    assert_eq!(summary::run(&unset, || None, SUMMARY_TIMEOUT), None);
}

#[test]
fn a_slow_summary_is_killed_at_the_deadline() {
    let _turn = turn_lock();
    let Some((sandbox, binary)) = install("slow", "sleep", "late") else {
        return;
    };
    let started = Instant::now();
    let answer = summary::run(
        &job(&binary, "p", "haiku"),
        no_lookup,
        Duration::from_millis(1500),
    );
    assert_eq!(answer, None);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "well before the fake's sleep ends: {:?}",
        started.elapsed()
    );
    assert!(!alive(&read(&sandbox.0, "pid.txt")), "the child is gone");
}

#[test]
fn a_cancelled_summary_is_killed() {
    let _turn = turn_lock();
    let Some((sandbox, binary)) = install("cancel", "sleep", "late") else {
        return;
    };
    let job = job(&binary, "p", "haiku");
    let cancel = Arc::clone(&job.cancel);
    let pid = sandbox.0.join("pid.txt");
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !pid.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        cancel.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    assert_eq!(summary::run(&job, no_lookup, SUMMARY_TIMEOUT), None);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
    let _ = canceller.join();
    assert!(!alive(&read(&sandbox.0, "pid.txt")), "the child is gone");
}

/// #213: a summarizer that stops reading. The prompt is larger than a pipe
/// buffer, so the write must fail; Rust ignores SIGPIPE, so the failure is
/// an error that is swallowed and this test process lives on.
#[test]
fn a_summarizer_that_stops_reading_is_no_summary_and_no_crash() {
    let _turn = turn_lock();
    let Some((_sandbox, binary)) = install("deaf", "deaf", "never") else {
        return;
    };
    let prompt = summary_prompt(&"x".repeat(256 * 1024));
    assert!(prompt.len() > 64 * 1024);
    assert_eq!(
        summary::run(&job(&binary, &prompt, "haiku"), no_lookup, SUMMARY_TIMEOUT),
        None
    );
}

/// Windows: std refuses a batch-file argument it can't escape safely. That
/// is a spawn error, so no summary (the full reply is spoken), and the
/// shim never runs.
#[cfg(windows)]
#[test]
fn a_model_the_shim_cant_take_is_no_summary() {
    let _turn = turn_lock();
    let Some((sandbox, binary)) = install("odd-model", "ok", "never") else {
        return;
    };
    assert_eq!(
        summary::run(
            &job(&binary, "p", "haiku\nsonnet"),
            no_lookup,
            SUMMARY_TIMEOUT
        ),
        None
    );
    assert!(!sandbox.0.join("argv.json").exists());
}

/// The two halves together: a long reply's job run against the fake, and
/// its answer handed back as the app's worker does.
#[test]
fn a_long_reply_is_summarized_end_to_end() {
    let _turn = turn_lock();
    let Some((_sandbox, binary)) = install("end-to-end", "ok", SHORT_SUMMARY) else {
        return;
    };
    let path = binary.display().to_string();
    let mut runtime = runtime("end-to-end", |config| config.claude_path = Some(path));
    let job = summarizing(&mut runtime);
    let answer = summary::run(&job, no_lookup, SUMMARY_TIMEOUT);
    runtime.summarized(job.generation, answer);
    assert_eq!(
        summary_entries(&runtime),
        [format!("Summary: {SHORT_SUMMARY}")]
    );
    assert_eq!(spoken(&runtime), [spoken_reply(SHORT_SUMMARY, 0).text]);
}

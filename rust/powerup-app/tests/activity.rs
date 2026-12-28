//! The activity feed through the runtime (#256, DESIGN v2.57), against the
//! core's mocks: each press of the slot's pad or a key makes one line, a
//! hold makes its line when the recognizer answers, a remote press names
//! the target and a failed remote job is a line of its own. The mic button
//! and test mode make none. The window gets the feed as an `activity`
//! event and in the snapshot.
//!
//! No test here registers a remote worker: remote jobs wait in the runtime
//! and are read with `take_remote_jobs`, so nothing finds or runs cmux.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent, VoiceMode};
use powerup_app::remote::{RemoteJob, RemoteOutcome};
use powerup_app::runtime::{placed_folder, set_action, Platform, Runtime};
use powerup_core::action::Action;
use powerup_core::config::AppConfig;
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{
    MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::{ConnectedDevice, ControllerEvent};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const PAD: &str = "dualsense/DualSense";

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    let folder = std::env::temp_dir().join(format!(
        "powerup-app-activity-{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        tts_enabled: false,
        keyboard_keys_enabled: true,
        ..AppConfig::default()
    };
    set_action(
        &mut config,
        "dualsense",
        "dpadUp",
        Action::SendPrompt(String::from("Continue")),
    );
    set_action(&mut config, "keyboard", "f19", Action::None);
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
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, None);
    runtime.launch();
    connect(&mut runtime);
    runtime
}

fn remote(name: &str) -> Test {
    runtime(name, |config| {
        config.control_mode = String::from("remote");
        config.remote_target_kind = String::from("cmux");
        config.remote_cmux_workspace = Some(String::from("workspace:11"));
    })
}

fn connect(runtime: &mut Test) {
    let pad = ConnectedDevice {
        id: PAD.to_owned(),
        profile_id: String::from("dualsense"),
        display_name: String::from("DualSense"),
        ..Default::default()
    };
    runtime.controllers.devices.insert(0, pad.clone());
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Connected(pad));
    runtime.poll();
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn press(runtime: &mut Test, control: &str, pressed: bool) -> Vec<Value> {
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Control {
            device: PAD.to_owned(),
            control: control.to_owned(),
            pressed,
        });
    wire(&runtime.poll())
}

fn tap(runtime: &mut Test, control: &str) -> Vec<Value> {
    let mut events = press(runtime, control, true);
    events.extend(press(runtime, control, false));
    events
}

/// The feed's lines as the snapshot gives them, newest first.
fn lines(runtime: &Test) -> Vec<String> {
    runtime
        .snapshot()
        .activity
        .iter()
        .map(|entry| entry.line.clone())
        .collect()
}

fn activity_events(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|event| event["type"] == "activity")
        .collect()
}

#[test]
fn a_talk_hold_is_recorded_when_its_words_are_sent() {
    let mut runtime = runtime("talk", |_| {});
    press(&mut runtime, "r2", true);
    press(&mut runtime, "r2", false);
    assert!(
        lines(&runtime).is_empty(),
        "nothing until the recognizer answers"
    );
    assert!(runtime.take_job().is_some());
    let events = wire(&runtime.transcribed(VoiceMode::Send, Ok(String::from("Run the tests"))));
    assert_eq!(
        lines(&runtime),
        ["R2 Trigger · Talk → sent \"Run the tests\" to Claude Code"]
    );
    let sent = activity_events(&events);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["entries"][0],
        json!({
            "kind": "press",
            "control": "R2 Trigger",
            "action": "Talk",
            "result": "sent \"Run the tests\" to Claude Code",
            "line": "R2 Trigger · Talk → sent \"Run the tests\" to Claude Code",
        })
    );
}

#[test]
fn a_dictate_hold_and_a_hold_that_heard_nothing() {
    let mut runtime = runtime("dictate", |_| {});
    press(&mut runtime, "l2", true);
    press(&mut runtime, "l2", false);
    runtime.transcribed(VoiceMode::Draft, Ok(String::from("fix the bug")));
    press(&mut runtime, "r2", true);
    press(&mut runtime, "r2", false);
    runtime.transcribed(VoiceMode::Send, Ok(String::from("  ")));
    assert_eq!(
        lines(&runtime),
        [
            "R2 Trigger · Talk → heard nothing",
            "L2 Trigger · Dictate → put \"fix the bug\" in the prompt box",
        ]
    );
}

#[test]
fn two_holds_are_cancelled() {
    let mut runtime = runtime("cancel", |_| {});
    press(&mut runtime, "r2", true);
    press(&mut runtime, "l2", true);
    press(&mut runtime, "r2", false);
    press(&mut runtime, "l2", false);
    assert_eq!(
        lines(&runtime),
        ["R2 Trigger · Talk → cancelled — two holds at once"]
    );
}

#[test]
fn send_prompt_approve_and_interrupt() {
    let mut runtime = runtime("presses", |_| {});
    tap(&mut runtime, "dpadUp");
    assert_eq!(
        lines(&runtime)[0],
        "D-Pad Up · Send prompt → sent \"Continue\" to Claude Code"
    );
    runtime.harness_event(HarnessEvent::PermissionRequest {
        id: String::from("perm-1"),
        name: String::from("Edit"),
        kind: String::from("edit"),
        detail: String::from("src/main.rs"),
    });
    tap(&mut runtime, "cross");
    assert_eq!(lines(&runtime)[0], "Cross (✕) · Approve → answered \"Yes\"");
    tap(&mut runtime, "circle");
    assert_eq!(
        lines(&runtime)[0],
        "Circle (○) · Interrupt → interrupted Claude Code"
    );
    assert_eq!(lines(&runtime).len(), 3, "a release makes no line");
}

#[test]
fn a_control_or_key_with_no_job_says_so() {
    let mut runtime = runtime("unmapped", |_| {});
    tap(&mut runtime, "ps");
    runtime.key_event("f19", true);
    runtime.key_event("f19", false);
    assert_eq!(
        lines(&runtime),
        ["F19 · has no job yet", "PS Button · has no job yet"]
    );
}

#[test]
fn a_mapped_media_key_records_one_line_and_an_unmapped_one_none() {
    let mut runtime = runtime("media", |config| {
        config.media_keys_enabled = true;
        set_action(config, "media-keys", "next-track", Action::Interrupt);
    });
    runtime.media_key_event("play-pause", true);
    runtime.media_key_event("play-pause", false);
    assert!(
        lines(&runtime).is_empty(),
        "an unmapped media key is never taken, so it says nothing (DESIGN v2.62 B)"
    );
    runtime.media_key_event("next-track", true);
    runtime.media_key_event("next-track", false);
    assert_eq!(lines(&runtime).len(), 1, "{:?}", lines(&runtime));
    assert!(
        lines(&runtime)[0].starts_with("Next Track · Interrupt"),
        "{:?}",
        lines(&runtime)
    );
}

#[test]
fn the_mic_button_and_test_mode_make_no_entry() {
    let mut runtime = runtime("quiet", |_| {});
    let toggle = |runtime: &mut Test| {
        let command: UiCommand =
            serde_json::from_value(json!({"type": "toggleVoice", "mode": "send"}))
                .unwrap_or_else(|e| panic!("{e}"));
        runtime.command(command);
    };
    toggle(&mut runtime);
    toggle(&mut runtime);
    runtime.transcribed(VoiceMode::Send, Ok(String::from("Hello")));
    let command: UiCommand = serde_json::from_value(json!({"type": "setTestMode", "on": true}))
        .unwrap_or_else(|e| panic!("{e}"));
    runtime.command(command);
    tap(&mut runtime, "ps");
    tap(&mut runtime, "dpadUp");
    press(&mut runtime, "r2", true);
    runtime.key_event("f19", true);
    assert!(lines(&runtime).is_empty(), "{:?}", lines(&runtime));
}

#[test]
fn a_remote_press_names_the_target_and_a_failed_job_is_its_own_line() {
    let mut runtime = remote("remote");
    tap(&mut runtime, "dpadUp");
    tap(&mut runtime, "circle");
    assert_eq!(
        lines(&runtime),
        [
            "Circle (○) · Interrupt → pressed Esc in cmux ws 11",
            "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 11",
        ]
    );
    let jobs = runtime.take_remote_jobs();
    assert!(
        jobs.iter().any(
            |job| matches!(job, RemoteJob::Text { text, submit: true, .. } if text == "Continue")
        ),
        "{jobs:?}"
    );
    let events = wire(&runtime.remote_done(RemoteOutcome::Done {
        result: Err(String::from("Couldn't find the cmux CLI.")),
        restore_token: None,
    }));
    assert_eq!(
        lines(&runtime)[0],
        "Remote Control · cmux ws 11 → Couldn't find the cmux CLI."
    );
    assert_eq!(activity_events(&events)[0]["entries"][0]["kind"], "failure");
    assert_eq!(
        lines(&runtime).len(),
        3,
        "the job's Error note makes no second failure line (DESIGN v2.59 F)"
    );
}

/// DESIGN v2.59 F: the window draws no transcript, so an Error note made
/// while no press is open is its own failure line, naming where input goes.
#[test]
fn an_error_outside_a_press_is_a_failure_line() {
    let mut runtime = runtime("error-note", |_| {});
    let missing = format!("/powerup-no-such-folder-{}", std::process::id());
    let events = command(
        &mut runtime,
        json!({"type": "adoptProject", "path": missing.clone()}),
    );
    let expected = format!("Claude Code · {missing} isn't a folder PowerUp can open.");
    assert_eq!(lines(&runtime), std::slice::from_ref(&expected));
    let feed = activity_events(&events);
    assert_eq!(feed.len(), 1, "{events:?}");
    assert_eq!(feed[0]["entries"][0]["kind"], "failure");
    assert_eq!(feed[0]["entries"][0]["line"], expected.as_str());

    let mut runtime = remote("error-note-remote");
    command(
        &mut runtime,
        json!({"type": "adoptProject", "path": missing.clone()}),
    );
    assert_eq!(
        lines(&runtime),
        [format!(
            "cmux ws 11 · {missing} isn't a folder PowerUp can open."
        )],
        "remote mode names the remote target, not the harness"
    );
}

/// An error inside a press is that press's result, not a second line; an
/// error at launch (here: the ACP agent can't start) is a line of its own.
#[test]
fn a_press_error_is_its_result_and_a_launch_error_its_own_line() {
    let mut runtime = runtime("error-press", |config| {
        config.harness_kind = String::from("acp");
    });
    let launched = lines(&runtime);
    assert_eq!(launched.len(), 1, "{launched:?}");
    assert!(launched[0].starts_with("opencode (ACP) · "), "{launched:?}");
    tap(&mut runtime, "dpadUp");
    let after = lines(&runtime);
    assert_eq!(after.len(), 2, "{after:?}");
    assert!(
        after[0].starts_with("D-Pad Up · Send prompt → "),
        "{after:?}"
    );
}

#[test]
fn a_remote_dictation_is_typed_into_the_target() {
    let mut runtime = remote("remote-draft");
    press(&mut runtime, "l2", true);
    press(&mut runtime, "l2", false);
    runtime.transcribed(VoiceMode::Draft, Ok(String::from("review this")));
    assert_eq!(
        lines(&runtime),
        ["L2 Trigger · Dictate → typed \"review this\" into cmux ws 11"]
    );
}

#[test]
fn the_feed_keeps_the_newest_twenty() {
    let mut runtime = runtime("cap", |_| {});
    for _ in 0..25 {
        tap(&mut runtime, "ps");
    }
    tap(&mut runtime, "dpadUp");
    let feed = runtime.snapshot().activity;
    assert_eq!(feed.len(), 20);
    assert_eq!(feed[0].control, "D-Pad Up");
}

fn command(runtime: &mut Test, value: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

#[test]
fn send_prompt_box_is_recorded_when_the_window_answers() {
    // Remote mode, the box empty: Enter in the target, named.
    let mut remote = remote("send-draft-remote");
    let events = tap(&mut remote, "l1");
    assert!(events.iter().any(|event| event["type"] == "sendDraft"));
    assert!(
        lines(&remote).is_empty(),
        "nothing until the window answers"
    );
    command(&mut remote, json!({"type": "nothingToSend"}));
    assert_eq!(
        lines(&remote),
        ["L1 Bumper · Send prompt box → pressed Enter in cmux ws 11"]
    );

    // Built-in mode, words in the box but no folder yet: the web view
    // answers nothingToSend too, and the line says why.
    let mut no_folder = runtime("send-draft-no-folder", |config| {
        config.project_dir = None;
    });
    tap(&mut no_folder, "l1");
    command(&mut no_folder, json!({"type": "nothingToSend"}));
    assert_eq!(
        lines(&no_folder),
        ["L1 Bumper · Send prompt box → choose a project folder first"]
    );

    // Built-in mode, the box empty: refused, never "sent".
    let mut runtime = runtime("send-draft-empty", |_| {});
    tap(&mut runtime, "l1");
    command(&mut runtime, json!({"type": "nothingToSend"}));
    assert_eq!(
        lines(&runtime),
        ["L1 Bumper · Send prompt box → the prompt box is empty"]
    );

    // Built-in mode, words in the box: what the box held, sent.
    tap(&mut runtime, "l1");
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "Fix it"}),
    );
    assert_eq!(
        lines(&runtime)[0],
        "L1 Bumper · Send prompt box → sent \"Fix it\" to Claude Code"
    );

    // The Send button with no press waiting makes no line.
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "Again"}),
    );
    assert_eq!(lines(&runtime).len(), 2, "{:?}", lines(&runtime));
}

#[test]
fn a_failed_job_names_the_target_it_was_sent_to() {
    let mut runtime = remote("failure-target");
    tap(&mut runtime, "dpadUp");
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "remoteCmuxWorkspace", "value": "workspace:3"}
        ]}),
    );
    runtime.remote_done(RemoteOutcome::Done {
        result: Err(String::from("cmux said no.")),
        restore_token: None,
    });
    assert_eq!(
        lines(&runtime)[0],
        "Remote Control · cmux ws 11 → cmux said no."
    );
    tap(&mut runtime, "dpadUp");
    assert_eq!(
        lines(&runtime)[0],
        "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 3",
        "the next press goes to the new target"
    );
}

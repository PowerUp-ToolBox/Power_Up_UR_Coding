//! Remote Control through the runtime (#257, DESIGN v2.56), against the
//! core's mocks: the session's remote effects become jobs with the target
//! as the config said when they were queued, a failed job is an error
//! bubble and the two-buzz cue, the two AppState rules copied here (remote
//! draft dictation, the empty-box Enter), and Settings → Where Input
//! Goes' remote values.
//!
//! No test here registers a remote worker: the jobs wait in the runtime
//! and are read with `take_remote_jobs`, so nothing finds or runs cmux and
//! nothing types into a real window.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{Setting, UiCommand, UiEvent, UiRemoteCmux, UiWorkspace, VoiceMode};
use powerup_app::remote::{RemoteJob, RemoteOutcome, RemoteTarget, Route};
use powerup_app::runtime::{
    placed_folder, Platform, Runtime, REMOTE_DICTATED, REMOTE_ENTER_SENT, REMOTE_FAILED,
};
use powerup_core::config::AppConfig;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::{ConnectedDevice, ControllerEvent};
use powerup_core::session::RemoteKey;
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const PAD: &str = "dualsense/DualSense";

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-remote-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        tts_enabled: false,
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
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, None);
    runtime.launch();
    runtime
}

fn remote(name: &str) -> Test {
    runtime(name, |config| {
        config.control_mode = String::from("remote");
        config.remote_target_kind = String::from("cmux");
        config.remote_cmux_workspace = Some(String::from("workspace:3"));
    })
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn command(runtime: &mut Test, json: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

fn intent(runtime: &mut Test, name: &str) -> Vec<Value> {
    command(runtime, json!({"type": "intent", "name": name}))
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

fn rumbles(runtime: &Test) -> usize {
    runtime
        .controllers
        .calls
        .iter()
        .filter(|call| matches!(call, Call::Rumble { .. }))
        .count()
}

fn bubbles(events: &[Value], kind: &str) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["type"] == "entry" && event["entry"]["kind"] == kind)
        .map(|event| {
            event["entry"]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn pinned() -> RemoteTarget {
    RemoteTarget {
        route: Route::Cmux,
        workspace: Some(String::from("workspace:3")),
        surface: None,
        password: None,
        typing: None,
    }
}

fn text(text: &str, submit: bool) -> RemoteJob {
    RemoteJob::Text {
        text: text.to_owned(),
        submit,
        target: pinned(),
    }
}

fn key(key: RemoteKey) -> RemoteJob {
    RemoteJob::Key {
        key,
        target: pinned(),
    }
}

#[test]
fn remote_mode_turns_prompts_and_buttons_into_jobs() {
    let mut runtime = remote("jobs");
    assert_eq!(
        runtime.take_remote_jobs(),
        [RemoteJob::Refresh { target: pinned() }],
        "a remote-mode launch looks for cmux"
    );
    assert!(
        !runtime
            .host
            .calls
            .iter()
            .any(|call| matches!(call, Call::Spawn(_))),
        "remote mode starts no session of its own"
    );

    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "run the tests"}),
    );
    intent(&mut runtime, "approve");
    intent(&mut runtime, "reject");
    intent(&mut runtime, "interrupt");
    intent(&mut runtime, "cyclePermissionMode");
    intent(&mut runtime, "newSession");
    assert_eq!(
        runtime.take_remote_jobs(),
        [
            text("run the tests", true),
            key(RemoteKey::Enter),
            key(RemoteKey::Escape),
            key(RemoteKey::Escape),
            key(RemoteKey::ShiftTab),
            text("/clear", true),
        ]
    );
    assert!(runtime.take_remote_jobs().is_empty(), "taken once");

    // Auto-submit off: the prompt is typed and left for Enter.
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "remoteAutoSubmit", "value": false}]}),
    );
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "review this"}),
    );
    assert_eq!(runtime.take_remote_jobs(), [text("review this", false)]);
}

#[test]
fn a_job_keeps_the_target_it_was_queued_with() {
    let mut runtime = remote("target");
    runtime.take_remote_jobs();
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "remoteTargetKind", "value": "app"},
            {"key": "remoteAppBundleId", "value": "  wezterm-gui "},
        ]}),
    );
    intent(&mut runtime, "approve");
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "remoteTargetKind", "value": "frontmost"}]}),
    );
    intent(&mut runtime, "approve");
    let jobs = runtime.take_remote_jobs();
    let routes: Vec<Route> = jobs
        .iter()
        .map(|job| match job {
            RemoteJob::Key { target, .. } => target.route.clone(),
            other => panic!("a key job: {other:?}"),
        })
        .collect();
    assert_eq!(
        routes,
        [
            Route::Injection(Some(String::from("wezterm-gui"))),
            Route::Injection(None),
        ]
    );
}

#[test]
fn switching_to_remote_stops_the_session_and_looks_for_cmux() {
    let mut runtime = runtime("switch", |_| {});
    assert!(
        runtime
            .host
            .calls
            .iter()
            .any(|call| matches!(call, Call::Spawn(_))),
        "built-in mode starts its session"
    );
    assert!(runtime.take_remote_jobs().is_empty());
    let calls = runtime.host.calls.len();
    let events = command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "controlMode", "value": "remote"}]}),
    );
    assert!(
        runtime.host.calls[calls..]
            .iter()
            .any(|call| matches!(call, Call::CloseStdin(_) | Call::Terminate(_))),
        "our own session stops: {:?}",
        &runtime.host.calls[calls..]
    );
    assert!(matches!(
        runtime.take_remote_jobs().as_slice(),
        [RemoteJob::Refresh { .. }]
    ));
    assert!(bubbles(&events, "system")
        .iter()
        .any(|text| text.starts_with("Remote control mode")));
    assert_eq!(runtime.snapshot().status.control_mode, "remote");
}

#[test]
fn a_failed_job_is_an_error_bubble_and_two_buzzes() {
    let mut runtime = remote("failed");
    connect(&mut runtime);
    let before = rumbles(&runtime);
    let events = wire(&runtime.remote_done(RemoteOutcome::Done {
        result: Err(String::from(
            "Sending text to cmux failed — cmux isn’t running.",
        )),
        restore_token: None,
    }));
    assert_eq!(
        bubbles(&events, "error"),
        ["Sending text to cmux failed — cmux isn’t running."]
    );
    assert_eq!(rumbles(&runtime), before + 1, "the first buzz at once");
    std::thread::sleep(std::time::Duration::from_millis(160));
    runtime.poll();
    assert_eq!(rumbles(&runtime), before + 2, "the second from poll");

    let events = wire(&runtime.remote_done(RemoteOutcome::Done {
        result: Err(String::from("  ")),
        restore_token: None,
    }));
    assert_eq!(bubbles(&events, "error"), [REMOTE_FAILED]);

    let quiet = rumbles(&runtime);
    let events = wire(&runtime.remote_done(RemoteOutcome::Done {
        result: Ok(()),
        restore_token: Some(String::from("token")),
    }));
    assert!(bubbles(&events, "error").is_empty());
    assert_eq!(rumbles(&runtime), quiet, "success is silent");
}

#[test]
fn a_status_check_updates_settings_remote() {
    let mut runtime = remote("status");
    let shown = runtime.settings(Vec::new()).remote;
    assert!(!shown.cmux.checked);
    let cmux = UiRemoteCmux {
        checked: true,
        available: true,
        workspaces: vec![UiWorkspace {
            reference: String::from("workspace:3"),
            title: String::from("Build the app"),
            selected: true,
        }],
        detail: None,
    };
    let events = wire(&runtime.remote_done(RemoteOutcome::Status(cmux.clone())));
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let again = wire(&runtime.remote_done(RemoteOutcome::Status(cmux.clone())));
    assert!(
        !again.iter().any(|event| event["type"] == "settingsChanged"),
        "nothing changed: no refresh"
    );
    let settings =
        serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        settings["remote"]["cmux"]["workspaces"][0]["reference"],
        "workspace:3"
    );
    let kinds: Vec<&str> = settings["remote"]["targets"]
        .as_array()
        .unwrap_or_else(|| panic!("targets"))
        .iter()
        .map(|target| target["kind"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(kinds, ["cmux", "app", "frontmost"]);
    assert_eq!(settings["remote"]["targets"][0]["available"], true);

    command(&mut runtime, json!({"type": "refreshRemote"}));
    assert!(matches!(
        runtime.take_remote_jobs().last(),
        Some(RemoteJob::Refresh { .. })
    ));
}

#[test]
fn remote_draft_dictation_types_without_enter() {
    let mut runtime = remote("draft");
    connect(&mut runtime);
    runtime.take_remote_jobs();
    command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    assert!(
        runtime.take_job().is_some(),
        "the capture went to the recognizer"
    );
    let before = rumbles(&runtime);
    let events = wire(&runtime.transcribed(VoiceMode::Draft, Ok(String::from("fix the bug"))));
    assert_eq!(runtime.take_remote_jobs(), [text("fix the bug", false)]);
    assert_eq!(
        bubbles(&events, "system"),
        [format!("{REMOTE_DICTATED} fix the bug")]
    );
    assert!(
        !events.iter().any(|event| event["type"] == "dictated"),
        "the local prompt box is left alone"
    );
    assert_eq!(rumbles(&runtime), before + 1, "the capture cue");

    // Built-in mode: the words go to the prompt box as before.
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "controlMode", "value": "builtin"}]}),
    );
    command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    let events = wire(&runtime.transcribed(VoiceMode::Draft, Ok(String::from("hello"))));
    assert!(events.iter().any(|event| event["type"] == "dictated"));
    assert!(runtime.take_remote_jobs().is_empty());
}

/// HK-038: where a draft's words go is decided when the hold starts, not
/// when the transcript arrives (macOS `pttDraftTargetsRemote`).
#[test]
fn a_draft_goes_where_its_hold_began() {
    let set_mode = |runtime: &mut Test, mode: &str| {
        command(
            runtime,
            json!({"type": "updateSettings", "changes": [{"key": "controlMode", "value": mode}]}),
        );
    };
    let toggle = |runtime: &mut Test| {
        command(runtime, json!({"type": "toggleVoice", "mode": "draft"}));
    };

    // Began in remote mode, switched to built-in mid-hold: still typed
    // into the target.
    let mut began_remote = remote("draft-began-remote");
    connect(&mut began_remote);
    toggle(&mut began_remote);
    set_mode(&mut began_remote, "builtin");
    toggle(&mut began_remote);
    assert!(
        began_remote.take_job().is_some(),
        "the capture went to the recognizer"
    );
    began_remote.take_remote_jobs();
    let events = wire(&began_remote.transcribed(VoiceMode::Draft, Ok(String::from("fix the bug"))));
    assert_eq!(
        began_remote.take_remote_jobs(),
        [text("fix the bug", false)]
    );
    assert!(
        !events.iter().any(|event| event["type"] == "dictated"),
        "the local prompt box is left alone"
    );

    // Began in built-in mode, switched to remote mid-hold: the prompt box.
    let mut runtime = runtime("draft-began-builtin", |_| {});
    connect(&mut runtime);
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "remoteTargetKind", "value": "cmux"},
            {"key": "remoteCmuxWorkspace", "value": "workspace:3"},
        ]}),
    );
    toggle(&mut runtime);
    set_mode(&mut runtime, "remote");
    toggle(&mut runtime);
    assert!(
        runtime.take_job().is_some(),
        "the capture went to the recognizer"
    );
    runtime.take_remote_jobs();
    let events = wire(&runtime.transcribed(VoiceMode::Draft, Ok(String::from("hello"))));
    assert!(events.iter().any(|event| event["type"] == "dictated"));
    assert!(runtime.take_remote_jobs().is_empty());
}

/// Remote mode needs no project folder: a prompt still becomes a job.
#[test]
fn remote_mode_sends_prompts_without_a_project_folder() {
    let mut runtime = runtime("no-folder", |config| {
        config.project_dir = None;
        config.control_mode = String::from("remote");
        config.remote_target_kind = String::from("cmux");
        config.remote_cmux_workspace = Some(String::from("workspace:3"));
    });
    runtime.take_remote_jobs();
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "run the tests"}),
    );
    assert_eq!(runtime.take_remote_jobs(), [text("run the tests", true)]);
}

#[test]
fn an_empty_prompt_box_presses_enter_in_remote_mode_only() {
    let mut runtime = remote("enter");
    connect(&mut runtime);
    runtime.take_remote_jobs();
    let before = rumbles(&runtime);
    let events = command(&mut runtime, json!({"type": "nothingToSend"}));
    assert_eq!(runtime.take_remote_jobs(), [key(RemoteKey::Enter)]);
    assert_eq!(bubbles(&events, "system"), [REMOTE_ENTER_SENT]);
    assert_eq!(rumbles(&runtime), before + 1, "one cue, not the error buzz");

    let mut builtin = runtime_builtin_with_pad();
    let before = rumbles(&builtin);
    let events = command(&mut builtin, json!({"type": "nothingToSend"}));
    assert!(builtin.take_remote_jobs().is_empty());
    assert!(bubbles(&events, "system").is_empty());
    assert_eq!(rumbles(&builtin), before + 1, "the error buzz's first");
}

fn runtime_builtin_with_pad() -> Test {
    let mut runtime = runtime("enter-builtin", |_| {});
    connect(&mut runtime);
    runtime
}

#[test]
fn test_mode_presses_queue_no_remote_job() {
    let mut runtime = remote("test-mode");
    connect(&mut runtime);
    runtime.take_remote_jobs();
    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    for control in ["cross", "circle", "square", "l1"] {
        press(&mut runtime, control, true);
        press(&mut runtime, control, false);
    }
    assert!(runtime.take_remote_jobs().is_empty(), "nothing is typed");
    command(&mut runtime, json!({"type": "setTestMode", "on": false}));
    press(&mut runtime, "cross", true);
    assert_eq!(
        runtime.take_remote_jobs(),
        [key(RemoteKey::Enter)],
        "off: Approve presses Enter again"
    );
}

#[test]
fn remote_settings_round_trip_and_blank_means_none() {
    let mut runtime = remote("settings");
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "remoteAppBundleId", "value": " WindowsTerminal "},
            {"key": "remoteCmuxWorkspace", "value": "workspace:7"},
        ]}),
    );
    let values = runtime.settings(Vec::new()).values;
    assert_eq!(
        values.remote_app_bundle_id.as_deref(),
        Some("WindowsTerminal")
    );
    assert_eq!(values.remote_cmux_workspace.as_deref(), Some("workspace:7"));
    assert_eq!(
        runtime.snapshot().status.remote_workspace.as_deref(),
        Some("workspace:7")
    );
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![
            Setting::RemoteAppBundleId(Some(String::from("  "))),
            Setting::RemoteCmuxWorkspace(None),
        ],
    });
    let shown =
        serde_json::to_value(runtime.settings(Vec::new()).values).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(shown["remoteAppBundleId"], Value::Null);
    assert_eq!(shown["remoteCmuxWorkspace"], Value::Null);
}

#[test]
fn a_worker_registered_late_gets_the_jobs_that_waited() {
    let mut runtime = remote("sink");
    intent(&mut runtime, "approve");
    let (sink, jobs) = std::sync::mpsc::channel();
    runtime.set_remote_sink(sink);
    intent(&mut runtime, "reject");
    let received: Vec<RemoteJob> = jobs.try_iter().collect();
    assert_eq!(
        received,
        [
            RemoteJob::Refresh { target: pinned() },
            key(RemoteKey::Enter),
            key(RemoteKey::Escape),
        ]
    );
    assert!(runtime.take_remote_jobs().is_empty(), "nothing left behind");
    drop(jobs);
    intent(&mut runtime, "approve");
    assert_eq!(
        runtime.take_remote_jobs(),
        [key(RemoteKey::Enter)],
        "a worker that is gone: the job waits"
    );
}

#[test]
fn a_new_portal_token_is_kept_beside_the_uinput_consent() {
    let mut runtime = remote("token");
    let dir = std::env::temp_dir().join(format!("powerup-remote-token-{}", std::process::id()));
    let path = dir.join("linux.json");
    let gnome = powerup_platform_linux::Session {
        xdg_session_type: Some(String::from("wayland")),
        xdg_current_desktop: Some(String::from("GNOME")),
        remote_desktop_portal: true,
        ..Default::default()
    };
    runtime.set_linux(path.clone(), gnome);
    command(&mut runtime, json!({"type": "setUinput", "on": true}));
    runtime.remote_done(RemoteOutcome::Done {
        result: Ok(()),
        restore_token: Some(String::from("portal-token")),
    });
    let prefs = powerup_platform_linux::LinuxPrefs::load(&path);
    assert_eq!(
        prefs.remote_desktop_restore_token.as_deref(),
        Some("portal-token")
    );
    assert!(prefs.uinput_consented, "the consent is kept");

    // The portal types into the window in front; it has no app target.
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "remoteTargetKind", "value": "frontmost"}]}),
    );
    runtime.take_remote_jobs();
    intent(&mut runtime, "approve");
    let jobs = runtime.take_remote_jobs();
    let RemoteJob::Key { target, .. } = &jobs[0] else {
        panic!("a key job: {jobs:?}")
    };
    assert_eq!(
        target.typing,
        Some(powerup_platform_linux::TypingPath::Portal)
    );
    let settings =
        serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"));
    if cfg!(target_os = "linux") {
        assert_eq!(
            settings["remote"]["targets"][1]["available"], false,
            "no app on Wayland"
        );
        assert_eq!(settings["remote"]["targets"][2]["available"], true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

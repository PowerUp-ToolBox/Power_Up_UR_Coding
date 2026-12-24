//! The permission banner's arming through the runtime (#173, DESIGN
//! v2.39): a destructive request takes two Allows, the first only arms it
//! and retitles the button. The banner's text rules are view.js's, played
//! from `Tests/Fixtures/view/permission-banner.json` (ui-tests/).

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, Runtime};
use powerup_core::config::AppConfig;
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{Call, MockProcesses};
use powerup_core::platform::ProcessEvent;
use serde_json::{json, Value};

fn runtime(name: &str) -> Runtime<MockProcesses> {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-perm-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let folder = placed_folder(&folder.to_string_lossy()).unwrap_or_else(|| panic!("{name}"));
    let host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
        ..Default::default()
    };
    let config = AppConfig {
        project_dir: Some(folder),
        ..AppConfig::default()
    };
    let mut runtime = Runtime::new(host, config, None);
    runtime.launch();
    runtime.host.events.push_back(ProcessEvent::Stdout {
        process: 1,
        bytes:
            b"{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"m\"}\n"
                .to_vec(),
    });
    runtime.poll();
    runtime
}

fn command(runtime: &mut Runtime<MockProcesses>, json: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

/// The banner's last state in `events`: `Some(null)` when it was cleared.
fn banner(events: &[Value]) -> Option<Value> {
    events
        .iter()
        .rev()
        .find(|event| event["type"] == "permission")
        .map(|event| event["pending"].clone())
}

fn request(detail: &str) -> HarnessEvent {
    HarnessEvent::PermissionRequest {
        id: String::from("perm-1"),
        name: String::from("Bash"),
        kind: String::from("execute"),
        detail: detail.to_owned(),
    }
}

fn writes(runtime: &Runtime<MockProcesses>) -> usize {
    runtime
        .host
        .calls
        .iter()
        .filter(|call| matches!(call, Call::Write { .. }))
        .count()
}

#[test]
fn a_destructive_request_takes_a_second_allow() {
    let mut runtime = runtime("destructive");
    let shown = wire(&runtime.harness_event(request("git reset --hard HEAD~3")));
    let pending = banner(&shown).unwrap_or_else(|| panic!("{shown:?}"));
    assert_eq!(pending["name"], "Bash");
    assert_eq!(pending["isDestructive"], true);
    assert_eq!(pending["armed"], false, "it starts as Allow");
    assert_eq!(runtime.snapshot().permission.map(|p| p.armed), Some(false));

    let before = writes(&runtime);
    let first = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    let armed = banner(&first).unwrap_or_else(|| panic!("{first:?}"));
    assert_eq!(
        armed["armed"], true,
        "the first Allow arms: the button reads Confirm"
    );
    assert_eq!(writes(&runtime), before, "the first Allow answers nothing");

    let second = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    assert_eq!(
        banner(&second),
        Some(Value::Null),
        "the second Allow clears the banner"
    );
    assert!(runtime.snapshot().permission.is_none());
}

#[test]
fn another_intent_disarms_and_deny_clears() {
    let mut runtime = runtime("disarm");
    runtime.harness_event(request("rm -rf build"));
    command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    let other = command(
        &mut runtime,
        json!({"type": "intent", "name": "cycleEffort"}),
    );
    let disarmed = banner(&other).unwrap_or_else(|| panic!("{other:?}"));
    assert_eq!(
        disarmed["armed"], false,
        "any other intent disarms (HK-099)"
    );

    let denied = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": false}),
    );
    assert_eq!(banner(&denied), Some(Value::Null));
}

#[test]
fn an_ordinary_request_is_answered_by_one_allow() {
    let mut runtime = runtime("ordinary");
    let shown = wire(&runtime.harness_event(request("npm test")));
    let pending = banner(&shown).unwrap_or_else(|| panic!("{shown:?}"));
    assert_eq!(pending["isDestructive"], false);
    let allowed = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    assert_eq!(banner(&allowed), Some(Value::Null));
}

/// DESIGN v2.59 D: approvals don't depend on the transcript view. The
/// pad's Approve intent arms a destructive request, then answers it; the
/// Last reply card's Replay is an intent like any other, so it disarms an
/// armed request exactly as the pad's Replay does, and the request stays.
#[test]
fn the_approve_intent_arms_and_confirms_and_the_cards_replay_disarms() {
    let mut runtime = runtime("intents");
    runtime.harness_event(request("git reset --hard HEAD~3"));
    let first = command(&mut runtime, json!({"type": "intent", "name": "approve"}));
    let armed = banner(&first).unwrap_or_else(|| panic!("{first:?}"));
    assert_eq!(armed["armed"], true, "the first Approve arms");

    let replay = command(
        &mut runtime,
        json!({"type": "intent", "name": "replayLastReply"}),
    );
    let disarmed = banner(&replay).unwrap_or_else(|| panic!("{replay:?}"));
    assert_eq!(
        disarmed["armed"], false,
        "the card's Replay disarms (HK-098)"
    );
    assert_eq!(disarmed["name"], "Bash", "and the request stays");

    command(&mut runtime, json!({"type": "intent", "name": "approve"}));
    let before = writes(&runtime);
    let confirmed = command(&mut runtime, json!({"type": "intent", "name": "approve"}));
    assert_eq!(banner(&confirmed), Some(Value::Null), "{confirmed:?}");
    assert!(runtime.snapshot().permission.is_none());
    assert_eq!(
        writes(&runtime),
        before,
        "the Claude adapter answers nothing on the wire (it never asks)"
    );
}

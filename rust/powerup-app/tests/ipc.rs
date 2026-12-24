//! The app's IPC layer against the core's mocks (#171, DESIGN v2.37):
//! commands in as the web view sends them (JSON), events out as it reads
//! them, the session's rules and the Claude driver in between, and a fake
//! process host in place of a real CLI.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, Runtime, RESTORED_MARKER};
use powerup_app::store::Store;
use powerup_core::config::AppConfig;
use powerup_core::platform::mock::{Call, MockProcesses};
use powerup_core::platform::ProcessEvent;
use serde_json::{json, Value};

fn project(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-ipc-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    // As the app places it: on Windows without canonicalize's `\\?\`.
    PathBuf::from(
        placed_folder(&folder.to_string_lossy()).unwrap_or_else(|| panic!("{}", folder.display())),
    )
}

fn host() -> MockProcesses {
    MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
        ..Default::default()
    }
}

fn in_project(name: &str) -> AppConfig {
    AppConfig {
        project_dir: Some(project(name).to_string_lossy().into_owned()),
        ..AppConfig::default()
    }
}

fn command(json: Value) -> UiCommand {
    serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"))
}

/// The events as the web view receives them.
fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn of_type<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|event| event["type"] == kind)
        .collect()
}

fn stdout(runtime: &mut Runtime<MockProcesses>, process: u64, lines: &str) {
    runtime.host.events.push_back(ProcessEvent::Stdout {
        process,
        bytes: lines.as_bytes().to_vec(),
    });
}

fn wrote(runtime: &Runtime<MockProcesses>, from: usize, needle: &str) -> bool {
    runtime.host.calls[from..].iter().any(
        |call| matches!(call, Call::Write { bytes, .. } if String::from_utf8_lossy(bytes).contains(needle)),
    )
}

#[test]
fn a_prompt_streams_into_the_transcript() {
    let config = in_project("stream");
    let folder = PathBuf::from(config.project_dir.clone().unwrap());
    let mut runtime = Runtime::new(host(), config, None);

    let launched = wire(&runtime.launch());
    assert!(
        matches!(runtime.host.calls.first(), Some(Call::Spawn(spec)) if spec.working_directory.as_deref() == Some(folder.as_path())),
        "the session starts in the project folder: {:?}",
        runtime.host.calls
    );
    assert_eq!(
        of_type(&launched, "status").last().unwrap()["status"]["harnessState"],
        "starting"
    );

    let sent = wire(&runtime.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "say hi"}),
    )));
    let user = of_type(&sent, "entry");
    assert_eq!(user.len(), 1, "{sent:?}");
    assert_eq!(user[0]["entry"]["kind"], "user");
    assert_eq!(user[0]["entry"]["text"], "say hi");
    assert!(wrote(&runtime, 0, "say hi"));

    stdout(
        &mut runtime,
        1,
        concat!(
            "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"claude-x\"}\n",
            "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}}\n",
        ),
    );
    let streaming = wire(&runtime.poll());
    assert_eq!(of_type(&streaming, "live").last().unwrap()["text"], "Hi");
    let status = &of_type(&streaming, "status").last().unwrap()["status"];
    assert_eq!(status["sessionId"], "s1");
    assert_eq!(status["model"], "claude-x");

    stdout(
        &mut runtime,
        1,
        concat!(
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Hi there.\"}]}}\n",
            "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Hi there.\",\"total_cost_usd\":0.25}\n",
        ),
    );
    let done = wire(&runtime.poll());
    let replies: Vec<_> = of_type(&done, "entry")
        .iter()
        .map(|e| e["entry"].clone())
        .collect();
    assert!(
        replies
            .iter()
            .any(|e| e["kind"] == "assistant" && e["text"] == "Hi there."),
        "{done:?}"
    );
    assert_eq!(
        of_type(&done, "live").last().unwrap()["text"],
        "",
        "the live bubble clears"
    );
    let status = &of_type(&done, "status").last().unwrap()["status"];
    assert_eq!(status["costUsd"], 0.25);
    assert_eq!(status["reportsCostUsd"], true);
    assert_eq!(status["harnessKind"], "claude");
    assert_eq!(status["controller"]["connected"], false);
    assert_eq!(
        status["status"], "noController",
        "no pad yet: the resting state"
    );
    assert_eq!(runtime.last_reply(), "Hi there.");
    // The Last reply card's text (DESIGN v2.59).
    assert_eq!(
        of_type(&done, "lastReply")
            .iter()
            .map(|event| (*event).clone())
            .collect::<Vec<_>>(),
        vec![json!({"type": "lastReply", "text": "Hi there."})],
        "{done:?}"
    );
    assert_eq!(
        runtime.config().last_session_id.as_deref(),
        Some("s1"),
        "the session id is kept"
    );

    let snapshot = serde_json::to_value(runtime.snapshot()).unwrap();
    let texts: Vec<&str> = snapshot["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["text"].as_str().unwrap())
        .collect();
    assert!(
        texts.contains(&"say hi") && texts.contains(&"Hi there."),
        "{texts:?}"
    );
    assert_eq!(snapshot["live"], "");
    assert_eq!(
        snapshot["lastReply"], "Hi there.",
        "the card's text at first render"
    );
    assert!(snapshot.get("last_reply").is_none());
}

/// DESIGN v2.59: the Last reply card is what Replay speaks. An error turn
/// is never the reply, and the card's caption follows Speech on/off.
#[test]
fn the_last_reply_card_follows_replay_and_speech() {
    let mut runtime = Runtime::new(host(), in_project("card"), None);
    runtime.launch();
    let snapshot = serde_json::to_value(runtime.snapshot()).unwrap();
    assert_eq!(snapshot["lastReply"], "", "a fresh window has no reply");
    assert_eq!(snapshot["status"]["ttsEnabled"], true);

    runtime.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "go"}),
    ));
    stdout(
        &mut runtime,
        1,
        concat!(
            "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"m\"}\n",
            "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"First.\"}\n",
        ),
    );
    let first = wire(&runtime.poll());
    assert_eq!(of_type(&first, "lastReply").len(), 1, "{first:?}");

    runtime.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "again"}),
    ));
    stdout(
        &mut runtime,
        1,
        "{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"result\":\"boom\"}\n",
    );
    let failed = wire(&runtime.poll());
    assert!(
        of_type(&failed, "lastReply").is_empty(),
        "an error turn is never the reply: {failed:?}"
    );
    assert_eq!(runtime.last_reply(), "First.");

    let off = wire(&runtime.command(command(
        json!({"type": "updateSettings", "changes": [{"key": "ttsEnabled", "value": false}]}),
    )));
    assert_eq!(
        of_type(&off, "status").last().unwrap()["status"]["ttsEnabled"],
        false,
        "{off:?}"
    );
}

/// A control-mode switch blanks the card (DESIGN v2.59 B): the built-in
/// reply is not the terminal session's, and Replay has nothing to speak.
#[test]
fn a_control_mode_switch_blanks_the_last_reply() {
    let mut runtime = Runtime::new(host(), in_project("card-mode"), None);
    runtime.launch();
    runtime.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "go"}),
    ));
    stdout(
        &mut runtime,
        1,
        concat!(
            "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"m\"}\n",
            "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Done, tests pass.\"}\n",
        ),
    );
    runtime.poll();
    assert_eq!(runtime.last_reply(), "Done, tests pass.");

    let switched = wire(&runtime.command(command(
        json!({"type": "updateSettings", "changes": [{"key": "controlMode", "value": "remote"}]}),
    )));
    assert_eq!(
        of_type(&switched, "lastReply"),
        vec![&json!({"type": "lastReply", "text": ""})],
        "{switched:?}"
    );
    assert_eq!(runtime.last_reply(), "");
    let snapshot = serde_json::to_value(runtime.snapshot()).unwrap();
    assert_eq!(snapshot["lastReply"], "");
    assert_eq!(snapshot["status"]["controlMode"], "remote");
}

#[test]
fn a_missing_cli_is_an_error_bubble_and_a_send_is_refused() {
    let mut runtime = Runtime::new(MockProcesses::default(), in_project("missing"), None);
    let launched = wire(&runtime.launch());
    let errors: Vec<_> = of_type(&launched, "entry")
        .into_iter()
        .filter(|e| e["entry"]["kind"] == "error")
        .collect();
    assert!(
        errors.iter().any(|e| e["entry"]["text"]
            .as_str()
            .unwrap()
            .contains("claude CLI not found")),
        "{launched:?}"
    );
    let sent = wire(&runtime.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    )));
    assert!(
        !of_type(&sent, "entry").is_empty(),
        "the refusal is shown: {sent:?}"
    );
    assert!(
        runtime.host.calls.is_empty(),
        "nothing was spawned or written"
    );
}

#[test]
fn intents_reach_the_harness_and_unknown_ones_do_nothing() {
    let mut runtime = Runtime::new(host(), in_project("intents"), None);
    runtime.launch();
    stdout(
        &mut runtime,
        1,
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"m\"}\n",
    );
    runtime.poll();

    let before = runtime.host.calls.len();
    runtime.command(command(json!({"type": "intent", "name": "interrupt"})));
    assert!(
        wrote(&runtime, before, "interrupt"),
        "{:?}",
        &runtime.host.calls[before..]
    );

    let before = runtime.host.calls.len();
    let nothing = runtime.command(command(json!({"type": "intent", "name": "showWindow"})));
    assert!(nothing.is_empty() && runtime.host.calls.len() == before);

    runtime.command(command(json!({"type": "intent", "name": "cycleModel"})));
    assert_ne!(runtime.config().model, "default", "the model cycled");
}

#[test]
fn the_trays_speak_replies_item_turns_spoken_replies_off_and_on() {
    // main.rs's tray sends `toggleTTS` as an intent command; it used to
    // map to nothing, so the click did nothing.
    let mut runtime = Runtime::new(host(), in_project("tray-tts"), None);
    runtime.launch();
    assert!(runtime.config().tts_enabled);

    let off = wire(&runtime.command(command(json!({"type": "intent", "name": "toggleTTS"}))));
    assert!(!runtime.config().tts_enabled, "{off:?}");
    assert!(!of_type(&off, "settingsChanged").is_empty(), "{off:?}");

    runtime.command(command(json!({"type": "intent", "name": "toggleTTS"})));
    assert!(runtime.config().tts_enabled);
}

#[test]
fn adopting_a_project_restores_its_history_and_starts_there() {
    let root = std::env::temp_dir().join(format!("powerup-app-ipc-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    let path = project("adopt").to_string_lossy().into_owned();

    // A first run leaves a history behind.
    let mut first = Runtime::new(host(), AppConfig::default(), Some(store.clone()));
    first.command(command(json!({"type": "adoptProject", "path": path})));
    first.command(command(
        json!({"type": "intent", "name": "sendPrompt", "text": "remember me"}),
    ));
    assert_eq!(
        store.load_config().project_dir.as_deref(),
        Some(path.as_str()),
        "saved"
    );

    let mut second = Runtime::new(host(), store.load_config(), Some(store.clone()));
    let launched = wire(&second.launch());
    let restored = of_type(&launched, "transcript");
    let entries = restored[0]["entries"].as_array().unwrap();
    assert!(
        entries.iter().any(|e| e["text"] == "remember me"),
        "{entries:?}"
    );
    assert_eq!(entries.last().unwrap()["text"], RESTORED_MARKER);
    assert!(matches!(second.host.calls.first(), Some(Call::Spawn(_))));

    let bad = wire(&second.command(command(
        json!({"type": "adoptProject", "path": "/no/such/folder"}),
    )));
    assert_eq!(of_type(&bad, "entry")[0]["entry"]["kind"], "error");
    let _ = std::fs::remove_dir_all(&root);
}

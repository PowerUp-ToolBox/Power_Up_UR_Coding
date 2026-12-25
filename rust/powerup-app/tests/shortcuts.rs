//! The Shortcuts device's config commands through the runtime (ADR 0020,
//! DESIGN v2.74): record, record again, rename and remove through the core,
//! saved in a temp store; the switch; and Settings' view of the list with
//! the claims the shell reported. Nothing here registers a hot key: the
//! runtime only edits the config and the shell (not run here) holds them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, Platform, Runtime};
use powerup_app::store::Store;
use powerup_core::config::AppConfig;
use powerup_core::platform::mock::{
    MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::shortcuts::{
    check_shortcut, parse_chord_text, ShortcutClaim, ShortcutHost, ShortcutOs,
};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

/// A chord every OS lets PowerUp record with no caution, so the tests read
/// the same on macOS, Windows and Linux.
const CHORD: &str = "ctrl+alt+shift+F9";
const OTHER: &str = "ctrl+alt+shift+F8";

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!(
        "powerup-app-shortcuts-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    folder
}

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> (Test, Store) {
    let folder = folder(name);
    let store = Store {
        root: folder.join("support"),
    };
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        ..AppConfig::default()
    };
    configure(&mut config);
    let platform = Platform {
        processes: MockProcesses {
            programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
            ..Default::default()
        },
        audio: MockAudioInput::default(),
        controllers: MockControllers::default(),
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, Some(store.clone()));
    runtime.launch();
    (runtime, store)
}

fn command(runtime: &mut Test, json: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    runtime
        .command(command)
        .iter()
        .map(|event: &UiEvent| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn of_type<'a>(events: &'a [Value], kind: &str) -> Option<&'a Value> {
    events.iter().find(|event| event["type"] == kind)
}

fn shortcuts(runtime: &mut Test) -> Value {
    serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"))
        ["shortcuts"]
        .clone()
}

fn saved(store: &Store) -> Value {
    let text = std::fs::read_to_string(store.config_path()).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

fn add(runtime: &mut Test, text: &str) -> Vec<Value> {
    let chord = parse_chord_text(text).unwrap_or_else(|| panic!("{text}"));
    let modifiers = powerup_core::shortcuts::modifier_names(&chord.modifiers);
    command(
        runtime,
        json!({"type": "addShortcut", "modifiers": modifiers, "key": chord.key}),
    )
}

#[test]
fn the_test_chords_pass_on_every_os() {
    for os in [ShortcutOs::MacOs, ShortcutOs::Windows, ShortcutOs::Linux] {
        for text in [CHORD, OTHER] {
            let chord = parse_chord_text(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(
                check_shortcut(&chord, &[], None, &ShortcutHost::on(os)),
                Ok(None),
                "{text} on {}",
                os.name()
            );
        }
    }
}

#[test]
fn recording_a_shortcut_saves_it_and_names_it() {
    let (mut runtime, store) = runtime("record", |_| {});
    assert_eq!(
        shortcuts(&mut runtime),
        json!({"available": true, "enabled": true, "recording": null, "max": 12, "items": []})
    );
    let events = command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": true}),
    );
    assert!(of_type(&events, "settingsChanged").is_some());
    assert_eq!(shortcuts(&mut runtime)["recording"], "");

    let events = add(&mut runtime, CHORD);
    assert_eq!(
        of_type(&events, "shortcutRecorded"),
        Some(&json!({"type": "shortcutRecorded", "id": "shortcut-1", "caution": null}))
    );
    let view = shortcuts(&mut runtime);
    assert_eq!(
        view["recording"],
        Value::Null,
        "recording ends once one is kept"
    );
    let item = &view["items"][0];
    assert_eq!(item["id"], "shortcut-1");
    assert_eq!(item["modifiers"], json!(["ctrl", "alt", "shift"]));
    assert_eq!(item["key"], "F9");
    assert_eq!(item["claim"], "notMapped", "recording is not claiming");
    assert_eq!(item["mapped"], false);
    assert_eq!(item["displayName"], item["label"]);
    let file = saved(&store);
    assert_eq!(
        file["keyboardShortcuts"],
        json!([{"id": "shortcut-1", "key": "F9", "modifiers": ["ctrl", "alt", "shift"]}])
    );
    assert_eq!(file["keyboardShortcutsNextID"], 2);

    command(
        &mut runtime,
        json!({"type": "renameShortcut", "id": "shortcut-1", "name": "  Talk  "}),
    );
    let view = shortcuts(&mut runtime);
    assert_eq!(view["items"][0]["name"], "Talk");
    assert_eq!(view["items"][0]["displayName"], "Talk");
    assert_eq!(saved(&store)["keyboardShortcuts"][0]["name"], "Talk");
}

#[test]
fn a_refused_chord_keeps_recording_on() {
    let (mut runtime, store) = runtime("refused", |_| {});
    command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": true}),
    );
    let events = command(
        &mut runtime,
        json!({"type": "addShortcut", "modifiers": [], "key": "KeyA"}),
    );
    let refused = of_type(&events, "shortcutRefused").unwrap_or_else(|| panic!("{events:?}"));
    assert!(refused["text"]
        .as_str()
        .is_some_and(|text| text.starts_with("A shortcut needs ")));
    assert_eq!(shortcuts(&mut runtime)["recording"], "");
    assert_eq!(saved(&store), Value::Null, "nothing saved");

    let events = command(
        &mut runtime,
        json!({"type": "addShortcut", "modifiers": ["hyper"], "key": "KeyA"}),
    );
    assert!(
        of_type(&events, "shortcutRefused").is_some(),
        "an unknown modifier"
    );

    add(&mut runtime, CHORD);
    let events = add(&mut runtime, CHORD);
    assert!(
        of_type(&events, "shortcutRefused").is_some(),
        "the same chord twice"
    );
    assert_eq!(
        shortcuts(&mut runtime)["items"].as_array().map(Vec::len),
        Some(1)
    );
}

#[test]
fn recording_again_keeps_the_id_and_its_action() {
    let (mut runtime, store) = runtime("rerecord", |_| {});
    add(&mut runtime, CHORD);
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "shortcuts", "control": "shortcut-1", "action": {"kind": "pushToTalk"}}),
    );
    assert_eq!(shortcuts(&mut runtime)["items"][0]["mapped"], true);
    assert_eq!(shortcuts(&mut runtime)["items"][0]["claim"], "pending");

    command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": true, "id": "shortcut-1"}),
    );
    assert_eq!(shortcuts(&mut runtime)["recording"], "shortcut-1");
    let other = parse_chord_text(OTHER).unwrap_or_else(|| panic!("{OTHER}"));
    let events = command(
        &mut runtime,
        json!({"type": "rerecordShortcut", "id": "shortcut-1",
               "modifiers": powerup_core::shortcuts::modifier_names(&other.modifiers),
               "key": other.key}),
    );
    assert!(of_type(&events, "shortcutRecorded").is_some());
    let file = saved(&store);
    assert_eq!(file["keyboardShortcuts"][0]["key"], "F8");
    assert_eq!(file["keyboardShortcuts"][0]["generation"], 2);
    assert_eq!(
        file["deviceMappings"]["shortcuts"]["shortcut-1"],
        json!({"pushToTalk": {}})
    );
}

#[test]
fn the_shell_reports_claims_and_the_switch_overrides_them() {
    let (mut runtime, _store) = runtime("claims", |_| {});
    add(&mut runtime, CHORD);
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "shortcuts", "control": "shortcut-1", "action": {"kind": "approve"}}),
    );
    let events = runtime.set_shortcut_claims(BTreeMap::from([(
        String::from("shortcut-1"),
        ShortcutClaim::Taken,
    )]));
    assert_eq!(events.len(), 1, "settings change once");
    assert!(runtime
        .set_shortcut_claims(BTreeMap::from([(
            String::from("shortcut-1"),
            ShortcutClaim::Taken
        )]))
        .is_empty());
    assert_eq!(shortcuts(&mut runtime)["items"][0]["claim"], "taken");

    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardShortcutsEnabled", "value": false}]}),
    );
    let view = shortcuts(&mut runtime);
    assert_eq!(view["enabled"], false);
    assert_eq!(
        view["items"][0]["claim"], "off",
        "the switch wins over a report"
    );
    assert!(!runtime.config().keyboard_shortcuts_enabled);

    runtime.set_shortcut_claims(BTreeMap::from([(
        String::from("shortcut-1"),
        ShortcutClaim::Declined,
    )]));
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardShortcutsEnabled", "value": true}]}),
    );
    assert_eq!(shortcuts(&mut runtime)["items"][0]["claim"], "declined");
    let events = command(&mut runtime, json!({"type": "askShortcutsAgain"}));
    assert!(of_type(&events, "settingsChanged").is_some());
    assert_eq!(shortcuts(&mut runtime)["items"][0]["claim"], "pending");
}

#[test]
fn removing_a_shortcut_drops_its_action() {
    let (mut runtime, store) = runtime("remove", |_| {});
    add(&mut runtime, CHORD);
    add(&mut runtime, OTHER);
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "shortcuts", "control": "shortcut-1", "action": {"kind": "approve"}}),
    );
    command(
        &mut runtime,
        json!({"type": "removeShortcut", "id": "shortcut-1"}),
    );
    let file = saved(&store);
    assert_eq!(file["keyboardShortcuts"].as_array().map(Vec::len), Some(1));
    assert_eq!(file["keyboardShortcuts"][0]["id"], "shortcut-2");
    assert_eq!(file["deviceMappings"]["shortcuts"], Value::Null);
    assert_eq!(file["keyboardShortcutsNextID"], 3, "an id is never reused");
    add(&mut runtime, CHORD);
    assert_eq!(
        shortcuts(&mut runtime)["items"][1]["id"],
        "shortcut-3",
        "a new one gets a new id"
    );
}

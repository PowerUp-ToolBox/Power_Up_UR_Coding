//! The Shortcuts device's config commands through the runtime (ADR 0020,
//! DESIGN v2.74): record, record again, rename and remove through the core,
//! saved in a temp store; the switch; and Settings' view of the list with
//! the claims the shell reported; which shortcuts the shell should hold,
//! their presses and releases (Push to Talk), test mode, the forced
//! releases and the profile list. Nothing here registers a hot key: the
//! runtime only edits the config and says what to hold, and the shell (not
//! run here) holds them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{is_key_hold, placed_folder, split_shortcut_id, Platform, Runtime};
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
        audio: MockAudioInput {
            samples: vec![0.1; 16_000],
            ..Default::default()
        },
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
    // The macOS dev build leaves shortcuts to the Mac app (#301 plan,
    // item 14), so its Keyboard chip reads Unavailable here.
    let available = cfg!(not(target_os = "macos"));
    assert_eq!(
        shortcuts(&mut runtime),
        json!({"available": available, "enabled": true, "recording": null, "max": 12, "items": []})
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

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn map(runtime: &mut Test, id: &str, action: Value) {
    command(
        runtime,
        json!({"type": "setAction", "profile": "shortcuts", "control": id, "action": action}),
    );
}

fn test_reports(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|event| event["type"] == "testMode")
        .map(|event| event["test"].clone())
        .collect()
}

fn talking(events: &[Value]) -> bool {
    events
        .iter()
        .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send")
}

fn wanted_shortcuts(runtime: &Test) -> Vec<String> {
    runtime
        .shortcut_keys()
        .into_iter()
        .filter(|id| id.starts_with("shortcuts/"))
        .collect()
}

#[test]
fn a_wanted_id_carries_its_control_and_chord() {
    let chord = parse_chord_text(CHORD).unwrap_or_else(|| panic!("{CHORD}"));
    assert_eq!(
        split_shortcut_id("shortcuts/shortcut-1@ctrl+alt+shift+F9"),
        Some(("shortcut-1", chord.clone()))
    );
    assert_eq!(
        split_shortcut_id("shortcuts/a@b@ctrl+alt+shift+F9"),
        Some(("a@b", chord)),
        "an id may hold an @; the chord text never does"
    );
    for id in [
        "shortcuts/@ctrl+KeyA",
        "shortcuts/shortcut-1",
        "shortcuts/shortcut-1@ctrl+Nope",
        "keyboard/f13",
        "shortcut-1@ctrl+KeyA",
    ] {
        assert_eq!(split_shortcut_id(id), None, "{id}");
    }
    assert!(is_key_hold("shortcuts/shortcut-1"));
    assert!(!is_key_hold("shortcut-1"), "a raw id is a pad control");
}

#[test]
fn only_a_mapped_shortcut_is_held_and_none_while_recording() {
    let (mut runtime, _store) = runtime("wanted", |_| {});
    add(&mut runtime, CHORD);
    add(&mut runtime, OTHER);
    assert!(
        wanted_shortcuts(&runtime).is_empty(),
        "with no action other apps keep them"
    );
    map(&mut runtime, "shortcut-2", json!({"kind": "approve"}));
    assert_eq!(
        wanted_shortcuts(&runtime),
        ["shortcuts/shortcut-2@ctrl+alt+shift+F8"]
    );

    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(
        wanted_shortcuts(&runtime),
        [
            "shortcuts/shortcut-1@ctrl+alt+shift+F9",
            "shortcuts/shortcut-2@ctrl+alt+shift+F8"
        ],
        "test mode holds every one, so an unmapped one reports"
    );
    let events = command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": true}),
    );
    assert_eq!(
        test_reports(&events),
        [Value::Null],
        "recording turns test mode off"
    );
    assert!(
        wanted_shortcuts(&runtime).is_empty(),
        "recording holds none, so the window hears the chord"
    );
    command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": false}),
    );
    assert_eq!(wanted_shortcuts(&runtime).len(), 1);

    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardShortcutsEnabled", "value": false}]}),
    );
    assert!(wanted_shortcuts(&runtime).is_empty(), "the switch off");
    assert_eq!(runtime.portal_shortcut_ids(), None, "no portal off Linux");
}

#[test]
fn a_held_shortcut_is_push_to_talk() {
    let (mut runtime, _store) = runtime("talk", |_| {});
    add(&mut runtime, CHORD);
    assert!(
        runtime.shortcut_event("shortcut-1", true).is_empty(),
        "no action: ignored"
    );
    assert!(runtime.shortcut_event("shortcut-9", true).is_empty());
    map(&mut runtime, "shortcut-1", json!({"kind": "pushToTalk"}));

    let began = wire(&runtime.shortcut_event("shortcut-1", true));
    assert!(talking(&began), "the press begins: {began:?}");
    assert!(
        runtime.shortcut_event("shortcut-1", true).is_empty(),
        "a second down does nothing"
    );
    assert!(runtime.take_job().is_none());
    runtime.shortcut_event("shortcut-1", false);
    assert!(runtime.take_job().is_some(), "the release sends");
    assert!(
        runtime.shortcut_event("shortcut-1", false).is_empty(),
        "an up of a key that isn't down"
    );
}

#[test]
fn a_shortcut_press_is_named_in_the_feed() {
    let (mut runtime, _store) = runtime("feed", |_| {});
    add(&mut runtime, CHORD);
    map(&mut runtime, "shortcut-1", json!({"kind": "interrupt"}));
    command(
        &mut runtime,
        json!({"type": "renameShortcut", "id": "shortcut-1", "name": "Stop"}),
    );
    runtime.shortcut_event("shortcut-1", true);
    runtime.shortcut_event("shortcut-1", false);
    let lines: Vec<String> = runtime
        .snapshot()
        .activity
        .iter()
        .map(|entry| entry.line.clone())
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Stop · Interrupt"), "{lines:?}");
}

#[test]
fn a_shortcut_in_test_mode_is_reported_not_run() {
    let (mut runtime, _store) = runtime("test-mode", |_| {});
    add(&mut runtime, CHORD);
    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    let began = wire(&runtime.shortcut_event("shortcut-1", true));
    let report = &test_reports(&began)[0];
    assert_eq!(report["down"], json!(["shortcuts/shortcut-1"]));
    assert_eq!(report["last"]["profile"], "shortcuts");
    assert_eq!(report["last"]["control"], "shortcut-1");
    assert_eq!(report["last"]["action"]["kind"], "none");
    assert!(!talking(&began));

    let off = command(&mut runtime, json!({"type": "setTestMode", "on": false}));
    assert_eq!(test_reports(&off), [Value::Null]);
    assert!(
        runtime.shortcut_event("shortcut-1", false).is_empty(),
        "test mode's end let the unmapped one go"
    );
}

#[test]
fn a_held_shortcut_ends_when_it_stops_being_held() {
    for (name, stop) in [
        (
            "remove",
            json!({"type": "removeShortcut", "id": "shortcut-1"}),
        ),
        (
            "unmap",
            json!({"type": "setAction", "profile": "shortcuts", "control": "shortcut-1", "action": {"kind": "none"}}),
        ),
        (
            "switch",
            json!({"type": "updateSettings", "changes": [{"key": "keyboardShortcutsEnabled", "value": false}]}),
        ),
        (
            "record",
            json!({"type": "setShortcutRecording", "on": true, "id": "shortcut-1"}),
        ),
        (
            "reset",
            json!({"type": "resetMapping", "profile": "shortcuts"}),
        ),
    ] {
        let (mut runtime, _store) = runtime(&format!("forced-{name}"), |_| {});
        add(&mut runtime, CHORD);
        map(&mut runtime, "shortcut-1", json!({"kind": "pushToTalk"}));
        assert!(talking(&wire(&runtime.shortcut_event("shortcut-1", true))));
        command(&mut runtime, stop);
        assert!(
            runtime.take_job().is_some(),
            "{name}: the hold ends as a release, so what was said is sent"
        );
        assert!(
            runtime.shortcut_event("shortcut-1", false).is_empty(),
            "{name}: the late release does nothing"
        );
    }
}

#[test]
fn sleep_or_a_lock_lets_every_held_shortcut_go() {
    let (mut runtime, _store) = runtime("sleep", |_| {});
    add(&mut runtime, CHORD);
    map(&mut runtime, "shortcut-1", json!({"kind": "pushToTalk"}));
    runtime.shortcut_event("shortcut-1", true);
    runtime.release_key_sources();
    let job = runtime
        .take_job()
        .unwrap_or_else(|| panic!("the hold ends"));
    runtime.transcribed(job.mode, Ok(String::new()));
    assert!(
        runtime.release_key_sources().is_empty(),
        "nothing left down"
    );
    assert!(
        runtime.shortcut_event("shortcut-1", false).is_empty(),
        "the late release does nothing"
    );

    // A Macro Pad key's hold ends too (the same sleep or lock).
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardKeysEnabled", "value": true}]}),
    );
    assert!(talking(&wire(&runtime.key_event("f13", true))));
    runtime.release_key_sources();
    assert!(
        runtime.take_job().is_some(),
        "F13's hold ends as its release"
    );
}

#[test]
fn a_hidden_window_ends_recording() {
    let (mut runtime, _store) = runtime("hidden", |_| {});
    command(
        &mut runtime,
        json!({"type": "setShortcutRecording", "on": true}),
    );
    let events = wire(&runtime.set_window_shown(false));
    assert!(of_type(&events, "settingsChanged").is_some());
    assert_eq!(shortcuts(&mut runtime)["recording"], Value::Null);
}

#[test]
fn an_action_needs_a_recorded_shortcut() {
    let (mut runtime, store) = runtime("orphan", |_| {});
    map(&mut runtime, "shortcut-7", json!({"kind": "approve"}));
    assert_eq!(
        saved(&store)["deviceMappings"],
        Value::Null,
        "no mapping outlives (or precedes) its shortcut"
    );
}

#[test]
fn the_shortcuts_profile_follows_the_media_keys() {
    let (mut runtime, _store) = runtime("profile", |_| {});
    add(&mut runtime, CHORD);
    add(&mut runtime, OTHER);
    map(&mut runtime, "shortcut-2", json!({"kind": "approve"}));
    command(
        &mut runtime,
        json!({"type": "renameShortcut", "id": "shortcut-2", "name": "Yes"}),
    );
    let settings = serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_default();
    let profiles = settings["profiles"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = profiles
        .iter()
        .map(|profile| profile["id"].as_str().unwrap_or_default())
        .collect();
    let media = ids.iter().position(|id| *id == "media-keys");
    assert_eq!(
        ids.iter().position(|id| *id == "shortcuts"),
        media.map(|at| at + 1),
        "{ids:?}"
    );
    let profile = &profiles[media.unwrap_or_default() + 1];
    assert_eq!(profile["displayName"], "Keyboard");
    assert_eq!(profile["picture"], Value::Null, "the editor shows the list");
    assert_eq!(profile["off"], false);
    assert_eq!(profile["controls"][1]["displayName"], "Yes");
    assert_eq!(profile["controls"][1]["kind"], "key");
    assert_eq!(profile["mapping"]["shortcut-1"]["kind"], "none");
    assert_eq!(profile["mapping"]["shortcut-2"]["kind"], "approve");
}

/// Three shortcuts as config.json holds them: Ctrl+Alt+P named Talk with
/// Push to Talk, Ctrl+Alt+Shift+F9 with no action, and Ctrl+Alt+Meta+Y
/// named Approve.
fn three_shortcuts(config: &mut AppConfig) {
    use powerup_core::shortcuts::KeyboardShortcut;
    for (n, (text, name)) in [
        ("ctrl+alt+KeyP", Some("Talk")),
        ("ctrl+alt+shift+F9", None),
        ("ctrl+alt+meta+KeyY", Some("Approve")),
    ]
    .into_iter()
    .enumerate()
    {
        config.keyboard_shortcuts.push(KeyboardShortcut {
            id: format!("shortcut-{}", n + 1),
            name: name.map(str::to_owned),
            chord: parse_chord_text(text).unwrap_or_else(|| panic!("{text}")),
            generation: 1,
        });
    }
    config.keyboard_shortcuts_next_id = 4;
}

#[test]
fn each_system_reads_its_own_labels_claims_and_refusals() {
    let (mut runtime, _store) = runtime("each-os", three_shortcuts);
    for (id, kind) in [("shortcut-1", "pushToTalk"), ("shortcut-3", "approve")] {
        command(
            &mut runtime,
            json!({"type": "setAction", "profile": "shortcuts", "control": id, "action": {"kind": kind}}),
        );
    }
    runtime.set_shortcut_claims(BTreeMap::from([
        (String::from("shortcut-1"), ShortcutClaim::On),
        (String::from("shortcut-3"), ShortcutClaim::Taken),
    ]));

    // Windows: Ctrl+Alt+P is AltGr+P there, so a stored copy can't be used.
    runtime.set_shortcut_os(ShortcutOs::Windows);
    let view = shortcuts(&mut runtime);
    let labels: Vec<&Value> = (0..3).map(|n| &view["items"][n]["label"]).collect();
    assert_eq!(
        labels,
        ["Ctrl+Alt+P", "Ctrl+Alt+Shift+F9", "Ctrl+Alt+Win+Y"]
    );
    assert_eq!(
        view["items"][0]["claim"], "unsupported",
        "never the macOS report"
    );
    assert_eq!(view["items"][1]["claim"], "notMapped");
    assert_eq!(view["items"][2]["claim"], "taken");
    assert_eq!(view["items"][1]["displayName"], "Ctrl+Alt+Shift+F9");
    let refused = add(&mut runtime, "ctrl+alt+KeyQ");
    let text = of_type(&refused, "shortcutRefused").map(|event| event["text"].clone());
    assert_eq!(
        text,
        Some(json!("Ctrl+Alt+Q is also AltGr+Q on Windows, which types characters like @ and € on many keyboards. Add Win, or pick another."))
    );

    // Linux: the same chords in its words, Ctrl+Alt+P usable.
    runtime.set_shortcut_os(ShortcutOs::Linux);
    let view = shortcuts(&mut runtime);
    assert_eq!(view["items"][0]["label"], "Ctrl+Alt+P");
    assert_eq!(view["items"][0]["claim"], "on");
    assert_eq!(view["items"][2]["label"], "Ctrl+Alt+Super+Y");

    // macOS: glyphs.
    runtime.set_shortcut_os(ShortcutOs::MacOs);
    assert_eq!(shortcuts(&mut runtime)["items"][0]["label"], "⌃⌥P");
}

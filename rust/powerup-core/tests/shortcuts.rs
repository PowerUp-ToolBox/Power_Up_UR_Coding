//! Plays the Shortcuts device's tables (`Tests/Fixtures/device/shortcut-*.json`,
//! ADR 0020, DESIGN v2.74) against the core: the same files
//! `ShortcutFixtureTests` plays against the Swift app through the bridge.

mod support;

use powerup_core::config::{encode_config, load_config, AppConfig, ConfigLoad};
use powerup_core::shortcuts::{
    add_shortcut, check_shortcut, chord_label, chord_text, claimed_shortcut_ids, config_claim,
    modifiers_from_names, parse_chord_text, remove_shortcut, rename_shortcut, rerecord_shortcut,
    Chord, ClaimInput, KeyboardShortcut, ShortcutChange, ShortcutHost, ShortcutOs, ShortcutRefusal,
};
use serde_json::{json, Map, Value};
use support::case_table;

fn fail(file: &str, name: &str, reason: &str, expected: &Value, actual: &Value) -> String {
    format!("{file} case {name:?} failed (guards: {reason})\n  expected: {expected}\n  actual:   {actual}")
}

fn os(value: &Value) -> ShortcutOs {
    value
        .as_str()
        .and_then(ShortcutOs::from_name)
        .unwrap_or_else(|| panic!("an OS name"))
}

fn chord(value: &Value) -> Chord {
    let names: Vec<String> = serde_json::from_value(value["modifiers"].clone())
        .unwrap_or_else(|e| panic!("modifiers: {e}"));
    Chord {
        modifiers: modifiers_from_names(&names).unwrap_or_else(|| panic!("known modifiers")),
        key: value["key"]
            .as_str()
            .unwrap_or_else(|| panic!("key"))
            .to_owned(),
    }
}

fn shortcut(value: &Value) -> KeyboardShortcut {
    KeyboardShortcut {
        id: value["id"]
            .as_str()
            .unwrap_or_else(|| panic!("id"))
            .to_owned(),
        name: value["name"].as_str().map(str::to_owned),
        chord: chord(value),
        generation: 1,
    }
}

fn config(value: &Value) -> AppConfig {
    let text = serde_json::to_string(value).unwrap_or_else(|e| panic!("config: {e}"));
    match load_config(text.as_bytes()) {
        ConfigLoad::Loaded { config, .. } => config,
        ConfigLoad::Corrupt => panic!("the config did not load: {text}"),
    }
}

/// The saved config as JSON, so a case compares what the file would hold.
fn saved(config: &AppConfig) -> Value {
    serde_json::from_str(&encode_config(config).unwrap_or_else(|e| panic!("encode: {e}")))
        .unwrap_or_else(|e| panic!("saved JSON: {e}"))
}

#[test]
fn shortcut_label_cases() {
    let file = "shortcut-labels.json";
    for case in case_table("device", file).cases {
        let chord = chord(&case.input);
        let text = chord_text(&chord);
        assert_eq!(
            parse_chord_text(&text).as_ref(),
            Some(&chord),
            "{file} case {:?}: the text parses back",
            case.name
        );
        let actual = json!({
            "macos": chord_label(&chord, ShortcutOs::MacOs),
            "windows": chord_label(&chord, ShortcutOs::Windows),
            "linux": chord_label(&chord, ShortcutOs::Linux),
            "text": text,
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

#[test]
fn shortcut_check_cases() {
    let file = "shortcut-check.json";
    for case in case_table("device", file).cases {
        let input = &case.input;
        let host = ShortcutHost {
            os: os(&input["os"]),
            system_chords: input.get("systemChords").map(|list| {
                list.as_array()
                    .unwrap_or_else(|| panic!("a list"))
                    .iter()
                    .map(chord)
                    .collect()
            }),
            voice_over: input["voiceOver"].as_bool().unwrap_or(false),
        };
        let existing: Vec<KeyboardShortcut> = input
            .get("existing")
            .map(|list| {
                list.as_array()
                    .unwrap_or_else(|| panic!("a list"))
                    .iter()
                    .map(shortcut)
                    .collect()
            })
            .unwrap_or_default();
        let result = check_shortcut(&chord(input), &existing, input["exceptId"].as_str(), &host);
        let actual = match result {
            Ok(caution) => json!({"refusal": null, "text": null, "caution": caution}),
            Err(refusal) => {
                json!({"refusal": refusal.kind(), "text": refusal.text(host.os), "caution": null})
            }
        };
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

#[test]
fn shortcut_list_cases() {
    let file = "shortcut-list.json";
    for case in case_table("device", file).cases {
        let os = os(&case.input["os"]);
        let host = ShortcutHost::on(os);
        let before = config(&case.input["config"]);
        let op = case.input["op"]
            .as_object()
            .unwrap_or_else(|| panic!("an op"));
        let mut fields = Map::new();
        let after = if let Some(add) = op.get("add") {
            change(
                add_shortcut(&before, chord(add), &host),
                &before,
                os,
                &mut fields,
            )
        } else if let Some(re) = op.get("rerecord") {
            let id = re["id"].as_str().unwrap_or_else(|| panic!("id"));
            change(
                rerecord_shortcut(&before, id, chord(re), &host),
                &before,
                os,
                &mut fields,
            )
        } else if let Some(rename) = op.get("rename") {
            let id = rename["id"].as_str().unwrap_or_else(|| panic!("id"));
            rename_shortcut(&before, id, rename["name"].as_str())
        } else if let Some(remove) = op.get("remove") {
            remove_shortcut(
                &before,
                remove["id"].as_str().unwrap_or_else(|| panic!("id")),
            )
        } else {
            panic!("{file} case {:?}: unknown op", case.name)
        };
        let file_json = saved(&after);
        let mut actual = json!({"id": null, "caution": null, "refusal": null, "text": null});
        for (key, value) in fields {
            actual[key] = value;
        }
        actual["keyboardShortcuts"] = file_json
            .get("keyboardShortcuts")
            .cloned()
            .unwrap_or_else(|| json!([]));
        actual["keyboardShortcutsNextID"] = file_json
            .get("keyboardShortcutsNextID")
            .cloned()
            .unwrap_or_else(|| json!(1));
        actual["mappings"] = file_json["deviceMappings"]
            .get("shortcuts")
            .cloned()
            .unwrap_or(Value::Null);
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

fn change(
    result: Result<ShortcutChange, ShortcutRefusal>,
    before: &AppConfig,
    os: ShortcutOs,
    fields: &mut Map<String, Value>,
) -> AppConfig {
    match result {
        Ok(change) => {
            fields.insert("id".into(), json!(change.id));
            fields.insert("caution".into(), json!(change.caution));
            change.config
        }
        Err(refusal) => {
            fields.insert("refusal".into(), json!(refusal.kind()));
            fields.insert("text".into(), json!(refusal.text(os)));
            before.clone()
        }
    }
}

#[test]
fn shortcut_claimed_cases() {
    let file = "shortcut-claimed.json";
    for case in case_table("device", file).cases {
        let input = &case.input;
        let os = os(&input["os"]);
        let config = config(&input["config"]);
        let portal = input["portal"]
            .as_bool()
            .unwrap_or_else(|| panic!("portal"));
        let claim = ClaimInput {
            portal,
            recording: input["recording"]
                .as_bool()
                .unwrap_or_else(|| panic!("recording")),
            test_mode: input["testMode"]
                .as_bool()
                .unwrap_or_else(|| panic!("testMode")),
        };
        let claims: Map<String, Value> = config
            .keyboard_shortcuts
            .iter()
            .map(|s| {
                let word = config_claim(&config, s, os, portal).map(|c| c.name());
                (s.id.clone(), json!(word))
            })
            .collect();
        let actual = json!({
            "claimed": claimed_shortcut_ids(&config, os, claim),
            "claims": claims,
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

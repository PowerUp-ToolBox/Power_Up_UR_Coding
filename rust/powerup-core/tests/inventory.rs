//! Plays `Tests/Fixtures/device/plugin-inventory.json` and
//! `plugin-write-through.json` against the core (DESIGN v2.28), the files
//! `PluginInventoryTests` plays against the Swift app.

mod support;

use std::collections::BTreeMap;

use powerup_core::config::AppConfig;
use powerup_core::inventory::{
    inventory, set_device_trusted, set_plugin_enabled, InventoryInput, PluginEntry, PluginSource,
    PluginState, RegisteredDevice, UserProfile,
};
use powerup_core::profile_file::{load_profiles, ProfileSource};
use serde_json::{json, Value};
use support::{case_table, line_input_bytes};

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("a list of strings: {value}"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("a string: {item}"))
                .to_owned()
        })
        .collect()
}

fn text(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} must be a string: {value}"))
        .to_owned()
}

fn entry_value(entry: &PluginEntry) -> Value {
    let source = match &entry.source {
        PluginSource::BuiltIn => json!("builtIn"),
        PluginSource::UserFile { file_name } => json!({ "userFile": file_name }),
        PluginSource::Connection { connection } => json!({ "connection": connection }),
    };
    let state = match &entry.state {
        PluginState::On => json!("on"),
        PluginState::Off => json!("off"),
        PluginState::Unavailable { reason } => json!({ "unavailable": reason }),
        PluginState::Failed { error } => json!({ "failed": error }),
    };
    let mut value = json!({
        "key": entry.key(),
        "kind": entry.kind.name(),
        "id": entry.id,
        "displayName": entry.display_name,
        "source": source,
        "state": state,
    });
    if let (Some(trusted), Some(object)) = (entry.trusted, value.as_object_mut()) {
        object.insert("trusted".into(), json!(trusted));
    }
    value
}

#[test]
fn plugin_inventory_cases() {
    let file = "plugin-inventory.json";
    for case in case_table("device", file).cases {
        let input = &case.input;
        let sources = input["files"]
            .as_array()
            .unwrap_or_else(|| panic!("files: {input}"))
            .iter()
            .map(|file| ProfileSource {
                file_name: text(file, "name"),
                bytes: line_input_bytes(&file["text"]),
            })
            .collect();
        let load = load_profiles(sources);
        let unavailable: BTreeMap<String, String> = input["unavailable"]
            .as_object()
            .unwrap_or_else(|| panic!("unavailable: {input}"))
            .iter()
            .map(|(key, reason)| {
                (
                    key.clone(),
                    reason
                        .as_str()
                        .unwrap_or_else(|| panic!("a reason: {reason}"))
                        .to_owned(),
                )
            })
            .collect();
        let registered = input["registered"]
            .as_array()
            .unwrap_or_else(|| panic!("registered: {input}"))
            .iter()
            .map(|device| RegisteredDevice {
                connection: device["connection"]
                    .as_u64()
                    .unwrap_or_else(|| panic!("a connection: {device}")),
                profile_id: text(device, "profileID"),
                display_name: text(device, "displayName"),
            })
            .collect();
        let entries = inventory(&InventoryInput {
            disabled: strings(&input["disabled"]),
            trusted: strings(&input["trusted"]),
            user_profiles: load.profiles.iter().map(UserProfile::from).collect(),
            problems: load.problems,
            registered,
            unavailable,
        });
        let actual = Value::Array(entries.iter().map(entry_value).collect());
        assert_eq!(
            actual, case.expected,
            "{file} case {:?} failed (guards: {})\n  expected: {}\n  actual:   {}",
            case.name, case.reason, case.expected, actual
        );
    }
}

#[test]
fn plugin_write_through_cases() {
    let file = "plugin-write-through.json";
    for case in case_table("device", file).cases {
        let input = &case.input;
        let config = AppConfig {
            disabled_plugins: strings(&input["disabled"]),
            trusted_device_profiles: strings(&input["trusted"]),
            ..AppConfig::default()
        };
        let edit = &input["edit"];
        let on = edit["on"].as_bool().unwrap_or_else(|| panic!("on: {edit}"));
        let next = if let Some(key) = edit["enable"].as_str() {
            set_plugin_enabled(&config, key, on)
        } else {
            set_device_trusted(&config, &text(edit, "trust"), on)
        };
        let actual = json!({
            "disabled": next.disabled_plugins,
            "trusted": next.trusted_device_profiles,
        });
        assert_eq!(
            actual, case.expected,
            "{file} case {:?} failed (guards: {})\n  expected: {}\n  actual:   {}",
            case.name, case.reason, case.expected, actual
        );
    }
}

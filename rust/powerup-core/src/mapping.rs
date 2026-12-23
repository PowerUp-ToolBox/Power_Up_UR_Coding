//! Mappings (ADR 0006, DESIGN v2.4 B and C): which action each control of
//! each device profile is bound to, and how `config.json`'s mapping subtree
//! loads. The stored shape is `{profile id: {control id: action}}`, keyed
//! objects all the way down.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::action::Action;
use crate::profile::{
    DUALSENSE_CONTROL_IDS, DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, KEYBOARD_PROFILE_ID,
    MEDIA_KEYS_PROFILE_ID, XBOX_PROFILE_ID,
};
use crate::CoreError;

/// Control id → action, for one profile.
pub type DeviceMapping = BTreeMap<String, Action>;

/// Profile id → that profile's mapping.
pub type DeviceMappings = BTreeMap<String, DeviceMapping>;

/// The config key holding the mappings since ADR 0006.
pub const DEVICE_MAPPINGS_KEY: &str = "deviceMappings";

/// The pre-ADR-0006 key: one button-keyed mapping for the DualSense.
pub const LEGACY_MAPPING_KEY: &str = "mapping";

/// The action bound to (profile, control), or [`Action::None`] when either
/// has no binding. Ids are compared exactly. This is the one resolution
/// point every input source routes through (DESIGN v2.4 B).
pub fn resolve_action(mappings: &DeviceMappings, profile_id: &str, control_id: &str) -> Action {
    mappings
        .get(profile_id)
        .and_then(|mapping| mapping.get(control_id))
        .cloned()
        .unwrap_or(Action::None)
}

/// [`resolve_action`], except that a profile added after configs already
/// existed — the Xbox pad or the generic gamepad — with nothing stored for it
/// falls back to its built-in layout, so a new kind of pad works before
/// Settings is opened (DESIGN v2.20). The DualSense never falls back: every
/// config holds its mapping from the first save on, so a missing one is the
/// file's own choice, and it resolves to none as it always has.
pub fn resolve_action_or_default(
    mappings: &DeviceMappings,
    profile_id: &str,
    control_id: &str,
) -> Action {
    if profile_id != DUALSENSE_PROFILE_ID && !mappings.contains_key(profile_id) {
        if let Some(defaults) = built_in_default_mapping(profile_id) {
            return defaults.get(control_id).cloned().unwrap_or(Action::None);
        }
    }
    resolve_action(mappings, profile_id, control_id)
}

/// The DualSense layout a fresh config ships with (the v1.3 layout, HK-007).
/// Every control is listed, the PS button as an explicit none.
pub fn default_mapping() -> DeviceMapping {
    let prompt = |text: &str| Action::SendPrompt(text.to_owned());
    [
        ("cross", Action::Approve),
        ("circle", Action::Interrupt),
        ("square", prompt("Continue")),
        ("triangle", Action::StopSpeaking),
        ("dpadUp", prompt("Run the tests and report the results")),
        ("dpadDown", prompt("Explain what you just did, briefly")),
        ("dpadLeft", prompt("Undo the last change you made")),
        (
            "dpadRight",
            prompt("Commit the current changes with a good message"),
        ),
        ("l1", Action::SendDraft),
        ("r1", Action::ToggleTts),
        ("l2", Action::PushToTalkDraft),
        ("r2", Action::PushToTalk),
        ("l3", Action::CycleModel),
        ("r3", Action::CycleEffort),
        ("create", Action::ShowWindow),
        ("options", Action::NewSession),
        ("touchpad", Action::CyclePermissionMode),
        ("ps", Action::None),
    ]
    .into_iter()
    .map(|(control_id, action)| (control_id.to_owned(), action))
    .collect()
}

/// The Xbox pad's default layout (DESIGN v2.19): the DualSense layout moved
/// to the same physical places, so RT talks, LT dictates, A approves and B
/// interrupts. View and Menu take Create's and Options' actions; the Xbox
/// button, which the system may consume, is an explicit none. Nothing takes
/// the touchpad's permission-mode cycle: the pad has no such control.
pub fn xbox_default_mapping() -> DeviceMapping {
    let prompt = |text: &str| Action::SendPrompt(text.to_owned());
    [
        ("a", Action::Approve),
        ("b", Action::Interrupt),
        ("x", prompt("Continue")),
        ("y", Action::StopSpeaking),
        ("dpad-up", prompt("Run the tests and report the results")),
        ("dpad-down", prompt("Explain what you just did, briefly")),
        ("dpad-left", prompt("Undo the last change you made")),
        (
            "dpad-right",
            prompt("Commit the current changes with a good message"),
        ),
        ("lb", Action::SendDraft),
        ("rb", Action::ToggleTts),
        ("lt", Action::PushToTalkDraft),
        ("rt", Action::PushToTalk),
        ("ls", Action::CycleModel),
        ("rs", Action::CycleEffort),
        ("view", Action::ShowWindow),
        ("menu", Action::NewSession),
        ("guide", Action::None),
    ]
    .into_iter()
    .map(|(control_id, action)| (control_id.to_owned(), action))
    .collect()
}

/// The generic gamepad's default layout: the same places again, by position
/// (bottom face button approves, right one interrupts, right trigger talks).
/// Home, which the system may consume, is an explicit none.
pub fn generic_gamepad_default_mapping() -> DeviceMapping {
    let prompt = |text: &str| Action::SendPrompt(text.to_owned());
    [
        ("button-1", Action::Approve),
        ("button-2", Action::Interrupt),
        ("button-3", prompt("Continue")),
        ("button-4", Action::StopSpeaking),
        ("dpad-up", prompt("Run the tests and report the results")),
        ("dpad-down", prompt("Explain what you just did, briefly")),
        ("dpad-left", prompt("Undo the last change you made")),
        (
            "dpad-right",
            prompt("Commit the current changes with a good message"),
        ),
        ("button-5", Action::SendDraft),
        ("button-6", Action::ToggleTts),
        ("left-trigger", Action::PushToTalkDraft),
        ("right-trigger", Action::PushToTalk),
        ("left-stick", Action::CycleModel),
        ("right-stick", Action::CycleEffort),
        ("select", Action::ShowWindow),
        ("start", Action::NewSession),
        ("home", Action::None),
    ]
    .into_iter()
    .map(|(control_id, action)| (control_id.to_owned(), action))
    .collect()
}

/// The keyboard profile's default layout (DESIGN v2.21): a one-pedal setup
/// works at once, F13 held talks and F14 held dictates, then a few
/// one-press actions; F19 to F24 ship unbound.
pub fn keyboard_default_mapping() -> DeviceMapping {
    [
        ("f13", Action::PushToTalk),
        ("f14", Action::PushToTalkDraft),
        ("f15", Action::SendDraft),
        ("f16", Action::Approve),
        ("f17", Action::Interrupt),
        ("f18", Action::StopSpeaking),
        ("f19", Action::None),
        ("f20", Action::None),
        ("f21", Action::None),
        ("f22", Action::None),
        ("f23", Action::None),
        ("f24", Action::None),
    ]
    .into_iter()
    .map(|(control_id, action)| (control_id.to_owned(), action))
    .collect()
}

/// The media-keys profile's default layout: every key unbound. Turning the
/// profile on takes the keys from other apps, so nothing is bound until the
/// person chooses what to bind.
pub fn media_keys_default_mapping() -> DeviceMapping {
    crate::profile::MEDIA_KEYS_CONTROL_IDS
        .iter()
        .map(|control_id| ((*control_id).to_owned(), Action::None))
        .collect()
}

/// The default layout of the built-in profile with this id, or `None` for
/// any other id. Every control of the profile is listed, none included.
pub fn built_in_default_mapping(profile_id: &str) -> Option<DeviceMapping> {
    match profile_id {
        DUALSENSE_PROFILE_ID => Some(default_mapping()),
        XBOX_PROFILE_ID => Some(xbox_default_mapping()),
        GENERIC_GAMEPAD_PROFILE_ID => Some(generic_gamepad_default_mapping()),
        KEYBOARD_PROFILE_ID => Some(keyboard_default_mapping()),
        MEDIA_KEYS_PROFILE_ID => Some(media_keys_default_mapping()),
        _ => None,
    }
}

/// The stored default: the DualSense profile carrying [`default_mapping`].
pub fn default_device_mappings() -> DeviceMappings {
    BTreeMap::from([(DUALSENSE_PROFILE_ID.to_owned(), default_mapping())])
}

/// What loading a config's mapping subtree gives: the mappings to use, and
/// whether the file must be copied to `config.pre-profiles.json` before the
/// next save rewrites it (the copy itself is the caller's: a file
/// operation, done once, never overwriting an earlier copy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingLoad {
    pub device_mappings: DeviceMappings,
    pub backup_before_save: bool,
}

/// The deepest nesting of arrays and objects config.json text may have:
/// exactly what Foundation's JSONDecoder reads (it rejects 513 levels), so
/// every file the Swift app can decode loads here too. serde_json's own limit
/// of 128 would reject files the app has always read and silently reset
/// their bindings; no limit at all would let a hostile file overflow the
/// stack, which contain() cannot catch.
pub const MAX_CONFIG_DEPTH: usize = 512;

/// [`load_device_mappings_from`] on config.json text. Fails only when the
/// text is not JSON, not a JSON object, or nested deeper than
/// [`MAX_CONFIG_DEPTH`]; the caller then treats the file as unreadable.
pub fn load_device_mappings(config_json: &str) -> Result<MappingLoad, CoreError> {
    let value = parse_config(config_json).map_err(|message| CoreError::Failed {
        message: format!("config is not JSON: {message}"),
    })?;
    match value {
        Value::Object(config) => Ok(load_device_mappings_from(&config)),
        _ => Err(CoreError::Failed {
            message: "config is not a JSON object".to_owned(),
        }),
    }
}

/// Parses config.json text with serde_json's recursion limit lifted, after
/// checking the nesting against [`MAX_CONFIG_DEPTH`] without recursing.
fn parse_config(text: &str) -> Result<Value, String> {
    let depth = max_nesting_depth(text);
    if depth > MAX_CONFIG_DEPTH {
        return Err(format!(
            "nested {depth} levels deep, more than {MAX_CONFIG_DEPTH}"
        ));
    }
    let mut deserializer = serde_json::Deserializer::from_str(text);
    deserializer.disable_recursion_limit();
    let value = Value::deserialize(&mut deserializer).map_err(|error| error.to_string())?;
    deserializer.end().map_err(|error| error.to_string())?;
    Ok(value)
}

/// How deeply arrays and objects nest in `text`, brackets inside strings not
/// counted. Malformed text gives some number; the parser rejects it anyway.
fn max_nesting_depth(text: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for byte in text.bytes() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// Loads the mapping subtree of a config.json object, as the Swift app always
/// has (HK-011 to HK-014):
///
/// ```text
/// device = config["deviceMappings"]
/// mappings = if device is an object            // only an object wins, even {}
///                decode_device_mappings(device)  // tolerant per entry
///            else if config["mapping"] decodes strictly as a legacy mapping
///                {"dualsense": that mapping}     // lossless migration
///            else
///                default_device_mappings()
/// backup   = if device is present (null too)
///                !decodes_strictly(device)       // the save would drop something
///            else
///                config has a "mapping" key      // any value, null too: migration
/// ```
///
/// The backup rule is deliberately the Swift app's, quirks included: an
/// action with an unknown sibling key decodes, so it is not copied, and the
/// sibling is lost on the next save.
pub fn load_device_mappings_from(config: &Map<String, Value>) -> MappingLoad {
    let device = config.get(DEVICE_MAPPINGS_KEY);
    let device_mappings = match device.and_then(decode_device_mappings) {
        Some(mappings) => mappings,
        None => match config
            .get(LEGACY_MAPPING_KEY)
            .and_then(decode_legacy_mapping)
        {
            Some(mapping) => BTreeMap::from([(DUALSENSE_PROFILE_ID.to_owned(), mapping)]),
            None => default_device_mappings(),
        },
    };
    let backup_before_save = match device {
        Some(value) => !decodes_strictly(value),
        None => config.contains_key(LEGACY_MAPPING_KEY),
    };
    MappingLoad {
        device_mappings,
        backup_before_save,
    }
}

/// Reads `deviceMappings` tolerantly, entry by entry: `None` unless `value`
/// is an object; a profile whose value is not an object is dropped, and so is
/// a binding that is not an action (an action from a newer build, a
/// hand-edit). Everything else is kept (HK-011).
pub fn decode_device_mappings(value: &Value) -> Option<DeviceMappings> {
    let profiles = value.as_object()?;
    Some(
        profiles
            .iter()
            .filter_map(|(profile_id, mapping)| {
                let controls = mapping.as_object()?;
                let mapping = controls
                    .iter()
                    .filter_map(|(control_id, action)| {
                        Action::from_wire(action).map(|action| (control_id.clone(), action))
                    })
                    .collect();
                Some((profile_id.clone(), mapping))
            })
            .collect(),
    )
}

/// Reads a legacy button-keyed mapping, all or nothing: an object whose every
/// key is a DualSense control id and every value an action. Anything else is
/// `None`, and the caller falls back to the defaults (the HK-012 quirk, kept
/// knowingly). An empty object is an empty mapping.
pub fn decode_legacy_mapping(value: &Value) -> Option<DeviceMapping> {
    value
        .as_object()?
        .iter()
        .map(|(control_id, action)| {
            if !DUALSENSE_CONTROL_IDS.contains(&control_id.as_str()) {
                return None;
            }
            Some((control_id.clone(), Action::from_wire(action)?))
        })
        .collect()
}

/// Whether the tolerant read would keep everything: an object of objects of
/// actions.
pub fn decodes_strictly(value: &Value) -> bool {
    value.as_object().is_some_and(|profiles| {
        profiles.values().all(|mapping| {
            mapping.as_object().is_some_and(|controls| {
                controls
                    .values()
                    .all(|action| Action::from_wire(action).is_some())
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn device_mappings_serialize_as_keyed_objects() {
        let value = serde_json::to_value(default_device_mappings()).unwrap();
        let dualsense = &value["dualsense"];
        assert!(value.is_object() && dualsense.is_object());
        assert_eq!(dualsense["r2"], json!({"pushToTalk": {}}));
        assert_eq!(
            dualsense["square"],
            json!({"sendPrompt": {"_0": "Continue"}})
        );
    }

    #[test]
    fn legacy_mapping_needs_dualsense_control_ids() {
        let known = json!({"r2": {"pushToTalk": {}}});
        assert_eq!(
            decode_legacy_mapping(&known),
            Some(BTreeMap::from([("r2".to_owned(), Action::PushToTalk)]))
        );
        let foreign = json!({"r2": {"pushToTalk": {}}, "key-1": {"approve": {}}});
        assert_eq!(decode_legacy_mapping(&foreign), None);
        assert_eq!(decode_legacy_mapping(&json!({})), Some(BTreeMap::new()));
    }

    #[test]
    fn the_default_mapping_binds_every_dualsense_control() {
        let mapping = default_mapping();
        let ids: Vec<&str> = mapping.keys().map(String::as_str).collect();
        let mut expected = DUALSENSE_CONTROL_IDS.to_vec();
        expected.sort_unstable();
        assert_eq!(ids, expected);
    }

    #[test]
    fn every_built_in_default_binds_every_control_of_its_profile() {
        for id in crate::profile::BUILT_IN_PROFILE_IDS {
            let profile = crate::profile::built_in_profile(id).unwrap();
            let mapping = built_in_default_mapping(id).unwrap();
            let mut controls: Vec<&str> = profile.controls.iter().map(|c| c.id.as_str()).collect();
            controls.sort_unstable();
            let bound: Vec<&str> = mapping.keys().map(String::as_str).collect();
            assert_eq!(bound, controls, "{id}");
        }
        assert_eq!(built_in_default_mapping("pedal"), None);
    }

    #[test]
    fn guide_and_home_default_to_none() {
        assert_eq!(xbox_default_mapping()["guide"], Action::None);
        assert_eq!(generic_gamepad_default_mapping()["home"], Action::None);
    }

    #[test]
    fn only_an_object_config_loads() {
        assert!(load_device_mappings("[]").is_err());
        assert!(load_device_mappings("not json").is_err());
        let load = load_device_mappings("{}").unwrap();
        assert_eq!(load.device_mappings, default_device_mappings());
        assert!(!load.backup_before_save);
    }

    /// `{"deviceMappings":{"dualsense":{"r2":{"approve":{"note":[[…]]}}}}}`,
    /// nested `depth` levels in all.
    fn nested_config(depth: usize) -> String {
        let arrays = depth - 5;
        format!(
            r#"{{"deviceMappings":{{"dualsense":{{"r2":{{"approve":{{"note":{}{}}}}}}}}}}}"#,
            "[".repeat(arrays),
            "]".repeat(arrays)
        )
    }

    #[test]
    fn a_deeply_nested_config_keeps_its_bindings() {
        // Past serde_json's default limit of 128, up to JSONDecoder's 512:
        // the Swift app has always read these, so the core must too.
        for depth in [127, 200, 400, MAX_CONFIG_DEPTH] {
            let load = load_device_mappings(&nested_config(depth)).unwrap();
            assert_eq!(
                resolve_action(&load.device_mappings, "dualsense", "r2"),
                Action::Approve,
                "depth {depth}"
            );
        }
        assert!(load_device_mappings(&nested_config(MAX_CONFIG_DEPTH + 1)).is_err());
    }

    #[test]
    fn the_deepest_config_fits_a_small_thread_stack() {
        // The app loads its config on the main thread (8 MiB of stack). A
        // release build fits this in 512 KiB; an unoptimised one in 1 MiB.
        let text = nested_config(MAX_CONFIG_DEPTH);
        let worker = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || load_device_mappings(&text).is_ok())
            .unwrap();
        assert!(worker.join().unwrap());
    }

    #[test]
    fn brackets_inside_strings_do_not_count_as_nesting() {
        assert_eq!(max_nesting_depth(r#"{"a":"[[[{{\"]]"}"#), 1);
        assert_eq!(max_nesting_depth(r#"[[],{"b":[1]}]"#), 3);
    }

    #[test]
    fn unmapped_resolves_to_none() {
        let mappings = default_device_mappings();
        assert_eq!(
            resolve_action(&mappings, "dualsense", "r2"),
            Action::PushToTalk
        );
        assert_eq!(resolve_action(&mappings, "dualsense", "zz"), Action::None);
        assert_eq!(resolve_action(&mappings, "pedal", "r2"), Action::None);
    }
}

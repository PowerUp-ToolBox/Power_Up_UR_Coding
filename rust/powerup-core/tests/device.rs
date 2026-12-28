//! Plays the `Tests/Fixtures/device/` tables (spec #97, slice 2.2) against
//! the core: the same files `DeviceFixtureTests` plays against the Swift app.

mod support;

use std::collections::BTreeSet;

use powerup_core::hold::{HoldState, TestModeState};
use powerup_core::intent::ControlPhase;
use powerup_core::keys::{KeyEvent, KeyState};
use powerup_core::picture::built_in_picture;
use powerup_core::profile::{
    built_in_profile, control_for_element, dualsense_profile, element_for_control, ControlKind,
    DeviceProfile, DUALSENSE_CONTROL_IDS, XBOX_PROFILE_ID,
};
use powerup_core::shortcuts::{shortcuts_profile, ShortcutOs, SHORTCUTS_PROFILE_ID};
use powerup_core::slots::select_active_controller;
use serde_json::Value;
use support::{
    action_from_descriptor, case_table, controller_descriptor, controller_from, effect_descriptor,
    phase_from,
};

fn fail(file: &str, name: &str, reason: &str, expected: &Value, actual: &Value) -> String {
    format!("{file} case {name:?} failed (guards: {reason})\n  expected: {expected}\n  actual:   {actual}")
}

#[test]
fn control_kind_cases() {
    let file = "control-kind.json";
    for case in case_table("device", file).cases {
        let name = case
            .input
            .as_str()
            .unwrap_or_else(|| panic!("{file} case {:?}: input must be a string", case.name));
        let kind = ControlKind::from_wire(name);
        let actual = kind.map_or(Value::Null, |kind| Value::from(kind.wire_name()));
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        // Through serde too, as a profile file is read and written back.
        let read = serde_json::from_value::<ControlKind>(case.input.clone()).ok();
        assert_eq!(read, kind, "{file} case {:?}: serde read", case.name);
        if let Some(kind) = read {
            assert_eq!(serde_json::to_value(kind).unwrap(), actual);
        }
    }
}

#[test]
fn profile_decode_cases() {
    let file = "profile-decode.json";
    for case in case_table("device", file).cases {
        let actual = serde_json::from_value::<DeviceProfile>(case.input.clone())
            .map_or(Value::Null, |profile| {
                serde_json::to_value(profile).unwrap()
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
fn dualsense_profile_case() {
    let file = "dualsense-profile.json";
    for case in case_table("device", file).cases {
        let actual = serde_json::to_value(dualsense_profile()).unwrap();
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        let ids: Vec<&str> = case.expected["controls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|control| control["id"].as_str())
            .collect();
        assert_eq!(ids, DUALSENSE_CONTROL_IDS, "{file}: control order");
    }
}

#[test]
fn built_in_profile_cases() {
    let file = "built-in-profiles.json";
    for case in case_table("device", file).cases {
        let id = case.input["profileID"]
            .as_str()
            .unwrap_or_else(|| panic!("{file} case {:?}: profileID must be a string", case.name));
        let profile = built_in_profile(id);
        let actual = serde_json::to_value(&profile).unwrap();
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        if case.expected.is_null() {
            continue;
        }
        // Round trip: the stored object reads back as the same profile.
        let read: DeviceProfile = serde_json::from_value(case.expected.clone())
            .unwrap_or_else(|error| panic!("{file} case {:?}: {error}", case.name));
        assert_eq!(
            Some(read),
            profile,
            "{file} case {:?}: round trip",
            case.name
        );
    }
}

/// `view/device-names.json` (DESIGN v2.75): the core names the
/// keyboard-type devices as the chips do, on every OS. The apps play the
/// chip and group columns.
#[test]
fn device_name_cases() {
    let file = "device-names.json";
    for case in case_table("view", file).cases {
        let id = case.input["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{file} case {:?}: id must be a string", case.name));
        let names: Vec<String> = if id == SHORTCUTS_PROFILE_ID {
            [ShortcutOs::MacOs, ShortcutOs::Windows, ShortcutOs::Linux]
                .into_iter()
                .map(|os| shortcuts_profile(&[], os).display_name)
                .collect()
        } else {
            let profile = built_in_profile(id)
                .unwrap_or_else(|| panic!("{file} case {:?}: {id} is built in", case.name));
            vec![profile.display_name]
        };
        for name in names {
            assert_eq!(
                Value::from(name),
                case.input["displayName"],
                "{file} case {:?}: the core's display name (guards: {})",
                case.name,
                case.reason
            );
        }
    }
}

#[test]
fn profile_picture_cases() {
    let file = "profile-pictures.json";
    for case in case_table("device", file).cases {
        let id = case.input["profileID"]
            .as_str()
            .unwrap_or_else(|| panic!("{file} case {:?}: profileID must be a string", case.name));
        let picture = built_in_picture(id);
        let actual = picture.as_ref().map_or(Value::Null, |picture| {
            let json = serde_json::to_value(picture).unwrap();
            let column = |key: &str| -> Vec<Value> {
                json["controls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|control| control[key].clone())
                    .collect()
            };
            let tagged = |tag: &str| {
                json["body"].as_array().map_or(0, |body| {
                    body.iter().filter(|art| art["tag"] == tag).count()
                })
            };
            // The canvases are whole numbers; the table writes them so.
            let whole = |value: f32| {
                assert_eq!(value.fract(), 0.0, "{file} case {:?}", case.name);
                value as i64
            };
            serde_json::json!({
                "width": whole(picture.width),
                "height": whole(picture.height),
                "bodyArt": json["body"].as_array().map_or(0, Vec::len),
                "lightBarArt": tagged("lightbar"),
                "deckArt": tagged("deck"),
                "controlIds": column("controlId"),
                "labels": column("label"),
            })
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        // The picture draws exactly the built-in profile's controls.
        let profile_ids: Option<Vec<String>> = built_in_profile(id)
            .map(|profile| profile.controls.into_iter().map(|c| c.id).collect());
        let drawn: Option<Vec<String>> =
            picture.map(|picture| picture.controls.into_iter().map(|c| c.control_id).collect());
        assert_eq!(drawn, profile_ids, "{file} case {:?}: coverage", case.name);
    }
}

#[test]
fn element_control_cases() {
    let file = "element-controls.json";
    for case in case_table("device", file).cases {
        let text = |key: &str| {
            case.input[key]
                .as_str()
                .unwrap_or_else(|| panic!("{file} case {:?}: {key} must be a string", case.name))
        };
        let actual = match control_for_element(text("profileID"), text("element")) {
            Some(control) => Value::String(control.to_owned()),
            None => Value::Null,
        };
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        // The inverse (DESIGN v2.61 B): the control found is that element.
        if let Some(control) = case.expected.as_str() {
            assert_eq!(
                element_for_control(text("profileID"), control),
                Some(text("element")),
                "{file} case {:?}: element_for_control is not the inverse",
                case.name
            );
        }
    }
}

#[test]
fn key_sequence_cases() {
    let file = "key-sequence.json";
    for case in case_table("device", file).cases {
        let profile = case.input["profileID"]
            .as_str()
            .unwrap_or_else(|| panic!("{file} case {:?}: profileID must be a string", case.name));
        let flag = |event: &Value, key: &str| {
            event[key]
                .as_bool()
                .unwrap_or_else(|| panic!("{file} case {:?}: {key} must be a bool", case.name))
        };
        let mut state = KeyState::default();
        let mut phases = Vec::new();
        let phase = |control: &str, phase: ControlPhase| {
            let name = match phase {
                ControlPhase::Began => "began",
                ControlPhase::Ended => "ended",
            };
            serde_json::json!({"control": control, "phase": name})
        };
        for event in case.input["events"]
            .as_array()
            .unwrap_or_else(|| panic!("{file} case {:?}: events must be a list", case.name))
        {
            let event = KeyEvent {
                key: event["key"].as_str().unwrap_or_default().to_owned(),
                down: flag(event, "down"),
                is_repeat: flag(event, "isRepeat"),
                has_command_modifier: flag(event, "hasCommandModifier"),
            };
            let step = state.step(profile, &event);
            state = step.state;
            if let Some((control, p)) = step.phase {
                phases.push(phase(&control, p));
            }
        }
        if flag(&case.input, "releaseAll") {
            for control in state.release_all() {
                phases.push(phase(&control, ControlPhase::Ended));
            }
        }
        let actual = Value::Array(phases);
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

#[test]
fn no_xbox_control_id_is_a_dualsense_id() {
    let xbox = built_in_profile(XBOX_PROFILE_ID).unwrap();
    for control in &xbox.controls {
        assert!(
            !DUALSENSE_CONTROL_IDS.contains(&control.id.as_str()),
            "xbox reuses the DualSense id {:?}",
            control.id
        );
    }
}

#[test]
fn slot_selection_cases() {
    let file = "slot-selection.json";
    for case in case_table("device", file).cases {
        let connected: Vec<_> = case.input["mostRecentlyConnectedFirst"]
            .as_array()
            .unwrap_or_else(|| panic!("{file} case {:?}: no controller list", case.name))
            .iter()
            .map(controller_from)
            .collect();
        let pinned = match &case.input["pinnedID"] {
            Value::Null => None,
            Value::String(id) => Some(id.as_str()),
            other => panic!("{file} case {:?}: pinnedID {other}", case.name),
        };
        let actual =
            select_active_controller(&connected, pinned).map_or(Value::Null, controller_descriptor);
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

#[test]
fn connection_identity_cases() {
    let file = "connection-identity.json";
    for case in case_table("device", file).cases {
        let text = |key: &str| {
            case.input[key]
                .as_str()
                .unwrap_or_else(|| panic!("{file} case {:?}: {key}", case.name))
                .to_owned()
        };
        let taken: BTreeSet<String> = case.input["taken"]
            .as_array()
            .unwrap_or_else(|| panic!("{file} case {:?}: taken", case.name))
            .iter()
            .map(|id| id.as_str().unwrap_or_default().to_owned())
            .collect();
        let (id, display_name) =
            powerup_core::slots::connection_identity(&text("kind"), &text("name"), &taken);
        let actual = serde_json::json!({ "id": id, "displayName": display_name });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

/// One state per case, starting idle and passed from step to step, as the
/// Swift adapter keeps it between presses.
#[test]
fn hold_rule_cases() {
    let file = "hold-rule.json";
    let mut seen = BTreeSet::new();
    for case in case_table("device", file).cases {
        let steps = case.input["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("{file} case {:?}: no steps", case.name));
        let mut state = HoldState::default();
        let mut effects = Vec::new();
        for step in steps {
            let next = if step["releaseAll"] == true {
                state.release_all()
            } else {
                let control = step["control"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{file} case {:?}: bad step {step}", case.name));
                let toggle = step["toggleCaptureActive"]
                    .as_bool()
                    .unwrap_or_else(|| panic!("{file} case {:?}: bad step {step}", case.name));
                state.step(
                    &action_from_descriptor(&step["action"]),
                    control,
                    phase_from(&step["phase"]),
                    toggle,
                )
            };
            seen.insert(next.effect.name());
            effects.push(effect_descriptor(&next.effect));
            state = next.state;
        }
        let actual = serde_json::json!({"effects": effects, "owner": state.owner});
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
    // The table speaks the whole vocabulary, so every Rust name is checked
    // against a value the Swift app produced.
    assert_eq!(
        seen,
        BTreeSet::from([
            "beginCapture",
            "cancelCapture",
            "deliver",
            "endCapture",
            "ignore"
        ])
    );
}

/// Test mode (DESIGN v2.55 A): one state per case, starting idle with
/// nothing down, passed from step to step as the apps keep it.
#[test]
fn test_mode_cases() {
    let file = "test-mode.json";
    let mut seen = BTreeSet::new();
    for case in case_table("device", file).cases {
        let steps = case.input["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("{file} case {:?}: no steps", case.name));
        let mut state = TestModeState::default();
        let mut effects = Vec::new();
        for step in steps {
            let bad = format!("{file} case {:?}: bad step {step}", case.name);
            let control = step["control"].as_str().expect(&bad);
            let toggle = step["toggleCaptureActive"].as_bool().expect(&bad);
            let action = action_from_descriptor(&step["action"]);
            let phase = phase_from(&step["phase"]);
            let next = state.step(&action, control, phase, toggle);
            assert_eq!(next.report.control_id, control, "{file} {:?}", case.name);
            assert_eq!(next.report.phase, phase, "{file} {:?}", case.name);
            assert_eq!(next.report.action, action, "{file} {:?}", case.name);
            seen.insert(next.report.effect.name());
            effects.push(effect_descriptor(&next.report.effect));
            state = next.state;
        }
        let actual = serde_json::json!({
            "effects": effects,
            "owner": state.hold.owner,
            "down": state.down,
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
    assert_eq!(
        seen,
        BTreeSet::from([
            "beginCapture",
            "cancelCapture",
            "deliver",
            "endCapture",
            "ignore"
        ])
    );
}

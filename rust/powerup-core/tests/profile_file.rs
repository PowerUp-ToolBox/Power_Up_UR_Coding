//! Plays `Tests/Fixtures/device/profile-file.json`, `profile-load.json`,
//! `profile-match.json` and `pad-profile.json` against the core (DESIGN
//! v2.24, v2.61), the files
//! `ProfileFileFixtureTests` plays against the Swift app, and checks the
//! published schema against the one the core builds.

mod support;

use std::path::PathBuf;

use powerup_core::profile::DeviceProfile;
use powerup_core::profile_file::{
    json_schema, load_profiles, matching_profile, pad_profile, pad_profile_reason,
    parse_profile_file, DeviceIdentity, LoadedProfile, PadProfileSource, ProfileFile, ProfileMatch,
    ProfileSource,
};
use serde_json::{json, Value};
use support::{case_table, line_input_bytes};

fn fail(file: &str, name: &str, reason: &str, expected: &Value, actual: &Value) -> String {
    format!("{file} case {name:?} failed (guards: {reason})\n  expected: {expected}\n  actual:   {actual}")
}

#[test]
fn profile_file_cases() {
    let file = "profile-file.json";
    for case in case_table("device", file).cases {
        let text = case.input.as_str().expect("a file's text");
        let actual = match parse_profile_file(text) {
            Ok(profile) => profile.to_value(),
            Err(message) => json!({ "error": message }),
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
fn profile_load_cases() {
    let file = "profile-load.json";
    for case in case_table("device", file).cases {
        let sources = case.input["files"]
            .as_array()
            .expect("files")
            .iter()
            .map(|file| ProfileSource {
                file_name: file["name"].as_str().expect("name").to_owned(),
                bytes: line_input_bytes(&file["text"]),
            })
            .collect();
        let load = load_profiles(sources);
        let actual = json!({
            "profiles": load.profiles.iter().map(|p| json!({"file": p.file_name, "id": p.file.profile.id})).collect::<Vec<_>>(),
            "problems": load.problems.iter().map(|p| json!({"file": p.file_name, "message": p.message})).collect::<Vec<_>>(),
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

fn match_from(value: &Value) -> Option<ProfileMatch> {
    let object = value.as_object()?;
    Some(ProfileMatch {
        vendor_id: object.get("vendorID").and_then(Value::as_i64),
        product_id: object.get("productID").and_then(Value::as_i64),
        product_category: object
            .get("productCategory")
            .and_then(Value::as_str)
            .map(str::to_owned),
        name_pattern: object
            .get("namePattern")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn identity_from(device: &Value) -> DeviceIdentity {
    DeviceIdentity {
        vendor_id: device.get("vendorID").and_then(Value::as_i64),
        product_id: device.get("productID").and_then(Value::as_i64),
        product_category: device
            .get("productCategory")
            .and_then(Value::as_str)
            .map(str::to_owned),
        name: device["name"].as_str().unwrap_or_default().to_owned(),
    }
}

#[test]
fn profile_match_cases() {
    let file = "profile-match.json";
    for case in case_table("device", file).cases {
        let profiles: Vec<LoadedProfile> = case.input["profiles"]
            .as_array()
            .expect("profiles")
            .iter()
            .map(|p| LoadedProfile {
                file_name: String::new(),
                file: ProfileFile {
                    profile: DeviceProfile {
                        id: p["id"].as_str().expect("id").to_owned(),
                        display_name: String::new(),
                        controls: vec![],
                    },
                    default_mapping: Default::default(),
                    match_rule: match_from(&p["match"]),
                    report: None,
                    element_controls: Default::default(),
                },
            })
            .collect();
        let identity = identity_from(&case.input["device"]);
        let actual = matching_profile(&profiles, &identity)
            .map_or(Value::Null, |p| Value::String(p.file.profile.id.clone()));
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
    }
}

#[test]
fn pad_profile_cases() {
    let file = "pad-profile.json";
    for case in case_table("device", file).cases {
        let input = &case.input;
        let profiles: Vec<LoadedProfile> = input["profiles"]
            .as_array()
            .expect("profiles")
            .iter()
            .map(|p| LoadedProfile {
                file_name: p["file"].as_str().expect("file").to_owned(),
                file: ProfileFile {
                    profile: DeviceProfile {
                        id: p["id"].as_str().expect("id").to_owned(),
                        display_name: String::new(),
                        controls: vec![],
                    },
                    default_mapping: Default::default(),
                    match_rule: match_from(&p["match"]),
                    report: None,
                    element_controls: p["elements"]
                        .as_object()
                        .expect("elements")
                        .iter()
                        .map(|(element, control)| {
                            (
                                element.clone(),
                                control.as_str().expect("control").to_owned(),
                            )
                        })
                        .collect(),
                },
            })
            .collect();
        let disabled: Vec<String> = input["disabled"]
            .as_array()
            .expect("disabled")
            .iter()
            .map(|key| key.as_str().expect("key").to_owned())
            .collect();
        let resolved = pad_profile(
            input["builtIn"].as_str().expect("builtIn"),
            &identity_from(&input["device"]),
            &profiles,
            &disabled,
            input["picked"].as_str(),
            input["current"].as_str(),
        );
        let source = match resolved.source {
            PadProfileSource::Picked => "picked",
            PadProfileSource::Matched(_) => "matched",
            PadProfileSource::BuiltIn => "builtIn",
        };
        let actual = json!({
            "profile": resolved.profile_id,
            "source": source,
            "file": resolved.file_name,
            "reason": pad_profile_reason(&resolved),
        });
        assert_eq!(
            actual,
            case.expected,
            "{}",
            fail(file, &case.name, &case.reason, &case.expected, &actual)
        );
        // The element map is the file's for a file, the built-in table's
        // otherwise.
        let expected_elements = profiles
            .iter()
            .find(|p| Some(&p.file_name) == resolved.file_name.as_ref())
            .map(|p| p.file.element_controls.clone());
        match expected_elements {
            Some(elements) => assert_eq!(resolved.element_controls, elements, "{}", case.name),
            None => assert!(
                resolved.element_controls.iter().all(|(element, control)| {
                    powerup_core::profile::control_for_element(&resolved.profile_id, element)
                        == Some(control.as_str())
                }) && !resolved.element_controls.is_empty(),
                "{}",
                case.name
            ),
        }
    }
}

/// `docs/profile-schema.json` must be what the core builds; CI runs this.
/// `POWERUP_WRITE_PROFILE_SCHEMA=1 cargo test --test profile_file` rewrites it.
#[test]
fn the_published_schema_is_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/profile-schema.json");
    // As published: pretty JSON with a trailing newline.
    let expected = format!(
        "{}\n",
        serde_json::to_string_pretty(&json_schema()).expect("schema")
    );
    if std::env::var_os("POWERUP_WRITE_PROFILE_SCHEMA").is_some() {
        std::fs::write(&path, &expected).expect("write the schema");
    }
    // A Windows checkout may turn the file's line ends into CRLF.
    let published = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        published == expected,
        "docs/profile-schema.json differs from profile_file::json_schema(); run \
         POWERUP_WRITE_PROFILE_SCHEMA=1 cargo test --test profile_file and commit the file"
    );
}

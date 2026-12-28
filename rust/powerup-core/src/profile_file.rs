//! Profile files (spec #108 step 4.3.1, DESIGN v2.24): a device profile a
//! person writes and drops in their profiles folder, with its default
//! layout, the rule that attaches it to hardware, and the reserved `report`
//! object.
//!
//! The format is versioned (`formatVersion`, now 1). A file is read
//! tolerantly where a newer file may differ (unknown keys are read past, an
//! action from a newer build drops its one binding, a match rule this build
//! does not know is ignored) and strictly where a mistake would surprise
//! the person (a bad id, a binding for a control the profile lacks). The
//! loader reports every file it skips by name, and built-in profiles win on
//! an id collision.
//!
//! The JSON schema published at `docs/profile-schema.json` is built here
//! from the same constants ([`json_schema`]); `tests/profile_file.rs` fails
//! when the committed file differs.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::action::{Action, WIRE_NAMES};
use crate::inventory::{plugin_key, PluginKind};
use crate::mapping::DeviceMapping;
use crate::profile::{
    control_for_element, ControlKind, DeviceProfile, BUILT_IN_PROFILE_IDS, GAMEPAD_ELEMENTS,
    GAMEPAD_PROFILE_IDS,
};

/// The profile file format this build reads and writes.
pub const PROFILE_FORMAT_VERSION: i64 = 1;

/// The longest profile or control id, in characters.
pub const MAX_ID_LENGTH: usize = 64;

/// How a profile recognises its hardware. Every rule given must hold; a
/// match with no rule this build knows matches nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileMatch {
    /// The USB/Bluetooth vendor id, 0–65535.
    pub vendor_id: Option<i64>,
    /// The USB/Bluetooth product id, 0–65535.
    pub product_id: Option<i64>,
    /// The product category the platform reports, compared without case
    /// (GameController's `productCategory` on macOS).
    pub product_category: Option<String>,
    /// A pattern for the device's name: `*` is any run of characters, `?`
    /// one character, everything else itself without case; it must cover
    /// the whole name.
    pub name_pattern: Option<String>,
}

impl ProfileMatch {
    /// How many rules it has: the more, the more specific.
    pub fn rule_count(&self) -> usize {
        usize::from(self.vendor_id.is_some())
            + usize::from(self.product_id.is_some())
            + usize::from(self.product_category.is_some())
            + usize::from(self.name_pattern.is_some())
    }

    /// Whether the device meets every rule. A rule on a fact the platform
    /// does not know (no vendor id, say) does not hold.
    pub fn matches(&self, device: &DeviceIdentity) -> bool {
        if self.rule_count() == 0 {
            return false;
        }
        let vendor = self.vendor_id.is_none_or(|id| device.vendor_id == Some(id));
        let product = self
            .product_id
            .is_none_or(|id| device.product_id == Some(id));
        let category = self.product_category.as_ref().is_none_or(|category| {
            device
                .product_category
                .as_ref()
                .is_some_and(|known| fold(known) == fold(category))
        });
        let name = self
            .name_pattern
            .as_ref()
            .is_none_or(|pattern| glob_matches(pattern, &device.name));
        vendor && product && category && name
    }
}

/// What the platform knows about a connected device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub vendor_id: Option<i64>,
    pub product_id: Option<i64>,
    pub product_category: Option<String>,
    pub name: String,
}

/// One profile file, read.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileFile {
    pub profile: DeviceProfile,
    /// The layout used while the person has stored none for this profile.
    pub default_mapping: DeviceMapping,
    pub match_rule: Option<ProfileMatch>,
    /// Reserved (DESIGN v2.7 D): kept as written, never interpreted.
    pub report: Option<Value>,
    /// The controls bound to a standard gamepad element by their `element`
    /// key (DESIGN v2.61 A): element name → control id. Only a file with
    /// at least one can attach to a gamepad.
    pub element_controls: BTreeMap<String, String>,
}

impl ProfileFile {
    /// The file's normalized form: what [`parse_profile_file`] read, written
    /// back. The fixtures compare this.
    pub fn to_value(&self) -> Value {
        let mapping: Map<String, Value> = self
            .default_mapping
            .iter()
            .map(|(control, action)| (control.clone(), action.to_wire()))
            .collect();
        let match_value = self.match_rule.as_ref().map(|rule| {
            let mut object = Map::new();
            if let Some(id) = rule.vendor_id {
                object.insert("vendorID".into(), json!(id));
            }
            if let Some(id) = rule.product_id {
                object.insert("productID".into(), json!(id));
            }
            if let Some(category) = &rule.product_category {
                object.insert("productCategory".into(), json!(category));
            }
            if let Some(pattern) = &rule.name_pattern {
                object.insert("namePattern".into(), json!(pattern));
            }
            Value::Object(object)
        });
        let mut profile = serde_json::to_value(&self.profile).unwrap_or(Value::Null);
        // Each element binding goes back on its control, as the file has it.
        if let Some(Value::Array(controls)) = profile.get_mut("controls") {
            for control in controls.iter_mut() {
                let Value::Object(fields) = control else {
                    continue;
                };
                let id = fields.get("id").and_then(Value::as_str).unwrap_or_default();
                if let Some((element, _)) = self.element_controls.iter().find(|(_, c)| *c == id) {
                    fields.insert("element".into(), json!(element));
                }
            }
        }
        json!({
            "formatVersion": PROFILE_FORMAT_VERSION,
            "profile": profile,
            "defaultMapping": Value::Object(mapping),
            "match": match_value,
            "report": self.report.clone(),
        })
    }
}

/// Reads one profile file's text. The error is a sentence for the person,
/// shown beside the file's name.
pub fn parse_profile_file(text: &str) -> Result<ProfileFile, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let value: Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "It isn't valid JSON (line {}, column {}).",
            error.line(),
            error.column()
        )
    })?;
    let Value::Object(root) = value else {
        return Err("It isn't a JSON object.".into());
    };
    match root.get("formatVersion") {
        None => return Err("It has no formatVersion; this PowerUp reads format 1.".into()),
        Some(version) => match version.as_i64() {
            Some(PROFILE_FORMAT_VERSION) => {}
            Some(newer) if newer > PROFILE_FORMAT_VERSION => {
                return Err(format!(
                    "It is format {newer}, made for a newer PowerUp; this one reads format 1."
                ))
            }
            _ => return Err("Its formatVersion must be the number 1.".into()),
        },
    }
    let profile: DeviceProfile = serde_json::from_value(Value::Object(root.clone()))
        .map_err(|error| format!("Its profile fields are wrong: {}.", strip_position(&error)))?;
    check_profile_id(&profile.id)?;
    if profile.controls.is_empty() {
        return Err("It has no controls.".into());
    }
    let mut seen = Vec::with_capacity(profile.controls.len());
    for control in &profile.controls {
        check_control_id(&control.id)?;
        if seen.contains(&control.id.as_str()) {
            return Err(format!("The control id \"{}\" is used twice.", control.id));
        }
        seen.push(control.id.as_str());
    }
    let element_controls = parse_elements(&root, &profile)?;
    let default_mapping = match root.get("defaultMapping") {
        None | Some(Value::Null) => DeviceMapping::new(),
        Some(Value::Object(bindings)) => {
            let mut mapping = DeviceMapping::new();
            for (control, action) in bindings {
                if !seen.contains(&control.as_str()) {
                    return Err(format!(
                        "defaultMapping names \"{control}\", which isn't one of its controls."
                    ));
                }
                // An action from a newer build drops its one binding.
                if let Some(action) = Action::from_wire(action) {
                    mapping.insert(control.clone(), action);
                }
            }
            mapping
        }
        Some(_) => return Err("Its defaultMapping must be an object.".into()),
    };
    let match_rule = match root.get("match") {
        None | Some(Value::Null) => None,
        Some(Value::Object(rules)) => Some(parse_match(rules)?),
        Some(_) => return Err("Its match must be an object.".into()),
    };
    let report = root.get("report").filter(|v| !v.is_null()).cloned();
    Ok(ProfileFile {
        profile,
        default_mapping,
        match_rule,
        report,
        element_controls,
    })
}

/// Each control's optional `element` key (DESIGN v2.61 A). An element this
/// build doesn't know is read past, as an unknown match rule is; one named
/// twice, or on a control that isn't a button, fails the file.
fn parse_elements(
    root: &Map<String, Value>,
    profile: &DeviceProfile,
) -> Result<BTreeMap<String, String>, String> {
    let mut elements = BTreeMap::new();
    let Some(Value::Array(raw)) = root.get("controls") else {
        return Ok(elements);
    };
    for (control, raw) in profile.controls.iter().zip(raw) {
        let element = match raw.get("element") {
            None | Some(Value::Null) => continue,
            Some(Value::String(element)) => element,
            Some(_) => {
                return Err(format!(
                    "The control \"{}\" has an element that isn't a string.",
                    control.id
                ))
            }
        };
        if !GAMEPAD_ELEMENTS.contains(&element.as_str()) {
            continue;
        }
        if control.kind != ControlKind::Button {
            return Err(format!(
                "The control \"{}\" names an element, so it must be a button.",
                control.id
            ));
        }
        if elements.contains_key(element) {
            return Err(format!("The element \"{element}\" is used twice."));
        }
        elements.insert(element.clone(), control.id.clone());
    }
    Ok(elements)
}

fn parse_match(rules: &Map<String, Value>) -> Result<ProfileMatch, String> {
    let device_id = |key: &str| -> Result<Option<i64>, String> {
        match rules.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match value.as_i64() {
                Some(id) if (0..=0xFFFF).contains(&id) => Ok(Some(id)),
                _ => Err(format!(
                    "match.{key} must be a whole number from 0 to 65535."
                )),
            },
        }
    };
    let text = |key: &str| -> Result<Option<String>, String> {
        match rules.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if !text.trim().is_empty() => Ok(Some(text.clone())),
            Some(_) => Err(format!("match.{key} must be a non-empty string.")),
        }
    };
    Ok(ProfileMatch {
        vendor_id: device_id("vendorID")?,
        product_id: device_id("productID")?,
        product_category: text("productCategory")?,
        name_pattern: text("namePattern")?,
    })
}

/// A profile id: 1–64 lowercase letters, digits and dashes, starting and
/// ending with a letter or digit.
fn check_profile_id(id: &str) -> Result<(), String> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let ends_ok = |c: Option<char>| c.is_some_and(|c| c != '-');
    if id.is_empty()
        || id.chars().count() > MAX_ID_LENGTH
        || !id.chars().all(allowed)
        || !ends_ok(id.chars().next())
        || !ends_ok(id.chars().last())
    {
        return Err(format!(
            "The id \"{id}\" must be 1 to 64 lowercase letters, digits and dashes."
        ));
    }
    Ok(())
}

/// A control id: 1–64 characters, none of them a space, a control character
/// or `/` (which the hold rule uses to join a profile and a control).
fn check_control_id(id: &str) -> Result<(), String> {
    let bad = |c: char| c.is_whitespace() || c.is_control() || c == '/';
    if id.is_empty() || id.chars().count() > MAX_ID_LENGTH || id.chars().any(bad) {
        return Err(format!(
            "The control id \"{id}\" must be 1 to 64 characters with no spaces or \"/\"."
        ));
    }
    Ok(())
}

/// serde's message without its " at line L column C" tail, which points into
/// the re-read object rather than the file.
fn strip_position(error: &serde_json::Error) -> String {
    let message = error.to_string();
    match message.find(" at line ") {
        Some(index) => message[..index].to_owned(),
        None => message,
    }
}

fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Whether `pattern` covers all of `name`: `*` any run, `?` one character,
/// everything else itself without case.
pub fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = fold(pattern).chars().collect();
    let name: Vec<char> = fold(name).chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((star_p, star_n)) => {
                    p = star_p + 1;
                    n = star_n + 1;
                    star = Some((star_p, star_n + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// One file in the profiles folder: its name and bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSource {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// A file the loader skipped, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProblem {
    pub file_name: String,
    pub message: String,
}

/// A profile the loader kept, with the file it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProfile {
    pub file_name: String,
    pub file: ProfileFile,
}

/// What a scan of the profiles folder found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileLoad {
    /// Kept profiles, in file-name order.
    pub profiles: Vec<LoadedProfile>,
    /// Skipped files, in file-name order.
    pub problems: Vec<ProfileProblem>,
}

/// Reads the profiles folder's files: only names ending in `.json` (any
/// case) that do not start with `.` are looked at, in byte order of their
/// names. A file that does not read is reported and skipped; a profile with
/// a built-in profile's id, or one an earlier file already took, is
/// reported and skipped (bundled profiles win).
pub fn load_profiles(mut sources: Vec<ProfileSource>) -> ProfileLoad {
    sources.retain(|source| {
        !source.file_name.starts_with('.') && source.file_name.to_lowercase().ends_with(".json")
    });
    sources.sort_by(|a, b| a.file_name.as_bytes().cmp(b.file_name.as_bytes()));
    let mut load = ProfileLoad::default();
    for source in sources {
        let problem = |message: String| ProfileProblem {
            file_name: source.file_name.clone(),
            message,
        };
        let Ok(text) = std::str::from_utf8(&source.bytes) else {
            load.problems.push(problem("It isn't UTF-8 text.".into()));
            continue;
        };
        let file = match parse_profile_file(text) {
            Ok(file) => file,
            Err(message) => {
                load.problems.push(problem(message));
                continue;
            }
        };
        let id = file.profile.id.clone();
        if BUILT_IN_PROFILE_IDS.contains(&id.as_str()) {
            load.problems.push(problem(format!(
                "Its id \"{id}\" belongs to a built-in profile, which wins."
            )));
            continue;
        }
        if let Some(first) = load.profiles.iter().find(|p| p.file.profile.id == id) {
            load.problems.push(problem(format!(
                "Its id \"{id}\" is already used by {}.",
                first.file_name
            )));
            continue;
        }
        load.profiles.push(LoadedProfile {
            file_name: source.file_name,
            file,
        });
    }
    load
}

/// The profile that attaches to a device: of those whose match holds, the
/// one with the most rules, and of equals the first in load order.
pub fn matching_profile<'a>(
    profiles: &'a [LoadedProfile],
    device: &DeviceIdentity,
) -> Option<&'a LoadedProfile> {
    best_match(profiles.iter(), device)
}

fn best_match<'a>(
    profiles: impl Iterator<Item = &'a LoadedProfile>,
    device: &DeviceIdentity,
) -> Option<&'a LoadedProfile> {
    let mut best: Option<(&LoadedProfile, usize)> = None;
    for loaded in profiles {
        let Some(rule) = &loaded.file.match_rule else {
            continue;
        };
        if !rule.matches(device) {
            continue;
        }
        let count = rule.rule_count();
        if best.is_none_or(|(_, best_count)| count > best_count) {
            best = Some((loaded, count));
        }
    }
    best.map(|(loaded, _)| loaded)
}

/// Why a gamepad uses its profile (DESIGN v2.61 B).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PadProfileSource {
    /// The person picked it for this controller (`controllerProfiles`).
    Picked,
    /// A profile file's match rule holds for the controller; these are the
    /// rules that held.
    Matched(ProfileMatch),
    /// The built-in profile for the kind of controller the adapter saw.
    BuiltIn,
}

/// The profile a connected gamepad uses, and how its standard elements
/// reach that profile's controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadProfile {
    pub profile_id: String,
    pub source: PadProfileSource,
    /// The profile file it comes from; `None` for a built-in profile.
    pub file_name: Option<String>,
    /// Standard gamepad element → control id on `profile_id`. An element
    /// that isn't here reaches nothing.
    pub element_controls: BTreeMap<String, String>,
}

/// The element map of a built-in gamepad profile (empty for any other id).
fn built_in_elements(profile_id: &str) -> BTreeMap<String, String> {
    GAMEPAD_ELEMENTS
        .iter()
        .filter_map(|element| {
            control_for_element(profile_id, element)
                .map(|control| ((*element).to_owned(), control.to_owned()))
        })
        .collect()
}

/// The profile a connected gamepad uses (DESIGN v2.61 B). In order:
///
/// 1. `picked`, the profile the person picked for this controller, when it
///    is a built-in gamepad profile or a loaded file with element bindings;
/// 2. the best-matching loaded file ([`matching_profile`]'s rule) among
///    those with a match and at least one element binding;
/// 3. `built_in_id`, the adapter's built-in profile for the pad.
///
/// A profile turned off in Settings → Plugins (`disabled` holds its
/// plugin key) is never newly picked or matched, but the one the pad uses
/// now (`current`) keeps working until it reconnects (DESIGN v2.28 D).
pub fn pad_profile(
    built_in_id: &str,
    device: &DeviceIdentity,
    profiles: &[LoadedProfile],
    disabled: &[String],
    picked: Option<&str>,
    current: Option<&str>,
) -> PadProfile {
    let allowed =
        |id: &str| current == Some(id) || !disabled.contains(&plugin_key(PluginKind::Profile, id));
    let attachable = |loaded: &&LoadedProfile| {
        !loaded.file.element_controls.is_empty() && allowed(&loaded.file.profile.id)
    };
    if let Some(picked) = picked.filter(|id| allowed(id)) {
        if GAMEPAD_PROFILE_IDS.contains(&picked) {
            return PadProfile {
                profile_id: picked.to_owned(),
                source: PadProfileSource::Picked,
                file_name: None,
                element_controls: built_in_elements(picked),
            };
        }
        if let Some(loaded) = profiles
            .iter()
            .filter(attachable)
            .find(|loaded| loaded.file.profile.id == picked)
        {
            return PadProfile {
                profile_id: picked.to_owned(),
                source: PadProfileSource::Picked,
                file_name: Some(loaded.file_name.clone()),
                element_controls: loaded.file.element_controls.clone(),
            };
        }
    }
    if let Some(loaded) = best_match(profiles.iter().filter(attachable), device) {
        return PadProfile {
            profile_id: loaded.file.profile.id.clone(),
            source: PadProfileSource::Matched(loaded.file.match_rule.clone().unwrap_or_default()),
            file_name: Some(loaded.file_name.clone()),
            element_controls: loaded.file.element_controls.clone(),
        };
    }
    PadProfile {
        profile_id: built_in_id.to_owned(),
        source: PadProfileSource::BuiltIn,
        file_name: None,
        element_controls: built_in_elements(built_in_id),
    }
}

/// Why a gamepad uses its profile, as Settings → Buttons says it on both
/// apps: `Matched acme-pad.json by name "8BitDo*"`, `Picked by hand`,
/// `Built in for this kind of controller`.
pub fn pad_profile_reason(profile: &PadProfile) -> String {
    match &profile.source {
        PadProfileSource::Picked => String::from("Picked by hand"),
        PadProfileSource::BuiltIn => String::from("Built in for this kind of controller"),
        PadProfileSource::Matched(rule) => {
            let mut rules = Vec::new();
            if let Some(id) = rule.vendor_id {
                rules.push(format!("vendor ID {id} (0x{id:04X})"));
            }
            if let Some(id) = rule.product_id {
                rules.push(format!("product ID {id} (0x{id:04X})"));
            }
            if let Some(category) = &rule.product_category {
                rules.push(format!("category \"{category}\""));
            }
            if let Some(pattern) = &rule.name_pattern {
                rules.push(format!("name \"{pattern}\""));
            }
            let file = profile.file_name.as_deref().unwrap_or("a profile file");
            match rules.split_last() {
                None => format!("Matched {file}"),
                Some((last, [])) => format!("Matched {file} by {last}"),
                Some((last, rest)) => format!("Matched {file} by {} and {last}", rest.join(", ")),
            }
        }
    }
}

/// The published JSON schema (draft 2020-12) for format 1, built from the
/// same constants the reader checks against.
pub fn json_schema() -> Value {
    let kinds: Vec<&str> = [ControlKind::Button, ControlKind::Axis, ControlKind::Key]
        .iter()
        .map(|kind| kind.wire_name())
        .collect();
    let actions: Vec<Value> = WIRE_NAMES
        .iter()
        .map(|&name| {
            let payload = if name == "sendPrompt" {
                json!({
                    "type": "object",
                    "properties": { "_0": { "type": "string" } },
                    "required": ["_0"]
                })
            } else {
                json!({ "type": "object" })
            };
            json!({
                "type": "object",
                "properties": { name: payload },
                "required": [name]
            })
        })
        .collect();
    let device_id = json!({ "type": "integer", "minimum": 0, "maximum": 65535 });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/blob/main/docs/profile-schema.json",
        "title": "PowerUp device profile file",
        "description": "A device profile a person drops in their profiles folder (DESIGN v2.24). Keys not listed here are read past.",
        "type": "object",
        "required": ["formatVersion", "id", "displayName", "controls"],
        "properties": {
            "formatVersion": { "const": PROFILE_FORMAT_VERSION },
            "id": {
                "type": "string",
                "pattern": "^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$",
                "not": { "enum": BUILT_IN_PROFILE_IDS }
            },
            "displayName": { "type": "string" },
            "controls": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "required": ["id", "kind", "displayName", "symbolName"],
                    "properties": {
                        "id": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": MAX_ID_LENGTH,
                            "pattern": "^[^\\s/]+$"
                        },
                        "kind": { "enum": kinds },
                        "displayName": { "type": "string" },
                        "symbolName": { "type": "string" },
                        "element": {
                            "description": "The standard gamepad element this button is, so a gamepad that uses this profile reaches it (DESIGN v2.61). A name this PowerUp doesn't know is read past; each element may be named once, on a button.",
                            "enum": GAMEPAD_ELEMENTS
                        }
                    }
                }
            },
            "defaultMapping": {
                "type": "object",
                "description": "Control id to action, used while the person has stored no mapping for this profile. Every key must be one of the profile's control ids.",
                "additionalProperties": { "oneOf": actions }
            },
            "match": {
                "type": "object",
                "description": "Every rule given must hold. namePattern: * is any run of characters, ? one character, compared without case over the whole name.",
                "properties": {
                    "vendorID": device_id,
                    "productID": device_id,
                    "productCategory": { "type": "string", "minLength": 1 },
                    "namePattern": { "type": "string", "minLength": 1 }
                }
            },
            "report": {
                "description": "Reserved for a raw HID report layout; kept and ignored by this version."
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_matches("Acme*", "acme Foot Pedal"));
        assert!(glob_matches("*pedal", "Acme Foot Pedal"));
        assert!(glob_matches("a?me*", "Acme"));
        assert!(!glob_matches("Acme", "Acme Pedal"));
        assert!(glob_matches("*", ""));
        assert!(!glob_matches("?", ""));
        assert!(glob_matches("*a*b*", "xxaYYbzz"));
    }

    #[test]
    fn an_empty_match_matches_nothing() {
        let device = DeviceIdentity {
            name: "Anything".into(),
            ..DeviceIdentity::default()
        };
        assert!(!ProfileMatch::default().matches(&device));
    }

    #[test]
    fn the_schema_names_every_kind_and_action() {
        let schema = json_schema().to_string();
        for name in WIRE_NAMES {
            assert!(schema.contains(&format!("\"{name}\"")), "{name}");
        }
        assert!(schema.contains("\"axis\""));
    }
}

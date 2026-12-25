//! Device profiles (ADR 0006, DESIGN v2.7 A and D): a device described as
//! data, its identity plus its controls. String ids are the stable identity,
//! so a profile can cross the protocol, live in a bundled file and mean the
//! same thing to every OS app. Three profiles are built in: the DualSense,
//! the Xbox pad and a neutral generic gamepad (DESIGN v2.19).

use serde::de::{self, DeserializeOwned, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The built-in DualSense profile's id, under which its mapping is stored.
pub const DUALSENSE_PROFILE_ID: &str = "dualsense";

/// The DualSense controls in the Swift app's `ControllerButton.allCases`
/// order, with the display name and SF Symbol name the mapping editor shows
/// (HK-006). The ids are the keys the config stores, so they never change.
const DUALSENSE_CONTROLS: [(&str, &str, &str); 18] = [
    ("cross", "Cross (✕)", "xmark.circle"),
    ("circle", "Circle (○)", "circle.circle"),
    ("square", "Square (□)", "square.circle"),
    ("triangle", "Triangle (△)", "triangle.circle"),
    ("dpadUp", "D-Pad Up", "dpad.up.filled"),
    ("dpadDown", "D-Pad Down", "dpad.down.filled"),
    ("dpadLeft", "D-Pad Left", "dpad.left.filled"),
    ("dpadRight", "D-Pad Right", "dpad.right.filled"),
    ("l1", "L1 Bumper", "l1.button.roundedbottom.horizontal"),
    ("r1", "R1 Bumper", "r1.button.roundedbottom.horizontal"),
    ("l2", "L2 Trigger", "l2.button.roundedtop.horizontal"),
    ("r2", "R2 Trigger", "r2.button.roundedtop.horizontal"),
    ("l3", "L3 (Left Stick Click)", "l3.button.horizontal"),
    ("r3", "R3 (Right Stick Click)", "r3.button.horizontal"),
    ("create", "Create", "plus.rectangle"),
    ("options", "Options", "line.3.horizontal"),
    ("touchpad", "Touchpad", "rectangle.and.hand.point.up.left"),
    ("ps", "PS Button", "playstation.logo"),
];

/// The DualSense control ids, in profile order. A legacy button-keyed mapping
/// may use only these keys.
pub const DUALSENSE_CONTROL_IDS: [&str; 18] = control_ids(&DUALSENSE_CONTROLS);

/// The built-in Xbox profile's id (spec #106, DESIGN v2.19).
pub const XBOX_PROFILE_ID: &str = "xbox";

/// The built-in generic-gamepad profile's id: any extended gamepad that is
/// neither a DualSense nor an Xbox pad (DESIGN v2.19).
pub const GENERIC_GAMEPAD_PROFILE_ID: &str = "generic-gamepad";

/// The Xbox controls, with the display name and SF Symbol name the mapping
/// editor shows (the symbols GameController itself gives an Xbox pad's
/// buttons). The ids are the pad's own names and never a DualSense id
/// (ADR 0006), so a DualSense mapping can never leak onto an Xbox pad.
const XBOX_CONTROLS: [(&str, &str, &str); 17] = [
    ("a", "A", "a.circle"),
    ("b", "B", "b.circle"),
    ("x", "X", "x.circle"),
    ("y", "Y", "y.circle"),
    ("dpad-up", "D-Pad Up", "dpad.up.filled"),
    ("dpad-down", "D-Pad Down", "dpad.down.filled"),
    ("dpad-left", "D-Pad Left", "dpad.left.filled"),
    ("dpad-right", "D-Pad Right", "dpad.right.filled"),
    ("lb", "LB Bumper", "lb.rectangle.roundedbottom"),
    ("rb", "RB Bumper", "rb.rectangle.roundedbottom"),
    ("lt", "LT Trigger", "lt.rectangle.roundedtop"),
    ("rt", "RT Trigger", "rt.rectangle.roundedtop"),
    ("ls", "Left Stick Click", "l.joystick.press.down"),
    ("rs", "Right Stick Click", "r.joystick.press.down"),
    ("view", "View", "rectangle.fill.on.rectangle.fill.circle"),
    ("menu", "Menu", "line.3.horizontal.circle"),
    ("guide", "Xbox Button", "xbox.logo"),
];

/// The generic-gamepad controls. The names are neutral on purpose: such a pad
/// may label its buttons anything, and a wrong glyph is worse than a plain
/// one, so the face and shoulder buttons are numbered.
const GENERIC_GAMEPAD_CONTROLS: [(&str, &str, &str); 17] = [
    ("button-1", "Button 1 (bottom)", "1.circle"),
    ("button-2", "Button 2 (right)", "2.circle"),
    ("button-3", "Button 3 (left)", "3.circle"),
    ("button-4", "Button 4 (top)", "4.circle"),
    ("dpad-up", "D-Pad Up", "dpad.up.filled"),
    ("dpad-down", "D-Pad Down", "dpad.down.filled"),
    ("dpad-left", "D-Pad Left", "dpad.left.filled"),
    ("dpad-right", "D-Pad Right", "dpad.right.filled"),
    ("button-5", "Button 5 (left shoulder)", "5.circle"),
    ("button-6", "Button 6 (right shoulder)", "6.circle"),
    ("left-trigger", "Left Trigger", "l.circle"),
    ("right-trigger", "Right Trigger", "r.circle"),
    ("left-stick", "Left Stick Click", "l.joystick.press.down"),
    ("right-stick", "Right Stick Click", "r.joystick.press.down"),
    ("select", "Select", "ellipsis.circle"),
    ("start", "Start", "line.3.horizontal.circle"),
    ("home", "Home", "house.circle"),
];

/// The Xbox control ids, in profile order.
pub const XBOX_CONTROL_IDS: [&str; 17] = control_ids(&XBOX_CONTROLS);

/// The generic-gamepad control ids, in profile order.
pub const GENERIC_GAMEPAD_CONTROL_IDS: [&str; 17] = control_ids(&GENERIC_GAMEPAD_CONTROLS);

/// The built-in keyboard profile's id: F13 to F24, the keys a macropad or a
/// foot pedal sends (spec #107, DESIGN v2.21).
pub const KEYBOARD_PROFILE_ID: &str = "keyboard";

/// The built-in media-keys profile's id: play/pause, track and volume keys,
/// which a headset button sends (DESIGN v2.21).
pub const MEDIA_KEYS_PROFILE_ID: &str = "media-keys";

/// F13 to F24. Every one is a `key` control with a press and a release, so
/// any of them can hold.
const KEYBOARD_CONTROLS: [(&str, &str, &str); 12] = [
    ("f13", "F13", "keyboard"),
    ("f14", "F14", "keyboard"),
    ("f15", "F15", "keyboard"),
    ("f16", "F16", "keyboard"),
    ("f17", "F17", "keyboard"),
    ("f18", "F18", "keyboard"),
    ("f19", "F19", "keyboard"),
    ("f20", "F20", "keyboard"),
    ("f21", "F21", "keyboard"),
    ("f22", "F22", "keyboard"),
    ("f23", "F23", "keyboard"),
    ("f24", "F24", "keyboard"),
];

/// The media keys.
const MEDIA_KEYS_CONTROLS: [(&str, &str, &str); 6] = [
    ("play-pause", "Play/Pause", "playpause"),
    ("next-track", "Next Track", "forward"),
    ("previous-track", "Previous Track", "backward"),
    ("volume-up", "Volume Up", "speaker.plus"),
    ("volume-down", "Volume Down", "speaker.minus"),
    ("mute", "Mute", "speaker.slash"),
];

/// The keyboard control ids, in profile order.
pub const KEYBOARD_CONTROL_IDS: [&str; 12] = control_ids(&KEYBOARD_CONTROLS);

/// The media-keys control ids, in profile order.
pub const MEDIA_KEYS_CONTROL_IDS: [&str; 6] = control_ids(&MEDIA_KEYS_CONTROLS);

/// The built-in gamepad profiles, DualSense first: the ones a controller in
/// the Controller slot can have, and the ones [`control_for_element`] knows.
pub const GAMEPAD_PROFILE_IDS: [&str; 3] = [
    DUALSENSE_PROFILE_ID,
    XBOX_PROFILE_ID,
    GENERIC_GAMEPAD_PROFILE_ID,
];

/// The ids of every built-in profile: the gamepads, then the keyboard and the
/// media keys.
pub const BUILT_IN_PROFILE_IDS: [&str; 5] = [
    DUALSENSE_PROFILE_ID,
    XBOX_PROFILE_ID,
    GENERIC_GAMEPAD_PROFILE_ID,
    KEYBOARD_PROFILE_ID,
    MEDIA_KEYS_PROFILE_ID,
];

/// The ids no profile file and no registered device may use: the built-in
/// profiles' and the Shortcuts device's, whose controls come from config
/// (ADR 0020, DESIGN v2.74 A.6).
pub const RESERVED_PROFILE_IDS: [&str; 6] = [
    DUALSENSE_PROFILE_ID,
    XBOX_PROFILE_ID,
    GENERIC_GAMEPAD_PROFILE_ID,
    KEYBOARD_PROFILE_ID,
    MEDIA_KEYS_PROFILE_ID,
    crate::shortcuts::SHORTCUTS_PROFILE_ID,
];

const fn control_ids<const N: usize>(table: &[(&'static str, &str, &str); N]) -> [&'static str; N] {
    let mut ids = [""; N];
    let mut index = 0;
    while index < N {
        ids[index] = table[index].0;
        index += 1;
    }
    ids
}

/// The standard gamepad elements, by position, that every OS's controller
/// API reports (GameController's `buttonA` is `south`, SDL's
/// `SDL_GAMEPAD_BUTTON_SOUTH` too). An adapter names the element it saw and
/// [`control_for_element`] gives the control id of the pad's profile, so the
/// same physical button means the same control on every OS (spec #106).
pub const GAMEPAD_ELEMENTS: [&str; 18] = [
    "south",
    "east",
    "west",
    "north",
    "dpad-up",
    "dpad-down",
    "dpad-left",
    "dpad-right",
    "left-shoulder",
    "right-shoulder",
    "left-trigger",
    "right-trigger",
    "left-stick",
    "right-stick",
    "back",
    "start",
    "guide",
    "touchpad",
];

/// The control id a standard gamepad element is on the built-in profile
/// `profile_id`, or `None` when that profile has no such control (an Xbox
/// pad has no touchpad) or the profile or element is unknown.
///
/// `back` is the small button left of centre (DualSense Create, Xbox View,
/// Select), `start` the one right of centre (Options, Menu, Start) and
/// `guide` the logo button (PS, Xbox, Home).
pub fn control_for_element(profile_id: &str, element: &str) -> Option<&'static str> {
    let column = match profile_id {
        DUALSENSE_PROFILE_ID => 0,
        XBOX_PROFILE_ID => 1,
        GENERIC_GAMEPAD_PROFILE_ID => 2,
        _ => return None,
    };
    ELEMENT_CONTROLS
        .iter()
        .find(|row| row.0 == element)
        .and_then(|row| row.1[column])
}

/// The standard gamepad element a control of the built-in profile
/// `profile_id` is, the inverse of [`control_for_element`]; `None` when the
/// profile or the control is unknown. The Windows and Linux adapters report
/// built-in control ids, so a pad that uses a profile file goes through the
/// element to find its control there (DESIGN v2.61 B).
pub fn element_for_control(profile_id: &str, control: &str) -> Option<&'static str> {
    let column = match profile_id {
        DUALSENSE_PROFILE_ID => 0,
        XBOX_PROFILE_ID => 1,
        GENERIC_GAMEPAD_PROFILE_ID => 2,
        _ => return None,
    };
    ELEMENT_CONTROLS
        .iter()
        .find(|row| row.1[column] == Some(control))
        .map(|row| row.0)
}

/// Element → (DualSense, Xbox, generic-gamepad) control id.
#[allow(clippy::type_complexity)]
const ELEMENT_CONTROLS: [(&str, [Option<&str>; 3]); 18] = [
    ("south", [Some("cross"), Some("a"), Some("button-1")]),
    ("east", [Some("circle"), Some("b"), Some("button-2")]),
    ("west", [Some("square"), Some("x"), Some("button-3")]),
    ("north", [Some("triangle"), Some("y"), Some("button-4")]),
    (
        "dpad-up",
        [Some("dpadUp"), Some("dpad-up"), Some("dpad-up")],
    ),
    (
        "dpad-down",
        [Some("dpadDown"), Some("dpad-down"), Some("dpad-down")],
    ),
    (
        "dpad-left",
        [Some("dpadLeft"), Some("dpad-left"), Some("dpad-left")],
    ),
    (
        "dpad-right",
        [Some("dpadRight"), Some("dpad-right"), Some("dpad-right")],
    ),
    ("left-shoulder", [Some("l1"), Some("lb"), Some("button-5")]),
    ("right-shoulder", [Some("r1"), Some("rb"), Some("button-6")]),
    (
        "left-trigger",
        [Some("l2"), Some("lt"), Some("left-trigger")],
    ),
    (
        "right-trigger",
        [Some("r2"), Some("rt"), Some("right-trigger")],
    ),
    ("left-stick", [Some("l3"), Some("ls"), Some("left-stick")]),
    ("right-stick", [Some("r3"), Some("rs"), Some("right-stick")]),
    ("back", [Some("create"), Some("view"), Some("select")]),
    ("start", [Some("options"), Some("menu"), Some("start")]),
    ("guide", [Some("ps"), Some("guide"), Some("home")]),
    ("touchpad", [Some("touchpad"), None, None]),
];

/// What a control is physically. Whether an action holds belongs to the
/// action, never to the control (DESIGN v2.7 C), so there is no hold kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlKind {
    Button,
    Axis,
    Key,
}

impl ControlKind {
    /// The kind a profile file's string reads as. The pre-v2.7 `"hold"` reads
    /// as a button, so an older profile still loads (HK-005); anything else,
    /// a different spelling included, is not a kind.
    pub fn from_wire(name: &str) -> Option<ControlKind> {
        match name {
            "button" | "hold" => Some(ControlKind::Button),
            "axis" => Some(ControlKind::Axis),
            "key" => Some(ControlKind::Key),
            _ => None,
        }
    }

    /// The name written back, which is never `"hold"`.
    pub fn wire_name(self) -> &'static str {
        match self {
            ControlKind::Button => "button",
            ControlKind::Axis => "axis",
            ControlKind::Key => "key",
        }
    }
}

impl Serialize for ControlKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.wire_name())
    }
}

impl<'de> Deserialize<'de> for ControlKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        ControlKind::from_wire(&name)
            .ok_or_else(|| de::Error::custom(format!("unknown control kind \"{name}\"")))
    }
}

/// One control on a device. Every field is required.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlDescriptor {
    pub id: String,
    pub kind: ControlKind,
    pub display_name: String,
    pub symbol_name: String,
}

/// A device: its id, its name and its controls, in the file's order.
///
/// Keys a profile or a control does not define are read past and never
/// written. That includes `match` and `report`, which DESIGN v2.7 D reserves
/// for a later release: this build neither claims nor writes them, as the
/// Swift app does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    pub id: String,
    pub display_name: String,
    pub controls: Vec<ControlDescriptor>,
}

// Hand-written so a profile and a control read only from a JSON object, as
// Swift's synthesized Decodable does. serde's derive would also accept the
// fields as a list, which would load a file the Swift app rejects.
impl<'de> Deserialize<'de> for ControlDescriptor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields {
            id: String,
            kind: ControlKind,
            display_name: String,
            symbol_name: String,
        }
        let Fields {
            id,
            kind,
            display_name,
            symbol_name,
        } = from_object(deserializer)?;
        Ok(ControlDescriptor {
            id,
            kind,
            display_name,
            symbol_name,
        })
    }
}

impl<'de> Deserialize<'de> for DeviceProfile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields {
            id: String,
            display_name: String,
            controls: Vec<ControlDescriptor>,
        }
        let Fields {
            id,
            display_name,
            controls,
        } = from_object(deserializer)?;
        Ok(DeviceProfile {
            id,
            display_name,
            controls,
        })
    }
}

/// Reads `T` from a JSON object and nothing else.
fn from_object<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<T, D::Error> {
    let object = Map::<String, Value>::deserialize(deserializer)?;
    T::deserialize(Value::Object(object)).map_err(de::Error::custom)
}

/// The built-in DualSense profile: one button per DualSense button, in
/// [`DUALSENSE_CONTROL_IDS`] order.
pub fn dualsense_profile() -> DeviceProfile {
    built_from(DUALSENSE_PROFILE_ID, "DualSense", &DUALSENSE_CONTROLS)
}

/// The built-in Xbox profile: one button per Xbox pad button, in
/// [`XBOX_CONTROL_IDS`] order. The triggers are buttons, as the DualSense's
/// are: an action fires past the press threshold, never on the analog value.
pub fn xbox_profile() -> DeviceProfile {
    built_from(XBOX_PROFILE_ID, "Xbox Controller", &XBOX_CONTROLS)
}

/// The built-in generic-gamepad profile, in [`GENERIC_GAMEPAD_CONTROL_IDS`]
/// order.
pub fn generic_gamepad_profile() -> DeviceProfile {
    built_from(
        GENERIC_GAMEPAD_PROFILE_ID,
        "Gamepad",
        &GENERIC_GAMEPAD_CONTROLS,
    )
}

/// The built-in profile with this id, or `None` for any other id (a
/// community profile, a typo). Ids are compared exactly.
pub fn built_in_profile(profile_id: &str) -> Option<DeviceProfile> {
    match profile_id {
        DUALSENSE_PROFILE_ID => Some(dualsense_profile()),
        XBOX_PROFILE_ID => Some(xbox_profile()),
        GENERIC_GAMEPAD_PROFILE_ID => Some(generic_gamepad_profile()),
        KEYBOARD_PROFILE_ID => Some(keyboard_profile()),
        MEDIA_KEYS_PROFILE_ID => Some(media_keys_profile()),
        _ => None,
    }
}

/// The built-in keyboard profile: F13 to F24 as `key` controls.
pub fn keyboard_profile() -> DeviceProfile {
    built_with_kind(
        KEYBOARD_PROFILE_ID,
        "Keyboard (F13–F24)",
        &KEYBOARD_CONTROLS,
        ControlKind::Key,
    )
}

/// The built-in media-keys profile, every control a `key`.
pub fn media_keys_profile() -> DeviceProfile {
    built_with_kind(
        MEDIA_KEYS_PROFILE_ID,
        "Media Keys",
        &MEDIA_KEYS_CONTROLS,
        ControlKind::Key,
    )
}

fn built_from(id: &str, display_name: &str, table: &[(&str, &str, &str)]) -> DeviceProfile {
    built_with_kind(id, display_name, table, ControlKind::Button)
}

fn built_with_kind(
    id: &str,
    display_name: &str,
    table: &[(&str, &str, &str)],
    kind: ControlKind,
) -> DeviceProfile {
    DeviceProfile {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
        controls: table
            .iter()
            .map(|(id, display_name, symbol_name)| ControlDescriptor {
                id: (*id).to_owned(),
                kind,
                display_name: (*display_name).to_owned(),
                symbol_name: (*symbol_name).to_owned(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reserved_profile_objects_are_read_past_and_never_written() {
        let file = json!({
            "id": "pad", "displayName": "Pad", "controls": [],
            "match": {"vendorID": 1356}, "report": {"layout": "usb"}
        });
        let profile: DeviceProfile = serde_json::from_value(file).unwrap();
        let written = serde_json::to_value(&profile).unwrap();
        assert_eq!(
            written,
            json!({"id": "pad", "displayName": "Pad", "controls": []})
        );
    }

    #[test]
    fn hold_reads_as_button_and_is_never_written() {
        assert_eq!(ControlKind::from_wire("hold"), Some(ControlKind::Button));
        let control: ControlDescriptor = serde_json::from_value(json!({
            "id": "p", "kind": "hold", "displayName": "P", "symbolName": "s"
        }))
        .unwrap();
        assert_eq!(serde_json::to_value(&control).unwrap()["kind"], "button");
    }

    #[test]
    fn a_profile_reads_only_from_an_object() {
        let list = json!(["pad", "Pad", []]);
        assert!(serde_json::from_value::<DeviceProfile>(list).is_err());
        let control = json!(["a", "button", "A", "s"]);
        assert!(serde_json::from_value::<ControlDescriptor>(control).is_err());
    }

    #[test]
    fn every_built_in_control_is_reached_by_exactly_one_element() {
        for id in GAMEPAD_PROFILE_IDS {
            let profile = built_in_profile(id).unwrap();
            let mut reached: Vec<&str> = GAMEPAD_ELEMENTS
                .iter()
                .filter_map(|element| control_for_element(id, element))
                .collect();
            reached.sort_unstable();
            let mut controls: Vec<&str> = profile.controls.iter().map(|c| c.id.as_str()).collect();
            controls.sort_unstable();
            assert_eq!(reached, controls, "{id}");
        }
        assert_eq!(control_for_element("pedal", "south"), None);
        assert_eq!(control_for_element(XBOX_PROFILE_ID, "paddle-1"), None);
    }

    #[test]
    fn element_for_control_inverts_control_for_element() {
        for id in GAMEPAD_PROFILE_IDS {
            for element in GAMEPAD_ELEMENTS {
                if let Some(control) = control_for_element(id, element) {
                    assert_eq!(element_for_control(id, control), Some(element), "{id}");
                }
            }
        }
        assert_eq!(element_for_control(XBOX_PROFILE_ID, "cross"), None);
        assert_eq!(element_for_control("pedal", "a"), None);
    }

    #[test]
    fn no_xbox_control_id_is_a_dualsense_id() {
        for id in XBOX_CONTROL_IDS {
            assert!(!DUALSENSE_CONTROL_IDS.contains(&id), "{id}");
        }
    }

    #[test]
    fn built_in_profiles_are_found_by_id_only() {
        for id in BUILT_IN_PROFILE_IDS {
            assert_eq!(built_in_profile(id).map(|p| p.id), Some(id.to_owned()));
        }
        assert_eq!(built_in_profile("Xbox"), None);
        assert_eq!(built_in_profile("pedal"), None);
    }

    #[test]
    fn each_built_in_profile_lists_a_control_once() {
        for id in BUILT_IN_PROFILE_IDS {
            let profile = built_in_profile(id).unwrap();
            let mut ids: Vec<&str> = profile.controls.iter().map(|c| c.id.as_str()).collect();
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count, "{id}");
        }
    }

    #[test]
    fn dualsense_ids_follow_the_control_table() {
        let profile = dualsense_profile();
        let ids: Vec<&str> = profile.controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, DUALSENSE_CONTROL_IDS);
        assert_eq!(DUALSENSE_CONTROL_IDS.first(), Some(&"cross"));
        assert_eq!(DUALSENSE_CONTROL_IDS.last(), Some(&"ps"));
    }
}

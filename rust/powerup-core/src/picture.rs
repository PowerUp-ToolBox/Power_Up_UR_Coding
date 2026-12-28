//! Pictures (DESIGN v2.54, #254): each built-in profile drawn as plain
//! shapes, so the Buttons editor can show the device and let a person pick a
//! control on it. A picture is data about how a profile looks: one shape per
//! control, with a short label, and the body's outline. It is not a mapping
//! and the config never stores it.
//!
//! Units are abstract integers on a `width` × `height` canvas; each UI scales
//! them with aspect fit. Integers keep the tables exact on every OS and keep
//! the types `Eq`. Only the built-in profiles have a picture: a registered
//! device or a profile file has none, so its editor is the list.

use serde::Serialize;

use crate::profile::{
    DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, KEYBOARD_PROFILE_ID, MEDIA_KEYS_PROFILE_ID,
    XBOX_PROFILE_ID,
};

/// The shape a part or a control is drawn as. A rounded rect's corner radius
/// is the UI's choice; a capsule's ends are half its short side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureShape {
    Circle,
    RoundedRect,
    Capsule,
}

/// One piece of the body's outline. It is drawn, never picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PicturePart {
    pub shape: PictureShape,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// One control's shape, picked to edit that control's action.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureControl {
    pub control_id: String,
    pub shape: PictureShape,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    /// A short label drawn on the shape ("L2", "✕", "F13"); the editor names
    /// the control by its profile display name everywhere else.
    pub label: String,
}

/// A built-in profile's picture: the canvas, the body's outline and one
/// shape per control, in the profile's control order.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePicture {
    pub profile_id: String,
    pub width: u16,
    pub height: u16,
    pub body: Vec<PicturePart>,
    pub controls: Vec<PictureControl>,
}

use PictureShape::{Capsule, Circle, RoundedRect};

type Part = (PictureShape, u16, u16, u16, u16);
type Control = (&'static str, PictureShape, u16, u16, u16, u16, &'static str);

/// The gamepads' canvas.
const PAD_WIDTH: u16 = 400;
const PAD_HEIGHT: u16 = 240;

/// A gamepad's body: the shell and two grips.
const PAD_BODY: [Part; 3] = [
    (Capsule, 30, 100, 90, 130),
    (Capsule, 280, 100, 90, 130),
    (RoundedRect, 40, 40, 320, 150),
];

/// The DualSense, in profile order: triggers and bumpers on top, the d-pad
/// left, the face buttons right, the sticks low and inward, Create and
/// Options either side of the touchpad and the PS button between the sticks.
const DUALSENSE: [Control; 18] = [
    ("cross", Circle, 295, 108, 22, 22, "✕"),
    ("circle", Circle, 318, 86, 22, 22, "○"),
    ("square", Circle, 272, 86, 22, 22, "□"),
    ("triangle", Circle, 295, 64, 22, 22, "△"),
    ("dpadUp", RoundedRect, 85, 66, 20, 22, "↑"),
    ("dpadDown", RoundedRect, 85, 102, 20, 22, "↓"),
    ("dpadLeft", RoundedRect, 61, 85, 22, 20, "←"),
    ("dpadRight", RoundedRect, 107, 85, 22, 20, "→"),
    ("l1", RoundedRect, 60, 26, 70, 14, "L1"),
    ("r1", RoundedRect, 270, 26, 70, 14, "R1"),
    ("l2", RoundedRect, 60, 4, 70, 18, "L2"),
    ("r2", RoundedRect, 270, 4, 70, 18, "R2"),
    ("l3", Circle, 135, 120, 40, 40, "L3"),
    ("r3", Circle, 225, 120, 40, 40, "R3"),
    ("create", Capsule, 108, 50, 38, 14, "Create"),
    ("options", Capsule, 254, 50, 38, 14, "Options"),
    ("touchpad", RoundedRect, 150, 48, 100, 56, "Touchpad"),
    ("ps", Circle, 189, 128, 22, 22, "PS"),
];

/// The Xbox pad, in profile order: the left stick high and the d-pad low on
/// the left, the right stick low on the right, View and Menu under the Xbox
/// button.
const XBOX: [Control; 17] = [
    ("a", Circle, 295, 108, 22, 22, "A"),
    ("b", Circle, 318, 86, 22, 22, "B"),
    ("x", Circle, 272, 86, 22, 22, "X"),
    ("y", Circle, 295, 64, 22, 22, "Y"),
    ("dpad-up", RoundedRect, 140, 112, 20, 22, "↑"),
    ("dpad-down", RoundedRect, 140, 148, 20, 22, "↓"),
    ("dpad-left", RoundedRect, 116, 131, 22, 20, "←"),
    ("dpad-right", RoundedRect, 162, 131, 22, 20, "→"),
    ("lb", RoundedRect, 60, 26, 70, 14, "LB"),
    ("rb", RoundedRect, 270, 26, 70, 14, "RB"),
    ("lt", RoundedRect, 60, 4, 70, 18, "LT"),
    ("rt", RoundedRect, 270, 4, 70, 18, "RT"),
    ("ls", Circle, 72, 72, 40, 40, "LS"),
    ("rs", Circle, 228, 128, 40, 40, "RS"),
    ("view", Capsule, 156, 74, 34, 14, "View"),
    ("menu", Capsule, 210, 74, 34, 14, "Menu"),
    ("guide", Circle, 187, 42, 26, 26, "Xbox"),
];

/// A generic gamepad: the DualSense's places without the touchpad, the
/// buttons numbered as the profile names them.
const GENERIC_GAMEPAD: [Control; 17] = [
    ("button-1", Circle, 295, 108, 22, 22, "1"),
    ("button-2", Circle, 318, 86, 22, 22, "2"),
    ("button-3", Circle, 272, 86, 22, 22, "3"),
    ("button-4", Circle, 295, 64, 22, 22, "4"),
    ("dpad-up", RoundedRect, 85, 66, 20, 22, "↑"),
    ("dpad-down", RoundedRect, 85, 102, 20, 22, "↓"),
    ("dpad-left", RoundedRect, 61, 85, 22, 20, "←"),
    ("dpad-right", RoundedRect, 107, 85, 22, 20, "→"),
    ("button-5", RoundedRect, 60, 26, 70, 14, "5"),
    ("button-6", RoundedRect, 270, 26, 70, 14, "6"),
    ("left-trigger", RoundedRect, 60, 4, 70, 18, "LT"),
    ("right-trigger", RoundedRect, 270, 4, 70, 18, "RT"),
    ("left-stick", Circle, 135, 120, 40, 40, "LS"),
    ("right-stick", Circle, 225, 120, 40, 40, "RS"),
    ("select", Capsule, 156, 62, 38, 14, "Select"),
    ("start", Capsule, 206, 62, 38, 14, "Start"),
    ("home", Circle, 186, 125, 28, 28, "Home"),
];

/// F13 to F24 as three rows of four keys. macOS draws only the first two
/// rows (it has no key codes for F21–F24, DESIGN v2.22) and crops the rest.
const KEYBOARD_WIDTH: u16 = 290;
const KEYBOARD_HEIGHT: u16 = 160;
const KEYBOARD: [Control; 12] = [
    ("f13", RoundedRect, 10, 10, 60, 40, "F13"),
    ("f14", RoundedRect, 80, 10, 60, 40, "F14"),
    ("f15", RoundedRect, 150, 10, 60, 40, "F15"),
    ("f16", RoundedRect, 220, 10, 60, 40, "F16"),
    ("f17", RoundedRect, 10, 60, 60, 40, "F17"),
    ("f18", RoundedRect, 80, 60, 60, 40, "F18"),
    ("f19", RoundedRect, 150, 60, 60, 40, "F19"),
    ("f20", RoundedRect, 220, 60, 60, 40, "F20"),
    ("f21", RoundedRect, 10, 110, 60, 40, "F21"),
    ("f22", RoundedRect, 80, 110, 60, 40, "F22"),
    ("f23", RoundedRect, 150, 110, 60, 40, "F23"),
    ("f24", RoundedRect, 220, 110, 60, 40, "F24"),
];

/// The media keys as one row.
const MEDIA_KEYS_WIDTH: u16 = 430;
const MEDIA_KEYS_HEIGHT: u16 = 60;
const MEDIA_KEYS: [Control; 6] = [
    ("play-pause", RoundedRect, 10, 10, 60, 40, "Play"),
    ("next-track", RoundedRect, 80, 10, 60, 40, "Next"),
    ("previous-track", RoundedRect, 150, 10, 60, 40, "Prev"),
    ("volume-up", RoundedRect, 220, 10, 60, 40, "Vol+"),
    ("volume-down", RoundedRect, 290, 10, 60, 40, "Vol−"),
    ("mute", RoundedRect, 360, 10, 60, 40, "Mute"),
];

/// The picture of the built-in profile `profile_id`, or `None` for any other
/// id (a registered device, a profile file, an unknown id). Ids are compared
/// exactly, as `profile::built_in_profile` compares them.
pub fn built_in_picture(profile_id: &str) -> Option<ProfilePicture> {
    let (width, height, body, controls): (u16, u16, &[Part], &[Control]) = match profile_id {
        DUALSENSE_PROFILE_ID => (PAD_WIDTH, PAD_HEIGHT, &PAD_BODY, &DUALSENSE),
        XBOX_PROFILE_ID => (PAD_WIDTH, PAD_HEIGHT, &PAD_BODY, &XBOX),
        GENERIC_GAMEPAD_PROFILE_ID => (PAD_WIDTH, PAD_HEIGHT, &PAD_BODY, &GENERIC_GAMEPAD),
        KEYBOARD_PROFILE_ID => (KEYBOARD_WIDTH, KEYBOARD_HEIGHT, &[], &KEYBOARD),
        MEDIA_KEYS_PROFILE_ID => (MEDIA_KEYS_WIDTH, MEDIA_KEYS_HEIGHT, &[], &MEDIA_KEYS),
        _ => return None,
    };
    Some(ProfilePicture {
        profile_id: profile_id.to_owned(),
        width,
        height,
        body: body
            .iter()
            .map(|&(shape, x, y, width, height)| PicturePart {
                shape,
                x,
                y,
                width,
                height,
            })
            .collect(),
        controls: controls
            .iter()
            .map(|&(id, shape, x, y, width, height, label)| PictureControl {
                control_id: id.to_owned(),
                shape,
                x,
                y,
                width,
                height,
                label: label.to_owned(),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{built_in_profile, BUILT_IN_PROFILE_IDS};

    fn pictures() -> Vec<ProfilePicture> {
        BUILT_IN_PROFILE_IDS
            .iter()
            .filter_map(|id| built_in_picture(id))
            .collect()
    }

    fn inside(picture: &ProfilePicture, x: u16, y: u16, width: u16, height: u16) -> bool {
        width > 0
            && height > 0
            && u32::from(x) + u32::from(width) <= u32::from(picture.width)
            && u32::from(y) + u32::from(height) <= u32::from(picture.height)
    }

    #[test]
    fn every_built_in_profile_has_a_picture() {
        assert_eq!(pictures().len(), BUILT_IN_PROFILE_IDS.len());
    }

    #[test]
    fn each_picture_draws_its_profiles_controls_once_in_order() {
        for picture in pictures() {
            let Some(profile) = built_in_profile(&picture.profile_id) else {
                panic!("{}: no such profile", picture.profile_id);
            };
            let drawn: Vec<&str> = picture
                .controls
                .iter()
                .map(|c| c.control_id.as_str())
                .collect();
            let controls: Vec<&str> = profile.controls.iter().map(|c| c.id.as_str()).collect();
            assert_eq!(drawn, controls, "{}", picture.profile_id);
        }
    }

    #[test]
    fn every_shape_lies_inside_the_canvas() {
        for picture in pictures() {
            for part in &picture.body {
                assert!(
                    inside(&picture, part.x, part.y, part.width, part.height),
                    "{}: a body part {part:?} leaves the canvas",
                    picture.profile_id
                );
            }
            for control in &picture.controls {
                assert!(
                    inside(
                        &picture,
                        control.x,
                        control.y,
                        control.width,
                        control.height
                    ),
                    "{}: {} leaves the canvas",
                    picture.profile_id,
                    control.control_id
                );
            }
        }
    }

    #[test]
    fn no_two_controls_overlap() {
        for picture in pictures() {
            for (index, a) in picture.controls.iter().enumerate() {
                for b in &picture.controls[index + 1..] {
                    let apart = a.x + a.width <= b.x
                        || b.x + b.width <= a.x
                        || a.y + a.height <= b.y
                        || b.y + b.height <= a.y;
                    assert!(
                        apart,
                        "{}: {} overlaps {}",
                        picture.profile_id, a.control_id, b.control_id
                    );
                }
            }
        }
    }

    #[test]
    fn every_control_has_a_label() {
        for picture in pictures() {
            for control in &picture.controls {
                assert!(
                    !control.label.trim().is_empty(),
                    "{}: {} has no label",
                    picture.profile_id,
                    control.control_id
                );
            }
        }
    }

    #[test]
    fn only_built_in_ids_have_a_picture() {
        assert_eq!(built_in_picture("nope"), None);
        assert_eq!(built_in_picture("Dualsense"), None);
        assert_eq!(built_in_picture(""), None);
    }

    #[test]
    fn a_picture_serializes_in_camel_case() {
        let Some(picture) = built_in_picture(DUALSENSE_PROFILE_ID) else {
            panic!("no DualSense picture");
        };
        let value = serde_json::to_value(&picture).unwrap();
        assert_eq!(value["profileId"], "dualsense");
        assert_eq!(value["controls"][0]["controlId"], "cross");
        assert_eq!(value["controls"][0]["shape"], "circle");
        assert_eq!(value["body"][2]["shape"], "roundedRect");
        assert_eq!(value["body"][0]["shape"], "capsule");
    }
}

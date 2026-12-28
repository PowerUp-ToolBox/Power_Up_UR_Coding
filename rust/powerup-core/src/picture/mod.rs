//! Device pictures (DESIGN v2.73, #299; first v2.54, #254): each built-in
//! profile drawn as an original illustration, so the button editor can
//! show the device and let a person pick a control on it. A picture is
//! data about how a profile looks: the body's art, and per control one hit
//! shape (what a click picks), its details and a short label. It is not a
//! mapping and the config never stores it.
//!
//! The art is kept as SVG in `assets/pictures/` and written into `art.rs`
//! by `scripts/gen-pictures.py`; the apps draw this module's data, never
//! the SVGs. Every colour is a [`PictureRole`], so each UI picks the real
//! colour (and a contrast theme can replace it). Units are canvas units on
//! a `width` × `height` canvas; each UI scales them with aspect fit. Only
//! the built-in profiles have a picture: a registered device or a profile
//! file has none, so its editor is the list.

pub mod path;
mod table;

#[rustfmt::skip]
#[allow(clippy::approx_constant, clippy::excessive_precision, clippy::unreadable_literal)]
mod art;

use serde::Serialize;

pub use path::{parse_path, PathError, PathSegment};

use crate::profile::{
    DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, KEYBOARD_PROFILE_ID, MEDIA_KEYS_PROFILE_ID,
    XBOX_PROFILE_ID,
};

/// The colour a piece of art is drawn in, by what it is; each UI maps a
/// role to its own colour (the art was drawn in the colours in brackets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureRole {
    /// The body (`#23272E`).
    Shell,
    /// The body's lit side, the grips (`#2B3038`).
    ShellLight,
    /// The body's shaded side and inner rings (`#1A1D22`).
    ShellDark,
    /// The recess a control sits in (`#15171B`).
    Well,
    /// Seams and fine lines (`#4A505A`).
    Line,
    /// A control's face (`#2E333B`).
    KeyFill,
    /// A control's border (`#6B717A`).
    KeyStroke,
    /// A label, and a glyph drawn as a detail (`#E6E8EB`).
    Label,
    /// The light bar as drawn (`#2F6FEB`); the apps recolour light-bar art.
    Accent,
}

/// What a UI does with a piece of body art beyond drawing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureTag {
    /// A strip of the DualSense light bar: drawn in the light bar's colour
    /// while the pad shows one, else in the line colour (v2.72 C.2).
    Lightbar,
    /// A rect plate under keys: when the macOS keyboard crops undrawn rows,
    /// its height shrinks by what is cropped.
    Deck,
}

/// A shape, in canvas units.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PictureGeometry {
    /// Absolute M/L/C/Q/Z path data, one space between each command and
    /// number ([`PictureGeometry::segments`] reads it).
    Path {
        d: String,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
    },
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
    },
    /// A rect with round corners of radius `rx` (0 for square ones).
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: f32,
    },
}

impl PictureGeometry {
    /// A path's segments (empty for any other shape, and for data that
    /// doesn't read, which the tests rule out for every built-in picture).
    pub fn segments(&self) -> Vec<PathSegment> {
        match self {
            PictureGeometry::Path { d } => parse_path(d).unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

/// The smallest rect holding a shape (its stroke not counted).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// One shape and how it is painted. A missing fill or stroke is not
/// painted; opacities are 0–1 and multiply, as SVG's do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureArt {
    pub geometry: PictureGeometry,
    pub fill: Option<PictureRole>,
    pub stroke: Option<PictureRole>,
    /// The stroke's width in canvas units (0 with no stroke).
    pub stroke_width: f32,
    pub opacity: f32,
    pub fill_opacity: f32,
    pub stroke_opacity: f32,
    /// The stroke's dash pattern, empty for a solid stroke.
    pub dash: Vec<f32>,
    pub round_caps: bool,
    pub round_joins: bool,
    pub tag: Option<PictureTag>,
    /// Body art drawn only when this control is (a key's keycap).
    pub control_id: Option<String>,
    pub bounds: PictureBounds,
}

/// One control: the hit shape a click picks (filled in `KeyFill`, stroked
/// in `KeyStroke`, which the key states replace), the details drawn over
/// it and a short label centred on (`label_x`, `label_y`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureControl {
    pub control_id: String,
    pub hit: PictureArt,
    pub details: Vec<PictureArt>,
    /// A short label ("L2", "✕", "F13"); the editor names the control by
    /// its profile display name everywhere else.
    pub label: String,
    pub label_x: f32,
    pub label_y: f32,
    /// The label's font size in canvas units (semibold).
    pub label_size: f32,
    pub label_opacity: f32,
    /// The hit shape's bounds.
    pub bounds: PictureBounds,
}

/// A built-in profile's picture: the canvas, the body art (drawn first, in
/// order) and one control per profile control, in the profile's order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePicture {
    pub profile_id: String,
    pub width: f32,
    pub height: f32,
    pub body: Vec<PictureArt>,
    pub controls: Vec<PictureControl>,
}

/// The picture of the built-in profile `profile_id`, or `None` for any other
/// id (a registered device, a profile file, an unknown id). Ids are compared
/// exactly, as `profile::built_in_profile` compares them.
pub fn built_in_picture(profile_id: &str) -> Option<ProfilePicture> {
    let table = match profile_id {
        DUALSENSE_PROFILE_ID => &art::DUALSENSE,
        XBOX_PROFILE_ID => &art::XBOX,
        GENERIC_GAMEPAD_PROFILE_ID => &art::GENERIC_GAMEPAD,
        KEYBOARD_PROFILE_ID => &art::KEYBOARD,
        MEDIA_KEYS_PROFILE_ID => &art::MEDIA_KEYS,
        _ => return None,
    };
    Some(table.picture(profile_id))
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

    fn every_art(picture: &ProfilePicture) -> Vec<&PictureArt> {
        let mut all: Vec<&PictureArt> = picture.body.iter().collect();
        for control in &picture.controls {
            all.push(&control.hit);
            all.extend(control.details.iter());
        }
        all
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sha256(text: &str) -> String {
        hex(&crate::sha256::digest(text.replace('\r', "").as_bytes()))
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
            for art in &picture.body {
                if let Some(owner) = &art.control_id {
                    assert!(
                        controls.contains(&owner.as_str()),
                        "{}: body art for {owner}, not a control",
                        picture.profile_id
                    );
                }
            }
        }
    }

    #[test]
    fn every_path_reads_and_every_shape_has_area() {
        for picture in pictures() {
            for art in every_art(&picture) {
                if let PictureGeometry::Path { d } = &art.geometry {
                    assert!(
                        parse_path(d).is_ok(),
                        "{}: {d:?} doesn't read",
                        picture.profile_id
                    );
                }
                assert!(
                    art.bounds.width > 0.0 || art.bounds.height > 0.0,
                    "{}: a shape with no extent",
                    picture.profile_id
                );
            }
        }
    }

    #[test]
    fn every_hit_shape_lies_inside_the_canvas() {
        for picture in pictures() {
            assert!(picture.width > 0.0 && picture.height > 0.0);
            for control in &picture.controls {
                let b = control.bounds;
                assert!(
                    b.width > 0.0
                        && b.height > 0.0
                        && b.x >= 0.0
                        && b.y >= 0.0
                        && b.x + b.width <= picture.width
                        && b.y + b.height <= picture.height,
                    "{}: {} leaves the canvas ({b:?})",
                    picture.profile_id,
                    control.control_id
                );
                assert_eq!(control.bounds, control.hit.bounds);
            }
        }
    }

    #[test]
    fn no_two_hit_areas_overlap() {
        // The hit shapes' bounds may overlap (a d-pad arm's corner and its
        // neighbour's, a slanted bumper over a trigger); their areas never
        // do, so a click picks one control.
        for picture in pictures() {
            let outlines: Vec<_> = picture
                .controls
                .iter()
                .map(|c| table::outline(&c.hit.geometry))
                .collect();
            for (i, a) in outlines.iter().enumerate() {
                for (j, b) in outlines.iter().enumerate().skip(i + 1) {
                    assert!(
                        !path::overlaps(a, b),
                        "{}: {} overlaps {}",
                        picture.profile_id,
                        picture.controls[i].control_id,
                        picture.controls[j].control_id
                    );
                }
            }
        }
    }

    #[test]
    fn every_control_has_a_label_and_a_keyed_hit_shape() {
        for picture in pictures() {
            for control in &picture.controls {
                assert!(
                    !control.label.trim().is_empty() && control.label_size > 0.0,
                    "{}: {} has no label",
                    picture.profile_id,
                    control.control_id
                );
                assert_eq!(control.hit.fill, Some(PictureRole::KeyFill));
                assert_eq!(control.hit.stroke, Some(PictureRole::KeyStroke));
                assert_eq!(control.hit.tag, None);
                for detail in &control.details {
                    assert_eq!(detail.tag, None);
                    assert_eq!(detail.control_id, None);
                }
            }
        }
    }

    #[test]
    fn only_the_dualsense_has_a_light_bar_and_only_the_keyboard_a_deck() {
        for picture in pictures() {
            let count = |tag| picture.body.iter().filter(|a| a.tag == Some(tag)).count();
            let light = if picture.profile_id == DUALSENSE_PROFILE_ID {
                2
            } else {
                0
            };
            assert_eq!(count(PictureTag::Lightbar), light, "{}", picture.profile_id);
            let decks = if picture.profile_id == KEYBOARD_PROFILE_ID {
                5
            } else {
                0
            };
            assert_eq!(count(PictureTag::Deck), decks, "{}", picture.profile_id);
            for art in &picture.body {
                if art.tag == Some(PictureTag::Deck) {
                    assert!(matches!(art.geometry, PictureGeometry::Rect { .. }));
                }
            }
        }
    }

    #[test]
    fn the_keyboard_tags_each_keycap_with_its_key() {
        let Some(keyboard) = built_in_picture(KEYBOARD_PROFILE_ID) else {
            panic!("no keyboard picture");
        };
        for control in &keyboard.controls {
            let caps = keyboard
                .body
                .iter()
                .filter(|a| a.control_id.as_deref() == Some(control.control_id.as_str()))
                .count();
            assert_eq!(caps, 5, "{}", control.control_id);
        }
    }

    #[test]
    fn opacities_are_fractions_and_strokes_have_width() {
        for picture in pictures() {
            for art in every_art(&picture) {
                for value in [art.opacity, art.fill_opacity, art.stroke_opacity] {
                    assert!((0.0..=1.0).contains(&value), "{}", picture.profile_id);
                }
                assert_eq!(art.stroke.is_some(), art.stroke_width > 0.0);
                assert!(art.fill.is_some() || art.stroke.is_some());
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
        assert_eq!(value["width"], 520.0);
        let cross = &value["controls"][0];
        assert_eq!(cross["controlId"], "cross");
        assert_eq!(cross["label"], "✕");
        assert_eq!(cross["hit"]["geometry"]["kind"], "circle");
        assert_eq!(cross["hit"]["fill"], "keyFill");
        assert_eq!(cross["hit"]["stroke"], "keyStroke");
        assert!(cross["labelX"].is_number() && cross["labelSize"].is_number());
        assert!(cross["bounds"]["width"].is_number());
        assert_eq!(value["body"][0]["geometry"]["kind"], "path");
        assert!(value["body"][0]["geometry"]["d"]
            .as_str()
            .is_some_and(|d| d.starts_with("M ")));
        assert_eq!(value["body"][0]["fill"], "well");
        assert!(value["body"][0]["stroke"].is_null());
        let light = value["body"]
            .as_array()
            .and_then(|body| body.iter().find(|art| art["tag"] == "lightbar"));
        assert!(light.is_some_and(|art| art["fill"] == "accent"));
        let Some(keyboard) = built_in_picture(KEYBOARD_PROFILE_ID) else {
            panic!("no keyboard picture");
        };
        let value = serde_json::to_value(&keyboard).unwrap();
        assert_eq!(value["body"][0]["geometry"]["kind"], "rect");
        assert_eq!(value["body"][0]["tag"], "deck");
        assert_eq!(value["body"][5]["controlId"], "f13");
        assert_eq!(
            serde_json::to_value(PictureRole::ShellLight).unwrap(),
            "shellLight"
        );
    }

    #[test]
    fn the_art_is_generated_from_the_svgs() {
        // art.rs records the SHA-256 of each SVG and of the generator, and
        // of itself; a source changed without rerunning
        // `python3 scripts/gen-pictures.py`, or a hand edit, fails here.
        let sources = [
            (
                "dualsense.svg",
                include_str!("../../../../assets/pictures/dualsense.svg"),
            ),
            (
                "xbox.svg",
                include_str!("../../../../assets/pictures/xbox.svg"),
            ),
            (
                "generic-gamepad.svg",
                include_str!("../../../../assets/pictures/generic-gamepad.svg"),
            ),
            (
                "keyboard.svg",
                include_str!("../../../../assets/pictures/keyboard.svg"),
            ),
            (
                "media-keys.svg",
                include_str!("../../../../assets/pictures/media-keys.svg"),
            ),
            (
                "gen-pictures.py",
                include_str!("../../../../scripts/gen-pictures.py"),
            ),
        ];
        assert_eq!(sources.len(), art::SOURCE_SHA256.len());
        for ((name, text), (recorded_name, recorded)) in sources.iter().zip(art::SOURCE_SHA256) {
            assert_eq!(*name, recorded_name);
            assert_eq!(
                sha256(text),
                recorded,
                "{name} changed since art.rs was written: run python3 scripts/gen-pictures.py"
            );
        }
        let own: String = include_str!("art.rs")
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("pub(super) const GENERATED_SHA256: &str = "))
            .collect();
        assert_eq!(
            sha256(&own),
            art::GENERATED_SHA256,
            "art.rs was edited by hand: run python3 scripts/gen-pictures.py"
        );
    }
}

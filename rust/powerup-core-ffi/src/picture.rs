//! The device pictures (DESIGN v2.73, first v2.54): each built-in profile
//! drawn as an original illustration. The types are the uniffi faces of
//! `powerup_core::picture`'s, with a `Core` prefix (DESIGN v2.11 B); a
//! path comes as its parsed segments, so Swift builds a `Path` from them
//! and never reads path data itself.

use powerup_core::picture::{
    self, PathSegment, PictureArt, PictureBounds, PictureControl, PictureGeometry, PictureRole,
    PictureTag, ProfilePicture,
};

use crate::{contain, CoreBridgeError};

/// The colour a piece of art is drawn in, by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CorePictureRole {
    Shell,
    ShellLight,
    ShellDark,
    Well,
    Line,
    KeyFill,
    KeyStroke,
    Label,
    Accent,
}

/// What a UI does with a piece of body art beyond drawing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CorePictureTag {
    Lightbar,
    Deck,
}

/// One piece of a path, in canvas units.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum CorePathSegment {
    Move {
        x: f32,
        y: f32,
    },
    Line {
        x: f32,
        y: f32,
    },
    Quad {
        x1: f32,
        y1: f32,
        x: f32,
        y: f32,
    },
    Cubic {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x: f32,
        y: f32,
    },
    Close,
}

/// A shape: a path as its segments, a circle, an ellipse or a rect with
/// round corners.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum CorePictureGeometry {
    Path {
        segments: Vec<CorePathSegment>,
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
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: f32,
    },
}

/// The smallest rect holding a shape.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct CorePictureBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// One shape and how it is painted.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CorePictureArt {
    pub geometry: CorePictureGeometry,
    pub fill: Option<CorePictureRole>,
    pub stroke: Option<CorePictureRole>,
    pub stroke_width: f32,
    pub opacity: f32,
    pub fill_opacity: f32,
    pub stroke_opacity: f32,
    pub dash: Vec<f32>,
    pub round_caps: bool,
    pub round_joins: bool,
    pub tag: Option<CorePictureTag>,
    pub control_id: Option<String>,
    pub bounds: CorePictureBounds,
}

/// One control: its hit shape, details and label.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CorePictureControl {
    pub control_id: String,
    pub hit: CorePictureArt,
    pub details: Vec<CorePictureArt>,
    pub label: String,
    pub label_x: f32,
    pub label_y: f32,
    pub label_size: f32,
    pub label_opacity: f32,
    pub bounds: CorePictureBounds,
}

/// A built-in profile's picture.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreProfilePicture {
    pub profile_id: String,
    pub width: f32,
    pub height: f32,
    pub body: Vec<CorePictureArt>,
    pub controls: Vec<CorePictureControl>,
}

impl From<PictureRole> for CorePictureRole {
    fn from(role: PictureRole) -> Self {
        match role {
            PictureRole::Shell => CorePictureRole::Shell,
            PictureRole::ShellLight => CorePictureRole::ShellLight,
            PictureRole::ShellDark => CorePictureRole::ShellDark,
            PictureRole::Well => CorePictureRole::Well,
            PictureRole::Line => CorePictureRole::Line,
            PictureRole::KeyFill => CorePictureRole::KeyFill,
            PictureRole::KeyStroke => CorePictureRole::KeyStroke,
            PictureRole::Label => CorePictureRole::Label,
            PictureRole::Accent => CorePictureRole::Accent,
        }
    }
}

impl From<PictureTag> for CorePictureTag {
    fn from(tag: PictureTag) -> Self {
        match tag {
            PictureTag::Lightbar => CorePictureTag::Lightbar,
            PictureTag::Deck => CorePictureTag::Deck,
        }
    }
}

impl From<PathSegment> for CorePathSegment {
    fn from(segment: PathSegment) -> Self {
        match segment {
            PathSegment::Move { x, y } => CorePathSegment::Move { x, y },
            PathSegment::Line { x, y } => CorePathSegment::Line { x, y },
            PathSegment::Quad { x1, y1, x, y } => CorePathSegment::Quad { x1, y1, x, y },
            PathSegment::Cubic {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => CorePathSegment::Cubic {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            },
            PathSegment::Close => CorePathSegment::Close,
        }
    }
}

impl From<PictureGeometry> for CorePictureGeometry {
    fn from(geometry: PictureGeometry) -> Self {
        match geometry {
            PictureGeometry::Path { .. } => CorePictureGeometry::Path {
                segments: geometry.segments().into_iter().map(Into::into).collect(),
            },
            PictureGeometry::Circle { cx, cy, r } => CorePictureGeometry::Circle { cx, cy, r },
            PictureGeometry::Ellipse { cx, cy, rx, ry } => {
                CorePictureGeometry::Ellipse { cx, cy, rx, ry }
            }
            PictureGeometry::Rect {
                x,
                y,
                width,
                height,
                rx,
            } => CorePictureGeometry::Rect {
                x,
                y,
                width,
                height,
                rx,
            },
        }
    }
}

impl From<PictureBounds> for CorePictureBounds {
    fn from(bounds: PictureBounds) -> Self {
        CorePictureBounds {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
        }
    }
}

impl From<PictureArt> for CorePictureArt {
    fn from(art: PictureArt) -> Self {
        CorePictureArt {
            geometry: art.geometry.into(),
            fill: art.fill.map(Into::into),
            stroke: art.stroke.map(Into::into),
            stroke_width: art.stroke_width,
            opacity: art.opacity,
            fill_opacity: art.fill_opacity,
            stroke_opacity: art.stroke_opacity,
            dash: art.dash,
            round_caps: art.round_caps,
            round_joins: art.round_joins,
            tag: art.tag.map(Into::into),
            control_id: art.control_id,
            bounds: art.bounds.into(),
        }
    }
}

impl From<PictureControl> for CorePictureControl {
    fn from(control: PictureControl) -> Self {
        CorePictureControl {
            control_id: control.control_id,
            hit: control.hit.into(),
            details: control.details.into_iter().map(Into::into).collect(),
            label: control.label,
            label_x: control.label_x,
            label_y: control.label_y,
            label_size: control.label_size,
            label_opacity: control.label_opacity,
            bounds: control.bounds.into(),
        }
    }
}

impl From<ProfilePicture> for CoreProfilePicture {
    fn from(picture: ProfilePicture) -> Self {
        CoreProfilePicture {
            profile_id: picture.profile_id,
            width: picture.width,
            height: picture.height,
            body: picture.body.into_iter().map(Into::into).collect(),
            controls: picture.controls.into_iter().map(Into::into).collect(),
        }
    }
}

/// The picture of the built-in profile with this id, or none for any other
/// id (`picture::built_in_picture`).
#[uniffi::export]
pub fn built_in_picture(profile_id: String) -> Result<Option<CoreProfilePicture>, CoreBridgeError> {
    contain(|| Ok(picture::built_in_picture(&profile_id).map(Into::into)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_draws_the_built_in_pictures() {
        let dualsense = built_in_picture("dualsense".to_string()).unwrap().unwrap();
        assert_eq!(dualsense.controls.len(), 18);
        assert_eq!(dualsense.controls[0].control_id, "cross");
        assert!(matches!(
            dualsense.controls[0].hit.geometry,
            CorePictureGeometry::Circle { .. }
        ));
        assert_eq!(
            dualsense.controls[0].hit.fill,
            Some(CorePictureRole::KeyFill)
        );
        assert_eq!((dualsense.width, dualsense.height), (520.0, 360.0));
        let lights = dualsense
            .body
            .iter()
            .filter(|art| art.tag == Some(CorePictureTag::Lightbar))
            .count();
        assert_eq!(lights, 2);
        for (id, count) in [
            ("xbox", 17),
            ("generic-gamepad", 17),
            ("keyboard", 12),
            ("media-keys", 6),
        ] {
            let picture = built_in_picture(id.to_string()).unwrap().unwrap();
            assert_eq!(picture.controls.len(), count, "{id}");
        }
        assert_eq!(built_in_picture("nope".to_string()), Ok(None));
    }

    #[test]
    fn a_path_crosses_the_bridge_as_its_segments() {
        let dualsense = built_in_picture("dualsense".to_string()).unwrap().unwrap();
        // The body's first piece is a closed path of cubic curves.
        let CorePictureGeometry::Path { segments } = &dualsense.body[0].geometry else {
            panic!("the body starts with a path");
        };
        assert!(matches!(
            segments.first(),
            Some(CorePathSegment::Move { .. })
        ));
        assert!(matches!(segments.last(), Some(CorePathSegment::Close)));
        assert!(segments
            .iter()
            .any(|s| matches!(s, CorePathSegment::Cubic { .. })));
        // Every path of every picture arrives with its segments.
        for id in [
            "dualsense",
            "xbox",
            "generic-gamepad",
            "keyboard",
            "media-keys",
        ] {
            let picture = built_in_picture(id.to_string()).unwrap().unwrap();
            let mut arts: Vec<&CorePictureArt> = picture.body.iter().collect();
            for control in &picture.controls {
                arts.push(&control.hit);
                arts.extend(control.details.iter());
            }
            for art in arts {
                if let CorePictureGeometry::Path { segments } = &art.geometry {
                    assert!(segments.len() >= 2, "{id}: an empty path");
                }
            }
        }
        // The keyboard's deck plates are rects, its keycaps tagged by key.
        let keyboard = built_in_picture("keyboard".to_string()).unwrap().unwrap();
        assert!(matches!(
            keyboard.body[0].geometry,
            CorePictureGeometry::Rect { .. }
        ));
        assert_eq!(keyboard.body[0].tag, Some(CorePictureTag::Deck));
        assert_eq!(keyboard.body[5].control_id.as_deref(), Some("f13"));
    }
}

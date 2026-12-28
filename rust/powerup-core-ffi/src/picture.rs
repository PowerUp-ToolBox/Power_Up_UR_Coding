//! The Buttons editor's Pictures (DESIGN v2.54): each built-in profile drawn
//! as plain shapes. The types are the uniffi faces of
//! `powerup_core::picture`'s, with a `Core` prefix (DESIGN v2.11 B).

use powerup_core::picture::{self, PictureControl, PicturePart, PictureShape, ProfilePicture};

use crate::{contain, CoreBridgeError};

/// The shape a part or a control is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CorePictureShape {
    Circle,
    RoundedRect,
    Capsule,
}

/// One piece of the body's outline.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CorePicturePart {
    pub shape: CorePictureShape,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// One control's shape and short label.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CorePictureControl {
    pub control_id: String,
    pub shape: CorePictureShape,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub label: String,
}

/// A built-in profile's picture.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreProfilePicture {
    pub profile_id: String,
    pub width: u16,
    pub height: u16,
    pub body: Vec<CorePicturePart>,
    pub controls: Vec<CorePictureControl>,
}

impl From<PictureShape> for CorePictureShape {
    fn from(shape: PictureShape) -> Self {
        match shape {
            PictureShape::Circle => CorePictureShape::Circle,
            PictureShape::RoundedRect => CorePictureShape::RoundedRect,
            PictureShape::Capsule => CorePictureShape::Capsule,
        }
    }
}

impl From<PicturePart> for CorePicturePart {
    fn from(part: PicturePart) -> Self {
        CorePicturePart {
            shape: part.shape.into(),
            x: part.x,
            y: part.y,
            width: part.width,
            height: part.height,
        }
    }
}

impl From<PictureControl> for CorePictureControl {
    fn from(control: PictureControl) -> Self {
        CorePictureControl {
            control_id: control.control_id,
            shape: control.shape.into(),
            x: control.x,
            y: control.y,
            width: control.width,
            height: control.height,
            label: control.label,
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
        assert_eq!(dualsense.controls[0].shape, CorePictureShape::Circle);
        assert_eq!((dualsense.width, dualsense.height), (400, 240));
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
}

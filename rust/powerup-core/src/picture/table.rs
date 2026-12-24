//! The static shapes `art.rs` is written in (by scripts/gen-pictures.py),
//! and how they become a [`ProfilePicture`]'s owned data.

use super::path::{self, Point};
use super::{
    PictureArt, PictureBounds, PictureControl, PictureGeometry, PictureRole, PictureTag,
    ProfilePicture,
};

/// A shape: path data, a circle (cx, cy, r), an ellipse (cx, cy, rx, ry) or
/// a rect (x, y, width, height, corner radius).
pub(super) enum Geometry {
    Path(&'static str),
    Circle(f32, f32, f32),
    // No built-in picture draws one yet; the generator and the apps take it.
    #[allow(dead_code)]
    Ellipse(f32, f32, f32, f32),
    Rect(f32, f32, f32, f32, f32),
}

/// One shape and its style. `opacity` is [opacity, fill-opacity,
/// stroke-opacity]; `round` is [round caps, round joins].
pub(super) struct Art {
    pub g: Geometry,
    pub fill: Option<PictureRole>,
    pub stroke: Option<PictureRole>,
    pub width: f32,
    pub opacity: [f32; 3],
    pub dash: &'static [f32],
    pub round: [bool; 2],
    pub tag: Option<PictureTag>,
    pub control: Option<&'static str>,
}

/// A control's short label, centred on (x, y).
pub(super) struct Label {
    pub text: &'static str,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub opacity: f32,
}

/// One control: its hit shape, details and label.
pub(super) struct Control {
    pub id: &'static str,
    pub hit: Art,
    pub details: &'static [Art],
    pub label: Label,
}

/// A whole picture: the canvas, the body art and the controls in profile
/// order.
pub(super) struct Table {
    pub width: f32,
    pub height: f32,
    pub body: &'static [Art],
    pub controls: &'static [Control],
}

impl Geometry {
    fn owned(&self) -> PictureGeometry {
        match *self {
            Geometry::Path(d) => PictureGeometry::Path { d: d.to_owned() },
            Geometry::Circle(cx, cy, r) => PictureGeometry::Circle { cx, cy, r },
            Geometry::Ellipse(cx, cy, rx, ry) => PictureGeometry::Ellipse { cx, cy, rx, ry },
            Geometry::Rect(x, y, width, height, rx) => PictureGeometry::Rect {
                x,
                y,
                width,
                height,
                rx,
            },
        }
    }
}

/// A shape's outline as polygons (empty for path data that doesn't read,
/// which the generator and the tests rule out).
pub(super) fn outline(geometry: &PictureGeometry) -> Vec<Vec<Point>> {
    match *geometry {
        PictureGeometry::Path { ref d } => path::parse_path(d)
            .map(|segments| path::path_outline(&segments))
            .unwrap_or_default(),
        PictureGeometry::Circle { cx, cy, r } => vec![path::circle_outline(cx, cy, r)],
        PictureGeometry::Ellipse { cx, cy, rx, ry } => vec![path::ellipse_outline(cx, cy, rx, ry)],
        PictureGeometry::Rect {
            x,
            y,
            width,
            height,
            rx,
        } => vec![path::rect_outline(x, y, width, height, rx)],
    }
}

/// The shape's bounds, rounded out to a hundredth so they hold the shape.
pub(super) fn bounds_of(geometry: &PictureGeometry) -> PictureBounds {
    let Some((x0, y0, x1, y1)) = path::bounds(&outline(geometry)) else {
        return PictureBounds::default();
    };
    let down = |v: f64| ((v * 100.0).floor() / 100.0) as f32;
    let up = |v: f64| ((v * 100.0).ceil() / 100.0) as f32;
    let (x, y) = (down(x0), down(y0));
    PictureBounds {
        x,
        y,
        width: up(x1) - x,
        height: up(y1) - y,
    }
}

impl Art {
    fn owned(&self) -> PictureArt {
        let geometry = self.g.owned();
        PictureArt {
            bounds: bounds_of(&geometry),
            geometry,
            fill: self.fill,
            stroke: self.stroke,
            stroke_width: self.width,
            opacity: self.opacity[0],
            fill_opacity: self.opacity[1],
            stroke_opacity: self.opacity[2],
            dash: self.dash.to_vec(),
            round_caps: self.round[0],
            round_joins: self.round[1],
            tag: self.tag,
            control_id: self.control.map(str::to_owned),
        }
    }
}

impl Table {
    pub(super) fn picture(&self, profile_id: &str) -> ProfilePicture {
        ProfilePicture {
            profile_id: profile_id.to_owned(),
            width: self.width,
            height: self.height,
            body: self.body.iter().map(Art::owned).collect(),
            controls: self
                .controls
                .iter()
                .map(|control| {
                    let hit = control.hit.owned();
                    PictureControl {
                        control_id: control.id.to_owned(),
                        bounds: hit.bounds,
                        hit,
                        details: control.details.iter().map(Art::owned).collect(),
                        label: control.label.text.to_owned(),
                        label_x: control.label.x,
                        label_y: control.label.y,
                        label_size: control.label.size,
                        label_opacity: control.label.opacity,
                    }
                })
                .collect(),
        }
    }
}

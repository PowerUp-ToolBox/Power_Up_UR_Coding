//! Path data and plane geometry for the device pictures (DESIGN v2.73).
//!
//! A picture's paths use absolute `M`, `L`, `C`, `Q` and `Z` only, the
//! subset every UI can draw from segments (SwiftUI `Path`, an SVG `d`).
//! [`parse_path`] reads that subset; [`flatten`], [`bounds`] and
//! [`overlaps`] turn shapes into polygons so the core can give each shape
//! its bounds and pin that no two hit areas share any area.

use serde::Serialize;

/// One piece of path data, in canvas units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum PathSegment {
    /// Starts a subpath at (x, y).
    Move { x: f32, y: f32 },
    /// A straight line to (x, y).
    Line { x: f32, y: f32 },
    /// A quadratic curve through the control point (x1, y1) to (x, y).
    Quad { x1: f32, y1: f32, x: f32, y: f32 },
    /// A cubic curve through two control points to (x, y).
    Cubic {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x: f32,
        y: f32,
    },
    /// Closes the subpath back to its start.
    Close,
}

/// Why path data was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// A command outside absolute M, L, C, Q and Z (a relative command, an
    /// arc, a smooth curve, H or V).
    Command(char),
    /// Something that is neither a command nor a number.
    Unreadable(String),
    /// The data doesn't start with M.
    NoMove,
    /// A command without all its numbers.
    Numbers(char),
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PathError::Command(c) => {
                write!(f, "path command {c:?} (only absolute M, L, C, Q and Z)")
            }
            PathError::Unreadable(text) => write!(f, "path data has {text:?}"),
            PathError::NoMove => write!(f, "path data must start with M"),
            PathError::Numbers(c) => write!(f, "{c} is missing numbers"),
        }
    }
}

enum Token {
    Command(char),
    Number(f32),
}

fn tokens(d: &str) -> Result<Vec<Token>, PathError> {
    let mut out = Vec::new();
    let chars: Vec<char> = d.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
        } else if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            out.push(Token::Command(c));
            i += 1;
        } else if c.is_ascii_digit() || matches!(c, '-' | '+' | '.') {
            let start = i;
            i += 1;
            let mut seen_dot = c == '.';
            let mut seen_exp = false;
            while i < chars.len() {
                let n = chars[i];
                if n.is_ascii_digit() {
                    i += 1;
                } else if n == '.' && !seen_dot && !seen_exp {
                    seen_dot = true;
                    i += 1;
                } else if (n == 'e' || n == 'E') && !seen_exp {
                    seen_exp = true;
                    i += 1;
                    if i < chars.len() && matches!(chars[i], '-' | '+') {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            let text: String = chars[start..i].iter().collect();
            match text.parse::<f32>() {
                Ok(value) if value.is_finite() => out.push(Token::Number(value)),
                _ => return Err(PathError::Unreadable(text)),
            }
        } else {
            return Err(PathError::Unreadable(c.to_string()));
        }
    }
    Ok(out)
}

/// Reads absolute `M`/`L`/`C`/`Q`/`Z` path data. A command's extra numbers
/// repeat it (after `M`, as `L`), as SVG reads them.
pub fn parse_path(d: &str) -> Result<Vec<PathSegment>, PathError> {
    let tokens = tokens(d)?;
    let mut segments = Vec::new();
    let mut command: Option<char> = None;
    let mut index = 0;
    while index < tokens.len() {
        if let Token::Command(c) = tokens[index] {
            if !matches!(c, 'M' | 'L' | 'C' | 'Q' | 'Z') {
                return Err(PathError::Command(c));
            }
            if segments.is_empty() && c != 'M' {
                return Err(PathError::NoMove);
            }
            index += 1;
            if c == 'Z' {
                segments.push(PathSegment::Close);
                command = None;
                continue;
            }
            command = Some(c);
        }
        let Some(c) = command else {
            return Err(PathError::NoMove);
        };
        let count = match c {
            'M' | 'L' => 2,
            'Q' => 4,
            _ => 6,
        };
        let mut values = [0.0_f32; 6];
        for value in values.iter_mut().take(count) {
            match tokens.get(index) {
                Some(Token::Number(n)) => *value = *n,
                _ => return Err(PathError::Numbers(c)),
            }
            index += 1;
        }
        let [a, b, c1, d1, e, f] = values;
        segments.push(match c {
            'M' => PathSegment::Move { x: a, y: b },
            'L' => PathSegment::Line { x: a, y: b },
            'Q' => PathSegment::Quad {
                x1: a,
                y1: b,
                x: c1,
                y: d1,
            },
            _ => PathSegment::Cubic {
                x1: a,
                y1: b,
                x2: c1,
                y2: d1,
                x: e,
                y: f,
            },
        });
        if c == 'M' {
            command = Some('L');
        }
    }
    if segments.is_empty() {
        return Err(PathError::NoMove);
    }
    Ok(segments)
}

/// A point on the canvas.
pub type Point = (f64, f64);

/// How many straight pieces a curve or a corner becomes.
const STEPS: usize = 24;
/// How many sides a circle or an ellipse becomes.
const SIDES: usize = 96;

fn ring(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<Point> {
    (0..SIDES)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / SIDES as f64;
            (cx + rx * angle.cos(), cy + ry * angle.sin())
        })
        .collect()
}

/// A circle as a polygon.
pub fn circle_outline(cx: f32, cy: f32, r: f32) -> Vec<Point> {
    ring(f64::from(cx), f64::from(cy), f64::from(r), f64::from(r))
}

/// An ellipse as a polygon.
pub fn ellipse_outline(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Point> {
    ring(f64::from(cx), f64::from(cy), f64::from(rx), f64::from(ry))
}

/// A rect with round corners of radius `rx` (at most half a side) as a
/// polygon.
pub fn rect_outline(x: f32, y: f32, width: f32, height: f32, rx: f32) -> Vec<Point> {
    let (x, y, w, h) = (
        f64::from(x),
        f64::from(y),
        f64::from(width),
        f64::from(height),
    );
    let r = f64::from(rx).min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    }
    let mut points = Vec::with_capacity(4 * (STEPS + 1));
    for (cx, cy, start) in [
        (x + w - r, y + r, -90.0_f64),
        (x + w - r, y + h - r, 0.0),
        (x + r, y + h - r, 90.0),
        (x + r, y + r, 180.0),
    ] {
        for i in 0..=STEPS {
            let angle = (start + 90.0 * i as f64 / STEPS as f64).to_radians();
            points.push((cx + r * angle.cos(), cy + r * angle.sin()));
        }
    }
    points
}

/// Path segments as polygons, one per subpath; curves become straight
/// pieces.
pub fn path_outline(segments: &[PathSegment]) -> Vec<Vec<Point>> {
    let mut polygons = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let mut at: Point = (0.0, 0.0);
    let mut start: Point = (0.0, 0.0);
    for segment in segments {
        if !matches!(segment, PathSegment::Move { .. }) && current.is_empty() {
            current.push(at);
        }
        match *segment {
            PathSegment::Move { x, y } => {
                if current.len() > 1 {
                    polygons.push(std::mem::take(&mut current));
                }
                at = (f64::from(x), f64::from(y));
                start = at;
                current = vec![at];
            }
            PathSegment::Line { x, y } => {
                at = (f64::from(x), f64::from(y));
                current.push(at);
            }
            PathSegment::Quad { x1, y1, x, y } => {
                let (c, end) = ((f64::from(x1), f64::from(y1)), (f64::from(x), f64::from(y)));
                for i in 1..=STEPS {
                    let t = i as f64 / STEPS as f64;
                    let u = 1.0 - t;
                    current.push((
                        u * u * at.0 + 2.0 * u * t * c.0 + t * t * end.0,
                        u * u * at.1 + 2.0 * u * t * c.1 + t * t * end.1,
                    ));
                }
                at = end;
            }
            PathSegment::Cubic {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let c1 = (f64::from(x1), f64::from(y1));
                let c2 = (f64::from(x2), f64::from(y2));
                let end = (f64::from(x), f64::from(y));
                for i in 1..=STEPS {
                    let t = i as f64 / STEPS as f64;
                    let u = 1.0 - t;
                    current.push((
                        u * u * u * at.0
                            + 3.0 * u * u * t * c1.0
                            + 3.0 * u * t * t * c2.0
                            + t * t * t * end.0,
                        u * u * u * at.1
                            + 3.0 * u * u * t * c1.1
                            + 3.0 * u * t * t * c2.1
                            + t * t * t * end.1,
                    ));
                }
                at = end;
            }
            PathSegment::Close => {
                if current.len() > 1 {
                    polygons.push(std::mem::take(&mut current));
                }
                at = start;
            }
        }
    }
    if current.len() > 1 {
        polygons.push(current);
    }
    polygons
}

/// The smallest rect (min x, min y, max x, max y) holding every point, or
/// `None` with no points.
pub fn bounds(polygons: &[Vec<Point>]) -> Option<(f64, f64, f64, f64)> {
    let mut points = polygons.iter().flatten();
    let first = points.next()?;
    Some(points.fold(
        (first.0, first.1, first.0, first.1),
        |(x0, y0, x1, y1), p| (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1)),
    ))
}

fn cross(o: Point, a: Point, b: Point) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Whether two segments cross at a point inside both (touching doesn't
/// count).
fn segments_cross(p1: Point, p2: Point, q1: Point, q2: Point) -> bool {
    let (d1, d2) = (cross(q1, q2, p1), cross(q1, q2, p2));
    let (d3, d4) = (cross(p1, p2, q1), cross(p1, p2, q2));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Even-odd point-in-polygon over every subpath.
fn inside(point: Point, polygons: &[Vec<Point>]) -> bool {
    let (x, y) = point;
    let mut result = false;
    for polygon in polygons {
        for (i, &(x1, y1)) in polygon.iter().enumerate() {
            let (x2, y2) = polygon[(i + 1) % polygon.len()];
            if (y1 > y) != (y2 > y) && x < x1 + (y - y1) * (x2 - x1) / (y2 - y1) {
                result = !result;
            }
        }
    }
    result
}

fn edges(polygons: &[Vec<Point>]) -> impl Iterator<Item = (Point, Point)> + '_ {
    polygons.iter().flat_map(|polygon| {
        (0..polygon.len()).map(move |i| (polygon[i], polygon[(i + 1) % polygon.len()]))
    })
}

/// Whether two outlines share any area: an edge of one crosses an edge of
/// the other, or one lies inside the other. Outlines that only touch don't.
pub fn overlaps(a: &[Vec<Point>], b: &[Vec<Point>]) -> bool {
    let (Some(ab), Some(bb)) = (bounds(a), bounds(b)) else {
        return false;
    };
    if ab.2 <= bb.0 || bb.2 <= ab.0 || ab.3 <= bb.1 || bb.3 <= ab.1 {
        return false;
    }
    for (p1, p2) in edges(a) {
        for (q1, q2) in edges(b) {
            if segments_cross(p1, p2, q1, q2) {
                return true;
            }
        }
    }
    let first_a = a.iter().flatten().next();
    let first_b = b.iter().flatten().next();
    first_a.is_some_and(|&p| inside(p, b)) || first_b.is_some_and(|&p| inside(p, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_command_of_the_subset() {
        let segments = parse_path("M 1 2 L 3 4 Q 5 6 7 8 C 9 10 11 12 13 14 Z").unwrap();
        assert_eq!(
            segments,
            vec![
                PathSegment::Move { x: 1.0, y: 2.0 },
                PathSegment::Line { x: 3.0, y: 4.0 },
                PathSegment::Quad {
                    x1: 5.0,
                    y1: 6.0,
                    x: 7.0,
                    y: 8.0
                },
                PathSegment::Cubic {
                    x1: 9.0,
                    y1: 10.0,
                    x2: 11.0,
                    y2: 12.0,
                    x: 13.0,
                    y: 14.0
                },
                PathSegment::Close,
            ]
        );
    }

    #[test]
    fn reads_compact_data_and_repeated_commands() {
        // No space after a command, commas, signs and exponents, and the
        // numbers after M repeating as L, as SVG reads them.
        let segments = parse_path("M24 16,306-16 1e1 .5Z").unwrap();
        assert_eq!(
            segments,
            vec![
                PathSegment::Move { x: 24.0, y: 16.0 },
                PathSegment::Line { x: 306.0, y: -16.0 },
                PathSegment::Line { x: 10.0, y: 0.5 },
                PathSegment::Close,
            ]
        );
        assert_eq!(
            parse_path("M 0 0 L 1 1 2 2").unwrap().len(),
            3,
            "L's extra pair is another line"
        );
    }

    #[test]
    fn refuses_what_the_pictures_never_use() {
        for (d, error) in [
            ("m 1 2", PathError::Command('m')),
            ("M 1 2 l 3 4", PathError::Command('l')),
            ("M 1 2 A 1 1 0 0 1 3 4", PathError::Command('A')),
            ("M 1 2 H 3", PathError::Command('H')),
            ("M 1 2 S 1 2 3 4", PathError::Command('S')),
            ("L 1 2", PathError::NoMove),
            ("1 2", PathError::NoMove),
            ("", PathError::NoMove),
            ("Z", PathError::NoMove),
            ("M 1", PathError::Numbers('M')),
            ("M 1 2 C 1 2 3 4 5", PathError::Numbers('C')),
            ("M 1 2 L 3 #", PathError::Unreadable("#".to_string())),
        ] {
            assert_eq!(parse_path(d), Err(error), "{d:?}");
        }
    }

    #[test]
    fn outlines_have_the_shapes_bounds() {
        let square = path_outline(&parse_path("M 0 0 L 10 0 L 10 10 L 0 10 Z").unwrap());
        assert_eq!(bounds(&square), Some((0.0, 0.0, 10.0, 10.0)));
        let curve = path_outline(&parse_path("M 0 0 Q 5 10 10 0 Z").unwrap());
        let (_, _, _, bottom) = bounds(&curve).unwrap();
        assert!(
            (bottom - 5.0).abs() < 0.05,
            "a quad's peak is half its control: {bottom}"
        );
        let round = vec![circle_outline(5.0, 5.0, 5.0)];
        let (x0, y0, x1, y1) = bounds(&round).unwrap();
        assert!(x0.abs() < 1e-9 && (x1 - 10.0).abs() < 1e-9 && y0 > -1e-9 && y1 < 10.0 + 1e-9);
        let rect = vec![rect_outline(2.0, 3.0, 10.0, 4.0, 9.0)];
        let (x0, y0, x1, y1) = bounds(&rect).unwrap();
        assert!((x0 - 2.0).abs() < 1e-9 && (y0 - 3.0).abs() < 1e-9);
        assert!((x1 - 12.0).abs() < 1e-9 && (y1 - 7.0).abs() < 1e-9);
        assert_eq!(bounds(&[]), None);
    }

    #[test]
    fn overlap_needs_shared_area() {
        let a = vec![rect_outline(0.0, 0.0, 10.0, 10.0, 0.0)];
        let touching = vec![rect_outline(10.0, 0.0, 10.0, 10.0, 0.0)];
        let crossing = vec![rect_outline(5.0, 5.0, 10.0, 10.0, 0.0)];
        let within = vec![rect_outline(2.0, 2.0, 2.0, 2.0, 0.0)];
        assert!(!overlaps(&a, &touching));
        assert!(overlaps(&a, &crossing));
        assert!(overlaps(&a, &within) && overlaps(&within, &a));
        // Bounds that overlap while the shapes don't: two round buttons
        // diagonal to each other.
        let one = vec![circle_outline(0.0, 0.0, 10.0)];
        let other = vec![circle_outline(15.0, 15.0, 10.0)];
        assert!(!overlaps(&one, &other));
    }
}

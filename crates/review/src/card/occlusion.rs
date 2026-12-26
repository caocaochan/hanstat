//! Covered places on a picture, as Anki 23.10 and later store them:
//! `{{c1::image-occlusion:rect:left=.1:top=.2:width=.3:height=.1:oi=1}}`.
//! All sizes are parts of the picture's width or height.
//! How Anki reads them: `ts/routes/image-occlusion/review.ts`.

use crate::edit::covers::Form;
use serde::Serialize;

pub(crate) const MARK: &str = "image-occlusion:";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mask {
    pub state: State,
    /// Its corners, turned already; many for a round one. For a label only
    /// the top left one.
    pub points: Vec<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<Label>,
}

/// Words the user put on the picture.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Label {
    pub text: String,
    /// Height of the letters.
    pub size: f32,
    /// Degrees, clockwise around the top left corner.
    pub turned: f32,
}

enum Shape {
    Rect {
        left: f32,
        top: f32,
        width: f32,
        height: f32,
    },
    /// In the box that starts at `left` and `top`.
    Ellipse {
        left: f32,
        top: f32,
        width: f32,
        height: f32,
    },
    Polygon {
        points: Vec<(f32, f32)>,
    },
    /// A label the user wrote. `size`: height of the letters.
    Text {
        left: f32,
        top: f32,
        text: String,
        size: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Shown with a question mark.
    Asked,
    /// Covered as well, but not asked now.
    Covered,
    /// The answer: only its outline.
    Open,
    /// Never covered: a label.
    Label,
}

fn shape(of: &str) -> Option<(Shape, f32, bool)> {
    // A colon in a label is written `\:`.
    let parts = of.trim().replace("\\:", "\u{1}");
    let mut parts = parts.split(':');
    let what = parts.next()?;
    let (mut values, mut words) = (std::collections::HashMap::new(), String::new());
    let mut points = vec![];
    for p in parts {
        let Some((k, v)) = p.split_once('=') else {
            continue;
        };
        match k {
            "text" => words = crate::search::unescape(&v.replace('\u{1}', ":")),
            "points" => {
                points = v
                    .split_whitespace()
                    .filter_map(|p| p.split_once(','))
                    .filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
                    .filter(|p: &(f32, f32)| p.0.is_finite() && p.1.is_finite())
                    .take(1000)
                    .collect();
            }
            _ => {
                if let Ok(n) = v.parse::<f32>()
                    && n.is_finite()
                {
                    values.insert(k, n);
                }
            }
        }
    }
    let get = |k: &str| values.get(k).copied();
    let (left, top) = (get("left").unwrap_or(0.0), get("top").unwrap_or(0.0));
    let shape = match what {
        "rect" => Shape::Rect {
            left,
            top,
            width: get("width")?,
            height: get("height")?,
        },
        "ellipse" => Shape::Ellipse {
            left,
            top,
            width: get("rx")? * 2.0,
            height: get("ry")? * 2.0,
        },
        "polygon" if points.len() > 2 => Shape::Polygon { points },
        "text" if !words.is_empty() => Shape::Text {
            left,
            top,
            text: words,
            size: get("fs").unwrap_or(0.055) * get("scale").unwrap_or(1.0),
        },
        _ => return None,
    };
    let turned = get("angle").unwrap_or(0.0);
    Some((shape, turned, get("oi") == Some(1.0)))
}

type Points = Vec<(f32, f32)>;

/// A shape that can be edited: its points, how it is turned, and whether the
/// others are covered with it. `None` for labels and what isn't known.
pub(crate) fn cover(of: &str) -> Option<(Form, Points, f32, bool)> {
    let (shape, turned, all) = shape(of)?;
    let boxed = |left: f32, top: f32, width: f32, height: f32| {
        vec![(left, top), (left + width, top + height)]
    };
    let (form, points) = match shape {
        Shape::Rect {
            left,
            top,
            width,
            height,
        } => (Form::Rect, boxed(left, top, width, height)),
        Shape::Ellipse {
            left,
            top,
            width,
            height,
        } => (Form::Ellipse, boxed(left, top, width, height)),
        Shape::Polygon { points } => (Form::Polygon, points),
        Shape::Text { .. } => return None,
    };
    Some((form, points, turned, all))
}

/// How such a shape looks. `wide`: width of the picture by its height.
pub(crate) fn outline(form: Form, points: &[(f32, f32)], turned: f32, wide: f32) -> Points {
    let (Some(&(left, top)), Some(&(right, low))) = (points.first(), points.get(1)) else {
        return points.to_vec();
    };
    let (width, height) = (right - left, low - top);
    let shape = match form {
        Form::Rect => Shape::Rect {
            left,
            top,
            width,
            height,
        },
        Form::Ellipse => Shape::Ellipse {
            left,
            top,
            width,
            height,
        },
        Form::Polygon => return points.to_vec(),
    };
    shape.mask(turned, State::Open, wide).points
}

impl Shape {
    /// `wide`: width of the picture by its height, as turning needs it.
    fn mask(self, turned: f32, state: State, wide: f32) -> Mask {
        let (points, label) = match self {
            Shape::Polygon { points } => {
                return Mask {
                    state,
                    points,
                    label: None,
                };
            }
            Shape::Text {
                left,
                top,
                text,
                size,
            } => (vec![(left, top)], Some(Label { text, size, turned })),
            Shape::Rect {
                left,
                top,
                width,
                height,
            } => {
                let (right, low) = (left + width, top + height);
                (
                    vec![(left, top), (right, top), (right, low), (left, low)],
                    None,
                )
            }
            Shape::Ellipse {
                left,
                top,
                width,
                height,
            } => {
                let point = |i: u32| {
                    let (sin, cos) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
                    let (rx, ry) = (width / 2.0, height / 2.0);
                    (left + rx + rx * cos, top + ry + ry * sin)
                };
                ((0..48).map(point).collect(), None)
            }
        };
        let mut mask = Mask {
            state,
            points,
            label,
        };
        // Anki turns around the top left corner of the shape's box.
        if turned != 0.0 && mask.label.is_none() {
            let (sin, cos) = turned.to_radians().sin_cos();
            let of = |v: fn(&(f32, f32)) -> f32| mask.points.iter().map(v).fold(f32::MAX, f32::min);
            let (x0, y0) = (of(|p| p.0), of(|p| p.1));
            for (x, y) in &mut mask.points {
                let (dx, dy) = ((*x - x0) * wide, *y - y0);
                *x = x0 + (dx * cos - dy * sin) / wide;
                *y = y0 + dx * sin + dy * cos;
            }
        }
        mask
    }
}

/// What is covered on card `n`. Without `oi` only the one asked for is.
pub(super) fn masks(field: &str, n: u32, answer: bool, wide: f32) -> Vec<Mask> {
    let mut out = vec![];
    for (nums, of) in super::cloze::masks(field) {
        let Some((shape, turned, all)) = shape(&of) else {
            continue;
        };
        let state = match (&shape, nums.contains(&n)) {
            (Shape::Text { .. }, _) => State::Label,
            // Number 0: only drawn on the picture.
            _ if nums == [0] => State::Open,
            (_, true) if answer => State::Open,
            (_, true) => State::Asked,
            (_, false) if all => State::Covered,
            _ => continue,
        };
        out.push(shape.mask(turned, state, wide));
    }
    // What is asked for comes last, on top of the others.
    out.sort_by_key(|m| matches!(m.state, State::Asked | State::Open));
    out
}

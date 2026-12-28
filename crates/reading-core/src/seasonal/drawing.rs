//! A list of simple marks, so both apps draw a scene alike. They paint all glows,
//! then all dots, then the shapes in order.
use std::f32::consts::TAU;

/// Soft light: strongest in the middle, gone at the radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub at: [f32; 2],
    pub radius: f32,
    pub rgb: u32,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub at: [f32; 2],
    pub radius: f32,
    pub rgb: u32,
    pub alpha: f32,
}

/// A colour at the top of a shape's bounds and one at the bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub top: (u32, f32),
    pub bottom: (u32, f32),
}

impl From<(u32, f32)> for Paint {
    fn from(colour: (u32, f32)) -> Self {
        Self {
            top: colour,
            bottom: colour,
        }
    }
}

impl From<u32> for Paint {
    fn from(rgb: u32) -> Self {
        (rgb, 1.0).into()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub paint: Paint,
    /// Line width; `None` fills the closed contours. Those all wind the same way,
    /// so with the non-zero rule overlapping parts join.
    pub stroke: Option<f32>,
    /// Every contour is a thin ribbon: its points i and n-1-i face each other.
    pub ribbons: bool,
    /// Where each contour ends in `points`; the first starts where the last shape ended.
    pub ends: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Affine([f32; 6]);

impl Affine {
    fn apply(&self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// `self` after `inner`.
    fn then(&self, inner: [f32; 6]) -> Self {
        let [a, b, c, d, _, _] = self.0;
        let [ia, ib, ic, id, ie, if_] = inner;
        let [e, f] = self.apply(ie, if_);
        Self([
            a * ia + c * ib,
            b * ia + d * ib,
            a * ic + c * id,
            b * ic + d * id,
            e,
            f,
        ])
    }

    fn scale(&self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt()
    }
}

pub struct Drawing {
    pub glows: Vec<Glow>,
    pub dots: Vec<Dot>,
    pub shapes: Vec<Shape>,
    pub points: Vec<[f32; 2]>,
    transform: Affine,
    pub(super) alpha: f32,
    ends: Vec<u32>,
    /// First point of the contour being drawn.
    open: usize,
    last: [f32; 2],
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            glows: Vec::new(),
            dots: Vec::new(),
            shapes: Vec::new(),
            points: Vec::new(),
            transform: Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            alpha: 1.0,
            ends: Vec::new(),
            open: 0,
            last: [0.0; 2],
        }
    }
}

impl Drawing {
    /// Each shape with its contours.
    pub fn contours(&self) -> impl Iterator<Item = (&Shape, impl Iterator<Item = &[[f32; 2]]>)> {
        let mut from = 0;
        self.shapes.iter().map(move |shape| {
            let mut start = from;
            from = shape.ends.last().map_or(from, |&end| end as usize);
            let contours = shape.ends.iter().map(move |&end| {
                let contour = &self.points[start..end as usize];
                start = end as usize;
                contour
            });
            (shape, contours)
        })
    }

    /// Draw with the origin moved, turned and scaled; restores place and alpha.
    pub(super) fn at(
        &mut self,
        [x, y]: [f32; 2],
        turn: f32,
        [sx, sy]: [f32; 2],
        draw: impl FnOnce(&mut Self),
    ) {
        let saved = (self.transform, self.alpha);
        let (sin, cos) = turn.sin_cos();
        self.transform = self
            .transform
            .then([cos * sx, sin * sx, -sin * sy, cos * sy, x, y]);
        draw(self);
        (self.transform, self.alpha) = saved;
    }

    pub(super) fn glow(&mut self, [x, y]: [f32; 2], radius: f32, rgb: u32, alpha: f32) {
        self.glows.push(Glow {
            at: self.transform.apply(x, y),
            radius: radius * self.transform.scale(),
            rgb,
            alpha: (alpha * self.alpha).clamp(0.0, 1.0),
        });
    }

    pub(super) fn dot(&mut self, [x, y]: [f32; 2], radius: f32, rgb: u32, alpha: f32) {
        self.dots.push(Dot {
            at: self.transform.apply(x, y),
            radius: radius * self.transform.scale(),
            rgb,
            alpha: (alpha * self.alpha).clamp(0.0, 1.0),
        });
    }

    /// The points since the last contour are one more.
    pub(super) fn end_contour(&mut self) {
        let end = self.points.len();
        if end > self.open + 1 {
            self.ends.push(end as u32);
        } else {
            self.points.truncate(self.open);
        }
        self.open = self.points.len();
    }

    pub(super) fn move_to(&mut self, x: f32, y: f32) {
        self.end_contour();
        self.last = [x, y];
        self.points.push(self.transform.apply(x, y));
    }

    pub(super) fn line_to(&mut self, x: f32, y: f32) {
        self.last = [x, y];
        self.points.push(self.transform.apply(x, y));
    }

    pub(super) fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        const STEPS: usize = 5;
        let [x0, y0] = self.last;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            self.points.push(
                self.transform
                    .apply(a * x0 + b * cx + c * x, a * y0 + b * cy + c * y),
            );
        }
        self.last = [x, y];
    }

    pub(super) fn cubic_to(&mut self, [ax, ay]: [f32; 2], [bx, by]: [f32; 2], [x, y]: [f32; 2]) {
        const STEPS: usize = 7;
        let [x0, y0] = self.last;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let (p, q, r, s) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.points.push(self.transform.apply(
                p * x0 + q * ax + r * bx + s * x,
                p * y0 + q * ay + r * by + s * y,
            ));
        }
        self.last = [x, y];
    }

    /// Part of an ellipse, joined to the contour. Angles run clockwise on screen.
    pub(super) fn arc(&mut self, [cx, cy]: [f32; 2], [rx, ry]: [f32; 2], from: f32, to: f32) {
        let size = rx.max(ry) * self.transform.scale();
        // Large circles need more, or their edges show.
        let whole = (6.0 + size.sqrt() * 5.0 + (size - 12.0).max(0.0) * 0.9).min(160.0);
        let steps = (((to - from).abs() / TAU * whole).ceil() as usize).max(3);
        for i in 0..=steps {
            let (sin, cos) = (from + (to - from) * i as f32 / steps as f32).sin_cos();
            self.line_to(cx + rx * cos, cy + ry * sin);
        }
    }

    pub(super) fn ellipse(&mut self, centre: [f32; 2], radii: [f32; 2]) {
        self.end_contour();
        self.arc(centre, radii, 0.0, TAU);
        // The last point repeats the first.
        self.points.pop();
        self.end_contour();
    }

    pub(super) fn polygon(&mut self, points: &[[f32; 2]]) {
        self.end_contour();
        for &[x, y] in points {
            self.line_to(x, y);
        }
        self.end_contour();
    }

    /// A bar with round ends, or a rectangle with cut corners when small.
    pub(super) fn bar(&mut self, [x, y]: [f32; 2], [w, h]: [f32; 2], r: f32) {
        self.end_contour();
        let r = r.min(w / 2.0).min(h / 2.0);
        for (i, (cx, cy)) in [
            (x + w - r, y + h - r),
            (x + r, y + h - r),
            (x + r, y + r),
            (x + w - r, y + r),
        ]
        .into_iter()
        .enumerate()
        {
            let from = TAU / 4.0 * i as f32;
            self.arc([cx, cy], [r, r], from, from + TAU / 4.0);
        }
        self.end_contour();
    }

    fn finish(&mut self, paint: Paint, stroke: Option<f32>, ribbons: bool) {
        self.end_contour();
        let ends = std::mem::take(&mut self.ends);
        if ends.is_empty() {
            return;
        }
        let fade = |(rgb, a): (u32, f32)| (rgb, (a * self.alpha).clamp(0.0, 1.0));
        let paint = Paint {
            top: fade(paint.top),
            bottom: fade(paint.bottom),
        };
        if stroke.is_none() && !ribbons {
            let mut start = self
                .shapes
                .last()
                .and_then(|shape| shape.ends.last())
                .map_or(0, |&end| end as usize);
            for &end in &ends {
                let contour = &mut self.points[start..end as usize];
                let turns: f32 = (0..contour.len())
                    .map(|i| {
                        let ([x0, y0], [x1, y1]) = (contour[i], contour[(i + 1) % contour.len()]);
                        x0 * y1 - x1 * y0
                    })
                    .sum();
                if turns < 0.0 {
                    contour.reverse();
                }
                start = end as usize;
            }
        }
        self.shapes.push(Shape {
            paint,
            stroke: stroke.map(|width| width * self.transform.scale()),
            ribbons,
            ends,
        });
    }

    /// Fill all contours drawn since the last shape.
    pub(super) fn fill(&mut self, paint: impl Into<Paint>) {
        self.finish(paint.into(), None, false);
    }

    pub(super) fn fill_ribbons(&mut self, paint: impl Into<Paint>) {
        self.finish(paint.into(), None, true);
    }

    pub(super) fn stroke(&mut self, width: f32, paint: impl Into<Paint>) {
        self.finish(paint.into(), Some(width), false);
    }
}

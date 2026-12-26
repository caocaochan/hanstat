//! Draws what is covered on a picture. Both apps show it and say where the
//! finger or the mouse is; what that does is decided here. Places are parts
//! of the picture's width and height, from 0 to 1.

use crate::card::{cloze, occlusion};
use serde::Serialize;

type Point = (f32, f32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Chooses and moves.
    Select,
    #[default]
    Rect,
    Ellipse,
    Polygon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Rect,
    Ellipse,
    Polygon,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cover {
    /// Each number is a card.
    pub number: u32,
    pub form: Form,
    /// The corners of a polygon, else the left top and the right low one.
    pub points: Vec<Point>,
    /// Degrees, clockwise around the left top corner. Only from Anki.
    pub turned: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    covers: Vec<Cover>,
    selected: Option<usize>,
}

enum Doing {
    /// A new shape from here.
    Draw(Point),
    /// The corner across from the one that moves.
    Size(Point),
    Corner(usize),
    Move {
        at: Point,
        was: Vec<Point>,
    },
}

pub struct Drawing {
    /// Width of the picture by its height.
    wide: f32,
    /// While one is asked for the others are covered, too.
    pub all: bool,
    tool: Tool,
    sheet: Sheet,
    /// Corners of a polygon that isn't closed yet.
    corners: Vec<Point>,
    doing: Option<Doing>,
    /// Before what is being done.
    before: Option<Sheet>,
    past: Vec<Sheet>,
    future: Vec<Sheet>,
    /// Numbers that already have a card.
    taken: Vec<u32>,
    /// Labels, and shapes nobody here knows. They stay as they are.
    kept: String,
}

/// All that a screen draws.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub tool: Tool,
    pub covers: Vec<Cover>,
    /// The outline of each.
    pub outlines: Vec<Vec<Point>>,
    pub selected: Option<usize>,
    /// Where the selected one can be taken.
    pub handles: Vec<Point>,
    pub corners: Vec<Point>,
    pub undo: bool,
    pub redo: bool,
    pub cards: usize,
}

const SMALLEST: f32 = 0.008;

fn boxed(a: Point, b: Point) -> Vec<Point> {
    vec![(a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))]
}

fn inside((x, y): Point, outline: &[Point]) -> bool {
    let mut is = false;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            is = !is;
        }
    }
    is
}

impl Cover {
    pub fn outline(&self, wide: f32) -> Vec<Point> {
        occlusion::outline(self.form, &self.points, self.turned, wide)
    }

    fn write(&self, all: bool) -> String {
        // As short as Anki writes it: four places are a hundredth of a point.
        let n = |v: f32| {
            let s = format!("{v:.4}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s == "-0" || s.is_empty() { "0" } else { s }.to_owned()
        };
        let shape = match (self.form, &self.points[..]) {
            (Form::Polygon, points) => {
                let points: Vec<_> = points
                    .iter()
                    .map(|p| format!("{},{}", n(p.0), n(p.1)))
                    .collect();
                format!("polygon:points={}", points.join(" "))
            }
            (form, &[a, b, ..]) => {
                let (w, h) = (b.0 - a.0, b.1 - a.1);
                if form == Form::Rect {
                    format!(
                        "rect:left={}:top={}:width={}:height={}",
                        n(a.0),
                        n(a.1),
                        n(w),
                        n(h)
                    )
                } else {
                    format!(
                        "ellipse:left={}:top={}:rx={}:ry={}",
                        n(a.0),
                        n(a.1),
                        n(w / 2.0),
                        n(h / 2.0)
                    )
                }
            }
            _ => return String::new(),
        };
        let turned = match self.turned {
            0.0 => String::new(),
            t => format!(":angle={}", n(t)),
        };
        let all = if all { ":oi=1" } else { "" };
        format!(
            "{{{{c{}::image-occlusion:{shape}{turned}{all}}}}}<br>",
            self.number
        )
    }
}

impl Drawing {
    /// `field`: empty for a new picture. `wide`: its width by its height.
    pub fn new(field: &str, wide: f32) -> Self {
        let mut covers = vec![];
        let (mut kept, mut all) = (String::new(), None);
        for (nums, of) in cloze::masks(field) {
            match occlusion::cover(&of) {
                Some((form, points, turned, oi)) if nums.len() == 1 && nums[0] > 0 => {
                    all = Some(all.unwrap_or(false) || oi);
                    covers.push(Cover {
                        number: nums[0],
                        form,
                        points,
                        turned,
                    });
                }
                _ => {
                    let nums: Vec<_> = nums.iter().map(u32::to_string).collect();
                    kept += &format!("{{{{c{}::{}{of}}}}}<br>", nums.join(","), occlusion::MARK);
                }
            }
        }
        let tool = if covers.is_empty() {
            Tool::Rect
        } else {
            Tool::Select
        };
        Self {
            wide: if wide.is_finite() && wide > 0.0 {
                wide
            } else {
                1.0
            },
            all: all.unwrap_or(true),
            tool,
            taken: covers.iter().map(|c| c.number).collect(),
            sheet: Sheet {
                covers,
                selected: None,
            },
            corners: vec![],
            doing: None,
            before: None,
            past: vec![],
            future: vec![],
            kept,
        }
    }

    /// Something is being drawn or moved.
    pub fn busy(&self) -> bool {
        self.doing.is_some()
    }

    pub fn wide(&self) -> f32 {
        self.wide
    }

    pub fn view(&self) -> View {
        let covers = self.sheet.covers.clone();
        let mut numbers: Vec<u32> = covers.iter().map(|c| c.number).collect();
        numbers.sort_unstable();
        numbers.dedup();
        View {
            tool: self.tool,
            outlines: covers.iter().map(|c| c.outline(self.wide)).collect(),
            selected: self.sheet.selected,
            handles: self
                .sheet
                .selected
                .map_or(vec![], |i| self.handles(&covers[i])),
            corners: self.corners.clone(),
            undo: !self.past.is_empty() || !self.corners.is_empty(),
            redo: !self.future.is_empty(),
            cards: numbers.len(),
            covers,
        }
    }

    /// For the note.
    pub fn field(&self) -> String {
        let covers = self.sheet.covers.iter().map(|c| c.write(self.all));
        covers.collect::<String>() + &self.kept
    }

    pub fn choose(&mut self, tool: Tool) {
        self.release();
        self.corners.clear();
        self.tool = tool;
    }

    fn handles(&self, c: &Cover) -> Vec<Point> {
        match c.form {
            Form::Polygon => c.points.clone(),
            // Turned ones only move.
            _ if c.turned != 0.0 => vec![],
            _ => {
                let (a, b) = (c.points[0], c.points[1]);
                vec![a, (b.0, a.1), b, (a.0, b.1)]
            }
        }
    }

    /// In heights of the picture.
    fn far(&self, a: Point, b: Point) -> f32 {
        ((a.0 - b.0) * self.wide).hypot(a.1 - b.1)
    }

    fn hit(&self, at: Point, near: f32) -> Option<usize> {
        let covers = &self.sheet.covers;
        let on = |c: &Cover| inside(at, &c.outline(self.wide));
        // The upper one first, then one that is just missed: they are small.
        covers.iter().rposition(on).or_else(|| {
            let close = |c: &Cover| {
                let o = c.outline(self.wide);
                let of = |f: fn(f32, f32) -> f32, v: fn(&Point) -> f32| {
                    o.iter().map(v).reduce(f).unwrap_or(0.0)
                };
                let x = at.0.clamp(of(f32::min, |p| p.0), of(f32::max, |p| p.0));
                let y = at.1.clamp(of(f32::min, |p| p.1), of(f32::max, |p| p.1));
                self.far(at, (x, y)) < near / 2.0
            };
            covers.iter().rposition(close)
        })
    }

    /// `near`: how far off a finger may be, as part of the picture's height.
    pub fn press(&mut self, x: f32, y: f32, near: f32) {
        self.release();
        let at = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        if self.tool == Tool::Polygon {
            if self.corners.len() > 2 && self.far(at, self.corners[0]) < near {
                self.close();
            } else if self
                .corners
                .last()
                .is_none_or(|l| self.far(at, *l) > near / 3.0)
            {
                self.sheet.selected = None;
                self.corners.push(at);
            }
            return;
        }
        self.before = Some(self.sheet.clone());
        if let Some(i) = self.sheet.selected {
            let c = &self.sheet.covers[i];
            let handles = self.handles(c);
            let of = |i: &usize| self.far(at, handles[*i]);
            let taken = (0..handles.len()).min_by(|a, b| of(a).total_cmp(&of(b)));
            if let Some(h) = taken.filter(|h| of(h) < near) {
                self.doing = Some(match c.form {
                    Form::Polygon => Doing::Corner(h),
                    _ => Doing::Size(handles[(h + 2) % 4]),
                });
                return;
            }
            if inside(at, &c.outline(self.wide)) {
                let was = c.points.clone();
                self.doing = Some(Doing::Move { at, was });
                return;
            }
        }
        if self.tool == Tool::Select {
            self.sheet.selected = self.hit(at, near);
            if let Some(i) = self.sheet.selected {
                let was = self.sheet.covers[i].points.clone();
                self.doing = Some(Doing::Move { at, was });
            }
            return;
        }
        self.doing = Some(Doing::Draw(at));
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        let at = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        let Some(doing) = &self.doing else {
            return;
        };
        if let Doing::Draw(from) = *doing {
            let points = boxed(from, at);
            if self.far(from, at) < SMALLEST {
                return;
            }
            let form = if self.tool == Tool::Ellipse {
                Form::Ellipse
            } else {
                Form::Rect
            };
            let number = self.next_number();
            self.sheet.covers.push(Cover {
                number,
                form,
                points,
                turned: 0.0,
            });
            self.sheet.selected = Some(self.sheet.covers.len() - 1);
            self.doing = Some(Doing::Size(from));
            return;
        }
        let Some(c) = self.sheet.selected.map(|i| &mut self.sheet.covers[i]) else {
            return;
        };
        match doing {
            Doing::Draw(_) => {}
            Doing::Size(from) => c.points = boxed(*from, at),
            Doing::Corner(i) => c.points[*i] = at,
            Doing::Move { at: from, was } => {
                // It stays on the picture.
                let of = |v: fn(&Point) -> f32| {
                    let each = was.iter().map(v);
                    (
                        each.clone().fold(f32::MAX, f32::min),
                        each.fold(f32::MIN, f32::max),
                    )
                };
                let (x, y) = (of(|p| p.0), of(|p| p.1));
                let by = |d: f32, (low, high): Point| d.max(-low).min((1.0 - high).max(-low));
                let (dx, dy) = (by(at.0 - from.0, x), by(at.1 - from.1, y));
                c.points = was.iter().map(|p| (p.0 + dx, p.1 + dy)).collect();
            }
        }
    }

    pub fn release(&mut self) {
        let doing = self.doing.take();
        let Some(before) = self.before.take() else {
            return;
        };
        // Pressed without drawing: something else is chosen.
        if matches!(doing, Some(Doing::Draw(_))) {
            let Some(Doing::Draw(at)) = doing else { return };
            self.sheet.selected = self.hit(at, 0.0);
        }
        // Too small to see.
        if let Some(i) = self.sheet.selected
            && self.sheet.covers.len() > before.covers.len()
        {
            let p = &self.sheet.covers[i].points;
            if (p[1].0 - p[0].0) < SMALLEST || (p[1].1 - p[0].1) < SMALLEST {
                self.sheet = before;
                return;
            }
        }
        self.did(before);
    }

    fn did(&mut self, before: Sheet) {
        if before.covers != self.sheet.covers {
            self.past.push(before);
            self.future.clear();
        }
    }

    /// The first one that no cover has and no card had.
    fn next_number(&self) -> u32 {
        let used = |n: &u32| {
            self.sheet.covers.iter().any(|c| c.number == *n)
                || self.taken.contains(n) && !self.taken.is_empty()
        };
        (1..).find(|n| !used(n)).unwrap_or(1)
    }

    /// Ends a polygon: Enter, a double click, or its first corner again.
    pub fn close(&mut self) {
        let points = std::mem::take(&mut self.corners);
        if points.len() < 3 {
            return;
        }
        let before = self.sheet.clone();
        let number = self.next_number();
        self.sheet.covers.push(Cover {
            number,
            form: Form::Polygon,
            points,
            turned: 0.0,
        });
        self.sheet.selected = Some(self.sheet.covers.len() - 1);
        self.did(before);
    }

    /// Escape: first the open polygon goes, then what is selected. Whether
    /// there was something.
    pub fn leave(&mut self) -> bool {
        if let Some(before) = self.before.take() {
            (self.sheet, self.doing) = (before, None);
            return true;
        }
        if !self.corners.is_empty() {
            self.corners.clear();
            return true;
        }
        self.sheet.selected.take().is_some()
    }

    /// Deletes the selected one. Numbers without a card close up.
    pub fn delete(&mut self) {
        self.release();
        if self.corners.pop().is_some() {
            return;
        }
        let Some(i) = self.sheet.selected else {
            return;
        };
        let before = self.sheet.clone();
        self.sheet.selected = None;
        let gone = self.sheet.covers.remove(i).number;
        let still = self.sheet.covers.iter().any(|c| c.number == gone);
        if !still && !self.taken.contains(&gone) {
            for c in &mut self.sheet.covers {
                if c.number > gone && !self.taken.contains(&c.number) {
                    c.number -= 1;
                }
            }
        }
        self.did(before);
    }

    pub fn select(&mut self, cover: Option<usize>) {
        self.release();
        self.sheet.selected = cover.filter(|&i| i < self.sheet.covers.len());
    }

    /// Moves the selected one a little, with the arrow keys.
    pub fn nudge(&mut self, dx: f32, dy: f32) {
        self.release();
        let Some(i) = self.sheet.selected.filter(|&i| i < self.sheet.covers.len()) else {
            return;
        };
        self.before = Some(self.sheet.clone());
        let was = self.sheet.covers[i].points.clone();
        self.doing = Some(Doing::Move {
            at: (0.5, 0.5),
            was,
        });
        self.drag(0.5 + dx, 0.5 + dy);
        self.release();
    }

    pub fn undo(&mut self) {
        self.release();
        if self.corners.pop().is_some() {
            return;
        }
        if let Some(past) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.sheet, past));
            self.sheet.selected = None;
        }
    }

    pub fn redo(&mut self) {
        self.release();
        if let Some(next) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.sheet, next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(d: &mut Drawing, a: Point, b: Point) {
        d.press(a.0, a.1, 0.03);
        d.drag((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        d.drag(b.0, b.1);
        d.release();
    }

    #[test]
    fn covers_are_drawn_moved_and_taken_back() {
        let mut d = Drawing::new("", 1.6);
        draw(&mut d, (0.1, 0.1), (0.3, 0.2));
        d.choose(Tool::Ellipse);
        draw(&mut d, (0.8, 0.8), (0.6, 0.6));
        d.choose(Tool::Polygon);
        for p in [(0.4, 0.4), (0.5, 0.4), (0.5, 0.5), (0.4, 0.401)] {
            d.press(p.0, p.1, 0.03);
            d.release();
        }
        let v = d.view();
        assert_eq!((v.covers.len(), v.cards, v.selected), (3, 3, Some(2)));
        let field = "{{c1::image-occlusion:rect:left=0.1:top=0.1:width=0.2:height=0.1:oi=1}}<br>\
            {{c2::image-occlusion:ellipse:left=0.6:top=0.6:rx=0.1:ry=0.1:oi=1}}<br>\
            {{c3::image-occlusion:polygon:points=0.4,0.4 0.5,0.4 0.5,0.5:oi=1}}<br>";
        assert_eq!(d.field(), field);
        // Read again it is the same.
        assert_eq!(Drawing::new(field, 1.6).field(), field);

        // Moved, but not out of the picture.
        d.choose(Tool::Select);
        draw(&mut d, (0.2, 0.15), (0.0, 0.0));
        assert_eq!(d.view().covers[0].points[0], (0.0, 0.0));
        // By a corner, over the other one.
        let corner = d.view().handles[2];
        draw(&mut d, corner, (0.4, 0.4));
        assert_eq!(d.view().covers[0].points, [(0.0, 0.0), (0.4, 0.4)]);
        d.undo();
        d.undo();
        assert_eq!(d.field(), field);
        d.redo();
        assert_eq!(d.view().covers[0].points[0], (0.0, 0.0));
        d.undo();
        // Numbers close up where no card has them.
        d.select(Some(0));
        d.delete();
        let numbers: Vec<u32> = d.view().covers.iter().map(|c| c.number).collect();
        assert_eq!(numbers, [1, 2]);
    }

    #[test]
    fn numbers_with_cards_stay() {
        let field = "{{c1::image-occlusion:rect:left=.1:top=.1:width=.2:height=.1}}<br>\
            {{c2::image-occlusion:rect:left=.5:top=.5:width=.2:height=.1:angle=20}}<br>\
            {{c0::image-occlusion:text:left=.2:top=.1:text=ab\\:c:fs=.06}}<br>";
        let mut d = Drawing::new(field, 1.0);
        assert!(!d.all);
        d.select(Some(0));
        d.delete();
        d.choose(Tool::Rect);
        draw(&mut d, (0.1, 0.8), (0.2, 0.9));
        let numbers: Vec<u32> = d.view().covers.iter().map(|c| c.number).collect();
        assert_eq!(numbers, [2, 3]);
        assert!(d.field().contains("angle=20}}"));
        assert!(
            d.field()
                .ends_with("{{c0::image-occlusion:text:left=.2:top=.1:text=ab\\:c:fs=.06}}<br>")
        );
    }

    #[test]
    fn a_click_draws_nothing() {
        let mut d = Drawing::new("", 1.0);
        draw(&mut d, (0.1, 0.1), (0.3, 0.3));
        d.press(0.9, 0.9, 0.03);
        d.release();
        draw(&mut d, (0.7, 0.7), (0.702, 0.9));
        assert_eq!(d.view().covers.len(), 1);
        assert_eq!(d.view().selected, None);
        // A click on one selects it, also while drawing.
        d.press(0.2, 0.2, 0.03);
        d.release();
        assert_eq!(d.view().selected, Some(0));
        d.nudge(-0.05, 0.0);
        assert!((d.view().covers[0].points[0].0 - 0.05).abs() < 1e-6);
        assert!(d.leave());
        assert!(!d.leave());
    }
}

//! Text as an OCR engine reports it: lines, and where each character is.

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Page pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn width(&self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.y1 - self.y0).max(0.0)
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    pub fn union(&self, o: &Rect) -> Rect {
        Rect::new(
            self.x0.min(o.x0),
            self.y0.min(o.y0),
            self.x1.max(o.x1),
            self.y1.max(o.y1),
        )
    }

    /// Length the two share across, 0 when apart.
    pub fn overlap_x(&self, o: &Rect) -> f32 {
        (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0)
    }

    /// Length the two share down, 0 when apart.
    pub fn overlap_y(&self, o: &Rect) -> f32 {
        (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn shifted(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
}

/// One character (or a cluster an engine reports as one) of a text.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharBox {
    /// Byte range in the text it belongs to.
    pub start: u32,
    pub end: u32,
    pub rect: Rect,
}

impl CharBox {
    pub fn bytes(&self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// One recognised line: a row of horizontal text or a column of vertical text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    pub rect: Rect,
    pub vertical: bool,
    /// 0 to 1.
    pub score: f32,
    /// In text order. Spaces may have no box.
    pub chars: Vec<CharBox>,
}

impl Line {
    /// Character size: a row's height, a column's width.
    pub fn size(&self) -> f32 {
        if self.vertical {
            self.rect.width()
        } else {
            self.rect.height()
        }
    }

    pub fn shift(&mut self, dx: f32, dy: f32) {
        self.rect = self.rect.shifted(dx, dy);
        for c in &mut self.chars {
            c.rect = c.rect.shifted(dx, dy);
        }
    }
}

//! What a website draws into a canvas itself has no address, and can become
//! something else at any time. This knows it by what it looks like, so that
//! text that was read once is never read again (docs/comics-plan.md §7.3).
//!
//! On a page that scrolls, the page says where its canvases are. They are only
//! looked at again when a click or a key may have changed them. A canvas that
//! stays where it is while its page is dragged says nothing: there every new
//! screen is compared with the ones before.

use crate::panels;
use crate::strip::{Rows, Strips};
use crate::text::Rect;
use crate::web::View;
use std::collections::HashMap;

/// Half the height of the picture that such a page is taken for, in widths: a
/// page that was zoomed comes back a little wider or narrower. It has no end
/// that is known.
const ENDLESS: f32 = 256.0;

/// The name of a canvas with nothing around it that scrolls.
pub fn is_fixed(name: &str) -> bool {
    name.starts_with("*~")
}

/// The panels on the screen, in the page's own pixels. Of a strip only those
/// that are there from end to end. `rgba` is the whole view.
pub fn frames(view: &View, width: u32, height: u32, rgba: &[u8]) -> Vec<Rect> {
    let row = width as usize * 4;
    if rgba.len() != row * height as usize {
        return Vec::new();
    }
    let by = width as f32 / view.width.max(1.0);
    // A long picture comes in slices, and a panel does not end where they do.
    let mut places: Vec<Rect> = view.pictures.iter().map(|p| p.rect).collect();
    places.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut whole: Vec<Rect> = Vec::new();
    for r in places {
        let follows = |w: &&mut Rect| {
            (w.x0 - r.x0).abs() < 2.0 && (w.x1 - r.x1).abs() < 2.0 && (w.y1 - r.y0).abs() < 2.0
        };
        match whole.iter_mut().find(follows) {
            Some(w) => w.y1 = r.y1,
            None => whole.push(r),
        }
    }
    let mut found = Vec::new();
    for r in &whole {
        let end = |v: f32, most: u32| (v * by).round().clamp(0.0, most as f32) as usize;
        let (x0, x1) = (end(r.x0, width), end(r.x1, width));
        let (y0, y1) = (end(r.y0, height), end(r.y1, height));
        if x1 < x0 + 8 || y1 < y0 + 8 {
            continue;
        }
        let part: Vec<u8> = rgba[y0 * row..y1 * row]
            .chunks_exact(row)
            .flat_map(|line| &line[x0 * 4..x1 * 4])
            .copied()
            .collect();
        let (above, below) = (r.y0 < -1.0, r.y1 * by > height as f32 + 1.0);
        let high = (y1 - y0) as f32;
        let near = high * 0.01;
        for f in panels::frames((x1 - x0) as u32, (y1 - y0) as u32, &part) {
            if above && f.y0 <= near || below && f.y1 >= high - near {
                continue;
            }
            let (x, y) = (x0 as f32, y0 as f32);
            found.push(Rect::new(
                (f.x0 + x) / by,
                (f.y0 + y) / by,
                (f.x1 + x) / by,
                (f.y1 + y) / by,
            ));
        }
    }
    found
}

/// `known` at the places that the zoomed page `now` gives for `before`.
fn larger(before: &View, known: &View, now: &View) -> Option<View> {
    let mut now = now.clone();
    for p in &mut now.pictures {
        let at = before.pictures.iter().position(|b| b.name == p.name)?;
        let (from, to) = (before.pictures[at].rect, p.rect);
        let known = known.pictures.get(at)?;
        let by = to.width() / from.width().max(1.0);
        let x = |v: f32| to.x0 + (v - from.x0) * by;
        let y = |v: f32| to.y0 + (v - from.y0) * by;
        let r = known.rect;
        p.rect = Rect::new(x(r.x0), y(r.y0), x(r.x1), y(r.y1));
        p.name.clone_from(&known.name);
    }
    Some(now)
}

fn is_drawn(name: &str) -> bool {
    name.starts_with('*')
}

/// A canvas on a page that scrolls.
#[derive(Clone)]
struct Canvas {
    strip: u32,
    /// Screen pixels.
    width: usize,
    /// The place of its upper edge in the strip.
    zero: i64,
    /// What its text is kept under.
    name: String,
}

#[derive(Default)]
pub struct Drawn {
    strips: Strips,
    canvases: HashMap<String, Canvas>,
    /// What was on a canvas before it was drawn anew, by the strip.
    earlier: HashMap<u32, Canvas>,
    told: View,
    now: View,
    /// What the page said, and what that was, before it was zoomed.
    whole: Option<(View, View)>,
    zoomed: bool,
    fresh: bool,
    asks: bool,
}

impl Drawn {
    /// The view with the names that text is kept under.
    pub fn told(&mut self, view: &View) -> View {
        let mut told = view.clone();
        let fresh = std::mem::take(&mut told.fresh);
        let whole = self.whole.as_ref().filter(|_| told.is_zoomed());
        if let Some(now) = whole.and_then(|(before, known)| larger(before, known, &told)) {
            // The same pages, only larger.
            (self.fresh, self.asks, self.zoomed) = (false, false, true);
            (self.told, self.now) = (told, now.clone());
            return now;
        }
        self.zoomed = false;
        let mut names = told.pictures.iter().map(|p| &p.name);
        let fresh = fresh && names.any(|n| is_drawn(n));
        if self.told == told {
            self.fresh |= fresh;
            self.asks |= fresh;
        } else {
            self.whole = None;
            self.fresh = fresh;
            self.asks = fresh || told.pictures.iter().any(|p| is_fixed(&p.name));
            self.now = told.clone();
            for p in &mut self.now.pictures {
                if let Some(canvas) = self.canvases.get(&p.name) {
                    p.name.clone_from(&canvas.name);
                }
            }
            self.told = told;
        }
        self.now.clone()
    }

    /// Whether the screen has to be looked at before it is known what is on it.
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// Whether a canvas is on the screen: every picture that is taken of it
    /// should be looked at.
    pub fn any(&self) -> bool {
        self.told.pictures.iter().any(|p| is_drawn(&p.name))
    }

    /// Whether one of them moves without saying so.
    pub fn any_fixed(&self) -> bool {
        self.told.pictures.iter().any(|p| is_fixed(&p.name))
    }

    /// `rgba` is the whole view as it is on the screen.
    pub fn look(&mut self, rgba: &[u8], width: u32, height: u32) -> View {
        if self.zoomed {
            return self.now.clone();
        }
        let fresh = std::mem::take(&mut self.fresh);
        self.asks = false;
        let mut view = self.told.clone();
        let by = width as f32 / view.width.max(1.0);
        let screen = Rect::new(0.0, 0.0, view.width, view.height);
        for p in &mut view.pictures {
            let Some(seen) = p.seen(&screen).filter(|_| is_drawn(&p.name)) else {
                continue;
            };
            let end = |v: f32, most: u32| (v * by).round().clamp(0.0, most as f32) as usize;
            let x = end(seen.x0, width)..end(seen.x1, width);
            let y = end(seen.y0, height)..end(seen.y1, height);
            let (wide, top) = ((p.rect.width() * by).round() as usize, y.start as f32);
            let Some(rows) = Rows::new(rgba, width as usize, x, y) else {
                continue;
            };
            if is_fixed(&p.name) {
                let (strip, place) = self.strips.place(&rows);
                p.name = format!("*~strip/{strip}");
                let zero = (top - place as f32) / by;
                let half = p.rect.width() * ENDLESS;
                p.rect.y0 = zero - half;
                p.rect.y1 = zero + half;
            } else {
                let down = (top - p.rect.y0 * by).round() as i64;
                p.name = self.canvas(&p.name, wide, down, &rows, fresh);
            }
        }
        if self.any_fixed() && !self.told.is_zoomed() {
            self.whole = Some((self.told.clone(), view.clone()));
        }
        self.now = view.clone();
        view
    }

    /// The view as the page told it: where its pictures really end.
    pub fn told_last(&self) -> &View {
        &self.told
    }

    /// How large the pictures could be before their own pixels are as large as
    /// those of the screen, 1 as they are now.
    pub fn sharp_until(&self) -> f32 {
        let view = &self.told;
        let sharp = view.pictures.iter().filter_map(|p| {
            let size = p.name.rsplit('/').next()?;
            let pixels: f32 = size.split_once('x')?.0.parse().ok()?;
            Some(pixels / (p.rect.width() * view.density).max(1.0))
        });
        sharp.fold(0.0, f32::max)
    }

    /// `rows` begin `down` from the upper edge of the canvas.
    fn canvas(&mut self, on: &str, width: usize, down: i64, rows: &Rows, fresh: bool) -> String {
        let known = self.canvases.get(on).cloned();
        let canvas = match known {
            Some(c) if c.width == width => {
                let place = c.zero + down;
                if fresh && self.strips.same(c.strip, place, rows) == Some(false) {
                    self.earlier.insert(c.strip, c);
                    let (strip, place) = self.strips.place(rows);
                    let zero = place - down;
                    let back = self.earlier.get(&strip).cloned();
                    back.filter(|b| b.width == width && (b.zero - zero).abs() <= 3)
                        .unwrap_or_else(|| Canvas {
                            strip,
                            width,
                            zero,
                            name: format!("{on}#{strip}"),
                        })
                } else {
                    self.strips.put(c.strip, place, rows);
                    c
                }
            }
            // New, or of another size now, which its text does not mind.
            other => {
                let strip = self.strips.begin();
                self.strips.put(strip, 0, rows);
                let name = match other {
                    Some(_) if fresh => format!("{on}#{strip}"),
                    Some(c) => c.name,
                    None => on.to_owned(),
                };
                Canvas {
                    strip,
                    width,
                    zero: -down,
                    name,
                }
            }
        };
        let name = canvas.name.clone();
        self.canvases.insert(on.to_owned(), canvas);
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{Message, message};

    const WIDE: usize = 400;

    /// A long page of grey boxes.
    fn page(high: usize, seed: usize) -> Vec<u8> {
        let mut page = vec![255u8; WIDE * high * 4];
        for n in seed..seed + high / 4 {
            let (x, y) = (n * 7919 % (WIDE - 40), n * 104_729 % (high - 24));
            for y in y..y + 6 + n % 17 {
                page[(y * WIDE + x) * 4..(y * WIDE + x + 12 + n % 28) * 4].fill((n % 190) as u8);
            }
        }
        page
    }

    fn view(top: i32, fresh: bool) -> View {
        let sent = format!(
            r#"{{"k":"view","w":400,"h":800,"d":1,"fresh":{fresh},"pics":[["*a/1/400x3000",0,{top},400,3000]]}}"#
        );
        match message(&sent) {
            Some(Message::View(view)) => view,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_zoomed_page_is_the_same_page() {
        let sent = |zoom: f32, x: f32, y: f32| {
            let (w, h) = (400.0 * zoom, 800.0 * zoom);
            let json = format!(
                r#"{{"k":"view","w":400,"h":800,"d":1,"z":{zoom},"fresh":true,"pics":[["*~a/1/400x800",{x},{y},{w},{h}]]}}"#
            );
            match message(&json) {
                Some(Message::View(view)) => view,
                other => panic!("{other:?}"),
            }
        };
        let page = page(800, 0);
        let mut drawn = Drawn::default();
        drawn.told(&sent(1.0, 0.0, 0.0));
        let whole = drawn.look(&page, WIDE as u32, 800);
        let mut texts = crate::web::WebText::default();
        texts.give_up(&whole);
        for (zoom, x, y) in [(2.0, -100.0, -300.0), (3.0, -800.0, 0.0)] {
            let now = drawn.told(&sent(zoom, x, y));
            assert!(!drawn.asks(), "nothing is looked at again");
            let (was, is) = (&whole.pictures[0], &now.pictures[0]);
            assert_eq!(was.name, is.name);
            let place = is.rect.y0 + (0.0 - was.rect.y0) * zoom;
            assert!((is.rect.x0 - x).abs() < 0.1 && (place - y).abs() < 0.1);
            assert_eq!(drawn.look(&page, WIDE as u32, 800), now);
            assert!(texts.parts(&now).is_empty(), "nor read again");
        }
        // Back, it could be another page.
        drawn.told(&sent(1.0005, 0.0, 0.0));
        assert!(drawn.asks());
        let again = drawn.look(&page, WIDE as u32, 800);
        assert_eq!(again.pictures[0].name, whole.pictures[0].name);
        assert!(texts.parts(&again).is_empty());
    }

    #[test]
    fn a_panel_goes_on_in_the_next_slice() {
        let sent = r#"{"k":"view","w":400,"h":800,"d":1,"pics":[["*a/1/400x500",0,-100,400,500],["*a/2/400x600",0,400,400,600]]}"#;
        let Some(Message::View(view)) = message(sent) else {
            panic!()
        };
        // One from 300 to 600, and one that is not there to its end.
        let mut page = vec![255u8; WIDE * 800 * 4];
        for (y, x) in (300..600)
            .chain(700..800)
            .flat_map(|y| (40..360).map(move |x| (y, x)))
        {
            let grey = if (x + y) % 9 < 4 { 40 } else { 150 };
            page[(y * WIDE + x) * 4..][..3].fill(grey);
        }
        let found = frames(&view, WIDE as u32, 800, &page);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((found[0].y0 - 300.0).abs() < 8.0 && (found[0].y1 - 600.0).abs() < 8.0);
    }

    #[test]
    fn a_canvas_is_new_only_when_something_else_is_drawn() {
        let (one, two) = (page(3000, 0), page(3000, 5000));
        let mut drawn = Drawn::default();
        let mut look = |page: &[u8], y: usize, fresh: bool| {
            let told = drawn.told(&view(-(y as i32), fresh));
            assert_eq!(drawn.asks(), fresh);
            assert!(drawn.any() && !drawn.any_fixed());
            let screen = &page[y * WIDE * 4..(y + 800) * WIDE * 4];
            let now = drawn.look(screen, WIDE as u32, 800);
            (told.pictures[0].name.clone(), now.pictures[0].name.clone())
        };
        let first = look(&one, 100, false).1;
        for (y, fresh) in [
            (100, true),
            (600, false),
            (600, true),
            (2200, true),
            (100, true),
        ] {
            assert_eq!(look(&one, y, fresh), (first.clone(), first.clone()), "{y}");
        }
        // Another page is drawn on it, then the first again.
        let second = look(&two, 100, true).1;
        assert_ne!(second, first);
        assert_eq!(look(&two, 400, false).0, second);
        assert_eq!(look(&one, 100, true).1, first);
    }
}

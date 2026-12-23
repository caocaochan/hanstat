//! How pages are laid out on a screen: pairs, zoom, long strips, and which
//! pages to have ready.

use crate::text::Rect;
use std::ops::Range;

/// Width and height of a page's picture, when known.
pub type Size = Option<(u32, u32)>;

/// Shape of a page nobody has looked at yet.
const PAPER: (u32, u32) = (2, 3);

fn wide(size: Size) -> bool {
    size.is_some_and(|(w, h)| w > h)
}

/// The pages shown together. A spread has the cover alone, unless `shift`
/// pairs it with the first page, and double pages alone; pairs start again
/// after one, as in print.
pub fn groups(sizes: &[Size], spread: bool, shift: bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut alone = !shift;
    while at < sizes.len() {
        let pair = spread
            && !alone
            && !wide(sizes[at])
            && sizes.get(at + 1).is_some_and(|&next| !wide(next));
        let end = at + if pair { 2 } else { 1 };
        out.push(at..end);
        at = end;
        alone = false;
    }
    out
}

/// The group a page is in.
pub fn group_of(groups: &[Range<usize>], page: usize) -> usize {
    groups
        .partition_point(|g| g.end <= page)
        .min(groups.len().saturating_sub(1))
}

/// Which pages to have ready, most urgent first: those `shown`, then `ahead`
/// more the way the reader is going, then `behind`.
pub fn around(
    count: usize,
    shown: Range<usize>,
    ahead: usize,
    behind: usize,
    back: bool,
) -> Vec<usize> {
    let later = |n: usize| (shown.end..count).take(n);
    let earlier = |n: usize| (0..shown.start).rev().take(n);
    let mut out: Vec<usize> = shown.clone().collect();
    if back {
        out.extend(earlier(ahead).chain(later(behind)));
    } else {
        out.extend(later(ahead).chain(earlier(behind)));
    }
    out
}

/// Pages side by side at one height. Returns the size of the whole and where
/// each page is in it, in picture pixels.
pub fn side_by_side(sizes: &[(u32, u32)], right_to_left: bool) -> ((f32, f32), Vec<Rect>) {
    let height = sizes.iter().map(|s| s.1).max().unwrap_or(0) as f32;
    let widths: Vec<f32> = sizes
        .iter()
        .map(|&(w, h)| w as f32 * height / (h.max(1) as f32))
        .collect();
    let whole: f32 = widths.iter().sum();
    let mut left = 0.0;
    let places = widths
        .iter()
        .map(|w| {
            let x = if right_to_left {
                whole - left - w
            } else {
                left
            };
            left += w;
            Rect::new(x, 0.0, x + w, height)
        })
        .collect();
    ((whole, height), places)
}

/// How large pages are shown before the reader zooms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Page,
    Width,
    Height,
    Original,
}

impl Fit {
    pub const ALL: [Self; 4] = [Self::Page, Self::Width, Self::Height, Self::Original];

    pub fn tag(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Width => "width",
            Self::Height => "height",
            Self::Original => "original",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|f| f.tag() == tag)
            .unwrap_or_default()
    }
}

/// Where a picture is on the screen: `screen = picture * scale + (x, y)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

type Area = (f32, f32);

impl View {
    /// `pixel` is one picture pixel's size on the screen for
    /// [`Fit::Original`]. Reading starts at the top, on the side `right_to_left`
    /// says.
    pub fn fitted(fit: Fit, content: Area, screen: Area, pixel: f32, right_to_left: bool) -> Self {
        let across = screen.0 / content.0.max(1.0);
        let down = screen.1 / content.1.max(1.0);
        let scale = match fit {
            Fit::Page => across.min(down),
            Fit::Width => across,
            Fit::Height => down,
            Fit::Original => pixel,
        };
        let x = if right_to_left { f32::MIN } else { 0.0 };
        Self { scale, x, y: 0.0 }.settled(content, screen)
    }

    /// Centred where the picture is smaller than the screen; else without a
    /// gap at its edges.
    pub fn settled(self, content: Area, screen: Area) -> Self {
        let axis = |at: f32, content: f32, screen: f32| {
            let free = screen - content * self.scale;
            if free >= 0.0 {
                free / 2.0
            } else {
                at.clamp(free, 0.0)
            }
        };
        Self {
            scale: self.scale,
            x: axis(self.x, content.0, screen.0),
            y: axis(self.y, content.1, screen.1),
        }
    }

    /// Zoomed to `scale`; what is at `at` on the screen stays there.
    pub fn zoomed(self, content: Area, screen: Area, at: Area, scale: f32) -> Self {
        let by = scale / self.scale;
        Self {
            scale,
            x: at.0 - (at.0 - self.x) * by,
            y: at.1 - (at.1 - self.y) * by,
        }
        .settled(content, screen)
    }

    /// `part` of the picture as large as the screen allows, with a little
    /// room around it, but no larger than `most`.
    pub fn on(part: Rect, content: Area, screen: Area, most: f32) -> Self {
        let scale = (screen.0 / part.width().max(f32::MIN_POSITIVE))
            .min(screen.1 / part.height().max(f32::MIN_POSITIVE))
            * 0.98;
        let scale = scale.min(most);
        Self {
            scale,
            x: screen.0 / 2.0 - (part.x0 + part.x1) / 2.0 * scale,
            y: screen.1 / 2.0 - (part.y0 + part.y1) / 2.0 * scale,
        }
        .settled(content, screen)
    }

    /// On the way from here to `to`, 0 to 1, growing evenly.
    pub fn towards(self, to: Self, way: f32) -> Self {
        let scale = self.scale * (to.scale / self.scale).powf(way);
        let grown = to.scale - self.scale;
        let moved = if grown.abs() > self.scale * 0.001 {
            (scale - self.scale) / grown
        } else {
            way
        };
        Self {
            scale,
            x: self.x + (to.x - self.x) * moved,
            y: self.y + (to.y - self.y) * moved,
        }
    }

    pub fn moved(self, content: Area, screen: Area, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
        .settled(content, screen)
    }
}

/// A long strip: every page as wide as the column, one under the other.
/// Heights are in column widths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    /// Where each page starts, and the end of the last one.
    tops: Vec<f64>,
}

impl Strip {
    /// A page of unknown size counts as high as the middle one of the others.
    pub fn new(sizes: &[Size]) -> Self {
        let ratio = |(w, h): (u32, u32)| f64::from(h) / f64::from(w.max(1));
        let mut known: Vec<f64> = sizes.iter().flatten().map(|&s| ratio(s)).collect();
        known.sort_by(f64::total_cmp);
        let usual = known
            .get(known.len() / 2)
            .copied()
            .unwrap_or_else(|| ratio(PAPER));
        let mut tops = vec![0.0];
        for size in sizes {
            tops.push(tops[tops.len() - 1] + size.map_or(usual, ratio));
        }
        Self { tops }
    }

    pub fn height(&self) -> f64 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    pub fn top(&self, page: usize) -> f64 {
        self.tops
            .get(page)
            .copied()
            .unwrap_or_else(|| self.height())
    }

    /// The page at a height, and how far down it that is, 0 to 1.
    pub fn place(&self, y: f64) -> (usize, f32) {
        let last = self.tops.len().saturating_sub(2);
        let page = self
            .tops
            .partition_point(|&t| t <= y)
            .saturating_sub(1)
            .min(last);
        let height = self.top(page + 1) - self.top(page);
        let down = if height > 0.0 {
            ((y - self.top(page)) / height).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (page, down as f32)
    }

    /// The height of a place from [`Self::place`].
    pub fn at(&self, page: usize, offset: f32) -> f64 {
        let (top, end) = (self.top(page), self.top(page + 1));
        top + (end - top) * f64::from(offset)
    }

    /// The pages with a part between two heights.
    pub fn between(&self, from: f64, to: f64) -> Range<usize> {
        if self.tops.len() < 2 {
            return 0..0;
        }
        self.place(from).0..self.place(to.max(from)).0 + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALL: Size = Some((2, 3));
    const WIDE: Size = Some((4, 3));

    #[test]
    fn pairs_leave_covers_and_double_pages_alone() {
        let sizes = [TALL, TALL, None, TALL, WIDE, TALL, TALL, TALL];
        assert_eq!(groups(&sizes, false, false).len(), 8);
        assert_eq!(
            groups(&sizes, true, false),
            [0..1, 1..3, 3..4, 4..5, 5..7, 7..8]
        );
        assert_eq!(groups(&sizes, true, true), [0..2, 2..4, 4..5, 5..7, 7..8]);
        assert_eq!(groups(&[WIDE, TALL, TALL], true, false), [0..1, 1..3]);
        assert!(groups(&[], true, false).is_empty());
        let pairs = groups(&sizes, true, false);
        assert_eq!(
            [0, 2, 6, 7, 99].map(|p| group_of(&pairs, p)),
            [0, 1, 4, 5, 5]
        );
    }

    #[test]
    fn pages_ahead_come_before_pages_behind() {
        assert_eq!(around(10, 4..6, 2, 1, false), [4, 5, 6, 7, 3]);
        assert_eq!(around(10, 4..6, 2, 1, true), [4, 5, 3, 2, 6]);
        assert_eq!(around(3, 2..3, 2, 1, false), [2, 1]);
    }

    #[test]
    fn a_pair_has_one_height_and_the_first_page_on_its_side() {
        let (whole, places) = side_by_side(&[(100, 200), (50, 100)], true);
        assert_eq!(whole, (200.0, 200.0));
        assert_eq!(places[0], Rect::new(100.0, 0.0, 200.0, 200.0));
        assert_eq!(places[1], Rect::new(0.0, 0.0, 100.0, 200.0));
    }

    #[test]
    fn zoom_stays_at_the_pointer_and_edges_leave_no_gap() {
        let (content, screen) = ((100.0, 200.0), (400.0, 400.0));
        let page = View::fitted(Fit::Page, content, screen, 1.0, false);
        assert_eq!(
            page,
            View {
                scale: 2.0,
                x: 100.0,
                y: 0.0
            }
        );
        let near = page.zoomed(content, screen, (200.0, 200.0), 8.0);
        assert_eq!(
            near,
            View {
                scale: 8.0,
                x: -200.0,
                y: -600.0
            }
        );
        assert_eq!(near.moved(content, screen, 999.0, -9999.0).x, 0.0);
        assert_eq!(near.moved(content, screen, 0.0, -9999.0).y, -1200.0);
        let right = View::fitted(Fit::Height, (400.0, 200.0), screen, 1.0, true);
        assert_eq!(right.x, -400.0);
        assert_eq!(
            View::fitted(Fit::Original, content, screen, 0.5, false).scale,
            0.5
        );
    }

    #[test]
    fn a_panel_fills_the_screen_and_the_way_there_is_straight() {
        let (content, screen) = ((1000.0, 1500.0), (800.0, 600.0));
        let page = View::fitted(Fit::Page, content, screen, 1.0, false);
        let part = Rect::new(500.0, 700.0, 900.0, 1100.0);
        let near = View::on(part, content, screen, 9.0);
        assert_eq!(near.scale, 600.0 / 400.0 * 0.98);
        let middle = 700.0 * near.scale + near.x;
        assert!((middle - 400.0).abs() < 0.01, "{middle}");
        assert_eq!(View::on(part, content, screen, 1.2).scale, 1.2);
        // At the page's corner nothing beside the page shows.
        let corner = View::on(Rect::new(0.0, 0.0, 400.0, 400.0), content, screen, 9.0);
        assert_eq!((corner.x, corner.y), (0.0, 0.0));
        assert_eq!(page.towards(near, 0.0), page);
        let end = page.towards(near, 1.0);
        assert!((end.scale - near.scale).abs() < 1e-3 && (end.x - near.x).abs() < 0.1);
        // One point of the page stays where it is all the way.
        let still = (near.x - page.x) / (page.scale - near.scale);
        let half = page.towards(near, 0.5);
        let at = |v: View| still * v.scale + v.x;
        assert!((at(half) - at(page)).abs() < 0.1 && (at(near) - at(page)).abs() < 0.1);
    }

    #[test]
    fn a_strip_knows_its_places() {
        let strip = Strip::new(&[Some((100, 200)), None, Some((100, 400))]);
        // The unknown one counts as 4 high.
        assert_eq!(strip.height(), 10.0);
        assert_eq!(strip.place(1.0), (0, 0.5));
        assert_eq!(strip.place(2.0), (1, 0.0));
        assert_eq!(strip.place(99.0), (2, 1.0));
        assert_eq!(strip.at(1, 0.5), 4.0);
        assert_eq!(strip.between(1.0, 2.5), 0..2);
        assert_eq!(Strip::new(&[]).between(0.0, 1.0), 0..0);
    }
}

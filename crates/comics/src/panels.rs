//! The panels of a page, in reading order, found by the gutters between
//! them: full rows, then full columns, of the paper's own white or black.
//! Slanted or overlapping panels stay together as one: that is enough to put
//! bubbles in order. [`frames`] parts those too, to zoom in on one.

use crate::bubbles::Direction;
use crate::text::Rect;
use std::ops::Range;

/// A gutter's pixels may differ this much from white or black.
const TOLERANCE: u8 = 24;
/// Share of a gutter that must be blank: dust and a balloon's outline
/// crossing it are allowed.
const BLANK: f32 = 0.985;
/// A panel's smallest side, and a gutter's width, as shares of the page's
/// shorter side.
const MIN_SIDE: f32 = 0.06;
const MIN_GUTTER: f32 = 0.004;
/// The shorter side is looked at in about this many steps.
const STEPS: u32 = 500;

/// The same for [`frames`], which must not miss a thin border.
const FRAME_STEPS: u32 = 750;
const FRAME_CELLS: f64 = 1_000_000.0;
/// Panels that share more than this of the smaller one are one.
const SHARED: f32 = 0.5;
/// Pieces that fill less than this of the space around them are not panels
/// but what is drawn in one without a border.
const FILLED: f32 = 0.5;
/// Scraps fill less of their boxes than panels: dark clothes on dark paper.
const SOLID: f32 = 0.65;
/// Nothing is drawn where this much has one colour.
const PLAIN: f32 = 0.998;
/// So much of a gutter is still paper when balloons lie across it.
const OPEN: f32 = 0.6;
/// And so much of the lines beside it is a panel's edge, or it is only a
/// blank part of a picture.
const EDGE: f32 = 0.8;
/// A panel's smallest part of the page: letters and marks are not panels.
const SMALLEST: f32 = 0.015;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

struct Blank {
    width: usize,
    height: usize,
    cells: Vec<bool>,
}

/// `rgb`: three bytes a pixel, row by row. Empty for a picture of the wrong
/// length.
pub fn panels(width: u32, height: u32, rgb: &[u8], direction: Direction) -> Vec<Rect> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(rgb.len()) {
        return Vec::new();
    }
    let step = (width.min(height) / STEPS).max(1) as usize;
    let of_paper = |dark: bool| {
        let (width, height) = (w.div_ceil(step), h.div_ceil(step));
        let mut cells = Vec::with_capacity(width * height);
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                let at = (y * w + x) * 3;
                cells.push(rgb[at..at + 3].iter().all(|&v| {
                    if dark {
                        v <= TOLERANCE
                    } else {
                        v >= 255 - TOLERANCE
                    }
                }));
            }
        }
        Blank {
            width,
            height,
            cells,
        }
    };
    let find = |dark: bool| {
        let paper = of_paper(dark);
        let mut found = Vec::new();
        let whole = Area {
            x0: 0,
            y0: 0,
            x1: paper.width,
            y1: paper.height,
        };
        paper.cut(whole, direction, &mut found);
        found
    };
    // The paper is whichever colour has the gutters.
    let (white, black) = (find(false), find(true));
    let found = if black.len() > white.len() {
        black
    } else {
        white
    };
    let edge = |v: usize, end: u32| ((v * step) as f32).min(end as f32);
    found
        .iter()
        .map(|a| {
            Rect::new(
                edge(a.x0, width),
                edge(a.y0, height),
                edge(a.x1, width),
                edge(a.y1, height),
            )
        })
        .collect()
}

/// The panels themselves, without the paper around them: whatever the paper
/// does not reach from its edges, so gutters may slant. `rgba`: a page as
/// [`crate::picture::on_white`] leaves it.
pub fn frames(width: u32, height: u32, rgba: &[u8]) -> Vec<Rect> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
        return Vec::new();
    }
    let step = f64::from(width.min(height) / FRAME_STEPS)
        .max((w as f64 * h as f64 / FRAME_CELLS).sqrt().floor())
        .max(1.0) as usize;
    let (across, down) = (w.div_ceil(step), h.div_ceil(step));
    // Paper only where every pixel is: a thin border holds.
    let (mut white, mut black) = (vec![true; across * down], vec![true; across * down]);
    for (y, row) in rgba.chunks_exact(w * 4).enumerate() {
        let first = y / step * across;
        for (x, pixels) in row.chunks(step * 4).enumerate() {
            let (mut low, mut high) = (255, 0);
            for px in pixels.as_chunks::<4>().0 {
                low = low.min(px[0]).min(px[1]).min(px[2]);
                high = high.max(px[0]).max(px[1]).max(px[2]);
            }
            white[first + x] &= low >= 255 - TOLERANCE;
            black[first + x] &= high <= TOLERANCE;
        }
    }
    let whole = Area {
        x0: 0,
        y0: 0,
        x1: across,
        y1: down,
    };
    let plain = [white.clone(), black.clone()];
    // The paper is whichever colour has more panels on it, then whichever is
    // at more of the page's edge.
    let (paper, leaves, ..) = [white, black]
        .into_iter()
        .map(|cells| {
            let paper = Blank {
                width: across,
                height: down,
                cells,
            };
            let mut leaves = Vec::new();
            paper.cut(whole, Direction::LeftToRight, &mut leaves);
            let count: usize = leaves.iter().map(|&l| paper.pieces(l, false).len()).sum();
            let edge = (0..across)
                .flat_map(|x| [x, (down - 1) * across + x])
                .chain((0..down).flat_map(|y| [y * across, (y + 1) * across - 1]))
                .filter(|&i| paper.cells[i])
                .count();
            (paper, leaves, count, edge)
        })
        .max_by_key(|(.., count, edge)| (*count, *edge))
        .expect("two colours");
    let mut found: Vec<Area> = leaves.iter().flat_map(|&l| paper.pieces(l, true)).collect();
    found.retain(|a| {
        plain.iter().all(|cells| {
            let rows = (a.y0..a.y1).map(|y| &cells[y * across + a.x0..y * across + a.x1]);
            let same = rows.flatten().filter(|&&c| c).count();
            (same as f32) < PLAIN * a.size()
        })
    });
    let edge = |v: usize, end: u32| ((v * step) as f32).min(end as f32);
    found
        .iter()
        .map(|a| {
            Rect::new(
                edge(a.x0, width),
                edge(a.y0, height),
                edge(a.x1, width),
                edge(a.y1, height),
            )
        })
        .collect()
}

/// The panel at a point; the smallest where they overlap.
pub fn frame_at(frames: &[Rect], x: f32, y: f32) -> Option<Rect> {
    let size = |r: &Rect| r.width() * r.height();
    frames
        .iter()
        .filter(|r| r.contains(x, y))
        .min_by(|a, b| size(a).total_cmp(&size(b)))
        .copied()
}

impl Area {
    fn size(self) -> f32 {
        (self.x1.saturating_sub(self.x0) * self.y1.saturating_sub(self.y0)) as f32
    }

    fn shared(self, other: Self) -> f32 {
        let both = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        both.size()
    }

    fn with(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// The paper around panels that hang together.
struct Around<'a> {
    outside: &'a [bool],
    width: usize,
    /// A panel's smallest side.
    smallest: usize,
}

impl Around<'_> {
    /// Cells of row (column) `line` of `area` that are not paper: how many,
    /// and from where to where.
    fn drawn(&self, area: Area, rows: bool, line: usize) -> (usize, Range<usize>) {
        let across = if rows {
            area.x0..area.x1
        } else {
            area.y0..area.y1
        };
        let (mut count, mut ends) = (0, across.end..across.start);
        for j in across {
            let at = if rows {
                line * self.width + j
            } else {
                j * self.width + line
            };
            if !self.outside[at] {
                count += 1;
                ends = ends.start.min(j)..j + 1;
            }
        }
        (count, ends)
    }

    /// Parts panels that hang together by a balloon or a figure across their
    /// gutter, or that touch where one is wider than the other.
    fn part(&self, area: Area, out: &mut Vec<Area>) {
        let Some(area) = self.trimmed(area) else {
            return;
        };
        for rows in [true, false] {
            let (from, to) = if rows {
                (area.y0, area.y1)
            } else {
                (area.x0, area.x1)
            };
            let lines: Vec<_> = (from..to).map(|i| self.drawn(area, rows, i)).collect();
            let found = self.gutter(&lines).or_else(|| self.step(&lines));
            if let Some((end, start)) = found {
                let (end, start) = (from + end, from + start);
                let (first, second) = if rows {
                    (Area { y1: end, ..area }, Area { y0: start, ..area })
                } else {
                    (Area { x1: end, ..area }, Area { x0: start, ..area })
                };
                self.part(first, out);
                self.part(second, out);
                return;
            }
        }
        out.push(area);
    }

    /// Without the paper at its sides.
    fn trimmed(&self, area: Area) -> Option<Area> {
        let along = |rows: bool, lines: Range<usize>| {
            let mut drawn = lines.filter(|&i| self.drawn(area, rows, i).0 > 0);
            let first = drawn.next()?;
            Some((first, drawn.next_back().unwrap_or(first) + 1))
        };
        let (y0, y1) = along(true, area.y0..area.y1)?;
        let (x0, x1) = along(false, area.x0..area.x1)?;
        Some(Area { x0, y0, x1, y1 })
    }

    /// Where the first panel ends and the second begins.
    fn gutter(&self, lines: &[(usize, Range<usize>)]) -> Option<(usize, usize)> {
        let room = 2 * self.smallest;
        // The narrower panel beside a gutter says how long it is.
        let edge = |near: Range<usize>| {
            let solid = |(count, ends): &&(usize, Range<usize>)| {
                *count >= room && *count as f32 >= EDGE * ends.len() as f32
            };
            let found = lines[near].iter().filter(solid);
            found.map(|(_, ends)| ends.clone()).max_by_key(Range::len)
        };
        let widest = lines.iter().map(|l| l.1.len()).max()? as f32;
        let mut start = None;
        for (i, (count, _)) in lines.iter().enumerate() {
            if (*count as f32) < (1.0 - OPEN) * widest {
                start.get_or_insert(i);
                continue;
            }
            let Some(gutter) = start.take() else {
                continue;
            };
            // Wider is no gutter but where one panel is narrower.
            if gutter < room || lines.len() - i < room || i - gutter >= self.smallest {
                continue;
            }
            let (Some(above), Some(below)) = (edge(gutter - 3..gutter), edge(i..i + 3)) else {
                continue;
            };
            let long = above.len().min(below.len()) as f32;
            let open = lines[gutter..i].iter().map(|l| l.0).min().unwrap_or(0);
            if open as f32 <= (1.0 - OPEN) * long {
                return Some((gutter, i));
            }
        }
        None
    }

    /// Where the sides of what is drawn both move out, or both in: another
    /// panel, its edge perhaps slanted, without paper between them.
    fn step(&self, lines: &[(usize, Range<usize>)]) -> Option<(usize, usize)> {
        let room = 2 * self.smallest;
        let least = self.smallest / 2;
        // The usual sides, if most lines keep to them.
        let sides = |part: &[(usize, Range<usize>)]| {
            let usual = |side: &dyn Fn(&Range<usize>) -> usize| {
                let mut all: Vec<usize> = part.iter().map(|l| side(&l.1)).collect();
                all.sort_unstable();
                let middle = all[all.len() / 2];
                let near = all
                    .iter()
                    .filter(|&&v| v.abs_diff(middle) <= least / 2)
                    .count();
                (near as f32 >= EDGE * all.len() as f32).then_some(middle)
            };
            Some((usual(&|r| r.start)?, usual(&|r| r.end)?))
        };
        for slant in (0..5).map(|n| n * self.smallest / 2) {
            for i in room..lines.len().saturating_sub(room + slant) {
                let below = i + slant;
                let Some(first) = sides(&lines[i - room..i]) else {
                    continue;
                };
                let Some(second) = sides(&lines[below..below + room]) else {
                    continue;
                };
                let out = first.0 >= second.0 + least && second.1 >= first.1 + least;
                let back = second.0 >= first.0 + least && first.1 >= second.1 + least;
                if out || back {
                    return Some((below, i));
                }
            }
        }
        None
    }
}

impl Blank {
    /// What stands on the paper of `area`.
    /// `apart`: also where a balloon lies across the gutter.
    fn pieces(&self, area: Area, apart: bool) -> Vec<Area> {
        let (w, h) = (area.x1 - area.x0, area.y1 - area.y0);
        let paper = |i: usize| self.cells[(area.y0 + i / w) * self.width + area.x0 + i % w];
        let mut seen = vec![false; w * h];
        let mut stack: Vec<usize> = Vec::new();
        // Everything joined to `stack` for which `same` holds, and its place.
        let fill = |stack: &mut Vec<usize>, seen: &mut [bool], same: &dyn Fn(usize) -> bool| {
            let mut place = Area {
                x0: w,
                y0: h,
                x1: 0,
                y1: 0,
            };
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                place = place.with(Area {
                    x0: x,
                    y0: y,
                    x1: x + 1,
                    y1: y + 1,
                });
                let beside = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then_some(i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then_some(i + w),
                ];
                for n in beside.into_iter().flatten() {
                    if !seen[n] && same(n) {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            place
        };
        let edge = (0..w)
            .flat_map(|x| [x, (h - 1) * w + x])
            .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
        for i in edge {
            if !seen[i] && paper(i) {
                seen[i] = true;
                stack.push(i);
            }
        }
        fill(&mut stack, &mut seen, &paper);
        let outside = seen.clone();
        let smallest = (self.width.min(self.height) as f32 * MIN_SIDE).ceil() as usize;
        let mut found: Vec<Area> = Vec::new();
        for i in 0..w * h {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            stack.push(i);
            let place = fill(&mut stack, &mut seen, &|_| true);
            if place.x1 - place.x0 >= smallest && place.y1 - place.y0 >= smallest {
                found.push(place);
            }
        }
        if apart {
            let around = Around {
                outside: &outside,
                width: w,
                smallest,
            };
            for a in std::mem::take(&mut found) {
                around.part(a, &mut found);
            }
        }
        // A balloon over a border, or a figure that leaves its panel.
        let mut i = 0;
        while i < found.len() {
            let a = found[i];
            let other = (0..found.len())
                .find(|&j| j != i && a.shared(found[j]) > SHARED * a.size().min(found[j].size()));
            if let Some(j) = other {
                found[i] = a.with(found[j]);
                found.swap_remove(j);
                i = 0;
            } else {
                i += 1;
            }
        }
        let size: f32 = found.iter().map(|a| a.size()).sum();
        let drawn = |a: &Area| -> usize {
            let rows = (a.y0..a.y1).map(|y| &outside[y * w + a.x0..y * w + a.x1]);
            rows.flatten().filter(|&&o| !o).count()
        };
        if let Some(all) = found.iter().copied().reduce(Area::with)
            && (size < FILLED * all.size()
                || (found.iter().map(drawn).sum::<usize>() as f32) < SOLID * size)
        {
            found = vec![all];
        }
        let page = (self.width * self.height) as f32;
        found.retain(|a| a.size() >= SMALLEST * page);
        for a in &mut found {
            *a = Area {
                x0: a.x0 + area.x0,
                y0: a.y0 + area.y0,
                x1: a.x1 + area.x0,
                y1: a.y1 + area.y0,
            };
        }
        found
    }

    fn cut(&self, area: Area, direction: Direction, out: &mut Vec<Area>) {
        let rows = self.parts(area, true);
        if rows.len() > 1 {
            for (y0, y1) in rows {
                self.cut(Area { y0, y1, ..area }, direction, out);
            }
            return;
        }
        let mut columns = self.parts(area, false);
        if columns.len() > 1 {
            if direction == Direction::RightToLeft {
                columns.reverse();
            }
            for (x0, x1) in columns {
                self.cut(Area { x0, x1, ..area }, direction, out);
            }
            return;
        }
        out.push(area);
    }

    /// `area` cut in the middle of its gutters; whole when it has none.
    fn parts(&self, area: Area, rows: bool) -> Vec<(usize, usize)> {
        let (from, to, across) = if rows {
            (area.y0, area.y1, area.x0..area.x1)
        } else {
            (area.x0, area.x1, area.y0..area.y1)
        };
        let side = self.width.min(self.height) as f32;
        let smallest = (side * MIN_SIDE).ceil() as usize;
        let gutter = ((side * MIN_GUTTER).ceil() as usize).max(2);
        let needed = (across.len() as f32 * BLANK).ceil() as usize;
        let blank = |i: usize| {
            across
                .clone()
                .filter(|&j| {
                    self.cells[if rows {
                        i * self.width + j
                    } else {
                        j * self.width + i
                    }]
                })
                .count()
                >= needed
        };
        // Runs of rows (columns) with something on them, a gutter apart.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for i in (from..to).filter(|&i| !blank(i)) {
            match runs.last_mut() {
                Some(run) if i < run.1 + gutter => run.1 = i + 1,
                _ => runs.push((i, i + 1)),
            }
        }
        // A strip too thin for a panel (a page number, a caption) belongs to
        // the one before it.
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for run in runs {
            match parts.last_mut() {
                Some(last) if run.1 - run.0 < smallest || last.1 - last.0 < smallest => {
                    last.1 = run.1;
                }
                _ => parts.push(run),
            }
        }
        for i in 1..parts.len() {
            let middle = (parts[i - 1].1 + parts[i].0) / 2;
            parts[i - 1].1 = middle;
            parts[i].0 = middle;
        }
        if let Some(first) = parts.first_mut() {
            first.0 = from;
        }
        if let Some(last) = parts.last_mut() {
            last.1 = to;
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grey boxes on paper of one shade.
    fn page(paper: u8, boxes: &[[usize; 4]]) -> Vec<u8> {
        let mut rgb = vec![paper; 600 * 800 * 3];
        for &[x0, y0, x1, y1] in boxes {
            for y in y0..y1 {
                rgb[(y * 600 + x0) * 3..(y * 600 + x1) * 3].fill(120);
            }
        }
        rgb
    }

    const BOXES: [[usize; 4]; 3] = [
        [20, 20, 580, 380],
        [20, 400, 290, 780],
        [310, 400, 580, 780],
    ];

    #[test]
    fn gutters_of_white_and_black_paper_separate_panels_in_reading_order() {
        for paper in [255, 0] {
            let rgb = page(paper, &BOXES);
            let left = panels(600, 800, &rgb, Direction::LeftToRight);
            assert_eq!(left.len(), 3, "{left:?}");
            assert!(left[0].y1 <= 400.0 && left[1].x1 <= 310.0 && left[2].x0 >= 290.0);
            let right = panels(600, 800, &rgb, Direction::RightToLeft);
            assert_eq!(right, [left[0], left[2], left[1]]);
        }
    }

    fn rgba(rgb: &[u8]) -> Vec<u8> {
        let px = rgb.as_chunks::<3>().0.iter();
        px.flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
    }

    #[test]
    fn frames_have_no_paper_around_them_and_part_at_slanted_gutters() {
        for paper in [255, 0] {
            let found = frames(600, 800, &rgba(&page(paper, &BOXES)));
            assert_eq!(found.len(), 3, "{found:?}");
            assert_eq!(found[0], Rect::new(20.0, 20.0, 580.0, 380.0));
            assert_eq!(frame_at(&found, 400.0, 500.0), Some(found[2]));
            assert_eq!(frame_at(&found, 300.0, 500.0), None);
        }
        // Outlines of white panels, with a gutter that falls 100 pixels.
        let mut slanted = vec![255; 600 * 800 * 3];
        for x in 20..580 {
            let middle = 350 + x / 6;
            for y in [20, middle - 8, middle + 8, 780] {
                slanted[(y * 600 + x) * 3..][..3].fill(0);
            }
            if x == 20 || x == 579 {
                for y in (20..middle - 8).chain(middle + 8..780) {
                    slanted[(y * 600 + x) * 3..][..3].fill(0);
                }
            }
        }
        let found = frames(600, 800, &rgba(&slanted));
        assert_eq!(found.len(), 2, "{found:?}");
        // A balloon across the gutter between two of them.
        let joined = page(255, &[BOXES[0], BOXES[1], BOXES[2], [100, 370, 180, 410]]);
        let parts = frames(600, 800, &rgba(&joined));
        assert_eq!(parts.len(), 3, "{parts:?}");
        // Also where a third panel, from edge to edge, touches the lower one.
        let boxes = [
            [60, 20, 540, 300],
            [60, 320, 540, 600],
            [200, 280, 300, 340],
            [0, 600, 600, 800],
        ];
        let parts = frames(600, 800, &rgba(&page(255, &boxes)));
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(frame_at(&found, 300.0, 100.0), Some(found[0]));
        assert_eq!(frame_at(&found, 300.0, 700.0), Some(found[1]));
        assert!(frames(600, 800, &slanted).is_empty());
    }

    #[test]
    fn a_page_without_gutters_is_one_panel() {
        let whole = [Rect::new(0.0, 0.0, 600.0, 800.0)];
        let full = page(255, &[[0, 0, 600, 800]]);
        assert_eq!(panels(600, 800, &full, Direction::LeftToRight), whole);
        assert!(panels(600, 800, &full[1..], Direction::LeftToRight).is_empty());
    }
}

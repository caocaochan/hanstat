//! Finds again what a website draws into a canvas itself. Such a page tells
//! nobody where it stands: a drag only changes the pixels. Every screen is
//! compared with those seen before, so that its text keeps its place
//! (docs/comics-plan.md §7.3).

use std::ops::Range;

/// Brightness of a row, from left to right.
type Row = [u8; 16];

/// Rows taken together in the first, rough search.
const STEP: usize = 16;

/// Rows remembered in all, 16 bytes each: about 200 screens of a phone.
const MOST: usize = 600_000;

/// What a part of the screen looks like.
pub struct Rows {
    width: u32,
    rows: Vec<Row>,
}

impl Rows {
    /// `x` and `y` in the picture of `width` pixels a row, 4 bytes each.
    pub fn new(rgba: &[u8], width: usize, x: Range<usize>, y: Range<usize>) -> Option<Self> {
        let wide = x.len();
        if wide < 64 || x.end > width || y.is_empty() || rgba.len() < y.end * width * 4 {
            return None;
        }
        let row = |y: usize| {
            let line = &rgba[(y * width + x.start) * 4..(y * width + x.end) * 4];
            std::array::from_fn(|n| {
                let part = &line[wide * n / 16 * 4..wide * (n + 1) / 16 * 4];
                let (mut sum, mut count) = (0u32, 0u32);
                for p in part.as_chunks::<4>().0.iter().step_by(2) {
                    sum +=
                        (u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8;
                    count += 1;
                }
                (sum / count.max(1)) as u8
            })
        };
        Some(Self {
            width: wide as u32,
            rows: y.map(row).collect(),
        })
    }
}

fn rough(rows: &[Row]) -> Vec<Row> {
    let mean = |c: &[Row; STEP]| {
        std::array::from_fn(|n| {
            (c.iter().map(|r| u32::from(r[n])).sum::<u32>() / STEP as u32) as u8
        })
    };
    rows.as_chunks::<STEP>().0.iter().map(mean).collect()
}

fn apart(a: &Row, b: &Row) -> u32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum()
}

struct Strip {
    id: u32,
    width: u32,
    /// The place of the first row; it moves when something above it is seen.
    start: i64,
    rows: Vec<Row>,
    rough: Vec<Row>,
}

/// How well `new` fits when its first row lies on `at` of `old`.
#[derive(Clone, Copy)]
struct Fit {
    at: i64,
    /// Mean difference of brightness, and what it would be against a plain
    /// page of the same colours.
    off: f32,
    detail: f32,
}

impl Fit {
    fn new(old: &[Row], new: &[Row], at: i64, every: usize, least: usize) -> Option<Self> {
        let from = (-at).max(0) as usize;
        let to = (old.len() as i64 - at).clamp(0, new.len() as i64) as usize;
        if to < from + least.max(2) {
            return None;
        }
        let (mut off, mut detail, mut count) = (0, 0, 0);
        let mut sums = [0u32; 16];
        for n in (from..to).step_by(every) {
            for (s, v) in sums.iter_mut().zip(&new[n]) {
                *s += u32::from(*v);
            }
            count += 1;
        }
        let plain: Row = std::array::from_fn(|n| (sums[n] / count) as u8);
        for n in (from..to).step_by(every) {
            off += apart(&new[n], &old[(at + n as i64) as usize]);
            detail += apart(&new[n], &plain);
        }
        let of = |sum: u32| sum as f32 / (count * 16) as f32;
        Some(Self {
            at,
            off: of(off),
            detail: of(detail),
        })
    }

    /// The lower the better. Blank paper fits everywhere and says nothing.
    fn score(&self) -> f32 {
        (self.off + 0.2) / (self.detail + 0.05)
    }
}

impl Strip {
    fn new(id: u32, width: u32) -> Self {
        Self {
            id,
            width,
            start: 0,
            rows: Vec::new(),
            rough: Vec::new(),
        }
    }

    /// The place of the first row of `new`, looked for `within` rows of `self`.
    fn find(&self, new: &Rows, new_rough: &[Row], within: Range<i64>) -> Option<i64> {
        let step = STEP as i64;
        let least = new.rows.len() / 6;
        let mut best: Vec<Fit> = Vec::new();
        for at in within.start.div_euclid(step)..=within.end.div_euclid(step) {
            let Some(fit) = Fit::new(&self.rough, new_rough, at, 1, least / STEP) else {
                continue;
            };
            if best.len() < 6 || best.last().is_some_and(|b| fit.score() < b.score()) {
                let n = best.partition_point(|b| b.score() <= fit.score());
                best.insert(n, fit);
                best.truncate(6);
            }
        }
        let better = |a: &Fit, b: &Fit| a.score().total_cmp(&b.score());
        let near = |at: i64, by: i64, every: usize| {
            (at - by..=at + by)
                .filter_map(|at| Fit::new(&self.rows, &new.rows, at, every, least))
                .min_by(better)
        };
        let found = best
            .iter()
            .filter_map(|b| near(b.at * step, step, 5))
            .min_by(better)?;
        let found = near(found.at, 1, 1)?;
        // Buttons that stay where they are while the page moves cost a little:
        // up to a sixth. Another page comes near to one.
        (found.detail > 2.0 && found.off * 3.0 < found.detail).then_some(found.at)
    }

    /// Takes in what is above and below the rows that are known.
    fn grow(&mut self, new: &[Row], at: i64) {
        let below = self.rows.len() as i64 - at;
        if below < new.len() as i64 {
            self.rows.extend_from_slice(&new[below as usize..]);
        }
        if at < 0 {
            self.rows.splice(0..0, new[..-at as usize].iter().copied());
            self.start += at;
        }
        self.rough = rough(&self.rows);
    }
}

/// Everything seen on a site, as long strips.
#[derive(Default)]
pub struct Strips {
    /// The one on the screen is the last.
    all: Vec<Strip>,
    ids: u32,
    /// Where the last screen was in it.
    last: i64,
}

impl Strips {
    /// A new strip with nothing on it yet.
    pub fn begin(&mut self) -> u32 {
        self.ids += 1;
        self.ids
    }

    /// Whether `new` is what was seen at this place; `None` when nothing was.
    pub fn same(&self, id: u32, place: i64, new: &Rows) -> Option<bool> {
        let strip = self.all.iter().find(|s| s.id == id)?;
        let least = new.rows.len() / 6;
        let fit = Fit::new(&strip.rows, &new.rows, place - strip.start, 1, least)?;
        Some(fit.off < 1.5 || fit.off * 3.0 < fit.detail)
    }

    /// `new` is known to be at this place.
    pub fn put(&mut self, id: u32, place: i64, new: &Rows) {
        let known = self.all.iter().position(|s| s.id == id);
        let mut strip = known.map_or_else(|| Strip::new(id, new.width), |n| self.all.remove(n));
        let at = place - strip.start;
        // Nothing is known of what lies between.
        if at > strip.rows.len() as i64 || at < -(new.rows.len() as i64) {
            strip = Strip::new(id, new.width);
        }
        if strip.rows.is_empty() {
            strip.start = place;
        }
        self.keep(strip, place, new);
    }

    fn keep(&mut self, mut strip: Strip, place: i64, new: &Rows) {
        strip.grow(&new.rows, place - strip.start);
        self.last = place - strip.start;
        self.all.push(strip);
        while self.all.len() > 1 && self.all.iter().map(|s| s.rows.len()).sum::<usize>() > MOST {
            self.all.remove(0);
        }
    }

    /// The number of the strip `new` belongs to, and the place in it of its
    /// first row.
    pub fn place(&mut self, new: &Rows) -> (u32, i64) {
        let new_rough = rough(&new.rows);
        let high = new.rows.len() as i64;
        let near = self.last - 3 * high..self.last + 3 * high;
        let all = |s: &Strip| -high..s.rows.len() as i64;
        let fits = |s: &&Strip| s.width == new.width;
        let found = self
            .all
            .last()
            .filter(fits)
            .and_then(|s| s.find(new, &new_rough, near))
            .map(|at| (self.all.len() - 1, at))
            .or_else(|| {
                let mut strips = self.all.iter().enumerate().rev();
                strips.find_map(|(n, s)| {
                    Some((n, fits(&s).then(|| s.find(new, &new_rough, all(s)))??))
                })
            });
        let (strip, at) = match found {
            Some((n, at)) => (self.all.remove(n), at),
            None => (Strip::new(self.begin(), new.width), 0),
        };
        let (id, place) = (strip.id, strip.start + at);
        self.keep(strip, place, new);
        (id, place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: usize = 320;

    /// A long page: panels with gutters, and text of `seed`.
    fn page(high: usize, seed: u32) -> Vec<u8> {
        let mut random = seed;
        let mut next = move || {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (random >> 16) as usize
        };
        let mut all = vec![255u8; WIDE * high * 4];
        for _ in 0..high / 12 {
            let (x, y) = (next() % (WIDE - 40), next() % (high - 24));
            let (w, h, grey) = (8 + next() % 32, 4 + next() % 20, (next() % 200) as u8);
            for y in y..y + h {
                all[(y * WIDE + x) * 4..(y * WIDE + x + w) * 4].fill(grey);
            }
        }
        all
    }

    fn screen(page: &[u8], y: usize) -> Rows {
        Rows::new(page, WIDE, 0..WIDE, y..y + 600).unwrap()
    }

    #[test]
    fn a_dragged_page_keeps_its_places() {
        let (one, two) = (page(6000, 7), page(1200, 99));
        let mut all = Strips::default();
        let (strip, start) = all.place(&screen(&one, 2000));
        for y in [2000, 2003, 2300, 2771, 3200, 2650, 2150, 1700, 1300] {
            let new = all.place(&screen(&one, y));
            assert_eq!(new, (strip, start + y as i64 - 2000), "{y}");
        }
        // Another page is not taken for it, and both are found again.
        let (other, there) = all.place(&screen(&two, 100));
        assert_ne!(other, strip);
        assert_eq!(all.place(&screen(&one, 3100)), (strip, start + 1100));
        assert_eq!(all.place(&screen(&two, 330)), (other, there + 230));
    }

    #[test]
    fn what_cannot_be_told_apart_is_new() {
        let blank = vec![255u8; WIDE * 1200 * 4];
        let mut all = Strips::default();
        let first = all.place(&screen(&blank, 0)).0;
        assert_ne!(all.place(&screen(&blank, 200)).0, first);
        // Too far: nothing of the last screen is left.
        let one = page(6000, 7);
        let (strip, _) = all.place(&screen(&one, 0));
        assert_ne!(all.place(&screen(&one, 4000)).0, strip);
        assert!(Rows::new(&one, WIDE, 0..WIDE, 5900..6500).is_none());
    }
}

//! Long strips, read in pieces. Engines scale a picture down to a fixed
//! longest side, which would shrink an 800×12000 webtoon until its text is
//! unreadable.

use crate::{Line, Page, Reader};
use hanstat_reading_core::lang::Lang;
use std::ops::Range;

/// Pages up to this many times as high as wide are read whole.
const WHOLE: f32 = 2.2;
/// A tile's height, in widths.
const TILE: f32 = 1.6;
/// How far back from a tile's end an empty row is looked for, in widths.
const SEARCH: f32 = 0.6;
/// What neighbouring tiles share when there is no empty row, in widths.
const OVERLAP: f32 = 0.4;
/// Rows this even are empty: JPEG noise, not lettering.
const EVEN: u8 = 24;

pub(crate) fn read(engine: &mut dyn Reader, page: &Page, lang: Lang) -> Result<Vec<Line>, String> {
    let tiles = plan(page);
    if tiles.len() == 1 {
        return engine.read_tile(page, lang);
    }
    let mut all: Vec<Line> = Vec::new();
    let row = page.width as usize * 3;
    for (n, tile) in tiles.iter().enumerate() {
        let part = Page {
            width: page.width,
            height: tile.end - tile.start,
            rgb: page.rgb[tile.start as usize * row..tile.end as usize * row].to_vec(),
        };
        let mut lines = engine.read_tile(&part, lang)?;
        for l in &mut lines {
            l.shift(0.0, tile.start as f32);
        }
        if n > 0 && tiles[n - 1].end > tile.start {
            merge(&mut all, lines);
        } else {
            all.append(&mut lines);
        }
    }
    Ok(all)
}

fn plan(page: &Page) -> Vec<Range<u32>> {
    let (w, h) = (page.width as f32, page.height);
    if h as f32 <= w * WHOLE {
        return std::iter::once(0..h).collect();
    }
    let step = ((w * TILE) as u32).max(64);
    let mut tiles = Vec::new();
    let mut start = 0;
    loop {
        let end = start + step;
        // A last piece too short to stand alone goes with this one.
        if end + step / 4 >= h {
            tiles.push(start..h);
            return tiles;
        }
        let from = end - (w * SEARCH) as u32;
        if let Some(cut) = (from..end).rev().find(|&y| is_even(page, y)) {
            tiles.push(start..cut);
            start = cut;
        } else {
            tiles.push(start..end);
            start = end - (w * OVERLAP) as u32;
        }
    }
}

fn is_even(page: &Page, y: u32) -> bool {
    let row = page.width as usize * 3;
    let bytes = &page.rgb[y as usize * row..(y as usize + 1) * row];
    let (mut lo, mut hi) = ([255u8; 3], [0u8; 3]);
    for px in bytes.as_chunks::<3>().0 {
        for c in 0..3 {
            lo[c] = lo[c].min(px[c]);
            hi[c] = hi[c].max(px[c]);
        }
    }
    (0..3).all(|c| hi[c] - lo[c] <= EVEN)
}

/// Add an overlapping tile's lines: of two readings of one line, the longer
/// is the one that was not cut.
fn merge(all: &mut Vec<Line>, lines: Vec<Line>) {
    let old = all.len();
    for line in lines {
        let twin = all[..old].iter().position(|o| {
            let shared = o.rect.overlap_x(&line.rect) * o.rect.overlap_y(&line.rect);
            shared > 0.5 * o.rect.area().min(line.rect.area())
        });
        match twin {
            Some(i) if line.chars.len() > all[i].chars.len() => all[i] = line,
            Some(_) => {}
            None => all.push(line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharBox, Rect};

    /// Reports each dark run of rows in the tile as a line as many
    /// characters long as it has rows.
    struct Rows;
    impl Reader for Rows {
        fn read_tile(&mut self, page: &Page, _: Lang) -> Result<Vec<Line>, String> {
            let dark = |y: u32| y < page.height && !is_even(page, y);
            let mut lines = Vec::new();
            let mut y = 0;
            while y < page.height {
                let start = y;
                while dark(y) {
                    y += 1;
                }
                if y > start {
                    let n = y - start;
                    lines.push(Line {
                        text: "字".repeat(n as usize),
                        rect: Rect::new(0.0, start as f32, 50.0, y as f32),
                        vertical: true,
                        score: 1.0,
                        chars: (0..n)
                            .map(|i| CharBox {
                                start: i * 3,
                                end: i * 3 + 3,
                                rect: Rect::new(
                                    0.0,
                                    (start + i) as f32,
                                    50.0,
                                    (start + i + 1) as f32,
                                ),
                            })
                            .collect(),
                    });
                }
                y += 1;
            }
            Ok(lines)
        }
    }

    fn strip(height: u32, dark: &[Range<u32>]) -> Page {
        let mut rgb = vec![255u8; 100 * height as usize * 3];
        for y in dark.iter().cloned().flatten() {
            rgb[y as usize * 300..y as usize * 300 + 150].fill(0);
        }
        Page::new(100, height, rgb).unwrap()
    }

    fn found(page: &Page) -> Vec<(f32, usize)> {
        read(&mut Rows, page, Lang::Zh)
            .unwrap()
            .iter()
            .map(|l| (l.rect.y0, l.chars.len()))
            .collect()
    }

    #[test]
    fn a_page_is_read_whole_and_a_strip_is_cut_between_text() {
        assert_eq!(plan(&strip(200, &[])).len(), 1);
        let page = strip(1000, &[130..159, 300..340, 700..720]);
        let tiles = plan(&page);
        assert!(tiles.len() > 4);
        assert_eq!((tiles[0].start, tiles[tiles.len() - 1].end), (0, 1000));
        for t in tiles.windows(2) {
            assert_eq!(t[0].end, t[1].start);
        }
        assert_eq!(found(&page), [(130.0, 29), (300.0, 40), (700.0, 20)]);
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn text_across_a_forced_cut_is_reported_once_and_whole() {
        // Art without an empty row: only the 30-row overlap holds the line.
        let page = strip(600, &[90..160]);
        let tiles = plan(&page);
        assert!(tiles[0].end > tiles[1].start, "{tiles:?}");
        let lines = found(&page);
        assert_eq!(lines.len(), 1, "{lines:?}");
    }
}

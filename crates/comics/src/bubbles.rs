//! From recognised lines to bubbles: text in reading order that words are
//! looked up in, with the way back from each word to its place on the page.
//!
//! A bubble is the paragraph for lookups, so the longest match, inflected
//! forms and card sentences work across the line breaks inside it.

use crate::text::{CharBox, Line, Rect};
use hanstat_reading_core::lang::Lang;
use std::cmp::Ordering;
use std::ops::Range;

/// Which way a comic's pages and panels run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    LeftToRight,
    RightToLeft,
}

/// Lines below this score are noise more often than text.
const MIN_SCORE: f32 = 0.5;
/// Largest size difference between neighbouring lines of one bubble.
const SIZE_RATIO: f32 = 1.6;
/// Largest gap between neighbouring lines, in characters.
const LINE_GAP: f32 = 0.95;
/// Largest gap inside one row or column an engine reported in pieces.
const PIECE_GAP: f32 = 0.6;
/// Ruby is at most this much of its base text's size.
const RUBY_RATIO: f32 = 0.68;

#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub text: String,
    pub rect: Rect,
    pub vertical: bool,
    /// Lowest line score.
    pub score: f32,
    pub chars: Vec<CharBox>,
    /// Bytes of `text` each row or column covers.
    lines: Vec<Range<usize>>,
}

impl Bubble {
    /// Text whose characters have a place already, such as a website's.
    /// `None` when none has one.
    pub fn placed(text: String, vertical: bool, chars: Vec<CharBox>) -> Option<Self> {
        let rect = chars.iter().map(|c| c.rect).reduce(|a, b| a.union(&b))?;
        // A new row begins where the next character is not beside this one.
        let same = |a: &CharBox, b: &CharBox| {
            let (shared, size) = if vertical {
                (a.rect.overlap_x(&b.rect), b.rect.width())
            } else {
                (a.rect.overlap_y(&b.rect), b.rect.height())
            };
            shared > size * 0.5
        };
        let lines = chars
            .chunk_by(same)
            .map(|row| row[0].start as usize..row[row.len() - 1].end as usize)
            .collect();
        Some(Self {
            text,
            rect,
            vertical,
            score: 1.0,
            chars,
            lines,
        })
    }

    /// Byte offset of the character at a page position. Between two
    /// characters of a line, the nearer one.
    pub fn byte_at(&self, x: f32, y: f32) -> Option<usize> {
        if let Some(c) = self.chars.iter().find(|c| c.rect.contains(x, y)) {
            return Some(c.start as usize);
        }
        self.line_rects()
            .find(|(_, r)| r.contains(x, y))
            .and_then(|(line, _)| {
                self.chars_in(&line)
                    .min_by(|a, b| distance(&a.rect, x, y).total_cmp(&distance(&b.rect, x, y)))
            })
            .map(|c| c.start as usize)
    }

    /// Where `bytes` of the text is on the page: one rectangle for each row
    /// or column it touches.
    pub fn rects(&self, bytes: Range<usize>) -> Vec<Rect> {
        self.lines
            .iter()
            .filter_map(|line| {
                let part = bytes.start.max(line.start)..bytes.end.min(line.end);
                self.chars_in(&part)
                    .map(|c| c.rect)
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    }

    /// The bubble with a corrected text. What stayed keeps its place on the
    /// page; the rest shares the place of what it replaces.
    pub fn with_text(&self, text: &str) -> Bubble {
        let old: Vec<(&str, Option<&CharBox>)> = self
            .text
            .char_indices()
            .map(|(at, c)| {
                let range = at..at + c.len_utf8();
                let found = self
                    .chars
                    .iter()
                    .find(|b| (b.start as usize) < range.end && (b.end as usize) > range.start);
                (&self.text[range], found)
            })
            .collect();
        let new: Vec<(usize, &str)> = text
            .char_indices()
            .map(|(at, c)| (at, &text[at..at + c.len_utf8()]))
            .collect();
        let same = |a: usize, b: usize| old[a].0 == new[b].1;
        let shorter = old.len().min(new.len());
        let mut head = (0..shorter).take_while(|&i| same(i, i)).count();
        let mut tail = (1..=shorter - head)
            .take_while(|&i| same(old.len() - i, new.len() - i))
            .count();
        let boxes = |head: usize, tail: usize| -> Vec<&CharBox> {
            let mut boxes: Vec<&CharBox> = old[head..old.len() - tail]
                .iter()
                .filter_map(|o| o.1)
                .collect();
            boxes.dedup_by_key(|b| b.start);
            boxes
        };
        // Added text shares the place of the character before it, or after.
        while head + tail < new.len() && boxes(head, tail).is_empty() && head + tail > 0 {
            if head > 0 {
                head -= 1;
            } else {
                tail -= 1;
            }
        }
        let replaced = boxes(head, tail);
        let line_of = |b: &CharBox| {
            self.lines
                .iter()
                .position(|l| l.contains(&(b.start as usize)))
                .unwrap_or(0)
        };
        let middle = new.len() - head - tail;
        let mut chars: Vec<(usize, CharBox)> = Vec::with_capacity(new.len());
        for (i, &(at, c)) in new.iter().enumerate() {
            let found = if i < head {
                old[i].1.map(|b| (line_of(b), b.rect))
            } else if i >= new.len() - tail {
                old[old.len() - (new.len() - i)]
                    .1
                    .map(|b| (line_of(b), b.rect))
            } else if c.trim().is_empty() || replaced.is_empty() {
                None
            } else {
                let step = replaced.len() as f32 / middle as f32;
                Some(self.share((i - head) as f32 * step, step, &replaced, &line_of))
            };
            if let Some((line, rect)) = found {
                chars.push((
                    line,
                    CharBox {
                        start: at as u32,
                        end: (at + c.len()) as u32,
                        rect,
                    },
                ));
            }
        }
        let mut lines = Vec::new();
        for run in chars.chunk_by(|a, b| a.0 == b.0) {
            lines.push(run[0].1.start as usize..run[run.len() - 1].1.end as usize);
        }
        Bubble {
            text: text.to_owned(),
            chars: chars.into_iter().map(|c| c.1).collect(),
            lines,
            ..self.clone()
        }
    }

    /// `step` characters' room from the `from`th of `boxes` on: several whole
    /// ones, or a part of one.
    fn share(
        &self,
        from: f32,
        step: f32,
        boxes: &[&CharBox],
        line_of: &dyn Fn(&CharBox) -> usize,
    ) -> (usize, Rect) {
        let first = (from as usize).min(boxes.len() - 1);
        let line = line_of(boxes[first]);
        let mut rect = boxes[first].rect;
        if step < 1.0 {
            let (a, b) = (from - first as f32, (from - first as f32 + step).min(1.0));
            if self.vertical {
                let height = rect.height();
                (rect.y0, rect.y1) = (rect.y0 + height * a, rect.y0 + height * b);
            } else {
                let width = rect.width();
                (rect.x0, rect.x1) = (rect.x0 + width * a, rect.x0 + width * b);
            }
        } else {
            let end = ((from + step).round() as usize).clamp(first + 1, boxes.len());
            for b in &boxes[first + 1..end] {
                if line_of(b) == line {
                    rect = rect.union(&b.rect);
                }
            }
        }
        (line, rect)
    }

    fn chars_in<'a>(&'a self, bytes: &Range<usize>) -> impl Iterator<Item = &'a CharBox> {
        let bytes = bytes.clone();
        self.chars
            .iter()
            .filter(move |c| (c.start as usize) < bytes.end && (c.end as usize) > bytes.start)
    }

    fn line_rects(&self) -> impl Iterator<Item = (Range<usize>, Rect)> {
        self.lines
            .iter()
            .filter_map(|l| Some((l.clone(), self.rects(l.clone()).first().copied()?)))
    }
}

fn distance(r: &Rect, x: f32, y: f32) -> f32 {
    let dx = (r.x0 - x).max(x - r.x1).max(0.0);
    let dy = (r.y0 - y).max(y - r.y1).max(0.0);
    dx * dx + dy * dy
}

/// Whether a space belongs between two Korean lines (`before`, `after`).
pub type KoreanSpace<'a> = &'a dyn Fn(&str, &str) -> bool;

/// The bubble and byte at a page position: on a character first, else on the
/// text at most `reach` away.
pub fn at<'a>(
    bubbles: impl Iterator<Item = &'a Bubble> + Clone,
    x: f32,
    y: f32,
    reach: f32,
) -> Option<(usize, usize)> {
    let exact = bubbles
        .clone()
        .enumerate()
        .find_map(|(i, b)| Some((i, b.byte_at(x, y)?)));
    exact.or_else(|| {
        bubbles
            .enumerate()
            .flat_map(|(i, b)| b.chars.iter().map(move |c| (i, c)))
            .map(|(i, c)| {
                let dx = (c.rect.x0 - x).max(x - c.rect.x1).max(0.0);
                let dy = (c.rect.y0 - y).max(y - c.rect.y1).max(0.0);
                (dx.hypot(dy), i, c.start as usize)
            })
            .filter(|(away, ..)| *away <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, byte)| (i, byte))
    })
}

/// Letterers break Korean at spaces, so a line end is a space unless the
/// caller's analyser knows better.
pub fn korean_space_always(_: &str, _: &str) -> bool {
    true
}

/// The rule for [`KoreanSpace`], from the morphemes (byte range and Kiwi tag)
/// of the two words with a space between them; `at` is where the second one
/// starts. The space stays unless the second word can only continue the
/// first: it starts inside a morpheme, or with a particle, ending or suffix.
pub fn korean_space<'a>(
    at: usize,
    morphemes: impl IntoIterator<Item = (Range<usize>, &'a str)>,
) -> bool {
    morphemes
        .into_iter()
        .find(|(bytes, _)| bytes.end > at)
        .is_none_or(|(bytes, tag)| {
            bytes.start >= at && !tag.starts_with(['J', 'E']) && !tag.starts_with("XS")
        })
}

/// The bubbles of a page in reading order, panel by panel (`panels` from
/// [`crate::panels::panels`]; may be empty). Drops noise, ruby, and text
/// without a character of the comic's language (site names, watermarks).
pub fn bubbles(
    lines: &[Line],
    lang: Lang,
    direction: Direction,
    panels: &[Rect],
    korean_space: KoreanSpace<'_>,
) -> Vec<Bubble> {
    let whole: Vec<&Line> = lines
        .iter()
        .filter(|l| l.score >= MIN_SCORE && !l.text.trim().is_empty() && l.size() > 0.0)
        .collect();
    let split: Vec<Vec<Line>> = whole
        .iter()
        .map(|l| split_between_bubbles(l, &whole))
        .collect();
    let mut kept: Vec<&Line> = split.iter().flatten().collect();
    // The halves of a cut line touch, and must not find each other again.
    let halves: Vec<[&Line; 2]> = split
        .iter()
        .filter_map(|parts| Some([parts.first()?, parts.get(1)?]))
        .collect();
    if lang.is_ja() {
        kept = without_ruby(&kept);
    }
    let groups = group(&kept, &halves);
    let bubbles: Vec<Bubble> = groups
        .iter()
        .map(|g| join(g, lang, korean_space))
        .filter(|b| b.text.chars().any(|c| of_language(c, lang)))
        .collect();
    in_reading_order(bubbles, direction, panels)
}

/// The bubbles of a page whose text is grouped already, each with its lines in
/// order, such as Mokuro's.
pub fn given(
    blocks: Vec<Vec<Line>>,
    lang: Lang,
    direction: Direction,
    panels: &[Rect],
    korean_space: KoreanSpace<'_>,
) -> Vec<Bubble> {
    let bubbles = blocks
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| join(&b.iter().collect::<Vec<_>>(), lang, korean_space))
        .filter(|b| b.text.chars().any(|c| of_language(c, lang)))
        .collect();
    in_reading_order(bubbles, direction, panels)
}

fn of_language(c: char, lang: Lang) -> bool {
    match lang {
        Lang::Zh => is_han(c),
        Lang::Ja => is_han(c) || is_kana(c),
        Lang::Ko => is_hangul(c) || is_han(c),
        Lang::En | Lang::De | Lang::Fr | Lang::Es => c.is_alphabetic() && c < '\u{0250}',
    }
}

fn is_han(c: char) -> bool {
    hanstat_reading_core::chars::is_han(c)
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | '\u{30FC}' | '\u{FF66}'..='\u{FF9F}')
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{3131}'..='\u{318E}')
}

/// Engines sometimes read one line across two bubbles side by side. Cut it
/// where at least two pairs of lines beside it leave the same gap.
fn split_between_bubbles(line: &Line, all: &[&Line]) -> Vec<Line> {
    let vertical = line.vertical;
    let along = |r: &Rect| if vertical { (r.y0, r.y1) } else { (r.x0, r.x1) };
    let across = |r: &Rect| if vertical { (r.x0, r.x1) } else { (r.y0, r.y1) };
    let size = line.size();
    let near: Vec<&Rect> = all
        .iter()
        .filter(|l| l.vertical == vertical && !std::ptr::eq(**l, line))
        .map(|l| &l.rect)
        .filter(|r| {
            let ((a0, a1), (b0, b1)) = (across(&line.rect), across(r));
            a0.max(b0) - a1.min(b1) <= size * 3.0
        })
        .collect();
    let gaps: Vec<(f32, f32)> = near
        .iter()
        .flat_map(|a| near.iter().map(move |b| (*a, *b)))
        .filter(|(a, b)| {
            let ((a0, a1), (b0, b1)) = (across(a), across(b));
            let gap = along(b).0 - along(a).1;
            a1.min(b1) - a0.max(b0) >= 0.6 * (a1 - a0).min(b1 - b0)
                && gap >= size * 0.5
                && gap <= size * 4.0
        })
        .map(|(a, b)| (along(a).1, along(b).0))
        .collect();
    let cut = line.chars.windows(2).position(|c| {
        let at = (along(&c[0].rect).1 + along(&c[1].rect).0) / 2.0;
        gaps.iter().filter(|g| at > g.0 && at < g.1).count() >= 2
    });
    let Some(cut) = cut else {
        return vec![line.clone()];
    };
    let (head, tail) = line.chars.split_at(cut + 1);
    [head, tail]
        .iter()
        .map(|chars| {
            let (from, to) = (chars[0].start, chars[chars.len() - 1].end);
            Line {
                text: line.text[from as usize..to as usize].to_owned(),
                rect: chars
                    .iter()
                    .map(|c| c.rect)
                    .reduce(|a, b| a.union(&b))
                    .unwrap_or(line.rect),
                vertical,
                score: line.score,
                chars: chars
                    .iter()
                    .map(|c| CharBox {
                        start: c.start - from,
                        end: c.end - from,
                        rect: c.rect,
                    })
                    .collect(),
            }
        })
        .collect()
}

fn without_ruby<'a>(lines: &[&'a Line]) -> Vec<&'a Line> {
    let is_ruby = |r: &Line| {
        r.text
            .chars()
            .all(|c| is_kana(c) || c.is_whitespace() || c == '・')
            && lines.iter().any(|b| {
                if std::ptr::eq(*b, r) || !b.text.chars().any(is_han) {
                    return false;
                }
                // A column's ruby stands to its right, a row's above it. A
                // short piece of ruby may be reported with the other direction.
                let (gap, inside, size, base) = if b.vertical {
                    (
                        r.rect.x0 - b.rect.x1,
                        r.rect.overlap_y(&b.rect) / r.rect.height().max(1.0),
                        r.rect.width(),
                        b.rect.width(),
                    )
                } else {
                    (
                        b.rect.y0 - r.rect.y1,
                        r.rect.overlap_x(&b.rect) / r.rect.width().max(1.0),
                        r.rect.height(),
                        b.rect.height(),
                    )
                };
                size <= base * RUBY_RATIO && inside >= 0.7 && gap.abs() <= base * 0.5
            })
    };
    lines.iter().copied().filter(|l| !is_ruby(l)).collect()
}

fn group<'a>(lines: &[&'a Line], halves: &[[&Line; 2]]) -> Vec<Vec<&'a Line>> {
    let cut_apart = |a: &Line, b: &Line| {
        halves
            .iter()
            .any(|[x, y]| std::ptr::eq(*x, a) && std::ptr::eq(*y, b))
    };
    let mut parent: Vec<usize> = (0..lines.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..lines.len() {
        for j in i + 1..lines.len() {
            if belong_together(lines[i], lines[j]) && !cut_apart(lines[i], lines[j]) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut groups: Vec<(usize, Vec<&Line>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let r = root(&mut parent, i);
        match groups.iter_mut().find(|(k, _)| *k == r) {
            Some((_, g)) => g.push(line),
            None => groups.push((r, vec![line])),
        }
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

/// A line this short has no direction of its own.
fn undirected(l: &Line) -> bool {
    l.text.chars().filter(|c| !c.is_whitespace()).count() <= 1
}

fn belong_together(a: &Line, b: &Line) -> bool {
    let vertical = match (undirected(a), undirected(b)) {
        (false, false) if a.vertical != b.vertical => return false,
        (true, false) => b.vertical,
        _ => a.vertical,
    };
    // Along the line, and across to the next one.
    let (size, along_gap, along_overlap, along_short, across_gap, across_overlap) = if vertical {
        (
            (a.rect.width(), b.rect.width()),
            a.rect.y0.max(b.rect.y0) - a.rect.y1.min(b.rect.y1),
            a.rect.overlap_y(&b.rect),
            a.rect.height().min(b.rect.height()),
            a.rect.x0.max(b.rect.x0) - a.rect.x1.min(b.rect.x1),
            a.rect.overlap_x(&b.rect),
        )
    } else {
        (
            (a.rect.height(), b.rect.height()),
            a.rect.x0.max(b.rect.x0) - a.rect.x1.min(b.rect.x1),
            a.rect.overlap_x(&b.rect),
            a.rect.width().min(b.rect.width()),
            a.rect.y0.max(b.rect.y0) - a.rect.y1.min(b.rect.y1),
            a.rect.overlap_y(&b.rect),
        )
    };
    let (small, large) = (size.0.min(size.1), size.0.max(size.1));
    if large > small * SIZE_RATIO {
        return false;
    }
    let next_line = across_gap <= small * LINE_GAP && along_overlap >= along_short * 0.4;
    let same_line = across_overlap >= small * 0.6 && along_gap <= small * PIECE_GAP;
    next_line || same_line
}

fn join(group: &[&Line], lang: Lang, korean_space: KoreanSpace<'_>) -> Bubble {
    let votes: i64 = group
        .iter()
        .filter(|l| !undirected(l))
        .map(|l| {
            let n = l.text.chars().count() as i64;
            if l.vertical { n } else { -n }
        })
        .sum();
    let vertical = votes > 0 || (votes == 0 && group[0].vertical);
    let rows = rows(group, vertical);

    let mut text = String::new();
    let mut chars: Vec<CharBox> = Vec::new();
    let mut lines = Vec::new();
    for row in &rows {
        let row_start = text.len();
        for (i, line) in row.iter().enumerate() {
            let trimmed = line.text.trim_end();
            let mut skip = line.text.len() - line.text.trim_start().len();
            if !text.is_empty() {
                match joint(
                    &text,
                    &trimmed[skip.min(trimmed.len())..],
                    lang,
                    i > 0,
                    korean_space,
                ) {
                    Joint::None => {}
                    Joint::Space => text.push(' '),
                    Joint::DropHyphen => {
                        let hyphen = text.pop().map_or(0, char::len_utf8);
                        let end = (text.len() + hyphen) as u32;
                        chars.retain(|c| c.end != end);
                    }
                }
            }
            skip = skip.min(trimmed.len());
            let base = text.len();
            text.push_str(&trimmed[skip..]);
            chars.extend(line.chars.iter().filter_map(|c| {
                let (s, e) = (c.start as usize, c.end as usize);
                (s >= skip && e <= trimmed.len()).then(|| CharBox {
                    start: (base + s - skip) as u32,
                    end: (base + e - skip) as u32,
                    rect: c.rect,
                })
            }));
        }
        // A space or a dropped hyphen before this row belongs to neither.
        lines.push(row_start.min(text.len())..text.len());
    }
    Bubble {
        rect: group
            .iter()
            .map(|l| l.rect)
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default(),
        vertical,
        score: group.iter().map(|l| l.score).fold(1.0, f32::min),
        text,
        chars,
        lines,
    }
}

/// The group's lines as rows (or columns, right to left), each in order.
fn rows<'a>(group: &[&'a Line], vertical: bool) -> Vec<Vec<&'a Line>> {
    let across = |l: &Line| {
        if vertical {
            -(l.rect.x0 + l.rect.x1) / 2.0
        } else {
            (l.rect.y0 + l.rect.y1) / 2.0
        }
    };
    let shares_row = |a: &Line, b: &Line| {
        let (shared, small) = if vertical {
            (
                a.rect.overlap_x(&b.rect),
                a.rect.width().min(b.rect.width()),
            )
        } else {
            (
                a.rect.overlap_y(&b.rect),
                a.rect.height().min(b.rect.height()),
            )
        };
        let apart = if vertical {
            a.rect.overlap_y(&b.rect)
        } else {
            a.rect.overlap_x(&b.rect)
        };
        shared >= small * 0.6 && apart <= small * 0.5
    };
    let mut sorted = group.to_vec();
    sorted.sort_by(|a, b| across(a).total_cmp(&across(b)));
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for line in sorted {
        match rows.last_mut() {
            Some(row) if row.iter().all(|l| shares_row(l, line)) => row.push(line),
            _ => rows.push(vec![line]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| {
            if vertical {
                a.rect.y0.total_cmp(&b.rect.y0)
            } else {
                a.rect.x0.total_cmp(&b.rect.x0)
            }
        });
    }
    rows
}

enum Joint {
    None,
    Space,
    DropHyphen,
}

fn joint(before: &str, after: &str, lang: Lang, same_row: bool, korean: KoreanSpace<'_>) -> Joint {
    let (Some(last), Some(first)) = (before.chars().next_back(), after.chars().next()) else {
        return Joint::None;
    };
    if lang.is_ko() {
        let last_word = before.rsplit(char::is_whitespace).next().unwrap_or(before);
        let next_word = after.split_whitespace().next().unwrap_or(after);
        let inside = is_hangul(last) && is_hangul(first);
        return if inside && !same_row && !korean(last_word, next_word) {
            Joint::None
        } else {
            Joint::Space
        };
    }
    let latin = |c: char| c.is_ascii_digit() || (c.is_alphabetic() && !of_language(c, Lang::Ja));
    if lang.is_latin() {
        let hyphen = matches!(last, '-' | '\u{2010}' | '\u{00AD}');
        let word_before = before.chars().rev().nth(1).is_some_and(char::is_alphabetic);
        return if hyphen && word_before && first.is_alphabetic() && !same_row {
            // Capitals are lettering, not a compound's second half, when the
            // word before the hyphen is in capitals too.
            let shouted = before
                .chars()
                .rev()
                .skip(1)
                .take_while(|c| c.is_alphabetic())
                .all(char::is_uppercase);
            if first.is_lowercase() || shouted {
                Joint::DropHyphen
            } else {
                Joint::None
            }
        } else {
            Joint::Space
        };
    }
    if latin(last) && latin(first) {
        Joint::Space
    } else {
        Joint::None
    }
}

/// One panel after the other. Within one, or on a page without gutters, the
/// text is cut along empty bands: rows from top to bottom, then columns in
/// the comic's direction.
fn in_reading_order(bubbles: Vec<Bubble>, direction: Direction, panels: &[Rect]) -> Vec<Bubble> {
    let mut slots: Vec<Option<Bubble>> = bubbles.into_iter().map(Some).collect();
    let rects: Vec<Rect> = slots.iter().flatten().map(|b| b.rect).collect();
    let mut order = Vec::with_capacity(rects.len());
    let mut in_panels = vec![Vec::new(); panels.len().max(1)];
    for (i, r) in rects.iter().enumerate() {
        let (x, y) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        let panel = panels.iter().position(|p| p.contains(x, y)).unwrap_or(0);
        in_panels[panel].push(i);
    }
    for items in in_panels {
        cut(items, &rects, direction, &mut order);
    }
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}

fn cut(items: Vec<usize>, rects: &[Rect], direction: Direction, out: &mut Vec<usize>) {
    if items.len() <= 1 {
        out.extend(items);
        return;
    }
    let bands = split(items, |i| (rects[i].y0, rects[i].y1));
    if bands.len() > 1 {
        for band in bands {
            cut(band, rects, direction, out);
        }
        return;
    }
    let mut columns = split(bands.into_iter().flatten().collect(), |i| {
        (rects[i].x0, rects[i].x1)
    });
    if columns.len() > 1 {
        if direction == Direction::RightToLeft {
            columns.reverse();
        }
        for column in columns {
            cut(column, rects, direction, out);
        }
        return;
    }
    // Interlocked: the nearer the starting corner, the earlier.
    let mut rest = columns.pop().unwrap_or_default();
    let key = |i: usize| {
        let r = &rects[i];
        let side = match direction {
            Direction::LeftToRight => r.x0,
            Direction::RightToLeft => -r.x1,
        };
        r.y0 + side * 0.5
    };
    rest.sort_by(|&a, &b| key(a).partial_cmp(&key(b)).unwrap_or(Ordering::Equal));
    out.extend(rest);
}

/// Split where no item covers the axis.
fn split(mut items: Vec<usize>, span: impl Fn(usize) -> (f32, f32)) -> Vec<Vec<usize>> {
    items.sort_by(|&a, &b| span(a).0.total_cmp(&span(b).0));
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let mut end = f32::NEG_INFINITY;
    for i in items {
        let (s, e) = span(i);
        if s >= end || parts.is_empty() {
            parts.push(Vec::new());
        }
        end = end.max(e);
        if let Some(p) = parts.last_mut() {
            p.push(i);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line whose characters are evenly spaced squares of `size`.
    fn line(text: &str, x: f32, y: f32, size: f32, vertical: bool) -> Line {
        let mut chars = Vec::new();
        for (i, (at, c)) in text.char_indices().enumerate() {
            let step = i as f32 * size;
            let (cx, cy) = if vertical {
                (x, y + step)
            } else {
                (x + step, y)
            };
            chars.push(CharBox {
                start: at as u32,
                end: (at + c.len_utf8()) as u32,
                rect: Rect::new(cx, cy, cx + size, cy + size),
            });
        }
        let rect = chars
            .iter()
            .map(|c| c.rect)
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default();
        Line {
            text: text.into(),
            rect,
            vertical,
            score: 0.9,
            chars,
        }
    }

    fn texts(lines: &[Line], lang: Lang, direction: Direction) -> Vec<String> {
        bubbles(lines, lang, direction, &[], &korean_space_always)
            .into_iter()
            .map(|b| b.text)
            .collect()
    }

    #[test]
    fn a_panel_is_read_to_its_end_before_the_next() {
        // A low balloon in the left panel, a high one in the right.
        let lines = [
            line("首先", 20.0, 20.0, 20.0, false),
            line("女士们", 60.0, 200.0, 20.0, false),
            line("无需", 320.0, 30.0, 20.0, false),
        ];
        let read = |panels: &[Rect]| -> Vec<String> {
            bubbles(
                &lines,
                Lang::Zh,
                Direction::LeftToRight,
                panels,
                &korean_space_always,
            )
            .into_iter()
            .map(|b| b.text)
            .collect()
        };
        let panels = [
            Rect::new(0.0, 0.0, 300.0, 400.0),
            Rect::new(300.0, 0.0, 600.0, 400.0),
        ];
        assert_eq!(read(&panels), ["首先", "女士们", "无需"]);
        assert_eq!(read(&[]), ["首先", "无需", "女士们"]);
    }

    #[test]
    fn vertical_columns_join_right_to_left_and_words_span_them() {
        let lines = [
            line("一口下去，忘", 160.0, 0.0, 20.0, true),
            line("掉一件", 130.0, 0.0, 20.0, true),
            line("烦心事。", 100.0, 0.0, 20.0, true),
        ];
        let b = &bubbles(
            &lines,
            Lang::Zh,
            Direction::RightToLeft,
            &[],
            &korean_space_always,
        )[0];
        assert_eq!(b.text, "一口下去，忘掉一件烦心事。");
        assert!(b.vertical);
        let at = b.text.find("忘掉").unwrap();
        assert_eq!(
            b.rects(at..at + "忘掉".len()),
            [
                Rect::new(160.0, 100.0, 180.0, 120.0),
                Rect::new(130.0, 0.0, 150.0, 20.0)
            ]
        );
        assert_eq!(b.byte_at(135.0, 5.0), Some(at + "忘".len()));
        assert_eq!(b.byte_at(400.0, 5.0), None);
    }

    #[test]
    fn neighbouring_bubbles_stay_apart() {
        let lines = [
            line("真的？", 300.0, 0.0, 20.0, true),
            line("欢迎光临", 200.0, 0.0, 20.0, true),
            line("大字", 60.0, 0.0, 60.0, false),
        ];
        assert_eq!(
            texts(&lines, Lang::Zh, Direction::RightToLeft),
            ["真的？", "欢迎光临", "大字"]
        );
    }

    #[test]
    fn a_line_read_across_two_bubbles_is_cut_between_them() {
        let lines = [
            line("也不要忘记我们第三位向大家", 0.0, 0.0, 20.0, false),
            line("本国的选手", 0.0, 28.0, 20.0, false),
            line("参赛者是来", 150.0, 28.0, 20.0, false),
            line("本土的魔女", 20.0, 56.0, 20.0, false),
            line("月落之国的", 150.0, 56.0, 20.0, false),
        ];
        assert_eq!(
            texts(&lines, Lang::Zh, Direction::LeftToRight),
            [
                "也不要忘记我们本国的选手本土的魔女",
                "第三位向大家参赛者是来月落之国的"
            ]
        );
        assert_eq!(split_between_bubbles(&lines[0], &[&lines[0]]).len(), 1);
    }

    #[test]
    fn furigana_is_left_out() {
        let lines = [
            line("漢字を読む", 100.0, 0.0, 20.0, true),
            line("かんじ", 121.0, 2.0, 9.0, true),
            line("ひらがな", 70.0, 0.0, 20.0, true),
        ];
        assert_eq!(
            texts(&lines, Lang::Ja, Direction::RightToLeft),
            ["漢字を読むひらがな"]
        );
        let row = [
            line("図書館へ", 0.0, 20.0, 20.0, false),
            line("としょかん", 2.0, 9.0, 9.0, false),
        ];
        assert_eq!(texts(&row, Lang::Ja, Direction::LeftToRight), ["図書館へ"]);
    }

    #[test]
    fn watermarks_and_noise_are_dropped_but_not_inside_a_bubble() {
        let mut faint = line("模糊", 0.0, 300.0, 20.0, false);
        faint.score = 0.2;
        let lines = [
            line("LiLili", 500.0, 0.0, 12.0, false),
            line("مرحبا", 500.0, 200.0, 12.0, false),
            line("这是", 0.0, 0.0, 20.0, false),
            line("APP吗?", 0.0, 28.0, 20.0, false),
            faint,
        ];
        assert_eq!(
            texts(&lines, Lang::Zh, Direction::LeftToRight),
            ["这是APP吗?"]
        );
    }

    #[test]
    fn latin_lines_get_spaces_and_lose_line_end_hyphens() {
        let lines = [
            line("I can't be-", 0.0, 0.0, 10.0, false),
            line("lieve it", 0.0, 14.0, 10.0, false),
        ];
        let b = &bubbles(
            &lines,
            Lang::En,
            Direction::LeftToRight,
            &[],
            &korean_space_always,
        )[0];
        assert_eq!(b.text, "I can't believe it");
        let at = b.text.find("believe").unwrap();
        assert_eq!(b.rects(at..at + 7).len(), 2);
        assert!(b.chars.iter().all(|c| {
            let s = &b.text[c.bytes()];
            s.chars().count() == 1 && s != "-"
        }));
        let shout = [
            line("UNGLAUB-", 0.0, 0.0, 10.0, false),
            line("LICH! Rot-", 0.0, 14.0, 10.0, false),
            line("Kreuz", 0.0, 28.0, 10.0, false),
        ];
        assert_eq!(
            texts(&shout, Lang::De, Direction::LeftToRight),
            ["UNGLAUBLICH! Rot-Kreuz"]
        );
    }

    #[test]
    fn korean_line_ends_follow_the_analyser() {
        let lines = [
            line("오늘은 학교", 0.0, 0.0, 20.0, false),
            line("에서 만나", 0.0, 28.0, 20.0, false),
        ];
        let join = |_: &str, after: &str| after != "에서";
        assert_eq!(
            bubbles(&lines, Lang::Ko, Direction::LeftToRight, &[], &join)[0].text,
            "오늘은 학교에서 만나"
        );
        assert_eq!(
            texts(&lines, Lang::Ko, Direction::LeftToRight),
            ["오늘은 학교 에서 만나"]
        );
    }

    #[test]
    fn a_split_row_and_a_lone_last_character_rejoin() {
        let lines = [
            line("今天", 0.0, 0.0, 20.0, false),
            line("真是", 48.0, 1.0, 20.0, false),
            line("累", 30.0, 26.0, 20.0, true),
        ];
        assert_eq!(
            texts(&lines, Lang::Zh, Direction::LeftToRight),
            ["今天真是累"]
        );
    }

    #[test]
    fn panels_are_read_in_the_comics_direction() {
        let page = [
            line("左上", 0.0, 0.0, 20.0, false),
            line("右上", 300.0, 10.0, 20.0, false),
            line("下面", 150.0, 400.0, 20.0, false),
        ];
        assert_eq!(
            texts(&page, Lang::Zh, Direction::LeftToRight),
            ["左上", "右上", "下面"]
        );
        assert_eq!(
            texts(&page, Lang::Zh, Direction::RightToLeft),
            ["右上", "左上", "下面"]
        );
    }

    #[test]
    fn a_corrected_text_keeps_its_places() {
        let char = |start: u32, x: f32, y: f32| CharBox {
            start,
            end: start + 3,
            rect: Rect::new(x, y, x + 10.0, y + 10.0),
        };
        let bubble = Bubble {
            text: "你好世界".into(),
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            vertical: false,
            score: 1.0,
            chars: vec![
                char(0, 0.0, 0.0),
                char(3, 10.0, 0.0),
                char(6, 0.0, 10.0),
                char(9, 10.0, 10.0),
            ],
            lines: vec![0..6, 6..12],
        };
        let place = |text: &str, word: &str| {
            let new = bubble.with_text(text);
            let at = text.find(word).unwrap();
            new.rects(at..at + word.len())
        };
        assert_eq!(bubble.with_text("你好世界"), bubble);
        // One for one.
        assert_eq!(place("您好世界", "您"), [Rect::new(0.0, 0.0, 10.0, 10.0)]);
        // Two in one's place, and a word across the line end.
        assert_eq!(
            place("你好呀世界", "呀"),
            [Rect::new(15.0, 0.0, 20.0, 10.0)]
        );
        assert_eq!(
            place("你坏世界", "坏世"),
            [
                Rect::new(10.0, 0.0, 20.0, 10.0),
                Rect::new(0.0, 10.0, 10.0, 20.0)
            ]
        );
        // One in two's place, and nothing left at all.
        assert_eq!(place("你好a", "a"), [Rect::new(0.0, 10.0, 20.0, 20.0)]);
        assert_eq!(place("啊你好世界", "啊"), [Rect::new(0.0, 0.0, 5.0, 10.0)]);
        assert!(bubble.with_text("").chars.is_empty());
        assert_eq!(bubble.with_text("你好世界").byte_at(12.0, 3.0), Some(3));
    }
}

//! Where a place in one file of a book is in another file of the same book:
//! a better scan, a repaired download, an EPUB instead of a TXT.
//!
//! **Letters.** Both texts are reduced to their letters: no spaces, punctuation
//! or line breaks, Traditional folded to Simplified, lower case. What the two
//! files may well write differently is gone, and so are the private characters
//! of a damaged file.
//!
//! **Anchors.** Runs of [`RUN`] letters that occur once in each text, in the
//! same order in both. Each is widened to all the equal text around it.
//!
//! **Between them** a place is put in proportion, so damaged or rewritten text
//! only affects its own stretch. In a chapter without any common text, its title,
//! its number or the share of the book decides.

use crate::epub::Epub;
use crate::script::fold_t2s_char;
use crate::tree::{self, SheetCache};
use rayon::prelude::*;
use rustc_hash::FxHasher;
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
use std::ops::Range;

/// Letters of an anchor, and in an alphabet, where one letter says less.
const RUN: usize = 8;
const RUN_LATIN: usize = 24;
/// Texts longer than this use one run in [`SAMPLE`], for memory.
const ALL_RUNS: usize = 200_000;
const SAMPLE: u64 = 8;
/// How far from the expected spot a passage is looked for first, in letters.
const NEAR: usize = 3_000;
/// More letters than this behind the old end are something new to read.
const AFTERWORD: usize = 2_000;
/// Below this share of common text the file is probably another book.
pub const OTHER_BOOK: f32 = 0.3;

/// Any two books share the odd phrase. It says nothing about a place.
const CHANCE: f32 = 0.01;

/// How a place was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Found {
    /// The same text.
    Same,
    /// Between texts that are the same.
    Near,
    /// Only by chapter or by share of the book.
    Rough,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub spine: u32,
    /// In the source characters of the chapter ([`tree::Chapter::chars`]).
    pub source: u32,
    /// The counted characters of the chapter before it: the desktop's places.
    pub offset: u32,
    /// The share of the book before it, in counted characters.
    pub progress: f32,
    pub found: Found,
}

/// A saved passage, in the UTF-16 offsets it is stored with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedPassage {
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    /// Its text is there. Otherwise this is the nearest spot.
    pub found: bool,
}

struct Chapter {
    /// Its first letter in [`Text::letters`].
    start: usize,
    title: String,
    /// Characters, and which of them take two UTF-16 units.
    len: u32,
    wide: Vec<u32>,
    /// Which characters reading stats count, and how many they are in all
    /// chapters before this one.
    counted: Vec<bool>,
    counted_before: usize,
    /// Of the whole text as it is written.
    hash: u64,
}

/// The letters of a book.
struct Text {
    letters: Vec<char>,
    /// The character of its chapter each letter is.
    source: Vec<u32>,
    chapters: Vec<Chapter>,
    /// Characters reading stats count.
    counted: usize,
}

fn letter(c: char) -> Option<char> {
    // Private characters are what damaged files show instead of the text.
    let private = matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}');
    (c.is_alphanumeric() && !private).then(|| {
        let c = fold_t2s_char(c);
        c.to_lowercase().next().unwrap_or(c)
    })
}

impl Text {
    fn read(epub: &Epub) -> Self {
        let mut titles = vec![String::new(); epub.spine.len()];
        for entry in &epub.toc {
            if let Some(slot) = titles.get_mut(entry.spine)
                && slot.is_empty()
            {
                *slot = entry.label.chars().filter_map(letter).collect();
            }
        }
        // A few chapters at a time share the parsed style sheets.
        let read: Vec<(Vec<char>, Vec<bool>)> = epub
            .spine
            .par_chunks(8)
            .flat_map_iter(|paths| {
                let mut sheets = SheetCache::default();
                paths.iter().map(move |path| {
                    let c = tree::build(epub, path, &mut sheets);
                    let shown = |at| !tree::in_ranges(&c.spoiler_ranges, at);
                    let counts = |(at, &ch)| c.counts_at(at as u32, ch) && shown(at as u32);
                    let counted = c.chars.iter().enumerate().map(counts).collect();
                    (c.chars, counted)
                })
            })
            .collect();
        Self::new(read.into_iter().zip(titles))
    }

    fn new(chapters: impl IntoIterator<Item = ((Vec<char>, Vec<bool>), String)>) -> Self {
        let mut text = Self {
            letters: vec![],
            source: vec![],
            chapters: vec![],
            counted: 0,
        };
        for ((chars, counted), title) in chapters {
            let start = text.letters.len();
            let mut hash = FxHasher::default();
            let mut wide = vec![];
            for (i, &c) in chars.iter().enumerate() {
                hash.write_u32(c as u32);
                if c.len_utf16() == 2 {
                    wide.push(i as u32)
                }
                if let Some(l) = letter(c) {
                    text.letters.push(l);
                    text.source.push(i as u32)
                }
            }
            let counted_before = text.counted;
            text.counted += counted.iter().filter(|c| **c).count();
            text.chapters.push(Chapter {
                start,
                counted,
                counted_before,
                title,
                len: chars.len() as u32,
                wide,
                hash: hash.finish(),
            })
        }
        text
    }

    fn letters_of(&self, spine: usize) -> Range<usize> {
        let end = self.chapters.get(spine + 1);
        self.chapters[spine].start..end.map_or(self.letters.len(), |c| c.start)
    }

    /// The chapter of a letter.
    fn chapter_of(&self, at: usize) -> usize {
        // Chapters without text start where the next one does.
        self.chapters
            .partition_point(|c| c.start <= at)
            .saturating_sub(1)
    }

    fn source_of_utf16(&self, spine: usize, utf16: u32) -> u32 {
        let c = &self.chapters[spine];
        let mut before = 0;
        for &w in &c.wide {
            if w + before >= utf16 {
                break;
            }
            before += 1
        }
        (utf16 - before).min(c.len)
    }

    fn utf16_of_source(&self, spine: usize, source: u32) -> u32 {
        let c = &self.chapters[spine];
        source + c.wide.partition_point(|&w| w < source) as u32
    }

    /// Runs that occur once, with where they start.
    fn single_runs(&self, run: usize, sample: u64) -> Vec<(u64, u32)> {
        let one = |(at, run): (usize, &[char])| {
            let mut h = FxHasher::default();
            for &c in run {
                h.write_u32(c as u32)
            }
            // The low bits of this hash are weak.
            let h = h.finish();
            let h = (h ^ (h >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            (h >> 32).is_multiple_of(sample).then_some((h, at as u32))
        };
        let mut all: Vec<_> = (self.letters.par_windows(run).enumerate())
            .filter_map(one)
            .collect();
        all.par_sort_unstable();
        let same = |i: usize, j: usize| all.get(i).zip(all.get(j)).is_some_and(|(a, b)| a.0 == b.0);
        (0..all.len())
            .filter(|&i| !same(i, i + 1) && !(i > 0 && same(i - 1, i)))
            .map(|i| all[i])
            .collect()
    }
}

/// Equal text in both books.
#[derive(Clone, Copy, Debug)]
struct Same {
    old: usize,
    new: usize,
    len: usize,
}

pub struct Realign {
    old: Text,
    new: Text,
    same: Vec<Same>,
    /// The share of the old text that is in the new file.
    pub shared: f32,
}

impl Realign {
    pub fn of(old: &Epub, new: &Epub) -> Self {
        let latin = old.lang.is_latin() && new.lang.is_latin();
        Self::between(Text::read(old), Text::read(new), latin)
    }

    fn between(old: Text, new: Text, latin: bool) -> Self {
        let run = if latin { RUN_LATIN } else { RUN };
        let long = old.letters.len().max(new.letters.len()) > ALL_RUNS;
        let mut same = common(&old, &new, run, if long { SAMPLE } else { 1 });
        let equal: usize = same.iter().map(|s| s.len).sum();
        let shared = equal as f32 / old.letters.len().max(1) as f32;
        if shared < CHANCE {
            same.clear()
        }
        Self {
            shared,
            old,
            new,
            same,
        }
    }

    pub fn chapters(&self) -> (usize, usize) {
        (self.old.chapters.len(), self.new.chapters.len())
    }

    /// The new file ends where the old one did, give or take an afterword. A
    /// book read to its end then still is.
    pub fn same_end(&self) -> bool {
        match self.old.letters.len() {
            0 => self.new.letters.is_empty(),
            n => {
                let last = self.old.chapter_of(n - 1);
                let (end, _) = self.letter(n - 1, last);
                self.new.letters.len().saturating_sub(end) <= AFTERWORD
            }
        }
    }

    /// The new chapter with exactly the text of an old one, for what goes with
    /// the text as it is, such as its recording.
    pub fn same_chapter(&self, spine: u32) -> Option<u32> {
        let old = self.old.chapters.get(spine as usize)?;
        let same = |c: &Chapter| c.hash == old.hash && c.len == old.len && c.len > 0;
        let there = self.place(spine, 0).spine;
        if same(self.new.chapters.get(there as usize)?) {
            return Some(there);
        }
        let mut all = self
            .new
            .chapters
            .iter()
            .enumerate()
            .filter(|(_, c)| same(c));
        let only = all.next()?.0;
        all.next().is_none().then_some(only as u32)
    }

    /// Where a place is now.
    pub fn place(&self, spine: u32, source: u32) -> Moved {
        if self.old.chapters.is_empty() || self.new.chapters.is_empty() {
            return Moved {
                spine: 0,
                source: 0,
                offset: 0,
                progress: 0.,
                found: Found::Rough,
            };
        }
        let last = self.old.chapters.len() - 1;
        let (spine, source) = if spine as usize > last {
            (last, self.old.chapters[last].len)
        } else {
            (spine as usize, source)
        };
        let own = self.old.letters_of(spine);
        let sources = &self.old.source[own.clone()];
        let next = own.start + sources.partition_point(|&s| s < source);
        // Behind the last letter of its chapter it stays with that letter.
        let behind = next == own.end && next > own.start;
        let (at, found) = self.letter(next - usize::from(behind), spine);
        self.moved(at, behind, found)
    }

    /// [`Self::place`] for a place in counted characters.
    pub fn counted_place(&self, spine: u32, offset: u64) -> Moved {
        let counted = |c: &Chapter| {
            let mut all = c.counted.iter().enumerate().filter(|(_, c)| **c);
            let at = all.nth(offset as usize).map(|(at, _)| at as u32);
            if offset == 0 { 0 } else { at.unwrap_or(c.len) }
        };
        let source = self.old.chapters.get(spine as usize).map_or(0, counted);
        self.place(spine, source)
    }

    /// Letter `at` of the new text as a place, or the end of that letter.
    fn moved(&self, at: usize, behind: bool, found: Found) -> Moved {
        let total = self.new.letters.len();
        let at = at.min(total.saturating_sub(1));
        let spine = self.new.chapter_of(at);
        let source = match self.new.source.get(at) {
            Some(&s) if behind => s + 1,
            // The start of a chapter is its start, with a picture before the text.
            Some(&s) if at > self.new.chapters[spine].start => s,
            _ => 0,
        };
        let chapter = &self.new.chapters[spine];
        let offset = chapter.counted[..source as usize].iter();
        let offset = offset.filter(|c| **c).count();
        let progress = match self.new.counted {
            0 => spine as f32 / self.new.chapters.len() as f32,
            all => (chapter.counted_before + offset) as f32 / all as f32,
        };
        Moved {
            spine: spine as u32,
            source,
            offset: offset as u32,
            progress,
            found,
        }
    }

    /// The new letter for an old one in chapter `spine`.
    fn letter(&self, at: usize, spine: usize) -> (usize, Found) {
        let next = self.same.partition_point(|s| s.old <= at);
        let before = next.checked_sub(1).map(|i| self.same[i]);
        if let Some(s) = before.filter(|s| at < s.old + s.len) {
            return (s.new + at - s.old, Found::Same);
        }
        let after = self.same.get(next).copied();
        let own = self.old.letters_of(spine);
        let here = before.is_some_and(|s| s.old + s.len > own.start)
            || after.is_some_and(|s| s.old < own.end);
        if !here && let Some(at) = self.by_title(at, spine) {
            return (at, Found::Rough);
        }
        let end = |s: Same| (s.old + s.len, s.new + s.len);
        let near = match (before.map(end), after.map(|s| (s.old, s.new))) {
            (Some((a, x)), Some((b, y))) => {
                let (gap, room) = (b - a, y - x);
                // About as long: rewritten. Otherwise text was put in or left
                // out, and the nearer side is the better guide.
                if room <= gap * 2 && gap <= room * 2 {
                    x + (at - a) * room / gap.max(1)
                } else if at - a <= b - at {
                    (x + at - a).min(y)
                } else {
                    y.saturating_sub(b - at).max(x)
                }
            }
            (Some((a, x)), None) => x + at - a,
            (None, Some((b, y))) => y.saturating_sub(b - at),
            (None, None) => return (self.by_number(at, spine), Found::Rough),
        };
        (near, if here { Found::Near } else { Found::Rough })
    }

    /// The same share of new chapter `to`.
    fn in_chapter(&self, at: usize, spine: usize, to: usize) -> usize {
        let (from, to) = (self.old.letters_of(spine), self.new.letters_of(to));
        to.start + (at - from.start.min(at)) * to.len() / from.len().max(1)
    }

    fn by_title(&self, at: usize, spine: usize) -> Option<usize> {
        let title = &self.old.chapters[spine].title;
        if title.is_empty() {
            return None;
        }
        let mut all = self.new.chapters.iter().enumerate();
        let mut all = all.by_ref().filter(|(_, c)| c.title == *title);
        let to = all.next()?.0;
        let only = all.next().is_none();
        only.then(|| self.in_chapter(at, spine, to))
    }

    fn by_number(&self, at: usize, spine: usize) -> usize {
        if let Some(at) = self.by_title(at, spine) {
            at
        } else if self.old.chapters.len() == self.new.chapters.len() {
            self.in_chapter(at, spine, spine)
        } else {
            let share = at as f64 / self.old.letters.len().max(1) as f64;
            (share * self.new.letters.len() as f64) as usize
        }
    }

    /// Where a saved passage or a bookmark is now, in UTF-16 offsets. Passages
    /// saved by early versions have no offsets, only their text.
    pub fn passage(&self, spine: u32, start: u32, end: u32, text: Option<&str>) -> MovedPassage {
        let known = (spine as usize) < self.old.chapters.len();
        let source = |utf16| match known {
            true => self.old.source_of_utf16(spine as usize, utf16),
            false => 0,
        };
        let from = self.place(spine, source(start));
        if self.new.chapters.is_empty() {
            return MovedPassage {
                spine: 0,
                start: 0,
                end: 0,
                found: false,
            };
        }
        let there = from.spine as usize;
        let query: Vec<char> = text.unwrap_or("").chars().filter_map(letter).collect();
        if let Some(at) = self.find(&query, there, from.source) {
            let first = self.new.chapter_of(at);
            let last = at + query.len() - 1;
            // A chapter may have been split inside it.
            let last = last.min(self.new.letters_of(first).end - 1);
            return MovedPassage {
                spine: first as u32,
                start: self.new.utf16_of_source(first, self.new.source[at]),
                end: self.new.utf16_of_source(first, self.new.source[last] + 1),
                found: true,
            };
        }
        let start_now = self.new.utf16_of_source(there, from.source);
        let end_now = if end > start {
            let to = self.place(spine, source(end));
            let chapter = self.new.chapters[there].len;
            let to = if to.spine == from.spine {
                to.source
            } else {
                chapter
            };
            self.new.utf16_of_source(there, to).max(start_now)
        } else {
            start_now
        };
        MovedPassage {
            spine: from.spine,
            start: start_now,
            end: end_now,
            // A bookmark has no text to look for.
            found: query.is_empty() && from.found != Found::Rough,
        }
    }

    /// [`Self::passage`] for all of a book: spine, start, end and text of each.
    /// Bookmarks that end up at the same spot stay apart, as two items at one
    /// spot count as one.
    pub fn passages<'a>(
        &self,
        items: impl IntoIterator<Item = (u32, u32, u32, Option<&'a str>)>,
    ) -> Vec<MovedPassage> {
        let mut taken = HashSet::new();
        let one = |(spine, start, end, text): (u32, u32, u32, Option<&'a str>)| {
            let mut m = self.passage(spine, start, end, text);
            while !taken.insert((m.spine, m.start, m.end, text)) {
                m.start += 1;
                m.end = m.end.max(m.start)
            }
            m
        };
        items.into_iter().map(one).collect()
    }

    /// The letters nearest to a place, first close by, then anywhere.
    fn find(&self, query: &[char], spine: usize, source: u32) -> Option<usize> {
        if query.is_empty() {
            return None;
        }
        let own = self.new.letters_of(spine);
        let sources = &self.new.source[own.clone()];
        let from = own.start + sources.partition_point(|&s| s < source);
        let nearest = |within: Range<usize>| {
            let hit = |(at, run): (usize, &[char])| (run == query).then_some(within.start + at);
            let runs = self.new.letters[within.clone()].windows(query.len());
            runs.enumerate()
                .filter_map(hit)
                .min_by_key(|at| at.abs_diff(from))
        };
        let total = self.new.letters.len();
        let close = own.start.min(from.saturating_sub(NEAR))..own.end.max(from + NEAR).min(total);
        // A word or two are somewhere in every book.
        let anywhere = || (query.len() >= RUN).then(|| nearest(0..total)).flatten();
        nearest(close).or_else(anywhere)
    }
}

/// The equal texts of two books, in the order of both.
fn common(old: &Text, new: &Text, run: usize, sample: u64) -> Vec<Same> {
    let there: HashMap<u64, u32, rustc_hash::FxBuildHasher> =
        new.single_runs(run, sample).into_iter().collect();
    let (a, b) = (&old.letters, &new.letters);
    let mut pairs: Vec<(u32, u32)> = old
        .single_runs(run, sample)
        .into_iter()
        .filter_map(|(hash, at)| Some((at, *there.get(&hash)?)))
        .filter(|&(x, y)| a[x as usize..][..run] == b[y as usize..][..run])
        .collect();
    drop(there);
    pairs.sort_unstable();
    let mut out: Vec<Same> = vec![];
    for (x, y) in rising(&pairs) {
        let (mut x, mut y) = (x as usize, y as usize);
        let (from, to) = out
            .last()
            .map_or((0, 0), |s| (s.old + s.len, s.new + s.len));
        if x < from || y < to {
            // Inside the last one, or against it.
            continue;
        }
        let mut len = run;
        while x + len < a.len() && y + len < b.len() && a[x + len] == b[y + len] {
            len += 1
        }
        while x > from && y > to && a[x - 1] == b[y - 1] {
            (x, y, len) = (x - 1, y - 1, len + 1)
        }
        out.push(Same {
            old: x,
            new: y,
            len,
        })
    }
    out
}

/// The longest series of pairs that rises on both sides.
fn rising(pairs: &[(u32, u32)]) -> Vec<(u32, u32)> {
    // The last pair of the best series of each length, and each pair's previous.
    let mut ends: Vec<usize> = vec![];
    let mut before = vec![usize::MAX; pairs.len()];
    for (i, p) in pairs.iter().enumerate() {
        let n = ends.partition_point(|&e| pairs[e].1 < p.1);
        if n > 0 {
            before[i] = ends[n - 1]
        }
        if n == ends.len() {
            ends.push(i)
        } else {
            ends[n] = i
        }
    }
    let mut out = vec![];
    let mut at = ends.last().copied().unwrap_or(usize::MAX);
    while at != usize::MAX {
        out.push(pairs[at]);
        at = before[at]
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests;

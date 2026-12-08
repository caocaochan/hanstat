//! Laying out a chapter's styled tree into pages.
//!
//! egui shapes and draws the text; line breaking, justification and the
//! block flow are done here. egui's own wrapping breaks before 「 and after
//! 《 and drops leading ideographic spaces when justifying, so each line is
//! measured, broken by East Asian rules (no 、。，」… at the start of a line,
//! no 「《“ at the end, —— and …… never split) and laid out as one galley
//! per run, with the justification as letter spacing.
//!
//! Pages are cut between lines (and images), after the whole chapter has
//! been laid out as one column of the page's width.

use super::fonts::Installed;
use super::images::Images;
use super::style::{Align, Family, Len, LineStyle, Style, VAlign, WordBreak};
use super::tree::{Block, BlockKind, Chapter, Child, Img, Inline, StyleId};
use eframe::egui::epaint::text::{FontsView, LayoutJob, TextFormat};
use eframe::egui::{Color32, FontId, Galley, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Popup-only surface and border colours for harmonising dictionary chips and
/// borders with the active theme; `None` for EPUB pages (keeps book layout
/// byte-identical).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PopupColors {
    pub(super) surface: Color32,
    pub(super) border: Color32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Params {
    /// The reader's text size, in points.
    pub(super) base: f32,
    pub(super) content_w: f32,
    pub(super) page_h: f32,
    /// Lines are at least this many times their font size apart.
    pub(super) line_spacing: f32,
    /// The space between text paragraphs, in text heights, in place of the
    /// book's margins; `None`: as the book sets it.
    pub(super) paragraph_spacing: Option<f32>,
    /// Punctuation marks side by side share room (。」 takes one and a half
    /// characters), and a line may end in a squeezed mark instead of pushing
    /// a character down to the next line.
    pub(super) squeeze_punct: bool,
    /// A quarter em between Chinese and Latin letters or digits.
    pub(super) latin_gap: bool,
    pub(super) fonts: Installed,
    pub(super) serif_default: bool,
    pub(super) text: Color32,
    pub(super) link: Color32,
    pub(super) rule: Color32,
    /// The page the text is drawn on; on a `dark` one the book's colours
    /// that would be hard to read there are turned light.
    pub(super) page: Color32,
    pub(super) dark: bool,
    /// Traditional East Asian vertical layout (`vertical-rl`): columns run
    /// top to bottom and progress right to left.
    pub(super) vertical: bool,
    /// Set for dictionary popups; `None` for book pages.
    pub(super) popup: Option<PopupColors>,
    /// Where lines of a Korean book may break.
    pub(super) ko_breaks: KoBreaks,
    pub(super) ko_indent: KoIndent,
}

/// Where lines of Korean text may break (KLREQ §7.1.1, UAX #14 §8): between
/// any two syllables (음절), or only at spaces (어절). Auto: as the book's
/// `word-break` says, else syllables in justified paragraphs and spaces in
/// ragged ones, as UAX #14 describes Korean books and magazines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum KoBreaks {
    #[default]
    Auto,
    Syllables,
    Words,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum KoIndent {
    #[default]
    None,
    EveryParagraph,
    AfterHeading,
}

/// A letter of a Korean word: a Hangul syllable or a Hanja.
fn ko_letter(c: char) -> bool {
    hanstat::dict::hangul::is_syllable(c) || hanstat::chars::is_han(c)
}

/// Curly quotes, the ellipsis and the dash: in Korean text, proportional
/// Western marks, not CJK ones.
fn western_mark(c: char) -> bool {
    matches!(c, '\u{2018}'..='\u{201F}' | '\u{2026}' | '\u{2014}')
}

fn emphasis_character(c: char) -> bool {
    use unicode_general_category::{GeneralCategory::*, get_general_category};
    use unicode_normalization::char::decompose_compatible;
    match get_general_category(c) {
        Control | Format | Unassigned | LineSeparator | ParagraphSeparator | SpaceSeparator => {
            false
        }
        ClosePunctuation | ConnectorPunctuation | DashPunctuation | FinalPunctuation
        | InitialPunctuation | OpenPunctuation | OtherPunctuation => {
            let mut symbol = false;
            decompose_compatible(c, |c| symbol |= "#%‰‱٪؉؊&⁊@§¶⁋⁓〽".contains(c));
            symbol
        }
        _ => true,
    }
}

/// A break between `a` and `b` falls inside a Korean word (no space).
fn mid_word(a: &Atom, b: &Atom) -> bool {
    a.kind == AKind::Char
        && b.kind == AKind::Char
        && ko_letter(a.ch)
        && ko_letter(b.ch)
        && (hanstat::dict::hangul::is_syllable(a.ch) || hanstat::dict::hangul::is_syllable(b.ch))
}

/// A line may break between `a` and `b` in Korean text: at spaces, beside
/// pictures and CJK punctuation, and, with `syllables`, between two
/// letters of a word (KLREQ §7.1.2–7.1.4 prohibitions kept).
fn ko_break_ok(a: &Atom, b: &Atom, ws_wraps: bool, syllables: bool) -> bool {
    if !ws_wraps || b.tcy == TCY_REST || b.continuation {
        return false;
    }
    if a.ruby.is_some() && a.ruby == b.ruby {
        return false;
    }
    if b.ch == ' ' {
        return false;
    }
    if a.ch == ' ' || a.ch == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b.ch) || NO_END.contains(a.ch) || b.ch == '·' {
        return false;
    }
    if paired(a, b) {
        return false;
    }
    if matches!(a.kind, AKind::Image(_)) || matches!(b.kind, AKind::Image(_)) {
        return true;
    }
    if ko_letter(a.ch) && ko_letter(b.ch) {
        return syllables;
    }
    let cjk_mark = |c: char| cjk(c) && !western_mark(c) && !ko_letter(c);
    if cjk_mark(a.ch) || cjk_mark(b.ch) {
        return true;
    }
    a.ch == '-' && b.ch.is_alphanumeric()
}

pub(super) enum Item {
    Text {
        pos: Pos2,
        galley: Arc<Galley>,
        /// Clockwise rotation in radians (0.0 horizontal/upright, π/2 sideways).
        angle: f32,
        /// Synthetic bold: the bold runs again, shifted by this offset.
        faux: Option<(Arc<Galley>, Vec2)>,
    },
    Image {
        rect: Rect,
        path: String,
    },
    Fill {
        rect: Rect,
        color: Color32,
        /// Rounded corners.
        radius: f32,
    },
    /// An outline with rounded corners (an inline box's border).
    Frame {
        rect: Rect,
        radius: f32,
        width: f32,
        color: Color32,
    },
    Line {
        a: Pos2,
        b: Pos2,
        width: f32,
        color: Color32,
        style: LineStyle,
    },
}

/// Something that is never split between pages: a line, an image, a rule.
struct Unit {
    top: f32,
    bottom: f32,
    items: Range<usize>,
    break_before: bool,
    image_only: bool,
    /// Characters of the chapter before it.
    text: usize,
    /// Counted letters of the chapter before it (reading stats,
    /// [`Chapter::counts`]).
    han: u32,
    /// DuChinese translation block id, when this line is blurred until clicked.
    spoiler: Option<u32>,
    /// The paragraph a line of text belongs to (0: not a line of text).
    para: u32,
    /// The paragraph's first line.
    para_first: bool,
    /// The paragraph's last line.
    para_last: bool,
    /// Part of a heading: kept on the page of what follows it.
    heading: bool,
    /// A line of body text, on the line grid.
    body: bool,
}

/// What [`Flow::push_unit`] needs to know about a line of text.
#[derive(Clone, Copy)]
struct LineMeta {
    para: u32,
    first: bool,
    body: bool,
}

pub(super) struct Page {
    pub(super) y0: f32,
    units: Range<usize>,
    /// A lone image: centred on the page.
    pub(super) center: bool,
}

pub(super) struct Link {
    pub(super) rect: Rect,
    pub(super) target: u32,
    unit: usize,
}

/// One word-sized blur blob inside a [`Spoiler`] line.
#[derive(Clone, Copy)]
pub(super) struct SpoilerBlob {
    pub(super) rect: Rect,
    /// Relative opacity weight (`0.7..=1.0`) so consecutive words undulate like blurred text.
    pub(super) weight: f32,
}

/// One visual line of a blurred DuChinese translation paragraph.
pub(super) struct Spoiler {
    /// Click/hover target (flow coordinates).
    pub(super) rect: Rect,
    /// Font size of this line, used to scale the Gaussian feather width.
    pub(super) font_px: f32,
    /// Per-word boxes painted as smooth Gaussian-feathered clouds while blurred.
    pub(super) blobs: Vec<SpoilerBlob>,
    pub(super) id: u32,
    unit: usize,
}

/// Where a line's characters are, for finding the one under the pointer.
/// Its characters are `start..start + len` of [`Hits`]' arrays.
#[derive(Clone, Copy, Debug)]
pub(super) struct HitLine {
    /// The line box.
    pub(super) top: f32,
    pub(super) bottom: f32,
    /// The text's own height in it (a highlight's top and bottom).
    pub(super) glyph_top: f32,
    pub(super) glyph_bottom: f32,
    unit: usize,
    start: u32,
    len: u32,
}

/// The characters of a laid-out chapter: lines in layout order, and for each
/// character its left edge, advance and index in [`Chapter::chars`]
/// (increasing through the chapter).
#[derive(Default)]
pub(super) struct Hits {
    pub(super) lines: Vec<HitLine>,
    x: Vec<f32>,
    w: Vec<f32>,
    src: Vec<u32>,
    /// Its size, and the middle of its em box across the line: where the
    /// character itself is, wherever its font puts it in the line box.
    em: Vec<f32>,
    mid: Vec<f32>,
}

/// The em boxes of a run of characters on one line, together.
pub(super) struct SpanBox {
    pub(super) rect: Rect,
    /// The largest character's size.
    pub(super) em: f32,
}

/// From a Chinese character's baseline up to the middle of its em box, in
/// ems (the box reaches from 0.12 under the baseline to 0.88 over it).
const EM_MID: f32 = 0.38;

pub(super) struct ChapterLayout {
    pub(super) items: Vec<Item>,
    units: Vec<Unit>,
    /// Backgrounds and borders, which may cross pages: (block_start, block_end, item).
    decos: Vec<(f32, f32, usize)>,
    pub(super) pages: Vec<Page>,
    pub(super) anchors: HashMap<String, usize>,
    pub(super) links: Vec<Link>,
    pub(super) spoilers: Vec<Spoiler>,
    pub(super) hits: Hits,
    /// Characters of text laid out in the chapter (the unit of [`Unit::text`]).
    pub(super) text_total: usize,
    /// Chinese characters laid out in the chapter.
    pub(super) han_total: u32,
    /// Laid out in `vertical-rl` mode.
    pub(super) vertical: bool,
    /// Content width used when laying out (for right-edge alignment in vertical mode).
    content_w: f32,
    #[cfg(test)]
    pub(super) ko_stats: KoStats,
}

impl ChapterLayout {
    /// Chinese characters of the chapter before `page` (the whole chapter
    /// past its last page).
    pub(super) fn page_han(&self, page: usize) -> u32 {
        self.pages
            .get(page)
            .and_then(|p| self.units.get(p.units.start))
            .map_or(self.han_total, |u| u.han)
    }

    /// Characters of text laid out on `page`.
    pub(super) fn page_text_len(&self, page: usize) -> usize {
        let start = self.page_offset(page);
        let end = self
            .pages
            .get(page + 1)
            .and_then(|p| self.units.get(p.units.start))
            .map_or(self.text_total, |u| u.text);
        end.saturating_sub(start)
    }

    /// The page holding the text at `offset` characters.
    pub(super) fn page_of_offset(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let Some(mut p) = self.pages.iter().rposition(|p| {
            self.units
                .get(p.units.start)
                .is_some_and(|u| u.text <= offset)
        }) else {
            return 0;
        };
        // If `offset` lands on trailing zero-text pages (e.g. end-of-chapter
        // illustrations), stay on the first of them rather than jumping to the last.
        if self.page_offset(p) == offset && self.page_text_len(p) == 0 {
            while p > 0 && self.page_offset(p - 1) == offset {
                p -= 1;
            }
        }
        p
    }

    pub(super) fn page_offset(&self, page: usize) -> usize {
        self.pages
            .get(page)
            .and_then(|p| self.units.get(p.units.start))
            .map_or(0, |u| u.text)
    }

    fn page_of_unit(&self, unit: usize) -> usize {
        self.pages
            .iter()
            .position(|p| p.units.contains(&unit) || p.units.start > unit)
            .unwrap_or(self.pages.len().saturating_sub(1))
    }

    pub(super) fn page_of_anchor(&self, id: &str) -> Option<usize> {
        self.anchors.get(id).map(|u| self.page_of_unit(*u))
    }

    /// The flow → page offset for `page`, without collecting its items.
    pub(super) fn page_shift(&self, page: usize) -> Vec2 {
        let Some(p) = self.pages.get(page) else {
            return Vec2::ZERO;
        };
        if self.vertical {
            vec2(self.content_w + p.y0, 0.0)
        } else {
            vec2(0.0, -p.y0)
        }
    }

    /// The height of the whole flow (a popup entry: one long page).
    pub(super) fn flow_height(&self) -> f32 {
        self.units.last().map_or(0.0, |u| u.bottom)
    }

    /// The page's used height (for centring a lone image).
    pub(super) fn page_height(&self, page: usize) -> f32 {
        self.pages.get(page).map_or(0.0, |p| {
            self.units[p.units.end - 1].bottom - self.units[p.units.start].top
        })
    }

    /// Items of a page with each item's spoiler id (if any).
    pub(super) fn page_render_items(&self, page: usize) -> Vec<(usize, Option<u32>)> {
        let Some(p) = self.pages.get(page) else {
            return Vec::new();
        };
        let first = &self.units[p.units.start];
        let last = &self.units[p.units.end - 1];
        let mut out: Vec<(usize, Option<u32>)> = self
            .decos
            .iter()
            .filter(|(t, b, _)| *b > first.top && *t < last.bottom)
            .map(|d| (d.2, None))
            .collect();
        for u in &self.units[p.units.clone()] {
            for idx in u.items.clone() {
                out.push((idx, u.spoiler));
            }
        }
        out
    }

    pub(super) fn page_spoilers(&self, page: usize) -> std::slice::Iter<'_, Spoiler> {
        let Some(p) = self.pages.get(page) else {
            return [].iter();
        };
        let a = self.spoilers.partition_point(|s| s.unit < p.units.start);
        let z = self.spoilers.partition_point(|s| s.unit < p.units.end);
        self.spoilers[a..z].iter()
    }

    pub(super) fn page_links(&self, page: usize) -> std::slice::Iter<'_, Link> {
        let Some(p) = self.pages.get(page) else {
            return [].iter();
        };
        let a = self.links.partition_point(|l| l.unit < p.units.start);
        let z = self.links.partition_point(|l| l.unit < p.units.end);
        self.links[a..z].iter()
    }

    /// The lines of `page`, as a range of [`Hits::lines`].
    fn page_lines(&self, page: usize) -> Range<usize> {
        let Some(p) = self.pages.get(page) else {
            return 0..0;
        };
        let lines = &self.hits.lines;
        let a = lines.partition_point(|l| l.unit < p.units.start);
        let z = lines.partition_point(|l| l.unit < p.units.end);
        a..z
    }

    /// The character at `p` (flow coordinates) on `page`: its index in
    /// [`Chapter::chars`]. Only a point on a character's own box counts.
    pub(super) fn char_at(&self, page: usize, p: Pos2) -> Option<u32> {
        let (b, inline) = if self.vertical {
            (-p.x, p.y)
        } else {
            (p.y, p.x)
        };
        let h = &self.hits;
        let lines = &h.lines[self.page_lines(page)];
        let i = lines.partition_point(|l| l.bottom <= b);
        let l = lines.get(i).filter(|l| l.top <= b)?;
        let (a, z) = (l.start as usize, (l.start + l.len) as usize);
        let k = a + h.x[a..z].partition_point(|x| *x <= inline);
        let k = k.checked_sub(1).filter(|k| *k >= a)?;
        (inline < h.x[k] + h.w[k]).then_some(h.src[k])
    }

    /// The chapter-text boundary nearest the pointer, including in the margins.
    pub(super) fn caret_near(&self, page: usize, p: Pos2) -> Option<u32> {
        let (b, inline) = if self.vertical {
            (-p.x, p.y)
        } else {
            (p.y, p.x)
        };
        let h = &self.hits;
        let lines = &h.lines[self.page_lines(page)];
        let first = lines.first()?;
        let last = lines.last()?;
        if b < first.top {
            return Some(h.src[first.start as usize]);
        }
        if b >= last.bottom {
            return Some(h.src[(last.start + last.len - 1) as usize] + 1);
        }
        let i = lines.partition_point(|l| l.bottom <= b);
        let mut line = &lines[i];
        if i > 0 && b - lines[i - 1].bottom < line.top - b {
            line = &lines[i - 1];
        }
        let a = line.start as usize;
        let z = (line.start + line.len) as usize;
        let k = a + h.x[a..z].partition_point(|x| *x <= inline);
        if k == a {
            return Some(h.src[a]);
        }
        let prev = k - 1;
        let right = h.x[prev] + h.w[prev];
        if inline < (h.x[prev] + right) * 0.5 {
            return Some(h.src[prev]);
        }
        if k < z && h.x[k] - inline < inline - right {
            return Some(h.src[k]);
        }
        Some(h.src[prev] + 1)
    }

    /// Whether the range includes any laid-out characters on this page.
    pub(super) fn shows_text(&self, page: usize, src: &Range<u32>) -> bool {
        let h = &self.hits;
        let lines = &h.lines[self.page_lines(page)];
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return false;
        };
        let chars = &h.src[first.start as usize..(last.start + last.len) as usize];
        chars
            .get(chars.partition_point(|x| *x < src.start))
            .is_some_and(|x| *x < src.end)
    }

    /// The page holding character `src` of [`Chapter::chars`], or the first
    /// character laid out after it; `None` past the last one.
    pub(super) fn page_of_src(&self, src: u32) -> Option<usize> {
        let h = &self.hits;
        let k = h.src.partition_point(|x| *x < src);
        if k >= h.src.len() {
            return None;
        }
        let i = h.lines.partition_point(|l| (l.start + l.len) as usize <= k);
        h.lines.get(i).map(|l| self.page_of_unit(l.unit))
    }

    /// The first character on `page` (its index in [`Chapter::chars`]).
    pub(super) fn page_first_src(&self, page: usize) -> Option<u32> {
        let h = &self.hits;
        h.lines[self.page_lines(page)]
            .iter()
            .find(|l| l.len > 0)
            .map(|l| h.src[l.start as usize])
    }

    /// The characters on `page`: from its first to after its last.
    pub(super) fn page_src(&self, page: usize) -> Range<u32> {
        let h = &self.hits;
        let lines = &h.lines[self.page_lines(page)];
        let mut full = lines.iter().filter(|l| l.len > 0);
        let Some(first) = full.next() else {
            return 0..0;
        };
        let last = full.next_back().unwrap_or(first);
        h.src[first.start as usize]..h.src[(last.start + last.len - 1) as usize] + 1
    }

    /// Where the characters of many ranges (in order, not overlapping) are on
    /// `page`, in one pass over it: a [`SpanBox`] for each line a range is on,
    /// with the range's value.
    pub(super) fn span_boxes<T: Copy>(
        &self,
        page: usize,
        spans: &[(Range<u32>, T)],
        mut f: impl FnMut(T, SpanBox),
    ) {
        let h = &self.hits;
        let mut k = 0;
        for l in &h.lines[self.page_lines(page)] {
            let (a, z) = (l.start as usize, (l.start + l.len) as usize);
            let s = &h.src[a..z];
            let (Some(&first), Some(&last)) = (s.first(), s.last()) else {
                continue;
            };
            while spans.get(k).is_some_and(|(r, _)| r.end <= first) {
                k += 1;
            }
            for (r, v) in &spans[k..] {
                if r.start > last {
                    break;
                }
                let i = a + s.partition_point(|x| *x < r.start);
                let j = a + s.partition_point(|x| *x < r.end);
                if i < j {
                    let (mut top, mut bottom, mut em) = (f32::MAX, f32::MIN, 0.0f32);
                    for c in i..j {
                        top = top.min(h.mid[c] - h.em[c] * 0.5);
                        bottom = bottom.max(h.mid[c] + h.em[c] * 0.5);
                        em = em.max(h.em[c]);
                    }
                    let (from, to) = (h.x[i], h.x[j - 1] + h.w[j - 1]);
                    let rect = if self.vertical {
                        Rect::from_min_max(pos2(-bottom, from), pos2(-top, to))
                    } else {
                        Rect::from_min_max(pos2(from, top), pos2(to, bottom))
                    };
                    f(*v, SpanBox { rect, em });
                }
            }
        }
    }

    /// The box of characters `i..j` (of [`Hits`]' arrays) of line `l`.
    fn line_rect(&self, l: &HitLine, i: usize, j: usize) -> Rect {
        let h = &self.hits;
        let (from, to) = (h.x[i], h.x[j - 1] + h.w[j - 1]);
        if self.vertical {
            Rect::from_min_max(pos2(-l.glyph_bottom, from), pos2(-l.glyph_top, to))
        } else {
            Rect::from_min_max(pos2(from, l.glyph_top), pos2(to, l.glyph_bottom))
        }
    }

    /// The boxes (flow coordinates) of the characters `src` of
    /// [`Chapter::chars`] that are on `page`, one per line.
    pub(super) fn char_rects(&self, page: usize, src: Range<u32>) -> Vec<Rect> {
        let h = &self.hits;
        let mut out = Vec::new();
        for l in &h.lines[self.page_lines(page)] {
            let (a, z) = (l.start as usize, (l.start + l.len) as usize);
            let s = &h.src[a..z];
            let i = a + s.partition_point(|x| *x < src.start);
            let j = a + s.partition_point(|x| *x < src.end);
            if i < j {
                out.push(self.line_rect(l, i, j));
            }
        }
        out
    }

    /// Range of [`Unit`]s whose vertical extent overlaps `[y0, y1]` (horizontal flow).
    fn flow_units_in_y(&self, y0: f32, y1: f32) -> Range<usize> {
        if self.units.is_empty() || y1 <= y0 {
            return 0..0;
        }
        let a = self.units.partition_point(|u| u.bottom <= y0);
        let z = self.units.partition_point(|u| u.top < y1);
        a.min(z)..z
    }

    /// Range of [`Hits::lines`] overlapping `[y0, y1]` (horizontal flow).
    fn flow_lines_in_y(&self, y0: f32, y1: f32) -> Range<usize> {
        let lines = &self.hits.lines;
        if lines.is_empty() || y1 <= y0 {
            return 0..0;
        }
        let a = lines.partition_point(|l| l.bottom <= y0);
        let z = lines.partition_point(|l| l.top < y1);
        a.min(z)..z
    }

    /// Top visible unit index at continuous scroll position `y`.
    pub(super) fn flow_unit_at_y(&self, y: f32) -> usize {
        if self.units.is_empty() || y <= 0.0 {
            return 0;
        }
        let idx = self
            .units
            .partition_point(|u| u.top + (u.bottom - u.top) * 0.5 < y);
        idx.min(self.units.len() - 1)
    }

    /// Text character offset at continuous scroll position `y`.
    pub(super) fn flow_offset_at_y(&self, y: f32) -> usize {
        self.units.get(self.flow_unit_at_y(y)).map_or(0, |u| u.text)
    }

    /// Counted characters before the top visible unit at `y`.
    pub(super) fn flow_han_at_y(&self, y: f32) -> u32 {
        self.units
            .get(self.flow_unit_at_y(y))
            .map_or(self.han_total, |u| u.han)
    }

    /// Counted characters through the bottom of the visible viewport `y_bottom`.
    pub(super) fn flow_han_through_y(&self, y_bottom: f32) -> u32 {
        if self.units.is_empty() {
            return self.han_total;
        }
        let next = self.units.partition_point(|u| u.top < y_bottom);
        self.units.get(next).map_or(self.han_total, |u| u.han)
    }

    /// Flow Y coordinate for text character `offset`.
    pub(super) fn flow_y_of_offset(&self, offset: usize) -> f32 {
        if offset == 0 || self.units.is_empty() {
            return 0.0;
        }
        let mut idx = self
            .units
            .partition_point(|u| u.text <= offset)
            .saturating_sub(1);
        while idx > 0 && self.units[idx].text == offset && self.units[idx - 1].text == offset {
            idx -= 1;
        }
        self.units[idx].top.max(0.0)
    }

    /// Flow Y coordinate for source character `src`.
    pub(super) fn flow_y_of_src(&self, src: u32) -> Option<f32> {
        let h = &self.hits;
        let k = h.src.partition_point(|x| *x < src);
        if k >= h.src.len() {
            return None;
        }
        let i = h.lines.partition_point(|l| (l.start + l.len) as usize <= k);
        let l = h.lines.get(i)?;
        self.units.get(l.unit).map(|u| u.top.max(0.0))
    }

    /// Flow Y coordinate for chapter anchor `id`.
    pub(super) fn flow_y_of_anchor(&self, id: &str) -> Option<f32> {
        let &u = self.anchors.get(id)?;
        self.units.get(u).map(|u| u.top.max(0.0))
    }

    /// First laid-out source character at or below continuous scroll position `y`.
    pub(super) fn flow_first_src_at_y(&self, y: f32) -> Option<u32> {
        let h = &self.hits;
        let i = h
            .lines
            .partition_point(|l| l.top + (l.bottom - l.top) * 0.5 < y);
        h.lines[i..]
            .iter()
            .find(|l| l.len > 0)
            .map(|l| h.src[l.start as usize])
    }

    /// Range of laid-out source characters visible within `[y0, y1]`.
    pub(super) fn flow_src_in_y(&self, y0: f32, y1: f32) -> Range<u32> {
        let h = &self.hits;
        let lines = &h.lines[self.flow_lines_in_y(y0, y1)];
        let mut full = lines.iter().filter(|l| l.len > 0);
        let Some(first) = full.next() else {
            return 0..0;
        };
        let last = full.next_back().unwrap_or(first);
        h.src[first.start as usize]..h.src[(last.start + last.len - 1) as usize] + 1
    }

    /// Contiguous range of paginated [`Page`] indices overlapping `[y0, y1]`.
    pub(super) fn flow_visible_pages(&self, y0: f32, y1: f32) -> Range<usize> {
        if self.pages.is_empty() || self.units.is_empty() || y1 <= y0 {
            return 0..0;
        }
        let a = self
            .pages
            .partition_point(|p| self.units[p.units.end - 1].bottom <= y0);
        let z = self
            .pages
            .partition_point(|p| self.units[p.units.start].top < y1);
        a.min(z)..z
    }

    /// Visit items visible in `[y0, y1]` with each item's spoiler id (if any) without allocating.
    pub(super) fn for_each_flow_render_item(
        &self,
        y0: f32,
        y1: f32,
        mut f: impl FnMut(usize, Option<u32>),
    ) {
        let range = self.flow_units_in_y(y0, y1);
        if range.is_empty() {
            return;
        }
        for &(t, b, idx) in &self.decos {
            if b > y0 && t < y1 {
                f(idx, None);
            }
        }
        for u in &self.units[range] {
            for idx in u.items.clone() {
                f(idx, u.spoiler);
            }
        }
    }

    pub(super) fn flow_spoilers(&self, y0: f32, y1: f32) -> std::slice::Iter<'_, Spoiler> {
        let range = self.flow_units_in_y(y0, y1);
        if range.is_empty() {
            return [].iter();
        }
        let a = self.spoilers.partition_point(|s| s.unit < range.start);
        let z = self.spoilers.partition_point(|s| s.unit < range.end);
        self.spoilers[a..z].iter()
    }

    pub(super) fn flow_links(&self, y0: f32, y1: f32) -> std::slice::Iter<'_, Link> {
        let range = self.flow_units_in_y(y0, y1);
        if range.is_empty() {
            return [].iter();
        }
        let a = self.links.partition_point(|l| l.unit < range.start);
        let z = self.links.partition_point(|l| l.unit < range.end);
        self.links[a..z].iter()
    }

    /// The character at flow point `p` anywhere in a horizontal chapter.
    pub(super) fn flow_char_at(&self, p: Pos2) -> Option<u32> {
        let h = &self.hits;
        let i = h.lines.partition_point(|l| l.bottom <= p.y);
        let l = h.lines.get(i).filter(|l| l.top <= p.y)?;
        let (a, z) = (l.start as usize, (l.start + l.len) as usize);
        let k = a + h.x[a..z].partition_point(|x| *x <= p.x);
        let k = k.checked_sub(1).filter(|k| *k >= a)?;
        (p.x < h.x[k] + h.w[k]).then_some(h.src[k])
    }

    /// Caret boundary nearest flow point `p` within visible lines `[y0, y1]`.
    pub(super) fn flow_caret_near(&self, p: Pos2, y0: f32, y1: f32) -> Option<u32> {
        let h = &self.hits;
        let lines = &h.lines[self.flow_lines_in_y(y0, y1)];
        let first = lines.first()?;
        let last = lines.last()?;
        if p.y < first.top {
            return Some(h.src[first.start as usize]);
        }
        if p.y >= last.bottom {
            return Some(h.src[(last.start + last.len - 1) as usize] + 1);
        }
        let i = lines.partition_point(|l| l.bottom <= p.y);
        let mut line = &lines[i];
        if i > 0 && p.y - lines[i - 1].bottom < line.top - p.y {
            line = &lines[i - 1];
        }
        let a = line.start as usize;
        let z = (line.start + line.len) as usize;
        let k = a + h.x[a..z].partition_point(|x| *x <= p.x);
        if k == a {
            return Some(h.src[a]);
        }
        let prev = k - 1;
        let right = h.x[prev] + h.w[prev];
        if p.x < (h.x[prev] + right) * 0.5 {
            return Some(h.src[prev]);
        }
        if k < z && h.x[k] - p.x < p.x - right {
            return Some(h.src[k]);
        }
        Some(h.src[prev] + 1)
    }

    /// Flow boxes of `src` visible within `[y0, y1]`, one per line.
    pub(super) fn flow_char_rects(&self, y0: f32, y1: f32, src: Range<u32>) -> Vec<Rect> {
        let h = &self.hits;
        let mut out = Vec::new();
        for l in &h.lines[self.flow_lines_in_y(y0, y1)] {
            let (a, z) = (l.start as usize, (l.start + l.len) as usize);
            let s = &h.src[a..z];
            let i = a + s.partition_point(|x| *x < src.start);
            let j = a + s.partition_point(|x| *x < src.end);
            if i < j {
                out.push(self.line_rect(l, i, j));
            }
        }
        out
    }

    /// Whether `src` intersects any laid-out line in `[y0, y1]`.
    pub(super) fn flow_shows_text(&self, y0: f32, y1: f32, src: &Range<u32>) -> bool {
        let h = &self.hits;
        let lines = &h.lines[self.flow_lines_in_y(y0, y1)];
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return false;
        };
        let chars = &h.src[first.start as usize..(last.start + last.len) as usize];
        chars
            .get(chars.partition_point(|x| *x < src.start))
            .is_some_and(|x| *x < src.end)
    }

    /// Total laid-out characters on `page` (for VN typewriter reveal).
    pub(super) fn page_char_count(&self, page: usize) -> usize {
        self.hits.lines[self.page_lines(page)]
            .iter()
            .map(|l| l.len as usize)
            .sum()
    }

    /// Disjoint flow-coordinate clip rectangles revealing the first `count`
    /// laid-out characters on `page` (whole glyphs at a time), bounded by
    /// `bounds` (in flow coordinates). Returns `None` once every character on
    /// `page` is revealed.
    pub(super) fn reveal_clips(
        &self,
        page: usize,
        count: usize,
        bounds: Rect,
    ) -> Option<Vec<Rect>> {
        let lines = &self.hits.lines[self.page_lines(page)];
        let total: usize = lines.iter().map(|l| l.len as usize).sum();
        if count >= total {
            return None;
        }
        if count == 0 {
            return Some(Vec::new());
        }
        let mut seen = 0usize;
        for (idx, l) in lines.iter().enumerate() {
            let next_seen = seen + l.len as usize;
            if count > next_seen {
                seen = next_seen;
                continue;
            }
            let take = count - seen;
            if take == 0 {
                // Exactly at the boundary after previous line(s).
                let prev = &lines[idx - 1];
                let split = (prev.bottom + l.top) * 0.5;
                let r = if self.vertical {
                    Rect::from_min_max(pos2(-split, bounds.top()), bounds.max)
                } else {
                    Rect::from_min_max(bounds.min, pos2(bounds.right(), split))
                };
                return Some(vec![r.intersect(bounds)]);
            }
            let k = l.start as usize + take - 1;
            let edge = self.hits.x[k] + self.hits.w[k] + 1.0;
            let mut out = Vec::with_capacity(2);
            if self.vertical {
                let split_prev = if idx > 0 {
                    let prev = &lines[idx - 1];
                    -((prev.bottom + l.top) * 0.5)
                } else {
                    bounds.right()
                };
                let split_next = lines
                    .get(idx + 1)
                    .map_or(bounds.left(), |n| -((l.bottom + n.top) * 0.5));
                if idx > 0 {
                    let full = Rect::from_min_max(
                        pos2(split_prev, bounds.top()),
                        pos2(bounds.right(), bounds.bottom()),
                    )
                    .intersect(bounds);
                    if full.is_positive() {
                        out.push(full);
                    }
                }
                let active = Rect::from_min_max(
                    pos2(split_next, bounds.top()),
                    pos2(split_prev, edge.min(bounds.bottom())),
                )
                .intersect(bounds);
                if active.is_positive() {
                    out.push(active);
                }
            } else {
                let split_prev = if idx > 0 {
                    let prev = &lines[idx - 1];
                    (prev.bottom + l.top) * 0.5
                } else {
                    bounds.top()
                };
                let split_next = lines
                    .get(idx + 1)
                    .map_or(bounds.bottom(), |n| (l.bottom + n.top) * 0.5);
                if idx > 0 {
                    let full = Rect::from_min_max(
                        pos2(bounds.left(), bounds.top()),
                        pos2(bounds.right(), split_prev),
                    )
                    .intersect(bounds);
                    if full.is_positive() {
                        out.push(full);
                    }
                }
                let active = Rect::from_min_max(
                    pos2(bounds.left(), split_prev),
                    pos2(edge.min(bounds.right()), split_next),
                )
                .intersect(bounds);
                if active.is_positive() {
                    out.push(active);
                }
            }
            return Some(out);
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
enum AKind {
    Char,
    Image(usize),
    Break,
    /// An inline box: index into `Flow::boxes`.
    Box(usize),
}

#[derive(Clone)]
enum BoxPiece {
    Text {
        galley: Arc<Galley>,
        x: f32,
        y: f32,
    },
    Image {
        path: String,
        x: f32,
        y: f32,
        size: Vec2,
    },
}

/// An inline box laid out: its content on one line, its padding and border.
struct InBox {
    /// Its content, on one baseline: text runs and images, by x from the
    /// content's left and y from its top.
    pieces: Vec<BoxPiece>,
    style: StyleId,
    /// Outer size (border box).
    size: Vec2,
    /// From the border box's top to the content's baseline.
    base: f32,
    /// Border and padding before the content: left, top.
    inset: Vec2,
    /// Vertical clearance above and below the border box (CSS vertical margins
    /// plus a small popup buffer so stacked pills never touch).
    top_gap: f32,
    bottom_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum VertGlyph {
    /// Upright character (`angle = 0.0`) with optical shift in ems.
    Upright { ch: char, dx: f32, dy: f32 },
    /// Rotated 90° clockwise (`angle = FRAC_PI_2`) in a sideways run.
    Sideways(char),
}

#[derive(Clone, Copy)]
struct Atom {
    ch: char,
    kind: AKind,
    style: StyleId,
    link: Option<u32>,
    ruby: Option<usize>,
    /// Part of the preceding shaped cluster. Never wrap or justify here.
    continuation: bool,
    /// Advance along the inline axis (letter spacing included).
    w: f32,
    /// Space before it (ruby longer than its base).
    lead: f32,
    /// Space before it between Chinese and Latin text; none at a line's start.
    space: f32,
    /// Room taken off the blank half before / after a punctuation mark's
    /// glyph (squeezed punctuation).
    sq_l: f32,
    sq_r: f32,
    /// Vertical text: the first character of a run set side by side in one
    /// cell (tate-chu-yoko) holds the run's length; the rest [`TCY_REST`].
    tcy: u8,
    /// Index in [`Chapter::chars`]; [`NO_SRC`] for images and breaks.
    src: u32,
    /// How the glyph is oriented in vertical mode.
    vert: VertGlyph,
}

impl Atom {
    /// The room it takes along the line; `line_start`: it begins the line,
    /// where no Chinese–Latin space is added.
    fn advance(&self, line_start: bool) -> f32 {
        self.lead + if line_start { 0.0 } else { self.space } + self.w - self.sq_l - self.sq_r
    }
}

fn cluster_width(atoms: &[Atom]) -> f32 {
    atoms[0].w
        + atoms[1..]
            .iter()
            .take_while(|a| a.continuation)
            .map(|a| a.w)
            .sum::<f32>()
}

/// Keep conjoining jamo together in one upright cell. Preserve each source
/// character's hit area, as the horizontal shaper does.
fn vertical_hangul_clusters(atoms: &mut [Atom]) {
    use hanstat::dict::hangul::{is_hangul, is_syllable};
    use unicode_segmentation::UnicodeSegmentation;
    if !atoms.iter().any(|a| is_hangul(a.ch) && !is_syllable(a.ch)) {
        return;
    }
    let text: String = atoms.iter().map(|a| a.ch).collect();
    let mut at = 0;
    for cluster in text.graphemes(true) {
        let count = cluster.chars().count();
        let group = &mut atoms[at..at + count];
        at += count;
        if count < 2
            || !is_hangul(group[0].ch)
            || !group.iter().all(|a| {
                a.kind == AKind::Char
                    && a.style == group[0].style
                    && a.ruby == group[0].ruby
                    && matches!(a.vert, VertGlyph::Upright { .. })
            })
        {
            continue;
        }
        let part = group[0].w / count as f32;
        for (i, a) in group.iter_mut().enumerate() {
            a.w = part;
            a.continuation = i != 0;
        }
    }
}

const NO_SRC: u32 = u32::MAX;
/// A character set side by side with the one before it ([`Atom::tcy`]).
const TCY_REST: u8 = u8::MAX;

/// Punctuation whose glyph sits in one half of its cell, the other half
/// blank: opening marks (glyph on the right) and closing ones (on the left).
/// Whether a font really draws them so is measured ([`Flow::punct_class`]):
/// Traditional fonts centre 。，、.
const OPEN_PUNCT: &str = "「『（《【〔〈‘“［｛〖〘";
const CLOSE_PUNCT: &str = "」』）》】〕〉’”］｝〗〙。，、；：．！？";
const KO_OPEN: &str = "（｛［〔《「『〈【‘“([{";
const KO_CLOSE: &str = "）｝］〕》」』〉】’”)]}";
const KO_MIDDLE: &str = "·:;：；";

/// How a punctuation mark may be squeezed: `(opening, room)`, `room` being
/// its blank part that can go.
type PunctClass = Option<(bool, f32)>;

struct Flow<'a, 'f> {
    p: &'a Params,
    ch: &'a Chapter,
    fonts: &'a mut FontsView<'f>,
    images: &'a mut Images,
    state: &'a mut FlowState,
}

type VertCacheEntry = (Arc<Galley>, Option<(Arc<Galley>, Vec2)>);

#[derive(Default)]
struct FlowState {
    items: Vec<Item>,
    units: Vec<Unit>,
    decos: Vec<(f32, f32, usize)>,
    links: Vec<Link>,
    spoilers: Vec<Spoiler>,
    y: f32,
    margin_pos: f32,
    margin_neg: f32,
    break_next: bool,
    text: usize,
    han: u32,
    pending_anchors: Vec<String>,
    anchors: HashMap<String, usize>,
    struts: HashMap<StyleId, (f32, f32)>,
    /// Single upright character galleys cached per chapter in vertical mode.
    vert_cache: HashMap<(char, StyleId), VertCacheEntry>,
    hits: Hits,
    /// The inline boxes of the paragraph being laid out.
    boxes: Vec<InBox>,
    /// Punctuation squeeze classes cached per chapter.
    punct: HashMap<(char, StyleId), PunctClass>,
    /// Paragraphs laid out so far.
    para: u32,
    /// The line about to be pushed.
    meta: Option<LineMeta>,
    /// Headings the flow is in.
    heading_depth: u32,
    ko_after_heading: bool,
    ko_paragraph_seen: bool,
    has_emphasis: bool,
    /// The body text's line pitch: lines of it after a heading, picture or
    /// rule go back on a grid of this pitch, so facing pages line up.
    grid: Option<f32>,
    /// The last unit was not a line of body text.
    offgrid: bool,
    /// The bottom of the last unit.
    last_bottom: f32,
    #[cfg(test)]
    ko_stats: KoStats,
    #[cfg(test)]
    record_ko_stats: bool,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct KoStats {
    ratios: Vec<f32>,
    lines: usize,
    loose: usize,
    mid_word: usize,
    consecutive_runs: usize,
    longest_run: usize,
    wrapped_single_syllables: usize,
    last_syllables: std::collections::BTreeMap<usize, usize>,
}

#[cfg(test)]
impl KoStats {
    pub(super) fn report(&self) -> serde_json::Value {
        let mut ratios = self.ratios.clone();
        ratios.sort_unstable_by(f32::total_cmp);
        serde_json::json!({
            "lines": self.lines,
            "loose_lines": self.loose,
            "word_gap_count": ratios.len(),
            "word_gap_max": ratios.last(),
            "word_gap_p95": ratios.get((ratios.len() * 95).div_ceil(100).saturating_sub(1)),
            "word_gap_min": ratios.first(),
            "mid_word_breaks": self.mid_word,
            "consecutive_runs": self.consecutive_runs,
            "longest_run": self.longest_run,
            "wrapped_single_syllables": self.wrapped_single_syllables,
            "last_line_syllables": self.last_syllables,
        })
    }

    fn line(&mut self, atoms: &[Atom], gaps: &[f32], remaining: Option<f32>) {
        if !atoms.iter().any(|a| a.kind == AKind::Char) {
            return;
        }
        self.lines += 1;
        self.loose +=
            usize::from(remaining.is_some_and(|room| room - gaps.iter().sum::<f32>() > 0.1));
        self.ratios.extend(
            atoms
                .iter()
                .zip(gaps)
                .enumerate()
                .filter(|(i, _)| ko_space(atoms, *i))
                .map(|(_, (a, gap))| (a.w - a.sq_r + gap) / a.w),
        );
    }
}

struct BlockFrame {
    next_child: usize,
    first_inline: bool,
    x: f32,
    width: f32,
    left: f32,
    total: f32,
    top: f32,
    bottom_pad: f32,
    bottom_margin: f32,
    border: [f32; 4],
    deco_slot: Option<usize>,
    spoiler: Option<u32>,
    /// A blank paragraph under the reader's paragraph spacing: its line
    /// isn't laid out (only its anchors are kept).
    blank: bool,
}

/// What the reader's paragraph spacing makes of a block.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Para {
    /// Text of its own.
    Text,
    /// Nothing to show but line breaks and spaces.
    Blank,
}

/// A block the reader's paragraph spacing applies to: a plain flow block
/// (no heading, background or border) whose own content is text, or nothing.
/// Not a table of contents entry (all its text a link) or a lone picture:
/// those keep the book's spacing.
fn paragraph_kind(b: &Block, s: &Style) -> Option<Para> {
    if !matches!(b.kind, BlockKind::Flow)
        || b.heading
        || s.background.is_some()
        || s.border.iter().any(|x| x.visible())
    {
        return None;
    }
    let (mut any_inline, mut text, mut link_text, mut other) = (false, false, false, false);
    for c in &b.children {
        let Child::Inline(items) = c else { continue };
        any_inline = true;
        for i in items {
            match i {
                Inline::Text { text: t, link, .. } if !t.trim().is_empty() => {
                    if link.is_some() {
                        link_text = true;
                    } else {
                        text = true;
                    }
                }
                Inline::Text { .. } | Inline::Break | Inline::Anchor(_) => {}
                Inline::Image { .. } | Inline::Box { .. } | Inline::RubyStart { .. } => {
                    other = true;
                }
                Inline::RubyEnd => {}
            }
        }
    }
    if !any_inline {
        None
    } else if text {
        Some(Para::Text)
    } else if link_text || other {
        None
    } else {
        Some(Para::Blank)
    }
}

/// A chapter laid out across frames using the same fonts and geometry.
#[derive(Default)]
pub(super) struct LayoutWork {
    state: FlowState,
    stack: Vec<BlockFrame>,
}

impl LayoutWork {
    pub(super) fn advance(
        &mut self,
        ch: &Chapter,
        p: &Params,
        fonts: &mut FontsView<'_>,
        images: &mut Images,
        deadline: Option<std::time::Instant>,
    ) -> Option<ChapterLayout> {
        let mut flow = Flow {
            p,
            ch,
            fonts,
            images,
            state: &mut self.state,
        };
        if self.stack.is_empty() {
            flow.state.grid = flow.grid_pitch();
            #[cfg(test)]
            {
                flow.state.record_ko_stats =
                    ch.korean && std::env::var("READER_STATS").as_deref() == Ok("1");
            }
            flow.state.has_emphasis = ch.korean
                && p.popup.is_none()
                && ch
                    .styles
                    .iter()
                    .any(|s| !s.emphasis.mark(p.vertical).is_empty());
            let inline_len = if p.vertical { p.page_h } else { p.content_w };
            self.stack
                .push(flow.start_block(&ch.root, 0.0, inline_len, None));
        }
        while let Some((frame, parents)) = self.stack.split_last_mut() {
            let mut block = &ch.root;
            for parent in parents {
                let Child::Block(child) = &block.children[parent.next_child - 1] else {
                    unreachable!("only a block puts a frame on the stack");
                };
                block = child;
            }
            let child = if matches!(block.kind, BlockKind::Flow) {
                block.children.get(frame.next_child)
            } else {
                None
            };
            let (x, width, spoiler) = (frame.x, frame.width, frame.spoiler);
            match child {
                Some(Child::Block(child)) => {
                    frame.next_child += 1;
                    self.stack.push(flow.start_block(child, x, width, spoiler));
                }
                Some(Child::Inline(items)) if frame.blank => {
                    for i in items {
                        if let Inline::Anchor(id) = i {
                            flow.state.pending_anchors.push(id.clone());
                        }
                    }
                    frame.next_child += 1;
                }
                Some(Child::Inline(items)) => {
                    flow.inline(items, block, x, width, frame.first_inline, spoiler);
                    frame.first_inline = false;
                    frame.next_child += 1;
                }
                None => flow.end_block(block, self.stack.pop().unwrap()),
            }
            if !self.stack.is_empty() && deadline.is_some_and(|t| std::time::Instant::now() >= t) {
                return None;
            }
        }
        let page_block = if p.vertical { p.content_w } else { p.page_h };
        Some(finish(
            std::mem::take(&mut self.state),
            page_block,
            p.vertical,
            p.content_w,
        ))
    }
}

pub(super) fn layout(
    ch: &Chapter,
    p: &Params,
    fonts: &mut FontsView<'_>,
    images: &mut Images,
) -> ChapterLayout {
    LayoutWork::default()
        .advance(ch, p, fonts, images, None)
        .unwrap()
}

fn finish(mut f: FlowState, page_block: f32, vertical: bool, content_w: f32) -> ChapterLayout {
    let last = f.units.len().saturating_sub(1);
    for a in std::mem::take(&mut f.pending_anchors) {
        f.anchors.entry(a).or_insert(last);
    }
    // Pages.
    let units = &f.units;
    let mut pages = Vec::new();
    let mut cur: Option<(f32, usize)> = None;
    for (i, u) in units.iter().enumerate() {
        if let Some((y0, first)) = cur
            && (u.break_before || u.bottom - y0 > page_block + 0.5)
        {
            let k = if u.break_before {
                i
            } else {
                keep_together(units, first, i, page_block, f.grid)
            };
            pages.push(Page {
                y0,
                units: first..k,
                center: false,
            });
            cur = Some((page_top(units, k, page_block, f.grid), k));
        }
        if cur.is_none() {
            cur = Some((page_top(units, i, page_block, f.grid), i));
        }
    }
    if let Some((y0, first)) = cur {
        pages.push(Page {
            y0,
            units: first..f.units.len(),
            center: false,
        });
    }
    for pg in &mut pages {
        pg.center = pg.units.len() == 1 && f.units[pg.units.start].image_only;
    }
    ChapterLayout {
        items: f.items,
        units: f.units,
        decos: f.decos,
        pages,
        anchors: f.anchors,
        links: f.links,
        spoilers: f.spoilers,
        hits: f.hits,
        text_total: f.text,
        han_total: f.han,
        vertical,
        content_w,
        #[cfg(test)]
        ko_stats: f.ko_stats,
    }
}

/// Where to end a page that unit `i` overflows (it starts at `first`): a
/// paragraph's last line doesn't go alone to the next page, nor its first
/// line stay alone at the bottom (CLREQ 7.1.2), and headings go with what
/// follows them (7.1.3). Never leaves the page empty, nor moves more than
/// fits the next one.
fn keep_together(
    units: &[Unit],
    first: usize,
    i: usize,
    page_block: f32,
    grid: Option<f32>,
) -> usize {
    let mut k = i;
    let u = &units[k];
    if u.para != 0 && u.para_last && !u.para_first && k > first + 1 && units[k - 1].para == u.para {
        k -= 1;
    }
    let p = &units[k - 1];
    if p.para != 0 && p.para_first && !p.para_last && k > first + 1 && units[k].para == p.para {
        k -= 1;
    }
    while k > first + 1 && units[k - 1].heading {
        k -= 1;
    }
    if k < i && units[i].bottom - page_top(units, k, page_block, grid) > page_block + 0.5 {
        return i;
    }
    k
}

/// The flow position a page starting at unit `k` begins at: the unit's
/// top, or above it so the page's first line of body text sits on the line
/// grid (a heading at the top of a page then starts where it would among
/// lines of text, and facing pages line up).
fn page_top(units: &[Unit], k: usize, page_block: f32, grid: Option<f32>) -> f32 {
    let top = units[k].top;
    let Some(g) = grid.filter(|_| !units[k].body) else {
        return top;
    };
    for v in &units[k..] {
        if v.bottom - top > page_block {
            break;
        }
        if v.body {
            let d = (v.top - top).rem_euclid(g);
            return if d < 0.5 || g - d < 0.5 {
                top
            } else {
                top - (g - d)
            };
        }
    }
    top
}

/// Characters that may not start a line.
pub(super) const NO_START: &str = "、。，．,.：:；;？?！!）)］]｝}〕〉》」』】〙〗〟’”｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖ々〻‐゠–〜～・…‥％%℃°′″";
/// Characters that may not end a line.
pub(super) const NO_END: &str = "（(［[｛{〔〈《「『【〘〖〝‘“｟«";

fn is_upright_vertical(c: char) -> bool {
    hanstat::chars::is_wide(c)
        || matches!(
            c,
            '\u{3000}'..='\u{303F}'
                | '\u{3040}'..='\u{30FF}'
                | '\u{3100}'..='\u{312F}'
                | '\u{31A0}'..='\u{31BF}'
                | '\u{FE10}'..='\u{FE6F}'
                | '\u{FF01}'..='\u{FF60}'
                | '\u{FFE0}'..='\u{FFE6}'
                | '·'
        )
}

/// `(vertical presentation form, rotatable_fallback)`.
fn vert_form(c: char) -> Option<(char, bool)> {
    Some(match c {
        '「' | '“' => ('﹁', true),
        '」' | '”' => ('﹂', true),
        '『' | '‘' => ('﹃', true),
        '』' | '’' => ('﹄', true),
        '《' => ('︽', true),
        '》' => ('︾', true),
        '〈' | '<' => ('︿', true),
        '〉' | '>' => ('﹀', true),
        '（' | '(' => ('︵', true),
        '）' | ')' => ('︶', true),
        '【' => ('︻', true),
        '】' => ('︼', true),
        '〔' => ('︹', true),
        '〕' => ('︺', true),
        '｛' | '{' => ('︷', true),
        '｝' | '}' => ('︸', true),
        '［' | '[' => ('﹇', true),
        '］' | ']' => ('﹈', true),
        '—' => ('︱', true),
        '–' => ('︲', true),
        '…' => ('︙', true),
        '‥' => ('︰', true),
        '，' => ('︐', false),
        '、' => ('︑', false),
        '。' => ('︒', false),
        '：' => ('︓', false),
        '；' => ('︔', false),
        '！' => ('︕', false),
        '？' => ('︖', false),
        _ => return None,
    })
}

pub(super) fn vert_glyph(c: char, has_vert: impl Fn(char) -> bool) -> VertGlyph {
    if let Some((v, rotatable)) = vert_form(c) {
        if has_vert(v) {
            return VertGlyph::Upright {
                ch: v,
                dx: 0.0,
                dy: 0.0,
            };
        }
        if rotatable {
            return VertGlyph::Sideways(c);
        }
        if matches!(c, '。' | '，' | '、') {
            return VertGlyph::Upright {
                ch: c,
                dx: 0.45,
                dy: -0.45,
            };
        }
        return VertGlyph::Upright {
            ch: c,
            dx: 0.0,
            dy: 0.0,
        };
    }
    if matches!(c, '～' | '〜' | '─' | '―' | '━' | 'ー' | '-') {
        return VertGlyph::Sideways(c);
    }
    // Everything else — Hanzi, digits, Latin letters and symbols — stacks
    // upright (`text-orientation: upright`).
    VertGlyph::Upright {
        ch: c,
        dx: 0.0,
        dy: 0.0,
    }
}

/// Wide text falls back to upright Kai when a real italic is unavailable.
fn needs_cjk_italic(s: &Style, c: char) -> bool {
    s.italic
        && hanstat::chars::is_wide(c)
        && !matches!(c, '\u{2018}'..='\u{201F}' | '\u{2026}' | '\u{2014}')
}

/// A Chinese character or kana, for the space between Chinese and Latin.
fn ideograph(c: char) -> bool {
    hanstat::chars::is_han(c) || matches!(c, '\u{3040}'..='\u{30FF}')
}

/// A Latin (or other alphabetic) letter or digit, not full-width, not
/// Hangul (Korean writes its own spaces, KLREQ §7.3.1).
fn latin_alnum(c: char) -> bool {
    c.is_alphanumeric() && !hanstat::chars::is_wide(c) && !hanstat::dict::hangul::is_hangul(c)
}

/// In vertical text, a character of a run set sideways (or side by side in
/// one cell): anything not upright in vertical text, such as Latin letters,
/// digits and ASCII punctuation (CSS `text-orientation: mixed`).
fn sideways_in_vertical(c: char, korean: bool) -> bool {
    !is_upright_vertical(c)
        && !(korean && hanstat::dict::hangul::is_hangul(c))
        && !c.is_whitespace()
        && !matches!(c, '\u{FFFC}' | '\n')
}

/// Whether justification may widen the gap between `a` and `b`: around
/// Chinese, after a space and beside pictures, never inside a Latin word or
/// number (CLREQ 6.2.3).
fn gap_opens(a: &Atom, b: &Atom) -> bool {
    if b.continuation
        || b.tcy == TCY_REST
        || paired(a, b)
        || (a.ruby.is_some() && a.ruby == b.ruby)
        || a.sq_r > 0.0
        || b.sq_l > 0.0
    {
        return false;
    }
    a.kind != AKind::Char
        || b.kind != AKind::Char
        || a.ch == ' '
        || (b.tcy != TCY_REST && (a.tcy != 0 || b.tcy != 0))
        || cjk(a.ch)
        || cjk(b.ch)
}

/// KLREQ 7.2.2. Word spaces adjacent to punctuation stay at their natural width.
fn ko_space(atoms: &[Atom], i: usize) -> bool {
    let word = |a: &Atom| {
        a.kind == AKind::Char && (a.ch.is_alphanumeric() || a.continuation || ko_letter(a.ch))
    };
    i > 0
        && atoms[i].ch == ' '
        && atoms[i].w > 0.0
        && word(&atoms[i - 1])
        && atoms.get(i + 1).is_some_and(|a| !a.continuation && word(a))
        && atoms[i].ruby.is_none()
}

fn ko_letter_gap(a: &Atom, b: &Atom) -> bool {
    !b.continuation && !paired(a, b) && !(a.ruby.is_some() && a.ruby == b.ruby) && mid_word(a, b)
}

pub(super) fn cjk(c: char) -> bool {
    hanstat::chars::is_wide(c)
        || matches!(c, '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FFEF}' | '\u{2014}' | '\u{2026}' | '“' | '”' | '‘' | '’')
}

fn paired(a: &Atom, b: &Atom) -> bool {
    a.ch == b.ch && matches!(a.ch, '—' | '…' | '‥' | '─' | '―')
}

fn break_ok(a: &Atom, b: &Atom, ws_wraps: bool) -> bool {
    if !ws_wraps || b.tcy == TCY_REST || b.continuation {
        return false;
    }
    if a.ruby.is_some() && a.ruby == b.ruby {
        return false;
    }
    if b.ch == ' ' {
        return false;
    }
    if a.ch == ' ' || a.ch == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b.ch) || NO_END.contains(a.ch) {
        return false;
    }
    if paired(a, b) {
        return false;
    }
    if matches!(a.kind, AKind::Image(_)) || matches!(b.kind, AKind::Image(_)) {
        return true;
    }
    if cjk(a.ch) || cjk(b.ch) {
        return true;
    }
    a.ch == '-' && b.ch.is_alphanumeric()
}

impl Flow<'_, '_> {
    fn style(&self, id: StyleId) -> &Style {
        &self.ch.styles[id as usize]
    }

    fn add_margin(&mut self, m: f32) {
        if m >= 0.0 {
            self.state.margin_pos = self.state.margin_pos.max(m);
        } else {
            self.state.margin_neg = self.state.margin_neg.min(m);
        }
    }

    fn flush_margin(&mut self) {
        self.state.y += self.state.margin_pos + self.state.margin_neg;
        self.state.margin_pos = 0.0;
        self.state.margin_neg = 0.0;
    }

    fn force_break(&mut self) {
        self.state.break_next = true;
        self.state.margin_pos = 0.0;
        self.state.margin_neg = 0.0;
    }

    /// Justification: the room added after each atom, and the shift of the
    /// whole line (centred or end-aligned). Chinese lines are justified even
    /// when the book says `start`, as Chinese books set them, but only by a
    /// little: a line left short by a long Latin word stays ragged.
    fn spread(
        &self,
        atoms: &[Atom],
        align: Align,
        syllables: bool,
        justify_ok: bool,
        natural: f32,
        avail: f32,
    ) -> (Vec<f32>, f32) {
        let n = atoms.len();
        let mut gaps = vec![0.0; n];
        let room = avail - natural;
        if self.ch.korean {
            if align == Align::Justify && justify_ok && n > 1 && room > 0.0 {
                self.spread_korean(atoms, syllables, room, &mut gaps);
            }
            let shift = match align {
                Align::Center => (room / 2.0).max(0.0),
                Align::End => room.max(0.0),
                _ => 0.0,
            };
            return (gaps, shift);
        }
        let justify =
            align == Align::Justify || (align == Align::Start && atoms.iter().any(|a| cjk(a.ch)));
        if justify && justify_ok && n > 1 && room > 0.0 {
            let open: Vec<usize> = (0..n - 1)
                .filter(|&i| gap_opens(&atoms[i], &atoms[i + 1]))
                .collect();
            if !open.is_empty() {
                let each = room / open.len() as f32;
                if each <= MAX_GAP * self.p.base {
                    for i in open {
                        gaps[i] = each;
                    }
                }
            }
        }
        let shift = match align {
            Align::Center => (room / 2.0).max(0.0),
            Align::End => room.max(0.0),
            _ => 0.0,
        };
        (gaps, shift)
    }

    /// Korean lines may break between syllables in a paragraph of style
    /// `bs` ([`KoBreaks`]).
    fn ko_syllables(&self, bs: &Style) -> bool {
        match self.p.ko_breaks {
            KoBreaks::Syllables => true,
            KoBreaks::Words => false,
            KoBreaks::Auto => match bs.word_break {
                Some(WordBreak::KeepAll) => false,
                Some(WordBreak::Normal | WordBreak::BreakAll) => true,
                None => bs.align == Align::Justify,
            },
        }
    }

    fn emphasis_galley(&mut self, a: &Atom) -> Option<Arc<Galley>> {
        let s = self.style(a.style);
        let mark = s.emphasis.mark(self.p.vertical);
        if mark.is_empty()
            || a.kind != AKind::Char
            || a.continuation
            || a.tcy == TCY_REST
            || !emphasis_character(a.ch)
        {
            return None;
        }
        let mut s = s.clone();
        s.font *= 0.5;
        s.color = s.emphasis_color.or(s.color);
        s.underline = false;
        s.strike = false;
        let mut fmt = self.format_of(&s, 0.0, false);
        fmt.extra_letter_spacing = 0.0;
        let mut job = LayoutJob::default();
        job.append(mark, 0.0, fmt);
        job.wrap.max_width = f32::INFINITY;
        Some(self.fonts.layout_job(job))
    }

    /// Justify a Korean line (KLREQ §7.2): word spaces first, up to half
    /// a space more where lines break between syllables (or a whole space
    /// where they break only at spaces), then the rest between the letters
    /// of words (at most 0.03 em each at spaces only). Leave room that can't
    /// be filled within these limits at the end of the line.
    fn spread_korean(&self, atoms: &[Atom], syllables: bool, room: f32, gaps: &mut [f32]) {
        let mut left = room;
        // Word spaces, to their limit.
        let cap = if syllables { 0.5 } else { 1.0 };
        let spaces = || {
            atoms
                .iter()
                .enumerate()
                .filter(|(i, _)| ko_space(atoms, *i))
        };
        let space_room = spaces().map(|(_, a)| a.w).sum::<f32>() * cap;
        if space_room > 0.0 {
            let k = (left / space_room).min(1.0);
            for (i, a) in spaces() {
                gaps[i] = a.w * cap * k;
            }
            left -= space_room * k;
        }
        // Between the letters of words.
        if left > 0.01 {
            let letters = || {
                atoms
                    .windows(2)
                    .enumerate()
                    .filter(|(_, a)| ko_letter_gap(&a[0], &a[1]))
            };
            let count = letters().count();
            let each = left / count.max(1) as f32;
            let each = if syllables {
                each.min(MAX_GAP * self.p.base)
            } else {
                each.min(0.03 * self.p.base)
            };
            for (i, _) in letters() {
                gaps[i] += each;
            }
        }
    }

    /// Draw `text` side by side in one character cell of a vertical column
    /// (centre `cx`, cell from `y`), narrowed to fit the cell.
    fn tate_chu_yoko(&mut self, text: &str, st: StyleId, cx: f32, y: f32) {
        let s = self.ch.styles[st as usize].clone();
        let fp = self.font_px(&s);
        let base_fmt = self.vert_format(&s, 0.0);
        let lay = |fonts: &mut FontsView<'_>, size: f32| {
            let mut job = LayoutJob::default();
            let mut fmt = base_fmt.clone();
            fmt.font_id.size = size;
            fmt.extra_letter_spacing = 0.0;
            job.append(text, 0.0, fmt);
            job.wrap.max_width = f32::INFINITY;
            fonts.layout_job(job)
        };
        let mut g = lay(self.fonts, fp);
        if g.size().x > fp {
            g = lay(self.fonts, fp * fp / g.size().x);
        }
        // Centre the galley's text height in the cell, as upright glyphs are.
        let pos = pos2(cx - g.size().x * 0.5, y + (fp - g.size().y) * 0.5);
        self.state.items.push(Item::Text {
            pos,
            galley: g,
            angle: 0.0,
            faux: None,
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn push_unit(
        &mut self,
        top: f32,
        bottom: f32,
        items: Range<usize>,
        image_only: bool,
        chars: usize,
        han: u32,
        spoiler: Option<u32>,
    ) {
        let i = self.state.units.len();
        for a in std::mem::take(&mut self.state.pending_anchors) {
            self.state.anchors.entry(a).or_insert(i);
        }
        let meta = self.state.meta.take();
        let body = meta.is_some_and(|m| m.body);
        self.state.offgrid = !body;
        self.state.last_bottom = bottom;
        self.state.units.push(Unit {
            top,
            bottom,
            items,
            break_before: std::mem::take(&mut self.state.break_next),
            image_only,
            text: self.state.text,
            han: self.state.han,
            spoiler,
            para: meta.map_or(0, |m| m.para),
            para_first: meta.is_some_and(|m| m.first),
            para_last: false,
            heading: self.state.heading_depth > 0,
            body,
        });
        self.state.text += chars;
        self.state.han += han;
    }

    fn is_serif(&self, s: &Style) -> bool {
        match s.family {
            Family::Serif | Family::Kai => true,
            Family::Sans => false,
            Family::Default => self.p.serif_default,
        }
    }

    fn kai_italic(&self, s: &Style, c: char) -> bool {
        needs_cjk_italic(s, c) && !self.family_of(s, false).real_italic(c)
    }

    fn family_of(&self, s: &Style, kai: bool) -> super::fonts::Selection {
        let f = &self.p.fonts;
        let family = if kai || s.family == Family::Kai {
            &f.kai
        } else if self.is_serif(s) {
            &f.serif
        } else {
            &f.sans
        };
        let weight = if s.weight == 400
            && !kai
            && s.family != Family::Kai
            && self.is_serif(s) == self.p.serif_default
            && self.p.popup.is_none()
            && self.state.heading_depth == 0
        {
            f.body_weight.unwrap_or(400)
        } else {
            s.weight
        };
        f.select(family, weight, s.italic && !kai)
    }

    fn vert_forms(&self, s: &Style, kai: bool) -> super::fonts::VertForms {
        let f = &self.p.fonts;
        if kai || s.family == Family::Kai {
            f.kai_vert
        } else if self.is_serif(s) {
            f.serif_vert
        } else {
            f.sans_vert
        }
    }

    fn has_vert(&self, s: &Style, ch: char) -> bool {
        self.vert_forms(s, self.kai_italic(s, ch)).has(ch)
    }

    /// Format for vertical glyphs and sideways runs: tight natural height
    /// (no horizontal line-height leading) and no horizontal underlines.
    fn vert_format(&self, s: &Style, extra: f32) -> TextFormat {
        self.vert_format_of(s, extra, false)
    }

    fn vert_format_of(&self, s: &Style, extra: f32, kai: bool) -> TextFormat {
        let fp = self.font_px(s);
        let face = self.family_of(s, kai);
        let color = self.color(s);
        TextFormat {
            font_id: FontId::new(fp, face.family),
            coords: face.coords,
            extra_letter_spacing: s.letter_spacing * self.p.base + extra,
            line_height: None,
            color,
            italics: face.slant,
            underline: Stroke::NONE,
            strikethrough: Stroke::NONE,
            valign: match s.valign {
                VAlign::Super => eframe::egui::Align::TOP,
                VAlign::Baseline | VAlign::Sub => eframe::egui::Align::BOTTOM,
            },
            ..Default::default()
        }
    }

    fn vert_galley(&mut self, ch: char, st: StyleId) -> VertCacheEntry {
        if let Some(cached) = self.state.vert_cache.get(&(ch, st)) {
            return cached.clone();
        }
        let mut buf = [0u8; 4];
        let entry = self.upright_galley(ch.encode_utf8(&mut buf), st, ch);
        self.state.vert_cache.insert((ch, st), entry.clone());
        entry
    }

    fn upright_galley(&mut self, text: &str, st: StyleId, first: char) -> VertCacheEntry {
        let s = self.ch.styles[st as usize].clone();
        let kai = self.kai_italic(&s, first);
        let mut job = LayoutJob::default();
        let mut fmt = self.vert_format_of(&s, 0.0, kai);
        fmt.extra_letter_spacing = 0.0;
        job.append(text, 0.0, fmt);
        job.wrap.max_width = f32::INFINITY;
        let g = self.fonts.layout_job(job);
        let faux = self
            .family_of(&s, kai)
            .faux
            .then(|| (g.clone(), vec2((self.font_px(&s) * 0.035).max(0.5), 0.0)));
        (g, faux)
    }

    fn font_px(&self, s: &Style) -> f32 {
        (s.font * self.p.base).max(6.0)
    }

    fn line_px(&self, s: &Style) -> f32 {
        let fp = self.font_px(s);
        let css = match (s.line_height_abs, s.line_height) {
            (Some(a), _) => a * self.p.base,
            (None, Some(f)) => f * fp,
            (None, None) => 1.3 * fp,
        };
        // The reader's spacing is for text of its size and smaller. Larger
        // type (headings) gets that room or 1.2 of its own size: 1.75 of a
        // heading's size would set its lines far apart.
        let least = if fp <= self.p.base {
            fp * self.p.line_spacing
        } else {
            (self.p.base * self.p.line_spacing).max(fp * 1.2)
        };
        css.max(least)
    }

    /// A line in style `bs` is body text, on the line grid.
    fn is_body(&self, bs: &Style) -> bool {
        self.state.heading_depth == 0
            && self
                .state
                .grid
                .is_some_and(|g| (self.line_px(bs) - g).abs() < 0.5)
    }

    /// The pitch of the chapter's body text: the line pitch of the block
    /// style holding most of its text outside headings. `None` in popups.
    fn grid_pitch(&self) -> Option<f32> {
        fn walk(b: &Block, counts: &mut HashMap<StyleId, usize>) {
            for c in &b.children {
                match c {
                    Child::Block(x) if !x.heading => walk(x, counts),
                    Child::Block(_) => {}
                    Child::Inline(items) => {
                        let n: usize = items
                            .iter()
                            .map(|i| match i {
                                Inline::Text { text, .. } => text.chars().count(),
                                _ => 0,
                            })
                            .sum();
                        *counts.entry(b.style).or_default() += n;
                    }
                }
            }
        }
        if self.p.popup.is_some() {
            return None;
        }
        let mut counts = HashMap::new();
        walk(&self.ch.root, &mut counts);
        let (&st, &n) = counts
            .iter()
            .max_by_key(|(st, n)| (**n, std::cmp::Reverse(**st)))?;
        (n > 0).then(|| self.line_px(self.style(st)))
    }

    /// Keep lines of body text on the line grid (行取り): after something
    /// else (a heading, picture, rule or other-sized text), down to the next
    /// grid line; after a book's margin of half a line or more, the margin
    /// rounded to whole lines. Smaller margins, and the reader's own
    /// paragraph spacing, stay as they are.
    fn snap_to_grid(&mut self) {
        let (Some(g), true) = (self.state.grid, self.state.meta.is_some_and(|m| m.body)) else {
            return;
        };
        if self.state.offgrid {
            let k = (self.state.y / g - 1e-3).ceil();
            self.state.y = self.state.y.max(k * g);
        } else if self.p.paragraph_spacing.is_none() {
            let gap = self.state.y - self.state.last_bottom;
            if gap >= g * 0.5 - 0.01 {
                self.state.y = self.state.last_bottom + (gap / g).round().max(1.0) * g;
            }
        }
    }

    /// Whether and by how much the punctuation mark `a` can be squeezed, as
    /// the font draws it: the glyph's ink must sit in one half of its cell.
    fn punct_class(&mut self, a: &Atom) -> PunctClass {
        if a.kind != AKind::Char || a.ruby.is_some() || a.tcy != 0 {
            return None;
        }
        let open = OPEN_PUNCT.contains(a.ch);
        if !open && !CLOSE_PUNCT.contains(a.ch) {
            return None;
        }
        // Proportional Western marks in Korean text: nothing to squeeze.
        if self.ch.korean && western_mark(a.ch) {
            return None;
        }
        if let Some(c) = self.state.punct.get(&(a.ch, a.style)) {
            return *c;
        }
        let s = self.style(a.style).clone();
        let fp = self.font_px(&s);
        let cell = a.w - s.letter_spacing * self.p.base;
        // The ink's extent along the line, from the cell's start.
        let ink = if self.p.vertical {
            match a.vert {
                VertGlyph::Upright { ch, dx, dy } if dx == 0.0 && dy == 0.0 => {
                    let (g, _) = self.vert_galley(ch, a.style);
                    g.rows.first().and_then(|r| {
                        let gl = r.glyphs.first()?;
                        let top =
                            (fp - g.size().y) * 0.5 + r.pos.y + gl.pos.y + gl.uv_rect.offset.y;
                        (!gl.uv_rect.is_nothing()).then_some((top, top + gl.uv_rect.size.y))
                    })
                }
                _ => None,
            }
        } else {
            let mut job = LayoutJob::default();
            let mut buf = [0u8; 4];
            let mut fmt = self.format_of(&s, 0.0, self.kai_italic(&s, a.ch));
            fmt.extra_letter_spacing = 0.0;
            job.append(a.ch.encode_utf8(&mut buf), 0.0, fmt);
            job.wrap.max_width = f32::INFINITY;
            let g = self.fonts.layout_job(job);
            g.rows.first().and_then(|r| {
                let gl = r.glyphs.first()?;
                let l = gl.uv_rect.offset.x;
                (!gl.uv_rect.is_nothing()).then_some((l, l + gl.uv_rect.size.x))
            })
        };
        let class = ink
            .and_then(|(lo, hi)| {
                if cell < fp * 0.8 {
                    return None;
                }
                let half = cell * 0.5;
                if open && lo >= cell * 0.42 {
                    Some((true, lo.min(half)))
                } else if !open && hi <= cell * 0.58 {
                    Some((false, (cell - hi).min(half)))
                } else {
                    None
                }
            })
            .filter(|(_, room)| *room > fp * 0.2);
        self.state.punct.insert((a.ch, a.style), class);
        class
    }

    fn color(&self, s: &Style) -> Color32 {
        if s.hidden {
            return Color32::TRANSPARENT;
        }
        let c = self.color_opaque(s);
        if s.opacity < 1.0 {
            c.gamma_multiply(s.opacity)
        } else {
            c
        }
    }

    fn color_opaque(&self, s: &Style) -> Color32 {
        self.color_opaque_on(s, self.p.page, false)
    }

    fn color_opaque_on(&self, s: &Style, bg: Color32, remapped_dark_chip: bool) -> Color32 {
        match s.color {
            None => self.p.text,
            Some(c) => {
                // The book's black (and near-black) is the theme's ink.
                let [r, g, b, a] = c.to_srgba_unmultiplied();
                if a == 0 {
                    Color32::TRANSPARENT
                } else if c == super::style::UA_LINK {
                    self.p.link
                } else if (self.p.popup.is_some()
                    && remapped_dark_chip
                    && r >= 225
                    && g >= 225
                    && b >= 225
                    && r.max(g).max(b) - r.min(g).min(b) <= 15)
                    || ((r as u32 + g as u32 + b as u32) < 3 * 70
                        && r.abs_diff(g) < 30
                        && g.abs_diff(b) < 30)
                {
                    let [r, g, b, _] = self.p.text.to_srgba_unmultiplied();
                    Color32::from_rgba_unmultiplied(r, g, b, a)
                } else if self.p.popup.is_some() {
                    super::theme::readable(c, bg, 3.8)
                } else {
                    super::theme::book_text(c, self.p.page, self.p.dark)
                }
            }
        }
    }

    /// Resolve a fill colour: in popups, hardcoded pitch-black dictionary chips
    /// (`#111`, `#000`) are harmonised to the active theme's surface instead of
    /// appearing as jarring black rectangles, while all other fills (including
    /// theme-derived `popup_sheet` tints and coloured dictionary badges) stay
    /// untouched rather than being HSL-flipped by `book_fill`.
    fn resolve_fill(&self, bg: Color32) -> (Color32, bool) {
        if let Some(pc) = self.p.popup {
            let [r, g, b, a] = bg.to_srgba_unmultiplied();
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            if a >= 200 && r <= 38 && g <= 38 && b <= 38 && chroma <= 14 {
                return (pc.surface, true);
            }
            return (bg, false);
        }
        (super::theme::book_fill(bg, self.p.dark), false)
    }

    /// Resolve a border colour: in popups, dark neutral borders (`#454545`,
    /// `#333`, `#000`) map to the theme's subtle border rather than turning
    /// bright white through the near-black text ink rule.
    fn resolve_border_color(&self, b: &super::style::Border, opacity: f32) -> Color32 {
        if let Some(pc) = self.p.popup {
            let base = match b.color {
                None => pc.border,
                Some(c) => {
                    let [r, g, b, a] = c.to_srgba_unmultiplied();
                    let chroma = r.max(g).max(b) - r.min(g).min(b);
                    if a < 200 {
                        c
                    } else if r <= 110 && g <= 110 && b <= 110 && chroma <= 20 {
                        pc.border
                    } else {
                        c
                    }
                }
            };
            return if opacity < 1.0 {
                base.gamma_multiply(opacity)
            } else {
                base
            };
        }
        b.color.map_or(self.p.rule, |c| {
            let c = self.color_opaque(&Style {
                color: Some(c),
                ..Style::default()
            });
            if opacity < 1.0 {
                c.gamma_multiply(opacity)
            } else {
                c
            }
        })
    }

    /// Text format inside a popup inline box: compact pill line-height (not
    /// inflated by body `line_spacing`) and contrast checked against the box's
    /// actual background fill.
    fn box_format(&self, s: &Style, bg: Color32, remapped_dark_chip: bool) -> TextFormat {
        let fp = self.font_px(s);
        let face = self.family_of(s, false);
        let mut color = if s.hidden {
            Color32::TRANSPARENT
        } else {
            self.color_opaque_on(s, bg, remapped_dark_chip)
        };
        if s.opacity < 1.0 {
            color = color.gamma_multiply(s.opacity);
        }
        let deco = Stroke::new((fp / 16.0).max(0.8), color);
        TextFormat {
            font_id: FontId::new(fp, face.family),
            coords: face.coords,
            extra_letter_spacing: s.letter_spacing * self.p.base,
            line_height: None,
            color,
            italics: face.slant,
            underline: if s.underline { deco } else { Stroke::NONE },
            strikethrough: if s.strike { deco } else { Stroke::NONE },
            valign: match s.valign {
                VAlign::Super => eframe::egui::Align::TOP,
                VAlign::Baseline | VAlign::Sub => eframe::egui::Align::BOTTOM,
            },
            ..Default::default()
        }
    }

    fn format(&self, s: &Style, extra: f32) -> TextFormat {
        self.format_of(s, extra, false)
    }

    /// `kai`: Chinese in italics, set upright in kai rather than slanted.
    fn format_of(&self, s: &Style, extra: f32, kai: bool) -> TextFormat {
        let fp = self.font_px(s);
        let face = self.family_of(s, kai);
        let color = self.color(s);
        let deco = Stroke::new((fp / 16.0).max(0.8), color);
        TextFormat {
            font_id: FontId::new(fp, face.family),
            coords: face.coords,
            extra_letter_spacing: s.letter_spacing * self.p.base + extra,
            line_height: Some(self.line_px(s)),
            color,
            italics: face.slant,
            underline: if s.underline { deco } else { Stroke::NONE },
            strikethrough: if s.strike { deco } else { Stroke::NONE },
            valign: match s.valign {
                VAlign::Super => eframe::egui::Align::TOP,
                VAlign::Baseline | VAlign::Sub => eframe::egui::Align::BOTTOM,
            },
            ..Default::default()
        }
    }

    /// (height, baseline) of an empty line in this style.
    fn strut(&mut self, id: StyleId) -> (f32, f32) {
        if let Some(s) = self.state.struts.get(&id) {
            return *s;
        }
        let mut job = LayoutJob::default();
        job.append(
            "国",
            0.0,
            self.format(&self.ch.styles[id as usize].clone(), 0.0),
        );
        let g = self.fonts.layout_job(job);
        let v = (g.size().y, baseline(&g));
        self.state.struts.insert(id, v);
        v
    }

    fn start_block(
        &mut self,
        b: &Block,
        x: f32,
        avail: f32,
        parent_spoiler: Option<u32>,
    ) -> BlockFrame {
        let s = self.style(b.style).clone();
        if let Some(id) = &b.id {
            self.state.pending_anchors.push(id.clone());
        }
        if s.break_before {
            self.force_break();
        }
        if b.heading {
            self.state.heading_depth += 1;
        }
        let base = self.p.base;
        let mut m = s.margin.map(|l| l.resolve(base, avail));
        // A paragraph: the reader's spacing after it, and none before
        // (margins collapse, so two paragraphs are that far apart, and a
        // heading keeps its own space). A blank one (`<p><br/></p>`, the
        // blank line many books put between paragraphs) takes no room.
        let para = self
            .p
            .paragraph_spacing
            .and_then(|gap| Some((gap, paragraph_kind(b, &s)?)));
        if let Some((gap, _)) = para {
            m[0] = Some(0.0);
            m[2] = Some(gap.max(0.0) * base);
        }
        let pad = s.padding.map(|l| l.px(base, avail).max(0.0));
        let b_kind_rule = matches!(b.kind, BlockKind::Rule);
        let bw = s
            .border
            // A rule's border is the rule itself (see `rule`).
            .map(|b| {
                if b.visible() && !b_kind_rule {
                    (b.width * base).max(0.75)
                } else {
                    0.0
                }
            });
        let horizontal_extra = pad[1] + pad[3] + bw[1] + bw[3];
        let ml = m[3].unwrap_or(0.0);
        let mr = m[1].unwrap_or(0.0);
        let mut w = match s.width.resolve(base, avail) {
            Some(w) if !matches!(b.kind, BlockKind::Image(_)) => w.min(avail - horizontal_extra),
            _ => avail - ml - mr - horizontal_extra,
        };
        if let Some(mw) = s.max_width.resolve(base, avail)
            && !matches!(b.kind, BlockKind::Image(_))
        {
            w = w.min(mw);
        }
        w = w.clamp(base.min(avail), avail.max(1.0));
        let total = w + horizontal_extra;
        let left = if s.width != Len::Auto && m[3].is_none() && m[1].is_none() {
            x + ((avail - total) / 2.0).max(0.0)
        } else if m[3].is_none() && m[1].is_some() && s.width != Len::Auto {
            x + (avail - total - mr).max(0.0)
        } else {
            x + ml.clamp(-avail / 2.0, avail)
        };
        self.add_margin(m[0].unwrap_or(0.0));
        let decorated = s.background.is_some() || bw.iter().any(|w| *w > 0.0);
        if decorated || pad[0] > 0.0 || bw[0] > 0.0 {
            self.flush_margin();
        }
        let top = self.state.y;
        self.state.y += bw[0] + pad[0];
        let deco_slot = if decorated {
            self.state.items.push(Item::Fill {
                rect: Rect::NOTHING,
                color: Color32::TRANSPARENT,
                radius: 0.0,
            });
            Some(self.state.items.len() - 1)
        } else {
            None
        };
        let x0 = left + bw[3] + pad[3];
        match &b.kind {
            BlockKind::Flow => {}
            BlockKind::Image(img) => self.block_image(img, &s, x0, w),
            BlockKind::Rule => self.rule(&s, x0, w),
        }
        BlockFrame {
            next_child: 0,
            first_inline: true,
            x: x0,
            width: w,
            left,
            total,
            top,
            bottom_pad: pad[2],
            bottom_margin: m[2].unwrap_or(0.0),
            border: bw,
            deco_slot,
            spoiler: b.spoiler.or(parent_spoiler),
            blank: matches!(para, Some((_, Para::Blank))),
        }
    }

    fn end_block(&mut self, b: &Block, frame: BlockFrame) {
        let s = self.style(b.style).clone();
        if b.heading {
            self.state.heading_depth = self.state.heading_depth.saturating_sub(1);
            self.state.ko_after_heading = true;
        }
        let BlockFrame {
            left,
            total,
            top,
            bottom_pad,
            bottom_margin,
            border: bw,
            deco_slot,
            ..
        } = frame;
        if bottom_pad > 0.0 || bw[2] > 0.0 || deco_slot.is_some() {
            self.flush_margin();
        }
        self.state.y += bottom_pad + bw[2];
        let bottom = self.state.y;
        if let Some(slot) = deco_slot {
            let rect = if self.p.vertical {
                Rect::from_min_max(pos2(-bottom, left), pos2(-top, left + total))
            } else {
                Rect::from_min_max(pos2(left, top), pos2(left + total, bottom))
            };
            if let Some(bg) = s.background.filter(|c| !near_white(*c)) {
                let (bg, _) = self.resolve_fill(bg);
                let bg = if s.opacity < 1.0 {
                    bg.gamma_multiply(s.opacity)
                } else {
                    bg
                };
                self.state.items[slot] = Item::Fill {
                    rect,
                    color: bg,
                    radius: s.radius * self.p.base,
                };
                self.state.decos.push((top, bottom, slot));
            }
            for (i, b) in s.border.iter().enumerate() {
                if bw[i] == 0.0 {
                    continue;
                }
                let h = bw[i] / 2.0;
                // Logical sides [block-start, inline-end, block-end, inline-start]
                // map to [top, right, bottom, left] horizontally and
                // [right, bottom, left, top] in vertical-rl.
                let phys = if self.p.vertical { (i + 1) % 4 } else { i };
                let (a, z) = match phys {
                    0 => (
                        pos2(rect.left(), rect.top() + h),
                        pos2(rect.right(), rect.top() + h),
                    ),
                    1 => (
                        pos2(rect.right() - h, rect.top()),
                        pos2(rect.right() - h, rect.bottom()),
                    ),
                    2 => (
                        pos2(rect.left(), rect.bottom() - h),
                        pos2(rect.right(), rect.bottom() - h),
                    ),
                    _ => (
                        pos2(rect.left() + h, rect.top()),
                        pos2(rect.left() + h, rect.bottom()),
                    ),
                };
                let color = if self.p.popup.is_some() {
                    self.resolve_border_color(b, s.opacity)
                } else {
                    b.color
                        .map(|c| {
                            self.color(&Style {
                                color: Some(c),
                                ..Style::default()
                            })
                        })
                        .unwrap_or(self.p.rule)
                };
                self.state.items.push(Item::Line {
                    a,
                    b: z,
                    width: bw[i],
                    color,
                    style: b.style,
                });
                self.state
                    .decos
                    .push((top, bottom, self.state.items.len() - 1));
            }
        }
        self.add_margin(bottom_margin);
        if s.break_after {
            self.force_break();
        }
    }

    /// The size to show an image at, within the available physical bounds.
    fn image_size(&mut self, img: &Img, s: &Style, avail: f32) -> Vec2 {
        let base = self.p.base;
        let (max_w, max_h) = if self.p.vertical {
            (self.p.content_w, avail)
        } else {
            (avail, self.p.page_h)
        };
        let natural = self
            .images
            .dims(&img.path)
            .map(|[w, h]| vec2(w as f32, h as f32));
        let aspect = natural
            .or_else(|| Some(vec2(img.attr_w?, img.attr_h?)))
            .map_or(1.0, |n| n.x / n.y.max(1.0));
        if img.fit_page {
            let w = max_w;
            let h = (w / aspect).min(max_h);
            return vec2(h * aspect, h);
        }
        let css_w = s.width.resolve(base, max_w);
        let css_h = match s.height {
            Len::Pct(p) => Some(p / 100.0 * max_h),
            l => l.resolve(base, max_h),
        };
        let mut size = match (css_w, css_h) {
            (Some(w), Some(h)) => vec2(w, h),
            (Some(w), None) => vec2(w, w / aspect),
            (None, Some(h)) => vec2(h * aspect, h),
            (None, None) => {
                let px = img
                    .attr_w
                    .zip(img.attr_h)
                    .map(|(w, h)| vec2(w, h))
                    .or(natural)
                    .unwrap_or(vec2(base * 16.0, base * 16.0 / aspect));
                // Image pixels as CSS pixels against the 16 px default.
                px * (base / 16.0)
            }
        };
        if let Some(mw) = s.max_width.resolve(base, max_w)
            && size.x > mw
        {
            size *= mw / size.x;
        }
        if let Some(mh) = match s.max_height {
            Len::Pct(p) => Some(p / 100.0 * max_h),
            l => l.resolve(base, max_h),
        } && size.y > mh
        {
            size *= mh / size.y;
        }
        if size.x > max_w {
            size *= max_w / size.x;
        }
        if size.y > max_h {
            size *= max_h / size.y;
        }
        size.max(vec2(1.0, 1.0))
    }

    fn block_image(&mut self, img: &Img, s: &Style, x0: f32, w: f32) {
        let size = self.image_size(img, s, w);
        self.flush_margin();
        let inline_span = if self.p.vertical { size.y } else { size.x };
        let inline_pos = match s.align {
            Align::Start
                if !img.fit_page
                    && inline_span < w * 0.9
                    && s.float != super::style::Float::None =>
            {
                if s.float == super::style::Float::Right {
                    x0 + w - inline_span
                } else {
                    x0
                }
            }
            Align::End => x0 + w - inline_span,
            // Block images are centred unless they say otherwise.
            _ => x0 + (w - inline_span) / 2.0,
        };
        let top = self.state.y;
        let rect = if self.p.vertical {
            self.state.y += size.x;
            Rect::from_min_size(pos2(-self.state.y, inline_pos), size)
        } else {
            self.state.y += size.y;
            Rect::from_min_size(pos2(inline_pos, top), size)
        };
        self.state.items.push(Item::Image {
            rect,
            path: img.path.clone(),
        });
        let n = self.state.items.len();
        self.push_unit(top, self.state.y, n - 1..n, true, 0, 0, None);
    }

    fn rule(&mut self, s: &Style, x0: f32, w: f32) {
        self.flush_margin();
        let b = s
            .border
            .iter()
            .find(|b| b.visible())
            .copied()
            .unwrap_or_default();
        let width = if b.visible() {
            (b.width * self.p.base).max(0.75)
        } else {
            0.75
        };
        let color = b
            .color
            .map(|c| {
                self.color(&Style {
                    color: Some(c),
                    ..Style::default()
                })
            })
            .unwrap_or(self.p.rule);
        let top = self.state.y;
        let (a, z) = if self.p.vertical {
            let x = -(top + width / 2.0);
            (pos2(x, x0), pos2(x, x0 + w))
        } else {
            (pos2(x0, top + width / 2.0), pos2(x0 + w, top + width / 2.0))
        };
        self.state.items.push(Item::Line {
            a,
            b: z,
            width,
            color,
            style: if b.visible() {
                b.style
            } else {
                LineStyle::Solid
            },
        });
        let n = self.state.items.len();
        self.state.y += width;
        self.push_unit(top, self.state.y, n - 1..n, false, 0, 0, None);
    }

    /// Lay out an inline box's content on one line, within `avail`:
    /// (the box, the margin before it, the margin after it).
    fn inline_box(&mut self, items: &[Inline], style: StyleId, avail: f32) -> (InBox, f32, f32) {
        let s = self.ch.styles[style as usize].clone();
        let base = self.p.base;
        let pad: Vec<f32> = s
            .padding
            .iter()
            .map(|l| l.px(base, avail).max(0.0))
            .collect();
        let bw: Vec<f32> = s
            .border
            .iter()
            .map(|b| {
                if b.visible() {
                    (b.width * base).max(0.75)
                } else {
                    0.0
                }
            })
            .collect();
        let ml = s.margin[3].px(base, avail);
        let mr = s.margin[1].px(base, avail);
        let mt = s.margin[0].px(base, avail).max(0.0);
        let mb = s.margin[2].px(base, avail).max(0.0);
        let (box_bg, remapped_dark_chip) = match s.background {
            Some(bg) => {
                let (resolved, remapped) = self.resolve_fill(bg);
                let resolved = if s.opacity < 1.0 {
                    resolved.gamma_multiply(s.opacity)
                } else {
                    resolved
                };
                (super::theme::over(resolved, self.p.page), remapped)
            }
            None => (self.p.page, false),
        };
        // Text runs and images (a dictionary's glyph for a rare character),
        // nested boxes flattened into them.
        enum Run<'a> {
            Text(&'a str, StyleId),
            Image(&'a Img, StyleId),
        }
        fn flatten<'a>(items: &'a [Inline], out: &mut Vec<Run<'a>>) {
            for it in items {
                match it {
                    Inline::Text { text, style, .. } => out.push(Run::Text(text, *style)),
                    Inline::Image { img, style, .. } => out.push(Run::Image(img, *style)),
                    Inline::Box { items, .. } => flatten(items, out),
                    _ => {}
                }
            }
        }
        let mut runs = Vec::new();
        flatten(items, &mut runs);
        if runs.is_empty() {
            runs.push(Run::Text(" ", style));
        }
        // Pieces with their height above and below the baseline.
        let mut pieces: Vec<(BoxPiece, f32, f32)> = Vec::new();
        let mut x = 0.0;
        let mut job = LayoutJob::default();
        let flush = |job: &mut LayoutJob,
                     x: &mut f32,
                     pieces: &mut Vec<(BoxPiece, f32, f32)>,
                     fonts: &mut FontsView<'_>| {
            if job.sections.is_empty() {
                return;
            }
            let mut j = std::mem::take(job);
            j.wrap.max_width = f32::INFINITY;
            let g = fonts.layout_job(j);
            let b = baseline(&g);
            let (w, h) = (g.size().x, g.size().y);
            pieces.push((
                BoxPiece::Text {
                    galley: g,
                    x: *x,
                    y: 0.0,
                },
                b,
                h - b,
            ));
            *x += w;
        };
        for r in &runs {
            match r {
                Run::Text(t, st) => {
                    let st_ref = self.ch.styles[*st as usize].clone();
                    let f = if self.p.popup.is_some() {
                        self.box_format(&st_ref, box_bg, remapped_dark_chip)
                    } else {
                        self.format(&st_ref, 0.0)
                    };
                    job.append(t, 0.0, f);
                }
                Run::Image(img, st) => {
                    flush(&mut job, &mut x, &mut pieces, self.fonts);
                    let s = self.ch.styles[*st as usize].clone();
                    let size = self.image_size(img, &s, avail);
                    pieces.push((
                        BoxPiece::Image {
                            path: img.path.clone(),
                            x,
                            y: 0.0,
                            size,
                        },
                        size.y,
                        0.0,
                    ));
                    x += size.x;
                }
            }
        }
        flush(&mut job, &mut x, &mut pieces, self.fonts);
        let above = pieces.iter().map(|p| p.1).fold(0.0, f32::max);
        let below = pieces.iter().map(|p| p.2).fold(0.0, f32::max);
        let inset = vec2(bw[3] + pad[3], bw[0] + pad[0]);
        let content_h = above + below;
        let box_h = content_h + inset.y + pad[2] + bw[2];
        let min_outer_w = s
            .min_width
            .resolve(base, avail)
            .map(|w| w.min(avail.max(1.0)))
            .unwrap_or(0.0);
        let raw_outer_w = x + inset.x + pad[1] + bw[1];
        let outer_w = raw_outer_w.max(min_outer_w).min(avail.max(1.0));
        let center_dx = ((outer_w - raw_outer_w) * 0.5).max(0.0);
        let pieces: Vec<BoxPiece> = pieces
            .into_iter()
            .map(|(p, a, _)| match p {
                BoxPiece::Text { galley, x, .. } => BoxPiece::Text {
                    galley,
                    x: x + center_dx,
                    y: above - a,
                },
                BoxPiece::Image { path, x, size, .. } => BoxPiece::Image {
                    path,
                    x: x + center_dx,
                    y: above - size.y,
                    size,
                },
            })
            .collect();
        let decorated = s.background.is_some() || bw.iter().any(|w| *w > 0.0);
        let min_vgap = if self.p.popup.is_some() && decorated {
            2.0
        } else {
            0.0
        };
        let size = vec2(outer_w, box_h);
        let b = InBox {
            base: inset.y + above,
            pieces,
            style,
            size,
            inset,
            top_gap: mt.max(min_vgap),
            bottom_gap: mb.max(min_vgap),
        };
        (b, ml, mr)
    }

    /// Draw inline box `k` with its content on the baseline `at.y`, from `at.x`.
    fn emit_box(&mut self, k: usize, at: Pos2) {
        let (pieces, style, size, base, inset) = {
            let b = &self.state.boxes[k];
            (b.pieces.clone(), b.style, b.size, b.base, b.inset)
        };
        let s = self.ch.styles[style as usize].clone();
        let rect = Rect::from_min_size(pos2(at.x, at.y - base), size);
        let radius = (s.radius * self.p.base).min(size.y / 2.0);
        if let Some(bg) = s.background {
            let (bg, _) = self.resolve_fill(bg);
            let bg = if s.opacity < 1.0 {
                bg.gamma_multiply(s.opacity)
            } else {
                bg
            };
            self.state.items.push(Item::Fill {
                rect,
                color: bg,
                radius,
            });
        }
        if let Some(b) = s.border.iter().find(|b| b.visible()) {
            let color = self.resolve_border_color(b, s.opacity);
            let width = (b.width * self.p.base).max(0.75);
            self.state.items.push(Item::Frame {
                rect: rect.shrink(width / 2.0),
                radius,
                width,
                color,
            });
        }
        let origin = rect.min + inset;
        for p in pieces {
            match p {
                BoxPiece::Text { galley, x, y } => self.state.items.push(Item::Text {
                    pos: origin + vec2(x, y),
                    galley,
                    angle: 0.0,
                    faux: None,
                }),
                BoxPiece::Image { path, x, y, size } => self.state.items.push(Item::Image {
                    rect: Rect::from_min_size(origin + vec2(x, y), size),
                    path,
                }),
            }
        }
    }
}

struct Ruby {
    galley: Option<Arc<Galley>>,
    upright: Vec<Arc<Galley>>,
    fp: f32,
    inline_len: f32,
    thickness: f32,
    first: usize,
    end: usize,
}

impl Flow<'_, '_> {
    /// Measure with the same shaper, variation coordinates and sections as paint.
    /// epaint emits zero-advance placeholders for multi-character clusters.
    fn measure_runs(&mut self, atoms: &mut [Atom]) {
        use unicode_segmentation::UnicodeSegmentation;
        let vertical = self.p.vertical;
        let needs_shape = |a: &Atom| {
            a.kind == AKind::Char
                && (!vertical || (a.tcy == 0 && matches!(a.vert, VertGlyph::Sideways(_))))
        };
        let mut i = 0;
        while i < atoms.len() {
            let a = atoms[i];
            if !needs_shape(&a) {
                i += 1;
                continue;
            }
            let s = &self.ch.styles[a.style as usize];
            let kai = !vertical && self.kai_italic(s, a.ch);
            let mut j = i + 1;
            while j < atoms.len()
                && needs_shape(&atoms[j])
                && atoms[j].style == a.style
                && atoms[j].ruby == a.ruby
                && (vertical || self.kai_italic(s, atoms[j].ch) == kai)
            {
                j += 1;
            }
            let text: String = atoms[i..j]
                .iter()
                .map(|a| match a.vert {
                    VertGlyph::Sideways(c) if vertical => c,
                    _ => a.ch,
                })
                .collect();
            let fmt = if vertical {
                self.vert_format(s, 0.0)
            } else {
                self.format_of(s, 0.0, kai)
            };
            let spacing = fmt.extra_letter_spacing;
            let mut job = LayoutJob::default();
            job.append(&text, 0.0, fmt);
            let g = self.fonts.layout_job(job);
            let run = &mut atoms[i..j];
            let mut glyphs = g.rows.iter().flat_map(|r| &r.glyphs);
            let mut at = 0;
            for cluster in text.graphemes(true) {
                let count = cluster.chars().count();
                let width: f32 = glyphs.by_ref().take(count).map(|g| g.advance_width).sum();
                let joined = width == 0.0 && at > 0;
                for (n, atom) in run[at..at + count].iter_mut().enumerate() {
                    atom.continuation = n != 0 || joined;
                    atom.w = if atom.continuation {
                        0.0
                    } else {
                        width + spacing
                    };
                }
                at += count;
            }
            // Give every source position within a ligature a share of its hit area.
            let mut k = 0;
            while k < run.len() {
                let mut end = k + 1;
                while end < run.len() && run[end].continuation {
                    end += 1;
                }
                let part = run[k].w / (end - k) as f32;
                for a in &mut run[k..end] {
                    a.w = part;
                }
                k = end;
            }
            i = j;
        }
    }

    fn inline(
        &mut self,
        items: &[Inline],
        block: &Block,
        x0: f32,
        w: f32,
        first: bool,
        spoiler: Option<u32>,
    ) {
        let ch = self.ch;
        let block_style = block.style;
        let bs = ch.styles[block_style as usize].clone();
        let vertical = self.p.vertical;
        // Atoms.
        let mut atoms: Vec<Atom> = Vec::new();
        let mut imgs: Vec<(Img, Vec2)> = Vec::new();
        let mut rubies: Vec<Ruby> = Vec::new();
        let mut anchors: Vec<(usize, String)> = Vec::new();
        let mut ruby_open: Option<usize> = None;
        self.state.boxes.clear();
        for it in items {
            match it {
                Inline::Text {
                    text,
                    style,
                    link,
                    src,
                } => {
                    let s = &ch.styles[*style as usize];
                    let fp = self.font_px(s);
                    let ls = s.letter_spacing * self.p.base;
                    let vert_forms = self.vert_forms(s, false);
                    let vert_forms_kai = self.vert_forms(s, true);
                    for (k, c) in text.chars().enumerate() {
                        let kai = self.kai_italic(s, c);
                        let vert_forms = if kai { vert_forms_kai } else { vert_forms };
                        let (w, vert) = if vertical {
                            let vg = vert_glyph(c, |vc| vert_forms.has(vc));
                            let adv = match vg {
                                VertGlyph::Upright { ch: ' ', .. } => fp * 0.5 + ls,
                                VertGlyph::Upright { .. } => fp + ls,
                                VertGlyph::Sideways(_) => 0.0, // shaped below
                            };
                            (adv, vg)
                        } else {
                            (
                                0.0,
                                VertGlyph::Upright {
                                    ch: c,
                                    dx: 0.0,
                                    dy: 0.0,
                                },
                            )
                        };
                        atoms.push(Atom {
                            ch: c,
                            kind: AKind::Char,
                            style: *style,
                            link: *link,
                            ruby: ruby_open,
                            w,
                            lead: 0.0,
                            space: 0.0,
                            sq_l: 0.0,
                            sq_r: 0.0,
                            tcy: 0,
                            continuation: false,
                            src: src + k as u32,
                            vert,
                        });
                    }
                }
                Inline::Image { img, style, link } => {
                    let s = self.ch.styles[*style as usize].clone();
                    let size = self.image_size(img, &s, w);
                    imgs.push((img.clone(), size));
                    atoms.push(Atom {
                        ch: '\u{FFFC}',
                        kind: AKind::Image(imgs.len() - 1),
                        style: *style,
                        link: *link,
                        ruby: ruby_open,
                        w: if vertical { size.y } else { size.x },
                        lead: 0.0,
                        space: 0.0,
                        sq_l: 0.0,
                        sq_r: 0.0,
                        tcy: 0,
                        continuation: false,
                        src: NO_SRC,
                        vert: VertGlyph::Upright {
                            ch: '\u{FFFC}',
                            dx: 0.0,
                            dy: 0.0,
                        },
                    });
                }
                Inline::Break => atoms.push(Atom {
                    ch: '\n',
                    kind: AKind::Break,
                    style: block_style,
                    link: None,
                    ruby: None,
                    w: 0.0,
                    lead: 0.0,
                    space: 0.0,
                    sq_l: 0.0,
                    sq_r: 0.0,
                    tcy: 0,
                    continuation: false,
                    src: NO_SRC,
                    vert: VertGlyph::Upright {
                        ch: '\n',
                        dx: 0.0,
                        dy: 0.0,
                    },
                }),
                Inline::Anchor(id) => anchors.push((atoms.len(), id.clone())),
                Inline::RubyStart { annotation, style } => {
                    let s = self.ch.styles[*style as usize].clone();
                    let rt_fp = self.font_px(&s);
                    let ruby = if vertical && annotation.chars().any(is_upright_vertical) {
                        let mut upright = Vec::new();
                        for rc in annotation.chars() {
                            let rc = match vert_glyph(rc, |vc| self.has_vert(&s, vc)) {
                                VertGlyph::Upright { ch, .. } => ch,
                                VertGlyph::Sideways(ch) => ch,
                            };
                            let mut job = LayoutJob::default();
                            let mut fmt = self.vert_format(&s, 0.0);
                            fmt.extra_letter_spacing = 0.0;
                            let mut buf = [0u8; 4];
                            job.append(rc.encode_utf8(&mut buf), 0.0, fmt);
                            job.wrap.max_width = f32::INFINITY;
                            upright.push(self.fonts.layout_job(job));
                        }
                        let inline_len = upright.len() as f32 * rt_fp;
                        Ruby {
                            galley: None,
                            upright,
                            fp: rt_fp,
                            inline_len,
                            thickness: rt_fp,
                            first: atoms.len(),
                            end: atoms.len(),
                        }
                    } else {
                        let mut job = LayoutJob::default();
                        let fmt = if vertical {
                            self.vert_format(&s, 0.0)
                        } else {
                            self.format(&s, 0.0)
                        };
                        job.append(annotation, 0.0, fmt);
                        job.wrap.max_width = f32::INFINITY;
                        let g = self.fonts.layout_job(job);
                        let sz = g.size();
                        Ruby {
                            galley: Some(g),
                            upright: Vec::new(),
                            fp: rt_fp,
                            inline_len: sz.x,
                            thickness: sz.y,
                            first: atoms.len(),
                            end: atoms.len(),
                        }
                    };
                    rubies.push(ruby);
                    ruby_open = Some(rubies.len() - 1);
                }
                Inline::RubyEnd => {
                    if let Some(r) = ruby_open.take() {
                        rubies[r].end = atoms.len();
                    }
                }
                Inline::Box { items, style, link } => {
                    let (b, lead, trail) = self.inline_box(items, *style, w);
                    let outer = b.size.x;
                    self.state.boxes.push(b);
                    atoms.push(Atom {
                        ch: '\u{FFFC}',
                        kind: AKind::Box(self.state.boxes.len() - 1),
                        style: *style,
                        link: *link,
                        ruby: ruby_open,
                        w: outer + trail,
                        lead,
                        space: 0.0,
                        sq_l: 0.0,
                        sq_r: 0.0,
                        tcy: 0,
                        continuation: false,
                        src: NO_SRC,
                        vert: VertGlyph::Upright {
                            ch: '\u{FFFC}',
                            dx: 0.0,
                            dy: 0.0,
                        },
                    });
                }
            }
        }
        if let Some(r) = ruby_open {
            rubies[r].end = atoms.len();
        }
        if vertical {
            self.vertical_latin(&mut atoms);
            if ch.korean {
                vertical_hangul_clusters(&mut atoms);
            }
        }
        self.measure_runs(&mut atoms);
        let mut classes: Vec<PunctClass> = if self.p.squeeze_punct {
            atoms.iter().map(|a| self.punct_class(a)).collect()
        } else {
            vec![None; atoms.len()]
        };
        if ch.korean {
            if self.p.squeeze_punct {
                self.ko_punctuation(&mut atoms, &classes);
            }
            classes.fill(None);
        } else {
            // CLREQ 6.3.2.2. Adjacent punctuation shares its blank halves.
            for i in 1..atoms.len() {
                let (Some(ca), Some(cb)) = (classes[i - 1], classes[i]) else {
                    continue;
                };
                if !ca.0 && atoms[i - 1].sq_r == 0.0 {
                    atoms[i - 1].sq_r = ca.1;
                } else if cb.0 && atoms[i].sq_l == 0.0 {
                    atoms[i].sq_l = cb.1;
                }
            }
        }
        // A quarter em between Chinese and Latin letters or digits (CLREQ
        // 6.3.3); dropped at a line's start.
        if self.p.latin_gap {
            for i in 1..atoms.len() {
                let (a, b) = (&atoms[i - 1], &atoms[i]);
                if a.kind == AKind::Char
                    && b.kind == AKind::Char
                    && a.tcy == 0
                    && !b.continuation
                    && b.tcy == 0
                    && ((ideograph(a.ch) && latin_alnum(b.ch))
                        || (latin_alnum(a.ch) && ideograph(b.ch)))
                {
                    let fp = self
                        .font_px(self.style(a.style))
                        .max(self.font_px(self.style(b.style)));
                    atoms[i].space += fp * 0.25;
                }
            }
        }
        // A ruby longer than its base spreads the base.
        for r in &rubies {
            if r.end <= r.first {
                continue;
            }
            let base_w: f32 = atoms[r.first..r.end].iter().map(|x| x.w).sum();
            let pad = (r.inline_len - base_w) / 2.0;
            if pad > 0.0 {
                atoms[r.first].lead += pad;
                atoms[r.end - 1].w += pad;
            }
        }
        if atoms.is_empty() {
            for (_, id) in anchors {
                self.state.pending_anchors.push(id);
            }
            return;
        }
        let wraps = bs.white_space.wraps();
        let text_paragraph = ch.korean
            && first
            && block.paragraph
            && atoms
                .iter()
                .any(|a| a.kind == AKind::Char && !a.ch.is_whitespace());
        let fallback_indent = text_paragraph
            && match self.p.ko_indent {
                KoIndent::None => false,
                KoIndent::EveryParagraph => true,
                KoIndent::AfterHeading => {
                    self.state.ko_paragraph_seen && !self.state.ko_after_heading
                }
            };
        if text_paragraph {
            self.state.ko_paragraph_seen = true;
            self.state.ko_after_heading = false;
        }
        let indent = if first {
            bs.indent.map_or_else(
                || {
                    if fallback_indent {
                        self.font_px(&bs)
                    } else {
                        0.0
                    }
                },
                |len| len.px(self.p.base, w),
            )
        } else {
            0.0
        };
        let korean = ch.korean.then(|| self.ko_syllables(&bs));
        let can_break = |a: &Atom, b: &Atom| {
            let ws = wraps && ch.styles[b.style as usize].white_space.wraps();
            match korean {
                Some(syllables) => ko_break_ok(a, b, ws, syllables),
                None => break_ok(a, b, ws),
            }
        };
        // Lines of this block are justified ([`Flow::spread`]): a Korean
        // one only when the book says so.
        let justified = bs.align == Align::Justify
            || (korean.is_none() && bs.align == Align::Start && atoms.iter().any(|a| cjk(a.ch)));
        self.state.para += 1;
        let para = self.state.para;
        let body = self.is_body(&bs);
        // Lines (or vertical columns).
        let n = atoms.len();
        let mut anchor_iter = anchors.into_iter().peekable();
        let plan = plan_lines(
            &atoms,
            &classes,
            w,
            indent,
            self.p.base,
            justified,
            korean,
            can_break,
        );
        #[cfg(test)]
        let mut mid_word_run = 0;
        for (line_no, line) in plan.into_iter().enumerate() {
            let LinePlan {
                start,
                end,
                next,
                shrink,
            } = line;
            let last_line = next >= n;
            let forced = end != next;
            #[cfg(test)]
            if self.state.record_ko_stats {
                let stats = &mut self.state.ko_stats;
                if !last_line && !forced && end > start && mid_word(&atoms[end - 1], &atoms[end]) {
                    mid_word_run += 1;
                    stats.mid_word += 1;
                    stats.consecutive_runs += usize::from(mid_word_run == 2);
                    stats.longest_run = stats.longest_run.max(mid_word_run);
                } else {
                    mid_word_run = 0;
                }
                if last_line
                    && atoms
                        .iter()
                        .any(|a| hanstat::dict::hangul::is_syllable(a.ch))
                {
                    let syllables = atoms[start..end]
                        .iter()
                        .filter(|a| hanstat::dict::hangul::is_syllable(a.ch))
                        .count();
                    *stats.last_syllables.entry(syllables).or_default() += 1;
                    stats.wrapped_single_syllables += usize::from(syllables == 1 && line_no > 0);
                }
            }
            // Anchors of this line.
            while anchor_iter
                .peek()
                .is_some_and(|(at, _)| *at < next.max(start + 1))
            {
                let (_, id) = anchor_iter.next().unwrap();
                self.state.pending_anchors.push(id);
            }
            let line_indent = if line_no == 0 { indent } else { 0.0 };
            let justify_ok = !(last_line || forced);
            let squeezed = (shrink > 0.0).then(|| {
                let mut line = atoms[start..end].to_vec();
                if korean == Some(false) {
                    let room: f32 = (0..line.len())
                        .filter(|&i| ko_space(&line, i))
                        .map(|i| line[i].w)
                        .sum();
                    let ratio = (shrink / room).min(0.2);
                    for i in 0..line.len() {
                        if ko_space(&line, i) {
                            line[i].sq_r = line[i].w * ratio;
                        }
                    }
                } else {
                    compress(&mut line, &classes[start..end], shrink);
                }
                line
            });
            let line_atoms: &[Atom] = squeezed.as_deref().unwrap_or(&atoms[start..end]);
            self.state.meta = Some(LineMeta {
                para,
                first: line_no == 0,
                body,
            });
            if vertical {
                self.vertical_line(
                    line_atoms,
                    &imgs,
                    &rubies,
                    start,
                    &bs,
                    x0,
                    w,
                    line_indent,
                    justify_ok,
                    spoiler,
                );
            } else {
                self.line(
                    line_atoms,
                    &imgs,
                    &rubies,
                    start,
                    &bs,
                    block_style,
                    x0,
                    w,
                    line_indent,
                    justify_ok,
                    spoiler,
                );
            }
        }
        if let Some(u) = self.state.units.last_mut()
            && u.para == para
        {
            u.para_last = true;
        }
        for (_, id) in anchor_iter {
            self.state.pending_anchors.push(id);
        }
    }

    /// KLREQ 7.3.3. Treat the font's measured blank halves as part of the gap.
    fn ko_punctuation(&self, atoms: &mut [Atom], classes: &[PunctClass]) {
        let mark = |a: &Atom, chars: &str| {
            a.kind == AKind::Char && a.ruby.is_none() && a.tcy == 0 && chars.contains(a.ch)
        };
        for i in 1..atoms.len() {
            let (left, right) = atoms.split_at_mut(i);
            let (a, preceding) = left.split_last_mut().unwrap();
            let (b, rest) = right.split_first_mut().unwrap();
            if a.kind != AKind::Char
                || b.kind != AKind::Char
                || a.ch.is_whitespace()
                || b.ch.is_whitespace()
            {
                continue;
            }
            let closing = mark(a, KO_CLOSE);
            let opening = mark(b, KO_OPEN);
            if !closing && !opening {
                continue;
            }
            let after = classes[i - 1].filter(|c| !c.0).map_or(0.0, |c| c.1);
            let before = classes[i].filter(|c| c.0).map_or(0.0, |c| c.1);
            let em = || {
                self.font_px(self.style(a.style))
                    .max(self.font_px(self.style(b.style)))
            };
            if (closing && opening)
                || (closing && mark(b, KO_MIDDLE))
                || (mark(a, KO_MIDDLE) && opening)
            {
                a.sq_r = after;
                b.sq_l = before;
                b.space = em() * if closing && opening { 0.5 } else { 0.25 };
            } else if opening && mark(a, KO_OPEN) {
                b.sq_l = before;
            } else if closing && mark(b, KO_CLOSE) {
                a.sq_r = after;
            } else if opening && rest.first().is_some_and(|c| mark(c, KO_OPEN)) {
                b.space = (em() * 0.5 - before).max(0.0);
            } else if closing && preceding.last().is_some_and(|c| mark(c, KO_CLOSE)) {
                b.space = (em() * 0.5 - after).max(0.0);
            }
        }
    }

    /// Vertical text: runs of Latin letters, digits and ASCII punctuation
    /// are set sideways; one or two letters or digits alone, and short runs
    /// the book marks `text-combine-upright`, side by side in one cell.
    fn vertical_latin(&mut self, atoms: &mut [Atom]) {
        let korean = self.ch.korean;
        let mut i = 0;
        while i < atoms.len() {
            if atoms[i].kind != AKind::Char || !sideways_in_vertical(atoms[i].ch, korean) {
                i += 1;
                continue;
            }
            let combine = self.style(atoms[i].style).combine;
            let mut j = i + 1;
            while j < atoms.len() {
                let b = &atoms[j];
                let joins = b.kind == AKind::Char
                    && b.ruby == atoms[i].ruby
                    && self.style(b.style).combine == combine
                    && (sideways_in_vertical(b.ch, korean)
                        || (b.ch == ' '
                            && !combine
                            && atoms.get(j + 1).is_some_and(|c| {
                                c.kind == AKind::Char && sideways_in_vertical(c.ch, korean)
                            })));
                if !joins {
                    break;
                }
                j += 1;
            }
            let run = j - i;
            let tcy = if combine {
                run <= 4
            } else {
                run <= 2 && atoms[i..j].iter().all(|a| a.ch.is_ascii_alphanumeric())
            };
            if tcy {
                let s = self.style(atoms[i].style);
                let cell = self.font_px(s) + s.letter_spacing * self.p.base;
                atoms[i].tcy = run as u8;
                atoms[i].w = cell;
                atoms[i].vert = VertGlyph::Upright {
                    ch: atoms[i].ch,
                    dx: 0.0,
                    dy: 0.0,
                };
                for a in &mut atoms[i + 1..j] {
                    a.tcy = TCY_REST;
                    a.w = 0.0;
                }
            } else {
                for a in &mut atoms[i..j] {
                    a.vert = VertGlyph::Sideways(a.ch);
                }
            }
            i = j;
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn line(
        &mut self,
        atoms: &[Atom],
        imgs: &[(Img, Vec2)],
        rubies: &[Ruby],
        offset: usize,
        bs: &Style,
        block_style: StyleId,
        x0: f32,
        w: f32,
        indent: f32,
        justify_ok: bool,
        spoiler: Option<u32>,
    ) {
        // Trailing spaces hang.
        let mut len = atoms.len();
        while len > 0 && atoms[len - 1].ch == ' ' {
            len -= 1;
        }
        let atoms = &atoms[..len];
        let natural: f32 = atoms
            .iter()
            .enumerate()
            .map(|(i, a)| a.advance(i == 0))
            .sum();
        let avail = w - indent;
        let syllables = self.ch.korean && self.ko_syllables(bs);
        let (gaps, shift) = self.spread(atoms, bs.align, syllables, justify_ok, natural, avail);
        #[cfg(test)]
        if self.state.record_ko_stats {
            self.state.ko_stats.line(
                atoms,
                &gaps,
                (justify_ok && bs.align == Align::Justify).then_some(avail - natural),
            );
        }
        // Positions.
        let xs = positions(atoms, &gaps, x0 + indent + shift);
        // Segments: runs of text laid out as one galley, between images,
        // ruby bases, subscripts and places where the spacing changes.
        let is_sub = |st: StyleId| self.ch.styles[st as usize].valign == VAlign::Sub;
        let mut segs: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < atoms.len() {
            let a = &atoms[i];
            if matches!(a.kind, AKind::Image(_) | AKind::Box(_)) {
                segs.push((i, i + 1));
                i += 1;
                continue;
            }
            let a_sub = is_sub(a.style);
            let mut j = i + 1;
            while j < atoms.len()
                && atoms[j].kind == AKind::Char
                && atoms[j].ruby == a.ruby
                && is_sub(atoms[j].style) == a_sub
                && joins(atoms, &gaps, i, j)
            {
                j += 1;
            }
            segs.push((i, j));
            i = j;
        }
        // Galleys and vertical metrics.
        let (strut_h, strut_base) = self.strut(block_style);
        let mut above = strut_base;
        let mut below = strut_h - strut_base;
        struct Seg {
            x: f32,
            galley: Option<Arc<Galley>>,
            faux: Option<(Arc<Galley>, Vec2)>,
            base: f32,
            sub_shift: f32,
            img: Option<(usize, Vec2)>,
            bx: Option<usize>,
            ruby: Option<usize>,
            ascent: f32,
            /// Its atoms.
            atoms: (usize, usize),
        }
        let mut out: Vec<Seg> = Vec::new();
        for &(a, z) in &segs {
            let first = &atoms[a];
            if let AKind::Image(k) = first.kind {
                let size = imgs[k].1;
                above = above.max(size.y);
                out.push(Seg {
                    x: xs[a],
                    galley: None,
                    faux: None,
                    base: 0.0,
                    sub_shift: 0.0,
                    img: Some((k, size)),
                    bx: None,
                    ruby: None,
                    ascent: 0.0,
                    atoms: (a, z),
                });
                continue;
            }
            if let AKind::Box(k) = first.kind {
                let b = &self.state.boxes[k];
                above = above.max(b.base + b.top_gap);
                below = below.max((b.size.y - b.base) + b.bottom_gap);
                out.push(Seg {
                    x: xs[a],
                    galley: None,
                    faux: None,
                    base: 0.0,
                    sub_shift: 0.0,
                    img: None,
                    bx: Some(k),
                    ruby: None,
                    ascent: 0.0,
                    atoms: (a, z),
                });
                continue;
            }
            let extra = gaps[a];
            let mut job = LayoutJob::default();
            let mut faux_job: Option<LayoutJob> = None;
            let mut k = a;
            while k < z {
                let st = atoms[k].style;
                let s = self.ch.styles[st as usize].clone();
                let kai = self.kai_italic(&s, atoms[k].ch);
                let mut e = k + 1;
                while e < z && atoms[e].style == st && self.kai_italic(&s, atoms[e].ch) == kai {
                    e += 1;
                }
                let text: String = atoms[k..e].iter().map(|x| x.ch).collect();
                let fmt = self.format_of(&s, extra, kai);
                let faux = self.family_of(&s, kai).faux;
                if faux && faux_job.is_none() {
                    // The runs so far, invisible.
                    let mut fj = job.clone();
                    for sec in &mut fj.sections {
                        sec.format.color = Color32::TRANSPARENT;
                        sec.format.underline = Stroke::NONE;
                        sec.format.strikethrough = Stroke::NONE;
                    }
                    faux_job = Some(fj);
                }
                if let Some(fj) = &mut faux_job {
                    let mut f2 = fmt.clone();
                    if !faux {
                        f2.color = Color32::TRANSPARENT;
                    }
                    f2.underline = Stroke::NONE;
                    f2.strikethrough = Stroke::NONE;
                    fj.append(&text, 0.0, f2);
                }
                job.append(&text, 0.0, fmt);
                k = e;
            }
            job.wrap.max_width = f32::INFINITY;
            let g = self.fonts.layout_job(job);
            let fp = self.font_px(&self.ch.styles[first.style as usize]);
            let faux = faux_job.map(|mut fj| {
                fj.wrap.max_width = f32::INFINITY;
                (self.fonts.layout_job(fj), vec2((fp * 0.035).max(0.5), 0.0))
            });
            let base = baseline(&g);
            let sub_shift = if is_sub(first.style) { fp * 0.25 } else { 0.0 };
            let ascent = g
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map_or(base, |gl| gl.font_ascent);
            above = above.max(base);
            below = below.max(g.size().y - base + sub_shift);
            out.push(Seg {
                x: xs[a],
                galley: Some(g),
                faux,
                base,
                sub_shift,
                img: None,
                bx: None,
                ruby: first.ruby,
                ascent,
                atoms: (a, z),
            });
        }
        // Room for ruby above the base.
        let mut ruby_done = std::collections::HashSet::new();
        for s in &out {
            if let Some(r) = s.ruby
                && ruby_done.insert(r)
            {
                above = above.max(s.ascent + rubies[r].thickness + 1.0);
            }
        }
        let mut marks = Vec::new();
        if self.state.has_emphasis {
            for s in &out {
                let Some(base_galley) = &s.galley else {
                    continue;
                };
                for i in s.atoms.0..s.atoms.1 {
                    let a = &atoms[i];
                    let Some(galley) = self.emphasis_galley(a) else {
                        continue;
                    };
                    let y = if self.style(a.style).emphasis_under {
                        let y = base_galley.size().y - s.base + s.sub_shift;
                        below = below.max(y + galley.size().y);
                        y
                    } else {
                        let ruby = s.ruby.map_or(0.0, |r| rubies[r].thickness);
                        let y = s.sub_shift - s.ascent - ruby - galley.size().y;
                        above = above.max(-y);
                        y
                    };
                    let x = xs[i] + (cluster_width(&atoms[i..]) - galley.size().x) * 0.5;
                    marks.push((pos2(x, y), galley));
                }
            }
        }
        // Emit.
        self.flush_margin();
        self.snap_to_grid();
        let top = self.state.y;
        let baseline_y = top + above;
        let first_item = self.state.items.len();
        let mut ruby_drawn = std::collections::HashSet::new();
        let ems: Vec<f32> = atoms
            .iter()
            .map(|a| self.font_px(self.style(a.style)))
            .collect();
        let mut mids: Vec<f32> = ems.iter().map(|em| baseline_y - em * EM_MID).collect();
        for s in out {
            if let Some((k, size)) = s.img {
                self.state.items.push(Item::Image {
                    rect: Rect::from_min_size(pos2(s.x, baseline_y - size.y), size),
                    path: imgs[k].0.path.clone(),
                });
                continue;
            }
            if let Some(k) = s.bx {
                self.emit_box(k, pos2(s.x, baseline_y));
                continue;
            }
            let Some(g) = s.galley else { continue };
            let pos = pos2(s.x, baseline_y - s.base + s.sub_shift);
            if let Some(row) = g.rows.first() {
                for (k, gl) in (s.atoms.0..s.atoms.1).zip(&row.glyphs) {
                    mids[k] = pos.y + row.pos.y + gl.pos.y - ems[k] * EM_MID;
                }
            }
            if let Some(r) = s.ruby
                && ruby_drawn.insert(r)
                && let Some(rg) = &rubies[r].galley
            {
                let (ra, rz) = (rubies[r].first, rubies[r].end);
                // Centre over the whole base (which may span segments of this line).
                let a_local = ra.saturating_sub(offset);
                let z_local = rz.saturating_sub(offset).min(xs.len());
                if a_local < z_local {
                    let x_start = xs[a_local];
                    let x_end = xs[z_local - 1] + atoms[z_local - 1].w;
                    let rx = (x_start + x_end - rg.size().x) / 2.0;
                    let ry = baseline_y - s.ascent - rg.size().y;
                    self.state.items.push(Item::Text {
                        pos: pos2(rx, ry),
                        galley: rg.clone(),
                        angle: 0.0,
                        faux: None,
                    });
                }
            }
            self.state.items.push(Item::Text {
                pos,
                galley: g,
                angle: 0.0,
                faux: s.faux,
            });
        }
        self.state
            .items
            .extend(marks.into_iter().map(|(pos, galley)| Item::Text {
                pos: pos + vec2(0.0, baseline_y),
                galley,
                angle: 0.0,
                faux: None,
            }));
        let bottom = baseline_y + below;
        // Links.
        let unit = self.state.units.len();
        let mut i = 0;
        while i < atoms.len() {
            if let Some(l) = atoms[i].link {
                let mut j = i + 1;
                while j < atoms.len() && atoms[j].link == Some(l) {
                    j += 1;
                }
                let rect =
                    Rect::from_min_max(pos2(xs[i], top), pos2(xs[j - 1] + atoms[j - 1].w, bottom));
                self.state.links.push(Link {
                    rect,
                    target: l,
                    unit,
                });
                i = j;
            } else {
                i += 1;
            }
        }
        // Spoilers (blurred DuChinese sentence translations).
        if let Some(id) = spoiler
            && !atoms.is_empty()
        {
            let x_min = xs[0];
            let x_max = xs[atoms.len() - 1] + atoms[atoms.len() - 1].w;
            let fp = self.font_px(bs);
            let blobs = spoiler_blobs_horizontal(atoms, &xs, baseline_y, fp);
            self.state.spoilers.push(Spoiler {
                rect: Rect::from_min_max(pos2(x_min, top), pos2(x_max, bottom)),
                font_px: fp,
                blobs,
                id,
                unit,
            });
        }
        // Characters, for the dictionary.
        let start = self.state.hits.x.len() as u32;
        for (i, a) in atoms.iter().enumerate() {
            if a.kind == AKind::Char && a.src != NO_SRC {
                self.state.hits.x.push(xs[i] + a.sq_l);
                self.state.hits.w.push(a.w - a.sq_l - a.sq_r);
                self.state.hits.src.push(a.src);
                self.state.hits.em.push(ems[i]);
                self.state.hits.mid.push(mids[i]);
            }
        }
        let len = self.state.hits.x.len() as u32 - start;
        if len > 0 {
            self.state.hits.lines.push(HitLine {
                top,
                bottom,
                glyph_top: baseline_y - strut_base,
                glyph_bottom: baseline_y - strut_base + strut_h,
                unit,
                start,
                len,
            });
        }
        let chars = atoms
            .iter()
            .filter(|a| a.kind == AKind::Char && a.ch != ' ')
            .count();
        let han = atoms
            .iter()
            .filter(|a| a.kind == AKind::Char && a.src != NO_SRC && self.ch.counts_at(a.src, a.ch))
            .count() as u32;
        let n = self.state.items.len();
        self.state.y = bottom;
        self.push_unit(top, bottom, first_item..n, false, chars, han, spoiler);
    }

    /// Emit one vertical column (`vertical-rl`): characters flow top to bottom
    /// along `y0..y0 + h`, and columns advance right to left (`x = -b`).
    #[expect(clippy::too_many_arguments)]
    fn vertical_line(
        &mut self,
        atoms: &[Atom],
        imgs: &[(Img, Vec2)],
        rubies: &[Ruby],
        offset: usize,
        bs: &Style,
        y0: f32,
        h: f32,
        indent: f32,
        justify_ok: bool,
        spoiler: Option<u32>,
    ) {
        // Trailing spaces hang.
        let mut len = atoms.len();
        while len > 0 && atoms[len - 1].ch == ' ' {
            len -= 1;
        }
        let atoms = &atoms[..len];
        let natural: f32 = atoms
            .iter()
            .enumerate()
            .map(|(i, a)| a.advance(i == 0))
            .sum();
        let avail = h - indent;
        let syllables = self.ch.korean && self.ko_syllables(bs);
        let (gaps, shift) = self.spread(atoms, bs.align, syllables, justify_ok, natural, avail);
        #[cfg(test)]
        if self.state.record_ko_stats {
            self.state.ko_stats.line(
                atoms,
                &gaps,
                (justify_ok && bs.align == Align::Justify).then_some(avail - natural),
            );
        }
        // Inline (top-to-bottom) positions.
        let ys = positions(atoms, &gaps, y0 + indent + shift);
        // Column width around its vertical centerline: `right_half` is toward
        // block-start (+x), `left_half` toward block-end (-x).
        let body_fp = self.font_px(bs);
        let col_pitch = self.line_px(bs);
        let mut right_half = col_pitch * 0.5;
        let mut left_half = col_pitch * 0.5;
        let mut max_fp = body_fp;
        for a in atoms {
            match a.kind {
                AKind::Char => {
                    let s = self.style(a.style);
                    let fp = self.font_px(s);
                    let pitch = self.line_px(s);
                    max_fp = max_fp.max(fp);
                    right_half = right_half.max(pitch * 0.5);
                    left_half = left_half.max(pitch * 0.5);
                }
                AKind::Image(k) => {
                    let size = imgs[k].1;
                    right_half = right_half.max(size.x * 0.5);
                    left_half = left_half.max(size.x * 0.5);
                }
                _ => {}
            }
        }
        // Room for ruby on the right side of the column.
        let mut ruby_seen = std::collections::HashSet::new();
        for a in atoms {
            if let Some(r) = a.ruby
                && ruby_seen.insert(r)
            {
                let base_fp = self.font_px(self.style(a.style));
                right_half = right_half.max(base_fp * 0.5 + rubies[r].thickness + 1.5);
            }
        }
        let mut marks = Vec::new();
        if self.state.has_emphasis {
            for (i, a) in atoms.iter().enumerate() {
                let Some(galley) = self.emphasis_galley(a) else {
                    continue;
                };
                let s = self.style(a.style);
                let base = self.font_px(s) * 0.5;
                let x = if s.emphasis_left {
                    let edge = base + galley.size().x;
                    left_half = left_half.max(edge);
                    -edge
                } else {
                    let ruby = a.ruby.map_or(0.0, |r| rubies[r].thickness + 1.0);
                    right_half = right_half.max(base + ruby + galley.size().x);
                    base + ruby
                };
                marks.push((
                    pos2(
                        x,
                        ys[i] + (cluster_width(&atoms[i..]) - galley.size().y) * 0.5,
                    ),
                    galley,
                ));
            }
        }
        self.flush_margin();
        self.snap_to_grid();
        let b_start = self.state.y;
        let b_center = b_start + right_half;
        let b_end = b_center + left_half;
        let cx = -b_center;
        let first_item = self.state.items.len();
        self.state
            .items
            .extend(marks.into_iter().map(|(pos, galley)| Item::Text {
                pos: pos + vec2(cx, 0.0),
                galley,
                angle: 0.0,
                faux: None,
            }));

        // Emit upright chars, rotated sideways runs, and inline images.
        let mut i = 0;
        let mut ruby_drawn = std::collections::HashSet::new();
        while i < atoms.len() {
            let a = &atoms[i];
            if let AKind::Image(k) = a.kind {
                let size = imgs[k].1;
                self.state.items.push(Item::Image {
                    rect: Rect::from_min_size(pos2(cx - size.x * 0.5, ys[i]), size),
                    path: imgs[k].0.path.clone(),
                });
                i += 1;
                continue;
            }
            if a.kind != AKind::Char {
                i += 1;
                continue;
            }
            if a.tcy != 0 {
                if a.tcy != TCY_REST {
                    let z = (i + a.tcy as usize).min(atoms.len());
                    let text: String = atoms[i..z].iter().map(|x| x.ch).collect();
                    self.tate_chu_yoko(&text, a.style, cx, ys[i]);
                }
                i += 1;
                continue;
            }
            if let Some(r) = a.ruby
                && ruby_drawn.insert(r)
            {
                let rb = &rubies[r];
                let a_local = rb.first.saturating_sub(offset);
                let z_local = rb.end.saturating_sub(offset).min(ys.len());
                if a_local < z_local {
                    let base_fp = self.font_px(self.style(a.style));
                    let y_start = ys[a_local];
                    let y_end = ys[z_local - 1] + atoms[z_local - 1].w;
                    let rx_center = cx + base_fp * 0.5 + rb.thickness * 0.5 + 1.0;
                    if let Some(rg) = &rb.galley {
                        let ry = (y_start + y_end - rg.size().x) * 0.5;
                        let mid = baseline(rg) - rb.fp * 0.35;
                        self.state.items.push(Item::Text {
                            pos: pos2(rx_center + mid, ry),
                            galley: rg.clone(),
                            angle: std::f32::consts::FRAC_PI_2,
                            faux: None,
                        });
                    } else if !rb.upright.is_empty() {
                        let start_y = (y_start + y_end - rb.inline_len) * 0.5;
                        for (k, g) in rb.upright.iter().enumerate() {
                            let gx = rx_center - g.size().x * 0.5;
                            let gy = start_y + k as f32 * rb.fp + (rb.fp - g.size().y) * 0.5;
                            self.state.items.push(Item::Text {
                                pos: pos2(gx, gy),
                                galley: g.clone(),
                                angle: 0.0,
                                faux: None,
                            });
                        }
                    }
                }
            }
            match a.vert {
                VertGlyph::Upright { ch, dx, dy } => {
                    let mut end = i + 1;
                    if ch != ' ' && ch != '\u{3000}' {
                        let fp = self.font_px(self.style(a.style));
                        while end < atoms.len() && atoms[end].continuation {
                            end += 1;
                        }
                        let (g, faux) = if end == i + 1 {
                            self.vert_galley(ch, a.style)
                        } else {
                            let text: String = atoms[i..end].iter().map(|a| a.ch).collect();
                            self.upright_galley(&text, a.style, ch)
                        };
                        let gx = cx - g.size().x * 0.5 + dx * fp;
                        let gy = ys[i] + (fp - g.size().y) * 0.5 + dy * fp;
                        self.state.items.push(Item::Text {
                            pos: pos2(gx, gy),
                            galley: g,
                            angle: 0.0,
                            faux,
                        });
                    }
                    i = end;
                }
                VertGlyph::Sideways(_) => {
                    let mut j = i + 1;
                    while j < atoms.len()
                        && atoms[j].kind == AKind::Char
                        && atoms[j].tcy == 0
                        && matches!(atoms[j].vert, VertGlyph::Sideways(_))
                        && atoms[j].ruby == a.ruby
                        && joins(atoms, &gaps, i, j)
                    {
                        j += 1;
                    }
                    let mut job = LayoutJob::default();
                    let mut faux_job: Option<LayoutJob> = None;
                    let mut k = i;
                    while k < j {
                        let st = atoms[k].style;
                        let mut e = k + 1;
                        while e < j && atoms[e].style == st {
                            e += 1;
                        }
                        let text: String = atoms[k..e]
                            .iter()
                            .map(|x| match x.vert {
                                VertGlyph::Sideways(gc) => gc,
                                VertGlyph::Upright { ch, .. } => ch,
                            })
                            .collect();
                        let s = self.ch.styles[st as usize].clone();
                        let fmt = self.vert_format(&s, gaps[i]);
                        let faux = self.family_of(&s, false).faux;
                        if faux && faux_job.is_none() {
                            let mut fj = job.clone();
                            for sec in &mut fj.sections {
                                sec.format.color = Color32::TRANSPARENT;
                            }
                            faux_job = Some(fj);
                        }
                        if let Some(fj) = &mut faux_job {
                            let mut f2 = fmt.clone();
                            if !faux {
                                f2.color = Color32::TRANSPARENT;
                            }
                            fj.append(&text, 0.0, f2);
                        }
                        job.append(&text, 0.0, fmt);
                        k = e;
                    }
                    job.wrap.max_width = f32::INFINITY;
                    let g = self.fonts.layout_job(job);
                    let fp = self.font_px(&self.ch.styles[a.style as usize]);
                    let faux = faux_job.map(|mut fj| {
                        fj.wrap.max_width = f32::INFINITY;
                        (self.fonts.layout_job(fj), vec2(0.0, (fp * 0.035).max(0.5)))
                    });
                    // Rotating a horizontal box by +90° CW around `pos` maps
                    // galley y to `pos.x - y`; align cap-height center to `cx`.
                    let visual_mid = baseline(&g) - fp * 0.35;
                    let pos = pos2(cx + visual_mid, ys[i]);
                    self.state.items.push(Item::Text {
                        pos,
                        galley: g,
                        angle: std::f32::consts::FRAC_PI_2,
                        faux,
                    });
                    i = j;
                }
            }
        }

        // Vertical underline (left of column) and strikethrough (centerline).
        for strike in [false, true] {
            let mut k = 0;
            while k < atoms.len() {
                let s = self.style(atoms[k].style);
                let active =
                    atoms[k].kind == AKind::Char && if strike { s.strike } else { s.underline };
                if !active {
                    k += 1;
                    continue;
                }
                let st = atoms[k].style;
                let mut e = k + 1;
                while e < atoms.len() && atoms[e].kind == AKind::Char && atoms[e].style == st {
                    e += 1;
                }
                let s = self.ch.styles[st as usize].clone();
                let fp = self.font_px(&s);
                let color = self.color(&s);
                let width = (fp / 16.0).max(0.8);
                let x = if strike { cx } else { cx - fp * 0.56 };
                self.state.items.push(Item::Line {
                    a: pos2(x, ys[k]),
                    b: pos2(x, ys[e - 1] + atoms[e - 1].w),
                    width,
                    color,
                    style: LineStyle::Solid,
                });
                k = e;
            }
        }

        // Links.
        let unit = self.state.units.len();
        let mut i = 0;
        while i < atoms.len() {
            if let Some(l) = atoms[i].link {
                let mut j = i + 1;
                while j < atoms.len() && atoms[j].link == Some(l) {
                    j += 1;
                }
                let rect = Rect::from_min_max(
                    pos2(-b_end, ys[i]),
                    pos2(-b_start, ys[j - 1] + atoms[j - 1].w),
                );
                self.state.links.push(Link {
                    rect,
                    target: l,
                    unit,
                });
                i = j;
            } else {
                i += 1;
            }
        }

        // Characters, for selection, dictionary lookup, search and read-aloud.
        let glyph_half = (max_fp * 0.58).min(left_half.min(right_half));
        if let Some(id) = spoiler
            && !atoms.is_empty()
        {
            let y_min = ys[0];
            let y_max = ys[atoms.len() - 1] + atoms[atoms.len() - 1].w;
            let fp = self.font_px(bs);
            let blobs = spoiler_blobs_vertical(atoms, &ys, -b_center, fp);
            self.state.spoilers.push(Spoiler {
                rect: Rect::from_min_max(pos2(-b_end, y_min), pos2(-b_start, y_max)),
                font_px: fp,
                blobs,
                id,
                unit,
            });
        }
        let start = self.state.hits.x.len() as u32;
        for (i, a) in atoms.iter().enumerate() {
            if a.kind == AKind::Char && a.src != NO_SRC {
                self.state.hits.x.push(ys[i] + a.sq_l);
                self.state.hits.w.push(a.w - a.sq_l - a.sq_r);
                self.state.hits.src.push(a.src);
                let fp = self.font_px(self.style(a.style));
                self.state.hits.em.push(fp);
                self.state.hits.mid.push(b_center);
            }
        }
        let len = self.state.hits.x.len() as u32 - start;
        if len > 0 {
            self.state.hits.lines.push(HitLine {
                top: b_start,
                bottom: b_end,
                glyph_top: b_center - glyph_half,
                glyph_bottom: b_center + glyph_half,
                unit,
                start,
                len,
            });
        }
        let chars = atoms
            .iter()
            .filter(|a| a.kind == AKind::Char && a.ch != ' ')
            .count();
        let han = atoms
            .iter()
            .filter(|a| a.kind == AKind::Char && a.src != NO_SRC && self.ch.counts_at(a.src, a.ch))
            .count() as u32;
        let n = self.state.items.len();
        self.state.y = b_end;
        self.push_unit(b_start, b_end, first_item..n, false, chars, han, spoiler);
    }
}

pub(super) fn baseline(g: &Galley) -> f32 {
    g.rows
        .first()
        .and_then(|r| {
            r.glyphs
                .iter()
                .max_by(|a, b| a.font_height.total_cmp(&b.font_height))
                .map(|gl| gl.pos.y + r.pos.y)
        })
        .unwrap_or(g.size().y * 0.8)
}

/// Where each atom of a line starts along it, from `x`: squeezed marks
/// move into their blank halves, and the Chinese–Latin space is dropped at
/// the line's start.
fn positions(atoms: &[Atom], gaps: &[f32], mut x: f32) -> Vec<f32> {
    let mut xs = Vec::with_capacity(atoms.len());
    for (i, a) in atoms.iter().enumerate() {
        x += a.lead - a.sq_l + if i == 0 { 0.0 } else { a.space };
        xs.push(x);
        x += a.w - a.sq_r + gaps[i];
    }
    xs
}

/// Atom `j` can join the galley that starts at atom `i` (laid out with
/// letter spacing `gaps[i]`): it sits where the galley's own advances put it.
fn joins(atoms: &[Atom], gaps: &[f32], i: usize, j: usize) -> bool {
    let (a, b) = (&atoms[j - 1], &atoms[j]);
    b.continuation
        || (b.lead == 0.0
            && b.space == 0.0
            && b.sq_l == 0.0
            && a.sq_r == 0.0
            && gaps[j - 1] == gaps[i])
}

/// Leave a ragged edge when filling the measure would make visible holes.
const MAX_GAP: f32 = 0.125;

#[derive(Clone, Copy, Default)]
struct LinePlan {
    start: usize,
    end: usize,
    next: usize,
    shrink: f32,
}

fn punct_room(a: &Atom, class: PunctClass) -> f32 {
    match class {
        Some((true, room)) if a.sq_l == 0.0 => room,
        Some((false, room)) if a.sq_r == 0.0 => room,
        _ => 0.0,
    }
}

/// Use punctuation whitespace first, then reduce mixed-script gaps evenly,
/// retaining at least half of the normal quarter-em separation.
fn compress(line: &mut [Atom], classes: &[PunctClass], mut need: f32) {
    for (a, &class) in line.iter_mut().zip(classes).rev() {
        let take = need.min(punct_room(a, class));
        if let Some((open, _)) = class {
            if open {
                a.sq_l += take;
            } else {
                a.sq_r += take;
            }
        }
        need -= take;
        if need <= 0.0 {
            return;
        }
    }
    let spaces: f32 = line.iter().skip(1).map(|a| a.space).sum();
    if spaces > 0.0 {
        let scale = (1.0 - need / spaces).max(0.5);
        for a in line.iter_mut().skip(1) {
            a.space *= scale;
        }
    }
}

/// Compose each forced-break-delimited paragraph backwards. Prefix sums
/// keep a candidate O(1), and only the eight fullest legal lines compete.
/// Costs include the entire remaining paragraph, not just the next line.
/// Korean text's line costs in [`plan_lines`]: a break inside a word, and
/// another right after one (starting values, checked on PNG previews).
const MID_WORD: f64 = 0.5;
const MID_WORD_AGAIN: f64 = 1.5;

/// `korean`: Korean text, `Some(syllables)` (lines may break between
/// syllables): a break inside a word costs [`MID_WORD`], two lines in a
/// row ending inside words more, so one is taken only when it spaces the
/// lines clearly better.
#[expect(clippy::too_many_arguments)]
fn plan_lines(
    atoms: &[Atom],
    classes: &[PunctClass],
    width: f32,
    indent: f32,
    em: f32,
    justify: bool,
    korean: Option<bool>,
    can_break: impl Fn(&Atom, &Atom) -> bool,
) -> Vec<LinePlan> {
    #[derive(Default, Clone, Copy)]
    struct Metrics {
        natural: f64,
        min: f64,
        gaps: usize,
        stretch: f64,
        letters: usize,
        visible: usize,
    }
    let mut sums = Vec::with_capacity(atoms.len() + 1);
    let mut m = Metrics::default();
    sums.push(m);
    for (i, a) in atoms.iter().enumerate() {
        let advance = a.advance(false) as f64;
        if a.ch != ' ' {
            m.visible = i + 1;
        }
        m.natural += advance;
        match korean {
            None => {
                m.min += advance - (punct_room(a, classes[i]) + a.space * 0.5) as f64;
                m.gaps += usize::from(i > 0 && gap_opens(&atoms[i - 1], a));
                m.letters += usize::from(a.kind == AKind::Char && a.ch.is_alphanumeric());
            }
            Some(syllables) => {
                let space = ko_space(atoms, i);
                m.min += advance
                    - if justify && !syllables && space {
                        f64::from(a.w) * 0.2
                    } else {
                        0.0
                    };
                if space {
                    m.stretch += f64::from(a.w) * if syllables { 0.5 } else { 1.0 };
                }
                if i > 0 && ko_letter_gap(&atoms[i - 1], a) {
                    m.gaps += 1;
                }
                m.letters +=
                    usize::from(a.kind == AKind::Char && hanstat::dict::hangul::is_syllable(a.ch));
            }
        }
        sums.push(m);
    }
    let mut lines = Vec::new();
    let mut start = 0;
    while start < atoms.len() {
        let end = atoms[start..]
            .iter()
            .position(|a| a.kind == AKind::Break)
            .map_or(atoms.len(), |n| start + n);
        let next = end + usize::from(end < atoms.len());
        let measure = |i| width - if i == 0 { indent } else { 0.0 };
        // Trailing spaces hang outside the measure, just as they do at paint time.
        let visible = |i: usize, j: usize| sums[j].visible.max(i);
        let natural = |i: usize, j: usize| {
            (sums[visible(i, j)].natural - sums[i].natural) as f32 - atoms[i].space
        };
        if start == end || natural(start, end) <= measure(start) + 0.01 {
            lines.push(LinePlan {
                start,
                end,
                next,
                shrink: 0.0,
            });
            start = next;
            continue;
        }
        let mut breaks = vec![start];
        breaks.extend((start + 1..end).filter(|&i| can_break(&atoms[i - 1], &atoms[i])));
        breaks.push(end);
        let mut cost = vec![0.0f64; breaks.len()];
        let mut choices = vec![None; breaks.len()];
        for k in (0..breaks.len() - 1).rev() {
            let i = breaks[k];
            let avail = measure(i);
            let candidates = &breaks[k + 1..];
            let count = candidates.partition_point(|&j| {
                let leading_gap = atoms[i].space * if korean.is_some() { 1.0 } else { 0.5 };
                (sums[visible(i, j)].min - sums[i].min) as f32 - leading_gap <= avail + 0.01
            });
            let mut best = f64::INFINITY;
            for b in (k + 1..=k + count).rev().take(8) {
                let j = breaks[b];
                let room = avail - natural(i, j);
                let gaps = sums[visible(i, j)].gaps.saturating_sub(sums[i + 1].gaps);
                let stretch = match korean {
                    None => gaps as f32 * em * MAX_GAP,
                    Some(syllables) => {
                        (sums[visible(i, j)].stretch - sums[i].stretch) as f32
                            + gaps as f32 * em * if syllables { MAX_GAP } else { 0.03 }
                    }
                };
                let badness = if j == end
                    && i != start
                    && sums[j].letters - sums[i].letters == 1
                    && (justify || korean.is_some())
                {
                    100.0
                } else if room < -0.01 {
                    // A modest squeeze is preferable to opening up the whole line.
                    0.35 * (room / em).powi(2)
                } else if j == end || !justify {
                    0.0
                } else if room <= stretch + 0.01 {
                    let floor = if korean.is_some() { 0.01 } else { em * MAX_GAP };
                    (room / stretch.max(floor)).powi(2)
                } else {
                    2.0 + (room / em).powi(2)
                };
                let inside = |at: usize| {
                    korean.is_some()
                        && at > start
                        && at < end
                        && mid_word(&atoms[at - 1], &atoms[at])
                };
                let words = match (inside(i), inside(j)) {
                    (true, true) => MID_WORD + MID_WORD_AGAIN,
                    (_, true) => MID_WORD,
                    _ => 0.0,
                };
                let score = cost[b] + 1.0 + badness as f64 + words;
                if score < best {
                    best = score;
                    choices[k] = Some(b);
                }
                if !justify && korean.is_none() {
                    break;
                }
            }
            // An overlong word gets an emergency break during reconstruction.
            cost[k] = if best.is_finite() {
                best
            } else {
                cost[k + 1] + 1000.0
            };
        }
        let mut i = start;
        while i < end {
            let k = breaks.partition_point(|&b| b < i);
            let j = if breaks[k] == i
                && let Some(b) = choices[k]
            {
                breaks[b]
            } else {
                let mut j = i + 1;
                while j < end
                    && (atoms[j].continuation
                        || atoms[j].tcy == TCY_REST
                        || paired(&atoms[j - 1], &atoms[j])
                        || natural(i, j + 1) <= measure(i) + 0.01)
                {
                    j += 1;
                }
                // Resume normal composition at the next legal opportunity.
                let legal = breaks.partition_point(|&b| b <= j);
                if breaks[legal - 1] > i {
                    breaks[legal - 1]
                } else {
                    j
                }
            };
            lines.push(LinePlan {
                start: i,
                end: j,
                next: if j == end { next } else { j },
                shrink: (natural(i, j) - measure(i)).max(0.0),
            });
            i = j;
        }
        start = next;
    }
    lines
}

fn word_weight(slice: &[Atom]) -> f32 {
    let mut h = 0u32;
    let mut dense = 0usize;
    for a in slice {
        h = h.wrapping_mul(31).wrapping_add(a.ch as u32);
        if a.ch.is_alphanumeric() {
            dense += 1;
        }
    }
    let len_bias = (dense.min(7) as f32 / 7.0) * 0.14;
    let jitter = ((h % 11) as f32 / 10.0) * 0.18;
    (0.68 + len_bias + jitter).min(1.0)
}

fn push_word_blobs_horizontal(
    blobs: &mut Vec<SpoilerBlob>,
    atoms: &[Atom],
    xs: &[f32],
    start: usize,
    end: usize,
    baseline_y: f32,
    fp: f32,
) {
    // Split long words into ~2-em chunks so every blob has a consistent
    // aspect ratio and gentle organic undulation along the line.
    let mut s = start;
    while s < end {
        let mut e = s + 1;
        while e < end && (xs[e] - xs[s]) < fp * 1.9 {
            e += 1;
        }
        // Avoid leaving a tiny 1-char orphan chunk at the end of a word.
        if end - e == 1 {
            e = end;
        }
        let slice = &atoms[s..e];
        let x0 = xs[s];
        let x1 = xs[e - 1] + atoms[e - 1].w;
        let has_tall = slice.iter().any(|a| {
            a.ch.is_uppercase() || matches!(a.ch, 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't')
        });
        let has_desc = slice
            .iter()
            .any(|a| matches!(a.ch, 'g' | 'j' | 'p' | 'q' | 'y'));
        let y0 = baseline_y - fp * if has_tall { 0.68 } else { 0.54 };
        let y1 = baseline_y + fp * if has_desc { 0.14 } else { 0.02 };
        blobs.push(SpoilerBlob {
            rect: Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)),
            weight: word_weight(slice),
        });
        s = e;
    }
}

fn spoiler_blobs_horizontal(
    atoms: &[Atom],
    xs: &[f32],
    baseline_y: f32,
    fp: f32,
) -> Vec<SpoilerBlob> {
    let mut blobs = Vec::new();
    let mut i = 0;
    while i < atoms.len() {
        while i < atoms.len() && (atoms[i].ch == ' ' || atoms[i].ch == '\u{3000}') {
            i += 1;
        }
        if i >= atoms.len() {
            break;
        }
        let start = i;
        while i < atoms.len() && atoms[i].ch != ' ' && atoms[i].ch != '\u{3000}' {
            i += 1;
        }
        push_word_blobs_horizontal(&mut blobs, atoms, xs, start, i, baseline_y, fp);
    }
    blobs
}

fn spoiler_blobs_vertical(atoms: &[Atom], ys: &[f32], cx: f32, fp: f32) -> Vec<SpoilerBlob> {
    let mut blobs = Vec::new();
    let half = fp * 0.30;
    let mut i = 0;
    while i < atoms.len() {
        while i < atoms.len() && (atoms[i].ch == ' ' || atoms[i].ch == '\u{3000}') {
            i += 1;
        }
        if i >= atoms.len() {
            break;
        }
        let start = i;
        while i < atoms.len() && atoms[i].ch != ' ' && atoms[i].ch != '\u{3000}' {
            i += 1;
        }
        let slice = &atoms[start..i];
        let y0 = ys[start];
        let y1 = ys[i - 1] + atoms[i - 1].w;
        blobs.push(SpoilerBlob {
            rect: Rect::from_min_max(pos2(cx - half, y0), pos2(cx + half, y1)),
            weight: word_weight(slice),
        });
    }
    blobs
}

fn near_white(c: Color32) -> bool {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    a < 10 || (r > 235 && g > 235 && b > 235)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::FontFamily;

    /// A document laid out with the app's fonts, `cols` characters of 20 px wide.
    fn lay_out_html(html: &str, cols: f32) -> (Chapter, ChapterLayout) {
        lay_out_html_in_steps(html, cols, false)
    }

    fn lay_out_html_in_steps(html: &str, cols: f32, sliced: bool) -> (Chapter, ChapterLayout) {
        lay_out_html_with(html, cols, sliced, None)
    }

    fn lay_out_html_with(
        html: &str,
        cols: f32,
        sliced: bool,
        paragraph_spacing: Option<f32>,
    ) -> (Chapter, ChapterLayout) {
        use super::super::tree::{Source, build_doc, ua_rules};
        let ctx = eframe::egui::Context::default();
        // The bundled LXGW WenKai first: the same glyphs on every machine
        // (CI machines may have no Chinese font, which makes them 0 wide).
        let mut defs = eframe::egui::FontDefinitions::default();
        defs.font_data.insert(
            "wenkai".into(),
            Arc::new(eframe::egui::FontData::from_static(
                crate::png_report::WENKAI,
            )),
        );
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "wenkai".into());
        ctx.set_fonts(defs);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &Default::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                korean: false,
            },
        );
        let p = Params {
            base: 20.0,
            content_w: 20.0 * cols,
            page_h: 2000.0,
            line_spacing: 1.75,
            paragraph_spacing,
            squeeze_punct: true,
            latin_gap: true,
            fonts: super::super::fonts::Installed {
                serif: FontFamily::Proportional,
                sans: FontFamily::Proportional,
                kai: FontFamily::Proportional,
                serif_vert: super::super::fonts::VertForms::from_font(crate::png_report::WENKAI, 0),
                sans_vert: super::super::fonts::VertForms::from_font(crate::png_report::WENKAI, 0),
                kai_vert: super::super::fonts::VertForms::from_font(crate::png_report::WENKAI, 0),
                variants: Default::default(),
                body_weight: None,
                key: Default::default(),
            },
            serif_default: true,
            text: Color32::BLACK,
            link: Color32::BLUE,
            rule: Color32::GRAY,
            page: Color32::WHITE,
            dark: false,
            vertical: false,
            popup: None,
            ko_breaks: KoBreaks::Auto,
            ko_indent: Default::default(),
        };
        let mut images = Images::with_source("test", Arc::new(|_: &str| None));
        let l = if sliced {
            let mut work = LayoutWork::default();
            let mut result = None;
            let mut frames = 0;
            loop {
                ctx.run_ui(Default::default(), |ui| {
                    if result.is_none() {
                        result = ui.ctx().fonts_mut(|f| {
                            work.advance(&ch, &p, f, &mut images, Some(std::time::Instant::now()))
                        });
                    }
                })
                .textures_delta
                .clear();
                frames += 1;
                if let Some(layout) = result {
                    assert!(frames > 1);
                    break layout;
                }
                assert!(frames < 100, "the chapter never finished");
            }
        } else {
            ctx.fonts_mut(|f| layout(&ch, &p, f, &mut images))
        };
        (ch, l)
    }

    /// The reader's paragraph spacing takes the place of the book's margins
    /// between paragraphs; headings keep theirs; `None` leaves the book's.
    #[test]
    fn paragraph_spacing_replaces_the_books() {
        let html = r#"<html><body><h1 style="margin: 0 0 30px">标</h1>
            <p style="margin: 2em 0">一。</p><p style="margin: 0">二。</p><p>三。</p>
            <div>四。</div></body></html>"#;
        let tops = |spacing: Option<f32>| -> Vec<f32> {
            let (ch, l) = lay_out_html_with(html, 12.0, false, spacing);
            "标一二三四"
                .chars()
                .map(|c| {
                    let i = ch.chars.iter().position(|&x| x == c).unwrap() as u32;
                    l.char_rects(0, i..i + 1)[0].top()
                })
                .collect()
        };
        let gaps = |t: Vec<f32>| -> Vec<f32> { t.windows(2).map(|w| w[1] - w[0]).collect() };
        let line = 20.0 * 1.75;
        let book = gaps(tops(None));
        // The book's margins of half a line or more round to whole lines
        // (the line grid): its 2em (40 px) to one line of 35.
        assert!(
            (book[1] - (line + 35.0)).abs() < 0.5,
            "the book's 2em: {book:?}"
        );
        // 0 after 二, but 三 has the default 1em (20 px) before it: a line.
        assert!(
            (book[2] - (line + 35.0)).abs() < 0.5,
            "the default 1em: {book:?}"
        );
        let tight = gaps(tops(Some(0.0)));
        let spaced = gaps(tops(Some(0.5)));
        for i in 1..4 {
            assert!((tight[i] - line).abs() < 0.5, "no space: {tight:?}");
            assert!(
                (spaced[i] - (line + 10.0)).abs() < 0.5,
                "half a line: {spaced:?}"
            );
        }
        // The heading's own margin stays; the paragraph's larger 2em before
        // it, which the book's collapsed to, goes. The text after the
        // heading then goes down to the line grid, so both may end up on
        // the same grid line.
        assert!((spaced[0] - tight[0]).abs() < 0.5);
        assert!(book[0] >= spaced[0] - 0.5, "{book:?} {spaced:?}");
        assert!((book[0] / line).fract() < 0.01, "on the grid: {book:?}");
    }

    /// Blank paragraphs (`<p><br/></p>` between paragraphs) fold into the
    /// reader's spacing, keeping their anchors; table of contents entries
    /// (paragraphs that are only a link) keep the book's spacing.
    #[test]
    fn paragraph_spacing_folds_blank_lines_and_skips_contents() {
        let html = r##"<html><body><p style="margin: 0">一。</p><p id="gap"><br/></p>
            <p style="margin: 0">二。</p><p style="margin: 0"><br/></p><p style="margin: 0"><br/></p>
            <p style="margin: 0">三。</p>
            <p style="margin: 0"><a href="#gap">甲</a></p><p style="margin: 0"><a href="#gap">乙</a></p>
            </body></html>"##;
        let tops = |spacing: Option<f32>| -> (Vec<f32>, Option<usize>) {
            let (ch, l) = lay_out_html_with(html, 12.0, false, spacing);
            let t = "一二三甲乙"
                .chars()
                .map(|c| {
                    let i = ch.chars.iter().position(|&x| x == c).unwrap() as u32;
                    l.char_rects(0, i..i + 1)[0].top()
                })
                .collect();
            (t, l.page_of_anchor("gap"))
        };
        let gaps = |t: &[f32]| -> Vec<f32> { t.windows(2).map(|w| w[1] - w[0]).collect() };
        let line = 20.0 * 1.75;
        let (book, anchor) = tops(None);
        let book = gaps(&book);
        // The book's: a blank line (plus its 1em) and two blank lines.
        assert!(book[0] > 2.0 * line && book[1] > 2.9 * line, "{book:?}");
        let (spaced, spaced_anchor) = tops(Some(0.5));
        let spaced = gaps(&spaced);
        assert!((spaced[0] - (line + 10.0)).abs() < 0.5, "{spaced:?}");
        assert!((spaced[1] - (line + 10.0)).abs() < 0.5, "{spaced:?}");
        // The contents entries: no space between them, as the book has it.
        assert!((spaced[3] - line).abs() < 0.5, "{spaced:?}");
        assert_eq!(spaced_anchor, anchor);
        assert!(anchor.is_some());
    }

    #[test]
    fn nested_blocks_keep_the_same_layout_across_frames() {
        let html = r#"<html><body><div style="margin: 1em; padding: 1em; background: #afa">
            <section><p>第一段。</p><p id="next">第二段，<strong>有点长有点长有点长</strong>。</p></section>
            <p>最后一段。</p></div></body></html>"#;
        let (chapter, full) = lay_out_html(html, 12.0);
        let (_, sliced) = lay_out_html_in_steps(html, 12.0, true);
        assert_eq!(full.items.len(), sliced.items.len());
        assert_eq!(full.decos, sliced.decos);
        assert_eq!(full.page_of_anchor("next"), sliced.page_of_anchor("next"));
        assert_eq!(full.pages.len(), sliced.pages.len());
        for page in 0..full.pages.len() {
            let range = 0..chapter.chars.len() as u32;
            assert_eq!(
                full.char_rects(page, range.clone()),
                sliced.char_rects(page, range)
            );
        }
    }

    /// The text is indexed in layout order with block boundaries, and the
    /// character under a point and the boxes of a range come back from the
    /// layout, across a line break.
    #[test]
    fn characters_under_the_pointer() {
        let (ch, l) = lay_out_html(
            "<html><body><p>你好世界</p><p>第二段<ruby>文<rt>wén</rt></ruby>字很长很长很长很长很长</p></body></html>",
            8.0,
        );
        let text: String = ch.chars.iter().collect();
        assert_eq!(text, "你好世界\0第二段文字很长很长很长很长很长\0");
        // Every character's box finds the character back.
        for src in 0..ch.chars.len() as u32 {
            if ch.chars[src as usize] == '\0' {
                assert!(l.char_rects(0, src..src + 1).is_empty());
                continue;
            }
            let r = l.char_rects(0, src..src + 1);
            assert_eq!(r.len(), 1, "one box for {src}");
            assert_eq!(l.char_at(0, r[0].center()), Some(src), "at {src}");
        }
        // The second paragraph wraps: one box per line, top to bottom. (How
        // many lines depends on the fonts installed: CI machines may have no
        // Chinese font.)
        let lines = l.char_rects(0, 5..21);
        assert!(lines.len() >= 2, "{lines:?}");
        assert!(lines.windows(2).all(|w| w[0].bottom() <= w[1].top() + 0.5));
        // Off the text: nothing.
        // Many ranges at once: the same boxes.
        let spans: Vec<(Range<u32>, u32)> = [0..2, 2..5, 5..21, 23..24]
            .into_iter()
            .enumerate()
            .map(|(i, r)| (r, i as u32))
            .collect();
        let mut got = Vec::new();
        l.span_boxes(0, &spans, |v, b| got.push((v, b.rect)));
        let mut want: Vec<(u32, Rect)> = spans
            .iter()
            .flat_map(|(r, v)| l.char_rects(0, r.clone()).into_iter().map(|b| (*v, b)))
            .collect();
        want.sort_by(|a, b| {
            (a.1.top(), a.1.left())
                .partial_cmp(&(b.1.top(), b.1.left()))
                .unwrap()
        });
        assert_eq!(got.len(), want.len());
        for ((v, g), (u, w)) in got.iter().zip(&want) {
            // The same characters, in their own box inside the line's.
            assert_eq!((v, g.left(), g.right()), (u, w.left(), w.right()));
            assert!(w.top() < g.top() && g.bottom() < w.bottom(), "{g:?} {w:?}");
            assert_eq!(g.height().round(), 20.0);
        }
        let all = l.page_src(0);
        assert!(l.char_rects(0, all.start..all.start + 1).len() == 1);
        assert!(l.char_rects(0, all.end - 1..all.end).len() == 1);
        assert!(l.char_rects(0, all.end..u32::MAX).is_empty());
        let first = l.char_rects(0, 0..4)[0];
        assert_eq!(l.char_at(0, first.right_center() + vec2(5.0, 0.0)), None);
        assert_eq!(
            l.char_at(0, pos2(first.left() - 5.0, first.center().y)),
            None
        );
        assert_eq!(l.char_at(0, pos2(10.0, -50.0)), None);
        assert_eq!(l.char_at(5, pos2(10.0, 10.0)), None, "no such page");
    }

    fn atom(ch: char) -> Atom {
        Atom {
            ch,
            kind: AKind::Char,
            style: 0,
            link: None,
            ruby: None,
            w: 1.0,
            lead: 0.0,
            space: 0.0,
            sq_l: 0.0,
            sq_r: 0.0,
            tcy: 0,
            continuation: false,
            src: 0,
            vert: VertGlyph::Upright {
                ch,
                dx: 0.0,
                dy: 0.0,
            },
        }
    }

    fn ok(a: char, b: char) -> bool {
        break_ok(&atom(a), &atom(b), true)
    }

    /// Korean breaks (KLREQ §7.1): between syllables only in syllable
    /// mode, never before closing marks or the middle dot, and curly
    /// quotes are Western marks, not CJK ones.
    #[test]
    fn korean_breaks_follow_the_mode() {
        let ko = |a: char, b: char, syl: bool| ko_break_ok(&atom(a), &atom(b), true, syl);
        assert!(ko('해', '리', true) && !ko('해', '리', false));
        assert!(
            ko('漢', '字', true) && !ko('字', '를', false),
            "Hanja is part of the word"
        );
        assert!(ko(' ', '포', false) && ko(' ', '포', true));
        for b in ['.', ',', '”', '’', '?', '!', '·', ')'] {
            assert!(!ko('다', b, true), "never before {b}");
        }
        assert!(!ko('“', '안', true), "never after an opening quote");
        assert!(!ko('”', '이', true), "“안녕”이라고 stays whole");
        assert!(
            !ko('1', '0', true) && !ko('0', '년', true),
            "digits and their unit"
        );
        // In Chinese text the curly quotes still allow breaks beside them.
        assert!(ok('”', '他'));
        // Hangul is not Latin: no Chinese–Latin gap inside 加減하다.
        assert!(!latin_alnum('하') && latin_alnum('a'));
        // Justification never widens beside the Western marks in Korean.
        assert!(!ko_space(&[atom('…'), atom(' '), atom('그')], 1));
        assert!(ko_letter_gap(&atom('해'), &atom('리')));
        assert!(gap_opens(&atom('…'), &atom('他')));
    }

    /// In syllable mode a line breaks at a space when that spaces the lines
    /// about as well; inside a word only when it is clearly better. In word
    /// mode never inside a word.
    #[test]
    fn korean_lines_prefer_spaces() {
        let atoms: Vec<Atom> = "가나다라 마바 사아자차카타파하".chars().map(atom).collect();
        let lines = |width: f32, syl: bool| -> Vec<String> {
            plan_lines(
                &atoms,
                &vec![None; atoms.len()],
                width,
                0.0,
                1.0,
                true,
                Some(syl),
                |a, b| ko_break_ok(a, b, true, syl),
            )
            .iter()
            .map(|l| {
                atoms[l.start..l.end]
                    .iter()
                    .map(|a| a.ch)
                    .collect::<String>()
                    .trim()
                    .to_owned()
            })
            .collect()
        };
        // Eight wide: "가나다라 마바" fits whole (7), the space break wins.
        let syl = lines(8.0, true);
        assert_eq!(syl[0], "가나다라 마바", "{syl:?}");
        // A long word with no space in reach breaks between syllables.
        assert!(syl.iter().all(|l| l.chars().count() <= 8), "{syl:?}");
        // Word mode: only at spaces (the long word overflows instead).
        let words = lines(8.0, false);
        assert_eq!(words, ["가나다라 마바", "사아자차카타파하"], "{words:?}");
    }

    #[test]
    fn east_asian_line_breaking() {
        assert!(ok('的', '人'));
        // Closing punctuation never starts a line; opening never ends one.
        for p in [
            '，', '。', '」', '』', '）', '！', '？', '、', '…', '”', '》',
        ] {
            assert!(!ok('字', p), "{p} at line start");
        }
        for p in ['「', '（', '《', '“'] {
            assert!(!ok(p, '字'), "{p} at line end");
        }
        // Dashes and ellipses stay whole.
        assert!(!ok('—', '—'));
        assert!(!ok('…', '…'));
        assert!(ok('。', '「'));
        // Latin words break at spaces only.
        assert!(!ok('a', 'b'));
        assert!(ok(' ', 'b'));
        assert!(!ok('a', ' '));
        assert!(ok('a', '字'));
        // nowrap
        assert!(!break_ok(&atom('的'), &atom('人'), false));
    }

    fn lay_out_vertical(
        html: &str,
        rows: f32,
        page_w: f32,
        sliced: bool,
    ) -> (Chapter, ChapterLayout) {
        use super::super::tree::{Source, build_doc, ua_rules};
        let ctx = eframe::egui::Context::default();
        let mut defs = eframe::egui::FontDefinitions::default();
        defs.font_data.insert(
            "wenkai".into(),
            Arc::new(eframe::egui::FontData::from_static(
                crate::png_report::WENKAI,
            )),
        );
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "wenkai".into());
        ctx.set_fonts(defs);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &Default::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                korean: false,
            },
        );
        let vert = super::super::fonts::VertForms::from_font(crate::png_report::WENKAI, 0);
        let p = Params {
            base: 20.0,
            content_w: page_w,
            page_h: 20.0 * rows,
            line_spacing: 1.75,
            paragraph_spacing: None,
            squeeze_punct: true,
            latin_gap: true,
            fonts: super::super::fonts::Installed {
                serif: FontFamily::Proportional,
                sans: FontFamily::Proportional,
                kai: FontFamily::Proportional,
                serif_vert: vert,
                sans_vert: vert,
                kai_vert: vert,
                variants: Default::default(),
                body_weight: None,
                key: Default::default(),
            },
            serif_default: true,
            text: Color32::BLACK,
            link: Color32::BLUE,
            rule: Color32::GRAY,
            page: Color32::WHITE,
            dark: false,
            vertical: true,
            popup: None,
            ko_breaks: KoBreaks::Auto,
            ko_indent: Default::default(),
        };
        let mut images = Images::with_source("test", Arc::new(|_: &str| None));
        let l = if sliced {
            let mut work = LayoutWork::default();
            let mut result = None;
            let mut frames = 0;
            loop {
                ctx.run_ui(Default::default(), |ui| {
                    if result.is_none() {
                        result = ui.ctx().fonts_mut(|f| {
                            work.advance(&ch, &p, f, &mut images, Some(std::time::Instant::now()))
                        });
                    }
                })
                .textures_delta
                .clear();
                frames += 1;
                if let Some(layout) = result {
                    break layout;
                }
                assert!(frames < 100, "vertical chapter never finished");
            }
        } else {
            ctx.fonts_mut(|f| layout(&ch, &p, f, &mut images))
        };
        (ch, l)
    }

    #[test]
    fn vertical_columns_hit_testing_and_slicing() {
        let html = r#"<html><body>
            <p>你好世界</p>
            <p>第二段<ruby>文<rt>wén</rt></ruby>字很长很长很长很长很长，还有ABC123。</p>
        </body></html>"#;
        let (ch, l) = lay_out_vertical(html, 8.0, 800.0, false);
        assert!(l.vertical);
        assert_eq!(l.pages.len(), 1);
        // Every non-sentinel character round-trips through char_rects and char_at.
        for src in 0..ch.chars.len() as u32 {
            if ch.chars[src as usize] == '\0' {
                assert!(l.char_rects(0, src..src + 1).is_empty());
                continue;
            }
            let r = l.char_rects(0, src..src + 1);
            assert_eq!(r.len(), 1, "one box for {src}");
            assert_eq!(l.char_at(0, r[0].center()), Some(src), "at {src}");
        }
        // Within the first paragraph (one column), characters run top to bottom.
        let c0 = l.char_rects(0, 0..1)[0];
        let c1 = l.char_rects(0, 1..2)[0];
        assert!(c0.bottom() <= c1.top() + 0.5, "{c0:?} vs {c1:?}");
        // The second paragraph wraps across columns moving right to left.
        let cols = l.char_rects(0, 5..ch.chars.len() as u32);
        assert!(cols.len() >= 2, "{cols:?}");
        assert!(
            cols.windows(2).all(|w| w[0].left() >= w[1].right() - 0.5),
            "columns must advance right to left: {cols:?}"
        );
        // Right of the first column is caret 0; left of the last column is the end.
        let first_col = l.char_rects(0, 0..4)[0];
        assert_eq!(
            l.caret_near(0, pos2(first_col.right() + 50.0, first_col.center().y)),
            Some(0)
        );
        let last_col = *cols.last().unwrap();
        let last_src = ch.chars.iter().rposition(|&c| c != '\0').expect("has text") as u32;
        assert_eq!(
            l.caret_near(0, pos2(last_col.left() - 50.0, last_col.center().y)),
            Some(last_src + 1)
        );
        // Page offset places the first column inside [0, content_w].
        let shift = l.page_shift(0);
        let placed = first_col.translate(shift);
        assert!(
            placed.left() >= 0.0 && placed.right() <= 800.5,
            "{placed:?}"
        );
        // Sliced layout matches full layout.
        let (_, sliced) = lay_out_vertical(html, 8.0, 800.0, true);
        assert_eq!(l.pages.len(), sliced.pages.len());
        let all = 0..ch.chars.len() as u32;
        assert_eq!(l.char_rects(0, all.clone()), sliced.char_rects(0, all));
    }

    #[test]
    fn vertical_punctuation_and_fallbacks() {
        // With vertical forms available.
        let all = |_: char| true;
        assert_eq!(
            vert_glyph('「', all),
            VertGlyph::Upright {
                ch: '﹁',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('“', all),
            VertGlyph::Upright {
                ch: '﹁',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('。', all),
            VertGlyph::Upright {
                ch: '︒',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('—', all),
            VertGlyph::Upright {
                ch: '︱',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('A', all),
            VertGlyph::Upright {
                ch: 'A',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('9', all),
            VertGlyph::Upright {
                ch: '9',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(vert_glyph('～', all), VertGlyph::Sideways('～'));
        assert_eq!(vert_glyph('-', all), VertGlyph::Sideways('-'));
        assert_eq!(
            vert_glyph('(', all),
            VertGlyph::Upright {
                ch: '︵',
                dx: 0.0,
                dy: 0.0
            }
        );
        assert_eq!(
            vert_glyph('字', all),
            VertGlyph::Upright {
                ch: '字',
                dx: 0.0,
                dy: 0.0
            }
        );

        // Without vertical forms in the primary font: brackets/dashes rotate,
        // stops nudge optically upright.
        let none = |_: char| false;
        assert_eq!(vert_glyph('「', none), VertGlyph::Sideways('「'));
        assert_eq!(vert_glyph('—', none), VertGlyph::Sideways('—'));
        assert_eq!(vert_glyph('…', none), VertGlyph::Sideways('…'));
        assert_eq!(
            vert_glyph('。', none),
            VertGlyph::Upright {
                ch: '。',
                dx: 0.45,
                dy: -0.45
            }
        );
    }

    #[test]
    fn page_of_offset_handles_zero_text_and_image_pages() {
        let unit = |text: usize, image_only: bool| Unit {
            top: 0.0,
            bottom: 10.0,
            items: 0..0,
            break_before: false,
            image_only,
            text,
            han: 0,
            spoiler: None,
            para: 0,
            para_first: false,
            para_last: false,
            heading: false,
            body: false,
        };
        let make = |pages: &[(usize, bool)], text_total: usize| ChapterLayout {
            items: Vec::new(),
            units: pages.iter().map(|&(t, img)| unit(t, img)).collect(),
            decos: Vec::new(),
            pages: (0..pages.len())
                .map(|i| Page {
                    y0: 0.0,
                    units: i..i + 1,
                    center: pages[i].1,
                })
                .collect(),
            anchors: HashMap::new(),
            links: Vec::new(),
            spoilers: Vec::new(),
            hits: Hits::default(),
            text_total,
            han_total: 0,
            vertical: false,
            content_w: 400.0,
            ko_stats: KoStats::default(),
        };

        // Leading illustrations before text: offset 0 stays on page 0; offset > 0 lands on text.
        let leading = make(&[(0, true), (0, true), (0, false), (300, false)], 600);
        assert_eq!(leading.page_of_offset(0), 0);
        assert_eq!(leading.page_of_offset(1), 2);
        assert_eq!(leading.page_of_offset(299), 2);
        assert_eq!(leading.page_of_offset(300), 3);
        assert_eq!(leading.page_of_offset(999), 3);

        // All-image chapter: offset 0 stays on page 0 (never jumps to the last page).
        let images_only = make(&[(0, true), (0, true), (0, true)], 0);
        assert_eq!(images_only.page_of_offset(0), 0);

        // Mid-chapter image: text page right after an image stays on the text page.
        let mid = make(&[(0, false), (300, true), (300, false), (600, false)], 900);
        assert_eq!(mid.page_of_offset(0), 0);
        assert_eq!(mid.page_of_offset(300), 2);
        assert_eq!(mid.page_of_offset(450), 2);
        assert_eq!(mid.page_of_offset(600), 3);

        // Trailing illustrations: landing at text_total hits the first trailing image, not the last.
        let trailing = make(&[(0, false), (300, true), (300, true)], 300);
        assert_eq!(trailing.page_of_offset(0), 0);
        assert_eq!(trailing.page_of_offset(300), 1);
    }

    /// Lays out `html` horizontally in WenKai (a Simplified font: 。，、 sit
    /// in the left half of their cells), `cols` characters wide and
    /// `rows` lines of 35 px tall; the kai family is a family of its own.
    fn lay_out_wk(
        html: &str,
        cols: f32,
        rows: f32,
        tweak: impl FnOnce(&mut Params),
    ) -> (Chapter, ChapterLayout) {
        lay_out_wk_language(html, cols, rows, false, tweak)
    }

    fn lay_out_wk_language(
        html: &str,
        cols: f32,
        rows: f32,
        korean: bool,
        tweak: impl FnOnce(&mut Params),
    ) -> (Chapter, ChapterLayout) {
        use super::super::tree::{Source, build_doc, ua_rules};
        let ctx = eframe::egui::Context::default();
        let mut defs = eframe::egui::FontDefinitions::default();
        defs.font_data.insert(
            "wenkai".into(),
            Arc::new(eframe::egui::FontData::from_static(
                crate::png_report::WENKAI,
            )),
        );
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "wenkai".into());
        let kai = FontFamily::Name("test-kai".into());
        defs.families.insert(kai.clone(), vec!["wenkai".into()]);
        ctx.set_fonts(defs);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let doc = scraper::Html::parse_document(html);
        let ch = build_doc(
            &doc,
            &ua_rules(),
            &Default::default(),
            Source::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: false,
                korean,
            },
        );
        let vert = super::super::fonts::VertForms::from_font(crate::png_report::WENKAI, 0);
        let mut p = Params {
            base: 20.0,
            content_w: 20.0 * cols,
            page_h: 35.0 * rows,
            line_spacing: 1.75,
            paragraph_spacing: None,
            squeeze_punct: true,
            latin_gap: true,
            fonts: super::super::fonts::Installed {
                serif: FontFamily::Proportional,
                sans: FontFamily::Proportional,
                kai: kai.clone(),
                serif_vert: vert,
                sans_vert: vert,
                kai_vert: vert,
                variants: Default::default(),
                body_weight: None,
                key: Default::default(),
            },
            serif_default: true,
            text: Color32::BLACK,
            link: Color32::BLUE,
            rule: Color32::GRAY,
            page: Color32::WHITE,
            dark: false,
            vertical: false,
            popup: None,
            ko_breaks: KoBreaks::Auto,
            ko_indent: Default::default(),
        };
        tweak(&mut p);
        let mut images = Images::with_source("test", Arc::new(|_: &str| None));
        let l = ctx.fonts_mut(|f| layout(&ch, &p, f, &mut images));
        (ch, l)
    }

    #[test]
    fn korean_bracket_and_middle_dot_spacing() {
        let text = "<p>가((나))다)(라)·(마) (바</p>";
        let (ch, l) = lay_out_wk_language(text, 60.0, 10.0, true, |_| {});
        let rect = |c, n| rect_of(&ch, &l, c, n);
        let gap =
            |a: (char, usize), b: (char, usize)| rect(b.0, b.1).left() - rect(a.0, a.1).right();
        for (pair, px) in [
            ((('가', 0), ('(', 0)), 10.0),
            ((('(', 0), ('(', 1)), 0.0),
            (((')', 0), (')', 1)), 0.0),
            (((')', 1), ('다', 0)), 10.0),
            (((')', 2), ('(', 2)), 10.0),
            (((')', 3), ('·', 0)), 5.0),
            ((('·', 0), ('(', 3)), 5.0),
            (((' ', 0), ('(', 4)), 0.0),
        ] {
            let actual = gap(pair.0, pair.1);
            assert!(
                (actual - px).abs() < 0.05,
                "{pair:?}: {actual} instead of {px}"
            );
        }
    }

    #[test]
    fn korean_indent_defaults_and_respects_the_book() {
        let html = r#"<p>一</p><p style="font-size:150%">二</p><h2>标题</h2>
            <p>三</p><p style="text-indent:0">四</p><div style="text-indent:.5em"><p>五</p></div>"#;
        let left = |ko_indent| {
            let (ch, l) = lay_out_wk_language(html, 60.0, 10.0, true, |p| p.ko_indent = ko_indent);
            "一二三四五"
                .chars()
                .map(|c| rect_of(&ch, &l, c, 0).left())
                .collect::<Vec<_>>()
        };
        assert_eq!(left(KoIndent::None), [0.0, 0.0, 0.0, 0.0, 10.0]);
        assert_eq!(
            left(KoIndent::EveryParagraph),
            [20.0, 30.0, 20.0, 0.0, 10.0]
        );
        assert_eq!(left(KoIndent::AfterHeading), [0.0, 30.0, 0.0, 0.0, 10.0]);
    }

    #[test]
    fn korean_css_emphasis_respects_inheritance_position_and_punctuation() {
        let html = r#"<p style="text-emphasis: filled dot red">가, <span>나</span>
            <span style="text-emphasis:none">다</span><span style="-webkit-text-emphasis-style:open dot;
            text-emphasis-position:under left">라</span>!</p>"#;
        for vertical in [false, true] {
            let (_, l) = lay_out_wk_language(html, 30.0, 10.0, true, |p| p.vertical = vertical);
            let text: Vec<_> = l
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Text {
                        pos, galley, angle, ..
                    } => Some((*pos, galley, *angle)),
                    _ => None,
                })
                .collect();
            let marks: Vec<_> = text
                .iter()
                .filter(|(_, g, _)| matches!(g.job.text.as_str(), "•" | "◦"))
                .collect();
            assert_eq!(
                marks
                    .iter()
                    .map(|(_, g, _)| g.job.text.as_str())
                    .collect::<Vec<_>>(),
                ["•", "•", "◦"]
            );
            for (_, mark, angle) in &marks {
                assert_eq!(*angle, 0.0);
                assert_eq!(mark.job.sections[0].format.color, Color32::RED);
                assert_eq!(mark.job.sections[0].format.font_id.size, 10.0);
            }
            let base = text
                .iter()
                .find(|(_, g, _)| g.job.text.contains('라'))
                .unwrap();
            if vertical {
                assert_eq!(base.2, 0.0);
                assert!(marks[0].0.x > base.0.x && marks[2].0.x < base.0.x);
                assert!(
                    text.iter()
                        .any(|(_, g, angle)| g.job.text == "나" && *angle == 0.0)
                );
            } else {
                assert!(marks[0].0.y < base.0.y && marks[2].0.y > base.0.y);
            }
        }
    }

    #[test]
    fn korean_vertical_jamo_share_a_cell_and_emphasis_mark() {
        let old = "ᄒᆞᆫ";
        let html = format!(r#"<p style="text-emphasis:dot">{old}글</p>"#);
        let (ch, l) = lay_out_wk_language(&html, 30.0, 10.0, true, |p| p.vertical = true);
        let mut texts = l.items.iter().filter_map(|item| match item {
            Item::Text { galley, angle, .. } if *angle == 0.0 => Some(galley.job.text.as_str()),
            _ => None,
        });
        assert_eq!(texts.by_ref().filter(|t| *t == "•").count(), 2);
        assert!(
            l.items
                .iter()
                .any(|i| matches!(i, Item::Text { galley, angle, .. }
            if galley.job.text == old && *angle == 0.0))
        );
        let dy = rect_of(&ch, &l, '글', 0).top() - rect_of(&ch, &l, 'ᄒ', 0).top();
        assert!((dy - 20.0).abs() < 0.05, "{dy}");
    }

    /// The hit rectangle of the `nth` occurrence of `c`.
    fn rect_of(ch: &Chapter, l: &ChapterLayout, c: char, nth: usize) -> Rect {
        let i = ch
            .chars
            .iter()
            .enumerate()
            .filter(|(_, x)| **x == c)
            .nth(nth)
            .unwrap()
            .0 as u32;
        let page = l.page_of_src(i).unwrap();
        l.char_rects(page, i..i + 1)[0]
    }

    fn page_of(ch: &Chapter, l: &ChapterLayout, c: char) -> usize {
        let i = ch.chars.iter().position(|x| *x == c).unwrap() as u32;
        l.page_of_src(i).unwrap()
    }

    #[test]
    fn punctuation_side_by_side_is_squeezed() {
        let html = "<p>一二。」三四</p>";
        let (ch, l) = lay_out_wk(html, 20.0, 10.0, |_| {});
        let (a, b) = (rect_of(&ch, &l, '。', 0), rect_of(&ch, &l, '」', 0));
        assert!((b.left() - a.left() - 10.0).abs() < 0.5, "{a:?} {b:?}");
        let (ch, l) = lay_out_wk(html, 20.0, 10.0, |p| p.squeeze_punct = false);
        let (a, b) = (rect_of(&ch, &l, '。', 0), rect_of(&ch, &l, '」', 0));
        assert!((b.left() - a.left() - 20.0).abs() < 0.5, "{a:?} {b:?}");
        // An opening mark after an opening mark gives up its blank half.
        let (ch, l) = lay_out_wk("<p>一「『二</p>", 20.0, 10.0, |_| {});
        let (a, b) = (rect_of(&ch, &l, '「', 0), rect_of(&ch, &l, '『', 0));
        assert!((b.right() - a.right() - 10.0).abs() < 0.5, "{a:?} {b:?}");
        assert!((rect_of(&ch, &l, '二', 0).left() - b.right()).abs() < 0.5);
    }

    #[test]
    fn a_line_end_mark_is_pushed_in() {
        // Five columns: 。 doesn't fit after 一二，三四, but squeezing ， and
        // 。 makes room, so 四 doesn't go down to the next line.
        let html = "<p>一二，三四。五六七</p>";
        let (ch, l) = lay_out_wk(html, 5.0, 10.0, |_| {});
        let top = |c| rect_of(&ch, &l, c, 0).top();
        assert_eq!(top('一'), top('。'));
        assert!(top('五') > top('四'));
        let (ch, l) = lay_out_wk(html, 5.0, 10.0, |p| p.squeeze_punct = false);
        let top = |c| rect_of(&ch, &l, c, 0).top();
        assert!(top('四') > top('一'), "pushed out without squeezing");
    }

    #[test]
    fn justification_stays_out_of_latin_words() {
        let html =
            r#"<p style="text-align: justify">中文abcd中文中文中文中文中文中文中文中文中文</p>"#;
        let (ch, l) = lay_out_wk(html, 10.0, 10.0, |_| {});
        let (a, b, c) = (
            rect_of(&ch, &l, 'a', 0),
            rect_of(&ch, &l, 'b', 0),
            rect_of(&ch, &l, 'c', 0),
        );
        assert!((b.left() - a.right()).abs() < 0.01, "{a:?} {b:?}");
        assert!((c.left() - b.right()).abs() < 0.01, "{b:?} {c:?}");
        let (z, w) = (rect_of(&ch, &l, '中', 0), rect_of(&ch, &l, '文', 0));
        assert!(
            w.left() - z.right() > 0.1,
            "the line is justified between Chinese: {z:?} {w:?}"
        );
    }

    #[test]
    fn a_quarter_em_between_chinese_and_latin() {
        let html = "<p>中abc文</p>";
        let (ch, l) = lay_out_wk(html, 20.0, 10.0, |_| {});
        let gap = |ch: &Chapter, l: &ChapterLayout| {
            (
                rect_of(ch, l, 'a', 0).left() - rect_of(ch, l, '中', 0).right(),
                rect_of(ch, l, '文', 0).left() - rect_of(ch, l, 'c', 0).right(),
            )
        };
        let (g1, g2) = gap(&ch, &l);
        assert!(
            (g1 - 5.0).abs() < 0.01 && (g2 - 5.0).abs() < 0.01,
            "{g1} {g2}"
        );
        let (ch, l) = lay_out_wk(html, 20.0, 10.0, |p| p.latin_gap = false);
        let (g1, g2) = gap(&ch, &l);
        assert!(g1.abs() < 0.01 && g2.abs() < 0.01, "{g1} {g2}");
        // None at a line's start.
        let (ch, l) = lay_out_wk("<p>一二三四五abc</p>", 5.0, 10.0, |_| {});
        assert!(rect_of(&ch, &l, 'a', 0).left().abs() < 0.01);
    }

    #[test]
    fn no_lone_character_on_a_last_line() {
        let (ch, l) = lay_out_wk("<p>一二三四五六七八九十甲</p>", 5.0, 10.0, |_| {});
        let top = |c| rect_of(&ch, &l, c, 0).top();
        assert_eq!(top('十'), top('甲'), "十 went down with 甲");
        assert!(top('九') < top('十'));
    }

    #[test]
    fn pages_keep_paragraph_ends_and_headings_together() {
        let p = |t: &str| format!(r#"<p style="margin: 0">{t}</p>"#);
        // Orphan: 丙's first line alone at the bottom goes to the next page.
        let html = format!(
            "<body>{}{}</body>",
            p("甲甲甲甲甲乙乙"),
            p("丙丙丙丙丙丁丁丁丁丁戊")
        );
        let (ch, l) = lay_out_wk(&html, 5.0, 3.0, |_| {});
        assert_eq!(page_of(&ch, &l, '丙'), 1, "first line kept with the next");
        // Widow: 丙's last line doesn't go alone to the next page.
        let html = format!(
            "<body>{}{}</body>",
            p("甲甲"),
            p("丙丙丙丙丙乙乙乙乙乙丁丁丁丁丁戊戊")
        );
        let (ch, l) = lay_out_wk(&html, 5.0, 4.0, |_| {});
        assert_eq!(page_of(&ch, &l, '丁'), 1, "a line goes with the last");
        assert_eq!(page_of(&ch, &l, '乙'), 0);
        // A paragraph of three lines then goes whole, rather than leave its
        // first line alone.
        let html = format!(
            "<body>{}{}</body>",
            p("甲甲"),
            p("丙丙丙丙丙丁丁丁丁丁戊戊")
        );
        let (ch, l) = lay_out_wk(&html, 5.0, 3.0, |_| {});
        assert_eq!(page_of(&ch, &l, '丙'), 1);
        // A heading at the bottom of a page goes with the text after it.
        let html = format!(
            r#"<body>{}<h2 style="font-size: 1em; margin: 0">题</h2>{}</body>"#,
            p("甲甲甲甲甲乙乙"),
            p("丙丙丙丙丙丁丁")
        );
        let (ch, l) = lay_out_wk(&html, 5.0, 3.0, |_| {});
        assert_eq!(page_of(&ch, &l, '题'), 1);
        assert_eq!(page_of(&ch, &l, '乙'), 0);
    }

    #[test]
    fn headings_are_not_spaced_like_body_text() {
        let html = r#"<h1 style="margin: 0">一二三四五六七八九十</h1>"#;
        let (ch, l) = lay_out_wk(html, 5.0, 20.0, |_| {});
        let pitch = rect_of(&ch, &l, '四', 0).top() - rect_of(&ch, &l, '一', 0).top();
        // 2em type: its normal 1.3 of 40 px, not 1.75 of it.
        assert!((pitch - 52.0).abs() < 0.5, "{pitch}");
    }

    #[test]
    fn body_text_after_a_heading_is_back_on_the_grid() {
        let html = r#"<body><h1>题</h1><p style="margin: 0">一二三</p><p style="margin: 0">四五</p></body>"#;
        let (ch, l) = lay_out_wk(html, 10.0, 20.0, |_| {});
        let a = rect_of(&ch, &l, '一', 0);
        let b = rect_of(&ch, &l, '四', 0);
        let lines = l.hits.lines.iter().map(|x| x.top).collect::<Vec<_>>();
        assert!((b.top() - a.top() - 35.0).abs() < 0.5);
        let body_top = lines[1];
        assert!((body_top / 35.0).fract() < 0.01, "{lines:?}");
    }

    #[test]
    fn paired_marks_and_clusters_stay_together() {
        for ch in ['…', '—'] {
            assert!(!gap_opens(&atom(ch), &atom(ch)));
            let (ch, l) = lay_out_wk(
                &format!("<p>中文{ch}{ch}天地黄玄宇宙洪荒</p>"),
                6.5,
                10.0,
                |_| {},
            );
            assert!(
                (l.hits.x[3] - l.hits.x[2] - l.hits.w[2]).abs() < 0.01,
                "{:?}",
                ch.chars
            );
        }
        let (_, l) = lay_out_wk("<p>a\u{301}b</p>", 0.3, 10.0, |_| {});
        assert_eq!(l.hits.lines[0].len, 2);
        assert!(l.hits.w[0] > 0.0 && l.hits.w[1] > 0.0);
    }

    #[test]
    fn paragraph_cost_avoids_a_loose_second_line() {
        // A greedy 10+8+5 leaves too much room to justify line two.
        // Break at 9 instead and both lines need exactly 1/8 em per gap.
        let mut atoms = vec![atom('中'); 23];
        for (i, a) in atoms.iter_mut().enumerate() {
            a.src = i as u32;
        }
        let plan = plan_lines(&atoms, &[None; 23], 10.0, 0.0, 1.0, true, None, |_, b| {
            matches!(b.src, 9 | 10 | 18)
        });
        assert_eq!(plan.iter().map(|l| l.end).collect::<Vec<_>>(), [9, 18, 23]);
    }

    #[test]
    fn mixed_gaps_compress_before_wrapping() {
        let mut atoms: Vec<_> = "中A文".chars().map(atom).collect();
        atoms[1].space = 0.25;
        atoms[2].space = 0.25;
        let classes = vec![None; 3];
        let lines = plan_lines(&atoms, &classes, 3.25, 0.0, 1.0, true, None, |a, b| {
            break_ok(a, b, true)
        });
        assert_eq!(lines.len(), 1);
        compress(&mut atoms, &classes, lines[0].shrink);
        assert_eq!((atoms[1].space, atoms[2].space), (0.125, 0.125));
    }

    #[test]
    fn shaped_advances_match_painted_text_and_hits() {
        let (_, l) = lay_out_wk("<p>AVATAR Office</p>", 30.0, 10.0, |_| {});
        let Item::Text { galley, .. } = &l.items[0] else {
            panic!()
        };
        let painted: f32 = galley.rows[0].glyphs.iter().map(|g| g.advance_width).sum();
        assert!((painted - l.hits.w.iter().sum::<f32>()).abs() < 0.01);
        for (i, &x) in l.hits.x.iter().enumerate() {
            let p = pos2(x + l.hits.w[i] * 0.5, l.hits.lines[0].top + 1.0);
            assert_eq!(l.char_at(0, p), Some(l.hits.src[i]));
        }
    }

    #[test]
    fn chinese_in_italics_falls_back_to_kai() {
        let (_, l) = lay_out_wk("<p><em>中a</em></p>", 20.0, 10.0, |_| {});
        let mut seen = (false, false);
        for item in &l.items {
            let Item::Text { galley, .. } = item else {
                continue;
            };
            for sec in &galley.job.sections {
                let text = &galley.job.text[sec.byte_range.start.0..sec.byte_range.end.0];
                if text.contains('中') {
                    assert_eq!(
                        sec.format.font_id.family,
                        FontFamily::Name("test-kai".into())
                    );
                    assert!(!sec.format.italics);
                    seen.0 = true;
                }
                if text.contains('a') {
                    assert_eq!(sec.format.font_id.family, FontFamily::Proportional);
                    assert!(sec.format.italics);
                    seen.1 = true;
                }
            }
        }
        assert_eq!(seen, (true, true));
    }

    #[test]
    fn vertical_digits_side_by_side_and_latin_sideways() {
        let html = r#"<p>第12章abc<span style="-webkit-text-combine: horizontal">123</span>完</p>"#;
        let (ch, l) = lay_out_vertical(html, 30.0, 400.0, false);
        let r = |c: char, n: usize| {
            let i = ch
                .chars
                .iter()
                .enumerate()
                .filter(|(_, x)| **x == c)
                .nth(n)
                .unwrap()
                .0 as u32;
            l.char_rects(0, i..i + 1)[0]
        };
        // 12 in one cell: 章 right below it.
        assert!((r('章', 0).top() - r('1', 0).top() - 20.0).abs() < 0.5);
        assert!(r('2', 0).height() < 0.01);
        // abc sideways: each narrower than a cell.
        assert!(r('b', 0).height() < 15.0);
        // The marked 123 in one cell too.
        assert!((r('完', 0).top() - r('1', 1).top() - 20.0).abs() < 0.5);
    }
}

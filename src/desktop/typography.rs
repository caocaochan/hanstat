//! Print-grade East Asian typography engine for the GPUI Reader (CLREQ / JLREQ / KLREQ).
//!
//! Features:
//! - Optimal dynamic-programming paragraph composer (Knuth-Plass-style backward DP across the
//!   entire paragraph), balancing compression vs. stretch and eliminating single-character orphan
//!   last lines.
//! - Full East Asian kinsoku line-breaking (`NO_START`, `NO_END`, unbreakable `——` / `……` pairs,
//!   and KLREQ §7.1 Korean syllable/word break rules).
//! - Font-measured optical punctuation compression (CLREQ §6.3.2.2 & KLREQ §7.3.3): measures each
//!   punctuation glyph's real typographic ink bounds via GPUI's `TextSystem::typographic_bounds`
//!   so adjacent marks (`。”`, `」，`, `：「`, `《》`) share their blank halves, line-end
//!   closing marks compress cleanly to align ink with the right margin, and wrapped continuation
//!   lines starting with opening brackets align flush with the left margin (CLREQ §6.3.2.4).
//! - Quarter-em CJK–Latin/digit spacing (CLREQ §6.3.3) without mutating underlying UTF-8 bytes
//!   (keeping TTS ranges, dictionary lookups, word underlines, and selection 100% byte-exact).
//! - Full East Asian justification (`MAX_GAP = 0.125em`, never stretching inside Latin words or
//!   squeezed punctuation pairs) and KLREQ §7.2 Korean justification.
//! - Direct GPU glyph painting via `window.paint_glyph` / `window.paint_emoji` with a fast
//!   frame-coherent paragraph layout cache.

use gpui::{
    App, Bounds, Font, FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla, Pixels, Point,
    SharedString, TextRun, Window, point, px, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use hanstat_reading_core::typeset::{
    self as ts, CENTERED_PUNCT, CLOSE_PUNCT, Cell, OPEN_PUNCT, PunctClass,
};
pub use hanstat_reading_core::typeset::{KoBreaks, NO_END, NO_START, paired_chars};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypographyOpts {
    pub korean: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    pub justify: bool,
    pub centered: bool,
    pub ko_breaks: KoBreaks,
    /// Lines set flush to the end (地付き, `text-align: end`).
    pub end_aligned: bool,
    /// A Japanese book: Japanese fonts first in the fallback chain.
    pub japanese: bool,
    /// A Traditional Chinese book (or 繁 view): Traditional fonts first in the fallback chain.
    pub traditional: bool,
    /// English/German/French Latin composition options (inter-word justification,
    /// `hypher` hyphenation, optical margins, French punctuation spacing).
    pub latin: Option<ts::LatinOpts>,
}

impl TypographyOpts {
    fn bits(self) -> u32 {
        let base = (u32::from(self.korean))
            | (u32::from(self.squeeze_punct) << 1)
            | (u32::from(self.latin_gap) << 2)
            | (u32::from(self.justify) << 3)
            | ((self.ko_breaks as u32) << 4)
            | (u32::from(self.centered) << 6)
            | (u32::from(self.end_aligned) << 7)
            | (u32::from(self.japanese) << 8)
            | (u32::from(self.traditional) << 9);
        if let Some(l) = self.latin {
            base | (1 << 10)
                | ((l.lang.index() as u32) << 11)
                | ((l.hyphenate as u32) << 15)
                | (u32::from(l.optical_margins) << 17)
                | (u32::from(l.fr_canadian) << 18)
        } else {
            base
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PositionedGlyph {
    pub font_id: FontId,
    pub glyph_id: GlyphId,
    pub is_emoji: bool,
    /// Offset from the atom's natural origin (`glyph.position.x - atom_base_x`).
    pub rel_x: f32,
    pub rel_y: f32,
}

#[derive(Clone, Debug)]
pub struct PlacedAtom {
    pub byte_range: Range<usize>,
    /// Glyph draw x (already shifted left by `sq_l`).
    pub draw_x: f32,
    /// Visible cell start x (`draw_x + sq_l`), used for hit-testing and highlights.
    pub hit_x: f32,
    /// Visible cell width (`w - sq_l - sq_r`), used for hit-testing and highlights.
    pub hit_w: f32,
    pub glyphs: Vec<PositionedGlyph>,
    /// Its font size, a multiple of the paragraph's.
    pub scale: f32,
}

#[derive(Clone, Debug)]
pub struct TypesetLine {
    pub atoms: Vec<PlacedAtom>,
    /// Visual line-end hyphen painted when automatic or soft-hyphen splitting occurred
    /// (zero UTF-8 mutation, preserving exact offsets for search/selection/TTS/lookup).
    pub trailing_hyphen: Option<(f32, PositionedGlyph)>,
    /// Pictures among the characters: their number and where they begin.
    pub pictures: Vec<(usize, f32)>,
}

#[derive(Clone, Debug)]
pub struct TypesetParagraph {
    pub lines: Vec<TypesetLine>,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub ascent: Pixels,
    pub descent: Pixels,
}

/// Inline CSS visual overrides for a byte slice of a typeset paragraph.
#[derive(Clone, Debug, Default)]
pub struct StyledTextSpan {
    pub bytes: Range<usize>,
    pub color: Option<Hsla>,
    pub background: Option<Hsla>,
    pub underline: bool,
    pub underline_wavy: bool,
    pub overline: bool,
    pub strike: bool,
    pub italic: bool,
    pub bold: bool,
    pub small_caps: bool,
    pub text_transform: u8,
    pub opacity: f32,
    /// 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
    /// Optional inline font family override (e.g. CSS `font-family: kai` / `serif` / `sans`).
    pub font_family: Option<SharedString>,
    /// The text only keeps a place, this wide, for something that isn't text (a formula).
    /// With no text at all: a picture this wide stands here, before `bytes.start`.
    pub object: Option<f32>,
    /// The number of that picture.
    pub picture: usize,
    /// The font size, a multiple of the paragraph's (0: the same).
    pub scale: f32,
}

/// The font size of superscripts and subscripts beside text of size `fs`, where
/// the book gives none.
fn raised_size(fs: f32) -> f32 {
    (fs * 0.68).max(8.0)
}

/// The font size of each cell, a multiple of the paragraph's. Of spans in each
/// other the first is the innermost.
fn cell_scales(spans: &[StyledTextSpan], bytes: &[Range<usize>], fs: f32) -> Vec<f32> {
    let mut scales = vec![0.0; bytes.len()];
    for sp in spans {
        let raised = sp.valign != 0;
        let scale = match sp.scale {
            given if given > 0.0 && (!raised || given < 0.95) => given,
            _ if raised => raised_size(fs) / fs,
            _ => continue,
        };
        let first = bytes.partition_point(|b| b.start < sp.bytes.start);
        let end = bytes.partition_point(|b| b.start < sp.bytes.end);
        for s in &mut scales[first..end.max(first)] {
            if *s == 0.0 {
                *s = scale;
            }
        }
    }
    for s in &mut scales {
        if *s == 0.0 {
            *s = 1.0;
        }
    }
    scales
}

/// An initial over the first lines of a paragraph (`::first-letter { float: left }`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropCap {
    pub bytes: usize,
    pub lines: usize,
}

impl TypesetParagraph {
    pub fn height(&self) -> Pixels {
        self.line_height * self.lines.len().max(1) as f32
    }

    /// Some lines of this paragraph, as a paragraph that starts with them.
    pub fn only_lines(&self, lines: Range<usize>) -> Self {
        let end = lines.end.min(self.lines.len());
        let mut lines = self.lines[lines.start.min(end)..end].to_vec();
        let first = lines
            .iter()
            .find_map(|l| l.atoms.first())
            .map_or(0, |a| a.byte_range.start);
        for atom in lines.iter_mut().flat_map(|l| &mut l.atoms) {
            atom.byte_range = atom.byte_range.start - first..atom.byte_range.end - first;
        }
        Self {
            lines,
            ..Self {
                lines: Vec::new(),
                ..*self
            }
        }
    }

    /// Paint glyphs whose byte start precedes `reveal_bytes` (`None` paints all glyphs).
    pub fn paint_prefix(
        &self,
        origin: Point<Pixels>,
        color: Hsla,
        reveal_bytes: Option<usize>,
        window: &mut Window,
    ) {
        if reveal_bytes == Some(0) {
            return;
        }
        let padding_top = (self.line_height - self.ascent - self.descent) / 2.0;
        let baseline_y = padding_top + self.ascent;
        let content_mask = window.content_mask().bounds;

        for (line_idx, line) in self.lines.iter().enumerate() {
            let line_top = origin.y + self.line_height * line_idx as f32;
            let line_bottom = line_top + self.line_height;
            if line_bottom < content_mask.origin.y || line_top > content_mask.bottom() {
                continue;
            }
            for atom in &line.atoms {
                if reveal_bytes.is_some_and(|lim| atom.byte_range.start >= lim) {
                    continue;
                }
                for g in &atom.glyphs {
                    let gx = origin.x + px(atom.draw_x + g.rel_x);
                    let gy = line_top + baseline_y + px(g.rel_y);
                    let size = self.font_size * atom.scale;
                    if g.is_emoji {
                        let _ = window.paint_emoji(point(gx, gy), g.font_id, g.glyph_id, size);
                    } else {
                        let _ =
                            window.paint_glyph(point(gx, gy), g.font_id, g.glyph_id, size, color);
                    }
                }
            }
            if let Some((hx, hg)) = line.trailing_hyphen {
                let reveal_ok = reveal_bytes
                    .is_none_or(|lim| line.atoms.last().is_some_and(|a| a.byte_range.end <= lim));
                if reveal_ok {
                    let gx = origin.x + px(hx + hg.rel_x);
                    let gy = line_top + baseline_y + px(hg.rel_y);
                    let _ = window.paint_glyph(
                        point(gx, gy),
                        hg.font_id,
                        hg.glyph_id,
                        self.font_size,
                        color,
                    );
                }
            }
        }
    }

    /// Paint styled glyphs whose byte start precedes `reveal_bytes` (`None` paints all glyphs),
    /// clamping inline backgrounds, underlines, and strikethroughs to the revealed prefix.
    pub fn paint_styled_prefix(
        &self,
        origin: Point<Pixels>,
        default_color: Hsla,
        spans: &[StyledTextSpan],
        reveal_bytes: Option<usize>,
        window: &mut Window,
    ) {
        if reveal_bytes == Some(0) {
            return;
        }
        if spans.is_empty() {
            self.paint_prefix(origin, default_color, reveal_bytes, window);
            return;
        }
        let clip = |r: &Range<usize>| -> Option<Range<usize>> {
            let end = reveal_bytes.map_or(r.end, |lim| r.end.min(lim));
            (r.start < end).then_some(r.start..end)
        };
        let padding_top = (self.line_height - self.ascent - self.descent) / 2.0;
        let baseline_y = padding_top + self.ascent;
        let content_mask = window.content_mask().bounds;
        let bounds = Bounds::new(origin, size(px(0.0), self.height()));

        // 1. Inline backgrounds behind glyphs.
        for span in spans {
            if let Some(mut bg) = span.background
                && let Some(vis) = clip(&span.bytes)
            {
                bg.a *= span.opacity.clamp(0.0, 1.0);
                for rect in self.highlight_rects(bounds, &vis) {
                    window.paint_quad(gpui::fill(rect, bg).corner_radii(px(2.0)));
                }
            }
        }

        // 2. Glyphs with per-atom colour & opacity.
        for (line_idx, line) in self.lines.iter().enumerate() {
            let line_top = origin.y + self.line_height * line_idx as f32;
            let line_bottom = line_top + self.line_height;
            if line_bottom < content_mask.origin.y || line_top > content_mask.bottom() {
                continue;
            }
            for atom in &line.atoms {
                if reveal_bytes.is_some_and(|lim| atom.byte_range.start >= lim) {
                    continue;
                }
                let mut glyph_color = default_color;
                let mut opacity = 1.0_f32;
                let mut valign = 0u8;
                for span in spans {
                    if atom.byte_range.start < span.bytes.end
                        && atom.byte_range.end > span.bytes.start
                    {
                        if let Some(c) = span.color {
                            glyph_color = c;
                        }
                        opacity *= span.opacity.clamp(0.0, 1.0);
                        if span.valign != 0 {
                            valign = span.valign;
                        }
                    }
                }
                glyph_color.a *= opacity;
                let fs = f32::from(self.font_size);
                let draw_fs = self.font_size * atom.scale;
                let y_shift = match valign {
                    1 => px(-fs * 0.32),
                    2 => px(fs * 0.22),
                    _ => px(0.0),
                };
                for g in &atom.glyphs {
                    let gx = origin.x + px(atom.draw_x + g.rel_x);
                    let gy = line_top + baseline_y + y_shift + px(g.rel_y);
                    if g.is_emoji {
                        let _ = window.paint_emoji(point(gx, gy), g.font_id, g.glyph_id, draw_fs);
                    } else {
                        let _ = window.paint_glyph(
                            point(gx, gy),
                            g.font_id,
                            g.glyph_id,
                            draw_fs,
                            glyph_color,
                        );
                    }
                }
            }
            if let Some((hx, hg)) = line.trailing_hyphen {
                let reveal_ok = reveal_bytes
                    .is_none_or(|lim| line.atoms.last().is_some_and(|a| a.byte_range.end <= lim));
                if reveal_ok {
                    let gx = origin.x + px(hx + hg.rel_x);
                    let gy = line_top + baseline_y + px(hg.rel_y);
                    let _ = window.paint_glyph(
                        point(gx, gy),
                        hg.font_id,
                        hg.glyph_id,
                        self.font_size,
                        default_color,
                    );
                }
            }
        }

        // 3. Inline underlines (solid & wavy 书名号甲式, shortening touching spans per CLREQ §5.6.1)
        // and strikethroughs.
        let fs = f32::from(self.font_size);
        let rule_h = (fs * 0.065).clamp(1.0, 2.0);
        for (si, span) in spans.iter().enumerate() {
            if !span.underline && !span.overline && !span.strike {
                continue;
            }
            let Some(vis) = clip(&span.bytes) else {
                continue;
            };
            let mut stroke = span.color.unwrap_or(default_color);
            stroke.a *= span.opacity.clamp(0.0, 1.0);
            let adj_left = span.underline
                && spans
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != si && o.underline && o.bytes.end == span.bytes.start);
            let adj_right = span.underline
                && vis.end == span.bytes.end
                && spans
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != si && o.underline && o.bytes.start == span.bytes.end);
            let inset_unit = (fs * 0.0625).max(1.0); // 1/16 em per side = 1/8 em gap between adjacent spans
            let rects = self.highlight_rects(bounds, &vis);
            let rcount = rects.len();
            for (ri, rect) in rects.into_iter().enumerate() {
                if span.underline {
                    let trim_l = if ri == 0 && adj_left { inset_unit } else { 0.0 };
                    let trim_r = if ri + 1 == rcount && adj_right {
                        inset_unit
                    } else {
                        0.0
                    };
                    let x0 = f32::from(rect.origin.x) + trim_l;
                    let w = (f32::from(rect.size.width) - trim_l - trim_r).max(2.0);
                    let base_y = f32::from(rect.bottom()) - rule_h - 0.5;
                    if span.underline_wavy {
                        // Subtle wavy underline for Chinese book title marks (书名号甲式, CLREQ §5.2).
                        let step = (fs * 0.14).clamp(2.5, 4.5);
                        let amp = (rule_h * 0.85).clamp(0.8, 1.8);
                        let mut x = x0;
                        let mut up = false;
                        while x < x0 + w {
                            let seg_w = step.min(x0 + w - x);
                            let y = if up { base_y - amp } else { base_y + amp * 0.4 };
                            let seg = Bounds::new(point(px(x), px(y)), size(px(seg_w), px(rule_h)));
                            window.paint_quad(gpui::fill(seg, stroke));
                            x += seg_w;
                            up = !up;
                        }
                    } else {
                        let ul = Bounds::new(point(px(x0), px(base_y)), size(px(w), px(rule_h)));
                        window.paint_quad(gpui::fill(ul, stroke));
                    }
                }
                if span.overline {
                    let over_y = f32::from(rect.origin.y) + (fs * 0.08).max(1.0);
                    let ol = Bounds::new(
                        point(rect.origin.x, px(over_y)),
                        size(rect.size.width, px(rule_h)),
                    );
                    window.paint_quad(gpui::fill(ol, stroke));
                }
                if span.strike {
                    let mid_y = rect.origin.y + rect.size.height * 0.52;
                    let st = Bounds::new(
                        point(rect.origin.x, mid_y),
                        size(rect.size.width, px(rule_h)),
                    );
                    window.paint_quad(gpui::fill(st, stroke));
                }
            }
        }
    }

    /// Map a paragraph-local mouse coordinate to the UTF-8 byte start of the hovered character.
    pub fn char_start_at(&self, local: Point<Pixels>) -> Option<usize> {
        if self.lines.is_empty() || local.y < px(0.0) {
            return None;
        }
        let lh = f32::from(self.line_height).max(1.0);
        let row = (f32::from(local.y) / lh).floor() as usize;
        let line = self.lines.get(row)?;
        let lx = f32::from(local.x);
        for atom in &line.atoms {
            if lx >= atom.hit_x && lx < atom.hit_x + atom.hit_w.max(2.0) {
                return Some(atom.byte_range.start);
            }
        }
        // Check inter-character justification gap (snap to left neighbor if within 0.35em)
        let em = f32::from(self.font_size);
        for win in line.atoms.windows(2) {
            let a = &win[0];
            let b = &win[1];
            let a_end = a.hit_x + a.hit_w;
            if lx >= a_end && lx < b.hit_x && (b.hit_x - a_end) <= em * 0.6 {
                let mid = (a_end + b.hit_x) * 0.5;
                return Some(if lx < mid {
                    a.byte_range.start
                } else {
                    b.byte_range.start
                });
            }
        }
        None
    }

    /// Return merged per-line highlight/underline rectangles for `byte_range`.
    pub fn highlight_rects(
        &self,
        bounds: Bounds<Pixels>,
        byte_range: &Range<usize>,
    ) -> Vec<Bounds<Pixels>> {
        if byte_range.start >= byte_range.end || self.lines.is_empty() {
            return Vec::new();
        }
        let lh = f32::from(self.line_height);
        let fs = f32::from(self.font_size);
        let v_pad = ((lh - fs) * 0.32).max(1.0);
        let rect_h = (lh - v_pad * 2.0).max(fs);
        let mut out = Vec::new();

        for (row, line) in self.lines.iter().enumerate() {
            let mut min_x: Option<f32> = None;
            let mut max_x: f32 = 0.0;
            for atom in &line.atoms {
                if atom.byte_range.end <= byte_range.start
                    || atom.byte_range.start >= byte_range.end
                {
                    continue;
                }
                let x0 = atom.hit_x;
                let x1 = atom.hit_x + atom.hit_w.max(2.0);
                min_x = Some(min_x.map_or(x0, |m| m.min(x0)));
                max_x = max_x.max(x1);
            }
            if let Some(x0) = min_x {
                let y = f32::from(bounds.origin.y) + row as f32 * lh + v_pad;
                out.push(Bounds::new(
                    point(bounds.origin.x + px(x0), px(y)),
                    size(px((max_x - x0).max(4.0)), px(rect_h)),
                ));
            }
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ParaCacheKey {
    text_hash: u64,
    text_len: usize,
    font_hash: u64,
    font_weight: u16,
    font_size_10: u32,
    line_height_10: u32,
    wrap_w_10: u32,
    indent_10: i32,
    opts_bits: u32,
    keep_hash: u64,
    style_runs_hash: u64,
    /// Only these lines of the paragraph.
    lines: Option<(u32, u32)>,
}

const PARA_CACHE_CAP: usize = 1024;

struct ParaLruCache {
    clock: u64,
    entries: HashMap<ParaCacheKey, (u64, Arc<TypesetParagraph>)>,
}

impl ParaLruCache {
    fn new() -> Self {
        Self {
            clock: 0,
            entries: HashMap::with_capacity(256),
        }
    }

    fn get(&mut self, key: &ParaCacheKey) -> Option<Arc<TypesetParagraph>> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.0 = tick;
        Some(Arc::clone(&entry.1))
    }

    fn insert(&mut self, key: ParaCacheKey, val: Arc<TypesetParagraph>) {
        if self.entries.len() >= PARA_CACHE_CAP && !self.entries.contains_key(&key) {
            // Evict the oldest ~25% of entries so hot paragraphs stay warm instead of wiping the whole cache.
            let mut ticks: Vec<u64> = self.entries.values().map(|(t, _)| *t).collect();
            let evict_idx = ticks.len() / 4;
            let (_, cutoff, _) = ticks.select_nth_unstable(evict_idx);
            let cutoff = *cutoff;
            self.entries.retain(|_, (t, _)| *t > cutoff);
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, (self.clock, val));
    }
}

thread_local! {
    static PUNCT_CACHE: RefCell<HashMap<(FontId, u32, char), PunctClass>> =
        RefCell::new(HashMap::new());
    static PARA_CACHE: RefCell<ParaLruCache> = RefCell::new(ParaLruCache::new());
}

fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The paragraph `body` (all but its initial) beside the initial `cap`, whose
/// one line was set `cap_scale` times as large; `rest` sets the text from a byte
/// of the body on, for the lines below the initial, without the pictures it is given.
pub fn beside_drop_cap(
    cap: &TypesetParagraph,
    cap_scale: f32,
    drop: DropCap,
    advance: f32,
    ideographic: bool,
    body: &TypesetParagraph,
    rest: impl FnOnce(usize, Vec<usize>) -> Arc<TypesetParagraph>,
) -> TypesetParagraph {
    let shifted = |line: &TypesetLine, x: f32, from: usize| {
        let mut line = line.clone();
        for a in &mut line.atoms {
            a.byte_range = a.byte_range.start + from..a.byte_range.end + from;
            a.draw_x += x;
            a.hit_x += x;
        }
        if let Some((hyphen, _)) = &mut line.trailing_hyphen {
            *hyphen += x;
        }
        for (_, at) in &mut line.pictures {
            *at += x;
        }
        line
    };
    let mut lines: Vec<TypesetLine> = body
        .lines
        .iter()
        .take(drop.lines)
        .map(|l| shifted(l, advance, drop.bytes))
        .collect();
    if let Some(next) = body.lines.get(drop.lines) {
        // An empty line has only its line break.
        let last_end = || {
            body.lines[drop.lines - 1]
                .atoms
                .last()
                .map(|a| a.byte_range.end + 1)
        };
        let from = match next.atoms.first() {
            Some(a) => a.byte_range.start,
            None => last_end().unwrap_or(0),
        };
        let placed = lines.iter().flat_map(|l| &l.pictures).map(|p| p.0);
        let below = rest(from, placed.collect());
        lines.extend(
            below
                .lines
                .iter()
                .map(|l| shifted(l, 0.0, drop.bytes + from)),
        );
    }
    let empty = || TypesetLine {
        atoms: Vec::new(),
        trailing_hyphen: None,
        pictures: Vec::new(),
    };
    lines.resize_with(lines.len().max(drop.lines), empty);
    let (fs, lh) = (f32::from(body.font_size), f32::from(body.line_height));
    let (ascent, descent) = (f32::from(body.ascent), f32::from(body.descent));
    let first_baseline = (lh - ascent - descent) / 2.0 + ascent;
    let down = ts::drop_cap(ideographic, drop.lines, lh, fs, first_baseline).1 - first_baseline;
    if let (Some(line), Some(initial)) = (lines.first_mut(), cap.lines.first()) {
        let mut atoms = initial.atoms.clone();
        for a in &mut atoms {
            a.scale *= cap_scale;
            a.glyphs.iter_mut().for_each(|g| g.rel_y += down);
        }
        atoms.append(&mut line.atoms);
        line.atoms = atoms;
    }
    TypesetParagraph {
        lines,
        ..body.clone()
    }
}

/// Measure or retrieve cached typeset layout for a paragraph (no inline face runs).
#[allow(clippy::too_many_arguments)]
pub fn typeset_paragraph_cached(
    text: &SharedString,
    font_family: &SharedString,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: f32,
    first_line_indent: f32,
    opts: TypographyOpts,
    keep: &[Range<usize>],
    window: &mut Window,
    cx: &App,
) -> Arc<TypesetParagraph> {
    typeset_paragraph_cached_styled(
        text,
        font_family,
        font,
        font_size,
        line_height,
        wrap_width,
        first_line_indent,
        opts,
        keep,
        &[],
        window,
        cx,
    )
}

/// Measure or retrieve cached typeset layout for a paragraph with inline
/// italic / bold / small-caps face shaping (`latinreq` §7.1).
#[allow(clippy::too_many_arguments)]
pub fn typeset_paragraph_cached_styled(
    text: &SharedString,
    font_family: &SharedString,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: f32,
    first_line_indent: f32,
    opts: TypographyOpts,
    keep: &[Range<usize>],
    spans: &[StyledTextSpan],
    window: &mut Window,
    cx: &App,
) -> Arc<TypesetParagraph> {
    typeset_lines_cached(
        text,
        font_family,
        font,
        font_size,
        line_height,
        wrap_width,
        first_line_indent,
        opts,
        keep,
        spans,
        None,
        window,
        cx,
    )
}

/// [`typeset_paragraph_cached_styled`], and of the paragraph only `lines`:
/// the part of it on one page, broken as the whole is.
#[allow(clippy::too_many_arguments)]
pub fn typeset_lines_cached(
    text: &SharedString,
    font_family: &SharedString,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: f32,
    first_line_indent: f32,
    opts: TypographyOpts,
    keep: &[Range<usize>],
    spans: &[StyledTextSpan],
    lines: Option<Range<usize>>,
    window: &mut Window,
    cx: &App,
) -> Arc<TypesetParagraph> {
    let style_runs_hash = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for sp in spans {
            if let Some(w) = sp.object {
                sp.bytes.hash(&mut h);
                sp.picture.hash(&mut h);
                w.to_bits().hash(&mut h);
            }
            if sp.valign != 0 || sp.scale > 0.0 {
                sp.bytes.hash(&mut h);
                sp.scale.to_bits().hash(&mut h);
            }
            if sp.italic
                || sp.bold
                || sp.small_caps
                || sp.text_transform != 0
                || sp.font_family.is_some()
            {
                sp.bytes.start.hash(&mut h);
                sp.bytes.end.hash(&mut h);
                sp.italic.hash(&mut h);
                sp.bold.hash(&mut h);
                sp.small_caps.hash(&mut h);
                sp.text_transform.hash(&mut h);
                if let Some(fam) = &sp.font_family {
                    fam.as_ref().hash(&mut h);
                }
            }
        }
        h.finish()
    };
    let key = ParaCacheKey {
        text_hash: hash_str(text.as_ref()),
        text_len: text.len(),
        font_hash: hash_str(font_family.as_ref()),
        font_weight: font.weight.0.round() as u16,
        font_size_10: (f32::from(font_size) * 10.0).round() as u32,
        line_height_10: (f32::from(line_height) * 10.0).round() as u32,
        wrap_w_10: (wrap_width * 10.0).round() as u32,
        indent_10: (first_line_indent * 10.0).round() as i32,
        opts_bits: opts.bits(),
        keep_hash: {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            keep.hash(&mut h);
            h.finish()
        },
        style_runs_hash,
        lines: None,
    };
    if let Some(lines) = lines {
        let part = ParaCacheKey {
            lines: Some((lines.start as u32, lines.end as u32)),
            ..key
        };
        if let Some(hit) = PARA_CACHE.with(|c| c.borrow_mut().get(&part)) {
            return hit;
        }
        let whole = typeset_lines_cached(
            text,
            font_family,
            font,
            font_size,
            line_height,
            wrap_width,
            first_line_indent,
            opts,
            keep,
            spans,
            None,
            window,
            cx,
        );
        let built = Arc::new(whole.only_lines(lines));
        PARA_CACHE.with(|c| c.borrow_mut().insert(part, Arc::clone(&built)));
        return built;
    }

    if let Some(hit) = PARA_CACHE.with(|c| c.borrow_mut().get(&key)) {
        return hit;
    }

    let built = Arc::new(typeset_paragraph(
        text,
        font,
        font_size,
        line_height,
        wrap_width,
        first_line_indent,
        opts,
        keep,
        spans,
        window,
        cx,
    ));

    PARA_CACHE.with(|c| {
        c.borrow_mut().insert(key, Arc::clone(&built));
    });
    built
}

/// GPUI's single-line shaper rejects newlines. Use byte-for-byte placeholders
/// only for measuring glyphs. The original atoms still drive hard breaks,
/// selection and lookup, so all source offsets remain valid.
pub fn measurement_text(text: &SharedString) -> SharedString {
    if text.contains(['\n', '\r']) {
        text.replace(['\n', '\r'], " ").into()
    } else {
        text.clone()
    }
}

/// Apply CSS `text-transform` spans to the measurement string while preserving
/// exact UTF-8 byte lengths so source offsets, lookup, and selection stay aligned.
fn measurement_text_with_transforms(text: &SharedString, spans: &[StyledTextSpan]) -> SharedString {
    let base = measurement_text(text);
    if !spans.iter().any(|s| matches!(s.text_transform, 1..=3)) {
        return base;
    }
    let mut out = base.to_string();
    for sp in spans.iter().filter(|s| matches!(s.text_transform, 1..=3)) {
        let bytes = sp.bytes.start.min(base.len())..sp.bytes.end.min(base.len());
        let Some(own) = base.get(bytes.clone()) else {
            continue;
        };
        let shown: String = match sp.text_transform {
            3 => hanstat_reading_core::chapter::apply_text_transform(own, 3)
                .chars()
                .zip(own.chars())
                .map(|(new, old)| {
                    if new.len_utf8() == old.len_utf8() {
                        new
                    } else {
                        old
                    }
                })
                .collect(),
            mode => own
                .chars()
                .map(|c| {
                    let one = hanstat_reading_core::chapter::apply_text_transform(
                        c.encode_utf8(&mut [0; 4]),
                        mode,
                    );
                    let mut new = one.chars();
                    match (new.next(), new.next()) {
                        (Some(new), None) if new.len_utf8() == c.len_utf8() => new,
                        _ => c,
                    }
                })
                .collect(),
        };
        if shown.len() == own.len() {
            out.replace_range(bytes, &shown);
        }
    }
    out.into()
}

/// Partition `text_len` bytes into contiguous GPUI `TextRun`s reflecting inline
/// italic, bold, and OpenType `smcp` (small-caps) styles while keeping a single
/// fast-path run when no inline face changes exist.
fn build_text_runs(text: &str, base_font: &Font, spans: &[StyledTextSpan]) -> Vec<TextRun> {
    let has_face_change = spans
        .iter()
        .any(|s| s.italic || s.bold || s.small_caps || s.font_family.is_some());
    if !has_face_change || text.is_empty() {
        return vec![TextRun {
            len: text.len(),
            font: base_font.clone(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
    }
    let mut cuts: Vec<usize> = Vec::with_capacity(spans.len() * 2 + 2);
    cuts.push(0);
    cuts.push(text.len());
    for sp in spans {
        if sp.italic || sp.bold || sp.small_caps || sp.font_family.is_some() {
            let s = sp.bytes.start.min(text.len());
            let e = sp.bytes.end.min(text.len());
            if s < e && text.is_char_boundary(s) && text.is_char_boundary(e) {
                cuts.push(s);
                cuts.push(e);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();

    let any_small_caps = spans.iter().any(|s| s.small_caps);
    let mut runs = Vec::with_capacity(cuts.len().saturating_sub(1));
    for win in cuts.windows(2) {
        let (a, b) = (win[0], win[1]);
        if a >= b {
            continue;
        }
        let mut italic = false;
        let mut bold = false;
        let mut small_caps = false;
        let mut family_override: Option<SharedString> = None;
        for sp in spans {
            if sp.bytes.start <= a && sp.bytes.end >= b {
                italic |= sp.italic;
                bold |= sp.bold;
                small_caps |= sp.small_caps;
                if let Some(fam) = &sp.font_family {
                    family_override = Some(fam.clone());
                }
            }
        }
        let mut f = base_font.clone();
        if let Some(fam) = family_override {
            f.family = fam;
        }
        if italic {
            f.style = FontStyle::Italic;
        }
        if bold {
            f.weight = FontWeight(f.weight.0.max(700.0));
        }
        if small_caps {
            f.features = FontFeatures(Arc::new(vec![("smcp".to_owned(), 1)]));
        } else if any_small_caps {
            // Explicitly reset `smcp` so DirectWrite never carries run-0 small-caps forward.
            f.features = FontFeatures(Arc::new(vec![("smcp".to_owned(), 0)]));
        }
        // Work around gpui 0.2.2 `WindowTextSystem::layout_line` merging adjacent `TextRun`s
        // without calling `resolve_font` whenever `color`/`underline`/`strikethrough` match.
        // (`typeset_paragraph` paints glyphs with its own theme color and ignores `TextRun.color`.)
        // Every other run gets another color, so that a change of only the font family counts too.
        let sentinel_rgba = if runs.len() % 2 == 0 {
            0xff
        } else {
            0x4040_40ff
        };
        let sentinel_color: Hsla = gpui::rgba(sentinel_rgba).into();
        runs.push(TextRun {
            len: b - a,
            font: f,
            color: sentinel_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    runs
}

#[allow(clippy::too_many_arguments)]
fn typeset_paragraph(
    text: &SharedString,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: f32,
    first_line_indent: f32,
    opts: TypographyOpts,
    keep: &[Range<usize>],
    spans: &[StyledTextSpan],
    window: &mut Window,
    cx: &App,
) -> TypesetParagraph {
    let fp = f32::from(font_size).max(8.0);
    if text.is_empty() {
        return TypesetParagraph {
            lines: Vec::new(),
            font_size,
            line_height,
            ascent: px(fp * 0.8),
            descent: px(fp * 0.2),
        };
    }

    let measured_text = measurement_text_with_transforms(text, spans);
    let runs = build_text_runs(measured_text.as_ref(), &font, spans);
    let shaped = window
        .text_system()
        .shape_line(measured_text, font_size, &runs, None);
    let ascent = shaped.ascent;
    let descent = shaped.descent;

    // Measure real hyphen glyph advance & glyph ID once for Latin hyphenation.
    let hyphen_glyph: Option<(f32, PositionedGlyph)> = if opts.latin.is_some() {
        let hyph_str = SharedString::from("-");
        let hyph_run = TextRun {
            len: 1,
            font: font.clone(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let hs = window
            .text_system()
            .shape_line(hyph_str, font_size, &[hyph_run], None);
        hs.runs.first().and_then(|sr| {
            sr.glyphs.first().map(|g| {
                (
                    f32::from(hs.width).max(fp * 0.22),
                    PositionedGlyph {
                        font_id: sr.font_id,
                        glyph_id: g.id,
                        is_emoji: g.is_emoji,
                        rel_x: f32::from(g.position.x),
                        rel_y: f32::from(g.position.y),
                    },
                )
            })
        })
    } else {
        None
    };

    // 1. One cell per character, with its GPU-shaped advance and glyphs, in
    // one linear pass over the shaped runs.
    let s: &str = text.as_ref();
    let bytes: Vec<Range<usize>> = s
        .char_indices()
        .map(|(i, ch)| i..i + ch.len_utf8())
        .collect();
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let mut glyphs: Vec<Vec<PositionedGlyph>> = vec![Vec::new(); n];
    let line_w = f32::from(shaped.width);
    let mut x_at = vec![line_w; n + 1];
    let mut x_cursor = 0usize;
    let mut attach = 0usize;
    for srun in &shaped.runs {
        for g in &srun.glyphs {
            let gx = f32::from(g.position.x);
            while x_cursor < n && bytes[x_cursor].start <= g.index {
                x_at[x_cursor] = gx;
                x_cursor += 1;
            }
            if attach > 0 && bytes[attach.min(n - 1)].start > g.index {
                attach = bytes
                    .partition_point(|r| r.end <= g.index)
                    .min(n.saturating_sub(1));
            } else {
                while attach + 1 < n && bytes[attach].end <= g.index {
                    attach += 1;
                }
            }
            if let Some(list) = glyphs.get_mut(attach) {
                list.push(PositionedGlyph {
                    font_id: srun.font_id,
                    glyph_id: g.id,
                    is_emoji: g.is_emoji,
                    rel_x: gx,
                    rel_y: f32::from(g.position.y),
                });
            }
        }
    }
    let mut cells = Vec::with_capacity(n);
    for i in 0..n {
        let ch = chars[i];
        let w = if ch == '\n' {
            0.0
        } else {
            (x_at[i + 1] - x_at[i]).max(if ch == '\u{3000}' { fp } else { 0.0 })
        };
        for pg in &mut glyphs[i] {
            pg.rel_x -= x_at[i];
        }
        // 2. Punctuation blanks from the font's real ink bounds.
        let punct = if opts.squeeze_punct {
            measure_punct_class(ch, w, glyphs[i].first().map(|g| g.font_id), fp, cx)
        } else {
            None
        };
        cells.push(Cell {
            ch,
            w,
            em: fp,
            punct,
        });
    }

    // `text-transform: full-width`: other characters, of another length in bytes.
    for sp in spans.iter().filter(|s| s.text_transform == 4) {
        let first = bytes.partition_point(|b| b.start < sp.bytes.start);
        let end = bytes.partition_point(|b| b.start < sp.bytes.end);
        for i in first..end {
            let own = chars[i].to_string();
            let wide = hanstat_reading_core::chapter::apply_text_transform(&own, 4);
            if wide == own {
                continue;
            }
            cells[i].ch = wide.chars().next().unwrap_or(chars[i]);
            let run = TextRun {
                len: wide.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window
                .text_system()
                .shape_line(wide.into(), font_size, &[run], None);
            cells[i].w = f32::from(shaped.width).max(fp * 0.5);
            cells[i].punct = None;
            glyphs[i] = shaped
                .runs
                .iter()
                .flat_map(|run| {
                    run.glyphs.iter().map(|g| PositionedGlyph {
                        font_id: run.font_id,
                        glyph_id: g.id,
                        is_emoji: g.is_emoji,
                        rel_x: f32::from(g.position.x),
                        rel_y: f32::from(g.position.y),
                    })
                })
                .collect();
        }
    }
    let scales = cell_scales(spans, &bytes, fp);
    for (i, &scale) in scales.iter().enumerate() {
        if scale != 1.0 {
            cells[i].w *= scale;
            cells[i].em *= scale;
            cells[i].punct = None;
            for g in &mut glyphs[i] {
                g.rel_x *= scale;
                g.rel_y *= scale;
            }
        }
    }
    for sp in spans {
        let first = bytes.partition_point(|b| b.start < sp.bytes.start);
        let end = bytes.partition_point(|b| b.start < sp.bytes.end);
        let Some(w) = sp.object else { continue };
        for i in first..end {
            glyphs[i].clear();
            cells[i].w = if i == first { w } else { 0.0 };
            cells[i].punct = None;
        }
    }

    // `keep`: byte ranges never broken inside (a group ruby's base, JLREQ
    // §3.3.6: 頭文字《かしらもじ》 stays on one line), as cell ranges.
    let keep: Vec<Range<usize>> = keep
        .iter()
        .map(|r| {
            bytes.partition_point(|b| b.start < r.start)..bytes.partition_point(|b| b.start < r.end)
        })
        .collect();
    let latin_opts = opts.latin.map(|mut l| {
        if let Some((hw, _)) = hyphen_glyph {
            l.hyphen_w = hw;
        }
        l
    });
    // Pictures get a cell of their own among those of the characters.
    let mut pictures: Vec<(usize, usize, f32)> = spans
        .iter()
        .filter(|s| s.bytes.is_empty())
        .filter_map(|s| {
            let at = bytes.partition_point(|b| b.start < s.bytes.start);
            Some((at, s.picture, s.object?))
        })
        .collect();
    pictures.sort_by_key(|p| p.0);
    let with_pictures: Vec<Cell> = (0..=n)
        .flat_map(|i| {
            let here = pictures.iter().filter(move |p| p.0 == i);
            here.map(|p| Cell {
                ch: ts::OBJECT,
                w: p.2,
                em: fp,
                punct: None,
            })
            .chain(cells.get(i).copied())
        })
        .collect();
    // Where the character `at` stands among those.
    let place = |at: usize| at + pictures.partition_point(|p| p.0 <= at);
    let keep: Vec<Range<usize>> = keep
        .iter()
        .filter(|r| r.start < r.end)
        .map(|r| place(r.start)..place(r.end - 1) + 1)
        .collect();
    let mut composed = ts::compose(
        &with_pictures,
        wrap_width.max(fp * 2.0),
        first_line_indent,
        fp,
        ts::Opts {
            korean: opts.korean.then_some(opts.ko_breaks),
            japanese: opts.japanese,
            latin: latin_opts,
            squeeze_punct: opts.squeeze_punct,
            latin_gap: opts.latin_gap,
            justify: opts.justify,
            align: if opts.centered {
                ts::Align::Center
            } else if opts.end_aligned {
                ts::Align::End
            } else {
                ts::Align::Start
            },
        },
        &keep,
    );
    let mut placed = vec![Vec::new(); composed.lines.len()];
    if !pictures.is_empty() {
        let own = |k: usize| pictures[k].0 + k;
        for (line, on) in composed.lines.iter_mut().zip(&mut placed) {
            // How many pictures there are before a cell.
            let before = |cell: usize| (0..pictures.len()).take_while(|&k| own(k) < cell).count();
            for k in before(line.start)..before(line.end) {
                on.push((pictures[k].1, composed.fits[own(k)].x));
            }
            (line.start, line.end, line.next) = (
                line.start - before(line.start),
                line.end - before(line.end),
                line.next - before(line.next),
            );
        }
        composed.fits = (0..n).map(|i| composed.fits[place(i)]).collect();
    }

    // 3. Ligature-safe re-shaping when a Latin hyphenation break splits a
    // merged ligature cluster (e.g. `dif-ficult` splitting `ffi` where the
    // right-side char had empty `glyphs`).
    if latin_opts.is_some() {
        for line in &composed.lines {
            if line.hyphenated
                && line.end > line.start
                && line.end < n
                && glyphs[line.end].is_empty()
            {
                // Find the start of the ligature cluster on the left side.
                let mut l_start = line.end - 1;
                while l_start > line.start && glyphs[l_start].is_empty() {
                    l_start -= 1;
                }
                let l_str: String = chars[l_start..line.end].iter().collect();
                let r_end = (line.end + 1..n)
                    .find(|&k| !glyphs[k].is_empty())
                    .unwrap_or((line.end + 1).min(n));
                let r_str: String = chars[line.end..r_end].iter().collect();
                for (seg_str, cell_range) in [(l_str, l_start..line.end), (r_str, line.end..r_end)]
                {
                    if seg_str.is_empty() {
                        continue;
                    }
                    let sh_run = TextRun {
                        len: seg_str.len(),
                        font: font.clone(),
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let sh = window.text_system().shape_line(
                        SharedString::from(seg_str),
                        font_size,
                        &[sh_run],
                        None,
                    );
                    for k in cell_range.clone() {
                        glyphs[k].clear();
                    }
                    let base_byte = bytes[cell_range.start].start;
                    for sr in &sh.runs {
                        for g in &sr.glyphs {
                            let target_byte = base_byte + g.index;
                            let cell_i = bytes[cell_range.clone()]
                                .partition_point(|r| r.end <= target_byte)
                                .min(cell_range.len().saturating_sub(1))
                                + cell_range.start;
                            let origin_offset: f32 =
                                (cell_range.start..cell_i).map(|k| cells[k].w).sum();
                            glyphs[cell_i].push(PositionedGlyph {
                                font_id: sr.font_id,
                                glyph_id: g.id,
                                is_emoji: g.is_emoji,
                                rel_x: f32::from(g.position.x) - origin_offset,
                                rel_y: f32::from(g.position.y),
                            });
                        }
                    }
                }
            }
        }
    }

    // 4. Place the glyphs; painting, highlights and hit testing share these coordinates.
    let lines = composed
        .lines
        .iter()
        .zip(placed)
        .map(|(line, pictures)| {
            let atoms: Vec<PlacedAtom> = (line.start..line.end)
                .map(|i| {
                    let fit = &composed.fits[i];
                    let (hit_x, hit_w) = fit.visible(&cells[i]);
                    PlacedAtom {
                        byte_range: bytes[i].clone(),
                        draw_x: fit.x,
                        hit_x,
                        hit_w,
                        glyphs: std::mem::take(&mut glyphs[i]),
                        scale: scales[i],
                    }
                })
                .collect();
            let trailing_hyphen = if line.hyphenated {
                hyphen_glyph
                    .and_then(|(_, hg)| atoms.last().map(|last| (last.hit_x + last.hit_w, hg)))
            } else {
                None
            };
            TypesetLine {
                atoms,
                trailing_hyphen,
                pictures,
            }
        })
        .collect();

    TypesetParagraph {
        lines,
        font_size,
        line_height,
        ascent,
        descent,
    }
}

/// A punctuation mark's squeezable blank(s), from its glyph's typographic bounds.
fn measure_punct_class(
    ch: char,
    cell: f32,
    font_id: Option<FontId>,
    fp: f32,
    cx: &App,
) -> PunctClass {
    if !OPEN_PUNCT.contains(ch) && !CLOSE_PUNCT.contains(ch) && !CENTERED_PUNCT.contains(ch) {
        return None;
    }
    let font_id = font_id?;
    let key = (font_id, (fp * 10.0).round() as u32, ch);
    if let Some(hit) = PUNCT_CACHE.with(|c| c.borrow().get(&key).copied()) {
        return hit;
    }
    let class = cx
        .text_system()
        .typographic_bounds(font_id, px(fp), ch)
        .ok()
        .and_then(|b| {
            let lo = f32::from(b.origin.x);
            let hi = lo + f32::from(b.size.width);
            hanstat_reading_core::typeset::probe_punct_room_2d(ch, cell, fp, lo, hi)
        });
    PUNCT_CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() > 512 {
            map.clear();
        }
        map.insert(key, class);
    });
    class
}

/// Split a vertical-mode sequence of character cells into kinsoku-respecting columns
/// (never starting a column with `NO_START`, never ending with `NO_END`, never splitting `——`/`……`).
#[allow(dead_code)]
pub fn split_vertical_ranges(chars: &[char], max_per_col: usize) -> Vec<Range<usize>> {
    let cap = max_per_col.max(4);
    let n = chars.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if i + cap >= n {
            out.push(i..n);
            break;
        }
        let mut end = i + cap;
        // Pull back if the break violates kinsoku (up to 4 chars back)
        let floor = (i + cap.saturating_sub(4)).max(i + 1);
        while end > floor {
            let prev = chars[end - 1];
            let next = chars[end];
            if NO_START.contains(next) || NO_END.contains(prev) || paired_chars(prev, next) {
                end -= 1;
            } else {
                break;
            }
        }
        out.push(i..end);
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_epub_breaks_preserve_glyph_byte_offsets() {
        let source = SharedString::from("上句。\r\n𠀀\n下句。");
        let measured = measurement_text(&source);
        assert_eq!(measured.as_ref(), "上句。  𠀀 下句。");
        assert_eq!(source.find('下'), measured.find('下'));
        assert_eq!(source.matches('\n').count(), 2);
    }

    #[test]
    fn vertical_columns_respect_kinsoku_and_numbers() {
        let chars: Vec<char> = "　　走了两个站回去。「好。」".chars().collect();
        for r in split_vertical_ranges(&chars, 8) {
            assert!(!NO_START.contains(chars[r.start]));
            assert!(!NO_END.contains(chars[r.end - 1]));
        }
        let chars: Vec<char> = "それは２０２６年１２月１５日、午後12時のことだった。"
            .chars()
            .collect();
        for cap in 4..=12 {
            for w in split_vertical_ranges(&chars, cap).windows(2) {
                assert!(!paired_chars(chars[w[0].end - 1], chars[w[1].start]));
            }
        }
    }

    #[test]
    fn build_text_runs_splits_italic_bold_and_small_caps_spans() {
        let text = "Hello brave new world";
        let base = Font {
            family: "Georgia".into(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let spans = vec![
            StyledTextSpan {
                bytes: 6..15, // "brave new"
                italic: true,
                ..Default::default()
            },
            StyledTextSpan {
                bytes: 12..21, // "new world"
                bold: true,
                small_caps: true,
                ..Default::default()
            },
        ];
        let runs = build_text_runs(text, &base, &spans);
        assert_eq!(runs.len(), 4);
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
        // "Hello "
        assert_eq!(runs[0].len, 6);
        assert_eq!(runs[0].font.style, FontStyle::Normal);
        assert_eq!(runs[0].font.weight, FontWeight::NORMAL);
        // "brave "
        assert_eq!(runs[1].len, 6);
        assert_eq!(runs[1].font.style, FontStyle::Italic);
        assert_eq!(runs[1].font.weight, FontWeight::NORMAL);
        // "new" (italic + bold + smcp)
        assert_eq!(runs[2].len, 3);
        assert_eq!(runs[2].font.style, FontStyle::Italic);
        assert_eq!(runs[2].font.weight, FontWeight::BOLD);
        assert_eq!(
            runs[2].font.features.tag_value_list(),
            &[("smcp".to_owned(), 1)]
        );
        // " world" (bold + smcp)
        assert_eq!(runs[3].len, 6);
        assert_eq!(runs[3].font.style, FontStyle::Normal);
        assert_eq!(runs[3].font.weight, FontWeight::BOLD);
        // Adjacent face changes must carry distinct sentinel colors so gpui 0.2.2 resolves each font.
        assert_ne!(runs[0].color, runs[1].color);
        assert_ne!(runs[1].color, runs[2].color);
        assert_ne!(runs[2].color, runs[3].color);
        assert_eq!(
            runs[0].font.features.tag_value_list(),
            &[("smcp".to_owned(), 0)]
        );
    }
}

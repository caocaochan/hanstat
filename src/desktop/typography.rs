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
    App, Bounds, Font, FontId, GlyphId, Hsla, Pixels, Point, SharedString, TextRun, Window, point,
    px, size,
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
}

impl TypographyOpts {
    fn bits(self) -> u16 {
        (u16::from(self.korean))
            | (u16::from(self.squeeze_punct) << 1)
            | (u16::from(self.latin_gap) << 2)
            | (u16::from(self.justify) << 3)
            | ((self.ko_breaks as u16) << 4)
            | (u16::from(self.centered) << 6)
            | (u16::from(self.end_aligned) << 7)
            | (u16::from(self.japanese) << 8)
            | (u16::from(self.traditional) << 9)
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
}

#[derive(Clone, Debug)]
pub struct TypesetLine {
    pub atoms: Vec<PlacedAtom>,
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
#[derive(Clone, Debug)]
pub struct StyledTextSpan {
    pub bytes: Range<usize>,
    pub color: Option<Hsla>,
    pub background: Option<Hsla>,
    pub underline: bool,
    pub underline_wavy: bool,
    pub strike: bool,
    pub opacity: f32,
    /// 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
}

impl TypesetParagraph {
    pub fn height(&self) -> Pixels {
        self.line_height * self.lines.len().max(1) as f32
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
                    if g.is_emoji {
                        let _ = window.paint_emoji(
                            point(gx, gy),
                            g.font_id,
                            g.glyph_id,
                            self.font_size,
                        );
                    } else {
                        let _ = window.paint_glyph(
                            point(gx, gy),
                            g.font_id,
                            g.glyph_id,
                            self.font_size,
                            color,
                        );
                    }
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
                let (draw_fs, y_shift) = match valign {
                    1 => (px((fs * 0.68).max(8.0)), px(-fs * 0.32)),
                    2 => (px((fs * 0.68).max(8.0)), px(fs * 0.22)),
                    _ => (self.font_size, px(0.0)),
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
        }

        // 3. Inline underlines (solid & wavy 书名号甲式, shortening touching spans per CLREQ §5.6.1)
        // and strikethroughs.
        let fs = f32::from(self.font_size);
        let rule_h = (fs * 0.065).clamp(1.0, 2.0);
        for (si, span) in spans.iter().enumerate() {
            if !span.underline && !span.strike {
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
    opts_bits: u16,
    keep_hash: u64,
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

/// Measure or retrieve cached typeset layout for a paragraph.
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
    };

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

    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(measurement_text(text), font_size, &[run], None);
    let ascent = shaped.ascent;
    let descent = shaped.descent;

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

    // `keep`: byte ranges never broken inside (a group ruby's base, JLREQ
    // §3.3.6: 頭文字《かしらもじ》 stays on one line), as cell ranges.
    let keep: Vec<Range<usize>> = keep
        .iter()
        .map(|r| {
            bytes.partition_point(|b| b.start < r.start)..bytes.partition_point(|b| b.start < r.end)
        })
        .collect();
    let composed = ts::compose(
        &cells,
        wrap_width.max(fp * 4.0),
        first_line_indent,
        fp,
        ts::Opts {
            korean: opts.korean.then_some(opts.ko_breaks),
            japanese: opts.japanese,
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

    // 3. Place the glyphs; painting, highlights and hit testing share these coordinates.
    let lines = composed
        .lines
        .iter()
        .map(|line| TypesetLine {
            atoms: (line.start..line.end)
                .map(|i| {
                    let fit = &composed.fits[i];
                    let (hit_x, hit_w) = fit.visible(&cells[i]);
                    PlacedAtom {
                        byte_range: bytes[i].clone(),
                        draw_x: fit.x,
                        hit_x,
                        hit_w,
                        glyphs: std::mem::take(&mut glyphs[i]),
                    }
                })
                .collect(),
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
}

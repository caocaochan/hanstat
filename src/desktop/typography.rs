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

/// Characters that may not start a line (CLREQ / JLREQ / KLREQ 避头).
pub const NO_START: &str = "、。，．,.：:；;？?！!）)］]｝}〕〉》」』】〙〗〟’”｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖ々〻‐゠–〜～・…‥％%℃°′″";
/// Characters that may not end a line (CLREQ / JLREQ / KLREQ 避尾).
pub const NO_END: &str = "（(［[｛{〔〈《「『【〘〖〝‘“｟«";

const OPEN_PUNCT: &str = "「『（《【〔〈‘“［｛〖〘";
const CLOSE_PUNCT: &str = "」』）》】〕〉’”］｝〗〙。，、；：．！？";
const KO_OPEN: &str = "（｛［〔《「『〈【‘“([{";
const KO_CLOSE: &str = "）｝］〕》」』〉】’”)]}";
const KO_MIDDLE: &str = "·:;：；";

/// Maximum extra justification spacing per legal gap, in ems.
const MAX_GAP: f32 = 0.125;
/// Korean mid-word break penalties in `plan_lines`.
const MID_WORD: f64 = 0.5;
const MID_WORD_AGAIN: f64 = 1.5;

/// `(is_opening, squeezable_blank_px)`.
pub type PunctClass = Option<(bool, f32)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypographyOpts {
    pub korean: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    pub justify: bool,
    pub centered: bool,
    pub ko_syllables: bool,
    /// Lines set flush to the end (地付き, `text-align: end`).
    pub end_aligned: bool,
    /// A Japanese book: Japanese fonts first in the fallback chain.
    pub japanese: bool,
}

impl TypographyOpts {
    pub fn bits(self) -> u8 {
        (u8::from(self.korean))
            | (u8::from(self.squeeze_punct) << 1)
            | (u8::from(self.latin_gap) << 2)
            | (u8::from(self.justify) << 3)
            | (u8::from(self.ko_syllables) << 4)
            | (u8::from(self.centered) << 5)
            | (u8::from(self.end_aligned) << 6)
            | (u8::from(self.japanese) << 7)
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
struct Atom {
    byte_range: Range<usize>,
    ch: char,
    glyphs: Vec<PositionedGlyph>,
    w: f32,
    space: f32,
    sq_l: f32,
    sq_r: f32,
    is_break: bool,
}

impl Atom {
    fn advance(&self, line_start: bool) -> f32 {
        (if line_start { 0.0 } else { self.space }) + self.w - self.sq_l - self.sq_r
    }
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

impl TypesetParagraph {
    pub fn height(&self) -> Pixels {
        self.line_height * self.lines.len().max(1) as f32
    }

    /// Paint all glyphs directly to the GPU at their exact typeset subpixel positions.
    pub fn paint(&self, origin: Point<Pixels>, color: Hsla, window: &mut Window) {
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
    opts_bits: u8,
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

    // 1. Build per-character atoms with exact GPU-shaped advance widths and glyph lists
    // in a single O(N) linear pass over shaped runs (instead of O(N^2) `x_for_index`).
    let s: &str = text.as_ref();
    let char_count = s.chars().count();
    let mut atoms: Vec<Atom> = Vec::with_capacity(char_count);
    for (byte_start, ch) in s.char_indices() {
        let byte_end = byte_start + ch.len_utf8();
        atoms.push(Atom {
            byte_range: byte_start..byte_end,
            ch,
            glyphs: Vec::new(),
            w: 0.0,
            space: 0.0,
            sq_l: 0.0,
            sq_r: 0.0,
            is_break: ch == '\n',
        });
    }

    let line_w = f32::from(shaped.width);
    let mut x_at = vec![line_w; atoms.len() + 1];
    let mut x_cursor = 0usize;
    let mut attach_cursor = 0usize;
    for srun in &shaped.runs {
        for g in &srun.glyphs {
            let gx = f32::from(g.position.x);
            while x_cursor < atoms.len() && atoms[x_cursor].byte_range.start <= g.index {
                x_at[x_cursor] = gx;
                x_cursor += 1;
            }
            if attach_cursor > 0
                && atoms[attach_cursor.min(atoms.len() - 1)].byte_range.start > g.index
            {
                attach_cursor = atoms
                    .partition_point(|a| a.byte_range.end <= g.index)
                    .min(atoms.len().saturating_sub(1));
            } else {
                while attach_cursor + 1 < atoms.len()
                    && atoms[attach_cursor].byte_range.end <= g.index
                {
                    attach_cursor += 1;
                }
            }
            if let Some(atom) = atoms.get_mut(attach_cursor) {
                atom.glyphs.push(PositionedGlyph {
                    font_id: srun.font_id,
                    glyph_id: g.id,
                    is_emoji: g.is_emoji,
                    rel_x: gx,
                    rel_y: f32::from(g.position.y),
                });
            }
        }
    }
    for (i, atom) in atoms.iter_mut().enumerate() {
        let x0 = x_at[i];
        let x1 = x_at[i + 1];
        atom.w = if atom.ch == '\n' {
            0.0
        } else {
            (x1 - x0).max(if atom.ch == '　' { fp } else { 0.0 })
        };
        for pg in &mut atom.glyphs {
            pg.rel_x -= x0;
        }
    }

    // 2. Measure optical punctuation classes from the actual font's typographic ink bounds.
    let mut classes: Vec<PunctClass> = if opts.squeeze_punct {
        atoms
            .iter()
            .map(|a| measure_punct_class(a, fp, opts.korean, cx))
            .collect()
    } else {
        vec![None; atoms.len()]
    };

    // Apply adjacent punctuation compression (CLREQ §6.3.2.2 / KLREQ §7.3.3).
    if opts.korean {
        if opts.squeeze_punct {
            apply_ko_punctuation(&mut atoms, &classes, fp);
        }
        classes.fill(None);
    } else {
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

    // Apply quarter-em CJK–Latin/digit spacing (CLREQ §6.3.3); dropped at line start.
    if opts.latin_gap && !opts.korean {
        for i in 1..atoms.len() {
            if (ideograph(atoms[i - 1].ch) && latin_alnum(atoms[i].ch))
                || (latin_alnum(atoms[i - 1].ch) && ideograph(atoms[i].ch))
            {
                atoms[i].space += fp * 0.25;
            }
        }
    }

    // Don't double-indent if the source paragraph already starts with an ideographic space.
    let effective_indent = if atoms.first().is_some_and(|a| a.ch == '\u{3000}') {
        0.0
    } else {
        first_line_indent
    };

    // 3. Compose lines via optimal backward DP (Knuth-Plass-style).
    let korean_mode = opts.korean.then_some(opts.ko_syllables);
    let justify =
        opts.justify && !opts.end_aligned && (opts.korean || atoms.iter().any(|a| cjk(a.ch)));
    // `keep`: byte ranges never broken inside (a group ruby's base, JLREQ
    // 3.3.4: 頭文字《かしらもじ》 stays on one line), unless longer than half
    // the line (3.3.6 lets a long one split), as in vertical columns.
    let half = wrap_width.max(fp * 4.0) / 2.0;
    let keep: Vec<Range<usize>> = keep
        .iter()
        .filter(|r| {
            let w: f32 = atoms
                .iter()
                .filter(|a| r.start <= a.byte_range.start && a.byte_range.start < r.end)
                .map(|a| a.w)
                .sum();
            w <= half
        })
        .cloned()
        .collect();
    let can_break = |a: &Atom, b: &Atom| {
        let at = b.byte_range.start;
        !keep.iter().any(|r| r.start < at && at < r.end)
            && match korean_mode {
                Some(syllables) => ko_break_ok(a, b, syllables),
                None => break_ok(a, b),
            }
    };

    let plan = plan_lines(
        &atoms,
        &classes,
        wrap_width.max(fp * 4.0),
        effective_indent,
        fp,
        justify,
        korean_mode,
        can_break,
    );

    // 4. Materialize each line with compression, optical line-start alignment, and justification.
    let n = atoms.len();
    let mut out_lines = Vec::with_capacity(plan.len());
    for (line_no, lp) in plan.into_iter().enumerate() {
        let last_line = lp.next >= n;
        let forced = lp.end != lp.next;
        let line_indent = if line_no == 0 { effective_indent } else { 0.0 };
        let avail = (wrap_width - line_indent).max(fp);

        let mut line_atoms: Vec<Atom> = atoms[lp.start..lp.end].to_vec();
        let line_classes = &classes[lp.start..lp.end];

        // Optical line-start opening bracket alignment on wrapped continuation lines (CLREQ §6.3.2.4):
        // pull opening brackets like 「, 《, “ flush with the left edge by removing their blank half.
        let mut optical_lead_saved = 0.0f32;
        if opts.squeeze_punct
            && !opts.korean
            && line_no > 0
            && let (Some(first), Some(Some((true, room)))) =
                (line_atoms.first_mut(), line_classes.first().copied())
            && first.sq_l == 0.0
        {
            first.sq_l = room;
            optical_lead_saved = room;
        }

        let need_shrink = (lp.shrink - optical_lead_saved).max(0.0);
        if need_shrink > 0.0 {
            if korean_mode == Some(false) {
                let room: f32 = (0..line_atoms.len())
                    .filter(|&i| ko_space(&line_atoms, i))
                    .map(|i| line_atoms[i].w)
                    .sum();
                if room > 0.0 {
                    let ratio = (need_shrink / room).min(0.2);
                    for i in 0..line_atoms.len() {
                        if ko_space(&line_atoms, i) {
                            line_atoms[i].sq_r = line_atoms[i].w * ratio;
                        }
                    }
                }
            } else {
                compress(&mut line_atoms, line_classes, need_shrink);
            }
        }

        // Trim trailing ASCII spaces from visible measurement (they hang outside the measure).
        let visible_len = line_atoms
            .iter()
            .rposition(|a| a.ch != ' ')
            .map_or(0, |i| i + 1);

        let justify_ok = !(last_line || forced);

        // Optical right-margin alignment for justified Chinese lines (CLREQ §6.3.2.4):
        // gently trim half of a trailing closing mark's blank right side so the visible ink
        // aligns cleanly with the right edge of full-width ideographs on neighboring lines.
        if opts.squeeze_punct
            && !opts.korean
            && justify
            && justify_ok
            && visible_len > 2
            && let Some(Some((false, room))) = line_classes.get(visible_len - 1).copied()
            && line_atoms[visible_len - 1].sq_r == 0.0
        {
            let trim = room * 0.5;
            let cur_natural: f32 = line_atoms[..visible_len]
                .iter()
                .enumerate()
                .map(|(i, a)| a.advance(i == 0))
                .sum();
            let open_gaps = (0..visible_len - 1)
                .filter(|&i| gap_opens(&line_atoms[i], &line_atoms[i + 1]))
                .count();
            if open_gaps > 0 && (avail - (cur_natural - trim)) <= open_gaps as f32 * MAX_GAP * fp {
                line_atoms[visible_len - 1].sq_r = trim;
            }
        }

        let natural: f32 = line_atoms[..visible_len]
            .iter()
            .enumerate()
            .map(|(i, a)| a.advance(i == 0))
            .sum();

        let mut gaps = vec![0.0f32; line_atoms.len()];
        let room = avail - natural;
        if justify && justify_ok && visible_len > 1 && room > 0.0 {
            if let Some(syllables) = korean_mode {
                spread_korean(
                    &line_atoms[..visible_len],
                    syllables,
                    fp,
                    room,
                    &mut gaps[..visible_len],
                );
            } else {
                let open: Vec<usize> = (0..visible_len - 1)
                    .filter(|&i| gap_opens(&line_atoms[i], &line_atoms[i + 1]))
                    .collect();
                if !open.is_empty() {
                    let each = room / open.len() as f32;
                    if each <= MAX_GAP * fp {
                        for i in open {
                            gaps[i] = each;
                        }
                    }
                }
            }
        }

        // Keep painting, highlights and hit testing in the same coordinate system.
        let mut x = line_indent
            + if opts.centered {
                room.max(0.0) * 0.5
            } else if opts.end_aligned {
                room.max(0.0)
            } else {
                0.0
            };
        let mut placed = Vec::with_capacity(line_atoms.len());
        for (i, a) in line_atoms.into_iter().enumerate() {
            x += -a.sq_l + if i == 0 { 0.0 } else { a.space };
            let draw_x = x;
            let hit_x = draw_x + a.sq_l;
            let hit_w = (a.w - a.sq_l - a.sq_r).max(0.0);
            placed.push(PlacedAtom {
                byte_range: a.byte_range,
                draw_x,
                hit_x,
                hit_w,
                glyphs: a.glyphs,
            });
            x += a.w - a.sq_r + gaps[i];
        }

        out_lines.push(TypesetLine { atoms: placed });
    }

    TypesetParagraph {
        lines: out_lines,
        font_size,
        line_height,
        ascent,
        descent,
    }
}

fn measure_punct_class(atom: &Atom, fp: f32, korean: bool, cx: &App) -> PunctClass {
    let open = OPEN_PUNCT.contains(atom.ch);
    if !open && !CLOSE_PUNCT.contains(atom.ch) {
        return None;
    }
    if korean && western_mark(atom.ch) {
        return None;
    }
    let font_id = atom.glyphs.first()?.font_id;
    let fs10 = (fp * 10.0).round() as u32;
    let key = (font_id, fs10, atom.ch);

    if let Some(hit) = PUNCT_CACHE.with(|c| c.borrow().get(&key).copied()) {
        return hit;
    }

    let cell = atom.w;
    let class = if cell >= fp * 0.8 {
        cx.text_system()
            .typographic_bounds(font_id, px(fp), atom.ch)
            .ok()
            .and_then(|b| {
                let lo = f32::from(b.origin.x);
                let hi = lo + f32::from(b.size.width);
                let half = cell * 0.5;
                if open && lo >= cell * 0.42 {
                    Some((true, lo.min(half)))
                } else if !open && hi <= cell * 0.58 {
                    Some((false, (cell - hi).min(half)))
                } else {
                    None
                }
            })
            .filter(|(_, room)| *room > fp * 0.2)
    } else {
        None
    };

    PUNCT_CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() > 512 {
            map.clear();
        }
        map.insert(key, class);
    });
    class
}

/// KLREQ §7.3.3 Korean punctuation spacing and squeezing.
fn apply_ko_punctuation(atoms: &mut [Atom], classes: &[PunctClass], fp: f32) {
    let mark = |a: &Atom, chars: &str| chars.contains(a.ch);
    for i in 1..atoms.len() {
        let (left, right) = atoms.split_at_mut(i);
        let (a, preceding) = left.split_last_mut().unwrap();
        let (b, rest) = right.split_first_mut().unwrap();
        if a.ch.is_whitespace() || b.ch.is_whitespace() {
            continue;
        }
        let closing = mark(a, KO_CLOSE);
        let opening = mark(b, KO_OPEN);
        if !closing && !opening {
            continue;
        }
        let after = classes[i - 1].filter(|c| !c.0).map_or(0.0, |c| c.1);
        let before = classes[i].filter(|c| c.0).map_or(0.0, |c| c.1);
        if (closing && opening)
            || (closing && mark(b, KO_MIDDLE))
            || (mark(a, KO_MIDDLE) && opening)
        {
            a.sq_r = after;
            b.sq_l = before;
            b.space = fp * if closing && opening { 0.5 } else { 0.25 };
        } else if opening && mark(a, KO_OPEN) {
            b.sq_l = before;
        } else if closing && mark(b, KO_CLOSE) {
            a.sq_r = after;
        } else if opening && rest.first().is_some_and(|c| mark(c, KO_OPEN)) {
            b.space = (fp * 0.5 - before).max(0.0);
        } else if closing && preceding.last().is_some_and(|c| mark(c, KO_CLOSE)) {
            b.space = (fp * 0.5 - after).max(0.0);
        }
    }
}

pub fn cjk(c: char) -> bool {
    hanstat::chars::is_wide(c)
        || matches!(
            c,
            '\u{3000}'..='\u{303F}'
                | '\u{FF00}'..='\u{FFEF}'
                | '\u{2014}'
                | '\u{2026}'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

fn ideograph(c: char) -> bool {
    hanstat::chars::is_han(c) || matches!(c, '\u{3040}'..='\u{30FF}')
}

fn latin_alnum(c: char) -> bool {
    c.is_alphanumeric() && !hanstat::chars::is_wide(c) && !hanstat::dict::hangul::is_hangul(c)
}

fn ko_letter(c: char) -> bool {
    hanstat::dict::hangul::is_syllable(c) || hanstat::chars::is_han(c)
}

fn western_mark(c: char) -> bool {
    matches!(c, '\u{2018}'..='\u{201F}' | '\u{2026}' | '\u{2014}')
}

/// Pairs never split across lines: doubled dashes and leaders (JLREQ cl-08),
/// and digits of one number, half or full width (２０２６ is one word).
pub fn paired_chars(a: char, b: char) -> bool {
    let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    (a == b && matches!(a, '—' | '…' | '‥' | '─' | '―')) || (digit(a) && digit(b))
}

fn paired(a: &Atom, b: &Atom) -> bool {
    paired_chars(a.ch, b.ch)
}

fn mid_word(a: &Atom, b: &Atom) -> bool {
    ko_letter(a.ch)
        && ko_letter(b.ch)
        && (hanstat::dict::hangul::is_syllable(a.ch) || hanstat::dict::hangul::is_syllable(b.ch))
}

fn break_ok(a: &Atom, b: &Atom) -> bool {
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
    if cjk(a.ch) || cjk(b.ch) {
        return true;
    }
    a.ch == '-' && b.ch.is_alphanumeric()
}

fn ko_break_ok(a: &Atom, b: &Atom, syllables: bool) -> bool {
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
    if ko_letter(a.ch) && ko_letter(b.ch) {
        return syllables;
    }
    let cjk_mark = |c: char| cjk(c) && !western_mark(c) && !ko_letter(c);
    if cjk_mark(a.ch) || cjk_mark(b.ch) {
        return true;
    }
    a.ch == '-' && b.ch.is_alphanumeric()
}

fn gap_opens(a: &Atom, b: &Atom) -> bool {
    if paired(a, b) || a.sq_r > 0.0 || b.sq_l > 0.0 {
        return false;
    }
    a.ch == ' ' || cjk(a.ch) || cjk(b.ch)
}

fn ko_space(atoms: &[Atom], i: usize) -> bool {
    let word = |a: &Atom| a.ch.is_alphanumeric() || ko_letter(a.ch);
    i > 0
        && atoms[i].ch == ' '
        && atoms[i].w > 0.0
        && word(&atoms[i - 1])
        && atoms.get(i + 1).is_some_and(word)
}

fn ko_letter_gap(a: &Atom, b: &Atom) -> bool {
    !paired(a, b) && mid_word(a, b)
}

fn punct_room(a: &Atom, class: PunctClass) -> f32 {
    match class {
        Some((true, room)) if a.sq_l == 0.0 => room,
        Some((false, room)) if a.sq_r == 0.0 => room,
        _ => 0.0,
    }
}

/// Compress punctuation whitespace first (from right to left), then CJK-Latin gaps down to 50%.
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

/// KLREQ §7.2 Korean justification.
fn spread_korean(atoms: &[Atom], syllables: bool, em: f32, room: f32, gaps: &mut [f32]) {
    let mut left = room;
    let cap = if syllables { 0.5 } else { 1.0 };
    let space_room: f32 = atoms
        .iter()
        .enumerate()
        .filter(|(i, _)| ko_space(atoms, *i))
        .map(|(_, a)| a.w)
        .sum::<f32>()
        * cap;
    if space_room > 0.0 {
        let k = (left / space_room).min(1.0);
        for (i, a) in atoms.iter().enumerate() {
            if ko_space(atoms, i) {
                gaps[i] = a.w * cap * k;
            }
        }
        left -= space_room * k;
    }
    if left > 0.01 {
        let count = atoms
            .windows(2)
            .filter(|w| ko_letter_gap(&w[0], &w[1]))
            .count();
        let each =
            (left / count.max(1) as f32).min(if syllables { MAX_GAP * em } else { 0.03 * em });
        for (i, w) in atoms.windows(2).enumerate() {
            if ko_letter_gap(&w[0], &w[1]) {
                gaps[i] += each;
            }
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct LinePlan {
    start: usize,
    end: usize,
    next: usize,
    shrink: f32,
}

/// Optimal backward DP line composer (CLREQ / KLREQ), matching `src/reader/layout.rs::plan_lines`.
#[allow(clippy::too_many_arguments)]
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
                m.letters += usize::from(a.ch.is_alphanumeric());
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
                m.letters += usize::from(hanstat::dict::hangul::is_syllable(a.ch));
            }
        }
        sums.push(m);
    }

    let mut lines = Vec::new();
    let mut start = 0;
    while start < atoms.len() {
        let end = atoms[start..]
            .iter()
            .position(|a| a.is_break)
            .map_or(atoms.len(), |n| start + n);
        let next = end + usize::from(end < atoms.len());
        let measure = |i: usize| width - if i == 0 { indent } else { 0.0 };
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
        let mut choices: Vec<Option<usize>> = vec![None; breaks.len()];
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
                    // Avoid a lonely 1-character orphan on the final line of a paragraph.
                    100.0
                } else if room < -0.01 {
                    // Prefer gentle punctuation compression over stretching the whole line.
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
                // Emergency break for an unbreakable token wider than the measure.
                let mut j = i + 1;
                while j < end
                    && (paired(&atoms[j - 1], &atoms[j]) || natural(i, j + 1) <= measure(i) + 0.01)
                {
                    j += 1;
                }
                let legal = breaks.partition_point(|&b| b <= j);
                if breaks[legal - 1] > i {
                    breaks[legal - 1]
                } else {
                    j
                }
            };
            let shrink = (natural(i, j) - measure(i)).max(0.0);
            let line_next = if j == end { next } else { j };
            lines.push(LinePlan {
                start: i,
                end: j,
                next: line_next,
                shrink,
            });
            i = j;
        }
        start = next;
    }
    lines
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

    fn make_test_atoms(s: &str, em: f32) -> (Vec<Atom>, Vec<PunctClass>) {
        let mut atoms = Vec::new();
        let mut classes = Vec::new();
        for (idx, ch) in s.char_indices() {
            let w = if cjk(ch) { em } else { em * 0.55 };
            let cls = if OPEN_PUNCT.contains(ch) {
                Some((true, em * 0.5))
            } else if CLOSE_PUNCT.contains(ch) {
                Some((false, em * 0.5))
            } else {
                None
            };
            atoms.push(Atom {
                byte_range: idx..idx + ch.len_utf8(),
                ch,
                glyphs: Vec::new(),
                w,
                space: 0.0,
                sq_l: 0.0,
                sq_r: 0.0,
                is_break: ch == '\n',
            });
            classes.push(cls);
        }
        // Adjacent punctuation sharing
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
        (atoms, classes)
    }

    #[test]
    fn never_hangs_period_at_line_start() {
        // Exact sentence from user's screenshot!
        let text = "池唐抬眼看了她一眼，没有动弹，连到了她该下车的那一站她也没动，等到那大妈下车了，她才跟着下车，然后甩着包慢吞吞往回走，走了两个站回去。";
        let em = 20.0;
        // Sweep every column width from 10 to 40 chars to guarantee `。` NEVER starts a line.
        for cols in 10..=40 {
            let width = cols as f32 * em;
            let (atoms, classes) = make_test_atoms(text, em);
            let plan = plan_lines(&atoms, &classes, width, em * 2.0, em, true, None, break_ok);
            for lp in &plan {
                let first_ch = atoms[lp.start].ch;
                assert!(
                    !NO_START.contains(first_ch),
                    "width={cols}em started a line with prohibited char '{first_ch}'"
                );
                if lp.end > lp.start {
                    let last_ch = atoms[lp.end - 1].ch;
                    assert!(
                        !NO_END.contains(last_ch),
                        "width={cols}em ended a line with prohibited char '{last_ch}'"
                    );
                }
            }
        }
    }

    #[test]
    fn never_splits_em_dash_or_ellipsis() {
        let text = "他停下来看了很久——然后才说……「算了吧。」";
        let em = 20.0;
        for cols in 6..=16 {
            let width = cols as f32 * em;
            let (atoms, classes) = make_test_atoms(text, em);
            let plan = plan_lines(&atoms, &classes, width, 0.0, em, true, None, break_ok);
            for win in plan.windows(2) {
                let prev = atoms[win[0].end - 1].ch;
                let next = atoms[win[1].start].ch;
                assert!(
                    !paired_chars(prev, next),
                    "width={cols}em split paired '{prev}{next}'"
                );
            }
        }
    }

    #[test]
    fn never_splits_a_number() {
        let text = "それは２０２６年１２月１５日、午後12時のことだった。";
        let em = 20.0;
        for cols in 4..=16 {
            let (atoms, classes) = make_test_atoms(text, em);
            let plan = plan_lines(
                &atoms,
                &classes,
                cols as f32 * em,
                0.0,
                em,
                true,
                None,
                break_ok,
            );
            for win in plan.windows(2) {
                let prev = atoms[win[0].end - 1].ch;
                let next = atoms[win[1].start].ch;
                assert!(
                    !paired_chars(prev, next),
                    "width={cols}em split '{prev}{next}'"
                );
            }
        }
        let chars: Vec<char> = text.chars().collect();
        for cap in 4..=12 {
            for w in split_vertical_ranges(&chars, cap).windows(2) {
                assert!(!paired_chars(chars[w[0].end - 1], chars[w[1].start]));
            }
        }
    }

    #[test]
    fn vertical_columns_respect_kinsoku() {
        let chars: Vec<char> = "　　走了两个站回去。「好。」".chars().collect();
        let cols = split_vertical_ranges(&chars, 8);
        for r in cols {
            assert!(!NO_START.contains(chars[r.start]));
            assert!(!NO_END.contains(chars[r.end - 1]));
        }
    }
}

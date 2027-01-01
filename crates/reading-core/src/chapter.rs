//! Shared EPUB chapter tree flattening and CSS preparation for both desktop
//! and Android readers.
//!
//! Walks [`crate::tree::Chapter`] into renderable paragraphs, inline CSS runs,
//! ruby annotations, images, horizontal rules, tables, collapsed margins/padding,
//! unified block boxes, drop caps, keep-together groups, and internal/footnote links.

use crate::position::ChapterOffsets;
use crate::style::{Align, Display, Emphasis, Family, Float, Len, Style, TextTransform, VAlign};
use crate::tree::{Block, BlockKind, Chapter, Child, Img, Inline, LinkTarget, TableData};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RubyAnnotation {
    pub start: u32,
    pub end: u32,
    pub reading: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReaderImage {
    pub path: String,
    pub fit_page: bool,
    pub offset: u32,
    /// True only when the image shares a line with visible text (`Ni<img/>on`).
    /// Standalone images inside `<p>` or `<h1>` have `inline = false`.
    pub inline: bool,
    pub width: f32,
    pub width_pct: f32,
    pub height: f32,
    pub height_pct: f32,
    pub max_width_pct: f32,
    /// CSS float: 0 = none, 1 = left, 2 = right.
    pub float_side: u8,
    /// Enclosing block's horizontal alignment (`text-align`).
    pub align: TextAlign,
    /// Vertical space before this standalone image (base units & % of width).
    pub space_before: f32,
    pub space_before_pct: f32,
    /// Keep-together group ID (`break-inside: avoid` / `<figure>`), 0 = none.
    pub keep_group: u32,
    /// Hint to invert dark-on-transparent line-art images on dark themes.
    pub filter_invert: bool,
    /// Where a tap on it goes, a note among others (its `start` and `end` say nothing).
    pub link: Option<ChapterLink>,
    /// The margins and padding of the blocks around it, in ems and as fractions of the
    /// width. None in a table's cell, or for a picture that fills the page.
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
}

impl ReaderImage {
    /// The width and height, in ems, of a picture that stands in its line as a character
    /// does: a note's mark, or a character no font has. `natural`: its own size in CSS px.
    /// `None`: it is too large for that, and gets a place of its own.
    pub fn line_size(&self, natural: (f32, f32)) -> Option<(f32, f32)> {
        let (nw, nh) = (natural.0 / 16.0, natural.1 / 16.0);
        let block = !self.inline || self.fit_page || self.float_side != 0;
        if block || self.width_pct > 0.0 || self.height_pct > 0.0 || nw <= 0.0 || nh <= 0.0 {
            return None;
        }
        let scale = match (self.width > 0.0, self.height > 0.0) {
            (true, true) => (self.width / nw).min(self.height / nh),
            (true, false) => self.width / nw,
            (false, true) => self.height / nh,
            (false, false) => 1.0,
        };
        // A size the book gives is meant; a file's own is often only its resolution.
        let sized = self.width > 0.0 || self.height > 0.0;
        let (w, h) = (nw * scale, nh * scale);
        if h > if sized { 2.5 } else { 6.0 } || w > 20.0 {
            return None;
        }
        let fit = (1.45 / h).min(1.0);
        Some((w * fit, h * fit))
    }
}

/// How the book's CSS sets a run of text (union of desktop and Android fields).
#[derive(Clone, Debug, PartialEq)]
pub struct TextLook {
    /// Font size, a multiple of the reader's text size.
    pub scale: f32,
    pub bold: bool,
    pub italic: bool,
    /// CSS `opacity` (0–1), multiplied down from ancestors.
    pub opacity: f32,
    /// CSS `letter-spacing`, a multiple of this text's own font size.
    pub letter_spacing: f32,
    /// CSS `color` as 0xAARRGGBB; None = theme ink.
    pub color: Option<u32>,
    /// Inline CSS `background-color` as 0xAARRGGBB; None = transparent.
    pub background: Option<u32>,
    pub underline: bool,
    /// `text-decoration-style: wavy` (CLREQ §5.2 书名号甲式).
    pub underline_wavy: bool,
    /// `text-decoration: overline`.
    pub overline: bool,
    pub strike: bool,
    /// CSS `text-emphasis`: "" = none, "\u{0001}" = auto filled, "\u{0002}" = auto open, else mark.
    pub emphasis: String,
    /// CSS `text-emphasis-color` as 0xAARRGGBB; None = current text color.
    pub emphasis_color: Option<u32>,
    /// CSS `text-emphasis-position` horizontal side: 0 = language default (under for Chinese,
    /// over for JA/KO), 1 = explicit `under`, -1 = explicit `over`.
    pub emphasis_under: i8,
    /// CSS `text-emphasis-position: left` (vertical text).
    pub emphasis_left: bool,
    /// CSS `vertical-align`: 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
    /// CSS `font-family` slot: 0 = default, 1 = serif, 2 = sans, 3 = kai, 4 = mono, 5 = cursive.
    pub family: u8,
    /// CSS `text-combine-upright` (tate-chu-yoko in vertical text).
    pub combine: bool,
    /// CSS `font-variant: small-caps` / `font-variant-caps: small-caps`.
    pub small_caps: bool,
    /// CSS `text-transform`: 0 = none, 1 = uppercase, 2 = lowercase, 3 = capitalize, 4 = full-width.
    pub text_transform: u8,
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            scale: 1.0,
            bold: false,
            italic: false,
            opacity: 1.0,
            letter_spacing: 0.0,
            color: None,
            background: None,
            underline: false,
            underline_wavy: false,
            overline: false,
            strike: false,
            emphasis: String::new(),
            emphasis_color: None,
            emphasis_under: 0,
            emphasis_left: false,
            valign: 0,
            family: 0,
            combine: false,
            small_caps: false,
            text_transform: 0,
        }
    }
}

/// Apply CSS `text-transform` (`0`=none, `1`=uppercase, `2`=lowercase, `3`=capitalize, `4`=full-width)
/// to display text. Preserves character count for simple Latin runs when possible.
pub fn apply_text_transform(text: &str, mode: u8) -> String {
    match mode {
        1 => text.to_uppercase(),
        2 => text.to_lowercase(),
        3 => {
            let mut out = String::with_capacity(text.len());
            let mut new_word = true;
            for c in text.chars() {
                if !c.is_alphanumeric() && !matches!(c, '\'' | '’') {
                    // An apostrophe is inside a word (“don’t”) or before it (“’tis”).
                    new_word = true;
                    out.push(c);
                } else if new_word && c.is_alphanumeric() {
                    for uc in c.to_uppercase() {
                        out.push(uc);
                    }
                    new_word = false;
                } else {
                    out.push(c);
                }
            }
            out
        }
        4 => text
            .chars()
            .map(|c| match c {
                ' ' => '\u{3000}',
                '!'..='~' => char::from_u32(c as u32 + 0xFEE0).unwrap_or(c),
                _ => c,
            })
            .collect(),
        _ => text.to_owned(),
    }
}

pub fn emphasis_code(e: &Emphasis) -> String {
    match e {
        Emphasis::None => String::new(),
        Emphasis::Auto(false) => "\u{0001}".to_owned(),
        Emphasis::Auto(true) => "\u{0002}".to_owned(),
        Emphasis::Mark(m) => (*m).to_owned(),
        Emphasis::Custom(m) => m.to_string(),
    }
}

fn color_argb(c: crate::style::Color32) -> u32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

impl TextLook {
    pub fn of(style: &Style, include_bg: bool) -> Self {
        let scale = if style.font.is_finite() && style.font > 0.0 {
            style.font.clamp(0.4, 4.0)
        } else {
            1.0
        };
        let spacing = if style.font > 0.0 {
            style.letter_spacing / style.font
        } else {
            0.0
        };
        let valign = match style.valign {
            VAlign::Baseline => 0,
            VAlign::Super => 1,
            VAlign::Sub => 2,
        };
        let family = match style.family {
            Family::Default => 0,
            Family::Serif => 1,
            Family::Sans => 2,
            Family::Kai => 3,
            Family::Mono => 4,
            Family::Cursive => 5,
        };
        let text_transform = match style.text_transform {
            TextTransform::None => 0,
            TextTransform::Uppercase => 1,
            TextTransform::Lowercase => 2,
            TextTransform::Capitalize => 3,
            TextTransform::FullWidth => 4,
        };
        Self {
            scale,
            bold: style.weight >= 600,
            italic: style.italic || style.family == Family::Cursive,
            opacity: style.opacity.clamp(0.0, 1.0),
            letter_spacing: if spacing.is_finite() {
                spacing.clamp(-0.2, 2.0)
            } else {
                0.0
            },
            color: style.color.map(color_argb),
            background: if include_bg {
                style.background.map(color_argb)
            } else {
                None
            },
            underline: style.underline,
            underline_wavy: style.underline_wavy,
            overline: style.overline,
            strike: style.strike,
            emphasis: emphasis_code(&style.emphasis),
            emphasis_color: style.emphasis_color.map(color_argb),
            emphasis_under: match style.emphasis_under {
                None => 0,
                Some(true) => 1,
                Some(false) => -1,
            },
            emphasis_left: style.emphasis_left,
            valign,
            family,
            combine: style.combine,
            small_caps: style.small_caps,
            text_transform,
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        (self.scale - other.scale).abs() < 0.005
            && self.bold == other.bold
            && self.italic == other.italic
            && (self.opacity - other.opacity).abs() < 0.005
            && (self.letter_spacing - other.letter_spacing).abs() < 0.005
            && self.color == other.color
            && self.background == other.background
            && self.underline == other.underline
            && self.underline_wavy == other.underline_wavy
            && self.overline == other.overline
            && self.strike == other.strike
            && self.emphasis == other.emphasis
            && self.emphasis_color == other.emphasis_color
            && self.emphasis_under == other.emphasis_under
            && self.emphasis_left == other.emphasis_left
            && self.valign == other.valign
            && self.family == other.family
            && self.combine == other.combine
            && self.small_caps == other.small_caps
            && self.text_transform == other.text_transform
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyledRun {
    pub start: u32,
    pub end: u32,
    pub look: TextLook,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphStyle {
    pub start: u32,
    pub heading: bool,
    pub align: TextAlign,
    /// Whether this paragraph is eligible for full justification (`false` for
    /// explicit ragged-left verses/letters/captions/lists/headings).
    pub justify: bool,
    pub indent: bool,
    /// Exact CSS `text-indent` in em (may be negative for hanging indents; 0 when unset).
    pub indent_em: f32,
    /// Percentage CSS `text-indent` as a fraction of the containing width (e.g. `-0.02187`).
    pub indent_pct: f32,
    /// Whether the book explicitly set CSS `text-indent` (including `text-indent: 0`).
    pub own_indent: bool,
    /// CSS `word-break`: 0 = auto/unset, 1 = keep-all (Words), 2 = break-all (Syllables).
    pub word_break: u8,
    pub quote: bool,
    pub break_before: bool,
    pub look: TextLook,
    pub runs: Vec<StyledRun>,
    pub line_height: f32,
    pub space_before: f32,
    pub space_before_pct: f32,
    pub reader_gap: bool,
    pub inset_start: f32,
    pub inset_end: f32,
    /// Percentage horizontal margins/padding as a fraction of page width (0..0.5).
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
    pub uncounted: bool,
    pub break_after: bool,
    pub background: Option<u32>,
    pub border_color: Option<u32>,
    pub border_top: f32,
    pub border_right: f32,
    pub border_bottom: f32,
    pub border_left: f32,
    pub border_radius: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub list_item: bool,
    /// List nesting depth (`0` outside lists, `1+` inside `<ul>`/`<ol>`).
    pub list_depth: u8,
    /// Shared ID for consecutive paragraphs inside the same bordered/shaded box (0 = none).
    pub box_id: u32,
    /// Keep-together group ID (`break-inside: avoid` / `<figure>`), 0 = none.
    pub keep_group: u32,
    /// Floated drop-cap character count at the start of the paragraph (0 = none).
    pub drop_cap_chars: u8,
    /// Number of lines the drop cap spans (typically 2 or 3; 0 = none).
    pub drop_cap_lines: u8,
    /// Optional per-element language tag (`xml:lang` / `lang`).
    pub lang: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChapterLink {
    pub start: u32,
    pub end: u32,
    pub spine: u32,
    pub fragment: Option<String>,
    /// True for EPUB 3 `noteref` / superscript footnote references (eligible for popup preview).
    pub footnote: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReaderRule {
    pub offset: u32,
    pub width: f32,
    pub width_pct: f32,
    pub thickness: f32,
    pub opacity: f32,
    pub space_before: f32,
    pub space_before_pct: f32,
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReaderTableCell {
    /// The characters of the chapter from `utf16_start` to `utf16_end`, one for one.
    pub text: String,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub colspan: u16,
    pub is_header: bool,
    pub align: TextAlign,
    pub look: TextLook,
    pub runs: Vec<StyledRun>,
    pub background: Option<u32>,
    pub border_color: Option<u32>,
    pub border_width: f32,
    /// Readings, in offsets of `text`.
    pub ruby: Vec<RubyAnnotation>,
    /// Images, each a line of its own before its offset in `text`.
    pub images: Vec<ReaderImage>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReaderTableRow {
    pub cells: Vec<ReaderTableCell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReaderTable {
    /// UTF-16 offset in `Chapter::chars` where this table starts (and ends).
    pub offset: u32,
    pub end_offset: u32,
    pub space_before: f32,
    pub space_before_pct: f32,
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
    pub keep_group: u32,
    pub border_color: Option<u32>,
    pub rows: Vec<ReaderTableRow>,
    /// How wide each column would be with no line broken, in em of the cells' text.
    pub columns: Vec<f32>,
}

impl ReaderTable {
    /// The widths of the columns in a table `width` wide, as their text needs, each
    /// at least nearly half of an equal share. `em`: the size of the cells' text;
    /// `pad`: the space beside it, both sides together.
    pub fn column_widths(&self, width: f32, em: f32, pad: f32) -> Vec<f32> {
        column_widths(&self.columns, width, em, pad)
    }

    /// The rows at the top that a page with the rest of the table repeats.
    pub fn header_rows(&self) -> usize {
        let head = self.rows.iter().take_while(|r| r.is_header()).count();
        if head < self.rows.len() { head } else { 0 }
    }
}

/// [`ReaderTable::column_widths`] for its `columns`.
pub fn column_widths(columns: &[f32], width: f32, em: f32, pad: f32) -> Vec<f32> {
    let least = (width / columns.len().max(1) as f32 * 0.45).max(em * 2.0);
    let wanted = |c: &f32| c.max(2.0) * em + pad;
    let total: f32 = columns.iter().map(wanted).sum();
    let mut widths: Vec<f32> = columns
        .iter()
        .map(|c| (width * wanted(c) / total).max(least))
        .collect();
    let scale = width / widths.iter().sum::<f32>().max(1.0);
    widths.iter_mut().for_each(|w| *w *= scale);
    widths
}

impl ReaderTableRow {
    pub fn is_header(&self) -> bool {
        !self.cells.is_empty() && self.cells.iter().all(|c| c.is_header)
    }
}

/// The widths of the columns of `rows`: the longest line of the cells in one column only.
fn natural_columns(rows: &[ReaderTableRow]) -> Vec<f32> {
    let mut columns: Vec<f32> = Vec::new();
    for row in rows {
        let mut at = 0;
        for cell in &row.cells {
            let span = cell.colspan.max(1) as usize;
            columns.resize(columns.len().max(at + span), 2.0);
            if span == 1 {
                let line = |l: &str| {
                    l.chars()
                        .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
                        .sum()
                };
                let widest: f32 = cell.text.lines().map(line).fold(0.0, f32::max);
                let image = if cell.images.is_empty() { 0.0 } else { 6.0 };
                columns[at] = columns[at].max(widest * cell.look.scale).max(image);
            }
            at += span;
        }
    }
    columns
}

#[derive(Clone)]
pub struct BlockContext {
    pub heading: bool,
    pub align: TextAlign,
    pub justify: bool,
    pub indent: bool,
    pub indent_em: f32,
    pub indent_pct: f32,
    pub own_indent: bool,
    pub word_break: u8,
    pub quote: bool,
    pub break_before: bool,
    pub break_after: bool,
    pub reader_gap: bool,
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
    /// The start margin of the quotation around it, em and a fraction of the width. The
    /// apps indent a quotation's text themselves, what else is in it takes this.
    pub quote_start: f32,
    pub quote_start_pct: f32,
    /// Enclosing container width/max-width cap as a fraction of page width (1.0 = unconstrained).
    pub max_width_pct: f32,
    /// Enclosing container viewport-height fraction (0.0 = auto).
    pub height_vh: f32,
    pub line_height: f32,
    pub uncounted: bool,
    pub background: Option<u32>,
    pub border_color: Option<u32>,
    pub border_top: f32,
    pub border_right: f32,
    pub border_bottom: f32,
    pub border_left: f32,
    pub border_radius: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub list_item: bool,
    pub list_depth: u8,
    pub box_id: u32,
    pub keep_group: u32,
    pub lang: Option<String>,
}

impl Default for BlockContext {
    fn default() -> Self {
        Self {
            heading: false,
            align: TextAlign::Start,
            justify: true,
            indent: true,
            indent_em: 0.0,
            indent_pct: 0.0,
            own_indent: false,
            word_break: 0,
            quote: false,
            break_before: false,
            break_after: false,
            reader_gap: true,
            inset_start: 0.0,
            inset_end: 0.0,
            inset_start_pct: 0.0,
            inset_end_pct: 0.0,
            quote_start: 0.0,
            quote_start_pct: 0.0,
            max_width_pct: 1.0,
            height_vh: 0.0,
            line_height: 0.0,
            uncounted: false,
            background: None,
            border_color: None,
            border_top: 0.0,
            border_right: 0.0,
            border_bottom: 0.0,
            border_left: 0.0,
            border_radius: 0.0,
            pad_top: 0.0,
            pad_bottom: 0.0,
            list_item: false,
            list_depth: 0,
            box_id: 0,
            keep_group: 0,
            lang: None,
        }
    }
}

/// Vertical space waiting for the next paragraph, image, table, or rule: CSS margins
/// collapse (the largest positive plus the most negative), padding doesn't.
#[derive(Default)]
pub struct PendingSpace {
    pub fixed: f32,
    pub pos: f32,
    pub neg: f32,
    pub pct: f32,
}

impl PendingSpace {
    pub fn margin(&mut self, len: Len) {
        match len {
            Len::Base(v) if v.is_finite() && v >= 0.0 => self.pos = self.pos.max(v),
            Len::Base(v) if v.is_finite() => self.neg = self.neg.min(v),
            Len::Pct(p) | Len::Vw(p) | Len::Vh(p) if p.is_finite() && p > 0.0 => {
                self.pct = self.pct.max(p / 100.0)
            }
            _ => {}
        }
    }

    pub fn padding(&mut self, pad: f32) {
        if pad > 0.0 {
            self.fixed += self.pos + self.neg + pad;
            self.pos = 0.0;
            self.neg = 0.0;
        }
    }

    pub fn take(&mut self) -> (f32, f32) {
        let base = (self.fixed + self.pos + self.neg).clamp(0.0, 40.0);
        let pct = self.pct.clamp(0.0, 0.6);
        *self = Self::default();
        (base, pct)
    }
}

/// A block whose text the reader spaces with its paragraph spacing:
/// a flow block with text, not a heading, no background or border.
pub fn text_paragraph(block: &Block, style: &Style) -> bool {
    if !matches!(block.kind, BlockKind::Flow)
        || block.heading
        || style.background.is_some()
        || style.border.iter().any(|b| b.visible())
    {
        return false;
    }
    let (mut any_inline, mut text, mut link_text, mut other) = (false, false, false, false);
    for child in &block.children {
        let Child::Inline(items) = child else {
            continue;
        };
        any_inline = true;
        for item in items {
            match item {
                Inline::Text { text: t, link, .. } if !t.trim().is_empty() => {
                    if link.is_some() {
                        link_text = true;
                    } else {
                        text = true;
                    }
                }
                Inline::Image { .. } | Inline::Box { .. } | Inline::RubyStart { .. } => {
                    other = true
                }
                _ => {}
            }
        }
    }
    any_inline && (text || (!link_text && !other))
}

fn base_len(len: Len) -> f32 {
    match len {
        Len::Base(v) if v.is_finite() => v,
        _ => 0.0,
    }
}

fn pct_len(len: Len) -> f32 {
    match len {
        Len::Pct(p) | Len::Vw(p) if p.is_finite() => p / 100.0,
        _ => 0.0,
    }
}

/// The text of the line that pictures may stand in.
struct LineText {
    /// Where it begins in the source, if there is any to see.
    first: Option<u32>,
    /// What comes now is after some of it.
    begun: bool,
}

impl LineText {
    fn of(items: &[Inline]) -> Self {
        fn scan(items: &[Inline], first: &mut Option<u32>, seen: &mut bool) {
            for it in items {
                match it {
                    Inline::Text { text, src, .. } if !text.is_empty() => {
                        first.get_or_insert(*src);
                        *seen |= !text.trim().is_empty();
                    }
                    Inline::Box { items, .. } => scan(items, first, seen),
                    _ => {}
                }
            }
        }
        let (mut first, mut seen) = (None, false);
        scan(items, &mut first, &mut seen);
        Self {
            first: first.filter(|_| seen),
            begun: false,
        }
    }

    /// The place of a picture here, as [`ChapterDetails::image`] takes it.
    fn picture(&self) -> Option<Option<u32>> {
        self.first.map(|src| (!self.begun).then_some(src))
    }
}

/// What [`ChapterDetails::collect_cell_content`] found, in source characters
/// (the runs in UTF-16 offsets of the chapter).
#[derive(Default)]
struct CellContent {
    start: Option<u32>,
    end: u32,
    runs: Vec<StyledRun>,
    /// Ends of cells of an inner table that another cell of the row follows.
    joints: Vec<u32>,
}

/// Flattened chapter annotations and CSS styles prepared from a [`Chapter`] tree.
#[derive(Default)]
pub struct ChapterDetails {
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
    pub rules: Vec<ReaderRule>,
    pub tables: Vec<ReaderTable>,
    pub paragraphs: Vec<ParagraphStyle>,
    pub links: Vec<ChapterLink>,
    cursor_src: u32,
    pending_break: bool,
    space: PendingSpace,
    next_box_id: u32,
    next_keep_group: u32,
}

impl ChapterDetails {
    /// Walk `chapter.root` and build all UTF-16-indexed annotations, images, tables, and paragraph styles.
    pub fn build(chapter: &Chapter, offsets: &ChapterOffsets, spine_paths: &[String]) -> Self {
        let mut details = Self::default();
        details.block(
            &chapter.root,
            chapter,
            offsets,
            spine_paths,
            &BlockContext::default(),
        );
        details
    }

    fn utf16_cursor(&self, offsets: &ChapterOffsets) -> u32 {
        offsets.to_utf16(self.cursor_src).unwrap_or(0)
    }

    /// `line`: it stands among the text of a line, and the source place of the text after
    /// it if there is none before.
    #[allow(clippy::too_many_arguments)]
    fn image(
        &mut self,
        img: &Img,
        style: &Style,
        ctx: &BlockContext,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        line: Option<Option<u32>>,
    ) {
        let inline = line.is_some();
        let (space_before, space_before_pct) = if !inline {
            self.space.take()
        } else {
            (0.0, 0.0)
        };
        let (width, mut width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) | Len::Vw(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_w {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        // Propagate enclosing wrapper `width` (e.g. `.landscape_40 { width: 40% }` around `<img style="width:100%"/>`).
        if ctx.max_width_pct < 0.999 {
            if width_pct > 0.0 {
                width_pct = (width_pct * ctx.max_width_pct).min(1.0);
            } else if width == 0.0 && !inline {
                width_pct = ctx.max_width_pct;
            }
        }
        let (height, mut height_pct) = match style.height {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) | Len::Vh(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_h {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        if ctx.height_vh > 0.0 {
            if height_pct > 0.0 {
                height_pct = (height_pct * ctx.height_vh).min(1.0);
            } else if height == 0.0 && !inline {
                height_pct = ctx.height_vh.min(1.0);
            }
        }
        let fit_page = img.fit_page || (ctx.height_vh >= 0.90 && height_pct >= 0.85);
        let mut max_width_pct = match style.max_width {
            Len::Pct(p) | Len::Vw(p) if p.is_finite() && p > 0.0 => (p / 100.0).min(1.0),
            _ => 0.0,
        };
        if ctx.max_width_pct < 0.999 {
            max_width_pct = if max_width_pct > 0.0 {
                max_width_pct.min(ctx.max_width_pct)
            } else {
                ctx.max_width_pct
            };
        }
        let float_side = match style.float {
            Float::None => 0,
            Float::Left => 1,
            Float::Right => 2,
        };
        let at = line.flatten().and_then(|src| offsets.to_utf16(src));
        let inset = |v: f32| if fit_page { 0.0 } else { v };
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page,
            offset: at.unwrap_or_else(|| self.utf16_cursor(offsets)),
            inline,
            width,
            width_pct,
            height,
            height_pct,
            max_width_pct,
            float_side,
            align: ctx.align,
            space_before,
            space_before_pct,
            keep_group: ctx.keep_group,
            filter_invert: style.filter_invert,
            link: img
                .link
                .and_then(|l| self.link_target(l, chapter, spine_paths)),
            inset_start: inset(ctx.inset_start + ctx.quote_start),
            inset_end: inset(ctx.inset_end),
            inset_start_pct: inset(ctx.inset_start_pct + ctx.quote_start_pct),
            inset_end_pct: inset(ctx.inset_end_pct),
        });
    }

    /// Where a link goes, as a link of no text at the cursor.
    fn link_target(
        &self,
        link_id: u32,
        chapter: &Chapter,
        spine_paths: &[String],
    ) -> Option<ChapterLink> {
        let LinkTarget::Chapter {
            path,
            fragment,
            footnote,
        } = chapter.links.get(link_id as usize)?
        else {
            return None;
        };
        Some(ChapterLink {
            start: 0,
            end: 0,
            spine: spine_paths.iter().position(|p| p == path)? as u32,
            fragment: fragment.clone(),
            footnote: *footnote,
        })
    }

    fn advance_separator(&mut self, chars: &[char]) {
        if chars.get(self.cursor_src as usize) == Some(&'\0') {
            self.cursor_src += 1;
        }
    }

    fn record_paragraph(
        &mut self,
        src: u32,
        ctx: &BlockContext,
        look: &TextLook,
        offsets: &ChapterOffsets,
    ) {
        let Some(start) = offsets.to_utf16(src) else {
            return;
        };
        if self.paragraphs.last().is_some_and(|p| p.start == start) {
            return;
        }
        let break_before = self.pending_break || ctx.break_before;
        self.pending_break = false;
        let (space_before, space_before_pct) = self.space.take();
        self.paragraphs.push(ParagraphStyle {
            start,
            heading: ctx.heading,
            align: ctx.align,
            justify: ctx.justify,
            indent: ctx.indent,
            indent_em: ctx.indent_em,
            indent_pct: ctx.indent_pct,
            own_indent: ctx.own_indent,
            word_break: ctx.word_break,
            quote: ctx.quote,
            break_before,
            look: look.clone(),
            runs: Vec::new(),
            line_height: ctx.line_height,
            space_before,
            space_before_pct,
            reader_gap: ctx.reader_gap,
            inset_start: ctx.inset_start,
            inset_end: ctx.inset_end,
            inset_start_pct: ctx.inset_start_pct,
            inset_end_pct: ctx.inset_end_pct,
            uncounted: ctx.uncounted,
            break_after: ctx.break_after,
            background: ctx.background,
            border_color: ctx.border_color,
            border_top: ctx.border_top,
            border_right: ctx.border_right,
            border_bottom: ctx.border_bottom,
            border_left: ctx.border_left,
            border_radius: ctx.border_radius,
            pad_top: ctx.pad_top,
            pad_bottom: ctx.pad_bottom,
            list_item: ctx.list_item,
            list_depth: ctx.list_depth,
            box_id: ctx.box_id,
            keep_group: ctx.keep_group,
            drop_cap_chars: 0,
            drop_cap_lines: 0,
            lang: ctx.lang.clone(),
        });
    }

    fn rule(
        &mut self,
        style: &Style,
        ctx: &BlockContext,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
    ) {
        // Scene-break ornament `<hr class="transition">` using CSS `background-image: url(...)`:
        // emit as a centered image instead of a plain rule.
        if let Some(bg_img) = &style.background_image {
            let img = Img {
                path: bg_img.clone(),
                attr_w: None,
                attr_h: None,
                fit_page: false,
                link: None,
            };
            let mut img_ctx = ctx.clone();
            img_ctx.align = TextAlign::Center;
            self.image(&img, style, &img_ctx, chapter, offsets, spine_paths, None);
            return;
        }
        let border = style
            .border
            .iter()
            .find(|b| b.visible())
            .copied()
            .unwrap_or_default();
        let (space_before, space_before_pct) = self.space.take();
        let (width, width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) | Len::Vw(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => (0.0, 0.0),
        };
        self.rules.push(ReaderRule {
            offset: self.utf16_cursor(offsets),
            width,
            width_pct,
            thickness: if border.visible() {
                border.width.clamp(0.0, 1.0)
            } else {
                0.0
            },
            opacity: style.opacity.clamp(0.0, 1.0),
            space_before,
            space_before_pct,
            inset_start: ctx.inset_start + ctx.quote_start,
            inset_end: ctx.inset_end,
            inset_start_pct: ctx.inset_start_pct + ctx.quote_start_pct,
            inset_end_pct: ctx.inset_end_pct,
        });
    }

    fn run(&mut self, src: u32, len: u32, look: TextLook, offsets: &ChapterOffsets) {
        let Some(paragraph) = self.paragraphs.last_mut() else {
            return;
        };
        if look.same(&paragraph.look) {
            return;
        }
        let (Some(start), Some(end)) = (offsets.to_utf16(src), offsets.to_utf16(src + len)) else {
            return;
        };
        if end <= start || start < paragraph.start {
            return;
        }
        if let Some(last) = paragraph.runs.last_mut()
            && last.end == start
            && last.look.same(&look)
            && !look.underline
        {
            last.end = end;
            return;
        }
        paragraph.runs.push(StyledRun { start, end, look });
    }

    fn settle_runs(&mut self, end_src: u32, offsets: &ChapterOffsets) {
        let Some(paragraph) = self.paragraphs.last_mut() else {
            return;
        };
        let Some(end) = offsets.to_utf16(end_src) else {
            return;
        };
        if let [only] = paragraph.runs.as_slice()
            && only.start == paragraph.start
            && only.end >= end
        {
            paragraph.look = only.look.clone();
            paragraph.runs.clear();
        }
    }

    fn record_link(
        &mut self,
        src: u32,
        len: u32,
        link_id: u32,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
    ) {
        let Some(link) = self.link_target(link_id, chapter, spine_paths) else {
            return;
        };
        let (Some(start), Some(end)) = (offsets.to_utf16(src), offsets.to_utf16(src + len)) else {
            return;
        };
        if end <= start {
            return;
        }
        let link = ChapterLink { start, end, ..link };
        if let Some(last) = self.links.last_mut()
            && last.end == start
            && (last.spine, &last.fragment, last.footnote)
                == (link.spine, &link.fragment, link.footnote)
        {
            last.end = end;
            return;
        }
        self.links.push(link);
    }

    /// Flatten a `BlockKind::Table` into `self.tables` while advancing `cursor_src`
    /// across all cell characters so offsets stay aligned with `Chapter::chars`.
    fn table(
        &mut self,
        tbl: &TableData,
        style: &Style,
        ctx: &BlockContext,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
    ) {
        let (space_before, space_before_pct) = self.space.take();
        let table_start = self.utf16_cursor(offsets);
        let table_border_color = style
            .border
            .iter()
            .find(|b| b.visible())
            .and_then(|b| b.color)
            .map(color_argb);
        let mut out_rows = Vec::with_capacity(tbl.rows.len());
        for row in &tbl.rows {
            let mut out_cells = Vec::with_capacity(row.cells.len());
            for cell in &row.cells {
                let cell_st = &chapter.styles[cell.block.style as usize];
                let cell_look = TextLook::of(cell_st, false);
                let cell_align = match cell_st.align {
                    Align::Center => TextAlign::Center,
                    Align::End => TextAlign::End,
                    Align::Start | Align::Justify => TextAlign::Start,
                };
                let cell_bg = cell_st.background.map(color_argb);
                let cell_border = cell_st.border.iter().find(|b| b.visible()).copied();
                let mut content = CellContent {
                    end: self.cursor_src,
                    ..Default::default()
                };
                let (images, ruby) = (self.images.len(), self.ruby.len());
                let cell_ctx = BlockContext {
                    align: cell_align,
                    lang: cell.block.lang.clone().or_else(|| ctx.lang.clone()),
                    ..Default::default()
                };
                self.collect_cell_content(
                    &cell.block,
                    chapter,
                    offsets,
                    spine_paths,
                    &cell_look,
                    &cell_ctx,
                    &mut content,
                );
                self.advance_separator(&chapter.chars);
                let start_src = content.start.unwrap_or(content.end);
                let mut cell_text: String = chapter
                    .chars
                    .get(start_src as usize..content.end as usize)
                    .unwrap_or_default()
                    .iter()
                    .map(|&c| if c == '\0' { '\n' } else { c })
                    .collect();
                // The cells of a row of a table in this cell are side by side.
                for &at in &content.joints {
                    if let Some((byte, _)) = cell_text
                        .char_indices()
                        .nth((at.saturating_sub(start_src)) as usize)
                        && cell_text[byte..].starts_with('\n')
                    {
                        cell_text.replace_range(byte..byte + 1, "\u{2003}");
                    }
                }
                let u16_start = offsets
                    .to_utf16(start_src)
                    .unwrap_or_else(|| self.utf16_cursor(offsets));
                let u16_end = offsets.to_utf16(content.end).unwrap_or(u16_start);
                // Rebase to cell-local UTF-16 offsets.
                let local = |at: u32| at.clamp(u16_start, u16_end) - u16_start;
                let mut cell_runs = content.runs;
                for r in &mut cell_runs {
                    (r.start, r.end) = (local(r.start), local(r.end));
                }
                let mut cell_images = self.images.split_off(images);
                for image in &mut cell_images {
                    image.offset = local(image.offset);
                    (image.inset_start, image.inset_end) = (0.0, 0.0);
                    (image.inset_start_pct, image.inset_end_pct) = (0.0, 0.0);
                }
                let mut cell_ruby = self.ruby.split_off(ruby);
                for r in &mut cell_ruby {
                    (r.start, r.end) = (local(r.start), local(r.end));
                }
                out_cells.push(ReaderTableCell {
                    text: cell_text,
                    utf16_start: u16_start,
                    utf16_end: u16_end,
                    colspan: cell.colspan,
                    is_header: cell.is_header,
                    align: cell_align,
                    look: cell_look,
                    runs: cell_runs,
                    background: cell_bg,
                    border_color: cell_border.and_then(|b| b.color).map(color_argb),
                    border_width: cell_border.map_or(0.0, |b| b.width.clamp(0.0, 0.5)),
                    ruby: cell_ruby,
                    images: cell_images,
                });
            }
            if !out_cells.is_empty() {
                out_rows.push(ReaderTableRow { cells: out_cells });
            }
        }
        let table_end = self.utf16_cursor(offsets);
        if !out_rows.is_empty() {
            self.tables.push(ReaderTable {
                offset: table_start,
                end_offset: table_end,
                space_before,
                space_before_pct,
                inset_start: ctx.inset_start + ctx.quote_start,
                inset_end: ctx.inset_end,
                inset_start_pct: ctx.inset_start_pct + ctx.quote_start_pct,
                inset_end_pct: ctx.inset_end_pct,
                keep_group: ctx.keep_group,
                border_color: table_border_color,
                columns: natural_columns(&out_rows),
                rows: out_rows,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_cell_content(
        &mut self,
        block: &Block,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        base_look: &TextLook,
        ctx: &BlockContext,
        out: &mut CellContent,
    ) {
        if block.is_footnote {
            return;
        }
        match &block.kind {
            BlockKind::Image(img) => {
                let style = &chapter.styles[block.style as usize];
                self.image(img, style, ctx, chapter, offsets, spine_paths, None);
            }
            BlockKind::Table(inner) => {
                for row in &inner.rows {
                    let mut last = None;
                    for cell in &row.cells {
                        let before = out.end;
                        self.collect_cell_content(
                            &cell.block,
                            chapter,
                            offsets,
                            spine_paths,
                            base_look,
                            ctx,
                            out,
                        );
                        self.advance_separator(&chapter.chars);
                        if out.end > before {
                            out.joints.extend(last.replace(out.end));
                        }
                    }
                }
            }
            BlockKind::Flow | BlockKind::Rule => {}
        }
        for child in &block.children {
            match child {
                Child::Block(b) => {
                    self.collect_cell_content(b, chapter, offsets, spine_paths, base_look, ctx, out)
                }
                Child::Inline(items) => {
                    let mut line = LineText::of(items);
                    self.cell_inlines(
                        items,
                        chapter,
                        offsets,
                        spine_paths,
                        base_look,
                        ctx,
                        out,
                        &mut line,
                    )
                }
            }
            self.advance_separator(&chapter.chars);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cell_inlines(
        &mut self,
        items: &[Inline],
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        base_look: &TextLook,
        ctx: &BlockContext,
        out: &mut CellContent,
        line: &mut LineText,
    ) {
        let mut open_ruby: Option<(&String, u32)> = None;
        for it in items {
            match it {
                Inline::Text {
                    text,
                    src,
                    style,
                    link,
                } if !text.is_empty() => {
                    let len = text.chars().count() as u32;
                    line.begun = true;
                    out.start.get_or_insert(*src);
                    out.end = *src + len;
                    self.cursor_src = *src + len;
                    let mut run_look = TextLook::of(&chapter.styles[*style as usize], true);
                    if let Some(link_id) = *link {
                        self.record_link(*src, len, link_id, chapter, offsets, spine_paths);
                        if run_look.color == Some(0xFF26_8BD2) {
                            run_look.color = None;
                        }
                    }
                    if !run_look.same(base_look)
                        && let (Some(start), Some(end)) =
                            (offsets.to_utf16(*src), offsets.to_utf16(*src + len))
                        && end > start
                    {
                        out.runs.push(StyledRun {
                            start,
                            end,
                            look: run_look,
                        });
                    }
                }
                Inline::Break => {
                    if chapter.chars.get(self.cursor_src as usize) == Some(&'\n') {
                        self.cursor_src += 1;
                    }
                }
                Inline::RubyStart { annotation, .. } => {
                    open_ruby = Some((annotation, self.cursor_src));
                }
                Inline::RubyEnd => {
                    if let Some((reading, start)) = open_ruby.take()
                        && let (Some(start), Some(end)) =
                            (offsets.to_utf16(start), offsets.to_utf16(self.cursor_src))
                        && end > start
                    {
                        self.ruby.push(RubyAnnotation {
                            start,
                            end,
                            reading: reading.clone(),
                        });
                    }
                }
                Inline::Image { img, style, .. } => {
                    let style = &chapter.styles[*style as usize];
                    let place = line.picture();
                    self.image(img, style, ctx, chapter, offsets, spine_paths, place);
                }
                Inline::Box { items, .. } => self.cell_inlines(
                    items,
                    chapter,
                    offsets,
                    spine_paths,
                    base_look,
                    ctx,
                    out,
                    line,
                ),
                Inline::Text { .. } | Inline::Anchor(_) => {}
            }
        }
    }

    fn block(
        &mut self,
        block: &Block,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        parent: &BlockContext,
    ) {
        // EPUB 3 `<aside epub:type="footnote">`: hidden from inline body flow,
        // still addressable by fragment ID for footnote popups.
        if block.is_footnote {
            return;
        }
        let style = &chapter.styles[block.style as usize];
        let align = match style.align {
            Align::Center => TextAlign::Center,
            Align::End => TextAlign::End,
            Align::Start | Align::Justify => TextAlign::Start,
        };
        let heading = parent.heading || block.heading;
        let list_item = parent.list_item || style.display == Display::ListItem;
        let has_box_border = style.border.iter().enumerate().any(|(i, b)| {
            b.visible()
                && !(i == 3
                    && !style.border[0].visible()
                    && !style.border[1].visible()
                    && !style.border[2].visible()
                    && style.background.is_none())
        });
        let own_quote = !parent.quote
            && !list_item
            && style.background.is_none()
            && !has_box_border
            && (style.border[3].visible()
                || (!block.paragraph
                    && !heading
                    && matches!(style.margin[3], Len::Base(v) if v >= 1.2)));
        let quote = parent.quote || own_quote;
        let (indent, indent_em, indent_pct, own_indent) =
            if heading || align == TextAlign::Center || quote || list_item {
                (false, 0.0, 0.0, false)
            } else {
                match style.indent {
                    Some(Len::Base(v)) if v.is_finite() => {
                        (v > 0.05, v.clamp(-6.0, 12.0), 0.0, true)
                    }
                    Some(Len::Pct(v) | Len::Vw(v)) if v.is_finite() => {
                        let frac = (v / 100.0).clamp(-0.35, 0.45);
                        (v > 0.5, 0.0, frac, true)
                    }
                    _ => (
                        block.paragraph || parent.indent,
                        parent.indent_em,
                        parent.indent_pct,
                        parent.own_indent,
                    ),
                }
            };
        let word_break = match style.word_break {
            Some(crate::style::WordBreak::Normal) => 0,
            Some(crate::style::WordBreak::KeepAll) => 1,
            Some(crate::style::WordBreak::BreakAll) => 2,
            None => parent.word_break,
        };
        if style.break_before {
            self.pending_break = true;
            self.space = PendingSpace::default();
        }
        let rule = matches!(block.kind, BlockKind::Rule);
        let reader_gap = text_paragraph(block, style);
        // Preserve author-declared vertical margins even on `<p>` (stanzas, scene breaks,
        // epigraphs, letters) while ignoring UA default `p { margin: 1em 0 }`.
        if !reader_gap || style.margin_top_author {
            self.space.margin(style.margin[0]);
        }
        let pad = |i: usize| base_len(style.padding[i]).max(0.0);
        let pad_pct = |i: usize| pct_len(style.padding[i]).max(0.0);
        let has_box = !rule && (style.background.is_some() || has_box_border);
        if !has_box {
            self.space.padding(pad(0));
        }
        let margin = base_len(style.margin[3]).max(0.0);
        let margin_pct = pct_len(style.margin[3]).max(0.0);
        let ((start_side, start_side_pct), of_quote) = if own_quote {
            ((0.0, 0.0), (margin, margin_pct))
        } else {
            ((margin, margin_pct), (0.0, 0.0))
        };
        let end_side = base_len(style.margin[1]).max(0.0);
        let end_side_pct = pct_len(style.margin[1]).max(0.0);

        // `margin-left: auto; margin-right: auto` with an explicit percentage width centers a block.
        let mut auto_center_pct = 0.0;
        let mut own_max_w_pct = parent.max_width_pct;
        if !matches!(block.kind, BlockKind::Image(_) | BlockKind::Rule) {
            if let Len::Pct(p) | Len::Vw(p) = style.width
                && p.is_finite()
                && p > 5.0
                && p < 100.0
            {
                let frac = p / 100.0;
                own_max_w_pct = own_max_w_pct.min(frac);
                if style.margin[1] == Len::Auto && style.margin[3] == Len::Auto {
                    auto_center_pct = ((1.0 - frac) * 0.5).max(0.0);
                }
            }
            if let Len::Pct(p) | Len::Vw(p) = style.max_width
                && p.is_finite()
                && p > 5.0
                && p < 100.0
            {
                own_max_w_pct = own_max_w_pct.min(p / 100.0);
            }
        }
        let height_vh = match style.height {
            Len::Vh(p) if p.is_finite() && p > 0.0 => (p / 100.0).min(1.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 && parent.height_vh > 0.0 => {
                (parent.height_vh * p / 100.0).min(1.0)
            }
            _ => parent.height_vh,
        };

        let inset_start = if rule {
            parent.inset_start
        } else {
            parent.inset_start + start_side + pad(3)
        };
        let inset_end = if rule {
            parent.inset_end
        } else {
            parent.inset_end + end_side + pad(1)
        };
        let inset_start_pct = if rule {
            parent.inset_start_pct
        } else {
            (parent.inset_start_pct + start_side_pct + pad_pct(3) + auto_center_pct).min(0.45)
        };
        let inset_end_pct = if rule {
            parent.inset_end_pct
        } else {
            (parent.inset_end_pct + end_side_pct + pad_pct(1) + auto_center_pct).min(0.45)
        };

        // Justify body prose by default, but keep ragged-left for headings, center/end,
        // poems/verses (hanging indent or a significant inset at the start only), or any
        // non-body block with an explicit author `text-align: left`. Only the paragraph's
        // own inset says so: one round it, or the same at both sides, is a margin of the page.
        let has_poem_inset = (block.paragraph
            && (start_side_pct + pad_pct(3) - end_side_pct - pad_pct(1) >= 0.04
                || start_side + pad(3) - end_side - pad(1) >= 1.5))
            || indent_em < -0.05
            || indent_pct < -0.005;
        let explicit_left_override = style.align == Align::Start && style.align_explicit;
        let justify = if heading || align != TextAlign::Start {
            false
        } else if style.align == Align::Justify {
            true
        } else if explicit_left_override || has_poem_inset {
            false
        } else {
            parent.justify
        };

        let line_height = match (style.line_height, style.line_height_abs) {
            (Some(f), _) if f.is_finite() && f > 0.0 => f,
            (None, Some(abs)) if abs.is_finite() && abs > 0.0 && style.font > 0.0 => {
                abs / style.font
            }
            _ => parent.line_height,
        };
        let background = style.background.map(color_argb).or(parent.background);
        let b_width = |i: usize| {
            if has_box_border && style.border[i].visible() {
                style.border[i].width.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let border_color = if has_box_border {
            style
                .border
                .iter()
                .find(|b| b.visible())
                .and_then(|b| b.color)
                .map(color_argb)
                .or(parent.border_color)
        } else {
            parent.border_color
        };
        // Assign a unified box ID to the outermost container that introduces a box,
        // so consecutive `<p>` children inside `<aside>` / `<div>` share one box.
        let box_id = if parent.box_id != 0 {
            parent.box_id
        } else if has_box {
            self.next_box_id += 1;
            self.next_box_id
        } else {
            0
        };
        // Keep-together group for `break-inside: avoid` containers (and `<figure>`).
        let keep_group = if parent.keep_group != 0 {
            parent.keep_group
        } else if style.break_inside_avoid {
            self.next_keep_group += 1;
            self.next_keep_group
        } else {
            0
        };

        let ctx = BlockContext {
            heading,
            align,
            justify,
            indent,
            indent_em,
            indent_pct,
            own_indent,
            word_break,
            quote,
            break_before: false,
            break_after: parent.break_after || style.break_after,
            reader_gap,
            inset_start,
            inset_end,
            inset_start_pct,
            quote_start: parent.quote_start + of_quote.0,
            quote_start_pct: parent.quote_start_pct + of_quote.1,
            inset_end_pct,
            max_width_pct: own_max_w_pct,
            height_vh,
            line_height,
            uncounted: parent.uncounted || block.uncounted,
            background,
            border_color,
            border_top: if has_box_border {
                b_width(0)
            } else {
                parent.border_top
            },
            border_right: if has_box_border {
                b_width(1)
            } else {
                parent.border_right
            },
            border_bottom: if has_box_border {
                b_width(2)
            } else {
                parent.border_bottom
            },
            border_left: if has_box_border {
                b_width(3)
            } else {
                parent.border_left
            },
            border_radius: if has_box {
                style.radius.clamp(0.0, 2.0)
            } else {
                parent.border_radius
            },
            pad_top: if has_box {
                pad(0).max(0.35)
            } else {
                parent.pad_top
            },
            pad_bottom: if has_box {
                pad(2).max(0.35)
            } else {
                parent.pad_bottom
            },
            list_item,
            list_depth: block.list_depth.max(parent.list_depth),
            box_id,
            keep_group,
            lang: block.lang.clone().or_else(|| parent.lang.clone()),
        };

        match &block.kind {
            BlockKind::Image(img) => {
                self.image(img, style, &ctx, chapter, offsets, spine_paths, None);
                return;
            }
            BlockKind::Rule => {
                self.rule(style, parent, chapter, offsets, spine_paths);
                return;
            }
            BlockKind::Table(tbl) => {
                self.table(tbl, style, &ctx, chapter, offsets, spine_paths);
                if style.break_after {
                    self.pending_break = true;
                    self.space = PendingSpace::default();
                } else if style.margin_bottom_author {
                    self.space.margin(style.margin[2]);
                }
                return;
            }
            BlockKind::Flow => {
                // Empty flow block used as a CSS divider (`<p class="line"/>` with border)
                // or ornament (`background-image: url(...)`).
                if block.children.is_empty() {
                    if let Some(bg_img) = &style.background_image {
                        let img = Img {
                            path: bg_img.clone(),
                            attr_w: None,
                            attr_h: None,
                            fit_page: false,
                            link: None,
                        };
                        self.image(&img, style, &ctx, chapter, offsets, spine_paths, None);
                    } else if style.border[0].visible() || style.border[2].visible() {
                        self.rule(style, &ctx, chapter, offsets, spine_paths);
                    }
                }
            }
        }

        let look = TextLook::of(style, false);
        for child in &block.children {
            match child {
                Child::Block(child_block) => {
                    self.block(child_block, chapter, offsets, spine_paths, &ctx)
                }
                Child::Inline(items) => {
                    let mut line = LineText::of(items);
                    self.inlines(items, chapter, offsets, spine_paths, &ctx, &look, &mut line);
                    if line.begun {
                        self.settle_runs(self.cursor_src, offsets);
                    }
                }
            }
            self.advance_separator(&chapter.chars);
        }
        if style.break_after {
            self.pending_break = true;
            self.space = PendingSpace::default();
        } else {
            if !has_box {
                self.space.padding(pad(2));
            }
            if !reader_gap || style.margin_bottom_author {
                self.space.margin(style.margin[2]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inlines(
        &mut self,
        items: &[Inline],
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        ctx: &BlockContext,
        look: &TextLook,
        line: &mut LineText,
    ) {
        let mut open_ruby = None;
        for item in items {
            match item {
                Inline::RubyStart { annotation, .. } => open_ruby = Some((annotation, None, None)),
                Inline::Text {
                    text,
                    src,
                    style,
                    link,
                } => {
                    let len = text.chars().count() as u32;
                    if !text.is_empty() {
                        let st = &chapter.styles[*style as usize];
                        let is_drop_cap = !line.begun
                            && !ctx.heading
                            && st.float == Float::Left
                            && st.font >= 1.5
                            && len <= 2
                            && items.len() > 1;
                        if !line.begun {
                            self.record_paragraph(*src, ctx, look, offsets);
                            line.begun = true;
                        }
                        if is_drop_cap && let Some(para) = self.paragraphs.last_mut() {
                            para.drop_cap_chars = len as u8;
                            para.drop_cap_lines = if st.font >= 2.6 { 3 } else { 2 };
                            // Reset drop-cap run's scale to 1.0 in inline runs so line 1
                            // doesn't inflate to 3× line height; renderer draws the drop cap.
                            let mut dc_look = TextLook::of(st, true);
                            dc_look.scale = 1.0;
                            self.run(*src, len, dc_look, offsets);
                            self.cursor_src = *src + len;
                            continue;
                        }
                        let mut run_look = TextLook::of(st, true);
                        if let Some(link_id) = *link {
                            self.record_link(*src, len, link_id, chapter, offsets, spine_paths);
                            // Let the active reader theme's accent paint default UA-blue links.
                            if run_look.color == Some(0xFF26_8BD2) {
                                run_look.color = None;
                            }
                        }
                        self.run(*src, len, run_look, offsets);
                        self.cursor_src = *src + len;
                    }
                    if let Some((_, start, end)) = &mut open_ruby {
                        start.get_or_insert(*src);
                        *end = Some(*src + len);
                    }
                }
                Inline::Break => {
                    // Soft line break (`<br/>`): stay inside the same paragraph segment.
                    if chapter.chars.get(self.cursor_src as usize) == Some(&'\n') {
                        self.cursor_src += 1;
                    }
                }
                Inline::RubyEnd => {
                    if let Some((reading, Some(start), Some(end))) = open_ruby.take()
                        && let (Some(start), Some(end)) =
                            (offsets.to_utf16(start), offsets.to_utf16(end))
                    {
                        self.ruby.push(RubyAnnotation {
                            start,
                            end,
                            reading: reading.clone(),
                        });
                    }
                }
                Inline::Image { img, style, .. } => {
                    // A picture alone in `<p>` or `<h1>` takes the space around the block
                    // and its alignment.
                    self.image(
                        img,
                        &chapter.styles[*style as usize],
                        ctx,
                        chapter,
                        offsets,
                        spine_paths,
                        line.picture(),
                    )
                }
                Inline::Box { items, .. } => {
                    self.inlines(items, chapter, offsets, spine_paths, ctx, look, line)
                }
                Inline::Anchor(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::{Epub, rasterize_svg_to_png};
    use crate::extract::{EncodingChoice, LanguageChoice};
    use crate::tree::{self, SheetCache};
    use std::io::Write;

    /// Build a minimal valid EPUB 3 archive in memory with custom XHTML, CSS, and extras.
    fn make_epub(files: &[(&str, &[u8])], opf_extra_manifest: &str, opf_extra_spine: &str) -> Epub {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("mimetype", opts).unwrap();
            zip.write_all(b"application/epub+zip").unwrap();
            zip.start_file("META-INF/container.xml", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
            )
            .unwrap();
            let opf = format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:12345678-1234-1234-1234-123456789abc</dc:identifier>
    <dc:title>Test Book</dc:title>
    <dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
    {opf_extra_manifest}
  </manifest>
  <spine>
    <itemref idref="ch1"/>
    {opf_extra_spine}
  </spine>
</package>"#
            );
            zip.start_file("OEBPS/content.opf", opts).unwrap();
            zip.write_all(opf.as_bytes()).unwrap();
            for (path, data) in files {
                zip.start_file(*path, opts).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        // Tests run at the same time.
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let tmp = std::env::temp_dir().join(format!(
            "hanstat_epub_test_{}_{}.epub",
            std::process::id(),
            MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&tmp, buf.into_inner()).unwrap();
        let epub = Epub::open(&tmp, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
        let _ = std::fs::remove_file(&tmp);
        epub
    }

    fn build_details(epub: &Epub, spine_idx: usize) -> (tree::Chapter, ChapterDetails) {
        let mut sheets = SheetCache::default();
        let path = &epub.spine[spine_idx];
        let ch = tree::build(epub, path, &mut sheets);
        let offsets = ChapterOffsets::new(&ch.chars);
        let all_paths = epub.all_document_paths();
        let details = ChapterDetails::build(&ch, &offsets, &all_paths);
        (ch, details)
    }

    #[test]
    fn sunrise_chapter_header_image_and_poems() {
        let css = br#"
.heading_s3t { font-size: 1.375em; margin: 1.117em 0 3.333em; padding-top: 1.667em; text-align: right; }
.class_s3r { height: auto; max-width: 100%; width: 55%; }
.class_s5b { margin: 1em 0 0 9.375%; text-indent: -2.187%; text-align: left; }
.class_s5d { margin: 0 0 0 9.375%; text-indent: -2.187%; text-align: left; }
.class_s5g { margin: 0 0 1em 9.375%; text-indent: -2.187%; text-align: left; }
"#;
        let xhtml = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><link rel="stylesheet" href="style.css"/></head>
<body>
  <h1 class="heading_s3t"><img src="ch1.png" class="class_s3r"/></h1>
  <p>Opening prose paragraph.</p>
  <p class="class_s5b"><i>The law demands that we atone</i></p>
  <p class="class_s5d"><i>When we take things we do not own,</i></p>
  <p class="class_s5g"><i>Who take things that are yours and mine.</i></p>
  <p>Following prose paragraph.</p>
</body>
</html>"#;
        let epub = make_epub(
            &[
                ("OEBPS/style.css", css),
                ("OEBPS/ch1.xhtml", xhtml),
                ("OEBPS/ch1.png", b"\x89PNG\r\n\x1a\n"),
            ],
            r#"<item id="css" href="style.css" media-type="text/css"/>
               <item id="img1" href="ch1.png" media-type="image/png"/>"#,
            "",
        );
        let (_, d) = build_details(&epub, 0);

        // 1. Standalone heading image consumes top margin + padding-top, right-aligns, and
        // does NOT leak top margin into the paragraph below it.
        assert_eq!(d.images.len(), 1);
        let img = &d.images[0];
        assert!(!img.inline);
        assert_eq!(img.align, TextAlign::End);
        assert!(
            img.space_before > 2.0,
            "expected h1 top margin+padding consumed on image, got {}",
            img.space_before
        );
        assert!((img.width_pct - 0.55).abs() < 0.02);

        // Opening prose gets ONLY h1's bottom margin (<= 4.5em), not top+bottom (~8.4em).
        assert!(d.paragraphs.len() >= 5);
        assert!(
            d.paragraphs[0].space_before < 5.0,
            "h1 top margin leaked below image: {}",
            d.paragraphs[0].space_before
        );

        // 2. Poem stanzas keep % inset, negative % indent, author top/bottom vertical spacing, and ragged-left.
        let p_first = &d.paragraphs[1];
        assert!((p_first.inset_start_pct - 0.09375).abs() < 0.002);
        assert!((p_first.indent_pct + 0.02187).abs() < 0.002);
        assert!(
            p_first.space_before >= 0.95,
            "poem top margin dropped: {}",
            p_first.space_before
        );
        assert!(
            !p_first.justify,
            "explicit text-align:left poem should not justify"
        );

        let p_after = &d.paragraphs[4];
        assert!(
            p_after.space_before >= 0.95,
            "poem bottom margin dropped: {}",
            p_after.space_before
        );
    }

    #[test]
    fn phase1_soft_br_breaks_and_author_paragraph_margins() {
        let xhtml = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><style>.stanza { margin-top: 1.5em; text-align: left; }</style></head>
<body>
  <p>Lead paragraph.</p>
  <p class="stanza">Line one<br/>Line two<br/>Line three</p>
</body>
</html>"#;
        let epub = make_epub(&[("OEBPS/ch1.xhtml", xhtml)], "", "");
        let (ch, d) = build_details(&epub, 0);
        let text: String = ch.chars.iter().collect();
        assert!(text.contains("Line one\nLine two\nLine three"));
        assert_eq!(
            d.paragraphs.len(),
            2,
            "<br/> should stay inside one paragraph"
        );
        assert!(d.paragraphs[1].space_before >= 1.45);
        assert!(!d.paragraphs[1].justify);
    }

    #[test]
    fn phase2_typography_text_transform_valign_mono_drop_cap_and_overline() {
        let xhtml = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><style>
  .up { text-transform: uppercase; text-decoration: overline; }
  .supnum { vertical-align: 35%; }
  .dc { float: left; font-size: 3em; }
  .fl::first-letter { float: left; font-size: 3em; }
</style></head>
<body>
  <p><span class="up">hello</span> <code>x = 1</code> note<span class="supnum">2</span></p>
  <p><span class="dc">T</span>here was once a bird.</p>
  <p class="fl">Once upon a time.</p>
  <p lang="fr">Bonjour tout le monde.</p>
</body>
</html>"#;
        let epub = make_epub(&[("OEBPS/ch1.xhtml", xhtml)], "", "");
        let (_, d) = build_details(&epub, 0);

        // Paragraph 0: text-transform uppercase, overline, monospace code, numeric % vertical-align super.
        let p0 = &d.paragraphs[0];
        assert!(
            p0.runs
                .iter()
                .any(|r| r.look.text_transform == 1 && r.look.overline)
        );
        assert!(p0.runs.iter().any(|r| r.look.family == 4));
        assert!(p0.runs.iter().any(|r| r.look.valign == 1));

        // Paragraph 1: floated drop cap detected, inline scale normalized to 1.0.
        let p1 = &d.paragraphs[1];
        assert_eq!(p1.drop_cap_chars, 1);
        assert_eq!(p1.drop_cap_lines, 3);
        assert!(p1.runs.iter().all(|r| r.look.scale <= 1.01));

        // Paragraph 2: ::first-letter drop cap detected.
        let p2 = &d.paragraphs[2];
        assert_eq!(p2.drop_cap_chars, 1);
        assert_eq!(p2.drop_cap_lines, 3);

        // Paragraph 3: per-element lang preserved.
        assert_eq!(d.paragraphs[3].lang.as_deref(), Some("fr"));
        assert_eq!(apply_text_transform("hello world", 1), "HELLO WORLD");
        assert_eq!(apply_text_transform("hello world", 3), "Hello World");
    }

    #[test]
    fn phase3_tables_boxes_keep_group_inline_img_ornament_hr_and_lists() {
        let xhtml = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><style>
  .box { border: 1px solid #888; background: #eee; padding: 0.5em; }
  .fig { break-inside: avoid; }
  .orn { background-image: url(orn.png); height: 1em; }
  .line { border-top: 1px solid #444; }
  ol.rom { list-style-type: upper-roman; }
</style></head>
<body>
  <table>
    <thead><tr><th>District</th><th>Tribute</th></tr></thead>
    <tbody><tr><td>12</td><td>Haymitch</td></tr></tbody>
  </table>
  <div class="box"><p>Box line one.</p><p>Box line two.</p></div>
  <div class="fig"><p><img src="fig.png"/></p><p>Figure caption.</p></div>
  <hr class="orn"/>
  <p class="line"></p>
  <p>Ni<img src="c.png"/>on inline.</p>
  <ol class="rom" start="4"><li>Fourth item</li><li>Fifth item</li></ol>
</body>
</html>"#;
        let epub = make_epub(
            &[
                ("OEBPS/ch1.xhtml", xhtml),
                ("OEBPS/orn.png", b"\x89PNG\r\n\x1a\n"),
                ("OEBPS/fig.png", b"\x89PNG\r\n\x1a\n"),
                ("OEBPS/c.png", b"\x89PNG\r\n\x1a\n"),
            ],
            r#"<item id="i1" href="orn.png" media-type="image/png"/>
               <item id="i2" href="fig.png" media-type="image/png"/>
               <item id="i3" href="c.png" media-type="image/png"/>"#,
            "",
        );
        let (ch, d) = build_details(&epub, 0);

        // Structured 2x2 table extracted (not collapsed into stacked paragraphs).
        assert_eq!(d.tables.len(), 1);
        assert_eq!(d.tables[0].rows.len(), 2);
        assert_eq!(d.tables[0].rows[0].cells[0].text, "District");
        assert!(d.tables[0].rows[0].cells[0].is_header);
        assert_eq!(d.tables[0].rows[1].cells[1].text, "Haymitch");

        // Boxed paragraphs share identical non-zero box_id.
        let box_paras: Vec<_> = d.paragraphs.iter().filter(|p| p.box_id > 0).collect();
        assert_eq!(box_paras.len(), 2);
        assert_eq!(box_paras[0].box_id, box_paras[1].box_id);

        // Figure image and caption share keep_group.
        let fig_img = d
            .images
            .iter()
            .find(|i| i.path.ends_with("fig.png"))
            .unwrap();
        assert!(fig_img.keep_group > 0);
        assert!(
            d.paragraphs
                .iter()
                .any(|p| p.keep_group == fig_img.keep_group)
        );

        // Background-image <hr> becomes centered ReaderImage, empty bordered <p class="line"/> becomes ReaderRule.
        assert!(
            d.images
                .iter()
                .any(|i| i.path.ends_with("orn.png") && !i.inline)
        );
        assert!(!d.rules.is_empty());

        // Inline <img> inside text paragraph marked inline=true.
        let inline_img = d.images.iter().find(|i| i.path.ends_with("c.png")).unwrap();
        assert!(inline_img.inline);

        // Rich Roman numeral list markers starting at IV, V.
        let full: String = ch.chars.iter().collect();
        assert!(full.contains("IV. Fourth item"));
        assert!(full.contains("V. Fifth item"));
    }

    #[test]
    fn phase4_footnotes_nonlinear_svg_quotes_media_and_landmarks() {
        let ch1 = br##"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head>
  <link rel="stylesheet" media="print" href="print.css"/>
  <style>
    @media (prefers-color-scheme: dark) { body { color: white; } }
  </style>
</head>
<body>
  <p>A sentence with a <q>nested quote</q> and note<a epub:type="noteref" href="notes.xhtml#fn1">1</a>, another<sup><a href="#inline-fn">2</a></sup>.</p>
  <aside epub:type="footnote" id="inline-fn"><p>Hidden inline footnote.</p></aside>
  <aside epub:type="footnote" id="lost-fn"><p>Nothing refers to this one.</p></aside>
  <svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#336699"/></svg>
</body>
</html>"##;
        let notes = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<body><aside id="fn1"><p>This is the real endnote body.</p></aside></body>
</html>"#;
        let nav = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body>
  <nav epub:type="toc"><ol><li><a href="ch1.xhtml">Chapter 1</a></li></ol></nav>
  <nav epub:type="landmarks"><ol><li><a epub:type="bodymatter" href="ch1.xhtml">Start</a></li></ol></nav>
</body>
</html>"#;
        let print_css = b"p { text-transform: uppercase; }";
        let epub = make_epub(
            &[
                ("OEBPS/ch1.xhtml", ch1),
                ("OEBPS/notes.xhtml", notes),
                ("OEBPS/nav.xhtml", nav),
                ("OEBPS/print.css", print_css),
            ],
            r#"<item id="notes" href="notes.xhtml" media-type="application/xhtml+xml"/>
               <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
               <item id="pcss" href="print.css" media-type="text/css"/>"#,
            r#"<itemref idref="notes" linear="no"/>"#,
        );

        // Linear spine has only ch1; non_linear holds notes.xhtml.
        assert_eq!(epub.spine.len(), 1);
        assert_eq!(epub.non_linear.len(), 1);
        assert_eq!(epub.landmarks.get("bodymatter").map(|x| x.0), Some(0));

        let (ch, d) = build_details(&epub, 0);
        let full: String = ch.chars.iter().collect();

        // <q> auto-quotes inserted; <aside epub:type="footnote"> hidden from main flow.
        assert!(full.contains("\u{201C}nested quote\u{201D}"));
        assert!(!full.contains("Hidden inline footnote."));
        assert!(full.contains("Nothing refers to this one."));

        // Footnote link resolves to non-linear spine index 1 and extracts exact note text!
        let fn_link = d
            .links
            .iter()
            .find(|l| l.footnote)
            .expect("expected footnote link");
        assert_eq!(fn_link.spine, 1);
        assert_eq!(fn_link.fragment.as_deref(), Some("fn1"));
        let note_path = epub.document_path(fn_link.spine as usize).unwrap();
        assert_eq!(
            epub.extract_footnote_text(note_path, "fn1").as_deref(),
            Some("This is the real endnote body.")
        );

        // Inline vector <svg> collected and rasterizes to valid PNG bytes!
        assert_eq!(ch.inline_svgs.len(), 1);
        let (svg_key, svg_xml) = ch.inline_svgs.iter().next().unwrap();
        assert!(d.images.iter().any(|i| &i.path == svg_key));
        let png = rasterize_svg_to_png(svg_xml, 128).expect("svg rasterization failed");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        // <link media="print"> ignored (paragraph did not get uppercase from print.css).
        assert_eq!(d.paragraphs[0].look.text_transform, 0);
    }

    #[test]
    fn notes_are_found_by_image_and_plain_links_and_the_way_back_is_no_note() {
        let xhtml = br##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
  <p>First<a id="r1" href="#n1"><img src="note.png"/></a> and<a id="r2" href="#n2">2</a> and<a id="r3" href="#n3"><sup>3</sup></a>.</p>
  <aside epub:type="footnote" id="n1"><p>By image.</p></aside>
  <aside epub:type="footnote"><p id="n2">By plain link.</p></aside>
  <p id="n3"><sup><a href="#r3">3</a></sup> <ruby>By<rt>bai</rt></ruby>  superscript.</p>
</body></html>"##;
        let epub = make_epub(&[("OEBPS/ch1.xhtml", xhtml)], "", "");
        let (ch, d) = build_details(&epub, 0);
        let full: String = ch.chars.iter().collect();
        assert!(!full.contains("By image.") && !full.contains("By plain link."));
        assert!(full.contains("superscript."));
        let by_image = d.images[0].link.as_ref().expect("linked image");
        assert_eq!(
            (by_image.fragment.as_deref(), by_image.footnote),
            (Some("n1"), true)
        );
        let notes: Vec<_> = d
            .links
            .iter()
            .map(|l| (l.fragment.as_deref().unwrap(), l.footnote))
            .collect();
        assert_eq!(notes, [("n2", true), ("n3", true), ("r3", false)]);
        assert_eq!(
            epub.extract_footnote_text("OEBPS/ch1.xhtml", "n3")
                .as_deref(),
            Some("3 By superscript.")
        );
    }

    #[test]
    fn table_cells_keep_images_ruby_inner_tables_spans_and_offsets() {
        let xhtml = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>前</p><table>
<caption>表一</caption>
<tr><td rowspan=\"2\">左</td><td><p>一</p><p><ruby>漢<rt>かん</rt></ruby>字<img src=\"a.png\"/></p></td></tr>
<tr><td>上<table><tr><td>甲</td><td>乙</td></tr><tr><td>丙</td></tr></table></td></tr>
</table><p>後</p></body></html>";
        let epub = make_epub(&[("OEBPS/ch1.xhtml", xhtml.as_bytes())], "", "");
        let (ch, d) = build_details(&epub, 0);
        let text: Vec<Vec<&str>> = d.tables[0]
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(
            text,
            [
                vec!["表一"],
                vec!["左", "一\n漢字"],
                vec!["", "上\n甲\u{2003}乙\n丙"]
            ]
        );
        assert_eq!(d.tables[0].rows[0].cells[0].colspan, 2);
        let cell = &d.tables[0].rows[1].cells[1];
        assert_eq!((cell.ruby[0].start, cell.ruby[0].end), (2, 3));
        assert_eq!(cell.ruby[0].reading, "かん");
        assert_eq!((cell.images.len(), cell.images[0].offset), (1, 4));
        assert!(d.images.is_empty() && d.ruby.is_empty());
        for cell in d.tables[0].rows.iter().flat_map(|r| &r.cells) {
            let here = &ch.chars[cell.utf16_start as usize..cell.utf16_end as usize];
            assert_eq!(here.len(), cell.text.chars().count());
            assert!(
                here.iter()
                    .zip(cell.text.chars())
                    .all(|(a, b)| *a == b || *a == '\0')
            );
        }
        assert_eq!(d.paragraphs.len(), 2);
    }

    /// The chapter of a page with this style sheet and body.
    fn styled(css: &str, body: &str) -> (Chapter, ChapterDetails) {
        let xhtml = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><style>{css}</style></head><body>{body}</body></html>"
        );
        build_details(
            &make_epub(&[("OEBPS/ch1.xhtml", xhtml.as_bytes())], "", ""),
            0,
        )
    }

    fn table_texts(d: &ChapterDetails) -> Vec<Vec<&str>> {
        d.tables[0]
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.text.as_str()).collect())
            .collect()
    }

    /// The 두루책방 picture books: a cell straight in a table, one on each page half.
    #[test]
    fn a_css_table_with_one_column_is_a_plain_block() {
        let (ch, d) = styled(
            ".landscape { display: table } .landscape p { display: table-cell } h2 { display: table }",
            r#"<h2>제목</h2><div class="landscape" id="pic"> <p><img src="a.jpg"/></p> </div><div class="landscape">
<p><span id="f1">나는 바닷가에 살아요.</span><br/><span>아주 추운 곳이에요.</span></p></div>"#,
        );
        assert!(d.tables.is_empty());
        assert_eq!(d.images.len(), 1);
        let text: String = ch.chars.iter().collect();
        for part in ["제목", "나는 바닷가에 살아요.", "아주 추운 곳이에요."] {
            assert!(text.contains(part), "{text:?}");
        }
        assert!(ch.source_anchors.contains_key("pic") && ch.source_anchors.contains_key("f1"));
    }

    #[test]
    fn css_tables_get_their_missing_rows_and_cells() {
        // As a prison register in "The Count of Monte Cristo" (Standard Ebooks).
        let (_, d) = styled(
            "blockquote { display: table } blockquote p:first-child { display: table-cell }",
            "<blockquote>\n<p><b>Name:</b></p>\n<p>One.</p>\n<p>Two.</p>\n</blockquote>",
        );
        assert_eq!(table_texts(&d), [["Name:", "One.\nTwo."]]);

        let (ch, d) = styled(
            ".t { display: table } .g { display: table-row-group } .r { display: table-row }
             .c { display: table-cell } .no { display: none }",
            r#"<div class="t">Loose <b>text</b><div class="g" id="g"><div class="r" id="r"><span class="c">a</span>
<span class="c">b</span> and <i>more</i></div><div class="no">hidden</div><span class="c">c</span><span class="c">d</span></div>
<div class="r">Only text</div></div>"#,
        );
        assert_eq!(
            table_texts(&d),
            [
                vec!["Loose text"],
                vec!["a", "b", "and more"],
                vec!["c", "d"],
                vec!["Only text"]
            ]
        );
        let a = ch.chars.iter().position(|c| *c == 'a').unwrap() as u32;
        assert_eq!((ch.source_anchors["g"], ch.source_anchors["r"]), (a, a));
        for cell in d.tables[0].rows.iter().flat_map(|r| &r.cells) {
            let here: String = ch.chars[cell.utf16_start as usize..cell.utf16_end as usize]
                .iter()
                .collect();
            assert_eq!(here, cell.text);
        }
    }

    #[test]
    fn links_to_table_rows_find_them() {
        let (ch, d) = styled(
            "",
            r#"<p>Before.</p><table><tr><td>1</td><td>x</td></tr><tr id="n2"><td>2</td><td>y</td></tr></table>"#,
        );
        assert_eq!(table_texts(&d), [["1", "x"], ["2", "y"]]);
        assert_eq!(ch.chars[ch.source_anchors["n2"] as usize], '2');
        assert!(ch.anchors.iter().any(|(id, ..)| id == "n2"));
    }

    #[test]
    fn page_margins_keep_justification_and_apostrophes_start_no_word() {
        let xhtml = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><style>
.page { margin: 0 5% 0 2em } .even { margin: 0 2em } .verse { margin-left: 2em }</style></head>
<body><div class="page"><p>Prose.</p><p class="even">Prose too.</p><p class="verse">A verse.</p></div></body></html>"#;
        let epub = make_epub(&[("OEBPS/ch1.xhtml", xhtml)], "", "");
        let (_, d) = build_details(&epub, 0);
        let justified: Vec<bool> = d.paragraphs.iter().map(|p| p.justify).collect();
        assert_eq!(justified, [true, true, false]);
        assert_eq!(
            apply_text_transform("don't “stop’ o’neil", 3),
            "Don't “Stop’ O’neil"
        );
    }

    #[test]
    fn phase4_ocf_idpf_font_deobfuscation() {
        use sha1::{Digest, Sha1};
        let uid = "urn:uuid:12345678-1234-1234-1234-123456789abc";
        let key = Sha1::digest(uid.as_bytes());
        let plain: Vec<u8> = (0u8..=255).cycle().take(1200).collect();
        let mut obf = plain.clone();
        for (i, b) in obf.iter_mut().take(1040).enumerate() {
            *b ^= key[i % key.len()];
        }
        let enc_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
  <enc:EncryptedData>
    <enc:EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/>
    <enc:CipherData><enc:CipherReference URI="OEBPS/fonts/test.otf"/></enc:CipherData>
  </enc:EncryptedData>
</encryption>"#;
        let xhtml = br#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hello</p></body></html>"#;
        let epub = make_epub(
            &[
                ("OEBPS/ch1.xhtml", xhtml),
                ("OEBPS/fonts/test.otf", &obf),
                ("META-INF/encryption.xml", enc_xml),
            ],
            r#"<item id="f1" href="fonts/test.otf" media-type="font/otf"/>"#,
            "",
        );
        let decoded = epub
            .read_font("OEBPS/fonts/test.otf")
            .expect("font missing");
        assert_eq!(decoded, plain);
    }

    #[test]
    fn real_epub_smoke_from_env() {
        let Some(path) = std::env::var_os("HANSTAT_TEST_EPUB") else {
            return;
        };
        let epub = Epub::open(
            std::path::Path::new(&path),
            EncodingChoice::Auto,
            LanguageChoice::Auto,
        )
        .unwrap();
        let all_paths = epub.all_document_paths();
        let mut sheets = SheetCache::default();
        let mut total_tables = 0usize;
        let mut total_images = 0usize;
        let mut total_paras = 0usize;
        for (i, sp) in epub.spine.iter().enumerate() {
            let ch = tree::build(&epub, sp, &mut sheets);
            let offsets = ChapterOffsets::new(&ch.chars);
            let d = ChapterDetails::build(&ch, &offsets, &all_paths);
            total_tables += d.tables.len();
            total_images += d.images.len();
            total_paras += d.paragraphs.len();
            let full: String = ch.chars.iter().collect();
            if sp.ends_with("c3F.xhtml") && full.contains("Happy birthday, Haymitch!") {
                eprintln!(
                    "Ch1 (spine {i}, {sp}): imgs={}, paras={}, tables={}",
                    d.images.len(),
                    d.paragraphs.len(),
                    d.tables.len()
                );
                assert!(!d.images.is_empty());
                let img0 = &d.images[0];
                eprintln!(
                    "  img0: path={} align={:?} space_before={:.3} w_pct={:.3} inline={}",
                    img0.path, img0.align, img0.space_before, img0.width_pct, img0.inline
                );
                assert_eq!(img0.align, TextAlign::End);
                assert!(img0.space_before > 1.5);
                assert!(!img0.inline);
                let p0 = &d.paragraphs[0];
                eprintln!(
                    "  p0: space_before={:.3} justify={}",
                    p0.space_before, p0.justify
                );
                assert!(p0.space_before < 5.0);
                // Find the poem stanza "The law demands that we atone"
                let poem_byte = full.find("The law demands").expect("poem missing");
                let poem_u16 = full[..poem_byte].encode_utf16().count() as u32;
                let poem_p = d
                    .paragraphs
                    .iter()
                    .find(|p| p.start <= poem_u16 && poem_u16.saturating_sub(p.start) <= 4)
                    .expect("poem paragraph style missing");
                eprintln!(
                    "  poem: inset_start_pct={:.4} indent_pct={:.4} space_before={:.3} justify={}",
                    poem_p.inset_start_pct, poem_p.indent_pct, poem_p.space_before, poem_p.justify
                );
                assert!(poem_p.inset_start_pct > 0.08);
                assert!(poem_p.indent_pct < -0.01);
                assert!(poem_p.space_before >= 0.9);
                assert!(!poem_p.justify);
            }
            if !d.tables.is_empty() {
                eprintln!("  spine {i} ({sp}): {} tables", d.tables.len());
            }
        }
        eprintln!(
            "Total across {} spine docs: {total_paras} paras, {total_images} imgs, {total_tables} tables",
            epub.spine.len()
        );
        assert!(total_tables >= 12);
    }

    fn details_of(body: &str) -> (Vec<char>, ChapterDetails) {
        let html = format!("<html><body>{body}</body></html>");
        let epub = make_epub(&[("OEBPS/ch1.xhtml", html.as_bytes())], "", "");
        let (chapter, details) = build_details(&epub, 0);
        (chapter.chars, details)
    }

    #[test]
    fn small_pictures_stand_in_their_line() {
        let (chars, d) = details_of(
            r#"<p>Before it.</p>
            <p><img src="a.png"/> Press the <sup><a href="ch1.xhtml"><img src="b.png"/></a></sup> key.</p>
            <p><img src="c.png"/></p>
            <table><tr><td>One</td><td>Two <img src="d.png"/></td></tr></table>"#,
        );
        let text: String = chars.iter().collect();
        let place = |name: &str| {
            let image = d.images.iter().find(|i| i.path.ends_with(name)).unwrap();
            (image.inline, image.offset as usize)
        };
        // One at the start of a paragraph belongs to it, not to the one before.
        let start = text.find("Before it.").unwrap() + "Before it.".len();
        let second = start + text[start..].find("Press").unwrap();
        let (inline, a) = place("a.png");
        assert!(inline && a > start && a <= second, "{a} {start} {second}");
        assert_eq!(place("b.png"), (true, text.find("the ").unwrap() + 4));
        assert!(!place("c.png").0);
        assert!(d.tables[0].rows[0].cells[1].images[0].inline);

        let of = |width: f32, height: f32, natural: (f32, f32)| {
            let mut image = d.images[0].clone();
            (image.width, image.height) = (width, height);
            image.line_size(natural)
        };
        assert_eq!(of(0.0, 1.0, (40.0, 80.0)), Some((0.5, 1.0)));
        assert_eq!(of(0.0, 0.0, (16.0, 16.0)), Some((1.0, 1.0)));
        // A picture of high resolution without a size of its own, and one too tall.
        assert_eq!(of(0.0, 0.0, (64.0, 64.0)), Some((1.45, 1.45)));
        assert_eq!(of(0.0, 0.0, (300.0, 200.0)), None);
        assert_eq!(of(0.0, 5.0, (40.0, 40.0)), None);
    }

    #[test]
    fn pictures_keep_the_margins_around_them() {
        let (_, d) = details_of(
            r#"<div style="margin: 0 2em 0 3em"><p>Text</p><div><img src="a.png"/></div></div>
            <table style="margin-left: 4em"><tr><td><img src="b.png"/></td></tr></table>"#,
        );
        let image = &d.images[0];
        assert_eq!((image.inset_start, image.inset_end), (3.0, 2.0));
        let (_, own) = details_of(
            r#"<p>Text</p><div style="margin-left:4em;margin-right:2em"><img src="a.png" style="display:block;width:100%"/></div>"#,
        );
        let image = &own.images[0];
        assert_eq!(
            (image.inset_start, image.inset_end),
            (4.0, 2.0),
            "{image:?}"
        );
        assert_eq!(d.tables[0].rows[0].cells[0].images[0].inset_start, 0.0);
    }
}

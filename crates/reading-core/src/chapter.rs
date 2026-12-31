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

#[derive(Clone, Debug, PartialEq)]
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
                if c.is_whitespace() || matches!(c, '-' | '—' | '–' | '/' | '(' | '“' | '‘' | '"') {
                    new_word = true;
                    out.push(c);
                } else if new_word {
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

    fn image(
        &mut self,
        img: &Img,
        style: &Style,
        ctx: &BlockContext,
        offsets: &ChapterOffsets,
        inline: bool,
    ) {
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
            } else if width == 0.0 {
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
            } else if height == 0.0 {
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
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page,
            offset: self.utf16_cursor(offsets),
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
        });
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

    fn rule(&mut self, style: &Style, ctx: &BlockContext, offsets: &ChapterOffsets) {
        // Scene-break ornament `<hr class="transition">` using CSS `background-image: url(...)`:
        // emit as a centered image instead of a plain rule.
        if let Some(bg_img) = &style.background_image {
            let img = Img {
                path: bg_img.clone(),
                attr_w: None,
                attr_h: None,
                fit_page: false,
            };
            let mut img_ctx = ctx.clone();
            img_ctx.align = TextAlign::Center;
            self.image(&img, style, &img_ctx, offsets, false);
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
            inset_start: ctx.inset_start,
            inset_end: ctx.inset_end,
            inset_start_pct: ctx.inset_start_pct,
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
        let Some(LinkTarget::Chapter {
            path,
            fragment,
            footnote,
        }) = chapter.links.get(link_id as usize)
        else {
            return;
        };
        let Some(spine) = spine_paths.iter().position(|p| p == path) else {
            return;
        };
        let (Some(start), Some(end)) = (offsets.to_utf16(src), offsets.to_utf16(src + len)) else {
            return;
        };
        if end <= start {
            return;
        }
        let spine = spine as u32;
        if let Some(last) = self.links.last_mut()
            && last.end == start
            && last.spine == spine
            && last.fragment == *fragment
            && last.footnote == *footnote
        {
            last.end = end;
            return;
        }
        self.links.push(ChapterLink {
            start,
            end,
            spine,
            fragment: fragment.clone(),
            footnote: *footnote,
        });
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
                let mut cell_text = String::new();
                let mut cell_runs: Vec<StyledRun> = Vec::new();
                let mut cell_start_src: Option<u32> = None;
                let mut cell_end_src = self.cursor_src;
                self.collect_cell_content(
                    &cell.block,
                    chapter,
                    offsets,
                    spine_paths,
                    &cell_look,
                    &mut cell_text,
                    &mut cell_runs,
                    &mut cell_start_src,
                    &mut cell_end_src,
                );
                self.advance_separator(&chapter.chars);
                let u16_start = cell_start_src
                    .and_then(|s| offsets.to_utf16(s))
                    .unwrap_or_else(|| self.utf16_cursor(offsets));
                let u16_end = offsets.to_utf16(cell_end_src).unwrap_or(u16_start);
                // Rebase runs to cell-local UTF-16 offsets.
                for r in &mut cell_runs {
                    r.start = r.start.saturating_sub(u16_start);
                    r.end = r.end.saturating_sub(u16_start);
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
                inset_start: ctx.inset_start,
                inset_end: ctx.inset_end,
                inset_start_pct: ctx.inset_start_pct,
                inset_end_pct: ctx.inset_end_pct,
                keep_group: ctx.keep_group,
                border_color: table_border_color,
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
        out_text: &mut String,
        out_runs: &mut Vec<StyledRun>,
        first_src: &mut Option<u32>,
        last_end_src: &mut u32,
    ) {
        for child in &block.children {
            match child {
                Child::Block(b) => {
                    if !out_text.is_empty() && !out_text.ends_with('\n') {
                        out_text.push('\n');
                    }
                    self.collect_cell_content(
                        b,
                        chapter,
                        offsets,
                        spine_paths,
                        base_look,
                        out_text,
                        out_runs,
                        first_src,
                        last_end_src,
                    );
                }
                Child::Inline(items) => {
                    for it in items {
                        match it {
                            Inline::Text {
                                text,
                                src,
                                style,
                                link,
                            } if !text.is_empty() => {
                                let len = text.chars().count() as u32;
                                first_src.get_or_insert(*src);
                                *last_end_src = *src + len;
                                self.cursor_src = *src + len;
                                out_text.push_str(text);
                                let mut run_look =
                                    TextLook::of(&chapter.styles[*style as usize], true);
                                if let Some(link_id) = *link {
                                    self.record_link(
                                        *src,
                                        len,
                                        link_id,
                                        chapter,
                                        offsets,
                                        spine_paths,
                                    );
                                    if run_look.color == Some(0xFF26_8BD2) {
                                        run_look.color = None;
                                    }
                                }
                                if !run_look.same(base_look)
                                    && let (Some(s), Some(e)) =
                                        (offsets.to_utf16(*src), offsets.to_utf16(*src + len))
                                    && e > s
                                {
                                    out_runs.push(StyledRun {
                                        start: s,
                                        end: e,
                                        look: run_look,
                                    });
                                }
                            }
                            Inline::Break => {
                                if chapter.chars.get(self.cursor_src as usize) == Some(&'\n') {
                                    self.cursor_src += 1;
                                }
                                if !out_text.is_empty() {
                                    out_text.push('\n');
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            self.advance_separator(&chapter.chars);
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
        let start_side = if own_quote {
            0.0
        } else {
            base_len(style.margin[3]).max(0.0)
        };
        let start_side_pct = if own_quote {
            0.0
        } else {
            pct_len(style.margin[3]).max(0.0)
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
        // poems/verses (hanging indent or significant left inset), or any non-body block
        // with an explicit author `text-align: left`.
        let has_poem_inset = inset_start_pct >= 0.04 || inset_start >= 1.5 || indent_em < -0.05 || indent_pct < -0.005;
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
                self.image(img, style, &ctx, offsets, false);
                return;
            }
            BlockKind::Rule => {
                self.rule(style, parent, offsets);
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
                        };
                        self.image(&img, style, &ctx, offsets, false);
                    } else if style.border[0].visible() || style.border[2].visible() {
                        self.rule(style, &ctx, offsets);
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
                    self.inlines(items, chapter, offsets, spine_paths, &ctx, &look)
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

    fn inlines(
        &mut self,
        items: &[Inline],
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        ctx: &BlockContext,
        look: &TextLook,
    ) {
        let has_visible_text = items
            .iter()
            .any(|it| matches!(it, Inline::Text { text, .. } if !text.trim().is_empty()));
        let mut open_ruby = None;
        let mut at_segment_start = true;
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
                        let is_drop_cap = at_segment_start
                            && !ctx.heading
                            && st.float == Float::Left
                            && st.font >= 1.5
                            && len <= 2
                            && items.len() > 1;
                        if at_segment_start {
                            self.record_paragraph(*src, ctx, look, offsets);
                            at_segment_start = false;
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
                    // Standalone image in `<p>` or `<h1>` (no visible sibling text):
                    // consume block spacing and inherit block alignment.
                    let is_inline = has_visible_text;
                    self.image(
                        img,
                        &chapter.styles[*style as usize],
                        ctx,
                        offsets,
                        is_inline,
                    )
                }
                Inline::Box { items, .. } => {
                    self.inlines(items, chapter, offsets, spine_paths, ctx, look)
                }
                Inline::Anchor(_) => {}
            }
        }
        if !at_segment_start {
            self.settle_runs(self.cursor_src, offsets);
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
        let tmp = std::env::temp_dir().join(format!(
            "hanstat_epub_test_{}_{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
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
        assert!(img.space_before > 2.0, "expected h1 top margin+padding consumed on image, got {}", img.space_before);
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
        assert!(p_first.space_before >= 0.95, "poem top margin dropped: {}", p_first.space_before);
        assert!(!p_first.justify, "explicit text-align:left poem should not justify");

        let p_after = &d.paragraphs[4];
        assert!(p_after.space_before >= 0.95, "poem bottom margin dropped: {}", p_after.space_before);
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
        assert_eq!(d.paragraphs.len(), 2, "<br/> should stay inside one paragraph");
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
        assert!(p0.runs.iter().any(|r| r.look.text_transform == 1 && r.look.overline));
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
        let fig_img = d.images.iter().find(|i| i.path.ends_with("fig.png")).unwrap();
        assert!(fig_img.keep_group > 0);
        assert!(d.paragraphs.iter().any(|p| p.keep_group == fig_img.keep_group));

        // Background-image <hr> becomes centered ReaderImage, empty bordered <p class="line"/> becomes ReaderRule.
        assert!(d.images.iter().any(|i| i.path.ends_with("orn.png") && !i.inline));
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
  <p>A sentence with a <q>nested quote</q> and note<a epub:type="noteref" href="notes.xhtml#fn1">1</a>.</p>
  <aside epub:type="footnote" id="inline-fn"><p>Hidden inline footnote.</p></aside>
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

        // Footnote link resolves to non-linear spine index 1 and extracts exact note text!
        let fn_link = d.links.iter().find(|l| l.footnote).expect("expected footnote link");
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
        let decoded = epub.read_font("OEBPS/fonts/test.otf").expect("font missing");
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
                eprintln!("  p0: space_before={:.3} justify={}", p0.space_before, p0.justify);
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
}

//! Shared EPUB chapter tree flattening and CSS preparation for both desktop
//! and Android readers.
//!
//! Walks [`crate::tree::Chapter`] into renderable paragraphs, inline CSS runs,
//! ruby annotations, images, horizontal rules, collapsed margins/padding, block
//! borders/backgrounds, and internal chapter/footnote links.

use crate::position::ChapterOffsets;
use crate::style::{Align, Display, Emphasis, Family, Float, Len, Style, VAlign};
use crate::tree::{Block, BlockKind, Chapter, Child, Img, Inline, LinkTarget};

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
    pub inline: bool,
    pub width: f32,
    pub width_pct: f32,
    pub height: f32,
    pub height_pct: f32,
    pub max_width_pct: f32,
    /// CSS float: 0 = none, 1 = left, 2 = right.
    pub float_side: u8,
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
    /// CSS `font-family` slot: 0 = default, 1 = serif, 2 = sans, 3 = kai.
    pub family: u8,
    /// CSS `text-combine-upright` (tate-chu-yoko in vertical text).
    pub combine: bool,
    /// CSS `font-variant: small-caps` / `font-variant-caps: small-caps`.
    pub small_caps: bool,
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
            strike: false,
            emphasis: String::new(),
            emphasis_color: None,
            emphasis_under: 0,
            emphasis_left: false,
            valign: 0,
            family: 0,
            combine: false,
            small_caps: false,
        }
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
        };
        Self {
            scale,
            bold: style.weight >= 600,
            italic: style.italic,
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
            && self.strike == other.strike
            && self.emphasis == other.emphasis
            && self.emphasis_color == other.emphasis_color
            && self.emphasis_under == other.emphasis_under
            && self.emphasis_left == other.emphasis_left
            && self.valign == other.valign
            && self.family == other.family
            && self.combine == other.combine
            && self.small_caps == other.small_caps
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
    pub indent: bool,
    /// Exact CSS `text-indent` in em (may be negative for hanging indents; 0 when unset).
    pub indent_em: f32,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChapterLink {
    pub start: u32,
    pub end: u32,
    pub spine: u32,
    pub fragment: Option<String>,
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
}

#[derive(Clone, Copy)]
pub struct BlockContext {
    pub heading: bool,
    pub align: TextAlign,
    pub indent: bool,
    pub indent_em: f32,
    pub own_indent: bool,
    pub word_break: u8,
    pub quote: bool,
    pub break_before: bool,
    pub break_after: bool,
    pub reader_gap: bool,
    pub inset_start: f32,
    pub inset_end: f32,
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
}

impl Default for BlockContext {
    fn default() -> Self {
        Self {
            heading: false,
            align: TextAlign::Start,
            indent: true,
            indent_em: 0.0,
            own_indent: false,
            word_break: 0,
            quote: false,
            break_before: false,
            break_after: false,
            reader_gap: true,
            inset_start: 0.0,
            inset_end: 0.0,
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
        }
    }
}

/// Vertical space waiting for the next paragraph or rule: CSS margins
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
            Len::Pct(p) if p.is_finite() && p > 0.0 => self.pct = self.pct.max(p / 100.0),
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

/// Flattened chapter annotations and CSS styles prepared from a [`Chapter`] tree.
#[derive(Default)]
pub struct ChapterDetails {
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
    pub rules: Vec<ReaderRule>,
    pub paragraphs: Vec<ParagraphStyle>,
    pub links: Vec<ChapterLink>,
    cursor_src: u32,
    pending_break: bool,
    space: PendingSpace,
}

impl ChapterDetails {
    /// Walk `chapter.root` and build all UTF-16-indexed annotations and paragraph styles.
    pub fn build(chapter: &Chapter, offsets: &ChapterOffsets, spine_paths: &[String]) -> Self {
        let mut details = Self::default();
        details.block(
            &chapter.root,
            chapter,
            offsets,
            spine_paths,
            BlockContext::default(),
        );
        details
    }

    fn utf16_cursor(&self, offsets: &ChapterOffsets) -> u32 {
        offsets.to_utf16(self.cursor_src).unwrap_or(0)
    }

    fn image(&mut self, img: &Img, style: &Style, offsets: &ChapterOffsets, inline: bool) {
        if !inline {
            self.space = PendingSpace::default();
        }
        let (width, width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_w {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        let (height, height_pct) = match style.height {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_h {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        let max_width_pct = match style.max_width {
            Len::Pct(p) if p.is_finite() && p > 0.0 => (p / 100.0).min(1.0),
            _ => 0.0,
        };
        let float_side = match style.float {
            Float::None => 0,
            Float::Left => 1,
            Float::Right => 2,
        };
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page: img.fit_page,
            offset: self.utf16_cursor(offsets),
            inline,
            width,
            width_pct,
            height,
            height_pct,
            max_width_pct,
            float_side,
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
        ctx: BlockContext,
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
            indent: ctx.indent,
            indent_em: ctx.indent_em,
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
        });
    }

    fn rule(&mut self, style: &Style, ctx: BlockContext, offsets: &ChapterOffsets) {
        let (space_before, space_before_pct) = self.space.take();
        let border = style
            .border
            .iter()
            .find(|b| b.visible())
            .copied()
            .unwrap_or_default();
        let (width, width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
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
        let Some(LinkTarget::Chapter { path, fragment }) = chapter.links.get(link_id as usize)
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
        {
            last.end = end;
            return;
        }
        self.links.push(ChapterLink {
            start,
            end,
            spine,
            fragment: fragment.clone(),
        });
    }

    fn block(
        &mut self,
        block: &Block,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        parent: BlockContext,
    ) {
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
        let (indent, indent_em, own_indent) =
            if heading || align == TextAlign::Center || quote || list_item {
                (false, 0.0, false)
            } else {
                match style.indent {
                    Some(Len::Base(v)) if v.is_finite() => (v > 0.05, v.clamp(-6.0, 12.0), true),
                    Some(Len::Pct(v)) if v.is_finite() => {
                        let em = (v / 5.0).clamp(-6.0, 12.0);
                        (v > 0.5, em, true)
                    }
                    _ => (
                        block.paragraph || parent.indent,
                        parent.indent_em,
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
        if !reader_gap {
            self.space.margin(style.margin[0]);
        }
        let pad = |i: usize| base_len(style.padding[i]).max(0.0);
        let has_box = !rule && (style.background.is_some() || has_box_border);
        if !has_box {
            self.space.padding(pad(0));
        }
        let start_side = if own_quote {
            0.0
        } else {
            base_len(style.margin[3]).max(0.0)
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
        let ctx = BlockContext {
            heading,
            align,
            indent,
            indent_em,
            own_indent,
            word_break,
            quote,
            break_before: false,
            break_after: parent.break_after || style.break_after,
            reader_gap,
            inset_start: if rule {
                parent.inset_start
            } else {
                parent.inset_start + start_side + pad(3)
            },
            inset_end: if rule {
                parent.inset_end
            } else {
                parent.inset_end + base_len(style.margin[1]).max(0.0) + pad(1)
            },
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
        };
        match &block.kind {
            BlockKind::Image(img) => self.image(img, style, offsets, false),
            BlockKind::Rule => self.rule(style, parent, offsets),
            BlockKind::Flow => {}
        }
        let look = TextLook::of(style, false);
        for child in &block.children {
            match child {
                Child::Block(child_block) => {
                    self.block(child_block, chapter, offsets, spine_paths, ctx)
                }
                Child::Inline(items) => {
                    self.inlines(items, chapter, offsets, spine_paths, ctx, &look)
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
            if !reader_gap {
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
        ctx: BlockContext,
        look: &TextLook,
    ) {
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
                        if at_segment_start {
                            self.record_paragraph(*src, ctx, look, offsets);
                            at_segment_start = false;
                        }
                        let mut run_look = TextLook::of(&chapter.styles[*style as usize], true);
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
                    if !at_segment_start {
                        self.settle_runs(self.cursor_src, offsets);
                    }
                    self.advance_separator(&chapter.chars);
                    at_segment_start = true;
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
                    self.image(img, &chapter.styles[*style as usize], offsets, true)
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

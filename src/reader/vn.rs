//! Visual Novel (VN) reading mode: presents a book one sentence, dialogue
//! exchange, or paragraph at a time inside a calm Stage + Dialogue Card
//! layout, in either horizontal or traditional vertical (`vertical-rl`) text.
//!
//! Each slide slices the chapter's styled [`tree::Chapter`] while preserving
//! every surviving character's original `src` index in [`Chapter::chars`], then
//! lays it out lazily through [`layout::layout`]. That way East Asian line
//! breaking, ruby/pinyin, reader themes, word marks, popup dictionary lookup,
//! drag selection, quote PNG export, DuChinese spoilers, search highlights,
//! TTS and reading stats all work identically to paginated mode.

use super::anki::{closer, ends};
use super::fonts;
use super::images::{self, Images};
use super::layout::{self, ChapterLayout, Item, Params};
use super::popup;
use super::style::Len;
use super::theme::Theme;
use super::translate;
use super::tree::{self, Block, BlockKind, Chapter, Child, Img, Inline};
use super::tts;
use super::{
    Reader, Target, TextMenu, centered_note, paint_item, paint_spoiler_blur, painter_free,
};
use crate::icons;
use crate::shortcuts::ReaderAction as RA;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// Maximum length of a single quote-grouped dialogue slide before allowing a
/// sentence split inside an unclosed or very long quote.
const DIALOGUE_CAP: usize = 240;

/// Maximum cached slide layouts kept at once.
const LAYOUT_CACHE_CAP: usize = 40;

/// Large finite extent on the non-wrapping axis so a single VN slide always
/// fits on page 0 without pagination cuts (and with finite coordinates).
pub(super) const SINGLE_SLIDE_EXTENT: f32 = 100_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum ViewMode {
    #[default]
    Pages,
    Scroll,
    VisualNovel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum VnGrouping {
    #[default]
    OneSentence,
    TwoSentences,
    ThreeSentences,
    Paragraph,
}

impl VnGrouping {
    fn count(self) -> Option<usize> {
        match self {
            VnGrouping::OneSentence => Some(1),
            VnGrouping::TwoSentences => Some(2),
            VnGrouping::ThreeSentences => Some(3),
            VnGrouping::Paragraph => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum VnPlacement {
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct VnSettings {
    pub(super) grouping: VnGrouping,
    /// Keep multi-sentence quoted Chinese/Japanese dialogue together on one slide.
    pub(super) keep_dialogue: bool,
    pub(super) placement: VnPlacement,
    /// Number of softly dimmed preceding lines shown beside/above the card (0..=2).
    pub(super) context_lines: u8,
    /// Animate characters into view instead of showing slides immediately.
    pub(super) typewriter: bool,
    /// Characters revealed per second while `typewriter` is on.
    pub(super) reveal_cps: f32,
    /// Click on the card or stage advances to the next slide.
    pub(super) click_to_advance: bool,
    /// Keep the latest chapter illustration softly visible in the stage.
    pub(super) scene_illustrations: bool,
    /// Speak each slide when stepping forward and pause at the end of the slide.
    pub(super) voice_on_step: bool,
}

impl Default for VnSettings {
    fn default() -> Self {
        VnSettings {
            grouping: VnGrouping::OneSentence,
            keep_dialogue: true,
            placement: VnPlacement::Center,
            context_lines: 1,
            typewriter: true,
            reveal_cps: 50.0,
            click_to_advance: true,
            scene_illustrations: true,
            voice_on_step: false,
        }
    }
}

impl VnSettings {
    pub(super) fn slice_opts(&self) -> VnSliceOpts {
        VnSliceOpts {
            grouping: self.grouping,
            keep_dialogue: self.keep_dialogue,
        }
    }
}

/// Subset of [`VnSettings`] that affects how a chapter is cut into slides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct VnSliceOpts {
    pub(super) grouping: VnGrouping,
    pub(super) keep_dialogue: bool,
}

#[derive(Clone, Debug)]
pub(super) enum SlideKind {
    Text {
        /// Original range in [`Chapter::chars`].
        src: Range<u32>,
        /// DuChinese spoiler block ids attached directly to this slide.
        spoiler_ids: Vec<u32>,
        is_heading: bool,
        is_dialogue: bool,
    },
    Image {
        img: Img,
    },
}

#[derive(Clone, Debug)]
pub(super) struct VnSlide {
    pub(super) kind: SlideKind,
    /// Non-space, non-null text characters before this slide (matches `Position::offset`).
    pub(super) text_before: usize,
    /// Counted letters ([`Chapter::counts`]) before this slide, as in `tracker::Place::han`.
    pub(super) han_before: u32,
    /// True if a horizontal rule / scene break immediately preceded this slide.
    pub(super) scene_break: bool,
    /// Most recent chapter illustration seen at or before this slide.
    pub(super) scene_image: Option<Img>,
}

impl VnSlide {
    pub(super) fn text_src(&self) -> Option<Range<u32>> {
        match &self.kind {
            SlideKind::Text { src, .. } => Some(src.clone()),
            SlideKind::Image { .. } => None,
        }
    }

    pub(super) fn spoiler_ids(&self) -> &[u32] {
        match &self.kind {
            SlideKind::Text { spoiler_ids, .. } => spoiler_ids,
            SlideKind::Image { .. } => &[],
        }
    }

    pub(super) fn is_heading(&self) -> bool {
        matches!(
            self.kind,
            SlideKind::Text {
                is_heading: true,
                ..
            }
        )
    }

    pub(super) fn is_dialogue(&self) -> bool {
        matches!(
            self.kind,
            SlideKind::Text {
                is_dialogue: true,
                ..
            }
        )
    }

    /// Clean preview string for the Backlog drawer.
    pub(super) fn preview_text(&self, chars: &[char]) -> String {
        match &self.kind {
            SlideKind::Text { src, .. } => {
                let a = (src.start as usize).min(chars.len());
                let b = (src.end as usize).min(chars.len());
                let mut out = String::new();
                let mut prev_space = false;
                for &c in &chars[a..b] {
                    if c == '\0' || c == '\n' {
                        if !out.is_empty() && !prev_space {
                            out.push(' ');
                            prev_space = true;
                        }
                    } else {
                        out.push(c);
                        prev_space = c.is_whitespace();
                    }
                }
                out.trim().to_owned()
            }
            SlideKind::Image { .. } => "[Illustration]".to_owned(),
        }
    }
}

pub(super) struct VnChapter {
    pub(super) slides: Vec<VnSlide>,
    pub(super) text_total: usize,
    pub(super) han_total: u32,
    pub(super) anchors: HashMap<String, usize>,
    pub(super) opts: VnSliceOpts,
}

impl VnChapter {
    pub(super) fn build(ch: &Chapter, opts: VnSliceOpts) -> Arc<VnChapter> {
        let mut text_prefix = Vec::with_capacity(ch.chars.len() + 1);
        let mut han_prefix = Vec::with_capacity(ch.chars.len() + 1);
        let mut t_acc = 0usize;
        let mut h_acc = 0u32;
        text_prefix.push(0);
        han_prefix.push(0);
        for (i, &c) in ch.chars.iter().enumerate() {
            if c != '\0' && c != ' ' {
                t_acc += 1;
            }
            if ch.counts_at(i as u32, c) {
                h_acc += 1;
            }
            text_prefix.push(t_acc);
            han_prefix.push(h_acc);
        }

        let mut b = ChapterBuilder {
            ch,
            opts,
            text_prefix: &text_prefix,
            han_prefix: &han_prefix,
            slides: Vec::new(),
            anchors: HashMap::new(),
            pending_anchors: Vec::new(),
            pending_scene_break: false,
            scene_image: None,
            cur_src: 0,
        };
        b.walk_block(&ch.root, false);

        // Flush trailing anchors onto the last slide.
        if let Some(last) = b.slides.len().checked_sub(1) {
            for id in b.pending_anchors.drain(..) {
                b.anchors.entry(id).or_insert(last);
            }
        }

        let mut out = VnChapter {
            slides: b.slides,
            text_total: t_acc,
            han_total: h_acc,
            anchors: b.anchors,
            opts,
        };

        // Ensure every chapter anchor from `ch.anchors` is also resolvable.
        for (id, off, _) in &ch.anchors {
            if !out.anchors.contains_key(id) && !out.slides.is_empty() {
                let idx = out.slide_of_offset(*off);
                out.anchors.insert(id.clone(), idx);
            }
        }

        Arc::new(out)
    }

    pub(super) fn slide_offset(&self, slide: usize) -> usize {
        self.slides.get(slide).map_or(0, |s| s.text_before)
    }

    pub(super) fn slide_han(&self, slide: usize) -> u32 {
        self.slides
            .get(slide)
            .map_or(self.han_total, |s| s.han_before)
    }

    /// Slide holding character offset `offset` (in non-space chapter chars).
    pub(super) fn slide_of_offset(&self, offset: usize) -> usize {
        if self.slides.is_empty() || offset == 0 {
            return 0;
        }
        let Some(mut i) = self.slides.iter().rposition(|s| s.text_before <= offset) else {
            return 0;
        };
        // If `offset` lands on trailing zero-text image slides, stay on the first of them.
        if self.slides[i].text_before == offset && self.slides[i].text_src().is_none() {
            while i > 0
                && self.slides[i - 1].text_before == offset
                && self.slides[i - 1].text_src().is_none()
            {
                i -= 1;
            }
        }
        i
    }

    /// Slide holding character `src` in [`Chapter::chars`], or the first text
    /// slide after it; `None` past the last text slide.
    pub(super) fn slide_of_src(&self, src: u32) -> Option<usize> {
        let mut first_after = None;
        for (i, s) in self.slides.iter().enumerate() {
            if let Some(r) = s.text_src() {
                if r.contains(&src) {
                    return Some(i);
                }
                if r.start >= src && first_after.is_none() {
                    first_after = Some(i);
                }
            }
        }
        first_after
    }

    pub(super) fn slide_of_anchor(&self, id: &str) -> Option<usize> {
        self.anchors.get(id).copied()
    }

    /// First text character index of `slide` (or the next text slide's).
    pub(super) fn slide_first_src(&self, slide: usize) -> Option<u32> {
        self.slides
            .get(slide..)?
            .iter()
            .find_map(|s| s.text_src().map(|r| r.start))
    }
}

struct ChapterBuilder<'a> {
    ch: &'a Chapter,
    opts: VnSliceOpts,
    text_prefix: &'a [usize],
    han_prefix: &'a [u32],
    slides: Vec<VnSlide>,
    anchors: HashMap<String, usize>,
    pending_anchors: Vec<String>,
    pending_scene_break: bool,
    scene_image: Option<Img>,
    cur_src: usize,
}

impl<'a> ChapterBuilder<'a> {
    fn bind_anchors(&mut self, slide_idx: usize) {
        for id in self.pending_anchors.drain(..) {
            self.anchors.entry(id).or_insert(slide_idx);
        }
    }

    fn walk_block(&mut self, block: &Block, in_heading: bool) {
        if let Some(id) = &block.id {
            self.pending_anchors.push(id.clone());
        }
        // DuChinese blurred translation block: attach to the preceding text slide.
        if let Some(spoiler_id) = block.spoiler {
            self.advance_cur_src(block);
            if let Some(last) = self.slides.last_mut()
                && let SlideKind::Text { spoiler_ids, .. } = &mut last.kind
            {
                spoiler_ids.push(spoiler_id);
                return;
            }
            // No preceding text slide: skip rather than emitting a disembodied spoiler.
            return;
        }
        match &block.kind {
            BlockKind::Image(img) => {
                self.scene_image = Some(img.clone());
                let idx = self.slides.len();
                let pos = self.cur_src.min(self.ch.chars.len());
                self.slides.push(VnSlide {
                    kind: SlideKind::Image { img: img.clone() },
                    text_before: self.text_prefix[pos],
                    han_before: self.han_prefix[pos],
                    scene_break: std::mem::take(&mut self.pending_scene_break),
                    scene_image: self.scene_image.clone(),
                });
                self.bind_anchors(idx);
            }
            BlockKind::Rule => {
                self.pending_scene_break = true;
            }
            BlockKind::Flow => {
                let heading = in_heading || block.heading;
                for child in &block.children {
                    match child {
                        Child::Block(b) => self.walk_block(b, heading),
                        Child::Inline(items) => self.walk_inline(items, heading),
                    }
                }
            }
        }
    }

    fn advance_cur_src(&mut self, block: &Block) {
        for child in &block.children {
            match child {
                Child::Block(b) => self.advance_cur_src(b),
                Child::Inline(items) => {
                    if let Some(r) = inline_src_span(items) {
                        self.cur_src = self.cur_src.max(r.end as usize);
                    }
                }
            }
        }
    }

    fn walk_inline(&mut self, items: &[Inline], is_heading: bool) {
        let mut inline_anchors: Vec<(Option<u32>, String)> = Vec::new();
        let mut inline_images: Vec<Img> = Vec::new();
        let mut last_seen_src: Option<u32> = None;
        collect_inline_meta(
            items,
            &mut last_seen_src,
            &mut inline_anchors,
            &mut inline_images,
        );

        let span = inline_src_span(items);
        let has_visible_text = span.as_ref().is_some_and(|r| {
            let a = (r.start as usize).min(self.ch.chars.len());
            let b = (r.end as usize).min(self.ch.chars.len());
            self.ch.chars[a..b]
                .iter()
                .any(|c| !c.is_whitespace() && *c != '\0')
        });

        if let Some(r) = &span {
            self.cur_src = self.cur_src.max(r.end as usize);
        }

        if !has_visible_text {
            for (_, id) in inline_anchors {
                self.pending_anchors.push(id);
            }
            for img in inline_images {
                self.scene_image = Some(img.clone());
                let idx = self.slides.len();
                let pos = self.cur_src.min(self.ch.chars.len());
                self.slides.push(VnSlide {
                    kind: SlideKind::Image { img },
                    text_before: self.text_prefix[pos],
                    han_before: self.han_prefix[pos],
                    scene_break: std::mem::take(&mut self.pending_scene_break),
                    scene_image: self.scene_image.clone(),
                });
                self.bind_anchors(idx);
            }
            return;
        }

        let span = span.unwrap();
        let raw_ranges = if is_heading {
            trim_range(&self.ch.chars, span).into_iter().collect()
        } else {
            split_paragraph_sentences(&self.ch.chars, span, self.opts.keep_dialogue)
        };
        let grouped = if is_heading {
            raw_ranges
        } else {
            group_sentences(&self.ch.chars, &raw_ranges, self.opts)
        };

        let first_new = self.slides.len();
        for range in grouped {
            let a = (range.start as usize).min(self.ch.chars.len());
            let b = (range.end as usize).min(self.ch.chars.len());
            let is_dialogue = !is_heading && is_quoted_dialogue(&self.ch.chars[a..b]);
            let idx = self.slides.len();
            self.slides.push(VnSlide {
                kind: SlideKind::Text {
                    src: range,
                    spoiler_ids: Vec::new(),
                    is_heading,
                    is_dialogue,
                },
                text_before: self.text_prefix[a],
                han_before: self.han_prefix[a],
                scene_break: std::mem::take(&mut self.pending_scene_break),
                scene_image: self.scene_image.clone(),
            });
            if idx == first_new {
                self.bind_anchors(idx);
            }
        }

        // Bind any inline anchors to the slide covering their source position.
        for (src_hint, id) in inline_anchors {
            let target = src_hint
                .and_then(|s| {
                    self.slides[first_new..]
                        .iter()
                        .position(|sl| sl.text_src().is_some_and(|r| r.end > s))
                        .map(|rel| first_new + rel)
                })
                .unwrap_or(first_new);
            if target < self.slides.len() {
                self.anchors.entry(id).or_insert(target);
            } else {
                self.pending_anchors.push(id);
            }
        }
    }
}

fn inline_src_span(items: &[Inline]) -> Option<Range<u32>> {
    let mut start: Option<u32> = None;
    let mut end: u32 = 0;
    for it in items {
        match it {
            Inline::Text { text, src, .. } => {
                let len = text.chars().count() as u32;
                if len > 0 {
                    start = Some(start.map_or(*src, |s| s.min(*src)));
                    end = end.max(*src + len);
                }
            }
            Inline::Box { items: inner, .. } => {
                if let Some(r) = inline_src_span(inner) {
                    start = Some(start.map_or(r.start, |s| s.min(r.start)));
                    end = end.max(r.end);
                }
            }
            _ => {}
        }
    }
    start.map(|s| s..end)
}

fn collect_inline_meta(
    items: &[Inline],
    last_src: &mut Option<u32>,
    anchors: &mut Vec<(Option<u32>, String)>,
    images: &mut Vec<Img>,
) {
    for it in items {
        match it {
            Inline::Text { text, src, .. } => {
                let len = text.chars().count() as u32;
                if len > 0 {
                    *last_src = Some(*src + len);
                }
            }
            Inline::Anchor(id) => anchors.push((*last_src, id.clone())),
            Inline::Image { img, .. } => images.push(img.clone()),
            Inline::Box { items: inner, .. } => {
                collect_inline_meta(inner, last_src, anchors, images);
            }
            _ => {}
        }
    }
}

fn quote_close(open: char) -> Option<char> {
    Some(match open {
        '“' => '”',
        '「' => '」',
        '『' => '』',
        '‘' => '’',
        _ => return None,
    })
}

fn is_quote_open(c: char) -> bool {
    quote_close(c).is_some()
}

fn is_quote_close(c: char) -> bool {
    matches!(c, '”' | '」' | '』' | '’')
}

fn trim_range(chars: &[char], range: Range<u32>) -> Option<Range<u32>> {
    let mut a = (range.start as usize).min(chars.len());
    let mut b = (range.end as usize).min(chars.len());
    let blank = |c: char| c.is_whitespace() || c == '\0';
    while a < b && blank(chars[a]) {
        a += 1;
    }
    while b > a && blank(chars[b - 1]) {
        b -= 1;
    }
    (a < b).then_some(a as u32..b as u32)
}

/// True when a trimmed slide consists purely of quoted dialogue (e.g. `“……”`, `「……」`, `『……』`).
fn is_quoted_dialogue(slice: &[char]) -> bool {
    let (Some(&first), Some(&last)) = (slice.first(), slice.last()) else {
        return false;
    };
    if let Some(close) = quote_close(first) {
        if last == close {
            return true;
        }
        // Handle Chinese web-novel paragraphs that open `“` without closing on the same line.
        if !slice[1..].contains(&close) {
            return true;
        }
    }
    false
}

/// Split one paragraph's `Range<u32>` into display sentences without splitting
/// on commas. When `keep_dialogue` is true, multi-sentence speech inside paired
/// quotes (`“…”`, `「…」`, `『…』`, `‘…’`) stays together up to [`DIALOGUE_CAP`].
pub(super) fn split_paragraph_sentences(
    chars: &[char],
    span: Range<u32>,
    keep_dialogue: bool,
) -> Vec<Range<u32>> {
    let a0 = (span.start as usize).min(chars.len());
    let b0 = (span.end as usize).min(chars.len());
    let mut out = Vec::new();
    let mut start = a0;
    let mut i = a0;
    let mut quotes: Vec<char> = Vec::new();

    let mut flush = |from: usize, to: usize| {
        if let Some(r) = trim_range(chars, from as u32..to as u32) {
            out.push(r);
        }
    };

    while i < b0 {
        let c = chars[i];
        if c == '\0' || c == '\n' {
            flush(start, i);
            quotes.clear();
            i += 1;
            start = i;
            continue;
        }

        if keep_dialogue {
            if let Some(expected_close) = quote_close(c) {
                quotes.push(expected_close);
            } else if is_quote_close(c)
                && let Some(pos) = quotes.iter().rposition(|&q| q == c)
            {
                quotes.truncate(pos);
            }
        }

        i += 1;
        let len = i - start;

        if ends(c) {
            // Consume chained sentence enders (`？！`, `……！`) and closing quotes/brackets.
            while i < b0 && (ends(chars[i]) || closer(chars[i])) {
                let next_c = chars[i];
                if keep_dialogue
                    && is_quote_close(next_c)
                    && let Some(pos) = quotes.iter().rposition(|&q| q == next_c)
                {
                    quotes.truncate(pos);
                }
                i += 1;
            }
            if !keep_dialogue || quotes.is_empty() || len >= DIALOGUE_CAP {
                flush(start, i);
                quotes.clear();
                start = i;
            }
        } else if keep_dialogue
            && is_quote_close(c)
            && quotes.is_empty()
            && i > start + 1
            && ends(chars[i - 2])
        {
            // Closing quote right after a sentence ender inside the quote.
            while i < b0 && (ends(chars[i]) || closer(chars[i])) {
                i += 1;
            }
            flush(start, i);
            start = i;
        }
    }
    flush(start, b0);
    out
}

fn group_sentences(chars: &[char], sentences: &[Range<u32>], opts: VnSliceOpts) -> Vec<Range<u32>> {
    if sentences.is_empty() {
        return Vec::new();
    }
    let Some(n) = opts.grouping.count() else {
        // Whole paragraph on one slide.
        let full = sentences.first().unwrap().start..sentences.last().unwrap().end;
        return vec![full];
    };
    if n <= 1 {
        return sentences.to_vec();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < sentences.len() {
        let cur = &sentences[i];
        let a = (cur.start as usize).min(chars.len());
        let b = (cur.end as usize).min(chars.len());
        if opts.keep_dialogue && is_quoted_dialogue(&chars[a..b]) {
            out.push(cur.clone());
            i += 1;
            continue;
        }
        let mut end = cur.end;
        let mut taken = 1;
        while taken < n && i + taken < sentences.len() {
            let next = &sentences[i + taken];
            let na = (next.start as usize).min(chars.len());
            let nb = (next.end as usize).min(chars.len());
            if opts.keep_dialogue
                && (is_quoted_dialogue(&chars[na..nb])
                    || chars[na..nb].first().is_some_and(|&c| is_quote_open(c)))
            {
                break;
            }
            end = next.end;
            taken += 1;
        }
        out.push(cur.start..end);
        i += taken;
    }
    out
}

/// Build a lightweight [`Chapter`] containing only the content overlapping
/// `range`, while preserving every surviving character's exact original `src`
/// index in [`Chapter::chars`].
pub(super) fn slice_chapter(ch: &Chapter, range: Range<u32>) -> Chapter {
    let styles = vn_styles(&ch.styles);
    let root = prune_block_for_range(&ch.root, &range).unwrap_or_else(|| Block {
        style: ch.root.style,
        kind: BlockKind::Flow,
        children: Vec::new(),
        id: None,
        spoiler: None,
        heading: false,
        paragraph: false,
        uncounted: false,
    });
    Chapter {
        styles,
        root,
        links: ch.links.clone(),
        text_len: 0,
        han_len: 0,
        anchors: Vec::new(),
        source_anchors: Default::default(),
        chars: Vec::new(),
        spoiler_ranges: Vec::new(),
        uncounted_ranges: ch.uncounted_ranges.clone(),
        korean_sentences: None,
        korean: ch.korean,
    }
}

/// Build a lightweight [`Chapter`] containing only the attached DuChinese
/// spoiler blocks listed in `spoiler_ids`, preserving their original `src`
/// indices and `Block::spoiler` ids.
pub(super) fn slice_spoilers(ch: &Chapter, spoiler_ids: &[u32]) -> Chapter {
    let styles = vn_styles(&ch.styles);
    let root = prune_block_for_spoilers(&ch.root, spoiler_ids).unwrap_or_else(|| Block {
        style: ch.root.style,
        kind: BlockKind::Flow,
        children: Vec::new(),
        id: None,
        spoiler: None,
        heading: false,
        paragraph: false,
        uncounted: false,
    });
    Chapter {
        styles,
        root,
        links: ch.links.clone(),
        text_len: 0,
        han_len: 0,
        anchors: Vec::new(),
        source_anchors: Default::default(),
        chars: Vec::new(),
        spoiler_ranges: Vec::new(),
        uncounted_ranges: ch.uncounted_ranges.clone(),
        korean_sentences: None,
        korean: ch.korean,
    }
}

/// Adapt chapter styles for a clean VN dialogue card: remove paragraph first-line
/// indentation and clamp oversized block margins so isolated sentences sit
/// balanced inside the card while preserving fonts, emphasis, ruby, and colours.
fn vn_styles(orig: &[super::style::Style]) -> Vec<super::style::Style> {
    orig.iter()
        .map(|s| {
            let mut s = s.clone();
            s.indent = Some(Len::Base(0.0));
            s.margin = [
                clamp_vn_margin(s.margin[0]),
                Len::Base(0.0),
                clamp_vn_margin(s.margin[2]),
                Len::Base(0.0),
            ];
            s.break_before = false;
            s.break_after = false;
            s
        })
        .collect()
}

fn clamp_vn_margin(len: Len) -> Len {
    match len {
        Len::Base(v) => Len::Base(v.clamp(0.0, 0.35)),
        Len::Pct(_) | Len::Auto => Len::Base(0.0),
    }
}

fn prune_block_for_range(block: &Block, range: &Range<u32>) -> Option<Block> {
    if block.spoiler.is_some() {
        return None;
    }
    if !matches!(block.kind, BlockKind::Flow) {
        return None;
    }
    let mut children = Vec::new();
    for child in &block.children {
        match child {
            Child::Block(b) => {
                if let Some(pruned) = prune_block_for_range(b, range) {
                    children.push(Child::Block(pruned));
                }
            }
            Child::Inline(items) => {
                let pruned = prune_inlines(items, range);
                if !pruned.is_empty() {
                    children.push(Child::Inline(pruned));
                }
            }
        }
    }
    if children.is_empty() {
        return None;
    }
    Some(Block {
        style: block.style,
        kind: BlockKind::Flow,
        children,
        id: None,
        spoiler: None,
        heading: block.heading,
        paragraph: block.paragraph,
        uncounted: block.uncounted,
    })
}

fn prune_inlines(items: &[Inline], range: &Range<u32>) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        match &items[i] {
            Inline::Text {
                text,
                style,
                link,
                src,
            } => {
                if let Some(sliced) = slice_text_run(text, *src, range) {
                    out.push(Inline::Text {
                        text: sliced.1,
                        style: *style,
                        link: *link,
                        src: sliced.0,
                    });
                }
                i += 1;
            }
            Inline::RubyStart { annotation, style } => {
                // Collect ruby body until matching RubyEnd; keep only if base text survives.
                let start_i = i;
                i += 1;
                let mut body = Vec::new();
                while i < items.len() && !matches!(items[i], Inline::RubyEnd) {
                    body.push(items[i].clone());
                    i += 1;
                }
                if i < items.len() {
                    i += 1; // consume RubyEnd
                }
                let pruned_body = prune_inlines(&body, range);
                if !pruned_body.is_empty() {
                    out.push(Inline::RubyStart {
                        annotation: annotation.clone(),
                        style: *style,
                    });
                    out.extend(pruned_body);
                    out.push(Inline::RubyEnd);
                }
                let _ = start_i;
            }
            Inline::Box {
                items: inner,
                style,
                link,
            } => {
                let pruned_inner = prune_inlines(inner, range);
                if !pruned_inner.is_empty() {
                    out.push(Inline::Box {
                        items: pruned_inner,
                        style: *style,
                        link: *link,
                    });
                }
                i += 1;
            }
            Inline::Break => {
                if !out.is_empty() && !matches!(out.last(), Some(Inline::Break)) {
                    // Only keep a break if later items survive (trimmed below).
                    out.push(Inline::Break);
                }
                i += 1;
            }
            Inline::Image { .. } | Inline::Anchor(_) | Inline::RubyEnd => {
                i += 1;
            }
        }
    }
    while matches!(out.last(), Some(Inline::Break)) {
        out.pop();
    }
    out
}

fn slice_text_run(text: &str, src: u32, range: &Range<u32>) -> Option<(u32, String)> {
    let char_len = text.chars().count() as u32;
    let run_end = src + char_len;
    let a = range.start.max(src);
    let b = range.end.min(run_end);
    if a >= b {
        return None;
    }
    let skip = (a - src) as usize;
    let take = (b - a) as usize;
    let sub: String = text.chars().skip(skip).take(take).collect();
    (!sub.is_empty()).then_some((a, sub))
}

fn prune_block_for_spoilers(block: &Block, spoiler_ids: &[u32]) -> Option<Block> {
    if let Some(id) = block.spoiler {
        return spoiler_ids.contains(&id).then(|| block.clone());
    }
    if !matches!(block.kind, BlockKind::Flow) {
        return None;
    }
    let mut children = Vec::new();
    for child in &block.children {
        if let Child::Block(b) = child
            && let Some(pruned) = prune_block_for_spoilers(b, spoiler_ids)
        {
            children.push(Child::Block(pruned));
        }
    }
    if children.is_empty() {
        return None;
    }
    Some(Block {
        style: block.style,
        kind: BlockKind::Flow,
        children,
        id: None,
        spoiler: None,
        heading: false,
        paragraph: false,
        uncounted: false,
    })
}

/// Cached layout for one VN slide (its main text plus optional horizontal
/// DuChinese spoiler block).
#[derive(Clone)]
pub(super) struct SlideLayout {
    pub(super) main: Arc<ChapterLayout>,
    pub(super) spoiler: Option<Arc<ChapterLayout>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct SlideLayoutKey {
    spine: usize,
    slide: usize,
    /// Differentiates active card width/height from ghost context width/height.
    variant: u8,
    width_bits: u32,
    height_bits: u32,
    size_bits: u32,
    line_spacing_bits: u32,
    fonts: (String, String, String),
    body_weight: Option<u16>,
    serif_default: bool,
    dark: bool,
    vertical: bool,
    text_rgba: [u8; 4],
    link_rgba: [u8; 4],
    rule_rgba: [u8; 4],
    page_rgba: [u8; 4],
}

/// Typewriter reveal animation state for the active VN slide.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RevealState {
    pub(super) spine: usize,
    pub(super) slide: usize,
    pub(super) started_at: f64,
    pub(super) finished: bool,
}

impl RevealState {
    pub(super) fn start(&mut self, spine: usize, slide: usize, now: f64, instant: bool) {
        self.spine = spine;
        self.slide = slide;
        self.started_at = now;
        self.finished = instant;
    }

    pub(super) fn finish(&mut self) {
        self.finished = true;
    }

    /// Number of characters currently visible, or `None` if fully revealed.
    pub(super) fn visible_chars(
        &mut self,
        now: f64,
        total_chars: usize,
        settings: &VnSettings,
    ) -> Option<usize> {
        if self.finished || !settings.typewriter || total_chars == 0 {
            self.finished = true;
            return None;
        }
        let cps = settings.reveal_cps.clamp(15.0, 120.0) as f64;
        let elapsed = (now - self.started_at).max(0.0);
        let n = (elapsed * cps).floor() as usize + 1;
        if n >= total_chars {
            self.finished = true;
            None
        } else {
            Some(n)
        }
    }
}

/// All runtime Visual Novel mode state owned by [`super::Reader`].
#[derive(Default)]
pub(super) struct VnState {
    chapters: HashMap<usize, Arc<VnChapter>>,
    layouts: HashMap<SlideLayoutKey, (u64, SlideLayout)>,
    /// Font-atlas epoch the cached slide layouts belong to.
    atlas_epoch: u64,
    tick: u64,
    pub(super) slide: usize,
    pub(super) reveal: RevealState,
    /// When a chapter target resolves, animate the new slide if we stepped forward.
    pub(super) animate_next: bool,
    pub(super) backlog_open: bool,
    /// Just opened Backlog this frame: scroll to bottom once.
    pub(super) backlog_scroll_bottom: bool,
    /// Hide the dialogue card (`H`) to view an illustration clearly.
    pub(super) card_hidden: bool,
    /// Scroll offset inside the card when an unusually long paragraph overflows.
    card_scroll: f32,
    /// Which `(spine, slide)` `card_scroll` belongs to.
    card_scroll_key: (usize, usize),
    /// Mouse wheel scrolled an overflowing card this frame (do not turn slides).
    pub(super) wheel_consumed: bool,
}

impl VnState {
    pub(super) fn invalidate_layouts(&mut self) {
        self.layouts.clear();
    }

    pub(super) fn invalidate_chapters(&mut self) {
        self.chapters.clear();
        self.layouts.clear();
    }

    pub(super) fn cached_chapter(&self, spine: usize, opts: VnSliceOpts) -> Option<Arc<VnChapter>> {
        self.chapters
            .get(&spine)
            .filter(|c| c.opts == opts)
            .cloned()
    }

    /// Get or build the [`VnChapter`] for `spine` under `opts`.
    pub(super) fn chapter(
        &mut self,
        spine: usize,
        ch: &Chapter,
        opts: VnSliceOpts,
    ) -> Arc<VnChapter> {
        if let Some(existing) = self.chapters.get(&spine)
            && existing.opts == opts
        {
            return existing.clone();
        }
        let built = VnChapter::build(ch, opts);
        self.chapters.insert(spine, built.clone());
        // Keep the open chapter and its neighbours.
        self.chapters
            .retain(|k, _| (*k as isize - spine as isize).abs() <= 2);
        // Cached slide layouts for this spine may refer to old slide indices.
        self.layouts.retain(|k, _| k.spine != spine);
        built
    }

    /// Get or lazily lay out `slide_idx` of `spine`.
    /// `variant`: `0` = active card, `1` = ghost context.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slide_layout(
        &mut self,
        ctx: &egui::Context,
        spine: usize,
        slide_idx: usize,
        variant: u8,
        ch: &Chapter,
        slide: &VnSlide,
        params: &Params,
        spoiler_params: Option<&Params>,
        images: &mut Images,
    ) -> Option<SlideLayout> {
        let src = slide.text_src()?;
        let epoch = super::fonts::atlas_epoch(ctx);
        if self.atlas_epoch != epoch {
            self.layouts.clear();
            self.atlas_epoch = epoch;
        }
        let key = SlideLayoutKey {
            spine,
            slide: slide_idx,
            variant,
            width_bits: params.content_w.to_bits(),
            height_bits: params.page_h.to_bits(),
            size_bits: params.base.to_bits(),
            line_spacing_bits: params.line_spacing.to_bits(),
            fonts: params.fonts.key.clone(),
            body_weight: params.fonts.body_weight,
            serif_default: params.serif_default,
            dark: params.dark,
            vertical: params.vertical,
            text_rgba: params.text.to_array(),
            link_rgba: params.link.to_array(),
            rule_rgba: params.rule.to_array(),
            page_rgba: params.page.to_array(),
        };
        if let Some((used, sl)) = self.layouts.get_mut(&key) {
            self.tick += 1;
            *used = self.tick;
            return Some(sl.clone());
        }

        let sliced = slice_chapter(ch, src);
        let main = Arc::new(ctx.fonts_mut(|f| layout::layout(&sliced, params, f, images)));

        let spoiler = if variant == 0 && !slide.spoiler_ids().is_empty() {
            let sp_params = spoiler_params.unwrap_or(params);
            let sp_ch = slice_spoilers(ch, slide.spoiler_ids());
            let sp_layout =
                Arc::new(ctx.fonts_mut(|f| layout::layout(&sp_ch, sp_params, f, images)));
            (!sp_layout.pages.is_empty()).then_some(sp_layout)
        } else {
            None
        };

        let sl = SlideLayout { main, spoiler };
        if self.layouts.len() >= LAYOUT_CACHE_CAP
            && let Some(oldest) = self
                .layouts
                .iter()
                .min_by_key(|(_, (u, _))| *u)
                .map(|(k, _)| k.clone())
        {
            self.layouts.remove(&oldest);
        }
        self.tick += 1;
        self.layouts.insert(key, (self.tick, sl.clone()));
        Some(sl)
    }
}

/// A laid-out text surface visible in the VN viewport (active card, spoiler
/// footer, or ghost context line) used for unified pointer hit-testing.
struct HitSurface {
    layout: Arc<ChapterLayout>,
    off: Vec2,
    clip: Rect,
    is_ghost: bool,
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn fit_image_rect(container: Rect, dims: [u32; 2]) -> Rect {
    let (iw, ih) = (dims[0].max(1) as f32, dims[1].max(1) as f32);
    let scale = (container.width() / iw).min(container.height() / ih);
    let size = vec2(iw * scale, ih * scale);
    Rect::from_center_size(container.center(), size)
}

fn paint_stage_image(
    images: &mut Images,
    th: &Theme,
    painter: &egui::Painter,
    path: &str,
    container: Rect,
    tint: Color32,
    framed: bool,
) -> Option<Rect> {
    if container.width() < 24.0 || container.height() < 24.0 {
        return None;
    }
    let dims = images.dims(path)?;
    let r = fit_image_rect(container, dims);
    let ppp = painter.ctx().pixels_per_point();
    let px = [
        (r.width() * ppp).ceil().max(1.0) as u32,
        (r.height() * ppp).ceil().max(1.0) as u32,
    ];
    if framed {
        let shadow = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(if th.dark { 100 } else { 32 }),
        };
        painter.add(shadow.as_shape(r, 6));
    }
    match images.texture(painter.ctx(), path, px) {
        images::TexState::Ready(id) => {
            painter.image(id, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tint);
            if framed {
                painter.rect_stroke(
                    r,
                    2.0,
                    Stroke::new(1.0, th.muted.gamma_multiply(0.28)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        images::TexState::Pending | images::TexState::Failed => {
            painter.rect_filled(r, 6.0, th.bar.gamma_multiply(0.6));
        }
    }
    Some(r)
}

fn draw_vn_card_surface(painter: &egui::Painter, th: &Theme, r: Rect) {
    let shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(if th.dark { 115 } else { 36 }),
    };
    painter.add(shadow.as_shape(r, 14));
    painter.rect_filled(r, 14.0, th.page);
    painter.rect_stroke(
        r,
        14.0,
        Stroke::new(
            1.0,
            th.muted.gamma_multiply(if th.dark { 0.24 } else { 0.30 }),
        ),
        egui::StrokeKind::Inside,
    );
}

impl Reader {
    /// Get the open chapter and its VN slide index if the chapter tree is ready.
    pub(super) fn vn_chapter(&mut self, spine: usize) -> Option<(Arc<Chapter>, Arc<VnChapter>)> {
        let ch = self.chapter(spine)?;
        let vn = self.vn.chapter(spine, &ch, self.settings.vn.slice_opts());
        Some((ch, vn))
    }

    /// Transition cleanly between Paginated and Visual Novel reading modes while
    /// keeping the exact reading position and avoiding phantom reading stats.
    pub(super) fn on_view_mode_changed(&mut self, from: ViewMode) {
        let to = self.settings.view_mode;
        if from == to {
            return;
        }
        self.vn.backlog_open = false;
        self.vn.card_hidden = false;
        self.vn.animate_next = false;
        self.selection = None;
        self.selection_anchor = None;
        self.close_dict_next = true;
        self.translator.close();
        self.tracker.jumped();

        let src = match from {
            ViewMode::Pages => self
                .layouts
                .get(&self.spine)
                .and_then(|l| l.page_first_src(self.page)),
            ViewMode::Scroll => self
                .layouts
                .get(&self.spine)
                .and_then(|l| l.flow_first_src_at_y(self.scroll_state.y)),
            ViewMode::VisualNovel => self
                .vn
                .cached_chapter(self.spine, self.settings.vn.slice_opts())
                .and_then(|vn| vn.slide_first_src(self.vn.slide)),
        };
        // Read aloud with the view following it: open at the sentence heard
        // (not the page's or card's start), so the new view keeps following.
        let spoken = (self.tts.active() && self.tts.last_visible)
            .then(|| self.tts.at())
            .flatten()
            .filter(|(spine, _)| *spine == self.spine)
            .map(|(_, r)| r.start);
        self.target = Some(match (spoken, src) {
            (Some(spoken), _) => {
                self.tts.last_visible = true;
                self.tts.last_at = None;
                Target::Src(spoken)
            }
            (None, Some(src)) => Target::ReflowSrc {
                offset: self.offset,
                src,
            },
            (None, None) => Target::Offset(self.offset),
        });
        self.vn_fit_reading_stop(spoken.or(src));
    }

    /// Fit the reading under way to the view: in Visual Novel mode with
    /// "Speak each line and wait", stop at the end of the card holding the
    /// sentence heard (or, before one is, character `src` of this chapter);
    /// otherwise read on.
    pub(super) fn vn_fit_reading_stop(&mut self, src: Option<u32>) {
        if !self.tts.active() {
            return;
        }
        if self.settings.view_mode != ViewMode::VisualNovel || !self.settings.vn.voice_on_step {
            self.tts.set_stop_at(None);
            return;
        }
        let Some((spine, src)) = self
            .tts
            .at()
            .map(|(spine, r)| (spine, r.start))
            .or(src.map(|src| (self.spine, src)))
        else {
            return;
        };
        let Some((_, vn)) = self.vn_chapter(spine) else {
            return;
        };
        if let Some(end) = vn
            .slide_of_src(src)
            .and_then(|i| vn.slides.get(i))
            .and_then(|s| s.text_src())
        {
            self.tts.set_stop_at(Some((spine, end.end)));
        }
    }

    /// Keep the exact slide when VN grouping/dialogue-splitting settings change.
    pub(super) fn on_vn_slice_opts_changed(&mut self, prev_opts: VnSliceOpts) {
        let src = self
            .vn
            .cached_chapter(self.spine, prev_opts)
            .and_then(|vn| vn.slide_first_src(self.vn.slide));
        self.vn.invalidate_chapters();
        self.vn.animate_next = false;
        self.tracker.jumped();
        self.target = Some(match src {
            Some(src) => Target::ReflowSrc {
                offset: self.offset,
                src,
            },
            None => Target::Offset(self.offset),
        });
    }

    /// Advance in Visual Novel mode: first restores a hidden card, then finishes
    /// an in-progress typewriter reveal, otherwise moves to the next slide.
    pub(super) fn vn_next(&mut self, now: f64) {
        if self.vn.card_hidden {
            self.vn.card_hidden = false;
            return;
        }
        if self.settings.vn.typewriter && !self.vn.reveal.finished {
            self.vn.reveal.finish();
            return;
        }
        let Some((_, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        self.forward = true;
        self.turned_at = now;
        self.tracker.turned();
        if self.vn.slide + 1 < vn.slides.len() {
            self.vn.slide += 1;
            self.offset = vn.slide_offset(self.vn.slide);
            self.vn.reveal.start(self.spine, self.vn.slide, now, false);
            self.sync_position(false);
            self.vn_maybe_voice_slide(&vn, self.vn.slide);
            return;
        }
        if self.spine + 1 < self.epub.spine.len() {
            self.vn.animate_next = true;
            self.go_chapter(self.spine + 1, Target::Offset(0));
            if self.peek.is_none() {
                self.position_needs_save = true;
            }
        } else if self.peek.is_none() {
            self.stats_finish();
        }
    }

    /// Step backward in Visual Novel mode (always instant reveal).
    pub(super) fn vn_prev(&mut self, now: f64) {
        if self.vn.card_hidden {
            self.vn.card_hidden = false;
            return;
        }
        let Some((_, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        self.forward = false;
        self.turned_at = now;
        self.tracker.turned();
        if self.vn.slide > 0 {
            self.vn.slide -= 1;
            self.offset = vn.slide_offset(self.vn.slide);
            self.vn.reveal.start(self.spine, self.vn.slide, now, true);
            self.sync_position(false);
            return;
        }
        if self.spine > 0 {
            self.vn.animate_next = false;
            self.go_chapter(self.spine - 1, Target::Last);
            if self.peek.is_none() {
                self.position_needs_save = true;
            }
        }
    }

    /// Jump to a specific slide in the current chapter (from ghost context or Backlog).
    pub(super) fn vn_jump_slide(&mut self, target_slide: usize, now: f64) {
        let Some((_, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        if vn.slides.is_empty() {
            return;
        }
        let idx = target_slide.min(vn.slides.len() - 1);
        self.turned_at = now;
        self.forward = idx > self.vn.slide;
        if idx < self.vn.slide {
            // Deduct backward characters into debt so re-reading doesn't double-count.
            self.tracker.turned();
        } else {
            self.tracker.jumped();
        }
        self.vn.slide = idx;
        self.offset = vn.slide_offset(idx);
        self.vn.reveal.start(self.spine, idx, now, true);
        self.sync_position(false);
    }

    pub(super) fn vn_home(&mut self, now: f64) {
        self.turned_at = now;
        self.tracker.jumped();
        self.target = None;
        self.vn.slide = 0;
        self.offset = 0;
        self.vn.reveal.start(self.spine, 0, now, true);
        self.sync_position(true);
    }

    pub(super) fn vn_end(&mut self, now: f64) {
        let Some((_, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        if vn.slides.is_empty() {
            return;
        }
        let last = vn.slides.len() - 1;
        self.turned_at = now;
        self.tracker.jumped();
        self.target = None;
        self.vn.slide = last;
        self.offset = vn.slide_offset(last);
        self.vn.reveal.start(self.spine, last, now, true);
        self.sync_position(true);
    }

    fn vn_maybe_voice_slide(&mut self, vn: &VnChapter, slide_idx: usize) {
        if !self.settings.vn.voice_on_step {
            return;
        }
        if !self.tts.can_speak(self.spine, &self.tts_settings) {
            return;
        }
        if let Some(src) = vn.slides.get(slide_idx).and_then(|s| s.text_src()) {
            self.tts
                .play_until(self.spine, src.start, src.end, &self.tts_settings);
        }
    }

    /// Replay the current VN slide's audio (`R` or replay icon).
    pub(super) fn vn_replay_slide(&mut self) {
        let Some((_, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        if let Some(src) = vn.slides.get(self.vn.slide).and_then(|s| s.text_src()) {
            self.peek_keep();
            self.tts
                .play_until(self.spine, src.start, src.end, &self.tts_settings);
        }
    }

    /// Toggle the current slide's DuChinese spoiler, or translate the current
    /// slide with the local LLM (`T` or translate icon).
    pub(super) fn vn_translate_or_spoiler(&mut self, ctx: &egui::Context, anchor_pos: Pos2) {
        let Some((ch, vn)) = self.vn_chapter(self.spine) else {
            return;
        };
        let Some(slide) = vn.slides.get(self.vn.slide) else {
            return;
        };
        let spoilers = slide.spoiler_ids();
        if !spoilers.is_empty() {
            let all_open = spoilers
                .iter()
                .all(|&id| self.revealed_spoilers.contains(&(self.spine, id)));
            for &id in spoilers {
                if all_open {
                    self.revealed_spoilers.remove(&(self.spine, id));
                } else {
                    self.revealed_spoilers.insert((self.spine, id));
                }
            }
            return;
        }
        if !hanstat::llm::supported() {
            return;
        }
        if let Some(range) = slide.text_src() {
            let sentences = tts::sentences_of(&ch);
            if let Some(req) =
                translate::build_request(&ch, self.spine, range, &sentences, anchor_pos)
            {
                self.close_dict_next = true;
                self.translator.start(req, ctx);
            }
        }
    }

    /// Follow continuous read-aloud TTS in VN mode (skipped when `voice_on_step`
    /// is enabled so manual stepping stays in control).
    fn follow_reading_vn(&mut self, vn: &VnChapter, now: f64) -> Option<(usize, u32)> {
        if self.settings.vn.voice_on_step {
            return None;
        }
        let (spine, r) = self.tts.at()?;
        let target_slide = (spine == self.spine)
            .then(|| vn.slide_of_src(r.start))
            .flatten();
        let visible = target_slide == Some(self.vn.slide);
        let key = (spine, r.start);
        if self.tts.last_at == Some(key) {
            self.tts.last_visible = visible;
            return None;
        }
        self.tts.last_at = Some(key);
        if !self.tts.last_visible || visible {
            self.tts.last_visible = visible;
            return None;
        }
        self.tts.last_visible = true;
        self.turned_at = now;
        if spine != self.spine {
            self.vn.animate_next = true;
            return Some((spine, r.start));
        }
        if let Some(idx) = target_slide {
            self.forward = idx > self.vn.slide;
            self.tracker.turned();
            self.vn.slide = idx;
            self.offset = vn.slide_offset(idx);
            self.vn.reveal.start(self.spine, idx, now, !self.forward);
            self.sync_position(false);
        }
        None
    }

    /// Draw the entire Visual Novel viewport inside the reader's `CentralPanel`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_vn(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        th: &Theme,
        area: Rect,
        now: f64,
        menus_open: bool,
        popup_was_open: bool,
        text_input_busy: bool,
        lookup_key: popup::LookupKey,
        key_held: bool,
        text_menu_id: egui::Id,
        text_menu_open: bool,
        play_page: bool,
        app_dict: &mut super::AppDict,
    ) {
        self.vn.wheel_consumed = false;
        #[cfg(test)]
        {
            self.probe.vn_card = None;
            self.probe.vn_backlog_btn = None;
            self.probe.sides.clear();
        }
        let Some(fonts) = self.fonts_ready(ctx) else {
            centered_note(ui, area, "Loading fonts…");
            return;
        };
        let Some((ch, vn)) = self.vn_chapter(self.spine) else {
            centered_note(ui, area, "Opening…");
            return;
        };

        // Resolve pending chapter/search/mode-switch target.
        if let Some(t) = self.target.take() {
            if vn.slides.is_empty() {
                let n = self.epub.spine.len();
                if self.forward && self.spine + 1 < n {
                    self.go_chapter(self.spine + 1, Target::Offset(0));
                    if self.peek.is_none() {
                        self.position_needs_save = true;
                    }
                } else if !self.forward && self.spine > 0 {
                    self.go_chapter(self.spine - 1, Target::Last);
                    if self.peek.is_none() {
                        self.position_needs_save = true;
                    }
                }
                ctx.request_repaint();
                return;
            }
            self.vn.slide = match &t {
                Target::Offset(o) => vn.slide_of_offset(*o),
                Target::ReflowSrc { offset, src } => vn
                    .slide_of_src(*src)
                    .unwrap_or_else(|| vn.slide_of_offset(*offset)),
                Target::Src(s) => vn.slide_of_src(*s).unwrap_or(vn.slides.len() - 1),
                Target::Anchor(a) => vn.slide_of_anchor(a).unwrap_or(0),
                Target::Last => vn.slides.len() - 1,
            };
            self.offset = match t {
                Target::Offset(o) | Target::ReflowSrc { offset: o, .. } => o.min(vn.text_total),
                Target::Src(_) | Target::Anchor(_) | Target::Last => vn.slide_offset(self.vn.slide),
            };
            let animate = std::mem::take(&mut self.vn.animate_next);
            self.vn
                .reveal
                .start(self.spine, self.vn.slide, now, !animate);
            if animate {
                self.vn_maybe_voice_slide(&vn, self.vn.slide);
            }
            if self.peek.is_none() {
                let flush = std::mem::take(&mut self.position_needs_save);
                self.sync_position(flush);
            }
        }

        if vn.slides.is_empty() {
            centered_note(ui, area, "Empty chapter");
            return;
        }
        self.vn.slide = self.vn.slide.min(vn.slides.len() - 1);
        if self.vn.reveal.spine != self.spine || self.vn.reveal.slide != self.vn.slide {
            self.vn.reveal.start(self.spine, self.vn.slide, now, true);
        }
        if self.vn.card_scroll_key != (self.spine, self.vn.slide) {
            self.vn.card_scroll = 0.0;
            self.vn.card_scroll_key = (self.spine, self.vn.slide);
        }

        self.stats_place_vn(&vn, self.vn.slide);
        let slide_idx = self.vn.slide;
        let slide = &vn.slides[slide_idx];
        self.tts.page_src = slide
            .text_src()
            .map(|r| r.start)
            .or_else(|| vn.slide_first_src(slide_idx))
            .unwrap_or(0);
        self.tts.page_end = vn
            .slides
            .get(slide_idx + 1)
            .and_then(|s| s.text_src())
            .map_or(u32::MAX, |r| r.start);
        if play_page {
            self.peek_keep();
            if self.settings.vn.voice_on_step {
                if let Some(src) = slide.text_src() {
                    self.tts
                        .play_until(self.spine, src.start, src.end, &self.tts_settings);
                }
            } else {
                let src = self.tts.page_src;
                self.tts.play_from(self.spine, src, &self.tts_settings);
            }
        }

        let vertical = self.settings.vertical;
        let base = self.settings.size;
        let footer_h = 34.0;
        let top_pad = 14.0;
        let stage = Rect::from_min_max(
            pos2(area.left(), area.top() + top_pad),
            pos2(
                area.right(),
                (area.bottom() - footer_h).max(area.top() + 120.0),
            ),
        );

        let pad_x = (base * 1.55 * self.settings.margins).clamp(18.0, 52.0);
        let pad_y = (base * 1.25 * self.settings.margins).clamp(16.0, 42.0);
        let horiz_max_card_w = (stage.width() - 48.0).max(240.0);
        let default_card_w = (base * 34.0 + 2.0 * pad_x).clamp(260.0, horiz_max_card_w);
        let card_w_horiz = self
            .settings
            .page_width
            .map_or(default_card_w, |w| w.clamp(240.0, horiz_max_card_w));
        let inner_w_horiz = (card_w_horiz - 2.0 * pad_x).max(base * 6.0);

        let vert_max_h = match self.settings.vn.placement {
            VnPlacement::Center => (stage.height() - 64.0).max(160.0),
            VnPlacement::Bottom => (stage.height() * 0.44).clamp(150.0, stage.height() - 48.0),
        };
        let default_col_h = match self.settings.vn.placement {
            VnPlacement::Center => (base * 22.0 + 2.0 * pad_y).min(vert_max_h),
            VnPlacement::Bottom => (base * 14.0 + 2.0 * pad_y).min(vert_max_h),
        };
        let card_h_vert_outer = self
            .settings
            .page_height
            .map_or(default_col_h, |h| h.clamp(140.0, vert_max_h));
        let col_h_vert = ((card_h_vert_outer - 2.0 * pad_y) / base).floor().max(5.0) * base;

        let main_params = Params {
            base,
            content_w: if vertical {
                SINGLE_SLIDE_EXTENT
            } else {
                inner_w_horiz
            },
            page_h: if vertical {
                col_h_vert
            } else {
                SINGLE_SLIDE_EXTENT
            },
            line_spacing: self.settings.line_spacing,
            paragraph_spacing: None,
            squeeze_punct: self.settings.squeeze_punct,
            latin_gap: self.settings.latin_gap,
            fonts: fonts.clone(),
            serif_default: !self.settings.sans_default,
            text: th.ink,
            link: th.accent,
            rule: th.muted,
            page: th.page,
            dark: th.dark,
            vertical,
            popup: None,
            ko_breaks: self.settings.ko_breaks,
            ko_indent: Default::default(),
        };
        // Keep `self.params` populated so the dictionary popup can render glossaries!
        self.params = Some(Params {
            content_w: inner_w_horiz,
            page_h: stage.height().max(200.0),
            vertical: false,
            ..main_params.clone()
        });

        let spoiler_params = Params {
            content_w: if vertical {
                (stage.width() * 0.55).clamp(240.0, 560.0)
            } else {
                inner_w_horiz
            },
            page_h: SINGLE_SLIDE_EXTENT,
            vertical: false,
            ..main_params.clone()
        };

        // Main slide layout (if text slide).
        let active_layout = self.vn.slide_layout(
            ctx,
            self.spine,
            slide_idx,
            0,
            &ch,
            slide,
            &main_params,
            Some(&spoiler_params),
            &mut self.images,
        );

        // Compute card geometry and stage interaction area.
        let resp = ui.interact(
            area,
            egui::Id::unique("reader-vn-stage"),
            egui::Sense::click_and_drag(),
        );
        let primary_click = resp.clicked_by(egui::PointerButton::Primary);
        let secondary_click = resp.clicked_by(egui::PointerButton::Secondary);

        let spoken_chapter = if self.peek.is_none()
            && !text_input_busy
            && !resp.is_pointer_button_down_on()
            && !primary_click
            && !secondary_click
        {
            self.follow_reading_vn(&vn, now)
        } else {
            None
        };

        let is_image_slide = matches!(slide.kind, SlideKind::Image { .. });
        let has_ambient_cg =
            !is_image_slide && self.settings.vn.scene_illustrations && slide.scene_image.is_some();

        // Compute the Dialogue Card rect (for Text slides when not hidden).
        let (card_rect, text_rect, spoiler_rect, content_overflow) = if let Some(sl) =
            &active_layout
        {
            let sp_h = sl.spoiler.as_ref().map_or(0.0, |s| s.flow_height() + 18.0);
            if vertical {
                let cols_w = sl.main.flow_height().max(base);
                let min_card_w = (base * 10.0 + 2.0 * pad_x).min(stage.width() - 48.0);
                let max_card_w = (stage.width() - 56.0).min(base * 38.0).max(min_card_w);
                let sp_min_w = if sl.spoiler.is_some() {
                    (base * 18.0 + 2.0 * pad_x).min(max_card_w)
                } else {
                    0.0
                };
                let want_w = (cols_w + 2.0 * pad_x).max(min_card_w).max(sp_min_w);
                let card_w = want_w.min(max_card_w);
                let card_h = (col_h_vert + 2.0 * pad_y + sp_h).min(stage.height() - 24.0);
                let x0 = stage.center().x - card_w * 0.5;
                let y0 = match self.settings.vn.placement {
                    VnPlacement::Center => (stage.center().y - card_h * 0.52).clamp(
                        stage.top() + 26.0,
                        (stage.bottom() - card_h - 8.0).max(stage.top() + 26.0),
                    ),
                    VnPlacement::Bottom => (stage.bottom() - card_h - 10.0).max(stage.top() + 26.0),
                };
                let cr = Rect::from_min_size(pos2(x0, y0), vec2(card_w, card_h));
                let tr = Rect::from_min_max(
                    pos2(cr.left() + pad_x, cr.top() + pad_y),
                    pos2(
                        cr.right() - pad_x,
                        (cr.bottom() - pad_y - sp_h).max(cr.top() + pad_y + base),
                    ),
                );
                let sr = sl.spoiler.as_ref().map(|_| {
                    Rect::from_min_max(
                        pos2(cr.left() + pad_x, tr.bottom() + 12.0),
                        pos2(cr.right() - pad_x, cr.bottom() - pad_y * 0.65),
                    )
                });
                let overflow = (cols_w - tr.width()).max(0.0);
                (Some(cr), Some(tr), sr, overflow)
            } else {
                let body_h = sl.main.flow_height().max(base * 1.4);
                let min_card_h = base * 3.6 + 2.0 * pad_y;
                let max_card_h = match self.settings.vn.placement {
                    VnPlacement::Center => {
                        (stage.height() * 0.68).max(min_card_h.min(stage.height() - 32.0))
                    }
                    VnPlacement::Bottom => {
                        (stage.height() * 0.44).max(min_card_h.min(stage.height() - 32.0))
                    }
                };
                let want_h = (body_h + sp_h + 2.0 * pad_y).max(min_card_h);
                let card_h = want_h.min(max_card_h);
                let x0 = stage.center().x - card_w_horiz * 0.5;
                let y0 = match self.settings.vn.placement {
                    VnPlacement::Center => (stage.center().y - card_h * 0.52).clamp(
                        stage.top() + 28.0,
                        (stage.bottom() - card_h - 8.0).max(stage.top() + 28.0),
                    ),
                    VnPlacement::Bottom => (stage.bottom() - card_h - 10.0).max(stage.top() + 28.0),
                };
                let cr = Rect::from_min_size(pos2(x0, y0), vec2(card_w_horiz, card_h));
                let tr = Rect::from_min_max(
                    pos2(cr.left() + pad_x, cr.top() + pad_y),
                    pos2(
                        cr.right() - pad_x,
                        (cr.bottom() - pad_y - sp_h).max(cr.top() + pad_y + base),
                    ),
                );
                let sr = sl.spoiler.as_ref().map(|_| {
                    Rect::from_min_max(
                        pos2(cr.left() + pad_x, tr.bottom() + 12.0),
                        pos2(cr.right() - pad_x, cr.bottom() - pad_y * 0.65),
                    )
                });
                let overflow = (body_h - tr.height()).max(0.0);
                (Some(cr), Some(tr), sr, overflow)
            }
        } else {
            (None, None, None, 0.0)
        };

        if content_overflow <= 0.5 {
            self.vn.card_scroll = 0.0;
        } else {
            self.vn.card_scroll = self.vn.card_scroll.clamp(0.0, content_overflow);
        }

        // Collect all interactive text surfaces (active card, spoiler, ghost lines).
        let mut surfaces: Vec<HitSurface> = Vec::new();
        let mut ghost_entries: Vec<(usize, Arc<ChapterLayout>, Vec2, Rect)> = Vec::new();

        // Prepare Ghost Context Lines first so Bottom-placement ambient CGs
        // frame cleanly above them without overlapping.
        let ctx_count = if self.vn.card_hidden || is_image_slide {
            0
        } else {
            self.settings.vn.context_lines.min(2) as usize
        };
        let mut ghost_top_y = card_rect.map_or(stage.bottom(), |cr| cr.top() - 16.0);
        if ctx_count > 0
            && let Some(cr) = card_rect
        {
            let mut prev_indices = Vec::with_capacity(ctx_count);
            let mut k = slide_idx;
            while k > 0 && prev_indices.len() < ctx_count {
                k -= 1;
                if vn.slides[k].text_src().is_some() {
                    prev_indices.push(k);
                }
            }
            if !prev_indices.is_empty() {
                if vertical {
                    let mut cursor_x = cr.right() + 26.0;
                    for (rank, &g_idx) in prev_indices.iter().enumerate() {
                        let tint =
                            lerp_color(th.muted, th.desk, if rank == 0 { 0.18 } else { 0.45 });
                        let g_params = Params {
                            text: tint,
                            link: tint,
                            ..main_params.clone()
                        };
                        let Some(g_sl) = self.vn.slide_layout(
                            ctx,
                            self.spine,
                            g_idx,
                            1 + rank as u8,
                            &ch,
                            &vn.slides[g_idx],
                            &g_params,
                            None,
                            &mut self.images,
                        ) else {
                            continue;
                        };
                        let g_w = g_sl.main.flow_height().min(base * 5.0).max(base);
                        if cursor_x + g_w > stage.right() - 16.0 {
                            break;
                        }
                        let top_y = text_rect.map_or(cr.top() + pad_y, |tr| tr.top());
                        let g_rect =
                            Rect::from_min_size(pos2(cursor_x, top_y), vec2(g_w, col_h_vert));
                        let y0 = g_sl.main.pages.first().map_or(0.0, |p| p.y0);
                        let off = vec2(g_rect.right() + y0, g_rect.top());
                        ghost_entries.push((g_idx, g_sl.main.clone(), off, g_rect));
                        surfaces.push(HitSurface {
                            layout: g_sl.main,
                            off,
                            clip: g_rect.expand(4.0),
                            is_ghost: true,
                        });
                        cursor_x = g_rect.right() + 20.0;
                    }
                } else {
                    let min_y = stage.top() + 26.0;
                    let mut cursor_bottom = cr.top() - 16.0;
                    for (rank, &g_idx) in prev_indices.iter().enumerate() {
                        let tint =
                            lerp_color(th.muted, th.desk, if rank == 0 { 0.15 } else { 0.44 });
                        let g_params = Params {
                            text: tint,
                            link: tint,
                            ..main_params.clone()
                        };
                        let Some(g_sl) = self.vn.slide_layout(
                            ctx,
                            self.spine,
                            g_idx,
                            1 + rank as u8,
                            &ch,
                            &vn.slides[g_idx],
                            &g_params,
                            None,
                            &mut self.images,
                        ) else {
                            continue;
                        };
                        let max_gh = base * self.settings.line_spacing * 2.6;
                        let full_h = g_sl.main.flow_height().max(base);
                        let g_h = full_h.min(max_gh);
                        let g_top = cursor_bottom - g_h;
                        if g_top < min_y {
                            break;
                        }
                        let left_x = text_rect.map_or(cr.left() + pad_x, |tr| tr.left());
                        let g_rect =
                            Rect::from_min_size(pos2(left_x, g_top), vec2(inner_w_horiz, g_h));
                        let y0 = g_sl.main.pages.first().map_or(0.0, |p| p.y0);
                        let clip_shift = (full_h - g_h).max(0.0);
                        let off = vec2(g_rect.left(), g_rect.top() - y0 - clip_shift);
                        ghost_entries.push((g_idx, g_sl.main.clone(), off, g_rect));
                        surfaces.push(HitSurface {
                            layout: g_sl.main,
                            off,
                            clip: g_rect.expand(4.0),
                            is_ghost: true,
                        });
                        ghost_top_y = g_top;
                        cursor_bottom = g_top - 10.0;
                    }
                }
            }
        }

        // 1. Paint stage backdrop & illustration (full CG slide OR ambient scene illustration).
        if let SlideKind::Image { img } = &slide.kind {
            let cg_box = stage.shrink2(vec2(36.0, 28.0));
            paint_stage_image(
                &mut self.images,
                th,
                ui.painter(),
                &img.path,
                cg_box,
                Color32::WHITE,
                true,
            );
        } else if has_ambient_cg && let Some(img) = &slide.scene_image {
            if self.vn.card_hidden {
                let cg_box = stage.shrink2(vec2(32.0, 24.0));
                paint_stage_image(
                    &mut self.images,
                    th,
                    ui.painter(),
                    &img.path,
                    cg_box,
                    Color32::WHITE,
                    true,
                );
            } else if self.settings.vn.placement == VnPlacement::Bottom
                && let Some(cr) = card_rect
            {
                let bottom_limit = if vertical {
                    cr.top() - 28.0
                } else {
                    ghost_top_y - 14.0
                };
                let top_zone = Rect::from_min_max(
                    pos2(stage.left() + 36.0, stage.top() + 8.0),
                    pos2(stage.right() - 36.0, bottom_limit.max(stage.top() + 8.0)),
                );
                if top_zone.height() >= 72.0 {
                    paint_stage_image(
                        &mut self.images,
                        th,
                        ui.painter(),
                        &img.path,
                        top_zone,
                        Color32::WHITE,
                        true,
                    );
                }
            } else {
                // Centered placement: softly veiled ambient artwork behind the card.
                let cg_box = stage.shrink2(vec2(24.0, 16.0));
                if paint_stage_image(
                    &mut self.images,
                    th,
                    ui.painter(),
                    &img.path,
                    cg_box,
                    Color32::WHITE,
                    false,
                )
                .is_some()
                {
                    let veil = Color32::from_rgba_unmultiplied(
                        th.desk.r(),
                        th.desk.g(),
                        th.desk.b(),
                        if th.dark { 205 } else { 200 },
                    );
                    ui.painter().rect_filled(stage, 0.0, veil);
                }
            }
        }

        // Register active slide & spoiler surfaces for unified hit-testing.
        let mut active_off = Vec2::ZERO;
        let mut spoiler_off = Vec2::ZERO;
        if !self.vn.card_hidden
            && let (Some(sl), Some(tr)) = (&active_layout, text_rect)
        {
            let y0 = sl.main.pages.first().map_or(0.0, |p| p.y0);
            active_off = if vertical {
                let cols_w = sl.main.flow_height();
                let right_x = if cols_w < tr.width() {
                    tr.center().x + cols_w * 0.5
                } else {
                    tr.right() + self.vn.card_scroll
                };
                vec2(right_x + y0, tr.top())
            } else {
                let body_h = sl.main.flow_height();
                let top_y = if body_h < tr.height() {
                    tr.center().y - body_h * 0.5
                } else {
                    tr.top() - self.vn.card_scroll
                };
                vec2(tr.left(), top_y - y0)
            };
            surfaces.push(HitSurface {
                layout: sl.main.clone(),
                off: active_off,
                clip: tr.expand(4.0),
                is_ghost: false,
            });
            #[cfg(test)]
            {
                self.probe.sides.push((0, active_off));
            }
            if let (Some(sp_layout), Some(sr)) = (&sl.spoiler, spoiler_rect) {
                let sp_y0 = sp_layout.pages.first().map_or(0.0, |p| p.y0);
                spoiler_off = vec2(sr.left(), sr.top() - sp_y0);
                surfaces.push(HitSurface {
                    layout: sp_layout.clone(),
                    off: spoiler_off,
                    clip: sr.expand(4.0),
                    is_ghost: false,
                });
            }
        }

        // Clear selection if no visible surface holds it.
        if self
            .selection
            .as_ref()
            .is_some_and(|range| !surfaces.iter().any(|s| s.layout.shows_text(0, range)))
        {
            self.selection = None;
        }

        let hit_text = |p: Pos2| {
            surfaces.iter().find_map(|s| {
                s.clip
                    .contains(p)
                    .then(|| s.layout.char_at(0, p - s.off))
                    .flatten()
                    .map(|src| (src, s))
            })
        };
        let hit_link = |p: Pos2| {
            surfaces.iter().find_map(|s| {
                s.clip.contains(p).then(|| {
                    s.layout
                        .page_links(0)
                        .find(|link| link.rect.translate(s.off).contains(p))
                        .map(|link| link.target)
                })?
            })
        };
        let hit_spoiler = |p: Pos2| {
            surfaces.iter().find_map(|s| {
                s.clip.contains(p).then(|| {
                    s.layout
                        .page_spoilers(0)
                        .find(|sp| sp.rect.translate(s.off).contains(p))
                        .map(|sp| sp.id)
                })?
            })
        };
        let hit_ghost_rect = |p: Pos2| {
            ghost_entries
                .iter()
                .find(|(_, _, _, r)| r.expand(4.0).contains(p))
                .map(|(idx, _, _, _)| *idx)
        };

        // Drag text selection.
        let spine = self.spine;
        let primary = egui::PointerButton::Primary;
        if !popup_was_open
            && !self.vn.card_hidden
            && resp.is_pointer_button_down_on()
            && let Some(p) = ctx.input(|i| {
                i.pointer
                    .button_pressed(primary)
                    .then(|| i.pointer.press_origin())
                    .flatten()
            })
            && !hit_spoiler(p).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
            && let Some((_, surf)) = hit_text(p)
            && !surf.is_ghost
        {
            self.selection_anchor = surf.layout.caret_near(0, p - surf.off);
            resp.request_focus();
        }
        let dragged = resp.dragged_by(primary);
        if let Some(anchor) = self.selection_anchor
            && (dragged || resp.drag_stopped_by(primary))
            && let Some(p) = resp.interact_pointer_pos()
            && let Some((_, end)) = surfaces
                .iter()
                .filter(|s| !s.is_ghost)
                .filter_map(|s| {
                    let distance = (p.y - p.y.clamp(s.clip.top(), s.clip.bottom())).abs()
                        + (p.x - p.x.clamp(s.clip.left(), s.clip.right())).abs();
                    s.layout.caret_near(0, p - s.off).map(|end| (distance, end))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            self.selection = (anchor != end).then(|| anchor.min(end)..anchor.max(end));
        }
        if !ctx.input(|i| i.pointer.button_down(primary)) {
            self.selection_anchor = None;
        }
        let had_selection = self.selection.is_some();
        if primary_click && !popup_was_open {
            self.selection = None;
        }

        // Right-click text menu (Copy, Play from here, Translate, Export PNG).
        let menu_position = if secondary_click && !menus_open && !text_input_busy {
            ctx.input(|i| {
                i.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed: false,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            })
            .filter(|&p| {
                (hit_text(p).is_some()
                    && !hit_spoiler(p)
                        .is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))))
                    || (self.selection.is_some() && card_rect.is_some_and(|cr| cr.contains(p)))
            })
        } else {
            None
        };
        if let Some(p) = menu_position {
            app_dict.close();
            let hit_sentence = hit_text(p).and_then(|(src, _)| {
                let sentences = tts::sentences_of(&ch);
                let sentence = sentences.get(tts::sentence_at(&sentences, src))?;
                sentence.contains(&src).then_some(sentence.clone())
            });
            let target = hit_sentence.as_ref().map(|s| popup::Spot {
                spine: self.spine,
                src: s.start,
            });
            let sentence = hit_sentence.map(|s| (s.start, s.end));
            self.text_menu = Some(TextMenu {
                position: p,
                target,
                sentence,
            });
        }
        if menu_position.is_some() || text_menu_open {
            let change = if menu_position.is_some() {
                Some(egui::SetOpenCommand::Bool(true))
            } else if primary_click {
                Some(egui::SetOpenCommand::Bool(false))
            } else {
                None
            };
            self.show_text_menu(&resp, text_menu_id, change);
        } else if self.selection.is_some()
            && !ctx.text_edit_focused()
            && ctx.input(|i| i.events.contains(&egui::Event::Copy))
        {
            self.copy_selection(ctx);
        }
        if self.text_menu.is_some() && !egui::Popup::is_id_open(ctx, text_menu_id) {
            self.text_menu = None;
        }

        // Hover cursor & lookup key.
        let mut hovered_blurred_spoiler: Option<u32> = None;
        if !popup_was_open && menu_position.is_none() {
            if dragged && self.selection_anchor.is_some() {
                ctx.set_cursor_icon(egui::CursorIcon::Text);
            } else if let Some(p) = resp.hover_pos() {
                if hit_link(p).is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                } else if let Some(id) =
                    hit_spoiler(p).filter(|&id| !self.revealed_spoilers.contains(&(spine, id)))
                {
                    hovered_blurred_spoiler = Some(id);
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                } else if !key_held && hit_ghost_rect(p).is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                } else if hit_text(p).is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                }
            }
        }
        if key_held
            && !menus_open
            && menu_position.is_none()
            && self.selection_anchor.is_none()
            && let Some(h) = resp.hover_pos()
            && !hit_spoiler(h).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
            && let Some((src, _)) = hit_text(h)
        {
            let spot = popup::Spot {
                spine: self.spine,
                src,
            };
            let word = self.popup_word_here(src);
            if let Some(dict) = app_dict.popup_mut() {
                dict.point(spot, &ch, lookup_key, now, ctx, word);
            }
        }
        // Off the text with the key held: auto-hide's count (the popup
        // itself isn't under `resp`).
        if key_held
            && !menus_open
            && menu_position.is_none()
            && self.selection_anchor.is_none()
            && let Some(h) = resp.hover_pos()
            && hit_text(h).is_none()
            && let Some(dict) = app_dict.popup_mut()
            && !dict.contains(h)
        {
            dict.off_text(now, ctx);
        }
        if hovered_blurred_spoiler.is_some() {
            resp.clone()
                .on_hover_text_at_pointer("Click to reveal this spoiler");
        }

        // Highlights & word marks setup (spoken TTS sentence highlight is
        // omitted in VN mode since the active card already isolates it).
        let highlight = app_dict
            .popup_mut()
            .map(|d| d.highlight_spans(self.spine))
            .unwrap_or_default();
        let translated = self.translator.highlight(self.spine);
        let marked = self.words.frame(&self.settings.words);
        let mut first = u32::MAX;
        let mut end = 0u32;
        for s in &surfaces {
            let r = s.layout.page_src(0);
            if !r.is_empty() {
                first = first.min(r.start);
                end = end.max(r.end);
            }
        }
        if first < end {
            if marked {
                self.words.want(self.spine, first..end);
            }
            self.want_popup_words(app_dict, first..end);
        }
        let ppp = ctx.pixels_per_point();
        let hl_pad = if vertical {
            vec2(0.0, 1.0)
        } else {
            vec2(1.0, 0.0)
        };

        // 3. Paint Ghost Context Lines.
        for (_, g_layout, g_off, g_rect) in &ghost_entries {
            let gp = ui.painter_at(g_rect.expand(4.0));
            for span in &highlight {
                for r in g_layout.char_rects(0, span.clone()) {
                    let r = r.translate(*g_off);
                    gp.rect_filled(r.expand2(hl_pad), 3.0, th.highlight());
                    if let Some(dict) = app_dict.popup_mut() {
                        dict.anchor = Some(dict.anchor.map_or(r, |a| a.union(r)));
                    }
                }
            }
            for (i, _) in g_layout.page_render_items(0) {
                paint_item(&mut self.images, th, &gp, &g_layout.items[i], *g_off, ppp);
            }
        }

        // 4. Paint Active Dialogue Card (when not hidden).
        let mut utility_clicked = false;
        let mut nav_clicked: Option<bool> = None; // Some(true) = next, Some(false) = prev
        if !self.vn.card_hidden
            && let (Some(cr), Some(tr), Some(sl)) = (card_rect, text_rect, &active_layout)
        {
            #[cfg(test)]
            {
                self.probe.vn_card = Some(cr);
            }
            let p = ui.painter();
            draw_vn_card_surface(p, th, cr);

            // Scene break ornament above card.
            if slide.scene_break {
                let dot_y = cr.top() - 12.0;
                for dx in [-14.0, 0.0, 14.0] {
                    p.circle_filled(
                        pos2(cr.center().x + dx, dot_y),
                        1.8,
                        th.muted.gamma_multiply(0.55),
                    );
                }
            }

            // Chapter / scene header tag above card.
            let small = egui::FontId::new((base * 0.62).max(11.0), fonts::fixed(ctx));
            if let Some(lbl) = self.toc_label() {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    lbl.to_owned(),
                    small.clone(),
                    th.muted,
                );
                job.wrap.max_width = (cr.width() - 110.0).max(60.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let gal = ui.fonts_mut(|f| f.layout_job(job));
                let pos = if vertical {
                    pos2(
                        cr.right() - 12.0 - gal.size().x,
                        cr.top() - gal.size().y - 6.0,
                    )
                } else {
                    pos2(cr.left() + 12.0, cr.top() - gal.size().y - 6.0)
                };
                if pos.y >= area.top() + 2.0 {
                    painter_free(ui).galley(pos, gal, th.muted);
                }
            }

            // Subtle dialogue accent bar.
            if slide.is_dialogue() {
                let accent = th.accent.gamma_multiply(0.48);
                if vertical {
                    let bar = Rect::from_min_max(
                        pos2(cr.left() + pad_x, cr.top() + 8.0),
                        pos2(cr.right() - pad_x, cr.top() + 10.5),
                    );
                    p.rect_filled(bar, 1.5, accent);
                } else {
                    let bar = Rect::from_min_max(
                        pos2(cr.left() + 10.0, cr.top() + pad_y * 0.75),
                        pos2(cr.left() + 12.5, cr.bottom() - pad_y * 0.75),
                    );
                    p.rect_filled(bar, 1.5, accent);
                }
            } else if slide.is_heading() {
                // Calm heading accent rule.
                let accent = th.accent.gamma_multiply(0.42);
                let rule = Rect::from_center_size(
                    pos2(cr.center().x, cr.bottom() - 12.0),
                    vec2(44.0, 2.0),
                );
                p.rect_filled(rule, 1.0, accent);
            }

            // Typewriter reveal calculation.
            let total_chars = sl.main.page_char_count(0);
            let shown_chars = self
                .vn
                .reveal
                .visible_chars(now, total_chars, &self.settings.vn);
            if shown_chars.is_some() {
                let cps = self.settings.vn.reveal_cps.clamp(15.0, 120.0) as f64;
                ctx.request_repaint_after(Duration::from_secs_f64((1.0 / cps).clamp(0.008, 0.04)));
            }

            // Paint active slide text + marks + highlights (clipped cleanly to reveal frontier).
            let items = sl.main.page_render_items(0);
            let marks_mesh = marked
                .then(|| {
                    self.words
                        .page(th, &sl.main, &ch, spine, 0, active_off, ppp)
                })
                .flatten();

            let card_clip = tr.expand2(if vertical {
                vec2(6.0, 8.0)
            } else {
                vec2(8.0, 6.0)
            });
            let flow_bounds = card_clip.translate(-active_off);
            let reveal_rects = shown_chars.and_then(|n| sl.main.reveal_clips(0, n, flow_bounds));

            // Update popup anchors once regardless of clip-rect count.
            for span in &highlight {
                for r in sl.main.char_rects(0, span.clone()) {
                    let r = r.translate(active_off);
                    if let Some(dict) = app_dict.popup_mut() {
                        dict.anchor = Some(dict.anchor.map_or(r, |a| a.union(r)));
                    }
                }
            }
            if let Some(range) = &translated {
                for r in sl.main.char_rects(0, range.clone()) {
                    let r = r.translate(active_off);
                    self.translator.anchor = Some(self.translator.anchor.map_or(r, |a| a.union(r)));
                }
            }

            let mut paint_main = |painter: &egui::Painter| {
                let mut marks = marks_mesh.clone();
                for span in &highlight {
                    for r in sl.main.char_rects(0, span.clone()) {
                        painter.rect_filled(
                            r.translate(active_off).expand2(hl_pad),
                            3.0,
                            th.highlight(),
                        );
                    }
                }
                if let Some(range) = &translated {
                    for r in sl.main.char_rects(0, range.clone()) {
                        painter.rect_filled(
                            r.translate(active_off).expand2(hl_pad),
                            3.0,
                            th.highlight(),
                        );
                    }
                }
                for &(i, _) in &items {
                    if marks.is_some()
                        && !matches!(sl.main.items[i], Item::Fill { .. } | Item::Frame { .. })
                    {
                        painter.extend(marks.take().map(egui::Shape::Mesh));
                    }
                    paint_item(
                        &mut self.images,
                        th,
                        painter,
                        &sl.main.items[i],
                        active_off,
                        ppp,
                    );
                }
                if let Some((sp, range)) = &self.search_hit
                    && *sp == self.spine
                {
                    for r in sl.main.char_rects(0, range.clone()) {
                        painter.rect_filled(
                            r.translate(active_off).expand2(hl_pad),
                            3.0,
                            th.search_hit(),
                        );
                    }
                }
                if let Some(range) = &self.selection {
                    for r in sl.main.char_rects(0, range.clone()) {
                        painter.rect_filled(
                            r.translate(active_off),
                            2.0,
                            ui.visuals().selection.bg_fill,
                        );
                    }
                }
            };

            let base_painter = ui.painter_at(card_clip);
            match reveal_rects {
                None => paint_main(&base_painter),
                Some(rects) => {
                    for fr in rects {
                        let screen_r = fr.translate(active_off).intersect(card_clip);
                        if screen_r.is_positive() {
                            let sub = base_painter.with_clip_rect(screen_r);
                            paint_main(&sub);
                        }
                    }
                }
            }

            // Paint attached DuChinese spoiler footer (always horizontal & readable).
            if let (Some(sp_layout), Some(sr)) = (&sl.spoiler, spoiler_rect) {
                let div_y = sr.top() - 6.0;
                p.line_segment(
                    [pos2(sr.left(), div_y), pos2(sr.right(), div_y)],
                    Stroke::new(1.0, th.muted.gamma_multiply(0.22)),
                );
                let sp_painter = ui.painter_at(sr.expand(4.0));
                for (i, sp_id) in sp_layout.page_render_items(0) {
                    if sp_id.is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))) {
                        continue;
                    }
                    paint_item(
                        &mut self.images,
                        th,
                        &sp_painter,
                        &sp_layout.items[i],
                        spoiler_off,
                        ppp,
                    );
                }
                for s in sp_layout.page_spoilers(0) {
                    if !self.revealed_spoilers.contains(&(spine, s.id)) {
                        paint_spoiler_blur(
                            &sp_painter,
                            th,
                            s,
                            spoiler_off,
                            false,
                            hovered_blurred_spoiler == Some(s.id),
                        );
                    }
                }
            }

            // Subtle progress hairline along bottom inner edge of card.
            let frac = (slide_idx + 1) as f32 / vn.slides.len().max(1) as f32;
            let track = Rect::from_min_max(
                pos2(cr.left() + 18.0, cr.bottom() - 4.0),
                pos2(cr.right() - 18.0, cr.bottom() - 2.0),
            );
            p.rect_filled(track, 1.0, th.muted.gamma_multiply(0.14));
            let fill = if vertical {
                Rect::from_min_max(
                    pos2(track.right() - track.width() * frac, track.top()),
                    track.max,
                )
            } else {
                Rect::from_min_max(
                    track.min,
                    pos2(track.left() + track.width() * frac, track.bottom()),
                )
            };
            p.rect_filled(fill, 1.0, th.accent.gamma_multiply(0.55));

            // Calm advance indicator once reveal completes.
            if shown_chars.is_none() {
                let (glyph, cue_pos) = if vertical {
                    (
                        icons::CARET_LEFT,
                        pos2(cr.left() + 14.0, cr.bottom() - 15.0),
                    )
                } else {
                    (
                        icons::CARET_DOWN,
                        pos2(cr.right() - 14.0, cr.bottom() - 15.0),
                    )
                };
                icons::paint(
                    p,
                    cue_pos,
                    glyph,
                    12.0,
                    false,
                    th.accent.gamma_multiply(0.65),
                );
            }

            // Discreet micro-utility buttons at the card's upper corner.
            let mut btn_x = if vertical {
                cr.left() + 12.0
            } else {
                cr.right() - 12.0
            };
            let btn_y = cr.top() - 14.0;
            let btn_step = 24.0;
            let place_btn = |x: &mut f32| -> Rect {
                let cx = if vertical { *x + 10.0 } else { *x - 10.0 };
                *x += if vertical { btn_step } else { -btn_step };
                Rect::from_center_size(pos2(cx, btn_y), vec2(20.0, 20.0))
            };
            if btn_y >= area.top() + 8.0 {
                // Backlog button (L)
                let br = place_btn(&mut btn_x);
                #[cfg(test)]
                {
                    self.probe.vn_backlog_btn = Some(br);
                }
                let b_resp = ui
                    .interact(br, egui::Id::unique("vn-btn-backlog"), egui::Sense::click())
                    .on_hover_text(self.shortcuts.hint(
                        ctx,
                        RA::VnBacklog,
                        "Show recent lines in this chapter",
                    ));
                let bc = if b_resp.hovered() { th.text } else { th.muted };
                if b_resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                icons::paint(ui.painter(), br.center(), icons::LIST, 13.0, false, bc);
                if b_resp.clicked() {
                    utility_clicked = true;
                    app_dict.close();
                    self.translator.close();
                    self.vn.backlog_open = true;
                    self.vn.backlog_scroll_bottom = true;
                }

                // Replay voice button (R) when TTS can speak or is active.
                if self.tts.active() || self.tts.can_speak(self.spine, &self.tts_settings) {
                    let rr = place_btn(&mut btn_x);
                    let r_resp = ui
                        .interact(rr, egui::Id::unique("vn-btn-replay"), egui::Sense::click())
                        .on_hover_text(self.shortcuts.hint(ctx, RA::VnReplay, "Replay this line"));
                    let rc = if r_resp.hovered() { th.text } else { th.muted };
                    if r_resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    icons::paint(
                        ui.painter(),
                        rr.center(),
                        icons::ARROW_COUNTER_CLOCKWISE,
                        13.0,
                        false,
                        rc,
                    );
                    if r_resp.clicked() {
                        utility_clicked = true;
                        self.vn_replay_slide();
                    }
                }

                // Translate / Spoiler toggle button (T).
                if !slide.spoiler_ids().is_empty() || hanstat::llm::supported() {
                    let tr_r = place_btn(&mut btn_x);
                    let tip = if !slide.spoiler_ids().is_empty() {
                        self.shortcuts
                            .hint(ctx, RA::VnTranslate, "Show or hide the translation")
                    } else {
                        self.shortcuts
                            .hint(ctx, RA::VnTranslate, "Translate this line")
                    };
                    let t_resp = ui
                        .interact(
                            tr_r,
                            egui::Id::unique("vn-btn-translate"),
                            egui::Sense::click(),
                        )
                        .on_hover_text(tip);
                    let tc = if t_resp.hovered() { th.text } else { th.muted };
                    if t_resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    icons::paint(
                        ui.painter(),
                        tr_r.center(),
                        icons::LIGHTBULB,
                        13.0,
                        false,
                        tc,
                    );
                    if t_resp.clicked() {
                        utility_clicked = true;
                        self.vn_translate_or_spoiler(ctx, cr.center());
                    }
                }

                // Hide card button (H) when an illustration is in the stage.
                if has_ambient_cg {
                    let hr = place_btn(&mut btn_x);
                    let h_resp = ui
                        .interact(hr, egui::Id::unique("vn-btn-hide"), egui::Sense::click())
                        .on_hover_text(self.shortcuts.hint(
                            ctx,
                            RA::VnHideCard,
                            "Hide the text to see the illustration",
                        ));
                    let hc = if h_resp.hovered() { th.text } else { th.muted };
                    if h_resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    icons::paint(ui.painter(), hr.center(), icons::EYE_SLASH, 13.0, false, hc);
                    if h_resp.clicked() {
                        utility_clicked = true;
                        self.vn.card_hidden = true;
                    }
                }
            }
        } else if self.vn.card_hidden {
            // Subtle restore hint at bottom center when card is hidden.
            let small = egui::FontId::new((base * 0.62).max(11.0), fonts::fixed(ctx));
            painter_free(ui).text(
                pos2(area.center().x, stage.bottom() - 10.0),
                egui::Align2::CENTER_CENTER,
                self.shortcuts
                    .hint(ctx, RA::VnHideCard, "Click anywhere to show the text"),
                small,
                th.muted,
            );
        }

        // 5. Subtle side hover chevrons (flip semantics in vertical mode).
        if !self.vn.card_hidden && !menus_open {
            let cy = card_rect.map_or(stage.center().y, |cr| cr.center().y);
            let left_r = Rect::from_center_size(pos2(stage.left() + 26.0, cy), vec2(34.0, 52.0));
            let right_r = Rect::from_center_size(pos2(stage.right() - 26.0, cy), vec2(34.0, 52.0));
            for (r, is_left) in [(left_r, true), (right_r, false)] {
                let goes_next = if vertical { is_left } else { !is_left };
                let tip = self.shortcuts.page_hint(ctx, goes_next);
                let b = ui
                    .interact(
                        r,
                        egui::Id::unique(("vn-nav", is_left)),
                        egui::Sense::click(),
                    )
                    .on_hover_text(tip);
                let near = resp
                    .hover_pos()
                    .is_some_and(|p| (p.x - r.center().x).abs() < 120.0);
                if b.hovered() || near {
                    let col = if b.hovered() {
                        th.text
                    } else {
                        th.muted.gamma_multiply(0.55)
                    };
                    if b.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let icon = if is_left {
                        icons::CARET_LEFT
                    } else {
                        icons::CARET_RIGHT
                    };
                    icons::paint(ui.painter(), r.center(), icon, 18.0, false, col);
                }
                if b.clicked() {
                    nav_clicked = Some(goes_next);
                }
            }
        }

        // 6. Slide counter & session stats line at foot of viewport.
        let small = egui::FontId::new((base * 0.62).max(11.0), fonts::fixed(ctx));
        if self.settings.bottom_bar.page_number {
            let folio = painter_free(ui).text(
                pos2(area.center().x, area.bottom() - 16.0),
                egui::Align2::CENTER_CENTER,
                format!("{} / {}", slide_idx + 1, vn.slides.len()),
                small.clone(),
                th.muted,
            );
            ui.interact(
                folio.expand(4.0),
                egui::Id::unique("reader-vn-folio"),
                egui::Sense::hover(),
            )
            .on_hover_text(format!(
                "Line {} of {} in this chapter",
                slide_idx + 1,
                vn.slides.len()
            ));
        }

        let stats_line = self.stats_line(crate::reading_stats::now());
        if let Some(line) = &stats_line {
            let parts = Self::draw_vn_stats_line(
                ui,
                th,
                area,
                line,
                &small,
                self.settings.bottom_bar.page_number,
            );
            for (i, (r, hover, click)) in parts.into_iter().enumerate() {
                let sense = if click {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                };
                let r = ui
                    .interact(r.expand(3.0), egui::Id::unique(("vn-stats-line", i)), sense)
                    .on_hover_text(self.stats_hint(ctx, hover, click));
                if click && !popup_was_open {
                    if r.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        utility_clicked = true;
                        if self.tracker.listening() {
                            self.stats_open = true;
                        } else {
                            self.stats_toggle();
                        }
                    }
                }
            }
        }

        // 7. Handle clicks (nav chevrons, popups, links, spoilers, ghost jump, advance).
        if let Some(goes_next) = nav_clicked {
            app_dict.close();
            self.translator.close();
            if goes_next {
                self.vn_next(now);
            } else {
                self.vn_prev(now);
            }
        } else if !utility_clicked
            && primary_click
            && let Some(p) = resp.interact_pointer_pos()
        {
            if popup_was_open {
                self.settings_open = false;
                self.stats_open = false;
                self.tts.panel_open = false;
                self.vn.backlog_open = false;
                app_dict.close();
                self.translator.close();
            } else if self.vn.card_hidden {
                self.vn.card_hidden = false;
            } else if let Some(t) = hit_link(p) {
                if let Some(tree::LinkTarget::Chapter { path, fragment }) =
                    ch.links.get(t as usize).cloned()
                {
                    self.follow(&path, fragment);
                }
            } else if let Some(id) = hit_spoiler(p) {
                let key = (self.spine, id);
                if !self.revealed_spoilers.contains(&key) {
                    self.revealed_spoilers.insert(key);
                } else if !had_selection {
                    self.revealed_spoilers.remove(&key);
                }
            } else if let Some(g_idx) = hit_ghost_rect(p) {
                self.vn_jump_slide(g_idx, now);
            } else if !had_selection && self.settings.vn.click_to_advance {
                self.vn_next(now);
            }
        }

        // Allow scrolling inside an overflowing giant card with wheel when pointer is inside it.
        if content_overflow > 0.5
            && !popup_was_open
            && let Some(cr) = card_rect
            && ctx.pointer_hover_pos().is_some_and(|p| cr.contains(p))
        {
            let dy: f32 = ctx.input(|i| {
                i.raw
                    .events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, .. } => match unit {
                            egui::MouseWheelUnit::Point => delta.y,
                            egui::MouseWheelUnit::Line => delta.y * 28.0,
                            egui::MouseWheelUnit::Page => delta.y * 200.0,
                        },
                        _ => 0.0,
                    })
                    .sum()
            });
            if dy != 0.0 {
                let next_scroll = (self.vn.card_scroll - dy).clamp(0.0, content_overflow);
                if (next_scroll - self.vn.card_scroll).abs() > 0.1 {
                    self.vn.card_scroll = next_scroll;
                    self.vn.wheel_consumed = true;
                }
            }
        }

        if let Some((sp, src)) = spoken_chapter {
            self.forward = sp > self.spine;
            self.tracker.turned();
            self.go_chapter(sp, Target::Src(src));
            if self.peek.is_none() {
                self.position_needs_save = true;
            }
            ctx.request_repaint();
        }

        // 8. Backlog Drawer overlay (L).
        if self.vn.backlog_open {
            self.draw_vn_backlog(ctx, th, area, &ch, &vn, now);
        }
    }

    fn draw_vn_backlog(
        &mut self,
        ctx: &egui::Context,
        th: &Theme,
        area: Rect,
        ch: &Chapter,
        vn: &VnChapter,
        now: f64,
    ) {
        let mut close = false;
        let mut jump_to: Option<usize> = None;
        let mut replay_range: Option<Range<u32>> = None;

        // Dimmed backdrop scrim; clicking outside the drawer closes it.
        egui::Area::new(egui::Id::unique("reader-vn-backlog-scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(area.size(), egui::Sense::click());
                ui.painter().rect_filled(
                    r,
                    0.0,
                    Color32::from_black_alpha(if th.dark { 145 } else { 72 }),
                );
                if resp.clicked() {
                    close = true;
                }
            });

        let w = (area.width() - 64.0).clamp(280.0, 640.0);
        let h = (area.height() - 72.0).clamp(220.0, 560.0);
        let scroll_bottom = std::mem::take(&mut self.vn.backlog_scroll_bottom);
        let count = (self.vn.slide + 1).min(vn.slides.len());
        let can_speak = self.tts.active() || self.tts.can_speak(self.spine, &self.tts_settings);

        egui::Area::new(egui::Id::unique("reader-vn-backlog-panel"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(th.bar)
                    .stroke(Stroke::new(1.0, th.muted.gamma_multiply(0.35)))
                    .corner_radius(12)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_black_alpha(if th.dark { 140 } else { 55 }),
                    })
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.set_height(h);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Backlog").size(16.0).strong().color(th.text));
                            if let Some(lbl) = self.toc_label() {
                                ui.label(RichText::new(lbl).size(13.0).color(th.muted));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button(icons::glyph(ctx, icons::X, false))
                                        .on_hover_text(
                                            self.shortcuts.text(ctx, RA::VnBacklog).map_or_else(
                                                || "Close Backlog (Esc)".to_owned(),
                                                |key| format!("Close Backlog (Esc or {key})"),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                    ui.label(
                                        RichText::new(format!("{count} / {}", vn.slides.len()))
                                            .size(12.0)
                                            .color(th.muted),
                                    );
                                },
                            );
                        });
                        ui.separator();
                        let sa = egui::ScrollArea::vertical()
                            .id_salt("reader-vn-backlog-scroll")
                            .auto_shrink([false, false]);
                        sa.show(ui, |ui| {
                            for (i, sl) in vn.slides.iter().enumerate().take(count) {
                                let current = i == self.vn.slide;
                                let preview = sl.preview_text(&ch.chars);
                                let bg = if current {
                                    th.page
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let border = if current {
                                    Stroke::new(1.0, th.accent.gamma_multiply(0.6))
                                } else {
                                    Stroke::NONE
                                };
                                let frame = egui::Frame::new()
                                    .fill(bg)
                                    .stroke(border)
                                    .corner_radius(8)
                                    .inner_margin(egui::Margin::symmetric(10, 8));
                                let row = frame.show(ui, |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui.add_sized(
                                            vec2(32.0, 18.0),
                                            egui::Label::new(
                                                RichText::new(format!("{}", i + 1))
                                                    .size(12.0)
                                                    .color(th.muted),
                                            ),
                                        );
                                        let text_w = (w - 96.0).max(120.0);
                                        let r = ui
                                            .allocate_ui(vec2(text_w, 0.0), |ui| {
                                                let col = if sl.is_heading() {
                                                    th.accent
                                                } else if current {
                                                    th.ink
                                                } else {
                                                    th.text
                                                };
                                                let mut rt = RichText::new(&preview)
                                                    .size(
                                                        (self.settings.size * 0.82)
                                                            .clamp(13.0, 20.0),
                                                    )
                                                    .color(col);
                                                if sl.is_heading() {
                                                    rt = rt.strong();
                                                }
                                                ui.add(
                                                    egui::Label::new(rt)
                                                        .wrap()
                                                        .sense(egui::Sense::click()),
                                                )
                                            })
                                            .inner;
                                        if r.hovered() {
                                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if r.clicked() {
                                            jump_to = Some(i);
                                        }
                                        if can_speak
                                            && let Some(src) = sl.text_src()
                                            && ui
                                                .small_button(icons::glyph(ctx, icons::PLAY, false))
                                                .on_hover_text("Play this line")
                                                .clicked()
                                        {
                                            replay_range = Some(src);
                                        }
                                    });
                                });
                                if sl.is_dialogue() {
                                    let r = row.response.rect;
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            pos2(r.left() + 3.0, r.top() + 6.0),
                                            pos2(r.left() + 5.0, r.bottom() - 6.0),
                                        ),
                                        1.0,
                                        th.accent.gamma_multiply(0.45),
                                    );
                                }
                                if scroll_bottom && i + 1 == count {
                                    row.response.scroll_to_me(Some(egui::Align::BOTTOM));
                                }
                                ui.add_space(4.0);
                            }
                        });
                    });
            });

        if let Some(range) = replay_range {
            self.tts
                .play_until(self.spine, range.start, range.end, &self.tts_settings);
        }
        if let Some(idx) = jump_to {
            self.vn.backlog_open = false;
            self.vn_jump_slide(idx, now);
        } else if close {
            self.vn.backlog_open = false;
        }
    }

    /// The `Aa` panel's Visual Novel settings rows (shown when `ViewMode::VisualNovel`).
    pub(super) fn vn_settings_menu(&mut self, ui: &mut egui::Ui) {
        let vn = &mut self.settings.vn;
        ui.label("Per screen");
        ui.horizontal(|ui| {
            for (g, label) in [
                (VnGrouping::OneSentence, "1"),
                (VnGrouping::TwoSentences, "2"),
                (VnGrouping::ThreeSentences, "3"),
                (VnGrouping::Paragraph, "Paragraph"),
            ] {
                ui.selectable_value(&mut vn.grouping, g, label)
                    .on_hover_text(match g {
                        VnGrouping::Paragraph => "Show one full paragraph per card",
                        _ => "Sentences grouped per card (within a paragraph)",
                    });
            }
        });
        ui.end_row();

        ui.label("Dialogue");
        ui.checkbox(&mut vn.keep_dialogue, "Keep quoted dialogue together")
            .on_hover_text("Keep multi-sentence Chinese/Japanese quotes (“…”, 「…」) on one card");
        ui.end_row();

        ui.label("Card position");
        ui.horizontal(|ui| {
            ui.radio_value(&mut vn.placement, VnPlacement::Center, "Centre");
            ui.radio_value(&mut vn.placement, VnPlacement::Bottom, "Bottom");
        })
        .response
        .on_hover_text(
            "Centre places the card in the middle. Bottom leaves room for illustrations above it.",
        );
        ui.end_row();

        ui.label("Context lines");
        ui.horizontal(|ui| {
            ui.radio_value(&mut vn.context_lines, 0, "Off");
            ui.radio_value(&mut vn.context_lines, 1, "1");
            ui.radio_value(&mut vn.context_lines, 2, "2");
        })
        .response
        .on_hover_text(
            "Dimmed preceding lines shown above (or right of, in vertical mode) the active card",
        );
        ui.end_row();

        ui.label("Typewriter");
        ui.horizontal(|ui| {
            ui.checkbox(&mut vn.typewriter, "Reveal").on_hover_text(
                "Reveal characters one at a time. Untick to show the entire text at once.",
            );
            ui.add_enabled_ui(vn.typewriter, |ui| {
                ui.add(
                    egui::Slider::new(&mut vn.reveal_cps, 15.0..=120.0)
                        .step_by(5.0)
                        .fixed_decimals(0)
                        .suffix(" ch/s"),
                )
                .on_hover_text(
                    "Characters shown per second. Advance to reveal the rest immediately.",
                );
            });
        });
        ui.end_row();

        ui.label("Click to advance");
        ui.checkbox(
            &mut vn.click_to_advance,
            "Click card or backdrop to advance",
        )
        .on_hover_text("Dragging still selects text; links and spoilers still work");
        ui.end_row();

        ui.label("Illustrations");
        ui.checkbox(
            &mut vn.scene_illustrations,
            "Keep chapter illustration in stage",
        )
        .on_hover_text(self.shortcuts.hint(
            ui.ctx(),
            RA::VnHideCard,
            "Show the latest illustration from this chapter. Hide the text to see it in full",
        ));
        ui.end_row();

        ui.label("Voice on step");
        ui.checkbox(&mut vn.voice_on_step, "Speak each line and wait")
            .on_hover_text(self.shortcuts.hint(ui.ctx(), RA::VnReplay, "Read each new card aloud, then pause. Replay the current card with the replay button"));
        ui.end_row();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::tree::{self, Source};
    use eframe::egui::Color32;

    fn parse_html(html: &str, duchinese: bool) -> Chapter {
        let doc = scraper::Html::parse_document(html);
        let ua = tree::ua_rules();
        let author = super::super::css::RuleSet::default();
        tree::build_doc(
            &doc,
            &ua,
            &author,
            Source::Epub {
                base: String::new(),
                path: "test.xhtml".into(),
                duchinese,
                korean: false,
            },
        )
    }

    fn slide_texts(ch: &Chapter, vn: &VnChapter) -> Vec<String> {
        vn.slides
            .iter()
            .map(|s| s.preview_text(&ch.chars))
            .collect()
    }

    #[test]
    fn splits_chinese_sentences_and_keeps_dialogue_quotes() {
        let ch = parse_html(
            "<html><body><p>天黑了。他站起身来。“等等！别走。”她大喊道。</p></body></html>",
            false,
        );
        let vn = VnChapter::build(
            &ch,
            VnSliceOpts {
                grouping: VnGrouping::OneSentence,
                keep_dialogue: true,
            },
        );
        assert_eq!(
            slide_texts(&ch, &vn),
            vec!["天黑了。", "他站起身来。", "“等等！别走。”", "她大喊道。"]
        );
        assert!(!vn.slides[0].is_dialogue());
        assert!(vn.slides[2].is_dialogue());
    }

    #[test]
    fn splits_inside_quotes_when_keep_dialogue_is_off() {
        let ch = parse_html("<html><body><p>“等等！别走。”</p></body></html>", false);
        let vn = VnChapter::build(
            &ch,
            VnSliceOpts {
                grouping: VnGrouping::OneSentence,
                keep_dialogue: false,
            },
        );
        assert_eq!(slide_texts(&ch, &vn), vec!["“等等！", "别走。”"]);
    }

    #[test]
    fn web_novel_unclosed_quote_resets_at_paragraph_boundary() {
        let ch = parse_html(
            "<html><body><p>“第一段没闭合。第二句也没闭合。</p><p>第二段正常。第三句也正常。”</p></body></html>",
            false,
        );
        let vn = VnChapter::build(
            &ch,
            VnSliceOpts {
                grouping: VnGrouping::OneSentence,
                keep_dialogue: true,
            },
        );
        assert_eq!(
            slide_texts(&ch, &vn),
            vec![
                "“第一段没闭合。第二句也没闭合。",
                "第二段正常。",
                "第三句也正常。”"
            ]
        );
    }

    #[test]
    fn grouping_respects_paragraphs_headings_and_dialogue() {
        let ch = parse_html(
            "<html><body><h1>第一章 开始</h1><p>第一句。第二句。第三句。</p><p>“你好！”第四句。</p></body></html>",
            false,
        );
        let vn = VnChapter::build(
            &ch,
            VnSliceOpts {
                grouping: VnGrouping::TwoSentences,
                keep_dialogue: true,
            },
        );
        assert!(vn.slides[0].is_heading());
        assert_eq!(
            slide_texts(&ch, &vn),
            vec![
                "第一章 开始",
                "第一句。第二句。",
                "第三句。",
                "“你好！”",
                "第四句。"
            ]
        );

        let vn_para = VnChapter::build(
            &ch,
            VnSliceOpts {
                grouping: VnGrouping::Paragraph,
                keep_dialogue: true,
            },
        );
        assert_eq!(
            slide_texts(&ch, &vn_para),
            vec![
                "第一章 开始",
                "第一句。第二句。第三句。",
                "“你好！”第四句。"
            ]
        );
    }

    #[test]
    fn duchinese_spoilers_attach_to_preceding_slide() {
        let ch = parse_html(
            r#"<html><body>
                <p>你好世界。</p>
                <p class="tr">Hello world.</p>
                <p>再见。</p>
                <p class="tr">Goodbye.</p>
            </body></html>"#,
            true,
        );
        let vn = VnChapter::build(&ch, VnSettings::default().slice_opts());
        assert_eq!(slide_texts(&ch, &vn), vec!["你好世界。", "再见。"]);
        assert_eq!(vn.slides[0].spoiler_ids(), &[0]);
        assert_eq!(vn.slides[1].spoiler_ids(), &[1]);
    }

    #[test]
    fn slice_chapter_preserves_exact_original_src_indices() {
        let ch = parse_html(
            "<html><body><p>春天来了。<b>花儿</b>开了。</p></body></html>",
            false,
        );
        let vn = VnChapter::build(&ch, VnSettings::default().slice_opts());
        assert_eq!(vn.slides.len(), 2);
        let second_src = vn.slides[1].text_src().unwrap();
        let sliced = slice_chapter(&ch, second_src.clone());

        // Walk every Inline::Text in `sliced` and verify its `src` matches `ch.chars` verbatim.
        fn check_block(b: &Block, orig: &[char], count: &mut usize) {
            for child in &b.children {
                match child {
                    Child::Block(cb) => check_block(cb, orig, count),
                    Child::Inline(items) => {
                        for it in items {
                            if let Inline::Text { text, src, .. } = it {
                                for (k, c) in text.chars().enumerate() {
                                    assert_eq!(orig[*src as usize + k], c);
                                    *count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut checked = 0;
        check_block(&sliced.root, &ch.chars, &mut checked);
        assert_eq!(checked, "花儿开了。".chars().count());
    }

    #[test]
    fn offsets_han_counts_and_lookups_are_monotonic_and_exact() {
        let ch = parse_html(
            r#"<html><body><h2 id="sec1">第一节</h2><p>你好。世界！</p></body></html>"#,
            false,
        );
        let vn = VnChapter::build(&ch, VnSettings::default().slice_opts());
        assert_eq!(vn.slides.len(), 3);
        assert_eq!(vn.slides[0].han_before, 0);
        assert_eq!(vn.slides[1].han_before, 3); // 第一节
        assert_eq!(vn.slides[2].han_before, 5); // 第一节 + 你好
        assert_eq!(vn.han_total, 7); // + 世界
        assert_eq!(vn.slide_of_anchor("sec1"), Some(0));
        let last_src = vn.slides[2].text_src().unwrap();
        assert_eq!(vn.slide_of_src(last_src.start), Some(2));
        assert_eq!(vn.slide_of_offset(vn.slides[2].text_before), 2);
        let _ = Color32::WHITE;
    }

    #[test]
    fn korean_slide_counts_match_chapter_counts() {
        use unicode_normalization::UnicodeNormalization;

        let decomposed: String = "읽었다".nfd().collect();
        let doc = scraper::Html::parse_document(&format!(
            "<h2>2. 이중 던전</h2><p>옆에서 물었다.</p><p>{decomposed} (漢字) ㅋㅋ.</p>"
        ));
        let ch = tree::build_doc(
            &doc,
            &tree::ua_rules(),
            &super::super::css::RuleSet::default(),
            Source::Epub {
                base: String::new(),
                path: "test.xhtml".into(),
                duchinese: false,
                korean: true,
            },
        );
        let vn = VnChapter::build(&ch, VnSettings::default().slice_opts());

        assert_eq!(vn.slides.len(), 3);
        assert_eq!(vn.slide_han(0), 0);
        assert_eq!(vn.slide_han(1), 4);
        assert_eq!(vn.slide_han(2), 10);
        assert_eq!(vn.slide_han(3), 13);
        assert_eq!(vn.han_total, ch.han_len);
    }

    #[test]
    fn vn_settings_serde_defaults_round_trip() {
        let s: VnSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, VnSettings::default());
        assert!(s.typewriter);
        assert_eq!(s.reveal_cps, 50.0);
        assert_eq!(s.placement, VnPlacement::Center);
        assert_eq!(s.context_lines, 1);
        assert!(!s.voice_on_step);
    }
}

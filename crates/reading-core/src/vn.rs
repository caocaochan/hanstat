//! Visual Novel (VN) mode sentence/dialogue slicing, speaker cue extraction,
//! and chapter-to-slide grouping shared by desktop GPUI and Android.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// Maximum length of a single quote-grouped dialogue slide before allowing a
/// sentence split inside an unclosed or very long quote.
pub const DIALOGUE_CAP: usize = 240;

/// Visual Novel stage presentation style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VnStyle {
    #[default]
    Wisteria,
    Afterglow,
    MoonGate,
}

/// Built-in VN stage scenes (id, display label).
pub const VN_SCENES: &[(&str, &str)] = &[
    ("moon", "Moonlight"),
    ("lanterns", "Lanterns"),
    ("spring", "Blossom"),
    ("snow", "Snowfall"),
    ("grove", "Bamboo"),
    ("autumn", "Maples"),
    ("stars", "Starlight"),
];

pub const VN_MAX_IMPORT_BYTES: u64 = 48 * 1024 * 1024;
pub const VN_MAX_IMAGE_SIDE: u32 = 16_384;
pub const VN_MAX_IMAGE_PIXELS: u64 = 48_000_000;
pub const VN_MAX_STORED_SIDE: u32 = 2_560;
pub const VN_JPEG_QUALITY: u8 = 94;

/// Whether `id` is a valid imported local VN background id (`local-<32 hex>`).
pub fn is_valid_local_scene_id(id: &str) -> bool {
    id.strip_prefix("local-")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Deterministic `local-<32 hex>` id derived from the first 16 SHA-256 bytes of `bytes`.
pub fn local_scene_id_from_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hi = [0u8; 16];
    hi.copy_from_slice(&digest[..16]);
    format!("local-{:032x}", u128::from_be_bytes(hi))
}

/// Validate image dimensions against VN stage safety limits.
pub fn valid_image_dimensions(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= VN_MAX_IMAGE_SIDE
        && height <= VN_MAX_IMAGE_SIDE
        && u64::from(width) * u64::from(height) <= VN_MAX_IMAGE_PIXELS
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VnGrouping {
    #[default]
    OneSentence,
    TwoSentences,
    ThreeSentences,
    Paragraph,
}

impl VnGrouping {
    pub fn count(self) -> Option<usize> {
        match self {
            VnGrouping::OneSentence => Some(1),
            VnGrouping::TwoSentences => Some(2),
            VnGrouping::ThreeSentences => Some(3),
            VnGrouping::Paragraph => None,
        }
    }
}

/// One trimmed slice within a source paragraph (exact UTF-8 byte range).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VnSlice {
    pub start: usize,
    pub end: usize,
    pub is_dialogue: bool,
}

/// One continuous source paragraph fragment inside a `VnSlide`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VnFragment {
    pub para: usize,
    /// UTF-8 byte offset inside the source paragraph.
    pub source_start: usize,
    /// UTF-8 byte range inside the slide's joined `text`.
    pub display: Range<usize>,
}

/// A chapter block fed into [`build_slides`].
#[derive(Clone, Debug)]
pub enum VnBlock<'a, I> {
    Rule,
    Image(I),
    Heading {
        text: &'a str,
        /// Optional source paragraph index (set on Android so headings retain
        /// lookup/ruby offsets; `None` on desktop where headings are separate).
        para_idx: Option<usize>,
        uncounted: bool,
    },
    Paragraph {
        para_idx: usize,
        text: &'a str,
        uncounted: bool,
        spoiler: bool,
        spoiler_id: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VnSlideKind<I> {
    Text {
        text: String,
        fragments: Vec<VnFragment>,
        is_heading: bool,
        is_dialogue: bool,
        /// Attached translation spoiler blocks: `(spoiler_id, spoiler_text)`.
        spoilers: Vec<(usize, String)>,
    },
    Image(I),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VnSlide<I> {
    pub kind: VnSlideKind<I>,
    /// Counted characters before this slide inside the chapter.
    pub chars_before: u64,
    /// Counted characters on this slide.
    pub chars_on_slide: u64,
    /// True if a horizontal rule / scene break immediately preceded this slide.
    pub scene_break: bool,
    /// Most recent chapter illustration seen at or before this slide.
    pub scene_image: Option<I>,
}

impl<I> VnSlide<I> {
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            VnSlideKind::Text { text, .. } => Some(text.as_str()),
            VnSlideKind::Image(_) => None,
        }
    }

    pub fn fragments(&self) -> &[VnFragment] {
        match &self.kind {
            VnSlideKind::Text { fragments, .. } => fragments,
            VnSlideKind::Image(_) => &[],
        }
    }

    pub fn para_idx(&self) -> Option<usize> {
        self.fragments().first().map(|f| f.para)
    }

    pub fn is_heading(&self) -> bool {
        matches!(
            self.kind,
            VnSlideKind::Text {
                is_heading: true,
                ..
            }
        )
    }

    pub fn is_dialogue(&self) -> bool {
        matches!(
            self.kind,
            VnSlideKind::Text {
                is_dialogue: true,
                ..
            }
        )
    }

    pub fn spoilers(&self) -> &[(usize, String)] {
        match &self.kind {
            VnSlideKind::Text { spoilers, .. } => spoilers.as_slice(),
            VnSlideKind::Image(_) => &[],
        }
    }

    pub fn preview_text(&self) -> String {
        match &self.kind {
            VnSlideKind::Text { text, .. } => text.trim().to_owned(),
            VnSlideKind::Image(_) => "[Illustration]".to_owned(),
        }
    }
}

/// Only accept an explicit name cue next to quoted speech. Keep the source
/// unchanged so selections, lookups, narration and position offsets still agree.
pub fn speaker(text: &str, previous: Option<&str>) -> Option<String> {
    let (prefix, _) = text.trim().split_once(['“', '「', '『', '"', '‘'])?;
    let cue = if prefix.trim().is_empty() {
        previous?.trim()
    } else {
        prefix.trim()
    };
    let label = if let Some(name) = cue.strip_prefix('【').and_then(|v| v.strip_suffix('】')) {
        name
    } else {
        let name = cue.strip_suffix(['：', ':'])?.trim();
        [
            "说道",
            "问道",
            "答道",
            "笑道",
            "低声说",
            "回答",
            "说",
            "问",
            "道",
            "説",
            "說",
            "問",
        ]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        .unwrap_or(name)
    }
    .trim();
    let cjk = label
        .chars()
        .all(|c| matches!(c, '一'..='鿿' | '가'..='힣'))
        && (2..=4).contains(&label.chars().count());
    let latin = !label.is_empty()
        && label.len() <= 28
        && label.split(' ').count() <= 2
        && label.split(' ').all(|word| {
            word.starts_with(|c: char| c.is_ascii_uppercase())
                && word.chars().all(|c| c.is_ascii_alphabetic())
        });
    if !(cjk || latin)
        || matches!(
            label,
            "有人"
                | "众人"
                | "男人"
                | "女人"
                | "老人"
                | "旁白"
                | "Narrator"
                | "Chapter"
                | "Voice"
                | "He"
                | "She"
        )
        || label.starts_with(['我', '你', '他', '她', '它', '谁'])
    {
        return None;
    }
    Some(label.to_owned())
}

/// True if `c` opens a quoted dialogue span; returns its closing quote.
fn quote_close_for(c: char) -> Option<char> {
    match c {
        '“' => Some('”'),
        '「' => Some('」'),
        '『' => Some('』'),
        '‘' => Some('’'),
        '"' => Some('"'),
        _ => None,
    }
}

/// True if `c` is a sentence-ending punctuation mark.
fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '…' | '．')
}

/// True if `c` is a closing bracket/quote that sticks to the preceding sentence ender.
fn is_trailing_closer(c: char) -> bool {
    matches!(
        c,
        '”' | '」' | '』' | '’' | '"' | '\'' | '）' | ')' | '》' | '】' | ']' | '〉' | '〕'
    )
}

pub fn looks_like_dialogue(s: &str) -> bool {
    let trimmed = s.trim_start_matches([' ', '\t', '　', '\n']);
    trimmed
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '“' | '「' | '『' | '‘' | '"' | '—' | '─'))
}

fn trimmed_slice(
    text: &str,
    chars: &[(usize, char)],
    mut start: usize,
    mut end: usize,
) -> Option<(usize, usize)> {
    while start < end && chars[start].1.is_whitespace() {
        start += 1;
    }
    while end > start && chars[end - 1].1.is_whitespace() {
        end -= 1;
    }
    if start >= end {
        return None;
    }
    let start_b = chars[start].0;
    let end_b = chars.get(end).map(|(b, _)| *b).unwrap_or(text.len());
    Some((start_b, end_b))
}

/// Split a single paragraph into exact UTF-8 byte ranges respecting `grouping`
/// and `keep_dialogue` (preserving nested quoted exchanges up to [`DIALOGUE_CAP`]).
pub fn slice_paragraph(text: &str, grouping: VnGrouping, keep_dialogue: bool) -> Vec<VnSlice> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let len = chars.len();
    let Some((full_start, full_end)) = trimmed_slice(text, &chars, 0, len) else {
        return Vec::new();
    };
    if grouping == VnGrouping::Paragraph {
        let s = &text[full_start..full_end];
        return vec![VnSlice {
            start: full_start,
            end: full_end,
            is_dialogue: looks_like_dialogue(s),
        }];
    }

    let mut units: Vec<VnSlice> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quote_stack: Vec<char> = Vec::new();
    let mut saw_end_in_quote = false;
    let mut quote_chars = 0usize;

    while i < len {
        let (_, c) = chars[i];
        let ascii_period_end = c == '.'
            && (i + 1 == len
                || chars[i + 1].1.is_whitespace()
                || is_trailing_closer(chars[i + 1].1));
        let is_end = is_sentence_end(c) || ascii_period_end;

        if !quote_stack.is_empty() {
            if quote_stack.last() == Some(&c) {
                quote_stack.pop();
                if quote_stack.is_empty() {
                    if saw_end_in_quote {
                        let mut end_i = i + 1;
                        while end_i < len && is_trailing_closer(chars[end_i].1) {
                            end_i += 1;
                        }
                        if let Some((sb, eb)) = trimmed_slice(text, &chars, start, end_i) {
                            units.push(VnSlice {
                                start: sb,
                                end: eb,
                                is_dialogue: looks_like_dialogue(&text[sb..eb]),
                            });
                        }
                        start = end_i;
                        i = end_i;
                        quote_chars = 0;
                        saw_end_in_quote = false;
                        continue;
                    }
                    quote_chars = 0;
                } else {
                    quote_chars += 1;
                }
                i += 1;
                continue;
            }
            if keep_dialogue
                && c != '"'
                && let Some(close) = quote_close_for(c)
            {
                quote_stack.push(close);
                quote_chars += 1;
                i += 1;
                continue;
            }

            quote_chars += 1;
            if is_end {
                saw_end_in_quote = true;
            }
            if quote_chars >= DIALOGUE_CAP && is_end {
                let mut end_i = i + 1;
                while end_i < len
                    && (is_sentence_end(chars[end_i].1) || is_trailing_closer(chars[end_i].1))
                {
                    if quote_stack.last() == Some(&chars[end_i].1) {
                        quote_stack.pop();
                    }
                    end_i += 1;
                }
                if let Some((sb, eb)) = trimmed_slice(text, &chars, start, end_i) {
                    units.push(VnSlice {
                        start: sb,
                        end: eb,
                        is_dialogue: true,
                    });
                }
                start = end_i;
                i = end_i;
                quote_chars = 0;
                saw_end_in_quote = false;
                continue;
            }
            i += 1;
            continue;
        }

        if keep_dialogue && let Some(close) = quote_close_for(c) {
            quote_stack.push(close);
            quote_chars = 0;
            saw_end_in_quote = false;
            i += 1;
            continue;
        }

        if is_end {
            let mut end_i = i + 1;
            while end_i < len && is_sentence_end(chars[end_i].1) {
                end_i += 1;
            }
            while end_i < len && is_trailing_closer(chars[end_i].1) {
                end_i += 1;
            }
            if let Some((sb, eb)) = trimmed_slice(text, &chars, start, end_i) {
                units.push(VnSlice {
                    start: sb,
                    end: eb,
                    is_dialogue: looks_like_dialogue(&text[sb..eb]),
                });
            }
            start = end_i;
            i = end_i;
            continue;
        }

        i += 1;
    }

    if start < len
        && let Some((sb, eb)) = trimmed_slice(text, &chars, start, len)
    {
        units.push(VnSlice {
            start: sb,
            end: eb,
            is_dialogue: looks_like_dialogue(&text[sb..eb]),
        });
    }

    if units.is_empty() {
        let s = &text[full_start..full_end];
        return vec![VnSlice {
            start: full_start,
            end: full_end,
            is_dialogue: looks_like_dialogue(s),
        }];
    }
    units
}

/// Build the full slide sequence for a chapter from `blocks`, grouping across
/// paragraph boundaries when `grouping` is `TwoSentences` or `ThreeSentences`.
///
/// `paragraphs` must contain the raw source text for every `para_idx` referenced
/// by `VnBlock::Paragraph` or `VnBlock::Heading { para_idx: Some(_) }`, so
/// grouped slices within the same paragraph preserve their original whitespace.
pub fn build_slides<I: Clone>(
    blocks: &[VnBlock<'_, I>],
    paragraphs: &[String],
    grouping: VnGrouping,
    keep_dialogue: bool,
    empty_label: Option<&str>,
    count_chars: impl Fn(&str) -> u64,
) -> Vec<VnSlide<I>> {
    let mut slides: Vec<VnSlide<I>> = Vec::new();
    let mut chars_acc = 0u64;
    let mut pending_scene_break = false;
    let mut scene_image: Option<I> = None;

    for block in blocks {
        match block {
            VnBlock::Rule => {
                pending_scene_break = true;
            }
            VnBlock::Image(img) => {
                scene_image = Some(img.clone());
                slides.push(VnSlide {
                    kind: VnSlideKind::Image(img.clone()),
                    chars_before: chars_acc,
                    chars_on_slide: 0,
                    scene_break: std::mem::take(&mut pending_scene_break),
                    scene_image: scene_image.clone(),
                });
            }
            VnBlock::Heading {
                text,
                para_idx,
                uncounted,
            } => {
                let chars: Vec<(usize, char)> = text.char_indices().collect();
                let Some((sb, eb)) = trimmed_slice(text, &chars, 0, chars.len()) else {
                    continue;
                };
                let trimmed = &text[sb..eb];
                let count = if *uncounted { 0 } else { count_chars(trimmed) };
                let fragments = para_idx
                    .map(|para| {
                        vec![VnFragment {
                            para,
                            source_start: sb,
                            display: 0..trimmed.len(),
                        }]
                    })
                    .unwrap_or_default();
                slides.push(VnSlide {
                    kind: VnSlideKind::Text {
                        text: trimmed.to_owned(),
                        fragments,
                        is_heading: true,
                        is_dialogue: false,
                        spoilers: Vec::new(),
                    },
                    chars_before: chars_acc,
                    chars_on_slide: count,
                    scene_break: std::mem::take(&mut pending_scene_break),
                    scene_image: scene_image.clone(),
                });
                chars_acc += count;
            }
            VnBlock::Paragraph {
                para_idx,
                text,
                uncounted,
                spoiler,
                spoiler_id,
            } => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if *spoiler {
                    // Attach translation spoiler to the preceding text slide.
                    if let Some(prev) = slides.last_mut()
                        && let VnSlideKind::Text { spoilers, .. } = &mut prev.kind
                    {
                        spoilers.push((*spoiler_id, trimmed.to_owned()));
                        continue;
                    }
                    slides.push(VnSlide {
                        kind: VnSlideKind::Text {
                            text: String::new(),
                            fragments: Vec::new(),
                            is_heading: false,
                            is_dialogue: false,
                            spoilers: vec![(*spoiler_id, trimmed.to_owned())],
                        },
                        chars_before: chars_acc,
                        chars_on_slide: 0,
                        scene_break: std::mem::take(&mut pending_scene_break),
                        scene_image: scene_image.clone(),
                    });
                    continue;
                }

                for slice in slice_paragraph(text, grouping, keep_dialogue) {
                    let slice_text = &text[slice.start..slice.end];
                    let count = if *uncounted {
                        0
                    } else {
                        count_chars(slice_text)
                    };
                    slides.push(VnSlide {
                        kind: VnSlideKind::Text {
                            fragments: vec![VnFragment {
                                para: *para_idx,
                                source_start: slice.start,
                                display: 0..slice_text.len(),
                            }],
                            text: slice_text.to_owned(),
                            is_heading: false,
                            is_dialogue: slice.is_dialogue,
                            spoilers: Vec::new(),
                        },
                        chars_before: chars_acc,
                        chars_on_slide: count,
                        scene_break: std::mem::take(&mut pending_scene_break),
                        scene_image: scene_image.clone(),
                    });
                    chars_acc += count;
                }
            }
        }
    }

    if slides.is_empty()
        && let Some(label) = empty_label
    {
        slides.push(VnSlide {
            kind: VnSlideKind::Text {
                text: label.to_owned(),
                fragments: Vec::new(),
                is_heading: true,
                is_dialogue: false,
                spoilers: Vec::new(),
            },
            chars_before: 0,
            chars_on_slide: 0,
            scene_break: false,
            scene_image: None,
        });
    }

    let limit = grouping.count().unwrap_or(1);
    if limit <= 1 {
        return slides;
    }

    // Count across paragraph boundaries. Never cross a heading, image, or scene
    // boundary, and never detach a translation spoiler.
    let mut grouped: Vec<VnSlide<I>> = Vec::new();
    let mut used = 0;
    for slide in slides {
        if used < limit
            && !slide.scene_break
            && !slide.is_heading()
            && let Some(prev) = grouped.last_mut()
            && !prev.is_heading()
            && prev.spoilers().is_empty()
            && let VnSlideKind::Text {
                text,
                fragments,
                is_dialogue,
                spoilers,
                ..
            } = &mut prev.kind
            && let Some(last) = fragments.last_mut()
            && let Some(part) = slide.fragments().first()
            && (slide.spoilers().is_empty() || last.para == part.para)
        {
            if last.para == part.para {
                let end = last.source_start + last.display.len();
                if let Some(raw) = paragraphs.get(part.para)
                    && end <= part.source_start
                    && part.source_start <= raw.len()
                {
                    text.push_str(&raw[end..part.source_start]);
                }
                text.push_str(slide.text().unwrap_or_default());
                last.display.end = text.len();
            } else {
                text.push('\n');
                let start = text.len();
                text.push_str(slide.text().unwrap_or_default());
                fragments.push(VnFragment {
                    display: start..text.len(),
                    ..part.clone()
                });
            }
            *is_dialogue |= slide.is_dialogue();
            spoilers.extend_from_slice(slide.spoilers());
            prev.chars_on_slide += slide.chars_on_slide;
            used += 1;
        } else {
            used = 1;
            grouped.push(slide);
        }
    }
    grouped
}

/// Map a paragraph index to the first VN slide belonging to it.
pub fn slide_for_para<I>(slides: &[VnSlide<I>], para_idx: usize) -> usize {
    slides
        .iter()
        .position(|s| s.fragments().last().is_some_and(|p| p.para >= para_idx))
        .unwrap_or(0)
}

/// Slice a UTF-8 string cleanly to its first `max_chars` Unicode scalar values.
pub fn prefix_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &s[..byte_idx],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_speaker_cues_only() {
        assert_eq!(
            speaker("沈青问道：「还记得吗？」", None).as_deref(),
            Some("沈青")
        );
        assert_eq!(speaker("“Hi.”", Some("Alice:")).as_deref(), Some("Alice"));
        assert_eq!(speaker("【林雪】「好。」", None).as_deref(), Some("林雪"));
        for line in [
            "她说：「你好。」",
            "「嗯。」",
            "天黑了。",
            "他走到她身边问道：「好？」",
        ] {
            assert!(speaker(line, None).is_none());
        }
    }

    #[test]
    fn splits_sentences_and_nested_quotes() {
        let s = "天黑了。他轻声说：“别怕！我会一直在。”然后转身离开了。";
        let out: Vec<&str> = slice_paragraph(s, VnGrouping::OneSentence, true)
            .into_iter()
            .map(|r| &s[r.start..r.end])
            .collect();
        assert_eq!(
            out,
            vec![
                "天黑了。",
                "他轻声说：“别怕！我会一直在。”",
                "然后转身离开了。"
            ]
        );

        let nested = "「他说『你好。』然后笑了。」旁白。";
        let nested_out: Vec<&str> = slice_paragraph(nested, VnGrouping::OneSentence, true)
            .into_iter()
            .map(|r| &nested[r.start..r.end])
            .collect();
        assert_eq!(nested_out, vec!["「他说『你好。』然后笑了。」", "旁白。"]);

        let split_dialogue = "“对话一。对话二。”";
        let ungrouped: Vec<&str> = slice_paragraph(split_dialogue, VnGrouping::OneSentence, false)
            .into_iter()
            .map(|r| &split_dialogue[r.start..r.end])
            .collect();
        assert_eq!(ungrouped, vec!["“对话一。", "对话二。”"]);
    }

    #[test]
    fn groups_across_paragraphs_and_preserves_source_offsets() {
        let paragraphs = vec![
            "甲。".to_owned(),
            " 乙。".to_owned(),
            "丙。 丁。".to_owned(),
        ];
        let blocks: Vec<VnBlock<'_, u32>> = paragraphs
            .iter()
            .enumerate()
            .map(|(i, p)| VnBlock::Paragraph {
                para_idx: i,
                text: p,
                uncounted: false,
                spoiler: false,
                spoiler_id: i,
            })
            .collect();
        for (grouping, expected) in [
            (
                VnGrouping::OneSentence,
                vec!["甲。", "乙。", "丙。", "丁。"],
            ),
            (VnGrouping::TwoSentences, vec!["甲。\n乙。", "丙。 丁。"]),
            (VnGrouping::ThreeSentences, vec!["甲。\n乙。\n丙。", "丁。"]),
            (VnGrouping::Paragraph, vec!["甲。", "乙。", "丙。 丁。"]),
        ] {
            let slides = build_slides(&blocks, &paragraphs, grouping, true, None, |t| {
                t.chars()
                    .filter(|c| *c != '。' && !c.is_whitespace())
                    .count() as u64
            });
            assert_eq!(
                slides.iter().filter_map(VnSlide::text).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(slides.iter().map(|s| s.chars_on_slide).sum::<u64>(), 4);
            let second = &slides[slide_for_para(&slides, 1)];
            assert_eq!(
                second
                    .fragments()
                    .iter()
                    .find(|f| f.para == 1)
                    .unwrap()
                    .source_start,
                1
            );
        }
    }

    #[test]
    fn headings_with_para_idx_do_not_merge_into_next_paragraph() {
        let paragraphs = vec![
            "第一章".to_owned(),
            "第一句。".to_owned(),
            "第二句。".to_owned(),
        ];
        let blocks = vec![
            VnBlock::Heading {
                text: &paragraphs[0],
                para_idx: Some(0),
                uncounted: false,
            },
            VnBlock::Paragraph {
                para_idx: 1,
                text: &paragraphs[1],
                uncounted: false,
                spoiler: false,
                spoiler_id: 1,
            },
            VnBlock::Paragraph {
                para_idx: 2,
                text: &paragraphs[2],
                uncounted: false,
                spoiler: false,
                spoiler_id: 2,
            },
        ];
        let slides: Vec<VnSlide<u32>> = build_slides(
            &blocks,
            &paragraphs,
            VnGrouping::TwoSentences,
            true,
            None,
            |_| 0,
        );
        assert_eq!(slides.len(), 2);
        assert!(slides[0].is_heading());
        assert_eq!(slides[0].text(), Some("第一章"));
        assert_eq!(slides[0].para_idx(), Some(0));
        assert_eq!(slides[1].text(), Some("第一句。\n第二句。"));
    }
}

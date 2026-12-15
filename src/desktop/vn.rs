//! Visual Novel (VN) reading mode engine for GPUI:
//! - Compatible `VnSettings` persisted in `reader.json` under `"vn"`.
//! - Sentence & quoted-dialogue slicing (`1 | 2 | 3 | Paragraph`, `keep_dialogue`).
//! - Heading, dialogue accent, scene break (`• • •`), CG image slides, ambient
//!   stage illustrations, and attached DuChinese blurred spoilers.
//! - Position conversion between paginated/scroll paragraphs and VN slides.

use crate::reader_state::count_counted_chars;
use crate::store::{ChapterBlock, ChapterView};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};

/// Maximum length of a single quote-grouped dialogue slide before allowing a
/// sentence split inside an unclosed or very long quote.
const DIALOGUE_CAP: usize = 240;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VnPlacement {
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VnStyle {
    #[default]
    Wisteria,
    Afterglow,
    MoonGate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VnSettings {
    pub style: VnStyle,
    pub nameplates: bool,
    pub transitions: bool,
    pub auto_seconds: u8,
    pub auto_voice: bool,
    /// Stable asset ID, theme role, or a local import. Empty reads the legacy switch.
    pub background: String,
    /// Selection per library book. Only an asset ID is stored, never an external path.
    pub book_backgrounds: std::collections::BTreeMap<String, String>,
    /// Fraction of the image's excess width or height, keyed by book and artwork.
    pub gate_positions: std::collections::BTreeMap<String, f32>,
    pub grouping: VnGrouping,
    /// Keep multi-sentence quoted Chinese/Japanese dialogue together on one slide.
    pub keep_dialogue: bool,
    pub placement: VnPlacement,
    /// Number of softly dimmed preceding lines shown above the card (`0..=2`).
    pub context_lines: u8,
    /// Animate characters into view instead of showing slides immediately.
    pub typewriter: bool,
    /// Characters revealed per second while `typewriter` is on (`15..=120`).
    pub reveal_cps: f32,
    /// Click on the card or stage advances to the next slide.
    pub click_to_advance: bool,
    /// Keep the latest chapter illustration softly visible in the stage.
    pub scene_illustrations: bool,
    /// Speak each slide when stepping forward and pause at the end of the slide.
    pub voice_on_step: bool,
}

impl Default for VnSettings {
    fn default() -> Self {
        Self {
            style: VnStyle::Wisteria,
            nameplates: true,
            transitions: true,
            auto_seconds: 5,
            auto_voice: false,
            background: String::new(),
            book_backgrounds: Default::default(),
            gate_positions: Default::default(),
            grouping: VnGrouping::OneSentence,
            keep_dialogue: true,
            placement: VnPlacement::Bottom,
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
    pub fn background_id(&self, book: &str) -> &str {
        if let Some(id) = self.book_backgrounds.get(book) {
            return id;
        }
        match self.background.as_str() {
            "" if self.scene_illustrations => "chapter",
            "" => "desk",
            id => id,
        }
    }
}

/// One continuous source paragraph fragment, with byte offsets for search and lookup.
#[derive(Clone, Debug)]
pub struct VnFragment {
    pub para: usize,
    pub source_start: usize,
    pub display: std::ops::Range<usize>,
}

#[derive(Clone, Debug)]
pub enum VnSlideKind {
    Text {
        text: String,
        fragments: Vec<VnFragment>,
        is_heading: bool,
        is_dialogue: bool,
        /// Attached DuChinese spoiler blocks: `(para_idx, spoiler_text)`.
        spoilers: Vec<(usize, String)>,
    },
    Image {
        path: String,
    },
}

#[derive(Clone, Debug)]
pub struct VnSlide {
    pub kind: VnSlideKind,
    /// Counted characters before this slide inside the chapter.
    pub chars_before: u64,
    /// Counted characters on this slide.
    pub chars_on_slide: u64,
    /// True if a horizontal rule / scene break immediately preceded this slide.
    pub scene_break: bool,
    /// Most recent chapter illustration seen at or before this slide.
    pub scene_image: Option<String>,
}

impl VnSlide {
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            VnSlideKind::Text { text, .. } => Some(text.as_str()),
            VnSlideKind::Image { .. } => None,
        }
    }

    pub fn fragments(&self) -> &[VnFragment] {
        match &self.kind {
            VnSlideKind::Text { fragments, .. } => fragments,
            _ => &[],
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
            VnSlideKind::Image { .. } => &[],
        }
    }

    pub fn preview_text(&self) -> String {
        match &self.kind {
            VnSlideKind::Text { text, .. } => text.trim().to_owned(),
            VnSlideKind::Image { .. } => "[Illustration]".to_owned(),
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
    let cjk = label.chars().all(|c| matches!(c,'一'..='鿿'|'가'..='힣'))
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

#[cfg(test)]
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

/// True if `c` opens a quoted dialogue span.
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
    matches!(c, '。' | '！' | '？' | '!' | '?' | '…')
}

/// True if `c` is a closing bracket/quote that sticks to the preceding sentence ender.
fn is_trailing_closer(c: char) -> bool {
    matches!(
        c,
        '”' | '」' | '』' | '’' | '"' | '\'' | '）' | ')' | '》' | '】' | ']' | '〉' | '〕'
    )
}

fn looks_like_dialogue(s: &str) -> bool {
    let trimmed = s.trim_start_matches([' ', '\t', '　', '\n']);
    trimmed
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '“' | '「' | '『' | '‘' | '"' | '—' | '─'))
}

/// Split a paragraph into display segments respecting `grouping` and `keep_dialogue`.
fn slice_paragraph(text: &str, settings: &VnSettings) -> Vec<(String, bool)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if settings.grouping == VnGrouping::Paragraph {
        return vec![(trimmed.to_owned(), looks_like_dialogue(trimmed))];
    };

    // Pass 1: split into atomic units (sentences, or whole quoted utterances when `keep_dialogue`).
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    let len = chars.len();
    let mut units: Vec<(String, bool)> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut open_quote: Option<char> = None;
    let mut quote_chars = 0usize;

    while i < len {
        let (_, c) = chars[i];

        if let Some(close) = open_quote {
            quote_chars += 1;
            if c == close {
                open_quote = None;
                // If the quote ended right after sentence punctuation (e.g. “好！”), split here.
                let prev_is_end = i > start && is_sentence_end(chars[i - 1].1);
                if prev_is_end {
                    let mut end_i = i + 1;
                    while end_i < len && is_trailing_closer(chars[end_i].1) {
                        end_i += 1;
                    }
                    let slice = slice_range(trimmed, &chars, start, end_i).trim();
                    if !slice.is_empty() {
                        units.push((slice.to_owned(), looks_like_dialogue(slice)));
                    }
                    start = end_i;
                    i = end_i;
                    quote_chars = 0;
                    continue;
                }
            } else if quote_chars >= DIALOGUE_CAP && is_sentence_end(c) {
                // Safety valve for very long / unclosed quotes.
                let mut end_i = i + 1;
                while end_i < len
                    && (is_sentence_end(chars[end_i].1) || is_trailing_closer(chars[end_i].1))
                {
                    end_i += 1;
                }
                let slice = slice_range(trimmed, &chars, start, end_i).trim();
                if !slice.is_empty() {
                    units.push((slice.to_owned(), true));
                }
                start = end_i;
                i = end_i;
                quote_chars = 0;
                continue;
            }
            i += 1;
            continue;
        }

        if settings.keep_dialogue
            && let Some(close) = quote_close_for(c)
        {
            // If narration precedes an opening quote in the same paragraph, flush it first
            // only if it ended on sentence punctuation (otherwise keep attribution like `他说：“...”`).
            open_quote = Some(close);
            quote_chars = 0;
            i += 1;
            continue;
        }

        let ascii_period_end = c == '.'
            && (i + 1 == len
                || chars[i + 1].1.is_whitespace()
                || is_trailing_closer(chars[i + 1].1));

        if is_sentence_end(c) || ascii_period_end {
            let mut end_i = i + 1;
            while end_i < len && is_sentence_end(chars[end_i].1) {
                end_i += 1;
            }
            while end_i < len && is_trailing_closer(chars[end_i].1) {
                end_i += 1;
            }
            let slice = slice_range(trimmed, &chars, start, end_i).trim();
            if !slice.is_empty() {
                units.push((slice.to_owned(), looks_like_dialogue(slice)));
            }
            start = end_i;
            i = end_i;
            continue;
        }

        i += 1;
    }

    if start < len {
        let tail = slice_range(trimmed, &chars, start, len).trim();
        if !tail.is_empty() {
            units.push((tail.to_owned(), looks_like_dialogue(tail)));
        }
    }

    if units.is_empty() {
        return vec![(trimmed.to_owned(), looks_like_dialogue(trimmed))];
    }
    units
}

fn slice_range<'a>(s: &'a str, chars: &[(usize, char)], a: usize, b: usize) -> &'a str {
    let start_b = chars.get(a).map(|(i, _)| *i).unwrap_or(s.len());
    let end_b = chars.get(b).map(|(i, _)| *i).unwrap_or(s.len());
    &s[start_b..end_b]
}

/// Build the full slide sequence for `chapter` under `settings`.
pub fn build_vn_slides(chapter: &ChapterView, lang: Lang, settings: &VnSettings) -> Vec<VnSlide> {
    let mut slides: Vec<VnSlide> = Vec::new();
    let mut chars_acc = 0u64;
    let mut pending_scene_break = false;
    let mut scene_image: Option<String> = None;

    let append_paragraph = |slides: &mut Vec<VnSlide>,
                            chars_acc: &mut u64,
                            pi: usize,
                            uncounted: bool,
                            mut scene_break: bool,
                            image: &Option<String>| {
        let para = &chapter.paragraphs[pi];
        let mut cursor = 0;
        for (text, is_dialogue) in slice_paragraph(para, settings) {
            let start = cursor
                + para[cursor..]
                    .find(&text)
                    .expect("sentence is a source slice");
            cursor = start + text.len();
            let count = if uncounted {
                0
            } else {
                count_counted_chars(&text, lang)
            };
            slides.push(VnSlide {
                kind: VnSlideKind::Text {
                    fragments: vec![VnFragment {
                        para: pi,
                        source_start: start,
                        display: 0..text.len(),
                    }],
                    text,
                    is_heading: false,
                    is_dialogue,
                    spoilers: Vec::new(),
                },
                chars_before: *chars_acc,
                chars_on_slide: count,
                scene_break: std::mem::take(&mut scene_break),
                scene_image: image.clone(),
            });
            *chars_acc += count;
        }
    };
    if !chapter.blocks.is_empty() {
        for block in &chapter.blocks {
            match block {
                ChapterBlock::Rule => {
                    pending_scene_break = true;
                }
                ChapterBlock::Image { path, .. } => {
                    scene_image = Some(path.clone());
                    slides.push(VnSlide {
                        kind: VnSlideKind::Image { path: path.clone() },
                        chars_before: chars_acc,
                        chars_on_slide: 0,
                        scene_break: std::mem::take(&mut pending_scene_break),
                        scene_image: scene_image.clone(),
                    });
                }
                ChapterBlock::Heading {
                    text, uncounted, ..
                } => {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let c = if *uncounted {
                        0
                    } else {
                        count_counted_chars(trimmed, lang)
                    };
                    slides.push(VnSlide {
                        kind: VnSlideKind::Text {
                            text: trimmed.to_owned(),
                            fragments: vec![],
                            is_heading: true,
                            is_dialogue: false,
                            spoilers: Vec::new(),
                        },
                        chars_before: chars_acc,
                        chars_on_slide: c,
                        scene_break: std::mem::take(&mut pending_scene_break),
                        scene_image: scene_image.clone(),
                    });
                    chars_acc += c;
                }
                ChapterBlock::Paragraph {
                    para_idx,
                    uncounted,
                    spoiler,
                } => {
                    let text = chapter
                        .paragraphs
                        .get(*para_idx)
                        .map(String::as_str)
                        .unwrap_or("");
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if *spoiler {
                        // Attach DuChinese translation spoiler to the preceding text slide.
                        if let Some(prev) = slides.last_mut()
                            && let VnSlideKind::Text { spoilers, .. } = &mut prev.kind
                        {
                            spoilers.push((*para_idx, trimmed.to_owned()));
                            continue;
                        }
                        slides.push(VnSlide {
                            kind: VnSlideKind::Text {
                                text: String::new(),
                                fragments: vec![],
                                is_heading: false,
                                is_dialogue: false,
                                spoilers: vec![(*para_idx, trimmed.to_owned())],
                            },
                            chars_before: chars_acc,
                            chars_on_slide: 0,
                            scene_break: std::mem::take(&mut pending_scene_break),
                            scene_image: scene_image.clone(),
                        });
                        continue;
                    }

                    append_paragraph(
                        &mut slides,
                        &mut chars_acc,
                        *para_idx,
                        *uncounted,
                        std::mem::take(&mut pending_scene_break),
                        &scene_image,
                    );
                }
            }
        }
    } else {
        for pi in 0..chapter.paragraphs.len() {
            append_paragraph(&mut slides, &mut chars_acc, pi, false, false, &None);
        }
    }

    if slides.is_empty() {
        slides.push(VnSlide {
            kind: VnSlideKind::Text {
                text: chapter.label.clone(),
                fragments: vec![],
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

    let limit = settings.grouping.count().unwrap_or(1);
    if limit <= 1 {
        return slides;
    }
    // Count across paragraph boundaries. Never cross a scene boundary or detach a translation.
    let mut grouped: Vec<VnSlide> = Vec::new();
    let mut used = 0;
    for slide in slides {
        if used < limit
            && !slide.scene_break
            && let Some(prev) = grouped.last_mut()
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
                text.push_str(&chapter.paragraphs[part.para][end..part.source_start]);
                text.push_str(slide.text().unwrap());
                last.display.end = text.len();
            } else {
                text.push('\n');
                let start = text.len();
                text.push_str(slide.text().unwrap());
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
pub fn slide_for_para(slides: &[VnSlide], para_idx: usize) -> usize {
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

    fn chapter_with(paragraphs: Vec<String>, blocks: Vec<ChapterBlock>) -> ChapterView {
        ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "第一章".to_owned(),
            page_header: None,
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs,
            blocks,
            char_count: 100,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
        }
    }

    #[test]
    fn splits_sentences_and_keeps_quoted_dialogue() {
        let ch = chapter_with(
            vec!["天黑了。他轻声说：“别怕！我会一直在。”然后转身离开了。".to_owned()],
            vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
        );
        let slides = build_vn_slides(&ch, Lang::Zh, &VnSettings::default());
        assert_eq!(slides.len(), 3);
        assert_eq!(slides[0].text(), Some("天黑了。"));
        assert_eq!(slides[1].text(), Some("他轻声说：“别怕！我会一直在。”"));
        assert_eq!(slides[2].text(), Some("然后转身离开了。"));
    }

    #[test]
    fn attaches_spoilers_and_scene_breaks_and_images() {
        let ch = chapter_with(
            vec!["你好！".to_owned(), "Hello!".to_owned()],
            vec![
                ChapterBlock::Image {
                    path: "img/cg1.jpg".to_owned(),
                    fit_page: true,
                },
                ChapterBlock::Rule,
                ChapterBlock::Paragraph {
                    para_idx: 0,
                    uncounted: false,
                    spoiler: false,
                },
                ChapterBlock::Paragraph {
                    para_idx: 1,
                    uncounted: true,
                    spoiler: true,
                },
            ],
        );
        let slides = build_vn_slides(&ch, Lang::Zh, &VnSettings::default());
        assert_eq!(slides.len(), 2);
        assert!(matches!(slides[0].kind, VnSlideKind::Image { .. }));
        assert!(slides[1].scene_break);
        assert_eq!(slides[1].scene_image.as_deref(), Some("img/cg1.jpg"));
        assert_eq!(slides[1].spoilers().len(), 1);
        assert_eq!(slides[1].spoilers()[0].1, "Hello!");
    }

    #[test]
    fn groups_two_sentences_counting_a_quote_as_one_unit() {
        let ch = chapter_with(
            vec!["第一句。第二句。“对话一。对话二。”第三句。".to_owned()],
            vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
        );
        let set = VnSettings {
            grouping: VnGrouping::TwoSentences,
            keep_dialogue: true,
            ..VnSettings::default()
        };
        let slides = build_vn_slides(&ch, Lang::Zh, &set);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].text(), Some("第一句。第二句。"));
        assert_eq!(slides[1].text(), Some("“对话一。对话二。”第三句。"));
        assert!(slides[1].is_dialogue());
    }

    #[test]
    fn groups_across_paragraphs_and_preserves_source_locations() {
        let ch = chapter_with(
            vec!["甲。".into(), " 乙。".into(), "丙。 丁。".into()],
            vec![],
        );
        for (grouping, expected) in [
            (
                VnGrouping::OneSentence,
                vec!["甲。", "乙。", "丙。", "丁。"],
            ),
            (VnGrouping::TwoSentences, vec!["甲。\n乙。", "丙。 丁。"]),
            (VnGrouping::ThreeSentences, vec!["甲。\n乙。\n丙。", "丁。"]),
            (VnGrouping::Paragraph, vec!["甲。", "乙。", "丙。 丁。"]),
        ] {
            let slides = build_vn_slides(
                &ch,
                Lang::Zh,
                &VnSettings {
                    grouping,
                    ..Default::default()
                },
            );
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
}

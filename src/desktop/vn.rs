//! Visual Novel (VN) reading mode engine for GPUI:
//! - Compatible `VnSettings` persisted in `reader.json` under `"vn"`.
//! - Sentence & quoted-dialogue slicing (`1 | 2 | 3 | Paragraph`, `keep_dialogue`).
//! - Heading, dialogue accent, scene break (`• • •`), CG image slides, ambient
//!   stage illustrations, and attached DuChinese blurred spoilers.
//! - Position conversion between paginated/scroll paragraphs and VN slides.

use crate::reader_state::count_counted_chars;
use crate::store::{ChapterBlock, ChapterView};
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VnSettings {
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

#[derive(Clone, Debug)]
pub enum VnSlideKind {
    Text {
        text: String,
        para_idx: usize,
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

    pub fn para_idx(&self) -> Option<usize> {
        match &self.kind {
            VnSlideKind::Text { para_idx, .. } => Some(*para_idx),
            VnSlideKind::Image { .. } => None,
        }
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
    let Some(group_n) = settings.grouping.count() else {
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
    if group_n <= 1 {
        return units;
    }

    // Pass 2: group up to `group_n` consecutive sentences, without mixing dialogue and narration.
    let mut grouped: Vec<(String, bool)> = Vec::new();
    let mut idx = 0usize;
    while idx < units.len() {
        let is_dlg = units[idx].1;
        if settings.keep_dialogue && is_dlg {
            grouped.push(units[idx].clone());
            idx += 1;
            continue;
        }
        let mut combined = units[idx].0.clone();
        let mut taken = 1usize;
        while taken < group_n && idx + taken < units.len() {
            if settings.keep_dialogue && units[idx + taken].1 != is_dlg {
                break;
            }
            if !combined.ends_with(' ')
                && combined
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '.')
            {
                combined.push(' ');
            }
            combined.push_str(&units[idx + taken].0);
            taken += 1;
        }
        grouped.push((combined, is_dlg));
        idx += taken;
    }
    grouped
}

fn slice_range<'a>(s: &'a str, chars: &[(usize, char)], a: usize, b: usize) -> &'a str {
    let start_b = chars.get(a).map(|(i, _)| *i).unwrap_or(s.len());
    let end_b = chars.get(b).map(|(i, _)| *i).unwrap_or(s.len());
    &s[start_b..end_b]
}

/// Build the full slide sequence for `chapter` under `settings`.
pub fn build_vn_slides(chapter: &ChapterView, korean: bool, settings: &VnSettings) -> Vec<VnSlide> {
    let mut slides: Vec<VnSlide> = Vec::new();
    let mut chars_acc = 0u64;
    let mut pending_scene_break = false;
    let mut scene_image: Option<String> = None;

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
                ChapterBlock::Heading { text, uncounted } => {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let c = if *uncounted {
                        0
                    } else {
                        count_counted_chars(trimmed, korean)
                    };
                    slides.push(VnSlide {
                        kind: VnSlideKind::Text {
                            text: trimmed.to_owned(),
                            para_idx: 0,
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
                                para_idx: *para_idx,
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

                    let pieces = slice_paragraph(trimmed, settings);
                    for (seg, is_dialogue) in pieces {
                        let c = if *uncounted {
                            0
                        } else {
                            count_counted_chars(&seg, korean)
                        };
                        slides.push(VnSlide {
                            kind: VnSlideKind::Text {
                                text: seg,
                                para_idx: *para_idx,
                                is_heading: false,
                                is_dialogue,
                                spoilers: Vec::new(),
                            },
                            chars_before: chars_acc,
                            chars_on_slide: c,
                            scene_break: std::mem::take(&mut pending_scene_break),
                            scene_image: scene_image.clone(),
                        });
                        chars_acc += c;
                    }
                }
            }
        }
    } else {
        for (pi, para) in chapter.paragraphs.iter().enumerate() {
            for (seg, is_dialogue) in slice_paragraph(para, settings) {
                let c = count_counted_chars(&seg, korean);
                slides.push(VnSlide {
                    kind: VnSlideKind::Text {
                        text: seg,
                        para_idx: pi,
                        is_heading: false,
                        is_dialogue,
                        spoilers: Vec::new(),
                    },
                    chars_before: chars_acc,
                    chars_on_slide: c,
                    scene_break: false,
                    scene_image: None,
                });
                chars_acc += c;
            }
        }
    }

    if slides.is_empty() {
        slides.push(VnSlide {
            kind: VnSlideKind::Text {
                text: chapter.label.clone(),
                para_idx: 0,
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

    slides
}

/// Map a paragraph index to the first VN slide belonging to it.
pub fn slide_for_para(slides: &[VnSlide], para_idx: usize) -> usize {
    slides
        .iter()
        .position(|s| s.para_idx().is_some_and(|p| p >= para_idx))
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
            paragraphs,
            blocks,
            char_count: 100,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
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
        let slides = build_vn_slides(&ch, false, &VnSettings::default());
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
        let slides = build_vn_slides(&ch, false, &VnSettings::default());
        assert_eq!(slides.len(), 2);
        assert!(matches!(slides[0].kind, VnSlideKind::Image { .. }));
        assert!(slides[1].scene_break);
        assert_eq!(slides[1].scene_image.as_deref(), Some("img/cg1.jpg"));
        assert_eq!(slides[1].spoilers().len(), 1);
        assert_eq!(slides[1].spoilers()[0].1, "Hello!");
    }

    #[test]
    fn groups_two_sentences_without_mixing_dialogue() {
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
        let slides = build_vn_slides(&ch, false, &set);
        assert_eq!(slides.len(), 3);
        assert_eq!(slides[0].text(), Some("第一句。第二句。"));
        assert_eq!(slides[1].text(), Some("“对话一。对话二。”"));
        assert!(slides[1].is_dialogue());
        assert_eq!(slides[2].text(), Some("第三句。"));
    }
}

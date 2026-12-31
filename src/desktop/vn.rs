//! Visual Novel (VN) reading mode engine for GPUI:
//! - Compatible `VnSettings` persisted in `reader.json` under `"vn"`.
//! - Delegates sentence/dialogue slicing, speaker extraction, and grouping to
//!   [`hanstat_reading_core::vn`].

use crate::reader_state::count_counted_chars;
use crate::store::{ChapterBlock, ChapterView};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vn::{self as core, VnBlock};
use serde::{Deserialize, Serialize};

pub use hanstat_reading_core::vn::{VnGrouping, VnStyle, prefix_chars, speaker};

pub type VnSlide = core::VnSlide<String>;
pub type VnSlideKind = core::VnSlideKind<String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VnPlacement {
    #[default]
    Center,
    Bottom,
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

/// Build the full slide sequence for `chapter` under `settings`.
pub fn build_vn_slides(chapter: &ChapterView, lang: Lang, settings: &VnSettings) -> Vec<VnSlide> {
    let blocks: Vec<VnBlock<'_, String>> = if !chapter.blocks.is_empty() {
        chapter
            .blocks
            .iter()
            .map(|block| match block {
                ChapterBlock::Rule => VnBlock::Rule,
                ChapterBlock::Image { path, .. } => VnBlock::Image(path.clone()),
                ChapterBlock::Table(_) => VnBlock::Rule,
                ChapterBlock::Heading {
                    text, uncounted, ..
                } => VnBlock::Heading {
                    text: text.as_str(),
                    para_idx: None,
                    uncounted: *uncounted,
                },
                ChapterBlock::Paragraph {
                    para_idx,
                    uncounted,
                    spoiler,
                } => VnBlock::Paragraph {
                    para_idx: *para_idx,
                    text: chapter
                        .paragraphs
                        .get(*para_idx)
                        .map(String::as_str)
                        .unwrap_or(""),
                    uncounted: *uncounted,
                    spoiler: *spoiler,
                    spoiler_id: *para_idx,
                },
            })
            .collect()
    } else {
        chapter
            .paragraphs
            .iter()
            .enumerate()
            .map(|(pi, text)| VnBlock::Paragraph {
                para_idx: pi,
                text: text.as_str(),
                uncounted: false,
                spoiler: false,
                spoiler_id: pi,
            })
            .collect()
    };

    core::build_slides(
        &blocks,
        &chapter.paragraphs,
        settings.grouping,
        settings.keep_dialogue,
        Some(&chapter.label),
        |text| count_counted_chars(text, lang),
    )
}

/// Map a slide-wide typewriter byte cutoff to a fragment-local paint cutoff:
/// `Some(0)` hides the fragment while preserving its laid-out height,
/// `Some(n)` paints the first `n` bytes, and `None` paints the entire fragment.
pub fn fragment_reveal_bytes(
    slide_visible_bytes: Option<usize>,
    fragment_display: &std::ops::Range<usize>,
) -> Option<usize> {
    slide_visible_bytes.and_then(|vis_b| {
        if vis_b <= fragment_display.start {
            Some(0)
        } else if vis_b >= fragment_display.end {
            None
        } else {
            Some(vis_b - fragment_display.start)
        }
    })
}

/// Map a paragraph index to the first VN slide belonging to it.
pub fn slide_for_para(slides: &[VnSlide], para_idx: usize) -> usize {
    core::slide_for_para(slides, para_idx)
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
            ..Default::default()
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
        assert!(matches!(slides[0].kind, VnSlideKind::Image(_)));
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

    #[test]
    fn fragment_reveal_bytes_maps_slide_cutoff_across_fragments() {
        let ch = chapter_with(vec!["甲。".into(), "乙。".into()], vec![]);
        let slides = build_vn_slides(
            &ch,
            Lang::Zh,
            &VnSettings {
                grouping: VnGrouping::TwoSentences,
                ..Default::default()
            },
        );
        assert_eq!(slides.len(), 1);
        let text = slides[0].text().unwrap();
        let frags = slides[0].fragments();
        assert_eq!(text, "甲。\n乙。");
        assert_eq!(frags.len(), 2);

        // Fully revealed
        assert_eq!(fragment_reveal_bytes(None, &frags[0].display), None);
        assert_eq!(fragment_reveal_bytes(None, &frags[1].display), None);

        // 1 char revealed ("甲" = 3 UTF-8 bytes)
        let b1 = prefix_chars(text, 1).len();
        assert_eq!(fragment_reveal_bytes(Some(b1), &frags[0].display), Some(3));
        assert_eq!(fragment_reveal_bytes(Some(b1), &frags[1].display), Some(0));

        // 2 chars revealed ("甲。" = 6 bytes) or 3 chars ("甲。\n" = 7 bytes)
        for vis in [2, 3] {
            let b = prefix_chars(text, vis).len();
            assert_eq!(fragment_reveal_bytes(Some(b), &frags[0].display), None);
            assert_eq!(fragment_reveal_bytes(Some(b), &frags[1].display), Some(0));
        }

        // 4 chars revealed ("甲。\n乙")
        let b4 = prefix_chars(text, 4).len();
        assert_eq!(fragment_reveal_bytes(Some(b4), &frags[0].display), None);
        assert_eq!(fragment_reveal_bytes(Some(b4), &frags[1].display), Some(3));
    }
}

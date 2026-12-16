use hanstat_reading_core::vn::{self as core, VnBlock, VnGrouping, VnSlideKind};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VnBuiltinScene {
    pub id: String,
    pub label: String,
}

#[uniffi::export]
pub fn vn_builtin_scenes() -> Vec<VnBuiltinScene> {
    core::VN_SCENES
        .iter()
        .map(|&(id, label)| VnBuiltinScene {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect()
}

#[uniffi::export]
pub fn vn_is_valid_local_scene_id(id: String) -> bool {
    core::is_valid_local_scene_id(&id)
}

#[uniffi::export]
pub fn vn_local_scene_id_from_bytes(bytes: Vec<u8>) -> String {
    core::local_scene_id_from_bytes(&bytes)
}

#[uniffi::export]
pub fn vn_valid_image_dimensions(width: u32, height: u32) -> bool {
    core::valid_image_dimensions(width, height)
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum VnGroupingKind {
    OneSentence,
    TwoSentences,
    ThreeSentences,
    Paragraph,
}

impl From<VnGroupingKind> for VnGrouping {
    fn from(value: VnGroupingKind) -> Self {
        match value {
            VnGroupingKind::OneSentence => Self::OneSentence,
            VnGroupingKind::TwoSentences => Self::TwoSentences,
            VnGroupingKind::ThreeSentences => Self::ThreeSentences,
            VnGroupingKind::Paragraph => Self::Paragraph,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VnTextRange {
    pub start: u32,
    pub end: u32,
    pub is_dialogue: bool,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum VnChapterBlock {
    Rule,
    Image {
        image_index: u32,
    },
    Heading {
        paragraph_index: u32,
    },
    Paragraph {
        paragraph_index: u32,
        spoiler: bool,
        spoiler_index: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VnSlideFragment {
    pub paragraph_index: u32,
    pub local_start: u32,
    pub local_end: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VnBuiltSlide {
    Text {
        text: String,
        fragments: Vec<VnSlideFragment>,
        is_heading: bool,
        is_dialogue: bool,
        spoiler_text: Option<String>,
        spoiler_index: Option<u32>,
        scene_break: bool,
        scene_image_index: Option<u32>,
    },
    Image {
        image_index: u32,
        scene_break: bool,
    },
}

fn utf16_offset(s: &str, byte_offset: usize) -> u32 {
    s[..byte_offset.min(s.len())].encode_utf16().count() as u32
}

#[uniffi::export]
pub fn vn_speaker(text: String, previous: Option<String>) -> Option<String> {
    core::speaker(&text, previous.as_deref())
}

#[uniffi::export]
pub fn vn_split_paragraph(text: String, keep_dialogue: bool) -> Vec<VnTextRange> {
    core::slice_paragraph(&text, VnGrouping::OneSentence, keep_dialogue)
        .into_iter()
        .map(|slice| VnTextRange {
            start: utf16_offset(&text, slice.start),
            end: utf16_offset(&text, slice.end),
            is_dialogue: slice.is_dialogue,
        })
        .collect()
}

#[uniffi::export]
pub fn vn_build_slides(
    paragraphs: Vec<String>,
    blocks: Vec<VnChapterBlock>,
    grouping: VnGroupingKind,
    keep_dialogue: bool,
) -> Vec<VnBuiltSlide> {
    let core_blocks: Vec<VnBlock<'_, u32>> = blocks
        .iter()
        .map(|b| match b {
            VnChapterBlock::Rule => VnBlock::Rule,
            VnChapterBlock::Image { image_index } => VnBlock::Image(*image_index),
            VnChapterBlock::Heading { paragraph_index } => {
                let idx = *paragraph_index as usize;
                VnBlock::Heading {
                    text: paragraphs.get(idx).map(String::as_str).unwrap_or(""),
                    para_idx: Some(idx),
                    uncounted: false,
                }
            }
            VnChapterBlock::Paragraph {
                paragraph_index,
                spoiler,
                spoiler_index,
            } => {
                let idx = *paragraph_index as usize;
                VnBlock::Paragraph {
                    para_idx: idx,
                    text: paragraphs.get(idx).map(String::as_str).unwrap_or(""),
                    uncounted: false,
                    spoiler: *spoiler,
                    spoiler_id: spoiler_index.unwrap_or(*paragraph_index) as usize,
                }
            }
        })
        .collect();

    core::build_slides(
        &core_blocks,
        &paragraphs,
        grouping.into(),
        keep_dialogue,
        None,
        |_| 0,
    )
    .into_iter()
    .map(|slide| match slide.kind {
        VnSlideKind::Image(image_index) => VnBuiltSlide::Image {
            image_index,
            scene_break: slide.scene_break,
        },
        VnSlideKind::Text {
            text,
            fragments,
            is_heading,
            is_dialogue,
            spoilers,
        } => {
            let out_fragments = fragments
                .into_iter()
                .map(|f| {
                    let para = paragraphs.get(f.para).map(String::as_str).unwrap_or("");
                    let end_byte = f.source_start + f.display.len();
                    VnSlideFragment {
                        paragraph_index: f.para as u32,
                        local_start: utf16_offset(para, f.source_start),
                        local_end: utf16_offset(para, end_byte),
                        text: text[f.display].to_owned(),
                    }
                })
                .collect();
            let spoiler_index = spoilers.first().map(|(id, _)| *id as u32);
            let spoiler_text = if spoilers.is_empty() {
                None
            } else {
                Some(
                    spoilers
                        .into_iter()
                        .map(|(_, s)| s)
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            };
            VnBuiltSlide::Text {
                text,
                fragments: out_fragments,
                is_heading,
                is_dialogue,
                spoiler_text,
                spoiler_index,
                scene_break: slide.scene_break,
                scene_image_index: slide.scene_image,
            }
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_handle_supplementary_characters() {
        let para = " 𠀀第一句。 第二句。";
        let ranges = vn_split_paragraph(para.to_owned(), true);
        assert_eq!(ranges.len(), 2);
        let u16s: Vec<u16> = para.encode_utf16().collect();
        let s0 =
            String::from_utf16(&u16s[ranges[0].start as usize..ranges[0].end as usize]).unwrap();
        let s1 =
            String::from_utf16(&u16s[ranges[1].start as usize..ranges[1].end as usize]).unwrap();
        assert_eq!(s0, "𠀀第一句。");
        assert_eq!(s1, "第二句。");
    }

    #[test]
    fn builds_grouped_slides_with_utf16_fragments_and_images() {
        let paragraphs = vec![
            "甲。".to_owned(),
            " 乙。".to_owned(),
            "丙。 丁。".to_owned(),
        ];
        let blocks = vec![
            VnChapterBlock::Image { image_index: 0 },
            VnChapterBlock::Rule,
            VnChapterBlock::Paragraph {
                paragraph_index: 0,
                spoiler: false,
                spoiler_index: None,
            },
            VnChapterBlock::Paragraph {
                paragraph_index: 1,
                spoiler: false,
                spoiler_index: None,
            },
            VnChapterBlock::Paragraph {
                paragraph_index: 2,
                spoiler: false,
                spoiler_index: None,
            },
        ];
        let slides = vn_build_slides(paragraphs, blocks, VnGroupingKind::TwoSentences, true);
        assert_eq!(slides.len(), 3);
        assert_eq!(
            slides[0],
            VnBuiltSlide::Image {
                image_index: 0,
                scene_break: false,
            }
        );
        match &slides[1] {
            VnBuiltSlide::Text {
                text,
                fragments,
                scene_break,
                scene_image_index,
                ..
            } => {
                assert_eq!(text, "甲。\n乙。");
                assert!(*scene_break);
                assert_eq!(*scene_image_index, Some(0));
                assert_eq!(fragments.len(), 2);
                assert_eq!(fragments[1].paragraph_index, 1);
                assert_eq!(fragments[1].local_start, 1);
                assert_eq!(fragments[1].local_end, 3);
                assert_eq!(fragments[1].text, "乙。");
            }
            _ => panic!("expected text slide"),
        }
    }
}

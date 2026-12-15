use serde::{Deserialize, Serialize};

/// A position in the shared chapter tree, independent of the screen and font.
/// A chapter with no text still has a position at offset zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookPosition {
    pub spine: u32,
    /// An offset in the chapter's source characters, including block boundaries.
    pub source: u32,
}

/// Converts between Rust character offsets and the UTF-16 offsets used by WebView.
pub struct ChapterOffsets {
    utf16: Vec<u32>,
}

impl ChapterOffsets {
    pub fn new(source: &[char]) -> Self {
        let mut utf16 = Vec::with_capacity(source.len() + 1);
        utf16.push(0);
        let mut offset = 0;
        for ch in source {
            offset += ch.len_utf16() as u32;
            utf16.push(offset);
        }
        Self { utf16 }
    }

    pub fn to_utf16(&self, source: u32) -> Option<u32> {
        self.utf16.get(source as usize).copied()
    }

    /// An offset between surrogate halves belongs to their single source character.
    pub fn to_source(&self, utf16: u32) -> Option<u32> {
        match self.utf16.binary_search(&utf16) {
            Ok(source) => Some(source as u32),
            Err(next) if next < self.utf16.len() => Some((next - 1) as u32),
            Err(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{self, Source};

    #[test]
    fn offsets_round_trip_ruby_combining_marks_and_supplementary_han() {
        let text = "<p>门<ruby>𠀀<rt>hē</rt></ruby>e\u{301}</p><p>下一段</p>";
        let doc = scraper::Html::parse_document(text);
        let chapter = tree::build_doc(
            &doc,
            &tree::ua_rules(),
            &tree::rules(""),
            Source::Epub {
                path: "text/chapter.xhtml".into(),
                base: "text".into(),
                duchinese: false,
                lang: crate::lang::Lang::Zh,
            },
        );
        assert!(chapter.chars.contains(&'\0'));
        assert!(!chapter.chars.contains(&'h'));
        let offsets = ChapterOffsets::new(&chapter.chars);
        for source in 0..=chapter.chars.len() as u32 {
            let utf16 = offsets.to_utf16(source).unwrap();
            assert_eq!(offsets.to_source(utf16), Some(source));
        }
        let supplementary = chapter.chars.iter().position(|&c| c == '𠀀').unwrap() as u32;
        let first_half = offsets.to_utf16(supplementary).unwrap();
        assert_eq!(offsets.to_source(first_half + 1), Some(supplementary));
        assert_eq!(offsets.to_utf16(supplementary + 1), Some(first_half + 2));
    }

    #[test]
    fn illustration_only_chapters_keep_their_start() {
        let doc = scraper::Html::parse_document(r#"<img src="../image.jpg" />"#);
        let chapter = tree::build_doc(
            &doc,
            &tree::ua_rules(),
            &tree::rules(""),
            Source::Epub {
                path: "text/image.xhtml".into(),
                base: "text".into(),
                duchinese: false,
                lang: crate::lang::Lang::Zh,
            },
        );
        assert!(chapter.chars.iter().all(|&c| c == '\0'));
        let offsets = ChapterOffsets::new(&chapter.chars);
        assert_eq!(offsets.to_source(0), Some(0));
        assert_eq!(offsets.to_utf16(0), Some(0));
        assert_eq!(offsets.to_source(chapter.chars.len() as u32 + 1), None);
    }
}

//! Reader word highlights for Chinese cut as the Library counts them: thin
//! UniFFI wrapper over [`hanstat_analysis::reader_words::ChineseCutter`].

use crate::vocab::{HighlightSpan, VocabMatcher, highlight_code};
use crate::{ReaderError, analysis};
use hanstat_analysis::reader_words::{self, ChineseCutter as CoreCutter};
use hanstat_analysis::script::Variant;
use hanstat_reading_core::lang::Lang;
use std::sync::Arc;

#[derive(uniffi::Object)]
pub struct ChineseCutter(pub(crate) CoreCutter);

#[uniffi::export]
impl ChineseCutter {
    /// For one book: `profile_path` its shelf profile (word counts and the
    /// names its analysis found), `traditional` how its text is written.
    #[uniffi::constructor]
    pub fn new(
        matcher: Arc<VocabMatcher>,
        profile_path: Option<String>,
        traditional: bool,
    ) -> Result<Arc<Self>, ReaderError> {
        let profile =
            profile_path.and_then(|p| crate::library::load_profile_words(std::path::Path::new(&p)));
        let variant = if traditional {
            Variant::Traditional
        } else {
            Variant::Simplified
        };
        let words = profile.as_ref().map(|(w, _)| w.as_slice());
        let names = profile.as_ref().map_or(&[][..], |(_, n)| n.as_slice());
        let inner = CoreCutter::new(
            analysis::current_kind(),
            matcher.user_names(Lang::Zh),
            &matcher.seg_known_zh,
            words,
            names,
            variant,
        )
        .map_err(|detail| ReaderError::Open { detail })?;
        Ok(Arc::new(Self(inner)))
    }

    /// Highlight spans (UTF-16) for a chapter's text, like
    /// `VocabMatcher::highlight_chapter` but with this book's cut.
    pub fn highlight(
        &self,
        matcher: Arc<VocabMatcher>,
        text: String,
        mode: u8,
    ) -> Vec<HighlightSpan> {
        if mode == 0 || text.is_empty() {
            return Vec::new();
        }
        let marks = self.0.highlight(
            &text,
            matcher.table(Lang::Zh),
            matcher.names(Lang::Zh),
            |st| highlight_code(mode, st.into()).is_some(),
        );
        reader_words::marks_to_utf16(&text, &marks)
            .into_iter()
            .filter_map(|(start, end, st)| {
                highlight_code(mode, st.into()).map(|status| HighlightSpan { start, end, status })
            })
            .collect()
    }

    /// The book's word (as highlighted) round the character at UTF-16
    /// `offset` of `text`: desktop `Words::word_around`, for the popup's
    /// entry of a word no dictionary has. `None` off Han text.
    pub fn word_around(&self, text: String, offset: u32) -> Option<BookWord> {
        self.0
            .word_around_utf16(&text, offset)
            .map(|(start, end, word)| BookWord { start, end, word })
    }
}

/// Builds the word lists the first lookup in a Chinese book needs (jieba's
/// dictionary, the idioms, the script phrases): over a second on an e-reader.
#[uniffi::export]
pub fn warm_chinese_lookup() {
    // Long enough for an idiom, and in no list.
    const TEXT: &str = "一丁七万丈";
    let _ = hanstat_reading_core::script::fold_s2t(TEXT);
    let kind = hanstat_analysis::segment::SegmenterKind::Jieba;
    if let Ok(cutter) = CoreCutter::new(kind, &[], &[], None, &[], Variant::Simplified) {
        let _ = cutter.cut_text(TEXT);
    }
}

/// A word of the book's cut: UTF-16 `start..end` in the text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BookWord {
    pub start: u32,
    pub end: u32,
    pub word: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::{LangVocabInput, VocabSnapshotInput};

    fn input(names: &[&str]) -> VocabSnapshotInput {
        VocabSnapshotInput {
            per_lang: vec![LangVocabInput {
                lang: "zh".into(),
                names: names.iter().map(|s| (*s).to_owned()).collect(),
                ..Default::default()
            }],
            match_script_variants: true,
            match_word_forms: true,
            ..Default::default()
        }
    }

    #[test]
    fn names_stay_whole_and_spans_are_utf16() {
        let text = "Hi，蒋舸没有来。𠀀蒋舸走了。".to_owned();
        let plain = VocabMatcher::new(input(&[]));
        let named = VocabMatcher::new(input(&["蒋舸"]));
        let cutter = ChineseCutter::new(named.clone(), None, false).unwrap();
        let spans = cutter.highlight(plain.clone(), text.clone(), 1);
        let u16: Vec<u16> = text.encode_utf16().collect();
        let at = |s: &str| {
            let needle: Vec<u16> = s.encode_utf16().collect();
            u16.windows(needle.len())
                .position(|w| w == needle.as_slice())
                .unwrap() as u32
        };
        let first = at("蒋舸");
        assert!(
            spans.iter().any(|s| s.start == first && s.end == first + 2),
            "{spans:?}"
        );
        // After a character outside the BMP (two UTF-16 units).
        let second = at("𠀀") + 2;
        assert!(
            spans
                .iter()
                .any(|s| s.start == second && s.end == second + 2),
            "{spans:?}"
        );
        // The word round a character in the middle of a name.
        let around = cutter.word_around(text.clone(), second + 1).unwrap();
        assert_eq!(
            around,
            BookWord {
                start: second,
                end: second + 2,
                word: "蒋舸".into()
            }
        );
        assert_eq!(cutter.word_around(text, 0), None);
    }
}

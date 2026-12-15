//! File extraction with the desktop's cached analysis options.

pub use hanstat_reading_core::extract::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputOptions {
    pub encoding: EncodingChoice,
    pub language: LanguageChoice,
}

impl InputOptions {
    pub fn load(self, path: &Path, cache: Option<&crate::cache::Cache>) -> Result<Book, String> {
        let mut book =
            crate::book_cache::load_for_language(path, self.encoding, self.language, cache)?;
        book.lang = self.language.resolve(book.lang);
        Ok(book)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    #[test]
    fn korean_input_handles_explicit_legacy_encoding_and_nfd() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.txt");
        let text = "화창한 날에는 韓屋에 갔어요.";
        std::fs::write(&path, encoding_rs::EUC_KR.encode(text).0).unwrap();
        let encoding = EncodingChoice::from_label("CP949").unwrap();
        let input = InputOptions {
            encoding,
            language: LanguageChoice::Auto,
        };
        let book = input.load(&path, None).unwrap();
        assert!(book.lang.is_ko());
        assert_eq!(book.sections[0].paragraphs[0], text);
        let forced = InputOptions {
            language: LanguageChoice::Chinese,
            ..input
        }
        .load(&path, None)
        .unwrap();
        assert!(forced.lang.is_zh());
        std::fs::write(&path, text.nfd().collect::<String>()).unwrap();
        assert!(
            InputOptions::default()
                .load(&path, None)
                .unwrap()
                .lang
                .is_ko()
        );
    }
}

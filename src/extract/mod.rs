//! Turning files into a list of sections made of paragraphs.

pub mod epub;
pub mod html;
pub mod txt;

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum SectionKind {
    /// Normal reading-order content.
    Body,
    /// EPUB3 navigation document (table of contents) that is also in the spine.
    Nav,
    /// Spine item marked linear="no" (usually notes, pop-ups).
    NonLinear,
    /// TXT text before the first detected chapter heading.
    FrontMatter,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub label: String,
    /// Path inside the EPUB, if any.
    pub href: Option<String>,
    pub kind: SectionKind,
    /// Paragraphs; a paragraph boundary is always a word/sentence boundary.
    pub paragraphs: Vec<String>,
}

impl Section {
    pub fn default_included(&self) -> bool {
        !matches!(self.kind, SectionKind::Nav)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Book {
    pub title: Option<String>,
    pub format: &'static str,
    pub korean: bool,
    pub sections: Vec<Section>,
    /// Human-readable notes about how the file was read (encoding, skipped items, ...).
    pub notes: Vec<String>,
    /// EPUB: the cover image as stored in the book (JPEG, PNG, GIF or WebP).
    #[serde(skip)]
    pub cover: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EncodingChoice {
    #[default]
    Auto,
    Utf8,
    Gb18030,
    Big5,
    EucKr,
    Utf16Le,
    Utf16Be,
}

impl EncodingChoice {
    pub const ALL: [EncodingChoice; 7] = [
        Self::Auto,
        Self::Utf8,
        Self::Gb18030,
        Self::Big5,
        Self::EucKr,
        Self::Utf16Le,
        Self::Utf16Be,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto-detect",
            Self::Utf8 => "UTF-8",
            Self::Gb18030 => "GB18030 / GBK",
            Self::Big5 => "Big5",
            Self::EucKr => "Korean (EUC-KR / CP949)",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        if label.eq_ignore_ascii_case("auto") {
            return Some(Self::Auto);
        }
        if label.eq_ignore_ascii_case("cp949") {
            return Some(Self::EucKr);
        }
        let encoding = encoding_rs::Encoding::for_label(label.as_bytes())?;
        Self::ALL
            .into_iter()
            .find(|choice| choice.encoding() == Some(encoding))
            .or_else(|| (encoding == encoding_rs::GBK).then_some(Self::Gb18030))
    }

    pub fn encoding(self) -> Option<&'static encoding_rs::Encoding> {
        Some(match self {
            Self::Auto => return None,
            Self::Utf8 => encoding_rs::UTF_8,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::Big5 => encoding_rs::BIG5,
            Self::EucKr => encoding_rs::EUC_KR,
            Self::Utf16Le => encoding_rs::UTF_16LE,
            Self::Utf16Be => encoding_rs::UTF_16BE,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguageChoice {
    #[default]
    Auto,
    Chinese,
    Korean,
}

impl LanguageChoice {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Chinese, Self::Korean];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto-detect",
            Self::Chinese => "Chinese",
            Self::Korean => "Korean",
        }
    }

    pub fn korean(self, detected: bool) -> bool {
        match self {
            Self::Auto => detected,
            Self::Chinese => false,
            Self::Korean => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputOptions {
    pub encoding: EncodingChoice,
    pub language: LanguageChoice,
}

impl InputOptions {
    pub fn load(self, path: &Path, cache: Option<&crate::cache::Cache>) -> Result<Book, String> {
        let mut book = crate::book_cache::load(path, self.encoding, cache)?;
        book.korean = self.language.korean(book.korean);
        Ok(book)
    }
}

pub fn load(path: &Path, enc: EncodingChoice) -> Result<Book, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let is_zip = bytes.starts_with(b"PK\x03\x04");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_zip || ext == "epub" {
        if !is_zip {
            return Err("File has .epub extension but is not a ZIP archive.".into());
        }
        epub::load(bytes)
    } else {
        Ok(txt::load(&bytes, enc))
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
        assert!(book.korean);
        assert_eq!(book.sections[0].paragraphs[0], text);
        let forced = InputOptions {
            language: LanguageChoice::Chinese,
            ..input
        }
        .load(&path, None)
        .unwrap();
        assert!(!forced.korean);
        std::fs::write(&path, text.nfd().collect::<String>()).unwrap();
        assert!(InputOptions::default().load(&path, None).unwrap().korean);
    }
}

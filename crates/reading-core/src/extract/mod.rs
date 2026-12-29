//! Turning files into a list of sections made of paragraphs.

pub mod aozora;
pub mod epub;
pub mod html;
pub mod latin_detect;
pub mod txt;

use crate::lang::Lang;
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
    pub lang: Lang,
    /// Optional BCP 47 regional tag from EPUB `<dc:language>` (e.g. `"en-GB"`,
    /// `"de-CH"`, `"fr-CA"`), used for locale-sensitive typography and TTS defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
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
    Windows1252,
    Gb18030,
    Big5,
    EucKr,
    Utf16Le,
    Utf16Be,
}

impl EncodingChoice {
    pub const ALL: [EncodingChoice; 8] = [
        Self::Auto,
        Self::Utf8,
        Self::Windows1252,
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
            Self::Windows1252 => "Western European (Windows-1252 / Latin-1)",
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
        if label.eq_ignore_ascii_case("latin-1") || label.eq_ignore_ascii_case("latin1") {
            return Some(Self::Windows1252);
        }
        let encoding = encoding_rs::Encoding::for_label(label.as_bytes())?;
        Self::ALL
            .into_iter()
            .find(|choice| choice.encoding() == Some(encoding))
            .or_else(|| (encoding == encoding_rs::GBK).then_some(Self::Gb18030))
            .or_else(|| (encoding == encoding_rs::ISO_8859_15).then_some(Self::Windows1252))
    }

    pub fn encoding(self) -> Option<&'static encoding_rs::Encoding> {
        Some(match self {
            Self::Auto => return None,
            Self::Utf8 => encoding_rs::UTF_8,
            Self::Windows1252 => encoding_rs::WINDOWS_1252,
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
    Japanese,
    English,
    German,
    French,
    Spanish,
    Indonesian,
}

impl LanguageChoice {
    pub const ALL: [Self; 9] = [
        Self::Auto,
        Self::Chinese,
        Self::Korean,
        Self::Japanese,
        Self::English,
        Self::German,
        Self::French,
        Self::Spanish,
        Self::Indonesian,
    ];

    pub const fn from_lang(lang: Lang) -> Self {
        match lang {
            Lang::Zh => Self::Chinese,
            Lang::Ko => Self::Korean,
            Lang::Ja => Self::Japanese,
            Lang::En => Self::English,
            Lang::De => Self::German,
            Lang::Fr => Self::French,
            Lang::Es => Self::Spanish,
            Lang::Id => Self::Indonesian,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto-detect",
            Self::Chinese => "Chinese",
            Self::Korean => "Korean",
            Self::Japanese => "Japanese",
            Self::English => "English",
            Self::German => "German",
            Self::French => "French",
            Self::Spanish => "Spanish",
            Self::Indonesian => "Indonesian",
        }
    }

    /// The book's language: the one chosen, or the `detected` one.
    pub fn resolve(self, detected: Lang) -> Lang {
        match self {
            Self::Auto => detected,
            Self::Chinese => Lang::Zh,
            Self::Korean => Lang::Ko,
            Self::Japanese => Lang::Ja,
            Self::English => Lang::En,
            Self::German => Lang::De,
            Self::French => Lang::Fr,
            Self::Spanish => Lang::Es,
            Self::Indonesian => Lang::Id,
        }
    }
}

pub fn load(path: &Path, enc: EncodingChoice) -> Result<Book, String> {
    load_for_language(path, enc, LanguageChoice::Auto)
}

pub fn load_for_language(
    path: &Path,
    enc: EncodingChoice,
    language: LanguageChoice,
) -> Result<Book, String> {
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
        epub::load_for_language(bytes, language)
    } else {
        txt::try_load_for_language(&bytes, enc, language)
    }
}

//! Book languages: one value per language ([`Lang`]) and a table of what
//! differs between them ([`LangSpec`], [`LANGS`]). See
//! `docs/japanese-plan.md` §2: a new language is a new row here plus its
//! data, not a new branch at every call site.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::{Index, IndexMut};

/// The language a book is read and analysed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    #[default]
    Zh,
    Ko,
    Ja,
    En,
    De,
    Fr,
    Es,
    Id,
}

/// What is counted as a book's length and reading speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountUnit {
    /// Han characters (Chinese).
    Han,
    /// Hangul syllables (Korean).
    Syllables,
    /// Kana and kanji (Japanese 文字).
    KanaKanji,
    /// Lexical words (English, German, French, Spanish, Indonesian).
    Words,
}

impl CountUnit {
    /// Plural, lower case, for "… per minute" labels.
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Han => "characters",
            Self::Syllables => "syllables",
            Self::KanaKanji => "characters",
            Self::Words => "words",
        }
    }

    /// Plural for tight places.
    pub const fn plural_short(self) -> &'static str {
        match self {
            Self::Han | Self::KanaKanji => "chars",
            Self::Syllables => "syllables",
            Self::Words => "words",
        }
    }

    /// Plural, capitalised, for column and tile titles.
    pub const fn plural_title(self) -> &'static str {
        match self {
            Self::Han | Self::KanaKanji => "Characters",
            Self::Syllables => "Syllables",
            Self::Words => "Words",
        }
    }

    /// Short speed unit label (`"CPM"`, `"SPM"`, `"WPM"`).
    pub const fn speed_short(self) -> &'static str {
        match self {
            Self::Han | Self::KanaKanji => "CPM",
            Self::Syllables => "SPM",
            Self::Words => "WPM",
        }
    }
}

/// Everything about a language that is data rather than code.
#[derive(Debug)]
pub struct LangSpec {
    pub lang: Lang,
    /// BCP 47 primary subtag, used in stored data and wire formats.
    pub tag: &'static str,
    /// English name: the UI's and the Library file's (`"Chinese"`).
    pub name: &'static str,
    /// The name in the language itself.
    pub native: &'static str,
    /// Other `dc:language` codes that mean this language (ISO 639-2 and
    /// common mistakes), lower case.
    pub other_codes: &'static [&'static str],
    pub count_unit: CountUnit,
    /// Default reading speed in `count_unit` per minute.
    pub default_speed: f32,
}

pub static LANGS: [LangSpec; Lang::COUNT] = [
    LangSpec {
        lang: Lang::Zh,
        tag: "zh",
        name: "Chinese",
        native: "中文",
        other_codes: &["chi", "zho", "cmn", "yue", "lzh"],
        count_unit: CountUnit::Han,
        default_speed: 300.0,
    },
    LangSpec {
        lang: Lang::Ko,
        tag: "ko",
        name: "Korean",
        native: "한국어",
        other_codes: &["kor", "kr"],
        count_unit: CountUnit::Syllables,
        default_speed: 300.0,
    },
    LangSpec {
        lang: Lang::Ja,
        tag: "ja",
        name: "Japanese",
        native: "日本語",
        other_codes: &["jpn", "jp"],
        count_unit: CountUnit::KanaKanji,
        default_speed: 300.0,
    },
    LangSpec {
        lang: Lang::En,
        tag: "en",
        name: "English",
        native: "English",
        other_codes: &["eng"],
        count_unit: CountUnit::Words,
        default_speed: 220.0,
    },
    LangSpec {
        lang: Lang::De,
        tag: "de",
        name: "German",
        native: "Deutsch",
        other_codes: &["deu", "ger"],
        count_unit: CountUnit::Words,
        default_speed: 200.0,
    },
    LangSpec {
        lang: Lang::Fr,
        tag: "fr",
        name: "French",
        native: "Français",
        other_codes: &["fra", "fre"],
        count_unit: CountUnit::Words,
        default_speed: 210.0,
    },
    LangSpec {
        lang: Lang::Es,
        tag: "es",
        name: "Spanish",
        native: "Español",
        other_codes: &["spa"],
        count_unit: CountUnit::Words,
        default_speed: 210.0,
    },
    LangSpec {
        lang: Lang::Id,
        tag: "id",
        name: "Indonesian",
        native: "Bahasa Indonesia",
        other_codes: &["ind", "in"],
        count_unit: CountUnit::Words,
        default_speed: 200.0,
    },
];

impl Lang {
    pub const COUNT: usize = 8;
    pub const ALL: [Lang; Lang::COUNT] = [
        Lang::Zh,
        Lang::Ko,
        Lang::Ja,
        Lang::En,
        Lang::De,
        Lang::Fr,
        Lang::Es,
        Lang::Id,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn spec(self) -> &'static LangSpec {
        &LANGS[self.index()]
    }

    pub fn tag(self) -> &'static str {
        self.spec().tag
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub const fn is_zh(self) -> bool {
        matches!(self, Lang::Zh)
    }

    pub const fn is_ko(self) -> bool {
        matches!(self, Lang::Ko)
    }

    pub const fn is_ja(self) -> bool {
        matches!(self, Lang::Ja)
    }

    pub const fn is_en(self) -> bool {
        matches!(self, Lang::En)
    }

    pub const fn is_de(self) -> bool {
        matches!(self, Lang::De)
    }

    pub const fn is_fr(self) -> bool {
        matches!(self, Lang::Fr)
    }

    pub const fn is_es(self) -> bool {
        matches!(self, Lang::Es)
    }

    pub const fn is_id(self) -> bool {
        matches!(self, Lang::Id)
    }

    /// True for Latin-script languages (`En`, `De`, `Fr`, `Es`, `Id`).
    pub const fn is_latin(self) -> bool {
        matches!(self, Lang::En | Lang::De | Lang::Fr | Lang::Es | Lang::Id)
    }

    /// Labels of the five groups of word lengths ([`Lang::word_length_group`]).
    pub const fn word_length_labels(self) -> [&'static str; 5] {
        if self.is_latin() {
            ["1–2", "3–4", "5–6", "7–8", "9+"]
        } else {
            ["1", "2", "3", "4", "5+"]
        }
    }

    /// Which of the five word-length groups `word` belongs to. Words written
    /// with letters are longer, so theirs are two letters wide.
    pub fn word_length_group(self, word: &str) -> usize {
        let length = word.chars().count().max(1);
        let group = if self.is_latin() {
            length.div_ceil(2)
        } else {
            length
        };
        group.min(5) - 1
    }

    /// True for East Asian languages (`Zh`, `Ko`, `Ja`).
    pub const fn is_cjk(self) -> bool {
        matches!(self, Lang::Zh | Lang::Ko | Lang::Ja)
    }

    /// The language of data stored as the old Chinese/Korean flag.
    pub const fn from_korean(korean: bool) -> Lang {
        if korean { Lang::Ko } else { Lang::Zh }
    }

    /// A language code (`ja`, `ja-JP`, `jpn`, `zh_Hant`), any case.
    pub fn from_code(code: &str) -> Option<Lang> {
        let code = code.trim();
        let primary = code.split(['-', '_']).next().unwrap_or("");
        LANGS
            .iter()
            .find(|s| {
                primary.eq_ignore_ascii_case(s.tag)
                    || s.other_codes
                        .iter()
                        .any(|c| primary.eq_ignore_ascii_case(c))
            })
            .map(|s| s.lang)
    }

    /// An English name as stored in the Library file (`"Korean"`).
    pub fn from_name(name: &str) -> Option<Lang> {
        LANGS
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
            .map(|s| s.lang)
    }
}

impl Serialize for Lang {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.tag())
    }
}

/// Reads a tag (`"ja"`) or an English name (`"Japanese"`).
impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Lang::from_code(&s)
            .or_else(|| Lang::from_name(&s))
            .ok_or_else(|| serde::de::Error::custom(format!("unknown language {s:?}")))
    }
}

/// A field that held the old Chinese/Korean flag and now holds a language:
/// reads `true`/`false` (Korean/Chinese), a tag or a name. Use with
/// `#[serde(alias = "korean", deserialize_with = "…::de_lang_or_korean")]`.
pub fn de_lang_or_korean<'de, D: Deserializer<'de>>(d: D) -> Result<Lang, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Flag(bool),
        Lang(Lang),
    }
    Ok(match Either::deserialize(d)? {
        Either::Flag(k) => Lang::from_korean(k),
        Either::Lang(l) => l,
    })
}

/// One value per language, indexed by [`Lang`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerLang<T>(pub [T; Lang::COUNT]);

impl<T> PerLang<T> {
    /// `f`'s value for each language.
    pub fn from_fn(mut f: impl FnMut(Lang) -> T) -> Self {
        PerLang(std::array::from_fn(|i| f(Lang::ALL[i])))
    }

    pub fn iter(&self) -> impl Iterator<Item = (Lang, &T)> {
        Lang::ALL.into_iter().zip(self.0.iter())
    }
}

impl<T> Index<Lang> for PerLang<T> {
    type Output = T;
    fn index(&self, l: Lang) -> &T {
        &self.0[l.index()]
    }
}

impl<T> IndexMut<Lang> for PerLang<T> {
    fn index_mut(&mut self, l: Lang) -> &mut T {
        &mut self.0[l.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows_are_in_enum_order() {
        for l in Lang::ALL {
            assert_eq!(l.spec().lang, l);
        }
    }

    #[test]
    fn codes_and_names() {
        assert_eq!(Lang::from_code("ja-JP"), Some(Lang::Ja));
        assert_eq!(Lang::from_code("JPN"), Some(Lang::Ja));
        assert_eq!(Lang::from_code("zh_Hant"), Some(Lang::Zh));
        assert_eq!(Lang::from_code("ko"), Some(Lang::Ko));
        assert_eq!(Lang::from_code("en"), Some(Lang::En));
        assert_eq!(Lang::from_code("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_code("de-CH"), Some(Lang::De));
        assert_eq!(Lang::from_code("ger"), Some(Lang::De));
        assert_eq!(Lang::from_code("fr-CA"), Some(Lang::Fr));
        assert_eq!(Lang::from_code("fre"), Some(Lang::Fr));
        assert_eq!(Lang::from_code("es"), Some(Lang::Es));
        assert_eq!(Lang::from_code("es-MX"), Some(Lang::Es));
        assert_eq!(Lang::from_code("spa"), Some(Lang::Es));
        assert_eq!(Lang::from_code("id"), Some(Lang::Id));
        assert_eq!(Lang::from_code("id-ID"), Some(Lang::Id));
        assert_eq!(Lang::from_code("ind"), Some(Lang::Id));
        assert_eq!(Lang::from_code("in"), Some(Lang::Id));
        assert_eq!(Lang::from_code("ms"), None);
        assert_eq!(Lang::from_code("it"), None);
        assert_eq!(Lang::from_code("und"), None);
        assert_eq!(Lang::from_name("Japanese"), Some(Lang::Ja));
        assert_eq!(Lang::from_name("German"), Some(Lang::De));
        assert_eq!(Lang::from_name("French"), Some(Lang::Fr));
        assert_eq!(Lang::from_name("Spanish"), Some(Lang::Es));
        assert_eq!(Lang::from_name("Indonesian"), Some(Lang::Id));
        assert_eq!(Lang::from_name("English"), Some(Lang::En));
        let l: Lang = serde_json::from_str("\"Korean\"").unwrap();
        assert_eq!(l, Lang::Ko);
        assert_eq!(serde_json::to_string(&Lang::Ja).unwrap(), "\"ja\"");
    }

    #[test]
    fn old_korean_flags_read_as_languages() {
        #[derive(Deserialize)]
        struct Row {
            #[serde(default, alias = "korean", deserialize_with = "de_lang_or_korean")]
            lang: Lang,
        }
        let r = |j: &str| serde_json::from_str::<Row>(j).unwrap().lang;
        assert_eq!(r(r#"{"korean":true}"#), Lang::Ko);
        assert_eq!(r(r#"{"korean":false}"#), Lang::Zh);
        assert_eq!(r(r#"{"lang":"ja"}"#), Lang::Ja);
        assert_eq!(r(r#"{}"#), Lang::Zh);
    }
}

//! Words known outside Anki: graded vocabulary levels and imported word lists.
//!
//! Chinese: the HSK 3.0 vocabulary of the 2025 《HSK 考试大纲》
//! (中外语言交流合作中心, in force from July 2026), bundled in
//! `data/HSK30-2025.tsv`; and, ticked separately, the HSK 3.0 vocabulary as first
//! published, in the 2021 standard GF 0025-2021 《国际中文教育中文水平等级标准》,
//! in `data/HSK30-2021.tsv`, the HSK 2.0 levels 1–6 (the
//! 2012 revision of the new HSK lists, Simplified) in `data/HSK20-2012.tsv`,
//! and the TOCFL levels of SC-TOP's 華語八千詞表 (2024-09 edition,
//! Traditional), in `data/TOCFL-2024.tsv`.
//!
//! Books marked read in the Library count too: the most frequent of their
//! words, taken when the book was marked ([`ReadBook`], [`read_selection`]).
//!
//! Only imported lists are given to the segmenter, to join words it split
//! ([`Settings::segmenter_words`]). Words marked with + and the words of books
//! read are the segmenter's own tokens: joining them elsewhere gains little,
//! and each change would mean segmenting every Chinese book again.
//!
//! The ticked levels and the imported lists (copied in, so the source files
//! may move) are saved in `%LOCALAPPDATA%\hanstat\known.json`.

use crate::anki::{self, Knowledge};
use crate::chars;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vocab::{self, Curriculum};
use hanstat_sync::lan::{VocabWordMark, VocabWordStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn stamp_toggle(map: &mut BTreeMap<String, i64>, key: String, on: bool) {
    let prev = map.entry(key).or_default();
    let ts = (now_unix_ms() as i64).max(prev.saturating_abs().saturating_add(1));
    *prev = if on { ts } else { -ts };
}

fn new_stable_id(prefix: &str) -> String {
    let mut buf = [0u8; 8];
    let _ = getrandom::fill(&mut buf);
    format!("{prefix}-{}", hanstat_sync::pake::hex_encode(&buf))
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VocabSyncMeta {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub across: BTreeMap<String, hanstat_sync::lan::AcrossMeta>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub level_states: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_states: BTreeMap<String, BTreeMap<String, VocabWordMark>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_states: BTreeMap<String, BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub taken_back_states: BTreeMap<String, BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_lists: BTreeMap<String, u64>,
}

impl VocabSyncMeta {
    pub fn is_empty(&self) -> bool {
        self.across.is_empty()
            && self.level_states.is_empty()
            && self.word_states.is_empty()
            && self.name_states.is_empty()
            && self.taken_back_states.is_empty()
            && self.deleted_lists.is_empty()
    }
}

/// The bundled lists, shared with Android (`hanstat_reading_core::vocab`):
/// (level, word), each word once, at the lowest level it is introduced.
static HSK: LazyLock<&[(u8, &str)]> = LazyLock::new(|| vocab::entries(Curriculum::Hsk2025));
static HSK2021: LazyLock<&[(u8, &str)]> = LazyLock::new(|| vocab::entries(Curriculum::Hsk2021));
static HSK2: LazyLock<&[(u8, &str)]> = LazyLock::new(|| vocab::entries(Curriculum::Hsk2));
static TOCFL: LazyLock<&[(u8, &str)]> = LazyLock::new(|| vocab::entries(Curriculum::Tocfl));

/// HSK 3.0 bands (2025 and 2021 lists): 1–6, and 7 for the shared 7–9 list.
pub const BANDS: [u8; 7] = [1, 2, 3, 4, 5, 6, 7];

/// HSK 2.0 levels 1–6 (2012 lists).
pub const HSK2_LEVELS: [u8; 6] = [1, 2, 3, 4, 5, 6];

/// Words introduced at HSK 2.0 `level`.
pub fn hsk2_words(level: u8) -> impl Iterator<Item = &'static str> {
    HSK2.iter()
        .filter(move |(b, _)| *b == level)
        .map(|(_, w)| *w)
}

pub fn hsk2_count(level: u8) -> usize {
    hsk2_words(level).count()
}

/// "HSK 2.0 1–4", "HSK 2.0 1, 3–4".
pub fn hsk2_label(levels: &[u8]) -> String {
    let parts: Vec<String> = runs(levels)
        .into_iter()
        .map(|(a, b)| {
            if a == b {
                a.to_string()
            } else {
                format!("{a}–{b}")
            }
        })
        .collect();
    format!("HSK 2.0 {}", parts.join(", "))
}

/// Sorted, deduplicated `levels` as runs of consecutive numbers (first, last).
fn runs(levels: &[u8]) -> Vec<(u8, u8)> {
    let mut b: Vec<u8> = levels.to_vec();
    b.sort_unstable();
    b.dedup();
    let mut out: Vec<(u8, u8)> = Vec::new();
    for x in b {
        match out.last_mut() {
            Some((_, last)) if *last + 1 == x => *last = x,
            _ => out.push((x, x)),
        }
    }
    out
}

/// TOCFL word-list levels, easiest first: Novice 1–2 (準備級), then Level 1
/// (入門級, band A) to Level 5 (流利級, band C). Level 6 (精通級) has no list
/// of its own; it is tested on Level 5's.
pub const TOCFL_LEVELS: [u8; 7] = [1, 2, 3, 4, 5, 6, 7];

/// "Novice 1", "Level 1", "Level 5".
pub fn tocfl_level_name(level: u8) -> &'static str {
    match level {
        1 => "Novice 1",
        2 => "Novice 2",
        3 => "Level 1",
        4 => "Level 2",
        5 => "Level 3",
        6 => "Level 4",
        7 => "Level 5",
        _ => "?",
    }
}

/// "Novice", "A", "B", "C".
pub fn tocfl_band(level: u8) -> &'static str {
    match level {
        1 | 2 => "Novice",
        3 | 4 => "A",
        5 | 6 => "B",
        _ => "C",
    }
}

/// Words introduced at TOCFL `level`.
pub fn tocfl_words(level: u8) -> impl Iterator<Item = &'static str> {
    TOCFL
        .iter()
        .filter(move |(b, _)| *b == level)
        .map(|(_, w)| *w)
}

pub fn tocfl_count(level: u8) -> usize {
    tocfl_words(level).count()
}

/// "TOCFL Novice 1–Level 2", "TOCFL Level 1, Level 3–5".
pub fn tocfl_label(levels: &[u8]) -> String {
    let mut b: Vec<u8> = levels.to_vec();
    b.sort_unstable();
    b.dedup();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let mut j = i;
        while j + 1 < b.len() && b[j + 1] == b[j] + 1 {
            j += 1;
        }
        let (first, last) = (tocfl_level_name(b[i]), tocfl_level_name(b[j]));
        parts.push(if i == j {
            first.to_owned()
        } else if first.split(' ').next() == last.split(' ').next() {
            // Same kind: "Level 3–5", "Novice 1–2".
            format!("{first}–{}", last.rsplit(' ').next().unwrap())
        } else {
            format!("{first}–{last}")
        });
        i = j + 1;
    }
    format!("TOCFL {}", parts.join(", "))
}

/// One of the bundled graded lists, for showing a word's level (the
/// dictionary popup).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LevelList {
    /// HSK 3.0, 2025 syllabus.
    Hsk,
    /// HSK 3.0, 2021 standard.
    Hsk2021,
    /// HSK 2.0 (2012).
    Hsk2,
    Tocfl,
}

impl LevelList {
    pub const ALL: [LevelList; 4] = [
        LevelList::Hsk,
        LevelList::Hsk2021,
        LevelList::Hsk2,
        LevelList::Tocfl,
    ];

    /// The level `word` is introduced at, matched in Simplified (a
    /// Traditional word finds its Simplified entry and back).
    pub fn level(self, word: &str) -> Option<u8> {
        vocab::word_level(self.curriculum(), word)
    }

    /// The shared table it is ([`vocab::entries`]).
    pub const fn curriculum(self) -> Curriculum {
        match self {
            LevelList::Hsk => Curriculum::Hsk2025,
            LevelList::Hsk2021 => Curriculum::Hsk2021,
            LevelList::Hsk2 => Curriculum::Hsk2,
            LevelList::Tocfl => Curriculum::Tocfl,
        }
    }

    /// The list's short name and the level, apart: ("HSK", "7–9"),
    /// ("HSK 2021", "4"), ("HSK 2.0", "4"), ("TOCFL", "Level 1").
    pub fn parts(self, level: u8) -> (&'static str, String) {
        let band = || {
            if level == 7 {
                "7–9".to_owned()
            } else {
                level.to_string()
            }
        };
        match self {
            LevelList::Hsk => ("HSK", band()),
            LevelList::Hsk2021 => ("HSK 2021", band()),
            LevelList::Hsk2 => ("HSK 2.0", level.to_string()),
            LevelList::Tocfl => ("TOCFL", tocfl_level_name(level).to_owned()),
        }
    }

    /// "HSK 4", "HSK 7–9", "HSK 4 (2021)", "HSK 2.0 4", "TOCFL Novice 1".
    pub fn label(self, level: u8) -> String {
        match self {
            LevelList::Hsk => band_label(level),
            LevelList::Hsk2021 => format!("{} (2021)", band_label(level)),
            LevelList::Hsk2 => format!("HSK 2.0 {level}"),
            LevelList::Tocfl => format!("TOCFL {}", tocfl_level_name(level)),
        }
    }

    /// The list's full name.
    pub fn name(self) -> &'static str {
        match self {
            LevelList::Hsk => "HSK 3.0 vocabulary (2025 syllabus)",
            LevelList::Hsk2021 => "HSK 3.0 vocabulary (2021 standard)",
            LevelList::Hsk2 => "HSK 2.0 vocabulary (2012)",
            LevelList::Tocfl => "TOCFL vocabulary (2024)",
        }
    }
}

/// "HSK 3", "HSK 7–9".
pub fn band_label(band: u8) -> String {
    match band {
        7 => "HSK 7–9".to_owned(),
        b => format!("HSK {b}"),
    }
}

/// Words introduced at HSK `band`.
pub fn hsk_words(band: u8) -> impl Iterator<Item = &'static str> {
    HSK.iter().filter(move |(b, _)| *b == band).map(|(_, w)| *w)
}

pub fn hsk_count(band: u8) -> usize {
    hsk_words(band).count()
}

/// Words introduced at band `band` of the 2021 standard.
pub fn hsk2021_words(band: u8) -> impl Iterator<Item = &'static str> {
    HSK2021
        .iter()
        .filter(move |(b, _)| *b == band)
        .map(|(_, w)| *w)
}

pub fn hsk2021_count(band: u8) -> usize {
    hsk2021_words(band).count()
}

/// "HSK 1–3", "HSK 1, 3, 5–6", "HSK 1–9".
pub fn bands_label(bands: &[u8]) -> String {
    format!("HSK {}", bands_numbers(bands))
}

/// "HSK (2021) 1–3": [`bands_label`] for the 2021 standard's bands.
pub fn hsk2021_label(bands: &[u8]) -> String {
    format!("HSK (2021) {}", bands_numbers(bands))
}

fn bands_numbers(bands: &[u8]) -> String {
    let mut b: Vec<u8> = bands.to_vec();
    b.sort_unstable();
    b.dedup();
    let num = |x: u8| {
        if x == 7 {
            "9".to_owned()
        } else {
            x.to_string()
        }
    };
    let first = |x: u8| {
        if x == 7 {
            "7–9".to_owned()
        } else {
            x.to_string()
        }
    };
    let mut parts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let mut j = i;
        while j + 1 < b.len() && b[j + 1] == b[j] + 1 {
            j += 1;
        }
        parts.push(if i == j {
            first(b[i])
        } else {
            format!("{}–{}", b[i], num(b[j]))
        });
        i = j + 1;
    }
    parts.join(", ")
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordList {
    /// File name shown in the window.
    pub name: String,
    /// Where it was imported from; importing the same file again replaces it.
    pub path: PathBuf,
    pub words: Vec<String>,
    /// Whether this list contributes to known vocabulary (can be toggled without deleting).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Stable cross-device list identifier so renames update in place without duplication.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Unix milliseconds when this list's name/metadata was last modified.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_added: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_removed: BTreeMap<String, u64>,
}

impl Default for WordList {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: PathBuf::new(),
            words: Vec::new(),
            enabled: true,
            id: String::new(),
            updated_at: 0,
            word_added: BTreeMap::new(),
            word_removed: BTreeMap::new(),
        }
    }
}

/// A book marked read in the Library: the words it counts as known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadBook {
    /// The History entry's id (the SHA-256 of the book's file).
    pub id: String,
    /// A Korean book; written for older builds, see [`ReadBook::lang`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub korean: bool,
    /// The book's language, for languages after Korean ([`ReadBook::lang`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    /// The book's title when it was marked, shown once it has left the Library.
    pub title: String,
    /// When it was marked read, in seconds since the Unix epoch.
    pub read: u64,
    /// The share of the words occurring at least `min_count` times that was
    /// taken, most frequent first (see [`read_selection`]).
    pub percent: u8,
    pub min_count: u32,
    /// The words taken, as the book's profile keys them, most frequent first.
    /// Kept as they were, so analysing the book again doesn't change them.
    pub words: Vec<String>,
    /// Read, but none of its words count as known: `words` is empty, and
    /// the book is left out of [`across_books`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_words: bool,
    /// How many of them were not known yet when the book was marked.
    pub added: usize,
    /// When it was read, if given by hand: days since 1970-01-01. Library
    /// Stats spreads its characters evenly over these days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<i32>,
    /// Its Chinese characters when it was marked (0: marked before this
    /// was kept).
    #[serde(skip_serializing_if = "is_zero")]
    pub han: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl ReadBook {
    /// The book's language: `lang`, or `korean` from an older build.
    pub fn lang(&self) -> Lang {
        self.lang.unwrap_or(Lang::from_korean(self.korean))
    }

    /// Sets `lang` and `korean` both. Older builds read a book of another
    /// language as Chinese.
    pub fn set_lang(&mut self, lang: Lang) {
        self.korean = lang.is_ko();
        self.lang = (!lang.is_zh() && !lang.is_ko()).then_some(lang);
    }
}

/// Shared with Android: what a read book teaches alone, and what read books
/// teach together.
pub use hanstat_reading_core::known::{ReadCounts, across_books, read_selection};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum WordSource {
    Levels,
    Lists,
    Manual,
    Reading,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub korean: KoreanSettings,
    /// The languages after Korean, by language tag (`ja`), as `korean`.
    /// Chinese is kept in the fields below. See [`Settings::lang_words`].
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub langs: std::collections::BTreeMap<String, LangWords>,
    /// Ticked HSK 3.0 bands (see [`BANDS`]). Saved as `hsk` in old files.
    #[serde(alias = "hsk")]
    pub levels: Vec<u8>,
    pub lists: Vec<WordList>,
    /// Words marked known one by one with + in the Words tab, as the book wrote them.
    pub marked: Vec<String>,
    /// Ticked bands of the 2021 HSK 3.0 standard (see [`BANDS`]), alongside
    /// the 2025 ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hsk2021: Vec<u8>,
    /// Ticked HSK 2.0 levels (see [`HSK2_LEVELS`]), alongside the HSK 3.0 ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hsk2: Vec<u8>,
    /// Ticked TOCFL levels (see [`TOCFL_LEVELS`]), alongside the HSK ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tocfl: Vec<u8>,
    /// Books marked read in the Library, in the order they were marked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<ReadBook>,
    /// Words the books read teach together ([`across_books`]): kept up to
    /// date by the window as books are marked and unmarked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub across: Vec<String>,
    /// Words taken back from the books read (marked not known in a book's
    /// "Words from reading" tab): no book read makes them known, neither by
    /// the words it took nor [`across_books`], until they are restored. A
    /// word marked with +, in a list, a level or Anki still counts as known.
    /// Kept apart from the marks so marking a book read again, or another
    /// book, doesn't bring them back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<String>,
    /// Words marked not known with the popup's ✓: no list, level, book read
    /// or + mark makes them known until they are marked known again. Anki
    /// still does (the popup can't change Anki).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    /// Every form of a known word is known (뽀뽀했다 with 뽀뽀하다, `went`
    /// with `go`). Off: the reader takes each form for a word of its own;
    /// counts go by dictionary forms either way.
    #[serde(default = "default_true", alias = "match_korean_forms")]
    pub match_word_forms: bool,
    /// Per-item LWW sync timestamps and removal tombstones for cross-device sync.
    #[serde(default, skip_serializing_if = "VocabSyncMeta::is_empty")]
    pub sync_meta: VocabSyncMeta,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            korean: KoreanSettings::default(),
            langs: std::collections::BTreeMap::new(),
            levels: Vec::new(),
            lists: Vec::new(),
            marked: Vec::new(),
            hsk2021: Vec::new(),
            hsk2: Vec::new(),
            tocfl: Vec::new(),
            read: Vec::new(),
            across: Vec::new(),
            taken_back: Vec::new(),
            unknown: Vec::new(),
            match_word_forms: true,
            sync_meta: VocabSyncMeta::default(),
        }
    }
}

/// The dictionary forms of those `words` that are written as another form of
/// one word (뽀뽀했다 → 뽀뽀하다, 呼んでいた → 呼ぶ). Korean and Japanese, once
/// their analysis model is downloaded; the other languages' words are saved
/// in their dictionary form. Each word is analysed once.
pub fn dictionary_forms<'a>(lang: Lang, words: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    type Forms = std::collections::HashMap<String, Option<String>>;
    static KO: std::sync::Mutex<Option<Forms>> = std::sync::Mutex::new(None);
    static JA: std::sync::Mutex<Option<Forms>> = std::sync::Mutex::new(None);
    let cache = match lang {
        Lang::Ko => &KO,
        Lang::Ja => &JA,
        _ => return Vec::new(),
    };
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_default();
    let mut ko = None;
    let mut out = Vec::new();
    for w in words {
        if let Some(form) = cache.get(w) {
            out.extend(form.clone());
            continue;
        }
        let form = if lang.is_ko() {
            // The model is only opened for a word that needs it.
            if crate::korean::curriculum_level(w).is_some() {
                None
            } else {
                let Some(kiwi) = ko
                    .get_or_insert_with(crate::korean::Analyzer::shared_any)
                    .as_ref()
                else {
                    // Kiwi not installed: resolve conservatively without caching under Kiwi.
                    out.extend(hanstat_reading_core::knowledge::korean_fallback_lemmas(w));
                    continue;
                };
                let Ok(tokens) = kiwi.analyze(w) else {
                    continue;
                };
                crate::korean::dictionary_form(w, &tokens)
            }
        } else {
            let Some(an) = crate::japanese::shared_any() else {
                continue;
            };
            crate::japanese::dictionary_form(&an, w)
        };
        out.extend(form.clone());
        cache.insert(w.to_owned(), form);
    }
    out
}

/// The words known in a language other than Chinese (Chinese has its own
/// fields in [`Settings`], with its several level systems).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LangWords {
    pub levels: Vec<u8>,
    pub lists: Vec<WordList>,
    pub marked: Vec<String>,
    pub unknown: Vec<String>,
    pub across: Vec<String>,
    pub names: Vec<String>,
    pub taken_back: Vec<String>,
}

/// The name Korean's words had before other languages.
pub type KoreanSettings = LangWords;

impl Settings {
    /// `lang`'s words, if it keeps them in a [`LangWords`] (all but Chinese).
    pub fn lang_words(&self, lang: Lang) -> Option<&LangWords> {
        match lang {
            Lang::Zh => None,
            Lang::Ko => Some(&self.korean),
            _ => self.langs.get(lang.tag()),
        }
    }

    /// [`Settings::lang_words`] to change, made empty when missing.
    pub fn lang_words_mut(&mut self, lang: Lang) -> Option<&mut LangWords> {
        match lang {
            Lang::Zh => None,
            Lang::Ko => Some(&mut self.korean),
            _ => Some(self.langs.entry(lang.tag().to_owned()).or_default()),
        }
    }

    pub fn korean_knowledge(&self, base: Option<&Knowledge>) -> Option<Knowledge> {
        self.lang_knowledge(Lang::Ko, base)
    }

    /// `base` with the words known in `lang` (not Chinese, which has
    /// [`Settings::words`]): its levels, lists, + marks, books read and the
    /// words across them, less those taken back or marked not known.
    pub fn lang_knowledge(&self, lang: Lang, base: Option<&Knowledge>) -> Option<Knowledge> {
        if lang.is_zh() {
            return base.cloned();
        }
        let empty = LangWords::default();
        let lw = self.lang_words(lang).unwrap_or(&empty);
        let unknown: HashSet<&str> = lw.unknown.iter().map(String::as_str).collect();
        let taken_back: HashSet<&str> = lw.taken_back.iter().map(String::as_str).collect();
        let reading = self
            .read
            .iter()
            .filter(|b| b.lang() == lang && !b.no_words)
            .flat_map(|b| &b.words)
            .chain(&lw.across)
            .map(String::as_str)
            .filter(|w| !taken_back.contains(w));
        let levels: Vec<&str> = match lang {
            Lang::Ko => crate::korean::curriculum_words()
                .filter(|(level, _)| lw.levels.contains(level))
                .map(|(_, lemma)| lemma)
                .collect(),
            Lang::Ja => crate::japanese::curriculum_words()
                .filter(|(level, _)| lw.levels.contains(level))
                .map(|(_, key)| key)
                .collect(),
            l if l.is_latin() => {
                if let Some(curr) = vocab::Curriculum::for_european(l) {
                    vocab::entries(curr)
                        .iter()
                        .filter(|(level, _)| lw.levels.contains(level))
                        .map(|&(_, word)| word)
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        // Marks and lists hold the word as it was saved, which can be a form
        // of it: older versions marked the text of the book (뽀뽀했다), and
        // Android's lists are as imported. The dictionary form counts too.
        let forms: Vec<String> = self.dictionary_forms(
            lang,
            lw.lists
                .iter()
                .filter(|l| l.enabled)
                .flat_map(|l| &l.words)
                .chain(&lw.marked)
                .map(String::as_str)
                .filter(|w| !unknown.contains(w)),
        );
        let words: Vec<&str> = levels
            .into_iter()
            .chain(forms.iter().map(String::as_str))
            .chain(
                lw.lists
                    .iter()
                    .filter(|l| l.enabled)
                    .flat_map(|l| l.words.iter().map(String::as_str)),
            )
            .chain(lw.marked.iter().map(String::as_str))
            .chain(reading)
            .filter(|w| !unknown.contains(w))
            .collect();
        if words.is_empty() {
            return base.cloned();
        }
        let mut knowledge = base.cloned().unwrap_or_else(|| Knowledge::empty(false));
        knowledge.add_listed(words, format!("{} vocabulary", lang.name()));
        Some(knowledge)
    }

    /// [`dictionary_forms`], or none where every form is a word of its own.
    pub fn dictionary_forms<'a>(
        &self,
        lang: Lang,
        words: impl IntoIterator<Item = &'a str>,
    ) -> Vec<String> {
        if self.match_word_forms {
            dictionary_forms(lang, words)
        } else {
            Vec::new()
        }
    }

    /// Mark `word` known or not known from the reader, in a language that
    /// keeps its words in a [`LangWords`]. Not known also drops the marks on
    /// its forms and, as [`Self::set_known_by_hand`], outweighs the lists,
    /// levels and books it is in.
    pub fn set_lang_known_by_hand(&mut self, lang: Lang, word: &str, on: bool) {
        if on {
            self.mark_lang(lang, word, true);
            if let Some(lw) = self.lang_words_mut(lang)
                && lw.unknown.iter().any(|w| w == word)
            {
                lw.unknown.retain(|w| w != word);
                self.record_word_state(lang, word, VocabWordStatus::Known);
            }
            return;
        }
        let Some(lw) = self.lang_words(lang) else {
            return;
        };
        let marks: Vec<String> = lw
            .marked
            .iter()
            .filter(|m| {
                *m == word
                    || self
                        .dictionary_forms(lang, [m.as_str()])
                        .iter()
                        .any(|f| f == word)
            })
            .cloned()
            .collect();
        for m in &marks {
            self.mark_lang(lang, m, false);
        }
        if self
            .lang_knowledge(lang, None)
            .is_some_and(|k| k.word(word).is_known())
            && let Some(lw) = self.lang_words_mut(lang)
        {
            lw.unknown.push(word.to_owned());
            self.record_word_state(lang, word, VocabWordStatus::Unknown);
        }
    }

    pub fn mark_korean(&mut self, word: &str, on: bool) -> bool {
        self.mark_lang(Lang::Ko, word, on)
    }

    /// Mark `word` known (or not) in `lang`, which keeps its words in a
    /// [`LangWords`]; false for Chinese or when nothing changed.
    pub fn record_level_state(&mut self, prefix: &str, level: u8, on: bool) {
        stamp_toggle(
            &mut self.sync_meta.level_states,
            format!("{prefix}:{level}"),
            on,
        );
    }

    pub fn set_language_level(&mut self, lang: Lang, level: u8, on: bool) {
        let Some(bucket) = self.lang_words_mut(lang) else {
            return;
        };
        bucket.levels.retain(|v| *v != level);
        if on {
            bucket.levels.push(level);
            bucket.levels.sort_unstable();
        }
        self.record_level_state(lang.tag(), level, on);
    }

    pub fn record_word_state(&mut self, lang: Lang, word: &str, status: VocabWordStatus) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        let states = self
            .sync_meta
            .word_states
            .entry(lang.tag().to_owned())
            .or_default();
        let at = now_unix_ms().max(states.get(w).map_or(1, |m| m.at.saturating_add(1)));
        states.insert(w.to_owned(), VocabWordMark { status, at });
    }

    pub fn record_name_state(&mut self, lang: Lang, name: &str, present: bool) {
        let n = name.trim();
        if n.is_empty() {
            return;
        }
        stamp_toggle(
            self.sync_meta
                .name_states
                .entry(lang.tag().to_owned())
                .or_default(),
            n.to_owned(),
            present,
        );
    }

    pub fn record_taken_back_state(&mut self, lang: Lang, word: &str, back: bool) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        stamp_toggle(
            self.sync_meta
                .taken_back_states
                .entry(lang.tag().to_owned())
                .or_default(),
            w.to_owned(),
            back,
        );
    }

    pub fn record_list_deleted(&mut self, lang: Lang, list: &WordList) {
        let ts = now_unix_ms().max(list.updated_at.saturating_add(1)).max(1);
        if !list.id.is_empty() {
            self.sync_meta.deleted_lists.insert(list.id.clone(), ts);
        }
        let legacy_key = format!("{}|{}", lang.tag(), list.name.trim());
        self.sync_meta.deleted_lists.insert(legacy_key, ts);
    }

    /// Explicit Known / Unknown in the vocabulary manager. Unlike a reader
    /// toggle, an explicit Unknown must persist even if no list knows it yet.
    pub fn set_manual_mark(&mut self, lang: Lang, word: &str, unknown: bool, fold: bool) -> bool {
        let fold = lang.is_zh() && fold;
        let (yes, no) = if lang.is_zh() {
            (&mut self.marked, &mut self.unknown)
        } else {
            let bucket = self.lang_words_mut(lang).unwrap();
            (&mut bucket.marked, &mut bucket.unknown)
        };
        let (target, opposite) = if unknown { (no, yes) } else { (yes, no) };
        let key = anki::fold(word, fold);
        let matches = |s: &str| s == word || (fold && anki::fold(s, true) == key);
        let mut removed = Vec::new();
        opposite.retain(|s| {
            if matches(s) {
                removed.push(s.clone());
                false
            } else {
                true
            }
        });
        let already = target.iter().any(|w| matches(w));
        if already && removed.is_empty() {
            return false;
        }
        if !already {
            target.push(word.to_owned());
        }
        let spelling = target.iter().find(|w| matches(w)).unwrap().clone();
        for w in removed {
            if w != spelling {
                self.record_word_state(lang, &w, VocabWordStatus::Removed);
            }
        }
        self.record_word_state(
            lang,
            &spelling,
            if unknown {
                VocabWordStatus::Unknown
            } else {
                VocabWordStatus::Known
            },
        );
        true
    }

    pub fn mark_lang(&mut self, lang: Lang, word: &str, on: bool) -> bool {
        let Some(lw) = self.lang_words_mut(lang) else {
            return false;
        };
        let had = lw.marked.iter().any(|w| w == word);
        if on && !had {
            lw.marked.push(word.to_owned());
            lw.unknown.retain(|w| w != word);
        } else if !on && had {
            lw.marked.retain(|w| w != word);
        }
        if had != on {
            self.record_word_state(
                lang,
                word,
                if on {
                    VocabWordStatus::Known
                } else {
                    VocabWordStatus::Removed
                },
            );
            true
        } else {
            false
        }
    }

    /// [`Settings::lang_words`], or an empty set when `lang` has none.
    pub fn lang_words_or_empty(&self, lang: Lang) -> &LangWords {
        static EMPTY: LangWords = LangWords {
            levels: Vec::new(),
            lists: Vec::new(),
            marked: Vec::new(),
            unknown: Vec::new(),
            across: Vec::new(),
            names: Vec::new(),
            taken_back: Vec::new(),
        };
        self.lang_words(lang).unwrap_or(&EMPTY)
    }
}

impl Settings {
    /// `known.json`.
    pub fn path() -> PathBuf {
        crate::models::app_dir().join("known.json")
    }

    /// Missing file → nothing known. A corrupt file is reported and ignored.
    pub fn load() -> (Settings, Option<String>) {
        Self::load_from(&Self::path())
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::path())?;
        crate::progress_history::edited(self);
        Ok(())
    }

    /// Missing → nothing known. An unreadable file is kept aside (never
    /// overwritten by the next save) and reported by the saver.
    fn load_from(p: &Path) -> (Settings, Option<String>) {
        (crate::saver::load_json(p).unwrap_or_default(), None)
    }

    /// Through [`crate::saver`]: in the window, written in the background.
    fn save_to(&self, p: &Path) -> Result<(), String> {
        crate::saver::write(p, serde_json::to_vec_pretty(self).unwrap())
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
            && self.lists.iter().all(|l| l.words.is_empty())
            && self.marked.is_empty()
            && self.hsk2021.is_empty()
            && self.hsk2.is_empty()
            && self.tocfl.is_empty()
            && self.read.iter().all(|b| b.words.is_empty())
            && self.across.is_empty()
    }

    /// The book with History id `id`, if it is marked read.
    pub fn read_book(&self, id: &str) -> Option<&ReadBook> {
        self.read.iter().find(|b| b.id == id)
    }

    /// Mark a book read, replacing an earlier mark of the same book.
    pub fn set_read(&mut self, b: ReadBook) {
        match self.read.iter_mut().find(|x| x.id == b.id) {
            Some(x) => *x = b,
            None => self.read.push(b),
        }
    }

    /// Unmark a book; its words stay known only where something else marks them.
    pub fn unset_read(&mut self, id: &str) -> bool {
        let n = self.read.len();
        self.read.retain(|b| b.id != id);
        self.read.len() != n
    }

    /// Words the books read in `lang` teach together ([`across_books`]).
    pub fn across_for(&self, lang: Lang) -> &[String] {
        match lang {
            Lang::Zh => &self.across,
            Lang::Ko => &self.korean.across,
            _ => self.lang_words(lang).map_or(&[], |lw| lw.across.as_slice()),
        }
    }

    pub fn across_snapshot(&self, lang: Lang) -> hanstat_sync::lan::AcrossSync {
        hanstat_sync::lan::AcrossSync {
            words: self.across_for(lang).to_vec(),
            meta: self
                .sync_meta
                .across
                .get(lang.tag())
                .copied()
                .unwrap_or_default(),
        }
    }

    pub fn set_across_snapshot(
        &mut self,
        lang: Lang,
        snapshot: hanstat_sync::lan::AcrossSync,
    ) -> bool {
        let previous = self.sync_meta.across.remove(lang.tag()).unwrap_or_default();
        if snapshot.meta != Default::default() {
            self.sync_meta
                .across
                .insert(lang.tag().to_owned(), snapshot.meta);
        }
        self.set_across(lang, snapshot.words) || previous != snapshot.meta
    }

    /// Replace the across-books words for `lang` ([`across_books`]).
    /// Returns true if the stored list changed.
    pub fn set_across(&mut self, lang: Lang, words: Vec<String>) -> bool {
        match lang {
            Lang::Zh => {
                if self.across == words {
                    return false;
                }
                self.across = words;
                true
            }
            Lang::Ko => {
                if self.korean.across == words {
                    return false;
                }
                self.korean.across = words;
                true
            }
            _ => {
                if words.is_empty() && self.lang_words(lang).is_none() {
                    return false;
                }
                let Some(lw) = self.lang_words_mut(lang) else {
                    return false;
                };
                if lw.across == words {
                    return false;
                }
                lw.across = words;
                true
            }
        }
    }

    /// The graded lists in use: each with a level ticked, in
    /// [`LevelList::ALL`]'s order; HSK 3.0 (2025) when none is.
    pub fn level_lists(&self) -> Vec<LevelList> {
        let used: Vec<LevelList> = LevelList::ALL
            .into_iter()
            .filter(|l| match l {
                LevelList::Hsk => !self.levels.is_empty(),
                LevelList::Hsk2021 => !self.hsk2021.is_empty(),
                LevelList::Hsk2 => !self.hsk2.is_empty(),
                LevelList::Tocfl => !self.tocfl.is_empty(),
            })
            .collect();
        if used.is_empty() {
            vec![LevelList::Hsk]
        } else {
            used
        }
    }

    pub fn hsk2021_on(&self, band: u8) -> bool {
        self.hsk2021.contains(&band)
    }

    pub fn set_hsk2021(&mut self, band: u8, on: bool) {
        self.hsk2021.retain(|b| *b != band);
        if on {
            self.hsk2021.push(band);
            self.hsk2021.sort_unstable();
        }
        self.record_level_state("hsk2021", band, on);
    }

    pub fn hsk2_on(&self, level: u8) -> bool {
        self.hsk2.contains(&level)
    }

    pub fn set_hsk2(&mut self, level: u8, on: bool) {
        self.hsk2.retain(|b| *b != level);
        if on {
            self.hsk2.push(level);
            self.hsk2.sort_unstable();
        }
        self.record_level_state("hsk2", level, on);
    }

    pub fn tocfl_on(&self, level: u8) -> bool {
        self.tocfl.contains(&level)
    }

    pub fn set_tocfl(&mut self, level: u8, on: bool) {
        self.tocfl.retain(|b| *b != level);
        if on {
            self.tocfl.push(level);
            self.tocfl.sort_unstable();
        }
        self.record_level_state("tocfl", level, on);
    }

    pub fn is_marked(&self, w: &str) -> bool {
        self.marked.iter().any(|m| m == w)
    }

    /// Mark or unmark one word; false if nothing changed.
    pub fn set_marked(&mut self, w: &str, on: bool) -> bool {
        let had = self.is_marked(w);
        if on && !had {
            self.marked.push(w.to_owned());
        } else if !on && had {
            self.marked.retain(|m| m != w);
        }
        if on != had {
            self.record_word_state(
                Lang::Zh,
                w,
                if on {
                    VocabWordStatus::Known
                } else {
                    VocabWordStatus::Removed
                },
            );
            true
        } else {
            false
        }
    }

    pub fn band_on(&self, band: u8) -> bool {
        self.levels.contains(&band)
    }

    pub fn set_band(&mut self, band: u8, on: bool) {
        self.levels.retain(|b| *b != band);
        if on {
            self.levels.push(band);
            self.levels.sort_unstable();
        }
        self.record_level_state("hsk2025", band, on);
    }

    fn lists_mut(&mut self, lang: Lang) -> &mut Vec<WordList> {
        if lang.is_zh() {
            &mut self.lists
        } else {
            &mut self.lang_words_mut(lang).unwrap().lists
        }
    }

    pub fn toggle_list(&mut self, lang: Lang, index: usize, id: &str) {
        if let Some(list) = self.lists_mut(lang).get_mut(index).filter(|l| l.id == id) {
            list.enabled = !list.enabled;
            list.updated_at = now_unix_ms().max(list.updated_at.saturating_add(1));
        }
    }

    pub fn remove_list(&mut self, lang: Lang, index: usize, id: &str) {
        let lists = self.lists_mut(lang);
        if lists.get(index).is_some_and(|l| l.id == id) {
            let list = lists.remove(index);
            self.record_list_deleted(lang, &list);
        }
    }

    /// Add a list, replacing one imported from the same file.
    pub fn add_list(&mut self, l: WordList) {
        self.import_list(Lang::Zh, l);
    }

    pub fn import_list(&mut self, lang: Lang, mut l: WordList) {
        if l.id.is_empty() {
            l.id = new_stable_id("wl");
        }
        if l.updated_at == 0 {
            l.updated_at = now_unix_ms().max(1);
        }
        let lists = self.lists_mut(lang);
        match lists.iter_mut().find(|x| x.path == l.path) {
            Some(x) => {
                if !x.id.is_empty() {
                    l.id = x.id.clone();
                }
                l.updated_at = l.updated_at.max(x.updated_at.saturating_add(1));
                l.word_removed.clone_from(&x.word_removed);
                l.word_added.clone_from(&x.word_added);
                let keep: HashSet<_> = l.words.iter().collect();
                for w in x.words.iter().filter(|w| !keep.contains(w)) {
                    l.word_removed.insert(w.clone(), l.updated_at);
                }
                for w in &l.words {
                    if l.word_removed.contains_key(w) {
                        l.word_added.insert(w.clone(), l.updated_at);
                    }
                }
                *x = l;
            }
            None => lists.push(l),
        }
    }

    /// Whether `w` is taken back from the books read ([`Self::taken_back`]).
    /// `fold`: Traditional and Simplified spellings count as one word.
    pub fn is_taken_back(&self, w: &str, fold: bool) -> bool {
        if self.taken_back.is_empty() {
            return false;
        }
        let k = anki::fold(w, fold);
        self.taken_back.iter().any(|t| anki::fold(t, fold) == k)
    }

    /// Take `words` back from the books read (`back`), or restore them;
    /// how many changed.
    pub fn set_taken_back<'a>(
        &mut self,
        words: impl IntoIterator<Item = &'a str>,
        back: bool,
        fold: bool,
    ) -> usize {
        let mut n = 0;
        let mut changed_words = Vec::new();
        for w in words {
            if back {
                if !self.is_taken_back(w, fold) {
                    self.taken_back.push(w.to_owned());
                    changed_words.push(w.to_owned());
                    n += 1;
                }
            } else {
                let k = anki::fold(w, fold);
                let before = self.taken_back.len();
                self.taken_back.retain(|t| {
                    if anki::fold(t, fold) == k {
                        changed_words.push(t.clone());
                        false
                    } else {
                        true
                    }
                });
                if self.taken_back.len() != before {
                    n += 1;
                }
            }
        }
        for w in changed_words {
            self.record_taken_back_state(Lang::Zh, &w, back);
        }
        n
    }

    /// Whether `w` is marked not known ([`Self::unknown`]). `fold`: as
    /// [`Self::is_taken_back`].
    pub fn is_unknown(&self, w: &str, fold: bool) -> bool {
        if self.unknown.is_empty() {
            return false;
        }
        let k = anki::fold(w, fold);
        self.unknown.iter().any(|t| anki::fold(t, fold) == k)
    }

    /// Mark `w` not known (`on`), or drop that mark; false if nothing changed.
    pub fn set_unknown(&mut self, w: &str, on: bool, fold: bool) -> bool {
        if on {
            if self.is_unknown(w, fold) {
                return false;
            }
            self.unknown.push(w.to_owned());
            self.record_word_state(Lang::Zh, w, VocabWordStatus::Unknown);
            true
        } else {
            let k = anki::fold(w, fold);
            let removed: Vec<_> = self
                .unknown
                .extract_if(.., |t| anki::fold(t, fold) == k)
                .collect();
            for spelling in &removed {
                self.record_word_state(Lang::Zh, spelling, VocabWordStatus::Removed);
            }
            !removed.is_empty()
        }
    }

    /// Whether these settings (not Anki) make `w` known.
    pub fn knows(&self, w: &str, fold: bool) -> bool {
        let k = anki::fold(w, fold);
        let eq = |x: &str| -> bool {
            if x == k {
                return true;
            }
            if !fold {
                return false;
            }
            let mut kc = k.chars();
            for xc in x.chars() {
                if kc.next() != Some(anki::fold_char(xc, true)) {
                    return false;
                }
            }
            kc.next().is_none()
        };
        if self.unknown.iter().any(|u| eq(u)) {
            return false;
        }
        if self.marked.iter().any(|m| eq(m)) {
            return true;
        }
        if self
            .lists
            .iter()
            .filter(|l| l.enabled)
            .any(|l| l.words.iter().any(|x| eq(x)))
        {
            return true;
        }
        if !self.levels.is_empty() && HSK.iter().any(|(b, x)| self.levels.contains(b) && eq(x)) {
            return true;
        }
        if !self.hsk2021.is_empty()
            && HSK2021
                .iter()
                .any(|(b, x)| self.hsk2021.contains(b) && eq(x))
        {
            return true;
        }
        if !self.hsk2.is_empty() && HSK2.iter().any(|(b, x)| self.hsk2.contains(b) && eq(x)) {
            return true;
        }
        if !self.tocfl.is_empty() && TOCFL.iter().any(|(b, x)| self.tocfl.contains(b) && eq(x)) {
            return true;
        }
        if self.taken_back.iter().any(|t| eq(t)) {
            return false;
        }
        self.read
            .iter()
            .filter(|b| b.lang().is_zh() && !b.no_words)
            .any(|b| b.words.iter().any(|x| eq(x)))
            || self.across.iter().any(|x| eq(x))
    }

    /// The popup's ✓ (`on`: known). Known: the not-known mark goes, and the
    /// word is marked with + unless a list, level or book read already knows
    /// it. Not known: the + mark goes, and if a list, level or book read
    /// still knows it, it is marked not known. False if nothing changed.
    pub fn set_known_by_hand(&mut self, w: &str, on: bool, fold: bool) -> bool {
        if on {
            let mut changed = self.set_unknown(w, false, fold);
            if !self.knows(w, fold) {
                changed |= self.set_marked(w, true);
            }
            changed
        } else {
            let mut changed = self.set_marked(w, false);
            if self.knows(w, fold) {
                changed |= self.set_unknown(w, true, fold);
            }
            changed
        }
    }

    /// Every word marked known (may repeat), less those taken back from the
    /// books read and those marked not known. `fold`: as [`Self::is_taken_back`].
    pub fn words(&self, fold: bool) -> impl Iterator<Item = &str> {
        self.sourced_words(fold).map(|(_, word)| word)
    }

    /// The same exclusions and matching rules as analysis, retaining provenance.
    pub fn sourced_words(&self, fold: bool) -> impl Iterator<Item = (WordSource, &str)> {
        let back: HashSet<String> = self
            .taken_back
            .iter()
            .map(|w| anki::fold(w, fold))
            .collect();
        let unknown: HashSet<String> = self.unknown.iter().map(|w| anki::fold(w, fold)).collect();
        let levels = HSK
            .iter()
            .filter(|(b, _)| self.levels.contains(b))
            .map(|(_, w)| *w);
        let hsk2021 = HSK2021
            .iter()
            .filter(|(b, _)| self.hsk2021.contains(b))
            .map(|(_, w)| *w);
        let hsk2 = HSK2
            .iter()
            .filter(|(b, _)| self.hsk2.contains(b))
            .map(|(_, w)| *w);
        let tocfl = TOCFL
            .iter()
            .filter(|(b, _)| self.tocfl.contains(b))
            .map(|(_, w)| *w);
        levels
            .chain(hsk2021)
            .chain(hsk2)
            .chain(tocfl)
            .map(|w| (WordSource::Levels, w))
            .chain(
                self.lists
                    .iter()
                    .filter(|l| l.enabled)
                    .flat_map(|l| l.words.iter().map(|w| (WordSource::Lists, w.as_str()))),
            )
            .chain(self.marked.iter().map(|w| (WordSource::Manual, w.as_str())))
            .chain(
                self.read
                    .iter()
                    .filter(|b| b.lang().is_zh() && !b.no_words)
                    .flat_map(|b| b.words.iter())
                    .chain(self.across.iter())
                    .map(String::as_str)
                    .filter(move |w| back.is_empty() || !back.contains(&anki::fold(w, fold)))
                    .map(|w| (WordSource::Reading, w)),
            )
            .filter(move |(_, w)| unknown.is_empty() || !unknown.contains(&anki::fold(w, fold)))
    }

    /// Deduplicated words learned from reading in `lang` (books marked read +
    /// across-books words), excluding `taken_back` (and optionally manually
    /// marked `unknown` words). Preserves original surface spelling and order.
    pub fn learned_reading_words(
        &self,
        lang: Lang,
        fold: bool,
        exclude_marked_unknown: bool,
    ) -> Vec<String> {
        let fold_zh = lang.is_zh() && fold;
        let canonical = |w: &str| anki::fold(w.trim(), fold_zh);
        let (taken_back, unknown, across): (&[String], &[String], &[String]) = if lang.is_zh() {
            (&self.taken_back, &self.unknown, &self.across)
        } else {
            let lw = self.lang_words_or_empty(lang);
            (&lw.taken_back, &lw.unknown, &lw.across)
        };
        let back_set: HashSet<String> = taken_back
            .iter()
            .map(|w| canonical(w))
            .filter(|k| !k.is_empty())
            .collect();
        let unk_set: HashSet<String> = if exclude_marked_unknown {
            unknown
                .iter()
                .map(|w| canonical(w))
                .filter(|k| !k.is_empty())
                .collect()
        } else {
            HashSet::new()
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<String> = Vec::new();
        for w in self
            .read
            .iter()
            .filter(|b| b.lang() == lang && !b.no_words)
            .flat_map(|b| b.words.iter())
            .chain(across.iter())
        {
            let trimmed = w.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = canonical(trimmed);
            if back_set.contains(&key) || unk_set.contains(&key) {
                continue;
            }
            if seen.insert(key) {
                out.push(trimmed.to_owned());
            }
        }
        out
    }

    /// All active known words for `lang` ready for export, preserving original
    /// surface spelling (e.g. Traditional Chinese when `fold` is on) while
    /// deduplicating by canonical key (`anki::fold` for Chinese).
    ///
    /// Priority order when deduplicating: manually marked → learned from
    /// reading (read books + across, minus taken back) → imported lists →
    /// curriculum levels (all excluding manually marked unknown) → `anki_words`
    /// (known Anki cards, which stay known even if in `unknown`, matching
    /// [`Settings::apply`] and Android's `VocabMatcher`).
    pub fn known_words_for_export(
        &self,
        lang: Lang,
        fold: bool,
        anki_words: &[String],
    ) -> Vec<String> {
        let fold_zh = lang.is_zh() && fold;
        let canonical = |w: &str| anki::fold(w.trim(), fold_zh);
        let unknown_slice: &[String] = if lang.is_zh() {
            &self.unknown
        } else {
            &self.lang_words_or_empty(lang).unknown
        };
        let unk_set: HashSet<String> = unknown_slice
            .iter()
            .map(|w| canonical(w))
            .filter(|k| !k.is_empty())
            .collect();

        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<String> = Vec::new();
        let mut push_word = |w: &str, check_unknown: bool| {
            let trimmed = w.trim();
            if trimmed.is_empty() {
                return;
            }
            let key = canonical(trimmed);
            if check_unknown && unk_set.contains(&key) {
                return;
            }
            if seen.insert(key) {
                out.push(trimmed.to_owned());
            }
        };

        if lang.is_zh() {
            for w in &self.marked {
                push_word(w, true);
            }
            for w in self.learned_reading_words(Lang::Zh, fold, true) {
                push_word(&w, true);
            }
            for list in self.lists.iter().filter(|l| l.enabled) {
                for w in &list.words {
                    push_word(w, true);
                }
            }
            for w in anki_words {
                push_word(w, false);
            }
            for (b, w) in HSK.iter() {
                if self.levels.contains(b) {
                    push_word(w, true);
                }
            }
            for (b, w) in HSK2021.iter() {
                if self.hsk2021.contains(b) {
                    push_word(w, true);
                }
            }
            for (b, w) in HSK2.iter() {
                if self.hsk2.contains(b) {
                    push_word(w, true);
                }
            }
            for (b, w) in TOCFL.iter() {
                if self.tocfl.contains(b) {
                    push_word(w, true);
                }
            }
        } else {
            let lw = self.lang_words_or_empty(lang);
            for w in &lw.marked {
                push_word(w, true);
            }
            for w in self.learned_reading_words(lang, false, true) {
                push_word(&w, true);
            }
            for list in lw.lists.iter().filter(|l| l.enabled) {
                for w in &list.words {
                    push_word(w, true);
                }
            }
            for w in anki_words {
                push_word(w, false);
            }
            match lang {
                Lang::Ko => {
                    for (lvl, w) in crate::korean::curriculum_words() {
                        if lw.levels.contains(&lvl) {
                            push_word(w, true);
                        }
                    }
                }
                Lang::Ja => {
                    for (lvl, w) in crate::japanese::curriculum_words() {
                        if lw.levels.contains(&lvl) {
                            push_word(w, true);
                        }
                    }
                }
                l if l.is_latin() => {
                    if let Some(curr) = vocab::Curriculum::for_european(l) {
                        for &(lvl, w) in vocab::entries(curr) {
                            if lw.levels.contains(&lvl) {
                                push_word(w, true);
                            }
                        }
                    }
                }
                Lang::Zh => {}
                _ => {}
            }
        }
        out
    }

    /// The words given to the segmenter: the imported lists' (not the levels,
    /// the marked words or the words of books read), sorted and deduplicated
    /// so two sets compare equal.
    pub fn segmenter_words(&self) -> Vec<String> {
        let mut w: Vec<String> = self
            .lists
            .iter()
            .filter(|l| l.enabled)
            .flat_map(|l| l.words.iter())
            .cloned()
            .collect();
        w.sort_unstable();
        w.dedup();
        w
    }

    /// "HSK 1–3 + 2 word lists + 15 marked", "HSK 2.0 1–4", "TOCFL Novice 1–Level 2".
    pub fn label(&self) -> String {
        let n = self
            .lists
            .iter()
            .filter(|l| l.enabled && !l.words.is_empty())
            .count();
        let mut parts = Vec::new();
        if !self.levels.is_empty() {
            parts.push(bands_label(&self.levels));
        }
        if !self.hsk2021.is_empty() {
            parts.push(hsk2021_label(&self.hsk2021));
        }
        if !self.hsk2.is_empty() {
            parts.push(hsk2_label(&self.hsk2));
        }
        if !self.tocfl.is_empty() {
            parts.push(tocfl_label(&self.tocfl));
        }
        match n {
            0 => {}
            1 => parts.push("1 word list".to_owned()),
            n => parts.push(format!("{n} word lists")),
        }
        if !self.marked.is_empty() {
            parts.push(format!("{} marked", self.marked.len()));
        }
        match self
            .read
            .iter()
            .filter(|b| b.lang().is_zh() && !b.no_words)
            .count()
        {
            0 => {}
            1 => parts.push("1 book read".to_owned()),
            n => parts.push(format!("{n} books read")),
        }
        if !self.across.is_empty() {
            parts.push(format!("{} across books", self.across.len()));
        }
        parts.join(" + ")
    }

    /// `base` (Anki, if on) plus these words; `None` if there is neither.
    /// `fold`: match Traditional ↔ Simplified, used when there is no `base`.
    pub fn apply(&self, base: Option<&Knowledge>, fold: bool) -> Option<Knowledge> {
        if self.is_empty() {
            return base.cloned();
        }
        let mut k = match base {
            Some(b) => b.clone(),
            None => Knowledge::empty(fold),
        };
        k.add_listed(self.words(fold), self.label());
        Some(k)
    }
}

/// Read a word list: one word per line. On each line the first item (split at
/// tabs, commas, semicolons and spaces) that contains Chinese is taken, so
/// exports with pinyin or definitions after the word work; HTML and
/// `[readings]` are dropped as in Anki fields. `#` starts a comment line.
pub fn read_word_list(path: &Path) -> Result<WordList, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let (text, _, _, _) = crate::extract::txt::decode(&bytes, crate::extract::EncodingChoice::Auto);
    let words = parse_word_list(&text);
    if words.is_empty() {
        return Err(format!(
            "No Chinese words found in {}. Expected one word per line.",
            path.display()
        ));
    }
    Ok(WordList {
        name: path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_owned(),
        words,
        id: new_stable_id("wl"),
        updated_at: now_unix_ms(),
        ..Default::default()
    })
}

pub fn read_korean_list(path: &Path) -> Result<WordList, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let (text, _, _, _) = crate::extract::txt::decode(&bytes, crate::extract::EncodingChoice::Auto);
    let analyzer = match crate::korean::Analyzer::shared_any() {
        Some(a) => a,
        None => crate::korean::Analyzer::shared(&[])?,
    };
    let mut words = Vec::new();
    let mut seen = HashSet::new();
    let mut norm = chars::NormStats::default();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
    {
        let item = line.split(['\t', ',', ';']).next().unwrap_or_default();
        let cleaned = anki::clean_field(item, &mut norm);
        if !cleaned.chars().any(crate::korean::is_syllable) {
            continue;
        }
        for word in crate::korean::field_lemmas(&analyzer, &cleaned)? {
            if seen.insert(word.clone()) {
                words.push(word);
            }
        }
    }
    if words.is_empty() {
        return Err(format!("No Korean words found in {}", path.display()));
    }
    Ok(WordList {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_owned(),
        words,
        id: new_stable_id("wl"),
        updated_at: now_unix_ms(),
        ..Default::default()
    })
}

/// A Japanese word list: each line's first field, cut by Sudachi into
/// analysis keys ([`crate::japanese::field_keys`]), so 分かった counts as 分かる.
pub fn read_japanese_list(path: &Path) -> Result<WordList, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let (text, _, _, _) = crate::extract::txt::decode(&bytes, crate::extract::EncodingChoice::Auto);
    let analyzer = match crate::japanese::shared_any() {
        Some(a) => a,
        None => crate::japanese::shared(&[])?,
    };
    let mut words = Vec::new();
    let mut seen = HashSet::new();
    let mut norm = chars::NormStats::default();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
    {
        let item = line.split(['\t', ',', ';']).next().unwrap_or_default();
        let cleaned = anki::clean_field(item, &mut norm);
        for word in crate::japanese::field_keys(&analyzer, &cleaned)? {
            if seen.insert(word.clone()) {
                words.push(word);
            }
        }
    }
    if words.is_empty() {
        return Err(format!("No Japanese words found in {}", path.display()));
    }
    Ok(WordList {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_owned(),
        words,
        id: new_stable_id("wl"),
        updated_at: now_unix_ms(),
        ..Default::default()
    })
}

/// A word list for `lang`, keyed as that language's analysis keys its words.
pub fn read_list_for(lang: Lang, path: &Path) -> Result<WordList, String> {
    match lang {
        Lang::Zh => read_word_list(path),
        Lang::Ko => read_korean_list(path),
        Lang::Ja => read_japanese_list(path),
        l if l.is_latin() => read_european_list(l, path),
        _ => read_word_list(path),
    }
}

/// Read a plain-text or CSV vocabulary list for English, German, or French,
/// stripping common leading learner-deck articles (`der`/`die`/`das`, `le`/`la`/`l'`,
/// `to `) and preserving German noun capitalisation.
pub fn read_european_list(lang: Lang, path: &Path) -> Result<WordList, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let (text, _, _, _) = crate::extract::txt::decode(&bytes, crate::extract::EncodingChoice::Auto);
    let mut seen = std::collections::HashSet::new();
    let mut words = Vec::new();
    for line in text.lines() {
        let raw = line
            .trim_start_matches('\u{feff}')
            .split(['\t', ','])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        let key = normalize_european_list_entry(lang, raw);
        if !key.is_empty() && seen.insert(key.clone()) {
            words.push(key);
        }
    }
    Ok(WordList {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_owned(),
        words,
        id: new_stable_id("wl"),
        updated_at: now_unix_ms(),
        ..Default::default()
    })
}

/// Normalize an imported Anki or word-list entry for EN/DE/FR:
/// - German: strips leading `der`/`die`/`das`/`ein`/`eine` and optional plural after `;`/`|`.
/// - French: strips leading `le`/`la`/`les`/`un`/`une`/`l'`/`l’`/`du`/`de la`/`des`.
/// - English: strips leading `"to "` on verb entries.
pub fn normalize_european_list_entry(lang: Lang, raw: &str) -> String {
    hanstat_reading_core::vocab::normalize_european_list_entry(lang, raw)
}

/// Distinct Chinese words (runs of Han characters), in file order.
pub fn parse_word_list(text: &str) -> Vec<String> {
    hanstat_reading_core::vocab::parse_chinese_word_list(text)
}

/// Format a word list as UTF-8 CSV (with BOM so Excel detects UTF-8), one
/// `word` per row. Re-importable via [`read_word_list`] / [`read_korean_list`].
pub fn format_word_list_csv(words: &[String]) -> String {
    hanstat_reading_core::vocab::format_word_list_csv(words)
}

/// Format a word list as plain UTF-8 text, one word per line.
pub fn format_word_list_txt(words: &[String]) -> String {
    hanstat_reading_core::vocab::format_word_list_txt(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anki::Status;

    #[test]
    fn word_list_export_csv_and_txt_round_trip() {
        let words = vec![
            "没".to_owned(),
            "看到".to_owned(),
            "a,b".to_owned(),
            "say \"hi\"".to_owned(),
        ];
        let csv = format_word_list_csv(&words);
        assert!(csv.starts_with("\u{FEFF}word\n"));
        assert!(csv.contains("没\n看到\n\"a,b\"\n\"say \"\"hi\"\"\"\n"));

        let txt = format_word_list_txt(&words);
        assert_eq!(txt, "没\n看到\na,b\nsay \"hi\"");

        let zh_words = vec!["没".to_owned(), "看到".to_owned(), "身上".to_owned()];
        assert_eq!(parse_word_list(&format_word_list_csv(&zh_words)), zh_words);
        assert_eq!(parse_word_list(&format_word_list_txt(&zh_words)), zh_words);
    }

    #[test]
    fn learned_and_full_known_export_preserve_traditional_and_respect_exclusions() {
        let s = Settings {
            // Manually marked Traditional 說話 should beat Simplified HSK 1 说话 when folding.
            marked: vec!["說話".to_owned(), "花果山".to_owned()],
            levels: vec![1],
            lists: vec![WordList {
                name: "custom.txt".to_owned(),
                words: vec!["渡口".to_owned(), "说话".to_owned()],
                ..Default::default()
            }],
            read: vec![
                ReadBook {
                    id: "b1".to_owned(),
                    title: "Book 1".to_owned(),
                    words: vec![
                        "朋友".to_owned(),
                        "長生".to_owned(),
                        "秘密".to_owned(),
                        "隱藏".to_owned(),
                    ],
                    ..Default::default()
                },
                ReadBook {
                    id: "b2".to_owned(),
                    title: "Ignored".to_owned(),
                    no_words: true,
                    words: vec!["不該出現".to_owned()],
                    ..Default::default()
                },
            ],
            across: vec!["筋斗雲".to_owned(), "朋友".to_owned()],
            // Take back 秘密 (Traditional/Simplified match) and mark 隱藏 unknown.
            taken_back: vec!["秘密".to_owned()],
            unknown: vec!["隐藏".to_owned(), "爸爸".to_owned()],
            ..Default::default()
        };

        // UI learned list keeps marked-unknown words visible until taken back, includes across, skips no_words.
        let ui_learned = s.learned_reading_words(Lang::Zh, true, false);
        assert_eq!(ui_learned, vec!["朋友", "長生", "隱藏", "筋斗雲"]);
        assert!(!s.knows("不该出现", true));
        assert!(!s.sourced_words(true).any(|(_, word)| word == "不該出現"));

        // Export learned list excludes both taken_back and marked-unknown (folded).
        let export_learned = s.learned_reading_words(Lang::Zh, true, true);
        assert_eq!(export_learned, vec!["朋友", "長生", "筋斗雲"]);

        // Full export preserves Traditional 說話, deduplicates 说话 from list & HSK 1,
        // excludes 爸爸 (marked unknown in known.json), includes Anki word even if in unknown.
        let anki = vec!["說話".to_owned(), "電腦".to_owned(), "爸爸".to_owned()];
        let all = s.known_words_for_export(Lang::Zh, true, &anki);
        assert!(all.contains(&"說話".to_owned()));
        assert!(!all.contains(&"说话".to_owned()));
        assert!(all.contains(&"花果山".to_owned()));
        assert!(all.contains(&"渡口".to_owned()));
        assert!(all.contains(&"長生".to_owned()));
        assert!(all.contains(&"筋斗雲".to_owned()));
        assert!(all.contains(&"電腦".to_owned()));
        // 爸爸 was marked unknown, but Anki still knows it.
        assert!(all.contains(&"爸爸".to_owned()));
        // 秘密 was taken back, 隱藏 was marked unknown (not in Anki), 不該出現 was no_words.
        assert!(!all.contains(&"秘密".to_owned()));
        assert!(!all.contains(&"隱藏".to_owned()));
        assert!(!all.contains(&"不該出現".to_owned()));
    }

    #[test]
    fn non_chinese_learned_and_full_known_export_include_levels_and_across() {
        let mut s = Settings::default();
        let es = s.lang_words_mut(Lang::Es).unwrap();
        es.levels = vec![1];
        es.marked = vec!["estrella".to_owned()];
        es.lists = vec![WordList {
            name: "es.txt".to_owned(),
            words: vec!["camino".to_owned()],
            ..Default::default()
        }];
        es.across = vec!["bosque".to_owned()];
        es.taken_back = vec!["sombra".to_owned()];
        es.unknown = vec!["casa".to_owned()];
        let mut rb = ReadBook {
            id: "es1".to_owned(),
            title: "Libro".to_owned(),
            words: vec!["mar".to_owned(), "sombra".to_owned()],
            ..Default::default()
        };
        rb.set_lang(Lang::Es);
        s.read.push(rb);

        let learned = s.learned_reading_words(Lang::Es, false, true);
        assert_eq!(learned, vec!["mar", "bosque"]);

        let all = s.known_words_for_export(Lang::Es, false, &["nieve".to_owned()]);
        assert!(all.contains(&"estrella".to_owned()));
        assert!(all.contains(&"mar".to_owned()));
        assert!(all.contains(&"bosque".to_owned()));
        assert!(all.contains(&"camino".to_owned()));
        assert!(all.contains(&"ser".to_owned())); // CEFR A1 Spanish
        assert!(all.contains(&"nieve".to_owned())); // Anki
        assert!(!all.contains(&"sombra".to_owned())); // taken back
        assert!(!all.contains(&"casa".to_owned())); // marked unknown
    }

    #[test]
    fn hsk_data_matches_the_syllabus() {
        // Distinct words per band, after merging homographs (本1/本2) at their
        // first band; the syllabus lists 300/200/500/1000/1600/1800/5600 entries.
        let counts: Vec<usize> = BANDS.iter().map(|&b| hsk_count(b)).collect();
        assert_eq!(counts, [300, 197, 491, 990, 1579, 1777, 5562]);
        assert_eq!(HSK.len(), 10_896);
        let all: HashSet<&str> = HSK.iter().map(|(_, w)| *w).collect();
        assert_eq!(all.len(), HSK.len());
        assert!(all.iter().all(|w| w.chars().all(chars::is_han)));
        assert!(hsk_words(1).any(|w| w == "爸爸"));
    }

    #[test]
    fn tocfl_data_matches_the_list() {
        // 7,517 entries (160/234/347/485/1173/2342/2776) → 7,496 words after
        // splitting variants (你/妳) and optional parts (車(子)), each at its
        // first level, plus Simplified forms folding misses (着 for 著 read zhe).
        let counts: Vec<usize> = TOCFL_LEVELS.iter().map(|&b| tocfl_count(b)).collect();
        assert_eq!(counts, [184, 269, 392, 503, 1128, 2287, 2733]);
        assert_eq!(TOCFL.len(), 7_496);
        let all: HashSet<&str> = TOCFL.iter().map(|(_, w)| *w).collect();
        assert_eq!(all.len(), TOCFL.len());
        assert!(all.iter().all(|w| w.chars().all(chars::is_han)));
        let level = |w: &str| TOCFL.iter().find(|(_, x)| *x == w).map(|(b, _)| *b);
        assert_eq!(level("臺灣"), Some(1));
        assert_eq!(level("台灣"), Some(1));
        assert_eq!(level("車子"), Some(1));
        assert_eq!(level("車"), Some(1));
        // Zhuyin notes dropped: 著(ㄓㄠ)急, 名字(˙ㄗ).
        assert_eq!(level("著急"), Some(5));
        assert_eq!(level("名字"), Some(1));
        assert_eq!(level("古跡"), Some(5));
        // 著 is not in OpenCC's character table: the 着 forms are listed too,
        // but not for 著 read zhù.
        assert_eq!(level("着"), Some(2));
        assert_eq!(level("着急"), Some(5));
        assert_eq!(level("着名"), None);
        assert_eq!(level("借口"), Some(7));
    }

    #[test]
    fn hsk2021_data_matches_the_standard() {
        // 11,092 entries (500/772/973/1000/1071/1140/5636), variants listed in
        // full, each word at its first band.
        let counts: Vec<usize> = BANDS.iter().map(|&b| hsk2021_count(b)).collect();
        assert_eq!(counts, [506, 750, 949, 973, 1058, 1120, 5603]);
        assert_eq!(HSK2021.len(), 10_959);
        let all: HashSet<&str> = HSK2021.iter().map(|(_, w)| *w).collect();
        assert_eq!(all.len(), HSK2021.len());
        assert!(all.iter().all(|w| w.chars().all(chars::is_han)));
        let level = |w: &str| HSK2021.iter().find(|(_, x)| *x == w).map(|(b, _)| *b);
        assert_eq!(level("爸爸"), Some(1));
        assert_eq!(level("爸"), Some(1));
        assert_eq!(level("有一点儿"), Some(2));
        assert_eq!(level("极了"), Some(3));
        // Affixes, without the examples of their use.
        assert_eq!(level("第"), Some(1));
        assert_eq!(level("第二"), None);
        // The 2021 bands, not the 2025 ones.
        assert_eq!(level("网吧"), Some(6));
        assert!(!HSK.iter().any(|(_, w)| *w == "网吧"));
    }

    #[test]
    fn hsk2021_bands_mark_words() {
        let mut s = Settings::default();
        assert!(s.is_empty());
        s.set_hsk2021(6, true);
        s.set_hsk2021(7, true);
        assert!(!s.is_empty());
        assert_eq!(s.label(), "HSK (2021) 6–9");
        assert_eq!(s.apply(None, false).unwrap().word("网吧"), Status::Listed);
        s.set_band(1, true);
        s.set_hsk2(1, true);
        assert_eq!(s.label(), "HSK 1 + HSK (2021) 6–9 + HSK 2.0 1");
        // Saved only when ticked.
        let off = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!off.contains("hsk2021"), "{off}");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn a_book_read_without_its_words_marks_nothing() {
        let mut s = Settings::default();
        s.set_read(ReadBook {
            id: "a".into(),
            no_words: true,
            ..Default::default()
        });
        assert!(s.is_empty());
        assert!(s.read_book("a").is_some());
        assert_eq!(s.label(), "");
        s.set_band(1, true);
        assert_eq!(s.label(), "HSK 1");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // Marks saved before the choice existed count their words.
        let old: ReadBook = serde_json::from_str(r#"{"id":"b","words":["爱"]}"#).unwrap();
        assert!(!old.no_words);
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("no_words"), "{json}");
    }

    #[test]
    fn hsk2_data_matches_the_list() {
        // 5,000 entries (150/150/300/600/1300/2500), plus 4 from splitting the
        // paired entries (虽然……但是……), less 9 homographs kept at their first
        // level (得 助词 at 2, 得 助动词 at 4).
        let counts: Vec<usize> = HSK2_LEVELS.iter().map(|&b| hsk2_count(b)).collect();
        assert_eq!(counts, [150, 151, 297, 598, 1300, 2499]);
        assert_eq!(HSK2.len(), 4_995);
        let all: HashSet<&str> = HSK2.iter().map(|(_, w)| *w).collect();
        assert_eq!(all.len(), HSK2.len());
        assert!(all.iter().all(|w| w.chars().all(chars::is_han)));
        let level = |w: &str| HSK2.iter().find(|(_, x)| *x == w).map(|(b, _)| *b);
        assert_eq!(level("爸爸"), Some(1));
        assert_eq!(level("得"), Some(2));
        assert_eq!(level("虽然"), Some(2));
        assert_eq!(level("但是"), Some(2));
        assert_eq!(level("只有"), Some(3));
        // 2012 revision, not the 2010 lists: 饭馆 left level 1, 饭店 came in.
        assert_eq!(level("饭店"), Some(1));
        assert_eq!(level("饭馆"), None);
    }

    #[test]
    fn hsk2_levels_mark_words() {
        let mut s = Settings::default();
        s.set_hsk2(4, true);
        s.set_hsk2(1, true);
        s.set_hsk2(2, true);
        assert_eq!(s.hsk2, [1, 2, 4]);
        assert_eq!(s.label(), "HSK 2.0 1–2, 4");
        s.set_band(1, true);
        s.set_tocfl(1, true);
        assert_eq!(s.label(), "HSK 1 + HSK 2.0 1–2, 4 + TOCFL Novice 1");
        s.levels.clear();
        s.tocfl.clear();
        // 2.0-only words count; Simplified list words match a Traditional book when folding.
        assert_eq!(s.apply(None, false).unwrap().word("宾馆"), Status::Listed);
        let k = s.apply(None, true).unwrap();
        assert_eq!(k.word("賓館"), Status::Listed);
        assert!(!k.word("饭馆").is_known());
        // Saved only when ticked.
        let off = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!off.contains("hsk2"), "{off}");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.hsk2, [1, 2, 4]);
        assert!(back.levels.is_empty());
        assert_eq!(hsk2_label(&[1, 2, 3, 4, 5, 6]), "HSK 2.0 1–6");
        assert_eq!(hsk2_label(&[3]), "HSK 2.0 3");
    }

    #[test]
    fn level_lists_give_a_words_level_in_either_script() {
        assert_eq!(LevelList::Hsk.level("说话"), Some(1));
        assert_eq!(LevelList::Hsk2.level("说话"), Some(2));
        assert_eq!(
            LevelList::Hsk.level("說話"),
            Some(1),
            "Traditional finds it"
        );
        assert_eq!(
            LevelList::Tocfl.level("高兴"),
            Some(3),
            "Simplified finds 高興"
        );
        assert_eq!(LevelList::Tocfl.level("喜歡"), Some(1));
        assert_eq!(LevelList::Hsk.level("说梦话"), None);
        assert_eq!(LevelList::Tocfl.label(3), "TOCFL Level 1");
        assert_eq!(LevelList::Hsk.label(7), "HSK 7–9");
        assert_eq!(LevelList::Hsk2021.label(4), "HSK 4 (2021)");
        // Only the lists ticked; HSK 3.0 (2025) when none is.
        let mut s = Settings::default();
        assert_eq!(s.level_lists(), [LevelList::Hsk]);
        s.set_tocfl(2, true);
        assert_eq!(s.level_lists(), [LevelList::Tocfl]);
        s.set_band(1, true);
        assert_eq!(s.level_lists(), [LevelList::Hsk, LevelList::Tocfl]);
    }

    #[test]
    fn tocfl_levels_mark_words() {
        let mut s = Settings::default();
        assert!(s.is_empty());
        s.set_tocfl(3, true);
        s.set_tocfl(1, true);
        s.set_tocfl(2, true);
        assert_eq!(s.tocfl, [1, 2, 3]);
        assert_eq!(s.label(), "TOCFL Novice 1–Level 1");
        s.set_band(1, true);
        assert_eq!(s.label(), "HSK 1 + TOCFL Novice 1–Level 1");
        s.levels.clear();
        // Traditional list words match a Simplified book when folding.
        let k = s.apply(None, true).unwrap();
        assert_eq!(k.word("台湾"), Status::Listed);
        assert_eq!(k.word("臺灣"), Status::Listed);
        assert!(!k.word("著急").is_known());
        assert_eq!(k.word("着"), Status::Listed);
        let k = s.apply(None, false).unwrap();
        assert_eq!(k.word("臺灣"), Status::Listed);
        assert!(!k.word("台湾").is_known());
        // Saved only when ticked.
        let off = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!off.contains("tocfl"), "{off}");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.tocfl, [1, 2, 3]);
        assert_eq!(tocfl_label(&[3, 5, 6, 7]), "TOCFL Level 1, Level 3–5");
        assert_eq!(tocfl_label(&[1, 2]), "TOCFL Novice 1–2");
        assert_eq!(tocfl_band(7), "C");
    }

    #[test]
    fn settings_persist() {
        let dir = std::env::temp_dir().join(format!("hanstat-known-test-{}", std::process::id()));
        let p = dir.join("sub").join("known.json");
        assert_eq!(Settings::load_from(&p), (Settings::default(), None));
        let mut s = Settings::default();
        s.set_band(3, true);
        s.set_band(1, true);
        s.set_marked("顾九思", true);
        s.add_list(WordList {
            name: "a.txt".into(),
            path: r"C:\lists\a.txt".into(),
            words: vec!["你好".into(), "學習".into()],
            ..Default::default()
        });
        s.save_to(&p).unwrap();
        assert_eq!(Settings::load_from(&p), (s.clone(), None));
        // Re-importing the same file replaces the list.
        s.add_list(WordList {
            name: "a.txt".into(),
            path: r"C:\lists\a.txt".into(),
            words: vec!["再见".into()],
            ..Default::default()
        });
        assert_eq!(s.lists.len(), 1);
        s.save_to(&p).unwrap();
        assert_eq!(Settings::load_from(&p).0.lists[0].words, ["再见"]);
        // An unreadable file is kept aside, so saving can't lose it.
        std::fs::write(&p, "{not json").unwrap();
        let (bad, _) = Settings::load_from(&p);
        assert!(bad.is_empty());
        assert!(!p.exists());
        let kept = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("known.json.unreadable-")
            })
            .expect("kept aside");
        assert_eq!(std::fs::read(kept.path()).unwrap(), b"{not json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_settings_files_load() {
        let s: Settings = serde_json::from_str(r#"{"hsk":[1,2],"lists":[],"marked":[]}"#).unwrap();
        assert_eq!(s.levels, [1, 2]);
    }

    #[test]
    fn band_labels() {
        assert_eq!(bands_label(&[1, 2, 3]), "HSK 1–3");
        assert_eq!(bands_label(&[3, 1]), "HSK 1, 3");
        assert_eq!(bands_label(&[1, 2, 3, 4, 5, 6, 7]), "HSK 1–9");
        assert_eq!(bands_label(&[7]), "HSK 7–9");
        assert_eq!(bands_label(&[5, 6, 7]), "HSK 5–9");
        assert_eq!(band_label(7), "HSK 7–9");
        assert_eq!(band_label(3), "HSK 3");
    }

    #[test]
    fn word_list_lines() {
        let text = "\u{feff}# my list\n你好\n\n爱\tài\tlove\n1. 學習 [xuéxí]\n\"电脑\",diànnǎo\n<b>一路顺风</b>\n你好、再见\nhello\n";
        assert_eq!(
            parse_word_list(text),
            ["你好", "爱", "學習", "电脑", "一路顺风", "再见"]
        );
    }

    #[test]
    fn lists_add_to_anki_without_downgrading() {
        let mut base = Knowledge::empty(true);
        base.words.insert("我".into(), Status::Mature);
        base.words.insert("看".into(), Status::Learning);
        base.chars.insert('我', Status::Mature);
        base.chars.insert('看', Status::Learning);
        let s = Settings {
            levels: vec![],
            marked: vec!["跑步".into(), "我".into()],
            lists: vec![WordList {
                name: "a.txt".into(),
                path: "a.txt".into(),
                words: vec!["我".into(), "看".into(), "學習".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let k = s.apply(Some(&base), true).unwrap();
        assert_eq!(k.word("我"), Status::Mature);
        assert_eq!(k.word("看"), Status::Listed);
        // Folded like Anki words: the Simplified book form matches.
        assert_eq!(k.word("学习"), Status::Listed);
        assert_eq!(k.char('习'), Status::Listed);
        assert!(k.word("看").is_known());
        assert_eq!(k.word("跑步"), Status::Listed);
        // 我 is in the list and marked: counted once.
        assert_eq!(k.listed.words, 4);
        assert_eq!(k.listed.new_words, 3);
        assert_eq!(k.listed.new_chars, 5);
        assert_eq!(s.label(), "1 word list + 2 marked");
        // Marking alone is enough to have known words.
        let mut m = Settings::default();
        assert!(m.set_marked("跑步", true) && !m.set_marked("跑步", true));
        assert_eq!(m.apply(None, true).unwrap().word("跑步"), Status::Listed);
        assert!(m.set_marked("跑步", false) && m.is_empty());
        assert!(Settings::default().apply(None, true).is_none());
    }

    fn counts(w: &[(&str, u32)]) -> Vec<(String, u32)> {
        w.iter().map(|(w, n)| (w.to_string(), *n)).collect()
    }

    #[test]
    fn words_across_books() {
        let a = counts(&[
            ("的", 50),
            ("宝剑", 6),
            ("魔法", 12),
            ("灵石", 9),
            ("學習", 4),
        ]);
        let b = counts(&[("的", 40), ("宝剑", 5), ("灵石", 1), ("学习", 7)]);
        let c = counts(&[("魔法", 3)]);
        let ta: Vec<String> = vec!["的".into()];
        let tb: Vec<String> = vec!["的".into()];
        let tc: Vec<String> = Vec::new();
        let books = [(&a[..], &ta[..]), (&b[..], &tb[..])];
        // 宝剑 6 + 5 in two books; 灵石 9 + 1; 魔法 12 in one book only (its
        // own book left it out); 学习 4 + 7 once Traditional and Simplified
        // are one word; 的 was taken.
        assert_eq!(across_books(&books, 10, true), ["学习", "宝剑", "灵石"]);
        assert_eq!(across_books(&books, 10, false), ["宝剑", "灵石"]);
        assert_eq!(across_books(&books, 11, true), ["学习", "宝剑"]);
        assert!(across_books(&books, 12, true).is_empty());
        // Met elsewhere too, 魔法 counts.
        let books3 = [(&a[..], &ta[..]), (&b[..], &tb[..]), (&c[..], &tc[..])];
        assert!(across_books(&books3, 10, true).contains(&"魔法".to_owned()));
        // Unmarking one of the two takes 宝剑 back.
        assert!(across_books(&books[..1], 10, true).is_empty());
        // Words across books count as known.
        let s = Settings {
            across: vec!["宝剑".into()],
            ..Default::default()
        };
        assert!(!s.is_empty());
        assert_eq!(s.apply(None, true).unwrap().word("宝剑"), Status::Listed);
        assert_eq!(s.label(), "1 across books");
    }

    #[test]
    fn read_selection_takes_the_most_frequent_share() {
        let w = counts(&[
            ("的", 50),
            ("他", 40),
            ("说", 12),
            ("走", 10),
            ("跑", 9),
            ("飞", 1),
        ]);
        let pick = |p, m| -> Vec<&str> {
            read_selection(&w, p, m)
                .iter()
                .map(|(w, _)| w.as_str())
                .collect()
        };
        // 4 words occur 10+ times; 90% of 4 is 3.6, rounded up.
        assert_eq!(pick(90, 10), ["的", "他", "说", "走"]);
        assert_eq!(pick(50, 10), ["的", "他"]);
        assert_eq!(pick(100, 1).len(), 6);
        // A sliver of one word still takes it; 0% takes none.
        assert_eq!(pick(1, 10), ["的"]);
        assert!(pick(0, 10).is_empty());
        assert!(pick(100, 100).is_empty());
    }

    #[test]
    fn read_books_count_as_known_but_not_for_the_segmenter() {
        let mut s = Settings::default();
        s.set_marked("顾九思", true);
        s.set_read(ReadBook {
            id: "abc".into(),
            title: "长风渡".into(),
            words: vec!["我们".into(), "學習".into()],
            percent: 90,
            min_count: 10,
            ..Default::default()
        });
        assert!(s.read_book("abc").is_some() && s.read_book("x").is_none());
        let k = s.apply(None, true).unwrap();
        assert_eq!(k.word("我们"), Status::Listed);
        assert_eq!(k.word("学习"), Status::Listed);
        // Neither marked words nor books read go to the segmenter; lists do.
        assert!(s.segmenter_words().is_empty());
        s.add_list(WordList {
            name: "a.txt".into(),
            path: "a.txt".into(),
            words: vec!["学习".into(), "你好".into(), "学习".into()],
            ..Default::default()
        });
        assert_eq!(s.segmenter_words(), ["你好", "学习"]);
        s.lists.clear();
        assert_eq!(s.label(), "1 marked + 1 book read");
        // Marking the same book again replaces it.
        s.set_read(ReadBook {
            id: "abc".into(),
            words: vec!["他们".into()],
            ..Default::default()
        });
        assert_eq!(s.read.len(), 1);
        let k = s.apply(None, true).unwrap();
        assert!(k.word("他们").is_known() && !k.word("我们").is_known());
        // Unmarked: its words are no longer known.
        assert!(s.unset_read("abc") && !s.unset_read("abc"));
        s.set_marked("顾九思", false);
        assert!(s.is_empty());
        // Saved and read back.
        s.set_read(ReadBook {
            id: "j".into(),
            words: vec!["学习".into()],
            ..Default::default()
        });
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn words_taken_back_from_books_read_are_not_known_from_them() {
        let mut s = Settings::default();
        s.set_marked("我们", true);
        s.set_read(ReadBook {
            id: "a".into(),
            words: vec!["我们".into(), "學習".into(), "他们".into()],
            ..Default::default()
        });
        s.set_read(ReadBook {
            id: "b".into(),
            words: vec!["他们".into()],
            ..Default::default()
        });
        s.across = vec!["朋友".into()];
        // Taken back in its Simplified spelling: the Traditional one goes too.
        assert_eq!(
            s.set_taken_back(["学习", "他们", "朋友", "我们"], true, true),
            4
        );
        assert_eq!(s.set_taken_back(["學習"], true, true), 0);
        assert!(s.is_taken_back("學習", true) && !s.is_taken_back("學習", false));
        let k = s.apply(None, true).unwrap();
        assert!(!k.word("学习").is_known());
        // Gone from every book read and from the words across books…
        assert!(!k.word("他们").is_known() && !k.word("朋友").is_known());
        // …but a word marked with + stays known.
        assert!(k.word("我们").is_known());
        // Marking a book read again doesn't bring them back.
        s.set_read(ReadBook {
            id: "a".into(),
            words: vec!["学习".into()],
            ..Default::default()
        });
        assert!(!s.apply(None, true).unwrap().word("学习").is_known());
        // Restored by either spelling.
        assert_eq!(s.set_taken_back(["學習", "他们"], false, true), 2);
        let k = s.apply(None, true).unwrap();
        assert!(k.word("学习").is_known() && k.word("他们").is_known());
        assert!(!k.word("朋友").is_known());
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // Old files have none.
        let old: Settings = serde_json::from_str(r#"{"marked":["你"]}"#).unwrap();
        assert!(old.taken_back.is_empty());
    }

    #[test]
    fn popup_unmarks_list_and_book_words_but_not_anki() {
        let mut s = Settings::default();
        s.set_band(1, true);
        let listed = hsk_words(1).next().unwrap().to_owned();
        s.set_read(ReadBook {
            id: "a".into(),
            words: vec!["學習".into()],
            ..Default::default()
        });
        s.set_marked("跑步", true);
        let mut anki = Knowledge::empty(true);
        anki.add_listed([listed.as_str()], "x".into());
        let anki_only = Knowledge::empty(true);
        // A level's word, a book's word (by its other spelling) and a + mark.
        assert!(s.set_known_by_hand(&listed, false, true));
        assert!(s.set_known_by_hand("学习", false, true));
        assert!(s.set_known_by_hand("跑步", false, true));
        assert!(
            !s.is_marked("跑步") && !s.is_unknown("跑步", true),
            "a + mark just goes"
        );
        assert!(
            !s.set_known_by_hand("学习", false, true),
            "already not known"
        );
        let k = s.apply(Some(&anki_only), true).unwrap();
        assert!(
            ![listed.as_str(), "學習", "跑步"]
                .iter()
                .any(|w| k.word(w).is_known())
        );
        // Anki is untouched: what the popup can't unmark.
        assert!(s.apply(Some(&anki), true).unwrap().word(&listed).is_known());
        // Known again: from the level as before (no + mark), or by a + mark.
        assert!(s.set_known_by_hand(&listed, true, true));
        assert!(!s.is_marked(&listed) && !s.is_unknown(&listed, true));
        assert!(s.set_known_by_hand("跑步", true, true) && s.is_marked("跑步"));
        let k = s.apply(None, true).unwrap();
        assert!(k.word(&listed).is_known() && k.word("跑步").is_known());
        assert!(!k.word("学习").is_known());
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    /// A Japanese book read keeps its language; older builds see `korean`
    /// false (Chinese). A Korean one still writes `korean` alone.
    #[test]
    fn each_language_knows_only_its_own_words() {
        let read = |lang: Lang, word: &str| {
            let mut b = ReadBook {
                id: format!("{}-book", lang.tag()),
                words: vec![word.to_owned()],
                ..ReadBook::default()
            };
            b.set_lang(lang);
            b
        };
        let mut s = Settings {
            levels: vec![1],
            marked: vec!["猫咪".into()],
            ..Settings::default()
        };
        s.read = vec![
            read(Lang::Zh, "书架"),
            read(Lang::Ko, "책장"),
            read(Lang::Ja, "本棚"),
        ];
        let ko = s.lang_words_mut(Lang::Ko).unwrap();
        ko.levels = vec![1];
        ko.marked = vec!["먹다".into()];
        let ja = s.lang_words_mut(Lang::Ja).unwrap();
        ja.levels = vec![1];
        ja.marked = vec!["食べる".into()];
        ja.lists = vec![WordList {
            name: "ja.txt".into(),
            path: "ja.txt".into(),
            words: vec!["猫".into()],
            ..Default::default()
        }];
        assert!(!s.mark_lang(Lang::Zh, "猫", true));

        let zh = s.apply(None, false).unwrap();
        let ko = s.lang_knowledge(Lang::Ko, None).unwrap();
        let ja = s.lang_knowledge(Lang::Ja, None).unwrap();
        let knows = |k: &Knowledge, w: &str| k.word(w).is_known();
        // Each language's own words: a level-1 word, a + mark, a book read.
        assert!(knows(&zh, "我") && knows(&zh, "猫咪") && knows(&zh, "书架"));
        assert!(knows(&ko, "먹다") && knows(&ko, "책장"));
        assert!(knows(&ja, "会う") && knows(&ja, "食べる") && knows(&ja, "本棚"));
        assert!(knows(&ja, "猫"));
        // None of the other two's.
        for w in ["会う", "食べる", "本棚", "먹다", "책장"] {
            assert!(!knows(&zh, w), "{w} known in Chinese");
        }
        for w in ["我", "猫咪", "书架", "会う", "食べる", "本棚", "猫"] {
            assert!(!knows(&ko, w), "{w} known in Korean");
        }
        for w in ["我", "猫咪", "书架", "먹다", "책장"] {
            assert!(!knows(&ja, w), "{w} known in Japanese");
        }
    }

    #[test]
    fn word_forms_setting_keeps_the_old_name_and_defaults_on() {
        let read = |s: &str| {
            serde_json::from_str::<Settings>(s)
                .unwrap()
                .match_word_forms
        };
        assert!(read("{}"));
        assert!(!read(r#"{"match_korean_forms":false}"#));
        assert!(!read(r#"{"match_word_forms":false}"#));
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(json.contains(r#""match_word_forms":true"#));
    }

    #[test]
    fn known_by_hand_in_other_languages() {
        let mut s = Settings::default();
        let known = |s: &Settings, w: &str| {
            s.lang_knowledge(Lang::De, None)
                .is_some_and(|k| k.word(w).is_known())
        };
        s.set_lang_known_by_hand(Lang::De, "gehen", true);
        assert!(known(&s, "gehen"));
        s.set_lang_known_by_hand(Lang::De, "gehen", false);
        assert!(!known(&s, "gehen"));
        assert!(s.lang_words(Lang::De).unwrap().unknown.is_empty());
        // A list still has it: marked not known.
        s.lang_words_mut(Lang::De).unwrap().lists = vec![WordList {
            words: vec!["gehen".into()],
            ..Default::default()
        }];
        assert!(known(&s, "gehen"));
        s.set_lang_known_by_hand(Lang::De, "gehen", false);
        assert!(!known(&s, "gehen"));
        s.set_lang_known_by_hand(Lang::De, "gehen", true);
        assert!(known(&s, "gehen"));
    }

    #[test]
    #[ignore = "requires the pinned Kiwi CoNg model and SudachiDict"]
    fn words_saved_as_a_form_know_their_dictionary_form() {
        for (lang, form, word) in [
            (Lang::Ko, "뽀뽀했다", "뽀뽀하다"),
            (Lang::Ko, "까먹었어", "까먹다"),
            (Lang::Ja, "呼んでいた", "呼ぶ"),
        ] {
            let mut s = Settings::default();
            s.mark_lang(lang, form, true);
            let known = |s: &Settings, w: &str| {
                s.lang_knowledge(lang, None)
                    .is_some_and(|k| k.word(w).is_known())
            };
            assert!(known(&s, form) && known(&s, word), "{form} -> {word}");
            // Each form on its own.
            s.match_word_forms = false;
            assert!(known(&s, form) && !known(&s, word));
            s.match_word_forms = true;
            // Not known: the form's mark goes with it.
            s.set_lang_known_by_hand(lang, word, false);
            assert!(!known(&s, form) && !known(&s, word));
            assert!(!s.lang_words(lang).unwrap().marked.iter().any(|m| m == form));
        }
    }

    #[test]
    fn read_books_and_words_by_language() {
        let mut ja = ReadBook::default();
        ja.set_lang(Lang::Ja);
        let mut ko = ReadBook::default();
        ko.set_lang(Lang::Ko);
        let j = serde_json::to_value(&ja).unwrap();
        assert_eq!(j["lang"], "ja");
        assert!(j.get("korean").is_none());
        let k = serde_json::to_value(&ko).unwrap();
        assert_eq!(k["korean"], true);
        assert!(k.get("lang").is_none());
        assert_eq!(
            serde_json::from_value::<ReadBook>(j).unwrap().lang(),
            Lang::Ja
        );
        assert_eq!(
            serde_json::from_value::<ReadBook>(k).unwrap().lang(),
            Lang::Ko
        );

        let mut s = Settings::default();
        assert!(s.lang_words(Lang::Zh).is_none());
        assert!(s.lang_words(Lang::Ja).is_none());
        s.lang_words_mut(Lang::Ja)
            .unwrap()
            .marked
            .push("食べる".into());
        s.lang_words_mut(Lang::Ko)
            .unwrap()
            .marked
            .push("먹다".into());
        assert_eq!(s.korean.marked, ["먹다"]);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.lang_words(Lang::Ja).unwrap().marked, ["食べる"]);
        assert!(
            !serde_json::to_string(&Settings::default())
                .unwrap()
                .contains("langs")
        );
    }

    #[test]
    fn set_across_and_non_zh_read_books_without_lang_entry() {
        let mut s = Settings::default();
        // Setting empty across for a language with no LangWords entry should not create one.
        assert!(!s.set_across(Lang::Ja, Vec::new()));
        assert!(s.lang_words(Lang::Ja).is_none());

        // Read book in Japanese counts in lang_knowledge even before any LangWords entry exists.
        let mut rb = ReadBook {
            id: "ja1".into(),
            words: vec!["猫".into()],
            ..Default::default()
        };
        rb.set_lang(Lang::Ja);
        s.set_read(rb);
        let k = s.lang_knowledge(Lang::Ja, None).unwrap();
        assert!(k.word("猫").is_known());

        // Across words work for Chinese, Korean, and extra languages (Japanese).
        assert!(s.set_across(Lang::Zh, vec!["宝剑".into()]));
        assert!(!s.set_across(Lang::Zh, vec!["宝剑".into()]));
        assert_eq!(s.across_for(Lang::Zh), &["宝剑"]);

        assert!(s.set_across(Lang::Ko, vec!["사과".into()]));
        assert_eq!(s.across_for(Lang::Ko), &["사과"]);

        assert!(s.set_across(Lang::Ja, vec!["森".into()]));
        assert_eq!(s.across_for(Lang::Ja), &["森"]);
        let k2 = s.lang_knowledge(Lang::Ja, None).unwrap();
        assert!(k2.word("猫").is_known());
        assert!(k2.word("森").is_known());
    }
}

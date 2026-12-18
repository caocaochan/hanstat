//! The files of an imported dictionary (format version [`VERSION`]) and the
//! list of dictionaries.
//!
//! A dictionary lives in `dictionaries/<id>/`, `<id>` a random number given
//! at its first import and kept through updates:
//!
//! | file | contents |
//! |---|---|
//! | `meta.json` | [`Meta`] |
//! | `zdict` | the zstd dictionary the glossaries are compressed with |
//! | `gloss.bin` | the compressed glossaries, each distinct one once |
//! | `gloss.idx` | per glossary slot: offset u64, length u32 |
//! | `terms.bin` | term records (see [`TermRecord`]) |
//! | `keys.idx` | (xxh64 of the headword u64, term offset u64), sorted |
//! | `keys.bloom` | a Bloom filter of the headword hashes |
//! | `freq.bin` | frequency records: headword, reading ("" = any), value i32, display |
//! | `freq.idx` | (xxh64 of the headword u64, record offset u64), sorted |
//! | `freq.bloom` | a Bloom filter of the frequency headword hashes (optional) |
//! | `media.bin`, `media.json` | images, by their path in the zip |
//!
//! All numbers little-endian; strings are a u16 length and UTF-8.

use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Bumped when the files change: dictionaries of another version are
/// imported again.
pub const VERSION: u32 = 1;

pub const META: &str = "meta.json";
pub const ZDICT: &str = "zdict";
pub const GLOSS: &str = "gloss.bin";
pub const GLOSS_IDX: &str = "gloss.idx";
pub const TERMS: &str = "terms.bin";
pub const KEYS: &str = "keys.idx";
pub const BLOOM: &str = "keys.bloom";
pub const FREQ: &str = "freq.bin";
pub const FREQ_IDX: &str = "freq.idx";
pub const FREQ_BLOOM: &str = "freq.bloom";
pub const MEDIA: &str = "media.bin";
/// Kanji entries (`kanji_bank`): records sorted by character, each the
/// character (u32) then on, kun, tags, meanings and stats as strings
/// (meanings joined by U+001F; stats `key U+001F value` joined by U+001E).
pub const KANJI: &str = "kanji.bin";
/// (character u32, offset u32) per entry, sorted by character.
pub const KANJI_IDX: &str = "kanji.idx";
pub const MEDIA_IDX: &str = "media.json";

/// Bytes of a `gloss.idx` entry.
pub const SLOT_BYTES: usize = 12;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Meta {
    pub version: u32,
    pub title: String,
    pub revision: String,
    pub author: Option<String>,
    pub attribution: Option<String>,
    pub description: Option<String>,
    pub frequency_mode: Option<String>,
    /// The Yomitan format (1–3).
    pub format: u32,
    pub terms: u64,
    pub glossaries: u64,
    pub freqs: u64,
    pub media: u64,
    /// The longest headword, in characters.
    pub max_len: u32,
    /// The dictionary's `styles.css`.
    pub styles: String,
    pub update: Option<UpdateUrls>,
    pub source: Option<SourceZip>,
    /// Bytes on disk.
    pub bytes: u64,
    /// `sourceLanguage` of its `index.json` ("ko" for Korean). `None` for one
    /// that gives none, or was imported before it was kept: Chinese, unless
    /// its first headword is Hangul ([`super::store::Store::open`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_language: Option<String>,
    /// `targetLanguage` of its `index.json` ("en" for English glosses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_language: Option<String>,
    /// Its frequency files hold pronunciations (Yomitan's `ipa` mode, the
    /// display string the transcription), not frequencies.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pron: bool,
    /// Its frequency files hold pitch accents (Yomitan's `pitch` mode, the
    /// display string the downstep positions, `0,3`), not frequencies.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pitch: bool,
    /// Kanji entries ([`KANJI`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kanji: u64,
    /// Its headword index also holds the readings (a Japanese dictionary:
    /// かく finds 書く, as Yomitan matches readings).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_reading: bool,
    /// Its headword index also holds apostrophe-normalized & case-folded keys
    /// (European Latin-script dictionaries).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub latin_keys: bool,
    /// Language inferred from headwords and title at import time when
    /// `source_language` was omitted or unrecognized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_lang: Option<Lang>,
}

impl Meta {
    pub fn has_terms(&self) -> bool {
        self.terms > 0
    }
    pub fn has_freq(&self) -> bool {
        self.freqs > 0 && !self.pron && !self.pitch
    }
    /// It holds pitch accents ([`Meta::pitch`]).
    pub fn has_pitch(&self) -> bool {
        self.freqs > 0 && self.pitch
    }
    /// It holds pronunciations ([`Meta::pron`]).
    pub fn has_pron(&self) -> bool {
        self.freqs > 0 && self.pron
    }
    /// A Korean dictionary, by `sourceLanguage`.
    pub fn is_korean(&self) -> bool {
        self.declared_lang() == Some(Lang::Ko)
    }
    /// A Japanese dictionary, by `sourceLanguage`.
    pub fn is_japanese(&self) -> bool {
        self.declared_lang() == Some(Lang::Ja)
    }
    /// The language its `sourceLanguage` names, if one of the reader's.
    pub fn declared_lang(&self) -> Option<Lang> {
        let l = self.source_language.as_deref()?;
        Lang::from_code(l)
    }

    /// Best-guess language combining `sourceLanguage` metadata, import-time
    /// detection, and title heuristics.
    pub fn effective_lang(&self) -> Lang {
        self.declared_lang()
            .or(self.detected_lang)
            .unwrap_or_else(|| infer_lang_from_title(&self.title))
    }

    /// Best-guess gloss/definition language combining `targetLanguage` metadata
    /// and bilingual title heuristics (`wty-de-en` → `En`, `wty-de-de` → `De`).
    pub fn target_lang(&self) -> Option<Lang> {
        self.target_language
            .as_deref()
            .and_then(Lang::from_code)
            .or_else(|| super::lang_detect::infer_target_lang_from_title(&self.title))
    }

    /// Human-readable kind label for dictionary managers (Pronunciation, Pitch,
    /// Kanji, Terms + frequency, Frequency, or Terms).
    pub fn kind_label(&self) -> &'static str {
        if self.has_pron() {
            "Pronunciation"
        } else if self.has_pitch() {
            "Pitch"
        } else if self.has_terms() && self.has_freq() {
            "Terms, frequency"
        } else if self.has_freq() {
            "Frequency"
        } else if self.kanji > 0 && !self.has_terms() {
            "Kanji"
        } else {
            "Terms"
        }
    }
}

/// Infer a dictionary's language from its title when `sourceLanguage` is omitted.
pub fn infer_lang_from_title(title: &str) -> Lang {
    super::lang_detect::infer_lang_from_title(title)
}

/// Where a newer revision is announced (`indexUrl`) and downloaded.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UpdateUrls {
    pub index_url: String,
    pub download_url: String,
}

/// The zip a dictionary was imported from.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SourceZip {
    pub size: u64,
}

/// The dictionaries, in the user's order.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub dicts: Vec<Entry>,
    /// Unix seconds of the last automatic update check.
    pub last_auto_check: u64,
    /// The default dictionary (CC-CEDICT) was installed once: never again,
    /// so deleting it sticks.
    pub default_installed: bool,
    /// The Korean defaults (the app's `jobs::KO_DEFAULTS`) were installed
    /// once, with the first Korean book: never again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ko_default_installed: bool,
    /// The Japanese defaults (the app's `jobs::JA_DEFAULTS`) were installed
    /// once, with the first Japanese book: never again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ja_default_installed: bool,
    /// Additional languages whose starter defaults were installed once (by BCP 47 tag).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub extra_defaults_installed: std::collections::BTreeSet<String>,
}

impl Manifest {
    /// Marks `lang`'s default dictionaries as installed and says whether
    /// they hadn't been: each language's defaults come once ever, so a
    /// deleted one stays deleted.
    pub fn take_default(&mut self, lang: Lang) -> bool {
        match lang {
            Lang::Zh => !std::mem::replace(&mut self.default_installed, true),
            Lang::Ko => !std::mem::replace(&mut self.ko_default_installed, true),
            Lang::Ja => !std::mem::replace(&mut self.ja_default_installed, true),
            other => self.extra_defaults_installed.insert(other.tag().to_owned()),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub enabled: bool,
    #[serde(default)]
    pub check: Option<Check>,
    /// Its entries start collapsed in the popup.
    #[serde(default)]
    pub collapsed: bool,
    /// User-chosen language override (takes precedence over `Meta::source_language`
    /// and automatic detection; preserved across dictionary updates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
}

/// The last update check of a dictionary.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Check {
    pub result: CheckResult,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CheckResult {
    UpToDate,
    Available {
        revision: String,
        download_url: String,
    },
    Failed(String),
}

impl Manifest {
    pub fn path(root: &Path) -> PathBuf {
        root.join("dictionaries.json")
    }

    pub fn load(root: &Path) -> Manifest {
        std::fs::read(Self::path(root))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Written to a temporary file and renamed, so a crash never leaves half a list.
    pub fn save(&self, root: &Path) -> Result<(), String> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        write_atomic(&Self::path(root), &serde_json::to_vec_pretty(self).unwrap())
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A new dictionary id.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

/// A read-only mapped file (an empty one is not mapped: Windows can't map it).
pub enum Bytes {
    Map(memmap2::Mmap),
    Empty,
}

impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Map(m) => m,
            Bytes::Empty => &[],
        }
    }
}

impl Bytes {
    pub fn map(path: &Path) -> Result<Bytes, String> {
        let f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Bytes::Empty),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        if len == 0 {
            return Ok(Bytes::Empty);
        }
        // Safety: the dictionary's files are written once, before they are
        // mapped, and replaced only by renaming a new folder in after the
        // maps are dropped.
        unsafe { memmap2::Mmap::map(&f) }
            .map(Bytes::Map)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

pub fn put_str(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len().min(u16::MAX as usize);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    out.extend_from_slice(&(n as u16).to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..n]);
}

/// Read a string at `*p`, moving past it. `None` if the record is cut short.
pub fn get_str<'a>(b: &'a [u8], p: &mut usize) -> Option<&'a str> {
    let n = u16::from_le_bytes(b.get(*p..*p + 2)?.try_into().ok()?) as usize;
    let s = std::str::from_utf8(b.get(*p + 2..*p + 2 + n)?).ok()?;
    *p += 2 + n;
    Some(s)
}

pub fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

/// A term record of `terms.bin`: headword, reading, definition tags, rules
/// (written only for Korean dictionaries, for their deinflection; empty for
/// the others, as format version 1 always wrote them), term tags
/// (strings), then score i32, glossary slot u32 and its place in the
/// dictionary u64 (bank number << 32 | row), which orders equal results as
/// the dictionary does.
#[derive(Clone, Debug, PartialEq)]
pub struct TermRecord<'a> {
    pub expr: &'a str,
    pub reading: &'a str,
    pub def_tags: &'a str,
    /// Yomitan's rule identifiers (`"v adj"`); empty but for Korean.
    pub rules: &'a str,
    pub term_tags: &'a str,
    pub score: i32,
    pub slot: u32,
    pub order: u64,
}

impl<'a> TermRecord<'a> {
    pub fn write(&self, out: &mut Vec<u8>) {
        put_str(out, self.expr);
        put_str(out, self.reading);
        put_str(out, self.def_tags);
        put_str(out, self.rules);
        put_str(out, self.term_tags);
        out.extend_from_slice(&self.score.to_le_bytes());
        out.extend_from_slice(&self.slot.to_le_bytes());
        out.extend_from_slice(&self.order.to_le_bytes());
    }

    pub fn read(b: &'a [u8], at: usize) -> Option<TermRecord<'a>> {
        let mut p = at;
        let expr = get_str(b, &mut p)?;
        let reading = get_str(b, &mut p)?;
        let def_tags = get_str(b, &mut p)?;
        let rules = get_str(b, &mut p)?;
        let term_tags = get_str(b, &mut p)?;
        let score = u32_at(b, p)? as i32;
        let slot = u32_at(b, p + 4)?;
        let order = u64_at(b, p + 8)?;
        Some(TermRecord {
            expr,
            reading,
            def_tags,
            rules,
            term_tags,
            score,
            slot,
            order,
        })
    }

    /// Just the headword (cheap: for checking a hash match).
    #[cfg(test)]
    fn expr_at(b: &'a [u8], at: usize) -> Option<&'a str> {
        let mut p = at;
        get_str(b, &mut p)
    }

    /// True if Wiktionary/Kaikki/wty tagged this record as `"non-lemma"`.
    pub fn is_non_lemma(&self) -> bool {
        self.def_tags.split_whitespace().any(|t| t == "non-lemma")
            || self.term_tags.split_whitespace().any(|t| t == "non-lemma")
            || self.rules.split_whitespace().any(|t| t == "non-lemma")
    }
}

/// The first entry of a sorted (hash, offset) index with this hash.
pub fn lower_bound(keys: &[u8], h: u64) -> usize {
    let (mut lo, mut hi) = (0, keys.len() / 16);
    while lo < hi {
        let m = (lo + hi) / 2;
        if u64_at(keys, m * 16).unwrap_or(u64::MAX) < h {
            lo = m + 1;
        } else {
            hi = m;
        }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip() {
        let r = TermRecord {
            expr: "说话",
            reading: "shuō huà",
            def_tags: "v",
            rules: "",
            term_tags: "",
            score: -3,
            slot: 77,
            order: (2 << 32) | 5,
        };
        let mut b = vec![9u8];
        r.write(&mut b);
        assert_eq!(TermRecord::read(&b, 1), Some(r.clone()));
        assert_eq!(TermRecord::expr_at(&b, 1), Some("说话"));
        assert_eq!(TermRecord::read(&b[..b.len() - 1], 1), None, "cut short");
        // Backwards compatibility with existing v1 `terms.bin` containing non-empty rules.
        let mut legacy = Vec::new();
        put_str(&mut legacy, r.expr);
        put_str(&mut legacy, r.reading);
        put_str(&mut legacy, r.def_tags);
        put_str(&mut legacy, "v5");
        put_str(&mut legacy, r.term_tags);
        legacy.extend_from_slice(&r.score.to_le_bytes());
        legacy.extend_from_slice(&r.slot.to_le_bytes());
        legacy.extend_from_slice(&r.order.to_le_bytes());
        assert_eq!(
            TermRecord::read(&legacy, 0),
            Some(TermRecord { rules: "v5", ..r })
        );
    }

    #[test]
    fn long_strings_are_cut_at_a_character() {
        let s = "字".repeat(30_000);
        let mut b = Vec::new();
        put_str(&mut b, &s);
        let mut p = 0;
        let back = get_str(&b, &mut p).unwrap();
        assert!(back.len() <= u16::MAX as usize && back.chars().all(|c| c == '字'));
    }

    #[test]
    fn empty_and_missing_files_map_to_nothing() {
        let dir = std::env::temp_dir().join(format!("hanstat-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert!(Bytes::map(&empty).unwrap().is_empty());
        assert!(Bytes::map(&dir.join("missing")).unwrap().is_empty());
        std::fs::write(dir.join("one"), b"x").unwrap();
        assert_eq!(&*Bytes::map(&dir.join("one")).unwrap(), b"x");
        std::fs::remove_dir_all(&dir).ok();
    }
}

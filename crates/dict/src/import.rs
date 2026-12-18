//! Importing Yomitan dictionary zips and [collection] exports into [`super::format`].
//!
//! The term and frequency banks are read in parallel, one bank per worker at
//! a time (a bank is a few MB; a whole dictionary unzipped can be gigabytes,
//! never held at once). Each glossary is kept as its raw JSON text, hashed,
//! and stored once: the first bank to claim a glossary compresses it (zstd,
//! with a dictionary trained on a sample of the first bank) and the claim
//! gives it a slot number, which the term records point to. One writer
//! appends to the files; the indexes are sorted at the end.

use super::bloom::Bloom;
use super::format::{self, Meta, SourceZip, TermRecord, UpdateUrls, put_str};
use super::xxh64;
use hanstat_reading_core::lang::Lang;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

pub mod collection;

/// A bank larger than this (unzipped) is refused, as is a zip whose files
/// add up to more than [`MAX_TOTAL`]: a guard against zip bombs. The largest
/// bank seen in real dictionaries is 27 MB.
const MAX_BANK: u64 = 256 << 20;
const MAX_TOTAL: u64 = 16 << 30;

/// Banks done and to do, for a progress bar.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Relaxed);
        if t == 0 {
            0.0
        } else {
            self.done.load(Relaxed) as f32 / t as f32
        }
    }
}

/// What `index.json` says, before anything is imported.
#[derive(Clone, Debug, PartialEq)]
pub struct Index {
    pub title: String,
    pub revision: String,
    pub format: u32,
    pub update: Option<UpdateUrls>,
    pub author: Option<String>,
    pub attribution: Option<String>,
    pub description: Option<String>,
    pub frequency_mode: Option<String>,
    /// `sourceLanguage` ("ko" for Korean).
    pub source_language: Option<String>,
    /// `targetLanguage` ("en" for English glosses).
    pub target_language: Option<String>,
}

/// An http(s) URL, as Yomitan requires of `indexUrl` and `downloadUrl`.
pub fn valid_url(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://"))
        && s.len() > 8
        && !s.contains(char::is_whitespace)
}

impl Index {
    pub fn parse(text: &str) -> Result<Index, String> {
        let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("index.json: {e}"))?;
        Self::from_value(&v)
    }

    fn from_value(v: &serde_json::Value) -> Result<Index, String> {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
        let title = s("title")
            .filter(|t| !t.trim().is_empty())
            .ok_or("index.json has no title")?;
        // Revisions are strings; some dictionaries write a number.
        let revision = match v.get("revision") {
            Some(serde_json::Value::String(r)) => r.clone(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => return Err("index.json has no revision".into()),
        };
        let format = v
            .get("format")
            .or_else(|| v.get("version"))
            .and_then(|x| x.as_u64())
            .unwrap_or(3) as u32;
        // Yomitan keeps the URLs only of a dictionary marked updatable; it
        // refuses one whose URLs are not valid, where hanstat imports it as
        // not updatable.
        let update = match (
            v.get("isUpdatable").and_then(|x| x.as_bool()),
            s("indexUrl"),
            s("downloadUrl"),
        ) {
            (Some(true), Some(i), Some(d)) if valid_url(&i) && valid_url(&d) => Some(UpdateUrls {
                index_url: i,
                download_url: d,
            }),
            _ => None,
        };
        Ok(Index {
            title,
            revision,
            format,
            update,
            author: s("author"),
            attribution: s("attribution"),
            description: s("description"),
            frequency_mode: s("frequencyMode"),
            source_language: s("sourceLanguage"),
            target_language: s("targetLanguage"),
        })
    }
}

/// Read only `index.json` of a zip.
pub fn read_index(zip_path: &Path) -> Result<Index, String> {
    let f = std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    read_index_reader(std::io::BufReader::new(f), &zip_path.display().to_string())
}

/// Read only `index.json` of a zip held as bytes (e.g. a memory-mapped file).
pub fn read_index_bytes(zip_bytes: &[u8], label: &str) -> Result<Index, String> {
    read_index_reader(Cursor::new(zip_bytes), label)
}

fn read_index_reader<R: Read + std::io::Seek>(reader: R, label: &str) -> Result<Index, String> {
    let mut z = zip::ZipArchive::new(reader).map_err(|e| format!("{label}: not a zip ({e})"))?;
    let mut text = String::new();
    z.by_name("index.json")
        .map_err(|_| "the zip has no index.json: not a Yomitan dictionary".to_string())?
        .read_to_string(&mut text)
        .map_err(|e| format!("index.json: {e}"))?;
    Index::parse(&text)
}

/// A term bank row, borrowing from the bank's bytes: `[expression, reading,
/// definitionTags, rules, score, glossary, sequence, termTags]`. The glossary
/// stays raw JSON. The field names also accept Yomitan's IndexedDB objects.
#[derive(Deserialize)]
struct TermRow<'a> {
    #[serde(borrow, rename = "expression")]
    expr: Cow<'a, str>,
    #[serde(borrow)]
    reading: Cow<'a, str>,
    #[serde(borrow, rename = "definitionTags")]
    def_tags: Option<Cow<'a, str>>,
    /// Kept raw: read only for a Korean dictionary.
    #[serde(borrow)]
    rules: &'a RawValue,
    score: f64,
    #[serde(borrow, rename = "glossary")]
    gloss: &'a RawValue,
    #[serde(default, rename = "sequence")]
    _seq: Option<i64>,
    #[serde(default, borrow, rename = "termTags")]
    term_tags: Option<Cow<'a, str>>,
}

/// A `term_meta` row: `[expression, mode, data]`.
#[derive(Deserialize)]
struct MetaRow<'a> {
    #[serde(borrow, rename = "expression")]
    expr: Cow<'a, str>,
    #[serde(borrow)]
    mode: Cow<'a, str>,
    #[serde(borrow)]
    data: &'a RawValue,
}

/// Yomitan's frequency value shapes: `5`, `"5"`, `{value, displayValue}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum FreqValue<'a> {
    Num(f64),
    #[serde(borrow)]
    Str(Cow<'a, str>),
    Obj {
        value: f64,
        #[serde(rename = "displayValue", default, borrow)]
        display: Option<Cow<'a, str>>,
    },
}

#[derive(Deserialize)]
struct WithReading<'a> {
    #[serde(borrow, default)]
    reading: Option<Cow<'a, str>>,
    #[serde(borrow)]
    frequency: FreqValue<'a>,
}

/// Extract the first numeric rank/count from a decorated frequency string
/// (e.g. `"#42"`, `"1,234"`, `"42㋕"`). Returns `None` when there are no digits.
fn extract_freq_number(s: &str) -> Option<i32> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit())?;
    let mut num = String::new();
    if start > 0 && bytes[start - 1] == b'-' {
        num.push('-');
    }
    let mut i = start;
    let mut seen_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            num.push(b as char);
        } else if b == b',' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
            // Skip thousands separator between digits.
        } else if b == b'.' && !seen_dot && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
            seen_dot = true;
            num.push('.');
        } else {
            break;
        }
        i += 1;
    }
    let n: f64 = num.parse().ok()?;
    n.is_finite().then_some(n as i32)
}

/// A frequency entry's (reading, value, display): any of the value shapes,
/// alone or as `{reading, frequency}` (the reading then limits it).
pub fn parse_freq(data: &str) -> Option<(String, i32, String)> {
    fn flat(v: FreqValue) -> Option<(i32, String)> {
        match v {
            FreqValue::Num(n) => Some((n as i32, (n as i64).to_string())),
            FreqValue::Str(s) => {
                let trimmed = s.trim();
                let n = trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(|x| x as i32)
                    .or_else(|| extract_freq_number(trimmed))?;
                Some((n, s.into_owned()))
            }
            FreqValue::Obj { value, display } => Some((
                value as i32,
                display
                    .filter(|d| !d.is_empty())
                    .map_or_else(|| (value as i64).to_string(), Cow::into_owned),
            )),
        }
    }
    let s = data.trim();
    if s.starts_with('{') && s.contains("\"frequency\"") {
        let w: WithReading = serde_json::from_str(s).ok()?;
        let (v, d) = flat(w.frequency)?;
        return Some((w.reading.map(Cow::into_owned).unwrap_or_default(), v, d));
    }
    let (v, d) = flat(serde_json::from_str(s).ok()?)?;
    Some((String::new(), v, d))
}

/// Glossary hashes already claimed: the first claim gives the slot.
struct Claims {
    shards: Vec<Mutex<FxHashMap<u128, u32>>>,
    next: AtomicU32,
}

impl Claims {
    fn new() -> Claims {
        Claims {
            shards: (0..256).map(|_| Mutex::new(FxHashMap::default())).collect(),
            next: AtomicU32::new(0),
        }
    }
    /// The slot of this glossary, and whether this call claimed it.
    fn claim(&self, h: u128) -> (u32, bool) {
        let mut s = self.shards[(h >> 120) as usize].lock().unwrap();
        if let Some(slot) = s.get(&h) {
            return (*slot, false);
        }
        let slot = self.next.fetch_add(1, Relaxed);
        s.insert(h, slot);
        (slot, true)
    }
}

#[derive(Default)]
struct BankOut {
    terms: Vec<u8>,
    keys: Vec<(u64, u64)>,
    gloss: Vec<u8>,
    /// (slot, offset in `gloss`, length)
    slots: Vec<(u32, u32, u32)>,
    n_terms: u64,
    max_len: u32,
    freq: Vec<u8>,
    freq_keys: Vec<(u64, u64)>,
    n_freq: u64,
    /// Of `n_freq`, pronunciations (`ipa` mode).
    n_pron: u64,
    /// Of `n_freq`, pitch accents (`pitch` mode).
    n_pitch: u64,
    /// Kanji entries: (character, record without the character).
    kanji: Vec<(u32, Vec<u8>)>,
}

enum Kind {
    Term,
    Meta,
    Kanji,
}

#[derive(Clone)]
enum Source<'a> {
    Zip(zip::ZipArchive<Cursor<&'a [u8]>>),
    Collection {
        banks: &'a [&'a [&'a RawValue]],
        media: &'a [&'a RawValue],
    },
}

enum Bank<'a> {
    Zip(Vec<u8>),
    Collection(&'a [&'a RawValue]),
}

impl Bank<'_> {
    fn rows<'a, T: Deserialize<'a>>(&'a self, name: &str) -> Result<Vec<T>, String> {
        match self {
            Self::Zip(bytes) => serde_json::from_slice(bytes),
            Self::Collection(rows) => rows.iter().map(|r| serde_json::from_str(r.get())).collect(),
        }
        .map_err(|e| format!("{name}: {e}"))
    }
}

impl<'a> Source<'a> {
    fn bank(&mut self, i: usize) -> Result<(String, Bank<'a>), String> {
        let z = match self {
            Self::Zip(z) => z,
            Self::Collection { banks, .. } => {
                return Ok((format!("collection_{}", i + 1), Bank::Collection(banks[i])));
            }
        };
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().unwrap_or_default().to_string();
        if f.size() > MAX_BANK && name.ends_with(".json") {
            return Err(format!(
                "{name}: {} MB unzipped, more than a bank can be",
                f.size() >> 20
            ));
        }
        let mut b = Vec::with_capacity(f.size().min(MAX_BANK) as usize);
        f.read_to_end(&mut b).map_err(|e| format!("{name}: {e}"))?;
        Ok((name, Bank::Zip(b)))
    }

    fn media(&mut self, i: usize, b: &mut Vec<u8>) -> Result<Option<String>, String> {
        b.clear();
        match self {
            Self::Zip(z) => {
                let mut f = z.by_index(i).map_err(|e| e.to_string())?;
                let name = f.name().unwrap_or_default().to_string();
                if f.size() > MAX_BANK {
                    return Ok(None);
                }
                b.reserve(f.size() as usize);
                f.read_to_end(b).map_err(|e| format!("{name}: {e}"))?;
                Ok(Some(name))
            }
            Self::Collection { media, .. } => collection::decode_media(media[i], b).map(Some),
        }
    }
}

/// A bank's number from its name (`term_bank_12.json` → 12).
fn bank_number(name: &str) -> u64 {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.trim_end_matches(".json")
        .rsplit('_')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn term_bank(
    name: &str,
    b: &Bank,
    c: &mut zstd::bulk::Compressor,
    claims: &Claims,
    lang: Option<Lang>,
) -> Result<BankOut, String> {
    let japanese = lang == Some(Lang::Ja);
    let latin = lang.is_some_and(Lang::is_latin);
    let rows: Vec<TermRow> = b.rows(name)?;
    let mut o = BankOut {
        terms: Vec::with_capacity(rows.len() * 48),
        keys: Vec::with_capacity(if latin { rows.len() * 2 } else { rows.len() }),
        n_terms: rows.len() as u64,
        ..Default::default()
    };
    let mut buf = Vec::new();
    let bank = bank_number(name) << 32;
    for (row, r) in rows.iter().enumerate() {
        let g = r.gloss.get().as_bytes();
        let (slot, mine) = claims.claim(xxh64::wide(g));
        if mine {
            buf.clear();
            buf.reserve(zstd::zstd_safe::compress_bound(g.len()));
            c.compress_to_buffer(g, &mut buf)
                .map_err(|e| format!("{name}: {e}"))?;
            o.slots.push((slot, o.gloss.len() as u32, buf.len() as u32));
            o.gloss.extend_from_slice(&buf);
        }
        let reading: &str = if r.reading.is_empty() {
            &r.expr
        } else {
            &r.reading
        };
        let at = o.terms.len() as u64;
        // Rules for Korean, Japanese, and European (EN/DE/FR/ES) deinflection.
        let rules: Cow<str> = if matches!(
            lang,
            Some(Lang::Ko | Lang::Ja | Lang::En | Lang::De | Lang::Fr | Lang::Es)
        ) {
            serde_json::from_str(r.rules.get()).unwrap_or_default()
        } else {
            Cow::Borrowed("")
        };
        TermRecord {
            expr: &r.expr,
            reading,
            def_tags: r.def_tags.as_deref().unwrap_or(""),
            rules: &rules,
            term_tags: r.term_tags.as_deref().unwrap_or(""),
            score: r.score as i32,
            slot,
            order: bank | row as u64,
        }
        .write(&mut o.terms);
        o.keys.push((xxh64::key(&r.expr), at));
        o.max_len = o.max_len.max(r.expr.chars().count() as u32);
        // Japanese: kana text finds the kanji headword by its reading.
        if japanese && reading != &*r.expr {
            o.keys.push((xxh64::key(reading), at));
            o.max_len = o.max_len.max(reading.chars().count() as u32);
        }
        // European Latin dicts: also index apostrophe-normalized & case-folded keys
        // pointing to the exact same TermRecord offset (zero glossary duplication).
        if latin {
            let norm = hanstat_reading_core::eu_morph::normalize_apostrophes(&r.expr);
            if norm != *r.expr {
                o.keys.push((xxh64::key(&norm), at));
            }
            let lower = norm.to_lowercase();
            if lower != norm && lower != *r.expr {
                o.keys.push((xxh64::key(&lower), at));
            }
        }
    }
    Ok(o)
}

fn meta_bank(name: &str, b: &Bank) -> Result<BankOut, String> {
    let rows: Vec<MetaRow> = b.rows(name)?;
    let mut o = BankOut::default();
    for r in &rows {
        let (reading, value, display) = match &*r.mode {
            "freq" => match parse_freq(r.data.get()) {
                Some(f) => f,
                None => continue,
            },
            // Pronunciations go in the frequency files, the transcription as
            // the display string (`Meta::pron`).
            "ipa" => match parse_ipa(r.data.get()) {
                Some((reading, ipa)) => {
                    o.n_pron += 1;
                    (reading, 0, ipa)
                }
                None => continue,
            },
            // Pitch accents likewise: the downstep positions as the display
            // string (`2` or `0,3`), the first as the value (`Meta::pitch`).
            "pitch" => match parse_pitch(r.data.get()) {
                Some((reading, positions)) => {
                    o.n_pitch += 1;
                    let first = positions.first().copied().unwrap_or(0) as i32;
                    let shown = positions
                        .iter()
                        .map(|p| p.to_string())
                        .collect::<Vec<_>>()
                        .join(",");
                    (reading, first, shown)
                }
                None => continue,
            },
            _ => continue,
        };
        o.freq_keys.push((xxh64::key(&r.expr), o.freq.len() as u64));
        put_str(&mut o.freq, &r.expr);
        put_str(&mut o.freq, &reading);
        o.freq.extend_from_slice(&value.to_le_bytes());
        put_str(&mut o.freq, &display);
        o.n_freq += 1;
    }
    Ok(o)
}

/// A `kanji_bank` row: `[character, onyomi, kunyomi, tags, meanings,
/// stats]` (format 3), or format 1's `[character, onyomi, kunyomi, tags,
/// meaning…]`.
fn kanji_bank(name: &str, b: &Bank) -> Result<BankOut, String> {
    let rows: Vec<Vec<&RawValue>> = b.rows(name)?;
    let mut o = BankOut::default();
    let text = |v: Option<&&RawValue>| -> String {
        v.and_then(|v| serde_json::from_str::<String>(v.get()).ok())
            .unwrap_or_default()
    };
    for r in &rows {
        let ch = text(r.first());
        let mut cs = ch.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else {
            continue;
        };
        let meanings: Vec<String> = match r.get(4) {
            Some(v) if v.get().trim_start().starts_with('[') => {
                serde_json::from_str(v.get()).unwrap_or_default()
            }
            _ => r.iter().skip(4).map(|v| text(Some(v))).collect(),
        };
        let stats: Vec<(String, String)> = r
            .get(5)
            .filter(|v| v.get().trim_start().starts_with('{'))
            .and_then(|v| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(v.get()).ok()
            })
            .map(|m| {
                m.into_iter()
                    .map(|(k, v)| {
                        let v = match v {
                            serde_json::Value::String(s) => s,
                            other => other.to_string(),
                        };
                        (k, v)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut rec = Vec::new();
        put_str(&mut rec, &text(r.get(1)));
        put_str(&mut rec, &text(r.get(2)));
        put_str(&mut rec, &text(r.get(3)));
        put_str(
            &mut rec,
            &meanings
                .iter()
                .map(|m| m.trim())
                .filter(|m| !m.is_empty())
                .collect::<Vec<_>>()
                .join("\u{1f}"),
        );
        put_str(
            &mut rec,
            &stats
                .iter()
                .map(|(k, v)| format!("{k}\u{1f}{v}"))
                .collect::<Vec<_>>()
                .join("\u{1e}"),
        );
        o.kanji.push((c as u32, rec));
    }
    Ok(o)
}

/// A `pitch` entry's (reading, downstep positions): `{reading, pitches:
/// [{position, nasal, devoice, tags}]}`, where a position is the mora after
/// which the pitch falls (0: it never falls, 平板) or a pattern of H and L
/// (`LHHL` → 3).
pub fn parse_pitch(data: &str) -> Option<(String, Vec<u8>)> {
    #[derive(Deserialize)]
    struct Pitch<'a> {
        #[serde(borrow)]
        reading: Cow<'a, str>,
        #[serde(default)]
        pitches: Vec<Accent<'a>>,
    }
    #[derive(Deserialize)]
    struct Accent<'a> {
        #[serde(borrow)]
        position: Position<'a>,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Position<'a> {
        Num(i64),
        #[serde(borrow)]
        Pattern(Cow<'a, str>),
    }
    let v: Pitch = serde_json::from_str(data).ok()?;
    let mut out: Vec<u8> = Vec::new();
    for a in &v.pitches {
        let p = match &a.position {
            Position::Num(n) => u8::try_from(*n).ok()?,
            Position::Pattern(s) => {
                let hl: Vec<char> = s.chars().map(|c| c.to_ascii_uppercase()).collect();
                if hl.is_empty() || hl.iter().any(|c| !matches!(c, 'H' | 'L')) {
                    continue;
                }
                match hl.windows(2).position(|w| w == ['H', 'L']) {
                    Some(i) => u8::try_from(i + 1).ok()?,
                    None => 0,
                }
            }
        };
        if !out.contains(&p) {
            out.push(p);
        }
    }
    (!out.is_empty()).then(|| (v.reading.into_owned(), out))
}

/// An `ipa` entry's (reading, transcriptions joined by spaces).
pub fn parse_ipa(data: &str) -> Option<(String, String)> {
    #[derive(Deserialize)]
    struct Ipa<'a> {
        #[serde(borrow, default)]
        reading: Cow<'a, str>,
        #[serde(default)]
        transcriptions: Vec<Transcription<'a>>,
    }
    #[derive(Deserialize)]
    struct Transcription<'a> {
        #[serde(borrow)]
        ipa: Cow<'a, str>,
    }
    let v: Ipa = serde_json::from_str(data).ok()?;
    let joined = v
        .transcriptions
        .iter()
        .map(|t| t.ipa.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!joined.is_empty()).then(|| (v.reading.into_owned(), joined))
}

/// The zstd dictionary: trained on up to 2 MB of glossaries spread through
/// the first term bank, as hoshidicts does. Empty when there is too little to
/// learn from (the glossaries are then compressed without one).
fn train(name: &str, b: &Bank) -> Result<Vec<u8>, String> {
    const MAX: usize = 2 << 20;
    let rows: Vec<TermRow> = b.rows(name)?;
    let total: usize = rows.iter().map(|r| r.gloss.get().len()).sum();
    let step = (total / MAX).max(1);
    let mut samples: Vec<&[u8]> = Vec::new();
    let mut size = 0;
    for r in rows.iter().step_by(step) {
        if size >= MAX {
            break;
        }
        samples.push(r.gloss.get().as_bytes());
        size += r.gloss.get().len();
    }
    if samples.len() < 8 {
        return Ok(Vec::new());
    }
    Ok(train_fast_cover(&samples, threads()).unwrap_or_default())
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .saturating_sub(1)
        .max(1)
}

/// zstd's fastCover training with hoshidicts' parameters (d = 8, 4 steps),
/// on `threads` threads: about 4 times faster than `zstd::dict::from_samples`
/// (single-threaded) on these glossaries. The steps run side by side: a fixed
/// k (1024) was no faster on a Pixel 8 Pro (about 0.3 s a dictionary either
/// way) and made stores 0.4% bigger (2026-12-15).
fn train_fast_cover(samples: &[&[u8]], threads: usize) -> Option<Vec<u8>> {
    let mut flat = Vec::with_capacity(samples.iter().map(|s| s.len()).sum());
    let sizes: Vec<usize> = samples
        .iter()
        .map(|s| {
            flat.extend_from_slice(s);
            s.len()
        })
        .collect();
    let mut dict = vec![0u8; 110 * 1024];
    // Safety: zeroed is a valid "use the defaults" parameter block.
    let mut p: zstd_sys::ZDICT_fastCover_params_t = unsafe { std::mem::zeroed() };
    p.d = 8;
    p.steps = 4;
    p.splitPoint = 1.0;
    p.nbThreads = threads as u32;
    // Safety: the buffers and their sizes are as given; zstd writes at most
    // `dict.len()` bytes and returns the size or an error code.
    let n = unsafe {
        zstd_sys::ZDICT_optimizeTrainFromBuffer_fastCover(
            dict.as_mut_ptr().cast(),
            dict.len(),
            flat.as_ptr().cast(),
            sizes.as_ptr(),
            sizes.len() as u32,
            &mut p,
        )
    };
    if unsafe { zstd_sys::ZDICT_isError(n) } != 0 {
        return None;
    }
    dict.truncate(n);
    Some(dict)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Import `zip_path` into the folder `out` (made empty first). On success the
/// folder holds every file and [`Meta`] is returned; on failure or `cancel`
/// what was written is left for the caller to delete.
pub fn import(
    zip_path: &Path,
    out: &Path,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Meta, String> {
    let label = zip_path.display().to_string();
    let file = std::fs::File::open(zip_path).map_err(|e| format!("{label}: {e}"))?;
    let file_meta = file.metadata().map_err(|e| e.to_string())?;
    // Safety: the zip is only read; a zip changed by another program while it
    // is imported gives a failed import, not undefined behaviour in practice
    // (the same risk as reading it).
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| format!("{label}: {e}"))?;
    import_bytes_sized(
        &map[..],
        &label,
        Some(file_meta.len()),
        out,
        progress,
        cancel,
    )
}

/// Import a Yomitan dictionary zip from a byte slice (typically a memory-mapped
/// open file) into the folder `out` (made empty first).
pub fn import_bytes(
    zip_bytes: &[u8],
    label: &str,
    out: &Path,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Meta, String> {
    import_bytes_sized(
        zip_bytes,
        label,
        Some(zip_bytes.len() as u64),
        out,
        progress,
        cancel,
    )
}

fn import_bytes_sized(
    zip_bytes: &[u8],
    label: &str,
    zip_size: Option<u64>,
    out: &Path,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Meta, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("{label}: not a zip ({e})"))?;

    let mut index_text = String::new();
    z.by_name("index.json")
        .map_err(|_| "the zip has no index.json: not a Yomitan dictionary".to_string())?
        .read_to_string(&mut index_text)
        .map_err(|e| format!("index.json: {e}"))?;
    let index = Index::parse(&index_text)?;
    if index.format < 2 {
        return Err(format!(
            "{}: Yomitan dictionary format {} is not supported (only 2 and 3)",
            index.title, index.format
        ));
    }
    let mut styles = String::new();
    if let Ok(mut f) = z.by_name("styles.css") {
        let _ = f.read_to_string(&mut styles);
    }

    let mut banks: Vec<(usize, Kind)> = Vec::new();
    let mut media = Vec::new();
    let mut total_size = 0u64;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
        let name = f.name().unwrap_or_default().to_string();
        total_size += f.size();
        if name.ends_with('/') {
            continue;
        }
        let base = name.rsplit('/').next().unwrap_or(&name);
        if base.starts_with("term_bank_") && base.ends_with(".json") {
            banks.push((i, Kind::Term));
        } else if base.starts_with("term_meta_bank_") && base.ends_with(".json") {
            banks.push((i, Kind::Meta));
        } else if base.starts_with("kanji_bank_") && base.ends_with(".json") {
            banks.push((i, Kind::Kanji));
        } else if (base.starts_with("tag_bank_") || base.starts_with("kanji_meta_bank_"))
            && base.ends_with(".json")
        {
            // Unused Yomitan banks (not media).
        } else if name != "index.json" && name != "styles.css" {
            media.push(i);
        }
    }
    if total_size > MAX_TOTAL {
        return Err(format!(
            "{}: {} GB unzipped, more than a dictionary can be",
            index.title,
            total_size >> 30
        ));
    }
    build(
        Dictionary {
            index: &index,
            styles,
            source: Source::Zip(z),
            banks,
            media,
            zip_size,
        },
        out,
        progress,
        cancel,
    )
}

struct Dictionary<'a> {
    index: &'a Index,
    styles: String,
    source: Source<'a>,
    banks: Vec<(usize, Kind)>,
    media: Vec<usize>,
    zip_size: Option<u64>,
}

fn build(
    dict: Dictionary,
    out: &Path,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Meta, String> {
    let Dictionary {
        index,
        styles,
        mut source,
        banks,
        media,
        zip_size,
    } = dict;
    if banks.is_empty() {
        return Err(format!("{}: no term or frequency banks", index.title));
    }
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    progress.total.store(banks.len(), Relaxed);
    progress.done.store(0, Relaxed);

    let timing = std::env::var_os("HANSTAT_DICT_TIMING").is_some();
    let t0 = std::time::Instant::now();
    let declared_lang = index.source_language.as_deref().and_then(Lang::from_code);
    let has_kanji_bank = banks.iter().any(|b| matches!(b.1, Kind::Kanji));
    let mut pre_lang: Option<Lang> = declared_lang;

    let zdict = match banks.iter().find(|b| matches!(b.1, Kind::Term)) {
        Some(&(i, _)) => {
            let (name, b) = source.bank(i)?;
            if pre_lang.is_none() {
                pre_lang = Some(sample_lang_from_term_bank(
                    &index.title,
                    &name,
                    &b,
                    has_kanji_bank,
                ));
            }
            train(&name, &b)?
        }
        None => {
            if pre_lang.is_none() {
                if let Some(&(i, _)) = banks.iter().find(|b| matches!(b.1, Kind::Meta)) {
                    let (name, b) = source.bank(i)?;
                    pre_lang = Some(sample_lang_from_meta_bank(
                        &index.title,
                        &name,
                        &b,
                        has_kanji_bank,
                    ));
                } else {
                    pre_lang = Some(super::lang_detect::guess_lang_from_entries(
                        &index.title,
                        std::iter::empty(),
                        has_kanji_bank,
                    ));
                }
            }
            Vec::new()
        }
    };
    write(&out.join(format::ZDICT), &zdict)?;
    let t_train = t0.elapsed();

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads())
        .thread_name(|i| format!("dict-import-{i}"))
        .build()
        .map_err(|e| e.to_string())?;
    let claims = Claims::new();
    let open = |p: &str| std::fs::File::create(out.join(p)).map_err(|e| format!("{p}: {e}"));
    let mut gloss_file = std::io::BufWriter::with_capacity(1 << 20, open(format::GLOSS)?);
    let mut terms_file = std::io::BufWriter::with_capacity(1 << 20, open(format::TERMS)?);
    let mut freq_file = std::io::BufWriter::with_capacity(1 << 20, open(format::FREQ)?);
    let mut keys: Vec<(u64, u64)> = Vec::new();
    let mut freq_keys: Vec<(u64, u64)> = Vec::new();
    let mut slots: Vec<(u64, u32)> = Vec::new();
    let (mut g_off, mut t_off, mut f_off) = (0u64, 0u64, 0u64);
    let mut meta = Meta {
        version: format::VERSION,
        title: index.title.clone(),
        revision: index.revision.clone(),
        author: index.author.clone(),
        attribution: index.attribution.clone(),
        description: index.description.clone(),
        frequency_mode: index.frequency_mode.clone(),
        format: index.format,
        styles,
        update: index.update.clone(),
        source_language: index.source_language.clone(),
        target_language: index.target_language.clone(),
        ..Default::default()
    };
    let lang = pre_lang;
    meta.by_reading = lang == Some(Lang::Ja);
    meta.latin_keys = lang.is_some_and(Lang::is_latin);
    let stop = AtomicBool::new(false);
    let (send, recv) = std::sync::mpsc::sync_channel::<Result<BankOut, String>>(32);
    let mut failed: Option<String> = None;
    let mut n_pron = 0u64;
    let mut n_pitch = 0u64;
    let mut kanji: Vec<(u32, Vec<u8>)> = Vec::new();
    std::thread::scope(|s| {
        let (source, zdict, claims, stop) = (source.clone(), &zdict, &claims, &stop);
        let pool = &pool;
        s.spawn(move || {
            pool.install(|| {
                banks.par_iter().for_each_init(
                    || {
                        (
                            source.clone(),
                            zstd::bulk::Compressor::with_dictionary(3, zdict).expect("zstd"),
                        )
                    },
                    |(source, c), (i, kind)| {
                        if stop.load(Relaxed) || cancel.load(Relaxed) {
                            return;
                        }
                        let r = source.bank(*i).and_then(|(name, b)| match kind {
                            Kind::Term => term_bank(&name, &b, c, claims, lang),
                            Kind::Meta => meta_bank(&name, &b),
                            Kind::Kanji => kanji_bank(&name, &b),
                        });
                        let _ = send.send(r);
                    },
                );
            });
        });
        let io = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
        for r in recv {
            if cancel.load(Relaxed) {
                failed.get_or_insert_with(|| "cancelled".into());
                stop.store(true, Relaxed);
                continue;
            }
            let b = match r {
                Ok(b) => b,
                Err(e) => {
                    failed.get_or_insert(e);
                    stop.store(true, Relaxed);
                    continue;
                }
            };
            if failed.is_some() {
                continue;
            }
            let res = (|| {
                io(gloss_file.write_all(&b.gloss))?;
                io(terms_file.write_all(&b.terms))?;
                io(freq_file.write_all(&b.freq))
            })();
            if let Err(e) = res {
                failed.get_or_insert(e);
                stop.store(true, Relaxed);
                continue;
            }
            for &(slot, at, len) in &b.slots {
                let slot = slot as usize;
                if slots.len() <= slot {
                    slots.resize(slot + 1, (0, 0));
                }
                slots[slot] = (g_off + at as u64, len);
            }
            keys.extend(b.keys.iter().map(|&(h, o)| (h, o + t_off)));
            freq_keys.extend(b.freq_keys.iter().map(|&(h, o)| (h, o + f_off)));
            g_off += b.gloss.len() as u64;
            t_off += b.terms.len() as u64;
            f_off += b.freq.len() as u64;
            meta.terms += b.n_terms;
            meta.freqs += b.n_freq;
            n_pron += b.n_pron;
            n_pitch += b.n_pitch;
            kanji.extend(b.kanji);
            meta.max_len = meta.max_len.max(b.max_len);
            progress.done.fetch_add(1, Relaxed);
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    // A list of pronunciations only (mixed lists keep their frequencies).
    meta.pron = n_pron > 0 && n_pron == meta.freqs;
    meta.pitch = n_pitch > 0 && n_pitch == meta.freqs;
    if !kanji.is_empty() {
        // One entry per character (a later bank's repeat is dropped).
        kanji.sort_by_key(|k| k.0);
        kanji.dedup_by_key(|k| k.0);
        let mut bin = Vec::new();
        let mut idx = Vec::with_capacity(kanji.len() * 8);
        for (c, rec) in &kanji {
            idx.extend_from_slice(&c.to_le_bytes());
            idx.extend_from_slice(&(bin.len() as u32).to_le_bytes());
            bin.extend_from_slice(rec);
        }
        write(&out.join(format::KANJI), &bin)?;
        write(&out.join(format::KANJI_IDX), &idx)?;
        meta.kanji = kanji.len() as u64;
    }
    for f in [&mut gloss_file, &mut terms_file, &mut freq_file] {
        f.flush().map_err(|e| e.to_string())?;
    }
    drop((gloss_file, terms_file, freq_file));
    meta.glossaries = slots.len() as u64;
    let t_banks = t0.elapsed();

    // Indexes.
    pool.install(|| {
        rayon::join(
            || keys.par_sort_unstable(),
            || freq_keys.par_sort_unstable(),
        )
    });
    for (name, k) in [(format::KEYS, &keys), (format::FREQ_IDX, &freq_keys)] {
        let mut w = std::io::BufWriter::with_capacity(1 << 20, open(name)?);
        for (h, o) in k {
            let mut rec = [0u8; 16];
            rec[..8].copy_from_slice(&h.to_le_bytes());
            rec[8..].copy_from_slice(&o.to_le_bytes());
            w.write_all(&rec).map_err(|e| format!("{name}: {e}"))?;
        }
        w.flush().map_err(|e| format!("{name}: {e}"))?;
    }
    let mut bloom = Bloom::with_keys(keys.len());
    let mut last = None;
    for (h, _) in &keys {
        if last != Some(*h) {
            bloom.insert(*h);
            last = Some(*h);
        }
    }
    write(&out.join(format::BLOOM), &bloom.to_bytes())?;
    if !freq_keys.is_empty() {
        let mut freq_bloom = Bloom::with_keys(freq_keys.len());
        let mut last = None;
        for (h, _) in &freq_keys {
            if last != Some(*h) {
                freq_bloom.insert(*h);
                last = Some(*h);
            }
        }
        write(&out.join(format::FREQ_BLOOM), &freq_bloom.to_bytes())?;
    }
    {
        let mut w = std::io::BufWriter::with_capacity(1 << 20, open(format::GLOSS_IDX)?);
        for (off, len) in &slots {
            let mut rec = [0u8; format::SLOT_BYTES];
            rec[..8].copy_from_slice(&off.to_le_bytes());
            rec[8..].copy_from_slice(&len.to_le_bytes());
            w.write_all(&rec)
                .map_err(|e| format!("{}: {e}", format::GLOSS_IDX))?;
        }
        w.flush()
            .map_err(|e| format!("{}: {e}", format::GLOSS_IDX))?;
    }
    drop((keys, freq_keys, slots));

    if meta.declared_lang().is_none() {
        let detected = super::store::guess_lang_at_dir(out, &meta);
        meta.detected_lang = Some(detected);
        // If bank-1 pre-detection differed from the full-dict unbiased sample
        // in a way that affects keys (e.g. bank 1 looked non-Latin/non-Ja),
        // rebuild keys.idx/keys.bloom before finalizing meta.json.
        if meta.terms > 0
            && ((detected == Lang::Ja && !meta.by_reading)
                || (detected.is_latin() && !meta.latin_keys))
        {
            rebuild_term_index(out, &mut meta, detected)?;
        }
    }

    let t_index = t0.elapsed();
    // Media.
    if !media.is_empty() {
        let mut bin = std::io::BufWriter::new(open(format::MEDIA)?);
        let mut idx: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let mut off = 0u64;
        let mut b = Vec::new();
        for i in media {
            if cancel.load(Relaxed) {
                return Err("cancelled".into());
            }
            let Some(name) = source.media(i, &mut b)? else {
                continue;
            };
            bin.write_all(&b).map_err(|e| e.to_string())?;
            idx.insert(name, (off, b.len() as u64));
            off += b.len() as u64;
        }
        bin.flush().map_err(|e| e.to_string())?;
        meta.media = idx.len() as u64;
        write(
            &out.join(format::MEDIA_IDX),
            &serde_json::to_vec(&idx).unwrap(),
        )?;
    }

    if timing {
        eprintln!(
            "{}: train {:?}, banks {:?}, indexes {:?}, media and meta {:?}",
            meta.title,
            t_train,
            t_banks - t_train,
            t_index - t_banks,
            t0.elapsed() - t_index
        );
    }
    meta.source = zip_size.map(|size| SourceZip { size });
    meta.bytes = std::fs::read_dir(out)
        .map(|d| {
            d.filter_map(|e| e.ok()?.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0);
    format::write_atomic(
        &out.join(format::META),
        &serde_json::to_vec_pretty(&meta).unwrap(),
    )?;
    Ok(meta)
}

fn sample_lang_from_term_bank(title: &str, name: &str, b: &Bank, has_kanji_bank: bool) -> Lang {
    let Ok(rows) = b.rows::<TermRow>(name) else {
        return super::lang_detect::guess_lang_from_entries(
            title,
            std::iter::empty(),
            has_kanji_bank,
        );
    };
    let step = (rows.len() / super::lang_detect::SAMPLE_LIMIT).max(1);
    let samples = rows
        .iter()
        .step_by(step)
        .take(super::lang_detect::SAMPLE_LIMIT)
        .map(|r| (r.expr.as_ref(), r.reading.as_ref()));
    super::lang_detect::guess_lang_from_entries(title, samples, has_kanji_bank)
}

fn sample_lang_from_meta_bank(title: &str, name: &str, b: &Bank, has_kanji_bank: bool) -> Lang {
    let Ok(rows) = b.rows::<MetaRow>(name) else {
        return super::lang_detect::guess_lang_from_entries(
            title,
            std::iter::empty(),
            has_kanji_bank,
        );
    };
    let step = (rows.len() / super::lang_detect::SAMPLE_LIMIT).max(1);
    let samples: Vec<(String, String)> = rows
        .iter()
        .step_by(step)
        .take(super::lang_detect::SAMPLE_LIMIT)
        .map(|r| {
            let reading = match r.mode.as_ref() {
                "freq" => parse_freq(r.data.get()).map(|f| f.0).unwrap_or_default(),
                "ipa" => parse_ipa(r.data.get()).map(|f| f.0).unwrap_or_default(),
                "pitch" => parse_pitch(r.data.get()).map(|f| f.0).unwrap_or_default(),
                _ => String::new(),
            };
            (r.expr.to_string(), reading)
        })
        .collect();
    super::lang_detect::guess_lang_from_entries(
        title,
        samples.iter().map(|(e, r)| (e.as_str(), r.as_str())),
        has_kanji_bank,
    )
}

/// Rebuild `keys.idx` and `keys.bloom` from `terms.bin` for `lang` (adding
/// Japanese reading keys or Latin apostrophe-normalized & case-folded keys)
/// without needing the original `.zip`. Callers must drop any memory maps of
/// `dir` first on Windows.
pub fn rebuild_term_index(dir: &Path, meta: &mut Meta, lang: Lang) -> Result<(), String> {
    let terms_path = dir.join(format::TERMS);
    let terms = std::fs::read(&terms_path).map_err(|e| format!("{}: {e}", terms_path.display()))?;
    if terms.is_empty() {
        return Ok(());
    }
    let japanese = lang == Lang::Ja;
    let latin = lang.is_latin();
    let mut keys: Vec<(u64, u64)> = Vec::with_capacity(meta.terms.min(1 << 22) as usize);
    let mut max_len = 0u32;
    let mut p = 0usize;
    while p < terms.len() {
        let at = p as u64;
        let Some(expr) = format::get_str(&terms, &mut p) else {
            break;
        };
        let Some(reading) = format::get_str(&terms, &mut p) else {
            break;
        };
        let Some(_def_tags) = format::get_str(&terms, &mut p) else {
            break;
        };
        let Some(_rules) = format::get_str(&terms, &mut p) else {
            break;
        };
        let Some(_term_tags) = format::get_str(&terms, &mut p) else {
            break;
        };
        if p + 16 > terms.len() {
            break;
        }
        p += 16;

        keys.push((xxh64::key(expr), at));
        max_len = max_len.max(expr.chars().count() as u32);
        if japanese && !reading.is_empty() && reading != expr {
            keys.push((xxh64::key(reading), at));
            max_len = max_len.max(reading.chars().count() as u32);
        }
        if latin {
            let norm = hanstat_reading_core::eu_morph::normalize_apostrophes(expr);
            if norm != expr {
                keys.push((xxh64::key(&norm), at));
            }
            let lower = norm.to_lowercase();
            if lower != norm && lower != expr {
                keys.push((xxh64::key(&lower), at));
            }
        }
    }
    keys.sort_unstable();

    let keys_path = dir.join(format::KEYS);
    let keys_tmp = keys_path.with_extension("tmp");
    {
        let f =
            std::fs::File::create(&keys_tmp).map_err(|e| format!("{}: {e}", keys_tmp.display()))?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        for (h, o) in &keys {
            let mut rec = [0u8; 16];
            rec[..8].copy_from_slice(&h.to_le_bytes());
            rec[8..].copy_from_slice(&o.to_le_bytes());
            w.write_all(&rec)
                .map_err(|e| format!("{}: {e}", keys_tmp.display()))?;
        }
        w.flush()
            .map_err(|e| format!("{}: {e}", keys_tmp.display()))?;
    }
    std::fs::rename(&keys_tmp, &keys_path).map_err(|e| format!("{}: {e}", keys_path.display()))?;

    let mut bloom = Bloom::with_keys(keys.len());
    let mut last = None;
    for (h, _) in &keys {
        if last != Some(*h) {
            bloom.insert(*h);
            last = Some(*h);
        }
    }
    format::write_atomic(&dir.join(format::BLOOM), &bloom.to_bytes())?;

    meta.by_reading = japanese;
    meta.latin_keys = latin;
    meta.max_len = max_len;
    meta.bytes = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok()?.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(meta.bytes);
    format::write_atomic(
        &dir.join(format::META),
        &serde_json::to_vec_pretty(meta).unwrap(),
    )?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn frequency_shapes() {
        assert_eq!(parse_freq("5"), Some((String::new(), 5, "5".into())));
        assert_eq!(parse_freq("\"12\""), Some((String::new(), 12, "12".into())));
        assert_eq!(
            parse_freq(r#"{"value":194,"displayValue":"194"}"#),
            Some((String::new(), 194, "194".into()))
        );
        assert_eq!(
            parse_freq(r#"{"value":7}"#),
            Some((String::new(), 7, "7".into()))
        );
        assert_eq!(
            parse_freq(r#"{"reading":"háng","frequency":300}"#),
            Some(("háng".into(), 300, "300".into()))
        );
        assert_eq!(
            parse_freq(r#"{"reading":"xíng","frequency":{"value":12,"displayValue":"12★"}}"#),
            Some(("xíng".into(), 12, "12★".into()))
        );
        assert_eq!(
            parse_freq(r#"{"frequency":{"value":42,"displayValue":"42"}}"#),
            Some((String::new(), 42, "42".into()))
        );
        assert_eq!(
            parse_freq(r##""#1,234""##),
            Some((String::new(), 1234, "#1,234".into()))
        );
        assert_eq!(
            parse_freq(r#""42㋕""#),
            Some((String::new(), 42, "42㋕".into()))
        );
        assert_eq!(
            parse_freq(r#"{"value":7,"displayValue":""}"#),
            Some((String::new(), 7, "7".into()))
        );
        assert_eq!(parse_freq(r#"{"oops":1}"#), None);
        assert_eq!(parse_freq("\"many\""), None);
    }

    #[test]
    fn index_fields_and_update_urls() {
        let i = Index::parse(
            r#"{"title":"T","revision":"2026.11.16.3","format":3,"isUpdatable":true,
                "indexUrl":"https://example.org/i.json","downloadUrl":"https://example.org/d.zip"}"#,
        )
        .unwrap();
        assert_eq!(i.title, "T");
        assert_eq!(i.revision, "2026.11.16.3");
        assert!(i.update.is_some());
        // Not updatable, or URLs not valid: imported, without updates.
        for j in [
            r#"{"title":"T","revision":"1","isUpdatable":false}"#,
            r#"{"title":"T","revision":"1","isUpdatable":true,"indexUrl":"ftp://x","downloadUrl":"https://x.org/d"}"#,
            r#"{"title":"T","revision":1}"#,
        ] {
            assert_eq!(Index::parse(j).unwrap().update, None, "{j}");
        }
        assert!(Index::parse(r#"{"revision":"1"}"#).is_err());
        assert!(Index::parse(r#"{"title":"T"}"#).is_err());
    }

    pub(crate) use crate::testing::{make_zip, temp_dir};

    #[test]
    fn refuses_what_is_not_a_dictionary() {
        let d = temp_dir("refuse");
        let p = Progress::default();
        let no = AtomicBool::new(false);
        let z = d.join("x.zip");
        make_zip(&z, &[("readme.txt", b"hi")]);
        assert!(
            import(&z, &d.join("out"), &p, &no)
                .unwrap_err()
                .contains("index.json")
        );
        make_zip(
            &z,
            &[("index.json", br#"{"title":"T","revision":"1","format":3}"#)],
        );
        assert!(
            import(&z, &d.join("out"), &p, &no)
                .unwrap_err()
                .contains("no term")
        );
        make_zip(
            &z,
            &[
                ("index.json", br#"{"title":"T","revision":"1","format":3}"#),
                ("term_bank_1.json", b"[[1,2"),
            ],
        );
        assert!(
            import(&z, &d.join("out"), &p, &no)
                .unwrap_err()
                .contains("term_bank_1.json")
        );
        std::fs::remove_dir_all(&d).ok();
    }

    /// The real KRDICT KO-EN and Korean pronunciation zips, from the folder
    /// in `HANSTAT_KO_DICTS` (skipped without it): Korean, the term rules
    /// kept, the IPA dictionary read as pronunciations.
    #[test]
    fn real_korean_dictionaries() {
        let Some(dir) = std::env::var_os("HANSTAT_KO_DICTS").map(std::path::PathBuf::from) else {
            return;
        };
        let find = |prefix: &str| {
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".zip"))
                })
                .unwrap_or_else(|| panic!("no {prefix}*.zip in {}", dir.display()))
        };
        let d = temp_dir("ko-real");
        let p = Progress::default();
        let no = AtomicBool::new(false);
        let key = crate::xxh64::key;

        let en = import(&find("KO-EN"), &d.join("en"), &p, &no).unwrap();
        assert!(en.is_korean() && !en.pron && en.terms > 90_000, "{en:?}");
        let s = crate::store::Store::open(&d.join("en")).unwrap();
        let mut refs = Vec::new();
        s.terms("먹다", key("먹다"), &mut refs);
        let rules: Vec<_> = refs
            .iter()
            .filter_map(|&r| s.record(r))
            .map(|r| r.rules.to_string())
            .collect();
        assert!(
            rules
                .iter()
                .any(|r| crate::ko::term_flags(r) & crate::ko::class::V != 0),
            "{rules:?}"
        );
        refs.clear();
        s.terms("나", key("나"), &mut refs);
        assert!(
            refs.iter()
                .filter_map(|&r| s.record(r))
                .any(|r| r.rules.split_whitespace().any(|x| x == "pn"))
        );

        let ipa = import(&find("IPA"), &d.join("ipa"), &p, &no).unwrap();
        assert!(
            ipa.is_korean() && ipa.pron && ipa.has_pron() && !ipa.has_freq(),
            "{ipa:?}"
        );
        let s = crate::store::Store::open(&d.join("ipa")).unwrap();
        let f = s.freq("국물", key("국물"));
        assert!(f.iter().any(|f| f.display.contains("궁물")), "{f:?}");
        std::fs::remove_dir_all(&d).ok();
    }
}

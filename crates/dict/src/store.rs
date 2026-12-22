//! An imported dictionary opened for lookups: its indexes and records mapped,
//! its Bloom filter in memory.

use super::bloom::Bloom;
use super::format::{self, Bytes, Meta, TermRecord, get_str, lower_bound, u32_at, u64_at};
use hanstat_reading_core::lang::Lang;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub struct Store {
    pub dir: PathBuf,
    pub meta: Meta,
    /// The language it serves: by its `sourceLanguage`, or, for one that
    /// names none (or was imported before it was kept), Korean for a Hangul
    /// headword, Japanese for a kana reading, else Chinese. A dictionary
    /// serves only lookups of its own language.
    pub lang: Lang,
    bloom: Option<Bloom>,
    freq_bloom: Option<Bloom>,
    keys: Bytes,
    terms: Bytes,
    gloss_idx: Bytes,
    gloss: Bytes,
    freq_idx: Bytes,
    freq: Bytes,
    dec: zstd::bulk::Decompressor<'static>,
    /// `kanji.idx` and `kanji.bin`, read on the first kanji lookup.
    kanji: OnceLock<Option<(Vec<u8>, Vec<u8>)>>,
}

/// A kanji dictionary's entry for one character (`kanji_bank`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KanjiEntry {
    pub onyomi: Vec<String>,
    pub kunyomi: Vec<String>,
    pub tags: Vec<String>,
    pub meanings: Vec<String>,
    /// `strokes`, `grade`, `jlpt`, `freq` and the dictionary's other stats.
    pub stats: Vec<(String, String)>,
}

/// A term found by headword: where its record is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TermRef {
    pub offset: u64,
}

/// A frequency: the reading it is limited to ("" for any), its value (a
/// rank, for rank-based lists) and how to show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Freq {
    pub reading: String,
    pub value: i32,
    pub display: String,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store, String> {
        let meta: Meta = std::fs::read(dir.join(format::META))
            .map_err(|e| format!("{}: {e}", dir.display()))
            .and_then(|b| {
                serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", dir.display()))
            })?;
        if meta.version != format::VERSION {
            return Err(format!(
                "{}: made by another version of 夜读 (format {}, this one reads {})",
                meta.title,
                meta.version,
                format::VERSION
            ));
        }
        let zdict = std::fs::read(dir.join(format::ZDICT)).unwrap_or_default();
        let bloom = std::fs::read(dir.join(format::BLOOM))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        let freq_bloom = std::fs::read(dir.join(format::FREQ_BLOOM))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        let dec = zstd::bulk::Decompressor::with_dictionary(&zdict).map_err(|e| e.to_string())?;
        let mut s = Store {
            dir: dir.to_path_buf(),
            bloom,
            freq_bloom,
            keys: Bytes::map(&dir.join(format::KEYS))?,
            terms: Bytes::map(&dir.join(format::TERMS))?,
            gloss_idx: Bytes::map(&dir.join(format::GLOSS_IDX))?,
            gloss: Bytes::map(&dir.join(format::GLOSS))?,
            freq_idx: Bytes::map(&dir.join(format::FREQ_IDX))?,
            freq: Bytes::map(&dir.join(format::FREQ))?,
            dec,
            kanji: OnceLock::new(),
            lang: Lang::Zh,
            meta,
        };
        s.lang = s
            .meta
            .declared_lang()
            .or(s.meta.detected_lang)
            .unwrap_or_else(|| s.guess_lang());
        Ok(s)
    }

    /// The language of a dictionary that names none: sample up to
    /// [`super::lang_detect::SAMPLE_LIMIT`] entries from its terms or frequencies
    /// (indexes are hash-sorted, so the first `N` entries are an unbiased sample
    /// across the whole dictionary) and combine script, Latin vocabulary, and
    /// title heuristics.
    fn guess_lang(&self) -> Lang {
        guess_lang_from_mapped(
            &self.meta,
            &self.keys,
            &self.terms,
            &self.freq_idx,
            &self.freq,
        )
    }

    /// The dictionary's entry for the kanji `c`, if it has kanji entries.
    pub fn kanji(&self, c: char) -> Option<KanjiEntry> {
        if self.meta.kanji == 0 {
            return None;
        }
        let (idx, bin) = self
            .kanji
            .get_or_init(|| {
                let idx = std::fs::read(self.dir.join(format::KANJI_IDX)).ok()?;
                let bin = std::fs::read(self.dir.join(format::KANJI)).ok()?;
                Some((idx, bin))
            })
            .as_ref()?;
        let n = idx.len() / 8;
        let want = c as u32;
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let k = u32_at(idx, mid * 8)?;
            if k < want {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo >= n || u32_at(idx, lo * 8)? != want {
            return None;
        }
        let mut p = u32_at(idx, lo * 8 + 4)? as usize;
        let words = |s: &str| -> Vec<String> { s.split_whitespace().map(str::to_owned).collect() };
        let on = words(get_str(bin, &mut p)?);
        let kun = words(get_str(bin, &mut p)?);
        let tags = words(get_str(bin, &mut p)?);
        let meanings = get_str(bin, &mut p)?
            .split('\u{1f}')
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect();
        let stats = get_str(bin, &mut p)?
            .split('\u{1e}')
            .filter_map(|kv| kv.split_once('\u{1f}'))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        Some(KanjiEntry {
            onyomi: on,
            kunyomi: kun,
            tags,
            meanings,
            stats,
        })
    }

    /// Whether the dictionary may have this headword (by its key): `false`
    /// is certain and costs no file access.
    pub fn may_have(&self, key: u64) -> bool {
        self.bloom.as_ref().is_none_or(|b| b.may_contain(key))
    }

    /// Terms whose headword is `expr` (`key` its hash), in file order.
    pub fn terms(&self, expr: &str, key: u64, out: &mut Vec<TermRef>) {
        if !self.may_have(key) {
            return;
        }
        let n = self.keys.len() / 16;
        let mut i = lower_bound(&self.keys, key);
        while i < n && u64_at(&self.keys, i * 16) == Some(key) {
            let at = u64_at(&self.keys, i * 16 + 8).unwrap_or(u64::MAX);
            i += 1;
            let Some(r) = TermRecord::read(&self.terms, at as usize) else {
                continue;
            };
            if r.expr == expr {
                out.push(TermRef { offset: at });
            }
        }
    }

    /// Terms whose headword or, in a dictionary indexed by reading
    /// ([`super::format::Meta::by_reading`]), reading is `text` (`key` its
    /// hash), in file order; `true` with those found by reading.
    pub fn terms_or_reading(&self, text: &str, key: u64, out: &mut Vec<(TermRef, bool)>) {
        if !self.may_have(key) {
            return;
        }
        let n = self.keys.len() / 16;
        let mut i = lower_bound(&self.keys, key);
        while i < n && u64_at(&self.keys, i * 16) == Some(key) {
            let at = u64_at(&self.keys, i * 16 + 8).unwrap_or(u64::MAX);
            i += 1;
            let Some(r) = TermRecord::read(&self.terms, at as usize) else {
                continue;
            };
            if r.expr == text {
                out.push((TermRef { offset: at }, false));
            } else if self.meta.by_reading && r.reading == text {
                out.push((TermRef { offset: at }, true));
            }
        }
    }

    /// Latin-script lookup matching exact headwords (`false`) as well as
    /// apostrophe-normalized / case-folded headwords (`true`).
    pub fn terms_latin(&self, text: &str, key: u64, out: &mut Vec<(TermRef, bool)>) {
        if !self.may_have(key) {
            return;
        }
        let text_norm = hanstat_reading_core::eu_morph::normalize_apostrophes(text);
        let text_lower = text_norm.to_lowercase();
        let n = self.keys.len() / 16;
        let mut i = lower_bound(&self.keys, key);
        while i < n && u64_at(&self.keys, i * 16) == Some(key) {
            let at = u64_at(&self.keys, i * 16 + 8).unwrap_or(u64::MAX);
            i += 1;
            let Some(r) = TermRecord::read(&self.terms, at as usize) else {
                continue;
            };
            if r.expr == text
                || hanstat_reading_core::eu_morph::normalize_apostrophes(r.expr) == text_norm
            {
                out.push((TermRef { offset: at }, false));
            } else if hanstat_reading_core::eu_morph::normalize_apostrophes(r.expr).to_lowercase()
                == text_lower
            {
                out.push((TermRef { offset: at }, true));
            }
        }
    }

    /// Fast Bloom + index existence test for Latin headwords (exact or case-folded),
    /// without decompressing any glossary.
    pub fn has_latin_term(&self, text: &str) -> bool {
        self.has_latin_matching(text, false)
    }

    /// Like [`Store::has_latin_term`], skipping Wiktionary/Kaikki `"non-lemma"`
    /// inflected-form redirects so separable-verb and compound checks only match
    /// real dictionary headwords (e.g. `ausmachen`, not inflected `ausmachten`).
    pub fn has_latin_lemma(&self, text: &str) -> bool {
        self.has_latin_matching(text, true)
    }

    fn has_latin_matching(&self, text: &str, lemma_only: bool) -> bool {
        let norm = hanstat_reading_core::eu_morph::normalize_apostrophes(text);
        let lower = norm.to_lowercase();
        let check = |q: &str| -> bool {
            let key = super::xxh64::key(q);
            if !self.may_have(key) {
                return false;
            }
            let n = self.keys.len() / 16;
            let mut i = lower_bound(&self.keys, key);
            while i < n && u64_at(&self.keys, i * 16) == Some(key) {
                let at = u64_at(&self.keys, i * 16 + 8).unwrap_or(u64::MAX);
                i += 1;
                if let Some(r) = TermRecord::read(&self.terms, at as usize)
                    && (r.expr == q
                        || hanstat_reading_core::eu_morph::normalize_apostrophes(r.expr)
                            .to_lowercase()
                            == lower)
                {
                    if lemma_only && r.is_non_lemma() {
                        continue;
                    }
                    return true;
                }
            }
            false
        };
        check(&norm) || (lower != norm && check(&lower))
    }

    pub fn record(&self, t: TermRef) -> Option<TermRecord<'_>> {
        TermRecord::read(&self.terms, t.offset as usize)
    }

    /// A glossary's JSON (an array of definitions).
    pub fn glossary(&mut self, slot: u32) -> Result<String, String> {
        let i = slot as usize * format::SLOT_BYTES;
        let (off, len) = u64_at(&self.gloss_idx, i)
            .zip(u32_at(&self.gloss_idx, i + 8))
            .ok_or_else(|| format!("{}: no glossary {slot}", self.meta.title))?;
        let data = self
            .gloss
            .get(off as usize..off as usize + len as usize)
            .ok_or_else(|| format!("{}: glossary {slot} is cut short", self.meta.title))?;
        let b = self
            .dec
            .decompress(data, 64 << 20)
            .map_err(|e| format!("{}: glossary {slot}: {e}", self.meta.title))?;
        String::from_utf8(b).map_err(|e| e.to_string())
    }

    /// Every frequency as "value<TAB>word" lines, for a list of its own.
    pub fn ranks(&self) -> String {
        let f = &self.freq;
        let mut out = String::with_capacity(f.len() / 2);
        for i in 0..self.freq_idx.len() / 16 {
            let mut p = u64_at(&self.freq_idx, i * 16 + 8).unwrap_or(u64::MAX) as usize;
            if let (Some(word), Some(_)) = (get_str(f, &mut p), get_str(f, &mut p))
                && let Some(value) = u32_at(f, p)
                && !word.contains(['\t', '\n'])
            {
                out += &format!("{}\t{word}\n", value as i32)
            }
        }
        out
    }

    /// The frequencies of `expr` (`key` its hash).
    pub fn freq(&self, expr: &str, key: u64) -> Vec<Freq> {
        if self
            .freq_bloom
            .as_ref()
            .is_some_and(|b| !b.may_contain(key))
        {
            return Vec::new();
        }
        let n = self.freq_idx.len() / 16;
        let mut i = lower_bound(&self.freq_idx, key);
        let mut out = Vec::new();
        while i < n && u64_at(&self.freq_idx, i * 16) == Some(key) {
            let mut p = u64_at(&self.freq_idx, i * 16 + 8).unwrap_or(u64::MAX) as usize;
            i += 1;
            let f = &self.freq;
            let (Some(e), Some(reading)) = (get_str(f, &mut p), get_str(f, &mut p)) else {
                continue;
            };
            if e != expr {
                continue;
            }
            let Some(value) = u32_at(f, p) else { continue };
            p += 4;
            let display = get_str(f, &mut p).unwrap_or_default();
            out.push(Freq {
                reading: reading.to_owned(),
                value: value as i32,
                display: display.to_owned(),
            });
        }
        out
    }
}

type MediaIndex = Arc<BTreeMap<String, (u64, u64)>>;
type MediaCacheEntry = (u64, SystemTime, MediaIndex);

const MAX_MEDIA_CACHE: usize = 64;

fn media_index(dir: &Path) -> Option<MediaIndex> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, MediaCacheEntry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let idx_path = dir.join(format::MEDIA_IDX);
    let Ok(meta) = std::fs::metadata(&idx_path) else {
        cache.lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
        return None;
    };
    let len = meta.len();
    let modified = meta.modified().ok();
    if let Some(mtime) = modified {
        let map = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_len, cached_mtime, idx)) = map.get(dir)
            && *cached_len == len
            && *cached_mtime == mtime
        {
            return Some(Arc::clone(idx));
        }
    }
    let bytes = match std::fs::read(&idx_path) {
        Ok(b) => b,
        Err(_) => {
            cache.lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
            return None;
        }
    };
    let parsed: BTreeMap<String, (u64, u64)> = match serde_json::from_slice(&bytes) {
        Ok(m) => m,
        Err(_) => {
            cache.lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
            return None;
        }
    };
    let idx = Arc::new(parsed);
    if let Some(mtime) = modified {
        let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_MEDIA_CACHE
            && !map.contains_key(dir)
            && let Some(evict) = map.keys().next().cloned()
        {
            map.remove(&evict);
        }
        map.insert(dir.to_path_buf(), (len, mtime, Arc::clone(&idx)));
    }
    Some(idx)
}

/// A dictionary's image by its path in the zip, read from `media.bin` with
/// no file kept open (so a dictionary can always be deleted or replaced).
pub fn read_media(dir: &Path, path: &str) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let idx = media_index(dir)?;
    let path = path.trim_start_matches("./").trim_start_matches('/');
    let &(off, len) = idx.get(path)?;
    let mut f = std::fs::File::open(dir.join(format::MEDIA)).ok()?;
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut b = vec![0; len as usize];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

fn guess_lang_from_mapped(
    meta: &Meta,
    keys: &[u8],
    terms: &[u8],
    freq_idx: &[u8],
    freq: &[u8],
) -> Lang {
    let limit = super::lang_detect::SAMPLE_LIMIT;
    let mut samples: Vec<(&str, &str)> = Vec::new();
    let key_count = (keys.len() / 16).min(limit);
    for i in 0..key_count {
        if let Some(at) = u64_at(keys, i * 16 + 8)
            && let Some(r) = TermRecord::read(terms, at as usize)
        {
            samples.push((r.expr, r.reading));
        }
    }
    if samples.is_empty() {
        let freq_count = (freq_idx.len() / 16).min(limit);
        for i in 0..freq_count {
            if let Some(at) = u64_at(freq_idx, i * 16 + 8) {
                let mut p = at as usize;
                if let (Some(expr), Some(reading)) = (get_str(freq, &mut p), get_str(freq, &mut p))
                {
                    samples.push((expr, reading));
                }
            }
        }
    }
    super::lang_detect::guess_lang_from_entries(&meta.title, samples, meta.kanji > 0)
}

/// Infer the language of an imported dictionary folder on disk without opening
/// its full `Store` (used for disabled dictionaries and right after import).
pub fn guess_lang_at_dir(dir: &Path, meta: &Meta) -> Lang {
    let keys = Bytes::map(&dir.join(format::KEYS)).unwrap_or(Bytes::Empty);
    if !keys.is_empty() {
        let terms = Bytes::map(&dir.join(format::TERMS)).unwrap_or(Bytes::Empty);
        return guess_lang_from_mapped(meta, &keys, &terms, &[], &[]);
    }
    let freq_idx = Bytes::map(&dir.join(format::FREQ_IDX)).unwrap_or(Bytes::Empty);
    if !freq_idx.is_empty() {
        let freq = Bytes::map(&dir.join(format::FREQ)).unwrap_or(Bytes::Empty);
        return guess_lang_from_mapped(meta, &[], &[], &freq_idx, &freq);
    }
    super::lang_detect::guess_lang_from_entries(&meta.title, std::iter::empty(), meta.kanji > 0)
}

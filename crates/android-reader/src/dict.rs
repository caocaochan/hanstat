use flate2::read::ZlibDecoder;
use flate2::{Decompress, FlushDecompress, Status};
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use hanstat_reading_core::xxh64;
use hanstat_reading_core::{hangul, ko, split};
use memmap2::Mmap;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

const STORE_VERSION_V1: u32 = 1;
/// zstd glossary blocks.
const STORE_VERSION_V2: u32 = 2;
/// Version 2 plus each term's Yomitan rule identifiers (`v adj`), which
/// Korean deinflection checks.
const STORE_VERSION: u32 = 3;
const GLOSS_BLOCK_TARGET: usize = 32 * 1024;
const MAX_GLOSS_ENTRY_BYTES: usize = 16 * 1024;
const MAX_RAW_GLOSS_BYTES: usize = 2 * 1024 * 1024;
const MAX_BANK_UNZIPPED: u64 = 256 << 20;
const MAX_PROBE_CODEPOINTS: usize = 24;
const MAX_LOOKUP_GROUPS: usize = 6;
/// A Korean lookup reads the longest Korean headword and this many more
/// characters, but no more than [`KO_MAX_SCAN`] (the desktop's limits).
const KO_EXTRA: usize = 6;
const KO_MAX_SCAN: usize = 24;
const GLOSS_BLOCK_CACHE_CAP: usize = 128;
const ZSTD_COMPRESS_LEVEL: i32 = 1;
const IPA_VALUE_SENTINEL: i32 = i32::MIN;

const BLOOM_SALT: [u32; 8] = [
    0x47b6137b, 0x44974d91, 0x8824ad5b, 0xa2b7289d, 0x705495c7, 0x2df1424b, 0x9efc4947, 0x5c6bfb31,
];

thread_local! {
    static ZSTD_DEC: RefCell<zstd::bulk::Decompressor<'static>> =
        RefCell::new(zstd::bulk::Decompressor::new().expect("zstd decompressor"));
}

#[derive(thiserror::Error, Debug, uniffi::Error)]
pub enum DictError {
    #[error("{detail}")]
    Failed { detail: String },
}

impl DictError {
    fn msg(s: impl Into<String>) -> Self {
        Self::Failed { detail: s.into() }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictInfo {
    pub id: String,
    pub title: String,
    pub revision: String,
    pub author: String,
    pub source_language: String,
    pub index_url: String,
    pub download_url: String,
    pub enabled: bool,
    pub position: u32,
    pub term_count: u32,
    pub freq_count: u32,
    pub ipa_count: u32,
    pub max_len: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictSense {
    pub dictionary_id: String,
    pub dictionary_title: String,
    pub reading: String,
    pub tags: String,
    /// Plain lines, for Anki and text uses.
    pub glosses: Vec<String>,
    /// The same glossary with its look, for the popup. With `deferred` set
    /// these are only the lines outside closed folds (empty past the first
    /// senses, which are styled up front).
    pub lines: Vec<crate::gloss::GlossLine>,
    pub score: i32,
    /// Where the glossary sits, for `DictionaryEngine::gloss_lines` once the
    /// sense scrolls into view.
    pub deferred: Option<GlossRef>,
}

/// A sense's glossary in its dictionary's store.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct GlossRef {
    pub dictionary_id: String,
    pub block: u32,
    pub offset: u32,
    pub len: u32,
}

/// Senses styled in the lookup call itself (about the first screen of the
/// popup). Styling and sending every sense's spans tripled the time of a
/// Chinese lookup over 11 dictionaries (Pixel 8 Pro: 18 ms, now 7.1; Korean
/// costs ~1 ms per styled sense: 6.4 ms with none, 9.2 with 3).
const EAGER_STYLED_SENSES: usize = 3;

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictFreqBadge {
    pub dictionary_title: String,
    pub display: String,
    pub value: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictLookupGroup {
    pub term: String,
    /// Korean: the endings taken off and the irregular changes undone to
    /// reach `term`, outermost first (먹었어요: -아/어요, -았/었-).
    pub trace: Vec<String>,
    pub matched_length: u32,
    pub readings: Vec<String>,
    pub pronunciations: Vec<String>,
    pub freqs: Vec<DictFreqBadge>,
    pub senses: Vec<DictSense>,
    /// The headword's other written forms (Traditional / Simplified) its
    /// dictionaries name, shown under it; their lines leave the glossaries.
    pub forms: Vec<String>,
}

/// Split-block Bloom filter (Apache Parquet layout): 1 cache line per query, ~10 bits/key (~1% FP).
struct Bloom {
    blocks: Vec<[u32; 8]>,
}

impl Bloom {
    fn with_keys(n: usize) -> Self {
        let blocks = (n * 10).div_ceil(256).max(1);
        Self {
            blocks: vec![[0; 8]; blocks],
        }
    }

    #[inline]
    fn block(&self, h: u64) -> usize {
        (((h >> 32) * self.blocks.len() as u64) >> 32) as usize
    }

    #[inline]
    fn insert(&mut self, h: u64) {
        let b = self.block(h);
        let x = h as u32;
        for (i, w) in self.blocks[b].iter_mut().enumerate() {
            *w |= 1 << (x.wrapping_mul(BLOOM_SALT[i]) >> 27);
        }
    }

    #[inline]
    fn may_contain(&self, h: u64) -> bool {
        let x = h as u32;
        let block = &self.blocks[self.block(h)];
        (0..8).all(|i| block[i] & (1 << (x.wrapping_mul(BLOOM_SALT[i]) >> 27)) != 0)
    }

    fn write_to(&self, path: &Path) -> Result<(), DictError> {
        let mut out = File::create(path).map_err(|e| DictError::msg(e.to_string()))?;
        #[cfg(target_endian = "little")]
        {
            // Safety: `[u32; 8]` has no padding and is little-endian on this target.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    self.blocks.as_ptr().cast::<u8>(),
                    self.blocks.len() * 32,
                )
            };
            out.write_all(bytes)
                .map_err(|e| DictError::msg(e.to_string()))?;
        }
        #[cfg(not(target_endian = "little"))]
        {
            let mut w = BufWriter::with_capacity(256 * 1024, out);
            for b in &self.blocks {
                for word in b {
                    w.write_all(&word.to_le_bytes())
                        .map_err(|e| DictError::msg(e.to_string()))?;
                }
            }
            w.flush().map_err(|e| DictError::msg(e.to_string()))?;
        }
        Ok(())
    }

    fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.is_empty() || !b.len().is_multiple_of(32) {
            return None;
        }
        let blocks = b
            .as_chunks::<32>()
            .0
            .iter()
            .map(|c| {
                std::array::from_fn(|i| u32::from_le_bytes(c[i * 4..i * 4 + 4].try_into().unwrap()))
            })
            .collect();
        Some(Self { blocks })
    }
}

/// Fast deterministic 64-bit hash with SplitMix64 avalanche (ideal for split-block Bloom + binary search).
#[inline]
fn key_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in s.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    h ^ (h >> 31)
}

#[repr(C)]
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct KeyEntry {
    hash: u64,
    off: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GlossIdxEntry {
    file_off: u64,
    comp_len: u32,
    raw_len: u32,
}

enum Mapped {
    Map(Mmap),
    Empty,
}

impl Mapped {
    fn open(path: &Path) -> Result<Self, DictError> {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::Empty),
            Err(e) => return Err(DictError::msg(format!("{}: {e}", path.display()))),
        };
        let len = file
            .metadata()
            .map_err(|e| DictError::msg(e.to_string()))?
            .len();
        if len == 0 {
            return Ok(Self::Empty);
        }
        // Safety: each dictionary directory is written atomically and never mutated after mapping.
        let mmap = unsafe { Mmap::map(&file) }.map_err(|e| DictError::msg(e.to_string()))?;
        Ok(Self::Map(mmap))
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Map(m) => m,
            Self::Empty => &[],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DictMeta {
    version: u32,
    id: String,
    title: String,
    revision: String,
    author: String,
    source_language: String,
    #[serde(default)]
    index_url: String,
    #[serde(default)]
    download_url: String,
    term_count: u32,
    freq_count: u32,
    #[serde(default)]
    ipa_count: u32,
    max_len: u32,
    bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ManifestEntry {
    id: String,
    enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Manifest {
    entries: Vec<ManifestEntry>,
}

impl Manifest {
    fn load(root: &Path) -> Self {
        fs::read(root.join("manifest.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, root: &Path) -> Result<(), DictError> {
        fs::create_dir_all(root).map_err(|e| DictError::msg(e.to_string()))?;
        let tmp = root.join("manifest.json.tmp");
        let dst = root.join("manifest.json");
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| DictError::msg(e.to_string()))?;
        fs::write(&tmp, bytes).map_err(|e| DictError::msg(e.to_string()))?;
        fs::rename(&tmp, &dst).map_err(|e| DictError::msg(e.to_string()))
    }
}

struct LoadedDict {
    korean: bool,
    id_hash: u64,
    meta: DictMeta,
    enabled: bool,
    keys_bloom: Option<Bloom>,
    keys_idx: Mapped,
    terms_bin: Mapped,
    gloss_idx: Mapped,
    gloss_bin: Mapped,
    freq_bloom: Option<Bloom>,
    freq_idx: Mapped,
    freq_bin: Mapped,
    /// The rules of the dictionary's `styles.css` the popup can use.
    sheet: crate::gloss::Sheet,
}

impl LoadedDict {
    fn open(dir: &Path, enabled: bool) -> Result<Self, DictError> {
        let meta_bytes =
            fs::read(dir.join("meta.json")).map_err(|e| DictError::msg(e.to_string()))?;
        let meta: DictMeta =
            serde_json::from_slice(&meta_bytes).map_err(|e| DictError::msg(e.to_string()))?;
        if !matches!(
            meta.version,
            STORE_VERSION_V1 | STORE_VERSION_V2 | STORE_VERSION
        ) {
            return Err(DictError::msg("Unsupported dictionary store version"));
        }
        let keys_bloom = fs::read(dir.join("keys.bloom"))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        let freq_bloom = fs::read(dir.join("freq.bloom"))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        let id_hash = key_hash(&meta.id);
        let mut dict = Self {
            korean: false,
            id_hash,
            meta,
            enabled,
            keys_bloom,
            keys_idx: Mapped::open(&dir.join("keys.idx"))?,
            terms_bin: Mapped::open(&dir.join("terms.bin"))?,
            gloss_idx: Mapped::open(&dir.join("gloss.idx"))?,
            gloss_bin: Mapped::open(&dir.join("gloss.bin"))?,
            freq_bloom,
            freq_idx: Mapped::open(&dir.join("freq.idx"))?,
            freq_bin: Mapped::open(&dir.join("freq.bin"))?,
            sheet: fs::read_to_string(dir.join("styles.css"))
                .map(|css| crate::gloss::Sheet::parse(&css))
                .unwrap_or_default(),
        };
        // As on the desktop: the declared language, else the script of a
        // headword. A Korean dictionary serves Korean lookups only.
        let lang = dict.meta.source_language.to_ascii_lowercase();
        dict.korean = if lang.is_empty() {
            dict.first_headword()
                .and_then(|h| h.chars().next())
                .is_some_and(hangul::is_hangul)
        } else {
            lang == "ko" || lang.starts_with("ko-")
        };
        Ok(dict)
    }

    /// The headword of the first key, if there is one.
    fn first_headword(&self) -> Option<&str> {
        let idx = self.keys_idx.bytes();
        let off = u64::from_le_bytes(idx.get(8..16)?.try_into().ok()?) as usize;
        let mut p = off;
        read_str(self.terms_bin.bytes(), &mut p)
    }

    fn info(&self, position: usize) -> DictInfo {
        DictInfo {
            id: self.meta.id.clone(),
            title: self.meta.title.clone(),
            revision: self.meta.revision.clone(),
            author: self.meta.author.clone(),
            source_language: self.meta.source_language.clone(),
            index_url: self.meta.index_url.clone(),
            download_url: self.meta.download_url.clone(),
            enabled: self.enabled,
            position: position as u32,
            term_count: self.meta.term_count,
            freq_count: self.meta.freq_count,
            ipa_count: self.meta.ipa_count,
            max_len: self.meta.max_len,
            bytes: self.meta.bytes,
        }
    }

    fn lookup_terms<'a>(
        &'a self,
        expr: &str,
        hash: u64,
        out: &mut Vec<RawTermHit<'a>>,
        dict_pos: usize,
        match_len: u32,
        exact: bool,
    ) {
        let Some(bloom) = &self.keys_bloom else {
            return;
        };
        if !bloom.may_contain(hash) {
            return;
        }
        let idx = self.keys_idx.bytes();
        let terms = self.terms_bin.bytes();
        for offset in binary_search_offsets(idx, hash) {
            let mut p = offset as usize;
            let Some(rec_expr) = read_str(terms, &mut p) else {
                continue;
            };
            if rec_expr != expr {
                continue;
            }
            let Some(reading) = read_str(terms, &mut p) else {
                continue;
            };
            let Some(tags) = read_str(terms, &mut p) else {
                continue;
            };
            let Some(score) = read_i32(terms, &mut p) else {
                continue;
            };
            let Some(gloss_block) = read_u32(terms, &mut p) else {
                continue;
            };
            let Some(gloss_off) = read_u32(terms, &mut p) else {
                continue;
            };
            let Some(gloss_len) = read_u32(terms, &mut p) else {
                continue;
            };
            let rules = if self.meta.version >= STORE_VERSION {
                read_str(terms, &mut p)
            } else {
                None
            };
            out.push(RawTermHit {
                dict_pos,
                dict_id: &self.meta.id,
                dict_title: &self.meta.title,
                expression: rec_expr,
                reading,
                tags,
                score,
                gloss_block,
                gloss_off,
                gloss_len,
                rules,
                match_len,
                exact,
            });
            if out.len() >= 240 {
                break;
            }
        }
    }

    /// Badges for `expr`; a badge given for another reading is left out (desktop `freq_in`).
    fn lookup_freqs(&self, expr: &str, hash: u64, reading: &str, out: &mut Vec<DictFreqBadge>) {
        let Some(bloom) = &self.freq_bloom else {
            return;
        };
        if !bloom.may_contain(hash) {
            return;
        }
        let idx = self.freq_idx.bytes();
        let bin = self.freq_bin.bytes();
        for offset in binary_search_offsets(idx, hash) {
            let mut p = offset as usize;
            let Some(rec_expr) = read_str(bin, &mut p) else {
                continue;
            };
            if rec_expr != expr {
                continue;
            }
            let Some(rec_reading) = read_str(bin, &mut p) else {
                continue;
            };
            let reading_matches = rec_reading.is_empty()
                || (!reading.is_empty() && reading_key(rec_reading) == reading_key(reading))
                || (reading.is_empty() && rec_reading == expr);
            if !reading_matches {
                continue;
            }
            let Some(display) = read_str(bin, &mut p) else {
                continue;
            };
            let Some(value) = read_i32(bin, &mut p) else {
                continue;
            };
            out.push(DictFreqBadge {
                dictionary_title: self.meta.title.clone(),
                display: display.to_string(),
                value,
            });
        }
    }

    fn read_gloss_block(&self, block_idx: u32) -> Option<Vec<u8>> {
        let idx = self.gloss_idx.bytes();
        let pos = (block_idx as usize).checked_mul(16)?;
        let entry = idx.get(pos..pos + 16)?;
        let file_off = u64::from_le_bytes(entry[0..8].try_into().unwrap()) as usize;
        let comp_len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let raw_len = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let compressed = self.gloss_bin.bytes().get(file_off..file_off + comp_len)?;
        if self.meta.version >= STORE_VERSION_V2 {
            ZSTD_DEC.with(|dec| dec.borrow_mut().decompress(compressed, raw_len).ok())
        } else {
            let mut decoder = ZlibDecoder::new(compressed);
            let mut raw = Vec::with_capacity(raw_len);
            decoder.read_to_end(&mut raw).ok()?;
            Some(raw)
        }
    }
}

/// A reading as grouping compares it: no spaces or apostrophes, lower case
/// (desktop `src/dict/lookup.rs` `reading_key`).
/// Of two readings with the same key, whether `new` reads better than
/// `old`: lowercase over capitalised (a surname's "Guō" vs "guō"), and within
/// the same case, more explicit syllable separators (spaces/apostrophes).
fn prefer_reading(new: &str, old: &str) -> bool {
    let lower = |r: &str| !r.chars().any(char::is_uppercase);
    let seps = |r: &str| {
        r.chars()
            .filter(|&c| c.is_whitespace() || matches!(c, '\'' | '’' | '·' | '-'))
            .count()
    };
    match (lower(new), lower(old)) {
        (true, false) => true,
        (false, true) => false,
        _ => seps(new) > seps(old),
    }
}

fn reading_key(r: &str) -> String {
    r.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '’' | '·' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

struct RawTermHit<'a> {
    dict_pos: usize,
    dict_id: &'a str,
    dict_title: &'a str,
    expression: &'a str,
    reading: &'a str,
    tags: &'a str,
    score: i32,
    gloss_block: u32,
    gloss_off: u32,
    gloss_len: u32,
    /// Yomitan rule identifiers; `None` in a store from before they were kept.
    rules: Option<&'a str>,
    match_len: u32,
    exact: bool,
}

struct GlossBlockCache {
    cap: usize,
    map: FxHashMap<(u64, u32), Arc<Vec<u8>>>,
    order: VecDeque<(u64, u32)>,
}

impl GlossBlockCache {
    fn new() -> Self {
        Self {
            cap: GLOSS_BLOCK_CACHE_CAP,
            map: FxHashMap::with_capacity_and_hasher(GLOSS_BLOCK_CACHE_CAP, Default::default()),
            order: VecDeque::with_capacity(GLOSS_BLOCK_CACHE_CAP),
        }
    }

    fn set_cap(&mut self, cap: usize) {
        self.cap = cap.clamp(1, 512);
        while self.map.len() > self.cap {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn get(&mut self, id_hash: u64, block_idx: u32) -> Option<Arc<Vec<u8>>> {
        let key = (id_hash, block_idx);
        let hit = self.map.get(&key).map(Arc::clone)?;
        if self.order.back() != Some(&key)
            && let Some(pos) = self.order.iter().position(|k| *k == key)
        {
            self.order.remove(pos);
            self.order.push_back(key);
        }
        Some(hit)
    }

    fn insert(&mut self, id_hash: u64, block_idx: u32, data: Arc<Vec<u8>>) {
        let key = (id_hash, block_idx);
        if self.map.contains_key(&key) {
            return;
        }
        while self.map.len() >= self.cap {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key);
        self.map.insert(key, data);
    }

    fn evict_dict(&mut self, dict_id: &str) {
        let target = key_hash(dict_id);
        self.map.retain(|&(id, _), _| id != target);
        self.order.retain(|&(id, _)| id != target);
    }
}

#[derive(uniffi::Object)]
pub struct DictionaryEngine {
    root: PathBuf,
    dicts: RwLock<Vec<LoadedDict>>,
    block_cache: Mutex<GlossBlockCache>,
}

#[uniffi::export]
impl DictionaryEngine {
    #[uniffi::constructor]
    pub fn open(root_dir: String) -> Result<Self, DictError> {
        let root = PathBuf::from(root_dir);
        fs::create_dir_all(&root).map_err(|e| DictError::msg(e.to_string()))?;
        let manifest = Manifest::load(&root);
        recover_updates(
            &root,
            &manifest
                .entries
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>(),
        );
        let mut loaded = Vec::with_capacity(manifest.entries.len());
        let mut valid_entries = Vec::with_capacity(manifest.entries.len());
        for entry in manifest.entries {
            let dir = root.join(&entry.id);
            if let Ok(dict) = LoadedDict::open(&dir, entry.enabled) {
                valid_entries.push(entry);
                loaded.push(dict);
            }
        }
        if valid_entries.len() != Manifest::load(&root).entries.len() {
            let _ = Manifest {
                entries: valid_entries,
            }
            .save(&root);
        }
        Ok(Self {
            root,
            dicts: RwLock::new(loaded),
            block_cache: Mutex::new(GlossBlockCache::new()),
        })
    }

    /// Tune the decompressed glossary block cache size (default 128; e-reader uses 64).
    pub fn set_gloss_cache_cap(&self, cap: u32) {
        self.block_cache.lock().unwrap().set_cap(cap as usize);
    }

    pub fn list(&self) -> Vec<DictInfo> {
        let guard = self.dicts.read().unwrap();
        guard.iter().enumerate().map(|(i, d)| d.info(i)).collect()
    }

    pub fn set_enabled(&self, id: String, enabled: bool) -> Result<Vec<DictInfo>, DictError> {
        let mut guard = self.dicts.write().unwrap();
        if let Some(dict) = guard.iter_mut().find(|d| d.meta.id == id) {
            dict.enabled = enabled;
            save_manifest(&self.root, &guard)?;
        }
        Ok(guard.iter().enumerate().map(|(i, d)| d.info(i)).collect())
    }

    pub fn move_dictionary(&self, id: String, delta: i32) -> Result<Vec<DictInfo>, DictError> {
        let mut guard = self.dicts.write().unwrap();
        if let Some(pos) = guard.iter().position(|d| d.meta.id == id) {
            let target = pos as isize + delta as isize;
            if target >= 0 && (target as usize) < guard.len() {
                let item = guard.remove(pos);
                guard.insert(target as usize, item);
                save_manifest(&self.root, &guard)?;
            }
        }
        Ok(guard.iter().enumerate().map(|(i, d)| d.info(i)).collect())
    }

    pub fn remove(&self, id: String) -> Result<Vec<DictInfo>, DictError> {
        let mut guard = self.dicts.write().unwrap();
        if let Some(pos) = guard.iter().position(|d| d.meta.id == id) {
            let removed = guard.remove(pos);
            drop(removed); // Unmap before removing files on Windows/Android.
            self.block_cache.lock().unwrap().evict_dict(&id);
            let _ = fs::remove_dir_all(self.root.join(&id));
            save_manifest(&self.root, &guard)?;
        }
        Ok(guard.iter().enumerate().map(|(i, d)| d.info(i)).collect())
    }

    pub fn apply_synced_config(
        &self,
        ordered_titles: Vec<String>,
        enabled_titles: Option<Vec<String>>,
    ) -> Result<Vec<DictInfo>, DictError> {
        let mut guard = self.dicts.write().unwrap();
        // Titles match ignoring a trailing "[revision]", so a dictionary updated
        // on one device keeps its place instead of dropping to the bottom.
        let apply_enabled = enabled_titles.is_some();
        let cfg = hanstat_reading_core::lan::DictionaryConfig {
            ordered_titles,
            enabled_titles: enabled_titles.unwrap_or_default(),
        };
        let mut indexed: Vec<(usize, LoadedDict)> = guard.drain(..).enumerate().collect();
        indexed.sort_by_key(|(orig, d)| (cfg.rank_of(&d.meta.title).unwrap_or(usize::MAX), *orig));
        for (_, mut d) in indexed {
            if apply_enabled && let Some(on) = cfg.enabled_of(&d.meta.title) {
                d.enabled = on;
            }
            guard.push(d);
        }
        save_manifest(&self.root, &guard)?;
        Ok(guard.iter().enumerate().map(|(i, d)| d.info(i)).collect())
    }

    pub fn import_zip(&self, zip_path: String) -> Result<DictInfo, DictError> {
        let file = File::open(&zip_path).map_err(|e| DictError::msg(e.to_string()))?;
        self.import_open_file(file, None)
    }

    /// Install a new revision of dictionary `id` from `zip_path`. It keeps its
    /// id, place in the order and on/off state (an import of a renamed title,
    /// such as `CC-CEDICT [2026-12-10]`, would otherwise go to the bottom).
    pub fn update_zip(&self, zip_path: String, id: String) -> Result<DictInfo, DictError> {
        let file = File::open(&zip_path).map_err(|e| DictError::msg(e.to_string()))?;
        self.import_open_file(file, Some(id))
    }

    /// Takes ownership of an open Unix file descriptor (e.g. from Android `ParcelFileDescriptor.detachFd()`),
    /// memory-mapping it directly when seekable to avoid copying large ZIPs into app cache storage.
    pub fn import_zip_fd(&self, fd: i32) -> Result<DictInfo, DictError> {
        #[cfg(unix)]
        {
            use std::os::fd::FromRawFd;
            if fd < 0 {
                return Err(DictError::msg(
                    "Invalid file descriptor for dictionary ZIP.",
                ));
            }
            // Safety: caller transferred exclusive ownership via ParcelFileDescriptor.detachFd().
            let file = unsafe { File::from_raw_fd(fd) };
            self.import_open_file(file, None)
        }
        #[cfg(not(unix))]
        {
            let _ = fd;
            Err(DictError::msg(
                "File-descriptor import is only supported on Unix/Android.",
            ))
        }
    }

    /// Look up `text` as the reader does on the desktop (`with_split`): the
    /// listed words written apart from its first character (说了梦话 →
    /// 说梦话) first, then the lookup of `text`, with the word of a doubled
    /// or A-not-A form (高高兴兴 → 高兴) after any entry for the whole form.
    /// `ends`: where the book's words end, in characters from `text`'s start.
    pub fn lookup_in_book(
        &self,
        text: String,
        matcher: Option<Arc<crate::vocab::VocabMatcher>>,
    ) -> Vec<DictLookupGroup> {
        // One call from Kotlin: the cut (microseconds, and only when a split
        // or doubled word could start here) happens on this side.
        let ends = matcher
            .map(|m| m.word_ends(clean_query(&text).to_owned()))
            .unwrap_or_default();
        if ends.is_empty() {
            self.lookup(text)
        } else {
            self.lookup_in_text(text, ends)
        }
    }

    /// [`Self::lookup_in_book`] with the word ends given.
    pub fn lookup_in_text(&self, text: String, ends: Vec<u32>) -> Vec<DictLookupGroup> {
        let cleaned = clean_query(&text).to_owned();
        let result = self.lookup(cleaned.clone());
        if cleaned.chars().next().is_some_and(hangul::is_hangul) {
            return result;
        }
        let ends: Vec<usize> = ends.into_iter().map(|e| e as usize).collect();
        let chars: Vec<char> = cleaned.chars().take(split::SCAN).collect();
        let mut apart: Vec<DictLookupGroup> = Vec::new();
        for f in split::find(&chars, &ends) {
            let n = f.word.chars().count() as u32;
            for mut g in self.lookup(f.word.clone()) {
                if g.matched_length != n
                    || apart
                        .iter()
                        .any(|a| a.term == g.term && a.readings == g.readings)
                {
                    continue;
                }
                g.matched_length = f.span as u32;
                g.trace = vec![format!(
                    "written apart: {}",
                    chars[..f.span].iter().collect::<String>()
                )];
                apart.push(g);
            }
        }
        let mut doubled: Vec<DictLookupGroup> = Vec::new();
        if let Some(d) = split::doubled(&chars, &ends) {
            for mut g in self.lookup(d.word.clone()) {
                if g.matched_length != 2 {
                    continue;
                }
                g.matched_length = split::DOUBLED as u32;
                g.trace = vec![format!(
                    "doubled: {}",
                    chars[..split::DOUBLED].iter().collect::<String>()
                )];
                doubled.push(g);
            }
        }
        if apart.is_empty() && doubled.is_empty() {
            return result;
        }
        let mut out = result;
        let at = out
            .iter()
            .take_while(|g| g.matched_length as usize >= split::DOUBLED)
            .count();
        out.splice(at..at, doubled);
        out.splice(0..0, apart);
        out.truncate(MAX_LOOKUP_GROUPS);
        out
    }

    /// The styled lines of a sense the lookup left `deferred`.
    pub fn gloss_lines(&self, gloss: GlossRef) -> Vec<crate::gloss::GlossLine> {
        let guard = self.dicts.read().unwrap();
        let Some(dict) = guard.iter().find(|d| d.meta.id == gloss.dictionary_id) else {
            return Vec::new();
        };
        let block = self.gloss_block(dict, gloss.block);
        let start = gloss.offset as usize;
        let Some(slice) = block.get(start..start.saturating_add(gloss.len as usize)) else {
            return Vec::new();
        };
        let mut lines = crate::gloss::gloss_lines(slice, Some(&dict.sheet));
        if lines.is_empty() {
            lines = crate::gloss::plain_lines(&extract_gloss_lines(slice));
        }
        // As in the lookup: the forms are shown under the headword.
        crate::gloss::take_forms(&mut lines);
        lines
    }

    pub fn lookup(&self, text: String) -> Vec<DictLookupGroup> {
        let cleaned = clean_query(&text);
        if cleaned.is_empty() {
            return Vec::new();
        }
        let guard = self.dicts.read().unwrap();
        if cleaned.chars().next().is_some_and(hangul::is_hangul) {
            return self.lookup_ko(&guard, cleaned);
        }
        let max_probe = guard
            .iter()
            .filter(|d| d.enabled && !d.korean && d.meta.term_count > 0)
            .map(|d| d.meta.max_len as usize)
            .max()
            .unwrap_or(0)
            .clamp(1, MAX_PROBE_CODEPOINTS);
        if !guard
            .iter()
            .any(|d| d.enabled && !d.korean && d.meta.term_count > 0)
        {
            return Vec::new();
        }

        let window: String = cleaned.chars().take(max_probe).collect();
        if window.is_empty() {
            return Vec::new();
        }

        // Single OpenCC script expansion for the entire lookup window (exact, T->S, S->T).
        let mut forms = Vec::with_capacity(3);
        forms.push(window.clone());
        let simp = fold_t2s(&window);
        if !forms.contains(&simp) {
            forms.push(simp);
        }
        let trad = fold_s2t(&window);
        if !forms.contains(&trad) {
            forms.push(trad);
        }

        // Deduplicated candidate prefixes pre-hashed once for all dictionaries.
        let mut candidate_map: HashMap<String, (u64, u32, bool)> =
            HashMap::with_capacity(max_probe * 2);
        for (form_idx, form) in forms.iter().enumerate() {
            let exact = form_idx == 0;
            let mut offsets: Vec<usize> = form.char_indices().map(|(i, _)| i).collect();
            offsets.push(form.len());
            for len in (1..offsets.len()).rev() {
                let slice = form[..offsets[len]].trim();
                if slice.is_empty() {
                    continue;
                }
                let cp_len = len as u32;
                match candidate_map.get_mut(slice) {
                    Some(entry) => {
                        if cp_len > entry.1 || (cp_len == entry.1 && exact && !entry.2) {
                            entry.1 = cp_len;
                            entry.2 = exact;
                        }
                    }
                    None => {
                        candidate_map.insert(slice.to_string(), (key_hash(slice), cp_len, exact));
                    }
                }
            }
        }
        let mut candidates: Vec<(&str, u64, u32, bool)> = candidate_map
            .iter()
            .map(|(k, &(h, l, e))| (k.as_str(), h, l, e))
            .collect();
        candidates.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));

        let mut hits: Vec<RawTermHit<'_>> = Vec::with_capacity(32);
        for (dict_pos, dict) in guard.iter().enumerate() {
            if !dict.enabled || dict.korean || dict.meta.term_count == 0 {
                continue;
            }
            for &(expr, hash, match_len, exact) in &candidates {
                if match_len > dict.meta.max_len {
                    continue;
                }
                dict.lookup_terms(expr, hash, &mut hits, dict_pos, match_len, exact);
            }
        }
        if hits.is_empty() {
            return Vec::new();
        }

        // Group hits by (expression, reading) as the desktop and Yomitan do, so each
        // pronunciation is its own entry; sort groups by longest match -> exact ->
        // dictionary order -> score, keeping the dictionaries' own order on ties.
        let mut by_key: HashMap<(&str, String), usize> = HashMap::new();
        let mut groups: Vec<Vec<RawTermHit<'_>>> = Vec::new();
        for hit in hits {
            let gi = *by_key
                .entry((hit.expression, reading_key(hit.reading)))
                .or_insert_with(|| {
                    groups.push(Vec::new());
                    groups.len() - 1
                });
            groups[gi].push(hit);
        }
        groups.sort_by(|a, b| {
            let max_len_a = a.iter().map(|x| x.match_len).max().unwrap_or(0);
            let max_len_b = b.iter().map(|x| x.match_len).max().unwrap_or(0);
            let exact_a = a.iter().any(|x| x.exact);
            let exact_b = b.iter().any(|x| x.exact);
            let min_pos_a = a.iter().map(|x| x.dict_pos).min().unwrap_or(usize::MAX);
            let min_pos_b = b.iter().map(|x| x.dict_pos).min().unwrap_or(usize::MAX);
            let max_score_a = a.iter().map(|x| x.score).max().unwrap_or(i32::MIN);
            let max_score_b = b.iter().map(|x| x.score).max().unwrap_or(i32::MIN);
            max_len_b
                .cmp(&max_len_a)
                .then_with(|| exact_b.cmp(&exact_a))
                .then_with(|| min_pos_a.cmp(&min_pos_b))
                .then_with(|| max_score_b.cmp(&max_score_a))
        });
        groups.truncate(MAX_LOOKUP_GROUPS);
        let groups = groups.into_iter().map(|g| (g, Vec::new())).collect();
        self.build_groups(&guard, groups)
    }
}

impl DictionaryEngine {
    /// A glossary block, from the shared cache or decoded now.
    fn gloss_block(&self, dict: &LoadedDict, block: u32) -> Arc<Vec<u8>> {
        if let Some(cached) = self.block_cache.lock().unwrap().get(dict.id_hash, block) {
            return cached;
        }
        let decoded = Arc::new(dict.read_gloss_block(block).unwrap_or_default());
        self.block_cache
            .lock()
            .unwrap()
            .insert(dict.id_hash, block, Arc::clone(&decoded));
        decoded
    }

    /// Korean lookup as on the desktop: the text's prefixes, longest first,
    /// each with the dictionary forms it may be inflected from
    /// ([`ko::deinflect_jamo`]). A deinflected form matches a term only if
    /// the term's rule identifiers allow it (먹었 → 먹다 for a verb, not for
    /// a noun 먹다). Groups: longest match first, then fewest endings taken
    /// off, then the first dictionary that has it, then its best score.
    fn lookup_ko(&self, guard: &[LoadedDict], text: &str) -> Vec<DictLookupGroup> {
        let max_probe = guard
            .iter()
            .filter(|d| d.enabled && d.korean && d.meta.term_count > 0)
            .map(|d| d.meta.max_len as usize)
            .max()
            .unwrap_or(0);
        if max_probe == 0 {
            return Vec::new();
        }
        // The longest Korean headword and its endings (공부하셨겠습니다 is
        // 공부하다 and 4 more), as on the desktop.
        let window = (max_probe + KO_EXTRA).min(KO_MAX_SCAN);
        let chars: Vec<char> = text
            .chars()
            .take(window)
            .enumerate()
            .take_while(|&(i, c)| {
                i == 0
                    || !matches!(
                        c,
                        '\n' | '\r'
                            | '.'
                            | '!'
                            | '?'
                            | ','
                            | ';'
                            | ':'
                            | '。'
                            | '！'
                            | '？'
                            | '…'
                            | '“'
                            | '”'
                            | '‘'
                            | '’'
                            | '"'
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | '「'
                            | '」'
                            | '『'
                            | '』'
                    )
            })
            .map(|(_, c)| c)
            .collect();
        let text: String = chars.iter().collect();
        let mut jamo = Vec::with_capacity(chars.len() * 3);
        // Where each character ends in jamo and in the UTF-8.
        let mut ends = Vec::with_capacity(chars.len());
        let mut bytes = 0;
        for &c in &chars {
            hangul::push_jamo(c, &mut jamo);
            bytes += c.len_utf8();
            ends.push((jamo.len(), bytes));
        }
        let mut found: Vec<(RawTermHit<'_>, Vec<&'static str>)> = Vec::new();
        let mut seen: HashSet<(usize, u32, u32, &str, &str)> = HashSet::new();
        let mut buf = Vec::new();
        for len in (1..=chars.len()).rev() {
            // A word ends in a syllable (not a space or a mark).
            if !hangul::is_syllable(chars[len - 1]) {
                continue;
            }
            let (jamo_end, text_end) = ends[len - 1];
            let continues_word = chars.get(len).copied().is_some_and(hangul::is_hangul);
            let mut exact = false;
            for cand in ko::deinflect_jamo(&jamo[..jamo_end], &text[..text_end]) {
                if (exact && cand.kind == ko::CandidateKind::Ambiguous)
                    || (continues_word && cand.kind == ko::CandidateKind::BareStem)
                {
                    continue;
                }
                let hash = key_hash(&cand.text);
                let clen = cand.text.chars().count() as u32;
                for (pos, dict) in guard.iter().enumerate() {
                    if !dict.enabled
                        || !dict.korean
                        || dict.meta.term_count == 0
                        || clen > dict.meta.max_len
                    {
                        continue;
                    }
                    buf.clear();
                    dict.lookup_terms(
                        &cand.text,
                        hash,
                        &mut buf,
                        pos,
                        len as u32,
                        cand.cls == ko::class::ANY,
                    );
                    for hit in buf.drain(..) {
                        // A store from before rules were kept accepts any form.
                        let ok = hit.rules.is_none_or(|r| cand.accepts(ko::term_flags(r)));
                        if !ok {
                            continue;
                        }
                        exact |= cand.cls == ko::class::ANY;
                        let key = (
                            hit.dict_pos,
                            hit.gloss_block,
                            hit.gloss_off,
                            hit.expression,
                            hit.reading,
                        );
                        if seen.insert(key) {
                            found.push((hit, cand.trace.clone()));
                        }
                    }
                }
            }
        }
        let mut by_key: HashMap<(&str, String), usize> = HashMap::new();
        let mut groups: Vec<(Vec<RawTermHit<'_>>, Vec<&'static str>)> = Vec::new();
        for (hit, trace) in found {
            let key = (hit.expression, reading_key(hit.reading));
            let gi = *by_key.entry(key).or_insert_with(|| {
                groups.push((Vec::new(), trace));
                groups.len() - 1
            });
            groups[gi].0.push(hit);
        }
        groups.sort_by_key(|(g, trace)| {
            (
                std::cmp::Reverse(g.iter().map(|x| x.match_len).max().unwrap_or(0)),
                trace.len(),
                g.iter().map(|x| x.dict_pos).min().unwrap_or(usize::MAX),
                std::cmp::Reverse(g.iter().map(|x| x.score).max().unwrap_or(i32::MIN)),
            )
        });
        groups.truncate(MAX_LOOKUP_GROUPS);
        self.build_groups(guard, groups)
    }

    /// Each group's readings, frequencies and senses (glossaries decoded).
    fn build_groups(
        &self,
        guard: &[LoadedDict],
        groups: Vec<(Vec<RawTermHit<'_>>, Vec<&'static str>)>,
    ) -> Vec<DictLookupGroup> {
        // Decompress needed glossary blocks using a persistent LRU + per-call cache.
        let mut local_blocks: HashMap<(usize, u32), Arc<Vec<u8>>> = HashMap::new();
        let mut out = Vec::with_capacity(groups.len());
        let mut styled = 0usize;

        for (mut group, trace) in groups {
            group.sort_by(|a, b| {
                a.dict_pos
                    .cmp(&b.dict_pos)
                    .then_with(|| b.score.cmp(&a.score))
            });
            let expr = group[0].expression;
            let reading = group[0].reading;
            let expr_hash = key_hash(expr);
            let matched_length = group.iter().map(|x| x.match_len).max().unwrap_or(1);

            // One reading per spelling: "Guō" and "guō" (or "huàshé tiānzú"
            // and "huàshétiānzú") show once, the lowercase form if there is one.
            let mut readings: Vec<String> = Vec::new();
            for item in &group {
                if item.reading.is_empty() {
                    continue;
                }
                let key = reading_key(item.reading);
                match readings.iter_mut().find(|r| reading_key(r) == key) {
                    Some(r) => {
                        if prefer_reading(item.reading, r) {
                            *r = item.reading.to_string();
                        }
                    }
                    None => readings.push(item.reading.to_string()),
                }
            }

            // Collect frequency badges and pronunciation (IPA) entries across enabled meta dictionaries.
            let mut raw_meta = Vec::new();
            for dict in guard.iter() {
                if dict.enabled && (dict.meta.freq_count > 0 || dict.meta.ipa_count > 0) {
                    dict.lookup_freqs(expr, expr_hash, reading, &mut raw_meta);
                }
            }
            let mut freqs = Vec::new();
            let mut pronunciations = Vec::new();
            let mut seen_ipa = HashSet::new();
            for item in raw_meta {
                let is_ipa = item.value == IPA_VALUE_SENTINEL
                    || (item.value == 0 && !item.display.chars().any(|c| c.is_ascii_digit()));
                if is_ipa {
                    if !item.display.is_empty() && seen_ipa.insert(item.display.clone()) {
                        pronunciations.push(item.display);
                    }
                } else {
                    freqs.push(item);
                }
            }
            freqs.sort_by_key(|f| f.value);
            let mut seen_freq = HashSet::new();
            freqs.retain(|f| seen_freq.insert((f.dictionary_title.clone(), f.display.clone())));

            let mut senses = Vec::with_capacity(group.len());
            let mut forms: Vec<String> = Vec::new();
            // One glossary walk per group at most for forms the lookup does not style.
            let mut form_scan = true;
            for item in group {
                let version = guard[item.dict_pos].meta.version;
                let gloss_ref = || GlossRef {
                    dictionary_id: item.dict_id.to_string(),
                    block: item.gloss_block,
                    offset: item.gloss_off,
                    len: item.gloss_len,
                };
                // Truly lazy deferred senses: skip zstd decompression and JSON
                // parsing completely once past the initial eager screen.
                if version >= STORE_VERSION_V2 && styled_lines() && styled >= EAGER_STYLED_SENSES {
                    if item.gloss_len <= 2 {
                        continue;
                    }
                    if forms.is_empty() && form_scan {
                        form_scan = false;
                        let raw_block = local_blocks
                            .entry((item.dict_pos, item.gloss_block))
                            .or_insert_with(|| {
                                self.gloss_block(&guard[item.dict_pos], item.gloss_block)
                            });
                        let start = item.gloss_off as usize;
                        let end = start.saturating_add(item.gloss_len as usize);
                        if let Some(slice) = raw_block.get(start..end)
                            && crate::gloss::may_have_form_pills(slice)
                        {
                            forms.extend(crate::gloss::take_forms(&mut crate::gloss::gloss_lines(
                                slice,
                                Some(&guard[item.dict_pos].sheet),
                            )));
                        }
                    }
                    styled += 1;
                    senses.push(DictSense {
                        dictionary_id: item.dict_id.to_string(),
                        dictionary_title: item.dict_title.to_string(),
                        reading: item.reading.to_string(),
                        tags: item.tags.to_string(),
                        glosses: Vec::new(),
                        lines: Vec::new(),
                        score: item.score,
                        deferred: Some(gloss_ref()),
                    });
                    continue;
                }
                let raw_block = local_blocks
                    .entry((item.dict_pos, item.gloss_block))
                    .or_insert_with(|| self.gloss_block(&guard[item.dict_pos], item.gloss_block));
                let start = item.gloss_off as usize;
                let end = start.saturating_add(item.gloss_len as usize);
                let mut lines = Vec::new();
                let mut deferred = None;
                let glosses = raw_block
                    .get(start..end)
                    .map(|slice| {
                        if version >= STORE_VERSION_V2 {
                            if !styled_lines() {
                                extract_gloss_lines(slice)
                            } else {
                                // Single JSON parse for both styled lines and plain glosses.
                                let (mut all, plain) = crate::gloss::gloss_lines_with_plain(
                                    slice,
                                    Some(&guard[item.dict_pos].sheet),
                                );
                                forms.extend(crate::gloss::take_forms(&mut all));
                                let (shown, whole) = crate::gloss::shown_lines(all);
                                lines = shown;
                                if !whole {
                                    deferred = Some(gloss_ref());
                                }
                                plain
                            }
                        } else {
                            std::str::from_utf8(slice)
                                .map(|s| {
                                    s.split('\n')
                                        .map(str::trim)
                                        .filter(|l| !l.is_empty())
                                        .map(str::to_string)
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default()
                        }
                    })
                    .unwrap_or_default();
                // CC-CEDICT's 【繁・简】 line, in every store version.
                let mut glosses = glosses;
                if let Some(found) = glosses.first().and_then(|g| crate::gloss::bracket_forms(g)) {
                    glosses.remove(0);
                    forms.extend(found);
                }
                if glosses.is_empty() && lines.is_empty() {
                    continue;
                }
                styled += 1;
                if lines.is_empty() && deferred.is_none() {
                    lines = crate::gloss::plain_lines(&glosses);
                }
                senses.push(DictSense {
                    dictionary_id: item.dict_id.to_string(),
                    dictionary_title: item.dict_title.to_string(),
                    reading: item.reading.to_string(),
                    tags: item.tags.to_string(),
                    glosses,
                    lines,
                    score: item.score,
                    deferred,
                });
            }

            if !senses.is_empty() {
                out.push(DictLookupGroup {
                    term: expr.to_string(),
                    trace: trace.iter().map(|t| t.to_string()).collect(),
                    matched_length,
                    readings,
                    pronunciations,
                    freqs,
                    senses,
                    forms: {
                        let mut seen = HashSet::new();
                        forms
                            .into_iter()
                            .filter(|f| f != expr && seen.insert(f.clone()))
                            .collect()
                    },
                });
            }
        }
        out
    }
}

impl DictionaryEngine {
    fn import_open_file(
        &self,
        mut file: File,
        replace: Option<String>,
    ) -> Result<DictInfo, DictError> {
        let new_id = generate_id();
        // An update is built under the old id in a side folder, then swapped in.
        let (id, dir) = match &replace {
            Some(old) => (old.clone(), self.root.join(format!(".update-{new_id}"))),
            None => (new_id.clone(), self.root.join(&new_id)),
        };
        let mut temp_copy_path: Option<PathBuf> = None;

        // Safety: ZIP is read-only for the duration of import.
        let mmap = match unsafe { Mmap::map(&file) } {
            Ok(m) => m,
            Err(_) => {
                // Non-seekable stream / virtual SAF descriptor: spill once to a temporary file.
                let tmp = self.root.join(format!(".import-{new_id}.zip.tmp"));
                let spill_res = (|| -> Result<Mmap, DictError> {
                    let mut out = BufWriter::with_capacity(
                        256 * 1024,
                        File::create(&tmp).map_err(|e| DictError::msg(e.to_string()))?,
                    );
                    let mut buf = vec![0u8; 256 * 1024];
                    loop {
                        let n = file
                            .read(&mut buf)
                            .map_err(|e| DictError::msg(e.to_string()))?;
                        if n == 0 {
                            break;
                        }
                        out.write_all(&buf[..n])
                            .map_err(|e| DictError::msg(e.to_string()))?;
                    }
                    out.flush().map_err(|e| DictError::msg(e.to_string()))?;
                    drop(out);
                    let tmp_file = File::open(&tmp).map_err(|e| DictError::msg(e.to_string()))?;
                    unsafe { Mmap::map(&tmp_file) }.map_err(|e| DictError::msg(e.to_string()))
                })();
                temp_copy_path = Some(tmp);
                match spill_res {
                    Ok(m) => m,
                    Err(e) => {
                        if let Some(p) = temp_copy_path {
                            let _ = fs::remove_file(p);
                        }
                        return Err(e);
                    }
                }
            }
        };

        let result = build_dictionary_dir(&mmap, &dir, &id);
        drop(mmap);
        if let Some(p) = temp_copy_path {
            let _ = fs::remove_file(p);
        }

        let meta = match result {
            Ok(m) => m,
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(e);
            }
        };

        let mut guard = self.dicts.write().unwrap();
        if let Some(old_id) = replace {
            return self.swap_in(&mut guard, &old_id, &dir).inspect_err(|_| {
                let _ = fs::remove_dir_all(&dir);
            });
        }
        // The same title, else the same update URL (a newer revision of an
        // updatable dictionary often has a new title).
        let existing_pos = guard
            .iter()
            .position(|d| d.meta.title == meta.title)
            .or_else(|| {
                (!meta.index_url.is_empty())
                    .then(|| {
                        guard
                            .iter()
                            .position(|d| d.meta.index_url == meta.index_url)
                    })
                    .flatten()
            });
        let enabled = existing_pos.is_none_or(|p| guard[p].enabled);
        let loaded = LoadedDict::open(&dir, enabled)?;
        let pos = if let Some(p) = existing_pos {
            let old = std::mem::replace(&mut guard[p], loaded);
            let old_id = old.meta.id.clone();
            drop(old);
            self.block_cache.lock().unwrap().evict_dict(&old_id);
            let _ = fs::remove_dir_all(self.root.join(&old_id));
            p
        } else {
            guard.push(loaded);
            guard.len() - 1
        };
        save_manifest(&self.root, &guard)?;
        Ok(guard[pos].info(pos))
    }

    /// Put the dictionary built in `staged` (under `id`) in place of `id`, at
    /// its place and with its on/off state. On failure the old one stays.
    fn swap_in(
        &self,
        guard: &mut Vec<LoadedDict>,
        id: &str,
        staged: &Path,
    ) -> Result<DictInfo, DictError> {
        let pos = guard
            .iter()
            .position(|d| d.meta.id == id)
            .ok_or_else(|| DictError::msg("The dictionary was removed during the update."))?;
        let enabled = guard[pos].enabled;
        let live = self.root.join(id);
        let old = old_dir(&self.root, id);
        let _ = fs::remove_dir_all(&old);
        drop(guard.remove(pos)); // Unmap before moving its folder.
        self.block_cache.lock().unwrap().evict_dict(id);
        let swapped = fs::rename(&live, &old).and_then(|_| {
            fs::rename(staged, &live).inspect_err(|_| {
                let _ = fs::rename(&old, &live);
            })
        });
        let opened = swapped
            .map_err(|e| DictError::msg(e.to_string()))
            .and_then(|_| LoadedDict::open(&live, enabled));
        match opened {
            Ok(d) => {
                guard.insert(pos, d);
                let _ = fs::remove_dir_all(&old);
                save_manifest(&self.root, guard)?;
                Ok(guard[pos].info(pos))
            }
            Err(e) => {
                if old.exists() {
                    let _ = fs::remove_dir_all(&live);
                    let _ = fs::rename(&old, &live);
                }
                if let Ok(d) = LoadedDict::open(&live, enabled) {
                    guard.insert(pos, d);
                }
                let _ = save_manifest(&self.root, guard);
                Err(e)
            }
        }
    }
}

/// Where the replaced revision of `id` waits while an update is swapped in.
fn old_dir(root: &Path, id: &str) -> PathBuf {
    root.join(format!(".old-{id}"))
}

/// After a crash during an update: put back an old revision whose folder was
/// moved aside, and remove left-over update folders.
fn recover_updates(root: &Path, ids: &[String]) {
    for id in ids {
        let old = old_dir(root, id);
        if old.exists() && !root.join(id).join("meta.json").exists() {
            let _ = fs::remove_dir_all(root.join(id));
            let _ = fs::rename(&old, root.join(id));
        }
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(".update-") || name.starts_with(".old-") {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
}

fn save_manifest(root: &Path, dicts: &[LoadedDict]) -> Result<(), DictError> {
    let entries = dicts
        .iter()
        .map(|d| ManifestEntry {
            id: d.meta.id.clone(),
            enabled: d.enabled,
        })
        .collect();
    Manifest { entries }.save(root)
}

#[derive(Clone, Copy)]
enum BankKind {
    Term,
    Meta,
}

#[derive(Default)]
struct BankOut {
    terms: Vec<u8>,
    term_keys: Vec<KeyEntry>,
    term_count: u32,
    gloss_bin: Vec<u8>,
    /// (global block_id, local_off in gloss_bin, comp_len, raw_len)
    gloss_blocks: Vec<(u32, u32, u32, u32)>,
    freq: Vec<u8>,
    freq_keys: Vec<KeyEntry>,
    freq_count: u32,
    ipa_count: u32,
    max_len: u32,
}

struct WorkerState<'a> {
    zip_bytes: &'a [u8],
    archive: ZipArchive<Cursor<&'a [u8]>>,
    inflate: Decompress,
    raw_buf: Vec<u8>,
    compressor: zstd::bulk::Compressor<'static>,
    block_buf: Vec<u8>,
    comp_buf: Vec<u8>,
    dedup: FxHashMap<u64, (u32, u32, u32)>,
    scratch_expr: String,
    scratch_reading: String,
    scratch_def_tags: String,
    scratch_term_tags: String,
    scratch_tags: String,
    scratch_rules: String,
}

impl<'a> WorkerState<'a> {
    fn new(zip_bytes: &'a [u8], archive: ZipArchive<Cursor<&'a [u8]>>) -> Self {
        Self {
            zip_bytes,
            archive,
            inflate: Decompress::new(false),
            raw_buf: Vec::new(),
            compressor: zstd::bulk::Compressor::new(ZSTD_COMPRESS_LEVEL).expect("zstd compressor"),
            block_buf: Vec::with_capacity(GLOSS_BLOCK_TARGET + 4096),
            comp_buf: Vec::with_capacity(GLOSS_BLOCK_TARGET + 1024),
            dedup: FxHashMap::default(),
            scratch_expr: String::with_capacity(64),
            scratch_reading: String::with_capacity(64),
            scratch_def_tags: String::with_capacity(32),
            scratch_term_tags: String::with_capacity(32),
            scratch_tags: String::with_capacity(64),
            scratch_rules: String::with_capacity(16),
        }
    }

    fn read_bank(&mut self, index: usize) -> Result<(), DictError> {
        let (method, data_start, comp_size, expected) = {
            let entry = self
                .archive
                .by_index_raw(index)
                .map_err(|e| DictError::msg(e.to_string()))?;
            (
                entry.compression(),
                entry.data_start().map(|v| v as usize),
                entry.compressed_size() as usize,
                entry.size(),
            )
        };
        if expected > MAX_BANK_UNZIPPED {
            return Err(DictError::msg(
                "Dictionary bank exceeds maximum supported size.",
            ));
        }
        let expected_usize = expected as usize;
        self.raw_buf.clear();
        if let Some(comp_slice) =
            data_start.and_then(|start| self.zip_bytes.get(start..start.saturating_add(comp_size)))
        {
            match method {
                zip::CompressionMethod::Stored => {
                    self.raw_buf.extend_from_slice(comp_slice);
                    return Ok(());
                }
                zip::CompressionMethod::Deflated => {
                    self.raw_buf.reserve(expected_usize + 64);
                    self.inflate.reset(false);
                    let mut in_off = 0usize;
                    loop {
                        if self.raw_buf.len() == self.raw_buf.capacity() {
                            self.raw_buf.reserve((expected_usize / 4).max(64 * 1024));
                        }
                        let before_in = self.inflate.total_in();
                        let status = self
                            .inflate
                            .decompress_vec(
                                &comp_slice[in_off..],
                                &mut self.raw_buf,
                                FlushDecompress::Finish,
                            )
                            .map_err(|e| DictError::msg(e.to_string()))?;
                        in_off += (self.inflate.total_in() - before_in) as usize;
                        match status {
                            Status::StreamEnd => return Ok(()),
                            Status::Ok | Status::BufError => {
                                if in_off >= comp_slice.len()
                                    && self.raw_buf.len() >= expected_usize
                                {
                                    return Ok(());
                                }
                                self.raw_buf.reserve(64 * 1024);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut entry = self
            .archive
            .by_index(index)
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.raw_buf.reserve(expected_usize);
        entry
            .read_to_end(&mut self.raw_buf)
            .map_err(|e| DictError::msg(e.to_string()))?;
        Ok(())
    }
}

fn flush_gloss_block(
    block_buf: &mut Vec<u8>,
    comp_buf: &mut Vec<u8>,
    compressor: &mut zstd::bulk::Compressor<'static>,
    block_id: u32,
    out: &mut BankOut,
) -> Result<(), DictError> {
    if block_buf.is_empty() {
        return Ok(());
    }
    let raw_len = block_buf.len() as u32;
    comp_buf.clear();
    comp_buf.reserve(zstd::zstd_safe::compress_bound(block_buf.len()));
    compressor
        .compress_to_buffer(block_buf, comp_buf)
        .map_err(|e| DictError::msg(e.to_string()))?;
    let local_off = out.gloss_bin.len() as u32;
    let comp_len = comp_buf.len() as u32;
    out.gloss_bin.extend_from_slice(comp_buf);
    out.gloss_blocks
        .push((block_id, local_off, comp_len, raw_len));
    block_buf.clear();
    Ok(())
}

fn worker_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .saturating_sub(1)
        .clamp(2, 8)
}

fn build_dictionary_dir(zip_bytes: &[u8], dir: &Path, id: &str) -> Result<DictMeta, DictError> {
    let timing = std::env::var_os("HANSTAT_DICT_TIMING").is_some();
    let t_start = std::time::Instant::now();
    fs::create_dir_all(dir).map_err(|e| DictError::msg(e.to_string()))?;
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|_| DictError::msg("Could not open this ZIP archive as a Yomitan dictionary."))?;

    let mut index_entry: Option<usize> = None;
    let mut css_entry: Option<usize> = None;
    let mut banks: Vec<(usize, BankKind)> = Vec::new();
    for i in 0..archive.len() {
        let Some(Ok(full_name)) = archive.name_for_index(i) else {
            continue;
        };
        if full_name.ends_with('/') {
            continue;
        }
        let name = full_name.rsplit('/').next().unwrap_or(full_name.as_ref());
        if name == "index.json" {
            index_entry = Some(i);
        } else if name == "styles.css" {
            css_entry = Some(i);
        } else if name.starts_with("term_bank_") && name.ends_with(".json") {
            banks.push((i, BankKind::Term));
        } else if name.starts_with("term_meta_bank_") && name.ends_with(".json") {
            banks.push((i, BankKind::Meta));
        }
    }

    let idx_i = index_entry.ok_or_else(|| {
        DictError::msg("This ZIP file is not a valid Yomitan dictionary (missing index.json).")
    })?;
    let mut idx_bytes = Vec::new();
    archive
        .by_index(idx_i)
        .map_err(|e| DictError::msg(e.to_string()))?
        .read_to_end(&mut idx_bytes)
        .map_err(|e| DictError::msg(e.to_string()))?;
    let idx_val: Value = serde_json::from_slice(strip_bom(&idx_bytes))
        .map_err(|_| DictError::msg("Invalid index.json in Yomitan dictionary."))?;
    let title = idx_val
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| DictError::msg("Yomitan index.json is missing a title."))?
        .to_string();
    let revision = idx_val
        .get("revision")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let author = idx_val
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let source_language = idx_val
        .get("sourceLanguage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let index_url = idx_val
        .get("indexUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .unwrap_or("")
        .to_string();
    let download_url = idx_val
        .get("downloadUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .unwrap_or("")
        .to_string();

    if banks.is_empty() {
        return Err(DictError::msg(
            "This Yomitan dictionary contains no term or frequency entries.",
        ));
    }

    // The popup draws with the simple rules of the dictionary's stylesheet.
    if let Some(i) = css_entry
        && let Ok(f) = archive.by_index(i)
        && f.size() <= 256 * 1024
    {
        let mut css = Vec::new();
        if f.take(256 * 1024).read_to_end(&mut css).is_ok() {
            fs::write(dir.join("styles.css"), css).map_err(|e| DictError::msg(e.to_string()))?;
        }
    }

    let t_scan = t_start.elapsed();

    let n_threads = worker_threads().min(banks.len()).max(1);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n_threads)
        .thread_name(|i| format!("dict-import-{i}"))
        .build()
        .map_err(|e| DictError::msg(e.to_string()))?;

    let mut terms_writer =
        File::create(dir.join("terms.bin")).map_err(|e| DictError::msg(e.to_string()))?;
    let mut gloss_writer =
        File::create(dir.join("gloss.bin")).map_err(|e| DictError::msg(e.to_string()))?;
    let mut freq_writer = BufWriter::with_capacity(
        512 * 1024,
        File::create(dir.join("freq.bin")).map_err(|e| DictError::msg(e.to_string()))?,
    );

    let next_block = AtomicU32::new(0);
    let stop = AtomicBool::new(false);
    let (send, recv) = std::sync::mpsc::sync_channel::<Result<BankOut, DictError>>(n_threads * 2);

    let term_bank_count = banks
        .iter()
        .filter(|(_, k)| matches!(k, BankKind::Term))
        .count();
    let mut term_keys: Vec<KeyEntry> =
        Vec::with_capacity(term_bank_count.saturating_mul(10_240).min(8_000_000));
    let mut freq_keys: Vec<KeyEntry> = Vec::new();
    let mut gloss_idx: Vec<GlossIdxEntry> = Vec::new();
    let mut terms_off: u64 = 0;
    let mut gloss_off: u64 = 0;
    let mut freq_off: u64 = 0;
    let mut term_count: u32 = 0;
    let mut freq_count: u32 = 0;
    let mut ipa_count: u32 = 0;
    let mut max_len: u32 = 0;
    let mut failed: Option<DictError> = None;

    std::thread::scope(|scope| {
        let archive_clone = archive.clone();
        let next_block_ref = &next_block;
        let stop_ref = &stop;
        let banks_ref = &banks;
        let pool_ref = &pool;
        scope.spawn(move || {
            pool_ref.install(|| {
                banks_ref.par_iter().for_each_init(
                    || WorkerState::new(zip_bytes, archive_clone.clone()),
                    |state, &(bank_idx, kind)| {
                        if stop_ref.load(Relaxed) {
                            return;
                        }
                        let res = process_bank(state, bank_idx, kind, next_block_ref);
                        if res.is_err() {
                            stop_ref.store(true, Relaxed);
                        }
                        let _ = send.send(res);
                    },
                );
            });
            drop(send);
        });

        for item in recv {
            let bank = match item {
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
            if !bank.terms.is_empty() {
                if let Err(e) = terms_writer.write_all(&bank.terms) {
                    failed.get_or_insert_with(|| DictError::msg(e.to_string()));
                    stop.store(true, Relaxed);
                    continue;
                }
                term_keys.reserve(bank.term_keys.len());
                for k in bank.term_keys {
                    term_keys.push(KeyEntry {
                        hash: k.hash,
                        off: k.off + terms_off,
                    });
                }
                terms_off += bank.terms.len() as u64;
                term_count = term_count.saturating_add(bank.term_count);
            }
            if !bank.gloss_bin.is_empty() {
                if let Err(e) = gloss_writer.write_all(&bank.gloss_bin) {
                    failed.get_or_insert_with(|| DictError::msg(e.to_string()));
                    stop.store(true, Relaxed);
                    continue;
                }
                for (block_id, local_off, comp_len, raw_len) in bank.gloss_blocks {
                    let idx = block_id as usize;
                    if gloss_idx.len() <= idx {
                        gloss_idx.resize(idx + 1, GlossIdxEntry::default());
                    }
                    gloss_idx[idx] = GlossIdxEntry {
                        file_off: gloss_off + u64::from(local_off),
                        comp_len,
                        raw_len,
                    };
                }
                gloss_off += bank.gloss_bin.len() as u64;
            }
            if !bank.freq.is_empty() {
                if let Err(e) = freq_writer.write_all(&bank.freq) {
                    failed.get_or_insert_with(|| DictError::msg(e.to_string()));
                    stop.store(true, Relaxed);
                    continue;
                }
                freq_keys.reserve(bank.freq_keys.len());
                for k in bank.freq_keys {
                    freq_keys.push(KeyEntry {
                        hash: k.hash,
                        off: k.off + freq_off,
                    });
                }
                freq_off += bank.freq.len() as u64;
                freq_count = freq_count.saturating_add(bank.freq_count);
                ipa_count = ipa_count.saturating_add(bank.ipa_count);
            }
            if bank.max_len > max_len {
                max_len = bank.max_len;
            }
        }
    });

    if let Some(err) = failed {
        return Err(err);
    }

    terms_writer
        .flush()
        .map_err(|e| DictError::msg(e.to_string()))?;
    gloss_writer
        .flush()
        .map_err(|e| DictError::msg(e.to_string()))?;
    freq_writer
        .flush()
        .map_err(|e| DictError::msg(e.to_string()))?;
    drop((terms_writer, gloss_writer, freq_writer));

    write_gloss_idx(dir, &gloss_idx)?;
    drop(gloss_idx);

    if term_count == 0 && freq_count == 0 {
        return Err(DictError::msg(
            "This Yomitan dictionary contains no term or frequency entries.",
        ));
    }

    let t_banks = t_start.elapsed();

    pool.install(|| {
        rayon::join(
            || {
                if term_keys.len() >= 16_384 {
                    term_keys.par_sort_unstable();
                } else {
                    term_keys.sort_unstable();
                }
            },
            || {
                if freq_keys.len() >= 16_384 {
                    freq_keys.par_sort_unstable();
                } else {
                    freq_keys.sort_unstable();
                }
            },
        );
    });
    if !term_keys.is_empty() {
        write_index_and_bloom(dir, "keys", &term_keys)?;
    }
    if !freq_keys.is_empty() {
        write_index_and_bloom(dir, "freq", &freq_keys)?;
    }
    let t_idx = t_start.elapsed();

    if timing {
        eprintln!(
            "TIMING {title}: total={:.0}ms scan={:.0}ms banks={:.0}ms sort+idx={:.0}ms terms={term_count} freqs={freq_count} threads={n_threads}",
            t_idx.as_secs_f64() * 1000.0,
            t_scan.as_secs_f64() * 1000.0,
            (t_banks - t_scan).as_secs_f64() * 1000.0,
            (t_idx - t_banks).as_secs_f64() * 1000.0,
        );
    }

    let bytes = dir_size(dir);
    let meta = DictMeta {
        version: STORE_VERSION,
        id: id.to_string(),
        title,
        revision,
        author,
        source_language,
        index_url,
        download_url,
        term_count,
        freq_count,
        ipa_count,
        max_len: max_len.clamp(1, 128),
        bytes,
    };
    let meta_json = serde_json::to_vec_pretty(&meta).map_err(|e| DictError::msg(e.to_string()))?;
    fs::write(dir.join("meta.json"), meta_json).map_err(|e| DictError::msg(e.to_string()))?;
    Ok(meta)
}

fn process_bank(
    state: &mut WorkerState<'_>,
    bank_idx: usize,
    kind: BankKind,
    next_block: &AtomicU32,
) -> Result<BankOut, DictError> {
    state.read_bank(bank_idx)?;
    match kind {
        BankKind::Term => parse_term_bank_fast(state, next_block),
        BankKind::Meta => Ok(parse_meta_bank_fast(&state.raw_buf)),
    }
}

fn write_gloss_idx(dir: &Path, entries: &[GlossIdxEntry]) -> Result<(), DictError> {
    let mut file =
        File::create(dir.join("gloss.idx")).map_err(|e| DictError::msg(e.to_string()))?;
    if entries.is_empty() {
        return Ok(());
    }
    #[cfg(target_endian = "little")]
    {
        // Safety: GlossIdxEntry is #[repr(C)] (u64, u32, u32) = 16 bytes with no padding.
        let bytes = unsafe {
            std::slice::from_raw_parts(entries.as_ptr().cast::<u8>(), entries.len() * 16)
        };
        file.write_all(bytes)
            .map_err(|e| DictError::msg(e.to_string()))
    }
    #[cfg(not(target_endian = "little"))]
    {
        let mut w = BufWriter::with_capacity(256 * 1024, file);
        for e in entries {
            w.write_all(&e.file_off.to_le_bytes())
                .map_err(|e| DictError::msg(e.to_string()))?;
            w.write_all(&e.comp_len.to_le_bytes())
                .map_err(|e| DictError::msg(e.to_string()))?;
            w.write_all(&e.raw_len.to_le_bytes())
                .map_err(|e| DictError::msg(e.to_string()))?;
        }
        w.flush().map_err(|e| DictError::msg(e.to_string()))
    }
}

fn write_index_and_bloom(dir: &Path, prefix: &str, keys: &[KeyEntry]) -> Result<(), DictError> {
    let mut bloom = Bloom::with_keys(keys.len());
    let mut prev_h = u64::MAX;
    for k in keys {
        if k.hash != prev_h {
            bloom.insert(k.hash);
            prev_h = k.hash;
        }
    }

    let mut idx = File::create(dir.join(format!("{prefix}.idx")))
        .map_err(|e| DictError::msg(e.to_string()))?;
    #[cfg(target_endian = "little")]
    {
        // Safety: KeyEntry is #[repr(C)] (u64, u64) = 16 bytes with no padding.
        let bytes =
            unsafe { std::slice::from_raw_parts(keys.as_ptr().cast::<u8>(), keys.len() * 16) };
        idx.write_all(bytes)
            .map_err(|e| DictError::msg(e.to_string()))?;
    }
    #[cfg(not(target_endian = "little"))]
    {
        let mut w = BufWriter::with_capacity(512 * 1024, idx);
        for k in keys {
            w.write_all(&k.hash.to_le_bytes())
                .map_err(|e| DictError::msg(e.to_string()))?;
            w.write_all(&k.off.to_le_bytes())
                .map_err(|e| DictError::msg(e.to_string()))?;
        }
        w.flush().map_err(|e| DictError::msg(e.to_string()))?;
    }
    bloom.write_to(&dir.join(format!("{prefix}.bloom")))
}

// ---------------------------------------------------------------------------
// Zero-allocation byte-level Yomitan JSON scanner
// ---------------------------------------------------------------------------

#[inline]
fn skip_ws(b: &[u8], pos: &mut usize) {
    let mut p = *pos;
    if p < b.len() && b[p] > b' ' {
        return;
    }
    while p < b.len() && matches!(b[p], b' ' | b'\t' | b'\r' | b'\n') {
        p += 1;
    }
    *pos = p;
}

#[inline]
fn skip_json_string(b: &[u8], pos: &mut usize) -> bool {
    let mut p = *pos;
    if p >= b.len() || b[p] != b'"' {
        return false;
    }
    if p + 1 < b.len() && b[p + 1] == b'"' {
        *pos = p + 2;
        return true;
    }
    p += 1;
    loop {
        match memchr::memchr2(b'"', b'\\', &b[p..]) {
            Some(rel) => {
                p += rel;
                if b[p] == b'"' {
                    *pos = p + 1;
                    return true;
                }
                // Backslash escape: skip '\' and escaped byte.
                p += 2;
                if p > b.len() {
                    return false;
                }
            }
            None => return false,
        }
    }
}

fn skip_json_value(b: &[u8], pos: &mut usize) -> bool {
    skip_ws(b, pos);
    let p = *pos;
    if p >= b.len() {
        return false;
    }
    match b[p] {
        b'"' => skip_json_string(b, pos),
        b'[' | b'{' => skip_json_compound(b, pos),
        _ => {
            let mut q = p;
            while q < b.len() && !matches!(b[q], b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}')
            {
                q += 1;
            }
            if q > p {
                *pos = q;
                true
            } else {
                false
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn neon_movemask64(
    v0: std::arch::aarch64::uint8x16_t,
    v1: std::arch::aarch64::uint8x16_t,
    v2: std::arch::aarch64::uint8x16_t,
    v3: std::arch::aarch64::uint8x16_t,
    bit_mask: std::arch::aarch64::uint8x16_t,
) -> u64 {
    use std::arch::aarch64::*;
    unsafe {
        let t0 = vandq_u8(v0, bit_mask);
        let t1 = vandq_u8(v1, bit_mask);
        let t2 = vandq_u8(v2, bit_mask);
        let t3 = vandq_u8(v3, bit_mask);
        let p0 = vpaddq_u8(t0, t1);
        let p1 = vpaddq_u8(t2, t3);
        let q = vpaddq_u8(p0, p1);
        let m = vpaddq_u8(q, q);
        vgetq_lane_u64(vreinterpretq_u64_u8(m), 0)
    }
}

fn skip_json_compound(b: &[u8], pos: &mut usize) -> bool {
    let mut p = *pos + 1;
    let mut depth = 1usize;

    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        let mut prev_escaped = 0u64;
        let mut prev_in_string = 0u64;
        let len = b.len();

        // Safety: NEON is mandatory on all aarch64 targets; loop bounds guarantee p + 64 <= len.
        unsafe {
            const BIT_MASK: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
            let bit_mask = vld1q_u8(BIT_MASK.as_ptr());
            let v_quote = vdupq_n_u8(b'"');
            let v_bs = vdupq_n_u8(b'\\');
            let v_df = vdupq_n_u8(0xDF);
            let v_open = vdupq_n_u8(0x5B); // '[' & 0xDF == '{' & 0xDF == 0x5B
            let v_close = vdupq_n_u8(0x5D); // ']' & 0xDF == '}' & 0xDF == 0x5D

            while p + 64 <= len {
                let ptr = b.as_ptr().add(p);
                let v0 = vld1q_u8(ptr);
                let v1 = vld1q_u8(ptr.add(16));
                let v2 = vld1q_u8(ptr.add(32));
                let v3 = vld1q_u8(ptr.add(48));

                let raw_quotes = neon_movemask64(
                    vceqq_u8(v0, v_quote),
                    vceqq_u8(v1, v_quote),
                    vceqq_u8(v2, v_quote),
                    vceqq_u8(v3, v_quote),
                    bit_mask,
                );
                let backslashes = neon_movemask64(
                    vceqq_u8(v0, v_bs),
                    vceqq_u8(v1, v_bs),
                    vceqq_u8(v2, v_bs),
                    vceqq_u8(v3, v_bs),
                    bit_mask,
                );
                let m0 = vandq_u8(v0, v_df);
                let m1 = vandq_u8(v1, v_df);
                let m2 = vandq_u8(v2, v_df);
                let m3 = vandq_u8(v3, v_df);
                let raw_opens = neon_movemask64(
                    vceqq_u8(m0, v_open),
                    vceqq_u8(m1, v_open),
                    vceqq_u8(m2, v_open),
                    vceqq_u8(m3, v_open),
                    bit_mask,
                );
                let raw_closes = neon_movemask64(
                    vceqq_u8(m0, v_close),
                    vceqq_u8(m1, v_close),
                    vceqq_u8(m2, v_close),
                    vceqq_u8(m3, v_close),
                    bit_mask,
                );

                let escaped = if (backslashes | prev_escaped) == 0 {
                    0u64
                } else {
                    let mut m = if prev_escaped != 0 {
                        backslashes & !1u64
                    } else {
                        backslashes
                    };
                    let mut esc = prev_escaped;
                    let mut next_prev = 0u64;
                    while m != 0 {
                        let i = m.trailing_zeros();
                        if i == 63 {
                            next_prev = 1;
                            break;
                        }
                        esc |= 1u64 << (i + 1);
                        m &= !(3u64 << i);
                    }
                    prev_escaped = next_prev;
                    esc
                };

                let quotes = raw_quotes & !escaped;
                let mut in_str = quotes ^ (quotes << 1);
                in_str ^= in_str << 2;
                in_str ^= in_str << 4;
                in_str ^= in_str << 8;
                in_str ^= in_str << 16;
                in_str ^= in_str << 32;
                in_str ^= prev_in_string;
                prev_in_string = ((in_str as i64) >> 63) as u64;

                let opens = raw_opens & !in_str;
                let closes = raw_closes & !in_str;
                let n_close = closes.count_ones() as usize;
                if depth > n_close {
                    depth = depth + opens.count_ones() as usize - n_close;
                    p += 64;
                    continue;
                }
                let mut brackets = opens | closes;
                while brackets != 0 {
                    let bit = brackets.trailing_zeros() as usize;
                    if (opens & (1u64 << bit)) != 0 {
                        depth += 1;
                    } else {
                        depth -= 1;
                        if depth == 0 {
                            *pos = p + bit + 1;
                            return true;
                        }
                    }
                    brackets &= brackets - 1;
                }
                p += 64;
            }
        }

        // Scalar tail preserving (depth, prev_in_string, prev_escaped).
        let mut in_str = prev_in_string != 0;
        let mut esc = prev_escaped != 0;
        while p < len && depth > 0 {
            let c = b[p];
            if in_str {
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    in_str = false;
                }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'[' | b'{' => depth += 1,
                    b']' | b'}' => depth -= 1,
                    _ => {}
                }
            }
            p += 1;
        }
        if depth == 0 {
            *pos = p;
            true
        } else {
            false
        }
    }

    #[cfg(not(target_arch = "aarch64"))]
    {
        while p < b.len() && depth > 0 {
            match b[p] {
                b'"' => {
                    p += 1;
                    loop {
                        match memchr::memchr2(b'"', b'\\', &b[p..]) {
                            Some(rel) => {
                                p += rel;
                                if b[p] == b'"' {
                                    p += 1;
                                    break;
                                }
                                p += 2;
                                if p > b.len() {
                                    return false;
                                }
                            }
                            None => return false,
                        }
                    }
                }
                b'[' | b'{' => {
                    depth += 1;
                    p += 1;
                }
                b']' | b'}' => {
                    depth -= 1;
                    p += 1;
                }
                _ => {
                    p += 1;
                }
            }
        }
        if depth == 0 {
            *pos = p;
            true
        } else {
            false
        }
    }
}

fn parse_hex4(b: &[u8]) -> Option<u16> {
    if b.len() < 4 {
        return None;
    }
    let mut val = 0u16;
    for &c in &b[..4] {
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u16,
            b'a'..=b'f' => (c - b'a' + 10) as u16,
            b'A'..=b'F' => (c - b'A' + 10) as u16,
            _ => return None,
        };
        val = (val << 4) | d;
    }
    Some(val)
}

/// Parses a JSON string with zero allocations when unescaped; falls back to `scratch` on escapes.
/// Also tolerates null/numbers/other JSON types by returning `""`.
fn parse_json_str<'a>(b: &'a [u8], pos: &mut usize, scratch: &'a mut String) -> Option<&'a str> {
    skip_ws(b, pos);
    let mut p = *pos;
    if p >= b.len() {
        return None;
    }
    if b[p] != b'"' {
        if b[p..].starts_with(b"null") {
            *pos = p + 4;
            return Some("");
        }
        let start = p;
        if !skip_json_value(b, pos) {
            return None;
        }
        if matches!(b[start], b'-' | b'0'..=b'9') {
            return std::str::from_utf8(&b[start..*pos]).ok();
        }
        return Some("");
    }
    if p + 1 < b.len() && b[p + 1] == b'"' {
        *pos = p + 2;
        return Some("");
    }
    p += 1;
    let start = p;
    match memchr::memchr2(b'"', b'\\', &b[start..]) {
        Some(rel) if b[start + rel] == b'"' => {
            *pos = start + rel + 1;
            std::str::from_utf8(&b[start..start + rel]).ok()
        }
        Some(rel) => {
            scratch.clear();
            if rel > 0 {
                scratch.push_str(std::str::from_utf8(&b[start..start + rel]).ok()?);
            }
            p = start + rel;
            loop {
                if p >= b.len() {
                    return None;
                }
                match b[p] {
                    b'"' => {
                        *pos = p + 1;
                        return Some(scratch.as_str());
                    }
                    b'\\' => {
                        p += 1;
                        if p >= b.len() {
                            return None;
                        }
                        match b[p] {
                            b'"' => {
                                scratch.push('"');
                                p += 1;
                            }
                            b'\\' => {
                                scratch.push('\\');
                                p += 1;
                            }
                            b'/' => {
                                scratch.push('/');
                                p += 1;
                            }
                            b'b' => {
                                scratch.push('\u{0008}');
                                p += 1;
                            }
                            b'f' => {
                                scratch.push('\u{000C}');
                                p += 1;
                            }
                            b'n' => {
                                scratch.push('\n');
                                p += 1;
                            }
                            b'r' => {
                                scratch.push('\r');
                                p += 1;
                            }
                            b't' => {
                                scratch.push('\t');
                                p += 1;
                            }
                            b'u' => {
                                p += 1;
                                let u1 = parse_hex4(&b[p..])?;
                                p += 4;
                                if (0xD800..=0xDBFF).contains(&u1)
                                    && b.get(p..p + 2) == Some(b"\\u")
                                    && let Some(u2) = parse_hex4(&b[p + 2..])
                                    && (0xDC00..=0xDFFF).contains(&u2)
                                {
                                    p += 6;
                                    let cp = 0x10000
                                        + (((u1 as u32 - 0xD800) << 10) | (u2 as u32 - 0xDC00));
                                    scratch.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                } else {
                                    scratch.push(char::from_u32(u1 as u32).unwrap_or('\u{FFFD}'));
                                }
                            }
                            other => {
                                scratch.push(other as char);
                                p += 1;
                            }
                        }
                    }
                    _ => {
                        let chunk_start = p;
                        let next_rel = memchr::memchr2(b'"', b'\\', &b[chunk_start..])?;
                        scratch.push_str(
                            std::str::from_utf8(&b[chunk_start..chunk_start + next_rel]).ok()?,
                        );
                        p = chunk_start + next_rel;
                    }
                }
            }
        }
        None => None,
    }
}

fn parse_json_i32(b: &[u8], pos: &mut usize) -> Option<i32> {
    skip_ws(b, pos);
    let mut p = *pos;
    if p >= b.len() {
        return None;
    }
    if b[p] == b'"' {
        let start = p + 1;
        if !skip_json_string(b, pos) {
            return None;
        }
        let inner = std::str::from_utf8(&b[start..*pos - 1]).ok()?.trim();
        return Some(inner.parse::<i32>().unwrap_or(0));
    }
    let start = p;
    if b[p] == b'-' {
        p += 1;
    }
    let mut val: i64 = 0;
    let mut saw_digit = false;
    while p < b.len() && b[p].is_ascii_digit() {
        val = val.saturating_mul(10).saturating_add((b[p] - b'0') as i64);
        p += 1;
        saw_digit = true;
    }
    if saw_digit
        && (p >= b.len() || matches!(b[p], b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n'))
    {
        *pos = p;
        let signed = if b[start] == b'-' { -val } else { val };
        return Some(signed as i32);
    }
    // Float / scientific / null fallback.
    if !skip_json_value(b, pos) {
        return None;
    }
    let s = std::str::from_utf8(&b[start..*pos]).ok()?.trim();
    Some(s.parse::<f64>().map(|f| f as i32).unwrap_or(0))
}

#[inline]
fn is_trivially_empty_glossary(raw: &[u8]) -> bool {
    let mut s = raw;
    while let Some((&first, rest)) = s.split_first() {
        if matches!(first, b' ' | b'\t' | b'\r' | b'\n') {
            s = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = s.split_last() {
        if matches!(last, b' ' | b'\t' | b'\r' | b'\n') {
            s = rest;
        } else {
            break;
        }
    }
    matches!(s, b"" | b"[]" | b"[\"\"]" | b"\"\"" | b"null")
}

fn parse_term_bank_fast(
    state: &mut WorkerState<'_>,
    next_block: &AtomicU32,
) -> Result<BankOut, DictError> {
    let raw_len = state.raw_buf.len();
    let est_rows = (raw_len / 256).clamp(64, 65_536);
    let mut out = BankOut {
        terms: Vec::with_capacity(est_rows * 48),
        term_keys: Vec::with_capacity(est_rows),
        gloss_bin: Vec::with_capacity(raw_len / 6),
        ..Default::default()
    };
    state.block_buf.clear();
    state.dedup.clear();

    let mut cur_block_id: Option<u32> = None;
    let mut last_gloss_key: u64 = 0;
    let mut last_gloss_loc: Option<(u32, u32, u32)> = None;

    // Detach raw_buf briefly so we can borrow slices of it while mutating other WorkerState fields.
    let raw_buf = std::mem::take(&mut state.raw_buf);
    let b = strip_bom(&raw_buf);
    let mut pos = 0usize;
    skip_ws(b, &mut pos);
    if b.get(pos) != Some(&b'[') {
        state.raw_buf = raw_buf;
        return Ok(out);
    }
    pos += 1;

    let result: Result<(), DictError> = (|| {
        loop {
            skip_ws(b, &mut pos);
            match b.get(pos) {
                Some(&b']') | None => break,
                Some(&b',') => {
                    pos += 1;
                    continue;
                }
                Some(&b'[') => {
                    pos += 1;
                }
                Some(_) => {
                    if !skip_json_value(b, &mut pos) {
                        break;
                    }
                    continue;
                }
            }

            // Column 0: expression
            let Some(expr_raw) = parse_json_str(b, &mut pos, &mut state.scratch_expr) else {
                break;
            };
            let expr = expr_raw.trim();

            // Helper to advance past ',' before next element; returns false if row ended at ']'.
            let next_col = |pos: &mut usize| -> bool {
                skip_ws(b, pos);
                if b.get(*pos) == Some(&b',') {
                    *pos += 1;
                    true
                } else {
                    false
                }
            };

            let mut reading = "";
            let mut def_tags = "";
            let mut score = 0i32;
            let mut gloss_range: Option<(usize, usize)> = None;
            let mut term_tags = "";
            let mut rules = "";

            if next_col(&mut pos) {
                // Column 1: reading
                if let Some(r) = parse_json_str(b, &mut pos, &mut state.scratch_reading) {
                    reading = r.trim();
                }
                if next_col(&mut pos) {
                    // Column 2: definitionTags
                    if let Some(dt) = parse_json_str(b, &mut pos, &mut state.scratch_def_tags) {
                        def_tags = dt.trim();
                    }
                    if next_col(&mut pos) {
                        // Column 3: rules (Korean deinflection checks them)
                        let at = pos;
                        if let Some(r) = parse_json_str(b, &mut pos, &mut state.scratch_rules) {
                            rules = r.trim();
                        } else {
                            pos = at;
                            if !skip_json_value(b, &mut pos) {
                                break;
                            }
                        }
                        if next_col(&mut pos) {
                            // Column 4: score
                            score = parse_json_i32(b, &mut pos).unwrap_or(0);
                            if next_col(&mut pos) {
                                // Column 5: glossary (captured raw!)
                                skip_ws(b, &mut pos);
                                let g_start = pos;
                                if !skip_json_value(b, &mut pos) {
                                    break;
                                }
                                gloss_range = Some((g_start, pos));
                                if next_col(&mut pos) {
                                    // Column 6: sequence (skipped)
                                    if !skip_json_value(b, &mut pos) {
                                        break;
                                    }
                                    if next_col(&mut pos) {
                                        // Column 7: termTags
                                        if let Some(tt) = parse_json_str(
                                            b,
                                            &mut pos,
                                            &mut state.scratch_term_tags,
                                        ) {
                                            term_tags = tt.trim();
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Skip any remaining columns until row ']'.
            loop {
                skip_ws(b, &mut pos);
                match b.get(pos) {
                    Some(&b']') => {
                        pos += 1;
                        break;
                    }
                    Some(&b',') => {
                        pos += 1;
                        if !skip_json_value(b, &mut pos) {
                            break;
                        }
                    }
                    _ => break,
                }
            }

            if expr.is_empty() {
                continue;
            }
            let Some((g_start, g_end)) = gloss_range else {
                continue;
            };
            let gloss_bytes = &b[g_start..g_end];
            if gloss_bytes.len() > MAX_RAW_GLOSS_BYTES || is_trivially_empty_glossary(gloss_bytes) {
                continue;
            }

            // Deduplicate identical glossaries within the bank (consecutive fast path + FxHashMap).
            let g_key = xxh64::xxh64(gloss_bytes, gloss_bytes.len() as u64);
            let (block, off, len) = if let Some(loc) = last_gloss_loc
                && g_key == last_gloss_key
            {
                loc
            } else if let Some(&loc) = state.dedup.get(&g_key) {
                last_gloss_key = g_key;
                last_gloss_loc = Some(loc);
                loc
            } else {
                if !state.block_buf.is_empty()
                    && state.block_buf.len() + gloss_bytes.len() > GLOSS_BLOCK_TARGET
                    && let Some(bid) = cur_block_id.take()
                {
                    flush_gloss_block(
                        &mut state.block_buf,
                        &mut state.comp_buf,
                        &mut state.compressor,
                        bid,
                        &mut out,
                    )?;
                }
                let bid = *cur_block_id.get_or_insert_with(|| next_block.fetch_add(1, Relaxed));
                let g_off = state.block_buf.len() as u32;
                let g_len = gloss_bytes.len() as u32;
                state.block_buf.extend_from_slice(gloss_bytes);
                let loc = (bid, g_off, g_len);
                state.dedup.insert(g_key, loc);
                last_gloss_key = g_key;
                last_gloss_loc = Some(loc);
                if state.block_buf.len() >= GLOSS_BLOCK_TARGET
                    && let Some(bid) = cur_block_id.take()
                {
                    flush_gloss_block(
                        &mut state.block_buf,
                        &mut state.comp_buf,
                        &mut state.compressor,
                        bid,
                        &mut out,
                    )?;
                }
                loc
            };

            let tags: &str = match (def_tags.is_empty(), term_tags.is_empty()) {
                (true, true) => "",
                (false, true) => def_tags,
                (true, false) => term_tags,
                (false, false) => {
                    state.scratch_tags.clear();
                    state.scratch_tags.push_str(def_tags);
                    state.scratch_tags.push(' ');
                    state.scratch_tags.push_str(term_tags);
                    state.scratch_tags.as_str()
                }
            };

            let rec_off = out.terms.len() as u64;
            put_str_vec(&mut out.terms, expr);
            put_str_vec(&mut out.terms, reading);
            put_str_vec(&mut out.terms, tags);
            out.terms.extend_from_slice(&score.to_le_bytes());
            out.terms.extend_from_slice(&block.to_le_bytes());
            out.terms.extend_from_slice(&off.to_le_bytes());
            out.terms.extend_from_slice(&len.to_le_bytes());
            put_str_vec(&mut out.terms, rules);

            out.term_keys.push(KeyEntry {
                hash: key_hash(expr),
                off: rec_off,
            });
            out.term_count = out.term_count.saturating_add(1);
            let cp_len = expr.chars().count() as u32;
            if cp_len > out.max_len {
                out.max_len = cp_len;
            }
        }

        if let Some(bid) = cur_block_id.take() {
            flush_gloss_block(
                &mut state.block_buf,
                &mut state.comp_buf,
                &mut state.compressor,
                bid,
                &mut out,
            )?;
        }
        Ok(())
    })();

    state.raw_buf = raw_buf;
    result?;
    Ok(out)
}

fn parse_meta_bank_fast(raw: &[u8]) -> BankOut {
    let b = strip_bom(raw);
    let mut pos = 0usize;
    skip_ws(b, &mut pos);
    if b.get(pos) != Some(&b'[') {
        return BankOut::default();
    }
    pos += 1;

    let mut out = BankOut {
        freq: Vec::with_capacity(b.len() / 2),
        freq_keys: Vec::with_capacity(b.len() / 48),
        ..Default::default()
    };
    let mut scratch_expr = String::with_capacity(64);
    let mut scratch_mode = String::with_capacity(16);

    loop {
        skip_ws(b, &mut pos);
        match b.get(pos) {
            Some(&b']') | None => break,
            Some(&b',') => {
                pos += 1;
                continue;
            }
            Some(&b'[') => {
                pos += 1;
            }
            Some(_) => {
                if !skip_json_value(b, &mut pos) {
                    break;
                }
                continue;
            }
        }

        let Some(expr_raw) = parse_json_str(b, &mut pos, &mut scratch_expr) else {
            break;
        };
        let expr = expr_raw.trim();

        skip_ws(b, &mut pos);
        if b.get(pos) != Some(&b',') {
            skip_rest_of_array(b, &mut pos);
            continue;
        }
        pos += 1;

        let Some(mode_raw) = parse_json_str(b, &mut pos, &mut scratch_mode) else {
            break;
        };
        let mode = mode_raw.trim();

        skip_ws(b, &mut pos);
        if b.get(pos) != Some(&b',') {
            skip_rest_of_array(b, &mut pos);
            continue;
        }
        pos += 1;

        skip_ws(b, &mut pos);
        let data_start = pos;
        if !skip_json_value(b, &mut pos) {
            break;
        }
        let data_slice = &b[data_start..pos];
        skip_rest_of_array(b, &mut pos);

        if expr.is_empty() {
            continue;
        }

        match mode {
            "freq" => {
                if let Some((reading, display, value)) = parse_freq_bytes(data_slice)
                    && !display.is_empty()
                {
                    let rec_off = out.freq.len() as u64;
                    put_str_vec(&mut out.freq, expr);
                    put_str_vec(&mut out.freq, &reading);
                    put_str_vec(&mut out.freq, &display);
                    out.freq.extend_from_slice(&value.to_le_bytes());
                    out.freq_keys.push(KeyEntry {
                        hash: key_hash(expr),
                        off: rec_off,
                    });
                    out.freq_count = out.freq_count.saturating_add(1);
                    let cp_len = expr.chars().count() as u32;
                    if cp_len > out.max_len {
                        out.max_len = cp_len;
                    }
                }
            }
            "ipa" => {
                if let Some((reading, display)) = parse_ipa_bytes(data_slice)
                    && !display.is_empty()
                {
                    let rec_off = out.freq.len() as u64;
                    put_str_vec(&mut out.freq, expr);
                    put_str_vec(&mut out.freq, &reading);
                    put_str_vec(&mut out.freq, &display);
                    out.freq
                        .extend_from_slice(&IPA_VALUE_SENTINEL.to_le_bytes());
                    out.freq_keys.push(KeyEntry {
                        hash: key_hash(expr),
                        off: rec_off,
                    });
                    out.freq_count = out.freq_count.saturating_add(1);
                    out.ipa_count = out.ipa_count.saturating_add(1);
                    let cp_len = expr.chars().count() as u32;
                    if cp_len > out.max_len {
                        out.max_len = cp_len;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn skip_rest_of_array(b: &[u8], pos: &mut usize) {
    loop {
        skip_ws(b, pos);
        match b.get(*pos) {
            Some(&b']') => {
                *pos += 1;
                return;
            }
            Some(&b',') => {
                *pos += 1;
                if !skip_json_value(b, pos) {
                    return;
                }
            }
            _ => return,
        }
    }
}

fn parse_freq_bytes(data: &[u8]) -> Option<(String, String, i32)> {
    // Fast path for bare integer / string frequency values.
    if let Some(&first) = data.first() {
        if first.is_ascii_digit() || first == b'-' {
            let s = std::str::from_utf8(data).ok()?.trim();
            let val = s
                .parse::<i64>()
                .or_else(|_| s.parse::<f64>().map(|f| f as i64))
                .unwrap_or(0) as i32;
            return Some((String::new(), val.to_string(), val));
        }
        if first == b'"' {
            let s: String = serde_json::from_slice(data).ok()?;
            let trimmed = s.trim();
            let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
            let val = digits.parse::<i32>().unwrap_or(0);
            return Some((String::new(), trimmed.to_string(), val));
        }
    }
    let v: Value = serde_json::from_slice(data).ok()?;
    Some(parse_freq_value(&v))
}

fn parse_ipa_bytes(data: &[u8]) -> Option<(String, String)> {
    #[derive(Deserialize)]
    struct IpaObj<'a> {
        #[serde(borrow, default)]
        reading: Option<Cow<'a, str>>,
        #[serde(default)]
        transcriptions: Vec<IpaTrans<'a>>,
    }
    #[derive(Deserialize)]
    struct IpaTrans<'a> {
        #[serde(borrow, default)]
        ipa: Option<Cow<'a, str>>,
    }
    let parsed: IpaObj<'_> = serde_json::from_slice(data).ok()?;
    let mut ipas: Vec<&str> = Vec::new();
    for t in &parsed.transcriptions {
        if let Some(raw) = t.ipa.as_deref() {
            let ipa = raw.trim();
            if !ipa.is_empty() && !ipas.contains(&ipa) {
                ipas.push(ipa);
            }
        }
    }
    let reading = parsed.reading.as_deref().unwrap_or("").trim().to_string();
    Some((reading, ipas.join(" · ")))
}

fn parse_freq_value(v: &Value) -> (String, String, i32) {
    match v {
        Value::Number(n) => {
            let val = n
                .as_i64()
                .or_else(|| n.as_f64().map(|f| f as i64))
                .unwrap_or(0) as i32;
            (String::new(), val.to_string(), val)
        }
        Value::String(s) => {
            let trimmed = s.trim();
            let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
            let val = digits.parse::<i32>().unwrap_or(0);
            (String::new(), trimmed.to_string(), val)
        }
        Value::Object(map) => {
            let reading = map
                .get("reading")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let mut value = map.get("value").map_or(0, value_to_i32);
            let mut display = map
                .get("displayValue")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if let Some(freq) = map.get("frequency") {
                let (_, d, val) = parse_freq_value(freq);
                if display.is_empty() {
                    display = d;
                }
                if value == 0 {
                    value = val;
                }
            }
            if display.is_empty() && value != 0 {
                display = value.to_string();
            }
            (reading, display, value)
        }
        _ => (String::new(), String::new(), 0),
    }
}

// ---------------------------------------------------------------------------
// On-demand structured-content glossary flattener (runs ONLY on lookup hits!)
// ---------------------------------------------------------------------------

struct OptCowStr<'a>(Cow<'a, str>);

impl Default for OptCowStr<'_> {
    fn default() -> Self {
        Self(Cow::Borrowed(""))
    }
}

impl<'de> Deserialize<'de> for OptCowStr<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptCowStr<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional string")
            }
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Borrowed(v)))
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Owned(v.to_string())))
            }
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Owned(v)))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Borrowed("")))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Borrowed("")))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Owned(v.to_string())))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptCowStr(Cow::Owned(v.to_string())))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptCowStr(Cow::Borrowed("")))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptCowStr(Cow::Borrowed("")))
            }
        }
        d.deserialize_any(V)
    }
}

struct GlossArraySeed<'a>(&'a mut String);

impl<'de> DeserializeSeed<'de> for GlossArraySeed<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        struct V<'a>(&'a mut String);
        impl<'de> Visitor<'de> for V<'_> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("glossary array or node")
            }
            fn visit_str<E>(self, v: &str) -> Result<(), E> {
                if self.0.len() < MAX_GLOSS_ENTRY_BYTES {
                    self.0.push_str(v);
                }
                Ok(())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while let Some(()) = seq.next_element_seed(GlossItemSeed(self.0))? {}
                Ok(())
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
                visit_gloss_map(map, self.0, 0)
            }
        }
        d.deserialize_any(V(self.0))
    }
}

struct GlossItemSeed<'a>(&'a mut String);

impl<'de> DeserializeSeed<'de> for GlossItemSeed<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if !self.0.is_empty() && !self.0.ends_with('\n') && self.0.len() < MAX_GLOSS_ENTRY_BYTES {
            self.0.push('\n');
        }
        GlossNodeSeed {
            out: self.0,
            depth: 0,
        }
        .deserialize(d)
    }
}

struct GlossNodeSeed<'a> {
    out: &'a mut String,
    depth: u8,
}

impl<'de> DeserializeSeed<'de> for GlossNodeSeed<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if self.out.len() >= MAX_GLOSS_ENTRY_BYTES {
            return Err(serde::de::Error::custom("gloss_cap"));
        }
        if self.depth > 28 {
            let _: IgnoredAny = Deserialize::deserialize(d)?;
            return Ok(());
        }
        struct V<'a> {
            out: &'a mut String,
            depth: u8,
        }
        impl<'de> Visitor<'de> for V<'_> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("glossary node")
            }
            fn visit_str<E>(self, v: &str) -> Result<(), E> {
                if self.out.len() < MAX_GLOSS_ENTRY_BYTES {
                    self.out.push_str(v);
                }
                Ok(())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq
                    .next_element_seed(GlossNodeSeed {
                        out: self.out,
                        depth: self.depth + 1,
                    })?
                    .is_some()
                {}
                Ok(())
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
                visit_gloss_map(map, self.out, self.depth)
            }
            fn visit_bool<E>(self, _: bool) -> Result<(), E> {
                Ok(())
            }
            fn visit_i64<E>(self, _: i64) -> Result<(), E> {
                Ok(())
            }
            fn visit_u64<E>(self, _: u64) -> Result<(), E> {
                Ok(())
            }
            fn visit_f64<E>(self, _: f64) -> Result<(), E> {
                Ok(())
            }
            fn visit_unit<E>(self) -> Result<(), E> {
                Ok(())
            }
        }
        d.deserialize_any(V {
            out: self.out,
            depth: self.depth,
        })
    }
}

fn visit_gloss_map<'de, A: MapAccess<'de>>(
    mut map: A,
    out: &mut String,
    depth: u8,
) -> Result<(), A::Error> {
    let start_len = out.len();
    let mut skip = false;
    let mut is_br = false;
    let mut is_block = false;
    while let Some(key) = map.next_key::<OptCowStr<'de>>()? {
        match key.0.as_ref() {
            "tag" => {
                let tag = map.next_value::<OptCowStr<'de>>()?.0;
                match tag.as_ref() {
                    "rt" | "rp" => skip = true,
                    "br" => is_br = true,
                    "div" | "p" | "li" | "tr" | "ul" | "ol" => {
                        is_block = true;
                        if !out.is_empty()
                            && !out.ends_with('\n')
                            && out.len() < MAX_GLOSS_ENTRY_BYTES
                        {
                            out.push('\n');
                        }
                    }
                    _ => {}
                }
            }
            "type" => {
                let kind = map.next_value::<OptCowStr<'de>>()?.0;
                if kind.as_ref() == "image" {
                    skip = true;
                }
            }
            "text" => {
                let text = map.next_value::<OptCowStr<'de>>()?.0;
                if !skip && out.len() < MAX_GLOSS_ENTRY_BYTES {
                    out.push_str(&text);
                }
            }
            "content" => {
                if skip || out.len() >= MAX_GLOSS_ENTRY_BYTES {
                    let _: IgnoredAny = map.next_value()?;
                } else {
                    map.next_value_seed(GlossNodeSeed {
                        out,
                        depth: depth + 1,
                    })?;
                }
            }
            _ => {
                let _: IgnoredAny = map.next_value()?;
            }
        }
    }
    if skip {
        out.truncate(start_len);
    } else if is_br {
        out.truncate(start_len);
        if out.len() < MAX_GLOSS_ENTRY_BYTES {
            out.push('\n');
        }
    } else if is_block
        && !out.is_empty()
        && !out.ends_with('\n')
        && out.len() < MAX_GLOSS_ENTRY_BYTES
    {
        out.push('\n');
    }
    Ok(())
}

#[cfg(test)]
static PLAIN_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[inline]
fn styled_lines() -> bool {
    #[cfg(test)]
    {
        !PLAIN_ONLY.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(test))]
    {
        true
    }
}

fn extract_gloss_lines(raw_json: &[u8]) -> Vec<String> {
    let mut buf = String::with_capacity(256);
    let mut de = serde_json::Deserializer::from_slice(raw_json);
    if let Err(err) = GlossArraySeed(&mut buf).deserialize(&mut de)
        && buf.len() < MAX_GLOSS_ENTRY_BYTES
    {
        let _ = err;
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for line in buf.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !lines.iter().any(|l| l == trimmed) {
            lines.push(trimmed.to_string());
        }
    }
    lines
}

#[inline]
fn value_to_i32(v: &Value) -> i32 {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        .unwrap_or(0) as i32
}

#[inline]
fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

fn clean_query(raw: &str) -> &str {
    const LEADING_PUNCT: &[char] = &[
        '「', '」', '『', '』', '（', '）', '【', '】', '《', '》', '〈', '〉', '“', '”', '‘', '’',
        '"', '\'', '.', ',', '!', '?', ';', ':', '，', '。', '、', '！', '？', '；', '：', '—',
        '…', '-', ' ',
    ];
    raw.trim()
        .trim_start_matches(|c: char| c.is_whitespace() || LEADING_PUNCT.contains(&c))
}

fn binary_search_offsets(idx: &[u8], target_hash: u64) -> impl Iterator<Item = u64> + '_ {
    let count = idx.len() / 16;
    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let h = u64::from_le_bytes(idx[mid * 16..mid * 16 + 8].try_into().unwrap());
        if h < target_hash {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let mut end = lo;
    while end < count {
        let h = u64::from_le_bytes(idx[end * 16..end * 16 + 8].try_into().unwrap());
        if h != target_hash {
            break;
        }
        end += 1;
    }
    (lo..end).map(move |i| u64::from_le_bytes(idx[i * 16 + 8..i * 16 + 16].try_into().unwrap()))
}

#[inline]
fn put_str_vec(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len().min(u16::MAX as usize);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    out.extend_from_slice(&(n as u16).to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..n]);
}

#[inline]
fn read_str<'a>(b: &'a [u8], p: &mut usize) -> Option<&'a str> {
    let len = u16::from_le_bytes(b.get(*p..*p + 2)?.try_into().ok()?) as usize;
    let s = std::str::from_utf8(b.get(*p + 2..*p + 2 + len)?).ok()?;
    *p += 2 + len;
    Some(s)
}

#[inline]
fn read_i32(b: &[u8], p: &mut usize) -> Option<i32> {
    let v = i32::from_le_bytes(b.get(*p..*p + 4)?.try_into().ok()?);
    *p += 4;
    Some(v)
}

#[inline]
fn read_u32(b: &[u8], p: &mut usize) -> Option<u32> {
    let v = u32::from_le_bytes(b.get(*p..*p + 4)?.try_into().ok()?);
    *p += 4;
    Some(v)
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum()
}

fn generate_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    h.write_u128(nanos);
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words written apart (说了梦话) and doubled (高高兴兴) are found from
    /// their first character, given where the book's words end.
    #[test]
    fn chinese_lookup_in_text_finds_split_and_doubled_words() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-split-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["说","shuō","","",1,["to speak"],1,""],
                    ["说梦话","shuō mènghuà","","",1,["to talk in one's sleep"],2,""],
                    ["高兴","gāoxìng","","",1,["happy"],3,""],
                    ["高","gāo","","",1,["tall"],4,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        // 说 | 了 | 梦话 | 。
        let res = engine.lookup_in_text("说了梦话。".to_string(), vec![1, 2, 4, 5]);
        assert_eq!(res[0].term, "说梦话");
        assert_eq!(res[0].matched_length, 4);
        assert_eq!(res[1].term, "说");
        // 高高兴兴 | 地
        let res = engine.lookup_in_text("高高兴兴地".to_string(), vec![4, 5]);
        let terms: Vec<&str> = res.iter().map(|g| g.term.as_str()).collect();
        assert_eq!(terms, ["高兴", "高"]);
        assert_eq!(res[0].matched_length, 4);
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// Each pronunciation is its own group, as on the desktop (CC-CEDICT's 过
    /// is Guō, guò and guo); readings differing only in spacing are one.
    #[test]
    fn senses_past_the_first_screen_are_styled_on_demand() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-deferred-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            let bank: Vec<String> = (0..7)
                .map(|i| {
                    format!(
                        r#"["过","guò","","",0,[{{"type":"structured-content","content":{{"tag":"span","style":{{"fontWeight":"bold"}},"content":"sense {i}"}}}}],{i},""]"#
                    )
                })
                .collect();
            zip.write_all(format!("[{}]", bank.join(",")).as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        let res = engine.lookup("过".to_string());
        let senses: Vec<&DictSense> = res.iter().flat_map(|g| &g.senses).collect();
        assert_eq!(senses.len(), 7);
        for (i, sense) in senses.iter().enumerate() {
            let lines = if i < EAGER_STYLED_SENSES {
                assert!(sense.deferred.is_none(), "sense {i} styled up front");
                sense.lines.clone()
            } else {
                assert!(sense.lines.is_empty(), "sense {i} waits");
                engine.gloss_lines(sense.deferred.clone().unwrap())
            };
            assert_eq!(lines.len(), 1, "sense {i}");
            assert!(lines[0].spans[0].bold, "sense {i} keeps its look");
            assert_eq!(lines[0].spans[0].text, format!("sense {i}"));
            if i < EAGER_STYLED_SENSES {
                assert_eq!(lines[0].spans[0].text, sense.glosses[0]);
            } else {
                assert!(
                    sense.glosses.is_empty(),
                    "deferred sense {i} skips eager plain parse"
                );
            }
        }
        let mut gone = senses[EAGER_STYLED_SENSES].deferred.clone().unwrap();
        gone.dictionary_id = "missing".into();
        assert!(engine.gloss_lines(gone).is_empty());
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn chinese_lookup_groups_by_reading() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-readings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["过","Guō","","",0,["surname Guo"],1,""],
                    ["过","guō","","",0,["a lowercase twin"],1,""],
                    ["过","guò","","",0,["to cross"],2,""],
                    ["过","guo","","",0,["(experienced action marker)"],3,""],
                    ["画蛇添足","huàshé tiānzú","","",0,["to ruin by adding"],4,""],
                    ["画蛇添足","huàshétiānzú","","",0,["to overdo it"],5,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        let res = engine.lookup("过".to_string());
        let readings: Vec<&[String]> = res.iter().map(|g| g.readings.as_slice()).collect();
        assert_eq!(
            readings,
            [["guō"], ["guò"], ["guo"]],
            "Guō and guō show once, lowercase"
        );
        assert_eq!(
            res.iter().map(|g| g.senses.len()).collect::<Vec<_>>(),
            [2, 1, 1]
        );
        assert!(res.iter().all(|g| g.term == "过"));
        let res = engine.lookup("画蛇添足".to_string());
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].senses.len(), 2);
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// A Korean Yomitan dictionary imported as the app imports one: the
    /// lookup deinflects, checks rule identifiers and reports the trace.
    #[test]
    fn korean_lookup_deinflects_with_rules() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-ko-dict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("ko.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Ko test","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["먹다","먹다","","v",10,["to eat"],1,""],
                    ["먹다","먹다","","n",5,["(noun reading)"],2,""],
                    ["춥다","춥다","","adj",8,["to be cold"],3,""],
                    ["밥","밥","","n",9,["rice"],4,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();

        let res = engine.lookup("먹었어요.".to_string());
        assert_eq!(res[0].term, "먹다");
        assert_eq!(res[0].matched_length, 4);
        assert!(!res[0].trace.is_empty());
        let glosses: Vec<&str> = res[0]
            .senses
            .iter()
            .flat_map(|s| s.glosses.iter().map(String::as_str))
            .collect();
        assert_eq!(glosses, ["to eat"], "the noun 먹다 is not a verb form");

        let res = engine.lookup("추워요".to_string());
        assert_eq!(res[0].term, "춥다");
        // The word as written matches anything; no Chinese path for Hangul.
        let res = engine.lookup("밥을 먹고".to_string());
        assert_eq!(res[0].term, "밥");
        assert!(res[0].trace.is_empty());
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn neon_skip_compound_handles_escapes_across_64byte_boundaries() {
        // Construct inputs where '"', '\\', '\\\\"', '\\\\\\"', '[', ']' land right on offsets 62, 63, 64, 65.
        for pad in 56..68 {
            let prefix = "a".repeat(pad);
            let cases = [
                format!(r#"["{prefix}\"[]}}"]"#),
                format!(r#"["{prefix}\\" , {{"k":"[{prefix}\\\"]"}}]"#),
                format!(r#"[{{"a":"{prefix}\\\\" , "b":[1,2,3]}}]"#),
                format!(r#"["{prefix}\\\\\"still string ]}}"]"#),
            ];
            for case in &cases {
                let bytes = format!("{case},\"after\"");
                let mut pos = 0;
                assert!(
                    skip_json_value(bytes.as_bytes(), &mut pos),
                    "failed pad={pad} case={case}"
                );
                assert_eq!(
                    &bytes[..pos],
                    case.as_str(),
                    "mismatch pad={pad} case={case}"
                );
            }
        }
    }

    #[test]
    fn json_string_unescaping_and_surrogates() {
        let input = br#""hello \"world\" \u4e2d\u6587 \uD840\uDC00\\""#;
        let mut pos = 0;
        let mut scratch = String::new();
        let parsed = parse_json_str(input, &mut pos, &mut scratch).unwrap();
        assert_eq!(parsed, "hello \"world\" 中文 𠀀\\");
        assert_eq!(pos, input.len());
    }

    #[test]
    fn fast_meta_bank_parses_freq_and_ipa() {
        let bank = r##"[
            ["渡口","freq",1842],
            ["薄雾","freq",{"value":99,"displayValue":"#99"}],
            ["行","freq",{"reading":"xíng","frequency":{"value":12,"displayValue":"12★"}}],
            ["국물","ipa",{"reading":"국물","transcriptions":[{"ipa":"kuŋmuɭ"},{"ipa":"kuŋmuɭ"}]}]
        ]"##
        .as_bytes();
        let out = parse_meta_bank_fast(bank);
        assert_eq!(out.freq_count, 4);
        assert_eq!(out.freq_keys.len(), 4);
    }

    #[test]
    fn structured_content_lookup_flattens_and_skips_rt_and_images() {
        let raw = br#"[{"type":"structured-content","content":{"tag":"ul","content":[{"tag":"li","content":["bamboo ",{"tag":"ruby","content":["basket",{"tag":"rt","content":"skip"}]},{"type":"image","path":"a.png"}]},{"tag":"li","content":"wicker hamper"}]}}]"#;
        assert_eq!(
            extract_gloss_lines(raw),
            vec!["bamboo basket".to_string(), "wicker hamper".to_string()]
        );
    }

    #[test]
    fn v1_zlib_plaintext_store_remains_readable() {
        use flate2::Compression;
        use flate2::write::ZlibEncoder;

        let root = std::env::temp_dir().join(format!("hanstat-v1-compat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let id = "legacyv1dict";
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();

        let gloss_text = "ferry crossing\nriver pier";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(gloss_text.as_bytes()).unwrap();
        let comp = enc.finish().unwrap();
        fs::write(dir.join("gloss.bin"), &comp).unwrap();
        let mut gidx = Vec::new();
        gidx.extend_from_slice(&0u64.to_le_bytes());
        gidx.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        gidx.extend_from_slice(&(gloss_text.len() as u32).to_le_bytes());
        fs::write(dir.join("gloss.idx"), &gidx).unwrap();

        let mut terms = Vec::new();
        put_str_vec(&mut terms, "渡口");
        put_str_vec(&mut terms, "dùkǒu");
        put_str_vec(&mut terms, "n");
        terms.extend_from_slice(&10i32.to_le_bytes());
        terms.extend_from_slice(&0u32.to_le_bytes());
        terms.extend_from_slice(&0u32.to_le_bytes());
        terms.extend_from_slice(&(gloss_text.len() as u32).to_le_bytes());
        fs::write(dir.join("terms.bin"), &terms).unwrap();

        let keys = [KeyEntry {
            hash: key_hash("渡口"),
            off: 0,
        }];
        write_index_and_bloom(&dir, "keys", &keys).unwrap();
        let meta = DictMeta {
            version: STORE_VERSION_V1,
            id: id.to_string(),
            title: "Legacy V1 Dict".to_string(),
            revision: "1".to_string(),
            author: String::new(),
            source_language: "zh".to_string(),
            index_url: String::new(),
            download_url: String::new(),
            term_count: 1,
            freq_count: 0,
            ipa_count: 0,
            max_len: 2,
            bytes: dir_size(&dir),
        };
        fs::write(dir.join("meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        Manifest {
            entries: vec![ManifestEntry {
                id: id.to_string(),
                enabled: true,
            }],
        }
        .save(&root)
        .unwrap();

        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();
        let res = engine.lookup("渡口".to_string());
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].term, "渡口");
        assert_eq!(
            res[0].senses[0].glosses,
            vec!["ferry crossing".to_string(), "river pier".to_string()]
        );
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore]
    fn bench_real_dicts() {
        let bench_dir = PathBuf::from(
            std::env::var("DICT_BENCH_DIR")
                .unwrap_or_else(|_| "/data/local/tmp/yedu-dict-bench".to_string()),
        );
        let out_root = std::env::temp_dir().join(format!(
            "yedu-dict-bench-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&out_root).unwrap();
        let engine = DictionaryEngine::open(out_root.to_string_lossy().into_owned()).unwrap();
        let mut zips: Vec<PathBuf> = fs::read_dir(&bench_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "zip"))
            .collect();
        zips.sort_by_key(|p| fs::metadata(p).map_or(0, |m| m.len()));
        let mut total_ms = 0.0;
        let mut total_bytes = 0u64;
        for zip in &zips {
            let t0 = std::time::Instant::now();
            let info = engine
                .import_zip(zip.to_string_lossy().into_owned())
                .unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            total_ms += ms;
            total_bytes += info.bytes;
            eprintln!(
                "RESULT {}: {:.0}ms terms={} store={:.1}MB",
                zip.file_name().unwrap().to_string_lossy(),
                ms,
                info.term_count,
                info.bytes as f64 / 1_048_576.0
            );
        }
        eprintln!(
            "TOTAL: {:.0}ms store={:.1}MB",
            total_ms,
            total_bytes as f64 / 1_048_576.0
        );
        // Spot-check lookups (same 24 probes as Android multi-dict benchmark)
        let probes = [
            "渡口就只剩下那盏灯了",
            "江面起雾时岸上的声音",
            "竹篮里传来一阵轻响",
            "薄雾照亮了石阶上的水珠",
            "温柔的春风吹过湖面",
            "仔细听见门外的脚步声",
            "灯笼隔着薄雾亮着",
            "河堤旁立着一棵老榆树",
            "山水之间烟雨朦胧",
            "画蛇添足这个成语的意思",
            "莫名其妙地笑了起来",
            "不可思议的变化发生了",
            "经济发展的速度很快",
            "人工智能改变世界",
            "图书馆里安静极了",
            "火车站门口人山人海",
            "早晨的阳光洒在窗台",
            "突然下起了一阵大雨",
            "朋友之间互相帮助",
            "学习语言需要坚持",
            "没有词条的生僻组合甲乙",
            "随机字符测试丙丁戊己",
            "传统文化的传承与发展",
            "现代汉语语法的特点",
        ];
        let _ = engine.lookup("渡口".to_string());
        let mut cold_ms = Vec::new();
        for p in probes {
            let t0 = std::time::Instant::now();
            let res = engine.lookup(format!("{p}甲"));
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            cold_ms.push(ms);
            let senses: usize = res.iter().map(|g| g.senses.len()).sum();
            if ms > 4.0 {
                eprintln!(
                    "SLOW_COLD {p}: {ms:.2}ms groups={} senses={senses}",
                    res.len()
                );
            }
        }
        cold_ms.sort_by(|a, b| a.total_cmp(b));
        let mut warm_ms = Vec::new();
        for p in probes {
            let t0 = std::time::Instant::now();
            let _ = engine.lookup(format!("{p}乙"));
            warm_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        warm_ms.sort_by(|a, b| a.total_cmp(b));
        for (label, plain, suffix) in [
            ("styled", false, "丙"),
            ("plain", true, "丁"),
            ("styled", false, "戊"),
            ("plain", true, "己"),
        ] {
            PLAIN_ONLY.store(plain, std::sync::atomic::Ordering::Relaxed);
            let _ = probes.map(|p| engine.lookup(format!("{p}{suffix}")));
            let mut ms = Vec::new();
            let (mut senses, mut lines, mut spans) = (0, 0, 0);
            for p in probes {
                let t0 = std::time::Instant::now();
                let res = engine.lookup(format!("{p}{suffix}"));
                ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                for s in res.iter().flat_map(|g| &g.senses) {
                    senses += 1;
                    lines += s.lines.len();
                    spans += s.lines.iter().map(|l| l.spans.len()).sum::<usize>();
                }
            }
            ms.sort_by(|a, b| a.total_cmp(b));
            eprintln!(
                "GLOSS {label}: med={:.3}ms p95={:.3}ms senses={senses} lines={lines} spans={spans}",
                ms[ms.len() / 2],
                ms[(ms.len() * 95) / 100]
            );
        }
        PLAIN_ONLY.store(false, std::sync::atomic::Ordering::Relaxed);
        for q in ["这般美", "一见钟情", "发展", "的", "撥開"] {
            for g in engine.lookup(q.to_string()).iter().take(2) {
                let first: Vec<String> = g
                    .senses
                    .iter()
                    .take(3)
                    .map(|s| {
                        s.lines.first().map_or(String::new(), |l| {
                            l.spans.iter().map(|x| x.text.as_str()).collect()
                        })
                    })
                    .collect();
                eprintln!("FORMS {} {:?} first lines {:?}", g.term, g.forms, first);
            }
        }
        eprintln!(
            "LOOKUP_SUMMARY cold_med={:.3}ms cold_p95={:.3}ms warm_med={:.3}ms warm_p95={:.3}ms",
            cold_ms[cold_ms.len() / 2],
            cold_ms[(cold_ms.len() * 95) / 100],
            warm_ms[warm_ms.len() / 2],
            warm_ms[(warm_ms.len() * 95) / 100],
        );
        drop(engine);
        let _ = fs::remove_dir_all(&out_root);
    }

    #[test]
    fn ipa_pronunciation_dict_populates_group_pronunciations_separately_from_freqs() {
        let dir = std::env::temp_dir().join(format!("yedu-ipa-dict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let term_zip = dir.join("krdict.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&term_zip).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                br#"{"title":"Mini KRDICT","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(r#"[["국물","","n","",100,["broth; soup"],1,""]]"#.as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        let ipa_zip = dir.join("ko-ipa.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&ipa_zip).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(br#"{"title":"Korean Pronunciation","revision":"2","format":3,"sourceLanguage":"ko"}"#)
                .unwrap();
            z.start_file("term_meta_bank_1.json", opts).unwrap();
            z.write_all(
                r#"[["국물","ipa",{"reading":"국물","transcriptions":[{"ipa":"kuŋmuɭ"}]}]]"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }

        let store = dir.join("store");
        let engine = DictionaryEngine::open(store.to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(term_zip.to_string_lossy().into_owned())
            .unwrap();
        let ipa_info = engine
            .import_zip(ipa_zip.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(ipa_info.ipa_count, 1);

        let groups = engine.lookup("국물".to_string());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].pronunciations, vec!["kuŋmuɭ".to_string()]);
        assert!(groups[0].freqs.is_empty());

        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }

    /// An update renames CC-CEDICT (`[revision]` in its title): it keeps its
    /// id, place and off state, and synced titles of the old revision still
    /// put it in its place.
    #[test]
    fn update_keeps_place_and_sync_matches_renamed_title() {
        let dir = std::env::temp_dir().join(format!("yedu-dict-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let zip = |name: &str, title: &str, gloss: &str| {
            let path = dir.join(name);
            let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                format!(r#"{{"title":"{title}","revision":"1","format":3,"sourceLanguage":"zh"}}"#)
                    .as_bytes(),
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(format!(r#"[["说话","shuo1 hua4","","",0,["{gloss}"],1,""]]"#).as_bytes())
                .unwrap();
            z.finish().unwrap();
            path.to_string_lossy().into_owned()
        };
        let store = dir.join("store").to_string_lossy().into_owned();
        let engine = DictionaryEngine::open(store.clone()).unwrap();
        let cedict = engine
            .import_zip(zip("a.zip", "CC-CEDICT [2026-11-16]", "old"))
            .unwrap();
        engine.import_zip(zip("b.zip", "Moe", "moe")).unwrap();
        engine.import_zip(zip("c.zip", "Other", "other")).unwrap();
        engine.set_enabled(cedict.id.clone(), false).unwrap();

        let info = engine
            .update_zip(
                zip("a2.zip", "CC-CEDICT [2026-12-10]", "new"),
                cedict.id.clone(),
            )
            .unwrap();
        assert_eq!((info.id.as_str(), info.position), (cedict.id.as_str(), 0));
        assert!(!info.enabled);
        let titles = |l: Vec<DictInfo>| l.into_iter().map(|d| d.title).collect::<Vec<_>>();
        assert_eq!(
            titles(engine.list()),
            ["CC-CEDICT [2026-12-10]", "Moe", "Other"]
        );
        engine.set_enabled(cedict.id.clone(), true).unwrap();
        let g = engine.lookup("说话".to_string());
        assert!(format!("{g:?}").contains("new") && !format!("{g:?}").contains("\"old\""));

        // The other device still knows the old title.
        let l = engine
            .apply_synced_config(
                vec![
                    "Other".into(),
                    "CC-CEDICT [2026-11-16]".into(),
                    "Moe".into(),
                ],
                Some(vec!["Other".into(), "Moe".into()]),
            )
            .unwrap();
        assert_eq!(
            titles(l.clone()),
            ["Other", "CC-CEDICT [2026-12-10]", "Moe"]
        );
        assert!(!l[1].enabled);

        // Reopened, with a crash left-over folder.
        drop(engine);
        fs::create_dir_all(dir.join("store").join(".update-x")).unwrap();
        let engine = DictionaryEngine::open(store).unwrap();
        assert_eq!(
            titles(engine.list()),
            ["Other", "CC-CEDICT [2026-12-10]", "Moe"]
        );
        assert!(!dir.join("store").join(".update-x").exists());
        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }
}

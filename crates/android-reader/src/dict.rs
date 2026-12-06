use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use memmap2::Mmap;
use rayon::prelude::*;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

const STORE_VERSION: u32 = 1;
const GLOSS_BLOCK_TARGET: usize = 8 * 1024;
const MAX_GLOSS_ENTRY_BYTES: usize = 16 * 1024;
const MAX_PROBE_CODEPOINTS: usize = 24;
const MAX_LOOKUP_GROUPS: usize = 6;
const PARSE_BATCH_BANKS: usize = 4;
const GLOSS_BLOCK_CACHE_CAP: usize = 128;

const BLOOM_SALT: [u32; 8] = [
    0x47b6137b, 0x44974d91, 0x8824ad5b, 0xa2b7289d, 0x705495c7, 0x2df1424b, 0x9efc4947, 0x5c6bfb31,
];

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
    pub enabled: bool,
    pub position: u32,
    pub term_count: u32,
    pub freq_count: u32,
    pub max_len: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictSense {
    pub dictionary_id: String,
    pub dictionary_title: String,
    pub reading: String,
    pub tags: String,
    pub glosses: Vec<String>,
    pub score: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictFreqBadge {
    pub dictionary_title: String,
    pub display: String,
    pub value: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictLookupGroup {
    pub term: String,
    pub matched_length: u32,
    pub readings: Vec<String>,
    pub freqs: Vec<DictFreqBadge>,
    pub senses: Vec<DictSense>,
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
        let mut out =
            BufWriter::new(File::create(path).map_err(|e| DictError::msg(e.to_string()))?);
        for b in &self.blocks {
            for w in b {
                out.write_all(&w.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
            }
        }
        out.flush().map_err(|e| DictError::msg(e.to_string()))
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
    term_count: u32,
    freq_count: u32,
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
}

impl LoadedDict {
    fn open(dir: &Path, enabled: bool) -> Result<Self, DictError> {
        let meta_bytes =
            fs::read(dir.join("meta.json")).map_err(|e| DictError::msg(e.to_string()))?;
        let meta: DictMeta =
            serde_json::from_slice(&meta_bytes).map_err(|e| DictError::msg(e.to_string()))?;
        if meta.version != STORE_VERSION {
            return Err(DictError::msg("Unsupported dictionary store version"));
        }
        let keys_bloom = fs::read(dir.join("keys.bloom"))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        let freq_bloom = fs::read(dir.join("freq.bloom"))
            .ok()
            .and_then(|b| Bloom::from_bytes(&b));
        Ok(Self {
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
        })
    }

    fn info(&self, position: usize) -> DictInfo {
        DictInfo {
            id: self.meta.id.clone(),
            title: self.meta.title.clone(),
            revision: self.meta.revision.clone(),
            author: self.meta.author.clone(),
            source_language: self.meta.source_language.clone(),
            enabled: self.enabled,
            position: position as u32,
            term_count: self.meta.term_count,
            freq_count: self.meta.freq_count,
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
                match_len,
                exact,
            });
            if out.len() >= 240 {
                break;
            }
        }
    }

    fn lookup_freqs(&self, expr: &str, hash: u64, out: &mut Vec<DictFreqBadge>) {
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
            let Some(_reading) = read_str(bin, &mut p) else {
                continue;
            };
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
        let mut decoder = ZlibDecoder::new(compressed);
        let mut raw = Vec::with_capacity(raw_len);
        decoder.read_to_end(&mut raw).ok()?;
        Some(raw)
    }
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
    match_len: u32,
    exact: bool,
}

struct GlossBlockCache {
    map: HashMap<(String, u32), Vec<u8>>,
    order: VecDeque<(String, u32)>,
}

impl GlossBlockCache {
    fn new() -> Self {
        Self {
            map: HashMap::with_capacity(GLOSS_BLOCK_CACHE_CAP),
            order: VecDeque::with_capacity(GLOSS_BLOCK_CACHE_CAP),
        }
    }

    fn get(&self, dict_id: &str, block_idx: u32) -> Option<Vec<u8>> {
        self.map.get(&(dict_id.to_string(), block_idx)).cloned()
    }

    fn insert(&mut self, dict_id: String, block_idx: u32, data: Vec<u8>) {
        let key = (dict_id, block_idx);
        if self.map.contains_key(&key) {
            return;
        }
        if self.map.len() >= GLOSS_BLOCK_CACHE_CAP
            && let Some(oldest) = self.order.pop_front()
        {
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, data);
    }

    fn evict_dict(&mut self, dict_id: &str) {
        self.map.retain(|(id, _), _| id != dict_id);
        self.order.retain(|(id, _)| id != dict_id);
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
        let rank: HashMap<&str, usize> = ordered_titles
            .iter()
            .enumerate()
            .map(|(i, t)| (t.as_str(), i))
            .collect();
        let mut indexed: Vec<(usize, LoadedDict)> = guard.drain(..).enumerate().collect();
        indexed.sort_by_key(|(orig, d)| {
            (
                rank.get(d.meta.title.as_str())
                    .copied()
                    .unwrap_or(usize::MAX),
                *orig,
            )
        });
        let enabled_set: Option<HashSet<&str>> = enabled_titles
            .as_ref()
            .map(|list| list.iter().map(String::as_str).collect());
        let known_titles: HashSet<&str> = ordered_titles.iter().map(String::as_str).collect();
        for (_, mut d) in indexed {
            if let Some(set) = &enabled_set
                && known_titles.contains(d.meta.title.as_str())
            {
                d.enabled = set.contains(d.meta.title.as_str());
            }
            guard.push(d);
        }
        save_manifest(&self.root, &guard)?;
        Ok(guard.iter().enumerate().map(|(i, d)| d.info(i)).collect())
    }

    pub fn import_zip(&self, zip_path: String) -> Result<DictInfo, DictError> {
        let new_id = generate_id();
        let dir = self.root.join(&new_id);
        let result = build_dictionary_dir(Path::new(&zip_path), &dir, &new_id);
        let meta = match result {
            Ok(m) => m,
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(e);
            }
        };

        let mut guard = self.dicts.write().unwrap();
        let existing_pos = guard.iter().position(|d| d.meta.title == meta.title);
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

    pub fn lookup(&self, text: String) -> Vec<DictLookupGroup> {
        let cleaned = clean_query(&text);
        if cleaned.is_empty() {
            return Vec::new();
        }
        let guard = self.dicts.read().unwrap();
        let max_probe = guard
            .iter()
            .filter(|d| d.enabled && d.meta.term_count > 0)
            .map(|d| d.meta.max_len as usize)
            .max()
            .unwrap_or(0)
            .clamp(1, MAX_PROBE_CODEPOINTS);
        if !guard.iter().any(|d| d.enabled && d.meta.term_count > 0) {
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
            if !dict.enabled || dict.meta.term_count == 0 {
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

        // Group hits by expression, sort groups by longest match -> exact -> dictionary order -> score.
        let mut grouped: HashMap<&str, Vec<RawTermHit<'_>>> = HashMap::new();
        for hit in hits {
            grouped.entry(hit.expression).or_default().push(hit);
        }
        let mut groups: Vec<Vec<RawTermHit<'_>>> = grouped.into_values().collect();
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

        // Decompress needed 8 KiB glossary blocks using a persistent LRU + per-call cache.
        let mut local_blocks: HashMap<(usize, u32), Vec<u8>> = HashMap::new();
        let mut out = Vec::with_capacity(groups.len());

        for mut group in groups {
            group.sort_by(|a, b| {
                a.dict_pos
                    .cmp(&b.dict_pos)
                    .then_with(|| b.score.cmp(&a.score))
            });
            let expr = group[0].expression;
            let expr_hash = key_hash(expr);
            let matched_length = group.iter().map(|x| x.match_len).max().unwrap_or(1);

            let mut readings: Vec<String> = Vec::new();
            for item in &group {
                if !item.reading.is_empty() && !readings.iter().any(|r| r == item.reading) {
                    readings.push(item.reading.to_string());
                }
            }

            // Collect frequency / pronunciation badges across enabled frequency dictionaries.
            let mut freqs = Vec::new();
            for dict in guard.iter() {
                if dict.enabled && dict.meta.freq_count > 0 {
                    dict.lookup_freqs(expr, expr_hash, &mut freqs);
                }
            }
            freqs.sort_by_key(|f| f.value);
            let mut seen_freq = HashSet::new();
            freqs.retain(|f| seen_freq.insert((f.dictionary_title.clone(), f.display.clone())));

            let mut senses = Vec::with_capacity(group.len());
            for item in group {
                let raw_block = local_blocks
                    .entry((item.dict_pos, item.gloss_block))
                    .or_insert_with(|| {
                        if let Some(cached) = self
                            .block_cache
                            .lock()
                            .unwrap()
                            .get(item.dict_id, item.gloss_block)
                        {
                            return cached;
                        }
                        let decoded = guard[item.dict_pos]
                            .read_gloss_block(item.gloss_block)
                            .unwrap_or_default();
                        self.block_cache.lock().unwrap().insert(
                            item.dict_id.to_string(),
                            item.gloss_block,
                            decoded.clone(),
                        );
                        decoded
                    });
                let start = item.gloss_off as usize;
                let end = start.saturating_add(item.gloss_len as usize);
                let glosses = raw_block
                    .get(start..end)
                    .and_then(|b| std::str::from_utf8(b).ok())
                    .map(|s| {
                        s.split('\n')
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if glosses.is_empty() {
                    continue;
                }
                senses.push(DictSense {
                    dictionary_id: item.dict_id.to_string(),
                    dictionary_title: item.dict_title.to_string(),
                    reading: item.reading.to_string(),
                    tags: item.tags.to_string(),
                    glosses,
                    score: item.score,
                });
            }

            if !senses.is_empty() {
                out.push(DictLookupGroup {
                    term: expr.to_string(),
                    matched_length,
                    readings,
                    freqs,
                    senses,
                });
            }
        }
        out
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

struct ParsedTerm {
    expression: String,
    reading: String,
    tags: String,
    score: i32,
    glossary: String,
}

struct ParsedFreq {
    expression: String,
    reading: String,
    display: String,
    value: i32,
}

struct GlossWriter {
    bin: BufWriter<File>,
    idx: BufWriter<File>,
    bin_off: u64,
    block_idx: u32,
    buf: Vec<u8>,
}

impl GlossWriter {
    fn new(dir: &Path) -> Result<Self, DictError> {
        Ok(Self {
            bin: BufWriter::new(
                File::create(dir.join("gloss.bin")).map_err(|e| DictError::msg(e.to_string()))?,
            ),
            idx: BufWriter::new(
                File::create(dir.join("gloss.idx")).map_err(|e| DictError::msg(e.to_string()))?,
            ),
            bin_off: 0,
            block_idx: 0,
            buf: Vec::with_capacity(GLOSS_BLOCK_TARGET + MAX_GLOSS_ENTRY_BYTES),
        })
    }

    fn append(&mut self, text: &str) -> Result<(u32, u32, u32), DictError> {
        let mut bytes = text.as_bytes();
        if bytes.len() > MAX_GLOSS_ENTRY_BYTES {
            let mut end = MAX_GLOSS_ENTRY_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            bytes = &text.as_bytes()[..end];
        }
        if !self.buf.is_empty() && self.buf.len() + bytes.len() > GLOSS_BLOCK_TARGET {
            self.flush_block()?;
        }
        let block = self.block_idx;
        let off = self.buf.len() as u32;
        let len = bytes.len() as u32;
        self.buf.extend_from_slice(bytes);
        Ok((block, off, len))
    }

    fn flush_block(&mut self) -> Result<(), DictError> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let mut enc = ZlibEncoder::new(Vec::with_capacity(self.buf.len() / 2), Compression::fast());
        enc.write_all(&self.buf)
            .map_err(|e| DictError::msg(e.to_string()))?;
        let compressed = enc.finish().map_err(|e| DictError::msg(e.to_string()))?;
        self.bin
            .write_all(&compressed)
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.idx
            .write_all(&self.bin_off.to_le_bytes())
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.idx
            .write_all(&(compressed.len() as u32).to_le_bytes())
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.idx
            .write_all(&(self.buf.len() as u32).to_le_bytes())
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.bin_off += compressed.len() as u64;
        self.block_idx += 1;
        self.buf.clear();
        Ok(())
    }

    fn finish(mut self) -> Result<(), DictError> {
        self.flush_block()?;
        self.bin
            .flush()
            .map_err(|e| DictError::msg(e.to_string()))?;
        self.idx.flush().map_err(|e| DictError::msg(e.to_string()))
    }
}

fn build_dictionary_dir(zip_path: &Path, dir: &Path, id: &str) -> Result<DictMeta, DictError> {
    fs::create_dir_all(dir).map_err(|e| DictError::msg(e.to_string()))?;
    let file = File::open(zip_path).map_err(|e| DictError::msg(e.to_string()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| DictError::msg("Could not open this ZIP archive as a Yomitan dictionary."))?;

    let mut index_entry: Option<usize> = None;
    let mut term_banks = Vec::new();
    let mut meta_banks = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| DictError::msg(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let full_name = entry.name().map_err(|e| DictError::msg(e.to_string()))?;
        let name = full_name.rsplit('/').next().unwrap_or(full_name.as_ref());
        if name == "index.json" {
            index_entry = Some(i);
        } else if name.starts_with("term_bank_") && name.ends_with(".json") {
            term_banks.push(i);
        } else if name.starts_with("term_meta_bank_") && name.ends_with(".json") {
            meta_banks.push(i);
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

    let mut terms_writer = BufWriter::with_capacity(
        256 * 1024,
        File::create(dir.join("terms.bin")).map_err(|e| DictError::msg(e.to_string()))?,
    );
    let mut gloss_writer = GlossWriter::new(dir)?;
    let mut term_keys: Vec<(u64, u64)> = Vec::new();
    let mut terms_off: u64 = 0;
    let mut term_count: u32 = 0;
    let mut max_len: u32 = 0;

    // Parse term banks in bounded parallel batches to keep peak RAM low even on 200+ MB ZIPs.
    for chunk in term_banks.chunks(PARSE_BATCH_BANKS) {
        let mut raw_banks = Vec::with_capacity(chunk.len());
        for &bank_idx in chunk {
            let mut raw = Vec::new();
            archive
                .by_index(bank_idx)
                .map_err(|e| DictError::msg(e.to_string()))?
                .read_to_end(&mut raw)
                .map_err(|e| DictError::msg(e.to_string()))?;
            raw_banks.push(raw);
        }
        let parsed_batches: Vec<Vec<ParsedTerm>> = raw_banks
            .into_par_iter()
            .map(|raw| parse_term_bank(&raw))
            .collect();
        for batch in parsed_batches {
            for t in batch {
                let (block, off, len) = gloss_writer.append(&t.glossary)?;
                let rec_off = terms_off;
                let mut rec_bytes = 0usize;
                rec_bytes += write_str(&mut terms_writer, &t.expression)?;
                rec_bytes += write_str(&mut terms_writer, &t.reading)?;
                rec_bytes += write_str(&mut terms_writer, &t.tags)?;
                terms_writer
                    .write_all(&t.score.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
                terms_writer
                    .write_all(&block.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
                terms_writer
                    .write_all(&off.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
                terms_writer
                    .write_all(&len.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
                terms_off += (rec_bytes + 16) as u64;
                term_keys.push((key_hash(&t.expression), rec_off));
                term_count = term_count.saturating_add(1);
                let cp_len = t.expression.chars().count() as u32;
                if cp_len > max_len {
                    max_len = cp_len;
                }
            }
        }
    }
    terms_writer
        .flush()
        .map_err(|e| DictError::msg(e.to_string()))?;
    drop(terms_writer);
    gloss_writer.finish()?;

    // Parse frequency / IPA meta banks.
    let mut freq_writer = BufWriter::with_capacity(
        128 * 1024,
        File::create(dir.join("freq.bin")).map_err(|e| DictError::msg(e.to_string()))?,
    );
    let mut freq_keys: Vec<(u64, u64)> = Vec::new();
    let mut freq_off: u64 = 0;
    let mut freq_count: u32 = 0;
    for chunk in meta_banks.chunks(PARSE_BATCH_BANKS) {
        let mut raw_banks = Vec::with_capacity(chunk.len());
        for &bank_idx in chunk {
            let mut raw = Vec::new();
            archive
                .by_index(bank_idx)
                .map_err(|e| DictError::msg(e.to_string()))?
                .read_to_end(&mut raw)
                .map_err(|e| DictError::msg(e.to_string()))?;
            raw_banks.push(raw);
        }
        let parsed_batches: Vec<Vec<ParsedFreq>> = raw_banks
            .into_par_iter()
            .map(|raw| parse_meta_bank(&raw))
            .collect();
        for batch in parsed_batches {
            for f in batch {
                let rec_off = freq_off;
                let mut rec_bytes = 0usize;
                rec_bytes += write_str(&mut freq_writer, &f.expression)?;
                rec_bytes += write_str(&mut freq_writer, &f.reading)?;
                rec_bytes += write_str(&mut freq_writer, &f.display)?;
                freq_writer
                    .write_all(&f.value.to_le_bytes())
                    .map_err(|e| DictError::msg(e.to_string()))?;
                freq_off += (rec_bytes + 4) as u64;
                freq_keys.push((key_hash(&f.expression), rec_off));
                freq_count = freq_count.saturating_add(1);
                let cp_len = f.expression.chars().count() as u32;
                if cp_len > max_len {
                    max_len = cp_len;
                }
            }
        }
    }
    freq_writer
        .flush()
        .map_err(|e| DictError::msg(e.to_string()))?;
    drop(freq_writer);

    if term_count == 0 && freq_count == 0 {
        return Err(DictError::msg(
            "This Yomitan dictionary contains no term or frequency entries.",
        ));
    }

    if !term_keys.is_empty() {
        term_keys.par_sort_unstable_by_key(|&(h, o)| (h, o));
        write_index_and_bloom(dir, "keys", &term_keys)?;
    }
    if !freq_keys.is_empty() {
        freq_keys.par_sort_unstable_by_key(|&(h, o)| (h, o));
        write_index_and_bloom(dir, "freq", &freq_keys)?;
    }

    let bytes = dir_size(dir);
    let meta = DictMeta {
        version: STORE_VERSION,
        id: id.to_string(),
        title,
        revision,
        author,
        source_language,
        term_count,
        freq_count,
        max_len: max_len.clamp(1, 128),
        bytes,
    };
    let meta_json = serde_json::to_vec_pretty(&meta).map_err(|e| DictError::msg(e.to_string()))?;
    fs::write(dir.join("meta.json"), meta_json).map_err(|e| DictError::msg(e.to_string()))?;
    Ok(meta)
}

fn write_index_and_bloom(dir: &Path, prefix: &str, keys: &[(u64, u64)]) -> Result<(), DictError> {
    let mut bloom = Bloom::with_keys(keys.len());
    let mut idx = BufWriter::with_capacity(
        256 * 1024,
        File::create(dir.join(format!("{prefix}.idx")))
            .map_err(|e| DictError::msg(e.to_string()))?,
    );
    let mut prev_h = u64::MAX;
    for &(h, off) in keys {
        if h != prev_h {
            bloom.insert(h);
            prev_h = h;
        }
        idx.write_all(&h.to_le_bytes())
            .map_err(|e| DictError::msg(e.to_string()))?;
        idx.write_all(&off.to_le_bytes())
            .map_err(|e| DictError::msg(e.to_string()))?;
    }
    idx.flush().map_err(|e| DictError::msg(e.to_string()))?;
    bloom.write_to(&dir.join(format!("{prefix}.bloom")))
}

struct FlexI32(i32);

impl<'de> Deserialize<'de> for FlexI32 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = FlexI32;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("number or string score")
            }
            fn visit_i64<E>(self, v: i64) -> Result<FlexI32, E> {
                Ok(FlexI32(v as i32))
            }
            fn visit_u64<E>(self, v: u64) -> Result<FlexI32, E> {
                Ok(FlexI32(v as i32))
            }
            fn visit_f64<E>(self, v: f64) -> Result<FlexI32, E> {
                Ok(FlexI32(v as i32))
            }
            fn visit_str<E>(self, v: &str) -> Result<FlexI32, E> {
                Ok(FlexI32(v.trim().parse::<i32>().unwrap_or(0)))
            }
            fn visit_unit<E>(self) -> Result<FlexI32, E> {
                Ok(FlexI32(0))
            }
        }
        d.deserialize_any(V)
    }
}

struct OptCowStr<'a>(Cow<'a, str>);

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
        if self.depth > 28 || self.out.len() >= MAX_GLOSS_ENTRY_BYTES {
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
    while let Some(key) = map.next_key::<Cow<'de, str>>()? {
        match key.as_ref() {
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

struct TermRowSeed<'a>(&'a mut String);

impl<'de> DeserializeSeed<'de> for TermRowSeed<'_> {
    type Value = Option<ParsedTerm>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        struct V<'a>(&'a mut String);
        impl<'de> Visitor<'de> for V<'_> {
            type Value = Option<ParsedTerm>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("term bank row")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let Some(expr_raw) = seq.next_element::<OptCowStr<'de>>()? else {
                    return Ok(None);
                };
                let reading_raw = seq
                    .next_element::<OptCowStr<'de>>()?
                    .map(|s| s.0)
                    .unwrap_or(Cow::Borrowed(""));
                let def_tags_raw = seq
                    .next_element::<OptCowStr<'de>>()?
                    .map(|s| s.0)
                    .unwrap_or(Cow::Borrowed(""));
                let _rules: Option<IgnoredAny> = seq.next_element()?;
                let score = seq.next_element::<FlexI32>()?.map_or(0, |s| s.0);
                self.0.clear();
                let had_gloss = seq.next_element_seed(GlossArraySeed(self.0))?.is_some();
                let _seq_num: Option<IgnoredAny> = seq.next_element()?;
                let term_tags_raw = seq
                    .next_element::<OptCowStr<'de>>()?
                    .map(|s| s.0)
                    .unwrap_or(Cow::Borrowed(""));
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                if !had_gloss {
                    return Ok(None);
                }
                let expression = expr_raw.0.trim();
                if expression.is_empty() {
                    return Ok(None);
                }
                let glossary = normalize_glossary(self.0);
                if glossary.is_empty() {
                    return Ok(None);
                }
                let def_tags = def_tags_raw.trim();
                let term_tags = term_tags_raw.trim();
                let tags = match (def_tags.is_empty(), term_tags.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => def_tags.to_string(),
                    (true, false) => term_tags.to_string(),
                    (false, false) => format!("{def_tags} {term_tags}"),
                };
                Ok(Some(ParsedTerm {
                    expression: expression.to_string(),
                    reading: reading_raw.trim().to_string(),
                    tags,
                    score,
                    glossary,
                }))
            }
        }
        d.deserialize_seq(V(self.0))
    }
}

struct TermBankSeed;

impl<'de> DeserializeSeed<'de> for TermBankSeed {
    type Value = Vec<ParsedTerm>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Vec<ParsedTerm>, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Vec<ParsedTerm>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("term bank array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<ParsedTerm>, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(10_000));
                let mut gloss_buf = String::with_capacity(512);
                while let Some(item) = seq.next_element_seed(TermRowSeed(&mut gloss_buf))? {
                    if let Some(term) = item {
                        out.push(term);
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_seq(V)
    }
}

fn parse_term_bank(raw: &[u8]) -> Vec<ParsedTerm> {
    let mut de = serde_json::Deserializer::from_slice(strip_bom(raw));
    TermBankSeed.deserialize(&mut de).unwrap_or_default()
}

fn parse_meta_bank(raw: &[u8]) -> Vec<ParsedFreq> {
    let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(strip_bom(raw)) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Value::Array(cols) = row else {
            continue;
        };
        if cols.len() < 3 {
            continue;
        }
        let expression = cols[0].as_str().unwrap_or("").trim();
        let mode = cols[1].as_str().unwrap_or("").trim();
        if expression.is_empty() {
            continue;
        }
        match mode {
            "freq" => {
                let (reading, display, value) = parse_freq_value(&cols[2]);
                if !display.is_empty() {
                    out.push(ParsedFreq {
                        expression: expression.to_string(),
                        reading,
                        display,
                        value,
                    });
                }
            }
            "ipa" => {
                let (reading, display) = parse_ipa_value(&cols[2]);
                if !display.is_empty() {
                    out.push(ParsedFreq {
                        expression: expression.to_string(),
                        reading,
                        display,
                        value: 0,
                    });
                }
            }
            _ => {}
        }
    }
    out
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

fn parse_ipa_value(v: &Value) -> (String, String) {
    let Some(map) = v.as_object() else {
        return (String::new(), String::new());
    };
    let reading = map
        .get("reading")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut ipas = Vec::new();
    if let Some(Value::Array(trans)) = map.get("transcriptions") {
        for t in trans {
            if let Some(ipa) = t.get("ipa").and_then(Value::as_str).map(str::trim)
                && !ipa.is_empty()
                && !ipas.iter().any(|x| x == ipa)
            {
                ipas.push(ipa.to_string());
            }
        }
    }
    (reading, ipas.join(" · "))
}

fn normalize_glossary(raw: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !lines.contains(&trimmed) {
            lines.push(trimmed);
        }
    }
    lines.join("\n")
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

fn binary_search_offsets(idx: &[u8], target_hash: u64) -> Vec<u64> {
    let count = idx.len() / 16;
    if count == 0 {
        return Vec::new();
    }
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
    let mut out = Vec::new();
    let mut i = lo;
    while i < count {
        let h = u64::from_le_bytes(idx[i * 16..i * 16 + 8].try_into().unwrap());
        if h != target_hash {
            break;
        }
        let off = u64::from_le_bytes(idx[i * 16 + 8..i * 16 + 16].try_into().unwrap());
        out.push(off);
        i += 1;
    }
    out
}

fn write_str(w: &mut impl Write, s: &str) -> Result<usize, DictError> {
    let mut n = s.len().min(u16::MAX as usize);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    w.write_all(&(n as u16).to_le_bytes())
        .map_err(|e| DictError::msg(e.to_string()))?;
    w.write_all(&s.as_bytes()[..n])
        .map_err(|e| DictError::msg(e.to_string()))?;
    Ok(2 + n)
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

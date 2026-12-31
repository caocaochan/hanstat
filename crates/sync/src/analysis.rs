//! Portable per-book analysis snapshots exchanged over LAN, Dropbox, and `.yedubak`.
//!
//! Each book's analysis is stored as a compact zstd-compressed JSON payload with an
//! interned string table (the same trick used by the desktop analysis cache) so that:
//! - Shelf coverage, Reading Path, Library Stats, Progress, Mark Read, and Popup word
//!   counts match the producing device 1:1.
//! - The Book Analysis screen (including per-section filtering, Korean Kiwi Grammar,
//!   and Korean/Japanese proper-name suggestions) opens instantly on devices without
//!   local neural models (such as the E-Ink build).
//! - Higher-quality analyzers (Kiwi > KoreanFallback, LTP > Jieba, Sudachi > JapaneseFallback)
//!   always beat lesser local fallbacks symmetrically across Desktop and Android.

use hanstat_reading_core::analysis_quality::{
    AnalyzerKind, TIER_FULL, compare_analysis_precedence,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

pub const ANALYSIS_FORMAT_VERSION: u32 = 1;
/// Hard ceiling on a single compressed book analysis blob (16 MiB).
pub const MAX_ANALYSIS_BYTES: u64 = 16 * 1024 * 1024;
/// Hard ceiling on decompressed JSON size (64 MiB) to defend against decompression bombs.
pub const MAX_ANALYSIS_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_ANALYSIS_SECTIONS: usize = 20_000;
pub const MAX_ANALYSIS_STRINGS: usize = 2_000_000;

fn is_zero(v: &u64) -> bool {
    *v == 0
}

fn is_empty_str(s: &str) -> bool {
    s.is_empty()
}

/// Compact metadata header advertised in LAN `Offer` and Dropbox `CloudBookState`
/// so peers can decide whether to fetch a book's analysis blob with zero extra round-trips.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnalysisMeta {
    /// Schema format version ([`ANALYSIS_FORMAT_VERSION`]).
    pub format: u32,
    /// Lowercase 16-char SHA-256 prefix of the compressed `.zst` bytes.
    pub hash: String,
    /// Compressed `.zst` size in bytes.
    pub bytes: u64,
    /// BCP-47 language tag the book was analyzed as (`"zh"`, `"ko"`, `"ja"`, `"en"`, ...).
    pub lang: String,
    /// Text encoding used (`"auto"`, `"utf-8"`, `"gb18030"`, etc.).
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub encoding: String,
    /// Canonical [`AnalyzerKind::id`] (`"kiwi"`, `"ltp"`, `"ltp_llm"`, `"sudachi"`, `"european"`,
    /// `"jieba"`, `"ko_fallback"`, `"ja_fallback"`, `"fallback"`).
    pub analyzer: String,
    /// Strict numeric quality tier (`40` / `30` / `10`).
    pub quality_tier: u8,
    /// Analyzer/model version (e.g. `"0.26.0"` for Kiwi, `"20261015"` for Sudachi).
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub model_version: String,
    /// Unix milliseconds when this analysis was produced.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub analyzed_at: u64,
    /// Authoring platform (`"desktop"` or `"android"`).
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub source_platform: String,
    /// The authoring device's id, to tell its own analyses from received ones.
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub source_device: String,
}

impl AnalysisMeta {
    pub fn analyzer_kind(&self) -> AnalyzerKind {
        AnalyzerKind::from_id(&self.analyzer).unwrap_or_else(|| {
            let lang = hanstat_reading_core::lang::Lang::from_code(&self.lang)
                .unwrap_or(hanstat_reading_core::lang::Lang::Zh);
            AnalyzerKind::from_label(&self.analyzer, lang)
        })
    }

    pub fn effective_tier(&self) -> u8 {
        if self.quality_tier > 0 {
            self.quality_tier
        } else {
            self.analyzer_kind().quality_tier()
        }
    }

    /// Compare precedence against `other`. Higher quality tier always wins.
    pub fn cmp_precedence(&self, other: &Self) -> Ordering {
        compare_analysis_precedence(
            self.effective_tier(),
            &self.model_version,
            self.analyzed_at,
            &self.hash,
            other.effective_tier(),
            &other.model_version,
            other.analyzed_at,
            &other.hash,
        )
    }

    /// Whether to use this analysis instead of analysing the book here. Only a
    /// better analyzer than `local_tier` counts: this device's own analysis has
    /// the user's names and word lists in it, an equal one from elsewhere does
    /// not. `chosen` is true when the user picked the lesser analyzer although
    /// a better one is installed; then nothing overrules them.
    pub fn beats_local(
        &self,
        lang: &str,
        encoding: &str,
        local_tier: u8,
        chosen: bool,
        device: &str,
    ) -> bool {
        // What this device made with a full analyzer and an extra (the LLM
        // review) since turned off is out of date, not better.
        let own_extra = self.is_from(device) && local_tier >= TIER_FULL;
        !chosen
            && !own_extra
            && self.matches_book(lang, encoding)
            && self.effective_tier() > local_tier
    }

    fn is_from(&self, device: &str) -> bool {
        !device.is_empty() && self.source_device == device
    }

    /// True if `self` is strictly preferred over `other`.
    pub fn beats(&self, other: &Self) -> bool {
        self.cmp_precedence(other) == Ordering::Greater
    }

    /// True if `self` is preferred over `other` (or `other` is absent).
    pub fn beats_opt(&self, other: Option<&Self>) -> bool {
        match other {
            None => true,
            Some(o) => self.beats(o),
        }
    }

    /// True if `self` applies to a book configured with `(lang, encoding)`.
    /// Empty encoding in either side matches `"auto"` / unspecified.
    pub fn matches_book(&self, lang: &str, encoding: &str) -> bool {
        if !self.lang.eq_ignore_ascii_case(lang.trim()) {
            return false;
        }
        let norm = |e: &str| {
            // The platforms spell them differently: `windows1252`, `windows-1252`.
            let mut t = e.to_ascii_lowercase();
            t.retain(|c| c.is_ascii_alphanumeric());
            if t == "auto" { String::new() } else { t }
        };
        norm(&self.encoding) == norm(encoding)
    }
}

pub fn is_analysis_hash(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_valid_analysis_meta(meta: &AnalysisMeta) -> bool {
    meta.format == ANALYSIS_FORMAT_VERSION
        && is_analysis_hash(&meta.hash)
        && meta.bytes > 0
        && meta.bytes <= MAX_ANALYSIS_BYTES
        && !meta.lang.trim().is_empty()
        && meta.lang.len() <= 16
        && !meta.lang.chars().any(char::is_control)
        && meta.encoding.len() <= 64
        && !meta.encoding.chars().any(char::is_control)
        && !meta.analyzer.trim().is_empty()
        && meta.analyzer.len() <= 64
        && !meta.analyzer.chars().any(char::is_control)
        && meta.model_version.len() <= 64
        && !meta.model_version.chars().any(char::is_control)
        && meta.source_platform.len() <= 32
        && !meta.source_platform.chars().any(char::is_control)
        && meta.source_device.len() <= 128
        && !meta.source_device.chars().any(char::is_control)
}

/// One non-navigation section of a book's portable analysis.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SyncedSection {
    /// Original section index in `extract::Book::sections` (or logical order).
    pub index: u32,
    /// EPUB spine href if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Human-readable chapter title.
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub label: String,
    /// Character count (or word count for Latin-script books, matching Android `SectionAnalysis`).
    pub total_chars: u32,
    /// Raw counted-letter/Han/Hangul total (`class_counts[0]`).
    pub han_total: u64,
    /// Distinct characters concatenated in order, paired with `char_counts`.
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub chars: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub char_counts: Vec<u32>,
    /// Flattened `(string_id, count)` pairs into [`SyncedBookAnalysis::strings`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<u32>,
    /// Flattened `(string_id, count)` pairs for Korean grammar forms (`"form / TAG"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grammar: Vec<u32>,
    /// Flattened `(string_id, count)` pairs for proper nouns (Korean Kiwi / Japanese Sudachi).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proper_names: Vec<u32>,
    /// Flattened `(string_id, count)` pairs for unglued tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unglued: Vec<u32>,
}

/// Complete portable analysis payload stored as a single zstd-compressed file.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SyncedBookAnalysis {
    pub meta: AnalysisMeta,
    pub book_id: String,
    /// Chinese script variant (`"Simplified"`, `"Traditional"`, `"Mixed"`, `"Unknown"`).
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub variant: String,
    /// Names automatically discovered/forced during segmentation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_names: Vec<String>,
    /// Suggested names the authoring device left out of the book's difficulty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recommended_names: Vec<String>,
    /// Extraction / script folding / normalization notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Interned string table referenced by section `(string_id, count)` lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strings: Vec<String>,
    /// Non-navigation sections in reading order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SyncedSection>,
}

/// Helper to build the interned string table cleanly.
#[derive(Default)]
pub struct StringInterner {
    index: BTreeMap<String, u32>,
    strings: Vec<String>,
}

impl StringInterner {
    pub fn id(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_owned());
        self.index.insert(s.to_owned(), i);
        i
    }

    /// In the order of the words, so that the same counts make the same file.
    pub fn push_pairs<'a>(&mut self, pairs: impl IntoIterator<Item = (&'a str, u32)>) -> Vec<u32> {
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_unstable();
        let mut out = Vec::with_capacity(pairs.len() * 2);
        for (k, n) in pairs {
            if n > 0 && !k.is_empty() {
                out.push(self.id(k));
                out.push(n);
            }
        }
        out
    }

    pub fn into_strings(self) -> Vec<String> {
        self.strings
    }
}

pub fn content_hash_16(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Validate decoded payload structure and bounds.
pub fn validate_synced_analysis(a: &SyncedBookAnalysis) -> Result<(), String> {
    if !crate::lan::is_book_id(&a.book_id) {
        return Err("Invalid book_id in synced analysis.".to_owned());
    }
    if a.meta.format != ANALYSIS_FORMAT_VERSION {
        return Err(format!("Unsupported analysis format {}.", a.meta.format));
    }
    if a.meta.lang.trim().is_empty() || a.meta.lang.len() > 16 {
        return Err("Invalid language in synced analysis.".to_owned());
    }
    if a.meta.analyzer.trim().is_empty() || a.meta.analyzer.len() > 64 {
        return Err("Invalid analyzer in synced analysis.".to_owned());
    }
    if a.sections.len() > MAX_ANALYSIS_SECTIONS {
        return Err("Too many sections in synced analysis.".to_owned());
    }
    if a.strings.len() > MAX_ANALYSIS_STRINGS {
        return Err("Too many interned strings in synced analysis.".to_owned());
    }
    let n_strings = a.strings.len() as u32;
    let check_pairs = |pairs: &[u32]| -> Result<(), String> {
        if !pairs.len().is_multiple_of(2) {
            return Err("Corrupt odd-length count table in synced analysis.".to_owned());
        }
        for &[idx, _] in pairs.as_chunks::<2>().0 {
            if idx >= n_strings {
                return Err("Out-of-bounds string index in synced analysis.".to_owned());
            }
        }
        Ok(())
    };
    for s in &a.sections {
        if s.chars.chars().count() != s.char_counts.len() {
            return Err("Mismatched char counts in synced analysis.".to_owned());
        }
        check_pairs(&s.words)?;
        check_pairs(&s.grammar)?;
        check_pairs(&s.proper_names)?;
        check_pairs(&s.unglued)?;
    }
    Ok(())
}

/// Encode `analysis` to zstd-compressed bytes and return `(bytes, finalized_meta)` with
/// `hash` and `bytes` populated from the exact compressed output.
pub fn encode_synced_analysis(
    analysis: &SyncedBookAnalysis,
) -> Result<(Vec<u8>, AnalysisMeta), String> {
    let mut normalized = analysis.clone();
    normalized.meta.format = ANALYSIS_FORMAT_VERSION;
    normalized.meta.hash.clear();
    normalized.meta.bytes = 0;
    normalized.meta.quality_tier = normalized.meta.effective_tier();
    validate_synced_analysis(&normalized)?;
    let json = serde_json::to_vec(&normalized).map_err(|e| format!("Encode analysis: {e}"))?;
    let compressed =
        zstd::bulk::compress(&json, 6).map_err(|e| format!("Compress analysis: {e}"))?;
    if compressed.len() as u64 > MAX_ANALYSIS_BYTES {
        return Err("Compressed book analysis exceeds 16 MiB limit.".to_owned());
    }
    let mut meta = normalized.meta;
    meta.hash = content_hash_16(&compressed);
    meta.bytes = compressed.len() as u64;
    Ok((compressed, meta))
}

/// Decode and validate a zstd-compressed [`SyncedBookAnalysis`] blob, populating
/// `meta.hash` and `meta.bytes` from the verified wire bytes.
pub fn decode_synced_analysis(bytes: &[u8]) -> Result<SyncedBookAnalysis, String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_ANALYSIS_BYTES {
        return Err("Synced analysis blob is empty or exceeds size limit.".to_owned());
    }
    let mut decoder =
        zstd::stream::read::Decoder::new(bytes).map_err(|e| format!("Decode zstd: {e}"))?;
    let mut json = Vec::new();
    decoder
        .by_ref()
        .take((MAX_ANALYSIS_DECOMPRESSED_BYTES + 1) as u64)
        .read_to_end(&mut json)
        .map_err(|e| format!("Decompress analysis: {e}"))?;
    if json.len() > MAX_ANALYSIS_DECOMPRESSED_BYTES {
        return Err("Decompressed book analysis exceeds size limit.".to_owned());
    }
    let mut parsed: SyncedBookAnalysis =
        serde_json::from_slice(&json).map_err(|e| format!("Parse analysis JSON: {e}"))?;
    parsed.meta.hash = content_hash_16(bytes);
    parsed.meta.bytes = bytes.len() as u64;
    parsed.meta.quality_tier = parsed.meta.effective_tier();
    validate_synced_analysis(&parsed)?;
    Ok(parsed)
}

/// Read only the metadata from a `.zst` analysis file on disk. It is the first
/// thing in the file, so the counts after it (megabytes for a novel, and every
/// sync asks for every book) stay packed. Files are checked when written.
pub fn read_analysis_meta(path: &Path) -> Option<AnalysisMeta> {
    let bytes = std::fs::read(path).ok()?;
    let Some(mut meta) = peek_meta(bytes.as_slice()) else {
        return decode_synced_analysis(&bytes).ok().map(|a| a.meta);
    };
    meta.hash = content_hash_16(&bytes);
    meta.bytes = bytes.len() as u64;
    is_valid_analysis_meta(&meta).then_some(meta)
}

/// As [`read_analysis_meta`], without `hash` and `bytes`: reads the start of
/// the file only.
pub fn read_analysis_head(path: &Path) -> Option<AnalysisMeta> {
    peek_meta(std::fs::File::open(path).ok()?)
}

fn peek_meta(file: impl Read) -> Option<AnalysisMeta> {
    const START: &[u8] = b"{\"meta\":";
    let mut head = Vec::new();
    let decoder = zstd::stream::read::Decoder::new(file).ok()?;
    decoder.take(8 * 1024).read_to_end(&mut head).ok()?;
    let mut meta = serde_json::Deserializer::from_slice(head.strip_prefix(START)?)
        .into_iter::<AnalysisMeta>()
        .next()?
        .ok()?;
    meta.quality_tier = meta.effective_tier();
    (meta.format == ANALYSIS_FORMAT_VERSION).then_some(meta)
}

/// Read and decode a full `.zst` analysis file on disk.
pub fn read_synced_analysis(path: &Path) -> Option<SyncedBookAnalysis> {
    let bytes = std::fs::read(path).ok()?;
    decode_synced_analysis(&bytes).ok()
}

/// Atomically write compressed analysis bytes to `path` only if `incoming_meta` beats
/// any existing analysis already stored at `path`. Returns `Ok(true)` if written.
pub fn save_synced_analysis_if_better(
    path: &Path,
    compressed_bytes: &[u8],
) -> Result<(bool, AnalysisMeta), String> {
    let incoming = decode_synced_analysis(compressed_bytes)?;
    if let Some(existing) = read_analysis_meta(path)
        && !incoming.meta.beats(&existing)
    {
        return Ok((false, existing));
    }
    write_analysis(path, compressed_bytes)?;
    Ok((true, incoming.meta))
}

/// Store the analysis this device (`meta.source_device`) just made. It replaces
/// the device's own earlier one even from a higher tier (the LLM review was
/// turned off), unless only the fallback analyzer made it. With the same counts
/// the stored file stays, whoever made it, so nothing is sent again.
pub fn save_own_analysis(path: &Path, analysis: &SyncedBookAnalysis) -> Result<bool, String> {
    let (bytes, meta) = encode_synced_analysis(analysis)?;
    if let Some(existing) = read_analysis_meta(path) {
        let own = existing.is_from(&meta.source_device) && meta.effective_tier() >= TIER_FULL;
        if !own && !meta.beats(&existing) {
            return Ok(false);
        }
        if existing.effective_tier() == meta.effective_tier()
            && existing.model_version == meta.model_version
            && existing.matches_book(&meta.lang, &meta.encoding)
            && let Some(stored) = read_synced_analysis(path)
            && stored.strings == analysis.strings
            && stored.sections == analysis.sections
            && stored.auto_names == analysis.auto_names
            && stored.recommended_names == analysis.recommended_names
        {
            return Ok(false);
        }
    }
    write_analysis(path, &bytes)?;
    Ok(true)
}

/// The Dropbox analyses nobody refers to any more. `listed`: every file in the
/// analysis folder with its upload time; `kept`: the paths all devices name.
/// One uploaded in the last day may belong to a device that has yet to say so.
pub fn obsolete_analysis_paths(
    listed: &[(String, u64)],
    kept: &[String],
    now_ms: u64,
) -> Vec<String> {
    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    let kept: std::collections::BTreeSet<String> =
        kept.iter().map(|p| p.to_ascii_lowercase()).collect();
    listed
        .iter()
        .filter(|(path, at)| {
            let lower = path.to_ascii_lowercase();
            lower.starts_with("/analysis/")
                && lower.ends_with(".zst")
                && !kept.contains(&lower)
                && at.saturating_add(DAY_MS) < now_ms
        })
        .map(|(path, _)| path.clone())
        .collect()
}

fn write_analysis(path: &Path, compressed_bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create synced-analysis dir: {e}"))?;
    }
    let tmp = path.with_extension("zst.tmp");
    std::fs::write(&tmp, compressed_bytes)
        .map_err(|e| format!("Write temp synced analysis: {e}"))?;
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::write(path, compressed_bytes)
            .map_err(|e| format!("Write synced analysis: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(analyzer: AnalyzerKind, version: &str, at: u64) -> SyncedBookAnalysis {
        let mut it = StringInterner::default();
        let words = it.push_pairs([("아이", 12), ("죽이다", 5), ("싶다", 4)]);
        let grammar = it.push_pairs([("-고 / EC", 9), ("-은 / ETM", 7)]);
        let proper_names = it.push_pairs([("주연", 15)]);
        SyncedBookAnalysis {
            meta: AnalysisMeta {
                format: ANALYSIS_FORMAT_VERSION,
                hash: String::new(),
                bytes: 0,
                lang: "ko".into(),
                encoding: "auto".into(),
                analyzer: analyzer.id().into(),
                quality_tier: analyzer.quality_tier(),
                model_version: version.into(),
                analyzed_at: at,
                source_platform: "desktop".into(),
                source_device: "pc".into(),
            },
            book_id: "a".repeat(64),
            variant: String::new(),
            auto_names: vec!["주연".into()],
            recommended_names: Vec::new(),
            notes: vec!["Kiwi note".into()],
            strings: it.into_strings(),
            sections: vec![SyncedSection {
                index: 0,
                href: Some("ch1.xhtml".into()),
                label: "Chapter 1".into(),
                total_chars: 120,
                han_total: 120,
                chars: "아이죽".into(),
                char_counts: vec![12, 12, 5],
                words,
                grammar,
                proper_names,
                unglued: Vec::new(),
            }],
        }
    }

    #[test]
    fn round_trip_and_quality_wins_on_disk() {
        let dir = std::env::temp_dir().join(format!("yedu-sync-an-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("book.zst");

        let kiwi = sample(AnalyzerKind::Kiwi, "0.26.0", 1_000);
        let (kiwi_bytes, kiwi_meta) = encode_synced_analysis(&kiwi).unwrap();
        assert!(is_valid_analysis_meta(&kiwi_meta));
        let decoded = decode_synced_analysis(&kiwi_bytes).unwrap();
        assert_eq!(decoded.meta, kiwi_meta);
        assert_eq!(decoded.sections.len(), 1);
        assert_eq!(decoded.strings.len(), 6);

        let (wrote, _) = save_synced_analysis_if_better(&path, &kiwi_bytes).unwrap();
        assert!(wrote);

        // Newer fallback must NEVER overwrite Kiwi.
        let fallback = sample(AnalyzerKind::KoreanFallback, "", 9_999_999);
        let (fb_bytes, _) = encode_synced_analysis(&fallback).unwrap();
        let (wrote_fb, kept) = save_synced_analysis_if_better(&path, &fb_bytes).unwrap();
        assert!(!wrote_fb);
        assert_eq!(kept.analyzer, "kiwi");

        // Newer Kiwi replaces older Kiwi.
        let kiwi_newer = sample(AnalyzerKind::Kiwi, "0.26.0", 2_000);
        let (newer_bytes, _) = encode_synced_analysis(&kiwi_newer).unwrap();
        let (wrote_newer, kept2) = save_synced_analysis_if_better(&path, &newer_bytes).unwrap();
        assert!(wrote_newer);
        assert_eq!(kept2.analyzed_at, 2_000);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn metadata_is_read_without_the_counts() {
        let (bytes, meta) =
            encode_synced_analysis(&sample(AnalyzerKind::Kiwi, "0.26.0", 1)).unwrap();
        let head = AnalysisMeta {
            hash: String::new(),
            bytes: 0,
            ..meta
        };
        assert_eq!(peek_meta(bytes.as_slice()), Some(head));
        assert_eq!(peek_meta(b"junk".as_slice()), None);
    }

    #[test]
    fn equal_analyses_never_replace_local_ones() {
        let mut meta = sample(AnalyzerKind::Ltp, "ltp", 1).meta;
        meta.lang = "zh".into();
        meta.encoding = "windows-1252".into();
        assert!(meta.beats_local("zh", "windows1252", 10, false, "phone"));
        assert!(!meta.beats_local("zh", "windows1252", 30, false, "phone"));
        assert!(!meta.beats_local("zh", "windows1252", 10, true, "phone"));
        assert!(!meta.beats_local("zh", "utf-8", 10, false, "phone"));
        // The LLM review: another computer's counts, this one's is out of date.
        meta.quality_tier = 40;
        assert!(meta.beats_local("zh", "windows1252", 30, false, "phone"));
        assert!(!meta.beats_local("zh", "windows1252", 30, false, "pc"));
        assert!(meta.beats_local("zh", "windows1252", 10, false, "pc"));
    }

    #[test]
    fn own_replaces_own() {
        let dir = std::env::temp_dir().join(format!("yedu-own-an-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("book.zst");
        let mut reviewed = sample(AnalyzerKind::LtpLlm, "ltp-llm", 1);
        assert!(save_own_analysis(&path, &reviewed).unwrap());
        // Only the time differs: the file and its hash stay.
        reviewed.meta.analyzed_at = 5;
        assert!(!save_own_analysis(&path, &reviewed).unwrap());
        assert_eq!(read_analysis_meta(&path).unwrap().analyzed_at, 1);
        let plain = sample(AnalyzerKind::Ltp, "ltp", 6);
        assert!(save_own_analysis(&path, &plain).unwrap());
        assert!(!save_own_analysis(&path, &sample(AnalyzerKind::Jieba, "", 7)).unwrap());
        assert_eq!(read_analysis_meta(&path).unwrap().analyzer, "ltp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_old_unnamed_uploads_are_obsolete() {
        let day = 24 * 60 * 60 * 1000;
        let listed = [
            ("/analysis/a/1.zst".to_owned(), 0),
            ("/analysis/a/2.zst".to_owned(), 0),
            ("/analysis/a/3.zst".to_owned(), 2 * day),
        ];
        let kept = ["/Analysis/A/2.zst".to_owned()];
        let gone = obsolete_analysis_paths(&listed, &kept, 2 * day);
        assert_eq!(gone, ["/analysis/a/1.zst"]);
    }
}

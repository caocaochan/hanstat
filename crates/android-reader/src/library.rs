use crate::vocab::{AnalyzedWordRow, VocabMatcher};
use crate::{ReaderBook, ReaderError};
use hanstat_reading_core::analysis_quality::AnalyzerKind;
use hanstat_reading_core::known::read_selection as select_read_words;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::series;
use hanstat_reading_core::word_counts as core_wc;
use hanstat_stats::plan::{
    self, BookProfile, DEFAULT_LOOKAHEAD, Library as PlanLibrary, Objective, Params as PlanParams,
    Study,
};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

// 4: profiles store `lang` (all 6 languages) instead of binary `korean`.
// 5: `total_characters` of a Latin-script book counts its words.
// 6: profiles record `analyzer` (`AnalyzerKind`) and `synced_from` for quality-wins & fallback matching.
const PROFILE_VERSION: u32 = 6;
/// Word-lookup budget for mobile beam search (~0.2–0.5 s on a phone CPU).
const ANDROID_SEARCH_BUDGET: f64 = 2e8;
const ANDROID_MAX_BEAM_WIDTH: usize = 16;

#[derive(Serialize, Deserialize)]
pub(crate) struct PersistedProfile {
    version: u32,
    lang: Lang,
    total_characters: u32,
    total_words: u32,
    chars: Vec<(char, u32)>,
    pub(crate) words: Vec<(String, u32)>,
    /// Names the analysis forced on its own (desktop profile `names`), for
    /// the reader's cut. Absent in older profiles.
    #[serde(default)]
    pub(crate) names: Vec<String>,
    /// Canonical analyzer that produced this profile.
    #[serde(default)]
    pub(crate) analyzer: AnalyzerKind,
    /// Authoring platform when materialized from a synced analysis (`None` if local).
    #[serde(default)]
    pub(crate) synced_from: Option<String>,
}

/// How often some books use a word, for the dictionary popup's header
/// (shared core in `hanstat_reading_core::word_counts`).
#[derive(uniffi::Object, Default)]
pub struct WordCounts(pub(crate) core_wc::WordCounts);

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WordCount {
    pub times: u32,
    pub books: u32,
}

#[uniffi::export]
impl WordCounts {
    /// Count the words of the profiles at `paths` (missing or unreadable
    /// ones left out). Call off the main thread.
    #[uniffi::constructor]
    pub fn of_profiles(paths: Vec<String>) -> Arc<Self> {
        let mut c = core_wc::WordCounts::default();
        for p in paths {
            if let Some(profile) = load_profile(Path::new(&p)) {
                c.add(&profile.words);
            }
        }
        Arc::new(WordCounts(c))
    }

    /// Books counted.
    pub fn books(&self) -> u32 {
        self.0.books()
    }

    /// (times, books) for `word`, in either script.
    pub fn get(&self, word: String) -> Option<WordCount> {
        self.0
            .get(&word)
            .map(|(times, books)| WordCount { times, books })
    }
}

/// "12× in this book · 340× in 25 books", or what of it is known (shared
/// `hanstat_reading_core::word_counts::counts_line`).
#[uniffi::export]
pub fn word_counts_line(book: Option<u32>, library: Option<WordCount>) -> Option<String> {
    core_wc::counts_line(book, library.map(|c| (c.times, c.books)))
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ShelfBookSummary {
    pub lang: String,
    pub total_characters: u32,
    pub unique_characters: u32,
    pub total_words: u32,
    pub unique_words: u32,
    pub known_word_occurrences: u32,
    pub known_unique_words: u32,
    pub unknown_unique_words: u32,
    pub coverage_percent: f32,
    pub words_for_98: u32,
    pub analyzer_label: String,
    pub is_fallback: bool,
    pub synced_from: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncedAnalysisImportResult {
    pub accepted: bool,
    pub meta_json: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MarkReadPreview {
    pub total_eligible: u32,
    pub newly_learned_count: u32,
    pub selected_words: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathBookInput {
    pub book_id: String,
    pub title: String,
    pub profile_path: String,
    pub series: String,
    pub series_index_tenths: Option<i32>,
    pub progress_percent: u8,
    pub opened_at: i64,
    pub style_offset: f64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathStep {
    pub book_id: String,
    pub started_progress: u8,
    pub now_coverage_percent: f32,
    pub before_coverage_percent: f32,
    pub after_coverage_percent: f32,
    pub gained_words: u32,
    pub study_now: Option<u32>,
    pub words_taught: u32,
    pub words_to_study: u32,
    pub lookups: u32,
    pub learned_so_far: u32,
    pub study_words: Vec<AnalyzedWordRow>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathOptions {
    pub study_before_book: bool,
    pub target_percent: f32,
    /// When `Some(n)`, study up to `n` highest-value words per book instead of targeting `target_percent`.
    pub fixed_words: Option<u32>,
    /// `false` = Peak (minimize worst step / maximize lowest start); `true` = Total.
    pub optimize_total: bool,
    /// Future-book lookahead weight (`0.0..=10.0`, desktop default `2.0`).
    pub lookahead: f32,
    /// In Study mode, words met `>= min_count` while reading also carry into later books.
    pub incidental_learning: bool,
    /// Read every series' volumes consecutively as a block (series are always kept in volume order).
    pub keep_series: bool,
    pub min_count: u32,
    pub read_percent: u8,
    /// Explicit book order chosen by the user; when non-empty, books are evaluated in this order.
    pub manual_order: Vec<String>,
    /// Profiles of books already marked read, so their word meetings carry into Learn while reading.
    pub read_profile_paths: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathResult {
    pub steps: Vec<ReadingPathStep>,
    pub total_words_to_study: u32,
    pub peak_words_to_study: u32,
    pub total_words_taught: u32,
    pub total_lookups: u64,
    pub min_step_coverage: f32,
    pub path_vocab_known: u32,
    pub path_vocab_total: u32,
}

fn save_profile(path: &Path, profile: &PersistedProfile) -> Result<(), ReaderError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| ReaderError::Open {
            detail: format!("Failed to create analysis cache dir: {e}"),
        })?;
    }
    let json = serde_json::to_vec(profile).map_err(|e| ReaderError::Open {
        detail: format!("Failed to encode analysis profile: {e}"),
    })?;
    let compressed = zstd::bulk::compress(&json, 3).map_err(|e| ReaderError::Open {
        detail: format!("Failed to compress analysis profile: {e}"),
    })?;
    let tmp = path.with_extension("bin.tmp");
    fs::write(&tmp, &compressed).map_err(|e| ReaderError::Open {
        detail: format!("Failed to write analysis profile: {e}"),
    })?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, &compressed).map_err(|e| ReaderError::Open {
            detail: format!("Failed to persist analysis profile: {e}"),
        })?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

/// A profile's word counts, then the names its analysis found.
pub(crate) type ProfileWords = (Vec<(String, u32)>, Vec<String>);

/// A profile's word counts and analysis-found names, for the reader's cut.
pub(crate) fn load_profile_words(path: &Path) -> Option<ProfileWords> {
    load_profile(path).map(|p| (p.words, p.names))
}

#[derive(Serialize, Deserialize)]
struct PersistedPositions {
    version: u32,
    sections: Vec<(Option<String>, u64, u64)>,
    words: Vec<Vec<(u32, u32)>>,
}

fn positions_sidecar_path(profile_path: &Path) -> std::path::PathBuf {
    let mut s = profile_path.as_os_str().to_os_string();
    s.push(".pos");
    std::path::PathBuf::from(s)
}

fn save_positions(profile_path: &Path, pos: &hanstat_stats::plan::BookPositions) {
    let payload = PersistedPositions {
        version: PROFILE_VERSION,
        sections: pos
            .sections
            .iter()
            .map(|s| (s.href.clone(), s.start, s.words))
            .collect(),
        words: pos.words.clone(),
    };
    let Ok(json) = serde_json::to_vec(&payload) else {
        return;
    };
    let Ok(compressed) = zstd::bulk::compress(&json, 3) else {
        return;
    };
    let target = positions_sidecar_path(profile_path);
    let _ = fs::write(&target, compressed);
}

pub(crate) fn load_positions(profile_path: &Path) -> Option<hanstat_stats::plan::BookPositions> {
    let p: PersistedPositions = read_packed(&positions_sidecar_path(profile_path))?;
    if p.version != PROFILE_VERSION {
        return None;
    }
    Some(hanstat_stats::plan::BookPositions {
        sections: p
            .sections
            .into_iter()
            .map(|(href, start, words)| hanstat_stats::plan::PosSection { href, start, words })
            .collect(),
        words: p.words,
    })
}

/// Unpacked as a whole: `serde_json` takes a reader's bytes one by one, which on a word list
/// costs several times what the parsing does.
fn read_packed<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let packed = fs::read(path).ok()?;
    let json = zstd::stream::decode_all(packed.as_slice()).ok()?;
    drop(packed);
    serde_json::from_slice(&json).ok()
}

pub(crate) fn load_profile(path: &Path) -> Option<PersistedProfile> {
    let profile: PersistedProfile = read_packed(path)?;
    (profile.version == PROFILE_VERSION).then_some(profile)
}

fn summarize_profile(profile: &PersistedProfile, matcher: &VocabMatcher) -> ShelfBookSummary {
    let lang = profile.lang;
    let mut non_name_total = 0u32;
    let mut known_occ = 0u32;
    let mut known_unique = 0u32;
    let mut unknown_unique = 0u32;
    let mut unknown_counts: Vec<u32> = Vec::new();

    let names = matcher.book_names(profile.names.iter().map(String::as_str), lang);
    let ko_fallback = profile.analyzer == AnalyzerKind::KoreanFallback;
    for (w, count) in &profile.words {
        let count = *count;
        if matcher.skip_hapax && count <= 1 {
            continue;
        }
        let known = matcher.status_for_analysis(w, lang, ko_fallback).is_known();
        if !known && names.marks(w) {
            continue;
        }
        non_name_total = non_name_total.saturating_add(count);
        if known {
            known_occ = known_occ.saturating_add(count);
            known_unique += 1;
        } else {
            unknown_unique += 1;
            unknown_counts.push(count);
        }
    }

    let denom = if non_name_total > 0 {
        non_name_total
    } else {
        profile.total_words
    };
    let coverage_percent = if denom > 0 {
        (known_occ as f64 / denom as f64 * 100.0) as f32
    } else {
        100.0
    };

    // Unknown counts are already descending because profile.words is sorted descending.
    let target_98 = ((denom as f64) * 0.98).ceil() as u64;
    let mut running = known_occ as u64;
    let mut words_for_98 = 0u32;
    for count in unknown_counts {
        if running >= target_98 {
            break;
        }
        running += count as u64;
        words_for_98 += 1;
    }

    ShelfBookSummary {
        lang: lang.tag().to_owned(),
        total_characters: profile.total_characters,
        unique_characters: profile.chars.len() as u32,
        total_words: profile.total_words,
        unique_words: profile.words.len() as u32,
        known_word_occurrences: known_occ,
        known_unique_words: known_unique,
        unknown_unique_words: unknown_unique,
        coverage_percent,
        words_for_98,
        analyzer_label: profile.analyzer.label().to_owned(),
        is_fallback: profile.analyzer.is_fallback(),
        synced_from: profile.synced_from.clone(),
    }
}

#[uniffi::export]
pub fn build_and_save_book_profile(
    book: Arc<ReaderBook>,
    matcher: Arc<VocabMatcher>,
    cache_path: String,
    lang_override: Option<String>,
) -> Result<ShelfBookSummary, ReaderError> {
    let info = book.info();
    let lang = lang_override
        .as_deref()
        .and_then(Lang::from_code)
        .unwrap_or_else(|| Lang::from_code(&info.lang).unwrap_or(Lang::Zh));
    let full = crate::analysis::book_sections_full(&book, lang, &matcher);
    let names = full.auto_names;
    let sections = full.sections;
    let analyzer = full.analyzer;

    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_characters = 0u32;
    let mut total_words = 0u32;
    let mut pos_sections = Vec::with_capacity(sections.len());
    let mut word_sec_hits: FxHashMap<String, Vec<(u32, u32)>> = FxHashMap::default();
    let mut running_start = 0u64;

    for (sec_idx, sec) in sections.into_iter().enumerate() {
        let sec_w = u64::from(sec.total_words);
        pos_sections.push(hanstat_stats::plan::PosSection {
            href: None,
            start: running_start,
            words: sec_w,
        });
        running_start += sec_w;
        total_characters = total_characters.saturating_add(sec.total_chars);
        total_words = total_words.saturating_add(sec.total_words);
        for (ch, n) in sec.chars {
            *chars.entry(ch).or_default() += n;
        }
        for (w, n) in sec.words {
            *words.entry(w.clone()).or_default() += n;
            word_sec_hits
                .entry(w)
                .or_default()
                .push((sec_idx as u32, n));
        }
    }

    let chars =
        crate::vocab::fold_char_counts(chars, lang.is_zh() && matcher.matches_script_variants());
    let mut char_vec: Vec<(char, u32)> = chars.into_iter().collect();
    char_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut word_vec: Vec<(String, u32)> = words.into_iter().collect();
    word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let pos_words: Vec<Vec<(u32, u32)>> = word_vec
        .iter()
        .map(|(w, _)| word_sec_hits.remove(w).unwrap_or_default())
        .collect();
    let book_positions = hanstat_stats::plan::BookPositions {
        sections: pos_sections,
        words: pos_words,
    };

    let profile = PersistedProfile {
        version: PROFILE_VERSION,
        lang,
        total_characters,
        total_words,
        chars: char_vec,
        words: word_vec,
        names,
        analyzer,
        synced_from: None,
    };

    save_profile(Path::new(&cache_path), &profile)?;
    save_positions(Path::new(&cache_path), &book_positions);
    Ok(summarize_profile(&profile, &matcher))
}

/// Validate and store an incoming zstd-compressed `SyncedBookAnalysis` at `synced_path`
/// only if its quality tier/version/timestamp beats any existing analysis at `synced_path`.
#[uniffi::export]
pub fn import_synced_book_analysis(
    synced_path: String,
    bytes: Vec<u8>,
) -> Result<SyncedAnalysisImportResult, ReaderError> {
    let (accepted, meta) =
        hanstat_sync::analysis::save_synced_analysis_if_better(Path::new(&synced_path), &bytes)
            .map_err(|detail| ReaderError::Open { detail })?;
    let meta_json = serde_json::to_string(&meta).map_err(|e| ReaderError::Open {
        detail: e.to_string(),
    })?;
    Ok(SyncedAnalysisImportResult {
        accepted,
        meta_json,
    })
}

/// Read the validated `AnalysisMeta` JSON from `synced_path`, if present and valid.
#[uniffi::export]
pub fn read_synced_analysis_meta_json(synced_path: String) -> Option<String> {
    let meta = hanstat_sync::analysis::read_analysis_meta(Path::new(&synced_path))?;
    serde_json::to_string(&meta).ok()
}

/// True if `synced_path` contains a valid analysis matching `(lang, encoding)` that
/// should be used instead of analysing the book here
/// (`AnalysisMeta::beats_local`).
#[uniffi::export]
pub fn synced_analysis_beats_local(
    synced_path: String,
    lang: String,
    encoding: String,
    segmenter_override: Option<String>,
) -> bool {
    let Some(meta) = hanstat_sync::analysis::read_analysis_head(Path::new(&synced_path)) else {
        return false;
    };
    let parsed_lang = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let (local_kind, _) =
        crate::analysis::local_analyzer_kind(parsed_lang, segmenter_override.as_deref());
    let chosen = parsed_lang.is_zh()
        && segmenter_override
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("jieba"));
    // An analysis of this phone never outranks what it can do now, unless its
    // model is gone, and then it is the better one.
    meta.beats_local(&lang, &encoding, local_kind.quality_tier(), chosen, "")
}

/// Materialize Android's cached `PersistedProfile` + `.pos` sidecar directly from a
/// synced portable `.zst` analysis blob without running local segmentation.
#[uniffi::export]
pub fn materialize_synced_book_profile(
    synced_path: String,
    cache_path: String,
    matcher: Arc<VocabMatcher>,
) -> Result<ShelfBookSummary, ReaderError> {
    let decoded = hanstat_sync::analysis::read_synced_analysis(Path::new(&synced_path))
        .ok_or_else(|| ReaderError::Open {
            detail: "Synced book analysis is missing or unreadable.".to_owned(),
        })?;
    let lang = Lang::from_code(&decoded.meta.lang).unwrap_or(Lang::Zh);
    let analyzer = decoded.meta.analyzer_kind();

    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_characters = 0u32;
    let mut total_words = 0u32;
    let mut pos_sections = Vec::with_capacity(decoded.sections.len());
    let mut word_sec_hits: FxHashMap<String, Vec<(u32, u32)>> = FxHashMap::default();
    let mut running_start = 0u64;
    // As a profile made here, without the analyzer's own proper nouns: those are
    // suggestions, and the user's names come with the matcher.
    let mut names = decoded.auto_names.clone();
    names.extend(decoded.recommended_names.iter().cloned());

    for (sec_idx, sec) in decoded.sections.iter().enumerate() {
        let mut sec_w = 0u64;
        for &[idx, n] in sec.words.as_chunks::<2>().0 {
            if let Some(w) = decoded.strings.get(idx as usize)
                && n > 0
            {
                sec_w += u64::from(n);
                total_words = total_words.saturating_add(n);
                *words.entry(w.clone()).or_default() += n;
                word_sec_hits
                    .entry(w.clone())
                    .or_default()
                    .push((sec_idx as u32, n));
            }
        }
        for (ch, &n) in sec.chars.chars().zip(&sec.char_counts) {
            *chars.entry(ch).or_default() += n;
        }
        total_characters = total_characters.saturating_add(sec.total_chars);
        pos_sections.push(hanstat_stats::plan::PosSection {
            href: sec.href.clone(),
            start: running_start,
            words: sec_w,
        });
        running_start += sec_w;
    }

    names.sort_unstable();
    names.dedup();
    let chars =
        crate::vocab::fold_char_counts(chars, lang.is_zh() && matcher.matches_script_variants());
    let mut char_vec: Vec<(char, u32)> = chars.into_iter().collect();
    char_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut word_vec: Vec<(String, u32)> = words.into_iter().collect();
    word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let pos_words: Vec<Vec<(u32, u32)>> = word_vec
        .iter()
        .map(|(w, _)| word_sec_hits.remove(w).unwrap_or_default())
        .collect();
    let book_positions = hanstat_stats::plan::BookPositions {
        sections: pos_sections,
        words: pos_words,
    };
    let synced_from = if decoded.meta.source_platform.trim().is_empty() {
        Some("another device".to_owned())
    } else {
        Some(decoded.meta.source_platform)
    };
    let profile = PersistedProfile {
        version: PROFILE_VERSION,
        lang,
        total_characters,
        total_words,
        chars: char_vec,
        words: word_vec,
        names,
        analyzer,
        synced_from,
    };

    save_profile(Path::new(&cache_path), &profile)?;
    save_positions(Path::new(&cache_path), &book_positions);
    Ok(summarize_profile(&profile, &matcher))
}

/// Analyze `book` locally and save both its `PersistedProfile` (`cache_path`) and
/// a portable `SyncedBookAnalysis` (`synced_path`, if it beats any existing synced
/// analysis), returning the resulting `ShelfBookSummary`.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn build_and_save_book_profile_with_sync(
    book: Arc<ReaderBook>,
    matcher: Arc<VocabMatcher>,
    cache_path: String,
    synced_path: String,
    book_id: String,
    encoding: String,
    lang_override: Option<String>,
    analyzed_at: u64,
    device_id: String,
) -> Result<ShelfBookSummary, ReaderError> {
    let info = book.info();
    let lang = lang_override
        .as_deref()
        .and_then(Lang::from_code)
        .unwrap_or_else(|| Lang::from_code(&info.lang).unwrap_or(Lang::Zh));
    let full = crate::analysis::book_sections_full(&book, lang, &matcher);
    let spine = &book.epub_ref().spine;
    let analyzer = full.analyzer;

    if hanstat_sync::lan::is_book_id(&book_id) {
        let mut interner = hanstat_sync::analysis::StringInterner::default();
        let synced_sections: Vec<hanstat_sync::analysis::SyncedSection> = full
            .sections
            .iter()
            .enumerate()
            .map(|(idx, sec)| {
                let mut cv: Vec<(char, u32)> = sec.chars.iter().map(|(&c, &n)| (c, n)).collect();
                cv.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                let href = spine.get(sec.spine as usize).cloned();
                hanstat_sync::analysis::SyncedSection {
                    index: sec.extract_index.unwrap_or(idx) as u32,
                    href,
                    label: sec.title.clone(),
                    total_chars: sec.total_chars,
                    han_total: sec.han_total,
                    chars: cv.iter().map(|(c, _)| *c).collect(),
                    char_counts: cv.iter().map(|(_, n)| *n).collect(),
                    words: interner.push_pairs(sec.words.iter().map(|(k, &v)| (k.as_str(), v))),
                    grammar: interner.push_pairs(sec.grammar.iter().map(|(k, &v)| (k.as_str(), v))),
                    proper_names: interner
                        .push_pairs(sec.proper_names.iter().map(|(k, &v)| (k.as_str(), v))),
                    unglued: interner.push_pairs(sec.unglued.iter().map(|(k, &v)| (k.as_str(), v))),
                }
            })
            .collect();
        let portable = hanstat_sync::analysis::SyncedBookAnalysis {
            meta: hanstat_sync::analysis::AnalysisMeta {
                format: hanstat_sync::analysis::ANALYSIS_FORMAT_VERSION,
                hash: String::new(),
                bytes: 0,
                lang: lang.tag().to_owned(),
                encoding,
                analyzer: analyzer.id().to_owned(),
                quality_tier: analyzer.quality_tier(),
                model_version: full.model_version.clone(),
                analyzed_at,
                source_platform: "android".to_owned(),
                source_device: device_id,
            },
            book_id,
            variant: full.variant.clone(),
            auto_names: full.auto_names.clone(),
            recommended_names: Vec::new(),
            notes: full.notes.clone(),
            strings: interner.into_strings(),
            sections: synced_sections,
        };
        let _ = hanstat_sync::analysis::save_own_analysis(Path::new(&synced_path), &portable);
    }

    let names = full.auto_names;
    let sections = full.sections;
    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_characters = 0u32;
    let mut total_words = 0u32;
    let mut pos_sections = Vec::with_capacity(sections.len());
    let mut word_sec_hits: FxHashMap<String, Vec<(u32, u32)>> = FxHashMap::default();
    let mut running_start = 0u64;

    for (sec_idx, sec) in sections.into_iter().enumerate() {
        let sec_w = u64::from(sec.total_words);
        pos_sections.push(hanstat_stats::plan::PosSection {
            href: None,
            start: running_start,
            words: sec_w,
        });
        running_start += sec_w;
        total_characters = total_characters.saturating_add(sec.total_chars);
        total_words = total_words.saturating_add(sec.total_words);
        for (ch, n) in sec.chars {
            *chars.entry(ch).or_default() += n;
        }
        for (w, n) in sec.words {
            *words.entry(w.clone()).or_default() += n;
            word_sec_hits
                .entry(w)
                .or_default()
                .push((sec_idx as u32, n));
        }
    }

    let chars =
        crate::vocab::fold_char_counts(chars, lang.is_zh() && matcher.matches_script_variants());
    let mut char_vec: Vec<(char, u32)> = chars.into_iter().collect();
    char_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut word_vec: Vec<(String, u32)> = words.into_iter().collect();
    word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let pos_words: Vec<Vec<(u32, u32)>> = word_vec
        .iter()
        .map(|(w, _)| word_sec_hits.remove(w).unwrap_or_default())
        .collect();
    let book_positions = hanstat_stats::plan::BookPositions {
        sections: pos_sections,
        words: pos_words,
    };

    let profile = PersistedProfile {
        version: PROFILE_VERSION,
        lang,
        total_characters,
        total_words,
        chars: char_vec,
        words: word_vec,
        names,
        analyzer,
        synced_from: None,
    };

    save_profile(Path::new(&cache_path), &profile)?;
    save_positions(Path::new(&cache_path), &book_positions);
    Ok(summarize_profile(&profile, &matcher))
}

#[uniffi::export]
pub fn summarize_cached_profiles(
    profile_paths: Vec<String>,
    matcher: Arc<VocabMatcher>,
) -> Vec<Option<ShelfBookSummary>> {
    profile_paths
        .into_par_iter()
        .map(|path| load_profile(Path::new(&path)).map(|p| summarize_profile(&p, &matcher)))
        .collect()
}

#[uniffi::export]
pub fn preview_mark_read(
    profile_path: String,
    matcher: Arc<VocabMatcher>,
    percent: u8,
    min_count: u32,
) -> Result<MarkReadPreview, ReaderError> {
    let profile = load_profile(Path::new(&profile_path)).ok_or_else(|| ReaderError::Open {
        detail: "Book analysis profile is not cached yet.".to_owned(),
    })?;
    let eligible = profile
        .words
        .iter()
        .filter(|(_, n)| *n >= min_count)
        .count() as u32;
    let selected = select_read_words(&profile.words, percent, min_count);
    let mut newly_learned = 0u32;
    let mut selected_words = Vec::with_capacity(selected.len());
    let names = matcher.book_names(profile.names.iter().map(String::as_str), profile.lang);
    let ko_fallback = profile.analyzer == AnalyzerKind::KoreanFallback;
    for (w, _) in selected {
        if !names.marks(w)
            && !matcher
                .status_for_analysis(w, profile.lang, ko_fallback)
                .is_known()
        {
            newly_learned += 1;
        }
        selected_words.push(w.clone());
    }
    Ok(MarkReadPreview {
        total_eligible: eligible,
        newly_learned_count: newly_learned,
        selected_words,
    })
}

/// The desktop's `known::across_books` (shared in reading-core): words in two
/// or more read books, met `min_count` or more times, that no book took.
#[uniffi::export]
pub fn compute_across_books_learned(
    profile_paths: Vec<String>,
    taken_words_per_book: Vec<Vec<String>>,
    min_count: u32,
    fold_chinese: bool,
) -> Vec<String> {
    reconcile_across_books(
        profile_paths,
        taken_words_per_book,
        min_count,
        fold_chinese,
        None,
    )
    .words
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AcrossReading {
    pub words: Vec<String>,
    pub profiles: u32,
    pub min_count: u32,
    pub fold: bool,
}

/// Pass the selections of all contributing marks, including books missing
/// from the device. Only successfully decoded profiles count toward coverage.
#[uniffi::export]
pub fn reconcile_across_books(
    profile_paths: Vec<String>,
    taken_words_per_book: Vec<Vec<String>>,
    min_count: u32,
    fold_chinese: bool,
    previous: Option<AcrossReading>,
) -> AcrossReading {
    use hanstat_sync::lan::{AcrossMeta, AcrossSync};
    let active = taken_words_per_book.len().max(profile_paths.len());
    let profiles: Vec<PersistedProfile> = profile_paths
        .iter()
        .filter_map(|p| load_profile(Path::new(p)))
        .collect();
    // One entry for all of the books' taken words: across_books only asks
    // whether any book took a word.
    let taken: Vec<String> = taken_words_per_book.into_iter().flatten().collect();
    let books: Vec<hanstat_reading_core::known::ReadCounts<'_>> = profiles
        .iter()
        .enumerate()
        .map(|(i, p)| {
            (
                p.words.as_slice(),
                if i == 0 { taken.as_slice() } else { &[][..] },
            )
        })
        .collect();
    let prior = previous
        .map(|p| AcrossSync {
            words: p.words,
            meta: AcrossMeta {
                profiles: p.profiles as usize,
                min_count: p.min_count,
                fold: p.fold,
            },
        })
        .unwrap_or_default();
    let result = AcrossSync {
        words: hanstat_reading_core::known::across_books(&books, min_count, fold_chinese),
        meta: AcrossMeta {
            profiles: profiles.len(),
            min_count,
            fold: fold_chinese,
        },
    }
    .refresh(prior, active);
    AcrossReading {
        words: result.words,
        profiles: result.meta.profiles as u32,
        min_count: result.meta.min_count,
        fold: result.meta.fold,
    }
}

struct PlannedPath {
    lib: PlanLibrary,
    path: plan::Path,
    known0: plan::Known,
    lang: Lang,
    inputs: Vec<ReadingPathBookInput>,
}

fn plan_reading_path(
    inputs: Vec<ReadingPathBookInput>,
    matcher: &VocabMatcher,
    options: &ReadingPathOptions,
) -> Option<PlannedPath> {
    let effective_min = options.min_count.max(1);
    let effective_pct = options.read_percent.clamp(1, 100);
    let target_percent = f64::from(options.target_percent.clamp(50.0, 100.0));
    let lookahead = options.lookahead.clamp(0.0, 10.0);
    let fixed_words = options.fixed_words.filter(|&n| n > 0);

    let loaded: Vec<(ReadingPathBookInput, PersistedProfile)> = inputs
        .into_par_iter()
        .filter_map(|input| {
            let profile = load_profile(Path::new(&input.profile_path))?;
            Some((input, profile))
        })
        .collect();
    if loaded.is_empty() {
        return None;
    }

    let lang = loaded[0].1.lang;
    let fold = lang.is_zh() && matcher.matches_script_variants();
    let user_names = matcher.user_names(lang);

    let mut kept_inputs = Vec::with_capacity(loaded.len());
    let mut profiles = Vec::with_capacity(loaded.len());
    for (input, prof) in loaded {
        let mut names = prof.names;
        names.extend(user_names.iter().cloned());
        let title = if input.title.trim().is_empty() {
            input.book_id.clone()
        } else {
            input.title.clone()
        };
        let positions = load_positions(Path::new(&input.profile_path));
        profiles.push(BookProfile {
            id: input.book_id.clone(),
            title,
            segmenter: String::new(),
            words: prof.words,
            names,
            positions,
        });
        kept_inputs.push(input);
    }

    let by_id: FxHashMap<&str, &ReadingPathBookInput> = kept_inputs
        .iter()
        .map(|i| (i.book_id.as_str(), i))
        .collect();

    let mut lib = PlanLibrary::build_profiles(fold, matcher.skip_hapax, profiles);

    // Combine EPUB series metadata (when provided) with desktop title parsing.
    let series_groups = lib.series_with(|id| {
        let inp = by_id.get(id)?;
        let name = inp.series.trim();
        if name.is_empty() {
            return None;
        }
        let index = inp.series_index_tenths.map_or(1.0, |t| f64::from(t) / 10.0);
        Some(series::Meta {
            name: name.to_owned(),
            index,
        })
    });
    lib.set_series(series_groups);

    // Style offsets (if provided by caller).
    lib.set_offsets(|id| by_id.get(id).map_or(0.0, |i| i.style_offset));

    // Currently-reading books (1%..100%) pinned to the front in Learn while reading.
    lib.set_reading(|b| {
        let inp = by_id.get(b.id.as_str())?;
        if !(1..100).contains(&inp.progress_percent) {
            return None;
        }
        let frac = f32::from(inp.progress_percent) / 100.0;
        Some((
            b.running_word_at_progress(frac),
            inp.opened_at.max(0) as u64,
        ))
    });

    let mut known0 = lib.known(Some(matcher.table(lang)));
    if !options.study_before_book && !options.read_profile_paths.is_empty() {
        let read_profiles: Vec<PersistedProfile> = options
            .read_profile_paths
            .par_iter()
            .filter_map(|p| load_profile(Path::new(p)))
            .collect();
        lib.add_read_meetings(
            &mut known0,
            read_profiles.iter().map(|p| p.words.as_slice()),
        );
    }

    let objective = if options.optimize_total {
        Objective::Total
    } else {
        Objective::Peak
    };
    let params = if !options.study_before_book {
        PlanParams {
            study: Study::Read {
                percent: effective_pct,
                min_count: effective_min,
            },
            objective,
            incidental: None,
            lookahead: 0.0,
            keep_series: options.keep_series,
        }
    } else {
        PlanParams {
            study: match fixed_words {
                Some(n) => Study::Fixed(n as usize),
                None => Study::Target(target_percent),
            },
            objective,
            incidental: options.incidental_learning.then_some(effective_min),
            lookahead,
            keep_series: options.keep_series,
        }
    };

    let indices: Vec<usize> = (0..lib.books.len()).collect();
    let path = if !options.manual_order.is_empty() {
        let mut order = Vec::with_capacity(lib.books.len());
        let mut seen = FxHashSet::default();
        for id in &options.manual_order {
            if let Some(pos) = lib.books.iter().position(|b| &b.id == id)
                && seen.insert(pos)
            {
                order.push(pos);
            }
        }
        for i in 0..lib.books.len() {
            if seen.insert(i) {
                order.push(i);
            }
        }
        lib.evaluate(&known0, &params, &order)
    } else {
        let width =
            plan::width_for(&lib, &indices, ANDROID_SEARCH_BUDGET).min(ANDROID_MAX_BEAM_WIDTH);
        let cancel = AtomicBool::new(false);
        lib.optimise(&known0, &params, &indices, width, &cancel)?
    };

    Some(PlannedPath {
        lib,
        path,
        known0,
        lang,
        inputs: kept_inputs,
    })
}

#[uniffi::export]
pub fn compute_reading_path(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    study_before_book: bool,
    target_percent: f32,
    min_count: u32,
    read_percent: u8,
) -> ReadingPathResult {
    compute_reading_path_v2(
        inputs,
        matcher,
        ReadingPathOptions {
            study_before_book,
            target_percent,
            fixed_words: None,
            optimize_total: false,
            lookahead: DEFAULT_LOOKAHEAD,
            incidental_learning: false,
            keep_series: false,
            min_count,
            read_percent,
            manual_order: Vec::new(),
            read_profile_paths: Vec::new(),
        },
    )
}

#[uniffi::export]
pub fn compute_reading_path_v2(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    options: ReadingPathOptions,
) -> ReadingPathResult {
    let Some(planned) = plan_reading_path(inputs, &matcher, &options) else {
        return ReadingPathResult {
            steps: Vec::new(),
            total_words_to_study: 0,
            peak_words_to_study: 0,
            total_words_taught: 0,
            total_lookups: 0,
            min_step_coverage: 100.0,
            path_vocab_known: 0,
            path_vocab_total: 0,
        };
    };

    let PlannedPath {
        lib,
        path,
        known0,
        lang,
        inputs,
    } = planned;
    let indices: Vec<usize> = (0..lib.books.len()).collect();
    let (pv_total, pv_known) = lib.vocabulary_counts(&indices, &known0);
    let study_mode = options.study_before_book;

    let mut steps = Vec::with_capacity(path.steps.len());
    for s in &path.steps {
        let inp = &inputs[s.book];
        let preview_words: Vec<AnalyzedWordRow> = if s.study.is_empty() {
            Vec::new()
        } else {
            let take = s.study.len().min(80);
            lib.study_list(s.book, &s.study[..take])
                .into_iter()
                .map(|(word, count)| {
                    let status = matcher.status_of(&word, lang);
                    let badges = crate::vocab::word_level_badges_for_lang(
                        word.clone(),
                        lang.tag().to_owned(),
                    );
                    AnalyzedWordRow {
                        word,
                        count,
                        status,
                        badges,
                    }
                })
                .collect()
        };
        let before = if study_mode { s.reached } else { s.start };
        steps.push(ReadingPathStep {
            book_id: inp.book_id.clone(),
            started_progress: inp.progress_percent,
            now_coverage_percent: s.now as f32,
            before_coverage_percent: before as f32,
            after_coverage_percent: s.reading as f32,
            gained_words: s.gained.min(u32::MAX as usize) as u32,
            study_now: s.study_now.map(|n| n.min(u32::MAX as usize) as u32),
            words_taught: s.by_reading.min(u32::MAX as usize) as u32,
            words_to_study: s.study.len().min(u32::MAX as usize) as u32,
            lookups: s.lookups.min(u64::from(u32::MAX)) as u32,
            learned_so_far: s.learned_so_far.min(u32::MAX as usize) as u32,
            study_words: preview_words,
        });
    }

    let min_cov = if steps.is_empty() {
        100.0
    } else if study_mode {
        path.steps
            .iter()
            .map(|s| s.reached as f32)
            .fold(100.0f32, f32::min)
    } else {
        path.lowest_start() as f32
    };

    ReadingPathResult {
        steps,
        total_words_to_study: path.total_study().min(u32::MAX as usize) as u32,
        peak_words_to_study: path.peak().min(u32::MAX as usize) as u32,
        total_words_taught: if study_mode {
            path.steps
                .iter()
                .map(|s| s.by_reading)
                .sum::<usize>()
                .min(u32::MAX as usize) as u32
        } else {
            path.total_learned().min(u32::MAX as usize) as u32
        },
        total_lookups: path.total_lookups(),
        min_step_coverage: min_cov,
        path_vocab_known: pv_known.min(u32::MAX as usize) as u32,
        path_vocab_total: pv_total.min(u32::MAX as usize) as u32,
    }
}

#[uniffi::export]
pub fn reading_path_step_study_tsv(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    target_book_id: String,
    target_percent: f32,
    session: Arc<crate::vocab::BookAnalysisSession>,
    library: Arc<WordCounts>,
    dictionaries: Arc<crate::dict::DictionaryEngine>,
) -> String {
    reading_path_step_study_tsv_v2(
        inputs,
        matcher,
        target_book_id,
        ReadingPathOptions {
            study_before_book: true,
            target_percent,
            fixed_words: None,
            optimize_total: false,
            lookahead: DEFAULT_LOOKAHEAD,
            incidental_learning: false,
            keep_series: false,
            min_count: 10,
            read_percent: 90,
            manual_order: Vec::new(),
            read_profile_paths: Vec::new(),
        },
        session,
        library,
        dictionaries,
    )
}

/// The words to study before the target book, as the book's own study list
/// TSV has them. `session`: the target book's analysis; `library`: the counts
/// of the Library's books in its language. Call off the main thread.
#[uniffi::export]
pub fn reading_path_step_study_tsv_v2(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    target_book_id: String,
    mut options: ReadingPathOptions,
    session: Arc<crate::vocab::BookAnalysisSession>,
    library: Arc<WordCounts>,
    dictionaries: Arc<crate::dict::DictionaryEngine>,
) -> String {
    options.study_before_book = true;
    let words = plan_reading_path(inputs, &matcher, &options)
        .and_then(|planned| {
            let mut steps = planned.path.steps.iter();
            let step = steps.find(|s| planned.lib.books[s.book].id == target_book_id)?;
            Some(planned.lib.study_list(step.book, &step.study))
        })
        .unwrap_or_default();
    session.path_study_tsv(&matcher, &words, &library, &dictionaries)
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DetectedSeriesInfo {
    pub series: String,
    pub index_tenths: u32,
}

/// Detect a series display name and primary volume number (in tenths) from a
/// book title via the shared `hanstat_reading_core::series` parser.
#[uniffi::export]
pub fn series_detect_from_title(title: String) -> Option<DetectedSeriesInfo> {
    let (series, index_tenths) = series::detect_from_title(&title)?;
    Some(DetectedSeriesInfo {
        series,
        index_tenths,
    })
}

/// Whether `name` collides with a built-in Library column name (case-insensitive).
#[uniffi::export]
pub fn custom_column_is_builtin_name(name: String) -> bool {
    hanstat_stats::columns::is_builtin_column_name(&name)
}

/// Format a custom-column raw cell value using the shared typed formatter (`text`, `number`, `bool`, `rating`, `date`).
#[uniffi::export]
pub fn custom_column_format_value(wire_kind: String, raw: String) -> String {
    hanstat_stats::columns::format_raw_value(&wire_kind, &raw)
}

/// Match a custom-column cell text against a query using shared T→S folded + wildcard search.
#[uniffi::export]
pub fn custom_column_matches_query(value: String, query: String) -> bool {
    hanstat_stats::columns::text_matches_query(&value, &query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::{LangVocabInput, VocabSnapshotInput};

    fn test_matcher_with_hapax(known_zh: Vec<&str>, skip_hapax: bool) -> Arc<VocabMatcher> {
        VocabMatcher::new(VocabSnapshotInput {
            per_lang: vec![LangVocabInput {
                lang: "zh".into(),
                marked_known: known_zh.into_iter().map(str::to_owned).collect(),
                ..Default::default()
            }],
            match_script_variants: true,
            match_word_forms: true,
            skip_hapax,
            ..Default::default()
        })
    }

    fn test_matcher(known_zh: Vec<&str>) -> Arc<VocabMatcher> {
        test_matcher_with_hapax(known_zh, false)
    }

    fn write_test_profile(dir: &Path, name: &str, words: &[(&str, u32)]) -> String {
        let mut chars: FxHashMap<char, u32> = FxHashMap::default();
        let mut total_chars = 0u32;
        let mut total_words = 0u32;
        for &(w, n) in words {
            total_words += n;
            for c in w.chars() {
                *chars.entry(c).or_default() += n;
                total_chars += n;
            }
        }
        let mut word_vec: Vec<(String, u32)> =
            words.iter().map(|&(w, n)| (w.to_owned(), n)).collect();
        word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let profile = PersistedProfile {
            version: PROFILE_VERSION,
            lang: Lang::Zh,
            total_characters: total_chars,
            total_words,
            chars: chars.into_iter().collect(),
            words: word_vec,
            names: Vec::new(),
            analyzer: AnalyzerKind::Ltp,
            synced_from: None,
        };
        let path = dir.join(format!("{name}.bin"));
        save_profile(&path, &profile).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// The Progress sections and Book Overview must show one number.
    #[test]
    fn progress_shelf_equals_book_overview() {
        let dir = std::env::temp_dir().join(format!("yedu-shelf-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = write_test_profile(
            &dir,
            "s",
            &[
                ("閱讀", 50),
                ("朋友", 30),
                ("顾飞", 10),
                ("滑板", 5),
                ("茶", 1),
                ("你", 1),
            ],
        );
        let mut profile = load_profile(Path::new(&path)).unwrap();
        profile.names = vec!["顾飞".into()];
        save_profile(Path::new(&path), &profile).unwrap();
        for skip in [false, true] {
            for known in [vec!["阅读", "你"], vec!["閱讀", "顾飞", "茶"], vec![]] {
                let matcher = test_matcher_with_hapax(known.clone(), skip);
                let shown = summarize_profile(&profile, &matcher);
                let book = |id: &str, profile: &str| crate::progress::ShelfBook {
                    id: id.into(),
                    title: "Title".into(),
                    author: String::new(),
                    author_set: false,
                    series: String::new(),
                    volume: None,
                    guess: true,
                    collections: vec![],
                    finished: None,
                    added: None,
                    settings: "jieba".into(),
                    style: None,
                    document: "none.txt".into(),
                    profile: profile.into(),
                };
                let shelf = crate::progress::ProgressShelf::new(
                    dir.to_string_lossy().into_owned(),
                    vec![book("a", &path), book("gone", "missing.bin")],
                    "zh".into(),
                    matcher,
                )
                .unwrap();
                let (k, n) = shelf.coverage("a").unwrap();
                assert_eq!(
                    k,
                    u64::from(shown.known_word_occurrences),
                    "{skip} {known:?}"
                );
                assert_eq!((k as f64 / n as f64 * 100.) as f32, shown.coverage_percent);
                assert_eq!(shelf.coverage("gone"), None);
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn word_counts_fold_scripts_and_count_books_once() {
        let dir = std::env::temp_dir().join(format!("yedu-wc-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p1 = write_test_profile(&dir, "w1", &[("说话", 3), ("說話", 2), ("渡口", 1)]);
        let p2 = write_test_profile(&dir, "w2", &[("说话", 10)]);
        let all = WordCounts::of_profiles(vec![
            p1.clone(),
            p2,
            dir.join("missing.bin").to_string_lossy().into_owned(),
        ]);
        assert_eq!(all.books(), 2);
        assert_eq!(
            all.get("說話".to_owned()),
            Some(WordCount {
                times: 15,
                books: 2
            })
        );
        assert_eq!(all.get("灯笼".to_owned()), None);
        let one = WordCounts::of_profiles(vec![p1]);
        assert_eq!(
            word_counts_line(
                one.get("说话".to_owned()).map(|c| c.times),
                all.get("说话".to_owned())
            )
            .as_deref(),
            Some("5× in this book · 15× in 2 books")
        );
        assert_eq!(
            word_counts_line(Some(1234), None).as_deref(),
            Some("1,234× in this book")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn late_profiles_repair_unchanged_marks_and_a_cache_miss_cannot_undo_it() {
        let dir = std::env::temp_dir().join(format!("yedu-late-profiles-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = write_test_profile(&dir, "a", &[("共同", 6)]);
        let b = write_test_profile(&dir, "b", &[("共同", 4)]);
        let refresh =
            |paths, prior| reconcile_across_books(paths, vec![vec![], vec![]], 10, true, prior);
        let missing = refresh(vec![a.clone(), "unreadable".into()], None);
        assert!(missing.words.is_empty());
        assert_eq!(missing.profiles, 1);
        let recovered = refresh(vec![a, b], Some(missing));
        assert_eq!(recovered.words, ["共同"]);
        assert_eq!(recovered.profiles, 2);
        assert_eq!(refresh(vec![], Some(recovered.clone())), recovered);
        let unmarked = reconcile_across_books(vec![], vec![vec![]], 10, true, Some(recovered));
        assert!(unmarked.words.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mark_read_selection_and_across_books_match_desktop() {
        let dir = std::env::temp_dir().join(format!("yedu-lib-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p1 = write_test_profile(&dir, "b1", &[("渡口", 15), ("石阶", 12), ("竹篙", 6)]);
        let p2 = write_test_profile(&dir, "b2", &[("竹篙", 5), ("灯笼", 10)]);
        let matcher = test_matcher(vec![]);

        let preview1 = preview_mark_read(p1.clone(), matcher.clone(), 90, 10).unwrap();
        assert_eq!(preview1.total_eligible, 2);
        assert_eq!(preview1.selected_words, vec!["渡口", "石阶"]);

        let preview2 = preview_mark_read(p2.clone(), matcher.clone(), 90, 10).unwrap();
        assert_eq!(preview2.selected_words, vec!["灯笼"]);

        // 竹篙 appears 6 times in b1 + 5 times in b2 = 11 >= 10 across 2 books!
        let across = compute_across_books_learned(
            vec![p1.clone(), p2.clone()],
            vec![preview1.selected_words, preview2.selected_words],
            10,
            true,
        );
        assert_eq!(across, vec!["竹篙"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collection_and_reading_path_cumulative_learning_and_series_order() {
        let dir = std::env::temp_dir().join(format!("yedu-path-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p_easy = write_test_profile(&dir, "easy", &[("渡口", 20), ("灯笼", 12), ("竹篙", 10)]);
        let p_vol1 = write_test_profile(&dir, "vol1", &[("灯笼", 15), ("石阶", 15), ("河堤", 10)]);
        let p_vol2 = write_test_profile(&dir, "vol2", &[("灯笼", 10), ("石阶", 10), ("竹篙", 10)]);
        let matcher = test_matcher(vec!["渡口"]);

        let col = crate::library_stats::library_stats(
            vec![p_easy.clone(), p_vol1.clone(), p_vol2.clone()],
            matcher.clone(),
            "zh".into(),
            50,
        );
        assert_eq!(col.books, 3);
        assert_eq!(col.vocab, 5); // union: 渡口, 灯笼, 竹篙, 石阶, 河堤
        assert_eq!(col.known_words, 1);
        assert_eq!(col.unknown_words, 4);
        // 渡口 is known: 20 of the 112 running words.
        assert_eq!((col.known_running_words, col.running), (20, 112));

        let inputs = vec![
            ReadingPathBookInput {
                book_id: "vol2".into(),
                title: "雾渡 第二部".into(),
                profile_path: p_vol2.clone(),
                series: "雾渡".into(),
                series_index_tenths: Some(20),
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
            ReadingPathBookInput {
                book_id: "easy".into(),
                title: "独本".into(),
                profile_path: p_easy.clone(),
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
            ReadingPathBookInput {
                book_id: "vol1".into(),
                title: "雾渡 第一部".into(),
                profile_path: p_vol1.clone(),
                series: "雾渡".into(),
                series_index_tenths: Some(10),
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
        ];

        // Learn while reading: easy first (has 渡口 known), then vol1 before vol2 (series order!).
        let lwr = compute_reading_path(inputs.clone(), matcher.clone(), false, 95.0, 10, 90);
        let ids: Vec<&str> = lwr.steps.iter().map(|s| s.book_id.as_str()).collect();
        assert_eq!(ids, vec!["easy", "vol1", "vol2"]);
        assert_eq!((lwr.path_vocab_known, lwr.path_vocab_total), (1, 5));
        // By vol2, 灯笼 + 石阶 + 竹篙 were already taught by easy + vol1 -> 100% starting coverage!
        assert!(lwr.steps[2].before_coverage_percent > 99.0);

        // Study before book: vol1 before vol2, and TSV exports non-empty study words.
        let study = compute_reading_path(inputs.clone(), matcher.clone(), true, 95.0, 10, 90);
        let study_ids: Vec<&str> = study.steps.iter().map(|s| s.book_id.as_str()).collect();
        let pos_v1 = study_ids.iter().position(|&id| id == "vol1").unwrap();
        let pos_v2 = study_ids.iter().position(|&id| id == "vol2").unwrap();
        assert!(pos_v1 < pos_v2);
        let path = dir.join("easy.txt");
        fs::write(&path, "第一章\n\n他到了渡口。\n\n灯笼亮了。\n").unwrap();
        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            crate::TextEncoding::Utf8,
            crate::TextLanguage::Chinese,
        )
        .unwrap();
        let session =
            crate::vocab::BookAnalysisSession::build(book, matcher.clone(), Some("zh".into()));
        let library = WordCounts::of_profiles(vec![p_easy, p_vol1, p_vol2]);
        let in_library = library.0.get("灯笼").unwrap().0;
        let dicts = dir.join("dictionaries").to_string_lossy().into_owned();
        let dicts = Arc::new(crate::dict::DictionaryEngine::open(dicts).unwrap());
        let tsv = reading_path_step_study_tsv(
            inputs,
            matcher,
            "easy".into(),
            95.0,
            session,
            library,
            dicts,
        );
        assert!(tsv.starts_with("word\tcount\tlevel\tlibrary_count\tfrequency\tparagraph\n"));
        let row = tsv.lines().find(|l| l.starts_with("灯笼\t")).unwrap();
        let row: Vec<&str> = row.split('\t').collect();
        assert_eq!(row[3], in_library.to_string());
        assert_eq!(row[5], "灯笼亮了。");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reading_path_v2_options_series_blocks_title_parsing_and_skip_hapax() {
        let dir = std::env::temp_dir().join(format!("yedu_lib_v2_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p_a = write_test_profile(
            &dir,
            "a",
            &[("渡口", 10), ("灯笼", 12), ("竹篙", 12), ("罕见", 1)],
        );
        let p_b = write_test_profile(&dir, "b", &[("渡口", 5), ("石阶", 20), ("灯笼", 10)]);

        // 1. skip_hapax raises shelf coverage by excluding count==1 words from denominator
        let m_normal = test_matcher_with_hapax(vec!["渡口"], false);
        let m_skip = test_matcher_with_hapax(vec!["渡口"], true);
        let sum_normal = summarize_cached_profiles(vec![p_a.clone()], m_normal.clone())[0]
            .clone()
            .unwrap();
        let sum_skip = summarize_cached_profiles(vec![p_a.clone()], m_skip)[0]
            .clone()
            .unwrap();
        assert!(sum_skip.coverage_percent > sum_normal.coverage_percent);

        // 2. Fixed(N) caps words_to_study per step; manual_order forces exact sequence; incidental_learning carries over
        let inputs = vec![
            ReadingPathBookInput {
                book_id: "a".into(),
                title: "书甲".into(),
                profile_path: p_a,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
            ReadingPathBookInput {
                book_id: "b".into(),
                title: "书乙".into(),
                profile_path: p_b,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
        ];
        let res = compute_reading_path_v2(
            inputs,
            m_normal.clone(),
            ReadingPathOptions {
                study_before_book: true,
                target_percent: 95.0,
                fixed_words: Some(1),
                optimize_total: true,
                lookahead: 2.0,
                incidental_learning: true,
                keep_series: false,
                min_count: 10,
                read_percent: 100,
                manual_order: vec!["b".into(), "a".into()],
                read_profile_paths: Vec::new(),
            },
        );
        assert_eq!(
            res.steps
                .iter()
                .map(|s| s.book_id.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(res.steps[0].words_to_study, 1);
        assert_eq!(res.steps[1].words_to_study, 1);
        assert!(res.total_words_taught > 0);
        assert_eq!(res.peak_words_to_study, 1);

        // 3. Title-based series parsing + keep_series blocks (no metadata needed!)
        let s1 = write_test_profile(&dir, "s1", &[("一", 10), ("二", 10)]);
        let s2 = write_test_profile(
            &dir,
            "s2",
            &[("一", 10), ("二", 10), ("三", 10), ("四", 10), ("五", 10)],
        );
        let mid = write_test_profile(
            &dir,
            "mid",
            &[("一", 10), ("二", 10), ("三", 10), ("四", 10)],
        );
        let series_inputs = vec![
            ReadingPathBookInput {
                book_id: "s2".into(),
                title: "三体2：黑暗森林".into(),
                profile_path: s2,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
            ReadingPathBookInput {
                book_id: "mid".into(),
                title: "独本".into(),
                profile_path: mid,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
            ReadingPathBookInput {
                book_id: "s1".into(),
                title: "三体".into(),
                profile_path: s1,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
                style_offset: 0.0,
            },
        ];
        let empty = test_matcher(vec![]);
        let split = compute_reading_path_v2(
            series_inputs.clone(),
            empty.clone(),
            ReadingPathOptions {
                study_before_book: true,
                target_percent: 100.0,
                fixed_words: None,
                optimize_total: false,
                lookahead: 0.0,
                incidental_learning: false,
                keep_series: false,
                min_count: 10,
                read_percent: 90,
                manual_order: Vec::new(),
                read_profile_paths: Vec::new(),
            },
        );
        assert_eq!(
            split
                .steps
                .iter()
                .map(|s| s.book_id.as_str())
                .collect::<Vec<_>>(),
            vec!["s1", "mid", "s2"]
        );
        let kept = compute_reading_path_v2(
            series_inputs,
            empty,
            ReadingPathOptions {
                study_before_book: true,
                target_percent: 100.0,
                fixed_words: None,
                optimize_total: false,
                lookahead: 0.0,
                incidental_learning: false,
                keep_series: true,
                min_count: 10,
                read_percent: 90,
                manual_order: Vec::new(),
                read_profile_paths: Vec::new(),
            },
        );
        assert_eq!(
            kept.steps
                .iter()
                .map(|s| s.book_id.as_str())
                .collect::<Vec<_>>(),
            vec!["s1", "s2", "mid"]
        );

        // 4. prefer_jieba toggle
        crate::analysis::set_prefer_jieba(true);
        assert!(crate::analysis::prefer_jieba());
        assert_eq!(crate::analysis::chinese_segmenter_label(), "jieba");
        crate::analysis::set_prefer_jieba(false);
        assert!(!crate::analysis::prefer_jieba());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn synced_kiwi_beats_fallback_and_synced_anki_counts_without_resegmentation() {
        let own = crate::korean::MORPHOLOGY_IN_TEST.lock();
        let _own = own.unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("yedu-synced-ko-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Build a matcher with synced Anki Korean lemmas (no local Kiwi loaded!).
        // "고양" is known, "고양이" is NOT known (must not strip 이 from Kiwi lemma "고양이"),
        // "학교" is known via synced Anki Mature, "죽이다" is known via synced Anki Young.
        let matcher = VocabMatcher::new(crate::vocab::VocabSnapshotInput {
            per_lang: vec![crate::vocab::LangVocabInput {
                lang: "ko".into(),
                marked_known: vec!["고양".into()],
                synced_anki_mature: vec!["학교".into()],
                synced_anki_young: vec!["죽이다".into()],
                ..Default::default()
            }],
            match_word_forms: true,
            ..Default::default()
        });

        // 1. Synced desktop Kiwi analysis imported onto a device with NO local Kiwi.
        let mut it = hanstat_sync::analysis::StringInterner::default();
        let words = it.push_pairs([("학교", 10), ("죽이다", 10), ("고양이", 10)]);
        let grammar = it.push_pairs([("-고 / EC", 6)]);
        let proper_names = it.push_pairs([("주연", 4)]);
        let portable = hanstat_sync::analysis::SyncedBookAnalysis {
            meta: hanstat_sync::analysis::AnalysisMeta {
                format: hanstat_sync::analysis::ANALYSIS_FORMAT_VERSION,
                hash: String::new(),
                bytes: 0,
                lang: "ko".into(),
                encoding: "auto".into(),
                analyzer: AnalyzerKind::Kiwi.id().into(),
                quality_tier: AnalyzerKind::Kiwi.quality_tier(),
                model_version: "0.26.0".into(),
                analyzed_at: 10_000,
                source_platform: "desktop".into(),
                source_device: "pc".into(),
            },
            book_id: "b".repeat(64),
            variant: String::new(),
            auto_names: Vec::new(),
            recommended_names: Vec::new(),
            notes: vec!["Desktop Kiwi".into()],
            strings: it.into_strings(),
            sections: vec![hanstat_sync::analysis::SyncedSection {
                index: 0,
                href: Some("ch1.xhtml".into()),
                label: "Chapter 1".into(),
                total_chars: 90,
                han_total: 90,
                chars: "학교죽".into(),
                char_counts: vec![30, 30, 30],
                words,
                grammar,
                proper_names,
                unglued: Vec::new(),
            }],
        };
        let (zst_bytes, _) = hanstat_sync::analysis::encode_synced_analysis(&portable).unwrap();
        let synced_path = dir.join("book.zst");
        let imp =
            import_synced_book_analysis(synced_path.to_string_lossy().into_owned(), zst_bytes)
                .unwrap();
        assert!(imp.accepted);
        assert!(synced_analysis_beats_local(
            synced_path.to_string_lossy().into_owned(),
            "ko".into(),
            "auto".into(),
            None,
        ));

        let cache_path = dir.join("profile.bin");
        let summary = materialize_synced_book_profile(
            synced_path.to_string_lossy().into_owned(),
            cache_path.to_string_lossy().into_owned(),
            matcher.clone(),
        )
        .unwrap();
        assert_eq!(summary.analyzer_label, "Kiwi CoNg");
        assert!(!summary.is_fallback);
        assert_eq!(summary.synced_from.as_deref(), Some("desktop"));
        // 학교 (10) + 죽이다 (10) = 20 known out of 30; 고양이 (10) stays unknown!
        assert_eq!(summary.known_word_occurrences, 20);
        assert_eq!(summary.total_words, 30);

        let session = crate::vocab::BookAnalysisSession::from_synced(
            synced_path.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
        let report = session.report(matcher.clone(), Vec::new(), 0);
        assert_eq!(report.analyzer_label, "Kiwi CoNg");
        assert!(!report.is_fallback);
        assert_eq!(report.synced_from.as_deref(), Some("desktop"));
        assert_eq!(report.known_word_occurrences, 20);
        assert_eq!(report.grammar.len(), 1);
        assert_eq!(report.grammar[0].form, "-고");
        assert_eq!(report.anki_breakdown.mature_occ, 10);
        assert_eq!(report.anki_breakdown.young_occ, 10);

        // 2. Genuine KoreanFallback profile strips particles (학교에서 -> 학교 known!).
        let fb_profile = PersistedProfile {
            version: PROFILE_VERSION,
            lang: Lang::Ko,
            total_characters: 40,
            total_words: 10,
            chars: vec![('학', 10)],
            words: vec![("학교에서".into(), 10)],
            names: Vec::new(),
            analyzer: AnalyzerKind::KoreanFallback,
            synced_from: None,
        };
        let fb_sum = summarize_profile(&fb_profile, &matcher);
        assert!(fb_sum.is_fallback);
        assert_eq!(fb_sum.known_word_occurrences, 10);

        let _ = fs::remove_dir_all(&dir);
    }
}

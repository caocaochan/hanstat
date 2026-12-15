use crate::vocab::{AnalyzedWordRow, VocabMatcher, WordKnowledgeStatus};
use crate::{ReaderBook, ReaderError};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script::fold_t2s;
use hanstat_reading_core::vocab;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::Arc;

// 3: profiles keep the analysis-found names for the reader's cut.
const PROFILE_VERSION: u32 = 3;
const STUDY_LOOKAHEAD: f64 = 2.0;

#[derive(Serialize, Deserialize)]
struct PersistedProfile {
    version: u32,
    korean: bool,
    total_characters: u32,
    total_words: u32,
    chars: Vec<(char, u32)>,
    words: Vec<(String, u32)>,
    /// Names the analysis forced on its own (desktop profile `names`), for
    /// the reader's cut. Absent in older profiles.
    #[serde(default)]
    names: Vec<String>,
}

/// How often some books use a word, for the dictionary popup's header
/// (desktop `reader::word_info::WordCounts`): keyed by the word folded to
/// Simplified, so either script finds it.
#[derive(uniffi::Object, Default)]
pub struct WordCounts {
    /// Folded word → (times, books it is in).
    words: FxHashMap<String, (u32, u32)>,
    books: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WordCount {
    pub times: u32,
    pub books: u32,
}

impl WordCounts {
    fn add(&mut self, words: &[(String, u32)]) {
        self.books += 1;
        // A word written in both scripts in one book counts once as a book.
        let mut seen: FxHashSet<String> = FxHashSet::default();
        for (w, n) in words {
            let key = fold_t2s(w);
            let e = self.words.entry(key.clone()).or_default();
            e.0 = e.0.saturating_add(*n);
            if seen.insert(key) {
                e.1 += 1;
            }
        }
    }
}

#[uniffi::export]
impl WordCounts {
    /// Count the words of the profiles at `paths` (missing or unreadable
    /// ones left out). Call off the main thread.
    #[uniffi::constructor]
    pub fn of_profiles(paths: Vec<String>) -> Arc<Self> {
        let mut c = WordCounts::default();
        for p in paths {
            if let Some(profile) = load_profile(Path::new(&p)) {
                c.add(&profile.words);
            }
        }
        Arc::new(c)
    }

    /// Books counted.
    pub fn books(&self) -> u32 {
        self.books
    }

    /// (times, books) for `word`, in either script.
    pub fn get(&self, word: String) -> Option<WordCount> {
        self.words
            .get(&fold_t2s(&word))
            .filter(|c| c.0 > 0)
            .map(|&(times, books)| WordCount { times, books })
    }
}

/// "12× in this book · 340× in 25 books", or what of it is known (desktop
/// `word_info::counts_line`).
#[uniffi::export]
pub fn word_counts_line(book: Option<u32>, library: Option<WordCount>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = book {
        parts.push(format!("{}× in this book", group_thousands(n)));
    }
    if let Some(WordCount { times, books }) = library {
        parts.push(format!(
            "{}× in {} {}",
            group_thousands(times),
            group_thousands(books),
            if books == 1 { "book" } else { "books" }
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn group_thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ShelfBookSummary {
    pub korean: bool,
    pub total_characters: u32,
    pub unique_characters: u32,
    pub total_words: u32,
    pub unique_words: u32,
    pub known_word_occurrences: u32,
    pub known_unique_words: u32,
    pub unknown_unique_words: u32,
    pub coverage_percent: f32,
    pub words_for_98: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MarkReadPreview {
    pub total_eligible: u32,
    pub newly_learned_count: u32,
    pub selected_words: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CollectionReport {
    pub analyzed_books: u32,
    pub total_characters: u64,
    pub unique_characters: u32,
    pub total_words: u64,
    pub unique_words: u32,
    pub known_word_occurrences: u64,
    pub known_unique_words: u32,
    pub unknown_unique_words: u32,
    pub coverage_percent: f32,
    pub top_unknown_words: Vec<AnalyzedWordRow>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathBookInput {
    pub book_id: String,
    pub profile_path: String,
    pub series: String,
    pub series_index_tenths: Option<i32>,
    pub progress_percent: u8,
    pub opened_at: i64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathStep {
    pub book_id: String,
    pub started_progress: u8,
    pub before_coverage_percent: f32,
    pub after_coverage_percent: f32,
    pub words_taught: u32,
    pub words_to_study: u32,
    pub lookups: u32,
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
    /// Future-book lookahead weight (`0.0..=1.0`, default `0.35`).
    pub lookahead: f32,
    /// In Study mode, words met `>= min_count` while reading also carry into later books.
    pub incidental_learning: bool,
    /// Keep multi-volume series in volume order.
    pub keep_series: bool,
    pub min_count: u32,
    pub read_percent: u8,
    /// Explicit book order chosen by the user; when non-empty, books are evaluated in this order.
    pub manual_order: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingPathResult {
    pub steps: Vec<ReadingPathStep>,
    pub total_words_to_study: u32,
    pub total_words_taught: u32,
    pub min_step_coverage: f32,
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

fn load_profile(path: &Path) -> Option<PersistedProfile> {
    let raw = fs::read(path).ok()?;
    let decoded = zstd::stream::decode_all(raw.as_slice()).ok()?;
    let profile: PersistedProfile = serde_json::from_slice(&decoded).ok()?;
    (profile.version == PROFILE_VERSION).then_some(profile)
}

fn summarize_profile(profile: &PersistedProfile, matcher: &VocabMatcher) -> ShelfBookSummary {
    let korean = profile.korean;
    let mut non_name_total = 0u32;
    let mut known_occ = 0u32;
    let mut known_unique = 0u32;
    let mut unknown_unique = 0u32;
    let mut unknown_counts: Vec<u32> = Vec::new();

    for (w, count) in &profile.words {
        let count = *count;
        if matcher.is_name(w, korean) {
            continue;
        }
        if matcher.skip_hapax && count <= 1 {
            continue;
        }
        non_name_total = non_name_total.saturating_add(count);
        if matcher.status_of(w, korean).is_known() {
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
        korean,
        total_characters: profile.total_characters,
        unique_characters: profile.chars.len() as u32,
        total_words: profile.total_words,
        unique_words: profile.words.len() as u32,
        known_word_occurrences: known_occ,
        known_unique_words: known_unique,
        unknown_unique_words: unknown_unique,
        coverage_percent,
        words_for_98,
    }
}

/// Exact match with desktop's `known::read_selection`:
/// words occurring >= `min_count`, sorted descending by count, taking `ceil(len * percent / 100)`.
fn select_read_words(words: &[(String, u32)], percent: u8, min_count: u32) -> Vec<&(String, u32)> {
    let mut often: Vec<&(String, u32)> = words.iter().filter(|(_, n)| *n >= min_count).collect();
    often.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let take = (often.len() * percent.min(100) as usize).div_ceil(100);
    often.truncate(take);
    often
}

#[uniffi::export]
pub fn build_and_save_book_profile(
    book: Arc<ReaderBook>,
    matcher: Arc<VocabMatcher>,
    cache_path: String,
    korean_override: Option<bool>,
) -> Result<ShelfBookSummary, ReaderError> {
    let info = book.info();
    let korean = korean_override.unwrap_or(info.korean);
    let full = crate::analysis::book_sections_full(&book, korean, &matcher);
    let names = full.auto_names;
    let sections = full.sections;

    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_characters = 0u32;
    let mut total_words = 0u32;

    for sec in sections {
        total_characters = total_characters.saturating_add(sec.total_chars);
        total_words = total_words.saturating_add(sec.total_words);
        for (ch, n) in sec.chars {
            *chars.entry(ch).or_default() += n;
        }
        for (w, n) in sec.words {
            *words.entry(w).or_default() += n;
        }
    }

    let chars = crate::vocab::fold_char_counts(chars, !korean && matcher.matches_script_variants());
    let mut char_vec: Vec<(char, u32)> = chars.into_iter().collect();
    char_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut word_vec: Vec<(String, u32)> = words.into_iter().collect();
    word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let profile = PersistedProfile {
        version: PROFILE_VERSION,
        korean,
        total_characters,
        total_words,
        chars: char_vec,
        words: word_vec,
        names,
    };

    save_profile(Path::new(&cache_path), &profile)?;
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
    for (w, _) in selected {
        if !matcher.is_name(w, profile.korean) && !matcher.status_of(w, profile.korean).is_known() {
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

/// Exact match with desktop's `known::across_books`:
/// words appearing in >= 2 read books whose meetings sum to >= `min_count`
/// and that were not already taken individually by any read book.
#[uniffi::export]
pub fn compute_across_books_learned(
    profile_paths: Vec<String>,
    taken_words_per_book: Vec<Vec<String>>,
    min_count: u32,
    fold_chinese: bool,
) -> Vec<String> {
    let fold = |w: &str| -> String {
        if fold_chinese {
            fold_t2s(w)
        } else {
            w.to_owned()
        }
    };
    let taken: FxHashSet<String> = taken_words_per_book
        .iter()
        .flat_map(|list| list.iter())
        .map(|w| fold(w))
        .collect();

    let mut met: FxHashMap<String, (u64, u32, String)> = FxHashMap::default();
    for path in &profile_paths {
        let Some(profile) = load_profile(Path::new(path)) else {
            continue;
        };
        let mut seen_here: FxHashSet<String> = FxHashSet::default();
        for (w, n) in &profile.words {
            let k = fold(w);
            if taken.contains(&k) {
                continue;
            }
            let entry = met.entry(k.clone()).or_insert_with(|| (0, 0, k.clone()));
            entry.0 += *n as u64;
            if seen_here.insert(k) {
                entry.1 += 1;
            }
        }
    }

    let mut out: Vec<(u64, String)> = met
        .into_values()
        .filter(|(n, books, _)| *books >= 2 && *n >= min_count as u64)
        .map(|(n, _, w)| (n, w))
        .collect();
    out.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    out.into_iter().map(|(_, w)| w).collect()
}

#[uniffi::export]
pub fn compute_collection_report(
    profile_paths: Vec<String>,
    matcher: Arc<VocabMatcher>,
    max_unknown_words: u32,
) -> CollectionReport {
    let profiles: Vec<PersistedProfile> = profile_paths
        .into_par_iter()
        .filter_map(|p| load_profile(Path::new(&p)))
        .collect();

    let analyzed_books = profiles.len() as u32;
    if analyzed_books == 0 {
        return CollectionReport {
            analyzed_books: 0,
            total_characters: 0,
            unique_characters: 0,
            total_words: 0,
            unique_words: 0,
            known_word_occurrences: 0,
            known_unique_words: 0,
            unknown_unique_words: 0,
            coverage_percent: 0.0,
            top_unknown_words: Vec::new(),
        };
    }

    let korean = profiles[0].korean;
    let mut chars: FxHashSet<char> = FxHashSet::default();
    let mut words: FxHashMap<String, (u64, String)> = FxHashMap::default();
    let mut total_characters = 0u64;
    let mut total_words = 0u64;

    for profile in profiles {
        total_characters += profile.total_characters as u64;
        total_words += profile.total_words as u64;
        for (ch, _) in profile.chars {
            chars.insert(ch);
        }
        for (w, n) in profile.words {
            let key = matcher.norm_key(&w, korean).into_owned();
            words
                .entry(key)
                .and_modify(|e| e.0 += n as u64)
                .or_insert_with(|| (n as u64, w));
        }
    }

    let unique_characters = chars.len() as u32;
    let unique_words = words.len() as u32;

    let mut non_name_total = 0u64;
    let mut known_occ = 0u64;
    let mut known_unique = 0u32;
    let mut unknown_unique = 0u32;
    let mut unknown_list: Vec<(String, u64, WordKnowledgeStatus)> = Vec::new();

    for (_, (count, display)) in words {
        if matcher.is_name(&display, korean) {
            continue;
        }
        non_name_total += count;
        let status = matcher.status_of(&display, korean);
        if status.is_known() {
            known_occ += count;
            known_unique += 1;
        } else {
            unknown_unique += 1;
            unknown_list.push((display, count, status));
        }
    }

    unknown_list.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let cap = (max_unknown_words as usize).clamp(10, 500);
    let top_unknown_words = unknown_list
        .into_iter()
        .take(cap)
        .map(|(word, count, status)| {
            let badges = vocab::word_level_badges(&word, Lang::from_korean(korean));
            AnalyzedWordRow {
                word,
                count: count.min(u32::MAX as u64) as u32,
                status,
                badges,
            }
        })
        .collect();

    let denom = if non_name_total > 0 {
        non_name_total
    } else {
        total_words
    };
    let coverage_percent = if denom > 0 {
        (known_occ as f64 / denom as f64 * 100.0) as f32
    } else {
        100.0
    };

    CollectionReport {
        analyzed_books,
        total_characters,
        unique_characters,
        total_words,
        unique_words,
        known_word_occurrences: known_occ,
        known_unique_words: known_unique,
        unknown_unique_words: unknown_unique,
        coverage_percent,
        top_unknown_words,
    }
}

struct PathBook {
    input: ReadingPathBookInput,
    korean: bool,
    /// `(norm_key, display_word, count)` excluding names, sorted descending by count.
    words: Vec<(String, String, u32)>,
    non_name_total: u64,
    read_selection_keys: FxHashSet<String>,
}

fn load_path_books(
    inputs: Vec<ReadingPathBookInput>,
    matcher: &VocabMatcher,
    min_count: u32,
    percent: u8,
) -> Vec<PathBook> {
    inputs
        .into_par_iter()
        .filter_map(|input| {
            let profile = load_profile(Path::new(&input.profile_path))?;
            let korean = profile.korean;
            let selected_set: FxHashSet<String> =
                select_read_words(&profile.words, percent, min_count)
                    .into_iter()
                    .map(|(w, _)| matcher.norm_key(w, korean).into_owned())
                    .collect();

            let mut merged: FxHashMap<String, (String, u32)> = FxHashMap::default();
            let mut non_name_total = 0u64;
            for (w, n) in &profile.words {
                if matcher.is_name(w, korean) {
                    continue;
                }
                non_name_total += *n as u64;
                let key = matcher.norm_key(w, korean).into_owned();
                merged
                    .entry(key)
                    .and_modify(|e| e.1 = e.1.saturating_add(*n))
                    .or_insert_with(|| (w.clone(), *n));
            }
            let mut words: Vec<(String, String, u32)> = merged
                .into_iter()
                .map(|(k, (disp, n))| (k, disp, n))
                .collect();
            words.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

            Some(PathBook {
                input,
                korean,
                words,
                non_name_total,
                read_selection_keys: selected_set,
            })
        })
        .collect()
}

fn is_series_unlocked(idx: usize, books: &[PathBook], remaining: &[usize]) -> bool {
    let series = books[idx].input.series.trim();
    if series.is_empty() {
        return true;
    }
    let my_order = books[idx].input.series_index_tenths.unwrap_or(i32::MAX);
    !remaining.iter().any(|&other| {
        if other == idx {
            return false;
        }
        let other_series = books[other].input.series.trim();
        if !other_series.eq_ignore_ascii_case(series) {
            return false;
        }
        let other_order = books[other].input.series_index_tenths.unwrap_or(i32::MAX);
        other_order < my_order
            || (other_order == my_order && books[other].input.book_id < books[idx].input.book_id)
    })
}

struct LwrEval {
    before_pct: f32,
    after_pct: f32,
    taught: u32,
    lookups: u32,
    newly_learned: Vec<String>,
    new_meetings: Vec<(String, u32)>,
}

fn eval_learn_while_reading_book(
    book: &PathBook,
    matcher: &VocabMatcher,
    learned: &FxHashSet<String>,
    meetings: &FxHashMap<String, u32>,
    min_count: u32,
) -> LwrEval {
    if book.non_name_total == 0 {
        return LwrEval {
            before_pct: 100.0,
            after_pct: 100.0,
            taught: 0,
            lookups: 0,
            newly_learned: Vec::new(),
            new_meetings: Vec::new(),
        };
    }
    let mut known_at_start = 0u64;
    let mut lookups = 0u64;
    let mut newly_learned = Vec::new();
    let mut new_meetings = Vec::new();

    for (key, display, count) in &book.words {
        if learned.contains(key) || matcher.status_of(display, book.korean).is_known() {
            known_at_start += *count as u64;
            continue;
        }
        let prev = meetings.get(key).copied().unwrap_or(0);
        let in_selection = book.read_selection_keys.contains(key);
        let across_hit = prev > 0 && prev.saturating_add(*count) >= min_count;
        if in_selection || across_hit {
            let need = min_count.saturating_sub(prev).min(*count);
            lookups += need as u64;
            newly_learned.push(key.clone());
        } else {
            lookups += *count as u64;
            new_meetings.push((key.clone(), *count));
        }
    }

    let before_pct = (known_at_start as f64 / book.non_name_total as f64 * 100.0) as f32;
    let after_pct =
        ((1.0 - (lookups as f64 / book.non_name_total as f64)).clamp(0.0, 1.0) * 100.0) as f32;
    LwrEval {
        before_pct,
        after_pct,
        taught: newly_learned.len() as u32,
        lookups: lookups.min(u32::MAX as u64) as u32,
        newly_learned,
        new_meetings,
    }
}

fn eval_study_before_book(
    book: &PathBook,
    matcher: &VocabMatcher,
    studied: &FxHashSet<String>,
    future_shares: &FxHashMap<String, f64>,
    target_percent: f32,
    fixed_words: Option<u32>,
    lookahead: f32,
) -> (f32, f32, Vec<(String, String, u32)>) {
    if book.non_name_total == 0 {
        return (100.0, 100.0, Vec::new());
    }
    let mut known_occ = 0u64;
    let mut unknowns: Vec<(&str, &str, u32, f64)> = Vec::new();
    let inv_total = 1.0 / book.non_name_total as f64;
    let la = (lookahead.clamp(0.0, 1.0)) as f64;

    for (key, display, count) in &book.words {
        if studied.contains(key) || matcher.status_of(display, book.korean).is_known() {
            known_occ += *count as u64;
        } else {
            let here_share = (*count as f64) * inv_total;
            let future = future_shares.get(key).copied().unwrap_or(0.0);
            let value = here_share + la * future;
            unknowns.push((key.as_str(), display.as_str(), *count, value));
        }
    }

    let before_pct = (known_occ as f64 / book.non_name_total as f64 * 100.0) as f32;
    let target_occ = ((book.non_name_total as f64)
        * (target_percent.clamp(50.0, 100.0) as f64 / 100.0))
        .ceil() as u64;
    if fixed_words.is_none() && known_occ >= target_occ {
        return (before_pct, before_pct, Vec::new());
    }

    unknowns.sort_unstable_by(|a, b| {
        b.3.total_cmp(&a.3)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.cmp(b.0))
    });

    let mut running = known_occ;
    let mut to_study = Vec::new();
    let fixed_cap = fixed_words.map(|n| n as usize);
    for (key, display, count, _) in unknowns {
        if let Some(cap) = fixed_cap {
            if to_study.len() >= cap {
                break;
            }
        } else if running >= target_occ {
            break;
        }
        running += count as u64;
        to_study.push((key.to_owned(), display.to_owned(), count));
    }
    let after_pct = (running as f64 / book.non_name_total as f64 * 100.0).min(100.0) as f32;
    (before_pct, after_pct, to_study)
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
            lookahead: STUDY_LOOKAHEAD as f32,
            incidental_learning: false,
            keep_series: true,
            min_count,
            read_percent,
            manual_order: Vec::new(),
        },
    )
}

#[uniffi::export]
pub fn compute_reading_path_v2(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    options: ReadingPathOptions,
) -> ReadingPathResult {
    let effective_min = options.min_count.max(1);
    let effective_pct = options.read_percent.clamp(10, 100);
    let target_percent = options.target_percent.clamp(50.0, 100.0);
    let lookahead = options.lookahead.clamp(0.0, 1.0);
    let fixed_words = options.fixed_words.filter(|&n| n > 0);
    let books = load_path_books(inputs, &matcher, effective_min, effective_pct);
    if books.is_empty() {
        return ReadingPathResult {
            steps: Vec::new(),
            total_words_to_study: 0,
            total_words_taught: 0,
            min_step_coverage: 100.0,
        };
    }

    let mut remaining: Vec<usize> = if options.manual_order.is_empty() {
        (0..books.len()).collect()
    } else {
        let mut ordered = Vec::with_capacity(books.len());
        let mut seen = FxHashSet::default();
        for id in &options.manual_order {
            if let Some(pos) = books.iter().position(|b| &b.input.book_id == id)
                && seen.insert(pos)
            {
                ordered.push(pos);
            }
        }
        for i in 0..books.len() {
            if seen.insert(i) {
                ordered.push(i);
            }
        }
        ordered
    };
    let use_manual = !options.manual_order.is_empty();
    let mut learned: FxHashSet<String> = FxHashSet::default();
    let mut meetings: FxHashMap<String, u32> = FxHashMap::default();
    let mut steps = Vec::with_capacity(books.len());
    let mut total_study = 0u32;
    let mut total_taught = 0u32;
    let mut min_cov = 100.0f32;

    if !options.study_before_book {
        #[allow(clippy::too_many_arguments)]
        fn apply_lwr_step(
            chosen: usize,
            books: &[PathBook],
            matcher: &VocabMatcher,
            effective_min: u32,
            remaining: &mut Vec<usize>,
            learned: &mut FxHashSet<String>,
            meetings: &mut FxHashMap<String, u32>,
            steps: &mut Vec<ReadingPathStep>,
            total_taught: &mut u32,
            min_cov: &mut f32,
        ) {
            remaining.retain(|&i| i != chosen);
            let book = &books[chosen];
            let ev = eval_learn_while_reading_book(book, matcher, learned, meetings, effective_min);
            for key in ev.newly_learned {
                learned.insert(key);
            }
            for (key, count) in ev.new_meetings {
                *meetings.entry(key).or_default() += count;
            }
            *total_taught = total_taught.saturating_add(ev.taught);
            *min_cov = min_cov.min(ev.before_pct);
            steps.push(ReadingPathStep {
                book_id: book.input.book_id.clone(),
                started_progress: book.input.progress_percent,
                before_coverage_percent: ev.before_pct,
                after_coverage_percent: ev.after_pct,
                words_taught: ev.taught,
                words_to_study: 0,
                lookups: ev.lookups,
                study_words: Vec::new(),
            });
        }

        if use_manual {
            let seq = remaining.clone();
            for idx in seq {
                apply_lwr_step(
                    idx,
                    &books,
                    &matcher,
                    effective_min,
                    &mut remaining,
                    &mut learned,
                    &mut meetings,
                    &mut steps,
                    &mut total_taught,
                    &mut min_cov,
                );
            }
        } else {
            let mut started: Vec<usize> = remaining
                .iter()
                .copied()
                .filter(|&i| (1..100).contains(&books[i].input.progress_percent))
                .collect();
            started.sort_by(|&a, &b| books[b].input.opened_at.cmp(&books[a].input.opened_at));

            for idx in started {
                apply_lwr_step(
                    idx,
                    &books,
                    &matcher,
                    effective_min,
                    &mut remaining,
                    &mut learned,
                    &mut meetings,
                    &mut steps,
                    &mut total_taught,
                    &mut min_cov,
                );
            }

            while !remaining.is_empty() {
                let pool: Vec<usize> = if options.keep_series {
                    let candidates: Vec<usize> = remaining
                        .iter()
                        .copied()
                        .filter(|&i| is_series_unlocked(i, &books, &remaining))
                        .collect();
                    if candidates.is_empty() {
                        remaining.clone()
                    } else {
                        candidates
                    }
                } else {
                    remaining.clone()
                };
                let best = pool
                    .into_iter()
                    .max_by(|&a, &b| {
                        let ea = eval_learn_while_reading_book(
                            &books[a],
                            &matcher,
                            &learned,
                            &meetings,
                            effective_min,
                        );
                        let eb = eval_learn_while_reading_book(
                            &books[b],
                            &matcher,
                            &learned,
                            &meetings,
                            effective_min,
                        );
                        if options.optimize_total {
                            eb.lookups
                                .cmp(&ea.lookups)
                                .then_with(|| ea.before_pct.total_cmp(&eb.before_pct))
                                .then_with(|| ea.taught.cmp(&eb.taught))
                        } else {
                            ea.before_pct
                                .total_cmp(&eb.before_pct)
                                .then_with(|| ea.after_pct.total_cmp(&eb.after_pct))
                                .then_with(|| eb.lookups.cmp(&ea.lookups))
                        }
                    })
                    .unwrap();
                apply_lwr_step(
                    best,
                    &books,
                    &matcher,
                    effective_min,
                    &mut remaining,
                    &mut learned,
                    &mut meetings,
                    &mut steps,
                    &mut total_taught,
                    &mut min_cov,
                );
            }
        }
    } else {
        while !remaining.is_empty() {
            let mut total_future: FxHashMap<String, f64> = FxHashMap::default();
            for &i in &remaining {
                if books[i].non_name_total == 0 {
                    continue;
                }
                let inv = 1.0 / books[i].non_name_total as f64;
                for (key, _, count) in &books[i].words {
                    *total_future.entry(key.clone()).or_default() += (*count as f64) * inv;
                }
            }

            let best = if use_manual {
                remaining[0]
            } else {
                let pool: Vec<usize> = if options.keep_series {
                    let candidates: Vec<usize> = remaining
                        .iter()
                        .copied()
                        .filter(|&i| is_series_unlocked(i, &books, &remaining))
                        .collect();
                    if candidates.is_empty() {
                        remaining.clone()
                    } else {
                        candidates
                    }
                } else {
                    remaining.clone()
                };

                pool.into_iter()
                    .min_by(|&a, &b| {
                        let (ba, aa, sa) = eval_study_before_book(
                            &books[a],
                            &matcher,
                            &learned,
                            &FxHashMap::default(),
                            target_percent,
                            fixed_words,
                            0.0,
                        );
                        let (bb, ab, sb) = eval_study_before_book(
                            &books[b],
                            &matcher,
                            &learned,
                            &FxHashMap::default(),
                            target_percent,
                            fixed_words,
                            0.0,
                        );
                        if options.optimize_total {
                            sa.len()
                                .cmp(&sb.len())
                                .then_with(|| ab.total_cmp(&aa))
                                .then_with(|| bb.total_cmp(&ba))
                        } else {
                            bb.total_cmp(&ba)
                                .then_with(|| sa.len().cmp(&sb.len()))
                                .then_with(|| ab.total_cmp(&aa))
                        }
                    })
                    .unwrap()
            };

            remaining.retain(|&i| i != best);
            let book = &books[best];
            let mut strictly_future = total_future;
            if book.non_name_total > 0 {
                let inv = 1.0 / book.non_name_total as f64;
                for (key, _, count) in &book.words {
                    if let Some(v) = strictly_future.get_mut(key) {
                        *v = (*v - (*count as f64) * inv).max(0.0);
                    }
                }
            }

            let (before, after, to_study) = eval_study_before_book(
                book,
                &matcher,
                &learned,
                &strictly_future,
                target_percent,
                fixed_words,
                lookahead,
            );
            let words_to_study = to_study.len() as u32;
            let mut preview_words = Vec::with_capacity(to_study.len().min(80));
            for (idx_w, (key, display, count)) in to_study.into_iter().enumerate() {
                learned.insert(key);
                if idx_w < 80 {
                    let status = matcher.status_of(&display, book.korean);
                    let badges = vocab::word_level_badges(&display, Lang::from_korean(book.korean));
                    preview_words.push(AnalyzedWordRow {
                        word: display,
                        count,
                        status,
                        badges,
                    });
                }
            }
            let mut taught_here = 0u32;
            if options.incidental_learning {
                let ev = eval_learn_while_reading_book(
                    book,
                    &matcher,
                    &learned,
                    &meetings,
                    effective_min,
                );
                for key in ev.newly_learned {
                    learned.insert(key);
                }
                for (key, count) in ev.new_meetings {
                    *meetings.entry(key).or_default() += count;
                }
                taught_here = ev.taught;
                total_taught = total_taught.saturating_add(taught_here);
            }
            total_study = total_study.saturating_add(words_to_study);
            min_cov = min_cov.min(before);
            steps.push(ReadingPathStep {
                book_id: book.input.book_id.clone(),
                started_progress: book.input.progress_percent,
                before_coverage_percent: before,
                after_coverage_percent: after,
                words_taught: taught_here,
                words_to_study,
                lookups: 0,
                study_words: preview_words,
            });
        }
    }

    ReadingPathResult {
        steps,
        total_words_to_study: total_study,
        total_words_taught: total_taught,
        min_step_coverage: min_cov,
    }
}

#[uniffi::export]
pub fn reading_path_step_study_tsv(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    target_book_id: String,
    target_percent: f32,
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
            lookahead: STUDY_LOOKAHEAD as f32,
            incidental_learning: false,
            keep_series: true,
            min_count: 10,
            read_percent: 90,
            manual_order: Vec::new(),
        },
    )
}

#[uniffi::export]
pub fn reading_path_step_study_tsv_v2(
    inputs: Vec<ReadingPathBookInput>,
    matcher: Arc<VocabMatcher>,
    target_book_id: String,
    options: ReadingPathOptions,
) -> String {
    let effective_min = options.min_count.max(1);
    let effective_pct = options.read_percent.clamp(10, 100);
    let target_percent = options.target_percent.clamp(50.0, 100.0);
    let lookahead = options.lookahead.clamp(0.0, 1.0);
    let fixed_words = options.fixed_words.filter(|&n| n > 0);
    let books = load_path_books(inputs, &matcher, effective_min, effective_pct);
    let mut remaining: Vec<usize> = if options.manual_order.is_empty() {
        (0..books.len()).collect()
    } else {
        let mut ordered = Vec::with_capacity(books.len());
        let mut seen = FxHashSet::default();
        for id in &options.manual_order {
            if let Some(pos) = books.iter().position(|b| &b.input.book_id == id)
                && seen.insert(pos)
            {
                ordered.push(pos);
            }
        }
        for i in 0..books.len() {
            if seen.insert(i) {
                ordered.push(i);
            }
        }
        ordered
    };
    let use_manual = !options.manual_order.is_empty();
    let mut learned: FxHashSet<String> = FxHashSet::default();
    let mut meetings: FxHashMap<String, u32> = FxHashMap::default();

    while !remaining.is_empty() {
        let mut total_future: FxHashMap<String, f64> = FxHashMap::default();
        for &i in &remaining {
            if books[i].non_name_total == 0 {
                continue;
            }
            let inv = 1.0 / books[i].non_name_total as f64;
            for (key, _, count) in &books[i].words {
                *total_future.entry(key.clone()).or_default() += (*count as f64) * inv;
            }
        }
        let best = if use_manual {
            remaining[0]
        } else {
            let pool: Vec<usize> = if options.keep_series {
                let candidates: Vec<usize> = remaining
                    .iter()
                    .copied()
                    .filter(|&i| is_series_unlocked(i, &books, &remaining))
                    .collect();
                if candidates.is_empty() {
                    remaining.clone()
                } else {
                    candidates
                }
            } else {
                remaining.clone()
            };
            pool.into_iter()
                .min_by(|&a, &b| {
                    let (ba, aa, sa) = eval_study_before_book(
                        &books[a],
                        &matcher,
                        &learned,
                        &FxHashMap::default(),
                        target_percent,
                        fixed_words,
                        0.0,
                    );
                    let (bb, ab, sb) = eval_study_before_book(
                        &books[b],
                        &matcher,
                        &learned,
                        &FxHashMap::default(),
                        target_percent,
                        fixed_words,
                        0.0,
                    );
                    if options.optimize_total {
                        sa.len()
                            .cmp(&sb.len())
                            .then_with(|| ab.total_cmp(&aa))
                            .then_with(|| bb.total_cmp(&ba))
                    } else {
                        bb.total_cmp(&ba)
                            .then_with(|| sa.len().cmp(&sb.len()))
                            .then_with(|| ab.total_cmp(&aa))
                    }
                })
                .unwrap()
        };

        remaining.retain(|&i| i != best);
        let book = &books[best];
        let mut strictly_future = total_future;
        if book.non_name_total > 0 {
            let inv = 1.0 / book.non_name_total as f64;
            for (key, _, count) in &book.words {
                if let Some(v) = strictly_future.get_mut(key) {
                    *v = (*v - (*count as f64) * inv).max(0.0);
                }
            }
        }
        let (_, _, to_study) = eval_study_before_book(
            book,
            &matcher,
            &learned,
            &strictly_future,
            target_percent,
            fixed_words,
            lookahead,
        );
        if book.input.book_id == target_book_id {
            let mut out = String::from("word\tcount\n");
            for (_, display, count) in to_study {
                out.push_str(&display);
                out.push('\t');
                out.push_str(&count.to_string());
                out.push('\n');
            }
            return out;
        }
        for (key, _, _) in to_study {
            learned.insert(key);
        }
        if options.incidental_learning {
            let ev =
                eval_learn_while_reading_book(book, &matcher, &learned, &meetings, effective_min);
            for key in ev.newly_learned {
                learned.insert(key);
            }
            for (key, count) in ev.new_meetings {
                *meetings.entry(key).or_default() += count;
            }
        }
    }
    "word\tcount\n".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::VocabSnapshotInput;

    fn test_matcher_with_hapax(known_zh: Vec<&str>, skip_hapax: bool) -> Arc<VocabMatcher> {
        VocabMatcher::new(VocabSnapshotInput {
            hsk2025_levels: vec![],
            hsk2021_levels: vec![],
            hsk2_levels: vec![],
            tocfl_levels: vec![],
            korean_levels: vec![],
            marked_known_zh: known_zh.into_iter().map(str::to_owned).collect(),
            marked_unknown_zh: vec![],
            list_words_zh: vec![],
            names_zh: vec![],
            marked_known_ko: vec![],
            marked_unknown_ko: vec![],
            list_words_ko: vec![],
            names_ko: vec![],
            learned_reading_zh: vec![],
            learned_reading_ko: vec![],
            taken_back_zh: vec![],
            taken_back_ko: vec![],
            match_script_variants: true,
            match_korean_forms: true,
            anki_new: vec![],
            anki_learning: vec![],
            anki_young: vec![],
            anki_mature: vec![],
            skip_hapax,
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
            korean: false,
            total_characters: total_chars,
            total_words,
            chars: chars.into_iter().collect(),
            words: word_vec,
            names: Vec::new(),
        };
        let path = dir.join(format!("{name}.bin"));
        save_profile(&path, &profile).unwrap();
        path.to_string_lossy().into_owned()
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

        let col = compute_collection_report(
            vec![p_easy.clone(), p_vol1.clone(), p_vol2.clone()],
            matcher.clone(),
            50,
        );
        assert_eq!(col.analyzed_books, 3);
        assert_eq!(col.unique_words, 5); // union: 渡口, 灯笼, 竹篙, 石阶, 河堤
        assert_eq!(col.known_unique_words, 1);
        assert_eq!(col.unknown_unique_words, 4);

        let inputs = vec![
            ReadingPathBookInput {
                book_id: "vol2".into(),
                profile_path: p_vol2.clone(),
                series: "雾渡".into(),
                series_index_tenths: Some(20),
                progress_percent: 0,
                opened_at: 0,
            },
            ReadingPathBookInput {
                book_id: "easy".into(),
                profile_path: p_easy.clone(),
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
            },
            ReadingPathBookInput {
                book_id: "vol1".into(),
                profile_path: p_vol1.clone(),
                series: "雾渡".into(),
                series_index_tenths: Some(10),
                progress_percent: 0,
                opened_at: 0,
            },
        ];

        // Learn while reading: easy first (has 渡口 known), then vol1 before vol2 (series order!).
        let lwr = compute_reading_path(inputs.clone(), matcher.clone(), false, 95.0, 10, 90);
        let ids: Vec<&str> = lwr.steps.iter().map(|s| s.book_id.as_str()).collect();
        assert_eq!(ids, vec!["easy", "vol1", "vol2"]);
        // By vol2, 灯笼 + 石阶 + 竹篙 were already taught by easy + vol1 -> 100% starting coverage!
        assert!(lwr.steps[2].before_coverage_percent > 99.0);

        // Study before book: vol1 before vol2, and TSV exports non-empty study words.
        let study = compute_reading_path(inputs.clone(), matcher.clone(), true, 95.0, 10, 90);
        let study_ids: Vec<&str> = study.steps.iter().map(|s| s.book_id.as_str()).collect();
        let pos_v1 = study_ids.iter().position(|&id| id == "vol1").unwrap();
        let pos_v2 = study_ids.iter().position(|&id| id == "vol2").unwrap();
        assert!(pos_v1 < pos_v2);
        let tsv = reading_path_step_study_tsv(inputs, matcher, "easy".into(), 95.0);
        assert!(tsv.starts_with("word\tcount\n"));
        assert!(tsv.contains("灯笼"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reading_path_v2_options_skip_hapax_and_prefer_jieba() {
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
                profile_path: p_a,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
            },
            ReadingPathBookInput {
                book_id: "b".into(),
                profile_path: p_b,
                series: "".into(),
                series_index_tenths: None,
                progress_percent: 0,
                opened_at: 0,
            },
        ];
        let res = compute_reading_path_v2(
            inputs,
            m_normal,
            ReadingPathOptions {
                study_before_book: true,
                target_percent: 95.0,
                fixed_words: Some(1),
                optimize_total: true,
                lookahead: 0.5,
                incidental_learning: true,
                keep_series: false,
                min_count: 10,
                read_percent: 100,
                manual_order: vec!["b".into(), "a".into()],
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

        // 3. prefer_jieba toggle
        crate::analysis::set_prefer_jieba(true);
        assert!(crate::analysis::prefer_jieba());
        assert_eq!(crate::analysis::chinese_segmenter_label(), "jieba");
        crate::analysis::set_prefer_jieba(false);
        assert!(!crate::analysis::prefer_jieba());

        let _ = fs::remove_dir_all(&dir);
    }
}

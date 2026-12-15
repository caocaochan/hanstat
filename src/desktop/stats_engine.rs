#![allow(dead_code)]
//! Real background statistics, Reading Path optimizer (`hanstat::plan`),
//! Knowledge loader (`hanstat::anki` + `hanstat::known`), Writing Style store
//! (`hanstat::style`), and full Book Analysis pipeline (`hanstat::analyze`).

use hanstat::analyze::{self, AnalysisOptions, Prepared, Report};
use hanstat::anki::{self, BookCoverage, Collection, Knowledge, SegConfig};
use hanstat::books;
use hanstat::cache::Cache;
use hanstat::discover::{self, Candidate};
use hanstat::extract::{Book, InputOptions};
use hanstat::history::{self, Entry, History, Stats as HistoryStats};
use hanstat::known;
use hanstat::plan::{self, Library as PlanLibrary, Mode as PlanMode, Params as PlanParams};
use hanstat::profile::{self, Positions, Profile};
use hanstat::reading_stats as rs;
use hanstat::segment::{self, SegmenterKind};
use hanstat::settings::Settings;
use hanstat::style;
use hanstat_reading_core::lang::Lang;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Breakdown of known vocabulary sources for Library → Statistics → Vocabulary.
#[derive(Clone, Debug, Default)]
pub struct KnowledgeSummary {
    pub anki_enabled: bool,
    pub anki_source: String,
    pub total_words: usize,
    pub total_chars: usize,
    pub anki_words: usize,
    pub manual_count: usize,
    pub lists_count: usize,
    pub read_books_count: usize,
    pub lookups_count: usize,
}

/// Real cross-library vocabulary statistics computed from saved `Profile` files.
#[derive(Clone, Debug, Default)]
pub struct LibraryVocabStats {
    pub lang: Lang,
    pub profiled_books: usize,
    pub total_books: usize,
    pub skip_hapax: bool,
    pub fold: bool,
    pub unique_words: usize,
    pub only_one_book: usize,
    pub in_every_book: usize,
    pub unique_chars: usize,
    pub total_chars: u64,
    pub known_chars: usize,
    /// Distinct words needed for 80%, 90%, 95%, 98% of running words.
    pub cover_at: [usize; 4],
    pub known_running_pct: f64,
    pub known_unique_words: usize,
    pub book_known_now: HashMap<String, f64>,
    pub style_scores: HashMap<String, f32>,
    pub style_offsets: HashMap<String, f64>,
    pub coverage_curve: Vec<(f32, f32)>,
    pub spread_bars: Vec<(String, u64)>,
    /// `(word, book_count, total_occurrences)` of top unknown words across the library.
    pub widespread_unknown: Vec<(String, usize, u64)>,
    pub knowledge_summary: KnowledgeSummary,
}

/// One optimised step in the Reading Path (`hanstat::plan::Step`).
#[derive(Clone, Debug)]
pub struct PlanStepRow {
    pub book_id: String,
    pub title: String,
    pub now: f64,
    pub reached: f64,
    pub reading: f64,
    pub start: f64,
    pub study_count: usize,
    pub study_words: Vec<String>,
    pub learned_count: usize,
    pub lookups: u64,
    pub gained: usize,
    pub offset: f64,
    pub from: Option<f64>,
    pub learned_so_far: usize,
}

/// Result of running the real `hanstat::plan` optimizer.
#[derive(Clone, Debug, Default)]
pub struct ComputedPlan {
    pub lang: Lang,
    pub learn_while_reading: bool,
    pub steps: Vec<PlanStepRow>,
    pub path_vocab_known: usize,
    pub path_vocab_total: usize,
    pub total_study: usize,
    pub peak_study: usize,
    pub total_learned: usize,
    pub total_lookups: u64,
    pub lowest_start: f64,
}

/// Precomputed chart/overview summaries so `views/book.rs` never rescans
/// `word_freq` 7× or recounts every character of every section per frame.
#[derive(Clone, Debug, Default)]
pub struct BookOverviewPrecomputed {
    pub curve_pts: Vec<(f32, f32)>,
    /// Running-word counts for `[Mature, Young, Listed, Learning, New, NotInAnki]`.
    pub status_counts: Option<[u64; 6]>,
    /// `(pct, words_needed)` for `[80, 90, 95, 98, 99]`.
    pub milestones: [(u32, u64); 5],
    pub section_char_counts: Vec<usize>,
    /// Japanese: running words by JLPT level, `[not listed, N5, N4, N3, N2, N1]`.
    pub jlpt: Option<[u64; 6]>,
    /// Japanese: running kanji by grade, `[school 1–6, other jōyō, jinmeiyō,
    /// other]` (KANJIDIC2).
    pub kanji_grades: Option<[u64; 4]>,
}

impl BookOverviewPrecomputed {
    pub fn compute(book: &Book, report: &Report) -> Self {
        let total_w = report.words_total.max(1) as f64;
        let n = report.word_freq.len().max(1);
        let step = (n / 36).max(1);
        let mut curve_pts = Vec::with_capacity(40);
        curve_pts.push((0.0, 0.0));
        let mut acc = 0u64;

        let targets = [80u32, 90, 95, 98, 99];
        let target_counts: [u64; 5] =
            targets.map(|pct| ((total_w * pct as f64) / 100.0).ceil() as u64);
        let mut milestones = [(80u32, 0u64), (90, 0), (95, 0), (98, 0), (99, 0)];
        let mut m_idx = 0usize;

        for (i, &(_, c)) in report.word_freq.iter().enumerate() {
            acc += c as u64;
            let words_so_far = (i + 1) as u64;
            while m_idx < 5 && acc >= target_counts[m_idx] {
                milestones[m_idx] = (targets[m_idx], words_so_far);
                m_idx += 1;
            }
            if (i + 1) % step == 0 || i + 1 == n {
                curve_pts.push(((i + 1) as f32 / n as f32, (acc as f64 / total_w) as f32));
            }
        }
        while m_idx < 5 {
            milestones[m_idx] = (targets[m_idx], report.word_freq.len() as u64);
            m_idx += 1;
        }

        let status_counts = report.anki.as_ref().map(|cov| {
            let mut counts = [0u64; 6];
            for (&(_, count), &st) in report.word_freq.iter().zip(&cov.word_status) {
                let n = count as u64;
                match st {
                    hanstat::anki::Status::Mature => counts[0] += n,
                    hanstat::anki::Status::Young => counts[1] += n,
                    hanstat::anki::Status::Listed => counts[2] += n,
                    hanstat::anki::Status::Learning => counts[3] += n,
                    hanstat::anki::Status::New => counts[4] += n,
                    hanstat::anki::Status::NotInAnki => counts[5] += n,
                }
            }
            counts
        });

        let section_char_counts = book
            .sections
            .iter()
            .map(|sec| sec.paragraphs.iter().map(|p| p.chars().count()).sum())
            .collect();

        let ja = report.segmenter.lang().is_ja();
        let jlpt = ja.then(|| {
            let mut c = [0u64; 6];
            for (w, n) in &report.word_freq {
                let level = hanstat::japanese::curriculum_level(w).map_or(0, usize::from);
                c[level.min(5)] += *n as u64;
            }
            c
        });
        let kanji_grades = ja.then(|| {
            let mut c = [0u64; 4];
            for &(ch, n) in report
                .char_freq
                .iter()
                .filter(|(ch, _)| hanstat::chars::is_han(*ch))
            {
                let i = match hanstat::japanese::kanji_grade(ch) {
                    Some(1..=6) => 0,
                    Some(8) => 1,
                    Some(_) => 2,
                    None => 3,
                };
                c[i] += n as u64;
            }
            c
        });

        Self {
            curve_pts,
            status_counts,
            milestones,
            section_char_counts,
            jlpt,
            kanji_grades,
        }
    }
}

/// Full real analysis bundle for a single book (`Book` view).
#[derive(Clone)]
pub struct FullBookAnalysis {
    pub id: String,
    pub path: PathBuf,
    pub book: Arc<Book>,
    pub prep: Arc<Prepared>,
    pub included: Vec<bool>,
    pub report: Arc<Report>,
    pub overview: Arc<BookOverviewPrecomputed>,
    pub style_score: Option<f32>,
    pub suggestions: Arc<Vec<Candidate>>,
    pub knowledge: Arc<Knowledge>,
}

/// Analysis + coverage input fingerprint (matches pre-GPUI `Entry.inputs` format).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputsDigest {
    pub analysis: String,
    pub coverage: String,
}

impl InputsDigest {
    pub fn joined(&self) -> String {
        format!("{}/{}", self.analysis, self.coverage)
    }

    pub fn analysis_of(inputs: &str) -> Option<&str> {
        inputs.split_once('/').map(|(a, _)| a)
    }
}

fn knowledge_digest(k: &Knowledge) -> String {
    let mut h = Sha256::new();
    h.update([u8::from(k.fold)]);
    let mut words: Vec<(&String, u8)> = k.words.iter().map(|(w, s)| (w, *s as u8)).collect();
    words.sort_unstable_by(|a, b| a.0.cmp(b.0));
    h.update((words.len() as u64).to_le_bytes());
    for (w, s) in words {
        h.update((w.len() as u64).to_le_bytes());
        h.update(w.as_bytes());
        h.update([s]);
    }
    let mut chars: Vec<(char, u8)> = k.chars.iter().map(|(&c, &s)| (c, s as u8)).collect();
    chars.sort_unstable_by_key(|(c, _)| *c);
    h.update((chars.len() as u64).to_le_bytes());
    for (c, s) in chars {
        h.update((c as u32).to_le_bytes());
        h.update([s]);
    }
    h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Compute the per-language `InputsDigest` matching pre-GPUI `App::lang_inputs`.
pub fn lang_inputs_digest(
    lang: Lang,
    settings: &Settings,
    known_settings: &known::Settings,
    knowledge: &Knowledge,
) -> InputsDigest {
    let text = |h: &mut Sha256, s: &str| {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    let hex = |h: Sha256| -> String {
        h.finalize()[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };

    let zh = lang.is_zh();
    let user_words_owned = user_words_for(lang, known_settings);
    let fold = zh && knowledge.fold;
    let llm = zh && settings.llm_segmentation;

    let mut h = Sha256::new();
    text(&mut h, env!("HANSTAT_LIBRARY_FINGERPRINT"));
    match lang {
        Lang::Zh => {}
        Lang::Ko => text(&mut h, &segment::model_identity(SegmenterKind::Kiwi)),
        Lang::Ja => text(&mut h, &segment::model_identity(SegmenterKind::Sudachi)),
    }
    h.update([u8::from(fold)]);
    text(&mut h, if llm { hanstat::seg_llm::method() } else { "" });
    h.update((user_words_owned.len() as u64).to_le_bytes());
    for w in &user_words_owned {
        text(&mut h, w);
    }
    let seg = if zh {
        known_settings.segmenter_words()
    } else {
        Vec::new()
    };
    h.update((seg.len() as u64).to_le_bytes());
    for w in &seg {
        text(&mut h, w);
    }
    let analysis = hex(h);

    let mut h = Sha256::new();
    text(&mut h, env!("HANSTAT_COVERAGE_FINGERPRINT"));
    h.update([u8::from(settings.skip_hapax)]);
    text(&mut h, &knowledge_digest(knowledge));
    InputsDigest {
        analysis,
        coverage: hex(h),
    }
}

/// Build combined `Knowledge` from Anki (if enabled) + `known.json`.
pub fn load_combined_knowledge(
    known_settings: &known::Settings,
    lang: Lang,
) -> (Arc<Knowledge>, KnowledgeSummary) {
    let (anki_settings, _) = anki::Settings::load();
    let fold = lang.is_zh() && anki_settings.match_across_scripts;

    let mut knowledge = Knowledge::empty(fold);
    let mut anki_words = 0usize;
    let mut source_parts: Vec<String> = Vec::new();

    // Anki decks are Chinese or Korean until Japanese Anki support (J5).
    if !lang.is_ja()
        && anki_settings.enabled
        && anki_settings.has_selection()
        && let Some(col_path) = &anki_settings.collection
        && col_path.is_file()
        && let Ok(col) = Collection::open(col_path)
    {
        let seg_words = user_words_for(lang, known_settings);
        let seg_kind = if lang.is_ko() {
            SegmenterKind::Kiwi
        } else if segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached()) {
            SegmenterKind::Ltp
        } else {
            SegmenterKind::Jieba
        };
        let seg = SegConfig::new(seg_kind, None, &seg_words);
        if let Ok(ak) = col.knowledge(&anki_settings, &seg) {
            anki_words = ak.words.values().filter(|s| s.is_known()).count();
            knowledge = ak;
            source_parts.push("Anki".to_owned());
        }
    }

    if !lang.is_zh() {
        if let Some(k) = known_settings.lang_knowledge(lang, Some(&knowledge)) {
            knowledge = k;
            source_parts.push(format!("{} vocab", lang.name()));
        }
    } else {
        let zh_words: Vec<String> = known_settings.words(fold).map(str::to_owned).collect();
        if !zh_words.is_empty() {
            let label = known_settings.label();
            let src = if label.is_empty() {
                "Known lists".to_owned()
            } else {
                label
            };
            knowledge.add_listed(zh_words.iter().map(String::as_str), src.clone());
            source_parts.push(src);
        }
    }

    let total_words = knowledge.words.values().filter(|s| s.is_known()).count();
    let total_chars = knowledge.chars.values().filter(|s| s.is_known()).count();
    let summary = KnowledgeSummary {
        anki_enabled: anki_settings.enabled && anki_words > 0,
        anki_source: if source_parts.is_empty() {
            "None configured".to_owned()
        } else {
            source_parts.join(" + ")
        },
        total_words,
        total_chars,
        anki_words,
        manual_count: known_settings
            .lang_words(lang)
            .map_or(known_settings.marked.len(), |w| w.marked.len()),
        lists_count: known_settings
            .lang_words(lang)
            .map_or(known_settings.lists.len(), |w| w.lists.len()),
        read_books_count: known_settings.read.len(),
        lookups_count: rs::lookups(lang).len(),
    };

    (Arc::new(knowledge), summary)
}

/// Compute real Library Vocabulary Statistics and Reading Path from saved `Profile` files.
/// Also returns the loaded `Knowledge` and `WordCounts` for `lang` so callers do not
/// reopen Anki or re-read every book's `Profile` a second time.
pub fn compute_library_stats_and_plan(
    entries: Vec<Entry>,
    lang: Lang,
    settings: Settings,
    known_settings: known::Settings,
    left_out: HashSet<String>,
    marked_read: HashSet<String>,
    plan_settings: plan::Settings,
) -> (
    LibraryVocabStats,
    ComputedPlan,
    Arc<Knowledge>,
    crate::dict_popup::WordCounts,
) {
    let (knowledge, knowledge_summary) = load_combined_knowledge(&known_settings, lang);
    let fold = lang.is_zh() && knowledge.fold;
    let skip_hapax = settings.skip_hapax;

    let (style_store, _) = style::Store::load();
    let mut style_scores: HashMap<String, f32> = HashMap::new();
    let mut style_offsets: HashMap<String, f64> = HashMap::new();
    if settings.writing_style {
        for (id, score) in style_store.current_for(lang) {
            style_scores.insert(id.to_owned(), score);
            if lang.is_zh() {
                let offset = style::target_offset(score, settings.style_weight);
                style_offsets.insert(id.to_owned(), offset);
            }
        }
    }

    let hist_path = History::path();
    let mut loaded_profiles: Vec<(Entry, Profile)> = Vec::new();
    let mut word_counts = crate::dict_popup::WordCounts::default();
    for entry in &entries {
        let p_path = profile::path_in(&hist_path, &entry.id);
        if let Some(prof) = Profile::load(&p_path) {
            word_counts.add(&prof.words);
            loaded_profiles.push((entry.clone(), prof));
        }
    }

    // 1. Cross-library vocabulary statistics
    let mut stats = LibraryVocabStats {
        lang,
        profiled_books: loaded_profiles.len(),
        total_books: entries.len(),
        skip_hapax,
        fold,
        style_scores: style_scores.clone(),
        style_offsets: style_offsets.clone(),
        knowledge_summary,
        ..Default::default()
    };

    if !loaded_profiles.is_empty() {
        let mut global_words: HashMap<String, (usize, u64)> = HashMap::new();
        let mut global_chars: HashSet<char> = HashSet::new();
        let mut total_char_occ: u64 = 0;
        let mut total_running: u64 = 0;
        let mut known_running: u64 = 0;

        for (entry, prof) in &loaded_profiles {
            let mut book_total: u64 = 0;
            let mut book_known: u64 = 0;
            let mut seen_in_book: HashSet<String> = HashSet::new();

            // Exclude 2+ char book-specific names from known % (matching BookCoverage::compute).
            let name_pats: Vec<&str> = prof
                .names
                .iter()
                .filter(|n| n.chars().count() >= 2)
                .map(String::as_str)
                .collect();
            let name_ac = (!name_pats.is_empty())
                .then(|| aho_corasick::AhoCorasick::new(&name_pats).ok())
                .flatten();

            for (w, count) in &prof.words {
                let count = *count;
                if skip_hapax && count <= 1 {
                    continue;
                }
                let is_name = name_ac.as_ref().is_some_and(|ac| ac.is_match(w.as_str()));
                let key = anki::fold(w, fold);
                let c = count as u64;
                if !is_name {
                    book_total += c;
                    total_running += c;
                    if knowledge.word(&key).is_known() {
                        book_known += c;
                        known_running += c;
                    }
                }

                let is_new_in_book = seen_in_book.insert(key.clone());
                let agg = global_words.entry(key).or_insert((0, 0));
                if is_new_in_book {
                    agg.0 += 1;
                }
                agg.1 += c;

                for ch in w.chars() {
                    let keep = match lang {
                        Lang::Ko => hanstat::korean::is_syllable(ch),
                        Lang::Ja => hanstat::japanese::is_counted_char(ch),
                        Lang::Zh => hanstat::chars::is_han(ch),
                    };
                    if keep {
                        global_chars.insert(ch);
                        total_char_occ += c;
                    }
                }
            }

            if book_total > 0 {
                stats.book_known_now.insert(
                    entry.id.clone(),
                    (book_known as f64 / book_total as f64) * 100.0,
                );
            }
        }

        stats.unique_words = global_words.len();
        stats.unique_chars = global_chars.len();
        stats.total_chars = total_char_occ;
        stats.known_chars = global_chars
            .iter()
            .filter(|&&c| knowledge.char(c).is_known())
            .count();
        stats.known_running_pct = if total_running > 0 {
            (known_running as f64 / total_running as f64) * 100.0
        } else {
            0.0
        };
        stats.known_unique_words = global_words
            .keys()
            .filter(|w| knowledge.word(w).is_known())
            .count();

        let n_books = loaded_profiles.len();
        stats.only_one_book = global_words.values().filter(|(bc, _)| *bc == 1).count();
        stats.in_every_book = global_words
            .values()
            .filter(|(bc, _)| *bc == n_books)
            .count();

        // Sort words by total frequency descending for coverage curve & 80/90/95/98 thresholds
        let mut by_freq: Vec<(&String, usize, u64)> = global_words
            .iter()
            .map(|(w, &(bc, occ))| (w, bc, occ))
            .collect();
        by_freq.sort_by_key(|x| std::cmp::Reverse(x.2));

        let targets = [0.80_f64, 0.90, 0.95, 0.98];
        let mut acc: u64 = 0;
        // The frequency list includes names. The running-known percentage
        // excludes them, so its denominator would let the curve exceed 100%.
        let denom = by_freq.iter().map(|(_, _, n)| n).sum::<u64>().max(1) as f64;
        let total_distinct = by_freq.len().max(1);
        let step = (total_distinct / 36).max(1);
        stats.coverage_curve.push((0.0, 0.0));

        for (i, &(_, _, occ)) in by_freq.iter().enumerate() {
            acc += occ;
            let share = acc as f64 / denom;
            for (ti, &t) in targets.iter().enumerate() {
                if stats.cover_at[ti] == 0 && share >= t {
                    stats.cover_at[ti] = i + 1;
                }
            }
            if (i + 1) % step == 0 || i + 1 == total_distinct {
                stats
                    .coverage_curve
                    .push(((i + 1) as f32 / total_distinct as f32, share as f32));
            }
        }

        // Word spread buckets (how many books each word appears in)
        let mut buckets = [0u64; 6];
        for &(_, bc, _) in &by_freq {
            let bi = match bc {
                1 => 0,
                2 => 1,
                3 => 2,
                4..=5 => 3,
                6..=10 => 4,
                _ => 5,
            };
            buckets[bi] += 1;
        }
        let labels = [
            "1 book",
            "2 books",
            "3 books",
            "4–5 books",
            "6–10 books",
            "11+ books",
        ];
        stats.spread_bars = labels
            .iter()
            .zip(buckets)
            .filter(|(_, c)| *c > 0)
            .map(|(&l, c)| (l.to_owned(), c))
            .collect();

        // Top 100 widespread unknown words across the library
        let mut unknown_list: Vec<(String, usize, u64)> = by_freq
            .into_iter()
            .filter(|(w, _, _)| !knowledge.word(w).is_known())
            .map(|(w, bc, occ)| (w.clone(), bc, occ))
            .collect();
        unknown_list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        unknown_list.truncate(100);
        stats.widespread_unknown = unknown_list;
    }

    // 2. Real Reading Path optimizer (`hanstat::plan`)
    let mut plan_books_input: Vec<(String, Profile, Option<profile::Positions>)> = Vec::new();
    let mut plan_id_title: Vec<(String, String)> = Vec::new();
    let mut read_meetings: Vec<Vec<(String, u32)>> = Vec::new();
    let mut entry_by_id: HashMap<String, Entry> = HashMap::new();
    for (entry, prof) in loaded_profiles {
        if marked_read.contains(&entry.id) {
            read_meetings.push(prof.words);
            continue;
        }
        if left_out.contains(&entry.id) {
            continue;
        }
        let pos_path = profile::positions_path_in(&hist_path, &entry.id);
        let pos = profile::Positions::load(&pos_path, prof.digest(), prof.words.len());
        plan_id_title.push((entry.id.clone(), entry.title.clone()));
        entry_by_id.insert(entry.id.clone(), entry.clone());
        plan_books_input.push((entry.title, prof, pos));
    }

    let mut computed_plan = ComputedPlan {
        lang,
        learn_while_reading: matches!(plan_settings.mode, PlanMode::Read),
        ..Default::default()
    };

    if !plan_books_input.is_empty() {
        let mut lib = PlanLibrary::build_with(fold, skip_hapax, plan_books_input);
        if settings.writing_style {
            lib.set_offsets(|id| style_offsets.get(id).copied().unwrap_or(0.0));
        }

        // Pin currently-reading books to the top of the Reading Path (matching pre-GPUI behaviour).
        let (places, book_stats_map) = rs::with(|st| (st.places.clone(), st.books.clone()));
        let books_dir = hanstat::books::dir_in(&hist_path);
        lib.set_reading(|b| {
            let entry = entry_by_id.get(&b.id)?;
            let place = places.get(&b.id);
            let bs = book_stats_map.get(&b.id);
            if bs.is_some_and(|s| s.finished.is_some()) {
                return None;
            }
            if place.is_none() && bs.is_none() {
                return None;
            }
            let saved_ts = place.map(|p| p.saved).unwrap_or(0).max(
                bs.and_then(|s| s.sessions.last().map(|x| x.end).or(s.first_read))
                    .unwrap_or(0),
            );

            // 1. Reading stats progress (`(read_chars + listen_chars) / han_total`)
            let rw_stats = bs.and_then(|s| {
                let t = s.totals();
                let read_chars = t.read_chars.saturating_add(t.listen_chars);
                let total = if s.han_total > 0 {
                    s.han_total
                } else {
                    entry.stats.han_total
                };
                if total > 0 && read_chars > 0 {
                    let frac = (read_chars as f32 / total as f32).clamp(0.0, 0.99);
                    Some(b.running_word_at_progress(frac))
                } else {
                    None
                }
            });

            // 2. Saved reader place (`LeftAt` spine + offset / cached progress)
            let rw_place = place.and_then(|p| {
                if let Some(frac) = p.progress.filter(|v| v.is_finite() && *v > 0.0) {
                    return Some(b.running_word_at_progress(frac.clamp(0.0, 0.99)));
                }
                let path =
                    hanstat::books::stored(&books_dir, &b.id).unwrap_or_else(|| entry.path.clone());
                if let Ok(epub) = hanstat_reading_core::epub::Epub::open(
                    &path,
                    hanstat_reading_core::extract::EncodingChoice::Auto,
                    hanstat_reading_core::extract::LanguageChoice::Auto,
                ) {
                    if b.has_positions()
                        && let Some(href) = epub.spine.get(p.spine as usize)
                        && let Some(rw) = b.running_word_at(href, 0.0)
                    {
                        return Some(rw);
                    }
                    if epub.spine.len() > 1 && p.spine > 0 {
                        let frac = (p.spine as f32 / epub.spine.len() as f32).clamp(0.0, 0.99);
                        return Some(b.running_word_at_progress(frac));
                    }
                }
                None
            });

            let rw = rw_place.or(rw_stats)?;
            Some((rw, saved_ts))
        });

        let mut known0 = lib.known(Some(&knowledge));
        if matches!(plan_settings.mode, PlanMode::Read) && !read_meetings.is_empty() {
            lib.add_read_meetings(&mut known0, read_meetings.iter().map(Vec::as_slice));
        }
        let indices: Vec<usize> = (0..plan_id_title.len()).collect();
        let params: PlanParams = plan_settings.params();
        let width = plan::width_for(&lib, &indices, 0.35);
        let cancel = AtomicBool::new(false);

        let chosen_path = if let Some(manual_ids) = plan_settings.manual_order(lang) {
            let mut order: Vec<usize> = manual_ids
                .iter()
                .filter_map(|mid| plan_id_title.iter().position(|(id, _)| id == mid))
                .collect();
            for i in 0..plan_id_title.len() {
                if !order.contains(&i) {
                    order.push(i);
                }
            }
            Some(lib.evaluate(&known0, &params, &order))
        } else {
            lib.optimise(&known0, &params, &indices, width, &cancel)
        };

        if let Some(path) = chosen_path {
            let (pv_total, pv_known) = lib.vocabulary_counts(&indices, &known0);
            computed_plan.path_vocab_known = pv_known;
            computed_plan.path_vocab_total = pv_total;
            computed_plan.total_study = path.total_study();
            computed_plan.peak_study = path.peak();
            computed_plan.total_learned = path.total_learned();
            computed_plan.total_lookups = path.total_lookups();
            computed_plan.lowest_start = path.lowest_start();

            computed_plan.steps = path
                .steps
                .into_iter()
                .map(|s| {
                    let (book_id, title) = plan_id_title
                        .get(s.book)
                        .cloned()
                        .unwrap_or_else(|| (String::new(), "Unknown".to_owned()));
                    let study_words: Vec<String> = s
                        .study
                        .iter()
                        .map(|&wid| lib.word(wid).to_owned())
                        .collect();
                    PlanStepRow {
                        book_id,
                        title,
                        now: s.now,
                        reached: s.reached,
                        reading: s.reading,
                        start: s.start,
                        study_count: study_words.len(),
                        study_words,
                        learned_count: s.by_reading,
                        lookups: s.lookups,
                        gained: s.gained,
                        offset: s.offset,
                        from: s.from,
                        learned_so_far: s.learned_so_far,
                    }
                })
                .collect();
        }
    }

    (stats, computed_plan, knowledge, word_counts)
}

/// The words a book's text and the user's choices make names (forced
/// names): Chinese the user dictionary, other languages their own list.
pub fn user_words_for(lang: Lang, known_settings: &known::Settings) -> Vec<String> {
    match lang {
        Lang::Zh => hanstat::load_user_dict().0,
        _ => known_settings
            .lang_words(lang)
            .map(|w| w.names.clone())
            .unwrap_or_default(),
    }
}

/// Name suggestions of a book in a language with a morphological analyzer:
/// its proper nouns not yet forced names.
fn analyzer_suggestions(
    report: &Report,
    lang: Lang,
    known_settings: &known::Settings,
) -> Vec<Candidate> {
    let existing: HashSet<&str> = known_settings
        .lang_words(lang)
        .map(|w| w.names.iter().map(String::as_str).collect())
        .unwrap_or_default();
    // Japanese: Sudachi's names, with cut-up ones joined, often enough and
    // not rare longer forms (`japanese::name_suggestions`).
    let names = if lang.is_ja() {
        hanstat::japanese::name_suggestions(&report.proper_names, 3)
    } else {
        report.proper_names.clone()
    };
    names
        .iter()
        .filter(|(w, _)| !existing.contains(w.as_str()))
        .map(|(word, n)| Candidate {
            word: word.clone(),
            occurrences: *n,
            kept_whole: *n,
            cohesion: 0.0,
            dependency: 0.0,
            left_entropy: 0.0,
            right_entropy: 0.0,
            in_dictionary: false,
            // Japanese suggestions are already filtered (and left out of
            // the difficulty, as Chinese recommended names are).
            recommended: lang.is_ja(),
        })
        .collect()
}

/// Run the full `hanstat::analyze` pipeline (canonical import + LTP/Kiwi/Jieba +
/// optional LLM review + name discovery + Anki coverage + Profile/Positions/cover
/// persistence) for a single book on a background thread.
#[allow(clippy::too_many_arguments)]
pub fn analyze_book_full(
    existing_id: Option<String>,
    path: &Path,
    saved_sections: Option<Vec<bool>>,
    seg_kind: SegmenterKind,
    settings: &Settings,
    known_settings: &known::Settings,
) -> Result<(FullBookAnalysis, Entry), String> {
    let hist_path = History::path();
    let books_dir = books::dir_in(&hist_path);
    let imported = books::import(&books_dir, path, None);
    let (id, stored_path) = match imported {
        Ok(imp) => (imp.id, imp.path),
        Err(_) => {
            let cid = existing_id
                .or_else(|| history::file_id(path).ok())
                .unwrap_or_else(|| format!("local:{}", path.display()));
            (cid, path.to_path_buf())
        }
    };

    let cache = Cache::open();
    let input = settings.inputs_for(&stored_path, Some(&id));
    let book = Arc::new(InputOptions::load(input, &stored_path, cache.as_ref())?);
    let lang = book.lang;
    let zh = lang.is_zh();

    // Save cover thumbnails if present and not already cached on disk.
    if let Some(cover_bytes) = &book.cover {
        let small = history::cover_path(&id);
        if !small.is_file() {
            let _ = history::save_cover(cover_bytes, &small);
        }
        let large = history::large_cover_path(&id);
        if !large.is_file() {
            let _ = history::save_large_cover(cover_bytes, &large);
        }
    }

    let (knowledge, _) = load_combined_knowledge(known_settings, lang);
    let user_words = user_words_for(lang, known_settings);
    let known_seg_words: Vec<String> = if zh {
        known_settings.segmenter_words()
    } else {
        Vec::new()
    };

    let (tr, si) = analyze::detect_variant(&book);
    let variant = hanstat::script::classify(tr, si);
    let resolved_kind = seg_kind.for_book(&book, variant);
    if let Some(m) = segment::model_for(resolved_kind)
        && !m.is_cached()
    {
        m.ensure(&|_, _| {})?;
    }
    let options = AnalysisOptions {
        llm_review: zh && settings.llm_segmentation,
    };
    if options.llm_review && hanstat::seg_llm::supported() && !hanstat::seg_llm::models_ready() {
        let _ = hanstat::seg_llm::ensure_models(&|_, _| {});
    }

    let cancel = AtomicBool::new(false);
    let prep = Arc::new(analyze::analyze_book_with_variant_ext(
        &book,
        seg_kind,
        variant,
        &user_words,
        &known_seg_words,
        options,
        cache.as_ref(),
        &|_, _| {},
        &cancel,
    )?);

    let included: Vec<bool> = match saved_sections {
        Some(inc) if inc.len() == book.sections.len() => inc,
        _ => book.sections.iter().map(|s| s.default_included()).collect(),
    };
    let fold = zh && knowledge.fold;
    let mut report = analyze::build_report(&book, &prep, &included, fold);

    let suggestions = if zh {
        let opts = analyze::discover_options(&report);
        let mut have: HashSet<String> = user_words.iter().cloned().collect();
        have.extend(report.auto_names.iter().cloned());
        discover::discover(&book, &included, &report.word_freq, &have, &opts)
    } else {
        analyzer_suggestions(&report, lang, known_settings)
    };

    let mut all_names_vec: Vec<String> = user_words;
    all_names_vec.extend(report.auto_names.iter().cloned());
    if zh || lang.is_ja() {
        all_names_vec.extend(
            suggestions
                .iter()
                .filter(|c| c.recommended)
                .map(|c| c.word.clone()),
        );
    }
    let names_set: HashSet<String> = all_names_vec.iter().cloned().collect();

    if !knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute(
            &knowledge,
            &report.char_freq,
            &report.word_freq,
            &names_set,
            settings.skip_hapax,
        ));
    }

    // Persist Profile and Positions identically to pre-GPUI.
    let prof = Profile::from_report(&id, &report, &all_names_vec);
    let _ = prof.save(&profile::path_in(&hist_path, &id));
    let positions = Positions::from_analysis(&book, &prep, &included, &report.word_freq);
    let _ = positions.save(&profile::positions_path_in(&hist_path, &id), prof.digest());

    let inputs = lang_inputs_digest(lang, settings, known_settings, &knowledge).joined();
    let title = report
        .title
        .clone()
        .or_else(|| {
            stored_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Untitled Book".to_owned());
    let entry = Entry {
        id: id.clone(),
        path: stored_path.clone(),
        title,
        analysed: crate::store::now_unix(),
        stats: HistoryStats::from_report(&report),
        sections: Some(included.clone()),
        inputs,
    };

    let (style_store, _) = style::Store::load();
    let style_score = style_store.get_for(&id, lang).map(|r| r.score);

    let overview = Arc::new(BookOverviewPrecomputed::compute(&book, &report));
    Ok((
        FullBookAnalysis {
            id,
            path: stored_path,
            book,
            prep,
            included,
            report: Arc::new(report),
            overview,
            style_score,
            suggestions: Arc::new(suggestions),
            knowledge,
        },
        entry,
    ))
}

/// Fast coverage-only refresh from a book's saved `Profile` (no re-segmentation).
pub fn coverage_only_refresh(
    entry: &Entry,
    settings: &Settings,
    knowledge: &Knowledge,
    inputs_joined: &str,
) -> Option<Entry> {
    let hist_path = History::path();
    let prof = Profile::load(&profile::path_in(&hist_path, &entry.id))?;
    let chars = prof.chars.as_deref()?;
    let names: HashSet<String> = prof.names.iter().cloned().collect();
    let mut updated = entry.clone();
    updated.stats.known = (!knowledge.words.is_empty()).then(|| {
        let cov = BookCoverage::compute(knowledge, chars, &prof.words, &names, settings.skip_hapax);
        history::Known::from_coverage(&cov)
    });
    updated.inputs = inputs_joined.to_owned();
    Some(updated)
}

/// Full background re-analysis of one Library `Entry` (updating `Profile`, `Positions`,
/// covers, and `Entry.stats` + `Entry.inputs`).
#[allow(clippy::too_many_arguments)]
pub fn reanalyse_library_entry(
    entry: &Entry,
    seg_kind: SegmenterKind,
    settings: &Settings,
    known_settings: &known::Settings,
    knowledge: &Knowledge,
    inputs_joined: &str,
    cancel: &AtomicBool,
) -> Result<Entry, String> {
    let hist_path = History::path();
    let books_dir = books::dir_in(&hist_path);
    let path = books::stored(&books_dir, &entry.id).unwrap_or_else(|| entry.path.clone());
    if !path.is_file() {
        return Err(format!("Book file missing: {}", path.display()));
    }
    let cache = Cache::open();
    let input = settings.inputs_for(&path, Some(&entry.id));
    let (zh_user_words, _) = hanstat::load_user_dict();
    let known_seg_words = known_settings.segmenter_words();
    let zh = entry.stats.language.lang().is_zh();
    let fold = zh && knowledge.fold;
    let options = AnalysisOptions {
        llm_review: zh && settings.llm_segmentation,
    };

    let mut analysed = profile::analyse_file_ext(
        &path,
        input,
        seg_kind,
        entry.sections.as_deref(),
        &zh_user_words,
        &|lang| user_words_for(lang, known_settings),
        &known_seg_words,
        options,
        cache.as_ref(),
        fold,
        cancel,
    )?;

    let id = analysed.file_id.clone().unwrap_or_else(|| entry.id.clone());
    if let Some(cover_bytes) = &analysed.book.cover {
        let small = history::cover_path(&id);
        if !small.is_file() {
            let _ = history::save_cover(cover_bytes, &small);
        }
        let large = history::large_cover_path(&id);
        if !large.is_file() {
            let _ = history::save_large_cover(cover_bytes, &large);
        }
    }

    let names_set: HashSet<String> = analysed.names.iter().cloned().collect();
    if !knowledge.words.is_empty() {
        analysed.report.anki = Some(BookCoverage::compute(
            knowledge,
            &analysed.report.char_freq,
            &analysed.report.word_freq,
            &names_set,
            settings.skip_hapax,
        ));
    }

    let prof = Profile::from_report(&id, &analysed.report, &analysed.names);
    let _ = prof.save(&profile::path_in(&hist_path, &id));
    let _ = analysed
        .positions
        .save(&profile::positions_path_in(&hist_path, &id), prof.digest());

    let title = analysed
        .report
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| entry.title.clone());
    let sections = analysed
        .report
        .sections
        .iter()
        .map(|s| s.included)
        .collect();

    Ok(Entry {
        id,
        path,
        title,
        analysed: entry.analysed,
        stats: HistoryStats::from_report(&analysed.report),
        sections: Some(sections),
        inputs: inputs_joined.to_owned(),
    })
}

/// Rebuild a book's `Report`, `suggestions`, `Profile`, `Positions`, and `Entry`
/// after toggling section checkboxes or `skip_hapax`.
pub fn rebuild_book_report(
    analysis: &mut FullBookAnalysis,
    settings: &Settings,
    known_settings: &known::Settings,
) -> Entry {
    let lang = analysis.book.lang;
    let zh = lang.is_zh();
    let fold = zh && analysis.knowledge.fold;
    let mut report =
        analyze::build_report(&analysis.book, &analysis.prep, &analysis.included, fold);

    let user_words = user_words_for(lang, known_settings);
    let suggestions = if zh {
        let opts = analyze::discover_options(&report);
        let mut have: HashSet<String> = user_words.iter().cloned().collect();
        have.extend(report.auto_names.iter().cloned());
        discover::discover(
            &analysis.book,
            &analysis.included,
            &report.word_freq,
            &have,
            &opts,
        )
    } else {
        analyzer_suggestions(&report, lang, known_settings)
    };

    let mut all_names_vec: Vec<String> = user_words;
    all_names_vec.extend(report.auto_names.iter().cloned());
    if zh || lang.is_ja() {
        all_names_vec.extend(
            suggestions
                .iter()
                .filter(|c| c.recommended)
                .map(|c| c.word.clone()),
        );
    }
    let names_set: HashSet<String> = all_names_vec.iter().cloned().collect();

    if !analysis.knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute(
            &analysis.knowledge,
            &report.char_freq,
            &report.word_freq,
            &names_set,
            settings.skip_hapax,
        ));
    }

    let hist_path = History::path();
    let prof = Profile::from_report(&analysis.id, &report, &all_names_vec);
    let _ = prof.save(&profile::path_in(&hist_path, &analysis.id));
    let positions = Positions::from_analysis(
        &analysis.book,
        &analysis.prep,
        &analysis.included,
        &report.word_freq,
    );
    let _ = positions.save(
        &profile::positions_path_in(&hist_path, &analysis.id),
        prof.digest(),
    );

    let inputs = lang_inputs_digest(lang, settings, known_settings, &analysis.knowledge).joined();
    let title = report
        .title
        .clone()
        .or_else(|| {
            analysis
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Untitled Book".to_owned());

    let entry = Entry {
        id: analysis.id.clone(),
        path: analysis.path.clone(),
        title,
        analysed: crate::store::now_unix(),
        stats: HistoryStats::from_report(&report),
        sections: Some(analysis.included.clone()),
        inputs,
    };

    analysis.overview = Arc::new(BookOverviewPrecomputed::compute(&analysis.book, &report));
    analysis.report = Arc::new(report);
    analysis.suggestions = Arc::new(suggestions);
    entry
}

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
use hanstat_stats::libstats;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Keep the lock only while taking the same per-language snapshot as Home.
pub fn progress_snapshot(
    language: Lang,
    known: Option<u64>,
    marks: &[(String, Option<i32>, u64)],
    cancelled: &AtomicBool,
) -> Option<hanstat_progress::Snapshot> {
    let now = crate::store::now_unix();
    let (summary, settings) = rs::with(|st| {
        let day = rs::day_of(now, &st.settings);
        (st.summary_for(day, Some(language)), st.settings.clone())
    });
    progress_from_summary(summary, &settings, known, marks, now, language, cancelled)
}

fn progress_from_summary(
    summary: rs::Summary,
    settings: &rs::TrackerSettings,
    known: Option<u64>,
    marks: &[(String, Option<i32>, u64)],
    now: u64,
    language: Lang,
    cancelled: &AtomicBool,
) -> Option<hanstat_progress::Snapshot> {
    use hanstat_progress::{Reading, Snapshot};
    let mut snapshot = Snapshot {
        language,
        today: summary.today,
        as_of_ms: now.saturating_mul(1000),
        listening: summary.goal_listening,
        known,
        finished: Default::default(),
        readings: vec![],
    };
    for (id, end, marked) in marks {
        if (end.is_some() || *marked != 0)
            && end.unwrap_or_else(|| rs::day_of(*marked, settings)) <= summary.today
        {
            snapshot.finished.insert(id.clone());
        }
    }
    for (id, book) in summary.books {
        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        if book.finished.is_some() {
            snapshot.finished.insert(id.clone());
        }
        for (day, d) in book.days {
            snapshot.readings.push(Reading {
                day,
                book: id.clone(),
                title: book.title.clone(),
                read_ms: (d.read_secs * 1000.).round() as u64,
                listen_ms: (d.listen_secs * 1000.).round() as u64,
            });
        }
    }
    Some(snapshot)
}

#[cfg(test)]
#[test]
fn progress_matches_home() {
    use hanstat_progress::{ProgressScope, Snapshot};
    let f: Snapshot =
        serde_json::from_str(include_str!("../../crates/progress/src/fixture.json")).unwrap();
    let mut stats = rs::ReadingStats::default();
    stats.settings.goal_listening = f.listening;
    for r in &f.readings {
        let b = stats.books.entry(r.book.clone()).or_default();
        b.title = r.title.clone();
        b.days.insert(
            r.day,
            rs::Day {
                read_secs: r.read_ms as f64 / 1000.,
                listen_secs: r.listen_ms as f64 / 1000.,
                ..Default::default()
            },
        );
    }
    stats.books.get_mut("book").unwrap().finished = Some(1);
    let home = stats.summary_for(f.today, Some(f.language));
    let expected = home.goal_day(&home.totals).read_secs;
    let data = progress_from_summary(
        home,
        &stats.settings,
        f.known,
        &[],
        f.as_of_ms / 1000,
        f.language,
        &AtomicBool::new(false),
    )
    .unwrap();
    let actual = data.overview(&ProgressScope::default()).unwrap();
    assert_eq!(actual.lifetime.ms, (expected * 1000.) as u64);
    assert_eq!(
        actual.today,
        f.overview(&ProgressScope::default()).unwrap().today
    );
    assert_eq!(actual.finished, 1);
}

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
    /// Characters needed for 80%, 90%, 95%, 98% of running characters.
    pub chars_cover_at: [usize; 4],
    /// Distinct words needed for 80%, 90%, 95%, 98% of running words.
    pub cover_at: [usize; 4],
    pub known_running_pct: f64,
    pub known_unique_words: usize,
    pub book_known_now: HashMap<String, f64>,
    pub style_scores: HashMap<String, f32>,
    pub style_offsets: HashMap<String, f64>,
    pub coverage_curve: Vec<(f32, f32)>,
    pub spread_bars: Vec<(String, u64)>,
    /// `(word, book_count, total_occurrences, levels)` of top unknown words
    /// across the library; levels as "HSK 3", "TOCFL Level 1".
    pub widespread_unknown: Vec<(String, usize, u64, Vec<String>)>,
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
    /// As the book spells them, with their counts in it.
    pub study_words: Vec<(String, u32)>,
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
    /// `(pct, words_needed)` for `[80, 90, 95, 98, 99]` (top book words).
    pub milestones: [(u32, u64); 5],
    /// `(pct, unknown_words_needed)` for `[80, 90, 95, 98, 99]` beyond currently known words.
    pub unknown_milestones: Option<[(u32, u64); 5]>,
    /// Unique word counts by character length: `[1, 2, 3, 4, 5+]`.
    pub word_length_unique: [u64; 5],
    pub section_char_counts: Vec<usize>,
    /// Japanese: running words by JLPT level, `[not listed, N5, N4, N3, N2, N1]`.
    pub jlpt: Option<[u64; 6]>,
    /// Japanese: running words not in the JLPT lists, bucketed by Jiten Novel
    /// frequency (`≈ by frequency`): `[beyond N1 / unranked, ≈ N5, ≈ N4, ≈ N3, ≈ N2, ≈ N1]`.
    pub jlpt_approx: Option<[u64; 6]>,
    /// Japanese: running kanji by grade, `[school 1–6, other jōyō, jinmeiyō,
    /// other]` (KANJIDIC2).
    pub kanji_grades: Option<[u64; 4]>,
    /// English/German/French: running words by CEFR frequency band,
    /// `[beyond C2 / unranked, A1, A2, B1, B2, C1, C2]`.
    pub cefr: Option<[u64; 7]>,
    /// English/German/French: fast readability summary (Flesch–Kincaid / Amstad / Kandel–Moles + LIX).
    pub readability: Option<hanstat_analysis::european::ReadabilityMetrics>,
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

        let mut word_length_unique = [0u64; 5];
        for (i, (w, c)) in report.word_freq.iter().enumerate() {
            word_length_unique[report.lang.word_length_group(w)] += 1;
            acc += *c as u64;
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

        let unknown_milestones = report.anki.as_ref().map(|cov| {
            let mut known_occ = 0u64;
            let mut unknown_counts: Vec<u64> = Vec::new();
            for ((_, count), &st) in report.word_freq.iter().zip(&cov.word_status) {
                let c = *count as u64;
                if matches!(
                    st,
                    hanstat::anki::Status::Mature
                        | hanstat::anki::Status::Young
                        | hanstat::anki::Status::Listed
                ) {
                    known_occ += c;
                } else {
                    unknown_counts.push(c);
                }
            }
            unknown_counts.sort_unstable_by(|a, b| b.cmp(a));
            let mut out = [(80u32, 0u64), (90, 0), (95, 0), (98, 0), (99, 0)];
            for (idx, (&pct, &goal)) in targets.iter().zip(&target_counts).enumerate() {
                if known_occ >= goal {
                    out[idx] = (pct, 0);
                    continue;
                }
                let mut cur = known_occ;
                let mut needed = 0u64;
                for &c in &unknown_counts {
                    cur += c;
                    needed += 1;
                    if cur >= goal {
                        break;
                    }
                }
                out[idx] = (pct, needed);
            }
            out
        });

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

        let section_char_counts = report.sections.iter().map(|sec| sec.han as usize).collect();

        let ja = report.lang.is_ja();
        let (jlpt, jlpt_approx) = if ja {
            let mut exact = [0u64; 6];
            let mut approx = [0u64; 6];
            for (w, n) in &report.word_freq {
                if let Some(level) = hanstat::japanese::curriculum_level(w) {
                    exact[usize::from(level).min(5)] += *n as u64;
                } else {
                    exact[0] += *n as u64;
                    let band = hanstat::japanese::jiten_rank_for_headword(w)
                        .and_then(hanstat::japanese::frequency_band)
                        .map_or(0, usize::from);
                    approx[band.min(5)] += *n as u64;
                }
            }
            (Some(exact), Some(approx))
        } else {
            (None, None)
        };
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

        let lang = report.lang;
        let cefr = hanstat_reading_core::vocab::Curriculum::for_european(lang).map(|curr| {
            let mut counts = [0u64; 7];
            for (w, n) in &report.word_freq {
                let band = hanstat_reading_core::vocab::word_level(curr, w)
                    .map_or(0, |l| usize::from(l).min(6));
                counts[band] += *n as u64;
            }
            counts
        });
        let readability = lang
            .is_latin()
            .then(|| hanstat_analysis::european::book_readability(book))
            .filter(|r| r.words > 0);

        Self {
            curve_pts,
            status_counts,
            milestones,
            unknown_milestones,
            word_length_unique,
            section_char_counts,
            jlpt,
            jlpt_approx,
            kanji_grades,
            cefr,
            readability,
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
    /// What counted the words, here or (`synced`) on another device.
    pub analyzer: hanstat_reading_core::analysis_quality::AnalyzerKind,
    pub synced: bool,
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

    /// For one book: another device's analysis is an input when it is used.
    pub fn for_book(
        &self,
        id: &str,
        lang: Lang,
        segmenter: SegmenterKind,
        settings: &Settings,
    ) -> InputsDigest {
        let mut digest = self.clone();
        let book_seg = settings.book_segmenter_override(id);
        let segmenter = book_seg.unwrap_or(segmenter);
        if let Some(ov) = book_seg {
            digest.analysis.push_str(&format!("+seg:{ov:?}"));
        }
        // The path is only asked for when the id is missing.
        let encoding = settings
            .inputs_for(std::path::Path::new(""), Some(id))
            .encoding;
        let choice = local_choice(lang, segmenter, settings, encoding);
        if let Some(meta) = crate::sync_backend::better_synced_analysis(id, choice) {
            digest.analysis.push_str(&format!("+{}", meta.analyzed_at));
        }
        digest
    }
}

fn local_choice(
    lang: Lang,
    segmenter: SegmenterKind,
    settings: &Settings,
    encoding: hanstat::extract::EncodingChoice,
) -> crate::sync_backend::LocalChoice {
    crate::sync_backend::LocalChoice {
        lang,
        segmenter,
        llm_review: settings.llm_segmentation,
        encoding,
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
        l if l.is_latin() => text(&mut h, &segment::model_identity(SegmenterKind::European)),
        _ => {}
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
    let (mut anki_settings, _) = anki::Settings::load();
    let fold = lang.is_zh() && anki_settings.match_across_scripts;

    let mut knowledge = Knowledge::empty(fold);
    let mut anki_words = 0usize;
    let mut source_parts: Vec<String> = Vec::new();

    let mut local_anki_loaded = false;
    let mut local_tier = None;
    if anki_settings.enabled
        && let Some(col_path) = &anki_settings.collection
        && col_path.is_file()
        && let Ok(col) = Collection::open(col_path)
    {
        col.sort_sources(&mut anki_settings);
        let seg_words = user_words_for(lang, known_settings);
        let seg_kind = if lang.is_ko() {
            SegmenterKind::Kiwi
        } else if lang.is_ja() {
            SegmenterKind::Sudachi
        } else if lang.is_latin() {
            SegmenterKind::European
        } else if segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached()) {
            SegmenterKind::Ltp
        } else {
            SegmenterKind::Jieba
        };
        let seg = SegConfig::for_lang(seg_kind, lang, &seg_words);
        if let Ok(ak) = col.knowledge(&anki_settings, &seg) {
            let local_analyzer = crate::sync_backend::desktop_anki_analyzer(lang);
            crate::sync_backend::record_local_anki_knowledge(lang, &ak, local_analyzer);
            anki_words = ak.words.values().filter(|s| s.is_known()).count();
            knowledge = ak;
            local_anki_loaded = true;
            if anki_settings.sources.is_none() || anki_settings.source(lang).is_some() {
                source_parts.push("Anki".to_owned());
            }
            if !knowledge.words.is_empty() {
                local_tier = Some(local_analyzer.quality_tier());
            }
        }
    }

    if !cfg!(test) && local_anki_loaded {
        // Record Anki-only knowledge into Progress BEFORE merging synced/Review
        // words so synced or Review cards are never misattributed to `"anki:<hash>"`.
        hanstat::progress_history::knowledge(known_settings, lang, &knowledge, &anki_settings);
    }

    // Anki words of another device, for a language without any here or read
    // there with a better analyzer (Kiwi against word matching).
    if anki_settings.enabled
        && let Some(synced) = crate::sync_backend::synced_anki_for_lang(lang, local_tier)
    {
        crate::sync_backend::merge_synced_into_knowledge(&mut knowledge, &synced);
        anki_words = knowledge.words.values().filter(|s| s.is_known()).count();
        if anki_words > 0 {
            let label = if synced.source_name.trim().is_empty() {
                "Anki (synced)".to_owned()
            } else {
                format!("Anki (synced from {})", synced.source_name.trim())
            };
            source_parts.push(label);
        }
    }

    if !cfg!(test) && !local_anki_loaded {
        let empty_anki = Knowledge::empty(fold);
        hanstat::progress_history::knowledge(known_settings, lang, &empty_anki, &anki_settings);
    }

    // Second source: 夜读 Review cards (only read when Review is enabled and
    // review.db already exists; off means absent).
    if !cfg!(test) {
        let app_settings = Settings::load();
        if app_settings.review {
            let cards_path =
                hanstat_review::desk::Places::within(&hanstat::models::app_dir()).cards;
            if cards_path.is_file()
                && let Ok(db) = hanstat_review::Store::reader(&cards_path)
                && let Ok(decks) = hanstat_review::rules::Decks::read(&db)
                && let Ok(words) = hanstat_review::known::known_words(
                    &db,
                    &decks,
                    anki_settings.mature_by_stability,
                    f64::from(anki_settings.mature_stability_days),
                    anki_settings.include_suspended,
                )
            {
                let before = knowledge.words.values().filter(|s| s.is_known()).count();
                hanstat_review::known::merge_into(&mut knowledge.table, lang, &words);
                let after = knowledge.words.values().filter(|s| s.is_known()).count();
                if words.iter().any(|w| w.lang == Some(lang)) {
                    anki_words = anki_words.max(after).max(before);
                    source_parts.push("夜读 Review".to_owned());
                }
            }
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

/// Everything the Progress sections need from the Library, taken on the UI
/// thread. The files are read by [`progress_shelf`] on a worker.
pub struct ShelfInput {
    pub lang: Lang,
    pub entries: Vec<Entry>,
    pub settings: Settings,
    /// Only copied when `knowledge` has to be worked out from it: it holds
    /// every word of every book read.
    pub known: Option<known::Settings>,
    /// The books marked read: the day they were finished, and of the mark.
    pub read: HashMap<String, (Option<i32>, u64)>,
    pub columns: hanstat::library_columns::Columns,
    pub knowledge: Option<Arc<Knowledge>>,
}
/// Books read at once. A large Library is never in memory as a whole.
const SHELF_CHUNK: usize = 4;
pub fn progress_shelf(input: ShelfInput) -> hanstat_progress::history::shelf::Shelf {
    use hanstat::library_columns::FieldType;
    use hanstat_progress::history::shelf::{Authors, Edition, Shelf, Unsaid};
    let ShelfInput {
        lang,
        entries,
        settings,
        known,
        read,
        columns,
        knowledge,
    } = input;
    let knowledge =
        knowledge.unwrap_or_else(|| load_combined_knowledge(&known.unwrap_or_default(), lang).0);
    let history = History::path();
    let books = hanstat::books::dir_in(&history);
    let (styles, _) = style::Store::load();
    let styles = styles.current_for(lang);
    let (finished, begun, day) = rs::with(|s| {
        let begun = s
            .books
            .iter()
            .filter_map(|(id, b)| Some((id.clone(), b.first_read?)))
            .collect::<HashMap<_, _>>();
        let days = s
            .books
            .iter()
            .filter_map(|(id, b)| Some((id.clone(), rs::day_of(b.finished?, &s.settings))))
            .collect::<HashMap<_, _>>();
        let settings = s.settings.clone();
        (days, begun, move |t: u64| rs::day_of(t, &settings))
    });
    let mut authors = Authors::open(&hanstat::models::app_dir().join("progress-books.json"));
    let mut shelf = Shelf::in_folder(&hanstat::models::cache_dir());
    let mut loaded = std::collections::VecDeque::new();
    for (i, entry) in entries.iter().enumerate() {
        if i % SHELF_CHUNK == 0 {
            use rayon::prelude::*;
            loaded = entries[i..entries.len().min(i + SHELF_CHUNK)]
                .par_iter()
                .map(|e| {
                    let prof = Profile::load(&profile::path_in(&history, &e.id))?;
                    let pos = Positions::load(
                        &profile::positions_path_in(&history, &e.id),
                        prof.digest(),
                        prof.words.len(),
                    );
                    Some((prof, pos))
                })
                .collect::<Vec<_>>()
                .into();
            // What was read from the files so far outlives a closed app.
            if i % (SHELF_CHUNK * 8) == 0 {
                authors.save()
            }
        }
        let book = loaded.pop_front().flatten();
        let file = books::stored(&books, &entry.id).unwrap_or_else(|| entry.path.clone());
        let chosen = settings.book_series.get(&entry.id);
        let author = settings.book_authors.get(&entry.id);
        let mark = read
            .get(&entry.id)
            .and_then(|m| m.0.or_else(|| (m.1 > 0).then(|| day(m.1))));
        let mut info = Edition {
            id: entry.id.clone(),
            title: entry.title.clone(),
            author: author.map(|a| a.author.clone()).unwrap_or_default(),
            series: chosen.and_then(|s| s.series.clone()).unwrap_or_default(),
            volume: chosen.and_then(|s| s.series_index_tenths).map(|n| n as i32),
            collections: columns
                .fields
                .iter()
                .filter(|f| f.ty == FieldType::Text)
                .filter_map(|f| {
                    let v = columns.values.get(&entry.id)?.get(&f.id)?;
                    match v {
                        hanstat::library_columns::Value::Text(s) => {
                            Some(format!("{} · {s}", f.name))
                        }
                        _ => None,
                    }
                })
                .collect(),
            finished: finished
                .get(&entry.id)
                .copied()
                .into_iter()
                .chain(mark)
                .min(),
            // Opening a book stores a copy, so its own file is not enough.
            // The cover dates from the import.
            added: [&file, &entry.path, &hanstat::history::cover_path(&entry.id)]
                .into_iter()
                .filter_map(|f| std::fs::metadata(f).and_then(|m| m.created()).ok())
                .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|t| t.as_secs())
                .chain(begun.get(&entry.id).copied())
                .min()
                .map(&day),
            settings: entry.stats.segmenter.clone(),
            style: styles.get(entry.id.as_str()).copied(),
            ..Default::default()
        };
        let unsaid = Unsaid {
            author: author.is_none(),
            series: chosen.is_none_or(|s| s.updated_at == 0),
        };
        authors.fill(&mut info, &file, unsaid);
        let Some((prof, pos)) = book else {
            shelf.missing(info);
            continue;
        };
        shelve(
            &mut shelf,
            info,
            lang,
            &prof,
            pos.as_ref(),
            &knowledge,
            settings.skip_hapax,
        );
    }
    authors.save();
    shelf
}
/// One analysed book, counted by the rules of [`BookCoverage::compute`].
fn shelve(
    shelf: &mut hanstat_progress::history::shelf::Shelf,
    info: hanstat_progress::history::shelf::Edition,
    lang: Lang,
    prof: &Profile,
    pos: Option<&Positions>,
    knowledge: &Knowledge,
    skip_hapax: bool,
) {
    use hanstat_progress::history::shelf::Places;
    let fold = lang.is_zh() && knowledge.fold;
    let sections = pos
        .iter()
        .flat_map(|p| p.sections.iter().map(|s| (s.start, s.words)))
        .collect::<Vec<_>>();
    let names = anki::Names::new(prof.names.iter().map(String::as_str), fold);
    shelf.add(
        info,
        lang,
        fold,
        skip_hapax,
        &prof.words,
        pos.map(|p| Places {
            sections: &sections,
            hits: &p.words,
        }),
        |w| {
            (
                knowledge.word(&anki::fold(w, fold)).is_known(),
                names.marks(w),
            )
        },
    );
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
        // Shared with Android (`hanstat_stats::libstats`); what is a
        // name or known is the desktop's own (profile names, `knowledge`).
        let counted: fn(char) -> bool = match lang {
            Lang::Ko => hanstat::korean::is_syllable,
            Lang::Ja => hanstat::japanese::is_counted_char,
            Lang::Zh => hanstat::chars::is_han,
            l if l.is_latin() => char::is_alphabetic,
            _ => hanstat::chars::is_han,
        };
        let mut collector = libstats::Collector::new(lang, counted, fold);
        for (entry, prof) in &loaded_profiles {
            // The book's names, by the shared rule (as BookCoverage::compute).
            let names = anki::Names::new(prof.names.iter().map(String::as_str), fold);
            let ko_fallback = lang.is_ko()
                && hanstat_reading_core::analysis_quality::AnalyzerKind::from_label(
                    &prof.segmenter,
                    lang,
                )
                .is_fallback();
            let words = prof
                .words
                .iter()
                .filter(|(_, n)| !(skip_hapax && *n <= 1))
                .map(|(w, n)| {
                    let key = anki::fold(w, fold);
                    let known = if ko_fallback {
                        knowledge.table.word_form(&key).is_known()
                    } else {
                        knowledge.word(&key).is_known()
                    };
                    libstats::Word {
                        key,
                        shown: w,
                        count: *n,
                        name: names.marks(w),
                        known,
                    }
                });
            if let Some(pct) = collector.add_book(words) {
                stats.book_known_now.insert(entry.id.clone(), pct);
            }
        }
        let lib = collector.finish(100, |c| knowledge.char(c).is_known());

        stats.unique_words = lib.vocab;
        stats.unique_chars = lib.chars.unique;
        stats.total_chars = lib.chars.total;
        stats.chars_cover_at = lib.chars.cover_at;
        stats.known_chars = lib.chars.known;
        stats.known_running_pct = lib.known_running;
        stats.known_unique_words = lib.known_words;
        stats.only_one_book = lib.spread.first().copied().unwrap_or(0);
        stats.in_every_book = lib.spread.last().copied().unwrap_or(0);
        stats.cover_at = lib.cover_at;
        let vocab = lib.vocab.max(1) as f32;
        stats.coverage_curve = std::iter::once((0.0, 0.0))
            .chain(
                lib.curve
                    .iter()
                    .map(|&(n, pct)| (n as f32 / vocab, pct as f32 / 100.0)),
            )
            .collect();
        stats.spread_bars = libstats::spread_buckets(&lib.spread)
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(label, n)| {
                let s = if label == "1" { "" } else { "s" };
                (format!("{label} book{s}"), n as u64)
            })
            .collect();
        stats.widespread_unknown = lib
            .widespread
            .into_iter()
            .map(|w| (w.word, w.books, w.count, w.levels))
            .collect();
    }

    // 2. Real Reading Path optimizer (`hanstat::plan`)
    let mut plan_books_input: Vec<(String, Profile, Option<profile::Positions>)> = Vec::new();
    let mut plan_id_title: Vec<(String, String)> = Vec::new();
    let mut read_meetings: Vec<Vec<(String, u32)>> = Vec::new();
    let mut seen_read_ids: HashSet<String> = HashSet::new();
    let mut entry_by_id: HashMap<String, Entry> = HashMap::new();
    for (entry, prof) in loaded_profiles {
        if marked_read.contains(&entry.id) {
            seen_read_ids.insert(entry.id.clone());
            if known_settings
                .read_book(&entry.id)
                .is_none_or(|rb| !rb.no_words)
            {
                read_meetings.push(prof.words);
            }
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
    // Also include read books in `lang` whose frozen profiles were kept after
    // removal from the Library, so their word meetings still count on the path.
    for rb in &known_settings.read {
        if rb.lang() != lang || rb.no_words || seen_read_ids.contains(&rb.id) {
            continue;
        }
        if let Some(prof) = crate::store::load_or_freeze_read_profile(&hist_path, &rb.id) {
            read_meetings.push(prof.words);
        }
    }

    let mut computed_plan = ComputedPlan {
        lang,
        learn_while_reading: matches!(plan_settings.mode, PlanMode::Read),
        ..Default::default()
    };

    if !plan_books_input.is_empty() {
        let mut lib = PlanLibrary::build_with(fold, skip_hapax, plan_books_input);
        if !settings.book_series.is_empty() {
            let mut custom_series = lib.series_with(|id| {
                settings.book_series.get(id).and_then(|ov| {
                    let name = ov.series.as_deref()?.trim();
                    if name.is_empty() {
                        return None;
                    }
                    Some(hanstat_reading_core::series::Meta {
                        name: name.to_owned(),
                        index: ov.series_index_tenths.map_or(1.0, |t| f64::from(t) / 10.0),
                    })
                })
            });
            for (b, slot) in lib.books.iter().zip(custom_series.iter_mut()) {
                if let Some(ov) = settings.book_series.get(&b.id)
                    && ov.series.is_none()
                    && ov.updated_at > 0
                {
                    *slot = None;
                }
            }
            lib.set_series(custom_series);
        }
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
        let width = plan::width_for(&lib, &indices, plan::SEARCH_BUDGET);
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
                    let study_words = lib.study_list(s.book, &s.study);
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
    hanstat::study_list::user_words(lang, known_settings)
}

/// The book's unknown words as a study list TSV, and how many there are.
/// `library`: the Library's books in the same language. Slow: call off the UI
/// thread.
pub fn study_list_tsv(
    a: &FullBookAnalysis,
    library: &[String],
    known_settings: &known::Settings,
) -> (String, usize) {
    let lang = a.report.lang;
    let words: Vec<(String, u32)> = a
        .report
        .word_freq
        .iter()
        .filter(|(w, _)| !a.knowledge.word(w).is_known())
        .cloned()
        .collect();
    let user = user_words_for(lang, known_settings);
    let text = hanstat::study_list::Sources::load(lang, library).tsv(
        &a.book,
        &a.prep,
        &a.included,
        &user,
        &words,
    );
    (text, words.len())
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
    let seg_kind = settings.segmenter_for(&id, seg_kind);
    let input = settings.inputs_for(&stored_path, Some(&id));
    let book = Arc::new(InputOptions::load(input, &stored_path, cache.as_ref())?);
    let lang = book.lang;
    let zh = lang.is_zh();

    if let Some(cover) = &book.cover {
        hanstat::covers::keep_own(&id, cover);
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
    // Models are never downloaded automatically; missing LTP/Kiwi/Sudachi fall
    // back cleanly inside `analyze_book_with_variant_ext`, and LLM review runs
    // only when its models are already cached.
    let options = AnalysisOptions {
        llm_review: zh && settings.llm_segmentation && hanstat::seg_llm::models_ready(),
    };

    let cancel = AtomicBool::new(false);
    let mut prep = analyze::analyze_book_with_variant_ext(
        &book,
        seg_kind,
        variant,
        &user_words,
        &known_seg_words,
        options,
        cache.as_ref(),
        &|_, _| {},
        &cancel,
    )?;
    let choice = local_choice(lang, seg_kind, settings, input.encoding);
    let synced = crate::sync_backend::use_better_analysis(&id, choice, &book, &mut prep);
    let prep = Arc::new(prep);

    let included: Vec<bool> = match saved_sections {
        Some(inc) if inc.len() == book.sections.len() => inc,
        _ => crate::sync_backend::synced_sections(&id, &stored_path, input, Some(&book.sections))
            .unwrap_or_else(|| book.sections.iter().map(|s| s.default_included()).collect()),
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

    let mut all_names_vec: Vec<String> = user_words.clone();
    all_names_vec.extend(report.auto_names.iter().cloned());
    if zh || lang.is_ja() || lang.is_ko() {
        all_names_vec.extend(
            suggestions
                .iter()
                .filter(|c| c.recommended)
                .map(|c| c.word.clone()),
        );
    }
    let names_set: HashSet<String> = all_names_vec.iter().cloned().collect();

    let analyzer = synced.unwrap_or_else(|| analyzer_here(lang, &prep));
    if !knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute_with_fallback(
            &knowledge,
            &report.char_freq,
            &report.word_freq,
            &names_set,
            settings.skip_hapax,
            lang.is_ko() && analyzer.is_fallback(),
        ));
    }

    // Persist Profile, Positions, and portable SyncedBookAnalysis.
    let mut prof = Profile::from_report(&id, &report, &all_names_vec);
    prof.segmenter = analyzer.label().to_owned();
    let _ = prof.save(&profile::path_in(&hist_path, &id));
    let positions = Positions::from_analysis(&book, &prep, &included, &report.word_freq);
    let _ = positions.save(&profile::positions_path_in(&hist_path, &id), prof.digest());
    if synced.is_none() {
        crate::sync_backend::save_from_prepared(
            &id,
            &book,
            &prep,
            &report,
            &all_names_vec,
            &user_words,
            input.encoding,
        );
    }

    let inputs = lang_inputs_digest(lang, settings, known_settings, &knowledge)
        .for_book(&id, lang, seg_kind, settings)
        .joined();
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
            analyzer,
            synced: synced.is_some(),
        },
        entry,
    ))
}

/// The analyzer behind `prep`, counted on this computer.
fn analyzer_here(
    lang: Lang,
    prep: &analyze::Prepared,
) -> hanstat_reading_core::analysis_quality::AnalyzerKind {
    let reviewed = hanstat::seg_llm::was_reviewed(prep.llm_note.as_deref());
    crate::sync_backend::desktop_local_analyzer(lang, prep.segmenter_kind, reviewed).0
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
    let lang = entry.stats.language.lang();
    let ko_fallback = lang.is_ko()
        && hanstat_reading_core::analysis_quality::AnalyzerKind::from_label(&prof.segmenter, lang)
            .is_fallback();
    updated.stats.known = (!knowledge.words.is_empty()).then(|| {
        let cov = BookCoverage::compute_with_fallback(
            knowledge,
            chars,
            &prof.words,
            &names,
            settings.skip_hapax,
            ko_fallback,
        );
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
    let seg_kind = settings.segmenter_for(&entry.id, seg_kind);
    let input = settings.inputs_for(&path, Some(&entry.id));
    let (zh_user_words, _) = hanstat::load_user_dict();
    let known_seg_words = known_settings.segmenter_words();
    let entry_lang = entry.stats.language.lang();
    let zh = entry_lang.is_zh();
    let synced = std::cell::Cell::new(None);
    let fold = zh && knowledge.fold;
    let options = AnalysisOptions {
        llm_review: zh && settings.llm_segmentation,
    };

    let sections = entry
        .sections
        .clone()
        .or_else(|| crate::sync_backend::synced_sections(&entry.id, &path, input, None));
    let mut analysed = profile::analyse_file_ext(
        &path,
        input,
        seg_kind,
        sections.as_deref(),
        &zh_user_words,
        &|lang| user_words_for(lang, known_settings),
        &known_seg_words,
        options,
        cache.as_ref(),
        fold,
        &|book, prep| {
            let choice = local_choice(book.lang, seg_kind, settings, input.encoding);
            let id = &entry.id;
            synced.set(crate::sync_backend::use_better_analysis(
                id, choice, book, prep,
            ));
        },
        cancel,
    )?;
    let synced = synced.get();

    let id = analysed.file_id.clone().unwrap_or_else(|| entry.id.clone());
    if let Some(cover) = &analysed.book.cover {
        hanstat::covers::keep_own(&id, cover);
    }

    let actual_kind = synced.unwrap_or_else(|| analyzer_here(analysed.book.lang, &analysed.prep));
    let names_set: HashSet<String> = analysed.names.iter().cloned().collect();
    if !knowledge.words.is_empty() {
        analysed.report.anki = Some(BookCoverage::compute_with_fallback(
            knowledge,
            &analysed.report.char_freq,
            &analysed.report.word_freq,
            &names_set,
            settings.skip_hapax,
            analysed.book.lang.is_ko() && actual_kind.is_fallback(),
        ));
    }

    let mut prof = Profile::from_report(&id, &analysed.report, &analysed.names);
    prof.segmenter = actual_kind.label().to_owned();
    let _ = prof.save(&profile::path_in(&hist_path, &id));
    let _ = analysed
        .positions
        .save(&profile::positions_path_in(&hist_path, &id), prof.digest());
    if synced.is_none() {
        let user = if analysed.book.lang.is_zh() {
            zh_user_words
        } else {
            user_words_for(analysed.book.lang, known_settings)
        };
        crate::sync_backend::save_from_prepared(
            &id,
            &analysed.book,
            &analysed.prep,
            &analysed.report,
            &analysed.names,
            &user,
            input.encoding,
        );
    }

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
    segmenter: SegmenterKind,
    settings: &Settings,
    known_settings: &known::Settings,
) -> Entry {
    let segmenter = settings.segmenter_for(&analysis.id, segmenter);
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

    let mut all_names_vec: Vec<String> = user_words.clone();
    all_names_vec.extend(report.auto_names.iter().cloned());
    if zh || lang.is_ja() || lang.is_ko() {
        all_names_vec.extend(
            suggestions
                .iter()
                .filter(|c| c.recommended)
                .map(|c| c.word.clone()),
        );
    }
    let names_set: HashSet<String> = all_names_vec.iter().cloned().collect();

    let actual_kind = analysis.analyzer;
    if !analysis.knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute_with_fallback(
            &analysis.knowledge,
            &report.char_freq,
            &report.word_freq,
            &names_set,
            settings.skip_hapax,
            lang.is_ko() && actual_kind.is_fallback(),
        ));
    }

    let hist_path = History::path();
    let mut prof = Profile::from_report(&analysis.id, &report, &all_names_vec);
    prof.segmenter = actual_kind.label().to_owned();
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
    let encoding = settings
        .inputs_for(&analysis.path, Some(&analysis.id))
        .encoding;
    if !analysis.synced {
        crate::sync_backend::save_from_prepared(
            &analysis.id,
            &analysis.book,
            &analysis.prep,
            &report,
            &all_names_vec,
            &user_words,
            encoding,
        );
    }

    let inputs = lang_inputs_digest(lang, settings, known_settings, &analysis.knowledge)
        .for_book(&analysis.id, lang, segmenter, settings)
        .joined();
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

#[cfg(test)]
mod progress_shelf_tests {
    use super::*;
    use hanstat_progress::history::shelf::{Edition, Shelf};
    /// The Progress sections and Book Overview must show one number.
    #[test]
    fn progress_shelf_equals_book_overview() {
        let words = [
            ("閱讀", 50),
            ("朋友", 30),
            ("顾飞", 10),
            ("顾飞说", 5),
            ("滑板", 5),
            ("茶", 1),
            ("你", 1),
        ]
        .map(|(w, n): (&str, u32)| (w.to_owned(), n));
        for fold in [false, true] {
            for skip in [false, true] {
                for known in [vec!["阅读", "你"], vec!["閱讀", "顾飞", "茶"], vec![]] {
                    let mut k = Knowledge::empty(fold);
                    for w in &known {
                        k.add(w, anki::Status::Mature)
                    }
                    let prof = Profile {
                        words: words.to_vec(),
                        names: vec!["顾飞".into()],
                        format: 0,
                        id: String::new(),
                        variant: String::new(),
                        segmenter: String::new(),
                        chars: None,
                    };
                    let names = prof.names.iter().cloned().collect::<HashSet<_>>();
                    let c = BookCoverage::compute(&k, &[], &prof.words, &names, skip);
                    let mut s = Shelf::default();
                    let info = Edition {
                        id: "a".into(),
                        ..Default::default()
                    };
                    shelve(&mut s, info, Lang::Zh, &prof, None, &k, skip);
                    let r = c.running_words;
                    assert_eq!(
                        s.coverage("a"),
                        Some((r.known as u64, r.total as u64)),
                        "{fold} {skip} {known:?}"
                    );
                }
            }
        }
    }
}

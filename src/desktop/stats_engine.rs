#![allow(dead_code)]
//! Real background statistics, Reading Path optimizer (`hanstat::plan`),
//! Knowledge loader (`hanstat::anki` + `hanstat::known`), Writing Style store
//! (`hanstat::style`), and full Book Analysis pipeline (`hanstat::analyze`).

use hanstat::analyze::{self, Prepared, Report};
use hanstat::anki::{self, BookCoverage, Collection, Knowledge, SegConfig};
use hanstat::cache::Cache;
use hanstat::discover::{self, Candidate};
use hanstat::extract::{Book, InputOptions};
use hanstat::history::{Entry, History};
use hanstat::known;
use hanstat::plan::{self, Library as PlanLibrary, Mode as PlanMode, Params as PlanParams};
use hanstat::profile::{self, Profile};
use hanstat::reading_stats as rs;
use hanstat::segment::SegmenterKind;
use hanstat::settings::Settings;
use hanstat::style;
use std::collections::{HashMap, HashSet};
use std::path::Path;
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
    pub korean: bool,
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
    pub korean: bool,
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

/// Full real analysis bundle for a single book (`Book` view).
#[derive(Clone)]
pub struct FullBookAnalysis {
    pub id: String,
    pub book: Arc<Book>,
    pub prep: Arc<Prepared>,
    pub included: Vec<bool>,
    pub report: Report,
    pub style_score: Option<f32>,
    pub suggestions: Vec<Candidate>,
    pub knowledge: Arc<Knowledge>,
}

/// Build combined `Knowledge` from Anki (if enabled) + `known.json`.
pub fn load_combined_knowledge(
    known_settings: &known::Settings,
    korean: bool,
) -> (Arc<Knowledge>, KnowledgeSummary) {
    let (anki_settings, _) = anki::Settings::load();
    let fold = !korean && anki_settings.match_across_scripts;

    let mut knowledge = Knowledge::empty(fold);
    let mut anki_words = 0usize;
    let mut source_parts: Vec<String> = Vec::new();

    if anki_settings.enabled
        && anki_settings.has_selection()
        && let Some(col_path) = &anki_settings.collection
        && col_path.is_file()
        && let Ok(col) = Collection::open(col_path)
    {
        let (user_words, _) = hanstat::load_user_dict();
        let seg = SegConfig::new(SegmenterKind::Jieba, None, &user_words);
        if let Ok(ak) = col.knowledge(&anki_settings, &seg) {
            anki_words = ak.words.values().filter(|s| s.is_known()).count();
            knowledge = ak;
            source_parts.push("Anki".to_owned());
        }
    }

    if korean {
        if let Some(ko_k) = known_settings.korean_knowledge(Some(&knowledge)) {
            knowledge = ko_k;
            source_parts.push("Korean vocab".to_owned());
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
        manual_count: if korean {
            known_settings.korean.marked.len()
        } else {
            known_settings.marked.len()
        },
        lists_count: if korean {
            known_settings.korean.lists.len()
        } else {
            known_settings.lists.len()
        },
        read_books_count: known_settings.read.len(),
        lookups_count: rs::lookups(korean).len(),
    };

    (Arc::new(knowledge), summary)
}

/// Compute real Library Vocabulary Statistics and Reading Path from saved `Profile` files.
pub fn compute_library_stats_and_plan(
    entries: Vec<Entry>,
    korean: bool,
    settings: Settings,
    known_settings: known::Settings,
    left_out: HashSet<String>,
    marked_read: HashSet<String>,
    plan_settings: plan::Settings,
) -> (LibraryVocabStats, ComputedPlan) {
    let (knowledge, knowledge_summary) = load_combined_knowledge(&known_settings, korean);
    let fold = !korean && knowledge.fold;
    let skip_hapax = settings.skip_hapax;

    let (style_store, _) = style::Store::load();
    let mut style_scores: HashMap<String, f32> = HashMap::new();
    let mut style_offsets: HashMap<String, f64> = HashMap::new();
    if settings.writing_style {
        for (id, score) in style_store.current_for(korean) {
            style_scores.insert(id.to_owned(), score);
            if !korean {
                let offset = style::target_offset(score, settings.style_weight);
                style_offsets.insert(id.to_owned(), offset);
            }
        }
    }

    let hist_path = History::path();
    let mut loaded_profiles: Vec<(Entry, Profile)> = Vec::new();
    for entry in &entries {
        let p_path = profile::path_in(&hist_path, &entry.id);
        if let Some(prof) = Profile::load(&p_path) {
            loaded_profiles.push((entry.clone(), prof));
        }
    }

    // 1. Cross-library vocabulary statistics
    let mut stats = LibraryVocabStats {
        korean,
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

            for (w, count) in &prof.words {
                let count = *count;
                if skip_hapax && count <= 1 {
                    continue;
                }
                let key = anki::fold(w, fold);
                let c = count as u64;
                book_total += c;
                total_running += c;
                if knowledge.word(&key).is_known() {
                    book_known += c;
                    known_running += c;
                }

                let is_new_in_book = seen_in_book.insert(key.clone());
                let agg = global_words.entry(key).or_insert((0, 0));
                if is_new_in_book {
                    agg.0 += 1;
                }
                agg.1 += c;

                for ch in w.chars() {
                    let keep = if korean {
                        hanstat::korean::is_syllable(ch)
                    } else {
                        hanstat::chars::is_han(ch)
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
        let denom = total_running.max(1) as f64;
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
        let labels = ["1 book", "2 books", "3 books", "4–5", "6–10", "11+"];
        stats.spread_bars = labels
            .iter()
            .zip(buckets)
            .filter(|(_, c)| *c > 0)
            .map(|(&l, c)| (l.to_owned(), c))
            .collect();

        // Top 50 widespread unknown words across the library
        let mut unknown_list: Vec<(String, usize, u64)> = by_freq
            .into_iter()
            .filter(|(w, _, _)| !knowledge.word(w).is_known())
            .map(|(w, bc, occ)| (w.clone(), bc, occ))
            .collect();
        unknown_list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        unknown_list.truncate(50);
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
        korean,
        learn_while_reading: matches!(plan_settings.mode, PlanMode::Read),
        ..Default::default()
    };

    if !plan_books_input.is_empty() {
        let mut lib = PlanLibrary::build_with(fold, skip_hapax, plan_books_input);
        if settings.writing_style && !korean {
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

            // 1. Reading stats progress (`read_chars / han_total`)
            let rw_stats = bs.and_then(|s| {
                let read_chars = s.totals().read_chars;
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

            // 2. Saved reader place (`LeftAt` spine + offset)
            let rw_place = place.and_then(|p| {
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

            let rw = rw_place.into_iter().chain(rw_stats).max()?;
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

        let chosen_path = if let Some(manual_ids) = plan_settings.manual_order(korean) {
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
            let (pv_known, pv_total) = lib.vocabulary_counts(&indices, &known0);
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

    (stats, computed_plan)
}

/// Run the full `hanstat::analyze` pipeline (LTP/Kiwi/Jieba + Anki coverage +
/// Name suggestions) for a single book on a background thread.
pub fn analyze_book_full(
    id: String,
    path: &Path,
    settings: &Settings,
    known_settings: &known::Settings,
) -> Result<FullBookAnalysis, String> {
    let cache = Cache::open();
    let input = settings.book_inputs.get(&id).cloned().unwrap_or_default();
    let book = Arc::new(InputOptions::load(input, path, cache.as_ref())?);
    let korean = book.korean;

    let (knowledge, _) = load_combined_knowledge(known_settings, korean);
    let (user_words, _) = hanstat::load_user_dict();
    let known_seg_words: Vec<String> = known_settings.segmenter_words();

    let kind = if korean {
        SegmenterKind::Kiwi
    } else {
        SegmenterKind::Ltp
    };

    let prep = Arc::new(
        analyze::analyze_book_cached(
            &book,
            kind,
            &user_words,
            &known_seg_words,
            cache.as_ref(),
            &|_, _| {},
        )
        .or_else(|_| {
            analyze::analyze_book_cached(
                &book,
                SegmenterKind::Jieba,
                &user_words,
                &known_seg_words,
                cache.as_ref(),
                &|_, _| {},
            )
        })?,
    );

    let included: Vec<bool> = book.sections.iter().map(|s| s.default_included()).collect();
    let fold = !korean && knowledge.fold;
    let mut report = analyze::build_report(&book, &prep, &included, fold);

    let names: HashSet<String> = user_words.iter().cloned().collect();
    if !knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute(
            &knowledge,
            &report.char_freq,
            &report.word_freq,
            &names,
            settings.skip_hapax,
        ));
    }

    let suggestions = if !korean {
        let opts = analyze::discover_options(&report);
        let known_set: HashSet<String> = known_settings
            .words(fold)
            .map(str::to_owned)
            .chain(user_words.iter().cloned())
            .collect();
        discover::discover(&book, &included, &report.word_freq, &known_set, &opts)
    } else {
        Vec::new()
    };

    let (style_store, _) = style::Store::load();
    let style_score = style_store.get_for(&id, korean).map(|r| r.score);

    Ok(FullBookAnalysis {
        id,
        book,
        prep,
        included,
        report,
        style_score,
        suggestions,
        knowledge,
    })
}

/// Rebuild a book's `Report` immediately after toggling section checkboxes.
pub fn rebuild_book_report(analysis: &mut FullBookAnalysis, skip_hapax: bool) {
    let fold = !analysis.book.korean && analysis.knowledge.fold;
    let mut report =
        analyze::build_report(&analysis.book, &analysis.prep, &analysis.included, fold);
    let (user_words, _) = hanstat::load_user_dict();
    let names: HashSet<String> = user_words.into_iter().collect();
    if !analysis.knowledge.words.is_empty() {
        report.anki = Some(BookCoverage::compute(
            &analysis.knowledge,
            &report.char_freq,
            &report.word_freq,
            &names,
            skip_hapax,
        ));
    }
    analysis.report = report;
}

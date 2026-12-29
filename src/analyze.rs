//! Book analysis on the desktop: the shared counting of
//! [`hanstat_analysis::analyze`] with the analysis cache, Korean (Kiwi), the
//! optional local-LLM review, and the report the windows show.

pub use hanstat_analysis::analyze::*;

use crate::cache::{Cache, Key};
use crate::chars::{self, NormStats};
use crate::extract::{Book, SectionKind};
use crate::script::{self, Variant};
use crate::segment::{self, SegmenterKind};
use hanstat_reading_core::lang::Lang;
use serde::Serialize;
use std::collections::HashMap;

/// Optional stages of book analysis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnalysisOptions {
    /// Review surviving non-dictionary Han words with the local LLM (Qwen3.5-4B).
    pub llm_review: bool,
}

/// Progress updates for the optional local-LLM review stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LlmProgress {
    /// Cold-starting `llama-server` and loading Qwen3.5-4B.
    Starting,
    /// Pass 1: confirming pre-discovered book names (`done` of `total`).
    ConfirmingNames(usize, usize),
    /// Resuming neural segmentation after Pass 1.
    Segmenting,
    /// Pass 2: reviewing surviving non-dictionary words (`done` of `total`).
    Reviewing(usize, usize),
}

/// Full analysis of every section of the book (included or not) with
/// segmenter `kind`. `known_words` (word lists, marked words) join tokens
/// the model split (see [`Segmenter::with_known`]).
/// `progress(done, total)` is called in paragraphs.
pub fn analyze_book(
    book: &Book,
    kind: SegmenterKind,
    user_words: &[String],
    known_words: &[String],
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Prepared, String> {
    analyze_book_cached(book, kind, user_words, known_words, None, progress)
}

/// [`analyze_book`], reading the counts from `cache` if the same text was
/// analysed before with the same segmenter, model and words by the same
/// analysis code (see [`crate::cache`]), and saving them there otherwise.
/// A hit does not load the model.
pub fn analyze_book_cached(
    book: &Book,
    kind: SegmenterKind,
    user_words: &[String],
    known_words: &[String],
    cache: Option<&Cache>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Prepared, String> {
    let never = std::sync::atomic::AtomicBool::new(false);
    analyze_book_cancellable(book, kind, user_words, known_words, cache, progress, &never)
}

/// [`analyze_book_cached`] that stops, with the error [`CANCELLED`], soon
/// after `cancel` is set (another book was opened meanwhile). Nothing is
/// saved in the cache then.
pub fn analyze_book_cancellable(
    book: &Book,
    kind: SegmenterKind,
    user_words: &[String],
    known_words: &[String],
    cache: Option<&Cache>,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, String> {
    analyze_book_ext(
        book,
        kind,
        user_words,
        known_words,
        AnalysisOptions::default(),
        cache,
        progress,
        None,
        cancel,
    )
}

/// [`analyze_book_cancellable`] with [`AnalysisOptions`] (such as optional
/// local-LLM segmentation review) and an optional LLM progress callback.
#[allow(clippy::too_many_arguments)]
pub fn analyze_book_ext(
    book: &Book,
    kind: SegmenterKind,
    user_words: &[String],
    known_words: &[String],
    options: AnalysisOptions,
    cache: Option<&Cache>,
    progress: &(dyn Fn(usize, usize) + Sync),
    on_llm: Option<&(dyn Fn(LlmProgress) + Sync)>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, String> {
    analyze_book_impl(
        book,
        kind,
        None,
        user_words,
        known_words,
        options,
        cache,
        progress,
        on_llm,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_book_with_variant_ext(
    book: &Book,
    kind: SegmenterKind,
    variant: Variant,
    user_words: &[String],
    known_words: &[String],
    options: AnalysisOptions,
    cache: Option<&Cache>,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, String> {
    analyze_book_impl(
        book,
        kind,
        Some(variant),
        user_words,
        known_words,
        options,
        cache,
        progress,
        None,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn analyze_book_impl(
    book: &Book,
    kind: SegmenterKind,
    variant: Option<Variant>,
    user_words: &[String],
    known_words: &[String],
    options: AnalysisOptions,
    cache: Option<&Cache>,
    progress: &(dyn Fn(usize, usize) + Sync),
    on_llm: Option<&(dyn Fn(LlmProgress) + Sync)>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, String> {
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Relaxed);
    let korean = book.lang.is_ko() || kind.is_korean();
    let japanese = !korean && (book.lang.is_ja() || kind == SegmenterKind::Sudachi);
    let european =
        !korean && !japanese && (book.lang.is_latin() || kind == SegmenterKind::European);

    let variant = if korean || japanese || european {
        Variant::Unknown
    } else {
        variant.unwrap_or_else(|| {
            let (tr, si) = detect_variant(book);
            script::classify(tr, si)
        })
    };
    let llm_review = options.llm_review && !korean && !japanese && !european;
    let words = normalize_words(user_words);
    let known = normalize_words(known_words);
    let resolved = segment::resolve_available(kind.for_book(book, variant), variant);
    let total: usize = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let prepared = |stats: Vec<SectionStats>,
                    auto_names: Vec<String>,
                    cached: bool,
                    llm_note: Option<String>| Prepared {
        segmenter_kind: resolved,
        variant,
        folding_note: segment::folding_note(resolved, variant),
        stats,
        user_words: words.len(),
        auto_names,
        known_words: known_words.to_vec(),
        cached,
        llm_note,
    };

    // The model the segmenter is expected to load: enough to find a saved
    // result without loading it.
    let expected = cache.map(|_| segment::model_identity(resolved));
    let base_key = expected
        .as_deref()
        .map(|model| Key::new(book, variant, resolved, model, &words, &known, ""));
    let llm_key = if llm_review {
        expected.as_deref().map(|model| {
            Key::new(
                book,
                variant,
                resolved,
                model,
                &words,
                &known,
                crate::seg_llm::method(),
            )
        })
    } else {
        None
    };

    // Full cache hit (matches requested LLM review setting).
    if let (Some(cache), Some(k)) = (cache, llm_key.as_ref().or(base_key.as_ref()))
        && let Some(hit) = cache.get(k, book.sections.len())
    {
        progress(total, total);
        let note = hit.llm_review.map(crate::seg_llm::ReviewStats::note);
        return Ok(prepared(hit.stats, hit.auto_names, true, note));
    }
    if cancelled() {
        return Err(CANCELLED.to_owned());
    }
    if korean {
        let stats = if crate::models::KIWI.as_ref().is_some_and(|m| m.is_cached()) {
            let analyzer = crate::korean::Analyzer::shared(&words)?;
            hanstat_analysis::korean::analyze_korean(
                book,
                &|text| analyzer.analyze(text),
                &|done, _| progress(done, total),
                &cancelled,
            )?
            .ok_or_else(|| CANCELLED.to_owned())?
        } else {
            hanstat_analysis::korean::analyze_korean_fallback(
                book,
                &|done, _| progress(done, total),
                &cancelled,
            )?
            .ok_or_else(|| CANCELLED.to_owned())?
        };
        if let (Some(cache), Some(key)) = (cache, &base_key) {
            let _ = cache.put(key, &stats, &[], None);
        }
        return Ok(prepared(stats, Vec::new(), false, None));
    }
    if japanese {
        let stats = if crate::models::SUDACHI.is_cached() {
            let analyzer = crate::japanese::shared(&words)?;
            hanstat_analysis::japanese::analyze_japanese(
                book,
                &analyzer,
                None,
                &|done, _| progress(done, total),
                &cancelled,
            )?
            .ok_or_else(|| CANCELLED.to_owned())?
        } else {
            hanstat_analysis::japanese::analyze_japanese_fallback(
                book,
                &|done, _| progress(done, total),
                &cancelled,
            )?
            .ok_or_else(|| CANCELLED.to_owned())?
        };
        if let (Some(cache), Some(key)) = (cache, &base_key) {
            let _ = cache.put(key, &stats, &[], None);
        }
        return Ok(prepared(stats, Vec::new(), false, None));
    }
    if european {
        let (stats, auto_names) = hanstat_analysis::european::analyze_european(
            book,
            &words,
            &known,
            &|done, _| progress(done, total),
            &cancelled,
        )?
        .ok_or_else(|| CANCELLED.to_owned())?;
        if let (Some(cache), Some(key)) = (cache, &base_key) {
            let _ = cache.put(key, &stats, &auto_names, None);
        }
        return Ok(prepared(stats, auto_names, false, None));
    }

    let on_starting = || {
        if let Some(cb) = on_llm {
            cb(LlmProgress::Starting);
        }
    };
    let on_confirm = |d: usize, t: usize| {
        if let Some(cb) = on_llm {
            cb(LlmProgress::ConfirmingNames(d, t));
        }
    };
    let on_review = |d: usize, t: usize| {
        if let Some(cb) = on_llm {
            cb(LlmProgress::Reviewing(d, t));
        }
    };

    // Pass 1 (optional LLM): confirm extra book names/terms and veto non-names
    // BEFORE neural segmentation runs, preventing split-name cascades.
    let (mut auto_names, llm_active, mut llm_note, pre_stats) = if llm_review {
        let pre = crate::discover::pre_discover_candidates(book, &words, cancel)
            .ok_or_else(|| CANCELLED.to_owned())?;
        let mut nd = NormStats::default();
        let norm_text: Vec<String> = book
            .sections
            .iter()
            .flat_map(|s| s.paragraphs.iter())
            .map(|p| chars::normalize(p, &mut nd))
            .collect();
        let conf = crate::seg_llm::confirm_names(
            &pre,
            &norm_text,
            variant,
            cancel,
            &on_starting,
            &on_confirm,
        )?;
        if let Some(cb) = on_llm {
            cb(LlmProgress::Segmenting);
        }
        (
            conf.names,
            conf.applied,
            conf.note,
            (conf.added, conf.vetoed, conf.reviewed),
        )
    } else {
        let names = crate::discover::pre_discover_names(book, &words, cancel)
            .ok_or_else(|| CANCELLED.to_owned())?;
        (names, false, None, (0, 0, 0))
    };

    let forced: Vec<String> = words.iter().chain(&auto_names).cloned().collect();
    let seg = segment::new(resolved, &forced, variant)?.with_known(&known)?;
    let (mut stats, text) =
        segment_book(book, &seg, progress, cancel).ok_or_else(|| CANCELLED.to_owned())?;
    let protected: Vec<String> = forced.iter().chain(&known).cloned().collect();
    resplit(&mut stats, &protected, &text);

    if llm_active {
        // Pass 2 (optional LLM): split surviving over-glued OOVs (skipping
        // already-confirmed auto_names).
        let mut totals: HashMap<String, u32> = HashMap::new();
        for s in &stats {
            for (w, n) in &s.words {
                *totals.entry(w.clone()).or_default() += n;
            }
        }
        let outcome = crate::seg_llm::review(
            &totals,
            &words,
            &known,
            &auto_names,
            &text,
            variant,
            pre_stats,
            cancel,
            &on_starting,
            &on_review,
        )?;
        if !outcome.pieces.is_empty() {
            apply_splits(&mut stats, &outcome.pieces, None);
            auto_names.retain(|n| !outcome.pieces.contains_key(n));
        }
        llm_note = outcome.note;
        if outcome.applied
            && let (Some(cache), Some(lk)) = (cache, &llm_key)
        {
            let _ = cache.put(lk, &stats, &auto_names, Some(outcome.stats));
        }
    } else if !llm_review && let (Some(cache), Some(bk)) = (cache, &base_key) {
        let _ = cache.put(bk, &stats, &auto_names, None);
    }

    Ok(prepared(stats, auto_names, false, llm_note))
}

/// The word-discovery options for the book (and its included sections) of `report`.
pub fn discover_options(report: &Report) -> crate::discover::Options {
    crate::discover::Options::new(report.han_total, report.unglued.clone())
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionRow {
    pub label: String,
    pub kind: SectionKind,
    pub included: bool,
    pub han: u64,
    pub unique_han: usize,
    /// Distinct characters first seen in this section (among included sections, in order).
    pub new_han: Option<usize>,
    pub words: u64,
    pub unique_words: usize,
    pub new_words: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Coverage {
    pub percent: f64,
    /// Number of most-frequent distinct items needed to reach `percent` of all tokens.
    pub items: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub title: Option<String>,
    pub format: &'static str,
    pub segmenter: SegmenterKind,
    pub lang: Lang,
    pub language: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hangul_syllables: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hanja: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eojeol: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub grammar: Vec<(String, u32)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proper_names: Vec<(String, u32)>,
    pub variant: Variant,
    pub folded_for_segmentation: bool,
    /// The Traditional and Simplified forms of a character were counted as
    /// one (`char_freq` shows each as the book most often writes it).
    pub chars_folded: bool,
    pub user_words: usize,
    /// Known words given to the segmenter to join split words.
    pub known_words: usize,

    pub han_total: u64,
    pub han_unique: usize,
    pub han_hapax: usize,
    pub nonspace_total: u64,
    pub letters: u64,
    pub digits: u64,
    pub punctuation: u64,
    pub symbols: u64,
    pub whitespace: u64,
    pub private_use: u64,
    pub replacement: u64,
    pub other: u64,

    pub words_total: u64,
    pub words_unique: usize,
    pub words_hapax: usize,
    /// Token counts for word lengths 1, 2, 3, 4, 5+ (in characters).
    pub word_length_tokens: [u64; 5],
    pub avg_word_len: f64,
    pub foreign_words_total: u64,
    pub foreign_words_unique: usize,
    pub numbers: u64,

    pub paragraphs: u64,
    pub sentences: u64,
    pub avg_sentence_han: f64,
    pub avg_paragraph_han: f64,

    pub trad_marks: u64,
    pub simp_marks: u64,

    pub char_coverage: Vec<Coverage>,
    pub word_coverage: Vec<Coverage>,

    pub norm: NormStats,
    pub sections: Vec<SectionRow>,
    pub notes: Vec<String>,

    /// Filled in by the caller when Anki data is in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anki: Option<crate::anki::BookCoverage>,

    #[serde(skip)]
    pub char_freq: Vec<(char, u32)>,
    #[serde(skip)]
    pub word_freq: Vec<(String, u32)>,
    /// See [`SectionStats::unglued`].
    #[serde(skip)]
    pub unglued: HashMap<String, u32>,
    /// See [`Prepared::auto_names`].
    #[serde(skip)]
    pub auto_names: Vec<String>,
}

fn coverage<T>(sorted: &[(T, u32)], total: u64) -> Vec<Coverage> {
    let mut out = Vec::new();
    let mut acc = 0u64;
    let mut ti = 0;
    for (i, (_, n)) in sorted.iter().enumerate() {
        acc += *n as u64;
        while ti < COVERAGE_TARGETS.len()
            && acc as f64 * 100.0 >= COVERAGE_TARGETS[ti] * total as f64 - 1e-9
        {
            out.push(Coverage {
                percent: COVERAGE_TARGETS[ti],
                items: i + 1,
            });
            ti += 1;
        }
    }
    out
}

fn sorted_freq<K: Ord + Clone>(m: &HashMap<K, u32>) -> Vec<(K, u32)> {
    let mut v: Vec<(K, u32)> = m.iter().map(|(k, v)| (k.clone(), *v)).collect();
    v.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Character counts with the Traditional and Simplified forms of a
/// character as one ([`crate::anki::fold_char`]), each shown as the book
/// most often writes it.
fn folded_freq(han: &HashMap<char, u32>) -> Vec<(char, u32)> {
    hanstat_analysis::analyze::folded_char_freq(han, true)
}

/// `fold`: count the Traditional and Simplified forms of a character as one
/// (Chinese only; the "Match Traditional ↔ Simplified" option), as known
/// words and the Library do. Words are counted as written either way.
pub fn build_report(book: &Book, prep: &Prepared, included: &[bool], fold: bool) -> Report {
    let lang = match prep.segmenter_kind {
        SegmenterKind::European if book.lang.is_latin() => book.lang,
        other => other.lang(),
    };
    let korean = lang.is_ko();
    // Only Chinese folds traditional and simplified forms together.
    let fold = fold && lang.is_zh();
    let mut total = SectionStats::default();
    let mut seen_c: std::collections::HashSet<char> = Default::default();
    let mut seen_w: std::collections::HashSet<&str> = Default::default();
    let mut rows = Vec::new();
    for (i, (sec, st)) in book.sections.iter().zip(&prep.stats).enumerate() {
        let inc = included[i];
        let (unique_han, new_han) = if fold {
            let han: std::collections::HashSet<char> = st
                .han
                .keys()
                .map(|&c| crate::anki::fold_char(c, true))
                .collect();
            let new = inc.then(|| han.iter().filter(|&&c| seen_c.insert(c)).count());
            (han.len(), new)
        } else {
            let new = inc.then(|| st.han.keys().filter(|&&c| seen_c.insert(c)).count());
            (st.han.len(), new)
        };
        let new_words = inc.then(|| {
            st.words
                .keys()
                .filter(|w| seen_w.insert(w.as_str()))
                .count()
        });
        rows.push(SectionRow {
            label: sec.label.clone(),
            kind: sec.kind,
            included: inc,
            han: st.class_counts[0],
            unique_han,
            new_han,
            words: st.words.values().map(|&v| v as u64).sum(),
            unique_words: st.words.len(),
            new_words,
        });
    }
    for (st, _) in prep.stats.iter().zip(included).filter(|(_, inc)| **inc) {
        total.add_ref(st);
    }

    let char_freq = if fold {
        folded_freq(&total.han)
    } else {
        sorted_freq(&total.han)
    };
    let word_freq = sorted_freq(&total.words);
    let c = &total.class_counts;
    let han_total = c[0];
    let words_total: u64 = word_freq.iter().map(|(_, n)| *n as u64).sum();
    let mut wl = [0u64; 5];
    let mut han_in_words = 0u64;
    for (w, n) in &word_freq {
        wl[lang.word_length_group(w)] += *n as u64;
        let count = w
            .chars()
            .filter(|&c| match lang {
                Lang::Ko => crate::korean::is_syllable(c),
                Lang::Ja => crate::japanese::is_counted_char(c),
                Lang::Zh => chars::is_han(c),
                l if l.is_latin() => c.is_alphabetic(),
                _ => false,
            })
            .count();
        han_in_words += count as u64 * *n as u64;
    }

    let notes = hanstat_analysis::analyze::build_report_notes(
        &book.notes,
        total.class_counts[6],
        lang,
        prep.folding_note,
        prep.llm_note.as_deref(),
        &total.norm,
    );

    Report {
        title: book.title.clone(),
        format: book.format,
        segmenter: prep.segmenter_kind,
        lang,
        language: lang.name(),
        hangul_syllables: korean.then_some(han_total),
        hanja: korean.then_some(total.hanja),
        eojeol: korean.then_some(total.eojeol),
        grammar: sorted_freq(&total.grammar),
        proper_names: sorted_freq(&total.proper_names),
        variant: prep.variant,
        folded_for_segmentation: prep.folding_note.is_some(),
        chars_folded: fold,
        user_words: prep.user_words,
        known_words: prep.known_words.len(),
        han_total,
        han_unique: char_freq.len(),
        han_hapax: char_freq.iter().filter(|(_, n)| *n == 1).count(),
        // `han_total` of these languages counts words, not characters.
        nonspace_total: c.iter().sum::<u64>() - c[5] - if lang.is_latin() { han_total } else { 0 },
        letters: c[1],
        digits: c[2],
        punctuation: c[3],
        symbols: c[4],
        whitespace: c[5],
        private_use: c[6],
        replacement: c[7],
        other: c[8],
        words_total,
        words_unique: word_freq.len(),
        words_hapax: word_freq.iter().filter(|(_, n)| *n == 1).count(),
        word_length_tokens: wl,
        avg_word_len: if words_total > 0 {
            han_in_words as f64 / words_total as f64
        } else {
            0.0
        },
        foreign_words_total: total.foreign_words.values().map(|&n| n as u64).sum(),
        foreign_words_unique: total.foreign_words.len(),
        numbers: total.numbers,
        paragraphs: total.paragraphs,
        sentences: total.sentences,
        avg_sentence_han: if total.sentences > 0 {
            han_total as f64 / total.sentences as f64
        } else {
            0.0
        },
        avg_paragraph_han: if total.paragraphs > 0 {
            han_total as f64 / total.paragraphs as f64
        } else {
            0.0
        },
        trad_marks: total.trad_marks,
        simp_marks: total.simp_marks,
        char_coverage: coverage(&char_freq, han_total),
        word_coverage: coverage(&word_freq, words_total),
        norm: total.norm,
        sections: rows,
        notes,
        anki: None,
        char_freq,
        word_freq,
        unglued: total.unglued,
        auto_names: prep.auto_names.clone(),
    }
}

/// CSV (UTF-8 with BOM so Excel detects it) of a frequency list.
pub fn freq_csv<K: std::fmt::Display>(items: &[(K, u32)], header: &str) -> String {
    hanstat_reading_core::vocab::format_freq_csv(items, header)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{Book, Section, SectionKind};
    use crate::history::{RowLanguage, Stats};

    #[test]
    fn build_report_and_library_stats_preserve_de_fr_en_languages() {
        for (lang, text) in [
            (Lang::En, "Sherlock likes reading books in London."),
            (Lang::De, "Er liest gerne alte Bücher in Berlin."),
            (Lang::Fr, "Il aime lire des livres anciens à Paris."),
            (Lang::Es, "A él le gusta leer libros antiguos en Madrid."),
        ] {
            let book = Book {
                title: Some(format!("Sample {}", lang.name())),
                format: "txt",
                lang,
                locale: None,
                cover: None,
                sections: vec![Section {
                    label: "Ch 1".into(),
                    kind: SectionKind::Body,
                    paragraphs: vec![text.into()],
                    href: None,
                }],
                notes: vec![],
            };
            let prep = analyze_book(&book, SegmenterKind::European, &[], &[], &|_, _| {}).unwrap();
            let report = build_report(&book, &prep, &[true], true);
            assert_eq!(report.lang, lang);
            assert_eq!(report.language, lang.name());
            assert!(
                !report.chars_folded,
                "non-Chinese report must never fold Han chars"
            );
            assert!(report.hangul_syllables.is_none());

            let stats = Stats::from_report(&report);
            assert_eq!(stats.language, RowLanguage::of(lang));
            assert_eq!(stats.language.lang(), lang);
            assert!(stats.variant.is_empty());
        }
    }
}

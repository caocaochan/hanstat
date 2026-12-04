//! Counting. Each section is analysed independently (paragraphs in parallel),
//! then included sections are merged into a [`Report`]. Toggling a section
//! only re-merges; it does not re-segment.

use crate::cache::{Cache, Key};
use crate::chars::{self, Class, NormStats};
use crate::extract::{Book, SectionKind};
use crate::lexicon;
use crate::script::{self, Variant};
use crate::segment::{self, Segmenter, SegmenterKind};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

pub const COVERAGE_TARGETS: [f64; 8] = [50.0, 80.0, 90.0, 95.0, 98.0, 99.0, 99.5, 100.0];

#[derive(Default, Clone, Debug, PartialEq)]
pub struct SectionStats {
    /// Indexed by `class_index`.
    pub class_counts: [u64; 9],
    pub han: HashMap<char, u32>,
    pub words: HashMap<String, u32>,
    pub grammar: HashMap<String, u32>,
    pub proper_names: HashMap<String, u32>,
    pub eojeol: u64,
    pub hanja: u64,
    /// Name → how many of its occurrences in `words` the segmenter had glued
    /// to another word, over and over ([`lexicon::Resplit::frequent_glued`]).
    /// Word discovery counts them as wrong, and so still finds the name.
    pub unglued: HashMap<String, u32>,
    pub foreign_words: HashMap<String, u32>,
    pub numbers: u64,
    pub norm: NormStats,
    pub paragraphs: u64,
    pub sentences: u64,
    pub trad_marks: u64,
    pub simp_marks: u64,
}

pub fn class_index(c: Class) -> usize {
    match c {
        Class::Han => 0,
        Class::Letter => 1,
        Class::Digit => 2,
        Class::Punct => 3,
        Class::Symbol => 4,
        Class::Space => 5,
        Class::PrivateUse => 6,
        Class::Replacement => 7,
        Class::Other => 8,
    }
}

impl SectionStats {
    fn add_ref(&mut self, o: &SectionStats) {
        for i in 0..9 {
            self.class_counts[i] += o.class_counts[i];
        }
        for (k, v) in &o.han {
            *self.han.entry(*k).or_default() += v;
        }
        for (k, v) in &o.words {
            if let Some(e) = self.words.get_mut(k) {
                *e += v;
            } else {
                self.words.insert(k.clone(), *v);
            }
        }
        for (k, v) in &o.grammar {
            *self.grammar.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &o.proper_names {
            *self.proper_names.entry(k.clone()).or_default() += v;
        }
        self.eojeol += o.eojeol;
        self.hanja += o.hanja;
        for (k, v) in &o.unglued {
            *self.unglued.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &o.foreign_words {
            if let Some(e) = self.foreign_words.get_mut(k) {
                *e += v;
            } else {
                self.foreign_words.insert(k.clone(), *v);
            }
        }
        self.numbers += o.numbers;
        self.norm.add(&o.norm);
        self.paragraphs += o.paragraphs;
        self.sentences += o.sentences;
        self.trad_marks += o.trad_marks;
        self.simp_marks += o.simp_marks;
    }

    fn merge(mut self, o: SectionStats) -> SectionStats {
        for i in 0..9 {
            self.class_counts[i] += o.class_counts[i];
        }
        for (k, v) in o.han {
            *self.han.entry(k).or_default() += v;
        }
        for (k, v) in o.words {
            *self.words.entry(k).or_default() += v;
        }
        for (k, v) in o.grammar {
            *self.grammar.entry(k).or_default() += v;
        }
        for (k, v) in o.proper_names {
            *self.proper_names.entry(k).or_default() += v;
        }
        self.eojeol += o.eojeol;
        self.hanja += o.hanja;
        for (k, v) in o.unglued {
            *self.unglued.entry(k).or_default() += v;
        }
        for (k, v) in o.foreign_words {
            *self.foreign_words.entry(k).or_default() += v;
        }
        self.numbers += o.numbers;
        self.norm.add(&o.norm);
        self.paragraphs += o.paragraphs;
        self.sentences += o.sentences;
        self.trad_marks += o.trad_marks;
        self.simp_marks += o.simp_marks;
        self
    }
}

/// Book-wide Traditional/Simplified evidence (needed before segmentation).
pub fn detect_variant(book: &Book) -> (u64, u64) {
    let t = &*script::TABLES;
    book.sections
        .par_iter()
        .flat_map_iter(|s| s.paragraphs.iter())
        .map(|p| {
            p.chars().fold((0u64, 0u64), |(a, b), c| {
                (
                    a + t.trad_only.contains(&c) as u64,
                    b + t.simp_only.contains(&c) as u64,
                )
            })
        })
        .reduce(|| (0, 0), |x, y| (x.0 + y.0, x.1 + y.1))
}

pub struct Prepared {
    pub segmenter_kind: SegmenterKind,
    pub variant: Variant,
    pub folding_note: Option<&'static str>,
    pub stats: Vec<SectionStats>,
    pub user_words: usize,
    /// High-confidence book names pre-discovered on raw text and forced during
    /// segmentation (preventing split-name cascades in one pass).
    pub auto_names: Vec<String>,
    /// The known words given to the segmenter, as passed in. Compared to see
    /// if the book needs re-segmenting.
    pub known_words: Vec<String>,
    /// The counts were read from the analysis cache instead of segmenting the book.
    pub cached: bool,
    /// Summary or skip reason when local-LLM segmentation review was enabled.
    pub llm_note: Option<String>,
}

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

/// Paragraphs per work unit: CKIP batches the chunks of one group together.
const GROUP: usize = 128;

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

/// The error [`analyze_book_cancellable`] returns once cancelled.
pub const CANCELLED: &str = "Analysis cancelled";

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
pub(crate) fn analyze_book_with_variant_ext(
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
    let korean = book.korean || kind.is_korean();
    let variant = if korean {
        Variant::Unknown
    } else {
        variant.unwrap_or_else(|| {
            let (tr, si) = detect_variant(book);
            script::classify(tr, si)
        })
    };
    let llm_review = options.llm_review && !korean;
    let mut norm_dummy = NormStats::default();
    let words: Vec<String> = user_words
        .iter()
        .map(|w| chars::normalize(w.trim(), &mut norm_dummy))
        .filter(|w| !w.is_empty())
        .collect();
    let known: Vec<String> = known_words
        .iter()
        .map(|w| chars::normalize(w.trim(), &mut norm_dummy))
        .filter(|w| !w.is_empty())
        .collect();
    let resolved = kind.for_book(book, variant);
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
        let analyzer = crate::korean::Analyzer::shared(&words)?;
        let mut done = 0;
        let mut stats = Vec::with_capacity(book.sections.len());
        for section in &book.sections {
            let mut section_stats = SectionStats::default();
            for paragraph in &section.paragraphs {
                if cancelled() {
                    return Err(CANCELLED.to_owned());
                }
                count_korean(&mut section_stats, paragraph, &analyzer)?;
                done += 1;
                progress(done, total);
            }
            stats.push(section_stats);
        }
        if let (Some(cache), Some(key)) = (cache, &base_key) {
            let _ = cache.put(key, &stats, &[], None);
        }
        return Ok(prepared(stats, Vec::new(), false, None));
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
    let seg = Segmenter::new(resolved, &forced, variant)?.with_known(&known)?;
    let done = std::sync::atomic::AtomicUsize::new(0);
    let section_results: Vec<(SectionStats, Vec<String>)> = book
        .sections
        .par_iter()
        .map(|s| {
            let chunks: Vec<(SectionStats, Vec<String>)> = s
                .paragraphs
                .par_chunks(GROUP)
                .map(|raw| {
                    if cancelled() {
                        return (SectionStats::default(), Vec::new());
                    }
                    let mut acc = SectionStats::default();
                    let paras: Vec<String> = raw
                        .iter()
                        .map(|p| chars::normalize(p, &mut acc.norm))
                        .collect();
                    analyze_group(&mut acc, &paras, &seg);
                    let d =
                        done.fetch_add(raw.len(), std::sync::atomic::Ordering::Relaxed) + raw.len();
                    progress(d, total);
                    (acc, paras)
                })
                .collect();
            let mut iter = chunks.into_iter();
            let (mut sec_stats, mut sec_paras) = match iter.next() {
                Some((st, ps)) => (st, ps),
                None => (SectionStats::default(), Vec::new()),
            };
            for (st, mut ps) in iter {
                sec_stats = sec_stats.merge(st);
                sec_paras.append(&mut ps);
            }
            (sec_stats, sec_paras)
        })
        .collect();
    if cancelled() {
        return Err(CANCELLED.to_owned());
    }
    let mut stats = Vec::with_capacity(section_results.len());
    let mut text = Vec::with_capacity(total);
    for (st, mut ps) in section_results {
        stats.push(st);
        text.append(&mut ps);
    }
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

fn count_korean(
    stats: &mut SectionStats,
    text: &str,
    analyzer: &crate::korean::Analyzer,
) -> Result<(), String> {
    use unicode_normalization::UnicodeNormalization;
    for c in text.nfc() {
        if crate::korean::is_syllable(c) {
            stats.class_counts[0] += 1;
            *stats.han.entry(c).or_default() += 1;
        } else if chars::is_han(c) {
            stats.hanja += 1;
            stats.class_counts[class_index(Class::Letter)] += 1;
        } else {
            stats.class_counts[class_index(chars::classify(c))] += 1;
        }
    }
    stats.eojeol += text
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count() as u64;
    let tokens = analyzer.analyze(text)?;
    if tokens.iter().any(|token| token.lemma().is_some()) {
        stats.paragraphs += 1;
        stats.sentences += crate::korean::sentence_starts(text, &tokens).len() as u64;
    }
    for form in crate::korean::constructions(&tokens) {
        *stats
            .grammar
            .entry(format!("{form} / construction"))
            .or_default() += 1;
    }
    for token in tokens {
        if token.grammar() {
            *stats
                .grammar
                .entry(format!("{} / {}", token.form, token.tag))
                .or_default() += 1;
        } else if let Some(lemma) = token.lemma() {
            if token.tag == "NNP" {
                *stats.proper_names.entry(lemma.clone()).or_default() += 1;
            }
            *stats.words.entry(lemma).or_default() += 1;
        } else if token.tag == "SL" {
            *stats
                .foreign_words
                .entry(token.form.to_lowercase())
                .or_default() += 1;
        } else if token.tag == "SN" {
            stats.numbers += 1;
        }
    }
    Ok(())
}

/// Split again the tokens the segmenter invented (see [`lexicon::resplit`]).
/// Judged on the whole book, included sections or not, so that ticking a
/// section never changes how a word is counted.
fn resplit(stats: &mut [SectionStats], protected: &[String], text: &[String]) {
    let mut total: HashMap<String, u32> = HashMap::new();
    for s in stats.iter() {
        for (w, n) in &s.words {
            *total.entry(w.clone()).or_default() += n;
        }
    }
    let lexicon::Resplit {
        pieces: map,
        frequent_glued,
    } = lexicon::resplit(&total, protected, text);
    apply_splits(stats, &map, Some(&frequent_glued));
}

fn apply_splits(
    stats: &mut [SectionStats],
    map: &HashMap<String, Vec<String>>,
    frequent_glued: Option<&HashMap<String, String>>,
) {
    if map.is_empty() {
        return;
    }
    stats.par_iter_mut().for_each(|s| {
        let hits: Vec<String> = s
            .words
            .keys()
            .filter(|w| map.contains_key(*w))
            .cloned()
            .collect();
        for w in hits {
            let n = s.words.remove(&w).unwrap_or_default();
            if let Some(name) = frequent_glued.and_then(|fg| fg.get(&w)) {
                *s.unglued.entry(name.clone()).or_default() += n;
            }
            for p in &map[&w] {
                *s.words.entry(p.clone()).or_default() += n;
            }
        }
    });
}

fn analyze_group(acc: &mut SectionStats, paras: &[String], seg: &Segmenter) {
    for p in paras {
        count_paragraph(acc, p);
    }
    // Chinese words: segment whitespace-free chunks that contain Han, all at once.
    let chunks: Vec<&str> = paras
        .iter()
        .flat_map(|p| p.split(char::is_whitespace))
        .filter(|c| c.chars().any(chars::is_han))
        .collect();
    for toks in seg.cut_many(&chunks) {
        for t in toks {
            if !t.chars().any(chars::is_han) {
                continue;
            }
            let clean = t.chars().all(|c| {
                matches!(
                    chars::classify(c),
                    Class::Han | Class::Letter | Class::Digit
                )
            });
            if clean {
                *acc.words.entry(t.to_owned()).or_default() += 1;
            } else {
                // Rare: a token glued to punctuation. Keep only the Han-bearing runs.
                for run in t.split(|c: char| {
                    !matches!(
                        chars::classify(c),
                        Class::Han | Class::Letter | Class::Digit
                    )
                }) {
                    if run.chars().any(chars::is_han) {
                        *acc.words.entry(run.to_owned()).or_default() += 1;
                    }
                }
            }
        }
    }
}

/// Character classes, sentences and non-Chinese words of one normalised paragraph.
fn count_paragraph(acc: &mut SectionStats, p: &str) {
    let tables = &*script::TABLES;

    // Characters and sentences.
    let mut has_content = false;
    let mut para_has_content = false;
    let cs: Vec<char> = p.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        let cl = chars::classify(c);
        acc.class_counts[class_index(cl)] += 1;
        match cl {
            Class::Han => {
                *acc.han.entry(c).or_default() += 1;
                if tables.trad_only.contains(&c) {
                    acc.trad_marks += 1;
                } else if tables.simp_only.contains(&c) {
                    acc.simp_marks += 1;
                }
                has_content = true;
            }
            Class::Letter | Class::Digit | Class::PrivateUse => has_content = true,
            _ => {}
        }
        let ascii_stop = c == '.'
            && i > 0
            && !cs[i - 1].is_ascii_digit()
            && cs.get(i + 1).is_none_or(|n| {
                n.is_whitespace() || matches!(n, '"' | '\'' | '”' | '’' | '」' | '』')
            });
        if (chars::is_sentence_end(c) || ascii_stop) && has_content {
            acc.sentences += 1;
            has_content = false;
            para_has_content = true;
        }
    }
    if has_content {
        acc.sentences += 1;
        para_has_content = true;
    }
    if para_has_content {
        acc.paragraphs += 1;
    }

    // Non-Chinese words (UAX #29), excluding anything containing Han.
    for w in p.unicode_words() {
        if w.chars().any(chars::is_han) {
            continue;
        }
        if w.chars().any(char::is_alphabetic) {
            *acc.foreign_words.entry(w.to_lowercase()).or_default() += 1;
        } else {
            acc.numbers += 1;
        }
    }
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
    // Folded character → (count, shown as, its count).
    let mut groups: HashMap<char, (u32, char, u32)> = HashMap::new();
    for (&c, &n) in han {
        let g = groups
            .entry(crate::anki::fold_char(c, true))
            .or_insert((0, c, 0));
        g.0 += n;
        if n > g.2 || (n == g.2 && c < g.1) {
            (g.1, g.2) = (c, n);
        }
    }
    sorted_freq(&groups.into_values().map(|(n, c, _)| (c, n)).collect())
}

/// `fold`: count the Traditional and Simplified forms of a character as one
/// (Chinese only; the "Match Traditional ↔ Simplified" option), as known
/// words and the Library do. Words are counted as written either way.
pub fn build_report(book: &Book, prep: &Prepared, included: &[bool], fold: bool) -> Report {
    let korean = prep.segmenter_kind.is_korean();
    let fold = fold && !korean;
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
        let l = w.chars().count();
        wl[l.clamp(1, 5) - 1] += *n as u64;
        let count = w
            .chars()
            .filter(|&c| {
                if korean {
                    crate::korean::is_syllable(c)
                } else {
                    chars::is_han(c)
                }
            })
            .count();
        han_in_words += count as u64 * *n as u64;
    }

    let mut notes = book.notes.clone();
    if total.class_counts[6] > 0 && !korean {
        notes.push(format!(
            "{} Private Use Area characters found. Some Chinese e-books encode rare or anti-copy characters this way and render them with an embedded font; they are NOT counted as Chinese characters.",
            total.class_counts[6]
        ));
    }
    if let Some(n) = prep.folding_note {
        notes.push(n.to_owned());
    }
    if let Some(n) = &prep.llm_note {
        notes.push(n.clone());
    }
    let n = &total.norm;
    if n.compat_ideographs
        + n.radicals_folded
        + n.variation_selectors
        + n.fullwidth_folded
        + n.invisible_removed
        > 0
    {
        notes.push(format!(
            "Normalisation: {} compatibility ideographs unified, {} Kangxi/CJK radicals folded to ideographs, {} variation selectors dropped, {} fullwidth letters/digits folded, {} invisible characters removed.",
            n.compat_ideographs, n.radicals_folded, n.variation_selectors, n.fullwidth_folded, n.invisible_removed
        ));
    }

    Report {
        title: book.title.clone(),
        format: book.format,
        segmenter: prep.segmenter_kind,
        language: if korean { "Korean" } else { "Chinese" },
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
        nonspace_total: c.iter().sum::<u64>() - c[5],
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
    let total: u64 = items.iter().map(|(_, n)| *n as u64).sum();
    let mut s = String::from("\u{FEFF}");
    s.push_str(&format!("rank,{header},count,percent,cumulative_percent\n"));
    let mut acc = 0u64;
    for (i, (k, n)) in items.iter().enumerate() {
        acc += *n as u64;
        let k = k.to_string();
        let k = if k.contains([',', '"']) {
            format!("\"{}\"", k.replace('"', "\"\""))
        } else {
            k
        };
        s.push_str(&format!(
            "{},{},{},{:.4},{:.4}\n",
            i + 1,
            k,
            n,
            *n as f64 * 100.0 / total.max(1) as f64,
            acc as f64 * 100.0 / total.max(1) as f64
        ));
    }
    s
}

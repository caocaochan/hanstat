//! Counting. Each section is analysed independently (paragraphs in parallel),
//! then included sections are merged into a report (desktop: `analyze::Report`).
//! Toggling a section only re-merges; it does not re-segment.
//!
//! Shared by the desktop app and Android, so both count a book the same way.

use crate::lexicon;
use crate::segment::{Segmenter, SegmenterKind};
use hanstat_reading_core::chars::{self, Class, NormStats};
use hanstat_reading_core::extract::Book;
use hanstat_reading_core::script::{self, Variant};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    pub fn add_ref(&mut self, o: &SectionStats) {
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

    pub fn merge(mut self, o: SectionStats) -> SectionStats {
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

/// Paragraphs per work unit.
pub const GROUP: usize = 128;

/// The error analysis returns once cancelled.
pub const CANCELLED: &str = "Analysis cancelled";

/// Normalise words as the analysed text is (NFC and the rest of
/// [`chars::normalize`]), dropping empty ones.
pub fn normalize_words(words: &[String]) -> Vec<String> {
    let mut nd = NormStats::default();
    words
        .iter()
        .map(|w| chars::normalize(w.trim(), &mut nd))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Segment and count every section of `book` with `seg`, paragraphs in
/// parallel. Returns each section's counts and the book's normalised
/// paragraphs in order (for [`resplit`]); `None` once `cancel` is set.
/// `progress(done, total)` is called in paragraphs.
pub fn segment_book(
    book: &Book,
    seg: &Segmenter,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &AtomicBool,
) -> Option<(Vec<SectionStats>, Vec<String>)> {
    let cancelled = || cancel.load(Ordering::Relaxed);
    let total: usize = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let done = AtomicUsize::new(0);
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
                    analyze_group(&mut acc, &paras, seg);
                    let d = done.fetch_add(raw.len(), Ordering::Relaxed) + raw.len();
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
        return None;
    }
    let mut stats = Vec::with_capacity(section_results.len());
    let mut text = Vec::with_capacity(total);
    for (st, mut ps) in section_results {
        stats.push(st);
        text.append(&mut ps);
    }
    Some((stats, text))
}

/// The Chinese analysis without the optional LLM review: names discovered
/// before segmenting, the segmenter with the user words (`user_words`) and
/// those names forced and `known_words` joined, then [`resplit`].
/// Returns each section's counts and the discovered names.
/// `kind` must be a concrete Chinese segmenter (see [`SegmenterKind::for_book`]).
pub fn analyze_chinese(
    book: &Book,
    kind: SegmenterKind,
    variant: Variant,
    user_words: &[String],
    known_words: &[String],
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &AtomicBool,
) -> Result<(Vec<SectionStats>, Vec<String>), String> {
    let words = normalize_words(user_words);
    let known = normalize_words(known_words);
    let auto_names = crate::discover::pre_discover_names(book, &words, cancel)
        .ok_or_else(|| CANCELLED.to_owned())?;
    let forced: Vec<String> = words.iter().chain(&auto_names).cloned().collect();
    let seg = Segmenter::new(kind, &forced, variant)?.with_known(&known)?;
    let (mut stats, text) =
        segment_book(book, &seg, progress, cancel).ok_or_else(|| CANCELLED.to_owned())?;
    let protected: Vec<String> = forced.iter().chain(&known).cloned().collect();
    resplit(&mut stats, &protected, &text);
    Ok((stats, auto_names))
}

/// Split again the tokens the segmenter invented (see [`lexicon::resplit`]).
/// Judged on the whole book, included sections or not, so that ticking a
/// section never changes how a word is counted.
pub fn resplit(stats: &mut [SectionStats], protected: &[String], text: &[String]) {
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

pub fn apply_splits(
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

pub fn analyze_group(acc: &mut SectionStats, paras: &[String], seg: &Segmenter) {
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
pub fn count_paragraph(acc: &mut SectionStats, p: &str) {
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

/// Merge Traditional and Simplified forms of the same character when `fold` is
/// enabled, displaying each group under the form the book writes most often
/// (with lexicographical tie-breaking for determinism).
pub fn fold_char_counts<I: IntoIterator<Item = (char, u32)>>(
    chars: I,
    fold: bool,
) -> HashMap<char, u32> {
    if !fold {
        let mut out: HashMap<char, u32> = HashMap::new();
        for (c, n) in chars {
            *out.entry(c).or_default() += n;
        }
        return out;
    }
    let t2s = &script::TABLES.t2s;
    let mut groups: HashMap<char, (u32, char, u32)> = HashMap::new();
    for (c, n) in chars {
        let key = t2s.get(&c).copied().unwrap_or(c);
        let g = groups.entry(key).or_insert((0, c, 0));
        g.0 += n;
        if n > g.2 || (n == g.2 && c < g.1) {
            g.1 = c;
            g.2 = n;
        }
    }
    groups.into_values().map(|(n, c, _)| (c, n)).collect()
}

/// Sort character frequencies descending by count (then by character), folding
/// Traditional and Simplified forms together when `fold` is true.
pub fn folded_char_freq(han: &HashMap<char, u32>, fold: bool) -> Vec<(char, u32)> {
    let counts = if fold {
        fold_char_counts(han.iter().map(|(&c, &n)| (c, n)), true)
    } else {
        han.clone()
    };
    let mut v: Vec<(char, u32)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Shared report notes builder used by desktop (`src/analyze.rs`) and Android
/// (`crates/android-reader/src/analysis.rs`).
pub fn build_report_notes(
    book_notes: &[String],
    pua_count: u64,
    lang: hanstat_reading_core::lang::Lang,
    folding_note: Option<&str>,
    llm_note: Option<&str>,
    norm: &NormStats,
) -> Vec<String> {
    let mut notes = book_notes.to_vec();
    if pua_count > 0 && lang.is_zh() {
        notes.push(format!(
            "{pua_count} Private Use Area characters found. Some Chinese e-books encode rare or anti-copy characters this way and render them with an embedded font; they are NOT counted as Chinese characters."
        ));
    }
    if let Some(n) = folding_note {
        notes.push(n.to_owned());
    }
    if let Some(n) = llm_note {
        notes.push(n.to_owned());
    }
    if norm.compat_ideographs
        + norm.radicals_folded
        + norm.variation_selectors
        + norm.fullwidth_folded
        + norm.invisible_removed
        > 0
    {
        notes.push(format!(
            "Normalisation: {} compatibility ideographs unified, {} Kangxi/CJK radicals folded to ideographs, {} variation selectors dropped, {} fullwidth letters/digits folded, {} invisible characters removed.",
            norm.compat_ideographs,
            norm.radicals_folded,
            norm.variation_selectors,
            norm.fullwidth_folded,
            norm.invisible_removed
        ));
    }
    notes
}

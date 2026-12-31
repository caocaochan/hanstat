//! Book analysis with the desktop's pipeline (`hanstat-analysis`): the text
//! read by the same extraction, names discovered before segmenting, LTP (or
//! jieba until the LTP model is downloaded), idioms, the user's names and
//! word lists, and the same clean-up of the segmenter's output. A Chinese
//! book therefore gets the same word counts as on the desktop.
//!
//! Korean uses Kiwi with the desktop's options and counting once the app
//! has loaded the Kiwi model ([`crate::korean`]); until then it falls back
//! to the lightweight eojeol counting of [`crate::vocab`].

use crate::vocab::{SectionAnalysis, VocabMatcher, analyze_section};
use crate::{ReaderBook, ReaderError};
use hanstat_analysis::analyze;
use hanstat_analysis::segment::{self, SegmenterKind};
use hanstat_reading_core::analysis_quality::AnalyzerKind;
use hanstat_reading_core::extract::{self, LanguageChoice, SectionKind};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static PREFER_JIEBA: AtomicBool = AtomicBool::new(false);

/// The LTP model the desktop downloads (`models::LTP`): the same pinned file.
#[derive(Clone, Debug, uniffi::Record)]
pub struct LtpModelSpec {
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[uniffi::export]
pub fn ltp_model_spec() -> LtpModelSpec {
    let f = &hanstat_media::models::LTP.files[0];
    LtpModelSpec {
        file_name: f.name.to_owned(),
        url: f.url.to_owned(),
        sha256: f.sha256.to_owned(),
        size: f.size,
    }
}

/// Load the downloaded (and checksum-verified) LTP model once. Takes a
/// second or two and briefly a few hundred MB: call off the main thread.
#[uniffi::export]
pub fn load_ltp_model(path: String) -> Result<(), ReaderError> {
    segment::load_ltp_file(Path::new(&path))
        .map(|_| ())
        .map_err(|detail| ReaderError::Open { detail })
}

#[uniffi::export]
pub fn ltp_model_loaded() -> bool {
    segment::loaded_ltp().is_some()
}

/// Force Jieba instead of LTP for Chinese segmentation (`false` = Auto / LTP when loaded).
#[uniffi::export]
pub fn set_prefer_jieba(prefer: bool) {
    PREFER_JIEBA.store(prefer, Ordering::Relaxed);
}

#[uniffi::export]
pub fn prefer_jieba() -> bool {
    PREFER_JIEBA.load(Ordering::Relaxed)
}

/// The segmenter Chinese analysis uses now: LTP once loaded (unless Jieba is forced), else jieba.
#[uniffi::export]
pub fn chinese_segmenter_label() -> String {
    current_kind().label().to_owned()
}

pub(crate) fn current_kind() -> SegmenterKind {
    if !PREFER_JIEBA.load(Ordering::Relaxed) && segment::loaded_ltp().is_some() {
        SegmenterKind::Ltp
    } else {
        SegmenterKind::Jieba
    }
}

pub(crate) fn resolve_segmenter_kind(override_name: Option<&str>) -> SegmenterKind {
    match override_name
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("jieba") => SegmenterKind::Jieba,
        Some("ltp") if segment::loaded_ltp().is_some() => SegmenterKind::Ltp,
        _ => current_kind(),
    }
}

/// What analyzer Android will run locally for a book right now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LocalAnalyzerInfo {
    pub id: String,
    pub label: String,
    pub quality_tier: u8,
    pub model_version: String,
    pub is_fallback: bool,
}

pub(crate) fn local_analyzer_kind(
    lang: Lang,
    segmenter_override: Option<&str>,
) -> (AnalyzerKind, String) {
    match lang {
        Lang::Zh => match resolve_segmenter_kind(segmenter_override) {
            SegmenterKind::Ltp => (AnalyzerKind::Ltp, "ltp".to_owned()),
            _ => (AnalyzerKind::Jieba, String::new()),
        },
        Lang::Ko => {
            if crate::korean::morphology().is_some() {
                (AnalyzerKind::Kiwi, "0.26.0".to_owned())
            } else {
                (AnalyzerKind::KoreanFallback, String::new())
            }
        }
        Lang::Ja => {
            if crate::japanese::analyzer().is_some() {
                (AnalyzerKind::Sudachi, "20261015".to_owned())
            } else {
                (AnalyzerKind::JapaneseFallback, String::new())
            }
        }
        l if l.is_latin() => (AnalyzerKind::European, "1".to_owned()),
        _ => (AnalyzerKind::Fallback, String::new()),
    }
}

#[uniffi::export]
pub fn local_analyzer_for_book(
    lang: String,
    segmenter_override: Option<String>,
) -> LocalAnalyzerInfo {
    let lang = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let (kind, model_version) = local_analyzer_kind(lang, segmenter_override.as_deref());
    LocalAnalyzerInfo {
        id: kind.id().to_owned(),
        label: kind.label().to_owned(),
        quality_tier: kind.quality_tier(),
        model_version,
        is_fallback: kind.is_fallback(),
    }
}

/// The sections' counts plus what word discovery needs: the desktop's
/// extraction of the book and the names found before segmenting.
pub(crate) struct BookSections {
    pub(crate) sections: Vec<SectionAnalysis>,
    /// The desktop extraction (Chinese and Kiwi analyses; `None` for the
    /// lightweight fallback).
    pub(crate) parsed: Option<extract::Book>,
    /// Names the analysis forced on its own (desktop `auto_names`).
    pub(crate) auto_names: Vec<String>,
    /// The desktop report's notes: extraction, Private Use Area,
    /// script folding, normalisation.
    pub(crate) notes: Vec<String>,
    /// Canonical analyzer that actually produced `sections`.
    pub(crate) analyzer: AnalyzerKind,
    /// Analyzer/model version string (empty for fallback).
    pub(crate) model_version: String,
    /// Chinese script variant label (`"Simplified"`, `"Traditional"`, `"Mixed"`, `"Unknown"`).
    pub(crate) variant: String,
}

/// Each section's counts and the kept extraction, for the analysis
/// screens and the shelf profile.
pub(crate) fn book_sections_full(
    book: &ReaderBook,
    lang: Lang,
    matcher: &VocabMatcher,
) -> BookSections {
    book_sections_full_with_segmenter(book, lang, matcher, None)
}

pub(crate) fn book_sections_full_with_segmenter(
    book: &ReaderBook,
    lang: Lang,
    matcher: &VocabMatcher,
    segmenter_override: Option<&str>,
) -> BookSections {
    match lang {
        Lang::Ja => {
            if let Some(an) = crate::japanese::analyzer_with_names(matcher.user_names(Lang::Ja))
                .or_else(crate::japanese::analyzer)
                && let Ok(full) = japanese_sections(book, &an)
            {
                return full;
            }
            if let Ok(fallback) = japanese_fallback_sections(book) {
                return fallback;
            }
        }
        l if l.is_latin() => {
            if let Ok(full) = european_sections(book, l, matcher) {
                return full;
            }
        }
        Lang::Zh => {
            if let Ok(full) = chinese_sections(book, matcher, segmenter_override) {
                return full;
            }
        }
        Lang::Ko => {
            if let Some(morphology) = crate::korean::morphology()
                && let Ok(full) = korean_sections(book, matcher, morphology)
            {
                return full;
            }
            if let Ok(fallback) = korean_fallback_sections(book) {
                return fallback;
            }
        }
        _ => {}
    }
    BookSections {
        sections: book
            .extract_all_chapters_for_analysis()
            .into_par_iter()
            .map(|(spine, title, text)| analyze_section(spine, title, &text, lang, matcher))
            .collect(),
        parsed: None,
        auto_names: Vec::new(),
        notes: Vec::new(),
        analyzer: AnalyzerKind::fallback_for(lang),
        model_version: String::new(),
        variant: String::new(),
    }
}

/// The desktop's English/German/French analysis of the book's file.
fn european_sections(
    book: &ReaderBook,
    lang: Lang,
    matcher: &VocabMatcher,
) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let choice = LanguageChoice::from_lang(lang);
    let parsed = extract::load_for_language(path, *encoding, choice)?;
    let (stats, auto_names) = hanstat_analysis::european::analyze_european(
        &parsed,
        matcher.user_names(lang),
        &[],
        &|_, _| {},
        &|| false,
    )?
    .ok_or_else(|| "European analysis cancelled".to_owned())?;
    let notes = report_notes(&parsed, &stats, lang, None);
    let sections = sections_for_reader(book, &parsed, stats);
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names,
        notes,
        analyzer: AnalyzerKind::European,
        model_version: "1".to_owned(),
        variant: String::new(),
    })
}

/// The desktop's Japanese analysis of the book's file via Sudachi.
fn japanese_sections(
    book: &ReaderBook,
    analyzer: &hanstat_analysis::japanese::Analyzer,
) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let parsed = extract::load_for_language(path, *encoding, LanguageChoice::Japanese)?;
    let stats =
        hanstat_analysis::japanese::analyze_japanese(&parsed, analyzer, None, &|_, _| {}, &|| {
            false
        })?
        .ok_or_else(|| "Japanese analysis cancelled".to_owned())?;
    let notes = report_notes(&parsed, &stats, Lang::Ja, None);
    let sections = sections_for_reader(book, &parsed, stats);
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names: Vec::new(),
        notes,
        analyzer: AnalyzerKind::Sudachi,
        model_version: "20261015".to_owned(),
        variant: String::new(),
    })
}

/// Shared lightweight Japanese fallback when Sudachi isn't loaded (matches desktop 1:1).
fn japanese_fallback_sections(book: &ReaderBook) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let parsed = extract::load_for_language(path, *encoding, LanguageChoice::Japanese)?;
    let stats =
        hanstat_analysis::japanese::analyze_japanese_fallback(&parsed, &|_, _| {}, &|| false)?
            .ok_or_else(|| "Japanese fallback analysis cancelled".to_owned())?;
    let notes = report_notes(&parsed, &stats, Lang::Ja, None);
    let sections = sections_for_reader(book, &parsed, stats);
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names: Vec::new(),
        notes,
        analyzer: AnalyzerKind::JapaneseFallback,
        model_version: String::new(),
        variant: String::new(),
    })
}

/// Shared lightweight Korean fallback when Kiwi isn't loaded (matches desktop 1:1).
fn korean_fallback_sections(book: &ReaderBook) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let parsed = extract::load_for_language(path, *encoding, LanguageChoice::Korean)?;
    let stats = hanstat_analysis::korean::analyze_korean_fallback(&parsed, &|_, _| {}, &|| false)?
        .ok_or_else(|| "Korean fallback analysis cancelled".to_owned())?;
    let notes = report_notes(&parsed, &stats, Lang::Ko, None);
    let sections = sections_for_reader(book, &parsed, stats);
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names: Vec::new(),
        notes,
        analyzer: AnalyzerKind::KoreanFallback,
        model_version: String::new(),
        variant: String::new(),
    })
}

/// The desktop's Chinese analysis of the book's file. Sections are the
/// extraction's (as on the desktop) without the navigation document, which
/// the desktop leaves out by default; each is matched to the reader's
/// chapter where it can be.
fn chinese_sections(
    book: &ReaderBook,
    matcher: &VocabMatcher,
    segmenter_override: Option<&str>,
) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let parsed = extract::load_for_language(path, *encoding, LanguageChoice::Chinese)?;
    let (tr, si) = analyze::detect_variant(&parsed);
    let variant = script::classify(tr, si);
    let kind = resolve_segmenter_kind(segmenter_override);
    let never = AtomicBool::new(false);
    let (stats, auto_names) = analyze::analyze_chinese(
        &parsed,
        kind,
        variant,
        matcher.user_names(Lang::Zh),
        &matcher.seg_known_zh,
        &|_, _| {},
        &never,
    )?;
    let notes = report_notes(
        &parsed,
        &stats,
        Lang::Zh,
        segment::folding_note(kind, variant),
    );
    let sections = sections_for_reader(book, &parsed, stats);
    let (analyzer, model_version) = match kind {
        SegmenterKind::Ltp => (AnalyzerKind::Ltp, "ltp".to_owned()),
        _ => (AnalyzerKind::Jieba, String::new()),
    };
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names,
        notes,
        analyzer,
        model_version,
        variant: format!("{variant:?}"),
    })
}

/// The desktop's Korean analysis (Kiwi) of the book's file.
fn korean_sections(
    book: &ReaderBook,
    matcher: &VocabMatcher,
    morphology: std::sync::Arc<dyn crate::korean::KoreanMorphology>,
) -> Result<BookSections, String> {
    let (path, encoding, _) = &book.source;
    let parsed = extract::load_for_language(path, *encoding, LanguageChoice::Korean)?;
    let names = analyze::normalize_words(matcher.user_names(Lang::Ko));
    let analyze = crate::korean::analyzer(morphology, &names);
    let mut stats = Vec::with_capacity(parsed.sections.len());
    for section in &parsed.sections {
        let mut section_stats = analyze::SectionStats::default();
        let tokens = analyze(&section.paragraphs)?;
        for (paragraph, tokens) in section.paragraphs.iter().zip(tokens) {
            hanstat_analysis::korean::count_paragraph(&mut section_stats, paragraph, tokens);
        }
        stats.push(section_stats);
    }
    let notes = report_notes(&parsed, &stats, Lang::Ko, None);
    let sections = sections_for_reader(book, &parsed, stats);
    Ok(BookSections {
        sections,
        parsed: Some(parsed),
        auto_names: Vec::new(),
        notes,
        analyzer: AnalyzerKind::Kiwi,
        model_version: "0.26.0".to_owned(),
        variant: String::new(),
    })
}

/// The desktop report's notes (`analyze::build_report`) over the sections
/// the desktop includes by default (all but the navigation document).
fn report_notes(
    parsed: &extract::Book,
    stats: &[analyze::SectionStats],
    lang: Lang,
    folding: Option<&str>,
) -> Vec<String> {
    let mut total = analyze::SectionStats::default();
    for (section, st) in parsed.sections.iter().zip(stats) {
        if section.kind != SectionKind::Nav {
            total.add_ref(st);
        }
    }
    analyze::build_report_notes(
        &parsed.notes,
        total.class_counts[6],
        lang,
        folding,
        None,
        &total.norm,
    )
}

/// Sections of the extraction (without the navigation document, which the
/// desktop leaves out by default), each matched to the reader's chapter
/// where it can be.
fn sections_for_reader(
    book: &ReaderBook,
    parsed: &extract::Book,
    stats: Vec<analyze::SectionStats>,
) -> Vec<SectionAnalysis> {
    let spine = &book.epub_ref().spine;
    let same_count = parsed.sections.len() == spine.len();
    parsed
        .sections
        .iter()
        .zip(stats)
        .enumerate()
        .filter(|(_, (s, _))| s.kind != SectionKind::Nav)
        .map(|(i, (section, st))| {
            let index = if parsed.lang.is_ko() && parsed.format == "TXT" {
                // Analysis selection uses logical section IDs even when chapters share a spine item.
                i as u32
            } else {
                section
                    .href
                    .as_deref()
                    .and_then(|h| spine.iter().position(|p| p.eq_ignore_ascii_case(h)))
                    .or_else(|| (section.href.is_none() && same_count).then_some(i))
                    .map_or(10_000 + i as u32, |n| n as u32)
            };
            let chars: FxHashMap<char, u32> = st.han.into_iter().collect();
            let words: FxHashMap<String, u32> = st.words.into_iter().collect();
            let grammar: FxHashMap<String, u32> = st.grammar.into_iter().collect();
            let han_total = st.class_counts[0];
            // What the language counts: words where letters say nothing.
            let total_chars = if parsed.lang.is_latin() {
                han_total as u32
            } else {
                chars.values().copied().sum()
            };
            let unglued: FxHashMap<String, u32> = st.unglued.into_iter().collect();
            let proper_names: FxHashMap<String, u32> = st.proper_names.into_iter().collect();
            let total_words = words.values().copied().sum();
            let title = if section.label.trim().is_empty() {
                format!("Chapter {}", i + 1)
            } else {
                section.label.trim().to_owned()
            };
            SectionAnalysis {
                spine: index,
                title,
                chars,
                words,
                total_chars,
                total_words,
                grammar,
                extract_index: Some(i),
                han_total,
                unglued,
                proper_names,
            }
        })
        .collect()
}

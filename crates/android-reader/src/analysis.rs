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
use hanstat_reading_core::extract::{self, SectionKind};
use hanstat_reading_core::script;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The LTP model the desktop downloads (`models::LTP`): the same pinned file.
#[derive(Clone, Debug, uniffi::Record)]
pub struct LtpModelSpec {
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

pub const LTP_FILE: &str = "cws_model.bin";
pub const LTP_URL: &str = "https://huggingface.co/LTP/legacy/resolve/aca6c995c6ca7ab2e4cba4af34964bcc37742fe9/cws_model.bin";
pub const LTP_SHA256: &str = "28fc2db628b27d4f69162d697d2294671784c7a61e0b4ce414e31060cfd20592";
pub const LTP_SIZE: u64 = 31_977_765;

#[uniffi::export]
pub fn ltp_model_spec() -> LtpModelSpec {
    LtpModelSpec {
        file_name: LTP_FILE.to_owned(),
        url: LTP_URL.to_owned(),
        sha256: LTP_SHA256.to_owned(),
        size: LTP_SIZE,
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

/// The segmenter Chinese analysis uses now: LTP once loaded, else jieba.
#[uniffi::export]
pub fn chinese_segmenter_label() -> String {
    current_kind().label().to_owned()
}

fn current_kind() -> SegmenterKind {
    if segment::loaded_ltp().is_some() {
        SegmenterKind::Ltp
    } else {
        SegmenterKind::Jieba
    }
}

/// Each section's counts, for the analysis screens and the shelf profile.
pub(crate) fn book_sections(
    book: &ReaderBook,
    korean: bool,
    matcher: &VocabMatcher,
) -> Vec<SectionAnalysis> {
    if !korean && let Ok(sections) = chinese_sections(book, matcher) {
        return sections;
    }
    if korean
        && let Some(morphology) = crate::korean::morphology()
        && let Ok(sections) = korean_sections(book, matcher, morphology)
    {
        return sections;
    }
    book.extract_all_chapters_for_analysis()
        .into_par_iter()
        .map(|(spine, title, text)| analyze_section(spine, title, &text, korean, matcher))
        .collect()
}

/// The desktop's Chinese analysis of the book's file. Sections are the
/// extraction's (as on the desktop) without the navigation document, which
/// the desktop leaves out by default; each is matched to the reader's
/// chapter where it can be.
fn chinese_sections(
    book: &ReaderBook,
    matcher: &VocabMatcher,
) -> Result<Vec<SectionAnalysis>, String> {
    let (path, encoding, _) = &book.source;
    let mut parsed = extract::load(path, *encoding)?;
    parsed.korean = false;
    let (tr, si) = analyze::detect_variant(&parsed);
    let variant = script::classify(tr, si);
    let kind = current_kind();
    let never = AtomicBool::new(false);
    let (stats, _names) = analyze::analyze_chinese(
        &parsed,
        kind,
        variant,
        &matcher.seg_user_zh,
        &matcher.seg_known_zh,
        &|_, _| {},
        &never,
    )?;
    Ok(sections_for_reader(book, &parsed, stats))
}

/// The desktop's Korean analysis (Kiwi) of the book's file.
fn korean_sections(
    book: &ReaderBook,
    matcher: &VocabMatcher,
    morphology: std::sync::Arc<dyn crate::korean::KoreanMorphology>,
) -> Result<Vec<SectionAnalysis>, String> {
    let (path, encoding, _) = &book.source;
    let mut parsed = extract::load(path, *encoding)?;
    parsed.korean = true;
    let names = analyze::normalize_words(&matcher.seg_user_ko);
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
    Ok(sections_for_reader(book, &parsed, stats))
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
            let index = section
                .href
                .as_deref()
                .and_then(|h| spine.iter().position(|p| p.eq_ignore_ascii_case(h)))
                .or_else(|| (section.href.is_none() && same_count).then_some(i))
                .map_or(10_000 + i as u32, |n| n as u32);
            let chars: FxHashMap<char, u32> = st.han.into_iter().collect();
            let words: FxHashMap<String, u32> = st.words.into_iter().collect();
            let grammar: FxHashMap<String, u32> = st.grammar.into_iter().collect();
            let total_chars = chars.values().copied().sum();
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
            }
        })
        .collect()
}

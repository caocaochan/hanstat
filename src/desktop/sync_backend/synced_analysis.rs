//! Desktop storage, emission and use of portable [`SyncedBookAnalysis`] blobs
//! (`<app_dir>/synced-analysis/<book_id>.zst`).

use hanstat::analyze::{Prepared, Report};
use hanstat::extract::{Book, EncodingChoice, SectionKind};
use hanstat::segment::{self, SegmenterKind};
use hanstat_reading_core::analysis_quality::AnalyzerKind;
use hanstat_reading_core::lang::Lang;
use hanstat_sync::analysis::{
    ANALYSIS_FORMAT_VERSION, AnalysisMeta, StringInterner, SyncedBookAnalysis, SyncedSection,
    read_analysis_head, read_synced_analysis, save_own_analysis, save_synced_analysis_if_better,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// `History::delete_files` clears a removed book from it.
pub fn synced_analysis_dir() -> PathBuf {
    hanstat::models::app_dir().join("synced-analysis")
}

pub fn synced_analysis_path(book_id: &str) -> PathBuf {
    synced_analysis_dir().join(format!("{book_id}.zst"))
}

/// True analyzer kind & model version Desktop will actually run locally for `(lang, seg_kind, llm_review)`.
pub fn desktop_local_analyzer(
    lang: Lang,
    seg_kind: SegmenterKind,
    llm_review: bool,
) -> (AnalyzerKind, String) {
    match lang {
        Lang::Ko => {
            if hanstat::models::KIWI
                .as_ref()
                .is_some_and(|m| m.is_cached())
            {
                (AnalyzerKind::Kiwi, "0.26.0".to_owned())
            } else {
                (AnalyzerKind::KoreanFallback, String::new())
            }
        }
        Lang::Ja => {
            if hanstat::models::SUDACHI.is_cached() {
                (AnalyzerKind::Sudachi, "20261015".to_owned())
            } else {
                (AnalyzerKind::JapaneseFallback, String::new())
            }
        }
        Lang::Zh => {
            let eff = seg_kind.resolve(hanstat::script::Variant::Unknown);
            if eff == SegmenterKind::Ltp
                && segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached())
            {
                if llm_review {
                    (AnalyzerKind::LtpLlm, "ltp-llm".to_owned())
                } else {
                    (AnalyzerKind::Ltp, "ltp".to_owned())
                }
            } else {
                (AnalyzerKind::Jieba, String::new())
            }
        }
        l if l.is_latin() => (AnalyzerKind::European, "1".to_owned()),
        _ => (AnalyzerKind::Fallback, String::new()),
    }
}

/// Build a full per-section [`SyncedBookAnalysis`] from a completed Desktop analysis.
#[allow(clippy::too_many_arguments)]
pub fn build_from_prepared(
    book_id: &str,
    book: &Book,
    prep: &Prepared,
    report: &Report,
    names: &[String],
    user_words: &[String],
    encoding: EncodingChoice,
    analyzed_at: u64,
) -> SyncedBookAnalysis {
    let llm_used = hanstat::seg_llm::was_reviewed(prep.llm_note.as_deref());
    let mut recommended: Vec<String> = names
        .iter()
        .filter(|n| !user_words.contains(n) && !report.auto_names.contains(n))
        .cloned()
        .collect();
    recommended.sort_unstable();
    recommended.dedup();
    let (analyzer, model_version) = desktop_local_analyzer(book.lang, report.segmenter, llm_used);
    let mut interner = StringInterner::default();
    let mut sections = Vec::new();
    for (i, (sec, st)) in book.sections.iter().zip(&prep.stats).enumerate() {
        if sec.kind == SectionKind::Nav {
            continue;
        }
        let mut chars_vec: Vec<(char, u32)> = st.han.iter().map(|(&c, &n)| (c, n)).collect();
        chars_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let chars: String = chars_vec.iter().map(|(c, _)| *c).collect();
        let char_counts: Vec<u32> = chars_vec.iter().map(|(_, n)| *n).collect();
        let han_total = st.class_counts[0];
        let total_chars = if book.lang.is_latin() {
            han_total.min(u64::from(u32::MAX)) as u32
        } else {
            char_counts.iter().copied().sum()
        };
        let words = interner.push_pairs(st.words.iter().map(|(k, &v)| (k.as_str(), v)));
        let grammar = interner.push_pairs(st.grammar.iter().map(|(k, &v)| (k.as_str(), v)));
        let proper_names =
            interner.push_pairs(st.proper_names.iter().map(|(k, &v)| (k.as_str(), v)));
        let unglued = interner.push_pairs(st.unglued.iter().map(|(k, &v)| (k.as_str(), v)));
        sections.push(SyncedSection {
            index: i as u32,
            href: sec.href.clone(),
            label: sec.label.clone(),
            total_chars,
            han_total,
            chars,
            char_counts,
            words,
            grammar,
            proper_names,
            unglued,
        });
    }
    SyncedBookAnalysis {
        meta: AnalysisMeta {
            format: ANALYSIS_FORMAT_VERSION,
            hash: String::new(),
            bytes: 0,
            lang: book.lang.tag().to_owned(),
            encoding: encoding_name(encoding),
            analyzer: analyzer.id().to_owned(),
            quality_tier: analyzer.quality_tier(),
            model_version,
            analyzed_at,
            source_platform: "desktop".to_owned(),
            source_device: device_id(),
        },
        book_id: book_id.to_owned(),
        variant: format!("{:?}", report.variant),
        auto_names: report.auto_names.clone(),
        recommended_names: recommended,
        notes: report.notes.clone(),
        strings: interner.into_strings(),
        sections,
    }
}

fn encoding_name(encoding: EncodingChoice) -> String {
    format!("{encoding:?}").to_ascii_lowercase()
}

fn device_id() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        hanstat::android_lan_core::peers::DesktopIdentity::load_or_create()
            .map(|i| i.device_id)
            .unwrap_or_default()
    })
    .clone()
}

/// Store a Desktop analysis for the other devices ([`save_own_analysis`]).
/// `names`: what the book's profile leaves out of its difficulty.
pub fn save_from_prepared(
    book_id: &str,
    book: &Book,
    prep: &Prepared,
    report: &Report,
    names: &[String],
    user_words: &[String],
    encoding: EncodingChoice,
) {
    if cfg!(test) || !hanstat_sync::lan::is_book_id(book_id) {
        return;
    }
    let now = crate::sync_backend::now_unix_ms();
    let analysis = build_from_prepared(
        book_id, book, prep, report, names, user_words, encoding, now,
    );
    let _ = save_own_analysis(&synced_analysis_path(book_id), &analysis);
}

/// What decides whether another device's analysis of a book is better than one
/// made here.
#[derive(Clone, Copy)]
pub struct LocalChoice {
    pub lang: Lang,
    pub segmenter: SegmenterKind,
    pub llm_review: bool,
    pub encoding: EncodingChoice,
}

/// The analysis another device made of the book, if it is to be used
/// ([`AnalysisMeta::beats_local`]).
pub fn better_synced_analysis(book_id: &str, choice: LocalChoice) -> Option<AnalysisMeta> {
    if cfg!(test) || !hanstat_sync::lan::is_book_id(book_id) {
        return None;
    }
    let meta = read_analysis_head(&synced_analysis_path(book_id))?;
    let llm = choice.lang.is_zh() && choice.llm_review && hanstat::seg_llm::models_ready();
    let (kind, _) = desktop_local_analyzer(choice.lang, choice.segmenter, llm);
    let chosen = choice.lang.is_zh() && choice.segmenter == SegmenterKind::Jieba;
    meta.beats_local(
        choice.lang.tag(),
        &encoding_name(choice.encoding),
        kind.quality_tier(),
        chosen,
        &device_id(),
    )
    .then_some(meta)
}

/// Put another device's better word counts in place of the ones made here.
/// The rest of `prep` (characters, sentences, notes) needs no model and stays,
/// and so do the user's sections and names, which come after this. Returns the
/// analyzer that counted the words, or `None` if nothing was replaced.
pub fn use_better_analysis(
    book_id: &str,
    choice: LocalChoice,
    book: &Book,
    prep: &mut Prepared,
) -> Option<AnalyzerKind> {
    better_synced_analysis(book_id, choice)?;
    let analysis = read_synced_analysis(&synced_analysis_path(book_id))?;
    overlay(book, prep, &analysis)
}

fn overlay(book: &Book, prep: &mut Prepared, a: &SyncedBookAnalysis) -> Option<AnalyzerKind> {
    let counted = |i: usize| book.sections.get(i).filter(|s| s.kind != SectionKind::Nav);
    let same_place = |s: &SyncedSection| {
        counted(s.index as usize).is_some_and(|here| match (&here.href, &s.href) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => true,
        })
    };
    let places: HashSet<u32> = a.sections.iter().map(|s| s.index).collect();
    let all = (0..book.sections.len())
        .filter(|&i| counted(i).is_some())
        .all(|i| places.contains(&(i as u32)));
    if !all
        || places.len() != a.sections.len()
        || prep.stats.len() != book.sections.len()
        || !a.sections.iter().all(same_place)
    {
        return None;
    }
    let counts = |pairs: &[u32]| -> HashMap<String, u32> {
        pairs
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|&[i, n]| Some((a.strings.get(i as usize)?.clone(), n)))
            .collect()
    };
    for s in &a.sections {
        let stats = &mut prep.stats[s.index as usize];
        stats.words = counts(&s.words);
        stats.grammar = counts(&s.grammar);
        stats.proper_names = counts(&s.proper_names);
        stats.unglued = counts(&s.unglued);
    }
    let kind = a.meta.analyzer_kind();
    prep.segmenter_kind = match kind {
        AnalyzerKind::Ltp | AnalyzerKind::LtpLlm => SegmenterKind::Ltp,
        AnalyzerKind::Kiwi => SegmenterKind::Kiwi,
        AnalyzerKind::Sudachi => SegmenterKind::Sudachi,
        AnalyzerKind::European => SegmenterKind::European,
        _ => prep.segmenter_kind,
    };
    prep.auto_names = a.auto_names.clone();
    prep.llm_note = Some(format!(
        "Words counted on another device ({}).",
        kind.label()
    ));
    Some(kind)
}

/// Keep an analysis received over LAN, Dropbox or in a backup, if it is better
/// than the stored one. The Library then analyses the book anew if this one is
/// to be used ([`better_synced_analysis`] is part of a row's inputs).
pub fn import_synced_analysis_to_desktop(
    book_id: &str,
    compressed_bytes: &[u8],
) -> Result<bool, String> {
    if !hanstat_sync::lan::is_book_id(book_id) {
        return Err("Invalid book id for synced analysis.".to_owned());
    }
    let decoded = hanstat_sync::analysis::decode_synced_analysis(compressed_bytes)?;
    if decoded.book_id != book_id {
        return Err("Synced analysis book_id mismatch.".to_owned());
    }
    let path = synced_analysis_path(book_id);
    save_synced_analysis_if_better(&path, compressed_bytes).map(|(wrote, _)| wrote)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::extract::Section;

    fn section(href: &str, kind: SectionKind) -> Section {
        Section {
            label: href.into(),
            href: Some(href.into()),
            kind,
            paragraphs: vec!["他去学校。".into()],
        }
    }

    #[test]
    fn synced_words_replace_local_ones_section_by_section() {
        let book = Book {
            title: None,
            format: "epub",
            lang: Lang::Zh,
            locale: None,
            sections: vec![
                section("nav.xhtml", SectionKind::Nav),
                section("a.xhtml", SectionKind::Body),
            ],
            notes: Vec::new(),
            cover: None,
        };
        let mut stats = vec![hanstat::analyze::SectionStats::default(); 2];
        stats[1].sentences = 1;
        stats[1].words.insert("学".into(), 1);
        let mut prep = Prepared {
            segmenter_kind: SegmenterKind::Jieba,
            variant: hanstat::script::Variant::Simplified,
            folding_note: None,
            stats,
            user_words: 0,
            auto_names: Vec::new(),
            known_words: Vec::new(),
            cached: false,
            llm_note: None,
        };
        let mut it = StringInterner::default();
        let words = it.push_pairs([("学校", 1)]);
        let mut a = SyncedBookAnalysis {
            meta: AnalysisMeta {
                analyzer: "ltp".into(),
                lang: "zh".into(),
                ..Default::default()
            },
            strings: it.into_strings(),
            auto_names: vec!["小明".into()],
            sections: vec![SyncedSection {
                index: 1,
                href: Some("other.xhtml".into()),
                words,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(overlay(&book, &mut prep, &a), None);
        assert!(prep.stats[1].words.contains_key("学"));
        a.sections[0].href = Some("A.xhtml".into());
        assert_eq!(overlay(&book, &mut prep, &a), Some(AnalyzerKind::Ltp));
        assert_eq!(prep.stats[1].words, HashMap::from([("学校".to_owned(), 1)]));
        assert_eq!(prep.stats[1].sentences, 1);
        assert_eq!(prep.auto_names, ["小明"]);
    }
}

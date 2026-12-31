//! Desktop storage, emission, backfill, and quality-wins import for portable
//! [`SyncedBookAnalysis`] blobs (`<app_dir>/synced-analysis/<book_id>.zst`).

use hanstat::analyze::{Prepared, Report};
use hanstat::extract::{Book, SectionKind};
use hanstat::history::{Entry, History, Stats as HistoryStats};
use hanstat::profile::{self, PosSection, Positions, Profile};
use hanstat::segment::{self, SegmenterKind};
use hanstat_reading_core::analysis_quality::AnalyzerKind;
use hanstat_reading_core::lang::Lang;
use hanstat_sync::analysis::{
    ANALYSIS_FORMAT_VERSION, AnalysisMeta, StringInterner, SyncedBookAnalysis, SyncedSection,
    decode_synced_analysis, encode_synced_analysis, read_analysis_meta,
    save_synced_analysis_if_better,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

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
pub fn build_from_prepared(
    book_id: &str,
    book: &Book,
    prep: &Prepared,
    report: &Report,
    encoding: &str,
    analyzed_at: u64,
) -> SyncedBookAnalysis {
    let llm_used = prep.llm_note.is_some();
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
            encoding: encoding.to_owned(),
            analyzer: analyzer.id().to_owned(),
            quality_tier: analyzer.quality_tier(),
            model_version,
            analyzed_at,
            source_platform: "desktop".to_owned(),
        },
        book_id: book_id.to_owned(),
        variant: format!("{:?}", report.variant),
        auto_names: report.auto_names.clone(),
        notes: report.notes.clone(),
        strings: interner.into_strings(),
        sections,
    }
}

/// Emit a Desktop analysis to `<app_dir>/synced-analysis/<book_id>.zst` if it beats
/// any previously stored analysis for that book.
pub fn save_from_prepared(
    book_id: &str,
    book: &Book,
    prep: &Prepared,
    report: &Report,
    encoding: &str,
) {
    if cfg!(test) || !hanstat_sync::lan::is_book_id(book_id) {
        return;
    }
    let analysis = build_from_prepared(
        book_id,
        book,
        prep,
        report,
        encoding,
        crate::sync_backend::now_unix_ms(),
    );
    if let Ok((bytes, _)) = encode_synced_analysis(&analysis) {
        let _ = save_synced_analysis_if_better(&synced_analysis_path(book_id), &bytes);
    }
}

/// Lazily backfill `<app_dir>/synced-analysis/<book_id>.zst` from an existing Desktop
/// `Profile` (+ optional `Positions`) so already-analyzed Desktop libraries immediately
/// sync Kiwi/LTP/Sudachi analyses to E-Ink/phones without forcing a full re-analysis.
pub fn ensure_backfilled_from_profile(
    entry: &Entry,
    hist_path: &Path,
    encoding: &str,
) -> Option<AnalysisMeta> {
    if !hanstat_sync::lan::is_book_id(&entry.id) {
        return None;
    }
    let path = synced_analysis_path(&entry.id);
    if let Some(meta) = read_analysis_meta(&path) {
        return Some(meta);
    }
    let prof = Profile::load(&profile::path_in(hist_path, &entry.id))?;
    let lang = entry.stats.language.lang();
    // Guard against legacy profiles written before fallback labeling: if the profile
    // says Kiwi/Sudachi/LTP, check whether that model is actually cached on this PC
    // when deciding whether to trust the full tier vs fallback.
    let mut analyzer = AnalyzerKind::from_label(&prof.segmenter, lang);
    match analyzer {
        AnalyzerKind::Kiwi
            if !hanstat::models::KIWI
                .as_ref()
                .is_some_and(|m| m.is_cached()) =>
        {
            analyzer = AnalyzerKind::KoreanFallback;
        }
        AnalyzerKind::Sudachi if !hanstat::models::SUDACHI.is_cached() => {
            analyzer = AnalyzerKind::JapaneseFallback;
        }
        AnalyzerKind::Ltp
            if !segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached()) =>
        {
            analyzer = AnalyzerKind::Jieba;
        }
        _ => {}
    }
    let model_version = match analyzer {
        AnalyzerKind::Kiwi => "0.26.0".to_owned(),
        AnalyzerKind::Sudachi => "20261015".to_owned(),
        AnalyzerKind::Ltp => "ltp".to_owned(),
        AnalyzerKind::LtpLlm => "ltp-llm".to_owned(),
        AnalyzerKind::European => "1".to_owned(),
        _ => String::new(),
    };
    let pos = Positions::load(
        &profile::positions_path_in(hist_path, &entry.id),
        prof.digest(),
        prof.words.len(),
    );
    let mut interner = StringInterner::default();
    let chars_vec = prof.chars.clone().unwrap_or_default();
    let chars_str: String = chars_vec.iter().map(|(c, _)| *c).collect();
    let char_counts: Vec<u32> = chars_vec.iter().map(|(_, n)| *n).collect();
    let book_char_total: u32 = char_counts.iter().copied().sum();
    let book_word_total: u32 = prof
        .words
        .iter()
        .map(|(_, n)| *n)
        .fold(0u32, u32::saturating_add);

    let sections = if let Some(pos) = pos
        && !pos.sections.is_empty()
    {
        let mut sec_words: Vec<Vec<(u32, u32)>> = vec![Vec::new(); pos.sections.len()];
        for ((word, _), hits) in prof.words.iter().zip(&pos.words) {
            let sid = interner.id(word);
            for &(sec_idx, count) in hits {
                if let Some(bucket) = sec_words.get_mut(sec_idx as usize)
                    && count > 0
                {
                    bucket.push((sid, count));
                }
            }
        }
        pos.sections
            .iter()
            .enumerate()
            .map(|(idx, sec)| {
                let mut flat = Vec::with_capacity(sec_words[idx].len() * 2);
                for &(sid, n) in &sec_words[idx] {
                    flat.push(sid);
                    flat.push(n);
                }
                let (c_str, c_cnt, t_chars, h_tot) = if idx == 0 {
                    let tc = if lang.is_latin() {
                        sec.words.min(u64::from(u32::MAX)) as u32
                    } else {
                        book_char_total
                    };
                    (chars_str.clone(), char_counts.clone(), tc, u64::from(tc))
                } else {
                    let tc = if lang.is_latin() {
                        sec.words.min(u64::from(u32::MAX)) as u32
                    } else {
                        0
                    };
                    (String::new(), Vec::new(), tc, u64::from(tc))
                };
                SyncedSection {
                    index: idx as u32,
                    href: sec.href.clone(),
                    label: format!("Section {}", idx + 1),
                    total_chars: t_chars,
                    han_total: h_tot,
                    chars: c_str,
                    char_counts: c_cnt,
                    words: flat,
                    grammar: Vec::new(),
                    proper_names: Vec::new(),
                    unglued: Vec::new(),
                }
            })
            .collect()
    } else {
        let words = interner.push_pairs(prof.words.iter().map(|(k, v)| (k.as_str(), *v)));
        let tc = if lang.is_latin() {
            book_word_total
        } else {
            book_char_total
        };
        vec![SyncedSection {
            index: 0,
            href: None,
            label: "Book".to_owned(),
            total_chars: tc,
            han_total: u64::from(tc),
            chars: chars_str,
            char_counts,
            words,
            grammar: Vec::new(),
            proper_names: Vec::new(),
            unglued: Vec::new(),
        }]
    };

    let analysis = SyncedBookAnalysis {
        meta: AnalysisMeta {
            format: ANALYSIS_FORMAT_VERSION,
            hash: String::new(),
            bytes: 0,
            lang: lang.tag().to_owned(),
            encoding: encoding.to_owned(),
            analyzer: analyzer.id().to_owned(),
            quality_tier: analyzer.quality_tier(),
            model_version,
            // Slightly older than a fresh full analysis so a live run with grammar/proper_names upgrades it.
            analyzed_at: entry.analysed.saturating_mul(1000).saturating_sub(1),
            source_platform: "desktop".to_owned(),
        },
        book_id: entry.id.clone(),
        variant: prof.variant.clone(),
        auto_names: prof.names.clone(),
        notes: Vec::new(),
        strings: interner.into_strings(),
        sections,
    };
    let (bytes, _meta) = encode_synced_analysis(&analysis).ok()?;
    let (_, kept) = save_synced_analysis_if_better(&path, &bytes).ok()?;
    Some(kept)
}

/// True if a stored synced analysis for `book_id` has a strictly higher quality tier
/// than what Desktop can compute locally with `local_kind`, so local background
/// re-analysis must NOT overwrite it with lesser data.
pub fn synced_analysis_beats_local(book_id: &str, lang: Lang, local_kind: AnalyzerKind) -> bool {
    if cfg!(test) || !hanstat_sync::lan::is_book_id(book_id) {
        return false;
    }
    let Some(meta) = read_analysis_meta(&synced_analysis_path(book_id)) else {
        return false;
    };
    meta.lang.eq_ignore_ascii_case(lang.tag()) && meta.effective_tier() > local_kind.quality_tier()
}

/// Import a [`SyncedBookAnalysis`] received over LAN, Dropbox, or `.yedubak` onto Desktop.
/// Writes `<app_dir>/synced-analysis/<book_id>.zst` if it beats what's already there, and
/// materializes Desktop `profiles/<id>.json.gz` + `profiles/<id>.pos.gz` if the book has no
/// local profile or its local profile is of lower quality.
pub fn import_synced_analysis_to_desktop(
    book_id: &str,
    compressed_bytes: &[u8],
    hist_path: &Path,
) -> Result<bool, String> {
    if !hanstat_sync::lan::is_book_id(book_id) {
        return Err("Invalid book id for synced analysis.".to_owned());
    }
    let decoded = decode_synced_analysis(compressed_bytes)?;
    if decoded.book_id != book_id {
        return Err("Synced analysis book_id mismatch.".to_owned());
    }
    let path = synced_analysis_path(book_id);
    let (wrote, meta) = save_synced_analysis_if_better(&path, compressed_bytes)?;
    if !wrote {
        return Ok(false);
    }

    let lang = Lang::from_code(&decoded.meta.lang).unwrap_or(Lang::Zh);
    let prof_path = profile::path_in(hist_path, book_id);
    let should_materialize = match Profile::load(&prof_path) {
        None => true,
        Some(existing) => {
            let existing_tier = AnalyzerKind::from_label(&existing.segmenter, lang).quality_tier();
            meta.effective_tier() >= existing_tier
        }
    };
    if should_materialize {
        materialize_desktop_profile(&decoded, hist_path)?;
    }
    Ok(true)
}

/// Build Desktop's `Profile` (`profiles/<id>.json.gz`) and `Positions` (`profiles/<id>.pos.gz`)
/// directly from a [`SyncedBookAnalysis`].
fn materialize_desktop_profile(a: &SyncedBookAnalysis, hist_path: &Path) -> Result<(), String> {
    let mut word_totals: HashMap<String, u32> = HashMap::new();
    let mut char_totals: HashMap<char, u32> = HashMap::new();
    let mut pos_sections: Vec<PosSection> = Vec::with_capacity(a.sections.len());
    let mut per_section_words: Vec<Vec<(String, u32)>> = Vec::with_capacity(a.sections.len());
    let mut running = 0u64;

    for sec in &a.sections {
        for (ch, &cnt) in sec.chars.chars().zip(&sec.char_counts) {
            *char_totals.entry(ch).or_default() += cnt;
        }
        let mut sec_w = 0u64;
        let mut pairs = Vec::with_capacity(sec.words.len() / 2);
        for &[idx, n] in sec.words.as_chunks::<2>().0 {
            let Some(w) = a.strings.get(idx as usize) else {
                continue;
            };
            if n == 0 {
                continue;
            }
            sec_w += u64::from(n);
            *word_totals.entry(w.clone()).or_default() += n;
            pairs.push((w.clone(), n));
        }
        pos_sections.push(PosSection {
            href: sec.href.clone(),
            start: running,
            words: sec_w,
        });
        running += sec_w;
        per_section_words.push(pairs);
    }

    let mut words: Vec<(String, u32)> = word_totals.into_iter().collect();
    words.sort_unstable_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    let mut chars: Vec<(char, u32)> = char_totals.into_iter().collect();
    chars.sort_unstable_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));

    let word_index: HashMap<&str, usize> = words
        .iter()
        .enumerate()
        .map(|(i, (w, _))| (w.as_str(), i))
        .collect();
    let mut pos_words: Vec<Vec<(u32, u32)>> = vec![Vec::new(); words.len()];
    for (sec_idx, pairs) in per_section_words.iter().enumerate() {
        for (w, n) in pairs {
            if let Some(&wi) = word_index.get(w.as_str()) {
                pos_words[wi].push((sec_idx as u32, *n));
            }
        }
    }

    let mut names = a.auto_names.clone();
    for sec in &a.sections {
        for &[idx, _] in sec.proper_names.as_chunks::<2>().0 {
            if let Some(w) = a.strings.get(idx as usize) {
                names.push(w.clone());
            }
        }
    }
    names.sort_unstable();
    names.dedup();

    let prof = Profile {
        format: profile::FORMAT,
        id: a.book_id.clone(),
        variant: if a.variant.is_empty() {
            "Unknown".to_owned()
        } else {
            a.variant.clone()
        },
        segmenter: a.meta.analyzer_kind().label().to_owned(),
        words,
        names,
        chars: Some(chars),
    };
    let digest = prof.digest();
    prof.save(&profile::path_in(hist_path, &a.book_id))?;
    let positions = Positions {
        sections: pos_sections,
        words: pos_words,
    };
    positions.save(&profile::positions_path_in(hist_path, &a.book_id), digest)?;

    // Also update the matching History entry's summary stats if it exists and had none.
    let (mut hist, _) = History::load_from(hist_path.to_path_buf());
    if let Some(entry) = hist.find(&a.book_id).cloned()
        && entry.stats.words_total == 0
    {
        let lang = Lang::from_code(&a.meta.lang).unwrap_or(Lang::Zh);
        let words_total: u64 = prof.words.iter().map(|(_, n)| u64::from(*n)).sum();
        let han_total: u64 = prof
            .chars
            .as_ref()
            .map_or(0, |c| c.iter().map(|(_, n)| u64::from(*n)).sum());
        let mut updated = entry;
        updated.stats = HistoryStats {
            han_total,
            han_unique: prof.chars.as_ref().map_or(0, |c| c.len() as u64),
            words_total,
            words_unique: prof.words.len() as u64,
            segmenter: a.meta.analyzer_kind().label().to_owned(),
            language: hanstat::history::RowLanguage::of(lang),
            ..updated.stats
        };
        let _ = hist.refresh(updated);
    }
    Ok(())
}

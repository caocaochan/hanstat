//! Sudachi Japanese morphology, generated furigana, lemma search, popup hints,
//! and pinned SudachiDict core specification for Android.

use crate::ReaderError;
use crate::vocab::HighlightSpan;
use hanstat_analysis::japanese::{
    self, Analyzer, FuriganaMode, find_lemma_ranges_in_tokens, generate_furigana, mode_b_units,
    query_lemma_keys, word_hint_at,
};
use hanstat_analysis::reader_words;
use hanstat_dict::lookup::JaHint;
use hanstat_reading_core::knowledge::{Knowledge, Names, Status};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Pinned SudachiDict core archive (identical to desktop `src/models.rs::SUDACHI`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct SudachiModelSpec {
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    pub zip_size: u64,
    pub member_path: String,
    pub dic_name: String,
    pub dic_size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GeneratedFuriganaSpan {
    pub start: u32,
    pub end: u32,
    pub reading: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Utf16Span {
    pub start: u32,
    pub end: u32,
}

struct LoadedSudachi {
    dic_path: PathBuf,
    analyzer: Arc<Analyzer>,
}

static SUDACHI: Mutex<Option<LoadedSudachi>> = Mutex::new(None);

#[uniffi::export]
pub fn sudachi_model_spec() -> SudachiModelSpec {
    let f = &hanstat_media::models::SUDACHI.files[0];
    let (member_path, dic_name, dic_size) = match f.unpack {
        hanstat_media::models::Unpack::Zip(ms) => (ms[0].path, ms[0].name, ms[0].size),
        _ => ("", "system_core.dic", 0),
    };
    SudachiModelSpec {
        file_name: f.name.to_owned(),
        url: f.url.to_owned(),
        sha256: f.sha256.to_owned(),
        zip_size: f.size,
        member_path: member_path.to_owned(),
        dic_name: dic_name.to_owned(),
        dic_size,
    }
}

/// Unpack the verified SudachiDict `.zip` archive into `dir` (extracting
/// `system_core.dic` + license files via shared `reading_core::models`).
#[uniffi::export]
pub fn install_sudachi_model(archive: String, dir: String) -> Result<(), ReaderError> {
    let hanstat_media::models::Unpack::Zip(members) =
        hanstat_media::models::SUDACHI.files[0].unpack
    else {
        return Err(ReaderError::Open {
            detail: "Sudachi spec is not a zip archive".into(),
        });
    };
    hanstat_media::models::unpack_zip_members(Path::new(&archive), Path::new(&dir), members)
        .map_err(|detail| ReaderError::Open { detail })?;
    let _ = std::fs::remove_file(&archive);
    Ok(())
}

/// Memory-map `system_core.dic` once off the main thread.
#[uniffi::export]
pub fn load_sudachi_model(path: String) -> Result<(), ReaderError> {
    let p = PathBuf::from(&path);
    let analyzer = Arc::new(Analyzer::load(&p).map_err(|detail| ReaderError::Open { detail })?);
    let mut guard = SUDACHI.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(LoadedSudachi {
        dic_path: p,
        analyzer,
    });
    Ok(())
}

#[uniffi::export]
pub fn sudachi_model_loaded() -> bool {
    SUDACHI.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

#[uniffi::export]
pub fn unload_sudachi_model() {
    let mut guard = SUDACHI.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

pub(crate) fn analyzer() -> Option<Arc<Analyzer>> {
    SUDACHI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| Arc::clone(&s.analyzer))
}

#[allow(dead_code)]
pub(crate) fn analyzer_with_names(names: &[String]) -> Option<Arc<Analyzer>> {
    let clean = japanese::clean_names(names);
    let mut guard = SUDACHI.lock().unwrap_or_else(|e| e.into_inner());
    let loaded = guard.as_mut()?;
    if loaded.analyzer.names() == clean.as_slice() {
        return Some(Arc::clone(&loaded.analyzer));
    }
    if let Ok(rebuilt) = Analyzer::load_with_names(Path::new(&loaded.dic_path), &clean) {
        loaded.analyzer = Arc::new(rebuilt);
    }
    Some(Arc::clone(&loaded.analyzer))
}

/// Context hint for the Japanese word starting at byte 0 of `text`, used by
/// [`crate::dict::DictionaryEngine::lookup_in_text`] to match desktop ranking.
pub(crate) fn hint_at(para: &str, byte_offset: usize) -> Option<JaHint> {
    let an = analyzer()?;
    let tokens = an.tokens(para).ok()?;
    let h = word_hint_at(para, &tokens, byte_offset)?;
    Some(JaHint {
        len: h.len,
        forms: h.forms,
        reading: h.reading,
        inner: h.inner,
        key: h.key,
        plain: h.plain,
    })
}

pub(crate) fn hint_at_start(text: &str) -> Option<JaHint> {
    hint_at(text, 0)
}

fn byte_to_utf16_ranges(text: &str, byte_ranges: &[Range<usize>]) -> Vec<(u32, u32)> {
    if byte_ranges.is_empty() {
        return Vec::new();
    }
    let mut iter = text.char_indices().peekable();
    let mut u16_pos = 0u32;
    let mut advance_to = |target: usize| -> u32 {
        while let Some(&(b, c)) = iter.peek() {
            if b >= target {
                break;
            }
            u16_pos += c.len_utf16() as u32;
            iter.next();
        }
        u16_pos
    };
    let mut out = Vec::with_capacity(byte_ranges.len());
    for r in byte_ranges {
        let s = advance_to(r.start);
        let e = advance_to(r.end);
        out.push((s, e));
    }
    out
}

fn utf16_to_byte_ranges(text: &str, starts: &[u32], ends: &[u32]) -> Vec<Range<usize>> {
    let n = starts.len().min(ends.len());
    if n == 0 {
        return Vec::new();
    }
    let mut u16_to_b: Vec<(u32, usize)> = Vec::with_capacity(text.len() / 2 + 1);
    let mut u = 0u32;
    for (b, c) in text.char_indices() {
        u16_to_b.push((u, b));
        u += c.len_utf16() as u32;
    }
    u16_to_b.push((u, text.len()));
    let to_byte = |target: u32| -> usize {
        match u16_to_b.binary_search_by_key(&target, |&(pos, _)| pos) {
            Ok(i) => u16_to_b[i].1,
            Err(i) => u16_to_b.get(i).map_or(text.len(), |&(_, b)| b),
        }
    };
    (0..n)
        .filter_map(|i| {
            let s = to_byte(starts[i]);
            let e = to_byte(ends[i]);
            (s < e).then_some(s..e)
        })
        .collect()
}

/// Generate okurigana-aligned Japanese furigana spans in UTF-16 coordinates
/// (`mode`: `"Unknown"`, `"All"`, or `"Off"`). Book ruby spans always win.
#[uniffi::export]
pub fn japanese_generate_furigana_utf16(
    text: String,
    known_words: Vec<String>,
    mode: String,
    book_ruby_starts: Vec<u32>,
    book_ruby_ends: Vec<u32>,
) -> Vec<GeneratedFuriganaSpan> {
    let mode = FuriganaMode::from_pref(Some(&mode));
    if mode == FuriganaMode::Off || text.is_empty() {
        return Vec::new();
    }
    let Some(an) = analyzer() else {
        return Vec::new();
    };
    let Ok(tokens) = an.tokens(&text) else {
        return Vec::new();
    };
    let mut knowledge = Knowledge::new(false);
    knowledge.add_listed(known_words.iter().map(String::as_str));
    let book_ruby = utf16_to_byte_ranges(&text, &book_ruby_starts, &book_ruby_ends);
    let spans = generate_furigana(&tokens, &knowledge, mode, &book_ruby);
    let ranges: Vec<Range<usize>> = spans.iter().map(|s| s.bytes.clone()).collect();
    let u16s = byte_to_utf16_ranges(&text, &ranges);
    spans
        .into_iter()
        .zip(u16s)
        .filter_map(|(sp, (start, end))| {
            (end > start).then_some(GeneratedFuriganaSpan {
                start,
                end,
                reading: sp.reading,
            })
        })
        .collect()
}

/// Batched chapter-level furigana span for one paragraph (`para_index`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct ChapterFuriganaSpan {
    pub para_index: u32,
    pub start: u32,
    pub end: u32,
    pub reading: String,
}

/// Generate furigana for an entire chapter in one FFI call, reusing `VocabMatcher`
/// (or building `Knowledge` once for all paragraphs) instead of O(P x W) JNA serialization.
#[uniffi::export]
pub fn japanese_generate_furigana_chapter_utf16(
    paragraphs: Vec<String>,
    matcher: Option<std::sync::Arc<crate::vocab::VocabMatcher>>,
    known_words: Vec<String>,
    mode: String,
    book_ruby_paras: Vec<u32>,
    book_ruby_starts: Vec<u32>,
    book_ruby_ends: Vec<u32>,
) -> Vec<ChapterFuriganaSpan> {
    let mode = FuriganaMode::from_pref(Some(&mode));
    if mode == FuriganaMode::Off || paragraphs.is_empty() {
        return Vec::new();
    }
    let Some(an) = analyzer() else {
        return Vec::new();
    };
    let mut fallback_knowledge = None;
    let knowledge: &Knowledge = if let Some(ref m) = matcher {
        m.table(hanstat_reading_core::lang::Lang::Ja)
    } else {
        let mut k = Knowledge::new(false);
        k.add_listed(known_words.iter().map(String::as_str));
        fallback_knowledge.insert(k)
    };
    let mut book_by_para: std::collections::HashMap<usize, (Vec<u32>, Vec<u32>)> =
        std::collections::HashMap::new();
    let n_ruby = book_ruby_paras
        .len()
        .min(book_ruby_starts.len())
        .min(book_ruby_ends.len());
    for i in 0..n_ruby {
        let e = book_by_para.entry(book_ruby_paras[i] as usize).or_default();
        e.0.push(book_ruby_starts[i]);
        e.1.push(book_ruby_ends[i]);
    }
    let mut out = Vec::new();
    for (pi, text) in paragraphs.iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        let Ok(tokens) = an.tokens(text) else {
            continue;
        };
        let book_ruby = if let Some((starts, ends)) = book_by_para.get(&pi) {
            utf16_to_byte_ranges(text, starts, ends)
        } else {
            Vec::new()
        };
        let spans = generate_furigana(&tokens, knowledge, mode, &book_ruby);
        if spans.is_empty() {
            continue;
        }
        let ranges: Vec<Range<usize>> = spans.iter().map(|s| s.bytes.clone()).collect();
        let u16s = byte_to_utf16_ranges(text, &ranges);
        for (sp, (start, end)) in spans.into_iter().zip(u16s) {
            if end > start {
                out.push(ChapterFuriganaSpan {
                    para_index: pi as u32,
                    start,
                    end,
                    reading: sp.reading,
                });
            }
        }
    }
    out
}

/// Find UTF-16 spans in `text` whose Sudachi lemma matches `query`
/// (`食べる` finds `食べた`, `食べていた`, etc.).
#[uniffi::export]
pub fn japanese_search_lemma_utf16(text: String, query: String) -> Vec<Utf16Span> {
    if text.is_empty() || query.trim().is_empty() {
        return Vec::new();
    }
    let Some(an) = analyzer() else {
        return Vec::new();
    };
    let keys = query_lemma_keys(&an, &query);
    if keys.is_empty() {
        return Vec::new();
    }
    let Ok(tokens) = an.tokens(&text) else {
        return Vec::new();
    };
    let ranges = find_lemma_ranges_in_tokens(&tokens, &keys);
    byte_to_utf16_ranges(&text, &ranges)
        .into_iter()
        .filter_map(|(start, end)| (end > start).then_some(Utf16Span { start, end }))
        .collect()
}

/// Highlight Japanese text in UTF-16 coordinates using the loaded Sudachi
/// dictionary (`mode`: `1` = unknown only, `2` = all Anki statuses).
#[uniffi::export]
pub fn japanese_highlight_chapter_utf16(
    text: String,
    known_words: Vec<String>,
    forced_names: Vec<String>,
    mode: u8,
) -> Vec<HighlightSpan> {
    if mode == 0 || text.is_empty() {
        return Vec::new();
    }
    let Some(an) = analyzer() else {
        return Vec::new();
    };
    let Ok(tokens) = an.tokens(&text) else {
        return Vec::new();
    };
    let mut knowledge = Knowledge::new(false);
    knowledge.add_listed(known_words.iter().map(String::as_str));
    let names = Names::new(forced_names.iter().map(String::as_str), false);
    highlight_tokens_utf16(&text, &tokens, &knowledge, &names, mode)
}

/// All JLPT words for the selected 1-based levels (`1` = N5 .. `5` = N1).
#[uniffi::export]
pub fn japanese_jlpt_words(levels: Vec<u8>) -> Vec<String> {
    if levels.is_empty() {
        return Vec::new();
    }
    japanese::curriculum_words()
        .filter(|(lv, _)| levels.contains(lv))
        .map(|(_, w)| w.to_string())
        .collect()
}

pub(crate) fn highlight_tokens_utf16(
    text: &str,
    tokens: &[japanese::Token],
    knowledge: &Knowledge,
    names: &Names,
    mode: u8,
) -> Vec<HighlightSpan> {
    let units = mode_b_units(tokens);
    let show = |st: Status| match mode {
        1 => !st.is_known(),
        2 => !matches!(st, Status::Mature | Status::Listed),
        _ => false,
    };
    let marks = reader_words::highlight_japanese_units(&units, knowledge, names, true, show);
    reader_words::marks_to_utf16(text, &marks)
        .into_iter()
        .map(|(start, end, status)| HighlightSpan {
            start,
            end,
            status: match status {
                Status::NotInAnki => 0,
                Status::New => 1,
                Status::Learning => 2,
                Status::Young => 3,
                Status::Mature | Status::Listed => 4,
            },
        })
        .collect()
}

/// Level badge for a Japanese word: exact `JLPT N5..N1`, or `≈ N5..N1` from
/// Jiten Novel frequency rank when absent from Jonathan Waller's JLPT lists.
#[uniffi::export]
pub fn japanese_word_level_badges(word: String) -> Vec<String> {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    match japanese::level_or_frequency_band(trimmed) {
        Some((lvl, false)) => vec![format!("JLPT {}", japanese::level_name(lvl))],
        Some((lvl, true)) => vec![format!("≈ {}", japanese::level_name(lvl))],
        None => Vec::new(),
    }
}

/// Format a Japanese headword + reading as Anki `ExpressionFurigana` (`食[た]べる`).
#[uniffi::export]
pub fn japanese_format_anki_furigana(headword: String, reading: String) -> String {
    japanese::format_anki_furigana(&headword, &reading)
}

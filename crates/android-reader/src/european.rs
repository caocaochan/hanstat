//! UniFFI bindings for English, German, and French analysis, reader highlights,
//! lemma search, POS model loading, and readability scores on Android.

use hanstat_analysis::{european, reader_words};
use hanstat_reading_core::knowledge::{Knowledge, Names, Status};
use hanstat_reading_core::lang::Lang;
use std::path::Path;

/// One UTF-16 highlight span in an Android paragraph.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EuropeanHighlightSpan {
    pub start_utf16: u32,
    pub end_utf16: u32,
    /// `0` = NotInAnki, `1` = New, `2` = Learning, `3` = Young, `4` = Mature, `5` = Listed.
    pub status: u8,
}

/// Readability metrics for an English, German, or French book.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EuropeanReadability {
    pub words: u64,
    pub sentences: u64,
    pub avg_sentence_len: f64,
    pub avg_syllables_per_word: f64,
    pub lix: f64,
    pub primary_name: String,
    pub primary_score: f64,
    pub secondary_name: String,
    pub secondary_score: f64,
}

fn status_to_u8(s: Status) -> u8 {
    match s {
        Status::NotInAnki => 0,
        Status::New => 1,
        Status::Learning => 2,
        Status::Young => 3,
        Status::Mature => 4,
        Status::Listed => 5,
    }
}

/// Load a UD-trained `.hpos.gz` POS tagger model for `"en"`, `"de"`, or `"fr"`.
/// Returns `None` on success or `Some(error)` on failure.
#[uniffi::export]
pub fn load_european_pos_model(lang_code: String, path: String) -> Option<String> {
    let Some(lang) = Lang::from_code(&lang_code) else {
        return Some(format!("unknown lang {lang_code}"));
    };
    european::load_pos_model(lang, Path::new(&path)).err()
}

/// Compute UTF-16 word-status highlight spans for an English, German, or French
/// paragraph (pairing German separable verbs so both spans highlight together).
#[uniffi::export]
pub fn highlight_european_utf16(
    lang_code: String,
    text: String,
    known_words: Vec<String>,
    user_names: Vec<String>,
) -> Vec<EuropeanHighlightSpan> {
    let Some(lang) = Lang::from_code(&lang_code).filter(|l| l.is_latin()) else {
        return Vec::new();
    };
    let mut k = Knowledge::new(false);
    k.add_listed(known_words.iter().map(String::as_str));
    let names = Names::new(user_names.iter().map(String::as_str), false);
    let marks = reader_words::highlight_european(lang, &text, &k, &names, true, |s| !s.is_known());
    reader_words::marks_to_utf16(&text, &marks)
        .into_iter()
        .map(|(s, e, st)| EuropeanHighlightSpan {
            start_utf16: s,
            end_utf16: e,
            status: status_to_u8(st),
        })
        .collect()
}

/// Lemma-aware Ctrl+F search in a European paragraph, returning UTF-16 ranges
/// (`[start0, end0, start1, end1, ...]`).
#[uniffi::export]
pub fn search_european_lemma_utf16(
    lang_code: String,
    paragraph: String,
    query: String,
) -> Vec<u32> {
    let Some(lang) = Lang::from_code(&lang_code).filter(|l| l.is_latin()) else {
        return Vec::new();
    };
    let ranges = hanstat_reading_core::search::find_european_lemma_ranges(lang, &paragraph, &query);
    let mut out = Vec::with_capacity(ranges.len() * 2);
    for r in ranges {
        let s = paragraph[..r.start].encode_utf16().count() as u32;
        let e = paragraph[..r.end].encode_utf16().count() as u32;
        out.push(s);
        out.push(e);
    }
    out
}

/// Compute fast European readability scores (Flesch–Kincaid, Amstad/WSTF 1, Kandel–Moles, LIX).
#[uniffi::export]
pub fn compute_european_readability(
    lang_code: String,
    paragraphs: Vec<String>,
) -> EuropeanReadability {
    let lang = Lang::from_code(&lang_code).unwrap_or(Lang::En);
    let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let m = european::compute_readability(lang, &refs);
    EuropeanReadability {
        words: m.words,
        sentences: m.sentences,
        avg_sentence_len: m.avg_sentence_len,
        avg_syllables_per_word: m.avg_syllables_per_word,
        lix: m.lix,
        primary_name: m.primary_name.to_owned(),
        primary_score: m.primary_score,
        secondary_name: m.secondary_name.to_owned(),
        secondary_score: m.secondary_score,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_european_bridge_highlights_and_searches_split_verbs() {
        let para = "Er ruft seine Mutter an.";
        let spans = highlight_european_utf16(
            "de".into(),
            para.into(),
            vec!["er".into(), "seine".into(), "Mutter".into()],
            Vec::new(),
        );
        // Both `ruft` and `an` must be highlighted!
        assert_eq!(spans.len(), 2);

        // Marking `anrufen` known clears BOTH `ruft` and `an`!
        let spans_known = highlight_european_utf16(
            "de".into(),
            para.into(),
            vec![
                "er".into(),
                "seine".into(),
                "Mutter".into(),
                "anrufen".into(),
            ],
            Vec::new(),
        );
        assert!(spans_known.is_empty());

        let hits = search_european_lemma_utf16("de".into(), para.into(), "anrufen".into());
        assert_eq!(hits.len(), 4); // 2 UTF-16 ranges (start, end) × 2
    }
}

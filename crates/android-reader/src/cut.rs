//! Reader word highlights for Chinese cut as the Library counts them
//! (desktop `reader::words::Engine`): the book's segmenter (LTP once loaded,
//! else jieba) with the user's names and the names the analysis found
//! forced whole, imported word lists joined, and the rare-token re-split
//! judged by the book's own word counts (its shelf profile).

use crate::vocab::{HighlightSpan, VocabMatcher, highlight_code};
use crate::{ReaderError, analysis};
use hanstat_analysis::lexicon;
use hanstat_analysis::script::{self, Variant};
use hanstat_analysis::segment::Segmenter;
use hanstat_reading_core::chars::is_han;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(uniffi::Object)]
pub struct ChineseCutter {
    seg: Segmenter,
    /// The book's words and counts; `None` without a profile.
    counts: Option<HashMap<String, u32>>,
    /// Names and known words (Simplified): never split.
    protected: HashSet<String>,
}

#[uniffi::export]
impl ChineseCutter {
    /// For one book: `profile_path` its shelf profile (word counts and the
    /// names its analysis found), `traditional` how its text is written.
    #[uniffi::constructor]
    pub fn new(
        matcher: Arc<VocabMatcher>,
        profile_path: Option<String>,
        traditional: bool,
    ) -> Result<Arc<Self>, ReaderError> {
        let profile =
            profile_path.and_then(|p| crate::library::load_profile_words(std::path::Path::new(&p)));
        let variant = if traditional {
            Variant::Traditional
        } else {
            Variant::Simplified
        };
        let normal = |v: &[String]| -> Vec<String> {
            let mut nd = hanstat_reading_core::chars::NormStats::default();
            v.iter()
                .map(|w| hanstat_reading_core::chars::normalize(w.trim(), &mut nd))
                .filter(|w| !w.is_empty())
                .collect()
        };
        let user = normal(&matcher.seg_user_zh);
        let known = normal(&matcher.seg_known_zh);
        let profile_names: Vec<String> = profile
            .as_ref()
            .map(|(_, names)| {
                names
                    .iter()
                    .filter(|n| n.chars().count() >= 2)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let forced: Vec<String> = user.iter().chain(&profile_names).cloned().collect();
        let seg = Segmenter::new(analysis::current_kind(), &forced, variant)
            .and_then(|s| s.with_known(&known))
            .map_err(|detail| ReaderError::Open { detail })?;
        Ok(Arc::new(Self {
            seg,
            counts: profile.map(|(words, _)| words.into_iter().collect()),
            protected: forced
                .iter()
                .chain(&known)
                .map(|w| script::fold_t2s(w))
                .collect(),
        }))
    }

    /// Highlight spans (UTF-16) for a chapter's text, like
    /// `VocabMatcher::highlight_chapter` but with this book's cut.
    pub fn highlight(
        &self,
        matcher: Arc<VocabMatcher>,
        text: String,
        mode: u8,
    ) -> Vec<HighlightSpan> {
        if mode == 0 || text.is_empty() {
            return Vec::new();
        }
        let runs = han_runs(&text);
        let mut out = Vec::new();
        for (s, e, w) in self.words(&runs) {
            if let Some(code) = highlight_code(mode, matcher.status_of(&w, false))
                && e > s
            {
                out.push(HighlightSpan {
                    start: s,
                    end: e,
                    status: code,
                });
            }
        }
        out
    }

    /// The book's word (as highlighted) round the character at UTF-16
    /// `offset` of `text`: desktop `Words::word_around`, for the popup's
    /// entry of a word no dictionary has. `None` off Han text.
    pub fn word_around(&self, text: String, offset: u32) -> Option<BookWord> {
        let run = han_run_at(&text, offset)?;
        self.words(&[run])
            .into_iter()
            .find(|(s, e, _)| offset >= *s && offset < *e)
            .map(|(start, end, word)| BookWord { start, end, word })
    }
}

/// A word of the book's cut: UTF-16 `start..end` in the text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BookWord {
    pub start: u32,
    pub end: u32,
    pub word: String,
}

/// Only the single Han run containing UTF-16 `offset`, stopping as soon as it ends.
fn han_run_at(text: &str, offset: u32) -> Option<(&str, u32)> {
    let mut u16_pos = 0u32;
    let mut start: Option<(usize, u32)> = None;
    for (b, c) in text.char_indices() {
        let next_u16 = u16_pos + c.len_utf16() as u32;
        if is_han(c) {
            start.get_or_insert((b, u16_pos));
        } else if let Some((sb, su)) = start.take() {
            if offset >= su && offset < u16_pos {
                return Some((&text[sb..b], su));
            }
            if u16_pos > offset {
                return None;
            }
        } else if u16_pos > offset {
            return None;
        }
        u16_pos = next_u16;
    }
    start
        .filter(|&(_, su)| offset >= su && offset < u16_pos)
        .map(|(sb, su)| (&text[sb..], su))
}

/// The Han runs of `text` with their UTF-16 start.
fn han_runs(text: &str) -> Vec<(&str, u32)> {
    let mut runs: Vec<(&str, u32)> = Vec::new();
    let mut u16_pos = 0u32;
    let mut start: Option<(usize, u32)> = None;
    for (b, c) in text.char_indices() {
        if is_han(c) {
            start.get_or_insert((b, u16_pos));
        } else if let Some((sb, su)) = start.take() {
            runs.push((&text[sb..b], su));
        }
        u16_pos += c.len_utf16() as u32;
    }
    if let Some((sb, su)) = start {
        runs.push((&text[sb..], su));
    }
    runs
}

impl ChineseCutter {
    /// The words of `runs` (UTF-16 start, end, word): cut, then the rare
    /// tokens split again as the book's analysis splits them.
    fn words(&self, runs: &[(&str, u32)]) -> Vec<(u32, u32, String)> {
        let refs: Vec<&str> = runs.iter().map(|r| r.0).collect();
        let cut = self.seg.cut_many(&refs);
        let mut found: Vec<(u32, u32, &str)> = Vec::new();
        for ((_, run_start), toks) in runs.iter().zip(&cut) {
            let mut at = *run_start;
            for t in toks {
                let len: u32 = t.chars().map(|c| c.len_utf16() as u32).sum();
                found.push((at, at + len, t));
                at += len;
            }
        }
        let resplit = self.resplit(&found, &refs);
        let mut out = Vec::with_capacity(found.len());
        for (s, e, w) in found {
            match resplit.get(w) {
                Some(pieces) => {
                    let mut at = s;
                    for p in pieces {
                        let z = at + p.chars().map(|c| c.len_utf16() as u32).sum::<u32>();
                        out.push((at, z.min(e), p.clone()));
                        at = z;
                    }
                }
                None => out.push((s, e, w.to_owned())),
            }
        }
        out
    }
}

impl ChineseCutter {
    /// Desktop `Engine::resplit`: split again the tokens the book's
    /// analysis split (those its word counts lack); without word data,
    /// judged on this text alone.
    fn resplit(&self, found: &[(u32, u32, &str)], text: &[&str]) -> HashMap<String, Vec<String>> {
        let mut seen: HashMap<&str, u32> = HashMap::new();
        for (_, _, w) in found {
            *seen.entry(w).or_default() += 1;
        }
        let Some(book) = &self.counts else {
            let counts = seen.into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
            let protected: Vec<String> = self.protected.iter().cloned().collect();
            let text: Vec<String> = text.iter().map(|t| (*t).to_owned()).collect();
            return lexicon::resplit_map(&counts, &protected, &text);
        };
        let mut counts: HashMap<String, u32> = HashMap::new();
        let mut protected: Vec<String> = Vec::new();
        for w in seen.into_keys() {
            let n = w.chars().count();
            if n < 2
                || book.contains_key(w)
                || !w.chars().all(is_han)
                || lexicon::is_dictionary_word(w)
                || self.protected.contains(&script::fold_t2s(w))
            {
                continue;
            }
            counts.insert(w.to_owned(), 1);
            let at: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
            for i in 0..n {
                for j in i + 1..=n {
                    let p = &w[at[i]..at[j]];
                    match book.get(p) {
                        Some(c) if *c >= lexicon::KEEP_MIN => {
                            counts.insert(p.to_owned(), *c);
                        }
                        Some(_) if j - i > 1 => protected.push(p.to_owned()),
                        _ if j - i > 1 && self.protected.contains(&script::fold_t2s(p)) => {
                            protected.push(p.to_owned());
                        }
                        _ => {}
                    }
                }
            }
        }
        if counts.is_empty() {
            return HashMap::new();
        }
        lexicon::resplit_map(&counts, &protected, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::VocabSnapshotInput;

    fn input(names: &[&str]) -> VocabSnapshotInput {
        VocabSnapshotInput {
            hsk2025_levels: vec![],
            hsk2021_levels: vec![],
            hsk2_levels: vec![],
            tocfl_levels: vec![],
            korean_levels: vec![],
            marked_known_zh: vec![],
            marked_unknown_zh: vec![],
            list_words_zh: vec![],
            names_zh: names.iter().map(|s| (*s).to_owned()).collect(),
            marked_known_ko: vec![],
            marked_unknown_ko: vec![],
            list_words_ko: vec![],
            names_ko: vec![],
            learned_reading_zh: vec![],
            learned_reading_ko: vec![],
            taken_back_zh: vec![],
            taken_back_ko: vec![],
            match_script_variants: true,
            match_korean_forms: true,
            anki_new: vec![],
            anki_learning: vec![],
            anki_young: vec![],
            anki_mature: vec![],
            skip_hapax: false,
        }
    }

    #[test]
    fn names_stay_whole_and_spans_are_utf16() {
        let text = "Hi，蒋舸没有来。𠀀蒋舸走了。".to_owned();
        let plain = VocabMatcher::new(input(&[]));
        let named = VocabMatcher::new(input(&["蒋舸"]));
        let cutter = ChineseCutter::new(named.clone(), None, false).unwrap();
        let spans = cutter.highlight(plain.clone(), text.clone(), 1);
        let u16: Vec<u16> = text.encode_utf16().collect();
        let at = |s: &str| {
            let needle: Vec<u16> = s.encode_utf16().collect();
            u16.windows(needle.len())
                .position(|w| w == needle.as_slice())
                .unwrap() as u32
        };
        let first = at("蒋舸");
        assert!(
            spans.iter().any(|s| s.start == first && s.end == first + 2),
            "{spans:?}"
        );
        // After a character outside the BMP (two UTF-16 units).
        let second = at("𠀀") + 2;
        assert!(
            spans
                .iter()
                .any(|s| s.start == second && s.end == second + 2),
            "{spans:?}"
        );
        // The word round a character in the middle of a name.
        let around = cutter.word_around(text.clone(), second + 1).unwrap();
        assert_eq!(
            around,
            BookWord {
                start: second,
                end: second + 2,
                word: "蒋舸".into()
            }
        );
        assert_eq!(cutter.word_around(text, 0), None);
    }
}

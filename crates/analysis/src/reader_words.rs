//! Reader word cutting and vocabulary highlight spans shared by desktop and
//! Android:
//! - [`ChineseCutter`]: cuts Chinese text with the book's segmenter (LTP or
//!   Jieba), forced names, imported word lists, and profile-guided rare-token
//!   re-splitting.
//! - [`highlight_chinese_jieba`]: fast Jieba + compound-joining fallback when
//!   no book cutter is built yet (folds Traditional → Simplified before cutting
//!   while keeping exact byte offsets in the original text).
//! - [`highlight_korean_morphemes`]: judges Korean Kiwi morphemes by their
//!   dictionary lemmas (`먹었다 → 먹다`, `학교에서 → 학교`), skipping names.
//! - [`highlight_korean_fallback`]: contiguous Hangul/Hanja fallback (with
//!   particle stripping via [`Knowledge::word_form`]) when Kiwi is not
//!   installed/loaded.
//! - [`marks_to_utf16`]: converts sorted UTF-8 byte spans into UTF-16 spans for
//!   Android.

use crate::analyze::normalize_words;
use crate::japanese::{Kind as JaKind, Unit as JaUnit, continues_inflection};
use crate::korean::Morpheme;
use crate::lexicon;
use crate::segment::{Segmenter, SegmenterKind};
use hanstat_reading_core::chars::is_han;
use hanstat_reading_core::hangul::is_syllable as is_hangul_syllable;
use hanstat_reading_core::knowledge::{Knowledge, Names, Status};
use hanstat_reading_core::script::{self, Variant, fold_t2s_char};
use std::collections::{HashMap, HashSet};

const JOIN_TOKENS: usize = 4;
const JOIN_CHARS: usize = 8;

/// Pre-initialize the shared Jieba dictionary on a background thread so the
/// first reader frame never stalls. Reuses `lexicon::jieba()` so only one
/// prefix trie lives in RAM.
pub fn prewarm_jieba() {
    let _ = crate::lexicon::jieba().cut("测试一下", false);
}

/// One segmented word in a text, with UTF-8 byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordSpan {
    pub start: usize,
    pub end: usize,
    pub word: String,
}

/// One vocabulary highlight span in a text, with UTF-8 byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightMark {
    pub start: usize,
    pub end: usize,
    pub status: Status,
}

/// Book-accurate Chinese cutter for reader highlights and unlisted-word popup
/// spans (`word_around`).
pub struct ChineseCutter {
    seg: Segmenter,
    /// The book's words and counts; `None` without a profile.
    counts: Option<HashMap<String, u32>>,
    /// Names and known words (Simplified): never split.
    protected: HashSet<String>,
}

impl ChineseCutter {
    /// Build a cutter for one book.
    pub fn new(
        kind: SegmenterKind,
        user_names: &[String],
        known_words: &[String],
        profile_words: Option<&[(String, u32)]>,
        profile_names: &[String],
        variant: Variant,
    ) -> Result<Self, String> {
        let user = normalize_words(user_names);
        let known = normalize_words(known_words);
        let auto_names: Vec<String> = profile_names
            .iter()
            .filter(|n| n.chars().count() >= 2)
            .cloned()
            .collect();
        let forced: Vec<String> = user.iter().chain(&auto_names).cloned().collect();
        let seg = Segmenter::new(kind, &forced, variant)?.with_known(&known)?;
        let counts = profile_words.map(|ws| ws.iter().map(|(w, n)| (w.clone(), *n)).collect());
        let protected = forced
            .iter()
            .chain(&known)
            .map(|w| script::fold_t2s(w))
            .collect();
        Ok(Self {
            seg,
            counts,
            protected,
        })
    }

    /// Cut `text` into Han words (UTF-8 byte offsets), applying rare-token
    /// re-splitting to match the book's analysis profile.
    pub fn cut_text(&self, text: &str) -> Vec<WordSpan> {
        if text.is_empty() {
            return Vec::new();
        }
        let runs = han_runs(text);
        self.cut_runs(&runs)
    }

    /// Highlight spans (UTF-8 byte offsets) for `text` using this book's cut.
    pub fn highlight(
        &self,
        text: &str,
        knowledge: &Knowledge,
        names: &Names,
        show: impl Fn(Status) -> bool,
    ) -> Vec<HighlightMark> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for w in self.cut_text(text) {
            if names.is_name(&w.word) {
                continue;
            }
            let st = knowledge.word(&w.word);
            if show(st) && w.end > w.start {
                out.push(HighlightMark {
                    start: w.start,
                    end: w.end,
                    status: st,
                });
            }
        }
        out
    }

    /// The book's word covering UTF-8 `byte_offset` of `text`, or `None` off
    /// Han text.
    pub fn word_around(&self, text: &str, byte_offset: usize) -> Option<WordSpan> {
        let run = han_run_at_byte(text, byte_offset)?;
        self.cut_runs(&[run])
            .into_iter()
            .find(|w| byte_offset >= w.start && byte_offset < w.end)
    }

    /// The book's word covering UTF-16 `utf16_offset` of `text`, returning
    /// `(utf16_start, utf16_end, word)`.
    pub fn word_around_utf16(&self, text: &str, utf16_offset: u32) -> Option<(u32, u32, String)> {
        let (run_str, run_byte, run_u16) = han_run_at_utf16(text, utf16_offset)?;
        let spans = self.cut_runs(&[(run_str, run_byte)]);
        // Convert within the single Han run.
        let mut u16_pos = run_u16;
        let mut b_pos = run_byte;
        let mut iter = run_str.char_indices().peekable();
        for w in spans {
            while let Some(&(rel_b, c)) = iter.peek() {
                if run_byte + rel_b >= w.start {
                    break;
                }
                u16_pos += c.len_utf16() as u32;
                b_pos = run_byte + rel_b + c.len_utf8();
                iter.next();
            }
            let start_u16 = u16_pos;
            while let Some(&(rel_b, c)) = iter.peek() {
                if run_byte + rel_b >= w.end {
                    break;
                }
                u16_pos += c.len_utf16() as u32;
                b_pos = run_byte + rel_b + c.len_utf8();
                iter.next();
            }
            let _ = b_pos;
            let end_u16 = u16_pos;
            if utf16_offset >= start_u16 && utf16_offset < end_u16 {
                return Some((start_u16, end_u16, w.word));
            }
        }
        None
    }

    fn cut_runs(&self, runs: &[(&str, usize)]) -> Vec<WordSpan> {
        let refs: Vec<&str> = runs.iter().map(|r| r.0).collect();
        let cut = self.seg.cut_many(&refs);
        let mut found: Vec<(usize, usize, &str)> = Vec::new();
        for ((_, run_start), toks) in runs.iter().zip(&cut) {
            let mut at = *run_start;
            for t in toks {
                let len = t.len();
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
                        let z = at + p.len();
                        out.push(WordSpan {
                            start: at,
                            end: z.min(e),
                            word: p.clone(),
                        });
                        at = z;
                    }
                }
                None => out.push(WordSpan {
                    start: s,
                    end: e,
                    word: w.to_owned(),
                }),
            }
        }
        out
    }

    fn resplit(
        &self,
        found: &[(usize, usize, &str)],
        text: &[&str],
    ) -> HashMap<String, Vec<String>> {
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

/// Fast Chinese reader highlights using Jieba (with T→S character folding for
/// Traditional text) plus up to 4-token / 8-char compound joining for known
/// words, Anki words, and names.
pub fn highlight_chinese_jieba(
    text: &str,
    knowledge: &Knowledge,
    names: &Names,
    show: impl Fn(Status) -> bool,
) -> Vec<HighlightMark> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (run, run_start) in han_runs(text) {
        for (rel_s, rel_e, token) in segment_chinese_run_jieba(run, knowledge, names) {
            if names.is_name(token) {
                continue;
            }
            let st = knowledge.word(token);
            if show(st) && rel_e > rel_s {
                out.push(HighlightMark {
                    start: run_start + rel_s,
                    end: run_start + rel_e,
                    status: st,
                });
            }
        }
    }
    out
}

/// Character length of the Jieba-segmented Chinese word starting at `byte_start`
/// in `para` (0 if `byte_start` is not at a Han character).
pub fn chinese_jieba_word_len_at(para: &str, byte_start: usize) -> usize {
    let Some(slice) = para.get(byte_start..) else {
        return 0;
    };
    let Some(first) = slice.chars().next() else {
        return 0;
    };
    if !is_han(first) {
        return 0;
    }
    let Some((run, run_start)) = han_run_at_byte(para, byte_start) else {
        return 1;
    };
    let orig_chars: Vec<(usize, char)> = run.char_indices().collect();
    let folded: String = orig_chars.iter().map(|&(_, c)| fold_t2s_char(c)).collect();
    let mut char_cursor = 0usize;
    for tok in crate::lexicon::jieba().cut(&folded, false) {
        let count = tok.word.chars().count();
        if count == 0 {
            continue;
        }
        let s = run_start + orig_chars[char_cursor].0;
        if s == byte_start {
            return count;
        }
        if s > byte_start {
            break;
        }
        char_cursor = (char_cursor + count).min(orig_chars.len());
    }
    1
}

pub fn segment_chinese_run_jieba<'a>(
    run: &'a str,
    knowledge: &Knowledge,
    names: &Names,
) -> Vec<(usize, usize, &'a str)> {
    let orig_chars: Vec<(usize, char)> = run.char_indices().collect();
    if orig_chars.is_empty() {
        return Vec::new();
    }
    let folded: String = orig_chars.iter().map(|&(_, c)| fold_t2s_char(c)).collect();
    let raw_tokens = crate::lexicon::jieba().cut(&folded, false);

    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(raw_tokens.len());
    let mut char_cursor = 0usize;
    for tok in raw_tokens {
        let count = tok.word.chars().count();
        if count == 0 {
            continue;
        }
        let start_byte = orig_chars[char_cursor].0;
        let end_char = (char_cursor + count).min(orig_chars.len());
        let end_byte = if end_char < orig_chars.len() {
            orig_chars[end_char].0
        } else {
            run.len()
        };
        spans.push((start_byte, end_byte));
        char_cursor = end_char;
    }

    let mut out = Vec::with_capacity(spans.len());
    let mut i = 0usize;
    while i < spans.len() {
        let mut joined_end = i;
        let start_b = spans[i].0;
        let max_j = (i + JOIN_TOKENS).min(spans.len());
        for (j, &(_, end_b)) in spans.iter().enumerate().take(max_j).skip(i + 1) {
            let slice = &run[start_b..end_b];
            if slice.chars().count() > JOIN_CHARS {
                break;
            }
            if names.is_name(slice) || knowledge.word(slice) != Status::NotInAnki {
                joined_end = j;
            }
        }
        let end_b = spans[joined_end].1;
        out.push((start_b, end_b, &run[start_b..end_b]));
        i = joined_end + 1;
    }
    out
}

/// Korean highlights from Kiwi [`Morpheme`]s: each content morpheme is judged
/// by its dictionary lemma (`먹었다 → 먹다`, `학교에서 → 학교`), skipping names
/// and overlapping spans. `base_byte`: where the morphemes' paragraph starts
/// in `text`.
///
/// `match_forms` off: an inflected verb or adjective is a word of its own,
/// known only if that form is (or it is written as in the dictionary).
#[allow(clippy::too_many_arguments)]
pub fn highlight_korean_morphemes(
    text: &str,
    base_byte: usize,
    morphemes: &[Morpheme],
    knowledge: &Knowledge,
    names: &Names,
    match_forms: bool,
    show: impl Fn(Status) -> bool,
    out: &mut Vec<HighlightMark>,
) {
    for (i, token) in morphemes.iter().enumerate() {
        let Some(lemma) = token.lemma() else {
            continue;
        };
        let start = base_byte + token.bytes.start;
        let end = base_byte + token.bytes.end;
        if start >= end || out.last().is_some_and(|s| start < s.end) {
            continue;
        }
        if names.is_name(&lemma) {
            continue;
        }
        let st = if match_forms || !token.tag.starts_with('V') {
            knowledge.word(&lemma)
        } else {
            korean_form_status(text, base_byte, morphemes, i, &lemma, knowledge)
        };
        if show(st) {
            out.push(HighlightMark {
                start,
                end,
                status: st,
            });
        }
    }
}

/// The status of the verb or adjective at `morphemes[i]` as the text writes
/// it. The popup marks the longest text a dictionary matched, which may stop
/// before a last ending or run on into a particle, so each of those counts.
fn korean_form_status(
    text: &str,
    base: usize,
    morphemes: &[Morpheme],
    i: usize,
    lemma: &str,
    knowledge: &Knowledge,
) -> Status {
    let start = morphemes[i].bytes.start;
    let mut end = morphemes[i].bytes.end;
    let mut st = Status::NotInAnki;
    let mut form = |end: usize| {
        if let Some(w) = text.get(base + start..base + end) {
            st = st.max(knowledge.word(if w.starts_with(lemma) { lemma } else { w }));
        }
    };
    let mut endings = false;
    for t in &morphemes[i + 1..] {
        if !t.grammar() || t.bytes.start > end {
            break;
        }
        endings = true;
        end = end.max(t.bytes.end);
        form(end);
    }
    if !endings {
        form(end);
    }
    st
}

/// Korean highlights without Kiwi: contiguous Hangul/Hanja runs matched via
/// [`Knowledge::word_form_matching`] (particles, plural `-들`, copula, and
/// predicate deinflection when `match_forms` is on). Caches status per unique
/// eojeol across the chapter.
pub fn highlight_korean_fallback(
    text: &str,
    knowledge: &Knowledge,
    names: &Names,
    include_hanja: bool,
    match_forms: bool,
    show: impl Fn(Status) -> bool,
) -> Vec<HighlightMark> {
    let mut out = Vec::new();
    let mut cache: HashMap<&str, Option<Status>> = HashMap::new();
    let is_w = |c: char| is_hangul_syllable(c) || (include_hanja && is_han(c));
    let mut start: Option<usize> = None;
    for (bi, ch) in text.char_indices() {
        if is_w(ch) {
            start.get_or_insert(bi);
        } else if let Some(s0) = start.take() {
            push_korean_fallback_word(
                text,
                s0,
                bi,
                knowledge,
                names,
                match_forms,
                &mut cache,
                &show,
                &mut out,
            );
        }
    }
    if let Some(s0) = start {
        push_korean_fallback_word(
            text,
            s0,
            text.len(),
            knowledge,
            names,
            match_forms,
            &mut cache,
            &show,
            &mut out,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn push_korean_fallback_word<'a>(
    text: &'a str,
    start: usize,
    end: usize,
    knowledge: &Knowledge,
    names: &Names,
    match_forms: bool,
    cache: &mut HashMap<&'a str, Option<Status>>,
    show: &impl Fn(Status) -> bool,
    out: &mut Vec<HighlightMark>,
) {
    let word = &text[start..end];
    if word.is_empty() {
        return;
    }
    let st = *cache.entry(word).or_insert_with(|| {
        if names.is_korean_name_form(word) {
            None
        } else {
            Some(knowledge.word_form_matching(word, match_forms))
        }
    });
    if let Some(st) = st
        && show(st)
        && end > start
    {
        out.push(HighlightMark {
            start,
            end,
            status: st,
        });
    }
}

/// Highlight Japanese Sudachi mode-B units by their analysis lemma key
/// (`食べていた → 食べる`), extending each verb/adjective highlight across
/// attached inflection auxiliaries and skipping proper names, grammar,
/// numbers, foreign tokens, symbols, and user-forced names.
///
/// `match_forms` off: an inflected verb or adjective is a word of its own,
/// known only if that form is (or it is written as in the dictionary).
pub fn highlight_japanese_units(
    units: &[&JaUnit],
    knowledge: &Knowledge,
    names: &Names,
    match_forms: bool,
    show: impl Fn(Status) -> bool,
) -> Vec<HighlightMark> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        let mut j = i + 1;
        if matches!(u.pos.first().map(String::as_str), Some("動詞" | "形容詞")) {
            while j < units.len() && continues_inflection(units[j - 1], units[j]) {
                j += 1;
            }
        }
        if matches!(u.kind(), JaKind::Word)
            && !(i > 0 && continues_inflection(units[i - 1], u))
            && !names.is_name(&u.surface)
            && !names.is_name(u.key())
        {
            let start = u.bytes.start;
            let end = units[j - 1].bytes.end;
            let inflects = matches!(u.pos.first().map(String::as_str), Some("動詞" | "形容詞"));
            let st = if match_forms || !inflects || (j == i + 1 && u.surface == u.dictionary_form) {
                knowledge.word(u.key())
            } else {
                // Any length of it: the popup's match may stop before the end.
                let mut form = String::new();
                units[i..j]
                    .iter()
                    .map(|u| {
                        form.push_str(&u.surface);
                        knowledge.word(&form)
                    })
                    .max()
                    .unwrap_or(Status::NotInAnki)
            };
            if show(st) && end > start {
                out.push(HighlightMark {
                    start,
                    end,
                    status: st,
                });
            }
        }
        i = j;
    }
    out
}

/// Convert sorted, non-overlapping UTF-8 [`HighlightMark`]s to UTF-16
/// `(start, end, status)` spans in a single linear pass over `text`.
pub fn marks_to_utf16(text: &str, marks: &[HighlightMark]) -> Vec<(u32, u32, Status)> {
    if marks.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(marks.len());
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
    for m in marks {
        let s = advance_to(m.start);
        let e = advance_to(m.end);
        if e > s {
            out.push((s, e, m.status));
        }
    }
    out
}

/// Contiguous Han runs of `text` with their UTF-8 byte start.
fn han_runs(text: &str) -> Vec<(&str, usize)> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (b, c) in text.char_indices() {
        if is_han(c) {
            start.get_or_insert(b);
        } else if let Some(sb) = start.take() {
            runs.push((&text[sb..b], sb));
        }
    }
    if let Some(sb) = start {
        runs.push((&text[sb..], sb));
    }
    runs
}

/// Single Han run containing UTF-8 `byte_offset`, stopping as soon as it ends.
fn han_run_at_byte(text: &str, byte_offset: usize) -> Option<(&str, usize)> {
    let mut start: Option<usize> = None;
    for (b, c) in text.char_indices() {
        if is_han(c) {
            start.get_or_insert(b);
        } else if let Some(sb) = start.take() {
            if byte_offset >= sb && byte_offset < b {
                return Some((&text[sb..b], sb));
            }
            if b > byte_offset {
                return None;
            }
        } else if b > byte_offset {
            return None;
        }
    }
    start
        .filter(|&sb| byte_offset >= sb && byte_offset < text.len())
        .map(|sb| (&text[sb..], sb))
}

/// Single Han run containing UTF-16 `utf16_offset`: `(slice, byte_start, u16_start)`.
fn han_run_at_utf16(text: &str, utf16_offset: u32) -> Option<(&str, usize, u32)> {
    let mut u16_pos = 0u32;
    let mut start: Option<(usize, u32)> = None;
    for (b, c) in text.char_indices() {
        let next_u16 = u16_pos + c.len_utf16() as u32;
        if is_han(c) {
            start.get_or_insert((b, u16_pos));
        } else if let Some((sb, su)) = start.take() {
            if utf16_offset >= su && utf16_offset < u16_pos {
                return Some((&text[sb..b], sb, su));
            }
            if u16_pos > utf16_offset {
                return None;
            }
        } else if u16_pos > utf16_offset {
            return None;
        }
        u16_pos = next_u16;
    }
    start
        .filter(|&(_, su)| utf16_offset >= su && utf16_offset < u16_pos)
        .map(|(sb, su)| (&text[sb..], sb, su))
}

/// Reader word highlights for English, German, French, and Spanish text (E4).
///
/// - Splits multi-paragraph chapter text (`\0` / `\n`) so every paragraph starts a
///   fresh sentence context and German separable verbs never pair across paragraphs.
/// - Pairs German separable verbs (`ruft … an` → `anrufen`) so BOTH spans
///   receive the knowledge status of the combined lemma.
/// - Credits English US↔UK spelling variants (`color` ↔ `colour`).
/// - Keeps spelled-out numbers (`deux`, `trois`, `six`) and only skips non-alphabetic
///   tokens and explicit names (`names`), never suppressing words on POS-tagger `Propn`.
/// - `match_forms` off: a form other than the dictionary's (`regardait`, `houses`) is a
///   word of its own. A separable verb written apart still goes by its lemma.
pub fn highlight_european(
    lang: hanstat_reading_core::lang::Lang,
    text: &str,
    knowledge: &Knowledge,
    names: &Names,
    match_forms: bool,
    show: impl Fn(Status) -> bool,
) -> Vec<HighlightMark> {
    if text.is_empty() || !lang.is_latin() {
        return Vec::new();
    }
    let forced = rustc_hash::FxHashSet::default();
    let mut out = Vec::new();
    let mut base = 0usize;
    for seg in text.split(['\0', '\n']) {
        if !seg.is_empty() {
            let toks = crate::european::analyze_paragraph(lang, seg, &forced, None);
            for tok in toks {
                if !tok.surface.chars().any(char::is_alphabetic) {
                    continue;
                }
                let surface_norm =
                    hanstat_reading_core::vocab::normalize_european_list_entry(lang, &tok.surface);
                if tok.is_proper_name
                    || names.is_name(&tok.lemma)
                    || names.is_name(&tok.surface)
                    || (!surface_norm.is_empty() && names.is_name(&surface_norm))
                {
                    continue;
                }
                let form =
                    hanstat_reading_core::vocab::european_form_key(lang, &tok.surface, &tok.lemma);
                if !match_forms
                    && tok.spans.len() == 1
                    && form != tok.lemma
                    && !(lang == hanstat_reading_core::lang::Lang::En
                        && hanstat_reading_core::en::us_uk_variants(&tok.lemma).contains(&form))
                    && !(lang == hanstat_reading_core::lang::Lang::Id
                        && hanstat_reading_core::id::credit_equivalents(&tok.lemma).contains(&form))
                {
                    let st = knowledge.word(&form);
                    if show(st) {
                        out.extend(tok.spans.iter().map(|s| HighlightMark {
                            start: base + s.start,
                            end: base + s.end,
                            status: st,
                        }));
                    }
                    continue;
                }
                let mut st = knowledge.word(&tok.lemma);
                if !surface_norm.is_empty() && surface_norm != tok.lemma {
                    st = st.max(knowledge.word(&surface_norm));
                }
                if lang == hanstat_reading_core::lang::Lang::En {
                    let folded = hanstat_reading_core::en::canonical_spelling_key(&tok.lemma);
                    if folded != tok.lemma {
                        st = st.max(knowledge.word(&folded));
                    }
                    for var in hanstat_reading_core::en::us_uk_variants(&tok.lemma) {
                        st = st.max(knowledge.word(&var));
                    }
                } else if lang == hanstat_reading_core::lang::Lang::Id {
                    for eq in hanstat_reading_core::id::credit_equivalents(&tok.lemma) {
                        st = st.max(knowledge.word(&eq));
                    }
                }
                if show(st) {
                    for span in tok.spans {
                        if span.end > span.start {
                            out.push(HighlightMark {
                                start: base + span.start,
                                end: base + span.end,
                                status: st,
                            });
                        }
                    }
                }
            }
        }
        base += seg.len() + 1;
    }
    out.sort_by_key(|m| (m.start, m.end));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_cutter_names_and_utf16_spans() {
        let text = "Hi，蒋舸没有来。𠀀蒋舸走了。";
        let cutter = ChineseCutter::new(
            SegmenterKind::Jieba,
            &["蒋舸".to_owned()],
            &[],
            None,
            &[],
            Variant::Simplified,
        )
        .unwrap();
        let k = Knowledge::new(true);
        let no_names = Names::default();
        let marks = cutter.highlight(text, &k, &no_names, |s| !s.is_known());
        let u16_spans = marks_to_utf16(text, &marks);

        let u16: Vec<u16> = text.encode_utf16().collect();
        let at = |s: &str| {
            let needle: Vec<u16> = s.encode_utf16().collect();
            u16.windows(needle.len())
                .position(|w| w == needle.as_slice())
                .unwrap() as u32
        };
        let first = at("蒋舸");
        assert!(
            u16_spans
                .iter()
                .any(|&(s, e, _)| s == first && e == first + 2)
        );
        let second = at("𠀀") + 2;
        assert!(
            u16_spans
                .iter()
                .any(|&(s, e, _)| s == second && e == second + 2)
        );
        assert_eq!(
            cutter.word_around_utf16(text, second + 1),
            Some((second, second + 2, "蒋舸".to_owned()))
        );
        assert_eq!(cutter.word_around_utf16(text, 0), None);

        // With 蒋舸 in Names, it is excluded from highlights.
        let names = Names::new(["蒋舸"], true);
        let filtered = cutter.highlight(text, &k, &names, |s| !s.is_known());
        assert!(!filtered.iter().any(|m| &text[m.start..m.end] == "蒋舸"));
    }

    #[test]
    fn jieba_fallback_folds_traditional_and_joins_compounds() {
        let mut k = Knowledge::new(true);
        k.add_listed(["说话"]);
        let names = Names::new(["林黛玉"], true);
        let text = "林黛玉在說話。";
        let marks = highlight_chinese_jieba(text, &k, &names, |s| !s.is_known());
        let words: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(!words.contains(&"林黛玉"));
        assert!(!words.contains(&"說話"));
        assert!(words.contains(&"在"));
    }

    #[test]
    fn korean_morphemes_judge_dictionary_lemmas() {
        // "학교에서 밥을 먹었다" -> 학교 (known), 밥 (unknown), 먹다 (known)
        let text = "학교에서 밥을 먹었다";
        let morphemes = vec![
            Morpheme {
                form: "학교".into(),
                tag: "NNG".into(),
                bytes: 0.."학교".len(),
                sentence: 0,
            },
            Morpheme {
                form: "에서".into(),
                tag: "JKB".into(),
                bytes: "학교".len().."학교에서".len(),
                sentence: 0,
            },
            Morpheme {
                form: "밥".into(),
                tag: "NNG".into(),
                bytes: "학교에서 ".len().."학교에서 밥".len(),
                sentence: 0,
            },
            Morpheme {
                form: "을".into(),
                tag: "JKO".into(),
                bytes: "학교에서 밥".len().."학교에서 밥을".len(),
                sentence: 0,
            },
            Morpheme {
                form: "먹".into(),
                tag: "VV".into(),
                bytes: "학교에서 밥을 ".len().."학교에서 밥을 먹".len(),
                sentence: 0,
            },
            Morpheme {
                form: "었".into(),
                tag: "EP".into(),
                bytes: "학교에서 밥을 먹".len().."학교에서 밥을 먹었".len(),
                sentence: 0,
            },
            Morpheme {
                form: "다".into(),
                tag: "EF".into(),
                bytes: "학교에서 밥을 먹었".len()..text.len(),
                sentence: 0,
            },
        ];
        let marked = |known: &[&str], match_forms: bool| {
            let mut k = Knowledge::new(false);
            k.add_listed(known.iter().copied());
            let mut out = Vec::new();
            highlight_korean_morphemes(
                text,
                0,
                &morphemes,
                &k,
                &Names::default(),
                match_forms,
                |s| !s.is_known(),
                &mut out,
            );
            out.iter()
                .map(|m| text[m.start..m.end].to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(marked(&["학교", "먹다"], true), ["밥"]);
        // Each form on its own: 먹었다 is another word than 먹다, a particle
        // still makes none.
        let apart = marked(&["학교", "먹다"], false);
        assert_eq!(apart.len(), 2);
        assert!(apart[0] == "밥" && apart[1].starts_with('먹'), "{apart:?}");
        assert_eq!(marked(&["학교", "먹었다"], false), ["밥"]);
    }

    #[test]
    fn european_forms_known_by_word_or_each_apart() {
        use hanstat_reading_core::lang::Lang;
        let text = "She went home and they go home.";
        let marked = |match_forms: bool| {
            let mut k = Knowledge::new(false);
            k.add_listed(["go"]);
            highlight_european(Lang::En, text, &k, &Names::default(), match_forms, |s| {
                !s.is_known()
            })
            .iter()
            .map(|m| text[m.start..m.end].to_owned())
            .collect::<Vec<_>>()
        };
        let (on, off) = (marked(true), marked(false));
        assert!(!on.contains(&"went".to_owned()) && !on.contains(&"go".to_owned()));
        assert!(off.contains(&"went".to_owned()) && !off.contains(&"go".to_owned()));
    }

    #[test]
    fn korean_fallback_strips_particles_deinflects_and_skips_names() {
        let mut k = Knowledge::new(false);
        k.add("학교", Status::Mature);
        k.add("먹다", Status::Mature);
        k.add("하다", Status::Mature);
        k.add_listed(["사람", "학생", "춥다"]);
        let names = Names::new(["민지"], false);
        let text = "민지가 학교에 갔고 사람들이 밥을 먹었다. 학생이었다. 추워서. 했읍니다.";

        let marks = highlight_korean_fallback(text, &k, &names, false, true, |s| !s.is_known());
        let words: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(words, vec!["갔고", "밥을"]);

        // With match_forms off, conjugated verbs (먹었다, 추워서, 했읍니다) are highlighted,
        // while noun particles/plurals/copula (학교에, 사람들이, 학생이었다) still match.
        let apart = highlight_korean_fallback(text, &k, &names, false, false, |s| !s.is_known());
        let apart_words: Vec<&str> = apart.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(
            apart_words,
            vec!["갔고", "밥을", "먹었다", "추워서", "했읍니다"]
        );
    }

    #[test]
    fn japanese_highlights_judge_lemma_extend_inflections_and_skip_names() {
        let text = "田中は林檎を食べていた。";
        let off = |sub: &str| {
            let s = text.find(sub).unwrap();
            s..s + sub.len()
        };
        let mk = |surf: &str, pos: &[&str], dict: &str, norm: &str| JaUnit {
            surface: surf.into(),
            bytes: off(surf),
            pos: pos.iter().map(|p| p.to_string()).collect(),
            dictionary_form: dict.into(),
            normalized_form: norm.into(),
            reading: String::new(),
            oov: false,
        };
        let owned = [
            mk(
                "田中",
                &["名詞", "固有名詞", "人名", "姓", "*", "*"],
                "田中",
                "田中",
            ),
            mk("は", &["助詞", "係助詞", "*", "*", "*", "*"], "は", "は"),
            mk(
                "林檎",
                &["名詞", "普通名詞", "一般", "*", "*", "*"],
                "林檎",
                "林檎",
            ),
            mk("を", &["助詞", "格助詞", "*", "*", "*", "*"], "を", "を"),
            mk(
                "食べ",
                &["動詞", "一般", "*", "*", "下一段-バ行", "連用形-一般"],
                "食べる",
                "食べる",
            ),
            mk("て", &["助詞", "接続助詞", "*", "*", "*", "*"], "て", "て"),
            mk(
                "い",
                &["動詞", "非自立可能", "*", "*", "上一段-ア行", "連用形-一般"],
                "いる",
                "居る",
            ),
            mk(
                "た",
                &["助動詞", "*", "*", "*", "助動詞-タ", "終止形-一般"],
                "た",
                "た",
            ),
        ];
        let refs: Vec<&JaUnit> = owned.iter().collect();

        // Unknown 食べる highlights the full inflected span 食べていた; 田中 (name) is skipped.
        let mut k = Knowledge::new(false);
        k.add_listed(["林檎"]);
        let marks = highlight_japanese_units(&refs, &k, &Names::default(), true, |s| !s.is_known());
        let words: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(words, vec!["食べていた"]);

        // Once 食べる is known, neither 食べ nor the attached ていた is highlighted.
        k.add_listed(["食べる"]);
        let marks = highlight_japanese_units(&refs, &k, &Names::default(), true, |s| !s.is_known());
        assert!(marks.is_empty());

        // Each form on its own: 食べていた stays unknown until it is marked.
        let marks =
            highlight_japanese_units(&refs, &k, &Names::default(), false, |s| !s.is_known());
        let words: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        assert_eq!(words, vec!["食べていた"]);
        k.add_listed(["食べていた"]);
        let marks =
            highlight_japanese_units(&refs, &k, &Names::default(), false, |s| !s.is_known());
        assert!(marks.is_empty());
    }

    #[test]
    fn european_highlights_german_split_verbs_and_english_us_uk_variants() {
        use hanstat_reading_core::lang::Lang;
        // German: `ruft … an` highlights both spans when `anrufen` is unknown, and clears both once known.
        let de_text = "Er ruft seine Mutter an.";
        let mut k = Knowledge::new(false);
        k.add_listed(["er", "sein", "Mutter"]);
        let m1 = highlight_european(Lang::De, de_text, &k, &Names::default(), true, |s| {
            !s.is_known()
        });
        let w1: Vec<&str> = m1.iter().map(|m| &de_text[m.start..m.end]).collect();
        assert!(w1.contains(&"ruft") && w1.contains(&"an"), "got {w1:?}");

        k.add_listed(["anrufen"]);
        let m2 = highlight_european(Lang::De, de_text, &k, &Names::default(), true, |s| {
            !s.is_known()
        });
        let w2: Vec<&str> = m2.iter().map(|m| &de_text[m.start..m.end]).collect();
        assert!(!w2.contains(&"ruft") && !w2.contains(&"an"), "got {w2:?}");

        // English: knowing US `"color"` credits UK `"colour"`.
        let en_text = "The colour faded.";
        let mut ke = Knowledge::new(false);
        ke.add_listed(["the", "color"]);
        let me = highlight_european(Lang::En, en_text, &ke, &Names::default(), true, |s| {
            !s.is_known()
        });
        let we: Vec<&str> = me.iter().map(|m| &en_text[m.start..m.end]).collect();
        assert!(
            !we.contains(&"colour"),
            "colour should be credited via color: {we:?}"
        );
    }

    #[test]
    fn european_highlights_match_surface_form_lemma_and_saved_names() {
        use hanstat_reading_core::lang::Lang;
        let text = "Sherlock likes reading books.";
        let names = Names::new(["Sherlock"], false);

        // Surface form ("reading") marked known suppresses highlight even when lemmatized to "read".
        let mut by_surface = Knowledge::new(false);
        by_surface.add_listed(["reading"]);
        let m_surface =
            highlight_european(Lang::En, text, &by_surface, &names, true, |s| !s.is_known());
        let w_surface: Vec<&str> = m_surface.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(
            !w_surface.contains(&"reading"),
            "surface form should be known: {w_surface:?}"
        );
        assert!(
            !w_surface.contains(&"Sherlock"),
            "saved name should be skipped: {w_surface:?}"
        );
        assert!(
            w_surface.contains(&"books"),
            "unknown word should be highlighted: {w_surface:?}"
        );

        // Lemma ("read") marked known also suppresses highlight for inflected surface ("reading").
        let mut by_lemma = Knowledge::new(false);
        by_lemma.add_listed(["read"]);
        let m_lemma =
            highlight_european(Lang::En, text, &by_lemma, &names, true, |s| !s.is_known());
        let w_lemma: Vec<&str> = m_lemma.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(
            !w_lemma.contains(&"reading"),
            "lemma should credit surface form: {w_lemma:?}"
        );
        assert!(
            !w_lemma.contains(&"Sherlock"),
            "saved name should be skipped: {w_lemma:?}"
        );
        assert!(
            w_lemma.contains(&"books"),
            "unknown word should be highlighted: {w_lemma:?}"
        );
    }

    #[test]
    fn spanish_highlights_handle_enclitics_and_proper_names() {
        use hanstat_reading_core::lang::Lang;
        let text = "Sancho estaba diciéndoselo al molino.";
        let names = Names::new(["Sancho"], false);

        // Before knowing "decir", the enclitic form "diciéndoselo" is highlighted; "Sancho" is excluded.
        let mut k = Knowledge::new(false);
        k.add_listed(["estar", "a", "el"]);
        let m1 = highlight_european(Lang::Es, text, &k, &names, true, |s| !s.is_known());
        let w1: Vec<&str> = m1.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(
            !w1.contains(&"Sancho"),
            "proper name should be skipped: {w1:?}"
        );
        assert!(
            w1.contains(&"diciéndoselo"),
            "unknown enclitic should be highlighted: {w1:?}"
        );
        assert!(
            w1.contains(&"molino"),
            "unknown noun should be highlighted: {w1:?}"
        );

        // Knowing lemma "decir" suppresses the highlight on "diciéndoselo".
        k.add_listed(["decir"]);
        let m2 = highlight_european(Lang::Es, text, &k, &names, true, |s| !s.is_known());
        let w2: Vec<&str> = m2.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(
            !w2.contains(&"diciéndoselo"),
            "lemma decir should credit enclitic form: {w2:?}"
        );
        assert!(
            w2.contains(&"molino"),
            "unknown noun should remain highlighted: {w2:?}"
        );
    }

    #[test]
    fn european_highlights_preserve_nul_paragraphs_numbers_and_unlisted_names() {
        use hanstat_reading_core::lang::Lang;
        let text = [
            "Jean et Henri sont deux (2) garçons. Chapitre_1",
            "Puis, Yvonne appelle Paul et Louise, et tous les six vont dans le jardin. Chapitre_15",
            "« Nous avons le temps de jouer trois quarts d'heure, » dit Nicole. Chapitre_15",
            "Alors, Soudain, Maisons ont une voix.",
        ]
        .join("\0");

        // With 0 known words and empty Names, every alphabetic word is highlighted (including
        // names, spelled-out numbers, `Puis`, `Alors`, `Chapitre`, `Soudain`, `voix`), while
        // pure digits like `2`, `1`, `15` are not.
        let empty_k = Knowledge::new(false);
        let empty_names = Names::default();
        let marks = highlight_european(Lang::Fr, &text, &empty_k, &empty_names, true, |s| {
            !s.is_known()
        });
        let words: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        for expected in [
            "Jean", "Henri", "deux", "Chapitre", "Puis", "Yvonne", "Paul", "Louise", "six", "Nous",
            "trois", "Nicole", "Alors", "Soudain", "Maisons", "voix",
        ] {
            assert!(
                words.contains(&expected),
                "expected {expected:?} to be highlighted: {words:?}"
            );
        }
        assert!(!words.contains(&"2") && !words.contains(&"1") && !words.contains(&"15"));

        // Explicit user Names skip only those names; knowing lowercased lemmas credits
        // sentence-initial words even if the POS tagger tags them as Propn.
        let mut k = Knowledge::new(false);
        k.add_listed(["soudain", "maison", "deux"]);
        let names = Names::new(["Jean", "Nicole"], false);
        let marks2 = highlight_european(Lang::Fr, &text, &k, &names, true, |s| !s.is_known());
        let words2: Vec<&str> = marks2.iter().map(|m| &text[m.start..m.end]).collect();
        assert!(!words2.contains(&"Jean") && !words2.contains(&"Nicole"));
        assert!(
            !words2.contains(&"Soudain")
                && !words2.contains(&"Maisons")
                && !words2.contains(&"deux")
        );
        assert!(words2.contains(&"Henri") && words2.contains(&"Puis") && words2.contains(&"Alors"));

        // German separable verbs must not pair across `\0` paragraph boundaries.
        let de = "Er ruft seine Mutter.\0Dann kommt er an.";
        let mut kde = Knowledge::new(false);
        kde.add_listed(["er", "sein", "Mutter", "dann", "kommen", "anrufen"]);
        let mde = highlight_european(Lang::De, de, &kde, &empty_names, true, |s| !s.is_known());
        let wde: Vec<&str> = mde.iter().map(|m| &de[m.start..m.end]).collect();
        assert!(
            wde.contains(&"ruft"),
            "ruft in paragraph 1 must not pair with an in paragraph 2: {wde:?}"
        );
    }

    #[test]
    fn indonesian_highlights_and_baca_membaca_credit() {
        use hanstat_reading_core::lang::Lang;
        let text = "Buku-bukunya dibaca dan kubaca oleh pembaca, lalu bacaan itu terbaca.";
        let mut k = Knowledge::new(false);
        k.add_listed(["baca", "buku", "dan", "oleh", "lalu", "itu"]);
        let names = Names::default();
        let marks = highlight_european(Lang::Id, text, &k, &names, true, |s| !s.is_known());
        let unknown: Vec<&str> = marks.iter().map(|m| &text[m.start..m.end]).collect();
        // `baca` credits `dibaca` and `kubaca`, and `buku` credits `Buku-bukunya`
        assert!(!unknown.contains(&"Buku-bukunya"), "{unknown:?}");
        assert!(!unknown.contains(&"dibaca"), "{unknown:?}");
        assert!(!unknown.contains(&"kubaca"), "{unknown:?}");
        // Derivations stay apart (`pembaca`, `bacaan`, `terbaca` stay unknown!)
        assert!(unknown.contains(&"pembaca"), "{unknown:?}");
        assert!(unknown.contains(&"bacaan"), "{unknown:?}");
        assert!(unknown.contains(&"terbaca"), "{unknown:?}");
    }
}

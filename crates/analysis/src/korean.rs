//! Korean morphology results (Kiwi 0.26.0 CoNg) and how they are counted,
//! shared by the desktop (Kiwi's C API) and Android (Kiwi's Java binding).
//! Both run Kiwi with the options below and hand over each morpheme's form,
//! tag, UTF-16 span and sentence; [`morphemes_from_spans`] maps the spans
//! back to the original UTF-8, including canonically decomposed Hangul.

use crate::analyze::{SectionStats, class_index};
use hanstat_reading_core::chars::{self, Class};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// `kiwi_builder_init` options: integrate allomorphs and load the default,
/// typo and multi-word dictionaries, as the desktop has always built it.
pub const BUILD_OPTIONS: i32 = 0x40f;
/// Analysis match options: default normalization and joined derivational
/// affixes except JOIN_NOUN_SUFFIX (0x40000), which also glues the plural
/// suffix -들 onto nouns (애들, 사람들); derivational NNG+XSN pairs are
/// rejoined by [`join_derivational_noun_suffixes`] without -들.
pub const MATCH_OPTIONS: i32 = 0x81003f | 0x003a0000;
/// User words (names and terms) are added as proper nouns with this score.
pub const USER_WORD_TAG: &str = "NNP";
pub const USER_WORD_SCORE: f32 = 10.0;
/// `kiwi_builder_build` typo cost threshold.
pub const TYPO_COST_THRESHOLD: f32 = 2.5;

#[derive(Debug)]
pub struct Morpheme {
    pub form: String,
    pub tag: String,
    pub bytes: Range<usize>,
    pub sentence: i32,
}

impl Morpheme {
    pub fn lemma(&self) -> Option<String> {
        match self.tag.split('-').next()? {
            "VV" | "VA" | "VX" | "VCP" | "VCN" => Some(format!("{}다", self.form)),
            "NNG" | "NNP" | "NNB" | "NP" | "NR" | "MM" | "MAG" | "MAJ" | "IC" | "SH" => {
                Some(self.form.clone())
            }
            _ => None,
        }
    }

    pub fn grammar(&self) -> bool {
        self.tag.starts_with(['J', 'E'])
    }
}

/// Where the word whose morpheme is `tokens[i]` ends, in bytes: after the
/// endings attached to it (뽀뽀하 + 었 + 다: the whole 뽀뽀했다).
pub fn inflected_end(tokens: &[Morpheme], i: usize) -> usize {
    let mut end = tokens[i].bytes.end;
    for t in &tokens[i + 1..] {
        if !t.tag.starts_with('E') || t.bytes.start > end {
            break;
        }
        end = end.max(t.bytes.end);
    }
    end
}

/// The dictionary form of `word`, analysed as `tokens`, when it is one word
/// with nothing but endings and particles on it (뽀뽀했다 → 뽀뽀하다) and is
/// not written that way already.
pub fn dictionary_form(word: &str, tokens: &[Morpheme]) -> Option<String> {
    let mut lemma = None;
    for t in tokens {
        match t.lemma() {
            Some(l) if lemma.is_none() => lemma = Some(l),
            None if t.grammar() => {}
            _ => return None,
        }
    }
    lemma.filter(|l| l != word)
}

/// The names worth adding to Kiwi as user words: Hangul or Hanja, NFC, sorted and unique.
pub fn user_words(names: &[String]) -> Vec<String> {
    let mut words: Vec<String> = names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty() && n.chars().any(|c| is_syllable(c) || chars::is_han(c)))
        .map(|n| n.nfc().collect::<String>())
        .collect();
    words.sort();
    words.dedup();
    words
}

/// One morpheme as Kiwi reports it: form, tag, start and length in the
/// UTF-16 text of [`mapped_input`], and sentence number.
pub struct RawMorpheme {
    pub form: String,
    pub tag: String,
    pub position: usize,
    pub length: usize,
    pub sentence: i32,
}

/// Morphemes of `text` from Kiwi's output for [`mapped_input`]`(text).0`,
/// with spans in `text`'s bytes and derivational noun suffixes rejoined.
pub fn morphemes_from_spans(
    text: &str,
    raw: impl IntoIterator<Item = RawMorpheme>,
) -> Result<Vec<Morpheme>, String> {
    let (_, starts, ends) = mapped_input(text);
    let tokens = raw
        .into_iter()
        .map(|r| {
            let bytes = starts
                .get(r.position)
                .zip(r.position.checked_add(r.length).and_then(|n| ends.get(n)));
            let Some((&start, &end)) = bytes.filter(|(start, end)| start <= end) else {
                return Err("Kiwi returned a span outside the paragraph".to_owned());
            };
            Ok(Morpheme {
                form: r.form,
                tag: r.tag,
                bytes: start..end,
                sentence: r.sentence,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(join_derivational_noun_suffixes(tokens))
}

/// Re-join derivational noun suffixes (`XSN`) onto an immediately preceding
/// common noun (`NNG`) so dictionary compounds like `선생님`, `과학적`, and
/// `세계화` stay whole, while leaving the plural suffix `-들` separate so
/// `애들` / `사람들` / `선생님들` resolve to their base lemma.
pub fn join_derivational_noun_suffixes(tokens: Vec<Morpheme>) -> Vec<Morpheme> {
    let mut out: Vec<Morpheme> = Vec::with_capacity(tokens.len());
    for token in tokens {
        if token.tag == "XSN"
            && token.form != "들"
            && let Some(prev) = out.last_mut()
            && prev.tag == "NNG"
            && prev.sentence == token.sentence
            && prev.bytes.end == token.bytes.start
        {
            prev.form.push_str(&token.form);
            prev.bytes.end = token.bytes.end;
            continue;
        }
        out.push(token);
    }
    out
}

pub use hanstat_reading_core::chars::is_hangul_syllable as is_syllable;
use hanstat_reading_core::vocab::{self, Curriculum};

pub const LEVELS: [u8; 6] = [1, 2, 3, 4, 5, 6];

/// The bundled NIKL graded list as (level, lemma), shared with Android
/// (`hanstat_reading_core::vocab`).
pub fn curriculum_words() -> impl Iterator<Item = (u8, &'static str)> {
    vocab::entries(Curriculum::Korean).iter().copied()
}

/// The lowest level `lemma` is listed at.
pub fn curriculum_level(lemma: &str) -> Option<u8> {
    vocab::word_level(Curriculum::Korean, lemma)
}

/// A Kiwi grammar form as a learner reads it: lone final consonants (ᆫ,
/// U+11A8…U+11C2) as the compatibility jamo (ㄴ), endings hyphenated as in
/// textbooks (-었-, -다, -ㄴ). Same rule as Android's `grammarForm`.
pub fn grammar_form(form: &str, tag: &str) -> String {
    const FINALS: [char; 27] = [
        'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ',
        'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    let shown: String = form
        .chars()
        .map(|c| match c {
            '\u{11A8}'..='\u{11C2}' => FINALS[c as usize - 0x11A8],
            _ => c,
        })
        .collect();
    let tag = tag.strip_suffix("-I").unwrap_or(tag);
    if tag == "EP" {
        format!("-{shown}-")
    } else if tag.starts_with('E') {
        format!("-{shown}")
    } else {
        shown
    }
}

pub fn grammar_level(form: &str, tag: &str) -> Option<u8> {
    use std::collections::HashMap;
    use std::sync::LazyLock;
    static FORMS: LazyLock<HashMap<(bool, &'static str), u8>> = LazyLock::new(|| {
        let mut forms = HashMap::new();
        for line in include_str!("../../../data/Korean-curriculum-grammar.tsv").lines() {
            let mut columns = line.split('\t');
            let Some(level) = columns.next().and_then(|v| v.parse::<u8>().ok()) else {
                continue;
            };
            let particle = columns.next() == Some("조사");
            for entry in columns {
                for form in entry.split(',') {
                    let form = form
                        .trim()
                        .trim_start_matches('-')
                        .trim_end_matches(['-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
                    if !form.is_empty() {
                        forms
                            .entry((particle, form))
                            .and_modify(|l: &mut u8| *l = (*l).min(level))
                            .or_insert(level);
                    }
                }
            }
        }
        forms
    });
    FORMS
        .get(&(tag.starts_with('J'), form.trim_start_matches('-')))
        .copied()
}

/// Common multiword curriculum constructions recognized on adjacent morphemes
/// within a sentence. Match attached endings by POS and allow their allomorphs.
pub fn constructions(tokens: &[Morpheme]) -> impl Iterator<Item = &'static str> + '_ {
    let m =
        |token: &Morpheme, stem: &str, tag: &str| token.form == stem && token.tag.starts_with(tag);
    tokens.iter().enumerate().filter_map(move |(i, a)| {
        let b = tokens.get(i + 1).filter(|b| a.sentence == b.sentence)?;
        let c = tokens.get(i + 2).filter(|c| a.sentence == c.sentence);
        if m(a, "고", "EC") && m(b, "싶", "VX") {
            Some("-고 싶다")
        } else if a.tag == "EC"
            && matches!(a.form.as_str(), "어야" | "아야" | "여야")
            && (m(b, "되", "VV") || m(b, "하", "VV") || m(b, "하", "VX"))
        {
            Some("-어야 되다")
        } else if a.tag == "ETM"
            && matches!(a.form.as_str(), "을" | "ᆯ")
            && m(b, "수", "NNB")
            && c.is_some_and(|c| m(c, "있", "VA") || m(c, "없", "VA"))
        {
            Some("-을 수 있다")
        } else if a.tag == "ETM" && m(b, "것", "NNB") && c.is_some_and(|c| m(c, "같", "VA")) {
            Some("-는 것 같다")
        } else {
            None
        }
    })
}

/// Source extent of each normalized UTF-16 boundary. Within a grapheme a
/// token projects onto the whole original grapheme, never half a surrogate.
pub fn mapped_input(text: &str) -> (Vec<u16>, Vec<usize>, Vec<usize>) {
    let mut utf16 = Vec::new();
    let mut starts = Vec::new();
    let mut ends = vec![0];
    for (offset, g) in text.grapheme_indices(true) {
        for c in g.nfc() {
            let mut units = [0; 2];
            for &mut unit in c.encode_utf16(&mut units) {
                utf16.push(if unit == 0 { 0xfffd } else { unit });
                starts.push(offset);
                ends.push(offset + g.len());
            }
        }
    }
    starts.push(text.len());
    utf16.push(0);
    (utf16, starts, ends)
}

/// Kiwi can carry Hanja after sentence punctuation into the previous
/// sentence. Put a whitespace-separated Hanja run and its particles back
/// with the following sentence when the model split between them.
pub fn sentence_starts(text: &str, tokens: &[Morpheme]) -> Vec<usize> {
    let mut starts = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if i == 0 || tokens[i - 1].sentence != token.sentence {
            let mut start = token.bytes.start;
            if let Some(prev) = i.checked_sub(1).and_then(|j| tokens.get(j))
                && prev.tag == "SH"
                && prev.bytes.end == start
                && token.grammar()
                && i >= 2
                && tokens[i - 2].tag == "SF"
                && text
                    .get(tokens[i - 2].bytes.end..prev.bytes.start)
                    .is_some_and(|gap| !gap.is_empty() && gap.chars().all(char::is_whitespace))
            {
                start = prev.bytes.start;
            }
            if starts.last().is_none_or(|&old| old < start) {
                starts.push(start);
            }
        }
    }
    starts
}

/// Count one Korean paragraph into `stats`: syllables as characters,
/// lemmas as words, endings and particles as grammar, proper nouns,
/// foreign words and numbers. `tokens` are Kiwi's morphemes of `text`.
pub fn count_paragraph(stats: &mut SectionStats, text: &str, tokens: Vec<Morpheme>) {
    for c in text.nfc() {
        if is_syllable(c) {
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
    if tokens.iter().any(|token| token.lemma().is_some()) {
        stats.paragraphs += 1;
        stats.sentences += sentence_starts(text, &tokens).len() as u64;
    }
    for form in constructions(&tokens) {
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
}

/// Count a Korean book section by section with `analyze` (Kiwi on the
/// platform). `None` when cancelled.
pub fn analyze_korean(
    book: &hanstat_reading_core::extract::Book,
    analyze: &dyn Fn(&str) -> Result<Vec<Morpheme>, String>,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Vec<SectionStats>>, String> {
    let total = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let mut done = 0;
    let mut stats = Vec::with_capacity(book.sections.len());
    for section in &book.sections {
        let mut section_stats = SectionStats::default();
        for paragraph in &section.paragraphs {
            if cancel() {
                return Ok(None);
            }
            let tokens = if paragraph.trim().is_empty() {
                Vec::new()
            } else {
                analyze(paragraph)?
            };
            count_paragraph(&mut section_stats, paragraph, tokens);
            done += 1;
            progress(done, total);
        }
        stats.push(section_stats);
    }
    Ok(Some(stats))
}

/// Lightweight Korean fallback analysis when the Kiwi model has not been downloaded.
/// Counts Hangul syllables, character classes, and splits contiguous Hangul runs as words
/// (matching Android's offline fallback). `None` when cancelled.
pub fn analyze_korean_fallback(
    book: &hanstat_reading_core::extract::Book,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Vec<SectionStats>>, String> {
    let total = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let mut done = 0;
    let mut stats = Vec::with_capacity(book.sections.len());
    for section in &book.sections {
        let mut section_stats = SectionStats::default();
        for paragraph in &section.paragraphs {
            if cancel() {
                return Ok(None);
            }
            count_paragraph_fallback(&mut section_stats, paragraph);
            done += 1;
            progress(done, total);
        }
        stats.push(section_stats);
    }
    Ok(Some(stats))
}

/// Count one Korean paragraph without Kiwi by extracting contiguous Hangul syllable runs.
pub fn count_paragraph_fallback(stats: &mut SectionStats, text: &str) {
    let nfc: String = text.nfc().collect();
    for c in nfc.chars() {
        if is_syllable(c) {
            stats.class_counts[0] += 1;
            *stats.han.entry(c).or_default() += 1;
        } else if chars::is_han(c) {
            stats.hanja += 1;
            stats.class_counts[class_index(Class::Letter)] += 1;
        } else {
            stats.class_counts[class_index(chars::classify(c))] += 1;
        }
    }
    stats.eojeol += nfc
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count() as u64;

    let mut had_word = false;
    let mut iter = nfc.char_indices().peekable();
    while let Some(&(start_b, ch)) = iter.peek() {
        if !is_syllable(ch) {
            iter.next();
            continue;
        }
        let mut end_b = start_b;
        while let Some(&(b, c)) = iter.peek() {
            if !is_syllable(c) {
                break;
            }
            end_b = b + c.len_utf8();
            iter.next();
        }
        let word = &nfc[start_b..end_b];
        *stats.words.entry(word.to_owned()).or_default() += 1;
        had_word = true;
    }
    if had_word {
        stats.paragraphs += 1;
        let sent = nfc
            .chars()
            .filter(|c| matches!(c, '.' | '!' | '?' | '。' | '！' | '？'))
            .count() as u64;
        stats.sentences += sent.max(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_forms_read_like_a_textbook() {
        assert_eq!(grammar_form("었", "EP"), "-었-");
        assert_eq!(grammar_form("다", "EF"), "-다");
        assert_eq!(grammar_form("\u{11AB}", "ETM"), "-ㄴ");
        assert_eq!(grammar_form("\u{11AF}", "ETM-I"), "-ㄹ");
        assert_eq!(grammar_form("이", "JKS"), "이");
        assert_eq!(grammar_form("는 것", "construction"), "는 것");
    }

    #[test]
    fn join_derivational_suffixes_keeps_plural_separate() {
        let m = |form: &str, tag: &str, bytes: Range<usize>, sentence: i32| Morpheme {
            form: form.into(),
            tag: tag.into(),
            bytes,
            sentence,
        };
        let joined = join_derivational_noun_suffixes(vec![
            m("애", "NNG", 0..3, 0),
            m("들", "XSN", 3..6, 0),
            m("선생", "NNG", 7..13, 0),
            m("님", "XSN", 13..16, 0),
            m("들", "XSN", 16..19, 0),
            m("민지", "NNP", 20..26, 0),
            m("님", "XSN", 26..29, 0),
            m("과학", "NNG", 30..36, 0),
            m("적", "XSN", 36..39, 0),
        ]);
        let lemmas: Vec<_> = joined
            .iter()
            .filter_map(|t| Some((t.lemma()?, t.bytes.clone())))
            .collect();
        assert_eq!(
            lemmas,
            [
                ("애".into(), 0..3),
                ("선생님".into(), 7..16),
                ("민지".into(), 20..26),
                ("과학적".into(), 30..39),
            ]
        );
    }

    #[test]
    fn korean_fallback_counts_hangul_runs_without_kiwi() {
        let mut stats = SectionStats::default();
        count_paragraph_fallback(&mut stats, "밤이 깊었지만 한 페이지만 더.");
        assert_eq!(stats.class_counts[0], 12);
        assert_eq!(stats.words.get("밤이"), Some(&1));
        assert_eq!(stats.words.get("깊었지만"), Some(&1));
        assert_eq!(stats.words.get("페이지만"), Some(&1));
        assert_eq!(stats.paragraphs, 1);
        assert_eq!(stats.sentences, 1);
    }

    #[test]
    fn user_words_filters_normalizes_and_deduplicates() {
        let nfd: String = "민지".nfd().collect();
        let names = vec![
            "  민지 ".to_owned(),
            nfd,
            "Alice".to_owned(),
            "".to_owned(),
            "韓國".to_owned(),
            "韓國".to_owned(),
        ];
        assert_eq!(user_words(&names), ["韓國", "민지"]);
        let reversed: Vec<String> = names.into_iter().rev().collect();
        assert_eq!(user_words(&reversed), ["韓國", "민지"]);
    }
}

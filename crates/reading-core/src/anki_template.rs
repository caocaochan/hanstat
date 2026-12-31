//! Yomitan-compatible Anki card template markers, field-name guessing,
//! frequency marker slugging, Chinese script resolution, sentence/cloze
//! extraction, harmonic frequency rank, and single-pass template expansion
//! shared by desktop and Android.

use crate::ja::{Accent, morae};
use crate::lang::Lang;
use crate::script::{fold_s2t, fold_t2s};
use std::ops::Range;

/// Standard Yomitan-compatible template markers supported by Anki Card Setup.
pub const ANKI_MARKERS: &[(&str, &str)] = &[
    ("{expression}", "The word, as the dictionary writes it"),
    (
        "{expression-simplified}",
        "The word in Simplified characters (dictionary form or OpenCC)",
    ),
    (
        "{expression-traditional}",
        "The word in Traditional characters (dictionary form or OpenCC)",
    ),
    (
        "{reading}",
        "Pinyin for Chinese, reading or IPA for Korean, kana for Japanese",
    ),
    (
        "{furigana-plain}",
        "Japanese: kanji with readings in brackets, e.g. 食[た]べる",
    ),
    ("{ipa}", "IPA pronunciation from pronunciation dictionaries"),
    (
        "{gender}",
        "German / French / Spanish grammatical gender (m., f., n.)",
    ),
    (
        "{article}",
        "German / French / Spanish definite article (der, die, das, le, la, el)",
    ),
    (
        "{lemma}",
        "The dictionary base form / lemma (same as {expression})",
    ),
    (
        "{inflection-trace}",
        "Deinflection or separable-verb trace (e.g. separable verb: ruft … an)",
    ),
    (
        "{pitch-accent-positions}",
        "Japanese: where the pitch falls, from pitch dictionaries (0 平板)",
    ),
    (
        "{pitch-accent-categories}",
        "Japanese: the accent pattern (heiban, atamadaka, nakadaka, odaka)",
    ),
    ("{main-definition}", "The first dictionary's definitions"),
    ("{glossary}", "Every dictionary's definitions"),
    (
        "{glossary-first}",
        "The first dictionary's definitions (same as {main-definition})",
    ),
    (
        "{glossary-brief}",
        "Brief first gloss from the first dictionary",
    ),
    (
        "{sentence}",
        "The book's sentence with the looked-up word in bold",
    ),
    ("{cloze-prefix}", "The sentence before the word"),
    ("{cloze-body}", "The word as the book writes it"),
    ("{cloze-suffix}", "The sentence after the word"),
    ("{document-title}", "The book's title"),
    ("{frequencies}", "The frequency lists' ranks, as a list"),
    (
        "{frequency-harmonic-rank}",
        "Combined harmonic mean frequency rank for sorting (9999999 if none)",
    ),
    (
        "{audio}",
        "The word, spoken by the Read Aloud voice (empty if none set up)",
    ),
    (
        "{sentence-audio}",
        "The sentence, from downloaded DuChinese/book audio or the Read Aloud voice",
    ),
    (
        "{screenshot}",
        "Picture of the comic panel (empty in books)",
    ),
    (
        "{popup-selection-text}",
        "Empty placeholder (Yomitan compatibility)",
    ),
];

/// Guess a Yomitan / Lapis default template for a note type field name.
pub fn default_field_template(field: &str, first: bool) -> &'static str {
    let exact: &[(&str, &str)] = &[
        ("Expression", "{expression}"),
        ("ExpressionFurigana", "{furigana-plain}"),
        ("ExpressionReading", "{reading}"),
        ("ExpressionAudio", "{audio}"),
        ("SentenceAudio", "{sentence-audio}"),
        ("SelectionText", "{popup-selection-text}"),
        ("MainDefinition", "{main-definition}"),
        (
            "Sentence",
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
        ),
        ("Picture", "{screenshot}"),
        ("Glossary", "{glossary}"),
        ("Frequency", "{frequencies}"),
        ("FreqSort", "{frequency-harmonic-rank}"),
        ("MiscInfo", "{document-title}"),
    ];
    if let Some((_, t)) = exact.iter().find(|(f, _)| f.eq_ignore_ascii_case(field)) {
        return t;
    }
    let low: String = field
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match low.as_str() {
        "expression" => "{expression}",
        "expressionfurigana" | "furigana" => "{furigana-plain}",
        "expressionreading" => "{reading}",
        "expressionaudio" => "{audio}",
        "selectiontext" => "{popup-selection-text}",
        "maindefinition" => "{main-definition}",
        "sentence" => "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
        "picture" => "{screenshot}",
        "glossary" => "{glossary}",
        "frequency" => "{frequencies}",
        "freqsort" => "{frequency-harmonic-rank}",
        "miscinfo" => "{document-title}",
        "simplified" => "{expression-simplified}",
        "traditional" => "{expression-traditional}",
        "word" | "term" | "vocab" | "vocabulary" | "hanzi" | "front" | "key" | "targetword" => {
            "{expression}"
        }
        "reading" | "pinyin" | "wordreading" => "{reading}",
        "ipa" | "pronunciation" => "{ipa}",
        "pitch" | "pitchaccent" | "accent" | "pitchposition" => "{pitch-accent-positions}",
        "pitchpattern" | "pitchcategory" | "accentpattern" => "{pitch-accent-categories}",
        "definition" | "meaning" | "meanings" | "english" | "back" | "gloss" => "{main-definition}",
        "definitions" | "glossaries" => "{glossary}",
        "example" | "examplesentence" | "context" => {
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
        }
        "sentenceaudio" | "exampleaudio" => "{sentence-audio}",
        "audio" | "wordaudio" | "vocabaudio" => "{audio}",
        "frequencysort" => "{frequency-harmonic-rank}",
        "frequencies" => "{frequencies}",
        "source" | "book" => "{document-title}",
        _ if first => "{expression}",
        _ => "",
    }
}

/// Slug for `{single-frequency-NAME}`: lowercase, each run of non-alphanumeric
/// characters collapsed to `-`.
pub fn freq_marker_name(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Resolve `(simplified, traditional)` forms for `{expression-simplified}` and
/// `{expression-traditional}`, preferring dictionary-listed forms when present
/// and falling back to OpenCC conversion.
pub fn resolve_scripts(word: &str, forms: &[String], lang: Lang) -> (String, String) {
    if !lang.is_zh() || word.trim().is_empty() {
        return (word.to_owned(), word.to_owned());
    }
    let word_simp = fold_t2s(word);
    let word_trad = fold_s2t(word);
    let mut named_simp: Option<String> = None;
    let mut named_trad: Option<String> = None;
    for form in forms {
        let f = form.trim();
        if f.is_empty() {
            continue;
        }
        let f_simp = fold_t2s(f);
        let f_trad = fold_s2t(f);
        if named_simp.is_none() && f == f_simp && f != f_trad {
            named_simp = Some(f.to_owned());
        }
        if named_trad.is_none() && f == f_trad && f != f_simp {
            named_trad = Some(f.to_owned());
        }
    }
    (
        named_simp.unwrap_or(word_simp),
        named_trad.unwrap_or(word_trad),
    )
}

// ---------------------------------------------------------------------------
// Harmonic frequency rank
// ---------------------------------------------------------------------------

/// Harmonic mean of positive frequency ranks (floored with reciprocal-roundoff guard).
pub fn harmonic_rank(ranks: impl Iterator<Item = i64>) -> Option<i64> {
    let mut count = 0usize;
    let mut reciprocal_sum = 0.0f64;
    for rank in ranks.filter(|&v| v > 0) {
        count += 1;
        reciprocal_sum += 1.0 / rank as f64;
    }
    if count == 0 {
        return None;
    }
    let mean = count as f64 / reciprocal_sum;
    Some((mean + mean * f64::EPSILON * count as f64).floor() as i64)
}

/// Full frequency-list data for a headword group (all values + numeric ranks for Anki).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiFreqEntry {
    pub dict_title: String,
    /// `(display, numeric_rank)` pairs in dictionary order.
    pub values: Vec<(String, i64)>,
}

/// Harmonic mean across frequency dictionaries, giving each dictionary one vote
/// using its first positive (`> 0`) numeric rank.
pub fn harmonic_rank_for_entries(freqs: &[AnkiFreqEntry]) -> Option<i64> {
    harmonic_rank(
        freqs
            .iter()
            .filter_map(|entry| entry.values.iter().find(|(_, v)| *v > 0).map(|(_, v)| *v)),
    )
}

// ---------------------------------------------------------------------------
// Sentence & cloze extraction (UTF-8 and UTF-16)
// ---------------------------------------------------------------------------

/// Surrounding sentence split into `(prefix, body, suffix)` around the exact looked-up word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiSentenceCloze {
    pub prefix: String,
    pub body: String,
    pub suffix: String,
    /// UTF-8 byte range of `prefix + body + suffix` inside the source paragraph (when known).
    pub sentence_byte_range: Option<Range<usize>>,
    /// Pre-formatted HTML sentence with multiple bolded spans (e.g. German separable verb
    /// `Er <b>ruft</b> seine Mutter <b>an</b>.` or English phrasal verb `She <b>picked</b> it <b>up</b>.`).
    pub multi_span_html: Option<String>,
}

impl AnkiSentenceCloze {
    pub fn full(&self) -> String {
        let mut s = String::with_capacity(self.prefix.len() + self.body.len() + self.suffix.len());
        s.push_str(&self.prefix);
        s.push_str(&self.body);
        s.push_str(&self.suffix);
        s
    }
}

fn is_sentence_end_punct(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

fn is_sentence_closer(c: char) -> bool {
    matches!(
        c,
        '」' | '』' | '”' | '’' | '）' | ')' | '》' | '】' | '〉' | '"' | '\''
    )
}

fn matching_closer(open: char) -> Option<char> {
    Some(match open {
        '「' => '」',
        '『' => '』',
        '“' => '”',
        '‘' => '’',
        '«' => '»',
        '¿' => '?',
        '¡' => '!',
        '（' => '）',
        '(' => ')',
        '《' => '》',
        '【' => '】',
        '〈' => '〉',
        _ => return None,
    })
}

fn sentence_end_char_idx(chars: &[char], at: usize, western_punct: bool) -> Option<usize> {
    let c = chars[at];
    let western = western_punct && matches!(c, '.' | '?' | '!');
    if !is_sentence_end_punct(c) && !western {
        return None;
    }
    let end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&ch| {
                is_sentence_end_punct(ch) || is_sentence_closer(ch) || (western_punct && ch == '.')
            })
            .count();
    (!western
        || chars
            .get(end)
            .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
    .then_some(end)
}

/// Extract the exact sentence and `(prefix, body, suffix)` cloze around `word` at `byte_start`
/// inside `paragraph`, matching CJK, Korean, and Latin sentence boundaries, closing quotes,
/// and trimming unmatched opening/closing quotes.
fn extract_surrounding_cloze_inner(
    paragraph: &str,
    byte_start: Option<usize>,
    word: &str,
    western_punct: bool,
) -> AnkiSentenceCloze {
    if paragraph.trim().is_empty() {
        return AnkiSentenceCloze {
            body: word.to_owned(),
            ..Default::default()
        };
    }

    let pos_byte = byte_start
        .filter(|&b| b <= paragraph.len() && paragraph.is_char_boundary(b))
        .and_then(|b| {
            if !word.is_empty() && paragraph[b..].starts_with(word) {
                Some(b)
            } else if !word.is_empty() {
                let win_lo = paragraph[..b]
                    .char_indices()
                    .rev()
                    .nth(3)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                paragraph[win_lo..]
                    .find(word)
                    .map(|rel| win_lo + rel)
                    .or_else(|| paragraph.find(word))
            } else {
                Some(b)
            }
        })
        .or_else(|| (!word.is_empty()).then(|| paragraph.find(word)).flatten());

    let Some(pos_byte) = pos_byte else {
        let trimmed = paragraph.trim();
        let excerpt: String = trimmed.chars().take(150).collect();
        return AnkiSentenceCloze {
            prefix: excerpt,
            body: String::new(),
            suffix: String::new(),
            sentence_byte_range: None,
            multi_span_html: None,
        };
    };

    let char_starts: Vec<(usize, char)> = paragraph.char_indices().collect();
    let chars: Vec<char> = char_starts.iter().map(|(_, c)| *c).collect();
    let src = char_starts
        .binary_search_by_key(&pos_byte, |(b, _)| *b)
        .unwrap_or(0);
    let word_chars = word.chars().count();
    let side = 150usize;
    let is_block = |c: char| c == '\0' || c == '\n' || c == '\r';

    let mut start = src;
    while start > 0 && src - start < side {
        let c = chars[start - 1];
        if is_block(c)
            || if western_punct {
                sentence_end_char_idx(&chars, start - 1, true).is_some_and(|e| e <= src)
            } else {
                is_sentence_end_punct(c)
            }
        {
            break;
        }
        start -= 1;
    }
    while start < src && is_sentence_closer(chars[start]) {
        start += 1;
    }

    let mut end = (src + word_chars).min(chars.len());
    while end < chars.len() && end - src < side {
        let c = chars[end];
        if is_block(c) {
            break;
        }
        if let Some(boundary) = sentence_end_char_idx(&chars, end, western_punct) {
            end = boundary;
            break;
        }
        end += 1;
    }

    while start < src && chars[start].is_whitespace() {
        start += 1;
    }
    while end > (src + word_chars).min(chars.len()) && chars[end - 1].is_whitespace() {
        end -= 1;
    }

    // Trim unmatched opening quote before the word / unmatched closing quote after it.
    let rel_src = src.saturating_sub(start);
    let slice_chars = &chars[start..end];
    let mut trim_lead = 0usize;
    if let Some(i) = (0..rel_src).rev().find(|&i| {
        matching_closer(slice_chars[i]).is_some_and(|close| !slice_chars[i + 1..].contains(&close))
    }) {
        trim_lead = i + 1;
    }
    start += trim_lead;
    let slice_chars = &chars[start..end];
    let rel_after = (src + word_chars)
        .saturating_sub(start)
        .min(slice_chars.len());
    if let Some(i) = (rel_after..slice_chars.len()).find(|&i| {
        let c = slice_chars[i];
        is_sentence_closer(c)
            && !matches!(c, '"' | '\'')
            && !slice_chars[..i]
                .iter()
                .any(|&o| matching_closer(o) == Some(c))
    }) {
        end = start + i;
    }

    let byte_of = |ci: usize| -> usize {
        char_starts
            .get(ci)
            .map(|(b, _)| *b)
            .unwrap_or(paragraph.len())
    };
    let s_byte = byte_of(start);
    let e_byte = byte_of(end);
    let body_start = pos_byte.clamp(s_byte, e_byte);
    let body_end = (pos_byte + word.len()).clamp(body_start, e_byte);

    AnkiSentenceCloze {
        prefix: paragraph[s_byte..body_start].to_owned(),
        body: paragraph[body_start..body_end].to_owned(),
        suffix: paragraph[body_end..e_byte].to_owned(),
        sentence_byte_range: (s_byte < e_byte).then_some(s_byte..e_byte),
        multi_span_html: None,
    }
}

/// Format `paragraph[sentence_range]` as Anki HTML bolding every span in `spans`
/// that lies within `sentence_range` (used for split German separable verbs and
/// English separable phrasal verbs).
pub fn format_multi_span_sentence(
    paragraph: &str,
    sentence_range: Range<usize>,
    spans: &[Range<usize>],
) -> Option<String> {
    let mut clipped: Vec<Range<usize>> = spans
        .iter()
        .filter_map(|r| {
            let s = r.start.max(sentence_range.start);
            let e = r.end.min(sentence_range.end);
            (s < e && paragraph.is_char_boundary(s) && paragraph.is_char_boundary(e))
                .then_some(s..e)
        })
        .collect();
    clipped.sort_by_key(|r| r.start);
    if clipped.len() < 2 {
        return None;
    }
    let mut html = String::with_capacity(sentence_range.len() + clipped.len() * 8);
    let mut cursor = sentence_range.start;
    for r in clipped {
        if r.start < cursor {
            continue;
        }
        html.push_str(&escape_anki_html(&paragraph[cursor..r.start]));
        html.push_str("<b>");
        html.push_str(&escape_anki_html(&paragraph[r.start..r.end]));
        html.push_str("</b>");
        cursor = r.end;
    }
    html.push_str(&escape_anki_html(&paragraph[cursor..sentence_range.end]));
    Some(html)
}

/// Language-aware surrounding sentence cloze extraction supporting CJK, Korean,
/// English, German, French, and multi-span bolding for split verbs.
pub fn extract_surrounding_cloze_for_lang(
    paragraph: &str,
    byte_start: Option<usize>,
    word: &str,
    lang: Lang,
    extra_spans: &[Range<usize>],
) -> AnkiSentenceCloze {
    let western = lang.is_ko() || lang.is_latin();
    let mut cloze = extract_surrounding_cloze_inner(paragraph, byte_start, word, western);
    if let Some(srange) = cloze.sentence_byte_range.clone()
        && extra_spans.len() >= 2
    {
        cloze.multi_span_html = format_multi_span_sentence(paragraph, srange, extra_spans);
    }
    cloze
}

/// UTF-16 offset + Unicode scalar `match_chars` version of [`extract_surrounding_cloze_for_lang`]
/// (used by Android/Kotlin callers so surrogate pairs and `matched_length` in Unicode chars
/// are never mixed with UTF-16 code units).
pub fn extract_surrounding_cloze_utf16_for_lang(
    paragraph: &str,
    utf16_offset: usize,
    match_chars: usize,
    fallback_word: &str,
    lang: Lang,
) -> AnkiSentenceCloze {
    if paragraph.trim().is_empty() {
        return AnkiSentenceCloze {
            body: fallback_word.to_owned(),
            ..Default::default()
        };
    }
    let mut cur_u16 = 0usize;
    let mut byte_pos = paragraph.len();
    for (b, ch) in paragraph.char_indices() {
        if cur_u16 >= utf16_offset {
            byte_pos = b;
            break;
        }
        cur_u16 += ch.len_utf16();
    }
    let target_word: String = if match_chars > 0 && byte_pos < paragraph.len() {
        paragraph[byte_pos..].chars().take(match_chars).collect()
    } else if !fallback_word.is_empty() {
        fallback_word.to_owned()
    } else {
        String::new()
    };
    let mut cloze =
        extract_surrounding_cloze_for_lang(paragraph, Some(byte_pos), &target_word, lang, &[]);
    if cloze.body.is_empty() && !fallback_word.is_empty() {
        cloze.body = fallback_word.to_owned();
    }
    cloze
}

// ---------------------------------------------------------------------------
// Single-pass Yomitan Anki card template expander
// ---------------------------------------------------------------------------

/// One dictionary's data for Anki card glossary rendering.
#[derive(Clone, Debug, Default)]
pub struct AnkiGlossEntry {
    pub dict_title: String,
    /// Pre-rendered Anki-safe HTML fragments per glossary entry (produced by `dict::sc::glossary_for_anki`),
    /// parallel to `gloss_tags`.
    pub html_glossaries: Vec<String>,
    pub gloss_tags: Vec<String>,
    /// Plain-text fallback lines (when structured HTML is unavailable).
    pub plain_lines: Vec<String>,
    pub plain_brief: String,
}

/// Complete structured data for expanding Yomitan Anki note templates.
#[derive(Clone, Debug, Default)]
pub struct AnkiCardData {
    pub headword: String,
    pub book_word: String,
    pub reading: String,
    /// Pre-aligned Japanese `{furigana-plain}` (e.g. `食[た]べる`), if available.
    pub furigana_plain: Option<String>,
    pub pron: Vec<String>,
    /// Japanese pitch accents (downstep positions).
    pub pitch: Vec<u8>,
    /// German / French grammatical gender abbreviation (`m.`, `f.`, `n.`).
    pub gender: String,
    /// German / French definite article (`der`, `die`, `das`, `le`, `la`).
    pub article: String,
    /// Deinflection / separable-verb trace text (e.g. `separable verb: ruft … an`).
    pub inflection_trace: String,
    pub unlisted: bool,
    pub lang: Lang,
    pub scripts_simp: Option<String>,
    pub scripts_trad: Option<String>,
    pub forms: Vec<String>,
    pub typed_reading: String,
    pub typed_definition: String,
    pub glossaries: Vec<AnkiGlossEntry>,
    pub freqs: Vec<AnkiFreqEntry>,
    pub cloze: AnkiSentenceCloze,
    pub book_title: String,
}

/// Tags for files in Anki's media folder: `[sound:...]` for `{audio}` and
/// `{sentence-audio}`, `<img ...>` for `{screenshot}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiCardMedia {
    pub word: String,
    pub sentence: String,
    pub picture: String,
}

/// What `{screenshot}` stands for once the picture is in Anki's media folder.
pub fn picture_tag(file: &str) -> String {
    format!("<img src=\"{}\">", escape_anki_html(file))
}

pub fn escape_anki_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

pub fn typed_anki_html(s: &str) -> String {
    escape_anki_html(s.trim())
        .replace("\r\n", "\n")
        .replace('\n', "<br>")
}

/// Strip internal `<a href="?...">` links (turning them into `<span>`) and
/// embedded `<img ...>` tags from Yomitan structured-content HTML before placing
/// it on an Anki card, while keeping external `http://` and `https://` links
/// clickable.
pub fn strip_anki_glossary_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut kept_links: Vec<bool> = Vec::new();
    while !rest.is_empty() {
        let next_a = rest.find("<a href=\"");
        let next_img = rest.find("<img ");
        let next_close_a = rest.find("</a>");
        let earliest = [
            next_a.map(|i| (i, 0u8)),
            next_img.map(|i| (i, 1u8)),
            next_close_a.map(|i| (i, 2u8)),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|&(i, _)| i);
        let Some((idx, kind)) = earliest else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        match kind {
            0 => {
                let after_prefix = &tail["<a href=\"".len()..];
                if let Some(q) = after_prefix.find('"') {
                    let href = &after_prefix[..q];
                    let lower = href.trim().to_ascii_lowercase();
                    if lower.starts_with("https://") || lower.starts_with("http://") {
                        out.push_str("<a href=\"");
                        out.push_str(href);
                        out.push('"');
                        kept_links.push(true);
                    } else {
                        // Internal `<a href="?...">` -> `<span`
                        out.push_str("<span");
                        kept_links.push(false);
                    }
                    rest = &after_prefix[q + 1..];
                } else {
                    out.push_str("<a href=\"");
                    rest = after_prefix;
                }
            }
            1 => {
                // `<img ...>` -> removed
                if let Some(gt) = tail.find('>') {
                    rest = &tail[gt + 1..];
                } else {
                    out.push_str(tail);
                    break;
                }
            }
            _ => {
                if kept_links.pop() == Some(true) {
                    out.push_str("</a>");
                } else {
                    out.push_str("</span>");
                }
                rest = &tail["</a>".len()..];
            }
        }
    }
    out
}

fn is_visible_anki_tag(tag: &str) -> bool {
    !tag.is_empty() && !tag.eq_ignore_ascii_case("non-lemma")
}

fn anki_tag_prefix(extra_tags: &str, title: &str, include_title: bool) -> String {
    let tags: Vec<&str> = extra_tags
        .split_whitespace()
        .filter(|t| is_visible_anki_tag(t))
        .chain(std::iter::once(title).filter(|t| include_title && !t.is_empty()))
        .collect();
    if tags.is_empty() {
        String::new()
    } else {
        format!("<i>({})</i> ", escape_anki_html(&tags.join(", ")))
    }
}

pub fn format_anki_glossary(data: &AnkiCardData, first_only: bool) -> String {
    if data.unlisted {
        return typed_anki_html(&data.typed_definition);
    }
    let slice = if first_only {
        &data.glossaries[..data.glossaries.len().min(1)]
    } else {
        &data.glossaries[..]
    };
    let include_title = !first_only;
    let mut items: Vec<(&str, String)> = Vec::new();
    for entry in slice {
        let title = entry.dict_title.as_str();
        for (idx, html) in entry.html_glossaries.iter().enumerate() {
            if html.trim().is_empty() {
                continue;
            }
            let extra_tags = entry.gloss_tags.get(idx).map(String::as_str).unwrap_or("");
            let prefix = anki_tag_prefix(extra_tags, title, include_title);
            items.push((
                title,
                format!("{prefix}<span>{}</span>", strip_anki_glossary_html(html)),
            ));
        }
        if entry.html_glossaries.is_empty() {
            let lines: Vec<&str> = entry
                .plain_lines
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let body = if lines.len() > 1 {
                let lis: String = lines
                    .iter()
                    .map(|l| format!("<li>{}</li>", escape_anki_html(l)))
                    .collect();
                format!(r#"<ul style="text-align: left;">{lis}</ul>"#)
            } else if let Some(one) = lines.first() {
                escape_anki_html(one)
            } else if !entry.plain_brief.is_empty() {
                escape_anki_html(&entry.plain_brief)
            } else {
                String::new()
            };
            if !body.is_empty() {
                let extra_tags = entry.gloss_tags.first().map(String::as_str).unwrap_or("");
                let prefix = anki_tag_prefix(extra_tags, title, include_title);
                items.push((title, format!("{prefix}<span>{body}</span>")));
            }
        }
    }
    if items.is_empty() {
        return typed_anki_html(&data.typed_definition);
    }
    let mut out = String::from(r#"<div style="text-align: left;" class="yomitan-glossary">"#);
    if items.len() == 1 {
        out.push_str(&format!(
            r#"<div data-dictionary="{}">{}</div>"#,
            escape_anki_html(items[0].0),
            items[0].1
        ));
    } else {
        out.push_str("<ol>");
        for (t, h) in &items {
            out.push_str(&format!(
                r#"<li data-dictionary="{}">{h}</li>"#,
                escape_anki_html(t)
            ));
        }
        out.push_str("</ol>");
    }
    out.push_str("</div>");
    out
}

pub fn resolve_anki_marker(
    name: &str,
    data: &AnkiCardData,
    media: &AnkiCardMedia,
) -> Option<String> {
    let headword = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    Some(match name {
        "expression" => escape_anki_html(headword),
        "expression-simplified" => {
            if !data.lang.is_zh() {
                escape_anki_html(headword)
            } else if let Some(s) = &data.scripts_simp {
                escape_anki_html(s)
            } else {
                let (s, _) = resolve_scripts(headword, &data.forms, data.lang);
                escape_anki_html(&s)
            }
        }
        "expression-traditional" => {
            if !data.lang.is_zh() {
                escape_anki_html(headword)
            } else if let Some(t) = &data.scripts_trad {
                escape_anki_html(t)
            } else {
                let (_, t) = resolve_scripts(headword, &data.forms, data.lang);
                escape_anki_html(&t)
            }
        }
        "furigana-plain" | "furigana" => {
            if let Some(f) = &data.furigana_plain
                && !f.is_empty()
            {
                escape_anki_html(f)
            } else {
                escape_anki_html(headword)
            }
        }
        "reading" => {
            if data.unlisted {
                typed_anki_html(&data.typed_reading)
            } else if data.lang.is_ko() {
                if !data.reading.is_empty() && data.reading != headword {
                    escape_anki_html(&data.reading)
                } else if !data.pron.is_empty() {
                    escape_anki_html(&data.pron.join(" · "))
                } else {
                    String::new()
                }
            } else if !data.reading.is_empty() && data.reading != headword {
                escape_anki_html(&data.reading)
            } else if !data.pron.is_empty() {
                escape_anki_html(&data.pron.join(" · "))
            } else {
                String::new()
            }
        }
        "ipa" | "pronunciation" => escape_anki_html(&data.pron.join(" · ")),
        "gender" => escape_anki_html(&data.gender),
        "article" => escape_anki_html(&data.article),
        "lemma" => escape_anki_html(headword),
        "inflection-trace" => escape_anki_html(&data.inflection_trace),
        "pitch-accent-positions" => data
            .pitch
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", "),
        "pitch-accent-categories" => {
            let reading = if data.reading.is_empty() {
                headword
            } else {
                data.reading.as_str()
            };
            let n = morae(reading).len();
            let mut names: Vec<&str> = Vec::new();
            for &p in &data.pitch {
                let name = Accent::of(p, n).name();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            names.join(", ")
        }
        "glossary" => format_anki_glossary(data, false),
        "glossary-first" | "main-definition" => format_anki_glossary(data, true),
        "glossary-brief" => {
            if data.unlisted {
                let brief = data
                    .typed_definition
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim();
                escape_anki_html(brief)
            } else {
                let brief = data
                    .glossaries
                    .first()
                    .map(|e| e.plain_brief.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        data.typed_definition
                            .lines()
                            .next()
                            .unwrap_or("")
                            .split(';')
                            .next()
                            .unwrap_or("")
                            .trim()
                    });
                escape_anki_html(brief)
            }
        }
        "sentence" => {
            if let Some(html) = &data.cloze.multi_span_html {
                html.clone()
            } else if !data.cloze.body.is_empty() {
                format!(
                    "{}<b>{}</b>{}",
                    escape_anki_html(&data.cloze.prefix),
                    escape_anki_html(&data.cloze.body),
                    escape_anki_html(&data.cloze.suffix)
                )
            } else {
                escape_anki_html(&data.cloze.full())
            }
        }
        "cloze-prefix" => escape_anki_html(&data.cloze.prefix),
        "cloze-body" => escape_anki_html(&data.cloze.body),
        "cloze-suffix" => escape_anki_html(&data.cloze.suffix),
        "document-title" | "book" => escape_anki_html(&data.book_title),
        "frequencies" => {
            let items: Vec<String> = data
                .freqs
                .iter()
                .filter(|b| !b.values.is_empty())
                .map(|b| {
                    let vals: Vec<&str> = b.values.iter().map(|(d, _)| d.as_str()).collect();
                    format!(
                        "<li>{}: {}</li>",
                        escape_anki_html(&b.dict_title),
                        escape_anki_html(&vals.join(", "))
                    )
                })
                .collect();
            if items.is_empty() {
                String::new()
            } else {
                format!(r#"<ul style="text-align: left;">{}</ul>"#, items.concat())
            }
        }
        "frequency-harmonic-rank" => harmonic_rank_for_entries(&data.freqs)
            .unwrap_or(9_999_999)
            .to_string(),
        "audio" => media.word.clone(),
        "sentence-audio" => media.sentence.clone(),
        "screenshot" => media.picture.clone(),
        "popup-selection-text" => String::new(),
        other => {
            let slug = other.strip_prefix("single-frequency-")?;
            let slug_low = slug.to_lowercase();
            if let Some(entry) = data
                .freqs
                .iter()
                .find(|b| freq_marker_name(&b.dict_title) == slug_low)
            {
                let vals: Vec<&str> = entry.values.iter().map(|(d, _)| d.as_str()).collect();
                return Some(escape_anki_html(&vals.join(", ")));
            }
            // Any `{single-frequency-...}` marker without a matching rank expands cleanly to empty.
            return Some(String::new());
        }
    })
}

/// Single-pass Yomitan template expander: unknown non-`single-frequency` markers
/// stay literal, and values containing `{...}` are never re-expanded.
pub fn expand_template_for_card(tpl: &str, data: &AnkiCardData, media: &AnkiCardMedia) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if !after[..j].contains('{') => {
                match resolve_anki_marker(&after[..j], data, media) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_templates_and_slugs_consistently() {
        assert_eq!(default_field_template("Expression", false), "{expression}");
        assert_eq!(
            default_field_template("Main_Definition", false),
            "{main-definition}"
        );
        assert_eq!(
            default_field_template("PitchAccent", false),
            "{pitch-accent-positions}"
        );
        assert_eq!(
            default_field_template("SentenceAudio", false),
            "{sentence-audio}"
        );
        assert_eq!(default_field_template("Custom", true), "{expression}");
        assert_eq!(default_field_template("Custom", false), "");
        assert_eq!(freq_marker_name("HSK 3.0 (2025)"), "hsk-3-0-2025");
        let (s, t) = resolve_scripts("發展", &[], Lang::Zh);
        assert_eq!((s.as_str(), t.as_str()), ("发展", "發展"));
    }

    #[test]
    fn cloze_and_harmonic_and_template_expansion() {
        let cloze = extract_surrounding_cloze_for_lang(
            "第一句。「第二句的词语。」第三句。",
            None,
            "词语",
            Lang::Zh,
            &[],
        );
        assert_eq!(cloze.prefix, "「第二句的");
        assert_eq!(cloze.body, "词语");
        assert_eq!(cloze.suffix, "。」");

        // UTF-16 offset with supplementary emoji before target word.
        let p = "𠀀第一句。词语在这里。";
        let u16_off: usize = "𠀀第一句。".encode_utf16().count();
        let u16_cloze = extract_surrounding_cloze_utf16_for_lang(p, u16_off, 2, "词语", Lang::Zh);
        assert_eq!(u16_cloze.body, "词语");
        assert_eq!(u16_cloze.suffix, "在这里。");

        // Latin sentence boundary splitting via UTF-16 helper.
        let en = "First sentence. The quick fox jumps. Third sentence.";
        let en_off = "First sentence. The ".encode_utf16().count();
        let en_cloze = extract_surrounding_cloze_utf16_for_lang(en, en_off, 5, "quick", Lang::En);
        assert_eq!(en_cloze.prefix, "The ");
        assert_eq!(en_cloze.body, "quick");
        assert_eq!(en_cloze.suffix, " fox jumps.");

        // Harmonic rank picks first positive > 0 per dictionary.
        let freqs = vec![
            AnkiFreqEntry {
                dict_title: "A".into(),
                values: vec![("common".into(), 0), ("#100".into(), 100)],
            },
            AnkiFreqEntry {
                dict_title: "B".into(),
                values: vec![("#100".into(), 100)],
            },
        ];
        assert_eq!(harmonic_rank_for_entries(&freqs), Some(100));

        let data = AnkiCardData {
            headword: "食べる".into(),
            reading: "たべる".into(),
            furigana_plain: Some("食[た]べる".into()),
            pitch: vec![2],
            lang: Lang::Ja,
            freqs,
            cloze,
            ..Default::default()
        };
        let audio = AnkiCardMedia::default();
        assert_eq!(
            expand_template_for_card(
                "{furigana-plain}|{pitch-accent-positions}|{pitch-accent-categories}|{frequency-harmonic-rank}|{single-frequency-missing}|{unknown}",
                &data,
                &audio,
            ),
            "食[た]べる|2|nakadaka|100||{unknown}"
        );
    }

    #[test]
    fn strip_anki_glossary_html_removes_internal_links_and_images_but_keeps_external_links() {
        assert_eq!(
            strip_anki_glossary_html(
                r#"<a href="?query=foo">bar</a> <a href="https://example.org">site</a><img src="x.png">!"#
            ),
            r#"<span>bar</span> <a href="https://example.org">site</a>!"#
        );
    }

    #[test]
    fn format_anki_glossary_strips_dict_title_on_main_definition_but_keeps_on_glossary() {
        let data = AnkiCardData {
            headword: "尖".into(),
            glossaries: vec![
                AnkiGlossEntry {
                    dict_title: "CC-CEDICT [2026-12-30]".into(),
                    html_glossaries: vec!["<div class=\"glossary\">pointed; sharp</div>".into()],
                    gloss_tags: vec![String::new()],
                    plain_lines: vec!["pointed; sharp".into()],
                    plain_brief: "pointed".into(),
                },
                AnkiGlossEntry {
                    dict_title: "KRDICT EN".into(),
                    html_glossaries: vec!["<div class=\"glossary\">sharp</div>".into()],
                    gloss_tags: vec!["Noun non-lemma ★".into()],
                    plain_lines: vec!["sharp".into()],
                    plain_brief: "sharp".into(),
                },
            ],
            ..Default::default()
        };
        let main_def = format_anki_glossary(&data, true);
        assert!(
            !main_def.contains("<i>("),
            "single-dict main-definition drops dictionary title: {main_def}"
        );
        assert!(main_def.contains(r#"data-dictionary="CC-CEDICT [2026-12-30]""#));

        let full = format_anki_glossary(&data, false);
        assert!(
            full.contains("<i>(CC-CEDICT [2026-12-30])</i> "),
            "multi-dict glossary keeps dictionary title: {full}"
        );
        assert!(
            full.contains("<i>(Noun, ★, KRDICT EN)</i> "),
            "keeps real tags, drops non-lemma, keeps title on glossary: {full}"
        );

        let tagged_single = AnkiCardData {
            glossaries: vec![data.glossaries[1].clone()],
            ..data
        };
        let tagged_main = format_anki_glossary(&tagged_single, true);
        assert!(
            tagged_main.contains("<i>(Noun, ★)</i> "),
            "main-definition keeps real tags without dictionary title: {tagged_main}"
        );
        assert!(!tagged_main.contains("<i>(Noun, ★, KRDICT EN)</i>"));
    }

    #[test]
    fn european_anki_markers_and_multi_span_separable_verb_cloze() {
        let para = "Er ruft seine Mutter am Abend an. Danach schläft er.";
        let ruft = para.find("ruft").unwrap()..para.find("ruft").unwrap() + 4;
        let an = para.find(" an.").unwrap() + 1..para.find(" an.").unwrap() + 3;
        let cloze = extract_surrounding_cloze_for_lang(
            para,
            Some(ruft.start),
            "ruft",
            Lang::De,
            &[ruft, an],
        );
        let data = AnkiCardData {
            headword: "anrufen".into(),
            lang: Lang::De,
            gender: "m.".into(),
            article: "der".into(),
            inflection_trace: "separable verb: ruft … an".into(),
            cloze,
            ..Default::default()
        };
        let audio = AnkiCardMedia::default();
        assert_eq!(
            expand_template_for_card(
                "{article}|{gender}|{lemma}|{inflection-trace}|{sentence}",
                &data,
                &audio,
            ),
            "der|m.|anrufen|separable verb: ruft … an|Er <b>ruft</b> seine Mutter am Abend <b>an</b>."
        );
    }
}

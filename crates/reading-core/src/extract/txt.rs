//! Plain-text loading: encoding detection, paragraphs, chapter detection.

use super::{Book, EncodingChoice, LanguageChoice, Section, SectionKind};
use crate::chars::{is_han, is_sentence_end};
use crate::lang::Lang;
use encoding_rs::Encoding;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, is_nfc};

static CHAPTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[章回节節卷集部篇幕话話]|(?:序章|序幕|楔子|引子|序言|前言|尾声|尾聲|终章|終章|后记|後記|番外)|(?i:chapter)\s*\d+)",
    )
    .unwrap()
});

static KOREAN_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:(?:제\s*)?[0-9０-９]+\s*(?:화|회|장|부|권|편)|프롤로그|에필로그|(?:외전|번외)\s*[0-9０-９]*)(?:\s*[:：.\-–—]\s*\S.*|\s+\S.*)?$",
    )
    .unwrap()
});

static EUROPEAN_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:(?:chapter|part|book|kapitel|teil|buch|abschnitt|chapitre|partie|livre|capítulo|capitulo|parte|libro|tratado|jornada|acto|escena|bab|bagian)\s+(?:\d+|[ivxlcdm]+|[a-zäöüßéèêàçáíóúüñ]+)(?:\s*[:.\-–—]\s*\S.*|\s+\S.*)?|(?:prologue|epilogue|preface|introduction|afterword|appendix|vorwort|nachwort|prolog|epilog|einleitung|anhang|préface|épilogue|avant-propos|conclusion|prólogo|prologo|epílogo|epilogo|prefacio|introducción|introduccion|apéndice|apendice|kata\s+pengantar|pendahuluan|penutup|daftar\s+isi)|(?:(?:erstes|zweites|drittes|viertes|fünftes|sechstes|siebtes|achtes|neuntes|zehntes)\s+kapitel|(?:premier|deuxième|troisième|quatrième|cinquième)\s+chapitre|(?:primer|primero|segundo|tercer|tercero|cuarto|quinto|sexto|séptimo|octavo|noveno|décimo)\s+(?:capítulo|capitulo|tratado))(?:\s*[:.\-–—]\s*\S.*)?)$",
    )
    .unwrap()
});

static ROMAN_HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[IVXLCDM]{1,7}\.?$").unwrap());

pub(crate) fn is_european_heading(line: &str) -> bool {
    let len = line.chars().take(65).count();
    if len == 0 || len > 64 {
        return false;
    }
    if line.ends_with(['!', '?', ',', ';']) {
        return false;
    }
    if ROMAN_HEADING_RE.is_match(line) {
        return true;
    }
    !line.ends_with('.') && EUROPEAN_HEADING_RE.is_match(line)
}

pub(crate) fn is_korean_heading(line: &str) -> bool {
    let normalized;
    let line = if is_nfc(line) {
        line
    } else {
        normalized = line.nfc().collect::<String>();
        &normalized
    };
    line.chars().take(41).count() <= 40
        && !line.ends_with(['.', '。', '!', '！', '?', '？', '…'])
        && KOREAN_HEADING_RE.is_match(line)
}

fn ends_latin_mid(line: &str) -> bool {
    line.trim_end()
        .chars()
        .last()
        .is_some_and(|c| c.is_alphabetic() || matches!(c, ',' | ';' | ':' | '-'))
}

fn ends_latin_sentence(line: &str) -> bool {
    line.trim_end()
        .trim_end_matches(['"', '”', '»', '’', '\'', ')', ']'])
        .chars()
        .last()
        .is_some_and(|c| matches!(c, '.' | '!' | '?' | '…'))
}

fn first_word_chars(line: &str) -> usize {
    line.split_whitespace()
        .next()
        .map_or(0, |w| w.chars().count())
}

fn starts_latin_lowercase(line: &str) -> bool {
    line.chars().next().is_some_and(char::is_lowercase)
}

/// Detect fixed-column hard-wrapped Latin text and return its estimated wrap column.
///
/// Requires consecutive non-empty, non-heading, non-indented body line pairs whose
/// first line is near a realistic wrap column (`30..=110` chars), ends mid-sentence,
/// would overflow the wrap column with the next line's first word, and continues in
/// prose (lowercase or after `,`/`;`/`-`). This rejects dialogue scripts (short speaker
/// names), paragraph-per-line files, and capitalized verse.
fn detect_hard_wrapped_latin(lines: &[&str], lang: Lang) -> Option<usize> {
    if !lang.is_latin() || !lines.iter().any(|l| l.trim().is_empty()) {
        return None;
    }
    let is_latin_heading = |t: &str| {
        is_european_heading(t) || (CHAPTER_RE.is_match(t) && t.chars().take(41).count() <= 40)
    };

    let mut body_lengths: Vec<usize> = Vec::new();
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    let mut prev_body: Option<&str> = None;

    for &raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() || is_latin_heading(trimmed) {
            prev_body = None;
            continue;
        }
        let indented = raw.starts_with(|c: char| c.is_whitespace());
        body_lengths.push(trimmed.chars().count());
        if let Some(prev) = prev_body
            && !indented
            && !trimmed.starts_with(['—', '–'])
        {
            pairs.push((prev, trimmed));
        }
        prev_body = Some(trimmed);
    }

    if pairs.len() < 4 {
        return None;
    }

    let mut mid_lengths: Vec<usize> = pairs
        .iter()
        .filter(|(prev, _)| ends_latin_mid(prev) && !ends_latin_sentence(prev))
        .map(|(prev, _)| prev.chars().count())
        .collect();
    if mid_lengths.is_empty() {
        return None;
    }
    mid_lengths.sort_unstable();
    let wrap_col = mid_lengths[(mid_lengths.len() * 3 / 4).min(mid_lengths.len() - 1)];
    if !(30..=110).contains(&wrap_col) {
        return None;
    }

    // Reject files that already contain unwrapped long paragraphs alongside short lines.
    let long_limit = (wrap_col + 25).max(120);
    let long_lines = body_lengths.iter().filter(|&&n| n > long_limit).count();
    if long_lines * 10 > body_lengths.len() {
        return None;
    }

    let min_fit = wrap_col * 80 / 100;
    let mut wrapped_pairs = 0usize;
    let mut continuation_pairs = 0usize;
    for &(prev, next) in &pairs {
        let prev_len = prev.chars().count();
        if prev_len >= 25
            && prev_len <= wrap_col + 15
            && ends_latin_mid(prev)
            && !ends_latin_sentence(prev)
            && prev_len + 1 + first_word_chars(next) >= min_fit
        {
            wrapped_pairs += 1;
            if starts_latin_lowercase(next)
                || prev
                    .chars()
                    .last()
                    .is_some_and(|c| matches!(c, ',' | ';' | '-'))
            {
                continuation_pairs += 1;
            }
        }
    }

    if wrapped_pairs * 10 > pairs.len() * 4 && continuation_pairs * 4 >= wrapped_pairs {
        Some(wrap_col)
    } else {
        None
    }
}

/// Decode with BOM sniffing, strict UTF-8, BOM-less UTF-16 heuristics, then chardetng.
pub fn decode(
    bytes: &[u8],
    choice: EncodingChoice,
) -> (String, &'static Encoding, &'static str, bool) {
    if let Some(enc) = choice.encoding() {
        let (s, had_err) = enc.decode_without_bom_handling(strip_bom(bytes, enc));
        return (s.into_owned(), enc, "chosen manually", had_err);
    }
    if let Some((enc, bom_len)) = Encoding::for_bom(bytes) {
        let (s, had_err) = enc.decode_without_bom_handling(&bytes[bom_len..]);
        return (s.into_owned(), enc, "byte-order mark", had_err);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_owned(), encoding_rs::UTF_8, "valid UTF-8", false);
    }
    // BOM-less UTF-16. Chinese UTF-16 has few NUL bytes, so instead score how
    // often very common code units (newline, space, CJK punctuation, ASCII
    // letters as 00xx) occur under each byte order. Real text scores far above
    // a legacy multibyte file misread as UTF-16.
    if bytes.len() >= 4 && bytes.len().is_multiple_of(2) {
        let sample = &bytes[..bytes.len().min(131072) & !1];
        let score = |le: bool| {
            let units = sample.as_chunks::<2>().0.iter().map(|p| {
                if le {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            });
            let n = sample.len() / 2;
            let hits = units
                .filter(|&u| {
                    matches!(
                        u,
                        0x000A
                            | 0x000D
                            | 0x0020
                            | 0x3000
                            | 0x3001
                            | 0x3002
                            | 0xFF0C
                            | 0xFF01
                            | 0xFF1F
                            | 0xFF1A
                            | 0x201C
                            | 0x201D
                    ) || (0x0021..=0x007E).contains(&u)
                })
                .count();
            hits as f64 / n as f64
        };
        let (le, be) = (score(true), score(false));
        let (best, enc) = if le >= be {
            (le, encoding_rs::UTF_16LE)
        } else {
            (be, encoding_rs::UTF_16BE)
        };
        if best >= 0.05 && best >= 2.0 * le.min(be).max(0.001) {
            let (s, had_err) = enc.decode_without_bom_handling(bytes);
            if !had_err {
                return (
                    s.into_owned(),
                    enc,
                    "code-unit statistics (BOM-less UTF-16)",
                    had_err,
                );
            }
        }
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(bytes, true);
    let enc = det.guess(None, chardetng::Utf8Detection::Allow);
    // GBK is a subset of GB18030; decoding as GB18030 is strictly more permissive.
    let enc = if enc == encoding_rs::GBK {
        encoding_rs::GB18030
    } else {
        enc
    };
    let (s, had_err) = enc.decode_without_bom_handling(bytes);
    (
        s.into_owned(),
        enc,
        "statistical detection (chardetng)",
        had_err,
    )
}

fn strip_bom<'a>(bytes: &'a [u8], enc: &'static Encoding) -> &'a [u8] {
    match Encoding::for_bom(bytes) {
        Some((e, n)) if e == enc => &bytes[n..],
        _ => bytes,
    }
}

pub fn load(bytes: &[u8], choice: EncodingChoice) -> Book {
    load_for_language(bytes, choice, LanguageChoice::Auto)
}

pub fn load_for_language(bytes: &[u8], choice: EncodingChoice, language: LanguageChoice) -> Book {
    try_load_with_encoding(bytes, choice, Some(language), false)
        .expect("non-strict load never fails")
        .0
}

/// Like [`load_for_language`], but returns an error instead of falling back to
/// Chinese when `language` is `Auto` and the text is an unsupported Latin-script
/// language (e.g. Malay, Italian, Portuguese, Dutch).
pub fn try_load_for_language(
    bytes: &[u8],
    choice: EncodingChoice,
    language: LanguageChoice,
) -> Result<Book, String> {
    try_load_with_encoding(bytes, choice, Some(language), true).map(|(b, _, _)| b)
}

/// Preserve the synthetic spine used for saved reader positions. The flag
/// says the paragraphs are XHTML elements (an Aozora Bunko text), not text.
pub(crate) fn load_reader_parts(
    bytes: &[u8],
    choice: EncodingChoice,
    language: LanguageChoice,
) -> Result<(Book, &'static Encoding, bool), String> {
    try_load_with_encoding(bytes, choice, None, language == LanguageChoice::Auto)
}

fn try_load_with_encoding(
    bytes: &[u8],
    choice: EncodingChoice,
    analysis_language: Option<LanguageChoice>,
    strict_lang: bool,
) -> Result<(Book, &'static Encoding, bool), String> {
    let (text, enc, how, _) = decode(bytes, choice);
    let explicit_lang = analysis_language.is_some_and(|l| l != LanguageChoice::Auto);
    let detected = if enc == encoding_rs::EUC_KR {
        Lang::Ko
    } else if enc == encoding_rs::SHIFT_JIS || enc == encoding_rs::EUC_JP {
        Lang::Ja
    } else if strict_lang && !explicit_lang {
        super::epub::try_script_lang(std::iter::once(text.chars().take(16_384).collect()))?
    } else {
        super::epub::script_lang(std::iter::once(text.chars().take(16_384).collect()))
    };
    let lang = analysis_language.unwrap_or_default().resolve(detected);
    let decode_errors = text.chars().filter(|&c| c == '\u{FFFD}').count() as u64;
    let mut notes = vec![format!("Encoding: {} ({how}).", enc.name())];
    if decode_errors > 0 {
        notes.push(format!(
            "{decode_errors} undecodable byte sequences became U+FFFD; if this is large, try another encoding."
        ));
    }

    if lang.is_ja() && super::aozora::detect(&text) {
        let markup = analysis_language.is_none();
        let doc = super::aozora::parse(&text);
        notes.push("Aozora Bunko notation: ruby, emphasis, headings and indents read from the text's notes.".into());
        let book = aozora_book(doc, lang, notes, markup);
        return Ok((book, enc, markup));
    }

    let lines: Vec<&str> = text.lines().collect();

    // Hard-wrap detection: in paragraph-per-line files almost every non-empty line ends
    // in punctuation; in hard-wrapped files many end mid-sentence.
    let nonempty: Vec<&str> = lines
        .iter()
        .map(|l| l.trim_end())
        .filter(|l| !l.trim().is_empty())
        .collect();
    let ends_han = nonempty
        .iter()
        .filter(|l| l.chars().last().is_some_and(is_han))
        .count();
    let hard_wrapped_han = nonempty.len() >= 20 && ends_han * 10 > nonempty.len() * 4;
    let hard_wrapped_latin = detect_hard_wrapped_latin(&lines, lang);
    if hard_wrapped_han {
        notes.push(format!(
            "Hard-wrapped text detected ({}% of lines end mid-sentence): lines are joined when one ends and the next starts with a Chinese character without indentation.",
            ends_han * 100 / nonempty.len().max(1),
        ));
    } else if let Some(wrap_col) = hard_wrapped_latin {
        notes.push(format!(
            "Hard-wrapped Latin text detected (~{wrap_col} chars/line): mid-sentence wrapped lines inside paragraphs are joined.",
        ));
    }

    let mut sections: Vec<Section> = Vec::new();
    let mut cur = Section {
        label: "Front matter".into(),
        href: None,
        kind: SectionKind::FrontMatter,
        paragraphs: Vec::new(),
    };
    let mut para = String::new();
    let mut last_line_len = 0usize;
    let flush = |para: &mut String, last_len: &mut usize, sec: &mut Section| {
        let t = para.trim();
        if !t.is_empty() {
            sec.paragraphs.push(t.to_owned());
        }
        para.clear();
        *last_len = 0;
    };

    for line in &lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut para, &mut last_line_len, &mut cur);
            continue;
        }
        let heading = (analysis_language.is_some() && lang.is_ko() && is_korean_heading(trimmed))
            || (lang.is_latin() && para.is_empty() && is_european_heading(trimmed))
            || (CHAPTER_RE.is_match(trimmed) && trimmed.chars().take(41).count() <= 40);
        if heading {
            flush(&mut para, &mut last_line_len, &mut cur);
            let done = std::mem::replace(
                &mut cur,
                Section {
                    label: trimmed.to_owned(),
                    href: None,
                    kind: SectionKind::Body,
                    paragraphs: Vec::new(),
                },
            );
            if !done.paragraphs.is_empty() {
                sections.push(done);
            }
            cur.paragraphs.push(trimmed.to_owned());
            continue;
        }
        let indented = line.starts_with(|c: char| c.is_whitespace());
        if let Some(wrap_col) = hard_wrapped_latin {
            let starts_dialogue = trimmed.starts_with(['—', '–'])
                || (lang.is_es()
                    && trimmed.starts_with(['«', '¿', '¡'])
                    && ends_latin_sentence(&para));
            let prev_wrap_mid = last_line_len >= 25
                && ends_latin_mid(&para)
                && !ends_latin_sentence(&para)
                && last_line_len + 1 + first_word_chars(trimmed) >= wrap_col * 80 / 100;
            let joinable = !para.is_empty() && !indented && !starts_dialogue && prev_wrap_mid;
            if joinable {
                para.push(' ');
            } else {
                flush(&mut para, &mut last_line_len, &mut cur);
            }
            para.push_str(trimmed);
            last_line_len = trimmed.chars().count();
            continue;
        }
        let joinable = hard_wrapped_han
            && !indented
            && para
                .chars()
                .last()
                .is_some_and(|c| is_han(c) && !is_sentence_end(c))
            && trimmed.chars().next().is_some_and(is_han);
        if !joinable {
            flush(&mut para, &mut last_line_len, &mut cur);
        }
        para.push_str(trimmed);
        last_line_len = trimmed.chars().count();
    }
    flush(&mut para, &mut last_line_len, &mut cur);
    if !cur.paragraphs.is_empty() {
        sections.push(cur);
    }
    if sections.len() == 1 && sections[0].kind == SectionKind::FrontMatter {
        sections[0].label = "Full text".into();
        sections[0].kind = SectionKind::Body;
    } else if sections.len() > 1 {
        notes.push(format!(
            "{} chapters detected from headings.",
            sections
                .iter()
                .filter(|s| s.kind == SectionKind::Body)
                .count()
        ));
    }

    let book = Book {
        title: None,
        format: "TXT",
        lang,
        locale: None,
        sections,
        notes,
        cover: None,
    };
    Ok((book, enc, false))
}

/// An Aozora text as sections: a heading starts a chapter. `markup` gives
/// each paragraph as an XHTML element for the reader (the colophon included,
/// marked uncounted); otherwise the plain text analysis counts, without the
/// colophon.
fn aozora_book(doc: super::aozora::Doc, lang: Lang, mut notes: Vec<String>, markup: bool) -> Book {
    let mut sections: Vec<Section> = Vec::new();
    let mut cur = Section {
        label: "Front matter".into(),
        href: None,
        kind: SectionKind::FrontMatter,
        paragraphs: Vec::new(),
    };
    for b in &doc.blocks {
        let plain = b.plain();
        if b.heading.is_some() && cur.paragraphs.is_empty() {
            cur.label = plain.trim_matches(|c: char| c.is_whitespace()).to_owned();
            cur.kind = SectionKind::Body;
        } else if b.heading.is_some() {
            let label = plain.trim_matches(|c: char| c.is_whitespace()).to_owned();
            let done = std::mem::replace(
                &mut cur,
                Section {
                    label,
                    href: None,
                    kind: SectionKind::Body,
                    paragraphs: Vec::new(),
                },
            );
            sections.push(done);
        }
        cur.paragraphs
            .push(if markup { b.xhtml(false) } else { plain });
    }
    if markup {
        cur.paragraphs
            .extend(doc.colophon.iter().map(|b| b.xhtml(true)));
    }
    if !cur.paragraphs.is_empty() {
        sections.push(cur);
    }
    if sections.len() == 1 && sections[0].kind == SectionKind::FrontMatter {
        sections[0].label = "Full text".into();
        sections[0].kind = SectionKind::Body;
    } else if sections.len() > 1 {
        notes.push(format!(
            "{} chapters detected from headings.",
            sections.len() - 1
        ));
    }
    Book {
        title: doc.title,
        format: "TXT",
        lang,
        locale: None,
        sections,
        notes,
        cover: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gbk_detection() {
        let (bytes, _, _) = encoding_rs::GBK.encode(
            "第一章 开始\n　　他说：“这是一个用来测试编码检测的句子，内容需要足够长才行。”\n",
        );
        let (s, enc, _, err) = decode(&bytes, EncodingChoice::Auto);
        assert!(!err);
        assert_eq!(enc, encoding_rs::GB18030);
        assert!(s.contains("编码检测"));
    }

    #[test]
    fn utf16_bomless() {
        let s = "第一章 开始\n　　他说：“这是一个用来测试的句子。”她点了点头，没有回答。\n　　窗外下着雨，街上没有什么人。\n";
        let bytes: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let (d, enc, _, _) = decode(&bytes, EncodingChoice::Auto);
        assert_eq!(enc, encoding_rs::UTF_16LE);
        assert_eq!(d, s);
    }

    #[test]
    fn chapters() {
        let b = load(
            "书名\n作者\n\n第一章 起\n　　正文一。\n第2章 承\n　　正文二。\n".as_bytes(),
            EncodingChoice::Auto,
        );
        let labels: Vec<_> = b.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Front matter", "第一章 起", "第2章 承"]);
    }

    #[test]
    fn korean_analysis_sections_keep_heading_text_and_skip_prose() {
        let text = "소설 제목\n\n프롤로그\n\n제 1 화: 첫날\n2화에는 무슨 일이 일어날까?\n\n2화 — 집\n집에 돌아왔다.";
        let book = load(text.as_bytes(), EncodingChoice::Auto);
        let labels: Vec<_> = book.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Front matter", "프롤로그", "제 1 화: 첫날", "2화 — 집"]
        );
        assert_eq!(
            book.sections[2].paragraphs,
            ["제 1 화: 첫날", "2화에는 무슨 일이 일어날까?"]
        );
        let decomposed = "제1화: 첫날".nfd().collect::<String>();
        assert!(is_korean_heading(&decomposed));
        assert_eq!(
            load_for_language(
                text.as_bytes(),
                EncodingChoice::Auto,
                LanguageChoice::Chinese
            )
            .sections
            .len(),
            1
        );
    }

    #[test]
    fn european_txt_detects_lang_chapters_and_unwraps_hard_wrapped_lines() {
        let de = "Einleitung\n\nKapitel 1: Der Morgen\nAls Gregor Samsa eines Morgens aus\nunruhigen Träumen erwachte, fand er sich in\nseinem Bett zu einem ungeheueren Ungeziefer\nverwandelt.\n\nEr lag auf seinem panzerartig harten Rücken\nund sah, wenn er den Kopf ein wenig hob,\nseinen gewölbten, braunen Bauch.\n\nKapitel 2: Der Tag\nEs war schon spät am Morgen und er musste\nendlich aufstehen.\n";
        let book = load(de.as_bytes(), EncodingChoice::Auto);
        assert_eq!(book.lang, Lang::De);
        let labels: Vec<_> = book.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Einleitung", "Kapitel 1: Der Morgen", "Kapitel 2: Der Tag"]
        );
        assert_eq!(book.sections[1].paragraphs.len(), 3);
        assert!(book.sections[1].paragraphs[1].contains("eines Morgens aus unruhigen Träumen"));
        assert_eq!(
            crate::tree::count_units(Lang::De, &book.sections[1].paragraphs[1]),
            20
        );

        let es = "Prólogo\n\nCapítulo 1: El viaje\nEn un lugar de la Mancha, de cuyo\nnombre no quiero acordarme, no ha mucho\ntiempo que vivía un hidalgo de los de\nlanza en astillero.\n—Buenos días —dijo Sancho.\n¿Cómo está usted hoy?\n\nCapítulo 2: La salida\nY así caminaron hacia el valle bajo el\nsol de la mañana.\n";
        let es_book = load(es.as_bytes(), EncodingChoice::Auto);
        assert_eq!(es_book.lang, Lang::Es);
        let es_labels: Vec<_> = es_book.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            es_labels,
            ["Prólogo", "Capítulo 1: El viaje", "Capítulo 2: La salida"]
        );
        assert!(
            es_book.sections[1]
                .paragraphs
                .iter()
                .any(|p| p.starts_with("—Buenos días"))
        );
        assert!(
            es_book.sections[1]
                .paragraphs
                .iter()
                .any(|p| p.starts_with("¿Cómo está usted hoy?"))
        );
    }

    #[test]
    fn romance_dialogue_script_preserves_single_newline_paragraphs() {
        let story = "\
Chapter 1 - Enchanté !

Eddy is at the grocery store. A woman smiles at him. He smashes his shopping cart into some bananas but tries to play it cool.
Eddy
Bonjour! Je m'appelle Eddy.
Eddy
Et vous?
Marie
Je m'appelle Marie.
Eddy
Euh... Enchanté, Marie.

Chapter 2 - Tu parles espagnol?

Junior
Bonjour, Papa.
Eddy
Salut, Junior!

Chapter 30 -
";
        let book = load_for_language(
            story.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::French,
        );
        let labels: Vec<_> = book.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Chapter 1 - Enchanté !",
                "Chapter 2 - Tu parles espagnol?",
                "Chapter 30 -",
            ]
        );
        // Every single-\n line in Chapter 1 must remain its own paragraph.
        assert_eq!(
            book.sections[0].paragraphs,
            [
                "Chapter 1 - Enchanté !",
                "Eddy is at the grocery store. A woman smiles at him. He smashes his shopping cart into some bananas but tries to play it cool.",
                "Eddy",
                "Bonjour! Je m'appelle Eddy.",
                "Eddy",
                "Et vous?",
                "Marie",
                "Je m'appelle Marie.",
                "Eddy",
                "Euh... Enchanté, Marie.",
            ]
        );
        assert_eq!(book.sections[2].paragraphs, ["Chapter 30 -"]);
    }

    #[test]
    fn latin_verse_and_sentence_ending_breaks_are_not_merged() {
        let verse = "\
Chapter 1

There once was a ship that put to sea
The name of the ship was the Billy of Tea
The winds blew up, her bow dipped down
Oh blow, my bully boys, blow

Soon may the Wellerman come
To bring us sugar and tea and rum
One day, when the tonguing is done
We'll take our leave and go
";
        let book = load_for_language(
            verse.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::English,
        );
        assert_eq!(book.sections[0].paragraphs.len(), 9);

        // Hard-wrapped prose still unwraps mid-sentence lines, but never joins across
        // sentence-ending punctuation or short speaker lines.
        let wrapped = "\
Chapter 1

When Gregor Samsa woke one morning from unsettling
dreams, he found himself changed in his bed into a
monstrous vermin.
He lay on his armour-like back, and if he lifted his
head a little he could see his brown belly.

Chapter 2

It was already late in the morning and he really had
to get up soon.
";
        let wbook = load_for_language(
            wrapped.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::English,
        );
        assert_eq!(
            wbook.sections[0].paragraphs,
            [
                "Chapter 1",
                "When Gregor Samsa woke one morning from unsettling dreams, he found himself changed in his bed into a monstrous vermin.",
                "He lay on his armour-like back, and if he lifted his head a little he could see his brown belly.",
            ]
        );

        // Paragraph-per-line Western novel (single \n between paragraphs, blank lines between chapters).
        let ppl = "\
Chapter 1

She opened the door and looked outside into the pouring rain.
\"Are you coming?\" he asked from the hallway.
\"In a minute,\" she replied, grabbing her coat from the hook near the stairs.
He waited on the porch while the streetlights flickered.

Chapter 2

The road down to the harbour was completely deserted.
They walked side by side without saying another word.
";
        let ppl_book = load_for_language(
            ppl.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::English,
        );
        assert_eq!(ppl_book.sections[0].paragraphs.len(), 5);
        assert_eq!(ppl_book.sections[1].paragraphs.len(), 3);

        // Hard-wrapped ~70-col German prose with capitalized nouns, a long compound word,
        // and short speaker lines inside the same file.
        let de_wrapped = "\
Kapitel 1

Als Gregor Samsa eines Morgens aus unruhigen Träumen in seinem kleinen
Zimmer erwachte, fand er sich zu einem gewaltigen Ungeziefer verwandelt,
das sogar die alte Donaudampfschifffahrtsgesellschaft beeindruckt hätte.
Gregor
Guten Morgen!

Kapitel 2

Draußen hörte man den leisen Regen auf das blecherne Fensterbrett fallen,
während in der Küche bereits die Kaffeekanne leise vor sich hin summte.
";
        let de_book = load_for_language(
            de_wrapped.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::German,
        );
        assert_eq!(
            de_book.sections[0].paragraphs,
            [
                "Kapitel 1",
                "Als Gregor Samsa eines Morgens aus unruhigen Träumen in seinem kleinen Zimmer erwachte, fand er sich zu einem gewaltigen Ungeziefer verwandelt, das sogar die alte Donaudampfschifffahrtsgesellschaft beeindruckt hätte.",
                "Gregor",
                "Guten Morgen!",
            ]
        );
    }

    #[test]
    fn indonesian_txt_headings_and_unsupported_latin_rejection() {
        let id = "Kata Pengantar\n\nPendahuluan\nPagi itu saya pergi ke kantor naik mobil karena hujan deras.\n\nBab 1: Perjalanan\nTeman-teman di sana sudah menunggu dengan uang untuk membeli buku.\n\nBab Pertama\nKami berjalan bersama melewati pasar yang ramai.\n\nPenutup\nDemikian cerita singkat ini.\n";
        let book = try_load_for_language(id.as_bytes(), EncodingChoice::Auto, LanguageChoice::Auto)
            .expect("indonesian detected");
        assert_eq!(book.lang, Lang::Id);
        let labels: Vec<_> = book.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Kata Pengantar",
                "Pendahuluan",
                "Bab 1: Perjalanan",
                "Bab Pertama",
                "Penutup",
            ]
        );

        let malay = "Pagi itu awak pergi ke pejabat menaiki kereta kerana hujan lebat. Encik Ahmad berkata bahawa wang itu hanya boleh digunakan di kedai sahaja sekiranya mahu membeli basikal.";
        let err =
            try_load_for_language(malay.as_bytes(), EncodingChoice::Auto, LanguageChoice::Auto)
                .expect_err("malay rejected in Auto");
        assert!(err.contains("Malay"), "{err}");

        // Manual override still opens a Malay TXT as Indonesian.
        let forced = try_load_for_language(
            malay.as_bytes(),
            EncodingChoice::Auto,
            LanguageChoice::Indonesian,
        )
        .expect("manual choice opens malay");
        assert_eq!(forced.lang, Lang::Id);

        let italian = "Nel mezzo del cammin di nostra vita mi ritrovai per una selva oscura, che la diritta via era smarrita. Tutto questo non era ancora stato detto.";
        assert!(
            try_load_for_language(
                italian.as_bytes(),
                EncodingChoice::Auto,
                LanguageChoice::Auto
            )
            .is_err()
        );
    }
}

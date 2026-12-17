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
        r"(?i)^(?:(?:chapter|part|book|kapitel|teil|buch|abschnitt|chapitre|partie|livre|capítulo|capitulo|parte|libro|tratado|jornada|acto|escena)\s+(?:\d+|[ivxlcdm]+|[a-zäöüßéèêàçáíóúüñ]+)(?:\s*[:.\-–—]\s*\S.*|\s+\S.*)?|(?:prologue|epilogue|preface|introduction|afterword|appendix|vorwort|nachwort|prolog|epilog|einleitung|anhang|préface|épilogue|avant-propos|conclusion|prólogo|prologo|epílogo|epilogo|prefacio|introducción|introduccion|apéndice|apendice)|(?:(?:erstes|zweites|drittes|viertes|fünftes|sechstes|siebtes|achtes|neuntes|zehntes)\s+kapitel|(?:premier|deuxième|troisième|quatrième|cinquième)\s+chapitre|(?:primer|primero|segundo|tercer|tercero|cuarto|quinto|sexto|séptimo|octavo|noveno|décimo)\s+(?:capítulo|capitulo|tratado))(?:\s*[:.\-–—]\s*\S.*)?)$",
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
    load_with_encoding(bytes, choice, Some(language)).0
}

/// Preserve the synthetic spine used for saved reader positions. The flag
/// says the paragraphs are XHTML elements (an Aozora Bunko text), not text.
pub(crate) fn load_reader_parts(
    bytes: &[u8],
    choice: EncodingChoice,
) -> (Book, &'static Encoding, bool) {
    load_with_encoding(bytes, choice, None)
}

fn load_with_encoding(
    bytes: &[u8],
    choice: EncodingChoice,
    analysis_language: Option<LanguageChoice>,
) -> (Book, &'static Encoding, bool) {
    let (text, enc, how, _) = decode(bytes, choice);
    let detected = if enc == encoding_rs::EUC_KR {
        Lang::Ko
    } else if enc == encoding_rs::SHIFT_JIS || enc == encoding_rs::EUC_JP {
        Lang::Ja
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
        return (book, enc, markup);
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
    let ends_latin_mid = if lang.is_latin() {
        nonempty
            .iter()
            .filter(|l| {
                l.chars()
                    .last()
                    .is_some_and(|c| c.is_alphabetic() || matches!(c, ',' | ';' | ':' | '-'))
            })
            .count()
    } else {
        0
    };
    let has_blank_lines = lines.iter().any(|l| l.trim().is_empty());
    let hard_wrapped_han = nonempty.len() >= 20 && ends_han * 10 > nonempty.len() * 4;
    let hard_wrapped_latin = lang.is_latin()
        && has_blank_lines
        && nonempty.len() >= 6
        && ends_latin_mid * 10 > nonempty.len() * 4;
    if hard_wrapped_han {
        notes.push(format!(
            "Hard-wrapped text detected ({}% of lines end mid-sentence): lines are joined when one ends and the next starts with a Chinese character without indentation.",
            ends_han * 100 / nonempty.len().max(1),
        ));
    } else if hard_wrapped_latin {
        notes.push(format!(
            "Hard-wrapped Latin text detected ({}% of lines end mid-sentence): wrapped lines inside paragraphs are joined.",
            ends_latin_mid * 100 / nonempty.len().max(1),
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
    let flush = |para: &mut String, sec: &mut Section| {
        let t = para.trim();
        if !t.is_empty() {
            sec.paragraphs.push(t.to_owned());
        }
        para.clear();
    };

    for line in &lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut para, &mut cur);
            continue;
        }
        let heading = (analysis_language.is_some() && lang.is_ko() && is_korean_heading(trimmed))
            || (lang.is_latin() && para.is_empty() && is_european_heading(trimmed))
            || (CHAPTER_RE.is_match(trimmed) && trimmed.chars().take(41).count() <= 40);
        if heading {
            flush(&mut para, &mut cur);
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
        if hard_wrapped_latin {
            let starts_dialogue = trimmed.starts_with(['—', '–'])
                || (lang.is_es()
                    && trimmed.starts_with(['«', '¿', '¡'])
                    && para
                        .chars()
                        .last()
                        .is_some_and(|c| matches!(c, '.' | '!' | '?' | '…' | '»' | '”' | '"')));
            let joinable = !para.is_empty() && !indented && !starts_dialogue;
            if joinable {
                para.push(' ');
            } else {
                flush(&mut para, &mut cur);
            }
            para.push_str(trimmed);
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
            flush(&mut para, &mut cur);
        }
        para.push_str(trimmed);
    }
    flush(&mut para, &mut cur);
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
    (book, enc, false)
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
}

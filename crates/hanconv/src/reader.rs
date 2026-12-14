//! Converting a book's text for the reader's 简/繁 switch.
//!
//! The output has one character for each source character, and each has the same UTF-8 length as
//! the one it replaces, so every offset an app keeps (reading places, search hits, word marks,
//! read-aloud highlights) stays valid on the converted text. Where the converter's output does not
//! line up (an OpenCC phrase that changes length, a character whose conversion has another UTF-8
//! length), the character is converted on its own, or kept.
use crate::Direction;
use crate::runtime::{Converter, Options, Style, fold_char};

/// Converts `lines` (paragraphs, headings, labels: one book, in reading order) together, so the
/// book-level evidence (names, source hints) sees the whole book.
pub fn convert_lines<S: AsRef<str>>(
    conv: &Converter,
    lines: &[S],
    d: Direction,
    style: Style,
) -> Vec<String> {
    let mut src: Vec<char> = Vec::new();
    let mut lens = Vec::with_capacity(lines.len());
    for (n, line) in lines.iter().enumerate() {
        if n > 0 {
            src.push('\n');
        }
        let before = src.len();
        src.extend(line.as_ref().chars());
        lens.push(src.len() - before);
    }
    // '\0' (block breaks in reading-core's chapter text) separates paragraphs for the model too.
    let text: String = src
        .iter()
        .map(|&c| if c == '\0' { '\n' } else { c })
        .collect();
    let options = Options {
        style,
        ..Options::default()
    };
    let output = conv.convert(&text, d, &options);
    let converted: Vec<char> = output.text.chars().collect();
    let mut out = src.clone();
    let mut j = 0;
    while j < converted.len() {
        let span = output.spans[j];
        let mut k = j + 1;
        while k < converted.len() && output.spans[k] == span {
            k += 1;
        }
        let (a, b) = (span.0 as usize, span.1 as usize);
        if k - j == b - a {
            for t in 0..k - j {
                put(&mut out, a + t, converted[j + t]);
            }
        } else {
            for (i, &ch) in src.iter().enumerate().take(b).skip(a) {
                if let Some(c) = single(conv, ch, d, style) {
                    put(&mut out, i, c);
                }
            }
        }
        j = k;
    }
    let mut lines_out = Vec::with_capacity(lens.len());
    let mut at = 0;
    for len in lens {
        lines_out.push(out[at..at + len].iter().collect());
        at += len + 1;
    }
    lines_out
}

/// One short text on its own (a chapter label), with the same guarantees.
pub fn convert_text(conv: &Converter, text: &str, d: Direction, style: Style) -> String {
    convert_lines(conv, &[text], d, style)
        .pop()
        .unwrap_or_default()
}

fn put(out: &mut [char], i: usize, c: char) {
    if out[i] != '\0' && out[i] != '\n' && c.len_utf8() == out[i].len_utf8() {
        out[i] = c;
    }
}

/// OpenCC's conversion of one character, when it is one character.
fn single(conv: &Converter, c: char, d: Direction, style: Style) -> Option<char> {
    let (chars, _) = conv.opencc(d).convert_aligned(&[c]);
    let &[o] = chars.as_slice() else { return None };
    Some(if d == Direction::S2tw && style == Style::Common {
        fold_char(o)
    } else {
        o
    })
}

#[cfg(all(test, feature = "embedded"))]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_lengths_and_convert() {
        let conv = Converter::embedded().unwrap();
        let lines = [
            "他吃了一碗面，头发干了。",
            "",
            "第一章\0后来",
            "𠮷野家的皇后说：“我们走吧。”",
        ];
        let out = convert_lines(&conv, &lines, Direction::S2tw, Style::Common);
        assert_eq!(out.len(), lines.len());
        for (a, b) in lines.iter().zip(&out) {
            assert_eq!(a.chars().count(), b.chars().count());
            assert!(
                a.chars()
                    .zip(b.chars())
                    .all(|(x, y)| x.len_utf8() == y.len_utf8())
            );
        }
        assert_eq!(out[0], "他吃了一碗麵，頭髮乾了。");
        assert_eq!(out[2], "第一章\0後來");
        assert!(out[3].starts_with("𠮷野家的皇后說"), "{}", out[3]);
        let back = convert_lines(
            &conv,
            &["他們說著話，頭髮乾了。"],
            Direction::Tw2s,
            Style::Common,
        );
        assert_eq!(back[0], "他们说着话，头发干了。");
    }
}

//! Tones of a pinyin reading, for colouring the popup's headword reading.
//!
//! A reading is split into one syllable per Han character of the headword,
//! whether written apart (xǐ huān) or joined (xǐhuan, Xī'ān). A syllable is
//! an initial and a final from the pinyin tables; its tone is its tone mark
//! or tone number, or neutral without one. A reading that can't be split so
//! (zhuyin, letters in the headword) gets no colours.

use crate::chars::is_han;
use std::ops::Range;

const INITIALS: [&str; 23] = [
    "zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "r",
    "z", "c", "s", "y", "w",
];

/// Finals after an initial, and alone (a, ai, er, ...), tone marks removed,
/// ü as v.
const FINALS: [&str; 39] = [
    "iang", "iong", "uang", "ueng", "ang", "eng", "ing", "ong", "iao", "ian", "uai", "uan", "van",
    "ai", "ei", "ao", "ou", "an", "en", "in", "un", "vn", "ia", "ie", "iu", "ua", "uo", "ui", "ue",
    "ve", "er", "a", "o", "e", "i", "u", "v", "ng", "n",
];

/// A letter with its tone mark taken off, and the tone (0: none).
fn base(c: char) -> Option<(char, u8)> {
    let c = c.to_lowercase().next()?;
    Some(match c {
        'a' | 'e' | 'i' | 'o' | 'u' | 'v' => (c, 0),
        'ü' => ('v', 0),
        'ā' => ('a', 1),
        'á' => ('a', 2),
        'ǎ' => ('a', 3),
        'à' => ('a', 4),
        'ē' => ('e', 1),
        'é' => ('e', 2),
        'ě' => ('e', 3),
        'è' => ('e', 4),
        'ī' => ('i', 1),
        'í' => ('i', 2),
        'ǐ' => ('i', 3),
        'ì' => ('i', 4),
        'ō' => ('o', 1),
        'ó' => ('o', 2),
        'ǒ' => ('o', 3),
        'ò' => ('o', 4),
        'ū' => ('u', 1),
        'ú' => ('u', 2),
        'ǔ' => ('u', 3),
        'ù' => ('u', 4),
        'ǖ' => ('v', 1),
        'ǘ' => ('v', 2),
        'ǚ' => ('v', 3),
        'ǜ' => ('v', 4),
        'ń' => ('n', 2),
        'ň' => ('n', 3),
        'ǹ' => ('n', 4),
        'ḿ' => ('m', 2),
        c if c.is_ascii_lowercase() => (c, 0),
        _ => return None,
    })
}

/// Whether `s` (lower case, no tone marks) is a syllable: an initial and a
/// final, a final alone, the erhua r, or the interjections m, hm, hng.
fn is_syllable(s: &str) -> bool {
    const ALONE: [&str; 16] = [
        "a", "o", "e", "ai", "ei", "ao", "ou", "an", "en", "ang", "eng", "er", "r", "ng", "hm",
        "hng",
    ];
    ALONE.contains(&s)
        || INITIALS.iter().any(|i| {
            s.strip_prefix(i)
                .is_some_and(|f| !matches!(f, "" | "ng" | "n" | "er") && FINALS.contains(&f))
        })
}

/// Each syllable's byte range in `reading` and its tone (1–4, 5 neutral),
/// if `reading` splits into exactly `n` syllables.
pub fn tones(reading: &str, n: usize) -> Option<Vec<(Range<usize>, u8)>> {
    if n == 0 || reading.chars().count() > 80 {
        return None;
    }
    let chars: Vec<(usize, char)> = reading.char_indices().collect();
    let mut out = Vec::with_capacity(n);
    split(reading, &chars, 0, n, &mut out).then_some(out)
}

/// UTF-16 code-unit spans `(start, end, tone)` for `reading` matching the Han
/// characters of `headword`. Returns an empty vector when `reading` cannot be
/// split cleanly into one pinyin syllable per Han character.
pub fn tones_utf16(reading: &str, headword: &str) -> Vec<(u32, u32, u8)> {
    if reading.is_empty() || reading == headword {
        return Vec::new();
    }
    let n = headword.chars().filter(|&c| is_han(c)).count();
    let Some(byte_spans) = tones(reading, n) else {
        return Vec::new();
    };
    let mut utf16_at = vec![0u32; reading.len() + 1];
    let mut u16_pos = 0u32;
    for (byte_idx, ch) in reading.char_indices() {
        utf16_at[byte_idx] = u16_pos;
        u16_pos += ch.len_utf16() as u32;
    }
    utf16_at[reading.len()] = u16_pos;
    byte_spans
        .into_iter()
        .map(|(range, tone)| (utf16_at[range.start], utf16_at[range.end], tone))
        .collect()
}

fn split(
    reading: &str,
    chars: &[(usize, char)],
    mut i: usize,
    left: usize,
    out: &mut Vec<(Range<usize>, u8)>,
) -> bool {
    while i < chars.len() && matches!(chars[i].1, ' ' | '\'' | '’' | '-' | '·') {
        i += 1;
    }
    if i == chars.len() {
        return left == 0;
    }
    if left == 0 {
        return false;
    }
    // Longest first: a syllable is at most 6 letters (zhuang).
    let mut letters = String::new();
    let mut tone = 0;
    let mut ends = Vec::new();
    for (j, &(_, c)) in chars.iter().enumerate().skip(i).take(6) {
        let Some((b, t)) = base(c) else { break };
        letters.push(b);
        if t > 0 {
            if tone > 0 {
                break;
            }
            tone = t;
        }
        if is_syllable(&letters) {
            ends.push((j + 1, tone));
        }
    }
    for &(end, marked) in ends.iter().rev() {
        let (end, tone) = match chars.get(end) {
            Some(&(_, d @ '1'..='5')) => (end + 1, d as u8 - b'0'),
            _ => (end, if marked > 0 { marked } else { 5 }),
        };
        let to = chars.get(end).map_or(reading.len(), |c| c.0);
        out.push((chars[i].0..to, tone));
        if split(reading, chars, end, left - 1, out) {
            return true;
        }
        out.pop();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syl(reading: &str, n: usize) -> Option<Vec<(&str, u8)>> {
        tones(reading, n).map(|v| v.into_iter().map(|(r, t)| (&reading[r], t)).collect())
    }

    #[test]
    fn joined_and_spaced_readings_split_by_syllable() {
        assert_eq!(syl("xǐhuan", 2), Some(vec![("xǐ", 3), ("huan", 5)]));
        assert_eq!(syl("xǐ huān", 2), Some(vec![("xǐ", 3), ("huān", 1)]));
        assert_eq!(
            syl("shuōmènghuà", 3),
            Some(vec![("shuō", 1), ("mèng", 4), ("huà", 4)])
        );
        assert_eq!(syl("Xī'ān", 2), Some(vec![("Xī", 1), ("ān", 1)]));
        assert_eq!(syl("xiān", 1), Some(vec![("xiān", 1)]));
        assert_eq!(syl("nǚ'ér", 2), Some(vec![("nǚ", 3), ("ér", 2)]));
        assert_eq!(
            syl("yīdiǎnr", 3),
            Some(vec![("yī", 1), ("diǎn", 3), ("r", 5)])
        );
        assert_eq!(syl("gāoxìng", 2), Some(vec![("gāo", 1), ("xìng", 4)]));
        assert_eq!(syl("zhuàng", 1), Some(vec![("zhuàng", 4)]));
        assert_eq!(syl("shuo1 hua4", 2), Some(vec![("shuo1", 1), ("hua4", 4)]));
    }

    #[test]
    fn readings_that_dont_fit_get_no_tones() {
        assert_eq!(syl("ㄕㄨㄛ", 1), None);
        assert_eq!(syl("xǐhuan", 5), None);
        assert_eq!(syl("说", 1), None);
        assert_eq!(syl("", 0), None);
    }

    #[test]
    fn utf16_tone_spans_match_diacritics() {
        let spans = tones_utf16("xǐ huan", "喜欢");
        assert_eq!(spans, vec![(0, 2, 3), (3, 7, 5)]);
    }
}

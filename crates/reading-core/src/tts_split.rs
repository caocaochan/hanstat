//! Sentence splitting for Read Aloud TTS and `.hbook` clip alignment shared by
//! desktop (`src/desktop/tts_engine.rs`) and Android (`crates/android-reader/src/audio.rs`).

use crate::lang::Lang;
use crate::tree;
use std::ops::Range;

pub const SOFT_SPLIT: usize = 120;
pub const HARD_SPLIT: usize = 300;
const LATIN_SOFT_SPLIT: usize = 160;
const LATIN_HARD_SPLIT: usize = 320;

/// Common English, German, French, and Spanish abbreviations ending in `.`
/// that do not end a sentence. Checked case-insensitively on the word
/// immediately preceding `.`.
const ABBREVIATIONS: &[&str] = &[
    // English
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "rev", "gen", "col", "lt", "sgt", "capt",
    "vs", "etc", "fig", "no", "vol", "pp", "ed", "al", "inc", "ltd", "co", "jan", "feb", "mar",
    "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec", "a.m", "p.m", "e.g", "i.e",
    // German
    "hr", "fr", "bzw", "ca", "nr", "str", "tel", "vgl", "usw", "etc", "z.b", "d.h", "u.a", "o.ä",
    "s.o", "s.u", "v.a", "u.u", "i.d.r", "abs", "art", "bd", "kap", "s", "abb", "tab", "mio",
    "mrd", "jh", "geb", "gest", // French
    "m", "mme", "mmes", "mlle", "mlles", "mm", "av", "cf", "env", "ex", "p", "ch", "chap", "éd",
    "vol", "art", "t", "n", "ste", "mgr", // Spanish
    "sra", "srta", "dra", "ud", "uds", "vd", "vds", "dña", "gral", "lic", "ing", "arq", "avda",
    "pág", "págs", "cap", "núm", "ej", "p.ej", "aprox", "d.c", "a.c", "s.a", "s.l", "ee.uu",
    "atte", "coord", "depto", "dpto", "gob", "hnos", "máx", "mín", "obs", "pár", "pról", "sig",
    "sigs", "sta", "sto", "v.gr", // Indonesian
    "dll", "dsb", "dst", "dkk", "yth", "hlm", "jl", "tn", "ny", "sdr", "bpk", "k.h", "s.h", "r.ng",
    "drs", "dra", "ir", "hj", "kab", "kec", "kel", "tgl", "d.a", "u.p", "a.n", "s.d", "ybs",
];

pub fn ends_sentence(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

pub fn closer_char(c: char) -> bool {
    matches!(
        c,
        '」' | '』'
            | '”'
            | '’'
            | '）'
            | ')'
            | '》'
            | '】'
            | '〉'
            | '"'
            | '\''
            | '»'
            | '«'
            | '“'
            | '›'
            | '‹'
            | ']'
    )
}

/// True when the period at `chars[at]` is part of an abbreviation, initial,
/// decimal number, or German ordinal (`19. Jahrhundert`) rather than a sentence end.
fn is_non_terminal_period(chars: &[char], at: usize, lang: Lang) -> bool {
    if chars[at] != '.' {
        return false;
    }
    // Decimal or dotted number (`3.14`, `1.000`).
    if at > 0
        && chars[at - 1].is_ascii_digit()
        && chars.get(at + 1).is_some_and(|c| c.is_ascii_digit())
    {
        return true;
    }
    // Ellipsis (`...`) handled as normal end when followed by space/end; skip inner dots.
    if chars.get(at + 1) == Some(&'.') {
        return false;
    }
    // German ordinal (`19. Jahrhundert`, `3. Mai`, `1. Kapitel`): digits + `.` + space + letter.
    if lang.is_de() && at > 0 && chars[at - 1].is_ascii_digit() {
        let mut k = at + 1;
        while k < chars.len() && chars[k].is_whitespace() && chars[k] != '\n' && chars[k] != '\0' {
            k += 1;
        }
        if let Some(&next) = chars.get(k)
            && next.is_alphabetic()
        {
            return true;
        }
    }
    // Extract the word token ending at `at` (including interior dots like `z.B.`, `e.g.`).
    let mut start = at;
    while start > 0 && (chars[start - 1].is_alphabetic() || chars[start - 1] == '.') {
        start -= 1;
    }
    let word: String = chars[start..at].iter().collect();
    if word.is_empty() {
        return false;
    }
    // Single uppercase initial (`J. K. Rowling`, `M. Dupont`).
    if word.chars().count() == 1 && word.chars().next().is_some_and(char::is_uppercase) {
        return true;
    }
    let lower = word.to_lowercase();
    ABBREVIATIONS.contains(&lower.as_str())
}

fn sentence_end(chars: &[char], at: usize, lang: Lang) -> Option<usize> {
    let c = chars[at];
    let western_period = lang.is_ko() || lang.is_latin();
    if lang.is_latin() && c == '.' && is_non_terminal_period(chars, at, lang) {
        return None;
    }
    let western = western_period && matches!(c, '.' | '?' | '!');
    if !ends_sentence(c) && !western {
        return None;
    }
    // In Latin text, a semicolon does not end a spoken sentence unless past soft split.
    if lang.is_latin() && c == ';' {
        return None;
    }
    let mut end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&ch| {
                ends_sentence(ch)
                    || closer_char(ch)
                    || (western_period && ch == '.')
                    || (lang.is_latin() && ch == '…')
            })
            .count();
    // French closing guillemet follows a space/NNBSP after `.` / `!` / `?` (`« Bonjour ! »`).
    if lang.is_fr()
        && end + 1 < chars.len()
        && matches!(chars[end], ' ' | '\u{00A0}' | '\u{202F}')
        && chars[end + 1] == '»'
    {
        end += 2;
        while end < chars.len() && closer_char(chars[end]) {
            end += 1;
        }
    }
    (!western
        || chars
            .get(end)
            .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
    .then_some(end)
}

/// Split a chapter `chars` slice (with `\0` paragraph breaks) into sentence
/// character ranges with soft/hard length splits for TTS clip synthesis.
/// Keeps East Asian behavior byte-identical while adding abbreviation-safe,
/// word-boundary splitting for English, German, and French.
pub fn split_sentences_chars_for_lang(chars: &[char], lang: Lang) -> Vec<Range<u32>> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Range<u32>>, mut a: usize, mut b: usize| {
        let blank = |c: char| c.is_whitespace() || c == '\0';
        while a < b && blank(chars[a]) {
            a += 1;
        }
        while b > a && blank(chars[b - 1]) {
            b -= 1;
        }
        if chars[a..b].iter().any(|c| c.is_alphanumeric()) {
            out.push(a as u32..b as u32);
        }
    };
    let latin = lang.is_latin();
    let soft = if latin { LATIN_SOFT_SPLIT } else { SOFT_SPLIT };
    let hard = if latin { LATIN_HARD_SPLIT } else { HARD_SPLIT };
    let (n, mut start, mut i) = (chars.len(), 0, 0);
    while i < n {
        let c = chars[i];
        if c == '\0' || c == '\n' {
            push(&mut out, start, i);
            i += 1;
            start = i;
            continue;
        }
        i += 1;
        let len = i - start;
        if let Some(end) = sentence_end(chars, i - 1, lang) {
            i = end;
            push(&mut out, start, i);
            start = i;
        } else if len >= soft
            && matches!(c, '，' | '、' | '：' | ',' | ';' | ':' | '—' | '–' | '…')
            && (!latin
                || chars
                    .get(i)
                    .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
        {
            push(&mut out, start, i);
            start = i;
        } else if len >= hard {
            if latin {
                // Back up to the nearest whitespace so Latin words are never cut in half.
                let cut = (start + 1..i)
                    .rev()
                    .find(|&k| chars[k].is_whitespace())
                    .unwrap_or(i);
                push(&mut out, start, cut);
                i = cut;
                while i < n && chars[i].is_whitespace() && chars[i] != '\n' && chars[i] != '\0' {
                    i += 1;
                }
                start = i;
            } else {
                push(&mut out, start, i);
                start = i;
            }
        }
    }
    push(&mut out, start, n);
    out
}

/// Split a paragraph into `(byte_range, text)` sentence spans using the exact
/// same rules as [`split_sentences_chars_for_lang`] so desktop and Android generate
/// identical sentence strings and `xxh64` clip keys across sync and `.hbook`.
pub fn split_sentences_for_lang(para: &str, lang: Lang) -> Vec<(Range<usize>, String)> {
    let mut chars = Vec::with_capacity(para.len() / 2);
    let mut char_bytes = Vec::with_capacity(para.len() / 2 + 1);
    for (byte_idx, ch) in para.char_indices() {
        chars.push(ch);
        char_bytes.push(byte_idx);
    }
    char_bytes.push(para.len());
    split_sentences_chars_for_lang(&chars, lang)
        .into_iter()
        .filter_map(|r| {
            let b0 = *char_bytes.get(r.start as usize)?;
            let b1 = *char_bytes.get(r.end as usize)?;
            (b0 < b1).then(|| (b0..b1, para[b0..b1].to_owned()))
        })
        .collect()
}

/// Split a paragraph into `(byte_range, trimmed_text)` sentence spans at
/// CJK/Latin sentence boundaries, keeping trailing closing quotes/brackets
/// attached to the sentence.
pub fn split_sentences(para: &str) -> Vec<(Range<usize>, String)> {
    let mut out = split_sentences_for_lang(para, Lang::Zh);
    if out.is_empty() && !para.trim().is_empty() {
        out.push((0..para.len(), para.trim().to_owned()));
    }
    out
}

/// Split a paragraph into spoken sentences containing at least one character
/// counted by `lang` (skipping English translations, notes, and pure punctuation).
pub fn split_spoken_sentences(para: &str, lang: Lang) -> Vec<(Range<usize>, String)> {
    split_sentences_for_lang(para, lang)
        .into_iter()
        .filter(|(_, s)| s.chars().any(|c| tree::counted(lang, c)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_spoken_sentences_and_keeps_closing_quotes() {
        let s = "他说：“你好！”\nHello world.\n她笑了。";
        let spoken = split_spoken_sentences(s, Lang::Zh);
        assert_eq!(spoken.len(), 2);
        assert_eq!(spoken[0].1, "他说：“你好！”");
        assert_eq!(spoken[1].1, "她笑了。");
    }

    #[test]
    fn splits_char_slices_with_korean_western_periods() {
        let chars: Vec<char> = "안녕하세요. 반갑습니다!".chars().collect();
        let ranges = split_sentences_chars_for_lang(&chars, Lang::Ko);
        assert_eq!(ranges.len(), 2);
        let s0: String = chars[ranges[0].start as usize..ranges[0].end as usize]
            .iter()
            .collect();
        let s1: String = chars[ranges[1].start as usize..ranges[1].end as usize]
            .iter()
            .collect();
        assert_eq!(s0, "안녕하세요.");
        assert_eq!(s1, "반갑습니다!");
    }

    #[test]
    fn desktop_and_android_splitters_match_exactly() {
        for (lang, text) in [
            (
                Lang::Zh,
                "他说：“你好；世界。”\n又一句……继续走，".to_owned()
                    + &"走".repeat(130)
                    + "，完了。",
            ),
            (
                Lang::Ko,
                "안녕하세요. 반갑습니다! 잘 지내셨어요?".to_owned(),
            ),
            (
                Lang::Ja,
                "「本当ですか？」彼は言った。静かだった。".to_owned(),
            ),
        ] {
            let desktop: Vec<String> = split_spoken_sentences(&text, lang)
                .into_iter()
                .map(|(_, s)| s)
                .collect();
            let chars: Vec<char> = text.chars().collect();
            let android: Vec<String> = split_sentences_chars_for_lang(&chars, lang)
                .into_iter()
                .filter(|r| {
                    chars[r.start as usize..r.end as usize]
                        .iter()
                        .any(|&c| tree::counted(lang, c))
                })
                .map(|r| chars[r.start as usize..r.end as usize].iter().collect())
                .collect();
            assert_eq!(desktop, android, "mismatch for {lang:?}");
        }
    }

    #[test]
    fn western_sentence_splitting_respects_abbreviations_and_word_bounds() {
        let en =
            "Mr. Holmes spoke to Dr. Watson at 3.14 p.m. regarding J. K. Smith. Did he agree? Yes!";
        let en_s: Vec<String> = split_spoken_sentences(en, Lang::En)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            en_s,
            vec![
                "Mr. Holmes spoke to Dr. Watson at 3.14 p.m. regarding J. K. Smith.",
                "Did he agree?",
                "Yes!",
            ]
        );

        let de = "Im 19. Jahrhundert lebte z.B. Dr. Weber in Berlin. Er rief seine Mutter an.";
        let de_s: Vec<String> = split_spoken_sentences(de, Lang::De)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            de_s,
            vec![
                "Im 19. Jahrhundert lebte z.B. Dr. Weber in Berlin.",
                "Er rief seine Mutter an.",
            ]
        );

        let fr = "M. Dupont dit : « Bonjour ! » Mme. Martin répondit aussitôt.";
        let fr_s: Vec<String> = split_spoken_sentences(fr, Lang::Fr)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            fr_s,
            vec![
                "M. Dupont dit : « Bonjour ! »",
                "Mme. Martin répondit aussitôt.",
            ]
        );

        let es = "El Sr. García visitó a la Dra. López en la pág. 12. ¡Qué sorpresa! ¿Cómo está Ud. hoy?";
        let es_s: Vec<String> = split_spoken_sentences(es, Lang::Es)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            es_s,
            vec![
                "El Sr. García visitó a la Dra. López en la pág. 12.",
                "¡Qué sorpresa!",
                "¿Cómo está Ud. hoy?",
            ]
        );

        let id = "K.H. Ahmad membeli buku, pena, dll. seharga Rp50.000,00 di Jl. Merdeka hlm. 12. Apakah kamu setuju? Tentu saja!";
        let id_s: Vec<String> = split_spoken_sentences(id, Lang::Id)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            id_s,
            vec![
                "K.H. Ahmad membeli buku, pena, dll. seharga Rp50.000,00 di Jl. Merdeka hlm. 12.",
                "Apakah kamu setuju?",
                "Tentu saja!",
            ]
        );

        // Hard split never cuts a Latin word in half.
        let long = "word ".repeat(90);
        for (_, piece) in split_spoken_sentences(&long, Lang::En) {
            assert!(
                piece.split_whitespace().all(|w| w == "word"),
                "split mid-word: {piece:?}"
            );
        }
    }
}

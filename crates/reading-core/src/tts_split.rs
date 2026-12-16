//! Sentence splitting for Read Aloud TTS and `.hbook` clip alignment shared by
//! desktop (`src/desktop/tts_engine.rs`) and Android (`crates/android-reader/src/audio.rs`).

use crate::lang::Lang;
use crate::tree;
use std::ops::Range;

pub const SOFT_SPLIT: usize = 120;
pub const HARD_SPLIT: usize = 300;

pub fn ends_sentence(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

pub fn closer_char(c: char) -> bool {
    matches!(
        c,
        '」' | '』' | '”' | '’' | '）' | ')' | '》' | '】' | '〉' | '"' | '\''
    )
}

fn sentence_end(chars: &[char], at: usize, western_period: bool) -> Option<usize> {
    let c = chars[at];
    let western = western_period && matches!(c, '.' | '?' | '!');
    if !ends_sentence(c) && !western {
        return None;
    }
    let end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&ch| {
                ends_sentence(ch) || closer_char(ch) || (western_period && ch == '.')
            })
            .count();
    (!western
        || chars
            .get(end)
            .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
    .then_some(end)
}

/// Split a chapter `chars` slice (with `\0` paragraph breaks) into sentence
/// character ranges with soft/hard length splits for TTS clip synthesis.
pub fn split_sentences_chars(chars: &[char], korean: bool) -> Vec<Range<u32>> {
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
        if let Some(end) = sentence_end(chars, i - 1, korean) {
            i = end;
            push(&mut out, start, i);
            start = i;
        } else if (len >= SOFT_SPLIT && matches!(c, '，' | '、' | '：' | ',' | ':' | '—' | '…'))
            || len >= HARD_SPLIT
        {
            push(&mut out, start, i);
            start = i;
        }
    }
    push(&mut out, start, n);
    out
}

/// Split a paragraph into `(byte_range, text)` sentence spans using the exact
/// same rules as [`split_sentences_chars`] so desktop and Android generate
/// identical sentence strings and `xxh64` clip keys across sync and `.hbook`.
pub fn split_sentences_for_lang(para: &str, lang: Lang) -> Vec<(Range<usize>, String)> {
    let mut chars = Vec::with_capacity(para.len() / 2);
    let mut char_bytes = Vec::with_capacity(para.len() / 2 + 1);
    for (byte_idx, ch) in para.char_indices() {
        chars.push(ch);
        char_bytes.push(byte_idx);
    }
    char_bytes.push(para.len());
    split_sentences_chars(&chars, lang.is_ko())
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
        let ranges = split_sentences_chars(&chars, true);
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
            let android: Vec<String> = split_sentences_chars(&chars, lang.is_ko())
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
}

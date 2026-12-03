//! Hangul syllables to jamo and back, for the Korean deinflector
//! ([`super::ko`]): rules act on half a syllable (갔 = 가 + ㅆ), so a word is
//! taken apart into compatibility jamo first. Complex vowels and finals are
//! split into their simple letters (ㅘ → ㅗㅏ, ㄳ → ㄱㅅ), which keeps every
//! suffix rule a plain string ending. [`compose`] puts them together again,
//! as a reader would: a consonant before a vowel starts a syllable.

const S_BASE: u32 = 0xAC00;
const S_END: u32 = 0xD7A3;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;

const INITIALS: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ',
    'ㅌ', 'ㅍ', 'ㅎ',
];
const VOWELS: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ',
    'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];
/// Finals; index 0 is "no final".
const FINALS: [char; 28] = [
    '\0', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ',
    'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
/// Complex vowels and their simple letters.
const VOWEL_PAIRS: [(char, char, char); 7] = [
    ('ㅘ', 'ㅗ', 'ㅏ'),
    ('ㅙ', 'ㅗ', 'ㅐ'),
    ('ㅚ', 'ㅗ', 'ㅣ'),
    ('ㅝ', 'ㅜ', 'ㅓ'),
    ('ㅞ', 'ㅜ', 'ㅔ'),
    ('ㅟ', 'ㅜ', 'ㅣ'),
    ('ㅢ', 'ㅡ', 'ㅣ'),
];
/// Complex finals and their simple letters.
const FINAL_PAIRS: [(char, char, char); 11] = [
    ('ㄳ', 'ㄱ', 'ㅅ'),
    ('ㄵ', 'ㄴ', 'ㅈ'),
    ('ㄶ', 'ㄴ', 'ㅎ'),
    ('ㄺ', 'ㄹ', 'ㄱ'),
    ('ㄻ', 'ㄹ', 'ㅁ'),
    ('ㄼ', 'ㄹ', 'ㅂ'),
    ('ㄽ', 'ㄹ', 'ㅅ'),
    ('ㄾ', 'ㄹ', 'ㅌ'),
    ('ㄿ', 'ㄹ', 'ㅍ'),
    ('ㅀ', 'ㄹ', 'ㅎ'),
    ('ㅄ', 'ㅂ', 'ㅅ'),
];

/// A precomposed Hangul syllable (가–힣).
pub fn is_syllable(c: char) -> bool {
    (S_BASE..=S_END).contains(&(c as u32))
}

/// Hangul of any kind: syllables, compatibility jamo, conjoining jamo.
pub fn is_hangul(c: char) -> bool {
    is_syllable(c)
        || matches!(c, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{A960}'..='\u{A97F}' | '\u{D7B0}'..='\u{D7FF}')
}

/// A compatibility vowel letter (ㅏ–ㅣ).
pub fn is_vowel(c: char) -> bool {
    ('ㅏ'..='ㅣ').contains(&c)
}

/// A compatibility consonant letter (ㄱ–ㅎ).
pub fn is_consonant(c: char) -> bool {
    ('ㄱ'..='ㅎ').contains(&c)
}

/// Push `c`'s jamo onto `out`: a syllable split into initial, simple vowels
/// and simple finals; anything else as it is.
pub fn push_jamo(c: char, out: &mut Vec<char>) {
    if !is_syllable(c) {
        out.push(c);
        return;
    }
    let s = c as u32 - S_BASE;
    let (l, v, t) = (
        s / (V_COUNT * T_COUNT),
        (s / T_COUNT) % V_COUNT,
        s % T_COUNT,
    );
    out.push(INITIALS[l as usize]);
    let v = VOWELS[v as usize];
    match VOWEL_PAIRS.iter().find(|p| p.0 == v) {
        Some(&(_, a, b)) => out.extend([a, b]),
        None => out.push(v),
    }
    if t > 0 {
        let f = FINALS[t as usize];
        match FINAL_PAIRS.iter().find(|p| p.0 == f) {
            Some(&(_, a, b)) => out.extend([a, b]),
            None => out.push(f),
        }
    }
}

/// `s` as jamo ([`push_jamo`]).
pub fn decompose(s: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        push_jamo(c, &mut out);
    }
    out
}

fn vowel_pair(a: char, b: char) -> Option<char> {
    VOWEL_PAIRS
        .iter()
        .find(|p| p.1 == a && p.2 == b)
        .map(|p| p.0)
}

fn final_pair(a: char, b: char) -> Option<char> {
    FINAL_PAIRS
        .iter()
        .find(|p| p.1 == a && p.2 == b)
        .map(|p| p.0)
}

fn index(table: &[char], c: char) -> Option<u32> {
    table.iter().position(|&x| x == c).map(|i| i as u32)
}

/// Jamo put back together into syllables, appended to `out`. A consonant
/// followed by a vowel starts a syllable; a consonant not followed by a
/// vowel closes the one before (two may make a complex final). Letters that
/// make no syllable are kept as they are.
pub fn compose_into(j: &[char], out: &mut String) {
    let vowel_at = |i: usize| j.get(i).is_some_and(|&c| is_vowel(c));
    let mut i = 0;
    while i < j.len() {
        let c = j[i];
        let Some(l) = index(&INITIALS, c).filter(|_| vowel_at(i + 1)) else {
            out.push(c);
            i += 1;
            continue;
        };
        let mut v = j[i + 1];
        i += 2;
        if let Some(pair) = j.get(i).and_then(|&b| vowel_pair(v, b)) {
            v = pair;
            i += 1;
        }
        let mut t = 0;
        if let Some(f) = j
            .get(i)
            .copied()
            .filter(|_| !vowel_at(i + 1))
            .and_then(|f| index(&FINALS, f).filter(|&x| x > 0).map(|x| (f, x)))
        {
            t = f.1;
            i += 1;
            if let Some(pair) = j
                .get(i)
                .filter(|_| !vowel_at(i + 1))
                .and_then(|&b| final_pair(f.0, b))
            {
                t = index(&FINALS, pair).unwrap_or(t);
                i += 1;
            }
        }
        let v = index(&VOWELS, v).unwrap_or(0);
        out.push(char::from_u32(S_BASE + (l * V_COUNT + v) * T_COUNT + t).unwrap_or('?'));
    }
}

/// Jamo put back together ([`compose_into`]).
pub fn compose(j: &[char]) -> String {
    let mut s = String::with_capacity(j.len() * 2);
    compose_into(j, &mut s);
    s
}

/// The syllables of `s` (other characters not counted).
pub fn syllables(s: &str) -> usize {
    s.chars().filter(|&c| is_syllable(c)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_syllable() {
        for u in S_BASE..=S_END {
            let c = char::from_u32(u).unwrap();
            let j = decompose(&c.to_string());
            assert_eq!(compose(&j), c.to_string(), "{c} {j:?}");
        }
    }

    #[test]
    fn splits_complex_letters() {
        assert_eq!(decompose("봐"), vec!['ㅂ', 'ㅗ', 'ㅏ']);
        assert_eq!(decompose("값"), vec!['ㄱ', 'ㅏ', 'ㅂ', 'ㅅ']);
        assert_eq!(decompose("삶"), vec!['ㅅ', 'ㅏ', 'ㄹ', 'ㅁ']);
        assert_eq!(decompose("a가"), vec!['a', 'ㄱ', 'ㅏ']);
    }

    #[test]
    fn composes_words() {
        for w in [
            "먹었어요",
            "갔다",
            "닭고기",
            "앉아서",
            "읽으면",
            "괜찮아",
            "외워",
            "값어치",
        ] {
            assert_eq!(compose(&decompose(w)), w);
        }
        // A consonant before a vowel starts the next syllable.
        assert_eq!(compose(&['ㄱ', 'ㅏ', 'ㅂ', 'ㅅ', 'ㅇ', 'ㅣ']), "값이");
        assert_eq!(compose(&['ㄷ', 'ㅡ', 'ㄹ', 'ㅇ', 'ㅓ']), "들어");
        // Stray letters stay.
        assert_eq!(compose(&['ㅂ']), "ㅂ");
        assert_eq!(compose(&['ㄱ', 'ㅏ', 'ㄸ']), "가ㄸ");
    }

    #[test]
    fn kinds() {
        assert!(is_syllable('한') && !is_syllable('ㅎ') && !is_syllable('漢'));
        assert!(is_hangul('ㅎ') && is_hangul('한') && !is_hangul('a'));
        assert_eq!(syllables("나는 a"), 2);
    }
}

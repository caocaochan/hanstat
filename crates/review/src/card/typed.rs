//! Compares what was typed with the answer, letter by letter.

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Right,
    Wrong,
    /// In the answer, but not typed.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Compared {
    pub same: bool,
    pub typed: Vec<(Mark, String)>,
    pub right: Vec<(Mark, String)>,
}

/// Longer texts are only compared as a whole.
const LONG: usize = 2000;

fn fold(c: char, loose: bool) -> Vec<char> {
    let s = c.to_string();
    let s: String = s.nfkc().collect::<String>().to_lowercase();
    let mut out: Vec<char> = if loose {
        s.nfd().filter(|c| !is_combining_mark(*c)).collect()
    } else {
        s.chars().collect()
    };
    // Written differently by every keyboard.
    for c in &mut out {
        *c = match *c {
            '’' | '‘' | '`' => '\'',
            '“' | '”' => '"',
            '–' | '—' => '-',
            c => c,
        };
    }
    out
}

/// `wang4` as `wàng`, `lv4` as `lǜ`.
fn marks(s: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in s.chars() {
        if c.is_ascii_alphabetic() || c == 'ü' || c == 'Ü' || c == ':' {
            word.push(c);
            continue;
        }
        let tone = c.to_digit(10).filter(|t| (1..=5).contains(t));
        match tone {
            Some(t) if !word.is_empty() => out.push_str(&mark(&word, t)),
            _ => {
                out.push_str(&word);
                out.push(c);
            }
        }
        word.clear();
    }
    out.push_str(&word);
    out.nfc().collect()
}

fn mark(word: &str, tone: u32) -> String {
    let word = word.replace("u:", "ü").replace(['v', 'V'], "ü");
    let sign = ['\u{304}', '\u{301}', '\u{30c}', '\u{300}'].get(tone as usize - 1);
    let chars: Vec<char> = word.chars().collect();
    let low: Vec<char> = word.to_lowercase().chars().collect();
    let vowel = |c: &char| "aeiouü".contains(*c);
    let at = low
        .iter()
        .position(|c| matches!(c, 'a' | 'e'))
        .or_else(|| low.windows(2).position(|w| w == ['o', 'u']))
        .or_else(|| low.iter().rposition(vowel));
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        out.push(*c);
        if let (Some(sign), true) = (sign, Some(i) == at) {
            out.push(*sign);
        }
    }
    out
}

fn has_tones(s: &str) -> bool {
    s.nfd()
        .any(|c| matches!(c, '\u{304}' | '\u{301}' | '\u{30c}' | '\u{300}'))
}

/// `loose`: accents don't count. Case, full-width letters and spaces never
/// do, and tones may be typed as numbers.
pub fn compare(right: &str, typed: &str, loose: bool) -> Compared {
    let right: String = right.trim().nfc().collect();
    let mut typed: String = typed.trim().nfc().collect();
    if has_tones(&right) && !right.contains(|c: char| c.is_ascii_digit()) {
        typed = marks(&typed);
    }
    let split = |s: &str| -> Vec<(char, Vec<char>)> {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| (c, fold(c, loose)))
            .collect()
    };
    let (r, t) = (split(&right), split(&typed));
    let same = r.len() == t.len() && r.iter().zip(&t).all(|(a, b)| a.1 == b.1);
    if same || r.len() > LONG || t.len() > LONG {
        let mark = if same { Mark::Right } else { Mark::Wrong };
        let whole = |s: String, m| if s.is_empty() { vec![] } else { vec![(m, s)] };
        return Compared {
            same,
            typed: whole(typed, mark),
            right: whole(right, if same { mark } else { Mark::Missing }),
        };
    }
    // Longest common part, from the end.
    let wide = t.len() + 1;
    let mut best = vec![0u16; (r.len() + 1) * wide];
    for i in (0..r.len()).rev() {
        for j in (0..t.len()).rev() {
            best[i * wide + j] = if r[i].1 == t[j].1 {
                best[(i + 1) * wide + j + 1] + 1
            } else {
                best[(i + 1) * wide + j].max(best[i * wide + j + 1])
            };
        }
    }
    let (mut ok_r, mut ok_t) = (vec![false; r.len()], vec![false; t.len()]);
    let (mut i, mut j) = (0, 0);
    while i < r.len() && j < t.len() {
        if r[i].1 == t[j].1 {
            (ok_r[i], ok_t[j]) = (true, true);
            i += 1;
            j += 1;
        } else if best[(i + 1) * wide + j] >= best[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let runs = |s: &str, ok: &[bool], bad: Mark| {
        let mut out: Vec<(Mark, String)> = vec![];
        let mut n = 0;
        for c in s.chars() {
            let mark = if c.is_whitespace() {
                out.last().map_or(Mark::Right, |l| l.0)
            } else {
                n += 1;
                if ok[n - 1] { Mark::Right } else { bad }
            };
            match out.last_mut() {
                Some(last) if last.0 == mark => last.1.push(c),
                _ => out.push((mark, c.into())),
            }
        }
        out
    };
    Compared {
        same,
        typed: runs(&typed, &ok_t, Mark::Wrong),
        right: runs(&right, &ok_r, Mark::Missing),
    }
}

//! Lexicon check after the model (s2tw only), the runtime port of `training/lexicon_check.py`.
//!
//! In the folded (common-forms) output, an option's evidence at position i is the longest headword
//! (2-6 characters) covering i with that option in place, or the length of a mined collocation pattern
//! around i whose winning option it is. A decision the model made with score ≤ `max_score` switches to
//! the single option with strictly more evidence than the model's choice.
//!
//! Data (`lexicon_check.py --export`): `lexicon-colloc.tsv`: source, pattern id, neighbour 1,
//! neighbour 2 (`-` for none), winning option; and optionally `lexicon-words.txt`, one headword per line.
//! The default data is the strict version the user chose on 2026-12-14: two-sided patterns (a_b, ab_,
//! _ab) only and no headwords, because one-sided patterns and one-variant headwords broke too many
//! correct decisions (被_ from 被系統 turning 被繫 into 被系; 矇著, 沖天).
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::Error;

/// Neighbour offsets of each collocation pattern; must match `lexicon_check.PATTERNS`.
pub const PATTERNS: [&[isize]; 5] = [&[-1], &[1], &[-2, -1], &[-1, 1], &[1, 2]];
const LONGEST: usize = 6;

pub struct Lexicon {
    words: HashSet<Box<[char]>>,
    colloc: HashMap<(char, u8, char, char), char>,
    /// Only decisions the model made with at most this score are checked.
    pub max_score: f32,
}

impl Lexicon {
    pub fn load(dir: &Path) -> Result<Lexicon, Error> {
        // The word list is optional: the default (strict) data has only two-sided collocations.
        let words = std::fs::read_to_string(dir.join("lexicon-words.txt")).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Ok(String::new())
            } else {
                Err(e)
            }
        })?;
        Lexicon::from_texts(
            &words,
            &std::fs::read_to_string(dir.join("lexicon-colloc.tsv"))?,
        )
    }

    /// From the texts of `lexicon-words.txt` (may be empty) and `lexicon-colloc.tsv`.
    pub fn from_texts(words: &str, colloc_tsv: &str) -> Result<Lexicon, Error> {
        let words = words
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.chars().collect::<Box<[char]>>())
            .collect();
        let mut colloc = HashMap::new();
        for line in colloc_tsv.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let one = |s: &str| {
                s.chars()
                    .next()
                    .ok_or_else(|| format!("lexicon-colloc.tsv: {line}"))
            };
            let n2 = if f[3] == "-" { '\0' } else { one(f[3])? };
            colloc.insert((one(f[0])?, f[1].parse()?, one(f[2])?, n2), one(f[4])?);
        }
        Ok(Lexicon {
            words,
            colloc,
            max_score: 0.95,
        })
    }

    /// Support for `option` at `i` in `text` (other positions as they are); 0 = none.
    pub fn evidence(&self, text: &[char], i: usize, option: char, source: char) -> usize {
        let mut best = 0;
        let mut chars: Vec<char> =
            text[i.saturating_sub(LONGEST - 1)..(i + LONGEST).min(text.len())].to_vec();
        let at = i - i.saturating_sub(LONGEST - 1);
        chars[at] = option;
        for n in (2..=LONGEST).rev() {
            if chars.len() < n {
                continue;
            }
            let first = at.saturating_sub(n - 1);
            let last = at.min(chars.len() - n);
            if (first..=last).any(|s| self.words.contains(&chars[s..s + n])) {
                best = n;
                break;
            }
        }
        for (pid, offs) in PATTERNS.iter().enumerate() {
            let pos: Option<Vec<char>> = offs
                .iter()
                .map(|&o| {
                    i.checked_add_signed(o)
                        .filter(|&j| j < text.len())
                        .map(|j| text[j])
                })
                .collect();
            let Some(pos) = pos else { continue };
            let key = (
                source,
                pid as u8,
                pos[0],
                pos.get(1).copied().unwrap_or('\0'),
            );
            if self.colloc.get(&key) == Some(&option) {
                best = best.max(offs.len() + 1);
            }
        }
        best
    }

    /// The option to use instead of `chosen`, if any (`options` in folded forms, deduplicated).
    pub fn check(
        &self,
        text: &[char],
        i: usize,
        chosen: char,
        options: &[char],
        source: char,
    ) -> Option<char> {
        let ev: Vec<usize> = options
            .iter()
            .map(|&o| self.evidence(text, i, o, source))
            .collect();
        let top = *ev.iter().max()?;
        let mut winners = options.iter().zip(&ev).filter(|(_, e)| **e == top);
        let (&winner, _) = winners.next()?;
        if winners.next().is_some() {
            return None;
        }
        let current = options
            .iter()
            .position(|&o| o == chosen)
            .map_or(0, |k| ev[k]);
        (top > current).then_some(winner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon() -> Lexicon {
        let words = ["麵包", "裡面", "麵條"]
            .iter()
            .map(|w| w.chars().collect())
            .collect();
        let colloc = HashMap::from([(('面', 0, '吃', '\0'), '麵')]);
        Lexicon {
            words,
            colloc,
            max_score: 0.95,
        }
    }

    fn check(text: &str, i: usize, chosen: char) -> Option<char> {
        let text: Vec<char> = text.chars().collect();
        lexicon().check(&text, i, chosen, &['面', '麵'], '面')
    }

    #[test]
    fn collocation_and_headwords_switch() {
        assert_eq!(check("我想吃面了", 3, '面'), Some('麵'), "吃_ collocation");
        assert_eq!(check("一碗面條", 2, '面'), Some('麵'), "headword 麵條");
        assert_eq!(check("一碗麵條", 2, '麵'), None, "already right");
    }

    #[test]
    fn ties_keep_the_model() {
        // 裡面 and 麵包 are both two-character words: no switch either way.
        assert_eq!(check("裡面包括", 1, '麵'), None);
        assert_eq!(check("裡面包括", 1, '面'), None);
    }
}

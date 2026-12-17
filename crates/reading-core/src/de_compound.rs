//! Dynamic-programming German compound noun (*Komposita*) splitter.
//!
//! Splits unlisted German compounds (e.g. `Krankenhausaufenthalt` →
//! `["Krankenhaus", "Aufenthalt"]`, `Schulhof` → `["Schule", "Hof"]`,
//! `Schifffahrt` → `["Schiff", "Fahrt"]`, `Geburtstagsgeschenk` →
//! `["Geburt", "Tag", "Geschenk"]`) into dictionary-verified constituents
//! while handling German *Fugenlaute* (`-s-`, `-es-`, `-n-`, `-en-`, `-er-`, `-e-`),
//! stem `-e` deletion, and triple-consonant restoration.

use crate::eu_morph::capitalize_first;

/// Minimum length (in chars) of a compound before attempting decomposition.
pub const MIN_COMPOUND_CHARS: usize = 8;
/// Minimum length (in chars) of each constituent.
const MIN_PART_CHARS: usize = 3;
/// Maximum number of parts in a compound split.
const MAX_PARTS: usize = 4;

/// Linking elements (*Fugenlaute*) that may appear between non-final constituents.
const FUGEN: &[&str] = &["", "s", "es", "n", "en", "er", "e"];

/// Resolve one constituent slice `slice` (lowercase) against `is_known`, returning
/// the matched dictionary headword (preferring capitalized noun, then lowercase).
fn resolve_part(slice: &str, is_final: bool, is_known: &dyn Fn(&str) -> bool) -> Option<String> {
    if slice.chars().count() < MIN_PART_CHARS {
        return None;
    }

    // 1. Direct match (capitalized noun first, then lowercase adj/verb/prep)
    let cap = capitalize_first(slice);
    if is_known(&cap) {
        return Some(cap);
    }
    if is_known(slice) {
        return Some(slice.to_owned());
    }

    // 2. For the final head noun, also allow German noun declension/plural stripping
    //    (`Krankenhausaufenthalte` → `Aufenthalt`).
    if is_final {
        for cand in crate::de::deinflect(&cap) {
            if cand.text.chars().count() >= MIN_PART_CHARS && is_known(&cand.text) {
                return Some(cand.text);
            }
        }
    }

    // 3. Non-final modifier stem adjustments:
    if !is_final {
        // Stem `-e` deletion (`Schul+hof` → `Schule`, `Sonn+tag` → `Sonne`, `Aug+apfel` → `Auge`)
        let cap_e = format!("{cap}e");
        if is_known(&cap_e) {
            return Some(cap_e);
        }
        // Verb stem modifier (`Schreib+tisch` → `schreiben`, `Les+buch` / `Lese+buch` → `lesen`)
        let verb_en = format!("{slice}en");
        if is_known(&verb_en) {
            return Some(verb_en);
        }
        if let Some(base) = slice.strip_suffix('e')
            && base.chars().count() >= MIN_PART_CHARS
        {
            let verb_en2 = format!("{base}en");
            if is_known(&verb_en2) {
                return Some(verb_en2);
            }
        }
    }

    None
}

/// Decompose a German compound word into 2..=4 dictionary-verified constituents.
///
/// Returns `None` if `word` is shorter than [`MIN_COMPOUND_CHARS`] or cannot be
/// cleanly partitioned into known constituents. Prefers fewest parts and longer,
/// balanced constituents (`Krankenhaus + Aufenthalt` over `Krank + en + Haus + ...`).
pub fn split_compound(word: &str, is_known: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let chars: Vec<char> = word.trim().to_lowercase().chars().collect();
    let n = chars.len();
    if n < MIN_COMPOUND_CHARS || !chars.iter().all(|c| c.is_alphabetic()) {
        return None;
    }

    // Build byte-offset table for char indices.
    let lower: String = chars.iter().collect();
    let mut c2b: Vec<usize> = lower.char_indices().map(|(b, _)| b).collect();
    c2b.push(lower.len());

    // DP state: `dp[i]` = best `(score, parts)` covering `chars[i..n]`.
    // Higher score is better: strongly prefer fewer parts, reward longer minimum constituent,
    // penalize Fugenlaute slightly so exact boundaries win over accidental `-s-`/`-e-` splits.
    let mut dp: Vec<Option<(i32, Vec<String>)>> = vec![None; n + 1];
    dp[n] = Some((0, Vec::new()));

    for i in (0..n).rev() {
        // Must leave room for at least MIN_PART_CHARS.
        if n - i < MIN_PART_CHARS {
            continue;
        }
        let mut best: Option<(i32, Vec<String>)> = None;

        // Option A: whole remaining suffix `chars[i..n]` as the final constituent
        // (only allowed if `i > 0`, since we want a multi-part split of `0..n`).
        if i > 0 {
            let slice = &lower[c2b[i]..c2b[n]];
            if let Some(head) = resolve_part(slice, true, &is_known) {
                let len_bonus = ((n - i).min(12) as i32) * 12;
                best = Some((len_bonus, vec![head]));
            }
        }

        // Option B: split `chars[i..j]` (+ optional Fugenlaut `f`) + `dp[j + f.len()]`.
        for j in (i + MIN_PART_CHARS)..=(n.saturating_sub(MIN_PART_CHARS)) {
            let left_slice = &lower[c2b[i]..c2b[j]];
            let Some(left_head) = resolve_part(left_slice, false, &is_known) else {
                continue;
            };

            // Try standard Fugenlaute `f` starting at `j`.
            for &fuge in FUGEN {
                let fchars = fuge.chars().count();
                let next_i = j + fchars;
                if next_i + MIN_PART_CHARS > n {
                    continue;
                }
                if !fuge.is_empty() && !lower[c2b[j]..c2b[next_i]].eq(fuge) {
                    continue;
                }
                let Some((rest_score, ref rest_parts)) = dp[next_i] else {
                    continue;
                };
                if rest_parts.len() + 1 > MAX_PARTS {
                    continue;
                }
                // Score: strong penalty per split (-120) so 2-part splits beat 3-part splits,
                // mild penalty for using a Fugenlaut (-8), length bonus for balanced parts.
                let part_len = (j - i).min(12) as i32;
                let fuge_pen = if fuge.is_empty() { 0 } else { 8 };
                let score = rest_score + part_len * 12 - 120 - fuge_pen;
                if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                    let mut parts = Vec::with_capacity(rest_parts.len() + 1);
                    parts.push(left_head.clone());
                    parts.extend(rest_parts.iter().cloned());
                    best = Some((score, parts));
                }
            }

            // Old orthography triple-consonant collapse (`Schiffahrt` → `Schiff` + `Fahrt`):
            // if `left_slice` ends in doubled consonant `CC`, try starting the next part at `j - 1`!
            if j >= i + 4 && chars[j - 1] == chars[j - 2] {
                let next_i = j - 1;
                if let Some((rest_score, ref rest_parts)) = dp[next_i]
                    && rest_parts.len() < MAX_PARTS
                {
                    let part_len = (j - i).min(12) as i32;
                    let score = rest_score + part_len * 12 - 130;
                    if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                        let mut parts = Vec::with_capacity(rest_parts.len() + 1);
                        parts.push(left_head.clone());
                        parts.extend(rest_parts.iter().cloned());
                        best = Some((score, parts));
                    }
                }
            }
        }

        dp[i] = best;
    }

    dp[0]
        .take()
        .and_then(|(_, parts)| (parts.len() >= 2).then_some(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(w: &str) -> bool {
        matches!(
            w,
            "Krankenhaus"
                | "Krank"
                | "Haus"
                | "Aufenthalt"
                | "Schule"
                | "Hof"
                | "Schiff"
                | "Fahrt"
                | "Geburt"
                | "Tag"
                | "Geschenk"
                | "Drache"
                | "Feuer"
                | "Atem"
                | "schreiben"
                | "Tisch"
        )
    }

    #[test]
    fn splits_german_compounds_with_fugenlaute_and_stem_changes() {
        // Prefers 2-part `Krankenhaus + Aufenthalt` over 3-part `Krank + Haus + Aufenthalt`
        assert_eq!(
            split_compound("Krankenhausaufenthalt", dict),
            Some(vec!["Krankenhaus".into(), "Aufenthalt".into()])
        );
        // Stem -e deletion (`Schul+hof` → `Schule + Hof`)
        assert_eq!(
            split_compound("Schulhof", dict),
            Some(vec!["Schule".into(), "Hof".into()])
        );
        // Triple-consonant preservation (both new `Schifffahrt` and pre-1996 `Schiffahrt`)
        assert_eq!(
            split_compound("Schifffahrt", dict),
            Some(vec!["Schiff".into(), "Fahrt".into()])
        );
        assert_eq!(
            split_compound("Schiffahrt", dict),
            Some(vec!["Schiff".into(), "Fahrt".into()])
        );
        // Multiple Fugenlaute (`Geburt+s+tag+s+geschenk`)
        assert_eq!(
            split_compound("Geburtstagsgeschenk", dict),
            Some(vec!["Geburt".into(), "Tag".into(), "Geschenk".into()])
        );
        // Novel coined fantasy compound (`Drachenfeueratem` → `Drache + Feuer + Atem`)
        assert_eq!(
            split_compound("Drachenfeueratem", dict),
            Some(vec!["Drache".into(), "Feuer".into(), "Atem".into()])
        );
        // Verb-stem compound (`Schreibtisch` → `schreiben + Tisch`)
        assert_eq!(
            split_compound("Schreibtisch", dict),
            Some(vec!["schreiben".into(), "Tisch".into()])
        );
    }
}

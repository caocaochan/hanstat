//! Shared morphological types, POS bitmasks, and orthographic helpers for
//! English, German, and French clean-room deinflectors.
//!
//! See `docs/european-deinflection-spec.md`.

use std::collections::HashSet;

/// Dictionary POS bitmask used to filter European deinflection candidates
/// against Yomitan/Kaikki term `rules` tags.
pub mod pos {
    pub const VERB: u16 = 1 << 0;
    pub const NOUN: u16 = 1 << 1;
    pub const ADJ: u16 = 1 << 2;
    pub const ADV: u16 = 1 << 3;
    pub const PRON: u16 = 1 << 4;
    pub const PREP: u16 = 1 << 5;
    pub const DET: u16 = 1 << 6;
    pub const CONJ: u16 = 1 << 7;
    pub const ANY: u16 = 0xFFFF;
}

/// One candidate dictionary lemma produced by a European deinflector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Candidate dictionary headword / lemma.
    pub text: String,
    /// Human-readable inflection steps (outermost first), e.g. `["past", "separable prefix"]`.
    pub trace: Vec<&'static str>,
    /// Allowed dictionary POS flags (`pos::ANY` matches any entry).
    pub pos_mask: u16,
    /// Fallback orthographic variant (e.g. `ß`↔`ss`, US↔UK spelling, unaccented French).
    /// Ranked below exact/regular deinflection hits.
    pub fallback: bool,
}

impl Candidate {
    pub fn exact(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            trace: Vec::new(),
            pos_mask: pos::ANY,
            fallback: false,
        }
    }

    pub fn new(text: impl Into<String>, trace: &'static str, pos_mask: u16) -> Self {
        Self {
            text: text.into(),
            trace: if trace.is_empty() {
                Vec::new()
            } else {
                vec![trace]
            },
            pos_mask,
            fallback: false,
        }
    }

    pub fn with_trace(text: impl Into<String>, trace: Vec<&'static str>, pos_mask: u16) -> Self {
        Self {
            text: text.into(),
            trace,
            pos_mask,
            fallback: false,
        }
    }

    pub fn fallback(text: impl Into<String>, trace: &'static str, pos_mask: u16) -> Self {
        Self {
            text: text.into(),
            trace: if trace.is_empty() {
                Vec::new()
            } else {
                vec![trace]
            },
            pos_mask,
            fallback: true,
        }
    }
}

/// Map a Yomitan/Kaikki term `rules` string (space-separated tags) to a POS mask.
///
/// Dictionaries without rule tags return `pos::ANY` so lookups remain compatible
/// with every Yomitan deck.
pub fn term_flags(rules: &str) -> u16 {
    let mut mask = 0u16;
    for raw in rules.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let tok = raw.trim().to_ascii_lowercase();
        if tok.is_empty() {
            continue;
        }
        match tok.as_str() {
            "v" | "verb" | "vt" | "vi" | "vr" | "vref" | "v-refl" | "aux" | "modal"
            | "participle" | "v1" | "v5" => mask |= pos::VERB,
            "n" | "noun" | "nm" | "nf" | "nn" | "n-m" | "n-f" | "n-n" | "propn" | "proper"
            | "name" | "subst" | "m" | "f" => mask |= pos::NOUN,
            "adj" | "adjective" | "adj-i" | "adj-na" | "a" => mask |= pos::ADJ,
            "adv" | "adverb" => mask |= pos::ADV,
            "pron" | "pronoun" | "pn" => mask |= pos::PRON,
            "prep" | "preposition" | "adp" => mask |= pos::PREP,
            "det" | "art" | "article" => mask |= pos::DET,
            "conj" | "conjunction" | "cconj" | "sconj" => mask |= pos::CONJ,
            _ => {
                if tok.starts_with("verb") || tok.starts_with("v-") {
                    mask |= pos::VERB;
                } else if tok.starts_with("noun") || tok.starts_with("subst") {
                    mask |= pos::NOUN;
                } else if tok.starts_with("adj") {
                    mask |= pos::ADJ;
                } else if tok.starts_with("adv") {
                    mask |= pos::ADV;
                }
            }
        }
    }
    if mask == 0 { pos::ANY } else { mask }
}

/// Normalize typographical apostrophes (`’`, `‘`, `ʼ`, `ʹ`, `＇`) to ASCII `'`.
pub fn normalize_apostrophes(s: &str) -> String {
    if !s.contains(['\u{2019}', '\u{2018}', '\u{02BC}', '\u{02B9}', '\u{FF07}']) {
        return s.to_owned();
    }
    s.chars()
        .map(|c| match c {
            '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{02B9}' | '\u{FF07}' => '\'',
            _ => c,
        })
        .collect()
}

/// Capitalize the first Unicode scalar of `s` (used for German nouns).
pub fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len() + 2);
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}

/// Deduplicate candidates by `(text, fallback)` (or case-folded when `case_sensitive` is false),
/// merging `pos_mask` and keeping the shortest trace. Non-fallback candidates always precede
/// fallback candidates.
pub fn dedup_candidates(raw: Vec<Candidate>, case_sensitive: bool) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::with_capacity(raw.len());
    let mut seen: HashSet<(String, bool)> = HashSet::with_capacity(raw.len());

    // Emit non-fallback first, then fallback.
    for pass_fallback in [false, true] {
        for cand in raw.iter().filter(|c| c.fallback == pass_fallback) {
            if cand.text.is_empty() {
                continue;
            }
            let key_text = if case_sensitive {
                cand.text.clone()
            } else {
                cand.text.to_lowercase()
            };
            if seen.insert((key_text.clone(), pass_fallback)) {
                out.push(cand.clone());
            } else if let Some(existing) = out.iter_mut().find(|e| {
                e.fallback == pass_fallback
                    && if case_sensitive {
                        e.text == cand.text
                    } else {
                        e.text.eq_ignore_ascii_case(&cand.text) || e.text.to_lowercase() == key_text
                    }
            }) {
                existing.pos_mask |= cand.pos_mask;
                if cand.trace.len() < existing.trace.len() {
                    existing.trace = cand.trace.clone();
                }
            }
        }
    }
    out
}

/// Extract word token byte ranges `(start..end)` from a Latin sentence, keeping
/// apostrophes inside words (`don't`, `l'homme`, `aujourd'hui`) and hyphens inside
/// compound words (`well-known`, `dit-il`, `auf-`).
pub fn tokenize_latin_spans(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut spans = Vec::new();
    let bytes = text.as_bytes();
    let mut iter = text.char_indices().peekable();

    let is_word_char = |c: char| c.is_alphabetic() || c == '\u{00AD}';
    let is_apos = |c: char| matches!(c, '\'' | '\u{2019}' | '\u{02BC}');
    let is_hyphen = |c: char| matches!(c, '-' | '\u{2010}');

    while let Some((i, ch)) = iter.next() {
        if !is_word_char(ch) {
            continue;
        }
        let start = i;
        let mut end = i + ch.len_utf8();
        while let Some(&(j, next_ch)) = iter.peek() {
            if is_word_char(next_ch) {
                end = j + next_ch.len_utf8();
                iter.next();
            } else if is_apos(next_ch) {
                // Keep apostrophe when followed by a letter (e.g. don't, l'homme)
                // or when immediately preceded by a letter at word end (e.g. dogs', l').
                let after = text[j + next_ch.len_utf8()..].chars().next();
                if after.is_some_and(is_word_char) {
                    end = j + next_ch.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            } else if is_hyphen(next_ch) {
                // Keep internal hyphens (`well-known`, `dit-il`) or German prefix-ellipsis
                // trailing hyphen (`auf- und zumachen`).
                let rest = &text[j + next_ch.len_utf8()..];
                let after = rest.chars().next();
                if after.is_some_and(is_word_char) {
                    end = j + next_ch.len_utf8();
                    iter.next();
                } else if after.is_some_and(|c| c.is_whitespace()) {
                    // Check for German coordinated prefix ellipsis: `auf- und ...`
                    let trimmed = rest.trim_start();
                    let lower_start = trimmed.to_lowercase();
                    if lower_start.starts_with("und ")
                        || lower_start.starts_with("oder ")
                        || lower_start.starts_with("bzw.")
                        || lower_start.starts_with("sowie ")
                    {
                        end = j + next_ch.len_utf8();
                        iter.next();
                    }
                    break;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let _ = bytes;
        spans.push(start..end);
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_flags_parses_common_yomitan_and_kaikki_tags() {
        assert_eq!(term_flags(""), pos::ANY);
        assert_eq!(term_flags("v"), pos::VERB);
        assert_eq!(term_flags("noun m"), pos::NOUN);
        assert_eq!(term_flags("adj adv"), pos::ADJ | pos::ADV);
    }

    #[test]
    fn tokenize_latin_spans_handles_apostrophes_and_ellipsis() {
        let s = "Er macht auf- und zumachen, don’t stop l’homme!";
        let spans = tokenize_latin_spans(s);
        let words: Vec<&str> = spans.iter().map(|r| &s[r.clone()]).collect();
        assert_eq!(
            words,
            vec![
                "Er",
                "macht",
                "auf-",
                "und",
                "zumachen",
                "don’t",
                "stop",
                "l’homme"
            ]
        );
    }

    #[test]
    #[ignore = "evaluates clean-room EN/DE/FR deinflectors against Wiktionary oracle + UD_German-GSD compound:prt in HANSTAT_EU_ORACLE"]
    fn evaluate_wiktionary_oracle_and_ud_separable_verbs() {
        let dir = std::env::var("HANSTAT_EU_ORACLE")
            .expect("set HANSTAT_EU_ORACLE to scratch/eu_data/oracle");
        let root = std::path::Path::new(&dir);

        for (lang, file, deinflect_fn) in [
            (
                "en",
                "en_inflections.tsv",
                crate::en::deinflect as fn(&str) -> Vec<Candidate>,
            ),
            (
                "de",
                "de_inflections.tsv",
                crate::de::deinflect as fn(&str) -> Vec<Candidate>,
            ),
            (
                "fr",
                "fr_inflections.tsv",
                crate::fr::deinflect as fn(&str) -> Vec<Candidate>,
            ),
        ] {
            let txt = std::fs::read_to_string(root.join(file)).expect("read oracle");
            let mut total = 0usize;
            let mut hit = 0usize;
            let mut misses: Vec<(String, String)> = Vec::new();
            for line in txt.lines() {
                let Some((form, lemma)) = line.split_once('\t') else {
                    continue;
                };
                total += 1;
                let cands = deinflect_fn(form);
                let ok = cands
                    .iter()
                    .any(|c| c.text == lemma || c.text.to_lowercase() == lemma.to_lowercase());
                if ok {
                    hit += 1;
                } else if misses.len() < 25 {
                    misses.push((form.to_owned(), lemma.to_owned()));
                }
            }
            let pct = 100.0 * hit as f64 / total.max(1) as f64;
            println!(
                "ORACLE {lang}: {hit}/{total} ({pct:.2}% recall); sample misses: {:?}",
                &misses[..misses.len().min(12)]
            );
        }

        // German UD_German-GSD compound:prt benchmark
        let ud = std::fs::read_to_string(root.join("de_sep_ud.tsv")).expect("read de_sep_ud.tsv");
        let mut tp = 0usize;
        let mut fn_ = 0usize;
        let mut fp = 0usize;
        let mut tn = 0usize;
        let mut sample_fn: Vec<String> = Vec::new();
        let mut sample_fp: Vec<String> = Vec::new();
        for line in ud.lines() {
            let parts: Vec<&str> = line.splitn(5, '\t').collect();
            if parts.len() < 5 {
                continue;
            }
            let (kind, _v, _p, gold_lemma, sent) =
                (parts[0], parts[1], parts[2], parts[3], parts[4]);
            if kind == "POS" {
                let matches = crate::de_split::find_separable_verbs(sent, |w| w == gold_lemma);
                if matches.iter().any(|m| m.lemma == gold_lemma) {
                    tp += 1;
                } else {
                    fn_ += 1;
                    if sample_fn.len() < 10 {
                        sample_fn.push(format!("{gold_lemma} :: {sent}"));
                    }
                }
            } else {
                // For negative preposition-trap sentences, check against a wide plausible set
                // (any separable prefix + common verb) using CEFR-de or common separable lemmas.
                let matches = crate::de_split::find_separable_verbs(sent, |w| {
                    crate::vocab::word_level(crate::vocab::Curriculum::CefrDe, w).is_some()
                });
                if matches.is_empty() {
                    tn += 1;
                } else {
                    fp += 1;
                    if sample_fp.len() < 10 {
                        sample_fp.push(format!("{} :: {sent}", matches[0].lemma));
                    }
                }
            }
        }
        let recall = 100.0 * tp as f64 / (tp + fn_).max(1) as f64;
        let prec = 100.0 * tp as f64 / (tp + fp).max(1) as f64;
        println!(
            "UD DE SEPARABLE VERBS: TP={tp} FN={fn_} FP={fp} TN={tn} | recall={recall:.1}% prec={prec:.1}%"
        );
        println!("  sample FN: {sample_fn:?}");
        println!("  sample FP: {sample_fp:?}");
    }
}

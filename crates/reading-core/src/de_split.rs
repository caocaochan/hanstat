//! Clause-level German separable verb (*trennbares Verb*) matcher.
//!
//! Resolves V2 main clauses (`Er ruft seine Mutter am Abend an.`), V1 imperatives/
//! questions (`Ruf mich bitte morgen an!`, `Macht ihr das Licht aus?`), *Nachfeld*
//! extraposition (`Er sieht heute viel besser aus als gestern.`, `Sie fing sofort
//! an zu lachen.`), coordinated main clauses (`Er steht früh auf und macht das
//! Fenster zu.`), and coordinated prefix ellipsis (`auf- und zumachen`), while
//! rejecting preposition false positives (`Das Buch liegt auf dem Tisch.`,
//! `Er steht vor der Tür.`).
//!
//! Works both zero-model (using `de::deinflect` + dictionary existence callback)
//! and with optional POS hints from the E3 analyzer.

use crate::de;
use crate::eu_morph::{normalize_apostrophes, pos, tokenize_latin_spans};
use std::ops::Range;

/// One resolved German separable verb pairing inside a sentence/paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeparableVerbMatch {
    /// Combined dictionary infinitive, e.g. `"anrufen"` or `"aufmachen"`.
    pub lemma: String,
    /// Byte span of the finite verb (or coordinated right verb in `auf- und zumachen`).
    pub verb_span: Range<usize>,
    /// Byte span of the detached prefix particle (or `auf-` in prefix ellipsis).
    pub particle_span: Range<usize>,
    /// Human-readable trace string, e.g. `"separable verb: ruft … an"`.
    pub trace: String,
}

/// Subordinating conjunctions that introduce a verb-final *Nebensatz* (clause boundary).
const SUBORDINATORS: &[&str] = &[
    "weil", "dass", "daß", "ob", "wenn", "während", "obwohl", "obgleich", "obschon", "bevor",
    "nachdem", "damit", "sodass", "sobald", "solange", "falls", "sofern", "indem", "seitdem",
    "seit", "bis", "ehe", "wobei", "worauf", "weshalb", "warum", "wohin", "woher", "welche",
    "welcher", "welches", "welchen", "welchem",
];

/// Coordinating conjunctions that can separate two main clauses (`und`, `oder`, `aber`, `denn`, `sondern`).
const COORDINATORS: &[&str] = &["und", "oder", "aber", "denn", "sondern", "doch", "jedoch"];

/// *Nachfeld* boundary markers: a separable particle often sits right BEFORE `als`, `wie`, or `zu`+infinitive.
const NACHFELD_MARKERS: &[&str] = &["als", "wie"];

/// Determiners, pronouns, and prepositions that signal a following NP complement when
/// immediately after a preposition candidate (`auf dem Tisch`, `vor der Tür`, `mit ihm`).
const NP_STARTERS: &[&str] = &[
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einen",
    "einem",
    "einer",
    "eines",
    "kein",
    "keine",
    "keinen",
    "keinem",
    "keiner",
    "keines",
    "mein",
    "meine",
    "meinen",
    "meinem",
    "meiner",
    "dein",
    "deine",
    "deinen",
    "deinem",
    "deiner",
    "sein",
    "seine",
    "seinen",
    "seinem",
    "seiner",
    "ihr",
    "ihre",
    "ihren",
    "ihrem",
    "ihrer",
    "unser",
    "unsere",
    "unseren",
    "unserem",
    "euer",
    "eure",
    "euren",
    "eurem",
    "dieser",
    "diese",
    "dieses",
    "diesen",
    "diesem",
    "jener",
    "jene",
    "jenes",
    "jenen",
    "jenem",
    "jeder",
    "jede",
    "jedes",
    "jeden",
    "jedem",
    "alle",
    "allen",
    "aller",
    "alles",
    "einige",
    "einigen",
    "mehrere",
    "viele",
    "vielen",
    "wenige",
    "mich",
    "mir",
    "dich",
    "dir",
    "ihn",
    "ihm",
    "ihnen",
    "uns",
    "euch",
    "sich",
    "etwas",
    "nichts",
    "jemand",
    "jemandem",
    "jemanden",
    "niemand",
    "niemandem",
    "niemanden",
    "allem",
    "manchem",
    "manchen",
    "welcher",
    "welchem",
    "welchen",
];

/// Pronouns, articles, conjunctions, and non-finite helpers that should never be treated as the finite verb.
const NON_VERB_WORDS: &[&str] = &[
    "ich", "du", "er", "sie", "es", "wir", "ihr", "man", "der", "die", "das", "den", "dem", "des",
    "ein", "eine", "einen", "einem", "einer", "eines", "und", "oder", "aber", "denn", "sondern",
    "nicht", "kein", "keine", "keinen", "auch", "noch", "schon", "sehr", "hier", "dort", "dann",
    "jetzt", "heute", "morgen", "gestern", "immer", "nie", "oft", "bitte", "doch", "mal", "nur",
    "ja", "nein", "sofort", "früh", "spät", "viel", "mehr", "sehr", "mit", "von", "zu", "in", "im",
    "an", "am", "auf", "aus", "bei", "beim", "für", "nach", "vor", "über", "unter", "durch", "um",
    "gegen", "ohne", "bis", "seit", "vom", "zum", "zur", "ins", "ans", "aufs", "sich", "mich",
    "mir", "dich", "dir", "ihn", "ihm", "uns", "euch", "ihnen", "mein", "meine", "dein", "deine",
    "sein", "seine", "ihre", "unser", "unsere",
];

/// Auxiliaries/modals whose clause-final verb is usually an infinitive/participle rather than a split verb
/// (`Er hat das Buch auf den Tisch gelegt`), unless the particle is bare directional (`Er muss weg`).
const AUX_LEMMAS: &[&str] = &[
    "haben", "sein", "werden", "können", "müssen", "dürfen", "sollen", "wollen", "mögen",
];

fn has_hard_clause_punct(between: &str) -> bool {
    if between.contains("--") {
        return true;
    }
    let bytes = between.as_bytes();
    for (idx, c) in between.char_indices() {
        match c {
            ',' | ';' | '.' | '!' | '?' | '–' | '—' | '\n' | '\r' | '\0' => return true,
            ':' => {
                // Don't split on time colons (`8:00`, `14:30`).
                let prev_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
                let next_digit = idx + 1 < bytes.len() && bytes[idx + 1].is_ascii_digit();
                if !(prev_digit && next_digit) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Return true if token at `idx` looks like a finite German verb (either via `is_verb_token`
/// or via `de::deinflect`), returning candidate lowercase verb lemmas.
fn verb_lemmas_for(text: &str, span: &Range<usize>, is_first_in_clause: bool) -> Vec<String> {
    let raw = &text[span.clone()];
    let lower = normalize_apostrophes(raw).to_lowercase();
    if lower.len() < 2 || NON_VERB_WORDS.contains(&lower.as_str()) {
        return Vec::new();
    }
    // Mid-clause capitalized words in German are nouns/proper nouns, not finite verbs!
    if !is_first_in_clause && raw.chars().next().is_some_and(char::is_uppercase) {
        return Vec::new();
    }
    // Never treat a separable prefix particle as the finite verb itself (e.g. `an`, `auf`, `aus`, `ein`, `zu`).
    if de::is_separable_prefix(&lower)
        && !matches!(lower.as_str(), "komme" | "kommst" | "kommt" | "kam")
    {
        return Vec::new();
    }

    let mut lemmas = Vec::new();
    for cand in de::deinflect(&lower) {
        if cand.pos_mask & pos::VERB == 0 || cand.fallback {
            continue;
        }
        // German verb infinitives end in `-en`, `-ln`, `-rn`, or `sein`/`tun`.
        let t = cand.text.to_lowercase();
        let is_inf = t.ends_with("en")
            || t.ends_with("ln")
            || t.ends_with("rn")
            || matches!(t.as_str(), "sein" | "tun");
        if is_inf && t.len() >= 3 && !lemmas.contains(&t) {
            lemmas.push(t);
        }
    }
    lemmas
}

/// Check if `tok_lower` is followed in the same clause by an NP complement (meaning it is a
/// preposition like `auf dem Tisch` / `vor der Tür` / `mit ihm` rather than a separable particle).
fn followed_by_np_in_clause(
    text: &str,
    spans: &[Range<usize>],
    particle_idx: usize,
    clause_end: usize,
) -> bool {
    let next_idx = particle_idx + 1;
    if next_idx >= clause_end {
        return false;
    }
    // Preposition before a number/time/date (`ab 8:00 Uhr`, `vor 20 Jahren`)
    let between_next = &text[spans[particle_idx].end..spans[next_idx].start];
    if between_next.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    let next_raw = &text[spans[next_idx].clone()];
    let next_lower = normalize_apostrophes(next_raw).to_lowercase();

    // `als` / `wie` / `zu`+infinitive start a Nachfeld, NOT an NP complement of a preposition!
    if NACHFELD_MARKERS.contains(&next_lower.as_str()) {
        return false;
    }
    if next_lower == "zu" && next_idx + 1 < clause_end {
        let inf = text[spans[next_idx + 1].clone()].to_lowercase();
        if inf.ends_with("en") || inf.ends_with("ln") || inf.ends_with("rn") {
            return false;
        }
    }
    // Determiner or pronoun immediately after particle → preposition (`auf dem Tisch`, `mit ihm`, `vor der Tür`)
    if NP_STARTERS.contains(&next_lower.as_str()) {
        return true;
    }
    // Capitalized German noun immediately after particle → preposition (`auf Deutsch`, `zu Hause`, `vor Angst`)
    if next_raw.chars().next().is_some_and(char::is_uppercase) {
        return true;
    }
    // Adjective + noun (`auf großem Fuß`, `mit neuer Kraft`)
    if next_idx + 1 < clause_end {
        let after = &text[spans[next_idx + 1].clone()];
        if after.chars().next().is_some_and(char::is_uppercase) {
            return true;
        }
    }
    false
}

/// Determiners that introduce an attributive adjective + capitalized German noun
/// (`die roten Bücher`, `einen warmen Mantel`), preventing inflected `-en`/`-e`
/// adjectives from being mistaken for finite verbs inside NP coordinations.
const DETERMINERS: &[&str] = &[
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines",
    "kein", "keine", "keinen", "keinem", "keiner", "keines", "mein", "meine", "meinen", "meinem",
    "meiner", "dein", "deine", "deinen", "deinem", "deiner", "sein", "seine", "seinen", "seinem",
    "seiner", "ihr", "ihre", "ihren", "ihrem", "ihrer", "unser", "unsere", "unseren", "unserem",
    "euer", "eure", "euren", "eurem", "dieser", "diese", "dieses", "diesen", "diesem", "jener",
    "jene", "jenes", "jenen", "jenem", "jeder", "jede", "jedes", "jeden", "jedem", "alle", "allen",
    "aller", "alles", "einige", "einigen", "mehrere", "viele", "vielen", "wenige",
];

fn is_attributive_adj_in_np(text: &str, spans: &[Range<usize>], k: usize) -> bool {
    if k == 0 || k + 1 >= spans.len() {
        return false;
    }
    let prev = normalize_apostrophes(&text[spans[k - 1].clone()]).to_lowercase();
    if !DETERMINERS.contains(&prev.as_str()) {
        return false;
    }
    let next_raw = &text[spans[k + 1].clone()];
    next_raw.chars().next().is_some_and(char::is_uppercase)
}

/// Split `spans` into clause index ranges `(start_tok..end_tok)`.
fn split_clauses(text: &str, spans: &[Range<usize>]) -> Vec<Range<usize>> {
    if spans.is_empty() {
        return Vec::new();
    }
    let mut clauses = Vec::new();
    let mut cur_start = 0usize;

    for i in 1..spans.len() {
        let between = &text[spans[i - 1].end..spans[i].start];
        let tok_lower = normalize_apostrophes(&text[spans[i].clone()]).to_lowercase();

        let hard_break = has_hard_clause_punct(between);
        let sub_break = SUBORDINATORS.contains(&tok_lower.as_str());
        // Split at coordinating conjunction (`und`, `oder`, `aber`, `denn`, `sondern`) when it
        // looks like a new main clause (not `auf- und zumachen` prefix ellipsis and not a simple
        // 2-word NP coordination like `Mutter und Vater`).
        let coord_break = if COORDINATORS.contains(&tok_lower.as_str()) {
            let prev_raw = &text[spans[i - 1].clone()];
            if prev_raw.ends_with('-') || prev_raw.ends_with('\u{2010}') {
                false
            } else {
                // Break on `und`/`aber`/etc. if either:
                // (a) the token immediately before it is a separable particle (`steht früh auf und macht ...`), OR
                // (b) a finite verb appears within the next 1..=3 tokens.
                let prev_lower = normalize_apostrophes(prev_raw).to_lowercase();
                let prev_is_particle = de::is_separable_prefix(&prev_lower);
                let next_has_verb = ((i + 1)..(i + 4).min(spans.len())).any(|k| {
                    if k > i + 1 && has_hard_clause_punct(&text[spans[k - 1].end..spans[k].start]) {
                        return false;
                    }
                    if is_attributive_adj_in_np(text, spans, k) {
                        return false;
                    }
                    !verb_lemmas_for(text, &spans[k], k == i + 1).is_empty()
                });
                prev_is_particle || next_has_verb
            }
        } else {
            false
        };

        if hard_break || sub_break || coord_break {
            if cur_start < i {
                clauses.push(cur_start..i);
            }
            // Start the new clause after a coordinator (`und`), or at a subordinator (`weil`).
            cur_start = if coord_break { i + 1 } else { i };
        }
    }
    if cur_start < spans.len() {
        clauses.push(cur_start..spans.len());
    }
    clauses
}

/// Find all German separable verbs in `sentence` (both split main-clause verbs and
/// coordinated prefix ellipses like `auf- und zumachen`).
///
/// `exists_verb` should return `true` when the combined lowercase German infinitive
/// (e.g. `"anrufen"`, `"ausmachen"`, `"aufmachen"`) is a known verb in the dictionary
/// or attested lexicon.
pub fn find_separable_verbs(
    sentence: &str,
    exists_verb: impl Fn(&str) -> bool,
) -> Vec<SeparableVerbMatch> {
    let spans = tokenize_latin_spans(sentence);
    if spans.len() < 2 {
        return Vec::new();
    }

    let mut matches = Vec::new();

    // Pass 1: Coordinated prefix ellipsis (`auf- und zumachen`, `ein- und ausgehen`)
    for i in 0..spans.len().saturating_sub(2) {
        let raw = &sentence[spans[i].clone()];
        let Some(pref_raw) = raw
            .strip_suffix('-')
            .or_else(|| raw.strip_suffix('\u{2010}'))
        else {
            continue;
        };
        let pref = normalize_apostrophes(pref_raw).to_lowercase();
        if !de::is_separable_prefix(&pref) {
            continue;
        }
        let conj = normalize_apostrophes(&sentence[spans[i + 1].clone()]).to_lowercase();
        if !matches!(conj.as_str(), "und" | "oder" | "bzw" | "sowie") {
            continue;
        }
        let right_raw = &sentence[spans[i + 2].clone()];
        let right_lower = normalize_apostrophes(right_raw).to_lowercase();
        // Strip the right verb's separable prefix (`zumachen` → `zu` + `machen`, `ausgehen` → `aus` + `gehen`).
        for &rpref in de::SEPARABLE_PREFIXES {
            if let Some(stem) = right_lower.strip_prefix(rpref)
                && stem.len() >= 3
            {
                // Deinflect `stem` (`macht` → `machen`, `machen` → `machen`, `gegangen` → `gehen`)
                let mut stem_lemmas = vec![stem.to_owned()];
                for c in de::deinflect(stem) {
                    if c.pos_mask & pos::VERB != 0 && !c.fallback {
                        let t = c.text.to_lowercase();
                        if !stem_lemmas.contains(&t) {
                            stem_lemmas.push(t);
                        }
                    }
                }
                let mut found = None;
                for sl in stem_lemmas {
                    let combined = format!("{pref}{sl}");
                    if exists_verb(&combined) {
                        found = Some(combined);
                        break;
                    }
                }
                if let Some(lemma) = found {
                    matches.push(SeparableVerbMatch {
                        trace: format!("coordinated verb: {raw} … {right_raw}"),
                        lemma,
                        verb_span: spans[i + 2].clone(),
                        particle_span: spans[i].clone(),
                    });
                    break;
                }
            }
        }
    }

    // Pass 2: Main-clause V2 / V1 split separable verbs
    for clause in split_clauses(sentence, &spans) {
        if clause.len() < 2 {
            continue;
        }
        // Skip subordinate clauses (*Nebensätze*) where the verb is V-final and already joined.
        let first_lower =
            normalize_apostrophes(&sentence[spans[clause.start].clone()]).to_lowercase();
        if SUBORDINATORS.contains(&first_lower.as_str()) {
            continue;
        }

        // Collect candidate right-bracket particle positions:
        // 1. Clause-final token (most common: `Er ruft seine Mutter an.`)
        // 2. Token immediately before a Nachfeld marker (`als`, `wie`, or `zu`+infinitive)
        let mut particle_candidates: Vec<usize> = Vec::new();
        let last_idx = clause.end - 1;
        particle_candidates.push(last_idx);
        for k in (clause.start + 1)..last_idx {
            let next_lower = normalize_apostrophes(&sentence[spans[k + 1].clone()]).to_lowercase();
            let is_nachfeld = NACHFELD_MARKERS.contains(&next_lower.as_str())
                || (next_lower == "zu" && k + 2 < clause.end);
            if is_nachfeld && !particle_candidates.contains(&k) {
                particle_candidates.push(k);
            }
        }

        // Filter particle candidates to valid separable prefixes passing the preposition guard.
        let valid_particles: Vec<(usize, String)> = particle_candidates
            .into_iter()
            .filter_map(|pidx| {
                let raw = &sentence[spans[pidx].clone()];
                // Detached separable particles are lowercase (never capitalized nouns mid-sentence).
                if raw.chars().next().is_some_and(char::is_uppercase) {
                    return None;
                }
                let lower = normalize_apostrophes(raw).to_lowercase();
                if !de::is_separable_prefix(&lower) {
                    return None;
                }
                if followed_by_np_in_clause(sentence, &spans, pidx, clause.end) {
                    return None;
                }
                Some((pidx, lower))
            })
            .collect();

        if valid_particles.is_empty() {
            continue;
        }

        // Identify the finite verb in this clause (usually position 0 for V1 imperative/question,
        // or position 1..=4 for V2 after a subject/topicalized phrase like `Am Abend ruft er ...`).
        // Prefer the earliest valid non-auxiliary finite verb that forms an attested separable verb.
        'clause_search: for &(pidx, ref particle) in &valid_particles {
            let verb_search_end = pidx.min(clause.start + 16);
            for vi in clause.start..verb_search_end {
                if is_attributive_adj_in_np(sentence, &spans, vi) {
                    continue;
                }
                let lemmas = verb_lemmas_for(sentence, &spans[vi], vi == clause.start);
                if lemmas.is_empty() {
                    continue;
                }
                // If an auxiliary (`hat`, `wird`, `kann`) is paired with a clause-final participle/
                // infinitive, skip it unless the particle itself is the final element and forms
                // an attested verb (`vorhaben`, `dabeisein`, `loswerden`, `aufsein`).
                let all_aux = lemmas.iter().all(|l| AUX_LEMMAS.contains(&l.as_str()));
                if all_aux && pidx + 1 < clause.end {
                    continue;
                }

                // Prefer non-auxiliary lemmas first, and verify `{particle}{lemma}` exists!
                for lemma in &lemmas {
                    let combined = format!("{particle}{lemma}");
                    if exists_verb(&combined) {
                        let verb_raw = &sentence[spans[vi].clone()];
                        let part_raw = &sentence[spans[pidx].clone()];
                        matches.push(SeparableVerbMatch {
                            lemma: combined,
                            verb_span: spans[vi].clone(),
                            particle_span: spans[pidx].clone(),
                            trace: format!("separable verb: {verb_raw} … {part_raw}"),
                        });
                        break 'clause_search;
                    }
                }
            }
        }
    }

    matches
}

/// Find a German separable verb involving `hovered_span` (either the finite verb OR the detached particle).
pub fn find_separable_verb_at(
    sentence: &str,
    hovered_span: Range<usize>,
    exists_verb: impl Fn(&str) -> bool,
) -> Option<SeparableVerbMatch> {
    let all = find_separable_verbs(sentence, exists_verb);
    all.into_iter().find(|m| {
        (m.verb_span.start <= hovered_span.start && hovered_span.start < m.verb_span.end)
            || (m.particle_span.start <= hovered_span.start
                && hovered_span.start < m.particle_span.end)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dict(w: &str) -> bool {
        matches!(
            w,
            "anrufen"
                | "ausmachen"
                | "umfahren"
                | "aussehen"
                | "anfangen"
                | "aufstehen"
                | "zumachen"
                | "aufliegen"
                | "vorstehen"
                | "aufmachen"
                | "einkaufen"
                | "mitkommen"
                | "weggehen"
                | "zurückkommen"
                | "vorhaben"
        )
    }

    #[test]
    fn resolves_v2_v1_nachfeld_and_coordinated_clauses() {
        // V2 main clause
        let s1 = "Er ruft seine Mutter am Abend an.";
        let m1 = find_separable_verbs(s1, test_dict);
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].lemma, "anrufen");
        assert_eq!(&s1[m1[0].verb_span.clone()], "ruft");
        assert_eq!(&s1[m1[0].particle_span.clone()], "an");

        // V1 imperative
        let s2 = "Ruf mich bitte morgen an!";
        let m2 = find_separable_verbs(s2, test_dict);
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].lemma, "anrufen");
        assert_eq!(&s2[m2[0].verb_span.clone()], "Ruf");

        // V1 question
        let s3 = "Macht ihr endlich das Licht aus?";
        let m3 = find_separable_verbs(s3, test_dict);
        assert_eq!(m3.len(), 1);
        assert_eq!(m3[0].lemma, "ausmachen");

        // Nachfeld (`als` comparison)
        let s4 = "Er sieht heute viel besser aus als gestern.";
        let m4 = find_separable_verbs(s4, test_dict);
        assert_eq!(m4.len(), 1);
        assert_eq!(m4[0].lemma, "aussehen");
        assert_eq!(&s4[m4[0].particle_span.clone()], "aus");

        // Nachfeld (`zu` infinitive)
        let s5 = "Sie fing sofort an zu lachen.";
        let m5 = find_separable_verbs(s5, test_dict);
        assert_eq!(m5.len(), 1);
        assert_eq!(m5[0].lemma, "anfangen");

        // Coordinated main clauses: never cross-pair `steht`↔`zu`!
        let s6 = "Er steht früh auf und macht das Fenster zu.";
        let m6 = find_separable_verbs(s6, test_dict);
        assert_eq!(m6.len(), 2);
        assert_eq!(m6[0].lemma, "aufstehen");
        assert_eq!(m6[1].lemma, "zumachen");
    }

    #[test]
    fn rejects_preposition_false_positives_and_subordinate_cross_clause() {
        // Preposition + NP complement (`auf dem Tisch`, `vor der Tür`) MUST be rejected!
        let p1 = "Das Buch liegt auf dem Tisch.";
        assert!(find_separable_verbs(p1, test_dict).is_empty());

        let p2 = "Er steht vor der Tür.";
        assert!(find_separable_verbs(p2, test_dict).is_empty());

        // True separable `vorstehen` with no NP after `vor` MUST match!
        let p3 = "Er steht dem Verein vor.";
        let m3 = find_separable_verbs(p3, test_dict);
        assert_eq!(m3.len(), 1);
        assert_eq!(m3[0].lemma, "vorstehen");

        // Subordinate clause: verb is already joined, never reach across comma
        let p4 = "Er sagt, weil er seine Mutter anruft.";
        assert!(find_separable_verbs(p4, test_dict).is_empty());
    }

    #[test]
    fn resolves_coordinated_prefix_ellipsis_and_bidirectional_hover() {
        let s = "Man soll das Fenster auf- und zumachen.";
        let m = find_separable_verbs(s, test_dict);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].lemma, "aufmachen");
        assert_eq!(&s[m[0].particle_span.clone()], "auf-");
        assert_eq!(&s[m[0].verb_span.clone()], "zumachen");

        // Bidirectional hover test
        let s2 = "Er ruft seine Mutter am Abend an.";
        let ruft = s2.find("ruft").unwrap()..s2.find("ruft").unwrap() + 4;
        let an = s2.rfind("an").unwrap()..s2.rfind("an").unwrap() + 2;
        assert_eq!(
            find_separable_verb_at(s2, ruft, test_dict).map(|x| x.lemma),
            Some("anrufen".into())
        );
        assert_eq!(
            find_separable_verb_at(s2, an, test_dict).map(|x| x.lemma),
            Some("anrufen".into())
        );

        // Coordinated NP object with inflected adjective (`und die roten Bücher mit!`) must NOT break clause
        let s3 = "Steig bitte nicht am falschen Bahnhof aus, sondern bring deinen warmen Mantel und die roten Bücher mit!";
        let m3 = find_separable_verbs(s3, |w| matches!(w, "aussteigen" | "mitbringen"));
        assert_eq!(m3.len(), 2);
        assert_eq!(m3[0].lemma, "aussteigen");
        assert_eq!(m3[1].lemma, "mitbringen");
    }
}

//! Learner-friendly Korean conjugation explanations and grammar notes, shared
//! by desktop and Android.
//!
//! Every trace label produced by [`crate::ko`] maps to a concise category,
//! short gloss, plain-English explanation, optional NIKL curriculum level
//! (from `data/Korean-curriculum-grammar.tsv`), and normalized dictionary
//! headword keys for live lookup in KRDICT/STDICT.

use crate::ko::{self, ConjugationStep};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Explanation of a single grammar ending, prefinal, irregular rule, or contraction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrammarNote {
    /// Canonical label from [`crate::ko`] (e.g. `"-았/었-"`, `"-아/어요"`, `"ㅂ irregular"`).
    pub label: String,
    /// Short grammatical category (`"Tense"`, `"Ending"`, `"Connective"`, `"Modifier"`, `"Irregular"`, etc.).
    pub category: String,
    /// Brief 1–4 word gloss (`"past tense"`, `"polite"`, `"if / when"`).
    pub short_gloss: String,
    /// Plain-English learner explanation of what this piece means and how it attaches.
    pub explanation: String,
    /// Lowest NIKL curriculum level (1–6), when listed in `Korean-curriculum-grammar.tsv`.
    pub nikl_level: Option<u8>,
    /// Prioritized dictionary headword keys to probe in KRDICT/STDICT (hyphenated forms first).
    pub dict_queries: Vec<String>,
}

/// Complete on-demand breakdown of how `headword` conjugated into `surface`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConjugationExplanation {
    pub surface: String,
    pub headword: String,
    /// Forward derivation from `headword` to `surface`.
    pub steps: Vec<ConjugationStep>,
    /// Grammar notes ordered stem → outermost ending (natural Korean reading order).
    pub notes: Vec<GrammarNote>,
}

/// Contraction/particle trace label when Kiwi lemmatizes a contracted Korean
/// pronoun (e.g. `내` → `나`, `네` → `너`, `제` → `저`, `누가` → `누구`,
/// `그게` → `그것`) that [`ko::deinflect`] did not already trace from the
/// surface alone.
pub fn contraction_trace(text: &str, len: usize, lemma: &str) -> Option<&'static str> {
    let split = text.char_indices().nth(len).map_or(text.len(), |(b, _)| b);
    let surface = &text[..split];
    let rest = &text[split..];
    match (surface, lemma) {
        ("내", "나") | ("네", "너") | ("제", "저") => {
            if rest.starts_with('가') {
                Some("-가 (contracted)")
            } else if rest.starts_with('게') {
                Some("-에게 (contracted)")
            } else {
                Some("-의 (contracted)")
            }
        }
        ("누", "누구") if rest.starts_with('가') => Some("-가 (contracted)"),
        ("그게", "그것") | ("이게", "이것") | ("저게", "저것") => {
            Some("-이 (contracted)")
        }
        ("그건", "그것") | ("이건", "이것") | ("저건", "저것") => {
            Some("-는 (contracted)")
        }
        ("그걸", "그것") | ("이걸", "이것") | ("저걸", "저것") => {
            Some("-를 (contracted)")
        }
        _ => None,
    }
}

/// Build the full grammar explanation for a deinflected Korean match.
/// `trace` is outermost-first (as stored on `Group::trace`).
pub fn explain(surface: &str, headword: &str, trace: &[&str]) -> ConjugationExplanation {
    let mut steps = ko::explain_conjugation(surface, headword, trace).unwrap_or_default();
    if steps.is_empty()
        && !surface.is_empty()
        && !headword.is_empty()
        && surface != headword
        && let [label] = trace
        && label.ends_with("(contracted)")
    {
        steps.push(ConjugationStep {
            from: headword.to_owned(),
            to: surface.to_owned(),
            label: (*label).to_owned(),
            mechanical: false,
        });
    }
    let notes = trace
        .iter()
        .rev()
        .map(|label| explain_label(label))
        .collect();
    ConjugationExplanation {
        surface: surface.to_owned(),
        headword: headword.to_owned(),
        steps,
        notes,
    }
}

/// Format a Korean deinflection `trace` (outermost-first) in natural
/// stem-to-outermost order for compact display (e.g. `"-았/었- + -아/어요"`).
pub fn format_trace_chain(trace: &[String]) -> String {
    trace
        .iter()
        .rev()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Look up the lowest NIKL curriculum level (1–6) for a grammar label.
pub fn nikl_level_for_label(label: &str) -> Option<u8> {
    let table = nikl_table();
    let is_particle = label.ends_with("(contracted)");
    for q in dict_queries_for_label(label) {
        let bare = q.trim_matches('-');
        if let Some(&lvl) = table.get(&(is_particle, bare)) {
            return Some(lvl);
        }
    }
    let clean = label
        .trim_start_matches("-(으)")
        .trim_start_matches("-아/어")
        .trim_matches('-');
    table.get(&(is_particle, clean)).copied()
}

fn nikl_table() -> &'static HashMap<(bool, &'static str), u8> {
    static TABLE: OnceLock<HashMap<(bool, &'static str), u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut forms = HashMap::new();
        for line in include_str!("../../../data/Korean-curriculum-grammar.tsv").lines() {
            let mut columns = line.split('\t');
            let Some(level) = columns.next().and_then(|v| v.parse::<u8>().ok()) else {
                continue;
            };
            let particle = columns.next() == Some("조사");
            for entry in columns {
                for raw in entry.split([',', '.']) {
                    let form = raw
                        .trim()
                        .split('(')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_start_matches('-')
                        .trim_end_matches(|c: char| c == '-' || c.is_ascii_digit());
                    if !form.is_empty() {
                        forms
                            .entry((particle, form))
                            .and_modify(|l: &mut u8| *l = (*l).min(level))
                            .or_insert(level);
                    }
                }
            }
        }
        forms
    })
}

/// Expand a Korean trace label into prioritized KRDICT/STDICT headword lookup keys.
/// Hyphenated ending/prefinal keys come first so they don't collide with noun homographs.
pub fn dict_queries_for_label(label: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };

    match label {
        "ㅂ irregular"
        | "ㄷ irregular"
        | "ㅅ irregular"
        | "ㅎ irregular"
        | "르 irregular"
        | "러 irregular"
        | "우 irregular"
        | "ㅐ contraction"
        | "러 + 어 → 래"
        | "되어 → 되 (nonstandard)"
        | "이어 → 이여 (archaic/nonstandard)"
        | "되어 → 되여 (archaic/nonstandard)"
        | "stem"
        | "-으-" => return out,
        "-지 (하 contraction)" | "-지 (하 drop)" => {
            push("-지".into());
            return out;
        }
        "-게 (하 contraction)" => {
            push("-게".into());
            return out;
        }
        "-다 (하 contraction)" => {
            push("-다".into());
            return out;
        }
        "-건대 (하 contraction)" | "-건대 (하 drop)" => {
            push("-건대".into());
            return out;
        }
        "-고자 (하 contraction)" => {
            push("-고자".into());
            return out;
        }
        "-더라 (하 contraction)" => {
            push("-더라".into());
            return out;
        }
        "-는 (contracted)" => {
            push("는".into());
            push("은".into());
            return out;
        }
        "-를 (contracted)" => {
            push("를".into());
            push("을".into());
            return out;
        }
        "-이 (contracted)" => {
            push("이".into());
            push("가".into());
            return out;
        }
        "-의 (contracted)" => {
            push("의".into());
            return out;
        }
        "-가 (contracted)" => {
            push("가".into());
            push("이".into());
            return out;
        }
        "-에게 (contracted)" => {
            push("에게".into());
            return out;
        }
        "-았/었-" => {
            for k in ["-었-", "-았-", "-였-", "-었", "-았"] {
                push(k.into());
            }
            return out;
        }
        "-았/었었-" => {
            for k in ["-었었-", "-았었-", "-었었", "-았었"] {
                push(k.into());
            }
            return out;
        }
        "-(으)시-" => {
            for k in ["-으시-", "-시-", "-으시", "-시"] {
                push(k.into());
            }
            return out;
        }
        "-겠-" | "-더-" | "-잖-" | "-옵-" | "-사옵-" | "-사오-" | "-자옵-" | "-자오-" | "-삽-"
        | "-잡-" => {
            push(label.to_owned());
            push(label.trim_end_matches('-').to_owned());
            if label == "-잖-" {
                push("-잖아".into());
                push("-잖아요".into());
            }
            return out;
        }
        "-아/어지-" => {
            for k in ["-어지다", "-아지다", "어지다"] {
                push(k.into());
            }
            return out;
        }
        "-아/어" => {
            for k in ["-어", "-아", "-여"] {
                push(k.into());
            }
            return out;
        }
        "-아/어요" => {
            for k in ["-어요", "-아요", "-어", "-아"] {
                push(k.into());
            }
            return out;
        }
        "-고는 하다" | "-곤 하다" | "-느니만 못하다" => {
            push(label.to_owned());
            push(label.trim_start_matches('-').to_owned());
            return out;
        }
        "-에요" => {
            for k in ["-에요", "-예요", "-이에요"] {
                push(k.into());
            }
            return out;
        }
        _ => {}
    }

    if let Some(rest) = label.strip_prefix("-(으)") {
        match rest {
            "ㄴ" => {
                push("-은".into());
                push("-ㄴ".into());
            }
            "ㄹ" => {
                push("-을".into());
                push("-ㄹ".into());
            }
            "ㅁ" => {
                push("-음".into());
                push("-ㅁ".into());
            }
            r if r.starts_with('ㄴ') => {
                let tail = &r['ㄴ'.len_utf8()..];
                push(format!("-은{tail}"));
                push(format!("-ㄴ{tail}"));
                if let Some(plain) = tail.strip_suffix('요') {
                    push(format!("-은{plain}"));
                    push(format!("-ㄴ{plain}"));
                }
            }
            r if r.starts_with('ㄹ') => {
                let tail = &r['ㄹ'.len_utf8()..];
                push(format!("-을{tail}"));
                push(format!("-ㄹ{tail}"));
                if let Some(plain) = tail.strip_suffix('요') {
                    push(format!("-을{plain}"));
                    push(format!("-ㄹ{plain}"));
                }
            }
            r if r.starts_with('ㅂ') => {
                let tail = &r['ㅂ'.len_utf8()..];
                push(format!("-읍{tail}"));
                push(format!("-ㅂ{tail}"));
            }
            r if r.starts_with('ㅁ') => {
                let tail = &r['ㅁ'.len_utf8()..];
                push(format!("-음{tail}"));
                push(format!("-ㅁ{tail}"));
            }
            r => {
                push(format!("-으{r}"));
                push(format!("-{r}"));
                if let Some(plain) = r.strip_suffix('요') {
                    push(format!("-으{plain}"));
                    push(format!("-{plain}"));
                }
            }
        }
        return out;
    }

    if let Some(rest) = label.strip_prefix("-아/어") {
        push(format!("-어{rest}"));
        push(format!("-아{rest}"));
        if let Some(plain) = rest.strip_suffix('요') {
            push(format!("-어{plain}"));
            push(format!("-아{plain}"));
        }
        return out;
    }

    if let Some(rest) = label.strip_prefix('-') {
        push(label.to_owned());
        if let Some(tail) = rest.strip_prefix('ㅂ') {
            push(format!("-습{tail}"));
        } else if let Some(tail) = rest.strip_prefix('습') {
            push(format!("-ㅂ{tail}"));
        } else if let Some(tail) = rest.strip_prefix('읍') {
            push(format!("-습{tail}"));
            push(format!("-ㅂ{tail}"));
        } else if let Some(tail) = rest.strip_prefix('ㄴ') {
            push(format!("-는{tail}"));
        } else if let Some(plain) = rest.strip_suffix('요')
            && !plain.is_empty()
        {
            push(format!("-{plain}"));
        }
        return out;
    }

    push(label.to_owned());
    out
}

/// Explain any trace label produced by [`crate::ko`].
pub fn explain_label(label: &str) -> GrammarNote {
    let (category, short_gloss, explanation) = lookup_note(label);
    GrammarNote {
        label: label.to_owned(),
        category: category.to_owned(),
        short_gloss: short_gloss.to_owned(),
        explanation,
        nikl_level: nikl_level_for_label(label),
        dict_queries: dict_queries_for_label(label),
    }
}

fn lookup_note(label: &str) -> (&'static str, &'static str, String) {
    // 1. Irregulars, contractions, prefinals, and core fixed forms.
    if let Some((cat, gloss, exp)) = exact_note(label) {
        return (cat, gloss, exp.to_owned());
    }

    // 2. Polite -요 added to a base ending (e.g. -네요, -는데요, -(으)ㄹ까요).
    if let Some(base) = label.strip_suffix('요')
        && base != "-"
        && base != "-아/어"
        && let Some((cat, gloss, exp)) = exact_note(base)
    {
        return (
            cat,
            gloss,
            format!("{exp} Ends with -요 for polite everyday speech (해요체)."),
        );
    }

    // 3. Quotative families: declarative (-다고/-ㄴ다고/-는다고), imperative (-(으)라고),
    //    propositive (-자고), and interrogative (-느냐고/-(으)냐고).
    if let Some(res) = quotation_note(label) {
        return res;
    }

    // 4. Retrospective -더- / colloquial -드- families.
    if let Some(res) = retrospective_note(label) {
        return res;
    }

    // 5. Formal/deferential -(스)ㅂ- and archaic humble -사옵-/-옵- families.
    if let Some(res) = formal_humble_note(label) {
        return res;
    }

    // 6. -(으)려- (intention), -(으)리- (literary future/conjecture), -(으)ㄹ- (prospective),
    //    -(으)ㄴ- / -는- (adnominal / background / exclamation), -거- / -든- / -로- / -러- families.
    if let Some(res) = family_note(label) {
        return res;
    }

    // Should never be reached for any rule in `ko.rs` (verified by unit test).
    (
        "Grammar",
        "inflectional ending",
        format!("Korean inflectional ending {label} attached to the predicate stem."),
    )
}

fn exact_note(label: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match label {
        // --- Stem, irregulars, contractions ---
        "stem" => (
            "Stem",
            "predicate stem",
            "The bare verb or adjective stem with -다 removed, before an ending attaches.",
        ),
        "-으-" => (
            "Connector",
            "epenthetic -으-",
            "Buffer vowel inserted after a consonant-final stem (other than ㄹ) before endings like -(으)면 or -(으)시-.",
        ),
        "ㅂ irregular" => (
            "Irregular",
            "ㅂ → 우/오 before vowel",
            "In ㅂ-irregular verbs/adjectives (e.g. 춥다, 돕다), final ㅂ changes to 우 (or 오 in 돕다/곱다) before a vowel ending: 춥 + 어요 → 추워요.",
        ),
        "ㄷ irregular" => (
            "Irregular",
            "ㄷ → ㄹ before vowel",
            "In ㄷ-irregular verbs (e.g. 듣다, 걷다), final ㄷ changes to ㄹ before a vowel ending: 듣 + 어요 → 들어요.",
        ),
        "ㅅ irregular" => (
            "Irregular",
            "ㅅ drops before vowel",
            "In ㅅ-irregular verbs/adjectives (e.g. 짓다, 낫다), final ㅅ drops before a vowel ending without contracting the vowels: 짓 + 어요 → 지어요.",
        ),
        "ㅎ irregular" => (
            "Irregular",
            "ㅎ drops / contracts",
            "In ㅎ-irregular adjectives (e.g. 파랗다, 그렇다), final ㅎ drops before ㄴ/ㄹ/ㅁ/으 and merges with -아/어 into ㅐ/ㅔ/ㅒ/ㅖ: 파랗 + 아요 → 파래요.",
        ),
        "르 irregular" => (
            "Irregular",
            "르 + 아/어 → ㄹ라/ㄹ러",
            "In 르-irregular predicates (e.g. 모르다, 부르다), ㅡ drops and an extra ㄹ is added before -아/어: 모르 + 아요 → 몰라요.",
        ),
        "러 irregular" => (
            "Irregular",
            "르 + 어 → 르러",
            "In 러-irregular predicates (이르다, 푸르다, 누르다), -어 becomes -러 after 르 instead of dropping ㅡ: 이르 + 어 → 이르러.",
        ),
        "우 irregular" => (
            "Irregular",
            "푸 + 어 → 퍼",
            "In the unique 우-irregular verb 푸다 (to scoop), ㅜ drops before -어: 푸 + 어요 → 퍼요.",
        ),
        "ㅐ contraction" => (
            "Contraction",
            "어쩌 + 어 → 어째",
            "Colloquial/standard contraction of 어쩌어 to 어째 (from 어쩌다).",
        ),
        "러 + 어 → 래" => (
            "Contraction",
            "그러/이러/저러 + 어 → 그래",
            "Contracted -아/어 form of 그러다, 이러다, or 저러다 (그러어 → 그래).",
        ),
        "되어 → 되 (nonstandard)" => (
            "Spelling",
            "nonstandard 되 for 돼",
            "Informal spelling using 되- where standard orthography writes 돼- (contracted from 되어-).",
        ),
        "이어 → 이여 (archaic/nonstandard)" => (
            "Spelling",
            "older/nonstandard 이여 for 이어",
            "Pre-1988 or colloquial spelling writing 이여/이였- where modern standard orthography writes 이어/이었-.",
        ),
        "되어 → 되여 (archaic/nonstandard)" => (
            "Spelling",
            "older/nonstandard 되여 for 되어",
            "Pre-1988 or colloquial spelling writing 되여/되였- where modern standard orthography writes 되어/되었-.",
        ),
        "-지 (하 contraction)" | "-지 (하 drop)" => (
            "Contraction",
            "하 + -지 contracted (간편치 / 생각지)",
            "Standard 하-contraction (한글 맞춤법 제40항): 하 merges with -지 into -치 after vowels/sonorants (간편치) or drops after ㄱ/ㄷ/ㅂ/ㅅ (생각지).",
        ),
        "-게 (하 contraction)" => (
            "Contraction",
            "하 + -게 → -케 (가능케)",
            "Standard 하-contraction (한글 맞춤법 제40항): 하 merges with -게 into -케 (가능케 하다 'make possible').",
        ),
        "-다 (하 contraction)" => (
            "Contraction",
            "하 + -다 → -타 (분명타)",
            "Literary 하-contraction (한글 맞춤법 제40항): 하 merges with -다 into -타 (분명타, 무심타).",
        ),
        "-건대 (하 contraction)" | "-건대 (하 drop)" => (
            "Contraction",
            "하 + -건대 contracted (단언컨대 / 생각건대)",
            "Formal 하-contraction of -하건대 ('in my estimation/assertion': 단언컨대, 확신컨대, 생각건대).",
        ),
        "-고자 (하 contraction)" => (
            "Contraction",
            "하 + -고자 → -코자 (성공코자)",
            "Formal 하-contraction of -하고자 ('intending / in order to': 성공코자).",
        ),
        "-더라 (하 contraction)" => (
            "Contraction",
            "하 + -더라 → -터라 (생각터라)",
            "Literary 하-contraction of -하더라 (retrospective 'I found that …').",
        ),
        "-는 (contracted)" => (
            "Particle",
            "topic particle (contracted)",
            "Topic particle 는 contracted into a preceding vowel-ending noun or pronoun (나는 → 난, 얘기는 → 얘긴).",
        ),
        "-를 (contracted)" => (
            "Particle",
            "object particle (contracted)",
            "Direct object particle 를 contracted into a preceding vowel-ending noun or pronoun (나를 → 날, 그것을 → 그걸).",
        ),
        "-이 (contracted)" => (
            "Particle",
            "subject particle (contracted)",
            "Subject particle 이 contracted with 거 (것): 그것이 → 그게 ('that thing' as subject).",
        ),
        "-의 (contracted)" => (
            "Particle",
            "possessive particle (contracted)",
            "Possessive particle 의 contracted with 나/너/저: 나의 → 내 ('my'), 너의 → 네 ('your'), 저의 → 제 ('my', humble).",
        ),
        "-가 (contracted)" => (
            "Particle",
            "subject particle (before -가)",
            "Subject particle 가 changes a preceding pronoun stem: 나 + 가 → 내가 ('I'), 너 + 가 → 네가 ('you'), 저 + 가 → 제가 ('I', humble), 누구 + 가 → 누가 ('who').",
        ),
        "-에게 (contracted)" => (
            "Particle",
            "dative particle (contracted)",
            "Dative particle 에게 ('to') contracted with 나/너/저: 나에게 → 내게 ('to me'), 너에게 → 네게 ('to you'), 저에게 → 제게 ('to me', humble).",
        ),

        // --- Prefinals (선어말어미) & built-in auxiliaries ---
        "-았/었-" => (
            "Tense",
            "past / completed",
            "Marks a past event or a completed state that still holds (e.g. 먹었다 'ate', 앉았다 'sat/is sitting'). Uses -았- after ㅏ/ㅗ stems and -었- otherwise.",
        ),
        "-았/었었-" => (
            "Tense",
            "remote / discontinuous past",
            "Past-perfect marker for an experience or state in the past that no longer continues (e.g. 갔었다 'had gone and returned').",
        ),
        "-겠-" => (
            "Mood",
            "conjecture / intention",
            "Expresses the speaker's intention ('will'), presumption ('must be / seems'), or polite softening (알겠습니다 'I understand').",
        ),
        "-(으)시-" => (
            "Honorific",
            "subject honorific",
            "Shows respect toward the grammatical subject of the verb or adjective (e.g. 가시다, 읽으시다).",
        ),
        "-더-" => (
            "Aspect",
            "retrospective (recalled)",
            "Recalls something the speaker directly witnessed, felt, or experienced in the past.",
        ),
        "-잖-" => (
            "Ending",
            "isn't it? / as you know",
            "Contraction of -지 않- used to remind the listener of a shared fact or give an obvious reason ('you know…', 'isn't it…').",
        ),
        "-아/어지-" => (
            "Auxiliary",
            "become / get (passive-inchoative)",
            "Turns adjectives into 'become …' (예뻐지다 'become pretty') and verbs into passive/spontaneous states (만들어지다 'be made').",
        ),
        "-고는 하다" | "-곤 하다" => (
            "Auxiliary",
            "used to / often do",
            "Indicates a habitual or repeated action ('often does', 'used to do'). -곤 하다 is the shortened form of -고는 하다.",
        ),
        "-느니만 못하다" => (
            "Expression",
            "worse than doing",
            "States that doing the action is no better than (or worse than) an alternative.",
        ),
        "-이" => (
            "Derivation",
            "adverbial -이",
            "Derives an adverb from an adjective stem (없이 'without', from 없다).",
        ),

        // --- Everyday sentence endings ---
        "-아/어" => (
            "Ending",
            "informal / connective -아/어",
            "Informal non-polite sentence ending (반말: statements, questions, commands) or the infinitive stem used before auxiliaries.",
        ),
        "-아/어요" => (
            "Ending",
            "polite informal (해요체)",
            "Standard polite everyday sentence ending for statements, questions, requests, and suggestions.",
        ),
        "-에요" => (
            "Ending",
            "polite copula (이에요/예요)",
            "Polite present form of 이다 ('is/am/are') or 아니다 ('is not'): 이에요 after consonants, 예요 after vowels.",
        ),
        "-다" => (
            "Ending",
            "plain declarative",
            "Plain-style (해라체) statement ending used in writing, narration, diaries, adjectives, and after past/future markers (-았다, -겠다).",
        ),
        "-ㄴ다" | "-는다" => (
            "Ending",
            "plain present declarative (verb)",
            "Plain-style (해라체) present-tense statement ending for action verbs (-ㄴ다 after vowels/ㄹ, -는다 after consonants).",
        ),
        "-습니다" | "-ㅂ니다" => (
            "Ending",
            "formal polite statement",
            "Deferential formal statement ending (하십시오체) used in news, presentations, and formal speech.",
        ),
        "-읍니다" => (
            "Ending",
            "formal polite statement (pre-1988)",
            "Pre-1988 spelling of -습니다 after consonant stems (하십시오체, e.g. 했읍니다 → 했습니다). Still appears in older books and period dialogue.",
        ),
        "-습니까" | "-ㅂ니까" => (
            "Ending",
            "formal polite question",
            "Deferential formal question ending (하십시오체).",
        ),
        "-읍니까" => (
            "Ending",
            "formal polite question (pre-1988)",
            "Pre-1988 spelling of -습니까 after consonant stems (하십시오체, e.g. 했읍니까 → 했습니까).",
        ),
        "-요" => (
            "Ending",
            "polite marker",
            "Polite sentence-final marker added to informal forms and copular stems.",
        ),
        "-야" => (
            "Ending",
            "informal copula / emphasis",
            "Informal sentence ending of 이다 ('is') or 아니다 ('is not'); also used for emphasis.",
        ),
        "-지" => (
            "Ending",
            "seeking agreement / right?",
            "Checks agreement ('right?'), softens a statement/suggestion, or connects to negative auxiliaries (-지 않다/못하다/말다).",
        ),
        "-지요" | "-죠" => (
            "Ending",
            "polite seeking agreement",
            "Polite form of -지 ('right?', 'isn't it?', 'of course'). -죠 is the common spoken contraction of -지요.",
        ),
        "-네" => (
            "Ending",
            "mild surprise / realization",
            "Expresses immediate realization or mild surprise at something just noticed ('oh, it really is…').",
        ),
        "-군" | "-구나" | "-는군" | "-는구나" | "-로군" | "-로구나" => (
            "Ending",
            "exclamatory realization",
            "Exclamation on newly realizing or discovering a fact ('oh, I see…!', 'how …!'). -는군/-는구나 attach to present verbs; -로군/-로구나 to 이다.",
        ),
        "-구먼" | "-구만" | "-구려" | "-구료" | "-구면" | "-는구먼" | "-는구만" | "-는구려"
        | "-는구료" | "-는구면" | "-로구먼" | "-로구만" | "-로구려" | "-로구료" | "-로구면"
        | "-로고나" | "-로고" => (
            "Ending",
            "exclamatory (colloquial/older)",
            "Slightly older, literary, or dialectal exclamatory ending noting a realization or impression ('indeed…', 'so it is…').",
        ),
        "-자" => (
            "Ending",
            "let's … / as soon as",
            "Plain-style suggestion ('let's …'), or as a connective meaning 'as soon as / upon doing'.",
        ),
        "-자꾸나" => (
            "Ending",
            "friendly 'let's …'",
            "Warm, slightly older plain-style suggestion ('come on, let's …').",
        ),
        "-자구" => (
            "Ending",
            "colloquial 'let's …'",
            "Colloquial form of -자고 used to urge or repeat a suggestion ('I said let's …').",
        ),
        "-(으)세요" => (
            "Ending",
            "polite honorific / please",
            "Polite honorific ending (-(으)시- + -어요) used for respectful statements, questions, and polite requests ('please …').",
        ),
        "-(으)세" | "-(으)세나" => (
            "Ending",
            "familiar 'let's …' (하게체)",
            "Familiar senior-to-junior or literary propositive ('let us …').",
        ),
        "-(으)십시오" | "-(으)시오" => (
            "Ending",
            "formal polite command",
            "Formal honorific imperative ('please do …'), common in signs, announcements, and formal requests.",
        ),
        "-(으)소서" | "-(으)옵소서" | "-(으)십사" => (
            "Ending",
            "reverent plea / prayer",
            "Very respectful or archaic request/prayer ('may you please …', 'I humbly ask').",
        ),
        "-(으)ㅂ시다" | "-(으)십시다" => (
            "Ending",
            "formal 'let's …'",
            "Polite formal suggestion ('let's …'). -(으)십시다 adds subject honorification.",
        ),
        "-(으)ㅂ시오" | "-(으)ㅂ쇼" | "-(으)시압" | "-(으)사이다" => (
            "Ending",
            "formal/archaic command or proposal",
            "Older or very deferential formal command/proposal ending.",
        ),
        "-아/어라" | "-(으)라" | "-거라" | "-너라" => (
            "Ending",
            "plain imperative",
            "Plain-style (해라체) direct command ('do …!'). -거라 (가거라) and -너라 (오너라) are traditional imperative forms.",
        ),
        "-에라" => (
            "Ending",
            "exclamatory command (literary)",
            "Literary/expressive exclamatory ending after -았/었- (e.g. 'how …!').",
        ),
        "-나" | "-니" | "-냐" | "-느냐" | "-(으)냐" => (
            "Ending",
            "plain/soft question",
            "Question ending: -니/-냐/-느냐 are informal plain questions; -나 is a softer, wondering question ('I wonder if…', polite -나요).",
        ),
        "-(으)나" => (
            "Connective",
            "but / although / whether",
            "Connects contrasting clauses ('but / although', more literary than -지만), or pairs choices ('whether … or …').",
        ),
        "-(으)니" => (
            "Connective",
            "since / because / when",
            "Gives a reason ('since / because') or introduces a discovery made after doing the first action ('when I did X, I found Y').",
        ),
        "-(으)뇨" | "-느뇨" | "-남" => (
            "Ending",
            "literary/rhetorical question",
            "Older or slightly expressive question ending ('could it be…?', 'why is it…?').",
        ),
        "-나이다" | "-나이까" => (
            "Ending",
            "archaic deferential",
            "Archaic very respectful statement (-나이다) or question (-나이까), common in historical dramas and scripture.",
        ),

        // --- Core connectives (연결어미) ---
        "-고" => (
            "Connective",
            "and / then",
            "Links clauses ('and') or sequential actions ('do X and then Y'); also pairs with auxiliaries like -고 있다 / -고 싶다.",
        ),
        "-고요" => (
            "Ending / Connective",
            "and … / soft follow-up (polite)",
            "Polite form of -고: adds an afterthought ('and also…'), softens a correction or negation (아니고요 'actually it's not, and…'), or sets up a contrast/follow-up.",
        ),
        "-고서" => (
            "Connective",
            "after doing",
            "Emphasizes that the first action finishes before the next happens ('after doing X, …').",
        ),
        "-고는" | "-곤" => (
            "Connective",
            "after doing / habitually",
            "Adds topic contrast to -고 ('after doing X, …') or forms the habitual pattern -고는/-곤 하다.",
        ),
        "-고도" | "-고서도" => (
            "Connective",
            "even after doing",
            "Highlights a surprising contrast after completing an action ('even though / even after doing X').",
        ),
        "-고서는" => (
            "Connective",
            "after doing (topic/contrast)",
            "Sequential -고서 with topic marker 는 ('after doing X, …').",
        ),
        "-고서야" => (
            "Connective",
            "only after doing",
            "Emphatic sequential connective ('only after doing X did …').",
        ),
        "-고만" => (
            "Connective",
            "only doing / just …",
            "Combines -고 with limiter 만 ('just doing X and nothing else', or before 말다).",
        ),
        "-고말고" => (
            "Ending",
            "of course! / certainly",
            "Emphatic agreement ('of course!', 'you bet!').",
        ),
        "-고야" => (
            "Connective",
            "only after / certainly",
            "Emphasizes 'only after doing X' or combines with 말다 (-고야 말다 'end up definitely doing').",
        ),
        "-고자" | "-고저" => (
            "Connective",
            "in order to (formal)",
            "Formal/written expression of purpose or intention ('in order to', 'intending to').",
        ),
        "-지만" | "-지마는" | "-지만서도" => (
            "Connective",
            "but / although",
            "Contrasts two clauses ('but', 'however', 'although'). -지마는 and -지만서도 are emphatic/colloquial variants.",
        ),
        "-진" | "-질" => (
            "Contraction",
            "-지는 / -지를 (contracted)",
            "Spoken contraction of -지는 (-진) or -지를 (-질), commonly used before negative auxiliaries (먹질 않아).",
        ),
        "-게" => (
            "Connective",
            "so that / -ly (adverbial)",
            "Turns an adjective into an adverb ('-ly') or expresses purpose/result ('so that …').",
        ),
        "-게끔" => (
            "Connective",
            "so that (emphatic)",
            "Emphatic version of -게 ('so that', 'to the point where').",
        ),
        "-게나" => (
            "Ending",
            "gentle command (하게체)",
            "Familiar older-to-younger command or permission ('go ahead and …').",
        ),
        "-게시리" => (
            "Connective",
            "so that (colloquial/dialect)",
            "Colloquial/dialectal variant of -게 ('so that').",
        ),
        "-도록" => (
            "Connective",
            "so that / until",
            "Expresses goal, extent, or time limit ('so that …', 'to the extent that', 'until').",
        ),
        "-듯" | "-듯이" => (
            "Connective",
            "as if / just like",
            "Compares an action or state to something else ('as if', 'just as').",
        ),
        "-되" | "-(으)되" => (
            "Connective",
            "although / provided that",
            "Formal connective granting a fact while adding a condition or contrast ('does X, yet/provided that Y').",
        ),
        "-아/어서" => (
            "Connective",
            "because / and then",
            "Shows cause/reason ('because / so', not used with imperatives) or tight sequence ('do X and then Y').",
        ),
        "-아/어선" | "-아/어서는" => (
            "Connective",
            "if/since doing (-아/어서는)",
            "Sequential/causal -아/어서 with topic marker 는, often introducing a negative consequence ('if you do X like that, …').",
        ),
        "-아/어서도" => (
            "Connective",
            "even after / even while",
            "Concessive sequential connective ('even after doing X, …'; e.g. 죽어서도 'even in death').",
        ),
        "-아/어서야" => (
            "Connective",
            "only after / how could (if)",
            "Emphatic -아/어서 + 야 ('only once X happened', or rhetorical 'if X, how could…').",
        ),
        "-아/어서만" => (
            "Connective",
            "only by doing",
            "Sequential/causal -아/어서 with limiter 만 ('only by doing X').",
        ),
        "-아/어도" => (
            "Connective",
            "even if / although",
            "Concessive connective ('even if', 'even though', 'no matter …').",
        ),
        "-아/어야" | "-아/어야만" => (
            "Connective",
            "only if / must",
            "States a necessary condition ('only if / only when'; with 되다/하다/겠다 means 'must / have to'). -야만 adds 'only'.",
        ),
        "-아/어야지" | "-아/어야죠" | "-아/어야지요" => (
            "Ending",
            "should / I must",
            "Expresses determination or advice ('I ought to …', 'you should …').",
        ),
        "-아/어다" | "-아/어다가" | "-아/어다가는" | "-아/어다간" | "-아/어다도" => {
            (
                "Connective",
                "do X and bring/transfer",
                "Shows completing an action on something and carrying it over to another place or action (사다가 'buy and bring').",
            )
        }
        "-아/어지이다" => (
            "Ending",
            "archaic wish",
            "Archaic literary ending expressing a heartfelt wish ('may it become…').",
        ),
        "-(으)면" | "-(으)면은" => (
            "Connective",
            "if / when",
            "Standard conditional connective ('if …', 'whenever …'). -(으)면은 adds colloquial topic emphasis.",
        ),
        "-(으)면서" | "-(으)면서는" => (
            "Connective",
            "while doing",
            "Two actions or states occurring simultaneously with the same subject ('while …', 'at the same time').",
        ),
        "-(으)면서도" => (
            "Connective",
            "even while doing (contrast)",
            "Concessive simultaneous connective ('even though / even while doing X, …'; e.g. 알면서도 'even though I know').",
        ),
        "-(으)며" => (
            "Connective",
            "and / while (written)",
            "Written/formal connective listing parallel facts or simultaneous actions ('and', 'while').",
        ),
        "-(으)므로" => (
            "Connective",
            "therefore / because (formal)",
            "Formal written causal connective ('because', 'since', 'therefore').",
        ),
        "-(으)니까" | "-(으)니깐" | "-(으)니까는" | "-(으)니까느루" => (
            "Connective",
            "because / when",
            "Gives a subjective reason (can be followed by commands/suggestions, unlike -아/어서) or marks a discovery ('when I did X, …').",
        ),
        "-(으)니라" | "-느니라" | "-나니" | "-나니라" => (
            "Ending",
            "declarative (archaic/didactic)",
            "Literary or didactic statement/connective ending ('it is so / remember that…').",
        ),
        "-(으)니만큼" | "-(으)니만치" | "-느니만큼" | "-느니만치" => (
            "Connective",
            "inasmuch as / since",
            "Connects a strong reason proportional to the result ('since … so much, …').",
        ),
        "-(으)나마" => (
            "Connective",
            "though modest / at least",
            "Concedes something is not ideal yet still worthwhile ('although it is barely/modestly …').",
        ),
        "-(으)러" => (
            "Connective",
            "in order to (with motion)",
            "Expresses the purpose of going or coming (used with motion verbs like 가다, 오다: 먹으러 가다 'go to eat').",
        ),
        "-(으)락" => (
            "Connective",
            "alternating (-(으)락 말락)",
            "Paired connective showing an action repeating or hovering on the verge (오락가락 'coming and going').",
        ),
        "-(으)랴" => (
            "Ending",
            "rhetorical 'would/could …?'",
            "Literary rhetorical question ('how could one …?') or alternating connective ('doing X and Y').",
        ),
        "-다가" | "-다가는" | "-다간" | "-다가도" => (
            "Connective",
            "while doing (interrupted/shift)",
            "Marks an action interrupted or shifting to another state ('while doing X, then Y'). -다가는/-다간 warns of a bad result; -다가도 means 'even while doing X'.",
        ),
        "-자마자" => (
            "Connective",
            "as soon as",
            "Indicates that the second event happens immediately after the first ('as soon as …').",
        ),
        "-다시피" => (
            "Connective",
            "as you know / almost",
            "Means 'as you can see/know' (보다시피) or 'practically / almost' (살다시피 하다).",
        ),
        "-다마다" => (
            "Ending",
            "of course! / without fail",
            "Emphatic affirmative ending ('of course!', 'naturally!').",
        ),
        "-다오" => (
            "Ending",
            "please give/do (literary)",
            "Older/literary request form of 달라고 ('please give/do for me').",
        ),
        "-다손" => (
            "Connective",
            "even supposing (-다손 치더라도)",
            "Concessive connective introducing an extreme assumption ('even if one grants that…').",
        ),
        "-도다" | "-는도다" | "-로다" => (
            "Ending",
            "poetic exclamation",
            "Archaic/poetic exclamatory ending ('how … it is!').",
        ),
        "-느라고" | "-느라" => (
            "Connective",
            "because of doing (effort/excuse)",
            "Explains that being busy with the first action caused a (usually unintended or negative) result ('because I was busy …').",
        ),
        "-느니" => (
            "Connective",
            "rather than / since",
            "Compares two undesirable options ('rather than doing X, …') or expresses a literary reason.",
        ),

        // --- Nominalizers & Modifiers (전성어미) ---
        "-기" => (
            "Nominalizer",
            "verb → noun (-ing / to …)",
            "Turns a verb or adjective into a noun phrase (먹기 'eating', 읽기 쉽다 'easy to read').",
        ),
        "-기를" | "-기가" | "-기는" | "-기도" | "-기만" | "-기에는" | "-기에도" | "-기보다"
        | "-기까지" | "-기부터" | "-기조차" | "-기나" | "-기야" => (
            "Nominalizer",
            "-기 + particle (nominalized)",
            "Nominalizer -기 followed by a particle (e.g. -기를 object, -기가 subject, -기도 'also does', -기만 'only', -기에는 'for …ing', -기보다 'rather than').",
        ),
        "-기에" | "-길래" => (
            "Connective",
            "because / since (observed)",
            "Gives the reason for the speaker's reaction or action ('because / seeing that …'). -길래 is common in speech; -기에 is more written.",
        ),
        "-기로" => (
            "Connective",
            "deciding to / known for",
            "Used in patterns like -기로 하다 ('decide to') or -기로 유명하다 ('famous for').",
        ),
        "-긴" | "-길" => (
            "Contraction",
            "-기는 / -기를 (contracted)",
            "Contraction of nominalizer -기 + topic 는 (-긴) or object 를 (-길).",
        ),
        "-기로서니" | "-기로서" | "-기로니" | "-기로선들" => (
            "Connective",
            "even if / granted that",
            "Strong concessive ('even though X may be true, that still doesn't justify Y').",
        ),
        "-(으)ㅁ" => (
            "Nominalizer",
            "formal nominalizer / note ending",
            "Turns a predicate into a noun (삶 'life', 믿음 'belief') or ends concise written notes/signs.",
        ),
        "-(으)ㅁ세" | "-(으)ㅁ도" | "-(으)ㅁ에랴" => (
            "Ending",
            "nominalized literary ending",
            "Literary or familiar ending built on the nominalizer -(으)ㅁ (e.g. 감세 'I shall go').",
        ),
        "-(으)ㅁ을" | "-(으)ㅁ이" | "-(으)ㅁ은" | "-(으)ㅁ에" | "-(으)ㅁ에도" | "-(으)ㅁ에는"
        | "-(으)ㅁ으로" | "-(으)ㅁ으로써" | "-(으)ㅁ의" | "-(으)ㅁ과" | "-(으)ㅁ이나"
        | "-(으)ㅁ이다" | "-(으)ㅁ이었다" | "-(으)ㅁ입니다" => (
            "Nominalizer",
            "-(으)ㅁ + particle (formal noun)",
            "Formal nominalizer -(으)ㅁ followed by a particle or copula (e.g. 했음을 'that one did', 있음에도 'despite there being', 있음으로 'by being').",
        ),
        "-는" => (
            "Modifier",
            "present noun modifier",
            "Turns a present-tense verb (or 있다/없다) into a modifier before a noun (먹는 사람 'the person who eats').",
        ),
        "-(으)ㄴ" => (
            "Modifier",
            "past (verb) / present (adj) modifier",
            "Modifies a following noun: past/completed for verbs (먹은 빵 'bread that was eaten'), present state for adjectives (예쁜 꽃 'pretty flower').",
        ),
        "-(으)ㄹ" => (
            "Modifier",
            "future / prospective modifier",
            "Modifies a following noun with future, potential, or hypothetical meaning (먹을 빵 'bread to eat / that will be eaten').",
        ),

        // --- Background / Contrast / Question -는데 / -(으)ㄴ데 / -는지 / -(으)ㄴ지 ---
        "-는데" | "-(으)ㄴ데" => (
            "Connective",
            "background / but / and",
            "Sets up context/background for the next clause, softens a contrast ('but'), or trails off at sentence end to invite a response.",
        ),
        "-는데도" | "-(으)ㄴ데도" => (
            "Connective",
            "even though / despite",
            "Concessive form of -는데/-(으)ㄴ데 + 도 ('even though …, still …'; e.g. 있는데도, 좋은데도).",
        ),
        "-는지" | "-(으)ㄴ지" | "-는지는" | "-(으)ㄴ지는" | "-는지를" | "-(으)ㄴ지를"
        | "-는지가" | "-(으)ㄴ지가" => (
            "Connective",
            "whether / indirect question",
            "Embeds an indirect question ('whether …', 'who/what/how …'), optionally followed by a topic/object/subject particle.",
        ),
        "-는지도" | "-(으)ㄴ지도" => (
            "Connective",
            "even whether … (-(으)ㄴ지도)",
            "Indirect question -는지/-(으)ㄴ지 + 도 ('even whether …', often with 모르다).",
        ),
        "-는가" | "-(으)ㄴ가" => (
            "Ending",
            "soft question / wondering",
            "Gentle or self-directed question ('is it …?', 'I wonder whether …').",
        ),
        "-는걸" | "-(으)ㄴ걸" => (
            "Ending",
            "soft realization / mild pushback",
            "Expresses gentle surprise, admiration, or soft disagreement ('actually it's …!', 'oh, it is …').",
        ),
        "-는감" | "-(으)ㄴ감" => (
            "Ending",
            "colloquial 'I wonder if…'",
            "Colloquial/humorous self-questioning ending ('hmm, is it really…?').",
        ),
        "-는고" | "-(으)ㄴ고" => (
            "Ending",
            "literary wondering question",
            "Archaic or literary reflective question ('what could it be…?').",
        ),
        "-는바" | "-(으)ㄴ바" => (
            "Connective",
            "as / given that (formal)",
            "Formal/official connective setting up a premise ('as it is the case that …').",
        ),
        "-는지라" | "-(으)ㄴ지라" => (
            "Connective",
            "since / given that (literary)",
            "Slightly formal/literary causal connective ('because / being that …').",
        ),
        "-는지고" | "-(으)ㄴ지고" => (
            "Ending",
            "poetic exclamation",
            "Archaic/poetic exclamation ('oh, how …!').",
        ),
        "-는뎁쇼" | "-(으)ㄴ뎁쇼" => (
            "Ending",
            "deferential spoken -는데요",
            "Old-fashioned deferential/colloquial version of -는데요 / -(으)ㄴ데요.",
        ),
        "-는과니" | "-는궈니" => (
            "Ending",
            "dialectal exclamation",
            "Regional/archaic exclamatory ending noting a realization.",
        ),
        "-(으)ㄴ들" => (
            "Connective",
            "even if (rhetorical)",
            "Concessive implying it makes no difference ('even if one did X, what use would it be?').",
        ),
        "-(으)ㄴ즉" | "-(으)ㄴ즉슨" => (
            "Connective",
            "when / seeing that (formal)",
            "Formal/literary connective ('upon doing X, it turned out…' / 'inasmuch as').",
        ),

        // --- -거- and -든- families ---
        "-거나" => (
            "Connective",
            "or (choices)",
            "Lists alternative actions or states ('do X or Y').",
        ),
        "-거든" => (
            "Connective",
            "if (condition) / because (you see)",
            "Mid-sentence: 'if / should it happen that' (with commands/plans). Sentence-final (-거든요): gives a background explanation ('because, you see…').",
        ),
        "-거들랑" | "-걸랑" => (
            "Connective",
            "if (colloquial -거든)",
            "Colloquial variant of conditional -거든 ('if it turns out that…').",
        ),
        "-건" => (
            "Connective",
            "whether / or (-거나/-거든)",
            "Shortened form of -거나 ('whether … or …') or -거든.",
        ),
        "-건대" => (
            "Connective",
            "in my view (formal)",
            "Formal literary framing used with verbs of thinking/hearing (생각하건대 'in my estimation').",
        ),
        "-건만" | "-건마는" => (
            "Connective",
            "although / yet (regretful)",
            "Literary contrast expressing disappointment or unexpectedness ('although X, nevertheless Y').",
        ),
        "-거니" => (
            "Connective",
            "alternating / assuming",
            "Used in paired verbs (오고 가거니) or to report an assumption ('thinking that…').",
        ),
        "-거니와" => (
            "Connective",
            "not only … but also",
            "Formal additive connective acknowledging one fact and adding another ('not only is X true, but Y as well').",
        ),
        "-거늘" => (
            "Connective",
            "whereas / seeing that (archaic)",
            "Archaic/literary connective highlighting a strong contrast or premise.",
        ),
        "-것다" => (
            "Ending",
            "surely / must be (archaic)",
            "Archaic/literary emphatic conjecture ('surely it will/must …').",
        ),
        "-관데" => (
            "Connective",
            "what makes …? (archaic)",
            "Archaic/literary rhetorical connective ('what could it be that makes…').",
        ),
        "-거던" | "-거드면" => (
            "Connective",
            "if (colloquial/archaic -거든)",
            "Variant spelling of conditional -거든 / -거든면 ('if …').",
        ),
        "-든" | "-든지" | "-든가" => (
            "Connective",
            "whether … or / regardless",
            "Expresses indifference among choices ('whether X or Y', 'any …'). -든 is the shortened form of -든지.",
        ),
        "-든걸" | "-든고" | "-든데" => (
            "Ending",
            "retrospective variant (-던-)",
            "Colloquial/dialectal variant of retrospective -던걸, -던고, or -던데.",
        ),

        // --- Copular (이다 / 아니다) specialized forms ---
        "-라서" => (
            "Connective",
            "because it is (이다/아니다)",
            "Copular form of -아/어서 ('because it is …' / 'because it is not …').",
        ),
        "-라도" => (
            "Connective",
            "even if it is (이다/아니다)",
            "Copular form of -아/어도 ('even if it is …', 'at least …').",
        ),
        "-라야" | "-라야만" => (
            "Connective",
            "only if it is (이다/아니다)",
            "Copular form of -아/어야 ('only if it is …').",
        ),
        "-로되" => (
            "Connective",
            "though it is (formal 이다)",
            "Formal/literary copular contrast ('it is X, yet …').",
        ),
        "-로세" | "-로라" => (
            "Ending",
            "familiar/literary 'it is …'",
            "Older or literary copular statement ending ('it is indeed …').",
        ),
        "-올시다" | "-올습니다" => (
            "Ending",
            "old-fashioned polite 'it is'",
            "Old-fashioned deferential copular ending (e.g. 아니올시다 'it is not so').",
        ),
        "-언정" | "-언만" | "-언마는" => (
            "Connective",
            "even though it is (이다)",
            "Literary concessive copular connective ('even if it is X, still Y').",
        ),
        "-로서니" => (
            "Connective",
            "even though it is (이다)",
            "Concessive copular connective ('even if it happens to be X, …').",
        ),
        "-랍시고" => (
            "Connective",
            "claiming to be (sarcastic)",
            "Slightly sarcastic copular connective ('pretending/claiming to be …').",
        ),
        "-러니" | "-러니라" | "-러라" | "-러이다" | "-러이까" | "-러니이다" | "-러니이까"
        | "-런가" | "-런들" => (
            "Ending",
            "retrospective copula (이다)",
            "Literary/retrospective form of the copula 이다 (corresponding to -더니/-더라/-던가/-던들).",
        ),

        // --- Short ambiguous / literary fallbacks ---
        "-(으)마" => (
            "Ending",
            "I promise I will (plain)",
            "Speaker's promise to a listener in plain/familiar speech ('I'll do it for you').",
        ),
        "-(으)매" => (
            "Connective",
            "since / as (archaic)",
            "Archaic/literary causal connective ('because / as …').",
        ),
        "-(으)우" | "-(으)이" => (
            "Ending",
            "colloquial 하오체 / old ending",
            "Colloquial or older polite-familiar ending (하오체: '… you see').",
        ),
        "-누" | "-디" => (
            "Ending",
            "old exclamation / question",
            "Colloquial or older expressive exclamation (-누) or retrospective question (-디).",
        ),
        _ => return None,
    })
}

fn quotation_note(label: &str) -> Option<(&'static str, &'static str, String)> {
    // Strip polite -요 if present so we handle -대요, -래요, etc. cleanly.
    let (core, polite) = match label.strip_suffix('요') {
        Some(c) if !c.is_empty() && c != "-" => (c, true),
        _ => (label, false),
    };
    let polite_suffix = if polite {
        " Ends with -요 for polite speech."
    } else {
        ""
    };

    // Match speech-act prefix and tail.
    let (kind, tail) = if core == "-느냐고" || core == "-(으)냐고" || core == "-냐고" {
        return Some((
            "Quotation",
            "indirect question ('asked if…')",
            format!(
                "Quotes a question ('asked whether / what …', from -느냐/-(으)냐 + -고).{polite_suffix}"
            ),
        ));
    } else if matches!(core, "-느냬" | "-(으)냬" | "-냬") {
        return Some((
            "Quotation",
            "hearsay question ('asked whether …')",
            format!(
                "Spoken contraction of -(느/으)냐고 해: reports someone's question ('they asked whether …').{polite_suffix}"
            ),
        ));
    } else if core == "-재" {
        return Some((
            "Quotation",
            "hearsay 'let's …' (-자고 해)",
            format!(
                "Spoken contraction of -자고 해: reports a suggestion ('they suggested we …').{polite_suffix}"
            ),
        ));
    } else if let Some(t) = core.strip_prefix("-는") {
        if t.starts_with(['다', '단', '담', '답', '대', '댄']) {
            ("present verb quotation", t)
        } else {
            return None;
        }
    } else if let Some(t) = core.strip_prefix("-ㄴ") {
        if t.starts_with(['다', '단', '담', '답', '대', '댄']) {
            ("present verb quotation", t)
        } else {
            return None;
        }
    } else if core
        .strip_prefix('-')
        .is_some_and(|t| t.starts_with(['다', '단', '담', '답', '대', '댄']))
    {
        ("declarative quotation", &core[1..])
    } else if core
        .strip_prefix("-(으)")
        .is_some_and(|t| t.starts_with(['라', '란', '람', '랍', '래']))
    {
        ("imperative/copular quotation", &core["-(으)".len()..])
    } else {
        let t = core.strip_prefix("-자")?;
        if matches!(
            t,
            "고" | "면"
                | "니까"
                | "며"
                | "면서"
                | "느니"
                | "네"
                | "는데"
                | "던데"
                | "더라"
                | "더라고"
        ) {
            ("propositive quotation ('let's…')", t)
        } else {
            return None;
        }
    };

    // Map quotation tail to exact meaning.
    if kind.starts_with("propositive") {
        let (gloss, detail) = match tail {
            "고" => (
                "quoted 'let's …'",
                "Quotes a suggestion ('said let's …', -자 + -고).",
            ),
            "면" => (
                "if suggesting 'let's …'",
                "Conditional on a suggestion ('if we are to …', -자고 하면).",
            ),
            "니까" => (
                "since suggesting 'let's …'",
                "Gives a quoted suggestion as a reason ('since someone suggested …').",
            ),
            "며" | "면서" => (
                "saying 'let's …'",
                "Quotes a suggestion while doing another action or confirming it ('saying let's …').",
            ),
            "느니" => (
                "saying 'let's …' (listed)",
                "Lists quoted suggestions ('saying let's do this, let's do that').",
            ),
            "네" => (
                "hearsay 'let's …'",
                "Reports a suggestion with mild surprise ('they say let's …').",
            ),
            "는데" => (
                "they suggest 'let's …' (background)",
                "Gives a quoted suggestion as background or contrast ('they say let's …, and/but …').",
            ),
            "던데" | "더라" | "더라고" => (
                "recalled suggestion ('said let's …')",
                "Recalls someone making a suggestion ('I heard them say let's …').",
            ),
            _ => return None,
        };
        return Some(("Quotation", gloss, format!("{detail}{polite_suffix}")));
    }

    // Normalize "다/단/담/답/대/댄..." and "라/란/람/랍/래..." tails.
    let (is_imp, rest) = match tail {
        "대" => (false, "대"),
        "댄다" => (false, "댄다"),
        "단" => (false, "ㄴ"),
        "단다" => (false, "ㄴ다"),
        "담" => (false, "ㅁ"),
        "답니다" => (false, "ㅂ니다"),
        "답니까" => (false, "ㅂ니까"),
        "답시고" => (false, "ㅂ시고"),
        "래" => (true, "래"),
        "란" => (true, "ㄴ"),
        "란다" => (true, "ㄴ다"),
        "람" => (true, "ㅁ"),
        "랍니다" => (true, "ㅂ니다"),
        "랍니까" => (true, "ㅂ니까"),
        _ => {
            if let Some(r) = tail.strip_prefix('다') {
                (false, r)
            } else {
                let r = tail.strip_prefix('라')?;
                (true, r)
            }
        }
    };

    let mode_desc = if is_imp {
        "a command or copular statement (-(으)라고 / 이라고)"
    } else {
        "a statement (-다고)"
    };

    let (gloss, detail) = match rest {
        "대" | "래" => (
            "hearsay ('they say …')",
            format!(
                "Spoken contraction of {mode_desc} + 해: reports hearsay ('they say …', 'I heard …')."
            ),
        ),
        "댄다" => (
            "hearsay ('they say …')",
            format!("Plain-style hearsay contraction of {mode_desc} + 한다 ('people say …')."),
        ),
        "고" | "구" => (
            "indirect quote / emphatic restatement",
            if is_imp {
                "Quotes a command ('told someone to…') or copular statement (이다/아니다: 'that it is/isn't…'). At the end of a sentence in casual speech, emphasizes or repeats a claim/denial (아니라고 'I said it's not…!').".to_owned()
            } else {
                "Quotes a statement ('that…'). At the end of a sentence in casual speech, emphasizes or repeats a claim to insist on it ('I'm telling you…!').".to_owned()
            },
        ),
        "면" => (
            "if it is said / supposed that",
            format!("Hypothetical conditional built on {mode_desc} ('if … were the case')."),
        ),
        "는" | "ㄴ" => (
            "quoted modifier ('the fact that…')",
            format!("Modifies a following noun with {mode_desc} ('the news/fact that …')."),
        ),
        "니" | "니까" => (
            "hearing / since they say …",
            format!(
                "Reacts to or gives a reason from {mode_desc} ('to hear that …!', 'since they say …')."
            ),
        ),
        "며" | "면서" => (
            "saying that … / I heard …",
            format!(
                "Quotes {mode_desc} while doing another action, or asks for confirmation ('I heard …, right?')."
            ),
        ),
        "ㄴ다" => (
            "hearsay / affectionate plain ending",
            format!(
                "Plain-style contraction of {mode_desc} + 한다 ('they say …'; also used gently to younger listeners)."
            ),
        ),
        "ㅂ니다" => (
            "formal hearsay / polite info",
            format!(
                "Formal polite contraction of {mode_desc} + 합니다 ('they say …', or polite sharing of a fact)."
            ),
        ),
        "ㅂ니까" => (
            "formal hearsay question",
            format!("Formal question built on {mode_desc} ('do they say …?')."),
        ),
        "네" | "나" => (
            "soft hearsay / rhetorical quote",
            format!(
                "Familiar/colloquial contraction of {mode_desc} + 하네/하나 ('they say …', 'could it be that …?')."
            ),
        ),
        "느니" => (
            "saying this and that",
            format!("Lists quoted claims from {mode_desc} ('saying … and …')."),
        ),
        "더라" | "더라고" | "더니" => (
            "recalled hearsay ('I heard …')",
            format!("Combines {mode_desc} with retrospective -더라/-더니 ('I heard them say …')."),
        ),
        "는데" => (
            "they say … (background/contrast)",
            format!("Combines {mode_desc} with -는데 ('they say …, and/but …')."),
        ),
        "던데" => (
            "recalled hearsay (background)",
            format!("Combines {mode_desc} with -던데 ('I heard them say …, and/but …')."),
        ),
        "잖아" => (
            "they say …, you know",
            format!("Combines {mode_desc} with -잖아 ('you know they say …!')."),
        ),
        "거든" => (
            "because they say … (you see)",
            format!("Combines {mode_desc} with -거든 ('because they say …, you see')."),
        ),
        "지" | "죠" => (
            "right? (confirming hearsay)",
            format!("Confirms {mode_desc} ('they say …, right?')."),
        ),
        "만" | "마는" => (
            "though it is said that …",
            format!("Concessive built on {mode_desc} ('although … is true, …')."),
        ),
        "ㅁ" => (
            "colloquial quoted exclamation",
            format!(
                "Spoken contraction of {mode_desc} + 함 ('why do they say …!', 'what a claim!')."
            ),
        ),
        "ㅂ시고" => (
            "claiming to … (sarcastic)",
            format!("Sarcastic connective built on {mode_desc} ('under the pretext of …')."),
        ),
        "손" => (
            "even supposing (imperative)",
            "Concessive variant introducing an extreme supposition ('even if …').".to_owned(),
        ),
        "오" => (
            "formal/older quoted statement",
            format!("Older polite-familiar (하오체) hearsay form of {mode_desc}."),
        ),
        _ => return None,
    };

    Some(("Quotation", gloss, format!("{detail}{polite_suffix}")))
}

fn retrospective_note(label: &str) -> Option<(&'static str, &'static str, String)> {
    let (core, polite) = match label.strip_suffix('요') {
        Some(c) if !c.is_empty() && c != "-" => (c, true),
        _ => (label, false),
    };
    let polite_suffix = if polite {
        " Ends with -요 for polite speech."
    } else {
        ""
    };

    // Map colloquial -드- spellings onto -더-.
    let normalized = if let Some(rest) = core.strip_prefix("-드") {
        format!("-더{rest}")
    } else {
        core.to_owned()
    };
    let nonstandard_note = if core.starts_with("-드") {
        " (Colloquial spelling of -더-.)"
    } else {
        ""
    };

    let (cat, gloss, detail) = match normalized.as_str() {
        "-더라" => (
            "Retrospective",
            "recalled observation",
            "Reports something the speaker personally saw, heard, or felt in the past ('I noticed that …').",
        ),
        "-더니" => (
            "Retrospective",
            "did X and then (observed)",
            "Connects a past observation to its direct result or contrast ('I saw X happen, and then Y').",
        ),
        "-더라도" => (
            "Connective",
            "even if",
            "Strong hypothetical concessive ('even if … were to happen').",
        ),
        "-더라고" => (
            "Retrospective",
            "I saw/found that …",
            "Spoken form of -더라 sharing a personal past observation ('you know, it turned out …').",
        ),
        "-더래" => (
            "Retrospective",
            "they said they noticed …",
            "Hearsay contraction of -더라고 해 ('they said they found that …').",
        ),
        "-더라면" => (
            "Connective",
            "if only … had",
            "Counterfactual conditional recalling an unrealized past ('if … had happened, then …').",
        ),
        "-더군" | "-더구나" | "-더구먼" | "-더구만" | "-더구려" => (
            "Retrospective",
            "recalled exclamation",
            "Expresses vivid realization about something directly experienced in the past ('oh, it really was …!').",
        ),
        "-더냐" => (
            "Retrospective",
            "was it …? (recalled)",
            "Plain/literary question asking about what the listener witnessed ('did you find that …?').",
        ),
        "-더니만" | "-더니마는" => (
            "Retrospective",
            "and then (observed)",
            "Emphatic spoken form of -더니 ('it was doing X, and sure enough Y happened').",
        ),
        "-더니라" | "-더이다" | "-더이까" | "-더니이다" => (
            "Retrospective",
            "archaic recalled statement/question",
            "Literary or archaic retrospective ending recounting a witnessed fact.",
        ),
        "-던" => (
            "Modifier",
            "recalled / incomplete past modifier",
            "Modifies a noun with a recalled, habitual, or unfinished past action (먹던 빵 'the bread I was eating').",
        ),
        "-던데" | "-던데도" => (
            "Retrospective",
            "I noticed … (background/contrast)",
            "Recalls a past observation as background or contrast ('I saw it was …, and/but …'; -던데도 adds 'even though').",
        ),
        "-던가" => (
            "Retrospective",
            "was it …? (recalling)",
            "Asks the listener or oneself to recall a past fact ('was it …?', 'I wonder what it was').",
        ),
        "-던걸" => (
            "Retrospective",
            "I noticed … (mild surprise)",
            "Recalls a past impression with gentle surprise or mild contradiction ('actually it was …').",
        ),
        "-던지" => (
            "Retrospective",
            "how/whether … (degree/recall)",
            "Expresses strong degree ('so … that …') or embeds a recalled indirect question.",
        ),
        "-던고" => (
            "Retrospective",
            "literary recalled question",
            "Literary reflective question about a past state ('how could it have been …?').",
        ),
        "-던바" => (
            "Retrospective",
            "as previously observed (formal)",
            "Formal written connective referencing a prior state ('as had been the case …').",
        ),
        "-던들" => (
            "Connective",
            "if only … had (literary)",
            "Literary counterfactual conditional ('had … been the case, …').",
        ),
        "-데" => (
            "Retrospective",
            "I saw/found that … (spoken)",
            "Spoken retrospective ending reporting a firsthand past observation (polite: -데요).",
        ),
        _ => return None,
    };

    Some((
        cat,
        gloss,
        format!("{detail}{nonstandard_note}{polite_suffix}"),
    ))
}

fn formal_humble_note(label: &str) -> Option<(&'static str, &'static str, String)> {
    let (cat, gloss, detail) = match label {
        "-습디다" | "-ㅂ디다" | "-읍디다" | "-(으)옵디다" => (
            "Formal",
            "formal recalled statement",
            "Deferential formal retrospective ending reporting a witnessed past fact ('I observed that …'; -읍디다 is the pre-1988 spelling of -습디다).",
        ),
        "-습디까" | "-ㅂ디까" | "-읍디까" | "-(으)옵디까" => (
            "Formal",
            "formal recalled question",
            "Deferential formal retrospective question ('did you observe that …?'; -읍디까 is the pre-1988 spelling of -습디까).",
        ),
        "-습죠" | "-습지요" | "-ㅂ죠" | "-ㅂ지요" | "-읍죠" | "-읍지요" => (
            "Formal",
            "deferential agreement/offer",
            "Polite deferential form of -지요 ('certainly', 'of course, let me …'; -읍죠/-읍지요 are the pre-1988 spellings).",
        ),
        "-습네" | "-ㅂ네" | "-읍네" | "-습딘다" | "-ㅂ딘다" | "-읍딘다" | "-습늰다" | "-ㅂ늰다"
        | "-읍늰다" => (
            "Formal",
            "older/regional formal statement",
            "Traditional or dialectal formal declarative ending.",
        ),
        "-소" | "-(으)오" => (
            "Ending",
            "semi-formal 하오체",
            "Traditional semi-formal ending (하오체) used for statements, questions, or commands.",
        ),
        "-소이다" | "-소다" | "-쇠다" | "-소이까" | "-(으)오이다" | "-(으)외다" | "-(으)오이까"
        | "-(으)오니까" | "-(으)오리이까" | "-(으)오리이다" => (
            "Ending",
            "archaic polite 하오체",
            "Archaic or literary respectful ending (하오체/하소서체) used in historical prose.",
        ),
        "-옵니다" | "-옵니까" | "-옵-" | "-(으)옵-" | "-사옵-" | "-사오-" | "-자옵-" | "-자오-"
        | "-삽-" | "-잡-" | "-사옵디다" | "-사옵디까" | "-사오리까" | "-사오리다"
        | "-사오리이까" | "-사오리이다" | "-사오이다" | "-사와" | "-사외다" => (
            "Humble",
            "archaic humble honorific",
            "Classical/archaic humble marker (-옵-/-사옵-/-자옵-) elevating the listener in historical or ceremonial Korean.",
        ),
        _ => return None,
    };
    Some((cat, gloss, detail.to_owned()))
}

fn family_note(label: &str) -> Option<(&'static str, &'static str, String)> {
    // -(으)려- / -(으)련/렴/렵/렷- intention family
    if let Some(rest) = label.strip_prefix("-(으)") {
        match rest {
            "련" => {
                return Some((
                    "Connective",
                    "intending to (short)",
                    "Shortened literary/colloquial form of -(으)려는 or -(으)련만.".to_owned(),
                ));
            }
            "련만" | "련마는" => {
                return Some((
                    "Connective",
                    "would be … yet (regretful)",
                    "Literary contrast ('it would/should be X, yet in reality Y').".to_owned(),
                ));
            }
            "렴" => {
                return Some((
                    "Ending",
                    "gentle permission/suggestion",
                    "Warm command or permission from an older speaker to a younger one ('go ahead and …').".to_owned(),
                ));
            }
            "렵니다" | "렵니까" => {
                return Some((
                    "Formal",
                    "formal intention ('I intend to')",
                    "Formal polite expression of speaker's intention ('I plan to …' / 'do you intend to …?').".to_owned(),
                ));
            }
            "렷다" => {
                return Some((
                    "Ending",
                    "surely will (archaic)",
                    "Archaic emphatic conjecture ('surely it will …').".to_owned(),
                ));
            }
            _ => {}
        }
    }
    if let Some(rest) = label.strip_prefix("-(으)려") {
        let (cat, gloss, detail) = match rest {
            "" => (
                "Connective",
                "intending to (short -려고)",
                "Shortened form of -(으)려고 expressing intention ('in order to / intending to').",
            ),
            "고" => (
                "Connective",
                "in order to / intending to",
                "Expresses the subject's intention or plan ('in order to', 'trying to').",
            ),
            "면" => (
                "Connective",
                "if intending to",
                "Conditional intention ('if you want/intend to …', from -(으)려고 하면).",
            ),
            "나" => (
                "Ending",
                "I wonder if it will …",
                "Soft speculation about what might happen ('I wonder if it will …').",
            ),
            "니" | "니와" => (
                "Connective",
                "expecting / supposing that …",
                "Assumes or anticipates a situation ('assuming that …', 'probably …').",
            ),
            "ㅁ" | "무나" | "마" => (
                "Ending",
                "gentle permission/suggestion",
                "Warm command or permission from an older speaker to a younger one ('go ahead and …').",
            ),
            "ㄴ" => (
                "Connective",
                "intending to (short)",
                "Shortened literary/colloquial form of -(으)려는 or -(으)련만.",
            ),
            "거든" | "든" => (
                "Connective",
                "if intending to (condition)",
                "Conditional intention ('if you plan to …, then …').",
            ),
            "ㄴ만" | "ㄴ마는" => (
                "Connective",
                "would be … yet (regretful)",
                "Literary contrast ('it would/should be X, yet in reality Y').",
            ),
            "ㅂ니다" | "ㅂ니까" => (
                "Formal",
                "formal intention ('I intend to')",
                "Formal polite expression of speaker's intention ('I plan to …' / 'do you intend to …?').",
            ),
            "ㅅ다" => (
                "Ending",
                "surely will (archaic)",
                "Archaic emphatic conjecture ('surely it will …').",
            ),
            _ => return None,
        };
        return Some((cat, gloss, detail.to_owned()));
    }

    // -(으)리- literary future / conjecture family
    if let Some(rest) = label.strip_prefix("-(으)리") {
        let (cat, gloss, detail) = match rest {
            "" | "다" | "라" | "로다" | "오" => (
                "Literary",
                "will / shall (literary)",
                "Literary future, strong will, or conjecture ('will surely …', 'shall …').",
            ),
            "까" => (
                "Literary",
                "could it …? (literary question)",
                "Literary rhetorical or polite question ('would/could it …?').",
            ),
            "니" | "니라" => (
                "Literary",
                "will … (declarative/connective)",
                "Literary statement or connective predicting what will follow.",
            ),
            "만큼" | "만치" => (
                "Connective",
                "to the extent that (literary)",
                "Expresses a strong degree or extent ('so much that one could …').",
            ),
            _ => return None,
        };
        return Some((cat, gloss, detail.to_owned()));
    }

    // -(으)ㄹ prospective / future family
    if let Some(rest) = label.strip_prefix("-(으)ㄹ") {
        if matches!(
            rest,
            " 거야"
                | " 거예요"
                | " 것이다"
                | " 것입니다"
                | " 거다"
                | " 겁니다"
                | "거야"
                | "거예요"
                | "것이다"
                | "것입니다"
                | "거다"
                | "겁니다"
        ) {
            return Some((
                "Future",
                "will / probably (-(으)ㄹ 것이다)",
                "Standard future or strong presumption pattern ('will …', 'is probably …'). 거야 (informal), 거예요 (polite), 겁니다/것입니다 (formal).".to_owned(),
            ));
        }
        let (core, polite) = match rest.strip_suffix('요') {
            Some(c) if !c.is_empty() => (c, true),
            _ => (rest, false),
        };
        let polite_suffix = if polite {
            " Ends with -요 for polite speech."
        } else {
            ""
        };
        let (cat, gloss, detail) = match core {
            " 텐데" | "텐데" => (
                "Connective",
                "would probably …, so/but",
                "Expresses a strong supposition or expectation as background/contrast ('I suppose it will/would …, so/but …').",
            ),
            " 테니" | " 테니까" | "테니" | "테니까" => (
                "Connective",
                "since I will / since it probably will",
                "States speaker's intention or strong presumption as the reason for the next clause ('I'll do X, so Y' / 'since it will probably …').",
            ),
            "테면" => (
                "Connective",
                "if intending to / if one can",
                "Conditional on intention ('if you intend/want to …', from -(으)ㄹ 터이면).",
            ),
            "테다" | "테야" | "테죠" | "테지" => (
                "Future",
                "will / surely (-(으)ㄹ 터이다)",
                "Expresses strong determination or presumption ('I will …', 'it must/will surely …').",
            ),
            "까" => (
                "Ending",
                "shall we? / I wonder if",
                "Asks for the listener's opinion/suggestion ('shall we …?') or expresses wondering ('I wonder if …?').",
            ),
            "게" | "께" => (
                "Ending",
                "I'll … (promise/intention)",
                "States the speaker's spontaneous promise or intention to the listener ('I'll do …'). -께 is a common nonstandard spelling.",
            ),
            "래" => (
                "Ending",
                "want to / will you?",
                "Casual expression of speaker's desire ('I want to …') or asking the listener's preference ('do you want to …?').",
            ),
            "려고" => (
                "Connective",
                "intending to (nonstandard -려고)",
                "Colloquial/nonstandard spelling of -(으)려고 ('in order to / intending to').",
            ),
            "수록" | "싸록" => (
                "Connective",
                "the more … the more",
                "Shows proportional increase ('the more X, the more Y'). -싸록 is an older/dialectal variant.",
            ),
            "지" | "지는" | "지를" | "지가" => (
                "Connective",
                "whether / might",
                "Embeds an uncertain or future indirect question ('whether … will …'), optionally followed by a topic/object/subject particle.",
            ),
            "지라도" => (
                "Connective",
                "even if (hypothetical)",
                "Strong concessive ('even if … were to happen').",
            ),
            "지도" => (
                "Connective",
                "might (-(으)ㄹ지도 모르다)",
                "Expresses possibility ('might / maybe', usually paired with 모르다).",
            ),
            "는지" | "런지" => (
                "Connective",
                "whether / I wonder if",
                "Expresses uncertainty or speculation ('I wonder whether …'). -런지 is a colloquial spelling of -는지.",
            ),
            "걸" => (
                "Ending",
                "should have / probably",
                "With past -았/었-: regret ('I should have …'). With present: soft conjecture ('it's probably …').",
            ),
            "라" | "라고" => (
                "Connective",
                "lest / might (warning)",
                "Warns of an unwanted possibility ('watch out, it might …' / 'lest …').",
            ),
            "라치면" | "작시면" => (
                "Connective",
                "whenever trying to",
                "Shows what repeatedly happens whenever one tries to do X ('whenever one is about to …').",
            ),
            "망정" | "지언정" => (
                "Connective",
                "even though / rather than",
                "Strong concessive ('even if I have to endure X, I won't do Y').",
            ),
            "뿐더러" => (
                "Connective",
                "not only … but also",
                "Adds another quality or fact on top of the first ('not only …, moreover …').",
            ),
            "밖에" => (
                "Connective",
                "nothing left but",
                "Used with 없다 ('have no choice but to …', 'cannot help but …').",
            ),
            "세라" => (
                "Connective",
                "for fear that (literary)",
                "Literary connective showing anxious caution ('for fear that … might happen').",
            ),
            "진대" | "진대는" | "진댄" => (
                "Connective",
                "if indeed (literary)",
                "Formal/literary conditional ('if it be the case that …').",
            ),
            "진저" | "지어다" => (
                "Ending",
                "archaic wish / decree",
                "Archaic/solemn ending ('may it be so!', 'let it be …!').",
            ),
            "지니" | "지니라" | "지나" | "지며" | "지라" | "지로다" => (
                "Literary",
                "will / since it will (literary)",
                "Literary connective or statement expressing inevitability, reason, or solemn emphasis.",
            ),
            "세" | "새" => (
                "Ending",
                "familiar/literary conjecture",
                "Familiar or archaic ending expressing mild realization or gentle intention.",
            ),
            "소냐" | "쏘냐" | "손가" | "쏜가" => (
                "Literary",
                "how could …?! (rhetorical)",
                "Strong literary rhetorical question implying 'certainly not!' ('how could it possibly …?').",
            ),
            "꼬" | "런고" | "런가" => (
                "Literary",
                "I wonder … (literary)",
                "Literary or dialectal wondering question ('what will become of …?').",
            ),
            "거나" | "깝쇼" | "시" | "러니" | "러라" | "레" | "레라" | "사" | "데라니" | "시고"
            | "이만큼" | "세말이지" => (
                "Literary",
                "prospective literary/older ending",
                "Archaic, literary, or colloquial prospective ending built on -(으)ㄹ.",
            ),
            " 거야" | " 거예요" | " 것이다" | " 것입니다" | " 거다" | " 겁니다" => {
                (
                    "Future",
                    "will / probably (-(으)ㄹ 것이다)",
                    "Standard future or strong presumption pattern ('will …', 'is probably …'). 거야 (informal), 거예요 (polite), 겁니다/것입니다 (formal).",
                )
            }
            "락 말락" => (
                "Expression",
                "on the verge of / barely",
                "Describes hovering right on the edge of doing something ('almost … but not quite', 'barely').",
            ),
            _ => return None,
        };
        return Some((cat, gloss, format!("{detail}{polite_suffix}")));
    }

    // Literary -노- / -누- families
    if let Some(rest) = label.strip_prefix("-노") {
        let (gloss, detail) = match rest {
            "라" => (
                "literary self-declaration",
                "Literary first-person statement declaring the speaker's state or resolve ('I hereby …').",
            ),
            "라면" => (
                "if one keeps doing",
                "Connective ('if you keep doing X, eventually Y happens').",
            ),
            "라고" => (
                "claiming to / busy doing",
                "Quotes a claim or shows effort ('saying that I am …').",
            ),
            "라니" | "라니까" | "니" => (
                "while/since doing (literary)",
                "Literary connective showing a discovery or consequence while doing X.",
            ),
            _ => return None,
        };
        return Some(("Literary", gloss, detail.to_owned()));
    }
    if matches!(label, "-누나" | "-누먼" | "-누만") {
        return Some((
            "Ending",
            "literary exclamation",
            "Literary/poetic variant of -는구나 / -는구먼 expressing vivid realization.".to_owned(),
        ));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_deinflector_rule_label_has_a_specific_explanation() {
        let labels = ko::all_rule_labels();
        assert!(
            labels.len() > 500,
            "expected full rule set, got {}",
            labels.len()
        );
        let missing: Vec<_> = labels
            .iter()
            .filter(|&&l| explain_label(l).short_gloss == "inflectional ending")
            .copied()
            .collect();
        assert!(
            missing.is_empty(),
            "{} trace labels fell back to generic explanation: {missing:?}",
            missing.len()
        );
    }

    #[test]
    fn explains_common_conjugations_in_forward_order() {
        let e = explain("먹었어요", "먹다", &["-아/어요", "-았/었-"]);
        assert_eq!(
            e.notes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(),
            ["-았/었-", "-아/어요"]
        );
        assert_eq!(e.notes[0].nikl_level, Some(1));
        assert_eq!(e.notes[1].nikl_level, Some(1));
        assert_eq!(e.steps.first().map(|s| s.from.as_str()), Some("먹다"));
        assert_eq!(e.steps.last().map(|s| s.to.as_str()), Some("먹었어요"));

        let b = explain("추워요", "춥다", &["-아/어요", "ㅂ irregular"]);
        assert_eq!(
            b.notes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(),
            ["ㅂ irregular", "-아/어요"]
        );
        assert!(b.steps.iter().any(|s| s.label == "ㅂ irregular"));
        assert_eq!(b.steps.last().map(|s| s.to.as_str()), Some("추워요"));

        let h = explain(
            "공부하셨겠습니다",
            "공부하다",
            &["-습니다", "-겠-", "-았/었-", "-(으)시-"],
        );
        assert_eq!(
            h.notes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(),
            ["-(으)시-", "-았/었-", "-겠-", "-습니다"]
        );
        assert_eq!(h.steps.first().map(|s| s.from.as_str()), Some("공부하다"));
        assert_eq!(
            h.steps.last().map(|s| s.to.as_str()),
            Some("공부하셨겠습니다")
        );

        let p = explain("난", "나", &["-는 (contracted)"]);
        assert_eq!(p.steps.len(), 1);
        assert_eq!(p.steps[0].from, "나");
        assert_eq!(p.steps[0].to, "난");
        assert_eq!(p.notes[0].dict_queries, ["는", "은"]);

        let ani_rago = explain("아니라고", "아니다", &["-(으)라고"]);
        assert_eq!(
            ani_rago.steps.first().map(|s| s.from.as_str()),
            Some("아니다")
        );
        assert_eq!(
            ani_rago.steps.last().map(|s| s.to.as_str()),
            Some("아니라고")
        );
        assert!(ani_rago.notes[0].explanation.contains("아니라고"));

        let ani_goyo = explain("아니고요", "아니다", &["-고요"]);
        assert_eq!(
            ani_goyo.steps.first().map(|s| s.from.as_str()),
            Some("아니다")
        );
        assert_eq!(
            ani_goyo.steps.last().map(|s| s.to.as_str()),
            Some("아니고요")
        );
        assert!(ani_goyo.notes[0].explanation.contains("아니고요"));

        let eup = explain("했읍니다", "하다", &["-읍니다", "-았/었-"]);
        assert_eq!(
            eup.notes
                .iter()
                .map(|n| n.label.as_str())
                .collect::<Vec<_>>(),
            ["-았/었-", "-읍니다"]
        );
        assert_eq!(eup.notes[1].nikl_level, Some(1));
        assert_eq!(eup.notes[1].dict_queries, ["-읍니다", "-습니다", "-ㅂ니다"]);
        assert_eq!(eup.steps.first().map(|s| s.from.as_str()), Some("하다"));
        assert_eq!(eup.steps.last().map(|s| s.to.as_str()), Some("했읍니다"));

        let ha_c = explain("가능케", "가능하다", &["-게 (하 contraction)"]);
        assert_eq!(
            ha_c.steps.first().map(|s| s.from.as_str()),
            Some("가능하다")
        );
        assert_eq!(ha_c.steps.last().map(|s| s.to.as_str()), Some("가능케"));
        assert_eq!(ha_c.notes[0].dict_queries, ["-게"]);

        let b_eup = explain("고마웁니다", "고맙다", &["-ㅂ니다", "ㅂ irregular"]);
        assert_eq!(b_eup.steps.first().map(|s| s.from.as_str()), Some("고맙다"));
        assert_eq!(
            b_eup.steps.last().map(|s| s.to.as_str()),
            Some("고마웁니다")
        );

        let nom = explain("했음을", "하다", &["-(으)ㅁ을", "-으-", "-았/었-"]);
        assert_eq!(nom.steps.first().map(|s| s.from.as_str()), Some("하다"));
        assert_eq!(nom.steps.last().map(|s| s.to.as_str()), Some("했음을"));
    }

    #[test]
    fn dict_queries_prefer_hyphenated_endings() {
        assert_eq!(dict_queries_for_label("-(으)면"), ["-으면", "-면"]);
        assert_eq!(
            dict_queries_for_label("-았/었-"),
            ["-었-", "-았-", "-였-", "-었", "-았"]
        );
        assert_eq!(
            dict_queries_for_label("-아/어요"),
            ["-어요", "-아요", "-어", "-아"]
        );
        assert!(dict_queries_for_label("ㅂ irregular").is_empty());
    }

    #[test]
    fn nikl_levels_match_curriculum_tsv() {
        assert_eq!(nikl_level_for_label("-았/었-"), Some(1));
        assert_eq!(nikl_level_for_label("-(으)시-"), Some(1));
        assert_eq!(nikl_level_for_label("-(으)면"), Some(2));
        assert_eq!(nikl_level_for_label("-잖-"), Some(3));
        assert_eq!(nikl_level_for_label("-더라도"), Some(4));
        assert_eq!(nikl_level_for_label("-의 (contracted)"), Some(1));
        assert_eq!(nikl_level_for_label("-가 (contracted)"), Some(1));
        assert_eq!(nikl_level_for_label("-에게 (contracted)"), Some(1));
    }

    #[test]
    fn explains_pronoun_contractions() {
        assert_eq!(
            contraction_trace("내 기분", 1, "나"),
            Some("-의 (contracted)")
        );
        assert_eq!(
            contraction_trace("내가 했다", 1, "나"),
            Some("-가 (contracted)")
        );
        assert_eq!(
            contraction_trace("내 가방", 1, "나"),
            Some("-의 (contracted)")
        );
        assert_eq!(
            contraction_trace("내게 줘", 1, "나"),
            Some("-에게 (contracted)")
        );
        assert_eq!(
            contraction_trace("네 기분", 1, "너"),
            Some("-의 (contracted)")
        );
        assert_eq!(
            contraction_trace("제가 했다", 1, "저"),
            Some("-가 (contracted)")
        );
        assert_eq!(
            contraction_trace("누가 왔어", 1, "누구"),
            Some("-가 (contracted)")
        );
        assert_eq!(
            contraction_trace("그게 좋아", 2, "그것"),
            Some("-이 (contracted)")
        );
        assert_eq!(contraction_trace("한 달 내", 1, "한"), None);

        let e = explain("내", "나", &["-의 (contracted)"]);
        assert_eq!(e.steps.len(), 1);
        assert_eq!(
            (e.steps[0].from.as_str(), e.steps[0].to.as_str()),
            ("나", "내")
        );
        assert_eq!(e.notes[0].category, "Particle");
        assert_eq!(e.notes[0].nikl_level, Some(1));
        assert_eq!(e.notes[0].dict_queries, ["의"]);

        let g = explain("내", "나", &["-가 (contracted)"]);
        assert_eq!(g.steps.len(), 1);
        assert_eq!(g.notes[0].nikl_level, Some(1));
        assert_eq!(g.notes[0].dict_queries, ["가", "이"]);

        let d = explain("내", "나", &["-에게 (contracted)"]);
        assert_eq!(d.steps.len(), 1);
        assert_eq!(d.notes[0].nikl_level, Some(1));
        assert_eq!(d.notes[0].dict_queries, ["에게"]);
    }
}

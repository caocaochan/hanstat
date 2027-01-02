//! What the reader knows, for desktop and Android alike: each word's status
//! (from Anki, or "listed": a level, a word list, a + mark or a book read),
//! the characters those words teach, the user's names, and how an Anki
//! field's text turns into words.
//!
//! Both apps build a [`Knowledge`] from their own sources (the desktop reads
//! the Anki collection, Android asks AnkiDroid) and then ask it the same
//! questions with the same rules.

use crate::chars;
use crate::script::{TABLES, fold_t2s};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// A word's status, worst to best: [`Status::is_known`] from `Listed` up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub enum Status {
    /// Not in any selected note.
    #[default]
    NotInAnki,
    New,
    Learning,
    /// Not young/mature in Anki, but in a ticked level (HSK, TOCFL, TOPIK,
    /// JLPT), a word list, marked with +, or taken from a book read. Counts
    /// as known.
    Listed,
    Young,
    Mature,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NotInAnki => "Not in Anki",
            Status::New => "New",
            Status::Learning => "Learning",
            Status::Listed => "Word list",
            Status::Young => "Young",
            Status::Mature => "Mature",
        }
    }

    /// Young or mature (what Anki considers successfully reviewed), or listed.
    pub fn is_known(self) -> bool {
        self >= Status::Listed
    }
}

/// Traditional → Simplified, character by character, when `on`: how
/// [`Knowledge`] and [`Names`] key their words.
pub fn fold(s: &str, on: bool) -> String {
    if on { fold_t2s(s) } else { s.to_owned() }
}

/// [`fold`] for one character.
pub fn fold_char(c: char, on: bool) -> char {
    if on {
        TABLES.t2s.get(&c).copied().unwrap_or(c)
    } else {
        c
    }
}

/// Whether [`fold`] would change `s`: most words need no new string.
fn folds(s: &str, on: bool) -> bool {
    on && s.chars().any(|c| TABLES.t2s.contains_key(&c))
}

/// What [`Knowledge::add_listed`] added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListedAdded {
    /// Distinct words given (after folding).
    pub words: u64,
    /// Of those, words that were not known before.
    pub new_words: u64,
    /// Characters known only through those words.
    pub new_chars: u64,
}

/// Every word's and character's status. Words are keyed folded to
/// Simplified when [`Knowledge::fold`] is on (Chinese "match across
/// scripts"); a character takes the best status of the words holding it.
#[derive(Clone, Debug, Default)]
pub struct Knowledge {
    pub words: HashMap<String, Status>,
    pub chars: HashMap<char, Status>,
    pub fold: bool,
}

impl Knowledge {
    /// Nothing known yet.
    pub fn new(fold: bool) -> Self {
        Knowledge {
            words: HashMap::new(),
            chars: HashMap::new(),
            fold,
        }
    }

    /// `word` at `status` (an Anki card's), keeping a better status it has.
    /// Its characters take the status too, where it is better.
    pub fn add(&mut self, word: &str, status: Status) {
        let key = fold(word.trim(), self.fold);
        if key.is_empty() {
            return;
        }
        for c in key.chars() {
            let e = self.chars.entry(c).or_default();
            *e = (*e).max(status);
        }
        let e = self.words.entry(key).or_default();
        *e = (*e).max(status);
    }

    /// Mark `words` known as [`Status::Listed`], keeping a better (young or
    /// mature) Anki status. Their characters become known too.
    pub fn add_listed<'a>(&mut self, words: impl IntoIterator<Item = &'a str>) -> ListedAdded {
        let mut seen: HashSet<String> = HashSet::new();
        let mut added = ListedAdded::default();
        for w in words {
            let key = fold(w.trim(), self.fold);
            if key.is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            for c in key.chars() {
                let e = self.chars.entry(c).or_default();
                if !e.is_known() {
                    added.new_chars += 1;
                    *e = Status::Listed;
                }
            }
            let e = self.words.entry(key).or_default();
            if !e.is_known() {
                added.new_words += 1;
                *e = Status::Listed;
            }
        }
        added.words = seen.len() as u64;
        added
    }

    pub fn word(&self, w: &str) -> Status {
        let hit = if folds(w, self.fold) {
            self.words.get(&fold_t2s(w))
        } else {
            self.words.get(w)
        };
        hit.copied().unwrap_or_default()
    }

    /// [`Knowledge::word`] for a Korean word as written in running text
    /// (`학교에서`, `먹었다`, `사람들이`, `학생이었다`), not a dictionary form.
    ///
    /// Used when Kiwi is not available (such as the E-Ink build) or for books
    /// analyzed without Kiwi; a Kiwi lemma must use [`Self::word`], because
    /// stripping particles or endings off a lemma (`고양이`, `가게`) can hit
    /// an unrelated word.
    pub fn word_form(&self, w: &str) -> Status {
        self.word_form_matching(w, true)
    }

    /// Like [`Self::word_form`], respecting `match_word_forms`: when `false`,
    /// inflected verbs and adjectives are judged on their own surface form
    /// (`먹었다` does not match `먹다`), while noun particles, plural `-들`,
    /// and copula forms (`학교에`, `사람들이`, `학생이었다`) still resolve to
    /// their noun, matching Kiwi's `highlight_korean_morphemes`.
    pub fn word_form_matching(&self, w: &str, match_word_forms: bool) -> Status {
        if self.words.is_empty() || w.is_empty() {
            return Status::NotInAnki;
        }
        let exact = self.word(w);
        if exact != Status::NotInAnki {
            return exact;
        }
        // A dictionary verb/adjective headword already in the curriculum (e.g.
        // 가지다, 배우다, 사라지다) is its own lemma, never an inflected form of
        // a shorter word (가다 + -아/어지다, 배우 + 다).
        if w.ends_with('다')
            && crate::vocab::word_level(crate::vocab::Curriculum::Korean, w).is_some()
        {
            return Status::NotInAnki;
        }

        let mut best = Status::NotInAnki;
        let check = |best: &mut Status, candidate: &str| {
            let st = self.word(candidate);
            if st > *best {
                *best = st;
            }
        };

        // 1. Plural -들 on bare noun (사람들 → 사람).
        if let Some(base) = strip_korean_plural(w) {
            check(&mut best, base);
        }

        // 2. Noun particles (with batchim guards) and plural -들 before them
        //    (학교에 → 학교, 사람들이 → 사람들 / 사람, 학교에서요 → 학교).
        for stem in korean_particle_stems(w) {
            check(&mut best, stem);
            if let Some(base) = strip_korean_plural(stem) {
                check(&mut best, base);
            }
            if best == Status::Mature {
                return best;
            }
        }

        // 3. Polite -요, dropped-이 copula -다, or literary vocative -여 on
        //    multi-syllable nouns (친구요 → 친구, 친구다 → 친구, 어머니여 → 어머니),
        //    skipping dictionary headwords like 배우다 / 가지다 / 가요 so verbs
        //    and Sino-Korean nouns don't match shorter stems.
        if crate::vocab::word_level(crate::vocab::Curriculum::Korean, w).is_none() {
            if let Some(stem) = w
                .strip_suffix('요')
                .filter(|s| crate::hangul::syllables(s) >= 2)
            {
                check(&mut best, stem);
                if let Some(base) = strip_korean_plural(stem) {
                    check(&mut best, base);
                }
            }
            if let Some(stem) = w.strip_suffix('다').filter(|s| {
                crate::hangul::syllables(s) >= 2
                    && s.chars().last().and_then(final_consonant) == Some(0)
            }) {
                check(&mut best, stem);
                if let Some(base) = strip_korean_plural(stem) {
                    check(&mut best, base);
                }
            }
            if let Some(stem) = w.strip_suffix('여').filter(|s| {
                crate::hangul::syllables(s) >= 2
                    && s.chars().last().and_then(final_consonant) == Some(0)
            }) {
                check(&mut best, stem);
                if let Some(base) = strip_korean_plural(stem) {
                    check(&mut best, base);
                }
            }
        }

        // 4. Unambiguous pronoun contractions (난 → 나, 우린 → 우리, 그걸 → 그것/그거).
        for &(surface, targets) in &KOREAN_PRONOUN_CONTRACTIONS {
            if w == surface {
                for &target in targets {
                    check(&mut best, target);
                }
                break;
            }
        }
        if best == Status::Mature {
            return best;
        }

        // 5. Korean predicate deinflection (먹었다 → 먹다, 추워서 → 춥다),
        //    conjugated copula forms (학생이었다 → 학생, 친구였다 → 친구), and
        //    3+ syllable contracted nouns (이야긴 → 이야기, 어머닌 → 어머니).
        if w.chars().all(crate::hangul::is_syllable) {
            let not_curated =
                crate::vocab::word_level(crate::vocab::Curriculum::Korean, w).is_none();
            for cand in crate::ko::deinflect(w) {
                if cand.kind != crate::ko::CandidateKind::Normal {
                    continue;
                }
                if match_word_forms
                    && cand.cls & (crate::ko::class::V | crate::ko::class::A | crate::ko::class::I)
                        != 0
                {
                    check(&mut best, &cand.text);
                }
                if not_curated && cand.cls & crate::ko::class::N != 0 {
                    check(&mut best, &cand.text);
                }
                if not_curated
                    && cand.cls & crate::ko::class::I != 0
                    && let Some(stem) = korean_copula_noun(w, &cand.text)
                {
                    check(&mut best, stem);
                    if let Some(base) = strip_korean_plural(stem) {
                        check(&mut best, base);
                    }
                }
                if best == Status::Mature {
                    return best;
                }
            }
        }

        best
    }

    pub fn char(&self, c: char) -> Status {
        self.chars
            .get(&fold_char(c, self.fold))
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Batchim {
    Any,
    /// Preceding Hangul syllable must have a final consonant (batchim).
    Consonant,
    /// Preceding Hangul syllable must have a final consonant other than ㄹ (`으로`).
    ConsonantNoL,
    /// Preceding Hangul syllable must end in a vowel (no batchim).
    Vowel,
    /// Preceding Hangul syllable must end in a vowel or ㄹ (`로`).
    VowelOrL,
}

fn final_consonant(c: char) -> Option<u32> {
    if !crate::hangul::is_syllable(c) {
        return None;
    }
    Some((c as u32 - 0xAC00) % 28)
}

fn batchim_ok(stem: &str, rule: Batchim) -> bool {
    if rule == Batchim::Any {
        return true;
    }
    let Some(t) = stem.chars().last().and_then(final_consonant) else {
        return true;
    };
    match rule {
        Batchim::Any => true,
        Batchim::Consonant => t > 0,
        Batchim::ConsonantNoL => t > 0 && t != 8,
        Batchim::Vowel => t == 0,
        Batchim::VowelOrL => t == 0 || t == 8,
    }
}

fn strip_korean_plural(stem: &str) -> Option<&str> {
    if stem == "아들" {
        return None;
    }
    stem.strip_suffix('들').filter(|b| !b.is_empty())
}

/// Strip `이다` from a `ko::deinflect` copula candidate when the original
/// surface `word` phonologically allows `noun + 이다` (after a consonant
/// stem, `word` must keep `이` — `'이'..='잏'` — so consonant-stem verbs
/// like `죽였다` / `먹였다` never strip to `죽` / `먹`).
fn korean_copula_noun<'a>(word: &str, candidate: &'a str) -> Option<&'a str> {
    let stem = candidate.strip_suffix("이다").filter(|s| !s.is_empty())?;
    if stem
        .chars()
        .last()
        .and_then(final_consonant)
        .is_some_and(|t| t > 0)
    {
        let rest = word.strip_prefix(stem)?;
        let next = rest.chars().next()?;
        if !('이'..='잏').contains(&next) {
            return None;
        }
    }
    Some(stem)
}

/// Whether `s` is only a particle, or 이다 after a noun.
pub fn is_korean_particle(s: &str) -> bool {
    s == "이다" || KOREAN_PARTICLES.iter().any(|&(p, _)| p == s)
}

/// Particles and noun endings [`Knowledge::word_form`] cuts off, longest first,
/// with phonological batchim constraints on the preceding Hangul syllable.
#[rustfmt::skip]
const KOREAN_PARTICLES: &[(&str, Batchim)] = &[
    // 4-syllable compound particles
    ("에서부터", Batchim::Any),
    ("에서까지", Batchim::Any),
    ("에서조차", Batchim::Any),
    ("에게서는", Batchim::Any),
    ("에게서도", Batchim::Any),
    ("한테서는", Batchim::Any),
    ("한테서도", Batchim::Any),
    ("으로부터", Batchim::ConsonantNoL),
    ("으로까지", Batchim::ConsonantNoL),
    ("으로서는", Batchim::ConsonantNoL),
    ("으로서도", Batchim::ConsonantNoL),
    ("으로써는", Batchim::ConsonantNoL),
    ("으로써도", Batchim::ConsonantNoL),
    ("만이라도", Batchim::Any),
    ("만으로는", Batchim::Any),
    ("만으로도", Batchim::Any),
    ("이야말로", Batchim::Consonant),
    ("뿐이었다", Batchim::Any),
    // 3-syllable particles & compounds
    ("에서는", Batchim::Any),
    ("에서도", Batchim::Any),
    ("에서만", Batchim::Any),
    ("에서의", Batchim::Any),
    ("에서요", Batchim::Any),
    ("에서야", Batchim::Any),
    ("에다가", Batchim::Any),
    ("에라도", Batchim::Any),
    ("에조차", Batchim::Any),
    ("에까지", Batchim::Any),
    ("에부터", Batchim::Any),
    ("으로는", Batchim::ConsonantNoL),
    ("으로도", Batchim::ConsonantNoL),
    ("으로만", Batchim::ConsonantNoL),
    ("으로의", Batchim::ConsonantNoL),
    ("으로요", Batchim::ConsonantNoL),
    ("으로야", Batchim::ConsonantNoL),
    ("으로라도", Batchim::ConsonantNoL),
    ("으로서의", Batchim::ConsonantNoL),
    ("으로서", Batchim::ConsonantNoL),
    ("으로써", Batchim::ConsonantNoL),
    ("로부터", Batchim::VowelOrL),
    ("로까지", Batchim::VowelOrL),
    ("로서는", Batchim::VowelOrL),
    ("로서도", Batchim::VowelOrL),
    ("로서의", Batchim::VowelOrL),
    ("로써는", Batchim::VowelOrL),
    ("로써도", Batchim::VowelOrL),
    ("로라도", Batchim::VowelOrL),
    ("에게는", Batchim::Any),
    ("에게도", Batchim::Any),
    ("에게만", Batchim::Any),
    ("에게의", Batchim::Any),
    ("에게요", Batchim::Any),
    ("에게로", Batchim::Any),
    ("에게서", Batchim::Any),
    ("한테는", Batchim::Any),
    ("한테도", Batchim::Any),
    ("한테만", Batchim::Any),
    ("한테의", Batchim::Any),
    ("한테요", Batchim::Any),
    ("한테로", Batchim::Any),
    ("한테서", Batchim::Any),
    ("께서는", Batchim::Any),
    ("께서도", Batchim::Any),
    ("께서만", Batchim::Any),
    ("부터는", Batchim::Any),
    ("부터도", Batchim::Any),
    ("부터만", Batchim::Any),
    ("부터의", Batchim::Any),
    ("부터요", Batchim::Any),
    ("까지는", Batchim::Any),
    ("까지도", Batchim::Any),
    ("까지만", Batchim::Any),
    ("까지의", Batchim::Any),
    ("까지요", Batchim::Any),
    ("처럼은", Batchim::Any),
    ("처럼도", Batchim::Any),
    ("처럼만", Batchim::Any),
    ("처럼요", Batchim::Any),
    ("보다는", Batchim::Any),
    ("보다도", Batchim::Any),
    ("보다만", Batchim::Any),
    ("보다요", Batchim::Any),
    ("하고는", Batchim::Any),
    ("하고도", Batchim::Any),
    ("하고만", Batchim::Any),
    ("하고요", Batchim::Any),
    ("만큼은", Batchim::Any),
    ("만큼도", Batchim::Any),
    ("만큼만", Batchim::Any),
    ("마다는", Batchim::Any),
    ("마다도", Batchim::Any),
    ("밖에는", Batchim::Any),
    ("밖에도", Batchim::Any),
    ("조차는", Batchim::Any),
    ("조차도", Batchim::Any),
    ("마저는", Batchim::Any),
    ("마저도", Batchim::Any),
    ("대로는", Batchim::Any),
    ("대로도", Batchim::Any),
    ("대로만", Batchim::Any),
    ("이랑은", Batchim::Consonant),
    ("이랑도", Batchim::Consonant),
    ("이랑만", Batchim::Consonant),
    ("이랑요", Batchim::Consonant),
    ("이나마", Batchim::Consonant),
    ("이라도", Batchim::Consonant),
    ("이라면", Batchim::Consonant),
    ("이라서", Batchim::Consonant),
    ("이라는", Batchim::Consonant),
    ("이라고", Batchim::Consonant),
    ("이래요", Batchim::Consonant),
    ("이든지", Batchim::Consonant),
    ("이든가", Batchim::Consonant),
    ("이거나", Batchim::Consonant),
    ("이시여", Batchim::Consonant),
    ("이에요", Batchim::Consonant),
    ("치고는", Batchim::Any),
    ("은커녕", Batchim::Consonant),
    ("는커녕", Batchim::Vowel),
    ("야말로", Batchim::Vowel),
    ("만으로", Batchim::Any),
    ("뿐이다", Batchim::Any),
    ("뿐이야", Batchim::Any),
    // 2-syllable particles & compounds
    ("에서", Batchim::Any),
    ("에선", Batchim::Any),
    ("에는", Batchim::Any),
    ("에도", Batchim::Any),
    ("에만", Batchim::Any),
    ("에요", Batchim::Any),
    ("에야", Batchim::Any),
    ("에다", Batchim::Any),
    ("에나", Batchim::Any),
    ("으로", Batchim::ConsonantNoL),
    ("으론", Batchim::ConsonantNoL),
    ("로는", Batchim::VowelOrL),
    ("로도", Batchim::VowelOrL),
    ("로만", Batchim::VowelOrL),
    ("로의", Batchim::VowelOrL),
    ("로요", Batchim::VowelOrL),
    ("로야", Batchim::VowelOrL),
    ("로나", Batchim::VowelOrL),
    ("로서", Batchim::VowelOrL),
    ("로써", Batchim::VowelOrL),
    ("에게", Batchim::Any),
    ("에겐", Batchim::Any),
    ("한테", Batchim::Any),
    ("한텐", Batchim::Any),
    ("더러", Batchim::Any),
    ("께서", Batchim::Any),
    ("께는", Batchim::Any),
    ("께도", Batchim::Any),
    ("께만", Batchim::Any),
    ("부터", Batchim::Any),
    ("까지", Batchim::Any),
    ("처럼", Batchim::Any),
    ("보다", Batchim::Any),
    ("하고", Batchim::Any),
    ("만큼", Batchim::Any),
    ("마다", Batchim::Any),
    ("밖에", Batchim::Any),
    ("밖엔", Batchim::Any),
    ("조차", Batchim::Any),
    ("마저", Batchim::Any),
    ("대로", Batchim::Any),
    ("치고", Batchim::Any),
    ("치곤", Batchim::Any),
    ("커녕", Batchim::Any),
    ("뿐만", Batchim::Any),
    ("과는", Batchim::Consonant),
    ("과도", Batchim::Consonant),
    ("과만", Batchim::Consonant),
    ("과요", Batchim::Consonant),
    ("과의", Batchim::Consonant),
    ("와는", Batchim::Vowel),
    ("와도", Batchim::Vowel),
    ("와만", Batchim::Vowel),
    ("와요", Batchim::Vowel),
    ("와의", Batchim::Vowel),
    ("이랑", Batchim::Consonant),
    ("랑은", Batchim::Vowel),
    ("랑도", Batchim::Vowel),
    ("랑만", Batchim::Vowel),
    ("랑요", Batchim::Vowel),
    ("이나", Batchim::Consonant),
    ("이란", Batchim::Consonant),
    ("이래", Batchim::Consonant),
    ("이든", Batchim::Consonant),
    ("이건", Batchim::Consonant),
    ("이여", Batchim::Consonant),
    ("이야", Batchim::Consonant),
    ("이며", Batchim::Consonant),
    ("이고", Batchim::Consonant),
    ("이라", Batchim::Consonant),
    ("이다", Batchim::Consonant),
    ("나마", Batchim::Vowel),
    ("라도", Batchim::Vowel),
    ("라면", Batchim::Vowel),
    ("라서", Batchim::Vowel),
    ("라는", Batchim::Vowel),
    ("라고", Batchim::Vowel),
    ("래요", Batchim::Vowel),
    ("든지", Batchim::Vowel),
    ("든가", Batchim::Vowel),
    ("거나", Batchim::Vowel),
    ("시여", Batchim::Vowel),
    ("예요", Batchim::Vowel),
    ("만을", Batchim::Any),
    ("만은", Batchim::Any),
    ("만이", Batchim::Any),
    ("만도", Batchim::Any),
    ("만에", Batchim::Any),
    ("만요", Batchim::Any),
    ("도요", Batchim::Any),
    // 1-syllable particles
    ("은", Batchim::Consonant),
    ("는", Batchim::Vowel),
    ("이", Batchim::Consonant),
    ("가", Batchim::Vowel),
    ("을", Batchim::Consonant),
    ("를", Batchim::Vowel),
    ("의", Batchim::Any),
    ("에", Batchim::Any),
    ("엔", Batchim::Any),
    ("엘", Batchim::Any),
    ("도", Batchim::Any),
    ("만", Batchim::Any),
    ("로", Batchim::VowelOrL),
    ("론", Batchim::VowelOrL),
    ("와", Batchim::Vowel),
    ("과", Batchim::Consonant),
    ("랑", Batchim::Vowel),
    ("나", Batchim::Vowel),
    ("께", Batchim::Any),
    ("뿐", Batchim::Any),
    ("야", Batchim::Vowel),
    ("란", Batchim::Vowel),
    ("래", Batchim::Vowel),
    ("든", Batchim::Vowel),
    ("며", Batchim::Vowel),
    ("라", Batchim::Vowel),
];

/// Common Korean pronoun contractions with `-는`/`-를`/`-이` that are safe to
/// resolve without a POS dictionary.
const KOREAN_PRONOUN_CONTRACTIONS: [(&str, &[&str]); 34] = [
    ("난", &["나"]),
    ("넌", &["너"]),
    ("널", &["너"]),
    ("우린", &["우리"]),
    ("우릴", &["우리"]),
    ("누가", &["누구"]),
    ("누군", &["누구"]),
    ("누굴", &["누구"]),
    ("여긴", &["여기"]),
    ("여길", &["여기"]),
    ("거긴", &["거기"]),
    ("거길", &["거기"]),
    ("저긴", &["저기"]),
    ("저길", &["저기"]),
    ("어딘", &["어디"]),
    ("어딜", &["어디"]),
    ("뭔", &["뭐"]),
    ("뭘", &["뭐"]),
    ("그건", &["그것", "그거"]),
    ("그걸", &["그것", "그거"]),
    ("그게", &["그것", "그거"]),
    ("이건", &["이것", "이거"]),
    ("이걸", &["이것", "이거"]),
    ("이게", &["이것", "이거"]),
    ("저건", &["저것", "저거"]),
    ("저걸", &["저것", "저거"]),
    ("저게", &["저것", "저거"]),
    ("걘", &["걔"]),
    ("걜", &["걔"]),
    ("얜", &["얘"]),
    ("얠", &["얘"]),
    ("쟨", &["쟤"]),
    ("쟬", &["쟤"]),
    ("걸", &["거", "것"]),
];

/// `word` with each of [`KOREAN_PARTICLES`] cut off, where it ends so,
/// satisfies the particle's batchim rule, and something is left.
pub fn korean_particle_stems(word: &str) -> impl Iterator<Item = &str> {
    KOREAN_PARTICLES.iter().filter_map(move |&(p, rule)| {
        word.strip_suffix(p)
            .filter(|b| !b.is_empty() && batchim_ok(b, rule))
    })
}

/// Conservative dictionary-lemma extraction for a single Korean word when Kiwi
/// is unavailable (for local AnkiDroid fields and saved inflected marks/lists).
///
/// Leaves words already in the NIKL Korean curriculum untouched so headwords
/// like `가게` or `고양이` never emit bogus lemmas.
pub fn korean_fallback_lemmas(word: &str) -> Vec<String> {
    let w = word.trim();
    if w.is_empty() || !w.chars().all(crate::hangul::is_syllable) {
        return Vec::new();
    }
    if crate::vocab::word_level(crate::vocab::Curriculum::Korean, w).is_some() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push = |s: &str| {
        if !s.is_empty() && s != w && !out.iter().any(|x| x == s) {
            out.push(s.to_owned());
        }
    };

    // Unambiguous pronoun contractions.
    for &(surface, targets) in &KOREAN_PRONOUN_CONTRACTIONS {
        if w == surface {
            for &target in targets {
                push(target);
            }
            return out;
        }
    }

    // Particle stripping: 2+ syllable particles are unambiguous; 1-syllable
    // particles require the resulting stem to be a known curriculum word.
    for &(p, rule) in KOREAN_PARTICLES {
        let Some(stem) = w
            .strip_suffix(p)
            .filter(|b| !b.is_empty() && batchim_ok(b, rule))
        else {
            continue;
        };
        let multi = p.chars().count() >= 2;
        if multi || crate::vocab::word_level(crate::vocab::Curriculum::Korean, stem).is_some() {
            push(stem);
            if let Some(base) = strip_korean_plural(stem)
                && (multi
                    || crate::vocab::word_level(crate::vocab::Curriculum::Korean, base).is_some())
            {
                push(base);
            }
            break;
        }
    }

    // Predicate and copula deinflection via `ko::deinflect` (Normal candidates only).
    let mut preds: Vec<String> = Vec::new();
    for cand in crate::ko::deinflect(w) {
        if cand.kind != crate::ko::CandidateKind::Normal {
            continue;
        }
        if cand.cls & crate::ko::class::I != 0
            && let Some(stem) = korean_copula_noun(w, &cand.text)
            && (crate::hangul::syllables(stem) >= 2
                || crate::vocab::word_level(crate::vocab::Curriculum::Korean, stem).is_some())
        {
            push(stem);
            if let Some(base) = strip_korean_plural(stem) {
                push(base);
            }
        }
        if cand.cls & (crate::ko::class::V | crate::ko::class::A | crate::ko::class::I) != 0
            && !preds.contains(&cand.text)
        {
            preds.push(cand.text);
        }
    }
    if !preds.is_empty() {
        let curated: Vec<&str> = preds
            .iter()
            .map(String::as_str)
            .filter(|p| crate::vocab::word_level(crate::vocab::Curriculum::Korean, p).is_some())
            .collect();
        if !curated.is_empty() {
            for p in curated {
                push(p);
            }
        } else if preds.len() == 1 {
            push(&preds[0]);
        } else {
            let hada: Vec<&str> = preds
                .iter()
                .map(String::as_str)
                .filter(|p| p.ends_with("하다"))
                .collect();
            if hada.len() == 1 {
                push(hada[0]);
            }
        }
    }

    out
}

/// The user's names (and a book's), and which words are names.
///
/// A word is a name when it is one, or holds one of two or more characters
/// (张三说 glued by the segmenter): single characters would match far too
/// much. Callers leave names out of counts only when the word is not known:
/// a known word that holds a name (张三丰 known, 张三 a name) still counts.
#[derive(Clone, Default)]
pub struct Names {
    exact: HashSet<String>,
    within: Option<aho_corasick::AhoCorasick>,
    fold: bool,
}

impl Names {
    pub fn new<S: AsRef<str>>(names: impl IntoIterator<Item = S>, fold: bool) -> Self {
        let exact: HashSet<String> = names
            .into_iter()
            .map(|n| self::fold(n.as_ref().trim(), fold))
            .filter(|n| !n.is_empty())
            .collect();
        let long: Vec<&str> = exact
            .iter()
            .filter(|n| n.chars().count() >= 2)
            .map(String::as_str)
            .collect();
        let within = (!long.is_empty())
            .then(|| aho_corasick::AhoCorasick::new(&long).ok())
            .flatten();
        Names {
            exact,
            within,
            fold,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.exact.is_empty()
    }

    pub fn len(&self) -> usize {
        self.exact.len()
    }

    /// Exactly one of the names.
    pub fn is_name(&self, w: &str) -> bool {
        if self.exact.is_empty() {
            return false;
        }
        if folds(w, self.fold) {
            self.exact.contains(&fold_t2s(w))
        } else {
            self.exact.contains(w)
        }
    }

    /// A name, or a word holding a name of two or more characters.
    pub fn marks(&self, w: &str) -> bool {
        if self.is_name(w) {
            return true;
        }
        let Some(ac) = &self.within else {
            return false;
        };
        if folds(w, self.fold) {
            ac.is_match(fold_t2s(w).as_str())
        } else {
            ac.is_match(w)
        }
    }

    /// Whether a Korean eojeol `w` is a user name, optionally carrying a
    /// particle, vocative (`-아`/`-야`), affectionate `-이`, honorific
    /// (`-씨`/`-님`), or conjugated copula (`-이었다`/`-였다`).
    pub fn is_korean_name_form(&self, w: &str) -> bool {
        if self.exact.is_empty() || w.is_empty() {
            return false;
        }
        let check_base = |s: &str| -> bool {
            if self.is_name(s) {
                return true;
            }
            if let Some(b) = s.strip_suffix('씨').or_else(|| s.strip_suffix('님'))
                && !b.is_empty()
                && self.is_name(b)
            {
                return true;
            }
            // Consonant-ending given name + affectionate -이 (지민이가 → 지민이 → 지민).
            if let Some(b) = s.strip_suffix('이')
                && !b.is_empty()
                && b.chars()
                    .last()
                    .and_then(final_consonant)
                    .is_some_and(|t| t > 0)
                && self.is_name(b)
            {
                return true;
            }
            false
        };
        if check_base(w) {
            return true;
        }
        if let Some(b) = w.strip_suffix('아')
            && !b.is_empty()
            && b.chars()
                .last()
                .and_then(final_consonant)
                .is_some_and(|t| t > 0)
            && self.is_name(b)
        {
            return true;
        }
        for stem in korean_particle_stems(w) {
            if check_base(stem) {
                return true;
            }
        }
        if self.marks(w) && w.chars().all(crate::hangul::is_syllable) {
            for cand in crate::ko::deinflect(w) {
                if cand.kind == crate::ko::CandidateKind::Normal
                    && cand.cls & crate::ko::class::I != 0
                    && let Some(stem) = korean_copula_noun(w, &cand.text)
                    && check_base(stem)
                {
                    return true;
                }
            }
        }
        false
    }
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Names")
            .field("names", &self.exact.len())
            .field("fold", &self.fold)
            .finish()
    }
}

// ---------------------------------------------------------------------------
// Anki fields
// ---------------------------------------------------------------------------

static RE_CLOZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\{\{c\d+::(.*?)(?:::[^}]*)?\}\}").unwrap());
static RE_STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<(?:style|script)\b.*?</(?:style|script)\s*>").unwrap());
static RE_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<\s*/?\s*(?:br|div|p|li|ul|ol|tr|td|th|h[1-6]|hr|table)\b[^>]*>").unwrap()
});
static RE_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
/// `[sound:…]`, and readings in Anki's `漢字[かんじ]` / `你好[nǐhǎo]` style.
static RE_BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]").unwrap());
static RE_NUM_ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&#(?:[xX]([0-9a-fA-F]+)|([0-9]+));").unwrap());

fn replace_if(s: &mut std::borrow::Cow<'_, str>, needle: &str, re: &Regex, rep: &str) {
    if s.contains(needle)
        && let std::borrow::Cow::Owned(r) = re.replace_all(s, rep)
    {
        *s = std::borrow::Cow::Owned(r);
    }
}

/// One field's text with HTML, cloze markup, sound tags and bracketed readings
/// removed, NFC-normalised as book text is.
pub fn clean_field(field: &str, norm: &mut chars::NormStats) -> String {
    let mut s = std::borrow::Cow::Borrowed(field);
    replace_if(&mut s, "{{", &RE_CLOZE, "$1");
    if s.contains('<') {
        replace_if(&mut s, "<", &RE_STYLE, " ");
        replace_if(&mut s, "<", &RE_BLOCK, " ");
        // Inline tags (<b>, <span>) must not split a word.
        replace_if(&mut s, "<", &RE_TAG, "");
    }
    replace_if(&mut s, "[", &RE_BRACKET, " ");
    if s.contains("&nbsp;") {
        s = std::borrow::Cow::Owned(s.replace("&nbsp;", " "));
    }
    if s.contains("&#")
        && let std::borrow::Cow::Owned(r) = RE_NUM_ENTITY.replace_all(&s, |c: &regex::Captures| {
            let n = match (c.get(1), c.get(2)) {
                (Some(h), _) => u32::from_str_radix(h.as_str(), 16).ok(),
                (_, Some(d)) => d.as_str().parse().ok(),
                _ => None,
            };
            n.and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_default()
        })
    {
        s = std::borrow::Cow::Owned(r);
    }
    chars::normalize(&s, norm)
}

/// Maximal runs of Han characters.
pub fn han_runs(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !chars::is_han(c))
        .filter(|w| !w.is_empty())
}

/// Longest run that is only a word. Longer runs without punctuation (idioms,
/// sayings) count as a word *and* are segmented, because the book's segmenter
/// usually splits them too. Chengyu are 4 characters.
pub const MAX_WORD_RUN: usize = 4;

/// A value is a sentence (segmented only, never a word itself) if it has clause
/// or sentence punctuation. List separators (、 ; / ·) don't count:
/// "你好、再見" is two words.
pub fn looks_like_sentence(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '。' | '，'
                | '！'
                | '？'
                | '!'
                | '?'
                | '…'
                | '：'
                | '「'
                | '」'
                | '『'
                | '』'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '《'
                | '》'
        )
    })
}

/// What a cleaned Chinese field gives: words taken as they are, and text the
/// segmenter must cut into words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChineseField<'a> {
    pub words: Vec<&'a str>,
    pub segment: Vec<&'a str>,
    /// The field read as a sentence (segmented whole).
    pub sentence: bool,
}

/// Split a [`clean_field`]ed Chinese field: a sentence is segmented whole;
/// otherwise each run of Han characters is a word, and a run longer than
/// [`MAX_WORD_RUN`] (an idiom) is segmented as well. `None` without Han.
pub fn chinese_field(text: &str) -> Option<ChineseField<'_>> {
    han_runs(text).next()?;
    if looks_like_sentence(text) {
        return Some(ChineseField {
            words: Vec::new(),
            segment: han_runs(text).collect(),
            sentence: true,
        });
    }
    let mut out = ChineseField::default();
    for w in han_runs(text) {
        out.words.push(w);
        if w.chars().count() > MAX_WORD_RUN {
            out.segment.push(w);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_merge_and_listed_keeps_anki() {
        let mut k = Knowledge::new(true);
        k.add("學習", Status::New);
        k.add("学习", Status::Young);
        k.add("书", Status::Learning);
        assert_eq!(k.word("學習"), Status::Young);
        assert_eq!(k.char('習'), Status::Young);
        let added = k.add_listed(["学习", "書", "书", "新词"]);
        assert_eq!(added.words, 3);
        assert_eq!(added.new_words, 2, "书 rises from Learning, 新词 is new");
        assert_eq!(k.word("学习"), Status::Young, "Anki young stays");
        assert_eq!(k.word("書"), Status::Listed);
        assert!(k.char('词').is_known());
        let plain = Knowledge::new(false);
        assert_eq!(plain.word("學習"), Status::NotInAnki);
    }

    #[test]
    fn korean_forms_only_through_word_form() {
        let mut k = Knowledge::new(false);
        k.add_listed([
            "학교",
            "고양",
            "먹다",
            "보다",
            "춥다",
            "듣다",
            "모르다",
            "살다",
            "사람",
            "학생",
            "친구",
            "집",
            "우리",
            "그것",
            "누구",
            "이야기",
            "어머니",
            "신",
            "가능하다",
            "고맙다",
            "알다",
            "있다",
            "정하다",
            "예상하다",
            "연습하다",
            "강하다",
            "기",
            "부",
            "시가",
            "아",
            "가",
            "사",
            "죽",
            "배우",
            "가지",
            "소",
            "자다",
            "기부",
            "말다",
        ]);
        k.add("가게", Status::New);
        k.add("가다", Status::Mature);
        k.add("하다", Status::Mature);

        assert_eq!(k.word("학교에서"), Status::NotInAnki);
        assert_eq!(k.word_form("학교에서"), Status::Listed);
        assert_eq!(k.word("고양이"), Status::NotInAnki, "a lemma is not cut");

        // Common particles, plural -들, copula, and pronoun contractions.
        for form in [
            "학교에",
            "학교도",
            "학교만",
            "학교로",
            "학교와",
            "학교엔",
            "학교에서요",
            "집에",
            "집도",
            "집으로",
            "집과",
            "집이랑",
            "집이에요",
            "집이었다",
            "사람들",
            "사람들이",
            "사람들도",
            "사람들과",
            "사람들이었다",
            "학생이었다",
            "학생이에요",
            "학생입니다",
            "학생인데",
            "친구였다",
            "친구예요",
            "친구다",
            "친구야",
            "친구요",
            "우린",
            "그걸",
            "그게",
            "누가",
            "이야긴",
            "이야길",
            "어머닌",
            "어머니여",
            "신이여",
            "신이시여",
            "학교에서야",
            "학교밖엔",
            "친구더러",
            "학생이건",
            "학생이거나",
            "학생치고는",
            "학생이였다",
            "학생만으로는",
        ] {
            assert_eq!(k.word_form(form), Status::Listed, "{form} should match");
            assert_eq!(
                k.word_form_matching(form, false),
                Status::Listed,
                "{form} is a noun form and matches even with match_word_forms off"
            );
        }

        // Inflected verbs/adjectives (regular & irregular) respect match_word_forms.
        // Note: "사는" is also noun "사" + particle "는", so test ㄹ-drop with "살고"/"삽니다".
        assert_eq!(k.word_form("사는"), Status::Listed);
        for form in [
            "먹었다",
            "먹었어요",
            "먹읍니다",
            "먹고",
            "보았다",
            "봤다",
            "봐요",
            "추워서",
            "추워요",
            "들었다",
            "들읍니다",
            "몰랐어요",
            "살고",
            "삽니다",
            "가능케",
            "고마웁니다",
            "알면서도",
            "있는데도",
            "있음에도",
        ] {
            assert_eq!(k.word_form(form), Status::Listed, "{form} should deinflect");
            assert_eq!(
                k.word_form_matching(form, false),
                Status::NotInAnki,
                "{form} stays unknown when match_word_forms is off"
            );
        }
        assert_eq!(k.word_form("갔다"), Status::Mature);
        assert_eq!(k.word_form("했읍니다"), Status::Mature);
        assert_eq!(k.word_form("했읍니까"), Status::Mature);
        assert_eq!(k.word_form("하기를"), Status::Mature);
        assert_eq!(k.word_form("했음을"), Status::Mature);
        assert_eq!(k.word_form("했을텐데"), Status::Mature);
        assert_eq!(k.word_form("가재요"), Status::Mature);
        assert_eq!(k.word_form("간다고요"), Status::Mature);
        assert_eq!(k.word_form_matching("했읍니다", false), Status::NotInAnki);
        assert_eq!(
            k.word_form("가게"),
            Status::New,
            "exact status wins over 가다"
        );

        // False-positive guards: batchim, plural 아들, consonant-stem verb -이다,
        // ambiguous/bare-stem deinflections, and PN contractions.
        for unknown in [
            "아들",
            "아이",
            "가을",
            "사과",
            "죽였다",
            "배웠어요",
            "배우다",
            "가지다",
            "손",
            "자리",
            "기분",
            "먹",
            "정치",
            "예상치",
            "연습지",
            "강타",
            "기여",
            "부여",
            "시간",
            "사건",
        ] {
            assert_eq!(
                k.word_form(unknown),
                Status::NotInAnki,
                "{unknown} must not falsely match"
            );
        }
    }

    #[test]
    fn korean_names_and_fallback_lemmas() {
        let names = Names::new(["민지", "지민"], false);
        for form in [
            "민지",
            "민지가",
            "민지는",
            "민지에게",
            "민지도",
            "민지야",
            "민지였다",
            "민지씨가",
            "민지님은",
            "지민이",
            "지민이가",
            "지민아",
            "지민이었다",
        ] {
            assert!(names.is_korean_name_form(form), "{form} should match name");
        }
        assert!(!names.is_korean_name_form("등대가"));

        assert_eq!(korean_fallback_lemmas("먹어요"), vec!["먹다"]);
        assert_eq!(korean_fallback_lemmas("갔어요"), vec!["가다"]);
        assert_eq!(korean_fallback_lemmas("추워요"), vec!["춥다"]);
        assert_eq!(korean_fallback_lemmas("뽀뽀했다"), vec!["뽀뽀하다"]);
        assert_eq!(korean_fallback_lemmas("했읍니다"), vec!["하다"]);
        assert_eq!(korean_fallback_lemmas("학교에서"), vec!["학교"]);
        assert_eq!(korean_fallback_lemmas("기분이"), vec!["기분"]);
        assert_eq!(korean_fallback_lemmas("학생이었다"), vec!["학생"]);
        assert!(korean_fallback_lemmas("가게").is_empty());
        assert!(korean_fallback_lemmas("고양이").is_empty());
    }

    #[test]
    fn names_exact_and_within() {
        let n = Names::new(["張三", "李"], true);
        assert!(n.is_name("张三") && n.is_name("李"));
        assert!(n.marks("张三说"), "glued name");
        assert!(!n.marks("李子"), "single characters only match exactly");
        assert!(!Names::default().marks("张三"));
    }

    #[test]
    fn anki_fields() {
        let mut norm = chars::NormStats::default();
        let f = clean_field(
            "{{c1::電腦::computer}}<b>壞</b>了[sound:a.mp3]&nbsp;&#x4F60;",
            &mut norm,
        );
        assert_eq!(f, "電腦壞了  你");
        assert_eq!(
            chinese_field("你好、再見"),
            Some(ChineseField {
                words: vec!["你好", "再見"],
                segment: vec![],
                sentence: false
            })
        );
        let idiom = chinese_field("睁一只眼闭一只眼").unwrap();
        assert_eq!(idiom.words, ["睁一只眼闭一只眼"]);
        assert_eq!(idiom.segment, ["睁一只眼闭一只眼"]);
        let s = chinese_field("我们走吧。快点！").unwrap();
        assert!(s.sentence && s.words.is_empty());
        assert_eq!(s.segment, ["我们走吧", "快点"]);
        assert_eq!(chinese_field("hello"), None);
    }
}

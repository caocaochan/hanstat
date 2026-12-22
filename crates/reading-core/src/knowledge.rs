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
    /// (학교에서), not a dictionary form: the best of the word itself and
    /// the word with a common particle cut off. Only for text no Kiwi cut
    /// (Android without its model); a Kiwi lemma must use `word`, because
    /// cutting 이 or 가 off a lemma (고양이) finds a wrong word.
    pub fn word_form(&self, w: &str) -> Status {
        let mut best = self.word(w);
        for stem in korean_particle_stems(w) {
            best = best.max(self.word(stem));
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

/// Whether `s` is only a particle, or 이다 after a noun.
pub fn is_korean_particle(s: &str) -> bool {
    s == "이다" || KOREAN_PARTICLES.contains(&s)
}

/// Particles and endings [`Knowledge::word_form`] cuts off, longest first.
const KOREAN_PARTICLES: [&str; 24] = [
    "에서는",
    "에서도",
    "으로는",
    "으로도",
    "에게는",
    "에게도",
    "부터는",
    "까지는",
    "에서",
    "으로",
    "에게",
    "한테",
    "부터",
    "까지",
    "처럼",
    "보다",
    "하고",
    "은",
    "는",
    "이",
    "가",
    "을",
    "를",
    "의",
];

/// `word` with each of [`KOREAN_PARTICLES`] cut off, where it ends so and
/// something is left.
pub fn korean_particle_stems(word: &str) -> impl Iterator<Item = &str> {
    KOREAN_PARTICLES
        .iter()
        .filter_map(move |p| word.strip_suffix(p).filter(|b| !b.is_empty()))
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
        k.add_listed(["학교", "고양"]);
        assert_eq!(k.word("학교에서"), Status::NotInAnki);
        assert_eq!(k.word_form("학교에서"), Status::Listed);
        assert_eq!(k.word("고양이"), Status::NotInAnki, "a lemma is not cut");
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

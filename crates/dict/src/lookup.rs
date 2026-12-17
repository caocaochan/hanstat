//! Looking up the text at the pointer in every enabled dictionary.
//!
//! The scan tries the text's prefixes longest first (up to the longest
//! headword of any dictionary, at most [`MAX_SCAN`] characters), as written
//! and, when it differs, with Traditional characters folded to Simplified
//! (most dictionaries list both forms; some only one). Each prefix is checked
//! against a dictionary's Bloom filter before its files are touched, so the
//! many prefixes that are no word cost almost nothing.
//!
//! Results are grouped by (headword, reading), as Yomitan does: longest match
//! first, then by the chosen frequency list's rank, then dictionary order.

use super::format::Manifest;
use super::store::{Freq, Store, TermRef};
use super::{hangul, ko, xxh64};
use hanstat_reading_core::ja;
use hanstat_reading_core::lang::Lang;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

const MAX_SCAN: usize = 16;
/// A Korean lookup reads the longest Korean headword and this many more
/// characters (its endings: 공부하셨겠습니다 is 공부하다 and 4 more)...
const KO_EXTRA: usize = 6;
/// ...but no more than this.
const KO_MAX_SCAN: usize = 24;
/// A Japanese lookup reads the longest Japanese headword and this many more
/// characters (endings: 食べさせられなかった is 食べる and 8 more)...
const JA_EXTRA: usize = 8;
/// ...but no more than this.
const JA_MAX_SCAN: usize = 24;
/// Groups kept for one lookup.
const MAX_GROUPS: usize = 32;
const CACHE: usize = 64;

/// One dictionary's glossaries for a group.
#[derive(Clone, Debug)]
pub struct Part {
    /// Index into [`Engine::dicts`].
    pub dict: usize,
    pub glossaries: Vec<Gloss>,
}

#[derive(Clone, Debug)]
pub struct Gloss {
    /// The definitions, as the dictionary's JSON array (or an error message).
    pub json: Result<String, String>,
    /// The headword's forms taken from its start ([`super::forms`]).
    pub forms: Vec<String>,
    /// Which of the forms is Simplified and which Traditional, where the
    /// dictionary says.
    pub scripts: super::forms::Scripts,
    pub def_tags: String,
    pub term_tags: String,
    /// Where the glossary is in its dictionary ([`Engine::glossary`]).
    pub slot: u32,
    /// The term's score in its dictionary.
    pub score: i32,
}

/// A frequency list's ranks for a group's headword.
#[derive(Clone, Debug)]
pub struct FreqBadge {
    pub dict: usize,
    pub values: Vec<Freq>,
    /// Found under the Simplified form of a Traditional headword.
    pub folded: bool,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub headword: String,
    pub reading: String,
    /// Characters of the looked-up text it covers (a split word's gap
    /// included).
    pub matched: usize,
    /// A word written apart ([`super::split`]): the characters between its
    /// first character and the rest (说了梦话: 1). 0: written whole.
    pub gap: usize,
    /// A word in a doubled or A-not-A form ([`super::split::doubled`]):
    /// where its two characters are in the form (高高兴兴: 0 and 2).
    pub picked: Option<[u8; 2]>,
    /// Matched only once the text was folded to Simplified (or Traditional).
    pub folded: bool,
    /// Korean and Japanese: the endings taken off to reach the headword,
    /// outermost first (먹었어요: -아/어요, -았/었-; 食べなかった: past,
    /// negative). Empty: matched as written.
    pub trace: Vec<&'static str>,
    /// Korean: its pronunciations, from the pronunciation dictionaries.
    pub pron: Vec<String>,
    /// Japanese: its pitch accents, downstep positions (0: 平板), from the
    /// first pitch dictionary that has the word and reading.
    pub pitch: Vec<u8>,
    pub freqs: Vec<FreqBadge>,
    pub parts: Vec<Part>,
    /// The headword's other written forms its glossaries opened with
    /// (Traditional / Simplified, [`super::forms`]), taken out of them.
    pub forms: Vec<String>,
}

impl Group {
    /// Human-readable trace labels for the popup: how a Chinese word written
    /// apart or doubled was found, or the Korean/Japanese deinflection chain.
    pub fn trace_labels(&self, text: &str) -> Vec<String> {
        let written: String = text.chars().take(self.matched).collect();
        if self.picked.is_some() {
            vec![format!("doubled: {written}")]
        } else if self.gap > 0 {
            vec![format!("written apart: {written}")]
        } else {
            self.trace.iter().map(|t| (*t).to_owned()).collect()
        }
    }
}

/// A group's forms: those its glossaries named, each once, the headword
/// left out.
fn forms_of(parts: &[Part], headword: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in parts
        .iter()
        .flat_map(|p| &p.glossaries)
        .flat_map(|g| &g.forms)
    {
        if f != headword && !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// What the book's analysis (Sudachi) says of the Japanese word at the
/// pointer: among entries covering as much text, a lookup puts the one that
/// agrees with it first (行った: 行く before 行う; した: する before 下).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JaHint {
    /// Characters of the word with the units that inflect it.
    pub len: usize,
    /// Its dictionary forms (as written, and normalized: わかっ → 分かる).
    pub forms: Vec<String>,
    /// Its reading in hiragana when it is written uninflected (方: ほう or
    /// かた), else empty.
    pub reading: String,
    /// The pointer is inside a word: the unit only inflects the one before
    /// it (the で of 呼んでいた). A longer match from there (でく) is then
    /// a guess, and goes below the unit itself.
    pub inner: bool,
    /// The word's analysis key (呼んでいた → 呼ぶ): what the book counts,
    /// so what the popup marks known.
    pub key: String,
    /// No units inflect it (`len` is the unit alone).
    pub plain: bool,
}

impl JaHint {
    /// Whether `g` is the word the hint names: the same span and a
    /// dictionary form as headword (or, for a kana form, as reading).
    pub fn fits(&self, g: &Group) -> bool {
        g.matched == self.len
            && self.forms.iter().any(|f| {
                *f == g.headword
                    || (*f == g.reading && f.chars().all(hanstat_reading_core::chars::is_kana))
            })
    }
}

/// A Japanese term found for a lookup ([`Engine::lookup_ja_limit`]).
struct JaHit {
    si: usize,
    t: TermRef,
    /// Characters of the text it covers.
    len: usize,
    /// Found by its reading, not its headword.
    by_reading: bool,
    how: JaHow,
    trace: Vec<&'static str>,
}

/// How the text was changed before it matched.
#[derive(Clone, Copy, Debug)]
struct JaHow {
    /// Emphasis folded ([`ja::fold_emphatic`]).
    emphatic: bool,
    /// Written another way ([`ja::text_variants`]).
    variant: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Lookup {
    pub text: String,
    pub groups: Vec<Group>,
}

impl Lookup {
    /// Characters of the text the best match covers (0: nothing found).
    pub fn matched(&self) -> usize {
        self.groups.first().map_or(0, |g| g.matched)
    }
}

impl Group {
    /// A word of the book no dictionary has (as the book's segmenter cut
    /// it): the word alone, with no entries.
    pub fn unlisted(word: &str) -> Group {
        Group {
            headword: word.to_owned(),
            reading: String::new(),
            matched: word.chars().count(),
            gap: 0,
            picked: None,
            folded: false,
            trace: Vec::new(),
            pron: Vec::new(),
            pitch: Vec::new(),
            freqs: Vec::new(),
            parts: Vec::new(),
            forms: Vec::new(),
        }
    }

    /// No dictionary has it ([`Group::unlisted`]).
    pub fn is_unlisted(&self) -> bool {
        self.parts.is_empty()
    }

    /// The text it matched as a word, as the book wrote it (what is marked
    /// known): a split word without its gap (说了梦话 → 说梦话).
    pub fn book_word(&self, text: &str) -> String {
        let mut w: String = text.chars().take(self.matched).collect();
        if let Some(p) = self.picked {
            let c: Vec<char> = w.chars().collect();
            return p.iter().filter_map(|&i| c.get(i as usize)).collect();
        }
        if self.gap > 0 {
            w = w
                .chars()
                .enumerate()
                .filter(|&(i, _)| i == 0 || i > self.gap)
                .map(|(_, c)| c)
                .collect();
        }
        w
    }

    /// The characters it covers, from the looked-up text's start: one range,
    /// or a split word's two (说了梦话: 0..1 and 2..4).
    pub fn spans(&self) -> Vec<std::ops::Range<usize>> {
        let mut out = Vec::with_capacity(2);
        if self.gap == 0 || self.matched <= self.gap + 1 {
            out.push(0..self.matched);
        } else {
            out.push(0..1);
            out.push(self.gap + 1..self.matched);
        }
        out
    }

    /// A Korean entry (its headword starts with Hangul): no known marks or
    /// names, which are the Chinese books' word lists.
    pub fn is_korean(&self) -> bool {
        self.headword
            .chars()
            .next()
            .is_some_and(crate::hangul::is_hangul)
    }

    /// Written whole, as the dictionary has it: not apart, not doubled.
    pub fn is_whole(&self) -> bool {
        self.gap == 0 && self.picked.is_none()
    }
}

/// A reading as grouping compares it: no spaces or apostrophes, lower case.
fn reading_key(r: &str) -> String {
    r.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '’' | '·' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Of two readings with the same key, whether `new` reads better than `old`:
/// lowercase over capitalised (a surname's "Guō" vs "guō"), and within the
/// same case, more explicit syllable separators (spaces/apostrophes) so
/// authoritative syllable boundaries are preserved.
fn prefer_reading(new: &str, old: &str) -> bool {
    let lower = |x: &str| !x.chars().any(char::is_uppercase);
    let seps = |x: &str| {
        x.chars()
            .filter(|&c| c.is_whitespace() || matches!(c, '\'' | '’' | '·' | '-'))
            .count()
    };
    match (lower(new), lower(old)) {
        (true, false) => true,
        (false, true) => false,
        _ => seps(new) > seps(old),
    }
}

/// A loaded dictionary, as the popup shows it.
#[derive(Clone, Debug)]
pub struct DictInfo {
    pub id: String,
    pub title: String,
    pub styles: String,
    pub has_freq: bool,
    /// Korean: it serves Korean lookups only (`lang` is [`Lang::Ko`]).
    pub korean: bool,
    /// The language whose lookups it serves ([`Store::lang`]).
    pub lang: Lang,
    /// A pronunciation dictionary ([`super::format::Meta::pron`]).
    pub pron: bool,
    /// A pitch-accent dictionary ([`super::format::Meta::pitch`]).
    pub pitch: bool,
    /// It has kanji entries ([`super::format::Meta::kanji`]).
    pub kanji: bool,
    pub dir: std::path::PathBuf,
    /// Its entries start collapsed in the popup (the user's choice).
    pub collapsed: bool,
}

pub struct Engine {
    stores: Vec<Store>,
    pub dicts: Vec<DictInfo>,
    /// Sort readings and headwords of equal length by this frequency list
    /// (index into `stores`).
    freq_sort: Option<usize>,
    /// Characters a Chinese lookup reads.
    longest: usize,
    /// Characters a Korean lookup reads ([`KO_EXTRA`]).
    ko_longest: usize,
    /// Characters a Japanese lookup reads ([`JA_EXTRA`]).
    ja_longest: usize,
    /// The language of the book being read: text that could be Chinese or
    /// Japanese (kanji) is looked up as this ([`Engine::set_book_lang`]).
    book_lang: Lang,
    cache: Vec<(String, Arc<Lookup>)>,
}

impl Engine {
    pub fn empty() -> Engine {
        Engine {
            stores: Vec::new(),
            dicts: Vec::new(),
            freq_sort: None,
            longest: 0,
            ko_longest: 0,
            ja_longest: 0,
            book_lang: Lang::Zh,
            cache: Vec::new(),
        }
    }

    /// The enabled dictionaries of `root`, in the manifest's order. Ones that
    /// can't be opened are skipped and reported.
    pub fn load(root: &Path, freq_sort: Option<&str>) -> (Engine, Vec<String>) {
        let manifest = Manifest::load(root);
        let mut e = Engine::empty();
        let mut errors = Vec::new();
        for entry in manifest.dicts.iter().filter(|d| d.enabled) {
            match Store::open(&root.join(&entry.id)) {
                Ok(s) => {
                    e.dicts.push(DictInfo {
                        id: entry.id.clone(),
                        title: s.meta.title.clone(),
                        styles: s.meta.styles.clone(),
                        has_freq: s.meta.has_freq(),
                        korean: s.lang == Lang::Ko,
                        lang: s.lang,
                        pron: s.meta.has_pron(),
                        pitch: s.meta.has_pitch(),
                        kanji: s.meta.kanji > 0,
                        dir: s.dir.clone(),
                        collapsed: entry.collapsed,
                    });
                    e.stores.push(s);
                }
                Err(err) => errors.push(err),
            }
        }
        let longest = |lang: Lang| {
            e.stores
                .iter()
                .filter(|s| s.meta.has_terms() && s.lang == lang)
                .map(|s| s.meta.max_len as usize)
                .max()
                .unwrap_or(0)
        };
        e.longest = longest(Lang::Zh).min(MAX_SCAN);
        e.ko_longest = match longest(Lang::Ko) {
            0 => 0,
            n => (n + KO_EXTRA).min(KO_MAX_SCAN),
        };
        e.ja_longest = match longest(Lang::Ja) {
            0 => 0,
            n => (n + JA_EXTRA).min(JA_MAX_SCAN),
        };
        e.freq_sort = freq_sort.and_then(|key| {
            e.dicts
                .iter()
                .position(|d| d.id == key && d.has_freq && d.lang != Lang::Ko)
                .or_else(|| {
                    e.dicts
                        .iter()
                        .position(|d| d.title == key && d.has_freq && d.lang != Lang::Ko)
                })
        });
        (e, errors)
    }

    /// Drop the dictionaries `ids` (their files are then free to delete).
    pub fn unload(&mut self, ids: &[String]) {
        let keep: Vec<bool> = self.dicts.iter().map(|d| !ids.contains(&d.id)).collect();
        let mut k = keep.iter();
        self.stores.retain(|_| *k.next().unwrap());
        let mut k = keep.iter();
        self.dicts.retain(|_| *k.next().unwrap());
        self.freq_sort = None;
        self.cache.clear();
    }

    /// No dictionary is loaded.
    pub fn is_empty(&self) -> bool {
        self.stores.is_empty()
    }

    /// How many characters of text a Chinese lookup reads.
    pub fn scan_len(&self) -> usize {
        self.longest
    }

    /// How many characters of text a Korean lookup reads (0: no Korean
    /// dictionary).
    pub fn ko_scan_len(&self) -> usize {
        self.ko_longest
    }

    /// How many characters of text a Japanese lookup reads (0: no Japanese
    /// dictionary).
    pub fn ja_scan_len(&self) -> usize {
        self.ja_longest
    }

    /// Look kanji up as `lang` (the open book's language) from now on.
    pub fn set_book_lang(&mut self, lang: Lang) {
        if self.book_lang != lang {
            self.book_lang = lang;
            self.cache.clear();
        }
    }

    /// The language `text` is looked up as: Korean if it starts with
    /// Hangul; Japanese if a Japanese dictionary is loaded and the book is
    /// Japanese, the text has kana near its start, or no Chinese dictionary
    /// is loaded; else Chinese.
    pub fn lang_of(&self, text: &str) -> Lang {
        if text.chars().next().is_some_and(hangul::is_hangul) {
            return Lang::Ko;
        }
        if self.ja_longest > 0
            && (self.book_lang == Lang::Ja
                || self.longest == 0
                || text
                    .chars()
                    .take(4)
                    .any(hanstat_reading_core::chars::is_kana))
        {
            return Lang::Ja;
        }
        Lang::Zh
    }

    /// Characters a lookup of `lang` reads.
    fn scan_for(&self, lang: Lang) -> usize {
        match lang {
            Lang::Zh => self.longest,
            Lang::Ko => self.ko_longest,
            Lang::Ja => self.ja_longest,
        }
    }

    /// Look up `text` in the language [`Engine::lang_of`] gives it.
    pub fn lookup(&mut self, text: &str) -> Arc<Lookup> {
        let lang = self.lang_of(text);
        let n = self.scan_for(lang);
        let chars: Vec<char> = text.chars().take(n.max(1)).collect();
        let text: String = chars.iter().collect();
        if let Some(i) = self.cache.iter().position(|(t, _)| *t == text) {
            let hit = self.cache.remove(i);
            let r = hit.1.clone();
            self.cache.push(hit);
            return r;
        }
        let r = Arc::new(match lang {
            Lang::Ko => self.lookup_ko_limit(&chars, MAX_GROUPS, false),
            Lang::Ja => self.lookup_ja_limit(&chars, MAX_GROUPS, false, None),
            Lang::Zh => self.lookup_uncached_min(&chars, 1, MAX_GROUPS, false),
        });
        if self.cache.len() >= CACHE {
            self.cache.remove(0);
        }
        self.cache.push((text, r.clone()));
        r
    }

    /// Fast popup lookup: only decompresses and decodes glossaries for the top
    /// `max_groups` matches (instead of up to 32), and optionally skips
    /// `forms::take_forms_scripts` JSON re-serialization when the caller lifts
    /// forms during its own structured-content pass.
    pub fn lookup_limit(
        &mut self,
        text: &str,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        let lang = self.lang_of(text);
        let n = self.scan_for(lang);
        let chars: Vec<char> = text.chars().take(n.max(1)).collect();
        let limit = max_groups.clamp(1, MAX_GROUPS);
        Arc::new(match lang {
            Lang::Ko => self.lookup_ko_limit(&chars, limit, skip_form_strip),
            Lang::Ja => self.lookup_ja_limit(&chars, limit, skip_form_strip, None),
            Lang::Zh => self.lookup_uncached_min(&chars, 1, limit, skip_form_strip),
        })
    }

    /// Look up `text`, whose first `len` characters are a word of the book
    /// (as its segmenter cut it), if no dictionary has that word whole: the
    /// entries for `text` with the word as one of its own, with no
    /// definitions ([`Group::unlisted`]), among them longest first.
    /// `None`: a dictionary has it.
    pub fn lookup_unlisted(&mut self, text: &str, len: usize) -> Option<Arc<Lookup>> {
        let word: String = text.chars().take(len).collect();
        if len == 0 || word.chars().count() < len {
            return None;
        }
        let max_len = self.scan_for(self.lang_of(&word));
        if len <= max_len && self.lookup(&word).groups.iter().any(|g| g.matched == len) {
            return None;
        }
        let mut l = (*self.lookup(text)).clone();
        if l.text.chars().count() < len {
            l.text = word.clone();
        }
        let at = l
            .groups
            .iter()
            .position(|g| g.matched < len)
            .unwrap_or(l.groups.len());
        l.groups.insert(at, Group::unlisted(&word));
        Some(Arc::new(l))
    }

    /// Look up Japanese `text` (unless it is Korean: then as
    /// [`Engine::lookup_limit`]) with the book's analysis of the word there.
    pub fn lookup_ja_hinted(
        &mut self,
        text: &str,
        hint: &JaHint,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        if self.lang_of(text) != Lang::Ja {
            return self.lookup_limit(text, max_groups, skip_form_strip);
        }
        let chars: Vec<char> = text.chars().take(self.ja_longest.max(1)).collect();
        let limit = max_groups.clamp(1, MAX_GROUPS);
        Arc::new(self.lookup_ja_limit(&chars, limit, skip_form_strip, Some(hint)))
    }

    /// Look up Korean `text` starting at a word analyzed as `lemma` (covering
    /// `len` characters of `text`). When no dictionary has `lemma` and
    /// `allow_unlisted` is set, inserts an unlisted entry for `lemma` spanning
    /// `len` characters (so the whole word is highlighted and can be marked
    /// known, forced as a name, or added to Anki). Returns `(lookup, matched)`,
    /// where `matched` is true if `lemma` was found or inserted as unlisted.
    pub fn lookup_korean_lemma(
        &mut self,
        text: &str,
        lemma: &str,
        len: usize,
        allow_unlisted: bool,
    ) -> (Arc<Lookup>, bool) {
        let surface = self.lookup(text);
        let mut result = (*surface).clone();
        if result.groups.iter().any(|g| g.headword == lemma) {
            // Existing matches carry the deinflection trace from the source.
            result.groups.sort_by_key(|g| g.headword != lemma);
            return (Arc::new(result), true);
        }
        let dictionary = self.lookup(lemma);
        let mut matching: Vec<_> = dictionary
            .groups
            .iter()
            .filter(|g| g.headword == lemma)
            .cloned()
            .map(|mut g| {
                g.matched = len;
                g
            })
            .collect();
        if !matching.is_empty() {
            if result.text.chars().count() < len {
                result.text = text.chars().take(len).collect();
            }
            matching.append(&mut result.groups);
            result.groups = matching;
            return (Arc::new(result), true);
        }
        if allow_unlisted && len > 0 && !lemma.is_empty() {
            if result.text.chars().count() < len {
                result.text = text.chars().take(len).collect();
            }
            let mut unlisted = Group::unlisted(lemma);
            unlisted.matched = len;
            unlisted.freqs = self.freqs(lemma, "");
            unlisted.pron = self.pron(lemma);
            let at = result
                .groups
                .iter()
                .position(|g| g.matched < len)
                .unwrap_or(result.groups.len());
            result.groups.insert(at, unlisted);
            return (Arc::new(result), true);
        }
        (Arc::new(result), false)
    }

    /// `result`, the lookup of `text`, with the listed words written apart
    /// from its first character ([`super::split`]) as entries of their own,
    /// first (they cover the most text), and the word of a doubled or
    /// A-not-A form (高高兴兴: 高兴) after any entry for the whole form.
    /// `ends`: where the book's words end, in characters from `text`'s start.
    pub fn with_split(&mut self, result: Arc<Lookup>, text: &str, ends: &[usize]) -> Arc<Lookup> {
        let chars: Vec<char> = text.chars().take(super::split::SCAN).collect();
        let found = super::split::find(&chars, ends);
        let mut split: Vec<Group> = Vec::new();
        for f in found {
            let l = self.lookup_exact_zh(&f.word);
            for g in l {
                if split
                    .iter()
                    .any(|s| s.headword == g.headword && s.reading == g.reading)
                {
                    continue;
                }
                let mut g = g;
                g.matched = f.span;
                g.gap = f.gap;
                split.push(g);
            }
        }
        // A doubled form (高高兴兴, 喜不喜欢): its word, after any entry for
        // the whole form.
        let mut doubled: Vec<Group> = Vec::new();
        if let Some(d) = super::split::doubled(&chars, ends) {
            for mut g in self.lookup_exact_zh(&d.word) {
                g.matched = super::split::DOUBLED;
                g.picked = Some(d.picked);
                doubled.push(g);
            }
        }
        if split.is_empty() && doubled.is_empty() {
            return result;
        }
        let mut l = (*result).clone();
        if l.text.chars().count() < chars.len() {
            l.text = chars.iter().collect();
        }
        // The form as an unlisted word of the book (高高兴兴 cut whole) is
        // what its doubled word explains: that goes instead.
        if !doubled.is_empty() {
            l.groups
                .retain(|g| !(g.is_unlisted() && g.matched == super::split::DOUBLED));
        }
        let at = l
            .groups
            .iter()
            .take_while(|g| g.matched >= super::split::DOUBLED)
            .count();
        l.groups.splice(at..at, doubled);
        l.groups.splice(0..0, split);
        l.groups.truncate(MAX_GROUPS);
        Arc::new(l)
    }

    /// Look up an exact-length Chinese word (e.g. a `split::find` or doubled candidate)
    /// without probing shorter prefixes. Returns empty immediately when no dictionary
    /// contains the exact word, skipping grouping, frequency lookups, and glossary decoding.
    pub fn lookup_exact_zh(&mut self, word: &str) -> Vec<Group> {
        self.lookup_exact_zh_limit(word, MAX_GROUPS, false)
    }

    pub fn lookup_exact_zh_limit(
        &mut self,
        word: &str,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Vec<Group> {
        let chars: Vec<char> = word.chars().collect();
        if chars.is_empty() || chars.len() > self.longest {
            return Vec::new();
        }
        self.lookup_uncached_min(
            &chars,
            chars.len(),
            max_groups.clamp(1, MAX_GROUPS),
            skip_form_strip,
        )
        .groups
    }

    fn lookup_uncached_min(
        &mut self,
        chars: &[char],
        min_len: usize,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Lookup {
        let text: String = chars.iter().collect();
        // As written, then folded to Simplified, then to Traditional: the
        // last only in a dictionary that found nothing at that length (a
        // Simplified book in a Traditional-only dictionary such as 萌典;
        // CC-CEDICT has both forms and would show each word twice).
        let folded: Vec<char> = hanstat_reading_core::script::fold_t2s(&text)
            .chars()
            .collect();
        let trad: Vec<char> = hanstat_reading_core::script::fold_s2t(&text)
            .chars()
            .collect();
        // (text, folded, only where nothing else was found)
        let mut variants: Vec<(&[char], bool, bool)> = vec![(chars, false, false)];
        if folded.as_slice() != chars {
            variants.push((&folded, true, false));
        }
        if trad.as_slice() != chars && trad != folded {
            variants.push((&trad, true, true));
        }
        // (store, term) → (matched length, via folding), first found kept:
        // longest prefixes come first, and the text as written before folded.
        let mut found: Vec<(usize, TermRef, usize, bool)> = Vec::new();
        let mut seen: HashMap<(usize, u64), ()> = HashMap::new();
        let mut buf = Vec::new();
        let mut q = String::new();
        let mut hit_at_len = vec![false; self.stores.len()];
        for len in (min_len.max(1)..=chars.len()).rev() {
            hit_at_len.fill(false);
            for (vi, &(v, is_fold, fallback)) in variants.iter().enumerate() {
                // A folded prefix the same as an earlier one's was looked up.
                if variants[..vi]
                    .iter()
                    .any(|(w, _, _)| w.len() >= len && w[..len] == v[..len])
                {
                    continue;
                }
                q.clear();
                q.extend(&v[..len]);
                let key = xxh64::key(&q);
                for (si, s) in self.stores.iter().enumerate() {
                    if s.lang != Lang::Zh
                        || !s.meta.has_terms()
                        || len > s.meta.max_len as usize
                        || (fallback && hit_at_len[si])
                    {
                        continue;
                    }
                    buf.clear();
                    s.terms(&q, key, &mut buf);
                    hit_at_len[si] |= !buf.is_empty();
                    for t in &buf {
                        if seen.insert((si, t.offset), ()).is_none() {
                            found.push((si, *t, len, is_fold));
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            return Lookup {
                text,
                groups: Vec::new(),
            };
        }
        // Group by (headword, reading); readings differing only in spacing
        // (pinyin: "huàshé tiānzú", "huàshétiānzú") are one.
        let mut groups: Vec<Group> = Vec::new();
        let mut by_key: HashMap<(String, String), usize> = HashMap::new();
        // (dictionary, term, its place in the dictionary)
        let mut members: Vec<Vec<(usize, TermRef, u64)>> = Vec::new();
        for (si, t, len, is_fold) in found {
            let Some(r) = self.stores[si].record(t) else {
                continue;
            };
            let k = (r.expr.to_owned(), reading_key(r.reading));
            let gi = *by_key.entry(k).or_insert_with(|| {
                groups.push(Group {
                    headword: r.expr.to_owned(),
                    reading: r.reading.to_owned(),
                    matched: len,
                    gap: 0,
                    picked: None,
                    folded: is_fold,
                    trace: Vec::new(),
                    pron: Vec::new(),
                    pitch: Vec::new(),
                    freqs: Vec::new(),
                    parts: Vec::new(),
                    forms: Vec::new(),
                });
                members.push(Vec::new());
                groups.len() - 1
            });
            // "Guō" and "guō" (or "yínánzázhèng" and "yí nán zá zhèng") are
            // one group: prefer lowercase, then explicit syllable separators.
            if prefer_reading(r.reading, &groups[gi].reading) {
                groups[gi].reading = r.reading.to_owned();
            }
            members[gi].push((si, t, r.order));
        }
        // Only query the sorting frequency dictionary before truncating to
        // `MAX_GROUPS`; remaining frequency dictionaries are queried below
        // only for the surviving groups.
        let mut sort_badges: Vec<Option<FreqBadge>> = if let Some(fs) = self.freq_sort {
            groups
                .iter()
                .map(|g| {
                    let hk = xxh64::key(&g.headword);
                    let folded = hanstat_reading_core::script::fold_t2s(&g.headword);
                    let folded_ref =
                        (folded != g.headword).then(|| (folded.as_str(), xxh64::key(&folded)));
                    self.freq_in(fs, Lang::Zh, &g.headword, hk, folded_ref, &g.reading)
                })
                .collect()
        } else {
            Vec::new()
        };
        // Order: longest match, then the chosen list's rank, then the first
        // dictionary that has it, then its best score.
        let rank = |i: usize| -> i64 {
            sort_badges
                .get(i)
                .and_then(|b| b.as_ref())
                .and_then(|b| b.values.iter().map(|v| v.value as i64).min())
                .unwrap_or(i64::MAX)
        };
        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(|&i| {
            let first = members[i]
                .iter()
                .map(|m| (m.0, m.2))
                .min()
                .unwrap_or((usize::MAX, u64::MAX));
            let score = members[i]
                .iter()
                .filter_map(|&(si, t, _)| self.stores[si].record(t).map(|r| r.score))
                .max()
                .unwrap_or(0);
            (
                std::cmp::Reverse(groups[i].matched),
                groups[i].folded,
                rank(i),
                first.0,
                std::cmp::Reverse(score),
                first.1,
            )
        });
        order.truncate(max_groups);
        let has_other_freq =
            self.stores.iter().enumerate().any(|(si, s)| {
                s.lang == Lang::Zh && s.meta.has_freq() && self.freq_sort != Some(si)
            });
        let mut out = Vec::with_capacity(order.len());
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            let mut g = taken[i].take().unwrap();
            let mut sort_badge = sort_badges.get_mut(i).and_then(Option::take);
            if has_other_freq {
                let hk = xxh64::key(&g.headword);
                let folded = hanstat_reading_core::script::fold_t2s(&g.headword);
                let folded_ref =
                    (folded != g.headword).then(|| (folded.as_str(), xxh64::key(&folded)));
                for si in 0..self.stores.len() {
                    let badge = if self.freq_sort == Some(si) {
                        sort_badge.take()
                    } else {
                        self.freq_in(si, Lang::Zh, &g.headword, hk, folded_ref, &g.reading)
                    };
                    if let Some(b) = badge {
                        g.freqs.push(b);
                    }
                }
            } else if let Some(b) = sort_badge {
                g.freqs.push(b);
            }
            g.parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }
        Lookup { text, groups: out }
    }

    /// A group's definitions: its terms (dictionary, term, place in the
    /// dictionary) in dictionary order, one part per dictionary.
    fn parts(&mut self, mut ms: Vec<(usize, TermRef, u64)>, skip_form_strip: bool) -> Vec<Part> {
        ms.sort_by_key(|m| (m.0, m.2));
        let mut parts: Vec<Part> = Vec::new();
        for (si, t, _) in ms {
            let Some(r) = self.stores[si].record(t) else {
                continue;
            };
            let (def_tags, term_tags, slot, expr, score) = (
                r.def_tags.to_owned(),
                r.term_tags.to_owned(),
                r.slot,
                r.expr.to_owned(),
                r.score,
            );
            let mut json = self.stores[si].glossary(slot);
            let mut forms = Vec::new();
            let mut scripts = super::forms::Scripts::default();
            if !skip_form_strip
                && let Ok(j) = &json
                && let Some((rest, found, s)) = super::forms::take_forms_scripts(j, &expr)
            {
                json = Ok(rest);
                forms = found;
                scripts = s;
            }
            let gloss = Gloss {
                forms,
                scripts,
                json,
                def_tags,
                term_tags,
                slot,
                score,
            };
            match parts.last_mut() {
                Some(p) if p.dict == si => p.glossaries.push(gloss),
                _ => parts.push(Part {
                    dict: si,
                    glossaries: vec![gloss],
                }),
            }
        }
        parts
    }

    /// Look up Korean text: its prefixes longest first, each with the
    /// dictionary forms it may be inflected from ([`ko::deinflect`]). A
    /// deinflected form matches a term only if the term's rule identifiers
    /// allow it (먹었 → 먹다 for a verb, not for a noun 먹다).
    ///
    /// Groups: longest match first, then fewest endings taken off, then the
    /// first dictionary that has it, its best score, its place there.
    fn lookup_ko_limit(
        &mut self,
        chars: &[char],
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Lookup {
        let text: String = chars.iter().collect();
        // (store, term) → (matched length, endings), first found kept.
        let mut found: Vec<(usize, TermRef, usize, Vec<&'static str>)> = Vec::new();
        let mut seen: HashMap<(usize, u64), ()> = HashMap::new();
        let mut buf = Vec::new();
        let mut jamo = Vec::with_capacity(chars.len() * 3);
        // Where each character ends in jamo and in the original UTF-8.
        let mut ends = Vec::with_capacity(chars.len());
        let mut bytes = 0;
        for &c in chars {
            hangul::push_jamo(c, &mut jamo);
            bytes += c.len_utf8();
            ends.push((jamo.len(), bytes));
        }
        for len in (1..=chars.len()).rev() {
            // A word ends in a syllable (not a space or a mark).
            if !hangul::is_syllable(chars[len - 1]) {
                continue;
            }
            let (jamo_end, text_end) = ends[len - 1];
            let continues_word = chars.get(len).copied().is_some_and(hangul::is_hangul);
            let mut exact = false;
            for cand in ko::deinflect_jamo(&jamo[..jamo_end], &text[..text_end]) {
                if (exact && cand.kind == ko::CandidateKind::Ambiguous)
                    || (continues_word && cand.kind == ko::CandidateKind::BareStem)
                {
                    continue;
                }
                let key = xxh64::key(&cand.text);
                let clen = cand.text.chars().count();
                for (si, s) in self.stores.iter().enumerate() {
                    if s.lang != Lang::Ko || !s.meta.has_terms() || clen > s.meta.max_len as usize {
                        continue;
                    }
                    buf.clear();
                    s.terms(&cand.text, key, &mut buf);
                    for t in &buf {
                        let ok = s
                            .record(*t)
                            .is_some_and(|r| cand.accepts(ko::term_flags(r.rules)));
                        if ok {
                            exact |= cand.cls == ko::class::ANY;
                            if seen.insert((si, t.offset), ()).is_none() {
                                found.push((si, *t, len, cand.trace.clone()));
                            }
                        }
                    }
                }
            }
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut by_key: HashMap<(String, String), usize> = HashMap::new();
        let mut members: Vec<Vec<(usize, TermRef, u64)>> = Vec::new();
        for (si, t, len, trace) in found {
            let Some(r) = self.stores[si].record(t) else {
                continue;
            };
            let k = (r.expr.to_owned(), reading_key(r.reading));
            let gi = *by_key.entry(k).or_insert_with(|| {
                groups.push(Group {
                    headword: r.expr.to_owned(),
                    reading: r.reading.to_owned(),
                    matched: len,
                    gap: 0,
                    picked: None,
                    folded: false,
                    trace,
                    pron: Vec::new(),
                    pitch: Vec::new(),
                    freqs: Vec::new(),
                    parts: Vec::new(),
                    forms: Vec::new(),
                });
                members.push(Vec::new());
                groups.len() - 1
            });
            members[gi].push((si, t, r.order));
        }
        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(|&i| {
            let first = members[i]
                .iter()
                .map(|m| (m.0, m.2))
                .min()
                .unwrap_or((usize::MAX, u64::MAX));
            let score = members[i]
                .iter()
                .filter_map(|&(si, t, _)| self.stores[si].record(t).map(|r| r.score))
                .max()
                .unwrap_or(0);
            (
                std::cmp::Reverse(groups[i].matched),
                groups[i].trace.len(),
                first.0,
                std::cmp::Reverse(score),
                first.1,
            )
        });
        order.truncate(max_groups);
        let mut out = Vec::with_capacity(order.len());
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs(&g.headword, &g.reading);
            g.pron = self.pron(&g.headword);
            g.parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }
        Lookup { text, groups: out }
    }

    /// Look up Japanese text: its prefixes longest first, each as written
    /// and in its other written forms ([`ja::text_variants`]; emphasis
    /// folded only when those find nothing), each with the dictionary forms
    /// it may be inflected from ([`ja::deinflect`]). A form matches a term by
    /// headword or reading if the term's rule identifiers allow it
    /// (書いた → 書く for a `v5` verb); a noun takes する only if its entry
    /// says so (勉強した → 勉強).
    ///
    /// Groups: longest match first (a dictionary's expression, 腕を組む, over
    /// the analysis's shorter word), then the word `hint` names (its reading
    /// before others), then those found as written (not by folding
    /// emphasis or another script), then those matched as written over kana
    /// matching a kanji headword's reading; then fewest endings taken off
    /// and the frequency rank (the chosen list if Japanese, else the bundled
    /// Jiten list), the rank first for kana-by-reading matches; then the
    /// first dictionary that has it, its best score, its place there.
    fn lookup_ja_limit(
        &mut self,
        chars: &[char],
        max_groups: usize,
        skip_form_strip: bool,
        hint: Option<&JaHint>,
    ) -> Lookup {
        let text: String = chars.iter().collect();
        let stores: Vec<usize> = (0..self.stores.len())
            .filter(|&si| self.stores[si].lang == Lang::Ja && self.stores[si].meta.has_terms())
            .collect();
        let mut found: Vec<JaHit> = Vec::new();
        let mut seen: HashSet<(usize, u64)> = HashSet::new();
        let mut suru: HashMap<(usize, u64), bool> = HashMap::new();
        let mut buf = Vec::new();
        for len in (1..=chars.len()).rev() {
            // A word ends in a letter, not a space or a mark.
            if !chars[len - 1].is_alphanumeric()
                && !matches!(
                    chars[len - 1],
                    '々' | 'ー' | '〆' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ'
                )
            {
                continue;
            }
            let prefix: String = chars[..len].iter().collect();
            let before = found.len();
            let mut forms = vec![prefix.clone()];
            forms.extend(ja::text_variants(&prefix));
            for (i, f) in forms.iter().enumerate() {
                let how = JaHow {
                    emphatic: false,
                    variant: i > 0,
                };
                self.ja_probe(
                    f, len, how, &stores, &mut found, &mut seen, &mut suru, &mut buf,
                );
            }
            if found.len() == before
                && let Some(e) = ja::fold_emphatic(&prefix)
            {
                let mut forms = vec![e.clone()];
                forms.extend(ja::text_variants(&e));
                for f in &forms {
                    let how = JaHow {
                        emphatic: true,
                        variant: true,
                    };
                    self.ja_probe(
                        f, len, how, &stores, &mut found, &mut seen, &mut suru, &mut buf,
                    );
                }
            }
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut by_key: HashMap<(String, String), usize> = HashMap::new();
        // (dictionary, term, its place there), and how the group was found.
        let mut members: Vec<Vec<(usize, TermRef, u64)>> = Vec::new();
        let mut how: Vec<(JaHow, bool)> = Vec::new();
        for h in found {
            let Some(r) = self.stores[h.si].record(h.t) else {
                continue;
            };
            let k = (r.expr.to_owned(), reading_key(r.reading));
            let gi = *by_key.entry(k).or_insert_with(|| {
                groups.push(Group {
                    headword: r.expr.to_owned(),
                    reading: r.reading.to_owned(),
                    matched: h.len,
                    gap: 0,
                    picked: None,
                    folded: false,
                    trace: h.trace.clone(),
                    pron: Vec::new(),
                    pitch: Vec::new(),
                    freqs: Vec::new(),
                    parts: Vec::new(),
                    forms: Vec::new(),
                });
                members.push(Vec::new());
                how.push((h.how, h.by_reading));
                groups.len() - 1
            });
            members[gi].push((h.si, h.t, r.order));
        }
        // The list to sort by: the chosen one if it is Japanese, else the
        // first Japanese one.
        let sort_list = self
            .freq_sort
            .filter(|&si| self.stores[si].lang == Lang::Ja)
            .or_else(|| {
                (0..self.stores.len())
                    .find(|&si| self.stores[si].lang == Lang::Ja && self.stores[si].meta.has_freq())
            });
        // With no list chosen, the bundled Jiten Novel ranks (by headword,
        // or by reading for a kana word).
        let rank: Vec<i64> = groups
            .iter()
            .map(|g| {
                let listed = sort_list.and_then(|si| {
                    let key = xxh64::key(&g.headword);
                    self.freq_in(si, Lang::Ja, &g.headword, key, None, &g.reading)
                });
                match listed {
                    Some(b) => b.values.iter().map(|v| v.value as i64).min(),
                    None if sort_list.is_none() => {
                        hanstat_analysis::japanese::jiten_rank_for_headword(&g.headword)
                            .map(i64::from)
                    }
                    None => None,
                }
                .unwrap_or(i64::MAX)
            })
            .collect();
        let any_fit = hint.is_some_and(|x| groups.iter().any(|g| x.fits(g)));
        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(|&i| {
            let first = members[i]
                .iter()
                .map(|m| (m.0, m.2))
                .min()
                .unwrap_or((usize::MAX, u64::MAX));
            let score = members[i]
                .iter()
                .filter_map(|&(si, t, _)| self.stores[si].record(t).map(|r| r.score))
                .max()
                .unwrap_or(0);
            let (h, by_reading) = how[i];
            // The book's analysis first: its word, then its reading.
            let fits = hint.is_some_and(|x| x.fits(&groups[i]));
            let reads = fits
                && hint.is_some_and(|x| {
                    !x.reading.is_empty() && ja::to_hiragana(&groups[i].reading) == x.reading
                });
            // Kana text that matched a headword written in kanji by its
            // reading is a weaker match than one written as the text is
            // (した: する before 下).
            let weak = by_reading
                && groups[i]
                    .headword
                    .chars()
                    .any(|c| !hanstat_reading_core::chars::is_kana(c));
            // Among weak matches the commoner word first (きた: 来る before
            // 北); otherwise fewer endings first, as Yomitan orders.
            let trace = groups[i].trace.len() as i64;
            let (a, b) = if weak {
                (rank[i], trace)
            } else {
                (trace, rank[i])
            };
            // A longer match found only by reading or another script
            // (ものは: もの派) does not beat the analysis's word.
            let doubtful = any_fit
                && !fits
                && (weak || h.variant || h.emphatic || hint.is_some_and(|x| x.inner));
            (
                doubtful,
                std::cmp::Reverse(groups[i].matched),
                !fits,
                !reads,
                h.emphatic,
                h.variant,
                weak,
                a,
                b,
                (by_reading, first.0, std::cmp::Reverse(score), first.1),
            )
        });
        order.truncate(max_groups);
        let mut out = Vec::with_capacity(order.len());
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs_in(Lang::Ja, &g.headword, &g.reading);
            g.pitch = self.pitch(&g.headword, &g.reading);
            g.parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }
        Lookup { text, groups: out }
    }

    /// The Japanese terms `form` (`len` characters of the text) may be
    /// inflected from, added to `found` (each term once).
    #[allow(clippy::too_many_arguments)]
    fn ja_probe(
        &mut self,
        form: &str,
        len: usize,
        how: JaHow,
        stores: &[usize],
        found: &mut Vec<JaHit>,
        seen: &mut HashSet<(usize, u64)>,
        suru: &mut HashMap<(usize, u64), bool>,
        buf: &mut Vec<(TermRef, bool)>,
    ) {
        for cand in ja::deinflect(form) {
            let key = xxh64::key(&cand.text);
            let clen = cand.text.chars().count();
            for &si in stores {
                if clen > self.stores[si].meta.max_len as usize {
                    continue;
                }
                buf.clear();
                self.stores[si].terms_or_reading(&cand.text, key, buf);
                for &(t, by_reading) in buf.iter() {
                    if seen.contains(&(si, t.offset)) {
                        continue;
                    }
                    let Some(r) = self.stores[si].record(t) else {
                        continue;
                    };
                    let mut flags = ja::term_flags(r.rules);
                    if cand.cls & ja::class::VSN != 0 && flags & ja::class::VSN == 0 {
                        let (tags, slot) = (r.def_tags.to_owned(), r.slot);
                        let is_suru = *suru.entry((si, t.offset)).or_insert_with(|| {
                            tags.split_whitespace().any(|t| t == "vs")
                                || self.stores[si].glossary(slot).is_ok_and(|g| {
                                    g.contains("\"code\":\"vs\"") || g.contains("\"code\": \"vs\"")
                                })
                        });
                        if is_suru {
                            flags |= ja::class::VSN;
                        }
                    }
                    if cand.accepts(flags) {
                        seen.insert((si, t.offset));
                        found.push(JaHit {
                            si,
                            t,
                            len,
                            by_reading,
                            how,
                            trace: cand.trace.clone(),
                        });
                    }
                }
            }
        }
    }

    /// The glossary in `slot` of the loaded dictionary `dict` (an index
    /// into [`Engine::dicts`]): its JSON array of definitions.
    pub fn glossary(&mut self, dict: usize, slot: u32) -> Option<String> {
        self.stores.get_mut(dict)?.glossary(slot).ok()
    }

    /// A Korean headword's pronunciations, from every pronunciation
    /// dictionary, each once.
    pub fn pron(&self, headword: &str) -> Vec<String> {
        let key = xxh64::key(headword);
        let mut out: Vec<String> = Vec::new();
        for s in self
            .stores
            .iter()
            .filter(|s| s.lang == Lang::Ko && s.meta.has_pron())
        {
            for f in s.freq(headword, key) {
                if !out.contains(&f.display) {
                    out.push(f.display);
                }
            }
        }
        out
    }

    /// The kanji `c` in every kanji dictionary that has it, in list order:
    /// (index into [`Engine::dicts`], its entry).
    pub fn kanji(&self, c: char) -> Vec<(usize, super::store::KanjiEntry)> {
        self.stores
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.kanji(c).map(|k| (i, k)))
            .collect()
    }

    /// A Japanese word's pitch accents (downstep positions), from the first
    /// pitch dictionary in list order that has it with this reading. Kana
    /// script is folded (ヒト and ひと read alike).
    pub fn pitch(&self, headword: &str, reading: &str) -> Vec<u8> {
        let key = xxh64::key(headword);
        let want = ja::to_hiragana(if reading.is_empty() {
            headword
        } else {
            reading
        });
        for s in self
            .stores
            .iter()
            .filter(|s| s.lang == Lang::Ja && s.meta.has_pitch())
        {
            for f in s.freq(headword, key) {
                let read = if f.reading.is_empty() {
                    headword
                } else {
                    &f.reading
                };
                if ja::to_hiragana(read) != want {
                    continue;
                }
                let out: Vec<u8> = f
                    .display
                    .split(',')
                    .filter_map(|p| p.trim().parse().ok())
                    .collect();
                if !out.is_empty() {
                    return out;
                }
            }
        }
        Vec::new()
    }

    fn freq_in(
        &self,
        si: usize,
        lang: Lang,
        headword: &str,
        headword_key: u64,
        folded: Option<(&str, u64)>,
        reading: &str,
    ) -> Option<FreqBadge> {
        let s = &self.stores[si];
        // Each language's lists for its own headwords.
        if !s.meta.has_freq() || s.lang != lang {
            return None;
        }
        let norm = |s: &str| {
            let k = reading_key(s);
            if lang == Lang::Ja {
                ja::to_hiragana(&k)
            } else {
                k
            }
        };
        let target_key = norm(reading);
        let headword_key_ja = (lang == Lang::Ja && target_key.is_empty()).then(|| norm(headword));
        let keep = |v: Vec<Freq>| -> Vec<Freq> {
            v.into_iter()
                .filter(|f| {
                    if f.reading.is_empty() || f.reading == reading {
                        return true;
                    }
                    if !target_key.is_empty() {
                        return norm(&f.reading) == target_key;
                    }
                    headword_key_ja
                        .as_deref()
                        .is_some_and(|hk| norm(&f.reading) == hk)
                })
                .collect()
        };
        // Rank lists: lower is more frequent; occurrence counts: higher.
        let occurrences = s.meta.frequency_mode.as_deref() == Some("occurrence-based");
        let best = |v: &[Freq]| -> Option<i64> {
            let it = v.iter().map(|f| f.value as i64);
            if occurrences {
                it.max().map(|x| -x)
            } else {
                it.min()
            }
        };
        let mut values = keep(s.freq(headword, headword_key));
        let mut is_fold = false;
        if let Some((simp_str, simp_key)) = folded {
            let simp = keep(s.freq(simp_str, simp_key));
            let better = match (best(&values), best(&simp)) {
                (None, Some(_)) => true,
                (Some(a), Some(b)) => b < a,
                _ => false,
            };
            if better {
                values = simp;
                is_fold = true;
            }
        }
        (!values.is_empty()).then_some(FreqBadge {
            dict: si,
            values,
            folded: is_fold,
        })
    }

    /// A headword's frequencies in every frequency list. A Traditional
    /// headword also gets its Simplified form's, and the more frequent of the
    /// two is shown: lists made from Simplified text rank the rare
    /// Traditional spelling low (時 136,904th in Danmei, 时 near the top).
    pub fn freqs(&self, headword: &str, reading: &str) -> Vec<FreqBadge> {
        let lang = if headword.chars().next().is_some_and(hangul::is_hangul) {
            Lang::Ko
        } else {
            Lang::Zh
        };
        self.freqs_in(lang, headword, reading)
    }

    /// Whether any loaded dictionary for `lang` carries frequency metadata.
    pub fn has_freq_for(&self, lang: Lang) -> bool {
        self.stores
            .iter()
            .any(|s| s.lang == lang && s.meta.has_freq())
    }

    /// A headword's frequencies in every frequency list of `lang`.
    pub fn freqs_in(&self, lang: Lang, headword: &str, reading: &str) -> Vec<FreqBadge> {
        if lang == Lang::Ja {
            let key = xxh64::key(headword);
            return (0..self.stores.len())
                .filter_map(|si| self.freq_in(si, lang, headword, key, None, reading))
                .collect();
        }
        let headword_key = xxh64::key(headword);
        let folded = hanstat_reading_core::script::fold_t2s(headword);
        let folded_ref = (folded != headword).then(|| (folded.as_str(), xxh64::key(&folded)));
        let mut out = Vec::new();
        for si in 0..self.stores.len() {
            if let Some(badge) = self.freq_in(si, lang, headword, headword_key, folded_ref, reading)
            {
                out.push(badge);
            }
        }
        out
    }
}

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
/// Characters read for English, German, and French lookups (covering long
/// German compounds and multi-word expressions).
const LATIN_MAX_SCAN: usize = 64;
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
    /// The word this defines, if not the group's own: the one before it only
    /// says "active of baca", and this is what baca means. `json` begins with
    /// that word ([`super::gloss::with_base_word`]).
    pub base: Option<String>,
}

/// A frequency list's ranks for a group's headword.
#[derive(Clone, Debug)]
pub struct FreqBadge {
    pub dict: usize,
    pub values: Vec<Freq>,
    /// Found under the Simplified form of a Traditional headword.
    pub folded: bool,
}

/// Grammatical gender extracted from European dictionary tags (`der`/`die`/`das`, `le`/`la`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GrammaticalGender {
    Masculine,
    Feminine,
    Neuter,
    MasculineFeminine,
}

impl GrammaticalGender {
    /// Definite article badge for the language (`der`/`die`/`das` in German, `le`/`la` in French, `el`/`la` in Spanish).
    pub const fn article(self, lang: Lang) -> Option<&'static str> {
        match (lang, self) {
            (Lang::De, Self::Masculine) => Some("der"),
            (Lang::De, Self::Feminine) => Some("die"),
            (Lang::De, Self::Neuter) => Some("das"),
            (Lang::De, Self::MasculineFeminine) => Some("der/die"),
            (Lang::Fr, Self::Masculine) => Some("le"),
            (Lang::Fr, Self::Feminine) => Some("la"),
            (Lang::Fr, Self::MasculineFeminine) => Some("le/la"),
            (Lang::Es, Self::Masculine) => Some("el"),
            (Lang::Es, Self::Feminine) => Some("la"),
            (Lang::Es, Self::MasculineFeminine) => Some("el/la"),
            _ => None,
        }
    }

    /// Short grammatical abbreviation (`m.`, `f.`, `n.`, `m./f.`).
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Masculine => "m.",
            Self::Feminine => "f.",
            Self::Neuter => "n.",
            Self::MasculineFeminine => "m./f.",
        }
    }
}

/// Extract grammatical gender from Yomitan/Kaikki tags (`def_tags`, `term_tags`) or
/// opening glossary markers (`m`, `f`, `n`, `masc`, `fem`, `neut`, `der`/`die`/`das`).
pub fn extract_gender(lang: Lang, parts: &[Part]) -> Option<GrammaticalGender> {
    if !matches!(lang, Lang::De | Lang::Fr | Lang::Es) {
        return None;
    }
    let mut m = false;
    let mut f = false;
    let mut n = false;
    for part in parts {
        for g in &part.glossaries {
            for src in [&g.def_tags, &g.term_tags] {
                let mut bare_n_count = 0usize;
                let mut saw_explicit_pos = false;
                for raw in
                    src.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '/')
                {
                    match raw.trim().to_ascii_lowercase().as_str() {
                        "noun" | "subst" | "substantiv" => saw_explicit_pos = true,
                        "m" | "m." | "masc" | "masc." | "masculine" | "nm" | "n-m" | "der" => {
                            m = true;
                        }
                        "f" | "f." | "fem" | "fem." | "feminine" | "nf" | "n-f" | "die" => {
                            f = true;
                        }
                        "n." | "neut" | "neut." | "neuter" | "nn" | "n-n" | "das"
                            if lang == Lang::De =>
                        {
                            n = true;
                        }
                        "n" if lang == Lang::De => {
                            bare_n_count += 1;
                        }
                        "mf" | "m/f" | "m./f." => {
                            m = true;
                            f = true;
                        }
                        _ => {}
                    }
                }
                // Bare `"n"` is ambiguous between POS "noun" (`"n m"`) and neuter gender
                // (`"n n"` or `"noun n"`): treat it as neuter when repeated or after explicit noun tag.
                if lang == Lang::De
                    && !m
                    && !f
                    && (bare_n_count >= 2 || (bare_n_count == 1 && saw_explicit_pos))
                {
                    n = true;
                }
            }
        }
    }
    match (m, f, n) {
        (true, true, false) => Some(GrammaticalGender::MasculineFeminine),
        (true, false, false) => Some(GrammaticalGender::Masculine),
        (false, true, false) => Some(GrammaticalGender::Feminine),
        (false, false, true) => Some(GrammaticalGender::Neuter),
        _ => None,
    }
}

/// [`Group::trace_note`] of an entry for one part of a German compound.
const COMPOUND_PART: &str = "compound part";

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
    /// Matched only once the text was folded to Simplified (or Traditional)
    /// or case-folded / orthographic fallback.
    pub folded: bool,
    /// Korean, Japanese, and European: the endings taken off to reach the headword,
    /// outermost first (먹었어요: -아/어요, -았/었-; 食べなかった: past,
    /// negative). Empty: matched as written.
    pub trace: Vec<&'static str>,
    /// Optional custom trace chip for multi-span or compound matches
    /// (e.g. `"separable verb: ruft … an"`, `"phrasal verb: picked … up"`,
    /// `"compound: Krankenhaus + Aufenthalt"`).
    pub trace_note: Option<String>,
    /// Byte spans in the source sentence/paragraph for multi-span matches
    /// (German separable verbs, English phrasal verbs, French discontinuous forms).
    /// Empty for single-span lookups.
    pub extra_spans: Vec<std::ops::Range<usize>>,
    /// Grammatical gender badge (`der`/`die`/`das`, `le`/`la`) when known.
    pub gender: Option<GrammaticalGender>,
    /// German compound constituents when decomposed (`["Krankenhaus", "Aufenthalt"]`).
    pub compound_parts: Vec<String>,
    /// Pronunciations (IPA), from the pronunciation dictionaries.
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
    /// apart or doubled was found, a multi-span/compound trace note, or the
    /// Korean/Japanese/European deinflection chain.
    pub fn trace_labels(&self, text: &str) -> Vec<String> {
        if let Some(note) = &self.trace_note {
            return vec![note.clone()];
        }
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

/// What a popup entry goes by outside the dictionary ([`Group::marked_as`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkedAs {
    /// The word the book's counts and highlights know it by: marked known,
    /// counted, kept in the history.
    pub word: String,
    /// The same for a vocabulary that counts every form apart: the form the
    /// text has, or `word` when it is written as in the dictionary.
    pub form: String,
    /// The matched text as the book writes it (forced names, the cloze).
    pub written: String,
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

    /// Without the words no dictionary has ([`Group::unlisted`]), unless
    /// there is nothing else.
    pub fn without_unlisted(self: Arc<Self>) -> Arc<Self> {
        let unlisted = self.groups.iter().filter(|g| g.is_unlisted()).count();
        if unlisted == 0 || unlisted == self.groups.len() {
            return self;
        }
        let mut l = Arc::unwrap_or_clone(self);
        l.groups.retain(|g| !g.is_unlisted());
        Arc::new(l)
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
            trace_note: None,
            extra_spans: Vec::new(),
            gender: None,
            compound_parts: Vec::new(),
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

    /// What this entry, found for `text` in `lang`, is marked known as, on
    /// every platform. `hint`: the book's analysis of the Japanese word
    /// there; `word_key`: the analysis key of a Japanese word that is one
    /// word.
    ///
    /// Chinese: as the book writes it. Japanese: the analysis key of the
    /// word at the pointer when the entry is that word, else the headword's
    /// own (一緒に has none: the headword). Others: the headword, their
    /// dictionary form (뽀뽀했다 → 뽀뽀하다).
    pub fn marked_as(
        &self,
        text: &str,
        lang: Lang,
        hint: Option<&JaHint>,
        word_key: impl Fn(&str) -> Option<String>,
    ) -> MarkedAs {
        let written = self.book_word(text);
        if lang == Lang::Zh || self.headword.is_empty() {
            return MarkedAs {
                word: written.clone(),
                form: written.clone(),
                written,
            };
        }
        let word = if lang == Lang::Ja {
            let same = |h: &&JaHint| {
                if self.is_unlisted() {
                    h.plain && !h.inner && self.matched == h.len
                } else {
                    h.fits(self)
                }
            };
            hint.filter(same)
                .map(|h| h.key.clone())
                .or_else(|| word_key(&self.headword))
                .unwrap_or_else(|| self.headword.clone())
        } else {
            self.headword.clone()
        };
        let form = match lang {
            Lang::Ja if self.trace.is_empty() => word.clone(),
            Lang::Ja => written.clone(),
            // 바다에서 and contracted pronouns (내 → 나, 난 → 나, 우린 → 우리,
            // 바단 → 바다) are noun/pronoun + particle, not separate forms;
            // only conjugated predicates split by surface form when
            // `match_word_forms` is off (matching `highlight_korean_morphemes`).
            Lang::Ko
                if !word.ends_with('다')
                    || written.starts_with(&word)
                    || (!self.trace.is_empty()
                        && self.trace.iter().all(|t| t.ends_with("(contracted)"))) =>
            {
                word.clone()
            }
            Lang::Ko => written.clone(),
            // A verb written apart, a phrase, a compound's part.
            _ if self.extra_spans.len() > 1
                || word.contains(char::is_whitespace)
                || self.trace_note.as_deref() == Some(COMPOUND_PART) =>
            {
                word.clone()
            }
            _ => hanstat_reading_core::vocab::european_form_key(lang, &written, &word),
        };
        MarkedAs {
            word,
            form,
            written,
        }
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
    /// The language whose lookups it serves ([`Store::lang`]).
    pub lang: Lang,
    /// Gloss/definition language inferred from `targetLanguage` or bilingual title pairs
    /// (`wty-de-en` → `Some(Lang::En)`, `wty-de-de` → `Some(Lang::De)`).
    pub target_lang: Option<Lang>,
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
    /// Characters a Latin-script lookup reads, per language.
    latin_longest: hanstat_reading_core::lang::PerLang<usize>,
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
            latin_longest: hanstat_reading_core::lang::PerLang::default(),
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
                Ok(mut s) => {
                    if let Some(lang) = entry.lang {
                        s.lang = lang;
                    }
                    e.dicts.push(DictInfo {
                        id: entry.id.clone(),
                        title: s.meta.title.clone(),
                        styles: s.meta.styles.clone(),
                        has_freq: s.meta.has_freq(),
                        lang: s.lang,
                        target_lang: s.meta.target_lang(),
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
        for l in Lang::ALL.into_iter().filter(|l| l.is_latin()) {
            e.latin_longest[l] = longest(l).min(LATIN_MAX_SCAN);
        }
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
    /// Hangul; Latin (`En`/`De`/`Fr`) if the open book is Latin and the text
    /// begins with Latin letters; Japanese if a Japanese dictionary is loaded
    /// and the book is Japanese, the text has kana near its start, or no
    /// Chinese dictionary is loaded; else Chinese.
    pub fn lang_of(&self, text: &str) -> Lang {
        let first = text.chars().next();
        if first.is_some_and(hangul::is_hangul) {
            return Lang::Ko;
        }
        if self.book_lang.is_latin()
            && first.is_some_and(|c| {
                c.is_alphabetic()
                    && !hanstat_reading_core::chars::is_han(c)
                    && !hanstat_reading_core::chars::is_kana(c)
            })
        {
            return self.book_lang;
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
            l if l.is_latin() && self.latin_longest[l] > 0 => LATIN_MAX_SCAN,
            _ => 0,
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
            l if l.is_latin() => self.lookup_latin_limit(l, &chars, MAX_GROUPS, false),
            _ => unreachable!(),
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
            l if l.is_latin() => self.lookup_latin_limit(l, &chars, limit, skip_form_strip),
            _ => unreachable!(),
        })
    }

    /// Fast existence check for a Latin headword across enabled dictionaries of `lang`.
    pub fn has_latin_term(&self, lang: Lang, word: &str) -> bool {
        self.stores
            .iter()
            .any(|s| s.lang == lang && s.meta.has_terms() && s.has_latin_term(word))
    }

    /// Whether at least one enabled term dictionary is loaded for `lang`.
    pub fn has_term_dicts(&self, lang: Lang) -> bool {
        self.stores
            .iter()
            .any(|s| s.lang == lang && s.meta.has_terms())
    }

    /// Whether at least one enabled Latin-script (`En`/`De`/`Fr`/`Es`) term dictionary is loaded.
    pub fn has_latin_term_dicts(&self) -> bool {
        self.stores
            .iter()
            .any(|s| s.lang.is_latin() && s.meta.has_terms())
    }

    /// Context-aware lookup for words hovered or tapped inside a dictionary popup
    /// (shared by Desktop and Android). Detects the script/language of the gloss line
    /// and owning dictionary (`target_lang`), falling back across other installed
    /// dictionaries when bilingual glosses differ from the book's language.
    /// Returns `(lookup, resolved_lang)` without permanently mutating `self.book_lang`.
    #[allow(clippy::too_many_arguments)]
    pub fn lookup_in_popup_context(
        &mut self,
        line_text: &str,
        hover_byte: usize,
        ctx: PopupLookupCtx<'_>,
        pos_hint: impl Fn(Lang, &str, usize) -> Option<u16>,
        ja_hint: impl Fn(&str) -> Option<JaHint>,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> (Arc<Lookup>, Lang) {
        let empty = |lang: Lang| {
            (
                Arc::new(Lookup {
                    text: String::new(),
                    groups: Vec::new(),
                }),
                lang,
            )
        };
        if line_text.is_empty()
            || hover_byte >= line_text.len()
            || !line_text.is_char_boundary(hover_byte)
        {
            return empty(ctx.primary_lang);
        }

        let start_byte = if ctx.is_explicit_link {
            let trimmed_off = line_text[hover_byte..]
                .char_indices()
                .find(|&(_, c)| !c.is_whitespace())
                .map(|(i, _)| hover_byte + i);
            let Some(b) = trimmed_off else {
                return empty(ctx.primary_lang);
            };
            b
        } else {
            hover_byte
        };

        let Some(first) = line_text[start_byte..].chars().next() else {
            return empty(ctx.primary_lang);
        };
        if first.is_whitespace() {
            return empty(ctx.primary_lang);
        }

        let source_dict: Option<(Lang, Option<Lang>)> = ctx
            .source_dict_idx
            .and_then(|idx| self.dicts.get(idx))
            .or_else(|| {
                ctx.source_dict_id
                    .and_then(|id| self.dicts.iter().find(|d| d.id == id))
            })
            .map(|d| (d.lang, d.target_lang));

        let limit = max_groups.clamp(1, MAX_GROUPS);

        // 1a. Hyphenated Korean grammar ending (e.g. "-으면", "-었-", "-(으)면", "-아/어요")
        if first == '-' {
            let slice = line_text[start_byte..].trim();
            if slice.chars().any(hangul::is_hangul) {
                if !self.has_term_dicts(Lang::Ko) {
                    return empty(Lang::Ko);
                }
                let found = self.lookup_korean_ending_label(slice, limit, skip_form_strip);
                return (found, Lang::Ko);
            }
        }

        // 1. Hangul -> Korean
        if hangul::is_hangul(first) {
            if !self.has_term_dicts(Lang::Ko) {
                return empty(Lang::Ko);
            }
            let slice = &line_text[start_byte..];
            let chars: Vec<char> = slice.chars().take(self.ko_longest.max(1)).collect();
            let found = Arc::new(self.lookup_ko_limit(&chars, limit, skip_form_strip));
            return (found, Lang::Ko);
        }

        // 2. Kana -> Japanese
        if hanstat_reading_core::chars::is_kana(first) {
            if !self.has_term_dicts(Lang::Ja) {
                return empty(Lang::Ja);
            }
            let slice = &line_text[start_byte..];
            let hint = ja_hint(slice);
            let chars: Vec<char> = slice.chars().take(self.ja_longest.max(1)).collect();
            let found =
                Arc::new(self.lookup_ja_limit(&chars, limit, skip_form_strip, hint.as_ref()));
            return (found, Lang::Ja);
        }

        // 3. Han -> Chinese / Japanese (prefer book/dict language or nearby kana, fallback to the other if installed)
        if hanstat_reading_core::chars::is_han(first) {
            let slice = &line_text[start_byte..];
            let nearby_kana = slice
                .chars()
                .take(4)
                .any(hanstat_reading_core::chars::is_kana);
            let prefer_ja = nearby_kana
                || ctx.primary_lang == Lang::Ja
                || source_dict.is_some_and(|(src, tgt)| {
                    (ctx.is_explicit_link && src == Lang::Ja)
                        || (!ctx.is_explicit_link && tgt == Some(Lang::Ja))
                })
                || !self.has_term_dicts(Lang::Zh);
            let order = if prefer_ja {
                [Lang::Ja, Lang::Zh]
            } else {
                [Lang::Zh, Lang::Ja]
            };
            for cand in order {
                if !self.has_term_dicts(cand) {
                    continue;
                }
                let found = match cand {
                    Lang::Ja => {
                        let hint = ja_hint(slice);
                        let chars: Vec<char> = slice.chars().take(self.ja_longest.max(1)).collect();
                        Arc::new(self.lookup_ja_limit(
                            &chars,
                            limit,
                            skip_form_strip,
                            hint.as_ref(),
                        ))
                    }
                    Lang::Zh => {
                        let chars: Vec<char> = slice.chars().take(self.longest.max(1)).collect();
                        Arc::new(self.lookup_uncached_min(&chars, 1, limit, skip_form_strip))
                    }
                    _ => continue,
                };
                if !found.groups.is_empty() {
                    return (found, cand);
                }
            }
            return empty(order[0]);
        }

        // 4. Latin letters -> ordered candidate probing with bilingual gloss fallback
        if first.is_alphabetic() {
            let mut installed = Vec::new();
            for l in Lang::ALL.into_iter().filter(|l| l.is_latin()) {
                if self.has_term_dicts(l) {
                    installed.push(l);
                }
            }
            if installed.is_empty() {
                return empty(ctx.primary_lang);
            }

            let detected_line =
                hanstat_reading_core::extract::latin_detect::detect_latin_lang(line_text);
            let spans = hanstat_reading_core::eu_morph::tokenize_latin_spans(line_text);
            let hovered_word = spans
                .iter()
                .find(|r| r.start <= start_byte && start_byte < r.end)
                .or_else(|| spans.iter().find(|r| r.start >= start_byte))
                .map(|r| &line_text[r.clone()]);
            let distinctive_word = hovered_word.and_then(distinctive_latin_word_lang);

            let mut candidates: Vec<Lang> = Vec::with_capacity(4);
            let mut push_cand = |opt: Option<Lang>| {
                if let Some(l) = opt
                    && l.is_latin()
                    && installed.contains(&l)
                    && !candidates.contains(&l)
                {
                    candidates.push(l);
                }
            };

            let source_lang = source_dict.map(|(s, _)| s);
            let target_lang = source_dict.and_then(|(_, t)| t);

            if ctx.is_explicit_link {
                // Explicit Yomitan `?query=` links point to another headword in the same dictionary.
                push_cand(source_lang);
                push_cand(Some(ctx.primary_lang));
                push_cand(distinctive_word);
                push_cand(target_lang);
                push_cand(detected_line);
            } else if ctx.is_example_line {
                // Example sentences in bilingual dicts are usually in the source language,
                // unless sentence-level detection clearly identifies a translation line.
                push_cand(detected_line);
                push_cand(distinctive_word);
                push_cand(source_lang);
                push_cand(Some(ctx.primary_lang));
                push_cand(target_lang);
            } else {
                // Normal definitions/notes: trust sentence detection & distinctive diacritics,
                // then the dictionary's gloss language (`target_lang`), then the book's language.
                push_cand(detected_line);
                push_cand(distinctive_word);
                push_cand(target_lang);
                push_cand(Some(ctx.primary_lang));
                push_cand(source_lang);
            }
            // Fallback across any remaining installed Latin dictionaries (English first).
            push_cand(Some(Lang::En));
            for l in &installed {
                push_cand(Some(*l));
            }

            let default_lang = candidates.first().copied().unwrap_or(ctx.primary_lang);
            for cand in candidates {
                let hint = pos_hint(cand, line_text, start_byte);
                let found = self.lookup_latin_in_context_hinted(
                    cand,
                    line_text,
                    start_byte,
                    hint,
                    limit,
                    skip_form_strip,
                );
                if !found.groups.is_empty() {
                    return (found, cand);
                }
            }
            return empty(default_lang);
        }

        empty(ctx.primary_lang)
    }

    /// Context-aware Latin lookup (Desktop & Android reader hover/tap):
    /// snaps `hover_byte` to the enclosing word in `sentence`, detects German
    /// separable verbs (`ruft … an`), English separable phrasal verbs (`picked … up`),
    /// French discontinuous reflexives/negations (`s'est assise`, `ne … guère`),
    /// contiguous MWEs (up to 4 words, exact or lemmatized verb), clean-room
    /// deinflection with POS filtering, exact-case priority, and German compound
    /// decomposition.
    pub fn lookup_latin_in_context(
        &mut self,
        lang: Lang,
        sentence: &str,
        hover_byte: usize,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        self.lookup_latin_in_context_hinted(
            lang,
            sentence,
            hover_byte,
            None,
            max_groups,
            skip_form_strip,
        )
    }

    /// Context-aware Latin lookup with an optional POS-tagger morph mask hint
    /// (`eu_morph::pos::VERB`, `pos::NOUN`, etc.) from the bundled UD POS tagger so
    /// ambiguous homographs (`I saw the saw`, `Il est à l'est`) rank the in-context
    /// part of speech first.
    pub fn lookup_latin_in_context_hinted(
        &mut self,
        lang: Lang,
        sentence: &str,
        hover_byte: usize,
        pos_hint: Option<u16>,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        use hanstat_reading_core::{de_split, en, es, eu_morph, fr};
        if !lang.is_latin() || sentence.is_empty() {
            return self.lookup_limit(sentence, max_groups, skip_form_strip);
        }
        let stores: Vec<usize> = (0..self.stores.len())
            .filter(|&si| self.stores[si].lang == lang && self.stores[si].meta.has_terms())
            .collect();
        if stores.is_empty() {
            return Arc::new(Lookup {
                text: String::new(),
                groups: Vec::new(),
            });
        }

        let spans = eu_morph::tokenize_latin_spans(sentence);
        let Some(tok_idx) = spans
            .iter()
            .position(|r| r.start <= hover_byte && hover_byte < r.end)
            .or_else(|| spans.iter().position(|r| r.start >= hover_byte))
        else {
            return Arc::new(Lookup {
                text: String::new(),
                groups: Vec::new(),
            });
        };

        let mut hovered_span = spans[tok_idx].clone();
        let raw_tok = &sentence[hovered_span.clone()];
        // French elision snap: if hovering inside the stem after `'` in `l'homme`
        // (and it is not a lexicalized apostrophe word like `aujourd'hui`), snap to `homme`
        // while keeping `l'` if hovering before `'`.
        let mut french_sub_word: Option<String> = None;
        if lang == Lang::Fr
            && let Some((pref, rest)) = fr::split_elision(raw_tok)
        {
            let raw_apos_end = raw_tok
                .char_indices()
                .find(|&(_, c)| matches!(c, '\'' | '\u{2019}' | '\u{02BC}'))
                .map(|(i, c)| hovered_span.start + i + c.len_utf8());
            if let Some(apos_end) = raw_apos_end {
                if hover_byte >= apos_end && apos_end < hovered_span.end {
                    french_sub_word = Some(rest);
                    hovered_span = apos_end..hovered_span.end;
                } else {
                    french_sub_word = Some(pref.to_owned());
                    hovered_span = hovered_span.start..apos_end.min(hovered_span.end);
                }
            }
        }

        let mut state = LatinProbeState {
            stores_idx: stores.clone(),
            pos_hint,
            by_key: HashMap::new(),
            groups: Vec::new(),
            members: Vec::new(),
            rank_keys: Vec::new(),
            seen_terms: HashSet::new(),
            gloss_cache: HashMap::new(),
            buf: Vec::new(),
        };
        let mut found_direct = false;

        // 1. Discontinuous multi-span expressions (German separable verbs, English phrasal verbs, French reflexives/negation)
        let full_tok_span = spans[tok_idx].clone();
        match lang {
            Lang::De => {
                if let Some(m) =
                    de_split::find_separable_verb_at(sentence, full_tok_span.clone(), |w| {
                        stores.iter().any(|&si| self.stores[si].has_latin_lemma(w))
                    })
                {
                    let matched_c = sentence[hovered_span.clone()].chars().count();
                    let mut spans_pair = vec![m.verb_span.clone(), m.particle_span.clone()];
                    spans_pair.sort_by_key(|r| r.start);
                    state.probe(
                        &mut self.stores,
                        &m.lemma,
                        eu_morph::pos::VERB,
                        matched_c,
                        0,
                        false,
                        Vec::new(),
                        Some(m.trace),
                        spans_pair,
                        None,
                    );
                }
            }
            Lang::En => {
                if let Some(m) = en::find_phrasal_verb(sentence, full_tok_span.clone(), |w| {
                    stores.iter().any(|&si| self.stores[si].has_latin_lemma(w))
                }) {
                    let matched_c = sentence[hovered_span.clone()].chars().count();
                    let mut spans_pair = vec![m.verb_span.clone(), m.particle_span.clone()];
                    spans_pair.sort_by_key(|r| r.start);
                    state.probe(
                        &mut self.stores,
                        &m.lemma,
                        eu_morph::pos::ANY,
                        matched_c,
                        0,
                        false,
                        Vec::new(),
                        Some(m.trace),
                        spans_pair,
                        None,
                    );
                }
            }
            Lang::Fr => {
                if let Some(m) = fr::find_fr_discontinuous(sentence, full_tok_span.clone(), |w| {
                    stores.iter().any(|&si| self.stores[si].has_latin_lemma(w))
                }) {
                    let matched_c = sentence[hovered_span.clone()].chars().count();
                    let mut spans_pair = vec![m.primary_span.clone(), m.secondary_span.clone()];
                    spans_pair.sort_by_key(|r| r.start);
                    state.probe(
                        &mut self.stores,
                        &m.lemma,
                        eu_morph::pos::ANY,
                        matched_c,
                        0,
                        false,
                        Vec::new(),
                        Some(m.trace),
                        spans_pair,
                        None,
                    );
                }
            }
            Lang::Es => {
                if let Some(m) = es::find_es_discontinuous(sentence, full_tok_span.clone(), |w| {
                    stores.iter().any(|&si| self.stores[si].has_latin_lemma(w))
                }) {
                    let matched_c = sentence[hovered_span.clone()].chars().count();
                    let mut spans_pair = vec![m.primary_span.clone(), m.secondary_span.clone()];
                    spans_pair.sort_by_key(|r| r.start);
                    state.probe(
                        &mut self.stores,
                        &m.lemma,
                        eu_morph::pos::ANY,
                        matched_c,
                        0,
                        false,
                        Vec::new(),
                        Some(m.trace),
                        spans_pair,
                        None,
                    );
                }
            }
            _ => {}
        }

        // 2. Contiguous MWE window (2..=4 words starting at `tok_idx`, exact + lemmatized position-0 verb)
        let max_w = (spans.len() - tok_idx).min(4);
        for wlen in (2..=max_w).rev() {
            let end_byte = spans[tok_idx + wlen - 1].end;
            let between = &sentence[spans[tok_idx].start..end_byte];
            if between
                .chars()
                .any(|c| matches!(c, '.' | '!' | '?' | ';' | ':' | ',' | '\n' | '—' | '–'))
            {
                continue;
            }
            let matched_c = between.chars().count();
            let mwe_range = spans[tok_idx].start..end_byte;
            let mwe_span = vec![mwe_range];
            // Exact phrase
            state.probe(
                &mut self.stores,
                between,
                eu_morph::pos::ANY,
                matched_c,
                1,
                false,
                Vec::new(),
                None,
                mwe_span.clone(),
                None,
            );
            // Lemmatized first word + rest of phrase (`gave up` → `give up`, `rendit compte` → `rendre compte`,
            // `bertanggung jawab` → `tanggung jawab`)
            let first_word = &sentence[spans[tok_idx].clone()];
            let rest_words: Vec<String> = spans[tok_idx + 1..tok_idx + wlen]
                .iter()
                .map(|r| eu_morph::normalize_apostrophes(&sentence[r.clone()]).to_lowercase())
                .collect();
            let rest_phrase = rest_words.join(" ");
            let first_cands = deinflect_for_lang(lang, first_word);
            for c in first_cands.iter().take(6) {
                if c.trace.is_empty() || c.fallback {
                    continue;
                }
                let lemma_phrase = format!("{} {rest_phrase}", c.text);
                state.probe(
                    &mut self.stores,
                    &lemma_phrase,
                    eu_morph::pos::ANY,
                    matched_c,
                    1,
                    false,
                    c.trace.clone(),
                    None,
                    mwe_span.clone(),
                    None,
                );
            }
            // Also reduce the LAST word of the phrase (crucial for Indonesian enclitics/particles
            // on compounds like `rumah sakitnya` → `rumah sakit`, `orang tuaku` → `orang tua`,
            // `tanggung jawabnya` → `tanggung jawab`, and both ends for `bertanggung jawabnya` → `tanggung jawab`).
            let last_word = &sentence[spans[tok_idx + wlen - 1].clone()];
            let last_cands = deinflect_for_lang(lang, last_word);
            let prefix_words: String = spans[tok_idx..tok_idx + wlen - 1]
                .iter()
                .map(|r| eu_morph::normalize_apostrophes(&sentence[r.clone()]).to_lowercase())
                .collect::<Vec<_>>()
                .join(" ");
            for lc in last_cands.iter().take(4) {
                if lc.trace.is_empty() || lc.fallback {
                    continue;
                }
                let last_lemma_phrase = format!("{prefix_words} {}", lc.text);
                state.probe(
                    &mut self.stores,
                    &last_lemma_phrase,
                    eu_morph::pos::ANY,
                    matched_c,
                    1,
                    false,
                    lc.trace.clone(),
                    None,
                    mwe_span.clone(),
                    None,
                );
                if lang == Lang::Id && wlen == 2 {
                    for fc in first_cands.iter().take(4) {
                        if fc.trace.is_empty() || fc.fallback {
                            continue;
                        }
                        let both_phrase = format!("{} {}", fc.text, lc.text);
                        let mut tr = lc.trace.clone();
                        for &t in &fc.trace {
                            if !tr.contains(&t) {
                                tr.push(t);
                            }
                        }
                        state.probe(
                            &mut self.stores,
                            &both_phrase,
                            eu_morph::pos::ANY,
                            matched_c,
                            1,
                            false,
                            tr,
                            None,
                            mwe_span.clone(),
                            None,
                        );
                    }
                }
            }
        }

        // 3. Single-word deinflection on hovered word (plus French apostrophe subword if snapped)
        let hovered_word = french_sub_word
            .as_deref()
            .unwrap_or(&sentence[hovered_span.clone()]);
        let hovered_chars = hovered_word.chars().count();
        let single_span = vec![hovered_span.clone()];
        let mut dict_redirects: Vec<(String, Option<String>)> = Vec::new();
        for cand in deinflect_for_lang(lang, hovered_word) {
            let collect = cand.trace.is_empty() && !cand.fallback;
            found_direct |= state.probe(
                &mut self.stores,
                &cand.text,
                cand.pos_mask,
                hovered_chars,
                2,
                cand.fallback,
                cand.trace,
                None,
                single_span.clone(),
                collect.then_some(&mut dict_redirects),
            );
        }
        // If French elided token had a lexicalized full form (`aujourd'hui`, `d'accord`), also probe full token
        if french_sub_word.is_some() {
            let full_span = vec![full_tok_span.clone()];
            for cand in deinflect_for_lang(lang, raw_tok).into_iter().take(3) {
                found_direct |= state.probe(
                    &mut self.stores,
                    &cand.text,
                    cand.pos_mask,
                    raw_tok.chars().count(),
                    1,
                    cand.fallback,
                    cand.trace,
                    None,
                    full_span.clone(),
                    None,
                );
            }
        }

        // 3b. Follow Yomitan dictionary deinflection redirects (`[["Kaktus", ["plural"]]]`)
        // when direct + morphological deinflection found no real lemma (up to 2 hops).
        if !found_direct && !dict_redirects.is_empty() {
            let mut visited: HashSet<String> = HashSet::new();
            visited.insert(eu_morph::normalize_apostrophes(hovered_word).to_lowercase());
            let mut frontier = dict_redirects;
            for _hop in 0..2 {
                let mut next_frontier: Vec<(String, Option<String>)> = Vec::new();
                for (target, reason) in frontier {
                    let norm_target = eu_morph::normalize_apostrophes(&target).to_lowercase();
                    if !visited.insert(norm_target) {
                        continue;
                    }
                    let note = match reason.as_deref() {
                        Some(r) if !r.is_empty() && r.chars().count() <= 28 => Some(r.to_owned()),
                        _ => Some("inflected form".to_owned()),
                    };
                    found_direct |= state.probe(
                        &mut self.stores,
                        &target,
                        eu_morph::pos::ANY,
                        hovered_chars,
                        2,
                        false,
                        Vec::new(),
                        note,
                        single_span.clone(),
                        Some(&mut next_frontier),
                    );
                }
                if found_direct || next_frontier.is_empty() {
                    break;
                }
                frontier = next_frontier;
            }
        }

        // 4. German DP compound decomposition fallback when direct/deinflected lookup found nothing
        let mut compound_header: Option<Group> = None;
        if lang == Lang::De
            && !found_direct
            && hovered_chars >= hanstat_reading_core::de_compound::MIN_COMPOUND_CHARS
            && let Some(parts) =
                hanstat_reading_core::de_compound::split_compound(hovered_word, |w| {
                    stores.iter().any(|&si| self.stores[si].has_latin_lemma(w))
                })
        {
            let mut hdr = Group::unlisted(hovered_word);
            hdr.trace_note = Some(format!("compound: {}", parts.join(" + ")));
            hdr.compound_parts = parts.clone();
            hdr.extra_spans = single_span.clone();
            compound_header = Some(hdr);
            for part in &parts {
                state.probe(
                    &mut self.stores,
                    part,
                    eu_morph::pos::ANY,
                    hovered_chars,
                    3,
                    false,
                    Vec::new(),
                    Some(COMPOUND_PART.to_owned()),
                    single_span.clone(),
                    None,
                );
            }
        }

        // Sort matched groups: tier → non-fallback → lemma before non-lemma → POS match → shorter trace → exact-case → dict order
        let LatinProbeState {
            groups,
            mut members,
            rank_keys,
            gloss_cache,
            ..
        } = state;
        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(|&i| {
            let first = members[i]
                .iter()
                .map(|m| (m.0, m.2))
                .min()
                .unwrap_or((usize::MAX, u64::MAX));
            (rank_keys[i], first.0, first.1)
        });
        let limit = max_groups.clamp(1, MAX_GROUPS);
        let cap = if compound_header.is_some() {
            limit.saturating_sub(1)
        } else {
            limit
        };

        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        let mut out = Vec::with_capacity(cap + usize::from(compound_header.is_some()));
        if let Some(hdr) = compound_header {
            out.push(hdr);
        }
        let mut kept = 0usize;
        for i in order {
            if kept >= cap {
                break;
            }
            let parts = self.parts_with_cache(
                std::mem::take(&mut members[i]),
                skip_form_strip,
                Some(&gloss_cache),
            );
            if parts.is_empty() {
                continue;
            }
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs_in(lang, &g.headword, &g.reading);
            g.pron = self.pron_in(lang, &g.headword);
            g.parts = parts;
            g.forms = forms_of(&g.parts, &g.headword);
            g.gender = extract_gender(lang, &g.parts);
            self.add_base_meanings(&mut g);
            out.push(g);
            kept += 1;
        }

        Arc::new(Lookup {
            text: sentence[hovered_span.start..]
                .chars()
                .take(LATIN_MAX_SCAN)
                .collect(),
            groups: out,
        })
    }

    /// Where a dictionary only says which word this is a form of ("active of
    /// baca"), its entries for that word follow.
    fn add_base_meanings(&mut self, g: &mut Group) {
        /// One word's entries (noun, verb…) shown inside another's.
        const MAX_BASE_ENTRIES: usize = 3;
        for part in &mut g.parts {
            let mut base: Option<String> = None;
            let only_form = part.glossaries.iter().all(|gl| {
                let Some(of) = gl.json.as_deref().ok().and_then(super::gloss::form_of) else {
                    return false;
                };
                base.get_or_insert(of);
                true
            });
            let Some(base) = base.filter(|b| only_form && *b != g.headword) else {
                continue;
            };
            let mut found = Vec::new();
            self.stores[part.dict].terms_latin(&base, xxh64::key(&base), &mut found);
            let terms: Vec<(usize, TermRef, u64)> = found
                .into_iter()
                .filter(|(_, folded)| !folded)
                .filter_map(|(t, _)| {
                    let r = self.stores[part.dict].record(t)?;
                    (!r.is_non_lemma()).then_some((part.dict, t, r.order))
                })
                .collect();
            let entries = self.parts(terms, true);
            for mut gl in entries
                .into_iter()
                .flat_map(|p| p.glossaries)
                .take(MAX_BASE_ENTRIES)
            {
                if let Ok(json) = &mut gl.json {
                    *json = super::gloss::with_base_word(json, &base);
                }
                gl.base = Some(base.clone());
                part.glossaries.push(gl);
            }
        }
    }

    /// Latin-script lookup starting at offset 0 of `chars` (delegates to full E2 engine).
    fn lookup_latin_limit(
        &mut self,
        lang: Lang,
        chars: &[char],
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Lookup {
        let text: String = chars.iter().collect();
        (*self.lookup_latin_in_context(lang, &text, 0, max_groups, skip_form_strip)).clone()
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
    ///
    /// Of the entries covering as much text the lemma's comes first (볼 read
    /// as 보다: before 볼 "cheek"); a longer one stays above it (고등학교
    /// where the book's word is 고등) unless all it adds is a particle (말이
    /// for the word 말).
    pub fn lookup_korean_lemma(
        &mut self,
        text: &str,
        lemma: &str,
        len: usize,
        allow_unlisted: bool,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> (Arc<Lookup>, bool) {
        let surface = self.lookup_limit(text, max_groups, skip_form_strip);
        let mut result = (*surface).clone();
        // The word's length, as an entry's that only adds its particle.
        let covers = |g: &Group, len: usize| {
            let rest: String = text.chars().take(g.matched).skip(len).collect();
            if g.matched > len && hanstat_reading_core::knowledge::is_korean_particle(&rest) {
                len
            } else {
                g.matched
            }
        };
        if let Some(own) = result.groups.iter().find(|g| g.headword == lemma) {
            // Existing matches carry the deinflection trace from the source.
            let own = own.matched;
            result
                .groups
                .sort_by_key(|g| (std::cmp::Reverse(covers(g, own)), g.headword != lemma));
            return (Arc::new(result), true);
        }
        let dictionary = self.lookup_limit(lemma, max_groups, skip_form_strip);
        let contraction = hanstat_reading_core::ko_grammar::contraction_trace(text, len, lemma);
        let matching: Vec<_> = dictionary
            .groups
            .iter()
            .filter(|g| g.headword == lemma)
            .cloned()
            .map(|mut g| {
                g.matched = len;
                if g.trace.is_empty()
                    && let Some(label) = contraction
                {
                    g.trace.push(label);
                }
                g
            })
            .collect();
        if !matching.is_empty() {
            if result.text.chars().count() < len {
                result.text = text.chars().take(len).collect();
            }
            let at = result
                .groups
                .iter()
                .position(|g| covers(g, len) <= len)
                .unwrap_or(result.groups.len());
            result.groups.splice(at..at, matching);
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
                .position(|g| covers(g, len) < len)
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
                    trace_note: None,
                    extra_spans: Vec::new(),
                    gender: None,
                    compound_parts: Vec::new(),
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
                    self.freq_in(fs, Lang::Zh, &g.headword, hk, folded_ref, Some(&g.reading))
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
        let has_other_freq =
            self.stores.iter().enumerate().any(|(si, s)| {
                s.lang == Lang::Zh && s.meta.has_freq() && self.freq_sort != Some(si)
            });
        let mut out = Vec::with_capacity(order.len().min(max_groups));
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            if out.len() >= max_groups {
                break;
            }
            let parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            if parts.is_empty() {
                continue;
            }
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
                        self.freq_in(si, Lang::Zh, &g.headword, hk, folded_ref, Some(&g.reading))
                    };
                    if let Some(b) = badge {
                        g.freqs.push(b);
                    }
                }
            } else if let Some(b) = sort_badge {
                g.freqs.push(b);
            }
            g.parts = parts;
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }
        Lookup { text, groups: out }
    }

    /// A group's definitions: its terms (dictionary, term, place in the
    /// dictionary) in dictionary order, one part per dictionary.
    fn parts(&mut self, ms: Vec<(usize, TermRef, u64)>, skip_form_strip: bool) -> Vec<Part> {
        self.parts_with_cache(ms, skip_form_strip, None)
    }

    fn parts_with_cache(
        &mut self,
        mut ms: Vec<(usize, TermRef, u64)>,
        skip_form_strip: bool,
        gloss_cache: Option<&HashMap<(usize, u32), String>>,
    ) -> Vec<Part> {
        ms.sort_by_key(|&(si, t, order)| {
            let score = self.stores[si].record(t).map_or(0, |r| r.score);
            (si, std::cmp::Reverse(score), order)
        });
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
            let mut json = match gloss_cache.and_then(|c| c.get(&(si, slot))) {
                Some(cached) => Ok(cached.clone()),
                None => self.stores[si].glossary(slot),
            };
            // Skip Yomitan deinflection-redirect-only glossaries (`[["Kuh", ["..."]]]`),
            // which carry redirect metadata rather than displayable definitions.
            if json.as_deref().is_ok_and(is_deinflection_only_glossary) {
                continue;
            }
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
                base: None,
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
                    trace_note: None,
                    extra_spans: Vec::new(),
                    gender: None,
                    compound_parts: Vec::new(),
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
        let mut out = Vec::with_capacity(order.len().min(max_groups));
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            if out.len() >= max_groups {
                break;
            }
            let parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            if parts.is_empty() {
                continue;
            }
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs(&g.headword, &g.reading);
            g.pron = self.pron(&g.headword);
            g.parts = parts;
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }
        Lookup { text, groups: out }
    }

    /// Look up a Korean grammar label (e.g. `"-(으)면"`, `"-았/었-"`, `"-아/어요"`,
    /// `"-는 (contracted)"`) in enabled Korean dictionaries using normalized
    /// ending/particle headword queries.
    pub fn lookup_korean_ending_label(
        &mut self,
        label: &str,
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        let queries = hanstat_reading_core::ko_grammar::dict_queries_for_label(label);
        self.lookup_korean_ending(&queries, max_groups, skip_form_strip)
    }

    /// Look up a Korean grammar ending or contracted particle across enabled
    /// Korean dictionaries by probing `queries` as exact headwords (no
    /// deinflection). Hyphenated ending keys (`-으면`, `-었-`) are tried first;
    /// unhyphenated fallback keys require empty/particle rule flags so they
    /// never collide with ordinary nouns (e.g. `면` "noodle" for `-면`).
    pub fn lookup_korean_ending(
        &mut self,
        queries: &[String],
        max_groups: usize,
        skip_form_strip: bool,
    ) -> Arc<Lookup> {
        let text = queries.first().cloned().unwrap_or_default();
        if queries.is_empty() || !self.has_term_dicts(Lang::Ko) {
            return Arc::new(Lookup {
                text,
                groups: Vec::new(),
            });
        }
        let limit = max_groups.clamp(1, MAX_GROUPS);
        let has_hyphenated = queries.iter().any(|q| q.starts_with('-'));

        // (store, term, query_rank)
        let mut found: Vec<(usize, TermRef, usize)> = Vec::new();
        let mut seen: HashSet<(usize, u64)> = HashSet::new();
        let mut buf = Vec::new();

        let mut probe_keys = |keys: &[(usize, &str)], filter_non_lexical: bool| -> bool {
            let before = found.len();
            for &(qrank, q) in keys {
                let key = xxh64::key(q);
                let clen = q.chars().count();
                for (si, s) in self.stores.iter().enumerate() {
                    if s.lang != Lang::Ko || !s.meta.has_terms() || clen > s.meta.max_len as usize {
                        continue;
                    }
                    buf.clear();
                    s.terms(q, key, &mut buf);
                    for t in &buf {
                        let Some(r) = s.record(*t) else {
                            continue;
                        };
                        if filter_non_lexical {
                            let flags = ko::term_flags(r.rules);
                            // Endings and particles in KRDICT/STDICT have empty rules (or `pn` for particles).
                            let allowed = r.rules.trim().is_empty()
                                || (!has_hyphenated && (flags & ko::class::PN != 0));
                            if !allowed {
                                continue;
                            }
                        }
                        if seen.insert((si, t.offset)) {
                            found.push((si, *t, qrank));
                        }
                    }
                }
            }
            found.len() > before
        };

        if has_hyphenated {
            let hyph: Vec<(usize, &str)> = queries
                .iter()
                .enumerate()
                .filter(|(_, q)| q.starts_with('-'))
                .map(|(i, q)| (i, q.as_str()))
                .collect();
            let matched_hyphenated = probe_keys(&hyph, false);

            // Only fall back to bare keys (stripped of hyphens) if no hyphenated ending matched,
            // and filter to non-lexical (empty-rule) entries to avoid noun homographs.
            if !matched_hyphenated {
                let mut bare_owned: Vec<(usize, String)> = Vec::new();
                for (i, q) in queries.iter().enumerate() {
                    let b = q.trim_matches('-');
                    if !b.is_empty() && !bare_owned.iter().any(|(_, prev)| prev == b) {
                        bare_owned.push((i, b.to_owned()));
                    }
                }
                let bare_refs: Vec<(usize, &str)> =
                    bare_owned.iter().map(|(i, s)| (*i, s.as_str())).collect();
                probe_keys(&bare_refs, true);
            }
        } else {
            let all: Vec<(usize, &str)> = queries
                .iter()
                .enumerate()
                .map(|(i, q)| (i, q.as_str()))
                .collect();
            probe_keys(&all, true);
        }

        let mut groups: Vec<Group> = Vec::new();
        let mut by_key: HashMap<(String, String), usize> = HashMap::new();
        let mut members: Vec<Vec<(usize, TermRef, u64)>> = Vec::new();
        let mut best_rank: Vec<usize> = Vec::new();

        for (si, t, qrank) in found {
            let Some(r) = self.stores[si].record(t) else {
                continue;
            };
            let k = (r.expr.to_owned(), reading_key(r.reading));
            let gi = *by_key.entry(k).or_insert_with(|| {
                groups.push(Group {
                    headword: r.expr.to_owned(),
                    reading: r.reading.to_owned(),
                    matched: r.expr.chars().count(),
                    gap: 0,
                    picked: None,
                    folded: false,
                    trace: Vec::new(),
                    trace_note: None,
                    extra_spans: Vec::new(),
                    gender: None,
                    compound_parts: Vec::new(),
                    pron: Vec::new(),
                    pitch: Vec::new(),
                    freqs: Vec::new(),
                    parts: Vec::new(),
                    forms: Vec::new(),
                });
                members.push(Vec::new());
                best_rank.push(qrank);
                groups.len() - 1
            });
            best_rank[gi] = best_rank[gi].min(qrank);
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
            (best_rank[i], first.0, std::cmp::Reverse(score), first.1)
        });

        let mut out = Vec::with_capacity(order.len().min(limit));
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            if out.len() >= limit {
                break;
            }
            let parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            if parts.is_empty() {
                continue;
            }
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs(&g.headword, &g.reading);
            g.pron = self.pron(&g.headword);
            g.parts = parts;
            g.forms = forms_of(&g.parts, &g.headword);
            out.push(g);
        }

        Arc::new(Lookup { text, groups: out })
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
                    trace_note: None,
                    extra_spans: Vec::new(),
                    gender: None,
                    compound_parts: Vec::new(),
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
                    self.freq_in(si, Lang::Ja, &g.headword, key, None, Some(&g.reading))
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
        let mut out = Vec::with_capacity(order.len().min(max_groups));
        let mut taken: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
        for i in order {
            if out.len() >= max_groups {
                break;
            }
            let parts = self.parts(std::mem::take(&mut members[i]), skip_form_strip);
            if parts.is_empty() {
                continue;
            }
            let mut g = taken[i].take().unwrap();
            g.freqs = self.freqs_in(Lang::Ja, &g.headword, &g.reading);
            g.pitch = self.pitch(&g.headword, &g.reading);
            g.parts = parts;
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
        self.pron_in(Lang::Ko, headword)
    }

    /// A headword's IPA pronunciations from every pronunciation dictionary for `lang`.
    pub fn pron_in(&self, lang: Lang, headword: &str) -> Vec<String> {
        let key = xxh64::key(headword);
        let latin_lower = if lang.is_latin() {
            let norm = hanstat_reading_core::eu_morph::normalize_apostrophes(headword);
            let lower = norm.to_lowercase();
            (lower != headword).then(|| {
                let k = xxh64::key(&lower);
                (lower, k)
            })
        } else {
            None
        };
        let mut exact: Vec<String> = Vec::new();
        let mut fallback: Vec<String> = Vec::new();
        for s in self
            .stores
            .iter()
            .filter(|s| s.lang == lang && s.meta.has_pron())
        {
            let mut entries = s.freq(headword, key);
            if entries.is_empty()
                && let Some((ref lower, lower_key)) = latin_lower
            {
                entries = s.freq(lower, lower_key);
            }
            for f in entries {
                let target = if !lang.is_latin()
                    || f.reading.is_empty()
                    || f.reading.eq_ignore_ascii_case(headword)
                {
                    &mut exact
                } else {
                    &mut fallback
                };
                if lang.is_latin() {
                    for ipa in clean_latin_ipa_tokens(&f.display) {
                        if !target.iter().any(|x| x == &ipa) {
                            target.push(ipa);
                        }
                    }
                } else if !target.contains(&f.display) {
                    target.push(f.display);
                }
            }
        }
        let mut out = if exact.is_empty() { fallback } else { exact };
        if lang == Lang::Id && out.len() > 1 {
            // Collapse redundant phonemic/phonetic variants (`/ˈteras/` + `[ˈt̪e.ras]`)
            // so distinct `e`/`ɛ` vs `ə` readings (`teras`: `/ˈteras/` + `/təˈras/`,
            // `apel`: `[ˈapɛl]` + `[ˈapəl]`, `mental`: `/ˈmɛntal/` + `[mənˈtal]`)
            // both survive the 2-entry cap (§6.4).
            let mut seen_keys: Vec<String> = Vec::with_capacity(out.len());
            out.retain(|ipa| {
                let k = normalize_id_ipa_key(ipa);
                if seen_keys.contains(&k) {
                    false
                } else {
                    seen_keys.push(k);
                    true
                }
            });
        }
        if lang.is_latin() && out.len() > 2 {
            out.truncate(2);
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

    /// The headword's frequencies in store `si`, for `reading` or, with
    /// `None`, for all its readings.
    fn freq_in(
        &self,
        si: usize,
        lang: Lang,
        headword: &str,
        headword_key: u64,
        folded: Option<(&str, u64)>,
        reading: Option<&str>,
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
        let target_key = norm(reading.unwrap_or_default());
        let headword_key_ja = (lang == Lang::Ja && target_key.is_empty()).then(|| norm(headword));
        let keep = |v: Vec<Freq>| -> Vec<Freq> {
            let Some(reading) = reading else {
                return v;
            };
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

    /// The titles of the frequency lists of `lang`, in the popup's order.
    pub fn frequency_lists(&self, lang: Lang) -> Vec<&str> {
        self.frequency_stores(lang)
            .map(|si| self.dicts[si].title.as_str())
            .collect()
    }

    fn frequency_stores(&self, lang: Lang) -> impl Iterator<Item = usize> {
        self.stores
            .iter()
            .enumerate()
            .filter(move |(_, s)| s.lang == lang && s.meta.has_freq())
            .map(|(si, _)| si)
    }

    /// `word`'s number in each of [`Engine::frequency_lists`], that of its
    /// most frequent reading: a word on its own, as in an analysis, has none
    /// to go by.
    pub fn word_ranks(&self, lang: Lang, word: &str) -> Vec<Option<i64>> {
        let key = xxh64::key(word);
        let folded = Self::freq_fold(lang, word);
        let folded = folded.as_deref().map(|f| (f, xxh64::key(f)));
        self.frequency_stores(lang)
            .map(|si| {
                let found = self.freq_in(si, lang, word, key, folded, None)?;
                let values = found.values.iter().map(|f| i64::from(f.value));
                let values = values.filter(|&v| v > 0);
                if self.stores[si].meta.frequency_mode.as_deref() == Some("occurrence-based") {
                    values.max()
                } else {
                    values.min()
                }
            })
            .collect()
    }

    /// The other spelling frequency lists may have `word` under: Simplified
    /// for Chinese, lower case for European languages.
    fn freq_fold(lang: Lang, word: &str) -> Option<String> {
        let folded = if lang.is_ja() {
            return None;
        } else if lang.is_latin() {
            hanstat_reading_core::eu_morph::normalize_apostrophes(word).to_lowercase()
        } else {
            hanstat_reading_core::script::fold_t2s(word)
        };
        (folded != word).then_some(folded)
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
                .filter_map(|si| self.freq_in(si, lang, headword, key, None, Some(reading)))
                .collect();
        }
        let headword_key = xxh64::key(headword);
        let folded = Self::freq_fold(lang, headword);
        let folded_ref = folded.as_deref().map(|f| (f, xxh64::key(f)));
        let mut out = Vec::new();
        for si in 0..self.stores.len() {
            if let Some(badge) =
                self.freq_in(si, lang, headword, headword_key, folded_ref, Some(reading))
            {
                out.push(badge);
            }
        }
        out
    }
}

struct LatinProbeState {
    stores_idx: Vec<usize>,
    pos_hint: Option<u16>,
    by_key: HashMap<(String, String), usize>,
    groups: Vec<Group>,
    members: Vec<Vec<(usize, TermRef, u64)>>,
    // (tier, is_fallback, is_non_lemma, pos_miss, trace_len, exact_case_miss, store_idx)
    rank_keys: Vec<(u8, bool, bool, bool, usize, bool, usize)>,
    seen_terms: HashSet<(usize, u64)>,
    gloss_cache: HashMap<(usize, u32), String>,
    buf: Vec<(TermRef, bool)>,
}

impl LatinProbeState {
    /// Probe all enabled Latin stores for `query`, skipping Yomitan
    /// deinflection-redirect-only records (`[["Kuh", ["Akkusativ Plural"]]]`).
    /// `tier`: 0 = multi-span split verb / MWE, 1 = contiguous MWE, 2 = single word, 3 = compound parts
    #[allow(clippy::too_many_arguments)]
    fn probe(
        &mut self,
        stores: &mut [Store],
        query: &str,
        pos_mask: u16,
        matched_chars: usize,
        tier: u8,
        is_fallback: bool,
        trace: Vec<&'static str>,
        trace_note: Option<String>,
        extra_spans: Vec<std::ops::Range<usize>>,
        mut redirects: Option<&mut Vec<(String, Option<String>)>>,
    ) -> bool {
        use hanstat_reading_core::eu_morph;
        let mut hit = false;
        let norm = eu_morph::normalize_apostrophes(query);
        let lower = norm.to_lowercase();
        let queries: [&str; 2] = if norm != lower {
            [norm.as_str(), lower.as_str()]
        } else {
            [norm.as_str(), ""]
        };
        for (qi, q) in queries.into_iter().enumerate() {
            if q.is_empty() {
                continue;
            }
            let key = xxh64::key(q);
            for &si in &self.stores_idx {
                self.buf.clear();
                stores[si].terms_latin(q, key, &mut self.buf);
                let hits_len = self.buf.len();
                for hi in 0..hits_len {
                    let (t, folded_hit) = self.buf[hi];
                    let Some((expr, reading, entry_flags, is_non_lemma, slot, order)) =
                        stores[si].record(t).map(|r| {
                            (
                                r.expr.to_owned(),
                                r.reading.to_owned(),
                                eu_morph::term_flags(r.rules),
                                r.is_non_lemma(),
                                r.slot,
                                r.order,
                            )
                        })
                    else {
                        continue;
                    };
                    if pos_mask != eu_morph::pos::ANY && (entry_flags & pos_mask) == 0 {
                        continue;
                    }
                    let exact_case_miss = folded_hit || qi > 0 || expr != query;
                    let pos_miss = match self.pos_hint {
                        Some(hint) if tier == 2 && hint != eu_morph::pos::ANY => {
                            (entry_flags != eu_morph::pos::ANY && (entry_flags & hint) == 0)
                                || (pos_mask != eu_morph::pos::ANY && (pos_mask & hint) == 0)
                        }
                        _ => false,
                    };
                    let gloss_json = match self.gloss_cache.entry((si, slot)) {
                        std::collections::hash_map::Entry::Occupied(e) => {
                            Some(e.into_mut().as_str())
                        }
                        std::collections::hash_map::Entry::Vacant(e) => {
                            stores[si].glossary(slot).ok().map(|j| e.insert(j).as_str())
                        }
                    };
                    if let Some(json) = gloss_json
                        && let Some(targets) = deinflection_only_targets(json)
                    {
                        if let Some(out) = redirects.as_deref_mut() {
                            for (target, reason) in targets {
                                if !target.is_empty() && !target.eq_ignore_ascii_case(query) {
                                    out.push((target, reason));
                                }
                            }
                        }
                        continue;
                    }
                    if !self.seen_terms.insert((si, t.offset)) {
                        continue;
                    }
                    hit = true;
                    let new_rank = (
                        tier,
                        is_fallback,
                        is_non_lemma,
                        pos_miss,
                        trace.len(),
                        exact_case_miss,
                        si,
                    );
                    let k = (expr.clone(), reading_key(&reading));
                    let gi = *self.by_key.entry(k).or_insert_with(|| {
                        self.groups.push(Group {
                            headword: expr,
                            reading,
                            matched: matched_chars,
                            gap: 0,
                            picked: None,
                            folded: exact_case_miss || is_fallback,
                            trace: trace.clone(),
                            trace_note: trace_note.clone(),
                            extra_spans: extra_spans.clone(),
                            gender: None,
                            compound_parts: Vec::new(),
                            pron: Vec::new(),
                            pitch: Vec::new(),
                            freqs: Vec::new(),
                            parts: Vec::new(),
                            forms: Vec::new(),
                        });
                        self.members.push(Vec::new());
                        self.rank_keys.push(new_rank);
                        self.groups.len() - 1
                    });
                    if new_rank < self.rank_keys[gi] {
                        self.rank_keys[gi] = new_rank;
                        self.groups[gi].folded = exact_case_miss || is_fallback;
                        self.groups[gi].trace = trace.clone();
                        self.groups[gi].trace_note = trace_note.clone();
                        self.groups[gi].extra_spans = extra_spans.clone();
                    }
                    self.members[gi].push((si, t, order));
                }
            }
        }
        hit
    }
}

/// If `json` is a Yomitan glossary array containing no displayable definitions
/// (empty `[]` or composed solely of Yomitan deinflection/redirect arrays like
/// `[["Kuh", ["Akkusativ Plural"]]]`), returns `Some(targets)` with each unique
/// redirect target and its shortest inflection label.
/// Returns `None` when the glossary contains at least one displayable definition.
fn deinflection_only_targets(json: &str) -> Option<Vec<(String, Option<String>)>> {
    let trimmed = json.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let inner = trimmed[1..].trim_start();
    if inner.starts_with(']') {
        return Some(Vec::new());
    }
    // Fast path: real definitions start with `{` or `"`; only `[[...]]` can be all-arrays.
    if !inner.starts_with('[') {
        return None;
    }
    let serde_json::Value::Array(items) =
        serde_json::from_str::<serde_json::Value>(trimmed).ok()?
    else {
        return None;
    };
    if !items.iter().all(serde_json::Value::is_array) {
        return None;
    }
    let mut targets: Vec<(String, Option<String>)> = Vec::new();
    for item in items {
        let Some(arr) = item.as_array() else {
            continue;
        };
        let Some(target) = arr.first().and_then(serde_json::Value::as_str) else {
            continue;
        };
        let target = target.trim();
        if target.is_empty() {
            continue;
        }
        let reason: Option<String> =
            arr.get(1)
                .and_then(serde_json::Value::as_array)
                .and_then(|rs| {
                    rs.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .min_by_key(|s| s.chars().count())
                        .map(str::to_owned)
                });
        if let Some(existing) = targets.iter_mut().find(|(t, _)| t == target) {
            if let Some(r) = reason {
                let replace = existing
                    .1
                    .as_ref()
                    .is_none_or(|cur| r.chars().count() < cur.chars().count());
                if replace {
                    existing.1 = Some(r);
                }
            }
        } else {
            targets.push((target.to_owned(), reason));
        }
    }
    Some(targets)
}

/// True when a Yomitan glossary JSON string has no displayable definitions
/// (empty or purely Yomitan deinflection/redirect entries `[["lemma", ["rule"]]]`).
pub fn is_deinflection_only_glossary(json: &str) -> bool {
    deinflection_only_targets(json).is_some()
}

/// Metadata describing where a nested popup lookup originated, used by
/// [`Engine::lookup_in_popup_context`] to disambiguate bilingual glosses and
/// explicit cross-reference links.
#[derive(Clone, Copy, Debug, Default)]
pub struct PopupLookupCtx<'a> {
    /// Open book's language (or parent child-popup's resolved language).
    pub primary_lang: Lang,
    /// Index into [`Engine::dicts`] for the dictionary owning the hovered line (Desktop).
    pub source_dict_idx: Option<usize>,
    /// Dictionary ID owning the tapped line (Android).
    pub source_dict_id: Option<&'a str>,
    /// True when triggered by an explicit Yomitan `?query=` cross-reference link.
    pub is_explicit_link: bool,
    /// True when the line is an example sentence (`GlossLineKind::Example`).
    pub is_example_line: bool,
}

/// Detect an unambiguous Latin language from single-word orthography when a gloss
/// line is too short for function-word sentence detection.
fn distinctive_latin_word_lang(word: &str) -> Option<Lang> {
    if word.chars().any(|c| matches!(c, 'ß' | 'ẞ')) {
        return Some(Lang::De);
    }
    if word.chars().any(|c| matches!(c, 'ñ' | 'Ñ' | '¿' | '¡')) {
        return Some(Lang::Es);
    }
    if word.chars().any(|c| {
        matches!(
            c,
            'ç' | 'Ç'
                | 'œ'
                | 'Œ'
                | 'è'
                | 'È'
                | 'ê'
                | 'Ê'
                | 'à'
                | 'À'
                | 'ù'
                | 'Ù'
                | 'ô'
                | 'Ô'
                | 'î'
                | 'Î'
                | 'â'
                | 'Â'
                | 'û'
                | 'Û'
        )
    }) {
        return Some(Lang::Fr);
    }
    if word.chars().any(|c| matches!(c, 'ä' | 'Ä' | 'ö' | 'Ö')) {
        return Some(Lang::De);
    }
    if word
        .chars()
        .any(|c| matches!(c, 'á' | 'Á' | 'í' | 'Í' | 'ó' | 'Ó' | 'ú' | 'Ú'))
    {
        return Some(Lang::Es);
    }
    None
}

fn deinflect_for_lang(lang: Lang, word: &str) -> Vec<hanstat_reading_core::eu_morph::Candidate> {
    match lang {
        Lang::En => hanstat_reading_core::en::deinflect(word),
        Lang::De => hanstat_reading_core::de::deinflect(word),
        Lang::Fr => hanstat_reading_core::fr::deinflect(word),
        Lang::Es => hanstat_reading_core::es::deinflect(word),
        Lang::Id => hanstat_reading_core::id::deinflect(word),
        _ => Vec::new(),
    }
}

/// Canonical comparison key for Indonesian IPA so near-identical phonemic/phonetic
/// notations (`/ˈteras/` vs `[ˈt̪e.ras]`) deduplicate while keeping `/e/`/`/ɛ/` vs `/ə/`
/// readings distinct (`teras`, `apel`, `mental`, `merah`).
fn normalize_id_ipa_key(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len());
    for ch in ipa.chars() {
        match ch {
            '/' | '[' | ']' | '.' | 'ˈ' | 'ˌ' | '\u{032A}' | '\u{031A}' | '\u{0361}' | ' ' => {}
            'ʔ' => out.push('k'),
            'ɛ' => out.push('e'),
            _ => out.push(ch),
        }
    }
    out
}

/// Split and normalize messy Wiktionary/Kaikki IPA strings (which may pack multiple
/// `[...]` or `/.../` variants, ` / ` separators, or mismatched `/...]/` delimiters)
/// into clean deduplicated transcriptions.
fn clean_latin_ipa_tokens(raw: &str) -> Vec<String> {
    fn push_ipa(out: &mut Vec<String>, seg: &str, bracket: bool) {
        let inner = seg
            .trim()
            .trim_matches(|c: char| matches!(c, '/' | '[' | ']' | ',' | ';'))
            .trim();
        if inner.chars().count() < 2 {
            return;
        }
        let formatted = if bracket {
            format!("[{inner}]")
        } else {
            format!("/{inner}/")
        };
        if !out.iter().any(|x: &String| x == &formatted) {
            out.push(formatted);
        }
    }

    let mut out = Vec::new();
    let mut i = 0;
    let bytes = raw.as_bytes();
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b',' | b';') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'[' {
            let start = i + 1;
            if let Some(rel) = raw[start..].find(']') {
                push_ipa(&mut out, &raw[start..start + rel], true);
                i = start + rel + 1;
                continue;
            }
        }
        if bytes[i] == b'/' {
            while i < bytes.len() && bytes[i] == b'/' {
                i += 1;
            }
            let start = i;
            if let Some(rel) = raw[start..].find('/') {
                let piece = &raw[start..start + rel];
                if piece.contains('[') {
                    for sub in clean_latin_ipa_tokens(piece) {
                        if !out.contains(&sub) {
                            out.push(sub);
                        }
                    }
                } else {
                    let is_bracket = piece.trim_end().ends_with(']');
                    push_ipa(&mut out, piece, is_bracket);
                }
                i = start + rel + 1;
                continue;
            }
        }
        // A bracket nothing closes (`[ˈɛsn̩`) is stepped over: `find` would
        // stop on it again, forever.
        let start = i + usize::from(bytes.get(i) == Some(&b'['));
        let next = raw[start..]
            .find(['[', '/'])
            .map(|r| start + r)
            .unwrap_or(raw.len());
        let piece = &raw[start..next];
        push_ipa(&mut out, piece, piece.trim_end().ends_with(']'));
        i = next;
    }
    out
}

#[cfg(test)]
mod latin_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unclosed_ipa_delimiters_end() {
        for (raw, want) in [
            ("[ˈɛsn̩", vec!["/ˈɛsn̩/"]),
            ("/[ˈɛsn̩", vec!["/ˈɛsn̩/"]),
            ("[ˈɛsn̩], [ˈɛs", vec!["[ˈɛsn̩]", "/ˈɛs/"]),
            ("[", vec![]),
            ("/", vec![]),
            ("ab [", vec!["/ab/"]),
        ] {
            assert_eq!(clean_latin_ipa_tokens(raw), want, "{raw}");
        }
    }

    fn make_yomitan_zip(lang: &str, title: &str, rows: &[(&str, &str, &str, &str)]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            let idx = serde_json::json!({
                "title": title,
                "revision": "1",
                "format": 3,
                "sourceLanguage": lang,
            });
            z.write_all(idx.to_string().as_bytes()).unwrap();

            z.start_file("term_bank_1.json", opts).unwrap();
            let arr: Vec<serde_json::Value> = rows
                .iter()
                .enumerate()
                .map(|(i, &(expr, def_tags, rules, gloss))| {
                    serde_json::json!([expr, "", def_tags, rules, 0, [gloss], i as i64, ""])
                })
                .collect();
            z.write_all(serde_json::to_string(&arr).unwrap().as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    fn engine_with(
        lang: Lang,
        code: &str,
        rows: &[(&str, &str, &str, &str)],
    ) -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().unwrap();
        let zip_bytes = make_yomitan_zip(code, "TestDict", rows);
        let zip_path = dir.path().join("dict.zip");
        std::fs::write(&zip_path, &zip_bytes).unwrap();
        let store_root = dir.path().join("dicts");
        std::fs::create_dir_all(&store_root).unwrap();
        let prog = crate::import::Progress::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        crate::manage::install(&store_root, &zip_path, None, &prog, &cancel, |_| Ok(())).unwrap();
        let (mut eng, errs) = Engine::load(&store_root, None);
        assert!(errs.is_empty(), "load errors: {errs:?}");
        eng.set_book_lang(lang);
        (dir, eng)
    }

    #[test]
    fn german_separable_verbs_compounds_case_priority_and_gender() {
        let (_dir, mut eng) = engine_with(
            Lang::De,
            "de",
            &[
                ("Weg", "n m", "n", "way, path"),
                ("weg", "adv", "adv", "away"),
                ("gehen", "v", "v", "to go"),
                ("anrufen", "v", "v", "to call (phone)"),
                ("rufen", "v", "v", "to call, shout"),
                ("an", "prep", "prep", "at, on"),
                ("aufliegen", "v", "v", "to rest on"),
                ("liegen", "v", "v", "to lie"),
                ("Krankenhaus", "n n", "n", "hospital"),
                ("Aufenthalt", "n m", "n", "stay, residence"),
                ("Straße", "n f", "n", "street"),
            ],
        );

        // Exact-case priority: `Weg` prefers noun `Weg` (`der`) over adverb `weg`!
        let l_weg = eng.lookup("Weg");
        assert_eq!(l_weg.groups[0].headword, "Weg");
        assert_eq!(l_weg.groups[0].gender, Some(GrammaticalGender::Masculine));
        assert_eq!(
            l_weg.groups[0].gender.unwrap().article(Lang::De),
            Some("der")
        );

        // Sentence-initial capitalized verb `Gehen` seamlessly finds `gehen`!
        let l_gehen = eng.lookup("Gehen");
        assert_eq!(l_gehen.groups[0].headword, "gehen");

        // `-ge-` infix deinflection `angerufen` → `anrufen`
        let l_inf = eng.lookup("angerufen");
        assert_eq!(l_inf.groups[0].headword, "anrufen");

        // `ß`↔`ss` fallback: Swiss `Strasse` finds `Straße` (`die`)
        let l_sz = eng.lookup("Strasse");
        assert_eq!(l_sz.groups[0].headword, "Straße");
        assert_eq!(l_sz.groups[0].gender, Some(GrammaticalGender::Feminine));

        // Separable verb in context: hovering EITHER `ruft` OR `an` ranks `anrufen` first with 2 spans!
        let sent = "Er ruft seine Mutter am Abend an.";
        let ruft_at = sent.find("ruft").unwrap();
        let an_at = sent.rfind("an").unwrap();
        let l_v = eng.lookup_latin_in_context(Lang::De, sent, ruft_at, 5, true);
        assert_eq!(l_v.groups[0].headword, "anrufen");
        assert_eq!(l_v.groups[0].extra_spans.len(), 2);
        assert!(l_v.groups.iter().any(|g| g.headword == "rufen"));

        let l_p = eng.lookup_latin_in_context(Lang::De, sent, an_at, 5, true);
        assert_eq!(l_p.groups[0].headword, "anrufen");
        assert_eq!(l_p.groups[0].extra_spans.len(), 2);

        // Preposition trap: `Das Buch liegt auf dem Tisch.` must NOT match `aufliegen`!
        let trap = "Das Buch liegt auf dem Tisch.";
        let liegt_at = trap.find("liegt").unwrap();
        let l_trap = eng.lookup_latin_in_context(Lang::De, trap, liegt_at, 5, true);
        assert_eq!(l_trap.groups[0].headword, "liegen");

        // Compound decomposition: `Krankenhausaufenthalt` → header + `Krankenhaus` + `Aufenthalt`!
        let l_comp = eng.lookup("Krankenhausaufenthalt");
        assert!(l_comp.groups[0].is_unlisted());
        assert_eq!(
            l_comp.groups[0].compound_parts,
            vec!["Krankenhaus".to_owned(), "Aufenthalt".to_owned()]
        );
        let heads: Vec<&str> = l_comp.groups[1..]
            .iter()
            .map(|g| g.headword.as_str())
            .collect();
        assert!(heads.contains(&"Krankenhaus") && heads.contains(&"Aufenthalt"));
    }

    #[test]
    fn english_phrasal_verbs_mwe_and_us_uk_lookup() {
        let (_dir, mut eng) = engine_with(
            Lang::En,
            "en",
            &[
                ("pick up", "v", "v", "to lift or collect"),
                ("pick", "v", "v", "to choose"),
                ("give up", "v", "v", "to quit"),
                ("color", "n", "n", "hue"),
            ],
        );

        // Contiguous lemmatized MWE: `gave up` → `give up`
        let l_mwe = eng.lookup_latin_in_context(Lang::En, "He gave up quickly.", 3, 5, true);
        assert_eq!(l_mwe.groups[0].headword, "give up");

        // Separable phrasal verb: `picked the heavy box up` → `pick up` (2 spans)
        let s = "She picked the heavy box up.";
        let l_pv = eng.lookup_latin_in_context(Lang::En, s, s.find("picked").unwrap(), 5, true);
        assert_eq!(l_pv.groups[0].headword, "pick up");
        assert_eq!(l_pv.groups[0].extra_spans.len(), 2);

        // UK↔US spelling fallback: `colour` → `color`
        let l_uk = eng.lookup("colour");
        assert_eq!(l_uk.groups[0].headword, "color");
    }

    #[test]
    fn french_elisions_enclitics_passe_simple_and_reflexives() {
        let (_dir, mut eng) = engine_with(
            Lang::Fr,
            "fr",
            &[
                ("homme", "n m", "n", "man"),
                ("dire", "v", "v", "to say"),
                ("parler", "v", "v", "to speak"),
                ("s'asseoir", "v", "v", "to sit down"),
                ("se rendre compte", "v", "v", "to realize"),
                ("aujourd'hui", "adv", "adv", "today"),
            ],
        );

        // Elision snap on `homme` in `l’homme` — highlight span must cover exact `homme`, not `l’hom`!
        let s1 = "C’est l’homme.";
        let homme_at = s1.find("homme").unwrap();
        let l1 = eng.lookup_latin_in_context(Lang::Fr, s1, homme_at, 5, true);
        assert_eq!(l1.groups[0].headword, "homme");
        assert_eq!(
            l1.groups[0].extra_spans,
            vec![homme_at..homme_at + "homme".len()]
        );
        assert_eq!(l1.groups[0].gender, Some(GrammaticalGender::Masculine));
        assert_eq!(l1.groups[0].gender.unwrap().article(Lang::Fr), Some("le"));

        // Lexicalized `aujourd’hui` stays whole
        let l_auj = eng.lookup("aujourd’hui");
        assert_eq!(l_auj.groups[0].headword, "aujourd'hui");

        // Enclitic inversion `dit-il` → `dire` and passé simple `parlèrent` → `parler`
        assert_eq!(eng.lookup("dit-il").groups[0].headword, "dire");
        assert_eq!(eng.lookup("parlèrent").groups[0].headword, "parler");

        // Reflexive `s’est assise` → `s'asseoir` and `se rendit compte` → `se rendre compte`
        let s2 = "Elle s’est assise ici.";
        let l2 = eng.lookup_latin_in_context(Lang::Fr, s2, s2.find("assise").unwrap(), 5, true);
        assert_eq!(l2.groups[0].headword, "s'asseoir");

        let s3 = "Il se rendit compte de tout.";
        let l3 = eng.lookup_latin_in_context(Lang::Fr, s3, s3.find("rendit").unwrap(), 5, true);
        assert_eq!(l3.groups[0].headword, "se rendre compte");
    }

    #[test]
    fn german_separable_verb_prefers_lemma_ausmachen_over_non_lemma_ausmachten() {
        let (_dir, mut eng) = engine_with(
            Lang::De,
            "de",
            &[
                ("ausmachen", "v", "v", "to turn off"),
                ("ausmachten", "non-lemma v", "v", "past plural of ausmachen"),
                ("machen", "v", "v", "to make"),
            ],
        );
        let s = "Macht ihr bitte das Licht im Treppenhaus aus?";
        let l = eng.lookup_latin_in_context(Lang::De, s, 0, 5, true);
        assert_eq!(l.groups[0].headword, "ausmachen");
    }

    #[test]
    fn clean_latin_ipa_splits_and_normalizes_messy_kaikki_entries() {
        let raw = "['anˌʁuːfn̩] / 'anruːfən / ['ʔanʁuːfm̩] /ˈanˌʁuːfn̩]/ //ˈanruːfən/";
        let out = clean_latin_ipa_tokens(raw);
        assert_eq!(out[0], "['anˌʁuːfn̩]");
        assert!(out.iter().all(|s| !s.contains("//") && !s.ends_with("]/")));
    }

    #[test]
    fn pos_hint_disambiguates_homographs() {
        let (_dir, mut eng) = engine_with(
            Lang::En,
            "en",
            &[
                ("saw", "n", "n", "a cutting tool"),
                ("see", "v", "v", "to perceive with eyes"),
            ],
        );
        let s = "I saw the saw.";
        let first_saw = s.find("saw").unwrap();
        let second_saw = s.rfind("saw").unwrap();

        let as_verb = eng.lookup_latin_in_context_hinted(
            Lang::En,
            s,
            first_saw,
            Some(hanstat_reading_core::eu_morph::pos::VERB),
            5,
            true,
        );
        assert_eq!(as_verb.groups[0].headword, "see");

        let as_noun = eng.lookup_latin_in_context_hinted(
            Lang::En,
            s,
            second_saw,
            Some(hanstat_reading_core::eu_morph::pos::NOUN),
            5,
            true,
        );
        assert_eq!(as_noun.groups[0].headword, "saw");
    }

    fn make_raw_yomitan_zip(lang: &str, title: &str, rows: &[serde_json::Value]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            let idx = serde_json::json!({
                "title": title,
                "revision": "1",
                "format": 3,
                "sourceLanguage": lang,
            });
            z.write_all(idx.to_string().as_bytes()).unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(serde_json::to_string(rows).unwrap().as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    fn engine_with_raw(
        lang: Lang,
        code: &str,
        rows: &[serde_json::Value],
    ) -> (tempfile::TempDir, Engine) {
        let dir = tempfile::tempdir().unwrap();
        let zip_bytes = make_raw_yomitan_zip(code, "wty-test", rows);
        let zip_path = dir.path().join("dict.zip");
        std::fs::write(&zip_path, &zip_bytes).unwrap();
        let store_root = dir.path().join("dicts");
        std::fs::create_dir_all(&store_root).unwrap();
        let prog = crate::import::Progress::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        crate::manage::install(&store_root, &zip_path, None, &prog, &cancel, |_| Ok(())).unwrap();
        let (mut eng, errs) = Engine::load(&store_root, None);
        assert!(errs.is_empty(), "load errors: {errs:?}");
        eng.set_book_lang(lang);
        (dir, eng)
    }

    #[test]
    fn wty_deinflection_redirects_are_hidden_and_followed_as_fallback() {
        let (_dir, mut eng) = engine_with_raw(
            Lang::De,
            "de",
            &[
                serde_json::json!([
                    "Kühe",
                    "Kühe",
                    "non-lemma",
                    "n",
                    0,
                    [
                        ["Kuh", ["Akkusativ Plural"]],
                        ["Kuh", ["Genitiv Plural"]],
                        ["Kuh", ["Nominativ Plural"]]
                    ],
                    0,
                    ""
                ]),
                serde_json::json!([
                    "Kuh",
                    "Kuh",
                    "non-lemma",
                    "n",
                    0,
                    [["Bulle", ["feminine"]]],
                    1,
                    ""
                ]),
                serde_json::json!([
                    "Kuh",
                    "Kuh",
                    "S Fem",
                    "n",
                    0,
                    ["Muttertier des Hausrinds"],
                    2,
                    ""
                ]),
                serde_json::json!([
                    "Bulle",
                    "Bulle",
                    "S Masc",
                    "n",
                    0,
                    ["männliches Rind"],
                    3,
                    ""
                ]),
                // Irregular Latin plural not covered by morphological deinflector:
                serde_json::json!([
                    "Kakteen",
                    "Kakteen",
                    "non-lemma",
                    "n",
                    0,
                    [["Kaktus", ["plural"]]],
                    4,
                    ""
                ]),
                serde_json::json!([
                    "Kaktus",
                    "Kaktus",
                    "S Masc",
                    "n",
                    0,
                    ["stachelige Pflanze"],
                    5,
                    ""
                ]),
                // Two-hop redirect chain (`fooform` -> `foostem` -> `foolemma`):
                serde_json::json!([
                    "fooform",
                    "fooform",
                    "non-lemma",
                    "adj",
                    0,
                    [["foostem", ["dative"]]],
                    6,
                    ""
                ]),
                serde_json::json!([
                    "foostem",
                    "foostem",
                    "non-lemma",
                    "v",
                    0,
                    [["foolemma", ["participle"]]],
                    7,
                    ""
                ]),
                serde_json::json!(["foolemma", "foolemma", "V", "v", 0, ["to foo"], 8, ""]),
            ],
        );

        // 1. Hovering `Kühe` must show ONLY `die Kuh`, never the `Kühe` redirect stub,
        //    and `Kuh` must NOT include its `[["Bulle", ["feminine"]]]` non-lemma record.
        let s = "Sie hat die Kühe gemolken.";
        let l = eng.lookup_latin_in_context(Lang::De, s, s.find("Kühe").unwrap(), 5, true);
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].headword, "Kuh");
        assert_eq!(l.groups[0].gender, Some(GrammaticalGender::Feminine));
        assert_eq!(l.groups[0].parts.len(), 1);
        assert_eq!(l.groups[0].parts[0].glossaries.len(), 1);
        assert!(
            l.groups[0].parts[0].glossaries[0]
                .json
                .as_deref()
                .unwrap()
                .contains("Muttertier")
        );

        // 2. Hovering `Kuh` directly must NOT pull in `Bulle`.
        let l_kuh = eng.lookup_latin_in_context(Lang::De, "Eine Kuh.", 5, 5, true);
        assert_eq!(l_kuh.groups.len(), 1);
        assert_eq!(l_kuh.groups[0].headword, "Kuh");
        assert_eq!(l_kuh.groups[0].parts[0].glossaries.len(), 1);

        // 3. Irregular form `Kakteen` falls back to following the dictionary redirect to `Kaktus`.
        let l_kak = eng.lookup_latin_in_context(Lang::De, "Viele Kakteen.", 6, 5, true);
        assert_eq!(l_kak.groups.len(), 1);
        assert_eq!(l_kak.groups[0].headword, "Kaktus");
        assert_eq!(l_kak.groups[0].trace_note.as_deref(), Some("plural"));

        // 4. Two-hop redirect chain resolves cleanly to the real lemma.
        let l_hop = eng.lookup_latin_in_context(Lang::De, "fooform", 0, 5, true);
        assert_eq!(l_hop.groups.len(), 1);
        assert_eq!(l_hop.groups[0].headword, "foolemma");
    }

    #[test]
    fn plain_text_non_lemma_ranks_below_real_deinflected_lemma() {
        let (_dir, mut eng) = engine_with(
            Lang::De,
            "de",
            &[
                ("Kühe", "non-lemma n", "n", "plural of Kuh"),
                ("Kuh", "n f", "n", "cow"),
            ],
        );
        let l = eng.lookup_latin_in_context(Lang::De, "die Kühe", 4, 5, true);
        assert_eq!(l.groups[0].headword, "Kuh");
    }

    #[test]
    fn korean_deinflection_only_redirects_are_dropped() {
        let (_dir, mut eng) = engine_with_raw(
            Lang::Ko,
            "ko",
            &[
                serde_json::json!([
                    "환경보호",
                    "",
                    "",
                    "n",
                    0,
                    [["환경 보호", ["붙여쓰기"]]],
                    0,
                    ""
                ]),
                serde_json::json!(["환경", "", "", "n", 0, ["environment"], 1, ""]),
            ],
        );
        let l = eng.lookup_limit("환경보호", 5, true);
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].headword, "환경");
    }

    #[test]
    fn spanish_enclitics_gender_reflexives_and_pos_hint() {
        let (_dir, mut eng) = engine_with(
            Lang::Es,
            "es",
            &[
                ("casa", "n fem", "n", "house"),
                ("libro", "n masc", "n", "book"),
                ("decir", "v", "v", "to say, tell"),
                ("darse cuenta", "v", "v", "to realize"),
                ("vino", "n masc", "n", "wine"),
                ("venir", "v", "v", "to come"),
            ],
        );

        let s1 = "Ella estaba diciéndoselo en la casa.";
        let l_encl =
            eng.lookup_latin_in_context(Lang::Es, s1, s1.find("diciéndoselo").unwrap(), 5, true);
        assert_eq!(l_encl.groups[0].headword, "decir");

        let l_casa = eng.lookup_latin_in_context(Lang::Es, s1, s1.find("casa").unwrap(), 5, true);
        assert_eq!(l_casa.groups[0].headword, "casa");
        assert_eq!(l_casa.groups[0].gender, Some(GrammaticalGender::Feminine));
        assert_eq!(
            l_casa.groups[0].gender.unwrap().article(Lang::Es),
            Some("la")
        );

        let s2 = "Juan se dio cuenta pronto.";
        let l_refl = eng.lookup_latin_in_context(Lang::Es, s2, s2.find("dio").unwrap(), 5, true);
        assert_eq!(l_refl.groups[0].headword, "darse cuenta");
        assert_eq!(l_refl.groups[0].extra_spans.len(), 2);

        let s3 = "El vino bueno vino ayer.";
        let l_noun = eng.lookup_latin_in_context_hinted(
            Lang::Es,
            s3,
            s3.find("vino").unwrap(),
            Some(hanstat_reading_core::eu_morph::pos::NOUN),
            5,
            true,
        );
        assert_eq!(l_noun.groups[0].headword, "vino");
        assert_eq!(
            l_noun.groups[0].gender.unwrap().article(Lang::Es),
            Some("el")
        );

        let l_verb = eng.lookup_latin_in_context_hinted(
            Lang::Es,
            s3,
            s3.rfind("vino").unwrap(),
            Some(hanstat_reading_core::eu_morph::pos::VERB),
            5,
            true,
        );
        assert_eq!(l_verb.groups[0].headword, "venir");
    }

    fn make_yomitan_zip_with_target(
        lang: &str,
        target: Option<&str>,
        title: &str,
        rows: &[(&str, &str, &str, &str)],
    ) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            let mut idx = serde_json::json!({
                "title": title,
                "revision": "1",
                "format": 3,
                "sourceLanguage": lang,
            });
            if let Some(t) = target {
                idx["targetLanguage"] = serde_json::json!(t);
            }
            z.write_all(idx.to_string().as_bytes()).unwrap();

            z.start_file("term_bank_1.json", opts).unwrap();
            let arr: Vec<serde_json::Value> = rows
                .iter()
                .enumerate()
                .map(|(i, &(expr, def_tags, rules, gloss))| {
                    serde_json::json!([expr, "", def_tags, rules, 0, [gloss], i as i64, ""])
                })
                .collect();
            z.write_all(serde_json::to_string(&arr).unwrap().as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn popup_context_handles_bilingual_glosses_cognates_links_and_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let store_root = dir.path().join("dicts");
        std::fs::create_dir_all(&store_root).unwrap();
        let prog = crate::import::Progress::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);

        let install = |name: &str, zip_bytes: Vec<u8>| {
            let p = dir.path().join(name);
            std::fs::write(&p, &zip_bytes).unwrap();
            crate::manage::install(&store_root, &p, None, &prog, &cancel, |_| Ok(())).unwrap();
        };

        // German->English bilingual, German->German monolingual, English->English monolingual, Chinese->English
        install(
            "de-en.zip",
            make_yomitan_zip_with_target(
                "de",
                Some("en"),
                "wty-de-en",
                &[
                    ("Gift", "n n", "n", "poison, toxin"),
                    ("anrufen", "v", "v", "to call on the phone"),
                ],
            ),
        );
        install(
            "de-de.zip",
            make_yomitan_zip_with_target(
                "de",
                Some("de"),
                "wty-de-de",
                &[
                    ("Gift", "n n", "n", "schädlicher Stoff"),
                    ("Stoff", "n m", "n", "Substanz, Material"),
                ],
            ),
        );
        install(
            "en-en.zip",
            make_yomitan_zip_with_target(
                "en",
                Some("en"),
                "wty-en-en",
                &[
                    ("gift", "n", "n", "a present given willingly"),
                    ("poison", "n", "n", "a substance that causes injury"),
                    ("ferry", "n", "n", "a boat transporting passengers"),
                ],
            ),
        );
        install(
            "zh-en.zip",
            make_yomitan_zip_with_target(
                "zh",
                None,
                "CC-CEDICT [2026-12-11]",
                &[("渡口", "n", "", "ferry crossing")],
            ),
        );

        let (mut eng, errs) = Engine::load(&store_root, None);
        assert!(errs.is_empty(), "load errors: {errs:?}");
        let de_en_idx = eng
            .dicts
            .iter()
            .position(|d| d.title == "wty-de-en")
            .unwrap();
        let de_de_idx = eng
            .dicts
            .iter()
            .position(|d| d.title == "wty-de-de")
            .unwrap();
        let zh_en_idx = eng
            .dicts
            .iter()
            .position(|d| d.title.starts_with("CC-CEDICT"))
            .unwrap();
        assert_eq!(eng.dicts[de_en_idx].target_lang, Some(Lang::En));
        assert_eq!(eng.dicts[de_de_idx].target_lang, Some(Lang::De));
        assert_eq!(eng.dicts[zh_en_idx].target_lang, Some(Lang::En));

        // 1. Cognate "gift" inside wty-de-en gloss resolves as English (present), NOT German (poison).
        let (res, lang) = eng.lookup_in_popup_context(
            "a gift or poison",
            2,
            PopupLookupCtx {
                primary_lang: Lang::De,
                source_dict_idx: Some(de_en_idx),
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::En);
        assert_eq!(res.groups[0].headword, "gift");

        // 2. German word "Stoff" inside wty-de-de gloss resolves as German.
        let (res, lang) = eng.lookup_in_popup_context(
            "schädlicher Stoff",
            "schädlicher ".len(),
            PopupLookupCtx {
                primary_lang: Lang::De,
                source_dict_idx: Some(de_de_idx),
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::De);
        assert_eq!(res.groups[0].headword, "Stoff");

        // 3. Explicit ?query= link inside wty-de-en resolves in German (the dictionary's source lang).
        let (res, lang) = eng.lookup_in_popup_context(
            "Gift",
            0,
            PopupLookupCtx {
                primary_lang: Lang::De,
                source_dict_idx: Some(de_en_idx),
                is_explicit_link: true,
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::De);
        assert_eq!(res.groups[0].headword, "Gift");

        // 4. German example sentence inside wty-de-en resolves in German (separable verb!).
        let ex = "Er ruft seine Mutter an.";
        let (res, lang) = eng.lookup_in_popup_context(
            ex,
            ex.find("ruft").unwrap(),
            PopupLookupCtx {
                primary_lang: Lang::De,
                source_dict_idx: Some(de_en_idx),
                is_example_line: true,
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::De);
        assert_eq!(res.groups[0].headword, "anrufen");
        assert_eq!(res.groups[0].extra_spans.len(), 2);

        // 5. English word inside CC-CEDICT gloss resolves as English when an English dict is installed.
        let (res, lang) = eng.lookup_in_popup_context(
            "ferry crossing",
            0,
            PopupLookupCtx {
                primary_lang: Lang::Zh,
                source_dict_idx: Some(zh_en_idx),
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::En);
        assert_eq!(res.groups[0].headword, "ferry");

        // 6. Bilingual fallback even without source_dict metadata (French book -> English gloss).
        let (res, lang) = eng.lookup_in_popup_context(
            "poison",
            0,
            PopupLookupCtx {
                primary_lang: Lang::Fr,
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert_eq!(lang, Lang::En);
        assert_eq!(res.groups[0].headword, "poison");
    }

    #[test]
    fn popup_context_returns_empty_for_latin_when_no_latin_dicts_installed() {
        let (_dir, mut eng) = engine_with(Lang::Zh, "zh", &[("渡口", "n", "", "ferry")]);
        let (res, lang) = eng.lookup_in_popup_context(
            "ferry crossing",
            0,
            PopupLookupCtx {
                primary_lang: Lang::Zh,
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            5,
            true,
        );
        assert!(res.groups.is_empty());
        assert_eq!(lang, Lang::Zh);
    }

    #[test]
    fn korean_ending_lookup_matches_hyphenated_endings_and_avoids_nouns() {
        let (_dir, mut eng) = engine_with(
            Lang::Ko,
            "ko",
            &[
                ("-으면", "", "", "if; when (connective ending)"),
                ("면", "", "n", "noodle; face"),
                ("-었-", "", "", "past tense prefinal ending"),
                ("는", "", "", "topic particle"),
                ("는", "", "n", "fake noun collision"),
            ],
        );

        let res = eng.lookup_korean_ending_label("-(으)면", 3, false);
        assert_eq!(res.groups.len(), 1);
        assert_eq!(res.groups[0].headword, "-으면");

        let past = eng.lookup_korean_ending_label("-았/었-", 3, false);
        assert_eq!(past.groups.len(), 1);
        assert_eq!(past.groups[0].headword, "-었-");

        let topic = eng.lookup_korean_ending_label("-는 (contracted)", 3, false);
        assert_eq!(topic.groups.len(), 1);
        assert_eq!(topic.groups[0].headword, "는");
        assert_eq!(topic.groups[0].parts[0].glossaries.len(), 1);

        // Nested popup lookup on a hyphenated Korean ending works seamlessly.
        let (nested, lang) = eng.lookup_in_popup_context(
            "-(으)면",
            0,
            PopupLookupCtx {
                primary_lang: Lang::Ko,
                is_explicit_link: true,
                ..Default::default()
            },
            |_, _, _| None,
            |_| None,
            3,
            false,
        );
        assert_eq!(lang, Lang::Ko);
        assert_eq!(nested.groups.len(), 1);
        assert_eq!(nested.groups[0].headword, "-으면");
    }

    #[test]
    fn glossaries_within_dictionary_sort_by_score_descending_then_order() {
        let (_dir, mut eng) = engine_with_raw(
            Lang::Ko,
            "ko",
            &[
                serde_json::json!(["내", "내", "Noun", "n", 198, ["creek"], 1, "★"]),
                serde_json::json!(["내", "내", "Affix", "", 98, ["-nae suffix"], 2, ""]),
                serde_json::json!(["내", "내", "Noun", "n", 197, ["smell"], 3, "★"]),
                serde_json::json!([
                    "내",
                    "내",
                    "Pronoun",
                    "pn",
                    396,
                    ["I (before 가)"],
                    4,
                    "★★★"
                ]),
                serde_json::json!(["내", "내", "", "", 294, ["my (abbreviated 나의)"], 5, "★★"]),
                serde_json::json!(["동점", "동점", "Noun", "n", 100, ["first equal"], 6, ""]),
                serde_json::json!(["동점", "동점", "Noun", "n", 100, ["second equal"], 7, ""]),
            ],
        );
        let res = eng.lookup("내");
        let glosses: Vec<&str> = res.groups[0].parts[0]
            .glossaries
            .iter()
            .map(|g| g.json.as_deref().unwrap())
            .collect();
        assert_eq!(
            glosses,
            [
                r#"["I (before 가)"]"#,
                r#"["my (abbreviated 나의)"]"#,
                r#"["creek"]"#,
                r#"["smell"]"#,
                r#"["-nae suffix"]"#,
            ]
        );

        let tie = eng.lookup("동점");
        let tie_glosses: Vec<&str> = tie.groups[0].parts[0]
            .glossaries
            .iter()
            .map(|g| g.json.as_deref().unwrap())
            .collect();
        assert_eq!(tie_glosses, [r#"["first equal"]"#, r#"["second equal"]"#]);
    }

    #[test]
    fn korean_contraction_trace_and_marked_as_form_consistency() {
        let (_dir, mut eng) = engine_with_raw(
            Lang::Ko,
            "ko",
            &[
                serde_json::json!(["나", "나", "Pronoun", "pn", 398, ["I"], 1, "★★★"]),
                serde_json::json!(["내", "내", "", "", 294, ["my"], 2, "★★"]),
                serde_json::json!(["누구", "누구", "Pronoun", "pn", 398, ["who"], 3, "★★★"]),
                serde_json::json!(["그것", "그것", "Pronoun", "pn", 398, ["that"], 4, "★★★"]),
                serde_json::json!(["바다", "바다", "Noun", "n", 398, ["sea"], 5, "★★★"]),
                serde_json::json!(["먹다", "먹다", "Verb", "v", 398, ["to eat"], 6, "★★★"]),
                serde_json::json!(["하다", "하다", "Verb", "v", 500, ["to do"], 7, "★★★"]),
                serde_json::json!([
                    "간편하다",
                    "간편하다",
                    "Adjective",
                    "adj",
                    300,
                    ["simple"],
                    8,
                    "★★"
                ]),
                serde_json::json!(["정치", "정치", "Noun", "n", 400, ["politics"], 9, "★★★"]),
                serde_json::json!([
                    "정하다",
                    "정하다",
                    "Verb",
                    "v",
                    450,
                    ["to decide"],
                    10,
                    "★★★"
                ]),
            ],
        );

        // Possessive 내 → 나 gets -의 (contracted) and keeps form == "나" (matching highlighter).
        let (r, matched) = eng.lookup_korean_lemma("내 기분", "나", 1, true, 5, false);
        assert!(matched);
        assert_eq!(r.groups[0].headword, "나");
        assert_eq!(r.groups[0].trace, ["-의 (contracted)"]);
        let m = r.groups[0].marked_as("내 기분", Lang::Ko, None, |_| None);
        assert_eq!(
            (m.word.as_str(), m.form.as_str(), m.written.as_str()),
            ("나", "나", "내")
        );

        // Subject 내가 → 나 gets -가 (contracted); 내 가방 (space) stays -의 (contracted).
        let (r, _) = eng.lookup_korean_lemma("내가 했다", "나", 1, true, 5, false);
        assert_eq!(r.groups[0].trace, ["-가 (contracted)"]);
        let (r, _) = eng.lookup_korean_lemma("내 가방", "나", 1, true, 5, false);
        assert_eq!(r.groups[0].trace, ["-의 (contracted)"]);

        // Dative 내게 → 나 gets -에게 (contracted).
        let (r, _) = eng.lookup_korean_lemma("내게 줘", "나", 1, true, 5, false);
        assert_eq!(r.groups[0].trace, ["-에게 (contracted)"]);

        // 누가 → 누구 and 그게 → 그것 get contraction traces and base form keys.
        let (r, _) = eng.lookup_korean_lemma("누가 왔어", "누구", 1, true, 5, false);
        assert_eq!(r.groups[0].trace, ["-가 (contracted)"]);
        let m = r.groups[0].marked_as("누가 왔어", Lang::Ko, None, |_| None);
        assert_eq!(m.form, "누구");

        let (r, _) = eng.lookup_korean_lemma("그게 좋아", "그것", 2, true, 5, false);
        assert_eq!(r.groups[0].trace, ["-이 (contracted)"]);
        let m = r.groups[0].marked_as("그게 좋아", Lang::Ko, None, |_| None);
        assert_eq!(m.form, "그것");

        // Noun ending in 다 with contracted particle (바단 → 바다) stays on base form "바다".
        let (r, _) = eng.lookup_korean_lemma("바단 넓다", "바다", 2, true, 5, false);
        assert_eq!(r.groups[0].headword, "바다");
        assert_eq!(r.groups[0].trace, ["-는 (contracted)"]);
        let m = r.groups[0].marked_as("바단 넓다", Lang::Ko, None, |_| None);
        assert_eq!(m.form, "바다");

        // Conjugated verb still splits by surface form when match_word_forms is off.
        let (r, _) = eng.lookup_korean_lemma("먹었어요", "먹다", 4, true, 5, false);
        assert_eq!(r.groups[0].headword, "먹다");
        let m = r.groups[0].marked_as("먹었어요", Lang::Ko, None, |_| None);
        assert_eq!((m.word.as_str(), m.form.as_str()), ("먹다", "먹었어요"));

        // Pre-1988 -읍니다 matches the full 4-char span with both -았/었- and -읍니다.
        let r = eng.lookup_limit("했읍니다.", 5, false);
        assert_eq!(r.groups[0].headword, "하다");
        assert_eq!(r.groups[0].matched, 4);
        assert_eq!(r.groups[0].trace, ["-읍니다", "-았/었-"]);

        // 하-contraction matches 간편치 → 간편하다, while exact noun 정치 stays 정치.
        let r = eng.lookup_limit("간편치 않다", 5, false);
        assert_eq!(r.groups[0].headword, "간편하다");
        assert_eq!(r.groups[0].matched, 3);
        let r = eng.lookup_limit("정치가", 5, false);
        assert_eq!(r.groups[0].headword, "정치");
        assert!(r.groups.iter().all(|g| g.headword != "정하다"));
    }

    #[test]
    fn indonesian_compounds_reduplication_root_fallback_and_ipa_dedup() {
        let (_dir, mut eng) = engine_with(
            Lang::Id,
            "wty-id-en",
            &[
                ("rumah sakit", "n", "", "hospital"),
                ("tanggung jawab", "n", "", "responsibility"),
                ("anak", "n", "", "child"),
                ("membaca", "v", "", "to read"),
                ("baca", "v", "", "read (root)"),
                ("pembaca", "n", "", "reader"),
                ("rumah", "n", "", "house"),
                ("sakit", "adj", "", "sick"),
            ],
        );

        // 1. Compound with enclitic on the LAST word (`rumah sakitnya` → `rumah sakit`)
        let sent = "Dia pergi ke rumah sakitnya kemarin.";
        let res = eng.lookup_latin_in_context_hinted(
            Lang::Id,
            sent,
            sent.find("rumah").unwrap(),
            None,
            6,
            true,
        );
        assert_eq!(res.groups[0].headword, "rumah sakit", "{:?}", res.groups);
        assert!(
            res.groups[0].gender.is_none(),
            "Indonesian must never show gender badges"
        );

        // 2. Compound with prefix on the FIRST word (`bertanggung jawab` → `tanggung jawab`)
        let sent2 = "Mereka bertanggung jawab atas kejadian itu.";
        let res2 = eng.lookup_latin_in_context_hinted(
            Lang::Id,
            sent2,
            sent2.find("bertanggung").unwrap(),
            None,
            6,
            true,
        );
        assert_eq!(
            res2.groups[0].headword, "tanggung jawab",
            "{:?}",
            res2.groups
        );

        // 3. Doubled word with enclitic selects the whole hyphenated token (`anak-anaknya` → `anak`)
        let sent3 = "Semua anak-anaknya bermain di taman.";
        let res3 = eng.lookup_latin_in_context_hinted(
            Lang::Id,
            sent3,
            sent3.find("anak-anaknya").unwrap() + 6,
            None,
            6,
            true,
        );
        assert_eq!(res3.groups[0].headword, "anak", "{:?}", res3.groups);

        // 4. Passive & proclitic verb resolve to `membaca` and root `baca`
        let sent4 = "Buku itu dibaca dan kubaca lagi.";
        let res4 = eng.lookup_latin_in_context_hinted(
            Lang::Id,
            sent4,
            sent4.find("dibaca").unwrap(),
            None,
            6,
            true,
        );
        let heads4: Vec<&str> = res4.groups.iter().map(|g| g.headword.as_str()).collect();
        assert!(heads4.contains(&"membaca"), "{heads4:?}");
        assert!(heads4.contains(&"baca"), "{heads4:?}");

        // 5. IPA deduplication preserves both `/e/` and `/ə/` readings (`teras`, `apel`)
        assert_eq!(
            normalize_id_ipa_key("/ˈteras/"),
            normalize_id_ipa_key("[ˈt̪e.ras]")
        );
        assert_ne!(
            normalize_id_ipa_key("/ˈteras/"),
            normalize_id_ipa_key("/təˈras/")
        );
        assert_ne!(
            normalize_id_ipa_key("[ˈapɛl]"),
            normalize_id_ipa_key("[ˈapəl]")
        );
    }

    #[test]
    fn a_word_that_is_only_a_form_shows_its_base_words_meaning() {
        let entry = |word: &str, tags: &str, gloss: &str| {
            serde_json::json!([
                word, "", tags, "", 0,
                [{"type": "structured-content", "content": [
                    {"tag": "div", "content": [{"tag": "details", "content": [
                        {"tag": "summary", "content": "Etymology"}, "From Malay."]}]},
                    {"tag": "ol", "content": [{"tag": "li", "content": gloss}]},
                    {"tag": "div", "data": {"content": "backlink"},
                     "content": [{"tag": "a", "href": "https://x", "content": "Wiktionary"}]}
                ]}], 0, ""
            ])
        };
        let (_dir, mut eng) = engine_with_raw(
            Lang::Id,
            "id",
            &[
                entry("membaca", "v", "active of baca"),
                entry("baca", "v", "to read"),
                entry("gelas", "n", "glass of baca"),
            ],
        );
        let mut look = |w: &str| {
            let r = eng.lookup_latin_in_context(Lang::Id, w, 0, 4, true);
            r.groups[0].clone()
        };
        let g = look("membaca");
        assert_eq!(g.headword, "membaca");
        let texts: Vec<String> = g.parts[0]
            .glossaries
            .iter()
            .flat_map(|gl| {
                super::super::gloss::gloss_lines_with_plain(
                    gl.json.as_ref().unwrap().as_bytes(),
                    None,
                )
                .1
            })
            .collect();
        assert_eq!(
            texts
                .iter()
                .filter(|t| *t != "Wiktionary")
                .collect::<Vec<_>>(),
            ["active of baca", "baca", "to read"]
        );
        assert_eq!(g.parts[0].glossaries[1].base.as_deref(), Some("baca"));
        // Its one-line meaning is what the base word means.
        assert_eq!(super::super::gloss::first_sense(&texts), "to read");
        // "of" in an ordinary definition is not a form.
        assert_eq!(look("gelas").parts[0].glossaries.len(), 1);
    }

    #[test]
    #[ignore = "imports real wty-id-en/id/ipa zips from HANSTAT_ID_ORACLE and measures popup hit rate (§5.8)"]
    fn evaluate_indonesian_popup_coverage() {
        let dir = std::env::var("HANSTAT_ID_ORACLE").expect("set HANSTAT_ID_ORACLE");
        let base = std::path::Path::new(&dir);
        let tmp = std::env::temp_dir().join(format!("hanstat_id_popup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        for zip_name in ["wty-id-en.zip", "wty-id-id.zip", "wty-id-ipa.zip"] {
            let p = base.join("dicts").join(zip_name);
            let prog = crate::import::Progress::default();
            let (_id, meta) = crate::manage::install(&tmp, &p, None, &prog, &cancel, |_| Ok(()))
                .expect("install id dict");
            assert_eq!(
                meta.declared_lang().or(meta.detected_lang),
                Some(Lang::Id),
                "{zip_name} resolved wrong lang: {:?}",
                meta
            );
        }
        let (mut eng, errs) = Engine::load(&tmp, None);
        assert!(errs.is_empty(), "engine load errors: {errs:?}");
        println!(
            "Loaded {} dicts: {:?}",
            eng.dicts.len(),
            eng.dicts
                .iter()
                .map(|d| (&d.title, d.lang, d.target_lang, d.pron))
                .collect::<Vec<_>>()
        );

        // Verify `e` / `ə` IPA rendering on key words (§6.4)
        for w in [
            "teras", "apel", "bebek", "mental", "merah", "benar", "besar", "enak", "seri",
        ] {
            let pr = eng.pron_in(Lang::Id, w);
            println!("  IPA {w}: {pr:?}");
            assert!(!pr.is_empty(), "missing IPA for {w}");
        }
        let teras_pr = eng.pron_in(Lang::Id, "teras");
        assert!(
            teras_pr.iter().any(|p| p.contains('ə')) && teras_pr.iter().any(|p| p.contains('e')),
            "teras must keep both /e/ and /ə/ IPA readings: {teras_pr:?}"
        );

        // Measure popup hit rate on unseen UD_Indonesian-PUD sentences (running non-PROPN words)
        let conllu = std::fs::read_to_string(base.join("ud/id_pud-ud-test.conllu"))
            .expect("read id_pud-ud-test.conllu");
        let mut hit = 0usize;
        let mut tot = 0usize;
        let mut miss_counts: HashMap<String, usize> = HashMap::new();
        let mut cur_text = String::new();
        let mut propns: HashSet<String> = HashSet::new();

        let eval_sent = |eng: &mut Engine,
                         sent: &str,
                         propns: &HashSet<String>,
                         hit: &mut usize,
                         tot: &mut usize,
                         miss_counts: &mut HashMap<String, usize>| {
            if sent.is_empty() {
                return;
            }
            for span in hanstat_reading_core::eu_morph::tokenize_latin_spans(sent) {
                let tok = &sent[span.clone()];
                let low = tok.to_lowercase();
                if tok.len() < 2
                    || propns.contains(&low)
                    || !tok.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
                {
                    continue;
                }
                *tot += 1;
                let res =
                    eng.lookup_latin_in_context_hinted(Lang::Id, sent, span.start, None, 4, true);
                if !res.groups.is_empty() {
                    *hit += 1;
                } else {
                    *miss_counts.entry(low).or_default() += 1;
                }
            }
        };

        for line in conllu.lines() {
            if let Some(t) = line.strip_prefix("# text = ") {
                cur_text = t.to_owned();
                propns.clear();
            } else if line.is_empty() {
                eval_sent(
                    &mut eng,
                    &cur_text,
                    &propns,
                    &mut hit,
                    &mut tot,
                    &mut miss_counts,
                );
                cur_text.clear();
                propns.clear();
            } else if !line.starts_with('#') {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() >= 4 && matches!(cols[3], "PROPN" | "X" | "SYM") {
                    propns.insert(cols[1].to_lowercase());
                }
            }
        }
        eval_sent(
            &mut eng,
            &cur_text,
            &propns,
            &mut hit,
            &mut tot,
            &mut miss_counts,
        );

        let pct = 100.0 * hit as f64 / tot.max(1) as f64;
        let mut misses: Vec<(String, usize)> = miss_counts.into_iter().collect();
        misses.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        println!(
            "UD_Indonesian-PUD popup hit rate: {hit}/{tot} ({pct:.2}%), {} unique misses",
            misses.len()
        );
        println!("Top 30 misses: {:?}", &misses[..misses.len().min(30)]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

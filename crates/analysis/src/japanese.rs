//! Japanese morphology with Sudachi (sudachi.rs, Apache-2.0) and a SudachiDict
//! system dictionary (Apache-2.0), shared by the desktop and Android.
//!
//! The dictionary is a file the platform downloads; [`Analyzer::load`] maps
//! it. Text is analysed in split mode C (named-entity-sized units, the
//! closest to a learner's word), and each unit also carries its mode B and
//! mode A parts, so counting can fall back to shorter units when a long one
//! is not a dictionary headword (see `docs/japanese-plan.md` §3.1).
//!
//! Sudachi maps every morpheme back to the input as given, so the byte
//! ranges here index the original paragraph.

use crate::analyze::{SectionStats, class_index};
use hanstat_reading_core::chars::{self, Class};
use hanstat_reading_core::vocab::{self, Curriculum};
use rayon::prelude::*;
use std::ops::Range;
use std::path::Path;
use sudachi::analysis::Mode;
use sudachi::analysis::mlist::MorphemeList;
use sudachi::analysis::stateful_tokenizer::StatefulTokenizer;
use sudachi::config::Config;
use sudachi::dic::build::DictBuilder;
use sudachi::dic::dictionary::JapaneseDictionary;
use sudachi::dic::storage::{Storage, SudachiDicData};

/// The forced names [`Analyzer::load_with_names`] uses: trimmed, usable,
/// sorted, without repeats.
pub fn clean_names(names: &[String]) -> Vec<String> {
    let mut names: Vec<String> = names
        .iter()
        .map(|n| n.trim())
        .filter(|n| usable_name(n))
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// A forced name Sudachi can take as one dictionary word: one run of
/// kana, kanji and letters (no spaces, commas or quotes, which the CSV
/// lexicon would misread), at most 64 bytes.
fn usable_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, 'ー' | '・' | '々'))
}

/// Sudachi refuses input over about 49 KB (`u16::MAX / 4 * 3` bytes, its
/// `MAX_LENGTH`); text is cut into pieces well below that, at sentence ends.
const MAX_CHUNK: usize = 16 * 1024;

/// One unit of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// As the text writes it.
    pub surface: String,
    /// Where, in bytes of the text analysed.
    pub bytes: Range<usize>,
    /// Sudachi's six part-of-speech fields (名詞, 普通名詞, 一般, *, *, *).
    pub pos: Vec<String>,
    /// The dictionary form, spelled as the text spells it (分かっ → 分かる).
    pub dictionary_form: String,
    /// The dictionary's normalized form, which merges spellings (附属 → 付属).
    pub normalized_form: String,
    /// The reading in katakana.
    pub reading: String,
    /// Not in the dictionary (made by an out-of-vocabulary plugin).
    pub oov: bool,
}

/// A mode C unit with its shorter splits (empty when it doesn't split).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub unit: Unit,
    pub mode_b: Vec<Unit>,
    pub mode_a: Vec<Unit>,
}

/// Whether `u` continues an inflected word: an auxiliary verb, a
/// conjunctive particle that attaches to the inflected form, an auxiliary
/// verb used after て, or a suffix that inflects an adjective or verb.
pub fn continues_inflection(prev: &Unit, u: &Unit) -> bool {
    let p = |i: usize| u.pos.get(i).map(String::as_str).unwrap_or("");
    let d = u.dictionary_form.as_str();
    match p(0) {
        // Copulas and hearsay/likeness auxiliaries stand apart from the
        // word in a dictionary: 食べるらしい looks up 食べる then らしい.
        // Past だ after an 音便 stem (読んだ), not the copula.
        "助動詞" if d == "だ" => prev.pos.get(5).is_some_and(|f| f.starts_with("連用形")),
        "助動詞" => !matches!(
            d,
            "だ" | "です"
                | "らしい"
                | "みたい"
                | "ようだ"
                | "そうだ"
                | "べし"
                | "まい"
                | "や"
                | "じゃ"
        ),
        "助詞" => {
            p(1) == "接続助詞"
                && matches!(
                    u.surface.as_str(),
                    "て" | "で" | "ば" | "たり" | "だり" | "ちゃ" | "じゃ"
                )
        }
        "動詞" => {
            // いる, しまう, おく after て/で only (多くいる is 多い + いる).
            let after_te = matches!(prev.surface.as_str(), "て" | "で")
                || !matches!(
                    d,
                    "いる" | "居る" | "しまう" | "仕舞う" | "おく" | "置く" | "おる"
                );
            after_te
                && p(1) == "非自立可能"
                && matches!(
                    d,
                    "いる"
                        | "居る"
                        | "しまう"
                        | "仕舞う"
                        | "おく"
                        | "置く"
                        | "おる"
                        | "居る_"
                        | "ちゃう"
                        | "じゃう"
                        | "すぎる"
                        | "過ぎる"
                        | "とく"
                        | "どく"
                        | "てる"
                        | "でる"
                )
        }
        "形状詞" => p(1) == "助動詞語幹" && u.surface == "そう",
        "接尾辞" => matches!(
            u.surface.as_str(),
            "さ" | "み" | "がる" | "がっ" | "がら" | "がり" | "げ"
        ),
        _ => false,
    }
}

/// Mode B units of `tokens` (auxiliaries apart from their verb).
pub fn mode_b_units(tokens: &[Token]) -> Vec<&Unit> {
    tokens
        .iter()
        .flat_map(|t| {
            if t.mode_b.is_empty() {
                std::slice::from_ref(&t.unit).iter()
            } else {
                t.mode_b.iter()
            }
        })
        .collect()
}

/// The word that starts at byte `at` of the text `units` were cut from,
/// with the units that inflect it (食べ|させ|られ|なかっ|た): its bytes and
/// its first unit. `None` if no unit starts there, or the unit there only
/// inflects the one before it.
pub fn inflected_word_at<'a>(units: &[&'a Unit], at: usize) -> Option<(Range<usize>, &'a Unit)> {
    match word_at(units, at)? {
        (r, u, false) => Some((r, u)),
        _ => None,
    }
}

/// [`inflected_word_at`], also for a unit that only inflects the one before
/// it (the で, or the いた, of 呼んでいた): the bool says it does.
pub fn word_at<'a>(units: &[&'a Unit], at: usize) -> Option<(Range<usize>, &'a Unit, bool)> {
    let i = units.iter().position(|u| u.bytes.start == at)?;
    let u = units[i];
    let inner = i > 0 && continues_inflection(units[i - 1], u);
    let mut j = i + 1;
    if matches!(u.pos.first().map(String::as_str), Some("動詞" | "形容詞")) {
        while j < units.len() && continues_inflection(units[j - 1], units[j]) {
            j += 1;
        }
    }
    Some((u.bytes.start..units[j - 1].bytes.end, u, inner))
}

/// Lookup hint produced from Sudachi tokens at a byte offset, shared by
/// desktop (`src/japanese.rs::hint_at`) and Android (`crates/android-reader/src/japanese.rs::hint_at_start`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordHint {
    pub len: usize,
    pub forms: Vec<String>,
    pub reading: String,
    pub inner: bool,
    pub key: String,
    pub plain: bool,
}

/// Build a dictionary-lookup hint for the Sudachi word starting at byte `at` of `para`.
pub fn word_hint_at(para: &str, tokens: &[Token], at: usize) -> Option<WordHint> {
    let units = mode_b_units(tokens);
    let (bytes, u, inner) = word_at(&units, at)?;
    let len = para.get(bytes.clone())?.chars().count();
    let mut forms = vec![u.dictionary_form.clone()];
    if !u.normalized_form.is_empty() && u.normalized_form != u.dictionary_form {
        forms.push(u.normalized_form.clone());
    }
    let plain = bytes.len() == u.bytes.len();
    let reading = if plain && u.surface == u.dictionary_form {
        hanstat_reading_core::ja::to_hiragana(&u.reading)
    } else {
        String::new()
    };
    Some(WordHint {
        len,
        forms,
        reading,
        inner,
        key: u.key().to_owned(),
        plain,
    })
}

/// A loaded system dictionary. Read-only: analysed from several threads.
pub struct Analyzer {
    dict: JapaneseDictionary,
    /// The forced names in the user dictionary, sorted.
    names: Vec<String>,
}

/// The part of speech forced names get.
const NAME_POS: [&str; 6] = ["名詞", "固有名詞", "人名", "一般", "*", "*"];

/// Full names the system dictionary has as 名詞,固有名詞,人名,一般: where
/// forced names take their connection ids from.
const NAME_PROBES: [&str; 4] = ["徳川家康", "織田信長", "坂本龍馬", "豊臣秀吉"];

impl Analyzer {
    /// Map the system dictionary `dic` (`system_core.dic`), with Sudachi's
    /// default settings and resources (built into the crate).
    pub fn load(dic: &Path) -> Result<Analyzer, String> {
        let dict = Self::dictionary(dic, None)?;
        Ok(Analyzer {
            dict,
            names: Vec::new(),
        })
    }

    /// [`Analyzer::load`] with `names` as single words: a user dictionary
    /// built in memory, each a 人名 with a cost Sudachi works out, so a name
    /// the system dictionary doesn't know (去思, タッくん) is not cut up.
    /// Names that are not one run of kana/kanji/letters are left out.
    pub fn load_with_names(dic: &Path, names: &[String]) -> Result<Analyzer, String> {
        let base = Self::load(dic)?;
        let names = clean_names(names);
        if names.is_empty() {
            return Ok(base);
        }
        let user = base.user_dictionary(&names)?;
        let dict = Self::dictionary(dic, Some(user))?;
        Ok(Analyzer { dict, names })
    }

    /// The forced names this analyzer was loaded with, sorted.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    fn dictionary(dic: &Path, user: Option<Vec<u8>>) -> Result<JapaneseDictionary, String> {
        let cfg = Config::new(None, None, Some(dic.to_path_buf()))
            .map_err(|e| format!("Sudachi settings: {e}"))?;
        let cant = |e: &dyn std::fmt::Display| {
            format!("Cannot load the Sudachi dictionary {}: {e}", dic.display())
        };
        let file = std::fs::File::open(dic).map_err(|e| cant(&e))?;
        // SAFETY: the dictionary file is ours (downloaded and checked into
        // the models folder) and not written while mapped.
        let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| cant(&e))?;
        let mut data = SudachiDicData::new(Storage::File(map));
        if let Some(user) = user {
            data.add_user(Storage::Owned(user));
        }
        JapaneseDictionary::from_cfg_storage(&cfg, data).map_err(|e| cant(&e))
    }

    /// The compiled user dictionary of `names` (cleaned, non-empty).
    fn user_dictionary(&self, names: &[String]) -> Result<Vec<u8>, String> {
        let (left, right) = self.name_connection()?;
        let mut w = Worker::new(&self.dict);
        let mut csv = String::new();
        for name in names {
            // The reading the system dictionary gives the name's parts.
            let reading: String = w
                .tokens(name)?
                .iter()
                .map(|t| t.unit.reading.as_str())
                .collect();
            let reading = if reading.is_empty() {
                name.as_str()
            } else {
                &reading
            };
            // Surface, ids, cost (i16::MIN: Sudachi works it out), headword,
            // part of speech, reading, normalized and dictionary form, split
            // mode A (never split), no splits, structure or synonyms.
            csv.push_str(&format!(
                "{name},{left},{right},{},{name},{},{reading},{name},*,A,*,*,*,*\n",
                i16::MIN,
                NAME_POS.join(","),
            ));
        }
        let fail = |e: &dyn std::fmt::Display| format!("Cannot build the name dictionary: {e}");
        let mut b = DictBuilder::new_user(&self.dict);
        b.read_lexicon(csv.as_bytes()).map_err(|e| fail(&e))?;
        b.resolve().map_err(|e| fail(&e))?;
        let mut out = Vec::new();
        b.compile(&mut out).map_err(|e| fail(&e))?;
        Ok(out)
    }

    /// The left and right connection ids of a system 人名 entry.
    fn name_connection(&self) -> Result<(i16, i16), String> {
        let mut tok = StatefulTokenizer::new(&self.dict, Mode::C);
        let mut list = MorphemeList::empty(&self.dict);
        for probe in NAME_PROBES {
            tok.reset().push_str(probe);
            tok.do_tokenize().map_err(|e| e.to_string())?;
            list.collect_results(&mut tok).map_err(|e| e.to_string())?;
            for m in list.iter() {
                if !m.is_oov() && m.part_of_speech().iter().eq(NAME_POS.iter()) {
                    let (l, r, _) = self.dict.lexicon().get_word_param(m.word_id());
                    return Ok((l, r));
                }
            }
        }
        Err("The Sudachi dictionary has no person-name entry to copy".to_owned())
    }

    /// The tokens of `text`.
    pub fn tokens(&self, text: &str) -> Result<Vec<Token>, String> {
        let mut w = Worker::new(&self.dict);
        w.tokens(text)
    }

    /// The tokens of each text, in parallel.
    pub fn tokens_many(&self, texts: &[&str]) -> Vec<Result<Vec<Token>, String>> {
        texts
            .par_iter()
            .map_init(|| Worker::new(&self.dict), |w, t| w.tokens(t))
            .collect()
    }
}

/// A tokenizer and its result lists, reused from text to text.
struct Worker<'a> {
    tok: StatefulTokenizer<&'a JapaneseDictionary>,
    list: MorphemeList<&'a JapaneseDictionary>,
    split: MorphemeList<&'a JapaneseDictionary>,
}

impl<'a> Worker<'a> {
    fn new(dict: &'a JapaneseDictionary) -> Self {
        Worker {
            tok: StatefulTokenizer::new(dict, Mode::C),
            list: MorphemeList::empty(dict),
            split: MorphemeList::empty(dict),
        }
    }

    fn tokens(&mut self, text: &str) -> Result<Vec<Token>, String> {
        let mut out = Vec::new();
        for (start, chunk) in chunks(text) {
            self.tok.reset().push_str(chunk);
            self.tok.do_tokenize().map_err(|e| e.to_string())?;
            self.list
                .collect_results(&mut self.tok)
                .map_err(|e| e.to_string())?;
            for i in 0..self.list.len() {
                let unit = unit(&self.list, i, start);
                let mode_b = self.parts(Mode::B, i, start)?;
                let mode_a = self.parts(Mode::A, i, start)?;
                out.push(Token {
                    unit,
                    mode_b,
                    mode_a,
                });
            }
        }
        Ok(out)
    }

    /// Unit `i`'s parts in `mode`, if it splits into more than one.
    fn parts(&mut self, mode: Mode, i: usize, start: usize) -> Result<Vec<Unit>, String> {
        // `split_into` appends to the list: empty it first.
        self.split.clear();
        let split = self
            .list
            .split_into(mode, i, &mut self.split)
            .map_err(|e| e.to_string())?;
        if !split || self.split.len() < 2 {
            return Ok(Vec::new());
        }
        Ok((0..self.split.len())
            .map(|j| unit(&self.split, j, start))
            .collect())
    }
}

/// What a unit is for counting (`docs/japanese-plan.md` §3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A word learners learn: counted under its key.
    Word,
    /// A proper noun: a word, and a name.
    Name,
    /// Particles, auxiliaries, prefixes and suffixes: the grammar table.
    Grammar,
    Number,
    /// Latin letters (an English word in the text).
    Foreign,
    /// Punctuation, symbols, whitespace.
    Symbol,
}

impl Unit {
    pub fn kind(&self) -> Kind {
        let pos = |i: usize| self.pos.get(i).map_or("", String::as_str);
        if self.surface.chars().all(|c| !c.is_alphanumeric()) {
            return Kind::Symbol;
        }
        match pos(0) {
            "補助記号" | "記号" | "空白" => Kind::Symbol,
            "助詞" | "助動詞" | "接頭辞" | "接尾辞" => Kind::Grammar,
            _ if pos(1) == "数詞" || self.surface.chars().all(|c| c.is_numeric()) => Kind::Number,
            _ if self
                .surface
                .chars()
                .all(|c| c.is_ascii_alphabetic() || c.is_ascii_punctuation())
                || self
                    .surface
                    .chars()
                    .all(|c| ('\u{FF21}'..='\u{FF5A}').contains(&c)) =>
            {
                Kind::Foreign
            }
            _ if pos(1) == "固有名詞" => Kind::Name,
            _ => Kind::Word,
        }
    }

    /// The word's key: the normalized form, which merges spellings and
    /// inflections (わかった, 分かる → 分かる; 附属 → 付属); but a word the text
    /// writes in kana that is normally written so keeps its kana dictionary
    /// form, as the normalized form gives a spelling learners never see
    /// (する → 為る, いる → 居る, それ → 其れ, この → 此の, こと → 事): auxiliary-like
    /// verbs and adjectives (非自立可能), pronouns, pre-noun adjectivals,
    /// conjunctions, interjections, adverbs and nouns.
    pub fn key(&self) -> &str {
        let pos = |i: usize| self.pos.get(i).map_or("", String::as_str);
        let kana_word = !self.dictionary_form.is_empty()
            && self.dictionary_form.chars().all(chars::is_kana)
            && (pos(1) == "非自立可能"
                || pos(2) == "助動詞語幹"
                || matches!(
                    pos(0),
                    "代名詞" | "連体詞" | "接続詞" | "感動詞" | "副詞" | "名詞"
                ));
        if self.normalized_form.is_empty() || kana_word {
            &self.dictionary_form
        } else {
            &self.normalized_form
        }
    }

    /// The grammar table's entry: dictionary form and part of speech (た / 助動詞).
    pub fn grammar_entry(&self) -> String {
        format!(
            "{} / {}",
            self.dictionary_form,
            self.pos.first().map_or("", String::as_str)
        )
    }
}

impl Token {
    /// The units counted for this token: the mode C unit, unless `known`
    /// says its key is not a headword; then its mode B parts, or its mode A
    /// parts if a B part is not one either (lexicon-guided granularity, plan
    /// §3.1). Without `known`, the mode C unit.
    pub fn counted(&self, known: Option<&dyn Fn(&str) -> bool>) -> &[Unit] {
        let Some(known) = known else {
            return std::slice::from_ref(&self.unit);
        };
        let headwords = |units: &[Unit]| {
            units
                .iter()
                .filter(|u| matches!(u.kind(), Kind::Word))
                .all(|u| known(u.key()))
        };
        if !matches!(self.unit.kind(), Kind::Word) || known(self.unit.key()) {
            std::slice::from_ref(&self.unit)
        } else if !self.mode_b.is_empty() && headwords(&self.mode_b) {
            &self.mode_b
        } else if !self.mode_a.is_empty() {
            &self.mode_a
        } else if !self.mode_b.is_empty() {
            &self.mode_b
        } else {
            std::slice::from_ref(&self.unit)
        }
    }
}

/// Kana and kanji, the characters a Japanese text is counted in.
pub fn is_counted_char(c: char) -> bool {
    chars::is_kana(c) || chars::is_han(c)
}

/// Count one Japanese paragraph into `stats`: kana and kanji as
/// characters (kanji are the `han` entries that are Han), words under their
/// keys, grammar, names, numbers and foreign words. `tokens` are Sudachi's
/// tokens of `text`; `known` as in [`Token::counted`].
pub fn count_paragraph(
    stats: &mut SectionStats,
    text: &str,
    tokens: &[Token],
    known: Option<&dyn Fn(&str) -> bool>,
) {
    use unicode_normalization::UnicodeNormalization;
    for c in text.nfc() {
        if is_counted_char(c) {
            stats.class_counts[0] += 1;
            *stats.han.entry(c).or_default() += 1;
        } else {
            match chars::classify(c) {
                // Counted above: kana and kanji only reach here as other marks.
                Class::Han => stats.class_counts[class_index(Class::Letter)] += 1,
                class => stats.class_counts[class_index(class)] += 1,
            }
        }
    }
    let units: Vec<&Unit> = tokens.iter().flat_map(|t| t.counted(known)).collect();
    // Names Sudachi cut up (李斎 → 李 + 斎) count as their whole run; their
    // pieces are not names on their own.
    let mut in_run = vec![false; units.len()];
    for run in name_runs(&units) {
        let name: String = units[run.clone()]
            .iter()
            .map(|u| u.surface.as_str())
            .collect();
        *stats.proper_names.entry(name).or_default() += 1;
        in_run[run].fill(true);
    }
    let mut words = false;
    let mut open_sentence = false;
    for (i, u) in units.into_iter().enumerate() {
        match u.kind() {
            Kind::Word | Kind::Name => {
                if u.kind() == Kind::Name && !in_run[i] {
                    *stats.proper_names.entry(u.key().to_owned()).or_default() += 1;
                }
                *stats.words.entry(u.key().to_owned()).or_default() += 1;
                words = true;
                open_sentence = true;
            }
            Kind::Grammar => {
                *stats.grammar.entry(u.grammar_entry()).or_default() += 1;
            }
            Kind::Number => stats.numbers += 1,
            Kind::Foreign => {
                *stats
                    .foreign_words
                    .entry(u.surface.to_lowercase())
                    .or_default() += 1;
            }
            Kind::Symbol => {
                if open_sentence && u.pos.get(1).is_some_and(|p| p == "句点") {
                    stats.sentences += 1;
                    open_sentence = false;
                }
            }
        }
    }
    if words {
        stats.paragraphs += 1;
        if open_sentence {
            stats.sentences += 1;
        }
    }
}

/// The words of a short text (an Anki field, a word-list line) as analysis
/// keys, in order, without repeats: 分かった → 分かる.
pub fn field_keys(an: &Analyzer, text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for t in an.tokens(text)? {
        let u = &t.unit;
        if matches!(u.kind(), Kind::Word | Kind::Name) && !out.iter().any(|k| k == u.key()) {
            out.push(u.key().to_owned());
        }
    }
    Ok(out)
}

/// JLPT levels as stored: 1 = N5 (easiest) … 5 = N1, so a higher level is
/// harder, as in the other lists. Shown with [`level_name`].
pub const LEVELS: [u8; 5] = [1, 2, 3, 4, 5];

/// "N5" for level 1 … "N1" for level 5.
pub fn level_name(level: u8) -> String {
    format!("N{}", 6u8.saturating_sub(level))
}

/// (number, key, whether the row is marked `alt`) for each data row.
fn tsv_rows(tsv: &'static str) -> impl Iterator<Item = (u32, &'static str, bool)> {
    tsv.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut f = l.split('\t');
        let n = f.next()?.parse().ok()?;
        let key = f.next()?;
        Some((n, key, f.next() == Some("alt")))
    })
}

/// The unofficial JLPT lists (Jonathan Waller, CC BY; `data/JLPT-LICENSE.txt`)
/// by analysis key: (level, key), shared with Android
/// (`hanstat_reading_core::vocab`). A word may be listed under its key, its
/// normalized form and its kana spelling (出来る, できる), so a book's word
/// finds its level however it is written.
pub fn curriculum_words() -> impl Iterator<Item = (u8, &'static str)> {
    vocab::entries(Curriculum::Jlpt).iter().copied()
}

/// How many words the JLPT list has at `level`, each counted once however
/// many spellings it is listed under.
pub fn level_word_count(level: u8) -> usize {
    vocab::level_word_count(Curriculum::Jlpt, level)
}

/// The JLPT level of an analysis key ([`Unit::key`]), see [`LEVELS`].
pub fn curriculum_level(key: &str) -> Option<u8> {
    vocab::word_level(Curriculum::Jlpt, key)
}

/// The Jiten list unpacked: its text, and where each data line starts. The
/// file is sorted by key, so the lines are binary-searched as they are
/// (about 7 MB in all, against twice that for a map of 310,000 keys).
struct Ranks {
    text: String,
    lines: Vec<u32>,
}

impl Ranks {
    fn load() -> Ranks {
        use std::io::Read;
        let mut text = String::new();
        if let Err(e) =
            flate2::read::GzDecoder::new(&include_bytes!("../../../data/Jiten-Novel.tsv.gz")[..])
                .read_to_string(&mut text)
        {
            eprintln!("Japanese frequency list: {e}");
            text.clear();
        }
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if !line.starts_with('#') && line.contains('\t') {
                lines.push(at as u32);
            }
            at += line.len();
        }
        let r = Ranks { text, lines };
        debug_assert!(r.lines.is_sorted_by(|&a, &b| r.row(a).1 <= r.row(b).1));
        r
    }

    /// (rank, key) of the line starting at `at`.
    fn row(&self, at: u32) -> (&str, &str) {
        let line = &self.text[at as usize..];
        let line = line.split('\n').next().unwrap_or_default();
        line.split_once('\t').unwrap_or_default()
    }
}

/// A word's rank in the Jiten Novel frequency list (1 = most frequent; CC
/// BY-SA 4.0, `data/Jiten-LICENSE.txt`), by analysis key. The whole list is
/// bundled, unpacked on first use.
pub fn frequency_rank(key: &str) -> Option<u32> {
    use std::sync::LazyLock;
    static RANKS: LazyLock<Ranks> = LazyLock::new(Ranks::load);
    let r = &*RANKS;
    let i = r.lines.binary_search_by(|&at| r.row(at).1.cmp(key)).ok()?;
    r.row(r.lines[i]).0.parse().ok()
}

/// Jiten Novel frequency rank for a Japanese dictionary headword or analysis
/// key, trying hiragana for all-kana katakana forms (matching dictionary lookup).
pub fn jiten_rank_for_headword(headword: &str) -> Option<u32> {
    frequency_rank(headword).or_else(|| {
        headword
            .chars()
            .all(chars::is_kana)
            .then(|| frequency_rank(&hanstat_reading_core::ja::to_hiragana(headword)))
            .flatten()
    })
}

/// Approximate JLPT-equivalent band (`1` = `≈ N5` … `5` = `≈ N1`) from a Jiten
/// Novel frequency rank for words absent from Jonathan Waller's JLPT lists.
/// Returns `None` for rare/literary words above rank 35,000.
pub fn frequency_band(rank: u32) -> Option<u8> {
    match rank {
        1..=1_500 => Some(1),
        1_501..=3_500 => Some(2),
        3_501..=8_000 => Some(3),
        8_001..=18_000 => Some(4),
        18_001..=35_000 => Some(5),
        _ => None,
    }
}

/// A Japanese word's exact JLPT level (`(level, false)`), or when unlisted in
/// Waller's tables, its approximate band by Jiten Novel frequency (`(band, true)`).
pub fn level_or_frequency_band(key: &str) -> Option<(u8, bool)> {
    if let Some(level) = curriculum_level(key) {
        return Some((level, false));
    }
    let rank = jiten_rank_for_headword(key)?;
    frequency_band(rank).map(|b| (b, true))
}

/// A kanji's grade in KANJIDIC2 (CC BY-SA 4.0, `data/Kanji-LICENSE.txt`):
/// 1–6 the school grade it is taught in, 8 the other jōyō kanji, 9 and 10
/// the name kanji (jinmeiyō). None for any other character.
pub fn kanji_grade(c: char) -> Option<u8> {
    use std::collections::HashMap;
    use std::sync::LazyLock;
    static GRADE: LazyLock<HashMap<char, u8>> = LazyLock::new(|| {
        tsv_rows(include_str!("../../../data/Kanji-grades.tsv"))
            .filter_map(|(g, k, _)| Some((k.chars().next()?, g as u8)))
            .collect()
    });
    GRADE.get(&c).copied()
}

/// A unit that can be part of a name Sudachi cut up: one or two kanji, a
/// noun but not a numeral.
fn name_piece(u: &Unit) -> bool {
    let n = u.surface.chars().count();
    (1..=2).contains(&n)
        && u.surface.chars().all(|c| chars::is_han(c) || c == '々')
        && u.pos.first().is_some_and(|p| p == "名詞")
        && u.pos.get(1).is_none_or(|p| p != "数詞")
}

/// Where in `units` a name Sudachi cut up may be: runs of at least two
/// [`name_piece`]s, two to four characters, holding a one-kanji proper noun
/// or an unknown word. A long common word at either end is not part of it
/// (李斎周辺 → 李斎). Measured on 白銀の墟 玄の月 1: 泰麒, 李斎, 台輔, 鴻基, 琳宇.
fn name_runs(units: &[&Unit]) -> Vec<Range<usize>> {
    let seed = |u: &Unit| u.oov || (u.kind() == Kind::Name && u.surface.chars().count() == 1);
    let common_word = |u: &Unit| u.surface.chars().count() > 1 && !u.oov && u.kind() != Kind::Name;
    let mut out = Vec::new();
    let mut i = 0;
    while i < units.len() {
        if !name_piece(units[i]) {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < units.len() && name_piece(units[end]) {
            end += 1;
        }
        let (mut a, mut b) = (i, end);
        while a < b && common_word(units[a]) {
            a += 1;
        }
        while b > a && common_word(units[b - 1]) {
            b -= 1;
        }
        let chars: usize = units[a..b].iter().map(|u| u.surface.chars().count()).sum();
        if b - a >= 2 && (2..=4).contains(&chars) && units[a..b].iter().any(|u| seed(u)) {
            out.push(a..b);
        }
        i = end;
    }
    out
}

/// A book's name suggestions from its proper nouns (`names`, most frequent
/// first): seen at least `min` times, and not a rare longer form of a far
/// more frequent one (李斎軍 3 beside 李斎 276).
pub fn name_suggestions(names: &[(String, u32)], min: u32) -> Vec<(String, u32)> {
    let count: std::collections::HashMap<&str, u32> =
        names.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    names
        .iter()
        .filter(|(n, c)| {
            *c >= min
                && !n.char_indices().skip(1).any(|(i, _)| {
                    [&n[..i], &n[i..]]
                        .iter()
                        .any(|part| count.get(part).is_some_and(|&p| p >= 4 * *c))
                })
        })
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// Generated furigana (§6.5) & lemma search (J4)
// ---------------------------------------------------------------------------

/// Which Japanese words get generated furigana in the reader (`Aa → Furigana`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FuriganaMode {
    /// Unknown words and proper names (until marked known).
    #[default]
    UnknownOnly,
    /// Every kanji-bearing word without book ruby.
    AllKanji,
    /// Only the book's own ruby.
    Off,
}

impl FuriganaMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::UnknownOnly => "Unknown",
            Self::AllKanji => "All",
            Self::Off => "Off",
        }
    }

    pub const fn pref_str(self) -> &'static str {
        match self {
            Self::UnknownOnly => "Unknown",
            Self::AllKanji => "All",
            Self::Off => "Off",
        }
    }

    pub fn from_pref(raw: Option<&str>) -> Self {
        match raw {
            Some("All" | "all") => Self::AllKanji,
            Some("Off" | "off") => Self::Off,
            _ => Self::UnknownOnly,
        }
    }
}

/// One generated ruby overlay span over UTF-8 byte range `bytes` of the paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuriganaSpan {
    pub bytes: Range<usize>,
    pub reading: String,
}

fn is_ruby_base_char(c: char) -> bool {
    chars::is_han(c) || matches!(c, '々' | '〆' | '〇' | 'ヶ' | 'ヵ')
}

fn is_valid_hira_reading(reading: &str) -> bool {
    !reading.is_empty()
        && reading
            .chars()
            .all(|c| ('\u{3041}'..='\u{3096}').contains(&c) || matches!(c, 'ー' | 'ゝ' | 'ゞ'))
}

#[derive(Debug)]
struct AlignSeg {
    is_kanji: bool,
    byte_start: usize,
    byte_end: usize,
    /// Number of chars if `is_kanji`, else normalized hiragana chars of the kana run.
    kana: Vec<char>,
    kanji_count: usize,
}

/// Align Sudachi's katakana `reading` onto the kanji runs of `surface`,
/// matching okurigana and internal kana (`食べる` + `タベル` → `食`=`た`;
/// `取り戻す` + `トリモドス` → `取`=`と`, `戻`=`もど`; `言い出す` + `イイダス`
/// → `言`=`い`, `出`=`だ`). Multi-kanji runs receive group ruby.
pub fn align_furigana(
    surface: &str,
    katakana_reading: &str,
    base_offset: usize,
) -> Vec<FuriganaSpan> {
    if !surface.chars().any(chars::is_han) {
        return Vec::new();
    }
    let hira = hanstat_reading_core::ja::to_hiragana(katakana_reading);
    if !is_valid_hira_reading(&hira) {
        return Vec::new();
    }

    // Split `surface` into alternating kanji-group and non-kanji segments.
    let mut segs: Vec<AlignSeg> = Vec::new();
    for (bi, ch) in surface.char_indices() {
        let is_k = is_ruby_base_char(ch);
        let end = bi + ch.len_utf8();
        match segs.last_mut() {
            Some(last) if last.is_kanji == is_k => {
                last.byte_end = end;
                if is_k {
                    last.kanji_count += 1;
                }
            }
            _ => segs.push(AlignSeg {
                is_kanji: is_k,
                byte_start: bi,
                byte_end: end,
                kana: Vec::new(),
                kanji_count: usize::from(is_k),
            }),
        }
    }
    for seg in &mut segs {
        if !seg.is_kanji {
            let sub = &surface[seg.byte_start..seg.byte_end];
            seg.kana = hanstat_reading_core::ja::to_hiragana(sub).chars().collect();
        }
    }

    // Pure kanji word: single group ruby span.
    if segs.len() == 1 && segs[0].is_kanji {
        return vec![FuriganaSpan {
            bytes: base_offset..base_offset + surface.len(),
            reading: hira,
        }];
    }

    let r_chars: Vec<char> = hira.chars().collect();
    let mut r_lo = 0usize;
    let mut r_hi = r_chars.len();
    let mut s_lo = 0usize;
    let mut s_hi = segs.len();

    // Strip matching leading kana segment (e.g. お兄さん → お + 兄さん).
    if s_lo < s_hi && !segs[s_lo].is_kanji {
        let k = &segs[s_lo].kana;
        if r_hi - r_lo >= k.len() && &r_chars[r_lo..r_lo + k.len()] == k.as_slice() {
            r_lo += k.len();
            s_lo += 1;
        }
    }
    // Strip matching trailing kana segment (e.g. 食べる → 食 + べる).
    if s_lo < s_hi && !segs[s_hi - 1].is_kanji {
        let k = &segs[s_hi - 1].kana;
        if r_hi - r_lo >= k.len() && &r_chars[r_hi - k.len()..r_hi] == k.as_slice() {
            r_hi -= k.len();
            s_hi -= 1;
        }
    }

    let mid = &segs[s_lo..s_hi];
    let r_slice = &r_chars[r_lo..r_hi];
    if mid.is_empty() || r_slice.is_empty() {
        return Vec::new();
    }

    // Exact backtracking over the remaining segments (typically 1..=5).
    let mut best: Option<(i32, Vec<(usize, usize)>)> = None;
    let mut current: Vec<(usize, usize)> = Vec::with_capacity(mid.len());
    align_recurse(mid, r_slice, 0, 0, 0, &mut current, &mut best);

    if let Some((_, ranges)) = best {
        let mut out = Vec::new();
        for (seg, (a, b)) in mid.iter().zip(ranges) {
            if seg.is_kanji && a < b {
                let reading: String = r_slice[a..b].iter().collect();
                out.push(FuriganaSpan {
                    bytes: base_offset + seg.byte_start..base_offset + seg.byte_end,
                    reading,
                });
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Fallback when okurigana does not literally match the reading (e.g. historical
    // kana orthography 思ふ with reading オモウ): cover the trimmed base span.
    let byte_start = mid.first().map_or(0, |s| s.byte_start);
    let byte_end = mid.last().map_or(surface.len(), |s| s.byte_end);
    let reading: String = r_slice.iter().collect();
    if reading.is_empty() || byte_start >= byte_end {
        Vec::new()
    } else {
        vec![FuriganaSpan {
            bytes: base_offset + byte_start..base_offset + byte_end,
            reading,
        }]
    }
}

fn align_recurse(
    segs: &[AlignSeg],
    r: &[char],
    si: usize,
    ri: usize,
    score: i32,
    cur: &mut Vec<(usize, usize)>,
    best: &mut Option<(i32, Vec<(usize, usize)>)>,
) {
    if si == segs.len() {
        if ri == r.len() && best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            *best = Some((score, cur.clone()));
        }
        return;
    }
    let seg = &segs[si];
    if !seg.is_kanji {
        let k = &seg.kana;
        if ri + k.len() <= r.len() && &r[ri..ri + k.len()] == k.as_slice() {
            cur.push((ri, ri + k.len()));
            align_recurse(segs, r, si + 1, ri + k.len(), score, cur, best);
            cur.pop();
        }
        return;
    }
    // Minimum reading chars required by all following segments.
    let tail_min: usize = segs[si + 1..]
        .iter()
        .map(|s| if s.is_kanji { 1 } else { s.kana.len() })
        .sum();
    if ri + 1 + tail_min > r.len() {
        return;
    }
    let max_end = r.len() - tail_min;
    if si + 1 == segs.len() {
        // Last segment must consume to the end.
        let len = r.len() - ri;
        let bonus = i32::from(len >= seg.kanji_count);
        cur.push((ri, r.len()));
        align_recurse(segs, r, si + 1, r.len(), score + bonus, cur, best);
        cur.pop();
        return;
    }
    // Next segment is kana: jump directly to every position where it matches.
    let next_k = &segs[si + 1].kana;
    for end in (ri + 1)..=max_end {
        if end + next_k.len() <= r.len() && &r[end..end + next_k.len()] == next_k.as_slice() {
            let len = end - ri;
            let bonus = i32::from(len >= seg.kanji_count);
            cur.push((ri, end));
            align_recurse(segs, r, si + 1, end, score + bonus, cur, best);
            cur.pop();
        }
    }
}

/// Format `surface` with `katakana_reading` in Anki `ExpressionFurigana` form
/// (`食べる` + `タベル` → `食[た]べる`; `図書館` + `トショカン` → `図書館[としょかん]`).
pub fn format_anki_furigana(surface: &str, katakana_reading: &str) -> String {
    let spans = align_furigana(surface, katakana_reading, 0);
    if spans.is_empty() {
        return surface.to_owned();
    }
    let mut out = String::with_capacity(surface.len() * 2);
    let mut pos = 0usize;
    for s in spans {
        if s.bytes.start > pos {
            out.push_str(&surface[pos..s.bytes.start]);
        }
        if !out.is_empty() && !out.ends_with(' ') && pos > 0 {
            out.push(' ');
        }
        out.push_str(&surface[s.bytes.clone()]);
        out.push('[');
        out.push_str(&s.reading);
        out.push(']');
        pos = s.bytes.end;
    }
    if pos < surface.len() {
        out.push_str(&surface[pos..]);
    }
    out
}

/// Generate furigana overlay spans for a Japanese paragraph (`tokens` from
/// Sudachi), obeying `mode`, `knowledge`, and `book_ruby` (book ruby always
/// wins over any overlapping generated span).
pub fn generate_furigana(
    tokens: &[Token],
    knowledge: &hanstat_reading_core::knowledge::Knowledge,
    mode: FuriganaMode,
    book_ruby: &[Range<usize>],
) -> Vec<FuriganaSpan> {
    if mode == FuriganaMode::Off || tokens.is_empty() {
        return Vec::new();
    }
    let is_known_unit = |u: &Unit| -> bool {
        knowledge.word(u.key()).is_known() || knowledge.word(&u.surface).is_known()
    };
    let needs = |u: &Unit| -> bool {
        if !u.surface.chars().any(chars::is_han) {
            return false;
        }
        match mode {
            FuriganaMode::Off => false,
            FuriganaMode::AllKanji => true,
            FuriganaMode::UnknownOnly => match u.kind() {
                Kind::Name | Kind::Word | Kind::Grammar | Kind::Number => !is_known_unit(u),
                Kind::Foreign | Kind::Symbol => false,
            },
        }
    };

    let mut out = Vec::new();
    for t in tokens {
        if !t.unit.surface.chars().any(chars::is_han) {
            continue;
        }
        if t.mode_b.is_empty() || t.unit.kind() == Kind::Name {
            if needs(&t.unit) {
                out.extend(align_furigana(
                    &t.unit.surface,
                    &t.unit.reading,
                    t.unit.bytes.start,
                ));
            }
        } else {
            if mode == FuriganaMode::UnknownOnly && is_known_unit(&t.unit) {
                continue;
            }
            let kanji_parts: Vec<&Unit> = t
                .mode_b
                .iter()
                .filter(|u| u.surface.chars().any(chars::is_han))
                .collect();
            if !kanji_parts.is_empty() && kanji_parts.iter().all(|u| needs(u)) {
                // All kanji sub-units need furigana: align the Mode C unit to
                // preserve compound rendaku (e.g. 株式会社 → かぶしきがいしゃ).
                out.extend(align_furigana(
                    &t.unit.surface,
                    &t.unit.reading,
                    t.unit.bytes.start,
                ));
            } else {
                for u in &t.mode_b {
                    if needs(u) {
                        out.extend(align_furigana(&u.surface, &u.reading, u.bytes.start));
                    }
                }
            }
        }
    }

    if !book_ruby.is_empty() {
        out.retain(|g| {
            !book_ruby
                .iter()
                .any(|b| g.bytes.start < b.end && b.start < g.bytes.end)
        });
    }
    out
}

/// Extract the sequence of Sudachi analysis keys for a Japanese Ctrl+F query.
/// Single inflected verbs/adjectives collapse to their stem key (`食べていた`
/// → `["食べる"]`), so searching either `食べる` or `食べた` matches every
/// inflection of `食べる`.
pub fn query_lemma_keys(analyzer: &Analyzer, query: &str) -> Vec<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(tokens) = analyzer.tokens(trimmed) else {
        return Vec::new();
    };
    let units = mode_b_units(&tokens);
    let mut keys = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if matches!(u.kind(), Kind::Symbol) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if matches!(u.pos.first().map(String::as_str), Some("動詞" | "形容詞")) {
            while j < units.len() && continues_inflection(units[j - 1], units[j]) {
                j += 1;
            }
        }
        if matches!(u.kind(), Kind::Word | Kind::Name) {
            keys.push(u.key().to_owned());
        } else if !u.dictionary_form.is_empty() {
            keys.push(u.dictionary_form.clone());
        }
        i = j;
    }
    keys
}

/// Find UTF-8 byte ranges in a tokenized Japanese paragraph whose lemma keys
/// match `query_keys` (produced by [`query_lemma_keys`]). Each matched verb or
/// adjective covers its full inflected span (`食べていた`).
pub fn find_lemma_ranges_in_tokens(tokens: &[Token], query_keys: &[String]) -> Vec<Range<usize>> {
    if query_keys.is_empty() || tokens.is_empty() {
        return Vec::new();
    }
    let units = mode_b_units(tokens);
    // Group units into lemma spans (folding verb/adj inflection chains).
    let mut spans: Vec<(Range<usize>, &str)> = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if matches!(u.kind(), Kind::Symbol) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if matches!(u.pos.first().map(String::as_str), Some("動詞" | "形容詞")) {
            while j < units.len() && continues_inflection(units[j - 1], units[j]) {
                j += 1;
            }
        }
        let key = if matches!(u.kind(), Kind::Word | Kind::Name) {
            u.key()
        } else {
            u.dictionary_form.as_str()
        };
        spans.push((u.bytes.start..units[j - 1].bytes.end, key));
        i = j;
    }

    let qlen = query_keys.len();
    let mut out = Vec::new();
    if spans.len() < qlen {
        return out;
    }
    for w in 0..=spans.len() - qlen {
        let matched = (0..qlen).all(|k| spans[w + k].1 == query_keys[k]);
        if matched {
            let start = spans[w].0.start;
            let end = spans[w + qlen - 1].0.end;
            if start < end {
                out.push(start..end);
            }
        }
    }
    out
}

/// Word origin (`語種`, goshu) used by the Lee–Hasebe Japanese readability
/// formula (`docs/japanese-plan.md` §3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goshu {
    /// Native Japanese word (`和語`).
    Wago,
    /// Sino-Japanese word (`漢語`).
    Kango,
    /// Foreign loanword (`外来語`).
    Gairaigo,
    /// Proper noun (`固有名詞`).
    Proper,
    /// Mixed, symbol, or numeric (`混種語` / `記号`).
    Other,
}

/// Script-based goshu fallback when no offline UniDic `goshu` table entry
/// matches (`docs/japanese-plan.md` §3.6): proper nouns → `Proper`,
/// kanji-only → `Kango`, katakana → `Gairaigo`, otherwise `Wago`.
pub fn guess_goshu(unit: &Unit) -> Goshu {
    if unit.kind() == Kind::Name {
        return Goshu::Proper;
    }
    if matches!(unit.kind(), Kind::Symbol | Kind::Number | Kind::Foreign) {
        return Goshu::Other;
    }
    let key = unit.key();
    if key.is_empty() {
        return Goshu::Other;
    }
    let all_han = key.chars().all(|c| chars::is_han(c) || c == '々');
    let all_kata = key
        .chars()
        .all(|c| ('\u{30A1}'..='\u{30FA}').contains(&c) || c == 'ー');
    if all_han {
        // Multi-kanji compounds are overwhelmingly kango; single-kanji content
        // words are often wago nouns (手, 目, 人, 水) unless Sino-Japanese,
        // while multi-kanji pure-kanji forms are reliably kango.
        if key.chars().count() >= 2 {
            Goshu::Kango
        } else {
            Goshu::Wago
        }
    } else if all_kata {
        Goshu::Gairaigo
    } else {
        Goshu::Wago
    }
}

/// Lee–Hasebe Japanese readability score and its 5 component metrics
/// (`X = 11.724 − 0.056·MSL − 0.126·%kango − 0.042·%wago − 0.145·%verbs − 0.044·%aux`).
/// Higher `score` means easier text (6 levels from 1 Lower-elementary to 6 Upper-advanced).
#[derive(Clone, Debug, PartialEq)]
pub struct LeeHasebe {
    pub score: f64,
    /// 1 (Lower-elementary, easiest) … 6 (Upper-advanced, hardest).
    pub level: u8,
    pub level_label: &'static str,
    pub mean_sentence_len: f64,
    pub pct_kango: f64,
    pub pct_wago: f64,
    pub pct_verbs: f64,
    pub pct_aux_verbs: f64,
    pub sentences: usize,
    pub morphemes: usize,
}

/// Optional offline UniDic `goshu` lookup `(lemma, katakana_reading) -> Option<Goshu>`.
pub type GoshuLookup<'a> = &'a dyn Fn(&str, &str) -> Option<Goshu>;

/// Compute the Lee–Hasebe readability score over tokenized paragraphs.
/// Pass an optional `goshu_lookup` backed by UniDic; unmatched units fall back
/// to [`guess_goshu`].
pub fn lee_hasebe(
    paragraphs: &[Vec<Token>],
    goshu_lookup: Option<GoshuLookup<'_>>,
) -> Option<LeeHasebe> {
    let mut sentences = 0usize;
    let mut morphemes = 0usize;
    let mut kango = 0usize;
    let mut wago = 0usize;
    let mut verbs = 0usize;
    let mut aux_verbs = 0usize;

    for tokens in paragraphs {
        let units = mode_b_units(tokens);
        let mut open = false;
        for u in units {
            let pos0 = u.pos.first().map_or("", String::as_str);
            if matches!(u.kind(), Kind::Symbol) {
                if open && u.pos.get(1).is_some_and(|p| p == "句点") {
                    sentences += 1;
                    open = false;
                }
                continue;
            }
            morphemes += 1;
            open = true;
            if pos0 == "動詞" {
                verbs += 1;
            } else if pos0 == "助動詞" {
                aux_verbs += 1;
            }
            let g = goshu_lookup
                .and_then(|f| f(u.key(), &u.reading))
                .unwrap_or_else(|| guess_goshu(u));
            match g {
                Goshu::Kango => kango += 1,
                Goshu::Wago => wago += 1,
                _ => {}
            }
        }
        if open {
            sentences += 1;
        }
    }

    if morphemes == 0 || sentences == 0 {
        return None;
    }
    let m = morphemes as f64;
    let mean_sentence_len = m / sentences as f64;
    let pct_kango = 100.0 * kango as f64 / m;
    let pct_wago = 100.0 * wago as f64 / m;
    let pct_verbs = 100.0 * verbs as f64 / m;
    let pct_aux_verbs = 100.0 * aux_verbs as f64 / m;

    let score = 11.724
        - 0.056 * mean_sentence_len
        - 0.126 * pct_kango
        - 0.042 * pct_wago
        - 0.145 * pct_verbs
        - 0.044 * pct_aux_verbs;

    let (level, level_label) = match score {
        s if s >= 5.5 => (1, "Lower-elementary"),
        s if s >= 4.5 => (2, "Upper-elementary"),
        s if s >= 3.5 => (3, "Lower-intermediate"),
        s if s >= 2.5 => (4, "Upper-intermediate"),
        s if s >= 1.5 => (5, "Lower-advanced"),
        _ => (6, "Upper-advanced"),
    };

    Some(LeeHasebe {
        score,
        level,
        level_label,
        mean_sentence_len,
        pct_kango,
        pct_wago,
        pct_verbs,
        pct_aux_verbs,
        sentences,
        morphemes,
    })
}

/// Count a Japanese book section by section (paragraphs in parallel).
/// `known` as in [`Token::counted`]. `None` when cancelled.
pub fn analyze_japanese(
    book: &hanstat_reading_core::extract::Book,
    analyzer: &Analyzer,
    known: Option<&(dyn Fn(&str) -> bool + Sync)>,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Vec<SectionStats>>, String> {
    let total = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let mut done = 0;
    let mut out = Vec::with_capacity(book.sections.len());
    for section in &book.sections {
        if cancel() {
            return Ok(None);
        }
        let texts: Vec<&str> = section.paragraphs.iter().map(String::as_str).collect();
        let mut stats = SectionStats::default();
        for (text, tokens) in texts.iter().zip(analyzer.tokens_many(&texts)) {
            let known = known.map(|k| k as &dyn Fn(&str) -> bool);
            count_paragraph(&mut stats, text, &tokens?, known);
        }
        done += texts.len();
        progress(done, total);
        out.push(stats);
    }
    Ok(Some(out))
}

/// Lightweight Japanese fallback analysis when SudachiDict has not been downloaded.
/// Counts kana/kanji characters, character classes, and splits contiguous counted-character
/// runs as words (matching Android's offline fallback). `None` when cancelled.
pub fn analyze_japanese_fallback(
    book: &hanstat_reading_core::extract::Book,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Vec<SectionStats>>, String> {
    let total = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let mut done = 0;
    let mut out = Vec::with_capacity(book.sections.len());
    for section in &book.sections {
        if cancel() {
            return Ok(None);
        }
        let mut stats = SectionStats::default();
        for text in &section.paragraphs {
            if cancel() {
                return Ok(None);
            }
            count_paragraph_fallback(&mut stats, text);
            done += 1;
            progress(done, total);
        }
        out.push(stats);
    }
    Ok(Some(out))
}

/// Count one Japanese paragraph without Sudachi by extracting contiguous kana/kanji runs.
pub fn count_paragraph_fallback(stats: &mut SectionStats, text: &str) {
    use unicode_normalization::UnicodeNormalization;
    let nfc: String = text.nfc().collect();
    for c in nfc.chars() {
        if is_counted_char(c) {
            stats.class_counts[0] += 1;
            *stats.han.entry(c).or_default() += 1;
        } else {
            match chars::classify(c) {
                Class::Han => stats.class_counts[class_index(Class::Letter)] += 1,
                class => stats.class_counts[class_index(class)] += 1,
            }
        }
    }
    let mut had_word = false;
    let mut iter = nfc.char_indices().peekable();
    while let Some(&(start_b, ch)) = iter.peek() {
        if !is_counted_char(ch) {
            iter.next();
            continue;
        }
        let mut end_b = start_b;
        while let Some(&(b, c)) = iter.peek() {
            if !is_counted_char(c) {
                break;
            }
            end_b = b + c.len_utf8();
            iter.next();
        }
        let word = &nfc[start_b..end_b];
        *stats.words.entry(word.to_owned()).or_default() += 1;
        had_word = true;
    }
    if had_word {
        stats.paragraphs += 1;
        let sent = nfc
            .chars()
            .filter(|c| matches!(c, '。' | '！' | '？' | '!' | '?'))
            .count() as u64;
        stats.sentences += sent.max(1);
    }
}

fn unit(list: &MorphemeList<&JapaneseDictionary>, i: usize, start: usize) -> Unit {
    let m = list.get(i);
    Unit {
        surface: m.surface().to_string(),
        bytes: start + m.begin()..start + m.end(),
        pos: m.part_of_speech().to_vec(),
        dictionary_form: m.dictionary_form().to_owned(),
        normalized_form: m.normalized_form().to_owned(),
        reading: m.reading_form().to_owned(),
        oov: m.is_oov(),
    }
}

/// `text` in pieces of at most [`MAX_CHUNK`] bytes, cut after a sentence end
/// (。！？!?, a closing bracket after one, or a line break) where there is
/// one, else at a character boundary; with each piece's byte offset.
fn chunks(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= text.len() {
            return None;
        }
        let rest = &text[at..];
        let len = if rest.len() <= MAX_CHUNK {
            rest.len()
        } else {
            let mut limit = MAX_CHUNK;
            while !rest.is_char_boundary(limit) {
                limit -= 1;
            }
            rest[..limit]
                .char_indices()
                .rev()
                .filter(|&(i, c)| {
                    matches!(c, '。' | '！' | '？' | '!' | '?' | '\n')
                        && !rest[i + c.len_utf8()..]
                            .starts_with(['」', '』', '）', ')', '】', '〉', '》'])
                        || matches!(c, '」' | '』')
                })
                .map(|(i, c)| i + c.len_utf8())
                .next()
                .unwrap_or(limit)
        };
        let piece = (at, &rest[..len]);
        at += len;
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_cut_at_sentence_ends_below_the_limit() {
        let sentence = "吾輩は猫である。名前はまだ無い。「どこで生れたか」";
        let text = sentence.repeat(1000);
        let mut joined = String::new();
        for (at, piece) in chunks(&text) {
            assert!(piece.len() <= MAX_CHUNK);
            assert_eq!(at, joined.len());
            assert!(
                piece.ends_with(['。', '」']),
                "{}",
                &piece[piece.len() - 6..]
            );
            joined.push_str(piece);
        }
        assert_eq!(joined, text);
        // No sentence end: cut at a character boundary.
        let text = "あ".repeat(10_000);
        let pieces: Vec<_> = chunks(&text).collect();
        assert!(pieces.len() > 1 && pieces.iter().all(|(_, p)| p.len() <= MAX_CHUNK));
        assert_eq!(pieces.iter().map(|(_, p)| *p).collect::<String>(), text);
        assert_eq!(chunks("").count(), 0);
    }

    fn u(surface: &str, pos: &[&str], norm: &str) -> Unit {
        Unit {
            surface: surface.into(),
            bytes: 0..surface.len(),
            pos: pos.iter().map(|p| p.to_string()).collect(),
            dictionary_form: surface.into(),
            normalized_form: norm.into(),
            reading: String::new(),
            oov: false,
        }
    }

    #[test]
    fn units_are_classed_for_counting() {
        let noun = ["名詞", "普通名詞", "一般", "*", "*", "*"];
        assert_eq!(u("猫", &noun, "猫").kind(), Kind::Word);
        assert_eq!(
            u("は", &["助詞", "係助詞", "*", "*", "*", "*"], "は").kind(),
            Kind::Grammar
        );
        assert_eq!(
            u("。", &["補助記号", "句点", "*", "*", "*", "*"], "。").kind(),
            Kind::Symbol
        );
        assert_eq!(
            u("二十四", &["名詞", "数詞", "*", "*", "*", "*"], "24").kind(),
            Kind::Number
        );
        assert_eq!(
            u(
                "陽子",
                &["名詞", "固有名詞", "人名", "名", "*", "*"],
                "陽子"
            )
            .kind(),
            Kind::Name
        );
        assert_eq!(u("OK", &noun, "ok").kind(), Kind::Foreign);
        assert_eq!(u("ＯＫ", &noun, "ok").kind(), Kind::Foreign);
    }

    #[test]
    fn long_units_split_when_not_headwords() {
        let noun = ["名詞", "普通名詞", "一般", "*", "*", "*"];
        let t = Token {
            unit: u("選挙管理委員会", &noun, "選挙管理委員会"),
            mode_b: vec![
                u("選挙", &noun, "選挙"),
                u("管理", &noun, "管理"),
                u("委員会", &noun, "委員会"),
            ],
            mode_a: vec![
                u("選挙", &noun, "選挙"),
                u("管理", &noun, "管理"),
                u("委員", &noun, "委員"),
                u("会", &noun, "会"),
            ],
        };
        let keys = |us: &[Unit]| us.iter().map(|u| u.key().to_owned()).collect::<Vec<_>>();
        assert_eq!(keys(t.counted(None)), ["選挙管理委員会"]);
        let all = |_: &str| true;
        assert_eq!(keys(t.counted(Some(&all))), ["選挙管理委員会"]);
        let b_ok = |w: &str| w != "選挙管理委員会";
        assert_eq!(keys(t.counted(Some(&b_ok))), ["選挙", "管理", "委員会"]);
        let a_only = |w: &str| !matches!(w, "選挙管理委員会" | "委員会");
        assert_eq!(
            keys(t.counted(Some(&a_only))),
            ["選挙", "管理", "委員", "会"]
        );
    }

    #[test]
    fn paragraphs_count_kana_and_kanji_words_and_sentences() {
        let noun = ["名詞", "普通名詞", "一般", "*", "*", "*"];
        let p = |s: &str, k: &[&str]| Token {
            unit: u(s, k, s),
            mode_b: vec![],
            mode_a: vec![],
        };
        let text = "猫は猫。Cat！";
        let tokens = [
            p("猫", &noun),
            p("は", &["助詞", "係助詞", "*", "*", "*", "*"]),
            p("猫", &noun),
            p("。", &["補助記号", "句点", "*", "*", "*", "*"]),
            p("Cat", &noun),
            p("！", &["補助記号", "句点", "*", "*", "*", "*"]),
        ];
        let mut s = SectionStats::default();
        count_paragraph(&mut s, text, &tokens, None);
        assert_eq!(s.class_counts[0], 3);
        assert_eq!(s.han[&'猫'], 2);
        assert_eq!(s.words["猫"], 2);
        assert_eq!(s.grammar["は / 助詞"], 1);
        assert_eq!(s.foreign_words["cat"], 1);
        assert_eq!((s.paragraphs, s.sentences), (1, 1));
    }

    #[test]
    fn bundled_levels_and_ranks() {
        // 出来る and できる, 事 and こと, 居る and いる share a level.
        assert_eq!(curriculum_level("出来る"), Some(1));
        assert_eq!(curriculum_level("できる"), Some(1));
        assert_eq!(curriculum_level("いる"), curriculum_level("居る"));
        assert!(curriculum_level("こと").is_some());
        assert_eq!(curriculum_level("麒麟"), None);
        assert_eq!(level_name(1), "N5");
        assert_eq!(level_name(5), "N1");
        let per: Vec<usize> = LEVELS.iter().map(|&l| level_word_count(l)).collect();
        assert_eq!(per, [675, 609, 1952, 1547, 2528]);
        // あう is 会う's kana spelling: known with it, not counted twice.
        assert_eq!(curriculum_level("あう"), Some(1));
        assert_eq!(frequency_rank("の"), Some(1));
        assert!(frequency_rank("思う").is_some_and(|r| r < 100));
        assert!(frequency_rank("図書室").is_some_and(|r| r > 1000));
        // Rare words have a rank too (the whole list is bundled).
        assert!(frequency_rank("麒麟").is_some_and(|r| r > 50_000));
        assert_eq!(frequency_rank("阿選"), None);
        // Approximate JLPT-equivalent bands ("≈ by frequency") for non-JLPT words.
        assert_eq!(level_or_frequency_band("出来る"), Some((1, false)));
        assert_eq!(level_or_frequency_band("あいつ"), Some((1, true)));
        assert_eq!(level_or_frequency_band("しまう"), Some((2, true)));
        assert_eq!(level_or_frequency_band("魔物"), Some((3, true)));
        assert_eq!(level_or_frequency_band("図書室"), Some((4, true)));
        assert_eq!(level_or_frequency_band("麒麟"), None);
        assert_eq!(level_or_frequency_band("阿選"), None);
        assert_eq!(kanji_grade('一'), Some(1));
        assert_eq!(kanji_grade('憂'), Some(8));
        assert_eq!(kanji_grade('麒'), Some(9));
        assert_eq!(kanji_grade('あ'), None);
        let school = (1..=6)
            .map(|g| {
                include_str!("../../../data/Kanji-grades.tsv")
                    .lines()
                    .filter(|l| l.starts_with(&format!("{g}\t")))
                    .count()
            })
            .sum::<usize>();
        assert_eq!(school, 1026);
    }

    #[test]
    fn cut_up_names_are_suggested_whole() {
        let name = ["名詞", "固有名詞", "人名", "一般", "*", "*"];
        let noun = ["名詞", "普通名詞", "一般", "*", "*", "*"];
        let suffix = ["接尾辞", "名詞的", "一般", "*", "*", "*"];
        let particle = ["助詞", "格助詞", "*", "*", "*", "*"];
        let p = |s: &str, k: &[&str]| Token {
            unit: u(s, k, s),
            mode_b: vec![],
            mode_a: vec![],
        };
        // 李斎様と李斎周辺と項梁と思と三人
        let tokens = [
            p("李", &name),
            p("斎", &name),
            p("様", &suffix),
            p("と", &particle),
            p("李", &name),
            p("斎", &name),
            p("周辺", &noun),
            p("と", &particle),
            p("項梁", &name),
            p("と", &particle),
            p("思", &name),
            p("と", &particle),
            p("三", &["名詞", "数詞", "*", "*", "*", "*"]),
            p("人", &suffix),
        ];
        let text: String = tokens.iter().map(|t| t.unit.surface.as_str()).collect();
        let mut s = SectionStats::default();
        count_paragraph(&mut s, &text, &tokens, None);
        let mut names: Vec<(&str, u32)> = s
            .proper_names
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect();
        names.sort();
        assert_eq!(names, [("思", 1), ("李斎", 2), ("項梁", 1)]);
        // Words are still counted as Sudachi cut them.
        assert_eq!(s.words["李"], 2);
        assert_eq!(s.words["周辺"], 1);
        // Suggestions: often enough, and not a rare longer form.
        let found = [
            ("李斎".to_owned(), 276),
            ("項梁".to_owned(), 40),
            ("李斎軍".to_owned(), 3),
            ("泰麒".to_owned(), 3),
            ("思".to_owned(), 2),
        ];
        let got: Vec<String> = name_suggestions(&found, 3)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(got, ["李斎", "項梁", "泰麒"]);
    }

    /// Needs the dictionary: `HANSTAT_SUDACHI_DIC` names `system_core.dic`.
    #[test]
    #[ignore]
    fn analyses_with_the_dictionary() {
        let dic = std::env::var("HANSTAT_SUDACHI_DIC").expect("HANSTAT_SUDACHI_DIC");
        let a = Analyzer::load(Path::new(&dic)).unwrap();
        let text = "選挙管理委員会に附属する施設で、わかったことを書く。";
        let tokens = a.tokens(text).unwrap();
        for t in &tokens {
            assert_eq!(&text[t.unit.bytes.clone()], t.unit.surface);
        }
        let surfaces: Vec<&str> = tokens.iter().map(|t| t.unit.surface.as_str()).collect();
        assert!(surfaces.contains(&"選挙管理委員会"), "{surfaces:?}");
        let senkyo = tokens
            .iter()
            .find(|t| t.unit.surface == "選挙管理委員会")
            .unwrap();
        let b: Vec<&str> = senkyo.mode_b.iter().map(|u| u.surface.as_str()).collect();
        let a_: Vec<&str> = senkyo.mode_a.iter().map(|u| u.surface.as_str()).collect();
        assert_eq!(b, ["選挙", "管理", "委員会"]);
        assert_eq!(a_, ["選挙", "管理", "委員", "会"]);
        let fuzoku = tokens.iter().find(|t| t.unit.surface == "附属").unwrap();
        assert_eq!(fuzoku.unit.normalized_form, "付属");
        let wakaru = tokens.iter().find(|t| t.unit.surface == "わかっ").unwrap();
        assert_eq!(wakaru.unit.dictionary_form, "わかる");
        assert_eq!(wakaru.unit.normalized_form, "分かる");
    }

    #[test]
    #[ignore]
    fn forced_names_stay_whole() {
        // Needs the dictionary: `HANSTAT_SUDACHI_DIC` names `system_core.dic`.
        let dic = std::env::var("HANSTAT_SUDACHI_DIC").expect("HANSTAT_SUDACHI_DIC");
        let dic = Path::new(&dic);
        let text = "去思はタッくんと東京へ行った。";
        let surfaces = |a: &Analyzer| -> Vec<String> {
            a.tokens(text)
                .unwrap()
                .into_iter()
                .map(|t| t.unit.surface)
                .collect()
        };
        let plain = Analyzer::load(dic).unwrap();
        let before = surfaces(&plain);
        assert!(!before.contains(&"去思".to_owned()), "{before:?}");
        let names = [
            " 去思 ".to_owned(),
            "タッくん".to_owned(),
            "去思".to_owned(),
            "a,b".to_owned(),
        ];
        let named = Analyzer::load_with_names(dic, &names).unwrap();
        assert_eq!(named.names(), ["タッくん", "去思"]);
        let after = surfaces(&named);
        assert!(after.contains(&"去思".to_owned()), "{after:?}");
        assert!(after.contains(&"タッくん".to_owned()), "{after:?}");
        // The rest of the sentence is cut as before.
        for w in ["は", "と", "東京", "へ", "行っ", "た", "。"] {
            assert!(after.contains(&w.to_owned()), "{w} {after:?}");
        }
        let tokens = named.tokens(text).unwrap();
        let kyoshi = tokens.iter().find(|t| t.unit.surface == "去思").unwrap();
        assert_eq!(kyoshi.unit.kind(), Kind::Name);
        assert!(kyoshi.mode_a.is_empty() && kyoshi.mode_b.is_empty());
        assert!(!kyoshi.unit.reading.is_empty() && kyoshi.unit.reading != "去思");
        // No names: the plain dictionary.
        let none = Analyzer::load_with_names(dic, &["a b".to_owned()]).unwrap();
        assert!(none.names().is_empty());
        assert_eq!(surfaces(&none), before);
    }

    #[test]
    fn align_furigana_matches_okurigana_and_edge_cases() {
        let fmt = |s: &str, r: &str| -> Vec<(String, String)> {
            align_furigana(s, r, 0)
                .into_iter()
                .map(|sp| (s[sp.bytes].to_owned(), sp.reading))
                .collect()
        };
        assert_eq!(fmt("食べる", "タベル"), vec![("食".into(), "た".into())]);
        assert_eq!(
            fmt("美しい", "ウツクシイ"),
            vec![("美".into(), "うつく".into())]
        );
        assert_eq!(
            fmt("図書館", "トショカン"),
            vec![("図書館".into(), "としょかん".into())]
        );
        assert_eq!(
            fmt("お兄さん", "オニイサン"),
            vec![("兄".into(), "にい".into())]
        );
        assert_eq!(
            fmt("取り戻す", "トリモドス"),
            vec![("取".into(), "と".into()), ("戻".into(), "もど".into())]
        );
        assert_eq!(
            fmt("言い出す", "イイダス"),
            vec![("言".into(), "い".into()), ("出".into(), "だ".into())]
        );
        assert_eq!(
            fmt("行き来", "イキキ"),
            vec![("行".into(), "い".into()), ("来".into(), "き".into())]
        );
        assert_eq!(
            fmt("思い出", "オモイデ"),
            vec![("思".into(), "おも".into()), ("出".into(), "で".into())]
        );
        assert_eq!(
            fmt("一ヶ月", "イッカゲツ"),
            vec![("一ヶ月".into(), "いっかげつ".into())]
        );
        assert_eq!(fmt("日々", "ヒビ"), vec![("日々".into(), "ひび".into())]);
        assert_eq!(
            fmt("ラーメン屋", "ラーメンヤ"),
            vec![("屋".into(), "や".into())]
        );
        // Historical kana fallback when okurigana doesn't match reading.
        assert_eq!(
            fmt("思ふ", "オモウ"),
            vec![("思ふ".into(), "おもう".into())]
        );
        // Pure kana / invalid reading produces nothing.
        assert!(fmt("たべる", "タベル").is_empty());
        assert!(fmt("食べる", "*").is_empty());

        // Anki ExpressionFurigana formatting.
        assert_eq!(format_anki_furigana("食べる", "タベル"), "食[た]べる");
        assert_eq!(
            format_anki_furigana("図書館", "トショカン"),
            "図書館[としょかん]"
        );
        assert_eq!(
            format_anki_furigana("取り戻す", "トリモドス"),
            "取[と]り 戻[もど]す"
        );
    }

    #[test]
    fn generate_furigana_respects_mode_knowledge_names_and_book_ruby() {
        let text = "田中は林檎を食べた。";
        let off = |sub: &str| {
            let s = text.find(sub).unwrap();
            s..s + sub.len()
        };
        let mk = |surf: &str, pos: &[&str], dict: &str, norm: &str, read: &str| Token {
            unit: Unit {
                surface: surf.into(),
                bytes: off(surf),
                pos: pos.iter().map(|p| p.to_string()).collect(),
                dictionary_form: dict.into(),
                normalized_form: norm.into(),
                reading: read.into(),
                oov: false,
            },
            mode_b: Vec::new(),
            mode_a: Vec::new(),
        };
        let tokens = vec![
            mk(
                "田中",
                &["名詞", "固有名詞", "人名", "姓", "*", "*"],
                "田中",
                "田中",
                "タナカ",
            ),
            mk(
                "は",
                &["助詞", "係助詞", "*", "*", "*", "*"],
                "は",
                "は",
                "ハ",
            ),
            mk(
                "林檎",
                &["名詞", "普通名詞", "一般", "*", "*", "*"],
                "林檎",
                "林檎",
                "リンゴ",
            ),
            mk(
                "を",
                &["助詞", "格助詞", "*", "*", "*", "*"],
                "を",
                "を",
                "ヲ",
            ),
            mk(
                "食べ",
                &["動詞", "一般", "*", "*", "下一段-バ行", "連用形-一般"],
                "食べる",
                "食べる",
                "タベ",
            ),
            mk(
                "た",
                &["助動詞", "*", "*", "*", "助動詞-タ", "終止形-一般"],
                "た",
                "た",
                "タ",
            ),
        ];
        let mut k = hanstat_reading_core::knowledge::Knowledge::new(false);
        k.add_listed(["食べる"]);

        // UnknownOnly: 食べる is known (skipped), 林檎 is unknown, 田中 is a name (shown until known).
        let unk = generate_furigana(&tokens, &k, FuriganaMode::UnknownOnly, &[]);
        let pairs = |v: &[FuriganaSpan]| -> Vec<(String, String)> {
            v.iter()
                .map(|s| (text[s.bytes.clone()].to_owned(), s.reading.clone()))
                .collect()
        };
        let p = |xs: &[(&str, &str)]| -> Vec<(String, String)> {
            xs.iter()
                .map(|&(a, b)| (a.to_owned(), b.to_owned()))
                .collect()
        };
        assert_eq!(pairs(&unk), p(&[("田中", "たなか"), ("林檎", "りんご")]));

        // Book ruby over 林檎 always wins.
        let with_book = generate_furigana(&tokens, &k, FuriganaMode::UnknownOnly, &[off("林檎")]);
        assert_eq!(pairs(&with_book), p(&[("田中", "たなか")]));

        // Marking the name known hides its generated furigana in UnknownOnly.
        k.add_listed(["田中"]);
        let after_name_known = generate_furigana(&tokens, &k, FuriganaMode::UnknownOnly, &[]);
        assert_eq!(pairs(&after_name_known), p(&[("林檎", "りんご")]));

        // AllKanji shows every kanji word without book ruby.
        let all = generate_furigana(&tokens, &k, FuriganaMode::AllKanji, &[]);
        assert_eq!(
            pairs(&all),
            p(&[("田中", "たなか"), ("林檎", "りんご"), ("食", "た")])
        );

        // Off produces nothing.
        assert!(generate_furigana(&tokens, &k, FuriganaMode::Off, &[]).is_empty());

        // Lemma search finds 食べた via key 食べる.
        let lemma = find_lemma_ranges_in_tokens(&tokens, &["食べる".to_owned()]);
        assert_eq!(lemma.len(), 1);
        assert_eq!(&text[lemma[0].clone()], "食べた");
    }

    #[test]
    fn japanese_fallback_counts_kana_kanji_runs_without_sudachi() {
        let mut stats = SectionStats::default();
        count_paragraph_fallback(&mut stats, "夜が更けても、もう一ページだけ。");
        assert_eq!(stats.class_counts[0], 14);
        assert_eq!(stats.words.get("夜が更けても"), Some(&1));
        assert_eq!(stats.words.get("もう一ページだけ"), Some(&1));
        assert_eq!(stats.paragraphs, 1);
        assert_eq!(stats.sentences, 1);
    }
}

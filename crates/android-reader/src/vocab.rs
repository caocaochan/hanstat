use crate::ReaderBook;
use hanstat_analysis::reader_words;
use hanstat_reading_core::chars::{is_han, is_hangul_syllable};
use hanstat_reading_core::knowledge::{self, Knowledge, Names, Status};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::pinyin;
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use hanstat_reading_core::vocab::{self, Curriculum};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CurriculumKind {
    Hsk2025,
    Hsk2021,
    Hsk2,
    Tocfl,
    Korean,
    Jlpt,
}

impl From<CurriculumKind> for Curriculum {
    fn from(value: CurriculumKind) -> Self {
        match value {
            CurriculumKind::Hsk2025 => Self::Hsk2025,
            CurriculumKind::Hsk2021 => Self::Hsk2021,
            CurriculumKind::Hsk2 => Self::Hsk2,
            CurriculumKind::Tocfl => Self::Tocfl,
            CurriculumKind::Korean => Self::Korean,
            CurriculumKind::Jlpt => Self::Jlpt,
        }
    }
}

#[derive(uniffi::Record)]
pub struct CurriculumLevelMeta {
    pub level: u8,
    pub label: String,
    pub word_count: u32,
}

#[derive(uniffi::Record)]
pub struct PinyinToneSpan {
    pub start: u32,
    pub end: u32,
    /// 1..=4 for tones 1–4, 5 for neutral tone.
    pub tone: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WordKnowledgeStatus {
    Unknown,
    AnkiNew,
    AnkiLearning,
    KnownListed,
    AnkiYoung,
    AnkiMature,
}

impl WordKnowledgeStatus {
    pub fn is_known(self) -> bool {
        matches!(self, Self::KnownListed | Self::AnkiYoung | Self::AnkiMature)
    }
}

impl From<Status> for WordKnowledgeStatus {
    fn from(s: Status) -> Self {
        match s {
            Status::NotInAnki => Self::Unknown,
            Status::New => Self::AnkiNew,
            Status::Learning => Self::AnkiLearning,
            Status::Listed => Self::KnownListed,
            Status::Young => Self::AnkiYoung,
            Status::Mature => Self::AnkiMature,
        }
    }
}

#[derive(Debug, uniffi::Record)]
pub struct HighlightSpan {
    pub start: u32,
    pub end: u32,
    /// 0 = Unseen/NotInAnki, 1 = New, 2 = Learning, 3 = Young, 4 = Mature.
    pub status: u8,
}

#[derive(uniffi::Record)]
pub struct KnownWordEntry {
    pub word: String,
    pub source: String,
    pub marked: bool,
}

#[derive(uniffi::Record)]
pub struct VocabSnapshotInput {
    pub hsk2025_levels: Vec<u8>,
    pub hsk2021_levels: Vec<u8>,
    pub hsk2_levels: Vec<u8>,
    pub tocfl_levels: Vec<u8>,
    pub korean_levels: Vec<u8>,
    pub marked_known_zh: Vec<String>,
    pub marked_unknown_zh: Vec<String>,
    pub list_words_zh: Vec<String>,
    pub names_zh: Vec<String>,
    pub marked_known_ko: Vec<String>,
    pub marked_unknown_ko: Vec<String>,
    pub list_words_ko: Vec<String>,
    pub names_ko: Vec<String>,
    pub learned_reading_zh: Vec<String>,
    pub learned_reading_ko: Vec<String>,
    pub taken_back_zh: Vec<String>,
    pub taken_back_ko: Vec<String>,
    pub match_script_variants: bool,
    pub match_korean_forms: bool,
    pub anki_new: Vec<String>,
    pub anki_learning: Vec<String>,
    pub anki_young: Vec<String>,
    pub anki_mature: Vec<String>,
    /// Leave out words that occur only once from coverage calculations (matches desktop `skip_hapax`).
    pub skip_hapax: bool,
}

#[derive(uniffi::Record)]
pub struct AnalyzedCharRow {
    pub character: String,
    pub count: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AnalyzedWordRow {
    pub word: String,
    pub count: u32,
    pub status: WordKnowledgeStatus,
    pub badges: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct AnalyzedSectionRow {
    pub spine: u32,
    pub title: String,
    pub characters: u32,
    pub words: u32,
}

/// A Korean particle or ending as Kiwi tagged it, with its national
/// curriculum grammar level (1–6) when the list has it.
#[derive(uniffi::Record)]
pub struct AnalyzedGrammarRow {
    pub form: String,
    pub tag: String,
    pub count: u32,
    pub level: Option<u8>,
}

/// One of a book's words that marking books read made known (desktop book
/// tab "Words from reading", scope "This book").
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadingWordRow {
    pub word: String,
    pub count: u32,
    /// Taken back: no longer known through reading.
    pub taken_back: bool,
    /// Known some other way too (levels, lists, Anki, a + mark).
    pub status: WordKnowledgeStatus,
}

/// A word the desktop's discovery thinks the segmenter cut wrongly in this
/// book, usually a name (desktop Book analysis → Name suggestions).
#[derive(Clone, Debug, uniffi::Record)]
pub struct SuggestedWord {
    pub word: String,
    pub occurrences: u32,
    /// Occurrences the segmenter split or glued to a neighbour.
    pub split_occurrences: u32,
    pub dependency: f64,
    /// The lower of the left and right boundary entropies (nats).
    pub boundary_freedom: f64,
    /// In jieba's or CC-CEDICT's dictionary: likely a granularity difference.
    pub in_dictionary: bool,
    /// The desktop's "best guess": ticked at first.
    pub recommended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CoverageMilestone {
    pub target_percent: u32,
    pub words_needed: u32,
    pub already_reached: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct AnkiBreakdown {
    pub mature_unique: u32,
    pub young_unique: u32,
    pub learning_unique: u32,
    pub new_unique: u32,
    pub unseen_unique: u32,
    pub mature_occ: u32,
    pub young_occ: u32,
    pub learning_occ: u32,
    pub new_occ: u32,
    pub unseen_occ: u32,
}

#[derive(uniffi::Record)]
pub struct BookAnalysisReport {
    pub korean: bool,
    pub total_characters: u32,
    pub unique_characters: u32,
    pub total_words: u32,
    pub unique_words: u32,
    pub known_word_occurrences: u32,
    pub known_unique_words: u32,
    pub included_sections: u32,
    pub sections: Vec<AnalyzedSectionRow>,
    pub characters: Vec<AnalyzedCharRow>,
    pub words: Vec<AnalyzedWordRow>,
    /// Korean particles and endings, most frequent first (empty for Chinese
    /// and for Korean books analysed without Kiwi).
    pub grammar: Vec<AnalyzedGrammarRow>,
    /// Unknown words needed (in descending frequency order) to reach 80/90/95/98/99% coverage.
    pub coverage_milestones: Vec<CoverageMilestone>,
    /// Breakdown of words by Anki card status (unique words and running occurrences).
    pub anki_breakdown: AnkiBreakdown,
    /// Unique word counts by character length: [1-char, 2-char, 3-char, 4+-char].
    pub word_length_counts: Vec<u32>,
}

#[uniffi::export]
pub fn pinyin_tone_spans(reading: String, headword: String) -> Vec<PinyinToneSpan> {
    pinyin::tones_utf16(&reading, &headword)
        .into_iter()
        .map(|(start, end, tone)| PinyinToneSpan { start, end, tone })
        .collect()
}

#[uniffi::export]
pub fn warm_vocab_tables() {
    vocab::warm_tables();
}

#[uniffi::export]
pub fn word_level_badges(word: String, korean: bool) -> Vec<String> {
    vocab::word_level_badges(&word, Lang::from_korean(korean))
}

#[uniffi::export]
pub fn word_level_badges_for_lang(word: String, lang: String) -> Vec<String> {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    if l.is_ja() {
        crate::japanese::japanese_word_level_badges(word)
    } else {
        vocab::word_level_badges(&word, l)
    }
}

#[uniffi::export]
pub fn fold_chinese_t2s(text: String) -> String {
    fold_t2s(&text)
}

#[uniffi::export]
pub fn curriculum_level_metas(kind: CurriculumKind) -> Vec<CurriculumLevelMeta> {
    vocab::curriculum_levels(kind.into())
        .into_iter()
        .map(|item| CurriculumLevelMeta {
            level: item.level,
            label: item.label,
            word_count: item.word_count as u32,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DifficultyBandInfo {
    pub label: String,
    pub index: u8,
    pub description: String,
    pub detailed_explanation: String,
}

#[uniffi::export]
pub fn difficulty_band_for_coverage(coverage_percent: f32) -> DifficultyBandInfo {
    let d = vocab::Difficulty::from_percent(f64::from(coverage_percent));
    DifficultyBandInfo {
        label: d.label().to_owned(),
        index: d.index(),
        description: d.description().to_owned(),
        detailed_explanation: d.detailed_explanation().to_owned(),
    }
}

#[uniffi::export]
pub fn difficulty_explanation_for_index(band_index: u8) -> String {
    vocab::Difficulty::from_index(band_index)
        .detailed_explanation()
        .to_owned()
}

#[uniffi::export]
pub fn projected_coverage_excluding_names(
    total_words: u64,
    known_occurrences: u64,
    excluded_name_occurrences: u64,
) -> f32 {
    vocab::projected_coverage_excluding_names(
        total_words,
        known_occurrences,
        excluded_name_occurrences,
    ) as f32
}

#[uniffi::export]
pub fn parse_imported_word_list(text: String) -> Vec<String> {
    vocab::parse_word_list(&text)
}

#[derive(uniffi::Object)]
pub struct VocabMatcher {
    /// Words marking books read made known, taken back or not (desktop
    /// `ReadBook::words` + `across`), keyed like `taken_back_*`.
    learned_zh: FxHashSet<String>,
    learned_ko: FxHashSet<String>,
    taken_back_zh: FxHashSet<String>,
    taken_back_ko: FxHashSet<String>,
    match_script_variants: bool,
    match_korean_forms: bool,
    /// The shared word table (desktop `anki::Knowledge`): Anki statuses and
    /// the listed words (levels, lists, marks, books read) less those marked
    /// not known.
    zh: Knowledge,
    ko: Knowledge,
    /// The user's names, by the shared rule.
    names_zh: Names,
    names_ko: Names,
    /// Display entries for fast vocabulary search: `(display_word, source_label, marked_manually)`.
    entries_zh: Vec<(String, String, bool)>,
    entries_ko: Vec<(String, String, bool)>,
    /// What the desktop analysis gets for Chinese, as given: the names and
    /// terms are forced as one word (the desktop's `dictionary.txt`), the
    /// imported word lists join tokens the model split.
    pub(crate) seg_user_zh: Vec<String>,
    pub(crate) seg_user_ko: Vec<String>,
    pub(crate) seg_known_zh: Vec<String>,
    seg_digest: String,
    pub(crate) skip_hapax: bool,
}

fn compute_segmentation_digest(
    seg_user_zh: &[String],
    seg_known_zh: &[String],
    seg_user_ko: &[String],
) -> String {
    fn clean(words: &[String]) -> Vec<&str> {
        let mut out: Vec<&str> = words
            .iter()
            .map(|w| w.trim())
            .filter(|w| !w.is_empty())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
    let user = clean(seg_user_zh);
    let known = clean(seg_known_zh);
    let korean = clean(seg_user_ko);
    let mut buf = Vec::new();
    for list in [&user, &known, &korean] {
        buf.extend_from_slice(&(list.len() as u64).to_le_bytes());
        for w in list {
            buf.extend_from_slice(&(w.len() as u64).to_le_bytes());
            buf.extend_from_slice(w.as_bytes());
        }
    }
    format!("{:016x}", hanstat_reading_core::xxh64::xxh64(&buf, 0))
}

#[uniffi::export]
impl VocabMatcher {
    #[uniffi::constructor]
    pub fn new(input: VocabSnapshotInput) -> Arc<Self> {
        let fold = input.match_script_variants;
        let norm_zh = |w: &str| -> String {
            let t = w.trim();
            if fold { fold_t2s(t) } else { t.to_owned() }
        };

        let fold_key = |w: &str, korean: bool| -> String {
            let t = w.trim();
            if korean { t.to_owned() } else { norm_zh(t) }
        };
        let set = |words: &[String], korean: bool| -> FxHashSet<String> {
            words
                .iter()
                .map(|w| fold_key(w, korean))
                .filter(|k| !k.is_empty())
                .collect()
        };
        let unknown_zh = set(&input.marked_unknown_zh, false);
        let unknown_ko = set(&input.marked_unknown_ko, true);
        let taken_back_zh = set(&input.taken_back_zh, false);
        let taken_back_ko = set(&input.taken_back_ko, true);

        // Anki first, then the listed words on top (desktop
        // `known::Settings::apply`): a word marked not known stays known
        // only through Anki.
        let anki = anki_words(&input);
        let mut zh = Knowledge::new(fold);
        let mut ko = Knowledge::new(false);
        for (w, st) in &anki.zh {
            zh.add(w, *st);
        }
        for (w, st) in &anki.ko {
            ko.add(w, *st);
        }

        // Display entries for the Known words search: (word, source, marked).
        type Entries = FxHashMap<String, (String, String, bool)>;
        let mut entries_zh_map: Entries = FxHashMap::default();
        let mut entries_ko_map: Entries = FxHashMap::default();
        let mut listed_zh: Vec<String> = Vec::new();
        let mut listed_ko: Vec<String> = Vec::new();
        let mut add = |korean: bool, word: &str, source: &str, marked: bool| {
            let trimmed = word.trim();
            let key = fold_key(trimmed, korean);
            let (unknown, listed, entries) = if korean {
                (&unknown_ko, &mut listed_ko, &mut entries_ko_map)
            } else {
                (&unknown_zh, &mut listed_zh, &mut entries_zh_map)
            };
            if key.is_empty() || unknown.contains(&key) {
                return;
            }
            listed.push(key.clone());
            entries
                .entry(key)
                .and_modify(|e| {
                    if marked {
                        *e = (trimmed.to_owned(), source.to_owned(), true);
                    }
                })
                .or_insert_with(|| (trimmed.to_owned(), source.to_owned(), marked));
        };

        for w in &input.marked_known_zh {
            add(false, w, "Marked known", true);
        }
        for w in &input.learned_reading_zh {
            if !taken_back_zh.contains(&fold_key(w, false)) {
                add(false, w, "Learned from reading", false);
            }
        }
        for w in &input.list_words_zh {
            add(false, w, "Imported list", false);
        }
        for (curriculum, levels) in [
            (Curriculum::Hsk2025, &input.hsk2025_levels),
            (Curriculum::Hsk2021, &input.hsk2021_levels),
            (Curriculum::Hsk2, &input.hsk2_levels),
            (Curriculum::Tocfl, &input.tocfl_levels),
        ] {
            for &lvl in levels {
                let label = vocab::level_label(curriculum, lvl);
                for w in vocab::curriculum_words(curriculum, lvl) {
                    add(false, w, &label, false);
                }
            }
        }
        for w in &input.marked_known_ko {
            add(true, w, "Marked known", true);
        }
        for w in &input.learned_reading_ko {
            if !taken_back_ko.contains(&fold_key(w, true)) {
                add(true, w, "Learned from reading", false);
            }
        }
        for w in &input.list_words_ko {
            add(true, w, "Imported list", false);
        }
        for &lvl in &input.korean_levels {
            let label = format!("Korean {lvl}");
            for w in vocab::curriculum_words(Curriculum::Korean, lvl) {
                add(true, w, &label, false);
            }
        }
        zh.add_listed(listed_zh.iter().map(String::as_str));
        ko.add_listed(listed_ko.iter().map(String::as_str));

        // Anki's young and mature words in the search too.
        for (korean, words) in [(false, &anki.zh), (true, &anki.ko)] {
            let entries = if korean {
                &mut entries_ko_map
            } else {
                &mut entries_zh_map
            };
            for (w, st) in words.iter().filter(|(_, st)| st.is_known()) {
                entries
                    .entry(fold_key(w, korean))
                    .or_insert_with(|| (w.clone(), format!("Anki ({})", st.label()), false));
            }
        }

        let mut entries_zh: Vec<(String, String, bool)> = entries_zh_map.into_values().collect();
        entries_zh.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        let mut entries_ko: Vec<(String, String, bool)> = entries_ko_map.into_values().collect();
        entries_ko.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

        let seg_digest =
            compute_segmentation_digest(&input.names_zh, &input.list_words_zh, &input.names_ko);
        Arc::new(Self {
            learned_zh: set(&input.learned_reading_zh, false),
            learned_ko: set(&input.learned_reading_ko, true),
            taken_back_zh,
            taken_back_ko,
            match_script_variants: fold,
            match_korean_forms: input.match_korean_forms,
            zh,
            ko,
            names_zh: Names::new(input.names_zh.iter().map(String::as_str), fold),
            names_ko: Names::new(input.names_ko.iter().map(String::as_str), false),
            entries_zh,
            entries_ko,
            seg_user_zh: input.names_zh.clone(),
            seg_user_ko: input.names_ko.clone(),
            seg_known_zh: input.list_words_zh.clone(),
            seg_digest,
            skip_hapax: input.skip_hapax,
        })
    }

    /// What segmentation depends on besides the book and the models: the
    /// Chinese names and terms (forced), the imported word lists (joined) and
    /// the Korean names (Kiwi user words), as a short hex digest for cache
    /// keys. Changing any of them changes the counts.
    pub fn segmentation_digest(&self) -> String {
        self.seg_digest.clone()
    }

    pub fn known_word_count(&self, korean: bool) -> u32 {
        if korean {
            self.entries_ko.len() as u32
        } else {
            self.entries_zh.len() as u32
        }
    }

    pub fn search_known_words(
        &self,
        query: String,
        korean: bool,
        marked_only: bool,
        limit: u32,
    ) -> Vec<KnownWordEntry> {
        let trimmed = query.trim();
        let folded_query = if !korean && self.match_script_variants && !trimmed.is_empty() {
            Some(fold_t2s(trimmed))
        } else {
            None
        };
        let list = if korean {
            &self.entries_ko
        } else {
            &self.entries_zh
        };
        let cap = (limit as usize).min(500);
        list.iter()
            .filter(|(word, source, marked)| {
                if marked_only && !*marked {
                    return false;
                }
                if trimmed.is_empty() {
                    return true;
                }
                if word.contains(trimmed) || source.to_lowercase().contains(&trimmed.to_lowercase())
                {
                    return true;
                }
                if let Some(ref fq) = folded_query {
                    fold_t2s(word).contains(fq.as_str())
                } else {
                    false
                }
            })
            .take(cap)
            .map(|(word, source, marked)| KnownWordEntry {
                word: word.clone(),
                source: source.clone(),
                marked: *marked,
            })
            .collect()
    }

    pub fn word_status(&self, word: String, korean: bool) -> WordKnowledgeStatus {
        self.status_in_text(word.trim(), korean)
    }

    pub fn is_known(&self, word: String, korean: bool) -> bool {
        self.status_in_text(word.trim(), korean).is_known()
    }

    /// Where the words of `text` end, in characters from its start, as the
    /// reader's Chinese highlights cut it: for lookups of words written
    /// apart or doubled ([`crate::dict::DictionaryEngine::lookup_in_text`]).
    pub fn word_ends(&self, text: String) -> Vec<u32> {
        use hanstat_reading_core::split;
        let chars: Vec<char> = text.chars().take(split::SCAN).collect();
        // Cut only when a split or doubled word could start here: most taps
        // need no cut at all. Empty: look up without word ends.
        if !split::may_start(&chars) {
            return Vec::new();
        }
        // The scan window and a little after it, so its last word is whole.
        let run: String = text
            .chars()
            .take_while(|&c| hanstat_reading_core::chars::is_han(c))
            .take(split::SCAN + 4)
            .collect();
        let mut out = Vec::new();
        for (_, end, _) in reader_words::segment_chinese_run_jieba(&run, &self.zh, &self.names_zh) {
            out.push(run[..end].chars().count() as u32);
        }
        out
    }

    /// The Korean word round the syllable at UTF-16 `offset` of `text`, cut
    /// as the highlights are (Kiwi, with the user's names): its dictionary
    /// form and UTF-16 span, for the popup's entry of a word no dictionary
    /// has. `None` without the Kiwi model or off Hangul.
    pub fn korean_word_around(&self, text: String, offset: u32) -> Option<crate::cut::BookWord> {
        let morphology = crate::korean::morphology()?;
        // The paragraph holding the offset, and its UTF-16 start.
        let (mut base_b, mut base_u, mut u) = (0usize, 0u32, 0u32);
        let mut para = None;
        for (b, c) in text.char_indices() {
            if c == '\n' {
                if offset < u {
                    para = Some(&text[base_b..b]);
                    break;
                }
                base_b = b + 1;
                base_u = u + 1;
            }
            u += c.len_utf16() as u32;
        }
        let para = para.unwrap_or(&text[base_b..]);
        if !para.chars().any(is_hangul_syllable) {
            return None;
        }
        let names = hanstat_analysis::analyze::normalize_words(&self.seg_user_ko);
        let analyze = crate::korean::analyzer(morphology, &names);
        let tokens = analyze(&[para.to_owned()]).ok()?.into_iter().next()?;
        let u16_of = |b: usize| para[..b].encode_utf16().count() as u32 + base_u;
        tokens.into_iter().find_map(|t| {
            let (start, end) = (u16_of(t.bytes.start), u16_of(t.bytes.end));
            (offset >= start && offset < end)
                .then(|| t.lemma())
                .flatten()
                .map(|word| crate::cut::BookWord { start, end, word })
        })
    }

    /// Compute sorted UTF-16 vocabulary highlight spans for a chapter's raw text.
    /// `mode`: `1` = Unknown words only, `2` = Anki status (all words colored by status).
    pub fn highlight_chapter(&self, text: String, korean: bool, mode: u8) -> Vec<HighlightSpan> {
        if mode == 0 || text.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if korean {
            let kiwi = crate::korean::morphology()
                .and_then(|m| self.highlight_korean_kiwi(&text, mode, m).ok());
            match kiwi {
                Some(spans) => out = spans,
                None => self.highlight_korean(&text, mode, &mut out),
            }
        } else {
            self.highlight_chinese(&text, mode, &mut out);
        }
        out
    }
}

impl VocabMatcher {
    /// Whether `c` is in a known word, as the desktop's `Knowledge::char`.
    pub(crate) fn char_known(&self, c: char, korean: bool) -> bool {
        self.table(korean).char(c).is_known()
    }

    pub(crate) fn matches_script_variants(&self) -> bool {
        self.match_script_variants
    }

    pub(crate) fn names(&self, korean: bool) -> &Names {
        if korean {
            &self.names_ko
        } else {
            &self.names_zh
        }
    }

    pub(crate) fn user_names(&self, korean: bool) -> &[String] {
        if korean {
            &self.seg_user_ko
        } else {
            &self.seg_user_zh
        }
    }

    /// The user's names and `book`'s (a profile's `names`, Kiwi's proper
    /// nouns), for leaving names out of a book's counts by the shared rule
    /// ([`Names::marks`]), as the desktop's `BookCoverage`.
    pub(crate) fn book_names<'a>(
        &self,
        book: impl IntoIterator<Item = &'a str>,
        korean: bool,
    ) -> Names {
        let user = if korean {
            &self.seg_user_ko
        } else {
            &self.seg_user_zh
        };
        let book = book.into_iter().map(str::to_owned);
        Names::new(
            user.iter().cloned().chain(book),
            !korean && self.match_script_variants,
        )
    }

    fn norm_zh<'a>(&self, word: &'a str) -> std::borrow::Cow<'a, str> {
        if self.match_script_variants {
            std::borrow::Cow::Owned(fold_t2s(word))
        } else {
            std::borrow::Cow::Borrowed(word)
        }
    }

    pub(crate) fn table(&self, korean: bool) -> &Knowledge {
        if korean { &self.ko } else { &self.zh }
    }

    /// A word's status, as the desktop's `Knowledge::word`. Names are not
    /// known words: callers leave them out ([`Self::book_names`]).
    pub(crate) fn status_of(&self, word: &str, korean: bool) -> WordKnowledgeStatus {
        if word.is_empty() {
            return WordKnowledgeStatus::Unknown;
        }
        self.table(korean).word(word).into()
    }

    /// [`Self::status_of`] for a word taken from running text: a Korean
    /// word Kiwi did not cut (no model loaded) is matched with its
    /// particles cut off too ("Match Korean forms").
    pub(crate) fn status_in_text(&self, word: &str, korean: bool) -> WordKnowledgeStatus {
        if korean
            && self.match_korean_forms
            && !word.is_empty()
            && crate::korean::morphology().is_none()
        {
            return self.ko.word_form(word).into();
        }
        self.status_of(word, korean)
    }

    fn highlight_chinese(&self, text: &str, mode: u8, out: &mut Vec<HighlightSpan>) {
        let marks = reader_words::highlight_chinese_jieba(text, &self.zh, &self.names_zh, |st| {
            highlight_code(mode, st.into()).is_some()
        });
        out.extend(
            reader_words::marks_to_utf16(text, &marks)
                .into_iter()
                .filter_map(|(start, end, st)| {
                    highlight_code(mode, st.into()).map(|status| HighlightSpan {
                        start,
                        end,
                        status,
                    })
                }),
        );
    }

    /// Korean highlights as the desktop reader cuts them: each Kiwi
    /// morpheme with a dictionary form, judged by that form (먹었다 → 먹다).
    fn highlight_korean_kiwi(
        &self,
        text: &str,
        mode: u8,
        morphology: std::sync::Arc<dyn crate::korean::KoreanMorphology>,
    ) -> Result<Vec<HighlightSpan>, String> {
        let mut paragraphs = Vec::new();
        let mut starts = Vec::new();
        let mut at = 0;
        for line in text.split('\n') {
            if line.chars().any(is_hangul_syllable) {
                paragraphs.push(line.to_owned());
                starts.push(at);
            }
            at += line.len() + 1;
        }
        let names = hanstat_analysis::analyze::normalize_words(&self.seg_user_ko);
        let analyze = crate::korean::analyzer(morphology, &names);
        let tokens = analyze(&paragraphs)?;
        let mut marks = Vec::new();
        for (base, para_tokens) in starts.into_iter().zip(tokens) {
            reader_words::highlight_korean_morphemes(
                base,
                &para_tokens,
                &self.ko,
                &self.names_ko,
                |st| highlight_code(mode, st.into()).is_some(),
                &mut marks,
            );
        }
        Ok(reader_words::marks_to_utf16(text, &marks)
            .into_iter()
            .filter_map(|(start, end, st)| {
                highlight_code(mode, st.into()).map(|status| HighlightSpan { start, end, status })
            })
            .collect())
    }

    fn highlight_korean(&self, text: &str, mode: u8, out: &mut Vec<HighlightSpan>) {
        let match_forms = self.match_korean_forms && crate::korean::morphology().is_none();
        let marks = reader_words::highlight_korean_fallback(
            text,
            &self.ko,
            &self.names_ko,
            match_forms,
            false,
            |st| highlight_code(mode, st.into()).is_some(),
        );
        out.extend(
            reader_words::marks_to_utf16(text, &marks)
                .into_iter()
                .filter_map(|(start, end, st)| {
                    highlight_code(mode, st.into()).map(|status| HighlightSpan {
                        start,
                        end,
                        status,
                    })
                }),
        );
    }
}

pub(crate) fn highlight_code(mode: u8, status: WordKnowledgeStatus) -> Option<u8> {
    match mode {
        1 => {
            // Unknown words mode: mark everything not yet known.
            if status.is_known() { None } else { Some(0) }
        }
        2 => {
            // Anki status mode: 0 = Not in Anki, 1 = New, 2 = Learning, 3 = Young, 4 = Mature.
            match status {
                WordKnowledgeStatus::Unknown => Some(0),
                WordKnowledgeStatus::AnkiNew => Some(1),
                WordKnowledgeStatus::AnkiLearning => Some(2),
                WordKnowledgeStatus::KnownListed => Some(3),
                WordKnowledgeStatus::AnkiYoung => Some(3),
                WordKnowledgeStatus::AnkiMature => Some(4),
            }
        }
        _ => None,
    }
}

/// Anki's words by status, from the notes' raw field texts.
pub(crate) struct AnkiWords {
    pub(crate) zh: Vec<(String, Status)>,
    pub(crate) ko: Vec<(String, Status)>,
}

/// The last [`anki_words`] result and what it was made from: the matcher is
/// rebuilt on every mark, the Anki notes change only on a sync.
static ANKI_WORDS: std::sync::Mutex<Option<(u64, Arc<AnkiWords>)>> = std::sync::Mutex::new(None);

/// The words AnkiDroid's notes hold, by the desktop's rules
/// (`anki::Collection::knowledge`): each field cleaned of HTML, cloze,
/// sounds and readings ([`knowledge::clean_field`]); Chinese runs taken as
/// words, sentences and idioms cut by the book segmenter with the user's
/// names ([`knowledge::chinese_field`]); Korean text cut by Kiwi into
/// dictionary forms, or into its Hangul runs until the model is loaded.
pub(crate) fn anki_words(input: &VocabSnapshotInput) -> Arc<AnkiWords> {
    let lists = [
        (&input.anki_new, Status::New),
        (&input.anki_learning, Status::Learning),
        (&input.anki_young, Status::Young),
        (&input.anki_mature, Status::Mature),
    ];
    let kind = crate::analysis::current_kind();
    let kiwi = crate::korean::morphology();
    let key = {
        let mut buf: Vec<u8> = Vec::new();
        let mut put = |s: &str| {
            buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        };
        for (list, _) in &lists {
            put("|");
            list.iter().for_each(|w| put(w));
        }
        for names in [&input.names_zh, &input.names_ko] {
            put("|");
            names.iter().for_each(|w| put(w));
        }
        put(kind.label());
        put(if kiwi.is_some() { "kiwi" } else { "-" });
        hanstat_reading_core::xxh64::xxh64(&buf, 0)
    };
    let mut cache = ANKI_WORDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, words)) = cache.as_ref()
        && *k == key
    {
        return words.clone();
    }

    let mut norm = hanstat_reading_core::chars::NormStats::default();
    let mut zh: Vec<(String, Status)> = Vec::new();
    let mut ko: Vec<(String, Status)> = Vec::new();
    let mut zh_cut: Vec<(String, Status)> = Vec::new();
    let mut ko_cut: Vec<(String, Status)> = Vec::new();
    for (list, status) in lists {
        for raw in list {
            let text = knowledge::clean_field(raw, &mut norm);
            if text.chars().any(is_hangul_syllable) {
                ko_cut.push((text.clone(), status));
            }
            if let Some(parts) = knowledge::chinese_field(&text) {
                zh.extend(parts.words.iter().map(|w| (w.to_string(), status)));
                zh_cut.extend(parts.segment.iter().map(|w| (w.to_string(), status)));
            }
        }
    }

    if !zh_cut.is_empty() {
        let t = &*hanstat_reading_core::script::TABLES;
        let (mut tr, mut si) = (0u64, 0u64);
        for c in zh_cut.iter().flat_map(|(x, _)| x.chars()) {
            tr += t.trad_only.contains(&c) as u64;
            si += t.simp_only.contains(&c) as u64;
        }
        use hanstat_reading_core::script::{Variant, classify};
        let variant = match classify(tr, si) {
            Variant::Unknown if tr > si => Variant::Traditional,
            Variant::Unknown if si > tr => Variant::Simplified,
            v => v,
        };
        let mut nd = hanstat_reading_core::chars::NormStats::default();
        let forced: Vec<String> = input
            .names_zh
            .iter()
            .map(|w| hanstat_reading_core::chars::normalize(w.trim(), &mut nd))
            .filter(|w| !w.is_empty())
            .collect();
        use hanstat_analysis::segment::{Segmenter, SegmenterKind};
        let segmenter = Segmenter::new(kind, &forced, variant)
            .or_else(|_| Segmenter::new(SegmenterKind::Jieba, &forced, variant));
        match segmenter {
            Ok(seg) => {
                let chunks: Vec<&str> = zh_cut.iter().map(|(t, _)| t.as_str()).collect();
                for (toks, (_, st)) in seg.cut_many(&chunks).into_iter().zip(&zh_cut) {
                    zh.extend(toks.into_iter().map(|w| (w.to_owned(), *st)));
                }
            }
            // Without a segmenter the runs stay whole, as before.
            Err(_) => zh.extend(zh_cut),
        }
    }

    if !ko_cut.is_empty() {
        let lemmas = kiwi.and_then(|m| {
            let analyze = crate::korean::analyzer(m, &input.names_ko);
            let texts: Vec<String> = ko_cut.iter().map(|(t, _)| t.clone()).collect();
            analyze(&texts).ok()
        });
        match lemmas {
            Some(per_text) => {
                for (tokens, (_, st)) in per_text.into_iter().zip(&ko_cut) {
                    ko.extend(
                        tokens
                            .into_iter()
                            .filter_map(|t| t.lemma())
                            .map(|w| (w, *st)),
                    );
                }
            }
            None => {
                for (text, st) in &ko_cut {
                    let runs = text
                        .split(|c: char| !is_hangul_syllable(c))
                        .filter(|w| !w.is_empty());
                    ko.extend(runs.map(|w| (w.to_owned(), *st)));
                }
            }
        }
    }

    let words = Arc::new(AnkiWords { zh, ko });
    *cache = Some((key, words.clone()));
    words
}

// ---------------------------------------------------------------------------
// Per-book cached analysis session (parallel segment once, fast section merge)
// ---------------------------------------------------------------------------

pub(crate) struct SectionAnalysis {
    pub(crate) spine: u32,
    pub(crate) title: String,
    pub(crate) chars: FxHashMap<char, u32>,
    pub(crate) words: FxHashMap<String, u32>,
    pub(crate) total_chars: u32,
    pub(crate) total_words: u32,
    /// Kiwi grammar morphemes keyed `form / tag`, as on desktop.
    pub(crate) grammar: FxHashMap<String, u32>,
    /// Index of this section in the desktop extraction
    /// ([`BookSections::parsed`]), for word discovery.
    pub(crate) extract_index: Option<usize>,
    /// Han characters as the desktop counts them (`class_counts[0]`).
    pub(crate) han_total: u64,
    /// See `SectionStats::unglued`.
    pub(crate) unglued: FxHashMap<String, u32>,
    /// Kiwi's proper nouns (Korean books).
    pub(crate) proper_names: FxHashMap<String, u32>,
}

#[derive(uniffi::Object)]
pub struct BookAnalysisSession {
    korean: bool,
    sections: Vec<SectionAnalysis>,
    parsed: Option<hanstat_reading_core::extract::Book>,
    auto_names: Vec<String>,
    notes: Vec<String>,
}

impl BookAnalysisSession {
    /// The names this analysis found itself: the forced ones and, for
    /// Korean, Kiwi's proper nouns.
    fn book_names(&self) -> impl Iterator<Item = &str> {
        self.auto_names.iter().map(String::as_str).chain(
            self.sections
                .iter()
                .flat_map(|s| s.proper_names.keys().map(String::as_str)),
        )
    }
}

#[uniffi::export]
impl BookAnalysisSession {
    #[uniffi::constructor]
    pub fn build(
        book: Arc<ReaderBook>,
        matcher: Arc<VocabMatcher>,
        korean_override: Option<bool>,
    ) -> Arc<Self> {
        Self::build_with_options(book, matcher, korean_override, None)
    }

    #[uniffi::constructor]
    pub fn build_with_options(
        book: Arc<ReaderBook>,
        matcher: Arc<VocabMatcher>,
        korean_override: Option<bool>,
        segmenter_override: Option<String>,
    ) -> Arc<Self> {
        let info = book.info();
        let korean = korean_override.unwrap_or(info.korean);
        let full = crate::analysis::book_sections_full_with_segmenter(
            &book,
            korean,
            &matcher,
            segmenter_override.as_deref(),
        );
        Arc::new(Self {
            korean,
            sections: full.sections,
            parsed: full.parsed,
            auto_names: full.auto_names,
            notes: full.notes,
        })
    }

    /// The desktop report's notes on the book's text (extraction, Private
    /// Use Area characters, script folding, normalisation).
    pub fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    /// Readability scores (Flesch–Kincaid, Amstad/WSTF 1, Kandel–Moles, LIX)
    /// for the included sections of an English, German, or French book.
    pub fn european_readability(
        &self,
        excluded_spines: Vec<u32>,
    ) -> Option<crate::european::EuropeanReadability> {
        let parsed = self.parsed.as_ref()?;
        if !parsed.lang.is_latin() {
            return None;
        }
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut paragraphs: Vec<&str> = Vec::new();
        for sec in &self.sections {
            if excluded.contains(&sec.spine) {
                continue;
            }
            if let Some(idx) = sec.extract_index
                && let Some(section) = parsed.sections.get(idx)
            {
                for p in &section.paragraphs {
                    paragraphs.push(p.as_str());
                }
            }
        }
        if paragraphs.is_empty() {
            return None;
        }
        let m = hanstat_analysis::european::compute_readability(parsed.lang, &paragraphs);
        Some(crate::european::EuropeanReadability {
            words: m.words,
            sentences: m.sentences,
            avg_sentence_len: m.avg_sentence_len,
            avg_syllables_per_word: m.avg_syllables_per_word,
            lix: m.lix,
            primary_name: m.primary_name.to_owned(),
            primary_score: m.primary_score,
            secondary_name: m.secondary_name.to_owned(),
            secondary_score: m.secondary_score,
        })
    }

    /// This book's words (included sections, most frequent first) that
    /// books marked read made known, taken back ones included and flagged.
    pub fn reading_words(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
    ) -> Vec<ReadingWordRow> {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut words: FxHashMap<&str, u32> = FxHashMap::default();
        for sec in self
            .sections
            .iter()
            .filter(|s| !excluded.contains(&s.spine))
        {
            for (w, &n) in &sec.words {
                *words.entry(w.as_str()).or_default() += n;
            }
        }
        let (learned, taken_back) = if self.korean {
            (&matcher.learned_ko, &matcher.taken_back_ko)
        } else {
            (&matcher.learned_zh, &matcher.taken_back_zh)
        };
        let mut rows: Vec<ReadingWordRow> = words
            .into_iter()
            .filter_map(|(w, count)| {
                let key = if self.korean {
                    w.trim().to_owned()
                } else {
                    matcher.norm_zh(w).into_owned()
                };
                learned.contains(&key).then(|| ReadingWordRow {
                    word: w.to_owned(),
                    count,
                    taken_back: taken_back.contains(&key),
                    status: matcher.status_of(w, self.korean),
                })
            })
            .collect();
        rows.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
        rows
    }

    /// The desktop's name suggestions for the included sections: word
    /// discovery for Chinese (a few seconds on a novel: call off the main
    /// thread), Kiwi's proper nouns for Korean. Saved names never show.
    pub fn suggest_words(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
    ) -> Vec<SuggestedWord> {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let included: Vec<&SectionAnalysis> = self
            .sections
            .iter()
            .filter(|s| !excluded.contains(&s.spine))
            .collect();
        if self.korean {
            let saved: FxHashSet<&str> = matcher.seg_user_ko.iter().map(String::as_str).collect();
            let mut names: FxHashMap<&str, u32> = FxHashMap::default();
            for sec in &included {
                for (w, &n) in &sec.proper_names {
                    *names.entry(w.as_str()).or_default() += n;
                }
            }
            let mut rows: Vec<SuggestedWord> = names
                .into_iter()
                .filter(|(w, _)| !saved.contains(w))
                .map(|(w, n)| SuggestedWord {
                    word: w.to_owned(),
                    occurrences: n,
                    split_occurrences: 0,
                    dependency: 0.0,
                    boundary_freedom: 0.0,
                    in_dictionary: false,
                    recommended: false,
                })
                .collect();
            rows.sort_unstable_by(|a, b| {
                b.occurrences
                    .cmp(&a.occurrences)
                    .then_with(|| a.word.cmp(&b.word))
            });
            return rows;
        }
        let Some(parsed) = &self.parsed else {
            return Vec::new();
        };
        if parsed.lang.is_latin() {
            return Vec::new();
        }
        let mut mask = vec![false; parsed.sections.len()];
        let mut words: FxHashMap<&str, u32> = FxHashMap::default();
        let mut unglued: std::collections::HashMap<String, u32> = Default::default();
        let mut han_total = 0u64;
        for sec in &included {
            if let Some(i) = sec.extract_index
                && let Some(slot) = mask.get_mut(i)
            {
                *slot = true;
            }
            han_total += sec.han_total;
            for (w, &n) in &sec.words {
                *words.entry(w.as_str()).or_default() += n;
            }
            for (w, &n) in &sec.unglued {
                *unglued.entry(w.clone()).or_default() += n;
            }
        }
        let mut word_freq: Vec<(String, u32)> =
            words.into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        word_freq.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut known: std::collections::HashSet<String> =
            matcher.seg_user_zh.iter().cloned().collect();
        known.extend(self.auto_names.iter().cloned());
        let opts = hanstat_analysis::discover::Options::new(han_total, unglued);
        let mut found =
            hanstat_analysis::discover::discover(parsed, &mask, &word_freq, &known, &opts);
        // The desktop's default order: best guesses, other suggestions,
        // always cut apart, common words; discovery's order within each.
        found.sort_by_key(|c| {
            if c.recommended {
                0
            } else if c.in_dictionary {
                3
            } else if c.split_occurrences() == c.occurrences {
                2
            } else {
                1
            }
        });
        found
            .into_iter()
            .map(|c| SuggestedWord {
                split_occurrences: c.split_occurrences(),
                boundary_freedom: c.left_entropy.min(c.right_entropy),
                word: c.word,
                occurrences: c.occurrences,
                dependency: c.dependency,
                in_dictionary: c.in_dictionary,
                recommended: c.recommended,
            })
            .collect()
    }

    pub fn report(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
        max_rows: u32,
    ) -> BookAnalysisReport {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut chars: FxHashMap<char, u32> = FxHashMap::default();
        let mut words: FxHashMap<String, u32> = FxHashMap::default();
        let mut grammar: FxHashMap<&str, u32> = FxHashMap::default();
        let mut total_characters = 0u32;
        let mut total_words = 0u32;
        let mut included_sections = 0u32;
        let mut section_rows = Vec::with_capacity(self.sections.len());

        for sec in &self.sections {
            section_rows.push(AnalyzedSectionRow {
                spine: sec.spine,
                title: sec.title.clone(),
                characters: sec.total_chars,
                words: sec.total_words,
            });
            if excluded.contains(&sec.spine) {
                continue;
            }
            included_sections += 1;
            total_characters = total_characters.saturating_add(sec.total_chars);
            total_words = total_words.saturating_add(sec.total_words);
            for (&ch, &n) in &sec.chars {
                *chars.entry(ch).or_default() += n;
            }
            for (w, &n) in &sec.words {
                *words.entry(w.clone()).or_default() += n;
            }
            for (g, &n) in &sec.grammar {
                *grammar.entry(g.as_str()).or_default() += n;
            }
        }
        let mut grammar_rows: Vec<AnalyzedGrammarRow> = grammar
            .into_iter()
            .map(|(key, count)| {
                let (form, tag) = key.split_once(" / ").unwrap_or((key, ""));
                AnalyzedGrammarRow {
                    form: form.to_owned(),
                    tag: tag.to_owned(),
                    count,
                    level: hanstat_analysis::korean::grammar_level(form, tag),
                }
            })
            .collect();
        grammar_rows.sort_unstable_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.form.cmp(&b.form))
                .then_with(|| a.tag.cmp(&b.tag))
        });

        let chars = fold_char_counts(chars, !self.korean && matcher.match_script_variants);
        let unique_characters = chars.len() as u32;
        let unique_words = words.len() as u32;

        let mut char_vec: Vec<(char, u32)> = chars.into_iter().collect();
        char_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut word_vec: Vec<(String, u32)> = words.into_iter().collect();
        word_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut known_word_occurrences = 0u32;
        let mut known_unique_words = 0u32;
        let mut counted_total_words = 0u32;
        let mut counted_unique_words = 0u32;
        let limit = if max_rows == 0 {
            usize::MAX
        } else {
            (max_rows as usize).clamp(50, 200_000)
        };
        let mut word_rows = Vec::with_capacity(word_vec.len().min(limit));
        let mut unknown_counts: Vec<u32> = Vec::new();
        let mut anki_breakdown = AnkiBreakdown::default();
        let mut word_length_counts = vec![0u32; 4];
        // Names are left out of the coverage, as on the desktop Overview:
        // the user's, the analysis's own and Kiwi's proper nouns.
        let names = matcher.book_names(self.book_names(), self.korean);
        let (mut name_tokens, mut name_unique) = (0u32, 0u32);

        for (w, count) in word_vec {
            let char_len = w.chars().count();
            if char_len > 0 {
                word_length_counts[(char_len - 1).min(3)] += 1;
            }
            let status = matcher.status_of(&w, self.korean);
            let name = !status.is_known() && names.marks(&w);
            if name {
                name_tokens = name_tokens.saturating_add(count);
                name_unique += 1;
            }
            let counted = (!matcher.skip_hapax || count > 1) && !name;
            if counted {
                counted_total_words = counted_total_words.saturating_add(count);
                counted_unique_words += 1;
                match status {
                    WordKnowledgeStatus::AnkiMature => {
                        anki_breakdown.mature_unique += 1;
                        anki_breakdown.mature_occ = anki_breakdown.mature_occ.saturating_add(count);
                    }
                    WordKnowledgeStatus::AnkiYoung => {
                        anki_breakdown.young_unique += 1;
                        anki_breakdown.young_occ = anki_breakdown.young_occ.saturating_add(count);
                    }
                    WordKnowledgeStatus::AnkiLearning => {
                        anki_breakdown.learning_unique += 1;
                        anki_breakdown.learning_occ =
                            anki_breakdown.learning_occ.saturating_add(count);
                    }
                    WordKnowledgeStatus::AnkiNew => {
                        anki_breakdown.new_unique += 1;
                        anki_breakdown.new_occ = anki_breakdown.new_occ.saturating_add(count);
                    }
                    WordKnowledgeStatus::Unknown | WordKnowledgeStatus::KnownListed => {
                        anki_breakdown.unseen_unique += 1;
                        anki_breakdown.unseen_occ = anki_breakdown.unseen_occ.saturating_add(count);
                    }
                }
                if status.is_known() {
                    known_word_occurrences = known_word_occurrences.saturating_add(count);
                    known_unique_words += 1;
                } else {
                    unknown_counts.push(count);
                }
            }
            if word_rows.len() < limit {
                let badges = vocab::word_level_badges(&w, Lang::from_korean(self.korean));
                word_rows.push(AnalyzedWordRow {
                    word: w,
                    count,
                    status,
                    badges,
                });
            }
        }

        let eff_total_words = if matcher.skip_hapax {
            counted_total_words
        } else {
            total_words.saturating_sub(name_tokens)
        };
        let eff_unique_words = if matcher.skip_hapax {
            counted_unique_words
        } else {
            unique_words.saturating_sub(name_unique)
        };
        let coverage_milestones =
            compute_coverage_milestones(eff_total_words, known_word_occurrences, &unknown_counts);

        let char_rows = char_vec
            .into_iter()
            .take(limit)
            .map(|(c, count)| AnalyzedCharRow {
                character: c.to_string(),
                count,
            })
            .collect();

        BookAnalysisReport {
            korean: self.korean,
            total_characters,
            unique_characters,
            total_words: eff_total_words,
            unique_words: eff_unique_words,
            known_word_occurrences,
            known_unique_words,
            included_sections,
            sections: section_rows,
            characters: char_rows,
            words: word_rows,
            grammar: grammar_rows,
            coverage_milestones,
            anki_breakdown,
            word_length_counts,
        }
    }

    /// Export a UTF-8 TSV study list of unknown words from the included sections,
    /// ranked by frequency (same format as desktop's study-before-reading export).
    pub fn study_list_tsv(&self, matcher: Arc<VocabMatcher>, excluded_spines: Vec<u32>) -> String {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut words: FxHashMap<String, u32> = FxHashMap::default();
        for sec in &self.sections {
            if excluded.contains(&sec.spine) {
                continue;
            }
            for (w, &n) in &sec.words {
                *words.entry(w.clone()).or_default() += n;
            }
        }
        let names = matcher.book_names(self.book_names(), self.korean);
        let mut unknown: Vec<(String, u32)> = words
            .into_iter()
            .filter(|(w, _)| !matcher.status_of(w, self.korean).is_known() && !names.marks(w))
            .collect();
        unknown.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        vocab::format_study_list_tsv(&unknown)
    }

    /// Export all words in included sections as UTF-8 CSV (with BOM, desktop parity).
    pub fn words_csv(&self, matcher: Arc<VocabMatcher>, excluded_spines: Vec<u32>) -> String {
        let rep = self.report(matcher, excluded_spines, 0);
        let rows: Vec<(&str, u32, &str, String)> = rep
            .words
            .iter()
            .map(|row| {
                let status = match row.status {
                    WordKnowledgeStatus::Unknown => "unknown",
                    WordKnowledgeStatus::KnownListed => "known",
                    WordKnowledgeStatus::AnkiNew => "anki_new",
                    WordKnowledgeStatus::AnkiLearning => "anki_learning",
                    WordKnowledgeStatus::AnkiYoung => "anki_young",
                    WordKnowledgeStatus::AnkiMature => "anki_mature",
                };
                (row.word.as_str(), row.count, status, row.badges.join(";"))
            })
            .collect();
        vocab::format_analyzed_words_csv(&rows, u64::from(rep.total_words))
    }

    /// Export all characters in included sections as UTF-8 CSV (with BOM).
    pub fn characters_csv(&self, matcher: Arc<VocabMatcher>, excluded_spines: Vec<u32>) -> String {
        let rep = self.report(matcher, excluded_spines, 0);
        let rows: Vec<(&str, u32)> = rep
            .characters
            .iter()
            .map(|row| (row.character.as_str(), row.count))
            .collect();
        vocab::format_analyzed_chars_csv(&rows, u64::from(rep.total_characters))
    }

    /// Export unknown words (frequency-ranked, one per line) as plain UTF-8 TXT.
    pub fn unknown_words_txt(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
    ) -> String {
        let rep = self.report(matcher, excluded_spines, 0);
        let mut out = String::new();
        for row in rep.words {
            if !row.status.is_known() {
                out.push_str(&row.word);
                out.push('\n');
            }
        }
        out
    }

    /// Export a complete UTF-8 JSON analysis report for this book.
    pub fn full_report_json(
        &self,
        title: String,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
    ) -> String {
        let rep = self.report(matcher, excluded_spines, 0);
        let cov = if rep.total_words > 0 {
            (f64::from(rep.known_word_occurrences) / f64::from(rep.total_words)) * 100.0
        } else {
            0.0
        };
        let payload = serde_json::json!({
            "title": title,
            "language": if rep.korean { "ko" } else { "zh" },
            "total_characters": rep.total_characters,
            "unique_characters": rep.unique_characters,
            "total_words": rep.total_words,
            "unique_words": rep.unique_words,
            "known_word_occurrences": rep.known_word_occurrences,
            "known_unique_words": rep.known_unique_words,
            "word_coverage_percent": cov,
            "included_sections": rep.included_sections,
            "word_length_counts": rep.word_length_counts,
            "coverage_milestones": rep.coverage_milestones.iter().map(|m| serde_json::json!({
                "target_percent": m.target_percent,
                "words_needed": m.words_needed,
                "already_reached": m.already_reached,
            })).collect::<Vec<_>>(),
            "sections": rep.sections.iter().map(|s| serde_json::json!({
                "spine": s.spine,
                "title": s.title,
                "characters": s.characters,
                "words": s.words,
            })).collect::<Vec<_>>(),
            "words": rep.words.iter().map(|w| serde_json::json!({
                "word": w.word,
                "count": w.count,
                "known": w.status.is_known(),
                "levels": w.badges,
            })).collect::<Vec<_>>(),
            "characters": rep.characters.iter().map(|c| serde_json::json!({
                "character": c.character,
                "count": c.count,
            })).collect::<Vec<_>>(),
        });
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
    }

    /// All unique words in included sections (frequency order, one per line) for clipboard copy.
    pub fn unique_words_text(&self, excluded_spines: Vec<u32>) -> String {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut words: FxHashMap<&str, u32> = FxHashMap::default();
        for sec in &self.sections {
            if excluded.contains(&sec.spine) {
                continue;
            }
            for (w, &n) in &sec.words {
                *words.entry(w.as_str()).or_default() += n;
            }
        }
        let mut vec: Vec<(&str, u32)> = words.into_iter().collect();
        vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let mut out = String::new();
        for (w, _) in vec {
            out.push_str(w);
            out.push('\n');
        }
        out
    }

    /// All unique characters in included sections (frequency order, joined) for clipboard copy.
    pub fn unique_chars_text(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
    ) -> String {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let mut chars: FxHashMap<char, u32> = FxHashMap::default();
        for sec in &self.sections {
            if excluded.contains(&sec.spine) {
                continue;
            }
            for (&c, &n) in &sec.chars {
                *chars.entry(c).or_default() += n;
            }
        }
        let chars = fold_char_counts(chars, !self.korean && matcher.match_script_variants);
        let mut vec: Vec<(char, u32)> = chars.into_iter().collect();
        vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        vec.into_iter().map(|(c, _)| c).collect()
    }
}

fn compute_coverage_milestones(
    total_words: u32,
    known_occ: u32,
    unknown_counts_desc: &[u32],
) -> Vec<CoverageMilestone> {
    const TARGETS: [u32; 5] = [80, 90, 95, 98, 99];
    if total_words == 0 {
        return TARGETS
            .into_iter()
            .map(|t| CoverageMilestone {
                target_percent: t,
                words_needed: 0,
                already_reached: true,
            })
            .collect();
    }
    let total_f = f64::from(total_words);
    TARGETS
        .into_iter()
        .map(|target| {
            let goal = ((f64::from(target) / 100.0) * total_f).ceil() as u64;
            let mut acc = u64::from(known_occ);
            if acc >= goal {
                return CoverageMilestone {
                    target_percent: target,
                    words_needed: 0,
                    already_reached: true,
                };
            }
            let mut needed = 0u32;
            for &c in unknown_counts_desc {
                acc += u64::from(c);
                needed += 1;
                if acc >= goal {
                    break;
                }
            }
            CoverageMilestone {
                target_percent: target,
                words_needed: needed,
                already_reached: false,
            }
        })
        .collect()
}

/// Characters counted as one when they are the Traditional and Simplified
/// forms of each other (with "match across scripts", as on the desktop:
/// `analyze::folded_freq`), each under the book's most frequent form.
pub(crate) fn fold_char_counts(chars: FxHashMap<char, u32>, on: bool) -> FxHashMap<char, u32> {
    if !on {
        return chars;
    }
    hanstat_analysis::analyze::fold_char_counts(chars, true)
        .into_iter()
        .collect()
}

pub(crate) fn analyze_section(
    spine: u32,
    title: String,
    text: &str,
    korean: bool,
    matcher: &VocabMatcher,
) -> SectionAnalysis {
    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_chars = 0u32;
    let mut total_words = 0u32;

    if korean {
        let mut iter = text.char_indices().peekable();
        while let Some(&(start_b, ch)) = iter.peek() {
            if !is_hangul_syllable(ch) {
                iter.next();
                continue;
            }
            let mut end_b = start_b;
            while let Some(&(b, c)) = iter.peek() {
                if !is_hangul_syllable(c) {
                    break;
                }
                *chars.entry(c).or_default() += 1;
                total_chars += 1;
                end_b = b + c.len_utf8();
                iter.next();
            }
            let word = &text[start_b..end_b];
            *words.entry(word.to_owned()).or_default() += 1;
            total_words += 1;
        }
    } else {
        let mut iter = text.char_indices().peekable();
        while let Some(&(start_b, ch)) = iter.peek() {
            if !is_han(ch) {
                iter.next();
                continue;
            }
            let mut end_b = start_b;
            while let Some(&(b, c)) = iter.peek() {
                if !is_han(c) {
                    break;
                }
                *chars.entry(c).or_default() += 1;
                total_chars += 1;
                end_b = b + c.len_utf8();
                iter.next();
            }
            let run = &text[start_b..end_b];
            for (_, _, token) in
                reader_words::segment_chinese_run_jieba(run, &matcher.zh, &matcher.names_zh)
            {
                *words.entry(token.to_owned()).or_default() += 1;
                total_words += 1;
            }
        }
    }

    SectionAnalysis {
        spine,
        title,
        chars,
        words,
        total_chars,
        total_words,
        grammar: FxHashMap::default(),
        extract_index: None,
        han_total: u64::from(total_chars),
        unglued: FxHashMap::default(),
        proper_names: FxHashMap::default(),
    }
}

/// Expand script variants helper re-used internally if needed.
#[allow(dead_code)]
fn _keep_s2t_imported(s: &str) -> String {
    fold_s2t(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_input() -> VocabSnapshotInput {
        VocabSnapshotInput {
            hsk2025_levels: vec![1],
            hsk2021_levels: vec![],
            hsk2_levels: vec![],
            tocfl_levels: vec![],
            korean_levels: vec![1],
            marked_known_zh: vec!["渡口".to_owned()],
            marked_unknown_zh: vec![],
            list_words_zh: vec![],
            names_zh: vec!["白柳".to_owned()],
            marked_known_ko: vec![],
            marked_unknown_ko: vec![],
            list_words_ko: vec![],
            names_ko: vec![],
            learned_reading_zh: vec![],
            learned_reading_ko: vec![],
            taken_back_zh: vec![],
            taken_back_ko: vec![],
            match_script_variants: true,
            match_korean_forms: true,
            anki_new: vec!["石阶".to_owned()],
            anki_learning: vec![],
            anki_young: vec!["灯笼".to_owned()],
            anki_mature: vec![],
            skip_hapax: false,
        }
    }

    #[test]
    fn anki_fields_follow_the_desktop_rules() {
        let mut input = empty_input();
        input.anki_young = vec![
            "{{c1::電腦::computer}}<br>手机[shǒujī]".to_owned(),
            "我们去吃饭吧。".to_owned(),
        ];
        input.anki_mature = vec!["학교에서 공부".to_owned()];
        let matcher = VocabMatcher::new(input);
        // Cleaned, each Han run a word; folded across scripts.
        assert_eq!(
            matcher.word_status("电脑".to_owned(), false),
            WordKnowledgeStatus::AnkiYoung
        );
        assert_eq!(
            matcher.word_status("手机".to_owned(), false),
            WordKnowledgeStatus::AnkiYoung
        );
        // A sentence is cut into words, never a word itself.
        assert_eq!(
            matcher.word_status("吃饭".to_owned(), false),
            WordKnowledgeStatus::AnkiYoung
        );
        assert!(!matcher.is_known("我们去吃饭吧".to_owned(), false));
        // Without Kiwi, Korean notes give their Hangul runs.
        assert_eq!(
            matcher.status_of("공부", true),
            WordKnowledgeStatus::AnkiMature
        );
        assert_eq!(
            matcher.status_of("학교에서", true),
            WordKnowledgeStatus::AnkiMature
        );
        // Characters of known words are known.
        assert!(matcher.char_known('腦', false));
    }

    #[test]
    fn vocab_matcher_highlights_chinese_and_respects_script_folding() {
        let matcher = VocabMatcher::new(empty_input());
        assert!(matcher.is_known("渡口".to_owned(), false));
        assert!(matcher.is_known("燈籠".to_owned(), false)); // Traditional folds to 灯笼 (Anki Young)
        assert_eq!(
            matcher.word_status("石阶".to_owned(), false),
            WordKnowledgeStatus::AnkiNew
        );
        // A name is no known word (as on desktop), but never highlighted.
        assert!(!matcher.is_known("白柳".to_owned(), false));
        assert!(matcher.names_zh.is_name("白柳"));

        // Unknown-only mode highlights 石阶 and unknown words, but NOT 渡口 / 灯笼 / 白柳.
        let text = "白柳在渡口看见石阶上的灯笼。";
        let unknown_spans = matcher.highlight_chapter(text.to_owned(), false, 1);
        let highlighted: Vec<String> = unknown_spans
            .iter()
            .map(|sp| {
                let u16s: Vec<u16> = text.encode_utf16().collect();
                String::from_utf16_lossy(&u16s[sp.start as usize..sp.end as usize])
            })
            .collect();
        assert!(
            highlighted.iter().any(|w| w == "石阶"),
            "got {highlighted:?}"
        );
        assert!(
            !highlighted.iter().any(|w| w == "渡口"),
            "got {highlighted:?}"
        );
        assert!(
            !highlighted.iter().any(|w| w == "灯笼"),
            "got {highlighted:?}"
        );
        assert!(
            !highlighted.iter().any(|w| w == "白柳"),
            "got {highlighted:?}"
        );
    }

    #[test]
    fn vocab_matcher_highlights_korean_and_strips_particles() {
        let matcher = VocabMatcher::new(empty_input());
        // 가게 is in Korean level 1; 가게에서 should match when match_korean_forms = true.
        assert!(matcher.is_known("가게에서".to_owned(), true));
        assert!(!matcher.is_known("등대에서".to_owned(), true));
        let spans = matcher.highlight_chapter("가게에서 등대를 보았다.".to_owned(), true, 1);
        assert!(!spans.is_empty());
    }

    #[test]
    fn suggest_words_finds_an_invented_name_and_skips_saved_names() {
        let dir = std::env::temp_dir().join(format!("yedu-suggest-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("book.txt");
        let lines = [
            "蒋舸推开门，看见院子里没有人。",
            "她想了想，蒋舸还是走了进去。",
            "第二天早上，蒋舸又去了河边。",
            "老人问蒋舸要不要喝茶。",
            "雨停以后蒋舸慢慢回家。",
            "孩子们都很喜欢蒋舸讲的故事。",
        ];
        let mut text = String::from("第一章\n\n");
        for i in 0..12 {
            text.push_str(lines[i % lines.len()]);
            text.push_str("天气很好，大家都在外面。\n\n");
        }
        std::fs::write(&path, text).unwrap();
        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            crate::TextEncoding::Utf8,
            crate::TextLanguage::Chinese,
        )
        .unwrap();
        let matcher = VocabMatcher::new(empty_input());
        let session = BookAnalysisSession::build(book.clone(), matcher.clone(), Some(false));
        let found = session.suggest_words(matcher, vec![]);
        let name = found
            .iter()
            .find(|c| c.word == "蒋舸")
            .expect("蒋舸 suggested");
        assert_eq!(name.occurrences, 12);
        assert_eq!(name.split_occurrences, 12, "{found:?}");

        let mut input = empty_input();
        input.names_zh = vec!["蒋舸".to_owned()];
        let with_name = VocabMatcher::new(input);
        let session = BookAnalysisSession::build(book, with_name.clone(), Some(false));
        let found = session.suggest_words(with_name, vec![]);
        assert!(found.iter().all(|c| c.word != "蒋舸"), "{found:?}");

        // Words from reading: learned ones in this book, taken back flagged, T/S folded.
        let mut input = empty_input();
        input.learned_reading_zh = vec!["天氣".to_owned(), "外面".to_owned(), "飞机".to_owned()];
        input.taken_back_zh = vec!["外面".to_owned()];
        let learned = VocabMatcher::new(input);
        let rows = session.reading_words(learned, vec![]);
        let words: Vec<(&str, u32, bool)> = rows
            .iter()
            .map(|r| (r.word.as_str(), r.count, r.taken_back))
            .collect();
        assert_eq!(words, vec![("外面", 12, true), ("天气", 12, false)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinyin_tones_and_badges_export() {
        let spans = pinyin_tone_spans("shuō huà".to_owned(), "说话".to_owned());
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].tone, 1);
        assert_eq!(spans[1].tone, 4);
        let badges = word_level_badges("說話".to_owned(), false);
        assert!(badges.iter().any(|b| b.starts_with("HSK")));
    }

    #[test]
    fn analysis_milestones_anki_breakdown_and_exports() {
        let dir = std::env::temp_dir().join(format!("yedu-vocab-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("sample.txt");
        std::fs::write(
            &txt,
            "渡口起雾了。渡口亮着灯笼。渡口的小船驶进雾里。灯笼照亮河堤。\n",
        )
        .unwrap();
        let matcher = VocabMatcher::new(VocabSnapshotInput {
            hsk2025_levels: vec![],
            hsk2021_levels: vec![],
            hsk2_levels: vec![],
            tocfl_levels: vec![],
            korean_levels: vec![],
            marked_known_zh: vec!["渡口".into()],
            marked_unknown_zh: vec![],
            list_words_zh: vec![],
            names_zh: vec![],
            marked_known_ko: vec![],
            marked_unknown_ko: vec![],
            list_words_ko: vec![],
            names_ko: vec![],
            learned_reading_zh: vec![],
            learned_reading_ko: vec![],
            taken_back_zh: vec![],
            taken_back_ko: vec![],
            match_script_variants: true,
            match_korean_forms: true,
            anki_new: vec![],
            anki_learning: vec![],
            anki_young: vec!["灯笼".into()],
            anki_mature: vec![],
            skip_hapax: false,
        });
        let book = ReaderBook::open(
            txt.to_string_lossy().into_owned(),
            crate::TextEncoding::Utf8,
            crate::TextLanguage::Chinese,
        )
        .unwrap();
        let session = BookAnalysisSession::build(book, matcher.clone(), Some(false));
        let rep = session.report(matcher.clone(), vec![], 0);
        assert_eq!(rep.words.len(), rep.unique_words as usize);
        assert_eq!(rep.characters.len(), rep.unique_characters as usize);
        assert_eq!(rep.coverage_milestones.len(), 5);
        assert_eq!(rep.word_length_counts.len(), 4);
        assert!(rep.anki_breakdown.young_unique >= 1);

        let wcsv = session.words_csv(matcher.clone(), vec![]);
        assert!(
            wcsv.starts_with("\u{FEFF}rank,word,count,percent,cumulative_percent,status,levels\n")
        );
        assert!(wcsv.contains("渡口"));
        let ccsv = session.characters_csv(matcher.clone(), vec![]);
        assert!(
            ccsv.starts_with("\u{FEFF}rank,character,unicode,count,percent,cumulative_percent\n")
        );
        assert!(ccsv.contains("U+"));
        let unk = session.unknown_words_txt(matcher.clone(), vec![]);
        assert!(!unk.lines().any(|l| l == "渡口"));
        let json = session.full_report_json("雾渡".into(), matcher.clone(), vec![]);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["title"], "雾渡");
        assert!(parsed["coverage_milestones"].as_array().unwrap().len() == 5);
        assert!(session.unique_words_text(vec![]).contains("渡口"));
        assert!(session.unique_chars_text(matcher, vec![]).contains('渡'));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod word_ends_bench {
    use super::*;

    #[test]
    #[ignore = "timing only"]
    fn word_ends_timing() {
        let e = Vec::<String>::new;
        let m = VocabMatcher::new(VocabSnapshotInput {
            hsk2025_levels: vec![1, 2, 3],
            hsk2021_levels: vec![],
            hsk2_levels: vec![],
            tocfl_levels: vec![],
            korean_levels: vec![],
            marked_known_zh: e(),
            marked_unknown_zh: e(),
            list_words_zh: e(),
            names_zh: e(),
            marked_known_ko: e(),
            marked_unknown_ko: e(),
            list_words_ko: e(),
            names_ko: e(),
            learned_reading_zh: e(),
            learned_reading_ko: e(),
            taken_back_zh: e(),
            taken_back_ko: e(),
            match_script_variants: true,
            match_korean_forms: false,
            anki_new: e(),
            anki_learning: e(),
            anki_young: e(),
            anki_mature: e(),
            skip_hapax: false,
        });
        m.word_ends("渡口".into());
        let t = std::time::Instant::now();
        for i in 0..1000 {
            let q = format!("说了梦话就醒了{}", char::from_u32(0x4E00 + i).unwrap());
            std::hint::black_box(m.word_ends(q));
        }
        eprintln!("word_ends: {:?} per call", t.elapsed() / 1000);
    }
}

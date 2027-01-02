use crate::ReaderBook;
use hanstat_analysis::reader_words;
use hanstat_analysis::segment::SegmenterKind;
use hanstat_reading_core::chars::{is_han, is_hangul_syllable};
use hanstat_reading_core::knowledge::{self, Knowledge, Names, Status};
use hanstat_reading_core::lang::{Lang, PerLang};
use hanstat_reading_core::pinyin;
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use hanstat_reading_core::vocab::{self, Curriculum};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CurriculumKind {
    Hsk2025,
    Hsk2021,
    Hsk2,
    Tocfl,
    Korean,
    Jlpt,
    CefrEn,
    CefrDe,
    CefrFr,
    CefrEs,
    CefrId,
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
            CurriculumKind::CefrEn => Self::CefrEn,
            CurriculumKind::CefrDe => Self::CefrDe,
            CurriculumKind::CefrFr => Self::CefrFr,
            CurriculumKind::CefrEs => Self::CefrEs,
            CurriculumKind::CefrId => Self::CefrId,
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

#[derive(Clone, Debug, Default, uniffi::Record)]
pub struct LangVocabInput {
    pub lang: String,
    pub curriculum_levels: Vec<u8>,
    pub marked_known: Vec<String>,
    pub marked_unknown: Vec<String>,
    pub list_words: Vec<String>,
    pub names: Vec<String>,
    pub learned_reading: Vec<String>,
    pub taken_back: Vec<String>,
    /// The word fields of the notes chosen for this language, as Anki has them.
    pub anki_new: Vec<String>,
    pub anki_learning: Vec<String>,
    pub anki_young: Vec<String>,
    pub anki_mature: Vec<String>,
    /// Pre-extracted/lemmatized Anki words synced from another device (injected directly
    /// without re-segmenting, so desktop Kiwi/LTP/Sudachi lemmas survive on E-Ink).
    #[uniffi(default = [])]
    pub synced_anki_new: Vec<String>,
    #[uniffi(default = [])]
    pub synced_anki_learning: Vec<String>,
    #[uniffi(default = [])]
    pub synced_anki_young: Vec<String>,
    #[uniffi(default = [])]
    pub synced_anki_mature: Vec<String>,
}

#[derive(Clone, Debug, Default, uniffi::Record)]
pub struct VocabSnapshotInput {
    pub hsk2025_levels: Vec<u8>,
    pub hsk2021_levels: Vec<u8>,
    pub hsk2_levels: Vec<u8>,
    pub tocfl_levels: Vec<u8>,
    pub per_lang: Vec<LangVocabInput>,
    pub match_script_variants: bool,
    /// Every form of a known word is known (뽀뽀했다 with 뽀뽀하다, `went`
    /// with `go`); off, each form is a word of its own in the reader.
    pub match_word_forms: bool,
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
    pub total_book_words: u32,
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
    pub lang: String,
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
    /// Unique word counts by character length: [1-char, 2-char, 3-char, 4-char, 5+-char].
    pub word_length_counts: Vec<u32>,
    /// Running token counts by character length: [1-char, 2-char, 3-char, 4-char, 5+-char].
    pub word_length_tokens: Vec<u32>,
    /// Human-readable label of the analyzer that produced this report (e.g. "Kiwi CoNg").
    pub analyzer_label: String,
    /// True when produced by a lightweight fallback (Jieba / Korean or Japanese fallback).
    pub is_fallback: bool,
    /// Authoring platform when loaded from a synced analysis (e.g. "desktop"), else `None`.
    pub synced_from: Option<String>,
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

#[derive(Clone, Debug, uniffi::Record)]
pub struct LevelBarSegment {
    pub label: String,
    pub count: u64,
    /// Which level of the list it is, from 0: its colour stays the same in
    /// books that lack other levels.
    pub level: u32,
}

fn level_segments(labels: &[&str], counts: &[u64]) -> Vec<LevelBarSegment> {
    (0..)
        .zip(labels.iter().zip(counts))
        .filter(|(_, (_, n))| **n > 0)
        .map(|(level, (label, &count))| LevelBarSegment {
            label: (*label).to_owned(),
            count,
            level,
        })
        .collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BookLevelBar {
    pub title: String,
    pub note: String,
    pub segments: Vec<LevelBarSegment>,
}

/// Computes language-appropriate curriculum & frequency level breakdowns (JLPT,
/// Jiten Novel Frequency, KANJIDIC2 School Grade, CEFR, HSK 3.0, TOCFL, NIKL)
/// for Book Overview stacked bars and PNG cards.
#[uniffi::export]
pub fn compute_book_level_bars(
    lang: String,
    words: Vec<AnalyzedWordRow>,
    chars: Vec<AnalyzedCharRow>,
) -> Vec<BookLevelBar> {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let mut bars = Vec::new();
    match l {
        Lang::Ja => {
            let mut jlpt = [0u64; 6]; // [N5, N4, N3, N2, N1, Other]
            let mut jiten = [0u64; 6]; // [Top 1k, 1k-3k, 3k-10k, 10k-30k, 30k+, Unlisted]
            for w in &words {
                let c = u64::from(w.count);
                match hanstat_analysis::japanese::level_or_frequency_band(&w.word) {
                    Some((lvl, _)) if (1..=5).contains(&lvl) => jlpt[(lvl - 1) as usize] += c,
                    _ => jlpt[5] += c,
                }
                match hanstat_analysis::japanese::jiten_rank_for_headword(&w.word) {
                    Some(r) if r <= 1_000 => jiten[0] += c,
                    Some(r) if r <= 3_000 => jiten[1] += c,
                    Some(r) if r <= 10_000 => jiten[2] += c,
                    Some(r) if r <= 30_000 => jiten[3] += c,
                    Some(_) => jiten[4] += c,
                    None => jiten[5] += c,
                }
            }
            if jlpt.iter().take(5).sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "JLPT level (running words)".to_owned(),
                    note: "Exact JLPT + Jiten frequency fallback".to_owned(),
                    segments: level_segments(&["N5", "N4", "N3", "N2", "N1", "Other"], &jlpt),
                });
            }
            if jiten.iter().take(5).sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "Jiten Novel frequency (running words)".to_owned(),
                    note: "Ranked across Japanese light novels & fiction".to_owned(),
                    segments: level_segments(
                        &["≤1k", "1k–3k", "3k–10k", "10k–30k", "30k+", "Unlisted"],
                        &jiten,
                    ),
                });
            }
            let mut grades = [0u64; 9]; // G1..G6, Joyo, Jinmei, Other
            for ch_row in &chars {
                let Some(ch) = ch_row.character.chars().next() else {
                    continue;
                };
                if !('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                    continue;
                }
                let c = u64::from(ch_row.count);
                match hanstat_analysis::japanese::kanji_grade(ch) {
                    Some(g @ 1..=6) => grades[(g - 1) as usize] += c,
                    Some(8) => grades[6] += c,
                    Some(9 | 10) => grades[7] += c,
                    _ => grades[8] += c,
                }
            }
            if grades.iter().sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "KANJIDIC2 school grade (kanji occurrences)".to_owned(),
                    note: "Grades 1–6, secondary Jōyō, and Jinmeiyō".to_owned(),
                    segments: level_segments(
                        &[
                            "G1", "G2", "G3", "G4", "G5", "G6", "Jōyō", "Jinmei", "Other",
                        ],
                        &grades,
                    ),
                });
            }
        }
        l if l.is_latin() => {
            let mut cefr = [0u64; 7]; // A1, A2, B1, B2, C1, C2, Other
            for w in &words {
                let c = u64::from(w.count);
                let badges = vocab::word_level_badges(&w.word, l);
                let slot = badges
                    .iter()
                    .find_map(|b| {
                        if b.contains("A1") {
                            Some(0)
                        } else if b.contains("A2") {
                            Some(1)
                        } else if b.contains("B1") {
                            Some(2)
                        } else if b.contains("B2") {
                            Some(3)
                        } else if b.contains("C1") {
                            Some(4)
                        } else if b.contains("C2") {
                            Some(5)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(6);
                cefr[slot] += c;
            }
            if cefr.iter().take(6).sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "CEFR level (running words)".to_owned(),
                    note: format!("{} curriculum breakdown", l.name()),
                    segments: level_segments(&["A1", "A2", "B1", "B2", "C1", "C2", "Other"], &cefr),
                });
            }
        }
        Lang::Zh => {
            let mut hsk = [0u64; 8]; // HSK 1..7, Other
            for w in &words {
                let c = u64::from(w.count);
                let badges = vocab::word_level_badges(&w.word, l);
                let slot = badges
                    .iter()
                    .find_map(|b| {
                        let s = b.strip_prefix("HSK ")?;
                        match s.chars().next()? {
                            '1' => Some(0),
                            '2' => Some(1),
                            '3' => Some(2),
                            '4' => Some(3),
                            '5' => Some(4),
                            '6' => Some(5),
                            '7'..='9' => Some(6),
                            _ => None,
                        }
                    })
                    .unwrap_or(7);
                hsk[slot] += c;
            }
            if hsk.iter().take(7).sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "HSK 3.0 level (running words)".to_owned(),
                    note: "Bands 1–6 and 7–9".to_owned(),
                    segments: level_segments(
                        &[
                            "HSK 1",
                            "HSK 2",
                            "HSK 3",
                            "HSK 4",
                            "HSK 5",
                            "HSK 6",
                            "HSK 7–9",
                            "Other",
                        ],
                        &hsk,
                    ),
                });
            }
        }
        Lang::Ko => {
            let mut nikl = [0u64; 4]; // Beginner, Intermediate, Advanced, Other
            for w in &words {
                let c = u64::from(w.count);
                let badges = vocab::word_level_badges(&w.word, l);
                let slot = badges
                    .iter()
                    .find_map(|b| {
                        if b.contains("초급") || b.contains("Beginner") || b.contains("1") {
                            Some(0)
                        } else if b.contains("중급")
                            || b.contains("Intermediate")
                            || b.contains("2")
                        {
                            Some(1)
                        } else if b.contains("고급") || b.contains("Advanced") || b.contains("3")
                        {
                            Some(2)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(3);
                nikl[slot] += c;
            }
            if nikl.iter().take(3).sum::<u64>() > 0 {
                bars.push(BookLevelBar {
                    title: "NIKL / TOPIK level (running words)".to_owned(),
                    note: "Beginner, Intermediate, Advanced".to_owned(),
                    segments: level_segments(
                        &["Beginner", "Intermediate", "Advanced", "Other"],
                        &nikl,
                    ),
                });
            }
        }
        _ => {}
    }
    bars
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

/// Percentage points a book's writing-style rating takes off its coverage,
/// the weight included ([`vocab::style_offset`]).
#[uniffi::export]
pub fn style_offset(score: f32, weight: f32) -> f64 {
    vocab::style_offset(score, weight)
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

#[uniffi::export]
pub fn format_vocab_word_list(words: Vec<String>, as_csv: bool) -> String {
    if as_csv {
        vocab::format_word_list_csv(&words)
    } else {
        vocab::format_word_list_txt(&words)
    }
}

#[derive(uniffi::Object)]
pub struct VocabMatcher {
    /// Words marking books read made known, taken back or not (desktop
    /// `ReadBook::words` + `across`), keyed like `taken_back`.
    learned: PerLang<FxHashSet<String>>,
    taken_back: PerLang<FxHashSet<String>>,
    match_script_variants: bool,
    match_word_forms: bool,
    /// Per-language word tables (desktop `anki::Knowledge`): Anki statuses and
    /// listed words (levels, lists, marks, books read) less those marked not known.
    tables: PerLang<Knowledge>,
    /// The user's names per language, by the shared rule.
    names: PerLang<Names>,
    /// Display entries for fast vocabulary search: `(display_word, source_label, marked_manually)`.
    entries: PerLang<Vec<(String, String, bool)>>,
    /// Per-language forced user names/terms for segmentation.
    pub(crate) seg_user: PerLang<Vec<String>>,
    /// Chinese imported word lists (join tokens the model split).
    pub(crate) seg_known_zh: Vec<String>,
    /// Cached Chinese reader cutter (LTP when cached & preferred) keyed by script variant.
    zh_cutter: std::sync::Mutex<
        Option<(
            hanstat_reading_core::script::Variant,
            Arc<reader_words::ChineseCutter>,
        )>,
    >,
    seg_digest: String,
    pub(crate) skip_hapax: bool,
}

/// The dictionary forms of those `words` that are written as another form of
/// one word (desktop `known::dictionary_forms`). None without the language's
/// analysis model; each word is analysed once.
fn dictionary_forms<'a>(lang: Lang, words: impl Iterator<Item = &'a str>) -> Vec<String> {
    type Forms = FxHashMap<String, Option<String>>;
    static CACHE: [std::sync::Mutex<Option<Forms>>; 2] = [const { std::sync::Mutex::new(None) }; 2];
    let mut cache = CACHE[usize::from(lang.is_ja())]
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_default();
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let mut new: Vec<String> = words
        .iter()
        .filter(|w| !cache.contains_key(**w))
        .map(|w| (*w).to_owned())
        .collect();
    new.sort_unstable();
    new.dedup();
    if lang.is_ko() {
        // Words of the curriculum are written in their dictionary form.
        new.retain(|w| {
            let known = vocab::word_level(Curriculum::Korean, w).is_some();
            if known {
                cache.insert(w.clone(), None);
            }
            !known
        });
        if !new.is_empty() {
            if let Some(morphology) = crate::korean::morphology()
                && let Ok(tokens) = crate::korean::analyzer(morphology, &[])(&new)
            {
                for (w, t) in new.into_iter().zip(tokens) {
                    let form = hanstat_analysis::korean::dictionary_form(&w, &t);
                    cache.insert(w, form);
                }
            } else {
                // Kiwi is absent (e.g. E-Ink build): resolve saved inflected forms
                // conservatively without poisoning the Kiwi cache if Kiwi loads later.
                let mut out: Vec<String> = words
                    .iter()
                    .filter_map(|w| cache.get(*w)?.clone())
                    .collect();
                for w in &words {
                    if !cache.contains_key(*w) {
                        out.extend(knowledge::korean_fallback_lemmas(w));
                    }
                }
                return out;
            }
        }
    } else if !new.is_empty()
        && let Some(an) = crate::japanese::analyzer()
    {
        for w in new {
            let form = hanstat_analysis::japanese::dictionary_form(&an, &w);
            cache.insert(w, form);
        }
    }
    words
        .into_iter()
        .filter_map(|w| cache.get(w)?.clone())
        .collect()
}

fn compute_segmentation_digest(seg_user: &PerLang<Vec<String>>, seg_known_zh: &[String]) -> String {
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
    let mut buf = Vec::new();
    for lang in Lang::ALL {
        let list = clean(&seg_user[lang]);
        buf.extend_from_slice(&(list.len() as u64).to_le_bytes());
        for w in list {
            buf.extend_from_slice(&(w.len() as u64).to_le_bytes());
            buf.extend_from_slice(w.as_bytes());
        }
    }
    let known = clean(seg_known_zh);
    buf.extend_from_slice(&(known.len() as u64).to_le_bytes());
    for w in known {
        buf.extend_from_slice(&(w.len() as u64).to_le_bytes());
        buf.extend_from_slice(w.as_bytes());
    }
    format!("{:016x}", hanstat_reading_core::xxh64::xxh64(&buf, 0))
}

#[uniffi::export]
impl VocabMatcher {
    #[uniffi::constructor]
    pub fn new(input: VocabSnapshotInput) -> Arc<Self> {
        let fold = input.match_script_variants;
        let fold_key = |w: &str, lang: Lang| -> String {
            let t = w.trim();
            if t.is_empty() {
                return String::new();
            }
            match lang {
                Lang::Zh if fold => fold_t2s(t),
                l if l.is_latin() => vocab::normalize_european_list_entry(l, t),
                _ => t.to_owned(),
            }
        };
        let make_set = |words: &[String], lang: Lang| -> FxHashSet<String> {
            words
                .iter()
                .map(|w| fold_key(w, lang))
                .filter(|k| !k.is_empty())
                .collect()
        };

        let mut per_lang_in: PerLang<LangVocabInput> = PerLang::default();
        for bucket in &input.per_lang {
            let lang = Lang::from_code(&bucket.lang).unwrap_or(Lang::Zh);
            let dst = &mut per_lang_in[lang];
            dst.lang = lang.tag().to_owned();
            dst.curriculum_levels
                .extend_from_slice(&bucket.curriculum_levels);
            dst.marked_known.extend(bucket.marked_known.iter().cloned());
            dst.marked_unknown
                .extend(bucket.marked_unknown.iter().cloned());
            dst.list_words.extend(bucket.list_words.iter().cloned());
            dst.names.extend(bucket.names.iter().cloned());
            dst.learned_reading
                .extend(bucket.learned_reading.iter().cloned());
            dst.taken_back.extend(bucket.taken_back.iter().cloned());
            dst.anki_new.extend(bucket.anki_new.iter().cloned());
            dst.anki_learning
                .extend(bucket.anki_learning.iter().cloned());
            dst.anki_young.extend(bucket.anki_young.iter().cloned());
            dst.anki_mature.extend(bucket.anki_mature.iter().cloned());
            dst.synced_anki_new
                .extend(bucket.synced_anki_new.iter().cloned());
            dst.synced_anki_learning
                .extend(bucket.synced_anki_learning.iter().cloned());
            dst.synced_anki_young
                .extend(bucket.synced_anki_young.iter().cloned());
            dst.synced_anki_mature
                .extend(bucket.synced_anki_mature.iter().cloned());
        }

        let unknown: PerLang<FxHashSet<String>> =
            PerLang::from_fn(|l| make_set(&per_lang_in[l].marked_unknown, l));
        let taken_back: PerLang<FxHashSet<String>> =
            PerLang::from_fn(|l| make_set(&per_lang_in[l].taken_back, l));
        let learned: PerLang<FxHashSet<String>> =
            PerLang::from_fn(|l| make_set(&per_lang_in[l].learned_reading, l));

        // Anki first, then listed words on top (desktop `known::Settings::apply`):
        // a word marked not known stays known only through Anki.
        let anki = anki_words(&per_lang_in);
        let mut tables = PerLang::from_fn(|l| Knowledge::new(l.is_zh() && fold));
        for lang in Lang::ALL {
            for (w, st) in &anki[lang] {
                tables[lang].add(w, *st);
            }
            let b = &per_lang_in[lang];
            for (list, st) in [
                (&b.synced_anki_new, Status::New),
                (&b.synced_anki_learning, Status::Learning),
                (&b.synced_anki_young, Status::Young),
                (&b.synced_anki_mature, Status::Mature),
            ] {
                for w in list {
                    let trimmed = w.trim();
                    if !trimmed.is_empty() {
                        tables[lang].add(trimmed, st);
                    }
                }
            }
        }

        type Entries = FxHashMap<String, (String, String, bool)>;
        let mut entries_map: PerLang<Entries> = PerLang::default();
        let mut listed: PerLang<Vec<String>> = PerLang::default();
        let add = |entries_map: &mut PerLang<Entries>,
                   listed: &mut PerLang<Vec<String>>,
                   lang: Lang,
                   word: &str,
                   source: &str,
                   marked: bool| {
            let trimmed = word.trim();
            let key = fold_key(trimmed, lang);
            if key.is_empty() || unknown[lang].contains(&key) {
                return;
            }
            listed[lang].push(key.clone());
            entries_map[lang]
                .entry(key)
                .and_modify(|e| {
                    if marked {
                        *e = (trimmed.to_owned(), source.to_owned(), true);
                    }
                })
                .or_insert_with(|| (trimmed.to_owned(), source.to_owned(), marked));
        };

        for lang in Lang::ALL {
            let bucket = &per_lang_in[lang];
            for w in &bucket.marked_known {
                add(&mut entries_map, &mut listed, lang, w, "Marked known", true);
            }
            for w in &bucket.learned_reading {
                if !taken_back[lang].contains(&fold_key(w, lang)) {
                    add(
                        &mut entries_map,
                        &mut listed,
                        lang,
                        w,
                        "Learned from reading",
                        false,
                    );
                }
            }
            for w in &bucket.list_words {
                add(
                    &mut entries_map,
                    &mut listed,
                    lang,
                    w,
                    "Imported list",
                    false,
                );
            }
            // User's own Anki cards keep their surface form (e.g. Traditional)
            // ahead of bundled curriculum lists, and stay known even if in `unknown`.
            for (w, st) in anki[lang].iter().filter(|(_, st)| st.is_known()) {
                entries_map[lang]
                    .entry(fold_key(w, lang))
                    .or_insert_with(|| (w.clone(), format!("Anki ({})", st.label()), false));
            }
            for (list, label) in [
                (&bucket.synced_anki_mature, "Anki (Mature, synced)"),
                (&bucket.synced_anki_young, "Anki (Young, synced)"),
            ] {
                for w in list {
                    let trimmed = w.trim();
                    if !trimmed.is_empty() {
                        entries_map[lang]
                            .entry(fold_key(trimmed, lang))
                            .or_insert_with(|| (trimmed.to_owned(), label.to_owned(), false));
                    }
                }
            }
        }

        // Chinese multi-curriculum levels.
        for (curriculum, levels) in [
            (Curriculum::Hsk2025, &input.hsk2025_levels),
            (Curriculum::Hsk2021, &input.hsk2021_levels),
            (Curriculum::Hsk2, &input.hsk2_levels),
            (Curriculum::Tocfl, &input.tocfl_levels),
        ] {
            for &lvl in levels {
                let label = vocab::level_label(curriculum, lvl);
                for w in vocab::curriculum_words(curriculum, lvl) {
                    add(&mut entries_map, &mut listed, Lang::Zh, w, &label, false);
                }
            }
        }
        // Per-language single curricula (Korean, JLPT, CEFR EN/DE/FR/ES).
        for (lang, curriculum) in [
            (Lang::Ko, Curriculum::Korean),
            (Lang::Ja, Curriculum::Jlpt),
            (Lang::En, Curriculum::CefrEn),
            (Lang::De, Curriculum::CefrDe),
            (Lang::Fr, Curriculum::CefrFr),
            (Lang::Es, Curriculum::CefrEs),
            (Lang::Id, Curriculum::CefrId),
        ] {
            for &lvl in &per_lang_in[lang].curriculum_levels {
                let label = vocab::level_label(curriculum, lvl);
                for w in vocab::curriculum_words(curriculum, lvl) {
                    add(&mut entries_map, &mut listed, lang, w, &label, false);
                }
            }
        }

        // Marks and lists hold the word as it was saved, which can be a form
        // of it (뽀뽀했다). Its dictionary form is known too.
        if input.match_word_forms {
            for lang in [Lang::Ko, Lang::Ja] {
                let bucket = &per_lang_in[lang];
                let saved = bucket.marked_known.iter().chain(&bucket.list_words);
                listed[lang].extend(
                    dictionary_forms(lang, saved.map(|w| w.trim()))
                        .into_iter()
                        .filter(|w| !unknown[lang].contains(w)),
                );
            }
        }

        for lang in Lang::ALL {
            tables[lang].add_listed(listed[lang].iter().map(String::as_str));
        }

        let entries: PerLang<Vec<(String, String, bool)>> = PerLang::from_fn(|l| {
            let mut v: Vec<(String, String, bool)> =
                std::mem::take(&mut entries_map[l]).into_values().collect();
            v.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            v
        });
        let names = PerLang::from_fn(|l| {
            Names::new(
                per_lang_in[l].names.iter().map(String::as_str),
                l.is_zh() && fold,
            )
        });
        let seg_user = PerLang::from_fn(|l| per_lang_in[l].names.clone());
        let seg_known_zh = per_lang_in[Lang::Zh].list_words.clone();
        let seg_digest = compute_segmentation_digest(&seg_user, &seg_known_zh);

        Arc::new(Self {
            learned,
            taken_back,
            match_script_variants: fold,
            match_word_forms: input.match_word_forms,
            tables,
            names,
            entries,
            seg_user,
            seg_known_zh,
            zh_cutter: std::sync::Mutex::new(None),
            seg_digest,
            skip_hapax: input.skip_hapax,
        })
    }

    /// What segmentation depends on besides the book and the models: per-language
    /// forced names and Chinese imported word lists, as a short hex digest for
    /// cache keys. Changing any of them changes the counts.
    pub fn segmentation_digest(&self) -> String {
        self.seg_digest.clone()
    }

    pub fn known_word_count(&self, lang: String) -> u32 {
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        self.entries[l].len() as u32
    }

    pub fn export_known_words(&self, lang: String, as_csv: bool) -> String {
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        let words: Vec<String> = self.entries[l].iter().map(|(w, _, _)| w.clone()).collect();
        if words.is_empty() {
            return String::new();
        }
        if as_csv {
            vocab::format_word_list_csv(&words)
        } else {
            vocab::format_word_list_txt(&words)
        }
    }

    pub fn search_known_words(
        &self,
        query: String,
        lang: String,
        marked_only: bool,
        limit: u32,
    ) -> Vec<KnownWordEntry> {
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        let trimmed = query.trim();
        let lower_q = trimmed.to_lowercase();
        let folded_query = if l.is_zh() && self.match_script_variants && !trimmed.is_empty() {
            Some(fold_t2s(trimmed))
        } else {
            None
        };
        let list = &self.entries[l];
        let cap = (limit as usize).min(500);
        list.iter()
            .filter(|(word, source, marked)| {
                if marked_only && !*marked {
                    return false;
                }
                if trimmed.is_empty() {
                    return true;
                }
                if word.contains(trimmed)
                    || word.to_lowercase().contains(&lower_q)
                    || source.to_lowercase().contains(&lower_q)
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

    pub fn word_status(&self, word: String, lang: String) -> WordKnowledgeStatus {
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        self.status_in_text(word.trim(), l)
    }

    pub fn is_known(&self, word: String, lang: String) -> bool {
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        self.status_in_text(word.trim(), l).is_known()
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
        for (_, end, _) in reader_words::segment_chinese_run_jieba(
            &run,
            &self.tables[Lang::Zh],
            &self.names[Lang::Zh],
        ) {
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
        let names = hanstat_analysis::analyze::normalize_words(&self.seg_user[Lang::Ko]);
        let analyze = crate::korean::analyzer(morphology, &names);
        let tokens = analyze(&[para.to_owned()]).ok()?.into_iter().next()?;
        let u16_of = |b: usize| para[..b].encode_utf16().count() as u32 + base_u;
        tokens.iter().enumerate().find_map(|(i, t)| {
            let start = u16_of(t.bytes.start);
            let word = (offset >= start && offset < u16_of(t.bytes.end))
                .then(|| t.lemma())
                .flatten()?;
            // With its endings, as it is highlighted.
            let end = u16_of(hanstat_analysis::korean::inflected_end(&tokens, i));
            Some(crate::cut::BookWord { start, end, word })
        })
    }

    /// Compute sorted UTF-16 vocabulary highlight spans for a chapter's raw text.
    /// `mode`: `1` = Unknown words only, `2` = Anki status (all words colored by status).
    pub fn highlight_chapter(&self, text: String, lang: String, mode: u8) -> Vec<HighlightSpan> {
        if mode == 0 || text.is_empty() {
            return Vec::new();
        }
        let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
        let mut out = Vec::new();
        match l {
            Lang::Ko => {
                let kiwi = crate::korean::morphology()
                    .and_then(|m| self.highlight_korean_kiwi(&text, mode, m).ok());
                match kiwi {
                    Some(spans) => out = spans,
                    None => self.highlight_korean(&text, mode, &mut out),
                }
            }
            Lang::Zh => self.highlight_chinese(&text, mode, &mut out),
            Lang::Ja => self.highlight_japanese(&text, mode, &mut out),
            l if l.is_latin() => self.highlight_european(l, &text, mode, &mut out),
            _ => {}
        }
        out
    }
}

impl VocabMatcher {
    /// Whether `c` is in a known word, as the desktop's `Knowledge::char`.
    pub(crate) fn char_known(&self, c: char, lang: Lang) -> bool {
        self.table(lang).char(c).is_known()
    }

    pub(crate) fn matches_script_variants(&self) -> bool {
        self.match_script_variants
    }

    pub(crate) fn names(&self, lang: Lang) -> &Names {
        &self.names[lang]
    }

    pub(crate) fn user_names(&self, lang: Lang) -> &[String] {
        &self.seg_user[lang]
    }

    /// The user's names and `book`'s (a profile's `names`, Kiwi's proper
    /// nouns), for leaving names out of a book's counts by the shared rule
    /// ([`Names::marks`]), as the desktop's `BookCoverage`.
    pub(crate) fn book_names<'a>(
        &self,
        book: impl IntoIterator<Item = &'a str>,
        lang: Lang,
    ) -> Names {
        let user = &self.seg_user[lang];
        let book = book.into_iter().map(str::to_owned);
        Names::new(
            user.iter().cloned().chain(book),
            lang.is_zh() && self.match_script_variants,
        )
    }

    fn norm_key(&self, word: &str, lang: Lang) -> String {
        let t = word.trim();
        match lang {
            Lang::Zh if self.match_script_variants => fold_t2s(t),
            l if l.is_latin() => vocab::normalize_european_list_entry(l, t),
            _ => t.to_owned(),
        }
    }

    pub(crate) fn table(&self, lang: Lang) -> &Knowledge {
        &self.tables[lang]
    }

    pub(crate) fn chinese_cutter_for_text(
        &self,
        _text: &str,
    ) -> Option<reader_words::ChineseCutter> {
        reader_words::ChineseCutter::new(
            SegmenterKind::Jieba,
            &self.seg_user[Lang::Zh],
            &self.seg_known_zh,
            None,
            &[],
            hanstat_reading_core::script::Variant::Unknown,
        )
        .ok()
    }

    /// A word's status, as the desktop's `Knowledge::word`. Names are not
    /// known words: callers leave them out ([`Self::book_names`]).
    pub(crate) fn status_of(&self, word: &str, lang: Lang) -> WordKnowledgeStatus {
        if word.is_empty() {
            return WordKnowledgeStatus::Unknown;
        }
        let status = self.table(lang).word(word);
        if status == Status::NotInAnki && lang.is_latin() {
            let norm = vocab::normalize_european_list_entry(lang, word);
            if !norm.is_empty() && norm != word {
                return self.table(lang).word(&norm).into();
            }
        }
        status.into()
    }

    /// [`Self::status_of`] for a word taken from running text: a Korean
    /// word Kiwi did not cut (no model loaded) is matched with particles,
    /// plural `-들`, copula, and (when `match_word_forms` is on) deinflection.
    pub(crate) fn status_in_text(&self, word: &str, lang: Lang) -> WordKnowledgeStatus {
        if lang.is_ko() && !word.is_empty() && crate::korean::morphology().is_none() {
            return self.tables[Lang::Ko]
                .word_form_matching(word, self.match_word_forms)
                .into();
        }
        self.status_of(word, lang)
    }

    /// Status lookup for book analysis / shelf summaries: uses fallback form
    /// matching (`word_form_matching`) ONLY when a Korean book was analyzed with
    /// `KoreanFallback` (never for Kiwi-lemmatized analyses, whether local or synced).
    pub(crate) fn status_for_analysis(
        &self,
        word: &str,
        lang: Lang,
        korean_fallback: bool,
    ) -> WordKnowledgeStatus {
        if lang.is_ko() && korean_fallback && !word.is_empty() {
            return self.tables[Lang::Ko]
                .word_form_matching(word, self.match_word_forms)
                .into();
        }
        self.status_of(word, lang)
    }

    fn highlight_chinese(&self, text: &str, mode: u8, out: &mut Vec<HighlightSpan>) {
        use hanstat_analysis::segment::SegmenterKind;
        use hanstat_reading_core::script::{TABLES, Variant, classify};

        let kind = crate::analysis::current_kind();
        let mut marks_opt: Option<Vec<reader_words::HighlightMark>> = None;
        if kind == SegmenterKind::Ltp {
            let (mut tr, mut si) = (0u64, 0u64);
            for c in text.chars() {
                tr += TABLES.trad_only.contains(&c) as u64;
                si += TABLES.simp_only.contains(&c) as u64;
            }
            let variant = match classify(tr, si) {
                Variant::Unknown if tr > si => Variant::Traditional,
                Variant::Unknown if si > tr => Variant::Simplified,
                v => v,
            };
            let mut guard = self.zh_cutter.lock().unwrap_or_else(|e| e.into_inner());
            let need_build = !matches!(&*guard, Some((v, _)) if *v == variant);
            if need_build {
                static SHARED_LTP_CUTTER: std::sync::Mutex<
                    Option<(
                        String,
                        hanstat_reading_core::script::Variant,
                        Arc<reader_words::ChineseCutter>,
                    )>,
                > = std::sync::Mutex::new(None);
                let reused = {
                    let g = SHARED_LTP_CUTTER.lock().unwrap_or_else(|e| e.into_inner());
                    match g.as_ref() {
                        Some((d, v, c)) if *d == self.seg_digest && *v == variant => {
                            Some(c.clone())
                        }
                        _ => None,
                    }
                };
                if let Some(cutter) = reused {
                    *guard = Some((variant, cutter));
                } else if let Ok(cutter) = reader_words::ChineseCutter::new(
                    SegmenterKind::Ltp,
                    &self.seg_user[Lang::Zh],
                    &self.seg_known_zh,
                    None,
                    &[],
                    variant,
                ) {
                    let arc = Arc::new(cutter);
                    *SHARED_LTP_CUTTER.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((self.seg_digest.clone(), variant, arc.clone()));
                    *guard = Some((variant, arc));
                }
            }
            if let Some((_, cutter)) = guard.as_ref() {
                marks_opt = Some(cutter.highlight(
                    text,
                    &self.tables[Lang::Zh],
                    &self.names[Lang::Zh],
                    |st| highlight_code(mode, st.into()).is_some(),
                ));
            }
        }
        let marks = marks_opt.unwrap_or_else(|| {
            reader_words::highlight_chinese_jieba(
                text,
                &self.tables[Lang::Zh],
                &self.names[Lang::Zh],
                |st| highlight_code(mode, st.into()).is_some(),
            )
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
        let names = hanstat_analysis::analyze::normalize_words(&self.seg_user[Lang::Ko]);
        let analyze = crate::korean::analyzer(morphology, &names);
        let tokens = analyze(&paragraphs)?;
        let mut marks = Vec::new();
        for (base, para_tokens) in starts.into_iter().zip(tokens) {
            reader_words::highlight_korean_morphemes(
                text,
                base,
                &para_tokens,
                &self.tables[Lang::Ko],
                &self.names[Lang::Ko],
                self.match_word_forms,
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
        let marks = reader_words::highlight_korean_fallback(
            text,
            &self.tables[Lang::Ko],
            &self.names[Lang::Ko],
            false,
            self.match_word_forms,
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

    fn highlight_japanese(&self, text: &str, mode: u8, out: &mut Vec<HighlightSpan>) {
        let Some(an) = crate::japanese::analyzer_with_names(&self.seg_user[Lang::Ja])
            .or_else(crate::japanese::analyzer)
        else {
            return;
        };
        let Ok(tokens) = an.tokens(text) else {
            return;
        };
        let units = hanstat_analysis::japanese::mode_b_units(&tokens);
        let marks = reader_words::highlight_japanese_units(
            &units,
            &self.tables[Lang::Ja],
            &self.names[Lang::Ja],
            self.match_word_forms,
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

    fn highlight_european(&self, lang: Lang, text: &str, mode: u8, out: &mut Vec<HighlightSpan>) {
        let marks = reader_words::highlight_european(
            lang,
            text,
            &self.tables[lang],
            &self.names[lang],
            self.match_word_forms,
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
                WordKnowledgeStatus::KnownListed => None,
                WordKnowledgeStatus::AnkiYoung => Some(3),
                WordKnowledgeStatus::AnkiMature => Some(4),
            }
        }
        _ => None,
    }
}

/// A note of a deck, for [`sort_anki_sources`].
#[derive(Clone, Debug, uniffi::Record)]
pub struct AnkiSampleNote {
    pub deck: String,
    pub note_type: String,
    /// The fields counted as words.
    pub word: String,
    /// All fields.
    pub fields: String,
}

/// The decks and note types of one language, by name.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiLangSource {
    pub lang: String,
    pub decks: Vec<String>,
    pub note_types: Vec<String>,
}

/// Divide one choice of decks and note types for all languages among them
/// (`hanstat_dict::anki_sources`, as the desktop does).
#[uniffi::export]
pub fn sort_anki_sources(
    notes: Vec<AnkiSampleNote>,
    chosen_decks: Vec<String>,
    any_note_type: bool,
) -> Vec<AnkiLangSource> {
    use hanstat_dict::anki_sources::{Note, sort};
    let notes: Vec<Note> = notes
        .into_iter()
        .map(|n| Note {
            deck: n.deck,
            note_type: n.note_type,
            word: n.word,
            fields: n.fields,
        })
        .collect();
    sort(&notes, &chosen_decks, any_note_type)
        .iter()
        .filter(|(_, s)| !s.decks.is_empty())
        .map(|(l, s)| AnkiLangSource {
            lang: l.tag().to_owned(),
            decks: s.decks.clone(),
            note_types: s.note_types.clone(),
        })
        .collect()
}

/// Anki's words by status per language, from the notes' raw field texts.
pub(crate) type AnkiWords = PerLang<Vec<(String, Status)>>;

/// The last [`anki_words`] result and what it was made from: the matcher is
/// rebuilt on every mark, the Anki notes change only on a sync.
static ANKI_WORDS: std::sync::Mutex<Option<(u64, Arc<AnkiWords>)>> = std::sync::Mutex::new(None);

/// The words AnkiDroid's notes hold, by the desktop's rules
/// (`anki::Collection::knowledge`): each field cleaned of HTML, cloze,
/// sounds and readings ([`knowledge::clean_field`]); Chinese runs taken as
/// words and segmented with the user's names; Korean cut by Kiwi (or Hangul
/// runs); Japanese extracted via Sudachi `field_keys` (or counted-char runs);
/// English/German/French/Spanish via `european::anki_field_keys`. A note gives
/// words only to the language it was chosen for.
pub(crate) fn anki_words(per_lang: &PerLang<LangVocabInput>) -> Arc<AnkiWords> {
    let lists = |lang: Lang| {
        let b = &per_lang[lang];
        [
            (&b.anki_new, Status::New),
            (&b.anki_learning, Status::Learning),
            (&b.anki_young, Status::Young),
            (&b.anki_mature, Status::Mature),
        ]
    };
    let kind = crate::analysis::current_kind();
    let kiwi = crate::korean::morphology();
    let sudachi = crate::japanese::analyzer_with_names(&per_lang[Lang::Ja].names)
        .or_else(crate::japanese::analyzer);
    let key = {
        use std::hash::Hasher;
        let mut h = rustc_hash::FxHasher::default();
        let mut put = |s: &str| {
            h.write_u64(s.len() as u64);
            h.write(s.as_bytes());
        };
        for lang in Lang::ALL {
            for (list, _) in lists(lang) {
                put("|");
                list.iter().for_each(|w| put(w));
            }
            put("|");
            per_lang[lang].names.iter().for_each(|w| put(w));
        }
        put(kind.label());
        put(if kiwi.is_some() { "kiwi" } else { "-" });
        put(if sudachi.is_some() { "sudachi" } else { "-" });
        h.finish()
    };
    let mut cache = ANKI_WORDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, words)) = cache.as_ref()
        && *k == key
    {
        return words.clone();
    }

    let mut norm = hanstat_reading_core::chars::NormStats::default();
    let mut out: AnkiWords = PerLang::default();
    let mut zh_cut: Vec<(String, Status)> = Vec::new();
    let mut ko_cut: Vec<(String, Status)> = Vec::new();
    let mut ja_fields: Vec<(String, Status)> = Vec::new();
    for lang in Lang::ALL {
        for (list, status) in lists(lang) {
            for raw in list {
                let text = knowledge::clean_field(raw, &mut norm);
                match lang {
                    Lang::Zh => {
                        if let Some(parts) = knowledge::chinese_field(&text) {
                            out[lang].extend(parts.words.iter().map(|w| (w.to_string(), status)));
                            zh_cut.extend(parts.segment.iter().map(|w| (w.to_string(), status)));
                        }
                    }
                    Lang::Ko => {
                        if text.chars().any(is_hangul_syllable) {
                            ko_cut.push((text, status));
                        }
                    }
                    Lang::Ja => {
                        if text
                            .chars()
                            .any(hanstat_analysis::japanese::is_counted_char)
                        {
                            ja_fields.push((text, status));
                        }
                    }
                    l if l.is_latin() => {
                        let (keys, _) = hanstat_analysis::european::anki_field_keys(l, &text);
                        out[l].extend(keys.into_iter().map(|k| (k, status)));
                    }
                    _ => {}
                }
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
        let forced: Vec<String> = per_lang[Lang::Zh]
            .names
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
                    out[Lang::Zh].extend(toks.into_iter().map(|w| (w.to_owned(), *st)));
                }
            }
            Err(_) => out[Lang::Zh].extend(zh_cut),
        }
    }

    if !ko_cut.is_empty() {
        let lemmas = kiwi.and_then(|m| {
            let analyze = crate::korean::analyzer(m, &per_lang[Lang::Ko].names);
            let texts: Vec<String> = ko_cut.iter().map(|(t, _)| t.clone()).collect();
            analyze(&texts).ok()
        });
        match lemmas {
            Some(per_text) => {
                for (tokens, (_, st)) in per_text.into_iter().zip(&ko_cut) {
                    out[Lang::Ko].extend(
                        tokens
                            .into_iter()
                            .filter_map(|t| t.lemma())
                            .map(|w| (w, *st)),
                    );
                }
            }
            None => {
                for (text, st) in &ko_cut {
                    for w in text
                        .split(|c: char| !is_hangul_syllable(c))
                        .filter(|w| !w.is_empty())
                    {
                        out[Lang::Ko].push((w.to_owned(), *st));
                        for lemma in knowledge::korean_fallback_lemmas(w) {
                            out[Lang::Ko].push((lemma, *st));
                        }
                    }
                }
            }
        }
    }

    if !ja_fields.is_empty() {
        if let Some(an) = sudachi {
            for (text, st) in &ja_fields {
                if let Ok(keys) = hanstat_analysis::japanese::field_keys(&an, text) {
                    out[Lang::Ja].extend(keys.into_iter().map(|k| (k, *st)));
                }
            }
        } else {
            for (text, st) in &ja_fields {
                let runs = text
                    .split(|c: char| !hanstat_analysis::japanese::is_counted_char(c))
                    .filter(|w| !w.is_empty());
                out[Lang::Ja].extend(runs.map(|w| (w.to_owned(), *st)));
            }
        }
    }

    let words = Arc::new(out);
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
    lang: Lang,
    sections: Vec<SectionAnalysis>,
    /// The book's text. Of a synced analysis it is read when first needed, so
    /// that the analysis opens at once.
    parsed: std::sync::OnceLock<Option<hanstat_reading_core::extract::Book>>,
    source: Option<(
        std::path::PathBuf,
        hanstat_reading_core::extract::EncodingChoice,
    )>,
    auto_names: Vec<String>,
    notes: Vec<String>,
    /// The segmenter a Chinese book was cut with.
    segmenter: SegmenterKind,
    /// Canonical analyzer that produced this session.
    analyzer: hanstat_reading_core::analysis_quality::AnalyzerKind,
    /// Platform that produced this session when loaded from synced analysis (`None` if local).
    synced_from: Option<String>,
}

impl BookAnalysisSession {
    fn parsed(&self) -> Option<&hanstat_reading_core::extract::Book> {
        use hanstat_reading_core::extract;
        let load = || {
            let (path, encoding) = self.source.as_ref()?;
            let choice = extract::LanguageChoice::from_lang(self.lang);
            let book = extract::load_for_language(path, *encoding, choice).ok()?;
            // Counted from another extraction of the file, the sections would be mixed up.
            self.sections
                .iter()
                .filter_map(|s| s.extract_index)
                .all(|i| i < book.sections.len())
                .then_some(book)
        };
        self.parsed.get_or_init(load).as_ref()
    }

    /// The study list `words` of the whole book, as the reading path takes it.
    pub(crate) fn path_study_tsv(
        &self,
        matcher: &VocabMatcher,
        words: &[(String, u32)],
        library: &crate::library::WordCounts,
        dictionaries: &crate::dict::DictionaryEngine,
    ) -> String {
        let sections: Vec<&SectionAnalysis> = self.sections.iter().collect();
        self.study_tsv(matcher, &sections, words, library, dictionaries)
    }

    fn study_tsv(
        &self,
        matcher: &VocabMatcher,
        sections: &[&SectionAnalysis],
        words: &[(String, u32)],
        library: &crate::library::WordCounts,
        dictionaries: &crate::dict::DictionaryEngine,
    ) -> String {
        let paragraphs = self.first_paragraphs(matcher, sections, words);
        dictionaries.with_engine(|dicts| {
            hanstat_dict::study_list::tsv(self.lang, words, &library.0, dicts, &paragraphs)
        })
    }

    /// The paragraph each of `words` first appears in, in `sections`.
    fn first_paragraphs(
        &self,
        matcher: &VocabMatcher,
        sections: &[&SectionAnalysis],
        words: &[(String, u32)],
    ) -> HashMap<String, &str> {
        use hanstat_analysis::study_list::{Words, first_paragraphs};
        let Some(book) = self.parsed() else {
            return HashMap::new();
        };
        let user = matcher.user_names(self.lang);
        let (cutter, analyzer);
        let korean = crate::korean::morphology()
            .map(|m| crate::korean::analyzer(m, &hanstat_analysis::analyze::normalize_words(user)));
        let korean = |paragraphs: &[String]| korean.as_ref()?(paragraphs).ok();
        let cut = match self.lang {
            Lang::Zh => {
                let mut counts: FxHashMap<String, u32> = FxHashMap::default();
                for (w, &n) in self.sections.iter().flat_map(|s| &s.words) {
                    *counts.entry(w.clone()).or_default() += n;
                }
                let counts: Vec<(String, u32)> = counts.into_iter().collect();
                let (tr, si) = hanstat_analysis::analyze::detect_variant(book);
                cutter = reader_words::ChineseCutter::new(
                    self.segmenter,
                    user,
                    &matcher.seg_known_zh,
                    Some(&counts),
                    &self.auto_names,
                    hanstat_reading_core::script::classify(tr, si),
                );
                match &cutter {
                    Ok(cutter) => Words::Chinese(cutter),
                    Err(_) => Words::AsWritten,
                }
            }
            Lang::Ko => Words::Korean(&korean),
            Lang::Ja => {
                analyzer =
                    crate::japanese::analyzer_with_names(user).or_else(crate::japanese::analyzer);
                Words::Japanese(analyzer.as_deref())
            }
            lang => Words::European(
                lang,
                hanstat_analysis::european::forced_names(lang, user, &self.auto_names),
            ),
        };
        let sections: Vec<_> = sections
            .iter()
            .filter_map(|s| Some((s.extract_index?, &s.words)))
            .collect();
        let words: Vec<&str> = words.iter().map(|(w, _)| w.as_str()).collect();
        first_paragraphs(book, &sections, &words, &cut)
    }

    /// The names this analysis found itself: the forced ones and, for
    /// Korean/Japanese, proper nouns.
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
        lang_override: Option<String>,
    ) -> Arc<Self> {
        Self::build_with_options(book, matcher, lang_override, None)
    }

    #[uniffi::constructor]
    pub fn build_with_options(
        book: Arc<ReaderBook>,
        matcher: Arc<VocabMatcher>,
        lang_override: Option<String>,
        segmenter_override: Option<String>,
    ) -> Arc<Self> {
        let info = book.info();
        let lang = lang_override
            .as_deref()
            .and_then(Lang::from_code)
            .unwrap_or_else(|| Lang::from_code(&info.lang).unwrap_or(Lang::Zh));
        let full = crate::analysis::book_sections_full_with_segmenter(
            &book,
            lang,
            &matcher,
            segmenter_override.as_deref(),
        );
        Arc::new(Self {
            lang,
            sections: full.sections,
            parsed: full.parsed.into(),
            source: None,
            auto_names: full.auto_names,
            notes: full.notes,
            segmenter: crate::analysis::resolve_segmenter_kind(segmenter_override.as_deref()),
            analyzer: full.analyzer,
            synced_from: None,
        })
    }

    /// Build a BookAnalysisSession directly from a synced portable `.zst` analysis blob
    /// (instant open with 0 local segmentation, preserving full per-section counts,
    /// Korean Kiwi grammar, and proper-name suggestions on E-Ink / model-free devices).
    #[uniffi::constructor]
    pub fn from_synced(
        synced_path: String,
        book: Option<Arc<ReaderBook>>,
    ) -> Result<Arc<Self>, crate::ReaderError> {
        let decoded =
            hanstat_sync::analysis::read_synced_analysis(std::path::Path::new(&synced_path))
                .ok_or_else(|| crate::ReaderError::Open {
                    detail: "Synced book analysis could not be read.".to_owned(),
                })?;
        let lang = Lang::from_code(&decoded.meta.lang).unwrap_or(Lang::Zh);
        let analyzer = decoded.meta.analyzer_kind();
        let spine_opt: Option<&[String]> = book.as_deref().map(|b| b.epub_ref().spine.as_slice());
        let same_count = spine_opt.is_some_and(|sp| sp.len() == decoded.sections.len());
        let unpack_pairs = |pairs: &[u32]| -> FxHashMap<String, u32> {
            let mut m = FxHashMap::default();
            for &[idx, n] in pairs.as_chunks::<2>().0 {
                if let Some(s) = decoded.strings.get(idx as usize)
                    && n > 0
                {
                    *m.entry(s.clone()).or_default() += n;
                }
            }
            m
        };
        let sections: Vec<SectionAnalysis> = decoded
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let spine = if let Some(sp) = spine_opt {
                    s.href
                        .as_deref()
                        .and_then(|h| sp.iter().position(|p| p.eq_ignore_ascii_case(h)))
                        .or_else(|| (s.href.is_none() && same_count).then_some(i))
                        .map_or(10_000 + s.index, |n| n as u32)
                } else {
                    s.index
                };
                let chars: FxHashMap<char, u32> =
                    s.chars.chars().zip(s.char_counts.iter().copied()).collect();
                let words = unpack_pairs(&s.words);
                let grammar = unpack_pairs(&s.grammar);
                let proper_names = unpack_pairs(&s.proper_names);
                let unglued = unpack_pairs(&s.unglued);
                let total_words: u32 = words.values().copied().sum();
                let title = if s.label.trim().is_empty() {
                    format!("Chapter {}", i + 1)
                } else {
                    s.label.trim().to_owned()
                };
                SectionAnalysis {
                    spine,
                    title,
                    chars,
                    words,
                    total_chars: s.total_chars,
                    total_words,
                    grammar,
                    extract_index: Some(s.index as usize),
                    han_total: s.han_total,
                    unglued,
                    proper_names,
                }
            })
            .collect();
        let segmenter = match analyzer {
            hanstat_reading_core::analysis_quality::AnalyzerKind::Ltp
            | hanstat_reading_core::analysis_quality::AnalyzerKind::LtpLlm => SegmenterKind::Ltp,
            _ => SegmenterKind::Jieba,
        };
        let synced_from = if decoded.meta.source_platform.trim().is_empty() {
            Some("another device".to_owned())
        } else {
            Some(decoded.meta.source_platform)
        };
        Ok(Arc::new(Self {
            lang,
            sections,
            parsed: std::sync::OnceLock::new(),
            source: book.map(|b| (b.source.0.clone(), b.source.1)),
            auto_names: decoded.auto_names,
            notes: decoded.notes,
            segmenter,
            analyzer,
            synced_from,
        }))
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
        let parsed = self.parsed()?;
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
        let learned = &matcher.learned[self.lang];
        let taken_back = &matcher.taken_back[self.lang];
        let ko_fallback =
            self.analyzer == hanstat_reading_core::analysis_quality::AnalyzerKind::KoreanFallback;
        let mut rows: Vec<ReadingWordRow> = words
            .into_iter()
            .filter_map(|(w, count)| {
                let key = matcher.norm_key(w, self.lang);
                learned.contains(&key).then(|| ReadingWordRow {
                    word: w.to_owned(),
                    count,
                    taken_back: taken_back.contains(&key),
                    status: matcher.status_for_analysis(w, self.lang, ko_fallback),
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
        if !self.lang.is_zh() {
            let saved: FxHashSet<&str> = matcher.seg_user[self.lang]
                .iter()
                .map(String::as_str)
                .collect();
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
        let Some(parsed) = self.parsed() else {
            return Vec::new();
        };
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
            matcher.seg_user[Lang::Zh].iter().cloned().collect();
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
                    level: if self.lang.is_ko() {
                        hanstat_analysis::korean::grammar_level(form, tag)
                    } else {
                        None
                    },
                }
            })
            .collect();
        grammar_rows.sort_unstable_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.form.cmp(&b.form))
                .then_with(|| a.tag.cmp(&b.tag))
        });

        let chars = fold_char_counts(chars, self.lang.is_zh() && matcher.match_script_variants);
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
        let mut all_counted_desc: Vec<u32> = Vec::new();
        let mut anki_breakdown = AnkiBreakdown::default();
        let mut word_length_counts = vec![0u32; 5];
        let mut word_length_tokens = vec![0u32; 5];
        // Names are left out of the coverage, as on the desktop Overview:
        // the user's, the analysis's own and Kiwi's proper nouns.
        let names = matcher.book_names(self.book_names(), self.lang);
        let (mut name_tokens, mut name_unique) = (0u32, 0u32);

        let ko_fallback =
            self.analyzer == hanstat_reading_core::analysis_quality::AnalyzerKind::KoreanFallback;
        for (w, count) in word_vec {
            let bucket = self.lang.word_length_group(&w);
            word_length_counts[bucket] += 1;
            word_length_tokens[bucket] = word_length_tokens[bucket].saturating_add(count);
            let status = matcher.status_for_analysis(&w, self.lang, ko_fallback);
            let name = !status.is_known() && names.marks(&w);
            if name {
                name_tokens = name_tokens.saturating_add(count);
                name_unique += 1;
            }
            let counted = (!matcher.skip_hapax || count > 1) && !name;
            if counted {
                all_counted_desc.push(count);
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
                let badges = word_level_badges_for_lang(w.clone(), self.lang.tag().to_owned());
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
        let coverage_milestones = compute_coverage_milestones(
            eff_total_words,
            known_word_occurrences,
            &unknown_counts,
            &all_counted_desc,
        );

        let char_rows = char_vec
            .into_iter()
            .take(limit)
            .map(|(c, count)| AnalyzedCharRow {
                character: c.to_string(),
                count,
            })
            .collect();

        BookAnalysisReport {
            lang: self.lang.tag().to_owned(),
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
            word_length_tokens,
            analyzer_label: self.analyzer.label().to_owned(),
            is_fallback: self.analyzer.is_fallback(),
            synced_from: self.synced_from.clone(),
        }
    }

    /// The unknown words of the included sections, most frequent first, as the
    /// desktop's study list TSV ([`hanstat_dict::study_list::tsv`]): `library`
    /// has the counts of the Library's books in this language. Cuts the book
    /// again to find each word's first paragraph: call off the main thread.
    pub fn study_list_tsv(
        &self,
        matcher: Arc<VocabMatcher>,
        excluded_spines: Vec<u32>,
        library: Arc<crate::library::WordCounts>,
        dictionaries: Arc<crate::dict::DictionaryEngine>,
    ) -> String {
        let excluded: FxHashSet<u32> = excluded_spines.into_iter().collect();
        let included: Vec<&SectionAnalysis> = self
            .sections
            .iter()
            .filter(|s| !excluded.contains(&s.spine))
            .collect();
        let mut words: FxHashMap<String, u32> = FxHashMap::default();
        for sec in &included {
            for (w, &n) in &sec.words {
                *words.entry(w.clone()).or_default() += n;
            }
        }
        let names = matcher.book_names(self.book_names(), self.lang);
        let ko_fallback =
            self.analyzer == hanstat_reading_core::analysis_quality::AnalyzerKind::KoreanFallback;
        let mut unknown: Vec<(String, u32)> = words
            .into_iter()
            .filter(|(w, _)| {
                !matcher
                    .status_for_analysis(w, self.lang, ko_fallback)
                    .is_known()
                    && !names.marks(w)
            })
            .collect();
        unknown.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.study_tsv(&matcher, &included, &unknown, &library, &dictionaries)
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
            "language": rep.lang,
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
        let chars = fold_char_counts(chars, self.lang.is_zh() && matcher.match_script_variants);
        let mut vec: Vec<(char, u32)> = chars.into_iter().collect();
        vec.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        vec.into_iter().map(|(c, _)| c).collect()
    }
}

fn compute_coverage_milestones(
    total_words: u32,
    known_occ: u32,
    unknown_counts_desc: &[u32],
    all_counts_desc: &[u32],
) -> Vec<CoverageMilestone> {
    const TARGETS: [u32; 5] = [80, 90, 95, 98, 99];
    if total_words == 0 {
        return TARGETS
            .into_iter()
            .map(|t| CoverageMilestone {
                target_percent: t,
                words_needed: 0,
                already_reached: true,
                total_book_words: 0,
            })
            .collect();
    }
    let total_f = f64::from(total_words);
    TARGETS
        .into_iter()
        .map(|target| {
            let goal = ((f64::from(target) / 100.0) * total_f).ceil() as u64;
            let mut total_acc = 0u64;
            let mut total_book_words = 0u32;
            for &c in all_counts_desc {
                total_acc += u64::from(c);
                total_book_words += 1;
                if total_acc >= goal {
                    break;
                }
            }
            let mut acc = u64::from(known_occ);
            if acc >= goal {
                return CoverageMilestone {
                    target_percent: target,
                    words_needed: 0,
                    already_reached: true,
                    total_book_words,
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
                total_book_words,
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
    lang: Lang,
    matcher: &VocabMatcher,
) -> SectionAnalysis {
    let mut chars: FxHashMap<char, u32> = FxHashMap::default();
    let mut words: FxHashMap<String, u32> = FxHashMap::default();
    let mut total_chars = 0u32;
    let mut total_words = 0u32;

    match lang {
        Lang::Ko => {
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
        }
        Lang::Zh => {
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
                for (_, _, token) in reader_words::segment_chinese_run_jieba(
                    run,
                    &matcher.tables[Lang::Zh],
                    &matcher.names[Lang::Zh],
                ) {
                    *words.entry(token.to_owned()).or_default() += 1;
                    total_words += 1;
                }
            }
        }
        Lang::Ja => {
            let mut iter = text.char_indices().peekable();
            while let Some(&(start_b, ch)) = iter.peek() {
                if !hanstat_analysis::japanese::is_counted_char(ch) {
                    iter.next();
                    continue;
                }
                let mut end_b = start_b;
                while let Some(&(b, c)) = iter.peek() {
                    if !hanstat_analysis::japanese::is_counted_char(c) {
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
        }
        l if l.is_latin() => {
            total_chars = hanstat_reading_core::tree::count_units(l, text) as u32;
            for (range, _) in hanstat_analysis::european::tokenize_european(l, text) {
                let surface = &text[range];
                let w = vocab::normalize_european_list_entry(lang, surface);
                if !w.is_empty() {
                    *words.entry(w).or_default() += 1;
                    total_words += 1;
                }
            }
        }
        _ => {}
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
            per_lang: vec![
                LangVocabInput {
                    lang: "zh".into(),
                    marked_known: vec!["渡口".to_owned()],
                    names: vec!["白柳".to_owned()],
                    anki_new: vec!["石阶".to_owned()],
                    anki_young: vec!["灯笼".to_owned()],
                    ..Default::default()
                },
                LangVocabInput {
                    lang: "ko".into(),
                    curriculum_levels: vec![1],
                    ..Default::default()
                },
            ],
            match_script_variants: true,
            match_word_forms: true,
            ..Default::default()
        }
    }

    #[test]
    fn anki_fields_follow_the_desktop_rules() {
        let mut input = empty_input();
        input.per_lang[0].anki_young = vec![
            "{{c1::電腦::computer}}<br>手机[shǒujī]".to_owned(),
            "我们去吃饭吧。".to_owned(),
        ];
        input.per_lang[1].anki_mature = vec!["학교에서 공부".to_owned(), "祭祀".to_owned()];
        input.per_lang.push(LangVocabInput {
            lang: "de".into(),
            anki_mature: vec!["der Hund".to_owned(), "你好".to_owned()],
            ..Default::default()
        });
        let matcher = VocabMatcher::new(input);
        // Cleaned, each Han run a word; folded across scripts.
        assert_eq!(
            matcher.word_status("电脑".to_owned(), "zh".into()),
            WordKnowledgeStatus::AnkiYoung
        );
        assert_eq!(
            matcher.word_status("手机".to_owned(), "zh".into()),
            WordKnowledgeStatus::AnkiYoung
        );
        // A sentence is cut into words, never a word itself.
        assert_eq!(
            matcher.word_status("吃饭".to_owned(), "zh".into()),
            WordKnowledgeStatus::AnkiYoung
        );
        assert!(!matcher.is_known("我们去吃饭吧".to_owned(), "zh".into()));
        // Without Kiwi, Korean notes give their Hangul runs.
        assert_eq!(
            matcher.status_of("공부", Lang::Ko),
            WordKnowledgeStatus::AnkiMature
        );
        assert_eq!(
            matcher.status_of("학교에서", Lang::Ko),
            WordKnowledgeStatus::AnkiMature
        );
        // German article stripping works across Anki fields too.
        assert_eq!(
            matcher.word_status("Hund".to_owned(), "de".into()),
            WordKnowledgeStatus::AnkiMature
        );
        // Characters of known words are known.
        assert!(matcher.char_known('腦', Lang::Zh));
        // A note counts only in the language it was chosen for: no Japanese
        // from the Chinese cards, no English from the German ones.
        for (word, lang) in [
            ("電脳", Lang::Ja),
            ("電腦", Lang::Ja),
            ("手机", Lang::Ja),
            ("祭祀", Lang::Zh),
            ("祭祀", Lang::Ja),
            ("hund", Lang::En),
            ("der hund", Lang::En),
        ] {
            let status = matcher.status_of(word, lang);
            assert_eq!(status, WordKnowledgeStatus::Unknown, "{word} {lang:?}");
        }
        for lang in ["ja", "en", "fr", "es"] {
            assert_eq!(matcher.export_known_words(lang.into(), false), "");
        }
        assert_eq!(matcher.export_known_words("de".into(), false), "Hund");
    }

    #[test]
    fn one_choice_is_divided_by_language() {
        let note = |deck: &str, word: &str, rest: &str| AnkiSampleNote {
            deck: deck.into(),
            note_type: "Basic".into(),
            word: word.into(),
            fields: format!("{word}\u{1f}{rest}"),
        };
        let notes = vec![
            note("中文", "印度", "Yìndù"),
            note("中文", "可惜", "kěxī"),
            note("日本語", "食べる", "to eat"),
        ];
        let source = |lang: &str, deck: &str| AnkiLangSource {
            lang: lang.into(),
            decks: vec![deck.into()],
            note_types: vec![],
        };
        assert_eq!(
            sort_anki_sources(notes, vec![], true),
            [source("zh", "中文"), source("ja", "日本語")]
        );
    }

    #[test]
    fn vocab_matcher_highlights_chinese_and_respects_script_folding() {
        let matcher = VocabMatcher::new(empty_input());
        assert!(matcher.is_known("渡口".to_owned(), "zh".into()));
        assert!(matcher.is_known("燈籠".to_owned(), "zh".into())); // Traditional folds to 灯笼 (Anki Young)
        assert_eq!(
            matcher.word_status("石阶".to_owned(), "zh".into()),
            WordKnowledgeStatus::AnkiNew
        );
        // A name is no known word (as on desktop), but never highlighted.
        assert!(!matcher.is_known("白柳".to_owned(), "zh".into()));
        assert!(matcher.names(Lang::Zh).is_name("白柳"));

        // Unknown-only mode highlights 石阶 and unknown words, but NOT 渡口 / 灯笼 / 白柳.
        let text = "白柳在渡口看见石阶上的灯笼。";
        let unknown_spans = matcher.highlight_chapter(text.to_owned(), "zh".into(), 1);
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
    fn forms_of_known_words_follow_the_setting() {
        let text = "They went home, then go again.";
        let marked = |match_word_forms: bool| {
            let matcher = VocabMatcher::new(VocabSnapshotInput {
                per_lang: vec![LangVocabInput {
                    lang: "en".into(),
                    marked_known: vec!["go".to_owned()],
                    ..Default::default()
                }],
                match_word_forms,
                ..empty_input()
            });
            matcher
                .highlight_chapter(text.to_owned(), "en".into(), 1)
                .iter()
                .map(|s| text[s.start as usize..s.end as usize].to_owned())
                .collect::<Vec<_>>()
        };
        let has = |v: &[String], w: &str| v.iter().any(|x| x == w);
        let (on, off) = (marked(true), marked(false));
        assert!(!has(&on, "went") && !has(&on, "go"), "{on:?}");
        assert!(has(&off, "went") && !has(&off, "go"), "{off:?}");
    }

    #[test]
    fn vocab_matcher_highlights_korean_and_strips_particles() {
        let mut input = empty_input();
        input.per_lang.push(LangVocabInput {
            lang: "ko".into(),
            // Synced desktop Kiwi mature lemmas + user-marked lemma.
            synced_anki_mature: vec!["먹다".into(), "사람".into(), "학교".into()],
            // Local AnkiDroid mature cards written in polite/inflected form (without Kiwi).
            anki_mature: vec!["추워요".into(), "기분이 좋다".into()],
            marked_known: vec!["보다".into(), "집".into()],
            ..Default::default()
        });
        let matcher = VocabMatcher::new(input);
        // 가게 is in Korean level 1; 가게에서 should match without Kiwi.
        assert!(matcher.is_known("가게에서".to_owned(), "ko".into()));
        assert!(!matcher.is_known("등대에서".to_owned(), "ko".into()));
        // Mature Anki & newly marked-known lemmas match conjugated/particle forms without Kiwi.
        let text = "가게에서 등대를 보았다. 학교에 사람들이 먹었다. 집도 추워서 기분도 좋았다.";
        let spans = matcher.highlight_chapter(text.to_owned(), "ko".into(), 1);
        let u16: Vec<u16> = text.encode_utf16().collect();
        let marked: Vec<String> = spans
            .iter()
            .map(|s| String::from_utf16_lossy(&u16[s.start as usize..s.end as usize]))
            .collect();
        assert_eq!(marked, vec!["등대를"]);
    }

    #[test]
    fn the_study_list_has_library_counts_and_first_paragraphs() {
        let dir = std::env::temp_dir().join(format!("yedu-study-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("book.txt");
        std::fs::write(
            &path,
            "第一章 雾\n\n今天没有雨水。\n\n第二章 雨\n\n雨水来了。\n\n他坐在石阶上。\n",
        )
        .unwrap();
        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            crate::TextEncoding::Utf8,
            crate::TextLanguage::Chinese,
        )
        .unwrap();
        let mut input = empty_input();
        input.per_lang[0].marked_known = vec!["今天".to_owned()];
        let matcher = VocabMatcher::new(input);
        let session = BookAnalysisSession::build(book, matcher.clone(), Some("zh".into()));
        let mut counts = hanstat_reading_core::word_counts::WordCounts::default();
        counts.add(&[("雨水".to_owned(), 30), ("石阶".to_owned(), 1)]);
        let library = Arc::new(crate::library::WordCounts(counts));
        let dicts = dir.join("dictionaries").to_string_lossy().into_owned();
        let dicts = Arc::new(crate::dict::DictionaryEngine::open(dicts).unwrap());
        let list = |excluded: Vec<u32>| {
            session.study_list_tsv(matcher.clone(), excluded, library.clone(), dicts.clone())
        };
        let row = |text: &str, word: &str| -> Option<Vec<String>> {
            text.lines()
                .map(|l| l.split('\t').map(str::to_owned).collect::<Vec<_>>())
                .find(|r| r[0] == word)
        };
        let all = list(Vec::new());
        assert!(all.starts_with("word\tcount\tlevel\tlibrary_count\tfrequency\tparagraph\n"));
        let rain = row(&all, "雨水").unwrap_or_else(|| panic!("{all}"));
        assert_eq!((rain[1].as_str(), rain[3].as_str()), ("2", "30"));
        assert_eq!(rain[5], "今天没有雨水。");
        assert_eq!(row(&all, "石阶").unwrap()[5], "他坐在石阶上。");
        assert_eq!(row(&all, "今天"), None, "a known word");
        // Without the first chapter, its first paragraph is the second's.
        let first = session.report(matcher.clone(), Vec::new(), 1).sections[0].spine;
        assert_eq!(row(&list(vec![first]), "雨水").unwrap()[5], "雨水来了。");
        let _ = std::fs::remove_dir_all(&dir);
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
        let session = BookAnalysisSession::build(book.clone(), matcher.clone(), Some("zh".into()));
        let found = session.suggest_words(matcher, vec![]);
        let name = found
            .iter()
            .find(|c| c.word == "蒋舸")
            .expect("蒋舸 suggested");
        assert_eq!(name.occurrences, 12);
        assert_eq!(name.split_occurrences, 12, "{found:?}");

        let mut input = empty_input();
        input.per_lang[0].names = vec!["蒋舸".to_owned()];
        let with_name = VocabMatcher::new(input);
        let session = BookAnalysisSession::build(book, with_name.clone(), Some("zh".into()));
        let found = session.suggest_words(with_name, vec![]);
        assert!(found.iter().all(|c| c.word != "蒋舸"), "{found:?}");

        // Words from reading: learned ones in this book, taken back flagged, T/S folded.
        let mut input = empty_input();
        input.per_lang[0].learned_reading =
            vec!["天氣".to_owned(), "外面".to_owned(), "飞机".to_owned()];
        input.per_lang[0].taken_back = vec!["外面".to_owned()];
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
        let badges = word_level_badges_for_lang("說話".to_owned(), "zh".into());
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
            per_lang: vec![LangVocabInput {
                lang: "zh".into(),
                marked_known: vec!["渡口".into()],
                anki_young: vec!["灯笼".into()],
                ..Default::default()
            }],
            match_script_variants: true,
            match_word_forms: true,
            ..Default::default()
        });
        let book = ReaderBook::open(
            txt.to_string_lossy().into_owned(),
            crate::TextEncoding::Utf8,
            crate::TextLanguage::Chinese,
        )
        .unwrap();
        let session = BookAnalysisSession::build(book, matcher.clone(), Some("zh".into()));
        let rep = session.report(matcher.clone(), vec![], 0);
        assert_eq!(rep.lang, "zh");
        assert_eq!(rep.words.len(), rep.unique_words as usize);
        assert_eq!(rep.characters.len(), rep.unique_characters as usize);
        assert_eq!(rep.coverage_milestones.len(), 5);
        assert_eq!(rep.word_length_counts.len(), 5);
        assert_eq!(rep.word_length_tokens.len(), 5);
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
        assert_eq!(parsed["language"], "zh");
        assert!(parsed["coverage_milestones"].as_array().unwrap().len() == 5);
        assert!(session.unique_words_text(vec![]).contains("渡口"));
        assert!(session.unique_chars_text(matcher, vec![]).contains('渡'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_known_words_preserves_traditional_excludes_unknown_and_supports_spanish() {
        let matcher = VocabMatcher::new(VocabSnapshotInput {
            hsk2025_levels: vec![1],
            per_lang: vec![
                LangVocabInput {
                    lang: "zh".into(),
                    marked_known: vec!["說話".into(), "花果山".into()],
                    marked_unknown: vec!["爸爸".into()],
                    learned_reading: vec!["長生".into(), "秘密".into()],
                    taken_back: vec!["秘密".into()],
                    anki_mature: vec!["電腦".into()],
                    ..Default::default()
                },
                LangVocabInput {
                    lang: "es".into(),
                    curriculum_levels: vec![1],
                    marked_known: vec!["estrella".into()],
                    ..Default::default()
                },
            ],
            match_script_variants: true,
            ..Default::default()
        });

        let txt = matcher.export_known_words("zh".into(), false);
        let lines: Vec<&str> = txt.lines().collect();
        assert!(lines.contains(&"說話"));
        assert!(!lines.contains(&"说话"));
        assert!(lines.contains(&"花果山"));
        assert!(lines.contains(&"長生"));
        assert!(lines.contains(&"電腦"));
        assert!(!lines.contains(&"秘密"));
        assert!(!lines.contains(&"爸爸"));

        let csv = matcher.export_known_words("zh".into(), true);
        assert!(csv.starts_with("\u{FEFF}word\n"));
        assert!(csv.contains("說話\n"));

        let es_txt = matcher.export_known_words("es".into(), false);
        let es_lines: Vec<&str> = es_txt.lines().collect();
        assert!(es_lines.contains(&"estrella"));
        assert!(es_lines.contains(&"ser")); // CEFR A1 Spanish

        let custom_csv = format_vocab_word_list(vec!["a,b".into(), "渡口".into()], true);
        assert_eq!(custom_csv, "\u{FEFF}word\n\"a,b\"\n渡口\n");
        let custom_txt = format_vocab_word_list(vec!["渡口".into(), "花果山".into()], false);
        assert_eq!(custom_txt, "渡口\n花果山");
    }
}

#[cfg(test)]
mod word_ends_bench {
    use super::*;

    #[test]
    #[ignore = "timing only"]
    fn word_ends_timing() {
        let m = VocabMatcher::new(VocabSnapshotInput {
            hsk2025_levels: vec![1, 2, 3],
            match_script_variants: true,
            ..Default::default()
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

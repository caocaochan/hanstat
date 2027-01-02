//! Shared graded vocabulary curricula (HSK 3.0 2025/2021, HSK 2.0, TOCFL 2024,
//! and Korean curriculum) and word-list parsing shared by desktop and Android.

use crate::script::fold_t2s;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

static HSK2025_TSV: &str = include_str!("../../../data/HSK30-2025.tsv");
static HSK2021_TSV: &str = include_str!("../../../data/HSK30-2021.tsv");
static HSK2_TSV: &str = include_str!("../../../data/HSK20-2012.tsv");
static TOCFL_TSV: &str = include_str!("../../../data/TOCFL-2024.tsv");
static KOREAN_TSV: &str = include_str!("../../../data/Korean-curriculum-words.tsv");
static JLPT_TSV: &str = include_str!("../../../data/JLPT-Waller.tsv");
static CEFR_EN_TSV: &str = include_str!("../../../data/CEFR-en.tsv");
static CEFR_DE_TSV: &str = include_str!("../../../data/CEFR-de.tsv");
static CEFR_FR_TSV: &str = include_str!("../../../data/CEFR-fr.tsv");
static CEFR_ES_TSV: &str = include_str!("../../../data/CEFR-es.tsv");
static CEFR_ID_TSV: &str = include_str!("../../../data/CEFR-id.tsv");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curriculum {
    Hsk2025,
    Hsk2021,
    Hsk2,
    Tocfl,
    Korean,
    /// Unofficial JLPT lists; level 1 = N5 … 5 = N1.
    Jlpt,
    /// English frequency-calibrated CEFR bands; level 1 = A1 … 6 = C2.
    CefrEn,
    /// German frequency-calibrated CEFR bands (case-preserving); level 1 = A1 … 6 = C2.
    CefrDe,
    /// French book-frequency CEFR bands (Lexique 3.83); level 1 = A1 … 6 = C2.
    CefrFr,
    /// Spanish frequency-calibrated CEFR bands; level 1 = A1 … 6 = C2.
    CefrEs,
    /// Indonesian frequency-calibrated CEFR bands; level 1 = A1 … 6 = C2.
    CefrId,
}

impl Curriculum {
    pub const fn for_european(lang: crate::lang::Lang) -> Option<Self> {
        match lang {
            crate::lang::Lang::En => Some(Self::CefrEn),
            crate::lang::Lang::De => Some(Self::CefrDe),
            crate::lang::Lang::Fr => Some(Self::CefrFr),
            crate::lang::Lang::Es => Some(Self::CefrEs),
            crate::lang::Lang::Id => Some(Self::CefrId),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurriculumLevel {
    pub level: u8,
    pub label: String,
    pub word_count: usize,
}

fn parse_tsv(tsv: &'static str) -> Vec<(u8, &'static str)> {
    tsv.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut fields = l.split('\t');
            let level: u8 = fields.next()?.trim().parse().ok()?;
            let word = fields.next()?.trim();
            if word.is_empty() {
                return None;
            }
            Some((level, word))
        })
        .collect()
}

fn parse_korean_tsv(tsv: &'static str) -> Vec<(u8, &'static str)> {
    tsv.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut fields = l.split('\t');
            let level: u8 = fields.next()?.trim().parse().ok()?;
            // NIKL's raw TSV combines dual-POS homographs with separators and
            // homonym digits (e.g. `나01/나`, `백02∙백`, `불-02`).
            let word = fields
                .next()?
                .trim()
                .split(['/', '·', '‧', '∙', '・'])
                .next()?
                .trim()
                .trim_end_matches(|c: char| c.is_ascii_digit());
            if word.is_empty() {
                return None;
            }
            Some((level, word))
        })
        .collect()
}

static HSK2025: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2025_TSV));
static HSK2021: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2021_TSV));
static HSK2: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2_TSV));
static TOCFL: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(TOCFL_TSV));
static KOREAN: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_korean_tsv(KOREAN_TSV));
static JLPT: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(JLPT_TSV));
static CEFR_EN: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(CEFR_EN_TSV));
static CEFR_DE: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(CEFR_DE_TSV));
static CEFR_FR: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(CEFR_FR_TSV));
static CEFR_ES: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(CEFR_ES_TSV));
static CEFR_ID: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(CEFR_ID_TSV));

fn build_folded_map(entries: &[(u8, &'static str)], fold: bool) -> HashMap<String, u8> {
    let mut map = HashMap::with_capacity(entries.len());
    for &(level, word) in entries {
        let key = if fold {
            fold_t2s(word)
        } else {
            word.to_owned()
        };
        let slot = map.entry(key).or_insert(level);
        *slot = (*slot).min(level);
    }
    map
}

static HSK2025_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&HSK2025, true));
static HSK2021_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&HSK2021, true));
static HSK2_MAP: LazyLock<HashMap<String, u8>> = LazyLock::new(|| build_folded_map(&HSK2, true));
static TOCFL_MAP: LazyLock<HashMap<String, u8>> = LazyLock::new(|| build_folded_map(&TOCFL, true));
static KOREAN_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&KOREAN, false));
static JLPT_MAP: LazyLock<HashMap<String, u8>> = LazyLock::new(|| build_folded_map(&JLPT, false));
static CEFR_EN_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&CEFR_EN, false));
static CEFR_DE_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&CEFR_DE, false));
static CEFR_FR_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&CEFR_FR, false));
static CEFR_ES_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&CEFR_ES, false));
static CEFR_ID_MAP: LazyLock<HashMap<String, u8>> =
    LazyLock::new(|| build_folded_map(&CEFR_ID, false));

/// `"A1"` .. `"C2"` for CEFR level 1..=6.
pub const fn cefr_name(level: u8) -> &'static str {
    match level {
        1 => "A1",
        2 => "A2",
        3 => "B1",
        4 => "B2",
        5 => "C1",
        6 => "C2",
        _ => "?",
    }
}

/// "N5" for JLPT level 1 … "N1" for level 5.
pub fn jlpt_name(level: u8) -> String {
    format!("N{}", 6u8.saturating_sub(level))
}

pub fn tocfl_level_name(level: u8) -> &'static str {
    match level {
        1 => "Novice 1",
        2 => "Novice 2",
        3 => "Level 1",
        4 => "Level 2",
        5 => "Level 3",
        6 => "Level 4",
        7 => "Level 5",
        _ => "?",
    }
}

pub fn level_label(curriculum: Curriculum, level: u8) -> String {
    match curriculum {
        Curriculum::Hsk2025 => {
            if level == 7 {
                "HSK 7–9".to_owned()
            } else {
                format!("HSK {level}")
            }
        }
        Curriculum::Hsk2021 => {
            if level == 7 {
                "HSK 7–9 (2021)".to_owned()
            } else {
                format!("HSK {level} (2021)")
            }
        }
        Curriculum::Hsk2 => format!("HSK 2.0 {level}"),
        Curriculum::Tocfl => format!("TOCFL {}", tocfl_level_name(level)),
        Curriculum::Korean => format!("TOPIK / Level {level}"),
        Curriculum::Jlpt => format!("JLPT {}", jlpt_name(level)),
        Curriculum::CefrEn
        | Curriculum::CefrDe
        | Curriculum::CefrFr
        | Curriculum::CefrEs
        | Curriculum::CefrId => {
            format!("CEFR {}", cefr_name(level))
        }
    }
}

pub fn short_level_label(curriculum: Curriculum, level: u8) -> String {
    match curriculum {
        Curriculum::Hsk2025 | Curriculum::Hsk2021 => {
            if level == 7 {
                "Band 7–9".to_owned()
            } else {
                format!("Level {level}")
            }
        }
        Curriculum::Hsk2 => format!("Level {level}"),
        Curriculum::Tocfl => tocfl_level_name(level).to_owned(),
        Curriculum::Korean => format!("Level {level}"),
        Curriculum::Jlpt => jlpt_name(level),
        Curriculum::CefrEn
        | Curriculum::CefrDe
        | Curriculum::CefrFr
        | Curriculum::CefrEs
        | Curriculum::CefrId => cefr_name(level).to_owned(),
    }
}

/// The list's `(level, word)` entries, in file order, each word at the
/// lowest level it is introduced (the lists keep each word once).
pub fn entries(curriculum: Curriculum) -> &'static [(u8, &'static str)] {
    raw_entries(curriculum)
}

fn raw_entries(curriculum: Curriculum) -> &'static [(u8, &'static str)] {
    match curriculum {
        Curriculum::Hsk2025 => &HSK2025,
        Curriculum::Hsk2021 => &HSK2021,
        Curriculum::Hsk2 => &HSK2,
        Curriculum::Tocfl => &TOCFL,
        Curriculum::Korean => &KOREAN,
        Curriculum::Jlpt => &JLPT,
        Curriculum::CefrEn => &CEFR_EN,
        Curriculum::CefrDe => &CEFR_DE,
        Curriculum::CefrFr => &CEFR_FR,
        Curriculum::CefrEs => &CEFR_ES,
        Curriculum::CefrId => &CEFR_ID,
    }
}

/// The list's words, each once with every spelling it is listed under. The
/// JLPT list gives a word's other spellings on `alt` lines after it.
pub fn spellings(curriculum: Curriculum) -> Vec<(u8, Vec<&'static str>)> {
    if curriculum != Curriculum::Jlpt {
        return entries(curriculum)
            .iter()
            .map(|&(l, w)| (l, vec![w]))
            .collect();
    }
    let mut out: Vec<(u8, Vec<&str>)> = vec![];
    for line in JLPT_TSV.lines().filter(|l| !l.starts_with('#')) {
        let mut f = line.split('\t');
        let (Some(Ok(level)), Some(word)) = (f.next().map(str::parse), f.next()) else {
            continue;
        };
        if f.next() != Some("alt") {
            out.push((level, vec![word]))
        } else if let Some(last) = out.last_mut().filter(|e| e.0 == level) {
            last.1.push(word)
        }
    }
    out
}

pub fn curriculum_levels(curriculum: Curriculum) -> Vec<CurriculumLevel> {
    let levels: &[u8] = match curriculum {
        Curriculum::Hsk2025 | Curriculum::Hsk2021 | Curriculum::Tocfl => &[1, 2, 3, 4, 5, 6, 7],
        Curriculum::Hsk2
        | Curriculum::Korean
        | Curriculum::CefrEn
        | Curriculum::CefrDe
        | Curriculum::CefrFr
        | Curriculum::CefrEs
        | Curriculum::CefrId => &[1, 2, 3, 4, 5, 6],
        Curriculum::Jlpt => &[1, 2, 3, 4, 5],
    };
    levels
        .iter()
        .map(|&lvl| CurriculumLevel {
            level: lvl,
            label: short_level_label(curriculum, lvl),
            word_count: level_word_count(curriculum, lvl),
        })
        .collect()
}

/// How many words the list has at `level`. JLPT lists other spellings of a
/// word too, marked `alt`; each word counts once.
pub fn level_word_count(curriculum: Curriculum, level: u8) -> usize {
    if curriculum == Curriculum::Jlpt {
        JLPT_TSV
            .lines()
            .filter(|l| !l.starts_with('#') && !l.ends_with("\talt"))
            .filter(|l| l.split('\t').next() == Some(&*level.to_string()))
            .count()
    } else {
        raw_entries(curriculum)
            .iter()
            .filter(|(b, _)| *b == level)
            .count()
    }
}

pub fn curriculum_words(curriculum: Curriculum, level: u8) -> Vec<&'static str> {
    raw_entries(curriculum)
        .iter()
        .filter(|(b, _)| *b == level)
        .map(|(_, w)| *w)
        .collect()
}

pub fn word_level(curriculum: Curriculum, word: &str) -> Option<u8> {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return None;
    }
    match curriculum {
        Curriculum::Hsk2025 => HSK2025_MAP.get(&fold_t2s(trimmed)).copied(),
        Curriculum::Hsk2021 => HSK2021_MAP.get(&fold_t2s(trimmed)).copied(),
        Curriculum::Hsk2 => HSK2_MAP.get(&fold_t2s(trimmed)).copied(),
        Curriculum::Tocfl => TOCFL_MAP.get(&fold_t2s(trimmed)).copied(),
        Curriculum::Korean => KOREAN_MAP.get(trimmed).copied(),
        Curriculum::Jlpt => JLPT_MAP.get(trimmed).copied(),
        Curriculum::CefrEn => {
            let low = trimmed.to_lowercase();
            let direct = CEFR_EN_MAP.get(&low).copied();
            let alt = crate::en::us_uk_variants(&low)
                .into_iter()
                .filter_map(|v| CEFR_EN_MAP.get(&v).copied())
                .min();
            match (direct, alt) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }
        Curriculum::CefrDe => CEFR_DE_MAP
            .get(trimmed)
            .copied()
            .or_else(|| CEFR_DE_MAP.get(&trimmed.to_lowercase()).copied()),
        Curriculum::CefrFr => CEFR_FR_MAP.get(&trimmed.to_lowercase()).copied(),
        Curriculum::CefrEs => CEFR_ES_MAP.get(&trimmed.to_lowercase()).copied(),
        Curriculum::CefrId => {
            let low = trimmed.to_lowercase();
            let direct = CEFR_ID_MAP.get(&low).copied();
            let alt = crate::id::credit_equivalents(&low)
                .into_iter()
                .filter_map(|v| CEFR_ID_MAP.get(&v).copied())
                .min();
            match (direct, alt) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }
    }
}

/// Eagerly initialize curriculum lookup maps and script tables on a background
/// thread so the first popup tap does not pay the one-time TSV parse cost.
pub fn warm_tables() {
    let _ = &*crate::script::TABLES;
    let _ = &*HSK2025_MAP;
    let _ = &*HSK2_MAP;
    let _ = &*TOCFL_MAP;
    let _ = &*KOREAN_MAP;
}

/// Concise level badges shown in dictionary lookup & word lists (e.g. `["HSK 1", "TOCFL Novice 1"]`).
pub fn word_level_badges(word: &str, lang: crate::lang::Lang) -> Vec<String> {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut badges = Vec::new();
    if lang.is_ko() {
        if let Some(&level) = KOREAN_MAP.get(trimmed) {
            badges.push(format!("Korean {level}"));
        }
        return badges;
    }
    if lang.is_ja() {
        if let Some(&level) = JLPT_MAP.get(trimmed) {
            badges.push(level_label(Curriculum::Jlpt, level));
        }
        return badges;
    }
    if let Some(curr) = Curriculum::for_european(lang) {
        if let Some(level) = word_level(curr, trimmed) {
            badges.push(format!("≈ {}", level_label(curr, level)));
        }
        return badges;
    }
    let folded = fold_t2s(trimmed);
    if let Some(&level) = HSK2025_MAP.get(&folded) {
        badges.push(level_label(Curriculum::Hsk2025, level));
    } else if let Some(&level) = HSK2_MAP.get(&folded) {
        badges.push(level_label(Curriculum::Hsk2, level));
    }
    if let Some(&level) = TOCFL_MAP.get(&folded) {
        badges.push(level_label(Curriculum::Tocfl, level));
    }
    badges
}

/// Parse an imported plain-text, TSV, or CSV UTF-8 word list into deduplicated words.
/// Strips UTF-8 BOM, comments (`#`), HTML/Anki `[readings]`/`[sound:...]` markup,
/// and common header rows.
pub fn parse_word_list(text: &str) -> Vec<String> {
    let cleaned_text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut norm = crate::chars::NormStats::default();
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for raw_line in cleaned_text.lines() {
        let line = raw_line.trim_start_matches('\u{FEFF}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Take the first column if separated by tab, comma, or semicolon; strip optional quotes.
        let first_raw = line
            .split(['\t', ',', ';'])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim();
        if first_raw.is_empty() {
            continue;
        }
        let cleaned = crate::knowledge::clean_field(first_raw, &mut norm);
        let first = cleaned.trim();
        if first.is_empty() {
            continue;
        }
        // Skip common header rows.
        let lower = first.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "word" | "term" | "expression" | "vocab" | "vocabulary"
        ) {
            continue;
        }
        if seen.insert(first.to_owned()) {
            words.push(first.to_owned());
        }
    }
    words
}

/// Parse a Chinese word list into distinct Han-character runs in file order,
/// picking the first whitespace/delimiter-separated token containing Han on each line
/// and cleaning HTML / Anki `[readings]` markup.
pub fn parse_chinese_word_list(text: &str) -> Vec<String> {
    let is_main = crate::chars::is_han;
    let mut norm = crate::chars::NormStats::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim_start_matches('\u{feff}').trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let Some(item) = l
            .split(|c: char| matches!(c, '\t' | ',' | ';') || c.is_whitespace())
            .find(|t| t.chars().any(is_main))
        else {
            continue;
        };
        let cleaned = crate::knowledge::clean_field(item, &mut norm);
        for w in cleaned
            .split(|c: char| !is_main(c))
            .filter(|w| !w.is_empty())
        {
            if seen.insert(w.to_owned()) {
                out.push(w.to_owned());
            }
        }
    }
    out
}

/// Normalize an imported Anki or word-list entry for English, German, or French:
/// - German: strips leading `der`/`die`/`das`/`ein`/`eine` and optional plural after `;`/`|`.
/// - French: strips leading `le`/`la`/`les`/`un`/`une`/`l'`/`l’`/`du`/`de la`/`des`.
/// - English: strips leading `"to "` on verb entries.
pub fn normalize_european_list_entry(lang: crate::lang::Lang, raw: &str) -> String {
    use crate::lang::Lang;
    let mut s = raw.trim().replace('\u{2019}', "'");
    if let Some((head, _)) = s.split_once([';', '|']) {
        s = head.trim().to_owned();
    }
    let lower = s.to_lowercase();
    match lang {
        Lang::De => {
            for art in ["der ", "die ", "das ", "ein ", "eine "] {
                if lower.starts_with(art) && s.len() > art.len() {
                    s = s[art.len()..].trim().to_owned();
                    break;
                }
            }
            s
        }
        Lang::Fr => {
            for art in [
                "le ", "la ", "les ", "un ", "une ", "l'", "du ", "de la ", "des ",
            ] {
                if lower.starts_with(art) && s.len() > art.len() {
                    s = s[art.len()..].trim().to_owned();
                    break;
                }
            }
            s.to_lowercase()
        }
        Lang::Es => {
            for art in [
                "el/la ", "la/el ", "el ", "la ", "los ", "las ", "un ", "una ", "unos ", "unas ",
                "al ", "del ",
            ] {
                if lower.starts_with(art) && s.len() > art.len() {
                    s = s[art.len()..].trim().to_owned();
                    break;
                }
            }
            // Strip optional trailing gender note like `(m)` / `(f)` / `(m.)` / `(f.)`
            for suf in [" (m)", " (f)", " (m.)", " (f.)", " (m/f)", " (mf)"] {
                if s.to_lowercase().ends_with(suf) && s.len() > suf.len() {
                    s.truncate(s.len() - suf.len());
                    s = s.trim().to_owned();
                    break;
                }
            }
            s.to_lowercase()
        }
        Lang::En => {
            if lower.starts_with("to ") && s.len() > 3 {
                s = s[3..].trim().to_owned();
            }
            s.to_lowercase()
        }
        Lang::Id => {
            // Strip optional trailing POS / dictionary notes like `(n)`, `(v)`, `(adj)`, `(adv)`,
            // `(kb)`, `(kk)`, `(ks)` or affix hints like `(me-)` / `(ber-)`.
            let mut cur = s.trim().to_owned();
            loop {
                let low = cur.to_lowercase();
                let mut stripped = false;
                for suf in [
                    " (n)", " (v)", " (adj)", " (adv)", " (n.)", " (v.)", " (kb)", " (kk)",
                    " (ks)", " (kt)", " (me-)", " (ber-)", " (ter-)", " (pe-)", " (di-)",
                ] {
                    if low.ends_with(suf) && cur.len() > suf.len() {
                        cur.truncate(cur.len() - suf.len());
                        cur = cur.trim().to_owned();
                        stripped = true;
                        break;
                    }
                }
                if !stripped {
                    break;
                }
            }
            // Strip leading parenthetical affix notes like `(me-) baca` or `me- / baca`.
            for pre in ["(me-) ", "(ber-) ", "(di-) ", "(ter-) ", "(pe-) "] {
                if cur.to_lowercase().starts_with(pre) && cur.len() > pre.len() {
                    cur = cur[pre.len()..].trim().to_owned();
                    break;
                }
            }
            cur.to_lowercase()
        }
        _ => s,
    }
}

/// The word-list entry of a European word as the text writes it (`Regardait`
/// → `regardait`), for vocabularies that count every form apart. German
/// keeps the capital only when `lemma` has one (a noun).
pub fn european_form_key(lang: crate::lang::Lang, surface: &str, lemma: &str) -> String {
    let key = normalize_european_list_entry(lang, surface);
    if lang == crate::lang::Lang::De && lemma.chars().next().is_some_and(char::is_lowercase) {
        key.to_lowercase()
    } else {
        key
    }
}

/// Canonical 5-band reading difficulty based on running word coverage
/// (Hu & Nation 2000: 98% extensive reading; Laufer 1989: 95% adequate comprehension;
/// steep drop below 90%; failing below 80%).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Easy,
    Moderate,
    Challenging,
    Hard,
    VeryHard,
}

impl Difficulty {
    /// Lower bounds (percent of running words known) of each band except `VeryHard`.
    pub const BANDS: [(f64, Difficulty); 4] = [
        (98.0, Difficulty::Easy),
        (95.0, Difficulty::Moderate),
        (90.0, Difficulty::Challenging),
        (80.0, Difficulty::Hard),
    ];

    pub fn from_percent(p: f64) -> Self {
        Self::BANDS
            .iter()
            .find(|(min, _)| p >= *min)
            .map(|(_, d)| *d)
            .unwrap_or(Difficulty::VeryHard)
    }

    pub fn index(self) -> u8 {
        match self {
            Difficulty::Easy => 0,
            Difficulty::Moderate => 1,
            Difficulty::Challenging => 2,
            Difficulty::Hard => 3,
            Difficulty::VeryHard => 4,
        }
    }

    pub fn from_index(idx: u8) -> Self {
        match idx {
            0 => Difficulty::Easy,
            1 => Difficulty::Moderate,
            2 => Difficulty::Challenging,
            3 => Difficulty::Hard,
            _ => Difficulty::VeryHard,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Moderate => "Moderate",
            Difficulty::Challenging => "Challenging",
            Difficulty::Hard => "Hard",
            Difficulty::VeryHard => "Very hard",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Difficulty::Easy => "you may rarely need a dictionary",
            Difficulty::Moderate => "occasional look-ups",
            Difficulty::Challenging => "frequent look-ups",
            Difficulty::Hard => "you may need look-ups in most sentences",
            Difficulty::VeryHard => "you may see several unknown words per sentence",
        }
    }

    pub fn detailed_explanation(self) -> &'static str {
        match self {
            Difficulty::Easy => {
                "Easy (98%+ known): smooth extensive reading — you may rarely need a dictionary."
            }
            Difficulty::Moderate => {
                "Moderate (95–98% known): fluent reading with occasional look-ups."
            }
            Difficulty::Challenging => {
                "Challenging (90–95% known): readable with a popup dictionary and frequent look-ups."
            }
            Difficulty::Hard => {
                "Hard (80–90% known): you may need look-ups in most sentences; pre-study or audio helps."
            }
            Difficulty::VeryHard => {
                "Very hard (<80% known): you may see several unknown words per sentence; best tackled after more reading or pre-study."
            }
        }
    }
}

/// The writing-style rating (1–9) that counts as typical: the median of the 20
/// novels measured. The reading path asks more of a book above it and less below.
pub const TYPICAL_STYLE: f32 = 5.95;

/// How much harder a book's writing makes it, in percentage points of running
/// words known: `weight` for each point its rating is above [`TYPICAL_STYLE`]
/// (negative below). Its difficulty counts it as that much less known, and
/// the reading path raises its target by as much. The weight is in the result:
/// never multiply by it again.
pub fn style_offset(score: f32, weight: f32) -> f64 {
    f64::from((score - TYPICAL_STYLE) * weight)
}

/// Compute projected running-word coverage (%) after excluding proper-name occurrences.
pub fn projected_coverage_excluding_names(
    total_words: u64,
    known_occurrences: u64,
    excluded_name_occurrences: u64,
) -> f64 {
    let denom = total_words.saturating_sub(excluded_name_occurrences).max(1);
    let known = known_occurrences.min(denom);
    ((known as f64 / denom as f64) * 100.0).clamp(0.0, 100.0)
}

/// Escape a single CSV field per RFC 4180.
pub fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// Format a frequency list as UTF-8 CSV with BOM so Excel opens it cleanly.
pub fn format_freq_csv<K: std::fmt::Display>(items: &[(K, u32)], header: &str) -> String {
    let total: u64 = items.iter().map(|(_, n)| u64::from(*n)).sum();
    let mut s = String::from("\u{FEFF}");
    s.push_str(&format!("rank,{header},count,percent,cumulative_percent\n"));
    let mut acc = 0u64;
    for (i, (k, n)) in items.iter().enumerate() {
        acc += u64::from(*n);
        let key = csv_escape(&k.to_string());
        s.push_str(&format!(
            "{},{},{},{:.4},{:.4}\n",
            i + 1,
            key,
            n,
            f64::from(*n) * 100.0 / total.max(1) as f64,
            acc as f64 * 100.0 / total.max(1) as f64
        ));
    }
    s
}

/// Format an analyzed word list with status and curriculum level badges as UTF-8 CSV with BOM.
pub fn format_analyzed_words_csv(rows: &[(&str, u32, &str, String)], total_words: u64) -> String {
    let total = total_words.max(1) as f64;
    let mut out =
        String::from("\u{FEFF}rank,word,count,percent,cumulative_percent,status,levels\n");
    let mut cum = 0u64;
    for (idx, (word, count, status, levels)) in rows.iter().enumerate() {
        cum += u64::from(*count);
        let pct = (f64::from(*count) / total) * 100.0;
        let cum_pct = (cum as f64 / total) * 100.0;
        out.push_str(&format!(
            "{},{},{},{:.4},{:.4},{},{}\n",
            idx + 1,
            csv_escape(word),
            count,
            pct,
            cum_pct,
            status,
            csv_escape(levels),
        ));
    }
    out
}

/// Format an analyzed character list with Unicode codepoints as UTF-8 CSV with BOM.
pub fn format_analyzed_chars_csv(rows: &[(&str, u32)], total_chars: u64) -> String {
    let total = total_chars.max(1) as f64;
    let mut out = String::from("\u{FEFF}rank,character,unicode,count,percent,cumulative_percent\n");
    let mut cum = 0u64;
    for (idx, (ch, count)) in rows.iter().enumerate() {
        cum += u64::from(*count);
        let pct = (f64::from(*count) / total) * 100.0;
        let cum_pct = (cum as f64 / total) * 100.0;
        let codepoint = ch
            .chars()
            .next()
            .map(|c| format!("U+{:04X}", c as u32))
            .unwrap_or_default();
        out.push_str(&format!(
            "{},{},{},{},{:.4},{:.4}\n",
            idx + 1,
            csv_escape(ch),
            codepoint,
            count,
            pct,
            cum_pct,
        ));
    }
    out
}

/// Format a word list as UTF-8 CSV with BOM (`word\n...`), re-importable by both platforms.
pub fn format_word_list_csv(words: &[String]) -> String {
    let mut s = String::from("\u{FEFF}word\n");
    for w in words {
        s.push_str(&csv_escape(w));
        s.push('\n');
    }
    s
}

/// Format a word list as plain UTF-8 text, one word per line.
pub fn format_word_list_txt(words: &[String]) -> String {
    words.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_curricula_load_and_match_scripts() {
        assert!(
            curriculum_levels(Curriculum::Hsk2025)
                .iter()
                .map(|l| l.word_count)
                .sum::<usize>()
                > 10_000
        );
        assert!(
            curriculum_levels(Curriculum::Tocfl)
                .iter()
                .map(|l| l.word_count)
                .sum::<usize>()
                > 5_000
        );
        assert!(
            curriculum_levels(Curriculum::Korean)
                .iter()
                .map(|l| l.word_count)
                .sum::<usize>()
                > 5_000
        );
        // Traditional 說話 folds to Simplified 说话 and matches HSK 1.
        assert_eq!(
            word_level(Curriculum::Hsk2025, "說話"),
            word_level(Curriculum::Hsk2025, "说话")
        );
        assert!(word_level(Curriculum::Hsk2025, "说话").is_some());
        assert_eq!(word_level(Curriculum::Korean, "가게"), Some(1));
        // Normalized NIKL dual-POS/homonym entries (`나01/나`, `백02∙백`, `소극적01‧소극적`,
        // `만세00・ 만세`, `불-02`).
        assert_eq!(word_level(Curriculum::Korean, "나"), Some(1));
        assert_eq!(word_level(Curriculum::Korean, "그"), Some(1));
        assert_eq!(word_level(Curriculum::Korean, "내일"), Some(1));
        assert_eq!(word_level(Curriculum::Korean, "백"), Some(1));
        assert_eq!(word_level(Curriculum::Korean, "소극적"), Some(4));
        assert_eq!(word_level(Curriculum::Korean, "만세"), Some(6));
        assert_eq!(word_level(Curriculum::Korean, "불-"), Some(3));
        assert!(
            entries(Curriculum::Korean).iter().all(|&(_, w)| {
                !w.contains(['/', '·', '‧', '∙', '・']) && !w.chars().any(|c| c.is_ascii_digit())
            }),
            "every Korean curriculum entry should be normalized"
        );

        // European CEFR frequency-calibrated lists (CC BY-SA 4.0)
        for curr in [
            Curriculum::CefrEn,
            Curriculum::CefrDe,
            Curriculum::CefrFr,
            Curriculum::CefrEs,
        ] {
            let lvls = curriculum_levels(curr);
            assert_eq!(lvls.len(), 6);
            assert_eq!(lvls.iter().map(|l| l.word_count).sum::<usize>(), 18_000);
        }
        assert!(matches!(
            word_level(Curriculum::CefrEn, "color"),
            Some(1..=3)
        ));
        assert_eq!(
            word_level(Curriculum::CefrEn, "colour"),
            word_level(Curriculum::CefrEn, "color")
        );
        assert_eq!(word_level(Curriculum::CefrDe, "Haus"), Some(1));
        assert_eq!(word_level(Curriculum::CefrDe, "gehen"), Some(1));
        assert_eq!(word_level(Curriculum::CefrFr, "être"), Some(1));
        assert_eq!(word_level(Curriculum::CefrFr, "maison"), Some(1));
        assert_eq!(word_level(Curriculum::CefrEs, "ser"), Some(1));
        assert_eq!(word_level(Curriculum::CefrEs, "casa"), Some(1));
        assert_eq!(
            normalize_european_list_entry(crate::lang::Lang::Es, "el libro (m)"),
            "libro"
        );
        assert_eq!(
            normalize_european_list_entry(crate::lang::Lang::Es, "la casa; casas"),
            "casa"
        );

        // 6-language badge isolation: Latin never bleeds HSK/TOCFL and vice versa.
        assert_eq!(
            word_level_badges("the", crate::lang::Lang::En),
            vec!["≈ CEFR A1".to_owned()]
        );
        assert_eq!(
            word_level_badges("Haus", crate::lang::Lang::De),
            vec!["≈ CEFR A1".to_owned()]
        );
        assert_eq!(
            word_level_badges("être", crate::lang::Lang::Fr),
            vec!["≈ CEFR A1".to_owned()]
        );
        assert_eq!(
            word_level_badges("casa", crate::lang::Lang::Es),
            vec!["≈ CEFR A1".to_owned()]
        );
        assert!(word_level_badges("说话", crate::lang::Lang::En).is_empty());
    }

    #[test]
    fn word_list_parser_strips_bom_comments_markup_and_headers() {
        let input =
            "\u{FEFF}# comment\nword\tcount\n<b>渡口</b>[du4kou3]\t12\n\"灯笼\",5\n渡口\t3\n";
        assert_eq!(parse_word_list(input), vec!["渡口", "灯笼"]);
        assert_eq!(
            parse_chinese_word_list("12\t<b>渡口</b>[du4]\n# skip\n灯笼/灯火\n"),
            vec!["渡口", "灯笼", "灯火"]
        );
    }

    #[test]
    fn difficulty_bands_and_exports_match_canonical_rules() {
        assert_eq!(Difficulty::from_percent(98.5), Difficulty::Easy);
        assert_eq!(Difficulty::from_percent(96.0), Difficulty::Moderate);
        assert_eq!(Difficulty::from_percent(92.0), Difficulty::Challenging);
        assert_eq!(Difficulty::from_percent(85.0), Difficulty::Hard);
        assert_eq!(Difficulty::from_percent(72.0), Difficulty::VeryHard);
        // The weight counts once: two points above typical at 2x is 4% less known.
        assert!((style_offset(7.95, 2.0) - 4.0).abs() < 1e-4);
        assert!((style_offset(4.95, 1.5) + 1.5).abs() < 1e-4);
        assert_eq!(style_offset(9.0, 0.0), 0.0);
        assert!((projected_coverage_excluding_names(100, 90, 10) - 100.0).abs() < 1e-6);
        let csv = format_word_list_csv(&["渡口".into(), "a,b".into()]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("\"a,b\""));
    }
}

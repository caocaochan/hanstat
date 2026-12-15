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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curriculum {
    Hsk2025,
    Hsk2021,
    Hsk2,
    Tocfl,
    Korean,
    /// Unofficial JLPT lists; level 1 = N5 … 5 = N1.
    Jlpt,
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

static HSK2025: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2025_TSV));
static HSK2021: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2021_TSV));
static HSK2: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(HSK2_TSV));
static TOCFL: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(TOCFL_TSV));
static KOREAN: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(KOREAN_TSV));
static JLPT: LazyLock<Vec<(u8, &'static str)>> = LazyLock::new(|| parse_tsv(JLPT_TSV));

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
    }
}

fn raw_entries(curriculum: Curriculum) -> &'static [(u8, &'static str)] {
    match curriculum {
        Curriculum::Hsk2025 => &HSK2025,
        Curriculum::Hsk2021 => &HSK2021,
        Curriculum::Hsk2 => &HSK2,
        Curriculum::Tocfl => &TOCFL,
        Curriculum::Korean => &KOREAN,
        Curriculum::Jlpt => &JLPT,
    }
}

pub fn curriculum_levels(curriculum: Curriculum) -> Vec<CurriculumLevel> {
    let levels: &[u8] = match curriculum {
        Curriculum::Hsk2025 | Curriculum::Hsk2021 | Curriculum::Tocfl => &[1, 2, 3, 4, 5, 6, 7],
        Curriculum::Hsk2 | Curriculum::Korean => &[1, 2, 3, 4, 5, 6],
        Curriculum::Jlpt => &[1, 2, 3, 4, 5],
    };
    let entries = raw_entries(curriculum);
    levels
        .iter()
        .map(|&lvl| CurriculumLevel {
            level: lvl,
            label: short_level_label(curriculum, lvl),
            word_count: if curriculum == Curriculum::Jlpt {
                // Other spellings of a listed word are marked `alt`.
                JLPT_TSV
                    .lines()
                    .filter(|l| !l.starts_with('#') && !l.ends_with("\talt"))
                    .filter(|l| l.split('\t').next() == Some(&*lvl.to_string()))
                    .count()
            } else {
                entries.iter().filter(|(b, _)| *b == lvl).count()
            },
        })
        .collect()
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
pub fn parse_word_list(text: &str) -> Vec<String> {
    let cleaned = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Take the first column if separated by tab or comma; strip optional quotes.
        let first = line
            .split(['\t', ','])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim();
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
    }

    #[test]
    fn word_list_parser_strips_bom_comments_and_headers() {
        let input = "\u{FEFF}# comment\nword\tcount\n渡口\t12\n\"灯笼\",5\n渡口\t3\n";
        assert_eq!(parse_word_list(input), vec!["渡口", "灯笼"]);
    }
}

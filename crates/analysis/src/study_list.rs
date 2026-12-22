//! The paragraph a book first uses each word in, for the study list export.
//! Paragraphs are cut into words the way the book's analysis counts them, so
//! 天 is not found in 今天, and 먹다 is found in 먹었다.

use crate::analyze::SectionStats;
use crate::reader_words::ChineseCutter;
use crate::{european, japanese, korean};
use hanstat_reading_core::chars::{self, NormStats};
use hanstat_reading_core::extract::Book;
use hanstat_reading_core::lang::Lang;
use rayon::prelude::*;
use rustc_hash::FxHashSet;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

/// Paragraphs cut at a time: enough to share between the processor's cores,
/// few enough to stop soon after a section's last new word.
const BATCH: usize = 128;

/// Kiwi's morphemes for each paragraph; `None` if it isn't available.
pub type KoreanTokens<'a> = &'a dyn Fn(&[String]) -> Option<Vec<Vec<korean::Morpheme>>>;

/// How a book's paragraphs are cut into its analysis's words.
pub enum Words<'a> {
    Chinese(&'a ChineseCutter),
    Korean(KoreanTokens<'a>),
    /// `None` without the Sudachi dictionary.
    Japanese(Option<&'a japanese::Analyzer>),
    /// With the book's names ([`european::forced_names`]).
    European(Lang, FxHashSet<String>),
    /// No segmenter: words are looked for as written.
    AsWritten,
}

impl Words<'_> {
    /// The words of each paragraph.
    fn of(&self, paragraphs: &[String]) -> Vec<HashSet<String>> {
        let counted = |count: &(dyn Fn(&mut SectionStats, usize) + Sync)| {
            (0..paragraphs.len())
                .into_par_iter()
                .map(|i| {
                    let mut stats = SectionStats::default();
                    count(&mut stats, i);
                    stats.words.into_keys().collect()
                })
                .collect::<Vec<HashSet<String>>>()
        };
        match self {
            Words::Chinese(cutter) => paragraphs
                .par_iter()
                .map(|p| {
                    let text = chars::normalize(p, &mut NormStats::default());
                    cutter.cut_text(&text).into_iter().map(|w| w.word).collect()
                })
                .collect(),
            Words::Korean(tokens) => match tokens(paragraphs) {
                Some(found) => found
                    .into_iter()
                    .map(|tokens| tokens.iter().filter_map(|t| t.lemma()).collect())
                    .collect(),
                None => {
                    counted(&|stats, i| korean::count_paragraph_fallback(stats, &paragraphs[i]))
                }
            },
            Words::Japanese(Some(analyzer)) => {
                let texts: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
                let tokens = analyzer.tokens_many(&texts);
                counted(&|stats, i| {
                    if let Ok(tokens) = &tokens[i] {
                        japanese::count_paragraph(stats, texts[i], tokens, None);
                    }
                })
            }
            Words::Japanese(None) => {
                counted(&|stats, i| japanese::count_paragraph_fallback(stats, &paragraphs[i]))
            }
            Words::European(lang, names) => paragraphs
                .par_iter()
                .map(|p| {
                    let text = chars::normalize(p, &mut NormStats::default());
                    european::analyze_paragraph(*lang, &text, names, None)
                        .into_iter()
                        .filter(|t| !t.is_proper_name)
                        .map(|t| t.lemma)
                        .collect()
                })
                .collect(),
            Words::AsWritten => vec![HashSet::new(); paragraphs.len()],
        }
    }
}

/// The paragraph each of `words` first appears in. `sections`: the included
/// sections in reading order (index into `book.sections`) with the word
/// counts the analysis gave them. A word the cut misses, such as one joined
/// or split again over the whole book, gets the first paragraph of its
/// section that has it as written; one found neither way is left out.
pub fn first_paragraphs<'b, S: BuildHasher>(
    book: &'b Book,
    sections: &[(usize, &HashMap<String, u32, S>)],
    words: &[&str],
    cut: &Words,
) -> HashMap<String, &'b str> {
    let mut out = HashMap::with_capacity(words.len());
    let mut pending: HashSet<&str> = words.iter().copied().collect();
    for (index, counts) in sections {
        let Some(section) = book.sections.get(*index) else {
            continue;
        };
        let mut new: HashSet<&str> = pending
            .iter()
            .copied()
            .filter(|w| counts.contains_key(*w))
            .collect();
        pending.retain(|w| !new.contains(w));
        for batch in section.paragraphs.chunks(BATCH) {
            if new.is_empty() {
                break;
            }
            for (paragraph, found) in batch.iter().zip(cut.of(batch)) {
                for word in found {
                    if new.remove(word.as_str()) {
                        out.insert(word, paragraph.as_str());
                    }
                }
            }
        }
        if new.is_empty() {
            continue;
        }
        let written = |s: &str| chars::normalize(s, &mut NormStats::default()).to_lowercase();
        let texts: Vec<String> = section.paragraphs.iter().map(|p| written(p)).collect();
        for word in new {
            let word_text = written(word);
            if let Some(i) = texts.iter().position(|t| t.contains(&word_text)) {
                out.insert(word.to_owned(), section.paragraphs[i].as_str());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segment::SegmenterKind;
    use hanstat_reading_core::extract::{Section, SectionKind};
    use hanstat_reading_core::script::Variant;

    fn book(lang: Lang, sections: &[&[&str]]) -> Book {
        Book {
            title: None,
            format: "TXT",
            lang,
            locale: None,
            sections: sections
                .iter()
                .map(|paragraphs| Section {
                    label: String::new(),
                    href: None,
                    kind: SectionKind::Body,
                    paragraphs: paragraphs.iter().map(|p| (*p).to_owned()).collect(),
                })
                .collect(),
            notes: Vec::new(),
            cover: None,
        }
    }

    fn counts(words: &[&str]) -> HashMap<String, u32> {
        words.iter().map(|w| ((*w).to_owned(), 1)).collect()
    }

    #[test]
    fn a_chinese_word_is_found_as_cut_and_only_in_included_sections() {
        let book = book(
            Lang::Zh,
            &[
                &["目录：天"],
                &["今天下雨了。", "“天很黑。”他说。"],
                &["天又亮了，灯笼还在。"],
            ],
        );
        let cutter = ChineseCutter::new(
            SegmenterKind::Jieba,
            &[],
            &[],
            None,
            &[],
            Variant::Simplified,
        )
        .unwrap();
        let (one, two) = (counts(&["今天", "天"]), counts(&["天", "灯笼"]));
        let found = first_paragraphs(
            &book,
            &[(1, &one), (2, &two)],
            &["天", "灯笼", "没有"],
            &Words::Chinese(&cutter),
        );
        assert_eq!(found.get("天"), Some(&"“天很黑。”他说。"));
        assert_eq!(found.get("灯笼"), Some(&"天又亮了，灯笼还在。"));
        assert_eq!(found.get("没有"), None);
    }

    #[test]
    fn inflected_words_are_found_by_their_dictionary_form() {
        let english = book(Lang::En, &[&["Nothing here.", "She went home."]]);
        let words = counts(&["go"]);
        let found = first_paragraphs(
            &english,
            &[(0, &words)],
            &["go"],
            &Words::European(Lang::En, FxHashSet::default()),
        );
        assert_eq!(found.get("go"), Some(&"She went home."));

        let german = book(
            Lang::De,
            &[&[
                "Sie steht am Fenster.",
                "Er ruft seine Mutter jeden Abend an.",
            ]],
        );
        let words = counts(&["anrufen"]);
        let found = first_paragraphs(
            &german,
            &[(0, &words)],
            &["anrufen"],
            &Words::European(Lang::De, FxHashSet::default()),
        );
        assert_eq!(
            found.get("anrufen"),
            Some(&"Er ruft seine Mutter jeden Abend an.")
        );

        let korean = book(Lang::Ko, &[&["아무것도 없다.", "밥을 먹었다."]]);
        let words = counts(&["먹다"]);
        let tokens = |paragraphs: &[String]| {
            Some(
                paragraphs
                    .iter()
                    .map(|p| {
                        p.find('먹')
                            .map(|at| korean::Morpheme {
                                form: "먹".into(),
                                tag: "VV".into(),
                                bytes: at..at + 3,
                                sentence: 0,
                            })
                            .into_iter()
                            .collect()
                    })
                    .collect(),
            )
        };
        let found = first_paragraphs(&korean, &[(0, &words)], &["먹다"], &Words::Korean(&tokens));
        assert_eq!(found.get("먹다"), Some(&"밥을 먹었다."));
    }

    #[test]
    fn a_word_the_cut_misses_is_looked_for_as_written() {
        let book = book(Lang::Zh, &[&["他走了。", "他穿着Ｔ恤。"]]);
        let words = counts(&["T恤"]);
        let found = first_paragraphs(&book, &[(0, &words)], &["T恤"], &Words::AsWritten);
        assert_eq!(found.get("T恤"), Some(&"他穿着Ｔ恤。"));
    }
}

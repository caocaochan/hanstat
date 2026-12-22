//! A book's study list as a TSV file, the same on desktop and Android: each
//! word with its count, level, count over the Library, frequency ranks and
//! the paragraph the book first uses it in.

use crate::lookup::Engine;
use hanstat_analysis::japanese;
use hanstat_reading_core::anki_template::harmonic_rank;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vocab;
use hanstat_reading_core::word_counts::WordCounts;
use std::collections::HashMap;
use std::fmt::Write;

/// The columns every file has. One column for each enabled frequency
/// dictionary follows, last, so that switching one on or off doesn't move
/// the others.
const COLUMNS: &str = "word\tcount\tlevel\tlibrary_count\tfrequency\tparagraph";

/// The file for `words` (with their counts in the book, in the order to
/// write them). `library`: the counts of the Library's books in `lang`.
/// `dicts`: the enabled dictionaries. `paragraphs`: see
/// [`hanstat_analysis::study_list::first_paragraphs`].
pub fn tsv(
    lang: Lang,
    words: &[(String, u32)],
    library: &WordCounts,
    dicts: &Engine,
    paragraphs: &HashMap<String, &str>,
) -> String {
    let lists = dicts.frequency_lists(lang);
    // As in the popup, the bundled list stands in while there is no other.
    let bundled = lang.is_ja() && lists.is_empty();
    let mut out = COLUMNS.to_owned();
    for title in &lists {
        out.push('\t');
        out.push_str(&cell(title));
    }
    if bundled {
        out.push_str("\tJiten Novel");
    }
    out.push('\n');
    for (word, count) in words {
        let ranks: Vec<Option<i64>> = if bundled {
            vec![japanese::jiten_rank_for_headword(word).map(i64::from)]
        } else {
            dicts.word_ranks(lang, word)
        };
        // The Library's counts can be older than this analysis of the book.
        let total = library.get(word).map_or(0, |(times, _)| times).max(*count);
        let _ = write!(
            out,
            "{}\t{count}\t{}\t{total}\t{}\t{}",
            cell(word),
            cell(&level(word, lang)),
            number(harmonic_rank(ranks.iter().flatten().copied())),
            cell(paragraphs.get(word.as_str()).copied().unwrap_or_default()),
        );
        for rank in ranks {
            out.push('\t');
            out.push_str(&number(rank));
        }
        out.push('\n');
    }
    out
}

fn number(n: Option<i64>) -> String {
    n.map(|n| n.to_string()).unwrap_or_default()
}

fn level(word: &str, lang: Lang) -> String {
    if lang.is_ja() {
        return match japanese::level_or_frequency_band(word) {
            Some((level, false)) => format!("JLPT {}", japanese::level_name(level)),
            Some((level, true)) => format!("≈ {}", japanese::level_name(level)),
            None => String::new(),
        };
    }
    vocab::word_level_badges(word, lang).join(" / ")
}

/// Text as one cell: on one line, and quoted when it has a quotation mark,
/// which spreadsheets and Anki would otherwise read as the start of a quoted
/// cell and run on into the next lines.
fn cell(text: &str) -> String {
    let line = text
        .split(['\t', '\n', '\r', '\0', '\u{2028}', '\u{2029}'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.contains('"') {
        format!("\"{}\"", line.replace('"', "\"\""))
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{make_zip, temp_dir};

    #[test]
    fn a_row_has_the_library_count_every_enabled_list_and_the_paragraph() {
        let root = temp_dir("study-list");
        let list = |title: &str, mode: &str, rows: &str| {
            let zip = root.join(format!("{title}.zip"));
            let index = format!(
                r#"{{"title":"{title}","revision":"1","format":3,"frequencyMode":"{mode}","sourceLanguage":"zh"}}"#
            );
            make_zip(
                &zip,
                &[
                    ("index.json", index.as_bytes()),
                    ("term_meta_bank_1.json", rows.as_bytes()),
                ],
            );
            crate::testing::install(&root, &zip)
        };
        list(
            "Novels",
            "rank-based",
            r#"[["灯笼","freq",100],["渡口","freq",{"reading":"dùkǒu","frequency":{"value":7,"displayValue":"7th"}}]]"#,
        );
        list("News", "rank-based", r#"[["灯笼","freq",300]]"#);
        let off = list("Off", "rank-based", r#"[["灯笼","freq",1]]"#);
        crate::manage::edit_manifest(&root, |m| {
            m.dicts.iter_mut().find(|d| d.id == off).unwrap().enabled = false;
        })
        .unwrap();
        let (dicts, errors) = Engine::load(&root, None);
        assert!(errors.is_empty(), "{errors:?}");

        let mut library = WordCounts::default();
        library.add(&[("燈籠".into(), 40), ("灯笼".into(), 2)]);
        let paragraphs = HashMap::from([
            ("灯笼".to_owned(), "他说：\"灯笼\t亮了。\"\n然后走了。"),
            ("缆桩".to_owned(), "缆桩湿了。"),
        ]);
        let words = [
            ("灯笼".to_owned(), 5),
            ("渡口".to_owned(), 3),
            ("缆桩".to_owned(), 1),
        ];
        let text = tsv(Lang::Zh, &words, &library, &dicts, &paragraphs);
        let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows.len(), 4, "{text}");
        assert_eq!(
            rows[0],
            [
                "word",
                "count",
                "level",
                "library_count",
                "frequency",
                "paragraph",
                "Novels",
                "News"
            ]
        );
        assert_eq!(rows[1][..2], ["灯笼", "5"]);
        assert_eq!(rows[1][3..5], ["42", "150"]);
        assert_eq!(rows[1][5], "\"他说：\"\"灯笼 亮了。\"\" 然后走了。\"");
        assert_eq!(rows[1][6..], ["100", "300"]);
        // A rank given for one reading still counts for the word.
        assert_eq!(rows[2][3..], ["3", "7", "", "7", ""]);
        assert_eq!(rows[3][3..], ["1", "", "缆桩湿了。", "", ""]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn japanese_without_a_list_uses_the_bundled_ranks() {
        let words = [("食べる".to_owned(), 2)];
        let text = tsv(
            Lang::Ja,
            &words,
            &WordCounts::default(),
            &Engine::empty(),
            &HashMap::new(),
        );
        let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows[0][6], "Jiten Novel");
        assert_eq!(rows[1][2], "JLPT N5");
        assert!(rows[1][6].parse::<u32>().unwrap() > 0);
        assert_eq!(rows[1][4], rows[1][6]);
    }
}

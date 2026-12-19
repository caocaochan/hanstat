//! Captured vocabulary filtering and CSV shared by notebook clients.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub word: String,
    pub book_id: String,
    pub fields: BTreeMap<String, String>,
    pub updated_at: u64,
}

#[derive(Default)]
pub struct Filter {
    pub query: String,
    pub language: String,
    pub book: String,
    /// Inclusive ISO dates, YYYY-MM-DD. Empty bounds are unbounded.
    pub from: String,
    pub to: String,
}

impl Filter {
    pub fn matches(&self, e: &Entry) -> bool {
        let value = |key| e.fields.get(key).map_or("", String::as_str);
        let query = self.query.to_lowercase();
        let book = self.book.to_lowercase();
        let date = value("saved_at").get(..10).unwrap_or("");
        (self.language.is_empty() || value("language") == self.language)
            && (book.is_empty()
                || e.book_id == self.book
                || value("book").to_lowercase().contains(&book))
            && (self.from.is_empty() || date >= self.from.as_str())
            && (self.to.is_empty() || (!date.is_empty() && date <= self.to.as_str()))
            && (query.is_empty()
                || e.word.to_lowercase().contains(&query)
                || e.fields.values().any(|v| v.to_lowercase().contains(&query)))
    }
}

pub fn csv(entries: &[Entry]) -> String {
    fn cell(s: &str) -> String {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
    let columns: BTreeSet<_> = entries.iter().flat_map(|e| e.fields.keys()).collect();
    let mut out = format!(
        "\u{feff}{}\r\n",
        std::iter::once(cell("word"))
            .chain(columns.iter().map(|k| cell(k)))
            .collect::<Vec<_>>()
            .join(",")
    );
    for e in entries {
        out.push_str(
            &std::iter::once(cell(&e.word))
                .chain(
                    columns
                        .iter()
                        .map(|k| cell(e.fields.get(*k).map_or("", String::as_str))),
                )
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_captured_reading_definition_book_language_and_inclusive_dates() {
        let e = Entry {
            word: "词".into(),
            book_id: "id".into(),
            fields: [
                ("reading".into(), "cí".into()),
                ("definition".into(), "WORD".into()),
                ("book".into(), "A Book".into()),
                ("language".into(), "zh".into()),
                ("saved_at".into(), "2026-12-19T10:00:00Z".into()),
            ]
            .into_iter()
            .collect(),
            updated_at: 1,
        };
        let mut f = Filter {
            query: "CÍ".into(),
            language: "zh".into(),
            book: "book".into(),
            from: "2026-12-19".into(),
            to: "2026-12-19".into(),
        };
        assert!(f.matches(&e));
        f.query = "word".into();
        assert!(f.matches(&e));
        f.from = "2026-12-20".into();
        assert!(!f.matches(&e));
        f.from.clear();
        f.language = "ja".into();
        assert!(!f.matches(&e));
        let csv = csv(&[Entry {
            word: "a,\"b".into(),
            ..e
        }]);
        assert!(csv.contains("\"a,\"\"b\""));
        assert!(csv.contains("definition"));
    }
}

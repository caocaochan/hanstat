//! Word occurrence counts across a book or a library, shared by desktop and
//! Android for the dictionary popup header (`"12× in this book · 340× in 25 books"`).
//!
//! Words are keyed folded to Simplified (`fold_t2s`) so lookups in either
//! Chinese script match; Hangul and kana pass through unchanged.

use crate::script::fold_t2s;
use rustc_hash::{FxHashMap, FxHashSet};

/// Word occurrence totals across one or more books.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordCounts {
    /// Folded word -> (total occurrences, number of books it appears in).
    words: FxHashMap<String, (u32, u32)>,
    books: u32,
}

impl WordCounts {
    /// Add one book's word counts. A word written in both scripts in the same
    /// book counts once toward the book total.
    pub fn add(&mut self, words: &[(String, u32)]) {
        self.books = self.books.saturating_add(1);
        let mut seen: FxHashSet<String> = FxHashSet::default();
        for (w, n) in words {
            let key = fold_t2s(w);
            let e = self.words.entry(key.clone()).or_default();
            e.0 = e.0.saturating_add(*n);
            if seen.insert(key) {
                e.1 = e.1.saturating_add(1);
            }
        }
    }

    /// Number of books added.
    pub fn books(&self) -> u32 {
        self.books
    }

    /// `(times, books)` for `word`, in either script, if it appears at least once.
    pub fn get(&self, word: &str) -> Option<(u32, u32)> {
        self.words.get(&fold_t2s(word)).copied().filter(|c| c.0 > 0)
    }
}

/// Format `"12× in this book · 340× in 25 books"`, or whichever half is known.
pub fn counts_line(book: Option<u32>, library: Option<(u32, u32)>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = book {
        parts.push(format!("{}× in this book", format_thousands(u64::from(n))));
    }
    if let Some((times, books)) = library {
        parts.push(format!(
            "{}× in {} {}",
            format_thousands(u64::from(times)),
            format_thousands(u64::from(books)),
            if books == 1 { "book" } else { "books" }
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Format a non-negative integer with ASCII comma thousands separators.
pub fn format_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_scripts_and_counts_each_book_once() {
        let mut all = WordCounts::default();
        all.add(&[("说话".into(), 3), ("說話".into(), 2), ("渡口".into(), 1)]);
        all.add(&[("说话".into(), 10)]);
        assert_eq!(all.books(), 2);
        assert_eq!(all.get("說話"), Some((15, 2)));
        assert_eq!(all.get("说话"), Some((15, 2)));
        assert_eq!(all.get("渡口"), Some((1, 1)));
        assert_eq!(all.get("灯笼"), None);

        let mut one = WordCounts::default();
        one.add(&[("说话".into(), 3), ("說話".into(), 2)]);
        assert_eq!(
            counts_line(one.get("说话").map(|c| c.0), all.get("说话")).as_deref(),
            Some("5× in this book · 15× in 2 books")
        );
        assert_eq!(
            counts_line(Some(1234), None).as_deref(),
            Some("1,234× in this book")
        );
        assert_eq!(
            counts_line(None, Some((1000, 1))).as_deref(),
            Some("1,000× in 1 book")
        );
        assert_eq!(counts_line(None, None), None);
    }
}

//! What the dictionary popup's header says about a word besides the
//! dictionaries: how often the Library's books (and the open one) use it, as
//! their word data counts it ([`hanstat::profile::Profile`]).

use std::collections::HashMap;
use std::path::PathBuf;

/// Word counts over some books, keyed by the word folded to Simplified.
#[derive(Debug, Default)]
pub struct WordCounts {
    /// Folded word → (times, books it is in).
    words: HashMap<String, (u32, u32)>,
    /// Books counted.
    pub books: u32,
}

impl WordCounts {
    /// Count the words of the profiles at `paths` (missing or unreadable
    /// ones left out). Run on a thread of its own.
    pub fn of_profiles(paths: &[PathBuf]) -> WordCounts {
        let mut c = WordCounts::default();
        for p in paths {
            if let Some(p) = hanstat::profile::Profile::load(p) {
                c.add(&p.words);
            }
        }
        c
    }

    /// Add one book's `(word, count)`s.
    pub fn add(&mut self, words: &[(String, u32)]) {
        self.books += 1;
        // A word written in both scripts in one book counts once as a book.
        let mut seen: HashMap<String, ()> = HashMap::new();
        for (w, n) in words {
            let key = hanstat::script::fold_t2s(w);
            let e = self.words.entry(key.clone()).or_default();
            e.0 = e.0.saturating_add(*n);
            if seen.insert(key, ()).is_none() {
                e.1 += 1;
            }
        }
    }

    /// (times, books) for `word`, in either script.
    pub fn get(&self, word: &str) -> Option<(u32, u32)> {
        self.words
            .get(&hanstat::script::fold_t2s(word))
            .copied()
            .filter(|c| c.0 > 0)
    }
}

/// "12× in this book · 340× in 25 books", or what of it is known.
pub fn counts_line(book: Option<u32>, library: Option<(u32, u32)>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = book {
        parts.push(format!("{}× in this book", fmt(n)));
    }
    if let Some((n, b)) = library {
        parts.push(format!(
            "{}× in {} {}",
            fmt(n),
            fmt(b),
            if b == 1 { "book" } else { "books" }
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// 12,345.
fn fmt(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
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
    fn counts_fold_scripts_and_count_books_once() {
        let mut c = WordCounts::default();
        c.add(&[("說話".into(), 3), ("说话".into(), 2), ("高兴".into(), 1)]);
        c.add(&[("说话".into(), 10)]);
        assert_eq!(c.books, 2);
        assert_eq!(c.get("说话"), Some((15, 2)));
        assert_eq!(c.get("說話"), Some((15, 2)));
        assert_eq!(c.get("高興"), Some((1, 1)));
        assert_eq!(c.get("喜欢"), None);
    }

    #[test]
    fn the_counts_line_says_what_is_known() {
        assert_eq!(
            counts_line(Some(12), Some((1340, 25))).as_deref(),
            Some("12× in this book · 1,340× in 25 books")
        );
        assert_eq!(
            counts_line(None, Some((3, 1))).as_deref(),
            Some("3× in 1 book")
        );
        assert_eq!(counts_line(None, None), None);
    }

    #[test]
    fn profiles_are_read_from_disk() {
        let dir = std::env::temp_dir().join(format!("hanstat-word-info-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.json.gz");
        hanstat::profile::Profile {
            format: hanstat::profile::FORMAT,
            id: "a".into(),
            variant: "Simplified".into(),
            segmenter: "LTP".into(),
            words: vec![("说话".into(), 4)],
            names: Vec::new(),
            chars: None,
        }
        .save(&path)
        .unwrap();
        hanstat::saver::flush();
        let c = WordCounts::of_profiles(&[path, dir.join("missing.json.gz")]);
        assert_eq!((c.books, c.get("说话")), (1, Some((4, 1))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

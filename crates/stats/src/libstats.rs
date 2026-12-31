//! The Library's vocabulary statistics for one language, shared by the
//! desktop (Library › Stats) and Android (Library stats): how many distinct
//! words and characters the books use between them, how widely the words
//! are shared, how much is known, and the unknown words found in the most
//! books.
//!
//! Each platform decides per word what it is keyed by (folded or not), and
//! whether it is a name or known, since those come from its own known-word
//! matcher; [`Collector`] does the counting.

use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script::fold_t2s_char;
use hanstat_reading_core::vocab::{csv_escape, word_level_badges};
use std::collections::HashMap;

/// The shares of running words (or characters) that coverage is given at.
pub const COVER_AT: [f64; 4] = [80.0, 90.0, 95.0, 98.0];

/// One of a book's words, as its profile counts it.
#[derive(Clone, Debug)]
pub struct Word<'a> {
    /// What makes two spellings one word (Traditional folded to Simplified
    /// when the platform matches across scripts).
    pub key: String,
    /// How the book writes it.
    pub shown: &'a str,
    pub count: u32,
    /// A name or term of the book: never studied, left out of the share known.
    pub name: bool,
    pub known: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryStats {
    /// Books added.
    pub books: usize,
    /// Distinct words across the books.
    pub vocab: usize,
    /// Running words of every book, names included.
    pub running: u64,
    /// The most frequent words needed for each of [`COVER_AT`].
    pub cover_at: [usize; 4],
    /// (n, percent of running words its n most frequent words make up), at
    /// roughly log-spaced n from 1, ending at `vocab`.
    pub curve: Vec<(usize, f64)>,
    /// `spread[n - 1]`: distinct words found in exactly n books.
    pub spread: Vec<usize>,
    /// Distinct words known.
    pub known_words: usize,
    /// Percent of running words known, names left out (0 when there are none).
    pub known_running: f64,
    /// Running words known, names left out (the numerator of `known_running`).
    pub known_running_words: u64,
    /// Distinct words neither known nor names (all of them, before `top`).
    pub unknown_words: usize,
    /// Unknown words (not names) found in the most books, then the most often.
    pub widespread: Vec<WideWord>,
    pub chars: CharStats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideWord {
    /// How a book writes it (what marking it known records).
    pub word: String,
    pub books: usize,
    /// Occurrences in all the books.
    pub count: u64,
    /// Its levels in the bundled lists ("HSK 3", "TOCFL Level 1", "N4").
    pub levels: Vec<String>,
}

/// The counted characters of the books' words (Chinese characters, Hangul
/// syllables, kana and kanji: see [`Collector::new`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharStats {
    /// Running characters.
    pub total: u64,
    pub unique: usize,
    pub cover_at: [usize; 4],
    pub known: usize,
}

#[derive(Default)]
struct Entry {
    shown: String,
    count: u64,
    books: usize,
    name: bool,
    known: bool,
    last_book: usize,
}

/// Adds the books one by one, then [`Collector::finish`].
pub struct Collector {
    lang: Lang,
    words: HashMap<String, Entry>,
    chars: HashMap<char, u64>,
    books: usize,
    known_run: u64,
    counted_run: u64,
    counted_char: fn(char) -> bool,
    fold_chars: bool,
}

impl Collector {
    /// `counted_char`: which characters [`CharStats`] counts. `fold_chars`:
    /// a Traditional character counts as its Simplified form (說 and 说 are
    /// one), as the words do when they are folded.
    /// `lang`: the books' language, for the widespread words' levels.
    pub fn new(lang: Lang, counted_char: fn(char) -> bool, fold_chars: bool) -> Self {
        Collector {
            lang,
            words: HashMap::new(),
            chars: HashMap::new(),
            books: 0,
            known_run: 0,
            counted_run: 0,
            counted_char,
            fold_chars,
        }
    }

    /// Adds a book's words; gives the percent of its running words known,
    /// names left out (`None` when it has nothing but names). As in a
    /// book's own coverage, a word marked a name still counts when known.
    pub fn add_book<'a>(&mut self, words: impl IntoIterator<Item = Word<'a>>) -> Option<f64> {
        self.books += 1;
        let book = self.books;
        let (mut known, mut total) = (0u64, 0u64);
        for w in words {
            let n = u64::from(w.count);
            if !w.name || w.known {
                total += n;
                if w.known {
                    known += n;
                }
            }
            for c in w.shown.chars().filter(|&c| (self.counted_char)(c)) {
                let c = if self.fold_chars { fold_t2s_char(c) } else { c };
                *self.chars.entry(c).or_default() += n;
            }
            let e = self.words.entry(w.key).or_default();
            if e.shown.is_empty() {
                e.shown = w.shown.to_owned();
                e.known = w.known;
            }
            e.count += n;
            e.name |= w.name;
            if e.last_book != book {
                e.last_book = book;
                e.books += 1;
            }
        }
        self.known_run += known;
        self.counted_run += total;
        (total > 0).then_some(known as f64 * 100.0 / total as f64)
    }

    /// `top`: how many widespread words to list; `char_known`: whether a
    /// (folded) character is known.
    pub fn finish(self, top: usize, char_known: impl Fn(char) -> bool) -> LibraryStats {
        let mut spread = vec![0usize; self.books];
        let mut known_words = 0;
        let mut wide: Vec<&Entry> = Vec::new();
        for e in self.words.values() {
            if e.books > 0 {
                spread[e.books - 1] += 1;
            }
            known_words += usize::from(e.known);
            if !e.known && !e.name {
                wide.push(e);
            }
        }
        wide.sort_unstable_by(|a, b| {
            b.books
                .cmp(&a.books)
                .then(b.count.cmp(&a.count))
                .then_with(|| a.shown.cmp(&b.shown))
        });
        let unknown_words = wide.len();
        let widespread = wide
            .into_iter()
            .take(top)
            .map(|e| WideWord {
                word: e.shown.clone(),
                books: e.books,
                count: e.count,
                levels: word_level_badges(&e.shown, self.lang),
            })
            .collect();
        let (running, cover_at, curve) = coverage(self.words.values().map(|e| e.count).collect());
        let char_known_n = self.chars.keys().filter(|&&c| char_known(c)).count();
        let unique = self.chars.len();
        let (total, char_cover, _) = coverage(self.chars.into_values().collect());
        let chars = CharStats {
            total,
            unique,
            cover_at: char_cover,
            known: char_known_n,
        };
        LibraryStats {
            books: self.books,
            vocab: self.words.len(),
            running,
            cover_at,
            curve,
            spread,
            known_words,
            known_running: if self.counted_run == 0 {
                0.0
            } else {
                self.known_run as f64 * 100.0 / self.counted_run as f64
            },
            known_running_words: self.known_run,
            unknown_words,
            widespread,
            chars,
        }
    }
}

/// From item frequencies: the total, the items needed for each of
/// [`COVER_AT`], and (n, percent covered) at log-spaced n.
fn coverage(mut freq: Vec<u64>) -> (u64, [usize; 4], Vec<(usize, f64)>) {
    freq.retain(|&f| f > 0);
    freq.sort_unstable_by(|a, b| b.cmp(a));
    let total: u64 = freq.iter().sum();
    let mut at = [freq.len(); 4];
    let mut curve = Vec::new();
    let mut next = 1usize;
    let mut cum = 0u64;
    for (i, f) in freq.iter().enumerate() {
        cum += f;
        let r = i + 1;
        for (j, t) in COVER_AT.iter().enumerate() {
            if at[j] == freq.len() && cum as f64 * 100.0 >= t * total as f64 {
                at[j] = r;
            }
        }
        if r == next || r == freq.len() {
            curve.push((r, cum as f64 * 100.0 / total as f64));
            next = ((next as f64 * 1.06).ceil() as usize).max(next + 1);
        }
    }
    (total, at, curve)
}

/// [`LibraryStats::spread`] in buckets of books, wider as they go: "1", "2",
/// "3–4", "5–9", "10–19", "20–49"… up to the number of books. (label, words).
pub fn spread_buckets(spread: &[usize]) -> Vec<(String, usize)> {
    const EDGES: [usize; 11] = [1, 2, 3, 5, 10, 20, 50, 100, 200, 500, 1000];
    let n = spread.len();
    let mut out = Vec::new();
    for (i, &lo) in EDGES.iter().enumerate() {
        if lo > n {
            break;
        }
        let hi = EDGES.get(i + 1).map_or(n, |&e| (e - 1).min(n));
        let words = spread[lo - 1..hi].iter().sum();
        let label = if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}–{hi}")
        };
        out.push((label, words));
    }
    out
}

/// Format widespread unknown words as UTF-8 CSV with BOM so Excel opens it cleanly.
pub fn format_widespread_csv(words: &[WideWord]) -> String {
    let mut out = String::from("\u{FEFF}rank,word,levels,books,count\n");
    for (idx, w) in words.iter().enumerate() {
        let levels = w.levels.join(";");
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            idx + 1,
            csv_escape(&w.word),
            csv_escape(&levels),
            w.books,
            w.count,
        ));
    }
    out
}

/// Format widespread unknown words as plain UTF-8 text, one word per line.
pub fn format_widespread_txt(words: &[WideWord]) -> String {
    words
        .iter()
        .map(|w| w.word.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::chars::is_han;

    fn w<'a>(key: &str, shown: &'a str, count: u32, name: bool, known: bool) -> Word<'a> {
        Word {
            key: key.to_owned(),
            shown,
            count,
            name,
            known,
        }
    }

    #[test]
    fn coverage_and_buckets() {
        // 60 + 30 + 10: 80% needs two words, 98% all three.
        let (total, at, curve) = coverage(vec![10, 60, 0, 30]);
        assert_eq!((total, at), (100, [2, 2, 3, 3]));
        assert_eq!(curve, [(1, 60.0), (2, 90.0), (3, 100.0)]);
        let got = spread_buckets(&[2, 2, 1, 0, 4]);
        let got: Vec<(&str, usize)> = got.iter().map(|(l, n)| (l.as_str(), *n)).collect();
        assert_eq!(got, [("1", 2), ("2", 2), ("3–4", 1), ("5", 4)]);
    }

    #[test]
    fn books_names_known_and_chars() {
        let mut c = Collector::new(Lang::Zh, is_han, true);
        // 說話 and 说话 are one word when keyed alike.
        let a = c.add_book([
            w("说话", "說話", 6, false, true),
            w("小明", "小明", 4, true, false),
            w("天空", "天空", 2, false, false),
        ]);
        let b = c.add_book([
            w("说话", "说话", 2, false, true),
            w("天空", "天空", 3, false, false),
        ]);
        assert_eq!(a, Some(75.0));
        assert_eq!(b, Some(40.0));
        let s = c.finish(10, |ch| ch == '说');
        assert_eq!((s.books, s.vocab, s.running, s.known_words), (2, 3, 17, 1));
        assert_eq!((s.known_running_words, s.unknown_words), (8, 1));
        assert_eq!(s.spread, [1, 2]);
        // 8 of 13 running words that aren't names.
        assert!((s.known_running - 8.0 * 100.0 / 13.0).abs() < 1e-9);
        // The name is never widespread.
        assert_eq!(
            s.widespread,
            [WideWord {
                word: "天空".into(),
                books: 2,
                count: 5,
                levels: word_level_badges("天空", Lang::Zh),
            }]
        );
        // 說/说 one character; 话 folded from 話.
        assert_eq!((s.chars.unique, s.chars.total, s.chars.known), (6, 34, 1));
    }

    #[test]
    fn format_widespread_csv_and_txt() {
        let rows = vec![
            WideWord {
                word: "微".into(),
                books: 106,
                count: 5393,
                levels: vec!["HSK 7–9".into()],
            },
            WideWord {
                word: "股".into(),
                books: 106,
                count: 3144,
                levels: vec!["HSK 7–9".into(), "TOCFL Level 5".into()],
            },
            WideWord {
                word: "a, \"b\"".into(),
                books: 2,
                count: 7,
                levels: vec![],
            },
        ];
        assert_eq!(
            format_widespread_csv(&rows),
            "\u{FEFF}rank,word,levels,books,count\n\
             1,微,HSK 7–9,106,5393\n\
             2,股,HSK 7–9;TOCFL Level 5,106,3144\n\
             3,\"a, \"\"b\"\"\",,2,7\n"
        );
        assert_eq!(format_widespread_txt(&rows), "微\n股\na, \"b\"");
    }
}

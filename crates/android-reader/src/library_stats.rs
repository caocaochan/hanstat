//! The Library's vocabulary statistics (desktop `plan::stats`): how many
//! distinct words and characters the shelf's books use between them, how
//! widely the words are shared, how much is known, and the unknown words
//! found in the most books.

use crate::library::load_profile_words;
use crate::vocab::VocabMatcher;
use hanstat_reading_core::chars::is_han;
use hanstat_reading_core::script::fold_t2s;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::Path;
use std::sync::Arc;

/// The shares of running words (or characters) that coverage is given at.
const COVER_AT: [f64; 4] = [80.0, 90.0, 95.0, 98.0];

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryStatsReport {
    /// Books whose word data could be read.
    pub books: u32,
    /// Distinct words across the books (Traditional and Simplified one).
    pub vocab: u64,
    /// Running words of every book, names included.
    pub running: u64,
    /// The most frequent words needed for 80, 90, 95 and 98% of the running words.
    pub cover_at: Vec<u64>,
    /// Distinct words known now.
    pub known_words: u64,
    /// Percent of running words known now, names left out.
    pub known_running: f64,
    /// Distinct words by the number of books they are in: "1", "2", "3–4"…
    pub spread: Vec<SpreadBucket>,
    /// Chinese characters in the running text (0 for Korean).
    pub chars_total: u64,
    pub chars_unique: u64,
    /// Characters needed for 80, 90, 95 and 98% of the running characters.
    pub chars_cover_at: Vec<u64>,
    /// Unknown words (not names) found in the most books.
    pub widespread: Vec<WideWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpreadBucket {
    pub label: String,
    pub words: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WideWord {
    /// How a book writes it (what marking it known records).
    pub word: String,
    pub books: u32,
    /// Occurrences in all the books.
    pub count: u64,
}

#[derive(Default)]
struct Entry {
    shown: String,
    count: u64,
    books: u32,
    name: bool,
}

/// The stats of the shelf profiles at `paths` (missing ones left out),
/// judged by `matcher` now; `top`: how many widespread words to list.
/// Call off the main thread.
#[uniffi::export]
pub fn library_stats(
    paths: Vec<String>,
    matcher: Arc<VocabMatcher>,
    korean: bool,
    top: u32,
) -> LibraryStatsReport {
    let fold = !korean && matcher.matches_script_variants();
    let key = |w: &str| if fold { fold_t2s(w) } else { w.to_owned() };
    let mut words: FxHashMap<String, Entry> = FxHashMap::default();
    let mut chars: FxHashMap<char, u64> = FxHashMap::default();
    let mut books = 0u32;
    for p in &paths {
        let Some((counts, names)) = load_profile_words(Path::new(p)) else {
            continue;
        };
        books += 1;
        let names: FxHashSet<String> = names.iter().map(|n| key(n)).collect();
        let mut seen: FxHashSet<String> = FxHashSet::default();
        for (w, n) in &counts {
            let k = key(w);
            let e = words.entry(k.clone()).or_default();
            if e.shown.is_empty() {
                e.shown = w.clone();
            }
            e.count += u64::from(*n);
            e.name |= names.contains(&k) || matcher.is_name(w, korean);
            if seen.insert(k) {
                e.books += 1;
            }
            if !korean {
                for c in w.chars().filter(|&c| is_han(c)) {
                    let c = if fold {
                        fold_t2s(&c.to_string()).chars().next().unwrap_or(c)
                    } else {
                        c
                    };
                    *chars.entry(c).or_default() += u64::from(*n);
                }
            }
        }
    }
    let mut spread = vec![0u64; books as usize];
    let (mut known_words, mut known_run, mut counted_run) = (0u64, 0u64, 0u64);
    let mut wide: Vec<&Entry> = Vec::new();
    for e in words.values() {
        if e.books > 0 {
            spread[e.books as usize - 1] += 1;
        }
        let known = matcher.status_of(&e.shown, korean).is_known();
        known_words += u64::from(known);
        if !e.name {
            counted_run += e.count;
            if known {
                known_run += e.count;
            } else {
                wide.push(e);
            }
        }
    }
    wide.sort_unstable_by(|a, b| {
        b.books
            .cmp(&a.books)
            .then(b.count.cmp(&a.count))
            .then_with(|| a.shown.cmp(&b.shown))
    });
    let (running, cover_at) = coverage(words.values().map(|e| e.count).collect());
    let (chars_total, chars_cover_at) = coverage(chars.values().copied().collect());
    LibraryStatsReport {
        books,
        vocab: words.len() as u64,
        running,
        cover_at,
        known_words,
        known_running: if counted_run == 0 {
            100.0
        } else {
            known_run as f64 * 100.0 / counted_run as f64
        },
        spread: spread_buckets(&spread),
        chars_total,
        chars_unique: chars.len() as u64,
        chars_cover_at,
        widespread: wide
            .into_iter()
            .take(top as usize)
            .map(|e| WideWord {
                word: e.shown.clone(),
                books: e.books,
                count: e.count,
            })
            .collect(),
    }
}

/// (total, items needed for each of [`COVER_AT`]) from item frequencies.
fn coverage(mut freq: Vec<u64>) -> (u64, Vec<u64>) {
    freq.retain(|&f| f > 0);
    freq.sort_unstable_by(|a, b| b.cmp(a));
    let total: u64 = freq.iter().sum();
    let mut at = [freq.len() as u64; 4];
    let mut cum = 0u64;
    for (i, f) in freq.iter().enumerate() {
        cum += f;
        for (j, t) in COVER_AT.iter().enumerate() {
            if at[j] == freq.len() as u64 && cum as f64 * 100.0 >= t * total as f64 {
                at[j] = i as u64 + 1;
            }
        }
    }
    (total, at.to_vec())
}

/// Word-spread buckets (desktop `spread_buckets`): "1", "2", "3–4", "5–9"…
fn spread_buckets(spread: &[u64]) -> Vec<SpreadBucket> {
    let edges = [1, 2, 3, 5, 10, 20, 50, 100, 200, 500, 1000];
    let n = spread.len();
    let mut out = Vec::new();
    for (i, &lo) in edges.iter().enumerate() {
        if lo > n {
            break;
        }
        let hi = edges.get(i + 1).map_or(n, |&e| (e - 1).min(n));
        let words = spread[lo - 1..hi].iter().sum();
        let label = if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}–{hi}")
        };
        out.push(SpreadBucket { label, words });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_and_buckets_match_the_desktop() {
        // 60 + 30 + 10: 80% needs two words, 98% all three.
        assert_eq!(coverage(vec![10, 60, 0, 30]), (100, vec![2, 2, 3, 3]));
        let b = spread_buckets(&[2, 2, 1, 0, 4]);
        let got: Vec<(&str, u64)> = b.iter().map(|b| (b.label.as_str(), b.words)).collect();
        assert_eq!(got, [("1", 2), ("2", 2), ("3–4", 1), ("5", 4)]);
    }
}

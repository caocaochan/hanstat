//! What books marked read make known, shared by the desktop (`known.rs`) and
//! Android (`library.rs`): the words a book teaches on its own
//! ([`read_selection`]) and the ones several books teach together
//! ([`across_books`]).

use crate::script::fold_t2s;
use std::collections::{HashMap, HashSet};

/// The words a read book teaches: of its words occurring at least
/// `min_count` times, the most frequent `percent`% (rounded up). `words` is
/// most frequent first, as a profile keeps them.
pub fn read_selection(words: &[(String, u32)], percent: u8, min_count: u32) -> Vec<&(String, u32)> {
    let mut often: Vec<&(String, u32)> = words.iter().filter(|(_, n)| *n >= min_count).collect();
    // Stable: words of equal count keep the profile's order.
    often.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let take = (often.len() * percent.min(100) as usize).div_ceil(100);
    often.truncate(take);
    often
}

/// A book read as [`across_books`] takes it: its word counts and the words
/// it took on its own.
pub type ReadCounts<'a> = (&'a [(String, u32)], &'a [String]);

/// The words books read teach together, beyond what each teaches alone: a
/// word none of them took counts as known once it occurs in two or more of
/// them, `min_count` or more times in all. (Two books, so that the share a
/// book leaves out of its own frequent words, [`read_selection`], stays left
/// out until the word is met elsewhere too.) `fold`: Traditional and
/// Simplified spellings count as one word, given in its Simplified form.
/// Most met first; ties by the word.
pub fn across_books(books: &[ReadCounts<'_>], min_count: u32, fold: bool) -> Vec<String> {
    let key = |w: &str| if fold { fold_t2s(w) } else { w.to_owned() };
    let taken: HashSet<String> = books
        .iter()
        .flat_map(|(_, t)| t.iter())
        .map(|w| key(w))
        .collect();
    // Folded word → (meetings, books).
    let mut met: HashMap<String, (u64, u32)> = HashMap::new();
    for (words, _) in books {
        let mut here: HashSet<String> = HashSet::new();
        for (w, n) in words.iter() {
            let k = key(w);
            if taken.contains(&k) {
                continue;
            }
            let e = met.entry(k.clone()).or_insert((0, 0));
            e.0 += u64::from(*n);
            if here.insert(k) {
                e.1 += 1;
            }
        }
    }
    let mut out: Vec<(u64, String)> = met
        .into_iter()
        .filter(|(_, (n, b))| *b >= 2 && *n >= u64::from(min_count))
        .map(|(w, (n, _))| (n, w))
        .collect();
    out.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    out.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(v: &[(&str, u32)]) -> Vec<(String, u32)> {
        v.iter().map(|(w, n)| ((*w).to_owned(), *n)).collect()
    }

    #[test]
    fn selection_takes_the_most_frequent_share_rounded_up() {
        let words = counts(&[("的", 50), ("他", 30), ("说", 30), ("走", 5), ("跑", 1)]);
        let got: Vec<&str> = read_selection(&words, 50, 2)
            .iter()
            .map(|(w, _)| w.as_str())
            .collect();
        // 4 words occur twice or more; half of them, rounded up, is 2.
        assert_eq!(got, ["的", "他"]);
        assert_eq!(read_selection(&words, 100, 2).len(), 4);
        assert_eq!(read_selection(&words, 1, 2).len(), 1);
        assert!(read_selection(&words, 0, 2).is_empty());
    }

    #[test]
    fn across_books_needs_two_books_and_folds_scripts() {
        let a = counts(&[("這個", 3), ("天空", 2), ("只", 9)]);
        let b = counts(&[("这个", 2), ("天空", 1), ("海", 9)]);
        let took_a = vec!["只".to_owned()];
        let books: Vec<ReadCounts<'_>> = vec![(&a, &took_a), (&b, &[])];
        // 这个 met 5 times in two books; 天空 3 times; 海 in one book only;
        // 只 was taken by book a.
        assert_eq!(across_books(&books, 3, true), ["这个", "天空"]);
        assert_eq!(across_books(&books, 4, true), ["这个"]);
        // Without folding, 這個 and 这个 are two words in one book each.
        assert_eq!(across_books(&books, 3, false), ["天空"]);
    }
}

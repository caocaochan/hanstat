use crate::script::{TABLES, fold_t2s};
use std::ops::Range;

pub const MAX_HITS: usize = 1000;

fn normalize(ch: char) -> Option<char> {
    if ch == '\0' || ch.is_whitespace() {
        return None;
    }
    let simplified = TABLES.t2s.get(&ch).copied().unwrap_or(ch);
    Some(simplified.to_ascii_lowercase())
}

pub fn norm_query(query: &str) -> Vec<char> {
    query.chars().filter_map(normalize).collect()
}

/// Searches the chapter's source characters and preserves the original ranges.
pub fn find(chars: &[char], query: &[char], max: usize) -> Vec<Range<u32>> {
    let mut out = Vec::new();
    if query.is_empty() || max == 0 {
        return out;
    }
    let mut text = Vec::with_capacity(chars.len());
    let mut source = Vec::with_capacity(chars.len());
    for (index, &ch) in chars.iter().enumerate() {
        if let Some(normalized) = normalize(ch) {
            text.push(normalized);
            source.push(index as u32);
        }
    }
    let mut index = 0;
    while index + query.len() <= text.len() && out.len() < max {
        let end = index + query.len();
        if text[index..end] == *query {
            out.push(source[index]..source[end - 1] + 1);
            index = end;
        } else {
            index += 1;
        }
    }
    out
}

/// Merge sorted or unsorted ranges into sorted, non-overlapping spans.
pub fn merge_ranges<T: Ord + Copy>(mut ranges: Vec<Range<T>>) -> Vec<Range<T>> {
    if ranges.len() <= 1 {
        ranges.retain(|r| r.start < r.end);
        return ranges;
    }
    ranges.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| b.end.cmp(&a.end)));
    let mut out: Vec<Range<T>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        if r.start >= r.end {
            continue;
        }
        if let Some(last) = out.last_mut()
            && r.start < last.end
        {
            if r.end > last.end {
                last.end = r.end;
            }
            continue;
        }
        out.push(r);
    }
    out
}

/// A search excerpt with exact match offsets in both UTF-8 bytes and UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    pub match_utf8: Range<usize>,
    pub match_utf16: Range<u32>,
}

/// Build an ellipsized search excerpt around `match_range` (character indices into `chars`),
/// replacing `\0` paragraph separators with spaces.
pub fn build_snippet(
    chars: &[char],
    match_range: Range<usize>,
    before: usize,
    after: usize,
) -> Snippet {
    let rs = match_range.start.min(chars.len());
    let re = match_range.end.clamp(rs, chars.len());
    let s = rs.saturating_sub(before);
    let e = (re + after).min(chars.len());
    let mut text = String::with_capacity((e - s) * 3 + 6);
    let mut utf16 = 0u32;
    let push_ch = |text: &mut String, utf16: &mut u32, ch: char| {
        let ch = if ch == '\0' { ' ' } else { ch };
        text.push(ch);
        *utf16 += ch.len_utf16() as u32;
    };
    if s > 0 {
        push_ch(&mut text, &mut utf16, '…');
    }
    for &c in &chars[s..rs] {
        push_ch(&mut text, &mut utf16, c);
    }
    let match_start_utf8 = text.len();
    let match_start_utf16 = utf16;
    for &c in &chars[rs..re] {
        push_ch(&mut text, &mut utf16, c);
    }
    let match_end_utf8 = text.len();
    let match_end_utf16 = utf16;
    for &c in &chars[re..e] {
        push_ch(&mut text, &mut utf16, c);
    }
    if e < chars.len() {
        push_ch(&mut text, &mut utf16, '…');
    }
    Snippet {
        text,
        match_utf8: match_start_utf8..match_end_utf8,
        match_utf16: match_start_utf16..match_end_utf16,
    }
}

/// The Library's search box: a fuzzy filter with `*`/`?` wildcards and T↔S folding.
///
/// The query is split at whitespace into terms, and a text set matches when
/// every term matches at least one text. Plain terms match as ordered
/// subsequences (`三体2`, `hp`); terms containing `*` or `?` match a whole text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    terms: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq)]
enum Term {
    Fuzzy(Vec<char>),
    Glob(Vec<char>),
}

fn normalise_library(s: &str) -> Vec<char> {
    fold_t2s(&s.to_lowercase()).chars().collect()
}

impl Query {
    pub fn new(q: &str) -> Query {
        Query {
            terms: q
                .split_whitespace()
                .map(|t| {
                    let cs = normalise_library(t);
                    if cs.iter().any(|&c| c == '*' || c == '?') {
                        Term::Glob(cs)
                    } else {
                        Term::Fuzzy(cs)
                    }
                })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether every term matches at least one of `texts`.
    pub fn matches<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        if self.terms.is_empty() {
            return true;
        }
        let texts: Vec<Vec<char>> = texts.into_iter().map(normalise_library).collect();
        self.terms.iter().all(|t| {
            texts.iter().any(|x| match t {
                Term::Fuzzy(p) => subsequence(p, x),
                Term::Glob(p) => glob(p, x),
            })
        })
    }
}

fn subsequence(p: &[char], text: &[char]) -> bool {
    let mut it = text.iter();
    p.iter().all(|c| it.any(|x| x == c))
}

fn glob(p: &[char], text: &[char]) -> bool {
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < text.len() {
        if i < p.len() && (p[i] == '?' || p[i] == text[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(q: &str, texts: &[&str]) -> bool {
        Query::new(q).matches(texts.iter().copied())
    }

    #[test]
    fn library_query_fuzzy_glob_and_t2s() {
        assert!(Query::new("  ").is_empty());
        assert!(m("hp", &["Harry Potter"]));
        assert!(m("三体2", &["三体Ⅱ·黑暗森林", "三体2-黑暗森林.epub"]));
        assert!(m("三體 森林", &["三体Ⅱ·黑暗森林"]));
        assert!(m("三体*", &["三体Ⅱ·黑暗森林"]));
        assert!(!m("森林*", &["三体Ⅱ·黑暗森林"]));
        assert!(m("*暗*", &["三体Ⅱ·黑暗森林"]));
        assert!(m("*.txt", &["title", "book.txt"]));
    }

    #[test]
    fn snippet_and_range_merge() {
        assert_eq!(merge_ranges(vec![4..8, 1..5, 10..12]), vec![1..8, 10..12]);
        let chars: Vec<char> = "前文\0这里找到了目标词后文".chars().collect();
        let snip = build_snippet(&chars, 8..11, 4, 4);
        assert_eq!(snip.text, "…里找到了目标词后文");
        assert_eq!(&snip.text[snip.match_utf8], "目标词");
        assert_eq!(snip.match_utf16, 5..8);
    }
}

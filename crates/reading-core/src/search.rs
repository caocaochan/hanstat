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

/// Find lemma-equivalent matches for a European single-word query inside `para` (E4):
/// - English: `go` matches `went`, `gone`, `going`; `color` matches `colour`.
/// - German: `anrufen` matches `anruft`, `angerufen`, `anzurufen`, AND split `ruft … an`!
/// - French: `aller` matches `vais`, `alla`, `iront`, `allé`; `l’homme` matches `homme`.
pub fn find_european_lemma_ranges(
    lang: crate::lang::Lang,
    para: &str,
    query: &str,
) -> Vec<Range<usize>> {
    if !lang.is_latin() || para.is_empty() {
        return Vec::new();
    }
    let q_trim = crate::eu_morph::normalize_apostrophes(query.trim());
    if q_trim.is_empty() || q_trim.contains(char::is_whitespace) {
        return Vec::new();
    }
    let q_lower = q_trim.to_lowercase();
    let mut targets: Vec<String> = vec![q_lower.clone()];
    match lang {
        crate::lang::Lang::En => {
            for c in crate::en::deinflect(&q_lower) {
                if !targets.contains(&c.text) {
                    targets.push(c.text);
                }
            }
            for v in crate::en::us_uk_variants(&q_lower) {
                if !targets.contains(&v) {
                    targets.push(v);
                }
            }
        }
        crate::lang::Lang::De => {
            for c in crate::de::deinflect(&q_trim) {
                let l = c.text.to_lowercase();
                if !targets.contains(&l) {
                    targets.push(l);
                }
            }
        }
        crate::lang::Lang::Fr => {
            for c in crate::fr::deinflect(&q_lower) {
                if !targets.contains(&c.text) {
                    targets.push(c.text);
                }
            }
        }
        crate::lang::Lang::Es => {
            for c in crate::es::deinflect(&q_lower) {
                if !targets.contains(&c.text) {
                    targets.push(c.text);
                }
            }
        }
        crate::lang::Lang::Id => {
            for c in crate::id::deinflect(&q_lower) {
                if !targets.contains(&c.text) {
                    targets.push(c.text);
                }
            }
            for eq in crate::id::credit_equivalents(&q_lower) {
                if !targets.contains(&eq) {
                    targets.push(eq);
                }
            }
        }
        _ => return Vec::new(),
    }

    let mut out = Vec::new();
    for span in crate::eu_morph::tokenize_latin_spans(para) {
        let tok = &para[span.clone()];
        let matched = match lang {
            crate::lang::Lang::En => crate::en::deinflect(tok)
                .iter()
                .any(|c| targets.contains(&c.text)),
            crate::lang::Lang::De => crate::de::deinflect(tok)
                .iter()
                .any(|c| targets.contains(&c.text.to_lowercase())),
            crate::lang::Lang::Fr => crate::fr::deinflect(tok)
                .iter()
                .any(|c| targets.contains(&c.text)),
            crate::lang::Lang::Es => crate::es::deinflect(tok)
                .iter()
                .any(|c| targets.contains(&c.text)),
            crate::lang::Lang::Id => crate::id::deinflect(tok)
                .iter()
                .any(|c| targets.contains(&c.text)),
            _ => false,
        };
        if matched {
            out.push(span);
        }
    }

    // German split separable verbs: searching `anrufen` highlights both `ruft` and `an`!
    if lang == crate::lang::Lang::De {
        for m in crate::de_split::find_separable_verbs(para, |w| targets.iter().any(|t| t == w)) {
            out.push(m.verb_span);
            out.push(m.particle_span);
        }
    }

    merge_ranges(out)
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

    #[test]
    fn european_lemma_search_matches_inflections_and_split_german_verbs() {
        use crate::lang::Lang;
        let en_p = "She went home and is going back tomorrow.";
        let en_hits: Vec<&str> = find_european_lemma_ranges(Lang::En, en_p, "go")
            .into_iter()
            .map(|r| &en_p[r])
            .collect();
        assert_eq!(en_hits, vec!["went", "going"]);

        let de_p = "Er hat angerufen, und heute ruft er wieder an.";
        let de_hits: Vec<&str> = find_european_lemma_ranges(Lang::De, de_p, "anrufen")
            .into_iter()
            .map(|r| &de_p[r])
            .collect();
        assert_eq!(de_hits, vec!["angerufen", "ruft", "an"]);

        let id_p = "Buku-bukunya dibaca oleh anak-anak, lalu kubaca dan membacanya lagi.";
        let id_baca: Vec<&str> = find_european_lemma_ranges(Lang::Id, id_p, "baca")
            .into_iter()
            .map(|r| &id_p[r])
            .collect();
        assert_eq!(id_baca, vec!["dibaca", "kubaca", "membacanya"]);
        let id_buku: Vec<&str> = find_european_lemma_ranges(Lang::Id, id_p, "buku")
            .into_iter()
            .map(|r| &id_p[r])
            .collect();
        assert_eq!(id_buku, vec!["Buku-bukunya"]);

        let fr_p = "Je vais à Paris et ils iront demain.";
        let fr_hits: Vec<&str> = find_european_lemma_ranges(Lang::Fr, fr_p, "aller")
            .into_iter()
            .map(|r| &fr_p[r])
            .collect();
        assert_eq!(fr_hits, vec!["vais", "iront"]);

        let es_p = "Ayer fui a casa, hoy voy al parque y mañana vámonos temprano.";
        let es_hits: Vec<&str> = find_european_lemma_ranges(Lang::Es, es_p, "ir")
            .into_iter()
            .map(|r| &es_p[r])
            .collect();
        assert_eq!(es_hits, vec!["fui", "voy", "vámonos"]);
    }
}

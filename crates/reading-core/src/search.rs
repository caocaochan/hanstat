use crate::script::TABLES;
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

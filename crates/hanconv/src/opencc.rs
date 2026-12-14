//! Port of OpenCC 1.4.2 (`s2tw.json`, `tw2s.json`) with per-character source alignment.
//!
//! Semantics follow the C++ sources at tag ver.1.4.2: an optional normalization chain over the whole
//! text, maximum-match segmentation where consecutive unmatched units form one segment, then each
//! conversion of the chain applied per segment with longest-prefix matching. A short-circuit group
//! takes the first member with any prefix match; a union group takes the longest match and keeps
//! the first dictionary's value for duplicate keys. Ideographic description sequences are one unit.
//! The dictionaries are the text exports of the pinned wheel's `.ocd2` files (Apache-2.0).
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use crate::{Direction, Error};

/// Source range `[start, end)` in input characters for one output character. Characters produced by a
/// length-changing dictionary entry all carry the whole range of the matched input.
pub type Span = (u32, u32);

struct Leaf {
    map: HashMap<Box<[char]>, Box<[char]>>,
    max: usize,
}

/// Reads one dictionary's text export by name (`STPhrases`, …).
pub type Read<'a> = &'a dyn Fn(&str) -> Result<String, Error>;

impl Leaf {
    fn load(read: Read, names: &[&str]) -> Result<Arc<Leaf>, Error> {
        let mut map = HashMap::new();
        let mut max = 0;
        for name in names {
            let text = read(name)?;
            for line in text.lines().filter(|l| !l.is_empty()) {
                let (key, values) = line
                    .split_once('\t')
                    .ok_or_else(|| format!("{name}: bad line {line:?}"))?;
                let value = values.split(' ').next().unwrap_or_default();
                let key: Box<[char]> = key.chars().collect();
                max = max.max(key.len());
                map.entry(key).or_insert_with(|| value.chars().collect());
            }
        }
        Ok(Arc::new(Leaf { map, max }))
    }

    fn find(&self, s: &[char]) -> Option<(usize, &[char])> {
        (1..=self.max.min(s.len()))
            .rev()
            .find_map(|n| self.map.get(&s[..n]).map(|v| (n, &v[..])))
    }
}

enum Matcher {
    Leaf(Arc<Leaf>),
    First(Vec<Matcher>),
}

impl Matcher {
    fn find(&self, s: &[char]) -> Option<(usize, &[char])> {
        match self {
            Matcher::Leaf(leaf) => leaf.find(s),
            Matcher::First(group) => group.iter().find_map(|m| m.find(s)),
        }
    }
}

fn arity(c: char) -> usize {
    match c as u32 {
        0x2FF2 | 0x2FF3 => 3,
        0x2FFE | 0x2FFF => 1,
        0x2FF0..=0x2FFD => 2,
        _ => 0,
    }
}

enum Ids {
    Complete(usize),
    Incomplete,
    Invalid,
}

fn consume(s: &[char], depth: usize, count: &mut usize) -> Ids {
    if s.is_empty() {
        return Ids::Incomplete;
    }
    if depth == 0 || *count >= 64 {
        return Ids::Invalid;
    }
    *count += 1;
    let mut offset = 1;
    for _ in 0..arity(s[0]) {
        if offset >= s.len() {
            return Ids::Incomplete;
        }
        match consume(&s[offset..], depth - 1, count) {
            Ids::Complete(n) => offset += n,
            other => return other,
        }
    }
    Ids::Complete(offset)
}

/// Length of the next unmatched unit: a complete ideographic description sequence, else one character.
fn unit(s: &[char]) -> usize {
    if arity(s[0]) == 0 {
        return 1;
    }
    match consume(s, 16, &mut 0) {
        Ids::Complete(n) => n,
        _ => 1,
    }
}

fn push(value: &[char], from: &[Span], out: &mut Vec<char>, map: &mut Vec<Span>) {
    out.extend_from_slice(value);
    if value.len() == from.len() {
        map.extend_from_slice(from);
    } else if let (Some(first), Some(last)) = (from.first(), from.last()) {
        map.extend(std::iter::repeat_n((first.0, last.1), value.len()));
    }
}

fn apply(m: &Matcher, text: &[char], spans: &[Span]) -> (Vec<char>, Vec<Span>) {
    let (mut out, mut map) = (
        Vec::with_capacity(text.len()),
        Vec::with_capacity(text.len()),
    );
    let mut i = 0;
    while i < text.len() {
        let n = match m.find(&text[i..]) {
            Some((n, value)) => {
                push(value, &spans[i..i + n], &mut out, &mut map);
                n
            }
            None => {
                let n = unit(&text[i..]);
                push(&text[i..i + n], &spans[i..i + n], &mut out, &mut map);
                n
            }
        };
        i += n;
    }
    (out, map)
}

fn segments(seg: &Matcher, text: &[char]) -> Vec<Range<usize>> {
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < text.len() {
        match seg.find(&text[i..]) {
            Some((n, _)) => {
                if start < i {
                    out.push(start..i);
                }
                out.push(i..i + n);
                i += n;
                start = i;
            }
            None => i += unit(&text[i..]),
        }
    }
    if start < text.len() {
        out.push(start..text.len());
    }
    out
}

pub struct OpenCC {
    normalize: Matcher,
    segment: Matcher,
    chain: Vec<Matcher>,
}

impl OpenCC {
    /// `dir` holds `<Dictionary>.txt` exports. Mirrors the wheel's config with tofu-risk dictionaries on.
    pub fn load(dir: &Path, direction: Direction) -> Result<OpenCC, Error> {
        let read = |name: &str| -> Result<String, Error> {
            let path = dir.join(format!("{name}.txt"));
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()).into())
        };
        OpenCC::from_texts(&read, direction)
    }

    /// The same, reading each dictionary through `read`.
    pub fn from_texts(read: Read, direction: Direction) -> Result<OpenCC, Error> {
        let leaf = |names: &[&str]| Leaf::load(read, names).map(Matcher::Leaf);
        let normalize = leaf(&["CJK_Compatibility_Ideographs"])?;
        Ok(match direction {
            Direction::S2tw => {
                let phrases = Leaf::load(
                    read,
                    &["STPhrases", "STPhrases_GeneratedFromRegionalPhrases"],
                )?;
                OpenCC {
                    normalize,
                    segment: Matcher::Leaf(phrases.clone()),
                    chain: vec![
                        Matcher::First(vec![Matcher::Leaf(phrases), leaf(&["STCharacters"])?]),
                        Matcher::First(vec![leaf(&["TWVariantsPhrases"])?, leaf(&["TWVariants"])?]),
                    ],
                }
            }
            Direction::Tw2s => {
                let phrases = Leaf::load(read, &["TSPhrases"])?;
                OpenCC {
                    normalize,
                    segment: Matcher::Leaf(phrases.clone()),
                    chain: vec![
                        Matcher::First(vec![
                            leaf(&["TWVariantsRevPhrases"])?,
                            leaf(&["TWVariantsRev"])?,
                        ]),
                        Matcher::First(vec![
                            Matcher::Leaf(phrases),
                            leaf(&["TSCharactersExt"])?,
                            leaf(&["TSCharacters"])?,
                        ]),
                    ],
                }
            }
        })
    }

    pub fn convert(&self, text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        self.convert_aligned(&chars).0.into_iter().collect()
    }

    /// Converted characters and, for each, the source character range it came from.
    pub fn convert_aligned(&self, text: &[char]) -> (Vec<char>, Vec<Span>) {
        let identity: Vec<Span> = (0..text.len() as u32).map(|i| (i, i + 1)).collect();
        let (text, spans) = apply(&self.normalize, text, &identity);
        let (mut out, mut map) = (
            Vec::with_capacity(text.len()),
            Vec::with_capacity(text.len()),
        );
        for range in segments(&self.segment, &text) {
            let (mut seg, mut seg_spans) = (text[range.clone()].to_vec(), spans[range].to_vec());
            for stage in &self.chain {
                (seg, seg_spans) = apply(stage, &seg, &seg_spans);
            }
            out.extend(seg);
            map.extend(seg_spans);
        }
        (out, map)
    }
}

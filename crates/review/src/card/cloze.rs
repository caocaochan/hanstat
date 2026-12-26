//! `{{c1::hidden::hint}}`, several at once and inside each other.

use super::occlusion;
use std::fmt::Write;

#[derive(Debug, PartialEq)]
enum Part {
    Text(String),
    Gap(Vec<u32>, Vec<Part>),
}

/// Deeper ones are left as text.
const DEEP: usize = 12;

fn parse(s: &str) -> Vec<Part> {
    // The gaps that are open, outermost first.
    let mut open: Vec<(Vec<u32>, Vec<Part>)> = vec![];
    let mut top: Vec<Part> = vec![];
    fn put(open: &mut [(Vec<u32>, Vec<Part>)], top: &mut Vec<Part>, p: Part) {
        let to = open.last_mut().map_or(top, |o| &mut o.1);
        match (to.last_mut(), p) {
            (Some(Part::Text(t)), Part::Text(more)) => t.push_str(&more),
            (_, p) => to.push(p),
        }
    }
    let mut rest = s;
    // Where the next ones are, counted from the end of the text.
    let mut next: [Option<usize>; 2] = [Some(usize::MAX); 2];
    while !rest.is_empty() {
        for (at, mark) in next.iter_mut().zip(["{{c", "}}"]) {
            if at.is_some_and(|a| a > rest.len()) {
                *at = rest.find(mark).map(|f| rest.len() - f);
            }
        }
        let Some(at) = next.iter().flatten().max().map(|a| rest.len() - a) else {
            break;
        };
        if at > 0 {
            put(&mut open, &mut top, Part::Text(rest[..at].into()));
            rest = &rest[at..];
        }
        if let Some(inner) = rest.strip_prefix("{{c") {
            let digits = inner.find(|c: char| !c.is_ascii_digit() && c != ',');
            let nums: Option<Vec<u32>> = digits
                .filter(|&d| inner[d..].starts_with("::") && open.len() < DEEP)
                .and_then(|d| inner[..d].split(',').map(|n| n.parse().ok()).collect());
            if let (Some(nums), Some(d)) = (nums, digits) {
                open.push((nums, vec![]));
                rest = &inner[d + 2..];
            } else {
                put(&mut open, &mut top, Part::Text("{{c".into()));
                rest = inner;
            }
        } else {
            match open.pop() {
                Some((nums, parts)) => put(&mut open, &mut top, Part::Gap(nums, parts)),
                None => put(&mut open, &mut top, Part::Text("}}".into())),
            }
            rest = &rest[2..];
        }
    }
    put(&mut open, &mut top, Part::Text(rest.into()));
    // Never closed: it stays as it was written.
    while let Some((nums, parts)) = open.pop() {
        let nums: Vec<String> = nums.iter().map(u32::to_string).collect();
        put(
            &mut open,
            &mut top,
            Part::Text(format!("{{{{c{}::", nums.join(","))),
        );
        for p in parts {
            put(&mut open, &mut top, p);
        }
    }
    top
}

/// The hint stands after the last part of a gap: `::hint`.
fn hint(parts: &[Part]) -> (&[Part], &str, &str) {
    if let Some((Part::Text(t), before)) = parts.split_last()
        && let Some((text, hint)) = t.split_once("::")
    {
        return (before, text, hint);
    }
    (parts, "", "")
}

#[derive(Default)]
struct Out {
    html: String,
    /// Inside a formula other marks are needed.
    math: Option<&'static str>,
    any: bool,
}

impl Out {
    fn text(&mut self, t: &str) {
        const MARKS: [(&str, &str); 5] = [
            ("\\(", "\\)"),
            ("\\[", "\\]"),
            ("[$]", "[/$]"),
            ("[$$]", "[/$$]"),
            ("[latex]", "[/latex]"),
        ];
        self.html.push_str(t);
        let mut rest = t;
        while let Some(at) = rest.find(['\\', '[']) {
            rest = &rest[at..];
            let mark = match self.math {
                Some(end) if rest.starts_with(end) => Some((end, None)),
                Some(_) => None,
                None => MARKS
                    .iter()
                    .find(|m| rest.starts_with(m.0))
                    .map(|m| (m.0, Some(m.1))),
            };
            if let Some((mark, next)) = mark {
                self.math = next;
                rest = &rest[mark.len()..];
            } else {
                rest = &rest[1..];
            }
        }
    }

    fn parts(&mut self, parts: &[Part], n: u32, answer: bool) {
        for p in parts {
            match p {
                Part::Text(t) => self.text(t),
                Part::Gap(nums, inner) => self.gap(nums, inner, n, answer),
            }
        }
    }

    fn gap(&mut self, nums: &[u32], inner: &[Part], n: u32, answer: bool) {
        if let [Part::Text(t)] = inner
            && t.starts_with(occlusion::MARK)
        {
            self.any |= nums.contains(&n);
            return;
        }
        let (parts, last, hint) = hint(inner);
        let asked = nums.contains(&n);
        self.any |= asked;
        if !asked {
            self.parts(parts, n, answer);
            return self.text(last);
        }
        let math = self.math.is_some();
        if !answer {
            let hint = super::plain(hint);
            let hint = hint.replace(['&', '<', '"', '{', '}', '\\'], " ");
            let _ = if math {
                let hint = if hint.trim().is_empty() { "…" } else { &hint };
                write!(self.html, "\\yedu{{\\text{{[{hint}]}}}}")
            } else {
                write!(self.html, "<yd-gap hint=\"{hint}\"></yd-gap>")
            };
            return;
        }
        self.html
            .push_str(if math { "\\yedu{" } else { "<yd-open>" });
        self.parts(parts, n, answer);
        self.text(last);
        // A formula that ends inside the gap was opened in it, too.
        self.html.push_str(if math { "}" } else { "</yd-open>" });
    }
}

/// The field with gap `n` closed or open. `None` if it has none.
pub(super) fn show(field: &str, n: u32, answer: bool) -> Option<String> {
    let mut out = Out::default();
    out.parts(&parse(field), n, answer);
    out.any.then_some(out.html)
}

/// Only what is in gap `n`, for typing it.
pub(super) fn only(field: &str, n: u32) -> String {
    fn walk(parts: &[Part], n: u32, inside: bool, out: &mut Vec<String>) {
        for p in parts {
            match p {
                Part::Text(t) if inside => {
                    if let Some(last) = out.last_mut() {
                        last.push_str(t);
                    }
                }
                Part::Text(_) => {}
                Part::Gap(nums, inner) => {
                    let (parts, last, _) = hint(inner);
                    let asked = nums.contains(&n);
                    if asked && !inside {
                        out.push(String::new());
                    }
                    walk(parts, n, inside || asked, out);
                    walk(&[Part::Text(last.into())], n, inside || asked, out);
                }
            }
        }
    }
    let mut out = vec![];
    walk(&parse(field), n, false, &mut out);
    out.join(", ")
}

/// The numbers of the gaps.
pub(crate) fn numbers(field: &str) -> std::collections::BTreeSet<u32> {
    fn walk(parts: &[Part], out: &mut std::collections::BTreeSet<u32>) {
        for p in parts {
            if let Part::Gap(nums, inner) = p {
                out.extend(nums.iter().filter(|n| (1..=500).contains(*n)));
                walk(inner, out);
            }
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(&parse(field), &mut out);
    out
}

/// Each `image-occlusion:` part with the numbers of its card.
pub(crate) fn masks(field: &str) -> Vec<(Vec<u32>, String)> {
    let mut out = vec![];
    for p in parse(field) {
        if let Part::Gap(nums, inner) = p
            && let [Part::Text(t)] = &inner[..]
            && let Some(shape) = t.strip_prefix(occlusion::MARK)
        {
            // A hint is possible here, too.
            let shape = shape.split("::").next().unwrap_or(shape);
            out.push((nums, shape.to_owned()));
        }
    }
    out
}

//! A Yomitan glossary as styled lines for the Android popup: the
//! structured-content subset the phone can draw without HTML (bold, grey
//! text, coloured pills, list numbers, `details` folds), styled by the
//! dictionary's `styles.css` where its rules are simple attribute selectors,
//! then by the desktop's theme colours for the Chinese dictionaries' roles
//! (`src/reader/render.rs`). Follows the desktop's `src/dict/sc.rs` layout:
//! one definition as it is, several short ones on one line, several long
//! ones as a list.

use rustc_hash::FxHashMap;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::HashMap;

/// A theme colour for text, picked on the phone from the reader palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum GlossTone {
    #[default]
    Plain,
    Link,
    Red,
    Yellow,
    Orange,
    Example,
}

/// A pill behind text: the dictionary's own colour, or one of the desktop's
/// theme pills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum GlossPill {
    #[default]
    None,
    /// `GlossSpan::pill_color`.
    Own,
    Simplified,
    Traditional,
    Variant,
    PartOfSpeech,
    Number,
    ExampleLabel,
    Meta,
}

/// A run of text with one look.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct GlossSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// Secondary (grey or faded in the dictionary): the theme's muted colour.
    pub muted: bool,
    pub small: bool,
    pub tone: GlossTone,
    /// The dictionary's own text colour (ARGB), when it is not grey.
    pub color: Option<u32>,
    pub pill: GlossPill,
    /// ARGB, for `GlossPill::Own`.
    pub pill_color: Option<u32>,
    /// Spans with the same non-zero id share one pill.
    pub pill_id: u32,
    /// Cross-reference lookup target for internal Yomitan `?query=...` links.
    pub link: Option<String>,
}

/// One drawn line.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct GlossLine {
    pub spans: Vec<GlossSpan>,
    /// List nesting: each level indents the line.
    pub depth: u32,
    /// "1." or "•" on an item's first line, else empty.
    pub marker: String,
    /// The `details` folds this line sits in, outermost first: shown only
    /// while all of them are open.
    pub folds: Vec<u32>,
    /// Non-zero on a `summary` line: tapping it opens or closes that fold.
    pub summary: u32,
    /// The fold starts open (`details open`).
    pub open: bool,
}

const MAX_LINES: usize = 400;
const MAX_TEXT: usize = 32 * 1024;
const MAX_SHEET: usize = 256 * 1024;

// ---------------------------------------------------------------------------
// The stylesheet subset

#[derive(Clone, Copy, Debug, PartialEq)]
enum Display {
    Block,
    Inline,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    Argb(u32),
    /// Text colour faded (`color-mix(… currentColor …)`, opacity).
    Muted,
    /// Inherit / transparent: no colour of its own.
    Clear,
}

#[derive(Clone, Debug, Default)]
struct Decl {
    display: Option<Display>,
    color: Option<Paint>,
    background: Option<Paint>,
    bold: Option<bool>,
    italic: Option<bool>,
    small: Option<bool>,
    muted: bool,
    list_none: Option<bool>,
    content: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pseudo {
    None,
    Before,
    After,
}

#[derive(Debug)]
struct Rule {
    /// `data-sc-…` attribute names and values, all of which must match.
    conds: Vec<(String, String)>,
    decl: Decl,
}

/// The rules of a dictionary's `styles.css` this renderer understands:
/// selectors made only of `[data-sc-…="…"]` (also inside `:is()`), with
/// `::before`/`::after`; display, colours, weight, style, size, opacity,
/// list markers and `content`. Custom properties are resolved globally.
#[derive(Debug, Default)]
pub(crate) struct Sheet {
    rules: Vec<Rule>,
    /// Rules indexed by `(pseudo as usize)` -> `conds[0].key` -> `conds[0].val` -> rule indices (in source order).
    by_attr: [FxHashMap<String, FxHashMap<String, Vec<usize>>>; 3],
}

impl Sheet {
    pub(crate) fn parse(css: &str) -> Self {
        if css.len() > MAX_SHEET {
            return Self::default();
        }
        let css = strip_comments(css);
        let blocks = top_blocks(&css);
        // Custom properties first, wherever they are declared.
        let mut vars: HashMap<String, String> = HashMap::new();
        for (_, body) in &blocks {
            for (name, value) in declarations(body) {
                if name.starts_with("--") {
                    vars.insert(name, value);
                }
            }
        }
        let mut rules = Vec::new();
        let mut by_attr: [FxHashMap<String, FxHashMap<String, Vec<usize>>>; 3] = Default::default();
        for (selector, body) in &blocks {
            let mut decl = Decl::default();
            let mut any = false;
            for (name, value) in declarations(body) {
                if !name.starts_with("--") {
                    any |= apply(&mut decl, &name, &value, &vars);
                }
            }
            if !any {
                continue;
            }
            for sel in split_selectors(selector) {
                if let Some((conds, pseudo)) = compound(&sel) {
                    let idx = rules.len();
                    let (k0, v0) = &conds[0];
                    by_attr[pseudo as usize]
                        .entry(k0.clone())
                        .or_default()
                        .entry(v0.clone())
                        .or_default()
                        .push(idx);
                    rules.push(Rule {
                        conds,
                        decl: decl.clone(),
                    });
                }
            }
        }
        Self { rules, by_attr }
    }

    fn for_each_matching<'a>(
        &'a self,
        attrs: &[(Cow<'_, str>, &str)],
        pseudo: Pseudo,
        mut f: impl FnMut(&'a Decl),
    ) {
        if attrs.is_empty() {
            return;
        }
        let index = &self.by_attr[pseudo as usize];
        if index.is_empty() {
            return;
        }
        if attrs.len() == 1 {
            let (ak, av) = &attrs[0];
            if let Some(indices) = index.get(ak.as_ref()).and_then(|m| m.get(*av)) {
                for &idx in indices {
                    let r = &self.rules[idx];
                    if r.conds.len() == 1
                        || r.conds[1..]
                            .iter()
                            .all(|(k, v)| k == ak.as_ref() && v == av)
                    {
                        f(&r.decl);
                    }
                }
            }
            return;
        }
        let mut matched: Vec<usize> = Vec::new();
        for (ak, av) in attrs {
            if let Some(indices) = index.get(ak.as_ref()).and_then(|m| m.get(*av)) {
                for &idx in indices {
                    let r = &self.rules[idx];
                    if r.conds.len() == 1
                        || r.conds[1..]
                            .iter()
                            .all(|(k, v)| attrs.iter().any(|(ck, cv)| ck.as_ref() == k && *cv == v))
                    {
                        matched.push(idx);
                    }
                }
            }
        }
        if matched.is_empty() {
            return;
        }
        matched.sort_unstable();
        matched.dedup();
        for idx in matched {
            f(&self.rules[idx].decl);
        }
    }
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find("*/") {
            Some(j) => rest = &rest[i + 2 + j + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Top-level `selector { body }` pairs. At-rules are skipped; a nested rule
/// inside a body is cut off (only the declarations before it are kept).
fn top_blocks(css: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = css.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < b.len() {
        if b[i] == b'{' {
            let selector = css[start..i].trim().to_string();
            let mut depth = 1;
            let body_start = i + 1;
            let mut j = body_start;
            while j < b.len() && depth > 0 {
                match b[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let body_end = if depth == 0 { j - 1 } else { j };
            let mut body = &css[body_start..body_end];
            if let Some(n) = body.find('{') {
                body = &body[..body[..n].rfind(';').map_or(0, |k| k + 1)];
            }
            if !selector.starts_with('@') {
                out.push((selector, body.to_string()));
            }
            i = j;
            start = j;
        } else {
            i += 1;
        }
    }
    out
}

fn declarations(body: &str) -> Vec<(String, String)> {
    body.split(';')
        .filter_map(|d| {
            let (name, value) = d.split_once(':')?;
            let value = value.trim();
            let value = value.strip_suffix("!important").unwrap_or(value).trim();
            Some((name.trim().to_ascii_lowercase(), value.to_string()))
        })
        .filter(|(n, v)| !n.is_empty() && !v.is_empty())
        .collect()
}

/// Splits a selector list at top-level commas and unwraps a whole-selector
/// `:is(…)`.
fn split_selectors(sel: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in sel.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    let mut out = Vec::new();
    for p in parts {
        let p = p.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(inner) = p.strip_prefix(":is(") {
            // `:is(a, b)` optionally followed by a pseudo-element.
            if let Some(close) = inner.rfind(')') {
                let tail = &inner[close + 1..];
                for q in split_selectors(&inner[..close]) {
                    out.push(format!("{q}{tail}"));
                }
            }
        } else {
            out.push(p);
        }
    }
    out
}

/// `[data-sc-a="x"][data-sc-b="y"]::before` → conditions and pseudo. Any
/// other selector (tags, combinators, other pseudo-classes) → `None`.
fn compound(sel: &str) -> Option<(Vec<(String, String)>, Pseudo)> {
    let mut rest = sel.trim();
    let mut pseudo = Pseudo::None;
    for (suffix, p) in [
        ("::before", Pseudo::Before),
        (":before", Pseudo::Before),
        ("::after", Pseudo::After),
        (":after", Pseudo::After),
    ] {
        if let Some(r) = rest.strip_suffix(suffix) {
            rest = r;
            pseudo = p;
            break;
        }
    }
    let mut conds = Vec::new();
    while !rest.is_empty() {
        let inner = rest.strip_prefix('[')?;
        let close = inner.find(']')?;
        let (name, value) = inner[..close].split_once('=')?;
        let name = name.trim().strip_prefix("data-sc-")?;
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
        conds.push((name.to_string(), value.to_string()));
        rest = &inner[close + 1..];
    }
    (!conds.is_empty()).then_some((conds, pseudo))
}

fn resolve<'a>(value: &'a str, vars: &'a HashMap<String, String>, depth: u8) -> Option<&'a str> {
    let v = value.trim();
    if let Some(inner) = v.strip_prefix("var(").and_then(|r| r.strip_suffix(')')) {
        if depth > 4 {
            return None;
        }
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        return match vars.get(name) {
            Some(x) => resolve(x, vars, depth + 1),
            None => fallback.and_then(|f| resolve(f, vars, depth + 1)),
        };
    }
    Some(v)
}

fn paint(value: &str, vars: &HashMap<String, String>) -> Option<Paint> {
    let v = resolve(value, vars, 0)?.to_ascii_lowercase();
    if v == "currentcolor" || v == "transparent" || v == "inherit" || v == "initial" {
        return Some(Paint::Clear);
    }
    if v.starts_with("color-mix(") {
        return v.contains("currentcolor").then_some(Paint::Muted);
    }
    parse_color(&v).map(Paint::Argb)
}

/// One declaration onto `d`; whether it was understood.
fn apply(d: &mut Decl, name: &str, value: &str, vars: &HashMap<String, String>) -> bool {
    let Some(v) = resolve(value, vars, 0) else {
        return false;
    };
    let v = v.to_ascii_lowercase();
    match name {
        "display" => {
            d.display = Some(match v.as_str() {
                "none" => Display::None,
                "inline" | "inline-block" | "inline-flex" | "inline-grid" | "contents" => {
                    Display::Inline
                }
                _ => Display::Block,
            });
        }
        "color" => d.color = paint(&v, vars),
        "background" | "background-color" => {
            d.background = v
                .split_whitespace()
                .find_map(|t| paint(t, vars).filter(|p| *p != Paint::Muted))
                .or_else(|| paint(&v, vars));
        }
        "font-weight" => {
            d.bold = Some(v == "bold" || v == "bolder" || v.parse::<u32>().is_ok_and(|n| n >= 600));
        }
        "font-style" => d.italic = Some(v == "italic" || v == "oblique"),
        "font-size" => d.small = Some(small_size(&Value::String(v))),
        "vertical-align" if v == "super" || v == "sub" => d.small = Some(true),
        "opacity" => d.muted = v.parse::<f32>().is_ok_and(|o| o < 0.85),
        "list-style" | "list-style-type" => {
            d.list_none = Some(v.split_whitespace().any(|t| t == "none"))
        }
        "content" => {
            let t = v.trim();
            if t.len() >= 2 && (t.starts_with('"') || t.starts_with('\'')) {
                // The original case, not the lowered one.
                let raw = resolve(value, vars, 0).unwrap_or("").trim();
                d.content = Some(raw[1..raw.len() - 1].to_string());
            } else {
                return false;
            }
        }
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------------------
// The desktop's theme overrides (`src/reader/render.rs`): the Chinese
// dictionaries' hard-coded dark chips and text colours become theme colours.

#[derive(Clone, Copy, Default)]
struct Role {
    pill: Option<GlossPill>,
    tone: Option<GlossTone>,
    muted: bool,
    small: bool,
}

fn role(key: &str, value: &str) -> Role {
    let pill = |p| Role {
        pill: Some(p),
        ..Role::default()
    };
    let tone = |t| Role {
        tone: Some(t),
        ..Role::default()
    };
    // Roles named the same way by several dictionary families.
    match value {
        "simplified-term" | "place-simplified" => return pill(GlossPill::Simplified),
        "traditional-term" | "place-traditional" => return pill(GlossPill::Traditional),
        "variant-term" => return pill(GlossPill::Variant),
        "sense-number" => return pill(GlossPill::Number),
        _ => {}
    }
    match (key, value) {
        ("guifan" | "hanyu7", "simp") => pill(GlossPill::Simplified),
        ("guifan" | "hanyu7", "trad") => pill(GlossPill::Traditional),
        ("guifan", "x-gram" | "x-g" | "x-m") | ("hanyu7", "ps") | ("moedict", "pos-label") => {
            pill(GlossPill::PartOfSpeech)
        }
        ("guifan", "dd") | ("hanyu7", "ex") | ("moedict", "definition-entry-example-content") => {
            tone(GlossTone::Example)
        }
        ("moedict", "definition-entry-example-label") => pill(GlossPill::ExampleLabel),
        (
            "moedict",
            "alt-reading-parent"
            | "mainland-reading-parent"
            | "word-belong-parent"
            | "sound-belong-parent"
            | "synonyms-parent"
            | "antonyms-parent"
            | "other-readings-parent",
        ) => pill(GlossPill::Meta),
        ("moedict", "synonyms-label") => tone(GlossTone::Link),
        ("moedict", "antonyms-label") => tone(GlossTone::Red),
        ("moedict", "other-readings-label" | "alt-reading-content") => tone(GlossTone::Yellow),
        (
            "moedict",
            "alt-reading-label"
            | "mainland-reading-label"
            | "word-belong-label"
            | "sound-belong-label",
        ) => Role {
            muted: true,
            ..Role::default()
        },
        ("cccedict", "headword") => Role {
            muted: true,
            small: true,
            ..Role::default()
        },
        _ => Role::default(),
    }
}

// ---------------------------------------------------------------------------
// The walk

#[derive(Clone, Copy, Default)]
struct Look {
    bold: bool,
    italic: bool,
    muted: bool,
    small: bool,
    tone: GlossTone,
    color: Option<u32>,
    pill: GlossPill,
    pill_color: Option<u32>,
    pill_id: u32,
}

struct ListLevel {
    ordered: bool,
    plain: bool,
    next: u32,
}

#[derive(Default)]
struct Walker<'s> {
    sheet: Option<&'s Sheet>,
    out: Vec<GlossLine>,
    cur: Vec<GlossSpan>,
    lists: Vec<ListLevel>,
    folds: Vec<u32>,
    next_fold: u32,
    next_pill: u32,
    /// The current item's marker, for its first non-empty line.
    marker: Option<String>,
    summary: u32,
    open: bool,
    text_len: usize,
    current_link: Option<String>,
}

impl Walker<'_> {
    fn full(&self) -> bool {
        self.out.len() >= MAX_LINES || self.text_len >= MAX_TEXT
    }

    fn text(&mut self, s: &str, look: Look) {
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                self.flush();
            }
            if part.is_empty() || self.full() {
                continue;
            }
            self.text_len += part.len();
            let span = GlossSpan {
                text: part.to_string(),
                bold: look.bold,
                italic: look.italic,
                muted: look.muted,
                small: look.small,
                tone: look.tone,
                color: look.color,
                pill: look.pill,
                pill_color: look.pill_color,
                pill_id: look.pill_id,
                link: self.current_link.clone(),
            };
            match self.cur.last_mut() {
                Some(last) if same_look(last, &span) => last.text.push_str(part),
                _ => self.cur.push(span),
            }
        }
    }

    /// Ends the current line, if it has any text.
    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.cur);
        for s in &mut spans {
            if let Cow::Owned(squeezed) = squeeze(&s.text) {
                s.text = squeezed;
            }
        }
        // Trim the line's ends, but not inside a pill.
        if let Some(first) = spans.first_mut().filter(|s| s.pill == GlossPill::None) {
            first.text = first.text.trim_start().to_string();
        }
        if let Some(last) = spans.last_mut().filter(|s| s.pill == GlossPill::None) {
            last.text = last.text.trim_end().to_string();
        }
        spans.retain(|s| !s.text.is_empty());
        if spans.iter().all(|s| s.text.trim().is_empty()) || self.out.len() >= MAX_LINES {
            return;
        }
        let line = GlossLine {
            spans,
            depth: self.lists.len() as u32,
            marker: self.marker.take().unwrap_or_default(),
            folds: self.folds.clone(),
            summary: std::mem::take(&mut self.summary),
            open: std::mem::take(&mut self.open),
        };
        // Some dictionaries repeat a line (a form and its variant).
        if self.out.last() != Some(&line) {
            self.out.push(line);
        }
    }

    fn node(&mut self, v: &Value, look: Look) {
        if self.full() {
            return;
        }
        match v {
            Value::String(s) => self.text(s, look),
            Value::Array(a) => a.iter().for_each(|x| self.node(x, look)),
            Value::Object(o) => self.element(o, look),
            _ => {}
        }
    }

    /// The element's look and display: inherited, then the stylesheet,
    /// then its own `style`, then the desktop's theme roles.
    fn style(
        &mut self,
        o: &Map<String, Value>,
        tag: &str,
        attrs: &[(Cow<'_, str>, &str)],
        mut look: Look,
    ) -> (Look, Option<Display>, Option<bool>) {
        let mut display = None;
        let mut list_none = None;
        if let Some(sheet) = self.sheet {
            let next_pill = &mut self.next_pill;
            sheet.for_each_matching(attrs, Pseudo::None, |d| {
                display = d.display.or(display);
                list_none = d.list_none.or(list_none);
                look = paint_look_with_pill(next_pill, look, d, tag, display);
            });
        }
        if let Some(st) = o.get("style").and_then(Value::as_object) {
            let mut d = Decl::default();
            let none = HashMap::new();
            for (k, v) in st {
                match v {
                    Value::String(s) => {
                        apply(&mut d, &kebab(k), s, &none);
                    }
                    Value::Number(n) => {
                        let value = format!("{n}em");
                        apply(&mut d, &kebab(k), &value, &none);
                    }
                    _ => continue,
                };
            }
            display = d.display.or(display);
            list_none = d.list_none.or(list_none);
            look = paint_look_with_pill(&mut self.next_pill, look, &d, tag, display);
        }
        if tag == "a"
            && o.get("href")
                .and_then(Value::as_str)
                .and_then(parse_yomitan_query_href)
                .is_some()
        {
            look.tone = GlossTone::Link;
            look.color = None;
            look.muted = false;
        }
        for (k, v) in attrs {
            let r = role(k.as_ref(), v);
            if let Some(p) = r.pill {
                self.next_pill += 1;
                look.pill = p;
                look.pill_color = None;
                look.pill_id = self.next_pill;
                look.color = None;
                look.muted = false;
                look.tone = GlossTone::Plain;
                // The desktop draws the headword forms nearly full size.
                look.small = !matches!(
                    p,
                    GlossPill::Simplified | GlossPill::Traditional | GlossPill::Variant
                );
            }
            if let Some(t) = r.tone {
                look.tone = t;
                look.color = None;
                look.muted = false;
            }
            if r.muted {
                look.muted = true;
                look.color = None;
                look.tone = GlossTone::Plain;
            }
            look.small |= r.small;
        }
        (look, display, list_none)
    }

    fn pseudo(&mut self, attrs: &[(Cow<'_, str>, &str)], which: Pseudo, mut look: Look) {
        let Some(sheet) = self.sheet else { return };
        let mut content: Option<&str> = None;
        let next_pill = &mut self.next_pill;
        sheet.for_each_matching(attrs, which, |d| {
            look = paint_look_with_pill(next_pill, look, d, "span", None);
            if let Some(c) = d.content.as_deref() {
                content = Some(c);
            }
        });
        if let Some(c) = content.filter(|c| !c.is_empty()) {
            self.text(c, look);
        }
    }

    fn element(&mut self, o: &Map<String, Value>, look: Look) {
        match o.get("type").and_then(Value::as_str) {
            Some("image") => return,
            Some("text") => {
                if let Some(t) = o.get("text").and_then(Value::as_str) {
                    self.text(t, look);
                }
                return;
            }
            _ => {}
        }
        let tag = o.get("tag").and_then(Value::as_str).unwrap_or("");
        let content = o.get("content");
        match tag {
            "rt" | "rp" | "img" => return,
            "br" => return self.flush(),
            _ => {}
        }
        let attrs: Vec<(Cow<'_, str>, &str)> = o
            .get("data")
            .and_then(Value::as_object)
            .map(|d| {
                d.iter()
                    .filter_map(|(k, v)| Some((kebab(k), v.as_str()?)))
                    .collect()
            })
            .unwrap_or_default();
        let (look, display, list_none) = self.style(o, tag, &attrs, look);
        if display == Some(Display::None) {
            return;
        }
        let block = match display {
            Some(d) => d == Display::Block,
            None => matches!(
                tag,
                "div"
                    | "p"
                    | "tr"
                    | "table"
                    | "thead"
                    | "tbody"
                    | "tfoot"
                    | "summary"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "blockquote"
            ),
        };
        let saved_link = if tag == "a" {
            o.get("href")
                .and_then(Value::as_str)
                .and_then(parse_yomitan_query_href)
                .map(|query| self.current_link.replace(query))
        } else {
            None
        };
        match tag {
            "ul" | "ol" => {
                self.flush();
                self.lists.push(ListLevel {
                    ordered: tag == "ol",
                    plain: list_none.unwrap_or(false),
                    next: 1,
                });
                self.inner(content, &attrs, look);
                self.flush();
                self.lists.pop();
            }
            "li" => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    _ if list_none == Some(true) => String::new(),
                    Some(l) if l.plain => String::new(),
                    Some(l) if l.ordered => {
                        l.next += 1;
                        format!("{}.", l.next - 1)
                    }
                    Some(_) => "•".to_string(),
                    None => String::new(),
                };
                self.marker = Some(marker);
                self.inner(content, &attrs, look);
                self.flush();
                self.marker = None;
            }
            "details" => {
                self.flush();
                self.next_fold += 1;
                let id = self.next_fold;
                let open = o.get("open").and_then(Value::as_bool).unwrap_or(false);
                let items: Vec<&Value> = match content {
                    Some(Value::Array(a)) => a.iter().collect(),
                    Some(v) => vec![v],
                    None => Vec::new(),
                };
                for it in items {
                    if it.get("tag").and_then(Value::as_str) == Some("summary") {
                        self.summary = id;
                        self.open = open;
                        self.node(it, look);
                        self.flush();
                        // An empty summary gives no line to tap.
                        if self.summary == id {
                            self.summary = 0;
                            self.open = false;
                        }
                    } else {
                        self.folds.push(id);
                        self.node(it, look);
                        self.flush();
                        self.folds.pop();
                    }
                }
            }
            "td" | "th" => {
                if !self.cur.is_empty() {
                    self.text(" ", Look::default());
                }
                self.inner(content, &attrs, look);
            }
            _ if block => {
                self.flush();
                self.inner(content, &attrs, look);
                self.flush();
            }
            _ => self.inner(content, &attrs, look),
        }
        if let Some(prev) = saved_link {
            self.current_link = prev;
        }
    }

    /// `::before`, the content, `::after`.
    fn inner(&mut self, content: Option<&Value>, attrs: &[(Cow<'_, str>, &str)], look: Look) {
        if !attrs.is_empty() {
            self.pseudo(attrs, Pseudo::Before, look);
        }
        if let Some(c) = content {
            self.node(c, look);
        }
        if !attrs.is_empty() {
            self.pseudo(attrs, Pseudo::After, look);
        }
    }
}

fn paint_look_with_pill(
    next_pill: &mut u32,
    mut look: Look,
    d: &Decl,
    tag: &str,
    display: Option<Display>,
) -> Look {
    if let Some(b) = d.bold {
        look.bold = b;
    }
    if let Some(i) = d.italic {
        look.italic = i;
    }
    if let Some(s) = d.small {
        look.small = s;
    }
    if d.muted && look.pill == GlossPill::None {
        look.muted = true;
        look.color = None;
    }
    // A background is a pill on inline content only.
    let inline = match display {
        Some(Display::Inline) => true,
        Some(_) => false,
        None => !matches!(
            tag,
            "div" | "p" | "li" | "ul" | "ol" | "table" | "tr" | "details" | "summary"
        ),
    };
    if inline && let Some(Paint::Argb(bg)) = d.background {
        *next_pill += 1;
        look.pill = GlossPill::Own;
        look.pill_color = Some(bg);
        look.pill_id = *next_pill;
        look.small = true;
        look.muted = false;
        look.color = None;
        look.tone = GlossTone::Plain;
    }
    match d.color {
        Some(Paint::Muted) => {
            look.muted = true;
            look.color = None;
            look.tone = GlossTone::Plain;
        }
        Some(Paint::Clear) => look.color = None,
        Some(Paint::Argb(c)) if look.pill == GlossPill::Own => look.color = Some(c),
        Some(Paint::Argb(c)) if grey(c) => {
            look.muted = true;
            look.color = None;
            look.tone = GlossTone::Plain;
        }
        // Near-white or near-black text without a pill would vanish
        // on one of the themes: keep the theme's ink.
        Some(Paint::Argb(c)) if achromatic(c) => look.color = None,
        Some(Paint::Argb(c)) => {
            look.color = Some(c);
            look.muted = false;
            look.tone = GlossTone::Plain;
        }
        None => {}
    }
    look
}

fn kebab(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| b.is_ascii_uppercase()) {
        return Cow::Borrowed(s);
    }
    let mut o = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            o.push('-');
            o.push(c.to_ascii_lowercase());
        } else {
            o.push(c);
        }
    }
    Cow::Owned(o)
}

fn same_look(a: &GlossSpan, b: &GlossSpan) -> bool {
    a.bold == b.bold
        && a.italic == b.italic
        && a.muted == b.muted
        && a.small == b.small
        && a.tone == b.tone
        && a.color == b.color
        && a.pill == b.pill
        && a.pill_color == b.pill_color
        && a.pill_id == b.pill_id
        && a.link == b.link
}

/// Extract the percent-decoded `query` term from a Yomitan internal link such as
/// `?query=%E8%AF%B4&wildcards=off`. External URLs return `None`.
fn parse_yomitan_query_href(href: &str) -> Option<String> {
    let qs = href.trim().strip_prefix('?')?;
    for pair in qs.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == "query" {
            let decoded = percent_decode_query(v);
            let trimmed = decoded.trim();
            if !trimmed.is_empty() && trimmed.chars().count() <= 64 {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn percent_decode_query(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn squeeze(s: &str) -> Cow<'_, str> {
    let b = s.as_bytes();
    let mut needs = false;
    let mut prev_space = false;
    for &c in b {
        if c == b'\t' || c == b'\r' {
            needs = true;
            break;
        }
        if c == b' ' {
            if prev_space {
                needs = true;
                break;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
    }
    if !needs {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' || c == '\r' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    Cow::Owned(out)
}

fn small_size(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_f64().is_some_and(|f| f < 0.95),
        Value::String(s) => {
            let s = s.trim();
            if matches!(s, "small" | "smaller" | "x-small" | "xx-small") {
                return true;
            }
            if let Some(n) = s.strip_suffix("rem").or_else(|| s.strip_suffix("em")) {
                return n.trim().parse::<f64>().is_ok_and(|f| f < 0.95);
            }
            if let Some(n) = s.strip_suffix('%') {
                return n.trim().parse::<f64>().is_ok_and(|f| f < 95.0);
            }
            false
        }
        _ => false,
    }
}

fn channels(argb: u32) -> (u32, u32, u32) {
    ((argb >> 16) & 0xff, (argb >> 8) & 0xff, argb & 0xff)
}

fn achromatic(argb: u32) -> bool {
    let (r, g, b) = channels(argb);
    r.max(g).max(b) - r.min(g).min(b) < 24
}

/// A mid grey: the dictionary's way of saying "secondary".
fn grey(argb: u32) -> bool {
    let (r, g, b) = channels(argb);
    let v = r.max(g).max(b);
    achromatic(argb) && (0x40..=0xd0).contains(&v)
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(…)`, `rgba(…)` and the
/// common names, as ARGB.
fn parse_color(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let full = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
            6 | 8 => hex.to_string(),
            _ => return None,
        };
        let v = u32::from_str_radix(&full, 16).ok()?;
        return Some(if full.len() == 8 {
            (v & 0xff) << 24 | v >> 8
        } else {
            0xff00_0000 | v
        });
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<f64> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .filter_map(|p| {
                let p = p.trim();
                match p.strip_suffix('%') {
                    Some(n) => n.parse::<f64>().ok().map(|f| f / 100.0),
                    None => p.parse::<f64>().ok(),
                }
            })
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let c = |f: f64| f.clamp(0.0, 255.0) as u32;
        let a = parts
            .get(3)
            .map_or(255, |a| (a.clamp(0.0, 1.0) * 255.0).round() as u32);
        return Some(a << 24 | c(parts[0]) << 16 | c(parts[1]) << 8 | c(parts[2]));
    }
    let rgb = match s.as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "gray" | "grey" => 0x808080,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "dimgray" | "dimgrey" => 0x696969,
        "silver" => 0xc0c0c0,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "red" => 0xff0000,
        "darkred" => 0x8b0000,
        "green" => 0x008000,
        "darkgreen" => 0x006400,
        "blue" => 0x0000ff,
        "darkblue" => 0x00008b,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "orange" => 0xffa500,
        "brown" => 0xa52a2a,
        "teal" => 0x008080,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        _ => return None,
    };
    Some(0xff00_0000 | rgb)
}

fn short(v: &Value) -> bool {
    match v {
        Value::String(s) => s.chars().count() <= 60,
        Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("text") => o
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|s| s.chars().count() <= 60),
        _ => false,
    }
}

/// The glossary array (raw JSON) as styled lines + plain text lines, parsed in a single JSON pass.
pub(crate) fn gloss_lines_with_plain(
    raw_json: &[u8],
    sheet: Option<&Sheet>,
) -> (Vec<GlossLine>, Vec<String>) {
    let Ok(v) = serde_json::from_slice::<Value>(raw_json) else {
        return (Vec::new(), Vec::new());
    };
    let lines = gloss_lines_from_value(&v, sheet);
    let plain = plain_from_value(&v);
    (lines, plain)
}

fn plain_from_value(v: &Value) -> Vec<String> {
    let mut buf = String::with_capacity(256);
    fn walk(v: &Value, buf: &mut String, cap: usize) {
        if buf.len() >= cap {
            return;
        }
        match v {
            Value::String(s) => {
                if !s.is_empty() {
                    buf.push_str(s);
                }
            }
            Value::Array(a) => {
                for x in a {
                    if !x.is_array() {
                        walk(x, buf, cap);
                        if !buf.ends_with('\n') && !buf.is_empty() {
                            buf.push('\n');
                        }
                    }
                }
            }
            Value::Object(o) => {
                if o.get("type").and_then(Value::as_str) == Some("image") {
                    return;
                }
                if let Some(t) = o.get("text").and_then(Value::as_str) {
                    buf.push_str(t);
                    return;
                }
                let tag = o.get("tag").and_then(Value::as_str).unwrap_or("");
                if matches!(tag, "rt" | "rp" | "img") {
                    return;
                }
                if tag == "br" {
                    buf.push('\n');
                    return;
                }
                let block = matches!(
                    tag,
                    "div" | "p" | "li" | "tr" | "table" | "details" | "summary"
                );
                if block && !buf.ends_with('\n') && !buf.is_empty() {
                    buf.push('\n');
                }
                if let Some(c) = o.get("content") {
                    walk(c, buf, cap);
                }
                if block && !buf.ends_with('\n') && !buf.is_empty() {
                    buf.push('\n');
                }
            }
            _ => {}
        }
    }
    walk(v, &mut buf, 16 * 1024);
    let mut out = Vec::new();
    for line in buf.lines() {
        let t = line.trim();
        if !t.is_empty() && !out.iter().any(|l: &String| l == t) {
            out.push(t.to_string());
        }
    }
    out
}

/// The glossary array (raw JSON) as lines, styled by the dictionary's
/// stylesheet. Empty when it does not parse.
pub(crate) fn gloss_lines(raw_json: &[u8], sheet: Option<&Sheet>) -> Vec<GlossLine> {
    let Ok(v) = serde_json::from_slice::<Value>(raw_json) else {
        return Vec::new();
    };
    gloss_lines_from_value(&v, sheet)
}

fn gloss_lines_from_value(v: &Value, sheet: Option<&Sheet>) -> Vec<GlossLine> {
    let items: Vec<&Value> = match v {
        // Deinflection entries (arrays) are not shown.
        Value::Array(a) => a.iter().filter(|x| !x.is_array()).collect(),
        other => vec![other],
    };
    let mut w = Walker {
        sheet,
        ..Walker::default()
    };
    if items.len() > 1 && items.iter().all(|v| short(v)) {
        for (i, it) in items.iter().enumerate() {
            if i > 0 {
                w.text(
                    "; ",
                    Look {
                        muted: true,
                        ..Look::default()
                    },
                );
            }
            w.node(it, Look::default());
        }
        w.flush();
    } else if items.len() > 1 {
        w.lists.push(ListLevel {
            ordered: false,
            plain: false,
            next: 1,
        });
        for it in items {
            w.marker = Some("•".to_string());
            w.node(it, Look::default());
            w.flush();
            w.marker = None;
        }
        w.lists.pop();
    } else if let Some(it) = items.first() {
        w.node(it, Look::default());
        w.flush();
    }
    let mut out = w.out;
    // A fold with nothing left in it (images only) loses its summary.
    let filled: std::collections::HashSet<u32> =
        out.iter().flat_map(|l| l.folds.iter().copied()).collect();
    out.retain(|l| l.summary == 0 || filled.contains(&l.summary));
    out
}

/// The forms in a `【繁・简】` headword line (CC-CEDICT), if `text` is one.
pub(crate) fn bracket_forms(text: &str) -> Option<Vec<String>> {
    let inner = text.trim().strip_prefix('【')?.strip_suffix('】')?;
    if inner.is_empty() || inner.contains(['【', '】']) {
        return None;
    }
    Some(
        inner
            .split(['・', '·', '•', '･', '‧', '|', '｜'])
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// Whether a raw glossary may name its headword's forms in pills (cheap,
/// before walking it): the attribute values `role` turns into form pills.
pub(crate) fn may_have_form_pills(raw_json: &[u8]) -> bool {
    const MARKS: [&[u8]; 4] = [b"simplified", b"traditional", b"\"simp\"", b"\"trad\""];
    MARKS
        .iter()
        .any(|m| raw_json.windows(m.len()).any(|w| w == *m))
}

/// Takes the headword's forms out of the first line, which the popup shows
/// under the headword instead: CC-CEDICT's `【繁・简】` line, and the
/// Simplified / Traditional pills other dictionaries open with (other
/// pills on that line stay). A line left empty goes.
pub(crate) fn take_forms(lines: &mut Vec<GlossLine>) -> Vec<String> {
    let mut forms = Vec::new();
    let Some(first) = lines.first_mut() else {
        return forms;
    };
    let text: String = first.spans.iter().map(|s| s.text.as_str()).collect();
    if let Some(found) = bracket_forms(&text) {
        lines.remove(0);
        return found;
    }
    first.spans.retain(|s| {
        if matches!(s.pill, GlossPill::Simplified | GlossPill::Traditional) {
            // A homograph number in the pill (乎²) is not a form.
            if !s.small {
                forms.push(s.text.trim().to_string());
            }
            false
        } else {
            true
        }
    });
    if !forms.is_empty() && first.spans.iter().all(|s| s.text.trim().is_empty()) {
        lines.remove(0);
    }
    forms.retain(|f| !f.is_empty());
    forms
}

/// The lines shown while every fold is in its first state (closed unless
/// the dictionary opens it), and whether that is all of them.
pub(crate) fn shown_lines(lines: Vec<GlossLine>) -> (Vec<GlossLine>, bool) {
    let open: std::collections::HashMap<u32, bool> = lines
        .iter()
        .filter(|l| l.summary != 0)
        .map(|l| (l.summary, l.open))
        .collect();
    let total = lines.len();
    let shown: Vec<GlossLine> = lines
        .into_iter()
        .filter(|l| l.folds.iter().all(|f| open.get(f).copied().unwrap_or(true)))
        .collect();
    let all = shown.len() == total;
    (shown, all)
}

/// Plain text lines (old stores) as lines.
pub(crate) fn plain_lines(lines: &[String]) -> Vec<GlossLine> {
    lines
        .iter()
        .map(|l| GlossLine {
            spans: vec![GlossSpan {
                text: l.clone(),
                ..GlossSpan::default()
            }],
            depth: u32::from(lines.len() > 1),
            marker: if lines.len() > 1 {
                "•".into()
            } else {
                String::new()
            },
            ..GlossLine::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(l: &GlossLine) -> String {
        l.spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn krdict_entry() {
        let j = r##"[{"type":"structured-content","content":[
            {"tag":"div","content":[{"tag":"span","content":["산",{"tag":"span","content":"¹","style":{"fontSize":"0.7em"}}],"style":{"fontWeight":"bold"}},
                {"tag":"span","content":"(山)","style":{"color":"#808080"}}," ",
                {"tag":"span","content":"명사","style":{"fontSize":"0.78em","color":"#fff","backgroundColor":"#4b5563"}}]},
            {"tag":"ol","content":{"tag":"li","content":[
                {"tag":"div","content":"mountain"},
                {"tag":"div","content":"평평한 땅.","style":{"color":"#808080"}},
                {"tag":"details","content":[{"tag":"summary","content":"용례"},
                    {"tag":"ul","content":[{"tag":"li","content":[{"tag":"span","content":"구","style":{"color":"#808080"}}," ",{"tag":"span","content":"눈 덮인 산."}]}]}]}]}}]}]"##;
        let lines = gloss_lines(j.as_bytes(), None);
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(
            texts,
            [
                "산¹(山) 명사",
                "mountain",
                "평평한 땅.",
                "용례",
                "구 눈 덮인 산."
            ]
        );
        let head = &lines[0];
        assert!(head.spans[0].bold && !head.spans[0].small);
        assert!(
            head.spans[1].bold && head.spans[1].small,
            "the homonym number"
        );
        assert!(head.spans[2].muted);
        let badge = head.spans.iter().find(|s| s.text == "명사").unwrap();
        assert_eq!(
            (badge.pill, badge.pill_color),
            (GlossPill::Own, Some(0xff4b5563))
        );
        assert_eq!(badge.color, Some(0xffffffff));
        assert_ne!(badge.pill_id, 0);
        assert_eq!(
            (lines[1].marker.as_str(), lines[1].depth),
            ("1.", 1),
            "number on the first line"
        );
        assert_eq!(lines[2].marker, "");
        assert!(lines[2].spans[0].muted);
        assert_eq!((lines[3].summary, lines[3].folds.len()), (1, 0));
        assert!(!lines[3].open);
        assert_eq!(
            (
                lines[4].folds.as_slice(),
                lines[4].marker.as_str(),
                lines[4].depth
            ),
            (&[1][..], "•", 2)
        );
    }

    #[test]
    fn plain_definitions_follow_desktop_layout() {
        let short = gloss_lines(br#"["to pass", "to cross"]"#, None);
        assert_eq!(short.len(), 1);
        assert_eq!(text(&short[0]), "to pass; to cross");
        assert!(short[0].spans[1].muted, "the separator");
        let long = "x".repeat(70);
        let list = gloss_lines(format!(r#"["a", "{long}"]"#).as_bytes(), None);
        assert_eq!(
            list.iter().map(|l| l.marker.as_str()).collect::<Vec<_>>(),
            ["•", "•"]
        );
        let one = gloss_lines(br#"["just one"]"#, None);
        assert_eq!(
            (one.len(), one[0].marker.as_str(), one[0].depth),
            (1, "", 0)
        );
    }

    #[test]
    fn glossary_cross_reference_links_extract_query_only() {
        let j = r#"[{"type":"structured-content","content":["see ",
            {"tag":"a","href":"?query=%E8%AF%B4&wildcards=off","content":"说"},
            " or ",
            {"tag":"a","href":"https://example.org","content":"site"}]}]"#;
        let lines = gloss_lines(j.as_bytes(), None);
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].link, None);
        assert_eq!(spans[1].text, "说");
        assert_eq!(spans[1].tone, GlossTone::Link);
        assert_eq!(spans[1].link.as_deref(), Some("说"));
        assert_eq!(spans[2].link, None);
        assert_eq!(spans[2].tone, GlossTone::Plain);
    }

    #[test]
    fn colours() {
        assert_eq!(parse_color("#808080"), Some(0xff808080));
        assert_eq!(parse_color("#abc"), Some(0xffaabbcc));
        assert_eq!(parse_color("rgb(10, 20, 30)"), Some(0xff0a141e));
        assert!(grey(0xff808080) && grey(0xff999999) && !grey(0xffffffff) && !grey(0xffc62828));
        assert_eq!(parse_color("bogus"), None);
        assert_eq!(parse_color("rgba(128, 128, 128, 0.16)"), Some(0x29808080));
        assert_eq!(parse_color("#11223380"), Some(0x80112233));
    }

    /// guifan-style markup: everything a span, the layout in `styles.css`.
    #[test]
    fn stylesheet_layout_and_theme_roles() {
        let css = r#"
/* comment */
[data-sc-guifan="simp"] { display: inline-block; background: #111; color: #257de4; }
:is([data-sc-guifan="x-gram"], [data-sc-guifan="x-g"]) { display: inline-block; background: #111; color: white; }
[data-sc-guifan="dt"] { display: block; }
[data-sc-guifan="dd"] { display: block; color: #588484; }
[data-sc-guifan="dd"]:before { content: "▸"; color: #c0463c; font-weight: bold; }
[data-sc-reading-tag="zhuyin"] { display: none; }
[data-sc-x="own"] { background: var(--tint); }
[data-sc-x="faded"] { color: color-mix(in srgb, currentColor 68%, transparent); }
[data-sc-x="nest"] { display: block; [data-sc-x="inner"] { color: red; } }
@media (max-width: 10px) { [data-sc-x="own"] { display: none; } }
div > [data-sc-x="own"] { display: none; }
[data-sc-x="ent"] { --tint: rgba(128, 128, 128, 0.16); }
"#;
        let sheet = Sheet::parse(css);
        let j = r#"[{"type":"structured-content","content":{"tag":"span","content":[
            {"tag":"span","content":"一级","data":{"guifan":"simp"}},
            {"tag":"span","content":"yī","data":{"readingTag":"zhuyin"}},
            {"tag":"span","content":["①",{"tag":"span","content":"名","data":{"guifan":"x-gram"}},"某一个级别。"],"data":{"guifan":"dt"}},
            {"tag":"span","content":"省一级","data":{"guifan":"dd"}},
            {"tag":"span","content":["a",{"tag":"span","content":"b","data":{"x":"own"}},{"tag":"span","content":"c","data":{"x":"faded"}}],"data":{"guifan":"dt"}}]}}]"#;
        let lines = gloss_lines(j.as_bytes(), Some(&sheet));
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(texts, ["一级", "①名某一个级别。", "▸省一级", "abc"]);
        assert_eq!(
            lines[0].spans[0].pill,
            GlossPill::Simplified,
            "the theme's pill, not #111"
        );
        assert_eq!(lines[0].spans[0].color, None);
        assert_eq!(lines[1].spans[1].pill, GlossPill::PartOfSpeech);
        assert_eq!(
            lines[2].spans[0].color,
            Some(0xffc0463c),
            "::before keeps its colour"
        );
        assert_eq!(lines[2].spans[1].tone, GlossTone::Example);
        let own = &lines[3].spans[1];
        assert_eq!(
            (own.pill, own.pill_color),
            (GlossPill::Own, Some(0x29808080)),
            "var() resolved"
        );
        assert!(lines[3].spans[2].muted);
        assert!(
            sheet.rules.iter().all(|r| r.conds[0].1 != "inner"),
            "nested rules dropped"
        );
        assert_eq!(
            sheet.rules.iter().filter(|r| r.conds[0].1 == "own").count(),
            1,
            "only the plain rule"
        );
    }

    #[test]
    fn headword_forms_leave_the_glossary() {
        let span = |text: &str, pill: GlossPill| GlossSpan {
            text: text.into(),
            pill,
            ..GlossSpan::default()
        };
        let line = |spans: Vec<GlossSpan>| GlossLine {
            spans,
            ..GlossLine::default()
        };
        let mut cedict = vec![
            line(vec![span("【11區・11区】", GlossPill::None)]),
            line(vec![span("Japan", GlossPill::None)]),
        ];
        assert_eq!(take_forms(&mut cedict), ["11區", "11区"]);
        assert_eq!(bracket_forms("【與•与】").unwrap(), ["與", "与"]);
        assert_eq!(cedict.len(), 1);
        let mut moe = vec![
            line(vec![
                span("一見鍾情", GlossPill::Traditional),
                span("一见钟情", GlossPill::Simplified),
                span("大陸音讀", GlossPill::Meta),
            ]),
            line(vec![span("definition", GlossPill::None)]),
        ];
        assert_eq!(take_forms(&mut moe), ["一見鍾情", "一见钟情"]);
        assert_eq!(moe.len(), 2, "the Meta pill keeps its line");
        assert_eq!(moe[0].spans.len(), 1);
        let mut guifan = vec![
            line(vec![span("AB制", GlossPill::Simplified)]),
            line(vec![span("definition", GlossPill::None)]),
        ];
        assert_eq!(take_forms(&mut guifan), ["AB制"]);
        assert_eq!(guifan.len(), 1);
        // A homograph number in the pill (乌²) goes with it, not as a form.
        let mut numbered = vec![line(vec![
            span("乌", GlossPill::Simplified),
            GlossSpan {
                small: true,
                ..span("2", GlossPill::Simplified)
            },
            span("烏", GlossPill::Traditional),
        ])];
        assert_eq!(take_forms(&mut numbered), ["乌", "烏"]);
        assert!(numbered.is_empty());
        let mut plain = vec![line(vec![span("【see】 below", GlossPill::None)])];
        assert!(take_forms(&mut plain).is_empty());
        assert_eq!(plain.len(), 1);
        assert!(may_have_form_pills(br#"{"data":{"guifan":"simp"}}"#));
        assert!(!may_have_form_pills(br#"["plain"]"#));
    }

    #[test]
    fn shown_lines_leave_out_closed_folds() {
        let line = |text: &str, folds: Vec<u32>, summary: u32, open: bool| GlossLine {
            spans: vec![GlossSpan {
                text: text.into(),
                ..GlossSpan::default()
            }],
            folds,
            summary,
            open,
            ..GlossLine::default()
        };
        let lines = vec![
            line("sense", vec![], 0, false),
            line("Examples", vec![], 1, false),
            line("example", vec![1], 0, false),
            line("Notes", vec![], 2, true),
            line("note", vec![2], 0, false),
            line("Inner", vec![2], 3, false),
            line("inner", vec![2, 3], 0, false),
        ];
        let (shown, all) = shown_lines(lines.clone());
        assert!(!all);
        assert_eq!(
            shown.iter().map(text).collect::<Vec<_>>(),
            ["sense", "Examples", "Notes", "note", "Inner"]
        );
        let open: Vec<GlossLine> = lines.into_iter().filter(|l| l.folds.is_empty()).collect();
        assert_eq!(shown_lines(open.clone()), (open, true));
    }

    #[test]
    fn plain_list_and_empty_folds() {
        let css = r#"[data-sc-class="ex-list"] { list-style: none; }"#;
        let sheet = Sheet::parse(css);
        let j = r#"[{"type":"structured-content","content":[
            {"tag":"ul","data":{"class":"ex-list"},"content":[{"tag":"li","content":"one"},{"tag":"li","content":"two"}]},
            {"tag":"details","content":[{"tag":"summary","content":"图片"},{"tag":"img","path":"a.png"}]}]}]"#;
        let lines = gloss_lines(j.as_bytes(), Some(&sheet));
        assert_eq!(
            lines.iter().map(|l| l.marker.as_str()).collect::<Vec<_>>(),
            ["", ""]
        );
        assert_eq!(lines.len(), 2, "the image-only fold is gone");
    }
}

/// Dumps sample entries of real dictionaries as marked-up text, to check
/// the layout across dictionaries: `HANSTAT_GLOSS_DICTS` (zip paths split
/// by `|`), `HANSTAT_GLOSS_OUT` (a folder). Streams each term bank and keeps
/// every 97th entry, so no dictionary is held in memory.
#[cfg(test)]
mod sample {
    use super::*;
    use serde::de::{DeserializeSeed, SeqAccess, Visitor};
    use std::fmt::Write as _;

    struct Every<'a>(&'a mut Vec<Value>);
    impl<'de> Visitor<'de> for Every<'_> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("term bank")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            let mut i = 0usize;
            while let Some(v) = seq.next_element::<Value>()? {
                if i % 97 == 3 && self.0.len() < 40 {
                    self.0.push(v);
                }
                i += 1;
            }
            Ok(())
        }
    }
    impl<'de> DeserializeSeed<'de> for Every<'_> {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_seq(self)
        }
    }

    fn mark(line: &GlossLine) -> String {
        let mut s = "  ".repeat(line.depth as usize);
        if !line.folds.is_empty() {
            let _ = write!(s, "{:?}", line.folds);
        }
        if line.summary != 0 {
            let _ = write!(
                s,
                "▸{}{} ",
                line.summary,
                if line.open { "open" } else { "" }
            );
        }
        if !line.marker.is_empty() {
            let _ = write!(s, "{} ", line.marker);
        }
        for sp in &line.spans {
            let mut t = sp.text.clone();
            if sp.bold {
                t = format!("*{t}*");
            }
            if sp.italic {
                t = format!("_{t}_");
            }
            if sp.small {
                t = format!("^{t}");
            }
            if sp.muted {
                t = format!("~{t}~");
            }
            if let Some(c) = sp.color {
                t = format!("<#{:06x} {t}>", c & 0xffffff);
            }
            if sp.tone != GlossTone::Plain {
                t = format!("<{:?} {t}>", sp.tone);
            }
            match sp.pill {
                GlossPill::None => {}
                GlossPill::Own => t = format!("[{:08x}: {t}]", sp.pill_color.unwrap_or(0)),
                p => t = format!("[{p:?}: {t}]"),
            }
            s.push_str(&t);
        }
        s
    }

    #[test]
    #[ignore]
    fn sample_dictionaries() {
        let dicts = std::env::var("HANSTAT_GLOSS_DICTS").unwrap();
        let out = std::path::PathBuf::from(std::env::var("HANSTAT_GLOSS_OUT").unwrap());
        std::fs::create_dir_all(&out).unwrap();
        for path in dicts.split('|').filter(|p| !p.is_empty()) {
            let file = std::fs::File::open(path).unwrap();
            let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).unwrap();
            let Some(name) = zip
                .file_names()
                .filter_map(Result::ok)
                .find(|n| n.ends_with("term_bank_1.json"))
                .map(|n| n.to_string())
            else {
                continue;
            };
            let css = zip
                .by_name("styles.css")
                .ok()
                .map(|mut f| {
                    let mut s = String::new();
                    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
                    s
                })
                .unwrap_or_default();
            let sheet = Sheet::parse(&css);
            let mut picked = Vec::new();
            {
                let entry = std::io::BufReader::new(zip.by_name(&name).unwrap());
                let mut de = serde_json::Deserializer::from_reader(entry);
                Every(&mut picked).deserialize(&mut de).unwrap();
            }
            let mut text = String::new();
            for e in &picked {
                let term = e.get(0).and_then(Value::as_str).unwrap_or("");
                let reading = e.get(1).and_then(Value::as_str).unwrap_or("");
                let tags = e.get(2).and_then(Value::as_str).unwrap_or("");
                let raw = serde_json::to_vec(e.get(5).unwrap_or(&Value::Null)).unwrap();
                let _ = writeln!(text, "## {term} [{reading}] {tags}");
                for l in gloss_lines(&raw, Some(&sheet)) {
                    let _ = writeln!(text, "{}", mark(&l));
                }
                text.push('\n');
            }
            let stem = std::path::Path::new(path)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string();
            std::fs::write(out.join(format!("{stem}.txt")), text).unwrap();
        }
    }

    /// The forms taken from sampled entries of each dictionary: the first
    /// line before and after, and the raw glossaries (`forms-raw-*.jsonl`,
    /// for the desktop's `dict::forms` sampler).
    #[test]
    #[ignore]
    fn forms_across_dictionaries() {
        let dicts = std::env::var("HANSTAT_GLOSS_DICTS").unwrap();
        let out = std::path::PathBuf::from(std::env::var("HANSTAT_GLOSS_OUT").unwrap());
        std::fs::create_dir_all(&out).unwrap();
        for path in dicts.split('|').filter(|p| !p.is_empty()) {
            let file = std::fs::File::open(path).unwrap();
            let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).unwrap();
            let Some(name) = zip
                .file_names()
                .filter_map(Result::ok)
                .find(|n| n.ends_with("term_bank_1.json"))
                .map(|n| n.to_string())
            else {
                continue;
            };
            let css = zip
                .by_name("styles.css")
                .ok()
                .map(|mut f| {
                    let mut s = String::new();
                    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
                    s
                })
                .unwrap_or_default();
            let sheet = Sheet::parse(&css);
            let mut picked = Vec::new();
            {
                let entry = std::io::BufReader::new(zip.by_name(&name).unwrap());
                let mut de = serde_json::Deserializer::from_reader(entry);
                Every(&mut picked).deserialize(&mut de).unwrap();
            }
            let (mut text, mut raw_out, mut with) = (String::new(), String::new(), 0);
            for e in &picked {
                let term = e.get(0).and_then(Value::as_str).unwrap_or("");
                let raw = serde_json::to_vec(e.get(5).unwrap_or(&Value::Null)).unwrap();
                let mut lines = gloss_lines(&raw, Some(&sheet));
                let before = lines.first().map(mark).unwrap_or_default();
                let forms = take_forms(&mut lines);
                with += !forms.is_empty() as usize;
                let after = lines.first().map(mark).unwrap_or_default();
                let _ = writeln!(
                    text,
                    "## {term} {forms:?}\n  before: {before}\n  after:  {after}"
                );
                let _ = writeln!(
                    raw_out,
                    "{}",
                    serde_json::json!([term, String::from_utf8_lossy(&raw)])
                );
            }
            let stem = std::path::Path::new(path)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string();
            eprintln!("FORMS {stem}: {with}/{} entries", picked.len());
            std::fs::write(out.join(format!("forms-{stem}.txt")), text).unwrap();
            std::fs::write(out.join(format!("forms-raw-{stem}.jsonl")), raw_out).unwrap();
        }
    }
}

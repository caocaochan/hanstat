//! Shared custom library column types, validation, value parsing/formatting,
//! and filtering shared by desktop (`src/library_columns.rs`) and Android
//! (`LibraryMetadataStore.kt`).

use crate::stats::{format_ymd, parse_ymd};
use hanstat_reading_core::search;
use hanstat_sync::lan::canonical_column_key;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Built-in Library column names (case-insensitive) that user custom columns
/// may not collide with.
pub const BUILTIN_COLUMN_NAMES: &[&str] = &[
    "Book",
    "Language",
    "Characters",
    "Words",
    "Unique words",
    "Known",
    "Difficulty",
    "Writing style",
    "Estimated reading time",
    "Analysed",
    "Read",
    "Progress",
    "Unique characters",
    "Words for 98%",
    "Known unique words",
    "Unknown words",
    "Known unique characters",
    "Segmenter",
    "Format",
    "Sections",
    "Time read",
    "Reading speed",
    "First read",
    "Last read",
    "Finished",
    "Series",
    "Time left",
    "Characters read",
    "Time listened",
    "Reading sessions",
    "Days read",
    "Date read",
    "Unknown words per 1,000 characters",
];

/// Whether `name` matches any built-in Library column name (case-insensitive).
pub fn is_builtin_column_name(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    !n.is_empty() && BUILTIN_COLUMN_NAMES.iter().any(|b| b.to_lowercase() == n)
}

/// Whether `name` is valid and free for a new/renamed custom column given the
/// existing custom column names (excluding the column being renamed).
pub fn is_field_name_free<'a>(name: &str, existing: impl IntoIterator<Item = &'a str>) -> bool {
    let n = name.trim().to_lowercase();
    !n.is_empty()
        && !is_builtin_column_name(&n)
        && !existing.into_iter().any(|e| e.trim().to_lowercase() == n)
}

/// The type of a user column's values.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FieldType {
    Text,
    Number,
    YesNo,
    Rating,
    Date,
}

impl FieldType {
    pub const ALL: [FieldType; 5] = [
        FieldType::Text,
        FieldType::Number,
        FieldType::YesNo,
        FieldType::Rating,
        FieldType::Date,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FieldType::Text => "Text",
            FieldType::Number => "Number",
            FieldType::YesNo => "Yes/No",
            FieldType::Rating => "Rating \u{e46a}",
            FieldType::Date => "Date",
        }
    }

    pub fn wire_kind(self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Number => "number",
            FieldType::YesNo => "bool",
            FieldType::Rating => "rating",
            FieldType::Date => "date",
        }
    }

    pub fn from_wire_kind(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "number" => FieldType::Number,
            "bool" | "yesno" | "yes_no" => FieldType::YesNo,
            "rating" => FieldType::Rating,
            "date" => FieldType::Date,
            _ => FieldType::Text,
        }
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// A user column definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// Never reused, so values of a deleted column can't turn up in a new one.
    pub id: u32,
    pub name: String,
    pub ty: FieldType,
    /// Unix milliseconds when this column was created (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub created_at: u64,
    /// Stable cross-device UUID so renames update in place without duplication.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// Unix milliseconds when this column was last renamed (0 = never renamed).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub renamed_at: u64,
}

impl Field {
    pub fn canonical_key(&self) -> String {
        canonical_column_key(self.ty.wire_kind(), &self.name)
    }
}

/// A typed value in a user column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Text(String),
    Number(f64),
    Yes(bool),
    /// 1–5.
    Stars(u8),
    /// Days since 1970-01-01 (`stats::civil_from_days`).
    Date(i32),
}

/// Parse a raw string cell value according to `ty`.
pub fn parse_value(ty: FieldType, raw: &str) -> Option<Value> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    match ty {
        FieldType::Text => Some(Value::Text(s.to_owned())),
        FieldType::Number => s
            .replace(',', "")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(Value::Number),
        FieldType::YesNo => match s.to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" | "y" | "✓" | "✔" => Some(Value::Yes(true)),
            "no" | "false" | "0" | "n" | "✗" | "✖" => Some(Value::Yes(false)),
            _ => None,
        },
        FieldType::Rating => {
            let stars = if let Ok(n) = s.parse::<u8>() {
                n
            } else {
                s.chars().filter(|&c| c == '★' || c == '*').count() as u8
            };
            (1..=5).contains(&stars).then_some(Value::Stars(stars))
        }
        FieldType::Date => parse_ymd(s).map(Value::Date),
    }
}

/// Format a typed value for human display on shelf/table.
pub fn format_value(v: &Value) -> String {
    match v {
        Value::Text(s) => s.clone(),
        Value::Number(x) => {
            if x.fract() == 0.0 && x.abs() < 1e15 {
                format!("{:.0}", x)
            } else {
                format!("{x}")
            }
        }
        Value::Yes(b) => if *b { "Yes" } else { "No" }.to_owned(),
        Value::Stars(n) => {
            let clamped = (*n).clamp(1, 5) as usize;
            "★".repeat(clamped)
        }
        Value::Date(day) => format_ymd(*day),
    }
}

/// Format a raw string cell value using its wire column kind (falling back to trimmed raw text).
pub fn format_raw_value(wire_kind: &str, raw: &str) -> String {
    let ty = FieldType::from_wire_kind(wire_kind);
    match parse_value(ty, raw) {
        Some(v) => format_value(&v),
        None => raw.trim().to_owned(),
    }
}

/// Match a cell's text against a user filter query using shared T→S folded + wildcard search.
pub fn text_matches_query(value: &str, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let q = search::Query::new(trimmed);
    q.matches(std::iter::once(value))
}

/// A row's value in a column, for sorting and filtering, in the column's
/// unit (percent, hours, …).
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// Shown as "–".
    None,
    Num(f64),
    Text(String),
    /// A label, sorted by its rank and then the label.
    Choice(String, f64),
    /// Unix time.
    Time(f64),
    /// Days since 1970-01-01.
    Day(i32),
}

/// What rows sort by: [`Val`] made comparable. No value sorts below every value.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    None,
    Num(f64),
    Text(String),
    Pair(f64, String),
}

impl Val {
    pub fn key(&self) -> Key {
        match self {
            Val::None => Key::None,
            Val::Num(x) | Val::Time(x) => Key::Num(*x),
            Val::Day(d) => Key::Num(*d as f64),
            Val::Text(s) => Key::Text(s.to_lowercase()),
            Val::Choice(s, r) => Key::Pair(*r, s.to_lowercase()),
        }
    }
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Key {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        match (self, o) {
            (Key::None, Key::None) => Equal,
            (Key::None, _) => Less,
            (_, Key::None) => Greater,
            (Key::Num(a), Key::Num(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            (Key::Pair(r, a), Key::Pair(q, b)) => r.total_cmp(q).then_with(|| a.cmp(b)),
            (a, b) => a.rank().cmp(&b.rank()),
        }
    }
}

impl Key {
    fn rank(&self) -> u8 {
        match self {
            Key::None => 0,
            Key::Num(_) => 1,
            Key::Text(_) => 2,
            Key::Pair(..) => 3,
        }
    }
}

/// A column's filter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Range: in the column's unit.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Choice: the labels let through; empty: all.
    pub picked: BTreeSet<String>,
    /// Text: what the value must contain (the search box's matcher).
    pub text: String,
    /// Age: in the last `within` days; more than `older` days ago; from–to
    /// (days since 1970-01-01, inclusive).
    pub within: Option<u32>,
    pub older: Option<u32>,
    pub from: Option<i32>,
    pub to: Option<i32>,
    /// Books with a value pass (when they meet the above).
    pub values: bool,
    /// Books with no value ("–") pass.
    pub blanks: bool,
    /// `blanks` was set by hand: setting a bound no longer turns it off.
    pub blanks_set: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Filter {
            min: None,
            max: None,
            picked: BTreeSet::new(),
            text: String::new(),
            within: None,
            older: None,
            from: None,
            to: None,
            values: true,
            blanks: true,
            blanks_set: false,
        }
    }
}

impl Filter {
    pub fn has_bounds(&self) -> bool {
        self.min.is_some()
            || self.max.is_some()
            || !self.picked.is_empty()
            || !self.text.trim().is_empty()
            || self.within.is_some()
            || self.older.is_some()
            || self.from.is_some()
            || self.to.is_some()
    }

    /// Every book passes.
    pub fn is_all(&self) -> bool {
        !self.has_bounds() && self.values && self.blanks
    }

    /// After an edit: a bound set for the first time leaves out the books
    /// with no value, unless that was chosen by hand.
    pub fn settle(&mut self, had_bounds: bool) {
        if !had_bounds && self.has_bounds() && !self.blanks_set {
            self.blanks = false;
        }
        if had_bounds && !self.has_bounds() && !self.blanks_set {
            self.blanks = true;
        }
    }

    /// Whether a row with value `v` passes.
    pub fn passes(&self, v: &Val, today: i32, day_of: &dyn Fn(f64) -> i32) -> bool {
        let q = matches!(v, Val::Text(_))
            .then(|| (!self.text.trim().is_empty()).then(|| search::Query::new(&self.text)))
            .flatten();
        self.passes_with(v, today, day_of, q.as_ref())
    }

    /// Same as [`passes`], reusing a pre-parsed `query` for [`Val::Text`] across rows.
    pub fn passes_with(
        &self,
        v: &Val,
        today: i32,
        day_of: &dyn Fn(f64) -> i32,
        query: Option<&search::Query>,
    ) -> bool {
        if *v == Val::None {
            return self.blanks;
        }
        if !self.values {
            return false;
        }
        match v {
            Val::None => unreachable!(),
            Val::Num(x) => self.min.is_none_or(|m| *x >= m) && self.max.is_none_or(|m| *x <= m),
            Val::Text(s) => match query {
                Some(q) => q.matches(std::iter::once(s.as_str())),
                None => true,
            },
            Val::Choice(s, _) => self.picked.is_empty() || self.picked.contains(s),
            Val::Time(t) => self.day_passes(day_of(*t), today),
            Val::Day(d) => self.day_passes(*d, today),
        }
    }

    fn day_passes(&self, d: i32, today: i32) -> bool {
        let ago = today - d;
        self.within.is_none_or(|n| ago <= n as i32)
            && self.older.is_none_or(|n| ago > n as i32)
            && self.from.is_none_or(|f| d >= f)
            && self.to.is_none_or(|t| d <= t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_collision_and_value_formatting() {
        assert!(is_builtin_column_name("Series"));
        assert!(is_builtin_column_name("  difficulty "));
        assert!(!is_builtin_column_name("Author"));
        assert!(is_field_name_free("Author", ["Vibe", "Score"]));
        assert!(!is_field_name_free("vibe", ["Vibe", "Score"]));
        assert!(!is_field_name_free("Book", ["Vibe"]));

        assert_eq!(format_raw_value("rating", "4"), "★★★★");
        assert_eq!(format_raw_value("bool", "true"), "Yes");
        assert_eq!(format_raw_value("bool", "0"), "No");
        assert_eq!(format_raw_value("number", "42.0"), "42");
        assert_eq!(format_raw_value("date", "2026-04-05"), "2026-04-05");
        assert!(text_matches_query("繁體小說", "繁体"));
    }
}

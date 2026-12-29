//! What was known at any moment, for pages that compare reading with vocabulary.
use super::*;
use hanstat_reading_core::vocab::Curriculum;
use std::sync::{Arc, Mutex};

/// Which sources may say that a word is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Basis {
    /// Every recorded source.
    All,
    /// Anki, and words you marked yourself.
    Own,
    /// Mature Anki cards only.
    Mature,
    /// Every source except levels chosen from the list being measured, or
    /// from another edition of it. A list must not prove itself.
    Without(Curriculum),
}
pub(super) const BASES: [(&str, &str); 3] = [
    ("own", "Anki and your marks"),
    ("all", "All sources"),
    ("mature", "Mature in Anki"),
];
/// Editions of one list repeat each other.
fn family(c: Curriculum) -> &'static [&'static str] {
    match c {
        Curriculum::Hsk2025 | Curriculum::Hsk2021 | Curriculum::Hsk2 => &["hsk", "2021", "hsk2"],
        Curriculum::Tocfl => &["tocfl"],
        Curriculum::Korean => &["ko"],
        Curriculum::Jlpt => &["ja"],
        Curriculum::CefrEn => &["en"],
        Curriculum::CefrDe => &["de"],
        Curriculum::CefrFr => &["fr"],
        Curriculum::CefrEs => &["es"],
        Curriculum::CefrId => &["id"],
    }
}
impl Basis {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "all" => Self::All,
            "own" => Self::Own,
            "mature" => Self::Mature,
            _ => return None,
        })
    }
    fn takes(self, source: &str) -> bool {
        match self {
            Self::All | Self::Mature => true,
            Self::Own => {
                matches!(source, "manual" | "taken_back")
                    || source.starts_with("anki:")
                    || source.starts_with("review:")
            }
            Self::Without(c) => source
                .strip_prefix("levels/")
                .and_then(|s| s.split('/').next())
                .is_none_or(|code| !family(c).contains(&code)),
        }
    }
}

pub(super) struct Step {
    pub day: i32,
    pub at: i64,
    /// The strongest source from here on, an index into [`LABELS`].
    pub best: Option<usize>,
}
#[derive(Default)]
pub(super) struct Known {
    /// Nothing is known about earlier moments.
    pub first: Option<(i32, i64)>,
    zh: bool,
    /// Simplified -> raw key fallback for Chinese (`zh`) when recorded with `fold = false`.
    zh_map: Map<String, String>,
    steps: Map<String, Vec<Step>>,
    /// Dated gains by source. Imports, corrections and new settings are left out.
    gains: Map<String, Vec<(i32, i64, usize)>>,
    learning: Set<String>,
    /// Other spellings a word was recorded with.
    forms: Map<String, Set<String>>,
    /// Days an import, a correction or a setting changed the total.
    pub bulk: Set<i32>,
}
/// One entry per basis, and the pages ask for two or three of them.
#[cfg(target_os = "android")]
const KNOWN_CAP: usize = 2;
#[cfg(not(target_os = "android"))]
const KNOWN_CAP: usize = 4;
static KEPT: Mutex<Vec<(String, Arc<Known>)>> = Mutex::new(vec![]);
pub(super) fn trim_memory() {
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
/// The key one word is counted under, whatever its spelling in a book.
pub(super) fn key(l: hanstat_reading_core::lang::Lang, w: &str) -> String {
    if l.is_latin() {
        hanstat_reading_core::vocab::normalize_european_list_entry(l, w)
    } else {
        hanstat_reading_core::knowledge::fold(w, l.is_zh())
    }
}
/// For Chinese (`zh`), returns all `postings.word` spellings present in the DB
/// whose T2S-folded form is in `keys`. Empty for other languages or empty `keys`.
pub(super) fn zh_posting_forms(
    c: &Connection,
    lang: &str,
    keys: &Set<String>,
) -> Result<Map<String, Vec<String>>> {
    let mut out = Map::<String, Vec<String>>::new();
    if lang != "zh" || keys.is_empty() {
        return Ok(out);
    }
    let mut stmt = c.prepare("SELECT DISTINCT word FROM postings")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let w = r.get_ref(0)?.as_str()?;
        let folded = hanstat_reading_core::knowledge::fold(w, true);
        if keys.contains(&folded) {
            out.entry(folded).or_default().push(w.to_owned());
        }
    }
    Ok(out)
}
impl Known {
    pub fn load(c: &Connection, lang: &str, today: i32) -> Result<Arc<Self>> {
        Self::by(c, lang, today, Basis::All)
    }
    pub fn by(c: &Connection, lang: &str, today: i32, basis: Basis) -> Result<Arc<Self>> {
        let id = format!(
            "{}/{}/{basis:?}",
            revision(c, lang, today)?,
            meta(c, "device")?
        );
        let lock = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, v)) = lock().iter().find(|x| x.0 == id) {
            return Ok(v.clone());
        }
        let study = Study::load(c, lang, today, &Value::Null)?;
        let (mut all, _) = observations(c, lang, today, &study)?;
        all.retain(|x| basis.takes(&x.source));
        let first = all.first().map(|x| (x.day, x.at));
        let mut how = json!({"steps":true});
        if basis == Basis::Mature {
            how["basis"] = json!("Anki mature")
        }
        let roll = replay(&all, &how);
        let zh = lang == "zh";
        let mut s = Self {
            first,
            zh,
            ..Default::default()
        };
        for m in roll.moves.iter().filter(|m| m.kind == "Adjustments") {
            s.bulk.insert(m.day);
        }
        for x in &all {
            if x.form != x.word && !x.form.is_empty() {
                s.forms
                    .entry(x.word.clone())
                    .or_default()
                    .insert(x.form.clone());
            }
        }
        for (day, at, key, best) in roll.steps {
            s.steps.entry(key).or_default().push(Step { day, at, best })
        }
        let mut last = Map::<(&str, &str), Option<usize>>::new();
        let mut state = Map::<&str, Map<&str, bool>>::new();
        for x in &all {
            let now = x.segment();
            let before = last.insert((&x.word, &x.source), now).flatten();
            if let Some(n) = now
                && (x.reason.is_empty() || (n == 3 && x.source.starts_with("books/")))
                && before != now
            {
                s.gains
                    .entry(x.word.clone())
                    .or_default()
                    .push((x.day, x.at, n))
            }
            // Taken back the same day, for example with Undo: never a gain.
            if let (None, Some(b)) = (now, before)
                && let Some(v) = s.gains.get_mut(&x.word)
                && v.last().is_some_and(|g| g.0 == x.day && g.2 == b)
            {
                v.pop();
            }
            if x.source.starts_with("anki:") || x.source.starts_with("review:") {
                let is_learning =
                    x.status == "Learning" || (basis == Basis::Mature && x.status == "Young");
                state
                    .entry(&x.word)
                    .or_default()
                    .insert(&x.source, is_learning);
            }
        }
        for (w, by) in state {
            if by.values().any(|x| *x) {
                s.learning.insert(w.to_owned());
            }
        }
        if zh {
            for w in s
                .steps
                .keys()
                .chain(s.gains.keys())
                .chain(s.learning.iter())
                .chain(s.forms.keys())
            {
                let folded = hanstat_reading_core::knowledge::fold(w, true);
                if folded != *w {
                    s.zh_map.entry(folded).or_insert_with(|| w.clone());
                }
            }
        }
        let s = Arc::new(s);
        let mut kept = lock();
        while kept.len() >= KNOWN_CAP {
            kept.remove(0);
        }
        kept.push((id, s.clone()));
        Ok(s)
    }
    /// Entries keep their own spelling where scripts are not matched.
    /// Chinese T2S fallback applies only when `self.zh` is true (never for Japanese).
    fn find<'a, T>(&'a self, map: &'a Map<String, T>, w: &str) -> Option<&'a T> {
        if let Some(v) = map.get(w) {
            return Some(v);
        }
        if !self.zh {
            return None;
        }
        let folded = hanstat_reading_core::knowledge::fold(w, true);
        map.get(&folded)
            .or_else(|| self.zh_map.get(&folded).and_then(|raw| map.get(raw)))
    }
    fn has_learning(&self, w: &str) -> bool {
        if self.learning.contains(w) {
            return true;
        }
        if !self.zh {
            return false;
        }
        let folded = hanstat_reading_core::knowledge::fold(w, true);
        self.learning.contains(&folded)
            || self
                .zh_map
                .get(&folded)
                .is_some_and(|raw| self.learning.contains(raw))
    }
    pub fn at(&self, w: &str, at: i64) -> Option<usize> {
        let v = self.find(&self.steps, w)?;
        v[..v.partition_point(|s| s.at <= at)].last()?.best
    }
    /// Known since the first record, and never lost.
    pub fn always(&self, w: &str) -> bool {
        self.find(&self.steps, w).is_some_and(|v| {
            v.iter().all(|s| s.best.is_some()) && self.first.is_some_and(|f| v[0].at <= f.1)
        })
    }
    pub fn now(&self, w: &str) -> Option<usize> {
        self.find(&self.steps, w)?.last()?.best
    }
    /// Words that you marked or Anki confirmed in a period, and that were not
    /// known just before. Each once (its first confirmed gain, never a lapse recovery),
    /// with the day, the moment and the source.
    pub fn fresh(&self, from: i32, to: i32) -> Vec<(&str, i32, i64, usize)> {
        self.gains
            .iter()
            .filter_map(|(w, v)| {
                let g = v
                    .iter()
                    .find(|g| g.2 <= 2 && self.at(w, g.1 - 1).is_none())?;
                (from..=to)
                    .contains(&g.0)
                    .then_some((w.as_str(), g.0, g.1, g.2))
            })
            .collect()
    }
    /// The first dated day each word became mature, imports left out.
    pub fn matured_first(&self) -> Vec<(&str, i32)> {
        self.gains
            .iter()
            .filter_map(|(w, v)| {
                let g = v.iter().find(|g| g.2 == 0)?;
                Some((w.as_str(), g.0))
            })
            .collect()
    }
    /// Words that stopped being known on a day, unless an import or a setting did it.
    pub fn lost(&self, day: i32) -> Vec<String> {
        if self.bulk.contains(&day) {
            return vec![];
        }
        self.steps
            .iter()
            .filter(|(_, v)| {
                let from = v.partition_point(|s| s.day < day);
                let to = v.partition_point(|s| s.day <= day);
                from > 0 && to > from && v[from - 1].best.is_some() && v[to - 1].best.is_none()
            })
            .map(|(w, _)| w.clone())
            .collect()
    }
    /// Its status over time, and whether Anki ever supplied it.
    pub fn studied(&self, w: &str) -> Option<&[Step]> {
        self.find(&self.steps, w)
            .filter(|v| v.iter().any(|s| s.best.is_some_and(|b| b <= 1)))
            .map(Vec::as_slice)
    }
    /// When it first became mature at or after a moment.
    pub fn matures(&self, w: &str, from: i64) -> Option<(i32, i64)> {
        let v = self.find(&self.steps, w)?;
        v.iter()
            .find(|s| s.at >= from && s.best == Some(0))
            .map(|s| (s.day, s.at))
    }
    /// The day it became mature, if it still is.
    pub fn matured(&self, w: &str) -> Option<i32> {
        let v = self.find(&self.steps, w)?;
        v.iter()
            .rev()
            .take_while(|s| s.best == Some(0))
            .last()
            .map(|s| s.day)
    }
    pub fn gains(&self, w: &str) -> &[(i32, i64, usize)] {
        self.find(&self.gains, w).map_or(&[], Vec::as_slice)
    }
    /// Where the status comes from, in words.
    pub fn label(&self, w: &str) -> &'static str {
        match self.now(w) {
            Some(0) => "mature in Anki",
            Some(1) => "young in Anki",
            Some(2) => "marked known by you",
            Some(3) => "credited by a book you read",
            Some(4) => "on a word list",
            Some(_) => "in a chosen level",
            None if self
                .find(&self.steps, w)
                .is_some_and(|v| v.last().is_some()) =>
            {
                "no longer known"
            }
            None if self.has_learning(w) => "learning in Anki",
            None => "not known",
        }
    }
    pub fn learning(&self, w: &str) -> bool {
        self.now(w) == Some(1) || self.now(w).is_none() && self.has_learning(w)
    }
    /// Other spellings it was recorded with.
    pub fn forms(&self, w: &str) -> impl Iterator<Item = &String> {
        self.find(&self.forms, w).into_iter().flatten()
    }
    /// Every change of a word's strongest source, by day.
    pub fn turns(&self) -> Vec<(i32, &str, Option<usize>)> {
        let mut out = self
            .steps
            .iter()
            .flat_map(|(w, v)| v.iter().map(move |s| (s.day, w.as_str(), s.best)))
            .collect::<Vec<_>>();
        // Stable: one word's changes keep their order.
        out.sort_by_key(|t| t.0);
        out
    }
    /// Known at the end of a day.
    pub fn on(&self, w: &str, day: i32) -> bool {
        self.find(&self.steps, w).is_some_and(|v| {
            v[..v.partition_point(|s| s.day <= day)]
                .last()
                .is_some_and(|s| s.best.is_some())
        })
    }
    /// Words with a status, known or being learned.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.steps
            .keys()
            .chain(
                self.learning
                    .iter()
                    .filter(|w| !self.steps.contains_key(*w)),
            )
            .map(String::as_str)
    }
    /// Everything known at one moment.
    pub fn list(&self, at: i64) -> Vec<&str> {
        self.steps
            .keys()
            .map(String::as_str)
            .filter(|w| self.at(w, at).is_some())
            .collect()
    }
}

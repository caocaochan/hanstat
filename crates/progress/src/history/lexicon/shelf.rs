//! A panel owns one immutable analysis snapshot. Only compact anchors, pins and
//! goals survive it. No book text or private profile is copied into sync.
//!
//! **Counting.** The denominator is the Book Overview's: running words, minus
//! words left out for occurring once when that setting is on, minus names that
//! are not known. A known name counts, so learning one moves both sides.
//!
//! **Opening.** The Reading Path's definition: the first [`OPENING`] running
//! words, spread evenly inside a section that only partly falls in them.
//! Openings are kept in thousandths of a token.
use super::*;
use hanstat_reading_core::lang::Lang;
use hanstat_stats::plan::{OPENING, need_tokens};
use std::sync::{Arc, Mutex};
mod authors;
pub(super) mod boards;
#[cfg(test)]
mod tests;
pub(super) mod view;
pub use authors::Authors;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Edition {
    pub id: String,
    pub title: String,
    pub author: String,
    pub series: String,
    /// Volume number in the series, in tenths.
    pub volume: Option<i32>,
    pub collections: Vec<String>,
    pub genre: String,
    /// Study days.
    pub finished: Option<i32>,
    pub added: Option<i32>,
    /// Segmenter and names version, as the platform records it.
    pub settings: String,
    /// The saved general difficulty (style) score, if rated.
    pub style: Option<f32>,
}
/// Where the words of an analysis occur. `sections` is (start, running words).
pub struct Places<'a> {
    pub sections: &'a [(u64, u64)],
    pub hits: &'a [Vec<(u32, u32)>],
}
#[derive(Default, Debug)]
pub(super) struct Book {
    pub info: Edition,
    /// The analysed text and its segmentation.
    pub content: String,
    /// The rules that turn it into counts.
    pub settings: String,
    /// There is a saved analysis.
    pub profiled: bool,
    /// Every occurrence has a section, so the opening is measured.
    pub complete: bool,
    pub terms: Map<String, Term>,
    pub counted: Counts,
    pub name_tokens: u64,
}
#[derive(Default, Debug)]
pub(super) struct Term {
    pub shown: String,
    pub count: u64,
    pub opening: u64,
    pub sections: Vec<(u32, u32)>,
    pub known: bool,
    pub name: bool,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Counts {
    pub total: u64,
    pub known: u64,
    /// Thousandths of a token.
    pub opening: u64,
    pub start: u64,
}
impl Counts {
    pub fn pct(self) -> f64 {
        percent(self.known, self.total)
    }
    pub fn first(self) -> f64 {
        percent(self.start, self.opening)
    }
    /// Unknown running words per 1,000.
    pub fn density(self) -> f64 {
        (100. - self.pct()) * 10.
    }
    fn change(&mut self, t: &Term, add: bool) {
        // An unknown name is outside the denominator. A known one is inside.
        let step = |n: &mut u64, by: u64| *n = if add { *n + by } else { *n - by };
        step(&mut self.known, t.count);
        step(&mut self.start, t.opening);
        if t.name {
            step(&mut self.total, t.count);
            step(&mut self.opening, t.opening);
        }
    }
}
fn percent(n: u64, d: u64) -> f64 {
    100. * n as f64 / d.max(1) as f64
}

// Desktop labels the book's analyser. Android supplies the loaded model tag
// (including models for other languages). Compare only the relevant part.
fn analyser(lang: Lang, raw: &str) -> &str {
    match (lang, raw) {
        (Lang::Zh, "Auto (LTP)" | "LTP perceptron" | "ltp-kiwi") => "ltp",
        (Lang::Zh, "jieba-kiwi") => "jieba",
        (Lang::Ko, "Kiwi CoNg" | "ltp-kiwi" | "jieba-kiwi") => "kiwi",
        (Lang::Ko, "ltp" | "jieba") => "korean-fallback",
        (Lang::Ja, "ltp" | "jieba" | "ltp-kiwi" | "jieba-kiwi") => "Sudachi",
        (l, "ltp" | "jieba" | "ltp-kiwi" | "jieba-kiwi") if l.is_latin() => "European morphology",
        _ => raw,
    }
}

/// Changes whenever vocabulary or review evidence does. Lookups are neither.
pub(in super::super) fn evidence(c: &Connection, lang: &str) -> Result<String> {
    revision(c, lang, 0)
}
static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Tells one Library analysis from the next, for answers kept in memory.
pub(super) struct Made(u64);
impl Default for Made {
    fn default() -> Self {
        Self(MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}
#[derive(Default)]
pub struct Shelf {
    pub(super) books: Vec<Book>,
    /// Word to the editions that use it.
    index: Map<String, Vec<usize>>,
    made: Made,
    replayed: Mutex<Option<(String, Arc<Timeline>)>>,
    used: std::sync::OnceLock<Used>,
}
/// How often the whole Library uses each word and character.
#[derive(Default)]
pub(super) struct Used {
    pub words: Map<String, Use>,
    /// Running words, without names that are not known.
    pub tokens: u64,
    /// By the character itself, or its simplified form in Chinese.
    pub chars: Map<char, CharUse>,
    pub running: u64,
    pub books: usize,
}
#[derive(Default)]
pub(super) struct Use {
    pub shown: String,
    pub count: u64,
    pub books: u32,
    /// A name everywhere it is used, and not a known one.
    pub name: bool,
}
#[derive(Default)]
pub(super) struct CharUse {
    pub count: u64,
    /// As written in the books.
    pub forms: Map<char, u64>,
}
impl Shelf {
    /// A Library book with no saved analysis. It stays visible in a set.
    pub fn missing(&mut self, info: Edition) {
        self.books.push(Book {
            info,
            ..Default::default()
        })
    }
    /// `status` gives (known, name) for a word as the Overview decides them.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        info: Edition,
        lang: Lang,
        fold: bool,
        skip: bool,
        words: &[(String, u32)],
        places: Option<Places>,
        mut status: impl FnMut(&str) -> (bool, bool),
    ) {
        let settings = format!(
            "v1 · {} · {} · {}",
            lang.tag(),
            if fold { "scripts merged" } else { "exact" },
            if skip {
                "2+ occurrences"
            } else {
                "all frequencies"
            }
        );
        let places = places.filter(|p| p.hits.len() == words.len());
        let mut b = Book {
            info,
            settings,
            profiled: true,
            complete: places.is_some(),
            ..Default::default()
        };
        // The platforms keep the same analysis in different files. Hash what
        // it says, in an order neither of them chooses.
        let mut lines = words
            .iter()
            .enumerate()
            .map(|(i, (w, n))| (w, n, places.as_ref().map(|p| p.hits[i].as_slice())))
            .collect::<Vec<_>>();
        lines.sort();
        b.content = digest(serde_json::to_vec(&lines).unwrap_or_default());
        for (i, (w, n)) in words.iter().enumerate() {
            if *n == 0 || (skip && *n == 1) {
                continue;
            }
            let (known, name) = status(w);
            let n = u64::from(*n);
            let key = if lang.is_latin() {
                hanstat_reading_core::vocab::normalize_european_list_entry(lang, w)
            } else {
                hanstat_reading_core::knowledge::fold(w, fold)
            };
            if key.is_empty() {
                continue;
            }
            let t = b.terms.entry(key).or_insert_with(|| Term {
                shown: w.clone(),
                name,
                ..Default::default()
            });
            t.known |= known;
            t.name &= name;
            t.count += n;
            let Some(p) = &places else { continue };
            let mut seen = 0;
            for &(s, hit) in &p.hits[i] {
                seen += u64::from(hit);
                let (start, len) = p.sections.get(s as usize).copied().unwrap_or_default();
                let inside = OPENING.saturating_sub(start).min(len);
                t.opening += u64::from(hit) * 1000 * inside / len.max(1);
                match t.sections.iter_mut().find(|x| x.0 == s) {
                    Some(x) => x.1 += hit,
                    None => t.sections.push((s, hit)),
                }
            }
            b.complete &= seen == n;
        }
        // A frozen set must notice when the names left out change. The words
        // alone do not say which ones are names.
        let names = b
            .terms
            .iter()
            .filter(|(_, t)| t.name)
            .map(|(k, _)| k)
            .collect::<Vec<_>>();
        b.settings += &format!(
            " · names {}",
            &digest(serde_json::to_vec(&names).unwrap_or_default())[..8]
        );
        let here = self.books.len();
        for (k, t) in &mut b.terms {
            t.sections.sort_unstable();
            if !t.name {
                b.counted.total += t.count;
                b.counted.opening += t.opening;
            } else if !t.known {
                b.name_tokens += t.count;
            }
            if t.known {
                b.counted.change(t, true)
            }
            self.index.entry(k.clone()).or_default().push(here);
        }
        if !b.complete {
            b.counted.opening = 0;
            b.counted.start = 0;
            for t in b.terms.values_mut() {
                t.opening = 0
            }
        }
        self.books.push(b)
    }
    pub fn len(&self) -> usize {
        self.books.len()
    }
    pub fn is_empty(&self) -> bool {
        self.books.is_empty()
    }
    /// (known, total) running words, for checking against the Overview.
    pub fn coverage(&self, id: &str) -> Option<(u64, u64)> {
        let b = self.books.iter().find(|b| b.info.id == id && b.profiled)?;
        Some((b.counted.known, b.counted.total))
    }
    /// A name in some book, whether known or not.
    pub(super) fn is_name(&self, key: &str) -> bool {
        self.index
            .get(key)
            .is_some_and(|v| v.iter().any(|&i| self.books[i].terms[key].name))
    }
    pub(super) fn used(&self) -> &Used {
        self.used.get_or_init(|| {
            let mut u = Used::default();
            for b in self.books.iter().filter(|b| b.profiled) {
                u.books += 1;
                let zh = b.settings.starts_with("v1 · zh ·");
                for (k, t) in &b.terms {
                    let name = t.name && !t.known;
                    let w = u.words.entry(k.clone()).or_insert_with(|| Use {
                        shown: t.shown.clone(),
                        name: true,
                        ..Default::default()
                    });
                    w.count += t.count;
                    w.books += 1;
                    w.name &= name;
                    if !name {
                        u.tokens += t.count
                    }
                    for c in t
                        .shown
                        .chars()
                        .filter(|c| hanstat_reading_core::chars::is_han(*c))
                    {
                        let e = u
                            .chars
                            .entry(hanstat_reading_core::knowledge::fold_char(c, zh))
                            .or_default();
                        e.count += t.count;
                        *e.forms.entry(c).or_default() += t.count;
                        u.running += t.count;
                    }
                }
            }
            u
        })
    }
    pub(super) fn key(&self) -> String {
        format!("{}/{}", self.made.0, self.books.len())
    }
    pub(super) fn find(&self, id: &str) -> Option<usize> {
        self.books.iter().position(|b| b.info.id == id)
    }
    /// The whole vocabulary, never the filters of another view. Kept until
    /// the language's evidence changes.
    pub(super) fn timeline(&self, c: &Connection, lang: &str, today: i32) -> Result<Arc<Timeline>> {
        let key = format!("{}/{today}", evidence(c, lang)?);
        let mut slot = self.replayed.lock().map_err(|_| "Coverage replay failed")?;
        if let Some((k, t)) = slot.as_ref()
            && *k == key
        {
            return Ok(t.clone());
        }
        let study = Study::load(c, lang, today, &Value::Null)?;
        let (all, _) = observations(c, lang, today, &study)?;
        let roll = replay(&all, &Value::Null);
        let first = roll.daily.keys().next().copied();
        let t = Arc::new(self.replay(&roll.moves, first, today));
        *slot = Some((key, t.clone()));
        Ok(t)
    }
    fn replay(&self, moves: &[Movement], first: Option<i32>, today: i32) -> Timeline {
        let mut h = Timeline {
            first: first.unwrap_or(today),
            observed: first.is_some(),
            days: vec![Map::new(); self.books.len()],
            ..Default::default()
        };
        let mut counts = self.books.iter().map(Book::blank).collect::<Vec<_>>();
        let mut known = Set::new();
        // One entry per changed edition and day. A word with several sources
        // enters once. Editions that lack the word are never touched.
        for batch in moves.chunks(1024) {
            for m in batch {
                self.step(
                    &mut h,
                    &mut counts,
                    &mut known,
                    &m.key,
                    Delta {
                        day: m.day,
                        gain: m.sign > 0,
                        segment: m.segment as u8,
                        reason: reason(&m.reason),
                    },
                );
            }
        }
        // The matcher behind the Overview decides what is known today (for
        // example while Anki is unavailable). The difference is never study.
        for (key, ids) in &self.index {
            let now = ids.iter().any(|&i| self.books[i].terms[key].known);
            if now != known.contains(key) {
                self.step(
                    &mut h,
                    &mut counts,
                    &mut known,
                    key,
                    Delta {
                        day: today,
                        gain: now,
                        segment: 4,
                        reason: reason("Current vocabulary"),
                    },
                );
            }
        }
        h
    }
    fn step(
        &self,
        h: &mut Timeline,
        counts: &mut [Counts],
        known: &mut Set<String>,
        key: &str,
        d: Delta,
    ) {
        let Some(ids) = self.index.get(key) else {
            return;
        };
        let changed = if d.gain {
            known.insert(key.to_owned())
        } else {
            known.remove(key)
        };
        if !changed {
            return;
        }
        h.words.entry(key.to_owned()).or_default().push(d);
        for &i in ids {
            let t = &self.books[i].terms[key];
            counts[i].change(t, d.gain);
            h.days[i].insert(d.day, counts[i]);
            if d.reason != 0 {
                let by = h.adjustments.entry((i, d.day)).or_default();
                by.0 += t.count as i64 * if d.gain { 1 } else { -1 };
                by.1 = d.reason;
            }
        }
    }
}
impl Book {
    /// The same edition with nothing known.
    fn blank(&self) -> Counts {
        let mut c = Counts::default();
        for t in self.terms.values().filter(|t| !t.name) {
            c.total += t.count;
            c.opening += t.opening
        }
        c
    }
}
pub(super) const REASONS: [&str; 12] = [
    "",
    "Current vocabulary",
    "Imported baseline",
    "Source selection",
    "Normalization changed",
    "Threshold changed",
    "Segmentation changed",
    "Correction",
    "Source removed",
    "Snapshot reconciliation",
    "Current card snapshot",
    "Partial history",
];
fn reason(s: &str) -> u8 {
    REASONS.iter().position(|r| *r == s).unwrap_or(7) as u8
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Delta {
    pub day: i32,
    pub gain: bool,
    /// The strongest source, as in the vocabulary chart.
    pub segment: u8,
    /// An index into [`REASONS`]. Zero is learning.
    pub reason: u8,
}
#[derive(Default)]
pub(super) struct Timeline {
    /// The first observed study day. Nothing is known about earlier days.
    pub first: i32,
    pub observed: bool,
    pub days: Vec<Map<i32, Counts>>,
    pub words: Map<String, Vec<Delta>>,
    /// Per book and day, net adjusted tokens and their source.
    pub adjustments: Map<(usize, i32), (i64, u8)>,
}
impl Timeline {
    pub fn at(&self, s: &Shelf, i: usize, day: i32) -> Option<Counts> {
        if day < self.first || !s.books[i].profiled || s.books[i].counted.total == 0 {
            return None;
        }
        Some(
            self.days[i]
                .range(..=day)
                .next_back()
                .map_or_else(|| s.books[i].blank(), |(_, x)| *x),
        )
    }
    pub fn known(&self, k: &str, day: i32) -> bool {
        self.words
            .get(k)
            .and_then(|v| v.iter().rev().find(|x| x.day <= day))
            .is_some_and(|x| x.gain)
    }
    /// First and latest day the rule started to hold, and whether it does now.
    pub fn crossings(&self, s: &Shelf, i: usize, rule: Rule, today: i32) -> Option<Crossing> {
        let now = self.at(s, i, today)?;
        let mut first = None;
        let mut last = None;
        let mut on = false;
        let start = self.at(s, i, self.first)?;
        for (day, c) in std::iter::once((self.first, start)).chain(
            self.days[i]
                .range(self.first..=today)
                .map(|(d, c)| (*d, *c)),
        ) {
            let meets = rule.meets(c);
            if meets && !on {
                first.get_or_insert(day);
                last = Some(day)
            }
            on = meets
        }
        let first = first?;
        let before = self.at(s, i, first - 1);
        let (_, why) = self
            .adjustments
            .get(&(i, first))
            .copied()
            .unwrap_or_default();
        // For mixed days replay just the learning changes against yesterday.
        // A whole-book gain cannot stand in for the opening or a name change.
        let alone = why == 0
            || before.is_some_and(|mut c| {
                for (key, term) in &s.books[i].terms {
                    let Some(events) = self.words.get(key) else {
                        continue;
                    };
                    let start = events.partition_point(|d| d.day < first);
                    let mut known = start > 0 && events[start - 1].gain;
                    for d in events[start..].iter().take_while(|d| d.day == first) {
                        if d.reason == 0 && d.gain != known {
                            c.change(term, d.gain);
                            known = d.gain;
                        }
                    }
                }
                rule.meets(c)
            });
        let cause = if first == self.first {
            "Accessible at baseline"
        } else if s.books[i].info.added.is_some_and(|a| a > first) {
            "Added when already accessible"
        } else if alone {
            "Learning"
        } else {
            REASONS[why as usize]
        };
        Some(Crossing {
            first,
            last: last.unwrap_or(first),
            now: rule.meets(now),
            cause,
            before,
        })
    }
}
pub(super) struct Crossing {
    pub first: i32,
    pub last: i32,
    pub now: bool,
    pub cause: &'static str,
    pub before: Option<Counts>,
}
/// Whole percentages, and unknown running words per 1,000. A zero opening
/// switches that part off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rule {
    pub whole: i32,
    pub opening: i32,
    pub density: i32,
}
impl Rule {
    pub fn parse(s: &str) -> Option<Self> {
        let mut n = s.split('/').map(|x| x.parse::<i32>().ok());
        let r = Self {
            whole: n.next()??,
            opening: n.next()??,
            density: n.next()??,
        };
        (n.next().is_none() && r.valid()).then_some(r)
    }
    pub fn valid(self) -> bool {
        (1..=100).contains(&self.whole)
            && (0..=100).contains(&self.opening)
            && (0..=1000).contains(&self.density)
    }
    pub fn text(self) -> String {
        format!("{}/{}/{}", self.whole, self.opening, self.density)
    }
    pub fn meets(self, c: Counts) -> bool {
        c.total > 0
            && need_tokens(self.whole as f64, c.known, c.total) == 0
            && (self.opening == 0
                || c.opening > 0 && need_tokens(self.opening as f64, c.start, c.opening) == 0)
            && (c.total - c.known) * 1000 <= self.density as u64 * c.total
    }
}
pub(super) struct Plan<'a> {
    pub words: Vec<(&'a String, &'a Term)>,
    pub curve: Vec<Counts>,
    pub possible: bool,
}
/// The fewest words: the most frequent unknown words until the book reaches
/// its target, then the ones its opening uses most. Names are never studied.
/// `known` decides the starting point, so a past day can be planned too.
pub(super) fn plan(
    b: &Book,
    whole: i32,
    opening: i32,
    mut c: Counts,
    known: impl Fn(&str) -> bool,
) -> Plan<'_> {
    let mut words = vec![];
    let mut curve = vec![c];
    let whole_rule = Rule {
        whole,
        opening: 0,
        density: 1000,
    };
    let rule = Rule {
        opening,
        ..whole_rule
    };
    let mut left = b
        .terms
        .iter()
        .filter(|(k, t)| !t.name && !known(k))
        .collect::<Vec<_>>();
    left.sort_by_key(|(k, t)| {
        (
            std::cmp::Reverse(t.count),
            std::cmp::Reverse(t.opening),
            k.as_str(),
        )
    });
    let mut rest = left.into_iter().peekable();
    while !whole_rule.meets(c)
        && let Some((k, t)) = rest.next()
    {
        c.change(t, true);
        words.push((k, t));
        curve.push(c)
    }
    if opening > 0 && b.complete && !rule.meets(c) {
        let mut rest = rest.filter(|(_, t)| t.opening > 0).collect::<Vec<_>>();
        rest.sort_by_key(|(k, t)| (std::cmp::Reverse(t.opening), k.as_str()));
        for (k, t) in rest {
            if rule.meets(c) {
                break;
            }
            c.change(t, true);
            words.push((k, t));
            curve.push(c)
        }
    }
    Plan {
        words,
        curve,
        possible: rule.meets(c),
    }
}

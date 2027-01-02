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
//!
//! **Memory.** Of a book only its sums stay in memory. Its word list is in
//! [`store`] and is read again by the few pages that need it.
use super::*;
use hanstat_reading_core::lang::Lang;
use hanstat_stats::plan::{OPENING, need_tokens};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Streams serialized bytes directly into SHA-256 with zero intermediate buffer.
struct HashWriter(Sha256);
impl std::io::Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn digest_json(v: &impl Serialize) -> String {
    let mut w = HashWriter(Sha256::new());
    let _ = serde_json::to_writer(&mut w, v);
    w.0.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
mod authors;
pub(super) mod boards;
mod store;
#[cfg(test)]
mod tests;
pub(super) mod view;
pub use authors::{Authors, Unsaid};
pub(super) use store::{Days, Wanted};
use store::{Lists, Packed, Place, Spellings};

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
    list: Place,
    pub counted: Counts,
    /// The same edition with nothing known.
    pub blank: Counts,
    pub name_tokens: u64,
    /// About how many native units it has.
    pub length: i64,
}
/// The words of one book.
pub(super) type Terms = Map<Arc<str>, Term>;
#[derive(Clone, Debug)]
pub(super) struct Term {
    pub shown: Arc<str>,
    pub count: u64,
    pub opening: u64,
    pub first: Option<u32>,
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
        self.shift((t.count, t.opening, t.name), add)
    }
    fn shift(&mut self, (count, opening, name): (u64, u64, bool), add: bool) {
        // An unknown name is outside the denominator. A known one is inside.
        let step = |n: &mut u64, by: u64| *n = if add { *n + by } else { *n - by };
        step(&mut self.known, count);
        step(&mut self.start, opening);
        if name {
            step(&mut self.total, count);
            step(&mut self.opening, opening);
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
    spellings: Spellings,
    lists: Lists,
    made: Made,
    replayed: Mutex<Option<(String, Arc<Timeline>)>>,
    used: Used,
    /// True when built from lightweight catalog metadata (no per-book word lists).
    catalog_only: bool,
}
/// How often the whole Library uses each word and character.
#[derive(Default)]
pub(super) struct Used {
    pub words: HashMap<Arc<str>, Use>,
    /// Running words, without names that are not known.
    pub tokens: u64,
    /// By the character itself, or its simplified form in Chinese.
    pub chars: Map<char, CharUse>,
    pub running: u64,
    pub books: usize,
}
#[derive(Default)]
pub(super) struct Use {
    pub shown: Arc<str>,
    pub count: u64,
    pub books: u32,
    /// A name everywhere it is used, and not a known one.
    pub name: bool,
    /// A name in some book, whether known or not.
    named: bool,
    /// Known in some book, which is every book that has it.
    known: bool,
}
#[derive(Default)]
pub(super) struct CharUse {
    pub count: u64,
    /// As written in the books.
    pub forms: Map<char, u64>,
}
impl Shelf {
    /// Keeps the word lists in a temporary file in this folder.
    pub fn in_folder(dir: &std::path::Path) -> Self {
        Self {
            lists: Lists::in_folder(dir),
            ..Default::default()
        }
    }
    /// Lightweight metadata-only shelf built from a client `catalog` array
    /// (id, title, author, series, genre, finished, style, length) so Calendar,
    /// Timeline, Day, Explore, and non-reread Awards never load word profiles.
    pub(super) fn from_catalog(v: &Value) -> Option<Self> {
        let arr = v.as_array()?;
        let mut s = Self {
            catalog_only: true,
            ..Default::default()
        };
        for b in arr {
            let Some(id) = b["id"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let info = Edition {
                id: id.to_owned(),
                title: b["title"].as_str().unwrap_or_default().to_owned(),
                author: b["author"].as_str().unwrap_or_default().to_owned(),
                series: b["series"].as_str().unwrap_or_default().to_owned(),
                genre: b["genre"].as_str().unwrap_or_default().to_owned(),
                finished: b["finished"].as_i64().and_then(|n| i32::try_from(n).ok()),
                style: b["style"].as_f64().map(|n| n as f32),
                ..Default::default()
            };
            s.books.push(Book {
                info,
                length: b["length"].as_i64().unwrap_or(0),
                ..Default::default()
            });
        }
        Some(s)
    }
    pub(super) fn is_catalog_only(&self) -> bool {
        self.catalog_only
    }
    /// Index of a book currently in the Library (excluding finished-only catalog ghosts
    /// that carry no title).
    pub(super) fn live(&self, id: &str) -> Option<usize> {
        self.find(id)
            .filter(|&i| !self.books[i].info.title.trim().is_empty())
    }
    /// Title of a book currently in the Library.
    pub(super) fn live_title(&self, id: &str) -> Option<&str> {
        self.live(id).map(|i| self.books[i].info.title.as_str())
    }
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
        b.content = digest_json(&lines);
        let mut terms = Terms::new();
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
            let id = self.spellings.add(&key);
            let key = self.spellings[id].clone();
            let t = terms.entry(key).or_insert_with(|| Term {
                shown: {
                    let id = self.spellings.add(w);
                    self.spellings[id].clone()
                },
                count: 0,
                opening: 0,
                first: None,
                known: false,
                name,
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
                t.first = Some(t.first.map_or(s, |f| f.min(s)));
            }
            b.complete &= seen == n;
        }
        // A frozen set must notice when the names left out change. The words
        // alone do not say which ones are names.
        let names = terms
            .iter()
            .filter(|(_, t)| t.name)
            .map(|(k, _)| &**k)
            .collect::<Vec<_>>();
        b.settings += &format!(" · names {}", &digest_json(&names)[..8]);
        if !b.complete {
            terms.values_mut().for_each(|t| t.opening = 0)
        }
        for t in terms.values().filter(|t| !t.name) {
            b.blank.total += t.count;
            b.blank.opening += t.opening
        }
        b.counted = b.blank;
        for t in terms.values() {
            b.length += t.count as i64
                * hanstat_reading_core::tree::count_units(lang, &t.shown).max(1) as i64;
            if t.known {
                b.counted.change(t, true)
            } else if t.name {
                b.name_tokens += t.count
            }
        }
        self.count(&terms, lang.is_zh());
        b.list = self.pack(&terms);
        self.books.push(b)
    }
    fn pack(&mut self, terms: &Terms) -> Place {
        let mut list = vec![];
        for (k, t) in terms {
            Packed {
                word: self.spellings.add(k),
                shown: self.spellings.add(&t.shown),
                count: t.count,
                opening: t.opening,
                first: t.first,
                known: t.known,
                name: t.name,
            }
            .write(&mut list)
        }
        self.lists.keep(list)
    }
    /// Adds one book to what the whole Library uses.
    fn count(&mut self, terms: &Terms, zh: bool) {
        let u = &mut self.used;
        u.books += 1;
        for (k, t) in terms {
            let name = t.name && !t.known;
            let w = u.words.entry(k.clone()).or_insert_with(|| Use {
                shown: t.shown.clone(),
                name: true,
                ..Default::default()
            });
            w.count += t.count;
            w.books += 1;
            w.name &= name;
            w.named |= t.name;
            w.known |= t.known;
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
    /// The words of one book, read from the disk.
    pub(super) fn terms(&self, i: usize) -> Result<Terms> {
        let mut out = vec![];
        self.lists.each(&self.books[i].list, |p| {
            out.push((self.spellings[p.word].clone(), self.term(p)))
        })?;
        Ok(out.into_iter().collect())
    }
    fn term(&self, p: Packed) -> Term {
        Term {
            shown: self.spellings[p.shown].clone(),
            count: p.count,
            opening: p.opening,
            first: p.first,
            known: p.known,
            name: p.name,
        }
    }
    /// For [`Shelf::uses`]. A word answers to its place in this list.
    pub(super) fn wanted<'a>(&self, words: impl IntoIterator<Item = &'a str>) -> Wanted {
        Wanted::new(&self.spellings, words)
    }
    /// Those of the wanted words that a book has, by their place in the list.
    pub(super) fn uses(&self, i: usize, wanted: &Wanted) -> Result<Vec<(usize, Term)>> {
        let mut out = vec![];
        if !wanted.none() {
            self.lists.each(&self.books[i].list, |p| {
                if let Some(at) = wanted.at(p.word) {
                    out.push((at, self.term(p)))
                }
            })?;
            out.sort_by_key(|x| x.0)
        }
        Ok(out)
    }
    /// Every word of one book, without keeping any.
    pub(super) fn words(&self, i: usize, mut f: impl FnMut(&str)) -> Result<()> {
        self.lists
            .each(&self.books[i].list, |p| f(&self.spellings[p.word]))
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
        self.used.words.get(key).is_some_and(|w| w.named)
    }
    pub(super) fn used(&self) -> &Used {
        &self.used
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
        if self.catalog_only || self.books.iter().all(|b| !b.profiled) {
            return Ok(Arc::new(Timeline {
                first: today,
                observed: false,
                days: vec![Days::default(); self.books.len()],
                ..Default::default()
            }));
        }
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
        let t = Arc::new(self.replay(&roll.moves, first, today)?);
        *slot = Some((key, t.clone()));
        Ok(t)
    }
    fn replay(&self, moves: &[Movement], first: Option<i32>, today: i32) -> Result<Timeline> {
        let mut h = Timeline {
            first: first.unwrap_or(today),
            observed: first.is_some(),
            days: vec![Days::default(); self.books.len()],
            ..Default::default()
        };
        // What really changed. A word with several sources enters once.
        let mut known = Set::<&str>::new();
        let mut all = vec![];
        for m in moves {
            let hit = self.used.words.get_key_value(m.key.as_str()).or_else(|| {
                let folded = hanstat_reading_core::knowledge::fold(&m.key, true);
                (folded != m.key)
                    .then(|| self.used.words.get_key_value(folded.as_str()))
                    .flatten()
            });
            let Some((key, _)) = hit else {
                continue;
            };
            let gain = m.sign > 0;
            if if gain {
                known.insert(key)
            } else {
                known.remove(&**key)
            } {
                all.push((
                    key,
                    Delta {
                        day: m.day,
                        gain,
                        segment: m.segment as u8,
                        reason: reason(&m.reason),
                    },
                ))
            }
        }
        // The matcher behind the Overview decides what is known today (for
        // example while Anki is unavailable). The difference is never study.
        for (key, w) in &self.used.words {
            if w.known != known.contains(&**key) {
                all.push((
                    key,
                    Delta {
                        day: today,
                        gain: w.known,
                        segment: 4,
                        reason: reason("Current vocabulary"),
                    },
                ))
            }
        }
        // One book at a time: its words are read, matched with the changes
        // and dropped again.
        let mut changes = all
            .iter()
            .enumerate()
            .filter_map(|(n, (key, d))| Some((self.spellings.find(key)?, n, *d)))
            .collect::<Vec<_>>();
        changes.sort_by_key(|c| (c.0, c.1));
        let mut from = vec![0; self.spellings.len() + 1];
        for c in &changes {
            from[c.0 as usize + 1] += 1
        }
        for i in 1..from.len() {
            from[i] += from[i - 1]
        }
        for (i, b) in self.books.iter().enumerate().filter(|b| b.1.profiled) {
            let mut here = vec![];
            self.lists.each(&b.list, |p| {
                let w = p.word as usize;
                // For the learning alone, the word starts each day as it was.
                let (mut on, mut day, mut alone) = (false, i32::MIN, false);
                for (_, n, d) in &changes[from[w]..from[w + 1]] {
                    if day != d.day {
                        (day, alone) = (d.day, on)
                    }
                    on = d.gain;
                    let learned = d.reason == 0 && d.gain != alone;
                    if learned {
                        alone = d.gain
                    }
                    here.push((d.day, *n, *d, learned, (p.count, p.opening, p.name)))
                }
            })?;
            here.sort_by_key(|x| (x.0, x.1));
            let mut c = b.blank;
            for day in here.chunk_by(|a, b| a.0 == b.0) {
                let mut learned = c;
                let mut net = 0;
                let mut why = 0;
                for (.., d, counts, t) in day {
                    c.shift(*t, d.gain);
                    if d.reason != 0 {
                        net += t.0 as i64 * if d.gain { 1 } else { -1 };
                        why = d.reason
                    }
                    if *counts {
                        learned.shift(*t, d.gain)
                    }
                }
                h.days[i].push(day[0].0, c);
                if why != 0 {
                    h.adjustments
                        .insert((i, day[0].0), Adjusted { net, why, learned });
                }
            }
        }
        for (key, d) in all {
            h.words.entry(key.clone()).or_default().push(d)
        }
        Ok(h)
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
    pub days: Vec<Days>,
    pub words: Map<Arc<str>, Vec<Delta>>,
    /// By book and day.
    pub adjustments: Map<(usize, i32), Adjusted>,
}
/// A day on which a book changed by more than learning.
#[derive(Clone, Copy)]
pub(super) struct Adjusted {
    /// Running words that are no study.
    pub net: i64,
    /// Where they came from, in [`REASONS`].
    pub why: u8,
    /// The book with only the learning of this day.
    learned: Counts,
}
impl Timeline {
    pub fn at(&self, s: &Shelf, i: usize, day: i32) -> Option<Counts> {
        if day < self.first || !s.books[i].profiled || s.books[i].counted.total == 0 {
            return None;
        }
        Some(self.days[i].at(day).unwrap_or(s.books[i].blank))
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
        for (day, c) in
            std::iter::once((self.first, start)).chain(self.days[i].between(self.first, today))
        {
            let meets = rule.meets(c);
            if meets && !on {
                first.get_or_insert(day);
                last = Some(day)
            }
            on = meets
        }
        let first = first?;
        let before = self.at(s, i, first - 1);
        let adjusted = self.adjustments.get(&(i, first));
        // On a mixed day the learning has to be enough on its own.
        let alone = adjusted.is_none_or(|a| before.is_some() && rule.meets(a.learned));
        let cause = if first == self.first {
            "Accessible at baseline"
        } else if s.books[i].info.added.is_some_and(|a| a > first) {
            "Added when already accessible"
        } else if alone {
            "Learning"
        } else {
            REASONS[adjusted.map_or(0, |a| a.why as usize)]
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
    pub words: Vec<(&'a str, &'a Term)>,
    pub curve: Vec<Counts>,
    pub possible: bool,
}
/// The fewest words: the most frequent unknown words until the book reaches
/// its target, then the ones its opening uses most. Names are never studied.
/// `known` decides the starting point, so a past day can be planned too.
pub(super) fn plan<'a>(
    b: &Book,
    terms: &'a Terms,
    whole: i32,
    opening: i32,
    mut c: Counts,
    known: impl Fn(&str) -> bool,
) -> Plan<'a> {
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
    let mut left = terms
        .iter()
        .filter(|(k, t)| !t.name && !known(k))
        .collect::<Vec<_>>();
    left.sort_by_key(|(k, t)| {
        (
            std::cmp::Reverse(t.count),
            std::cmp::Reverse(t.opening),
            &***k,
        )
    });
    let mut rest = left.into_iter().peekable();
    while !whole_rule.meets(c)
        && let Some((k, t)) = rest.next()
    {
        c.change(t, true);
        words.push((&**k, t));
        curve.push(c)
    }
    if opening > 0 && b.complete && !rule.meets(c) {
        let mut rest = rest.filter(|(_, t)| t.opening > 0).collect::<Vec<_>>();
        rest.sort_by_key(|(k, t)| (std::cmp::Reverse(t.opening), &***k));
        for (k, t) in rest {
            if rule.meets(c) {
                break;
            }
            c.change(t, true);
            words.push((&**k, t));
            curve.push(c)
        }
    }
    Plan {
        words,
        curve,
        possible: rule.meets(c),
    }
}

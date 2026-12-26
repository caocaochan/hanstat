//! What happened when: the calendar, one day, records, the timeline, recaps
//! and achievements. All of them read one set of facts.
//!
//! **Listening.** The tracker can count listening as reading. Reading time and
//! volume follow that choice here too, as in every calendar of the app.
//!
//! **The daily goal** counts every language together, as on Home. Everything else
//! here belongs to one language.
//!
//! **New words** were marked by you or confirmed by Anki, and not known just
//! before. Each word counts once, on the first day. A finished book, a word
//! list, an import or a changed setting adds none.
//!
//! **Unavailable** is not zero. A day before the first record of its kind, and a
//! day after the last review import, has no value.
use super::{known::Known, shelf::Shelf, ui::*, *};
use hanstat_stats::stats::{Goal, format_int_commas as count};
use std::sync::Arc;
pub(in super::super) mod awards;
mod bests;
mod boards;
mod calendar;
mod day;
mod recap;
#[cfg(test)]
mod tests;
mod timeline;

pub(super) const TABS: [&str; 5] = ["Calendar", "Timeline", "Records", "Recap", "Achievements"];

/// One day of the tracker, in milliseconds and native units.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Read {
    pub ms: i64,
    pub heard_ms: i64,
    pub units: i64,
    pub heard: i64,
}
impl Read {
    fn add(&mut self, o: Self) {
        self.ms += o.ms;
        self.heard_ms += o.heard_ms;
        self.units += o.units;
        self.heard += o.heard;
    }
    pub fn any(self) -> bool {
        self.ms + self.heard_ms > 0 || self.units + self.heard > 0
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Measure {
    Time,
    Volume,
    Listening,
    Known,
    Mature,
    Reviews,
    Lookups,
    Cards,
    Finished,
    Goals,
}
pub(super) const MEASURES: [(Measure, &str); 10] = [
    (Measure::Time, "Reading time"),
    (Measure::Volume, "Volume"),
    (Measure::Listening, "Listening"),
    (Measure::Known, "New words"),
    (Measure::Mature, "New mature words"),
    (Measure::Reviews, "Reviews"),
    (Measure::Lookups, "Lookups"),
    (Measure::Cards, "Cards"),
    (Measure::Finished, "Books finished"),
    (Measure::Goals, "Goals reached"),
];
impl Measure {
    pub fn parse(s: &str) -> Self {
        MEASURES
            .iter()
            .find(|m| m.1 == s)
            .map_or(Self::Time, |m| m.0)
    }
    pub fn name(self) -> &'static str {
        MEASURES.iter().find(|m| m.0 == self).unwrap().1
    }
}
/// A goal or milestone that was reached.
#[derive(Clone, Debug)]
pub(in super::super) struct Reached {
    pub day: i32,
    pub text: String,
    /// The goal, what reaching it is called and when it was due.
    pub id: String,
    pub name: String,
    pub due: Option<i32>,
}
pub(super) struct Facts {
    pub today: i32,
    pub listening: bool,
    pub daily: Vec<Goal>,
    pub days: Map<i32, Read>,
    /// Every language together, for the daily goal.
    pub everything: Map<i32, Read>,
    /// By current book id, then day.
    pub books: Map<String, Map<i32, Read>>,
    pub known: Map<i32, Vec<String>>,
    pub mature: Map<i32, Vec<String>>,
    /// Compact per-day counts used by Calendar when word names aren't needed.
    known_counts: Option<Map<i32, i64>>,
    mature_counts: Option<Map<i32, i64>>,
    first_any: Option<i32>,
    pub words_from: Option<i32>,
    pub reviews: Map<i32, i64>,
    pub reviewed: Option<(i32, i32)>,
    pub lookups: Map<i32, i64>,
    pub cards: Map<i32, i64>,
    /// The first day lookups and cards were recorded.
    pub tracked: Option<i32>,
    /// Places in the shelf.
    pub finished: Map<i32, Vec<usize>>,
    pub goals: Vec<Reached>,
    pub k: Arc<Known>,
    unit: hanstat_reading_core::lang::CountUnit,
}
impl Facts {
    pub fn load(x: &Ctx, s: &Shelf) -> Result<Self> {
        Self::load_with_looks(x, s, None)
    }
    /// Lightweight loader for Calendar: only loads the selected measure and
    /// reading/goal totals, avoiding full vocabulary/Anki/lookup/books loads.
    pub fn load_calendar(x: &Ctx, s: &Shelf, measure: Measure) -> Result<Self> {
        let t = &x.v["tracker"];
        let mut days = Map::<i32, Read>::new();
        let mut stmt = x.c.prepare(
            "SELECT day,sum(ms),sum(listening),sum(units),sum(heard) FROM native \
             WHERE lang=?1 AND session='' AND day<=?2 GROUP BY day",
        )?;
        for row in stmt.query_map(params![x.lang, x.today], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                Read {
                    ms: r.get(1)?,
                    heard_ms: r.get(2)?,
                    units: r.get(3)?,
                    heard: r.get(4)?,
                },
            ))
        })? {
            let (day, r) = row?;
            if r.any() {
                days.insert(day, r);
            }
        }
        let mut everything = Map::<i32, Read>::new();
        let mut stmt = x.c.prepare(
            "SELECT day,sum(ms),sum(listening),sum(units),sum(heard) FROM native \
             WHERE session='' AND day<=? GROUP BY day",
        )?;
        for row in stmt.query_map([x.today], |r| {
            Ok((
                r.get(0)?,
                Read {
                    ms: r.get(1)?,
                    heard_ms: r.get(2)?,
                    units: r.get(3)?,
                    heard: r.get(4)?,
                },
            ))
        })? {
            let (day, r) = row?;
            everything.insert(day, r);
        }
        let mut finished = Map::<i32, Vec<usize>>::new();
        for (i, b) in s.books.iter().enumerate() {
            if let Some(d) = b.info.finished.filter(|d| *d <= x.today) {
                finished.entry(d).or_default().push(i)
            }
        }
        let (known_counts, mature_counts, words_from) =
            if matches!(measure, Measure::Known | Measure::Mature) {
                let vd = vocab_daily(x.c, x.lang, x.today)?;
                (Some(vd.fresh), Some(vd.matured), vd.first)
            } else {
                (None, None, None)
            };
        let (reviews, reviewed) = if measure == Measure::Reviews {
            let (r, until) = reviews::daily_counts(x.c, x.lang, x.today)?;
            let span = r.keys().next().map(|d| (*d, until.min(x.today)));
            (r, span)
        } else {
            (Map::new(), None)
        };
        let lookups = if measure == Measure::Lookups {
            let aliases = x.aliases()?;
            let whole = Ctx { end: x.today, ..*x };
            let mut m = Map::<i32, i64>::new();
            for l in reading::looks(&whole, &aliases)?.0 {
                *m.entry(l.day).or_default() += 1;
            }
            m
        } else {
            Map::new()
        };
        let cards = if measure == Measure::Cards {
            mining::created(x.c, x.lang, x.today)?
        } else {
            Map::new()
        };
        let tracked = if matches!(measure, Measure::Lookups | Measure::Cards) {
            x.c.query_row(
                "SELECT min(day) FROM daily WHERE lang=? AND kind IN ('watch','lookup','save','card')",
                [x.lang],
                |r| r.get(0),
            )?
        } else {
            None
        };
        let goals = if measure == Measure::Goals {
            super::super::targets::reached(x.c, x.l, x.today)?
        } else {
            vec![]
        };
        let first_any: Option<i32> = x.c.query_row(
            "SELECT min(day) FROM daily WHERE lang=? AND day<=?",
            params![x.lang, x.today],
            |r| r.get(0),
        )?;
        Ok(Self {
            today: x.today,
            listening: t["listening"] == true,
            daily: t["goals"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| {
                    Some(Goal {
                        from_day: g[0].as_i64()?.try_into().ok()?,
                        minutes: g[1].as_u64()?.try_into().ok()?,
                        chars: g[2].as_u64()?,
                    })
                })
                .collect(),
            days,
            everything,
            books: Map::new(),
            known: Map::new(),
            mature: Map::new(),
            known_counts,
            mature_counts,
            first_any,
            words_from,
            reviewed,
            reviews,
            lookups,
            cards,
            tracked,
            finished,
            goals,
            k: Arc::new(Known::default()),
            unit: x.l.spec().count_unit,
        })
    }
    pub fn load_with_looks(
        x: &Ctx,
        s: &Shelf,
        preloaded_looks: Option<&[reading::Look]>,
    ) -> Result<Self> {
        let t = &x.v["tracker"];
        let k = Known::load(x.c, x.lang, x.today)?;
        let aliases = x.aliases()?;
        let mut days = Map::<i32, Read>::new();
        let mut books = Map::<String, Map<i32, Read>>::new();
        let mut stmt = x.c.prepare(
            "SELECT book,day,ms,listening,units,heard FROM native WHERE lang=? AND session='' AND day<=?",
        )?;
        for row in stmt.query_map(params![x.lang, x.today], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i32>(1)?,
                Read {
                    ms: r.get(2)?,
                    heard_ms: r.get(3)?,
                    units: r.get(4)?,
                    heard: r.get(5)?,
                },
            ))
        })? {
            let (book, day, r) = row?;
            if !r.any() {
                continue;
            }
            days.entry(day).or_default().add(r);
            let book = aliases.get(&book).cloned().unwrap_or(book);
            books
                .entry(book)
                .or_default()
                .entry(day)
                .or_default()
                .add(r);
        }
        let mut everything = Map::<i32, Read>::new();
        let mut stmt = x.c.prepare(
            "SELECT day,sum(ms),sum(listening),sum(units),sum(heard) FROM native WHERE session='' AND day<=? GROUP BY day",
        )?;
        for row in stmt.query_map([x.today], |r| {
            Ok((
                r.get(0)?,
                Read {
                    ms: r.get(1)?,
                    heard_ms: r.get(2)?,
                    units: r.get(3)?,
                    heard: r.get(4)?,
                },
            ))
        })? {
            let (day, r) = row?;
            everything.insert(day, r);
        }
        let by_day = |v: Vec<(&str, i32)>| {
            let mut out = Map::<i32, Vec<String>>::new();
            for (w, d) in v {
                out.entry(d).or_default().push(w.to_owned())
            }
            out
        };
        let (reviews, until) = reviews::daily_counts(x.c, x.lang, x.today)?;
        let mut lookups = Map::<i32, i64>::new();
        if let Some(loaded) = preloaded_looks {
            for l in loaded {
                *lookups.entry(l.day).or_default() += 1
            }
        } else {
            let whole = Ctx { end: x.today, ..*x };
            for l in reading::looks(&whole, &aliases)?.0 {
                *lookups.entry(l.day).or_default() += 1
            }
        }
        let mut finished = Map::<i32, Vec<usize>>::new();
        for (i, b) in s.books.iter().enumerate() {
            if let Some(d) = b.info.finished.filter(|d| *d <= x.today) {
                finished.entry(d).or_default().push(i)
            }
        }
        Ok(Self {
            today: x.today,
            listening: t["listening"] == true,
            daily: t["goals"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| {
                    Some(Goal {
                        from_day: g[0].as_i64()?.try_into().ok()?,
                        minutes: g[1].as_u64()?.try_into().ok()?,
                        chars: g[2].as_u64()?,
                    })
                })
                .collect(),
            days,
            everything,
            books,
            known: by_day(k.fresh(i32::MIN, x.today).into_iter().map(|g| (g.0, g.1)).collect()),
            mature: by_day(k.matured_first()),
            known_counts: None,
            mature_counts: None,
            first_any: None,
            words_from: k.first.map(|f| f.0),
            reviewed: reviews.keys().next().map(|d| (*d, until.min(x.today))),
            reviews,
            lookups,
            cards: mining::created(x.c, x.lang, x.today)?,
            tracked: x.c.query_row(
                "SELECT min(day) FROM daily WHERE lang=? AND kind IN ('watch','lookup','save','card')",
                [x.lang],
                |r| r.get(0),
            )?,
            finished,
            goals: super::super::targets::reached(x.c, x.l, x.today)?,
            k,
            unit: x.l.spec().count_unit,
        })
    }
    /// The first day something was recorded at all.
    pub fn first(&self) -> i32 {
        [
            self.days.keys().next().copied(),
            self.words_from,
            self.reviewed.map(|r| r.0),
            self.tracked,
            self.finished.keys().next().copied(),
            self.first_any,
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(self.today)
    }
    pub fn read(&self, day: i32) -> Read {
        self.days.get(&day).copied().unwrap_or_default()
    }
    pub fn time(&self, r: Read) -> i64 {
        r.ms + if self.listening { r.heard_ms } else { 0 }
    }
    pub fn volume(&self, r: Read) -> i64 {
        r.units + if self.listening { r.heard } else { 0 }
    }
    pub fn goal(&self, day: i32) -> Option<Goal> {
        hanstat_stats::stats::goal_in(&self.daily, day)
    }
    pub fn goal_met(&self, day: i32) -> bool {
        let r = self.everything.get(&day).copied().unwrap_or_default();
        self.goal(day)
            .is_some_and(|g| g.met_values(self.time(r) as f64 / 1000., self.volume(r) as u64))
    }
    /// A day that counts for the reading streak, as on Home.
    pub fn read_on(&self, day: i32) -> bool {
        self.time(self.read(day)) as f64 >= hanstat_stats::stats::DAY_READ_SECS * 1000.
    }
    pub fn from(&self, m: Measure) -> Option<i32> {
        use Measure::*;
        match m {
            Time | Volume | Listening => self.days.keys().next().copied(),
            Known | Mature => self.words_from,
            Reviews => self.reviewed.map(|r| r.0),
            Lookups | Cards => self.tracked,
            // A finish or a goal has its own date. Before the first there is none.
            Finished => self.finished.keys().next().copied(),
            Goals => self.goals.iter().map(|g| g.day).min(),
        }
    }
    pub fn value(&self, m: Measure, day: i32) -> Option<i64> {
        use Measure::*;
        if day > self.today
            || self.from(m).is_none_or(|f| day < f)
            || m == Reviews && self.reviewed.is_some_and(|r| day > r.1)
        {
            return None;
        }
        let len = |v: &Map<i32, Vec<String>>| v.get(&day).map_or(0, |v| v.len() as i64);
        Some(match m {
            Time => self.time(self.read(day)),
            Volume => self.volume(self.read(day)),
            Listening => self.read(day).heard_ms,
            Known => self
                .known_counts
                .as_ref()
                .map_or_else(|| len(&self.known), |c| c.get(&day).copied().unwrap_or(0)),
            Mature => self
                .mature_counts
                .as_ref()
                .map_or_else(|| len(&self.mature), |c| c.get(&day).copied().unwrap_or(0)),
            Reviews => self.reviews.get(&day).copied().unwrap_or(0),
            Lookups => self.lookups.get(&day).copied().unwrap_or(0),
            Cards => self.cards.get(&day).copied().unwrap_or(0),
            Finished => self.finished.get(&day).map_or(0, |v| v.len() as i64),
            Goals => self.goals.iter().filter(|g| g.day == day).count() as i64,
        })
    }
    /// The total of the days that have a value, and how many have.
    pub fn sum(&self, m: Measure, from: i32, to: i32) -> (i64, i32) {
        let mut out = (0, 0);
        for n in (from..=to.min(self.today)).filter_map(|d| self.value(m, d)) {
            out.0 += n;
            out.1 += 1
        }
        out
    }
    pub fn text(&self, m: Measure, n: i64) -> String {
        use Measure::*;
        match m {
            Time | Listening if n == 0 => "0 min".into(),
            Time | Listening => duration(n),
            Volume => format!("{} {}", count(n as u64), self.unit.plural()),
            Known => plural(n as usize, "new word"),
            Mature => plural(n as usize, "new mature word"),
            Reviews => plural(n as usize, "review"),
            Lookups => plural(n as usize, "lookup"),
            Cards => plural(n as usize, "card"),
            Finished => plural(n as usize, "book") + " finished",
            Goals => plural(n as usize, "goal") + " reached",
        }
    }
    /// The words of a measure whose name does not say what it follows.
    pub fn note(&self, m: Measure) -> &'static str {
        use Measure::*;
        match m {
            Time | Volume if self.listening => {
                "Listening is included, as you chose for your daily goal."
            }
            Time | Volume => "Silent reading. Listening has its own calendar.",
            Listening => "Read aloud, whether or not it counts for your goal.",
            Known => {
                "Marked by you or confirmed by Anki. Finished books, word lists and imports add none."
            }
            Mature => "The first day each word became mature in Anki.",
            Reviews => "From your imported review history.",
            Lookups => "A word opened again within a minute counts once.",
            Cards => "Notes made in 夜读.",
            Finished => "By the finish date of books in your Library.",
            Goals => "Goals and milestones reached. The ring marks the daily goal.",
        }
    }
}
pub(super) fn title(x: &Ctx, s: &Shelf, id: &str) -> Option<String> {
    let book = s.find(id).map(|i| s.books[i].info.title.clone());
    book.or_else(|| x.comic(id))
}
pub(in super::super) fn weekday(day: i32) -> &'static str {
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ][crate::schedule::weekday(day)]
}
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub(super) fn year(day: i32) -> i32 {
    date(day)[..4].parse().unwrap_or(1970)
}
pub(super) fn month(day: i32) -> usize {
    date(day)[5..7].parse().unwrap_or(1)
}
pub(in super::super) fn month_name(day: i32) -> String {
    format!("{} {}", MONTHS[month(day) - 1], year(day))
}
/// The day these pages look at.
pub(super) fn shown(x: &Ctx) -> i32 {
    x.num("shown", x.today).clamp(0, x.today)
}
/// A press on a day opens it beside or over the page.
pub(super) fn open_day(day: i32) -> Value {
    json!({ "day": day })
}
/// Earlier and later periods around the one shown.
fn steps(x: &Ctx, (from, to): (i32, i32), first: i32) -> Value {
    let mut b = vec![];
    if from > first {
        b.push(button(
            "Earlier",
            json!({"shown":from-1,"day":null,"page":0}),
            false,
        ))
    }
    if to < x.today {
        b.push(button(
            "Later",
            json!({"shown":to+1,"day":null,"page":0}),
            false,
        ));
        b.push(button(
            "Today",
            json!({"shown":x.today,"day":null,"page":0}),
            false,
        ))
    }
    buttons(b)
}
pub(super) fn show(
    x: &Ctx,
    s: &Shelf,
    tab: &str,
    out: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    if tab == "Calendar" {
        let m = Measure::parse(x.text("heat_by", ""));
        let f = Facts::load_calendar(x, s, m)?;
        calendar::show(x, &f, out, rows);
        out["board"] = boards::calendar(x, &f)?;
        return Ok(());
    }
    let f = Facts::load(x, s)?;
    match tab {
        "Timeline" => timeline::show(x, s, &f, out, rows)?,
        "Records" => out["board"] = bests::show(x, s, &f, rows)?,
        "Recap" => recap::show(x, s, &f, out, rows)?,
        _ => out["board"] = awards::show(x, s, &f, rows)?,
    }
    Ok(())
}
/// The day opened over the current page.
pub(super) fn day(x: &Ctx, s: &Shelf, day: i32, rows: &mut Vec<Value>) -> Result<Value> {
    let whole = Ctx { end: x.today, ..*x };
    let data = reading::load(&whole, Some(s))?;
    let f = Facts::load_with_looks(x, s, Some(&data.looks))?;
    day::show(x, s, &f, &data, day.clamp(0, x.today), rows)
}
pub(super) fn command(x: &Ctx, cmd: &Value) -> Result<Option<Value>> {
    awards::command(x, cmd)
}

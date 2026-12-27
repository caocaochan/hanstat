//! The page Statistics: what was remembered, done and learned, and what
//! comes. Of all decks or one, of all languages or one.
//!
//! The log of the last 64 weeks is read once and summed on the way. Nothing
//! of it is kept.

use crate::browse::{State, langs};
use crate::day::{DAY, Today};
use crate::desk::Desk;
use crate::fit::Histories;
use crate::memory::Models;
use crate::queue;
use crate::rules::{Decks, Rules};
use crate::store::{How, Review, made_at};
use crate::today::{COMING, MATURE, PAST, Square, calendar, streaks};
use crate::{Result, Store};
use hanstat_reading_core::{lang::Lang, script};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Days that "Coming up" shows.
pub const AHEAD: usize = 30;
const WEEK: i32 = 7;
const MONTH: i32 = 30;
const YEAR: i32 = 365;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Scope {
    /// With the decks inside it.
    pub deck: Option<i64>,
    pub lang: Option<Lang>,
}

/// Answers, and how many of them weren't Again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Kept {
    pub known: u32,
    pub all: u32,
}

impl Kept {
    fn add(&mut self, known: bool) {
        self.all += 1;
        self.known += u32::from(known);
    }
    pub fn part(self) -> Option<f64> {
        (self.all > 0).then(|| f64::from(self.known) / f64::from(self.all))
    }
    /// "91%", or "—" without answers.
    pub fn percent(self) -> String {
        self.part()
            .map_or("—".into(), |p| format!("{}%", (p * 100.0).round()))
    }
}

/// Characters by how well the words with them are known.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Characters {
    pub lang: Lang,
    /// The most frequent characters of the language, in this order.
    pub all: String,
    /// For each: 0 not yet, 1 learning, 2 young, 3 mature.
    pub how: Vec<u8>,
    /// How many there are of each.
    pub counts: [u32; 4],
}

impl Characters {
    /// With a card that was begun.
    pub fn begun(&self) -> u32 {
        self.counts[1..].iter().sum()
    }
}

/// The columns of "True retention".
pub const SPANS: [&str; 4] = ["Today", "Week", "Month", "Year"];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Statistics {
    pub day: i32,
    /// The chance the user wants.
    pub target: f64,
    /// Repeats of the last 30 days.
    pub remembered: Kept,
    /// Of all decks, whatever is chosen: it is about the user.
    pub streak: u32,
    pub best: u32,
    /// The last seven days.
    pub week_ms: u64,
    pub week_answers: u32,
    /// Milliseconds.
    pub pace: Option<u32>,
    /// Cards, as [`State::ALL`]; leeches are among the others too.
    pub states: [u32; 6],
    /// How many more cards are mature than 30 days ago.
    pub matured: i32,
    pub calendar: Vec<Square>,
    /// Cards that come back, from today on. Today has all that waits.
    pub coming: Vec<u32>,
    /// A day, on average, without today.
    pub coming_mean: u32,
    /// Young, mature and all, for each of [`SPANS`].
    pub retention: [[Kept; 4]; 3],
    /// Answers of the last year by hour of the day.
    pub hours: Vec<Kept>,
    pub characters: Option<Characters>,
}

/// Which cards count.
struct Those {
    /// `None`: all, also those that were deleted.
    cards: Option<HashSet<i64>>,
    decks: Option<HashSet<i64>>,
}

impl Those {
    fn read(db: &Connection, decks: &Decks, scope: Scope) -> Result<Self> {
        let inside = scope.deck.map(|deck| {
            let ids = decks.iter().map(|d| d.id);
            ids.filter(|&id| decks.path(id).any(|p| p.id == deck))
                .collect::<HashSet<i64>>()
        });
        if scope == Scope::default() {
            return Ok(Self {
                cards: None,
                decks: None,
            });
        }
        let mut cards = HashSet::new();
        let langs = scope.lang.map(|_| langs(db)).transpose()?;
        let mut q = db.prepare_cached("SELECT id,note,deck FROM cards")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let note: i64 = r.get(1)?;
            if inside
                .as_ref()
                .is_none_or(|i| r.get(2).is_ok_and(|d: i64| i.contains(&d)))
                && langs
                    .as_ref()
                    .is_none_or(|l| l.get(&note).copied() == scope.lang)
            {
                cards.insert(r.get(0)?);
            }
        }
        // Which deck a deleted card was in isn't known any more.
        if let (Some(lang), None) = (scope.lang, scope.deck) {
            let sql = "SELECT id FROM gone WHERE what='card' AND lang=?1";
            let mut q = db.prepare_cached(sql)?;
            for id in q.query_map([lang.tag()], |r| r.get(0))? {
                cards.insert(id?);
            }
        }
        Ok(Self {
            cards: Some(cards),
            decks: inside,
        })
    }

    fn has(&self, card: i64) -> bool {
        self.cards.as_ref().is_none_or(|c| c.contains(&card))
    }
}

/// `offset`: minutes the local time is ahead of UTC at a moment.
pub fn read(
    db: &Connection,
    scope: Scope,
    today: &Today,
    offset: &dyn Fn(i64) -> i32,
) -> Result<Statistics> {
    let decks = Decks::read(db)?;
    let those = Those::read(db, &decks, scope)?;
    let (streak, best) = streaks(db, today.day)?;
    let mut out = Statistics {
        day: today.day,
        target: scope
            .deck
            .map_or(decks.rules.retention, |d| decks.retention(d)),
        remembered: Kept::default(),
        streak,
        best,
        week_ms: 0,
        week_answers: 0,
        pace: queue::pace(db)?,
        states: [0; 6],
        matured: 0,
        calendar: vec![],
        coming: vec![0; AHEAD],
        coming_mean: 0,
        retention: Default::default(),
        hours: vec![Kept::default(); 24],
        characters: None,
    };
    let mut days: BTreeMap<i32, u32> = BTreeMap::new();
    let monday = today.day - crate::day::weekday(today.day) as i32;
    let from = monday - 7 * PAST;
    // Ids are times, so the last weeks lie together at the end of the table.
    // Two days earlier: a day is counted where the user was.
    let first = ((i64::from(from) - 2) * DAY) << 20;
    let mut q = db.prepare_cached(
        "SELECT id,card,day,how,rating,took,days_before,days_after FROM reviews WHERE id>=?1",
    )?;
    let mut rows = q.query([first])?;
    // The clock of a day changes twice a year.
    let mut clock = (i32::MIN, 0i64);
    while let Some(r) = rows.next()? {
        let day: i32 = r.get(2)?;
        if day < from || day > today.day || !those.has(r.get(1)?) {
            continue;
        }
        let (how, rating): (u8, u8) = (r.get(3)?, r.get(4)?);
        let ago = today.day - day;
        let before: f64 = r.get(6)?;
        if ago < MONTH && how != How::Practice as u8 {
            let after: f64 = r.get(7)?;
            out.matured += i32::from(after >= MATURE) - i32::from(before >= MATURE);
        }
        if rating == 0 || how > How::Practice as u8 {
            continue;
        }
        *days.entry(day).or_default() += 1;
        if ago < WEEK {
            out.week_ms += r.get::<_, u64>(5)?;
            out.week_answers += 1;
        }
        if ago >= YEAR {
            continue;
        }
        let at = made_at(r.get(0)?);
        if clock.0 != day {
            clock = (day, i64::from(offset(at)) * 60_000);
        }
        let hour = (at + clock.1).rem_euclid(DAY) / (DAY / 24);
        out.hours[hour as usize].add(rating > 1);
        if how == How::Review as u8 {
            let known = rating > 1;
            let spans = [1, WEEK, MONTH, YEAR];
            for (n, _) in spans.iter().enumerate().filter(|(_, days)| ago < **days) {
                out.retention[usize::from(before >= MATURE)][n].add(known);
                out.retention[2][n].add(known);
            }
        }
    }
    out.remembered = out.retention[2][2];

    let active = decks.active(None);
    let mut coming: BTreeMap<i32, u32> = BTreeMap::new();
    let mut q = db.prepare_cached("SELECT id,deck,paused,due_day,due_at,days,lapses FROM cards")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        if !those.has(r.get(0)?) {
            continue;
        }
        let (due, days): (Option<i32>, f64) = (r.get(3)?, r.get(5)?);
        let far = State::far(due, r.get(4)?, days);
        let paused: bool = r.get(2)?;
        out.states[if paused { State::Paused } else { far } as usize] += 1;
        if r.get::<_, u32>(6)? >= crate::browse::LEECH && far != State::Mature {
            out.states[State::Leech as usize] += 1;
        }
        if let Some(due) = due
            && !paused
            && active.contains(&r.get(1)?)
        {
            *coming.entry(due.max(today.day)).or_default() += 1;
        }
    }
    for (&day, &n) in &coming {
        if let Some(bar) = out.coming.get_mut((day - today.day) as usize) {
            *bar += n;
        }
    }
    let later: u32 = out.coming[1..].iter().sum();
    out.coming_mean = (f64::from(later) / (AHEAD - 1) as f64).round() as u32;
    coming.remove(&today.day);
    coming.retain(|day, _| *day <= today.day + 7 * (COMING + 1));
    out.calendar = calendar(today.day, &days, &coming);
    out.characters = characters(db, scope.lang, &those)?;
    Ok(out)
}

fn frequent(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Zh => Some(include_str!("../../../data/Characters-zh.txt")),
        Lang::Ja => Some(include_str!("../../../data/Characters-ja.txt")),
        _ => None,
    }
}

/// `None`: there are no cards in a language with such characters.
fn characters(db: &Connection, lang: Option<Lang>, those: &Those) -> Result<Option<Characters>> {
    // Of all languages the one with more cards.
    let langs: Vec<Lang> = [Lang::Zh, Lang::Ja]
        .into_iter()
        .filter(|l| lang.is_none_or(|lang| lang == *l))
        .collect();
    let mut found: Vec<(u32, Lang, HashMap<char, u8>)> = vec![];
    for lang in langs {
        let mut q = db.prepare_cached(
            "SELECT h.word,c.id,c.deck,c.due_day,c.due_at,c.days FROM cards c JOIN heads h ON h.note=c.note
             WHERE h.lang=?1 AND h.real",
        )?;
        let (mut cards, mut how) = (0, HashMap::new());
        let mut rows = q.query([lang.tag()])?;
        while let Some(r) = rows.next()? {
            if let Some(decks) = &those.decks
                && !decks.contains(&r.get(2)?)
            {
                continue;
            }
            cards += 1;
            let far = match State::far(r.get(3)?, r.get(4)?, r.get(5)?) {
                State::New => continue,
                State::Learning => 1,
                State::Young => 2,
                _ => 3,
            };
            for c in r.get_ref(0)?.as_str().unwrap_or("").chars() {
                let c = if lang == Lang::Zh {
                    script::fold_t2s_char(c)
                } else {
                    c
                };
                let known: &mut u8 = how.entry(c).or_default();
                *known = far.max(*known);
            }
        }
        if cards > 0 {
            found.push((cards, lang, how));
        }
    }
    let Some((_, lang, known)) = found.into_iter().rev().max_by_key(|f| f.0) else {
        return Ok(None);
    };
    let lines = frequent(lang).unwrap_or("").lines();
    let all: String = lines.filter(|l| !l.starts_with('#')).collect();
    let how: Vec<u8> = all
        .chars()
        .map(|c| known.get(&c).copied().unwrap_or(0))
        .collect();
    let mut counts = [0; 4];
    for &h in &how {
        counts[usize::from(h)] += 1;
    }
    Ok(Some(Characters {
        lang,
        all,
        how,
        counts,
    }))
}

/// Repeats for which FSRS-7 said about the same chance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Band {
    /// Percent.
    pub from: u8,
    pub to: u8,
    /// The mean of what it said.
    pub said: f64,
    pub was: Kept,
}

/// How well the prediction fits.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Prediction {
    pub bands: Vec<Band>,
    pub answers: u32,
    /// How far said and true chance are apart, in percent, on average.
    pub off: f64,
}

/// Cards looked at. With 20 answers each that is plenty for eight numbers.
const SAMPLE: usize = 1500;
const BANDS: [u8; 9] = [0, 50, 70, 80, 85, 90, 95, 98, 100];

/// Plays the answers of some cards through and compares. Takes longer than
/// the rest of the page.
pub fn prediction(db: &Connection, scope: Scope) -> Result<Prediction> {
    let decks = Decks::read(db)?;
    let those = Those::read(db, &decks, scope)?;
    let models = Models::read(db)?;
    let mut cards = vec![];
    {
        let mut q = db.prepare_cached(
            "SELECT c.id,h.lang FROM cards c JOIN heads h ON h.note=c.note WHERE c.reps>1",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            if those.has(id) {
                let lang = r.get_ref(1)?.as_str_or_null()?;
                cards.push((id, lang.and_then(Lang::from_code)));
            }
        }
    }
    // The same cards each time, so that the numbers don't jump.
    let nth = cards.len().div_ceil(SAMPLE).max(1);
    cards.sort_unstable_by_key(|c| (c.0 >> 20).wrapping_mul(7919) % 1_000_003);
    let mut each: HashMap<Option<Lang>, Histories> = HashMap::new();
    for (id, lang) in cards.into_iter().step_by(nth) {
        let of = each.entry(lang).or_default();
        of.add(&Review::of_card(db, id)?);
    }
    let mut sums = [(0.0, Kept::default()); BANDS.len() - 1];
    for (lang, h) in each {
        for (said, known) in h.predictions(models.of(lang))? {
            let percent = said * 100.0;
            let n = BANDS[1..BANDS.len() - 1]
                .iter()
                .filter(|b| percent >= f64::from(**b))
                .count();
            sums[n].0 += said;
            sums[n].1.add(known);
        }
    }
    let mut out = Prediction::default();
    let mut off = 0.0;
    for (n, (said, was)) in sums.into_iter().enumerate() {
        let Some(part) = was.part() else { continue };
        let said = said / f64::from(was.all);
        out.answers += was.all;
        off += (said - part).abs() * f64::from(was.all);
        out.bands.push(Band {
            from: BANDS[n],
            to: BANDS[n + 1],
            said,
            was,
        });
    }
    if out.answers > 0 {
        out.off = off / f64::from(out.answers) * 100.0;
    }
    Ok(out)
}

impl Desk {
    /// Reads on a connection of its own: a page that opens meanwhile doesn't
    /// wait for the log.
    pub fn statistics(self: &Arc<Self>, scope: Scope) -> Result<Statistics> {
        self.flush();
        let mut db = Store::reader(&self.places.cards)?;
        if crate::today::needs_rebucket(&db)? {
            drop(db);
            self.rebucket_now()?;
            db = Store::reader(&self.places.cards)?;
        }
        let today = self.today(&Rules::read(&db)?);
        let offset = self.offset();
        read(&db, scope, &today, &|ms| offset(ms))
    }

    pub fn prediction(self: &Arc<Self>, scope: Scope) -> Result<Prediction> {
        self.flush();
        prediction(&Store::reader(&self.places.cards)?, scope)
    }
}

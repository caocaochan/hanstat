//! What the start page shows: what waits, the decks, what was done and what
//! comes.

use crate::card::short;
use crate::day::{Today, weekday};
use crate::queue::{self, Counts};
use crate::rules::{Decks, Rules};
use crate::search;
use crate::store::{Act, Deck, Kind, Note, Role, get, made_at};
use crate::{Result, catchup};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Weeks of the calendar, before this one and after it.
pub(crate) const PAST: i32 = 64;
pub(crate) const COMING: i32 = 14;
/// As in Anki.
pub const MATURE: f64 = 21.0;
const OPEN: &str = "open decks";
/// The answers of each day before today, as `<last day> <JSON>`: counting a
/// million rows takes longer than opening the page may.
const COUNTED: &str = "counted days";
/// Set when sync changed `day_starts` without a timezone offset available, so
/// the next `Desk` open/read re-buckets `reviews.day`.
const NEEDS_REBUCKET: &str = "rebucket reviews";

/// A deck with everything inside it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub id: i64,
    pub parent: Option<i64>,
    pub name: String,
    pub lang: Option<Lang>,
    /// 0 for one that is in no other.
    pub depth: u32,
    pub inside: bool,
    pub open: bool,
    /// Itself, or a deck it is in.
    pub paused: bool,
    pub counts: Counts,
    pub cards: u32,
    /// Of these come back after three weeks or more, sooner, or today.
    pub mature: u32,
    pub young: u32,
    pub learning: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Square {
    pub day: i32,
    /// Answers, or from tomorrow on cards that come back.
    pub count: u32,
    /// 0 for none, then 1 to 4 by what is much for this user.
    pub level: u8,
}

/// When there is something to do again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Next {
    /// Later today, in milliseconds.
    At(i64),
    /// In so many days.
    In(i32),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub day: i32,
    pub counts: Counts,
    /// More repeats wait than the user's limit: no new cards until then.
    pub behind: bool,
    /// Milliseconds for a card, after 50 answers.
    pub pace: Option<u32>,
    /// All cards there are.
    pub cards: u32,
    pub decks: Vec<Row>,
    /// Cards answered today, and for how long.
    pub done: u32,
    pub took_ms: u64,
    pub streak: u32,
    pub best: u32,
    /// Of the repeats of the last 30 days, the part that was known.
    pub remembered: Option<f64>,
    pub next: Option<Next>,
    /// After a break: how to go on. Once.
    pub catch_up: Option<catchup::Offer>,
    /// What tomorrow brings, with new cards.
    pub tomorrow: u32,
    /// From a Monday on, one for each day.
    pub calendar: Vec<Square>,
    pub rules: Rules,
}

impl Summary {
    /// The decks that are not folded away.
    pub fn shown(&self) -> impl Iterator<Item = &Row> {
        let mut shut: Option<u32> = None;
        self.decks.iter().filter(move |r| {
            if shut.is_some_and(|depth| r.depth > depth) {
                return false;
            }
            shut = (!r.open).then_some(r.depth);
            true
        })
    }

    /// New cards there are still.
    pub fn new_left(&self) -> u32 {
        let tops = self.decks.iter().filter(|r| r.depth == 0 && !r.paused);
        let begun = |r: &Row| r.mature + r.young + r.learning;
        tops.map(|r| r.cards.saturating_sub(begun(r))).sum()
    }

    /// Minutes for `cards`, at least one.
    pub fn minutes(&self, cards: u32) -> Option<u32> {
        let ms = u64::from(self.pace?) * u64::from(cards);
        Some((ms.div_ceil(60_000) as u32).max(1))
    }
}

pub fn read(db: &Connection, decks: &Decks, today: &Today) -> Result<Summary> {
    let waiting = queue::overview(db, decks, today)?;
    let days = days(db, today)?;
    let (streak, best) = streaks(db, today.day)?;
    let coming = coming(db, decks, today)?;
    let rows = rows(db, decks, &waiting.decks)?;
    let (done, took_ms) = db
        .prepare_cached(
            "SELECT count(DISTINCT card),coalesce(sum(took),0) FROM reviews WHERE day=?1 AND rating>0",
        )?
        .query_row([today.day], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let tops = rows.iter().filter(|r| r.depth == 0);
    let active = decks.active(None);
    let new_limit = decks.rules.new_on(today.day + 1);
    let mut new: u32 = 0;
    if new_limit > 0 && !active.is_empty() {
        let mut q = db.prepare_cached(
            "SELECT deck,count(*) FROM cards
             WHERE paused=0 AND due_day IS NULL AND (hidden IS NULL OR hidden<=?1)
             GROUP BY deck",
        )?;
        let mut rows = q.query([today.day + 1])?;
        while let Some(r) = rows.next()? {
            if active.contains(&r.get(0)?) {
                new = new.saturating_add(r.get::<_, u32>(1)?);
            }
        }
        new = new.min(new_limit);
    }
    Ok(Summary {
        day: today.day,
        counts: waiting.all,
        behind: waiting.behind,
        pace: queue::pace(db)?,
        cards: tops.map(|r| r.cards).sum(),
        done,
        took_ms,
        streak,
        best,
        remembered: remembered(db, today.day - 29, today.day)?,
        next: next(db, decks, today, &coming)?,
        catch_up: catchup::offer(db, today)?,
        tomorrow: waiting.all.repeats + coming.get(&(today.day + 1)).copied().unwrap_or(0) + new,
        calendar: calendar(today.day, &days, &coming),
        decks: rows,
        rules: decks.rules.clone(),
    })
}

/// Answers of each day in the calendar.
fn days(db: &Connection, today: &Today) -> Result<BTreeMap<i32, u32>> {
    let from = today.day - weekday(today.day) as i32 - 7 * PAST;
    let Some((last, mut old)) = counted(db)?.filter(|c| c.0 < today.day) else {
        return count_days(db, from, today.day);
    };
    old.retain(|day, _| *day >= from);
    old.append(&mut count_days(db, last + 1, today.day)?);
    Ok(old)
}

fn counted(db: &Connection) -> Result<Option<(i32, BTreeMap<i32, u32>)>> {
    let read = |text: String| {
        let (last, days) = text.split_once(' ')?;
        Some((last.parse().ok()?, serde_json::from_str(days).ok()?))
    };
    Ok(get(db, COUNTED)?.and_then(read))
}

/// Keeps the count of the days before `today`, once a day.
pub(crate) fn keep_count(act: &Act, today: &Today) -> Result<()> {
    let last = today.day - 1;
    if counted(act)?.is_some_and(|c| c.0 == last) {
        return Ok(());
    }
    let from = today.day - weekday(today.day) as i32 - 7 * PAST;
    let days = serde_json::to_string(&count_days(act, from, last)?)?;
    act.set(COUNTED, &format!("{last} {days}"))
}

/// The answers of `day` are not what they were.
pub(crate) fn recount(db: &Connection, day: i32) -> Result<()> {
    db.prepare_cached("DELETE FROM meta WHERE key=?1 AND CAST(value AS INTEGER)>=?2")?
        .execute(params![COUNTED, day])?;
    Ok(())
}

/// Marks `reviews.day` as needing re-bucketing on the next `Desk` read/tend
/// (used by sync when `day_starts` changed without a timezone offset in scope).
pub(crate) fn mark_rebucket(act: &Act) -> Result<()> {
    act.execute("DELETE FROM meta WHERE key=?1", [COUNTED])?;
    act.set(NEEDS_REBUCKET, "1")
}

pub(crate) fn needs_rebucket(db: &Connection) -> Result<bool> {
    Ok(get(db, NEEDS_REBUCKET)?.is_some())
}

/// Recomputes `reviews.day` from each review's timestamp using `day_starts`
/// and `offset`, updating only rows whose day changed, and clears cached daily
/// counts.
pub fn rebucket_reviews(act: &Act, day_starts: u16, offset: impl Fn(i64) -> i32) -> Result<usize> {
    let mut changed: Vec<(i64, i32)> = Vec::new();
    {
        let mut q = act.prepare_cached("SELECT id,day FROM reviews")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let day: i32 = r.get(1)?;
            let want = Today::day_at(made_at(id), day_starts, &offset);
            if want != day {
                changed.push((id, want));
            }
        }
    }
    if !changed.is_empty() {
        let mut upd = act.prepare_cached("UPDATE reviews SET day=?2 WHERE id=?1")?;
        for &(id, day) in &changed {
            upd.execute(params![id, day])?;
        }
    }
    act.execute(
        "DELETE FROM meta WHERE key IN (?1,?2)",
        params![COUNTED, NEEDS_REBUCKET],
    )?;
    Ok(changed.len())
}

fn count_days(db: &Connection, from: i32, to: i32) -> Result<BTreeMap<i32, u32>> {
    let mut q = db.prepare_cached(
        "SELECT day,count(*) FROM reviews WHERE day BETWEEN ?1 AND ?2 AND how<4 AND rating>0 GROUP BY day",
    )?;
    let days = q.query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(days.collect::<rusqlite::Result<_>>()?)
}

/// Cards that come back on each day after today, in decks that aren't paused.
fn coming(db: &Connection, decks: &Decks, today: &Today) -> Result<BTreeMap<i32, u32>> {
    let mut q = db.prepare_cached(
        "SELECT due_day,deck,count(*) FROM cards WHERE paused=0 AND due_day BETWEEN ?1 AND ?2
         GROUP BY due_day,deck",
    )?;
    let active = decks.active(None);
    let mut out = BTreeMap::new();
    let mut rows = q.query([today.day + 1, today.day + 7 * (COMING + 1)])?;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(1)?) {
            *out.entry(r.get(0)?).or_default() += r.get::<_, u32>(2)?;
        }
    }
    Ok(out)
}

pub(crate) fn calendar(
    today: i32,
    days: &BTreeMap<i32, u32>,
    coming: &BTreeMap<i32, u32>,
) -> Vec<Square> {
    // A quarter of the days with anything gets each level.
    let levels = |of: &BTreeMap<i32, u32>| {
        let mut all: Vec<u32> = of.values().copied().filter(|n| *n > 0).collect();
        all.sort_unstable();
        move |n: u32| match (n, all.len()) {
            (0, _) | (_, 0) => 0,
            (n, len) => 1 + (all.partition_point(|x| *x < n) * 4 / len).min(3) as u8,
        }
    };
    let (past, future) = (levels(days), levels(coming));
    let monday = today - weekday(today) as i32;
    let square = |day: i32| {
        let of = |m: &BTreeMap<i32, u32>| m.get(&day).copied().unwrap_or(0);
        let (count, level) = if day <= today {
            (of(days), past(of(days)))
        } else {
            (of(coming), future(of(coming)))
        };
        Square { day, count, level }
    };
    (monday - 7 * PAST..monday + 7 * (COMING + 1))
        .map(square)
        .collect()
}

/// Days in a row with answers, up to today or yesterday, and the most ever.
pub(crate) fn streaks(db: &Connection, today: i32) -> Result<(u32, u32)> {
    // Jumps from day to day in the index: a log may have a million rows.
    let mut q = db.prepare_cached(
        "WITH RECURSIVE d(day) AS (SELECT min(day) FROM reviews
          UNION ALL SELECT (SELECT min(day) FROM reviews WHERE day>d.day) FROM d WHERE d.day IS NOT NULL)
         SELECT day FROM d WHERE day<=?1 AND EXISTS(SELECT 1 FROM reviews WHERE day=d.day AND how<4)",
    )?;
    let (mut best, mut row, mut last) = (0u32, 0u32, None);
    let mut rows = q.query([today])?;
    while let Some(r) = rows.next()? {
        let day: i32 = r.get(0)?;
        row = if last == Some(day - 1) { row + 1 } else { 1 };
        best = best.max(row);
        last = Some(day);
    }
    let now = last.is_some_and(|l| l >= today - 1);
    Ok((if now { row } else { 0 }, best))
}

/// How much of what came back was known. The first answer of a day counts.
pub fn remembered(db: &Connection, from: i32, to: i32) -> Result<Option<f64>> {
    let (all, known): (u32, u32) = db
        .prepare_cached(
            "SELECT count(*),coalesce(sum(rating>1),0) FROM reviews
             WHERE day BETWEEN ?1 AND ?2 AND how=1 AND rating>0",
        )?
        .query_row([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((all > 0).then(|| f64::from(known) / f64::from(all)))
}

fn next(
    db: &Connection,
    decks: &Decks,
    today: &Today,
    coming: &BTreeMap<i32, u32>,
) -> Result<Option<Next>> {
    let ahead_ms = decks.rules.learn_ahead_ms();
    let horizon = today.now.saturating_add(ahead_ms);
    let mut q = db.prepare_cached(
        "SELECT due_at,deck FROM cards WHERE paused=0 AND due_day=?1 AND due_at>?2
         AND (hidden IS NULL OR hidden<=?1) ORDER BY due_at",
    )?;
    let active = decks.active(None);
    let mut rows = q.query(params![today.day, horizon])?;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(1)?) {
            let due_at: i64 = r.get(0)?;
            return Ok(Some(Next::At(due_at.saturating_sub(ahead_ms))));
        }
    }
    Ok(coming.keys().next().map(|day| Next::In(day - today.day)))
}

/// The decks as a tree, each followed by what is inside it.
fn rows(db: &Connection, decks: &Decks, counts: &BTreeMap<i64, Counts>) -> Result<Vec<Row>> {
    #[derive(Clone, Copy, Default)]
    struct Of {
        cards: u32,
        mature: u32,
        young: u32,
        learning: u32,
    }
    let mut own: HashMap<i64, Of> = HashMap::new();
    let mut q = db.prepare_cached(
        "SELECT deck,count(*),sum(due_day IS NOT NULL AND due_at IS NULL AND days>=?1),
         sum(due_day IS NOT NULL AND due_at IS NULL AND days<?1),sum(due_at IS NOT NULL)
         FROM cards GROUP BY deck",
    )?;
    let mut rows = q.query([MATURE])?;
    while let Some(r) = rows.next()? {
        let of = Of {
            cards: r.get(1)?,
            mature: r.get(2)?,
            young: r.get(3)?,
            learning: r.get(4)?,
        };
        for d in decks.path(r.get(0)?) {
            let sum = own.entry(d.id).or_default();
            sum.cards += of.cards;
            sum.mature += of.mature;
            sum.young += of.young;
            sum.learning += of.learning;
        }
    }
    let mut inside: HashMap<Option<i64>, Vec<&Deck>> = HashMap::new();
    for d in decks.iter() {
        // One whose parent is missing must not vanish.
        let parent = d.parent.filter(|p| decks.path(*p).next().is_some());
        inside.entry(parent).or_default().push(d);
    }
    for list in inside.values_mut() {
        list.sort_by_cached_key(|d| (d.place, d.name.to_lowercase(), d.id));
        list.reverse();
    }
    let open = open(db)?;
    let mut out = vec![];
    let mut left: Vec<(&Deck, u32, bool)> = vec![];
    let add = |left: &mut Vec<_>, of: Option<i64>, depth, paused| {
        for d in inside.get(&of).into_iter().flatten() {
            left.push((*d, depth, paused));
        }
    };
    add(&mut left, None, 0, false);
    while let Some((d, depth, paused)) = left.pop() {
        let paused = paused || d.paused;
        let of = own.get(&d.id).copied().unwrap_or_default();
        out.push(Row {
            id: d.id,
            parent: d.parent,
            name: d.name.clone(),
            lang: d.lang,
            depth,
            inside: inside.contains_key(&Some(d.id)),
            open: open.contains(&d.id),
            paused,
            counts: counts.get(&d.id).copied().unwrap_or_default(),
            cards: of.cards,
            mature: of.mature,
            young: of.young,
            learning: of.learning,
        });
        add(&mut left, Some(d.id), depth + 1, paused);
    }
    Ok(out)
}

fn open(db: &Connection) -> Result<HashSet<i64>> {
    let open = get(db, OPEN)?.and_then(|o| serde_json::from_str(&o).ok());
    Ok(open.unwrap_or_default())
}

/// Folds a deck in the list open or closed.
pub fn fold(act: &Act, deck: i64, to_open: bool) -> Result<()> {
    let mut now = open(act)?;
    if to_open {
        now.insert(deck);
    } else {
        now.remove(&deck);
    }
    act.set(OPEN, &serde_json::to_string(&now)?)
}

/// `n` more new cards today, beyond the limits.
pub fn more_new(act: &Act, day: i32, n: u32) -> Result<()> {
    let mut rules = Rules::read(act)?;
    rules.more = Some((day, rules.more_on(day) + n));
    rules.save(act)
}

/// A card in a list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Brief {
    pub card: i64,
    pub word: String,
    pub reading: String,
    pub meaning: String,
    pub lang: Option<Lang>,
    /// The first answer of the day, 0 for a card that is only due.
    pub rating: u8,
}

/// One square of the calendar.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Day {
    pub day: i32,
    pub coming: bool,
    /// All there are; the list stops earlier.
    pub count: u32,
    pub took_ms: u64,
    pub remembered: Option<f64>,
    pub forgotten: Vec<i64>,
    pub cards: Vec<Brief>,
}

/// Longer lists are not read by anyone.
const LISTED: usize = 500;

pub fn day(db: &Connection, day: i32, today: &Today) -> Result<Day> {
    let mut ids: Vec<(i64, u8)> = vec![];
    let mut took_ms = 0;
    let mut first = HashSet::new();
    let coming = day > today.day;
    if coming {
        let decks = Decks::read(db)?;
        let active = decks.active(None);
        let sql = "SELECT id,deck FROM cards WHERE paused=0 AND due_day=?1 ORDER BY id";
        let mut q = db.prepare_cached(sql)?;
        let mut rows = q.query([day])?;
        while let Some(r) = rows.next()? {
            if active.contains(&r.get(1)?) {
                ids.push((r.get(0)?, 0));
            }
        }
    } else {
        let sql =
            "SELECT card,rating,took FROM reviews WHERE day=?1 AND how<4 AND rating>0 ORDER BY id";
        let mut q = db.prepare_cached(sql)?;
        let mut rows = q.query([day])?;
        while let Some(r) = rows.next()? {
            let card = r.get(0)?;
            took_ms += r.get::<_, u64>(2)?;
            if first.insert(card) {
                ids.push((card, r.get(1)?));
            }
        }
    }
    let mut kinds: HashMap<i64, Option<Kind>> = HashMap::new();
    let mut cards = vec![];
    let mut forgotten = vec![];
    let sql = "SELECT note FROM cards WHERE id=?1";
    for &(card, rating) in &ids {
        // A card may be deleted since.
        let note: Option<i64> = db
            .prepare_cached(sql)?
            .query_row([card], |r| r.get(0))
            .optional()?;
        let Some(note) = note else { continue };
        if rating == 1 {
            forgotten.push(card);
        }
        if cards.len() < LISTED
            && let Some(note) = Note::read(db, note)?
        {
            let kind = match kinds.entry(note.kind) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Kind::read(db, note.kind)?)
                }
            };
            cards.push(brief(card, rating, &note, kind.as_ref()));
        }
    }
    Ok(Day {
        day,
        coming,
        count: ids.len() as u32,
        took_ms,
        remembered: remembered(db, day, day)?,
        forgotten,
        cards,
    })
}

fn line(text: &str, reading: bool) -> String {
    let text = short(&search::cloze(text), reading);
    let first = text.lines().map(str::trim).find(|l| !l.is_empty());
    first.unwrap_or("").chars().take(120).collect()
}

/// The first of these fields that has something in it.
fn field(note: &Note, roles: &[Role], wanted: &[Role]) -> Option<String> {
    let field = |w: &Role| {
        let at = roles.iter().position(|r| r == w)?;
        Some(line(note.fields.get(at)?, *w == Role::Reading)).filter(|t| !t.is_empty())
    };
    wanted.iter().find_map(field)
}

fn anything(note: &Note) -> impl Iterator<Item = String> {
    let lines = note.fields.iter().map(|f| line(f, false));
    lines.filter(|t| !t.is_empty())
}

/// What a list shows of a note, and whether that is its word.
pub(crate) fn headline(note: &Note, roles: &[Role]) -> (String, bool) {
    if let Some(word) = field(note, roles, &[Role::Word]) {
        return (word, true);
    }
    let other = field(note, roles, &[Role::Sentence]).or_else(|| anything(note).next());
    (other.unwrap_or_default(), false)
}

/// A card on one line: what is asked, how it is read, what it means.
pub fn brief(card: i64, rating: u8, note: &Note, kind: Option<&Kind>) -> Brief {
    let roles = kind.map_or(&[][..], |k| &k.roles);
    let of = |wanted: &[Role]| field(note, roles, wanted);
    let (word, meaning) = match of(&[Role::Word, Role::Sentence]) {
        Some(word) => (word, of(&[Role::Meaning, Role::Translation])),
        None => {
            let mut any = anything(note);
            (any.next().unwrap_or_default(), any.next())
        }
    };
    Brief {
        card,
        reading: of(&[Role::Reading])
            .filter(|r| *r != word)
            .unwrap_or_default(),
        word,
        meaning: meaning.unwrap_or_default(),
        lang: note.lang,
        rating,
    }
}

//! After a break: many cards wait, and nobody has to do them all at once.

use crate::Result;
use crate::browse::{langs, memory};
use crate::day::Today;
use crate::desk::Desk;
use crate::memory::{Models, elapsed};
use crate::queue;
use crate::rules::{Decks, Rules};
use crate::store::{Act, Card, get};
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Arc;

/// Fewer are no mountain, whatever the user is used to.
const FEW: u32 = 60;
/// Asked when more than so many days' worth waits.
const DAYS_WORTH: u32 = 3;
const SPREADS: [u32; 9] = [3, 5, 7, 10, 14, 21, 30, 45, 60];
/// The last day with answers when the user was asked.
const ASKED: &str = "asked to catch up";
/// The step that undo knows, see [`crate::undo`].
pub(crate) const LABEL: &str = "Catch up";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub waiting: u32,
    /// For all of them.
    pub minutes: Option<u32>,
    /// Spread over so many days it would be this many a day, with those that
    /// come back meanwhile.
    pub days: u32,
    pub a_day: u32,
    /// "Only today's most urgent 100".
    pub urgent: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Spread,
    All,
    Urgent,
}

struct Waiting {
    /// The most urgent first.
    cards: Vec<i64>,
    offer: Offer,
    /// For each day of the spread, how many of them.
    each: Vec<u32>,
}

/// What waits, without any limit: the most likely forgotten first.
fn waiting(db: &Connection, decks: &Decks, today: &Today) -> Result<Vec<i64>> {
    let (models, langs) = (Models::read(db)?, langs(db)?);
    let active = decks.active(None);
    let mut q = db.prepare_cached(
        "SELECT id,note,deck,last_at,stability,difficulty,stability_fast FROM cards
         WHERE paused=0 AND due_day<=?1 AND (due_at IS NULL OR due_at<?2) AND (hidden IS NULL OR hidden<=?1)",
    )?;
    let mut rows = q.query((today.day, today.start))?;
    let mut out: Vec<(f64, i64)> = vec![];
    while let Some(r) = rows.next()? {
        if !active.contains(&r.get(2)?) {
            continue;
        }
        let since = r.get::<_, Option<i64>>(3)?;
        let since = since.map_or(0.0, |at| elapsed(at, today.now));
        let model = models.of(langs.get(&r.get(1)?).copied());
        let chance = memory(r, 4)?.map_or(0.0, |m| model.recall(m, since));
        out.push((chance, r.get(0)?));
    }
    out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    Ok(out.into_iter().map(|c| c.1).collect())
}

/// Repeats on a day on which the user studies.
fn usual(db: &Connection) -> Result<u32> {
    let mut q = db.prepare_cached(
        "SELECT count(*) FROM reviews WHERE how=1 AND rating>0 AND day>=(SELECT max(day)-365 FROM reviews)
         GROUP BY day ORDER BY day DESC LIMIT 30",
    )?;
    let days = q
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<u32>>>()?;
    let mean = days.iter().sum::<u32>() / (days.len() as u32).max(1);
    Ok(mean.max(20))
}

fn last_day(db: &Connection) -> Result<Option<i32>> {
    let sql = "SELECT max(day) FROM reviews WHERE how<4 AND rating>0";
    Ok(db.prepare_cached(sql)?.query_row([], |r| r.get(0))?)
}

/// Cards for each of `days`, so that every day has about the same together
/// with what comes back on it. Also how many that is on a day.
fn share(waiting: u32, coming: &[u32]) -> (Vec<u32>, u32) {
    let days = coming.len() as u32;
    let mut full = (waiting + coming.iter().sum::<u32>()).div_ceil(days.max(1));
    loop {
        let mut left = waiting;
        let each: Vec<u32> = coming
            .iter()
            .map(|&n| {
                let some = full.saturating_sub(n).min(left);
                left -= some;
                some
            })
            .collect();
        if left == 0 || days == 0 {
            return (each, full);
        }
        full += left.div_ceil(days);
    }
}

fn plan(db: &Connection, today: &Today) -> Result<Waiting> {
    let decks = Decks::read(db)?;
    let cards = waiting(db, &decks, today)?;
    let waiting = cards.len() as u32;
    let usual = usual(db)?;
    let most = SPREADS[SPREADS.len() - 1] as usize;
    let mut coming = vec![0; most];
    let active = decks.active(None);
    let mut q = db.prepare_cached(
        "SELECT due_day,deck,count(*) FROM cards WHERE paused=0 AND due_day BETWEEN ?1 AND ?2 GROUP BY due_day,deck",
    )?;
    let mut rows = q.query([today.day + 1, today.day + most as i32 - 1])?;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(1)?) {
            coming[(r.get::<_, i32>(0)? - today.day) as usize] += r.get::<_, u32>(2)?;
        }
    }
    let mut best = None;
    for days in SPREADS {
        let n = days as usize;
        let (each, a_day) = share(waiting, &coming[..n]);
        let fine = a_day <= usual * 2;
        best = Some((days, each, a_day));
        if fine {
            break;
        }
    }
    let (days, each, a_day) = best.unwrap_or_default();
    let minutes =
        queue::pace(db)?.map(|ms| (u64::from(ms) * u64::from(waiting)).div_ceil(60_000) as u32);
    Ok(Waiting {
        cards,
        offer: Offer {
            waiting,
            minutes,
            days,
            a_day: a_day.div_ceil(5) * 5,
            urgent: (waiting / 20 * 10).min(100),
        },
        each,
    })
}

/// Whether to ask: after a break, once.
pub fn offer(db: &Connection, today: &Today) -> Result<Option<Offer>> {
    // Quick answers first: this is asked with every look at the start page.
    let Some(last) = last_day(db)?.filter(|last| *last < today.day - 1) else {
        return Ok(None);
    };
    if get(db, ASKED)?.is_some_and(|a| a == last.to_string()) {
        return Ok(None);
    }
    let sql = "SELECT count(*) FROM cards WHERE paused=0 AND due_day<=?1";
    let due: u32 = db
        .prepare_cached(sql)?
        .query_row([today.day], |r| r.get(0))?;
    if due < FEW || due <= usual(db)? * DAYS_WORTH {
        return Ok(None);
    }
    let offer = plan(db, today)?.offer;
    Ok((offer.waiting >= FEW).then_some(offer))
}

/// The user has seen it.
pub fn asked(act: &Act) -> Result<()> {
    match last_day(act)? {
        Some(last) => act.set(ASKED, &last.to_string()),
        None => Ok(()),
    }
}

fn put_off(act: &Act, cards: &[i64], day: i32) -> Result<()> {
    let now = crate::store::now_ms();
    for &card in cards {
        if let Some(card) = Card::read(act, card)? {
            act.put_card(&Card {
                due_day: Some(day),
                due_at: None,
                changed: now.max(card.changed + 1),
                ..card
            })?;
        }
    }
    Ok(())
}

/// Moves dates only: how well a card is known stays as it is.
pub fn catch_up(act: &Act, way: Way, today: &Today) -> Result<()> {
    let plan = plan(act, today)?;
    let mut rules = Rules::read(act)?;
    let days = match way {
        Way::Spread => {
            let mut left = &plan.cards[..];
            for (d, n) in plan.each.iter().enumerate() {
                let (now, later) = left.split_at((*n as usize).min(left.len()));
                if d > 0 {
                    put_off(act, now, today.day + d as i32)?;
                }
                left = later;
            }
            plan.offer.days
        }
        Way::All => 1,
        Way::Urgent => {
            let urgent = plan.offer.urgent as usize;
            put_off(
                act,
                &plan.cards[urgent.min(plan.cards.len())..],
                today.day + 1,
            )?;
            plan.offer.waiting.div_ceil(plan.offer.urgent.max(1))
        }
    };
    rules.no_new_before = Some(today.day + days as i32);
    rules.save(act)?;
    asked(act)
}

/// The cards are back where they were: new ones come again too.
pub(crate) fn undone(db: &Connection) -> Result<()> {
    let mut rules = Rules::read(db)?;
    let mut times = Rules::read_times(db)?;
    let now = crate::store::now_ms();
    let prev_t = times.get("no_new_before").copied().unwrap_or(0);
    rules.no_new_before = None;
    times.insert("no_new_before".into(), now.max(prev_t + 1));
    db.execute(
        "INSERT OR REPLACE INTO meta VALUES('rules',?1)",
        [serde_json::to_string(&rules)?],
    )?;
    db.execute(
        "INSERT OR REPLACE INTO meta VALUES(?1,?2)",
        rusqlite::params![crate::rules::TIMES_KEY, serde_json::to_string(&times)?],
    )?;
    db.execute("DELETE FROM meta WHERE key=?1", [ASKED])?;
    Ok(())
}

impl Desk {
    pub fn catch_up(self: &Arc<Self>, way: Way) -> Result<()> {
        let desk = self.clone();
        self.write(move |s| {
            let today = desk.today(&Rules::read(s)?);
            s.act(LABEL, |act| catch_up(act, way, &today))
        })
    }

    /// "Not now".
    pub fn not_now(&self) -> Result<()> {
        self.write(|s| s.quietly(asked))
    }

    /// The user wants new cards although they are still catching up.
    pub fn new_again(&self) -> Result<()> {
        self.write(|s| {
            s.quietly(|act| {
                let mut rules = Rules::read(act)?;
                rules.no_new_before = None;
                rules.save(act)
            })
        })
    }
}

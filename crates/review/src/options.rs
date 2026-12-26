//! What the user can set about a deck and about their memory, with the
//! effect beside it.

use crate::bring::{count, many};
use crate::card::Side;
use crate::desk::Desk;
use crate::fit::{self, ENOUGH, Moved};
use crate::memory::Models;
use crate::rules::{Decks, LEAST_RETENTION, MOST_RETENTION, Order, Rules};
use crate::store::{Act, Deck, get, now_ms};
use crate::today::Row;
use crate::{Result, Store, queue, said};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A deck as its window shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeckView {
    pub id: i64,
    pub name: String,
    pub lang: Option<Lang>,
    /// With those inside it.
    pub cards: u32,
    /// Its own limit, or that of all decks.
    pub new: u32,
    pub new_usual: u32,
    pub order: Order,
    pub order_usual: Order,
    pub retention: f64,
    pub retention_usual: f64,
    /// `None`: as the cards are made.
    pub ask: Option<Side>,
    pub apart: bool,
    /// Its cards count as known words, by the rules for cards in Anki.
    pub known: bool,
    pub paused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Name(String),
    Lang(Option<Lang>),
    New(u32),
    Order(Order),
    Retention(f64),
    Ask(Option<Side>),
    Apart(bool),
    Known(bool),
}

/// The options that a deck takes over: from the one it is in, or of all.
fn usual(db: &Connection, deck: &Deck) -> Result<(Decks, f64, Order, bool, bool, Option<Side>)> {
    let decks = Decks::read(db)?;
    let (r, o, a, known, ask) = match deck.parent {
        Some(parent) => (
            decks.retention(parent),
            decks.order(parent),
            decks.apart(parent),
            decks.known(parent),
            decks.ask(parent),
        ),
        None => (
            decks.rules.retention.clamp(LEAST_RETENTION, MOST_RETENTION),
            decks.rules.order,
            decks.rules.apart,
            true,
            None,
        ),
    };
    Ok((decks, r, o, a, known, ask))
}

pub fn read(db: &Connection, id: i64) -> Result<DeckView> {
    let Some(deck) = Deck::read(db, id)? else {
        return said("This deck was deleted.");
    };
    let (decks, retention, order, ..) = usual(db, &deck)?;
    let mut cards = 0;
    for d in Deck::within(db, id)? {
        cards += db
            .prepare_cached("SELECT count(*) FROM cards WHERE deck=?1")?
            .query_row([d], |r| r.get::<_, u32>(0))?;
    }
    Ok(DeckView {
        id,
        cards,
        new: decks.limits(id).0.unwrap_or(decks.rules.new),
        new_usual: decks.rules.new,
        order: decks.order(id),
        order_usual: order,
        retention: decks.retention(id),
        retention_usual: retention,
        ask: decks.ask(id),
        apart: decks.apart(id),
        known: decks.known(id),
        paused: deck.paused,
        lang: deck.lang,
        name: deck.name,
    })
}

/// Keeps only what differs from what the deck would do anyway.
pub fn change(act: &Act, id: i64, change: Change) -> Result<()> {
    let Some(mut deck) = Deck::read(act, id)? else {
        return said("This deck was deleted.");
    };
    let (decks, retention, order, apart, known, parent_ask) = usual(act, &deck)?;
    let mut set = |key: &str, value: Value, usual: bool| {
        if usual {
            deck.options.remove(key);
        } else {
            deck.options.insert(key.into(), value);
        }
    };
    match change {
        Change::Name(name) => {
            let name = name.trim();
            if name.is_empty() {
                return said("A deck needs a name.");
            }
            deck.name = name.into();
        }
        Change::Lang(lang) => deck.lang = lang,
        Change::New(n) => set("new", n.into(), n == decks.rules.new),
        Change::Order(o) => set("order", serde_json::to_value(o)?, o == order),
        Change::Retention(r) => {
            let r = (r.clamp(LEAST_RETENTION, MOST_RETENTION) * 100.0).round() / 100.0;
            set("retention", r.into(), (r - retention).abs() < 0.001);
        }
        Change::Ask(side) => set("ask", serde_json::to_value(side)?, side == parent_ask),
        Change::Apart(on) => set("apart", on.into(), on == apart),
        Change::Known(on) => set("known", on.into(), on == known),
    }
    act.put_deck(deck)
}

/// What the limit of repeats goes through; after the last there is none.
const LIMITS: [u32; 17] = [
    10, 20, 30, 40, 50, 60, 80, 100, 125, 150, 200, 250, 300, 400, 500, 750, 1000,
];

/// The next smaller or larger limit of repeats.
pub fn other_limit(now: Option<u32>, by: i32) -> Option<u32> {
    if by < 0 {
        let below = |n: &&u32| now.is_none_or(|now| **n < now);
        LIMITS.iter().rev().find(below).copied().or(now)
    } else {
        LIMITS
            .iter()
            .find(|n| now.is_some_and(|now| **n > now))
            .copied()
    }
}

/// Cards of each deck without those inside it, for choosing decks one by one.
pub fn own_cards(rows: &[Row]) -> HashMap<i64, u32> {
    let mut out: HashMap<i64, u32> = rows.iter().map(|r| (r.id, r.cards)).collect();
    for r in rows {
        if let Some(of) = r.parent.and_then(|p| out.get_mut(&p)) {
            *of = of.saturating_sub(r.cards);
        }
    }
    out
}

/// Takes a deck with everything inside it, or leaves it all out.
pub fn toggle(rows: &[Row], chosen: &mut HashSet<i64>, id: i64) {
    let on = !chosen.contains(&id);
    let mut inside = HashSet::from([id]);
    for r in rows {
        // A deck comes after the one it is in.
        if r.parent.is_some_and(|p| inside.contains(&p)) {
            inside.insert(r.id);
        }
    }
    for id in inside {
        if on {
            chosen.insert(id);
        } else {
            chosen.remove(&id);
        }
    }
}

/// What a chance of remembering costs each day.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Load {
    /// 70 to 97.
    pub percent: u8,
    pub cards: u32,
    pub minutes: Option<u32>,
}

/// What Settings say about memory.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Memory {
    /// For each percentage the slider has.
    pub loads: Vec<Load>,
    /// When FSRS-7 was fitted last, in milliseconds.
    pub fitted: Option<i64>,
    /// The answers it was fitted to.
    pub from: u32,
    /// Answers there are.
    pub reviews: u32,
    /// Cards that would get another date with the present settings.
    pub moved: u32,
}

impl Memory {
    pub fn load(&self, retention: f64) -> Option<&Load> {
        let percent = (retention * 100.0).round() as u8;
        self.loads.iter().find(|l| l.percent == percent)
    }

    /// Such as `about 34 cards a day, 9 minutes`.
    pub fn work(&self, retention: f64) -> String {
        let Some(load) = self.load(retention) else {
            return String::new();
        };
        let mut out = format!("about {} a day", count(load.cards, "card"));
        if let Some(m) = load.minutes {
            out += &format!(", {}", count(m, "minute"));
        }
        // What each further percent costs isn't seen from the number alone.
        if retention > 0.95
            && let Some(usual) = self.load(0.9).filter(|l| l.cards > 0)
            && load.cards * 4 >= usual.cards * 5
        {
            let times = f64::from(load.cards) / f64::from(usual.cards);
            out += &format!(" · {times:.1} times the work of 90%");
        }
        out
    }

    pub fn can_fit(&self) -> bool {
        self.reviews >= ENOUGH
    }

    /// Under "Fit to your memory". `date` writes a day for the user.
    pub fn last_fit(&self, date: impl Fn(i64) -> String) -> String {
        match self.fitted {
            _ if self.reviews < ENOUGH => format!(
                "possible after {ENOUGH} answers, you have {}",
                many(self.reviews.into())
            ),
            Some(at) if self.from > 0 => format!(
                "last done {}, from {}",
                date(at),
                count(self.from, "review")
            ),
            Some(at) => format!(
                "last looked at {}: the usual numbers fit you best",
                date(at)
            ),
            None => "not done yet".into(),
        }
    }
}

impl Desk {
    /// Slow with many cards: up to a second.
    pub fn memory(self: &Arc<Self>) -> Result<Memory> {
        let db = Store::reader(&self.places.cards)?;
        let decks = Decks::read(&db)?;
        let today = self.today(&decks.rules);
        let models = Models::read(&db)?;
        let percents = (LEAST_RETENTION * 100.0).round() as u8..=(MOST_RETENTION * 100.0) as u8;
        let levels: Vec<f64> = percents.clone().map(|p| f64::from(p) / 100.0).collect();
        let pace = queue::pace(&db)?;
        let work = fit::work(&db, &decks, &models, &levels, &today)?;
        let loads = percents.zip(work).map(|(percent, w)| {
            let cards = w.cards.round() as u32;
            Load {
                percent,
                cards,
                minutes: pace.map(|p| ((w.cards * f64::from(p) / 60_000.0).ceil() as u32).max(1)),
            }
        });
        Ok(Memory {
            loads: loads.collect(),
            fitted: get(&db, "fitted.any")?.and_then(|t| t.parse().ok()),
            from: db.query_row("SELECT coalesce(sum(reviews),0) FROM params", [], |r| {
                r.get(0)
            })?,
            reviews: db.query_row("SELECT count(*) FROM reviews WHERE rating>0", [], |r| {
                r.get(0)
            })?,
            moved: fit::would_move(&db, &decks, &models, &today)?,
        })
    }

    /// Fits FSRS-7 now, and works out the memory of all cards with it. May
    /// take some seconds.
    pub fn fit_now(self: &Arc<Self>) -> Result<()> {
        let db = Store::reader(&self.places.cards)?;
        let now = now_ms();
        let fitted = fit::fit(&db, now)?;
        if fitted.is_empty() {
            return said(format!(
                "This needs at least {ENOUGH} answers in one language."
            ));
        }
        self.write(move |s| fit::save(s, &fitted, now))?;
        while let Some(mut work) = fit::Recalculation::pending(&db)? {
            let mut more = true;
            while more {
                (work, more) = self.write(move |s| {
                    let more = work.step(s)?;
                    Ok((work, more))
                })?;
            }
        }
        Ok(())
    }

    /// Gives all cards the dates that fit the present settings. The number
    /// that moved; it can be undone.
    pub fn reschedule(self: &Arc<Self>) -> Result<u32> {
        let desk = self.clone();
        self.write(move |s| {
            let decks = Decks::read(s)?;
            let today = desk.today(&decks.rules);
            let moved: Vec<Moved> = fit::reschedule(s, &decks, &Models::read(s)?, &today)?;
            s.apply("Reschedule", &moved)?;
            Ok(moved.len() as u32)
        })
    }

    pub fn deck(&self, id: i64) -> Result<DeckView> {
        self.read(move |db| read(db, id))
    }

    pub fn change_deck(&self, id: i64, change: Change) -> Result<DeckView> {
        self.write(move |s| {
            s.act("Deck options", |act| self::change(act, id, change))?;
            read(s, id)
        })
    }

    pub fn rules(&self) -> Result<Rules> {
        self.read(Rules::read)
    }
}

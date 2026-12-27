//! Which cards come today, and in which order.

use crate::Result;
use crate::day::Today;
use crate::memory::{Models, elapsed};
use crate::prepare::BookOrder;
use crate::rules::{Decks, Order};
use crate::store::{Card, Kind as NoteKind, Memory, Note, Role, lang};
use crate::today;
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// The numbers beside a deck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Counts {
    pub new: u32,
    /// Come again today: new ones and forgotten ones.
    pub learning: u32,
    pub repeats: u32,
}

impl Counts {
    pub fn all(self) -> u32 {
        self.new + self.learning + self.repeats
    }
    fn plus(self, o: Self) -> Self {
        Self {
            new: self.new + o.new,
            learning: self.learning + o.learning,
            repeats: self.repeats + o.repeats,
        }
    }
    fn most(self, left: Left) -> Self {
        Self {
            new: self.new.min(left.new),
            repeats: self.repeats.min(left.repeats),
            ..self
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Overview {
    /// Each deck with what is inside it, as it would be studied alone.
    pub decks: BTreeMap<i64, Counts>,
    pub all: Counts,
    /// The user limits the repeats of all decks, and more wait than that: no
    /// new cards until then.
    pub behind: bool,
}

/// What may still be done today.
#[derive(Clone, Copy, Debug)]
struct Left {
    new: u32,
    repeats: u32,
}

/// The limits, less what was done today.
struct Limits<'a> {
    decks: &'a Decks,
    each: HashMap<i64, Left>,
    all: Left,
}

impl<'a> Limits<'a> {
    fn read(db: &Connection, decks: &'a Decks, today: &Today) -> Result<Self> {
        // Counted once: the first answer to a new card (`days_before` is
        // still 0), and each answer to a card that was due on a day.
        let mut q = db.prepare_cached(
            "SELECT c.deck, sum(r.how=0 AND r.days_before=0), sum(r.how=1)
             FROM reviews r LEFT JOIN cards c ON c.id=r.card WHERE r.day=?1 AND r.how<2 GROUP BY c.deck",
        )?;
        let mut done: HashMap<i64, Left> = HashMap::new();
        let mut sum = Left { new: 0, repeats: 0 };
        let mut rows = q.query([today.day])?;
        while let Some(r) = rows.next()? {
            let (new, repeats): (u32, u32) = (r.get(1)?, r.get(2)?);
            sum = Left {
                new: sum.new + new,
                repeats: sum.repeats + repeats,
            };
            for d in r
                .get::<_, Option<i64>>(0)?
                .into_iter()
                .flat_map(|d| decks.path(d))
            {
                let done = done.entry(d.id).or_insert(Left { new: 0, repeats: 0 });
                (done.new, done.repeats) = (done.new + new, done.repeats + repeats);
            }
        }
        let more = decks.rules.more_on(today.day);
        let each = decks.iter().map(|d| {
            let (new, repeats) = decks.limits(d.id);
            let new = new.map(|n| n.saturating_add(more));
            let done = done
                .get(&d.id)
                .copied()
                .unwrap_or(Left { new: 0, repeats: 0 });
            let left =
                |limit: Option<u32>, done| limit.map_or(u32::MAX, |l| l.saturating_sub(done));
            (
                d.id,
                Left {
                    new: left(new, done.new),
                    repeats: left(repeats, done.repeats),
                },
            )
        });
        Ok(Self {
            decks,
            each: each.collect(),
            all: Left {
                new: decks
                    .rules
                    .new_on(today.day)
                    .saturating_add(more)
                    .saturating_sub(sum.new),
                repeats: decks
                    .rules
                    .repeats
                    .map_or(u32::MAX, |l| l.saturating_sub(sum.repeats)),
            },
        })
    }

    fn new_left(&self, deck: i64) -> u32 {
        let path = self.decks.path(deck).map(|d| self.each[&d.id].new);
        path.min().unwrap_or(0).min(self.all.new)
    }

    /// Whether one more card fits, and if so counts it.
    fn take(&mut self, deck: i64, part: fn(&mut Left) -> &mut u32) -> bool {
        let path: Vec<i64> = self.decks.path(deck).map(|d| d.id).collect();
        let fits = path
            .iter()
            .all(|d| self.each.get_mut(d).is_some_and(|l| *part(l) > 0));
        if !fits || *part(&mut self.all) == 0 {
            return false;
        }
        for d in path {
            if let Some(left) = self.each.get_mut(&d) {
                *part(left) -= 1;
            }
        }
        *part(&mut self.all) -= 1;
        true
    }
}

/// A card that waits, without its content.
#[derive(Clone, Copy, Debug)]
struct Entry {
    id: i64,
    note: i64,
    deck: i64,
    due_at: Option<i64>,
}

struct Due {
    row: Entry,
    lang: Option<Lang>,
    memory: Option<Memory>,
    last_at: Option<i64>,
}

/// All that waits today, without limits, one card of a note.
struct Waiting {
    learning: Vec<Entry>,
    due: Vec<Due>,
    new: BTreeMap<i64, Vec<Entry>>,
}

fn due(r: &Row) -> rusqlite::Result<Due> {
    let memory = match (r.get(5)?, r.get(6)?, r.get(7)?) {
        (Some(stability), Some(difficulty), Some(stability_fast)) => Some(Memory {
            stability,
            difficulty,
            stability_fast,
        }),
        _ => None,
    };
    let row = Entry {
        id: r.get(0)?,
        note: r.get(1)?,
        deck: r.get(2)?,
        due_at: r.get(3)?,
    };
    Ok(Due {
        row,
        last_at: r.get(4)?,
        memory,
        lang: lang(r)?,
    })
}

impl Waiting {
    fn read(
        db: &Connection,
        decks: &Decks,
        limits: &Limits,
        active: &HashSet<i64>,
        today: &Today,
        ordered: bool,
        book_orders: &HashMap<Lang, Arc<BookOrder>>,
    ) -> Result<Self> {
        // A note whose card was answered today shows no other card.
        let mut seen: HashMap<i64, i64> = HashMap::new();
        let mut q = db.prepare_cached(
            "SELECT DISTINCT c.note,c.id FROM reviews r JOIN cards c ON c.id=r.card WHERE r.day=?1 AND r.how<3",
        )?;
        let mut rows = q.query([today.day])?;
        while let Some(r) = rows.next()? {
            // Two cards of one note were answered: none comes again as new
            // or due anyway.
            seen.insert(r.get(0)?, r.get(1)?);
        }
        // For numbers the index is enough. An order needs the memory of each
        // card, and what model its language has.
        let sql = if ordered {
            "SELECT c.id,c.note,c.deck,c.due_at,c.last_at,c.stability,c.difficulty,c.stability_fast,n.lang
             FROM cards c JOIN notes n INDEXED BY note_lang ON n.id=c.note
             WHERE c.paused=0 AND c.due_day<=?1 AND (c.hidden IS NULL OR c.hidden<=?1)"
        } else {
            "SELECT id,note,deck,due_at,NULL,NULL,NULL,NULL,NULL lang
             FROM cards INDEXED BY card_due
             WHERE paused=0 AND due_day<=?1 AND (hidden IS NULL OR hidden<=?1)"
        };
        let mut q = db.prepare_cached(sql)?;
        let mut out = Self {
            learning: vec![],
            due: vec![],
            new: BTreeMap::new(),
        };
        for row in q.query_map([today.day], due)? {
            let row = row?;
            if !active.contains(&row.row.deck) {
                continue;
            }
            // Left over from yesterday it is an ordinary repeat.
            if row.row.due_at.is_some_and(|at| at >= today.start) {
                seen.insert(row.row.note, row.row.id);
                out.learning.push(row.row);
            } else {
                out.due.push(row);
            }
        }
        // The same card of a note stays the one that is shown.
        out.due.sort_unstable_by_key(|d| d.row.id);
        let mut free = |row: &Entry| {
            let first = *seen.entry(row.note).or_insert(row.id);
            first == row.id || !decks.apart(row.deck)
        };
        out.due.retain(|d| free(&d.row));
        let by = |order: &str| {
            format!(
                "SELECT id,note,deck FROM cards WHERE deck=?1 AND paused=0 AND due_day IS NULL
                 AND (hidden IS NULL OR hidden<=?2) ORDER BY {order}"
            )
        };
        let (added, random) = (
            by("place,id"),
            by("((id>>20)%1000003*7919+?2*104729)%1000003,id"),
        );
        let mut active_sorted: Vec<i64> = active.iter().copied().collect();
        active_sorted.sort_unstable();
        let mut kind_roles: Option<HashMap<i64, Vec<Role>>> = None;
        for deck in active_sorted {
            let most = limits.new_left(deck) as usize;
            if most == 0 {
                continue;
            }
            if ordered && decks.order(deck) == Order::Book && !book_orders.is_empty() {
                let deck_lang = decks.path(deck).find_map(|d| d.lang);
                let has_relevant = deck_lang.is_none_or(|l| book_orders.contains_key(&l));
                if has_relevant {
                    let roles_map = match &kind_roles {
                        Some(m) => m,
                        None => {
                            let mut map = HashMap::new();
                            for k in NoteKind::all(db)? {
                                map.insert(k.id, k.roles);
                            }
                            kind_roles.insert(map)
                        }
                    };
                    let mut q = db.prepare_cached(
                        "SELECT c.id, c.note, c.deck, c.place, n.kind, n.lang, n.fields
                         FROM cards c JOIN notes n ON n.id = c.note
                         WHERE c.deck=?1 AND c.paused=0 AND c.due_day IS NULL
                           AND (c.hidden IS NULL OR c.hidden<=?2)
                         ORDER BY c.place, c.id",
                    )?;
                    type BookCandidate = ((u8, std::cmp::Reverse<u32>, i64, i64), Entry);
                    let mut candidates: Vec<BookCandidate> = Vec::new();
                    let mut rows = q.query(params![deck, today.day])?;
                    while let Some(r) = rows.next()? {
                        let id: i64 = r.get(0)?;
                        let note_id: i64 = r.get(1)?;
                        let deck_id: i64 = r.get(2)?;
                        let place: i64 = r.get(3)?;
                        let kind_id: i64 = r.get(4)?;
                        let note_lang = r
                            .get::<_, Option<String>>(5)?
                            .and_then(|s| Lang::from_code(&s))
                            .or(deck_lang);
                        let rank = if let Some(l) = note_lang
                            && let Some(order) = book_orders.get(&l)
                        {
                            let fields_raw: String = r.get(6)?;
                            let fields: Vec<String> =
                                serde_json::from_str(&fields_raw).unwrap_or_default();
                            let roles = roles_map.get(&kind_id).map_or(&[][..], Vec::as_slice);
                            let stub = Note {
                                id: note_id,
                                guid: String::new(),
                                kind: kind_id,
                                lang: Some(l),
                                fields,
                                tags: vec![],
                                media: BTreeMap::new(),
                                source: None,
                                imported: None,
                                taken: None,
                                times: BTreeMap::new(),
                                changed: 0,
                            };
                            let (word, is_word) = today::headline(&stub, roles);
                            if is_word && !word.trim().is_empty() {
                                order.rank(&word, l.is_zh())
                            } else {
                                (2, std::cmp::Reverse(0))
                            }
                        } else {
                            (2, std::cmp::Reverse(0))
                        };
                        candidates.push((
                            (rank.0, rank.1, place, id),
                            Entry {
                                id,
                                note: note_id,
                                deck: deck_id,
                                due_at: None,
                            },
                        ));
                    }
                    candidates.sort_by_key(|c| c.0);
                    let mut new = vec![];
                    for (_, row) in candidates {
                        if free(&row) {
                            new.push(row);
                            if new.len() == most {
                                break;
                            }
                        }
                    }
                    out.new.insert(deck, new);
                    continue;
                }
            }
            let sql = if decks.order(deck) == Order::Random {
                &random
            } else {
                &added
            };
            let mut q = db.prepare_cached(sql)?;
            let mut rows = q.query(params![deck, today.day])?;
            let mut new = vec![];
            while let Some(r) = rows.next()? {
                let row = Entry {
                    id: r.get(0)?,
                    note: r.get(1)?,
                    deck: r.get(2)?,
                    due_at: None,
                };
                if free(&row) {
                    new.push(row);
                    if new.len() == most {
                        break;
                    }
                }
            }
            out.new.insert(deck, new);
        }
        Ok(out)
    }
}

/// What can be studied now in every deck.
pub fn overview(db: &Connection, decks: &Decks, today: &Today) -> Result<Overview> {
    let limits = Limits::read(db, decks, today)?;
    let mut waiting = Waiting::read(
        db,
        decks,
        &limits,
        &decks.active(None),
        today,
        false,
        &HashMap::new(),
    )?;
    // What comes back later today (beyond any learn-ahead window) doesn't
    // wait: there would be nothing to study yet.
    let horizon = today.now.saturating_add(decks.rules.learn_ahead_ms());
    waiting
        .learning
        .retain(|r| r.due_at.unwrap_or(0) <= horizon);
    let behind = waiting.due.len() > limits.all.repeats as usize;
    let mut own: HashMap<i64, Counts> = HashMap::new();
    for row in &waiting.learning {
        own.entry(row.deck).or_default().learning += 1;
    }
    for d in &waiting.due {
        own.entry(d.row.deck).or_default().repeats += 1;
    }
    if !behind {
        for (&deck, new) in &waiting.new {
            own.entry(deck).or_default().new = new.len() as u32;
        }
    }
    // From the innermost decks outwards, each within its own limits.
    let mut order: Vec<(usize, i64)> = decks
        .iter()
        .map(|d| (decks.path(d.id).count(), d.id))
        .collect();
    order.sort_unstable_by_key(|&(depth, id)| (std::cmp::Reverse(depth), id));
    let mut out = Overview {
        behind,
        ..Overview::default()
    };
    for (_, id) in order {
        let counts = own
            .get(&id)
            .copied()
            .unwrap_or_default()
            .most(limits.each[&id]);
        match decks.path(id).nth(1) {
            Some(parent) => {
                let sum = own.entry(parent.id).or_default();
                *sum = sum.plus(counts);
            }
            None => out.all = out.all.plus(counts),
        }
        out.decks.insert(id, counts.most(limits.all));
    }
    out.all = out.all.most(limits.all);
    Ok(out)
}

/// A card in a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    id: i64,
    note: i64,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    New,
    Learning { at: i64 },
    Repeat,
}

/// The cards of today in their order. It is kept in memory and follows each
/// answer, so that the next card needs no search.
#[derive(Clone, Debug, Default)]
pub struct Session {
    main: VecDeque<Item>,
    learning: Vec<Item>,
    /// Optional learn-ahead window in milliseconds (`0`: off, standard FSRS-7).
    learn_ahead_ms: i64,
    /// Brought back by undo: comes before all others.
    pub(crate) first: Option<i64>,
}

/// What [`Session::back`] needs to take back one change.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// Taken out of `main`, with their places from front to back.
    main: Vec<(usize, Item)>,
    learning: Vec<Item>,
    /// Put at the end of `main`.
    last: bool,
}

impl Session {
    /// Of one deck with what is inside it, or of all.
    pub fn start(
        db: &Connection,
        decks: &Decks,
        models: &Models,
        deck: Option<i64>,
        today: &Today,
    ) -> Result<Self> {
        Self::start_with_book(db, decks, models, deck, today, &HashMap::new())
    }

    /// Like [`Session::start`], also applying book word priorities for decks
    /// using [`Order::Book`].
    pub fn start_with_book(
        db: &Connection,
        decks: &Decks,
        models: &Models,
        deck: Option<i64>,
        today: &Today,
        book_orders: &HashMap<Lang, Arc<BookOrder>>,
    ) -> Result<Self> {
        let mut limits = Limits::read(db, decks, today)?;
        let mut waiting = Waiting::read(
            db,
            decks,
            &limits,
            &decks.active(None),
            today,
            true,
            book_orders,
        )?;
        let behind = waiting.due.len() > limits.all.repeats as usize;
        if deck.is_some() {
            let active = decks.active(deck);
            waiting.learning.retain(|r| active.contains(&r.deck));
            waiting.due.retain(|d| active.contains(&d.row.deck));
            waiting.new.retain(|deck, _| active.contains(deck));
        }
        let item = |r: &Entry, kind| Item {
            id: r.id,
            note: r.note,
            kind,
        };

        // What is most likely forgotten first.
        let recall = |d: &Due| {
            let days = d.last_at.map_or(0.0, |last| elapsed(last, today.now));
            let lang = d
                .lang
                .or_else(|| decks.path(d.row.deck).find_map(|dk| dk.lang));
            d.memory.map_or(0.0, |m| models.of(lang).recall(m, days))
        };
        let mut due: Vec<(f64, Item, i64)> = waiting
            .due
            .iter()
            .map(|d| (recall(d), item(&d.row, Kind::Repeat), d.row.deck))
            .collect();
        due.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        let due: Vec<Item> = due
            .into_iter()
            .filter(|d| limits.take(d.2, |l| &mut l.repeats))
            .map(|d| d.1)
            .collect();

        // From every deck in turn.
        let mut new = vec![];
        let mut from: Vec<_> = waiting.new.values().map(|n| n.iter()).collect();
        while !behind && !from.is_empty() {
            from.retain_mut(|cards| {
                let Some(row) = cards.next() else {
                    return false;
                };
                let fits = limits.take(row.deck, |l| &mut l.new);
                if fits {
                    new.push(item(row, Kind::New));
                }
                fits
            });
        }
        let learning = waiting.learning.iter();
        let learning = learning
            .map(|r| {
                item(
                    r,
                    Kind::Learning {
                        at: r.due_at.unwrap_or(0),
                    },
                )
            })
            .collect();
        Ok(Self {
            main: mix(due, new),
            learning,
            learn_ahead_ms: decks.rules.learn_ahead_ms(),
            first: None,
        })
    }

    /// These cards in this order, whether they are due or not.
    pub fn of(db: &Connection, cards: &[i64]) -> Result<Self> {
        let mut q = db.prepare_cached("SELECT note FROM cards WHERE id=?1")?;
        let mut main = VecDeque::with_capacity(cards.len());
        for &id in cards {
            if let Some(note) = q.query_row([id], |r| r.get(0)).optional()? {
                main.push_back(Item {
                    id,
                    note,
                    kind: Kind::Repeat,
                });
            }
        }
        Ok(Self {
            main,
            ..Self::default()
        })
    }

    /// Applies an optional learn-ahead window (in milliseconds) to this session.
    pub fn with_learn_ahead(mut self, learn_ahead_ms: i64) -> Self {
        self.learn_ahead_ms = learn_ahead_ms.max(0);
        self
    }

    /// The card to show now.
    pub fn next(&self, now: i64) -> Option<i64> {
        self.upcoming(now, 1).first().copied()
    }

    /// This card and the ones after it, to get them ready.
    pub fn upcoming(&self, now: i64, most: usize) -> Vec<i64> {
        let mut ready: Vec<(i64, i64)> = self
            .learning
            .iter()
            .filter_map(|i| match i.kind {
                Kind::Learning { at } if at <= now => Some((at, i.id)),
                _ => None,
            })
            .collect();
        ready.sort_unstable();
        let mut ahead: Vec<(i64, i64)> = if self.learn_ahead_ms > 0 {
            let horizon = now.saturating_add(self.learn_ahead_ms);
            self.learning
                .iter()
                .filter_map(|i| match i.kind {
                    Kind::Learning { at } if at > now && at <= horizon => Some((at, i.id)),
                    _ => None,
                })
                .collect()
        } else {
            vec![]
        };
        ahead.sort_unstable();
        let main = self.main.iter().map(|i| i.id);
        let all = ready
            .iter()
            .map(|s| s.1)
            .chain(main)
            .chain(ahead.iter().map(|s| s.1));
        let others = all.filter(|&id| Some(id) != self.first);
        self.first.into_iter().chain(others).take(most).collect()
    }

    /// If [`Session::next`] has nothing: when a card comes back today.
    pub fn later(&self) -> Option<i64> {
        let at = self.learning.iter().map(|i| match i.kind {
            Kind::Learning { at } => at,
            _ => 0,
        });
        at.min().map(|t| t.saturating_sub(self.learn_ahead_ms))
    }

    /// [`Self::left`] without what comes back later than this round.
    pub fn free(&self, now: i64) -> Counts {
        let horizon = now.saturating_add(self.learn_ahead_ms);
        let ready = |i: &&Item| matches!(i.kind, Kind::Learning { at } if at <= horizon);
        Counts {
            learning: self.learning.iter().filter(ready).count() as u32,
            ..self.left()
        }
    }

    pub fn left(&self) -> Counts {
        let new = self.main.iter().filter(|i| i.kind == Kind::New).count() as u32;
        Counts {
            new,
            learning: self.learning.len() as u32,
            repeats: self.main.len() as u32 - new,
        }
    }

    /// `card` as it is after the answer.
    pub fn answered(&mut self, card: &Card, apart: bool) -> Before {
        let before = self.take(|i| i.id == card.id || apart && i.note == card.note, card.id);
        if let Some(at) = card.due_at {
            let kind = Kind::Learning { at };
            self.learning.push(Item {
                id: card.id,
                note: card.note,
                kind,
            });
        }
        before
    }

    /// It was paused, hidden or deleted.
    pub fn remove(&mut self, card: i64) -> Before {
        self.take(|i| i.id == card, card)
    }

    /// It comes once more after all others. For practice, which has no dates.
    pub fn later_again(&mut self, card: &Card) -> Before {
        let mut before = self.remove(card.id);
        self.main.push_back(Item {
            id: card.id,
            note: card.note,
            kind: Kind::Repeat,
        });
        before.last = true;
        before
    }

    fn take(&mut self, of_main: impl Fn(&Item) -> bool, card: i64) -> Before {
        let mut before = Before {
            learning: self.learning.clone(),
            ..Before::default()
        };
        let mut place = 0;
        self.main.retain(|i| {
            let gone = of_main(i);
            if gone {
                before.main.push((place, *i));
            }
            place += 1;
            !gone
        });
        self.learning.retain(|i| i.id != card);
        self.first = self.first.filter(|&f| f != card);
        before
    }

    /// As it was before the last change, with `card` in front. Changes are
    /// taken back in turn, the last one first.
    pub fn back(&mut self, before: Before, card: i64) {
        if before.last {
            self.main.pop_back();
        }
        for (place, item) in before.main {
            self.main.insert(place.min(self.main.len()), item);
        }
        self.learning = before.learning;
        self.first = Some(card);
    }
}

/// New cards evenly between the others.
fn mix(due: Vec<Item>, new: Vec<Item>) -> VecDeque<Item> {
    let all = due.len() + new.len();
    let (mut due, mut new) = (
        due.into_iter().peekable(),
        new.into_iter().enumerate().peekable(),
    );
    let count = new.len();
    let mut out = VecDeque::with_capacity(all);
    while out.len() < all {
        let place = |i: usize| (i + 1) * (all + 1) / (count + 1) - 1;
        let turn = new.peek().is_some_and(|(i, _)| place(*i) <= out.len());
        let next = if turn || due.peek().is_none() {
            new.next().map(|n| n.1)
        } else {
            due.next()
        };
        out.extend(next);
    }
    out
}

/// How long the user takes for a card, for "9 minutes": the mean of their
/// last 500 answers, none of them longer than a minute. `None` before there
/// are 50.
pub fn pace(db: &Connection) -> Result<Option<u32>> {
    let (answers, mean): (u32, Option<f64>) = db
        .prepare_cached(
            "SELECT count(*),avg(took) FROM
             (SELECT min(took,60000) took FROM reviews WHERE rating>0 ORDER BY id DESC LIMIT 500)",
        )?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(mean.filter(|_| answers >= 50).map(|m| m.round() as u32))
}

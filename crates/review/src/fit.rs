//! Fitting FSRS-7 to the user, and what follows from new parameters.

use crate::day::{DAY, Today};
use crate::memory::{Model, Models, begins, counts, elapsed};
use crate::rules::Decks;
use crate::schedule::{Fuzz, intervals};
use crate::store::{Card, How, Memory, Params, Phase, Review, Store, get, lang, made_at};
use crate::{Result, said};
use fsrs::{
    CardPrefix, CardPrefixes, CardReviews, ComputeParametersInput, ComputeParametersVersion, FSRS,
    FSRSReview,
};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

/// Reviews of a language before its first fit: with fewer the library doesn't
/// train.
pub const ENOUGH: u32 = 64;
/// Between two fits.
const APART: i64 = 7 * DAY;

fn tag(lang: Option<Lang>) -> &'static str {
    lang.map_or("", Lang::tag)
}
fn tried(lang: Option<Lang>) -> String {
    format!("fitted.{}", tag(lang))
}
fn pending(lang: Option<Lang>) -> String {
    format!("recalculate.{}", tag(lang))
}

/// The histories of one language as FSRS wants them, oldest answer first.
#[derive(Default)]
pub(crate) struct Histories {
    data: CardPrefixes,
    reviews: u32,
    /// Cards that were begun. `None`: the beginning is missing.
    open: HashMap<i64, Option<Open>>,
}

struct Open {
    index: u32,
    last: i64,
}

impl Histories {
    /// The next entry of the log.
    fn push(&mut self, r: &Review) {
        if r.how == How::Reset || begins(r) {
            self.open.remove(&r.card);
        }
        if !counts(r) {
            return;
        }
        let now = made_at(r.id);
        let cards = &mut self.data.cards;
        let card = self.open.entry(r.card).or_insert_with(|| {
            begins(r).then(|| {
                let index = cards.len() as u32;
                cards.push(CardReviews {
                    card_id: index.into(),
                    reviews: vec![],
                });
                Open { index, last: now }
            })
        });
        let Some(card) = card else { return };
        let reviews = &mut cards[card.index as usize].reviews;
        reviews.push(FSRSReview {
            rating: r.rating.into(),
            delta_t: elapsed(card.last, now) as f32,
        });
        card.last = now;
        self.reviews += 1;
        if reviews.len() > 1 {
            self.data.prefixes.push(CardPrefix {
                card_index: card.index,
                len: reviews.len() as u32,
            });
        }
    }

    pub(crate) fn add(&mut self, reviews: &[Review]) {
        reviews.iter().for_each(|r| self.push(r));
    }

    fn answer(&self, p: &CardPrefix) -> &FSRSReview {
        &self.data.cards[p.card_index as usize].reviews[p.len as usize - 1]
    }

    /// For each answer after a night: the chance that was predicted, and
    /// whether the card was known.
    pub(crate) fn predictions(mut self, model: &Model) -> Result<Vec<(f64, bool)>> {
        let mut nights = std::mem::take(&mut self.data.prefixes);
        nights.retain(|p| self.answer(p).delta_t >= 0.4);
        let said = model.predict(&self.data.cards, &nights)?;
        let known = nights.iter().map(|p| self.answer(p).rating > 1);
        Ok(said.into_iter().map(f64::from).zip(known).collect())
    }
}

/// Reads the whole log once, in the order in which it was written. Cards that
/// were deleted count as well. Those whose beginning is missing don't: their
/// memory at the first answer isn't known.
fn histories(db: &Connection) -> Result<HashMap<Option<Lang>, Histories>> {
    let decks = Decks::read(db)?;
    let mut langs: HashMap<i64, Option<Lang>> = HashMap::new();
    {
        let mut q = db.prepare("SELECT id,lang FROM gone WHERE what='card'")?;
        for row in q.query_map([], |r| Ok((r.get(0)?, lang(r)?)))? {
            let (card, l) = row?;
            langs.insert(card, l);
        }
    }
    {
        let mut q =
            db.prepare("SELECT c.id,c.deck,n.lang FROM cards c JOIN notes n ON n.id=c.note")?;
        for row in q.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, lang(r)?))
        })? {
            let (card, deck, l) = row?;
            let resolved = l.or_else(|| decks.path(deck).find_map(|d| d.lang));
            langs.insert(card, resolved);
        }
    }
    let mut out: HashMap<Option<Lang>, Histories> = HashMap::new();
    let mut q = db.prepare("SELECT * FROM reviews ORDER BY id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let r = Review::row(r)?;
        let lang = langs.get(&r.card).copied().flatten();
        out.entry(lang).or_default().push(&r);
    }
    Ok(out)
}

/// The outcome for one language.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub lang: Option<Lang>,
    pub reviews: u32,
    /// `None`: those from before, or the default ones, predict as well.
    pub params: Option<Params>,
}

fn fit_one(lang: Option<Lang>, h: &Histories, was: Option<&Params>, now: i64) -> Result<Fitted> {
    let mut fitted = Fitted {
        lang,
        reviews: h.reviews,
        params: None,
    };
    if h.data.prefixes.is_empty() {
        return Ok(fitted);
    }
    let weights = fsrs::compute_parameters_from_card_prefixes(
        &h.data,
        ComputeParametersInput {
            model_version: ComputeParametersVersion::Fsrs7,
            // As the FSRS project advises for scheduling.
            enable_sched_penalties: true,
            ..Default::default()
        },
    )?;
    // Both are measured by the library, as it says apps should do.
    let error = |weights: &[f32]| -> Result<f64> {
        let said = FSRS::new(weights)?.evaluate_from_card_prefixes(&h.data, |_| true)?;
        Ok(said.log_loss.into())
    };
    let before = error(was.map_or(&fsrs::DEFAULT_PARAMETERS[..], |p| &p.weights))?;
    let after = error(&weights)?;
    if after < before {
        fitted.params = Some(Params {
            lang,
            weights,
            fitted: now,
            reviews: h.reviews,
            before,
            after,
        });
    }
    Ok(fitted)
}

/// Whether some language is to be fitted: enough answers, and the last time
/// was a week ago. Quick.
pub fn is_time(db: &Connection, now: i64) -> Result<bool> {
    let mut q = db.prepare("SELECT value FROM meta WHERE key LIKE 'fitted.%'")?;
    let last = q.query_map([], |r| r.get::<_, String>(0))?;
    let last: Vec<String> = last.collect::<rusqlite::Result<_>>()?;
    if let Some(last) = last.iter().filter_map(|t| t.parse::<i64>().ok()).max()
        && (0..APART).contains(&(now - last))
    {
        return Ok(false);
    }
    let sql = "SELECT 1 FROM reviews LIMIT 1 OFFSET ?1";
    let enough = db.query_row(sql, [ENOUGH - 1], |_| Ok(())).optional()?;
    Ok(enough.is_some())
}

/// Fits every language with enough answers. Only reads, so it may run on a
/// connection of its own while the user goes on. Then [`save`].
pub fn fit(db: &Connection, now: i64) -> Result<Vec<Fitted>> {
    let mut out = vec![];
    for (lang, h) in histories(db)? {
        if h.reviews >= ENOUGH {
            let was = Params::read(db, lang)?;
            out.push(fit_one(lang, &h, was.as_ref(), now)?);
        }
    }
    out.sort_by_key(|f| tag(f.lang));
    Ok(out)
}

/// Keeps the parameters and notes that the cards have to follow, see
/// [`Recalculation`].
pub fn save(store: &mut Store, fitted: &[Fitted], now: i64) -> Result<()> {
    store.write(|act| {
        for f in fitted {
            if let Some(p) = &f.params {
                act.put_params(p)?;
                act.set(&pending(f.lang), "1")?;
            }
            act.set(&tried(f.lang), &now.to_string())?;
        }
        // Too few answers yet: look again in a week, not at every start.
        act.set("fitted.any", &now.to_string())
    })
}

/// Works out the memory of all cards of a language again from the log. Dates
/// stay. In small steps, so that answers don't have to wait; after a restart
/// it begins again.
pub struct Recalculation {
    lang: Option<Lang>,
    model: Model,
    cards: Vec<i64>,
    done: usize,
}

impl Recalculation {
    /// The next one that is due, if any.
    pub fn pending(db: &Connection) -> Result<Option<Self>> {
        let decks = Decks::read(db)?;
        for target_lang in Lang::ALL.into_iter().map(Some).chain([None]) {
            if get(db, &pending(target_lang))?.is_none() {
                continue;
            }
            let mut q = db.prepare(
                "SELECT c.id,c.deck,n.lang FROM cards c JOIN notes n ON n.id=c.note
                 WHERE c.last_at IS NOT NULL ORDER BY c.id",
            )?;
            let mut cards = Vec::new();
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let deck: i64 = r.get(1)?;
                let l = lang(r)?.or_else(|| decks.path(deck).find_map(|d| d.lang));
                if l == target_lang {
                    cards.push(id);
                }
            }
            let model = Model::new(Params::read(db, target_lang)?.as_ref())?;
            return Ok(Some(Self {
                lang: target_lang,
                model,
                cards,
                done: 0,
            }));
        }
        Ok(None)
    }

    /// Cards done and all.
    pub fn progress(&self) -> (usize, usize) {
        (self.done, self.cards.len())
    }

    /// A hundred cards. `false` when all are done.
    pub fn step(&mut self, store: &mut Store) -> Result<bool> {
        let cards = &self.cards[self.done..(self.done + 100).min(self.cards.len())];
        store.write(|act| {
            for &card in cards {
                let log = Review::of_card(act, card)?;
                // Without a usable log, what the card has is the best guess.
                if let Some(memory) = self.model.replay(&log)? {
                    remember(act, card, memory)?;
                }
            }
            if self.done + cards.len() == self.cards.len() {
                act.execute("DELETE FROM meta WHERE key=?1", [pending(self.lang)])?;
            }
            Ok(())
        })?;
        self.done += cards.len();
        Ok(self.done < self.cards.len())
    }
}

/// Every device works this out itself, so it isn't a change to be sent.
fn remember(db: &Connection, card: i64, m: Memory) -> Result<()> {
    let sql = "UPDATE cards SET stability=?2,difficulty=?3,stability_fast=?4 WHERE id=?1";
    db.prepare_cached(sql)?
        .execute(params![card, m.stability, m.difficulty, m.stability_fast])?;
    Ok(())
}

/// A card and its new date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub card: i64,
    pub days: f64,
    pub due_day: i32,
}

/// The interval that the last answer to a card gives, with the order of the
/// four answers, which may add a day to a short one.
fn exact(db: &Connection, decks: &Decks, model: &Model, card: &Card) -> Result<Option<f64>> {
    let mut log = Review::of_card(db, card.id)?;
    log.retain(|r| counts(r) || r.how == How::Reset);
    let Some(answer) = log.pop().filter(counts) else {
        return Ok(None);
    };
    let before = model.replay(&log)?;
    let since = log
        .last()
        .map_or(0.0, |r| elapsed(made_at(r.id), made_at(answer.id)));
    let phase = match answer.how {
        How::Learn if before.is_some() => Phase::Learning(1),
        How::Relearn => Phase::Relearning(0),
        _ => Phase::Review,
    };
    let next = model.next(before, since, decks.retention(card.deck))?;
    // Not all of its log is there: then its memory alone counts.
    let logged = next[usize::from(answer.rating) - 1].memory.stability;
    let known = card.memory.map_or(0.0, |m| m.stability);
    if (logged - known).abs() > known * 0.01 {
        return Ok(None);
    }
    let fuzz = Fuzz::of(decks, card.id, card.reps, since);
    let all = intervals(next.map(|n| n.days), phase, before.is_none(), fuzz);
    Ok(all.get(usize::from(answer.rating) - 1).map(|n| n.0))
}

/// Which cards would get another date after the parameters or the retention
/// changed: "Reschedule" shows how many before anything happens. Cards that
/// are being learned stay.
pub fn reschedule(
    db: &Connection,
    decks: &Decks,
    models: &Models,
    today: &Today,
) -> Result<Vec<Moved>> {
    let mut out = vec![];
    each_moved(db, decks, models, today, true, |m| out.push(m))?;
    Ok(out)
}

/// How many [`reschedule`] would move. Reads few logs, so it is quick.
pub fn would_move(db: &Connection, decks: &Decks, models: &Models, today: &Today) -> Result<u32> {
    let mut n = 0;
    each_moved(db, decks, models, today, false, |_| n += 1)?;
    Ok(n)
}

/// Without `dates` only whether a card moves is right, not to which day.
fn each_moved(
    db: &Connection,
    decks: &Decks,
    models: &Models,
    today: &Today,
    dates: bool,
    mut found: impl FnMut(Moved),
) -> Result<()> {
    let mut q = db.prepare(
        "SELECT c.*,n.lang FROM cards c JOIN notes n ON n.id=c.note
         WHERE c.due_day IS NOT NULL AND c.due_at IS NULL AND c.phase=0 AND c.last_at IS NOT NULL
         AND c.stability IS NOT NULL ORDER BY c.due_day,c.id",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (card, note_lang) = (Card::row(r)?, lang(r)?);
        let (Some(memory), Some(last), Some(was)) = (card.memory, card.last_at, card.due_day)
        else {
            continue;
        };
        let last = today.day_of(last);
        let card_lang = note_lang.or_else(|| decks.path(card.deck).find_map(|d| d.lang));
        let model = models.of(card_lang);
        let days = model.days(memory, decks.retention(card.deck)).max(1.0);
        let fuzz = Fuzz::of(decks, card.id, card.reps, 0.0);
        let mut due_day = last + Fuzz::on(fuzz, days).round() as i32;
        // Its log is only read if it seems to move: then with what the answer
        // itself would have given, so that a second time moves nothing.
        // The order of the answers adds a day or two, the fuzz up to a sixth.
        let near = || f64::from((due_day - was).abs()) <= 4.0 + days * 0.2;
        if due_day != was
            && (dates || near())
            && let Some(days) = exact(db, decks, model, &card)?
        {
            due_day = last + days.round().max(1.0) as i32;
        }
        if due_day == was {
            continue;
        }
        found(Moved {
            card: card.id,
            days: f64::from(due_day - last),
            due_day,
        });
    }
    Ok(())
}

/// What a retention costs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Work {
    pub retention: f64,
    /// Answers a day, on average over the next 90 days.
    pub cards: f64,
}

/// The work for each retention: the user's cards, a sample if there are
/// many, and the new ones they would add, played through for 90 days.
pub fn work(
    db: &Connection,
    decks: &Decks,
    models: &Models,
    retentions: &[f64],
    today: &Today,
) -> Result<Vec<Work>> {
    const DAYS: i32 = 90;
    const SAMPLE: u32 = 400;
    if retentions.iter().any(|r| !(0.5..1.0).contains(r)) {
        return said("The chance of knowing a card must be between 50 and 100 %.");
    }
    let sql = "SELECT c.stability,c.difficulty,c.stability_fast,c.last_at,c.deck,n.lang
               FROM cards c JOIN notes n ON n.id=c.note
               WHERE c.paused=0 AND c.stability IS NOT NULL AND c.last_at IS NOT NULL";
    let count = "SELECT count(*) FROM cards WHERE paused=0 AND stability IS NOT NULL AND last_at IS NOT NULL";
    let all: u32 = db.query_row(count, [], |r| r.get(0))?;
    // Always the same cards, so that the number doesn't jump.
    let nth = all.div_ceil(SAMPLE).max(1);
    let mut q = db.prepare(&format!("{sql} AND (c.id>>20)%?1=0 LIMIT {}", SAMPLE * 2))?;
    let mut known = vec![];
    let mut rows = q.query([nth])?;
    while let Some(r) = rows.next()? {
        let memory = Memory {
            stability: r.get(0)?,
            difficulty: r.get(1)?,
            stability_fast: r.get(2)?,
        };
        let deck_id: i64 = r.get(4)?;
        let resolved_lang = lang(r)?.or_else(|| decks.path(deck_id).find_map(|d| d.lang));
        known.push((memory, elapsed(r.get(3)?, today.now), resolved_lang));
    }
    let each = if known.is_empty() {
        0.0
    } else {
        f64::from(all) / known.len() as f64
    };
    // New cards of the language most cards have.
    let mut langs: HashMap<Option<Lang>, u32> = HashMap::new();
    known
        .iter()
        .for_each(|k| *langs.entry(k.2).or_default() += 1);
    let main = langs
        .into_iter()
        .max_by_key(|&(l, n)| (n, tag(l)))
        .and_then(|(l, _)| l);

    // The expected number of answers, following the likelier and the less
    // likely branch together: Again leads back within the day.
    let play = |model: &Model, memory: Memory, first: f64, retention: f64| -> Result<f64> {
        let (mut day, mut memory, mut answers) = (first, memory, 0.0);
        let mut since = model.days(memory, retention).max(1.0);
        while day < f64::from(DAYS) {
            let forgot = 1.0 - model.recall(memory, since);
            answers += 1.0 + forgot;
            let next = model.next(Some(memory), since, retention)?;
            let (good, again) = (next[2], next[0]);
            let relearned = model.next(Some(again.memory), 10.0 / 1440.0, retention)?[2];
            let part = |a: f64, b: f64| a * (1.0 - forgot) + b * forgot;
            memory = Memory {
                stability: part(good.memory.stability, relearned.memory.stability),
                difficulty: part(good.memory.difficulty, relearned.memory.difficulty),
                stability_fast: part(good.memory.stability_fast, relearned.memory.stability_fast),
            };
            since = model.days(memory, retention).max(1.0);
            day += since;
        }
        Ok(answers)
    };
    let mut out = vec![];
    for &retention in retentions {
        let mut answers = 0.0;
        for &(memory, since, lang) in &known {
            let model = models.of(lang);
            // Overdue cards are not all done on the first day.
            let first = (model.days(memory, retention) - since).max(0.0);
            answers += play(model, memory, first, retention)? * each;
        }
        let model = models.of(main);
        let start = model.next(None, 0.0, retention)?[2];
        for day in 0..DAYS {
            let first = f64::from(day) + start.days.max(1.0);
            let one = 1.0 + play(model, start.memory, first, retention)?;
            answers += one * f64::from(decks.rules.new);
        }
        out.push(Work {
            retention,
            cards: answers / f64::from(DAYS),
        });
    }
    Ok(out)
}

impl Store {
    /// Gives the cards the dates from [`reschedule`]. Can be undone.
    pub fn apply(&mut self, label: &str, moved: &[Moved]) -> Result<()> {
        let now = crate::store::now_ms();
        self.act(label, |act| {
            for m in moved {
                if let Some(card) = Card::read(act, m.card)? {
                    act.put_card(&Card {
                        days: m.days,
                        due_day: Some(m.due_day),
                        changed: now.max(card.changed + 1),
                        ..card
                    })?;
                }
            }
            Ok(())
        })
    }
}

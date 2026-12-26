//! What is known about one card: how well it is remembered, and its answers.

use crate::Result;
use crate::memory::{Models, begins, counts, elapsed};
use crate::rules::Decks;
use crate::schedule::span;
use crate::store::{Card, How, Note, Review, made_at};
use rusqlite::Connection;
use serde::Serialize;

/// Points of the line for the time between two answers.
const POINTS: u32 = 24;
/// Of a card with more answers only the last ones are drawn.
const DRAWN: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    /// Milliseconds.
    pub at: i64,
    /// 0 if it wasn't an answer.
    pub rating: u8,
    /// "Date set", "Started over" and "Practice" have no button.
    pub what: &'static str,
    /// Until the card came back, "12 days".
    pub span: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct About {
    /// The chance of knowing it, from the first answer until now: places in
    /// time from 0 to 1, and chances.
    pub curve: Vec<(f32, f32)>,
    /// Where the curve starts, in milliseconds.
    pub from: Option<i64>,
    /// The chance the user wants.
    pub wanted: f64,
    pub now: Option<f64>,
    /// Until the chance falls to nine in ten.
    pub lasts: Option<String>,
    /// From 1 to 10.
    pub difficulty: Option<f64>,
    pub reviews: u32,
    pub forgotten: u32,
    /// The newest first.
    pub history: Vec<Entry>,
}

pub fn read(db: &Connection, card: i64, now: i64) -> Result<Option<About>> {
    let Some(card) = Card::read(db, card)? else {
        return Ok(None);
    };
    let decks = Decks::read(db)?;
    let lang = Note::read(db, card.note)?
        .and_then(|n| n.lang)
        .or_else(|| decks.path(card.deck).find_map(|d| d.lang));
    let models = Models::read(db)?;
    let model = models.of(lang);
    let log = Review::of_card(db, card.id)?;
    let entry = |r: &Review| Entry {
        at: made_at(r.id),
        rating: if counts(r) || r.how == How::Practice {
            r.rating
        } else {
            0
        },
        what: match r.how {
            How::Manual => "Date set",
            How::Reset => "Started over",
            How::Practice => "Practice",
            _ => "",
        },
        span: match r.how {
            How::Practice | How::Reset => String::new(),
            _ => span(r.days_after),
        },
    };
    let history = log.iter().rev().map(entry).collect();

    // From where the card last started over.
    let begin = log
        .iter()
        .rposition(|r| r.how == How::Reset || begins(r))
        .unwrap_or(0);
    let log = &log[begin..];
    let answers: Vec<usize> = (0..log.len()).filter(|&i| counts(&log[i])).collect();
    let shown = &answers[answers.len().saturating_sub(DRAWN)..];
    let from = shown.first().map(|&i| made_at(log[i].id));
    let mut curve = vec![];
    if let Some(from) = from {
        let all = elapsed(from, now).max(1e-6);
        for (n, &i) in shown.iter().enumerate() {
            // After the last answer it is what the card itself says.
            let last = card.memory.filter(|_| n + 1 == shown.len());
            let memory = last.map_or_else(|| model.replay(&log[..=i]), |m| Ok(Some(m)))?;
            let Some(memory) = memory else {
                continue;
            };
            let at = made_at(log[i].id);
            let until = shown.get(n + 1).map_or(now, |&i| made_at(log[i].id));
            let (start, days) = (elapsed(from, at), elapsed(at, until));
            for p in 0..=POINTS {
                let days = days * f64::from(p) / f64::from(POINTS);
                let chance = if p == 0 {
                    1.0
                } else {
                    model.recall(memory, days)
                };
                curve.push((((start + days) / all) as f32, chance as f32));
            }
        }
    }
    let since = card.last_at.map_or(0.0, |at| elapsed(at, now));
    Ok(Some(About {
        curve,
        from,
        wanted: decks.retention(card.deck),
        now: card.memory.map(|m| model.recall(m, since)),
        lasts: card.memory.map(|m| span(model.days(m, 0.9))),
        difficulty: card.memory.map(|m| m.difficulty),
        reviews: card.reps,
        forgotten: card.lapses,
        history,
    }))
}

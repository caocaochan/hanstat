//! From an answer to the next date, as the FSRS project does it.
//!
//! Rule 9 of the plan: only official FSRS-7. The model is the `fsrs` crate;
//! the learning steps, the order of the four answers and the fuzz are those of
//! `DefaultScheduler` of ts-fsrs 6 (MIT, © Open Spaced Repetition) with its
//! defaults. `schedule_tests.rs` compares every number with it. Nothing here
//! may raise, lower or cap an interval in any other way.

use crate::day::{DAY, Today};
use crate::memory::{LONGEST, Model, elapsed};
use crate::rules::Decks;
use crate::store::{Card, How, Memory, Phase, Review, id_at};
use crate::{Result, said};

/// Minutes.
const LEARNING: [f64; 2] = [1.0, 10.0];
const RELEARNING: [f64; 1] = [10.0];
/// A shorter interval keeps a card in learning.
const GRADUATING: f64 = 1.0;
/// From where to where, and how much of that part.
const FUZZ: [(f64, f64, f64); 3] = [
    (2.5, 7.0, 0.15),
    (7.0, 20.0, 0.1),
    (20.0, f64::INFINITY, 0.05),
];

/// What one of the four answers would do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub memory: Memory,
    pub days: f64,
    pub due_day: i32,
    /// It comes back on the same day at this time.
    pub due_at: Option<i64>,
    pub phase: Phase,
}

/// The step for an answer, and the one after it.
fn step(phase: Phase, new: bool, answer: usize) -> Option<(f64, u8)> {
    let (steps, at) = match phase {
        Phase::Learning(at) => (&LEARNING[..], at),
        Phase::Relearning(at) => (&RELEARNING[..], at),
        Phase::Review if new => (&LEARNING[..], 0),
        Phase::Review => return (answer == 0).then_some((RELEARNING[0], 0)),
    };
    steps.get(usize::from(at))?;
    match answer {
        0 => Some((steps[0], 0)),
        1 => {
            let hard = steps
                .get(1)
                .map_or(steps[0] * 1.5, |s| (steps[0] + s) / 2.0);
            Some((hard, at))
        }
        2 => steps.get(usize::from(at) + 1).map(|&s| (s, at + 1)),
        _ => None,
    }
}

/// Keeps a better answer from coming back sooner than those before it. The
/// first is Again.
fn in_order(days: &[f64]) -> f64 {
    let seconds = |days: f64| (days * 86_400.0).round();
    let (mut whole, mut short) = (None::<f64>, days[0]);
    for (i, &n) in days.iter().enumerate() {
        if n >= 1.0 {
            whole = Some(
                whole
                    .map_or(n, |w| n.max(if i > 0 { w + 1.0 } else { w }))
                    .min(LONGEST),
            );
        } else if whole.is_none() && i > 0 {
            let most = n.max(short);
            let same = short > 0.0
                && seconds(n) >= seconds(days[i - 1])
                && seconds(most) == seconds(short);
            short = if same { short + 1.0 / 86_400.0 } else { most };
        }
    }
    whole.unwrap_or(short)
}

/// The number of a card at an answer, from 0 to 1. The same on every device.
fn dice(card: i64, reps: u32) -> f64 {
    let seed = format!("{card}{reps}")
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, b| {
            (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
    let a = seed.wrapping_add(0x6d2b_79f5);
    let mut t = (a ^ (a >> 15)).wrapping_mul(a | 1);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

/// Moves an interval by a few days, if the user wants that.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fuzz {
    dice: f64,
    /// Days since the answer before.
    since: f64,
}

impl Fuzz {
    /// For the `reps`th answer to a card.
    pub(crate) fn of(decks: &Decks, card: i64, reps: u32, since: f64) -> Option<Self> {
        decks.rules.fuzz.then(|| Self {
            dice: dice(card, reps),
            since,
        })
    }
    pub(crate) fn on(this: Option<Self>, days: f64) -> f64 {
        let Some(fuzz) = this.filter(|_| days >= FUZZ[0].0) else {
            return days;
        };
        let part = |(from, to, part): (f64, f64, f64)| part * (days.min(to) - from).max(0.0);
        let room = 1.0 + FUZZ.into_iter().map(part).sum::<f64>();
        let most = (days + room).round().min(LONGEST);
        let mut least = (days - room).round().max(2.0);
        if days > fuzz.since {
            least = least.max(fuzz.since + 1.0);
        }
        let least = least.min(most);
        (fuzz.dice * (most - least + 1.0) + least).floor()
    }
}

/// The interval in days and the phase after Again, Hard, Good and Easy, from
/// the intervals of the model.
pub(crate) fn intervals(
    model: [f64; 4],
    phase: Phase,
    new: bool,
    fuzz: Option<Fuzz>,
) -> [(f64, Phase); 4] {
    let steps = [0, 1, 2, 3].map(|i| step(phase, new, i).map(|(m, next)| (m / 1440.0, next)));
    let mut days = [0.0; 4];
    for (i, days) in days.iter_mut().enumerate() {
        let model = Fuzz::on(fuzz, model[i]);
        *days = match steps[i] {
            // The model counts if it asks for longer: after Again only up to
            // a day.
            Some((step, _)) if i == 0 => step.max(model.min(GRADUATING)),
            Some((step, _)) => step.max(model),
            None => model.max(GRADUATING),
        };
    }
    [0, 1, 2, 3].map(|i| {
        let longer = steps[i].is_some_and(|s| s.0 != days[i]);
        let n = match steps[i] {
            Some((step, _)) if !longer => step,
            _ => in_order(&days[..=i]),
        };
        let at = steps[i].map_or(0, |s| s.1);
        let after = if n >= GRADUATING && !(longer && i == 0) {
            Phase::Review
        } else {
            match phase {
                Phase::Learning(_) => Phase::Learning(at),
                Phase::Review if new => Phase::Learning(at),
                _ => Phase::Relearning(at),
            }
        };
        (n, after)
    })
}

/// What each answer would do now: Again, Hard, Good, Easy.
pub fn choices(decks: &Decks, model: &Model, card: &Card, today: &Today) -> Result<[Choice; 4]> {
    let since = card.last_at.map_or(0.0, |last| elapsed(last, today.now));
    let next = model.next(card.memory, since, decks.retention(card.deck))?;
    let fuzz = Fuzz::of(decks, card.id, card.reps + 1, since);
    let days = intervals(
        next.map(|n| n.days),
        card.phase,
        card.due_day.is_none(),
        fuzz,
    );
    Ok([0, 1, 2, 3].map(|i| {
        let (days, phase) = days[i];
        let due_at = today.now + (days * DAY as f64) as i64;
        let short = days < GRADUATING && due_at < today.end;
        let whole = days.round().max(1.0) as i32;
        Choice {
            memory: next[i].memory,
            days: if short { days } else { whole.into() },
            due_day: if short { today.day } else { today.day + whole },
            due_at: short.then_some(due_at),
            phase,
        }
    }))
}

/// How long until the card comes back, for the buttons: "10 min", "12 days".
pub fn span(days: f64) -> String {
    let some = |n: f64, one: &str, many: &str| {
        let n = if n < 10.0 {
            (n * 10.0).round() / 10.0
        } else {
            n.round()
        };
        format!("{n} {}", if n == 1.0 { one } else { many })
    };
    match days * 24.0 {
        h if h * 60.0 < 1.0 => "< 1 min".into(),
        h if h < 0.99 => format!("{} min", (h * 60.0).round().max(1.0)),
        h if h < 23.5 => some(h.round(), "hour", "hours"),
        _ if days < 31.0 => some(days.round(), "day", "days"),
        _ if days < 365.0 => some(days / 30.4, "month", "months"),
        _ => some(days / 365.0, "year", "years"),
    }
}

/// The card after the answer, and the entry in the log.
pub fn answer(
    card: &Card,
    choices: &[Choice; 4],
    rating: u8,
    took_ms: u32,
    today: &Today,
) -> Result<(Card, Review)> {
    let Some(choice) = usize::from(rating)
        .checked_sub(1)
        .and_then(|i| choices.get(i))
    else {
        return said("There is no such answer.");
    };
    let how = match card.phase {
        Phase::Review if card.due_day.is_some() => How::Review,
        Phase::Relearning(_) => How::Relearn,
        _ => How::Learn,
    };
    let after = Card {
        due_day: Some(choice.due_day),
        due_at: choice.due_at,
        phase: choice.phase,
        last_at: Some(today.now),
        days: choice.days,
        memory: Some(choice.memory),
        reps: card.reps + 1,
        lapses: card.lapses + u32::from(rating == 1 && how == How::Review),
        hidden: None,
        changed: today.now,
        ..card.clone()
    };
    let review = Review {
        id: id_at(today.now),
        card: card.id,
        day: today.day,
        how,
        rating,
        took_ms,
        days_before: card.days,
        days_after: choice.days,
        due_day: Some(choice.due_day),
    };
    Ok((after, review))
}

//! Our dates against those of the official scheduler for FSRS-7. The numbers
//! were written by ts-fsrs itself (`docs/review-probes/m8/fsrs7.mjs`), so this
//! test must not be loosened to make a rule of our own fit.
use crate::Result;
use crate::day::DAY;
use crate::memory::Model;
use crate::rules::{Decks, Rules};
use crate::schedule::{Fuzz, choices, intervals};
use crate::store::*;

const OFFICIAL: &str = include_str!("../testdata/fsrs7.csv");

fn phase(state: f64, step: f64) -> Phase {
    match state as u8 {
        1 => Phase::Learning(step as u8),
        3 => Phase::Relearning(step as u8),
        _ => Phase::Review,
    }
}

fn near(a: f64, b: f64, part: f64) -> bool {
    (a - b).abs() <= part * b.abs() + 1e-6
}

#[test]
fn dates_are_what_fsrs_says() -> Result<()> {
    let model = Model::new(None)?;
    let mut store = Store::in_memory()?;
    let mut lines = 0;
    for line in OFFICIAL.lines().filter(|l| !l.starts_with('#')) {
        let v: Vec<&str> = line.split(',').collect();
        let id: i64 = v[2].parse().unwrap();
        let v: Vec<f64> = v.iter().map(|x| x.parse().unwrap()).collect();
        let (fuzzed, retention, reps, new) = (v[0] == 1.0, v[1], v[3] as u32, v[4] == 1.0);
        let memory = |v: &[f64]| Memory {
            stability: v[0],
            stability_fast: v[1],
            difficulty: v[2],
        };
        let was = phase(v[5], v[6]);
        let since = v[10] / DAY as f64;
        let next = model.next((!new).then(|| memory(&v[7..])), since, retention)?;
        store.quietly(|act| {
            Rules {
                fuzz: fuzzed,
                retention,
                ..Rules::default()
            }
            .save(act)
        })?;
        let decks = Decks::read(&store)?;
        let fuzz = Fuzz::of(&decks, id, reps + 1, since);
        let ours = intervals(next.map(|n| n.days), was, new, fuzz);
        for (i, official) in v[11..].chunks(6).enumerate() {
            let days = official[0] / DAY as f64;
            // The library calculates with fewer digits than ts-fsrs.
            assert!(near(ours[i].0, days, 2e-3), "{i}: {ours:?} {line}");
            assert_eq!(ours[i].1, phase(official[1], official[2]), "{i}: {line}");
            let (a, b) = (next[i].memory, memory(&official[3..]));
            assert!(
                near(a.stability, b.stability, 1e-3)
                    && near(a.stability_fast, b.stability_fast, 1e-3)
                    && near(a.difficulty, b.difficulty, 1e-3),
                "{i}: {a:?} {line}"
            );
        }
        lines += 1;
    }
    assert!(lines > 1000, "{lines}");
    Ok(())
}

/// How an interval becomes a date: under a day it is a time, from a day on
/// whole days, rounded as in the examples of the library.
#[test]
fn intervals_become_dates() -> Result<()> {
    let store = Store::in_memory()?;
    let (decks, model) = (Decks::read(&store)?, Model::new(None)?);
    let today = |hour| crate::day::Today::new(20_450 * DAY + hour * DAY / 24, 240, |_| 0);
    let card = Card::new(1, 0, 1);
    let t = today(9);
    let [again, hard, good, easy] = choices(&decks, &model, &card, &t)?;
    assert_eq!(again.due_at, Some(t.now + 60_000));
    assert_eq!(hard.due_day, t.day);
    assert_eq!((good.due_at, good.due_day), (None, t.day + 5));
    assert_eq!((easy.due_day - t.day, easy.days), (54, 54.0));
    // In the evening the same interval ends tomorrow, still in learning.
    let t = today(20);
    let hard = choices(&decks, &model, &card, &t)?[1];
    assert_eq!((hard.due_at, hard.due_day), (None, t.day + 1));
    assert_eq!(hard.phase, Phase::Learning(0));
    // An old card that was forgotten: ten minutes, or longer if FSRS says so,
    // up to a day.
    let old = |days: f64| -> Result<_> {
        let card = Card {
            due_day: Some(t.day),
            last_at: Some(t.now - (days * DAY as f64) as i64),
            memory: Some(model.guess(days)?),
            ..card.clone()
        };
        Ok(choices(&decks, &model, &card, &t)?[0])
    };
    assert_eq!(old(5.0)?.due_at, Some(t.now + 600_000));
    let known = old(2000.0)?;
    assert_eq!((known.due_at, known.due_day), (None, t.day + 1));
    assert!(matches!(known.phase, Phase::Relearning(0)));
    Ok(())
}

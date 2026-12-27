//! The scheduler: dates, spread, queue, fitting.
use crate::day::{DAY, Today};
use crate::memory::{Model, Models};
use crate::queue::{self, Counts, Session};
use crate::rules::{Decks, Order, Rules};
use crate::schedule::{self, Choice};
use crate::store::*;
use crate::{Result, fit, sample};
use fsrs::{DEFAULT_PARAMETERS, FSRS, FSRSItem, FSRSReview};
use hanstat_reading_core::lang::Lang;

const HOUR: i64 = DAY / 24;

fn utc(now: i64) -> Today {
    Today::new(now, 240, |_| 0)
}
/// A day in 2026 at this hour.
fn at(day: i64, hour: i64) -> Today {
    utc((20_450 + day) * DAY + hour * HOUR)
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A top deck with two inside it, and `n` notes with `each` cards in the
/// first of them.
fn setup(n: usize, each: u32) -> Result<(Store, [i64; 3], Vec<Card>)> {
    let mut s = Store::in_memory()?;
    let (decks, cards) = s.quietly(|act| {
        let top = act.add_deck("Top", None, Some(Lang::Zh))?.id;
        let a = act.add_deck("A", Some(top), Some(Lang::Zh))?.id;
        let b = act.add_deck("B", Some(top), Some(Lang::Zh))?.id;
        Ok(([top, a, b], add(act, a, n, each)?))
    })?;
    Ok((s, decks, cards))
}

fn add(act: &Act, deck: i64, n: usize, each: u32) -> Result<Vec<Card>> {
    if Kind::read(act, 1)?.is_none() {
        act.put_kind(&Kind {
            id: 1,
            name: "K".into(),
            cloze: false,
            fields: vec!["F".into()],
            roles: vec![Role::Word],
            templates: vec![],
            css: String::new(),
            look: Default::default(),
            original: serde_json::Value::Null,
            changed: 0,
        })?;
    }
    let mut out = vec![];
    for i in 0..n {
        let note = Note::new(1, Some(Lang::Zh), vec![format!("w{i}")]);
        act.put_note(note.clone())?;
        for ord in 0..each {
            let card = Card::new(note.id, ord, deck);
            act.put_card(&card)?;
            out.push(card);
        }
    }
    Ok(out)
}

fn rules(s: &mut Store, r: Rules) -> Result<()> {
    s.quietly(|act| r.save(act))
}
fn option(s: &mut Store, deck: i64, key: &str, value: serde_json::Value) -> Result<()> {
    let mut d = Deck::read(s, deck)?.unwrap();
    d.options.insert(key.into(), value);
    s.quietly(|act| act.put_deck(d))
}

/// Answers a card and saves it.
fn answer(
    s: &mut Store,
    decks: &Decks,
    models: &Models,
    id: i64,
    rating: u8,
    t: &Today,
) -> Result<Card> {
    let card = Card::read(s, id)?.unwrap();
    let lang = Note::read(s, card.note)?.unwrap().lang;
    let choices = schedule::choices(decks, models.of(lang), &card, t)?;
    let (after, review) = schedule::answer(&card, &choices, rating, 3000, t)?;
    s.act("Answer", |act| act.answer(&after, &review))?;
    Ok(Card::read(s, id)?.unwrap())
}

#[test]
fn numbers_are_those_of_fsrs() -> Result<()> {
    let model = Model::new(None)?;
    let theirs = FSRS::new(&DEFAULT_PARAMETERS).unwrap();
    let (mut memory, mut log, mut items) = (None, vec![], vec![]);
    let mut now = at(0, 9).now;
    for (rating, days) in [
        (3, 0.0),
        (1, 5.2),
        (3, 0.007),
        (3, 1.0),
        (2, 4.0),
        (4, 11.6),
        (1, 90.0),
        (3, 0.01),
    ] {
        now += (days * DAY as f64) as i64;
        let since = if log.is_empty() { 0.0 } else { days };
        memory = Some(model.next(memory, since, 0.9)?[rating - 1].memory);
        let how = if log.is_empty() {
            How::Learn
        } else {
            How::Review
        };
        log.push(Review {
            id: id_at(now),
            card: 1,
            day: 0,
            how,
            rating: rating as u8,
            took_ms: 1,
            days_before: 0.0,
            days_after: 0.0,
            due_day: None,
        });
        items.push(FSRSReview {
            rating: rating as u32,
            delta_t: since as f32,
        });
        let want = theirs
            .memory_state(
                FSRSItem {
                    reviews: items.clone(),
                },
                None,
            )
            .unwrap();
        for got in [memory.unwrap(), model.replay(&log)?.unwrap()] {
            let near = |a: f64, b: f32| (a - f64::from(b)).abs() < 1e-3 * f64::from(b).max(1.0);
            assert!(
                near(got.stability, want.stability)
                    && near(got.difficulty, want.difficulty)
                    && near(got.stability_fast, want.stability_fast),
                "{got:?} {want:?}"
            );
        }
    }
    // At the interval the chance is the one that was asked for.
    let memory = memory.unwrap();
    for retention in [0.7, 0.9, 0.97] {
        assert!((model.recall(memory, model.days(memory, retention)) - retention).abs() < 0.002);
    }
    // Practice and dates set by hand say nothing about memory; after a reset
    // the card is new.
    let of = |how, rating| Review {
        how,
        rating,
        id: id_at(now + DAY),
        ..log[0].clone()
    };
    let mut more = log.clone();
    more.extend([of(How::Practice, 1), of(How::Manual, 0)]);
    assert_eq!(model.replay(&more)?, model.replay(&log)?);
    more.push(of(How::Reset, 0));
    assert_eq!(model.replay(&more)?, None);
    // Without its beginning, from the interval it had.
    let late = Review {
        days_before: 40.0,
        ..log[1].clone()
    };
    let good = Review {
        rating: 3,
        ..late.clone()
    };
    assert!(model.replay(&[good])?.unwrap().stability > model.replay(&[late])?.unwrap().stability);
    Ok(())
}

#[test]
fn what_an_answer_writes() -> Result<()> {
    let (mut s, _, cards) = setup(1, 1)?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let id = cards[0].id;
    let how = |s: &Store| Review::of_card(s, id).unwrap().last().unwrap().how;
    let c = answer(&mut s, &decks, &models, id, 1, &at(0, 9))?;
    assert_eq!((how(&s), c.lapses, c.reps), (How::Learn, 0, 1));
    // Known, but only just: once more today.
    let c = answer(&mut s, &decks, &models, id, 3, &at(0, 10))?;
    assert_eq!((how(&s), c.due_at.is_some()), (How::Learn, true));
    let c = answer(&mut s, &decks, &models, id, 3, &at(0, 20))?;
    assert_eq!((how(&s), c.due_at), (How::Learn, None));
    let c = answer(&mut s, &decks, &models, id, 1, &at(5, 9))?;
    assert_eq!((how(&s), c.lapses), (How::Review, 1));
    assert!(c.due_at.is_some());
    let c = answer(&mut s, &decks, &models, id, 1, &at(5, 10))?;
    assert_eq!((how(&s), c.lapses), (How::Relearn, 1));
    let log = Review::of_card(&s, id)?;
    assert_eq!(
        log.iter().map(|r| r.day).collect::<Vec<_>>(),
        [20_450, 20_450, 20_450, 20_455, 20_455]
    );
    assert_eq!(log.last().unwrap().days_after, c.days);
    assert_eq!(models.of(Some(Lang::Zh)).replay(&log)?, c.memory);
    let choices = schedule::choices(&decks, models.of(None), &c, &at(6, 9))?;
    assert!(schedule::answer(&c, &choices, 0, 1, &at(6, 9)).is_err());
    assert!(schedule::answer(&c, &choices, 5, 1, &at(6, 9)).is_err());
    Ok(())
}

#[test]
fn better_answers_never_come_back_sooner() -> Result<()> {
    let mut s = sample::small()?;
    let t = utc(now_ms());
    for retention in [0.7, 0.9, 0.97] {
        rules(
            &mut s,
            Rules {
                retention,
                ..Rules::default()
            },
        )?;
        let (decks, model) = (Decks::read(&s)?, Model::new(None)?);
        let ids: Vec<i64> = s
            .prepare("SELECT id FROM cards")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let card = Card::read(&s, id)?.unwrap();
            let c = schedule::choices(&decks, &model, &card, &t)?;
            let time = |c: &Choice| (c.due_day, c.due_at.unwrap_or(0));
            assert!(c.windows(2).all(|w| time(&w[0]) <= time(&w[1])), "{c:?}");
            assert!(
                c.iter()
                    .all(|c| c.due_day > t.day || c.due_at.is_some_and(|a| a > t.now))
            );
            assert_eq!(
                c,
                schedule::choices(&decks, &model, &card, &t)?,
                "the same again"
            );
        }
    }
    Ok(())
}

#[test]
fn decks_take_over_rules_but_not_limits() -> Result<()> {
    let (mut s, [top, a, b], _) = setup(1, 1)?;
    option(&mut s, top, "retention", 0.8.into())?;
    option(&mut s, top, "new", 3.into())?;
    option(&mut s, a, "retention", 5.into())?;
    option(&mut s, b, "order", "random".into())?;
    let d = Decks::read(&s)?;
    assert_eq!(
        (d.retention(top), d.retention(a), d.retention(b)),
        (0.8, 0.97, 0.8)
    );
    assert_eq!(
        (d.limits(top), d.limits(a)),
        ((Some(3), None), (None, None))
    );
    assert_eq!((d.order(a), d.order(b)), (Order::Book, Order::Random));
    // Written by a newer 夜读, or nonsense.
    option(&mut s, a, "order", "by_moon".into())?;
    option(&mut s, a, "retention", "much".into())?;
    let d = Decks::read(&s)?;
    assert_eq!((d.order(a), d.retention(a)), (Order::Added, 0.9));
    s.quietly(|act| act.set("rules", r#"{"new":7,"later":1}"#))?;
    assert_eq!(
        Rules::read(&s)?,
        Rules {
            new: 7,
            ..Rules::default()
        }
    );
    Ok(())
}

/// Checks that the numbers beside each deck are those of its session.
fn agree(s: &Store, t: &Today) -> Result<queue::Overview> {
    let (decks, models) = (Decks::read(s)?, Models::read(s)?);
    let o = queue::overview(s, &decks, t)?;
    let all = Session::start(s, &decks, &models, None, t)?;
    assert_eq!(all.free(t.now), o.all);
    // No round is offered that would be empty.
    assert_eq!(o.all.all() == 0, all.upcoming(t.now, 1).is_empty());
    for d in Deck::all(s)? {
        let session = Session::start(s, &decks, &models, Some(d.id), t)?;
        assert_eq!(session.free(t.now), o.decks[&d.id], "{}", d.name);
    }
    Ok(o)
}

#[test]
fn limits_hold_for_decks_and_what_is_inside() -> Result<()> {
    let (mut s, [top, a, b], cards) = setup(30, 1)?;
    s.quietly(|act| add(act, b, 30, 1))?;
    let t = at(0, 9);
    let new = |n| Counts {
        new: n,
        ..Counts::default()
    };
    assert_eq!(agree(&s, &t)?.all, new(10));
    // From both decks in turn.
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let session = Session::start(&s, &decks, &models, None, &t)?;
    let of_a = session
        .upcoming(t.now, 99)
        .iter()
        .filter(|&&i| cards.iter().any(|c| c.id == i))
        .count();
    assert_eq!(of_a, 5);
    option(&mut s, a, "new", 2.into())?;
    let o = agree(&s, &t)?;
    assert_eq!(
        (o.all, o.decks[&a], o.decks[&b]),
        (new(10), new(2), new(10))
    );
    option(&mut s, top, "new", 6.into())?;
    let o = agree(&s, &t)?;
    assert_eq!(
        (o.all, o.decks[&top], o.decks[&a]),
        (new(6), new(6), new(2))
    );
    // What was answered counts, also after its card was deleted.
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    answer(&mut s, &decks, &models, cards[0].id, 3, &t)?;
    let o = agree(&s, &t)?;
    assert_eq!((o.all, o.decks[&a], o.decks[&b]), (new(5), new(1), new(5)));
    rules(
        &mut s,
        Rules {
            new: 3,
            ..Rules::default()
        },
    )?;
    s.quietly(|act| act.delete_cards(&[cards[0].id]))?;
    assert_eq!(agree(&s, &t)?.all, new(2));
    // The next day.
    assert_eq!(agree(&s, &at(1, 9))?.all, new(3));
    // Paused decks, paused and hidden cards.
    let mut d = Deck::read(&s, b)?.unwrap();
    d.paused = true;
    s.quietly(|act| act.put_deck(d))?;
    let rest: Vec<i64> = cards[1..].iter().map(|c| c.id).collect();
    s.quietly(|act| act.pause(&rest[1..], true))?;
    assert_eq!(agree(&s, &at(1, 9))?.all, new(1));
    s.quietly(|act| act.hide(&rest[..1], Some(at(2, 9).day)))?;
    assert_eq!(agree(&s, &at(1, 9))?.all, new(0));
    assert_eq!(agree(&s, &at(2, 9))?.all, new(1));
    Ok(())
}

#[test]
fn one_card_of_a_note_a_day() -> Result<()> {
    let (mut s, [top, ..], cards) = setup(4, 2)?;
    let t = at(0, 9);
    assert_eq!(agree(&s, &t)?.all.new, 4);
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let mut session = Session::start(&s, &decks, &models, None, &t)?;
    let first = session.next(t.now).unwrap();
    assert_eq!(first, cards[0].id);
    // Forgotten: it comes again itself, its sibling doesn't.
    let after = answer(&mut s, &decks, &models, first, 1, &t)?;
    session.answered(&after, decks.apart(after.deck));
    let t = at(0, 10);
    let o = agree(&s, &t)?;
    assert_eq!(
        (o.all, session.left()),
        (
            Counts {
                new: 3,
                learning: 1,
                repeats: 0
            },
            o.all
        )
    );
    option(&mut s, top, "apart", false.into())?;
    assert_eq!(
        agree(&s, &t)?.all,
        Counts {
            new: 7,
            learning: 1,
            repeats: 0
        }
    );
    Ok(())
}

#[test]
fn no_new_cards_while_behind() -> Result<()> {
    let mut s = sample::small()?;
    let t = utc(now_ms());
    let o = agree(&s, &t)?;
    assert_eq!((o.all.new, o.behind), (10, false));
    let due = o.all.repeats;
    assert!((30..200).contains(&due), "{due}");
    rules(
        &mut s,
        Rules {
            repeats: Some(due - 1),
            ..Rules::default()
        },
    )?;
    let o = agree(&s, &t)?;
    assert_eq!((o.all.new, o.all.repeats, o.behind), (0, due - 1, true));
    rules(
        &mut s,
        Rules {
            repeats: Some(due),
            ..Rules::default()
        },
    )?;
    assert_eq!(agree(&s, &t)?.all.new, 10);
    Ok(())
}

#[test]
fn likely_forgotten_first_and_new_ones_between() -> Result<()> {
    let s = sample::small()?;
    let t = utc(now_ms());
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let ids = Session::start(&s, &decks, &models, None, &t)?.upcoming(t.now, 999);
    let cards: Vec<Card> = ids
        .iter()
        .map(|&i| Card::read(&s, i).unwrap().unwrap())
        .collect();
    let recall: Vec<f64> = cards
        .iter()
        .filter_map(|c| {
            let days = (t.now - c.last_at?) as f64 / DAY as f64;
            Some(models.of(None).recall(c.memory?, days))
        })
        .collect();
    assert!(recall.windows(2).all(|w| w[0] <= w[1]));
    let new: Vec<usize> = cards
        .iter()
        .enumerate()
        .filter(|c| c.1.due_day.is_none())
        .map(|c| c.0)
        .collect();
    let gaps: Vec<usize> = new.windows(2).map(|w| w[1] - w[0]).collect();
    let (least, most) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
    assert!(
        new.len() == 10 && new[0] > 1 && most - least <= 1,
        "{new:?}"
    );
    Ok(())
}

#[test]
fn a_day_from_start_to_end() -> Result<()> {
    let (mut s, _, _) = setup(12, 1)?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let mut t = at(0, 9);
    let mut session = Session::start(&s, &decks, &models, None, &t)?;
    let mut shown: Vec<(i64, i64)> = vec![];
    let mut past = vec![];
    let mut dice = Dice(3);
    let mut known = false;
    while session.left().all() > 0 {
        let Some(id) = session.next(t.now) else {
            t = utc(session.later().unwrap());
            continue;
        };
        assert_eq!(session.upcoming(t.now, 3)[0], id);
        let card = Card::read(&s, id)?.unwrap();
        assert!(card.due_at.is_none_or(|at| at <= t.now), "too soon");
        shown.push((id, t.now));
        let rating = if dice.roll() < 0.15 { 1 } else { 3 };
        let after = answer(&mut s, &decks, &models, id, rating, &t)?;
        past.push((session.answered(&after, true), session.left()));
        // The number stays right without asking the database, and with it.
        assert_eq!(session.free(t.now), agree(&s, &t)?.all);
        let fresh = Session::start(&s, &decks, &models, None, &t)?;
        assert_eq!(
            fresh.upcoming(t.now, 1).is_empty(),
            session.next(t.now).is_none()
        );
        known |= rating == 3 && after.due_at.is_some();
        t = utc(t.now + 15_000);
    }
    assert!(known && shown.len() < 100, "{}", shown.len());
    assert_eq!((session.left().all(), session.later()), (0, None));
    let new = shown
        .iter()
        .map(|x| x.0)
        .collect::<std::collections::HashSet<_>>()
        .len();
    assert_eq!(new, 10);
    // Undo from the finish screen, twice.
    for back in 1..=2 {
        let undone = s.undo()?.unwrap();
        session.back(past.pop().unwrap().0, undone.cards[0].id);
        assert_eq!(session.next(t.now), Some(shown[shown.len() - back].0));
    }
    // And all the way back to the start, in memory.
    let mut rewound = session.clone();
    while let Some((before, _)) = past.pop() {
        rewound.back(before, shown[past.len()].0);
        assert_eq!(rewound.next(shown[past.len()].1), Some(shown[past.len()].0));
        if let Some((_, left)) = past.last() {
            assert_eq!(rewound.left(), *left);
        }
    }
    assert_eq!((rewound.left().new, rewound.left().all()), (10, 10));
    // Overnight what was left becomes an ordinary repeat.
    let o = agree(&s, &at(1, 9))?;
    assert_eq!((o.all.learning, o.all.new), (0, 2));
    Ok(())
}

/// The reviews of a card may be missing: lost, or not there yet.
#[test]
fn a_card_that_comes_back_without_a_review() -> Result<()> {
    let (mut s, _, cards) = setup(3, 1)?;
    let t = at(0, 9);
    let card = Card {
        due_day: Some(t.day),
        due_at: Some(t.now - 1),
        last_at: Some(t.now - 600_000),
        reps: 1,
        ..cards[0].clone()
    };
    s.quietly(|act| act.put_card(&card))?;
    assert_eq!(agree(&s, &t)?.all.learning, 1);
    Ok(())
}

#[test]
fn later_today() -> Result<()> {
    let (mut s, _, cards) = setup(1, 1)?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let t = at(0, 8);
    let mut session = Session::start(&s, &decks, &models, None, &t)?;
    let after = answer(&mut s, &decks, &models, cards[0].id, 2, &t)?;
    session.answered(&after, true);
    let due = after.due_at.unwrap();
    assert_eq!((session.next(t.now), session.later()), (None, Some(due)));
    assert_eq!(session.next(due - 1), None);
    assert_eq!(session.next(due), Some(cards[0].id));
    Ok(())
}

/// Lets somebody whose memory follows `truth` learn for `days` days.
fn live(s: &mut Store, truth: &Model, days: i64) -> Result<()> {
    let (decks, models) = (Decks::read(s)?, Models::read(s)?);
    let mut dice = Dice(99);
    let mut real: std::collections::HashMap<i64, Memory> = Default::default();
    for day in 0..days {
        let mut t = at(day, 9);
        let mut session = Session::start(s, &decks, &models, None, &t)?;
        while session.left().all() > 0 {
            let Some(id) = session.next(t.now) else {
                t = utc(session.later().unwrap());
                continue;
            };
            let card = Card::read(s, id)?.unwrap();
            let since = card
                .last_at
                .map_or(0.0, |l| (t.now - l) as f64 / DAY as f64);
            let known = match real.get(&id) {
                Some(&m) => dice.roll() < truth.recall(m, since),
                None => dice.roll() < 0.6,
            };
            let rating = if known { 3 } else { 1 };
            let memory =
                truth.next(real.get(&id).copied(), since, 0.9)?[rating as usize - 1].memory;
            real.insert(id, memory);
            let choices = schedule::choices(&decks, models.of(Some(Lang::Zh)), &card, &t)?;
            let (after, review) = schedule::answer(&card, &choices, rating, 3000, &t)?;
            s.write(|act| act.answer(&after, &review))?;
            session.answered(&after, true);
            t = utc(t.now + 8_000);
        }
    }
    Ok(())
}

#[test]
fn fitting_and_what_follows() -> Result<()> {
    let (mut s, [top, a, _], _) = setup(700, 1)?;
    rules(
        &mut s,
        Rules {
            new: 12,
            ..Rules::default()
        },
    )?;
    let mut weights = DEFAULT_PARAMETERS.to_vec();
    // Forgets much faster than most people.
    weights[..4].iter_mut().for_each(|w| *w *= 0.06);
    let p = |weights| Params {
        lang: None,
        weights,
        fitted: 0,
        reviews: 0,
        before: 0.0,
        after: 0.0,
    };
    live(&mut s, &Model::new(Some(&p(weights)))?, 60)?;
    let now = at(60, 9);
    assert!(fit::is_time(&s, now.now)?);
    let gone: i64 = s.query_row("SELECT card FROM reviews ORDER BY id LIMIT 1", [], |r| {
        r.get(0)
    })?;
    s.quietly(|act| act.delete_cards(&[gone]))?;
    let all: u32 = s.query_row("SELECT count(*) FROM reviews", [], |r| r.get(0))?;
    let fitted = fit::fit(&s, now.now)?;
    assert_eq!(fitted.len(), 1);
    let params = fitted[0]
        .params
        .clone()
        .expect("fits better than the default");
    println!(
        "{all} reviews: error {:.4} -> {:.4}",
        params.before, params.after
    );
    assert_eq!(
        (params.lang, params.reviews, params.weights.len()),
        (Some(Lang::Zh), all, 34)
    );
    assert!(params.after < params.before - 0.002);

    let before: Vec<Card> = cards(&s)?;
    fit::save(&mut s, &fitted, now.now)?;
    assert!(!fit::is_time(&s, now.now + 6 * DAY)? && fit::is_time(&s, now.now + 7 * DAY)?);
    let mut work = fit::Recalculation::pending(&s)?.unwrap();
    assert!(work.step(&mut s)?, "more than one step");
    // The app was closed: it starts again.
    let mut work = fit::Recalculation::pending(&s)?.unwrap();
    while work.step(&mut s)? {}
    assert!(fit::Recalculation::pending(&s)?.is_none());
    let models = Models::read(&s)?;
    let after = cards(&s)?;
    let mut changed = 0;
    for (was, is) in before.iter().zip(&after) {
        assert_eq!(
            &Card {
                memory: was.memory,
                ..is.clone()
            },
            was,
            "only the memory"
        );
        changed += usize::from(was.memory != is.memory);
        if is.last_at.is_some() {
            assert_eq!(
                models
                    .of(Some(Lang::Zh))
                    .replay(&Review::of_card(&s, is.id)?)?,
                is.memory
            );
        }
    }
    assert!(changed > 600);

    // Dates follow only when asked, many of them shorter: this user forgets fast.
    let decks = Decks::read(&s)?;
    let moved = fit::reschedule(&s, &decks, &models, &now)?;
    assert_eq!(
        fit::would_move(&s, &decks, &models, &now)?,
        moved.len() as u32
    );
    let sooner = moved.iter().filter(|m| {
        after
            .iter()
            .any(|c| c.id == m.card && c.due_day > Some(m.due_day))
    });
    println!(
        "{} of {} cards move, {} to earlier days",
        moved.len(),
        after.len(),
        sooner.clone().count()
    );
    assert!(!moved.is_empty() && sooner.count() * 4 > moved.len());
    s.apply("Reschedule", &moved)?;
    assert!(fit::reschedule(&s, &decks, &models, &now)?.len() * 20 < moved.len().max(20));
    s.undo()?.unwrap();
    let due = |c: &[Card]| c.iter().map(|c| (c.id, c.due_day)).collect::<Vec<_>>();
    assert_eq!(due(&cards(&s)?), due(&after));

    // Less has to be known: later dates.
    option(&mut s, top, "retention", 0.75.into())?;
    let decks = Decks::read(&s)?;
    assert_eq!(decks.retention(a), 0.75);
    let moved = fit::reschedule(&s, &decks, &models, &now)?;
    assert_eq!(
        fit::would_move(&s, &decks, &models, &now)?,
        moved.len() as u32
    );
    let later = moved.iter().filter(|m| {
        after
            .iter()
            .any(|c| c.id == m.card && c.due_day < Some(m.due_day))
    });
    assert!(later.count() * 10 > after.len());
    Ok(())
}

fn cards(s: &Store) -> Result<Vec<Card>> {
    let ids: Vec<i64> = s
        .prepare("SELECT id FROM cards ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.into_iter()
        .map(|i| Ok(Card::read(s, i)?.unwrap()))
        .collect()
}

#[test]
fn an_average_user_keeps_sensible_parameters() -> Result<()> {
    let (mut s, ..) = setup(300, 1)?;
    live(&mut s, &Model::new(None)?, 40)?;
    let t = at(40, 9);
    // How often a new card is shown on its first day.
    let (first, most): (f64, u32) = s.query_row(
        "SELECT avg(n),max(n) FROM (SELECT count(*) n FROM reviews r
         WHERE day=(SELECT min(day) FROM reviews WHERE card=r.card) GROUP BY card)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let many: f64 = s.query_row(
        "SELECT avg(n>10) FROM (SELECT count(*) n FROM reviews r
         WHERE day=(SELECT min(day) FROM reviews WHERE card=r.card) GROUP BY card)",
        [],
        |r| r.get(0),
    )?;
    println!(
        "answers on the first day: {first:.2} on average, {most} at most, more than ten for {:.1} %",
        many * 100.0
    );
    assert!(first < 6.0, "{first}");
    // Nothing moves of what the scheduler has just set.
    let moved = fit::reschedule(&s, &Decks::read(&s)?, &Models::read(&s)?, &t)?;
    assert!(moved.is_empty(), "{moved:?}");
    for f in fit::fit(&s, t.now)? {
        if let Some(p) = f.params {
            assert!(p.after < p.before);
            let days = |m: Model| m.next(None, 0.0, 0.9).unwrap()[2].days;
            let ratio = days(Model::new(Some(&p))?) / days(Model::new(None)?);
            assert!((0.3..3.0).contains(&ratio), "{ratio}");
        }
    }
    Ok(())
}

#[test]
fn work_grows_with_retention() -> Result<()> {
    let s = sample::small()?;
    let t = utc(now_ms());
    let at = [0.7, 0.8, 0.9, 0.95, 0.97];
    let work = fit::work(&s, &Decks::read(&s)?, &Models::read(&s)?, &at, &t)?;
    println!("{work:?}");
    assert!(work.windows(2).all(|w| w[0].cards < w[1].cards));
    assert!(work[0].cards > 5.0 && work[4].cards < 500.0);
    assert!(fit::work(&s, &Decks::read(&s)?, &Models::read(&s)?, &[1.0], &t).is_err());
    // Before the first card: only the new ones to come.
    let empty = Store::in_memory()?;
    let work = fit::work(
        &empty,
        &Decks::read(&empty)?,
        &Models::read(&empty)?,
        &[0.9],
        &t,
    )?;
    assert!((15.0..60.0).contains(&work[0].cards), "{work:?}");
    Ok(())
}

#[test]
fn pace_needs_fifty_answers() -> Result<()> {
    let (empty, some) = (Store::in_memory()?, sample::small()?);
    assert_eq!(queue::pace(&empty)?, None);
    let took: Vec<u32> = some
        .prepare("SELECT took FROM reviews WHERE rating>0 ORDER BY id DESC LIMIT 500")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mean = f64::from(took.iter().sum::<u32>()) / took.len() as f64;
    assert!((2_000.0..14_000.0).contains(&mean));
    assert_eq!(queue::pace(&some)?, Some(mean.round() as u32));
    Ok(())
}

#[test]
fn repeats_have_no_limit_unless_set() -> Result<()> {
    let (mut s, [_, a, _], cards) = setup(1200, 1)?;
    let t = at(0, 9);
    let due: Vec<Card> = cards[..1000]
        .iter()
        .map(|c| Card {
            due_day: Some(t.day - 3),
            last_at: Some(t.now - 9 * DAY),
            days: 6.0,
            reps: 2,
            ..c.clone()
        })
        .collect();
    s.quietly(|act| due.iter().try_for_each(|c| act.put_card(c)))?;
    let o = agree(&s, &t)?;
    assert_eq!((o.all.repeats, o.all.new, o.behind), (1000, 10, false));
    // A limit of one deck holds for that deck.
    option(&mut s, a, "repeats", 50.into())?;
    assert_eq!(agree(&s, &t)?.all.repeats, 50);
    Ok(())
}

#[test]
fn learn_ahead_off_by_default_and_pulls_only_within_window() -> Result<()> {
    assert_eq!(Rules::default().learn_ahead, None);
    assert_eq!(Rules::default().learn_ahead_ms(), 0);
    assert_eq!(
        Rules {
            learn_ahead: Some(0),
            ..Rules::default()
        }
        .learn_ahead_ms(),
        0
    );
    assert_eq!(
        Rules {
            learn_ahead: Some(999),
            ..Rules::default()
        }
        .learn_ahead_ms(),
        60 * 60_000
    );

    let (mut s, _, cards) = setup(6, 1)?;
    let t = at(0, 9);
    let min = 60_000;
    let mem = Some(Model::new(None)?.guess(5.0)?);
    let updates = [
        // Due-now learning card
        Card {
            due_day: Some(t.day),
            due_at: Some(t.now - 30_000),
            phase: Phase::Learning(1),
            last_at: Some(t.now - 10 * min),
            days: 10.0 / 1440.0,
            memory: mem,
            reps: 1,
            ..cards[0].clone()
        },
        // Regular due repeat
        Card {
            due_day: Some(t.day - 1),
            due_at: None,
            phase: Phase::Review,
            last_at: Some(t.now - 6 * DAY),
            days: 5.0,
            memory: mem,
            reps: 3,
            ..cards[1].clone()
        },
        // Early learning inside 20-min window (5 min)
        Card {
            due_day: Some(t.day),
            due_at: Some(t.now + 5 * min),
            phase: Phase::Learning(1),
            last_at: Some(t.now - 5 * min),
            days: 10.0 / 1440.0,
            memory: mem,
            reps: 1,
            ..cards[2].clone()
        },
        // Early learning inside 20-min window (15 min)
        Card {
            due_day: Some(t.day),
            due_at: Some(t.now + 15 * min),
            phase: Phase::Relearning(0),
            last_at: Some(t.now - min),
            days: 10.0 / 1440.0,
            memory: mem,
            reps: 2,
            ..cards[3].clone()
        },
        // Learning outside 20-min window (45 min)
        Card {
            due_day: Some(t.day),
            due_at: Some(t.now + 45 * min),
            phase: Phase::Learning(1),
            last_at: Some(t.now),
            days: 45.0 / 1440.0,
            memory: mem,
            reps: 1,
            ..cards[4].clone()
        },
        // Tomorrow's card (must never be pulled by learn-ahead)
        Card {
            due_day: Some(t.day + 1),
            due_at: None,
            phase: Phase::Review,
            last_at: Some(t.now - 4 * DAY),
            days: 5.0,
            memory: mem,
            reps: 3,
            ..cards[5].clone()
        },
    ];
    s.quietly(|act| updates.iter().try_for_each(|c| act.put_card(c)))?;

    // Default (off): only due-now learning and due repeat.
    let decks = Decks::read(&s)?;
    let models = Models::read(&s)?;
    let o = agree(&s, &t)?;
    assert_eq!(
        o.all,
        Counts {
            new: 0,
            learning: 1,
            repeats: 1
        }
    );
    let session = Session::start(&s, &decks, &models, None, &t)?;
    assert_eq!(session.upcoming(t.now, 10), vec![cards[0].id, cards[1].id]);
    assert_eq!(
        crate::today::read(&s, &decks, &t)?.next,
        Some(crate::today::Next::At(t.now + 5 * min))
    );

    // Enabled (20 min): due-now learning -> main -> learn-ahead learning (earliest first).
    rules(
        &mut s,
        Rules {
            learn_ahead: Some(20),
            ..Rules::default()
        },
    )?;
    let decks = Decks::read(&s)?;
    let o = agree(&s, &t)?;
    assert_eq!(
        o.all,
        Counts {
            new: 0,
            learning: 3,
            repeats: 1
        }
    );
    let mut session = Session::start(&s, &decks, &models, None, &t)?;
    assert_eq!(session.free(t.now), o.all);
    assert_eq!(
        session.upcoming(t.now, 10),
        vec![cards[0].id, cards[1].id, cards[2].id, cards[3].id]
    );
    // Next waiting card (cards[4], due at +45m) enters the 20m window at +25m.
    assert_eq!(
        crate::today::read(&s, &decks, &t)?.next,
        Some(crate::today::Next::At(t.now + 25 * min))
    );

    // Once due-now, main, and within-window cards are cleared, Session::later matches +25m.
    for c in &cards[..4] {
        session.remove(c.id);
    }
    assert_eq!(session.next(t.now), None);
    assert_eq!(session.later(), Some(t.now + 25 * min));

    // At +25m, cards[4] becomes ready; tomorrow's cards[5] still stays out.
    let t_later = utc(t.now + 25 * min);
    assert_eq!(session.next(t_later.now), Some(cards[4].id));
    let o_later = agree(&s, &t_later)?;
    assert_eq!(o_later.all.learning, 4);
    assert_eq!(o_later.all.repeats, 1);
    Ok(())
}

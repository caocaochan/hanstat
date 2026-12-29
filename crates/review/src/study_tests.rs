//! Rounds of studying against the database, and the numbers of the start page.
use crate::day::{DAY, Today};
use crate::desk::{Desk, Places};
use crate::queue::{self, Session};
use crate::rules::{Decks, Rules};
use crate::sample::{self, Size};
use crate::store::*;
use crate::study::{Shown, Step, Study, What};
use crate::{Result, memory::Models, today};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

struct Room {
    desk: Arc<Desk>,
    _dir: tempfile::TempDir,
}

/// Cards on a disk, some of them due.
fn room(cards: u32) -> Result<Room> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 0))?;
    let size = Size {
        cards,
        reviews: cards * 10,
        media: 0,
    };
    desk.write(move |s| sample::fill(s, size, None, now_ms()))?;
    Ok(Room { desk, _dir: dir })
}

struct Round {
    study: Arc<Study>,
    news: Receiver<()>,
}

impl Round {
    fn of(room: &Room, what: What) -> Self {
        let (tx, news) = channel();
        let study = Study::start(&room.desk, what, move || {
            let _ = tx.send(());
        });
        Self { study, news }
    }
    /// The card on the screen, once it is there.
    fn card(&self) -> Option<Arc<Shown>> {
        loop {
            match self.study.view().step {
                Step::Card(shown) => return Some(shown),
                Step::Done { .. } => return None,
                Step::Failed(e) => panic!("{e}"),
                Step::Loading => {}
            }
            self.news.recv_timeout(Duration::from_secs(20)).unwrap();
        }
    }
}

fn fresh(db: &rusqlite::Connection, desk: &Desk) -> Result<(Session, Today)> {
    let decks = Decks::read(db)?;
    let today = desk.today(&decks.rules);
    let session = Session::start(db, &decks, &Models::read(db)?, None, &today)?;
    Ok((session, today))
}

/// The rows, without the time of the last change.
fn state(room: &Room) -> Result<(Vec<Card>, Vec<Review>)> {
    room.desk.read(|db| {
        let ids = |sql: &str| -> Result<Vec<i64>> {
            let mut q = db.prepare(sql)?;
            let ids = q.query_map([], |r| r.get(0))?;
            Ok(ids.collect::<rusqlite::Result<_>>()?)
        };
        let mut cards = vec![];
        for id in ids("SELECT id FROM cards ORDER BY id")? {
            cards.extend(Card::read(db, id)?.map(|c| Card { changed: 0, ..c }));
        }
        let mut reviews = vec![];
        for id in ids("SELECT DISTINCT card FROM reviews ORDER BY card")? {
            reviews.extend(Review::of_card(db, id)?);
        }
        Ok((cards, reviews))
    })
}

#[test]
fn a_round_is_what_the_database_says() -> Result<()> {
    let room = room(400)?;
    let start = state(&room)?;
    let round = Round::of(&room, What::All);
    let all = round.card().map(|_| round.study.view().left.all()).unwrap();
    assert!(all > 40, "{all}");
    let desk = room.desk.clone();
    let mut answers = 0;
    let mut turns = vec![];
    for n in 0..30 {
        let shown = round.card().unwrap();
        assert!(turns.last().is_none_or(|t| *t < shown.turn));
        turns.push(shown.turn);
        round.study.answer(if n % 7 == 3 { 1 } else { 3 });
        answers += 1;
        if n % 10 == 9 {
            // What is kept in memory is what the disk has.
            let desk2 = desk.clone();
            let (session, _) = room.desk.read(move |db| fresh(db, &desk2))?;
            assert_eq!(round.study.view().left, session.free(now_ms()));
            assert_eq!(round.card().map(|s| s.card.id), session.next(now_ms()));
        }
    }
    let shown = round.card().unwrap();
    let choices = shown.choices.unwrap();
    round.study.answer(3);
    let id = shown.card.id;
    let saved = room.desk.read(move |db| Card::read(db, id))?.unwrap();
    assert_eq!(saved.due_day, Some(choices[2].due_day));
    assert_eq!(saved.memory, Some(choices[2].memory));
    let view = round.study.view();
    assert_eq!(
        (view.tally.answers, view.undo),
        (answers + 1, Some("Answer"))
    );
    assert!(view.part > 0.0 && view.part < 1.0 && view.left_ms.is_some());

    // The other things in the menu, and all of it back.
    round.card();
    round.study.pause();
    round.card();
    round.study.pause_until_tomorrow();
    let kept = round.card().unwrap();
    round.study.flag(3);
    round.study.tag(vec!["hard".into(), "book".into()]);
    let now = round.card().unwrap();
    assert_eq!((now.turn, now.card.flag), (kept.turn, 3));
    assert_eq!(now.tags, ["hard", "book"]);
    let id = now.card.id;
    let tags = room.desk.read(move |db| {
        let card = Card::read(db, id)?.unwrap();
        Ok((card.flag, Note::read(db, card.note)?.unwrap().tags))
    })?;
    assert_eq!(tags, (3, vec!["hard".to_owned(), "book".into()]));
    round.study.delete();
    assert!(room.desk.read(move |db| Card::read(db, id))?.is_none());
    assert_eq!(round.study.undo(), Some("Delete card"));
    assert_eq!(round.card().unwrap().card.id, id);
    let mut labels = vec![];
    while let Some(label) = round.study.undo() {
        labels.push(label);
    }
    assert_eq!(labels.len(), 4 + answers as usize + 1);
    assert_eq!(round.study.view().left.all(), all);
    assert_eq!(round.study.view().tally.answers, 0);
    assert_eq!(state(&room)?, start);
    Ok(())
}

#[test]
fn practice_changes_no_dates() -> Result<()> {
    let room = room(60)?;
    let (cards, reviews) = state(&room)?;
    let ids: Vec<i64> = cards.iter().take(3).map(|c| c.id).collect();
    let round = Round::of(&room, What::Practice(ids.clone()));
    let mut seen = vec![];
    while let Some(shown) = round.card() {
        assert!(shown.choices.is_none());
        seen.push(shown.card.id);
        round.study.answer(if seen.len() == 1 { 1 } else { 3 });
    }
    assert_eq!(seen, [ids[0], ids[1], ids[2], ids[0]]);
    let tally = round.study.view().tally;
    assert_eq!((tally.answers, tally.cards, tally.remembered), (4, 3, 2));
    let after = state(&room)?;
    assert_eq!(after.0, cards);
    assert_eq!(after.1.len(), reviews.len() + 4);
    // Back from the finish screen.
    assert_eq!(round.study.undo(), Some("Answer"));
    assert_eq!(round.card().unwrap().card.id, ids[0]);
    Ok(())
}

#[test]
fn a_full_disk_loses_nothing() -> Result<()> {
    let room = room(200)?;
    let round = Round::of(&room, What::All);
    let first = round.card().unwrap().card.id;
    let before = state(&room)?.1.len();
    room.desk
        .write(|s| Ok(s.execute_batch("PRAGMA query_only=ON")?))?;
    round.study.answer(3);
    round.card().unwrap();
    round.study.answer(3);
    // It goes on, and says so.
    assert!(round.card().is_some());
    room.desk.flush();
    assert!(round.study.view().problem.is_some());
    assert_eq!(state(&room)?.1.len(), before);
    room.desk
        .write(|s| Ok(s.execute_batch("PRAGMA query_only=OFF")?))?;
    round.study.save();
    room.desk.flush();
    assert_eq!(round.study.view().problem, None);
    assert_eq!(state(&room)?.1.len(), before + 2);
    let card = room.desk.read(move |db| Card::read(db, first))?.unwrap();
    assert!(card.last_at.unwrap() > now_ms() - 60_000);
    Ok(())
}

#[test]
fn undo_leaves_other_work_alone() -> Result<()> {
    let room = room(200)?;
    let round = Round::of(&room, What::All);
    let shown = round.card().unwrap();
    round.study.answer(3);
    // Meanwhile the user adds a deck elsewhere.
    room.desk.write(|s| {
        s.act("Add deck", |act| act.add_deck("New", None, None))
            .map(|_| ())
    })?;
    round.study.undo();
    let id = shown.card.id;
    let (card, reviews, decks) = room.desk.read(move |db| {
        Ok((
            Card::read(db, id)?,
            Review::of_card(db, id)?,
            Deck::all(db)?,
        ))
    })?;
    let card = card.unwrap();
    assert_eq!(
        (card.due_day, card.reps),
        (shown.card.due_day, shown.card.reps)
    );
    assert_eq!(reviews.len(), shown.card.reps as usize);
    assert!(decks.iter().any(|d| d.name == "New"));
    Ok(())
}

#[test]
fn past_the_start_of_the_day() -> Result<()> {
    let room = room(200)?;
    let round = Round::of(&room, What::All);
    let shown = round.card().unwrap();
    let tomorrow = now_ms() + DAY;
    round.study.answer_at(3, tomorrow);
    let id = shown.card.id;
    let (log, today) = {
        let desk = room.desk.clone();
        room.desk
            .read(move |db| Ok((Review::of_card(db, id)?, desk.today(&Rules::read(db)?))))?
    };
    let last = log.last().unwrap();
    assert_eq!((last.day, last.took_ms), (today.day + 1, 60_000));
    assert!(last.due_day.unwrap() > today.day);
    Ok(())
}

/// A build at night failed: the sample's day began at midnight.
#[test]
fn the_sample_is_the_same_at_any_hour() -> Result<()> {
    let size = Size {
        cards: 60,
        reviews: 600,
        media: 0,
    };
    let mut last = std::collections::BTreeSet::new();
    for hour in 0..24 {
        let now = 20_000 * DAY + hour * DAY / 24;
        let mut store = Store::in_memory()?;
        sample::fill(&mut store, size, None, now)?;
        let day: i32 = store.query_row("SELECT max(day) FROM reviews", [], |r| r.get(0))?;
        last.insert(Today::new(now, Rules::default().day_starts, |_| 0).day - day);
    }
    assert_eq!(last.len(), 1, "{last:?}");
    Ok(())
}

#[test]
fn the_start_page_adds_up() -> Result<()> {
    let room = room(600)?;
    let desk = room.desk.clone();
    let read = move || {
        let d = desk.clone();
        desk.read(move |db| {
            let decks = Decks::read(db)?;
            let t = d.today(&decks.rules);
            Ok((
                today::read(db, &decks, &t)?,
                queue::overview(db, &decks, &t)?,
                t,
            ))
        })
    };
    let (s, o, t) = read()?;
    assert_eq!((s.counts, s.cards), (o.all, 600));
    assert_eq!(s.calendar.len(), 7 * (64 + 1 + 14));
    assert_eq!(crate::day::weekday(s.calendar[0].day), 0);
    assert!(
        s.calendar
            .iter()
            .all(|q| q.level <= 4 && (q.level == 0) == (q.count == 0))
    );
    assert!(s.calendar.iter().any(|q| q.day > t.day && q.count > 0));
    assert!(s.remembered.is_some_and(|r| r > 0.7 && r < 1.0));
    // Four decks inside each language, in the order they were made.
    assert_eq!(s.decks.len() % 5, 0);
    assert!(s.decks[0].inside && s.decks[0].depth == 0 && s.decks[1].depth == 1);
    let parts: u32 = s.decks[1..5].iter().map(|d| d.cards).sum();
    assert_eq!(parts, s.decks[0].cards);
    let d = &s.decks[0];
    assert!(d.mature + d.young + d.learning < d.cards && d.mature > 0);
    assert_eq!((s.done, s.streak), (0, 0));

    // One answer begins a streak; ten more new cards are ten more.
    let round = Round::of(&room, What::All);
    round.card().unwrap();
    round.study.answer(3);
    room.desk
        .write(move |s| s.act("More new cards", |act| today::more_new(act, t.day, 10)))?;
    let (after, _, _) = read()?;
    assert_eq!((after.done, after.streak), (1, 1));
    assert!(after.counts.new > s.counts.new);
    let forgotten = {
        round.card().unwrap();
        round.study.answer(1);
        let day = room.desk.read(move |db| today::day(db, t.day, &t))?;
        assert_eq!((day.count, day.cards.len()), (2, 2));
        assert!(
            day.cards
                .iter()
                .all(|c| !c.word.is_empty() && !c.word.contains("{{"))
        );
        day.forgotten
    };
    assert_eq!(forgotten.len(), 1);
    let ahead = Round::of(&room, What::Ahead);
    assert!(ahead.card().is_some());
    Ok(())
}

#[test]
fn counted_days_stay_right() -> Result<()> {
    let room = room(300)?;
    let calendar = || {
        let desk = room.desk.clone();
        room.desk.read(move |db| {
            let decks = Decks::read(db)?;
            let t = desk.today(&decks.rules);
            Ok((today::read(db, &decks, &t)?.calendar, t))
        })
    };
    let (before, t) = calendar()?;
    let keep = move |s: &mut Store| s.write(|act| today::keep_count(act, &t));
    room.desk.write(keep)?;
    assert_eq!(calendar()?.0, before);
    // An answer from an earlier day, as a sync brings it, and undone again.
    let old = before.iter().position(|q| q.count > 0).unwrap();
    let day = before[old].day;
    let add = move |s: &mut Store| {
        let card = s.query_row("SELECT id FROM cards LIMIT 1", [], |r| r.get(0))?;
        s.act("Good", |act| {
            act.put_review(&Review {
                id: id_at(now_ms()),
                card,
                day,
                how: How::Review,
                rating: 3,
                took_ms: 1,
                days_before: 1.0,
                days_after: 2.0,
                due_day: None,
            })
        })
    };
    room.desk.write(add)?;
    assert_eq!(calendar()?.0[old].count, before[old].count + 1);
    room.desk.write(keep)?;
    assert_eq!(calendar()?.0[old].count, before[old].count + 1);
    room.desk.write(|s| s.undo())?;
    assert_eq!(calendar()?.0, before);
    Ok(())
}

#[test]
fn changing_day_starts_rebuckets_reviews_and_restores_streak() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 0))?;
    // Seed a card and three reviews around today:
    //   day-2 at 12:00 UTC, day at 05:00 UTC (missed day-1 under 04:00!), day at 12:00 UTC.
    let today_day = desk.today(&Rules::default()).day;
    let at_utc = |d: i32, hour: i64| i64::from(d) * crate::day::DAY + hour * 3_600_000;
    let t0 = at_utc(today_day - 2, 12);
    let t1 = at_utc(today_day, 5);
    let t2 = at_utc(today_day, 12);
    desk.write(move |s| {
        s.quietly(|act| {
            let deck = act.add_deck("中文", None, None)?;
            let kind = crate::own::Own::Word.ready(act)?;
            let note = Note::new(kind.id, None, vec!["学".into(), "".into(), "study".into()]);
            let note_id = note.id;
            act.put_note(note)?;
            let card = Card::new(note_id, 0, deck.id);
            act.put_card(&card)?;
            for (ms, day) in [
                (t0, today_day - 2),
                (t1, today_day), // Stamped with default 04:00 rollover
                (t2, today_day),
            ] {
                act.put_review(&Review {
                    id: id_at(ms),
                    card: card.id,
                    day,
                    how: How::Review,
                    rating: 3,
                    took_ms: 1000,
                    days_before: 1.0,
                    days_after: 2.0,
                    due_day: None,
                })?;
            }
            let today = crate::day::Today::new(t2, 240, |_| 0);
            today::keep_count(act, &today)
        })
    })?;

    // Under 04:00 rollover, day-1 is empty and streak is broken at 1.
    let (before, _) = desk.start_page()?;
    assert_eq!(before.streak, 1);
    assert_eq!(
        before
            .calendar
            .iter()
            .find(|q| q.day == today_day - 1)
            .unwrap()
            .count,
        0
    );

    // Changing day_starts to 06:00 re-buckets the 05:00 review onto day-1 and restores the 3-day streak.
    desk.set_rules(Rules {
        day_starts: 360,
        ..Rules::default()
    })?;
    let (after, _) = desk.start_page()?;
    assert_eq!(after.streak, 3);
    assert_eq!(
        after
            .calendar
            .iter()
            .find(|q| q.day == today_day - 1)
            .unwrap()
            .count,
        1
    );

    // Syncing a day_starts change from another device marks rebucket; start_page applies it.
    desk.write(|s| {
        s.quietly(|act| {
            let mut r = Rules::read(act)?;
            r.day_starts = 240;
            r.save(act)?;
            today::mark_rebucket(act)
        })
    })?;
    let (reverted, _) = desk.start_page()?;
    assert_eq!(reverted.streak, 1);
    assert_eq!(
        reverted
            .calendar
            .iter()
            .find(|q| q.day == today_day - 1)
            .unwrap()
            .count,
        0
    );
    Ok(())
}

#[test]
fn times_for_people() {
    use crate::schedule::span;
    let said = [0.0069, 0.2, 1.0, 12.0, 45.0, 60.8, 365.0, 500.0].map(span);
    let right = [
        "10 min",
        "5 hours",
        "1 day",
        "12 days",
        "1.5 months",
        "2 months",
        "1 year",
        "1.4 years",
    ];
    assert_eq!(said, right);
}

#[test]
fn a_card_tells_its_story() -> Result<()> {
    let room = room(300)?;
    let card = room.desk.read(|db| {
        let sql = "SELECT id FROM cards WHERE reps>4 AND lapses>0 LIMIT 1";
        Ok(db.query_row(sql, [], |r| r.get::<_, i64>(0))?)
    })?;
    let about = room
        .desk
        .read(move |db| crate::about::read(db, card, now_ms()))?
        .unwrap();
    assert!(about.reviews > 4 && about.forgotten > 0);
    assert!(about.history.len() >= about.reviews as usize);
    assert!(about.history.windows(2).all(|w| w[0].at >= w[1].at));
    let (first, last) = (about.curve[0], about.curve[about.curve.len() - 1]);
    assert_eq!(first, (0.0, 1.0));
    assert!((last.0 - 1.0).abs() < 1e-3 && last.1 <= 1.0);
    assert!((f64::from(last.1) - about.now.unwrap()).abs() < 0.05);
    Ok(())
}

#[test]
fn a_card_that_wont_stick_is_pointed_out_once() -> Result<()> {
    let room = room(200)?;
    let round = Round::of(&room, What::All);
    let id = round.card().unwrap().card.id;
    drop(round);
    // It was forgotten seven times, and is the first to come.
    room.desk.write(move |s| {
        s.quietly(|act| {
            act.execute(
                "UPDATE cards SET lapses=0, paused=(id<>?1 AND due_day IS NULL)",
                [id],
            )?;
            act.execute("UPDATE cards SET lapses=7,due_at=NULL WHERE id=?1", [id])?;
            Ok(())
        })
    })?;
    let start = state(&room)?;
    let round = Round::of(&room, What::All);
    assert_eq!(round.card().unwrap().card.id, id);
    assert_eq!(round.study.view().leech, None);
    round.study.answer(1);
    let leech = round.study.view().leech.unwrap();
    assert_eq!((leech.card, leech.forgotten), (id, 8));
    assert!(!leech.word.is_empty());
    // Undo takes the hint back too, and it comes again with the answer.
    round.study.undo();
    assert_eq!(round.study.view().leech, None);
    round.card();
    round.study.answer(1);
    let shown = round.card().unwrap();
    assert_ne!(shown.card.id, id);
    let left = round.study.view().left;
    round.study.pause_leech();
    assert_eq!(round.study.view().leech, None);
    // The card on the screen stays.
    assert_eq!(round.card().unwrap().turn, shown.turn);
    let saved = room.desk.read(move |db| Card::read(db, id))?.unwrap();
    assert!(saved.paused && saved.lapses == 8);
    assert_eq!(round.study.undo(), Some("Pause card"));
    assert_eq!(round.card().unwrap().turn, shown.turn);
    assert_eq!(round.study.view().left, left);
    assert_eq!(round.study.undo(), Some("Answer"));
    assert_eq!(round.card().unwrap().card.id, id);
    drop(round);
    assert_eq!(state(&room)?, start);
    Ok(())
}

#[test]
fn learn_ahead_finishes_learning_card_without_waiting() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 0))?;
    let card_id = desk.write(|s| {
        s.quietly(|act| {
            act.put_kind(&Kind {
                id: 1,
                name: "K".into(),
                cloze: false,
                fields: vec!["Word".into()],
                roles: vec![Role::Word],
                templates: vec![],
                css: String::new(),
                look: Default::default(),
                original: serde_json::Value::Null,
                changed: 0,
            })?;
            let deck = act.add_deck("D", None, Some(hanstat_reading_core::lang::Lang::Zh))?;
            let note = Note::new(
                1,
                Some(hanstat_reading_core::lang::Lang::Zh),
                vec!["水".into()],
            );
            act.put_note(note.clone())?;
            let card = Card::new(note.id, 0, deck.id);
            act.put_card(&card)?;
            Rules {
                learn_ahead: Some(20),
                ..Rules::default()
            }
            .save(act)?;
            Ok(card.id)
        })
    })?;
    let room = Room { desk, _dir: dir };
    let round = Round::of(&room, What::All);
    let first = round.card().unwrap();
    assert_eq!(first.card.id, card_id);

    // Again on a new card schedules the 1-min step; learn-ahead (20 min) returns it immediately.
    round.study.answer(1);
    let second = round.card().expect("1-min learning card pulled early");
    assert_eq!(second.card.id, card_id);
    assert!(second.card.due_at.is_some());

    // Good advances to the 10-min step (still within 20-min learn-ahead) or graduates.
    let mut answers = 1usize;
    while let Some(shown) = round.card() {
        assert_eq!(shown.card.id, card_id);
        round.study.answer(3);
        answers += 1;
        assert!(answers <= 4, "learning card should graduate promptly");
    }
    assert!(answers >= 2);
    let Step::Done { later } = round.study.view().step else {
        panic!("expected Step::Done");
    };
    assert_eq!(later, None);

    // Undo from Done brings the card back cleanly.
    assert_eq!(round.study.undo(), Some("Answer"));
    assert_eq!(round.card().unwrap().card.id, card_id);
    round.study.answer(3);
    assert!(round.card().is_none());
    drop(round);

    // Real wall-clock timestamps are stored in the review log (never fabricated).
    let reviews = room.desk.read(move |db| Review::of_card(db, card_id))?;
    assert_eq!(reviews.len(), answers);
    let delta_ms = made_at(reviews[1].id) - made_at(reviews[0].id);
    assert!((0..60_000).contains(&delta_ms), "{delta_ms}");
    Ok(())
}

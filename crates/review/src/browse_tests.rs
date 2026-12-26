//! The list of cards, statistics, choosing cards and catching up.
use crate::browse::{self, Change, Filter, LEECH, Sort, State};
use crate::catchup::{self, Way};
use crate::choose;
use crate::day::{DAY, Today};
use crate::rules::{Decks, Rules};
use crate::sample::{self, Size};
use crate::statistics::{self, Scope};
use crate::store::*;
use crate::{Result, today};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use std::collections::HashSet;

fn utc(now: i64) -> Today {
    Today::new(now, 240, |_| 0)
}

fn filled(cards: u32) -> Result<(Store, Today)> {
    let mut s = Store::in_memory()?;
    let now = now_ms();
    let size = Size {
        cards,
        reviews: cards * 20,
        media: 0,
    };
    sample::fill(&mut s, size, None, now)?;
    Ok((s, utc(now)))
}

fn one<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> Result<T> {
    Ok(db.query_row(sql, [], |r| r.get(0))?)
}

fn text(typed: &str) -> Filter {
    Filter {
        text: typed.into(),
        ..Filter::default()
    }
}

#[test]
fn finds_by_text_deck_state_tag_and_language() -> Result<()> {
    let (mut s, t) = filled(1200)?;
    let all = browse::find(&s, &Filter::default(), &t)?;
    assert_eq!((all.cards.len(), all.all_decks), (1200, 1200));
    assert!(all.cards.is_sorted_by(|a, b| a > b), "newest first");
    // Every card is in one state, leeches also among the leeches.
    let states: u32 = all.states.iter().sum::<u32>() - all.states[State::Leech as usize];
    assert_eq!(states, 1200);
    for state in State::ALL {
        let f = Filter {
            state: Some(state),
            ..Filter::default()
        };
        let found = browse::find(&s, &f, &t)?;
        assert_eq!(found.cards.len() as u32, all.states[state as usize]);
        // The other states keep their numbers.
        assert_eq!(found.states, all.states);
        for row in browse::rows(&s, &found.cards[..found.cards.len().min(5)], &t)? {
            assert!(row.state == state || state == State::Leech, "{row:?}");
        }
    }
    let decks = Decks::read(&s)?;
    let top = decks.iter().find(|d| d.name == "Chinese").unwrap().id;
    assert_eq!(all.decks[&top], 400);
    let zh = Filter {
        deck: Some(top),
        ..text("忘掉")
    };
    let found = browse::find(&s, &zh, &t)?;
    assert!(!found.cards.is_empty() && found.decks[&top] == found.cards.len() as u32);
    for row in browse::rows(&s, &found.cards, &t)? {
        assert_eq!(row.brief.lang, Some(Lang::Zh));
    }
    // By language it is the same as by deck here.
    let lang = Filter {
        lang: Some(Lang::Zh),
        ..Filter::default()
    };
    assert_eq!(browse::find(&s, &lang, &t)?.cards.len(), 400);
    let tag = |tag: &str| Filter {
        tag: Some(tag.into()),
        ..Filter::default()
    };
    let chapters = browse::find(&s, &tag("chapter"), &t)?.cards.len();
    let first = browse::find(&s, &tag("chapter::1"), &t)?.cards.len();
    assert!(chapters == 1200 && first > 0 && first < 100, "{first}");
    assert!(browse::find(&s, &tag("chap"), &t)?.cards.is_empty());
    assert!(
        browse::find(&s, &text("nothing like this"), &t)?
            .cards
            .is_empty()
    );

    let offered = browse::offered(&s)?;
    assert_eq!(offered.langs, [Lang::Zh, Lang::Ko, Lang::Ja]);
    assert!(offered.tags.len() == 41 && offered.kinds.len() == 2 && offered.books.is_empty());

    // From a book, by its title.
    let card = all.cards[7];
    s.act("x", |act| {
        let card = Card::read(act, card)?.unwrap();
        let mut note = Note::read(act, card.note)?.unwrap();
        note.source = Some(Source {
            book: "b1".into(),
            chapter: 3,
            offset: 9,
            sentence: String::new(),
        });
        act.put_note(note)
    })?;
    let book = Filter {
        titles: vec!["b1".into()],
        ..text("no such word")
    };
    assert_eq!(browse::find(&s, &book, &t)?.cards, [card]);
    assert_eq!(browse::offered(&s)?.books, [("b1".to_owned(), 1)]);
    assert_eq!(choose::of_book(&s, "b1")?, [card]);
    Ok(())
}

#[test]
fn sorts() -> Result<()> {
    let (s, t) = filled(600)?;
    let cards = |sort| -> Result<Vec<Card>> {
        let f = Filter {
            sort,
            ..Filter::default()
        };
        let ids = browse::find(&s, &f, &t)?.cards;
        assert_eq!(ids.len(), 600);
        ids.iter()
            .map(|&c| Ok(Card::read(&s, c)?.unwrap()))
            .collect()
    };
    assert!(cards(Sort::Oldest)?.is_sorted_by_key(|c| c.id));
    let next = cards(Sort::Next)?;
    assert!(next.is_sorted_by_key(|c| c.due_day.unwrap_or(i32::MAX)));
    assert!(cards(Sort::Forgotten)?.is_sorted_by_key(|c| std::cmp::Reverse(c.lapses)));
    let ids: Vec<i64> = cards(Sort::Word)?.iter().map(|c| c.id).collect();
    let words = browse::rows(&s, &ids, &t)?;
    assert!(words.is_sorted_by_key(|r| r.brief.word.to_lowercase()));
    let models = crate::memory::Models::read(&s)?;
    let langs = browse::langs(&s)?;
    let chance = |c: &Card| {
        let since = crate::memory::elapsed(c.last_at.unwrap_or(0), t.now);
        let model = models.of(langs.get(&c.note).copied());
        c.memory.map_or(2.0, |m| model.recall(m, since))
    };
    assert!(cards(Sort::Weakest)?.is_sorted_by(|a, b| chance(a) <= chance(b)));
    Ok(())
}

#[test]
fn changes_several_and_takes_it_back() -> Result<()> {
    let (mut s, t) = filled(300)?;
    let f = Filter {
        state: Some(State::Mature),
        ..Filter::default()
    };
    let cards = browse::find(&s, &f, &t)?.cards;
    assert!(cards.len() > 10);
    let state = |s: &Store| -> Result<Vec<(Card, Vec<String>)>> {
        cards
            .iter()
            .filter_map(|&c| Card::read(s, c).transpose())
            .map(|c| {
                let c = c?;
                let tags = Note::read(s, c.note)?.unwrap().tags;
                Ok((Card { changed: 0, ..c }, tags))
            })
            .collect()
    };
    let before = state(&s)?;
    let reviews: u32 = one(&s, "SELECT count(*) FROM reviews")?;
    let deck = Decks::read(&s)?.iter().next().unwrap().id;
    let change = |s: &mut Store, change: Change| -> Result<Vec<(Card, Vec<String>)>> {
        s.act("x", |act| change.make(act, &cards, &t))?;
        let after = state(s)?;
        assert!(s.undo()?.is_some());
        assert_eq!(state(s)?, before, "{change:?}");
        Ok(after)
    };
    let moved = change(&mut s, Change::Move(deck))?;
    assert!(moved.iter().all(|c| c.0.deck == deck));
    let tagged = change(&mut s, Change::AddTags("hard  made-up".into()))?;
    assert!(
        tagged
            .iter()
            .all(|c| c.1.len() == 3 && c.1.contains(&"hard".into()))
    );
    let less = change(&mut s, Change::RemoveTag("made-up".into()))?;
    assert!(less.iter().all(|c| c.1.len() == 1));
    let paused = change(&mut s, Change::Pause(true))?;
    assert!(paused.iter().all(|c| State::of(&c.0) == State::Paused));
    let new = change(&mut s, Change::StartOver)?;
    assert!(new.iter().all(|c| State::of(&c.0) == State::New));
    assert_eq!(one::<u32>(&s, "SELECT count(*) FROM reviews")?, reviews);
    assert!(change(&mut s, Change::Delete)?.is_empty());
    // The small table followed every step.
    let heads = "SELECT count(*) FROM heads h JOIN notes n ON n.id=h.note AND n.tags=h.tags";
    let notes: u32 = one(&s, "SELECT count(*) FROM notes")?;
    assert_eq!(one::<u32>(&s, heads)?, notes);
    assert_eq!(one::<u32>(&s, "SELECT count(*) FROM heads")?, notes);
    // Started over, the answers before don't count for its memory.
    s.act("x", |act| Change::StartOver.make(act, &cards[..1], &t))?;
    let log = Review::of_card(&s, cards[0])?;
    assert_eq!(log.last().map(|r| r.how), Some(How::Reset));
    let models = crate::memory::Models::read(&s)?;
    assert_eq!(models.of(None).replay(&log)?, None);
    Ok(())
}

#[test]
fn an_older_file_gets_the_small_table() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("review.db");
    {
        let mut s = Store::open(&path)?;
        let size = Size {
            cards: 50,
            reviews: 100,
            media: 0,
        };
        sample::fill(&mut s, size, None, now_ms())?;
    }
    let old = Connection::open(&path)?;
    old.execute_batch(
        "DROP TABLE heads; ALTER TABLE cards DROP COLUMN phase; PRAGMA user_version=1;",
    )?;
    drop(old);
    let s = Store::open(&path)?;
    let sql = "SELECT count(*) FROM heads WHERE word<>''";
    assert_eq!(
        one::<u32>(&s, sql)?,
        one::<u32>(&s, "SELECT count(*) FROM notes")?
    );
    Ok(())
}

#[test]
fn statistics_are_what_the_log_says() -> Result<()> {
    let (mut s, t) = filled(1200)?;
    let all = statistics::read(&s, Scope::default(), &t, &|_| 0)?;
    let count = |s: &Store, what: &str| one::<u32>(s, &format!("SELECT count(*) FROM {what}"));
    let day = t.day;
    for (n, days) in [1, 7, 30, 365].into_iter().enumerate() {
        let of = |more: &str| {
            let sql = format!(
                "reviews WHERE how=1 AND rating>0 AND day>{}{more}",
                day - days
            );
            count(&s, &sql)
        };
        assert_eq!(all.retention[2][n].all, of("")?);
        assert_eq!(all.retention[2][n].known, of(" AND rating>1")?);
        assert_eq!(all.retention[1][n].all, of(" AND days_before>=21")?);
        let both = all.retention[0][n].all + all.retention[1][n].all;
        assert_eq!(both, all.retention[2][n].all);
    }
    let year = format!("reviews WHERE how<4 AND rating>0 AND day>{}", day - 365);
    assert_eq!(
        all.hours.iter().map(|h| h.all).sum::<u32>(),
        count(&s, &year)?
    );
    let due = format!("cards WHERE due_day<={day}");
    assert_eq!(all.coming[0], count(&s, &due)?);
    assert_eq!(all.calendar.len(), 7 * (64 + 15));
    // The same squares as on the start page.
    let decks = Decks::read(&s)?;
    assert_eq!(today::read(&s, &decks, &t)?.calendar, all.calendar);
    assert_eq!(all.remembered.part(), today::remembered(&s, day - 29, day)?);

    // The parts make up the whole, deleted cards too.
    let langs = [Lang::Zh, Lang::Ja, Lang::Ko];
    let sum = |s: &Store, f: fn(&statistics::Statistics) -> u32| -> Result<u32> {
        let mut out = 0;
        for lang in langs {
            let scope = Scope {
                lang: Some(lang),
                deck: None,
            };
            out += f(&statistics::read(s, scope, &t, &|_| 0)?);
        }
        Ok(out)
    };
    let cards: u32 = all.states.iter().sum();
    assert_eq!(sum(&s, |x| x.states.iter().sum())?, cards);
    let gone = "reviews WHERE card NOT IN (SELECT id FROM cards)";
    assert!(count(&s, gone)? > 0);
    let known: i64 = one(
        &s,
        "SELECT max(card) FROM reviews WHERE card IN (SELECT id FROM cards)",
    )?;
    let year = |s: &Store| -> Result<u32> {
        Ok(statistics::read(s, Scope::default(), &t, &|_| 0)?.retention[2][3].all)
    };
    let before = (year(&s)?, sum(&s, |x| x.retention[2][3].all)?);
    s.act("Delete card", |act| act.delete_cards(&[known]))?;
    let after = (year(&s)?, sum(&s, |x| x.retention[2][3].all)?);
    assert_eq!(before, after, "answers of a deleted card still count");

    let zh = Scope {
        lang: Some(Lang::Zh),
        deck: None,
    };
    let zh = statistics::read(&s, zh, &t, &|_| 0)?.characters.unwrap();
    assert_eq!((zh.all.chars().count(), zh.how.len()), (3000, 3000));
    assert!(zh.begun() > 20 && zh.counts.iter().sum::<u32>() == 3000);
    let at = zh.all.chars().position(|c| c == '忘').unwrap();
    assert!(zh.how[at] > 0);
    let ko = Scope {
        lang: Some(Lang::Ko),
        deck: None,
    };
    assert_eq!(statistics::read(&s, ko, &t, &|_| 0)?.characters, None);
    Ok(())
}

#[test]
fn a_prediction_that_is_right_is_shown_as_right() -> Result<()> {
    // Someone who remembers exactly as FSRS-7 thinks.
    let mut s = Store::in_memory()?;
    let t = utc(now_ms());
    let model = crate::memory::Model::new(None)?;
    let mut seed = 7u64;
    let mut roll = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    s.quietly(|act| {
        let deck = act.add_deck("D", None, None)?.id;
        act.put_kind(&crate::own::Own::Word.kind())?;
        for n in 0..400 {
            let kind = crate::own::Own::Word.id();
            let note = Note::new(kind, None, vec![format!("w{n}")]);
            act.put_note(note.clone())?;
            let mut card = Card::new(note.id, 0, deck);
            let (mut at, mut memory, mut before) = (t.now - 300 * DAY + n * 1000, None, 0.0);
            while at < t.now {
                let known = memory.is_none_or(|m| roll() < model.recall(m, before));
                let next = model.next(memory, before, 0.85)?[if known { 2 } else { 0 }];
                let days = next.days.max(1.0);
                act.put_review(&Review {
                    id: id_at(at),
                    card: card.id,
                    day: (at / DAY) as i32,
                    how: if card.reps == 0 {
                        How::Learn
                    } else {
                        How::Review
                    },
                    rating: if known { 3 } else { 1 },
                    took_ms: 5000,
                    days_before: before,
                    days_after: days,
                    due_day: None,
                })?;
                card.reps += 1;
                (memory, before) = (Some(next.memory), days);
                at += (days * DAY as f64) as i64;
            }
            act.put_card(&card)?;
        }
        Ok(())
    })?;
    let p = statistics::prediction(&s, Scope::default())?;
    assert!(p.answers > 2000 && p.off < 3.0, "{p:?}");
    Ok(())
}

#[test]
fn chooses() -> Result<()> {
    let (s, t) = filled(1200)?;
    let c = choose::choices(&s, &t)?;
    let sql = format!(
        "SELECT count(DISTINCT card) FROM reviews WHERE rating=1 AND day>{} AND card IN (SELECT id FROM cards)",
        t.day - 7
    );
    assert_eq!(c.forgotten.len() as u32, one::<u32>(&s, &sql)?);
    let distinct: HashSet<_> = c.forgotten.iter().collect();
    assert_eq!(distinct.len(), c.forgotten.len());
    assert!(!c.ahead.is_empty() && c.books.is_empty());
    assert_eq!(c.new_left, 120 - 10);
    assert!(c.minutes(17).is_some_and(|m| m >= 1));
    Ok(())
}

/// Everything stopped `days` ago.
fn after_a_break(days: i64) -> Result<(Store, Today)> {
    let (s, t) = filled(3000)?;
    let t = Today::new(t.now + days * DAY, 240, |_| 0);
    Ok((s, t))
}

#[test]
fn catches_up_after_a_break() -> Result<()> {
    let (s, t) = filled(3000)?;
    assert_eq!(catchup::offer(&s, &t)?, None, "no break");
    for way in [Way::Spread, Way::Urgent, Way::All] {
        let (mut s, t) = after_a_break(40)?;
        let offer = catchup::offer(&s, &t)?.unwrap();
        let due = |s: &Store, day: i32| {
            let sql = format!("SELECT count(*) FROM cards WHERE due_day<={day}");
            one::<u32>(s, &sql)
        };
        assert_eq!(offer.waiting, due(&s, t.day)?);
        let later = |s: &Store| one::<f64>(s, "SELECT total(stability+days) FROM cards");
        let memory = later(&s)?;
        s.act(catchup::LABEL, |act| catchup::catch_up(act, way, &t))?;
        assert_eq!(later(&s)?, memory, "only dates move");
        assert_eq!(catchup::offer(&s, &t)?, None, "asked once");
        let now = due(&s, t.day)?;
        let decks = Decks::read(&s)?;
        let summary = today::read(&s, &decks, &t)?;
        assert_eq!(summary.counts.new, 0, "no new cards for now");
        match way {
            Way::Spread => {
                assert!(now <= offer.a_day && now > 0, "{now} {offer:?}");
                // Every day of it has about the same.
                let last = t.day + offer.days as i32 - 1;
                for day in t.day + 1..=last {
                    let n = due(&s, day)? - due(&s, day - 1)?;
                    assert!(n <= offer.a_day + 1, "{n} {offer:?}");
                }
                assert_eq!(decks.rules.new_on(last), 0);
                assert_eq!(decks.rules.new_on(last + 1), 10);
            }
            Way::Urgent => {
                assert_eq!(now, offer.urgent);
                assert_eq!(due(&s, t.day + 1)?, {
                    let sql = format!("SELECT count(*) FROM cards WHERE due_day={}", t.day + 1);
                    now + one::<u32>(&s, &sql)?
                });
            }
            Way::All => assert_eq!(now, offer.waiting),
        }
        if way != Way::All {
            s.undo()?;
            assert_eq!(due(&s, t.day)?, offer.waiting);
            assert_eq!(Rules::read(&s)?.no_new_before, None);
        }
    }
    Ok(())
}

#[test]
fn a_leech_is_one_until_it_sticks() -> Result<()> {
    let mut card = Card::new(1, 0, 1);
    (card.due_day, card.lapses, card.days) = (Some(1), LEECH, 3.0);
    assert_eq!(State::of(&card), State::Leech);
    card.days = 30.0;
    assert_eq!(State::of(&card), State::Mature);
    card.paused = true;
    assert_eq!(State::of(&card), State::Paused);
    Ok(())
}

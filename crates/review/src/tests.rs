use crate::store::*;
use crate::{Error, Result, backup, media, sample, search};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::fs;

fn kind(id: i64, fields: usize) -> Kind {
    Kind {
        id,
        name: "Basic".into(),
        cloze: false,
        fields: (0..fields).map(|i| format!("F{i}")).collect(),
        roles: [Role::Word, Role::Meaning, Role::Notes][..fields].to_vec(),
        templates: vec![],
        css: String::new(),
        look: Default::default(),
        original: serde_json::json!({"latexPre": "x"}),
        changed: 1,
    }
}

/// A deck with one note and its card.
fn one(s: &mut Store) -> Result<(Deck, Note, Card)> {
    s.quietly(|act| {
        act.put_kind(&kind(1, 3))?;
        let deck = act.add_deck("Chinese", None, Some(Lang::Zh))?;
        let mut note = Note::new(
            1,
            Some(Lang::Zh),
            vec!["忘掉".into(), "to forget".into(), String::new()],
        );
        note.tags = vec!["a".into(), "b::c".into()];
        note.source = Some(Source {
            book: "book".into(),
            chapter: 2,
            offset: 7,
            sentence: "忘掉。".into(),
        });
        act.put_note(note.clone())?;
        let card = Card::new(note.id, 0, deck.id);
        act.put_card(&card)?;
        Ok((deck, note, card))
    })
}

fn answered(card: &Card, rating: u8) -> (Card, Review) {
    let mut after = card.clone();
    (after.due_day, after.reps, after.days) = (Some(20_449), card.reps + 1, 0.1 + 0.2);
    after.memory = Some(Memory {
        stability: 1.0 / 3.0,
        difficulty: 5.1,
        stability_fast: 1e-7,
    });
    after.last_at = Some(now_ms());
    let review = Review {
        id: new_id(),
        card: card.id,
        day: 20_447,
        how: How::Learn,
        rating,
        took_ms: 4321,
        days_before: card.days,
        days_after: after.days,
        due_day: after.due_day,
    };
    (after, review)
}

/// Everything in a table except when it was changed.
fn dump(db: &Connection, table: &str) -> Vec<Vec<String>> {
    let mut q = db
        .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
        .unwrap();
    let names: Vec<String> = q.column_names().map(|c| c.to_string()).collect();
    let kept = names
        .iter()
        .enumerate()
        .filter(|(_, n)| !["changed", "times", "at"].contains(&n.as_str()));
    let kept: Vec<usize> = kept.map(|(i, _)| i).collect();
    q.query_map([], |r| {
        kept.iter()
            .map(|&i| Ok(format!("{:?}", r.get_ref(i)?)))
            .collect()
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn all(db: &Connection) -> Vec<Vec<Vec<String>>> {
    ["decks", "kinds", "notes", "cards", "reviews"]
        .iter()
        .map(|t| dump(db, t))
        .collect()
}

#[test]
fn what_is_written_is_read() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (deck, note, card) = one(&mut s)?;
    assert_eq!(Deck::all(&s)?, [deck]);
    assert_eq!(Note::by_guid(&s, &note.guid)?.as_ref(), Some(&note));
    assert_eq!(Kind::read(&s, 1)?, Some(kind(1, 3)));
    let (after, review) = answered(&card, 3);
    s.act("Good", |act| act.answer(&after, &review))?;
    let read = Card::read(&s, card.id)?.unwrap();
    assert!(read.changed > card.changed);
    assert_eq!(
        Card {
            changed: after.changed,
            ..read
        },
        after
    );
    assert_eq!(Review::of_card(&s, card.id)?, [review]);
    let p = Params {
        lang: Some(Lang::Ja),
        weights: vec![0.1; 34],
        fitted: 5,
        reviews: 400,
        before: 0.3,
        after: 0.2,
    };
    s.quietly(|act| act.put_params(&p))?;
    assert_eq!(Params::read(&s, Some(Lang::Ja))?, Some(p.clone()));
    assert!(
        s.quietly(|act| act.put_params(&Params {
            weights: vec![0.1; 21],
            ..p.clone()
        }))
        .is_err()
    );
    Ok(())
}

#[test]
fn ids_are_unique_and_tell_the_time() {
    let ids: Vec<i64> = (0..100_000).map(|_| id_at(1_798_000_000_000)).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len());
    assert!(
        ids.iter()
            .all(|&i| made_at(i) == 1_798_000_000_000 && Some(i) != anki_id(made_at(i)))
    );
    assert_eq!((anki_id(-1), anki_id(i64::MAX)), (None, None));
}

#[test]
fn undo_brings_everything_back() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (deck, note, card) = one(&mut s)?;
    let first = all(&s);
    let (after, review) = answered(&card, 1);
    let other = s.quietly(|act| act.add_deck("Other", None, None))?;
    let start = all(&s);
    assert_ne!(first, start);

    type Do = Box<dyn Fn(&Act) -> Result<()>>;
    let edited = Note {
        fields: vec!["收音机".into(), "radio".into(), String::new()],
        tags: vec![],
        ..note.clone()
    };
    let (id, d, o) = (card.id, deck.clone(), other.id);
    let actions: Vec<Do> = vec![
        Box::new(move |a| a.answer(&after, &review)),
        Box::new(move |a| a.put_note(edited.clone())),
        Box::new(move |a| a.move_cards(&[id], o)),
        Box::new(move |a| a.pause(&[id], true).and_then(|()| a.flag(&[id], 3))),
        Box::new(move |a| a.hide(&[id], Some(9))),
        Box::new(move |a| a.delete_cards(&[id])),
        Box::new(move |a| {
            a.put_deck(Deck {
                name: "New name".into(),
                parent: Some(o),
                ..d.clone()
            })
        }),
        Box::new(|a| {
            a.put_kind(&Kind {
                name: "X".into(),
                roles: vec![Role::Hint; 3],
                ..kind(1, 3)
            })
        }),
        Box::new(move |a| a.delete_deck(o, None)),
        Box::new(move |a| a.add_deck("Third", None, None).map(drop)),
    ];
    // One by one, then all on top of each other.
    for (i, f) in actions.iter().enumerate() {
        s.act("One", |act| f(act))?;
        assert_ne!(all(&s), start, "action {i} did nothing");
        assert_eq!(s.undo()?.unwrap().action.label, "One");
        assert_eq!(all(&s), start, "action {i}");
        assert_eq!(search::notes(&s, "忘掉", 0, 9)?, [note.id], "action {i}");
        assert_eq!(search::count(&s, "radio")?, 0);
    }
    let mut states = vec![];
    for f in &actions {
        states.push(all(&s));
        s.act("Many", |act| f(act))?;
    }
    for (i, state) in states.iter().enumerate().rev() {
        s.undo()?.unwrap();
        assert_eq!(&all(&s), state, "back to {i}");
    }
    assert!(s.undo()?.is_none() && s.undoable()?.is_none());
    assert!(!s.prepare("PRAGMA foreign_key_check")?.exists([])?);
    Ok(())
}

#[test]
fn undo_says_which_card_and_is_newer_for_other_devices() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (_, note, card) = one(&mut s)?;
    let (after, review) = answered(&card, 3);
    s.act("Good", |act| act.answer(&after, &review))?;
    let changed = Card::read(&s, card.id)?.unwrap().changed;
    let undone = s.undo()?.unwrap();
    assert_eq!(
        undone.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        [card.id]
    );
    assert!(undone.cards[0].changed > changed);
    // The other device has to delete the answer too.
    let gone = |s: &Store, what: &str| -> Vec<(i64, Option<String>)> {
        let mut q = s.prepare("SELECT id,lang FROM gone WHERE what=?1").unwrap();
        q.query_map([what], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(gone(&s, "review"), [(review.id, None)]);

    s.act("Edit", |act| {
        act.put_note(Note {
            tags: vec!["new".into()],
            ..note.clone()
        })
    })?;
    s.undo()?;
    let times = Note::read(&s, note.id)?.unwrap().times;
    assert_eq!(times.keys().collect::<Vec<_>>(), ["tags"]);

    s.act("Delete", |act| act.delete_cards(&[card.id]))?;
    assert_eq!(gone(&s, "card"), [(card.id, Some("zh".into()))]);
    assert_eq!(gone(&s, "note").len(), 1);
    s.undo()?;
    assert!(gone(&s, "card").is_empty() && gone(&s, "note").is_empty());
    Ok(())
}

#[test]
fn undo_keeps_fifty_and_skips_what_did_nothing() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (.., card) = one(&mut s)?;
    for i in 0..120 {
        s.act("Flag", |act| act.flag(&[card.id], (i / 2 % 7 + 1) as u8))?;
    }
    let kept: i64 = s.query_row("SELECT count(*) FROM undo", [], |r| r.get(0))?;
    let rows: i64 = s.query_row("SELECT count(*) FROM undo_cards", [], |r| r.get(0))?;
    assert_eq!((kept, rows), (50, 50));
    let failed: Result<()> = s.act("Fails", |act| {
        act.flag(&[card.id], 0)?;
        Err(Error::Said("no".into()))
    });
    assert!(failed.is_err());
    assert_eq!(Card::read(&s, card.id)?.unwrap().flag, 4);
    assert_eq!(s.undoable()?.unwrap().label, "Flag");
    Ok(())
}

#[test]
fn reviews_outlive_their_card() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (deck, note, card) = one(&mut s)?;
    let second = Card::new(note.id, 1, deck.id);
    let (after, review) = answered(&card, 3);
    s.quietly(|act| {
        act.put_card(&second)
            .and_then(|()| act.answer(&after, &review))
    })?;
    s.act("Delete", |act| act.delete_cards(&[card.id]))?;
    assert!(
        Note::read(&s, note.id)?.is_some(),
        "the note has another card"
    );
    s.act("Delete", |act| act.delete_deck(deck.id, None))?;
    assert!(Note::read(&s, note.id)?.is_none());
    assert_eq!(Review::of_card(&s, card.id)?, [review]);
    Ok(())
}

#[test]
fn decks_stay_a_tree() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (top, _, card) = one(&mut s)?;
    let (inner, other) = s.quietly(|act| {
        let inner = act.add_deck("Inner", Some(top.id), None)?;
        act.move_cards(&[card.id], inner.id)?;
        Ok((inner, act.add_deck("Other", None, None)?))
    })?;
    let into = |s: &mut Store, d: &Deck, p: i64| {
        s.act("Move", |a| {
            a.put_deck(Deck {
                parent: Some(p),
                ..d.clone()
            })
        })
    };
    assert!(into(&mut s, &top, inner.id).is_err());
    assert!(into(&mut s, &top, top.id).is_err());
    assert!(
        s.act("Delete", |act| act.delete_deck(top.id, Some(inner.id)))
            .is_err()
    );
    s.act("Delete", |act| act.delete_deck(top.id, Some(other.id)))?;
    assert_eq!(Card::read(&s, card.id)?.unwrap().deck, other.id);
    assert_eq!(Deck::all(&s)?.len(), 1);
    let mut changed = other.clone();
    changed.options.insert("retention".into(), 0.85.into());
    s.act("Options", |act| act.put_deck(changed.clone()))?;
    assert_eq!(
        Deck::read(&s, other.id)?
            .unwrap()
            .times
            .keys()
            .collect::<Vec<_>>(),
        ["options.retention"]
    );
    Ok(())
}

#[test]
fn search_finds_short_words() -> Result<()> {
    let mut s = Store::in_memory()?;
    let (deck, ..) = one(&mut s)?;
    let add = |act: &Act, word: &str, meaning: &str| -> Result<i64> {
        let note = Note::new(1, None, vec![word.into(), meaning.into(), String::new()]);
        act.put_card(&Card::new(note.id, 0, deck.id))?;
        act.put_note(note.clone())?;
        Ok(note.id)
    };
    let ids = s.quietly(|act| {
        act.pragma_update(None, "defer_foreign_keys", true)?;
        [
            ("食[た]べる", "to eat"),
            ("傘", "<b>umb</b>rella"),
            ("책을 읽다", "wàngdiào"),
            ("ＡＢＣ", "\"quoted\" AND"),
        ]
        .iter()
        .map(|(w, m)| add(act, w, m))
        .collect::<Result<Vec<_>>>()
    })?;
    for (typed, found) in [
        ("食べ", Some(0)),
        ("たべる", Some(0)),
        ("傘", Some(1)),
        ("umbrel", Some(1)),
        ("책", Some(2)),
        ("wangdiao", Some(2)),
        ("abc", Some(3)),
        ("eat to", Some(0)),
        ("quoted\"", Some(3)),
        ("べ食", None),
        ("eat 傘", None),
        ("", None),
        ("\"", None),
        ("*", None),
        ("NOT", None),
    ] {
        let want: Vec<i64> = found.map(|i: usize| ids[i]).into_iter().collect();
        assert_eq!(search::notes(&s, typed, 0, 9)?, want, "{typed}");
        assert_eq!(search::count(&s, typed)? as usize, want.len());
    }
    Ok(())
}

#[test]
fn media_is_there_once() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("review-media");
    let mut s = Store::in_memory()?;
    let (_, note, card) = one(&mut s)?;
    let (a, b, c) = s.quietly(|act| {
        let a = media::put(act, &dir, "cat.JPG", b"cat")?;
        let b = media::put(act, &dir, "../../evil.png/..\\x", b"cat")?;
        let c = media::put(act, &dir, "x.ht ml", b"dog")?;
        let media = BTreeMap::from([("cat.JPG".to_owned(), a.hash.clone())]);
        act.put_note(Note {
            media,
            ..note.clone()
        })?;
        Ok((a, b, c))
    })?;
    assert_eq!(
        (&a.hash, a.ending.as_str(), c.ending.as_str()),
        (&b.hash, "jpg", "")
    );
    assert_eq!(media::total(&s)?, (2, 6));
    let path = media::file(&s, &dir, &a.hash)?.unwrap();
    assert!(path.starts_with(&dir));
    // Undo could still bring the note back.
    let late = now_ms() + 1000;
    s.act("Delete", |act| act.delete_cards(&[card.id]))?;
    assert_eq!(media::unused(&s, late)?, std::slice::from_ref(&c));
    assert!(media::unused(&s, 0)?.is_empty());
    assert_eq!(
        s.quietly(|act| media::delete_unused(act, &dir, late))?,
        (1, 3)
    );
    assert!(!c.path(&dir).exists() && path.exists());
    // Cut short by a power cut: not there, and written again.
    fs::write(&path, b"c")?;
    assert_eq!(media::file(&s, &dir, &a.hash)?, None);
    s.quietly(|act| media::put(act, &dir, "cat.jpg", b"cat"))?;
    assert_eq!(fs::read(&path)?, b"cat");
    Ok(())
}

#[test]
fn backups() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (path, dir) = (tmp.path().join("review.db"), tmp.path().join("backups"));
    let mut s = Store::open(&path)?;
    let (.., card) = one(&mut s)?;
    let reader = Store::reader(&path)?;
    let copy = backup::daily(&s, &dir)?.unwrap();
    assert!(backup::daily(&s, &dir)?.is_none(), "one a day");
    let before = all(&s);
    s.act("Delete", |act| act.delete_cards(&[card.id]))?;
    assert!(Card::read(&reader, card.id)?.is_none());
    assert_eq!(backup::look(&copy.path, &dir)?.cards, 1);
    assert_eq!(s.restore(&copy.path, &dir)?.cards, 1);
    assert_eq!(all(&s), before);
    assert_eq!(all(&reader), before, "a connection that stayed open");
    // Actions from before are not mixed up with it, new ones work.
    assert!(s.undo()?.is_none());
    s.act("Delete", |act| act.delete_cards(&[card.id]))?;
    s.undo()?.unwrap();
    assert_eq!(all(&s), before);
    assert_eq!(
        backup::list(&dir)?
            .iter()
            .map(|c| c.why.as_str())
            .collect::<Vec<_>>(),
        ["restore", "daily"]
    );
    for _ in 0..8 {
        backup::keep(&s, &dir, "import")?;
    }
    let left = backup::list(&dir)?;
    assert_eq!(
        (left.len(), left.iter().filter(|c| c.why == "daily").count()),
        (8, 1)
    );

    let broken = dir.join("broken.zst");
    fs::write(&broken, &fs::read(&left[0].path)?[..500])?;
    assert!(matches!(s.restore(&broken, &dir), Err(Error::Damaged)));
    assert_eq!(all(&s), before);
    let parts =
        fs::read_dir(&dir)?.filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "part");
    assert_eq!(parts.count(), 0);
    Ok(())
}

#[test]
fn foreign_newer_and_damaged_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("review.db");
    let words = |r: Result<Store>| r.err().unwrap().to_string();
    Connection::open(&path)?.execute_batch("CREATE TABLE x(y)")?;
    assert!(words(Store::open(&path)).contains("doesn't hold cards"));
    fs::remove_file(&path)?;
    drop(Store::open(&path)?);
    drop(Store::open(&path)?);
    Connection::open(&path)?.pragma_update(None, "user_version", 99)?;
    assert!(words(Store::open(&path)).contains("newer 夜读"));
    assert!(Store::reader(&path).is_err());
    fs::write(&path, [7; 9000])?;
    assert!(matches!(Store::open(&path), Err(Error::Damaged)));
    let aside = backup::set_aside(&path)?;
    assert_eq!(fs::read(aside)?, [7; 9000]);
    Store::open(&path)?;
    Ok(())
}

#[test]
fn made_up_collection() -> Result<()> {
    let s = sample::small()?;
    let count = |sql: &str| s.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT count(*) FROM cards"), 500);
    assert_eq!(count("SELECT count(*) FROM reviews"), 5000);
    assert_eq!(
        count("SELECT count(*) FROM cards WHERE due_day IS NULL"),
        50
    );
    let gone = count("SELECT count(*) FROM reviews WHERE card NOT IN (SELECT id FROM cards)");
    assert!((400..600).contains(&gone), "{gone}");
    assert!(!s.prepare("PRAGMA foreign_key_check")?.exists([])?);
    assert!(search::count(&s, "忘掉")? > 5 && search::count(&s, "여행")? > 5);
    Ok(())
}

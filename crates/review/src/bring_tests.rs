//! Imports as the user goes through them, against a desk on the disk.
use crate::anki::export;
use crate::anki::package::Origin;
use crate::bring::{self, Choice, Finished, Now, Opened, Run, Sign, Step};
use crate::card::{Block, Side};
use crate::desk::{Desk, Places};
use crate::options::Change;
use crate::store::*;
use crate::table::Table;
use crate::{Result, sample};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

struct Room {
    desk: Arc<Desk>,
    dir: tempfile::TempDir,
}

fn room() -> Result<Room> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 60))?;
    Ok(Room { desk, dir })
}

impl Room {
    /// The file in the folder for work, as the phone does it.
    fn open(&self, name: &str) -> Result<Arc<Opened>> {
        let work = &self.desk.places.work;
        std::fs::create_dir_all(work)?;
        let to = work.join(name);
        std::fs::copy(data(name), &to)?;
        Opened::open(&self.desk, Origin::File(to), name.into()).map(Arc::new)
    }
    fn count(&self, table: &'static str) -> u32 {
        let sql = format!("SELECT count(*) FROM {table}");
        self.desk
            .read(move |db| Ok(db.query_row(&sql, [], |r| r.get(0))?))
            .unwrap()
    }
}

fn all(o: &Opened) -> Choice {
    Choice {
        decks: o.found.decks.iter().map(|d| d.id).collect(),
        schedule: true,
        media: true,
        roles: HashMap::new(),
    }
}

fn end(run: &Arc<Run>) -> Arc<Finished> {
    loop {
        match run.now() {
            Now::Running(p) => assert!((0.0..=1.0).contains(&p.part), "{p:?}"),
            Now::Finished(f) => return f,
            other => panic!("{other:?}"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn from_the_file_to_the_report_and_back() -> Result<()> {
    let room = room()?;
    let opened = room.open("new.apkg")?;
    assert_eq!(room.count("notes"), 0);
    let decks = &opened.found.decks;
    let reviews: u32 = decks.iter().map(|d| d.reviews).sum();
    assert_eq!(reviews + opened.found.reviews_alone, opened.found.reviews);
    let media: u32 = decks.iter().map(|d| d.media).sum();
    assert_eq!(media, opened.found.media);
    // Every note type can be looked at, with every note.
    for k in &opened.kinds {
        assert_eq!(k.fields.len(), k.roles.len());
        assert!(k.fields.iter().any(|f| !f.example.is_empty()), "{}", k.name);
        for n in 0..k.notes {
            let d = opened.preview(k.kind, n, &k.roles)?;
            assert!(!d.question.is_empty(), "{} {n}", k.name);
        }
    }
    let run = room.desk.bring(&opened, all(&opened))?;
    let f = end(&run);
    assert_eq!(f.title, "Your cards are here");
    assert_eq!(f.rows[0].sign, Sign::Added, "{:?}", f.rows);
    assert_eq!(room.count("cards"), opened.found.cards);
    assert!(room.count("media") > 0);
    // Again: nothing new, and the report says so.
    let again = room.desk.bring(&opened, all(&opened))?;
    let f = end(&again);
    assert_eq!(f.title, "Nothing new", "{:?}", f.rows);
    assert!(!again.can_undo());
    // The first one is still the last action.
    assert!(run.can_undo());
    run.undo()?;
    assert_eq!((room.count("cards"), room.count("notes")), (0, 0));
    let Now::Finished(f) = run.now() else {
        panic!()
    };
    assert!(f.undone && f.rows.is_empty() && !run.can_undo());
    // The file in the folder for work goes with the last who needs it.
    let left = room.desk.places.work.join("new.apkg");
    assert!(left.is_file());
    room.desk.close_run();
    drop((opened, run, again));
    assert!(!left.exists());
    Ok(())
}

#[test]
fn not_after_something_else_was_done() -> Result<()> {
    let room = room()?;
    let opened = room.open("new.apkg")?;
    let run = room.desk.bring(&opened, all(&opened))?;
    end(&run);
    let deck = room.desk.read(Deck::all)?[0].id;
    room.desk.change_deck(deck, Change::Name("Mine".into()))?;
    let e = run.undo().unwrap_err().to_string();
    assert!(e.contains("since this import"), "{e}");
    assert!(room.count("cards") > 0);
    Ok(())
}

#[test]
fn checked_fields_are_used_and_kept() -> Result<()> {
    let room = room()?;
    let opened = room.open("new.apkg")?;
    let k = opened.kinds.iter().find(|k| !k.cloze && k.fields.len() > 1);
    let k = k.unwrap().clone();
    let mut roles = vec![Role::Hidden; k.fields.len()];
    roles[0] = Role::Word;
    let first = opened.preview(k.kind, 0, &roles)?.question;
    let Some(Block::Word { lines, .. }) = first.first() else {
        panic!("{first:?}")
    };
    let shown: String = lines[0].spans.iter().map(|s| s.text.as_str()).collect();
    assert!(!shown.trim().is_empty() && !shown.contains('['), "{shown}");
    let mut choice = all(&opened);
    choice.roles.insert(k.kind, roles.clone());
    end(&room.desk.bring(&opened, choice)?);
    // The next time they are what is offered.
    let again = room.open("new.apkg")?;
    let kept = again.kinds.iter().find(|o| o.kind == k.kind).unwrap();
    assert_eq!((kept.known, &kept.roles), (true, &roles));
    assert_eq!(kept.guess, k.guess);
    // And they can be changed here.
    let (here, look) = room
        .desk
        .read(|db| Ok(Kind::all(db)?.into_iter().find(|k| k.look == Look::Fields)))?
        .map(|k| (k.id, k.look))
        .unwrap();
    assert_eq!(look, Look::Fields);
    let guess = k.guess.clone();
    room.desk
        .write(move |s| bring::use_fields(s, here, guess))?;
    let now = room.desk.read(move |db| bring::fields_here(db, here, 0))?;
    assert_eq!(now.roles, k.guess);
    let media = room.desk.places.media.clone();
    let roles = now.roles;
    let d = room
        .desk
        .read(move |db| bring::preview_here(db, &media, here, 0, &roles))?;
    assert!(!d.question.is_empty());
    Ok(())
}

#[test]
fn pictures_go_on_after_a_restart() -> Result<()> {
    let mut room = room()?;
    let opened = room.open("new.apkg")?;
    let mut choice = all(&opened);
    choice.media = false;
    let f = end(&room.desk.bring(&opened, choice)?);
    let last = f.rows.last().unwrap();
    assert_eq!(last.title, "Pictures and audio left out");
    // As if the app had been closed while it copied them.
    let file = room.desk.places.work.join("new.apkg");
    let origin = Origin::File(file.clone());
    room.desk
        .write(move |s| crate::anki::import::begin_media(s, &origin))?;
    room.desk = Desk::open(room.desk.places.clone(), Arc::new(|_| 60))?;
    room.desk.go_on()?;
    let run = room.desk.run().unwrap();
    assert!(run.is_rest());
    let f = end(&run);
    assert!(f.rows[0].title.ends_with("copied"), "{:?}", f.rows);
    assert_eq!(room.count("media"), 3);
    room.desk.close_run();
    // Nothing is left to do, and a file that is gone is no trouble.
    room.desk.go_on()?;
    assert!(room.desk.run().is_none());
    let gone = Origin::File(room.dir.path().join("gone.apkg"));
    room.desk
        .write(move |s| crate::anki::import::begin_media(s, &gone))?;
    room.desk.go_on()?;
    assert!(room.desk.run().is_none());
    Ok(())
}

#[test]
fn a_table_and_a_file_for_anki() -> Result<()> {
    let room = room()?;
    let table = Table::read(
        "忘掉,to forget\n,x\n记得,to remember\n".as_bytes(),
        "词.csv",
    )?;
    let run = room
        .desk
        .bring_table(&Arc::new(table.clone()), table.guess())?;
    let f = end(&run);
    let titles: Vec<&str> = f.rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["2 cards added", "1 row left out"]);
    assert_eq!(f.detail, "词.csv · 1 deck · 2 cards are due today");
    let deck = room.desk.read(Deck::all)?[0].id;
    let to = room.dir.path().join("out.apkg");
    let options = |decks| export::Options {
        decks: Some(decks),
        cards: None,
        schedule: true,
        media: true,
        older: false,
    };
    assert!(room.desk.send(to.clone(), options(HashSet::new())).is_err());
    let f = end(&room.desk.send(to.clone(), options(HashSet::from([deck])))?);
    assert_eq!(
        (f.rows[0].title.as_str(), f.detail.as_str()),
        ("2 cards exported", "out.apkg")
    );
    assert!(to.is_file());
    // The table is still the last action.
    run.undo()?;
    assert_eq!(room.count("cards"), 0);
    Ok(())
}

#[test]
fn options_of_a_deck() -> Result<()> {
    let room = room()?;
    let (top, sub) = room.desk.write(|s| {
        s.act("x", |a| {
            let top = a.add_deck("Top", None, None)?;
            Ok((top.id, a.add_deck("Sub", Some(top.id), None)?.id))
        })
    })?;
    let desk = &room.desk;
    let v = desk.change_deck(top, Change::Retention(0.95))?;
    assert_eq!((v.retention, v.retention_usual), (0.95, 0.9));
    let v = desk.deck(sub)?;
    assert_eq!((v.retention, v.retention_usual), (0.95, 0.95));
    desk.change_deck(sub, Change::Ask(Some(Side::Sentence)))?;
    desk.change_deck(sub, Change::New(3))?;
    let v = desk.change_deck(sub, Change::Known(false))?;
    assert_eq!((v.ask, v.new, v.known), (Some(Side::Sentence), 3, false));
    // What is as usual isn't kept.
    desk.change_deck(sub, Change::Ask(None))?;
    desk.change_deck(sub, Change::New(10))?;
    desk.change_deck(sub, Change::Known(true))?;
    let kept = desk.read(move |db| Ok(Deck::read(db, sub)?.unwrap().options))?;
    assert!(kept.is_empty(), "{kept:?}");
    assert!(desk.change_deck(sub, Change::Name("  ".into())).is_err());
    Ok(())
}

#[test]
fn what_memory_costs() -> Result<()> {
    let room = room()?;
    room.desk.write(|s| {
        let size = sample::Size {
            cards: 300,
            reviews: 3000,
            media: 0,
        };
        sample::fill(s, size, None, now_ms())
    })?;
    let m = room.desk.memory()?;
    assert_eq!((m.loads.len(), m.loads[0].percent), (28, 70));
    let at = |r: f64| m.load(r).unwrap();
    assert!(at(0.97).cards > at(0.9).cards && at(0.9).cards >= at(0.7).cards);
    assert!(m.work(0.9).starts_with("about ") && m.work(0.9).ends_with("minutes"));
    assert!(m.work(0.97).contains("times the work"), "{}", m.work(0.97));
    let moved = room.desk.reschedule()?;
    assert_eq!(moved, m.moved);
    assert!(room.desk.memory()?.moved * 20 <= moved.max(20));
    Ok(())
}

#[test]
fn steps_say_what_is_done() -> Result<()> {
    let room = room()?;
    let opened = room.open("new.apkg")?;
    let run = room.desk.bring(&opened, all(&opened))?;
    run.stop();
    // Either it was quick, or nothing has changed.
    loop {
        match run.now() {
            Now::Running(p) => assert!(p.steps.iter().any(|s| s.0 == Step::Now), "{p:?}"),
            Now::Stopped => {
                assert_eq!(room.count("notes"), 0);
                break;
            }
            Now::Finished(_) => break,
            Now::Failed(e) => panic!("{e}"),
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

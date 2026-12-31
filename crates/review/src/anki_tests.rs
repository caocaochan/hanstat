//! Files of Anki. `testdata` was written by Anki 26.11 itself, with made-up
//! cards (`docs/review-probes/anki/fixtures.py`).
use crate::anki::export::{self, Options as Out};
use crate::anki::import::{self, Options, Report};
use crate::anki::kinds::Known;
use crate::anki::package::{Origin, Package};
use crate::day::Today;
use crate::memory::Models;
use crate::rules::Decks;
use crate::store::*;
use crate::{Error, Result, fit, media, queue, sample, schedule, search};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The day the files were made, at noon.
const NOW: i64 = 1_798_196_400_000;
fn at(days: i64) -> Today {
    Today::new(NOW + days * crate::day::DAY, 240, offset)
}
fn offset(_: i64) -> i32 {
    60
}
fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

struct Place(TempDir);
impl Place {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
    fn open(&self, path: &Path) -> Result<Package> {
        Package::open(path, &self.path("scratch"))
    }
    fn import(&self, s: &mut Store, path: &Path, o: &Options, day: i64) -> Result<Report> {
        let mut p = self.open(path)?;
        let report = import::import(s, &p, o, &at(day), &offset, &mut |_, _, _| true)?;
        import::media(s, &mut p, &self.path("media"), &offset, &mut |_, _, _| true)?;
        Ok(report)
    }
    fn export(&self, s: &mut Store, name: &str, o: Out, day: i64) -> Result<PathBuf> {
        let to = self.path(name);
        let media = self.path("media");
        export::export(
            s,
            &to,
            &self.path("scratch"),
            &media,
            &o,
            &at(day),
            &offset,
            &mut |_, _, _| true,
        )?;
        Ok(to)
    }
}
const ALL: Out = Out {
    decks: None,
    cards: None,
    schedule: true,
    media: true,
    older: false,
};

/// Everything that matters, in one form for comparing two stores.
fn content(s: &Store) -> Result<Vec<String>> {
    let decks = Decks::read(s)?;
    let mut out = vec![];
    let ids: Vec<i64> = s
        .prepare("SELECT id FROM cards")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let c = Card::read(s, id)?.unwrap();
        let n = Note::read(s, c.note)?.unwrap();
        let k = Kind::read(s, n.kind)?.unwrap();
        let path: Vec<&str> = decks.path(c.deck).map(|d| d.name.as_str()).collect();
        let memory = c.memory.map(|m| (m.stability * 100.0).round());
        let log: Vec<_> = Review::of_card(s, id)?
            .iter()
            .map(|r| {
                (
                    made_at(r.id),
                    r.how,
                    r.rating,
                    (r.days_before * 1e4).round(),
                    (r.days_after * 1e4).round(),
                    r.day,
                )
            })
            .collect();
        out.push(format!(
            "{} {} {path:?} {:?} {:?} {:?} {:?} due {:?} {} {memory:?} {} {} {} {} {log:?}",
            n.guid,
            c.ord,
            n.fields,
            n.tags,
            n.media,
            k.fields,
            c.due_day,
            c.days,
            c.reps,
            c.lapses,
            c.paused,
            c.flag
        ));
    }
    out.sort();
    Ok(out)
}

fn card(s: &Store, word: &str, ord: u32) -> Result<Card> {
    let sql = "SELECT c.id FROM cards c JOIN notes n ON n.id=c.note WHERE instr(n.fields,?1) AND c.ord=?2";
    let id = s.query_row(sql, rusqlite::params![word, ord], |r| r.get(0))?;
    Ok(Card::read(s, id)?.unwrap())
}

#[test]
fn all_formats_give_the_same() -> Result<()> {
    let place = Place::new();
    let mut all = vec![];
    for name in ["new.apkg", "old.apkg", "whole.colpkg"] {
        let mut s = Store::in_memory()?;
        let look = import::look(&s, &place.open(&data(name))?, &offset)?;
        assert_eq!(
            (look.notes, look.notes_here, look.cards, look.media),
            (4, 0, 7, 2),
            "{name}"
        );
        assert_eq!(look.media_size, 7);
        let decks: Vec<_> = look
            .decks
            .iter()
            .map(|d| (d.path.join("/"), d.cards, d.lang))
            .collect();
        assert_eq!(
            decks,
            [
                ("中文".into(), 3, Some(Lang::Zh)),
                ("日本語/Core".into(), 4, Some(Lang::Ja))
            ]
        );
        let kinds: Vec<_> = look
            .kinds
            .iter()
            .map(|k| (k.name.as_str(), k.known))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Mining", None),
                ("Basic", Some(Known::Anki)),
                ("Cloze", Some(Known::Anki))
            ]
        );
        let r = place.import(&mut s, &data(name), &Options::default(), 0)?;
        assert_eq!((r.added, r.cards_added, r.damaged, r.empty), (4, 7, 0, 0));
        all.push(content(&s)?);
    }
    assert_eq!(all[0], all[1]);
    assert_eq!(all[0], all[2]);
    Ok(())
}

#[test]
fn cards_come_with_dates_history_and_media() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    let r = place.import(&mut s, &data("whole.colpkg"), &Options::default(), 0)?;
    assert_eq!((r.reviews, r.reviews_alone), (19, 2));
    let t = at(0);
    let model = &Models::read(&s)?;
    let model = model.of(None);

    let c = card(&s, "学校", 0)?;
    assert_eq!(
        (c.due_day, c.days, c.reps, c.flag),
        (Some(t.day + 10), 30.0, 5, 3)
    );
    let log = Review::of_card(&s, c.id)?;
    assert_eq!(log[0].days_before, 0.0);
    assert!((log[1].days_before - 60.0 / 86_400.0).abs() < 1e-6);
    assert_eq!(c.last_at, Some(made_at(log[4].id)));
    assert_eq!(c.memory, model.replay(&log)?);
    assert_eq!(anki_id(made_at(c.id)), Some(c.id));

    let c = card(&s, "学校", 1)?;
    assert_eq!((c.due_day, c.memory, c.reps), (None, None, 0));

    // It started over without a word about it: only the last two answers count.
    let c = card(&s, "食べる", 0)?;
    let log = Review::of_card(&s, c.id)?;
    assert_eq!((log.len(), c.due_day), (4, Some(t.day)));
    assert_eq!(c.memory, model.replay(&log[2..])?);
    assert_ne!(
        c.memory,
        model.replay(&[Review {
            days_before: 1.0,
            ..log[2].clone()
        }])?
    );

    let c = card(&s, "食べる", 1)?;
    assert_eq!((c.paused, c.due_day), (true, Some(t.day - 3)));
    let log = Review::of_card(&s, c.id)?;
    assert_eq!((log[1].how, log[1].rating), (How::Manual, 0));

    let c = card(&s, "忘掉", 0)?;
    assert_eq!((c.due_day, c.lapses), (Some(t.day + 1), 1));
    let c = card(&s, "忘掉", 1)?;
    let hows: Vec<How> = Review::of_card(&s, c.id)?.iter().map(|r| r.how).collect();
    assert_eq!(hows, [How::Learn, How::Practice, How::Review]);

    // Its history begins late: from the interval it had.
    let c = card(&s, "图书馆", 0)?;
    assert!(c.memory.unwrap().stability > 30.0, "{:?}", c.memory);

    // Decks, languages, media, search.
    let decks = Decks::read(&s)?;
    let core = decks.iter().find(|d| d.name == "Core").unwrap();
    assert_eq!(
        (core.lang, decks.path(core.id).count()),
        (Some(Lang::Ja), 2)
    );
    let n = Note::read(&s, card(&s, "学校", 0)?.note)?.unwrap();
    assert_eq!(
        (n.lang, n.tags.join(" ")),
        (Some(Lang::Ja), "n5 noun".into())
    );
    let names: Vec<&str> = n.media.keys().map(String::as_str).collect();
    assert_eq!(names, ["a b.mp3", "müll & co.jpg"]);
    let file = media::file(&s, &place.path("media"), &n.media["müll & co.jpg"])?.unwrap();
    assert_eq!(std::fs::read(file)?, b"JPG1");
    assert_eq!(search::count(&s, "图书馆")?, 1);
    assert_eq!(search::count(&s, "がっこう")?, 1);
    // `_logo.svg` belongs to the note type and is in use.
    assert!(Kind::read(&s, n.kind)?.unwrap().original["media"]["_logo.svg"].is_string());
    assert_eq!(
        (media::total(&s)?.0, media::unused(&s, i64::MAX)?.len()),
        (3, 0)
    );
    let mut p = place.open(&data("whole.colpkg"))?;
    let again = import::media(
        &mut s,
        &mut p,
        &place.path("media"),
        &offset,
        &mut |_, _, _| true,
    )?;
    assert_eq!(
        (again.files, again.missing),
        (0, vec!["gone.png".to_owned()])
    );

    // The session, and the statistics of cards that are gone.
    let o = queue::overview(&s, &Decks::read(&s)?, &t)?;
    assert_eq!((o.all.repeats, o.all.new), (1, 1));
    assert!(fit::is_time(&s, t.now)? || r.reviews < fit::ENOUGH);
    Ok(())
}

#[test]
fn without_dates_and_only_some_decks() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    let p = place.open(&data("whole.colpkg"))?;
    let look = import::look(&s, &p, &offset)?;
    let zh = look
        .decks
        .iter()
        .find(|d| d.lang == Some(Lang::Zh))
        .unwrap()
        .id;
    let o = Options {
        decks: Some([zh].into()),
        schedule: false,
        langs: [(zh, Some(Lang::Ko))].into(),
        ..Options::default()
    };
    let r = place.import(&mut s, &data("whole.colpkg"), &o, 0)?;
    assert_eq!((r.added, r.cards_added, r.reviews), (2, 3, 0));
    let c = card(&s, "忘掉", 1)?;
    assert_eq!(
        (c.due_day, c.reps, Note::read(&s, c.note)?.unwrap().lang),
        (None, 0, Some(Lang::Ko))
    );
    assert_eq!(Deck::all(&s)?.len(), 1);
    // With the dates later on: those of cards nobody has touched here.
    let o = Options {
        decks: Some([zh].into()),
        ..Options::default()
    };
    place.import(&mut s, &data("whole.colpkg"), &o, 0)?;
    assert_eq!(Review::of_card(&s, c.id)?.len(), 3);
    assert!(card(&s, "忘掉", 1)?.due_day.is_some());
    Ok(())
}

#[test]
fn twice_changes_nothing_and_undo_takes_all_away() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    place.import(&mut s, &data("new.apkg"), &Options::default(), 0)?;
    let before = content(&s)?;
    for (name, day) in [("new.apkg", 0), ("whole.colpkg", 3)] {
        let r = place.import(&mut s, &data(name), &Options::default(), day)?;
        let want = Report {
            unchanged: 4,
            reviews: r.reviews,
            reviews_alone: r.reviews,
            ..Report::default()
        };
        assert_eq!(r, want, "{name}");
        assert_eq!(content(&s)?, before);
    }
    while s.undo()?.is_some() {}
    let left: i64 = s.query_row(
        "SELECT (SELECT count(*) FROM notes)+(SELECT count(*) FROM cards)+(SELECT count(*) FROM reviews)
         +(SELECT count(*) FROM decks)+(SELECT count(*) FROM kinds)",
        [],
        |r| r.get(0),
    )?;
    assert_eq!((left, search::count(&s, "图书馆")?), (0, 0));
    assert_eq!(media::unused(&s, i64::MAX)?.len(), 3);
    // Undone isn't deleted: it comes back. Deleted by the user it doesn't.
    let r = place.import(&mut s, &data("new.apkg"), &Options::default(), 0)?;
    assert_eq!(r.added, 4);
    assert_eq!(content(&s)?, before);
    let c = card(&s, "图书馆", 0)?;
    s.act("Delete", |a| a.delete_cards(&[c.id]))?;
    let r = place.import(&mut s, &data("new.apkg"), &Options::default(), 0)?;
    assert_eq!((r.added, r.deleted, r.unchanged), (0, 1, 3));
    let o = Options {
        deleted: true,
        ..Options::default()
    };
    let r = place.import(&mut s, &data("new.apkg"), &o, 0)?;
    assert_eq!((r.added, r.deleted), (1, 0));
    assert_eq!(card(&s, "图书馆", 0)?.memory, c.memory);
    Ok(())
}

/// The package with its database changed, as if the user had gone on in Anki.
fn changed(place: &Place, name: &str, sql: &str) -> Result<PathBuf> {
    let (from, to, db) = (data("old.apkg"), place.path(name), place.path("changed.db"));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(from)?).unwrap();
    let mut out = zip::ZipWriter::new(std::fs::File::create(&to)?);
    let how =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let mut bytes = vec![];
        f.read_to_end(&mut bytes)?;
        let name = f.name().unwrap().into_owned();
        if name == "collection.anki21" {
            std::fs::write(&db, &bytes)?;
            let c = Connection::open(&db)?;
            c.execute_batch(sql)?;
            c.close().unwrap();
            bytes = std::fs::read(&db)?;
        }
        out.start_file(name, how).unwrap();
        out.write_all(&bytes)?;
    }
    out.finish().unwrap();
    Ok(to)
}

#[test]
fn both_sides_change() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    place.import(&mut s, &data("old.apkg"), &Options::default(), 0)?;
    let edit = |s: &mut Store, word: &str, field: usize, text: &str| -> Result<()> {
        let id = card(s, word, 0)?.note;
        s.act("Edit", |a| {
            let mut n = Note::read(a, id)?.unwrap();
            n.fields[field] = text.into();
            a.put_note(n)
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(3));
    // Here: 食べる and 图书馆. In Anki: 学校 and 图书馆.
    edit(&mut s, "食べる", 1, "to eat, ours")?;
    edit(&mut s, "图书馆", 1, "library, ours")?;
    let later = "UPDATE notes SET mod=mod+1000000";
    let sql = format!(
        "{later}, flds=replace(flds,'school','school, theirs') WHERE instr(flds,'学校['); 
         {later}, flds=replace(flds,'library','library, theirs') WHERE instr(flds,'图书馆');"
    );
    let file = changed(&place, "text.apkg", &sql)?;
    for _ in 0..2 {
        let r = place.import(&mut s, &file, &Options::default(), 1)?;
        assert_eq!(
            (r.updated + r.unchanged, r.ours, r.conflicts.len()),
            (2, 1, 1)
        );
        let c = &r.conflicts[0];
        assert_eq!(
            (c.theirs[1].as_str(), c.note),
            ("library, theirs", card(&s, "图书馆", 0)?.note)
        );
        let text = |word| {
            Ok::<_, Error>(Note::read(&s, card(&s, word, 0)?.note)?.unwrap().fields[1].clone())
        };
        assert!(text("学校")?.starts_with("school, theirs"));
        assert_eq!(
            (text("食べる")?, text("图书馆")?),
            ("to eat, ours".into(), "library, ours".into())
        );
        assert_eq!(
            (search::count(&s, "theirs")?, search::count(&s, "ours")?),
            (1, 2)
        );
    }
    // “Use Anki's”.
    let guid = Note::read(&s, card(&s, "图书馆", 0)?.note)?.unwrap().guid;
    let o = Options {
        theirs: [guid].into(),
        ..Options::default()
    };
    assert_eq!(place.import(&mut s, &file, &o, 1)?.updated, 1);
    let r = place.import(&mut s, &file, &Options::default(), 1)?;
    assert_eq!((r.conflicts.len(), r.unchanged, r.ours), (0, 3, 1));
    // An older file doesn't bring the old text back.
    let r = place.import(&mut s, &data("old.apkg"), &Options::default(), 1)?;
    assert_eq!((r.updated, r.conflicts.len()), (0, 0));
    assert_eq!(search::count(&s, "theirs")?, 2);
    Ok(())
}

#[test]
fn answers_from_both_sides_are_joined() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    place.import(&mut s, &data("old.apkg"), &Options::default(), 0)?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let answer = |s: &mut Store, word: &str, ord, day| -> Result<Card> {
        let c = card(s, word, ord)?;
        let ch = schedule::choices(&decks, models.of(None), &c, &at(day))?;
        let (c, r) = schedule::answer(&c, &ch, 3, 1000, &at(day))?;
        s.act("Answer", |a| a.answer(&c, &r))?;
        Ok(c)
    };
    // Here on day 2 and 5, in Anki on day 3 and 4.
    let here = answer(&mut s, "学校", 0, 5)?;
    let early = answer(&mut s, "食べる", 0, 2)?;
    let entry = |word: &str, day: i64, ivl| {
        let ms = NOW + day * crate::day::DAY;
        format!(
            "INSERT INTO revlog SELECT {ms}+c.ord,c.id,-1,3,{ivl},6,2500,3000,1 FROM cards c JOIN notes n ON n.id=c.nid
              WHERE instr(n.flds,'{word}') AND c.ord=0;
             UPDATE cards SET due=(SELECT due FROM cards ORDER BY id LIMIT 1)-10+{day}+{ivl},ivl={ivl},reps=reps+1,mod={ms}/1000
              WHERE ord=0 AND nid IN (SELECT id FROM notes WHERE instr(flds,'{word}'));"
        )
    };
    let sql = entry("食べる", 4, 17) + &entry("学校[", 3, 40);
    let r = place.import(
        &mut s,
        &changed(&place, "log.apkg", &sql)?,
        &Options::default(),
        6,
    )?;
    assert_eq!((r.reviews, r.unchanged), (2, 4));
    // Ours is the last answer: our date, but the memory knows all of them.
    let c = card(&s, "学校", 0)?;
    let log = Review::of_card(&s, c.id)?;
    assert_eq!(
        (log.len(), c.due_day, c.last_at),
        (7, here.due_day, here.last_at)
    );
    assert_eq!(c.memory, models.of(None).replay(&log)?);
    assert_ne!(c.memory, here.memory);
    // Anki's is: its date.
    let c = card(&s, "食べる", 0)?;
    assert_eq!((c.due_day, c.days), (Some(at(4).day + 17), 17.0));
    assert_ne!(c.memory, early.memory);
    let before = content(&s)?;
    let r = place.import(&mut s, &place.path("log.apkg"), &Options::default(), 6)?;
    assert_eq!((r.reviews, r.cards_updated, content(&s)?), (0, 0, before));
    Ok(())
}

#[test]
fn decks_and_note_types_that_changed() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    place.import(&mut s, &data("old.apkg"), &Options::default(), 0)?;
    // Renamed here: no second one next time.
    let mut d = Deck::all(&s)?
        .into_iter()
        .find(|d| d.name == "中文")
        .unwrap();
    d.name = "Chinese".into();
    s.act("Rename", |a| a.put_deck(d))?;
    // A role set by the user stays when Anki's note type gets a field more,
    // in the middle, and another name for one.
    let mut k = Kind::all(&s)?
        .into_iter()
        .find(|k| k.name == "Mining")
        .unwrap();
    k.roles[2] = Role::Hint;
    s.act("Roles", |a| a.put_kind(&k))?;
    let place_db = place.path("models.db");
    let mut p = zip::ZipArchive::new(std::fs::File::open(data("old.apkg"))?).unwrap();
    let mut bytes = vec![];
    p.by_name("collection.anki21")
        .unwrap()
        .read_to_end(&mut bytes)?;
    std::fs::write(&place_db, bytes)?;
    let c = Connection::open(&place_db)?;
    let models: String = c.query_row("SELECT models FROM col", [], |r| r.get(0))?;
    c.close().unwrap();
    let mut models: serde_json::Value = serde_json::from_str(&models)?;
    for m in models.as_object_mut().unwrap().values_mut() {
        if m["name"] == "Mining" {
            m["mod"] = 2_000_000_000.into();
            m["css"] = "new css".into();
            let f = m["flds"].as_array_mut().unwrap();
            f[1]["name"] = "Definition".into();
            let mut more = f[2].clone();
            (more["name"], more["id"]) = ("Reading".into(), 77.into());
            f.insert(1, more);
            f.iter_mut()
                .enumerate()
                .for_each(|(i, f)| f["ord"] = i.into());
        }
    }
    let sql = format!(
        "UPDATE col SET models='{}';
         UPDATE notes SET mod=mod+9,flds=replace(flds,char(31)||'to eat',char(31)||'たべる'||char(31)||'to eat') WHERE instr(flds,'食べる');
         UPDATE notes SET mod=mod+9,flds=replace(flds,char(31)||'school',char(31)||char(31)||'school') WHERE instr(flds,'学校[');",
        models.to_string().replace('\'', "''")
    );
    let r = place.import(
        &mut s,
        &changed(&place, "kinds.apkg", &sql)?,
        &Options::default(),
        0,
    )?;
    assert_eq!((r.updated, r.unchanged, r.cards_added), (1, 3, 0));
    assert_eq!(Deck::all(&s)?.len(), 3);
    let k = Kind::read(&s, k.id)?.unwrap();
    assert_eq!(k.fields, ["Word", "Definition", "Sentence", "Reading"]);
    assert_eq!(
        (k.roles[2], k.roles[3], k.css.as_str()),
        (Role::Hint, Role::Reading, "new css")
    );
    let n = Note::read(&s, card(&s, "食べる", 0)?.note)?.unwrap();
    assert_eq!(
        (n.fields[1].as_str(), n.fields[3].as_str()),
        ("to eat", "たべる")
    );
    // Back to Anki in Anki's order.
    let file = place.export(&mut s, "back.apkg", ALL, 0)?;
    let p = place.open(&file)?;
    let flds: String = p.db.query_row(
        "SELECT flds FROM notes WHERE instr(flds,'食べる')",
        [],
        |r| r.get(0),
    )?;
    assert!(flds.starts_with("食べる\u{1f}たべる\u{1f}to eat\u{1f}ご飯"));
    Ok(())
}

#[test]
fn out_and_in_again() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    place.import(&mut s, &data("whole.colpkg"), &Options::default(), 0)?;
    // One of our own, with a picture whose name another note uses too.
    let file = s.write(|a| media::put(a, &place.path("media"), "x", b"OTHER"))?;
    s.act("Add", |a| {
        let deck = a.add_deck("Mine :: own", None, Some(Lang::Zh))?.id;
        let kind = Kind {
            id: new_id(),
            name: "夜读".into(),
            cloze: false,
            fields: vec!["Word".into(), "Meaning".into(), "Picture".into()],
            roles: vec![Role::Word, Role::Meaning, Role::Picture],
            templates: vec![],
            css: String::new(),
            look: Default::default(),
            original: serde_json::Value::Null,
            changed: now_ms(),
        };
        a.put_kind(&kind)?;
        let mut n = Note::new(
            kind.id,
            Some(Lang::Zh),
            vec![
                "猫".into(),
                "cat".into(),
                "<img src=\"müll &amp; co.jpg\">".into(),
            ],
        );
        n.media.insert("müll & co.jpg".into(), file.hash.clone());
        let c = Card::new(n.id, 0, deck);
        a.put_note(n)?;
        a.put_card(&c)
    })?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let c = card(&s, "猫", 0)?;
    let ch = schedule::choices(&decks, models.of(None), &c, &at(0))?;
    let (c, r) = schedule::answer(&c, &ch, 1, 1000, &at(0))?;
    s.act("Answer", |a| a.answer(&c, &r))?;

    let before = content(&s)?;
    for (name, older) in [("a.colpkg", false), ("b.apkg", true)] {
        let file = place.export(&mut s, name, Out { older, ..ALL }, 0)?;
        // Into the same collection: nothing changes.
        let r = place.import(&mut s, &file, &Options::default(), 0)?;
        assert_eq!(
            (
                r.unchanged,
                r.added,
                r.reviews,
                r.cards_updated,
                r.conflicts.len()
            ),
            (5, 0, 0, 0, 0),
            "{name}"
        );
        assert_eq!(content(&s)?, before);
        // Into an empty one: the same cards.
        let (other, mut t) = (Place::new(), Store::in_memory()?);
        let r = other.import(&mut t, &file, &Options::default(), 0)?;
        assert_eq!((r.added, r.reviews, r.reviews_alone), (5, 20, 2));
        let c2 = card(&t, "猫", 0)?;
        assert_eq!(
            (c2.due_day, c2.due_at.map(|a| a / 1000)),
            (c.due_day, c.due_at.map(|a| a / 1000))
        );
        let n = Note::read(&t, c2.note)?.unwrap();
        let picture =
            media::file(&t, &other.path("media"), n.media.values().next().unwrap())?.unwrap();
        assert_eq!(std::fs::read(picture)?, b"OTHER");
        let n = Note::read(&t, card(&t, "学校", 0)?.note)?.unwrap();
        let picture = media::file(&t, &other.path("media"), &n.media["müll & co.jpg"])?.unwrap();
        assert_eq!(std::fs::read(picture)?, b"JPG1");
        // The rest is equal word for word.
        let mine = |c: Vec<String>| {
            c.into_iter()
                .filter(|l| !l.contains('猫'))
                .collect::<Vec<_>>()
        };
        assert_eq!(mine(content(&t)?), mine(before.clone()));
    }
    // One deck, without dates.
    let core = Deck::all(&s)?
        .into_iter()
        .find(|d| d.name == "日本語")
        .unwrap();
    let o = Out {
        decks: Some(Deck::within(&s, core.id)?.into_iter().collect()),
        cards: None,
        schedule: false,
        media: false,
        older: false,
    };
    let file = place.export(&mut s, "c.apkg", o, 0)?;
    let look = import::look(&s, &place.open(&file)?, &offset)?;
    assert_eq!(
        (look.notes, look.cards, look.reviews, look.media),
        (2, 4, 0, 0)
    );
    assert_eq!(look.decks[0].path, ["日本語", "Core"]);

    // Selected cards only: one card of a note, with its reviews and media,
    // without deleted cards' reviews or other decks.
    let one = card(&s, "猫", 0)?;
    let o = Out {
        decks: None,
        cards: Some(std::collections::HashSet::from([one.id])),
        schedule: true,
        media: true,
        older: false,
    };
    let file = place.export(&mut s, "d.apkg", o, 0)?;
    let look = import::look(&s, &place.open(&file)?, &offset)?;
    assert_eq!(
        (
            look.notes,
            look.cards,
            look.reviews,
            look.reviews_alone,
            look.media
        ),
        (1, 1, 1, 0, 1)
    );
    assert_eq!(look.decks.len(), 1);
    assert_eq!(look.decks[0].path, ["Mine : own"]);
    Ok(())
}

/// Cards made in one millisecond get other ids in the file, which can be those
/// of their neighbours.
#[test]
fn cards_of_one_moment_come_back_as_themselves() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    let ms = at(0).now - 1000;
    s.act("Add", |a| {
        let deck = a.add_deck("Mine", None, Some(Lang::Zh))?.id;
        let kind = crate::own::Own::Gaps.kind();
        let kind = Kind {
            id: new_id(),
            name: "Gaps".into(),
            ..kind
        };
        a.put_kind(&kind)?;
        for (text, cards) in [
            ("{{c1::早}}", &[0][..]),
            ("{{c1::忘掉}} {{c2::事}}", &[0, 1]),
        ] {
            let mut fields = vec![String::new(); kind.fields.len()];
            fields[0] = text.into();
            let n = Note::new(kind.id, Some(Lang::Zh), fields);
            let note = n.id;
            a.put_note(n)?;
            for &ord in cards {
                let id = id_at(ms + i64::from(ord));
                a.put_card(&Card {
                    id,
                    place: id,
                    ..Card::new(note, ord, deck)
                })?;
            }
        }
        Ok(())
    })?;
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let c = card(&s, "忘掉", 1)?;
    let ch = schedule::choices(&decks, models.of(None), &c, &at(0))?;
    let (c, r) = schedule::answer(&c, &ch, 2, 1000, &at(0))?;
    s.act("Answer", |a| a.answer(&c, &r))?;
    let before = content(&s)?;
    let file = place.export(&mut s, "a.apkg", ALL, 0)?;
    let r = place.import(&mut s, &file, &Options::default(), 0)?;
    assert_eq!((r.unchanged, r.cards_added, r.cards_updated), (2, 0, 0));
    assert_eq!(content(&s)?, before);
    Ok(())
}

#[test]
fn stopping_leaves_nothing() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    let p = place.open(&data("new.apkg"))?;
    for stop in 0..6 {
        let mut n = 0;
        let r = import::import(
            &mut s,
            &p,
            &Options::default(),
            &at(0),
            &offset,
            &mut |_, _, _| {
                n += 1;
                n <= stop
            },
        );
        assert!(matches!(r, Err(Error::Cancelled)), "{stop} {r:?}");
        let notes: u32 = s.query_row("SELECT count(*) FROM notes", [], |r| r.get(0))?;
        assert_eq!((notes, s.undoable()?), (0, None));
    }
    sample::fill(
        &mut s,
        sample::Size {
            cards: 50,
            reviews: 200,
            media: 0,
        },
        None,
        NOW,
    )?;
    let r = export::export(
        &mut s,
        &place.path("x.apkg"),
        &place.path("scratch"),
        &place.path("media"),
        &ALL,
        &at(0),
        &offset,
        &mut |s, _, _| s != crate::anki::Stage::Packing,
    );
    assert!(matches!(r, Err(Error::Cancelled)));
    drop(p);
    let left: Vec<_> = std::fs::read_dir(place.0.path())?
        .chain(std::fs::read_dir(place.path("scratch"))?)
        .map(|f| f.unwrap().file_name())
        .filter(|f| f != "scratch")
        .collect();
    assert!(left.is_empty(), "{left:?}");
    Ok(())
}

#[test]
fn media_goes_on_after_a_restart() -> Result<()> {
    let (place, mut s) = (Place::new(), Store::in_memory()?);
    let file = data("new.apkg");
    let mut p = place.open(&file)?;
    import::import(
        &mut s,
        &p,
        &Options::default(),
        &at(0),
        &offset,
        &mut |_, _, _| true,
    )?;
    let from = Origin::File(file);
    import::begin_media(&mut s, &from)?;
    let stop = import::media(
        &mut s,
        &mut p,
        &place.path("media"),
        &offset,
        &mut |_, done, _| done < 1,
    );
    assert!(matches!(stop, Err(Error::Cancelled)));
    assert_eq!(import::unfinished_media(&s)?, Some(from));
    let r = import::media(
        &mut s,
        &mut p,
        &place.path("media"),
        &offset,
        &mut |_, _, _| true,
    )?;
    assert_eq!((r.files, import::unfinished_media(&s)?), (3, None));
    Ok(())
}

fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
    let mut out = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let how = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        out.start_file(*name, how).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap();
}

#[test]
fn hostile_and_broken_files() -> Result<()> {
    let place = Place::new();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(data("old.apkg"))?).unwrap();
    let mut db = vec![];
    zip.by_name("collection.anki21")
        .unwrap()
        .read_to_end(&mut db)?;
    let file = place.path("bad.apkg");
    let says = |files: &[(&str, &[u8])]| {
        zip_of(&file, files);
        place.open(&file).map(|_| ()).unwrap_err().to_string()
    };
    assert!(says(&[("x", b"1")]).contains("no cards"));
    assert!(says(&[("meta", &[8, 4]), ("collection.anki2", &db)]).contains("newer Anki"));
    assert!(says(&[("collection.anki2", b"nothing")]).contains("damaged"));
    assert!(says(&[("collection.anki2", &db), ("media", b"{\"0\":")]).contains("unreadable"));
    // Compressed to almost nothing.
    let zeros = vec![0; 80 << 20];
    assert!(says(&[("collection.anki2", &zeros)]).contains("too large"));
    let bomb = zstd::encode_all(&vec![0u8; 80 << 20][..], 3)?;
    assert!(says(&[("meta", &[8, 3]), ("collection.anki21b", &bomb)]).contains("too large"));
    // A view instead of a table.
    let path = place.path("view.db");
    std::fs::write(&path, &db)?;
    let c = Connection::open(&path)?;
    c.execute_batch("DROP TABLE revlog; CREATE VIEW revlog AS WITH RECURSIVE t(id) AS (SELECT 1 UNION ALL SELECT id+1 FROM t) SELECT * FROM t;")?;
    c.close().unwrap();
    assert!(says(&[("collection.anki2", &std::fs::read(&path)?)]).contains("no cards"));

    // Cut off anywhere: an error, never a crash, and nothing is left behind.
    let whole = std::fs::read(data("new.apkg"))?;
    for n in (0..whole.len()).step_by(whole.len() / 60) {
        std::fs::write(&file, &whole[..n])?;
        assert!(place.open(&file).is_err());
    }
    // Damaged inside: an error or what can still be read.
    let mut dice = 88_172_645_463_325_252u64;
    for _ in 0..150 {
        let mut bytes = whole.clone();
        for _ in 0..4 {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            let at = dice as usize % bytes.len();
            bytes[at] = (dice >> 40) as u8;
        }
        std::fs::write(&file, &bytes)?;
        let mut s = Store::in_memory()?;
        if let Ok(p) = place.open(&file) {
            let _ = import::look(&s, &p, &offset);
            let _ = import::import(
                &mut s,
                &p,
                &Options::default(),
                &at(0),
                &offset,
                &mut |_, _, _| true,
            );
        }
    }
    assert_eq!(std::fs::read_dir(place.path("scratch"))?.count(), 0);

    // Names that would lead elsewhere are only names.
    let list = br#"{"0":"../../evil.txt","1":"C:\\evil.txt","collection.anki2":"a b.mp3","2":"m\u00fcll & co.jpg"}"#;
    zip_of(
        &file,
        &[
            ("collection.anki2", &db),
            ("media", list),
            ("0", b"EVIL"),
            ("1", b"EVIL"),
            ("2", b"JPG"),
        ],
    );
    let mut p = place.open(&file)?;
    assert_eq!(p.media("a b.mp3")?, None);
    assert_eq!(p.media("müll & co.jpg")?.unwrap(), b"JPG");
    let mut s = Store::in_memory()?;
    import::import(
        &mut s,
        &p,
        &Options::default(),
        &at(0),
        &offset,
        &mut |_, _, _| true,
    )?;
    import::media(
        &mut s,
        &mut p,
        &place.path("media"),
        &offset,
        &mut |_, _, _| true,
    )?;
    assert_eq!(media::total(&s)?.0, 1);
    // From a folder too.
    let folder = place.path("collection.media");
    std::fs::create_dir_all(folder.join("sub"))?;
    std::fs::write(folder.join("ok.jpg"), b"1")?;
    std::fs::write(place.path("secret.txt"), b"1")?;
    let copy = place.path("copy.db");
    std::fs::write(&copy, &db)?;
    let p = Package::collection(&copy, &folder)?;
    let there: Vec<bool> = ["ok.jpg", "../secret.txt", "sub", "..", "", "sub/../ok.jpg"]
        .iter()
        .map(|n| p.media_size(n).is_some())
        .collect();
    assert_eq!(there, [true, false, false, false, false, false]);
    Ok(())
}

#[test]
fn schema_fourteen_and_the_old_scheduler() -> Result<()> {
    // Between the versions: settings in a table, note types and decks not yet.
    let place = Place::new();
    let sql = "UPDATE col SET ver=14; CREATE TABLE config(KEY text NOT NULL PRIMARY KEY, usn integer, mtime_secs integer, val blob) without rowid;
               INSERT INTO config VALUES('creationOffset',0,0,CAST('-60' AS BLOB)),('schedVer',0,0,CAST('1' AS BLOB)); UPDATE col SET conf='';";
    let file = changed(&place, "14.apkg", sql)?;
    let mut s = Store::in_memory()?;
    let r = place.import(&mut s, &file, &Options::default(), 0)?;
    assert_eq!((r.added, r.cards_added), (4, 7));
    let c = card(&s, "学校", 0)?;
    assert_eq!(c.due_day, Some(at(0).day + 10));
    // There Good was 2 for a new card, and 3 was Easy. A repeat had all four.
    let ratings: Vec<u8> = Review::of_card(&s, c.id)?
        .iter()
        .map(|r| r.rating)
        .collect();
    assert_eq!(ratings, [1, 4, 4, 3, 3]);
    Ok(())
}

#[test]
fn import_adopts_anki_rollover_and_preserves_streak() -> Result<()> {
    let place = Place::new();
    // Day 20_000..20_002 in UTC+1 (offset = +60 min).
    // Review 1: Day 20_000 at 12:00 local.
    // Review 2: Day 20_002 at 05:00 local (Day 20_001 under 06:00 rollover, Day 20_002 under 04:00).
    // Review 3: Day 20_002 at 12:00 local.
    let local_ms = |day: i64, hour: i64| day * crate::day::DAY + (hour - 1) * 3_600_000;
    let r1 = local_ms(20_000, 12);
    let r2 = local_ms(20_002, 5);
    let r3 = local_ms(20_002, 12);
    let sql = format!(
        "UPDATE col SET ver=14, conf='';
         CREATE TABLE config(KEY text NOT NULL PRIMARY KEY, usn integer, mtime_secs integer, val blob) without rowid;
         INSERT INTO config VALUES('creationOffset',0,0,CAST('-60' AS BLOB)),('rollover',0,0,CAST('6' AS BLOB));
         DELETE FROM revlog;
         INSERT INTO revlog VALUES
           ({r1}, 1700000101000, 0, 3, 1, 0, 2500, 1000, 0),
           ({r2}, 1700000101000, 0, 3, 2, 1, 2500, 1000, 1),
           ({r3}, 1700000101000, 0, 3, 5, 2, 2500, 1000, 1);"
    );
    let file = changed(&place, "rollover6.apkg", &sql)?;
    let mut s = Store::in_memory()?;
    place.import(&mut s, &file, &Options::default(), 0)?;
    assert_eq!(crate::rules::Rules::read(&s)?.day_starts, 360);
    let days: Vec<i32> = s
        .prepare("SELECT day FROM reviews ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(days, [20_000, 20_001, 20_002]);
    assert_eq!(crate::today::streaks(&s, 20_002)?, (3, 3));

    // Legacy `col.conf` rollover also works, and an explicit user `day_starts` is respected.
    let conf_sql = format!(
        "UPDATE col SET conf=json_set(conf,'$.rollover',6);
         DELETE FROM revlog;
         INSERT INTO revlog VALUES
           ({r1}, 1700000101000, 0, 3, 1, 0, 2500, 1000, 0),
           ({r2}, 1700000101000, 0, 3, 2, 1, 2500, 1000, 1);"
    );
    let legacy = changed(&place, "legacy6.apkg", &conf_sql)?;
    let mut s2 = Store::in_memory()?;
    s2.quietly(|act| {
        let mut r = crate::rules::Rules::read(act)?;
        r.day_starts = 180; // 03:00 explicitly chosen by user
        r.save(act)
    })?;
    place.import(&mut s2, &legacy, &Options::default(), 0)?;
    assert_eq!(crate::rules::Rules::read(&s2)?.day_starts, 180);

    // A shared deck with no review log must not overwrite default `day_starts`.
    let empty_log = changed(
        &place,
        "shared6.apkg",
        "UPDATE col SET conf=json_set(conf,'$.rollover',6); DELETE FROM revlog;",
    )?;
    let mut s3 = Store::in_memory()?;
    place.import(&mut s3, &empty_log, &Options::default(), 0)?;
    assert_eq!(crate::rules::Rules::read(&s3)?.day_starts, 240);
    Ok(())
}

#[test]
fn names_in_fields() {
    let names = |f: &str| media::names(f);
    assert_eq!(
        names(r#"<img alt="a>b" src="x y.png"/><IMG SRC=z.jpg>[sound:a&amp;b.mp3]"#),
        ["a&b.mp3", "x y.png", "z.jpg"]
    );
    assert_eq!(
        names(
            "<img src='https://a.b/c.png'><img src=\"data:image/png;base64,AA\"><a href='x.png'>"
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        names("[sound:x <img <img src= <img src=\"open"),
        ["<img", "open"]
    );
    assert_eq!(media::unquoted("a%20b%C3%BC").as_deref(), Some("a bü"));
    assert_eq!(
        (media::unquoted("100%"), media::unquoted("%FF")),
        (None, None)
    );
}

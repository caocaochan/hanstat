//! Making cards and changing them, against a database on a disk.
use crate::anki::{export, import, package::Package};
use crate::card::{Block, Drawn, Place, plain};
use crate::day::Today;
use crate::desk::{Desk, Places};
use crate::edit::{Draft, cards, make_gap, tag, tags};
use crate::make::{self, Goes, Word};
use crate::own::{ALL, Own};
use crate::store::*;
use crate::study::{Step, Study, What};
use crate::{Result, card, media, undo};
use hanstat_reading_core::anki_template::{AnkiCardData, AnkiGlossEntry, AnkiSentenceCloze};
use hanstat_reading_core::lang::Lang;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

struct Room {
    desk: Arc<Desk>,
    dir: tempfile::TempDir,
}

fn room() -> Result<Room> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::open(Places::within(dir.path()), Arc::new(|_| 0))?;
    Ok(Room { desk, dir })
}

fn picture(wide: u32, high: u32) -> Vec<u8> {
    let mut png = vec![];
    let picture = image::RgbImage::from_fn(wide, high, |x, y| {
        // Noise, which no format makes small.
        let n = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761);
        image::Rgb([(n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8])
    });
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn looked_up() -> AnkiCardData {
    AnkiCardData {
        headword: "忘掉".into(),
        book_word: "忘掉".into(),
        reading: "wàngdiào".into(),
        lang: Lang::Zh,
        glossaries: vec![AnkiGlossEntry {
            dict_title: "CC-CEDICT".into(),
            plain_lines: vec!["to forget".into(), "to put out of one's mind".into()],
            ..Default::default()
        }],
        cloze: AnkiSentenceCloze {
            prefix: "一口下去，".into(),
            body: "忘掉".into(),
            suffix: "一件烦心事。".into(),
            ..Default::default()
        },
        book_title: "猫巷夜话".into(),
        ..Default::default()
    }
}

fn set(d: &mut Draft, name: &str, text: &str) {
    let of = d.fields.iter_mut().find(|f| f.name == name);
    of.unwrap_or_else(|| panic!("{name}")).text = text.into();
}

fn drawn(room: &Room, card: i64) -> Result<Drawn> {
    let media = room.desk.places.media.clone();
    room.desk.read(move |db| {
        let card = Card::read(db, card)?.unwrap();
        let note = Note::read(db, card.note)?.unwrap();
        let kind = Kind::read(db, note.kind)?.unwrap();
        card::draw(db, &media, &kind, &note, card.ord, &Place::default())
    })
}

fn words(blocks: &[Block]) -> String {
    let mut out = String::new();
    let line = |l: &card::Line| l.spans.iter().map(|s| s.text.as_str()).collect::<String>() + "|";
    for b in blocks {
        match b {
            Block::Word { lines, reading, .. } => {
                out.extend(reading.iter().map(|t| t.text.as_str()));
                out.extend(lines.iter().map(line));
            }
            Block::Text { lines, .. } => out.extend(lines.iter().map(line)),
            Block::Split { blocks, pictures } => {
                out += &words(blocks);
                out += &format!("[{} pictures]", pictures.len());
            }
            Block::Pictures { pictures } => {
                out += &format!(
                    "[{} pictures {} masks]",
                    pictures.len(),
                    pictures[0].masks.len()
                );
            }
            Block::Folds { folds } => out.extend(folds.iter().map(|f| format!("({})", f.title))),
            Block::Type => out += "[type]",
            Block::Rule => out += "—",
            _ => out += "?",
        }
    }
    out
}

#[test]
fn a_word_from_a_book_in_one_press() -> Result<()> {
    let room = room()?;
    let word = Word {
        data: looked_up(),
        source: Some(Source {
            book: "b1".into(),
            chapter: 11,
            offset: 420,
            sentence: "一口下去，忘掉一件烦心事。".into(),
        }),
        picture: Some(room.desk.take(None, picture(40, 30))?),
        word_audio: Some(room.desk.take(Some("w.mp3"), b"ID3 word".to_vec())?),
        sentence_audio: Some(room.desk.take(Some("s.ogg"), b"OggS sentence".to_vec())?),
        tags: make::book_tags("猫巷 夜话", Some(11)),
    };
    let draft = word.draft(&room.desk.places.media);
    let made = room.desk.add(draft)?;
    assert_eq!(made.added.len(), 1);
    let note = made.note;
    let (note, deck) = room.desk.read(move |db| {
        let card = &Card::of_note(db, note)?[0];
        let deck = Deck::read(db, card.deck)?.unwrap();
        let above = Deck::read(db, deck.parent.unwrap())?.unwrap();
        Ok((
            Note::read(db, note)?.unwrap(),
            format!("{}::{}", above.name, deck.name),
        ))
    })?;
    assert_eq!(deck, "中文::Words from books");
    assert_eq!(note.tags, ["猫巷-夜话", "chapter-12"]);
    assert_eq!(note.media.len(), 3);
    assert_eq!(note.source, word.source);
    assert_eq!(note.fields[4], "一口下去，<b>忘掉</b>一件烦心事。");
    let d = drawn(&room, made.added[0])?;
    assert_eq!(words(&d.question), "忘掉|");
    assert_eq!(
        words(&d.answer),
        "wàngdiào忘掉|—to forget|to put out of one's mind|一口下去，忘掉一件烦心事。|[1 pictures]猫巷夜话|"
    );
    assert_eq!((d.sounds.len(), d.guessed), (2, false));

    // The popup knows it, also by its other form; and forgets it again.
    let find = |lang, words: &[&str]| {
        let words = words.iter().map(|w| (*w).to_owned()).collect();
        room.desk.with_word(lang, words)
    };
    assert_eq!(find(Some(Lang::Zh), &["忘", "忘掉"])?, [made.note]);
    assert_eq!(find(Some(Lang::Ja), &["忘掉"])?, [0i64; 0]);
    assert_eq!(find(None, &["忘", "掉", "忘掉了"])?, [0i64; 0]);
    room.desk.take_back(made.note)?;
    assert_eq!(find(None, &["忘掉"])?, [0i64; 0]);
    // The next one goes to the same deck.
    room.desk.add(word.draft(&room.desk.places.media))?;
    assert_eq!(room.desk.read(|db| Ok(Deck::all(db)?.len()))?, 2);
    Ok(())
}

#[test]
fn every_type_asks_and_answers() -> Result<()> {
    let room = room()?;
    let deck = room
        .desk
        .write(|s| s.act("", |a| Ok(a.add_deck("D", None, Some(Lang::Zh))?.id)))?;
    // Both ways, typed.
    let mut d = Draft::new(Own::Word, Some(deck), None);
    assert_eq!(d.missing(), Some("Write a word first"));
    d.fill(&looked_up());
    set(&mut d, "Sentence", "");
    (d.reverse, d.typed) = (Some(true), Some(true));
    let made = room.desk.add(d)?;
    let [a, b] = made.added[..] else { panic!() };
    let (a, b) = (drawn(&room, a)?, drawn(&room, b)?);
    assert_eq!(
        (words(&a.question), a.expects, a.loose),
        ("忘掉|[type]".into(), Some("wàngdiào".into()), true)
    );
    assert_eq!(
        words(&b.question),
        "to forget|to put out of one's mind|[type]"
    );
    assert_eq!((b.expects, b.loose), (Some("忘掉".into()), false));
    assert!(words(&b.answer).starts_with("wàngdiào忘掉|[type]—to forget|"));

    let mut d = Draft::new(Own::Sides, Some(deck), None);
    set(&mut d, "Front", "Capital of France?\nIt has a <tower>.");
    assert_eq!(d.missing(), Some("Write the back first"));
    set(&mut d, "Back", "Paris");
    let made = room.desk.add(d)?;
    let card = drawn(&room, made.added[0])?;
    assert_eq!(
        words(&card.question),
        "Capital of France?|It has a <tower>.|"
    );
    assert!(
        words(&card.answer).ends_with("Paris|"),
        "{}",
        words(&card.answer)
    );
    // The other way round later, and not after all.
    let mut d = room.desk.draft(made.note)?;
    d.reverse = Some(true);
    assert_eq!(room.desk.save(d.clone())?.added.len(), 1);
    d.reverse = Some(false);
    assert_eq!(room.desk.save(d)?.removed.len(), 1);

    let mut d = Draft::new(Own::Gaps, Some(deck), None);
    set(&mut d, "Text", "一口下去，忘掉一件烦心事。");
    assert_eq!(d.missing(), Some("Select a word and make it a cloze"));
    let (text, cursor) = make_gap("一口下去，忘掉一件烦心事。", 15, 21, false);
    assert_eq!(
        (text.as_str(), &text[cursor..]),
        ("一口下去，{{c1::忘掉}}一件烦心事。", "一件烦心事。")
    );
    let (text, _) = make_gap(&text, 0, 6, false);
    assert_eq!(text, "{{c2::一口}}下去，{{c1::忘掉}}一件烦心事。");
    set(&mut d, "Text", &text);
    let made = room.desk.add(d)?;
    assert_eq!(made.added.len(), 2);
    assert_eq!(
        words(&drawn(&room, made.added[0])?.question),
        "一口下去，[…]一件烦心事。|"
    );
    // A gap goes, and with it its card.
    let mut d = room.desk.draft(made.note)?;
    set(&mut d, "Text", "一口下去，{{c1::忘掉}}一件烦心事。");
    assert_eq!(room.desk.save(d.clone())?.removed, made.added[1..]);
    set(&mut d, "Text", "一口下去");
    assert!(room.desk.save(d).is_err());

    let mut d = Draft::new(Own::Picture, Some(deck), None);
    let (name, stored) = room
        .desk
        .take(Some("C:\\x\\ma[p]: 1.PNG"), picture(64, 40))?;
    assert_eq!(name, "map 1.png");
    let at = d.takes(None, false).unwrap();
    d.give(at, &name, &stored, &room.desk.places.media, true);
    set(&mut d, "Header", "What is this?");
    assert_eq!(d.missing(), Some("Cover a part of the picture first"));
    let mut covers = crate::edit::covers::Drawing::new("", 1.6);
    for x in [0.1, 0.5] {
        covers.press(x, 0.1, 0.02);
        covers.drag(x + 0.2, 0.3);
        covers.release();
    }
    d.covers = Some(covers.field());
    let made = room.desk.add(d)?;
    let card = drawn(&room, made.added[1])?;
    assert_eq!(made.added.len(), 2);
    assert_eq!(words(&card.question), "What is this?|[1 pictures 2 masks]");
    assert_eq!(room.desk.draft(made.note)?.covers, Some(covers.field()));
    Ok(())
}

#[test]
fn a_deck_from_anki_keeps_what_it_has() -> Result<()> {
    let room = room()?;
    let html = "<div class=\"yomitan-glossary\"><ol><li data-dictionary=\"X\"><i>(n)</i> <b>cat</b></li></ol></div>";
    let (note, cards) = room.desk.write(move |s| {
        s.act("", |a| {
            let kind = Kind {
                id: new_id(),
                name: "Lapis".into(),
                cloze: false,
                fields: [
                    "Expression",
                    "MainDefinition",
                    "Sentence",
                    "Picture",
                    "MiscInfo",
                    "Odd",
                ]
                .map(String::from)
                .into(),
                roles: vec![
                    Role::Word,
                    Role::Meaning,
                    Role::Sentence,
                    Role::Picture,
                    Role::Notes,
                    Role::Other,
                ],
                templates: vec![
                    Template {
                        name: "A".into(),
                        question: "{{Expression}}".into(),
                        answer: String::new(),
                    },
                    Template {
                        name: "B".into(),
                        question: "{{#Odd}}{{Sentence}}{{/Odd}}".into(),
                        answer: String::new(),
                    },
                ],
                css: String::new(),
                look: Look::Auto,
                original: serde_json::Value::Null,
                changed: 0,
            };
            a.put_kind(&kind)?;
            let deck = a.add_deck("D", None, None)?.id;
            let fields = ["猫", html, "<b>猫</b>が好き", "", "a book", ""];
            let note = Note::new(kind.id, Some(Lang::Ja), fields.map(String::from).into());
            a.put_note(note.clone())?;
            a.put_card(&Card::new(note.id, 0, deck))?;
            Ok((note.id, cards(&kind, &note)))
        })
    })?;
    assert_eq!(cards, [0]);
    let mut d = room.desk.draft(note)?;
    let labels: Vec<_> = d
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.text.as_str()))
        .collect();
    assert_eq!(
        labels[..4],
        [
            ("Word", "猫"),
            ("Meaning", "(n) cat"),
            ("Sentence", "猫が好き"),
            ("Misc info", "a book")
        ]
    );
    // Nothing changed: nothing is written.
    let before = room
        .desk
        .read(move |db| Ok(Note::read(db, note)?.unwrap()))?;
    room.desk.save(d.clone())?;
    let after = room
        .desk
        .read(move |db| Ok(Note::read(db, note)?.unwrap()))?;
    assert_eq!(before.fields, after.fields);
    assert_eq!(before.times, after.times);
    set(&mut d, "MainDefinition", "(n) a cat");
    set(&mut d, "Odd", "x");
    let (name, stored) = room.desk.take(None, picture(8, 8))?;
    let focus = d.fields.iter().position(|f| f.role == Role::Meaning);
    assert_eq!(d.takes(focus, false), focus);
    let at = d.takes(Some(0), false).unwrap();
    d.give(at, &name, &stored, &room.desk.places.media, false);
    // The second template has a question now.
    assert_eq!(room.desk.save(d)?.added.len(), 1);
    let after = room
        .desk
        .read(move |db| Ok(Note::read(db, note)?.unwrap()))?;
    assert_eq!(
        after.fields[1],
        html.replace("<b>cat", "<b>a cat")
            .replace("</i> <b>a cat", "</i> a <b>cat")
    );
    assert_eq!(after.fields[3], format!("<img src=\"{name}\">"));
    assert_eq!(after.media.len(), 1);
    // Only what was changed has a new time.
    assert!(after.times.len() <= 5, "{:?}", after.times);
    room.desk.write(|s| s.undo())?;
    let back = room.desk.read(move |db| {
        Ok((
            Note::read(db, note)?.unwrap(),
            Card::of_note(db, note)?.len(),
        ))
    })?;
    assert_eq!((back.0.fields, back.1), (before.fields, 1));
    Ok(())
}

#[test]
fn a_card_is_changed_while_it_is_studied() -> Result<()> {
    let room = room()?;
    for n in 0..3 {
        let mut d = Draft::new(Own::Sides, None, Some(Lang::Zh));
        set(&mut d, "Front", &format!("front {n}"));
        set(&mut d, "Back", "back");
        room.desk.add(d)?;
    }
    let (tx, news) = channel();
    let study = Study::start(&room.desk, What::All, move || {
        let _ = tx.send(());
    });
    let wait = |want: &dyn Fn(&crate::study::View) -> bool| {
        while !want(&study.view()) {
            news.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    };
    let front = |v: &crate::study::View| match &v.step {
        Step::Card(s) => words(&s.drawn.question),
        _ => String::new(),
    };
    wait(&|v| !front(v).is_empty());
    let Step::Card(shown) = study.view().step else {
        panic!()
    };
    let mut d = room.desk.draft(shown.card.note)?;
    set(&mut d, "Front", "changed");
    d.reverse = Some(true);
    study.edit(d);
    assert_eq!(study.view().undo, Some("Edit card"));
    wait(&|v| front(v) == "changed|");
    // The same card, and answering it still works.
    let Step::Card(now) = study.view().step else {
        panic!()
    };
    assert_eq!((now.turn, now.card.id), (shown.turn, shown.card.id));
    assert_eq!(study.undo(), Some("Edit card"));
    wait(&|v| front(v) == words(&shown.drawn.question));
    study.answer(3);
    wait(&|v| matches!(&v.step, Step::Card(s) if s.turn > shown.turn));
    room.desk.flush();
    let note = shown.card.note;
    let now = room.desk.read(move |db| {
        let note = Note::read(db, note)?.unwrap();
        Ok((plain(&note.fields[0]), Card::of_note(db, note.id)?.len()))
    })?;
    assert!(now.0.starts_with("front") && now.1 == 1, "{now:?}");
    Ok(())
}

#[test]
fn our_types_go_to_anki_and_come_back() -> Result<()> {
    let room = room()?;
    for own in ALL {
        let mut d = Draft::new(own, None, Some(Lang::Zh));
        match own {
            Own::Word | Own::Write => d.fill(&looked_up()),
            Own::Sides => {
                set(&mut d, "Front", "a & b");
                set(&mut d, "Back", "c");
            }
            Own::Gaps => set(&mut d, "Text", "{{c1::忘掉}} {{c3::事}}"),
            Own::Picture => {
                let (name, stored) = room.desk.take(None, picture(16, 16))?;
                d.give(
                    d.takes(None, false).unwrap(),
                    &name,
                    &stored,
                    &room.desk.places.media,
                    true,
                );
                d.covers = Some(
                    "{{c1::image-occlusion:rect:left=0.1:top=0.1:width=0.2:height=0.1:oi=1}}<br>"
                        .into(),
                );
            }
        }
        (d.reverse, d.typed) = (d.reverse.map(|_| true), d.typed.map(|_| true));
        room.desk.add(d)?;
    }
    let (file, dir) = (room.dir.path().join("x.apkg"), room.dir.path().to_owned());
    let (to, media) = (file.clone(), room.desk.places.media.clone());
    let today = Today::new(now_ms(), 4, |_| 0);
    let o = export::Options {
        decks: None,
        cards: None,
        schedule: true,
        media: true,
        older: false,
    };
    room.desk.write(move |s| {
        let report = export::export(s, &to, &dir, &media, &o, &today, &|_| 0, &mut |_, _, _| {
            true
        })?;
        assert_eq!((report.notes, report.cards), (5, 8));
        Ok(())
    })?;
    // Into an empty collection: the same types, with their roles.
    let mut other = Store::in_memory()?;
    let package = Package::open(&file, room.dir.path())?;
    import::import(
        &mut other,
        &package,
        &import::Options::default(),
        &today,
        &|_| 0,
        &mut |_, _, _| true,
    )?;
    for kind in Kind::all(&other)? {
        let own = Own::of(kind.id)
            .unwrap_or_else(|| panic!("{}", kind.name))
            .kind();
        assert_eq!(
            (kind.fields, kind.roles, kind.cloze),
            (own.fields, own.roles, own.cloze)
        );
        assert_eq!(kind.templates, own.templates);
    }
    assert_eq!(Kind::all(&other)?.len(), ALL.len());
    // Back to where they are from: nothing new.
    let package = Package::open(&file, room.dir.path())?;
    let again = room.desk.write(move |s| {
        import::import(
            s,
            &package,
            &import::Options::default(),
            &today,
            &|_| 0,
            &mut |_, _, _| true,
        )
    })?;
    assert_eq!((again.added, again.unchanged), (0, ALL.len() as u32));
    Ok(())
}

#[test]
fn files_the_user_gives() -> Result<()> {
    let room = room()?;
    let take = |name: Option<&str>, bytes: &[u8]| room.desk.take(name, bytes.to_vec());
    assert!(take(Some("a.exe"), b"MZ\x90\0").is_err());
    assert!(take(Some("a.png"), b"<html>").is_err());
    // By what it is, not by what it is called.
    assert_eq!(take(Some("a.png"), b"ID3..")?.0, "a.mp3");
    assert_eq!(take(Some("a.opus"), b"OggS..")?.0, "a.opus");
    assert_eq!(
        take(Some("..\\..\\.jpg"), b"\xff\xd8\xff..")?.1.ending,
        "jpg"
    );
    // A large screenshot gets smaller, a file stays what it is.
    let large = picture(2400, 1000);
    let (name, stored) = take(None, &large)?;
    assert!(
        name.starts_with("yedu-") && name.ends_with(".jpg"),
        "{name}"
    );
    let size = imagesize::size(stored.path(&room.desk.places.media)).unwrap();
    assert_eq!((size.width, size.height), (1600, 667));
    assert_eq!(take(Some("a.png"), &large)?.1.size, large.len() as u64);
    // Taken and not used: found as such.
    room.desk.flush();
    assert_eq!(
        room.desk
            .read(|db| Ok(media::unused(db, i64::MAX)?.len()))?,
        5
    );
    Ok(())
}

#[test]
fn small_things() {
    assert_eq!(tags(" a，b, c  a::b a"), ["a", "b", "c", "a::b"]);
    assert_eq!(tag(" 猫巷 夜话, 1 "), "猫巷-夜话-1");
    assert_eq!(Goes::now(None, true, true), None);
    assert_eq!(Goes::now(Some(Goes::Both), true, false), Some(Goes::Yedu));
    assert_eq!(Goes::now(Some(Goes::Yedu), false, true), Some(Goes::Anki));
    let (text, at) = make_gap("a b ", 2, 4, true);
    assert_eq!((text.as_str(), at), ("a {{c1::b}} ", 11));
    assert_eq!(make_gap("", 0, 0, false), ("{{c1::}}".into(), 6));
    assert_eq!(undo::KEPT, 50);
}

#[test]
fn the_script_knows_better_than_the_deck() {
    let of = crate::edit::word_lang;
    assert_eq!(of("忘掉", Some(Lang::En)), Some(Lang::Zh));
    assert_eq!(of("忘却", Some(Lang::Ja)), Some(Lang::Ja));
    assert_eq!(of("食べる", Some(Lang::Zh)), Some(Lang::Ja));
    assert_eq!(of("pain", Some(Lang::Fr)), Some(Lang::Fr));
    assert_eq!(of("pain", None), None);
}

#[test]
fn a_voice_is_not_called_by_its_number() {
    use crate::media::shown_name;
    for (file, shown) in [
        ("hanstat_00a1b2c3d4e5f607.mp3", "Read-aloud voice"),
        ("hanstat_sys_00a1b2c3d4e5f607.opus", "Read-aloud voice"),
        ("hanstat_theme.mp3", "hanstat_theme.mp3"),
        ("wangdiao.ogg", "wangdiao.ogg"),
        ("", ""),
    ] {
        assert_eq!(shown_name(file), shown);
    }
}

#[test]
fn three_level_deck_names_and_non_c1_cloze_conversion() -> crate::Result<()> {
    let room = room()?;
    let (d3, note_id, orig_card_id) = room.desk.write(|s| {
        s.quietly(|act| {
            let d1 = act.add_deck("L1", None, Some(Lang::Zh))?;
            let d2 = act.add_deck("L2", Some(d1.id), Some(Lang::Zh))?;
            let d3 = act.add_deck("L3", Some(d2.id), Some(Lang::Zh))?;
            let k = Own::Word.ready(act)?;
            let n = Note::new(
                k.id,
                Some(Lang::Zh),
                vec![
                    "{{c2::雨}}和{{c3::雪}}".into(),
                    String::new(),
                    "rain and snow".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            );
            act.put_note(n.clone())?;
            let mut c = crate::store::Card::new(n.id, 0, d3.id);
            c.reps = 5;
            act.put_card(&c)?;
            Ok((d3.id, n.id, c.id))
        })
    })?;

    // 3-level path must preserve all ancestors.
    let names = room.desk.read(crate::make::deck_names)?;
    let leaf = names.iter().find(|d| d.id == d3).unwrap();
    assert_eq!(leaf.path, "L1 · L2 · L3");

    // Converting a note with {{c2::...}} and {{c3::...}} to Cloze remaps the existing card
    // (preserving its history) and creates the second cloze card instead of leaving orphan ord=0.
    room.desk.write(move |s| {
        s.act("Convert", |act| {
            crate::edit::convert_notes(act, &[orig_card_id], Own::Gaps)
        })
    })?;
    let cards = room.desk.read(move |db| {
        let mut out = Vec::new();
        let mut q = db.prepare("SELECT id FROM cards WHERE note = ?1 ORDER BY ord")?;
        for id in q.query_map([note_id], |r| r.get::<_, i64>(0))? {
            out.push(crate::store::Card::read(db, id?)?.unwrap());
        }
        Ok(out)
    })?;
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].id, orig_card_id);
    assert_eq!(cards[0].ord, 1);
    assert_eq!(cards[0].reps, 5);
    assert_eq!(cards[1].ord, 2);
    Ok(())
}

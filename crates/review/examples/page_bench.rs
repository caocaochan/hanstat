//! Times what the pages Cards, Statistics and "Choose cards" read, with the
//! collection that `anki_files sample <folder>` made up:
//! `cargo run --release -p hanstat-review --example page_bench -- <folder>`

use hanstat_review::browse::{self, Change, Filter, Sort, State};
use hanstat_review::rules::Decks;
use hanstat_review::statistics::{self, Scope};
use hanstat_review::store::{Store, now_ms};
use hanstat_review::{choose, day::Today, today};
use std::time::Instant;

fn main() -> hanstat_review::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let path = dir.join("review.db");
    let start = Instant::now();
    let mut store = Store::open(&path)?;
    println!("opened in {:.1?}", start.elapsed());
    let db = Store::reader(&path)?;
    let t = Today::new(now_ms(), 240, |_| 60);
    let time = |what: &str, f: &dyn Fn() -> hanstat_review::Result<usize>| {
        let mut times = vec![];
        let mut n = 0;
        for _ in 0..5 {
            let start = Instant::now();
            n = f()?;
            times.push(start.elapsed());
        }
        let first = times[0];
        times.sort();
        println!(
            "{what:28} first {first:>9.1?}  median {:>9.1?}  {n}",
            times[2]
        );
        hanstat_review::Result::Ok(())
    };
    let find = |f: Filter| browse::find(&db, &f, &t).map(|f| f.cards);
    let text = |text: &str| Filter {
        text: text.into(),
        ..Filter::default()
    };
    time("all cards", &|| Ok(find(Filter::default())?.len()))?;
    for typed in ["忘掉", "to forget", "忘", "chapter 3"] {
        time(&format!("search {typed}, with 60 rows"), &|| {
            let found = find(text(typed))?;
            browse::rows(&db, &found[..found.len().min(60)], &t)?;
            Ok(found.len())
        })?;
    }
    for sort in [Sort::Next, Sort::Word, Sort::Weakest] {
        let f = Filter {
            sort,
            ..Filter::default()
        };
        time(sort.name(), &|| Ok(find(f.clone())?.len()))?;
    }
    time("leeches with a tag", &|| {
        let f = Filter {
            state: Some(State::Leech),
            tag: Some("chapter::3".into()),
            ..Filter::default()
        };
        Ok(find(f)?.len())
    })?;
    time("what can be filtered", &|| {
        Ok(browse::offered(&db)?.tags.len())
    })?;
    let decks = Decks::read(&db)?;
    let deck = decks.iter().find(|d| d.parent.is_none()).map(|d| d.id);
    let one = Scope { deck, lang: None };
    for (what, scope) in [("statistics, all", Scope::default()), ("one deck", one)] {
        time(what, &|| {
            let s = statistics::read(&db, scope, &t, &|_| 60)?;
            Ok(s.retention[2][3].all as usize)
        })?;
    }
    time("prediction", &|| {
        Ok(statistics::prediction(&db, Scope::default())?.answers as usize)
    })?;
    time("choose cards", &|| {
        Ok(choose::choices(&db, &t)?.forgotten.len())
    })?;
    time("start page", &|| {
        Ok(today::read(&db, &decks, &t)?.cards as usize)
    })?;
    let cards = find(text("忘掉"))?;
    for change in [
        Change::Pause(true),
        Change::AddTags("x".into()),
        Change::StartOver,
    ] {
        let start = Instant::now();
        store.act("x", |act| change.make(act, &cards, &t))?;
        let done = start.elapsed();
        let start = Instant::now();
        store.undo()?;
        println!(
            "{change:?} {} cards: {done:.1?}, undo {:.1?}",
            cards.len(),
            start.elapsed()
        );
    }
    Ok(())
}

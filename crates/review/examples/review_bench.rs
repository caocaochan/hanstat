//! Makes up a collection and times what the store does with it:
//! `cargo run --release -p hanstat-review --example review_bench -- <empty folder> [cards] [media]`

use hanstat_review::store::{Card, Deck, How, Note, Review, Store, id_at, now_ms};
use hanstat_review::{
    backup, day::Today, fit, memory::Models, queue, rules::Decks, sample, schedule, search,
};
use std::time::{Duration, Instant};

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |p: usize| times[(times.len() * p / 100).min(times.len() - 1)];
    println!(
        "{what:32} median {:>9.3?}  p95 {:>9.3?}  max {:>9.3?}",
        at(50),
        at(95),
        at(100)
    );
}

fn times<T>(n: usize, mut f: impl FnMut(usize) -> T) -> Vec<Duration> {
    (0..n)
        .map(|i| {
            let start = Instant::now();
            std::hint::black_box(f(i));
            start.elapsed()
        })
        .collect()
}

fn main() -> hanstat_review::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("an empty folder"));
    let mut number = |or: u32| args.next().and_then(|a| a.parse().ok()).unwrap_or(or);
    let cards = number(sample::FULL.cards);
    let size = sample::Size {
        cards,
        reviews: cards * 20,
        media: number(0),
    };
    let path = dir.join("review.db");
    assert!(!path.exists(), "the folder holds a collection already");
    println!("making up {size:?} in {}", dir.display());
    let start = Instant::now();
    let mut s = Store::open(&path)?;
    let now = now_ms();
    sample::fill(&mut s, size, Some(&dir.join("review-media")), now)?;
    let bytes = std::fs::metadata(&path)?.len();
    println!(
        "made in {:.1?}, {} MB with the journal's {} MB",
        start.elapsed(),
        bytes / 1_000_000,
        std::fs::metadata(dir.join("review.db-wal")).map_or(0, |m| m.len() / 1_000_000)
    );

    let t = Today::new(now, 240, |_| 0);
    report(
        "rules, decks and models",
        times(20, |_| {
            (Decks::read(&s).unwrap(), Models::read(&s).unwrap())
        }),
    );
    let (decks, models) = (Decks::read(&s)?, Models::read(&s)?);
    let o = queue::overview(&s, &decks, &t)?;
    let due: u32 = s.query_row(
        "SELECT count(*) FROM cards WHERE due_day<=?1",
        [t.day],
        |r| r.get(0),
    )?;
    println!("today: {:?}, behind: {}, {due} are due", o.all, o.behind);
    report(
        "open and overview",
        times(20, |_| {
            let s = Store::open(&path).unwrap();
            let decks = Decks::read(&s).unwrap();
            (
                queue::overview(&s, &decks, &t).unwrap(),
                queue::pace(&s).unwrap(),
            )
        }),
    );
    report(
        "start a session",
        times(20, |_| {
            queue::Session::start(&s, &decks, &models, None, &t).unwrap()
        }),
    );
    let session = queue::Session::start(&s, &decks, &models, None, &t)?;
    let first = session.upcoming(now, 60);
    let mut going = queue::Session::start(&s, &decks, &models, None, &t)?;
    let mut queued = vec![];
    for id in &first {
        let mut card = Card::read(&s, *id)?.unwrap();
        (card.due_day, card.due_at) = (Some(t.day), Some(now + 900_000));
        let start = Instant::now();
        going.answered(&card, true);
        std::hint::black_box((going.upcoming(now, 3), going.left()));
        queued.push(start.elapsed());
    }
    report("next card after an answer", queued);
    report(
        "dates for four answers",
        times(60, |i| {
            let card = Card::read(&s, first[i % first.len()]).unwrap().unwrap();
            schedule::choices(&decks, models.of(None), &card, &t).unwrap()
        }),
    );
    let start = Instant::now();
    let fitted = fit::fit(&s, now)?;
    println!(
        "read the log and fit {} languages: {:.0?}",
        fitted.len(),
        start.elapsed()
    );
    let start = Instant::now();
    let moved = fit::reschedule(&s, &decks, &models, &t)?;
    println!(
        "see what rescheduling moves: {:.0?}, {} cards",
        start.elapsed(),
        moved.len()
    );
    let start = Instant::now();
    let n = fit::would_move(&s, &decks, &models, &t)?;
    println!("only count them: {:.0?}, {n} cards", start.elapsed());
    let levels: Vec<f64> = (70..=97).map(|r| f64::from(r) / 100.0).collect();
    let start = Instant::now();
    fit::work(&s, &decks, &models, &levels, &t)?;
    println!("work for 28 retentions: {:.0?}", start.elapsed());
    let today = (now / 86_400_000) as i32;
    report("open", times(20, |_| Store::open(&path).unwrap()));
    let ids: Vec<i64> = s
        .prepare("SELECT id FROM cards ORDER BY random() LIMIT 5000")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    report(
        "card with its note",
        times(1000, |i| {
            let card = Card::read(&s, ids[i]).unwrap().unwrap();
            Note::read(&s, card.note).unwrap()
        }),
    );
    report(
        "history of a card",
        times(1000, |i| Review::of_card(&s, ids[i]).unwrap()),
    );
    let mut answers = times(300, |i| {
        let mut card = Card::read(&s, ids[i]).unwrap().unwrap();
        let review = Review {
            id: id_at(now_ms()),
            card: card.id,
            day: today,
            how: How::Review,
            rating: 3,
            took_ms: 5000,
            days_before: card.days,
            days_after: 20.0,
            due_day: Some(today + 20),
        };
        (card.due_day, card.reps) = (Some(today + 20), card.reps + 1);
        s.act("Good", |act| act.answer(&card, &review)).unwrap()
    });
    answers.remove(0);
    report("answer, on the disk", answers);
    report("undo an answer", times(49, |_| s.undo().unwrap().unwrap()));
    let other = Deck::all(&s)?[1].id;
    report(
        "move 5,000 cards",
        times(1, |_| {
            s.act("Move", |act| act.move_cards(&ids, other)).unwrap()
        }),
    );
    report("undo that", times(1, |_| s.undo().unwrap().unwrap()));
    for typed in [
        "忘",
        "旅行",
        "友達",
        "여행",
        "journey",
        "forget station",
        "number17",
        "没有这个词",
    ] {
        let found = search::count(&s, typed)?;
        report(
            &format!("search {typed} ({found})"),
            times(30, |_| search::notes(&s, typed, 0, 60).unwrap()),
        );
    }
    // As if every language had new parameters.
    s.quietly(|act| {
        ["zh", "ja", "ko"]
            .iter()
            .try_for_each(|l| act.set(&format!("recalculate.{l}"), "1"))
    })?;
    let (start, mut steps) = (Instant::now(), vec![]);
    while let Some(mut work) = fit::Recalculation::pending(&s)? {
        loop {
            let step = Instant::now();
            let more = work.step(&mut s)?;
            steps.push(step.elapsed());
            if !more {
                break;
            }
        }
    }
    println!("recalculate all cards: {:.1?}", start.elapsed());
    report("  one step", steps);
    let start = Instant::now();
    let copy = backup::keep(&s, &dir.join("backups"), "daily")?;
    println!(
        "backup {:.1?}, {} MB",
        start.elapsed(),
        copy.size / 1_000_000
    );
    let start = Instant::now();
    let restored = s.restore(&copy.path, &dir.join("backups"))?;
    println!(
        "restore with a safety copy {:.1?}: {restored:?}",
        start.elapsed()
    );
    Ok(())
}

//! Times what the Review tab waits for, on a made-up collection that is kept:
//! `cargo run --release -p hanstat-review --example study_bench -- <folder> [cards]`

use hanstat_review::desk::{Desk, Places};
use hanstat_review::rules::Decks;
use hanstat_review::store::now_ms;
use hanstat_review::study::{Step, Study, What};
use hanstat_review::{about, sample, today};
use std::sync::{Arc, mpsc};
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

fn main() -> hanstat_review::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("a folder"));
    let cards = args.next().and_then(|a| a.parse().ok()).unwrap_or(50_000);
    let places = Places::within(&dir);
    let new = !dir.join("review.db").exists();
    let desk = Desk::open(places.clone(), Arc::new(|_| 0))?;
    if new {
        let size = sample::Size {
            cards,
            reviews: cards * 20,
            media: 0,
        };
        println!("making up {size:?} in {}", dir.display());
        let start = Instant::now();
        desk.write(move |s| sample::fill(s, size, None, now_ms()))?;
        println!("made in {:.1?}", start.elapsed());
    }
    // The daily care counts the days before today.
    desk.tend();
    std::thread::sleep(Duration::from_secs(3));
    drop(desk);

    let open = (0..10).map(|_| {
        let start = Instant::now();
        let desk = Desk::open(places.clone(), Arc::new(|_| 0)).unwrap();
        start_page(&desk).unwrap();
        start.elapsed()
    });
    report("open, and the start page", open.collect());
    let desk = Desk::open(places, Arc::new(|_| 0))?;
    let again = (0..20).map(|_| {
        let start = Instant::now();
        start_page(&desk).unwrap();
        start.elapsed()
    });
    report("the start page again", again.collect());

    let (tx, news) = mpsc::channel();
    let start = Instant::now();
    let study = Study::start(&desk, What::All, move || {
        let _ = tx.send(());
    });
    let card = |old: u64| loop {
        match study.view().step {
            Step::Card(c) if c.turn != old => break Some(c),
            Step::Done { .. } => break None,
            Step::Failed(e) => panic!("{e}"),
            _ => news.recv_timeout(Duration::from_secs(20)).unwrap(),
        }
    };
    let mut now = card(0).expect("a card that is due");
    println!("a round starts in {:.1?}", start.elapsed());
    let (mut call, mut next, mut undo) = (vec![], vec![], vec![]);
    for i in 0..200 {
        // Somebody looks at each card, and the ones ahead get ready.
        std::thread::sleep(Duration::from_millis(40));
        let start = Instant::now();
        study.answer(if i % 9 == 0 { 1 } else { 3 });
        call.push(start.elapsed());
        let Some(c) = card(now.turn) else { break };
        next.push(start.elapsed());
        now = c;
        if i % 20 == 19 {
            let start = Instant::now();
            study.undo();
            now = card(now.turn).expect("the card before");
            undo.push(start.elapsed());
        }
    }
    report("an answer, on the interface", call);
    report("the card after an answer", next);
    report("undo", undo);
    let id = now.card.id;
    let told = (0..50).map(|_| {
        let start = Instant::now();
        desk.read(move |db| about::read(db, id, now_ms())).unwrap();
        start.elapsed()
    });
    report("about this card", told.collect());
    Ok(())
}

fn start_page(desk: &Arc<Desk>) -> hanstat_review::Result<today::Summary> {
    let at = desk.today(&Default::default());
    desk.read(move |db| today::read(db, &Decks::read(db)?, &at))
}

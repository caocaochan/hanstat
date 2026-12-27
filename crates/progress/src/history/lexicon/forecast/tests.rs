use super::*;
use crate::history::reviews::{Active, Batch, Review};

const DAY: i32 = 20000;
fn term(intro: i32, hit: Option<i32>, until: i32) -> Term {
    Term {
        intro,
        hit,
        until,
        active: true,
    }
}
fn card(id: i64, deck: &str, word: &str, status: &str, suspended: bool, due: Option<i32>) -> Card {
    Card {
        id,
        note: id,
        deck: deck.into(),
        words: [(word.to_string(), word.to_string())].into(),
        status: status.into(),
        suspended,
        filtered: false,
        due,
        guid: None,
    }
}
fn review(card: i64, day: i32, interval: i32, first: bool) -> Review {
    Review {
        id: i64::from(day) * 86400000 + card % 80000000,
        card,
        rating: 3,
        interval,
        previous: i32::from(!first),
        kind: u8::from(!first),
        duration: 6000,
        day,
        anki_day: None,
    }
}
fn study(cards: Vec<Card>, mut reviews: Vec<Review>, limits: Vec<Limit>) -> Study {
    reviews.sort_by_key(|r| r.id);
    let mut study = Study::default();
    study.sources = [(
        "a".to_string(),
        Active {
            key: String::new(),
            scanned_day: DAY,
            batch: Batch {
                version: 1,
                lang: "zh".into(),
                identity: "a".repeat(64),
                fingerprint: "b".repeat(64),
                scanned: i64::from(DAY) * 86400000 + 1000,
                threshold: None,
                suspended: false,
                cards,
                reviews,
                limits,
                source_name: None,
            }
            .into(),
        },
    )]
    .into();
    study
}
fn limit(deck: &str, new: Option<u32>) -> Limit {
    Limit {
        deck: deck.into(),
        new,
        reviews: None,
    }
}
/// One card a day for 200 days, first review, then day 1, 7 and 30. It
/// matures on day 30. 60 cards wait in "Books::A", 40 are suspended.
fn deck() -> (Vec<Card>, Vec<Review>) {
    let mut cards = vec![];
    let mut reviews = vec![];
    for i in 0..200i64 {
        let intro = DAY - 200 + i as i32;
        let id = i64::from(intro) * 86400000 + 50000000 + i;
        let age = DAY - intro;
        let due = [1, 7, 30, 90].into_iter().find(|d| *d > age).unwrap_or(270);
        let status = if age >= 30 { "Mature" } else { "Young" };
        cards.push(card(
            id,
            "Books::A",
            &format!("w{i}"),
            status,
            false,
            Some(intro + due),
        ));
        for (n, (d, ivl)) in [(0, 1), (1, 6), (7, 20), (30, 60), (90, 180)]
            .into_iter()
            .enumerate()
        {
            if d <= age {
                reviews.push(review(id, intro + d, ivl, n == 0))
            }
        }
    }
    for i in 0..60 {
        cards.push(card(
            i + 1,
            "Books::A",
            &format!("q{i}"),
            "New",
            false,
            None,
        ))
    }
    for i in 0..40 {
        cards.push(card(
            i + 101,
            "Books::B",
            &format!("s{i}"),
            "New",
            true,
            None,
        ))
    }
    (cards, reviews)
}
fn limits() -> Vec<Limit> {
    vec![
        limit("Books", Some(25)),
        limit("Books::A", Some(20)),
        limit("Books::B", Some(20)),
    ]
}
fn sample() -> Snapshot {
    let (cards, reviews) = deck();
    let study = study(cards, reviews, limits());
    let known = (0..171).map(|i| format!("w{i}")).collect::<Vec<_>>();
    Snapshot::new(
        &study,
        &Value::Null,
        3,
        &known.iter().map(String::as_str).collect(),
    )
}
fn plan(intro: Option<f64>) -> Plan {
    Plan {
        intro,
        capped: true,
        held: false,
        added: 0.,
        days: 180,
    }
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} {b}")
}

#[test]
fn progress_forecast_deck_filter() {
    let (cards, reviews) = deck();
    let st = study(cards, reviews, limits());
    let s = Snapshot::new(&st, &json!({"deck":"Books::A"}), 3, &Set::new());
    assert_eq!(s.capacity(), Some(20));
    let blocked = s.need(&[(DAY + 31, 10_000)], |_| 1., false).unwrap();
    assert!(blocked.0[0].blocked);
}
#[test]
fn progress_forecast_same_named_decks_keep_independent_limits() {
    let mut st = study(
        vec![card(1, "A", "x", "New", false, None)],
        vec![],
        vec![limit("A", Some(0))],
    );
    let mut st2 = study(
        vec![card(2, "A", "y", "New", false, None)],
        vec![],
        vec![limit("A", Some(5))],
    );
    let mut second = st2.sources.remove("a").unwrap();
    std::sync::Arc::get_mut(&mut second.batch).unwrap().identity = "c".repeat(64);
    st.sources.insert("c".into(), second);
    let s = Snapshot::new(&st, &Value::Null, 3, &Set::new());
    let r = s.run(&plan(Some(5.)));
    assert_eq!(r.starts.get("y"), Some(&(DAY + 1)));
    assert!(
        !r.starts.contains_key("x"),
        "zero limit ignored: {:?}",
        r.starts
    );
}
#[test]
fn progress_forecast_solver_accounts_for_queue_order() {
    let (cards, reviews) = deck();
    let st = study(cards, reviews, vec![]);
    // The first thirty cards contribute no new words. Maturity takes 30 days.
    let known = (0..200)
        .map(|i| format!("w{i}"))
        .chain((0..30).map(|i| format!("q{i}")))
        .collect::<Vec<_>>();
    let s = Snapshot::new(
        &st,
        &Value::Null,
        3,
        &known.iter().map(String::as_str).collect(),
    );
    let target = s.stock + 1;
    let need = s
        .need(&[(DAY + 31, target)], |_| 1., false)
        .unwrap()
        .0
        .remove(0);
    let r = s.run(&plan(Some(need.cards.ceil())));
    assert!(!need.blocked);
    close(need.cards, 31.);
    assert!(s.run(&plan(Some(31.))).stock[31] >= target as f64);
    assert!(
        r.stock[31] >= target as f64,
        "rate {} projected {} by deadline (target {})",
        need.cards,
        r.stock[31],
        target
    );
}
#[test]
fn progress_curve_matches_a_table_worked_by_hand() {
    // 10 words, four of each: 2 get there on day 1 and 1 leaves that day,
    // 1 on day 3, 1 leaves on day 4, 2 on day 5, 3 leave on day 6.
    let mut terms = vec![];
    for _ in 0..4 {
        for (hit, until) in [
            (Some(1), 9),
            (Some(1), 9),
            (None, 1),
            (Some(3), 9),
            (None, 4),
            (Some(5), 9),
            (Some(5), 9),
            (None, 6),
            (None, 6),
            (None, 6),
        ] {
            terms.push(term(DAY, hit.map(|d| DAY + d), DAY + until))
        }
    }
    let c = Curve::fit(&terms, DAY + 9);
    assert_eq!((c.sample, c.hits, c.tail), (40, 20, Some(5)));
    assert!(c.supported());
    for (day, s) in [
        (0, 1.),
        (1, 0.8),
        (2, 0.8),
        (3, 0.8 * 6. / 7.),
        (4, 0.8 * 6. / 7.),
        (5, 0.8 * 6. / 7. * 0.6),
    ] {
        close(c.waiting(day), s)
    }
    // Flat past the tail, and no claim about a word older than the curve.
    close(c.waiting(400), c.waiting(5));
    assert_eq!(c.median(), Some(5));
    close(c.within(2, 1).unwrap(), 1. / 7.);
    close(c.within(1, 0).unwrap(), 0.);
    close(c.within(5, 30).unwrap(), 0.);
    assert_eq!(c.within(6, 30), None);
    // The future of a cutoff is invisible to it.
    let early = Curve::fit(&terms, DAY + 2);
    assert_eq!((early.hits, early.supported()), (8, false));
}
#[test]
fn progress_curve_same_day_success_and_empty_denominator() {
    let all = vec![term(DAY, Some(DAY), DAY + 9); 25];
    let c = Curve::fit(&all, DAY + 9);
    assert_eq!((c.waiting(0), c.within(0, 5)), (0., None));
    // Outside the trailing year, and nothing at all.
    assert_eq!(Curve::fit(&all, DAY + 400).sample, 0);
    let none = Curve::fit(&[], DAY);
    assert_eq!(
        (none.waiting(5), none.within(0, 5), none.supported()),
        (1., None, false)
    );
}
#[test]
fn progress_snapshot_separates_what_waits_from_what_is_learned() {
    let s = sample();
    assert_eq!((s.stock, s.queue.len(), s.held.len()), (171, 60, 40));
    // Introduced 1 to 29 days ago.
    assert_eq!((s.learning.len(), s.lapsed, s.gaps), (29, 0, 0));
    assert_eq!(s.capacity(), Some(25));
    close(s.pace.0, 1.);
    close(s.pace.1, 1.);
    close(s.seconds.unwrap(), 6.);
    close(s.fresh.unwrap(), 1.);
    assert!(s.curve.supported());
    assert_eq!(s.curve.median(), Some(30));
    assert_eq!(s.loss, None);
}
#[test]
fn progress_limits_unknown_is_not_zero_and_parents_count_once() {
    let mut s = sample();
    s.limits[0].new = None;
    assert!(s.unknown_limits());
    assert_eq!(s.capacity(), None);
    // The child still has its own known limit.
    assert_eq!(s.run(&plan(None)).cards[1], 20.);
    s.limits[1].new = Some(0);
    assert_eq!(s.run(&plan(None)).cards.iter().sum::<f64>(), 0.);
    // The same scenario without limits introduces everything at once.
    let mut free = plan(None);
    free.capped = false;
    assert_eq!(s.run(&free).cards[1], 60.);
}
#[test]
fn progress_scenarios_exhaust_a_finite_backlog() {
    let s = sample();
    let gain = |r: &Run| r.stock.last().unwrap() - r.stock[0];
    let none = s.run(&plan(Some(0.)));
    assert_eq!((none.left[180], none.empty), (60., None));
    // Everything started matures.
    close(gain(&none), 29.);
    let some = s.run(&plan(Some(15.)));
    assert_eq!(
        (some.cards[1], some.cards[4], some.cards[5]),
        (15., 15., 0.)
    );
    assert_eq!(some.empty, Some(DAY + 4));
    close(gain(&some) - gain(&none), 60.);
    // Flat once the last introduced word is there.
    close(some.stock[40], some.stock[180]);
    // The deck limit holds 30 a day at 20.
    let more = s.run(&plan(Some(30.)));
    assert!(more.limited && !some.limited);
    assert_eq!((more.cards[1], more.empty), (20., Some(DAY + 3)));
    // Releasing the suspended deck: 25 a day through the parent limit.
    let mut held = plan(Some(30.));
    held.held = true;
    let held = s.run(&held);
    assert_eq!((held.cards[1], held.cards.iter().sum::<f64>()), (25., 100.));
    close(gain(&held) - gain(&none), 100.);
    // Refilling keeps it going.
    let mut fed = plan(Some(15.));
    fed.added = 2.;
    let fed = s.run(&fed);
    close(fed.cards[100], 2.);
    assert!(gain(&fed) > gain(&some) + 200.);
}
#[test]
fn progress_siblings_add_a_word_once() {
    let mut s = sample();
    let twin = s.queue.clone();
    s.queue.extend(twin);
    let r = s.run(&plan(Some(20.)));
    assert_eq!(
        (r.cards.iter().sum::<f64>(), r.words.iter().sum::<f64>()),
        (120., 60.)
    );
}
#[test]
fn progress_workload_counts_a_scheduled_review_once() {
    let mut s = sample();
    s.seconds = Some(60.);
    // One old card due in 10 days, nothing else.
    s.due = vec![(DAY + 10, Some(DAY - 95))];
    let load = s.load(&[0.; 40]).unwrap();
    close(load[..10].iter().sum(), 0.);
    close(load[10], 1.);
    close(load[11], s.follow.rate(106));
    // A new card: its first day, the next, then day 7.
    s.due.clear();
    let mut cards = vec![0.; 40];
    cards[1] = 10.;
    let load = s.load(&cards).unwrap();
    close(load[1], 10.);
    close(load[2], 10.);
    close(load[3], 0.);
    close(load[8], 10.);
    // Untimed logs give no estimate.
    s.seconds = None;
    assert!(s.load(&cards).is_none() && s.afford(30., 90).is_none());
}
#[test]
fn progress_budget_gives_the_rate_that_fits() {
    let mut s = sample();
    s.seconds = Some(60.);
    let (rate, over) = s.afford(30., 180).unwrap();
    assert!(!over && rate > 1.);
    let load = |n: f64| {
        let mut cards = vec![n; 181];
        cards[0] = 0.;
        let l = s.load(&cards).unwrap();
        l.windows(7)
            .skip(1)
            .map(|w| w.iter().sum::<f64>() / 7.)
            .fold(0., f64::max)
    };
    close(load(rate), 30.);
    // Reviews already scheduled can be too much on their own.
    s.due = vec![(DAY + 3, Some(DAY - 50)); 500];
    assert_eq!(s.afford(30., 180).unwrap(), (0., true));
}
#[test]
fn progress_needs_find_the_binding_milestone() {
    let s = sample();
    let every = |_| 1.;
    let (n, binding) = s
        .need(
            &[(DAY + 60, 210), (DAY + 120, 400), (DAY + 180, 420)],
            every,
            false,
        )
        .unwrap();
    // 210 is within reach of what is started plus a little.
    assert!(n[0].cards > 0. && n[0].cards < 1.);
    assert_eq!(binding, Some(1));
    // Words introduced through day 90 can mature by day 120.
    close(n[1].words * 90., 400. - s.run(&plan(Some(0.))).stock[120]);
    // 60 wait, the rest has to be added.
    close(n[1].added * 90., n[1].words * 90. - 60.);
    // Resting every other day doubles the work of the days left.
    let half = s
        .need(&[(DAY + 120, 400)], |d| f64::from(d % 2 == 0), false)
        .unwrap()
        .0;
    close(half[0].words, n[1].words * 2.);
    // The suspended deck covers part of the mining.
    let held = s.need(&[(DAY + 120, 400)], every, true).unwrap().0;
    close((n[1].added - held[0].added) * 90., 40.);
    // Nothing introduced now matures in ten days.
    let late = s.need(&[(DAY + 10, 400)], every, false).unwrap();
    assert!(late.0[0].late && late.1 == Some(0));
    // Already covered.
    let done = s.need(&[(DAY + 90, 180)], every, false).unwrap();
    assert_eq!((done.0[0].cards, done.1), (0., None));
    // No estimate without evidence.
    let mut thin = sample();
    thin.curve.hits = 19;
    assert!(thin.need(&[(DAY + 90, 400)], every, false).is_none());
}
#[test]
fn progress_backtest_uses_only_the_past() {
    // Two words a day until 60 days ago, then ten: the pace of the last month
    // lags behind what the words already started will do.
    let mut terms = vec![];
    for d in 0..400 {
        for _ in 0..if d < 340 { 2 } else { 10 } {
            let intro = DAY - 400 + d;
            let hit = intro + 30;
            terms.push(term(intro, (hit <= DAY).then_some(hit), DAY))
        }
    }
    let all = check::run(&terms, DAY);
    assert_eq!(all, check::run(&terms, DAY));
    let near = all.iter().find(|c| c.days == 30).unwrap();
    assert!(near.checks >= 10 && near.model < near.pace, "{near:?}");
    // A hit after a cutoff changes the truth, never the estimate.
    let mut later = terms.clone();
    for t in &mut later {
        if t.hit.is_none() {
            t.until = DAY
        }
    }
    assert_eq!(all, check::run(&later, DAY));
    // Too short a history has no range.
    let short = terms
        .iter()
        .filter(|t| t.intro > DAY - 120)
        .cloned()
        .collect::<Vec<_>>();
    assert!(check::run(&short, DAY).iter().all(|c| c.range.is_none()));
}

/// The sample in a real store, with goals, through the pages people use.
fn store() -> Result<Store> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let (cards, reviews) = deck();
    let study = study(cards, reviews, limits());
    let batch = &*study.sources["a"].batch;
    let clock = json!({"at":i64::from(DAY)*86400000+2000});
    let p = db.apply(
        json!({"op":"reviews","action":"stage","lang":"zh","file":serde_json::to_string(batch)?}),
    )?;
    db.apply(
        json!({"op":"reviews","action":"commit","lang":"zh","token":p["token"],"clock":clock}),
    )?;
    Ok(db)
}
fn page(db: &mut Store, mut q: Value) -> Result<Value> {
    q["op"] = json!("lexicon");
    q["lang"] = json!("zh");
    q["today"] = json!(DAY);
    if q["command"].is_object() {
        q["command"]["clock"] = json!({"at":i64::from(DAY)*86400000+5000})
    }
    db.apply(q)
}
fn has(v: &Value, text: &str) {
    assert!(v.to_string().contains(text), "{text}\n{v:#}");
}
fn events(db: &Store, what: &str) -> i64 {
    db.0.query_row(
        &format!("SELECT count(*) FROM events WHERE {what}"),
        [],
        |r| r.get(0),
    )
    .unwrap()
}
#[test]
fn progress_forecast_pages_and_goals() -> Result<()> {
    let mut db = store()?;
    let q = json!({"tab":"Forecast","saved":["q1","q2","新"]});
    let v = page(&mut db, q)?;
    for text in [
        "words by",
        "60 cards with 60 new words",
        "Deck limits · 25 new cards a day together",
        "Suspended · 40 cards never studied",
        "Saved words · 1 without a card, not counted",
        "used up",
        "min a day next week",
        "Counts first arrivals only",
        "Set as goal",
    ] {
        has(&v, text)
    }
    let blocked = page(
        &mut db,
        json!({"tab":"What if","if_target":"10000","if_by":date(DAY+31)}),
    )?;
    has(&blocked, "current deck limits prevent");
    let by = date(DAY + 90);
    let goal = |action: &str| {
        json!({"op":"goals","action":action,"lang":"zh","today":DAY,"clock":{"at":i64::from(DAY)*86400000+3000},
            "draft":{"metric":"MatureWords","scope":"language","books":[],"target":400,"start":date(DAY),"deadline":by,"options":{}}})
    };
    let before = events(&db, "category != 1");
    let row = db.apply(goal("create"))?["rows"][0].clone();
    has(&row, "Needs ");
    has(&row, "more cards a day than the 60 waiting");
    has(&row, "Forecast from review history");
    assert_eq!(row["link"]["query"]["tab"], "Forecast");
    let v = page(&mut db, json!({"tab":"Forecast"}))?;
    has(&v, "Mature words · 171 of 400 by");
    // A scenario is only arithmetic. Saving one keeps its values and nothing else.
    let mut what = json!({"tab":"What if","if_intro":"15","if_added":"3","if_minutes":"30","if_target":"400","if_by":by,"held":true,"if_name":"Busy spring"});
    let v = page(&mut db, what.clone())?;
    for text in [
        "at your current habits",
        "instead of",
        "30 min a day has room for",
        "Change goal…",
        "What if",
    ] {
        has(&v, text)
    }
    let goals = |db: &mut Store| -> Result<Value> {
        let mut q = goal("list");
        q["draft"] = Value::Null;
        Ok(db.apply(q)?["rows"][0]["definition"].clone())
    };
    let first = goals(&mut db)?;
    what["command"] = json!({"do":"scenario"});
    let v = page(&mut db, what.clone())?;
    has(&v, "Busy spring · saved");
    assert_eq!(goals(&mut db)?, first);
    assert_eq!(events(&db, "category != 1"), before);
    // Showing it again brings every value back.
    let show = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["label"].as_str().is_some_and(|l| l.starts_with("Busy")))
        .unwrap();
    assert_eq!(show["buttons"][0]["patch"]["if_intro"], "15");
    assert_eq!(show["buttons"][0]["patch"]["held"], true);
    let id = show["buttons"][1]["send"]["id"].clone();
    // Changing the goal is its own confirmed step.
    let goal_id = row["id"].as_str().unwrap();
    what["change"] = json!(goal_id);
    what["command"] = Value::Null;
    has(
        &page(&mut db, what.clone())?,
        "Change “Mature words” from 400 by",
    );
    what["command"] = json!({"do":"regoal","id":goal_id,"target":350,"by":date(DAY+200)});
    page(&mut db, what.clone())?;
    let changed = goals(&mut db)?;
    assert_eq!(
        (changed["target"].as_i64(), changed["deadline"].as_i64()),
        (Some(350), Some(i64::from(DAY) + 200))
    );
    what["command"] = json!({"do":"forget_scenario","id":id});
    assert!(
        !page(&mut db, what)?
            .to_string()
            .contains("Busy spring · saved")
    );
    // A typo is explained, and the page still works.
    let v = page(&mut db, json!({"tab":"What if","if_intro":"many"}))?;
    has(&v, "Enter a number");
    has(&v, "Change a value to compare");
    Ok(())
}
#[test]
fn progress_forecast_without_evidence_keeps_the_pace() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    has(&page(&mut db, json!({"tab":"Forecast"}))?, "Import it once");
    db.apply(json!({"op":"reviews","action":"stage","lang":"zh","file":include_str!("../../reviews-fixture.json")}))
        .and_then(|p| db.apply(json!({"op":"reviews","action":"commit","lang":"zh","token":p["token"],"clock":{"at":1736640000000_i64}})))?;
    let v = db.apply(json!({"op":"lexicon","lang":"zh","tab":"What if","today":20100}))?;
    has(&v, "Not enough history yet");
    let v = db.apply(json!({"op":"goals","action":"create","lang":"zh","today":20100,"clock":{"at":20100_i64*86400000},
        "draft":{"metric":"MatureWords","scope":"language","books":[],"target":40,"start":date(20100),"deadline":date(20200),"options":{}}}))?;
    has(&v["rows"][0]["labels"], "No estimate");
    Ok(())
}
#[test]
fn progress_refused_files_say_why() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let good = include_str!("../../reviews-fixture.json");
    for (lang, file, why) in [
        ("zh", &good[..good.len() / 2], "not a Progress file"),
        ("ja", good, "another language"),
    ] {
        let e = db
            .apply(json!({"op":"reviews","action":"stage","lang":lang,"file":file}))
            .unwrap_err()
            .to_string();
        assert!(e.contains(why), "{e}");
        let p = db.apply(json!({"op":"reviews","action":"preview","lang":lang}))?;
        assert!(p.is_null());
    }
    Ok(())
}
/// A long review log: 10,000 studied cards, about 200,000 reviews.
/// `HANSTAT_FORECAST_FIXTURE` names a scratch database to fill for the
/// visual check, `HANSTAT_FORECAST_WORDS` a JSON list its words come from.
#[test]
#[ignore = "Measurement and visual fixture"]
fn progress_forecast_long_log() -> Result<()> {
    let file = std::env::var_os("HANSTAT_FORECAST_FIXTURE").map(std::path::PathBuf::from);
    let today = file.as_ref().map_or(DAY, |_| {
        (std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() / 86400) as i32
    });
    let names: Vec<String> = match std::env::var_os("HANSTAT_FORECAST_WORDS") {
        Some(f) => serde_json::from_slice(&std::fs::read(f)?)?,
        None => vec![],
    };
    let word = |i: usize| names.get(i).cloned().unwrap_or_else(|| format!("词{i}"));
    // Repeatable, and unlike real chance only in being the same each time.
    let mut seed = 7u64;
    let mut roll = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let (n, per) = (
        if file.is_some() { 3000 } else { 10_000 },
        if file.is_some() { 14 } else { 10 },
    );
    let (mut cards, mut reviews) = (vec![], vec![]);
    for i in 0..n {
        let intro = today - 2 - (n - 1 - i) / per;
        let id = i64::from(intro) * 86400000 + 30_000_000 + i64::from(i);
        let (mut day, mut ivl, mut k) = (intro, 0, 0);
        while day < today {
            let again = roll() < if ivl > 20 { 0.1 } else { 0.2 };
            let next = if again {
                1
            } else {
                (f64::from(ivl.max(1)) * (1.3 + roll() * 0.5)).ceil() as i32
            };
            reviews.push(Review {
                id: i64::from(day) * 86400000 + 36_000_000 + (reviews.len() % 3000) as i64 * 9000,
                card: id,
                rating: if again { 1 } else { 3 },
                interval: next,
                previous: ivl,
                kind: u8::from(ivl > 0),
                duration: 4000 + (roll() * 5000.) as u32,
                day,
                anki_day: None,
            });
            (ivl, k) = (next, k + 1);
            day += next.max(1)
        }
        assert!(k > 0);
        cards.push(card(
            id,
            "Books",
            &word(i as usize),
            if ivl >= 21 { "Mature" } else { "Young" },
            false,
            Some(day),
        ))
    }
    for i in 0..420 {
        cards.push(card(
            i + 1,
            "Books",
            &word(n as usize + i as usize),
            "New",
            i >= 300,
            None,
        ))
    }
    let mut seen = Set::new();
    reviews.retain(|r| seen.insert(r.id));
    println!("{} cards, {} reviews", cards.len(), reviews.len());
    let mut study = study(cards, reviews, vec![limit("Books", Some(20))]);
    let batch = std::sync::Arc::get_mut(&mut study.sources.get_mut("a").unwrap().batch).unwrap();
    batch.scanned = i64::from(today) * 86400000 + 1000;
    let mut db = Store::open(file.as_deref().unwrap_or(Path::new(":memory:")))?;
    let clock = json!({"at":batch.scanned});
    let text = serde_json::to_string(batch)?;
    let mut time = |name: &str, q: Value| -> Result<Value> {
        let t = std::time::Instant::now();
        let v = db.apply(q)?;
        println!("{name}: {:.0?}", t.elapsed());
        Ok(v)
    };
    let p = time(
        "stage",
        json!({"op":"reviews","action":"stage","lang":"zh","file":text}),
    )?;
    time(
        "commit",
        json!({"op":"reviews","action":"commit","lang":"zh","token":p["token"],"clock":clock}),
    )?;
    let by = date(today + 180);
    for target in [2600, 3200] {
        time(
            "goal",
            json!({"op":"goals","action":"create","lang":"zh","today":today,"clock":clock,
            "draft":{"metric":"MatureWords","scope":"language","books":[],"target":target * n / 3000,"start":date(today),"deadline":by,"options":{}}}),
        )?;
    }
    for q in [
        json!({"tab":"Vocabulary"}),
        json!({"tab":"Forecast"}),
        json!({"tab":"Forecast"}),
        json!({"tab":"What if","if_intro":"30","if_minutes":"30","if_by":by}),
        json!({"tab":"Time"}),
    ] {
        let mut q = q;
        (q["op"], q["lang"], q["today"]) = (json!("lexicon"), json!("zh"), json!(today));
        time(q["tab"].clone().as_str().unwrap(), q)?;
    }
    time(
        "goals",
        json!({"op":"goals","action":"list","lang":"zh","today":today,"clock":clock}),
    )?;
    if file.is_some() {
        // The last week: a card made while reading, and a visit to Saved words.
        for day in today - 6..=today {
            let at = |h: f64| i64::from(day) * 86400000 + (h * 3_600_000.) as i64;
            time(
                "event",
                json!({"op":"event","kind":"lookup","lang":"zh","word":word(n as usize),"clock":{"at":at(2.2)}}),
            )?;
            time(
                "event",
                json!({"op":"event","kind":"card","lang":"zh","word":word(n as usize),"clock":{"at":at(2.21)}}),
            )?;
            let touches = (0..40 + (day % 3) * 20)
                .map(|i| at(3.) + i64::from(i) * 9000)
                .collect::<Vec<_>>();
            time(
                "event",
                json!({"op":"mining","lang":"zh","source":"saved words","touches":touches,"clock":{"at":at(4.)}}),
            )?;
        }
    }
    Ok(())
}

//! The cost of a very long history: ten years, 100,000 words, a million events.
use super::*;
use events::{Detail, Fact};
use std::time::Instant;
const FIRST: i32 = 16_500;
const SCANS: usize = 40;

/// `HANSTAT_LARGE` names the folder for the database, which is kept there and
/// used again by the next run. `HANSTAT_LARGE_DAYS` makes a shorter one, in
/// steps of 73 days, with fewer words.
#[test]
#[ignore = "Measurement"]
fn progress_large_history() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var_os("HANSTAT_LARGE").ok_or("HANSTAT_LARGE")?);
    let days =
        std::env::var("HANSTAT_LARGE_DAYS").map_or(3650, |d| d.parse::<i32>().unwrap() / 73 * 73);
    let known = 100_000 * days as usize / 3650;
    let file = dir.join(if days == 3650 {
        "large.sqlite".into()
    } else {
        format!("days{days}.sqlite")
    });
    let (today, per_day) = (FIRST + days, 275);
    let at = |day: i32, sec: i64| (i64::from(day) * 86_400 + 43_200 + sec) * 1000;
    if !file.exists() {
        println!(
            "build: {days} days, {known} words in {SCANS} scans, {} events",
            days * per_day
        );
        let part = dir.join("part.sqlite");
        let _ = std::fs::remove_file(&part);
        let mut db = Store::open(&part)?;
        db.0.execute_batch("PRAGMA synchronous=OFF;PRAGMA cache_size=-300000;")?;
        db.apply(json!({"op":"settings","detail":true}))?;
        let mut seed = 7u64;
        let mut chance = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        // Few words are frequent and most are rare.
        let mut word = move || format!("词{}", (120_000f64.powf(chance()) - 1.) as u32);
        let start = Instant::now();
        for step in 0..SCANS {
            let words = (0..known * (step + 1) / SCANS)
                .map(|i| format!("词{i}"))
                .collect::<Vec<_>>();
            let day = FIRST + step as i32 * days / SCANS as i32;
            db.apply(json!({"op":"scan","source":"anki:large","lang":"zh","fold":true,"clock":{"at":at(day,-9000)},
                "groups":[{"status":"Mature","words":words}]}))?;
        }
        println!("{SCANS} scans · {:.0} s", start.elapsed().as_secs_f64());
        let origin = meta(&db.0, "device")?;
        let mut id = meta(&db.0, "sequence")?.parse::<i64>().unwrap_or(0);
        let start = Instant::now();
        for block in 0..days / 73 {
            let tx = db.0.transaction()?;
            for day in FIRST + block * 73..FIRST + (block + 1) * 73 {
                let (book, session) = (format!("book{}", (day - FIRST) / 30), format!("s{day}"));
                let mut add = |kind: &str, sec: i64, word: String, extra: Detail| -> Result<()> {
                    id += 1;
                    let category = if kind == "span" { 2 } else { 4 };
                    let at = at(day, sec);
                    Fact {
                        origin: origin.clone(),
                        id,
                        category,
                        lang: "zh".into(),
                        source: "reader".into(),
                        kind: kind.into(),
                        at,
                        observed: at,
                        offset: 0,
                        hour: 0,
                        day,
                        book: book.clone(),
                        session: session.clone(),
                        word,
                        extra,
                    }
                    .insert(&tx, true)?;
                    Ok(())
                };
                add("watch", 0, String::new(), Detail::default())?;
                for p in 0..97u32 {
                    let place = || Detail {
                        chapter: day as u32 % 30,
                        paragraph: p,
                        start: 0,
                        end: 90,
                        units: 30,
                        duration: 9000,
                        revision: format!("{day}.{p}"),
                        occurrence: format!("{day}.{p}"),
                        ..Default::default()
                    };
                    let sec = i64::from(p) * 18;
                    add("span", sec, String::new(), place())?;
                    let mut e = place();
                    for i in 0..15 {
                        e.postings
                            .entry(word())
                            .or_insert_with(Vec::new)
                            .push(i * 6)
                    }
                    add("encounter", sec, String::new(), e)?;
                    if p < 40 {
                        let w = word();
                        let look = Detail {
                            chapter: day as u32 % 30,
                            paragraph: p,
                            start: 6,
                            end: 12,
                            occurrence: format!("l{day}.{p}"),
                            ..Default::default()
                        };
                        add("lookup", sec + 2, w.clone(), look)?;
                        add(
                            "close",
                            sec + 8,
                            w,
                            Detail {
                                occurrence: format!("l{day}.{p}"),
                                duration: 6000,
                                ..Default::default()
                            },
                        )?;
                    }
                }
                let row = |session: &str| {
                    tx.execute(
                        "INSERT INTO native VALUES(?,'zh',?,?,?,?,?,0,2880,0)",
                        params![book, day, session, at(day, 0), at(day, 1800), 1_728_000],
                    )
                };
                row(&session)?;
                row("")?;
            }
            tx.commit()?;
            let (done, t) = ((block + 1) * 73, start.elapsed().as_secs_f64());
            if done % 730 == 0 {
                println!(
                    "{done}/{days} days · {}% · {t:.0} s · {:.0} s left",
                    done * 100 / days,
                    t * f64::from(days - done) / f64::from(done)
                )
            }
        }
        db.0.execute_batch("ANALYZE;PRAGMA wal_checkpoint(TRUNCATE);")?;
        drop(db);
        std::fs::rename(&part, &file)?;
    }
    // The run adds a goal and lookups, so it works on a copy.
    let run = dir.join("run.sqlite");
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.join(format!("run.sqlite{end}")));
    }
    std::fs::copy(&file, &run)?;
    let t = Instant::now();
    let mut db = Store::open(&run)?;
    println!("open: {:.0?}", t.elapsed());
    let count = |db: &Store, q: &str| db.0.query_row(q, [], |r| r.get::<_, i64>(0));
    println!(
        "{} events, {} word rows, {} MB",
        count(&db, "SELECT count(*) FROM events")?,
        count(&db, "SELECT count(*) FROM postings")?,
        std::fs::metadata(&file)?.len() / 1_000_000
    );
    let mut time = |name: &str, times: usize, make: &dyn Fn(usize) -> Value| -> Result<Value> {
        let (mut took, mut last) = (vec![], Value::Null);
        for i in 0..times {
            let q = make(i);
            let t = Instant::now();
            last = db.view(q, Some(&shelf::Shelf::default()))?;
            took.push(t.elapsed().as_secs_f64() * 1000.);
        }
        let first = took[0];
        took.sort_by(f64::total_cmp);
        println!(
            "{name}: first {first:.1} ms, p50 {:.1}, p95 {:.1} (n={times}), {} KB",
            took[times / 2],
            took[(times * 95 / 100).min(times - 1)],
            last.to_string().len() / 1000
        );
        Ok(last)
    };
    time(
        "recording on or off",
        5,
        &|_| json!({"op":"status","brief":true}),
    )?;
    time("status", 5, &|_| json!({"op":"status","lang":"zh"}))?;
    time("goal create", 1, &|_| {
        json!({"op":"goals","action":"create","lang":"zh","today":today,"clock":{"at":at(today,0)},
        "draft":{"metric":"Volume","scope":"language","books":[],"target":50_000_000,"start":hanstat_stats::stats::format_ymd(FIRST),"deadline":hanstat_stats::stats::format_ymd(today+100)}})
    })?;
    time(
        "goals",
        5,
        &|_| json!({"op":"goals","action":"list","lang":"zh","today":today,"clock":{"at":at(today,0)}}),
    )?;
    for tab in lexicon::SECTIONS.iter().flat_map(|s| s.1) {
        time(
            tab,
            3,
            &|_| json!({"op":"lexicon","lang":"zh","today":today,"clock":{"at":at(today,0)},"tab":tab}),
        )?;
    }
    time("lookup", 200, &|i| {
        json!({"op":"event","kind":"lookup","lang":"zh","book":"book1","session":"new","word":format!("词{i}"),
        "clock":{"at":at(today, i as i64)},"extra":{"occurrence":format!("n{i}")}})
    })?;
    // A page turn, on the thread that writes the history.
    let page = (0..200).map(|i| format!("词{i}")).collect::<String>();
    let mut took = vec![];
    for i in 0..200i64 {
        let e = json!({"kind":"span","lang":"zh","book":"book1","session":"new","clock":{"at":at(today, 300 + i)},
            "extra":{"chapter":1,"paragraph":i,"units":600,"duration":20000}});
        let t = Instant::now();
        db.span(e, &page, |s| {
            Some(s.split_inclusive('词').map(|w| (w.to_owned(), 0)).collect())
        })?;
        took.push(t.elapsed().as_secs_f64() * 1000.);
    }
    took.sort_by(f64::total_cmp);
    println!(
        "page turn: p50 {:.1} ms, p95 {:.1} (n=200)",
        took[100], took[190]
    );
    let mut time = |name: &str, times: usize, make: &dyn Fn(usize) -> Value| -> Result<()> {
        let mut took = vec![];
        for i in 0..times {
            let t = Instant::now();
            db.view(make(i), None)?;
            took.push(t.elapsed().as_secs_f64() * 1000.);
        }
        println!(
            "{name}: first {:.1} ms, last {:.1}",
            took[0],
            took[times - 1]
        );
        Ok(())
    };
    let words = (0..known + 50)
        .map(|i| format!("词{i}"))
        .collect::<Vec<_>>();
    time("scan with 50 new words, then unchanged", 3, &|_| {
        json!({"op":"scan","source":"anki:large","lang":"zh","fold":true,"clock":{"at":at(today,500)},
        "groups":[{"status":"Mature","words":words}]})
    })?;
    let end = count(&db, "SELECT max(seq) FROM feed")?;
    for (name, cursor) in [
        ("first sync page", 0),
        ("sync after 200 lookups", end - 250),
    ] {
        let t = Instant::now();
        let p = db.apply(json!({"op":"page","category":4,"cursor":cursor}))?;
        println!(
            "{name}: {:.1?}, {} KB",
            t.elapsed(),
            p["data"].as_str().map_or(0, str::len) / 1000
        )
    }
    Ok(())
}

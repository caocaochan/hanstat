use super::{
    super::reading::tests::{DAY, MIN, Sim, Sit, clock, noon, shelf, text},
    *,
};

// DAY is 2024-10-04, a Friday.
fn with(goals: Value) -> Value {
    json!({"tracker":{"goals":goals,"listening":false}})
}
fn join(mut a: Value, b: Value) -> Value {
    for (k, v) in b.as_object().unwrap() {
        a[k] = v.clone()
    }
    a
}
fn rows<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| !r[key].is_null())
        .collect()
}
fn labels(v: &Value) -> String {
    text(v)
}
fn finished(ids: &[(&str, i32)]) -> Shelf {
    let mut s = shelf(&["山"]);
    for (id, day) in ids {
        let i = s.find(id).unwrap();
        s.books[i].info.finished = Some(*day)
    }
    s
}

#[test]
fn progress_journal_calendar_outlines_unrecorded_days() -> Result<()> {
    let mut m = Sim::new()?;
    m.sit(Sit {
        minutes: 40,
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 2,
        minutes: 10,
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 3,
        minutes: 20,
        listening: true,
        ..Default::default()
    })?;
    let s = shelf(&["山"]);
    let goals = with(json!([[DAY - 5, 30, 0]]));
    let p = m.page(&s, DAY + 5, "Calendar", goals.clone())?;
    let year = rows(&p, "calendar")[0];
    let start = year["first"].as_i64().unwrap() as i32;
    let cell = |d: i32| year["calendar"][(d - start) as usize].clone();
    // Before the first record, a zero, a full day with its goal, and the future.
    assert_eq!(cell(DAY - 1)[0], -1);
    assert_eq!(
        (cell(DAY)[0].clone(), cell(DAY)[1].clone()),
        (json!(3), json!(1))
    );
    assert_eq!(
        (cell(DAY + 1)[0].clone(), cell(DAY + 2)[0].clone()),
        (json!(0), json!(1))
    );
    assert_eq!(cell(DAY + 6)[0], -2);
    assert!(
        cell(DAY)[2]
            .as_str()
            .unwrap()
            .contains("40 min · daily goal met")
    );
    assert!(cell(DAY - 1)[2].as_str().unwrap().contains("not recorded"));
    // 2024 starts on a Monday and has 366 days.
    assert_eq!(year["calendar"].as_array().unwrap().len(), 366);
    assert_eq!(year["months"].as_array().unwrap().len(), 12);
    assert_eq!(year["scale"].as_array().unwrap().len(), 5);
    // Listening stays apart unless it counts for the goal.
    assert_eq!(cell(DAY + 3)[0], 0);
    let p = m.page(
        &s,
        DAY + 5,
        "Calendar",
        json!({"tracker":{"goals":[],"listening":true},"cal_zoom":"Month"}),
    )?;
    let grid = rows(&p, "grid")[0]["grid"].as_array().unwrap().clone();
    // October 2024 begins on a Tuesday.
    assert_eq!(grid.len(), 1 + 31);
    assert_eq!(
        (grid[1]["t"].clone(), grid[1]["v"].clone()),
        (json!("1"), Value::Null)
    );
    assert_eq!(grid[7]["s"], "20m");
    for (_, name) in MEASURES {
        let p = m.page(
            &s,
            DAY + 5,
            "Calendar",
            join(goals.clone(), json!({"heat_by":name})),
        )?;
        assert_eq!(rows(&p, "calendar").len(), 1, "{name}");
    }
    let p = m.page(&s, DAY + 5, "Calendar", json!({"heat_by":"Reviews"}))?;
    assert!(labels(&p).contains("No review history imported"));
    assert!(
        rows(&p, "calendar")[0]["calendar"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c[0].as_i64().unwrap() < 0)
    );
    Ok(())
}
#[test]
fn progress_journal_shades_follow_your_days() -> Result<()> {
    let mut m = Sim::new()?;
    for (i, n) in [900, 2000, 3100, 4200, 5300, 6400, 7500, 8600]
        .into_iter()
        .enumerate()
    {
        m.sit(Sit {
            day: DAY + i as i32,
            units: n,
            ..Default::default()
        })?;
    }
    let s = shelf(&[]);
    m.with(DAY + 9, None, |x, _| {
        let f = Facts::load(x, &s)?;
        let v = calendar::shades(&f, Measure::Volume);
        assert_eq!(v, [1, 3100, 5300, 7500]);
        assert_eq!(
            [0, 1, 3100, 9000].map(|n| calendar::level(v, n)),
            [0, 1, 2, 4]
        );
        assert_eq!(calendar::shades(&f, Measure::Lookups), [1, 2, 3, 4]);
        Ok(())
    })
}
#[test]
fn progress_journal_day_opens_from_any_page() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    m.scan(DAY + 1, "manual", "Listed", &["山", "水"])?;
    let id = m.sit(Sit {
        day: DAY + 1,
        looks: vec![(60, "鹤", 5, None)],
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 1,
        book: "gone",
        ..Default::default()
    })?;
    m.db.apply(json!({"op":"native","book":"d","lang":"zh","rows":[{"day":DAY+1,"ms":600000,"units":900}]}))?;
    let s = finished(&[("a", DAY + 1)]);
    for tab in ["Vocabulary", "Time", "Pace", "Timeline"] {
        let p = m.page(
            &s,
            DAY + 5,
            tab,
            join(with(json!([[DAY, 5, 0]])), json!({"day":DAY+1})),
        )?;
        let at = p["panel"].as_u64().unwrap() as usize;
        let day = json!({"rows":p["rows"].as_array().unwrap()[at..]});
        let t = labels(&day);
        for want in [
            "Saturday · 2024-10-05",
            "Daily goal met",
            "Finished\nTitle a",
            "Title a\n10 min",
            "Title d\n10 min without a start time",
            "New words · 1",
            "Looked up · 1",
            "Record · Longest session",
        ] {
            assert!(t.contains(want), "{tab}: {want}\n{t}")
        }
        // The removed book keeps its time and has no cover.
        let row = rows(&day, "times");
        assert_eq!(row.len(), 2);
        assert_eq!(row[0]["patch"]["open"], json!(id));
        assert!(row[1]["cover"].is_null() && row[1]["label"].as_str().unwrap().contains("10 min"));
    }
    // A reminder that is not kept: the opened day belongs to one visit.
    let p = m.page(&s, DAY + 5, "Calendar", json!({"restore":true}))?;
    assert!(p["panel"].is_null());
    // Deleted history leaves an empty day.
    m.db.apply(json!({"op":"retain","books":["b"]}))?;
    let p = m.page(&s, DAY + 5, "Calendar", json!({"day":DAY+1}))?;
    assert!(rows(&p, "times").is_empty());
    Ok(())
}
#[test]
fn progress_journal_word_names_its_books() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    m.sit(Sit {
        day: DAY + 1,
        book: "old",
        looks: vec![(60, "鹤", 5, None)],
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 2,
        book: "gone",
        looks: vec![(60, "鹤", 5, None)],
        ..Default::default()
    })?;
    m.db.apply(
        json!({"op":"event","kind":"save","lang":"zh","word":"鹤","clock":clock(noon(DAY + 3))}),
    )?;
    m.db.apply(json!({"op":"alias","old":"old","book":"a"}))?;
    let q = json!({"op":"lexicon","lang":"zh","today":DAY+5,"word":"鹤"});
    // The page asks for the Library to name its books, and shows the rest at once.
    let bare = m.db.apply(q.clone())?;
    assert_eq!(bare["need"], "shelf");
    assert!(labels(&bare).contains("2024-10-05 · Looked up"));
    let t = labels(&m.db.view(q, Some(&shelf(&["山"])))?);
    for want in [
        "2024-10-05 · Looked up · Title a",
        "2024-10-06 · Looked up · Removed book",
        "2024-10-07 · Saved",
    ] {
        assert!(t.lines().any(|l| l == want), "{want}\n{t}")
    }
    // A word without a book needs no Library.
    let p =
        m.db.apply(json!({"op":"lexicon","lang":"zh","today":DAY+5,"word":"山"}))?;
    assert!(p["need"].is_null());

    // A deleted book with a saved title keeps its name with "(not in Library)",
    // and Overview carries `saved_title` for clients to resolve when absent from Library.
    m.db.apply(json!({
        "op":"native","lang":"zh","book":"gone","title":"Lost Novel",
        "rows":[{"day":DAY+2,"ms":600_000,"units":1000}]
    }))?;
    let t2 = labels(&m.db.view(
        json!({"op":"lexicon","lang":"zh","today":DAY+5,"word":"鹤"}),
        Some(&shelf(&["山"])),
    )?);
    assert!(
        t2.lines()
            .any(|l| l == "2024-10-06 · Looked up · Lost Novel (not in Library)"),
        "{t2}"
    );
    let ov = m
        .db
        .apply(json!({"op":"lexicon","lang":"zh","tab":"Overview","ov_range":"all","today":DAY+5}))?
        .to_string();
    assert!(ov.contains("\"saved_title\":\"Lost Novel\""), "{ov}");

    // Removing the book's reading stats via retain removes the saved title too.
    m.db.apply(json!({"op":"retain","books":[]}))?;
    let t3 = labels(&m.db.view(
        json!({"op":"lexicon","lang":"zh","today":DAY+5,"word":"鹤"}),
        Some(&shelf(&["山"])),
    )?);
    assert!(!t3.contains("Lost Novel"), "{t3}");
    Ok(())
}
#[test]
fn progress_journal_goal_days_start_with_the_goal() -> Result<()> {
    let mut m = Sim::new()?;
    m.sit(Sit {
        day: DAY - 40,
        minutes: 40,
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY,
        minutes: 40,
        ..Default::default()
    })?;
    let p = m.page(
        &shelf(&[]),
        DAY + 5,
        "Calendar",
        with(json!([[DAY - 3, 30, 0]])),
    )?;
    let table = rows(&p, "table")[0]["table"]["rows"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        (table[7]["cells"][3].clone(), table[9]["cells"][3].clone()),
        (json!("—"), json!("1"))
    );
    Ok(())
}
fn bests(m: &Sim, s: &Shelf, today: i32, roll: bool) -> Result<Map<String, bests::Kind>> {
    m.with(today, Some(s), |x, d| {
        let f = Facts::load(x, s)?;
        Ok(super::bests::all(x, s, &f, &d, roll)?
            .into_iter()
            .map(|k| (format!("{}/{}", k.group, k.name), k))
            .collect())
    })
}
#[test]
fn progress_journal_records_keep_the_first_of_a_tie() -> Result<()> {
    let mut m = Sim::new()?;
    // 30, 60, 60 and 20 minutes, then a new week with 70 in two days.
    for (d, n) in [(0, 30), (1, 60), (2, 60), (3, 20), (4, 35), (5, 35)] {
        m.sit(Sit {
            day: DAY + d,
            minutes: n,
            units: n * 300,
            ..Default::default()
        })?;
    }
    let s = shelf(&[]);
    let v = bests(&m, &s, DAY + 9, false)?;
    let day = &v["Reading time/Best day"];
    assert_eq!(
        day.list
            .iter()
            .map(|b| (b.to, b.value as i64 / MIN))
            .collect::<Vec<_>>(),
        [(DAY, 30), (DAY + 1, 60)]
    );
    // Friday to Sunday, then Monday to Wednesday.
    let week = v["Reading time/Best week"].list.last().unwrap();
    assert_eq!(
        (week.from, week.to, week.value as i64 / MIN),
        (DAY - 4, DAY + 2, 150)
    );
    assert_eq!(v["Streaks/Reading streak"].list.last().unwrap().value, 6.);
    // The best 7 days stand alone: no earlier run lies wholly before them.
    let v = bests(&m, &s, DAY + 9, true)?;
    let roll = &v["Reading time/Best 7 days"].list;
    assert_eq!(
        (roll.len(), roll[0].to, roll[0].value as i64 / MIN),
        (1, DAY + 5, 240)
    );
    // Deleting the history takes the record away.
    m.db.apply(json!({"op":"retain","books":[]}))?;
    assert!(
        bests(&m, &s, DAY + 9, false)?["Reading time/Best day"]
            .list
            .is_empty()
    );
    Ok(())
}
#[test]
fn progress_journal_finish_needs_its_reading() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY - 3, "manual", "Listed", &["山"])?;
    // Every shelf book has 100 running characters.
    let long = |s: &mut Shelf, id: &str, n: u64| {
        let i = s.find(id).unwrap();
        s.books[i].length = n as i64 + 10;
        s.books[i].counted.known = n;
        s.books[i].counted.total = n + 10;
    };
    let mut s = finished(&[("a", DAY + 2), ("b", DAY + 4), ("c", DAY + 4)]);
    for id in ["a", "b", "c"] {
        long(&mut s, id, 60_000)
    }
    for d in 0..3 {
        m.sit(Sit {
            day: DAY + d,
            units: 20_000,
            minutes: 60,
            ..Default::default()
        })?;
    }
    for d in 3..5 {
        m.sit(Sit {
            day: DAY + d,
            book: "b",
            units: 30_000,
            minutes: 100,
            ..Default::default()
        })?;
    }
    // The last page of a book that was mostly read elsewhere.
    m.sit(Sit {
        day: DAY + 4,
        book: "c",
        units: 500,
        ..Default::default()
    })?;
    let v = bests(&m, &s, DAY + 9, false)?;
    let fast = &v["Books/Fastest finish"].list;
    assert_eq!(
        fast.iter().map(|b| b.book.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(fast[1].text.starts_with("2 days"));
    let p = m.page(&s, DAY + 9, "Records", json!({}))?;
    let t = labels(&p);
    assert!(
        t.contains("Fastest finish · 2 days") && t.contains("Before: 3 days"),
        "{t}"
    );
    Ok(())
}
#[test]
fn progress_journal_flow_crosses_sessions() -> Result<()> {
    let one = |id: &str, start: i64, min: i64, paused: i64| reading::Session {
        id: id.into(),
        book: "a".into(),
        title: String::new(),
        in_library: true,
        author: String::new(),
        genre: String::new(),
        day: DAY,
        start: start * MIN,
        end: (start + min) * MIN + paused,
        ms: min * MIN,
        units: 1000,
        mode: reading::Mode::Silent,
        coverage: None,
        style: None,
        out: None,
        paused,
        watched: false,
        looks: vec![],
        popup: 0,
    };
    let run = |v: Vec<reading::Session>| {
        bests::flow(&Data {
            sessions: v,
            looks: vec![],
            loose: 0,
        })
        .into_iter()
        .map(|f| f.1 / MIN)
        .collect::<Vec<_>>()
    };
    use reading::Data;
    assert_eq!(run(vec![one("1", 0, 20, 0), one("2", 21, 20, 0)]), [40]);
    assert_eq!(run(vec![one("1", 0, 20, 0), one("2", 25, 20, 0)]), [20, 20]);
    // A long pause inside breaks it, whatever its active time.
    assert_eq!(run(vec![one("1", 0, 30, 10 * MIN)]), Vec::<i64>::new());
    Ok(())
}
#[test]
fn progress_journal_timeline_repeats_nothing() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY - 40, "manual", "Listed", &[])?;
    m.sit(Sit {
        day: DAY - 35,
        ..Default::default()
    })?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    for _ in 0..2 {
        m.sit(Sit::default())?;
    }
    m.sit(Sit {
        day: DAY + 1,
        book: "b",
        ..Default::default()
    })?;
    let s = finished(&[("a", DAY)]);
    let p = m.page(&s, DAY + 3, "Timeline", json!({}))?;
    let t = labels(&p);
    assert_eq!(t.matches("Finished\nTitle a").count(), 1, "{t}");
    assert_eq!(t.matches("Friday · 2024-10-04").count(), 1);
    assert!(
        t.contains("20 min · 6,000 characters") && t.contains("1 new word\n山"),
        "{t}"
    );
    let keys = |p: &Value| {
        rows(p, "key")
            .iter()
            .map(|r| r["key"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let k = keys(&p);
    assert_eq!(k.len(), k.iter().collect::<Set<_>>().len());
    assert_eq!(
        p["zoom"],
        json!({"in":null,"out":{"line_zoom":"Month","page":0}})
    );
    // Months, and one opened. The groups keep their names.
    let p = m.page(&s, DAY + 3, "Timeline", json!({"line_zoom":"Month"}))?;
    assert_eq!(keys(&p), ["2024-10", "2024-08"]);
    let open = m.page(
        &s,
        DAY + 3,
        "Timeline",
        json!({"line_zoom":"Month","opened":["2024-10"]}),
    )?;
    let k = keys(&open);
    assert!(
        k.len() > 5 && k[0] == "2024-10" && k.last().unwrap() == "2024-08",
        "{k:?}"
    );
    assert_eq!(k.len(), k.iter().collect::<Set<_>>().len());
    let p = m.page(
        &s,
        DAY + 3,
        "Timeline",
        json!({"line_zoom":"Year","opened":["2024"]}),
    )?;
    assert!(
        labels(&p).contains("October 2024\n30 min on 2 days"),
        "{}",
        labels(&p)
    );
    let p = m.page(&s, DAY + 3, "Timeline", json!({"line_kind":"Books"}))?;
    assert_eq!(keys(&p).len(), 2);
    let p = m.page(&s, DAY + 3, "Timeline", json!({"line_kind":"Goals"}))?;
    assert!(labels(&p).contains("Nothing of this kind yet"));
    Ok(())
}
#[test]
fn progress_journal_recap_compares_equal_days() -> Result<()> {
    use recap::Period;
    let p = Period::at(false, DAY + 5, DAY + 5);
    // 1 to 9 October against 1 to 9 September.
    assert_eq!(
        (
            date(p.from),
            date(p.until),
            date(p.before.0),
            date(p.before.1)
        ),
        (
            "2024-10-01".into(),
            "2024-10-09".into(),
            "2024-09-01".into(),
            "2024-09-09".into()
        )
    );
    let p = Period::at(false, DAY - 20, DAY + 5);
    assert_eq!(
        (date(p.until), date(p.before.0), date(p.before.1)),
        (
            "2024-09-30".into(),
            "2024-08-01".into(),
            "2024-08-31".into()
        )
    );
    // 30 March days fit no longer than February.
    let day = hanstat_stats::stats::parse_ymd("2023-03-30").unwrap();
    assert_eq!(date(Period::at(false, day, day).before.1), "2023-02-28");
    let mut m = Sim::new()?;
    m.sit(Sit {
        day: DAY - 33,
        minutes: 10,
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY - 10,
        minutes: 60,
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY,
        minutes: 20,
        ..Default::default()
    })?;
    let s = finished(&[("a", DAY)]);
    let t = labels(&m.page(&s, DAY + 5, "Recap", json!({"shown":DAY+5}))?);
    assert!(
        t.contains(
            "Preview of the first 9 days. It is compared with the first 9 days of September 2024."
        ),
        "{t}"
    );
    // 60 minutes on 24 September are not part of it.
    assert!(
        t.contains("Reading time · 20 min\n10 min more (+100%)"),
        "{t}"
    );
    assert!(
        t.contains("Books finished · 1\n1 book more") && !t.contains("recorded since"),
        "{t}"
    );
    let t = labels(&m.page(&s, DAY + 5, "Recap", json!({"recap_by":"Year"}))?);
    assert!(
        t.contains("Reading time · 1h 30m") && !t.contains("Hardest"),
        "{t}"
    );
    let t = labels(&m.page(&s, DAY + 5, "Recap", json!({"shown":DAY-300}))?);
    assert!(t.contains("Nothing recorded in this period"), "{t}");
    Ok(())
}
#[test]
fn progress_journal_picture_hides_what_was_not_chosen() -> Result<()> {
    let mut m = Sim::new()?;
    let mut s = Shelf::default();
    let known = |_: &str| (true, false);
    for i in 0..300 {
        let id = format!("secret{i}");
        let title = format!("非常长的书名{i}{}", "很长".repeat(60));
        s.add(
            Edition {
                id: id.clone(),
                title,
                ..Default::default()
            },
            hanstat_reading_core::lang::Lang::Zh,
            true,
            false,
            &[("山".into(), 9)],
            None,
            known,
        );
        m.db.apply(json!({"op":"native","book":id,"lang":"zh","rows":[{"day":DAY,"ms":60000+i,"units":300}]}))?;
    }
    use shelf::Edition;
    let p = m.page(&s, DAY + 1, "Recap", json!({}))?;
    assert!(rows(&p, "image").is_empty());
    let page = rows(&p, "covers")[0];
    assert_eq!(
        (
            page["covers"].as_array().unwrap().len(),
            page["label"].clone()
        ),
        (24, json!("300 books read"))
    );
    let row = |m: &mut Sim, extra: Value| -> Result<Value> {
        let p = m.page(&s, DAY + 1, "Recap", join(json!({"card":true}), extra))?;
        Ok(rows(&p, "image")[0].clone())
    };
    let plain = row(&mut m, json!({}))?;
    let raw = plain.to_string();
    assert!(
        !raw.contains("secret") && !raw.contains("书名") && raw.contains("October 2024"),
        "{raw}"
    );
    let full = row(
        &mut m,
        json!({"card_covers":true,"card_titles":true,"card_name":"Reader","card_theme":"Latte"}),
    )?;
    let raw = full.to_string();
    assert!(raw.contains("secret") && raw.contains("书名") && raw.contains("Reader"));
    assert_eq!(full["image"]["back"], "#eff1f5");
    // Everything stays inside the picture, however much there is.
    for v in [&plain, &full] {
        for d in v["image"]["draw"].as_array().unwrap() {
            let (x, y, w, h) = match d["rect"].as_array() {
                Some(r) => (
                    r[0].as_i64().unwrap(),
                    r[1].as_i64().unwrap(),
                    r[2].as_i64().unwrap(),
                    r[3].as_i64().unwrap(),
                ),
                None => (
                    d["x"].as_i64().unwrap(),
                    d["y"].as_i64().unwrap(),
                    d["w"].as_i64().unwrap(),
                    d["size"].as_i64().unwrap(),
                ),
            };
            assert!(
                x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= 1080 && y + h <= 1350,
                "{d}"
            )
        }
    }
    // The switches do not outlive the visit, the look does.
    let p = m.page(&s, DAY + 1, "Recap", json!({"restore":true}))?;
    assert_eq!(
        (
            p["patch"]["card_covers"].clone(),
            p["patch"]["card_theme"].clone()
        ),
        (Value::Null, json!("Latte"))
    );
    let p = m.page(&s, DAY + 1, "Recap", json!({"card":true,"card_words":true}))?;
    assert!(
        p.to_string()
            .contains("No words were recorded in this period")
    );
    Ok(())
}
#[test]
fn progress_journal_picture_names_its_first_covers() -> Result<()> {
    let mut m = Sim::new()?;
    for (book, minutes) in [("a", 10), ("b", 40), ("c", 20)] {
        m.sit(Sit {
            book,
            minutes,
            ..Default::default()
        })?;
    }
    let s = finished(&[("a", DAY), ("c", DAY), ("d", DAY)]);
    let p = m.page(
        &s,
        DAY + 1,
        "Recap",
        json!({"card":true,"card_covers":true,"card_titles":true}),
    )?;
    let draw = rows(&p, "image")[0]["image"]["draw"]
        .as_array()
        .unwrap()
        .clone();
    let covers = draw
        .iter()
        .filter_map(|d| d["cover"].as_str())
        .collect::<Vec<_>>();
    let titles = draw
        .iter()
        .filter_map(|d| d["text"].as_str()?.strip_prefix("Title "))
        .collect::<Vec<_>>();
    assert_eq!(
        (covers, titles),
        (vec!["c", "a", "b"], vec!["c", "a", "b", "d"])
    );
    Ok(())
}
fn check(m: &mut Sim, s: &Shelf, day: i32) -> Result<Value> {
    m.db.view(
        json!({"op":"awards","lang":"zh","today":day,"clock":clock(noon(day)),"announce":true}),
        Some(s),
    )
}
#[test]
fn progress_journal_achievements_are_quiet_and_lasting() -> Result<()> {
    let mut m = Sim::new()?;
    m.sit(Sit {
        units: 120_000,
        minutes: 400,
        ..Default::default()
    })?;
    let s = finished(&[("a", DAY)]);
    assert_eq!(check(&mut m, &s, DAY)?, json!({"on":false}));
    let t = labels(&m.page(&s, DAY + 5, "Achievements", json!({}))?);
    assert!(t.contains("Achievements are off"), "{t}");
    // Turning them on settles the past without a word.
    let stamp = json!({"clock":clock(noon(DAY + 5))});
    let on = |to: &str| join(stamp.clone(), json!({"command":{"do":"awards","to":to}}));
    let p = m.page(&s, DAY + 5, "Achievements", on("all"))?;
    let t = labels(&p);
    assert!(
        t.contains("✓ 100,000 characters · 2024-10-04")
            && t.contains("✓ 1 book · 2024-10-04")
            && t.contains("✓ 120 minutes"),
        "{t}"
    );
    assert!(
        t.contains("Hidden achievement") && t.contains("points · "),
        "{t}"
    );
    assert!(check(&mut m, &s, DAY + 5)?["say"].is_null());
    // A new tier is announced once.
    m.sit(Sit {
        day: DAY + 6,
        units: 900_000,
        minutes: 700,
        ..Default::default()
    })?;
    let v = check(&mut m, &s, DAY + 6)?;
    assert_eq!(v["say"], "2 achievements · Lamp oil, 10 hours and 1 more");
    assert!(check(&mut m, &s, DAY + 6)?["say"].is_null());
    // The history goes, the tiers stay.
    m.db.apply(json!({"op":"retain","books":[]}))?;
    let t = labels(&m.page(&s, DAY + 7, "Achievements", stamp.clone())?);
    assert!(
        t.contains("✓ 1,000,000 characters") && t.contains("0 characters so far"),
        "{t}"
    );
    // Their day is on the timeline and in the day view.
    let t = labels(&m.page(
        &s,
        DAY + 7,
        "Timeline",
        json!({"line_kind":"Achievements","day":DAY+6}),
    )?);
    assert_eq!(
        t.matches("Achievement · Long road, 1,000,000 characters")
            .count(),
        2,
        "{t}"
    );
    let t = labels(&m.page(&s, DAY + 7, "Achievements", on("reset"))?);
    assert!(t.contains("Achievements are off"));
    let t = labels(&m.page(&s, DAY + 7, "Achievements", on("today"))?);
    assert!(
        t.contains("0 of") && t.contains("Counted from 2024-10-11"),
        "{t}"
    );
    Ok(())
}
#[test]
fn progress_journal_achievements_meet_on_two_devices() -> Result<()> {
    let give = |from: &mut Sim, to: &mut Sim| -> Result<()> {
        let mut cursor = json!(0);
        for _ in 0..100 {
            let p = from
                .db
                .apply(json!({"op":"page","category":1,"cursor":cursor}))?;
            if p["done"] == true {
                return Ok(());
            }
            to.db
                .apply(json!({"op":"receive","category":1,"chunk":p}))?;
            cursor = p["cursor"].clone();
        }
        panic!("The pages never end")
    };
    let s = finished(&[("a", DAY)]);
    let (mut a, mut b) = (Sim::new()?, Sim::new()?);
    let turn = |m: &mut Sim, to: &str| {
        m.page(
            &s,
            DAY + 1,
            "Achievements",
            json!({"clock":clock(noon(DAY+1)),"command":{"do":"awards","to":to}}),
        )
    };
    for m in [&mut a, &mut b] {
        m.sit(Sit {
            minutes: 40,
            ..Default::default()
        })?;
        turn(m, "all")?;
    }
    give(&mut a, &mut b)?;
    give(&mut b, &mut a)?;
    for m in [&mut a, &mut b] {
        let t = labels(&m.page(
            &s,
            DAY + 1,
            "Achievements",
            json!({"clock":clock(noon(DAY+1))}),
        )?);
        // First book and 30 minutes without a break, ten points each, once.
        assert!(t.contains("2 of") && t.contains("20 points"), "{t}");
        assert!(check(m, &s, DAY + 1)?["say"].is_null());
    }
    // A reset on one side also ends what the other still sends.
    turn(&mut a, "reset")?;
    give(&mut a, &mut b)?;
    assert_eq!(check(&mut b, &s, DAY + 1)?, json!({"on":false}));
    Ok(())
}
/// Every page, in every language, on a new profile, on one that only read, and
/// on one whose Anki scan failed. No page may fail or invent a review.
#[test]
fn progress_every_page_opens_without_anki() -> Result<()> {
    let empty = Shelf::default();
    let full = finished(&[("a", DAY)]);
    for case in ["new", "read", "failed scan"] {
        let mut m = Sim::new()?;
        if case != "new" {
            m.sit(Sit {
                minutes: 40,
                ..Default::default()
            })?;
        }
        if case == "failed scan" {
            m.db.apply(json!({"op":"scan","source":"anki:x","lang":"zh","clock":clock(noon(DAY)),"groups":[],"failed":true}))?;
        }
        let shelf = if case == "new" { &empty } else { &full };
        for lang in hanstat_reading_core::lang::Lang::ALL {
            for tab in super::super::SECTIONS.iter().flat_map(|s| s.1) {
                let q = json!({"op":"lexicon","lang":lang.tag(),"today":DAY+1,"clock":clock(noon(DAY+1)),"tab":tab});
                let page =
                    m.db.view(q, Some(shelf))
                        .map_err(|e| format!("{case}, {}, {tab}: {e}", lang.tag()))?;
                let said = page["rows"].to_string();
                assert!(
                    page["rows"].as_array().unwrap().len() > 2,
                    "{case}, {}, {tab}: {said}",
                    lang.tag()
                );
                assert!(
                    !said.contains("NaN") && !said.contains("inf%"),
                    "{case}, {}, {tab}: {said}",
                    lang.tag()
                )
            }
        }
        let words = m.db.apply(json!({"op":"status","lang":"zh"}))?;
        assert_eq!(words["changes"], 0, "{case}")
    }
    Ok(())
}

/// Every patch a page offers, wherever it sits in a row.
fn links(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|v| links(v, out)),
        Value::Object(o) => {
            for (k, v) in o {
                match k.as_str() {
                    "patch" if v.is_object() => out.push(v.clone()),
                    "picks" => out.extend(
                        v.as_array()
                            .unwrap()
                            .iter()
                            .filter(|p| p.is_object())
                            .cloned(),
                    ),
                    _ => links(v, out),
                }
            }
        }
        _ => {}
    }
}
/// Follows each link of each page, and one link of each kind found there.
/// `HANSTAT_EVERY_LINK` follows all of those too, about 70 s in a dev build.
#[test]
fn progress_every_link_opens() -> Result<()> {
    let mut m = Sim::new()?;
    let today = 20_100;
    let words = ["山", "水", "鹤", "阅读", "雪", "灯塔", "故事", "远航"];
    m.scan(DAY - 5, "manual", "Listed", &words[..2])?;
    for i in 0..24 {
        let book = ["a", "b", "c"][i as usize % 3];
        let base = i as u32 % 12;
        let text = (0..30)
            .map(|p| {
                (0..20)
                    .map(|k| words[(p * 3 + k + i as usize) % 8])
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect::<Vec<_>>();
        m.sit(Sit {
            day: DAY + i * 4,
            book,
            minutes: 30,
            units: 9000,
            listening: i % 6 == 5,
            text: text
                .iter()
                .enumerate()
                .map(|(p, t)| (base, p as u32, t.as_str()))
                .collect(),
            looks: (0..5)
                .map(|k| {
                    (
                        60 + k * 90,
                        words[2 + k as usize],
                        5,
                        Some((base, k as u32, 0)),
                    )
                })
                .collect(),
            ..Default::default()
        })?;
        if i % 8 == 7 {
            m.scan(
                DAY + i * 4,
                "manual",
                "Listed",
                &words[..3 + i as usize / 8],
            )?;
        }
    }
    for (kind, day, word) in [
        ("save", 3, "鹤"),
        ("card", 4, "鹤"),
        ("save", 9, "灯塔"),
        ("attempt", 10, "灯塔"),
    ] {
        m.db.apply(json!({"op":"event","kind":kind,"lang":"zh","book":"a","word":word,"clock":clock(noon(DAY + day))}))?;
    }
    let file = include_str!("../../reviews-fixture.json");
    let token =
        m.db.apply(json!({"op":"reviews","action":"stage","lang":"zh","file":file}))?["token"]
            .clone();
    m.db.apply(json!({"op":"reviews","action":"commit","lang":"zh","token":token,"clock":clock(noon(today))}))?;
    for (metric, target) in [("Vocabulary", 50), ("Volume", 100_000), ("Reading", 600)] {
        m.db.apply(json!({"op":"goals","action":"create","lang":"zh","today":DAY,"clock":clock(noon(DAY)),
            "draft":{"metric":metric,"scope":"language","books":[],"target":target,"start":date(DAY),"deadline":date(today + 60)}}))?;
    }
    let shelf = finished(&[("a", DAY + 84), ("b", DAY + 88)]);
    let start = json!({"op":"lexicon","lang":"zh","today":today,"clock":clock(noon(today)),"tracker":{"goals":[[DAY,20,0]],"listening":true}});
    let mut queue = std::collections::VecDeque::new();
    for tab in super::super::SECTIONS
        .iter()
        .flat_map(|s| s.1)
        .chain(&["Import"])
    {
        queue.push_back((0, tab.to_string(), join(start.clone(), json!({"tab":tab}))))
    }
    let every = std::env::var_os("HANSTAT_EVERY_LINK").is_some();
    // Days, words and page numbers differ within a kind, names of choices do not.
    let kind = |tab: &str, patch: &Value| {
        let parts = patch
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| match v.as_str() {
                Some(s) if k != "word" && k != "day" => {
                    format!("{k}={}", s.split(':').next().unwrap())
                }
                _ => format!("{k}:{}", v.is_null()),
            });
        format!("{tab} {}", parts.collect::<Vec<_>>().join(","))
    };
    let tab_of = |q: &Value| q["tab"].as_str().unwrap_or_default().to_owned();
    let mut offered = vec![];
    let mut kinds = Set::new();
    let (mut seen, mut tabs) = (Set::new(), Map::<String, usize>::new());
    while let Some((depth, way, q)) = queue.pop_front() {
        if !seen.insert(q.to_string()) {
            continue;
        }
        let page =
            m.db.view(q.clone(), Some(&shelf))
                .map_err(|e| format!("{way}: {e}\n{q}"))?;
        // The Filters button opens choices, and never leads away from the page.
        if let Some(f) = page["board"].get("filters") {
            let menu = f["menu"].as_array().ok_or(format!("{way}: {f}"))?;
            assert!(menu.iter().any(|b| b["on"] == true), "{way}: {f}");
            for b in menu.iter().filter(|b| b["off"] != true) {
                let p = b["patch"].as_object().ok_or(format!("{way}: {b}"))?;
                assert!(
                    !p.contains_key("more") && !p.contains_key("tab"),
                    "{way}: {b}"
                )
            }
            if depth == 0 {
                offered.push(tab_of(&q));
            }
        }
        let said = page["rows"].to_string();
        assert!(
            page["rows"].as_array().unwrap().len() > 1,
            "{way}: an empty page\n{q}"
        );
        assert!(
            !said.contains("NaN") && !said.contains("inf%") && !said.contains("null%"),
            "{way}: {said}"
        );
        *tabs.entry(field(&q, "tab", "").into()).or_default() += 1;
        if depth == 2 {
            continue;
        }
        let mut found = vec![];
        links(&page["rows"], &mut found);
        for patch in found {
            if !every && depth == 1 && !kinds.insert(kind(field(&q, "tab", ""), &patch)) {
                continue;
            }
            queue.push_back((
                depth + 1,
                format!("{way} > {patch}"),
                join(q.clone(), patch),
            ))
        }
    }
    println!("{} pages {tabs:?}", seen.len());
    println!("Filters on {offered:?}");
    for tab in [
        "Vocabulary",
        "Cohorts",
        "Pace",
        "Coverage",
        "Unlocked",
        "Mining",
    ] {
        assert!(offered.iter().any(|t| t == tab), "{tab}: {offered:?}")
    }
    assert!(seen.len() > 300);
    Ok(())
}

use super::*;

fn info(id: &str) -> Edition {
    Edition {
        id: id.into(),
        title: format!("Title {id}"),
        author: "作者".into(),
        series: "系列".into(),
        settings: "test".into(),
        ..Default::default()
    }
}
fn scan(db: &mut Store, day: i32, words: &[&str]) -> Result<()> {
    db.apply(
        json!({"op":"scan","source":"manual","lang":"zh","fold":true,
        "clock":{"at":i64::from(day)*86400000+1},"groups":[{"status":"Listed","words":words}]}),
    )?;
    Ok(())
}
const DAY: i32 = 20000;
/// Three books share 朋友. Two hard ones do not. 林黛玉 is a name.
fn shelf(known: &[&str]) -> Shelf {
    let mut s = Shelf::default();
    let books: [(&str, &[(&str, u32)]); 5] = [
        (
            "a",
            &[
                ("朋友", 20),
                ("你", 70),
                ("書", 5),
                ("开", 5),
                ("林黛玉", 30),
            ],
        ),
        ("b", &[("朋友", 10), ("你", 80), ("难", 10)]),
        ("c", &[("朋友", 30), ("你", 50), ("茶", 19), ("独", 1)]),
        ("x", &[("艰", 60), ("涩", 40)]),
        ("y", &[("艰", 10), ("深", 90)]),
    ];
    for (id, words) in books {
        let words = words
            .iter()
            .map(|(w, n)| (w.to_string(), *n))
            .collect::<Vec<_>>();
        // Two sections: the opening holds the first half of every word.
        let hits = words
            .iter()
            .map(|(_, n)| vec![(0, n / 2), (1, n - n / 2)])
            .collect::<Vec<_>>();
        s.add(
            info(id),
            Lang::Zh,
            true,
            true,
            &words,
            Some(Places {
                sections: &[(0, 20000), (20000, 20000)],
                hits: &hits,
            }),
            |w| {
                (
                    known.contains(&hanstat_reading_core::knowledge::fold(w, true).as_str()),
                    w == "林黛玉",
                )
            },
        );
    }
    s.missing(info("gone"));
    s
}
fn ask(db: &mut Store, s: &Shelf, tab: &str, extra: Value) -> Result<Value> {
    let mut q = json!({"op":"lexicon","lang":"zh","today":DAY+10,"tab":tab});
    for (k, v) in extra.as_object().unwrap() {
        q[k] = v.clone()
    }
    db.view(q, Some(s))
}
#[test]
fn progress_shelf_transfer_excludes_word_lost_before_finish() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    scan(&mut db, DAY + 8, &["你", "朋友"])?;
    scan(&mut db, DAY + 9, &["你"])?;
    db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[{"day":DAY+7,"ms":60000},{"day":DAY+9,"ms":60000}]}))?;
    let s = shelf(&["你"]);
    let t = ask(&mut db, &s, "Transfer", json!({"book":"a"}))?;
    let row = t["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["label"].as_str())
        .find(|s| s.starts_with("Title b"))
        .unwrap();
    assert!(row.contains("+10.00 if learned"), "{row}");
    assert!(!row.contains("points gained"), "{row}");
    // Without a book the last one read answers. One asked for is not swapped.
    let t = ask(&mut db, &s, "Transfer", json!({}))?;
    assert_eq!(t["board"]["main"][0]["cover"], "a");
    let t = ask(&mut db, &s, "Transfer", json!({"book":"b"}))?;
    let top = &t["board"]["main"][0];
    assert_eq!(top["value"], "Choose a book");
    assert_eq!(top["sub"], "No reading recorded for Title b yet");
    Ok(())
}
#[test]
fn progress_shelf_transfer_follows_rekey() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    db.apply(json!({"op":"native","book":"old","lang":"zh","rows":[{"day":DAY+7,"ms":60000}]}))?;
    db.apply(json!({"op":"alias","old":"old","book":"a"}))?;
    let s = shelf(&["你"]);
    let t = ask(&mut db, &s, "Transfer", json!({"book":"a"}))?;
    assert!(t.to_string().contains("in this book"), "{t}");
    Ok(())
}
#[test]
fn progress_shelf_opening_import_is_not_learning() {
    let mut s = Shelf::default();
    let words = vec![
        ("甲".into(), 18000),
        ("乙".into(), 2000),
        ("丙".into(), 180000),
    ];
    s.add(
        info("a"),
        Lang::Zh,
        false,
        false,
        &words,
        Some(Places {
            sections: &[(0, 20000), (20000, 180000)],
            hits: &[vec![(0, 18000)], vec![(0, 2000)], vec![(1, 180000)]],
        }),
        |_| (true, false),
    );
    let moves =
        [(1, "甲", 2), (2, "乙", 3), (2, "丙", 0)].map(|(day, key, reason): (_, &str, _)| {
            Movement {
                day,
                key: key.into(),
                word: key.into(),
                form: key.into(),
                segment: 2,
                kind: "",
                sign: 1,
                reason: REASONS[reason].into(),
            }
        });
    let t = s.replay(&moves, Some(1), 2).unwrap();
    let crossing = t
        .crossings(
            &s,
            0,
            Rule {
                whole: 95,
                opening: 100,
                density: 1000,
            },
            2,
        )
        .unwrap();
    assert_eq!(
        crossing.cause, "Source selection",
        "opening is only 90% without the list import"
    );
}
#[test]
fn progress_shelf_frozen_set_detects_segmenter_change() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let make = |settings: &str| {
        let mut s = Shelf::default();
        let mut b = info("z");
        b.settings = settings.into();
        s.add(
            b,
            Lang::Zh,
            false,
            false,
            &[("我".into(), 123)],
            None,
            |_| (true, false),
        );
        s
    };
    let clock = json!({"at":i64::from(DAY+10)*86400000});
    let m = ask(
        &mut db,
        &make("LTP perceptron"),
        "Coverage",
        json!({"command":{"do":"freeze","clock":clock}}),
    )?;
    let id = m["patch"]["set"].as_str().unwrap();
    let same = ask(
        &mut db,
        &make("ltp-kiwi"),
        "Coverage",
        json!({"set":id,"blocked":true}),
    )?;
    assert!(
        same.to_string().contains("1 of 1 book comparable"),
        "{same}"
    );
    let p = ask(
        &mut db,
        &make("jieba"),
        "Coverage",
        json!({"set":id,"blocked":true}),
    )?;
    assert!(
        p.to_string().contains("Analysis settings changed"),
        "settings change not reported"
    );
    Ok(())
}
#[test]
fn progress_shelf_counts_like_the_overview() {
    let s = shelf(&["你", "朋友", "书"]);
    // 開 counts, the unknown name does not. 書 and 书 are one word.
    assert_eq!(s.coverage("a"), Some((95, 100)));
    assert_eq!(s.books[0].name_tokens, 30);
    // 独 occurs once and is left out.
    assert_eq!(s.coverage("c"), Some((80, 99)));
    assert_eq!(s.coverage("gone"), None);
    assert!(!s.books[5].profiled);
    // A known name counts on both sides.
    let named = shelf(&["你", "林黛玉"]);
    assert_eq!(named.coverage("a"), Some((100, 130)));
    let c = s.books[0].counted;
    assert!(s.books[0].complete);
    assert_eq!((c.opening, c.start), (49000, 47000));
    // One analysis, whatever order the platform keeps it in.
    let mut t = Shelf::default();
    let w = [("你".to_owned(), 2), ("好".to_owned(), 3)];
    let r = [w[1].clone(), w[0].clone()];
    for words in [&w, &r] {
        t.add(info("z"), Lang::Zh, true, false, words, None, |_| {
            (false, false)
        });
    }
    assert_eq!(t.books[0].content, t.books[1].content);
    assert!(!t.books[0].complete);
}
#[test]
fn progress_shelf_replay_matches_a_full_recount() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let days: [&[&str]; 5] = [
        &["你"],
        &["你", "朋友"],
        &["你", "林黛玉"],
        &["你", "朋友", "書", "艰"],
        &["你", "朋友", "书"],
    ];
    for (i, words) in days.iter().enumerate() {
        scan(&mut db, DAY + i as i32, words)?
    }
    let s = shelf(&["你", "朋友", "书"]);
    let t = s.timeline(&db.0, "zh", DAY + 10)?;
    assert!(t.observed);
    assert_eq!(t.first, DAY);
    for (i, words) in days.iter().enumerate() {
        let known = words
            .iter()
            .map(|w| hanstat_reading_core::knowledge::fold(w, true))
            .collect::<Vec<_>>();
        let full = shelf(&known.iter().map(String::as_str).collect::<Vec<_>>());
        for (b, book) in full.books.iter().enumerate().take(5) {
            assert_eq!(
                t.at(&s, b, DAY + i as i32),
                Some(book.counted),
                "book {b} day {i}"
            );
        }
    }
    // Before the first record there is no value, not a zero.
    assert_eq!(t.at(&s, 0, DAY - 1), None);
    assert_eq!(t.at(&s, 5, DAY + 5), None);
    // One word changed three books and left the others alone.
    let (a, b) = (DAY, DAY + 1);
    for (i, changed) in [true, true, true, false, false].into_iter().enumerate() {
        assert_eq!(t.at(&s, i, a) != t.at(&s, i, b), changed)
    }
    assert!(Arc::ptr_eq(&t, &s.timeline(&db.0, "zh", DAY + 10)?));
    Ok(())
}
#[test]
fn progress_shelf_crossings_name_their_cause() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    scan(&mut db, DAY + 2, &["你", "朋友"])?;
    db.apply(json!({"op":"scan","source":"lists","lang":"zh","fold":true,"clock":{"at":i64::from(DAY)*86400000+9},"groups":[{"id":"my","status":"Listed","words":["独"]}]}))?;
    db.apply(json!({"op":"scan","source":"lists","lang":"zh","fold":true,"clock":{"at":i64::from(DAY+4)*86400000},
        "groups":[{"id":"my","status":"Listed","words":["独","艰","涩"]}]}))?;
    let s = shelf(&["你", "朋友", "艰", "涩"]);
    let t = s.timeline(&db.0, "zh", DAY + 10)?;
    let rule = Rule::parse("80/0/1000").unwrap();
    let get = |i| t.crossings(&s, i, rule, DAY + 10);
    let a = get(0).unwrap();
    assert_eq!((a.first, a.cause, a.now), (DAY + 2, "Learning", true));
    assert_eq!(a.before.unwrap().known, 70);
    assert_eq!(get(1).unwrap().cause, "Accessible at baseline");
    let x = get(3).unwrap();
    assert_eq!((x.first, x.cause), (DAY + 4, "Source selection"));
    assert!(get(4).is_none());
    assert_eq!(Rule::parse("0/0/5"), None);
    assert_eq!(Rule::parse(&rule.text()), Some(rule));
    let feed = ask(&mut db, &s, "Unlocked", json!({"whole":80,"density":1000}))?.to_string();
    assert!(
        feed.contains("Title a") && !feed.contains("Title x ·"),
        "{feed}"
    );
    assert!(feed.contains("70.0% the day before"));
    let other = ask(
        &mut db,
        &s,
        "Unlocked",
        json!({"whole":80,"density":1000,"cause":"Other changes"}),
    )?
    .to_string();
    assert!(other.contains("Title x") && other.contains("Source selection"));
    Ok(())
}
#[test]
fn progress_shelf_plan_is_the_shortest_prefix() {
    let s = shelf(&["你"]);
    let (b, terms) = (&s.books[0], s.terms(0).unwrap());
    let p = plan(b, &terms, 90, 0, b.counted, |k| terms[k].known);
    assert_eq!(p.words.len(), 1);
    assert_eq!(p.words[0].1.shown.as_ref(), "朋友");
    assert!(p.possible && p.curve.last().unwrap().known == 90);
    // Names are never on the list, and everything else reaches 100%.
    let all = plan(b, &terms, 100, 100, b.counted, |k| terms[k].known);
    assert!(all.possible && all.words.iter().all(|w| !w.1.name));
    assert_eq!(all.words.len(), 3);
    assert_eq!(b.counted.known, 70);
}
#[test]
fn progress_shelf_sets_freeze_and_report_what_changed() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    let s = shelf(&["你"]);
    let clock = json!({"at":i64::from(DAY+10)*86400000});
    let made = ask(
        &mut db,
        &s,
        "Coverage",
        json!({"set":"picked","picked":["a","b","gone"],"command":{"do":"freeze","clock":clock}}),
    )?;
    let set = made["patch"]["set"].clone();
    assert!(set.as_str().unwrap().starts_with("frozen:"));
    assert!(
        made.to_string().contains("2 of 3 books comparable"),
        "{made}"
    );
    // The second book was analysed again, the first got a new id.
    db.apply(json!({"op":"alias","old":"a","book":"a2"}))?;
    // The replaced book was added again: it counts as itself.
    let back = ask(&mut db, &s, "Coverage", json!({"set":set}))?.to_string();
    assert!(back.contains("2 of 3 books comparable"), "{back}");
    let mut later = Shelf::default();
    later.add(
        info("a2"),
        Lang::Zh,
        true,
        true,
        &[
            ("朋友", 20),
            ("你", 70),
            ("書", 5),
            ("开", 5),
            ("林黛玉", 30),
        ]
        .map(|(w, n)| (w.to_owned(), n)),
        Some(Places {
            sections: &[(0, 20000), (20000, 20000)],
            hits: &[
                vec![(0, 10), (1, 10)],
                vec![(0, 35), (1, 35)],
                vec![(0, 2), (1, 3)],
                vec![(0, 2), (1, 3)],
                vec![(0, 15), (1, 15)],
            ],
        }),
        |w| (w == "你", w == "林黛玉"),
    );
    later.add(
        info("b"),
        Lang::Zh,
        true,
        true,
        &[("你".to_owned(), 9)],
        None,
        |_| (true, false),
    );
    let r = ask(
        &mut db,
        &later,
        "Coverage",
        json!({"set":set,"blocked":true}),
    )?
    .to_string();
    assert!(r.contains("1 of 3 books comparable"), "{r}");
    assert!(r.contains("Text or word cutting changed") && r.contains("Not in this Library"));
    assert!(r.contains("recorded 70.0%"));
    // The other device has the same set after one page.
    let mut peer = Store::open(Path::new(":memory:"))?;
    let page = db.apply(json!({"op":"page","category":1}))?;
    peer.apply(json!({"op":"receive","category":1,"chunk":page}))?;
    scan(&mut peer, DAY, &["你"])?;
    let q = json!({"set":set});
    assert!(
        ask(&mut peer, &s, "Coverage", q)?
            .to_string()
            .contains("2 of 3 books comparable")
    );
    // Goals still parse beside the new records.
    peer.apply(
        json!({"op":"goals","action":"list","lang":"zh","today":DAY,"known":1,"clock":clock}),
    )?;
    // Remembered filters come back, a page number does not.
    ask(
        &mut db,
        &s,
        "Coverage",
        json!({"measure":"Unknown words","page":3}),
    )?;
    let q = json!({"op":"lexicon","lang":"zh","today":DAY+10,"restore":true});
    let back = db.apply(q)?;
    assert_eq!(back["need"], "shelf");
    assert_eq!(back["patch"]["measure"], "Unknown words");
    assert!(back["patch"]["page"].is_null() && back["remember"].is_null());
    Ok(())
}
#[test]
fn progress_shelf_prepare_and_transfer() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    scan(&mut db, DAY + 9, &["你", "朋友"])?;
    db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[{"day":DAY+8,"ms":60000,"units":200},{"day":DAY+9,"ms":60000,"units":200}]}))?;
    let s = shelf(&["你", "朋友"]);
    let r = ask(
        &mut db,
        &s,
        "Prepare",
        json!({"book":"a","target":95,"by":date(DAY+13),"others":true}),
    )?;
    let text = r.to_string();
    assert!(text.contains("1 word to learn to reach 95%"), "{text}");
    assert!(text.contains("70.0% on") && text.contains("90.0% today"));
    assert!(text.contains("Required pace · 1 word a day for 4 days"));
    // 朋友 was on this book's list, so it is evidence for this book.
    assert!(text.contains("1 in 10 days"), "{text}");
    let hard = ask(&mut db, &s, "Prepare", json!({"book":"x","target":98}))?.to_string();
    assert!(hard.contains("No estimate"), "{hard}");
    let t = ask(&mut db, &s, "Transfer", json!({"book":"a"}))?.to_string();
    assert!(t.contains("70.0% → 90.0% in this book"), "{t}");
    assert!(t.contains("contact not recorded") && t.contains("1 confirmed"));
    assert!(t.contains("Title b\\n+10.00 points gained"), "{t}");
    Ok(())
}
#[test]
fn progress_shelf_goals_follow_coverage_without_the_analysis() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    let s = shelf(&["你"]);
    let clock = json!({"at":i64::from(DAY+10)*86400000});
    let draft = json!({"metric":"Coverage","scope":"book","books":["a"],"label":"Title a"});
    let made = ask(
        &mut db,
        &s,
        "Goal",
        json!({"draft":draft,"goal_target":"90","goal_by":date(DAY+30),
        "command":{"do":"goal","clock":clock}}),
    )?;
    assert_eq!(made["patch"]["made"], "yes", "{made}");
    let draft =
        json!({"metric":"Accessible","scope":"language","books":[],"label":"","rule":"85/0/1000"});
    ask(
        &mut db,
        &s,
        "Goal",
        json!({"draft":draft,"goal_target":"2","command":{"do":"goal","clock":clock}}),
    )?;
    let list =
        |day: i32| json!({"op":"goals","action":"list","lang":"zh","today":day,"clock":clock});
    let get = |v: &Value, m: &str| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["definition"]["metric"] == m)
            .unwrap()
            .clone()
    };
    // The stored series answers without an analysis.
    let r = db.apply(list(DAY + 10))?;
    assert!(r["need"].is_null());
    assert_eq!(get(&r, "Coverage")["evaluation"]["value"], 70);
    assert_eq!(get(&r, "Accessible")["evaluation"]["value"], 0);
    // New evidence makes it stale. Today is unknown until the analysis is read.
    scan(&mut db, DAY + 12, &["你", "朋友"])?;
    let r = db.apply(list(DAY + 12))?;
    assert_eq!(r["need"], "shelf");
    assert!(get(&r, "Coverage")["evaluation"]["value"].is_null());
    let s = shelf(&["你", "朋友"]);
    let r = db.view(list(DAY + 12), Some(&s))?;
    assert_eq!(get(&r, "Coverage")["status"], "Completed", "{r}");
    assert_eq!(
        get(&r, "Coverage")["evaluation"]["outcome"]["crossed"],
        DAY + 12
    );
    assert_eq!(get(&r, "Accessible")["evaluation"]["value"], 2);
    // A rule that means nothing is refused, and so is more than 100%.
    for draft in [
        json!({"metric":"Accessible","scope":"language","books":[],"rule":"x"}),
        json!({"metric":"Coverage","scope":"book","books":["a"]}),
    ] {
        assert!(
            ask(
                &mut db,
                &s,
                "Goal",
                json!({"draft":draft,"goal_target":"101","command":{"do":"goal","clock":clock}})
            )
            .is_err()
        );
    }
    Ok(())
}
#[test]
fn progress_shelf_sets_come_from_every_source() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    let mut s = shelf(&["你"]);
    s.books[0].info.author = "另一人".into();
    s.books[1].info.series = "别的".into();
    s.books[2].info.collections = vec!["架 · 甲".into()];
    let clock = json!({"at":i64::from(DAY+10)*86400000});
    for (set, picked, n) in [
        ("Series:系列", json!([]), "4 of 5 books"),
        ("Authors:另一人", json!([]), "1 of 1 book"),
        ("Collections:架 · 甲", json!([]), "1 of 1 book"),
        ("picked", json!(["b"]), "1 of 1 book"),
        ("", json!([]), "5 of 6 books"),
    ] {
        let q = json!({"set":set,"picked":picked,"command":{"do":"freeze","clock":clock}});
        let made = ask(&mut db, &s, "Coverage", q)?;
        let id = made["patch"]["set"].as_str().unwrap().to_owned();
        assert!(id.starts_with("frozen:"));
        assert!(
            made.to_string().contains(&format!("{n} comparable")),
            "{set}: {made}"
        );
        // A later book joins the live set and never the fixed one.
        let mut more = shelf(&["你"]);
        more.missing(info("new"));
        let r = ask(&mut db, &more, "Coverage", json!({"set":id}))?.to_string();
        assert!(r.contains(&format!("{n} comparable")), "{set}: {r}");
    }
    Ok(())
}
#[test]
fn progress_shelf_new_books_are_not_learning() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    scan(&mut db, DAY + 2, &["你", "朋友"])?;
    let mut s = shelf(&["你", "朋友"]);
    s.books[0].info.added = Some(DAY + 5);
    s.books[2].info.added = Some(DAY + 1);
    let t = s.timeline(&db.0, "zh", DAY + 10)?;
    let rule = Rule::parse("80/0/1000").unwrap();
    let cause = |i| t.crossings(&s, i, rule, DAY + 10).unwrap().cause;
    assert_eq!(cause(0), "Added when already accessible");
    assert_eq!(cause(2), "Learning");
    // The word was lost again: the first crossing stays, the rule fails now.
    scan(&mut db, DAY + 6, &["你"])?;
    let s = shelf(&["你"]);
    let t = s.timeline(&db.0, "zh", DAY + 10)?;
    let x = t.crossings(&s, 0, rule, DAY + 10).unwrap();
    assert_eq!((x.first, x.now), (DAY + 2, false));
    // Another analysis is measured over the whole history. It adds no
    // crossing on the day it was made.
    let mut again = Shelf::default();
    let words = [("你".to_owned(), 90), ("难".to_owned(), 10)];
    again.add(info("a"), Lang::Zh, true, true, &words, None, |w| {
        (w == "你", false)
    });
    let t = again.timeline(&db.0, "zh", DAY + 10)?;
    let x = t.crossings(&again, 0, rule, DAY + 10).unwrap();
    assert_eq!((x.first, x.cause), (DAY, "Accessible at baseline"));
    Ok(())
}
#[test]
fn progress_shelf_plan_opening_and_preparatory_books() -> Result<()> {
    // The opening is hard, the rest is easy.
    let words = [("你", 900), ("难", 40), ("艰", 30), ("涩", 30)]
        .map(|(w, n): (&str, u32)| (w.to_owned(), n));
    let mut one = Shelf::default();
    let hits = [
        vec![(0, 50), (1, 850)],
        vec![(1, 40)],
        vec![(0, 30)],
        vec![(0, 20), (1, 10)],
    ];
    let places = || {
        Some(Places {
            sections: &[(0, 100), (100, 20000)],
            hits: &hits,
        })
    };
    let known = |w: &str| (w == "你", false);
    one.add(info("a"), Lang::Zh, true, true, &words, places(), known);
    let (b, terms) = (&one.books[0], one.terms(0)?);
    let names = |p: &Plan| {
        p.words
            .iter()
            .map(|w| w.1.shown.to_string())
            .collect::<Vec<_>>()
    };
    let whole = plan(b, &terms, 94, 0, b.counted, |k| terms[k].known);
    assert_eq!(names(&whole), ["难"]);
    let both = plan(b, &terms, 94, 100, b.counted, |k| terms[k].known);
    assert!(both.possible && both.curve.last().unwrap().first() >= 100.);
    assert!(names(&both).contains(&"艰".to_owned()));
    // No smaller number of words reaches the target.
    for n in 0..3usize {
        let gain = [40, 30, 30][..n].iter().sum::<u64>();
        let need = plan(b, &terms, 95, 0, b.counted, |k| terms[k].known)
            .words
            .len();
        assert_eq!(900 + gain >= 950, n >= need);
    }
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    // An opening that was never measured does not block the whole book.
    let mut flat = Shelf::default();
    flat.add(info("a"), Lang::Zh, true, true, &words, None, known);
    let q = json!({"book":"a","target":94,"start_target":90,"perday":2,"by":""});
    let r = ask(&mut db, &flat, "Prepare", q)?.to_string();
    assert!(r.contains("no measured opening") && r.contains("1 word to learn to reach 94%"));
    assert!(!r.contains("out of reach"), "{r}");
    assert!(r.contains("What if · 2 a day reaches 94% on") && r.contains("not a prediction"));
    // Earlier volumes come first, later ones never, then the largest overlap.
    let mut s = shelf(&["你"]);
    for (i, v) in [(0, 20), (1, 10), (2, 30)] {
        s.books[i].info.volume = Some(v)
    }
    s.books[3].info.series = String::new();
    s.books[4].info.series = String::new();
    let q = json!({"book":"a","target":100,"others":true});
    let r = ask(&mut db, &s, "Prepare", q)?.to_string();
    assert!(r.contains("Earlier in the series · Title b"), "{r}");
    // The menu of other books may name them, the suggestions may not.
    let r = ask(
        &mut db,
        &s,
        "Prepare",
        json!({"book":"a","target":100,"others":true}),
    )?["rows"]
        .to_string();
    assert!(!r.contains("Title c") && !r.contains("Title x"));
    s.books[2].info.series = String::new();
    let q = json!({"book":"a","target":100,"others":true});
    let r = ask(&mut db, &s, "Prepare", q)?.to_string();
    assert!(r.contains("\"label\":\"Title c") && r.find("Title b") < r.find("Title c"));
    Ok(())
}
/// Opening or copying a book makes a newer file. The first date stays.
#[test]
fn progress_shelf_added_day_only_moves_back() {
    let path = std::env::temp_dir().join(format!("progress-books-{}.json", std::process::id()));
    let file = Path::new("missing.txt");
    let seen = |added| {
        let mut a = Authors::open(&path);
        let mut i = info("a");
        i.added = added;
        a.fill(
            &mut i,
            file,
            Unsaid {
                author: true,
                series: true,
            },
        );
        a.save();
        i.added
    };
    assert_eq!(seen(None), None);
    assert_eq!(seen(Some(20)), Some(20));
    assert_eq!(seen(Some(25)), Some(20));
    assert_eq!(seen(None), Some(20));
    assert_eq!(seen(Some(10)), Some(10));
    std::fs::remove_file(path).unwrap();
}
/// `See all` and section links on `Prepare` and `Transfer` carry matching row anchors.
#[test]
fn prepare_and_transfer_see_all_anchors_match_rows() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(&mut db, DAY, &["你"])?;
    scan(&mut db, DAY + 8, &["你", "朋友"])?;
    db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[{"day":DAY+7,"ms":60000},{"day":DAY+9,"ms":60000}]}))?;
    let s = shelf(&["你"]);
    let prep = ask(
        &mut db,
        &s,
        "Prepare",
        json!({"book":"a","target":100,"others":true}),
    )?;
    assert_eq!(prep["board"]["list"]["all"]["anchor"], "list");
    assert_eq!(prep["board"]["list"]["all"]["patch"]["more"], true);
    assert!(
        prep["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["anchor"] == "list"),
        "Prepare should tag its paginated word list with anchor=list"
    );
    let others_link = prep["board"]["links"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == "Read these books first")
        .expect("Read these books first link");
    assert_eq!(others_link["button"]["anchor"], "others");
    assert!(
        prep["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["anchor"] == "others"),
        "Prepare with others=true should tag the preparatory books row with anchor=others"
    );

    let s_after = shelf(&["你", "朋友"]);
    let transfer = ask(&mut db, &s_after, "Transfer", json!({"book":"a"}))?;
    assert_eq!(transfer["board"]["list"]["all"]["anchor"], "helped");
    assert!(
        transfer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["anchor"] == "helped"),
        "Transfer should tag its effect-on-other-books section with anchor=helped"
    );
    assert!(
        transfer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["anchor"] == "list"),
        "Transfer should tag its paginated gains list with anchor=list"
    );
    Ok(())
}

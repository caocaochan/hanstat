use super::*;
use std::path::Path;

const DAY: i32 = 20000;
fn clock(day: i32) -> Value {
    json!({"at":i64::from(day)*86_400_000+1})
}
fn scan(db: &mut Store, day: i32, lang: &str, source: &str, groups: Value) -> Result<()> {
    db.apply(json!({"op":"scan","source":source,"lang":lang,"fold":true,"clock":clock(day),"groups":groups}))
        .map(|_| ())
}
fn words(db: &mut Store, day: i32, source: &str, status: &str, w: &[&str]) -> Result<()> {
    scan(db, day, "zh", source, json!([{"status":status,"words":w}]))
}
fn shelf(l: Lang, books: &[(&str, &[(&str, u32)])]) -> Shelf {
    let mut s = Shelf::default();
    for (id, w) in books {
        let w = w
            .iter()
            .map(|(w, n)| (w.to_string(), *n))
            .collect::<Vec<_>>();
        s.add(
            crate::history::shelf::Edition {
                id: id.to_string(),
                title: id.to_uppercase(),
                ..Default::default()
            },
            l,
            l.is_zh(),
            false,
            &w,
            None,
            |_| (false, false),
        );
    }
    s
}
fn ask(db: &mut Store, s: &Shelf, lang: &str, tab: &str, extra: Value) -> Result<Value> {
    let mut q = json!({"op":"lexicon","lang":lang,"today":DAY+10,"tab":tab,"clock":clock(DAY+10)});
    for (k, v) in extra.as_object().unwrap() {
        q[k] = v.clone()
    }
    db.view(q, Some(s))
}
fn send(
    db: &mut Store,
    s: &Shelf,
    lang: &str,
    tab: &str,
    mut extra: Value,
    cmd: Value,
) -> Result<Value> {
    extra["command"] = cmd;
    extra["command"]["clock"] = clock(DAY + 10);
    let mut q = json!({"op":"lexicon","lang":lang,"today":DAY+10,"tab":tab,"clock":clock(DAY+10)});
    for (k, v) in extra.as_object().unwrap() {
        q[k] = v.clone()
    }
    db.view(q, Some(s))
}
fn has(v: &Value, s: &str) {
    assert!(
        v["rows"].to_string().contains(s),
        "{s} is not in {:#}",
        v["rows"]
    )
}
fn state(v: &Value, c: &str) -> i64 {
    let m = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["matrix"].is_array())
        .unwrap();
    m["matrix"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[0] == c)
        .unwrap_or_else(|| panic!("{c} in {m}"))[1]
        .as_i64()
        .unwrap()
}
#[test]
fn progress_chars_follow_independent_words() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    words(&mut db, DAY, "manual", "Listed", &["學生", "学生会", "明"])?;
    let s = shelf(
        Lang::Zh,
        &[(
            "a",
            &[
                ("學生", 50),
                ("学生会", 5),
                ("大学", 20),
                ("明", 9),
                ("茶", 7),
                ("龍", 1),
            ],
        )],
    );
    let v = ask(&mut db, &s, "zh", "Characters", json!({}))?;
    // 学生 and 学生会 are one support for 学, not two.
    assert_eq!(state(&v, "學"), 2);
    assert_eq!(state(&v, "会"), 2);
    assert_eq!(state(&v, "明"), 0);
    assert_eq!(state(&v, "茶"), 4);
    has(&v, "\"1 character\"");
    // A second independent word settles it.
    words(
        &mut db,
        DAY + 3,
        "manual",
        "Listed",
        &["學生", "学生会", "明", "大学"],
    )?;
    let v = ask(&mut db, &s, "zh", "Characters", json!({}))?;
    assert_eq!(state(&v, "學"), 1);
    has(&v, "2 characters");
    // Studied alone is stricter, one word is looser.
    has(
        &ask(
            &mut db,
            &s,
            "zh",
            "Characters",
            json!({"chars_rule":"alone"}),
        )?,
        "\"1 character\"",
    );
    has(
        &ask(&mut db, &s, "zh", "Characters", json!({"chars_rule":"one"}))?,
        "5 characters",
    );
    // The matrix can be narrowed and opened.
    let v = ask(
        &mut db,
        &s,
        "zh",
        "Characters",
        json!({"chars_state":"One word only"}),
    )?;
    assert_eq!(
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["matrix"].is_array())
            .unwrap()["matrix"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let one = ask(&mut db, &s, "zh", "Characters", json!({"open":"char:學"}))?;
    has(&one, "also written 学");
    has(&one, "Inferred from 2 independent words");
    has(&one, "contains another word listed here");
    has(
        &ask(&mut db, &s, "zh", "Characters", json!({"open":"char:会"}))?,
        "Weak support",
    );
    has(
        &ask(&mut db, &s, "zh", "Characters", json!({"open":"char:茶"}))?,
        "Not met yet",
    );
    // A lookup or a card still being learned is exposure, not knowledge.
    db.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":"龍","clock":clock(DAY+4)}))?;
    words(&mut db, DAY + 4, "anki:deck", "Learning", &["茶"])?;
    let v = ask(&mut db, &s, "zh", "Characters", json!({}))?;
    assert_eq!((state(&v, "龍"), state(&v, "茶")), (3, 3));
    has(&v, "2 characters");
    has(
        &ask(&mut db, &s, "zh", "Characters", json!({"open":"char:龍"}))?,
        "Met, but in no word you know",
    );
    // A mature card for the character itself is study.
    words(&mut db, DAY + 5, "anki:deck", "Mature", &["茶"])?;
    let v = ask(
        &mut db,
        &s,
        "zh",
        "Characters",
        json!({"chars_by":"mature"}),
    )?;
    assert_eq!((state(&v, "茶"), state(&v, "明")), (0, 3));
    words(&mut db, DAY + 5, "anki:deck", "Mature", &[])?;
    // The goal series counts the same thing on each day.
    let (days, _) = chars::series(&db.0, Lang::Zh, DAY + 10, "two/all")?;
    assert_eq!(days.values().copied().collect::<Vec<_>>(), [1, 2, 2]);
    let (days, _) = chars::series(&db.0, Lang::Zh, DAY + 10, "one/all")?;
    assert_eq!(days.values().copied().collect::<Vec<_>>(), [4, 5, 5]);
    // Words are not split into letters anywhere else.
    let nav = ask(
        &mut db,
        &shelf(Lang::En, &[]),
        "en",
        "Vocabulary",
        json!({}),
    )?;
    assert!(!nav.to_string().contains("\"Characters\""));
    Ok(())
}
#[test]
fn progress_one_character_board_has_bundled_info_and_proper_name_note() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let mut s = Shelf::default();
    let words_list = vec![
        ("蒋丞".to_owned(), 500u32),
        ("丞哥".to_owned(), 30u32),
        ("丞".to_owned(), 10u32),
        ("丞相".to_owned(), 5u32),
    ];
    s.add(
        crate::history::shelf::Edition {
            id: "b0".into(),
            title: "Book".into(),
            ..Default::default()
        },
        Lang::Zh,
        true,
        false,
        &words_list,
        None,
        |w| (false, w == "蒋丞"),
    );

    let v = ask(&mut db, &s, "zh", "Characters", json!({"open": "char:丞"}))?;
    let board = &v["board"];
    assert!(
        board["rows"].is_null(),
        "One character should be a full board without legacy rows dump"
    );
    assert_eq!(board["side_first"], json!(true));
    let top = &board["main"][0];
    assert_eq!(top["value"], json!("丞"));
    assert_eq!(top["tap"]["action"], json!("copy"));
    assert_eq!(top["tap"]["text"], json!("丞"));
    assert!(
        top["gloss"].is_null(),
        "character info must come from bundled tables, not user dicts"
    );
    assert_eq!(top["note"], json!("chéng"));
    assert!(top["sub"].as_str().unwrap_or_default().contains("deputy"));
    let facts = board["main"][1]["facts"].as_array().unwrap();
    assert!(
        facts
            .iter()
            .any(|f| f["label"] == "Radical"
                && f["value"].as_str().unwrap_or_default().contains("一"))
    );
    assert!(
        facts
            .iter()
            .any(|f| f["label"] == "Strokes" && f["value"] == "6")
    );
    assert!(facts.iter().any(|f| f["label"] == "Components"));
    assert!(facts.iter().any(|f| f["label"] == "Origin"));

    // Status card has clear wording and Mark known action.
    assert_eq!(board["side"]["value"], json!("Not met yet"));
    assert_eq!(board["side"]["primary"]["label"], json!("Mark known"));

    // Proper names are excluded from the list, and their occurrence count is explained in list.sub.
    let list = &board["list"];
    assert_eq!(list["title"], json!("Words with 丞"));
    assert!(
        list["sub"]
            .as_str()
            .unwrap_or_default()
            .contains("500 more in proper names"),
        "expected proper-name count note in list.sub, got {:?}",
        list["sub"]
    );
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert!(
        items
            .iter()
            .all(|it| it["title"] != "蒋丞" && it["gloss"].is_null())
    );
    assert!(items.iter().any(|it| {
        it["title"] == "丞"
            && it["sub"]
                .as_str()
                .unwrap_or_default()
                .contains("Standalone")
    }));

    // Japanese KANJIDIC2 bundled info.
    let s_ja = shelf(Lang::Ja, &[("ja0", &[("学生", 4), ("大学", 2)])]);
    let v_ja = ask(
        &mut db,
        &s_ja,
        "ja",
        "Characters",
        json!({"open": "char:学"}),
    )?;
    let top_ja = &v_ja["board"]["main"][0];
    assert_eq!(top_ja["value"], json!("学"));
    assert!(top_ja["sub"].as_str().unwrap_or_default().contains("study"));
    let ja_facts = v_ja["board"]["main"][1]["facts"].as_array().unwrap();
    assert!(ja_facts.iter().any(
        |f| f["label"] == "On'yomi" && f["value"].as_str().unwrap_or_default().contains("ガク")
    ));
    assert!(ja_facts.iter().any(|f| f["label"] == "Kun'yomi"));
    assert!(
        ja_facts.iter().any(|f| f["label"] == "Level"
            && f["value"].as_str().unwrap_or_default().contains("Grade 1"))
    );
    Ok(())
}
#[test]
fn progress_chars_books_count_as_one_support() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    scan(
        &mut db,
        DAY,
        "zh",
        "books",
        json!([{"id":"x","status":"Listed","words":["茶","喝茶"]}]),
    )?;
    let s = shelf(Lang::Zh, &[("a", &[("茶", 7), ("喝茶", 2)])]);
    // Credited by a book, the character itself is one more word, not study.
    let v = ask(&mut db, &s, "zh", "Characters", json!({}))?;
    assert_eq!((state(&v, "茶"), state(&v, "喝")), (1, 2));
    // Neither is your own evidence.
    let v = ask(&mut db, &s, "zh", "Characters", json!({"chars_by":"own"}))?;
    has(&v, "0 characters");
    Ok(())
}
#[test]
fn progress_chars_tiles_stay_anchored_when_selecting_later_character() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    // 130 distinct canonical simplified CJK characters with strictly descending counts so ordering is deterministic.
    let chars: Vec<String> = (0x4E00u32..0x9FFF)
        .filter_map(char::from_u32)
        .filter(|&c| {
            hanstat_reading_core::chars::is_han(c)
                && hanstat_reading_core::knowledge::fold_char(c, true) == c
        })
        .take(130)
        .map(|c| c.to_string())
        .collect();
    let entries: Vec<(&str, u32)> = chars
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), (1000 - i) as u32))
        .collect();
    let s = shelf(Lang::Zh, &[("a", &entries)]);
    // Make character at index 40 inferred (past the initial 32-tile phone preview)
    // to verify default selection stays within the first 32 tiles.
    let w1 = format!("{}{}", chars[40], chars[0]);
    let w2 = format!("{}{}", chars[40], chars[1]);
    words(&mut db, DAY, "manual", "Listed", &[&w1, &w2])?;

    let tiles_of = |v: &Value| -> Vec<(String, bool)> {
        v["board"]["main"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["t"] == "tiles")
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t["mark"].as_str().unwrap().to_owned(),
                    t["on"].as_bool().unwrap_or(false),
                )
            })
            .collect()
    };

    let initial = ask(&mut db, &s, "zh", "Characters", json!({}))?;
    let base_tiles = tiles_of(&initial);
    assert_eq!(base_tiles.len(), 120);
    let base_marks: Vec<&str> = base_tiles.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(base_marks[0], chars[0]);
    let default_on = base_tiles.iter().position(|(_, on)| *on).unwrap();
    assert!(
        default_on < 32,
        "default selection {default_on} should be within first 32 tiles"
    );

    // Selecting tiles at index >= 36 must never drop earlier rows or shift positions.
    for idx in [36usize, 40, 80, 119] {
        let picked = &chars[idx];
        let v = ask(&mut db, &s, "zh", "Characters", json!({"sel": picked}))?;
        let tiles = tiles_of(&v);
        let marks: Vec<&str> = tiles.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(
            marks, base_marks,
            "tiles shifted when selecting index {idx}"
        );
        let selected: Vec<usize> = tiles
            .iter()
            .enumerate()
            .filter(|(_, (_, on))| *on)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(selected, vec![idx]);
        assert!(
            v["board"]["side"]["title"]
                .as_str()
                .unwrap()
                .starts_with(picked.as_str())
        );
    }

    // A stale selection past the 120-tile preview falls back onto the visible grid.
    let stale = ask(&mut db, &s, "zh", "Characters", json!({"sel": &chars[125]}))?;
    let stale_tiles = tiles_of(&stale);
    let stale_marks: Vec<&str> = stale_tiles.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(stale_marks, base_marks);
    assert_eq!(stale_tiles.iter().filter(|(_, on)| *on).count(), 1);
    Ok(())
}
#[test]
fn progress_levels_never_prove_themselves() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let all = entries(Lang::Zh, Curriculum::Hsk2025);
    let first = all.iter().filter(|e| e.level == 1).collect::<Vec<_>>();
    words(&mut db, DAY, "manual", "Listed", &[first[0].shown])?;
    scan(
        &mut db,
        DAY + 1,
        "zh",
        "levels",
        json!([{"curriculum":"2021","levels":[1]}]),
    )?;
    let s = shelf(Lang::Zh, &[]);
    let bar = |v: &Value| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["bar"][0].as_i64())
            .sum::<i64>()
    };
    // The 2021 edition is the same list, so only the marked word counts.
    for by in ["own", "all"] {
        let v = ask(
            &mut db,
            &s,
            "zh",
            "Levels",
            json!({"edition":"hsk","edition_by":by,"cumulative":false}),
        )?;
        assert_eq!(bar(&v), 1, "{by}");
        has(&v, "not a test score or a certificate");
    }
    // For another list it is an estimate, never evidence.
    assert_eq!(
        bar(&ask(
            &mut db,
            &s,
            "zh",
            "Levels",
            json!({"edition":"tocfl","cumulative":false})
        )?),
        1
    );
    assert!(
        bar(&ask(
            &mut db,
            &s,
            "zh",
            "Levels",
            json!({"edition":"tocfl","edition_by":"all","cumulative":false})
        )?) > 50
    );
    // A card still being learned is neither known nor remaining.
    words(&mut db, DAY + 2, "anki:deck", "Learning", &[first[1].shown])?;
    let v = ask(&mut db, &s, "zh", "Levels", json!({"cumulative":false}))?;
    let bars = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["bar"].is_array())
        .unwrap();
    assert_eq!(
        (&bars["bar"], &bars["max"]),
        (&json!([1, 1]), &json!(first.len()))
    );
    // One level: three lists, an export and a goal.
    let v = ask(&mut db, &s, "zh", "Levels", json!({"open":"level:1"}))?;
    has(&v, &format!("Remaining {}", first.len() - 2));
    has(&v, "Export this list");
    // The goal keeps the edition, the levels and the number of entries.
    let rule = Rule::of(Lang::Zh, &editions(Lang::Zh)[0], 1, 1, "own");
    has(&v, &rule.text());
    assert_eq!(Rule::parse(Lang::Zh, &rule.text()), Some(rule.clone()));
    let (days, _) = series(&db.0, Lang::Zh, DAY + 10, &rule.text())?;
    assert_eq!(days[&(DAY + 10)], 10_000 / first.len() as i64);
    // A list that no longer matches has no value.
    let other = rule.text().replace(&rule.print, "00000000");
    assert!(series(&db.0, Lang::Zh, DAY + 10, &other)?.0.is_empty());
    assert!(Rule::parse(Lang::Zh, "list/hsk/3-1/own/1/00000000").is_none());
    assert!(Rule::parse(Lang::En, &rule.text()).is_none());
    Ok(())
}
#[test]
fn progress_levels_unique_entries_and_spellings() {
    for l in [
        Lang::Zh,
        Lang::Ko,
        Lang::Ja,
        Lang::En,
        Lang::De,
        Lang::Fr,
        Lang::Es,
    ] {
        for e in editions(l) {
            let all = entries(l, e.1);
            let mut seen = std::collections::HashSet::new();
            assert!(
                all.iter().all(|w| seen.insert(known::key(l, w.shown))),
                "{}",
                e.2
            );
            // Below a hundredth of the list is listed twice, never more.
            assert!(all.len() <= vocab::entries(e.1).len(), "{}", e.2);
        }
        assert!(rules(l).iter().all(|r| crate::history::listed(
            crate::MetricId::Curriculum,
            l,
            &r.0
        )));
    }
    let ja = entries(Lang::Ja, Curriculum::Jlpt);
    let book = ja
        .iter()
        .find(|e| e.keys.iter().any(|k| k == "会う"))
        .unwrap();
    assert!(book.keys.len() > 1, "{:?}", book.keys);
    let en = entries(Lang::En, Curriculum::CefrEn);
    assert!(
        en.iter()
            .any(|e| e.keys.contains(&"color".into()) && e.keys.contains(&"colour".into()))
    );
    let id = entries(Lang::Id, Curriculum::CefrId);
    assert!(
        id.iter()
            .any(|e| e.keys.contains(&"baca".into()) && e.keys.contains(&"membaca".into()))
    );
}
/// A changed list needs a new goal. This shows when one changes.
#[test]
fn progress_levels_frozen_lists() {
    insta(prints())
}
fn insta(got: Vec<String>) {
    assert_eq!(
        got.join("\n"),
        LISTS.trim(),
        "the bundled lists changed, existing goals lose their value"
    );
}
const LISTS: &str = "
list/hsk/1-7/own/10896/89870d4c
list/2021/1-7/own/10959/4879a5d1
list/hsk2/1-6/own/4995/2e526655
list/tocfl/1-7/own/7425/443de5bb
list/ko/1-6/own/10114/88b7246a
list/ja/1-5/own/7311/73ae6d1c
list/en/1-6/own/18000/7d29357f
list/de/1-6/own/18000/29dfd356
list/fr/1-6/own/17998/449d466a
list/es/1-6/own/18000/42cb10ae
list/id/1-6/own/18000/38ed1974
";
#[test]
fn progress_goals_on_lists_characters_and_cards() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let card = |day: i32, w: &str, kind: &str, note: i64| json!({"op":"event","kind":kind,"lang":"zh","word":w,"clock":clock(day),"extra":{"note":note}});
    words(&mut db, DAY, "manual", "Listed", &["学生", "大学", "明"])?;
    for (day, w, kind, note) in [
        (1, "茶", "card", 11),
        (2, "茶", "card", 11),
        (2, "龙", "card", 12),
        (2, "书", "attempt", 13),
    ] {
        db.apply(card(DAY + day, w, kind, note))?;
    }
    let level = Rule::of(Lang::Zh, &editions(Lang::Zh)[0], 1, 7, "own").text();
    let mut make = |metric: &str, rule: &str, target: i64| {
        db.apply(json!({"op":"goals","action":"create","lang":"zh","today":DAY+3,"clock":clock(DAY+3),
            "draft":{"metric":metric,"scope":"language","books":[],"label":"","rule":rule,"target":target,"start":hanstat_stats::stats::format_ymd(DAY),"deadline":hanstat_stats::stats::format_ymd(DAY+30),"options":{}}}))
    };
    let value = |v: &Value| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == v["selected"])
            .unwrap_or(&v["rows"][0])["evaluation"]["value"]
            .clone()
    };
    let v = make("Cards", "", 5)?;
    assert_eq!(value(&v), 2);
    let v = make("Characters", "two/all", 10)?;
    assert!(v.to_string().contains("\"Characters\""));
    make("Curriculum", &level, 90)?;
    assert!(make("Characters", "three/all", 10).is_err());
    assert!(make("Curriculum", "list/none/1-1/own/1/00000000", 10).is_err());
    Ok(())
}
#[test]
fn progress_ranks_read_every_common_file() -> Result<()> {
    let keys = |p: &ranks::Parsed| {
        p.words
            .iter()
            .map(|w| (w.keys[0].clone(), w.rank))
            .collect::<Vec<_>>()
    };
    let set = |v: &[(&str, u32)]| v.iter().map(|x| (x.0.to_string(), x.1)).collect::<Vec<_>>();
    // Lines only, with a mark, a comment, and one word in both scripts.
    let p = ranks::parse(Lang::Zh, "\u{feff}# mine\n的\n龍\n龙\n\n茶\n", "Detect")?;
    assert_eq!(keys(&p), set(&[("的", 1), ("龙", 2), ("茶", 3)]));
    assert_eq!((p.lines, p.merged, p.numbers), (4, 1, "Line order"));
    // Counts fall, ranks rise. Equal counts share a rank and leave a gap after it.
    let p = ranks::parse(
        Lang::Zh,
        "word\tcount\n的\t900\n是\t50\n了\t50\n茶\t2\n",
        "Detect",
    )?;
    assert_eq!(p.numbers, "Counts");
    assert_eq!(
        keys(&p).iter().map(|x| x.1).collect::<Vec<_>>(),
        [1, 2, 2, 4]
    );
    assert_eq!((p.tied, p.skipped), (1, 1));
    let p = ranks::parse(Lang::Ko, "1,나무\n2,물\n3,불\n", "Detect")?;
    assert_eq!((p.numbers, keys(&p)[0].0.as_str()), ("Ranks", "나무"));
    // The person decides when a file is misleading.
    assert_eq!(
        keys(&ranks::parse(Lang::Ko, "1,나무\n2,물\n3,불\n", "Counts")?)[0].0,
        "불"
    );
    // Words with spaces keep them, and a trailing number is not part of them.
    let p = ranks::parse(Lang::En, "the 500\nof course 40\nThe 10\n", "Detect")?;
    assert_eq!(keys(&p), set(&[("the", 1), ("of course", 2)]));
    assert_eq!(p.merged, 1);
    assert!(ranks::parse(Lang::Zh, "\n1\n2\n", "Detect").is_err());
    Ok(())
}
#[test]
fn progress_ranks_bands_sources_and_dates() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    words(&mut db, DAY, "manual", "Listed", &["的"])?;
    words(&mut db, DAY + 5, "manual", "Listed", &["的", "茶"])?;
    let s = shelf(
        Lang::Zh,
        &[("a", &[("的", 60), ("茶", 30), ("龍", 9), ("罕", 1)])],
    );
    has(
        &ask(&mut db, &s, "zh", "Frequency", json!({}))?,
        "no bundled list",
    );
    // A preview first. Nothing is used before it is accepted.
    let file = json!({"do":"ranks","name":"mine.txt","text":"的\n龙\n茶\n水\n"});
    let v = send(&mut db, &s, "zh", "Frequency", json!({}), file.clone())?;
    has(&v, "Preview · mine.txt");
    has(
        &send(
            &mut db,
            &s,
            "zh",
            "Frequency",
            json!({}),
            json!({"do":"ranks_discard"}),
        )?,
        "no bundled list",
    );
    send(&mut db, &s, "zh", "Frequency", json!({}), file)?;
    let v = send(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({}),
        json!({"do":"ranks_keep"}),
    )?;
    has(
        &v,
        "2 of 4 words known, 50.0% · 99.0% of your Library's running text, 90.0% known",
    );
    has(
        &v,
        "Not ranked · 1 word of your Library, 1.0% of its running text, 0.0% known",
    );
    let v = ask(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({"range":"2-3","since":date(DAY+2)}),
    )?;
    has(&v, "2 to 3 · 1 of 2 words known");
    has(&v, &format!("0 on {} (0.0%), now +1", date(DAY + 2)));
    let v = ask(&mut db, &s, "zh", "Frequency", json!({"open":"band:1-4"}))?;
    has(&v, "龍 · No. 2 · not known · 9 times in your Library");
    // A Library count stays what it was when books change.
    let v = send(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({}),
        json!({"do":"ranks_library"}),
    )?;
    has(&v, "100 running words in 1 book");
    let id = v["patch"]["ranks"].clone();
    let more = shelf(Lang::Zh, &[("a", &[("的", 60)]), ("b", &[("水", 500)])]);
    let v = ask(&mut db, &more, "zh", "Frequency", json!({"ranks":id}))?;
    has(&v, "4 words ranked");
    has(&v, "Not ranked · 1 word");
    Ok(())
}
/// A kept list is a copy, so its dictionary may go. A dropped one leaves a choice.
#[test]
fn progress_ranks_without_their_dictionary() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let s = shelf(Lang::Zh, &[("a", &[("的", 60), ("茶", 30)])]);
    send(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({}),
        json!({"do":"ranks","name":"dict.txt","text":"的\n茶\n"}),
    )?;
    let v = send(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({"rank_dicts":[{"id":"d","title":"Big"}]}),
        json!({"do":"ranks_keep"}),
    )?;
    let id = v["patch"]["ranks"].clone();
    has(
        &ask(
            &mut db,
            &s,
            "zh",
            "Frequency",
            json!({"ranks":id,"rank_dicts":[]}),
        )?,
        "0 of 2 words known",
    );
    send(
        &mut db,
        &s,
        "zh",
        "Frequency",
        json!({"ranks":id}),
        json!({"do":"ranks_drop","id":id}),
    )?;
    has(
        &ask(&mut db, &s, "zh", "Frequency", json!({"ranks":id}))?,
        "Choose a frequency list",
    );
    // The file of a dictionary removed in the meantime.
    let gone = std::env::temp_dir().join(format!("progress-no-dictionary-{}", std::process::id()));
    let q = json!({"op":"lexicon","lang":"zh","today":DAY,"tab":"Frequency","command":{"do":"ranks","name":"Big","path":gone.to_string_lossy()}});
    assert!(db.view(q, Some(&s)).is_err());
    has(
        &ask(&mut db, &s, "zh", "Frequency", json!({}))?,
        "Choose a frequency list",
    );
    Ok(())
}
#[test]
fn progress_ranks_bundled_lists() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    for (l, n) in [
        (Lang::Ja, 200_000),
        (Lang::En, 15_000),
        (Lang::De, 15_000),
        (Lang::Fr, 15_000),
        (Lang::Es, 15_000),
        (Lang::Id, 15_000),
    ] {
        let v = ask(
            &mut db,
            &shelf(l, &[]),
            l.tag(),
            "Frequency",
            json!({"bands":"Separate"}),
        )?;
        has(&v, "Top 1,000 · 0 of 1,");
        has(&v, "1,001 to 5,000");
        let text = v["rows"].to_string();
        let i = text.find(" words ranked").unwrap();
        let size = text[..i]
            .rsplit(' ')
            .next()
            .unwrap()
            .replace(',', "")
            .parse::<usize>()?;
        assert!(size >= n, "{l:?} {size}");
    }
    Ok(())
}

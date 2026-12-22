use super::*;
fn commit(store: &mut Store, file: &str) -> Result<Value> {
    let p = store.apply(json!({"op":"reviews","action":"stage","lang":"zh","file":file}))?;
    assert_eq!(
        (p["notes"].as_i64(), p["cards"].as_i64()),
        (Some(2), Some(3))
    );
    store.apply(json!({"op":"reviews","action":"commit","lang":"zh","token":p["token"],"clock":{"at":1736640000000_i64}}))
}
#[test]
fn progress_reviews_fixture_replay_and_cohorts() -> Result<()> {
    let mut a = Store::open(Path::new(":memory:"))?;
    let file = include_str!("../reviews-fixture.json");
    let key = commit(&mut a, file)?["batch"].clone();
    for _ in 0..2 {
        assert_eq!(commit(&mut a, file)?["duplicate"], true)
    }
    let mut b = Store::open(Path::new(":memory:"))?;
    let page = a.apply(json!({"op":"page","category":8}))?;
    for _ in 0..2 {
        b.apply(json!({"op":"receive","category":8,"chunk":page}))?;
    }
    let id = "a".repeat(64);
    let export = a.apply(json!({"op":"reviews","action":"export","lang":"zh","identity":id}))?;
    assert_eq!(
        commit(&mut b, export["file"].as_str().unwrap())?["duplicate"],
        true
    );
    let query = json!({"op":"lexicon","lang":"zh","today":20006,"days":7});
    let chart = b.apply(query.clone())?;
    assert_eq!(a.apply(query.clone())?, chart);
    assert_eq!(chart["stock"], json!([1, 0, 0, 0, 0, 0]));
    assert!(chart.to_string().contains("+1 first +1 recovered -1 lost"));
    for (day, n) in [(20000, 0), (20001, 1), (20002, 0), (20003, 1)] {
        let mut q = query.clone();
        q["end"] = json!(day);
        q["basis"] = json!("Anki mature");
        assert_eq!(a.apply(q)?["stock"][0], n);
    }
    let cohort = a.apply(
        json!({"op":"lexicon","lang":"zh","tab":"Cohorts","today":20102,"outcome":"Recovered"}),
    )?;
    assert!(cohort.to_string().contains("90d 1/1"), "{cohort}");
    let day = a.apply(json!({"op":"lexicon","lang":"zh","tab":"Anki Today","today":20000}))?;
    assert!(day.to_string().contains("1 completed"));
    assert!(day.to_string().contains(&date(19999)));
    a.apply(json!({"op":"scan","lang":"zh","source":"lists","fold":true,"clock":{"at":1728432000000_i64},"groups":[{"id":"my","status":"Listed","words":["閱讀"]}]}))?;
    let mut q = query.clone();
    q["list"] = json!("Overlap");
    assert!(a.apply(q)?.to_string().contains("閱讀"));
    a.apply(json!({"op":"reviews","action":"undo","lang":"zh","identity":id,"batch":key,"clock":{"at":1736640000010_i64}}))?;
    assert_eq!(a.apply(query)?["stock"], json!([0, 0, 0, 0, 1, 0]));
    Ok(())
}
#[test]
fn progress_threshold_adjustment_and_character_union() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    for (day, status, threshold) in [(20000, "Young", 21), (20001, "Mature", 10)] {
        db.apply(json!({"op":"scan","source":"anki:one","lang":"zh","threshold":threshold,"clock":{"at":i64::from(day)*86400000},"fold":true,"groups":[{"status":status,"words":["閱讀","讀書"]}]}))?;
    }
    let q = json!({"op":"lexicon","today":20001,"lang":"zh","basis":"Anki mature","list":"Adjustments","unit":"Characters"});
    let result = db.apply(q)?;
    assert_eq!(result["stock"][0], 3);
    assert!(result.to_string().contains("Threshold changed"));
    assert!(
        result
            .to_string()
            .contains("+0 first +0 recovered +0 lost +3 adjusted")
    );
    Ok(())
}

#[test]
fn progress_paused_review_cursor_is_local_and_bound_to_the_source() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "hanstat-review-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let path = dir.join("progress.sqlite");
    {
        let mut store = Store::open(&path)?;
        let mut cursor = store.resume_reviews("zh", digest("first"))?;
        cursor.last_review = 1710000000000;
        cursor.done = 257;
        store.checkpoint_reviews("zh", &cursor)?;
        assert_eq!(
            store.apply(json!({"op":"page","category":8}))?["done"],
            true
        );
    }
    {
        let mut store = Store::open(&path)?;
        let cursor = store.resume_reviews("zh", digest("first"))?;
        assert_eq!((cursor.last_review, cursor.done), (1710000000000, 257));
        assert_eq!(store.resume_reviews("zh", digest("other"))?.done, 0);
        store.checkpoint_reviews("zh", &cursor)?;
        store.apply(json!({"op":"reviews","action":"drop_cursor","lang":"zh"}))?;
        assert_eq!(store.resume_reviews("zh", digest("first"))?.done, 0);
    }
    std::fs::remove_file(path)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn progress_canonical_history_by_language() -> Result<()> {
    let mut store = Store::open(Path::new(":memory:"))?;
    let examples = [
        ("zh", "閱讀", "阅读"),
        ("ja", "読む", "読む"),
        ("ko", "읽다", "읽다"),
        ("de", "das Buch", "Buch"),
        ("fr", "le Livre", "livre"),
        ("en", "to Read", "read"),
        ("es", "el Libro (m)", "libro"),
    ];
    for (lang, display, _) in examples {
        store.apply(json!({"op":"scan","lang":lang,"source":"manual","fold":true,"clock":{"at":10000},"groups":[{"status":"Listed","words":[display]}]}))?;
    }
    for (lang, display, key) in examples {
        let chart = store.apply(json!({"op":"lexicon","today":1,"lang":lang}))?;
        assert_eq!(chart["stock"], json!([0, 0, 1, 0, 0, 0]));
        let label = chart["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["word"] == key)
            .unwrap();
        assert!(label["label"].as_str().unwrap().contains(display));
    }
    Ok(())
}

#[test]
fn progress_sources_are_not_learning() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    for (day, levels) in [(20000, vec![1]), (20001, vec![]), (20002, vec![1])] {
        db.apply(json!({"op":"scan","lang":"zh","source":"levels","clock":{"at":i64::from(day)*86400000},"groups":[{"curriculum":"hsk","levels":levels}]}))?;
    }
    let ((mature, net), guesses) = goal_series(&db.0, "zh", 20002)?;
    assert!(guesses.is_none());
    assert_eq!(mature[&20002], 0);
    assert!(net.is_empty());
    let chart = db.apply(json!({"op":"lexicon","lang":"zh","today":20002}))?;
    assert!(chart["stock"][5].as_i64().unwrap() > 50);
    assert!(chart.to_string().contains("+0 first +0 recovered +0 lost"));
    Ok(())
}
#[test]
fn progress_refresh_same_source_and_edit_before_cursor() -> Result<()> {
    let mut store = Store::open(Path::new(":memory:"))?;
    let mut file: Value = serde_json::from_str(include_str!("../reviews-fixture.json"))?;
    let key = commit(&mut store, &file.to_string())?["batch"].clone();
    file["scanned"] = json!(1736740000000_i64);
    assert_eq!(commit(&mut store, &file.to_string())?["duplicate"], true);
    file["reviews"][0]["rating"] = json!(1);
    let next = commit(&mut store, &file.to_string())?;
    assert!(next["batch"].is_string() && next["batch"] != key);
    let chart = store.apply(json!({"op":"lexicon","today":20000,"lang":"zh"}))?;
    assert_eq!(chart["stock"], json!([0, 0, 0, 0, 0, 0]));
    let id = "a".repeat(64);
    store.apply(json!({"op":"reviews","action":"undo","lang":"zh","identity":id,"batch":next["batch"],"clock":{"at":1736740000010_i64}}))?;
    let previous = reviews::active(&store.0, "zh")?.remove(&id).unwrap();
    assert_eq!(previous.key, key);
    assert_eq!(previous.batch.scanned, 1736740000000);
    Ok(())
}
#[test]
fn progress_word_timeline_uses_canonical_forms_and_relative_offsets() -> Result<()> {
    let mut store = Store::open(Path::new(":memory:"))?;
    store.apply(json!({"op":"settings","detail":true}))?;
    store.apply(json!({"op":"scan","lang":"zh","source":"anki:test","clock":{"at":10000},"fold":true,"groups":[{"status":"Mature","words":["閱讀"]}]}))?;
    store.span(json!({"op":"event","lang":"zh","kind":"span","book":"b","session":"s","clock":{"at":20000},"extra":{"units":2,"chapter":2,"paragraph":4,"start":6}}),"我閱讀",|_|Some(vec![("閱讀".into(),3)]))?;
    store.apply(json!({"op":"native","lang":"zh","book":"b","rows":[{"day":0,"session":"s"}]}))?;
    store.apply(json!({"op":"event","lang":"zh","kind":"lookup","book":"b","word":"阅读","clock":{"at":30000}}))?;
    let q = json!({"op":"lexicon","today":2,"lang":"zh","word":"閱讀","aggregate":7});
    let view = store.apply(q.clone())?.to_string();
    for phrase in [
        "1 after maturity",
        "Last lookup 2 days ago",
        "7 lookups",
        "\"offset\":9",
        "\"paragraph\":4",
    ] {
        assert!(view.contains(phrase), "{view}");
    }
    // Only a saved word has an entry to open. The client knows which are.
    let mut asked = q.clone();
    let side = &store.apply(asked.clone())?["board"]["side"];
    assert_eq!(side["primary"]["action"], "example");
    assert_eq!(side["secondary"]["label"], "Change its status");
    asked["is_saved"] = json!(true);
    let side = &store.apply(asked)?["board"]["side"];
    assert_eq!(side["primary"]["action"], "saved");
    store.apply(json!({"op":"erase","session":"s"}))?;
    let after = store.apply(q)?.to_string();
    assert!(!after.contains("Passage") && after.contains("Last lookup 2 days ago"));
    Ok(())
}

#[test]
fn progress_second_eligible_card_protects_word_on_lapse() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let mut file: Value = serde_json::from_str(include_str!("../reviews-fixture.json"))?;
    let mut second = file["reviews"][1].clone();
    second["id"] = json!(20001_i64 * 86400000 + 2);
    second["card"] = json!(2);
    file["reviews"].as_array_mut().unwrap().insert(2, second);
    commit(&mut db, &file.to_string())?;
    let chart = db.apply(json!({"op":"lexicon","lang":"zh","today":20002}))?;
    assert_eq!(chart["stock"][0], 1);
    assert!(chart.to_string().contains("+1 first +0 recovered +0 lost"));
    Ok(())
}

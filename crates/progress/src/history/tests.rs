use super::*;

#[test]
fn overlapping_sources_replay_and_normalize_without_losing_other_memberships() -> Result<()> {
    let mut store = db();
    let mut scan = json!({"op":"scan","lang":"zh","source":"lists","clock":{"at":86400000},"groups":[
        {"id":"a","status":"Listed","words":["書"]},{"id":"b","status":"Listed","words":["書"]}]});
    store.apply(scan.clone())?;
    let at = |day| json!({"op":"membership","lang":"zh","word":"書","day":day});
    assert_eq!(store.apply(at(0))?["observed"], false);
    assert_eq!(store.apply(at(1))?["sources"].as_array().unwrap().len(), 2);
    scan["groups"].as_array_mut().unwrap().pop();
    scan["clock"]["at"] = json!(172800000);
    store.apply(scan.clone())?;
    store.apply(scan.clone())?;
    assert_eq!(status(&mut store)?["changes"], 1);
    scan["fold"] = json!(true);
    scan["clock"]["at"] = json!(259200000);
    store.apply(scan)?;
    assert_eq!(status(&mut store)?["changes"], 1);
    assert_eq!(
        store.apply(json!({"op":"membership","lang":"zh","word":"书"}))?["sources"][0]["kind"],
        "normalize"
    );
    let before = store.apply(at(2))?;
    store.apply(json!({"op":"rebuild"}))?;
    assert_eq!(store.apply(at(2))?, before);
    assert_eq!(
        before["sources"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["status"] == "Listed")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn scoped_preview_rejects_stale_counts_and_export_is_bounded() -> Result<()> {
    let mut s = db();
    let mut lookup = lookup();
    s.apply(lookup.clone())?;
    let mut erase = json!({"op":"preview","lang":"zh","before_day":1});
    let token = s.apply(erase.clone())?["token"].clone();
    s.apply(lookup.clone())?;
    erase["op"] = json!("erase");
    erase["confirm"] = token;
    assert!(s.apply(erase.clone()).is_err());
    lookup["clock"]["at"] = json!(86400000);
    s.apply(lookup.clone())?;
    lookup["lang"] = json!("ja");
    s.apply(lookup)?;
    let export = s.apply(json!({"op":"inspect","lang":"zh"}))?;
    assert_eq!(export["lines"].as_str().unwrap().lines().count(), 3);
    erase["op"] = json!("preview");
    erase["confirm"] = s.apply(erase.clone())?["token"].clone();
    erase["op"] = json!("erase");
    s.apply(erase)?;
    assert_eq!(status(&mut s)?["lookups"], 1);
    assert_eq!(s.apply(json!({"op":"status","lang":"ja"}))?["lookups"], 1);
    Ok(())
}

#[test]
fn large_spans_preserve_totals_and_exact_utf8_slices() -> Result<()> {
    let mut s = db();
    s.apply(json!({"op":"settings","detail":true}))?;
    let text = "一行文字。".repeat(900);
    let v = json!({"op":"event","lang":"zh","kind":"span","book":"b","session":"s","clock":{"at":10000},"extra":{"units":1000,"duration":2501}});
    s.span(v, &text, |_| Some(vec![("一".into(), 0)]))?;
    let mut cursor = 0;
    let (mut n, mut duration) = (0, 0);
    for line in s.apply(json!({"op":"inspect","lang":"zh"}))?["lines"]
        .as_str()
        .unwrap()
        .lines()
    {
        let event: events::Fact = serde_json::from_str(line)?;
        if event.kind == "span" {
            let x = event.extra;
            assert_eq!(cursor, x.start);
            assert!(x.end - x.start <= 4096 && text.is_char_boundary(x.end as usize));
            cursor = x.end;
            n += x.units;
            duration += x.duration;
        }
    }
    assert_eq!((cursor as usize, n, duration), (text.len(), 1000, 2501));
    Ok(())
}
#[test]
fn span_is_opt_in_and_discard_does_not_remove_saved_words() -> Result<()> {
    let mut s = db();
    let v = json!({"op":"event","lang":"zh","kind":"span","book":"b","session":"s","clock":{"at":10000},"extra":{"units":2}});
    s.span(v.clone(), "明明", |_| panic!("disabled"))?;
    s.apply(json!({"op":"settings","detail":true}))?;
    s.span(v, "明明", |_| {
        Some(vec![("明".into(), 0), ("明".into(), 3)])
    })?;
    let count = |s: &Store| {
        s.0.query_row("SELECT count(*) FROM encounters", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    assert_eq!(count(&s)?, 0);
    s.apply(json!({"op":"native","lang":"zh","book":"b","rows":[{"day":0,"session":"s"}]}))?;
    assert_eq!(count(&s)?, 1);
    s.apply(json!({"op":"alias","old":"b","book":"replacement"}))?;
    s.apply(json!({"op":"alias","old":"replacement","book":"final"}))?;
    for _ in 0..2 {
        assert_eq!(
            s.0.query_row("SELECT book FROM encounters", [], |row| row
                .get::<_, String>(0))?,
            "final"
        );
        s.apply(json!({"op":"rebuild"}))?;
    }
    s.apply(json!({"op":"event","lang":"zh","kind":"save","word":"明","clock":{"at":10100}}))?;
    s.apply(json!({"op":"erase","session":"s"}))?;
    assert_eq!(count(&s)?, 0);
    assert_eq!(status(&mut s)?["events"], 1);
    Ok(())
}
#[test]
fn projections_match_replay_after_late_events_clock_changes_and_deletions() -> Result<()> {
    fn summaries(s: &Store) -> Result<Vec<(String, String, String, i64)>> {
        let mut stmt=s.0.prepare("SELECT lang,CAST(day AS TEXT),kind,n FROM daily UNION ALL SELECT lang,'word:'||word,kind,n FROM words ORDER BY 1,2,3")?;
        Ok(stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    fn check_replay(s: &mut Store) -> Result<()> {
        let before = summaries(s)?;
        while s.apply(json!({"op":"rebuild"}))?["more"] == true {}
        assert_eq!(summaries(s)?, before);
        Ok(())
    }
    let (mut a, mut b) = (db(), db());
    let mut event = lookup();
    event["clock"] = json!({"at":90000000,"offset":3600,"hour":1});
    a.apply(event.clone())?;
    event["clock"] = json!({"at":90000000,"offset":-3600,"hour":4});
    a.apply(event)?;
    b.apply(lookup())?;
    let late = b.apply(json!({"op":"page","category":4}))?;
    a.apply(json!({"op":"receive","category":4,"chunk":late}))?;
    assert_eq!(
        summaries(&a)?,
        ["0", "1", "word:明"]
            .into_iter()
            .zip([2, 1, 3])
            .map(|(key, n)| ("zh".into(), key.into(), "lookup".into(), n))
            .collect::<Vec<_>>()
    );
    a.apply(json!({"op":"event","lang":"zh","kind":"edit","word":"明","clock":{"at":10100}}))?;
    check_replay(&mut a)?;
    a.apply(json!({"op":"erase","lang":"zh","word":"明"}))?;
    assert_eq!(status(&mut a)?["events"], 1);
    check_replay(&mut a)?;
    let token = a.apply(json!({"op":"preview","lang":"zh"}))?["token"].clone();
    a.apply(json!({"op":"erase","lang":"zh","confirm":token}))?;
    check_replay(&mut a)?;
    assert!(summaries(&a)?.is_empty());
    Ok(())
}

#[test]
fn cloud_manifest_filters_and_resumes() -> Result<()> {
    let mut a = db();
    let mut b = db();
    a.apply(lookup())?;
    let page = a.apply(json!({"op":"page","category":4}))?;
    let name = format!(
        "4-{}-{}-{}.json",
        meta(&a.0, "device")?,
        page["cursor"],
        page["checksum"].as_str().unwrap()
    );
    let mut manifest = json!({"op":"cloud","names":[name,"legacy.json"],"mask":0});
    assert_eq!(b.apply(manifest.clone())?["download"], json!([]));
    manifest["mask"] = json!(4);
    assert_eq!(b.apply(manifest.clone())?["download"], json!([name]));
    assert_eq!(a.apply(manifest.clone())?["cursor"]["4"], page["cursor"]);
    b.apply(json!({"op":"receive","category":4,"chunk":page}))?;
    assert_eq!(b.apply(manifest)?["download"], json!([]));
    Ok(())
}
#[test]
fn cloud_interruption_two_writers_and_stale_peer_after_reset() -> Result<()> {
    type Files = std::collections::BTreeMap<String, Value>;
    fn manifest(store: &mut Store, files: &Files) -> Result<Value> {
        store.apply(json!({"op":"cloud","mask":4,"names":files.keys().collect::<Vec<_>>()}))
    }
    fn upload(store: &mut Store, files: &mut Files) -> Result<()> {
        let listing = manifest(store, files)?;
        let chunk =
            store.apply(json!({"op":"page","category":4,"cursor":listing["cursor"]["4"]}))?;
        if chunk["done"] != true {
            let name = format!(
                "4-{}-{}-{}.json",
                listing["device"].as_str().unwrap(),
                chunk["cursor"],
                chunk["checksum"].as_str().unwrap()
            );
            assert!(files.insert(name, chunk).is_none());
        }
        Ok(())
    }
    fn download(store: &mut Store, files: &Files) -> Result<()> {
        let listing = manifest(store, files)?;
        for name in listing["download"].as_array().unwrap().iter().rev() {
            store.apply(
                json!({"op":"receive","category":4,"chunk":files[name.as_str().unwrap()]}),
            )?;
        }
        assert_eq!(manifest(store, files)?["download"], json!([]));
        Ok(())
    }
    let mut files = Files::from([("legacy.json".into(), json!({}))]);
    let (mut a, mut b) = (db(), db());
    for writer in [&mut a, &mut b] {
        writer.apply(lookup())?;
        // Simulate retry from a fresh listing after the first PUT never arrived.
        upload(writer, &mut files.clone())?;
        upload(writer, &mut files)?;
        upload(writer, &mut files)?;
    }
    assert_eq!(files.len(), 3);
    for reader in [&mut a, &mut b] {
        download(reader, &files)?;
        assert_eq!(status(reader)?["lookups"], 2);
    }
    let token = a.apply(json!({"op":"preview","lang":"zh"}))?["token"].clone();
    a.apply(json!({"op":"erase","lang":"zh","confirm":token}))?;
    upload(&mut a, &mut files)?;
    b.apply(lookup())?;
    upload(&mut b, &mut files)?;
    let mut stale = db();
    for reader in [&mut a, &mut b, &mut stale] {
        download(reader, &files)?;
        download(reader, &files)?;
        assert_eq!(status(reader)?["lookups"], 1);
    }
    Ok(())
}

#[test]
fn conflicting_goal_revision_is_left_out_of_its_page() -> Result<()> {
    let (mut a, mut b) = (db(), db());
    let goal = |id: &str, after: &str| json!({"op":"event","lang":"zh","kind":"goal","word":id,"clock":{"at":10000},"extra":{"revision":"1","after":after}});
    a.apply(goal("other", "20"))?;
    a.apply(goal("daily", "30"))?;
    b.apply(goal("daily", "40"))?;
    let page = a.apply(json!({"op":"page","category":1}))?;
    for _ in 0..2 {
        // Not marked as received, so it is looked at again.
        let ack = b.apply(json!({"op":"receive","category":1,"chunk":page}))?;
        assert_eq!(
            (&ack["ack"], &ack["skipped"]),
            (&page["checksum"], &json!(1))
        );
        let problem = ack["problem"].as_str().unwrap();
        assert!(problem.contains("Conflicting goal edits"));
        let status = status(&mut b)?;
        assert_eq!(
            (&status["events"], &status["sync_error"]),
            (&json!(2), &ack["problem"])
        );
        let goals =
            "SELECT group_concat(id||definition,',') FROM (SELECT * FROM goals ORDER BY id)";
        let goals: String = b.0.query_row(goals, [], |r| r.get(0))?;
        assert_eq!(goals, "daily40,other20");
    }
    Ok(())
}

#[test]
fn interrupted_rebuild_keeps_last_complete_result() -> Result<()> {
    let mut s = db();
    let tx = s.0.transaction()?;
    for _ in 0..1025 {
        events::event(&tx, &lookup())?;
    }
    tx.commit()?;
    let rebuild = json!({"op":"rebuild"});
    assert_eq!(s.apply(rebuild.clone())?["more"], true);
    assert_eq!(status(&mut s)?["lookups"], 1025);
    s.apply(lookup())?;
    assert_eq!(s.apply(rebuild)?["more"], false);
    assert_eq!(status(&mut s)?["lookups"], 1026);
    s.apply(json!({"op":"settings","paused":true}))?;
    s.apply(lookup())?;
    assert_eq!(status(&mut s)?["lookups"], 1026);
    Ok(())
}
fn lookup() -> Value {
    json!({"op":"event","lang":"zh","kind":"lookup","word":"明","clock":{"at":10000}})
}
fn status(s: &mut Store) -> Result<Value> {
    s.apply(json!({"op":"status","lang":"zh"}))
}
#[test]
fn replay_offline_changes_and_forget() -> Result<()> {
    let mut a = db();
    let mut b = db();
    let page = json!({"op":"page","category":4});
    let receive = |p: &Value| json!({"op":"receive","category":4,"chunk":p});
    for s in [&mut a, &mut b] {
        s.apply(lookup())?;
    }
    let old = a.apply(page.clone())?;
    let mut corrupt = old.clone();
    corrupt["data"] = json!("bad");
    assert!(b.apply(receive(&corrupt)).is_err());
    b.apply(receive(&old))?;
    b.apply(receive(&old))?;
    a.apply(receive(&b.apply(page.clone())?))?;
    assert_eq!(status(&mut a)?["lookups"], 2);
    a.apply(json!({"op":"event","lang":"zh","kind":"save","word":"明","clock":{"at":10100}}))?;
    a.apply(json!({"op":"erase","lang":"zh","word":"明"}))?;
    let deleted = a.apply(page.clone())?;
    for _ in 0..2 {
        b.apply(receive(&deleted))?;
    }
    let mut stale = db();
    stale.apply(receive(&deleted))?;
    stale.apply(receive(&old))?;
    for s in [&mut a, &mut b, &mut stale] {
        let before = status(s)?;
        assert_eq!(before["events"], 1);
        assert_eq!(before["lookups"], 0);
        s.apply(json!({"op":"rebuild"}))?;
        assert_eq!(status(s)?["events"], 1);
    }
    Ok(())
}
#[test]
fn scan_gaps_and_overlap() -> Result<()> {
    let mut a = db();
    let mut v = json!({"op":"scan","source":"manual","lang":"zh","clock":{"at":10000},"groups":[{"status":"Listed","words":["明"]}]});
    a.apply(v.clone())?;
    a.apply(v.clone())?;
    v["source"] = json!("anki:default");
    a.apply(v.clone())?;
    v["failed"] = json!(true);
    v["groups"] = json!([]);
    a.apply(v.clone())?;
    assert_eq!(status(&mut a)?["changes"], 0);
    v["failed"] = json!(false);
    a.apply(v)?;
    assert_eq!(status(&mut a)?["changes"], 1);
    assert_eq!(
        a.0.query_row("SELECT count(*) FROM membership", [], |r| r
            .get::<_, i64>(0))?,
        1
    );
    Ok(())
}
fn db() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
}
#[test]
fn upgrade_is_atomic_and_refuses_future_versions() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    migrate(&mut c, &MIGRATIONS[..1])?;
    let id = meta(&c, "device")?;
    assert!(
        migrate(
            &mut c,
            &[MIGRATIONS[0], "CREATE TABLE interrupted(x); INVALID;"]
        )
        .is_err()
    );
    assert!(
        !c.prepare("SELECT 1 FROM sqlite_master WHERE name='interrupted'")?
            .exists([])?
    );
    migrate(&mut c, &MIGRATIONS)?;
    assert_eq!(meta(&c, "device")?, id);
    assert!(migrate(&mut c, &MIGRATIONS[..1]).is_err());
    Ok(())
}
#[test]
fn a_damaged_file_is_kept_beside_a_new_history() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("pr-{}", meta(&db().0, "device")?));
    std::fs::create_dir(&dir)?;
    let path = dir.join("progress.sqlite");
    let kept = || -> Vec<String> {
        let names = std::fs::read_dir(&dir).unwrap();
        let names = names.map(|f| f.unwrap().file_name().into_string().unwrap());
        names
            .filter(|n| n.contains("unreadable") && !n.contains("-wal") && !n.contains("-shm"))
            .collect()
    };
    std::fs::write(&path, vec![b'x'; 9000])?;
    let mut s = Store::open(&path)?;
    assert_eq!(kept().len(), 1);
    assert_eq!(std::fs::read(dir.join(&kept()[0]))?, vec![b'x'; 9000]);
    let page = json!({"op":"lexicon","lang":"zh","today":20000,"tab":"Vocabulary"});
    let said = |v: &Value| v["rows"].to_string().contains("was damaged");
    assert!(said(&s.apply(page.clone())?));
    let mut noted = page.clone();
    noted["command"] = json!({"do":"aside"});
    assert!(!said(&s.apply(noted)?));
    assert!(!said(&s.apply(page.clone())?));
    let device = meta(&s.0, "device")?;
    s.0.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    drop(s);

    // Damage behind an intact first page is met by a query and settled when next opened.
    let mut bytes = std::fs::read(&path)?;
    bytes[4096..].fill(0xa5);
    std::fs::write(&path, bytes)?;
    if let Ok(mut s) = Store::open(&path) {
        let _ = s.apply(page);
    }
    let s = Store::open(&path)?;
    assert_ne!(meta(&s.0, "device")?, device);
    assert_eq!(kept().len(), 2);

    // A newer version is not damage.
    s.0.pragma_update(None, "user_version", 99)?;
    drop(s);
    assert!(Store::open(&path).is_err());
    assert_eq!(kept().len(), 2);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
#[test]
fn disk_full_rolls_back() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    c.execute_batch("PRAGMA max_page_count=3")?;
    assert!(
        migrate(&mut c, &MIGRATIONS)
            .unwrap_err()
            .to_string()
            .contains("full")
    );
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?,
        0
    );
    c.execute_batch("PRAGMA max_page_count=500")?;
    migrate(&mut c, &MIGRATIONS)
}
#[test]
fn progress_history_in_a_backup() -> Result<()> {
    let clock = |day: i64| json!({"at":day*86400000+43200000,"offset":0,"hour":0});
    let word = |s: &mut Store, w: &str| {
        s.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":w,"book":"b","session":"s","clock":clock(20000),"extra":{}}))
    };
    let words = |s: &Store| -> Result<Vec<String>> {
        Ok(s.0
            .prepare("SELECT word FROM events WHERE kind='lookup' ORDER BY word")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    let mut s = db();
    s.apply(json!({"op":"settings","detail":true}))?;
    s.apply(json!({"op":"goal_seen","id":"g1"}))?;
    s.apply(json!({"op":"alias","old":"a","book":"b"}))?;
    for i in 0..300 {
        word(&mut s, &format!("w{i:03}"))?;
    }
    word(&mut s, "gone")?;
    s.apply(json!({"op":"erase","lang":"zh","word":"gone"}))?;
    s.span(json!({"op":"event","kind":"span","lang":"zh","book":"b","session":"s","clock":clock(20000),"extra":{"units":2}}),
        "灯塔", |_| Some(vec![("灯塔".into(), 0)]))?;
    let file = std::env::temp_dir().join(format!("pr-{}.jsonl", meta(&s.0, "device")?));
    let path = file.to_str().unwrap();
    s.apply(json!({"op":"backup_write","path":path}))?;
    assert!(
        s.apply(json!({"op":"backup_write","path":path})).is_err(),
        "never written over"
    );

    // Merging twice adds what was missing once, and keeps what is here.
    let mut other = db();
    word(&mut other, "mine")?;
    for _ in 0..2 {
        other.apply(json!({"op":"backup_read","path":path}))?;
        assert_eq!(words(&other)?.len(), 301);
    }
    assert!(!other.detail()?, "a merge changes no setting");
    assert_eq!(meta(&other.0, "celebrated:g1")?, "1");

    // The same device after its history moved on: a merge brings nothing deleted back.
    s.apply(json!({"op":"erase","lang":"zh","word":"w000"}))?;
    word(&mut s, "later")?;
    s.apply(json!({"op":"backup_read","path":path}))?;
    assert_eq!(
        (words(&s)?.len(), words(&s)?.contains(&"w000".into())),
        (300, false)
    );

    // Replacing returns to the backup, under a new name so that new events never clash.
    s.apply(
        json!({"op":"native","lang":"zh","book":"b","rows":[{"day":20000,"ms":5,"session":"s"}]}),
    )?;
    let device = meta(&s.0, "device")?;
    s.apply(json!({"op":"backup_read","path":path,"replace":true}))?;
    let now = words(&s)?;
    assert_eq!(
        (now.len(), now[0].as_str(), now[299].as_str()),
        (300, "w000", "w299")
    );
    assert_ne!(device, meta(&s.0, "device")?);
    assert!(s.detail()?);
    let count = |q: &str| s.0.query_row(q, [], |r| r.get::<_, i64>(0));
    assert_eq!(
        count("SELECT count(*) FROM encounters WHERE word='灯塔'")?,
        1
    );
    assert_eq!(count("SELECT count(*) FROM native")?, 1);
    assert_eq!(count("SELECT n FROM daily WHERE kind='lookup'")?, 300);
    assert_eq!(count("SELECT count(*) FROM aliases")?, 1);
    check(&s.0)?;
    word(&mut s, "later")?;

    // A damaged file leaves everything as it was, even when it was to replace it.
    let mut text = std::fs::read_to_string(&file)?;
    text.truncate(text.len() - 40);
    std::fs::write(&file, text)?;
    assert!(
        s.apply(json!({"op":"backup_read","path":path,"replace":true}))
            .is_err()
    );
    assert_eq!(words(&s)?.len(), 301);
    std::fs::remove_file(file)?;
    Ok(())
}
#[test]
fn native_retries_and_backup() -> Result<()> {
    let mut s = db();
    let data = json!({"op":"native","lang":"zh","book":"b","rows":[{"day":1,"ms":3},{"day":2,"ms":5},{"day":2,"ms":5,"session":"s"}]});
    s.apply(data.clone())?;
    assert!(
        s.apply(json!({"op":"native","lang":"zh","book":"b","rows":[{"day":2,"ms":-1}]}))
            .is_err()
    );
    s.apply(data)?;
    let base = std::env::temp_dir().join(format!("pr-{}", meta(&s.0, "device")?));
    let restored = base.with_extension("copy");
    s.backup(&base)?;
    let copy = Store::restore(&base, &restored)?;
    assert!(Store::restore(&base, &restored).is_err());
    assert_eq!(
        copy.0
            .query_row("SELECT sum(ms),sum(covered) FROM native_days", [], |r| Ok(
                (r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)
            ))?,
        (8, 1)
    );
    drop(copy);
    std::fs::remove_file(base)?;
    std::fs::remove_file(restored)?;
    Ok(())
}

fn day_clock(day: i32) -> Value {
    json!({"at": i64::from(day) * 86_400_000 + 36_000_000, "offset": 0, "cutoff": 0, "zone": "UTC"})
}

#[test]
fn retention_prune_clears_scans_and_keeps_review_links() -> Result<()> {
    let mut s = db();
    set(&s.0, "review_link:zh:col1", "yedu")?;
    s.apply(
        json!({"op":"scan","lang":"zh","source":"manual","clock":day_clock(10),
        "groups":[{"status":"Listed","words":["灯塔"]}]}),
    )?;
    assert_eq!(
        s.0.query_row("SELECT count(*) FROM scans", [], |r| r.get::<_, i64>(0))?,
        1
    );
    let tok = s.apply(json!({"op":"preview","lang":"zh","before_day":20}))?["token"].clone();
    s.apply(json!({"op":"erase","lang":"zh","before_day":20,"confirm":tok,"clock":day_clock(25)}))?;
    assert_eq!(
        s.0.query_row("SELECT count(*) FROM scans", [], |r| r.get::<_, i64>(0))?,
        0
    );
    assert_eq!(
        s.0.query_row("SELECT count(*) FROM membership", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    // Partial retention prune preserves active review links.
    assert_eq!(meta(&s.0, "review_link:zh:col1")?, "yedu");
    // Next scan with the same revision re-emits baseline cleanly.
    s.apply(
        json!({"op":"scan","lang":"zh","source":"manual","clock":day_clock(26),
        "groups":[{"status":"Listed","words":["灯塔"]}]}),
    )?;
    let view =
        s.apply(json!({"op":"lexicon","lang":"zh","tab":"Vocabulary","word":"灯塔","today":26}))?;
    assert_eq!(view["board"]["side"]["value"], "Known");
    Ok(())
}

#[test]
fn word_history_emits_status_controls_and_respects_manual_unknown() -> Result<()> {
    let mut s = db();
    // Day 10: book credits 见; Day 11: user marks 见 Unknown; Day 12: another book credits 见.
    s.apply(
        json!({"op":"scan","lang":"zh","source":"books","clock":day_clock(10),
        "groups":[{"id":"b1","status":"Listed","words":["见"]}]}),
    )?;
    let v1 =
        s.apply(json!({"op":"lexicon","lang":"zh","tab":"Vocabulary","word":"见","today":10}))?;
    assert_eq!(v1["board"]["side"]["value"], "Known");
    // Books count includes the crediting book (1, not 0).
    let facts = v1["board"]["side"]["facts"].as_array().unwrap();
    assert!(
        facts
            .iter()
            .any(|f| f["label"] == "Books" && f["value"] == "1"),
        "expected Books=1 in {facts:?}"
    );
    // Status buttons are present in rows so "Change its status" is functional.
    let rows = v1["rows"].as_array().unwrap();
    assert!(
        rows.iter().any(|r| {
            r["buttons"].as_array().is_some_and(|bs| {
                bs.iter()
                    .any(|b| b["label"] == "Mark unknown…" || b["label"] == "Mark known")
            })
        }),
        "expected status controls in Word history rows"
    );
    // Marking Unknown overrides subsequent book credit in Story::turns too.
    s.apply(
        json!({"op":"scan","lang":"zh","source":"manual","clock":day_clock(11),
        "groups":[{"status":"Unknown","words":["见"]}]}),
    )?;
    s.apply(json!({"op":"scan","lang":"zh","source":"books","clock":day_clock(12),
        "groups":[{"id":"b1","status":"Listed","words":["见"]},{"id":"b2","status":"Listed","words":["见"]}]}))?;
    let v2 =
        s.apply(json!({"op":"lexicon","lang":"zh","tab":"Vocabulary","word":"见","today":12}))?;
    assert_eq!(v2["board"]["side"]["value"], "Not known");
    Ok(())
}

#[test]
fn japanese_known_does_not_fold_chinese_t2s_and_aside_banner_shows_on_board() -> Result<()> {
    let mut s = db();
    // In Japanese, 里 and 裏 are distinct words and must not collide under Chinese T2S.
    s.apply(
        json!({"op":"scan","lang":"ja","source":"manual","clock":day_clock(10),
        "groups":[{"status":"Listed","words":["里"]}]}),
    )?;
    let known =
        s.apply(json!({"op":"lexicon","lang":"ja","tab":"Vocabulary","word":"里","today":10}))?;
    assert_eq!(known["board"]["side"]["value"], "Known");
    let other =
        s.apply(json!({"op":"lexicon","lang":"ja","tab":"Vocabulary","word":"裏","today":10}))?;
    assert_eq!(other["board"]["side"]["value"], "Not known");

    // Corrupted-history aside banner appears in board["main"] as well as rows.
    set(&s.0, "aside", "progress.damaged.sqlite")?;
    let view =
        s.apply(json!({"op":"lexicon","lang":"ja","tab":"Overview","today":10,"compact":true}))?;
    let main = view["board"]["main"].as_array().unwrap();
    assert_eq!(main[0]["t"], "note");
    assert_eq!(main[0]["button"]["send"]["do"], "aside");
    Ok(())
}

#[test]
fn negative_net_growth_formats_signed_without_u64_wrap() -> Result<()> {
    let mut s = db();
    // Day 10: 5 words known; Day 12: 3 words lost -> NetGrowth = -3.
    s.apply(
        json!({"op":"scan","lang":"zh","source":"manual","clock":day_clock(10),
        "groups":[{"status":"Listed","words":["一","二","三","四","五"]}]}),
    )?;
    s.apply(
        json!({"op":"scan","lang":"zh","source":"manual","clock":day_clock(12),
        "groups":[{"status":"Listed","words":["一","二"]}]}),
    )?;
    let res = s.apply(json!({
        "op":"goals","action":"create","lang":"zh","today":12,"clock":day_clock(12),"catalog":[],
        "draft":{"metric":"NetGrowth","scope":"language","books":[],"label":"","start":"1970-01-12","deadline":"1970-01-20","lifetime":false,"target":10,"options":{}}
    }))?;
    let card_val = res["rows"][0]["card"]["value"].as_str().unwrap();
    assert!(
        card_val.starts_with('-'),
        "expected signed negative value, got {card_val}"
    );
    assert!(!card_val.contains("18,446,744"), "u64 wrap in {card_val}");
    let label_cur = res["rows"][0]["labels"]["current"]
        .as_str()
        .unwrap_or_default();
    assert!(!label_cur.contains("18,446,744"), "u64 wrap in {label_cur}");
    Ok(())
}

//! What stays after a killed process, a full disk, a long absence or a deletion.
use super::*;
use crate::stats::format_ymd;
const DAY: i32 = 20_000;
const HOUR: i64 = 3_600_000;
fn at(day: i32, ms: i64) -> Value {
    json!({"at":i64::from(day) * 86_400_000 + 12 * HOUR + ms,"offset":0,"hour":0})
}
fn event(kind: &str, day: i32, n: i64, word: &str) -> Value {
    json!({"op":"event","kind":kind,"lang":"zh","word":word,"book":"b","session":format!("s{day}"),"clock":at(day, n * 1000),"extra":{"occurrence":format!("{day}.{n}")}})
}
fn read(db: &mut Store, day: i32, text: &str) -> Result<()> {
    let mut page = event("span", day, 900, "");
    page["extra"] = json!({"chapter":1,"paragraph":1,"units":text.chars().count()});
    db.span(page, text, |s| {
        Some(
            s.char_indices()
                .map(|(i, c)| (c.to_string(), i as u32))
                .collect(),
        )
    })
}
fn sessions(db: &mut Store, days: &[i32]) -> Result<()> {
    let start = |d: i32| i64::from(d) * 86_400_000 + 12 * HOUR;
    let rows = days.iter().flat_map(|d| {
        let row = json!({"day":d,"ms":HOUR,"units":9000,"listening":0,"heard":0});
        let mut session = row.clone();
        (session["session"], session["started"], session["ended"]) = (
            json!(format!("s{d}")),
            json!(start(*d)),
            json!(start(*d) + HOUR),
        );
        [row, session]
    });
    db.apply(json!({"op":"native","lang":"zh","book":"b","rows":rows.collect::<Vec<_>>()}))?;
    Ok(())
}
/// Every page of every section, as both apps would draw it.
fn pages(db: &mut Store, today: i32) -> Result<Vec<(String, String)>> {
    let shelf = shelf::Shelf::default();
    lexicon::SECTIONS.iter().flat_map(|s| s.1).chain(&["Import"]).map(|tab| {
        let q = json!({"op":"lexicon","lang":"zh","today":today,"clock":at(today, 0),"tab":tab,"days":36600,"details":true});
        let page = db.view(q, Some(&shelf)).map_err(|e| format!("{tab}: {e}"))?;
        assert!(!page["rows"].to_string().contains("NaN"), "{tab}");
        Ok((tab.to_string(), page.to_string()))
    }).collect()
}
fn counts(db: &Store) -> Result<[i64; 4]> {
    Ok([
        "SELECT count(*) FROM events",
        "SELECT count(*) FROM feed WHERE event IS NOT NULL",
        "SELECT coalesce(sum(n),0) FROM daily",
        "SELECT CAST(coalesce(max(value),0) AS INTEGER) FROM meta WHERE key='sequence'",
    ]
    .map(|q| db.0.query_row(q, [], |r| r.get(0)).unwrap()))
}

#[test]
fn progress_killed_while_recording() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "progress-killed-{}-{}",
        std::process::id(),
        digest(format!("{:?}", std::time::Instant::now()))
    ));
    std::fs::create_dir(&dir)?;
    let file = dir.join("progress.sqlite");
    let child = |step: &str| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "progress::history::failure_tests::progress_killed_child",
                "--nocapture",
            ])
            .env("HANSTAT_KILLED", &file)
            .env("HANSTAT_STEP", step)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
    };
    let mut last = 0;
    for step in ["between", "inside", "between", "rebuild"] {
        assert!(!child(step)?.success());
        let mut db = Store::open(&file)?;
        assert!(
            meta(&db.0, "aside")?.is_empty(),
            "{step}: the file was taken for damaged"
        );
        check(&db.0)?;
        let n = counts(&db)?;
        assert!(
            n[0] >= last && n.iter().all(|m| *m == n[0]),
            "{step}: {n:?}"
        );
        while db.apply(json!({"op":"rebuild"}))?["more"] == true {}
        assert_eq!(counts(&db)?, n, "{step}: after a rebuild");
        last = n[0] + 1;
        db.apply(event("lookup", DAY, 5000 + last, "续"))?;
        assert_eq!(counts(&db)?[0], last, "{step}: recording goes on");
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
#[ignore = "Child process of progress_killed_while_recording only"]
fn progress_killed_child() {
    let mut db = Store::open(Path::new(&std::env::var_os("HANSTAT_KILLED").unwrap())).unwrap();
    let from = counts(&db).unwrap()[0];
    for i in 0..1500 {
        db.apply(event("lookup", DAY, from + i, "明")).unwrap();
        if i == 40 && std::env::var("HANSTAT_STEP").unwrap() != "rebuild" {
            break;
        }
    }
    match std::env::var("HANSTAT_STEP").unwrap().as_str() {
        "inside" => {
            let tx = db.0.transaction().unwrap();
            for i in 0..5000 {
                events::event(&tx, &event("lookup", DAY, 9000 + i, "暗")).unwrap()
            }
            std::process::abort()
        }
        "rebuild" => {
            assert_eq!(db.apply(json!({"op":"rebuild"})).unwrap()["more"], true);
            std::process::abort()
        }
        _ => std::process::abort(),
    }
}

#[test]
fn progress_full_disk_keeps_the_last_result() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    db.apply(json!({"op":"settings","detail":true}))?;
    sessions(&mut db, &[DAY])?;
    let pages_now: i64 = db.0.query_row("PRAGMA page_count", [], |r| r.get(0))?;
    db.0.execute_batch(&format!("PRAGMA max_page_count={}", pages_now + 12))?;
    let mut n = 0;
    let error = loop {
        n += 1;
        match db.apply(event("lookup", DAY, n, "明")) {
            Ok(_) => assert!(n < 10_000),
            Err(e) => break e.to_string(),
        }
    };
    assert!(error.contains("full"), "{error}");
    let kept = counts(&db)?;
    assert_eq!(kept, [n - 1; 4]);
    assert!(read(&mut db, DAY, &"山水".repeat(3000)).is_err());
    let words = (0..5000).map(|i| format!("词{i}")).collect::<Vec<_>>();
    assert!(db.apply(json!({"op":"scan","source":"manual","lang":"zh","clock":at(DAY, 0),"groups":[{"status":"Listed","words":words}]})).is_err());
    assert_eq!(counts(&db)?, kept);
    assert!(!SUSPECT.load(Ordering::Relaxed), "a full disk is no damage");
    pages(&mut db, DAY)?;
    // Space again: the same requests go through, once.
    db.0.execute_batch("PRAGMA max_page_count=100000")?;
    db.apply(event("lookup", DAY, n, "明"))?;
    assert_eq!(counts(&db)?, [n; 4]);
    Ok(())
}

#[test]
fn progress_long_absence_and_deletion_leave_no_detail() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    db.apply(json!({"op":"settings","detail":true}))?;
    let secret = "秘";
    for d in 0..6 {
        read(&mut db, DAY + d, &format!("山水{secret}鹤").repeat(20))?;
        for (i, w) in ["山", secret, "鹤"].iter().enumerate() {
            db.apply(event("lookup", DAY + d, 10 + i as i64 * 40, w))?;
        }
        db.apply(event("save", DAY + d, 200, secret))?;
    }
    db.apply(json!({"op":"scan","source":"manual","lang":"zh","clock":at(DAY, 0),"groups":[]}))?;
    db.apply(json!({"op":"scan","source":"manual","lang":"zh","clock":at(DAY + 3, 0),"groups":[{"status":"Listed","words":[secret, "山"]}]}))?;
    sessions(&mut db, &(DAY..DAY + 6).collect::<Vec<_>>())?;
    db.apply(json!({"op":"goals","action":"create","lang":"zh","today":DAY,"clock":at(DAY, 0),
        "draft":{"metric":"Volume","scope":"language","books":[],"target":500_000,"start":format_ymd(DAY),"deadline":format_ymd(DAY + 30)}}))?;
    // The book is not in the Library, and nobody read for three years.
    let away = DAY + 1100;
    assert!(
        pages(&mut db, away)?.iter().any(|p| p.1.contains(secret)),
        "the test word is shown before"
    );
    let goals = db.apply(
        json!({"op":"goals","action":"list","lang":"zh","today":away,"clock":at(away, 0)}),
    )?;
    assert_eq!(goals["rows"][0]["status"], "Missed");
    let token = db.apply(json!({"op":"preview","lang":"zh"}))?["token"].clone();
    db.apply(json!({"op":"erase","lang":"zh","confirm":token}))?;
    for (tab, said) in pages(&mut db, away)? {
        assert!(
            !said.contains(secret),
            "{tab} still names a deleted word: {said}"
        )
    }
    let dir = std::env::temp_dir().join(format!(
        "progress-erased-{}-{}",
        std::process::id(),
        digest(format!("{:?}", std::time::Instant::now()))
    ));
    std::fs::create_dir(&dir)?;
    let file = dir.join("progress.jsonl");
    db.apply(json!({"op":"backup_write","path":file.to_string_lossy()}))?;
    let saved = std::fs::read_to_string(&file)?;
    std::fs::remove_dir_all(dir)?;
    assert!(!saved.contains(secret), "the backup still names it");
    for category in [1, 2, 4, 8] {
        let page = db.apply(json!({"op":"page","category":category}))?;
        assert!(
            !page.to_string().contains(secret),
            "sync {category} still names it"
        )
    }
    assert!(
        !db.apply(json!({"op":"inspect","lang":"zh"}))?
            .to_string()
            .contains(secret),
        "the export still names it"
    );
    // The tracker owns reading time, so that stays.
    assert_eq!(
        db.apply(json!({"op":"status","lang":"zh"}))?["ms"],
        6 * HOUR
    );
    Ok(())
}

//! Offline provider fixtures and an explicitly selected, disposable Pixel pairing.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hanstat::progress_history as history;
use serde_json::{Value, json};
use std::process::Command;

type Files = BTreeMap<String, String>;
fn cloud(files: &mut Files, db: &std::path::Path) {
    let snapshot = files.clone();
    let paths = files.keys().cloned().collect();
    let mut store = hanstat_progress::history::Store::open(db).unwrap();
    sync_progress_pages(
        4,
        true,
        paths,
        |v| store.apply(v).map_err(|e| e.to_string()),
        |path| Ok(snapshot[path].as_bytes().to_vec()),
        |path, bytes| {
            assert!(
                files
                    .insert(path.to_owned(), String::from_utf8(bytes.to_vec()).unwrap())
                    .is_none()
            );
            Ok(())
        },
        &|_, _, _| (),
    )
    .unwrap();
}

/// Damaged files among the history of another device: the others are used, and it is told.
#[test]
fn damaged_history_files_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::new();
    let there = dir.path().join("there.sqlite");
    let mut store = hanstat_progress::history::Store::open(&there).unwrap();
    store
        .apply(json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":{"at":1_750_000_000_000i64},
            "groups":[{"status":"Listed","words":["灯塔"]}]}))
        .unwrap();
    drop(store);
    cloud(&mut files, &there);
    let good = files.len();
    assert!(good > 0);
    let name = files.keys().next().unwrap().clone();
    let (start, _) = name.rsplit_once('-').unwrap();
    let hash = |c: &str| c.repeat(64);
    files.insert(format!("{start}-{}.json", hash("a")), "{\"cut".into());
    files.insert(format!("{start}-{}.json", hash("b")), files[&name].clone());

    let here = dir.path().join("here.sqlite");
    let mut store = hanstat_progress::history::Store::open(&here).unwrap();
    let mut got = 0;
    let told = sync_progress_pages(
        15,
        true,
        files.keys().cloned().collect(),
        |v| {
            let received = v["op"] == "receive";
            let out = store.apply(v).map_err(|e| e.to_string());
            got += usize::from(received && out.is_ok());
            out
        },
        |path| Ok(files[path].as_bytes().to_vec()),
        |_, _| Ok(()),
        &|_, _, _| (),
    )
    .unwrap();
    assert_eq!(got, good);
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("2 parts"), "{told:?}");
}

fn adb(args: &[&str]) -> String {
    let out = Command::new(std::env::var_os("HANSTAT_TEST_ADB").unwrap())
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ADB exited {:?}: {} {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

pub(super) struct Forward(String);
impl Drop for Forward {
    fn drop(&mut self) {
        let _ = Command::new(std::env::var_os("HANSTAT_TEST_ADB").unwrap())
            .args(["reverse", "--remove", &format!("tcp:{}", self.0)])
            .output();
    }
}

fn seed_review_history() {
    let file = include_str!("../../crates/progress/src/history/reviews-fixture.json");
    for i in 0..3 {
        let token =
            history::request(json!({"op":"reviews","action":"stage","lang":"zh","file":file}))
                .unwrap()["token"]
                .clone();
        let r=history::request(json!({"op":"reviews","action":"commit","lang":"zh","clock":history::stamp(),"token":token})).unwrap();
        assert_eq!(r["duplicate"] == true, i > 0);
    }
}

#[test]
#[ignore = "Populate a fresh isolated desktop profile for the visual goal check"]
fn progress_chart_fixture() {
    let path = std::path::PathBuf::from(std::env::var_os("HANSTAT_CHART_FIXTURE").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert_eq!(history::path(), path);
    assert!(!path.exists());
    let today = reading_stats::local_day(reading_stats::now(), 4);
    let date = hanstat_stats::stats::format_ymd;
    if std::env::var_os("HANSTAT_HISTORY_FIXTURE").is_some() {
        seed_review_history();
        return;
    }
    // Words known at first, then the same words and the ones learned later.
    if let Some(file) = std::env::var_os("HANSTAT_SHELF_FIXTURE") {
        let v: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        for step in v.as_array().unwrap() {
            let clock =
                json!({"at":(i64::from(today)+step["day"].as_i64().unwrap())*86400000+43200000});
            history::request(
                json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":clock,
                "groups":[{"status":"Listed","words":step["words"]}]}),
            )
            .unwrap();
        }
        return;
    }
    if std::env::var_os("HANSTAT_PLAN_FIXTURE").is_some() {
        let mut cmd = json!({"op":"goals","lang":"zh","today":today,"clock":history::stamp(),"action":"annual"});
        let id = history::request(cmd.clone()).unwrap()["created"].clone();
        cmd["action"] = json!("pin");
        cmd["id"] = id;
        history::request(cmd.clone()).unwrap();
        cmd["action"] = json!("create");
        cmd["id"] = Value::Null;
        cmd["draft"] = json!({"metric":"Reading","scope":"language","books":[],"target":420,"start":date(today-14),
            "options":{"cycle":"Week","week":"7","weights":"1,1,1,1,1,2,2","carry":"60","minimum":"300","stretch":"540"}});
        history::request(cmd).unwrap();
        return;
    }
    for (metric, target, days) in [("Reading", 600, 15), ("Volume", 1000000, 40)] {
        history::request(json!({"op":"goals","lang":"zh","today":today,"clock":history::stamp(),
            "action":"create","draft":{"metric":metric,"scope":"language","books":[],"target":target,
                "start":date(today-28),"deadline":date(today+days)}})).unwrap();
    }
}

#[test]
#[ignore = "Writes the backup of a scratch desktop profile, to restore on a test phone"]
fn progress_backup_fixture() {
    let out = std::path::PathBuf::from(std::env::var_os("HANSTAT_BACKUP_FIXTURE").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert!(history::path().to_string_lossy().contains("scratchpad"));
    let store = crate::store::YeduStore::load();
    let reader = LanReaderState {
        layout: ReaderLayoutMode::SinglePage,
        theme_id: "mocha".into(),
        font_size: 20.,
        line_height: 1.8,
        prefs: Default::default(),
    };
    let profile = super::backup_snapshot(&store, &reader).unwrap();
    let books = store
        .books
        .iter()
        .map(|b| (b.id.clone(), b.path.clone()))
        .collect::<Vec<_>>();
    let made =
        crate::backup::export(&out, &profile, &books, [true, false, false, false, false]).unwrap();
    let ready = crate::backup::prepare(&out).unwrap();
    assert_eq!(ready.manifest.files.len(), made.files.len());
    println!(
        "{} files, {} bytes, {} books, {} sessions",
        made.files.len(),
        made.total_bytes,
        profile.books.len(),
        profile.sessions.len()
    );
}

/// An upgrade leaves every older store as it was, and a backup moves the whole
/// profile to another computer, replacing what was there.
#[test]
fn progress_upgrade_and_replaced_profile() {
    let root = tempfile::tempdir().unwrap();
    // The last step only opens the replaced profile again.
    for step in ["write", "replace", "reopen"] {
        let home = root
            .path()
            .join(if step == "reopen" { "replace" } else { step });
        if step != "reopen" {
            std::fs::create_dir(&home).unwrap();
        }
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "sync_backend::progress_sync_tests::progress_profile_step",
                "--nocapture",
            ])
            .env("HANSTAT_NO_SYNC", "1")
            .env("HANSTAT_DATA_DIR", &home)
            .env("LOCALAPPDATA", &home)
            .env("APPDATA", &home)
            .env("HANSTAT_PAIR_TEST", &home)
            .env("HANSTAT_PROFILE_STEP", step)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{step}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(root.path().join(format!("{step}.json")).exists());
    }
    let read = |step: &str| -> Value {
        serde_json::from_slice(&std::fs::read(root.path().join(format!("{step}.json"))).unwrap())
            .unwrap()
    };
    for step in ["replace", "reopen"] {
        for (k, v) in read("write").as_object().unwrap() {
            assert_eq!(*v, read(step)[k], "{step}: {k}")
        }
    }
}

#[test]
#[ignore = "Child process of progress_upgrade_and_replaced_profile only"]
fn progress_profile_step() {
    use hanstat::known::Settings as Known;
    let home = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert_eq!(hanstat::models::app_dir(), home);
    let step = std::env::var("HANSTAT_PROFILE_STEP").unwrap();
    let first = step == "write";
    let archive = home.parent().unwrap().join("made.yedubak");
    if step == "reopen" {
        return progress_profile_state(&home, &step);
    }
    assert_eq!(home.read_dir().unwrap().count(), 0);
    // The second computer has another reader's data, which has to go.
    let (book, title, word) = if first {
        ("a", "山", "灯塔")
    } else {
        ("b", "海", "帆船")
    };
    let file = home.join(format!("{title}.txt"));
    std::fs::write(&file, format!("第一章\n{title}上有{word}。").repeat(40)).unwrap();
    let kept = hanstat::books::import(
        &hanstat::books::dir_in(&hanstat::history::History::path()),
        &file,
        None,
    )
    .unwrap();
    let id = kept.id;
    let (mut shelf, _) = hanstat::history::History::load();
    shelf
        .record_uncounted(hanstat::history::Entry {
            id: id.clone(),
            title: title.into(),
            path: kept.path,
            stats: hanstat::history::Stats::uncounted(hanstat_reading_core::lang::Lang::Zh, "TXT"),
            analysed: 0,
            sections: None,
            inputs: String::new(),
        })
        .unwrap();
    let session = |n: u64| -> lan::SyncSession {
        serde_json::from_value(json!({"id":format!("{book}-{n}"),"book_id":id,"book_title":title,"day_epoch":20000+n,
            "started_secs":(20000+n)*86400+43200,"ended_secs":(20000+n)*86400+44400,"read_secs":1200,"read_chars":3000,"listen_secs":60,"listen_chars":90})).unwrap()
    };
    reading_stats::merge_sync_sessions(&(0..3).map(session).collect::<Vec<_>>()).unwrap();
    reading_stats::edit(|s| {
        s.settings.goal_listening = first;
        s.set_goal(19990, 10, 0);
        s.set_goal(20001, if first { 20 } else { 45 }, 0);
        s.places.insert(
            id.clone(),
            serde_json::from_value(
                json!({"spine":0,"offset":4,"progress":0.25,"saved":1728043200}),
            )
            .unwrap(),
        );
    });
    reading_stats::save().unwrap();
    let known = Known {
        marked: vec![word.into()],
        levels: vec![if first { 1 } else { 2 }],
        ..Default::default()
    };
    std::fs::write(Known::path(), serde_json::to_vec(&known).unwrap()).unwrap();
    crate::saved_words::merge_sync(&serde_json::from_value(json!({"items":[{"word":word,"book_id":id,"fields_json":"{}","updated_at":1728043200000u64}]})).unwrap()).unwrap();
    let before = progress_older_stores();
    // The first start with Progress: the history is built from the older stores.
    // Saved stats reach the history from their own thread: wait for both.
    reading_stats::flush();
    for part in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(home.join(format!("progress.sqlite{part}")));
    }
    assert!(!history::path().exists());
    history::reconcile(None);
    history::edited(&Known::load().0);
    history::flush();
    assert_eq!(history::error(), None);
    assert_eq!(
        progress_older_stores(),
        before,
        "the upgrade changed an older store"
    );
    history::request(json!({"op":"event","lang":"zh","kind":"lookup","word":word,"book":id,"clock":{"at":20001*86400000i64}})).unwrap();
    history::request(json!({"op":"goals","lang":"zh","today":20002,"clock":{"at":20002*86400000i64},"action":"create",
        "draft":{"metric":"Volume","scope":"language","books":[],"target":if first{50000}else{70000},"start":"2024-10-04","deadline":"2024-12-31"}})).unwrap();
    let mut store = crate::store::YeduStore::load();
    let reader = LanReaderState {
        layout: ReaderLayoutMode::SinglePage,
        theme_id: "mocha".into(),
        font_size: 20.,
        line_height: 1.8,
        prefs: Default::default(),
    };
    if first {
        let profile = super::backup_snapshot(&store, &reader).unwrap();
        assert_eq!(profile.books.len(), 1);
        let books = store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect::<Vec<_>>();
        crate::backup::export(
            &archive,
            &profile,
            &books,
            [true, false, false, false, false],
        )
        .unwrap();
    } else {
        for _ in 0..2 {
            let prepared = crate::backup::prepare(&archive).unwrap();
            crate::backup::restore(&mut store, prepared, Some(&home.join("rollback"))).unwrap();
            history::flush();
            assert_eq!(history::error(), None);
        }
    }
    progress_profile_state(&home, &step);
}

/// What the stores before Progress hold.
fn progress_older_stores() -> Value {
    let (k, _) = hanstat::known::Settings::load();
    let today = 20002;
    reading_stats::with(|s| {
        let sum = s.summary(today);
        json!({"goals":s.goals.iter().map(|g|json!([g.from_day,g.minutes,g.chars])).collect::<Vec<_>>(),"listening":s.settings.goal_listening,
            "places":s.places.iter().map(|(k,p)|json!([k,p.spine,p.source])).collect::<Vec<_>>(),"streaks":[sum.read_streak.0,sum.goal_streak.0],
            "books":s.books.iter().map(|(k,b)|json!([k,b.sessions.len(),b.days])).collect::<Vec<_>>(),
            "marked":k.marked,"levels":k.levels,"saved":crate::saved_words::words().unwrap().into_iter().collect::<std::collections::BTreeSet<_>>()})
    })
}

fn progress_profile_state(home: &std::path::Path, step: &str) {
    let mut seen = progress_older_stores();
    let status = history::request(json!({"op":"status","lang":"zh"})).unwrap();
    for k in ["ms", "listening", "sessions", "lookups", "changes"] {
        seen[k] = status[k].clone()
    }
    let goals = history::request(
        json!({"op":"goals","lang":"zh","today":20002,"clock":{"at":20002*86400000i64+1}}),
    )
    .unwrap();
    seen["targets"] = goals["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| json!([g["id"], g["definition"], g["status"]]))
        .collect();
    std::fs::write(
        home.parent().unwrap().join(format!("{step}.json")),
        seen.to_string(),
    )
    .unwrap();
}

#[test]
#[ignore = "Adds read text, lookups and rereads to a scratch desktop profile for the visual check"]
fn progress_reading_fixture() {
    let path = std::path::PathBuf::from(std::env::var_os("HANSTAT_CHART_FIXTURE").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert!(path.to_string_lossy().contains("scratchpad"));
    assert_eq!(history::path(), path);
    let today = reading_stats::local_day(reading_stats::now(), 4);
    let at = |day: i32, min: i64| (i64::from(today + day) * 1440 + 480 + min) * 60_000;
    let ask = |v: Value| history::request(v).unwrap();
    ask(json!({"op":"settings","detail":true}));
    // Only words known from a day before the reading, for more coverage.
    if let Ok(words) = std::env::var("HANSTAT_READING_KNOWN") {
        ask(
            json!({"op":"scan","source":"anki:fixture","lang":"zh","fold":true,"clock":{"at":at(-25,0),"offset":0,"hour":4},
            "groups":[{"status":"Mature","words":words.split(' ').collect::<Vec<_>>()}]}),
        );
        return;
    }
    // Words mined after the reading above: saved, made into cards, refused, learned.
    if std::env::var_os("HANSTAT_READING_MINED").is_some() {
        let event = |kind: &str, day: i32, word: &str, extra: Value| {
            ask(
                json!({"op":"event","kind":kind,"lang":"zh","word":word,"clock":{"at":at(day,900),"offset":0,"hour":4},"extra":extra}),
            );
        };
        for (i, w) in ["罗盘", "渔船", "潮汐", "桅杆", "海鸥", "熵"]
            .into_iter()
            .enumerate()
        {
            if i % 2 == 0 {
                event("save", -15, w, json!({}))
            }
            if i < 5 {
                event(
                    "card",
                    -14 + i as i32,
                    w,
                    json!({"note":900+i,"dict":(["CC-CEDICT","现代汉语词典"][i%2])}),
                )
            }
        }
        event("attempt", -9, "罗盘", json!({"reason":"exists"}));
        event("card", -8, "灯塔", json!({"note":990}));
        for (day, status, words) in [
            (-10, "Young", vec!["罗盘", "渔船", "潮汐"]),
            (-3, "Mature", vec!["罗盘", "渔船"]),
        ] {
            ask(
                json!({"op":"scan","source":"anki:mined","lang":"zh","fold":true,"clock":{"at":at(day,960),"offset":0,"hour":4},"groups":[{"status":status,"words":words}]}),
            );
        }
        return;
    }
    let cutter = hanstat_analysis::reader_words::ChineseCutter::new(
        hanstat::segment::SegmenterKind::Jieba,
        &[],
        &[],
        None,
        &[],
        hanstat_reading_core::script::Variant::Simplified,
    )
    .unwrap();
    let mut store = hanstat_progress::history::Store::open(&path).unwrap();
    let mut books = std::env::var("HANSTAT_READING_FIXTURE")
        .unwrap()
        .split(';')
        .map(|f| {
            let f = std::path::Path::new(f);
            let mut b = crate::store::load_open_book_blocking(f, None, None, false)
                .unwrap()
                .0;
            for c in 0..b.chapters.len() {
                b.ensure_chapter_loaded(c);
            }
            b
        })
        .collect::<Vec<_>>();
    books.sort_by_key(|b| {
        std::cmp::Reverse(b.chapters.iter().map(|c| c.paragraphs.len()).sum::<usize>())
    });
    let hard = [
        "罗盘", "渔船", "潮汐", "桅杆", "海鸥", "熵", "量子", "微分", "传播",
    ];
    let mut n = 0;
    let mut sessions = vec![];
    // Day, book, first paragraph, characters, minutes, most lookups.
    let mut plan = vec![(-19, 0, 0, 5000, 25, 9), (-2, 0, 0, 5000, 14, 1)];
    for i in 0..15 {
        plan.push((
            -17 + i,
            (i as usize + 1) % 3,
            40 * (i as usize / 3 + 1),
            4200 + 100 * i as usize,
            16 - i as i64 / 3,
            6 - i as usize / 3,
        ));
    }
    for (day, book, skip, chars, mins, most) in plan {
        n += 1;
        let b = &books[book];
        let id = format!("fixture-{}-{n}", &books[0].id[..6]);
        let start = i64::from(n) * 20;
        let event = |kind: &str, min: i64, word: &str, extra: Value| {
            ask(
                json!({"op":"event","kind":kind,"lang":"zh","book":b.id,"session":id,"word":word,"clock":{"at":at(day,min),"offset":0,"hour":4},"extra":extra}),
            )
        };
        event("watch", start, "", json!({}));
        let all = b
            .chapters
            .iter()
            .enumerate()
            .flat_map(|(c, v)| v.paragraphs.iter().enumerate().map(move |(p, t)| (c, p, t)))
            .filter(|p| !p.2.trim().is_empty())
            .cycle()
            .skip(skip)
            .take(400)
            .collect::<Vec<_>>();
        let (mut left, mut looks, mut units) = (chars, 0, 0);
        for (c, p, t) in all {
            if left == 0 {
                break;
            }
            let u = super::super::reader_state::count_counted_chars(
                t,
                hanstat_reading_core::lang::Lang::Zh,
            ) as usize;
            left = left.saturating_sub(u);
            units += u as u64;
            for w in hard {
                if looks < most
                    && let Some(byte) = t.find(w)
                {
                    looks += 1;
                    let mark = json!({"occurrence":format!("{id}.{looks}"),"chapter":c,"paragraph":p,"start":byte,"end":byte+w.len(),"duration":8000});
                    event("lookup", start + looks as i64, w, mark.clone());
                    event("close", start + looks as i64, w, mark);
                }
            }
            store.span(json!({"op":"event","kind":"span","lang":"zh","book":b.id,"session":id,"clock":{"at":at(day,start+mins),"offset":0,"hour":4},
                "extra":{"chapter":c,"paragraph":p,"start":0,"units":u,"duration":0,"reason":"read"}}), t,
                |s| hanstat_analysis::encounters::words(s, hanstat_reading_core::lang::Lang::Zh, Some(&cutter), None, |_| None)).unwrap();
        }
        println!(
            "{id}: day {day}, {}, {units} characters, {looks} lookups",
            b.title
        );
        sessions.push(serde_json::from_value::<lan::SyncSession>(json!({"id":id,"book_id":b.id,"book_title":b.title,"day_epoch":today+day,
            "started_secs":at(day,start)/1000,"ended_secs":at(day,start+mins)/1000,"read_secs":mins*60,"read_chars":units})).unwrap());
    }
    reading_stats::merge_sync_sessions(&sessions).unwrap();
}

#[test]
#[ignore = "Requires a phone with the scratch app and ProgressIntegrationTest installed"]
fn progress_pixel_pairing() {
    // Start the test process with an empty profile before any app singleton is initialized.
    let scratch = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "sync_backend::progress_sync_tests::progress_isolated_peer",
            "--nocapture",
        ])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", scratch.path())
        .env("LOCALAPPDATA", scratch.path())
        .env("APPDATA", scratch.path())
        .env("HANSTAT_PAIR_TEST", scratch.path())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(scratch.path().join("passed").exists());
}

#[test]
#[ignore = "Child process of progress_pixel_pairing only"]
fn progress_isolated_peer() {
    let root = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert_eq!(hanstat::models::app_dir(), root);
    assert_eq!(root.read_dir().unwrap().count(), 0);
    let book = "a".repeat(64);
    let session:lan::SyncSession=serde_json::from_value(json!({"id":"fixture-session","book_id":book,"book_title":"山",
        "day_epoch":20000,"started_secs":1728043200,"ended_secs":1728043260,"read_secs":60,"read_chars":30})).unwrap();
    reading_stats::merge_sync_sessions(&[session]).unwrap();
    history::reconcile(None);
    history::flush();
    assert_eq!(history::error(), None);
    let check = |db: &std::path::Path, count: i32| {
        let mut store = hanstat_progress::history::Store::open(db).unwrap();
        let s = store.apply(json!({"op":"status","lang":"zh"})).unwrap();
        assert_eq!(s["sessions"], 1, "{s}");
        assert_eq!(s["ms"], 60000);
        assert_eq!(s["lookups"], count);
        assert_eq!(s["changes"], 1);
        let rows = store.apply(json!({"op":"inspect","lang":"zh"})).unwrap();
        let saved = rows["lines"]
            .as_str()
            .unwrap()
            .lines()
            .map(|r| serde_json::from_str::<Value>(r).unwrap())
            .filter(|v| v["kind"] == "save")
            .count();
        assert_eq!(saved, (count - 1) as usize);
    };
    history::request(json!({"op":"event","lang":"zh","kind":"lookup","word":"山","clock":{"at":10000},"extra":{"occurrence":"desktop"}})).unwrap();
    for groups in [json!([]), json!([{"status":"Listed","words":["山"]}])] {
        history::request(
            json!({"op":"scan","lang":"zh","source":"manual","clock":{"at":10001},"groups":groups}),
        )
        .unwrap();
    }
    let db = history::path();
    check(&db, 1);
    let cloud_db = root.join("cloud.sqlite");
    hanstat_progress::history::Store::open(&db)
        .unwrap()
        .backup(&cloud_db)
        .unwrap();
    let mut files = Files::new();
    cloud(&mut files, &cloud_db);
    // A separate goal category travels only in rounds four and five.
    let goal_input = |offset: i64, known: i64| {
        json!({"op":"goals","lang":"zh","known":known,"today":20000+offset,
        "clock":{"at":(20000+offset)*86400000+1}})
    };
    let mut reading_id = Value::Null;
    for (offset, target) in [(1, 5000), (2, 5500), (6, 6000), (8, 100000)] {
        let mut v = goal_input(0, 4900);
        v["action"] = json!("create");
        v["draft"] = json!({"metric":if offset==8{"Volume"}else{"Vocabulary"},"scope":"language","books":[],"target":target,
            "start":"2024-10-04","deadline":hanstat_stats::stats::format_ymd(20000+offset)});
        let r = history::request(v).unwrap();
        reading_id = r["rows"].as_array().unwrap().last().unwrap()["id"].clone();
    }
    let mut pin = goal_input(0, 4900);
    pin["id"] = reading_id.clone();
    pin["action"] = json!("pin");
    history::request(pin).unwrap();
    // Achievements travel with the goals. Each side finds the same tier, and it stays one.
    let mut shelf = hanstat_progress::history::shelf::Shelf::default();
    shelf.missing(hanstat_progress::history::shelf::Edition {
        id: book.clone(),
        title: "山".into(),
        finished: Some(20000),
        ..Default::default()
    });
    let awards = |command: Value| {
        let v = history::view(
            json!({"op":"lexicon","lang":"zh","tab":"Achievements","today":20011,"clock":{"at":20011*86400000i64},"command":command}),
            Some(&shelf),
        );
        v.unwrap()["rows"].to_string()
    };
    assert!(
        awards(json!({"do":"awards","to":"all","clock":{"at":20011*86400000i64}}))
            .contains("1 of 29 tiers · 10 points")
    );
    // The order you chose for the Reading Path travels as a whole, the newest one wins.
    {
        use hanstat_reading_core::lang::Lang;
        let ids = ["a", "b", "c"].map(|c| c.repeat(64));
        let langs = ids
            .iter()
            .map(|i| (i.clone(), "zh".to_owned()))
            .collect::<BTreeMap<_, _>>();
        let mut p = hanstat::plan::Settings::load().0;
        p.set_reinforced(
            Lang::Zh,
            vec![ids[2].clone(), ids[0].clone(), ids[1].clone()],
            30,
            90,
        );
        p.save().unwrap();
        let mine = super::export_desktop_reading_plan(&langs);
        assert_eq!(mine.reinforce["zh"].days, 30);
        assert_eq!(
            mine.order("zh", |i| langs.get(i).cloned()).unwrap().0[0],
            ids[2]
        );
        for (step, first) in [(-1, 2), (1, 1)] {
            let mut other = lan::ReadingPlanSync::default();
            let mark = lan::ReinforceMark {
                days: 60,
                floor: 85,
                at: mine.reinforce["zh"].at.saturating_add_signed(step),
            };
            let order = [ids[1].clone(), ids[0].clone(), ids[2].clone()];
            other.set_order("zh", &order, mark, |i| langs.get(i).cloned());
            super::merge_desktop_reading_plan(&other, &langs).unwrap();
            let p = hanstat::plan::Settings::load().0;
            assert_eq!(p.manual_order(Lang::Zh).unwrap()[0], ids[first]);
            assert_eq!(
                p.reinforced(Lang::Zh).unwrap().days,
                if first == 1 { 60 } else { 30 }
            );
        }
    }
    let ident = DesktopIdentity::load_or_create_in(&root).unwrap();
    let shelf = super::collect_shelf(super::shelf_rows(&YeduStore::load()));
    let mut revisions = Revisions::load();
    let mut peers = vec![];
    let mut forwards = vec![];
    let mut args = json!({"files":files,"peers":[]});
    // First negotiate an old peer (no progress fields), then retry the enabled selection twice.
    seed_review_history();
    for _ in 0..8 {
        let p = Pairing::start(
            std::net::Ipv4Addr::LOCALHOST,
            &ident,
            0,
            hanstat::noop_repaint(),
        )
        .unwrap();
        let port = p.port;
        let endpoint = format!("tcp:{port}");
        adb(&["reverse", "--no-rebind", &endpoint, &endpoint]);
        forwards.push(Forward(port.to_string()));
        let token = p
            .code
            .split("token=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap();
        args["peers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"port":port,"pin":ident.fingerprint,"token":token}));
        peers.push(p);
    }
    let payload = B64.encode(args.to_string());
    let instrument = std::thread::spawn(move || {
        adb(&[
            "shell",
            "am",
            "instrument",
            "-w",
            "-r",
            "-e",
            "class",
            "io.github.caocaochan.hanstat.ProgressIntegrationTest#pairedClients",
            "-e",
            "fixture",
            &payload,
            "io.github.caocaochan.hanstat.scratch.test/androidx.test.runner.AndroidJUnitRunner",
        ])
    });
    for (i, p) in peers.into_iter().enumerate() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        loop {
            let event = match p.events.recv_timeout(std::time::Duration::from_millis(250)) {
                Ok(event) => event,
                Err(_) if !instrument.is_finished() && std::time::Instant::now() < deadline => {
                    continue;
                }
                _ => panic!(
                    "Pixel did not finish round {i}: {}",
                    instrument.join().unwrap()
                ),
            };
            match event {
                PairingEvent::Connected { input, .. } => {
                    input
                        .send(Ok(hanstat::android_lan_core::transport::SessionInput {
                            offers: vec![],
                            settings: PortableSettings::default(),
                            sessions: reading_stats::export_sync_sessions(),
                            tombstones: Default::default(),
                            shelf: Default::default(),
                            books_dir: root.join("books"),
                            audio_dir: root.join("audio"),
                            assets: vec![],
                            assets_dir: root.join("files"),
                            notes: vec![],
                        }))
                        .unwrap();
                }
                PairingEvent::Paired(_)
                | PairingEvent::Progress(_)
                | PairingEvent::Partial { .. } => (),
                PairingEvent::Review { proposal, .. } => {
                    assert_eq!(proposal.progress, [0, 12, 12, 1, 1, 1, 1, 8][i]);
                    let prefs = PeerSyncPrefs {
                        progress: if i == 7 {
                            8
                        } else if i >= 3 {
                            1
                        } else {
                            4
                        },
                        ..Default::default()
                    };
                    let (plan, ..) = build_transfer_plan(
                        &shelf,
                        &mut revisions,
                        &proposal,
                        prefs,
                        false,
                        "fixture",
                    );
                    assert_eq!(plan.progress, [0, 4, 4, 1, 1, 1, 1, 8][i]);
                    if i == 0 {
                        assert!(
                            serde_json::to_value(&plan)
                                .unwrap()
                                .get("progress")
                                .is_none()
                        );
                    }
                    p.review.send(plan).unwrap();
                }
                PairingEvent::Applying(applied) => {
                    assert!(applied.errors.is_empty());
                    assert!(applied.phone.errors.is_empty());
                    p.applied.send(Receipt::default()).unwrap();
                }
                PairingEvent::Done => break,
                PairingEvent::Expired => panic!("the code ran out"),
                PairingEvent::Error(e) => panic!("{e}: {}", instrument.join().unwrap()),
            }
        }
        check(&db, if i == 0 { 1 } else { 2 });
        if i == 3 {
            history::request(goal_input(1, 5050)).unwrap();
            history::request(goal_input(2, 5350)).unwrap();
        }
        if i == 4 {
            let state = history::request(goal_input(3, 5300)).unwrap();
            assert_eq!(state["selected"], reading_id);
            let rows = state["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 4);
            let completed = rows.iter().find(|r| r["status"] == "Completed").unwrap();
            assert_eq!(completed["evaluation"]["timing"], "early");
            assert_eq!(rows.iter().filter(|r| r["status"] == "Missed").count(), 1);
        }
        if i == 4 {
            let mut cmd = goal_input(3, 5300);
            cmd["action"] = json!("annual");
            history::request(cmd.clone()).unwrap();
            cmd["action"] = json!("create");
            for (metric, target, options) in [
                ("ActiveDays", 5, json!({"cycle":"Week"})),
                (
                    "Vocabulary",
                    6500,
                    json!({"steps":"5400@2024-10-18, 6000@2024-10-24"}),
                ),
                (
                    "Reading",
                    420,
                    json!({"cycle":"Week","carry":"60","rest":"2024-10-13"}),
                ),
            ] {
                cmd["draft"] = json!({"metric":metric,"scope":"language","books":[],"target":target,
                    "start":"2024-10-07","deadline":"2024-11-07","options":options});
                let created = history::request(cmd.clone()).unwrap()["created"].clone();
                if metric == "Reading" {
                    let mut pause = goal_input(8, 5500);
                    pause["action"] = json!("pause");
                    pause["id"] = created;
                    history::request(pause).unwrap();
                }
            }
        }
        if i == 6 {
            let v = awards(Value::Null);
            assert!(v.contains("1 of 29 tiers · 10 points"), "{v}");
            let v = history::request(goal_input(12, 5500)).unwrap();
            let rows = v["rows"].as_array().unwrap();
            let weekly = rows
                .iter()
                .find(|r| r["definition"]["target"] == 420)
                .unwrap();
            assert_eq!(weekly["status"], "Active");
            assert_eq!(weekly["labels"]["target"], "480 minutes");
            let chain = rows
                .iter()
                .find(|r| r["definition"]["target"] == 6500)
                .unwrap();
            assert_eq!(chain["revisions"], 2);
            assert_eq!(chain["definition"]["plan"]["steps"][0][1], 5400);
            assert_eq!(chain["definition"]["plan"]["steps"][1][1], 5900);
        }
        eprintln!("Pixel round {}/8 passed", i + 1);
    }
    let output = instrument.join().unwrap();
    assert!(output.contains("OK (1 test)"), "{output}");
    let encoded = output
        .lines()
        .find_map(|s| s.strip_prefix("INSTRUMENTATION_STATUS: progressPages="))
        .unwrap_or_else(|| panic!("Missing mock cloud response: {output}"));
    let reply: Files = serde_json::from_slice(&B64.decode(encoded.trim()).unwrap()).unwrap();
    assert_eq!(reply.len(), 1);
    files.extend(reply);
    for _ in 0..2 {
        cloud(&mut files, &cloud_db);
        check(&cloud_db, 2);
    }
    std::fs::write(root.join("passed"), []).unwrap();
}

#[test]
#[ignore = "Requires a phone with the scratch app and LanPhoneTest installed"]
fn lan_phone_sync() {
    with_scratch_profile("lan_phone_peer", |_| ());
}

/// `HANSTAT_TEST_DICTS`: a folder with installed dictionaries, which is copied.
#[test]
#[ignore = "Like lan_phone_sync, with gigabytes of real dictionaries"]
fn lan_phone_real_dictionaries() {
    let from = std::path::PathBuf::from(std::env::var_os("HANSTAT_TEST_DICTS").unwrap());
    with_scratch_profile("lan_phone_real_dictionaries_peer", |root| {
        let to = root.join("dictionaries");
        for dir in std::fs::read_dir(&from).unwrap().flatten() {
            if !dir.path().join("meta.json").is_file() {
                continue;
            }
            let new = to.join(dir.file_name());
            std::fs::create_dir_all(&new).unwrap();
            for file in std::fs::read_dir(dir.path()).unwrap().flatten() {
                assert!(file.path().is_file(), "{:?}", file.path());
                std::fs::copy(file.path(), new.join(file.file_name())).unwrap();
            }
        }
        std::fs::copy(from.join("dictionaries.json"), to.join("dictionaries.json")).unwrap();
    });
}

#[test]
#[ignore = "Child process of lan_phone_real_dictionaries only"]
fn lan_phone_real_dictionaries_peer() {
    use std::time::{Duration, Instant};
    let root = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(hanstat::models::app_dir(), root);
    let (mut n, mut bytes) = (0, 0);
    for dir in std::fs::read_dir(root.join("dictionaries"))
        .unwrap()
        .flatten()
    {
        if dir.path().is_dir() {
            n += 1;
            let files = std::fs::read_dir(dir.path()).unwrap().flatten();
            bytes += files.map(|f| f.metadata().unwrap().len()).sum::<u64>();
        }
    }
    eprintln!("{n} dictionaries, {bytes} bytes");
    let mut store = YeduStore::load();
    let (mut srv, mut forwards, code) = phone_server();
    let port = srv.persistent_port();
    let mut args = code.to_vec();
    args.extend([
        ("dictionaries", n.to_string()),
        ("bytes", bytes.to_string()),
    ]);
    let instrument =
        std::thread::spawn(move || run_on_phone("LanPhoneTest#realDictionaries", &args));
    let started = Instant::now();
    let (mut slowest, mut said, mut syncs, mut gone) = (Duration::ZERO, Instant::now(), 0, false);
    let mut away: Option<Instant> = None;
    let mut busy = false;
    while !instrument.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(1_500));
        let at = Instant::now();
        srv.poll(&mut store, || super::LanReaderState {
            layout: super::ReaderLayoutMode::SinglePage,
            theme_id: "light".into(),
            font_size: 20.0,
            line_height: 1.6,
            prefs: Default::default(),
        });
        slowest = slowest.max(at.elapsed());
        let part = srv.activities().next().and_then(|a| a.live.part());
        if srv.activities().next().is_some() != busy {
            busy = !busy;
            syncs += usize::from(busy);
        }
        if said.elapsed() > Duration::from_secs(5) {
            said = Instant::now();
            eprintln!(
                "{:>4} s  {}",
                started.elapsed().as_secs(),
                srv.status_text()
            );
        }
        // In the second sync this computer goes away once, for some seconds.
        if !gone && syncs == 2 && part.is_some_and(|p| p > 0.3) {
            eprintln!("{:>4} s  gone", started.elapsed().as_secs());
            gone = true;
            srv.persistent = None;
            away = Some(Instant::now());
        }
        if away.is_some_and(|t| t.elapsed() > Duration::from_secs(12)) {
            away = None;
            srv.ensure_persistent();
            let now = srv.persistent_port();
            if now != port {
                forwards.pop();
                let (from, to) = (format!("tcp:{port}"), format!("tcp:{now}"));
                adb(&["reverse", &from, &to]);
                forwards.push(Forward(port.to_string()));
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let output = instrument.join().unwrap();
    assert!(output.contains("OK (1 test)"), "{output}");
    assert!(gone);
    eprintln!("longest step on the window's thread: {slowest:?}");
    std::fs::write(root.join("passed"), []).unwrap();
}

#[test]
fn pairing_code_runs_out_during_a_sync() {
    with_scratch_profile("pairing_code_runs_out_peer", |_| ());
}

#[test]
#[ignore = "Child process of pairing_code_runs_out_during_a_sync only"]
fn pairing_code_runs_out_peer() {
    let root = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(hanstat::models::app_dir(), root);
    let mut store = YeduStore::load();
    let mut srv = super::LanSyncServer::start_background().unwrap();
    let peer = "phone-one";
    srv.peers
        .lock()
        .unwrap()
        .register(
            peer.into(),
            "Phone".into(),
            "a".repeat(64),
            String::new(),
            Default::default(),
            (0, String::new()),
        )
        .unwrap();
    crate::sync_status::good(peer, "Synced".into(), Vec::new(), false);
    // The code ends in one way or another while that phone syncs.
    let mut end = |event| {
        let mut pairing = Pairing::start(
            std::net::Ipv4Addr::LOCALHOST,
            &srv.identity,
            0,
            hanstat::noop_repaint(),
        )
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        pairing.events = rx;
        tx.send(event).unwrap();
        srv.pairing = Some(pairing);
        srv.activity = Some(super::SyncActivity::new(peer, "Phone"));
        let out = srv.poll(&mut store, || unreachable!());
        assert!(srv.pairing.is_none());
        assert!(srv.activity_of(peer).is_some(), "the sync goes on");
        assert!(crate::sync_status::last(peer).unwrap().ok);
        out.toast
    };
    assert_eq!(end(PairingEvent::Expired), None);
    assert!(end(PairingEvent::Error("Wrong code".into())).is_some());
    std::fs::write(root.join("passed"), []).unwrap();
}

/// A book gets another file here while the phone has it, too, and on the phone
/// its first file again.
#[test]
#[ignore = "Requires a phone with the scratch app and LanPhoneTest installed"]
fn lan_phone_replaced() {
    with_scratch_profile("lan_phone_replaced_peer", |_| ());
}

#[test]
#[ignore = "Child process of lan_phone_replaced only"]
fn lan_phone_replaced_peer() {
    use crate::replace::{Kept, Moved, compare};
    use hanstat::android_lan_core::{saved, tombstones::LocalSyncTombstones};
    use std::time::{Duration, Instant};
    let root = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(hanstat::models::app_dir(), root);
    let run = format!("run{}", hanstat::android_lan_core::transport::now_ms());
    let title = format!("{run} 旅途");
    let books = root.join("books");
    // Not in the profile, where a file counts as the app's own copy.
    let outside = tempfile::tempdir().unwrap();
    let add = |bad: bool| {
        let txt = outside.path().join(format!("{title}.txt"));
        // Not the text of an earlier run, which the phone has marks for.
        let text = crate::replace_tests::novel(bad) + &run;
        std::fs::write(&txt, text).unwrap();
        hanstat::books::import(&books, &txt, None).unwrap()
    };
    let entry = |id: &str, path: &std::path::Path| hanstat::history::Entry {
        id: id.to_owned(),
        title: title.clone(),
        path: path.to_owned(),
        stats: hanstat::history::Stats::uncounted(hanstat_reading_core::lang::Lang::Zh, "TXT"),
        analysed: 0,
        sections: None,
        inputs: String::new(),
    };
    let was = add(true);
    let (mut shelf, _) = hanstat::history::History::load();
    shelf.record_uncounted(entry(&was.id, &was.path)).unwrap();
    hanstat::saver::flush();
    let mut store = YeduStore::load();
    assert!(store.history.find(&was.id).is_some());
    let mut prefs = crate::reader_state::ReaderPrefs::load();
    let mut presets = crate::presets::ReaderPresetsStore::default();
    let (mut plan, _) = hanstat::plan::Settings::load();
    let mut follow = |store: &mut YeduStore, old: &str, new: &str| {
        let file = |id: &str| store.history.find(id).map(|e| e.path.clone());
        let (Some(a), Some(b)) = (file(old), file(new)) else {
            return false;
        };
        let same = compare((&a, Default::default()), (&b, Default::default())).unwrap();
        let mut kept = Kept {
            store,
            prefs: &mut prefs,
            behind_preset: None,
            presets: &mut presets,
            plan: &mut plan,
        };
        kept.move_book(old, new, Moved::Text(&same));
        hanstat::saver::flush();
        true
    };
    let (mut srv, _forwards, code) = phone_server();
    let mut args = code.to_vec();
    args.extend([("run", run.clone()), ("old", was.id.clone())]);
    let phone = std::thread::spawn(move || run_on_phone("LanPhoneTest#followsReplacements", &args));
    let started = Instant::now();
    let (mut new, mut paired) = (None::<String>, None::<Instant>);
    let mut back = false;
    let mut said = String::new();
    while !phone.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(150), "{said}");
        let out = srv.poll(&mut store, || super::LanReaderState {
            layout: super::ReaderLayoutMode::SinglePage,
            theme_id: "light".into(),
            font_size: 20.0,
            line_height: 1.6,
            prefs: Default::default(),
        });
        for path in out.import_paths {
            let id = hanstat::books::import(&books, &path, None).unwrap().id;
            store.record_analysed(entry(&id, &path)).unwrap();
        }
        let text = srv.status_text();
        if text != said {
            eprintln!("{:>6} ms  {text}", started.elapsed().as_millis());
            said = text;
        }
        if paired.is_none() && srv.pairing.is_none() && !srv.paired_peers().is_empty() {
            paired = Some(Instant::now());
        }
        let quiet = srv.activities().next().is_none();
        // The phone has the first file by now.
        if new.is_none() && quiet && paired.is_some_and(|t| t.elapsed().as_secs() >= 4) {
            let is = add(false);
            store.record_analysed(entry(&is.id, &is.path)).unwrap();
            let ids: Vec<_> = store.history.all().map(|e| e.id.clone()).collect();
            assert!(follow(&mut store, &was.id, &is.id), "{} {ids:?}", was.id);
            eprintln!("{:>6} ms  replaced here", started.elapsed().as_millis());
            new = Some(is.id);
        }
        // As the app does after a sync.
        if let Some(new) = new.as_deref().filter(|_| !back && quiet) {
            let marks = LocalSyncTombstones::load();
            if marks.replaced_by(new) == Some(was.id.as_str()) {
                back = follow(&mut store, new, &was.id);
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let output = phone.join().unwrap();
    assert!(output.contains("OK (1 test)"), "{output}");
    assert!(back, "replaced on the phone");
    assert!(store.history.find(&was.id).is_some());
    assert!(store.history.find(new.as_deref().unwrap()).is_none());
    // The phone made this note before it heard of the second file.
    let note = saved::load_book(&was.id);
    let note = note.iter().find(|n| n.note == run).expect("its note");
    let book = hanstat_reading_core::epub::Epub::open(
        &store.history.find(&was.id).unwrap().path,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let chapter = &book.spine[note.spine as usize];
    let text = hanstat_reading_core::tree::build(&book, chapter, &mut Default::default()).chars;
    let there: String = text[note.start as usize..note.end as usize]
        .iter()
        .collect();
    assert_eq!(Some(there), note.passage);
    std::fs::write(root.join("passed"), []).unwrap();
}

fn with_scratch_profile(test: &str, prepare: impl FnOnce(&std::path::Path)) {
    let scratch = tempfile::tempdir().unwrap();
    prepare(scratch.path());
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            &format!("sync_backend::progress_sync_tests::{test}"),
            "--nocapture",
        ])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", scratch.path())
        .env("LOCALAPPDATA", scratch.path())
        .env("APPDATA", scratch.path())
        .env("HANSTAT_PAIR_TEST", scratch.path())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(scratch.path().join("passed").exists());
}

/// A server that a phone can pair with over USB, and what the phone has to know.
pub(super) fn phone_server() -> (
    super::LanSyncServer,
    Vec<Forward>,
    [(&'static str, String); 3],
) {
    let mut srv = super::LanSyncServer::start_background().unwrap();
    srv.persistent = Some(
        super::PersistentServer::start(
            srv.identity.clone(),
            std::sync::Arc::clone(&srv.peers),
            hanstat::noop_repaint(),
        )
        .unwrap(),
    );
    let pairing = Pairing::start(
        std::net::Ipv4Addr::LOCALHOST,
        &srv.identity,
        srv.persistent_port(),
        hanstat::noop_repaint(),
    )
    .unwrap();
    let forwards = vec![forward(pairing.port), forward(srv.persistent_port())];
    let token = pairing.code.split("token=").nth(1).unwrap();
    let token = token.split('&').next().unwrap().to_owned();
    let code = [
        ("port", pairing.port.to_string()),
        ("pin", srv.identity.fingerprint.clone()),
        ("token", token),
    ];
    srv.pairing = Some(pairing);
    (srv, forwards, code)
}

/// The phone reaches a port of this computer over USB.
pub(super) fn forward(port: u16) -> Forward {
    let endpoint = format!("tcp:{port}");
    adb(&["reverse", "--no-rebind", &endpoint, &endpoint]);
    Forward(port.to_string())
}

/// Run a test class of the scratch app on the phone.
pub(super) fn run_on_phone(class: &str, args: &[(&str, String)]) -> String {
    let class = format!("io.github.caocaochan.hanstat.{class}");
    let mut all = vec!["shell", "am", "instrument", "-w", "-e", "class", &class];
    for (name, value) in args {
        all.extend(["-e", name, value]);
    }
    all.push("io.github.caocaochan.hanstat.scratch.test/androidx.test.runner.AndroidJUnitRunner");
    adb(&all)
}

/// A card with answers in 40 months. Returns how many answers.
fn seed_review_cards(root: &std::path::Path) -> usize {
    use hanstat_review::store::{Card, Note, Review};
    use hanstat_review::{Store, day::Today, memory::Models, rules::Decks, schedule};
    let zh = Some(hanstat_reading_core::lang::Lang::Zh);
    let mut store = Store::open(&hanstat_review::desk::Places::within(root).cards).unwrap();
    let id = store
        .quietly(|act| {
            let deck = act.add_deck("Deck", None, zh)?;
            let kind = hanstat_review::own::Own::Word.ready(act)?;
            let mut fields = vec![String::new(); 8];
            fields[0] = "灯塔".into();
            let note = Note::new(kind.id, zh, fields);
            act.put_note(note.clone())?;
            let card = Card::new(note.id, 0, deck.id);
            act.put_card(&card)?;
            Ok(card.id)
        })
        .unwrap();
    for month in 0..40 {
        store
            .act("Answer", |act| {
                let decks = Decks::read(act)?;
                let models = Models::read(act)?;
                let card = Card::read(act, id)?.unwrap();
                let at = 1_600_000_000_000 + month * 31 * 86_400_000;
                let today = Today::new(at, decks.rules.day_starts, |_| 0);
                let choices = schedule::choices(&decks, models.of(zh), &card, &today)?;
                let (after, review) = schedule::answer(&card, &choices, 3, 1500, &today)?;
                act.answer(&after, &review)?;
                Ok(())
            })
            .unwrap();
    }
    Review::of_card(&store, id).unwrap().len()
}

/// The server of this computer with a profile of its own, and the phone app at the other end:
/// pairing with two books and a large dictionary, then ordinary syncs.
#[test]
#[ignore = "Child process of lan_phone_sync only"]
fn lan_phone_peer() {
    use std::time::{Duration, Instant};
    const BYTES: usize = 60_000_000;
    let root = std::path::PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(std::env::var("HANSTAT_NO_SYNC").unwrap(), "1");
    assert_eq!(hanstat::models::app_dir(), root);
    let run = format!("run{}", hanstat::android_lan_core::transport::now_ms());
    let (mut shelf, _) = hanstat::history::History::load();
    let covers = hanstat::covers::store();
    let mut ids = Vec::new();
    for n in 0..2 {
        let title = format!("{run} {n}");
        let txt = root.join(format!("{title}.txt"));
        std::fs::write(&txt, format!("第一章\n灯塔旧事，{title}。\n").repeat(2000)).unwrap();
        let kept = hanstat::books::import(&root.join("books"), &txt, None).unwrap();
        ids.push(kept.id.clone());
        shelf
            .record_uncounted(hanstat::history::Entry {
                id: kept.id,
                title,
                path: kept.path,
                stats: hanstat::history::Stats::uncounted(
                    hanstat_reading_core::lang::Lang::Zh,
                    "TXT",
                ),
                analysed: 0,
                sections: None,
                inputs: String::new(),
            })
            .unwrap();
    }
    // The first has a green cover here; the phone gives the second a blue one.
    let green = hanstat_comics::covers::RgbaImage::from_pixel(400, 600, [0, 255, 0, 255].into());
    let mark = hanstat_reading_core::cover::CoverMark {
        at: hanstat::android_lan_core::transport::now_ms(),
        picture: Some(covers.pictures().keep(&green).unwrap()),
        ..Default::default()
    };
    covers.choose(&ids[0], mark).unwrap();
    let dictionary = |id: &str, title: String, bytes: usize| {
        super::dropbox_tests::add_dictionary(&root, id, &title, bytes);
    };
    dictionary("d1", format!("{run} big"), BYTES);
    let cards = seed_review_cards(&root);
    // The word history of somebody who has read for a while.
    const HISTORY: usize = 20_000;
    let words: Vec<_> = (0..HISTORY).map(|n| format!("{run}词{n}")).collect();
    hanstat::progress_history::request(serde_json::json!({
        "op":"scan","source":"test-list","lang":"zh","fold":false,
        "clock":{"at":hanstat::android_lan_core::transport::now_ms()},
        "groups":[{"status":"Listed","words":words}],
    }))
    .unwrap();

    let mut store = YeduStore::load();
    store.settings.review = true;
    let (mut srv, _forwards, code) = phone_server();
    let mut args = code.to_vec();
    args.extend([
        ("run", run.clone()),
        ("bytes", BYTES.to_string()),
        ("reviews", cards.to_string()),
        ("history", HISTORY.to_string()),
    ]);
    // Entries of history in the first sync, and in the longest one after it.
    let mut entries = [0; 2];
    let instrument = std::thread::spawn(move || run_on_phone("LanPhoneTest#pairsAndSyncs", &args));
    let started = Instant::now();
    let (mut said, mut known, mut slowest) = (String::new(), None, Duration::ZERO);
    while !instrument.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(300), "{said}");
        let at = Instant::now();
        srv.poll(&mut store, || super::LanReaderState {
            layout: super::ReaderLayoutMode::SinglePage,
            theme_id: "light".into(),
            font_size: 20.0,
            line_height: 1.6,
            prefs: Default::default(),
        });
        slowest = slowest.max(at.elapsed());
        let text = srv.status_text();
        if text != said {
            eprintln!("{:>6} ms  {text}", started.elapsed().as_millis());
            let count = text
                .split_once("history: ")
                .and_then(|(_, t)| t.split(' ').next());
            if let Some(n) = count.and_then(|n| n.replace(',', "").parse::<u64>().ok()) {
                let longest = &mut entries[usize::from(known.is_some())];
                *longest = n.max(*longest);
            }
            said = text;
        }
        match (&known, srv.paired_peers().into_iter().next()) {
            (None, Some(peer)) if srv.pairing.is_none() => {
                assert!(peer.wire == 2 && peer.prefs.dict_bundles);
                known = Some(peer.prefs.custom_fonts);
                dictionary("d2", format!("{run} later"), 9_000_000);
            }
            (Some(_), Some(peer)) if known != Some(peer.prefs.custom_fonts) => {
                known = Some(peer.prefs.custom_fonts);
                std::fs::write(root.join("shared"), []).unwrap();
            }
            _ => (),
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let output = instrument.join().unwrap();
    assert!(output.contains("OK (1 test)"), "{output}");
    assert!(root.join("shared").exists(), "the choice made on the phone");
    let blue = covers.mark(&ids[1]).expect("the cover chosen on the phone");
    let blue = covers.pictures().render(&blue).expect("its picture");
    let middle = blue.get_pixel(blue.width() / 2, blue.height() / 2).0;
    assert!(middle[2] > 200 && middle[1] < 60, "{middle:?}");
    assert_eq!(store.author(&ids[1]), "Phone");
    assert_eq!(
        store.history.find(&ids[1]).unwrap().title,
        format!("{run} renamed")
    );
    eprintln!("entries of history: {entries:?}");
    assert!(
        entries[0] >= HISTORY as u64 && entries[1] < 1000,
        "{entries:?}"
    );
    assert!(srv.paired_peers().is_empty(), "unpaired on the phone");
    eprintln!("longest step on the window's thread: {slowest:?}");
    std::fs::write(root.join("passed"), []).unwrap();
}

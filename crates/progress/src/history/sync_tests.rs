//! Several devices, pages that arrive late, twice, in any order or not at all.
use super::*;
use hanstat_stats::stats::format_ymd;
const DAY: i32 = 20_100;
const WORDS: [&str; 6] = ["明", "灯塔", "远航", "书", "海", "故事"];
const SENTENCE: &str = "灯塔远航的故事没有人知道";
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}
#[derive(Default)]
struct Cloud(Vec<(usize, u64, Value)>);
struct Device {
    db: Store,
    sent: [i64; 9],
    /// The clock of this device runs so many days ahead.
    ahead: i32,
}
impl Device {
    fn at(&self, i: i64) -> i64 {
        i64::from(DAY + self.ahead) * 86_400_000 + i
    }
    fn upload(&mut self, me: usize, cloud: &mut Cloud) -> Result<()> {
        for category in [1u64, 2, 4, 8] {
            loop {
                let cursor = self.sent[category as usize];
                let p = self
                    .db
                    .apply(json!({"op":"page","category":category,"cursor":cursor}))?;
                if p["done"] == true {
                    break;
                }
                self.sent[category as usize] = p["cursor"].as_i64().unwrap();
                let data = p["data"].as_str().unwrap();
                assert!(
                    !data.contains(SENTENCE) && !data.contains("没有人知道"),
                    "a sentence left the device"
                );
                let page: Value = serde_json::from_str(data)?;
                for r in page["records"].as_array().unwrap() {
                    let r: Value = serde_json::from_str(r.as_str().unwrap())?;
                    assert_eq!(r["category"], category, "an unselected source was sent")
                }
                cloud.0.push((me, category, p))
            }
        }
        Ok(())
    }
    fn download(&mut self, page: &(usize, u64, Value)) -> Result<()> {
        self.db
            .apply(json!({"op":"receive","category":page.1,"chunk":page.2}))?;
        Ok(())
    }
    /// Everything the pages are drawn from, and the pages of a few tabs.
    fn state(&mut self) -> Result<Vec<String>> {
        let mut out = vec![];
        for q in [
            "SELECT payload FROM events ORDER BY origin,id",
            "SELECT category||lang||scope||origin||through FROM erasures ORDER BY 1",
            "SELECT lang||day||kind||':'||n FROM daily WHERE n!=0 ORDER BY 1",
            "SELECT lang||word||kind||':'||n FROM words WHERE n!=0 ORDER BY 1",
        ] {
            let mut s = self.db.0.prepare(q)?;
            out.push(
                s.query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
                    .join("\n"),
            )
        }
        let shelf = shelf::Shelf::default();
        for tab in [
            "Vocabulary",
            "Cohorts",
            "Lookups",
            "Difficult words",
            "Learned",
            "Rereads",
            "Mining",
            "Records",
            "Calendar",
            "Timeline",
        ] {
            let v = self.db.view(json!({"op":"lexicon","lang":"zh","today":DAY+9,"tab":tab,"clock":{"at":i64::from(DAY+9)*86_400_000}}), Some(&shelf))?;
            out.push(v["rows"].to_string())
        }
        let goals = self.db.apply(json!({"op":"goals","lang":"zh","today":DAY+9,"known":40,"clock":{"at":i64::from(DAY+9)*86_400_000+1}}))?;
        let goals = goals["rows"].as_array().unwrap().iter().map(|g| {
            json!([
                g["id"],
                g["definition"],
                g["status"],
                g["evaluation"]["outcome"]
            ])
        });
        out.push(json!(goals.collect::<Vec<_>>()).to_string());
        Ok(out)
    }
}
fn rekey() -> Value {
    json!({"op":"alias","old":"a".repeat(64),"book":"b".repeat(64)})
}
fn act(d: &mut Device, dice: &mut Dice, step: i64, goals: &mut Vec<Value>) -> Result<()> {
    let clock = json!({"at":d.at(step * 1000)});
    let today = DAY + d.ahead;
    let book = dice.pick(&["a", "b"]).repeat(64);
    let event = |kind: &str, word: &str| json!({"op":"event","lang":"zh","kind":kind,"word":word,"book":book,"session":format!("s{}",step%3),"clock":clock});
    let goal = |action: &str| {
        json!({"op":"goals","lang":"zh","today":today,"known":10,"clock":clock,"action":action,
        "draft":{"metric":"Vocabulary","target":100+step,"start":format_ymd(today),"deadline":format_ymd(today+30),"scope":"language","books":[]}})
    };
    let word = *dice.pick(&WORDS);
    match dice.roll(13) {
        // This device imported the book again, the others follow later.
        11 => d.db.apply(rekey()).map(drop),
        0..=3 => d.db.apply(event("lookup", word)).map(drop),
        4 => d.db.apply(event("save", word)).map(drop),
        5 => {
            let words = WORDS
                .iter()
                .filter(|_| dice.roll(2) == 0)
                .collect::<Vec<_>>();
            d.db.apply(json!({"op":"scan","source":"manual","lang":"zh","clock":clock,"groups":[{"status":"Listed","words":words}]})).map(drop)
        }
        6 => {
            let rows = d.db.apply(goal("create"))?["rows"].clone();
            goals.extend(rows.as_array().unwrap().iter().map(|g| g["id"].clone()));
            Ok(())
        }
        7 if !goals.is_empty() => {
            // The device may not have heard of that goal yet.
            let mut v = goal(dice.pick(&["edit", "pin", "pause", "archive"]));
            v["id"] = dice.pick(goals).clone();
            let _ = d.db.apply(v);
            Ok(())
        }
        8 => {
            d.db.apply(json!({"op":"erase","lang":"zh","word":word}))
                .map(drop)
        }
        9 if dice.roll(4) == 0 => {
            let token = d.db.apply(json!({"op":"preview","lang":"zh"}))?["token"].clone();
            d.db.apply(json!({"op":"erase","lang":"zh","confirm":token}))
                .map(drop)
        }
        10 => {
            // Two devices import one collection.
            let p = d.db.apply(json!({"op":"reviews","action":"stage","lang":"zh","file":include_str!("reviews-fixture.json")}))?;
            d.db.apply(json!({"op":"reviews","action":"commit","lang":"zh","token":p["token"],"clock":clock})).map(drop)
        }
        _ => {
            let v = json!({"op":"event","kind":"span","lang":"zh","book":book,"session":format!("s{}",step%3),"clock":clock,
                "extra":{"units":12,"duration":9000,"chapter":0,"paragraph":step,"start":0,"reason":"read"}});
            d.db.span(v, SENTENCE, |_| {
                Some(vec![
                    ("灯塔".into(), 0),
                    ("远航".into(), 6),
                    ("故事".into(), 15),
                ])
            })
        }
    }
}
#[test]
fn progress_devices_agree_however_pages_arrive() -> Result<()> {
    let mut met = [0; 7];
    for seed in 0..40 {
        let mut dice = Dice(seed * 7919 + 1);
        let mut cloud = Cloud::default();
        let mut goals = vec![];
        let mut devices = (0..3)
            .map(|i| Device {
                db: Store::open(Path::new(":memory:")).unwrap(),
                sent: [0; 9],
                ahead: if i == 2 { 3 } else { 0 },
            })
            .collect::<Vec<_>>();
        for d in &mut devices {
            d.db.apply(json!({"op":"settings","detail":true}))?;
        }
        for step in 0..60 {
            let i = dice.roll(3);
            act(&mut devices[i], &mut dice, step, &mut goals)
                .map_err(|e| format!("seed {seed}, step {step}: {e}"))?;
            if dice.roll(3) == 0 {
                devices[i].upload(i, &mut cloud)?
            }
            // A few pages arrive, in any order, some of them again.
            for _ in 0..dice.roll(4).min(cloud.0.len()) {
                let (page, to) = (dice.pick(&cloud.0).clone(), dice.roll(3));
                // Lookups are switched off on the second device for now.
                if page.0 != to && !(to == 1 && page.1 == 4) {
                    devices[to]
                        .download(&page)
                        .map_err(|e| format!("seed {seed}, step {step}: {e}"))?
                }
            }
        }
        for d in &mut devices {
            d.db.apply(rekey())?;
        }
        // Everything is on again, and every page arrives, the newest first.
        loop {
            let before = cloud.0.len();
            for (i, device) in devices.iter_mut().enumerate() {
                device.upload(i, &mut cloud)?;
                for page in cloud.0.iter().rev().filter(|p| p.0 != i) {
                    device
                        .download(page)
                        .map_err(|e| format!("seed {seed}, end: {e}"))?
                }
            }
            assert!(
                cloud.0.len() < 3000,
                "seed {seed}: the devices never stop sending"
            );
            if cloud.0.len() == before {
                break;
            }
        }
        let first = devices[0].state()?;
        for (n, kind) in met.iter_mut().zip([
            "lookup",
            "save",
            "change",
            "goal",
            "encounter",
            "commit",
            "deletion",
        ]) {
            let q = if kind == "deletion" {
                "SELECT count(*) FROM erasures WHERE ?=?1"
            } else {
                "SELECT count(*) FROM events WHERE kind=? OR category=8 AND ?1='commit'"
            };
            *n += devices[0]
                .db
                .0
                .query_row(q, [kind], |r| r.get::<_, i64>(0))?
        }
        for d in &mut devices[1..] {
            for (i, (a, b)) in first.iter().zip(d.state()?).enumerate() {
                assert_eq!(*a, b, "seed {seed}, part {i}")
            }
        }
        // Working everything out again changes nothing.
        while devices[1].db.apply(json!({"op":"rebuild"}))?["more"] == true {}
        for (i, (a, b)) in first.iter().zip(devices[1].state()?).enumerate() {
            assert_eq!(*a, b, "seed {seed}, part {i} after a rebuild")
        }
    }
    assert!(met.iter().all(|n| *n > 40), "{met:?}");
    Ok(())
}

/// One sync over the network as `transport::exchange_progress` does it, in one
/// direction. Returns how many pages were sent.
fn sync_once(from: &mut Store, to: &mut Store) -> Result<usize> {
    let held = to.apply(json!({"op":"held"}))?;
    let start = from.apply(json!({"op":"resume","held":&held}))?;
    let (mut pages, mut entries) = (0, 0);
    for category in [1u8, 2, 4, 8] {
        let mut cursor = start["cursor"][category.to_string()].clone();
        loop {
            let p = from.apply(json!({"op":"page","category":category,"cursor":cursor,"skip_origin":held["device"]}))?;
            if p["done"] == true {
                break;
            }
            cursor = p["cursor"].clone();
            entries += p["entries"].as_u64().unwrap();
            let ack = to.apply(json!({"op":"receive","category":category,"chunk":&p}))?;
            assert_eq!(ack["entries"], p["entries"]);
            pages += 1;
        }
    }
    assert_eq!(start["total"], entries, "what is shown while they are sent");
    Ok(pages)
}
fn lookups(db: &Store) -> i64 {
    db.0.query_row("SELECT count(*) FROM events WHERE kind='lookup'", [], |r| {
        r.get(0)
    })
    .unwrap()
}
fn look_up(db: &mut Store, times: i64) {
    for i in 0..times {
        let at = i64::from(DAY) * 86_400_000 + i;
        db.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":"明","clock":{"at":at}}))
            .unwrap();
    }
}

#[test]
fn a_sync_sends_only_what_is_new() -> Result<()> {
    let open = || Store::open(Path::new(":memory:"));
    let (mut a, mut b, mut c) = (open()?, open()?, open()?);
    look_up(&mut a, 600);
    look_up(&mut c, 5);
    assert_eq!(sync_once(&mut c, &mut a)?, 1);
    assert_eq!(sync_once(&mut a, &mut b)?, 3);
    assert_eq!(sync_once(&mut a, &mut b)?, 0);
    // Nothing goes back to A, neither its own nor what it had from C.
    assert_eq!(sync_once(&mut b, &mut a)?, 0);
    // What B has from others does, also between two runs from A.
    let mut other = open()?;
    look_up(&mut other, 2);
    assert_eq!(sync_once(&mut other, &mut b)?, 1);
    look_up(&mut c, 1);
    sync_once(&mut c, &mut a)?;
    sync_once(&mut a, &mut b)?;
    sync_once(&mut b, &mut a)?;
    assert_eq!((lookups(&a), lookups(&b)), (608, 608));
    assert_eq!(sync_once(&mut b, &mut a)?, 0);
    look_up(&mut a, 1);
    assert_eq!(sync_once(&mut a, &mut b)?, 1);
    assert_eq!((lookups(&a), lookups(&b)), (609, 609));

    // A page after a missing one doesn't count, so the next sync fills the gap.
    let mut d = open()?;
    let first = a.apply(json!({"op":"page","category":4,"cursor":0}))?;
    let second = a.apply(json!({"op":"page","category":4,"cursor":first["cursor"]}))?;
    d.apply(json!({"op":"receive","category":4,"chunk":second}))?;
    assert_eq!(d.apply(json!({"op":"held"}))?["at"], json!({}));
    sync_once(&mut a, &mut d)?;
    assert_eq!(lookups(&d), 609);
    assert_eq!(sync_once(&mut a, &mut d)?, 0);

    // A page of the cloud leaves out what others have sent there themselves.
    let mut e = open()?;
    let p = a.apply(json!({"op":"page","category":4,"cursor":0,"skip_origins":["c"]}))?;
    e.apply(json!({"op":"receive","category":4,"chunk":p}))?;
    assert_eq!(e.apply(json!({"op":"held"}))?["at"], json!({}));

    // More than there is belongs to another history. Then all is sent.
    let me = a.apply(json!({"op":"held"}))?["device"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = a.apply(
        json!({"op":"resume","held":{"device":"x","at":{(me):{"4":"9999999:0123456789abcdef"}}}}),
    )?;
    assert_eq!(r["cursor"]["4"], 0);
    // An older version says nothing.
    assert_eq!(a.apply(json!({"op":"resume"}))?["cursor"]["4"], 0);
    Ok(())
}

#[test]
fn a_false_change_of_the_word_lists_is_removed() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let scan = |db: &mut Store, at: i64, fold: bool, words: &[&str]| {
        let at = i64::from(DAY) * 86_400_000 + at;
        db.apply(
            json!({"op":"scan","source":"manual","lang":"zh","fold":fold,"clock":{"at":at},
            "groups":[{"status":"Listed","words":words}]}),
        )
        .map(drop)
    };
    let tidy = |db: &mut Store| -> Result<i64> {
        let mut removed = 0;
        loop {
            let r = db.apply(json!({"op":"tidy"}))?;
            removed += r["removed"].as_i64().unwrap();
            if r["more"] != true {
                return Ok(removed);
            }
        }
    };
    let many: Vec<String> = (0..3000).map(|i| format!("词{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    scan(&mut db, 0, false, &many)?;
    let state = |db: &Store| {
        ["events", "daily", "words", "membership"].map(|t| {
            db.0.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        })
    };
    let before = state(&db);
    for n in 1..4 {
        scan(&mut db, n * 100_000, true, &[])?;
        scan(&mut db, n * 100_000 + 800, false, &many)?;
    }
    assert_eq!(state(&db)[0], 21_000);
    assert_eq!(tidy(&mut db)?, 18_000);
    assert_eq!(state(&db), before);
    assert_eq!(tidy(&mut db)?, 0);
    // The app was closed before its lists were loaded, until the next day.
    scan(&mut db, 700_000, true, &[])?;
    assert_eq!(tidy(&mut db)?, 0);
    scan(&mut db, 86_000_000, false, &many)?;
    assert_eq!(tidy(&mut db)?, 6000);
    assert_eq!(state(&db), before);
    // A word taken off the list and put back later is a change.
    scan(&mut db, 86_100_000, false, &many[1..])?;
    scan(&mut db, 86_160_000, false, &many)?;
    assert_eq!(tidy(&mut db)?, 0);
    assert_eq!(state(&db)[0], before[0] + 2);
    // What is new after the newest ones were removed still goes out.
    let mut other = Store::open(Path::new(":memory:"))?;
    sync_once(&mut db, &mut other)?;
    scan(&mut db, 86_200_000, true, &[])?;
    scan(&mut db, 86_200_800, false, &many)?;
    sync_once(&mut db, &mut other)?;
    assert_eq!((tidy(&mut db)?, tidy(&mut other)?), (6000, 6000));
    // The entry up to which it had them is gone. So all are sent, but only once.
    assert!(sync_once(&mut db, &mut other)? > 1);
    assert_eq!(sync_once(&mut db, &mut other)?, 0);
    assert_eq!(state(&other)[0], state(&db)[0]);
    look_up(&mut db, 1);
    assert_eq!((sync_once(&mut db, &mut other)?, lookups(&other)), (1, 1));
    Ok(())
}

#[test]
fn tidy_cleans_anki_slow_and_restart_bounces_without_losing_real_changes() -> Result<()> {
    let mut db = Store::open(Path::new(":memory:"))?;
    let tidy = |db: &mut Store| -> Result<i64> {
        let mut removed = 0;
        loop {
            let r = db.apply(json!({"op":"tidy"}))?;
            removed += r["removed"].as_i64().unwrap();
            if r["more"] != true {
                return Ok(removed);
            }
        }
    };
    let count_events = |db: &Store| -> i64 {
        db.0.query_row("SELECT count(*) FROM events", [], |r| r.get(0))
            .unwrap()
    };
    let t = |ms: i64| json!({"at": i64::from(DAY) * 86_400_000 + ms});
    let anki_words: Vec<String> = (0..2500).map(|i| format!("卡{i}")).collect();
    let zh_manual: Vec<String> = (0..3000).map(|i| format!("词{i}")).collect();

    // Baseline: zh manual (fold=true default), zh anki:ankidroid, ko levels/ko/1, ko anki:ankidroid
    db.apply(
        json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":t(0),
        "groups":[{"status":"Listed","words":&zh_manual},{"status":"Unknown","words":[]}]}),
    )?;
    db.apply(json!({"op":"scan","source":"anki:ankidroid","lang":"zh","fold":true,"clock":t(0),
        "groups":[{"status":"Mature","words":&anki_words[..2000]},{"status":"Young","words":&anki_words[2000..]}]}))?;
    db.apply(
        json!({"op":"scan","source":"levels","lang":"ko","fold":false,"clock":t(0),
        "groups":[{"status":"Listed","curriculum":"ko","levels":[1]}]}),
    )?;
    db.apply(
        json!({"op":"scan","source":"anki:ankidroid","lang":"ko","fold":false,"clock":t(0),
        "groups":[{"status":"Mature","words":["가게","가격"]}]}),
    )?;
    let baseline = count_events(&db);
    let ko_level_n = db.0.query_row(
        "SELECT count(*) FROM events WHERE source='levels/ko/1'",
        [],
        |r| r.get::<_, i64>(0),
    )?;
    assert!(ko_level_n > 100);

    // 1. Slow-startup single-source bounce on AnkiDroid (category=8, 45s apart, fold unchanged -> kind='change')
    db.apply(
        json!({"op":"scan","source":"anki","lang":"zh","fold":true,"clock":t(100_000),"groups":[]}),
    )?;
    db.apply(json!({"op":"scan","source":"anki:ankidroid","lang":"zh","fold":true,"clock":t(145_000),
        "groups":[{"status":"Mature","words":&anki_words[..2000]},{"status":"Young","words":&anki_words[2000..]}]}))?;
    assert_eq!(count_events(&db), baseline + 5_000);

    // Simulate a v1-tidied 2026.12.29.00 DB whose `tidied` cursor already reached max(seq)
    // without `tidy_version`. The new tidy must re-scan once and remove the category=8 bounce.
    let top: i64 =
        db.0.query_row("SELECT max(seq) FROM events", [], |r| r.get(0))?;
    set(&db.0, "tidied", top)?;
    assert_eq!(tidy(&mut db)?, 5_000);
    assert_eq!(count_events(&db), baseline);

    // 2. Overnight multi-family startup wipe (8 hours later, across multiple 4096-row batches!):
    //    zh manual (3000) + zh anki:ankidroid (2500) + ko levels/ko/1 all wiped at the exact same timestamp.
    //    One Anki word ("卡2499") genuinely matured from Young -> Mature overnight and MUST NOT be removed.
    let wipe_t = t(500_000);
    db.apply(
        json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":&wipe_t,
        "groups":[{"status":"Listed","words":[]},{"status":"Unknown","words":[]}]}),
    )?;
    db.apply(
        json!({"op":"scan","source":"anki","lang":"zh","fold":true,"clock":&wipe_t,"groups":[]}),
    )?;
    db.apply(
        json!({"op":"scan","source":"levels","lang":"ko","fold":false,"clock":&wipe_t,"groups":[]}),
    )?;

    let reload_t = t(500_000 + 8 * 3_600_000);
    db.apply(
        json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":&reload_t,
        "groups":[{"status":"Listed","words":&zh_manual},{"status":"Unknown","words":[]}]}),
    )?;
    let mut matured = anki_words[..2000].to_vec();
    matured.push(anki_words[2499].clone());
    db.apply(json!({"op":"scan","source":"anki:ankidroid","lang":"zh","fold":true,"clock":&reload_t,
        "groups":[{"status":"Mature","words":&matured},{"status":"Young","words":&anki_words[2000..2499]}]}))?;
    db.apply(
        json!({"op":"scan","source":"levels","lang":"ko","fold":false,"clock":&reload_t,
        "groups":[{"status":"Listed","curriculum":"ko","levels":[1]}]}),
    )?;

    let expected_removed = (3000 + 2499 + ko_level_n) * 2;
    assert_eq!(tidy(&mut db)?, expected_removed);
    // Only the 2 rows for the genuinely matured word remain beyond baseline.
    assert_eq!(count_events(&db), baseline + 2);

    // 3. Genuine user disables Anki globally across TWO languages (zh + ko at the exact same ms),
    //    then re-enables 2 hours later. Because only the "anki" family was wiped, MUST BE KEPT!
    let off_t = t(50_000_000);
    db.apply(
        json!({"op":"scan","source":"anki","lang":"zh","fold":true,"clock":&off_t,"groups":[]}),
    )?;
    db.apply(
        json!({"op":"scan","source":"anki","lang":"ko","fold":false,"clock":&off_t,"groups":[]}),
    )?;
    let on_t = t(50_000_000 + 2 * 3_600_000);
    db.apply(json!({"op":"scan","source":"anki:ankidroid","lang":"zh","fold":true,"clock":&on_t,
        "groups":[{"status":"Mature","words":&matured},{"status":"Young","words":&anki_words[2000..2499]}]}))?;
    db.apply(
        json!({"op":"scan","source":"anki:ankidroid","lang":"ko","fold":false,"clock":&on_t,
        "groups":[{"status":"Mature","words":["가게","가격"]}]}),
    )?;
    let after_real_anki_toggle = count_events(&db);
    assert_eq!(tidy(&mut db)?, 0);
    assert_eq!(count_events(&db), after_real_anki_toggle);

    // 4. Genuine user unchecks Korean level 1 alone, then re-checks it 2 hours later -> MUST BE KEPT!
    let uncheck_t = t(70_000_000);
    db.apply(json!({"op":"scan","source":"levels","lang":"ko","fold":false,"clock":&uncheck_t,"groups":[]}))?;
    let recheck_t = t(70_000_000 + 2 * 3_600_000);
    db.apply(
        json!({"op":"scan","source":"levels","lang":"ko","fold":false,"clock":&recheck_t,
        "groups":[{"status":"Listed","curriculum":"ko","levels":[1]}]}),
    )?;
    let after_real_level_toggle = count_events(&db);
    assert_eq!(tidy(&mut db)?, 0);
    assert_eq!(count_events(&db), after_real_level_toggle);

    // 5. Single-word manual list emptied and re-added 2 hours later -> MUST BE KEPT!
    db.apply(
        json!({"op":"scan","source":"manual","lang":"ja","fold":false,"clock":t(0),
        "groups":[{"status":"Listed","words":["本"]},{"status":"Unknown","words":[]}]}),
    )?;
    db.apply(
        json!({"op":"scan","source":"manual","lang":"ja","fold":false,"clock":t(80_000_000),
        "groups":[{"status":"Listed","words":[]},{"status":"Unknown","words":[]}]}),
    )?;
    db.apply(json!({"op":"scan","source":"manual","lang":"ja","fold":false,"clock":t(80_000_000 + 2 * 3_600_000),
        "groups":[{"status":"Listed","words":["本"]},{"status":"Unknown","words":[]}]}))?;
    let after_single_manual = count_events(&db);
    assert_eq!(tidy(&mut db)?, 0);
    assert_eq!(count_events(&db), after_single_manual);
    Ok(())
}

#[test]
fn an_old_history_file_that_was_put_back_leaves_nothing_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (file, old) = (dir.path().join("a.sqlite"), dir.path().join("old.sqlite"));
    let open = |name: &str| Store::open(&dir.path().join(name));
    let (mut b, mut c, mut d) = (open("b")?, open("c")?, open("d")?);
    look_up(&mut c, 300);
    look_up(&mut d, 700);
    let mut a = Store::open(&file)?;
    sync_once(&mut c, &mut a)?;
    a.0.execute("VACUUM INTO ?", [old.to_str().unwrap()])?;
    look_up(&mut c, 300);
    sync_once(&mut c, &mut a)?;
    sync_once(&mut a, &mut b)?;
    assert_eq!(lookups(&b), 600);
    drop(a);
    // It has the same name, and soon more entries than before, but other ones.
    let mut a = Store::open(&old)?;
    sync_once(&mut d, &mut a)?;
    sync_once(&mut a, &mut b)?;
    assert_eq!(lookups(&b), 1300);
    assert_eq!(sync_once(&mut a, &mut b)?, 0);
    // What it has lost comes back as well.
    sync_once(&mut b, &mut a)?;
    assert_eq!(lookups(&a), 1300);
    assert_eq!(sync_once(&mut b, &mut a)?, 0);
    Ok(())
}

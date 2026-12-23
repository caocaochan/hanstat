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

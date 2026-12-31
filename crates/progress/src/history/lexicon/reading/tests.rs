use super::*;
use crate::MetricId;
use hanstat_reading_core::lang::Lang;
use shelf::{Edition, Shelf};
use std::path::Path;

pub const DAY: i32 = 20000;
pub const MIN: i64 = 60_000;
pub fn clock(at: i64) -> Value {
    json!({"at":at,"offset":0,"hour":0})
}
pub fn noon(day: i32) -> i64 {
    i64::from(day) * 86_400_000 + 12 * 60 * MIN
}
/// Writes what the readers write: the watch, lookups, pages and tracker totals.
pub struct Sim {
    pub db: Store,
    pub rows: Map<String, Vec<Value>>,
    pub n: i64,
}
#[derive(Clone)]
pub struct Sit<'a> {
    pub day: i32,
    pub book: &'a str,
    /// Chapter, paragraph, text.
    pub text: Vec<(u32, u32, &'a str)>,
    pub units: i64,
    pub minutes: i64,
    /// Seconds into the session, word, seconds open, place.
    pub looks: Vec<(i64, &'a str, i64, Option<Place>)>,
    pub watch: bool,
    pub listening: bool,
}
impl Default for Sit<'_> {
    fn default() -> Self {
        Self {
            day: DAY,
            book: "a",
            text: vec![],
            units: 3000,
            minutes: 10,
            looks: vec![],
            watch: true,
            listening: false,
        }
    }
}
pub fn cut(s: &str) -> Option<Vec<(String, u32)>> {
    let mut at = 0;
    Some(
        s.split('|')
            .map(|w| {
                let o = at;
                at += w.len() as u32 + 1;
                (w.to_owned(), o)
            })
            .collect(),
    )
}
impl Sim {
    pub fn new() -> Result<Self> {
        let mut db = Store::open(Path::new(":memory:"))?;
        db.apply(json!({"op":"settings","detail":true}))?;
        Ok(Self {
            db,
            rows: Map::new(),
            n: 0,
        })
    }
    pub fn scan(&mut self, day: i32, source: &str, status: &str, words: &[&str]) -> Result<()> {
        self.db.apply(json!({"op":"scan","source":source,"lang":"zh","fold":true,"clock":clock(noon(day)-60*MIN),
            "groups":if source=="books"{json!([{"id":"x","status":status,"words":words}])}else{json!([{"status":status,"words":words}])}}))?;
        Ok(())
    }
    pub fn sit(&mut self, s: Sit) -> Result<String> {
        self.n += 1;
        let id = format!("s{}", self.n);
        let start = noon(s.day) + self.n * MIN;
        let event = |kind: &str, at: i64, word: &str, extra: Value| json!({"op":"event","kind":kind,"lang":"zh","book":s.book,"session":id,"word":word,"clock":clock(at),"extra":extra});
        if s.watch {
            self.db.apply(event("watch", start, "", json!({})))?;
        }
        for (i, (sec, word, open, place)) in s.looks.iter().enumerate() {
            let at = start + sec * 1000;
            let mut e = json!({"occurrence":format!("{id}.{i}")});
            let shut = json!({"occurrence":format!("{id}.{i}"),"duration":open*1000});
            if let Some((c, p, b)) = place {
                e["chapter"] = json!(c);
                e["paragraph"] = json!(p);
                e["start"] = json!(b);
                e["end"] = json!(b + 3)
            }
            self.db.apply(event("lookup", at + 1000, word, e))?;
            self.db
                .apply(event("close", at + open * 1000, word, shut))?;
        }
        let end = start + s.minutes * MIN;
        for (c, p, text) in &s.text {
            let mut e = event(
                "span",
                end - 1000,
                "",
                json!({"chapter":c,"paragraph":p,"units":s.units/s.text.len() as i64}),
            );
            e["op"] = Value::Null;
            self.db.span(e, text, cut)?;
        }
        let (ms, heard) = if s.listening {
            (0, s.minutes * MIN)
        } else {
            (s.minutes * MIN, 0)
        };
        let rows = self.rows.entry(s.book.into()).or_default();
        rows.push(
            json!({"day":s.day,"session":id,"started":start,"ended":end,"ms":ms,"listening":heard,
            "units":if s.listening {0}else{s.units},"heard":if s.listening {s.units}else{0}}),
        );
        let mut days = Map::<i64, [i64; 4]>::new();
        for r in rows.iter() {
            let d = days.entry(r["day"].as_i64().unwrap()).or_default();
            for (n, k) in d.iter_mut().zip(["ms", "listening", "units", "heard"]) {
                *n += r[k].as_i64().unwrap()
            }
        }
        let all = rows
            .iter()
            .cloned()
            .chain(days.iter().map(
                |(d, n)| json!({"day":d,"ms":n[0],"listening":n[1],"units":n[2],"heard":n[3]}),
            ))
            .collect::<Vec<_>>();
        self.db
            .apply(json!({"op":"native","book":s.book,"lang":"zh","rows":all}))?;
        Ok(id)
    }
    pub fn with<T>(
        &self,
        today: i32,
        s: Option<&Shelf>,
        f: impl FnOnce(&Ctx, std::sync::Arc<Data>) -> Result<T>,
    ) -> Result<T> {
        let x = Ctx {
            c: &self.db.0,
            lang: "zh",
            l: Lang::Zh,
            v: &Value::Null,
            today,
            end: today,
        };
        let d = load(&x, s)?;
        f(&x, d)
    }
    pub fn page(&mut self, s: &Shelf, today: i32, tab: &str, extra: Value) -> Result<Value> {
        let mut q = json!({"op":"lexicon","lang":"zh","today":today,"tab":tab});
        for (k, v) in extra.as_object().unwrap() {
            q[k] = v.clone()
        }
        if q["command"].is_object() {
            q["command"]["clock"] = clock(noon(today));
        }
        self.db.view(q, Some(s))
    }
}
pub fn shelf(known: &[&str]) -> Shelf {
    let mut s = Shelf::default();
    for (i, id) in ["a", "b", "c", "d"].iter().enumerate() {
        s.add(
            Edition {
                id: id.to_string(),
                title: format!("Title {id}"),
                author: format!("Author {}", i % 2),
                genre: "Fiction".into(),
                style: Some(2. + i as f32),
                settings: "test".into(),
                ..Default::default()
            },
            Lang::Zh,
            true,
            false,
            &[("山".into(), 90), ("水".into(), 6), ("鹤".into(), 4)],
            None,
            |w| (known.contains(&w), false),
        );
    }
    s
}
pub fn text(v: &Value) -> String {
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["label"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn progress_reading_sessions_keep_reasons() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    m.scan(DAY + 3, "manual", "Listed", &["山", "水"])?;
    for i in 0..6 {
        m.sit(Sit {
            day: DAY + i,
            ..Default::default()
        })?;
    }
    let bad = [
        (
            Sit {
                units: 60_000,
                ..Default::default()
            },
            "probably skipped text",
        ),
        (
            Sit {
                units: 100,
                ..Default::default()
            },
            "probably left open",
        ),
        (
            Sit {
                minutes: 1,
                units: 300,
                ..Default::default()
            },
            SHORT,
        ),
        (
            Sit {
                units: 0,
                ..Default::default()
            },
            "time only, no counted text",
        ),
        (
            Sit {
                minutes: 0,
                ..Default::default()
            },
            "no active time",
        ),
    ];
    let mut ids = vec![];
    for (s, why) in bad {
        ids.push((m.sit(Sit { day: DAY + 6, ..s })?, why))
    }
    let early = m.sit(Sit {
        day: DAY - 1,
        ..Default::default()
    })?;
    let heard = m.sit(Sit {
        day: DAY + 6,
        listening: true,
        ..Default::default()
    })?;
    // A total without a session is time, never a sample.
    m.db.apply(json!({"op":"native","book":"d","lang":"zh","rows":[{"day":DAY,"ms":600000,"units":900000}]}))?;
    let s = shelf(&["山", "水"]);
    m.with(DAY + 6, Some(&s), |_, d| {
        assert_eq!(d.loose, 600_000);
        let get = |id: &str| d.sessions.iter().find(|s| s.id == id).unwrap();
        for (id, why) in &ids {
            assert_eq!(get(id).out, Some(*why))
        }
        assert_eq!(get(&heard).mode, Mode::Aloud);
        assert_eq!(get(&early).coverage, None);
        // The word added on the fourth day counts from the fifth.
        let c = |i: usize| get(&format!("s{i}")).coverage.unwrap();
        assert_eq!((c(4), c(5)), (90., 96.));
        assert_eq!(get("s1").style, Some(0));
        assert_eq!(d.sessions.iter().filter(|s| s.out.is_none()).count(), 8);
        Ok(())
    })?;
    let p = m.page(&s, DAY + 6, "Pace", json!({}))?;
    let t = text(&p);
    assert!(
        t.contains("300 CPM") && t.contains("probably skipped text"),
        "{t}"
    );
    assert!(
        t.contains("90–95% known") && t.contains("95–98% known"),
        "{t}"
    );
    Ok(())
}
#[test]
fn progress_reading_never_claims_an_unrecorded_zero() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    let old = m.sit(Sit {
        watch: false,
        ..Default::default()
    })?;
    let good = m.sit(Sit {
        day: DAY + 1,
        ..Default::default()
    })?;
    let used = m.sit(Sit {
        day: DAY + 1,
        looks: vec![(60, "鹤", 5, None)],
        ..Default::default()
    })?;
    let watched = |m: &Sim| {
        m.with(DAY + 5, None, |_, d| {
            Ok(d.sessions
                .iter()
                .filter(|s| s.watched)
                .map(|s| s.id.clone())
                .collect::<Vec<_>>())
        })
    };
    assert_eq!(watched(&m)?, [good.clone(), used.clone()]);
    let s = shelf(&["山"]);
    let t = text(&m.page(&s, DAY + 5, "Lookups", json!({}))?);
    assert!(t.contains("2 of 3 eligible sessions"), "{t}");
    assert!(t.contains("1 of 2 recorded sessions had no lookup"), "{t}");
    // A session that began late does not cover its start.
    let id = m.sit(Sit {
        day: DAY + 2,
        watch: false,
        ..Default::default()
    })?;
    m.db.apply(json!({"op":"event","kind":"watch","lang":"zh","session":id,"clock":clock(noon(DAY+2)+m.n*MIN+30_000)}))?;
    assert!(!watched(&m)?.contains(&id));
    // Erasing one word's lookups must not leave sessions without lookups behind.
    m.db.apply(json!({"op":"erase","lang":"zh","word":"鹤"}))?;
    let left = watched(&m)?;
    assert!(
        !left.contains(&used) && !left.contains(&good) && !left.contains(&old),
        "{left:?}"
    );
    Ok(())
}
#[test]
fn progress_reading_pause_ends_the_record() -> Result<()> {
    let mut m = Sim::new()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64;
    let day = (now / 86_400_000) as i32;
    m.db.apply(json!({"op":"event","kind":"watch","lang":"zh","book":"a","session":"live","clock":clock(now-60_000)}))?;
    m.db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[{"day":day,"session":"live","started":now-60_000,"ended":now-1000,"ms":59000,"units":300}]}))?;
    let seen = |m: &Sim| m.with(day, None, |_, d| Ok(d.sessions[0].watched));
    assert!(seen(&m)?);
    m.db.apply(json!({"op":"settings","paused":true}))?;
    m.db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[{"day":day,"session":"live","started":now-60_000,"ended":now+600_000,"ms":659000,"units":3000}]}))?;
    assert!(!seen(&m)?);
    m.db.apply(json!({"op":"settings","paused":false}))?;
    assert!(!seen(&m)?);
    Ok(())
}
#[test]
fn progress_reading_other_devices_must_catch_up() -> Result<()> {
    let mut m = Sim::new()?;
    let id = m.sit(Sit::default())?;
    let mut b = Sim::new()?;
    let row = json!({"op":"native","book":"a","lang":"zh","rows":[m.rows["a"][0].clone()]});
    let give = |m: &mut Sim, b: &mut Sim| -> Result<()> {
        for category in [2, 4] {
            let p =
                m.db.apply(json!({"op":"page","category":category,"cursor":0}))?;
            if p["done"] != true {
                b.db.apply(json!({"op":"receive","category":category,"chunk":p}))?;
            }
        }
        Ok(())
    };
    give(&mut m, &mut b)?;
    b.db.apply(row)?;
    let seen = |b: &Sim| {
        b.with(DAY + 2, None, |_, d| {
            Ok(d.sessions.iter().find(|s| s.id == id).unwrap().watched)
        })
    };
    // Lookups after the received ones may still be on their way.
    assert!(!seen(&b)?);
    m.sit(Sit {
        day: DAY + 1,
        ..Default::default()
    })?;
    give(&mut m, &mut b)?;
    assert!(seen(&b)?);
    Ok(())
}
/// The tracker cuts a session at the day's start, the reader keeps one name for it.
#[test]
fn progress_session_across_the_day_start() -> Result<()> {
    let mut m = Sim::new()?;
    // The day starts at 4:00, so the reading from 3:50 to 4:10 is ten minutes on each day.
    let four = i64::from(DAY + 1) * 86_400_000 + 4 * 60 * MIN;
    let event = |kind: &str, at: i64, word: &str| {
        json!({"op":"event","kind":kind,"lang":"zh","book":"a","session":"s","word":word,
        "clock":{"at":at,"offset":0,"hour":4},"extra":{"occurrence":word,"duration":if kind=="close"{5000}else{0}}})
    };
    m.db.apply(event("watch", four - 10 * MIN, ""))?;
    for (at, word) in [(four - 5 * MIN, "鹤"), (four + 5 * MIN, "水")] {
        m.db.apply(event("lookup", at, word))?;
        m.db.apply(event("close", at + 5000, word))?;
    }
    m.db.apply(event("lookup", four + 11 * MIN, "山"))?;
    let half = |day: i32, id: String, from: i64| json!({"day":day,"session":id,"started":from,"ended":from+10*MIN,"ms":10*MIN,"units":2000,"listening":0,"heard":0});
    let total = |day: i32| json!({"day":day,"ms":10*MIN,"units":2000,"listening":0,"heard":0});
    m.db.apply(json!({"op":"native","book":"a","lang":"zh","rows":[
        half(DAY, "s".into(), four - 10 * MIN), half(DAY + 1, format!("s-d{}", DAY + 1), four), total(DAY), total(DAY + 1)]}))?;
    m.with(DAY + 1, None, |_, d| {
        assert_eq!(
            d.sessions
                .iter()
                .map(|s| (s.day, s.ms, s.watched))
                .collect::<Vec<_>>(),
            [(DAY, 10 * MIN, true), (DAY + 1, 10 * MIN, true)]
        );
        let words = |i: usize| {
            d.sessions[i]
                .looks
                .iter()
                .map(|l| d.looks[*l].word.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(words(0), ["鹤"]);
        assert_eq!(words(1), ["水", "山"]);
        assert_eq!((d.sessions[0].popup, d.sessions[1].popup), (5000, 5000));
        assert_eq!(d.loose, 0);
        Ok(())
    })?;
    assert_eq!(
        m.db.apply(json!({"op":"status","lang":"zh"}))?["ms"],
        20 * MIN
    );
    Ok(())
}
#[test]
fn progress_reading_lookups_are_distinct_and_placed() -> Result<()> {
    let mut m = Sim::new()?;
    let page = "山|水|鹤|山|水|鹤|山|水|鹤|山";
    m.sit(Sit {
        text: vec![(0, 0, page), (0, 1, page)],
        units: 2000,
        looks: vec![
            (30, "鹤", 10, Some((0, 0, 0))),
            // Reopened at once, and still open when another word was opened.
            (45, "鹤", 30, Some((0, 0, 0))),
            (60, "水", 20, Some((0, 1, 0))),
            (300, "鹤", 4, Some((0, 1, 20))),
        ],
        ..Default::default()
    })?;
    m.with(DAY, None, |x, d| {
        let s = &d.sessions[0];
        assert_eq!(s.looks.len(), 3);
        assert_eq!(
            d.looks.iter().map(|l| l.again).collect::<Vec<_>>(),
            [false, false, true]
        );
        // 30–40, 45–80 and 300–304 seconds: the overlap counts once.
        assert_eq!(s.popup, 49_000);
        assert_eq!(s.closed(), 551_000);
        let steps = pace::steps(x, &d, d.sessions.iter())?;
        assert_eq!(steps[0].gaps.len(), 2);
        assert_eq!(steps[0].gaps[0], 1000.);
        assert_eq!(steps[0].longest, 1000.);
        Ok(())
    })?;
    // One lookup without a place, and no distance is claimed.
    m.sit(Sit {
        day: DAY + 1,
        text: vec![(0, 0, page)],
        looks: vec![(9, "水", 3, None)],
        ..Default::default()
    })?;
    m.with(DAY + 1, None, |x, d| {
        assert_eq!(pace::steps(x, &d, d.sessions[1..].iter())?.len(), 0);
        Ok(())
    })
}
#[test]
fn progress_reading_goals_need_their_window() -> Result<()> {
    let mut m = Sim::new()?;
    let run = |m: &Sim, metric, rule: &str, today| series(&m.db.0, Lang::Zh, today, metric, rule);
    // One short fast page.
    m.sit(Sit {
        minutes: 3,
        units: 3000,
        ..Default::default()
    })?;
    assert!(run(&m, MetricId::Fluency, "silent/10h/28", DAY)?.is_empty());
    assert!(
        run(&m, MetricId::Fluency, "silent/3000u/28", DAY)?.is_empty(),
        "under ten minutes"
    );
    for i in 0..20 {
        m.sit(Sit {
            day: DAY + 1 + i,
            minutes: 30,
            units: 7501,
            looks: vec![(5, "水", 2, None), (200, "鹤", 2, None)],
            ..Default::default()
        })?;
    }
    let f = run(&m, MetricId::Fluency, "silent/10h/28", DAY + 60)?;
    // Ten hours are reached on the last of twenty days, and leave the window
    // again. The fast page counts as skipped text, not as pace.
    assert_eq!(f.first_key_value(), Some((&(DAY + 20), &250)));
    assert_eq!(f[&(DAY + 28)], 250);
    assert!(f.keys().max().unwrap() < &(DAY + 30));
    // 0.27 per 1,000 is not zero.
    assert_eq!(
        run(&m, MetricId::Independence, "silent/10h/28", DAY + 28)?[&(DAY + 28)],
        1
    );
    assert!(run(&m, MetricId::Fluency, "aloud/3h/28", DAY + 28)?.is_empty());
    for bad in [
        "",
        "silent/0h/28",
        "both/3h/28",
        "silent/3h/0",
        "silent/3h/28/1",
        "silent/3/28",
    ] {
        assert_eq!(Window::parse(bad), None, "{bad}")
    }
    let q = |target: i64, metric: &str| {
        json!({"op":"goals","action":"create","lang":"zh","today":DAY+20,"clock":clock(noon(DAY+20)),
        "draft":{"metric":metric,"scope":"language","books":[],"label":"","rule":"silent/10h/28","target":target,"start":date(DAY),"deadline":"","options":{}}})
    };
    let v = m.db.apply(q(260, "Fluency"))?;
    assert_eq!(v["rows"][0]["status"], "Active", "{}", v["rows"][0]);
    assert_eq!(v["rows"][0]["evaluation"]["value"], 250);
    let v = m.db.apply(q(2, "Independence"))?;
    let r = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["definition"]["metric"] == "Independence")
        .unwrap();
    assert_eq!(r["status"], "Completed", "{r}");
    assert_eq!(r["link"]["query"]["tab"], "Lookups");
    let mut steps = q(300, "Fluency");
    steps["draft"]["deadline"] = json!(date(DAY + 90));
    steps["draft"]["options"] = json!({"count":"3"});
    assert!(m.db.apply(steps).is_err());
    Ok(())
}
#[test]
fn progress_reading_difficult_words_show_components() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山", "水"])?;
    m.scan(DAY + 1, "anki:t", "Learning", &["鹤"])?;
    m.scan(DAY + 2, "anki:t", "Mature", &["鹤"])?;
    for (day, book) in [(DAY, "a"), (DAY + 4, "a"), (DAY + 9, "b")] {
        m.sit(Sit {
            day,
            book,
            text: vec![(1, 2, "山|鹤|水")],
            looks: vec![(5, "鹤", 9, Some((1, 2, 4))), (20, "鹤", 9, None)],
            ..Default::default()
        })?;
    }
    m.sit(Sit {
        day: DAY + 9,
        looks: vec![(5, "水", 2, None), (9, "水", 2, None)],
        ..Default::default()
    })?;
    let s = shelf(&["山", "水", "鹤"]);
    let t = text(&m.page(&s, DAY + 10, "Difficult words", json!({}))?);
    assert!(
        t.contains("鹤 · 6 points\n3 lookups on 3 days in 2 books · 2 repeats"),
        "{t}"
    );
    assert!(
        t.contains("mature in Anki since") && t.contains("2 lookups after that"),
        "{t}"
    );
    // Twice within a minute is one lookup on one day.
    assert!(!t.contains("水 ·"), "{t}");
    for (status, n) in [
        ("Mature", true),
        ("Listed", false),
        ("Learning", false),
        ("Not known", false),
    ] {
        let t = text(&m.page(&s, DAY + 10, "Difficult words", json!({"status":status}))?);
        assert_eq!(t.contains("鹤 ·"), n, "{status}")
    }
    let v = m.page(&s, DAY + 10, "Difficult words", json!({"open":"鹤"}))?;
    let t = text(&v);
    assert!(
        t.contains("change them in Anki") && t.contains("Title b · chapter 2 · looked up"),
        "{t}"
    );
    assert!(v.to_string().contains("\"action\":\"example\""));
    // A listed word asks first, and knows how to go back.
    let v = m
        .page(&s, DAY + 10, "Difficult words", json!({"open":"水"}))?
        .to_string();
    assert!(!v.contains("\"to\":\"unknown\""));
    let v = m
        .page(
            &s,
            DAY + 10,
            "Difficult words",
            json!({"open":"水","confirm":"水"}),
        )?
        .to_string();
    assert!(
        v.contains("\"to\":\"unknown\"") && v.contains("\"undo\":\"known\""),
        "{v}"
    );
    let before: i64 =
        m.db.0
            .query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
    m.page(
        &s,
        DAY + 10,
        "Difficult words",
        json!({"open":"水","confirm":"水"}),
    )?;
    assert_eq!(
        before,
        m.db.0
            .query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?
    );
    Ok(())
}
#[test]
fn progress_reading_infers_without_marking() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    m.scan(DAY, "anki:t", "Mature", &["山"])?;
    // Met on five days: 水 gets marked, 鹤 is never looked up again, 云 once only.
    for i in 1..=5 {
        let day = DAY + i * 5;
        m.sit(Sit {
            day,
            text: vec![(
                0,
                i as u32,
                if i == 1 {
                    "水|水|鹤|云"
                } else {
                    "水|水|鹤|鹤"
                },
            )],
            looks: if i == 1 {
                vec![(4, "鹤", 3, None)]
            } else {
                vec![]
            },
            ..Default::default()
        })?;
        if i == 3 {
            m.scan(day + 1, "manual", "Listed", &["山", "水"])?;
        }
        if i == 4 {
            // Marked by mistake and undone at once.
            m.scan(day + 1, "manual", "Listed", &["山", "水", "鹤"])?;
            m.scan(day + 1, "manual", "Listed", &["山", "水"])?;
            m.scan(day + 1, "anki:t", "Mature", &["山", "水"])?;
        }
    }
    let s = shelf(&["山", "水"]);
    let today = DAY + 26;
    let ask = |m: &mut Sim, met: &str| -> Result<String> {
        Ok(text(&m.page(&s, today, "Learned", json!({"met":met}))?))
    };
    let t = ask(&mut m, "Became known")?;
    assert!(t.contains("3 words · 1 known now · 2 not known yet"), "{t}");
    assert!(
        t.contains("Marked known by you · 1 word\nMet 6 times"),
        "{t}"
    );
    assert!(t.contains("Mature in Anki · 1 word\nMet 8 times"), "{t}");
    assert!(t.contains("Later confirmed by Anki · 1 of 1 word"), "{t}");
    assert!(t.contains("Met on one day only · 1 word"), "{t}");
    let t = ask(&mut m, "Review queue")?;
    assert!(
        t.contains("8 meetings on 4 days without a lookup") && !t.contains("云 ·"),
        "{t}"
    );
    // Suggesting it changed nothing.
    m.with(today, None, |x, _| {
        assert_eq!(known::Known::load(x.c, "zh", today)?.now("鹤"), None);
        Ok(())
    })?;
    m.page(
        &s,
        today,
        "Learned",
        json!({"command":{"do":"not_yet","id":"鹤"}}),
    )?;
    let t = ask(&mut m, "Review queue")?;
    assert!(!t.contains("鹤 ·"), "{t}");
    Ok(())
}
#[test]
fn progress_reading_comfort_needs_several_books() -> Result<()> {
    assert_eq!(
        comfort::verdicts(&[(1, Some(true)), (2, None), (3, Some(true)), (4, Some(true))]),
        Some(1)
    );
    assert_eq!(
        comfort::verdicts(&[(2, Some(true)), (3, Some(false)), (4, Some(true))]),
        Some(4)
    );
    assert_eq!(comfort::verdicts(&[(4, None)]), None);
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    // One unusually easy book, and listening that would lift the band.
    for i in 0..8 {
        m.sit(Sit {
            day: DAY + 1 + i,
            units: 9000,
            ..Default::default()
        })?;
        m.sit(Sit {
            day: DAY + 1 + i,
            book: "b",
            units: 9000,
            listening: true,
            ..Default::default()
        })?;
    }
    let s = shelf(&["山"]);
    let t = text(&m.page(&s, DAY + 10, "Comfort", json!({}))?);
    assert!(
        t.contains("needs 2 more books") && t.contains("No suggestion yet"),
        "{t}"
    );
    for book in ["b", "c"] {
        m.sit(Sit {
            day: DAY + 9,
            book,
            ..Default::default()
        })?;
    }
    let v = m.page(&s, DAY + 10, "Comfort", json!({}))?;
    let t = text(&v);
    assert!(t.contains("90–95% known · Comfortable"), "{t}");
    assert!(
        t.contains(
            "Accessible books use 95% now. With 90%, 4 books would be accessible instead of 0"
        ),
        "{t}"
    );
    assert!(v.to_string().contains("\"was\":95"), "{v}");
    // Slower than the chosen limit.
    let t = text(&m.page(&s, DAY + 10, "Comfort", json!({"min_pace":"2000"}))?);
    assert!(
        t.contains("Outside your limits") && t.contains("No suggestion yet"),
        "{t}"
    );
    let t = text(&m.page(
        &s,
        DAY + 10,
        "Comfort",
        json!({"whole":90,"density":100,"was":95,"was_density":50}),
    )?);
    assert!(t.contains("already use this threshold"), "{t}");
    Ok(())
}
#[test]
fn progress_reading_compares_only_the_same_text() -> Result<()> {
    let mut m = Sim::new()?;
    m.scan(DAY, "manual", "Listed", &["山"])?;
    let page = "山|水|鹤|山|水|鹤|山|水|鹤|山";
    let read = |c: u32| (0..4).map(|p| (c, p, page)).collect::<Vec<_>>();
    // First time: slow, with help, and the session went on into the next chapter.
    let first = [read(0), read(1)].concat();
    m.sit(Sit {
        day: DAY + 1,
        text: first,
        units: 6000,
        minutes: 30,
        looks: vec![
            (10, "鹤", 5, Some((0, 0, 8))),
            (200, "水", 5, Some((0, 2, 4))),
            (900, "鹤", 5, Some((1, 0, 8))),
        ],
        ..Default::default()
    })?;
    m.scan(DAY + 20, "manual", "Listed", &["山", "水", "鹤"])?;
    // Again, faster, only the first chapter.
    m.sit(Sit {
        day: DAY + 30,
        text: read(0),
        units: 3000,
        minutes: 10,
        looks: vec![(10, "鹤", 5, Some((0, 0, 8)))],
        ..Default::default()
    })?;
    let s = shelf(&["山", "水", "鹤"]);
    let v = m.page(&s, DAY + 31, "Rereads", json!({"book":"a"}))?;
    let t = text(&v);
    assert!(
        t.contains("Pass 1 ·") && t.contains("Pass 2 ·") && !t.contains("Pass 3"),
        "{t}"
    );
    assert!(t.contains("3,000 characters in about 15 min · 200 CPM · 2 lookups (0.7 per 1,000) · 40.0% known then"), "{t}");
    assert!(
        t.contains(
            "3,000 characters in 10 min · 300 CPM · 1 lookup (0.3 per 1,000) · 100.0% known then"
        ),
        "{t}"
    );
    assert!(
        t.contains("+50% pace · about 5 min less · -0.3 lookups per 1,000 · +60.0 points"),
        "{t}"
    );
    assert!(t.contains("Chapter 1") && !t.contains("Chapter 2"), "{t}");
    let list = text(&m.page(&s, DAY + 31, "Rereads", json!({"choose":true}))?);
    assert!(list.contains("Title a\n2 passes"), "{list}");
    // The words of the first evening, for the reader.
    let b = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["buttons"].as_array().into_iter().flatten())
        .find(|b| b["action"] == "overlay")
        .unwrap()
        .clone();
    let k =
        m.db.apply(json!({"op":"known_at","lang":"zh","at":b["at"],"today":DAY+31}))?;
    assert_eq!(k["words"], json!(["山"]));
    assert!(
        m.db.apply(json!({"op":"known_at","lang":"zh","at":5,"today":DAY+31}))
            .is_err()
    );
    // An explicit start holds even before half of the text is read again.
    m.page(
        &s,
        DAY + 32,
        "Rereads",
        json!({"book":"a","command":{"do":"reread","book":"a"}}),
    )?;
    let t = text(&m.page(&s, DAY + 32, "Rereads", json!({"book":"a"}))?);
    assert!(t.contains("A reread starts with the next page"), "{t}");
    m.sit(Sit {
        day: DAY + 33,
        text: read(2),
        ..Default::default()
    })?;
    let t = text(&m.page(&s, DAY + 34, "Rereads", json!({"book":"a"}))?);
    assert!(
        t.contains("Pass 3 ·") && t.contains("started by you") && t.contains("share no text"),
        "{t}"
    );
    Ok(())
}
#[test]
fn progress_reading_refuses_a_shifted_edition() -> Result<()> {
    let page = "山|水|鹤|山|水|鹤|山|水|鹤|山";
    let shifted = "鹤|山|水|鹤|山|水|鹤|山|水|鹤";
    for (second, same) in [(page, true), (shifted, false)] {
        let mut m = Sim::new()?;
        m.scan(DAY, "manual", "Listed", &["山"])?;
        m.sit(Sit {
            day: DAY + 1,
            book: "old",
            text: vec![(0, 0, page), (0, 1, page)],
            ..Default::default()
        })?;
        m.db.apply(json!({"op":"alias","old":"old","book":"a"}))?;
        m.sit(Sit {
            day: DAY + 9,
            text: vec![(0, 0, second), (0, 1, second)],
            ..Default::default()
        })?;
        let t = text(&m.page(&shelf(&["山"]), DAY + 9, "Rereads", json!({"book":"a"}))?);
        assert_eq!(t.contains("another edition"), !same, "{t}");
        assert_eq!(t.contains("the same text\nPass 1 ·"), same, "{t}");
    }
    Ok(())
}
#[test]
fn progress_reading_going_back_is_no_reread() -> Result<()> {
    let mut m = Sim::new()?;
    let page = "山|水|鹤|山|水|鹤|山|水|鹤|山";
    let read = |a: u32, b: u32| (a..b).map(|p| (0, p, page)).collect::<Vec<_>>();
    m.sit(Sit {
        text: read(0, 10),
        ..Default::default()
    })?;
    // Two old pages before eight new ones, then one page again.
    m.sit(Sit {
        day: DAY + 1,
        text: read(8, 18),
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 2,
        text: read(17, 18),
        units: 280,
        ..Default::default()
    })?;
    let s = shelf(&["山"]);
    let t = text(&m.page(&s, DAY + 3, "Rereads", json!({"book":"a"}))?);
    assert!(
        t.contains("Pass 1 ·") && t.contains("3 sessions") && !t.contains("Pass 2"),
        "{t}"
    );
    // Finishing the book after rereading its start still belongs to the first pass.
    m.sit(Sit {
        day: DAY + 4,
        text: read(0, 10),
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 5,
        text: read(18, 28),
        ..Default::default()
    })?;
    let t = text(&m.page(&s, DAY + 5, "Rereads", json!({"book":"a"}))?);
    assert!(
        t.contains("4 sessions") && t.contains("Pass 2 ·") && !t.contains("Pass 3"),
        "{t}"
    );
    // The second pass missed the last page. Opening it again stays in the current pass.
    m.sit(Sit {
        day: DAY + 6,
        text: read(0, 27),
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 7,
        text: read(0, 28),
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 8,
        text: read(27, 28),
        units: 280,
        ..Default::default()
    })?;
    let t = text(&m.page(&s, DAY + 8, "Rereads", json!({"book":"a"}))?);
    let last = t
        .lines()
        .rfind(|l| l.starts_with("Pass ") && l.contains("session"))
        .unwrap();
    assert!(last.contains("2 sessions"), "{t}");
    Ok(())
}
#[test]
#[ignore = "Measurement"]
fn progress_reading_large() -> Result<()> {
    use std::time::Instant;
    let days = 200;
    println!("{days} sessions of 200 paragraphs");
    let mut m = Sim::new()?;
    let mut seed = 7u64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    // Few words are frequent and most are rare, out of 20,000.
    let mut word = move || format!("词{}", (20_000f64.powf(next()) - 1.) as u32);
    let known = (0..4000).map(|i| format!("词{i}")).collect::<Vec<_>>();
    m.scan(
        DAY,
        "manual",
        "Listed",
        &known.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    let started = Instant::now();
    for day in 0..days {
        // Every fifth session reads the text of an earlier one again.
        let book = ["a", "b", "c", "d"][day as usize % 4];
        let base = if day % 20 >= 16 { day - 16 } else { day };
        let text = (0..200)
            .map(|_| (0..60).map(|_| word()).collect::<Vec<_>>().join("|"))
            .collect::<Vec<_>>();
        let looks = (0..15)
            .map(|i| {
                (
                    60 + i * 200,
                    text[i as usize].split('|').next().unwrap(),
                    6,
                    Some((base as u32, i as u32, 0)),
                )
            })
            .collect();
        m.sit(Sit {
            day: DAY + 1 + day,
            book,
            text: text
                .iter()
                .enumerate()
                .map(|(p, t)| (base as u32, p as u32, t.as_str()))
                .collect(),
            units: 20_000,
            minutes: 60,
            looks,
            ..Default::default()
        })?;
        if day % 20 == 19 {
            let t = started.elapsed().as_secs_f64();
            println!(
                "{}/{days} · {}% · {t:.0} s · {:.0} s left",
                day + 1,
                (day + 1) * 100 / days,
                t * f64::from(days - day - 1) / f64::from(day + 1)
            );
        }
    }
    let n: i64 =
        m.db.0
            .query_row("SELECT count(*) FROM postings", [], |r| r.get(0))?;
    println!("{n} word rows");
    let s = shelf(&known.iter().map(String::as_str).collect::<Vec<_>>());
    for (tab, extra) in [
        ("Pace", json!({})),
        ("Lookups", json!({})),
        ("Difficult words", json!({})),
        ("Difficult words", json!({"open":"词0"})),
        ("Learned", json!({})),
        ("Comfort", json!({})),
        ("Rereads", json!({})),
        ("Rereads", json!({"book":"a"})),
        ("Mining", json!({"days":36600})),
        ("Mining", json!({"days":36600,"mined_by":"Book"})),
        ("Productive books", json!({"days":36600})),
        ("Productive books", json!({"days":36600,"open":"made:a"})),
        ("Characters", json!({})),
        ("Levels", json!({})),
        ("Frequency", json!({})),
        (
            "Reinforce",
            json!({"plan":{"order":["d","c","b","a"],"started":0,"keep":false,"days":60,"floor":85}}),
        ),
    ] {
        let t = Instant::now();
        m.page(&s, DAY + days + 1, tab, extra.clone())?;
        println!("{tab} {extra}: {:.0} ms", t.elapsed().as_secs_f64() * 1000.);
    }
    Ok(())
}

#[test]
fn session_view_exposes_remove_action_and_removal_clears_reports() -> Result<()> {
    let mut m = Sim::new()?;
    let s = shelf(&["水", "火"]);
    m.sit(Sit {
        day: DAY + 1,
        book: "a",
        units: 3_000,
        minutes: 30,
        looks: vec![(30, "水", 5, Some((0, 0, 0)))],
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 2,
        book: "a",
        units: 9_000,
        minutes: 2,
        looks: vec![(20, "火", 5, Some((0, 1, 0)))],
        ..Default::default()
    })?;
    m.sit(Sit {
        day: DAY + 3,
        book: "a",
        units: 2_500,
        minutes: 25,
        ..Default::default()
    })?;

    // Open Tuesday's session ("s2") in Progress and verify the Remove session action payload.
    let v = m.page(&s, DAY + 4, "Pace", json!({"open": "s2"}))?;
    let links = v["board"]["links"]["items"].as_array().unwrap();
    let rm_link = links
        .iter()
        .find(|item| item["button"]["action"] == "remove_session")
        .expect("Remove session link present in board More section");
    assert_eq!(rm_link["icon"], "trash");
    assert_eq!(rm_link["button"]["danger"], true);
    assert_eq!(rm_link["button"]["session"], "s2");
    assert_eq!(rm_link["button"]["book"], "a");
    assert_eq!(rm_link["button"]["ms"], 120_000);
    assert_eq!(rm_link["button"]["units"], 9_000);

    // Also present in detail rows.
    assert!(
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["buttons"].as_array().into_iter().flatten())
            .any(|b| b["action"] == "remove_session" && b["session"] == "s2")
    );

    // Erase s2 and reconcile native rows without s2 (keeping s1 and s3).
    m.db.apply(json!({"op": "erase", "session": "s2"}))?;
    let kept_sessions: Vec<Value> = m.rows["a"]
        .iter()
        .filter(|r| r["session"] != "s2")
        .cloned()
        .collect();
    let mut days = Map::<i64, [i64; 4]>::new();
    for r in &kept_sessions {
        let d = days.entry(r["day"].as_i64().unwrap()).or_default();
        for (i, k) in ["ms", "listening", "units", "heard"].iter().enumerate() {
            d[i] += r[k].as_i64().unwrap();
        }
    }
    let mut all = kept_sessions;
    for (day, v) in days {
        all.push(json!({"day": day, "ms": v[0], "listening": v[1], "units": v[2], "heard": v[3]}));
    }
    m.db.apply(json!({"op": "native", "book": "a", "lang": "zh", "rows": all}))?;

    // Verify s2 no longer exists in Pace, Lookups, or Day views, while s1 and s3 remain.
    let pace = m.page(&s, DAY + 4, "Pace", json!({"list": "All"}))?;
    let pace_str = pace.to_string();
    assert!(pace_str.contains("\"s1\""));
    assert!(pace_str.contains("\"s3\""));
    assert!(!pace_str.contains("\"s2\""));

    let day2 = m.page(&s, DAY + 4, "Calendar", json!({"day": DAY + 2}))?;
    assert!(!day2.to_string().contains("\"s2\""));
    Ok(())
}

use super::*;
use crate::stats::{format_ymd, parse_ymd};
fn db() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
}
#[path = "planner_tests.rs"]
mod planner_tests;
fn request(day: i32, known: Option<i64>) -> Value {
    json!({"op":"goals","lang":"zh","today":day,"clock":{"at":day as i64*86400000+1},"known":known})
}
fn create(day: i32, metric: &str, target: i64, due: i32) -> Value {
    let mut v = request(day, Some(4900));
    v["action"] = json!("create");
    v["draft"] = json!({"metric":metric,"target":target,"start":format_ymd(day),"deadline":format_ymd(due),"scope":"language","books":[]});
    v
}
fn action(day: i32, id: &Value, act: &str) -> Value {
    let mut v = request(day, Some(4900));
    v["action"] = json!(act);
    v["id"] = id.clone();
    v
}
fn transfer(from: &mut Store, to: &mut Store) -> Result<()> {
    let mut cursor = 0;
    loop {
        let p = from.apply(json!({"op":"page","cursor":cursor,"category":1}))?;
        if p["done"] == true {
            return Ok(());
        }
        cursor = p["cursor"].as_i64().unwrap();
        for _ in 0..2 {
            to.apply(json!({"op":"receive","category":1,"chunk":p}))?;
        }
    }
}

#[test]
fn goal_checkpoint_restart_offline_sync_and_promotion() -> Result<()> {
    let day = parse_ymd("2028-02-28").unwrap();
    let mut a = db();
    let mut b = db();
    let mut ids = Vec::new();
    for (n, deadline) in [(5000, day + 1), (5500, day + 2), (6000, day + 8)] {
        let view = a.apply(create(day, "Vocabulary", n, deadline))?;
        ids.push(
            view["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["definition"]["target"] == n)
                .unwrap()["id"]
                .clone(),
        );
    }
    let view = a.apply(create(day, "Volume", 100000, day + 31))?;
    assert_eq!(view["selected"], ids[0]);
    let read = view["rows"][3]["id"].clone();
    assert_eq!(a.apply(action(day, &read, "pin"))?["selected"], read);
    transfer(&mut a, &mut b)?;
    for (s, when) in [(&mut a, day), (&mut b, day + 1)] {
        let v = s.apply(request(when, Some(5001)))?;
        assert!(
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["banner"] == true)
        );
        s.apply(request(day + 2, Some(5100)))?;
    }
    transfer(&mut a, &mut b)?;
    transfer(&mut b, &mut a)?;
    for s in [&mut a, &mut b] {
        let v = s.apply(request(day + 3, Some(4850)))?;
        let row = |i: usize| {
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == ids[i])
                .unwrap()
        };
        assert_eq!(row(0)["evaluation"]["outcome"]["crossed"], day);
        assert_eq!(row(0)["evaluation"]["timing"], "early");
        assert_eq!(row(1)["status"], "Missed");
        assert_eq!(row(1)["evaluation"]["variance"], -400);
        assert_eq!(
            s.apply(action(day + 3, &read, "unpin"))?["selected"],
            ids[2]
        );
        s.apply(action(day + 3, &ids[0], "ack"))?;
        let v = s.apply(request(day + 4, Some(5501)))?;
        let late = v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == ids[1])
            .unwrap();
        assert_eq!(late["evaluation"]["timing"], "late");
        assert_eq!(late["evaluation"]["outcome"]["deadline_value"], 5100);
    }
    let path = std::env::temp_dir().join(format!("target-{}", meta(&a.0, "device")?));
    a.backup(&path)?;
    {
        let mut reopened = Store::open(&path)?;
        let v = reopened.apply(request(day + 5, Some(4700)))?;
        assert_eq!(
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["status"] == "Completed")
                .count(),
            2
        );
        assert_eq!(
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == ids[0])
                .unwrap()["banner"],
            false
        );
    }
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn goal_stock_chart_preview_and_seen_receipt() -> Result<()> {
    let mut store = db();
    let first = store.apply(create(20000, "Vocabulary", 5500, 20030))?;
    let id = first["selected"].clone();
    let mut preview = create(20001, "Vocabulary", 5001, 20030);
    preview["action"] = json!("preview");
    preview["known"] = json!(9999);
    store.apply(preview)?;
    assert_eq!(meta(&store.0, "stock:zh:20001")?, "");
    let v = store.apply(request(20002, Some(5010)))?;
    let chart = &v["rows"][0]["plot"];
    assert_eq!(chart["range"], "4,840–5,500 words");
    for line in chart["lines"].as_array().unwrap() {
        for p in [&line[1], &line[2]] {
            assert!(
                p.as_array()
                    .unwrap()
                    .iter()
                    .all(|n| (0.0..=1.0).contains(&n.as_f64().unwrap()))
            );
        }
    }
    assert_eq!(
        store.apply(request(20003, Some(5500)))?["rows"][0]["banner"],
        true
    );
    store.apply(json!({"op":"goal_seen","id":id}))?;
    assert_eq!(
        store.apply(request(20004, Some(5501)))?["rows"][0]["banner"],
        false
    );
    Ok(())
}

#[test]
fn goal_validation_deadline_and_no_data() -> Result<()> {
    let mut s = db();
    let day = parse_ymd("2028-02-29").unwrap();
    for (k, v) in [
        ("start", json!("2027-02-29")),
        ("deadline", json!("2028-02-28")),
        ("target", json!(0)),
        ("scope", json!("book")),
    ] {
        let mut q = create(day, "Volume", 300, day);
        q["draft"][k] = v;
        assert!(s.apply(q).is_err())
    }
    let v = s.apply(create(day, "Vocabulary", 5000, day))?;
    let eval = &v["rows"][0]["evaluation"];
    assert_eq!(eval["required"], 100.);
    assert!(eval["eta"].is_null());
    assert_eq!(
        s.apply(request(day, Some(5000)))?["rows"][0]["evaluation"]["timing"],
        "on time"
    );
    let mut b = db();
    let mut q = create(day, "Vocabulary", 5000, day);
    q["known"] = Value::Null;
    b.apply(q)?;
    assert_eq!(
        b.apply(request(day + 1, None))?["rows"][0]["status"],
        "Awaiting data"
    );
    Ok(())
}
#[test]
fn goal_period_eligible_days_speed_registry_and_lifecycle() -> Result<()> {
    let mut a = db();
    let day = 20000;
    let rows: Vec<_> = (day - 9..=day + 4)
        .filter(|n| n % 2 == 0)
        .map(|d| json!({"day":d,"units":100,"ms":60000,"listening":120000}))
        .collect();
    a.apply(json!({"op":"native","lang":"zh","book":"a","rows":rows}))?;
    let v = a.apply(create(day, "Volume", 500, day + 3))?;
    let id = v["selected"].clone();
    let eval = &v["rows"][0]["evaluation"];
    assert_eq!(eval["value"], 100);
    assert_eq!(eval["delta"], 100);
    assert_eq!(v["rows"][0]["baseline"], 0);
    let mut lifetime = create(day, "Volume", 800, day + 4);
    lifetime["draft"]["lifetime"] = json!(true);
    lifetime["action"] = json!("preview");
    let preview = a.apply(lifetime)?;
    assert_eq!(preview["preview"]["value"], 500);
    assert_eq!(preview["preview"]["delta"], 100);
    assert_eq!(eval["required"], 100.);
    assert_eq!(eval["minutes"], 1);
    assert!(eval["eta"].is_number());
    assert_eq!(eval["samples"], 9);
    assert_eq!(
        v["metrics"].as_array().unwrap().len(),
        crate::progress::MetricId::GOALS.len()
    );
    // Korean is not written with characters, so no goal counts them.
    let mut korean = request(day, None);
    korean["lang"] = json!("ko");
    let korean = a.apply(korean)?;
    assert_eq!(
        korean["metrics"].as_array().unwrap().len(),
        crate::progress::MetricId::GOALS.len() - 1
    );
    a.apply(action(day + 1, &id, "pause"))?;
    let resumed = a.apply(action(day + 3, &id, "resume"))?;
    assert_eq!(resumed["rows"][0]["evaluation"]["value"], 100);
    let mut edit = create(day, "Volume", 800, day + 8);
    edit["action"] = json!("edit");
    edit["today"] = json!(day + 3);
    edit["effective"] = json!(format_ymd(day + 4));
    edit["id"] = id.clone();
    assert_eq!(a.apply(edit)?["rows"][0]["definition"]["target"], 500);
    assert_eq!(
        a.apply(request(day + 4, None))?["rows"][0]["definition"]["target"],
        800
    );
    assert_eq!(
        a.apply(action(day + 4, &id, "archive"))?["rows"][0]["status"],
        "Archived"
    );
    a.apply(action(day + 4, &id, "restore"))?;
    assert_eq!(
        a.apply(action(day + 4, &id, "duplicate"))?["rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let mut delete = action(day + 4, &id, "delete");
    assert!(a.apply(delete.clone()).is_err());
    delete["confirm"] = json!(true);
    assert_eq!(a.apply(delete)?["rows"].as_array().unwrap().len(), 1);
    let mut b = db();
    transfer(&mut a, &mut b)?;
    assert_eq!(
        b.apply(request(day + 4, None))?["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    Ok(())
}
#[test]
fn goal_scoped_metrics_rekey_and_distinct_finishes() -> Result<()> {
    let mut s = db();
    let day = 20000;
    s.apply(json!({"op":"alias","old":"before","book":"a"}))?;
    for id in ["a", "b"] {
        s.apply(json!({"op":"native","lang":"zh","book":id,"rows":[{"day":day,"ms":90000,"listening":120000,"units":20}]}))?;
    }
    for (metric, scope, n) in [
        ("Reading", "book", 1),
        ("Listening", "language", 4),
        ("ActiveDays", "language", 1),
        ("Finished", "language", 1),
        ("Book", "book", 1),
        ("Series", "series", 1),
    ] {
        let mut q = create(day, metric, 50, day + 80);
        q["action"] = json!("preview");
        q["draft"]["scope"] = json!(scope);
        q["draft"]["books"] = match scope {
            "book" => json!(["before"]),
            "series" => json!(["a", "b"]),
            _ => json!([]),
        };
        q["catalog"] = json!([{"id":"a","finished":day},{"id":"before","finished":day},{"id":"b"}]);
        assert_eq!(s.apply(q)?["preview"]["value"], n, "{metric}");
    }
    Ok(())
}
#[test]
fn progress_mature_and_net_growth_goals_use_distinct_evidence() -> Result<()> {
    let mut store = db();
    for (day, status) in [
        (20000, "Learning"),
        (20001, "Young"),
        (20002, "Mature"),
        (20003, "Learning"),
    ] {
        store.apply(json!({"op":"scan","lang":"zh","source":"anki:test","clock":{"at":i64::from(day)*86400000},"groups":[{"status":status,"words":["雪"]}]}))?;
    }
    for (metric, expected) in [("MatureWords", 1), ("NetGrowth", 1)] {
        let mut cmd = create(20002, metric, 5, 20030);
        cmd["draft"]["start"] = json!(format_ymd(20000));
        cmd["action"] = json!("preview");
        let p = store.apply(cmd.clone())?;
        assert_eq!(p["preview"]["value"], expected, "{metric} {p}");
        cmd["today"] = json!(20003);
        cmd["clock"]["at"] = json!(20003_i64 * 86400000);
        assert_eq!(store.apply(cmd)?["preview"]["value"], 0);
    }
    Ok(())
}

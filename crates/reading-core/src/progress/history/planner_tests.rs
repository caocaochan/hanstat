use super::*;
use crate::progress::schedule::{Cycle, Plan};
fn day(s: &str) -> i32 {
    parse_ymd(s).unwrap()
}
fn draft(d: i32, metric: &str, n: i64, options: Value) -> Value {
    let mut v = create(d, metric, n, d + 29);
    v["draft"]["options"] = options;
    v
}
fn row<'a>(v: &'a Value, id: &Value) -> &'a Value {
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| &r["id"] == id)
        .unwrap()
}

#[test]
fn planner_calendar_ranges_and_travel() {
    let start = day("2019-01-01");
    for (cycle, at, a, b) in [
        (Cycle::Month, "2028-02-28", "2028-02-01", "2028-02-29"),
        (Cycle::Month, "2027-02-09", "2027-02-01", "2027-02-28"),
        (Cycle::Quarter, "2028-12-01", "2028-10-01", "2028-12-31"),
        (Cycle::Year, "2028-02-29", "2028-01-01", "2028-12-31"),
        (Cycle::Week, "2028-02-29", "2028-02-27", "2028-03-04"),
        (Cycle::Rolling, "2028-03-03", "2028-02-26", "2028-03-03"),
        (Cycle::Day, "2028-03-03", "2028-03-03", "2028-03-03"),
    ] {
        let p = Plan {
            cycle,
            monday_offset: 6,
            ..Plan::default()
        };
        assert_eq!(p.bounds(start, day(at)), (day(a), day(b)));
        assert_eq!(p.range(start, day(at), day(at)).count(), 1);
    }
    let p = Plan {
        cycle: Cycle::Fixed,
        length: 10,
        ..Plan::default()
    };
    assert_eq!(p.bounds(100, 135), (130, 139));
    let p = Plan {
        cycle: Cycle::Day,
        ..Plan::default()
    };
    let local = |utc: i64, offset: i64| ((utc + offset * 3600 - 4 * 3600).div_euclid(86400)) as i32;
    let t = 20000 * 86400i64;
    for (offset, hr) in [(-5, 9), (-4, 8), (2, 2), (9, -5)] {
        let boundary = t + hr * 3600;
        assert_eq!(p.bounds(19000, local(boundary - 1, offset)).0, 19999);
        assert_eq!(p.bounds(19000, local(boundary, offset)).0, 20000);
    }
}

#[test]
fn planner_weekly_pause_rollover_and_resume_peer() -> Result<()> {
    let mut a = db();
    let mut b = db();
    let d = day("2028-02-28");
    let opts = json!({"cycle":"Week","minimum":"300","stretch":"500","carry":"60","weights":"1,1,1,1,1,2,2","rest":"2028-03-02"});
    a.apply(json!({"op":"native","lang":"zh","book":"a","rows":[{"day":d,"ms":21000000},{"day":d+5,"ms":60000000}]}))?;
    let v = a.apply(draft(d, "Reading", 420, opts))?;
    let id = v["created"].clone();
    assert_eq!(row(&v, &id)["evaluation"]["weights"], 8.);
    let days = a.apply(draft(d, "ActiveDays", 5, json!({"cycle":"Week"})))?["created"].clone();
    a.apply(action(d + 4, &id, "pause"))?;
    let v = a.apply(request(d + 6, None))?;
    assert_eq!(row(&v, &days)["evaluation"]["value"], 2);
    assert_eq!(row(&v, &id)["evaluation"]["value"], 350);
    let next = a.apply(request(d + 7, None))?;
    let expected = &row(&next, &id)["occurrence"];
    assert_ne!(*expected, row(&v, &id)["occurrence"]);
    assert_eq!(row(&next, &id)["labels"]["target"], "480 minutes");
    transfer(&mut a, &mut b)?;
    let v = b.apply(action(d + 9, &id, "resume"))?;
    assert_eq!(&row(&v, &id)["occurrence"], expected);
    assert_eq!(row(&v, &id)["labels"]["target"], "480 minutes");
    assert_eq!(row(&v, &id)["periods"].as_array().unwrap().len(), 3);
    transfer(&mut b, &mut a)?;
    let v = a.apply(request(d + 9, None))?;
    assert_eq!(row(&v, &id)["status"], "Active");
    assert_eq!(row(&v, &id)["labels"]["target"], "480 minutes");
    assert!(
        a.apply(draft(d, "ActiveDays", 8, json!({"cycle":"Week"})))
            .is_err()
    );
    Ok(())
}
#[test]
fn planner_chain_crossing_and_edit() -> Result<()> {
    let mut s = db();
    let d = 20000;
    let mut cmd = draft(
        d,
        "Vocabulary",
        6000,
        json!({"steps":"5000@2024-10-09, 5500@2024-10-16"}),
    );
    let v = s.apply(cmd.clone())?;
    let id = v["created"].clone();
    assert!(row(&v, &id)["evaluation"]["required"].as_f64().unwrap() > 40.);
    let v = s.apply(request(d + 1, Some(5600)))?;
    assert_eq!(row(&v, &id)["receipts"].as_array().unwrap().len(), 2);
    s.apply(json!({"op":"goal_seen","receipts":row(&v,&id)["receipts"]}))?;
    cmd["action"] = json!("edit");
    cmd["id"] = id.clone();
    cmd["effective"] = json!(format_ymd(d + 2));
    cmd["today"] = json!(d + 2);
    cmd["known"] = json!(5600);
    cmd["draft"]["options"] = json!({"count":"2"});
    let v = s.apply(cmd)?;
    let r = row(&v, &id);
    assert_eq!(
        r["definition"]["plan"]["steps"].as_array().unwrap().len(),
        4
    );
    assert_eq!(r["banner"], false);
    assert_eq!(r["labels"]["target"], "5,800 words");
    let mut peer = db();
    transfer(&mut s, &mut peer)?;
    let v = peer.apply(request(d + 3, Some(6100)))?;
    assert_eq!(row(&v, &id)["status"], "Completed");
    assert_eq!(row(&v, &id)["receipts"].as_array().unwrap().len(), 4);
    assert!(
        s.apply(draft(
            d,
            "Vocabulary",
            6000,
            json!({"steps":"5300@2024-10-08,5100@2024-10-09"})
        ))
        .is_err()
    );
    Ok(())
}
#[test]
fn planner_objectives_and_annual_template() -> Result<()> {
    let mut s = db();
    let d = 20000;
    let x = s.apply(create(d, "Vocabulary", 4500, d + 5))?["created"].clone();
    let y = s.apply(create(d, "Volume", 1000, d + 8))?["created"].clone();
    let make = |a: &Value, b: &Value| {
        draft(
            d,
            "Combined",
            100,
            json!({"name":"Both","members":[{"id":a,"weight":"3"},{"id":b}]}),
        )
    };
    let v = s.apply(make(&x, &y))?;
    let id = v["created"].clone();
    assert_eq!(row(&v, &id)["evaluation"]["value"], 75);
    assert_eq!(row(&v, &id)["status"], "Active");
    assert!(s.apply(make(&x, &x)).is_err());
    assert!(s.apply(make(&id, &y)).is_err());
    assert_eq!(
        row(&s.apply(action(d, &y, "pause"))?, &id)["status"],
        "Paused"
    );
    assert_eq!(
        row(&s.apply(action(d, &y, "archive"))?, &id)["status"],
        "Awaiting data"
    );
    let mut cmd = request(d, None);
    cmd["action"] = json!("annual");
    let state = s.apply(cmd)?;
    assert_eq!(
        row(&state, &state["created"])["children"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    Ok(())
}
#[test]
fn planner_snapshot_simulation_is_read_only() -> Result<()> {
    let mut s = db();
    let d = 20000;
    let snap = s.apply(request(d, None))?["snapshot"].clone();
    let changes = s.0.total_changes();
    let mut cmd = request(d, None);
    cmd["snapshot"] = snap;
    cmd["action"] = json!("simulate");
    cmd["scenario"] = json!({"minutes":"25","days":"7","target":"70000","speed":"200","deadline":format_ymd(d+13)});
    let r = s.apply(cmd.clone())?;
    assert_eq!(r["required"], 5000.);
    assert_eq!(r["minutes"], 25.);
    cmd["scenario"]["rest"] = json!("2024-10-06..2024-10-09");
    let r = s.apply(cmd.clone())?;
    assert_eq!(r["required"], 7000.);
    assert_eq!(s.0.total_changes(), changes);
    cmd["action"] = json!("create");
    cmd["draft"] = r["draft"].clone();
    let state = s.apply(cmd)?;
    assert_eq!(state["rows"][0]["evaluation"]["required"], 7000.);
    assert_eq!(state["rows"][0]["evaluation"]["minutes"], 35);
    Ok(())
}
#[test]
fn planner_speed_uses_the_same_days_and_rescheduling_is_explicit() -> Result<()> {
    let mut store = db();
    let d = 20000;
    store.apply(json!({"op":"native","lang":"zh","book":"a","rows":[
        {"day":d-29,"ms":60000,"units":50000},{"day":d-2,"ms":60000,"units":0},{"day":d-1,"ms":60000,"units":400}]}))?;
    let mut v = draft(d, "Volume", 70000, json!({}));
    v["draft"]["deadline"] = json!(format_ymd(d + 13));
    let state = store.apply(v.clone())?;
    assert_eq!(state["rows"][0]["evaluation"]["minutes"], 25);
    v["id"] = state["created"].clone();
    v["action"] = json!("preview");
    v["draft"]["options"]["rest"] = json!("2024-10-06..2024-10-09");
    let preview = store.apply(v.clone())?;
    assert_eq!(preview["preview"]["minutes"], 35);
    assert_eq!(preview["rows"][0]["evaluation"]["minutes"], 25);
    assert!(
        preview["preview"]["notes"][0]
            .as_str()
            .unwrap()
            .contains("5000 → 7000")
    );
    v["action"] = json!("simulate");
    v["snapshot"] = state["snapshot"].clone();
    v["scenario"] = json!({"days":"7","deadline":format_ymd(d+13),"target":"70000"});
    assert_eq!(store.apply(v)?["minutes"], 25.);
    Ok(())
}
#[test]
fn planner_rollover_expires_and_fully_paused_period_is_exempt() -> Result<()> {
    let mut store = db();
    let d = day("2028-02-28");
    let v = store.apply(draft(
        d,
        "Reading",
        420,
        json!({"cycle":"Week","carry":"60"}),
    ))?;
    let id = v["created"].clone();
    store
        .apply(json!({"op":"native","lang":"zh","book":"a","rows":[{"day":d+7,"ms":27000000}]}))?;
    let week2 = store.apply(request(d + 8, None))?;
    assert_eq!(row(&week2, &id)["status"], "Active");
    assert_eq!(row(&week2, &id)["evaluation"]["remaining"], 30);
    let week3 = store.apply(action(d + 14, &id, "pause"))?;
    assert_eq!(row(&week3, &id)["labels"]["target"], "420 minutes");
    let week4 = store.apply(action(d + 21, &id, "resume"))?;
    assert_eq!(row(&week4, &id)["labels"]["target"], "420 minutes");
    Ok(())
}
#[test]
fn planner_required_late_member_never_compensated() -> Result<()> {
    let mut s = db();
    let d = 20000;
    let x = s.apply(create(d, "Vocabulary", 4500, d))?["created"].clone();
    let y = s.apply(create(d, "Volume", 1000, d))?["created"].clone();
    let combo = s.apply(draft(
        d,
        "Combined",
        100,
        json!({"name":"Both","members":[{"id":x},{"id":y}]}),
    ))?;
    let id = combo["created"].clone();
    let v = s.apply(request(d + 1, Some(20000)))?;
    assert_eq!(row(&v, &id)["status"], "Missed");
    assert_eq!(row(&v, &id)["evaluation"]["value"], 50);
    s.apply(
        json!({"op":"native","lang":"zh","book":"b","rows":[{"day":d+1,"ms":60000,"units":2000}]}),
    )?;
    let v = s.apply(request(d + 1, Some(20000)))?;
    assert_eq!(row(&v, &id)["status"], "Missed");
    assert_ne!(row(&v, &id)["evaluation"]["value"], 100);
    Ok(())
}
#[test]
fn planner_partial_week_warns_without_extending_the_period() -> Result<()> {
    let mut s = db();
    let d = day("2026-12-20");
    let rows = (d - 7..d)
        .map(|day| json!({"day":day,"units":30,"ms":60000}))
        .collect::<Vec<_>>();
    s.apply(json!({"op":"native","lang":"zh","book":"a","rows":rows}))?;
    let v = s.apply(draft(d, "Volume", 70000, json!({"cycle":"Week"})))?;
    let r = &v["rows"][0];
    assert!(r["description"].as_str().unwrap().contains("24 hours"));
    // The eighth observed study day (today) has no activity yet.
    assert_eq!(r["evaluation"]["rate"], 26.25);
    assert!(r["notes"].to_string().contains("aim for 26"));
    assert!(r["evaluation"]["eta"].is_null());
    assert_eq!(r["definition"]["target"], 70000);
    assert_eq!(r["periods"][0]["end"], "2026-12-20");
    assert_eq!(r["periods"][1]["start"], "2026-12-21");
    Ok(())
}

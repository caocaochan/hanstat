use super::*;
use crate::progress::schedule::Cycle;

pub(super) fn check(
    d: &GoalDefinition,
    states: &BTreeMap<String, State>,
    today: i32,
) -> Result<()> {
    for (id, _) in &d.plan.members {
        let member = states
            .get(id)
            .filter(|s| !s.deleted)
            .and_then(|s| s.current(today))
            .ok_or("Select existing goals in this language.")?;
        if member.definition.metric == MetricId::Combined || member.definition.lang != d.lang {
            return Err("Objectives can contain individual goals in one language only.".into());
        }
    }
    Ok(())
}

pub(super) fn combine(view: &mut planning::View, rows: &BTreeMap<String, Value>, today: i32) {
    let r = &view.revision;
    let d = &r.definition;
    let mut total = 0.;
    let mut weight = 0.;
    let mut missing = false;
    let mut paused = false;
    let mut missed = false;
    let mut complete = true;
    let mut last = d.start;
    view.notes.clear();
    let mut required = 0;
    for (id, w) in &d.plan.members {
        let value = rows.get(id).unwrap_or(&Value::Null);
        let status = value["status"].as_str().unwrap_or("Unavailable");
        let done = status == "Completed";
        complete &= done;
        required += usize::from(done);
        missing |= matches!(status, "Unavailable" | "Archived" | "Awaiting data");
        paused |= status == "Paused";
        missed |= status == "Missed" || value["evaluation"]["timing"] == "late";
        if let Some(day) = value["evaluation"]["outcome"]["crossed"].as_i64() {
            last = last.max(day as i32)
        }
        let fraction = if done {
            1.
        } else {
            value["labels"]["fraction"]
                .as_f64()
                .unwrap_or(0.)
                .clamp(0., 1.)
        };
        total += fraction * (*w as f64);
        weight += *w as f64;
        let title = value["title"].as_str().unwrap_or("Unavailable member");
        let headline = value["labels"]["headline"].as_str().unwrap_or("—");
        view.children.push(json!({"id":id,"aim":value["aim"],"value":value["card"]["value"],"left":value["card"]["short"],"title":title,"status":status,"headline":headline,"weight":w,"fraction":fraction}));
        view.notes
            .push(format!("{title} · {headline} · {status} · weight {w}"));
    }
    let eval = &mut view.eval;
    let score = if complete && !missed {
        100
    } else {
        ((100. * total / weight).floor() as i64).min(99)
    };
    eval.value = Some(score);
    eval.remaining = Some(100 - score);
    eval.points = vec![(today, score)];
    eval.status = if eval.status == "Paused" || paused {
        "Paused"
    } else if missing {
        "Awaiting data"
    } else if missed {
        "Missed"
    } else if today < d.start {
        "Upcoming"
    } else if complete {
        "Completed"
    } else {
        "Active"
    };
    if eval.status == "Completed" {
        eval.outcome.crossed = Some(last)
    } else {
        eval.outcome.crossed = None
    }
    view.receipts.clear();
    view.notes.insert(
        0,
        format!(
            "{required} / {} required goals complete · {}",
            d.plan.members.len(),
            eval.status
        ),
    );
}

/// The outer command owns one SQLite transaction. Failure creating any member
/// rolls back the full annual template, including journal entries.
pub(super) fn annual(
    c: &Connection,
    v: &Value,
    today: i32,
    shelf: Option<&shelf::Shelf>,
) -> Result<Value> {
    let year = crate::stats::civil_from_days(today as i64).0;
    let mut members = vec![];
    for (metric, target) in [("Reading", 6000), ("ActiveDays", 200), ("Finished", 12)] {
        let mut req = v.clone();
        req["action"] = json!("create");
        req["draft"] = json!({"metric":metric,"scope":"language","books":[],"target":target,
            "start":format!("{year:04}-01-01"),"options":{"cycle":Cycle::Year}});
        let result = command(c, &req, shelf)?;
        members.push(json!({"id":result["created"],"weight":"1"}));
    }
    let mut req = v.clone();
    req["action"] = json!("create");
    req["draft"] = json!({"metric":"Combined","start":format!("{year:04}-01-01"),"books":[],"scope":"language",
        "options":{"name":"Annual language plan","cycle":"Year","members":members}});
    command(c, &req, shelf)
}

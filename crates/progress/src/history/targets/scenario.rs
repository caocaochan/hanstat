//! Scenario requests use the frozen inputs from the open Goals page.
use super::*;
use crate::schedule::weekday;
pub(super) fn snapshot(input: &Inputs, today: i32, lang: Lang) -> Value {
    let (units, ms) = input.pace(|_| true);
    json!({"today":today,"lang":lang.tag(),"units":units,"ms":ms,
        "unit":MetricId::Volume.goal(lang).unit})
}
pub(super) fn simulate(v: &Value, lang: Lang) -> Result<Value> {
    let snap = &v["snapshot"];
    if snap["lang"] != lang.tag() {
        return Err("Reopen the planner in the selected language.".into());
    }
    let start: i32 = snap["today"]
        .as_i64()
        .ok_or("Missing snapshot")?
        .try_into()?;
    let o = &v["scenario"];
    let minutes = options::number(o, "minutes", 30)?;
    let days = options::number(o, "days", 5)?;
    let target = options::number(o, "target", 70000)?;
    let end = date(required(o, "deadline")?)?;
    let units = snap["units"].as_f64().unwrap_or_default();
    let ms = snap["ms"].as_f64().unwrap_or_default();
    let speed = if options::field(o, "speed").is_empty() && ms > 0. && units > 0. {
        units * 60000. / ms
    } else {
        options::number(o, "speed", 200)? as f64
    };
    if !(1..=1440).contains(&minutes)
        || !(1..=7).contains(&days)
        || !(1..=1_000_000_000_000).contains(&target)
        || !(0.01..=1000000.).contains(&speed)
        || !(-25567..=2932896).contains(&start)
        || end < start
        || end - start >= 36600
    {
        return Err(
            "Check positive minutes, speed, target, 1–7 days and a deadline within 100 years."
                .into(),
        );
    }
    let mut p = options::parse(o)?;
    for i in 0..7 {
        p.weights[weekday(start + i)] = u8::from((i as i64) < days);
    }
    let eligible = (start..=end).filter(|&day| p.weight(day, &[]) > 0.).count();
    if eligible == 0 {
        return Err("No eligible days before the deadline.".into());
    }
    let need = target as f64 / eligible as f64;
    let proposed = minutes as f64 * speed * eligible as f64;
    let actual = units / 28. * (end - start + 1) as f64;
    let max = actual.max(proposed).max(target as f64);
    let mut lines = vec![
        json!([0, [0., 1.], [1., 1. - actual / max]]),
        json!([3, [0., 1.], [1., 1. - target as f64 / max]]),
    ];
    let span = end - start + 1;
    let mut count = 0;
    let mut last = [0., 1.];
    for day in start..=end {
        count += usize::from(p.weight(day, &[]) > 0.);
        if (day - start + 1) % ((span + 119) / 120) == 0 || day == end {
            let next = [
                (day - start + 1) as f64 / span as f64,
                1. - minutes as f64 * speed * count as f64 / max,
            ];
            lines.push(json!([2, last, next]));
            last = next;
        }
    }
    let unit = MetricId::Volume.goal(lang).unit;
    let source = if !options::field(o, "speed").is_empty() {
        "manual"
    } else if units > 0. && ms > 0. {
        "measured"
    } else {
        "example"
    };
    let detail = format!(
        "{eligible} eligible days · {:.0} {unit}/day · {:.0} min/day required",
        need.ceil(),
        (need / speed).ceil()
    );
    let mut notes = vec![
        detail.clone(),
        format!(
            "Usual {:.0} · proposed {:.0} · target {target} {unit}",
            actual, proposed
        ),
        format!(
            "28-day average · {speed:.1} {unit}/min ({source}) · first {days} days of each week from start"
        ),
    ];
    if need / speed > 1440. {
        notes.insert(0,format!("More than 24 hours per eligible day. At {minutes} min/day, try {:.0} {unit} or extend the deadline.",proposed.floor()));
    }
    Ok(
        json!({"required":need,"minutes":(need/speed).ceil(),"notes":notes,"description":detail,"labels":{"headline":"What if","forecast":""},
        "plot":{"lines":lines,"dots":[],"start":format_ymd(start),"end":format_ymd(end),"range":format!("0–{:.0} {unit}",max),"today":0,"series":13,
            "ticks":["0",format!("{:.0}",max/3.),format!("{:.0}",max*2./3.),format!("{:.0}",max)],"unit":unit,
            "labels":["Usual","","Proposed","Required","","","","",""]},
        "draft":{"metric":"Volume","scope":"language","books":[],"target":target,"start":format_ymd(start),"deadline":format_ymd(end),
            "options":{"speed":o["speed"],"weights":p.weights.map(|w|w.to_string()).join(","),"rest":o["rest"]}}}),
    )
}

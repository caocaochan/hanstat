//! Both clients receive the same normalized plot coordinates and accessible labels.
use super::*;
use crate::goals::*;
use hanstat_stats::stats::{format_int_commas as count, format_ymd};

fn share(d: &GoalDefinition, v: i64) -> f64 {
    if d.metric.decreasing() {
        d.target as f64 / v.max(1) as f64
    } else {
        v as f64 / d.target as f64
    }
}
fn signed_count(n: i64) -> String {
    if n < 0 {
        format!("-{}", count(n.unsigned_abs()))
    } else {
        count(n as u64)
    }
}
pub(super) fn labels(d: &GoalDefinition, e: &Evaluation) -> Value {
    let value = e.value.map(signed_count).unwrap_or_else(|| "—".into());
    let percent = e
        .value
        .map(|v| format!("{:.0}%", (100. * share(d, v)).max(0.)))
        .unwrap_or_else(|| "—".into());
    let target = count(d.target as u64);
    let mut detail = match e.recent {
        Some(n) => format!("{n:+} in 7 days"),
        None => "No recent sample".into(),
    };
    if let Some(n) = e.delta.filter(|_| d.lifetime || d.metric.stock()) {
        detail += &format!(" · {n:+} since start")
    }
    if let (Some(a), Some(p)) = (e.value, e.planned) {
        detail += &format!(" · {:+.0} vs plan", a as f64 - p)
    }
    let forecast = if d.metric.ratio() {
        "No forecast for a rate".into()
    } else if !e.basis.is_empty() {
        match e.eta {
            Some(_) => e.basis.clone(),
            None => format!(
                "Not reached within 5 years at your current habits · {}",
                e.basis
            ),
        }
    } else if let Some(rate) = e.rate {
        format!(
            "{rate:.1} {}/day · {} observed days in 28",
            e.unit, e.samples
        )
    } else {
        format!(
            "No estimate · {} observed days in 28 · need 7 and positive growth",
            e.samples
        )
    };
    let mut deadline = if let Some(day) = d.deadline {
        format!("Due {}", format_ymd(day))
    } else {
        "No deadline".into()
    };
    if let Some(value) = e.outcome.deadline_value {
        deadline += &format!(
            " · {} at close ({:+})",
            signed_count(value),
            value - d.target
        )
    }
    // A share above 100% says nothing about a limit.
    let headline = if !d.metric.decreasing() {
        format!("{value} / {target} {} · {percent}", e.unit)
    } else if e.value.is_some_and(|v| v <= d.target) {
        format!("{value} / at most {target} {} · within", e.unit)
    } else {
        format!("{value} / at most {target} {} · {percent}", e.unit)
    };
    json!({"headline":headline,"detail":detail,"forecast":forecast,
        "deadline":deadline,"fraction":e.value.map_or(0.,|v|share(d,v)).clamp(0.,1.),
        "target":format!("{target} {}",e.unit)})
}
pub(super) fn plot(
    r: &Revision,
    e: &Evaluation,
    today: i32,
    steps: &[(i32, i64, Outcome)],
    pauses: &[(i32, Option<i32>)],
) -> Value {
    let d = &r.definition;
    let start = e
        .points
        .first()
        .map_or(d.start, |p| p.0)
        .min(today)
        .min(d.start);
    let end = d
        .deadline
        .into_iter()
        .chain(steps.iter().map(|s| s.0))
        .chain(e.eta)
        .chain([today, d.start])
        .max()
        .unwrap()
        .max(start + 1);
    let base = if d.lifetime || d.metric.stock() {
        r.baseline
            .or_else(|| e.points.first().map(|p| p.1))
            .unwrap_or(0)
    } else {
        0
    };
    let max = e
        .points
        .iter()
        .map(|p| p.1)
        .chain(steps.iter().filter_map(|s| s.2.deadline_value))
        .chain(steps.iter().map(|s| s.1))
        .chain([
            d.target,
            base,
            e.value.unwrap_or_default(),
            e.outcome.deadline_value.unwrap_or_default(),
        ])
        .max()
        .unwrap()
        .max(1);
    let x = |n: i32| ((n - start) as f64 / (end - start) as f64).clamp(0., 1.);
    // Stock milestones often start close to the target. Leave some headroom
    // below the smallest observation and tell the reader the visible range.
    let low = e
        .points
        .iter()
        .map(|p| p.1)
        .chain(steps.iter().map(|s| s.1))
        .chain(steps.iter().filter_map(|s| s.2.deadline_value))
        .chain([base, d.target])
        .chain(e.value)
        .chain(e.outcome.deadline_value)
        .min()
        .unwrap();
    let floor = if low == max {
        0.min(low)
    } else if low < 0 {
        low - (max - low) / 10
    } else {
        (low - (max - low) / 10).max(0)
    };
    let y = |n: i64| 1. - (n - floor) as f64 / (max - floor) as f64;
    let mut lines = vec![];
    let mut dots = vec![];
    let mut line = |kind: u8, a, b| lines.push(json!([kind, a, b]));
    let pt = |day, n| [x(day), y(n)];
    line(4, pt(start, d.target), pt(end, d.target));
    if let Some(day) = d.deadline {
        line(5, pt(day, floor), pt(day, max));
        if steps.is_empty() {
            let weight = |n| d.plan.weight(n, pauses);
            let sum = (d.start..=day).map(weight).sum::<f64>();
            if sum > 0. {
                let mut a = pt(d.start, base);
                let mut used = 0.;
                let stride = 1 + (day - d.start) / 120;
                for n in d.start..=day {
                    used += weight(n);
                    if n == day || (n - d.start + 1) % stride == 0 {
                        let b = [
                            if day == d.start {
                                x(day)
                            } else {
                                x(d.start)
                                    + (x(day) - x(d.start)) * f64::from(n - d.start + 1)
                                        / f64::from(day - d.start + 1)
                            },
                            y(base) + (y(d.target) - y(base)) * used / sum,
                        ];
                        line(3, a, b);
                        a = b;
                    }
                }
            }
        }
        let missed = |v: &i64| {
            if d.metric.decreasing() {
                *v > d.target
            } else {
                *v < d.target
            }
        };
        if let Some(n) = e.outcome.deadline_value.filter(missed) {
            dots.push(json!([6, pt(day, n)]))
        }
    }
    if e.path.len() > 1 {
        let shown = e.path.iter().filter(|p| p.0 <= end).collect::<Vec<_>>();
        let step = shown.len().div_ceil(60).max(1);
        let mut a = None;
        for (i, p) in shown.iter().enumerate() {
            if i % step == 0 || i + 1 == shown.len() {
                let b = pt(p.0, p.1.clamp(floor, max));
                if let Some(a) = a {
                    line(2, a, b)
                }
                a = Some(b)
            }
        }
    } else if let (Some(day), Some(n)) = (e.eta, e.value) {
        line(2, pt(today, n), pt(day, d.target));
    }
    for pair in e.points.windows(2) {
        let [(a, m), (b, n)] = [pair[0], pair[1]];
        let reconstructed = b - a > 1 || (!d.metric.stock() && a < r.effective);
        line(if reconstructed { 1 } else { 0 }, pt(a, m), pt(b, n));
    }
    if let Some((day, n)) = e.points.last() {
        dots.push(json!([0, pt(*day, *n)]))
    }
    if !steps.is_empty() {
        let mut prev = pt(d.start, base);
        for (day, n, o) in steps {
            line(3, prev, pt(*day, *n));
            prev = pt(*day, *n);
            dots.push(json!([
                if o.crossed.is_some() { 7 } else { 8 },
                pt(o.crossed.unwrap_or(*day), *n)
            ]));
            if let Some(value) = o.deadline_value.filter(|v| *v < *n) {
                dots.push(json!([6, pt(*day, value)]))
            }
        }
    } else if let Some(day) = e.outcome.crossed {
        dots.push(json!([7, pt(day, d.target)]))
    } else {
        dots.push(json!([
            8,
            pt(d.deadline.or(e.eta).unwrap_or(end), d.target)
        ]))
    }
    let visible = lines
        .iter()
        .chain(&dots)
        .fold(0u16, |mask, item| mask | (1 << item[0].as_u64().unwrap()));
    let ticks = (0..=3)
        .map(|k| {
            let v = floor + ((max - floor) * k + 1) / 3;
            signed_count(v)
        })
        .collect::<Vec<_>>();
    json!({"lines":lines,"dots":dots,"start":format_ymd(start),"end":format_ymd(end),"today":x(today),
        "series":visible,"ticks":ticks,"unit":e.unit,"range":format!("{}–{} {}",count(floor as u64),count(max as u64),e.unit),
        "labels":["Recorded","Reconstructed","Projection","Plan","Target","Deadline","Missed","Reached","Pending"]})
}

//! Goals as readers see them. The figures come from the evaluation next door.
use super::*;
use crate::schedule::Cycle;
use hanstat_stats::stats::format_int_commas as count;
use lexicon::board::dm;

pub(super) fn short(unit: &str) -> &str {
    match unit {
        "minutes" => "min",
        u => u,
    }
}
fn amount(n: i64, unit: &str) -> String {
    match unit {
        "%" => format!("{}%", count(n.max(0) as u64)),
        "minutes" if n >= 600 => lexicon::board::hm(n * 60_000),
        u => format!(
            "{} {}",
            count(n.max(0) as u64),
            if n == 1 {
                u.trim_end_matches('s')
            } else {
                short(u)
            }
        ),
    }
}
/// `Weekly reading`, or the name its owner gave.
pub(super) fn name(d: &GoalDefinition) -> String {
    let often = match d.plan.cycle {
        Cycle::Week => "Weekly",
        Cycle::Month => "Monthly",
        Cycle::Year => "Yearly",
        _ => "",
    };
    let what = match d.metric {
        MetricId::Reading => "reading",
        MetricId::Listening => "listening",
        MetricId::Volume => "reading volume",
        _ => "",
    };
    match (often, what) {
        _ if matches!(d.metric, MetricId::Book | MetricId::Series) && !d.label.is_empty() => {
            format!("Finish {}", d.label)
        }
        ("", _) | (_, "") => title(d),
        _ if !d.label.is_empty() => format!("{often} {what} · {}", d.label),
        _ => format!("{often} {what}"),
    }
}
pub(super) fn by(day: i32, today: i32) -> String {
    match day - today {
        0 => "today".into(),
        1 => "tomorrow".into(),
        2..=6 => lexicon::journal::weekday(day).into(),
        _ => lexicon::board::between(day, day, today),
    }
}
/// The days a goal can still be worked on. A day already used is behind,
/// except on the final day of the period for additive metrics (you can still
/// log more today).
fn left(d: &GoalDefinition, s: &State, e: &Evidence, today: i32) -> Option<usize> {
    let end = d.deadline?;
    let did_today = e.daily.get(&today).is_some_and(|n| *n > 0);
    let used = did_today
        && (d.metric == MetricId::ActiveDays || !d.metric.stock() && today < end);
    let from = today.max(d.start) + i32::from(used && today >= d.start);
    // Nobody counts the days of a decade.
    (end - from < 3660).then(|| {
        (from..=end)
            .filter(|day| d.plan.weight(*day, &s.paused) > 0.)
            .count()
    })
}
/// The goal beside the Overview and at the top of its own page.
/// `catalog` says how far a book is read.
pub(super) fn card(
    id: &str,
    v: &planning::View,
    s: &State,
    e: &Evidence,
    today: i32,
    catalog: &Value,
) -> Value {
    let d = &v.revision.definition;
    let eval = &v.eval;
    let unit = short(eval.unit);
    let n = eval.value;
    let share = n.map(|n| {
        if d.metric.decreasing() {
            d.target as f64 / n.max(1) as f64
        } else {
            n as f64 / d.target.max(1) as f64
        }
    });
    let read = match d.metric {
        MetricId::Book | MetricId::Series if !d.books.is_empty() => {
            let of = |id: &String| {
                let b = catalog.as_array()?.iter().find(|b| b["id"] == *id)?;
                if b["finished"].is_null() {
                    b["read"].as_f64()
                } else {
                    Some(1.)
                }
            };
            let all = d.books.iter().map(of).collect::<Option<Vec<_>>>();
            all.map(|v| v.iter().sum::<f64>() / v.len() as f64)
        }
        _ => None,
    };
    let share = read.or(share);
    let value = match (n, eval.unit) {
        _ if read.is_some() => format!("{:.0}% read", (read.unwrap() * 100.).floor()),
        (Some(n), "%") => format!("{n}%"),
        (Some(n), _) => format!(
            "{} / {} {unit}",
            if n < 0 {
                format!("-{}", count(n.unsigned_abs()))
            } else {
                count(n as u64)
            },
            count(d.target as u64)
        ),
        _ => format!("– / {} {unit}", count(d.target as u64)),
    };
    let rest = eval.remaining.filter(|n| *n > 0);
    let words = match (eval.outcome.crossed, rest) {
        (Some(day), _) => format!("Reached {}", by(day, today)),
        _ if eval.status == "Paused" => "Paused".into(),
        _ if n.is_none() => "Waiting for the first record".into(),
        (_, Some(n)) if d.metric.decreasing() => {
            format!("{} above the limit", amount(n, eval.unit))
        }
        (_, Some(_)) if d.metric == MetricId::Book && d.deadline.is_some_and(|x| x >= today) => {
            format!("Finish by {}", by(d.deadline.unwrap(), today))
        }
        (_, Some(n)) => match d.deadline {
            Some(day) if day < today => format!("{} short on {}", amount(n, eval.unit), dm(day)),
            Some(day) => format!("{} left by {}", amount(n, eval.unit), by(day, today)),
            None => format!("{} left", amount(n, eval.unit)),
        },
        _ => describe(eval, d, today),
    };
    let advice = match (rest, left(d, s, e, today)) {
        _ if eval.outcome.crossed.is_some() || eval.status == "Paused" => String::new(),
        _ if d.metric.ratio() || d.metric == MetricId::Combined => String::new(),
        (Some(_), Some(0)) => "No days left in this period".into(),
        (Some(n), Some(1)) => format!("{} on the last day", amount(n, eval.unit)),
        (Some(n), Some(k)) if d.metric == MetricId::ActiveDays => {
            format!("{} of the {k} days left", count(n as u64))
        }
        (Some(n), Some(k)) if n as usize >= k => {
            format!(
                "About {} on each day left",
                amount((n as f64 / k as f64).ceil() as i64, eval.unit)
            )
        }
        (Some(_), None) => eval
            .eta
            .map(|day| format!("At your usual pace, {}", by(day, today)))
            .unwrap_or_default(),
        _ => String::new(),
    };
    let need = match (rest, left(d, s, e, today)) {
        (Some(n), Some(k)) if k > 0 && !d.metric.ratio() && d.metric != MetricId::Combined => {
            let n = n as f64 / k as f64;
            match crate::goals::spaced(n) {
                Some(k) => format!("{} every {k} days", amount(1, eval.unit)),
                None => format!("{}/day", amount(n.ceil() as i64, eval.unit)),
            }
        }
        _ => String::new(),
    };
    let short = match rest {
        _ if eval.outcome.crossed.is_some() => "Reached".into(),
        Some(n) if !d.metric.decreasing() => format!("{} left", amount(n, eval.unit)),
        _ => String::new(),
    };
    json!({"need":need,"short":short,"title":name(d),"value":value,
        "percent":share.filter(|_| eval.unit != "%" && read.is_none() && !d.metric.decreasing()).map(|n| format!("{:.0}%",(n.max(0.)*100.).floor())),
        "n":share.unwrap_or(0.).clamp(0.,1.),"left":words,"advice":advice,
        "button":{"label":"View goal","patch":{"tab":"Goal detail","goal":id}}})
}

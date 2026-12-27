use super::*;
use crate::schedule::{Cycle, weekday};

pub(super) struct View {
    pub revision: Revision,
    pub eval: Evaluation,
    pub key: String,
    pub notes: Vec<String>,
    pub steps: Vec<(i32, i64, Outcome)>,
    pub receipts: Vec<(String, Outcome)>,
    pub calendar: Vec<Value>,
    pub periods: Vec<Value>,
    pub children: Vec<Value>,
}

fn evaluate(r: &Revision, s: &State, e: &Evidence, day: i32, key: &str) -> Evaluation {
    Occurrence {
        id: key,
        revision: r,
        pauses: s.paused.clone(),
        recorded: s.outcomes.get(key).cloned().unwrap_or_default(),
    }
    .evaluate(e, day)
}
fn period(r: &Revision, a: i32, b: i32) -> Revision {
    let mut next = r.clone();
    next.key = format!("{}/{}", r.key, a);
    next.definition.start = a.max(r.definition.start);
    next.definition.deadline = Some(b);
    next.effective = r.effective.max(next.definition.start);
    next
}
fn has_work(r: &Revision, s: &State) -> bool {
    let d = &r.definition;
    (d.start..=d.deadline.unwrap()).any(|day| d.plan.weight(day, &s.paused) > 0.)
}

pub(super) fn project(r: &Revision, s: &State, e: &Evidence, today: i32) -> View {
    let d = &r.definition;
    let p = &d.plan;
    let mut shown = r.clone();
    let mut notes = Vec::new();
    let mut receipts = vec![];
    let mut periods = vec![];
    let mut key = r.key.clone();
    if p.cycle != Cycle::Once {
        let (a, b) = p.bounds(d.start, today);
        shown = period(r, a, b);
        key = shown.key.clone();
        let prev = if p.cycle == Cycle::Rolling {
            b - 1
        } else {
            a - 1
        };
        if prev >= d.start && prev >= r.effective {
            let (x, y) = p.bounds(d.start, prev);
            let mut last = period(r, x, y);
            // Judge the previous crossing against its own adjusted target,
            // but never carry the previous period's carried amount again.
            if p.rollover > 0 && x > r.effective && x > d.start {
                let (u, v) = p.bounds(d.start, x - 1);
                let before = period(r, u, v);
                if has_work(&before, s)
                    && let Some(n) = s
                        .outcomes
                        .get(&before.key)
                        .and_then(|o| o.deadline_value)
                        .or_else(|| evaluate(&before, s, e, v, &before.key).value)
                {
                    last.definition.target += (d.target - n).clamp(0, p.rollover);
                }
            }
            let prior = evaluate(&last, s, e, y, &last.key);
            let mut closed = prior.outcome;
            let value = s
                .outcomes
                .get(&last.key)
                .and_then(|o| o.deadline_value)
                .or(prior.value);
            closed.deadline_value = value;
            if let Some(n) = value {
                let extra = if has_work(&last, s) {
                    (d.target - n).clamp(0, p.rollover)
                } else {
                    0
                };
                shown.definition.target += extra;
                notes.push(format!(
                    "Previous period · {n} / {} at close",
                    last.definition.target
                ));
                if p.rollover > 0 {
                    notes.push(format!(
                        "{} normal + {extra} carried = {} this period",
                        d.target,
                        d.target + extra
                    ));
                }
            }
            receipts.push((last.key, closed));
        }
        let end = if p.cycle == Cycle::Rolling {
            today.max(d.start)
        } else {
            a
        };
        for (x, y) in p.range(d.start, end, 2932896).take(3) {
            let first = x.max(d.start);
            let days = (first..=y)
                .filter(|&day| p.weight(day, &s.paused) > 0.)
                .count();
            let start = format_ymd(first);
            let finish = format_ymd(y);
            periods
                .push(json!({"id":format!("{}/{x}",r.key),"start":start,"end":finish,"days":days}));
            notes.push(format!(
                "{start} – {finish} · {days} eligible day{}",
                if days == 1 { "" } else { "s" }
            ));
        }
    }
    let mut steps = vec![];
    let mut binding = None;
    let mut max_rate = 0.;
    let mut pending = false;
    let mut active_pending = false;
    for &(day, n) in &p.steps {
        let k = options::step_key(day, n);
        let mut step = r.clone();
        step.definition.target = n;
        step.definition.deadline = Some(day);
        let result = evaluate(&step, s, e, today, &k);
        if result.outcome.crossed.is_none() {
            if day >= today && !active_pending {
                shown = step;
                key = k.clone();
                active_pending = true;
                pending = true;
            } else if !pending {
                shown = step;
                key = k.clone();
                pending = true;
            }
            if let Some(rate) = result.required
                && rate > max_rate
            {
                max_rate = rate;
                binding = Some(day)
            }
        } else if !pending {
            shown = step;
            key = k.clone();
        }
        notes.push(format!(
            "{n} by {} · {}",
            format_ymd(day),
            result
                .outcome
                .crossed
                .map(|d| format!("Reached {}", format_ymd(d)))
                .unwrap_or_else(|| result.status.to_string())
        ));
        steps.push((day, n, result.outcome.clone()));
        receipts.push((k, result.outcome));
    }
    let mut eval = evaluate(&shown, s, e, today, &key);
    if steps.is_empty() {
        receipts.push((key.clone(), eval.outcome.clone()));
    }
    if let Some(day) = binding {
        eval.required = Some(max_rate);
        let work = if today < d.start {
            0.
        } else {
            max_rate * p.weight(today, &s.paused)
        };
        eval.today_work = Some(work);
        eval.minutes = e
            .speed
            .filter(|v| *v > 0.)
            .map(|speed| (work / speed).ceil() as i64);
        notes.push(format!(
            "Pace set by {} · {} {} today",
            format_ymd(day),
            work.ceil(),
            eval.unit
        ));
    }
    // A repeating budget resets. A date after that reset is not its finish date.
    let deadline = shown.definition.deadline;
    let misses_reset =
        p.cycle != Cycle::Once && eval.eta.zip(deadline).is_some_and(|(eta, end)| eta > end);
    if misses_reset {
        eval.eta = None;
        eval.projected = None;
    }
    if let Some(n) = eval.value {
        for (name, t) in [
            ("Minimum", p.minimum),
            ("Normal", Some(d.target)),
            ("Stretch", p.stretch),
        ] {
            if (p.minimum.is_some() || p.stretch.is_some())
                && let Some(target) = t
            {
                notes.push(format!(
                    "{name} · {target} · {}",
                    if n >= target { "reached" } else { "pending" }
                ))
            }
        }
        if let Some(planned) = eval.planned
            && (n as f64 - planned).abs() >= 0.5
        {
            notes.push(format!(
                "{} {} {} against plan",
                (n as f64 - planned).abs().round(),
                eval.unit,
                if n as f64 >= planned {
                    "ahead"
                } else {
                    "behind"
                }
            ));
        }
    }
    if let Some(work) = eval.today_work {
        let pace = eval.rate.unwrap_or(0.);
        let extra = (work - pace).max(0.);
        let effort = if d.metric == MetricId::Volume {
            e.speed.filter(|v| *v > 0.).map(|v| {
                format!(
                    " · {} extra min at {:.0} {}/min",
                    (extra / v).ceil(),
                    v,
                    eval.unit
                )
            })
        } else if matches!(d.metric, MetricId::Reading | MetricId::Listening) {
            Some(format!(" · {} extra min", extra.ceil()))
        } else {
            None
        };
        let when = eval
            .eta
            .map(|day| format!(" · at your usual pace, finish {}", format_ymd(day)))
            .unwrap_or_default();
        let advice = if eval.exceeds_day(d.metric) {
            if let Some(period) = periods.get(1).filter(|_| p.cycle != Cycle::Rolling) {
                format!(
                    "For a full period, set the start to {} or lower the target.",
                    period["start"].as_str().unwrap_or_default()
                )
            } else {
                "Allow more eligible days or lower the target.".into()
            }
        } else if d.metric == MetricId::ActiveDays
            && eval.remaining.unwrap_or_default()
                > (today.max(d.start)..=shown.definition.deadline.unwrap_or(today))
                    .filter(|&day| p.weight(day, &s.paused) > 0.)
                    .count() as i64
        {
            "Too few eligible days · extend the period or reduce the target".to_string()
        } else {
            format!(
                "Today · {} {}{}{}",
                work.ceil(),
                eval.unit,
                if eval.rate.is_some() {
                    effort.unwrap_or_default()
                } else {
                    String::new()
                },
                when
            )
        };
        notes.push(advice);
        if (misses_reset
            || eval.exceeds_day(d.metric)
            || eval.eta.zip(deadline).is_some_and(|(eta, end)| eta > end))
            && let (Some(n), Some(rate), Some(end)) = (eval.value, eval.rate, deadline)
        {
            let days = (today.max(shown.definition.start)..=end)
                .filter(|&day| p.weight(day, &s.paused) > 0.)
                .count();
            let reachable = n.saturating_add((rate * days as f64).floor() as i64);
            if reachable < shown.definition.target {
                notes.push(format!("At your recent average of {rate:.1} {}/day, aim for {reachable} by {} across {days} eligible day{}.",eval.unit,format_ymd(end),if days==1{""}else{"s"}));
            }
        }
    }
    if let Some(speed) = e.speed {
        let source = if p.speed.is_some() {
            "manual"
        } else {
            "measured over 28 days"
        };
        notes.push(format!("Assuming {speed:.1} {}/min · {source}", eval.unit));
    }
    let mut calendar = vec![];
    let start = today.max(shown.definition.start);
    for day in start..=(start + 6).min(2932896) {
        let w = p.weight(day, &s.paused);
        let amount = eval
            .required
            .filter(|_| day <= shown.definition.deadline.unwrap_or(day))
            .map(|n| (n * w).ceil() as i64);
        let name = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][weekday(day)];
        let label = if eval.exceeds_day(d.metric) && day == today {
            "Over capacity".to_string()
        } else if w == 0. {
            "Rest".into()
        } else {
            amount
                .map(|v| v.to_string())
                .unwrap_or_else(|| format!("×{w}"))
        };
        calendar
            .push(json!({"date":format_ymd(day),"label":format!("{name} · {label}"),"rest":w==0.}));
    }
    View {
        revision: shown,
        eval,
        key,
        notes,
        steps,
        receipts,
        calendar,
        periods,
        children: vec![],
    }
}

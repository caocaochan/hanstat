//! Both editors round-trip the same compact, locale-independent text fields.
use super::*;
use crate::progress::schedule::Plan;

pub(super) fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("").trim()
}
pub(super) fn number(v: &Value, k: &str, default: i64) -> Result<i64> {
    let s = field(v, k);
    if s.is_empty() {
        return Ok(default);
    }
    s.parse()
        .map_err(|_| format!("Enter a whole number for {k}.").into())
}
fn optional(v: &Value, k: &str) -> Result<Option<i64>> {
    if field(v, k).is_empty() {
        Ok(None)
    } else {
        Ok(Some(number(v, k, 0)?))
    }
}
pub(super) fn parse(o: &Value) -> Result<Plan> {
    let mut p = Plan::default();
    if !field(o, "cycle").is_empty() {
        p.cycle = serde_json::from_value(o["cycle"].clone())?
    }
    p.length = number(o, "length", 7)?.try_into()?;
    p.monday_offset = number(o, "week", 1)?
        .checked_sub(1)
        .ok_or("Use 1–7 for week start.")?
        .try_into()?;
    if !field(o, "weights").is_empty() {
        p.weights = field(o, "weights")
            .split(',')
            .map(|s| s.trim().parse::<u8>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| "Use whole weekday weights between 0 and 255.")?
            .try_into()
            .map_err(|_| "Give seven weights from Monday through Sunday.")?;
    }
    for s in field(o, "rest")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (a, b) = s.split_once("..").unwrap_or((s, s));
        p.breaks.push((date(a.trim())?, date(b.trim())?));
    }
    p.speed = optional(o, "speed")?;
    p.minimum = optional(o, "minimum")?;
    p.stretch = optional(o, "stretch")?;
    p.rollover = number(o, "carry", 0)?;
    for v in o["members"].as_array().into_iter().flatten() {
        p.members.push((
            required(v, "id")?.into(),
            number(v, "weight", 1)?.try_into()?,
        ));
    }
    Ok(p)
}
fn step_text(steps: &[(i32, i64)]) -> String {
    steps
        .iter()
        .map(|(day, n)| format!("{n}@{}", format_ymd(*day)))
        .collect::<Vec<_>>()
        .join(", ")
}
pub(super) fn fields(d: &GoalDefinition) -> Value {
    let p = &d.plan;
    let num = |n: Option<i64>| n.map(|v| v.to_string()).unwrap_or_default();
    json!({"cycle":p.cycle,"length":p.length.to_string(),"week":(p.monday_offset+1).to_string(),
        "weights":p.weights.map(|w|w.to_string()).join(","),
        "rest":p.breaks.iter().map(|&(a,b)|if a==b{format_ymd(a)}else{format!("{}..{}",format_ymd(a),format_ymd(b))}).collect::<Vec<_>>().join(", "),
        "speed":num(p.speed),"minimum":num(p.minimum),"stretch":num(p.stretch),"carry":num((p.rollover>0).then_some(p.rollover)),
        "steps":step_text(&p.steps),"name":d.label,
        "members":p.members.iter().map(|(id,w)|json!({"id":id,"weight":w.to_string()})).collect::<Vec<_>>()})
}
pub(super) fn chain(
    d: &mut GoalDefinition,
    o: &Value,
    old: Option<&Revision>,
    state: Option<&State>,
    today: i32,
    baseline: i64,
) -> Result<()> {
    let count = number(o, "count", 0)?;
    let stride = number(o, "stride", 0)?;
    if !(0..=60).contains(&count)
        || !(0..=1_000_000_000_000).contains(&stride)
        || count > 0 && stride > 0
    {
        return Err("Choose either a step count (1–60) or a quantity interval.".into());
    }
    if d.metric.ratio() && (count > 0 || stride > 0) {
        return Err(
            "A pace or lookup goal has one target. Make another goal for the next one.".into(),
        );
    }
    let mut locked = vec![];
    if let Some(old) = old {
        for &(day, n) in &old.definition.plan.steps {
            if day < today
                || state
                    .and_then(|s| s.outcomes.get(&step_key(day, n)))
                    .is_some_and(|o| o.crossed.is_some())
            {
                locked.push((day, n));
            }
        }
        if !locked.is_empty()
            && (d.metric != old.definition.metric
                || d.books != old.definition.books
                || d.start != old.definition.start)
        {
            return Err("Keep the original metric, scope and start for reached milestones.".into());
        }
    }
    let mut steps = locked.clone();
    if count > 0 || stride > 0 {
        let end = d.deadline.ok_or("Set a final deadline for this chain.")?;
        let (mut day, mut base) = locked.last().copied().unwrap_or((d.start, baseline));
        day = day.max(today);
        base = base.max(baseline);
        if d.target <= base || end <= day {
            return Err("Use a future deadline and a higher final target.".into());
        }
        let gap = d.target - base;
        let size = if stride > 0 {
            (gap + stride - 1) / stride
        } else {
            count
        };
        if size > 60 || size > gap || size > i64::from(end - day) {
            return Err("Use fewer milestones or extend the deadline.".into());
        }
        for i in 1..=size {
            let qty = if stride > 0 {
                base + (stride * i).min(gap)
            } else {
                base + gap * i / size
            };
            steps.push((day + (i64::from(end - day) * i / size) as i32, qty));
        }
    } else {
        for s in field(o, "steps")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let (n, day) = s
                .split_once('@')
                .ok_or("Enter milestones as quantity@YYYY-MM-DD, separated by commas.")?;
            let pair = (date(day.trim())?, n.trim().parse()?);
            if locked.contains(&pair) {
                continue;
            }
            if old.is_some() && pair.0 < today {
                return Err("Past milestones are locked.".into());
            }
            steps.push(pair)
        }
        if !steps.is_empty() {
            let end = d.deadline.ok_or("Set the final deadline.")?;
            if steps.last() != Some(&(end, d.target)) {
                steps.push((end, d.target))
            }
        }
    }
    d.plan.steps = steps;
    d.validate()?;
    Ok(())
}
pub(super) fn step_key(day: i32, n: i64) -> String {
    format!("step/{day}/{n}")
}

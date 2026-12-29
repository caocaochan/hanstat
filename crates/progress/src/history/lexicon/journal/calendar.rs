//! A year or a month at a glance. Every square has a sentence, and the months
//! are also a table, so nothing depends on telling shades apart.
use super::*;

/// The least amount of each shade above zero.
pub(super) fn shades(f: &Facts, m: Measure) -> [i64; 4] {
    if m == Measure::Time || m == Measure::Listening {
        let [a, b, c] = hanstat_stats::stats::HEATMAP_MINS;
        return [1, a, b, c].map(|n| i64::from(n) * 60_000);
    }
    if matches!(m, Measure::Finished | Measure::Goals) {
        return [1, 2, 3, 4];
    }
    // Quarters of your own active days, so a shade means the same in every year.
    let mut v = (f.from(m).unwrap_or(f.today)..=f.today)
        .filter_map(|d| f.value(m, d))
        .filter(|n| *n > 0)
        .collect::<Vec<_>>();
    v.sort_unstable();
    let mut out = [1; 4];
    for i in 1..4 {
        let n = v.get(v.len() * i / 4).copied().unwrap_or(i as i64 + 1);
        // One leading figure, or two below a hundred.
        let step = 10i64.pow((n.max(1).ilog10()).saturating_sub(1));
        out[i] = (n / step * step).max(out[i - 1] + 1)
    }
    out
}
pub(super) fn level(shades: [i64; 4], n: i64) -> usize {
    if n <= 0 {
        0
    } else {
        shades.iter().filter(|s| n >= **s).count().max(1)
    }
}
pub(super) fn scale(f: &Facts, m: Measure, s: [i64; 4]) -> Vec<String> {
    if matches!(m, Measure::Time | Measure::Listening) {
        let [a, b, c, d] = s.map(|n| n / 60_000);
        return vec![
            "none".into(),
            format!("{a}–{}", b - 1),
            format!("{b}–{}", c - 1),
            format!("{c}–{}", d - 1),
            format!("{d}+ min"),
        ];
    }
    let last = |n: i64| f.text(m, n - 1);
    let short = |t: String| t.split(' ').next().unwrap_or_default().to_owned();
    let mut out = vec!["none".to_owned()];
    for i in 0..3 {
        let (a, b) = (f.text(m, s[i]), last(s[i + 1]));
        out.push(if a == b || short(a.clone()) == short(b.clone()) {
            short(a)
        } else {
            format!("{}–{}", short(a), short(b))
        })
    }
    let top = f.text(m, s[3]);
    out.push(match top.split_once(' ') {
        Some((n, unit)) => format!("{n}+ {unit}"),
        None => top + "+",
    });
    out
}
/// One day in words.
pub(super) fn sentence(f: &Facts, m: Measure, day: i32) -> String {
    let mut t = format!("{} · {}", weekday(day), date(day));
    t += &match f.value(m, day) {
        Some(n) => format!(" · {}", f.text(m, n)),
        None => " · not recorded".into(),
    };
    if f.goal_met(day) {
        t += " · daily goal met"
    }
    if day == f.today {
        t += " · today"
    }
    t
}
pub(super) fn show(x: &Ctx, f: &Facts, out: &mut Value, rows: &mut Vec<Value>) {
    let names = MEASURES.map(|m| m.1);
    let m = Measure::parse(x.text("heat_by", ""));
    rows.push(choices(x.v, "heat_by", &names));
    let zoom = x.text("cal_zoom", "Year");
    rows.push(choices(x.v, "cal_zoom", &["Year", "Month"]));
    let at = shown(x);
    let (from, to) = time::period(zoom, at);
    let s = shades(f, m);
    let end = to.min(x.today);
    let (total, days) = f.sum(m, from, end);
    let active = (from..=end)
        .filter(|d| f.value(m, *d).unwrap_or(0) > 0)
        .count();
    let met = (from..=end).filter(|d| f.goal_met(*d)).count();
    let name = if zoom == "Month" {
        month_name(at)
    } else {
        year(at).to_string()
    };
    rows.push(head(if days == 0 {
        format!("{name} · nothing recorded")
    } else {
        format!("{name} · {}", f.text(m, total))
    }));
    let mut facts = vec![];
    if days > 0 {
        facts.push(plural(active, "day") + " with some")
    }
    if !f.daily.is_empty() {
        facts.push(format!("daily goal met on {}", plural(met, "day")))
    }
    facts.push(f.note(m).to_owned());
    let facts = facts.join(" · ");
    rows.push(line(facts[..1].to_uppercase() + &facts[1..]));
    rows.push(steps(x, (from, to), f.first()));
    let ws = board::week_start(x);
    if zoom == "Month" {
        let mut cells = vec![json!({"blank":true}); board::week_offset(from, ws)];
        for d in from..=to {
            let v = f.value(m, d);
            let short = v.filter(|n| *n > 0).map(|n| match m {
                Measure::Time | Measure::Listening => duration(n).replace(" min", "m"),
                _ => count(n as u64),
            });
            let mut c = json!({"t":(d-from+1).to_string(),"s":short,"label":sentence(f, m, d),
                "v":v.map(|n| level(s, n) as f64 / 4.),"mark":f.goal_met(d),"now":d==f.today});
            if d <= x.today {
                c["patch"] = open_day(d)
            }
            cells.push(c)
        }
        let end_ws = (ws + 6) % 7;
        rows.push(line(format!(
            "{} to {}",
            board::DAY_NAMES[ws],
            board::DAY_NAMES[end_ws]
        )));
        rows.push(
            json!({"grid":cells,"columns":7,"size":58,"calendar_month":true,"week_start":ws}),
        );
        out["zoom"] = json!({"out":{"cal_zoom":"Year"}});
    } else {
        let start = from - board::week_offset(from, ws) as i32;
        let mut cells = vec![];
        let mut months = vec![];
        for d in start..=to {
            if d >= from && (d == from || date(d).ends_with("-01")) {
                months.push(json!([(d - start) / 7, &MONTHS[month(d) - 1][..3]]))
            }
            // Outside the year or in the future, not recorded, then the shades.
            let l = if d < from || d > x.today {
                -2
            } else {
                f.value(m, d).map_or(-1, |n| level(s, n) as i32)
            };
            cells.push(json!([
                l,
                i32::from(d <= x.today && f.goal_met(d)),
                if l == -2 {
                    String::new()
                } else {
                    sentence(f, m, d)
                }
            ]))
        }
        rows.push(
            json!({"calendar":cells,"first":start,"months":months,"scale":scale(f, m, s),"week_start":ws,
            "today":(x.today<=to).then(||x.today-start)}),
        );
        let here = month(at);
        out["zoom"] = json!({"in":{"cal_zoom":"Month","shown":at}});
        // Without a daily goal there is nothing to count.
        let goal = !f.daily.is_empty();
        let columns = ["Month", "Total", "Days", "Goal days", "Best day"]
            .into_iter()
            .filter(|l| goal || *l != "Goal days")
            .map(|l| json!({ "label": l }))
            .collect::<Vec<_>>();
        let mut table = vec![];
        let mut a = from;
        while a <= end {
            let (_, b) = time::period("Month", a);
            let (n, days) = f.sum(m, a, b);
            let best = (a..=b.min(x.today))
                .filter_map(|d| Some((f.value(m, d).filter(|n| *n > 0)?, std::cmp::Reverse(d))))
                .max();
            let some = (a..=b.min(x.today))
                .filter(|d| f.value(m, *d).unwrap_or(0) > 0)
                .count();
            let mut cells = vec![MONTHS[month(a) - 1].to_owned()];
            cells.extend(if days == 0 {
                ["—".into(), "—".into()]
            } else {
                [f.text(m, n), some.to_string()]
            });
            if goal {
                let days = || a..=b.min(x.today);
                cells.push(if days().any(|d| f.goal(d).is_some()) {
                    days().filter(|d| f.goal_met(*d)).count().to_string()
                } else {
                    "—".into()
                })
            }
            cells.push(best.map_or("—".into(), |b| {
                format!("{} · {}", &date(b.1.0)[5..], f.text(m, b.0))
            }));
            table.push(json!({"cells":cells,
                "patch":{"cal_zoom":"Month","shown":a,"day":null},"on":month(a)==here}));
            a = b + 1
        }
        rows.push(json!({"table":{"columns":columns,"rows":table}}))
    }
    rows.push(line(format!(
        "An outline is a day without a record, which is not zero.{}",
        if f.daily.is_empty() {
            ""
        } else {
            " A ring marks the daily goal."
        }
    )));
    if let Some(d) = f.from(m) {
        rows.push(line(format!("Recorded since {}.", date(d))))
    }
    if m == Measure::Reviews {
        match f.reviewed {
            Some((_, d)) if d < x.today => rows.push(json!({"label":format!("Reviews are known until {}.",date(d)),"buttons":[button("Import",json!({"tab":"Import","page":0}),false)]})),
            None => rows.push(json!({"label":"No review history imported.","buttons":[button("Import reviews",json!({"tab":"Import","page":0}),false)]})),
            _ => {}
        }
    }
}

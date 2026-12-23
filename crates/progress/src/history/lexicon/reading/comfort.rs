//! Which coverage this reader finds comfortable, from their own sessions.
//!
//! A band says something with five eligible sessions in three books and one hour,
//! so one easy book cannot speak for a band. Modes are never mixed. A band
//! is comfortable when its median pace and its lookups stay inside the chosen
//! limits. The suggestion is the lowest band from which every measured band up
//! is comfortable.
use super::{super::shelf::Rule, *};

const SESSIONS: usize = 5;
const BOOKS: usize = 3;
const TIME: i64 = 3_600_000;

struct Limits {
    pace: f64,
    looks: f64,
}
/// Whether a band was comfortable, or why it cannot be said.
fn judge(s: &Sum, l: &Limits, watch: bool) -> std::result::Result<bool, String> {
    let mut lack = vec![];
    if s.n < SESSIONS {
        lack.push(plural(SESSIONS - s.n, "more session"))
    }
    if s.books.len() < BOOKS {
        lack.push(plural(BOOKS - s.books.len(), "more book"))
    }
    if s.ms < TIME {
        lack.push(format!("{} more", duration((TIME - s.ms).max(60_000))))
    }
    // The lookups have to come from as much reading as the pace.
    if lack.is_empty() && watch && (s.seen < SESSIONS || s.seen_ms < TIME) {
        lack.push("more sessions with recorded lookups".into())
    }
    if !lack.is_empty() {
        return Err(format!("too little to say, needs {}", lack.join(", ")));
    }
    Ok(s.median().is_some_and(|p| p >= l.pace)
        && (!watch || s.density().is_some_and(|d| d <= l.looks)))
}
fn suggest(all: &[(usize, std::result::Result<bool, String>)]) -> Option<usize> {
    let mut out = None;
    for (band, v) in all.iter().rev() {
        match v {
            Ok(true) => out = Some(*band),
            Ok(false) => break,
            Err(_) => {}
        }
    }
    out
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let d = load(x, Some(s))?;
    let unit = x.l.spec().count_unit;
    let modes = &MODES[..2];
    rows.push(choices(x.v, "how", modes));
    let how = x.text("how", modes[0]).to_owned();
    // Looking up a word pauses reading aloud, so its pace says nothing about help.
    let (from, to) = x.span();
    let all = d
        .sessions
        .iter()
        .filter(|s| s.out.is_none() && s.mode.fits(&how) && (from..=to).contains(&s.day))
        .collect::<Vec<_>>();
    let usual = Sum::of(&d, all.iter().copied(), false).median();
    let limits = Limits {
        pace: x
            .text("min_pace", "")
            .trim()
            .parse()
            .ok()
            .filter(|n: &f64| *n > 0.)
            .or(usual.map(|v| (v * 0.8).round()))
            .unwrap_or(f64::from(x.l.spec().default_speed) * 0.8),
        looks: x
            .text("max_looks", "")
            .trim()
            .parse()
            .ok()
            .filter(|n: &f64| *n >= 0.)
            .unwrap_or(10.),
    };
    rows.push(head("What feels comfortable"));
    rows.push(line(match usual {
        Some(v) => format!(
            "Your usual pace is {} {}. A comfortable one starts at 80% of it, unless you choose otherwise.",
            count(v.round() as u64),
            unit.speed_short()
        ),
        None => "There is too little eligible reading for a usual pace yet.".into(),
    }));
    rows.push(input(
        "min_pace",
        &format!("Slowest comfortable pace, {}", unit.speed_short()),
        limits.pace.round(),
        "number",
    ));
    rows.push(input(
        "max_looks",
        "Most lookups per 1,000 that still feel comfortable",
        limits.looks,
        "number",
    ));
    let say = |s: &Sum, v: &std::result::Result<bool, String>| {
        format!(
            "{}\n{} · {}\n{}",
            match v {
                Ok(true) => "Comfortable".into(),
                Ok(false) => "Outside your limits".into(),
                Err(e) => e[..1].to_uppercase() + &e[1..],
            },
            s.median().map_or_else(
                || "pace unknown".into(),
                |p| format!("{} {} median", count(p.round() as u64), unit.speed_short())
            ),
            s.density().map_or_else(
                || "lookups not recorded".into(),
                |n| format!("{n:.1} lookups per 1,000")
            ),
            s.facts()
        )
    };
    let watch = true;
    let mut bands = vec![];
    let mut shown = vec![];
    rows.push(head("By coverage at the time"));
    for (i, b) in BANDS.iter().enumerate() {
        let v = Sum::of(
            &d,
            all.iter()
                .copied()
                .filter(|s| s.coverage.map(band) == Some(i)),
            false,
        );
        if v.n == 0 {
            continue;
        }
        let j = judge(&v, &limits, watch);
        rows.push(line(format!("{} · {}", b.2, say(&v, &j))));
        shown.push(boards::Band {
            at: i,
            sum: v,
            why: j.clone().err(),
            sessions: all
                .iter()
                .copied()
                .filter(|s| s.coverage.map(band) == Some(i))
                .collect(),
        });
        bands.push((i, j))
    }
    let first = d.sessions.first().map_or(x.today, |s| s.day);
    let board = boards::comfort(x, &d, first, &shown, suggest(&bands));
    let blank = all.iter().filter(|s| s.coverage.is_none()).count();
    if bands.is_empty() || blank > 0 {
        rows.push(line(format!(
            "{} without a known coverage, because the book is gone or your vocabulary was not recorded yet.",
            plural(blank, "eligible session")
        )))
    }
    if all.iter().any(|s| s.style.is_some()) {
        rows.push(head("By coverage and general difficulty"));
        rows.push(line("The general difficulty score stays as it is. Here it only sorts your rated books into thirds."));
        for (i, b) in BANDS.iter().enumerate() {
            for (k, name) in STYLES.iter().enumerate() {
                let v = Sum::of(
                    &d,
                    all.iter()
                        .copied()
                        .filter(|s| s.coverage.map(band) == Some(i) && s.style == Some(k)),
                    false,
                );
                if v.n > 0 {
                    rows.push(line(format!(
                        "{} · {} · {}",
                        b.2,
                        name.to_lowercase(),
                        say(&v, &judge(&v, &limits, watch))
                    )))
                }
            }
        }
    }
    rows.push(head("Suggested threshold"));
    let rule = shelf::view::default_rule(x);
    let own = rule.whole;
    let Some(low) = suggest(&bands) else {
        rows.push(line(format!("No suggestion yet. It needs a comfortable band with at least {SESSIONS} sessions in {BOOKS} books and an hour.\nAccessible books keep using {own}%.")));
        return Ok(board);
    };
    let whole = (BANDS[low].0 as i32).max(1);
    let next = Rule { whole, ..rule };
    // The density limit would otherwise undo a lower threshold.
    let next = Rule {
        density: next.density.max((100 - whole) * 10),
        ..next
    };
    let sparse = bands.iter().filter(|b| b.0 > low && b.1.is_err()).count();
    rows.push(line(format!(
        "{whole}% of the whole book. From there up, every band with enough reading was comfortable.{}",
        if sparse > 0 { format!(" {} above it had too little reading and was not counted.", plural(sparse, "band")) } else { String::new() }
    )));
    let t = s.timeline(x.c, x.lang, x.today)?;
    let mut change = vec![];
    let (mut before, mut after) = (0, 0);
    for (i, b) in s.books.iter().enumerate() {
        let Some(c) = t.at(s, i, x.today) else {
            continue;
        };
        let (a, z) = (rule.meets(c), next.meets(c));
        before += usize::from(a);
        after += usize::from(z);
        if a != z {
            change.push((z, c.pct(), b))
        }
    }
    let was = x.num("was", 0);
    if next == rule {
        rows.push(line("Accessible books already use this threshold."))
    } else {
        rows.push(line(format!(
            "Accessible books use {own}% now. With {whole}%, {} would be accessible instead of {}.\nGoals keep the rule they were made with.",
            plural(after, "book"),
            count(before as u64)
        )));
        rows.push(buttons(vec![button(
            format!("Use {whole}%"),
            json!({"whole":whole,"density":next.density,"was":own,"was_density":rule.density,"page":0}),
            false,
        )]))
    }
    if was > 0 && was != own {
        rows.push(buttons(vec![
            button(
                format!("Back to {was}%"),
                json!({"whole":was,"density":x.num("was_density",50),"was":null,"was_density":null,"page":0}),
                false,
            ),
            button("Accessible books", json!({"tab":"Unlocked","page":0}), false),
        ]))
    }
    if next != rule {
        change.sort_by(|a, b| b.1.total_cmp(&a.1));
        paginate(
            rows,
            x.v,
            change
                .into_iter()
                .map(|(gain, pct, b)| {
                    book(
                        &b.info.id,
                        format!(
                            "{}\n{pct:.1}% known · {}",
                            b.info.title,
                            if gain {
                                "would become accessible"
                            } else {
                                "would no longer be accessible"
                            }
                        ),
                        vec![open(&b.info.id)],
                    )
                })
                .collect(),
        )
    }
    Ok(board)
}
#[cfg(test)]
pub(super) fn verdicts(all: &[(usize, Option<bool>)]) -> Option<usize> {
    suggest(
        &all.iter()
            .map(|(b, v)| (*b, v.ok_or_else(String::new)))
            .collect::<Vec<_>>(),
    )
}

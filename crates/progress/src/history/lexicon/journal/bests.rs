//! Personal records, worked out again on every visit, so a correction or a
//! deletion is never outlived by a record. What was earned stays with the
//! achievements, not here.
//!
//! **Periods.** Calendar weeks start on Monday. A rolling record is the best run
//! of days wherever it starts, and the one before it shares no day with it.
//!
//! **Ties.** The first to get there keeps the record.
//!
//! **Left out.** Sessions that do not count for a pace, sessions whose time is
//! longer than the clock says, and books whose recorded reading covers less than
//! nine tenths of their text, such as a finish imported from elsewhere.
use super::*;
use reading::{Data, Mode, Session};

#[derive(Clone, Debug, Default)]
pub(super) struct Best {
    pub value: f64,
    pub from: i32,
    pub to: i32,
    pub text: String,
    pub book: String,
    pub session: String,
}
pub(super) struct Kind {
    pub group: &'static str,
    pub name: &'static str,
    /// What qualifies.
    pub rule: String,
    /// Belongs to its last day, not to a whole period.
    pub daily: bool,
    /// Each one beat the one before. The last still stands.
    pub list: Vec<Best>,
}
/// Improvements in the order they happened.
fn climb(all: impl IntoIterator<Item = Best>, lower: bool) -> Vec<Best> {
    let mut out: Vec<Best> = vec![];
    for b in all {
        if out.last().is_none_or(|a| {
            if lower {
                b.value < a.value
            } else {
                b.value > a.value
            }
        }) {
            out.push(b)
        }
    }
    out
}
/// Totals of calendar periods, oldest first.
fn periods(days: &Map<i32, i64>, kind: &str) -> Vec<(i32, i32, i64)> {
    let mut out: Vec<(i32, i32, i64)> = vec![];
    for (&d, &n) in days {
        match out.last_mut() {
            Some(p) if d <= p.1 => p.2 += n,
            _ => {
                let (a, b) = time::period(kind, d);
                out.push((a, b, n))
            }
        }
    }
    out
}
/// The best run of `n` days, after the best one that ended before it.
fn rolling(days: &Map<i32, i64>, n: i32) -> Vec<(i32, i32, i64)> {
    let v = days.iter().map(|(d, n)| (*d, *n)).collect::<Vec<_>>();
    let mut all = vec![];
    let (mut a, mut sum) = (0, 0);
    for &(d, k) in &v {
        sum += k;
        while v[a].0 <= d - n {
            sum -= v[a].1;
            a += 1
        }
        all.push((d - n + 1, d, sum))
    }
    let Some(best) = all
        .iter()
        .max_by_key(|p| (p.2, std::cmp::Reverse(p.1)))
        .copied()
    else {
        return vec![];
    };
    let second = all
        .iter()
        .filter(|p| p.1 < best.0 || p.0 > best.1)
        .max_by_key(|p| (p.2, std::cmp::Reverse(p.1)))
        .copied();
    second.into_iter().chain([best]).collect()
}
fn runs(days: impl Iterator<Item = i32>) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = vec![];
    for d in days {
        match out.last_mut() {
            Some(r) if r.1 + 1 == d => r.1 = d,
            _ => out.push((d, d)),
        }
    }
    out
}
/// A pause this short does not break a stretch of reading.
const BREAK: i64 = 120_000;
/// Reading with hardly a pause, across sessions and books.
pub(super) fn flow(data: &Data) -> Vec<(i32, i64, String)> {
    let mut v = data
        .sessions
        .iter()
        .filter(|s| s.ms > 0 && s.end > s.start && s.ms <= s.end - s.start + 60_000)
        .collect::<Vec<_>>();
    v.sort_by_key(|s| (s.start, s.end));
    let fits = |lost: i64, span: i64| lost <= BREAK.max(span / 20);
    let mut out: Vec<(i32, i64, String)> = vec![];
    // Start, end, active time, pauses, day of the start, first session.
    let mut now: Option<(i64, i64, i64, i64, i32, &str)> = None;
    let mut done = |n: Option<(i64, i64, i64, i64, i32, &str)>| {
        if let Some(n) = n.filter(|n| fits(n.3, n.1 - n.0)) {
            out.push((n.4, n.2, n.5.to_owned()))
        }
    };
    for s in v {
        if let Some(n) = &mut now {
            let gap = s.start - n.1;
            if (0..=BREAK).contains(&gap) && fits(n.3 + gap + s.paused, s.end - n.0) {
                n.1 = s.end;
                n.2 += s.ms;
                n.3 += gap + s.paused;
                continue;
            }
        }
        done(now.replace((s.start, s.end, s.ms, s.paused, s.day, &s.id)))
    }
    done(now);
    out
}
/// One finished book with the reading behind it.
pub(super) struct Finish {
    pub i: usize,
    pub first: i32,
    pub day: i32,
    pub length: i64,
    pub ms: i64,
    /// Enough of it was recorded to say how long it took.
    pub whole: bool,
    /// Unknown running words per 1,000 on the day before it was begun.
    pub density: Option<f64>,
}
pub(super) fn finishes(x: &Ctx, s: &Shelf, f: &Facts) -> Result<Vec<Finish>> {
    let line = s.timeline(x.c, x.lang, x.today)?;
    let mut out = vec![];
    for (&day, v) in &f.finished {
        for &i in v {
            let b = &s.books[i];
            let mut r = Read::default();
            let days = f.books.get(&b.info.id);
            let first = days
                .and_then(|d| d.keys().next().copied())
                .filter(|d| *d <= day);
            for d in days.into_iter().flat_map(|d| d.range(..=day)) {
                r.add(*d.1)
            }
            let length = b.length;
            let from = first.unwrap_or(day);
            out.push(Finish {
                i,
                first: from,
                day,
                length,
                ms: r.ms + r.heard_ms,
                whole: first.is_some()
                    && length > 0
                    && (r.units + r.heard) as f64 >= 0.9 * length as f64,
                density: (from > line.first)
                    .then(|| line.at(s, i, from - 1))
                    .flatten()
                    .map(|c| c.density()),
            })
        }
    }
    Ok(out)
}
/// Shorter books say little about finishing one.
pub(super) fn least(x: &Ctx) -> i64 {
    if x.l.is_latin() { 20_000 } else { 50_000 }
}
pub(super) fn all(x: &Ctx, s: &Shelf, f: &Facts, data: &Data, roll: bool) -> Result<Vec<Kind>> {
    all_with_finishes(x, s, f, data, roll, true)
}
pub(super) fn all_with_finishes(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    data: &Data,
    roll: bool,
    include_finishes: bool,
) -> Result<Vec<Kind>> {
    let mut out = vec![];
    let series = |m: Measure| -> Map<i32, i64> {
        let days: Vec<i32> = match m {
            Measure::Time | Measure::Volume => f.days.keys().copied().collect(),
            Measure::Known => f.known.keys().copied().collect(),
            _ => f.finished.keys().copied().collect(),
        };
        days.into_iter()
            .filter_map(|d| Some((d, f.value(m, d).filter(|n| *n > 0)?)))
            .collect()
    };
    let best = |m: Measure, (from, to, n): (i32, i32, i64)| Best {
        value: n as f64,
        from,
        to,
        text: f.text(m, n),
        ..Default::default()
    };
    for (m, group) in [
        (Measure::Volume, "Reading volume"),
        (Measure::Time, "Reading time"),
        (Measure::Known, "Vocabulary growth"),
        (Measure::Finished, "Most books finished"),
    ] {
        let days = series(m);
        #[allow(clippy::type_complexity)]
        let mut kinds: Vec<(&str, Vec<(i32, i32, i64)>)> = vec![];
        if m != Measure::Finished {
            kinds.push(("Best day", periods(&days, "Day")));
        }
        if roll {
            for (n, name) in [
                (7, "Best 7 days"),
                (30, "Best 30 days"),
                (365, "Best 365 days"),
            ] {
                kinds.push((name, rolling(&days, n)))
            }
        } else {
            for (kind, name) in [
                ("Week", "Best week"),
                ("Month", "Best month"),
                ("Year", "Best year"),
            ] {
                kinds.push((name, periods(&days, kind)))
            }
        }
        for (name, v) in kinds {
            let v = v.into_iter().map(|p| best(m, p));
            out.push(Kind {
                group,
                name,
                rule: f.note(m).into(),
                daily: name == "Best day",
                list: if name.contains("days") {
                    v.collect()
                } else {
                    climb(v, false)
                },
            })
        }
    }
    // Sessions.
    let mut v = data
        .sessions
        .iter()
        .filter(|s| {
            let counts = s.out.is_none() || s.ms > 0 && hanstat_stats::stats::is_comic(&s.book);
            counts && s.ms <= s.end - s.start + 60_000
        })
        .collect::<Vec<&Session>>();
    v.sort_by_key(|s| s.start);
    let session = |s: &Session, value: f64, text: String| Best {
        value,
        from: s.day,
        to: s.day,
        text,
        book: s.book.clone(),
        session: s.id.clone(),
    };
    out.push(Kind {
        group: "Sessions",
        name: "Longest session",
        rule: "Active time of one session, without pauses".into(),
        daily: true,
        list: climb(
            v.iter().map(|s| session(s, s.ms as f64, duration(s.ms))),
            false,
        ),
    });
    out.push(Kind {
        group: "Sessions",
        name: "Fastest session",
        rule: "Silent reading, at least 10 minutes".into(),
        daily: true,
        list: climb(
            v.iter()
                .filter(|s| s.out.is_none() && s.mode == Mode::Silent && s.ms >= reading::ENOUGH)
                .map(|s| {
                    session(
                        s,
                        s.pace(),
                        format!(
                            "{} {}",
                            count(s.pace().round() as u64),
                            x.l.spec().count_unit.speed_short()
                        ),
                    )
                }),
            false,
        ),
    });
    out.push(Kind {
        group: "Sessions",
        name: "Longest uninterrupted reading",
        rule: "At least 10 minutes, with pauses of at most 2 minutes or a twentieth of the time. It can run across sessions".into(),
        daily: true,
        list: climb(
            flow(data).into_iter().filter(|r| r.1 >= reading::ENOUGH).map(|(day, ms, id)| Best {
                value: ms as f64,
                from: day,
                to: day,
                text: duration(ms),
                session: id,
                ..Default::default()
            }),
            false,
        ),
    });
    // Streaks.
    let streak = |v: Vec<(i32, i32)>| {
        climb(
            v.into_iter().map(|(from, to)| Best {
                value: f64::from(to - from + 1),
                from,
                to,
                text: plural((to - from + 1) as usize, "day"),
                ..Default::default()
            }),
            false,
        )
    };
    out.push(Kind {
        group: "Streaks",
        name: "Reading streak",
        rule: format!(
            "Days in a row with at least a minute of reading in {}",
            x.l.spec().name
        ),
        daily: false,
        list: streak(runs(f.days.keys().copied().filter(|d| f.read_on(*d)))),
    });
    out.push(Kind {
        group: "Streaks",
        name: "Daily goal streak",
        rule: "Days in a row that met the goal set for them, in any language".into(),
        daily: false,
        list: streak(runs(
            f.everything.keys().copied().filter(|d| f.goal_met(*d)),
        )),
    });
    // Books.
    let done = if include_finishes {
        finishes(x, s, f)?
    } else {
        vec![]
    };
    let of = |v: &Finish, value: f64, text: String| Best {
        value,
        from: v.first,
        to: v.day,
        text,
        book: s.books[v.i].info.id.clone(),
        ..Default::default()
    };
    let unit = x.l.spec().count_unit.plural();
    out.push(Kind {
        group: "Books",
        name: "Fastest finish",
        rule: format!("From the first to the last day, for books of at least {} {unit} with nearly all of the reading recorded", count(least(x) as u64)),
        daily: true,
        list: climb(
            done.iter().filter(|v| v.whole && v.length >= least(x)).map(|v| {
                let n = v.day - v.first + 1;
                // A longer book in as many days is the better one.
                of(v, f64::from(n) - v.length as f64 / 1e10, format!("{} · {} of reading · about {} {unit}", plural(n as usize, "day"), duration(v.ms), count(v.length as u64 / 1000 * 1000)))
            }),
            true,
        ),
    });
    out.push(Kind {
        group: "Books",
        name: "Hardest book",
        rule: "Most unknown running words per 1,000 when you began it. Names are left out".into(),
        daily: true,
        list: climb(
            done.iter()
                .filter(|v| v.ms > 0)
                .filter_map(|v| Some((v, v.density?)))
                .map(|(v, d)| {
                    of(
                        v,
                        d,
                        format!(
                            "{d:.0} unknown words per 1,000, {:.1}% known",
                            100. - d / 10.
                        ),
                    )
                }),
            false,
        ),
    });
    Ok(out)
}
fn when(b: &Best) -> String {
    if b.from == b.to {
        date(b.to)
    } else {
        format!("{} – {}", date(b.from), date(b.to))
    }
}
/// Where the evidence is.
pub(super) fn link(k: &Kind, b: &Best, today: i32) -> Value {
    if !b.session.is_empty() {
        return json!({"tab":"Pace","open":b.session,"page":0});
    }
    if b.from == b.to {
        return open_day(b.to);
    }
    let m = match k.group {
        "Reading volume" => "Volume",
        "Vocabulary growth" => "New words",
        "Most books finished" => "Books finished",
        _ => "Reading time",
    };
    match k.name {
        "Best month" | "Best year" => {
            json!({"tab":"Recap","recap_by":if k.name=="Best month"{"Month"}else{"Year"},"shown":b.to.min(today),"page":0})
        }
        _ => {
            json!({"tab":"Calendar","heat_by":m,"cal_zoom":if b.to-b.from>31{"Year"}else{"Month"},"shown":b.to.min(today),"page":0})
        }
    }
}
pub(super) fn show(x: &Ctx, s: &Shelf, f: &Facts, rows: &mut Vec<Value>) -> Result<Value> {
    let whole = Ctx { end: x.today, ..*x };
    let data = reading::load(&whole, Some(s))?;
    rows.push(choices(
        x.v,
        "best_by",
        &["Calendar periods", "Rolling periods"],
    ));
    rows.push(line(format!(
        "Records in {}. They are worked out from your current history, so they follow a correction or a deletion. A tie stays with the first.",
        x.l.spec().name
    )));
    let kinds = all(
        &whole,
        s,
        f,
        &data,
        x.text("best_by", "") == "Rolling periods",
    )?;
    let mut group = "";
    for k in &kinds {
        if k.group != group {
            group = k.group;
            rows.push(head(group))
        }
        let Some(b) = k.list.last() else {
            rows.push(line(format!("{} · none yet\n{}", k.name, k.rule)));
            continue;
        };
        let mut t = format!("{} · {}\n", k.name, b.text);
        if !b.book.is_empty() {
            t += &format!(
                "{} · ",
                title(x, s, &b.book).unwrap_or_else(|| "Removed book".into())
            )
        }
        t += &when(b);
        if b.book.is_empty() && b.to >= x.today && b.from < b.to {
            t += ", still running"
        }
        if let Some(p) = k.list.len().checked_sub(2).map(|i| &k.list[i]) {
            t += &format!("\nBefore: {} · {}", p.text, when(p))
        }
        if matches!(k.group, "Sessions" | "Streaks" | "Books") {
            t += &format!("\n{}", k.rule)
        }
        let mut row = if s.live(&b.book).is_some() {
            book(&b.book, t, vec![])
        } else {
            line(t)
        };
        row["patch"] = link(k, b, x.today);
        rows.push(row)
    }
    if f.known.is_empty() && f.words_from.is_none() {
        rows.push(line("Vocabulary growth needs recorded words. They are kept from the first day Progress was open."))
    }
    Ok(boards::records(x, s, f, &data, &kinds))
}

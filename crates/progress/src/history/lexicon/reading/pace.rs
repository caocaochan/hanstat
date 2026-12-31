//! Pace, and how much of it needed the dictionary.
use super::*;

/// The window behind every point of these charts.
const WINDOW: i32 = 28;

struct Series {
    at: Vec<String>,
    picks: Vec<Value>,
    lines: [Vec<Option<f64>>; 5],
}
/// Median pace, average pace, lookups, repeated lookups and coverage.
fn series(x: &Ctx, d: &Data, closed: bool, first: i32) -> Series {
    let (from, to) = x.span();
    let mut s = Series {
        at: vec![],
        picks: vec![],
        lines: Default::default(),
    };
    for day in days(from.max(first), to) {
        let sum = window(x, d, day, closed);
        s.at.push(date(day));
        s.picks.push(json!({"at":day,"page":0}));
        let again = sum
            .density()
            .map(|_| sum.again as f64 * 1000. / sum.seen_units as f64);
        for (line, v) in s.lines.iter_mut().zip([
            sum.median(),
            sum.average(),
            sum.density(),
            again,
            sum.average().and(sum.coverage()),
        ]) {
            line.push(v)
        }
    }
    s
}
fn eligible<'a>(
    x: &'a Ctx,
    d: &'a Data,
    closed: bool,
) -> impl Iterator<Item = &'a Session> + Clone {
    chosen(x, d)
        .filter(move |s| s.out.is_none() && (!closed || s.watched && s.mode == Mode::Silent))
}
fn window<'a>(x: &'a Ctx, d: &'a Data, day: i32, closed: bool) -> Sum<'a> {
    Sum::of(
        d,
        eligible(x, d, closed).filter(|s| s.day <= day && s.day > day - WINDOW),
        closed,
    )
}
/// The day whose window the page describes.
fn inspected(x: &Ctx) -> i32 {
    x.num("at", x.end).clamp(0, x.end)
}
fn rounded(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |v| count(v.round() as u64))
}
/// The fastest run of consecutive eligible sessions that adds up to `least`.
pub(super) fn sustained<'a>(
    all: &[&'a Session],
    least: i64,
) -> Option<(f64, &'a Session, &'a Session, i64)> {
    let mut best: Option<(f64, &Session, &Session, i64)> = None;
    for i in 0..all.len() {
        let (mut ms, mut units) = (0, 0);
        for s in &all[i..] {
            ms += s.ms;
            units += s.units;
            if ms >= least {
                let pace = units as f64 * 60_000. / ms as f64;
                if best.is_none_or(|b| pace > b.0) {
                    best = Some((pace, all[i], s, ms))
                }
                break;
            }
        }
    }
    best
}
fn row(s: &Session, unit: hanstat_reading_core::lang::CountUnit) -> Value {
    let mut label = format!(
        "{} · {}\n{} · {} {} · {}",
        date(s.day),
        s.title,
        duration(s.ms),
        count(s.units as u64),
        unit.plural(),
        s.mode.name().to_lowercase()
    );
    if s.units > 0 && s.ms > 0 {
        label += &format!(" · {} {}", rounded(Some(s.pace())), unit.speed_short())
    }
    if s.watched {
        label += &format!(" · {}", plural(s.looks.len(), "lookup"))
    }
    if let Some(c) = s.coverage {
        label += &format!(" · {c:.1}% known")
    }
    if let Some(why) = s.out {
        label += &format!(" · left out, {why}")
    }
    json!({"label":label,"patch":{"open":s.id,"page":0}})
}
/// One session with its words, or nothing when no session was opened.
pub(super) fn detail(x: &Ctx, d: &Data, rows: &mut Vec<Value>) -> Result<Option<Value>> {
    let Some(s) = d.sessions.iter().find(|s| s.id == x.text("open", "")) else {
        return Ok(None);
    };
    let longest = steps(x, d, std::iter::once(s))?.first().map(|p| p.longest);
    let board = boards::session(x, d, s, "Reading session", longest);
    let unit = x.l.spec().count_unit;
    rows.push(buttons(vec![
        button("All sessions", json!({"open":"","page":0}), false),
        button("Whole day", json!({"day":s.day}), false),
        boards::remove_session_button(s),
    ]));
    rows.push(head(&s.title));
    rows.push(line(row(s, unit)["label"].as_str().unwrap_or_default()));
    let mut notes = vec![];
    if s.id.starts_with("legacy-") {
        notes.push("Imported from the older tracker.".to_string())
    }
    if s.paused > s.ms / 4 && s.paused > 300_000 {
        notes.push(format!("{} of pauses, not counted.", duration(s.paused)))
    }
    if s.coverage.is_none() {
        notes.push("Coverage at the time is unknown.".into())
    }
    if !s.watched {
        notes.push(
            "Lookups were not recorded for the whole session, so it is left out of lookup figures."
                .into(),
        )
    }
    rows.push(book(&s.book, notes.join("\n"), vec![read(&s.book)]));
    if s.watched && s.mode == Mode::Silent && s.popup > 0 {
        let closed_text = s.closed_pace().map_or_else(
            || "too little time with it closed".into(),
            |p| format!("{} {} with it closed", rounded(Some(p)), unit.speed_short()),
        );
        rows.push(line(format!(
            "Dictionary open for {} · {closed_text}",
            duration(s.popup),
        )))
    }
    if let Some(n) = longest {
        rows.push(line(format!(
            "Longest passage without a lookup · {} {}",
            count(n.round() as u64),
            unit.plural()
        )))
    }
    if s.looks.is_empty() {
        if s.watched {
            rows.push(line("No lookups in this session."))
        }
        return Ok(Some(board));
    }
    paginate(
        rows,
        x.v,
        s.looks
            .iter()
            .map(|i| {
                let l = &d.looks[*i];
                let mut b = vec![
                    json!({"label":"Lookups of this word","patch":{"tab":"Difficult words","open":l.key,"page":0}}),
                ];
                b.extend(l.place.map(|p| passage(&s.book, p)));
                let mut r = line(format!(
                    "{}{}",
                    l.word,
                    if l.again { " · looked up before" } else { "" }
                ));
                r["buttons"] = json!(b);
                l.place.map_or(r.clone(), |p| excerpt(r, &s.book, p))
            })
            .collect(),
    );
    Ok(Some(board))
}
fn period_first(d: &Data) -> i32 {
    d.sessions.first().map_or(0, |s| s.day)
}
pub(super) fn pace(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let d = load(x, Some(s))?;
    if let Some(b) = detail(x, &d, rows)? {
        return Ok(b);
    }
    let unit = x.l.spec().count_unit;
    let speed = unit.speed_short();
    filters(x, &d, rows);
    rows.push(choices(
        x.v,
        "dict",
        &["With dictionary time", "Without dictionary time"],
    ));
    let closed = x.text("dict", "") == "Without dictionary time";
    if closed {
        rows.push(line("Silent sessions with recorded lookups only. Looking up a word pauses reading aloud, so there is nothing to take off there."))
    }
    let day = inspected(x);
    let now = window(x, &d, day, closed);
    rows.push(head(match now.median() {
        Some(v) => format!("{} {speed}", rounded(Some(v))),
        None => "Not enough eligible reading".into(),
    }));
    rows.push(line(if now.median().is_some() {
        format!(
            "Median of {} in the {WINDOW} days to {}\nAverage {} {speed} · {} {} in {} eligible minutes",
            plural(now.n, "eligible session"),
            date(day),
            rounded(now.average()),
            count(now.units as u64),
            unit.plural(),
            count((now.ms / 60_000) as u64)
        )
    } else {
        format!(
            "A pace needs 10 eligible minutes in {WINDOW} days. There are {} in the {WINDOW} days to {}.",
            now.ms / 60_000,
            date(day)
        )
    }));
    rows.push(periods(x, period_first(&d), &[28, 90, 365, 36600]));
    let s = series(x, &d, closed, period_first(&d));
    let [median, average, ..] = s.lines;
    Plot {
        at: s.at,
        picks: s.picks,
        unit: speed,
        lines: vec![
            Line {
                name: "28-day median",
                values: median,
            },
            Line {
                name: "28-day average",
                values: average,
            },
        ],
        bars: false,
        range: None,
        first: 0,
    }
    .show(x.v, rows);

    let all = eligible(x, &d, false).collect::<Vec<_>>();
    let least = x.num("hours", 1).clamp(1, 100);
    rows.push(head("Sustained best"));
    rows.push(buttons(
        [1, 3, 10]
            .map(|h| button(format!("Over {h}h"), json!({"hours":h}), h == least))
            .to_vec(),
    ));
    rows.push(line(match sustained(&all, i64::from(least) * 3_600_000) {
        Some((v, a, b, ms)) => format!(
            "{} {speed} over {} of eligible reading\n{} → {}",
            rounded(Some(v)),
            duration(ms),
            date(a.day),
            date(b.day)
        ),
        None => format!(
            "Needs {least}h of eligible reading. There are {}.",
            duration(all.iter().map(|s| s.ms).sum())
        ),
    }));
    let (from, to) = x.span();
    let shown = eligible(x, &d, closed)
        .filter(|s| (from..=to).contains(&s.day))
        .collect::<Vec<_>>();
    for (title, of, names) in [
        (
            "By coverage at the time",
            (|s: &Session| s.coverage.map(band)) as fn(&Session) -> Option<usize>,
            BANDS.map(|b| b.2).to_vec(),
        ),
        ("By general difficulty", |s| s.style, STYLES.to_vec()),
    ] {
        let sums = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    *n,
                    Sum::of(
                        &d,
                        shown.iter().copied().filter(|s| of(s) == Some(i)),
                        closed,
                    ),
                )
            })
            .chain(std::iter::once((
                if shown.iter().any(|s| of(s).is_some()) {
                    "Not known"
                } else {
                    ""
                },
                Sum::of(
                    &d,
                    shown.iter().copied().filter(|s| of(s).is_none()),
                    closed,
                ),
            )))
            .filter(|(n, s)| s.n > 0 && !n.is_empty())
            .collect::<Vec<_>>();
        if sums.is_empty() {
            continue;
        }
        rows.push(head(title));
        let max = sums
            .iter()
            .filter_map(|s| s.1.median())
            .fold(1., f64::max)
            .round() as i64;
        for (n, s) in &sums {
            let mut r = line(format!(
                "{n} · {}\n{}",
                s.median().map_or_else(
                    || "under 10 eligible minutes".into(),
                    |v| format!("{} {speed} median", rounded(Some(v)))
                ),
                s.facts()
            ));
            if let Some(v) = s.median() {
                r["bar"] = json!([v.round() as i64]);
                r["max"] = json!(max)
            }
            rows.push(r)
        }
    }
    let goal = goal::offer(
        "Set a pace goal",
        json!({"metric":"Fluency","scope":"language","books":[],"label":"","rule":"silent/10h/28"}),
        now.average()
            .map_or(x.l.spec().default_speed as i64, |v| (v as i64 + 10).max(1)),
        "Pace",
    );
    rows.push(buttons(vec![goal.clone()]));
    left_out(x, &d, rows);
    rows.push(head("Sessions"));
    sessions(x, &d, day, rows);
    let (from, to) = x.span();
    let line = days(from.max(period_first(&d)), to);
    let values = line
        .iter()
        .map(|day| {
            let w = window(x, &d, *day, closed);
            (w.median(), boards::middle(&w))
        })
        .collect();
    let eligible = eligible(x, &d, closed).collect::<Vec<_>>();
    Ok(boards::pace(
        x,
        period_first(&d),
        &eligible,
        boards::Trend {
            days: &line,
            values,
            unit: boards::per_minute(unit),
            digits: 0,
            name: "Median",
        },
        [&now, &window(x, &d, day - WINDOW, closed)],
        day,
        goal,
    ))
}
fn left_out(x: &Ctx, d: &Data, rows: &mut Vec<Value>) {
    let mut why = Map::<&str, usize>::new();
    for s in chosen(x, d) {
        if let Some(w) = s.out {
            *why.entry(w).or_default() += 1
        }
    }
    let mut parts = why
        .iter()
        .map(|(w, n)| format!("{n} {w}"))
        .collect::<Vec<_>>();
    if d.loose > 0 {
        parts.push(format!("{} recorded without a session", duration(d.loose)))
    }
    if !parts.is_empty() {
        rows.push(line(format!("Left out · {}", parts.join(" · "))))
    }
}
fn sessions(x: &Ctx, d: &Data, day: i32, rows: &mut Vec<Value>) {
    rows.push(choices(x.v, "list", &["Eligible", "Left out", "All"]));
    let which = x.text("list", "Eligible");
    paginate(
        rows,
        x.v,
        chosen(x, d)
            .filter(|s| s.day <= day && (x.v["at"].is_null() || s.day > day - WINDOW))
            .filter(|s| which == "All" || (which == "Eligible") == s.out.is_none())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|s| row(s, x.l.spec().count_unit))
            .collect(),
    )
}
/// How far apart the lookups of one session were, in counted units.
pub(super) struct Steps {
    pub gaps: Vec<f64>,
    pub longest: f64,
}
struct Span4 {
    at: i64,
    place: (u32, u32),
    range: (u32, u32),
    units: f64,
    from: f64,
}
/// Only for sessions whose text and lookups all have a place. The page on
/// screen when a session ends was not counted, so a lookup there sits at the end.
pub(super) fn steps<'a>(
    x: &Ctx,
    d: &Data,
    all: impl Iterator<Item = &'a Session>,
) -> Result<Vec<Steps>> {
    let mut stmt = x.c.prepare(
        "SELECT at_ms,json_extract(payload,'$.extra.chapter'),json_extract(payload,'$.extra.paragraph'),
         json_extract(payload,'$.extra.start'),json_extract(payload,'$.extra.end'),json_extract(payload,'$.extra.units')
         FROM events WHERE session=? AND kind='span' AND day=? ORDER BY at_ms,seq",
    )?;
    let mut out = vec![];
    for s in all.filter(|s| s.watched) {
        let mut total = 0.;
        let spans = stmt
            .query_map(params![root(&s.id), s.day], |r| {
                Ok(Span4 {
                    at: r.get(0)?,
                    place: (r.get(1)?, r.get(2)?),
                    range: (r.get(3)?, r.get(4)?),
                    units: r.get(5)?,
                    from: 0.,
                })
            })?
            .map(|r| {
                r.map(|mut p| {
                    p.from = total;
                    total += p.units;
                    p
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if total < 0.8 * s.units as f64 || total == 0. {
            continue;
        }
        let last = spans.last().map_or(0, |p| p.at);
        let mut at = vec![];
        for l in s.looks.iter().map(|i| &d.looks[*i]) {
            let Some((c, p, b)) = l.place else { break };
            let hit = |q: &&Span4| q.place == (c, p) && (q.range.0..q.range.1).contains(&b);
            // A page counts when it is turned, after its lookups.
            let found = spans
                .iter()
                .filter(|q| q.at >= l.at)
                .find(hit)
                .or_else(|| spans.iter().rev().find(hit));
            at.push(match found {
                Some(q) => {
                    q.from + q.units * f64::from(b - q.range.0) / f64::from(q.range.1 - q.range.0)
                }
                None if l.at > last => total,
                None => break,
            })
        }
        if at.len() < s.looks.len() {
            continue;
        }
        at.sort_by(f64::total_cmp);
        let gaps = at.windows(2).map(|p| p[1] - p[0]).collect::<Vec<_>>();
        let longest = std::iter::once(at.first().copied().unwrap_or(total))
            .chain(gaps.iter().copied())
            .chain(at.last().map(|p| total - p))
            .fold(0., f64::max);
        out.push(Steps { gaps, longest })
    }
    Ok(out)
}
pub(super) fn lookups(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let d = load(x, Some(s))?;
    if let Some(b) = detail(x, &d, rows)? {
        return Ok(b);
    }
    let unit = x.l.spec().count_unit;
    filters(x, &d, rows);
    let day = inspected(x);
    let all = eligible(x, &d, false)
        .filter(|s| s.day <= day && s.day > day - WINDOW)
        .collect::<Vec<_>>();
    let seen = all
        .iter()
        .copied()
        .filter(|s| s.watched)
        .collect::<Vec<_>>();
    let sum = Sum::of(&d, seen.iter().copied(), false);
    rows.push(head(match sum.density() {
        Some(v) => format!("{v:.1} lookups per 1,000 {}", unit.plural()),
        None => "Not enough recorded reading".into(),
    }));
    let mut text = format!(
        "{} of {} in the {WINDOW} days to {} recorded lookups from start to end.{}",
        seen.len(),
        plural(all.len(), "eligible session"),
        date(day),
        if seen.len() < all.len() {
            " The others are left out, because a missing record is not a session without lookups."
        } else {
            ""
        }
    );
    if sum.density().is_some() {
        let hours = sum.seen_ms as f64 / 3_600_000.;
        let words = seen
            .iter()
            .flat_map(|s| s.looks.iter().map(|i| &d.looks[*i].key))
            .collect::<Set<_>>();
        let mut open = seen
            .iter()
            .flat_map(|s| s.looks.iter().filter_map(|i| d.looks[*i].open))
            .map(|n| n as f64 / 1000.)
            .collect::<Vec<_>>();
        text += &format!(
            "\n{} in {} and {} {}\n{:.1} lookups per hour · {:.1} different words per hour · {:.1} per 1,000 were repeated",
            plural(sum.looks, "lookup"),
            duration(sum.seen_ms),
            count(sum.seen_units as u64),
            unit.plural(),
            sum.looks as f64 / hours,
            words.len() as f64 / hours,
            sum.again as f64 * 1000. / sum.seen_units as f64
        );
        if let Some(m) = median(&mut open) {
            text += &format!(
                "\nDictionary open for {} in all · {m:.0} seconds in a typical lookup",
                duration(seen.iter().map(|s| s.popup).sum())
            )
        }
        let none = seen.iter().filter(|s| s.looks.is_empty()).count();
        text += &format!(
            "\n{} of {} had no lookup ({:.0}%)",
            none,
            plural(seen.len(), "recorded session"),
            100. * none as f64 / seen.len().max(1) as f64
        );
    }
    rows.push(line(text));
    let steps = steps(x, &d, seen.iter().copied())?;
    let gaps = steps
        .iter()
        .flat_map(|s| &s.gaps)
        .copied()
        .collect::<Vec<_>>();
    rows.push(line(if steps.is_empty() {
        "Distances between lookups need detailed reading history, which keeps where a page and a word were. Turn it on in Progress history settings.".into()
    } else {
        let far = steps.iter().map(|s| s.longest).fold(0., f64::max);
        format!(
            "{} from one lookup to the next in a session, on average · longest passage without one {} {}\nFrom {} where every page and lookup has a place",
            if gaps.is_empty() { "—".into() } else { format!("{} {}", count((gaps.iter().sum::<f64>() / gaps.len() as f64).round() as u64), unit.plural()) },
            count(far.round() as u64),
            unit.plural(),
            plural(steps.len(), "session")
        )
    }));
    let first = period_first(&d);
    rows.push(periods(x, first, &[28, 90, 365, 36600]));
    let s = series(x, &d, false, first);
    let [_, average, density, again, coverage] = s.lines;
    // The same days in all three, so a change can be followed down the page.
    for (title, unit, lines, range, first) in [
        ("Pace", unit.speed_short(), vec![("Pace", average)], None, 0),
        (
            "Lookups per 1,000",
            "per 1,000",
            vec![("Lookups", density), ("Repeated", again)],
            None,
            1,
        ),
        (
            "Coverage at the time",
            "%",
            vec![("Coverage", coverage)],
            None,
            3,
        ),
    ] {
        rows.push(head(title));
        let range = if first == 3 {
            // A book is rarely below half known. Show the part that moves.
            let low = lines[0].1.iter().flatten().copied().fold(100., f64::min);
            Some(((low - 2.).max(0.).floor(), 100.))
        } else {
            range
        };
        Plot {
            at: s.at.clone(),
            picks: s.picks.clone(),
            unit,
            lines: lines
                .into_iter()
                .map(|(name, values)| Line { name, values })
                .collect(),
            bars: false,
            range,
            first,
        }
        .show(x.v, rows)
    }
    rows.push(line("Every point covers the 28 days before it."));
    let goal = goal::offer(
        "Set a lookup goal",
        json!({"metric":"Independence","scope":"language","books":[],"label":"","rule":"silent/10h/28"}),
        sum.density()
            .map_or(5, |v| (v * 0.8).floor().max(1.) as i64),
        "Lookups",
    );
    rows.push(buttons(vec![
        goal.clone(),
        button(
            "Difficult words",
            json!({"tab":"Difficult words","open":"","page":0}),
            false,
        ),
    ]));
    rows.push(head("Sessions"));
    sessions(x, &d, day, rows);
    let (from, to) = x.span();
    let line = days(from.max(first), to);
    let values = line
        .iter()
        .map(|day| (window(x, &d, *day, false).density(), None))
        .collect();
    let before = window(x, &d, day - WINDOW, false).density();
    Ok(boards::lookups(
        x,
        &d,
        first,
        &seen,
        boards::Trend {
            days: &line,
            values,
            unit: "per 1,000",
            digits: 1,
            name: "Lookups",
        },
        before,
        day,
        goal,
    ))
}

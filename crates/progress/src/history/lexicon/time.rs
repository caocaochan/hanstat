//! Where the time went, without counting a minute twice.
//!
//! **Precedence.** A minute can be claimed by two records: a review done while
//! the reader's clock ran, a card made from an open book. The more specific one
//! keeps it: reviewing, then mining, then reading along, listening, and silent
//! reading last. What a specific record takes is subtracted from the reading
//! session it falls in, never from more than the session measured.
//!
//! **Uncertainty.** A session knows its start, its end and its measured time,
//! not where its pauses were. An overlap that could have been in a pause is
//! still subtracted, and reported. Totals without a session cannot be compared
//! at all, and are reported too.
//!
//! **Mining** is time spent making cards: stretches of activity on the Saved
//! words page and in the card editor, and the time from opening a word to sending its card.
use super::{ui::*, *};

/// Longer without input ends a stretch.
pub(super) const IDLE: i64 = 60_000;
/// A card counts at most this much time after its word was opened.
const CARD: i64 = 120_000;
const KINDS: [&str; 5] = [
    "Silent reading",
    "Reading along",
    "Listening",
    "Reviewing",
    "Mining",
];

pub(super) type Span = (i64, i64);
/// Joined, sorted and without gaps shorter than nothing.
pub(super) fn merge(mut v: Vec<Span>) -> Vec<Span> {
    v.retain(|s| s.1 > s.0);
    v.sort_unstable();
    let mut out: Vec<Span> = vec![];
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
/// The time `a..b` shares with merged spans.
pub(super) fn shared(spans: &[Span], a: i64, b: i64) -> i64 {
    let from = spans.partition_point(|s| s.1 <= a);
    spans[from..]
        .iter()
        .take_while(|s| s.0 < b)
        .map(|s| s.1.min(b) - s.0.max(a))
        .sum()
}
/// Stretches of activity in sorted moments, a pause over [`IDLE`] ending one.
pub(super) fn stretches(mut at: Vec<i64>) -> Vec<Span> {
    at.sort_unstable();
    let mut out: Vec<Span> = vec![];
    for t in at {
        match out.last_mut() {
            Some(l) if t - l.1 <= IDLE => l.1 = t,
            _ => out.push((t, t)),
        }
    }
    out.retain(|s| s.1 - s.0 >= 1000);
    out
}
/// Stores the activity of one visit. `touches` are moments of input.
pub(in super::super) fn record(c: &Connection, v: &Value) -> Result<()> {
    if meta(c, "paused")? == "1" {
        return Ok(());
    }
    let now = v["clock"]["at"].as_i64().ok_or("Missing timestamp")?;
    let touches = v["touches"]
        .as_array()
        .ok_or("Missing activity")?
        .iter()
        .filter_map(Value::as_i64)
        .filter(|t| (0..=now).contains(t))
        .collect();
    for (a, b) in stretches(touches) {
        let mut clock = v["clock"].clone();
        clock["at"] = json!(b);
        events::event(
            c,
            &json!({"kind":"mining","lang":v["lang"],"clock":clock,
                "extra":{"duration":(b-a).min(86_400_000),"reason":required(v,"source")?}}),
        )?;
    }
    Ok(())
}

#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Day {
    /// Milliseconds by [`KINDS`].
    pub ms: [i64; 5],
    /// Subtracted although it may have fallen in a pause.
    pub unsure: i64,
    /// Reading and listening without a session to compare.
    pub loose: i64,
    /// Cards made without a recorded start.
    pub untimed: usize,
}
impl Day {
    fn add(&mut self, o: &Self) {
        for (a, b) in self.ms.iter_mut().zip(o.ms) {
            *a += b
        }
        self.unsure += o.unsure;
        self.loose += o.loose;
        self.untimed += o.untimed;
    }
    fn total(&self) -> i64 {
        self.ms.iter().sum()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mined {
    pub day: i32,
    pub span: Span,
    pub word: String,
    pub reason: String,
}
/// Every recorded stretch of card making in the range.
pub(super) fn mining(
    c: &Connection,
    lang: &str,
    from: i32,
    to: i32,
) -> Result<(Vec<Mined>, Map<i32, usize>)> {
    let mut stmt = c.prepare(
        "SELECT day,at_ms,kind,word,payload FROM events WHERE lang=? AND day BETWEEN ? AND ? AND kind IN ('mining','lookup','card') ORDER BY at_ms",
    )?;
    let mut out = vec![];
    let mut untimed = Map::<i32, usize>::new();
    let mut opened = Map::<String, i64>::new();
    let rows = stmt.query_map(params![lang, from, to], |r| {
        Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut untimed_cards: Vec<(i32, i64)> = vec![];
    for row in rows {
        let (day, at, kind, word, raw) = row?;
        let key = events::norm_word(lang, &word);
        match kind.as_str() {
            "lookup" => {
                opened.insert(key, at);
            }
            "card" => match opened.remove(&key).filter(|t| at - t <= 10 * 60_000) {
                Some(t) => out.push(Mined {
                    day,
                    span: (t.max(at - CARD), at),
                    word,
                    reason: "card".into(),
                }),
                // Sent from Saved words, where the visit itself is timed.
                None => {
                    *untimed.entry(day).or_default() += 1;
                    untimed_cards.push((day, at));
                }
            },
            _ => {
                let f: events::Fact = serde_json::from_str(&raw)?;
                out.push(Mined {
                    day,
                    span: (at - i64::from(f.extra.duration), at),
                    word: String::new(),
                    reason: f.extra.reason,
                })
            }
        }
    }
    let visits = merge(
        out.iter()
            .filter(|m| m.reason != "card")
            .map(|m| m.span)
            .collect(),
    );
    if !visits.is_empty() {
        for (day, at) in untimed_cards {
            if shared(&visits, at - 1000, at + 1) > 0
                && let Some(n) = untimed.get_mut(&day)
            {
                *n = n.saturating_sub(1)
            }
        }
    }
    Ok((out, untimed))
}
/// Reviews of the range as spans, and how many had no duration.
#[allow(clippy::type_complexity)]
fn reviews(
    c: &Connection,
    lang: &str,
    from: i32,
    to: i32,
) -> Result<(Vec<(i32, Span)>, usize, i32)> {
    let mut out = vec![];
    let (mut blank, mut scan) = (0, 0);
    let mut seen_reviews = Set::<(String, i64)>::new();
    for a in reviews::active(c, lang)?.values() {
        scan = scan.max(a.scanned_day);
        let guids: Map<i64, &str> = a
            .batch
            .cards
            .iter()
            .filter_map(|c| {
                c.guid
                    .as_deref()
                    .filter(|g| !g.is_empty())
                    .map(|g| (c.id, g))
            })
            .collect();
        for r in &a.batch.reviews {
            if r.rating == 0 || r.kind >= 4 || !(from..=to).contains(&r.day) {
                continue;
            }
            if let Some(&g) = guids.get(&r.card)
                && !seen_reviews.insert((g.to_owned(), r.id))
            {
                continue;
            }
            if r.duration == 0 {
                blank += 1
            } else {
                // The log keeps the moment a review was answered.
                out.push((r.day, (r.id - i64::from(r.duration), r.id)))
            }
        }
    }
    Ok((out, blank, scan))
}
/// Whole days, disjoint.
pub(super) fn split(
    c: &Connection,
    lang: &str,
    from: i32,
    to: i32,
    reviewed: &[(i32, Span)],
    mined: &[Mined],
    untimed: &Map<i32, usize>,
) -> Result<Map<i32, Day>> {
    let mut out = Map::<i32, Day>::new();
    let mut stmt = c.prepare(
        "SELECT day,sum(ms),sum(listening),sum(CASE WHEN covered THEN 0 ELSE ms+listening END) FROM native_days WHERE lang=? AND day BETWEEN ? AND ? GROUP BY day",
    )?;
    for row in stmt.query_map(params![lang, from, to], |r| {
        Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })? {
        let (day, read, heard, loose) = row?;
        out.insert(
            day,
            Day {
                ms: [read, 0, heard, 0, 0],
                loose,
                ..Default::default()
            },
        );
    }
    // Sentences heard to the end with the page open. Read aloud with the app
    // in the background leaves none.
    let mut stmt = c.prepare(
        "SELECT day,sum(json_extract(payload,'$.extra.duration')) FROM events WHERE lang=? AND day BETWEEN ? AND ? AND kind='span' AND json_extract(payload,'$.extra.reason')='audio' GROUP BY day",
    )?;
    for row in stmt.query_map(params![lang, from, to], |r| {
        Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?))
    })? {
        let (day, along) = row?;
        if let Some(d) = out.get_mut(&day) {
            let n = along.min(d.ms[2]);
            d.ms[1] = n;
            d.ms[2] -= n;
        }
    }
    // Two devices can review at once. Elapsed time is what counts.
    let study = merge(reviewed.iter().map(|r| r.1).collect());
    let mut before = vec![];
    for (day, (a, b)) in {
        let mut v = reviewed.to_vec();
        v.sort_unstable_by_key(|r| r.1);
        v
    } {
        let start = before.last().map_or(a, |s: &Span| s.1.max(a));
        if b > start {
            out.entry(day).or_default().ms[3] += b - start;
            before.push((start, b));
        }
    }
    let mut own = mined.to_vec();
    own.sort_by_key(|m| m.span);
    let mut last = i64::MIN;
    let mut claimed = study.clone();
    for m in &own {
        let a = m.span.0.max(last);
        if m.span.1 > a {
            out.entry(m.day).or_default().ms[4] += m.span.1 - a - shared(&study, a, m.span.1);
            claimed.push((a, m.span.1));
            last = m.span.1;
        }
    }
    for (day, n) in untimed.iter().filter(|x| *x.1 > 0) {
        out.entry(*day).or_default().untimed = *n
    }
    let claimed = merge(claimed);
    // Sweep native sessions in start order. In each overlap group, count
    // the union of the clocks left after reviews and mining. A pause in
    // either session makes the exact overlap uncertain.
    let mut through = i64::MIN;
    let mut counted = 0;
    let mut pauses = 0;
    let mut stmt = c.prepare(
        "SELECT day,started,ended,ms+listening FROM native WHERE lang=? AND day BETWEEN ? AND ? AND session!='' AND ended>started
         ORDER BY started,ended DESC,book,session",
    )?;
    for row in stmt.query_map(params![lang, from, to], |r| {
        Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })? {
        let (day, a, b, active) = row?;
        if active <= 0 {
            continue;
        }
        let Some(d) = out.get_mut(&day) else { continue };
        if a >= through {
            counted = 0;
            pauses = 0;
        }
        let end = through.clamp(a, b);
        let overlap = end - a - shared(&claimed, a, end);
        let study = shared(&claimed, a, b);
        let pause = (b - a - active).max(0);
        // Never subtract a review twice, or more reading than the earlier
        // sessions actually contributed. Preserve the existing priority order.
        let mut take = (study + overlap.min(counted)).min(active);
        let certain = (study + (overlap - pauses).max(0) - pause).max(0);
        d.unsure += (take - certain).max(0);
        pauses += pause;
        through = through.max(b);
        counted += active - take;
        for i in [0, 2, 1] {
            let n = take.min(d.ms[i]);
            d.ms[i] -= n;
            take -= n;
        }
    }
    out.retain(|_, d| d.total() > 0 || d.untimed > 0);
    Ok(out)
}

/// First and last day of the period holding `day`.
pub(super) fn period(kind: &str, day: i32) -> (i32, i32) {
    period_with(kind, day, 0)
}
pub(super) fn period_with(kind: &str, day: i32, week_start: usize) -> (i32, i32) {
    match kind {
        "Day" => (day, day),
        "Month" => {
            let text = date(day);
            let first = day - (text[8..].parse::<i32>().unwrap_or(1) - 1);
            let next = first + 31;
            let over = date(next)[8..].parse::<i32>().unwrap_or(1) - 1;
            (first, next - over - 1)
        }
        "Year" => {
            let first =
                |y: i32| hanstat_stats::stats::parse_ymd(&format!("{y:04}-01-01")).unwrap_or(day);
            let y = date(day)[..4].parse::<i32>().unwrap_or(1970);
            (first(y), first(y + 1) - 1)
        }
        _ => {
            let off =
                (crate::schedule::weekday(day) as i32 - (week_start % 7) as i32).rem_euclid(7);
            let first = day - off;
            (first, first + 6)
        }
    }
}
fn say(ms: i64) -> String {
    if ms > 0 { duration(ms) } else { "0".into() }
}
pub(super) fn show(
    x: &Ctx,
    shelf: Option<&shelf::Shelf>,
    need: &mut bool,
    out: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    let kind = x.text("span", "Day");
    rows.push(choices(x.v, "span", &["Day", "Week", "Month"]));
    let count = if kind == "Day" { 14 } else { 12 };
    let ws = board::week_start(x);
    let mut spans = vec![];
    let mut day = x.end;
    for _ in 0..count {
        let p = period_with(kind, day, ws);
        spans.push(p);
        day = p.0 - 1;
    }
    let (from, to) = (spans.last().unwrap().0, spans[0].1.min(x.today));
    let (reviewed, blank, scan) = reviews(x.c, x.lang, from, to)?;
    let (mined, untimed) = mining(x.c, x.lang, from, to)?;
    let days = split(x.c, x.lang, from, to, &reviewed, &mined, &untimed)?;
    let sum = |a: i32, b: i32| {
        let mut d = Day::default();
        for x in days.range(a..=b) {
            d.add(x.1)
        }
        d
    };
    let all = sum(from, to);
    let hide = x.num("hide", 0);
    let on = |i: usize| hide & (1 << i) == 0;
    let mut nav = vec![button(
        "Earlier",
        json!({"end":from-1,"at":null,"page":0}),
        false,
    )];
    if x.end < x.today {
        nav.push(button(
            "Later",
            json!({"end":(to+(to-from)+1).min(x.today),"at":null,"page":0}),
            false,
        ));
        nav.push(button(
            "Today",
            json!({"end":x.today,"at":null,"page":0}),
            false,
        ))
    }
    rows.push(buttons(nav));
    rows.push(head(format!(
        "{} from {} to {}",
        say(all.total()),
        date(from),
        date(to)
    )));
    let active = all.total() - all.ms[2];
    if all.total() > 0 {
        let share = |n: i64| format!("{:.0}%", 100. * n as f64 / all.total() as f64);
        rows.push(line(format!(
            "Active study {} · listening only {}\nReading and listening {} · reviewing {} · mining {}",
            say(active),
            say(all.ms[2]),
            share(all.ms[0] + all.ms[1] + all.ms[2]),
            share(all.ms[3]),
            share(all.ms[4])
        )));
    }
    rows.push(json!({"legend":true,"buttons":(KINDS.iter().enumerate().map(|(i,l)|button(format!("{l} {}",say(all.ms[i])),json!({"hide":hide^(1<<i)}),on(i))).collect::<Vec<_>>())}));
    let shown = |d: &Day| {
        let mut ms = d.ms;
        for (i, n) in ms.iter_mut().enumerate() {
            if !on(i) {
                *n = 0
            }
        }
        ms
    };
    out["board"] = board(x, kind, &spans, &sum, scan);
    let max = spans
        .iter()
        .map(|p| shown(&sum(p.0, p.1)).iter().sum::<i64>() / 1000)
        .max()
        .unwrap_or(1)
        .max(1);
    let at = x.num("at", -1);
    for &(a, b) in &spans {
        let d = sum(a, b);
        let ms = shown(&d);
        let name = match kind {
            "Day" => date(a),
            "Month" => date(a)[..7].to_owned(),
            _ => format!("{} – {}", date(a), date(b)),
        };
        let parts = ms
            .iter()
            .zip(KINDS)
            .filter(|p| *p.0 > 0)
            .map(|(n, l)| format!("{} {}", l.to_lowercase(), say(*n)))
            .collect::<Vec<_>>();
        let open = at == a;
        rows.push(json!({"bar":ms.map(|n|n/1000),"max":max,
            "label":format!("{name} · {}{}",say(ms.iter().sum()),if parts.is_empty(){String::new()}else{format!("\n{}",parts.join(" · "))}),
            "patch":{"at":if open{Value::Null}else{json!(a)},"page":0}}));
        if open {
            detail(x, shelf, need, (a, b.min(x.today)), &d, &mined, rows)?
        }
    }
    // What is missing, and what could not be told apart.
    rows.push(head("What this covers"));
    if scan == 0 {
        rows.push(json!({"label":"Reviewing · no review history imported","buttons":[button("Import reviews",json!({"tab":"Import","page":0}),false)]}))
    } else if scan < to {
        rows.push(json!({"label":format!("Reviewing · known until {}. Later reviews are missing here.",date(scan)),"buttons":[button("Import",json!({"tab":"Import","page":0}),false)]}))
    }
    if blank > 0 {
        rows.push(line(format!(
            "Reviewing · {} without a duration left out",
            plural(blank, "review")
        )))
    }
    if meta(x.c, "detail")? != "1" {
        rows.push(line(
            "Reading along · only told apart from listening while detailed reading history is on",
        ))
    } else {
        rows.push(line(
            "Reading along · read aloud with the page open. The rest of read aloud is listening.",
        ))
    }
    let first = x.c.query_row(
        "SELECT min(day) FROM daily WHERE lang=? AND kind='mining'",
        [x.lang],
        |r| r.get::<_, Option<i32>>(0),
    )?;
    rows.push(line(match first {
        Some(d) => format!("Mining · Saved words and card editor visits since {}, pauses over a minute left out, and up to 2 minutes for each card made from a word", date(d)),
        None => "Mining · no Saved words or card editor visit recorded yet. A card made from a word counts up to 2 minutes.".into(),
    }));
    if all.untimed > 0 {
        rows.push(line(format!(
            "Mining · {} without a recorded time",
            plural(all.untimed, "card")
        )))
    }
    rows.push(line("A minute claimed twice counts once: reviewing first, then mining, reading along, listening, silent reading."));
    if all.unsure >= 60_000 {
        rows.push(line(format!(
            "Up to {} taken off reading for overlaps may have been a pause instead",
            say(all.unsure)
        )))
    }
    if all.loose >= 60_000 {
        rows.push(line(format!(
            "{} of reading has no start and end, so overlaps there cannot be seen",
            say(all.loose)
        )))
    }
    Ok(())
}
/// The chosen period, before anything is hidden. A switch changes what is drawn
/// and the amount shown, never the totals.
fn board(
    x: &Ctx,
    kind: &str,
    spans: &[Span32],
    sum: &impl Fn(i32, i32) -> Day,
    scan: i32,
) -> Value {
    use super::board::*;
    const NAMES: [(&str, &str); 5] = [
        ("Silent reading", "accent"),
        ("Reading along", "blue"),
        ("Listening", "yellow"),
        ("Reviewing", "green"),
        ("Making cards", "red"),
    ];
    let at = x.num("at", -1);
    let here = spans.iter().position(|p| p.0 == at).unwrap_or(0);
    let (a, b) = spans[here];
    let d = sum(a, b);
    let total = d.total();
    let hide = x.num("hide", 0);
    let on = |i: usize| hide & (1 << i) == 0;
    let seen = (0..5).filter(|&i| on(i)).map(|i| d.ms[i]).sum::<i64>();
    let name = |a: i32, b: i32| match kind {
        "Day" => format!("{}, {}", journal::weekday(a), dm(a)),
        "Month" => journal::month_name(a),
        _ => between(a, b, x.today),
    };
    let when = match (kind, x.today - b) {
        ("Day", 0) => "Today".to_owned(),
        ("Day", 1) => "Yesterday".into(),
        ("Day", _) => journal::weekday(a).into(),
        _ if (a..=b).contains(&x.today) => format!("This {}", kind.to_lowercase()),
        _ => String::new(),
    };
    let mut out = Board::new("Where my time went");
    let go = |label: &str, end: i32| button(label, json!({"end":end,"at":null,"page":0}), false);
    out.set("period", json!({"label":if kind=="Day" {format!("{} {}",ymd(a).2,journal::month_name(a).split(' ').next().unwrap_or_default())} else {name(a,b)},
        "prev":go("",a-1),"next":if b<x.today {go("",period(kind,b+1).1.min(x.today))} else {Value::Null},
        "menu":(["Day","Week","Month"].iter().map(|k| button(k,json!({"span":k,"at":null,"page":0}),*k==kind)).chain((b<x.today).then(|| go("Today",x.today))).collect::<Vec<_>>())}));
    out.put("top", json!({"value":format!("{} total",if total>0{minutes(total)}else{"0 min".into()}),"right":when,"tone":"accent",
        "sub":format!("{} active · {} listening only",if total>d.ms[2]{minutes(total-d.ms[2])}else{"0 min".into()},if d.ms[2]>0{minutes(d.ms[2])}else{"0 min".into()})}));
    let parts = (0..5)
        .map(|i| {
            // Without a review scan nothing is known about reviewing.
            let missing = i == 3 && scan == 0;
            let text = if missing { "Not imported".into() } else if d.ms[i] > 0 { minutes(d.ms[i]) } else { "0 min".to_owned() };
            json!({"id":KINDS[i],"label":NAMES[i].0,"tone":NAMES[i].1,"on":on(i),"n":d.ms[i],"value":text,
                "say":format!("{} · {text}{}",NAMES[i].0,if on(i){""}else{" · hidden from the chart"}),
                "patch":if missing {json!({"tab":"Import","page":0})} else {json!({"hide":hide^(1<<i)})}})
        })
        .collect::<Vec<_>>();
    out.put("split", json!({"parts":parts}));
    out.put("keys", json!({"parts":parts}));
    let share = |n: i64| {
        if total > 0 {
            format!("{:.0}%", 100. * n as f64 / total as f64)
        } else {
            "–".into()
        }
    };
    let shown = format!(
        "{} shown",
        if seen > 0 {
            minutes(seen)
        } else {
            "0 min".into()
        }
    );
    let whole = if kind == "Day" {
        button("View whole day", json!({"day":a}), false)
    } else {
        button(
            "Show the days",
            json!({"span":"Day","end":b.min(x.today),"at":null}),
            false,
        )
    };
    // On a phone the card is far below, so its two essentials stand here too.
    out.put(
        "foot",
        json!({"narrow":true,"title":"","sub":shown,"button":whole}),
    );
    out.side(
        (
            "hourglass",
            if hide == 0 {
                "All activities"
            } else {
                "Some activities"
            },
        ),
        &shown,
        "Overlapping time counted once",
        vec![
            fact("Reading and audio", share(d.ms[0] + d.ms[1] + d.ms[2])),
            fact(
                "Reviewing",
                if scan == 0 {
                    "–".into()
                } else {
                    share(d.ms[3])
                },
            ),
            fact("Making cards", share(d.ms[4])),
        ],
        whole.clone(),
        more("How time is counted"),
    );
    let most = spans
        .iter()
        .map(|p| sum(p.0, p.1).total())
        .max()
        .unwrap_or(1)
        .max(1);
    let list = spans[here + 1..]
        .iter()
        .filter_map(|&(a, b)| {
            let d = sum(a, b);
            if d.total() < 60_000 {
                return None;
            }
            let read = d.ms[0] + d.ms[1];
            let words = [(read, "reading"), (d.ms[2], "listening"), (d.ms[3], "reviews"), (d.ms[4], "cards")];
            let some = words.iter().filter(|w| w.0 >= 60_000).collect::<Vec<_>>();
            let sub = match some[..] {
                [] => "Mixed study".to_owned(),
                [(_, "reviews")] => "Reviews only".to_owned(),
                [(_, "reading")] => "Reading only".into(),
                _ => some.iter().take(3).map(|w| format!("{} {}", minutes(w.0), w.1)).collect::<Vec<_>>().join(" · "),
            };
            Some(json!({"icon":"calendar","title":name(a,b),"sub":sub,"value":minutes(d.total()),"bar":d.total() as f64/most as f64,"tone":"blue",
                "button":button("Show",json!({"at":a}),false)}))
        })
        .take(LONG)
        .collect();
    let title = match kind {
        "Day"
            if spans
                .get(here + 3)
                .is_some_and(|p| p.0 >= period("Week", a).0) =>
        {
            "Earlier this week"
        }
        "Day" => "Earlier days",
        "Week" => "Earlier weeks",
        _ => "Earlier months",
    };
    out.shelf(title, more("See all"), list, 3);
    out.links(
        "Related reports",
        vec![
            link("review", "Show reviews", "Anki Today"),
            link("book", "Reading activity", "Activity"),
            link("add-card", "From lookup to review", "Mining"),
        ],
    );
    out.0
}
type Span32 = (i32, i32);
fn title(reason: &str) -> &'static str {
    if reason == "card editor" {
        "Card editor"
    } else {
        "Saved words"
    }
}
/// The records behind one period.
fn detail(
    x: &Ctx,
    shelf: Option<&shelf::Shelf>,
    need: &mut bool,
    (a, b): (i32, i32),
    d: &Day,
    mined: &[Mined],
    rows: &mut Vec<Value>,
) -> Result<()> {
    if a == b {
        rows.push(buttons(vec![button("Whole day", json!({"day":a}), false)]))
    }
    if d.ms[0] + d.ms[1] + d.ms[2] > 0 {
        let Some(s) = shelf else {
            *need = true;
            rows.push(line("Reading Library analysis…"));
            return Ok(());
        };
        let mut stmt = x.c.prepare(
            "SELECT coalesce(a.book,n.book),sum(ms),sum(listening) FROM native_days n LEFT JOIN aliases a ON a.old=n.book WHERE lang=? AND day BETWEEN ? AND ? GROUP BY 1 HAVING sum(ms)+sum(listening)>0 ORDER BY sum(ms)+sum(listening) DESC",
        )?;
        for row in stmt.query_map(params![x.lang, a, b], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })? {
            let (id, read_ms, heard) = row?;
            let time = format!("read {} · listened {}", say(read_ms), say(heard));
            match s.live(&id) {
                Some(i) => rows.push(book(
                    &id,
                    format!("{}\n{time}", s.books[i].info.title),
                    vec![open(&id)],
                )),
                None => {
                    let title = x.book_name(None, &id, "A removed book");
                    rows.push(line(format!("{title} · {time}")))
                }
            }
        }
    }
    if d.ms[3] > 0 {
        rows.push(json!({"label":format!("Reviewing · {}",say(d.ms[3])),"buttons":[button("Show reviews",json!({"tab":"Anki Today","end":b,"at":null,"page":0}),false)]}))
    }
    for m in mined.iter().filter(|m| (a..=b).contains(&m.day)) {
        let time = say(m.span.1 - m.span.0);
        rows.push(if m.word.is_empty() {
            line(format!("{} · {} · {time}", date(m.day), title(&m.reason)))
        } else {
            item(
                format!("{} · card for {} · {time}", date(m.day), m.word),
                &m.word,
            )
        })
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    const HOUR: i64 = 3_600_000;
    const D: i32 = 20000;
    fn at(h: f64) -> i64 {
        i64::from(D) * 86_400_000 + (h * HOUR as f64) as i64
    }
    fn session(
        db: &mut Store,
        book: &str,
        from: f64,
        to: f64,
        ms: i64,
        listening: i64,
    ) -> Result<()> {
        db.apply(json!({"op":"native","lang":"zh","book":book,"rows":[
            {"day":D,"ms":ms,"listening":listening},
            {"day":D,"session":format!("s-{book}"),"started":at(from),"ended":at(to),"ms":ms,"listening":listening}]}))?;
        Ok(())
    }
    #[test]
    fn progress_time_trims_idle_stretches() {
        let v = stretches(vec![90_000, 0, 30_000, 200_000, 230_000, 400_000]);
        assert_eq!(v, [(0, 90_000), (200_000, 230_000)]);
    }
    #[test]
    fn progress_time_never_counts_a_minute_twice() -> Result<()> {
        let mut db = Store::open(Path::new(":memory:"))?;
        db.apply(json!({"op":"settings","detail":true}))?;
        // Two hours by the clock, 90 min read, 30 min listened: no pause.
        session(&mut db, "a", 8., 10., 90 * 60_000, 30 * 60_000)?;
        // One hour by the clock, half of it paused.
        session(&mut db, "b", 12., 13., 30 * 60_000, 0)?;
        db.apply(json!({"op":"event","kind":"span","lang":"zh","book":"a","session":"s-a","clock":{"at":at(9.)},
            "extra":{"start":0,"end":3,"units":1,"duration":20*60_000,"reason":"audio"}}))?;
        // Reviews: 10 min inside a, 5 min at the same moment on another device.
        let reviewed = vec![
            (D, (at(8.5), at(8.5) + 600_000)),
            (D, (at(8.5), at(8.5) + 300_000)),
            (D, (at(20.), at(20.) + 60_000)),
        ];
        // A card within the review, one in b, a visit on its own.
        let card = |a: i64, b: i64, w: &str| Mined {
            day: D,
            span: (a, b),
            word: w.into(),
            reason: "card".into(),
        };
        let mined = vec![
            card(at(8.5) + 540_000, at(8.5) + 660_000, "词"),
            card(at(12.2), at(12.2) + 120_000, "书"),
            card(at(15.), at(15.) + 240_000, ""),
        ];
        let days = split(&db.0, "zh", D, D, &reviewed, &mined, &Map::from([(D, 2)]))?;
        let d = &days[&D];
        let min = |n: i64| n * 60_000;
        // Reviewing 11, mining 1+2+4. 11 min leave book a, 2 leave b.
        assert_eq!(d.ms, [min(120 - 13), min(20), min(10), min(11), min(7)]);
        assert_eq!((d.unsure, d.loose, d.untimed), (min(2), 0, 2));
        let elapsed = min(120) + min(30) + min(1) + min(4);
        assert_eq!(d.total(), elapsed);
        Ok(())
    }
    #[test]
    fn progress_time_page_mining_and_notices() -> Result<()> {
        let mut db = Store::open(Path::new(":memory:"))?;
        session(&mut db, "a", 8., 9., 40 * 60_000, 0)?;
        db.apply(json!({"op":"native","lang":"zh","book":"old","rows":[{"day":D,"ms":600_000}]}))?;
        db.apply(json!({"op":"native","lang":"zh","book":"comic:c","title":"名侦探柯南","rows":[{"day":D,"ms":300_000}]}))?;
        db.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":"阅读","book":"a","clock":{"at":at(10.)}}))?;
        db.apply(json!({"op":"event","kind":"card","lang":"zh","word":"閱讀","clock":{"at":at(10.)+45_000}}))?;
        db.apply(
            json!({"op":"event","kind":"card","lang":"zh","word":"别","clock":{"at":at(11.)}}),
        )?;
        let touches = (0..=30)
            .map(|i| at(14.) + i * 10_000)
            .chain([at(16.)])
            .collect::<Vec<_>>();
        db.apply(json!({"op":"mining","lang":"zh","source":"saved words","touches":touches,"clock":{"at":at(16.)}}))?;
        let q = json!({"op":"lexicon","lang":"zh","tab":"Time","today":D,"span":"Day"});
        let v = db.apply(q.clone())?.to_string();
        for text in [
            "silent reading 55 min",
            "mining 5 min",
            "Mining 5 min",
            "no review history imported",
            "1 card without a recorded time",
            "15 min of reading has no start and end",
            "detailed reading history is on",
        ] {
            assert!(v.contains(text), "{text}\n{v}")
        }
        // Weeks and months hold the same total.
        for span in ["Week", "Month"] {
            let mut q = q.clone();
            q["span"] = json!(span);
            assert!(db.apply(q)?.to_string().contains("1h 0m from"), "{span}");
        }
        // The records behind a day.
        let mut open = q;
        open["at"] = json!(D);
        let v = db.view(open.clone(), None)?;
        assert_eq!(v["need"], "shelf");
        let v = db.view(open, Some(&shelf::Shelf::default()))?.to_string();
        assert!(
            v.contains("card for 閱讀 · 45s")
                && v.contains("Saved words · 5 min")
                && v.contains("A removed book · read 10 min")
                && v.contains("名侦探柯南 · read 5 min"),
            "{v}"
        );
        // A deleted book that saved its title shows its name with a "(not in Library)" indicator,
        // and deleting its reading stats removes the saved title too.
        db.apply(json!({"op":"native","lang":"zh","book":"deleted_named","title":"Example Book","rows":[{"day":D,"ms":600_000}]}))?;
        let mut open2 =
            json!({"op":"lexicon","lang":"zh","tab":"Time","today":D,"span":"Day","at":D});
        let v2 = db
            .view(open2.clone(), Some(&shelf::Shelf::default()))?
            .to_string();
        assert!(
            v2.contains("Example Book (not in Library) · read 10 min"),
            "{v2}"
        );
        db.apply(json!({"op":"native","lang":"zh","book":"deleted_named","rows":[]}))?;
        let v3 = db
            .view(open2.take(), Some(&shelf::Shelf::default()))?
            .to_string();
        assert!(!v3.contains("Example Book"), "{v3}");
        Ok(())
    }
    #[test]
    fn progress_time_simultaneous_devices_share_elapsed_reading() -> Result<()> {
        let mut db = Store::open(Path::new(":memory:"))?;
        session(&mut db, "a", 8., 9., HOUR, 0)?;
        session(&mut db, "b", 8., 9., HOUR, 0)?;
        let days = split(&db.0, "zh", D, D, &[], &[], &Map::new())?;
        assert_eq!(days[&D].total(), HOUR);
        session(&mut db, "b", 8.5, 9.5, HOUR, 0)?;
        let days = split(&db.0, "zh", D, D, &[], &[], &Map::new())?;
        assert_eq!(days[&D].total(), HOUR * 3 / 2);
        // All three sources share this quarter-hour. Reviewing takes priority.
        let reviews = [(D, (at(8.5), at(8.75)))];
        let days = split(&db.0, "zh", D, D, &reviews, &[], &Map::new())?;
        assert_eq!(days[&D].ms, [HOUR * 5 / 4, 0, 0, HOUR / 4, 0]);
        Ok(())
    }
    #[test]
    fn progress_time_board_keeps_totals_when_a_part_is_hidden() {
        let x = |v: &'static str| serde_json::from_str::<Value>(v).unwrap();
        let c = Connection::open_in_memory().unwrap();
        let day = Day {
            ms: [40, 20, 10, 15, 5].map(|n| n * 60_000),
            ..Default::default()
        };
        for (v, shown) in [("{}", "90 min shown"), (r#"{"hide":4}"#, "80 min shown")] {
            let v = x(v);
            let ctx = Ctx {
                c: &c,
                lang: "zh",
                l: hanstat_reading_core::lang::Lang::Zh,
                v: &v,
                today: D,
                end: D,
            };
            let b = board(
                &ctx,
                "Day",
                &[(D, D), (D - 1, D - 1)],
                &|_, _| day.clone(),
                D,
            );
            assert_eq!(b["main"][0]["value"], "90 min total");
            assert_eq!(b["main"][0]["sub"], "80 min active · 10 min listening only");
            assert_eq!(b["side"]["value"], shown);
            assert_eq!(b["side"]["facts"][0]["value"], "78%");
            assert_eq!(b["main"][1]["parts"][2]["n"], 600_000);
            assert_eq!(b["main"][1]["parts"][2]["on"], shown == "90 min shown");
        }
        // No scan is not a zero.
        let v = json!({});
        let ctx = Ctx {
            c: &c,
            lang: "zh",
            l: hanstat_reading_core::lang::Lang::Zh,
            v: &v,
            today: D,
            end: D,
        };
        let b = board(&ctx, "Day", &[(D, D)], &|_, _| day.clone(), 0);
        assert_eq!(b["main"][2]["parts"][3]["value"], "Not imported");
        assert_eq!(b["main"][2]["parts"][3]["patch"]["tab"], "Import");
    }
    #[test]
    fn progress_time_periods() {
        let d = hanstat_stats::stats::parse_ymd("2024-02-17").unwrap();
        let show = |k| {
            let (a, b) = period(k, d);
            (date(a), date(b))
        };
        assert_eq!(show("Month"), ("2024-02-01".into(), "2024-02-29".into()));
        assert_eq!(show("Week"), ("2024-02-12".into(), "2024-02-18".into()));
    }
}

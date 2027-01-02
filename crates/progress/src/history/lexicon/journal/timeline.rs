//! One line through reading, books, goals, words and achievements, newest first.
//!
//! An entry has the identity of its fact (a day, a book, a goal, a word's first
//! gain), never of the event that delivered it, so a repeated import or sync
//! changes nothing. A group is named by its period, and its name is also the
//! anchor a client keeps in place while the group opens.
use super::*;

pub(super) const KINDS: [&str; 6] = [
    "Everything",
    "Reading",
    "Books",
    "Goals",
    "Words",
    "Achievements",
];
pub(super) const ZOOMS: [&str; 3] = ["Day", "Month", "Year"];
/// Totals of known words worth a line of their own.
const ROUND: usize = 500;

pub(super) struct Entry {
    pub day: i32,
    /// An index into [`KINDS`].
    pub kind: usize,
    pub row: Value,
}
/// The covers read on a day, longest first.
fn books_on(f: &Facts, s: &Shelf, from: i32, to: i32) -> Vec<(String, i64)> {
    let mut v = f
        .books
        .iter()
        .filter(|(id, _)| s.live(id).is_some())
        .filter_map(|(id, days)| {
            let n = days
                .range(from..=to)
                .map(|d| d.1.ms + d.1.heard_ms)
                .sum::<i64>();
            (n > 0).then(|| (id.clone(), n))
        })
        .collect::<Vec<_>>();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}
fn named_books_on(x: &Ctx, f: &Facts, s: &Shelf, from: i32, to: i32) -> Vec<(String, String)> {
    let mut v = f
        .books
        .iter()
        .filter_map(|(id, days)| {
            let n = days
                .range(from..=to)
                .map(|d| d.1.ms + d.1.heard_ms)
                .sum::<i64>();
            let name = (n > 0).then(|| title(x, s, id)).flatten()?;
            Some((n, id.clone(), name))
        })
        .collect::<Vec<_>>();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().map(|(_, id, name)| (id, name)).collect()
}
pub(super) fn covers(
    f: &Facts,
    s: &Shelf,
    from: i32,
    to: i32,
    most: usize,
) -> (Vec<String>, usize) {
    let v = books_on(f, s, from, to);
    let n = v.len();
    (v.into_iter().take(most).map(|b| b.0).collect(), n)
}
/// Finishes, goals, achievements and round vocabulary totals, by day.
pub(super) fn moments(x: &Ctx, s: &Shelf, f: &Facts) -> Result<Vec<Entry>> {
    let mut out = vec![];
    for (&day, v) in &f.finished {
        for &i in v {
            let info = &s.books[i].info;
            let mut t = format!("Finished\n{}", info.title);
            if let Some(d) = f.books.get(&info.id) {
                let ms = d.range(..=day).map(|d| d.1.ms + d.1.heard_ms).sum::<i64>();
                if ms > 0 {
                    t += &format!("\n{} of reading", duration(ms))
                }
            }
            out.push(Entry {
                day,
                kind: 2,
                row: book(&info.id, t, vec![open(&info.id)]),
            })
        }
    }
    for g in &f.goals {
        out.push(Entry { day: g.day, kind: 3, row: json!({"label":format!("Goal reached · {}",g.text),"buttons":[action("Open goals","goals")]}) })
    }
    for a in awards::kept(x)? {
        let row = json!({"label":format!("Achievement · {}",a.name()),"buttons":[button("Achievements",json!({"tab":"Achievements","page":0}),false)]});
        out.push(Entry {
            day: a.day,
            kind: 5,
            row,
        })
    }
    for (day, n) in rounds(f) {
        out.push(Entry {
            day,
            kind: 4,
            row: line(format!(
                "{} words learned since your first record",
                count(n as u64)
            )),
        })
    }
    Ok(out)
}
/// Round totals of learned words, on the day each was passed.
pub(super) fn rounds(f: &Facts) -> Map<i32, usize> {
    let (mut n, mut out) = (0, Map::new());
    for (&day, v) in &f.known {
        let before = n / ROUND;
        n += v.len();
        if n / ROUND > before {
            out.insert(day, n / ROUND * ROUND);
        }
    }
    out
}
fn named(v: &[String]) -> String {
    let mut t = v.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 8 {
        t += &format!(" and {} more", v.len() - 8)
    }
    t
}
/// The reading and the words of one day.
fn ordinary(x: &Ctx, f: &Facts, s: &Shelf, day: i32) -> Vec<Entry> {
    let mut out = vec![];
    let r = f.read(day);
    if r.any() {
        let (ids, _) = covers(f, s, day, day, 6);
        let named = named_books_on(x, f, s, day, day);
        let n = named.len();
        let mut t = duration(r.ms + r.heard_ms);
        if r.units + r.heard > 0 {
            t += &format!(
                " · {} {}",
                count((r.units + r.heard) as u64),
                f.unit.plural()
            )
        }
        if r.ms > 0 && r.heard_ms > 0 {
            t += &format!(" · {} of it listening", duration(r.heard_ms))
        }
        if f.goal_met(day) {
            t += " · daily goal met"
        }
        let shown = named.iter().take(6).collect::<Vec<_>>();
        let names = shown
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if !names.is_empty() {
            t += &format!("\n{names}")
        }
        if n > shown.len() {
            t += &format!("\nand {} more", n - shown.len())
        }
        let mut row = json!({"label":t,"patch":open_day(day)});
        if let [one] = ids.as_slice() {
            row["cover"] = json!(one)
        } else if !ids.is_empty() {
            row["covers"] = json!(ids)
        }
        out.push(Entry { day, kind: 1, row })
    }
    for (v, name) in [
        (f.known.get(&day), "new word"),
        (f.mature.get(&day), "word became mature"),
    ] {
        let Some(v) = v else { continue };
        let what = if name == "new word" {
            plural(v.len(), name)
        } else {
            format!(
                "{} word{} became mature",
                count(v.len() as u64),
                if v.len() == 1 { "" } else { "s" }
            )
        };
        out.push(Entry {
            day,
            kind: 4,
            row: json!({"label":format!("{what}\n{}",named(v)),"patch":open_day(day)}),
        })
    }
    out
}
fn key(zoom: &str, day: i32) -> String {
    match zoom {
        "Year" => date(day)[..4].to_owned(),
        "Month" => date(day)[..7].to_owned(),
        _ => date(day),
    }
}
/// What a month or a year amounts to.
pub(super) fn summary(f: &Facts, from: i32, to: i32) -> String {
    let mut r = Read::default();
    for d in f.days.range(from..=to) {
        r.add(*d.1)
    }
    let mut t = vec![];
    if r.any() {
        t.push(format!(
            "{} on {}",
            duration(r.ms + r.heard_ms),
            plural(f.days.range(from..=to).count(), "day")
        ));
        if r.units + r.heard > 0 {
            t.push(format!(
                "{} {}",
                count((r.units + r.heard) as u64),
                f.unit.plural()
            ))
        }
        if r.ms > 0 && r.heard_ms > 0 {
            t.push(format!("{} of it listening", duration(r.heard_ms)))
        }
    }
    for m in [
        Measure::Finished,
        Measure::Known,
        Measure::Mature,
        Measure::Goals,
    ] {
        let n = f.sum(m, from, to).0;
        if n > 0 {
            t.push(f.text(m, n))
        }
    }
    t.join(" · ")
}
pub(super) fn show(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    out: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    let zoom = x.text("line_zoom", "Day");
    let z = ZOOMS.iter().position(|k| *k == zoom).unwrap_or(0);
    let zoom = ZOOMS[z];
    let kind = x.text("line_kind", KINDS[0]);
    let k = KINDS.iter().position(|n| *n == kind).unwrap_or(0);
    rows.push(choices(x.v, "line_zoom", &ZOOMS));
    rows.push(choices(x.v, "line_kind", &KINDS));
    let to = |i: usize| json!({"line_zoom":ZOOMS[i],"page":0});
    out["zoom"] = json!({"in":z.checked_sub(1).map(to),"out":(z<2).then(||to(z+1))});
    let end = shown(x);
    let wanted = |e: &Entry| k == 0 || e.kind == k;
    let mut by = Map::<i32, Vec<Entry>>::new();
    for e in moments(x, s, f)?
        .into_iter()
        .filter(|e| e.day <= end && wanted(e))
    {
        by.entry(e.day).or_default().push(e)
    }
    // Days that hold only reading or words are built when they are shown.
    let mut days = by.keys().copied().collect::<Set<i32>>();
    if k <= 1 {
        days.extend(f.days.range(..=end).map(|d| *d.0))
    }
    if k == 0 || k == 4 {
        days.extend(
            f.known
                .range(..=end)
                .chain(f.mature.range(..=end))
                .map(|d| *d.0),
        )
    }
    out["board"] = boards::timeline(x, s, f, &days, k, zoom)?;
    let mut groups = Map::<std::cmp::Reverse<String>, (i32, i32)>::new();
    for d in days.iter().copied() {
        let g = groups
            .entry(std::cmp::Reverse(key(zoom, d)))
            .or_insert((d, d));
        g.1 = d
    }
    if end < x.today {
        rows.push(json!({"label":format!("Up to {}",date(end)),"buttons":[button("Newest",json!({"shown":x.today,"page":0}),false)]}))
    }
    if groups.is_empty() {
        rows.push(line(if k == 0 {
            "Nothing recorded yet. Open a book, and it starts here."
        } else {
            "Nothing of this kind yet."
        }));
        return Ok(());
    }
    let opened = x.v["opened"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let build = |d: i32, by: &mut Map<i32, Vec<Entry>>| {
        let mut v = ordinary(x, f, s, d)
            .into_iter()
            .filter(|e| wanted(e))
            .collect::<Vec<_>>();
        v.extend(by.remove(&d).unwrap_or_default());
        // Reading first, then what came of it.
        v.sort_by_key(|e| e.kind);
        v
    };
    let mut items = vec![];
    let page = x.num("page", 0).max(0) as usize;
    for (n, (std::cmp::Reverse(id), (a, b))) in groups.into_iter().enumerate() {
        let on_page = n / 25 == page;
        let mut group = json!({"key":id,"headline":z>0});
        if z == 0 {
            group["label"] = json!(format!("{} · {}", weekday(a), date(a)));
            group["strong"] = json!(true);
        } else {
            let is_open = opened.contains(&id.as_str());
            let name = if z == 1 { month_name(a) } else { id.clone() };
            let next = if is_open {
                opened
                    .iter()
                    .filter(|k| **k != id)
                    .copied()
                    .collect::<Vec<_>>()
            } else {
                opened.iter().copied().chain([id.as_str()]).collect()
            };
            group["label"] = json!(name);
            group["buttons"] = json!([
                button(
                    if is_open { "Close" } else { "Open" },
                    json!({"opened":next}),
                    is_open
                ),
                button(
                    "Recap",
                    json!({"tab":"Recap","recap_by":zoom,"shown":b.min(x.today),"page":0}),
                    false
                ),
            ]);
        }
        let mut block = vec![group];
        if on_page && z == 0 {
            block.extend(
                build(a, &mut by)
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| keyed(e.row, &id, i)),
            )
        } else if on_page {
            let (from, to) = time::period(zoom, a);
            let to = to.min(end);
            if k <= 1 {
                block.push(line(summary(f, from, to)));
                let (ids, n) = covers(f, s, from, to, 12);
                if !ids.is_empty() {
                    let mut row = json!({"covers":ids});
                    if n > ids.len() {
                        row["label"] = json!(format!("{} of {} books", ids.len(), n))
                    }
                    block.push(row)
                }
            } else {
                let n = days.range(from..=to).count();
                block.push(line(plural(n, "day")))
            }
            if opened.contains(&id.as_str()) {
                if z == 2 {
                    for m in (1..=12).rev() {
                        let Some(first) =
                            hanstat_stats::stats::parse_ymd(&format!("{id}-{m:02}-01"))
                        else {
                            continue;
                        };
                        let last = time::period("Month", first).1.min(end);
                        if days.range(first..=last.max(first)).next().is_none() || first > end {
                            continue;
                        }
                        let mut row = line(format!(
                            "{}\n{}",
                            month_name(first),
                            summary(f, first, last)
                        ));
                        row["patch"] = json!({"line_zoom":"Month","opened":[key("Month", first)],"shown":last,"page":0});
                        block.push(keyed(row, &id, m as usize))
                    }
                } else {
                    let mut i = 0;
                    for d in days.range(a..=b).rev().copied().collect::<Vec<_>>() {
                        let v = build(d, &mut by);
                        block.push(json!({"key":format!("{id}/{d}"),"label":format!("{} · {}",weekday(d),date(d)),"strong":true}));
                        for e in v {
                            block.push(keyed(e.row, &id, i));
                            i += 1
                        }
                    }
                }
            }
        }
        items.push(block)
    }
    let total = items.len();
    let page = page.min(total.saturating_sub(1) / 25);
    let mut nav = vec![];
    if page > 0 {
        nav.push(button("Newer", json!({"page":page-1}), false))
    }
    if (page + 1) * 25 < total {
        nav.push(button("Older", json!({"page":page+1}), false))
    }
    rows.extend(items.into_iter().skip(page * 25).take(25).flatten());
    if !nav.is_empty() {
        rows.push(json!({"label":format!("Page {} of {}",page+1,total.div_ceil(25)),"buttons":nav}))
    }
    Ok(())
}
fn keyed(mut row: Value, group: &str, i: usize) -> Value {
    row["key"] = json!(format!("{group}#{i}"));
    row
}

//! Everything recorded for one study day. A client puts the local time in front
//! of a session, because only it knows the time zone of that day.
use super::*;

/// How many words a day names before it points to the list.
const NAMED: usize = 12;
fn words(rows: &mut Vec<Value>, name: &str, v: &[String], more: Value) {
    if v.is_empty() {
        return;
    }
    let mut b = v
        .iter()
        .take(NAMED)
        .map(|w| json!({"label":w,"word":w}))
        .collect::<Vec<_>>();
    if v.len() > NAMED || !more.is_null() {
        let label = if v.len() > NAMED {
            format!("All {}", count(v.len() as u64))
        } else {
            "Details".into()
        };
        if !more.is_null() {
            b.push(button(label, more, false))
        }
    }
    rows.push(json!({"label":format!("{name} · {}",count(v.len() as u64)),"buttons":b}))
}
pub(super) fn show(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    data: &reading::Data,
    day: i32,
    rows: &mut Vec<Value>,
) -> Result<Value> {
    rows.push(head(format!("{} · {}", weekday(day), date(day))));
    let mut nav = vec![button("Close", json!({"day":null}), false)];
    if day > 0 {
        nav.push(button("Day before", open_day(day - 1), false))
    }
    if day < x.today {
        nav.push(button("Day after", open_day(day + 1), false))
    }
    rows.push(buttons(nav));
    let r = f.read(day);
    if r.any() {
        let mut t = vec![];
        if r.ms > 0 || r.units > 0 {
            t.push(format!(
                "Read {} · {} {}",
                duration(r.ms),
                count(r.units as u64),
                f.unit.plural()
            ))
        }
        if r.heard_ms > 0 || r.heard > 0 {
            t.push(format!(
                "Listened {} · {} {}",
                duration(r.heard_ms),
                count(r.heard as u64),
                f.unit.plural()
            ))
        }
        rows.push(line(t.join("\n")));
        if r.ms > 0 && r.heard_ms > 0 {
            rows.push(
                json!({"bar":[r.ms/1000,0,0,r.heard_ms/1000],"max":((r.ms+r.heard_ms)/1000).max(1),
                "label":"Reading and listening"}),
            )
        }
    } else if f.days.keys().next().is_none_or(|d| day < *d) {
        rows.push(line("Before the first recorded reading."))
    } else {
        rows.push(line("No reading recorded."))
    }
    // Goals.
    if let Some(g) = f.goal(day) {
        let r = f.everything.get(&day).copied().unwrap_or_default();
        let mut parts = vec![];
        if g.minutes > 0 {
            parts.push(format!("{} of {} min", f.time(r) / 60_000, g.minutes))
        }
        if g.chars > 0 {
            parts.push(format!(
                "{} of {} {}",
                count(f.volume(r) as u64),
                count(g.chars),
                f.unit.plural()
            ))
        }
        rows.push(line(format!(
            "Daily goal {} · {}",
            if f.goal_met(day) { "met" } else { "not met" },
            parts.join(" · ")
        )))
    }
    for g in f.goals.iter().filter(|g| g.day == day) {
        rows.push(json!({"label":format!("Goal reached · {}",g.text),"buttons":[action("Open goals","goals")]}))
    }
    for a in awards::kept(x)?.into_iter().filter(|a| a.day == day) {
        rows.push(json!({"label":format!("Achievement · {}",a.name()),"buttons":[button("Achievements",json!({"tab":"Achievements","day":null,"page":0}),false)]}))
    }
    let whole = Ctx { end: x.today, ..*x };
    let kinds = bests::all_with_finishes(&whole, s, f, data, false, f.finished.contains_key(&day))?;
    for b in kinds.iter().filter(|b| b.daily) {
        if let Some((i, v)) = b.list.iter().enumerate().find(|(_, v)| v.to == day) {
            let last = i + 1 == b.list.len();
            rows.push(json!({"label":format!("Record · {} · {}{}",b.name,v.text,if last{", still the best"}else{", beaten since"}),
                "buttons":[button("Records",json!({"tab":"Records","day":null,"page":0}),false)]}))
        }
    }
    // Finished, then the sessions in order.
    for &i in f.finished.get(&day).into_iter().flatten() {
        let info = &s.books[i].info;
        rows.push(book(
            &info.id,
            format!("Finished\n{}", info.title),
            vec![open(&info.id)],
        ))
    }
    let mut mine = data
        .sessions
        .iter()
        .filter(|s| s.day == day)
        .collect::<Vec<_>>();
    mine.sort_by_key(|s| (s.start, s.end));
    if !mine.is_empty() {
        rows.push(head("Sessions"))
    }
    let mut seen = Map::<&str, i64>::new();
    for v in &mine {
        *seen.entry(&v.book).or_default() += v.ms;
        let mut t = vec![duration(v.ms), v.mode.name().to_lowercase()];
        if v.units > 0 {
            t.push(format!("{} {}", count(v.units as u64), f.unit.plural()));
            if v.out.is_none() {
                t.push(format!(
                    "{} {}",
                    count(v.pace().round() as u64),
                    f.unit.speed_short()
                ))
            }
        }
        if v.watched {
            t.push(plural(v.looks.len(), "lookup"))
        }
        let label = format!("{}\n{}", v.title, t.join(" · "));
        let mut row = match s.find(&v.book) {
            Some(_) => book(&v.book, label, vec![]),
            None => line(label),
        };
        row["times"] = json!([v.start, v.end]);
        row["patch"] = json!({"tab":"Pace","open":v.id,"day":null,"page":0});
        rows.push(row)
    }
    // Totals of the older tracker have no start time.
    for (id, days) in &f.books {
        let Some(r) = days.get(&day) else { continue };
        let left = r.ms + r.heard_ms - seen.get(id.as_str()).copied().unwrap_or(0);
        if left < 60_000 {
            continue;
        }
        let label = format!(
            "{}\n{} without a start time",
            title(x, s, id).unwrap_or_else(|| "Removed book".into()),
            duration(left)
        );
        rows.push(match s.find(id) {
            Some(_) => book(id, label, vec![open(id)]),
            None => line(label),
        })
    }
    // Words, reviews, lookups and cards.
    let mut found = vec![];
    let list =
        |kind: &str| json!({"tab":"Vocabulary","list":kind,"end":day,"days":1,"day":null,"page":0});
    let none = vec![];
    words(
        &mut found,
        "New words",
        f.known.get(&day).unwrap_or(&none),
        list("First gains"),
    );
    words(
        &mut found,
        "Became mature",
        f.mature.get(&day).unwrap_or(&none),
        Value::Null,
    );
    let lost = f.k.lost(day);
    words(&mut found, "No longer known", &lost, list("Losses"));
    if f.k.bulk.contains(&day) {
        found.push(line("An import, a correction or a setting also changed the total. That is not counted as learning."))
    }
    if f.words_from.is_none_or(|d| day < d) {
        found.push(line("Your vocabulary was not recorded yet."))
    }
    match f.value(Measure::Reviews, day) {
        Some(0) => {}
        Some(n) => found.push(json!({"label":f.text(Measure::Reviews, n),"buttons":[button("Show reviews",json!({"tab":"Anki Today","end":day,"day":null,"page":0}),false)]})),
        None => {}
    }
    let mut stmt = x.c.prepare("SELECT DISTINCT word FROM events WHERE lang=? AND day=? AND kind=? AND word!='' ORDER BY at_ms")?;
    for (kind, name, more) in [
        (
            "lookup",
            "Looked up",
            json!({"tab":"Lookups","end":day,"day":null,"page":0}),
        ),
        ("save", "Saved", Value::Null),
        (
            "card",
            "Cards made",
            json!({"tab":"Mining","end":day,"day":null,"page":0}),
        ),
    ] {
        let v = stmt
            .query_map(params![x.lang, day, kind], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        words(&mut found, name, &v, more)
    }
    if !found.is_empty() {
        rows.push(head("Words"));
        rows.append(&mut found)
    }
    boards::day(x, s, f, day, data, &mine, &kinds)
}

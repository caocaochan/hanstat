//! Library sections of Progress: coverage over time, books that became
//! accessible, preparing for one book, and what a finished book taught.
use super::super::{goal, ui::*};
use super::{boards, *};
use hanstat_stats::stats::format_int_commas as count;

const CHOICES: [&str; 4] = ["Series", "Collections", "Authors", "Books"];

/// A comparison set, resolved against the books on this device.
struct Set_ {
    name: String,
    frozen: bool,
    day: Option<i32>,
    members: Vec<Member>,
}
struct Member {
    id: String,
    title: String,
    at: Option<usize>,
    /// Counts recorded when the set was frozen.
    recorded: Option<Counts>,
    /// What stops a like-for-like comparison, if anything.
    note: &'static str,
}
fn pct(x: f64) -> String {
    format!("{x:.1}%")
}
pub(in super::super) fn default_rule(x: &Ctx) -> Rule {
    let r = Rule {
        whole: x.num("whole", 95),
        opening: x.num("opening", 0),
        density: x.num("density", 50),
    };
    if r.valid() {
        r
    } else {
        Rule {
            whole: 95,
            opening: 0,
            density: 50,
        }
    }
}
fn describe(r: Rule) -> String {
    let mut s = format!("{}% of the whole book", r.whole);
    if r.opening > 0 {
        s += &format!(", {}% of the opening", r.opening)
    }
    if r.density < 1000 {
        s += &format!(", at most {} unknown per 1,000", r.density)
    }
    s
}
fn groups<'a>(s: &'a Shelf, kind: &str) -> Map<&'a str, Vec<usize>> {
    let mut out = Map::<&str, Vec<usize>>::new();
    for (i, b) in s.books.iter().enumerate() {
        let mut add = |k: &'a str| {
            if !k.trim().is_empty() {
                out.entry(k).or_default().push(i)
            }
        };
        match kind {
            "Series" => add(&b.info.series),
            "Authors" => add(&b.info.author),
            "Collections" => b.info.collections.iter().for_each(|c| add(c)),
            _ => {}
        }
    }
    out
}
fn picked(v: &Value) -> Vec<String> {
    v["picked"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect()
}
fn resolve(x: &Ctx, s: &Shelf) -> Result<Set_> {
    let key = x.text("set", "");
    let live = |name: String, ids: Vec<usize>| Set_ {
        name,
        frozen: false,
        day: None,
        members: ids
            .into_iter()
            .map(|i| Member {
                id: s.books[i].info.id.clone(),
                title: s.books[i].info.title.clone(),
                at: Some(i),
                recorded: None,
                note: if !s.books[i].profiled {
                    "Not analysed yet"
                } else if s.books[i].counted.total == 0 {
                    "No countable words"
                } else {
                    ""
                },
            })
            .collect(),
    };
    if let Some(id) = key.strip_prefix("frozen:") {
        let parts = records::all(x.c, x.lang, "set")?;
        let aliases = x.aliases()?;
        let mut out = Set_ {
            name: "Removed set".into(),
            frozen: true,
            day: None,
            members: vec![],
        };
        for r in parts
            .range(format!("{id}/")..)
            .take_while(|(k, _)| k.starts_with(&format!("{id}/")))
        {
            out.name = field(&r.1.value, "name", "Set").to_owned();
            out.day = Some(r.1.day);
            for b in r.1.value["books"].as_array().into_iter().flatten() {
                let old = b[0].as_str().unwrap_or_default();
                // A replaced book that was added again is itself, not its successor.
                let own = s.find(old);
                let now = aliases
                    .get(old)
                    .filter(|_| own.is_none())
                    .map_or(old, String::as_str);
                let at = own.or_else(|| s.find(now));
                let recorded = serde_json::from_value(b[4].clone()).ok();
                let note = match at.map(|i| &s.books[i]) {
                    None => "Not in this Library",
                    Some(b) if !b.profiled => "Not analysed yet",
                    Some(e) if b[2] != e.content[..16] => "Text or word cutting changed",
                    // Older snapshots did not record the analyser.
                    Some(e)
                        if b[3] != digest(&e.settings)[..16]
                            || b.get(5)
                                .is_some_and(|saved| saved != analyser(x.l, &e.info.settings)) =>
                    {
                        "Analysis settings changed"
                    }
                    _ => "",
                };
                out.members.push(Member {
                    id: now.into(),
                    title: b[1].as_str().unwrap_or_default().into(),
                    at,
                    recorded,
                    note,
                })
            }
        }
        return Ok(out);
    }
    if let Some((kind, name)) = key.split_once(':')
        && CHOICES.contains(&kind)
        && let Some(ids) = groups(s, kind).remove(name)
    {
        return Ok(live(format!("{name} · follows the Library"), ids));
    }
    if key == "picked" {
        let ids = picked(x.v).iter().filter_map(|id| s.find(id)).collect();
        return Ok(live("Selected books".into(), ids));
    }
    Ok(live(
        "All books · follows the Library".into(),
        (0..s.books.len()).collect(),
    ))
}
/// Keep the exact books, their versions and today's counts.
fn freeze(x: &Ctx, s: &Shelf, cmd: &Value) -> Result<String> {
    let set = resolve(x, s)?;
    if set.members.is_empty() || set.members.len() > 500 {
        return Err("Choose 1–500 books to keep as a fixed set.".into());
    }
    let name = set.name.split(" · ").next().unwrap_or("Set");
    let name = format!("{name} · from {}", date(x.today));
    let id = digest(format!("{name}/{}", cmd["clock"]))[..16].to_owned();
    for (n, part) in set.members.chunks(150).enumerate() {
        let books = part
            .iter()
            .map(|m| {
                let b = m.at.map(|i| &s.books[i]);
                json!([
                    m.id,
                    m.title,
                    b.filter(|b| b.profiled).map_or("", |b| &b.content[..16]),
                    b.map_or(String::new(), |b| digest(&b.settings)[..16].to_owned()),
                    b.filter(|b| b.profiled).map(|b| b.counted),
                    b.map(|b| analyser(x.l, &b.info.settings))
                ])
            })
            .collect::<Vec<_>>();
        records::put(
            x.c,
            x.lang,
            &cmd["clock"],
            x.today,
            "set",
            &format!("{id}/{n:03}"),
            json!({"name":name,"books":books}),
        )?;
    }
    Ok(id)
}
/// All books, and the sets kept as they were.
fn kept(x: &Ctx) -> Result<Vec<Value>> {
    let key = x.text("set", "");
    let mut b = vec![button(
        "All books",
        json!({"set":"","choose":"","page":0}),
        key.is_empty(),
    )];
    let mut seen = Set::new();
    for (id, r) in records::all(x.c, x.lang, "set")? {
        let id = id.split('/').next().unwrap_or_default().to_owned();
        if seen.insert(id.clone()) {
            let k = format!("frozen:{id}");
            b.push(button(
                field(&r.value, "name", "Set"),
                json!({"set":k,"choose":"","page":0}),
                key == k,
            ))
        }
    }
    Ok(b)
}
fn chooser(x: &Ctx, s: &Shelf, set: &Set_, rows: &mut Vec<Value>) -> Result<()> {
    let key = x.text("set", "");
    let kind = x.text("choose", "");
    let mut b = kept(x)?;
    b.extend(
        CHOICES
            .iter()
            .filter(|k| **k == "Books" || !groups(s, k).is_empty())
            .map(|k| {
                button(
                    k,
                    json!({"choose":if kind==*k{""}else{k},"page":0}),
                    kind == *k,
                )
            }),
    );
    rows.push(json!({"label":"Books compared","buttons":b}));
    if kind == "Books" {
        let on = picked(x.v);
        let mut items = vec![];
        for e in &s.books {
            let has = on.contains(&e.info.id);
            let next = if has {
                on.iter()
                    .filter(|i| **i != e.info.id)
                    .cloned()
                    .collect::<Vec<_>>()
            } else {
                on.iter()
                    .cloned()
                    .chain([e.info.id.clone()])
                    .collect::<Vec<_>>()
            };
            let mut row = book(
                &e.info.id,
                format!("{}{}", if has { "✓ " } else { "" }, e.info.title),
                vec![],
            );
            row["patch"] = json!({"picked":next,"set":"picked"});
            items.push(row)
        }
        paginate(rows, x.v, items)
    } else if !kind.is_empty() {
        let items = groups(s, kind)
            .into_iter()
            .map(|(name, ids)| {
                json!({"label":format!("{name} · {}",plural(ids.len(),"book")),
                "patch":{"set":format!("{kind}:{name}"),"choose":"","page":0}})
            })
            .collect();
        paginate(rows, x.v, items)
    }
    let blocked = set.members.iter().filter(|m| !m.note.is_empty()).count();
    let mut label = format!(
        "{} · {} of {} comparable",
        set.name,
        set.members.len() - blocked,
        plural(set.members.len(), "book")
    );
    let mut b = vec![];
    if set.frozen {
        if let Some(d) = set.day {
            label += &format!(" · kept {}", date(d))
        }
        b.push(send("New baseline today", json!({"do":"freeze"})));
        let id = key.trim_start_matches("frozen:");
        b.push(if x.text("confirm", "") == id {
            send("Confirm removal", json!({"do":"drop_set","id":id}))
        } else {
            button("Remove set", json!({"confirm":id}), false)
        })
    } else if !set.members.is_empty() {
        b.push(send("Keep as a fixed set", json!({"do":"freeze"})))
    }
    rows.push(json!({"label":label,"buttons":b}));
    if blocked > 0 {
        let open = x.v["blocked"] == true;
        rows.push(buttons(vec![button(
            if open {
                "Hide other books".into()
            } else {
                format!("Show {} left out", plural(blocked, "book"))
            },
            json!({"blocked":!open}),
            open,
        )]));
        if open {
            for m in set.members.iter().filter(|m| !m.note.is_empty()).take(50) {
                rows.push(book(&m.id, format!("{} · {}", m.title, m.note), vec![]))
            }
        }
    }
    Ok(())
}
/// The words that moved a book between two days.
fn words(s: &Shelf, t: &Timeline, i: usize, from: i32, to: i32) -> Result<Vec<(i64, Value)>> {
    let mut out = vec![];
    for (k, e) in &s.terms(i)? {
        let Some(moves) = t.words.get(k) else {
            continue;
        };
        let (was, is) = (t.known(k, from), t.known(k, to));
        if was == is {
            continue;
        }
        let last = moves
            .iter()
            .rev()
            .find(|d| d.day <= to)
            .expect("a changed word has a move");
        let why = if last.reason > 0 {
            REASONS[last.reason as usize].to_owned()
        } else {
            LABELS[last.segment as usize].to_owned()
        };
        let n = e.count as i64;
        out.push((
            n,
            item(
                format!(
                    "{} {} · {} in this book · {} · {why}",
                    if is { "+" } else { "−" },
                    e.shown,
                    plural(e.count as usize, "occurrence"),
                    date(last.day)
                ),
                k,
            ),
        ))
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    Ok(out)
}
fn figures(c: Counts, b: &Book) -> String {
    let mut s = format!("{} · {:.0} unknown per 1,000", pct(c.pct()), c.density());
    if b.complete {
        s += &format!(" · opening {}", pct(c.first()))
    } else {
        s += " · opening not measured, analyse again"
    }
    s
}

const ESTIMATE: &str = "Estimated from today's text and word cutting. Earlier days replay your recorded vocabulary. Nothing before the first record is shown as zero.";
/// One book between two dates: its change, the words behind it and its curve.
fn one_book(x: &Ctx, s: &Shelf, t: &Timeline, i: usize, rows: &mut Vec<Value>) -> Result<()> {
    let b = &s.books[i];
    let (from, to) = x.span();
    let from = from.max(t.first).min(to);
    let share = |day| t.at(s, i, day);
    rows.push(book(
        &b.info.id,
        format!(
            "{}\n{}",
            b.info.title,
            share(to).map_or("not measured".into(), |c| figures(c, b))
        ),
        vec![
            button("All books in the set", json!({"book":"","page":0}), false),
            open(&b.info.id),
            button(
                "Prepare to read",
                json!({"tab":"Prepare","book":b.info.id,"page":0}),
                false,
            ),
        ],
    ));
    if let (Some(a), Some(z)) = (share(from), share(to)) {
        rows.push(head(format!(
            "{} → {} · {:+.1} points",
            pct(a.pct()),
            pct(z.pct()),
            z.pct() - a.pct()
        )));
    }
    rows.push(line(format!("{} → {}", date(from), date(to))));
    rows.push(periods(x, t.first, &[30, 90, 183, 365, 36600]));
    let at = days(from, to);
    let values = at
        .iter()
        .map(|&d| share(d).map(|c| c.pct()))
        .collect::<Vec<_>>();
    let low = values.iter().flatten().copied().fold(100., f64::min);
    if at.len() > 2 {
        Plot {
            picks: at
                .iter()
                .map(|d| json!({"end":d,"days":(d-from+1).max(1),"page":0}))
                .collect(),
            at: at.iter().map(|d| date(*d)).collect(),
            unit: "%",
            lines: vec![Line {
                name: "This book",
                values,
            }],
            bars: false,
            range: Some((((low / 10.).floor() * 10.).max(0.), 100.)),
            first: 0,
        }
        .show(x.v, rows);
    }
    let list = words(s, t, i, from, to)?.into_iter().map(|p| p.1).collect();
    rows.push(line("Words that changed this book's coverage"));
    paginate(rows, x.v, list);
    rows.push(line(ESTIMATE));
    rows.push(line(format!(
        "{} · {}{} words left out as names · version {}",
        b.settings,
        if b.info.settings.is_empty() {
            String::new()
        } else {
            format!("{} · ", b.info.settings)
        },
        count(b.name_tokens),
        &b.content[..8]
    )));
    Ok(())
}
pub(in super::super) fn coverage(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let t = s.timeline(x.c, x.lang, x.today)?;
    if let Some(i) = s.find(x.text("book", "")) {
        one_book(x, s, &t, i, rows)?;
        return Ok(boards::one(x, s, &t, i));
    }
    let set = resolve(x, s)?;
    chooser(x, s, &set, rows)?;
    let rule = default_rule(x);
    if !t.observed {
        rows.push(line("No vocabulary history yet. It starts with your first vocabulary snapshot. Values below are today's."))
    }
    let members = set
        .members
        .iter()
        .filter(|m| m.note.is_empty())
        .filter_map(|m| Some((m, m.at?)))
        .collect::<Vec<_>>();
    if members.is_empty() {
        rows.push(line(
            "No analysed books here. Analyse books in the Library first.",
        ));
        return Ok(boards::no_coverage("Analyse books in the Library first"));
    }
    let state = |day: i32| {
        let all = members
            .iter()
            .filter_map(|(_, i)| t.at(s, *i, day))
            .collect::<Vec<_>>();
        if all.is_empty() {
            return None;
        }
        let sum = all.iter().fold(Counts::default(), |mut a, b| {
            a.known += b.known;
            a.total += b.total;
            a
        });
        let mid = median(&mut all.iter().map(|c| c.pct()).collect::<Vec<_>>())?;
        Some((
            mid,
            sum.pct(),
            sum.density(),
            all.iter().filter(|c| rule.meets(**c)).count(),
        ))
    };
    let (from, to) = x.span();
    let from = from.max(t.first).min(to);
    let Some(now) = state(to) else {
        rows.push(line(format!(
            "No vocabulary history before {}.",
            date(t.first)
        )));
        rows.push(periods(x, t.first, &[30, 90, 183, 365, 36600]));
        return Ok(boards::no_coverage(
            "There is no vocabulary history that early",
        ));
    };
    rows.push(head(format!(
        "Median {} · all running words {} · {:.0} unknown per 1,000",
        pct(now.0),
        pct(now.1),
        now.2
    )));
    let was = state(from);
    if let Some(w) = was {
        rows.push(line(format!(
            "{} → {} · median {:+.1} points · {} → {} books at {}",
            date(from),
            date(to),
            now.0 - w.0,
            w.3,
            now.3,
            describe(rule)
        )))
    }
    rows.push(choices(
        x.v,
        "measure",
        &["Coverage", "Unknown words", "Books at threshold"],
    ));
    rows.push(periods(x, t.first, &[30, 90, 183, 365, 36600]));
    let at = days(from, to);
    let states = at.iter().map(|&d| state(d)).collect::<Vec<_>>();
    let measure = x.text("measure", "Coverage");
    let (unit, lines) = match measure {
        "Unknown words" => (
            "per 1,000",
            vec![Line {
                name: "Unknown",
                values: states.iter().map(|s| s.map(|s| s.2)).collect(),
            }],
        ),
        "Books at threshold" => (
            "books",
            vec![Line {
                name: "Books",
                values: states.iter().map(|s| s.map(|s| s.3 as f64)).collect(),
            }],
        ),
        _ => (
            "%",
            vec![
                Line {
                    name: "Median book",
                    values: states.iter().map(|s| s.map(|s| s.0)).collect(),
                },
                Line {
                    name: "All running words",
                    values: states.iter().map(|s| s.map(|s| s.1)).collect(),
                },
            ],
        ),
    };
    let low = lines
        .iter()
        .flat_map(|l| l.values.iter().flatten())
        .copied()
        .fold(100., f64::min);
    Plot {
        picks: at
            .iter()
            .map(|d| json!({"end":d,"days":(d-from+1).max(1),"page":0}))
            .collect(),
        at: at.iter().map(|d| date(*d)).collect(),
        unit,
        lines,
        bars: false,
        range: (unit == "%").then(|| (((low / 10.).floor() * 10.).max(0.), 100.)),
        first: 0,
    }
    .show(x.v, rows);
    if measure == "Books at threshold" {
        controls(x, rule, rows)
    }
    rows.push(line(ESTIMATE));
    if set.frozen {
        let mut drift = 0.;
        let mut n = 0;
        for (m, i) in &members {
            if let (Some(r), Some(c)) = (m.recorded, set.day.and_then(|d| t.at(s, *i, d))) {
                drift += (r.pct() - c.pct()).abs();
                n += 1
            }
        }
        if n > 0 {
            rows.push(line(format!(
                "Recorded when kept and replayed today differ by {:.2} points on average.",
                drift / n as f64
            )))
        }
    }
    let mut items = vec![];
    for (m, i) in &members {
        let (a, b) = (t.at(s, *i, from), t.at(s, *i, to));
        let (Some(b), change) = (b, a.zip(b).map_or(0., |(a, b)| b.pct() - a.pct())) else {
            continue;
        };
        let mut row = book(
            &m.id,
            format!(
                "{} · {} ({change:+.1}) · {:.0} unknown per 1,000{}",
                m.title,
                pct(b.pct()),
                b.density(),
                m.recorded
                    .map(|r| format!(" · recorded {}", pct(r.pct())))
                    .unwrap_or_default()
            ),
            vec![],
        );
        row["patch"] = json!({"book":m.id,"page":0});
        items.push((change, b.pct(), row))
    }
    items.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()).then(b.1.total_cmp(&a.1)));
    paginate(rows, x.v, items.into_iter().map(|p| p.2).collect());
    let all = members
        .iter()
        .map(|(m, i)| (m.id.as_str(), m.title.as_str(), *i))
        .collect::<Vec<_>>();
    let mut board = boards::coverage(x, s, &t, &set.name, &all, &state);
    if board["filters"].is_object() {
        board["filters"]["groups"] = json!([{"buttons":sets(x, s)?}])
    }
    Ok(board)
}
/// The groups of books to compare, without those picked one by one.
fn sets(x: &Ctx, s: &Shelf) -> Result<Vec<Value>> {
    let mut b = kept(x)?;
    let now = x.text("set", "");
    for kind in &CHOICES[..3] {
        b.extend(groups(s, kind).into_keys().map(|name| {
            let k = format!("{kind}:{name}");
            button(name, json!({"set":k,"choose":"","page":0}), now == k)
        }))
    }
    if now == "picked" {
        b.push(button("Selected books", json!({"set":now}), true))
    }
    Ok(b)
}
fn controls(x: &Ctx, r: Rule, rows: &mut Vec<Value>) {
    rows.push(input("whole", "Whole book, % known", r.whole, "number"));
    rows.push(input(
        "opening",
        "First 20,000 words, % known (0 = any)",
        r.opening,
        "number",
    ));
    rows.push(input(
        "density",
        "Most unknown words per 1,000",
        r.density,
        "number",
    ));
    let typed = Rule {
        whole: x.num("whole", 95),
        opening: x.num("opening", 0),
        density: x.num("density", 50),
    };
    if !typed.valid() {
        rows.push(line(
            "Use 1–100% for the book, 0–100% for the opening and 0–1,000 unknown words.",
        ))
    }
}
pub(in super::super) fn unlocked(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let t = s.timeline(x.c, x.lang, x.today)?;
    let rule = default_rule(x);
    let pins = records::all(x.c, x.lang, "later")?;
    let mut found = vec![];
    for (i, _) in s.books.iter().enumerate() {
        if let Some(c) = t.crossings(s, i, rule, x.today) {
            found.push((i, c))
        }
    }
    let now = found.iter().filter(|f| f.1.now).count();
    let total = s.books.iter().filter(|b| b.counted.total > 0).count();
    let board = boards::unlocked(
        x,
        s,
        &t,
        rule,
        &found,
        boards::library_goal(rule, now, describe(rule)),
    );
    rows.push(head(format!(
        "{now} of {} accessible now",
        plural(total, "analysed book")
    )));
    rows.push(line(format!(
        "Accessible means {}. History starts {}.",
        describe(rule),
        date(t.first)
    )));
    controls(x, rule, rows);
    if rule.opening > 0 && s.books.iter().any(|b| b.profiled && !b.complete) {
        rows.push(line("Some books have no measured opening and cannot qualify. Analyse them again in the Library."))
    }
    rows.push(buttons(vec![goal::offer(
        "Set a goal for this rule",
        json!({"metric":"Accessible","scope":"language","books":[],"label":describe(rule),"rule":rule.text()}),
        now + 5,
        "Unlocked",
    )]));
    rows.push(choices(
        x.v,
        "feed",
        &["Became accessible", "At baseline", "Kept for later"],
    ));
    let feed = x.text("feed", "Became accessible");
    let cause = x.text("cause", "Learning");
    if feed == "Became accessible" {
        rows.push(choices(
            x.v,
            "cause",
            &["Learning", "Other changes", "All causes"],
        ))
    }
    if feed == "Kept for later" {
        let have: Set<usize> = found.iter().map(|(i, _)| *i).collect();
        for (id, rec) in &pins {
            if let Some(i) = s.find(id)
                && !have.contains(&i)
            {
                let b = &s.books[i];
                found.push((
                    i,
                    Crossing {
                        first: rec.day,
                        last: rec.day,
                        cause: "Kept for later",
                        before: None,
                        now: rule.meets(b.counted),
                    },
                ));
            }
        }
    }
    found.retain(|(i, c)| match feed {
        "At baseline" => c.first == t.first,
        "Kept for later" => pins.contains_key(&s.books[*i].info.id),
        _ => {
            c.first > t.first
                && match cause {
                    "Learning" => c.cause == "Learning",
                    "Other changes" => c.cause != "Learning",
                    _ => true,
                }
        }
    });
    found.sort_by_key(|(i, c)| (std::cmp::Reverse(c.first), s.books[*i].info.title.clone()));
    let months = found
        .iter()
        .map(|(_, c)| date(c.first)[..7].to_owned())
        .collect::<Set<_>>();
    let month = x.text("month", "").to_owned();
    if months.len() > 1 {
        let mut b = vec![button(
            "All months",
            json!({"month":"","page":0}),
            month.is_empty(),
        )];
        b.extend(
            months
                .iter()
                .rev()
                .take(24)
                .map(|m| button(m, json!({"month":m,"page":0}), *m == month)),
        );
        rows.push(buttons(b))
    }
    if months.contains(&month) {
        found.retain(|(_, c)| date(c.first)[..7] == month)
    }
    let mut items = vec![];
    for (i, c) in found {
        let b = &s.books[i];
        let id = &b.info.id;
        let mut label = format!("{} · {} · {}", b.info.title, date(c.first), c.cause);
        if c.last != c.first {
            label += &format!(" · again {}", date(c.last))
        }
        label += &format!(
            "\n{}{} now{}",
            c.before
                .map(|b| format!("{} the day before · ", pct(b.pct())))
                .unwrap_or_default(),
            pct(b.counted.pct()),
            if c.now {
                ""
            } else {
                " · below the rule again"
            }
        );
        let from = c.first - 1;
        let mut btns = vec![];
        if c.first > t.first {
            btns.push(button("Words responsible",json!({"tab":"Coverage","book":id,"set":"","end":c.first,"days":2.max(c.first-from),"page":0}),false));
        }
        btns.push(open(id));
        btns.push(read(id));
        btns.push(if pins.contains_key(id) {
            send(
                "Remove from later",
                json!({"do":"later","id":id,"on":false}),
            )
        } else {
            send("Keep for later", json!({"do":"later","id":id,"on":true}))
        });
        items.push(book(id, label, btns))
    }
    paginate(rows, x.v, items);
    Ok(board)
}
/// Unread books first, then those with more known words.
fn candidates(s: &Shelf, keep: impl Fn(&Book) -> bool) -> Vec<usize> {
    let mut list = (0..s.books.len())
        .filter(|i| keep(&s.books[*i]))
        .collect::<Vec<_>>();
    list.sort_by(|a, b| {
        let (a, b) = (&s.books[*a], &s.books[*b]);
        a.info
            .finished
            .is_some()
            .cmp(&b.info.finished.is_some())
            .then(b.counted.pct().total_cmp(&a.counted.pct()))
    });
    list
}
/// Books of this Library to pick one from, unread first.
pub(in super::super) fn pick_book(
    x: &Ctx,
    s: &Shelf,
    note: &str,
    rows: &mut Vec<Value>,
    keep: impl Fn(&Book) -> bool,
) {
    rows.push(line(note));
    let items = candidates(s, keep)
        .into_iter()
        .map(|i| {
            let b = &s.books[i];
            let mut row = book(
                &b.info.id,
                format!("{} · {}", b.info.title, figures(b.counted, b)),
                vec![],
            );
            row["patch"] = json!({"book":b.info.id,"page":0});
            row
        })
        .collect();
    paginate(rows, x.v, items)
}
/// Words of the plan learned per observed day, over the last 28 days. Only
/// words that were on this book's list then count.
fn pace(
    s: &Shelf,
    terms: &Terms,
    t: &Timeline,
    i: usize,
    (whole, opening): (i32, i32),
    today: i32,
) -> (usize, i32) {
    let from = (today - 28).max(t.first);
    let days = today - from;
    let Some(c) = t.at(s, i, from) else {
        return (0, 0);
    };
    let then = plan(&s.books[i], terms, whole, opening, c, |k| t.known(k, from));
    let n = then
        .words
        .iter()
        .filter(|(k, _)| {
            t.words.get(*k).is_some_and(|v| {
                v.iter()
                    .any(|d| d.day > from && d.day <= today && d.gain && d.reason == 0)
            }) && t.known(k, today)
        })
        .count();
    (n, days)
}
pub(in super::super) fn prepare(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let fit = |b: &Book| b.profiled && b.counted.total > 0;
    let others = candidates(s, fit);
    let goal = f64::from(x.num("target", 98).clamp(1, 100));
    // Without a chosen book: the unread one closest to the target.
    let usual = || {
        let near = others
            .iter()
            .find(|i| s.books[**i].info.finished.is_none() && s.books[**i].counted.pct() < goal);
        near.or(others.first())
            .copied()
            .filter(|_| x.v["choose"] != true)
    };
    let Some(i) = s
        .find(x.text("book", ""))
        .filter(|i| fit(&s.books[*i]))
        .or_else(usual)
    else {
        pick_book(
            x,
            s,
            "Choose a book to prepare for. Books that are not analysed yet are not listed.",
            rows,
            fit,
        );
        return Ok(boards::choose(
            "Prepare to read",
            "See which words to learn before you start",
            !others.is_empty(),
        ));
    };
    let b = &s.books[i];
    let t = s.timeline(x.c, x.lang, x.today)?;
    let whole = x.num("target", 98).clamp(1, 100);
    let asked = x.num("start_target", 0).clamp(0, 100);
    // Without a measured opening only the whole-book target can be planned.
    let opening = if b.complete { asked } else { 0 };
    let terms = s.terms(i)?;
    let p = plan(b, &terms, whole, opening, b.counted, |k| terms[k].known);
    rows.push(book(
        &b.info.id,
        format!("{}\n{}", b.info.title, figures(b.counted, b)),
        vec![
            button(
                "Other book",
                json!({"book":"","choose":true,"page":0}),
                false,
            ),
            open(&b.info.id),
            read(&b.info.id),
        ],
    ));
    let start = t.at(s, i, t.first).filter(|_| t.first < x.today);
    if let Some(c) = start {
        rows.push(line(format!(
            "{} on {} · {} today",
            pct(c.pct()),
            date(t.first),
            pct(b.counted.pct())
        )))
    }
    rows.push(json!({"label":"Target for the whole book","buttons":([90,95,98,99].map(|n|button(format!("{n}%"),json!({"target":n,"page":0}),n==whole)))}));
    rows.push(input("target", "Other target, %", whole, "number"));
    if b.complete {
        rows.push(input(
            "start_target",
            "Target for the opening, % (0 = none)",
            opening,
            "number",
        ))
    } else if asked > 0 {
        rows.push(line(
            "This analysis has no measured opening. Analyse the book again to use an opening target.",
        ))
    }
    let left = p.words.len();
    let last = *p.curve.last().expect("the start is on the curve");
    if left == 0 && p.possible {
        rows.push(head(format!("Ready · already at {whole}%")))
    } else if p.possible {
        rows.push(head(format!(
            "{} to reach {whole}%",
            plural(left, "word to learn").replace("word to learns", "words to learn")
        )))
    } else {
        rows.push(head(format!(
            "{whole}% is out of reach · all {left} listed words give {}",
            pct(last.pct())
        )));
        rows.push(line(
            "Every study word is on the list already. Lower the target.",
        ))
    }
    if p.curve.len() > 1 {
        let n = p.curve.len();
        let step = n.div_ceil(150);
        let at = (0..n)
            .filter(|k| k % step == (n - 1) % step)
            .collect::<Vec<_>>();
        Plot {
            at: at
                .iter()
                .map(|k| match k {
                    0 => "Now".into(),
                    k => plural(*k, "word"),
                })
                .collect(),
            picks: vec![],
            unit: "%",
            lines: vec![Line {
                name: "Coverage if learned",
                values: at.iter().map(|&k| Some(p.curve[k].pct())).collect(),
            }],
            bars: false,
            range: Some(((b.counted.pct() / 10.).floor() * 10., 100.)),
            first: 0,
        }
        .show(x.v, rows)
    }
    // When.
    let (done, seen) = pace(s, &terms, &t, i, (whole, opening), x.today);
    let deadline = hanstat_stats::stats::parse_ymd(x.text("by", "")).filter(|d| *d >= x.today);
    rows.push(input(
        "by",
        "Ready by (YYYY-MM-DD)",
        x.text("by", ""),
        "date",
    ));
    if left > 0 && p.possible {
        if let Some(d) = deadline {
            let days = (d - x.today + 1) as usize;
            rows.push(line(format!(
                "Required pace · {} a day for {}",
                plural(left.div_ceil(days), "word"),
                plural(days, "day")
            )))
        }
        rows.push(line(if seen < 7 {
            format!("No estimate yet · {} of vocabulary history, 7 needed",plural(seen.max(0) as usize,"day"))
        } else if done == 0 {
            "No estimate · none of this book's listed words were learned in the last 28 days. Your overall pace does not predict this book.".into()
        } else {
            let days=(left as f64*seen as f64/done as f64).ceil();
            format!("At your pace for this book's words · {done} in {seen} days · about {}",if days>36600.{"over 100 years".into()}else{date(x.today+days as i32)})
        }));
        let per = x.num("perday", 10).clamp(1, 1000) as usize;
        rows.push(input(
            "perday",
            "What if you study this list in order, words a day",
            per,
            "number",
        ));
        rows.push(line(format!(
            "What if · {per} a day reaches {whole}% on {} · not a prediction",
            date(x.today + left.div_ceil(per) as i32 - 1)
        )))
    }
    let early = x.text("study_order", "") == "First appearance";
    let mut ordered = p.words.iter().collect::<Vec<_>>();
    if early {
        ordered.sort_by_key(|(_, t)| boards::first_section(t).unwrap_or(u32::MAX))
    }
    let list = ordered
        .iter()
        .map(|(_, t)| format!("{}\t{}", t.shown, t.count))
        .collect::<Vec<_>>()
        .join("\n");
    let offer = |label: &str| {
        goal::offer(
            label,
            json!({"metric":"Coverage","scope":"book","books":[b.info.id],"label":b.info.title,"by":deadline.map(date)}),
            whole,
            "Prepare",
        )
    };
    let export = json!({"label":"Export study list","action":"export","name":format!("{}-study.txt",b.info.title),"text":list});
    let board = boards::prepare(
        x,
        s,
        boards::Study {
            i,
            whole,
            opening,
            plan: &p,
            by: deadline,
            per: x.num("perday", 10).clamp(1, 1000) as usize,
            others,
            goal: offer("Create book goal"),
            export: export.clone(),
            early,
        },
    );
    rows.push(buttons(vec![
        offer("Set as a goal"),
        export,
        json!({"label":"Reading path","action":"path"}),
    ]));
    // Books that would teach part of the list.
    let gap: u64 = p.words.iter().map(|w| w.1.count).sum();
    if x.v["others"] == true && gap > 0 {
        let mut all = vec![];
        let wanted = s.wanted(p.words.iter().map(|w| w.0));
        for (j, o) in s.books.iter().enumerate() {
            if i == j || o.info.finished.is_some() || o.counted.total == 0 {
                continue;
            }
            let same = !b.info.series.is_empty() && b.info.series == o.info.series;
            // A later volume cannot prepare an earlier one.
            if same && o.info.volume >= b.info.volume {
                continue;
            }
            let shared = s
                .uses(j, &wanted)?
                .iter()
                .filter(|(_, t)| t.count > 1)
                .fold((0usize, 0u64), |a, (at, _)| {
                    (a.0 + 1, a.1 + p.words[*at].1.count)
                });
            if shared.0 == 0 {
                continue;
            }
            all.push((same, shared, j))
        }
        all.sort_by_key(|a| std::cmp::Reverse(*a));
        let mut note = line(
            "Books that repeat words from this list. Reading them gives contact with the words, not knowledge.",
        );
        note["anchor"] = json!("others");
        rows.push(note);
        for (same, (n, tokens), j) in all.into_iter().take(10) {
            let o = &s.books[j];
            rows.push(book(
                &o.info.id,
                format!(
                    "{}{}\n{} of the list, {:.0}% of the gap · {}",
                    if same {
                        "Earlier in the series · "
                    } else {
                        ""
                    },
                    o.info.title,
                    plural(n, "word"),
                    100. * tokens as f64 / gap as f64,
                    pct(o.counted.pct())
                ),
                vec![open(&o.info.id)],
            ))
        }
        rows.push(buttons(vec![button(
            "Hide preparatory books",
            json!({"others":false}),
            true,
        )]))
    } else if gap > 0 {
        rows.push(buttons(vec![button(
            "Books that prepare for this one",
            json!({"others":true}),
            false,
        )]))
    }
    let mut total = b.counted;
    let items = ordered
        .iter()
        .map(|(k, t)| {
            total.change(t, true);
            item(
                format!(
                    "{} · {} · {:+.2} points · {} after",
                    t.shown,
                    plural(t.count as usize, "occurrence"),
                    percent(t.count, b.counted.total),
                    pct(total.pct())
                ),
                k,
            )
        })
        .collect();
    paginate(rows, x.v, items);
    Ok(board)
}
pub(in super::super) fn transfer(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let mut stmt = x.c.prepare(
        "SELECT coalesce(a.book,n.book),min(day),max(day)
                     FROM native_days n LEFT JOIN aliases a ON a.old=n.book
                     WHERE lang=? GROUP BY 1",
    )?;
    let read = stmt
        .query_map([x.lang], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, i32>(1)?, r.get::<_, i32>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<Map<_, _>>>()?;
    let fit = |b: &Book| b.profiled && read.contains_key(&b.info.id);
    // The book finished last is the answer until another is asked for.
    let mut known = (0..s.books.len())
        .filter(|i| fit(&s.books[*i]))
        .collect::<Vec<_>>();
    known.sort_by_key(|i| {
        let e = &s.books[*i].info;
        std::cmp::Reverse((e.finished.is_some(), e.finished.unwrap_or(read[&e.id].1)))
    });
    // A book asked for by name is not swapped for another without a word.
    let asked = s.find(x.text("book", ""));
    let unread = asked.filter(|i| !read.contains_key(&s.books[*i].info.id));
    let usual = known
        .first()
        .copied()
        .filter(|_| x.v["choose"] != true && unread.is_none());
    let Some(i) = asked.filter(|i| fit(&s.books[*i])).or(usual) else {
        pick_book(
            x,
            s,
            "Choose a book you have read to see what it added.",
            rows,
            fit,
        );
        return Ok(boards::choose(
            "What this book taught me",
            &unread.map_or("See which words a book you read added".into(), |i| {
                format!("No reading recorded for {} yet", s.books[i].info.title)
            }),
            !known.is_empty(),
        ));
    };
    let b = &s.books[i];
    let t = s.timeline(x.c, x.lang, x.today)?;
    let (first, last) = read[&b.info.id];
    let finish = b.info.finished.unwrap_or(last).max(first);
    let done = b.info.finished.is_some();
    rows.push(book(
        &b.info.id,
        format!(
            "{}\n{} → {}{}",
            b.info.title,
            date(first),
            date(finish),
            if done { "" } else { " · not finished" }
        ),
        vec![
            button(
                "Other book",
                json!({"book":"","choose":true,"page":0}),
                false,
            ),
            open(&b.info.id),
        ],
    ));
    let start = first - 1;
    let Some(before) = t.at(s, i, start.max(t.first)) else {
        rows.push(line("No countable words in this book."));
        return Ok(boards::choose(
            "What this book taught me",
            "This book has no countable words",
            true,
        ));
    };
    if first <= t.first {
        rows.push(line(format!("Reading began before vocabulary history ({}). Words known by then are not counted as gains.",date(t.first))))
    }
    let start = start.max(t.first);
    let after = t.at(s, i, finish.max(start)).unwrap_or(before);
    // Contact is only known with detailed encounter tracking.
    let mut met = Set::new();
    let mut stmt = x.c.prepare(
        "SELECT DISTINCT word FROM encounters WHERE lang=? AND book=? AND day BETWEEN ? AND ?",
    )?;
    for w in stmt.query_map(params![x.lang, b.info.id, first, finish], |r| {
        r.get::<_, String>(0)
    })? {
        let raw = w?;
        met.insert(known::key(x.l, &raw));
        if x.l.is_zh() {
            met.insert(raw);
        }
    }
    let known_all = known::Known::load(x.c, x.lang, x.today)?;
    let terms = s.terms(i)?;
    let unknown = terms
        .iter()
        .filter(|(k, t2)| !t2.name && !t.known(k, start))
        .collect::<Vec<_>>();
    let mut credited = vec![];
    let mut confirmed = vec![];
    let mut later = vec![];
    for (k, e) in &unknown {
        // A temporary gain followed by a loss before the finish is not a
        // transfer. Use the observation supporting the word at the endpoint.
        let until = if t.known(k, finish) { finish } else { x.today };
        let Some(d) = t.words.get(*k).and_then(|v| {
            v.iter()
                .rev()
                .find(|d| d.day <= until)
                .filter(|d| d.gain && d.reason == 0 && d.day > start)
        }) else {
            continue;
        };
        if d.day > finish && d.segment != 3 {
            later.push((*k, *e, *d))
        } else if d.segment == 3 {
            // If later confirmed by Anki or manual mark, upgrade from credited to confirmed.
            if known_all.now(k).is_some_and(|seg| seg <= 2) {
                confirmed.push((*k, *e, *d))
            } else {
                credited.push((*k, *e, *d))
            }
        } else {
            confirmed.push((*k, *e, *d))
        }
    }
    rows.push(head(format!(
        "{} → {} in this book",
        pct(before.pct()),
        pct(after.pct())
    )));
    rows.push(line(format!(
        "{} unknown at the start · {}",
        plural(unknown.len(), "word"),
        if met.is_empty() {
            "contact not recorded, turn on detailed encounters in History".into()
        } else {
            format!(
                "{} met while reading",
                unknown.iter().filter(|(k, _)| met.contains(&***k)).count()
            )
        }
    )));
    rows.push(choices(
        x.v,
        "part",
        &["Confirmed", "Credited by reading", "Learned later"],
    ));
    rows.push(line(format!(
        "{} confirmed by Anki or by you · {} credited when marked read · {} learned after",
        confirmed.len(),
        credited.len(),
        later.len()
    )));
    let gains = confirmed
        .iter()
        .chain(&credited)
        .map(|g| &**g.0)
        .collect::<Set<_>>();
    let sums = (credited.len(), confirmed.len());
    let mut part = match x.text("part", "Confirmed") {
        "Credited by reading" => credited,
        "Learned later" => later,
        _ => confirmed,
    };
    part.sort_by_key(|g| std::cmp::Reverse(g.1.count));
    let items = part
        .iter()
        .map(|(k, e, d)| {
            item(
                format!(
                    "{} · {} · {} · {}",
                    e.shown,
                    plural(e.count as usize, "occurrence"),
                    date(d.day),
                    LABELS[d.segment as usize]
                ),
                k,
            )
        })
        .collect();
    paginate(rows, x.v, items);
    let rest = unknown
        .iter()
        .filter(|(k, e)| !e.known && !gains.contains(&***k))
        .map(|(k, _)| &**k)
        .collect::<Set<_>>();
    let mut others = vec![];
    // The gains come first, then the words still unknown.
    let wanted = s.wanted(gains.iter().copied().chain(rest.iter().map(|k| &***k)));
    for (j, o) in s.books.iter().enumerate() {
        if j == i || o.counted.total == 0 {
            continue;
        }
        // A word can be a name in a different book. Recompute the denominator
        // there, using the finish for observed lift and today for potential lift.
        let mut at_finish = t.at(s, j, finish.max(start)).unwrap_or_default();
        let finish_pct = at_finish.pct();
        let mut simulated = o.counted;
        let mut shared = boards::Shared::default();
        for (at, term) in s.uses(j, &wanted)? {
            if at < gains.len() {
                at_finish.change(&term, false);
                shared.words.push(at);
                shared.times += term.count
            } else if !term.known {
                simulated.change(&term, true);
            }
        }
        let real = finish_pct - at_finish.pct();
        let maybe = simulated.pct() - o.counted.pct();
        if real > 0. || maybe > 0. {
            others.push((real, maybe, o, j, shared))
        }
    }
    others.sort_by(|a, b| (b.0, b.1).partial_cmp(&(a.0, a.1)).unwrap());
    let mut helped = line(
        "Effect on other books · gains that happened, and what the words still unknown would add if learned",
    );
    helped["anchor"] = json!("helped");
    rows.push(helped);
    let board = boards::transfer(
        s,
        boards::Taught {
            i,
            before,
            after,
            done,
            met: (!met.is_empty())
                .then(|| unknown.iter().filter(|(k, _)| met.contains(&***k)).count()),
            credited: sums.0,
            confirmed: sums.1,
            helped: others
                .iter()
                .filter(|o| o.0 > 0.)
                .map(|o| (o.0, o.3, &o.4))
                .collect(),
            others: known,
        },
    );
    for (real, maybe, o, ..) in others.into_iter().take(12) {
        let mut parts = vec![];
        if real > 0. {
            parts.push(format!("+{real:.2} points gained"))
        }
        if maybe > 0. {
            parts.push(format!("+{maybe:.2} if learned"))
        }
        parts.push(format!("{} now", pct(o.counted.pct())));
        rows.push(book(
            &o.info.id,
            format!("{}\n{}", o.info.title, parts.join(" · ")),
            vec![open(&o.info.id)],
        ))
    }
    Ok(board)
}
/// Explicit choices of these sections. Nothing here touches a word or a card.
pub(in super::super) fn command(x: &Ctx, s: Option<&Shelf>, cmd: &Value) -> Result<Option<Value>> {
    let id = field(cmd, "id", "");
    match field(cmd, "do", "") {
        "freeze" => {
            let id = freeze(x, s.ok_or("Library analysis is still loading")?, cmd)?;
            return Ok(Some(
                json!({"set":format!("frozen:{id}"),"choose":"","page":0}),
            ));
        }
        "drop_set" => {
            for key in records::all(x.c, x.lang, "set")?.into_keys() {
                if key.split('/').next() == Some(id) {
                    records::put(
                        x.c,
                        x.lang,
                        &cmd["clock"],
                        x.today,
                        "set",
                        &key,
                        Value::Null,
                    )?
                }
            }
            return Ok(Some(json!({"set":"","confirm":"","page":0})));
        }
        "later" => records::put(
            x.c,
            x.lang,
            &cmd["clock"],
            x.today,
            "later",
            required(cmd, "id")?,
            if cmd["on"] == true {
                json!({})
            } else {
                Value::Null
            },
        )?,
        _ => return Ok(None),
    }
    Ok(Some(json!({})))
}
/// Daily stock series for goals: hundredths of a percent for one book, or the
/// number of books that meet a rule. Days changed by other sources are bulk.
pub(in super::super::super) fn series(
    c: &Connection,
    s: &Shelf,
    lang: &str,
    today: i32,
    book: Option<&str>,
    rule: &str,
) -> Result<(Map<i32, i64>, Set<i32>)> {
    let t = s.timeline(c, lang, today)?;
    let mut out = Map::new();
    let mut bulk = Set::new();
    let from = t.first.max(today - 3660);
    let ids = match book {
        Some(id) => s.find(id).into_iter().collect::<Vec<_>>(),
        None => (0..s.books.len()).collect(),
    };
    let rule = Rule::parse(rule);
    for day in from..=today {
        let all = ids
            .iter()
            .filter_map(|i| t.at(s, *i, day))
            .collect::<Vec<_>>();
        if all.is_empty() {
            continue;
        }
        let n = if book.is_some() {
            (all[0].known as i64 * 10000) / all[0].total.max(1) as i64
        } else if let Some(r) = rule {
            all.iter().filter(|c| r.meets(**c)).count() as i64
        } else {
            continue;
        };
        out.insert(day, n);
    }
    for ((i, day), a) in &t.adjustments {
        if a.net != 0 && ids.contains(i) {
            bulk.insert(*day);
        }
    }
    Ok((out, bulk))
}

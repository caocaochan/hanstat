//! The journal as pages. Each says one thing first: the year, the day, the
//! event, the record, the next tier or the month. All figures come from the
//! facts and reports the rows below use.
use super::super::{
    board::*,
    reading::boards::{below, tool, whole},
};
use super::*;
use reading::{Data, Session};

/// `Friday, 18 December`, with the year once it differs.
pub(super) fn long(day: i32, today: i32) -> String {
    let (y, m, d) = ymd(day);
    let year = if y == ymd(today).0 {
        String::new()
    } else {
        format!(" {y}")
    };
    format!("{}, {d} {}{year}", weekday(day), MONTHS[m - 1])
}
fn day_month(day: i32, today: i32) -> String {
    let (y, m, d) = ymd(day);
    let year = if y == ymd(today).0 {
        String::new()
    } else {
        format!(" {y}")
    };
    format!("{d} {}{year}", MONTHS[m - 1])
}
/// `30 minutes`, and hours once they say it better.
fn spoken(ms: i64) -> String {
    if (60_000..3_600_000).contains(&ms) {
        plural((ms / 60_000) as usize, "minute")
    } else {
        hm(ms)
    }
}
/// `+14 min`
fn more_or_less(n: i64, text: impl Fn(i64) -> String) -> (String, &'static str) {
    match n {
        0 => ("Same as before".into(), "muted"),
        n if n > 0 => (format!("+{}", text(n)), "green"),
        n => (format!("−{}", text(-n)), "red"),
    }
}
fn show(label: &str, patch: Value) -> Value {
    button(label, patch, false)
}
fn view_day(label: &str, day: i32) -> Value {
    button(label, open_day(day), false)
}
/// The figure of a measure as it stands in a card.
fn figure(f: &Facts, m: Measure, n: i64) -> String {
    match m {
        Measure::Time | Measure::Listening if n >= 60_000 => hm(n),
        _ => f.text(m, n),
    }
}
/// Turns to the period before or after.
fn turns(x: &Ctx, (from, to): (i32, i32), first: i32, block: &mut Value) {
    let set = |d: i32| button("", json!({"shown":d,"ev":null,"page":0}), false);
    block["prev"] = if from > first {
        set(from - 1)
    } else {
        Value::Null
    };
    block["next"] = if to < x.today {
        set((to + 1)
            .max(time::period(if to - from > 40 { "Year" } else { "Month" }, to + 1).1)
            .min(x.today))
    } else {
        Value::Null
    };
}

pub(super) fn calendar(x: &Ctx, f: &Facts) -> Result<Value> {
    let m = Measure::parse(x.text("heat_by", ""));
    let zoom = x.text("cal_zoom", "Year");
    let at = shown(x);
    let (from, to) = time::period(zoom, at);
    let end = to.min(x.today);
    let shades = calendar::shades(f, m);
    let active = |a: i32, b: i32| {
        (a..=b.min(x.today))
            .filter(|d| f.value(m, *d).unwrap_or(0) > 0)
            .count()
    };
    let mut b = Board::new("Calendar");
    b.set("period", json!({"label":m.name(),"menu":MEASURES.iter().map(|(k,n)| button(n,json!({"heat_by":n,"page":0}),*k==m)).collect::<Vec<_>>()}));
    let some = active(from, end);
    let known = (from..=end).any(|d| f.value(m, d).is_some());
    let mut top = json!({"value":if zoom=="Month" {month_name(at)} else {year(at).to_string()},
        "sub":if known {format!("{} · {}",m.name(),plural(some,"active day"))} else {format!("{} · nothing recorded",m.name())},
        "choice":(["Month","Year"].map(|z| button(z,json!({"cal_zoom":z,"page":0}),z==zoom)))});
    turns(x, (from, to), f.first(), &mut top);
    b.put("top", top);
    let cell = |d: i32| json!({"n":f.value(m,d).map(|n| calendar::level(shades,n)),"on":d==at,"patch":{"shown":d},"say":calendar::sentence(f,m,d)});
    let ws = board::week_start(x);
    if zoom == "Month" {
        let mut cells = vec![json!({}); board::week_offset(from, ws)];
        cells.extend((from..=to).map(|d| {
            let mut c = if d <= x.today { cell(d) } else { json!({}) };
            c["label"] = json!((d - from + 1).to_string());
            c["ring"] = json!(d <= x.today && f.goal_met(d));
            c["now"] = json!(d == x.today);
            c
        }));
        b.put("month", json!({"items":cells,"week_start":ws,"note":if f.daily.is_empty() {"Outline = no record"} else {"Ring = goal met  ·  Outline = no record"}}));
    } else {
        let start = from - board::week_offset(from, ws) as i32;
        let weeks = (to - start) / 7 + 1;
        let cols = (0..weeks)
            .map(|w| {
                (0..7)
                    .map(|i| match start + w * 7 + i {
                        d if d < from || d > end => Value::Null,
                        d => cell(d),
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let months = (from..=to)
            .filter(|d| *d == from || ymd(*d).2 == 1)
            .map(|d| json!([(d - start) / 7, MONTH_NAMES[ymd(d).1 - 1]]))
            .collect::<Vec<_>>();
        b.put(
            "heat",
            json!({"cols":cols,"months":months,"days":true,"week_start":ws,"scale":calendar::scale(f,m,shades)}),
        );
    }
    let value = f.value(m, at);
    let said = value.map_or("not recorded".into(), |n| {
        if m == Measure::Time {
            spoken(n)
        } else {
            figure(f, m, n)
        }
    });
    b.put("foot", json!({"title":format!("{} {}  ·  {said}",dow(at),dm(at)),"sub":"","button":view_day("View day",at)}));
    if m == Measure::Reviews && f.reviewed.is_none_or(|r| r.1 < x.today) {
        b.put("note", json!({"tone":"yellow","text":f.reviewed.map_or("No review history imported yet.".into(),|r| format!("Reviews are known until {}.",dm(r.1))),"button":to_import()}));
    }
    // The chosen day, whatever the squares show.
    let r = f.read(at);
    let sessions: i64 = x.c.query_row(
        "SELECT count(*) FROM native WHERE lang=? AND day=? AND session!=''",
        params![x.lang, at],
        |r| r.get(0),
    )?;
    let mut facts = vec![];
    if m != Measure::Time {
        facts.push(fact("Reading time", hm(f.time(r))))
    }
    facts.push(fact("Sessions", sessions));
    facts.push(fact(f.unit.plural_title(), count(f.volume(r) as u64)));
    let goal = f.goal(at);
    let met = f.goal_met(at);
    if let Some(g) = goal {
        let mut v = fact(
            "Daily goal",
            if g.minutes > 0 {
                format!("{} min", g.minutes)
            } else {
                count(g.chars)
            },
        );
        v["tone"] = json!(if met { "green" } else { "" });
        facts.push(v)
    }
    let sub = match (value, goal) {
        (None, _) => "Nothing was recorded yet",
        (_, Some(_)) if met => "Daily goal reached",
        (_, Some(_)) if at == x.today => "Daily goal not reached yet",
        (_, Some(_)) => "Below the daily goal",
        _ => m.name(),
    };
    b.side(
        ("calendar", &long(at, x.today)),
        value.map_or("No record".into(), |n| figure(f, m, n)),
        sub,
        facts,
        view_day("View day", at),
        if zoom == "Month" {
            show("See year", json!({"cal_zoom":"Year"}))
        } else {
            show("See month", json!({"cal_zoom":"Month"}))
        },
    );
    let goals = !f.daily.is_empty();
    let (ya, _) = time::period("Year", at);
    let mut months = vec![];
    let mut a = ya;
    while a <= x.today && ymd(a).0 == ymd(ya).0 {
        let (_, z) = time::period("Month", a);
        let (n, days) = f.sum(m, a, z);
        if days > 0 {
            let mut sub = plural(active(a, z), "active day");
            if goals {
                sub += &format!(
                    " · {}",
                    plural(
                        (a..=z.min(x.today)).filter(|d| f.goal_met(*d)).count(),
                        "goal day"
                    )
                )
            }
            months.push(json!({"icon":"calendar","plain":true,"title":MONTHS[ymd(a).1-1],"sub":sub,"value":figure(f,m,n),"tone":"lavender",
                "button":show("",json!({"cal_zoom":"Month","shown":z.min(x.today)}))}))
        }
        a = z + 1
    }
    months.reverse();
    b.shelf(
        "Monthly totals",
        below("See all", json!({"cal_zoom":"Year"})),
        months,
        3,
    );
    b.links(
        "Journal tools",
        vec![
            link("list", "Timeline", "Timeline"),
            link("trophy", "Personal bests", "Records"),
            link("image", "Monthly recap", "Recap"),
        ],
    );
    Ok(b.0)
}
fn to_import() -> Value {
    to("Import reviews", "Import")
}

/// Where a session began, for the button that opens its text.
fn began(x: &Ctx, d: &Data, s: &Session) -> Result<Option<reading::Place>> {
    use rusqlite::OptionalExtension;
    let span = x.c.query_row(
        "SELECT json_extract(payload,'$.extra.chapter'),json_extract(payload,'$.extra.paragraph'),json_extract(payload,'$.extra.start')
         FROM events WHERE lang=? AND day=? AND kind='span' AND session=? ORDER BY at_ms LIMIT 1",
        params![x.lang, s.day, reading::root(&s.id)],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?;
    Ok(span.or_else(|| s.looks.iter().find_map(|i| d.looks[*i].place)))
}
/// One day over the page it was opened from.
pub(super) fn day(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    day: i32,
    data: &Data,
    mine: &[&Session],
    kinds: &[bests::Kind],
) -> Result<Value> {
    let mut b = Board::new(&long(day, x.today));
    b.set("day", json!(true))
        .set("back", json!({"label":"Back","action":"back"}));
    let first = f.first();
    let mut menu = vec![button("Today", open_day(x.today), day == x.today)];
    menu.extend(
        f.days
            .keys()
            .rev()
            .filter(|d| **d < x.today)
            .take(9)
            .map(|d| button(anki::named(*d, x.today), open_day(*d), *d == day)),
    );
    b.set("period", json!({"label":between_year(day),"prev":if day>first {view_day("",day-1)} else {Value::Null},
        "next":if day<x.today {view_day("",day+1)} else {Value::Null},"menu":menu}));
    let r = f.read(day);
    let goal = f.goal(day);
    let met = f.goal_met(day);
    let mut sub = vec![];
    if f.volume(r) > 0 {
        sub.push(format!("{} {}", count(f.volume(r) as u64), f.unit.plural()))
    }
    if !mine.is_empty() {
        sub.push(plural(mine.len(), "session"))
    }
    if !f.listening && r.heard_ms > 0 {
        sub.push(format!("and {} of listening", hm(r.heard_ms)))
    }
    if sub.is_empty() {
        sub.push(if f.days.keys().next().is_none_or(|d| day < *d) {
            "Before the first recorded reading".into()
        } else {
            "Nothing was read on this day".into()
        })
    }
    let mut top = json!({"value":if f.time(r)>0 {spoken(f.time(r))} else {"No reading".into()},"sub":sub.join(" · ")});
    if goal.is_some() && (met || f.time(r) > 0) {
        top["right"] = json!(if met {
            "Goal met"
        } else if day == x.today {
            "Goal not met yet"
        } else {
            "Goal not met"
        });
        top["tone"] = json!(if met { "green" } else { "muted" })
    }
    b.put("top", top);
    if let Some(g) = goal {
        let all = f.everything.get(&day).copied().unwrap_or_default();
        let (n, most, unit) = if g.minutes > 0 {
            (f.time(all) / 60_000, i64::from(g.minutes), "min")
        } else {
            (f.volume(all), g.chars as i64, f.unit.plural())
        };
        b.put("meter", json!({"under":true,"label":"Daily reading goal","value":format!("{} / {} {unit}",count(n as u64),count(most as u64)),"n":n as f64/most.max(1) as f64,"tone":if met {"green"} else {"accent"}}));
    }
    let chosen = mine
        .iter()
        .find(|v| v.id == x.text("sess", ""))
        .or(mine.first());
    b.put("rows", json!({"rows":mine.iter().map(|v| {
        let mut t = vec![anki::clock(v.start)];
        if v.units > 0 {
            t.push(format!("{} {}", count(v.units as u64), f.unit.plural()))
        }
        if v.mode != reading::Mode::Silent {
            t.push(v.mode.name().to_lowercase())
        }
        json!({"cover":v.book,"title":v.title,"plain":true,"sub":t.join(" · "),"value":hm(v.ms),"tone":"accent",
            "on":mine.len()>1&&chosen.is_some_and(|c| c.id==v.id),"button":show("",json!({"sess":v.id}))})
    }).collect::<Vec<_>>()}));
    let wide = Ctx { end: x.today, ..*x };
    if let Some(v) = chosen {
        let place = began(&wide, data, v)?;
        let mut sub = format!("{}–{}", anki::clock(v.start), anki::clock(v.end));
        if let Some(p) = place {
            sub += &format!(" · Chapter {}", p.0 + 1)
        }
        let mut facts = vec![];
        if v.paced() {
            facts.push(fact(
                "Reading speed",
                format!(
                    "{} {}",
                    whole(v.pace()),
                    reading::boards::per_minute(f.unit)
                ),
            ))
        }
        facts.push(fact(
            "Lookups",
            if v.watched {
                count(v.looks.len() as u64)
            } else {
                "Not recorded throughout".into()
            },
        ));
        let saved: i64 = x.c.query_row("SELECT count(DISTINCT word) FROM events WHERE lang=? AND day=? AND kind='save' AND at_ms BETWEEN ? AND ?", params![x.lang, day, v.start, v.end], |r| r.get(0))?;
        facts.push(fact("Words saved", saved));
        let here = s.find(&v.book).is_some();
        let session = show(
            "View session",
            json!({"tab":"Pace","open":v.id,"day":null,"page":0}),
        );
        let mut go = place
            .filter(|_| here)
            .map_or_else(|| session.clone(), |p| reading::passage(&v.book, p));
        if place.is_some() && here {
            go["label"] = json!("Open passage")
        }
        b.side(
            (
                "book",
                if v.mode == reading::Mode::Silent {
                    "Reading session"
                } else {
                    "Listening session"
                },
            ),
            &v.title,
            sub,
            facts,
            go,
            if place.is_some() && here {
                session
            } else if here {
                let mut o = open(&v.book);
                o["label"] = json!("View book");
                o
            } else {
                Value::Null
            },
        );
        b.0["side"]["hanzi"] = json!(true)
    } else {
        b.side(
            ("calendar", "This day"),
            if r.any() { "No sessions" } else { "No reading" },
            if r.any() {
                "The totals come from an older tracker"
            } else {
                "Other activity stands below"
            },
            vec![],
            show(
                "Show in calendar",
                json!({"tab":"Calendar","shown":day,"day":null,"page":0}),
            ),
            Value::Null,
        );
    }
    // What else happened.
    let mut also = vec![];
    let row = |icon: &str, tone: &str, title: &str, sub: String, value: String, b: Value| json!({"icon":icon,"plain":true,"title":title,"sub":sub,"value":value,"tone":tone,"button":b});
    let go = |tab: &str, more: Value| {
        let mut p = json!({"tab":tab,"end":day,"day":null,"page":0});
        for (k, v) in more.as_object().into_iter().flatten() {
            p[k] = v.clone()
        }
        show("", p)
    };
    if let Some(v) = f.known.get(&day) {
        let mut before = Set::new();
        for (d, w, to) in f.k.turns() {
            if d >= day {
                break;
            }
            if to.is_some() {
                before.insert(w);
            }
        }
        let back = v.iter().filter(|w| before.contains(w.as_str())).count();
        let sub = match (v.len() - back, back) {
            (_, 0) => named_words(v),
            (n, back) => format!("{} new · {back} recovered", count(n as u64)),
        };
        also.push(row(
            "cards",
            "green",
            "Words learned",
            sub,
            plural(v.len(), "word"),
            go(
                "Vocabulary",
                json!({"list":"First gains","days":1,"more":true}),
            ),
        ))
    }
    if let Some(v) = f.mature.get(&day) {
        also.push(row(
            "sprout",
            "green",
            "Became mature",
            named_words(v),
            plural(v.len(), "word"),
            go("Vocabulary", json!({})),
        ))
    }
    let words = |kind: &str| -> Result<Vec<String>> {
        Ok(x.c.prepare("SELECT DISTINCT word FROM events WHERE lang=? AND day=? AND kind=? AND word!='' ORDER BY at_ms")?
            .query_map(params![x.lang, day, kind], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    };
    let looks = words("lookup")?;
    if !looks.is_empty() {
        let n = f.lookups.get(&day).copied().unwrap_or(looks.len() as i64);
        also.push(row(
            "search",
            "lavender",
            "Dictionary use",
            plural(looks.len(), "different word"),
            plural(n as usize, "lookup"),
            go("Lookups", json!({})),
        ))
    }
    if let Some(&n) = f.reviews.get(&day) {
        let (mut spent, mut decks) = (0i64, Set::new());
        let mut seen_reviews = Set::<(String, i64)>::new();
        let all = reviews::active(x.c, x.lang)?;
        for a in all.values() {
            let of = a
                .batch
                .cards
                .iter()
                .map(|c| (c.id, (c.deck.as_str(), c.guid.as_deref())))
                .collect::<std::collections::HashMap<_, _>>();
            for r in a
                .batch
                .reviews
                .iter()
                .filter(|r| r.rating > 0 && r.kind < 4 && r.day == day)
            {
                if let Some(&(deck, guid)) = of.get(&r.card) {
                    if let Some(g) = guid.filter(|g| !g.is_empty())
                        && !seen_reviews.insert((g.to_owned(), r.id))
                    {
                        continue;
                    }
                    spent += i64::from(r.duration);
                    decks.insert(deck);
                } else {
                    spent += i64::from(r.duration);
                }
            }
        }
        let place = match decks.iter().collect::<Vec<_>>().as_slice() {
            [one] => one.rsplit("::").next().unwrap_or(one).to_owned(),
            v => plural(v.len(), "deck"),
        };
        also.push(row(
            "review",
            "lavender",
            "Reviews",
            if spent > 0 {
                format!("{place} · {}", hm(spent))
            } else {
                place
            },
            plural(n as usize, "review"),
            go("Anki Today", json!({})),
        ))
    }
    for (kind, icon, title, tab) in [
        ("save", "save-word", "Words saved", "Vocabulary"),
        ("card", "add-card", "Cards made", "Mining"),
    ] {
        let v = words(kind)?;
        if !v.is_empty() {
            also.push(row(
                icon,
                "lavender",
                title,
                named_words(&v),
                plural(v.len(), if kind == "card" { "card" } else { "word" }),
                go(tab, json!({})),
            ))
        }
    }
    let lost = f.k.lost(day);
    if !lost.is_empty() {
        also.push(row(
            "history",
            "red",
            "No longer known",
            named_words(&lost),
            plural(lost.len(), "word"),
            go("Vocabulary", json!({"list":"Losses","days":1,"more":true})),
        ))
    }
    let mut special = vec![];
    for &i in f.finished.get(&day).into_iter().flatten() {
        let info = &s.books[i].info;
        special.push(json!({"cover":info.id,"plain":true,"title":info.title,"sub":"Finished","value":"","button":open(&info.id)}))
    }
    for g in f.goals.iter().filter(|g| g.day == day) {
        special.push(row(
            "target",
            "green",
            &g.name,
            "Goal reached".into(),
            String::new(),
            show("", json!({"tab":"Goal detail","goal":g.id,"day":null})),
        ))
    }
    for a in awards::kept(x)?.into_iter().filter(|a| a.day == day) {
        let mut r = row(
            "medal",
            "yellow",
            a.name(),
            "Achievement".into(),
            String::new(),
            show(
                "",
                json!({"tab":"Achievements","award":a.id,"day":null,"page":0}),
            ),
        );
        r["emblem"] = json!(awards::emblem(x, &a.id, a.least));
        special.push(r)
    }
    for k in kinds.iter().filter(|k| k.daily) {
        if let Some(i) = k.list.iter().position(|v| v.to == day) {
            special.push(row(
                "trophy",
                "yellow",
                &title_of(f, k),
                if i + 1 == k.list.len() {
                    "Record, still the best"
                } else {
                    "A record then, beaten since"
                }
                .into(),
                short_of(k, &k.list[i]),
                show(
                    "",
                    json!({"tab":"Records","rec":id_of(k),"day":null,"page":0}),
                ),
            ))
        }
    }
    // The rare things first, then what most days have.
    special.extend(also);
    b.shelf(
        if day == x.today {
            "Also today"
        } else {
            "Also on this day"
        },
        below("See all", json!({})),
        special,
        3,
    );
    let mut browse = vec![];
    if day > first {
        browse.push(tool("calendar", "Previous day", view_day("", day - 1)))
    }
    if day < x.today {
        browse.push(tool("calendar", "Next day", view_day("", day + 1)))
    }
    browse.push(tool(
        "list",
        "Day in timeline",
        show(
            "",
            json!({"tab":"Timeline","line_zoom":"Day","shown":day,"day":null,"page":0}),
        ),
    ));
    browse.push(link("chart", "All reading activity", "Activity"));
    b.links("Browse", browse);
    Ok(b.0)
}
/// The first of many words, as many as a line holds.
fn named_words(v: &[String]) -> String {
    let mut t = v.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 4 {
        t += &format!(" and {} more", count(v.len() as u64 - 4))
    }
    t
}

enum What<'a> {
    Read(Read, usize),
    Daily(hanstat_stats::stats::Goal),
    Known(&'a [String]),
    Mature(&'a [String]),
    Finished(usize),
    Goal(&'a Reached),
    Award(awards::Kept),
    Round(usize),
}
struct Event<'a> {
    id: String,
    day: i32,
    /// When it ended, where a moment is known.
    at: Option<i64>,
    what: What<'a>,
}
/// How many events a page of the timeline has before it stops at a day.
const EVENTS: usize = 9;
const NAMES: [&str; 6] = [
    "All events",
    "Reading",
    "Books finished",
    "Goals reached",
    "New words",
    "Achievements",
];
pub(super) fn timeline(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    days: &Set<i32>,
    kind: usize,
    zoom: &str,
) -> Result<Value> {
    let mut b = Board::new("Timeline");
    let kinds = timeline::KINDS;
    let set = |i: usize| json!({"line_kind":kinds[i],"ev":null,"page":0});
    b.set("period", json!({"label":NAMES[kind],"menu":(0..6).map(|i| button(NAMES[i],set(i),i==kind)).collect::<Vec<_>>()}));
    let end = shown(x);
    let first = days.first().copied().unwrap_or(x.today);
    let browse = [
        (2, "book"),
        (4, "cards"),
        (3, "target"),
        (1, "chart"),
        (5, "medal"),
    ];
    b.links(
        "Browse by",
        browse
            .into_iter()
            .filter(|(i, _)| *i != kind)
            .take(3)
            .map(|(i, icon)| tool(icon, NAMES[i], button("", set(i), false)))
            .collect(),
    );
    let newest = days.range(..=end).next_back().copied().unwrap_or(end);
    let mut head = json!({"title":if zoom=="Day" {month_name(newest)} else if zoom=="Month" {year(newest).to_string()} else {"By year".into()},
        "choice":timeline::ZOOMS.map(|z| button(z,json!({"line_zoom":z,"ev":null,"page":0}),z==zoom))});
    if zoom != "Year" {
        let (a, z) = time::period(if zoom == "Day" { "Month" } else { "Year" }, end);
        turns(x, (a, z), first, &mut head);
    }
    b.put("head", head);
    if days.range(..=end).next().is_none() {
        b.put("top", json!({"value":if kind==0 {"Nothing recorded yet"} else {"Nothing of this kind yet"},"sub":if kind==0 {"Open a book, and it starts here"} else {"Choose another kind of event above"}}));
        return Ok(b.0);
    }
    let picked = x.text("ev", "");
    let older = |b: &mut Board, next: Option<i32>| {
        let mut foot = json!({"title":"","sub":"","button":next.map_or(Value::Null,|d| button("Earlier events",json!({"shown":d,"ev":null,"page":0}),false))});
        if end < x.today {
            foot["choice"] = json!([button(
                "Newest",
                json!({"shown":null,"ev":null,"page":0}),
                false
            )])
        }
        if next.is_some() || end < x.today {
            b.put("foot", foot);
        }
    };
    if zoom != "Day" {
        let mut rows = vec![];
        let mut side = None;
        let mut at = Some(newest);
        while let Some(d) = at.filter(|_| rows.len() < 12) {
            let (from, to) = time::period(zoom, d);
            let to = to.min(end);
            let id = date(from)[..7].to_owned();
            let name = if zoom == "Month" {
                month_name(from)
            } else {
                year(from).to_string()
            };
            let n = days.range(from..=to).count();
            let ms = f.days.range(from..=to).map(|d| f.time(*d.1)).sum::<i64>();
            let units = f
                .days
                .range(from..=to)
                .map(|d| d.1.units + d.1.heard)
                .sum::<i64>();
            let mut sub = plural(
                if kind <= 1 {
                    f.days.range(from..=to).count()
                } else {
                    n
                },
                if kind <= 1 { "reading day" } else { "day" },
            );
            if kind <= 1 && units > 0 {
                sub += &format!(" · {} {}", count(units as u64), f.unit.plural())
            }
            let on = picked == id || picked.is_empty() && side.is_none();
            if on {
                let sums = [Measure::Finished, Measure::Known, Measure::Goals]
                    .map(|m| fact(m.name(), count(f.sum(m, from, to).0 as u64)));
                let inside = if zoom == "Month" { "Day" } else { "Month" };
                side = Some((
                    name.clone(),
                    hm(ms),
                    plural(f.days.range(from..=to).count(), "reading day"),
                    sums.to_vec(),
                    button(
                        if zoom == "Month" {
                            "Show its days"
                        } else {
                            "Show its months"
                        },
                        json!({"line_zoom":inside,"shown":to,"ev":null,"page":0}),
                        false,
                    ),
                    button(
                        "Open recap",
                        json!({"tab":"Recap","recap_by":zoom,"shown":to,"page":0}),
                        false,
                    ),
                ))
            }
            rows.push(json!({"icon":"calendar","tone":"lavender","plain":true,"title":name,"sub":sub,"value":if ms>0 {hm(ms)} else {String::new()},"on":on,"button":button("",json!({"ev":id}),false)}));
            at = days.range(..from).next_back().copied();
        }
        b.put("rows", json!({"chain":true,"rows":rows}));
        older(&mut b, at);
        if let Some((name, value, sub, facts, go, also)) = side {
            b.side(("calendar", &name), value, sub, facts, go, also);
        }
        return Ok(b.0);
    }
    // The last moment and the number of sessions and books, by day.
    let mut spans = Map::<i32, (i64, usize)>::new();
    let mut stmt = x.c.prepare("SELECT day,max(ended),count(*) FROM native WHERE lang=? AND session!='' AND day<=? GROUP BY day")?;
    for r in stmt.query_map(params![x.lang, end], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as usize))
    })? {
        let (d, at, n) = r?;
        spans.insert(d, (at, n));
    }
    let kept = awards::kept(x)?;
    let rounds = timeline::rounds(f);
    let wanted = |k: usize| kind == 0 || kind == k;
    let of = |d: i32| {
        let mut v = vec![];
        let mut add = |k: usize, name: &str, at: Option<i64>, what| {
            if wanted(k) {
                v.push(Event {
                    id: format!("{name}/{d}"),
                    day: d,
                    at,
                    what,
                })
            }
        };
        let r = f.read(d);
        let (at, n) = spans.get(&d).map_or((None, 0), |s| (Some(s.0), s.1));
        // What the day led to first, as the day itself ran backwards.
        for (i, g) in f.goals.iter().enumerate().filter(|g| g.1.day == d) {
            add(3, &format!("goal{i}"), None, What::Goal(g))
        }
        if let Some(n) = rounds.get(&d) {
            add(4, "round", None, What::Round(*n))
        }
        for &i in f.finished.get(&d).into_iter().flatten() {
            add(2, &format!("book{i}"), None, What::Finished(i))
        }
        for a in kept.iter().filter(|a| a.day == d) {
            add(
                5,
                &format!("award{}{}", a.id, a.least),
                None,
                What::Award(a.clone()),
            )
        }
        if r.any() {
            add(1, "read", at, What::Read(r, n))
        }
        if kind == 0
            && f.goal_met(d)
            && let Some(g) = f.goal(d)
        {
            add(0, "daily", None, What::Daily(g))
        }
        if let Some(w) = f.known.get(&d) {
            add(4, "known", None, What::Known(w))
        }
        if let Some(w) = f.mature.get(&d) {
            add(4, "mature", None, What::Mature(w))
        }
        v
    };
    let mut all: Vec<Event> = vec![];
    let mut next = None;
    for d in days.range(..=end).rev().copied() {
        if all.len() >= EVENTS {
            next = Some(d);
            break;
        }
        all.extend(of(d))
    }
    let books = |d: i32| timeline::covers(f, s, d, d, 1).1;
    // A milestone says more than another day of reading.
    let chosen = all.iter().position(|e| e.id == picked).unwrap_or_else(|| {
        all.iter()
            .position(|e| {
                !matches!(
                    e.what,
                    What::Read(..) | What::Daily(_) | What::Known(_) | What::Mature(_)
                )
            })
            .unwrap_or(0)
    });
    for day in all.chunk_by(|a, b| a.day == b.day) {
        let rows = day.iter().map(|e| {
            let (icon, tone, title, sub) = match &e.what {
                What::Read(r, n) => {
                    let books = books(e.day);
                    let mut t = if *n > 0 { plural(*n, "session") } else { "Without start times".into() };
                    if books > 0 { t += &format!(" in {}", plural(books, "book")) }
                    ("book", "lavender", format!("{} {}", if r.ms == 0 { "Listened for" } else { "Read for" }, spoken(r.ms + r.heard_ms)), t)
                }
                What::Daily(g) => ("check", "green", "Reached your daily goal".into(), if g.minutes > 0 { format!("{} minutes of reading", g.minutes) } else { format!("{} {}", count(g.chars), f.unit.plural()) }),
                What::Known(w) => ("known-word", "blue", format!("{} became known", plural(w.len(), "word")), named_words(w)),
                What::Mature(w) => ("sprout", "blue", format!("{} became mature", plural(w.len(), "word")), named_words(w)),
                What::Finished(i) => ("books", "lavender", format!("Finished {}", s.books[*i].info.title), nth_book(f, e.day)),
                What::Goal(g) => ("trophy", "yellow", g.name.clone(), "Goal reached".into()),
                What::Award(a) => ("medal", "yellow", a.name().to_owned(), "Achievement".into()),
                What::Round(n) => ("trophy", "yellow", format!("{} words learned", count(*n as u64)), "Since your first record".into()),
            };
            let mut row = json!({"icon":icon,"tone":tone,"plain":true,"title":title,"sub":sub,"value":e.at.map_or(String::new(),anki::clock),"on":e.id==all[chosen].id,"button":button("",json!({"ev":e.id}),false)});
            if let What::Award(a) = &e.what {
                row["emblem"] = json!(awards::emblem(x, &a.id, a.least))
            }
            row
        }).collect::<Vec<_>>();
        b.put(
            "rows",
            json!({"title":long(day[0].day,x.today),"chain":true,"rows":rows}),
        );
    }
    older(&mut b, next);
    if let Some(e) = all.get(chosen) {
        event(x, s, f, e, &mut b)
    }
    Ok(b.0)
}
/// `12th book this year`
fn nth_book(f: &Facts, day: i32) -> String {
    let (a, _) = time::period("Year", day);
    let n = f.finished.range(a..=day).map(|d| d.1.len()).sum::<usize>();
    let end = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{end} book that year")
}
fn event(x: &Ctx, s: &Shelf, f: &Facts, e: &Event, b: &mut Board) {
    let when = long(e.day, x.today);
    let day = view_day("Show this day", e.day);
    let title = |icon| (icon, "Event details");
    match &e.what {
        What::Read(r, n) => {
            let books = timeline::covers(f, s, e.day, e.day, 1).1;
            b.side(
                title("book"),
                hm(r.ms + r.heard_ms),
                when,
                vec![
                    fact("Sessions", n),
                    fact("Books", books),
                    fact(f.unit.plural_title(), count((r.units + r.heard) as u64)),
                ],
                view_day("View day", e.day),
                show(
                    "Show in calendar",
                    json!({"tab":"Calendar","shown":e.day,"page":0}),
                ),
            );
        }
        What::Daily(g) => {
            let r = f.everything.get(&e.day).copied().unwrap_or_default();
            b.side(
                title("check"),
                "Daily goal",
                when,
                vec![
                    fact(
                        "Goal",
                        if g.minutes > 0 {
                            format!("{} min", g.minutes)
                        } else {
                            count(g.chars)
                        },
                    ),
                    fact("Reading time", hm(f.time(r))),
                ],
                view_day("View day", e.day),
                to("Open goals", "Goals"),
            );
        }
        What::Known(w) | What::Mature(w) => {
            let mature = matches!(e.what, What::Mature(_));
            let facts = w
                .iter()
                .take(3)
                .map(|w| json!({"label":w,"value":if mature {"Mature"} else {"Known"},"word":w}))
                .collect();
            let mut q = json!({"tab":"Vocabulary","list":"First gains","end":e.day,"days":1,"more":true,"page":0});
            if mature {
                q["basis"] = json!("Anki mature");
            }
            b.side(
                title(if mature { "learned" } else { "known-word" }),
                plural(w.len(), "word"),
                when,
                facts,
                view_day("View day", e.day),
                show("See all words", q),
            );
        }
        What::Finished(i) => {
            let info = &s.books[*i].info;
            let days = f.books.get(&info.id);
            let ms = days.map_or(0, |d| {
                d.range(..=e.day)
                    .map(|d| d.1.ms + d.1.heard_ms)
                    .sum::<i64>()
            });
            let mut facts = vec![fact(
                "Reading time",
                if ms > 0 {
                    hm(ms)
                } else {
                    "Not recorded".into()
                },
            )];
            if let Some(d) = days.and_then(|d| d.keys().next()).filter(|d| **d <= e.day) {
                facts.push(fact("First read", between(*d, *d, x.today)));
                facts.push(fact(
                    "From first to last",
                    plural((e.day - d + 1) as usize, "day"),
                ))
            }
            let mut go = open(&info.id);
            go["label"] = json!("View book");
            b.side(title("books"), &info.title, when, facts, go, day);
            b.0["side"]["hanzi"] = json!(true)
        }
        What::Goal(g) => {
            let mut facts = vec![];
            if let Some(due) = g.due {
                facts.push(fact("Target date", between(due, due, x.today)));
                let n = due - e.day;
                let mut v = fact(
                    "Reached",
                    match n {
                        0 => "On time".into(),
                        n => format!(
                            "{} {}",
                            plural(n.unsigned_abs() as usize, "day"),
                            if n > 0 { "early" } else { "late" }
                        ),
                    },
                );
                v["tone"] = json!(if n >= 0 { "green" } else { "yellow" });
                facts.push(v)
            }
            b.side(
                title("trophy"),
                &g.name,
                when,
                facts,
                show(
                    "View goal",
                    json!({"tab":"Goal detail","goal":g.id,"page":0}),
                ),
                day,
            );
        }
        What::Award(a) => {
            let mut facts = vec![];
            if a.points > 0 {
                facts.push(fact("Points", a.points))
            }
            if let Some(t) = title_book(x, s, &a.book) {
                facts.push(fact("With", t))
            }
            b.side(
                title("medal"),
                a.name(),
                when,
                facts,
                show(
                    "View achievements",
                    json!({"tab":"Achievements","award":a.id,"page":0}),
                ),
                day,
            );
        }
        What::Round(n) => {
            b.side(
                title("trophy"),
                format!("{} words", count(*n as u64)),
                when,
                vec![fact("Counted from", "Your first record")],
                to("View growth", "Vocabulary"),
                day,
            );
        }
    }
}
fn title_book(x: &Ctx, s: &Shelf, id: &str) -> Option<String> {
    super::title(x, s, id).filter(|_| !id.is_empty())
}

fn id_of(k: &bests::Kind) -> String {
    format!("{}/{}", k.group, k.name)
}
/// The record as a sentence would name it.
fn title_of(f: &Facts, k: &bests::Kind) -> String {
    let span = k.name.trim_start_matches("Best ");
    let span = if span.starts_with(char::is_numeric) {
        span.to_owned()
    } else {
        format!("a {span}")
    };
    match k.group {
        "Reading time" if k.name == "Best day" => "Longest reading day".into(),
        "Reading time" => format!("Most reading in {span}"),
        "Reading volume" => format!("Most {} in {span}", f.unit.plural()),
        "Vocabulary growth" => format!("Most new words in {span}"),
        "Most books finished" => format!("Most books in {span}"),
        _ => k.name.into(),
    }
}
/// The value without what its name already says.
fn short_of(k: &bests::Kind, b: &bests::Best) -> String {
    match (k.group, k.name) {
        ("Reading time", _) => hm(b.value as i64),
        ("Vocabulary growth", _) => plural(b.value as usize, "word"),
        ("Most books finished", _) => plural(b.value as usize, "book"),
        (_, "Fastest session") => format!("{} / min", whole(b.value)),
        ("Sessions", _) => hm(b.value as i64),
        (_, "Hardest book") => format!("{:.0} per 1,000", b.value),
        (_, "Fastest finish") => b.text.split(" · ").next().unwrap_or_default().into(),
        _ => b.text.clone(),
    }
}
fn when(b: &bests::Best, today: i32) -> String {
    if b.from == b.to {
        day_month(b.to, today)
    } else {
        between(b.from, b.to.min(today), today)
    }
}
pub(super) fn records(x: &Ctx, s: &Shelf, f: &Facts, data: &Data, kinds: &[bests::Kind]) -> Value {
    let mut b = Board::new("Personal bests");
    let by = x.text("best_by", "Calendar periods");
    let turn = |n: &str| json!({"best_by":n,"rec":null,"rec_at":null,"page":0});
    b.set("period", json!({"label":by,"menu":(["Calendar periods","Rolling periods"].map(|n| button(n,turn(n),n==by)))}));
    b.links(
        "Compare",
        vec![
            tool(
                "calendar",
                "Calendar periods",
                button("", turn("Calendar periods"), false),
            ),
            tool(
                "chart",
                "Rolling periods",
                button("", turn("Rolling periods"), false),
            ),
            link("medal", "View achievements", "Achievements"),
        ],
    );
    let has = kinds
        .iter()
        .filter(|k| !k.list.is_empty())
        .collect::<Vec<_>>();
    let want = x.text("rec", "");
    let Some(k) = has
        .iter()
        .find(|k| id_of(k) == want)
        .or_else(|| has.iter().find(|k| k.group == "Reading time"))
        .or(has.first())
        .copied()
    else {
        b.put("top", json!({"icon":"trophy","tone":"yellow","value":"No records yet","sub":"The first day of reading sets the first one"}));
        return b.0;
    };
    let last = k.list.len() - 1;
    let at = (x.num("rec_at", last as i32).max(0) as usize).min(last);
    let best = &k.list[at];
    let rolling = by == "Rolling periods" && k.name.contains("days");
    let before = at.checked_sub(1).map(|i| &k.list[i]);
    let lower = k.name == "Fastest finish";
    let mut top = json!({"icon":"trophy","tone":"yellow","value":short_of(k,best),"sub":format!("{} · {}",title_of(f,k),when(best,x.today))});
    if let Some(p) = before.filter(|_| !lower) {
        let d = best.value - p.value;
        top["right"] = json!(match (k.group, k.name) {
            ("Reading time", _)
            | ("Sessions", "Longest session" | "Longest uninterrupted reading") =>
                format!("+{}", hm(d as i64)),
            _ if d < 1. => format!("+{d:.1}"),
            _ => format!("+{}", whole(d)),
        })
    }
    b.put("top", top);
    // Each bar beat the one before it.
    let from = k.list.len().saturating_sub(6);
    let part = &k.list[from..];
    let time = k.group == "Reading time" || k.group == "Sessions" && k.name != "Fastest session";
    if part.len() > 1 && !lower {
        let scaled = |v: f64| if time { v / 60_000. } else { v };
        let most = part.iter().map(|p| scaled(p.value)).fold(0., f64::max);
        let (ticks, hi) = if time {
            let t = minute_ticks((most as i64).max(4));
            let hi = *t.last().unwrap() as f64;
            let hours = hi >= 240.;
            (t.iter().map(|t| json!({"at":*t as f64/hi,"label":if hours {format!("{}",(*t as f64/6.).round()/10.)} else {t.to_string()}})).collect::<Vec<_>>(), hi)
        } else {
            let (t, _, hi) = scale(0., most.max(1.), 3);
            (t, hi)
        };
        let months = part
            .iter()
            .map(|p| (ymd(p.to).0, ymd(p.to).1))
            .collect::<Set<_>>()
            .len()
            == part.len();
        b.put("bars", json!({"unit":format!("{} · {}",if rolling {"Best and second best"} else if k.daily {"Record days"} else {"Records"},if time {if hi>=240. {"hours"} else {"minutes"}} else if k.name=="Fastest session" {reading::boards::per_minute(f.unit)} else {match k.group {"Reading volume"=>f.unit.plural(),"Vocabulary growth"=>"words","Most books finished"=>"books","Streaks"=>"days",_=>"per 1,000"}}),
            "ticks":ticks,"bars":part.iter().enumerate().map(|(i,p)| json!({"label":if months && ymd(p.to).0==ymd(x.today).0 {MONTH_NAMES[ymd(p.to).1-1].into()} else if months {format!("{} {}",MONTH_NAMES[ymd(p.to).1-1],ymd(p.to).0%100)} else {dm(p.to)},
                "n":scaled(p.value)/hi,"value":short_of(k,p),"state":"","on":from+i==at,"say":format!("{} · {}",when(p,x.today),short_of(k,p)),"patch":{"rec":id_of(k),"rec_at":from+i}})).collect::<Vec<_>>()}));
    } else {
        b.put("note", json!({"text":if lower {format!("{}. {}.",best.text,k.rule)} else {format!("{}.",k.rule.trim_end_matches('.'))}}));
    }
    let mine = data
        .sessions
        .iter()
        .filter(|s| (best.from..=best.to).contains(&s.day))
        .collect::<Vec<_>>();
    let books = mine.iter().map(|s| &s.book).collect::<Set<_>>().len();
    let sub = title_book(x, s, &best.book).unwrap_or_else(|| {
        if mine.is_empty() {
            title_of(f, k)
        } else {
            format!(
                "{} across {}",
                plural(mine.len(), "session"),
                plural(books, "book")
            )
        }
    });
    let mut facts = vec![];
    if at == last {
        facts.push(fact("Current best", short_of(k, best)));
        if let Some(p) = before {
            facts.push(fact(
                if rolling {
                    "Second best"
                } else {
                    "Previous best"
                },
                short_of(k, p),
            ));
            facts.push(fact(
                if rolling {
                    "Its dates"
                } else {
                    "Previous date"
                },
                when(p, x.today),
            ))
        }
    } else {
        let n = &k.list[at + 1];
        facts.push(fact("Best then", short_of(k, best)));
        facts.push(fact("Beaten on", when(n, x.today)));
        facts.push(fact("Best now", short_of(k, &k.list[last])))
    }
    let patch = bests::link(k, best, x.today);
    let go = if !best.session.is_empty() {
        "Open session"
    } else if patch["day"].is_number() {
        "Open record day"
    } else if patch["tab"] == "Recap" {
        "Open recap"
    } else {
        "Show in calendar"
    };
    b.side(
        ("trophy", &title_of(f, k)),
        if best.from == best.to {
            between_year(best.to)
        } else {
            when(best, x.today)
        },
        sub,
        facts,
        button(go, patch, false),
        below("How records are counted", json!({})),
    );
    let first = [
        "Most books finished/Best month",
        "Sessions/Fastest session",
        "Vocabulary growth/Best week",
        "Reading time/Best day",
        "Streaks/Reading streak",
    ];
    let mut rest = has
        .iter()
        .filter(|o| id_of(o) != id_of(k))
        .collect::<Vec<_>>();
    rest.sort_by_key(|k| first.iter().position(|f| *f == id_of(k)).unwrap_or(9));
    let rows = rest.iter().take(LONG).map(|k| {
        let v = k.list.last().unwrap();
        let icon = match k.group { "Most books finished" | "Books" => "books", "Sessions" => "hourglass", "Vocabulary growth" => "cards", "Streaks" => "fire", "Reading volume" => "words", _ => "book" };
        let book = title_book(x, s, &v.book).map_or(String::new(), |t| format!("{t} · "));
        json!({"icon":icon,"plain":true,"title":title_of(f,k),"sub":format!("{book}{}",when(v,x.today)),"value":short_of(k,v),"tone":"lavender","button":button("",json!({"rec":id_of(k),"rec_at":null}),false)})
    }).collect();
    b.shelf("Other records", below("See all", json!({})), rows, 3);
    b.0
}
fn between_year(day: i32) -> String {
    format!("{} {}", dm(day), ymd(day).0)
}

/// `820k`, `1m`
fn compact(n: i64) -> String {
    let one = |v: f64, unit: &str| {
        let t = format!("{v:.1}");
        format!("{}{unit}", t.trim_end_matches(".0"))
    };
    match n {
        1_000_000.. => one(n as f64 / 1e6, "m"),
        10_000.. => format!("{}k", n / 1000),
        _ => count(n.max(0) as u64),
    }
}
/// What the next tier asks for.
fn asks(x: &Ctx, id: &str, least: i64) -> String {
    let n = awards::amount(x, id, least);
    match id {
        "first" => "Finish a book".into(),
        "books" => format!("Finish {n}"),
        "volume" => format!("Read {n}"),
        "hours" => format!("Read and listen for {n}"),
        "again" => format!("Meet {} mature words again", count(least as u64)),
        "flow" => format!("Read for {n} without a break"),
        "authors" => format!("Finish books by {n}"),
        _ => format!("Do better in {n}"),
    }
}
fn award_icon(id: &str) -> &'static str {
    match id {
        "first" | "volume" => "book",
        "books" | "authors" => "books",
        "hours" => "time",
        "again" => "cards",
        "flow" => "hourglass",
        "reread" => "repeat",
        _ => "medal",
    }
}
/// Where the evidence of an achievement stands.
fn evidence(id: &str) -> Value {
    let (label, patch) = match id {
        "first" | "books" | "authors" => (
            "View finished books",
            json!({"tab":"Timeline","line_kind":"Books","page":0}),
        ),
        "volume" => (
            "Show in calendar",
            json!({"tab":"Calendar","heat_by":"Volume","page":0}),
        ),
        "hours" => (
            "Show in calendar",
            json!({"tab":"Calendar","heat_by":"Reading time","page":0}),
        ),
        "again" => ("View words met again", json!({"tab":"Reinforce","page":0})),
        "flow" => (
            "View this record",
            json!({"tab":"Records","rec":"Sessions/Longest uninterrupted reading","page":0}),
        ),
        _ => ("View rereads", json!({"tab":"Rereads","page":0})),
    };
    button(label, patch, false)
}
pub(super) struct Shown<'a> {
    pub have: &'a [awards::Kept],
    /// Achievement and how far it is.
    pub now: Vec<(&'static awards::Award, i64)>,
    pub points: bool,
    pub since: i32,
}
pub(super) fn awards_off() -> Value {
    let turn = |label: &str, to: &str| send(label, json!({"do":"awards","to":to}));
    let mut b = Board::new("Achievements");
    b.put("top", json!({"icon":"trophy","tone":"yellow","value":"Achievements are off","sub":"Goals work the same with or without them"}));
    b.put("text", json!({"lines":["They mark long-term steps, such as a first finished book or 100 hours, in tiers with optional points."]}));
    b.put("text", json!({"lines":["Earlier history counts where it has a date. It is added quietly, without a celebration for each."]}));
    let mut go = turn("Count earlier reading", "all");
    go["primary"] = json!(true);
    b.put(
        "buttons",
        json!({"buttons":[go,turn("Start from today","today")]}),
    );
    b.links(
        "Without achievements",
        vec![
            link("trophy", "Personal bests", "Records"),
            link("target", "Goals", "Goals"),
            link("list", "Timeline", "Timeline"),
        ],
    );
    b.0
}
pub(super) fn achievements(x: &Ctx, d: Shown) -> Value {
    let mut b = Board::new("Achievements");
    let turn = |label: &str, to: &str| send(label, json!({"do":"awards","to":to}));
    if x.v["confirm"] == "awards" {
        b.set("back", button("Back", json!({"confirm":null}), false))
            .set("tall", json!(true));
        b.put("top", json!({"icon":"warning","tone":"yellow","value":"Turn achievements off?","sub":"On all your devices"}));
        b.put("text", json!({"lines":[format!("{} and their points are forgotten. Your history, records and goals stay. You can start again later, from today or with earlier reading.",plural(d.have.len(),"earned tier"))]}));
        let mut go = turn("Turn off and reset", "reset");
        go["danger"] = json!(true);
        b.put(
            "ends",
            json!({"cancel":button("Keep them",json!({"confirm":null}),false),"go":go}),
        );
        return b.0;
    }
    let list = x.text("award_list", "All");
    let pick = |n: &str| json!({"award_list":n,"page":0});
    let kinds = [
        ("All", "Earned and next"),
        ("Earned", "Earned"),
        ("Upcoming", "Next tiers"),
        ("Hidden", "Hidden"),
    ];
    b.set("period", json!({"label":kinds.iter().find(|k| k.0==list).map_or("Earned and next",|k| k.1),"menu":kinds.map(|(k,n)| button(n,pick(k),k==list))}));
    b.links(
        "Preferences",
        vec![
            tool(
                "list",
                if list == "Earned" {
                    "Show earned and next"
                } else {
                    "Show earned tiers"
                },
                button(
                    "",
                    pick(if list == "Earned" { "All" } else { "Earned" }),
                    false,
                ),
            ),
            tool("image", "Emblem style", action("", "emblem_settings")),
            tool(
                "audio",
                "Sounds and animation",
                action("", "sound_settings"),
            ),
        ],
    );
    let mut off = button("Turn achievements off…", json!({"confirm":"awards"}), false);
    off["danger"] = json!(true);
    let manage = json!({"label":"Manage achievements","menu":[turn(if d.points {"Hide points and ranks"} else {"Show points and ranks"},"points"),below("All tiers with their dates",json!({})),off]});
    let mine = |id: &str| d.have.iter().filter(|k| k.id == id).max_by_key(|k| k.least);
    let next = |a: &awards::Award| {
        awards::tiers(a, x.l)
            .iter()
            .copied()
            .find(|t| !d.have.iter().any(|k| k.id == a.id && k.least == *t))
    };
    let secret = |a: &awards::Award| a.hidden && mine(a.id).is_none();
    let all = d
        .now
        .iter()
        .map(|a| awards::tiers(a.0, x.l).len())
        .sum::<usize>();
    let points = d.have.iter().map(|k| k.points).sum::<u32>();
    let tally = |b: &mut Board| {
        let mut sub = vec![];
        if d.points {
            let (i, rank) = awards::rank(points);
            sub.push(plural(points as usize, "point"));
            sub.push(rank.to_owned());
            if let Some(n) = awards::RANKS.get(i + 1) {
                sub.push(format!("{} at {}", n.1, n.0))
            }
        }
        if d.since > 0 {
            sub.push(format!(
                "Counted from {}",
                between(d.since, d.since, x.today)
            ))
        }
        b.put(
            "foot",
            json!({"title":format!("{} of {all} tiers",d.have.len()),"sub":sub.join(" · ")}),
        );
    };
    let mark = |k: &awards::Kept| awards::emblem(x, &k.id, k.least);
    if list == "Earned" {
        b.put("head", json!({"title":"Earned tiers"}));
        let mut v = d.have.iter().collect::<Vec<_>>();
        v.sort_by_key(|k| std::cmp::Reverse((k.day, k.least)));
        if v.is_empty() {
            b.put(
                "text",
                json!({"lines":["Nothing earned yet. The first finished book is a good start."]}),
            );
        }
        b.put("rows", json!({"rows":v.iter().map(|k| json!({"emblem":mark(k),"icon":"medal","tone":"yellow","plain":true,"title":k.name(),"sub":between_year(k.day),
            "value":if d.points {plural(k.points as usize,"point")} else {String::new()},"button":view_day("",k.day)})).collect::<Vec<_>>()}));
        tally(&mut b);
        return b.0;
    }
    if list == "Hidden" {
        let n = d.now.iter().filter(|a| secret(a.0)).count();
        b.put("top", json!({"icon":"hidden","value":if n==0 {"Nothing hidden".into()} else {plural(n,"hidden achievement")},"sub":if n==0 {"You have found every hidden achievement"} else {"It shows itself when you earn it"}}));
        tally(&mut b);
        return b.0;
    }
    // The nearest first.
    let mut open = d
        .now
        .iter()
        .filter(|a| !secret(a.0))
        .filter_map(|(a, n)| Some((*a, *n, next(a)?)))
        .collect::<Vec<_>>();
    open.sort_by(|a, b| (b.1 as f64 / b.2 as f64).total_cmp(&(a.1 as f64 / a.2 as f64)));
    let want = x.text("award", "");
    let focus = d
        .now
        .iter()
        .find(|a| a.0.id == want && !secret(a.0))
        .map(|(a, n)| (*a, *n, next(a)))
        .or_else(|| open.first().map(|o| (o.0, o.1, Some(o.2))));
    let Some((a, now, least)) = focus else {
        b.put("top", json!({"icon":"trophy","tone":"yellow","value":"Every tier earned","sub":"There is nothing left to reach. Read on for its own sake"}));
        tally(&mut b);
        return b.0;
    };
    let best = mine(a.id);
    let now = now.max(best.map_or(0, |k| k.least));
    let mut top = json!({"icon":award_icon(a.id),"emblem":best.and_then(mark),"tone":"yellow","value":a.name});
    match least {
        Some(n) => {
            top["right"] = json!(format!("{} of {}", compact(now), compact(n)));
            top["sub"] = json!(format!(
                "{} · {} more to go",
                asks(x, a.id, n),
                compact(n - now)
            ))
        }
        None => {
            top["right"] = json!("Complete");
            top["sub"] = json!(format!("{} · every tier earned", a.about))
        }
    }
    b.put("top", top);
    b.put(
        "meter",
        json!({"n":least.map_or(1.,|n| now as f64/n as f64),"tone":"yellow"}),
    );
    let mut seen = Set::new();
    let mut recent = d.have.iter().filter(|k| k.id != a.id).collect::<Vec<_>>();
    recent.sort_by_key(|k| std::cmp::Reverse((k.day, k.least)));
    recent.retain(|k| {
        seen.insert(k.id.as_str())
            && mine(&k.id).is_some_and(|m| m.least == k.least)
            && mark(k).is_some()
    });
    if recent.is_empty() {
        b.put("text", json!({"lines":["Tiers you earn are shown here."]}));
    } else {
        b.put("badges", json!({"items":recent.iter().take(5).map(|k| {
            let name = d.now.iter().find(|a| a.0.id == k.id).map_or(k.name(), |a| a.0.name);
            json!({"emblem":mark(k),"label":name,"sub":"Earned","tone":"green","say":format!("{} · {}",k.name(),between_year(k.day)),"patch":{"award":k.id}})
        }).collect::<Vec<_>>()}));
    }
    tally(&mut b);
    let mut facts = vec![];
    if let Some(k) = best {
        let mut v = fact("Highest tier", awards::amount(x, a.id, k.least));
        v["tone"] = json!("green");
        facts.push(v);
        facts.push(fact("Earned", between_year(k.day)))
    }
    facts.push(fact("So far", awards::amount(x, a.id, now)));
    if d.points
        && let Some(i) = least.and_then(|n| awards::tiers(a, x.l).iter().position(|t| *t == n))
    {
        let mut v = fact(
            "Next reward",
            plural(awards::POINTS[i.min(4)] as usize, "point"),
        );
        v["tone"] = json!("yellow");
        facts.push(v)
    }
    b.side(
        (award_icon(a.id), a.name),
        least.map_or("Complete".into(), |n| format!("Next tier · {}", compact(n))),
        least.map_or("No tier is left".into(), |n| {
            format!("{} to go", awards::amount(x, a.id, n - now))
        }),
        facts,
        evidence(a.id),
        manage,
    );
    let tones = ["accent", "blue", "yellow"];
    let rows = open.iter().filter(|o| o.0.id != a.id).enumerate().map(|(i, (a, n, least))| json!({"emblem":mine(a.id).and_then(mark),"icon":award_icon(a.id),"tone":tones[i%3],"plain":true,
        "title":a.name,"sub":asks(x,a.id,*least),"value":format!("{} / {}",compact(*n),compact(*least)),"bar":*n as f64/ *least as f64,"button":button("",json!({"award":a.id}),false)})).collect::<Vec<_>>();
    b.shelf(
        "Working toward",
        if list == "Upcoming" {
            below("See all", json!({}))
        } else {
            button("See all", pick("Upcoming"), false)
        },
        rows,
        if list == "Upcoming" { 8 } else { 3 },
    );
    b.0
}

/// The month or year in one look, for the reader alone.
pub(super) fn recap(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    r: &recap::Report,
    p: recap::Period,
    data: &Data,
    marks: usize,
) -> Value {
    let mut b = Board::new("Reading recap");
    period(x, f, p, &mut b);
    let day = p.until;
    let other = if p.year {
        button(
            "Switch to monthly recap",
            json!({"recap_by":"Month","recap_all":null,"page":0}),
            false,
        )
    } else {
        button(
            "Switch to yearly recap",
            json!({"recap_by":"Year","recap_all":null,"page":0}),
            false,
        )
    };
    let reports = vec![
        tool(
            "chart",
            "Pace and difficulty",
            button(
                "",
                json!({"tab":"Pace","end":day,"days":p.until-p.from+1,"page":0}),
                false,
            ),
        ),
        tool("books", "Authors and genres", below("", json!({}))),
        tool(
            "target",
            "Milestones",
            button(
                "",
                json!({"tab":"Timeline","shown":day,"line_zoom":if p.year {"Month"} else {"Day"},"line_kind":if marks>0 && f.goals.iter().any(|g| (p.from..=p.until).contains(&g.day)) {"Goals"} else {"Everything"},"page":0}),
                false,
            ),
        ),
    ];
    if !r.read.any() && r.totals.iter().all(|t| t.1 == 0) {
        b.put(
            "top",
            json!({"value":"Nothing recorded","sub":format!("In {}",p.name())}),
        );
        b.put("note", json!({"text":"Choose another period above. A recap needs recorded reading, words or books."}));
        b.links("In this report", reports);
        return b.0;
    }
    let find = |m: Measure| r.totals.iter().find(|t| t.0 == m);
    let ms = find(Measure::Time).map_or(r.read.ms, |t| t.1);
    let shown_ms = if ms == 0 && r.read.heard_ms > 0 {
        r.read.heard_ms
    } else {
        ms
    };
    let mut top = json!({"value":if r.days>0 {hm(shown_ms)} else {"No reading".into()},"sub":format!("{}{} · {}",p.name(),if p.running() {" so far"} else {""},plural(r.days,"active day"))});
    if let Some(old) = find(Measure::Time).and_then(|t| t.2) {
        let (t, tone) = more_or_less(ms - old, hm);
        top["right"] = json!(t);
        top["tone"] = json!(tone)
    }
    b.put("top", top);
    let mut lines = vec![];
    if !r.finished.is_empty() {
        lines.push(plural(r.finished.len(), "book") + " finished")
    } else if !r.books.is_empty() {
        lines.push(plural(r.books.len(), "book") + " read")
    }
    for m in [
        Measure::Volume,
        Measure::Known,
        Measure::Listening,
        Measure::Goals,
    ] {
        if let Some(t) = find(m).filter(|t| t.1 > 0) {
            lines.push(match m {
                Measure::Listening => format!("{} of listening", hm(t.1)),
                _ => f.text(m, t.1),
            })
        }
    }
    lines.truncate(4);
    // What was finished stands first.
    let done = r
        .finished
        .iter()
        .map(|i| s.books[*i].info.id.as_str())
        .collect::<Set<_>>();
    let (mut ids, rest): (Vec<_>, Vec<_>) = r
        .books
        .iter()
        .map(|b| b.0.as_str())
        .partition(|id| done.contains(id));
    ids.extend(rest);
    b.put("album", json!({"covers":ids.iter().take(6).collect::<Vec<_>>(),"lines":lines,"button":if r.books.is_empty() {Value::Null} else {below("All books",json!({"recap_all":true}))}}));
    let shades = calendar::shades(f, Measure::Time);
    let cell = |d: i32| json!({"n":if d<=p.until {f.value(Measure::Time,d).map_or(0,|n| calendar::level(shades,n))} else {0},"on":false,"patch":if d<=p.until {open_day(d)} else {Value::Null},"say":if d<=p.until {calendar::sentence(f,Measure::Time,d)} else {String::new()}});
    let ws = board::week_start(x);
    if p.year {
        let start = p.from - board::week_offset(p.from, ws) as i32;
        let cols = (0..(p.to - start) / 7 + 1)
            .map(|w| {
                (0..7)
                    .map(|i| match start + w * 7 + i {
                        d if d < p.from || d > p.to => Value::Null,
                        d => cell(d),
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let months = (p.from..=p.to)
            .filter(|d| ymd(*d).2 == 1)
            .map(|d| json!([(d - start) / 7, MONTH_NAMES[ymd(d).1 - 1]]))
            .collect::<Vec<_>>();
        b.put("heat", json!({"cols":cols,"months":months,"week_start":ws}));
    } else if r.days > 0 {
        b.put("strip", json!({"items":(p.from..=p.to).map(cell).collect::<Vec<_>>(),"from":dm(p.from),"to":dm(p.to)}));
    }
    let on = |k: &str| if x.v[k] == true { "Shown" } else { "Hidden" };
    let name = !x.text("card_name", "").trim().is_empty();
    b.side(
        ("hidden", "Private recap"),
        "For your eyes only",
        "Choose what goes in your picture",
        vec![
            fact("Book covers", on("card_covers")),
            fact("Book titles", on("card_titles")),
            fact(
                "Words and name",
                if x.v["card_words"] == true || name {
                    "Shown"
                } else {
                    "Hidden"
                },
            ),
        ],
        button("Create picture", json!({"card":true}), false),
        other,
    );
    let mut high = vec![];
    if let Some((id, ms)) = r.books.first() {
        high.push(json!({"cover":id,"plain":true,"title":"Most time reading","sub":super::title(x,s,id).unwrap_or_default(),"value":hm(*ms),"tone":"lavender","button":s.find(id).map(|_| open(id))}))
    }
    let row = |icon: &str, title: &str, sub: String, value: String, b: Value| json!({"icon":icon,"plain":true,"title":title,"sub":sub,"value":value,"tone":"lavender","button":b});
    if let Some((d, ms)) = f
        .days
        .range(p.from..=p.until)
        .map(|(d, r)| (*d, f.time(*r)))
        .max_by_key(|v| (v.1, std::cmp::Reverse(v.0)))
        .filter(|v| v.1 > 0)
    {
        high.push(row(
            "trophy",
            "Best day",
            day_month(d, x.today),
            hm(ms),
            view_day("", d),
        ))
    }
    let mut weeks = Map::<i32, usize>::new();
    for (d, v) in f.known.range(p.from..=p.until) {
        *weeks.entry(time::period("Week", *d).0).or_default() += v.len()
    }
    if let Some((d, n)) = weeks
        .into_iter()
        .max_by_key(|v| (v.1, std::cmp::Reverse(v.0)))
    {
        high.push(row("cards", "Most new words", format!("Week of {}", day_month(d, x.today)), plural(n, "word"), button("", json!({"tab":"Vocabulary","list":"First gains","end":(d+6).min(p.until),"days":7,"page":0}), false)))
    }
    if let Some((i, d)) = r.hardest {
        let info = &s.books[i].info;
        high.push(json!({"cover":info.id,"plain":true,"title":"Hardest finished book","sub":info.title,"value":format!("{d:.0} per 1,000"),"tone":"lavender","button":open(&info.id)}))
    }
    if let Some(v) = data
        .sessions
        .iter()
        .filter(|s| (p.from..=p.until).contains(&s.day))
        .max_by_key(|s| s.ms)
        .filter(|s| s.ms > 0)
    {
        high.push(row(
            "hourglass",
            "Longest session",
            format!("{} · {}", v.title, dm(v.day)),
            hm(v.ms),
            button("", json!({"tab":"Pace","open":v.id,"page":0}), false),
        ))
    }
    if let Some((w, n)) = r.met.first() {
        high.push(row(
            "words",
            "New word met most",
            w.clone(),
            plural(*n as usize, "time"),
            json!({"label":"","word":w}),
        ))
    }
    if let Some((w, n)) = r.looked.first() {
        high.push(row(
            "search",
            "Looked up most",
            w.clone(),
            plural(*n as usize, "time"),
            json!({"label":"","word":w}),
        ))
    }
    b.shelf("Highlights", below("See all", json!({})), high, 3);
    b.links("In this report", reports);
    b.0
}
fn period(x: &Ctx, f: &Facts, p: recap::Period, b: &mut Board) {
    let set = |d: i32| json!({"shown":d,"recap_all":null,"page":0});
    let kind = if p.year { "Year" } else { "Month" };
    let mut menu = vec![];
    let mut a = time::period(kind, x.today).0;
    while a + 366 > f.first() && menu.len() < 13 {
        let (from, to) = time::period(kind, a);
        if to < f.first() {
            break;
        }
        let name = if p.year {
            year(from).to_string()
        } else {
            month_name(from)
        };
        menu.push(button(
            if to >= x.today {
                format!("{name} so far")
            } else {
                name
            },
            set(to.min(x.today)),
            from == p.from,
        ));
        a = from - 1
    }
    b.set("period", json!({"label":p.name(),"prev":if p.from>f.first() {button("",set(p.from-1),false)} else {Value::Null},
        "next":if p.to<x.today {button("",set(time::period(kind,p.to+1).1.min(x.today)),false)} else {Value::Null},"menu":menu}));
}
/// The picture beside what may be seen on it.
pub(super) fn picture(x: &Ctx, f: &Facts, p: recap::Period, empty: bool, themes: &[&str]) -> Value {
    let mut b = Board::new("Create picture");
    period(x, f, p, &mut b);
    b.set(
        "back",
        button("Back", json!({"card":null,"card_named":null}), false),
    )
    .set("own", json!(true));
    let on = |k: &str| x.v[k] == true;
    let name = x.text("card_name", "").trim().to_owned();
    let named = on("card_named") || !name.is_empty();
    let shown = [
        ("card_covers", "covers"),
        ("card_titles", "titles"),
        ("card_words", "words"),
    ]
    .into_iter()
    .filter(|k| on(k.0) && !(empty && k.0 == "card_words"))
    .map(|k| k.1)
    .chain((!name.is_empty()).then_some("your name"))
    .collect::<Vec<_>>();
    b.put("picture", json!({"caption":format!("1080 × 1350  ·  {}",if shown.is_empty() {"Private details hidden".into()} else {format!("Shows {}",shown.join(", "))})}));
    let switch = |k: &str, l: &str| json!({"t":"switch","label":l,"button":button("",json!({(k):!on(k)}),on(k))});
    let mut form = vec![
        json!({"t":"head","small":true,"title":"Include in the picture"}),
        switch("card_covers", "Book covers"),
        switch("card_titles", "Book titles"),
        switch("card_words", "Words"),
        json!({"t":"switch","label":"Your name","button":button("",if named {json!({"card_named":null,"card_name":""})} else {json!({"card_named":true})},named)}),
    ];
    if named {
        form.push(json!({"t":"fields","fields":[{"key":"card_name","label":"Name on the picture","value":x.text("card_name","")}]}))
    }
    if on("card_words") && empty {
        form.push(json!({"t":"text","lines":["No words were recorded in this period, so the picture shows none."]}))
    }
    let now = x.text("card_theme", themes[0]);
    form.push(json!({"t":"pick","label":"Colours","value":now,"menu":themes.iter().map(|t| button(t,json!({"card_theme":t}),*t==now)).collect::<Vec<_>>()}));
    form.push(json!({"t":"text","lines":["Nothing leaves this device until you export."]}));
    let file = format!("夜读 {}.png", p.name());
    form.push(json!({"t":"stack","buttons":[{"label":"Save picture","action":"picture_save","name":file,"primary":true},{"label":"Copy picture","action":"picture_copy"}]}));
    b.set("form", json!(form));
    b.0
}

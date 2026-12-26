//! The forecast and the study plan as pages. They draw the runs worked out for
//! the figures below them and add no estimate of their own.
use super::super::{
    anki,
    board::*,
    goal,
    reading::boards::{below, line_of, tool, whole},
    ui::*,
};
use super::view::*;
use super::*;
use crate::history::targets::Open;
use hanstat_stats::stats::format_int_commas as count;

/// The page when there is nothing to estimate from.
pub(super) fn none(x: &Ctx, title: &str, value: &str, why: String, button: Value) -> Value {
    let mut b = Board::new(title);
    b.put("top", json!({"value":value,"sub":why}));
    b.put("note", json!({"text":"Goals use your recent pace until there is enough history to forecast from.","button":button}));
    b.links(
        "Meanwhile",
        vec![
            link("target", "Your goals", "Goals"),
            link("chart", "Word growth", "Vocabulary"),
            link("import", "Review data", "Import"),
        ],
    );
    let _ = x;
    b.0
}
fn mean(v: &[f64], days: usize) -> f64 {
    v[1..=days].iter().sum::<f64>() / days as f64
}
fn a_day(n: f64) -> String {
    format!("{} cards/day", rate(n))
}
fn far(day: i32, today: i32) -> String {
    between(day, day, today)
}
fn supply(x: &Ctx, p: &Page, run: &Run, saved: usize) -> Vec<Value> {
    let s = &p.g.s;
    let row = |icon: &str,
               title: &str,
               sub: String,
               value: String,
               tone: &str,
               bar: Option<f64>| {
        let mut r = json!({"icon":icon,"plain":true,"title":title,"sub":sub,"value":value,"tone":tone,"button":below("",json!({}))});
        if let Some(n) = bar {
            r["bar"] = json!(n.clamp(0., 1.))
        }
        r
    };
    let ready = plural(s.queue.len(), "ready card");
    let left = run
        .empty
        .map(|d| (d - s.day).max(0))
        .filter(|d| *d <= p.ahead);
    let mut out = vec![row(
        "hourglass",
        "Queue remaining",
        format!("{ready} at {} per day", rate(s.pace.0)),
        match left {
            _ if s.queue.is_empty() => "Empty".into(),
            Some(d) => plural(d as usize, "day"),
            None => format!("Past {}", dm(s.day + p.ahead)),
        },
        if left.is_some_and(|d| d < 14) {
            "yellow"
        } else {
            "blue"
        },
        Some(left.map_or(1., |d| f64::from(d) / f64::from(p.ahead))),
    )];
    if let Some(v) = &run.minutes {
        let (soon, (day, top)) = (weekly(v, 7), peak(v, p.ahead));
        out.push(row(
            "cards",
            "Daily review time",
            if top.round() > soon.round() {
                format!(
                    "Busiest week ends {} · {} min",
                    dm(s.day + day as i32),
                    whole(top)
                )
            } else {
                format!("Last 4 weeks · {} min", whole(s.reviews.1))
            },
            format!("{} min", whole(soon)),
            "accent",
            Some(soon / top.max(1.)),
        ))
    }
    if !s.held.is_empty() {
        out.push(row(
            "pause",
            "Suspended new cards",
            "Excluded from current pace".into(),
            plural(s.held.len(), "card"),
            "lavender",
            None,
        ))
    }
    if saved > 0 {
        out.push(row(
            "bookmark",
            "Saved without a card",
            "Not counted here".into(),
            plural(saved, "word"),
            "lavender",
            None,
        ))
    }
    let _ = x;
    out
}
/// `far` runs past the page, for the day a goal is reached.
pub(super) struct Ahead<'a> {
    pub run: &'a Run,
    /// The same with suspended cards released.
    pub released: Option<&'a Run>,
    pub far: &'a Run,
    pub goal: Option<&'a Open>,
    pub range: Option<(f64, f64)>,
    pub saved: usize,
    pub usual: bool,
    pub offer: Value,
}
pub(super) fn forecast(x: &Ctx, p: &Page, d: Ahead) -> Value {
    let s = &p.g.s;
    let mut b = Board::new("Vocabulary forecast");
    let menu = MEASURES.map(|m| button(m.0, json!({"measure":m.0,"page":0}), m.0 == p.name));
    b.set("period", json!({"label":p.name,"menu":menu}));
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            !d.usual || !x.text("deck", "").is_empty(),
        ),
    );
    b.0["filters"]["groups"] = json!([p.study.deck_choice(x.v)]);
    let end = s.day + p.ahead;
    let at = |r: &Run, day: i32| {
        r.stock[((day - s.day).max(0) as usize).min(r.stock.len() - 1)].round() as i64
    };
    let last = at(d.run, end);
    let flat = flat(d.run, p.ahead);
    let words = |n: i64| plural(n.max(0) as usize, "word");
    let plan = to("Try a study plan", "What if");
    let how = below("How the forecast works", json!({}));
    let mut facts = vec![];
    if let Some(g) = d.goal {
        let target = g.definition.target;
        let due = g.definition.deadline.filter(|t| *t > s.day);
        let day = reach(d.far, target as f64).map(|n| s.day + n as i32);
        let sub = match (day, due) {
            _ if s.stock >= target => "Reached at the last scan".to_owned(),
            (Some(t), Some(by)) if t <= by => format!("On course for {}", far(t, x.today)),
            (Some(t), Some(by)) => format!(
                "Expected {}, {} late",
                far(t, x.today),
                plural((t - by) as usize, "day")
            ),
            (Some(t), None) => format!("Expected {}", far(t, x.today)),
            _ => "Needs more new cards at this pace".into(),
        };
        b.put(
            "top",
            json!({"value":format!("Goal · {}",words(target)),"sub":sub}),
        );
        let when = due.unwrap_or(end);
        let there = at(d.far, when);
        let gap = target - there;
        let mut short = fact(
            "Remaining gap",
            if gap > 0 { words(gap) } else { "None".into() },
        );
        short["tone"] = json!(if gap > 0 { "yellow" } else { "green" });
        facts.extend([
            fact("Target", count(target.max(0) as u64)),
            short,
            fact("New cards per day", rate(s.pace.0)),
        ]);
        b.put("foot", json!({"narrow":true,"title":"","sub":if gap>0 {format!("{} short",words(gap))} else {sub},"button":plan}));
        b.side(
            ("chart", "At current pace"),
            words(there),
            if flat.is_some() && due.is_none() {
                "Expected plateau with available cards".into()
            } else {
                format!("Expected by {}", far(when, x.today))
            },
            facts,
            plan,
            how,
        );
    } else {
        let up = last - at(d.run, s.day);
        let likely = d
            .range
            .map(|(a, z)| {
                format!(
                    " · likely {} to {}",
                    signed(up as f64 * a),
                    signed(up as f64 * z)
                )
            })
            .unwrap_or_default();
        b.put("top", json!({"value":format!("{} by {}",signed(up as f64),dm(end)),"sub":format!("{} at your current pace{likely}",p.name)}));
        facts.extend([
            fact("At the last scan", count(s.stock.max(0) as u64)),
            fact("Change", signed(up as f64)),
            fact("New cards per day", rate(s.pace.0)),
        ]);
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":words(last),"button":plan}),
        );
        b.side(
            ("chart", "At current pace"),
            words(last),
            if flat.is_some() {
                "Expected plateau with available cards".into()
            } else {
                format!("Expected by {}", far(end, x.today))
            },
            facts,
            plan,
            how,
        );
    }
    // Recorded, then one line per run.
    let from = (s.day - p.ahead / 2)
        .max(p.g.past.keys().next().copied().unwrap_or(s.day))
        .min(s.day);
    let days = ui::days(from, end);
    let seen = |t: i32| {
        p.g.past
            .range(..=t)
            .next_back()
            .map(|n| *n.1 as f64)
            .filter(|_| t <= s.day)
    };
    let run = |r: &Run, t: i32| (t >= s.day).then(|| r.stock[(t - s.day) as usize]);
    let all = days
        .iter()
        .flat_map(|t| {
            [
                seen(*t),
                run(d.run, *t),
                d.released.and_then(|r| run(r, *t)),
            ]
        })
        .flatten()
        .fold((f64::MAX, 0f64), |a, n| (a.0.min(n), a.1.max(n)));
    let pad = ((all.1 - all.0) * 0.08).max(1.);
    let (ticks, lo, hi) = scale((all.0 - pad).max(0.), all.1 + pad, 2);
    let along = |t: i32| f64::from(t - from) / f64::from((end - from).max(1));
    let draw = |f: &dyn Fn(i32) -> Option<f64>| {
        let mut v = days
            .iter()
            .map(|t| (along(*t), f(*t).map(|n| (n - lo) / (hi - lo))))
            .collect::<Vec<_>>();
        // Both lines meet on the day of the scan, whichever days are drawn.
        if let Some(n) = f(s.day) {
            v.push((along(s.day), Some((n - lo) / (hi - lo))));
            v.sort_by(|a, b| a.0.total_cmp(&b.0))
        }
        v
    };
    let mut series = vec![
        line_of("Actual", "accent", &draw(&seen), json!({})),
        line_of(
            "Forecast",
            "blue",
            &draw(&|t| run(d.run, t)),
            json!({"dash":true}),
        ),
    ];
    if let Some(r) = d.released {
        series.push(line_of(
            "With suspended",
            "yellow",
            &draw(&|t| run(r, t)),
            json!({"dash":true}),
        ))
    }
    b.put("lines", json!({"ticks":ticks,"legend":true,"xs":dates_along(from,end,x.today),"series":series,"stops":days.iter().map(|t| {
        let n = seen(*t).or_else(|| run(d.run, *t));
        json!({"x":along(*t),"y":n.map(|n| (n-lo)/(hi-lo)),"say":match n {
            Some(n) if *t <= s.day => format!("{} · {} recorded",dm(*t),whole(n)),
            Some(n) => format!("{} · about {}{}",far(*t,x.today),whole(n),d.released.and_then(|r| run(r,*t)).map_or(String::new(),|m| format!(" · {} with suspended cards",whole(m)))),
            None => format!("{} · not recorded",dm(*t)) }})
    }).collect::<Vec<_>>()}));
    if x.today - s.day > 1 {
        b.put("note", json!({"tone":"yellow","text":format!("Counted from the scan of {}.",dm(s.day)),"button":to("Scan again","Import")}));
    }
    b.shelf(
        "Workload and supply",
        below("See all", json!({})),
        supply(x, p, d.run, d.saved),
        3,
    );
    let mut links = vec![
        tool("cards", "Eligible cards", below("", json!({}))),
        tool("list", "Deck limits", below("", json!({"details":true}))),
        tool("info", "Check past forecasts", below("", json!({}))),
    ];
    if d.goal.is_none() {
        links.insert(0, tool("target", "Set as goal", d.offer))
    }
    b.links("Model details", links);
    b.0
}
/// One set of values to try, beside your habits.
pub(super) struct Trial<'a> {
    pub wish: &'a Scenario,
    pub intro: f64,
    pub added: f64,
    pub now: &'a Run,
    pub then: &'a Run,
    pub changed: bool,
    pub goal: Option<&'a Open>,
    pub target: Option<i64>,
    pub saved: usize,
    pub follows: bool,
    pub wrong: Option<String>,
    pub reset: Value,
}
pub(super) fn trial(x: &Ctx, p: &Page, d: Trial) -> Value {
    let s = &p.g.s;
    let mut b = Board::new("Try a study plan");
    let deck = x.text("deck", "");
    let mut menu = vec![button(
        "All decks",
        json!({"deck":"","page":0}),
        deck.is_empty(),
    )];
    menu.extend(
        p.study
            .decks
            .iter()
            .map(|d| button(d, json!({"deck":d,"page":0}), d == deck)),
    );
    b.set("period", json!({"label":if deck.is_empty() {"All decks"} else {deck.rsplit("::").next().unwrap_or(deck)},"menu":menu}));
    b.set("tall", json!(true));
    b.put("head", json!({"title":"Compare daily workload"}));
    let days = p.ahead as usize;
    let minutes = |r: &Run| r.minutes.as_deref().map(|v| mean(v, days));
    let (a, z) = (minutes(d.now), minutes(d.then));
    let said = |n: Option<f64>| n.map_or("Not timed".into(), |n| format!("{} min", whole(n)));
    let mut proposed = fact("Proposed", said(z));
    if let (Some(a), Some(z)) = (a, z) {
        let over = d.wish.minutes.is_some_and(|m| z.round() > m.round());
        proposed["tone"] = json!(if over {
            "red"
        } else if z.round() < a.round() {
            "green"
        } else {
            ""
        });
    }
    b.put("pair", json!({"items":[fact("Current", said(a)),proposed,fact("Daily cap", d.wish.minutes.map_or("None".into(), |m| format!("{} min", rate(m))))]}));
    if let Some(e) = d.wrong {
        b.put("note", json!({"tone":"red","text":e}));
    }
    let top = |n: f64| ((n * 2. / 10.).ceil() * 10.).max(40.);
    let cards = |n: f64| format!("{} card{}", rate(n), if rate(n) == "1" { "" } else { "s" });
    let intro = d.wish.intro.unwrap_or(s.pace.0);
    b.put("slider", json!({"label":"New cards per day","value":cards(intro),"key":"if_intro","at":intro,"min":0,"max":top(intro.max(s.pace.0)/1.5)}));
    b.put("slider", json!({"label":"Cards made per day","value":cards(d.added),"key":"if_added","at":d.added,"min":0,"max":top(d.added.max(s.added)/1.5)}));
    let cap = d.wish.minutes;
    let most = cap.unwrap_or(0.).max(120.);
    // The end of the track means no limit.
    b.put("slider", json!({"label":"Review budget","value":cap.map_or("No limit".into(),|m| format!("{} min",rate(m))),"key":"if_minutes","at":cap.unwrap_or(most),"min":0,"max":most,"last":""}));
    b.put("switch", json!({"label":"Include suspended cards","button":button("Include suspended cards",json!({"held":!d.wish.held}),d.wish.held)}));
    let period = match p.ahead {
        90 => "3 months".into(),
        180 => "6 months".into(),
        365 => "year".into(),
        n => plural(n as usize, "day"),
    };
    b.put("text", json!({"lines":[format!("Average over the next {period}. This preview leaves Anki unchanged.")]}));
    let words = |n: i64| plural(n.max(0) as usize, "word");
    let last = d.then.stock[days].round() as i64;
    let (value, sub) = match d.target {
        Some(t) => (
            match reach(d.then, t as f64) {
                Some(0) => "Reached already".to_owned(),
                Some(n) => far(s.day + n as i32, x.today),
                None => "Not within 5 years".into(),
            },
            format!("Estimated date for {}", words(t)),
        ),
        None => (
            words(last),
            format!("Expected by {}", far(s.day + p.ahead, x.today)),
        ),
    };
    if let (Some(a), Some(z)) = (a, z) {
        let n = z.round() - a.round();
        let less = match n {
            0. => "The same time reviewing".to_owned(),
            n => format!(
                "{} min {} reviewing each day",
                whole(n.abs()),
                if n < 0. { "less" } else { "more" }
            ),
        };
        b.put(
            "result",
            json!({"narrow":true,"title":format!("{sub} · {value}"),"text":less}),
        );
    }
    b.put("ends", json!({"cancel":to("Cancel","Forecast"),"go":send("Save scenario",json!({"do":"scenario"}))}));
    let falls = d.then.empty.is_some_and(|e| e < s.day + p.ahead) && d.added < d.intro;
    let mut supply = fact("Card supply", if falls { "Falls short" } else { "Lasts" });
    supply["tone"] = json!(if falls { "yellow" } else { "green" });
    let mut facts = vec![
        supply,
        fact("New supply", a_day(d.added)),
        fact("Introductions", a_day(d.intro)),
    ];
    if d.intro + 0.05 < intro {
        // The budget or a limit holds them back.
        facts[2]["tone"] = json!("yellow")
    }
    let by = d
        .target
        .and_then(|t| reach(d.then, t as f64))
        .map_or(s.day + p.ahead, |n| s.day + n.max(1) as i32);
    let offer = goal::offer(
        "Use as new goal",
        json!({"metric":p.metric,"scope":"language","books":[],"label":"","rule":"","by":date(by)}),
        d.target.unwrap_or(last).max(1),
        "What if",
    );
    b.side(
        (
            "target",
            if d.changed {
                "Proposed plan"
            } else {
                "Your current habits"
            },
        ),
        value,
        sub,
        facts,
        offer,
        if d.changed {
            d.reset
        } else {
            to("See the forecast", "Forecast")
        },
    );
    let mut links = vec![
        tool(
            "star",
            &if d.saved == 0 {
                "Saved scenarios".into()
            } else {
                format!("Saved scenarios · {}", d.saved)
            },
            below("", json!({})),
        ),
        if d.follows {
            tool("books", "Coverage of the chosen book", below("", json!({})))
        } else {
            tool(
                "books",
                "Prioritize a book",
                button("", json!({"choose":"book","page":0}), false),
            )
        },
        tool("target", "Set a target or date", below("", json!({}))),
    ];
    if let Some(g) = d.goal {
        links.push(tool(
            "pencil",
            "Change existing goal",
            below("", json!({"change":g.id})),
        ))
    }
    b.links("More options", links);
    let _ = anki::clock;
    b.0
}

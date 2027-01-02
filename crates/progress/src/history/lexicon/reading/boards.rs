//! The reading reports as pages: one answer, the figure behind it, the chosen
//! session, word or band beside it, and where to go next. Every value comes from
//! the same sums as the figures below the page.
use super::super::board::*;
use super::*;
use hanstat_reading_core::lang::CountUnit;

/// `chars/min`
pub(in super::super) fn per_minute(u: CountUnit) -> &'static str {
    match u {
        CountUnit::Han | CountUnit::KanaKanji => "chars/min",
        CountUnit::Syllables => "syllables/min",
        CountUnit::Words => "words/min",
    }
}
pub(in super::super) fn whole(n: f64) -> String {
    count(n.round().max(0.) as u64)
}
/// `+12 / min`, with the sign people use.
pub(in super::super) fn change(n: f64, digits: usize, unit: &str) -> String {
    let s = format!("{:.digits$}", n.abs());
    let zero = s.chars().all(|c| matches!(c, '0' | '.'));
    let sign = match n {
        _ if zero => "±",
        n if n < 0. => "−",
        _ => "+",
    };
    if digits == 0 {
        return format!("{sign}{}{unit}", whole(n.abs()));
    }
    format!("{sign}{s}{unit}")
}
/// Green when it moved the way a reader wants.
pub(in super::super) fn mood(n: f64, up: bool) -> &'static str {
    match n {
        0. => "muted",
        n if (n > 0.) == up => "green",
        _ => "red",
    }
}
pub(in super::super) fn period_name(days: i32) -> String {
    match days {
        28 => "Last 4 weeks".into(),
        183 => "Last 6 months".into(),
        365 => "Last year".into(),
        36600 => "All time".into(),
        1 => "One day".into(),
        n => format!("Last {n} days"),
    }
}
/// The period of a dated report: `days` up to `end`.
pub(in super::super) fn period(x: &Ctx, first: i32, choices: &[i32], b: &mut Board) {
    let days = x.days();
    let (from, to) = x.span();
    // Weeks begin on Monday, whatever day the period ends on.
    let week = x.v["days"].is_null() && x.text("tab", "Vocabulary") == "Vocabulary";
    let step = if week { 7 } else { days };
    let set = |end: i32| button("", json!({"end":end,"at":null,"page":0}), false);
    let mut menu = choices
        .iter()
        .map(|&d| {
            button(
                period_name(d),
                json!({"days":d,"at":null,"page":0}),
                d == days && !week,
            )
        })
        .collect::<Vec<_>>();
    if x.text("tab", "Vocabulary") == "Vocabulary" {
        menu.insert(
            0,
            button(
                "This week",
                json!({"days":null,"end":x.today,"at":null,"page":0}),
                week && to == x.today,
            ),
        )
    }
    if to < x.today {
        menu.push(button(
            "Up to today",
            json!({"end":x.today,"at":null,"page":0}),
            false,
        ))
    }
    b.set("period", json!({"label":if to==x.today&&week {"This week".into()} else if to==x.today {period_name(days)} else {between(from.max(0),to,x.today)},
        "prev":if from > first && days < 36600 {set(x.end-days)} else {Value::Null},
        "next":if to < x.today {set((x.end+step).min(x.today))} else {Value::Null},"menu":menu}));
}
/// Opens the exact figures and settings below the page.
pub(in super::super) fn below(label: &str, mut patch: Value) -> Value {
    patch["more"] = json!(true);
    patch["page"] = json!(0);
    button(label, patch, false)
}
/// Like [`below`], and scrolls straight to the named section anchor below the page.
pub(in super::super) fn below_at(label: &str, anchor: &str, patch: Value) -> Value {
    let mut b = below(label, patch);
    b["anchor"] = json!(anchor);
    b
}
pub(in super::super) fn tool(icon: &str, label: &str, b: Value) -> Value {
    json!({"icon":icon,"title":label,"button":b})
}
fn filters(x: &Ctx, b: &mut Board) {
    let on = ["who", "genre", "book"]
        .iter()
        .any(|k| !x.text(k, "").is_empty())
        || x.text("mode", MODES[0]) != MODES[0];
    b.set("filters", button("Filters", json!({"more":true}), on));
}
/// A line in pieces: a day without a value is a gap, not a zero.
pub(in super::super) fn pieces(v: &[(f64, Option<f64>)]) -> Vec<Value> {
    let mut out: Vec<Vec<Value>> = vec![vec![]];
    for (x, y) in v {
        match y {
            Some(y) => out.last_mut().unwrap().push(json!([x, y.clamp(0., 1.)])),
            None if !out.last().unwrap().is_empty() => out.push(vec![]),
            None => {}
        }
    }
    out.retain(|p| !p.is_empty());
    out.into_iter().map(Value::Array).collect()
}
/// The last piece is the line, the ones before it are its earlier parts.
pub(in super::super) fn line_of(
    label: &str,
    tone: &str,
    v: &[(f64, Option<f64>)],
    more: Value,
) -> Value {
    let mut p = pieces(v);
    let last = p.pop().unwrap_or_else(|| json!([]));
    let mut out = json!({"label":label,"tone":tone,"points":last,"parts":p,"dot":"last"});
    for (k, x) in more.as_object().into_iter().flatten() {
        out[k] = x.clone()
    }
    out
}
fn share(day: i32, from: i32, to: i32) -> f64 {
    f64::from(day - from) / f64::from((to - from).max(1))
}
/// The lowest and highest value drawn.
fn reach(v: impl Iterator<Item = Option<f64>>) -> Option<(f64, f64)> {
    v.flatten().fold(None, |o, n| {
        Some(o.map_or((n, n), |(a, b): (f64, f64)| (a.min(n), b.max(n))))
    })
}
fn minutes_or(ms: i64) -> String {
    if ms >= 60_000 { minutes(ms) } else { hm(ms) }
}

/// The low and high edge of the middle half.
type Half = (f64, f64);
pub(super) struct Trend<'a> {
    pub days: &'a [i32],
    /// Value, and the middle half where it is known.
    pub values: Vec<(Option<f64>, Option<Half>)>,
    pub unit: &'a str,
    pub digits: usize,
    pub name: &'a str,
}
impl Trend<'_> {
    fn draw(&self, x: &Ctx, at: Option<i32>, b: &mut Board) {
        let ends = self
            .values
            .iter()
            .flat_map(|v| [v.0, v.1.map(|p| p.0), v.1.map(|p| p.1)]);
        let Some((low, high)) = reach(ends) else {
            b.put(
                "lines",
                json!({"series":[],"empty":"Not enough reading in this period to draw a line."}),
            );
            return;
        };
        let (from, to) = (self.days[0], self.days[self.days.len() - 1]);
        // A change should show, and the scale says where it stands.
        let pad = ((high - low) * 0.1).max(high.abs() * 0.02);
        let (ticks, lo, hi) = scale((low - pad).max(0.), high + pad, 2);
        let y = |n: f64| (n - lo) / (hi - lo);
        let line = self
            .days
            .iter()
            .zip(&self.values)
            .map(|(d, v)| (share(*d, from, to), v.0.map(y)))
            .collect::<Vec<_>>();
        let banded = self.values.iter().any(|v| v.1.is_some());
        let mut series = vec![line_of(self.name, "accent", &line, json!({}))];
        if banded {
            let band = self
                .days
                .iter()
                .zip(&self.values)
                .filter_map(|(d, v)| {
                    v.1.map(|(a, b)| {
                        json!([share(*d, from, to), y(a).clamp(0., 1.), y(b).clamp(0., 1.)])
                    })
                })
                .collect::<Vec<_>>();
            series.push(json!({"label":"Middle 50%","tone":"muted","band":band}))
        }
        let digits = self.digits;
        b.put("lines", json!({"ticks":ticks,"series":series,"legend":banded,"xs":dates_along(from,to,x.today),
            "stops":self.days.iter().zip(&self.values).map(|(d,v)| json!({"x":share(*d,from,to),"y":v.0.map(y),"on":at==Some(*d),
                "say":format!("{} · {}",dm(*d),v.0.map_or("not enough reading".into(),|n| format!("{n:.digits$} {}",self.unit))),
                "patch":{"at":d,"sel":null,"page":0}})).collect::<Vec<_>>()}));
    }
}
fn quarter(v: &[f64], q: f64) -> f64 {
    let at = q * (v.len() - 1) as f64;
    let (a, b) = (at.floor() as usize, at.ceil() as usize);
    v[a] + (v[b] - v[a]) * at.fract()
}
/// The middle half of the paces behind one median. Four sessions at least.
pub(super) fn middle(s: &Sum) -> Option<(f64, f64)> {
    s.average()?;
    let mut v = s.paces.clone();
    v.sort_by(f64::total_cmp);
    (v.len() >= 4).then(|| (quarter(&v, 0.25), quarter(&v, 0.75)))
}
fn session_item(s: &Session) -> Value {
    json!({"cover":s.book,"title":s.title,"plain":true,"sub":format!("{} · {}",dm(s.day),minutes_or(s.ms)),
        "value":if s.paced() {format!("{} / min",whole(s.pace()))} else {"–".into()},"tone":"lavender","button":button("View session",json!({"open":s.id,"page":0}),false)})
}
/// `now` is the window the page describes, `before` the one that ended as it began.
pub(super) fn pace(
    x: &Ctx,
    first: i32,
    sessions: &[&Session],
    trend: Trend,
    [now, before]: [&Sum; 2],
    day: i32,
    goal: Value,
) -> Value {
    let unit = x.l.spec().count_unit;
    let speed = per_minute(unit);
    let mut b = Board::new("Reading speed");
    period(x, first, &[28, 90, 365, 36600], &mut b);
    filters(x, &mut b);
    let mut top = json!({"value":now.median().map_or("Not enough reading yet".into(),|n| format!("{} {speed}",whole(n))),
        "sub":if now.median().is_some() {format!("Median reading speed · {}",plural(now.n,"session"))}
            else {format!("A speed needs 10 minutes in 4 weeks. There are {} so far.",now.ms/60_000)}});
    if let (Some(a), Some(z)) = (before.median(), now.median()) {
        let n = z.round() - a.round();
        top["right"] = json!(change(n, 0, " / min"));
        top["tone"] = json!(mood(n, true));
    }
    b.put("top", top);
    let at = (!x.v["at"].is_null()).then_some(day);
    trend.draw(x, at, &mut b);
    let recent = sessions
        .iter()
        .rev()
        .filter(|s| s.day <= day)
        .copied()
        .collect::<Vec<_>>();
    let sel = x.text("sel", "");
    let chosen = recent.iter().find(|s| s.id == sel).or(recent.first());
    if let Some(s) = chosen {
        let view = button("View session", json!({"open":s.id,"page":0}), false);
        let value = format!("{} {speed}", whole(s.pace()));
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":value,"button":view}),
        );
        b.side(
            (
                "book",
                if at.is_some() || !sel.is_empty() {
                    "Selected session"
                } else {
                    "Latest session"
                },
            ),
            value,
            &s.title,
            vec![
                fact("Read on", dm(s.day)),
                fact("Active time", minutes_or(s.ms)),
                fact(unit.plural_title(), count(s.units as u64)),
            ],
            view,
            goal,
        );
    }
    let rest = recent
        .iter()
        .filter(|s| at.is_none() || chosen.is_none_or(|c| c.id != s.id));
    b.shelf(
        "Recent sessions",
        below("See all", json!({"list":"Eligible"})),
        rest.take(LONG).map(|s| session_item(s)).collect(),
        3,
    );
    b.links(
        "Compare",
        vec![
            tool("chart", "Similar books", below("Similar books", json!({}))),
            tool(
                "info",
                "Which sessions count?",
                below("Which sessions count?", json!({"list":"Left out"})),
            ),
            tool(
                "columns",
                "Exact session values",
                below("Exact session values", json!({"list":"All"})),
            ),
        ],
    );
    b.0
}
#[allow(clippy::too_many_arguments)]
pub(super) fn lookups(
    x: &Ctx,
    d: &Data,
    first: i32,
    seen: &[&Session],
    trend: Trend,
    before: Option<f64>,
    day: i32,
    goal: Value,
) -> Value {
    let unit = x.l.spec().count_unit;
    let sum = Sum::of(d, seen.iter().copied(), false);
    let mut b = Board::new("Dictionary use");
    period(x, first, &[28, 90, 365, 36600], &mut b);
    filters(x, &mut b);
    let how = match x.text("mode", MODES[0]) {
        "Silent" => "Silent reading".to_owned(),
        m => m.to_owned(),
    };
    let mut top = json!({"value":sum.density().map_or("Not enough recorded reading".into(),|n| format!("{n:.1} lookups")),
        "sub":format!("Per 1,000 {} · {how}",unit.plural())});
    if let (Some(a), Some(z)) = (before, sum.density()) {
        let n = (z * 10.).round() / 10. - (a * 10.).round() / 10.;
        top["right"] = json!(change(n, 1, ""));
        top["tone"] = json!(mood(if n.abs() < 0.05 { 0. } else { n }, false));
    }
    b.put("top", top);
    trend.draw(x, (!x.v["at"].is_null()).then_some(day), &mut b);
    let none = seen.iter().filter(|s| s.looks.is_empty()).count();
    if !seen.is_empty() {
        b.put("meter", json!({"label":"Sessions without a lookup","value":format!("{none} of {}",seen.len()),"tone":"green","n":none as f64/seen.len() as f64}));
    }
    let words = seen
        .iter()
        .flat_map(|s| s.looks.iter().map(|i| &d.looks[*i].key))
        .collect::<Set<_>>();
    let hard = to("View difficult words", "Difficult words");
    let value = plural(sum.looks, "lookup");
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":value,"button":hard}),
    );
    b.side(
        ("search", "Dictionary use"),
        &value,
        format!("Across {} {}", count(sum.seen_units as u64), unit.plural()),
        vec![
            fact("Different words", count(words.len() as u64)),
            fact("Repeat lookups", count(sum.again as u64)),
            fact(
                "Uninterrupted",
                if seen.is_empty() {
                    "–".into()
                } else {
                    format!("{:.0}%", 100. * none as f64 / seen.len() as f64)
                },
            ),
        ],
        hard,
        goal,
    );
    let mut by = Map::<&str, Vec<&Session>>::new();
    for s in seen {
        by.entry(&s.book).or_default().push(s)
    }
    let mut books = by
        .into_values()
        .map(|v| (Sum::of(d, v.iter().copied(), false), v))
        .collect::<Vec<_>>();
    books.sort_by_key(|b| std::cmp::Reverse(b.0.seen_units));
    let most = books
        .iter()
        .filter_map(|b| b.0.density())
        .fold(1., f64::max)
        * 1.3;
    let only = x.text("book", "").to_owned();
    b.shelf("By book", below("See all", json!({})), books.iter().take(LONG).enumerate().map(|(i, (s, v))| {
        let mut r = json!({"cover":v[0].book,"title":v[0].title,"plain":true,"tone":if i==0 {"blue"} else {"accent"},
            "sub":format!("{} · {} {}",plural(s.looks,"lookup"),count(s.seen_units as u64),unit.plural()),
            "value":s.density().map_or("–".into(),|n| format!("{n:.1} / 1k")),
            "button":button("Only this book",json!({"book":if only==v[0].book {""} else {v[0].book.as_str()},"page":0,"at":null}),false)});
        if let Some(n) = s.density() {
            r["bar"] = json!(n / most)
        }
        r
    }).collect(), 3);
    b.links(
        "Explore",
        vec![
            link("book", "Reading speed", "Pace"),
            link("chart", "Comfort range", "Comfort"),
            tool(
                "info",
                "What counts as a lookup?",
                below("What counts as a lookup?", json!({})),
            ),
        ],
    );
    b.0
}
/// Action payload for removing one past reading session (hosts show a confirmation dialog first).
pub(super) fn remove_session_button(s: &Session) -> Value {
    json!({
        "label": "Remove session…",
        "action": "remove_session",
        "danger": true,
        "session": s.id,
        "book": s.book,
        "title": s.title,
        "day": s.day,
        "start_ms": s.start,
        "end_ms": s.end,
        "ms": s.ms,
        "units": s.units,
    })
}

/// One session: its figures, then the words looked up in it.
pub(super) fn session(x: &Ctx, d: &Data, s: &Session, title: &str, longest: Option<f64>) -> Value {
    let unit = x.l.spec().count_unit;
    let mut b = Board::new(title);
    b.set("back", button("Back", json!({"open":"","page":0}), false));
    b.put("top", json!({"cover":s.book,"value":if s.paced() {format!("{} {}",whole(s.pace()),per_minute(unit))} else {minutes_or(s.ms)},
        "sub":format!("{} · {}",s.title,between(s.day,s.day,x.today)),"right":s.mode.name(),"tone":"accent"}));
    let mut facts = vec![
        fact("Active time", minutes_or(s.ms)),
        fact(unit.plural_title(), count(s.units as u64)),
        fact(
            "Lookups",
            if s.watched {
                s.looks.len().to_string()
            } else {
                "Not recorded throughout".into()
            },
        ),
        fact(
            "Known words then",
            s.coverage.map_or("Unknown".into(), |c| format!("{c:.1}%")),
        ),
    ];
    if s.watched && s.popup > 0 {
        facts.push(fact("Dictionary open", minutes_or(s.popup)));
        if s.mode == Mode::Silent
            && let Some(pace) = s.closed_pace()
        {
            facts.push(fact(
                "Speed with it closed",
                format!("{} {}", whole(pace), per_minute(unit)),
            ))
        }
    }
    if let Some(n) = longest {
        facts.push(fact(
            "Longest passage without a lookup",
            format!("{} {}", count(n.round() as u64), unit.plural()),
        ))
    }
    if s.paused > 60_000 {
        facts.push(fact("Paused, not counted", minutes_or(s.paused)))
    }
    b.put("facts", json!({"facts":facts}));
    if let Some(why) = s.out {
        b.put(
            "note",
            json!({"text":format!("Left out of speed figures: {why}.")}),
        );
    }
    if s.id.starts_with("legacy-") {
        b.put("note", json!({"text":"Imported from the older tracker."}));
    }
    // One row a word, in the order they were met.
    let mut met: Vec<(&Look, usize)> = vec![];
    for l in s.looks.iter().map(|i| &d.looks[*i]) {
        match met.iter_mut().find(|m| m.0.key == l.key) {
            Some(m) => m.1 += 1,
            None => met.push((l, 1)),
        }
    }
    b.shelf(
        "Words looked up",
        if met.is_empty() {
            Value::Null
        } else {
            below("See all", json!({}))
        },
        met.iter()
            .take(LONG)
            .map(|(l, n)| {
                json!({"icon":"search","title":l.word,"tone":"lavender",
        "sub":if l.again {"Looked up before"} else {"First lookup"},"value":plural(*n,"lookup"),
        "button":button("",json!({"tab":"Difficult words","open":l.key,"page":0}),false)})
            })
            .collect(),
        4,
    );
    let mut more_tools = vec![tool(
        "list",
        "All sessions",
        button("All sessions", json!({"open":"","page":0}), false),
    )];
    if s.in_library {
        more_tools.push(tool(
            "book",
            "Read this passage",
            s.looks
                .iter()
                .rev()
                .find_map(|i| d.looks[*i].place)
                .map_or(json!({"label":"Read","action":"book","book":s.book}), |p| {
                    passage(&s.book, p)
                }),
        ));
    }
    more_tools.push(tool("trash", "Remove session…", remove_session_button(s)));
    b.links("More", more_tools);
    let words = s
        .looks
        .iter()
        .map(|i| &d.looks[*i])
        .map(|l| &l.key)
        .collect::<Set<_>>()
        .len();
    let day_btn = button("View whole day", json!({"day":s.day}), false);
    let (primary, secondary) = if s.in_library {
        (
            json!({"label":"Continue reading","action":"book","book":s.book}),
            day_btn,
        )
    } else {
        (day_btn, Value::Null)
    };
    b.side(
        ("search", "Dictionary"),
        plural(s.looks.len(), "lookup"),
        plural(words, "different word"),
        vec![],
        primary,
        secondary,
    );
    b.0
}
/// Words with the most separate days, each with the last seven days beside it.
pub(super) fn difficult(
    x: &Ctx,
    s: &Shelf,
    d: &Data,
    k: &known::Known,
    all: &[&words::Hard],
) -> Value {
    let mut b = Board::new("Words I keep checking");
    let first = d.looks.first().map_or(x.today, |l| l.day);
    period(x, first, &[7, 30, 90, 365, 36600], &mut b);
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            x.text("status", "All") != "All",
        ),
    );
    let (from, to) = x.span();
    let all = all
        .iter()
        .filter(|h| h.looks.iter().any(|l| (from..=to).contains(&l.day)))
        .collect::<Vec<_>>();
    b.put("top", json!({"value":plural(all.len(),"recurring word"),"sub":"Days with a lookup · Last 7 days"}));
    let sel = x.text("pick", "");
    let at = all.iter().position(|h| h.key == sel).unwrap_or(0);
    if all.is_empty() {
        b.put("note", json!({"text":"No word was looked up on two different days in this period. Words appear here once the dictionary was opened for them again on another day."}));
        b.links(
            "Word tools",
            vec![
                link("search", "Dictionary use", "Lookups"),
                link("sprout", "Words learned", "Learned"),
            ],
        );
        return b.0;
    }
    // The chosen word stays in view.
    let shown = 4;
    let start = if at < shown { 0 } else { at + 1 - shown };
    b.put("dots", json!({"rows":all[start..].iter().take(shown).map(|h| {
        let days = (to-6..=to).map(|day| h.looks.iter().any(|l| l.day==day)).collect::<Vec<_>>();
        json!({"mark":h.word,"days":days,"value":plural(h.looks.len(),"lookup"),"on":h.key==all[at].key,
            "say":format!("{} · {} on {} · {} of the last 7",h.word,plural(h.looks.len(),"lookup"),plural(h.days,"day"),plural(days.iter().filter(|d| **d).count(),"day")),
            "patch":{"pick":h.key}})
    }).collect::<Vec<_>>()}));
    let h = all[at];
    let last = h.looks[h.looks.len() - 1];
    let history = json!({"label":"Open word history","word":h.key});
    b.put("foot", json!({"narrow":true,"title":"","sub":plural(h.looks.len(),"lookup"),"button":item("Word history".into(),h.key)}));
    b.side(
        ("search", "Why this word?"),
        plural(h.looks.len(), "lookup"),
        format!(
            "{} · {}",
            plural(h.days, "different day"),
            plural(h.books, "book")
        ),
        vec![
            fact("First seen", dm(h.looks[0].day)),
            fact("Last lookup", dm(last.day)),
            fact("Status", upper(k.label(h.key))),
        ],
        history,
        button(
            "View ranking factors",
            json!({"open":h.key,"page":0}),
            false,
        ),
    );
    let mut by = Map::<&str, Vec<&Look>>::new();
    for l in &h.looks {
        by.entry(&l.book).or_default().push(l)
    }
    let mut books = by.into_iter().collect::<Vec<_>>();
    books.sort_by_key(|b| std::cmp::Reverse((b.1.len(), b.1[b.1.len() - 1].at)));
    b.shelf("Where you met it", button("See all", json!({"open":h.key,"page":0}), false), books.iter().take(LONG).map(|(id, v)| {
        let l = v[v.len() - 1];
        let in_lib = s.live(id).is_some();
        json!({"cover":id,"title":x.book_name(Some(s), id, "Removed book"),"plain":true,
            "sub":l.place.map_or(dm(l.day),|p| format!("Chapter {} · {}",p.0+1,dm(l.day))),"value":plural(v.len(),"lookup"),"tone":"lavender",
            "button":if in_lib { l.place.map_or_else(|| button("See all",json!({"open":h.key,"page":0}),false),|p| passage(id,p)) } else { Value::Null }})
    }).collect(), 3);
    let mut tools = vec![
        tool(
            "bookmark",
            "Saved entry",
            json!({"label":"Saved entry","action":"saved","word":h.word}),
        ),
        tool(
            "cards",
            "Change its status",
            button("Change its status", json!({"open":h.key,"page":0}), false),
        ),
    ];
    if let Some((id, p)) = h.looks.iter().rev().find_map(|l| Some((&l.book, l.place?))) {
        tools.push(tool("book", "Read in context", passage(id, p)))
    }
    b.links("Word tools", tools);
    b.0
}
pub(in super::super) fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}
/// The word whose lookups are opened, above its places.
pub(super) fn difficult_word(
    x: &Ctx,
    k: &known::Known,
    key: &str,
    shown: &str,
    h: Option<&words::Hard>,
) -> Value {
    let mut b = Board::new("Words I keep checking");
    b.set(
        "back",
        button("Back", json!({"open":"","page":0,"undo":null}), false),
    );
    b.put("top", json!({"value":shown,"hanzi":true,"right":upper(k.label(key)),"tone":"accent",
        "sub":h.map_or("Looked up on one day".into(),|h| format!("{} on {} in {}",plural(h.looks.len(),"lookup"),plural(h.days,"day"),plural(h.books,"book")))}));
    if let Some(h) = h {
        b.put("facts", json!({"facts":[
            fact("Separate days", plural(h.days, "point")),
            fact("Further books", plural(h.books - 1, "point")),
            fact(&format!("Repeats in the last {} days", words::RECENT), plural(h.recent, "point")),
            fact("In all", plural(h.score(), "point")),
        ]}));
        let mut facts = vec![
            fact("First seen", dm(h.looks[0].day)),
            fact("Last lookup", dm(h.looks[h.looks.len() - 1].day)),
        ];
        if let Some(m) = h.matured {
            facts.push(fact("Mature since", between(m, m, x.today)));
            facts.push(fact("Lookups after that", h.after));
        }
        b.side(
            ("search", "Why this word?"),
            plural(h.score(), "point"),
            "Days, further books and recent repeats",
            facts,
            item("Open word history".into(), key),
            Value::Null,
        );
    }
    b.set("rows", json!(true));
    b.0
}
/// What became of words first met while reading, inside the period.
pub(super) fn learned(x: &Ctx, all: &learned::All, first: i32) -> Value {
    let mut b = Board::new("Words learned while reading");
    period(x, first, &[30, 90, 365, 36600], &mut b);
    if all.words.is_empty() {
        b.put(
            "top",
            json!({"value":"Nothing to follow yet","sub":"Words first met while reading"}),
        );
        b.put("note", json!({"text":"This follows words that were unknown when you first met them in a book. It needs detailed reading history and a recorded vocabulary, and both count from the day they were turned on.",
            "button":to("Data & privacy","Privacy")}));
        b.links(
            "Keep reading",
            vec![
                link("chart", "Word growth", "Vocabulary"),
                link("search", "Dictionary use", "Lookups"),
            ],
        );
        return b.0;
    }
    let (from, to_) = x.span();
    let from = from.max(first);
    let inside = |d: &i32| (from..=to_).contains(d);
    // The day of the first of these kinds of evidence.
    let when = |w: &learned::Word, ways: &[usize]| {
        ways.iter()
            .filter_map(|i| w.gains[*i])
            .map(|g| w.first + g.1)
            .min()
    };
    let hits = |ways: &[usize]| {
        all.words
            .iter()
            .filter_map(|w| when(w, ways))
            .filter(inside)
            .collect::<Vec<_>>()
    };
    let known = hits(&[0, 1, 2, 3]);
    let credit = hits(&[1]);
    let likely = all
        .words
        .iter()
        .filter_map(|w| w.ripe)
        .filter(inside)
        .collect::<Vec<_>>();
    b.put("top", json!({"value":format!("{} confirmed",count(known.len() as u64)),"sub":"Words first met while reading"}));
    let days = days(from, to_);
    let most = known.len().max(credit.len()).max(likely.len()).max(1) as f64;
    let (ticks, _, high) = scale(0., most, 2);
    let running = |v: &[i32]| {
        days.iter()
            .map(|d| {
                (
                    share(*d, from, to_),
                    Some(v.iter().filter(|e| *e <= d).count() as f64 / high),
                )
            })
            .collect::<Vec<_>>()
    };
    b.put("lines", json!({"ticks":ticks,"legend":true,"xs":dates_along(from,to_,x.today),"series":[
        line_of("Confirmed","accent",&running(&known),json!({})),
        line_of("Reading credit","blue",&running(&credit),json!({})),
        line_of("Possible","yellow",&running(&likely),json!({"dash":true}))],
        "stops":days.iter().map(|d| json!({"x":share(*d,from,to_),"say":format!("{} · {} confirmed · {} credited · {} possible",dm(*d),
            known.iter().filter(|e| *e<=d).count(),credit.iter().filter(|e| *e<=d).count(),likely.iter().filter(|e| *e<=d).count())})).collect::<Vec<_>>()}));
    let evidence = |ways: &[usize], rows: &dyn Fn(&learned::Word) -> bool| {
        let v = all
            .words
            .iter()
            .filter(|w| rows(w) && when(w, ways).is_some_and(|d| inside(&d)))
            .filter_map(|w| ways.iter().filter_map(|i| w.gains[*i]).min_by_key(|g| g.1))
            .collect::<Vec<_>>();
        (
            v.len(),
            median(&mut v.iter().map(|g| g.0 as f64).collect::<Vec<_>>()),
            median(&mut v.iter().map(|g| f64::from(g.1)).collect::<Vec<_>>()),
        )
    };
    let (n, times, wait) = evidence(&[1], &|_| true);
    let see = below_at(
        "See credited words",
        "list",
        json!({"met":"Credited by a book"}),
    );
    let words = plural(n, "word");
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":words,"button":see}),
    );
    b.side(
        ("book", "Reading credit"),
        &words,
        "First seen here and credited to reading",
        vec![
            fact("Typical encounters", times.map_or("–".into(), whole)),
            fact(
                "Typical time",
                wait.map_or("–".into(), |d| plural(d.round() as usize, "day")),
            ),
            fact("Possible familiarity", plural(likely.len(), "word")),
        ],
        see,
        below("How credit works", json!({})),
    );
    let anki = |w: &learned::Word| w.gains[2].is_some() || w.gains[3].is_some();
    let mark = |w: &learned::Word| w.gains[0].is_some();
    let groups = [
        ("cards", "Anki evidence", evidence(&[2, 3], &anki)),
        (
            "check",
            "Marked known",
            evidence(&[0], &|w| mark(w) && !anki(w)),
        ),
        (
            "books",
            "Reading credit only",
            evidence(&[1], &|w| !mark(w) && !anki(w)),
        ),
    ];
    let show = |label: &str| below_at(label, "list", json!({"met":"Became known"}));
    b.list("How they became known", show("See all"), groups.iter().filter(|g| g.2.0 > 0).map(|(icon, name, (n, times, _))|
        json!({"icon":icon,"title":name,"sub":times.map_or(String::new(),|t| format!("Median {} before",plural(t.round() as usize,"encounter"))),
            "value":plural(*n,"word"),"tone":"lavender","button":show(name)})).collect());
    b.links(
        "Keep reading",
        vec![
            link("books", "Learning by book", "Productive books"),
            tool(
                "cards",
                "Words to confirm",
                below_at("Words to confirm", "list", json!({"met":"Review queue"})),
            ),
            link("chart", "Word growth", "Vocabulary"),
        ],
    );
    b.0
}
/// One band with its sessions, and why nothing can be said about it.
pub(super) struct Band<'a> {
    pub at: usize,
    pub sum: Sum<'a>,
    pub why: Option<String>,
    pub sessions: Vec<&'a Session>,
}
pub(super) const RANGE: [&str; 5] = ["Under 85%", "85–90%", "90–95%", "95–98%", "98% or more"];
pub(super) fn comfort(x: &Ctx, d: &Data, first: i32, bands: &[Band], low: Option<usize>) -> Value {
    let unit = x.l.spec().count_unit;
    let speed = per_minute(unit);
    let mut b = Board::new("My comfortable reading range");
    period(x, first, &[90, 365, 36600], &mut b);
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            x.text("how", MODES[0]) != MODES[0],
        ),
    );
    b.put("top", match low {
        Some(i) => json!({"value":format!("{} known",RANGE[i]),"sub":format!("Suggested minimum · {}% of the book",BANDS[i].0.max(1.) as i32)}),
        None => json!({"value":"No suggestion yet","sub":"Needs five sessions in three books and an hour in one range"}),
    });
    let sel = x.v["band"]
        .as_u64()
        .map(|n| n as usize)
        .filter(|n| bands.iter().any(|b| b.at == *n))
        .or(low)
        .or(bands.last().map(|b| b.at));
    let mut names = upper(speed);
    if unit == CountUnit::Syllables {
        names = "Syll./min".into()
    }
    b.put("table", json!({"cols":["Coverage",names,"Lookups / 1k"],"rows":bands.iter().map(|v| json!({
        "cells":[RANGE[v.at],v.sum.median().map_or("–".into(),whole),v.sum.density().map_or("–".into(),|n| format!("{n:.1}"))],
        "on":sel==Some(v.at),"patch":{"band":v.at},
        "say":format!("{} · {}",BANDS[v.at].2,v.why.clone().unwrap_or_else(|| v.sum.facts()))})).collect::<Vec<_>>()}));
    if bands.is_empty() {
        b.put("note", json!({"text":"No session has a known coverage yet. It counts from the day your vocabulary was first recorded, for books still in your Library."}));
    }
    let find = to("Find books in range", "Coverage");
    if let Some(v) = bands.iter().find(|b| sel == Some(b.at)) {
        let n = plural(v.sum.n, "session");
        if let Some(why) = &v.why {
            b.put("note", json!({"text":upper(why)+"."}));
        }
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":n,"button":find}),
        );
        b.side(
            ("book", "Selected range"),
            &n,
            format!("{} of running words known", RANGE[v.at]),
            vec![
                fact("Reading time", hm(v.sum.ms)),
                fact("Different books", v.sum.books.len()),
                fact(
                    "Lookups per 1,000",
                    v.sum.density().map_or("–".into(), |n| format!("{n:.1}")),
                ),
            ],
            find,
            below("How this is estimated", json!({})),
        );
        let mut by = Map::<&str, Vec<&Session>>::new();
        for s in &v.sessions {
            by.entry(&s.book).or_default().push(s)
        }
        let mut books = by
            .into_values()
            .map(|s| (Sum::of(d, s.iter().copied(), false), s))
            .collect::<Vec<_>>();
        books.sort_by_key(|b| std::cmp::Reverse((b.1.iter().map(|s| s.end).max(), b.0.ms)));
        b.shelf("Books in this range", below("See all", json!({})), books.iter().take(LONG).map(|(s, v)| json!({"cover":v[0].book,"title":v[0].title,"plain":true,
            "sub":format!("{}{}",plural(s.n,"session"),s.median().map_or(String::new(),|n| format!(" · {} {speed}",whole(n)))),
            "value":s.coverage().map_or("–".into(),|c| format!("{c:.1}%")),"tone":"lavender","button":v[0].in_library.then(|| open(&v[0].book))})).collect(), 3);
    }
    b.links(
        "Compare",
        vec![
            link("chart", "Reading speed", "Pace"),
            link("search", "Dictionary use", "Lookups"),
            link("books", "Library coverage", "Coverage"),
        ],
    );
    b.0
}

/// Reads and other uses of the same text, from [`passes`].
pub(super) struct Reread<'a> {
    pub id: &'a str,
    pub title: String,
    /// Dates of each pass.
    pub passes: Vec<String>,
    pub pair: (usize, usize),
    pub outcome: std::result::Result<&'a passes::Compared, String>,
    pub seen: Option<Value>,
    pub starting: bool,
}
fn known_then(s: &passes::Side) -> Option<f64> {
    (s.words > 0.).then(|| 100. * s.known[0] / s.words)
}
pub(super) fn reread(x: &Ctx, r: Reread) -> Value {
    let unit = x.l.spec().count_unit;
    let speed = per_minute(unit);
    let mut b = Board::new("Reading again");
    let n = r.passes.len();
    let other = button(
        "Choose another book",
        json!({"book":"","choose":true,"page":0,"pass_a":null,"pass_b":null,"ch":null}),
        false,
    );
    b.set(
        "scope",
        json!({"books":[r.id],"label":r.title,"key":"book"}),
    );
    let start = json!({"label":"Start a reread now","send":{"do":"reread","book":r.id}});
    let count_of = plural(n, "pass").replace("passs", "passes");
    let links = |b: &mut Board| {
        b.links(
            "Compare",
            vec![
                tool("books", "Choose another book", other.clone()),
                link("chart", "Coverage then and now", "Coverage"),
                tool(
                    "info",
                    "How passes are matched",
                    below("How passes are matched", json!({})),
                ),
            ],
        )
        .0["links"]
            .is_object()
    };
    let c = match &r.outcome {
        Ok(c) => *c,
        Err(why) => {
            b.put("top", json!({"cover":r.id,"value":match n {0=>"Not read yet".to_owned(),1=>"Read once so far".into(),_=>"Not comparable".into()},"sub":r.title,"right":count_of,"tone":"accent"}));
            b.put("note", json!({"text":why}));
            if r.starting {
                b.put(
                    "note",
                    json!({"text":"A reread starts with the next page you read."}),
                );
            }
            b.side(
                ("repeat", "Read it again"),
                count_of,
                r.passes.last().cloned().unwrap_or_default(),
                vec![],
                json!({"label":"Continue reading","action":"book","book":r.id}),
                start,
            );
            links(&mut b);
            return b.0;
        }
    };
    let chapter = x.v["ch"].as_u64().map(|n| n as u32).filter(|n| {
        c.chapters
            .get(n)
            .is_some_and(|s| s.iter().all(|s| s.units > 0.))
    });
    let sides = chapter.map_or(&c.all, |n| &c.chapters[&n]);
    let [p, q] = [&sides[0], &sides[1]];
    let gain = |p: &passes::Side, q: &passes::Side| {
        p.pace().zip(q.pace()).map(|(a, b)| 100. * (b / a - 1.))
    };
    let value = match gain(p, q).map(f64::round) {
        Some(0.) => "The same speed".into(),
        Some(n) if n > 0. => format!("{n:.0}% faster"),
        Some(n) => format!("{:.0}% slower", -n),
        None => "Too short for a speed".to_owned(),
    };
    b.put("top", json!({"cover":r.id,"value":value,"right":count_of,"tone":"accent",
        "sub":format!("The same text · {}",chapter.map_or("whole book".into(),|n| format!("Chapter {}",n+1)))}));
    let day = |s: &passes::Side| s.days.map_or("–".into(), |d| between(d.0, d.1, x.today));
    let looks = |s: &passes::Side| s.looks.map_or("–".into(), |n| count(n as u64));
    let known = |s: &passes::Side| known_then(s).map_or("–".into(), |n| format!("{n:.0}%"));
    let pace = |s: &passes::Side| s.pace().map_or("–".into(), whole);
    let metric = x.text("measure", "speed");
    let rows = [
        ("speed", upper(speed), pace(p), pace(q)),
        ("looks", "Lookups".into(), looks(p), looks(q)),
        ("known", "Known words".into(), known(p), known(q)),
    ];
    b.put(
        "table",
        json!({"cols":["Measure",day(p),day(q)],"rows":rows.iter().map(|(id,name,a,z)|
        json!({"cells":[name,a,z],"on":metric==*id,"patch":{"measure":id}})).collect::<Vec<_>>()}),
    );
    let two = if n > 2 {
        let (a, z) = r.pair;
        let mut menu = vec![];
        for i in 0..n {
            for j in i + 1..n {
                menu.push(button(
                    format!("Pass {} and pass {}", i + 1, j + 1),
                    json!({"pass_a":i,"pass_b":j,"ch":null,"page":0}),
                    (i, j) == (a, z),
                ))
            }
        }
        json!({"label":"Choose two passes","menu":menu})
    } else {
        below("See both passes", json!({}))
    };
    b.put("foot", json!({"title":"","sub":"","button":two}));
    let place = match chapter {
        Some(n) => c.places.get(&n),
        None => c.places.values().next(),
    };
    let shared = format!("{} {} in common", whole(q.units), unit.plural());
    let go = place.map_or(Value::Null, |p| {
        let mut b = passage(r.id, *p);
        b["label"] = json!("Open passage");
        b
    });
    let sub = q
        .pace()
        .map_or("–".into(), |n| format!("{} {speed}", whole(n)));
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":sub,"button":go}),
    );
    let mut facts = vec![
        fact(
            "Time",
            if q.ms > 0. {
                format!(
                    "{}{}",
                    if q.estimate { "about " } else { "" },
                    minutes_or((q.ms / 60_000.).round() as i64 * 60_000)
                )
            } else {
                "–".into()
            },
        ),
        fact(
            "Lookups per 1,000",
            q.density().map_or("–".into(), |n| format!("{n:.1}")),
        ),
    ];
    if let (Some(a), Some(z)) = (p.pace(), q.pace()) {
        let n = z.round() - a.round();
        let mut f = fact("Speed change", change(n, 0, " / min"));
        f["tone"] = json!(mood(n, true));
        facts.push(f)
    }
    let name = match r.pair.1 {
        1 => "Second pass".to_owned(),
        2 => "Third pass".into(),
        n => format!("Pass {}", n + 1),
    };
    let past = r
        .seen
        .unwrap_or_else(|| below("View first pass", json!({})));
    b.side(("book", &name), sub, shared, facts, go, past);
    let mut list = vec![];
    if chapter.is_some() {
        let g = gain(&c.all[0], &c.all[1]);
        list.push(json!({"icon":"books","title":"Whole book","sub":format!("{} {} in common",whole(c.all[1].units),unit.plural()),
            "value":g.map_or("–".into(),|n| change(n,0,"%")),"tone":g.map_or("muted",|n| mood(n.round(),true)),"button":button("Whole book",json!({"ch":null}),false)}))
    }
    list.extend(c.chapters.iter().filter(|(n, s)| Some(**n) != chapter && s.iter().all(|s| s.units > 0.)).map(|(n, s)| {
        let g = gain(&s[0], &s[1]);
        json!({"icon":"bookmark","title":format!("Chapter {}",n+1),"sub":format!("{} {} in common",whole(s[1].units),unit.plural()),
            "value":g.map_or("–".into(),|n| change(n,0,"%")),"tone":g.map_or("muted",|n| mood(n.round(),true)),"button":button("Show",json!({"ch":n}),false)})
    }));
    list.truncate(LONG);
    b.shelf("By chapter", below("See all", json!({})), list, 3);
    links(&mut b);
    b.0
}
/// The books read more than once, or how to start.
pub(super) fn reread_books(all: &[(usize, Value)]) -> Value {
    let mut b = Board::new("Reading again");
    let again = all.iter().filter(|b| b.0 > 1).count();
    b.put("top", json!({"value":plural(again,"book")+" read again","sub":"A new pass starts when you go over text you already read"}));
    if all.is_empty() {
        b.put("note", json!({"text":"Reading the same text twice needs detailed reading history, which keeps where each page was. It counts from the day it is turned on.","button":to("Data & privacy","Privacy")}));
    }
    b.put(
        "rows",
        json!({"rows":all.iter().take(8).map(|b| b.1.clone()).collect::<Vec<_>>()}),
    );
    b.set("tall", json!(!all.is_empty()));
    b.links(
        "Compare",
        vec![
            link("chart", "Reading speed", "Pace"),
            link("book", "Reading activity", "Activity"),
            tool(
                "info",
                "How passes are matched",
                below("How passes are matched", json!({})),
            ),
        ],
    );
    b.0
}

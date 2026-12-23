//! The Library reports as pages. Every figure is one the rows below it use.
use super::super::{
    board::*,
    goal,
    reading::boards::{below, change, line_of, mood, period, tool, whole},
    ui::*,
    words::entry,
};
use super::*;
use hanstat_stats::stats::format_int_commas as count;

pub(in super::super) fn pct(x: f64) -> String {
    format!("{x:.1}%")
}
fn points(n: f64) -> String {
    change(n, 1, " pts")
}
fn cut(s: &str, n: usize) -> String {
    match s.chars().count() {
        l if l <= n => s.to_owned(),
        _ => s.chars().take(n - 1).chain(['…']).collect(),
    }
}
/// Ticks of a percentage, on the values drawn and never above everything.
fn percents(low: f64, high: f64) -> (Vec<Value>, f64, f64) {
    let pad = ((high - low) * 0.1).max(0.2);
    let (mut ticks, a, b) = scale((low - pad).max(0.), (high + pad).min(100.), 2);
    for t in &mut ticks {
        t["label"] = json!(format!("{}%", t["label"].as_str().unwrap_or_default()))
    }
    (ticks, a, b)
}
/// A menu of books, and the way to all of them.
fn books_menu(s: &Shelf, now: usize, all: impl Iterator<Item = usize>, b: &mut Board) {
    let mut menu = all
        .take(12)
        .map(|i| {
            let e = &s.books[i].info;
            button(
                cut(&e.title, 32),
                json!({"book":e.id,"choose":null,"page":0}),
                i == now,
            )
        })
        .collect::<Vec<_>>();
    menu.push(button(
        "Every book…",
        json!({"book":"","choose":true,"page":0}),
        false,
    ));
    b.set(
        "period",
        json!({"label":cut(&s.books[now].info.title, 14),"menu":menu}),
    );
}
/// The page that asks for a book. The books are below it.
pub(in super::super) fn choose(title: &str, sub: &str, any: bool) -> Value {
    let mut b = Board::new(title);
    b.put(
        "top",
        json!({"value":if any {"Choose a book"} else {"No book yet"},"sub":sub}),
    );
    if !any {
        b.links(
            "Your books",
            vec![
                link("books", "My Library", "Collection"),
                link("chart", "Coverage", "Coverage"),
            ],
        );
    }
    b.set("rows", json!(true));
    b.0
}

/// One book as the client's Library shows it. The page adds nothing of its own.
struct Owned<'a> {
    id: &'a str,
    title: &'a str,
    units: i64,
    ms: i64,
    state: &'a str,
    band: Option<usize>,
}
const STATES: [(&str, &str); 3] = [
    ("finished", "Finished"),
    ("reading", "Reading"),
    ("new", "Not started"),
];
const BANDS: [(&str, &str); 5] = [
    ("easy", "green"),
    ("moderate", "blue"),
    ("challenging", "lavender"),
    ("hard", "yellow"),
    ("very hard", "red"),
];
/// `library` in the query lists the books with the client's own lengths,
/// estimates and difficulty, so this page and the Library never disagree.
pub(in super::super) fn collection(x: &Ctx, rows: &mut Vec<Value>) -> Value {
    let unit = x.l.spec().count_unit;
    let all = x.v["library"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| Owned {
            id: field(b, "id", ""),
            title: field(b, "title", ""),
            units: b["units"].as_i64().unwrap_or(0),
            ms: b["ms"].as_i64().unwrap_or(0),
            state: field(b, "state", "new"),
            band: b["band"].as_u64().map(|n| (n as usize).min(4)),
        })
        .collect::<Vec<_>>();
    let only = x.text("coll", "");
    let mut b = Board::new("My Library");
    let mut menu = vec![button(
        "All books",
        json!({"coll":"","page":0}),
        only.is_empty(),
    )];
    menu.extend(
        STATES
            .iter()
            .map(|(k, l)| button(l, json!({"coll":k,"page":0}), only == *k)),
    );
    let label = STATES
        .iter()
        .find(|s| s.0 == only)
        .map_or("All books", |s| s.1);
    b.set("period", json!({"label":label,"menu":menu}));
    b.set(
        "filters",
        button("Filters", json!({"more":true}), !only.is_empty()),
    );
    let of = |k: &str| all.iter().filter(|b| b.state == k).count();
    let counts = STATES.map(|(k, l)| fact(l, plural(of(k), "book")));
    let mut some = all
        .iter()
        .filter(|b| only.is_empty() || b.state == only)
        .collect::<Vec<_>>();
    let by = x.text("coll_sort", "Length");
    some.sort_by_key(|b| {
        (
            std::cmp::Reverse(if by == "Reading time" { b.ms } else { b.units }),
            b.id,
        )
    });
    let units = some.iter().map(|b| b.units).sum::<i64>();
    let ms = some.iter().map(|b| b.ms).sum::<i64>();
    let hours = |ms: i64| {
        if ms >= 3_600_000 {
            format!("{} h", count(((ms + 1_800_000) / 3_600_000) as u64))
        } else {
            hm(ms)
        }
    };
    let big = |n: i64| match n {
        10_000_000.. => format!("{} million", whole(n as f64 / 1e6)),
        1_000_000.. => format!("{:.1} million", n as f64 / 1e6),
        _ => count(n.max(0) as u64),
    };
    b.put("top", json!({"value":plural(some.len(),"book"),"sub":if some.is_empty() {"No books here yet".into()} else {format!("{} {} · {} of reading",big(units),unit.plural(),hours(ms))}}));
    if !some.is_empty() {
        b.put("shelf", json!({"covers":some.iter().take(12).map(|b| b.id).collect::<Vec<_>>(),"count":some.len(),"button":json!({"label":"Open Library","action":"library"})}));
        let mut bands = [0usize; 5];
        some.iter()
            .filter_map(|b| b.band)
            .for_each(|i| bands[i] += 1);
        if bands.iter().sum::<usize>() > 0 {
            b.put("text", json!({"title":"Difficulty","lines":[]}));
            let parts = BANDS.iter().zip(bands).filter(|(_, n)| *n > 0).map(|((l, t), n)| json!({"label":format!("{n} {l}"),"n":n,"on":true,"tone":t,"say":format!("{} · {l}",plural(n,"book"))})).collect::<Vec<_>>();
            b.put("split", json!({"parts":parts.clone()}));
            b.put("legend", json!({"items":parts}));
        }
    }
    let library = json!({"label":"Open Library","action":"library"});
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":hours(ms),"button":library}),
    );
    let picture = if all.is_empty() {
        Value::Null
    } else {
        json!({"label":"Create collection picture","action":"collection_picture"})
    };
    let hour = (ms + 1_800_000) / 3_600_000;
    b.side(
        ("books", "Collection"),
        if hour > 0 {
            plural(hour as usize, "hour")
        } else {
            hm(ms)
        },
        "Estimated total reading time",
        counts.to_vec(),
        library,
        picture,
    );
    b.shelf(if by == "Reading time" { "Longest to read" } else { "Longest books" }, below("See all", json!({})), some.iter().filter(|b| b.units > 0).take(LONG).map(|b| json!({
        "cover":b.id,"title":b.title,"plain":true,"sub":format!("{} {}",count(b.units as u64),unit.plural()),"value":hours(b.ms),"tone":"lavender","button":open(b.id)})).collect(), 3);
    b.links(
        "More statistics",
        vec![
            tool(
                "bars",
                "Style and difficulty",
                json!({"label":"","action":"library_stats","page":"Collection"}),
            ),
            tool(
                "cards",
                "Frequent unknown words",
                json!({"label":"","action":"library_stats","page":"Vocabulary"}),
            ),
            tool("list", "Length and reading time", below("", json!({}))),
        ],
    );
    rows.push(choices(x.v, "coll_sort", &["Length", "Reading time"]));
    let lines = some
        .iter()
        .map(|b| {
            let mut r = book(
                b.id,
                format!(
                    "{}\n{} {} · {} · {}{}",
                    b.title,
                    count(b.units.max(0) as u64),
                    unit.plural(),
                    hm(b.ms),
                    STATES
                        .iter()
                        .find(|s| s.0 == b.state)
                        .map_or("Not started", |s| s.1),
                    b.band.map_or(" · not analysed yet".into(), |i| format!(
                        " · {}",
                        BANDS[i].0
                    ))
                ),
                vec![],
            );
            r["buttons"] = json!([
                open(b.id),
                button(
                    "Coverage",
                    json!({"tab":"Coverage","book":b.id,"page":0}),
                    false
                )
            ]);
            r
        })
        .collect();
    paginate(rows, x.v, lines);
    b.0
}

/// Median, share of all running words, unknown per 1,000, books at the rule.
pub(super) type State = (f64, f64, f64, usize);
fn coverage_links(b: &mut Board) {
    b.links(
        "Coverage tools",
        vec![
            link("book", "Books I can read", "Unlocked"),
            tool(
                "list",
                "Choose books to compare",
                below("", json!({"choose":"Books"})),
            ),
            tool("info", "Which words count?", below("", json!({}))),
        ],
    );
}
pub(super) fn no_coverage(why: &str) -> Value {
    let mut b = Board::new("How much I can read");
    b.put("top", json!({"value":"Not measured yet","sub":why}));
    coverage_links(&mut b);
    b.0
}
/// `members` are id, title and place on the shelf.
pub(super) fn coverage(
    x: &Ctx,
    s: &Shelf,
    t: &Timeline,
    name: &str,
    members: &[(&str, &str, usize)],
    state: &dyn Fn(i32) -> Option<State>,
) -> Value {
    let mut b = Board::new("How much I can read");
    period(x, t.first, &[30, 90, 183, 365, 36600], &mut b);
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            !x.text("set", "").is_empty(),
        ),
    );
    let (from, to) = x.span();
    let from = from.max(t.first).min(to);
    let at = (!x.v["at"].is_null()).then(|| x.num("at", to).clamp(from, to));
    let day = at.unwrap_or(to);
    let (Some(now), was) = (state(day), state(from)) else {
        return no_coverage("There is no vocabulary history that early");
    };
    let moved = was.map_or(0., |w| now.0 - w.0);
    let many = plural(members.len(), "book");
    b.put("top", json!({"value":format!("{} known",pct(now.0)),"right":points(moved),"tone":mood((moved*10.).round(),true),
        "sub":if members.len()==1 {format!("Of the running words in {}",cut(members[0].1,30))} else {format!("Median word coverage across {many}")}}));
    let days = ui::days(from, to);
    let states = days.iter().map(|d| state(*d)).collect::<Vec<_>>();
    let ends = states
        .iter()
        .flatten()
        .flat_map(|s| [s.0, s.1])
        .fold((100f64, 0f64), |a, n| (a.0.min(n), a.1.max(n)));
    let (ticks, lo, hi) = percents(ends.0, ends.1);
    let y = |n: f64| (n - lo) / (hi - lo);
    let along = |d: i32| f64::from(d - from) / f64::from((to - from).max(1));
    let line = |f: fn(&State) -> f64| {
        days.iter()
            .zip(&states)
            .map(|(d, s)| (along(*d), s.as_ref().map(|s| y(f(s)))))
            .collect::<Vec<_>>()
    };
    b.put("lines", json!({"ticks":ticks,"legend":true,"xs":dates_along(from,to,x.today),"series":[
            line_of("Median","accent",&line(|s| s.0),json!({})),line_of("Weighted by length","blue",&line(|s| s.1),json!({}))],
        "stops":days.iter().zip(&states).map(|(d,s)| json!({"x":along(*d),"y":s.map(|s| y(s.0)),"on":at==Some(*d),"patch":{"at":d,"page":0},
            "say":s.map_or(format!("{} · not measured",dm(*d)),|s| format!("{} · median {} · weighted {}",dm(*d),pct(s.0),pct(s.1)))})).collect::<Vec<_>>()}));
    let compare = |label: &str| below(label, json!({}));
    b.put("foot", json!({"narrow":true,"title":"","sub":change(moved,1," points"),"button":compare("Compare dates")}));
    let far = |d: i32| between(d, d, x.today);
    b.side(
        ("calendar", "Compare dates"),
        change(moved, 1, " points"),
        format!("{} to {}", far(from), far(day)),
        vec![
            fact(
                &format!("Median on {}", dm(from)),
                was.map_or("–".into(), |w| pct(w.0)),
            ),
            fact(
                if day == x.today {
                    "Median now".to_owned()
                } else {
                    format!("Median on {}", dm(day))
                }
                .as_str(),
                pct(now.0),
            ),
            fact(
                if day == x.today {
                    "Weighted now"
                } else {
                    "Weighted then"
                },
                pct(now.1),
            ),
        ],
        compare("View historical coverage"),
        compare("Change comparison dates"),
    );
    let mut each = members
        .iter()
        .filter_map(|(id, title, i)| {
            let z = t.at(s, *i, day)?.pct();
            let a = t.at(s, *i, from).map_or(z, |c| c.pct());
            Some((z - a, a, z, *id, *title))
        })
        .collect::<Vec<_>>();
    each.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()).then(b.2.total_cmp(&a.2)));
    let most = each.first().map_or(1., |e| e.0.abs()).max(0.05) * 1.1;
    b.shelf("Change by book", compare("See all"), each.into_iter().take(LONG).map(|(n, a, z, id, title)| json!({
        "cover":id,"title":title,"plain":true,"sub":format!("{} to {}",pct(a),pct(z)),"value":points(n),"tone":mood((n*10.).round(),true),"bar":n.abs()/most,
        "button":button("", json!({"book":id,"page":0}), false)})).collect(), 3);
    if !x.text("set", "").is_empty() {
        b.put("text", json!({"lines":[name]}));
    }
    coverage_links(&mut b);
    b.0
}
pub(super) fn one(x: &Ctx, s: &Shelf, t: &Timeline, i: usize) -> Value {
    let e = &s.books[i];
    let (from, to) = x.span();
    let from = from.max(t.first).min(to);
    let mut b = Board::new("Coverage of one book");
    b.set("back", button("Back", json!({"book":"","page":0}), false));
    let (a, z) = (t.at(s, i, from), t.at(s, i, to));
    let n = a.zip(z).map_or(0., |(a, z)| z.pct() - a.pct());
    b.put("top", json!({"cover":e.info.id,"value":z.map_or("Not measured".into(),|c| format!("{} known",pct(c.pct()))),"right":points(n),"tone":mood((n*10.).round(),true),"sub":e.info.title}));
    b.side(
        ("calendar", "Compare dates"),
        change(n, 1, " points"),
        format!(
            "{} to {}",
            between(from, from, x.today),
            between(to, to, x.today)
        ),
        vec![
            fact("Before", a.map_or("–".into(), |c| pct(c.pct()))),
            fact(
                "Opening",
                if e.complete {
                    z.map_or("–".into(), |c| pct(c.first()))
                } else {
                    "Not measured".into()
                },
            ),
            fact(
                "Unknown per 1,000",
                z.map_or("–".into(), |c| whole(c.density())),
            ),
        ],
        open(&e.info.id),
        button(
            "Prepare to read",
            json!({"tab":"Prepare","book":e.info.id,"page":0}),
            false,
        ),
    );
    b.set("rows", json!(true));
    b.0
}

fn month_name(day: i32) -> &'static str {
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ][ymd(day).1 - 1]
}
/// `found` are the books that met the rule at some time.
pub(super) fn unlocked(
    x: &Ctx,
    s: &Shelf,
    t: &Timeline,
    rule: Rule,
    found: &[(usize, Crossing)],
    goal: Value,
) -> Value {
    let mut b = Board::new("Books I can read now");
    let menu = [90, 95, 98].map(|n| {
        button(
            format!("{n}% or more"),
            json!({"whole":n,"pick":"","page":0}),
            n == rule.whole,
        )
    });
    b.set(
        "period",
        json!({"label":format!("{}% or more",rule.whole),"menu":menu}),
    );
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            rule.opening > 0 || rule.density != 50,
        ),
    );
    let mut now = found.iter().filter(|f| f.1.now).collect::<Vec<_>>();
    now.sort_by_key(|(i, c)| (std::cmp::Reverse(c.first), s.books[*i].info.title.as_str()));
    let (year, month, _) = ymd(x.today);
    let new = |c: &Crossing| c.first > t.first && (ymd(c.first).0, ymd(c.first).1) == (year, month);
    let fresh = now.iter().filter(|f| new(&f.1)).count();
    let mut top = json!({"value":plural(now.len(),"book"),"sub":format!("At least {}% of words known",rule.whole),"tone":"green"});
    if fresh > 0 {
        top["right"] = json!(format!("+{fresh} this month"))
    }
    b.put("top", top);
    let since = |c: &Crossing| {
        if c.first == t.first {
            format!("Since the first record, {}", dm(c.first))
        } else {
            format!("First qualified {}", dm(c.first))
        }
    };
    let prepare =
        |label: &str, id: &str| button(label, json!({"tab":"Prepare","book":id,"page":0}), false);
    let pick = |id: &str| button("", json!({"pick":id}), false);
    let sel = x.text("pick", "");
    if let Some((i, c)) = now
        .iter()
        .find(|f| s.books[f.0].info.id == sel)
        .or(now.first())
    {
        let e = &s.books[*i];
        b.put("covers", json!({"items":now.iter().take(6).map(|(j,_)| { let e = &s.books[*j]; json!({"cover":e.info.id,"title":e.info.title,"value":pct(e.counted.pct()),"tone":"green","on":j==i,"button":pick(&e.info.id)}) }).collect::<Vec<_>>()}));
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":cut(&e.info.title,16),"button":open(&e.info.id)}),
        );
        b.side(
            (
                "book",
                if sel.is_empty() {
                    "First qualified"
                } else {
                    "Selected book"
                },
            ),
            &e.info.title,
            if c.first == t.first {
                "In range since the first record".into()
            } else {
                format!("In range since {}", between(c.first, c.first, x.today))
            },
            vec![
                fact("Whole book", pct(e.counted.pct())),
                fact(
                    "Opening",
                    if e.complete {
                        pct(e.counted.first())
                    } else {
                        "Not measured".into()
                    },
                ),
                fact(
                    "Previous check",
                    c.before.map_or("–".into(), |c| pct(c.pct())),
                ),
            ],
            open(&e.info.id),
            prepare("Prepare to read", &e.info.id),
        );
    } else if let Some(e) = s
        .books
        .iter()
        .filter(|b| b.counted.total > 0 && b.info.finished.is_none())
        .max_by(|a, b| a.counted.pct().total_cmp(&b.counted.pct()))
    {
        b.put("note", json!({"title":"None meets this rule yet","text":format!("{} is closest, with {} of its words known.",e.info.title,pct(e.counted.pct())),"button":prepare("Prepare", &e.info.id)}));
    } else {
        b.put(
            "note",
            json!({"text":"Books appear here once they have been analysed in the Library."}),
        );
    }
    let see = below(
        "See all",
        json!({"feed":"Became accessible","cause":"All causes"}),
    );
    let part = if fresh > 0 {
        now.iter().filter(|f| new(&f.1)).copied().collect()
    } else {
        now.clone()
    };
    b.shelf(if fresh > 0 { month_name(x.today) } else { "In your range" }, see, part.into_iter().take(LONG).map(|(i, c)| { let e = &s.books[*i]; json!({
        "cover":e.info.id,"title":e.info.title,"plain":true,"sub":since(c),"value":pct(e.counted.pct()),"tone":"green","button":pick(&e.info.id)}) }).collect(), 3);
    b.links(
        "Reading options",
        vec![
            tool("target", "Set a Library goal", goal),
            link("chart", "My comfortable range", "Comfort"),
            tool(
                "list",
                "Show earlier crossings",
                below(
                    "",
                    json!({"feed":"Became accessible","cause":"All causes","month":""}),
                ),
            ),
        ],
    );
    b.0
}

pub(super) struct Study<'a> {
    pub i: usize,
    pub whole: i32,
    pub opening: i32,
    pub plan: &'a Plan<'a>,
    pub by: Option<i32>,
    pub per: usize,
    /// Books to change to, the best first.
    pub others: Vec<usize>,
    pub goal: Value,
    pub export: Value,
    pub early: bool,
}
/// Where a word is first met, counted from one.
pub(super) fn first_section(t: &Term) -> Option<u32> {
    t.sections.first().map(|s| s.0 + 1)
}
pub(super) fn prepare(x: &Ctx, s: &Shelf, d: Study) -> Value {
    let e = &s.books[d.i];
    let p = d.plan;
    let mut b = Board::new("Prepare to read");
    books_menu(s, d.i, d.others.iter().copied(), &mut b);
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            d.whole != 98 || d.opening > 0 || d.by.is_some(),
        ),
    );
    let left = p.words.len();
    let last = p.curve.last().copied().unwrap_or(e.counted);
    let value = match (left, p.possible) {
        (0, true) => "Ready to read".into(),
        (_, true) => format!("{} left", plural(left, "word")),
        _ => format!("{} at most", pct(last.pct())),
    };
    b.put("top", json!({"cover":e.info.id,"value":value,"sub":format!("{} · Target {}%",e.info.title,d.whole)}));
    let target = f64::from(d.whole);
    if left > 0 {
        let n = p.curve.len();
        let step = n.div_ceil(90);
        let at = (0..n)
            .filter(|k| k % step == (n - 1) % step || *k == 0)
            .collect::<Vec<_>>();
        let (ticks, lo, hi) = percents(e.counted.pct().min(target), last.pct().max(target));
        let y = |v: f64| ((v - lo) / (hi - lo)).clamp(0., 1.);
        let along = |k: usize| k as f64 / (n - 1).max(1) as f64;
        let line = at
            .iter()
            .map(|&k| (along(k), Some(y(p.curve[k].pct()))))
            .collect::<Vec<_>>();
        let name = |k: usize| {
            if k == 0 {
                "Now".to_owned()
            } else {
                plural(k, "word")
            }
        };
        let mut xs = vec![json!({"at":0.,"label":"Now"})];
        if left > 2 {
            xs.push(json!({"at":along(left / 2),"label":name(left / 2)}))
        }
        xs.push(json!({"at":1.,"label":name(left)}));
        b.put("lines", json!({"ticks":ticks,"legend":true,"xs":xs,"series":[
            line_of("Projected coverage","accent",&line,json!({})),{"label":"Target","tone":"yellow","dash":true,"points":[[0.,y(target)],[1.,y(target)]]}],
            "stops":at.iter().map(|&k| json!({"x":along(k),"y":y(p.curve[k].pct()),"say":format!("{} · {}",name(k),pct(p.curve[k].pct()))})).collect::<Vec<_>>()}));
    } else {
        b.put("note", json!({"tone":"green","icon":"check","text":format!("You know {} of its words, which meets the target.",pct(e.counted.pct())),"button":read(&e.info.id)}));
    }
    if !p.possible {
        b.put("note", json!({"tone":"yellow","text":format!("Names are not studied, so {}% is out of reach. Choose a lower target.",d.whole),"button":below("Change", json!({}))}));
    }
    // A date fixes the pace. Without one the pace fixes the date.
    let (per, days) = match d.by {
        Some(by) => {
            let n = (by - x.today + 1).max(1) as usize;
            (left.div_ceil(n), n)
        }
        None => (d.per.min(left), left.div_ceil(d.per.max(1))),
    };
    let facts = vec![
        fact("Whole book", pct(e.counted.pct())),
        fact(
            "Opening",
            if e.complete {
                pct(e.counted.first())
            } else {
                "Not measured".into()
            },
        ),
        fact(
            "Target",
            if d.opening > 0 {
                format!("{}% · opening {}%", d.whole, d.opening)
            } else {
                format!("{:.1}%", target)
            },
        ),
    ];
    let pace = format!("{} a day", plural(per, "word"));
    if left > 0 {
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":pace,"button":d.goal}),
        );
        b.side(
            ("target", "Study plan"),
            pace,
            if days == 1 {
                "For one day".into()
            } else {
                format!("For the next {}", plural(days, "day"))
            },
            facts,
            d.goal,
            d.export,
        );
    } else {
        b.side(
            ("target", "Study plan"),
            "Nothing to study",
            "The target is reached",
            facts,
            read(&e.info.id),
            Value::Null,
        );
    }
    let mut words = p.words.iter().collect::<Vec<_>>();
    if d.early {
        words.sort_by_key(|(_, t)| first_section(t).unwrap_or(u32::MAX))
    }
    b.shelf(
        if d.early {
            "First words you meet"
        } else {
            "Most useful words"
        },
        below("See all", json!({})),
        words
            .into_iter()
            .take(LONG)
            .map(|(k, t)| {
                entry(
                    &t.shown,
                    k,
                    first_section(t).map_or("Place not recorded".into(), |n| {
                        format!("Chapter {n} · First appearance")
                    }),
                    plural(t.count as usize, "use"),
                    "lavender",
                )
            })
            .collect(),
        3,
    );
    b.links("Preparation", vec![
        tool("list", if d.early { "Most useful words first" } else { "Study in reading order" }, button("", json!({"study_order":if d.early {Value::Null} else {json!("First appearance")}}), false)),
        tool("books", "Read these books first", below("", json!({"others":true}))),
        link("cards", "Find relevant cards", "Mining"),
    ]);
    b.0
}

pub(super) struct Taught<'a> {
    pub i: usize,
    pub before: Counts,
    pub after: Counts,
    pub done: bool,
    /// None when contact was not recorded.
    pub met: Option<usize>,
    pub credited: usize,
    pub confirmed: usize,
    pub gains: &'a Set<&'a str>,
    /// Points gained in another book, and the book.
    pub helped: Vec<(f64, usize)>,
    pub others: Vec<usize>,
}
pub(super) fn transfer(s: &Shelf, d: Taught) -> Value {
    let e = &s.books[d.i];
    let mut b = Board::new("What this book taught me");
    books_menu(s, d.i, d.others.iter().copied(), &mut b);
    b.set("filters", button("Filters", json!({"more":true}), false));
    let all = d.credited + d.confirmed;
    b.put("top", json!({"cover":e.info.id,"value":plural(all,"word"),"sub":format!("Gained while reading {}",e.info.title)}));
    b.put("meters", json!({"items":[
        {"label":"At the start","value":format!("{} known",pct(d.before.pct())),"n":d.before.pct()/100.,"tone":"lavender"},
        {"label":if d.done {"At the finish"} else {"So far"},"value":format!("{} known",pct(d.after.pct())),"n":d.after.pct()/100.,"tone":"green"}]}));
    b.put(
        "pair",
        json!({"items":[
        fact("First met", d.met.map_or("–".into(), |n| count(n as u64))),
        fact("Credited", count(d.credited as u64)),
        fact("Confirmed", count(d.confirmed as u64))]}),
    );
    let mut reused = Set::new();
    let mut uses = 0;
    let each = d
        .helped
        .iter()
        .map(|(n, j)| {
            let o = &s.books[*j];
            let shared = d
                .gains
                .iter()
                .filter_map(|k| o.terms.get_key_value(*k))
                .collect::<Vec<_>>();
            let times = shared.iter().map(|t| t.1.count).sum::<u64>();
            reused.extend(shared.iter().map(|t| t.0.as_str()));
            uses += times;
            (*n, *j, shared.len(), times)
        })
        .collect::<Vec<_>>();
    let view = below(
        "View shared words",
        json!({"part":if d.confirmed>0 {"Confirmed"} else {"Credited by reading"}}),
    );
    let much = format!("{} reused", plural(reused.len(), "word"));
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":much,"button":view}),
    );
    b.side(
        ("books", "Transfer"),
        much,
        "Found in other books you own",
        vec![
            fact("Other books", each.len()),
            fact("Occurrences there", count(uses)),
            fact(
                "Most helped",
                each.first()
                    .map_or("–".into(), |e| cut(&s.books[e.1].info.title, 16)),
            ),
        ],
        if all > 0 { view } else { Value::Null },
        below("Show attribution rules", json!({})),
    );
    b.shelf("Books that benefited", below("See all", json!({})), each.iter().take(LONG).map(|(n, j, words, times)| { let o = &s.books[*j]; json!({
        "cover":o.info.id,"title":o.info.title,"plain":true,"sub":format!("{} · {}",plural(*words,"shared word"),plural(*times as usize,"occurrence")),
        "value":if *n < 0.05 {"+<0.1 pts".into()} else {points(*n)},"tone":"green","button":open(&o.info.id)}) }).collect(), 3);
    if each.is_empty() {
        b.put(
            "note",
            json!({"narrow":true,"text":"None of these words is in another analysed book yet."}),
        );
    }
    b.links(
        "More comparisons",
        vec![
            link("book", "Read again", "Rereads"),
            link("chart", "Learning by book", "Productive books"),
            link("books", "Prepare another book", "Prepare"),
        ],
    );
    b.0
}
/// Used by the goal pages too, so its wording stays in one place.
pub(super) fn library_goal(rule: Rule, now: usize, what: String) -> Value {
    goal::offer(
        "Set a Library goal",
        json!({"metric":"Accessible","scope":"language","books":[],"label":what,"rule":rule.text()}),
        now + 5,
        "Unlocked",
    )
}

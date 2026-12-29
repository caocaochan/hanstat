//! The vocabulary reports as pages. Each takes the sums its figures below are
//! made from: nothing is counted a second way here.
use super::{
    board::*,
    chars::{Rule, State},
    known::Known,
    reading::{
        self,
        boards::{below, change, line_of, mood, period, tool, upper, whole},
        passage,
    },
    shelf::{Shelf, Used},
    study::{OUTCOMES, Study, Track, fate},
    ui::{Ctx, plural},
    *,
};
use hanstat_stats::stats::format_int_commas as count;

fn share(n: usize, of: usize) -> f64 {
    n as f64 / of.max(1) as f64
}
fn percent(n: f64) -> String {
    // Never whole before it is.
    let p = n * 100.;
    if p > 99. && p < 100. {
        "99%".into()
    } else {
        format!("{p:.0}%")
    }
}
/// A word as a list item. The client adds its meaning from the dictionary.
pub(super) fn entry(shown: &str, key: &str, sub: String, value: String, tone: &str) -> Value {
    let mut row = json!({"title":shown,"gloss":shown,"sub":sub,"value":value,"tone":tone,"button":item("Word history".into(),key)});
    // The tile holds up to four characters: a word in Latin letters has none.
    if !shown
        .chars()
        .any(|c| c.is_alphabetic() && (c as u32) < 0x1100)
    {
        row["mark"] = shown.into();
    }
    row
}
fn filters(on: bool, b: &mut Board) {
    b.set("filters", button("Filters", json!({"more":true}), on));
}

/// What a source says about a word.
fn evidence(i: usize) -> &'static str {
    match i {
        0 => "Anki · Mature card",
        1 => "Anki · Young card",
        2 => "Marked known by you",
        3 => "Credited by a book you read",
        4 => "On one of your word lists",
        _ => "In a level you know",
    }
}
const BASIS: [(&str, &str); 3] = [
    ("Total", "All evidence sources"),
    ("Anki mature", "Mature in Anki only"),
    ("Since baseline", "Counted since the first record"),
];
/// The known words over a period and what moved them.
pub(super) fn growth(x: &Ctx, r: &Roll) -> Value {
    let mut b = Board::new("Word growth");
    let chars = x.v["unit"] == "Characters";
    let unit = if chars { "character" } else { "word" };
    let basis = BASIS
        .iter()
        .find(|b| b.0 == x.text("basis", ""))
        .unwrap_or(&BASIS[0]);
    let explore = vec![
        link("hourglass", "How well words stick", "Cohorts"),
        tool(
            "calendar",
            "Historical snapshots",
            below("Historical snapshots", json!({"list":"Adjustments"})),
        ),
        link("import", "Update Anki history", "Import"),
    ];
    let Some((&start, _)) = r.daily.first_key_value() else {
        b.put("top", json!({"value":"No history yet","sub":"Known words are recorded from the first vocabulary snapshot on"}));
        b.put("note", json!({"text":"Mark words as known, read with 夜读, or bring in your Anki reviews. Growth is drawn from the first day that was recorded.","button":to("Import reviews","Import")}));
        b.links("Explore", explore);
        return b.0;
    };
    period(x, start, &[7, 30, 90, 365, 36600], &mut b);
    filters(chars || basis.0 != "Total", &mut b);
    let (from, end) = x.span();
    let from = from.max(start);
    let total = |d: i32| {
        r.daily
            .range(..=d)
            .next_back()
            .map_or(0, |(_, a)| a.iter().sum::<i64>())
    };
    let since_base = basis.0 == "Since baseline";
    let base = if since_base { total(start) } else { 0 };
    let (opening, closing) = (total(from - 1), total(end));
    let net = closing - opening;
    let moves = r.moves.iter().filter(|m| m.day >= from).collect::<Vec<_>>();
    let [first, back, lost, bulk] = breakdown(&moves);
    let known = if basis.0 == "Anki mature" {
        "mature "
    } else {
        "known "
    };
    let delta_base = closing - base;
    b.put("top", json!({"value":if since_base {format!("{} since {}",change(delta_base as f64,0,&format!(" {unit}{}",if delta_base.abs()==1 {""} else {"s"})),dm(start))}
            else {format!("{} {known}{unit}{}",count(closing.max(0) as u64),if closing==1 {""} else {"s"})},
        "sub":if from <= start {format!("Recorded since {}",between(start,start,x.today))} else {format!("{} on {}",count(opening.max(0) as u64),between(from-1,from-1,x.today))},
        "right":change(net as f64,0,""),"tone":mood(net as f64,true)}));
    // The day before shows where the period began.
    let days = ui::days((from - 1).max(start), end);
    let values = days
        .iter()
        .map(|d| (total(*d) - base) as f64)
        .collect::<Vec<_>>();
    let (low, high) = values
        .iter()
        .fold((f64::MAX, f64::MIN), |a, v| (a.0.min(*v), a.1.max(*v)));
    let (ticks, lo, hi) = scale(low, high.max(low + 2.), 2);
    let at = |d: i32| f64::from(d - days[0]) / f64::from((end - days[0]).max(1));
    let line = days
        .iter()
        .zip(&values)
        .map(|(d, v)| (at(*d), Some((v - lo) / (hi - lo))))
        .collect::<Vec<_>>();
    b.put("lines", json!({"ticks":ticks,"series":[line_of("Known","accent",&line,json!({}))],"xs":dates_along(days[0],end,x.today),"high":64,
        "stops":days.iter().zip(&values).map(|(d,v)| json!({"x":at(*d),"y":(v-lo)/(hi-lo),"say":format!("{} · {} {unit}s",dm(*d),whole(*v)),
            "patch":{"day":d}})).collect::<Vec<_>>()}));
    let most = [first, back, lost, bulk]
        .iter()
        .map(|n| n.abs())
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let see = |label: &str, list: &str| below(label, json!({"list":list}));
    let flow = [
        ("New", first, "green", "First gains"),
        ("Recovered", back, "blue", "Recoveries"),
        ("Lost", lost, "red", "Losses"),
        ("Imported", bulk, "yellow", "Adjustments"),
    ];
    b.put("flow", json!({"items":flow.iter().map(|(label,n,tone,list)| json!({"label":label,"n":*n as f64/most,"value":change(*n as f64,0,""),"tone":if *n==0 {"muted"} else {tone},"button":see(label,list)})).collect::<Vec<_>>()}));
    let go = see(
        "See what changed",
        if first + back >= -lost {
            "First gains"
        } else {
            "Losses"
        },
    );
    let much = change(
        net as f64,
        0,
        &format!(" {unit}{}", if net.abs() == 1 { "" } else { "s" }),
    );
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":much,"button":go}),
    );
    let toned = |label: &str, n: i64, up: bool| {
        let mut f = fact(label, change(n as f64, 0, ""));
        f["tone"] = json!(if n == 0 {
            "muted"
        } else if up {
            "green"
        } else {
            "yellow"
        });
        f
    };
    let mut gone = toned("Lost", lost, true);
    gone["tone"] = json!(if lost == 0 { "muted" } else { "red" });
    b.side(
        ("chart", "Balance"),
        much,
        format!("{} · {}", between(from, end, x.today), basis.1),
        vec![
            toned("New and recovered", first + back, true),
            gone,
            toned("From imports", bulk, false),
        ],
        go,
        below("Change evidence rules", json!({})),
    );
    // Overlapping on purpose: a word can have several.
    let mut by = [0usize; 5];
    for parts in r.units.values() {
        let mut has = [false; 5];
        for i in parts.values().flatten().filter_map(|c| c.segment()) {
            has[i.saturating_sub(1)] = true
        }
        by.iter_mut()
            .zip(has)
            .for_each(|(n, h)| *n += usize::from(h));
    }
    let named = [
        ("cards", "Anki", "Anki"),
        ("check", "Marked known", "Manual"),
        ("books", "Reading history", "Reading"),
        ("list", "Word lists", "List"),
        ("layers", "Chosen levels", "Curriculum"),
    ];
    b.shelf("Sources of evidence", see("See all", "Known"), named.iter().zip(by).filter(|(_, n)| *n > 0).map(|((icon, name, filter), n)|
        json!({"icon":icon,"title":name,"sub":"Includes overlapping evidence","value":count(n as u64),"tone":"lavender",
            "button":below(name,json!({"list":"Known","filter":filter}))})).collect(), 3);
    b.links("Explore", explore);
    b.0
}

/// One dated thing that happened to a word.
pub(super) struct Mark {
    pub day: i32,
    pub at: i64,
    /// One of [`KINDS`].
    pub kind: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub sub: String,
    pub tone: &'static str,
    pub button: Value,
}
pub(super) const KINDS: [&str; 5] = [
    "All evidence",
    "Known or not",
    "Dictionary",
    "Reading",
    "Saved and cards",
];
#[derive(Default)]
pub(super) struct Met {
    pub n: usize,
    pub at: i64,
    pub day: i32,
    pub place: reading::Place,
}
#[derive(Default)]
pub(super) struct Story {
    pub word: String,
    pub shown: String,
    pub forms: Vec<String>,
    pub marks: Vec<Mark>,
    /// By book: how often it was met there, and where last.
    pub met: Map<String, Met>,
    /// The same for lookups.
    pub asked: Map<String, Met>,
    /// Distinct books where the word was met, looked up, saved, carded, or credited.
    pub books_seen: usize,
    pub lookups: usize,
    /// Undated aggregate lookup total from the reading tracker.
    pub aggregate: usize,
    /// Whether detailed encounter recording is currently enabled.
    pub detail_on: bool,
    pub saved: bool,
    pub note: i64,
}
impl Story {
    /// Walks the evidence of one word and notes when it became known or stopped.
    /// Mirrors `replay()`'s coalescing and `manual = Unknown` / `taken_back` rules.
    pub fn turns<'a>(&mut self, all: impl Iterator<Item = &'a Change>) -> (Option<usize>, i32) {
        let list: Vec<&'a Change> = all.collect();
        let mut parts = Map::<&str, &'a Change>::new();
        let (mut ever, mut mature, mut since) = (false, false, 0);
        let best_of = |parts: &Map<&str, &'a Change>| -> Option<usize> {
            parts
                .values()
                .filter_map(|s| {
                    let i = s.segment()?;
                    if i >= 2 && parts.get("manual").is_some_and(|x| x.status == "Unknown") {
                        return None;
                    }
                    if i == 3 && parts.contains_key("taken_back") {
                        return None;
                    }
                    Some(i)
                })
                .min()
        };
        for group in list.chunk_by(|a, b| (a.day, a.at) == (b.day, b.at)) {
            let old = best_of(&parts);
            let mut hidden = false;
            let mut last = group[0];
            for &x in group {
                last = x;
                if x.status == "Unknown" {
                    hidden = true;
                }
                if x.status.is_empty() {
                    parts.remove(x.source.as_str());
                } else {
                    parts.insert(&x.source, x);
                }
            }
            let new = best_of(&parts);
            if old == new {
                continue;
            }
            let x = last;
            since = x.day;
            let note = |s: &str| {
                if x.reason.is_empty() {
                    s.to_owned()
                } else {
                    format!("{s} · {}", x.reason)
                }
            };
            let (icon, title, sub, tone) = match new {
                None => (
                    "alert",
                    "No longer known",
                    note(
                        if hidden || parts.get("manual").is_some_and(|m| m.status == "Unknown") {
                            "Marked unknown by you"
                        } else {
                            "The evidence was withdrawn"
                        },
                    ),
                    "red",
                ),
                Some(i) if old.is_none() => (
                    "check",
                    if ever { "Known again" } else { "Became known" },
                    note(evidence(i)),
                    "green",
                ),
                Some(0) if !mature => ("cards", "Mature in Anki", note(evidence(0)), "green"),
                _ => continue,
            };
            ever = true;
            mature |= new == Some(0);
            self.marks.push(Mark {
                day: x.day,
                at: x.at,
                kind: KINDS[1],
                icon,
                title: title.into(),
                sub,
                tone,
                button: Value::Null,
            });
        }
        (best_of(&parts), since)
    }
}
/// The life of one word, newest first.
pub(super) fn history(
    x: &Ctx,
    mut s: Story,
    now: (Option<usize>, i32),
    k: &Known,
    shelf: Option<&Shelf>,
) -> Value {
    let mut b = Board::new("Word history");
    b.set("back", json!({"label":"Back","action":"back"}));
    let kind = KINDS
        .iter()
        .find(|k| **k == x.text("evidence", ""))
        .copied()
        .unwrap_or(KINDS[0]);
    b.set("period", json!({"label":kind,"menu":KINDS.map(|k| button(k,json!({"evidence":k,"page":0}),k==kind))}));
    let saved = json!({"label":"Open saved word","action":"saved","word":s.shown});
    let mut top = json!({"value":s.shown,"hanzi":true,"note":"","gloss":s.shown});
    if s.saved {
        top["badge"] = saved.clone();
        top["badge"]["icon"] = json!("bookmark");
        top["badge"]["on"] = json!(true)
    }
    b.put("top", top);
    s.marks.sort_by_key(|m| (m.day, m.at));
    // Each thing once, at its latest, and always where it began.
    let met = s
        .marks
        .iter()
        .filter(|m| m.kind == KINDS[3])
        .min_by_key(|m| (m.day, m.at))
        .map(|m| m.at);
    let mut seen = Set::new();
    let mut list = s
        .marks
        .iter()
        .rev()
        .filter(|m| kind == KINDS[0] || m.kind == kind)
        .filter(|m| {
            kind != KINDS[0]
                || Some(m.at) == met && m.kind == KINDS[3]
                || m.kind != KINDS[3] && seen.insert(m.title.as_str())
        })
        .collect::<Vec<_>>();
    if kind == KINDS[0] && list.len() < 4 {
        // Room for the latest repeats.
        let rest = s
            .marks
            .iter()
            .rev()
            .filter(|m| !list.iter().any(|l| std::ptr::eq(*l, *m)))
            .take(4 - list.len())
            .collect::<Vec<_>>();
        list.extend(rest);
        list.sort_by_key(|m| std::cmp::Reverse((m.day, m.at)));
    }
    if kind == KINDS[0] && list.len() > 4 {
        let first = list
            .iter()
            .position(|m| m.kind == KINDS[3])
            .map(|i| list.remove(i));
        list.truncate(if first.is_some() { 3 } else { 4 });
        list.extend(first);
        list.sort_by_key(|m| std::cmp::Reverse((m.day, m.at)));
    }
    list.truncate(6);
    if list.is_empty() {
        b.put("note", json!({"text":if kind==KINDS[0] {"Nothing dated is recorded for this word yet."} else {"Nothing of this kind is recorded."}}));
    } else {
        b.put("rows", json!({"chain":true,"rows":list.iter().map(|m| json!({"icon":m.icon,"plain":true,"title":m.title,"sub":m.sub,"tone":m.tone,
            "value":between(m.day,m.day,x.today),"button":m.button})).collect::<Vec<_>>()}));
    }
    let name = match now.0 {
        Some(_) => "Known",
        None if k.learning(&s.word) => "Learning",
        None => "Not known",
    };
    let sub = match now.0 {
        Some(i) => format!(
            "{} since {}",
            [
                "Anki · Mature",
                "Anki · Young",
                "Marked by you",
                "Credited by a book",
                "On a word list",
                "In a chosen level"
            ][i.min(5)],
            between(now.1, now.1, x.today)
        ),
        None if now.1 > 0 => format!("No longer known since {}", between(now.1, now.1, x.today)),
        None if k.learning(&s.word) => "You are learning it in Anki".into(),
        None => "Nothing recorded says you know it".into(),
    };
    let find = if s.note != 0 {
        json!({"label":"Find note in Anki","action":"note","note":s.note})
    } else {
        below("Change its status", json!({}))
    };
    // Without recorded pages, lookups still say where it stood.
    let (from, unit) = if s.met.is_empty() {
        (&s.asked, "lookup")
    } else {
        (&s.met, "time")
    };
    let last = from
        .iter()
        .max_by_key(|b| b.1.at)
        .map(|b| (b.0.clone(), b.1.place));
    let keep = |label| {
        last.as_ref()
            .map(|(id, p)| reading::words::example(&s.shown, id, *p, label))
    };
    // A word that is not saved has no entry to open.
    let (main, other) = if s.saved {
        (saved, find)
    } else if let Some(keep) = keep("Save with this sentence") {
        (keep, find)
    } else {
        (find, Value::Null)
    };
    if !from.is_empty() {
        b.put("foot", json!({"narrow":true,"title":"","sub":format!("{name}{}",if now.1>0 {format!(" · {}",dm(now.1))} else {String::new()}),"button":main}));
    }
    let enc_total: u64 = s.met.values().map(|m| m.n as u64).sum();
    let enc_text = if enc_total == 0 && !s.detail_on {
        "Not recorded".into()
    } else {
        count(enc_total)
    };
    let book_total = s
        .books_seen
        .max(s.met.keys().chain(s.asked.keys()).collect::<Set<_>>().len());
    b.side(
        ("check", "Current evidence"),
        name,
        sub,
        vec![
            fact("Encounters", enc_text),
            fact("Lookups", count(s.lookups.max(s.aggregate) as u64)),
            fact("Books", book_total),
        ],
        main,
        other,
    );
    let mut books = from.iter().collect::<Vec<_>>();
    books.sort_by_key(|b| std::cmp::Reverse((b.1.n, b.1.at)));
    let see_kind = if s.met.is_empty() { KINDS[2] } else { KINDS[3] };
    b.shelf("Where you met it", below("See all", json!({"evidence":see_kind})), books.iter().take(LONG).map(|(id, m)|
        json!({"cover":id,"plain":true,"title":shelf.and_then(|s| s.find(id).map(|i| s.books[i].info.title.as_str())).unwrap_or("Removed book"),
            "sub":format!("Chapter {} · {}",m.place.0+1,between(m.day,m.day,x.today)),"value":plural(m.n,unit),"tone":"lavender","button":passage(id,m.place)})).collect(), 3);
    let mut more = vec![];
    if let Some((id, p)) = &last {
        more.push(tool("book", "Read in context", passage(id, *p)));
        if let Some(keep) = keep("Use as example").filter(|_| s.saved) {
            more.push(tool("pencil", "Change saved example", keep))
        }
    }
    more.push(tool(
        "info",
        if s.forms.len() > 1 {
            "Show original forms"
        } else {
            "Every record"
        },
        below("Every record", json!({"evidence":KINDS[0]})),
    ));
    b.links("More actions", more);
    b.0
}

const AGES: [i32; 3] = [7, 30, 90];
/// Words by the month their study began, and what became of them.
pub(super) fn retention(x: &Ctx, s: &Study) -> Value {
    let mut b = Board::new("How well words stick");
    let cards = x.v["scope"] == "Cards";
    let outcome = OUTCOMES
        .iter()
        .find(|o| **o == x.text("outcome", ""))
        .unwrap_or(&OUTCOMES[0]);
    let said = |o: &str| match o {
        "Learning" => "still learning".to_owned(),
        "Lapsed" => "lapsed after maturity".into(),
        o => o.to_lowercase(),
    };
    b.set("period", json!({"label":outcome,"menu":OUTCOMES.map(|o| button(o,json!({"outcome":o,"page":0}),o==*outcome))}));
    filters(
        cards || !x.text("deck", "").is_empty() || !x.text("source", "").is_empty(),
        &mut b,
    );
    b.0["filters"]["groups"] = json!([s.collections(x.v), s.deck_choice(x.v)]);
    let mut months = Map::<String, (Vec<&Track>, usize)>::new();
    for t in s.tracks(cards) {
        let m = months.entry(date(t.points[0].0)[..7].into()).or_default();
        if t.partial { m.1 += 1 } else { m.0.push(t) }
    }
    months.retain(|_, (full, _)| !full.is_empty());
    let unit = if cards { "card" } else { "word" };
    let units = json!([
        button("Words", json!({"scope":"Words","page":0}), !cards),
        button("Cards", json!({"scope":"Cards","page":0}), cards)
    ]);
    if months.is_empty() {
        b.put("top", json!({"value":"No reviews to follow","sub":"Words grouped by the month you began to study them"}));
        b.put("note", json!({"text":"This page needs your Anki review history. It is only read, never changed.","button":to("Import reviews","Import")}));
        b.links(
            "Outcomes",
            vec![
                link("chart", "Word growth", "Vocabulary"),
                link("import", "Import reviews", "Import"),
            ],
        );
        return b.0;
    }
    type Cell<'a> = (Vec<&'a Track>, usize);
    let sum = |group: &[&Track], age: i32| -> Option<(Vec<usize>, usize)> {
        let old = group
            .iter()
            .enumerate()
            .filter(|(_, t)| t.points[0].0 + age <= x.end.min(t.until))
            .collect::<Vec<_>>();
        (!old.is_empty()).then(|| {
            (
                old.iter()
                    .filter(|(_, t)| fate(t, age, outcome))
                    .map(|(i, _)| *i)
                    .collect(),
                old.len(),
            )
        })
    };
    let names = months.keys().cloned().collect::<Vec<_>>();
    // The month asked for, or the latest that is a month old.
    let asked = x.text("month", "");
    let age = x.num("age", 30);
    let (month, age) = if months.contains_key(asked) && AGES.contains(&age) {
        (asked.to_owned(), age)
    } else {
        [30, 7]
            .iter()
            .find_map(|a| {
                names
                    .iter()
                    .rev()
                    .find(|m| sum(&months[*m].0, *a).is_some())
                    .map(|m| (m.clone(), *a))
            })
            .unwrap_or_else(|| (names[names.len() - 1].clone(), 7))
    };
    let place = names.iter().position(|m| *m == month).unwrap_or(0);
    let rows = 4;
    let last = (place + 2).max(rows).min(names.len());
    let title = |m: &str, long: bool| {
        let n = m[5..].parse::<usize>().unwrap_or(1);
        let name = if long {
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
            ][n - 1]
        } else {
            MONTH_NAMES[n - 1]
        };
        if m[..4] == date(x.today)[..4] {
            name.to_owned()
        } else {
            format!("{name} {}", &m[..4])
        }
    };
    let (group, partial) = &months[&month];
    let here: Option<Cell> =
        sum(group, age).map(|(v, n)| (v.iter().map(|i| group[*i]).collect(), n));
    let (hits, of) = here.as_ref().map_or((0, 0), |h| (h.0.len(), h.1));
    let when = title(&month, true);
    let value = if of == 0 {
        "Too soon to measure".to_owned()
    } else {
        format!("{} {}", percent(share(hits, of)), said(outcome))
    };
    b.put("top", json!({"value":value,"sub":if of==0 {format!("{when} · {age} days")} else {format!("{} of {} after {age} days · {when}",count(hits as u64),plural(of,unit))}}));
    b.put("cells", json!({"cols":["Started","7 days","30 days","90 days"],"rows":names[last.saturating_sub(rows)..last].iter().map(|m| json!({
        "label":title(m,false),"cells":AGES.map(|a| {
            let c = sum(&months[m].0, a);
            json!({"text":c.as_ref().map_or("—".into(),|c| percent(share(c.0.len(),c.1))),"n":c.as_ref().map(|c| share(c.0.len(),c.1)),"on":*m==month&&a==age,
                "say":format!("{} · {a} days · {}",title(m,true),c.map_or("too soon to measure".into(),|c| format!("{} of {} {}",c.0.len(),c.1,said(outcome)))),
                "patch":{"month":m,"age":a,"page":0}})
        })})).collect::<Vec<_>>()}));
    b.put(
        "foot",
        json!({"bare":true,"sub":"—  Too soon to measure","choice":units}),
    );
    let pick = json!({"month":month,"age":age});
    let view = if hits > 0 {
        below(&format!("View {}", plural(hits, unit)), pick.clone())
    } else {
        Value::Null
    };
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":format!("{when} · {age} days"),"button":view}),
    );
    b.side(
        ("cards", &format!("{when} · {age} days")),
        if of == 0 {
            "–".into()
        } else {
            format!("{} of {}", count(hits as u64), count(of as u64))
        },
        upper(&format!("{} after {age} days", said(outcome))),
        vec![
            fact("Started that month", count((group.len() + partial) as u64)),
            fact("Incomplete starts", count(*partial as u64)),
            fact(
                if cards {
                    "Eligible cards"
                } else {
                    "Eligible words"
                },
                count(of as u64),
            ),
        ],
        view,
        below("How we count", json!({})),
    );
    let end = match *outcome {
        "Learning" => ("Learning", "yellow"),
        "Lapsed" => ("Lapsed", "red"),
        "Recovered" => ("Recovered", "blue"),
        _ => ("Mature", "green"),
    };
    b.shelf(
        if cards {
            "Selected cards"
        } else {
            "Selected words"
        },
        below("See all", pick),
        here.into_iter()
            .flat_map(|h| h.0)
            .take(LONG)
            .map(|t| {
                entry(
                    &t.word,
                    &t.word,
                    format!("First studied {}", dm(t.points[0].0)),
                    end.0.into(),
                    end.1,
                )
            })
            .collect(),
        3,
    );
    let icon = |o: &str| match o {
        "Still mature" | "Ever mature" => "check",
        "Recovered" => "repeat",
        "Lapsed" => "alert",
        _ => "book",
    };
    b.links(
        "Outcomes",
        OUTCOMES
            .iter()
            .filter(|o| *o != outcome)
            .map(|o| {
                tool(
                    icon(o),
                    &upper(&said(o)),
                    button(o, json!({"outcome":o,"page":0}), false),
                )
            })
            .collect(),
    );
    b.0
}

/// One character of the grid.
pub(super) struct Glyph {
    pub c: char,
    pub shown: char,
    pub n: u64,
    pub state: State,
}
/// The words behind the chosen character.
/// Examples worth looking up for one character.
pub(super) const ENOUGH: usize = LONG;
/// Characters shown in the board's tile preview.
pub(super) const TILES: usize = 120;
pub(super) struct Behind<'a> {
    pub words: Vec<&'a str>,
    pub known: usize,
    pub alone: bool,
}
const ORDERS: [&str; 3] = [
    "Most used first",
    "Least familiar first",
    "Most familiar first",
];
#[allow(clippy::too_many_arguments)]
pub(super) fn characters(
    x: &Ctx,
    s: &Shelf,
    k: &Known,
    rule: Rule,
    why: &str,
    good: usize,
    list: &[&Glyph],
    chosen: usize,
    behind: Behind,
    goal: Value,
) -> Result<Value> {
    let name = if x.l == hanstat_reading_core::lang::Lang::Ja {
        "Kanji"
    } else {
        "Hanzi"
    };
    let mut b = Board::new(name);
    let order = ORDERS
        .iter()
        .find(|o| **o == x.text("chars_order", ""))
        .unwrap_or(&ORDERS[0]);
    b.set("period", json!({"label":order,"menu":ORDERS.map(|o| button(o,json!({"chars_order":o,"sel":null}),o==*order))}));
    filters(
        !rule.usual() || x.num("chars_top", 0) > 0 || !x.text("chars_state", "").is_empty(),
        &mut b,
    );
    b.put("top", json!({"value":format!("{} {name}",count(good as u64)),"sub":if rule.usual() {"Studied alone or inferred from known words"} else {why}}));
    let u = s.used();
    if list.is_empty() {
        b.put(
            "note",
            json!({"text":"No character fits. Add books or known words, or change the filters."}),
        );
        b.links(
            "Change order",
            vec![
                link("chart", "Word growth", "Vocabulary"),
                tool("target", "Set a character goal", goal),
            ],
        );
        return Ok(b.0);
    }
    let tone = |s: State| match s {
        State::Alone => "green",
        State::Inferred => "lavender",
        _ => "",
    };
    let named = |s: State| match s {
        State::Alone => "Studied",
        State::Inferred => "Inferred",
        State::Weak => "One word only",
        State::Met => "Met",
        State::New => "Not met",
    };
    // Always start at the first character so tapping a tile never shifts earlier rows out of reach.
    b.put("tiles", json!({"items":list.iter().take(TILES).map(|g| json!({"mark":g.shown.to_string(),"tone":tone(g.state),"on":g.c==list[chosen].c,
        "say":format!("{} · {} · {}",g.shown,named(g.state).to_lowercase(),if g.n>0 {plural(g.n as usize,"time")} else {"not in your Library".into()}),
        "patch":{"sel":g.c.to_string()}})).collect::<Vec<_>>()}));
    b.put("legend", json!({"items":[{"label":"Studied","tone":"green"},{"label":"Inferred","tone":"lavender"},
        {"label":"All 5 states","tone":"none","button":below("All 5 states",json!({"chars_state":""}))}]}));
    let g = list[chosen];
    let mut recent: Option<i32> = None;
    let mut stmt =
        x.c.prepare("SELECT max(day) FROM encounters WHERE lang=? AND word=? AND day<=?")?;
    let own = g.c.to_string();
    for w in behind.words.iter().take(40).copied().chain([own.as_str()]) {
        let form = u.words.get(w).map_or(w, |e| &*e.shown);
        for w in Set::from([w, form]) {
            recent = recent.max(stmt.query_row(params![x.lang, w, x.today], |r| r.get(0))?)
        }
    }
    let see = button(
        "See all examples",
        json!({"open":format!("char:{}",g.shown),"page":0}),
        false,
    );
    let value = match behind.known {
        0 if g.state == State::Alone => "Studied alone".into(),
        1 if g.state == State::Inferred => "1 word + standalone credit".into(),
        n => plural(n, "known word"),
    };
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":value,"button":see}),
    );
    b.side(
        ("book", &format!("{} · {}", g.shown, named(g.state))),
        value,
        match g.state {
            State::Alone => "Studied as an entry of its own",
            State::Inferred => "Evidence from two or more words",
            State::Weak => "Evidence from one word only",
            State::Met => "Met, but in no word you know",
            State::New => "Not met yet",
        },
        vec![
            fact("Times in your books", count(g.n)),
            fact("Reviewed alone", if behind.alone { "Yes" } else { "No" }),
            fact(
                "Most recent",
                recent.map_or("–".into(), |d| between(d, d, x.today)),
            ),
        ],
        see.clone(),
        below("View evidence key", json!({})),
    );
    let mut items = vec![];
    for w in behind.words.iter().take(LONG) {
        let e = u.words.get(*w);
        let sub = match chars::passage(x, u, k, w)? {
            Some((id, _)) => s
                .find(&id)
                .map_or("Removed book".into(), |i| s.books[i].info.title.clone()),
            None => e.map_or("Not in your Library".into(), |e| {
                format!("{} in your Library", plural(e.count as usize, "time"))
            }),
        };
        let (v, t) = if k.now(w).is_some() {
            ("Known", "lavender")
        } else if k.learning(w) {
            ("Learning", "yellow")
        } else {
            ("Not known", "muted")
        };
        items.push(entry(e.map_or(*w, |e| &e.shown), w, sub, v.into(), t))
    }
    b.shelf(
        &format!(
            "Examples with {}",
            if name == "Kanji" {
                "this kanji"
            } else {
                "this Hanzi"
            }
        ),
        {
            let mut a = see.clone();
            a["label"] = json!("See all");
            a
        },
        items,
        3,
    );
    let icon = |o: &str| match o {
        "Least familiar first" => "bars",
        "Most used first" => "chart",
        _ => "star",
    };
    let mut more = ORDERS
        .iter()
        .filter(|o| *o != order)
        .map(|o| {
            tool(
                icon(o),
                o,
                button(o, json!({"chars_order":o,"sel":null}), false),
            )
        })
        .collect::<Vec<_>>();
    more.push(tool("target", "Set a character goal", goal));
    b.links("Change order", more);
    Ok(b.0)
}
/// A page about one part of a report, above its list.
pub(super) fn part(
    title: &str,
    value: String,
    sub: String,
    right: Option<String>,
    facts: Vec<Value>,
    hanzi: bool,
) -> Value {
    let mut b = Board::new(title);
    b.set(
        "back",
        button(
            "Back",
            json!({"open":"","page":0,"undo":null,"confirm":null}),
            false,
        ),
    );
    let mut top = json!({"value":value,"sub":upper(&sub),"tone":"accent"});
    if hanzi {
        top["hanzi"] = json!(true)
    }
    if let Some(r) = right {
        top["right"] = json!(r)
    }
    b.put("top", top);
    if !facts.is_empty() {
        b.put("facts", json!({"facts":facts}));
    }
    b.set("rows", json!(true));
    b.0
}

/// Known, learning and missing entries.
pub(super) type Tally = [usize; 3];
fn has(n: &Tally) -> f64 {
    share(n[0], n.iter().sum())
}
/// A list by level. `up` counts everything through a level.
pub(super) struct Lists<'a> {
    pub edition: &'a str,
    pub menu: Vec<Value>,
    pub up: bool,
    pub custom: bool,
    /// Level, name, tally.
    pub levels: Vec<(u8, String, Tally)>,
    /// Missing words of the chosen level, most used first: shown, key, level, uses, books.
    pub missing: Vec<(String, String, String, u64, u32)>,
    pub at: usize,
    pub goal: Value,
    pub export: Value,
}
/// The level to look at: the first one that is not nearly known.
pub(super) fn level_now(levels: &[(u8, Tally)], asked: i32) -> usize {
    levels
        .iter()
        .position(|l| i32::from(l.0) == asked)
        .or_else(|| levels.iter().position(|l| has(&l.1) < 0.9))
        .unwrap_or(levels.len().saturating_sub(1))
}
pub(super) fn levels(d: Lists) -> Value {
    let mut b = Board::new("Word lists");
    b.set("period", json!({"label":d.edition,"menu":d.menu}));
    filters(d.custom, &mut b);
    let (level, name, n) = &d.levels[d.at];
    let all = n.iter().sum::<usize>();
    let through = if d.up {
        format!("Through {}", lower(name.rsplit('–').next().unwrap_or(name)))
    } else {
        name.clone()
    };
    b.put("top", json!({"value":format!("{} of {}",count(n[0] as u64),count(all as u64)),"sub":format!("Known {} · {}",lower_first(&through),percent(has(n)))}));
    b.put("legend", json!({"items":[{"label":"Known","tone":"accent"},{"label":"Learning","tone":"yellow"},{"label":"Missing","tone":"none"}]}));
    // Three levels fit. The chosen one is among them, with those before it.
    let few = 3;
    let last = (d.at + 1).max(few).min(d.levels.len());
    b.put("meters", json!({"from":last.saturating_sub(few),"few":few,"items":d.levels.iter().map(|(l, name, n)| {
        let all = n.iter().sum::<usize>();
        json!({"label":name,"value":format!("{} / {}",count(n[0] as u64),count(all as u64)),"n":has(n),"also":share(n[1],all),"on":l==level,
            "say":format!("{name} · {} known · {} learning · {} missing",n[0],n[1],n[2]),"button":button(name,json!({"lv":l}),l==level)})
    }).collect::<Vec<_>>()}));
    if d.levels.len() > few {
        b.put("foot", json!({"bare":true,"sub":"","button":below(&format!("All {} levels",d.levels.len()),json!({}))}));
    }
    let list = |label: String, sort: &str| {
        button(
            &label,
            json!({"open":format!("level:{level}"),"level_part":levels::PARTS[2],"level_sort":sort,"page":0}),
            false,
        )
    };
    let used = "Most used in your Library";
    let see = if n[2] > 0 {
        list(
            format!(
                "See {} missing word{}",
                count(n[2] as u64),
                if n[2] == 1 { "" } else { "s" }
            ),
            used,
        )
    } else {
        Value::Null
    };
    b.put("foot", json!({"narrow":true,"title":"","sub":format!("{} complete",percent(has(n))),"button":list("View missing words".into(),used)}));
    let mut learning = fact("Learning", count(n[1] as u64));
    if n[1] > 0 {
        learning["tone"] = json!("yellow")
    }
    b.side(
        ("list", &through),
        format!("{} complete", percent(has(n))),
        d.edition,
        vec![
            fact("Known", count(n[0] as u64)),
            learning,
            fact("Missing", count(n[2] as u64)),
        ],
        see,
        d.goal,
    );
    b.shelf(
        "Most used missing words",
        list("See all".into(), used),
        d.missing
            .into_iter()
            .map(|(shown, key, level, n, books)| {
                entry(
                    &shown,
                    &key,
                    format!(
                        "{level} · {}",
                        if books > 0 {
                            plural(books as usize, "book")
                        } else {
                            "not in your books".into()
                        }
                    ),
                    uses(n),
                    "lavender",
                )
            })
            .collect(),
        3,
    );
    b.links(
        "Options",
        vec![
            tool(
                "bars",
                if d.up {
                    "Single level"
                } else {
                    "Up to each level"
                },
                button("", json!({"cumulative":!d.up}), false),
            ),
            tool(
                "book",
                "Most used in my Library",
                list("Most used in my Library".into(), used),
            ),
            tool("download", "Export selection", d.export),
        ],
    );
    b.0
}
/// `Levels 1–4` reads as `level 4` once it is about reaching it.
fn lower(last: &str) -> String {
    match last.trim_start_matches("Level ").parse::<u8>() {
        Ok(n) => format!("level {n}"),
        _ => last.to_owned(),
    }
}
/// How often a missing word is used, if at all.
fn uses(n: u64) -> String {
    if n == 0 {
        "–".into()
    } else {
        plural(n as usize, "use")
    }
}
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        // "HSK" and "N5" keep their capitals.
        Some(f) if c.clone().next().is_some_and(char::is_lowercase) => {
            f.to_lowercase().collect::<String>() + c.as_str()
        }
        _ => s.to_owned(),
    }
}

/// One range of ranks.
pub(super) struct Part {
    pub range: (u32, u32),
    pub n: Tally,
    /// Running words in the Library, and the known ones of them.
    pub tokens: u64,
    pub known: u64,
    /// Known entries on the day it is compared with.
    pub then: Option<usize>,
}
pub(super) struct Common<'a> {
    pub source: &'a str,
    pub menu: Vec<Value>,
    pub custom: bool,
    pub parts: Vec<Part>,
    pub at: usize,
    pub since: Option<i32>,
    /// Shown, key, rank, uses, books.
    pub missing: Vec<(String, String, u32, u64, u32)>,
    pub ranked: bool,
}
pub(super) fn ranks_of(r: (u32, u32)) -> String {
    format!("{}–{}", count(r.0.into()), count(r.1.into()))
}
pub(super) fn common(x: &Ctx, d: Common) -> Value {
    let mut b = Board::new("Common words");
    b.set(
        "period",
        json!({"label":d.source.chars().take(24).collect::<String>(),"menu":d.menu}),
    );
    filters(d.custom, &mut b);
    let p = &d.parts[d.at];
    let name = ranks_of(p.range);
    let text = |p: &Part| (p.tokens > 0).then_some(p.known as f64 / p.tokens as f64);
    b.put("top", json!({"value":format!("{} of entries",percent(has(&p.n))),
        "sub":if p.range.0==1 {format!("Known in the top {} words",count(p.range.1.into()))} else {format!("Known in ranks {name}")}}));
    b.put("legend", json!({"items":[{"label":"Entries known","tone":"accent"},{"label":"Text covered","tone":"blue"}]}));
    b.put("twin", json!({"rows":d.parts.iter().enumerate().map(|(i,p)| json!({"label":ranks_of(p.range),"on":i==d.at,"patch":{"rk":format!("{}-{}",p.range.0,p.range.1)},
        "bars":[{"n":has(&p.n),"value":percent(has(&p.n)),"tone":"accent"},{"n":text(p).unwrap_or(0.),"value":text(p).map_or("–".into(),percent),"tone":"blue"}],
        "say":format!("Ranks {} · {} of {} known · {}",ranks_of(p.range),p.n[0],plural(p.n.iter().sum(),"word"),text(p).map_or("not used in your Library".into(),|n| format!("{} of their uses",percent(n))))})).collect::<Vec<_>>()}));
    let sort = if d.ranked {
        "By rank"
    } else {
        "Most used in your Library"
    };
    let list = |label: String| {
        button(
            &label,
            json!({"open":format!("band:{}-{}",p.range.0,p.range.1),"band_part":levels::PARTS[2],"band_sort":sort,"page":0}),
            false,
        )
    };
    let see = if p.n[2] > 0 {
        list(format!(
            "See {} missing word{}",
            count(p.n[2] as u64),
            if p.n[2] == 1 { "" } else { "s" }
        ))
    } else {
        Value::Null
    };
    b.put("foot", json!({"narrow":true,"title":"","sub":format!("{} known",count(p.n[0] as u64)),"button":list("View missing words".into())}));
    let mut facts = vec![
        fact("Learning", count(p.n[1] as u64)),
        fact("Missing", count(p.n[2] as u64)),
    ];
    if let (Some(then), Some(day)) = (p.then, d.since) {
        let n = p.n[0] as f64 - then as f64;
        let mut f = fact(
            &format!("Change since {}", between(day, day, x.today)),
            change(n, 0, ""),
        );
        f["tone"] = json!(mood(n, true));
        facts.push(f)
    }
    b.side(
        ("chart", &format!("Ranks {name}")),
        format!("{} known", count(p.n[0] as u64)),
        text(p).map_or("None of them is in your Library".into(), |n| {
            format!("{} of occurrences within this band", percent(n))
        }),
        facts,
        see,
        below("Change frequency list", json!({})),
    );
    b.shelf(
        "Missing entries",
        list("See all".into()),
        d.missing
            .into_iter()
            .map(|(shown, key, rank, n, books)| {
                entry(
                    &shown,
                    &key,
                    format!(
                        "Rank {} · {}",
                        count(rank.into()),
                        if books > 0 {
                            plural(books as usize, "book")
                        } else {
                            "not in your books".into()
                        }
                    ),
                    uses(n),
                    "lavender",
                )
            })
            .collect(),
        3,
    );
    b.links(
        "Sort and compare",
        vec![
            tool(
                "calendar",
                "Choose comparison date",
                below("Choose comparison date", json!({})),
            ),
            if d.ranked {
                tool(
                    "books",
                    "Most used in my Library",
                    button("", json!({"band_sort":"Most used in your Library"}), false),
                )
            } else {
                tool(
                    "list",
                    "Order by rank",
                    button("", json!({"band_sort":"By rank"}), false),
                )
            },
            link("layers", "Word lists by level", "Levels"),
        ],
    );
    b.0
}
/// Before a list is chosen.
pub(super) fn no_ranks(add: &[Value]) -> Value {
    let mut b = Board::new("Common words");
    b.put(
        "top",
        json!({"value":"Choose a frequency list","sub":"How much of the commonest words you know"}),
    );
    b.put("note", json!({"text":"This language has no bundled list. Count the books in your Library, or import a file with one word per line and an optional rank or count."}));
    let mut add = add.to_vec();
    add.sort_by_key(|b| b["send"]["do"] != "ranks_library");
    if let Some(b) = add.first_mut() {
        b["primary"] = json!(true)
    }
    b.put("buttons", json!({"buttons":add}));
    b.links(
        "Sort and compare",
        vec![
            link("layers", "Word lists by level", "Levels"),
            link("chart", "Word growth", "Vocabulary"),
        ],
    );
    b.0
}
/// How an entry is written in the books, and how often.
pub(super) fn use_of(u: &Used, keys: &[String]) -> (Option<String>, u64, u32) {
    keys.iter()
        .filter_map(|k| u.words.get(k.as_str()))
        .fold((None, 0, 0), |a, e| {
            (
                a.0.or(Some(e.shown.to_string())),
                a.1 + e.count,
                a.2.max(e.books),
            )
        })
}

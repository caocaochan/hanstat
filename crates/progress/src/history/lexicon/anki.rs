//! The Anki pages: where the review history comes from, what was reviewed, and
//! what became of the words sent to Anki. Every figure is one the rows below use.
use super::{
    board::*,
    reading::boards::{below, period, tool},
    ui::*,
    *,
};
use hanstat_stats::stats::format_int_commas as count;
use reviews::Batch;

/// A moment the client writes in its own time zone, as `09:00`.
pub(super) fn clock(ms: i64) -> String {
    format!("{{t:{ms}}}")
}
/// What a reader calls a collection: its decks, not its identity.
pub(super) fn name(b: &Batch) -> String {
    if let Some(n) = b.source_name.as_deref().filter(|s| !s.trim().is_empty()) {
        return n.to_owned();
    }
    let tops = b
        .cards
        .iter()
        .map(|c| c.deck.split("::").next().unwrap_or_default())
        .collect::<Set<_>>();
    let mut size = tops
        .into_iter()
        .map(|t| {
            (
                b.cards
                    .iter()
                    .filter(|c| c.deck.split("::").next() == Some(t))
                    .count(),
                t,
            )
        })
        .collect::<Vec<_>>();
    size.sort_by_key(|d| std::cmp::Reverse(d.0));
    match size.as_slice() {
        [] => "Empty collection".into(),
        [(_, d)] => (*d).to_owned(),
        [(_, d), rest @ ..] => format!("{d} and {} more", rest.len()),
    }
}
/// `Today at 09:00`, or the day alone.
fn at(ms: i64, day: i32, today: i32) -> String {
    match day {
        d if d == today => format!("Today, {}", clock(ms)),
        d => format!("{}, {}", between(d, d, today), clock(ms)),
    }
}
fn acts(label: &str, action: &str, source: &str) -> Value {
    json!({"label":label,"action":action,"patch":{"source":source}})
}
/// `chosen` is the collection the page is about, `preview` a batch that waits
/// for a yes or no.
pub(super) fn data(
    x: &Ctx,
    s: &Study,
    chosen: Option<&str>,
    preview: &Value,
    paused: bool,
) -> Value {
    let mut b = Board::new("Review data");
    let source = x.text("source", "");
    let mut menu = vec![button(
        "All collections",
        json!({"source":"","deck":"","page":0}),
        source.is_empty(),
    )];
    menu.extend(s.sources.iter().map(|(id, a)| {
        button(
            name(&a.batch),
            json!({"source":id,"deck":"","page":0}),
            id == source,
        )
    }));
    let label = s
        .sources
        .get(source)
        .map_or("All collections".into(), |a| name(&a.batch));
    b.set("period", json!({"label":label,"menu":menu}));
    let scan = action(
        if paused {
            "Resume Anki scan"
        } else {
            "Scan Anki"
        },
        "scan",
    );
    let read = action("Open Progress file", "read");
    let requirements = tool("info", "Source requirements", below("", json!({})));
    if !preview.is_null() {
        let n = |k: &str| count(preview[k].as_u64().unwrap_or(0));
        let day = |k: &str| preview[k].as_i64().map(|d| d as i32);
        let decks = items(&preview["decks"]);
        b.put("top", json!({"title":"Check this import","value":format!("{} reviews",n("reviews")),"sub":match (day("first"),day("last")) {
            (Some(a),Some(z)) => between(a,z,x.today), _ => "No reviews yet".into() }}));
        b.put("facts", json!({"facts":[fact("Cards",n("cards")),fact("Notes",n("notes")),fact("Mapped words",n("words")),fact("Suspended cards",n("suspended")),
            fact("Decks",decks.iter().take(3).filter_map(Value::as_str).collect::<Vec<_>>().join(", ")+&if decks.len()>3 {format!(" and {} more",decks.len()-3)} else {String::new()}),
            fact("Counts as mature",if preview["threshold"].is_null() {"Interval of 21 days".into()} else {format!("Stability of {}",preview["threshold"])})]}));
        let id = field(preview, "identity", "");
        let old = s.sources.contains_key(id);
        b.put("note", json!({"text":if old {"It replaces the history of the same collection. Nothing is counted until you confirm."} else {"Nothing is counted until you confirm. Anki itself stays unchanged."}}));
        b.put(
            "ends",
            json!({"cancel":action("Discard","discard"),"go":action("Confirm import","commit")}),
        );
        if !old && !s.sources.is_empty() {
            // Two identities of one collection, such as after a new profile.
            b.links(
                "Same collection as before?",
                s.sources
                    .iter()
                    .map(|(id, a)| {
                        tool(
                            "sync",
                            &format!("Relink to {}", name(&a.batch)),
                            acts("", "link", id),
                        )
                    })
                    .collect(),
            );
        }
        b.set("tall", json!(true));
        return b.0;
    }
    b.put("head", json!({"title":"Your review sources"}));
    let find = x.text("src_find", "").trim().to_lowercase();
    b.put(
        "find",
        json!({"key":"src_find","value":x.text("src_find",""),"label":"Find a collection or deck"}),
    );
    let row = |icon: &str, title: &str, sub: String, b: Value| json!({"glyph":icon,"title":title,"sub":sub,"button":b});
    let mut rows = vec![];
    for (id, a) in &s.sources {
        let title = name(&a.batch);
        let mut decks = Map::<&str, usize>::new();
        for c in &a.batch.cards {
            *decks.entry(&c.deck).or_default() += 1
        }
        if find.is_empty() || title.to_lowercase().contains(&find) {
            rows.push(row(
                "cards",
                &title,
                format!(
                    "Last refreshed {}",
                    at(a.batch.scanned, a.scanned_day, x.today).replacen("Today,", "today at", 1)
                ),
                button("", json!({"source":id,"deck":"","page":0}), false),
            ))
        }
        if !find.is_empty() {
            rows.extend(
                decks
                    .iter()
                    .filter(|d| d.0.to_lowercase().contains(&find))
                    .take(6)
                    .map(|(d, n)| {
                        row(
                            "list",
                            d,
                            plural(*n, "card"),
                            button(
                                "",
                                json!({"tab":"Anki Today","source":id,"deck":d,"page":0}),
                                false,
                            ),
                        )
                    }),
            )
        }
    }
    if find.is_empty() {
        if paused {
            rows.push(row(
                "pause",
                "Discard paused scan",
                "The next scan starts from the beginning".into(),
                action("", "drop_cursor"),
            ))
        }
        rows.push(row(
            "download",
            "Open Progress file",
            "Preview exported review history".into(),
            read.clone(),
        ));
        if !s.sources.is_empty() {
            rows.push(row(
                "list",
                "Previous imports",
                "Review batches or undo an import".into(),
                below("", json!({})),
            ))
        }
        rows.push(row(
            "pencil",
            "Deck and field mapping",
            "Check how cards become words".into(),
            action("", "anki_settings"),
        ));
        if let Some(id) = chosen {
            rows.push(row(
                "export",
                "Export review data",
                "Save a copy to use on another device".into(),
                acts("", "export", id),
            ))
        }
        rows.push(row(
            "info",
            "How review history works",
            "What is included and what stays private".into(),
            below("", json!({})),
        ));
    } else if rows.is_empty() {
        b.put("note", json!({"text":"No collection or deck with this name.","button":button("Clear search",json!({"src_find":null}),false)}));
    }
    b.put("rows", json!({"rows":rows}));
    match chosen.and_then(|id| s.sources.get(id)) {
        Some(a) => {
            let t = &a.batch;
            let words = t
                .cards
                .iter()
                .flat_map(|c| c.words.keys())
                .collect::<Set<_>>()
                .len();
            let decks = t.cards.iter().map(|c| &c.deck).collect::<Set<_>>().len();
            let dates = t
                .reviews
                .first()
                .zip(t.reviews.last())
                .map_or("No reviews yet".into(), |(a, z)| {
                    between(a.day, z.day, x.today)
                });
            b.side(
                ("cards", &name(t)),
                plural(t.reviews.len(), "review"),
                dates,
                vec![
                    fact("Mapped words", count(words as u64)),
                    fact("Decks", decks),
                    fact("Last scan", at(t.scanned, a.scanned_day, x.today)),
                ],
                scan,
                read,
            );
            b.links(
                "Manage",
                vec![
                    tool("list", "Preview latest batch", below("", json!({}))),
                    tool("sync", "Relink collection", below("", json!({}))),
                    requirements,
                ],
            );
        }
        None if s.sources.is_empty() => {
            b.side(
                ("cards", "Anki"),
                "Not imported yet",
                "Your reviews are read once and kept here",
                vec![
                    fact("Anki", "Stays unchanged"),
                    fact("Note fields", "Never stored"),
                ],
                scan,
                read,
            );
            b.links("Manage", vec![requirements]);
        }
        None => {
            let reviews = s
                .sources
                .values()
                .map(|a| a.batch.reviews.len())
                .sum::<usize>();
            b.side(
                ("cards", "All collections"),
                plural(reviews, "review"),
                plural(s.sources.len(), "collection"),
                s.sources
                    .values()
                    .take(3)
                    .map(|a| fact(&name(&a.batch), count(a.batch.reviews.len() as u64)))
                    .collect(),
                scan,
                read,
            );
            b.links("Manage", vec![requirements]);
        }
    }
    b.0
}
fn items(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
/// What the rows below the page say about the data itself.
pub(super) fn explain(rows: &mut Vec<Value>) {
    for t in [
        "How review history works\n夜读 reads the decks and fields chosen in Settings. It keeps each card's words, deck, state and due day, and each review's rating, interval, length and day. Note text, tags and media are never kept.",
        "Source requirements\nAnki must be open with AnkiConnect installed. Without it, export a Progress file from 夜读 on a computer that has it, and open the file here.",
        "Relinking\nA collection keeps its identity when it is scanned again. If a new profile or a restored backup shows up as another collection, scan it and choose “Relink” before confirming.",
    ] {
        rows.push(line(t))
    }
}

/// Reviews of one day, among the last weeks.
pub(super) fn reviews(x: &Ctx, s: &Study) -> Value {
    let mut b = Board::new("Reviews today");
    let deck = x.text("deck", "");
    let mut menu = vec![button(
        "All decks",
        json!({"deck":"","page":0}),
        deck.is_empty(),
    )];
    menu.extend(
        s.decks
            .iter()
            .map(|d| button(d, json!({"deck":d,"page":0}), d == deck)),
    );
    b.set("period", json!({"label":if deck.is_empty() {"All decks"} else {deck.rsplit("::").next().unwrap_or(deck)},"menu":menu}));
    b.set(
        "filters",
        button(
            "Filters",
            json!({"more":true}),
            !x.text("source", "").is_empty(),
        ),
    );
    b.0["filters"]["groups"] = json!([s.collections(x.v)]);
    let more = vec![
        link("chart", "Workload forecast", "Forecast"),
        link("cards", "How well words stick", "Cohorts"),
        link("hourglass", "Reading and reviews", "Time"),
    ];
    if s.refreshed == 0 {
        b.put(
            "top",
            json!({"value":"No review history yet","sub":"Reviews appear here once Anki was read"}),
        );
        b.put("note", json!({"text":"Your Anki history is only read, never changed.","button":to("Import reviews","Import")}));
        b.links("More from Anki", more);
        return b.0;
    }
    let (day, fresh) = (x.end, s.refreshed >= x.today);
    let of = |d: i32| s.counts.get(&d).copied().unwrap_or(0);
    let spent = |d: i32| s.spent.get(&d).copied().unwrap_or(0);
    let mut sub = vec![];
    if spent(day) > 0 {
        sub.push(format!("{} spent reviewing", hm(spent(day))))
    }
    if day == x.today
        && fresh
        && let Some(n) = s.due
    {
        sub.push(format!("{} due", plural(n, "card")))
    }
    if sub.is_empty() {
        sub.push(if day > s.refreshed {
            "After the last scan, so not known".into()
        } else {
            "No reviews on this day".into()
        })
    }
    let known = day <= s.refreshed;
    b.put("top", json!({"value":if known {plural(of(day),"review")} else {"Not known yet".into()},"sub":sub.join(" · "),"tone":"accent",
        "right":if day==x.today&&fresh {format!("As of {}",clock(s.scanned))} else {named(day,x.today)}}));
    // Whole weeks from the configured week start day, the last one up to today.
    let ws = board::week_start(x);
    let start = x.today - board::week_offset(x.today, ws) as i32 - 15 * 7;
    let mut all = (start..=x.today)
        .map(of)
        .filter(|n| *n > 0)
        .collect::<Vec<_>>();
    all.sort_unstable();
    let shade = |n: usize| {
        if n == 0 {
            0
        } else {
            1 + (1..4).filter(|i| n > all[(all.len() - 1) * i / 4]).count()
        }
    };
    let cols = (0..16).map(|w| (0..7).map(|i| {
        let d = start + w * 7 + i;
        if d > x.today {
            return Value::Null;
        }
        let n = of(d);
        let known = d <= s.refreshed;
        json!({"n":if known {json!(shade(n))} else {Value::Null},"on":d==day,"patch":{"end":d,"page":0},
            "say":format!("{} · {}",named(d,x.today),if known {plural(n,"review")} else {"not known yet".into()})})
    }).collect::<Vec<_>>()).collect::<Vec<_>>();
    b.put("heat", json!({"title":"Reviews per day","right":"Last 16 weeks","cols":cols,"days":true,"week_start":ws,"ends":["Fewer","More"],"big":true}));
    let when = at(s.scanned, s.refreshed, x.today);
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":when,"button":action("Refresh review data","scan")}),
    );
    if !fresh {
        b.put("note", json!({"tone":"yellow","text":format!("Reviews after {} are missing. Scan again to add them.",dm(s.refreshed))}));
    }
    let title = if deck.is_empty() {
        plural(s.decks.len(), "deck")
    } else {
        deck.rsplit("::").next().unwrap_or(deck).to_owned()
    };
    let shown_sources = if x.text("source", "").is_empty() {
        s.sources.len()
    } else {
        usize::from(s.sources.contains_key(x.text("source", "")))
    };
    b.side(
        ("sync", "Last scan"),
        when,
        format!("{title} · {}", plural(shown_sources, "collection")),
        vec![
            fact("New cards waiting", count(s.waiting as u64)),
            fact("Mature cards", count(s.mature as u64)),
            fact(
                "Due at scan",
                s.due.map_or("Not known".into(), |n| count(n as u64)),
            ),
        ],
        action("Refresh review data", "scan"),
        to("View import history", "Import"),
    );
    let days = s.counts.range(..=x.today).rev().take(LONG).map(|(d, n)| {
        let mut sub = vec![hm(spent(*d))];
        if let Some(n) = s.begun.get(d) {
            sub.push(plural(*n, "new card"))
        }
        json!({"icon":"calendar","plain":true,"title":named(*d,x.today),"sub":sub.join(" · "),"value":plural(*n,"review"),"tone":"lavender","button":button("",json!({"end":d,"page":0}),false)})
    }).collect();
    b.shelf("Review history", below("See all", json!({})), days, 3);
    b.links("More from Anki", more);
    b.0
}
/// `Today`, or the weekday and the date.
pub(super) fn named(day: i32, today: i32) -> String {
    const NAMES: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    if day == today {
        return "Today".into();
    }
    format!(
        "{}, {}",
        NAMES[crate::schedule::weekday(day)],
        between(day, day, today)
    )
}

/// The followed words of one period and how far they came.
pub(super) struct Funnel<'a> {
    pub first: i32,
    pub follow: i32,
    /// All words mined, and those that have had their days.
    pub waiting: usize,
    pub done: usize,
    /// By stage, the same as below the page.
    pub at: [usize; 7],
    pub outside: usize,
    pub direct: usize,
    pub only: usize,
    pub unsent: usize,
    pub filtered: bool,
    pub scope: Option<&'a str>,
    pub goal: Value,
}
pub(super) fn mining(x: &Ctx, d: Funnel) -> Value {
    let mut b = Board::new("From lookup to review");
    period(x, d.first, &[30, 90, 365, 36600], &mut b);
    b.set(
        "filters",
        button("Filters", json!({"more":true}), d.filtered),
    );
    let open = |stage: &str| button("", json!({"open":format!("stage:{stage}"),"page":0}), false);
    let named = |label: &str, stage: &str| {
        button(
            label,
            json!({"open":format!("stage:{stage}"),"page":0}),
            false,
        )
    };
    let wait = if d.waiting > 0 {
        format!(" · {} still waiting", count(d.waiting as u64))
    } else {
        String::new()
    };
    b.put(
        "top",
        json!({"value":plural(d.done,"word"),"sub":match (d.done + d.waiting, d.follow) {
            (0, _) => "No unknown word was looked up, saved or sent to Anki in this period".into(),
            (_, 0) => "Without a time limit".into(),
            (_, n) => format!("Followed for {n} days{wait}"),
        }}),
    );
    if let Some(s) = d.scope {
        b.put("note", json!({"text":format!("Only {s}"),"button":button("Show all",json!({"mined_in":"","page":0}),false)}));
    }
    let names = [
        (1, "Looked up", "lavender"),
        (2, "Saved", "lavender"),
        (3, "Cards made", "accent"),
        (4, "Reviewed", "accent"),
        (5, "Mature", "blue"),
        (6, "Met again", "blue"),
    ];
    if d.done > 0 {
        b.put("funnel", json!({"rows":names.map(|(i,l,t)| json!({"label":l,"n":d.at[i] as f64/d.done as f64,"value":count(d.at[i] as u64),"tone":t,
            "say":format!("{l} · {} · {:.0}%",plural(d.at[i],"word"),100.*d.at[i] as f64/d.done as f64),"button":if d.at[i]>0 {open(&i.to_string())} else {Value::Null}}))}));
    }
    let made = plural(d.at[3], "word");
    b.put("foot", json!({"narrow":true,"title":"","sub":made,"button":if d.at[3]>0 {named("Show matching words","3")} else {Value::Null}}));
    let change = below("Change follow-up period", json!({}));
    let mut facts = vec![
        fact("Reviewed", count(d.at[4] as u64)),
        fact("Mature", count(d.at[5] as u64)),
        fact("Met again", count(d.at[6] as u64)),
    ];
    if d.outside > 0 {
        facts.insert(0, fact("Made outside 夜读", count(d.outside as u64)))
    }
    b.side(
        ("add-card", "Card creation"),
        made,
        "Got a card, from this group",
        facts,
        if d.at[3] > 0 {
            named("Show matching words", "3")
        } else {
            to("Update Anki history", "Import")
        },
        change,
    );
    let row = |icon: &str, title: &str, sub: String, n: usize, stage: &str| {
        (n > 0).then(|| json!({"icon":icon,"plain":true,"title":title,"sub":sub,"value":plural(n,"word"),"tone":"lavender","button":open(stage)}))
    };
    b.shelf(
        "Other outcomes",
        below("See all", json!({})),
        [
            row(
                "cards",
                "Direct to card",
                "No earlier lookup".into(),
                d.direct,
                "direct",
            ),
            row(
                "hourglass",
                "Still waiting",
                format!("Less than {} days of history", d.follow),
                d.waiting,
                "waiting",
            ),
            row(
                "search",
                "Looked up only",
                "No saved entry or card".into(),
                d.only,
                "only",
            ),
            row(
                "bookmark",
                "Saved without a card",
                "Ready to send to Anki".into(),
                d.unsent,
                "saved",
            ),
        ]
        .into_iter()
        .flatten()
        .collect(),
        3,
    );
    b.links(
        "Other paths",
        vec![
            tool("plus", "Cards without lookups", open("direct")),
            tool("bookmark", "Saved without cards", open("saved")),
            tool("target", "Set a card goal", d.goal),
            tool("info", "What counts as mature?", below("", json!({}))),
        ],
    );
    b.0
}
/// The words of one stage. They are listed below the page.
pub(super) fn stage(title: &str, n: usize, all: usize) -> Value {
    let mut b = Board::new("From lookup to review");
    b.set("back", button("Back", json!({"open":"","page":0}), false));
    b.put("top", json!({"value":plural(n,"word"),"sub":format!("{title} · {} of the followed words",if all==0 {"none".into()} else {format!("{:.0}%",100.*n as f64/all as f64)})}));
    b.set("rows", json!(true));
    b.0
}

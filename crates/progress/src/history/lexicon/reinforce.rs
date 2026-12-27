//! An order for the Reading Path that shows recently learned words again soon.
//!
//! **Score.** Every recent word that a book uses adds its recency, from 1 today
//! to one half at the end of the window, times `log2` of how much the book
//! raises the meetings planned so far. The tenth repetition adds less than the
//! second, and a word that earlier books already repeat adds less in later ones.
//! Scores are worked out again after every planned book.
//!
//! **Limits.** Only books on the path. Books you started stay first, a series
//! keeps its order, and books under the chosen share of known words wait until
//! nothing easier is left. Equal scores go to the book with more known words, then
//! to its id, so every device gets the same order.
use super::{
    board::*,
    known::Known,
    reading::boards::{below, tool},
    shelf::Shelf,
    ui::*,
    *,
};
use hanstat_stats::stats::format_int_commas as count;

/// The days and the lowest share of known words, unless chosen otherwise.
pub const USUAL: (i32, i32) = (60, 85);
pub(super) struct Item<'a> {
    pub id: &'a str,
    /// The series and the volume in it, as the Reading Path finds them.
    pub series: Option<(u32, Vec<u32>)>,
    /// Percent of running words known now.
    pub known: f64,
    /// Recent words it uses, and how often.
    pub hits: Vec<(usize, u64)>,
}
/// The order of `items`, which come in the order of the current path.
/// The first `started` of them stay where they are.
pub(super) fn order(
    items: &[Item],
    weight: &[f64],
    started: usize,
    keep: bool,
    floor: f64,
) -> Vec<usize> {
    let n = items.len();
    let mut met = vec![0_u64; weight.len()];
    let mut out = Vec::<usize>::with_capacity(n);
    let mut left = (0..n).collect::<Vec<_>>();
    let place = |a: usize| items[a].series.as_ref();
    let same = |a: usize, b: usize| place(a).is_some_and(|x| place(b).is_some_and(|y| x.0 == y.0));
    // An earlier volume. The path decides between equal ones.
    let precedes = |a: usize, b: usize| {
        same(a, b) && (place(a).map(|x| &x.1), a) < (place(b).map(|x| &x.1), b)
    };
    while !left.is_empty() {
        let next = if out.len() < started {
            out.len()
        } else {
            let free = |b: &usize| !left.iter().any(|a| precedes(*a, *b));
            let mut open = left.iter().copied().filter(free).collect::<Vec<_>>();
            // A series that was begun is finished first when it is kept together.
            if keep && let Some(&l) = out.last() {
                let more = open
                    .iter()
                    .copied()
                    .filter(|b| same(l, *b))
                    .collect::<Vec<_>>();
                if !more.is_empty() {
                    open = more
                }
            }
            let easy = open
                .iter()
                .copied()
                .filter(|b| items[*b].known >= floor)
                .collect::<Vec<_>>();
            let score = |b: usize| {
                items[b]
                    .hits
                    .iter()
                    .map(|&(w, n)| {
                        weight[w] * ((1 + met[w] + n) as f64 / (1 + met[w]) as f64).log2()
                    })
                    .sum::<f64>()
            };
            let better = |a: &(f64, usize), b: &(f64, usize)| {
                a.0.total_cmp(&b.0)
                    .then(items[a.1].known.total_cmp(&items[b.1].known))
                    .then(items[b.1].id.cmp(items[a.1].id))
            };
            let of = |v: &[usize], by: &dyn Fn(usize) -> f64| {
                v.iter().map(|b| (by(*b), *b)).max_by(better).map(|b| b.1)
            };
            // Nothing is easy enough: the easiest of the rest.
            of(&easy, &score)
                .or_else(|| of(&open, &|b| items[b].known))
                .unwrap_or(left[0])
        };
        left.retain(|b| *b != next);
        for &(w, n) in &items[next].hits {
            met[w] += n
        }
        out.push(next)
    }
    out
}
/// What the first `n` books of an order do: recent words met, repetitions, and
/// the lowest and average share of known words.
fn outcome(items: &[Item], order: &[usize], n: usize) -> (usize, u64, f64, f64) {
    let v = &order[..n.min(order.len())];
    let words = v
        .iter()
        .flat_map(|b| items[*b].hits.iter().map(|h| h.0))
        .collect::<Set<_>>()
        .len();
    let times = v
        .iter()
        .flat_map(|b| items[*b].hits.iter().map(|h| h.1))
        .sum();
    let low = v.iter().map(|b| items[*b].known).fold(100., f64::min);
    (
        words,
        times,
        low,
        v.iter().map(|b| items[*b].known).sum::<f64>() / v.len().max(1) as f64,
    )
}
/// Recently learned words: newly known in the window by your mark or Anki, or
/// made into a card in it. With the day of the latest of these.
pub(super) fn recent(x: &Ctx, days: i32) -> Result<Map<String, i32>> {
    let from = x.today - days + 1;
    let k = Known::load(x.c, x.lang, x.today)?;
    let mut out = k
        .fresh(from, x.today)
        .into_iter()
        .map(|g| (g.0.to_owned(), g.1))
        .collect::<Map<_, _>>();
    let mut stmt = x.c.prepare("SELECT word,max(day) FROM events WHERE lang=? AND kind='card' AND day BETWEEN ? AND ? GROUP BY word")?;
    for r in stmt.query_map(params![x.lang, from, x.today], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?))
    })? {
        let (w, day) = r?;
        let e = out.entry(known::key(x.l, &w)).or_insert(day);
        *e = day.max(*e)
    }
    Ok(out)
}
/// The page around an order: what it changes for the next book.
fn board(days: i32, floor: i32) -> Board {
    let mut b = Board::new("Read recent words again");
    let menu = [14, 30, 60, 90].map(|d| {
        button(
            format!("Last {d} days"),
            json!({"again_days":d,"page":0}),
            d == days,
        )
    });
    b.set(
        "period",
        json!({"label":format!("Last {days} days"),"menu":menu}),
    );
    b.set(
        "filters",
        button("Filters", json!({"more":true}), floor != USUAL.1),
    );
    b.links(
        "Reading path",
        vec![
            tool("list", "Keep started books first", below("", json!({}))),
            tool(
                "books",
                "Respect series order",
                json!({"label":"","action":"path"}),
            ),
            tool("info", "What changes on apply?", below("", json!({}))),
        ],
    );
    b
}
fn nothing(mut b: Board, value: &str, sub: &str) -> Value {
    b.put("top", json!({"value":value,"sub":sub}));
    b.put(
        "buttons",
        json!({"buttons":[{"label":"Open the Reading Path","action":"path"}]}),
    );
    b.0
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let plan = &x.v["plan"];
    let or = |key: &str, saved: &str, usual: i32| {
        if x.v.get(key).is_some_and(Value::is_null) {
            usual
        } else {
            x.num(key, num(plan, saved, usual).max(0))
        }
    };
    let days = match or("again_days", "days", USUAL.0) {
        0 => USUAL.0,
        n => n.clamp(1, 3650),
    };
    let floor = match or("again_floor", "floor", USUAL.1) {
        0 => USUAL.1,
        n => n.clamp(1, 100),
    };
    if plan["wait"] == true {
        rows.push(line("Working out your Reading Path…"));
        let mut b = board(days, floor);
        b.put(
            "top",
            json!({"value":"Working…","sub":"Reading the order of your Reading Path"}),
        );
        return Ok(b.0);
    }
    let recent = recent(x, days)?;
    rows.push(head("Meet recently learned words again"));
    let windows = [14, 30, 60, 90].map(|d| {
        button(
            format!("{d} days"),
            json!({"again_days":d,"page":0}),
            d == days,
        )
    });
    rows.push(json!({"label":"Learned in the last","buttons":windows}));
    let floors = [80, 85, 90, 95].map(|d| {
        button(
            format!("{d}%"),
            json!({"again_floor":d,"page":0}),
            d == floor,
        )
    });
    rows.push(json!({"label":"Books you know at least this much of come first","buttons":floors}));
    let current = plan["order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| s.find(b.as_str()?))
        .filter(|i| s.books[*i].profiled)
        .collect::<Vec<_>>();
    if current.len() < 2 {
        rows.push(line(
            "The Reading Path needs at least two unread books with a saved analysis.",
        ));
        return Ok(nothing(
            board(days, floor),
            "Too few books",
            "The Reading Path needs two unread, analysed books",
        ));
    }
    if recent.is_empty() {
        rows.push(line("No words became known in this time. Marking words, Anki reviews and new cards count. Words from a finished book or a list do not."));
        return Ok(nothing(
            board(days, floor),
            "No recent words",
            "Nothing became known in this time. Try a longer one",
        ));
    }
    let words = recent.iter().collect::<Vec<_>>();
    let weight = words
        .iter()
        .map(|w| 1. - 0.5 * f64::from(x.today - w.1) / f64::from(days))
        .collect::<Vec<_>>();
    let volumes = current
        .iter()
        .map(|&i| {
            let b = &s.books[i].info;
            let meta = (!b.series.is_empty()).then(|| hanstat_reading_core::series::Meta {
                name: b.series.clone(),
                index: b.volume.map_or(1., |v| f64::from(v) / 10.),
            });
            hanstat_reading_core::series::of(&b.title, meta.as_ref())
        })
        .collect::<Vec<_>>();
    let mut series = hanstat_reading_core::series::group(&volumes).into_iter();
    let wanted = s.wanted(words.iter().map(|w| w.0.as_str()));
    let uses = current
        .iter()
        .map(|&i| s.uses(i, &wanted))
        .collect::<Result<Vec<_>>>()?;
    let items = current
        .iter()
        .zip(&uses)
        .map(|(&i, uses)| {
            let b = &s.books[i];
            Item {
                id: &b.info.id,
                series: series.next().flatten(),
                known: b.counted.pct(),
                hits: uses.iter().map(|(j, t)| (*j, t.count)).collect(),
            }
        })
        .collect::<Vec<_>>();
    let started = (num(plan, "started", 0).max(0) as usize).min(items.len());
    let new = order(
        &items,
        &weight,
        started,
        plan["keep"] == true,
        f64::from(floor),
    );
    let now = (0..items.len()).collect::<Vec<_>>();
    let ids = new.iter().map(|b| items[*b].id).collect::<Vec<_>>();
    let title = |b: usize| s.books[current[b]].info.title.as_str();
    let total = outcome(&items, &new, items.len());
    rows.push(line(format!(
        "{} of {} recently learned words appear in {} on your path.",
        count(total.0 as u64),
        count(words.len() as u64),
        plural(items.len(), "book")
    )));
    if new == now {
        rows.push(line("Your path already has this order."))
    } else {
        let sizes = [1, 3, 5, 10]
            .into_iter()
            .filter(|n| *n < items.len())
            .collect::<Vec<_>>();
        let table = sizes
            .iter()
            .map(|&n| {
                let (a, b) = (outcome(&items, &new, n), outcome(&items, &now, n));
                json!({"cells":[
                    if n == 1 { "Next book".to_owned() } else { format!("Next {n} books") },
                    format!("{} · now {}", count(a.0 as u64), count(b.0 as u64)),
                    format!("{} · now {}", count(a.1), count(b.1)),
                    format!("{:.0}% · now {:.0}%", a.3, b.3),
                    format!("{:.0}% · now {:.0}%", a.2, b.2)]})
            })
            .collect::<Vec<_>>();
        rows.push(json!({"table":{"columns":[{"label":"This order"},{"label":"Recent words"},{"label":"Repetitions"},{"label":"Known"},{"label":"Hardest book"}],"rows":table}}));
        rows.push(line("Books you started stay first, and a series keeps its order. Only the order of the path changes, never a word or a card."));
        rows.push(line("Repetitions are how often these words occur in the whole books. “Now” is your path as it is. It stays like that until you use this order."));
    }
    let export = json!({"label":"Export order","action":"export","name":"reading-order.txt","text":new.iter().enumerate().map(|(i,b)|format!("{}. {}",i+1,title(*b))).collect::<Vec<_>>().join("\n")});
    let page = {
        let mut b = board(days, floor);
        let (a, z) = (outcome(&items, &now, 1), outcome(&items, &new, 1));
        let more = z.0 as i64 - a.0 as i64;
        let words_in = |n: usize| plural(n, "recent word");
        let (value, sub) = if new == now {
            (
                "Your order fits".into(),
                "It already repeats recent words soonest".to_owned(),
            )
        } else if more > 0 {
            (
                format!(
                    "{} more word{}",
                    count(more as u64),
                    if more == 1 { "" } else { "s" }
                ),
                "In the next book on your reading path".into(),
            )
        } else {
            (
                words_in(z.0),
                "In the next book. Later books repeat more of them".into(),
            )
        };
        b.put("top", json!({"value":value,"sub":sub}));
        let covers = |o: &[usize]| o.iter().take(6).map(|b| items[*b].id).collect::<Vec<_>>();
        b.put("shelves", json!({"items":[{"label":"Current","covers":covers(&now),"note":words_in(a.0)},
            {"label":"Suggested","tone":"accent","covers":covers(&new),"note":words_in(z.0),"note_tone":"green"}]}));
        let head = &items[new[0]];
        let times = |i: &Item| i.hits.iter().map(|h| h.1).sum::<u64>();
        let review = if new == now {
            json!({"label":"Open the Reading Path","action":"path"})
        } else {
            below("Review order change", json!({}))
        };
        b.put(
            "foot",
            json!({"narrow":true,"title":"","sub":title(new[0]),"button":review}),
        );
        b.side(
            ("book", "First book"),
            title(new[0]),
            if started > 0 {
                "Started, so it stays first"
            } else {
                "Suggested reading order"
            },
            vec![
                fact("Recent words", count(head.hits.len() as u64)),
                fact("Repetitions", count(times(head))),
                fact("Known", format!("{:.1}%", head.known)),
            ],
            review,
            export.clone(),
        );
        b.shelf("Suggested order", json!({"label":"Edit order","action":"path"}), new.iter().take(LONG).enumerate().map(|(n, b)| { let i = &items[*b]; json!({
            "cover":i.id,"title":format!("{}. {}",n+1,title(*b)),"plain":true,"sub":format!("{} · {:.1}% known",plural(times(i) as usize,"repetition"),i.known),
            "value":plural(i.hits.len(),"word"),"tone":"lavender","button":open(i.id)}) }).collect(), 3);
        b.0
    };
    rows.push(buttons(vec![
        json!({"label":"Use this order","action":"path_order","order":ids,"days":days,"floor":floor}),
        export,
    ]));
    // What each book repeats, best known examples first.
    let mut met = vec![0_u64; words.len()];
    let mut list = vec![];
    for (place, &b) in new.iter().enumerate() {
        let i = &items[b];
        let mut best = i.hits.clone();
        best.sort_by(|p, q| {
            let gain = |h: &(usize, u64)| {
                weight[h.0] * ((1 + met[h.0] + h.1) as f64 / (1 + met[h.0]) as f64).log2()
            };
            gain(q)
                .total_cmp(&gain(p))
                .then(words[p.0].0.cmp(words[q.0].0))
        });
        let shown = uses[b]
            .iter()
            .map(|(j, t)| (*j, &t.shown))
            .collect::<Map<_, _>>();
        let examples = best
            .iter()
            .take(8)
            .map(|h| format!("{} {}×", shown[&h.0], h.1))
            .collect::<Vec<_>>()
            .join(", ");
        let first = i.hits.iter().filter(|h| met[h.0] == 0).count();
        for h in &i.hits {
            met[h.0] += h.1
        }
        let moved = if place < started {
            "started, stays first".to_owned()
        } else if b == place {
            "same place".to_owned()
        } else {
            format!("now number {}", b + 1)
        };
        let mut text = format!(
            "{}. {}\n{} of {} recently learned words appear here, {} for the first time on this path · {} · {:.0}% known · {moved}",
            place + 1,
            title(b),
            count(i.hits.len() as u64),
            count(words.len() as u64),
            count(first as u64),
            plural(
                i.hits.iter().map(|h| h.1).sum::<u64>() as usize,
                "repetition"
            ),
            i.known,
        );
        if i.known < f64::from(floor) && place >= started {
            text += &format!(" · under {floor}%, so it waits for easier books")
        }
        if !examples.is_empty() {
            text += &format!("\n{examples}")
        }
        list.push(book(i.id, text, vec![open(i.id)]))
    }
    paginate(rows, x.v, list);
    Ok(page)
}
#[cfg(test)]
mod tests;

//! What repeated reading did for words that were not known when first met.
//!
//! **Observed.** A word left the unknown ones because you marked it, a finished
//! book credited it, or Anki did. Exposures are its occurrences in the text you
//! read before that moment.
//!
//! **Inferred.** Meeting a word again and reading on says something, but proves
//! nothing. Such words are only suggested: at least [`TIMES`] occurrences on
//! [`DAYS`] days since the last lookup, all in sessions whose lookups were recorded,
//! the last at least [`LATER`] days after that lookup. No status follows from it.
use super::*;

const TIMES: usize = 5;
const DAYS: usize = 3;
const LATER: i32 = 14;
const WAYS: [&str; 4] = [
    "Marked known by you",
    "Credited by a finished book",
    "Young in Anki",
    "Mature in Anki",
];
fn way(source: usize) -> Option<usize> {
    [Some(3), Some(2), Some(0), Some(1)]
        .get(source)
        .copied()
        .flatten()
}
#[derive(Clone, Copy)]
struct Met {
    at: i64,
    day: i32,
    book: u32,
    n: u32,
    watched: bool,
}
pub(super) struct Word {
    key: String,
    pub first: i32,
    /// Occurrences and days, in all.
    times: usize,
    days: usize,
    books: usize,
    last: i32,
    /// For each of [`WAYS`]: occurrences before it, and days since the first.
    pub gains: [Option<(usize, i32)>; 4],
    known: bool,
    /// Occurrences, days and the last day since the last lookup.
    quiet: Option<(usize, usize, i32, i32)>,
    /// The day it had been met often enough to be suggested.
    pub ripe: Option<i32>,
}
pub(super) struct All {
    pub words: Vec<Word>,
    /// First met before the vocabulary was recorded.
    pub early: usize,
}
pub(super) fn read(x: &Ctx, s: &Shelf, d: &Data, k: &known::Known) -> Result<All> {
    let mut out = All {
        words: vec![],
        early: 0,
    };
    let Some((_, first)) = k.first else {
        return Ok(out);
    };
    let aliases = x.aliases()?;
    let watched = d
        .sessions
        .iter()
        .filter(|s| s.watched)
        .map(|s| (root(&s.id), s.day))
        .collect::<Set<_>>();
    // Sessions once, then their words: parsing each event again would dominate.
    let mut events = std::collections::HashMap::<i64, Met>::new();
    let mut books = Map::<String, u32>::new();
    let mut stmt = x.c.prepare(
        "SELECT e.seq,e.at_ms,e.day,e.book,e.session FROM events e WHERE e.lang=? AND e.kind='encounter' AND e.day<=?
         AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
    )?;
    for row in stmt.query_map(params![x.lang, x.end], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i32>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })? {
        let (seq, at, day, book, session) = row?;
        let book = aliases.get(&book).cloned().unwrap_or(book);
        let next = books.len() as u32;
        events.insert(
            seq,
            Met {
                at,
                day,
                book: *books.entry(book).or_insert(next),
                n: 0,
                watched: watched.contains(&(root(&session), day)),
            },
        );
    }
    let mut met = std::collections::HashMap::<String, Vec<Met>>::new();
    // One spelling, one decision whether to look closer.
    let mut keys = std::collections::HashMap::<String, Option<String>>::new();
    // Drive from `events` via `by_lang_kind_day_at` and probe `postings` by its
    // PRIMARY KEY(event, word), avoiding a full-table scan across all languages.
    let mut stmt = x.c.prepare(
        "SELECT p.event,p.word,length(p.offsets)-length(replace(p.offsets,',',''))+1 \
         FROM events e CROSS JOIN postings p ON p.event=e.seq \
         WHERE e.lang=?1 AND e.kind='encounter' AND e.day<=?2",
    )?;
    let mut rows = stmt.query(params![x.lang, x.end])?;
    while let Some(r) = rows.next()? {
        let Some(e) = events.get(&r.get::<_, i64>(0)?) else {
            continue;
        };
        let w = r.get_ref(1)?.as_str()?;
        if !keys.contains_key(w) {
            let key = known::key(x.l, w);
            // Known from the first record to the last: nothing to learn here.
            let skip = k.always(&key) || s.is_name(&key);
            keys.insert(w.to_owned(), (!skip).then_some(key));
        }
        if let Some(key) = &keys[w] {
            let e = Met { n: r.get(2)?, ..*e };
            match met.get_mut(key) {
                Some(v) => v.push(e),
                None => {
                    met.insert(key.clone(), vec![e]);
                }
            }
        }
    }
    let mut looked = Map::<&str, (i64, i32)>::new();
    for l in &d.looks {
        looked.insert(&l.key, (l.at, l.day));
    }
    let decided = records::all(x.c, x.lang, "familiar")?;
    for (key, mut v) in met {
        v.sort_by_key(|m| m.at);
        let (start, day) = (v[0].at, v[0].day);
        if start < first {
            out.early += 1;
            continue;
        }
        if k.at(&key, start).is_some() {
            continue;
        }
        let mut gains = [None; 4];
        for &(on, at, source) in k.gains(&key) {
            if at > start
                && let Some(w) = way(source)
                && gains[w].is_none()
            {
                let before = v.iter().filter(|m| m.at <= at).map(|m| m.n as usize).sum();
                gains[w] = Some((before, on - day))
            }
        }
        let known = k.now(&key).is_some();
        let (mut quiet, mut ripe) = (None, None);
        if !known && !k.learning(&key) {
            // "Not yet" starts the count again, and so does a lookup.
            let since = looked.get(key.as_str()).copied().unwrap_or((start, day));
            let since = decided
                .get(&key)
                .and_then(|r| Some((r.value["at"].as_i64()?, r.day)))
                .map_or(since, |r| r.max(since));
            // A lookup could have gone unrecorded in an unwatched session.
            let since = v
                .iter()
                .rev()
                .find(|m| !m.watched)
                .map_or(since, |m| (m.at, m.day).max(since));
            // The page a word was looked up on is turned after the lookup.
            let after = v.iter().filter(|m| m.day > since.1).collect::<Vec<_>>();
            if let Some(last) = after.last() {
                let days = after.iter().map(|m| m.day).collect::<Set<_>>().len();
                let times = after.iter().map(|m| m.n as usize).sum();
                if times >= TIMES && days >= DAYS && last.day - since.1 >= LATER {
                    quiet = Some((times, days, since.1, last.day));
                    let (mut n, mut on) = (0, Set::new());
                    ripe = after.iter().find_map(|m| {
                        n += m.n as usize;
                        on.insert(m.day);
                        (n >= TIMES && on.len() >= DAYS && m.day - since.1 >= LATER)
                            .then_some(m.day)
                    })
                }
            }
        }
        out.words.push(Word {
            first: day,
            times: v.iter().map(|m| m.n as usize).sum(),
            days: v.iter().map(|m| m.day).collect::<Set<_>>().len(),
            books: v.iter().map(|m| m.book).collect::<Set<_>>().len(),
            last: v[v.len() - 1].day,
            gains,
            known,
            quiet,
            ripe,
            key,
        })
    }
    out.words.sort_by(|a, b| {
        (std::cmp::Reverse(a.times), &a.key).cmp(&(std::cmp::Reverse(b.times), &b.key))
    });
    Ok(out)
}
fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let d = load(x, None)?;
    let k = known::Known::load(x.c, x.lang, x.end)?;
    let all = read(x, s, &d, &k)?;
    let board = boards::learned(x, &all, k.first.map_or(x.today, |f| f.0));
    rows.push(head("Words first met while reading"));
    if all.words.is_empty() {
        rows.push(line("No words that were unknown when you first met them. This needs detailed reading history and a recorded vocabulary. Both count from the day they were turned on."));
        return Ok(board);
    }
    let n = all.words.len();
    let known = all.words.iter().filter(|w| w.known).count();
    let once = all.words.iter().filter(|w| w.days == 1).count();
    let queue = all.words.iter().filter(|w| w.quiet.is_some()).count();
    rows.push(json!({"label":format!(
        "{} · {} known now · {} not known yet",
        plural(n, "word"),
        count(known as u64),
        count((n - known) as u64)
    ),"bar":[known],"max":n}));
    rows.push(line(format!(
        "Met on one day only · {}. That says nothing about remembering them.{}",
        plural(once, "word"),
        if all.early > 0 {
            format!(
                "\n{} met before your vocabulary was first recorded, so left out.",
                plural(all.early, "word")
            )
        } else {
            String::new()
        }
    )));
    rows.push(line("These differ from the “learned from reading” list. That one holds every word a finished book credits, met or not and known before or not. This page follows only words that were unknown at their first recorded meeting, and only the text you read."));
    rows.push(head("How they became known"));
    for (i, name) in WAYS.iter().enumerate() {
        let hits = all
            .words
            .iter()
            .filter_map(|w| w.gains[i])
            .collect::<Vec<_>>();
        if hits.is_empty() {
            rows.push(line(format!("{name} · none")));
            continue;
        }
        let mut times = hits.iter().map(|h| h.0 as f64).collect::<Vec<_>>();
        let mut days = hits.iter().map(|h| f64::from(h.1)).collect::<Vec<_>>();
        rows.push(line(format!(
            "{name} · {}\nMet {:.0} times before that (median), {:.1} on average · {:.0} days after the first meeting (median)",
            plural(hits.len(), "word"),
            median(&mut times).unwrap_or_default(),
            mean(&times),
            median(&mut days).unwrap_or_default()
        )));
    }
    let after = all
        .words
        .iter()
        .filter(|w| w.gains[0].is_some() || w.gains[1].is_some())
        .collect::<Vec<_>>();
    if !after.is_empty() {
        rows.push(line(format!(
            "Later confirmed by Anki · {} of {} that you marked or a book credited",
            count(
                after
                    .iter()
                    .filter(|w| {
                        let first = w.gains[0].into_iter().chain(w.gains[1]).map(|g| g.1).min();
                        w.gains[2]
                            .into_iter()
                            .chain(w.gains[3])
                            .any(|g| Some(g.1) >= first)
                    })
                    .count() as u64
            ),
            plural(after.len(), "word")
        )))
    }
    rows.push(choices(
        x.v,
        "met",
        &[
            "Became known",
            "Credited by a book",
            "Not known yet",
            "Review queue",
            "Met on one day",
        ],
    ));
    let which = x.text("met", "Became known");
    if which == "Review queue" {
        rows.push(line(format!(
            "{} read past at least {TIMES} times on {DAYS} days since the last lookup, over {LATER} days or more. That suggests you know them and proves nothing, so nothing is marked until you say so.",
            plural(queue, "word")
        )))
    }
    paginate(
        rows,
        x.v,
        all.words
            .iter()
            .filter(|w| match which {
                "Credited by a book" => w.gains[1].is_some(),
                "Not known yet" => !w.known,
                "Review queue" => w.quiet.is_some(),
                "Met on one day" => w.days == 1,
                _ => w.gains.iter().any(Option::is_some),
            })
            .map(|w| {
                let mut label = format!(
                    "{} · met {} on {} in {}\nFirst {} · last {}",
                    w.key,
                    plural(w.times, "time"),
                    plural(w.days, "day"),
                    plural(w.books, "book"),
                    date(w.first),
                    date(w.last)
                );
                for (g, name) in w.gains.iter().zip(WAYS) {
                    if let Some((times, days)) = g {
                        label += &format!(
                            "\n{name} after {} and {}",
                            plural(*times, "meeting"),
                            plural((*days).max(0) as usize, "day")
                        )
                    }
                }
                if !w.known && w.gains.iter().any(Option::is_some) {
                    label += "\nNo longer known"
                }
                if which == "Review queue"
                    && let Some((times, days, since, last)) = w.quiet
                {
                    label += &format!(
                        "\n{} on {} without a lookup since {}, the last after {}",
                        plural(times, "meeting"),
                        plural(days, "day"),
                        date(since),
                        plural((last - since) as usize, "day")
                    );
                    return json!({"label":label,"buttons":[
                        {"label":"I know it","action":"mark","word":w.key,"to":"known","patch":{}},
                        send("Not yet",json!({"do":"not_yet","id":w.key})),
                        item("Word history".into(),&w.key)]});
                }
                item(label, &w.key)
            })
            .collect(),
    );
    Ok(board)
}

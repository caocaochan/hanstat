//! Words that keep being looked up. The list only points: whether a word is
//! still known is decided on its page, by the reader.
use super::*;

/// A lookup within this many days counts as recent.
pub(super) const RECENT: i32 = 28;
const STATUS: [&str; 5] = ["All", "Learning", "Listed", "Mature", "Not known"];

pub(super) struct Hard<'a> {
    pub key: &'a str,
    pub word: &'a str,
    pub looks: Vec<&'a Look>,
    pub days: usize,
    pub books: usize,
    /// Lookups of the last [`RECENT`] days, the first ever left out.
    pub recent: usize,
    pub matured: Option<i32>,
    /// Lookups after it became mature.
    pub after: usize,
}
impl Hard<'_> {
    /// Separate days, further books and recent repeats, one point each.
    pub fn score(&self) -> usize {
        self.days + self.books - 1 + self.recent
    }
}
pub(super) fn rank<'a>(d: &'a Data, k: &known::Known, end: i32) -> Vec<Hard<'a>> {
    let mut by = Map::<&str, Vec<&Look>>::new();
    for l in &d.looks {
        by.entry(&l.key).or_default().push(l)
    }
    let mut out = by
        .into_iter()
        .map(|(key, looks)| {
            let matured = k.matured(key);
            Hard {
                key,
                word: &looks[looks.len() - 1].word,
                days: looks.iter().map(|l| l.day).collect::<Set<_>>().len(),
                books: looks.iter().map(|l| &l.book).collect::<Set<_>>().len(),
                recent: looks[1..].iter().filter(|l| l.day > end - RECENT).count(),
                after: matured.map_or(0, |m| looks.iter().filter(|l| l.day > m).count()),
                matured,
                looks,
            }
        })
        .filter(|h| h.days >= 2)
        .collect::<Vec<_>>();
    out.sort_by_key(|h| {
        (
            std::cmp::Reverse((h.score(), h.looks[h.looks.len() - 1].at)),
            h.key,
        )
    });
    out
}
fn fits(k: &known::Known, key: &str, status: &str) -> bool {
    match status {
        "Learning" => k.learning(key),
        "Listed" => matches!(k.now(key), Some(2..=5)),
        "Mature" => k.now(key) == Some(0),
        "Not known" => k.now(key).is_none() && !k.learning(key),
        _ => true,
    }
}
fn facts(h: &Hard, k: &known::Known, end: i32) -> String {
    let last = h.looks[h.looks.len() - 1];
    let mut s = format!(
        "{} on {} in {} · {} in the last {RECENT} days\nLast on {} · {}",
        plural(h.looks.len(), "lookup"),
        plural(h.days, "day"),
        plural(h.books, "book"),
        plural(h.recent, "repeat"),
        date(last.day),
        k.label(h.key)
    );
    if let Some(m) = h.matured {
        s += &format!(
            " since {} ({}), {} after that",
            date(m),
            plural((end - m).max(0) as usize, "day"),
            plural(h.after, "lookup")
        )
    }
    s
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let d = load(x, None)?;
    let k = known::Known::load(x.c, x.lang, x.end)?;
    let all = rank(&d, &k, x.end);
    if !x.text("open", "").is_empty() {
        return word(x, s, &d, &k, &all, rows);
    }
    rows.push(head("Words you keep looking up"));
    rows.push(line(format!(
        "Looked up on at least two days. The same word reopened within a minute counts once.\nOrder · one point for each day with a lookup, each further book and each repeat in the last {RECENT} days."
    )));
    rows.push(choices(x.v, "status", &STATUS));
    let status = x.text("status", "All");
    paginate(
        rows,
        x.v,
        all.iter()
            .filter(|h| fits(&k, h.key, status))
            .map(|h| {
                json!({"label":format!("{} · {}\n{}",h.word,plural(h.score(),"point"),facts(h,&k,x.end)),
                    "patch":{"open":h.key,"page":0}})
            })
            .collect(),
    );
    let shown = all
        .iter()
        .filter(|h| fits(&k, h.key, status))
        .collect::<Vec<_>>();
    Ok(boards::difficult(x, s, &d, &k, &shown))
}
fn word(
    x: &Ctx,
    s: &Shelf,
    d: &Data,
    k: &known::Known,
    all: &[Hard],
    rows: &mut Vec<Value>,
) -> Result<Value> {
    let key = x.text("open", "");
    rows.push(buttons(vec![button(
        "All words",
        json!({"open":"","page":0,"undo":null}),
        false,
    )]));
    let looks = d.looks.iter().filter(|l| l.key == key).collect::<Vec<_>>();
    let shown = looks.last().map_or(key, |l| l.word.as_str());
    let board = boards::difficult_word(x, k, key, shown, all.iter().find(|h| h.key == key));
    rows.push(head(shown));
    rows.push(line(match all.iter().find(|h| h.key == key) {
        Some(h) => format!(
            "{}\n{} = {} + {} + {}",
            facts(h, k, x.end),
            plural(h.score(), "point"),
            plural(h.days, "day"),
            plural(h.books - 1, "further book"),
            plural(h.recent, "recent repeat")
        ),
        None => format!("{} · {}", plural(looks.len(), "lookup"), k.label(key)),
    }));
    let title = |id: &str| {
        s.find(id)
            .map_or_else(|| "Removed book".into(), |i| s.books[i].info.title.clone())
    };
    // Lookups first: those are the sentences that caused trouble.
    let mut at = Map::<(String, Place), (i32, bool)>::new();
    for l in &looks {
        if let Some(p) = l.place {
            at.insert((l.book.clone(), p), (l.day, true));
        }
    }
    let aliases = x.aliases()?;
    let mut stmt = x.c.prepare(
        "SELECT p.day,p.book,p.offsets,json_extract(e.payload,'$.extra.chapter'),json_extract(e.payload,'$.extra.paragraph'),json_extract(e.payload,'$.extra.start')
         FROM encounters p JOIN events e ON e.origin=p.origin AND e.id=p.id WHERE p.lang=?1 AND p.word=?2 AND p.day<=?3 ORDER BY p.at_ms DESC LIMIT 200",
    )?;
    let mut spellings = looks.iter().map(|l| l.word.clone()).collect::<Set<_>>();
    spellings.insert(key.to_owned());
    let zh_keys = Set::from([hanstat_reading_core::knowledge::fold(key, true)]);
    if let Some(extra) = known::zh_posting_forms(x.c, x.lang, &zh_keys)?
        .remove(&hanstat_reading_core::knowledge::fold(key, true))
    {
        spellings.extend(extra);
    }
    for w in spellings {
        for row in stmt.query_map(params![x.lang, w, x.end], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                [r.get::<_, u32>(3)?, r.get(4)?, r.get(5)?],
            ))
        })? {
            let (day, id, offsets, [c, p, start]) = row?;
            let id = aliases.get(&id).cloned().unwrap_or(id);
            for o in serde_json::from_str::<Vec<u32>>(&offsets)? {
                at.entry((id.clone(), (c, p, start + o)))
                    .or_insert((day, false));
            }
        }
    }
    let mut at = at.into_iter().collect::<Vec<_>>();
    at.sort_by(|a, b| (b.1.1, b.1.0, &b.0).cmp(&(a.1.1, a.1.0, &a.0)));
    let here = at.first().map(|a| a.0.clone());
    let mut b = vec![
        json!({"label":"Saved word","action":"saved","word":shown}),
        item("Word history".into(), key),
    ];
    if let Some((id, p)) = &here {
        b.push(example(shown, id, *p, "Add latest as example"))
    }
    rows.push(buttons(b));
    rows.push(status(x, k, key, shown)?);
    rows.push(head("Where you met it"));
    if at.is_empty() {
        rows.push(line(
            "No places recorded. Detailed reading history keeps them from now on.",
        ));
        return Ok(board);
    }
    paginate(
        rows,
        x.v,
        at.into_iter()
            .map(|((id, p), (day, looked))| {
                let mut r = line(format!(
                    "{} · {} · chapter {}{}",
                    date(day),
                    title(&id),
                    p.0 + 1,
                    if looked { " · looked up" } else { "" }
                ));
                r["buttons"] = json!([passage(&id, p), example(shown, &id, p, "Add as example")]);
                excerpt(r, &id, p)
            })
            .collect(),
    );
    Ok(board)
}
pub(in super::super) fn example(word: &str, book: &str, p: Place, label: &str) -> Value {
    let mut b = passage(book, p);
    b["label"] = json!(label);
    b["action"] = json!("example");
    b["word"] = json!(word);
    b
}
/// What the vocabulary controls did to it before, so a change can be taken back.
pub(in super::super) fn status(x: &Ctx, k: &known::Known, key: &str, shown: &str) -> Result<Value> {
    let mark = |label: &str, to: &str, patch: Value| json!({"label":label,"action":"mark","word":shown,"to":to,"patch":patch});
    let undo = x.text("undo", "");
    if !undo.is_empty() {
        return Ok(json!({"label":format!("Now {}.",k.label(key)),
            "buttons":[mark("Undo",undo,json!({"undo":null}))]}));
    }
    let by_hand: Option<String> =
        x.c.query_row(
            "SELECT status FROM membership WHERE lang=? AND source='manual' AND word=?",
            params![x.lang, key],
            |r| r.get(0),
        )
        .optional()?;
    let before = match by_hand.as_deref() {
        Some("Unknown") => "unknown",
        Some("Listed") => "known",
        _ => "clear",
    };
    let sure = x.text("confirm", "") == key;
    Ok(match k.now(key) {
        Some(0 | 1) => line(format!(
            "This word is {}. The label follows your cards, so change them in Anki if it no longer fits.",
            k.label(key)
        )),
        Some(_) if sure => {
            json!({"label":format!("{shown} is {}. Mark it unknown? Coverage and goals that count it will change. Your books and cards stay as they are.",k.label(key)),
            "buttons":[mark("Mark unknown","unknown",json!({"undo":before,"confirm":null})),button("Cancel",json!({"confirm":null}),false)]})
        }
        Some(_) => buttons(vec![button("Mark unknown…", json!({"confirm":key}), false)]),
        None => buttons(vec![mark("Mark known", "known", json!({"undo":before}))]),
    })
}

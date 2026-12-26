//! Rereading. A pass is everything read for the same time around: text that was
//! already read in one pass belongs to the next.
//!
//! **Passes.** Sessions stay whole. One goes to the first pass in which less than
//! half of its text had been read, never to one before an explicit start. Going
//! back less than [`BACK`] units, about the pages open when a book is opened
//! again, is not a reread and stays in the pass of the session before.
//!
//! **Comparison.** Only text both passes read silently, in sessions that are not
//! probably skipped or left open. A session that also covered other text gives
//! its time in proportion, which makes the time an estimate. Two editions are
//! compared only when their words stand at the same places.
use super::*;
use time::{merge, shared};

const BACK: f64 = 1000.;
/// Share of words that must stand at the same place in another edition.
const ALIGNED: f64 = 0.9;

struct Piece {
    event: (String, i64),
    root: String,
    day: i32,
    at: i64,
    /// The id the text was read under, before any rekey.
    edition: String,
    place: (u32, u32),
    range: Span,
    units: f64,
}
type Cover = Map<(u32, u32), Vec<Span>>;
fn cover<'a>(all: impl Iterator<Item = &'a Piece>) -> Cover {
    let mut out = Cover::new();
    for p in all {
        out.entry(p.place).or_default().push(p.range)
    }
    for v in out.values_mut() {
        *v = merge(std::mem::take(v))
    }
    out
}
impl Piece {
    /// The share of its units that `c` holds.
    fn inside(&self, c: &Cover) -> f64 {
        let n = c
            .get(&self.place)
            .map_or(0, |v| shared(v, self.range.0, self.range.1));
        self.units * n as f64 / (self.range.1 - self.range.0).max(1) as f64
    }
}
struct Atom {
    pieces: Vec<Piece>,
    at: i64,
}
impl Atom {
    fn units(&self) -> f64 {
        self.pieces.iter().map(|p| p.units).sum()
    }
}
#[derive(Default)]
struct Pass {
    atoms: Vec<Atom>,
    cover: Cover,
    started: bool,
}
impl Pass {
    fn pieces(&self) -> impl Iterator<Item = &Piece> {
        self.atoms.iter().flat_map(|a| &a.pieces)
    }
    fn days(&self) -> (i32, i32) {
        let d = |f: fn(i32, i32) -> i32| self.pieces().map(|p| p.day).reduce(f).unwrap_or(0);
        (d(i32::min), d(i32::max))
    }
}
/// The text read in each book, by session.
fn read(x: &Ctx, only: Option<&str>) -> Result<Map<String, Vec<Atom>>> {
    // Scan via `by_lang_kind_day_at` without SQL ORDER BY (avoids temp B-tree
    // sorting rows before json_extract); sort compact Pieces by (at, seq) in Rust.
    let mut stmt = x.c.prepare(
        "SELECT e.seq,e.origin,e.id,e.session,e.day,e.at_ms,e.book,coalesce(a.book,e.book),
         json_extract(payload,'$.extra.chapter'),json_extract(payload,'$.extra.paragraph'),
         json_extract(payload,'$.extra.start'),json_extract(payload,'$.extra.end'),json_extract(payload,'$.extra.units')
         FROM events e LEFT JOIN aliases a ON a.old=e.book
         WHERE e.lang=?1 AND e.kind='span' AND e.day<=?2 AND (?3 IS NULL OR coalesce(a.book,e.book)=?3)
         AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
    )?;
    let mut fetched = Vec::new();
    for row in stmt.query_map(params![x.lang, x.end, only], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(7)?,
            Piece {
                event: (r.get(1)?, r.get(2)?),
                root: root(&r.get::<_, String>(3)?).to_owned(),
                day: r.get(4)?,
                at: r.get(5)?,
                edition: r.get(6)?,
                place: (r.get(8)?, r.get(9)?),
                range: (r.get(10)?, r.get(11)?),
                units: r.get(12)?,
            },
        ))
    })? {
        fetched.push(row?);
    }
    fetched.sort_by_key(|x| (x.2.at, x.0));
    let mut out = Map::<String, Vec<Atom>>::new();
    let mut slot = Map::<(String, String), usize>::new();
    for (_, book, p) in fetched {
        let atoms = out.entry(book.clone()).or_default();
        let i = *slot.entry((book, p.root.clone())).or_insert_with(|| {
            atoms.push(Atom {
                pieces: vec![],
                at: p.at,
            });
            atoms.len() - 1
        });
        atoms[i].pieces.push(p)
    }
    Ok(out)
}
fn split(atoms: Vec<Atom>, starts: &[i64]) -> Vec<Pass> {
    let mut out: Vec<Pass> = vec![Pass::default()];
    let (mut floor, mut last) = (0, 0);
    let mut starts = starts.iter().peekable();
    for a in atoms {
        while starts.next_if(|t| **t <= a.at).is_some() {
            if out.iter().any(|p| !p.atoms.is_empty()) {
                // Two starts without reading in between are one.
                if out.last().is_some_and(|p| !p.atoms.is_empty()) {
                    out.push(Pass::default())
                }
                floor = out.len() - 1;
                out[floor].started = true
            }
        }
        let all = a.units();
        let old = |p: &Pass| a.pieces.iter().map(|q| q.inside(&p.cover)).sum::<f64>();
        let back = last >= floor && (all / 2. ..BACK).contains(&old(&out[last]));
        let i = if back {
            last
        } else {
            (floor..out.len())
                .find(|i| old(&out[*i]) < all / 2.)
                .unwrap_or(out.len())
        };
        last = i;
        if i == out.len() {
            out.push(Pass::default())
        }
        let p = &mut out[i];
        for (k, mut v) in cover(a.pieces.iter()) {
            let e = p.cover.entry(k).or_default();
            e.append(&mut v);
            *e = merge(std::mem::take(e))
        }
        p.atoms.push(a)
    }
    out.retain(|p| !p.atoms.is_empty());
    out
}
/// One side of a comparison, over the common text.
#[derive(Default, Clone)]
pub(super) struct Side {
    pub units: f64,
    pub ms: f64,
    /// Some of its sessions also covered other text.
    pub estimate: bool,
    /// Lookups in the common text, when all of them are known.
    pub looks: Option<usize>,
    pub days: Option<(i32, i32)>,
    pub known: [f64; 2],
    pub words: f64,
    /// The last moment before this side was read.
    before: i64,
}
impl Side {
    pub fn pace(&self) -> Option<f64> {
        (self.ms >= 60_000. && self.units > 0.).then_some(self.units * 60_000. / self.ms)
    }
    pub fn density(&self) -> Option<f64> {
        self.looks
            .filter(|_| self.units > 0.)
            .map(|n| n as f64 * 1000. / self.units)
    }
}
/// Silent sessions of this pass whose time can be trusted.
fn usable<'a>(p: &'a Pass, by: &Map<&str, Vec<&'a Session>>) -> Vec<&'a Piece> {
    p.pieces()
        .filter(|q| {
            by.get(q.root.as_str()).is_some_and(|v| {
                v.iter().any(|s| {
                    s.day == q.day && s.mode == Mode::Silent && matches!(s.out, None | Some(SHORT))
                })
            })
        })
        .collect()
}
fn common(a: &Cover, b: &Cover) -> Cover {
    let mut out = Cover::new();
    for (k, v) in a {
        let Some(w) = b.get(k) else { continue };
        let both = v
            .iter()
            .flat_map(|p| w.iter().map(|q| (p.0.max(q.0), p.1.min(q.1))))
            .filter(|p| p.1 > p.0)
            .collect::<Vec<_>>();
        if !both.is_empty() {
            out.insert(*k, both);
        }
    }
    out
}
type Tokens = Map<(u32, u32, u32), String>;
/// The words of `pieces` that start inside `c`.
fn tokens(x: &Ctx, pieces: &[&Piece], c: &Cover) -> Result<Tokens> {
    // The words were stored right after the text they stand in.
    let mut stmt = x.c.prepare(
        "SELECT p.word,p.offsets FROM postings p JOIN events e ON e.seq=p.event
         WHERE e.origin=?1 AND e.id=?2+1 AND e.kind='encounter'",
    )?;
    let mut out = Tokens::new();
    for p in pieces {
        let Some(v) = c.get(&p.place) else { continue };
        for row in stmt.query_map(params![p.event.0, p.event.1], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (w, raw) = row?;
            for o in serde_json::from_str::<Vec<i64>>(&raw)? {
                let at = p.range.0 + o;
                if shared(v, at, at + 1) > 0 {
                    out.insert((p.place.0, p.place.1, at as u32), w.clone());
                }
            }
        }
    }
    Ok(out)
}
pub(super) struct Compared {
    /// By chapter, then the whole.
    pub chapters: Map<u32, [Side; 2]>,
    pub all: [Side; 2],
    now: Option<f64>,
    /// Where the common text of each chapter begins.
    pub places: Map<u32, Place>,
}
/// What two passes did with the same text, or why that cannot be said.
fn compare(
    x: &Ctx,
    s: &Shelf,
    d: &Data,
    k: &known::Known,
    id: &str,
    a: &Pass,
    b: &Pass,
) -> Result<std::result::Result<Compared, String>> {
    let mut by = Map::<&str, Vec<&Session>>::new();
    for s in d.sessions.iter().filter(|s| s.book == id) {
        by.entry(root(&s.id)).or_default().push(s)
    }
    let used = [usable(a, &by), usable(b, &by)];
    let covers = [0, 1].map(|i| cover(used[i].iter().copied()));
    let both = common(&covers[0], &covers[1]);
    if both.is_empty() {
        return Ok(Err(
            "These passes share no text that was read silently at a normal pace.".into(),
        ));
    }
    let words = [tokens(x, &used[0], &both)?, tokens(x, &used[1], &both)?];
    let editions = [0, 1].map(|i| {
        used[i]
            .iter()
            .map(|p| p.edition.as_str())
            .collect::<Set<_>>()
    });
    if editions[0] != editions[1] {
        let same = words[0]
            .iter()
            .filter(|(k, w)| words[1].get(k) == Some(w))
            .count();
        let most = words[0].len().max(words[1].len());
        if most == 0 || (same as f64) < ALIGNED * most as f64 {
            return Ok(Err("The book was replaced by another edition between these passes, and its text does not line up. They are not compared.".into()));
        }
    }
    let shelf = s.find(id).map(|i| s.terms(i)).transpose()?;
    let mut out = Compared {
        chapters: Map::new(),
        all: Default::default(),
        now: None,
        places: Map::new(),
    };
    for ((c, p), v) in &both {
        out.places.entry(*c).or_insert((*c, *p, v[0].0 as u32));
    }
    let mut today = (0., 0.);
    for i in 0..2 {
        // What was known when this side began.
        let before = used[i].iter().map(|p| p.at).min().unwrap_or(0) - 1;
        let start = used[i]
            .iter()
            .filter_map(|p| by[p.root.as_str()].iter().map(|s| s.start).min())
            .min()
            .unwrap_or(before);
        let mut read = Map::<(&str, i32), (f64, Map<u32, f64>)>::new();
        for p in &used[i] {
            let n = p.inside(&both);
            let e = read.entry((&p.root, p.day)).or_default();
            e.0 += p.units;
            if n > 0. {
                *e.1.entry(p.place.0).or_default() += n;
                let side = &mut out.chapters.entry(p.place.0).or_default()[i];
                side.units += n;
                side.days = Some(
                    side.days
                        .map_or((p.day, p.day), |d| (d.0.min(p.day), d.1.max(p.day))),
                );
            }
        }
        // `None` once a session could hide a lookup.
        let mut looks = Some(Map::<u32, usize>::new());
        for ((r, day), (all, chapters)) in read {
            if chapters.is_empty() {
                continue;
            }
            let Some(s) = by[r].iter().find(|s| s.day == day) else {
                continue;
            };
            let whole = all.max(s.units as f64).max(1.);
            out.all[i].estimate |= chapters.iter().map(|c| c.1).sum::<f64>() < whole * 0.99;
            for (c, n) in &chapters {
                let side = &mut out.chapters.get_mut(c).unwrap()[i];
                side.ms += s.ms as f64 * n / whole;
                side.estimate |= *n < whole * 0.99;
            }
            if !s.watched || s.looks.iter().any(|l| d.looks[*l].place.is_none()) {
                looks = None
            }
            if let Some(m) = &mut looks {
                for (c, p, o) in s.looks.iter().filter_map(|l| d.looks[*l].place) {
                    if both
                        .get(&(c, p))
                        .is_some_and(|v| shared(v, i64::from(o), i64::from(o) + 1) > 0)
                    {
                        *m.entry(c).or_default() += 1
                    }
                }
            }
        }
        for (c, sides) in &mut out.chapters {
            sides[i].looks = looks.as_ref().map(|m| m.get(c).copied().unwrap_or(0));
            sides[i].before = start
        }
        for ((c, ..), w) in &words[0] {
            let key = known::key(x.l, w);
            let term = shelf.as_ref().and_then(|t| t.get(key.as_str()));
            let (then, now) = (k.at(&key, start).is_some(), k.now(&key).is_some());
            // An unknown name is outside the count, as everywhere.
            let name = term.is_some_and(|t| t.name);
            let side = &mut out.chapters.entry(*c).or_default()[i];
            if then || !name {
                side.words += 1.;
                side.known[0] += f64::from(u8::from(then));
            }
            if i == 1 && (now || !name) {
                today.1 += 1.;
                today.0 += f64::from(u8::from(now))
            }
        }
        // Coverage is unknown for days before the vocabulary was.
        if k.first.is_none_or(|f| start < f.1) {
            for sides in out.chapters.values_mut() {
                sides[i].words = 0.
            }
        }
    }
    for sides in out.chapters.values() {
        for i in 0..2 {
            let (o, s) = (&mut out.all[i], &sides[i]);
            o.units += s.units;
            o.ms += s.ms;
            o.words += s.words;
            o.known[0] += s.known[0];
            o.before = s.before;
            o.days = match (o.days, s.days) {
                (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                (a, b) => a.or(b),
            };
        }
    }
    for i in 0..2 {
        out.all[i].looks = out.chapters.values().map(|s| s[i].looks).sum()
    }
    out.now = (today.1 > 0.).then_some(100. * today.0 / today.1);
    Ok(Ok(out))
}
/// Passes that went over the text of the one before clearly better: the day each
/// ended, and its book. Small overlaps and other editions say nothing.
pub(in super::super) fn better(
    x: &Ctx,
    s: &Shelf,
    d: &Data,
    k: &known::Known,
) -> Result<Vec<(i32, String)>> {
    let mut starts = Map::<String, Vec<i64>>::new();
    for r in records::all(x.c, x.lang, "reread")?.values() {
        if let (Some(b), Some(at)) = (r.value["book"].as_str(), r.value["at"].as_i64()) {
            starts.entry(b.into()).or_default().push(at)
        }
    }
    starts.values_mut().for_each(|v| v.sort());
    let mut out = vec![];
    for (id, atoms) in read(x, None)? {
        let passes = split(atoms, starts.get(&id).map_or(&[], Vec::as_slice));
        for w in passes.windows(2) {
            let Ok(c) = compare(x, s, d, k, &id, &w[0], &w[1])? else {
                continue;
            };
            let [a, b] = &c.all;
            if a.units.min(b.units) < 3. * BACK {
                continue;
            }
            let faster = matches!((a.pace(), b.pace()), (Some(p), Some(q)) if q >= 1.05 * p);
            let easier =
                matches!((a.density(), b.density()), (Some(p), Some(q)) if p > 0. && q <= 0.9 * p);
            if faster || easier {
                out.push((w[1].days().1, id.clone()))
            }
        }
    }
    Ok(out)
}
/// Whole minutes, so that two times and their difference add up.
fn near(ms: f64) -> String {
    duration(if ms < 60_000. {
        ms
    } else {
        (ms / 60_000.).round() * 60_000.
    } as i64)
}
fn span((from, to): (i32, i32)) -> String {
    if from == to {
        date(from)
    } else {
        format!("{} → {}", date(from), date(to))
    }
}
fn figures(x: &Ctx, s: &Side) -> String {
    let unit = x.l.spec().count_unit;
    let mut out = format!("{} {}", count(s.units.round() as u64), unit.plural());
    if let Some(p) = s.pace() {
        out += &format!(
            " in {}{} · {} {}",
            if s.estimate { "about " } else { "" },
            near(s.ms),
            count(p.round() as u64),
            unit.speed_short()
        )
    }
    out += &match (s.looks, s.density()) {
        (Some(n), Some(v)) => format!(" · {} ({v:.1} per 1,000)", plural(n, "lookup")),
        _ => " · lookups not fully recorded".into(),
    };
    if s.words > 0. {
        out += &format!(" · {:.1}% known then", 100. * s.known[0] / s.words)
    }
    out
}
fn difference(s: &[Side; 2]) -> Option<String> {
    let [a, b] = s;
    let mut out = vec![];
    if let (Some(p), Some(q)) = (a.pace(), b.pace()) {
        out.push(format!("{:+.0}% pace", 100. * (q / p - 1.)));
        // The same amount of text at both paces.
        let saved = b.units * (60_000. / p - 60_000. / q);
        if saved.abs() >= 60_000. {
            out.push(format!(
                "{}{} {}",
                if a.estimate || b.estimate {
                    "about "
                } else {
                    ""
                },
                near(saved.abs()),
                if saved > 0. { "less" } else { "more" }
            ))
        }
    }
    if let (Some(p), Some(q)) = (a.density(), b.density()) {
        out.push(format!("{:+.1} lookups per 1,000", q - p))
    }
    if a.words > 0. && b.words > 0. {
        out.push(format!(
            "{:+.1} points of coverage",
            100. * (b.known[0] / b.words - a.known[0] / a.words)
        ))
    }
    (!out.is_empty()).then(|| out.join(" · "))
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let mut id = x.text("book", "").to_owned();
    let mut starts = Map::<String, Vec<(i64, String)>>::new();
    for (key, r) in records::all(x.c, x.lang, "reread")? {
        if let (Some(b), Some(at)) = (r.value["book"].as_str(), r.value["at"].as_i64()) {
            starts.entry(b.into()).or_default().push((at, key))
        }
    }
    starts.values_mut().for_each(|v| v.sort());
    let moments = |id: &str| {
        starts
            .get(id)
            .into_iter()
            .flatten()
            .map(|s| s.0)
            .collect::<Vec<_>>()
    };
    let title = |id: &str| {
        s.find(id)
            .map_or_else(|| "Removed book".into(), |i| s.books[i].info.title.clone())
    };
    if id.is_empty() {
        let before = rows.len();
        rows.push(head("Books you read more than once"));
        rows.push(line("A new pass starts when a session goes over text you already read, or when you start one yourself on the book's page here. This needs detailed reading history."));
        let mut all = read(x, None)?
            .into_iter()
            .map(|(id, atoms)| {
                let last = atoms.iter().map(|a| a.at).max();
                let p = split(atoms, &moments(&id));
                (p.len(), last, id, p)
            })
            .collect::<Vec<_>>();
        all.sort_by_key(|a| std::cmp::Reverse((a.0 > 1, a.1)));
        // The latest reread is the answer until another book is asked for.
        if x.v["choose"] != true
            && let Some(a) = all.first().filter(|a| a.0 > 1)
        {
            rows.truncate(before);
            id = a.2.clone();
        }
        if id.is_empty() {
            let board = boards::reread_books(
            &all.iter()
                .map(|(n, _, id, p)| {
                    let when = span((p[0].days().0, p[p.len() - 1].days().1));
                    (*n, json!({"cover":id,"title":title(id),"plain":true,"sub":when,"value":plural(*n, "pass").replace("passs", "passes"),"tone":"lavender",
                        "button":button("Compare", json!({"book":id,"choose":null,"page":0,"pass_a":null,"pass_b":null,"ch":null}), false)}))
                })
                .collect::<Vec<_>>(),
        );
            paginate(
                rows,
                x.v,
                all.iter()
                    .map(|(n, _, id, p)| {
                        let (from, to) = (p[0].days().0, p[p.len() - 1].days().1);
                        let mut r = book(
                            id,
                            format!(
                                "{}\n{} · {}",
                                title(id),
                                plural(*n, "pass").replace("passs", "passes"),
                                span((from, to))
                            ),
                            vec![],
                        );
                        r["patch"] = json!({"book":id,"page":0,"pass_a":null,"pass_b":null});
                        r
                    })
                    .collect(),
            );
            return Ok(board);
        }
    }
    let id = id.as_str();
    rows.push(buttons(vec![button(
        "All books",
        json!({"book":"","choose":true,"page":0}),
        false,
    )]));
    let passes = read(x, Some(id))?
        .remove(id)
        .map(|v| split(v, &moments(id)))
        .unwrap_or_default();
    rows.push(book(
        id,
        title(id),
        vec![
            read_button(id),
            send("Start a reread now", json!({"do":"reread","book":id})),
        ],
    ));
    let mut starting = false;
    if let Some((at, key)) = starts.get(id).and_then(|v| v.last())
        && passes
            .last()
            .is_none_or(|p| p.atoms.iter().all(|a| a.at < *at))
    {
        starting = true;
        rows.push(json!({"label":"A reread starts with the next page you read.","buttons":[send("Undo",json!({"do":"drop_reread","id":key}))]}))
    }
    let say = |passes: Vec<String>,
               pair,
               outcome: std::result::Result<&Compared, String>,
               seen,
               starting| {
        Ok(boards::reread(
            x,
            boards::Reread {
                id,
                title: title(id),
                passes,
                pair,
                outcome,
                seen,
                starting,
            },
        ))
    };
    if passes.is_empty() {
        rows.push(line("No recorded text for this book yet. Detailed reading history keeps it from the day it is turned on."));
        return say(vec![], (0, 0), Err("No recorded text for this book yet. Detailed reading history keeps it from the day it is turned on.".into()), None, starting);
    }
    let last = passes.len() - 1;
    let pick = |key: &str, default: usize| (x.num(key, default as i32).max(0) as usize).min(last);
    let (a, b) = (pick("pass_a", 0), pick("pass_b", last));
    let when = passes.iter().map(|p| span(p.days())).collect::<Vec<_>>();
    let mut seen = None;
    for (i, p) in passes.iter().enumerate() {
        let from = p.days().0;
        let units = p.pieces().map(|p| p.units).sum::<f64>();
        let begin = d_start(x, &p.atoms[0])?;
        let mut r = line(format!(
            "Pass {} · {} · {} · {} {}{}",
            i + 1,
            span(p.days()),
            plural(p.atoms.len(), "session"),
            count(units.round() as u64),
            x.l.spec().count_unit.plural(),
            if p.started { " · started by you" } else { "" }
        ));
        let mut b = vec![];
        if known::Known::load(x.c, x.lang, x.today)?
            .first
            .is_some_and(|f| begin >= f.1)
        {
            if i == a {
                seen = Some(
                    json!({"label":"View first pass","action":"overlay","book":id,"at":begin,"day":date(from)}),
                )
            }
            b.push(json!({"label":"Highlight words I didn’t know then","action":"overlay","book":id,"at":begin,"day":date(from)}))
        }
        if p.started
            && let Some((_, key)) = starts
                .get(id)
                .and_then(|v| v.iter().rev().find(|s| s.0 <= p.atoms[0].at))
        {
            b.push(send(
                "Remove this start",
                json!({"do":"drop_reread","id":key}),
            ))
        }
        r["buttons"] = json!(b);
        rows.push(r)
    }
    if passes.len() < 2 {
        rows.push(line(
            "Read once so far. Another pass can be compared with this one.",
        ));
        return say(
            when,
            (a, b),
            Err("Another pass can be compared with this one.".into()),
            None,
            starting,
        );
    }
    if passes.len() > 2 {
        for (key, now, label) in [("pass_a", a, "Compare"), ("pass_b", b, "with")] {
            rows.push(json!({"label":label,"buttons":(0..passes.len()).map(|i|button(format!("Pass {}",i+1),json!({(key):i,"page":0}),i==now)).collect::<Vec<_>>()}))
        }
    }
    if a == b {
        rows.push(line("Choose two different passes."));
        return say(
            when,
            (a, b),
            Err("Choose two different passes.".into()),
            None,
            starting,
        );
    }
    let d = load(x, Some(s))?;
    let k = known::Known::load(x.c, x.lang, x.today)?;
    rows.push(head(format!(
        "Pass {} and pass {}, the same text",
        a + 1,
        b + 1
    )));
    let c = match compare(x, s, &d, &k, id, &passes[a], &passes[b])? {
        Ok(c) => c,
        Err(why) => {
            rows.push(line(why.clone()));
            return say(when, (a, b), Err(why), None, starting);
        }
    };
    for (i, n) in [(0, a), (1, b)] {
        rows.push(line(format!("Pass {} · {}", n + 1, figures(x, &c.all[i]))))
    }
    if let Some(t) = difference(&c.all) {
        rows.push(line(format!("Difference · {t}")))
    }
    if let Some(n) = c.now {
        rows.push(line(format!("{n:.1}% of this text is known today.")))
    }
    let mut notes = vec!["Only text that both passes read silently is compared.".to_string()];
    if c.all.iter().any(|s| s.estimate) {
        notes.push("Some sessions also covered other text. Their time is shared out by length, so times here are estimates.".into())
    } else if c.chapters.values().flatten().any(|s| s.estimate) {
        notes.push(
            "Times by chapter are estimates, because a session’s time is shared out by length."
                .into(),
        )
    }
    let [p, q] = [0, 1].map(|i| c.all[i].units);
    if (p - q).abs() > 0.02 * p.max(q) {
        notes.push("Text gone over twice in one pass counts twice.".into())
    }
    rows.push(line(notes.join(" ")));
    rows.push(head("By chapter"));
    paginate(
        rows,
        x.v,
        c.chapters
            .iter()
            .filter(|(_, s)| s.iter().all(|s| s.units > 0.))
            .map(|(n, s)| {
                line(format!(
                    "Chapter {}\nPass {} · {}\nPass {} · {}{}",
                    n + 1,
                    a + 1,
                    figures(x, &s[0]),
                    b + 1,
                    figures(x, &s[1]),
                    difference(s).map_or_else(String::new, |t| format!("\nDifference · {t}"))
                ))
            })
            .collect(),
    );
    say(when, (a, b), Ok(&c), seen, starting)
}
fn read_button(id: &str) -> Value {
    ui::read(id)
}
/// When a session began, not when its first page was turned.
fn d_start(x: &Ctx, a: &Atom) -> Result<i64> {
    let from: Option<i64> = x.c.query_row(
        "SELECT min(started) FROM native WHERE session=? AND started>0",
        [&a.pieces[0].root],
        |r| r.get(0),
    )?;
    Ok(from.unwrap_or(a.at).min(a.at))
}

//! Pages about the reading itself. All of them rest on one list of sessions.
//!
//! **Eligible.** A session counts towards a pace when it has active time, counted
//! text and at least two minutes, and its pace is neither above three times nor
//! below a quarter of the usual one in its mode. The rest is listed with a reason.
//!
//! **Recorded.** A lookup is a popup that stayed open for a second. A session says
//! something about lookups only when it was recorded from start to end: the
//! reader wrote a `watch` event as it began, recording was not paused before it
//! ended, none of its lookups were erased, and another device's later events
//! have arrived.
//!
//! **Before the day.** Coverage is the book's coverage at the end of the previous
//! study day, so a word learned while reading does not count as known.
use super::{shelf::Shelf, time::Span, ui::*, *};
pub(super) mod boards;
mod comfort;
mod learned;
mod pace;
mod passes;
#[cfg(test)]
pub(super) mod tests;
pub(super) mod words;
use hanstat_stats::stats::format_int_commas as count;
pub(super) use passes::better;
pub(super) use words::status;

pub(super) const SHORT: &str = "under 2 minutes";
/// The same word reopened within this time is one lookup.
const AGAIN: i64 = 60_000;
/// A popup left open longer was not being read.
const OPEN: i64 = 120_000;
/// Less eligible time says nothing about a pace.
pub(super) const ENOUGH: i64 = 600_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Silent,
    Aloud,
    Mixed,
}
pub(super) const MODES: [&str; 4] = ["Silent", "Read aloud", "Mixed", "All modes"];
impl Mode {
    fn of(ms: i64, listening: i64) -> Self {
        let all = ms + listening;
        if listening * 10 <= all {
            Self::Silent
        } else if ms * 10 <= all {
            Self::Aloud
        } else {
            Self::Mixed
        }
    }
    pub fn name(self) -> &'static str {
        MODES[self as usize]
    }
    pub fn fits(self, chosen: &str) -> bool {
        chosen == MODES[3] || chosen == self.name()
    }
}
/// Chapter, paragraph and byte in the paragraph.
pub(super) type Place = (u32, u32, u32);
#[derive(Debug)]
pub(super) struct Look {
    pub at: i64,
    pub day: i32,
    pub key: String,
    pub word: String,
    pub book: String,
    pub root: String,
    pub place: Option<Place>,
    /// How long the popup was open, when it is known.
    pub open: Option<i64>,
    /// The word had been looked up before.
    pub again: bool,
}
#[derive(Debug)]
pub(super) struct Session {
    pub id: String,
    pub book: String,
    pub title: String,
    pub author: String,
    pub genre: String,
    pub day: i32,
    pub start: i64,
    pub end: i64,
    /// Active time, silent and listening.
    pub ms: i64,
    pub units: i64,
    pub mode: Mode,
    pub coverage: Option<f64>,
    /// Which third of the rated books it belongs to, plainest first.
    pub style: Option<usize>,
    /// Why it is not eligible.
    pub out: Option<&'static str>,
    pub paused: i64,
    /// Lookups were recorded from start to end.
    pub watched: bool,
    /// Indexes into [`Data::looks`].
    pub looks: Vec<usize>,
    /// Popups open during it, overlaps counted once.
    pub popup: i64,
}
impl Session {
    pub fn pace(&self) -> f64 {
        self.units as f64 * 60_000. / self.ms.max(1) as f64
    }
    /// Whether a pace says something: there was text, and not between pictures.
    pub fn paced(&self) -> bool {
        self.units > 0 && self.ms > 0 && !hanstat_stats::stats::is_comic(&self.book)
    }
    /// Reading time with the dictionary closed.
    pub fn closed(&self) -> i64 {
        (self.ms - self.popup).max(0)
    }
    /// Reading pace with the dictionary closed, or `None` when fewer than 10 s
    /// of non-popup time remained (avoids dividing by near-zero).
    pub fn closed_pace(&self) -> Option<f64> {
        let ms = self.closed();
        (ms >= 10_000 && self.units > 0).then_some(self.units as f64 * 60_000. / ms as f64)
    }
}
pub(super) struct Data {
    pub sessions: Vec<Session>,
    pub looks: Vec<Look>,
    /// Reading and listening that has no session, in milliseconds.
    pub loose: i64,
}
/// Sessions that pass midnight continue under another name.
pub(super) fn root(id: &str) -> &str {
    match id.rsplit_once("-d") {
        Some((a, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => a,
        _ => id,
    }
}
#[allow(clippy::type_complexity)]
pub(super) fn looks(
    x: &Ctx,
    aliases: &Map<String, String>,
) -> Result<(Vec<Look>, Map<String, Vec<Span>>)> {
    looks_between(x, aliases, i32::MIN, x.end)
}

#[allow(clippy::type_complexity)]
pub(super) fn looks_between(
    x: &Ctx,
    aliases: &Map<String, String>,
    from: i32,
    to: i32,
) -> Result<(Vec<Look>, Map<String, Vec<Span>>)> {
    // Query each kind via `by_lang_kind_day_at` without SQL ORDER BY so SQLite
    // never temp-sorts JSON `payload` blobs; sort compact parsed structs in Rust.
    struct RawLook {
        at: i64,
        seq: i64,
        day: i32,
        close: bool,
        word: String,
        book: String,
        session: String,
        occurrence: String,
        duration: u32,
        place: Option<Place>,
    }
    let lo = from.saturating_sub(1);
    let mut stmt = x.c.prepare(
        "SELECT seq,payload FROM events WHERE lang=?1 AND kind=?2 AND day BETWEEN ?3 AND ?4",
    )?;
    let mut raw_items: Vec<RawLook> = vec![];
    for kind in ["lookup", "close"] {
        let close = kind == "close";
        for row in stmt.query_map(params![x.lang, kind, lo, to], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })? {
            let (seq, raw) = row?;
            let f: events::Fact = serde_json::from_str(&raw)?;
            raw_items.push(RawLook {
                at: f.at,
                seq,
                day: f.day,
                close,
                word: f.word,
                book: f.book,
                session: f.session,
                occurrence: f.extra.occurrence,
                duration: f.extra.duration,
                place: (!close && f.extra.end > f.extra.start).then_some((
                    f.extra.chapter,
                    f.extra.paragraph,
                    f.extra.start,
                )),
            });
        }
    }
    raw_items.sort_by_key(|r| (r.at, r.seq));
    let mut out: Vec<Look> = vec![];
    let mut popups = Map::<String, Vec<Span>>::new();
    // By occurrence, and the last time a word was open in a session.
    let mut by = Map::<String, usize>::new();
    let mut last = Map::<(String, String), (i64, usize)>::new();
    let mut seen = Set::new();
    for f in raw_items {
        let key = known::key(x.l, &f.word);
        let slot = (root(&f.session).to_owned(), key.clone());
        if f.close {
            let ms = i64::from(f.duration).min(OPEN);
            let from = f.at - i64::from(f.duration);
            popups
                .entry(slot.0.clone())
                .or_default()
                .push((from, from + ms));
            if let Some(&i) = by.get(&f.occurrence) {
                out[i].open = Some(out[i].open.unwrap_or(0) + ms);
                last.insert(slot, (f.at, i));
            }
            continue;
        }
        if let Some((at, i)) = last.get_mut(&slot)
            && f.at - *at <= AGAIN
        {
            *at = f.at;
            by.insert(f.occurrence, *i);
            continue;
        }
        last.insert(slot.clone(), (f.at, out.len()));
        by.insert(f.occurrence, out.len());
        out.push(Look {
            at: f.at,
            day: f.day,
            again: !seen.insert(key.clone()),
            key,
            word: f.word,
            book: aliases.get(&f.book).cloned().unwrap_or(f.book),
            root: slot.0,
            place: f.place,
            open: None,
        });
    }
    Ok((out, popups))
}
/// Session roots recorded from their start, with the last moment covered.
fn watched(x: &Ctx) -> Result<Map<String, (i64, i64)>> {
    let own = meta(x.c, "device")?;
    let mut out = Map::new();
    // Erasing the text of a session keeps its lookups. Any other erasure may
    // have taken some.
    let texts =
        x.c.prepare("SELECT DISTINCT session FROM native WHERE lang=? AND session!=''")?
            .query_map([x.lang], |r| r.get::<_, String>(0))?
            .map(|s| s.map(|s| digest(format!("session:{s}"))))
            .collect::<rusqlite::Result<Set<_>>>()?;
    let mut gone = Map::<String, i64>::new();
    let mut stmt =
        x.c.prepare("SELECT origin,scope,through FROM erasures WHERE category=4 AND lang=?")?;
    for row in stmt.query_map([x.lang], |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })? {
        let (origin, scope, through) = row?;
        if !texts.contains(&scope) {
            let e = gone.entry(origin).or_default();
            *e = through.max(*e)
        }
    }
    // Each once, and only a device's last events: its clock may have moved a little.
    let mut latest = Map::<String, i64>::new();
    let mut stmt = x.c.prepare(
        "SELECT o.origin,(SELECT max(at_ms) FROM (SELECT at_ms FROM events e WHERE e.origin=o.origin AND e.category=4
          ORDER BY e.id DESC LIMIT 1000)) FROM (SELECT DISTINCT origin FROM sources) o",
    )?;
    for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
        if let (origin, Some(at)) = row? {
            latest.insert(origin, at);
        }
    }
    let mut stops = Map::<(String, String), i64>::new();
    let mut stmt = x.c.prepare(&format!(
        "SELECT session,origin,min(at_ms) FROM events WHERE {} GROUP BY session,origin",
        rare("'unwatch'"),
    ))?;
    for row in stmt.query_map([x.lang], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))? {
        let (key, at) = row?;
        stops.insert(key, at);
    }
    let mut stmt = x.c.prepare(&format!(
        "SELECT session,min(at_ms),origin,min(id) FROM events WHERE {} GROUP BY session,origin",
        rare("'watch'"),
    ))?;
    for row in stmt.query_map([x.lang], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })? {
        let (id, from, origin, number) = row?;
        let key = (id, origin);
        let stopped = stops.get(&key).copied();
        let (id, origin) = key;
        let latest = latest.get(&origin).copied().unwrap_or(from);
        if gone.get(&origin).is_some_and(|n| *n >= number) {
            continue;
        }
        // This device's own events are all here.
        let to = stopped.unwrap_or(if origin == own { i64::MAX } else { latest });
        out.insert(id, (from, to));
    }
    Ok(out)
}
#[cfg(target_os = "android")]
const DATA_CAP: usize = 1;
#[cfg(not(target_os = "android"))]
const DATA_CAP: usize = 2;
static KEPT: std::sync::Mutex<Vec<(String, std::sync::Arc<Data>)>> = std::sync::Mutex::new(vec![]);
pub(super) fn trim_memory() {
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
/// Every section reads these again for each filter, so the last ones are kept.
pub(super) fn load(x: &Ctx, shelf: Option<&Shelf>) -> Result<std::sync::Arc<Data>> {
    let key = format!(
        "{}/{}/{}/{}/{:?}",
        stamp(x.c)?,
        x.lang,
        x.today,
        x.end,
        shelf.map(Shelf::key)
    );
    let lock = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, d)) = lock().iter().find(|k| k.0 == key) {
        return Ok(d.clone());
    }
    let d = std::sync::Arc::new(gather(x, shelf)?);
    let mut kept = lock();
    while kept.len() >= DATA_CAP {
        kept.remove(0);
    }
    kept.push((key, d.clone()));
    Ok(d)
}
fn gather(x: &Ctx, shelf: Option<&Shelf>) -> Result<Data> {
    let aliases = x.aliases()?;
    let (looks, popups) = looks(x, &aliases)?;
    let watched = watched(x)?;
    let line = shelf
        .map(|s| s.timeline(x.c, x.lang, x.today))
        .transpose()?;
    // Difficulty is only meaningful among this Library's rated books.
    let mut rated = shelf
        .into_iter()
        .flat_map(|s| s.books.iter().filter_map(|b| b.info.style))
        .collect::<Vec<_>>();
    rated.sort_by(f32::total_cmp);
    let mut at = Map::<(String, i32), Vec<usize>>::new();
    for (i, l) in looks.iter().enumerate() {
        at.entry((l.root.clone(), l.day)).or_default().push(i)
    }
    let mut out: Vec<Session> = vec![];
    let mut stmt = x.c.prepare(
        "SELECT session,book,day,started,ended,ms,listening,units,heard FROM native
         WHERE lang=? AND day<=? AND session!='' ORDER BY started,session",
    )?;
    for row in stmt.query_map(params![x.lang, x.end], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i32>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            [r.get::<_, i64>(5)?, r.get(6)?, r.get(7)?, r.get(8)?],
        ))
    })? {
        let (id, book, day, start, end, [ms, listening, units, heard]) = row?;
        let book = aliases.get(&book).cloned().unwrap_or(book);
        let found = shelf.and_then(|s| Some((s, s.find(&book)?)));
        let info = found.map(|(s, i)| &s.books[i].info);
        let r = root(&id);
        let mine = at.remove(&(r.to_owned(), day)).unwrap_or_default();
        let popup = popups.get(r).map_or(0, |v| {
            time::shared(&time::merge(v.clone()), start, end.max(start))
        });
        let active = ms + listening;
        out.push(Session {
            title: info.map_or_else(
                || x.comic(&book).unwrap_or_else(|| "Removed book".into()),
                |i| i.title.clone(),
            ),
            author: info.map_or_else(String::new, |i| i.author.clone()),
            genre: info.map_or_else(String::new, |i| i.genre.clone()),
            coverage: line
                .as_ref()
                .zip(found)
                .and_then(|(t, (s, i))| {
                    (day >= t.first).then(|| t.at(s, i, (day - 1).max(t.first)))?
                })
                .map(|c| c.pct()),
            style: info
                .and_then(|i| i.style)
                .filter(|_| rated.len() >= 3)
                .map(|v| (rated.partition_point(|r| *r < v) * 3 / rated.len()).min(2)),
            // Two seconds: the tracker keeps whole ones and the reader ticks once a second.
            watched: watched
                .get(r)
                .is_some_and(|(a, b)| (*a <= start + 5_000 || id != r) && *b >= end),
            out: if active == 0 {
                Some("no active time")
            } else if hanstat_stats::stats::is_comic(&book) {
                Some("a comic, which has less text than a book")
            } else if units + heard == 0 {
                Some("time only, no counted text")
            } else if active < (hanstat_stats::stats::DAILY_SPEED_MIN_SECS * 1000.) as i64 {
                Some(SHORT)
            } else {
                None
            },
            mode: Mode::of(ms, listening),
            paused: (end - start - active).max(0),
            units: units + heard,
            ms: active,
            popup: popup.min(active),
            looks: mine,
            id,
            book,
            day,
            start,
            end,
        })
    }
    for m in [Mode::Silent, Mode::Aloud, Mode::Mixed] {
        let mut v = out
            .iter()
            .filter(|s| s.out.is_none() && s.mode == m)
            .map(Session::pace)
            .collect::<Vec<_>>();
        if v.len() < 5 {
            continue;
        }
        let usual = median(&mut v).unwrap_or_default();
        for s in out.iter_mut().filter(|s| s.out.is_none() && s.mode == m) {
            if s.pace() > usual * 3. {
                s.out = Some("probably skipped text")
            } else if s.pace() < usual / 4. {
                s.out = Some("probably left open")
            }
        }
    }
    let loose = x.c.query_row(
        "SELECT coalesce(sum(ms+listening),0) FROM native_days WHERE lang=? AND day<=? AND covered=0",
        params![x.lang, x.end],
        |r| r.get(0),
    )?;
    Ok(Data {
        sessions: out,
        looks,
        loose,
    })
}
/// Totals of some eligible sessions.
#[derive(Default)]
pub(super) struct Sum<'a> {
    pub n: usize,
    pub books: Set<&'a str>,
    pub ms: i64,
    pub units: i64,
    paces: Vec<f64>,
    /// Only sessions whose lookups were recorded.
    pub seen: usize,
    pub seen_ms: i64,
    pub seen_units: i64,
    pub looks: usize,
    pub again: usize,
    known: f64,
    known_units: i64,
}
impl<'a> Sum<'a> {
    /// `closed` leaves out the time a dictionary popup was open.
    pub fn of(d: &'a Data, all: impl Iterator<Item = &'a Session>, closed: bool) -> Self {
        let mut o = Self::default();
        for s in all {
            let ms = if closed {
                if s.closed() < 10_000 {
                    continue;
                }
                s.closed()
            } else {
                s.ms
            };
            o.n += 1;
            o.books.insert(&s.book);
            o.ms += ms;
            o.units += s.units;
            o.paces.push(s.units as f64 * 60_000. / ms as f64);
            if s.watched {
                o.seen += 1;
                o.seen_ms += s.ms;
                o.seen_units += s.units;
                o.looks += s.looks.len();
                o.again += s.looks.iter().filter(|i| d.looks[**i].again).count();
            }
            if let Some(c) = s.coverage {
                o.known += c * s.units as f64;
                o.known_units += s.units;
            }
        }
        o
    }
    pub fn average(&self) -> Option<f64> {
        (self.ms >= ENOUGH && self.units > 0)
            .then_some(self.units as f64 * 60_000. / self.ms as f64)
    }
    pub fn median(&self) -> Option<f64> {
        self.average()?;
        median(&mut self.paces.clone())
    }
    /// Lookups per 1,000 counted units.
    pub fn density(&self) -> Option<f64> {
        (self.seen_ms >= ENOUGH && self.seen_units > 0)
            .then_some(self.looks as f64 * 1000. / self.seen_units as f64)
    }
    pub fn coverage(&self) -> Option<f64> {
        (self.known_units > 0).then_some(self.known / self.known_units as f64)
    }
    pub fn facts(&self) -> String {
        format!(
            "{} · {} · {}",
            plural(self.n, "session"),
            plural(self.books.len(), "book"),
            duration(self.ms)
        )
    }
}
/// Bands of coverage, highest last. The last one includes 100%.
pub(super) const BANDS: [(f64, f64, &str); 5] = [
    (0., 85., "under 85% known"),
    (85., 90., "85–90% known"),
    (90., 95., "90–95% known"),
    (95., 98., "95–98% known"),
    (98., 101., "98% known or more"),
];
pub(super) const STYLES: [&str; 3] = [
    "Plainer third of your rated books",
    "Middle third",
    "Harder third",
];
pub(super) fn band(pct: f64) -> usize {
    BANDS.iter().rposition(|b| pct >= b.0).unwrap_or(0)
}
/// Buttons for the most read values of a filter, the chosen one always among them.
fn pick<'a>(
    x: &Ctx,
    key: &str,
    all: &str,
    values: impl Iterator<Item = (&'a str, i64)>,
) -> Option<Value> {
    let mut by = Map::<&str, i64>::new();
    for (v, ms) in values.filter(|v| !v.0.is_empty()) {
        *by.entry(v).or_default() += ms
    }
    let now = x.text(key, "");
    if by.len() < 2 && now.is_empty() {
        return None;
    }
    let mut v = by.into_iter().collect::<Vec<_>>();
    v.sort_by_key(|p| std::cmp::Reverse(p.1));
    let mut out = vec![button(all, json!({(key):"","page":0}), now.is_empty())];
    if !now.is_empty() && !v.iter().take(8).any(|p| p.0 == now) {
        out.push(button(now, json!({}), true))
    }
    out.extend(
        v.iter()
            .take(8)
            .map(|p| button(p.0, json!({(key):p.0,"page":0}), p.0 == now)),
    );
    Some(buttons(out))
}
/// Filters shared by the session pages.
fn filters(x: &Ctx, d: &Data, rows: &mut Vec<Value>) {
    rows.push(choices(x.v, "mode", &MODES));
    if let Some(s) = book_filter(x, d) {
        rows.push(json!({"label":format!("Only {}",s.title),"buttons":[button("All books",json!({"book":"","page":0}),false)]}))
    }
    rows.extend(pick(
        x,
        "who",
        "All authors",
        d.sessions.iter().map(|s| (s.author.as_str(), s.ms)),
    ));
    rows.extend(pick(
        x,
        "genre",
        "All genres",
        d.sessions.iter().map(|s| (s.genre.as_str(), s.ms)),
    ));
}
fn book_filter<'a>(x: &Ctx, d: &'a Data) -> Option<&'a Session> {
    let id = x.v["book"].as_str().filter(|s| !s.is_empty())?;
    d.sessions.iter().find(|s| s.book == id)
}
/// Sessions the filters let through, eligible or not.
fn chosen<'a>(x: &'a Ctx, d: &'a Data) -> impl Iterator<Item = &'a Session> + Clone {
    let mode = x.text("mode", MODES[0]);
    let (who, genre, book) = (x.text("who", ""), x.text("genre", ""), x.text("book", ""));
    d.sessions.iter().filter(move |s| {
        s.mode.fits(mode)
            && (who.is_empty() || s.author == who)
            && (genre.is_empty() || s.genre == genre)
            && (book.is_empty() || s.book == book)
    })
}
pub(super) fn passage(book: &str, p: Place) -> Value {
    json!({"label":"Show in book","action":"passage","book":book,"chapter":p.0,"paragraph":p.1,"offset":p.2})
}
/// A place the reader can fill in with the sentence around it.
pub(super) fn excerpt(mut row: Value, book: &str, p: Place) -> Value {
    row["excerpt"] = json!({"book":book,"chapter":p.0,"paragraph":p.1,"offset":p.2});
    row
}
pub(super) fn show(
    x: &Ctx,
    s: &Shelf,
    tab: &str,
    out: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    out["board"] = match tab {
        "Pace" => pace::pace(x, s, rows)?,
        "Lookups" => pace::lookups(x, s, rows)?,
        "Difficult words" => words::show(x, s, rows)?,
        "Learned" => learned::show(x, s, rows)?,
        "Comfort" => comfort::show(x, s, rows)?,
        _ => passes::show(x, s, rows)?,
    };
    Ok(())
}
/// Explicit choices of these pages. None of them changes a word.
pub(super) fn command(x: &Ctx, cmd: &Value) -> Result<Option<Value>> {
    let at = cmd["clock"]["at"].as_i64().unwrap_or_default();
    let (kind, id, value, patch) = match field(cmd, "do", "") {
        "not_yet" => (
            "familiar",
            required(cmd, "id")?.to_owned(),
            json!({"at":at}),
            json!({}),
        ),
        "reread" => {
            let book = required(cmd, "book")?;
            (
                "reread",
                format!("{book}/{at}"),
                json!({"book":book,"at":at}),
                json!({"pass_a":null,"pass_b":null}),
            )
        }
        "drop_reread" => (
            "reread",
            required(cmd, "id")?.to_owned(),
            Value::Null,
            json!({"pass_a":null,"pass_b":null}),
        ),
        _ => return Ok(None),
    };
    records::put(x.c, x.lang, &cmd["clock"], x.today, kind, &id, value)?;
    Ok(Some(patch))
}
/// Everything known at one moment, for the reader's highlighting.
pub(in super::super) fn known_at(c: &Connection, v: &Value) -> Result<Value> {
    let lang = required(v, "lang")?;
    let at = v["at"].as_i64().ok_or("Missing moment")?;
    let k = known::Known::load(c, lang, num(v, "today", i32::MAX))?;
    if k.first.is_none_or(|f| at < f.1) {
        return Err("Your vocabulary was not recorded yet at that time.".into());
    }
    Ok(json!({"words":k.list(at)}))
}
/// What a pace or lookup goal counts: mode, the least amount and the window in days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    mode: Mode,
    /// Milliseconds, or counted units.
    least: (i64, i64),
    days: i32,
}
impl Window {
    pub fn parse(s: &str) -> Option<Self> {
        let mut p = s.split('/');
        let mode = match p.next()? {
            "silent" => Mode::Silent,
            "aloud" => Mode::Aloud,
            _ => return None,
        };
        let least = p.next()?;
        let n = |k: char| {
            least
                .strip_suffix(k)?
                .parse::<i64>()
                .ok()
                .filter(|n| *n > 0)
        };
        let least = match (n('h'), n('u')) {
            (Some(h), _) if h <= 1000 => (h * 3_600_000, 0),
            (_, Some(u)) if u <= 100_000_000 => (0, u),
            _ => return None,
        };
        let days = p.next()?.parse().ok().filter(|d| (1..=366).contains(d))?;
        p.next().is_none().then_some(Self { mode, least, days })
    }
    fn enough(self, ms: i64, units: i64) -> bool {
        ms >= self.least.0.max(ENOUGH) && units >= self.least.1.max(1)
    }
}
/// The goal value for every day whose window holds enough reading. Rounded away
/// from the target, so a goal is never met by rounding.
pub(in super::super) fn series(
    c: &Connection,
    lang: hanstat_reading_core::lang::Lang,
    today: i32,
    metric: crate::MetricId,
    rule: &str,
) -> Result<Map<i32, i64>> {
    let w = Window::parse(rule).ok_or("Unknown rule")?;
    let x = Ctx {
        c,
        lang: lang.tag(),
        l: lang,
        v: &Value::Null,
        today,
        end: today,
    };
    let d = load(&x, None)?;
    let help = metric == crate::MetricId::Independence;
    let mut all = d
        .sessions
        .iter()
        .filter(|s| s.out.is_none() && s.mode == w.mode && (!help || s.watched))
        .collect::<Vec<_>>();
    all.sort_by_key(|s| s.day);
    let mut out = Map::new();
    let Some(first) = all.first().map(|s| s.day) else {
        return Ok(out);
    };
    let (mut a, mut b) = (0, 0);
    let (mut ms, mut units, mut looks) = (0, 0, 0);
    for day in first..=today {
        while b < all.len() && all[b].day <= day {
            ms += all[b].ms;
            units += all[b].units;
            looks += all[b].looks.len() as i64;
            b += 1
        }
        while a < b && all[a].day <= day - w.days {
            ms -= all[a].ms;
            units -= all[a].units;
            looks -= all[a].looks.len() as i64;
            a += 1
        }
        if w.enough(ms, units) {
            out.insert(
                day,
                if help {
                    (looks * 1000 + units - 1) / units
                } else {
                    units * 60_000 / ms
                },
            );
        }
    }
    Ok(out)
}

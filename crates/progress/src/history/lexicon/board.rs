//! A page as a reader sees it: one answer, one card that explains it, a list
//! and where to go next. Both clients draw the same description, so a page is
//! written once.
//!
//! A board is added next to `rows`. A client that does not know a block skips
//! it, and one that knows no boards keeps drawing the rows. Values arrive as
//! text for people and as numbers for drawing. Nothing is parsed back.
//!
//! **Blocks** of `main`, by `t`:
//! `top` value, sub, right, note, tone, icon, cover · `split` parts of a whole ·
//! `keys` its legend, each a switch · `bars` columns over time with ticks ·
//! `lines` series over time, each `points`, earlier `parts` or a `band` · `dots` a word
//! and its last seven days · `table` cols and rows · `rows` list items · `facts` label and value ·
//! `meter` a fraction · `choice` one of a few · `field` typed text · `switch` ·
//! `pick` a menu as a form field · `note` a sentence · `foot` the selected
//! thing and one way on · `find` the search field · `ends` the buttons of a form.
use super::{
    ui::{Ctx, plural},
    *,
};
use hanstat_reading_core::lang::CountUnit;
use hanstat_stats::stats::format_int_commas as count;

pub(super) const DAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub(super) const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
pub(in super::super) fn dow(day: i32) -> &'static str {
    DAY_NAMES[crate::schedule::weekday(day)]
}
/// First day of the week configured in tracker settings (`0 = Mon .. 6 = Sun`).
pub(super) fn week_start(x: &Ctx) -> usize {
    x.v["tracker"]["week_start"]
        .as_u64()
        .map(|n| (n as usize).min(6))
        .unwrap_or(0)
}
/// Offset of `day` within a week starting on `ws` (`0..7`).
pub(in super::super) fn week_offset(day: i32, ws: usize) -> usize {
    (crate::schedule::weekday(day) as i32 - (ws % 7) as i32).rem_euclid(7) as usize
}
/// Compact bar value label for character/word counts (`0`, `850`, `1.2k`, `12k`, `1.2M`).
fn compact_units(n: i64) -> String {
    let u = n.unsigned_abs();
    let sign = if n < 0 { "−" } else { "" };
    if u < 1_000 {
        format!("{sign}{u}")
    } else if u < 10_000 {
        let tenths = (u + 50) / 100;
        if tenths % 10 == 0 {
            format!("{sign}{}k", tenths / 10)
        } else {
            format!("{sign}{}.{}k", tenths / 10, tenths % 10)
        }
    } else if u < 1_000_000 {
        format!("{sign}{}k", (u + 500) / 1_000)
    } else {
        let tenths = (u + 50_000) / 100_000;
        if tenths % 10 == 0 {
            format!("{sign}{}M", tenths / 10)
        } else {
            format!("{sign}{}.{}M", tenths / 10, tenths % 10)
        }
    }
}
/// Year, month 1–12 and day of the month.
pub(super) fn ymd(day: i32) -> (i32, usize, i32) {
    let s = date(day);
    let n = |a: usize, b: usize| s[a..b].parse().unwrap_or(1);
    (n(0, 4), n(5, 7) as usize, n(8, 10))
}
/// `18 Dec`
pub(in super::super) fn dm(day: i32) -> String {
    let (_, m, d) = ymd(day);
    format!("{d} {}", MONTH_NAMES[m - 1])
}
/// `14–20 Dec`, with years once they differ from the study day's.
pub(in super::super) fn between(a: i32, b: i32, today: i32) -> String {
    let ((ya, ma, da), (yb, mb, _)) = (ymd(a), ymd(b));
    let year = if yb != ymd(today).0 || ya != yb {
        format!(" {yb}")
    } else {
        String::new()
    };
    if a == b {
        format!("{}{year}", dm(a))
    } else if (ya, ma) == (yb, mb) {
        format!("{da}–{}{year}", dm(b))
    } else if ya == yb {
        format!("{} – {}{year}", dm(a), dm(b))
    } else {
        format!("{} {ya} – {}{year}", dm(a), dm(b))
    }
}
/// `2 h 15 min`
pub(in super::super) fn hm(ms: i64) -> String {
    let min = ms / 60_000;
    match (min / 60, min % 60) {
        (0, 0) if ms >= 1000 => format!("{} s", ms / 1000),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{} h", count(h as u64)),
        (h, m) => format!("{} h {m} min", count(h as u64)),
    }
}
/// Minutes while they are easy to compare, hours above two.
pub(super) fn minutes(ms: i64) -> String {
    if (60_000..7_200_000).contains(&ms) {
        format!("{} min", ms / 60_000)
    } else {
        hm(ms)
    }
}
pub(super) fn short_unit(u: CountUnit) -> &'static str {
    match u {
        CountUnit::Han | CountUnit::KanaKanji => "Chars",
        CountUnit::Syllables => "Syllables",
        CountUnit::Words => "Words",
    }
}
/// Round steps a reader counts in, at most four of them.
pub(super) fn minute_ticks(max: i64) -> Vec<i64> {
    let step = [
        1, 2, 5, 10, 15, 30, 60, 120, 180, 240, 300, 600, 1200, 3000, 6000,
    ]
    .into_iter()
    .find(|s| max <= s * 4)
    .unwrap_or(max / 4 + 1);
    (0..=(max + step - 1) / step).map(|i| i * step).collect()
}
/// Round values from about `low` to `high`, as ticks, with the ends they reach.
pub(in super::super) fn scale(low: f64, high: f64, steps: usize) -> (Vec<Value>, f64, f64) {
    let span = (high - low).max(1e-9);
    let raw = span / steps as f64;
    let ten = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|m| m * ten)
        .find(|s| *s >= raw * 0.999)
        .unwrap_or(ten * 10.);
    let (a, mut b) = (
        (low / step).floor() * step,
        (high / step - 1e-9).ceil() * step,
    );
    if b <= a {
        b = a + step
    }
    let n = ((b - a) / step).round() as usize;
    let text = |v: f64| {
        if step >= 1. || v == 0. {
            let t = count(v.abs().round() as u64);
            if v < 0. { format!("−{t}") } else { t }
        } else {
            format!("{v:.1}")
        }
    };
    let ticks = (0..=n)
        .map(|i| json!({"at":i as f64/n as f64,"label":text(a+step*i as f64)}))
        .collect();
    (ticks, a, b)
}
/// The first, middle and last day under a chart.
pub(in super::super) fn dates_along(a: i32, b: i32, today: i32) -> Vec<Value> {
    let far = b - a > 700;
    let name = |d: i32| {
        if far {
            let (y, m, _) = ymd(d);
            format!("{} {y}", MONTH_NAMES[m - 1])
        } else {
            dm(d)
        }
    };
    let _ = today;
    let n = if b - a < 2 { 1 } else { 2 };
    (0..=n)
        .map(|i| json!({"at":i as f64/n as f64,"label":name(a+(b-a)*i/n)}))
        .collect()
}
/// A button to another page. Its own selections start afresh.
pub(super) fn to(label: &str, tab: &str) -> Value {
    button(
        label,
        json!({"tab":tab,"page":0,"day":null,"open":null,"at":null}),
        false,
    )
}
/// The figures and settings below the board.
pub(super) fn more(label: &str) -> Value {
    button(label, json!({"more":true}), false)
}
pub(in super::super) fn fact(label: &str, value: impl ToString) -> Value {
    json!({"label":label,"value":value.to_string()})
}
pub(super) fn link(icon: &str, label: &str, tab: &str) -> Value {
    json!({"icon":icon,"title":label,"button":to(label, tab)})
}

/// The most items a list with its own column has room for.
pub(in super::super) const LONG: usize = 8;
pub(in super::super) struct Board(pub Value);
impl Board {
    pub fn new(title: &str) -> Self {
        Self(json!({"title":title,"main":[]}))
    }
    pub fn put(&mut self, t: &str, mut block: Value) -> &mut Self {
        block["t"] = json!(t);
        self.0["main"].as_array_mut().unwrap().push(block);
        self
    }
    pub fn set(&mut self, k: &str, v: Value) -> &mut Self {
        self.0[k] = v;
        self
    }
    /// The card beside the answer.
    pub fn side(
        &mut self,
        (icon, title): (&str, &str),
        value: impl ToString,
        sub: impl ToString,
        facts: Vec<Value>,
        primary: Value,
        secondary: Value,
    ) -> &mut Self {
        self.0["side"] = json!({"icon":icon,"title":title,"value":value.to_string(),"sub":sub.to_string(),
            "facts":facts,"primary":primary,"secondary":secondary});
        self
    }
    pub fn list(&mut self, title: &str, mut all: Value, items: Vec<Value>) -> &mut Self {
        if !items.is_empty() {
            if all["patch"]["more"] == true && all["anchor"].is_null() {
                all["anchor"] = json!("list");
            }
            self.0["list"] = json!({"title":title,"all":all,"items":items})
        }
        self
    }
    /// A list with more than most windows show beside it: `short` of its items
    /// where it stands below the page, all of them where it has its own column.
    pub fn shelf(&mut self, title: &str, all: Value, items: Vec<Value>, short: usize) -> &mut Self {
        let more = items.len() > short;
        self.list(title, all, items);
        if more {
            self.0["list"]["short"] = json!(short)
        }
        self
    }
    pub fn links(&mut self, title: &str, items: Vec<Value>) -> &mut Self {
        self.0["links"] = json!({"title":title,"items":items});
        self
    }
}

/// The period, book and rules shared by the Overview, its table and filters.
pub(super) struct Scope {
    pub name: String,
    pub from: i32,
    pub to: i32,
    /// Empty for every book.
    pub books: Vec<String>,
    pub listening: bool,
}
const RANGES: [(&str, &str); 7] = [
    ("week", "This week"),
    ("7", "Last 7 days"),
    ("month", "This month"),
    ("30", "Last 30 days"),
    ("year", "This year"),
    ("all", "All time"),
    ("custom", "Custom range"),
];
impl Scope {
    /// `pre` is `ov` for what is shown and `draft` for a form being filled in.
    pub fn read(x: &Ctx, pre: &str, first: i32) -> Self {
        let key = |k: &str| {
            let v = &x.v[format!("{pre}_{k}")];
            if v.is_null() {
                x.v[format!("ov_{k}")].clone()
            } else {
                v.clone()
            }
        };
        let kind = key("range").as_str().unwrap_or("week").to_owned();
        let back = key("back").as_i64().unwrap_or(0).clamp(0, 5000) as i32;
        let day = |k: &str| {
            let v = key(k);
            v.as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .or_else(|| hanstat_stats::stats::parse_ymd(v.as_str()?.trim()))
        };
        let ws = week_start(x);
        let (from, to) = match kind.as_str() {
            "7" => (x.today - 6 - 7 * back, x.today - 7 * back),
            "30" => (x.today - 29 - 30 * back, x.today - 30 * back),
            "all" => (first.min(x.today), x.today),
            "custom" => match (day("from"), day("to")) {
                (Some(a), Some(b)) if a <= b && b <= x.today && b - a < crate::MAX_DAYS => (a, b),
                _ => time::period_with("Week", x.today, ws),
            },
            k => {
                let k = match k {
                    "month" => "Month",
                    "year" => "Year",
                    _ => "Week",
                };
                let mut p = time::period_with(k, x.today, ws);
                for _ in 0..back.min(if k == "Week" { 5000 } else { 1200 }) {
                    p = time::period_with(k, p.0 - 1, ws)
                }
                p
            }
        };
        let name = match (kind.as_str(), back) {
            (_, 0) => RANGES
                .iter()
                .find(|r| r.0 == kind)
                .map_or("This week", |r| r.1)
                .to_owned(),
            ("week", 1) => "Last week".into(),
            ("month", 1) => "Last month".into(),
            ("year", 1) => "Last year".into(),
            _ => between(from, to, x.today),
        };
        Self {
            name,
            from: from.max(0),
            to: to.max(0),
            books: match key("book") {
                Value::String(s) if !s.is_empty() => vec![s],
                Value::Array(a) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => vec![],
            },
            listening: key("listening")
                .as_bool()
                .unwrap_or(x.v["tracker"]["listening"] == true),
        }
    }
    fn which(&self) -> String {
        match self.books.len() {
            0 => "All books".into(),
            n => plural(n, "book"),
        }
    }
    fn whole(&self, x: &Ctx) -> i32 {
        self.to.min(x.today)
    }
}
#[derive(Default, Clone)]
struct Reading {
    ms: i64,
    units: i64,
    /// Units and time of books alone, for speed.
    prose: i64,
    read_ms: i64,
    sessions: i64,
    books: std::collections::BTreeSet<String>,
}
impl Reading {
    fn add(&mut self, o: &Self) {
        self.ms += o.ms;
        self.units += o.units;
        self.prose += o.prose;
        self.read_ms += o.read_ms;
        self.sessions += o.sessions;
        self.books.extend(o.books.iter().cloned())
    }
}
struct Log {
    days: Map<i32, Reading>,
    books: Map<String, Map<i32, i64>>,
    /// Each day and book that the filters let through.
    each: Map<(i32, String), (String, Reading)>,
    first: Option<i32>,
}
impl Log {
    fn first_day(x: &Ctx) -> Result<Option<i32>> {
        Ok(x.c.query_row(
            "SELECT min(day) FROM native WHERE lang=? AND session='' AND ms+listening>0",
            [x.lang],
            |r| r.get::<_, Option<i32>>(0),
        )?)
    }
    fn read_window(x: &Ctx, from: i32, to: i32, first: Option<i32>, s: &Scope) -> Result<Self> {
        let aliases = x.aliases()?;
        let mut out = Self {
            days: Map::new(),
            books: Map::new(),
            each: Map::new(),
            first,
        };
        // Single range scan over `by_native_lang_day(lang, day, book, session)` —
        // eliminates the two correlated subqueries per row of `native_days`.
        let mut stmt = x.c.prepare(
            "SELECT book,day,\
             sum(CASE WHEN session='' THEN ms ELSE 0 END),\
             sum(CASE WHEN session='' THEN listening ELSE 0 END),\
             sum(CASE WHEN session='' THEN units ELSE 0 END),\
             sum(CASE WHEN session='' THEN heard ELSE 0 END),\
             count(DISTINCT CASE WHEN session!='' THEN session END) \
             FROM native WHERE lang=?1 AND day BETWEEN ?2 AND ?3 \
             GROUP BY book,day HAVING sum(CASE WHEN session='' THEN 1 ELSE 0 END)>0",
        )?;
        for row in stmt.query_map(params![x.lang, from, to], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i32>(1)?,
                [2, 3, 4, 5, 6].map(|i| r.get::<_, i64>(i).unwrap_or(0)),
            ))
        })? {
            let (book, day, [read, heard, units, spoken, sessions]) = row?;
            let book = aliases.get(&book).cloned().unwrap_or(book);
            let ms = read + if s.listening { heard } else { 0 };
            if !s.books.is_empty() && !s.books.contains(&book) || ms + units == 0 {
                continue;
            }
            if ms > 0 {
                *out.books
                    .entry(book.clone())
                    .or_default()
                    .entry(day)
                    .or_default() += ms
            }
            let units = units + if s.listening { spoken } else { 0 };
            let comic = hanstat_stats::stats::is_comic(&book);
            let one = Reading {
                ms,
                units,
                prose: if comic { 0 } else { units },
                read_ms: if comic { 0 } else { read },
                sessions: sessions.max(1),
                books: [book.clone()].into(),
            };
            out.days.entry(day).or_default().add(&one);
            out.each
                .entry((day, book.clone()))
                .or_insert_with(|| (book, Reading::default()))
                .1
                .add(&one)
        }
        Ok(out)
    }
    fn read(x: &Ctx) -> Result<Self> {
        let first = Self::first_day(x)?;
        let s = Scope::read(x, "ov", first.unwrap_or(x.today));
        // Only fetch the active scope plus its comparison window instead of all time.
        let n = (s.to - s.from + 1).max(1);
        let prev_from = match x.text("ov_range", "week") {
            "all" => first.unwrap_or(s.from),
            "week" => s.from - 7,
            "month" => time::period("Month", s.from - 1).0,
            "year" => time::period("Year", s.from - 1).0,
            _ => s.from - n,
        };
        let min_day = prev_from.min(s.from).max(0);
        let max_day = s.to.min(x.today);
        Self::read_window(x, min_day, max_day, first, &s)
    }
    fn read_span(x: &Ctx, from: i32, to: i32) -> Result<Self> {
        let first = Self::first_day(x)?;
        let s = Scope::read(x, "ov", first.unwrap_or(x.today));
        Self::read_window(x, from.max(0), to.min(x.today), first, &s)
    }
    fn sum(&self, a: i32, b: i32) -> Reading {
        let mut r = Reading::default();
        for d in self.days.range(a..=b.max(a)) {
            r.add(d.1)
        }
        r
    }
    fn active(&self, a: i32, b: i32) -> usize {
        self.days.range(a..=b.max(a)).filter(|d| d.1.ms > 0).count()
    }
}
/// The parts of a period, and what one is called.
fn buckets(x: &Ctx, s: &Scope) -> (&'static str, Vec<(i32, i32)>) {
    let n = s.to - s.from + 1;
    let weekly = x.v["ov_weekly"] == true;
    let kind = match n {
        _ if n <= 31 && !weekly => "Day",
        _ if n <= 190 => "Week",
        _ if n <= 1100 => "Month",
        _ => "Year",
    };
    let ws = week_start(x);
    let mut out = vec![];
    let mut a = s.from;
    while a <= s.to {
        let b = time::period_with(kind, a, ws).1.min(s.to);
        out.push((a, b));
        a = b + 1
    }
    (kind, out)
}
fn name(kind: &str, a: i32, b: i32, few: bool, today: i32) -> String {
    let (y, m, d) = ymd(a);
    match kind {
        "Day" if few => dow(a).into(),
        "Day" => d.to_string(),
        "Month" => MONTH_NAMES[m - 1].into(),
        "Year" => y.to_string(),
        _ if few => between(a, b, today),
        _ => dm(a),
    }
}
/// Controls over the Overview and its table.
fn controls(x: &Ctx, s: &Scope, b: &mut Board) {
    let kind = x.text("ov_range", "week");
    let back = x.num("ov_back", 0);
    let step = |n: i32| button("", json!({"ov_back":n,"ov_at":null}), false);
    let moves = !matches!(kind, "all" | "custom");
    b.set("period", json!({"label":s.name,"sub":between(s.from,s.to,x.today),
        "prev":if moves && s.from > 0 {step(back+1)} else {Value::Null},
        "next":if moves && back > 0 {step(back-1)} else {Value::Null},
        "menu":RANGES.iter().map(|r| if r.0=="custom" {
            button("Custom range…",json!({"tab":"Filters","draft_range":"custom","draft_from":s.from,"draft_to":s.whole(x)}),kind=="custom")
        } else {button(r.1,json!({"ov_range":r.0,"ov_back":0,"ov_at":null}),r.0==kind)}).collect::<Vec<_>>()}));
    b.set(
        "scope",
        json!({"books":s.books,"label":s.which(),"key":"ov_book"}),
    );
    b.set(
        "filters",
        button("Filters", json!({"tab":"Filters"}), false),
    );
}
/// The dates alone, where a longer title stands beside them.
fn short(x: &Ctx, b: &mut Board) {
    b.0["period"]["label"] = b.0["period"]["sub"].take();
    if matches!(x.text("ov_range", "week"), "all") {
        b.0["period"]["label"] = json!("All time")
    }
}
fn picked(x: &Ctx, s: &Scope, parts: &[(i32, i32)]) -> usize {
    let day = x.num("ov_at", s.whole(x));
    parts
        .iter()
        .position(|p| (p.0..=p.1).contains(&day))
        .or_else(|| parts.iter().rposition(|p| p.0 <= x.today))
        .unwrap_or(0)
}
/// The change against the same number of days before, once those were recorded.
fn change(x: &Ctx, s: &Scope, log: &Log, now: i64, as_units: bool) -> Option<(i64, String)> {
    let n = s.to - s.from + 1;
    let run = s.whole(x) - s.from + 1;
    let (a, kind) = match x.text("ov_range", "week") {
        "all" => return None,
        "week" => (s.from - 7, "week"),
        "month" => (time::period("Month", s.from - 1).0, "month"),
        "year" => (time::period("Year", s.from - 1).0, "year"),
        _ => (s.from - n, ""),
    };
    let b = (a + run - 1).min(s.from - 1);
    if log.first.is_none_or(|f| f > a) || run < 1 {
        return None;
    }
    let what = match kind {
        "week" if run == 7 => "vs the week before".to_owned(),
        "week" if run == 1 => format!("vs last {}", dow(a)),
        "week" => format!("vs last {}–{}", dow(a), dow(b)),
        _ if b == a => format!("vs {}", dm(a)),
        _ => format!("vs {}", between(a, b, x.today)),
    };
    let prev = log.sum(a, b);
    let delta = if as_units {
        now - prev.units
    } else {
        now - prev.ms
    };
    Some((delta, what))
}
fn signed(ms: i64) -> String {
    let mins = ms.abs() / 60_000;
    if mins == 0 {
        return "0 min".into();
    }
    format!("{}{}", if ms < 0 { "−" } else { "+" }, hm(mins * 60_000))
}
fn signed_units(n: i64, unit: CountUnit) -> String {
    if n == 0 {
        return format!("0 {}", unit.plural_short());
    }
    format!(
        "{}{} {}",
        if n < 0 { "−" } else { "+" },
        count(n.unsigned_abs()),
        unit.plural_short()
    )
}
fn tone(n: i64) -> &'static str {
    match n / 60_000 {
        1.. => "green",
        0 => "muted",
        _ => "red",
    }
}
fn tone_units(n: i64) -> &'static str {
    match n.cmp(&0) {
        std::cmp::Ordering::Greater => "green",
        std::cmp::Ordering::Equal => "muted",
        std::cmp::Ordering::Less => "red",
    }
}
fn columns(
    x: &Ctx,
    log: &Log,
    kind: &str,
    parts: &[(i32, i32)],
    at: usize,
    as_units: bool,
) -> Value {
    let few = parts.len() <= 7;
    if as_units {
        let unit = x.l.spec().count_unit;
        let value = |p: &(i32, i32)| log.sum(p.0, p.1.min(x.today)).units;
        let max_v = parts
            .iter()
            .filter(|p| p.0 <= x.today)
            .map(value)
            .max()
            .unwrap_or(0)
            .max(4) as f64;
        let (ticks, _, high) = scale(0., max_v, 3);
        return json!({
            "unit": format!("{} per {}", unit.plural_title(), kind.to_lowercase()),
            "ticks": ticks,
            "bars": parts.iter().enumerate().map(|(i, p)| {
                let n = value(p);
                let state = if p.0 > x.today {"future"} else if log.first.is_none_or(|f| p.1 < f) {"missing"} else {""};
                let said = match state {
                    "future" => "not yet".into(),
                    "missing" => "not recorded".into(),
                    _ => format!("{} {}", count(n as u64), unit.plural()),
                };
                json!({
                    "label": name(kind, p.0, p.1, few, x.today),
                    "n": n as f64 / high,
                    "value": if state.is_empty() { compact_units(n) } else { "–".into() },
                    "state": state,
                    "on": i == at,
                    "say": format!("{} · {said}", if p.0 == p.1 { format!("{} {}", dow(p.0), dm(p.0)) } else { between(p.0, p.1, x.today) }),
                    "patch": if state == "future" { Value::Null } else { json!({"ov_at": p.0}) }
                })
            }).collect::<Vec<_>>()
        });
    }
    let value = |p: &(i32, i32)| log.sum(p.0, p.1.min(x.today)).ms / 60_000;
    let ticks = minute_ticks(
        parts
            .iter()
            .filter(|p| p.0 <= x.today)
            .map(value)
            .max()
            .unwrap_or(0)
            .max(4),
    );
    let top = *ticks.last().unwrap();
    let hours = top >= 240;
    json!({"unit":format!("{} per {}",if hours{"Hours"}else{"Minutes"},kind.to_lowercase()),
        "ticks":ticks.iter().map(|t| json!({"at":*t as f64/top as f64,"label":if hours {format!("{}",(*t as f64/6.).round()/10.)} else {t.to_string()}})).collect::<Vec<_>>(),
        "bars":parts.iter().enumerate().map(|(i,p)| {
            let n = value(p);
            // Before the first record nothing is known. Later, an empty day is a zero.
            let state = if p.0 > x.today {"future"} else if log.first.is_none_or(|f| p.1 < f) {"missing"} else {""};
            let said = match state {
                "future" => "not yet".into(),
                "missing" => "not recorded".into(),
                _ => hm(n*60_000),
            };
            let val_str = if !state.is_empty() {
                "–".into()
            } else if hours {
                if n == 0 { "0".into() } else { format!("{}h", (n as f64 / 6.).round() / 10.) }
            } else {
                n.to_string()
            };
            json!({"label":name(kind,p.0,p.1,few,x.today),"n":n as f64/top as f64,"value":val_str,
                "state":state,"on":i==at,"say":format!("{} · {said}",if p.0==p.1 {format!("{} {}",dow(p.0),dm(p.0))} else {between(p.0,p.1,x.today)}),
                "patch":if state=="future"{Value::Null}else{json!({"ov_at":p.0})}})
        }).collect::<Vec<_>>()})
}
fn recent(x: &Ctx) -> Result<Value> {
    let prefix = format!("stock:{}:", x.lang);
    let mut stock = Map::<i32, i64>::new();
    let mut stmt = x.c.prepare("SELECT key,value FROM meta WHERE key GLOB ?")?;
    for r in stmt.query_map([format!("{prefix}*")], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (k, n) = r?;
        if let (Ok(d), Ok(n)) = (k[prefix.len()..].parse::<i32>(), n.parse()) {
            stock.insert(d, n);
        }
    }
    let v = stock.range(x.today - 60..=x.today).collect::<Vec<_>>();
    let step = |n: i64| {
        if n >= 1000 {
            n / 1000 * 1000
        } else {
            n / 100 * 100
        }
    };
    for w in v.windows(2).rev() {
        let ((_, a), (d, b)) = (w[0], w[1]);
        let n = step(*b);
        if n <= *a || n == 0 {
            continue;
        }
        // An import is no achievement.
        let bulk = x
            .c
            .prepare("SELECT 1 FROM events WHERE lang=? AND day=? AND (kind IN ('normalize','baseline') OR (kind='change' AND (source LIKE 'lists%' OR source LIKE 'levels%' OR source LIKE 'books%')))")?
            .exists(params![x.lang, d])?;
        if !bulk {
            return Ok(
                json!({"icon":"trophy","title":"Recent milestone","value":format!("{} known words",count(n as u64)),
                "sub":format!("Reached {}",if x.today-d<7 {dow(*d).to_owned()} else {dm(*d)}),"button":to("Word growth","Vocabulary")}),
            );
        }
    }
    Ok(Value::Null)
}
pub(super) fn overview(x: &Ctx) -> Result<Value> {
    let log = Log::read(x)?;
    let s = Scope::read(x, "ov", log.first.unwrap_or(x.today));
    let mut b = Board::new("Overview");
    if log.first.is_none() {
        return first_visit(x);
    }
    controls(x, &s, &mut b);
    let (kind, parts) = buckets(x, &s);
    let at = picked(x, &s, &parts);
    let now = log.sum(s.from, s.whole(x));
    let active = log.active(s.from, s.whole(x));
    let chart = x.v["ov_table"] != true;
    let text = x.v["ov_units"] == true;
    let unit = x.l.spec().count_unit;
    let mut top = json!({"title":match s.name.as_str() {"All time"=>"Reading so far".into(),n if n.starts_with("This")||n.starts_with("Last")=>format!("Reading {}",n.to_lowercase()),_=>"Reading".to_owned()},
        "value":if text {format!("{} {}",count(now.units as u64),unit.plural())} else {hm(now.ms)},
        "sub":format!("{} · {}",if s.listening{"Reading and listening"}else{"Reading only"},plural(active,"active day")),
        "choice":[button("Chart",json!({"ov_table":null}),chart),button("Table",json!({"ov_table":true}),!chart)]});
    if let Some((n, what)) = change(x, &s, &log, if text { now.units } else { now.ms }, text) {
        top["right"] = json!(if text {
            signed_units(n, unit)
        } else {
            signed(n)
        });
        top["tone"] = json!(if text { tone_units(n) } else { tone(n) });
        top["note"] = json!(what)
    }
    b.put("top", top);
    if chart {
        let mut bars = columns(x, &log, kind, &parts, at, text);
        let unit_name = bars["unit"]
            .as_str()
            .unwrap_or_default()
            .replace("Minutes", "Min");
        bars["unit"] = Value::Null;
        b.put(
            "choice",
            json!({"small":true,"buttons":[button("Time",json!({"ov_units":null}),!text),button(unit.plural_title(),json!({"ov_units":true}),text)],"note":unit_name}),
        );
        b.put("bars", bars);
    } else {
        b.put("table", table(x, &log, kind, &parts, at));
    }
    let (a, z) = parts[at];
    let d = log.sum(a, z.min(x.today));
    let label = if a == z {
        format!("{} {}", dow(a), dm(a))
    } else {
        between(a, z, x.today)
    };
    let foot_sub = if text {
        format!("{} {} · {}", count(d.units as u64), unit.plural(), hm(d.ms))
    } else {
        format!("{} · {}", hm(d.ms), plural(d.sessions as usize, "session"))
    };
    b.put("foot", json!({"icon":"calendar","title":label,"sub":foot_sub,
        "button":if a==z {button("View day",json!({"day":a}),false)} else {button("View days",json!({"ov_range":"custom","ov_from":a,"ov_to":z.min(x.today),"ov_at":null}),false)}}));
    let mut books = log
        .books
        .iter()
        .map(|(id, d)| (d.range(s.from..=s.whole(x)).map(|d| d.1).sum::<i64>(), id))
        .filter(|b| b.0 > 0)
        .collect::<Vec<_>>();
    books.sort_by_key(|b| (std::cmp::Reverse(b.0), b.1.clone()));
    // The bar is the share of all reading of the period.
    let all = books.iter().map(|b| b.0).sum::<i64>().max(1);
    let title = match s.name.as_str() {
        n if n.starts_with("This") || n.starts_with("Last") => {
            format!("Books {}", n.to_lowercase())
        }
        _ => "Books read".into(),
    };
    b.shelf(&title, to("All activity", "Activity"), books.iter().take(LONG).map(|(ms,id)| {
        let comic = x.comic(id);
        let saved = comic.is_none().then(|| x.saved_title(id)).flatten();
        json!({"cover":id,"title":comic,"saved_title":saved,"sub":comic.as_ref().map(|_| "Comic"),"value":hm(*ms),"bar":*ms as f64/all as f64,"tone":"blue",
            "button":comic.is_none().then(|| json!({"label":"Open book","action":"open","book":id}))})
    }).collect(), 4);
    b.links(
        "Explore",
        vec![
            link("book", "Reading pace", "Pace"),
            link("books", "Books I can read", "Unlocked"),
            json!({"icon":"calendar","title":"Monthly recap","button":recap(x)}),
            link("cards", "Try a study plan", "What if"),
        ],
    );
    b.set("milestone", recent(x)?);
    b.set("aside", json!("goal"));
    // A pinned number of words may lead the page while nothing else was chosen.
    let plain = [
        "range",
        "back",
        "book",
        "weekly",
        "listening",
        "table",
        "at",
        "active",
    ]
    .iter()
    .all(|k| {
        let v = &x.v[format!("ov_{k}")];
        v.is_null() || *v == false || *v == 0 || v.as_array().is_some_and(Vec::is_empty)
    });
    if plain {
        b.set("reading", json!({"icon":"book","title":"Reading this week","value":hm(now.ms),"sub":format!("{} with reading",plural(active,"day")),
            "facts":[fact("Active books",books.len())],"primary":to("Open reading activity","Activity")}));
    }
    Ok(b.0)
}
/// Before anything was read: what will be here, and what is recorded.
fn first_visit(x: &Ctx) -> Result<Value> {
    let mut b = Board::new("Overview");
    b.set("empty", json!(true));
    let goal = to("Set a goal", "New goal");
    // A Library with books needs one opened, not one more.
    let go = if x.num("shelf_size", 0) > 0 {
        json!({"label":"Open the Library","action":"library"})
    } else {
        json!({"label":"Add a book","action":"add_book"})
    };
    b.put("welcome", json!({"title":"Your reading will appear here",
        "text":"Open a book and start reading to see your time, daily activity and vocabulary changes.","primary":go,"secondary":goal}));
    b.put("foot", json!({"narrow":true,"icon":"private","title":"What gets recorded?","sub":"","button":to("Privacy","Privacy")}));
    let on = |v: bool| if v { "On" } else { "Off" };
    let paused = meta(x.c, "paused")? == "1";
    let mut facts = vec![
        fact("Reading time", on(true)),
        fact(
            "Detailed encounters",
            on(!paused && meta(x.c, "detail")? == "1"),
        ),
    ];
    if x.v["sync"].is_object() {
        facts.push(fact(
            "History sync",
            on(x.v["sync"]["on"] == true && x.v["sync"]["sent"].as_u64().unwrap_or(0) > 0),
        ))
    }
    let how = button(
        "How recording works",
        json!({"tab":"Privacy","open":"how","page":0,"day":null}),
        false,
    );
    b.side(
        ("hidden", "Your data"),
        "You choose",
        "Review what gets recorded",
        facts,
        to("Review privacy settings", "Privacy"),
        how.clone(),
    );
    b.links("Explore", vec![
        link("target", "Set a first goal", "New goal"),
        json!({"icon":"book","title":"What counts as reading?","button":how}),
        json!({"icon":"flashcard","title":"Connect Anki","button":action("Connect Anki","anki_settings")}),
    ]);
    Ok(b.0)
}
/// The recap of the last month that is over.
fn recap(x: &Ctx) -> Value {
    let last = time::period("Month", x.today).0 - 1;
    button(
        "Open recap",
        json!({"tab":"Recap","recap_by":"Month","shown":last,"page":0,"day":null}),
        false,
    )
}
const COLUMNS: [&str; 5] = ["Time", "Units", "Sessions", "Speed", "Books"];
fn table(x: &Ctx, log: &Log, kind: &str, parts: &[(i32, i32)], at: usize) -> Value {
    let unit = x.l.spec().count_unit;
    let shown = chosen(x);
    let head = COLUMNS
        .iter()
        .enumerate()
        .filter(|c| shown & (1 << c.0) != 0)
        .map(|(i, c)| if i == 1 { short_unit(unit) } else { c })
        .collect::<Vec<_>>();
    let (_, m, _) = ymd(parts[0].0);
    let first = if kind == "Day" {
        MONTH_NAMES[m - 1]
    } else {
        kind
    };
    json!({"cols":([&[first],&head[..]].concat()),"rows":parts.iter().enumerate().map(|(i,&(a,z))| {
        let label = if kind=="Day" {format!("{} {}",dow(a),ymd(a).2)} else {name(kind,a,z,true,x.today)};
        let r = log.sum(a,z.min(x.today));
        let gone = a > x.today || log.first.is_none_or(|f| z < f);
        let cells = [hm(r.ms),count(r.units as u64),r.sessions.to_string(),
            speed(&r).map_or("–".into(),count),r.books.len().to_string()];
        let mut out = vec![label];
        out.extend(cells.into_iter().enumerate().filter(|c| shown&(1<<c.0)!=0).map(|c| if gone {"—".into()} else {c.1}));
        json!({"cells":out,"on":i==at,"patch":if a>x.today{Value::Null}else{json!({"ov_at":a})}})
    }).collect::<Vec<_>>()})
}
fn chosen(x: &Ctx) -> i32 {
    match x.num("ov_cols", 7) & 31 {
        0 => 7,
        n => n,
    }
}
/// Units per minute, with a minute read.
fn speed(r: &Reading) -> Option<u64> {
    (r.read_ms >= 60_000 && r.prose > 0)
        .then(|| (r.prose as f64 * 60_000. / r.read_ms as f64).round() as u64)
}
/// When reading happened: columns of time or text, the chosen day and its books.
pub(super) fn activity(x: &Ctx) -> Result<Value> {
    let log = Log::read(x)?;
    let s = Scope::read(x, "ov", log.first.unwrap_or(x.today));
    let unit = x.l.spec().count_unit;
    let mut b = Board::new("Reading activity");
    controls(x, &s, &mut b);
    short(x, &mut b);
    let (kind, parts) = buckets(x, &s);
    let at = picked(x, &s, &parts);
    let now = log.sum(s.from, s.whole(x));
    let text = x.v["ov_units"] == true;
    let mut top = json!({"value":if text {format!("{} {}",count(now.units as u64),unit.plural())} else {hm(now.ms)},
        "sub":format!("{} · {}",if s.listening{"Reading and listening"}else{"Reading only"},plural(log.active(s.from,s.whole(x)),"active day"))});
    if let Some((n, what)) = change(x, &s, &log, if text { now.units } else { now.ms }, text) {
        top["right"] = json!(if text {
            signed_units(n, unit)
        } else {
            signed(n)
        });
        top["tone"] = json!(if text { tone_units(n) } else { tone(n) });
        top["say"] = json!(what)
    }
    b.put("top", top);
    let mut bars = columns(x, &log, kind, &parts, at, text);
    let unit_name = bars["unit"]
        .as_str()
        .unwrap_or_default()
        .replace("Minutes", "Min");
    bars["unit"] = Value::Null;
    b.put("choice", json!({"small":true,"buttons":[button("Time",json!({"ov_units":null}),!text),button(unit.plural_title(),json!({"ov_units":true}),text)],"note":unit_name}));
    b.put("bars", bars);
    let (a, z) = parts[at];
    let z = z.min(x.today).max(a);
    let r = log.sum(a, z);
    let day = a == z;
    let label = if day {
        format!("{} {}", dow(a), dm(a))
    } else {
        between(a, z, x.today)
    };
    let way = if day {
        button("View day", json!({"day":a}), false)
    } else {
        button(
            "View days",
            json!({"ov_range":"custom","ov_from":a,"ov_to":z,"ov_at":null}),
            false,
        )
    };
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":format!("{label} · {}",hm(r.ms)),"button":way}),
    );
    let looks = reading::looks_between(x, &x.aliases()?, a, z)?
        .0
        .iter()
        .filter(|l| (a..=z).contains(&l.day))
        .count();
    let mut facts = vec![
        fact(unit.plural_title(), count(r.units as u64)),
        fact(
            "Reading speed",
            speed(&r).map_or("–".into(), |n| format!("{} / min", count(n))),
        ),
    ];
    if s.books.is_empty() {
        facts.push(fact("Lookups", count(looks as u64)))
    } else {
        facts.push(fact("Active days", log.active(a, z)))
    }
    b.side(
        ("calendar", &label),
        if r.ms < 60_000 {
            hm(r.ms)
        } else if r.ms < 7_200_000 {
            plural((r.ms / 60_000) as usize, "minute")
        } else {
            hm(r.ms)
        },
        format!(
            "{} in {}",
            plural(r.sessions as usize, "reading session"),
            plural(r.books.len(), "book")
        ),
        facts,
        way,
        button(
            "See all sessions",
            json!({"tab":"Pace","list":"All","more":true,"page":0,"open":null,"at":null}),
            false,
        ),
    );
    let mut books = Map::<String, Reading>::new();
    for (id, r) in log
        .each
        .range((s.from, String::new())..(s.whole(x) + 1, String::new()))
        .map(|d| d.1)
    {
        books.entry(id.clone()).or_default().add(r)
    }
    let mut books = books.into_iter().filter(|b| b.1.ms > 0).collect::<Vec<_>>();
    books.sort_by_key(|b| (std::cmp::Reverse(b.1.ms), b.0.clone()));
    let all = books.iter().map(|b| b.1.ms).sum::<i64>().max(1);
    let title = match s.name.as_str() {
        n if n.starts_with("This") || n.starts_with("Last") => {
            format!("Books {}", n.to_lowercase())
        }
        _ => "Books read".into(),
    };
    b.shelf(&title, json!({"label":"See all","action":"stats"}), books.iter().take(LONG).enumerate().map(|(i, (id, r))| {
        let comic = x.comic(id);
        let saved = comic.is_none().then(|| x.saved_title(id)).flatten();
        json!({"cover":id,"title":comic,"saved_title":saved,"plain":true,"tone":if i==0 {"blue"} else {"accent"},"value":hm(r.ms),"bar":r.ms as f64/all as f64,
            "sub":format!("{} · {} {}",plural(r.sessions as usize,"session"),count(r.units as u64),unit.plural()),
            "button":comic.is_none().then(|| json!({"label":"Open book","action":"open","book":id}))})
    }).collect(), 3);
    b.links(
        "Activity tools",
        vec![
            link("calendar", "Calendar heatmap", "Calendar"),
            link("target", "Daily reading goal", "Goals"),
            json!({"icon":"columns","title":"Show table","button":to("Show table","Dates")}),
        ],
    );
    Ok(b.0)
}
pub(super) fn dates(x: &Ctx) -> Result<Value> {
    let log = Log::read(x)?;
    let s = Scope::read(x, "ov", log.first.unwrap_or(x.today));
    let mut b = Board::new("Reading by date");
    b.set("back", to("Back", "Overview"));
    controls(x, &s, &mut b);
    short(x, &mut b);
    let (kind, mut parts) = buckets(x, &s);
    if x.v["ov_active"] == true {
        parts.retain(|p| log.sum(p.0, p.1).ms > 0);
        if parts.is_empty() {
            parts.push((s.whole(x), s.whole(x)))
        }
    }
    let at = picked(x, &s, &parts);
    let chart = x.v["ov_table"] == false;
    let text = x.v["ov_units"] == true;
    let unit = x.l.spec().count_unit;
    let only = x.v["ov_active"] == true;
    b.put("choice", json!({"buttons":[button("Chart",json!({"ov_table":false}),chart),button("Table",json!({"ov_table":true}),!chart)],
        "menu":{"label":if only {"Days with reading"} else {"Every date"},"menu":[button("Every date",json!({"ov_active":null}),!only),button("Days with reading",json!({"ov_active":true}),only)]}}));
    let span_sum = log.sum(s.from, s.whole(x));
    b.put("top", json!({"value":if chart && text {format!("{} {}",count(span_sum.units as u64),unit.plural())} else {hm(span_sum.ms)},"right":plural(log.active(s.from,s.whole(x)),"active day"),"tone":"muted"}));
    if chart {
        let mut bars = columns(x, &log, kind, &parts, at, text);
        let unit_name = bars["unit"]
            .as_str()
            .unwrap_or_default()
            .replace("Minutes", "Min");
        bars["unit"] = Value::Null;
        b.put(
            "choice",
            json!({"small":true,"buttons":[button("Time",json!({"ov_units":null}),!text),button(unit.plural_title(),json!({"ov_units":true}),text)],"note":unit_name}),
        );
        b.put("bars", bars);
    } else {
        b.put("table", table(x, &log, kind, &parts, at));
    }
    let (a, z) = parts[at];
    let z = z.min(x.today);
    let r = log.sum(a, z);
    let day = a == z;
    let label = if day {
        format!("{}, {}", journal::weekday(a), dm(a))
    } else {
        between(a, z, x.today)
    };
    let way = |text: &str| {
        if day {
            button(text, json!({"day":a}), false)
        } else {
            button(
                text,
                json!({"ov_range":"custom","ov_from":a,"ov_to":z,"ov_at":null}),
                false,
            )
        }
    };
    b.put(
        "foot",
        json!({"title":"","sub":if s.to>x.today {"— Future date"} else {""},
        "button":way(&if day {format!("View {}",journal::weekday(a))} else {"View days".into()})}),
    );
    let unit = x.l.spec().count_unit;
    b.side(
        ("calendar", &label),
        hm(r.ms),
        plural(r.sessions as usize, "reading session"),
        vec![
            fact(unit.plural_title(), count(r.units as u64)),
            fact(
                "Reading speed",
                speed(&r).map_or("–".into(), |n| format!("{} / min", count(n))),
            ),
            fact("Books", r.books.len()),
        ],
        way(if day { "View day" } else { "View days" }),
        to("Back to chart", "Overview"),
    );
    let shown = chosen(x);
    let text = {
        let t = table(x, &log, kind, &parts, at);
        let row = |v: &Value| {
            items(v)
                .iter()
                .map(|c| c.as_str().unwrap_or_default().replace('\t', " "))
                .collect::<Vec<_>>()
                .join("\t")
        };
        std::iter::once(row(&t["cols"]))
            .chain(items(&t["rows"]).iter().map(|r| row(&r["cells"])))
            .collect::<Vec<_>>()
            .join("\n")
    };
    b.links("Table tools", vec![
        json!({"icon":"columns","title":"Choose columns","menu":COLUMNS.iter().enumerate().map(|(i,c)|
            button(if i==1 {short_unit(unit)} else {c},json!({"ov_cols":shown^(1<<i)}),shown&(1<<i)!=0)).collect::<Vec<_>>()}),
        json!({"icon":"calendar","title":"Change dates","button":to("Change dates","Filters")}),
        json!({"icon":"copy","title":"Copy selection","button":{"label":"Copy selection","action":"copy","text":text}}),
    ]);
    Ok(b.0)
}
fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
/// A form. Nothing changes until Apply.
pub(super) fn filters(x: &Ctx) -> Result<Value> {
    let first = Log::first_day(x)?.unwrap_or(x.today);
    let s = Scope::read(x, "draft", first);
    let v = |k: &str| {
        let d = &x.v[format!("draft_{k}")];
        if d.is_null() {
            x.v[format!("ov_{k}")].clone()
        } else {
            d.clone()
        }
    };
    let kind = v("range").as_str().unwrap_or("week").to_owned();
    let weekly = v("weekly") == true;
    let mut b = Board::new("Reading filters");
    let clear = json!({"draft_range":null,"draft_from":null,"draft_to":null,"draft_book":null,"draft_listening":null,"draft_weekly":null});
    let with = |more: Value| {
        let mut p = clear.clone();
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone()
        }
        p
    };
    let mut leave = button("Cancel", with(json!({"tab":"Overview"})), false);
    leave["nav"] = json!(true);
    b.set("back", leave.clone());
    // A date being typed stays as typed until it is one.
    let typed = |k: &str, n: i32| {
        let raw = &x.v[format!("draft_{k}")];
        raw.as_str().map_or_else(|| date(n), str::to_owned)
    };
    let (a, z) = (typed("from", s.from), typed("to", s.whole(x)));
    let bad = kind == "custom"
        && match (
            hanstat_stats::stats::parse_ymd(a.trim()),
            hanstat_stats::stats::parse_ymd(z.trim()),
        ) {
            (Some(a), Some(z)) => a > z || z > x.today || a < 0 || z - a >= crate::MAX_DAYS,
            _ => true,
        };
    b.put("head", json!({"title":"Filter reading activity"}));
    b.put("fields", json!({"fields":[
        {"key":"draft_from","label":"From","value":a,"kind":"date","with":{"draft_range":"custom"}},
        {"key":"draft_to","label":"Through","value":z,"kind":"date","with":{"draft_range":"custom"}}]}));
    if bad {
        b.put("note", json!({"tone":"red","text":"Use dates like 2026-12-18, the first one not after the last, up to today."}));
    }
    b.put("choice", json!({"buttons":([("week","This week"),("30","Last 30 days"),("custom","Custom range")].map(|r|
        button(r.1,json!({"draft_range":r.0,"draft_from":if r.0=="custom"{json!(s.from)}else{Value::Null},"draft_to":if r.0=="custom"{json!(s.whole(x))}else{Value::Null}}),kind==r.0)))}));
    b.put("pick", json!({"label":"Books","books":s.books,"many":true,"key":"draft_book","value":if s.books.is_empty(){"All books".into()}else{format!("{} selected",s.books.len())}}));
    b.put("switch", json!({"label":"Include listening","button":button("Include listening",json!({"draft_listening":!s.listening}),s.listening)}));
    b.put("switch", json!({"label":"Group by week","button":button("Group by week",json!({"draft_weekly":!weekly}),weekly)}));
    let what = format!(
        "{} · {}",
        between(s.from, s.whole(x), x.today),
        s.which().replace("All", "all")
    );
    b.put("result", json!({"narrow":true,"title":what,"text":format!("{} · {}",if s.listening{"Reading and listening"}else{"Reading only"},if weekly{"Grouped by week"}else{"Grouped by day"})}));
    let mut go = button(
        "Apply filters",
        with(
            json!({"tab":"Overview","ov_range":kind,"ov_back":if v("range").is_null()||x.v["draft_range"].is_null(){x.v["ov_back"].clone()}else{json!(0)},
        "ov_from":if kind=="custom"{json!(s.from)}else{Value::Null},"ov_to":if kind=="custom"{json!(s.to)}else{Value::Null},
        "ov_book":s.books,"ov_listening":s.listening,"ov_weekly":weekly,"ov_at":null}),
        ),
        false,
    );
    if bad {
        go["off"] = json!(true)
    }
    b.put("ends", json!({"cancel":leave,"go":go}));
    let reset = button(
        "Reset filters",
        with(
            json!({"tab":"Overview","ov_range":null,"ov_back":null,"ov_from":null,"ov_to":null,"ov_book":null,"ov_listening":null,"ov_weekly":null,"ov_at":null,"ov_active":null}),
        ),
        false,
    );
    b.side(("list", "Current selection"), s.which(), between(s.from, s.whole(x), x.today), vec![
        fact("Period", plural((s.whole(x)-s.from+1).max(1) as usize, "day")),
        fact("Language", x.l.name()),
        fact("Grouping", if weekly { "Weekly" } else { "Daily" }),
    ], json!({"label":if s.books.is_empty(){"Choose books"}else{"Edit book selection"},"open":"draft_book"}), reset);
    b.set("tall", json!(true));
    b.set("scope", json!({"label":"Reading activity","menu":[button("Reading activity",json!({"tab":"Filters"}),true),
        to("Reading speed","Pace"),to("Dictionary use","Lookups"),to("Time breakdown","Time"),to("Word growth","Vocabulary")]}));
    let quick = |label: &str, p: Value| json!({"icon":"calendar","title":label,"button":button(label,with(p),false)});
    b.links(
        "Quick ranges",
        vec![
            quick(
                "Today",
                json!({"draft_range":"custom","draft_from":x.today,"draft_to":x.today}),
            ),
            quick("Last 7 days", json!({"draft_range":"7"})),
            quick("All time", json!({"draft_range":"all"})),
        ],
    );
    Ok(b.0)
}
pub(super) fn explore(x: &Ctx, shelf: Option<&shelf::Shelf>) -> Result<Value> {
    use crate::directory;
    let mut b = Board::new("Find a report");
    b.set("tall", json!(true));
    b.put("head", json!({"title":"Explore Progress"}));
    let text = x.text("find", "").to_owned();
    b.put(
        "find",
        json!({"key":"find","value":text,"label":"Search by topic, report or question"}),
    );
    let inside = x.text("find_in", "").to_owned();
    let row = |p: &directory::Place| json!({"glyph":p.icon,"title":p.label(x.l),"sub":p.section().label,"button":to(p.label(x.l),p.tab)});
    let rows = if !text.trim().is_empty() {
        directory::search(&text, x.l)
            .iter()
            .filter(|p| inside.is_empty() || p["section"] == inside)
            .map(|p| json!({"glyph":p["icon"],"title":p["label"],"sub":p["under"],"button":to(p["label"].as_str().unwrap(),p["tab"].as_str().unwrap())}))
            .collect::<Vec<_>>()
    } else if inside.is_empty() {
        directory::SECTIONS
            .iter()
            .filter(|s| !matches!(s.id, "overview" | "goals"))
            .map(|s| json!({"glyph":s.icon,"title":s.label,"sub":s.question,
                "button":if s.id=="data" {to(s.label,"Privacy")} else {button(s.label,json!({"find_in":s.id}),false)}}))
            .collect()
    } else {
        directory::PLACES
            .iter()
            .filter(|p| p.section().id == inside && p.listed && p.applies(x.l))
            .map(row)
            .collect()
    };
    if rows.is_empty() {
        b.put("note", json!({"text":"No report matches. Try “reading speed”, “known words” or “goals”.","button":button("Clear search",json!({"find":null,"find_in":null}),false)}));
    }
    b.put("rows", json!({"rows":rows}));
    b.set("scope", json!({"label":directory::SECTIONS.iter().find(|s| s.id==inside).map_or("All sections",|s| s.label),
        "menu":std::iter::once(button("All sections",json!({"find_in":null}),inside.is_empty())).chain(directory::SECTIONS.iter().filter(|s| s.id!="overview")
            .map(|s| button(s.label,json!({"find_in":s.id}),s.id==inside))).collect::<Vec<_>>()}));
    let last = time::period("Month", x.today).0 - 1;
    let first = time::period("Month", last).0;
    let log = Log::read_span(x, first, last)?;
    let mut facts = vec![fact("Reading", hm(log.sum(first, last).ms))];
    if let Some(s) = shelf {
        facts.push(fact(
            "Books finished",
            s.books
                .iter()
                .filter(|b| b.info.finished.is_some_and(|d| (first..=last).contains(&d)))
                .count(),
        ))
    } else {
        facts.push(fact("Active days", log.active(first, last)))
    }
    let vocab = vocab_daily(x.c, x.lang, x.today)?;
    if vocab.first.is_some_and(|f| f <= last) {
        let gained: i64 = vocab.fresh.range(first..=last).map(|(_, &n)| n).sum();
        facts.push(fact("New words", format!("+{}", count(gained as u64))))
    }
    b.side(
        ("star", "Quick access"),
        "Monthly recap",
        format!(
            "Your {} reading in one place",
            journal::month_name(last)
                .split(' ')
                .next()
                .unwrap_or_default()
        ),
        facts,
        recap(x),
        to("Try a study plan", "What if"),
    );
    b.set(
        "quick",
        json!([recap(x), to("Try a study plan", "What if")]),
    );
    b.links(
        "Popular reports",
        vec![
            link("chart", "Word growth", "Vocabulary"),
            link("books", "Books I can read", "Unlocked"),
            link("hourglass", "Reading speed", "Pace"),
        ],
    );
    Ok(b.0)
}
#[cfg(test)]
mod tests {
    use super::*;
    const FRI: &str = "2026-12-18";
    fn store() -> (Store, i32) {
        let today = hanstat_stats::stats::parse_ymd(FRI).unwrap();
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        // Monday to Friday, and 113 minutes in the same days of the week before.
        let day = |d: i32, m: i64| json!({"day":d,"ms":m*60_000,"units":m*180});
        let one = [
            (-4, 30),
            (-2, 35),
            (-1, 15),
            (0, 15),
            (-11, 60),
            (-9, 53),
            (-6, 40),
        ]
        .map(|(d, m)| day(today + d, m));
        let two = [(-2, 10), (-1, 15), (0, 15)].map(|(d, m)| day(today + d, m));
        for (book, rows) in [("a", one.to_vec()), ("b", two.to_vec())] {
            db.apply(json!({"op":"native","lang":"zh","book":book,"rows":rows}))
                .unwrap();
        }
        (db, today)
    }
    fn ask(db: &mut Store, today: i32, more: Value) -> Value {
        let mut q = json!({"op":"lexicon","lang":"zh","tab":"Overview","today":today,"tracker":{}});
        for (k, v) in more.as_object().unwrap() {
            q[k] = v.clone()
        }
        db.view(q, None).unwrap()["board"].clone()
    }
    #[test]
    fn progress_board_overview_week() {
        let (mut db, today) = store();
        let b = ask(&mut db, today, json!({}));
        assert_eq!(b["period"]["sub"], "14–20 Dec");
        let top = &b["main"][0];
        assert_eq!(top["value"], "2 h 15 min");
        assert_eq!(top["sub"], "Reading only · 4 active days");
        assert_eq!(top["right"], "+22 min");
        assert_eq!(top["note"], "vs last Mon–Fri");
        let bars_block = b["main"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["t"] == "bars")
            .unwrap();
        let foot_block = b["main"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["t"] == "foot")
            .unwrap();
        let bars = items(&bars_block["bars"]);
        let text = bars
            .iter()
            .map(|b| b["value"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(text, ["30", "0", "45", "30", "30", "–", "–"]);
        assert_eq!(bars[5]["state"], "future");
        assert!(bars[6]["patch"].is_null());
        assert_eq!(bars[4]["on"], true);
        let ticks = items(&bars_block["ticks"])
            .iter()
            .map(|t| t["label"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ticks, ["0", "15", "30", "45"]);
        assert_eq!(foot_block["sub"], "30 min · 2 sessions");
        let books = items(&b["list"]["items"]);
        assert_eq!(books[0]["value"], "1 h 35 min");
        assert_eq!(books[1]["value"], "40 min");
        // Another day, the week before, one book.
        let b = ask(&mut db, today, json!({"ov_at":today-2}));
        let foot2 = b["main"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["t"] == "foot")
            .unwrap();
        assert_eq!(foot2["title"], "Wed 16 Dec");
        // Characters mode + Sunday-start week (Sun 13 Dec – Sat 19 Dec).
        let sun = ask(
            &mut db,
            today,
            json!({"ov_units":true,"tracker":{"week_start":6}}),
        );
        assert_eq!(sun["period"]["sub"], "13–19 Dec");
        let sun_bars = sun["main"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["t"] == "bars")
            .unwrap();
        assert_eq!(sun_bars["bars"][0]["label"], "Sun");
        assert_eq!(sun_bars["bars"][6]["label"], "Sat");
        let b = ask(&mut db, today, json!({"ov_back":1}));
        assert_eq!(b["main"][0]["value"], "2 h 33 min");
        assert!(
            b["main"][0]["right"].is_null(),
            "nothing was recorded before"
        );
        let both = ask(&mut db, today, json!({"ov_book":["a","b"]}));
        assert_eq!(both["scope"]["label"], "2 books");
        assert_eq!(both["main"][0]["value"], "2 h 15 min");
        let b = ask(&mut db, today, json!({"ov_book":"b"}));
        assert_eq!(b["main"][0]["value"], "40 min");
    }
    #[test]
    fn progress_board_dates_and_filters() {
        let (mut db, today) = store();
        let b = ask(&mut db, today, json!({"tab":"Dates"}));
        let t = &b["main"][2];
        assert_eq!(t["cols"], json!(["Dec", "Time", "Chars", "Sessions"]));
        assert_eq!(
            t["rows"][2]["cells"],
            json!(["Wed 16", "45 min", "8,100", "2"])
        );
        assert_eq!(t["rows"][1]["cells"], json!(["Tue 15", "0 min", "0", "0"]));
        assert_eq!(t["rows"][6]["cells"][1], "—");
        assert_eq!(b["side"]["facts"][1]["value"], "180 / min");
        // A draft changes nothing until it is applied, and a bad date cannot be.
        let form = json!({"tab":"Filters","draft_range":"custom","draft_from":"2026-12-14","draft_to":"2026-12-18"});
        let b = ask(&mut db, today, form);
        assert_eq!(b["side"]["facts"][0]["value"], "5 days");
        let ends = items(&b["main"])
            .iter()
            .find(|b| b["t"] == "ends")
            .unwrap()
            .clone();
        assert!(ends["go"]["off"].is_null());
        assert_eq!(ends["go"]["patch"]["ov_from"], today - 4);
        assert!(ends["cancel"]["patch"].get("ov_from").is_none());
        let b = ask(
            &mut db,
            today,
            json!({"tab":"Filters","draft_range":"custom","draft_from":"2026-13-40","draft_to":"x"}),
        );
        let ends = items(&b["main"])
            .iter()
            .find(|b| b["t"] == "ends")
            .unwrap()
            .clone();
        assert_eq!(ends["go"]["off"], true);
    }
    #[test]
    fn progress_board_empty_and_explore() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = hanstat_stats::stats::parse_ymd(FRI).unwrap();
        let b = ask(&mut db, today, json!({}));
        assert_eq!(b["empty"], true);
        assert_eq!(b["main"][0]["primary"]["action"], "add_book");
        assert_eq!(
            ask(&mut db, today, json!({"shelf_size":3}))["main"][0]["primary"]["action"],
            "library"
        );
        let b = ask(&mut db, today, json!({"tab":"Explore","find":"HSK"}));
        assert_eq!(b["main"][2]["rows"][0]["title"], "Word lists");
        assert_eq!(
            b["side"]["primary"]["patch"]["shown"],
            hanstat_stats::stats::parse_ymd("2026-11-30").unwrap()
        );
        assert_eq!(b["side"]["sub"], "Your November reading in one place");
    }
    /// Gives a disposable profile the goal and milestone of the design's
    /// Overview: `HANSTAT_BOARD_FIXTURE` is its `progress.sqlite`.
    #[test]
    #[ignore]
    fn progress_board_fixture() {
        let path = std::env::var("HANSTAT_BOARD_FIXTURE").unwrap();
        let mut db = Store::open(Path::new(&path)).unwrap();
        let today = hanstat_stats::stats::parse_ymd(FRI).unwrap();
        db.0.execute_batch("DELETE FROM native; DELETE FROM meta WHERE key LIKE 'native:%' OR key LIKE 'stock:%' OR key LIKE 'view:%' OR key LIKE 'celebrated:%';
            DELETE FROM feed WHERE event IN (SELECT seq FROM events WHERE kind='goal'); DELETE FROM events WHERE kind='goal'; DELETE FROM goals;").unwrap();
        for (d, n) in [
            (-26, 4835),
            (-24, 4842),
            (-22, 4856),
            (-20, 4890),
            (-17, 4895),
            (-15, 4899),
            (-13, 4918),
            (-10, 4931),
            (-5, 4940),
            (-3, 4980),
            (-2, 5003),
        ] {
            db.0.execute(
                "INSERT INTO meta VALUES(?,?)",
                params![format!("stock:zh:{}", today + d), n.to_string()],
            )
            .unwrap();
        }
        let clock =
            json!({"at":i64::from(today)*86_400_000+36_000_000,"offset":0,"cutoff":0,"zone":"UTC"});
        let goal = |m: &str, target: i64, options: Value| {
            json!({"op":"goals","action":"create","lang":"zh","today":today,"clock":clock,"catalog":[],
            "draft":{"metric":m,"scope":"language","books":[],"label":"","start":"2026-11-30","deadline":null,"lifetime":false,"target":target,"options":options}})
        };
        let v = db
            .apply(goal("Reading", 180, json!({"cycle":"Week"})))
            .unwrap();
        let id = v["created"].clone();
        db.apply(json!({"op":"goals","action":"pin","id":id,"lang":"zh","today":today,"clock":clock,"catalog":[]})).unwrap();
        let books = std::env::var("HANSTAT_BOARD_BOOKS").unwrap_or_default();
        let books = books.split(',').collect::<Vec<_>>();
        let mut words = goal(
            "Vocabulary",
            6000,
            json!({"steps":"5000@2027-01-14, 5500@2027-02-06, 6000@2027-03-01"}),
        );
        words["draft"]["start"] = json!("2026-11-22");
        words["draft"]["deadline"] = json!("2027-03-01");
        db.apply(words).unwrap();
        let mut hours = goal("Reading", 240, json!({}));
        hours["draft"]["deadline"] = json!("2026-12-20");
        db.apply(hours).unwrap();
        for (id, end) in books.iter().zip(["2026-12-30", "2027-01-20"]) {
            let mut book = goal("Book", 1, json!({}));
            book["draft"]["scope"] = json!("book");
            book["draft"]["books"] = json!([id]);
            book["draft"]["label"] = json!("紙上花園");
            book["draft"]["lifetime"] = json!(true);
            book["draft"]["deadline"] = json!(end);
            db.apply(book).unwrap();
        }
        let v = db
            .apply(json!({"op":"goals","lang":"zh","today":today,"clock":clock,"catalog":[]}))
            .unwrap();
        for r in v["rows"].as_array().unwrap() {
            println!(
                "{} {} {}",
                r["status"], r["card"]["title"], r["card"]["value"]
            );
        }
    }
    #[test]
    fn progress_board_pinned_words_lead_until_a_period_is_chosen() {
        let (mut db, today) = store();
        let clock =
            json!({"at":i64::from(today)*86_400_000+36_000_000,"offset":0,"cutoff":0,"zone":"UTC"});
        for (d, n) in [(-10, 4900), (-5, 4950), (0, 5002)] {
            db.0.execute(
                "INSERT OR REPLACE INTO meta VALUES(?,?)",
                params![format!("stock:zh:{}", today + d), n.to_string()],
            )
            .unwrap();
        }
        let make = |metric: &str, start: &str, end: Value, target: i64, options: Value| {
            json!({"op":"goals","action":"create","lang":"zh","today":today,"clock":clock,"catalog":[],
            "draft":{"metric":metric,"scope":"language","books":[],"label":"","start":start,"deadline":end,"lifetime":false,"target":target,"options":options}})
        };
        db.apply(make(
            "Reading",
            "2026-11-30",
            Value::Null,
            180,
            json!({"cycle":"Week"}),
        ))
        .unwrap();
        let v = db
            .apply(make(
                "Vocabulary",
                "2026-12-08",
                json!("2027-02-06"),
                5500,
                json!({}),
            ))
            .unwrap();
        assert!(v["hero"].is_null(), "only a pinned goal leads");
        let g = db.apply(json!({"op":"goals","action":"pin","id":v["created"],"known":5002,"lang":"zh","today":today,"clock":clock,"catalog":[]})).unwrap();
        let mut b = ask(&mut db, today, json!({}));
        assert!(crate::history::lead(&mut b, &g));
        assert_eq!(b["main"][0]["value"], "5,002 / 5,500");
        assert_eq!(b["main"][0]["sub"], "Known words · Due 6 Feb 2027");
        assert_eq!(b["side"]["value"], "2 h 15 min");
        let facts = items(&b["side"]["facts"])
            .iter()
            .map(|f| f["value"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(facts, ["3 h", "45 min", "2"]);
        assert_eq!(
            b["list"]["items"].as_array().unwrap().last().unwrap()["title"],
            "Word growth"
        );
        assert_eq!(b["turn"]["prev"]["patch"]["ov_back"], 1);
        // A chosen period is about reading, and its menu leads back.
        let mut b = ask(&mut db, today, json!({"ov_range":"week"}));
        assert!(!crate::history::lead(&mut b, &g));
        assert_eq!(b["main"][0]["value"], "2 h 15 min");
        let back = items(&b["period"]["menu"]).last().unwrap().clone();
        assert_eq!(back["label"], "Pinned goal");
        assert!(back["patch"]["ov_range"].is_null());
    }
    #[test]
    fn progress_board_forgets_a_page_that_is_gone() {
        let (mut db, today) = store();
        db.0.execute(
            "INSERT OR REPLACE INTO meta VALUES('view:zh',?)",
            [json!({"tab":"Phase of the moon"}).to_string()],
        )
        .unwrap();
        let b = ask(&mut db, today, json!({"restore":true}));
        assert_eq!(b["title"], "Overview");
    }
    #[test]
    fn progress_board_goal_card() {
        let (mut db, today) = store();
        let clock = json!({"at":i64::from(today)*86_400_000,"offset":0,"cutoff":0,"zone":"UTC"});
        let v = db.apply(json!({"op":"goals","action":"create","lang":"zh","today":today,"clock":clock,"catalog":[],
            "draft":{"metric":"Reading","scope":"language","books":[],"label":"","start":"2026-11-30","deadline":null,"lifetime":false,"target":180,"options":{"cycle":"Week"}}})).unwrap();
        let c = &v["rows"][0]["card"];
        assert_eq!(c["title"], "Weekly reading");
        assert_eq!(c["value"], "135 / 180 min");
        assert_eq!(c["percent"], "75%");
        assert_eq!(c["left"], "45 min left by Sunday");
        assert_eq!(c["advice"], "About 23 min on each day left");
    }
    #[test]
    fn progress_board_names_dates() {
        let d = |s| hanstat_stats::stats::parse_ymd(s).unwrap();
        let t = d(FRI);
        assert_eq!(
            between(d("2026-11-28"), d("2026-12-03"), t),
            "28 Nov – 3 Dec"
        );
        assert_eq!(
            between(d("2025-12-28"), d("2026-01-03"), t),
            "28 Dec 2025 – 3 Jan 2026"
        );
        assert_eq!(between(d("2025-12-01"), d("2025-12-03"), t), "1–3 Dec 2025");
        assert_eq!(minute_ticks(45), [0, 15, 30, 45]);
        assert_eq!(hm(8_100_000), "2 h 15 min");
    }
}

//! Replay by study day. A word can have many supports, but contributes once.
//! Coalesce a single observation before testing membership (including shared characters).
use super::*;
use hanstat_stats::stats::format_ymd as date;
use std::collections::{BTreeMap as Map, BTreeSet as Set};
mod anki;
pub(super) mod board;
mod books;
pub(super) mod chars;
mod filters;
pub(super) mod forecast;
mod goal;
pub(super) mod journal;
mod known;
pub(super) mod levels;
mod manage;
pub(super) mod mining;
mod ranks;
pub(super) mod reading;
mod reinforce;
pub mod shelf;
mod study;
#[cfg(test)]
mod tests;
pub(super) mod time;
pub(super) mod ui;
mod words;
pub(super) use shelf::view::series as shelf_goal;
use study::Study;

const LABELS: [&str; 6] = ["Mature", "Young", "Manual", "Reading", "List", "Curriculum"];
#[derive(Default)]
struct Change {
    day: i32,
    at: i64,
    source: String,
    word: String,
    form: String,
    status: String,
    reason: String,
}
impl Change {
    fn segment(&self) -> Option<usize> {
        Some(match self.status.as_str() {
            "Mature" => 0,
            "Young" => 1,
            "Listed" if self.source == "manual" => 2,
            "Listed" if self.source.starts_with("books") || self.source == "across" => 3,
            "Listed" if self.source.starts_with("levels") => 5,
            "Listed" => 4,
            _ => return None,
        })
    }
}
type Support<'a> = Map<&'a str, &'a Change>;
#[derive(Default)]
struct Roll<'a> {
    units: Map<String, Map<&'a str, Vec<&'a Change>>>,
    daily: Map<i32, [i64; 6]>,
    moves: Vec<Movement>,
    /// Every change of the strongest source, on request: day, moment, word, source.
    steps: Vec<(i32, i64, String, Option<usize>)>,
}
struct Movement {
    day: i32,
    key: String,
    word: String,
    form: String,
    segment: usize,
    kind: &'static str,
    sign: i64,
    reason: String,
}
fn best(parts: &Map<&str, Vec<&Change>>) -> Option<usize> {
    parts.values().flatten().filter_map(|x| x.segment()).min()
}
fn observations(
    c: &Connection,
    lang: &str,
    today: i32,
    study: &Study,
) -> Result<(Vec<Change>, usize)> {
    // Query each kind via `by_lang_kind_day_at(lang, kind, day, at_ms, origin, id)`
    // so SQLite streams straight from the index with zero temp B-tree sorting of
    // large `payload` blobs, then merge-sort the 4 already-sorted runs in Rust.
    let mut stmt = c.prepare(
        "SELECT payload FROM events WHERE lang=?1 AND kind=?2 AND day<=?3 ORDER BY day,at_ms,origin,id",
    )?;
    let mut raw_changes: Vec<(i32, i64, String, i64, Change)> = vec![];
    let mut failures = 0;
    let mut anchor: Option<(i32, i64)> = None;
    // A selected deck has no comparable whole-collection observation.
    let scoped = study.scoped;
    for kind in ["baseline", "change", "normalize", "failed"] {
        for r in stmt.query_map(params![lang, kind, today], |r| r.get::<_, String>(0))? {
            let f: events::Fact = serde_json::from_str(&r?)?;
            if f.kind == "failed" {
                failures += 1;
                continue;
            }
            if f.source.starts_with("anki:") {
                if scoped {
                    continue;
                }
                let pt = (f.day, f.at);
                anchor = Some(anchor.map_or(pt, |a| a.min(pt)));
            }
            let reason = match f.kind.as_str() {
                "normalize" => "Normalization changed",
                "baseline" => "Imported baseline",
                _ if f.extra.reason == "selection" => "Source selection",
                _ if f.extra.reason == "threshold" => "Threshold changed",
                _ if f.extra.reason == "segmentation" => "Segmentation changed",
                _ if f.source.starts_with("lists") || f.source.starts_with("levels") => {
                    "Source selection"
                }
                _ if f.source == "taken_back"
                    || f.extra.after == "Unknown"
                    || f.extra.before == "Unknown" =>
                {
                    "Correction"
                }
                _ if f.extra.after.is_empty() && f.source != "manual" => "Source removed",
                _ => "",
            };
            let (day, at, origin, id) = (f.day, f.at, f.origin, f.id);
            raw_changes.push((
                day,
                at,
                origin,
                id,
                Change {
                    day,
                    at,
                    source: f.source,
                    word: f.word,
                    form: f.extra.display,
                    status: f.extra.after,
                    reason: reason.into(),
                },
            ));
        }
    }
    raw_changes.sort_by(|a, b| (a.0, a.1, &a.2, a.3).cmp(&(b.0, b.1, &b.2, b.3)));
    let mut all: Vec<Change> = raw_changes.into_iter().map(|x| x.4).collect();
    let mut simulated = Map::new();
    for x in &study.changes {
        if anchor.is_some_and(|a| (x.day, x.at) >= a) {
            continue;
        }
        simulated.insert((&x.source, &x.word), x);
        all.push(Change {
            day: x.day,
            at: x.at,
            source: x.source.clone(),
            word: x.word.clone(),
            form: x.form.clone(),
            status: x.status.clone(),
            reason: x.reason.clone(),
        });
    }
    if let Some((day, at)) = anchor {
        for x in simulated.values() {
            all.push(Change {
                day,
                at,
                source: x.source.clone(),
                word: x.word.clone(),
                form: x.form.clone(),
                reason: "Snapshot reconciliation".into(),
                ..Default::default()
            });
        }
    }
    all.sort_by_key(|x| (x.day, x.at));
    Ok((all, failures))
}
fn replay<'a>(all: &'a [Change], v: &Value) -> Roll<'a> {
    let mut out = Roll::default();
    let mut state = Map::<&str, Support>::new();
    let mut seen = Set::new();
    let mut totals = [0; 6];
    let chars = v["unit"] == "Characters";
    for group in all.chunk_by(|a, b| (a.day, a.at) == (b.day, b.at)) {
        let day = group[0].day;
        let mut dirty = Map::new();
        for x in group {
            if x.word.is_empty() {
                continue;
            }
            let parts = state.entry(&x.word).or_default();
            if x.status.is_empty() {
                parts.remove(x.source.as_str());
            } else {
                parts.insert(&x.source, x);
            }
            dirty.insert(x.word.as_str(), x);
        }
        let mut before = Map::new();
        for (word, x) in dirty {
            let parts = &state[word];
            let sources = parts
                .values()
                .copied()
                .filter(|s| {
                    let Some(i) = s.segment() else { return false };
                    if v["basis"] == "Anki mature" && i != 0 {
                        return false;
                    }
                    if i >= 2 && parts.get("manual").is_some_and(|x| x.status == "Unknown") {
                        return false;
                    }
                    if i == 3 && parts.contains_key("taken_back") {
                        return false;
                    }
                    true
                })
                .collect::<Vec<_>>();
            let keys = if chars {
                word.chars()
                    .filter(|c| c.is_alphabetic())
                    .map(|c| c.to_string())
                    .collect::<Set<_>>()
            } else {
                Set::from([word.to_owned()])
            };
            for key in keys {
                let entry = out.units.entry(key.clone()).or_default();
                before.entry(key).or_insert_with(|| (best(entry), x));
                if sources.is_empty() {
                    entry.remove(word);
                } else {
                    entry.insert(word, sources.clone());
                }
            }
        }
        for (key, (old, x)) in before {
            let new = best(&out.units[&key]);
            if old == new {
                continue;
            }
            if v["steps"] == true {
                out.steps.push((day, x.at, key.clone(), new))
            }
            if let Some(i) = old {
                totals[i] -= 1
            }
            if let Some(i) = new {
                totals[i] += 1
            }
            if new.is_some() == old.is_some() {
                continue;
            }
            let fresh = seen.insert(key.clone());
            let kind = if !x.reason.is_empty() {
                "Adjustments"
            } else if new.is_none() {
                "Losses"
            } else if fresh {
                "First gains"
            } else {
                "Recoveries"
            };
            out.moves.push(Movement {
                day,
                key,
                word: x.word.clone(),
                form: x.form.clone(),
                segment: new.or(old).unwrap(),
                kind,
                sign: if new.is_some() { 1 } else { -1 },
                reason: x.reason.clone(),
            });
        }
        out.daily.insert(day, totals);
    }
    out
}

pub(super) type Series = (Map<i32, i64>, Map<i32, i64>);
pub(super) type Guesses = Option<std::sync::Arc<[(crate::MetricId, forecast::view::Guess); 2]>>;
/// The last answer of [`goal_series`]. Home and Goals ask on every refresh.
static KEPT: std::sync::Mutex<Option<(String, (Series, Guesses))>> = std::sync::Mutex::new(None);
pub(super) fn trim_memory() {
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    known::trim_memory();
    reading::trim_memory();
    ranks::trim_memory();
    levels::trim_memory();
}
/// Changes with any evidence about words.
fn revision(c: &Connection, lang: &str, today: i32) -> Result<String> {
    Ok(c.query_row(
        &format!("SELECT count(*),coalesce(max(seq),0),coalesce(sum(seq),0) FROM events WHERE {}",
            rare("'baseline','change','normalize','failed','review_commit','review_undo','review_refresh','review_page'")),
        [lang],
        |r| Ok(format!("{lang}/{today}/{}/{}/{}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
    )?)
}
pub(super) fn goal_series(c: &Connection, lang: &str, today: i32) -> Result<(Series, Guesses)> {
    let key = revision(c, lang, today)? + &meta(c, "device")?;
    if let Some((k, v)) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && *k == key
    {
        return Ok(v.clone());
    }
    let study = Study::load(c, lang, today, &Value::Null)?;
    let (all, _) = observations(c, lang, today, &study)?;
    let roll = replay(&all, &Value::Null);
    let mut net = Map::new();
    for m in roll.moves {
        if m.kind != "Adjustments" {
            *net.entry(m.day).or_default() += m.sign
        }
    }
    let mut mature = roll
        .daily
        .into_iter()
        .map(|(d, n)| (d, n[0]))
        .collect::<Map<_, _>>();
    if let Some((_, &n)) = mature.last_key_value() {
        mature.insert(today, n);
    }
    let guesses = forecast::view::guesses(&study, &all).map(std::sync::Arc::new);
    let out = ((mature, net), guesses);
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, out.clone()));
    Ok(out)
}

/// Compact per-day vocabulary summary backed by `vocab_daily` so Explore and
/// Calendar can read daily counts without loading `Known` or replaying events.
pub(super) struct VocabDaily {
    pub first: Option<i32>,
    pub fresh: Map<i32, i64>,
    pub matured: Map<i32, i64>,
}

pub(super) fn vocab_daily(c: &Connection, lang: &str, today: i32) -> Result<VocabDaily> {
    let prefix = format!("{}/{}/", revision(c, lang, today)?, meta(c, "device")?);
    let stored = meta(c, &format!("vocab_daily_rev:{lang}"))?;
    if let Some(rest) = stored.strip_prefix(&prefix) {
        let first = rest.parse::<i32>().ok();
        let mut fresh = Map::new();
        let mut matured = Map::new();
        let mut stmt =
            c.prepare("SELECT day,fresh,matured FROM vocab_daily WHERE lang=?1 AND day<=?2")?;
        for row in stmt.query_map(params![lang, today], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })? {
            let (d, f, m) = row?;
            if f > 0 {
                fresh.insert(d, f);
            }
            if m > 0 {
                matured.insert(d, m);
            }
        }
        return Ok(VocabDaily {
            first,
            fresh,
            matured,
        });
    }
    let k = known::Known::load(c, lang, today)?;
    let mut fresh = Map::<i32, i64>::new();
    for (_, d, _, _) in k.fresh(i32::MIN, today) {
        *fresh.entry(d).or_default() += 1;
    }
    let mut matured = Map::<i32, i64>::new();
    for (_, d) in k.matured_first() {
        *matured.entry(d).or_default() += 1;
    }
    let mut days = Set::new();
    days.extend(fresh.keys().copied());
    days.extend(matured.keys().copied());
    days.extend(k.bulk.iter().copied());
    let rows = days
        .into_iter()
        .map(|d| {
            (
                d,
                0,
                0,
                fresh.get(&d).copied().unwrap_or(0),
                matured.get(&d).copied().unwrap_or(0),
                k.bulk.contains(&d),
            )
        })
        .collect();
    let first = k.first.map(|f| f.0);
    queue_summary(SummaryWrite::VocabDaily {
        lang: lang.to_owned(),
        rev: format!(
            "{prefix}{}",
            first.map_or_else(String::new, |d| d.to_string())
        ),
        rows,
    });
    Ok(VocabDaily {
        first,
        fresh,
        matured,
    })
}
fn num(v: &Value, key: &str, default: i32) -> i32 {
    v[key]
        .as_i64()
        // A text field sends what was typed.
        .or_else(|| v[key].as_str()?.trim().parse().ok())
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(default)
}
fn field<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v[key].as_str().unwrap_or(default)
}
fn button(label: impl ToString, patch: Value, on: bool) -> Value {
    json!({"label":label.to_string(),"patch":patch,"on":on})
}
fn action(label: &str, id: &str) -> Value {
    json!({"label":label,"action":id})
}
fn choices(v: &Value, k: &str, names: &[&str]) -> Value {
    json!({"buttons":names.iter().map(|s|button(s,json!({(k):s,"page":0}),*s==field(v,k,names[0]))).collect::<Vec<_>>()})
}
fn line(s: impl ToString) -> Value {
    json!({"label":s.to_string()})
}
fn item(label: String, word: &str) -> Value {
    json!({"label":label,"word":word})
}
fn paginate(rows: &mut Vec<Value>, v: &Value, items: Vec<Value>) {
    let n = items.len();
    let page = (num(v, "page", 0).max(0) as usize).min(n.saturating_sub(1) / 25);
    let mut btns = vec![];
    if page > 0 {
        btns.push(button("Previous", json!({"page":page-1}), false))
    }
    if page * 25 + 25 < n {
        btns.push(button("Next", json!({"page":page+1}), false))
    }
    let label = match n {
        0 => "No matching records".to_string(),
        1 => "1 result".to_string(),
        2..=25 => format!("{n} results"),
        _ => format!("{n} results · page {} of {}", page + 1, n.div_ceil(25)),
    };
    rows.push(json!({"label":label,"buttons":btns,"anchor":"list"}));
    rows.extend(items.into_iter().skip(page * 25).take(25))
}
fn breakdown(ms: &[&Movement]) -> [i64; 4] {
    let mut a = [0; 4];
    for m in ms {
        a[match m.kind {
            "First gains" => 0,
            "Recoveries" => 1,
            "Losses" => 2,
            _ => 3,
        }] += m.sign
    }
    a
}
fn chart(rows: &mut Vec<Value>, r: &Roll, v: &Value, days: i32, end: i32) {
    let Some((&start, _)) = r.daily.first_key_value() else {
        rows.push(line("No observations yet. History starts with your first vocabulary snapshot or imported reviews."));
        rows.push(
            json!({"buttons":[button("Import reviews",json!({"tab":"Import","page":0}),false)]}),
        );
        return;
    };
    let from = (end - days + 1).max(start);
    let at = |d| {
        r.daily
            .range(..=d)
            .next_back()
            .map(|(_, a)| *a)
            .unwrap_or_default()
    };
    let total = |d| at(d).iter().sum::<i64>();
    let opening = total(from - 1);
    let closing = total(end);
    let moves = r.moves.iter().filter(|m| m.day >= from).collect::<Vec<_>>();
    let [first, recovered, lost, adjust] = breakdown(&moves);
    rows.push(choices(v, "unit", &["Words", "Characters"]));
    rows.push(choices(
        v,
        "basis",
        &["Total", "Anki mature", "Since baseline"],
    ));
    let value = if v["basis"] == "Since baseline" {
        format!("{:+} since baseline", closing - total(start))
    } else {
        closing.to_string()
    };
    rows.push(json!({"headline":true,"label":format!(
        "{value} {} · {}\nHistory starts here · {}",
        if closing==1 {field(v,"unit","Words").trim_end_matches('s').to_lowercase()}else{field(v,"unit","Words").to_lowercase()},
        date(end),
        date(start)
    )}));
    let mut periods = vec![];
    if from > start {
        periods.push(button("Earlier", json!({"end":from-1,"page":0}), false))
    }
    periods.extend(
        [7, 30, 90].map(|d| button(format!("{d} days"), json!({"days":d,"page":0}), days == d)),
    );
    if end < num(v, "today", end) {
        periods.push(button("Later", json!({"end":end+days,"page":0}), false))
    }
    periods.push(button("Whole day", json!({"day":end}), false));
    rows.push(json!({"buttons":periods}));
    rows.push(line(format!("{} → {} · {opening} opening {first:+} first {recovered:+} recovered {lost:+} lost {adjust:+} adjusted = {closing}",date(from),date(end))));
    let mask = num(v, "hide", 0);
    rows.push(json!({"legend":true,"buttons":LABELS.iter().enumerate().map(|(i,l)|button(format!("{l} {}",at(end)[i]),json!({"hide":mask^(1<<i)}),mask&(1<<i)==0)).collect::<Vec<_>>()}));
    let mut d = from;
    let max = r
        .daily
        .values()
        .map(|a| a.iter().sum::<i64>())
        .max()
        .unwrap_or(1)
        .max(1);
    // Weeks, or longer steps in a long period.
    let step = (days / 13).max(7);
    while d <= end {
        let last = (d + step - 1).min(end);
        let mut a = at(last);
        for (i, val) in a.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                *val = 0
            }
        }
        let week = moves
            .iter()
            .copied()
            .filter(|m| m.day >= d && m.day <= last)
            .collect::<Vec<_>>();
        let [g, b, l, j] = breakdown(&week);
        let marker = if week.iter().any(|m| m.kind == "Adjustments") {
            format!(" · adjusted {j:+}")
        } else {
            String::new()
        };
        let n = total(last)
            - if v["basis"] == "Since baseline" {
                total(start)
            } else {
                0
            };
        rows.push(json!({"bar":a,"max":max,"label":format!("{}  ·  {n}  ·  learned {:+}{marker}",date(last),g+b+l),"patch":{"end":last,"days":last-d+1,"page":0,"list":"First gains"}}));
        d = last + 1;
    }
    rows.push(choices(
        v,
        "list",
        &[
            "Known",
            "Overlap",
            "First gains",
            "Losses",
            "Recoveries",
            "Adjustments",
        ],
    ));
    let mut filters = vec!["All sources", "Anki"];
    filters.extend(LABELS);
    rows.push(choices(v, "filter", &filters));
    let selected = |i: usize| {
        v["filter"]
            .as_str()
            .is_none_or(|f| f == LABELS[i] || f == "All sources" || f == "Anki" && i < 2)
    };
    let list = field(v, "list", "Known");
    let mut items = vec![];
    if matches!(list, "Known" | "Overlap") {
        for (key, parts) in &r.units {
            let support = parts.values().flatten().collect::<Vec<_>>();
            let mut names = Set::new();
            for x in &support {
                let name = if x.source.starts_with("anki:") {
                    format!("Anki {}", x.status)
                } else if x.source.starts_with("review:") {
                    format!("Review {}", x.status)
                } else {
                    x.source.chars().take(17).collect()
                };
                names.insert((name, x.source.as_str()));
            }
            if support.is_empty()
                || list == "Overlap" && names.len() < 2
                || !support.iter().any(|x| selected(x.segment().unwrap()))
            {
                continue;
            }
            let x = support[0];
            let forms = support
                .iter()
                .map(|x| x.form.as_str())
                .collect::<Set<_>>()
                .into_iter()
                .take(4)
                .collect::<Vec<_>>()
                .join(" / ");
            items.push(item(
                format!(
                    "{key} · {forms} · {}",
                    names
                        .into_iter()
                        .map(|x| x.0)
                        .collect::<Vec<_>>()
                        .join(" + ")
                ),
                &x.word,
            ))
        }
    } else {
        for m in moves
            .into_iter()
            .rev()
            .filter(|m| m.kind == list && selected(m.segment))
        {
            items.push(item(
                format!(
                    "{} · {:+} {} · {} · {} {}",
                    date(m.day),
                    m.sign,
                    m.key,
                    m.form,
                    LABELS[m.segment],
                    m.reason
                ),
                &m.word,
            ))
        }
    }
    paginate(rows, v, items)
}
#[allow(clippy::too_many_arguments)]
fn timeline(
    x: &ui::Ctx,
    c: &Connection,
    lang: &str,
    word: &str,
    all: &[Change],
    s: &Study,
    v: &Value,
    end: i32,
    shelf: Option<&shelf::Shelf>,
    need: &mut bool,
    rows: &mut Vec<Value>,
) -> Result<Value> {
    let ask = x;
    let mut story = words::Story::default();
    let canonical = all
        .iter()
        .rev()
        .chain(s.changes.iter().rev())
        .find(|x| x.form == word)
        .map_or(word, |x| x.word.as_str());
    let mut variants = Set::from([word.to_owned(), canonical.to_owned()]);
    let word = canonical;
    let mut events = vec![];
    let mut books = Set::new();
    let mut forms = Set::new();
    let mut lookup = None;
    let mut dated = 0;
    let mut mature = None;
    let mut encounters = 0;
    let mut later = 0;
    let mut saved = 0;
    let mut anchor: Option<(i32, i64)> = None;
    for x in all {
        if x.source.starts_with("anki:") {
            let pt = (x.day, x.at);
            anchor = Some(anchor.map_or(pt, |a| a.min(pt)));
        }
    }
    let now = story.turns(all.iter().filter(|x| x.word == word));
    let mut credited_books = Set::<String>::new();
    for x in all
        .iter()
        .filter(|x| !x.source.starts_with("review:"))
        .chain(
            s.changes
                .iter()
                .filter(|x| anchor.is_none_or(|a| (x.day, x.at) < a)),
        )
        .filter(|x| x.word == word)
    {
        forms.insert(x.form.as_str());
        if !x.form.is_empty() {
            variants.insert(x.form.clone());
        }
        if let Some(book_hash) = x.source.strip_prefix("books/") {
            if !x.status.is_empty() {
                credited_books.insert(book_hash.to_owned());
            } else {
                credited_books.remove(book_hash);
            }
        }
        if x.status == "Mature" {
            mature = Some(mature.map_or(x.at, |t: i64| t.min(x.at)))
        }
        let status = if x.status.is_empty() {
            "Removed"
        } else {
            &x.status
        };
        events.push((
            x.day,
            x.at,
            line(format!(
                "{} · {} · {status} · {} {}",
                date(x.day),
                x.form,
                x.source.chars().take(17).collect::<String>(),
                x.reason
            )),
        ));
    }
    if let Some(sh) = shelf {
        let key = known::key(ask.l, word);
        if let Some(used) = sh.used().words.get(key.as_str()) {
            variants.insert(used.shown.to_string());
        }
    }
    if lang == "zh" {
        let folded = hanstat_reading_core::knowledge::fold(word, true);
        let keys = Set::from([folded.clone()]);
        variants.insert(folded.clone());
        if let Some(extra) = known::zh_posting_forms(c, lang, &keys)?.remove(&folded) {
            variants.extend(extra);
        }
    }
    for (d, label, w) in &s.entries {
        if w == word {
            events.push((*d, 0, line(label)))
        }
    }
    for (id, a) in &s.sources {
        if !field(v, "source", "").is_empty() && field(v, "source", "") != id {
            continue;
        }
        for card in &a.batch.cards {
            if card.words.contains_key(word)
                && (field(v, "deck", "").is_empty() || v["deck"] == card.deck)
            {
                story.note = card.note;
                rows.push(json!({"label":format!("{} · card {} · {}",card.deck,card.id,card.status),"buttons":[{"label":"Find note","action":"note","note":card.note}]}))
            }
        }
    }
    let aliases = c
        .prepare("SELECT old,book FROM aliases")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Map<String, String>>>()?;
    let mut stmt=c.prepare("SELECT e.payload,e.book,NULL FROM events e WHERE e.lang=?1 AND e.word=?2 AND e.day<=?3 AND kind IN ('lookup','save','edit','remove','card','attempt')
 UNION ALL SELECT e.payload,p.book,p.offsets FROM encounters p JOIN events e ON p.origin=e.origin AND p.id=e.id WHERE p.lang=?1 AND p.word=?2 AND p.day<=?3")?;
    for spelling in variants.into_iter().filter(|w| !w.is_empty()) {
        for row in stmt.query_map(params![lang, spelling, end], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })? {
            let (raw, book, offsets) = row?;
            let book = aliases.get(&book).cloned().unwrap_or(book);
            let f: events::Fact = serde_json::from_str(&raw)?;
            if !book.is_empty() {
                books.insert(book.clone());
                *need |= shelf.is_none()
            }
            if f.kind == "lookup" {
                dated += 1;
                lookup = Some(lookup.unwrap_or(f.day).max(f.day))
            }
            let what = match (f.kind.as_str(), f.extra.reason.as_str()) {
                ("attempt", "exists") => "Card not made, the note exists",
                ("attempt", _) => "Card not made",
                ("lookup", _) => "Looked up",
                ("save", _) => "Saved",
                ("edit", _) => "Saved word edited",
                ("remove", _) => "Removed from saved words",
                ("card", _) => "Card made",
                _ => "Met",
            };
            let mut text = format!("{} · {what}", date(f.day));
            if !book.is_empty() {
                text += match shelf.map(|s| s.find(&book).map(|i| s.books[i].info.title.as_str())) {
                    Some(Some(title)) => format!(" · {title}"),
                    Some(None) => " · Removed book".into(),
                    None => String::new(),
                }
                .as_str()
            }
            let title = shelf
                .and_then(|s| s.find(&book).map(|i| s.books[i].info.title.clone()))
                .unwrap_or_else(|| {
                    if book.is_empty() {
                        String::new()
                    } else {
                        "Removed book".into()
                    }
                });
            let mut place = (f.extra.chapter, f.extra.paragraph, f.extra.start);
            let placed = offsets.is_some() || place != (0, 0, 0);
            let mut row = line(text);
            if let Some(raw) = offsets {
                let off: Vec<u32> = serde_json::from_str(&raw)?;
                encounters += off.len();
                if mature.is_some_and(|t| t < f.at) {
                    later += off.len()
                }
                place.2 = place
                    .2
                    .saturating_add(off.first().copied().unwrap_or_default());
                let m = story.met.entry(book.clone()).or_default();
                m.n += off.len();
                if f.at >= m.at {
                    (m.at, m.day, m.place) = (f.at, f.day, place)
                }
                row["buttons"] = json!([{"label":"Passage","action":"passage","book":book,"chapter":f.extra.chapter,"paragraph":f.extra.paragraph,"offset":f.extra.start.saturating_add(off.first().copied().unwrap_or_default())}])
            }
            use words::KINDS;
            if f.kind == "lookup" && placed && !book.is_empty() {
                let m = story.asked.entry(book.clone()).or_default();
                m.n += 1;
                if f.at >= m.at {
                    (m.at, m.day, m.place) = (f.at, f.day, place)
                }
            }
            let (kind, icon, tone) = match f.kind.as_str() {
                "lookup" => (KINDS[2], "search", "blue"),
                "save" | "edit" | "remove" => {
                    if f.at >= saved && f.kind != "edit" {
                        saved = f.at;
                        story.saved = f.kind == "save"
                    }
                    (KINDS[4], "bookmark", "lavender")
                }
                "card" | "attempt" => (KINDS[4], "cards", "yellow"),
                _ => (KINDS[3], "book", "accent"),
            };
            if story.note == 0 {
                story.note = f.extra.note
            }
            let sub = if placed && !title.is_empty() {
                format!("{title} · Chapter {}", place.0 + 1)
            } else {
                title
            };
            story.marks.push(words::Mark {
                day: f.day,
                at: f.at,
                kind,
                icon,
                title: what.into(),
                sub,
                tone,
                button: if placed && !book.is_empty() {
                    reading::passage(&book, place)
                } else {
                    Value::Null
                },
            });
            events.push((f.day, f.at, row))
        }
    }
    events.sort_by_key(|x| (x.0, x.1));
    let range = events
        .first()
        .map(|x| format!("{} → {}", date(x.0), date(events.last().unwrap().0)))
        .unwrap_or_else(|| "No dated evidence".into());
    let last = lookup
        .map(|d| match end - d {
            0 => "Last lookup today".to_string(),
            1 => "Last lookup yesterday".to_string(),
            n => format!("Last lookup {n} days ago"),
        })
        .unwrap_or_else(|| "No recorded lookup".into());
    // The first page it stood on is where its story begins.
    if let Some(m) = story
        .marks
        .iter_mut()
        .filter(|m| m.kind == words::KINDS[3])
        .min_by_key(|m| (m.day, m.at))
    {
        m.title = "First encounter".into()
    }
    story.word = word.to_owned();
    story.forms = forms
        .iter()
        .map(|f| f.to_string())
        .filter(|f| !f.is_empty())
        .collect();
    story.shown = field(v, "word", word).to_owned();
    story.lookups = dated;
    let aggregate = num(v, "aggregate", 0);
    story.aggregate = aggregate.max(0) as usize;
    story.detail_on = meta(c, "detail")? == "1";
    let mut seen_books = books.len();
    if seen_books == 0 && !credited_books.is_empty() {
        seen_books = credited_books.len();
    } else if !credited_books.is_empty() {
        let seen_hashes: Set<String> = books.iter().map(digest).collect();
        seen_books += credited_books
            .iter()
            .filter(|h| !seen_hashes.contains(h.as_str()))
            .count();
    }
    story.books_seen = seen_books;
    // The journal misses what was saved before it began. The client knows.
    if let Some(kept) = v["is_saved"].as_bool() {
        story.saved = kept
    }
    let known = known::Known::load(c, lang, ask.today)?;
    let shown_for_status = story.shown.clone();
    let board = words::history(ask, story, now, &known, shelf);
    let display = forms
        .into_iter()
        .filter(|w| !w.is_empty() && *w != word)
        .collect::<Vec<_>>()
        .join(" / ");
    let title = if display.is_empty() {
        word.to_owned()
    } else {
        format!("{word} · {display}")
    };
    let count = |n: usize, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    rows.push(line(format!(
        "{title}\n{range} · {} · {} · {later} after maturity\n{last} · {}",
        count(books.len(), "book"),
        count(encounters, "encounter"),
        count(dated, "dated lookup")
    )));
    if aggregate > 0 {
        rows.push(line(format!(
            "Tracker total · {aggregate} lookups, including undated history. Counted separately."
        )))
    }
    rows.push(reading::status(ask, &known, word, &shown_for_status)?);
    rows.push(json!({"buttons":[action("Saved word","saved")]}));
    paginate(rows, v, events.into_iter().rev().map(|x| x.2).collect());
    Ok(board)
}
fn summary(a: &Value) -> String {
    let d = |k: &str| {
        a[k].as_i64()
            .map(|x| date(x as i32))
            .unwrap_or_else(|| "—".into())
    };
    format!(
        "{} · refreshed {} · {} notes · {} cards ({} suspended) · {} words · {} reviews\n{} → {} · {} · {}",
        &a["identity"].as_str().unwrap()[..10],
        date((a["scanned"].as_i64().unwrap() / 86400000) as i32),
        a["notes"],
        a["cards"],
        a["suspended"],
        a["words"],
        a["reviews"],
        d("first"),
        d("last"),
        match a["decks"].as_array().unwrap().len() {
            1 => "1 deck".to_string(),
            n => format!("{n} decks"),
        },
        if a["threshold"].is_null() {
            "21-day interval".into()
        } else {
            format!("current stability ≥ {}", a["threshold"])
        }
    )
}
/// Sections and the views inside them. Only finished views are listed.
pub(super) const SECTIONS: [(&str, &[&str]); 5] = [
    (
        "Vocabulary",
        &["Vocabulary", "Cohorts", "Characters", "Levels", "Frequency"],
    ),
    (
        "Reading",
        &[
            "Time",
            "Pace",
            "Lookups",
            "Difficult words",
            "Learned",
            "Comfort",
            "Rereads",
        ],
    ),
    (
        "Library",
        &[
            "Coverage",
            "Unlocked",
            "Prepare",
            "Transfer",
            "Productive books",
            "Reinforce",
        ],
    ),
    (
        "Anki",
        &["Anki Today", "Mining", "Forecast", "What if", "Import"],
    ),
    ("Journal", &journal::TABS),
];
fn navigation(tab: &str, lang: &str) -> Vec<Value> {
    let tab_button =
        |label: &str, to: &str, on| button(label, json!({"tab":to,"page":0,"day":null}), on);
    let here = SECTIONS
        .iter()
        .find(|s| s.1.contains(&tab))
        .unwrap_or(&SECTIONS[0]);
    vec![
        json!({"nav":true,"buttons":SECTIONS.iter().map(|s|tab_button(s.0,s.1[0],s.0==here.0)).collect::<Vec<_>>()}),
        json!({"nav":true,"buttons":here.1.iter().filter(|t|**t!="Characters"||matches!(lang,"zh"|"ja")).map(|t|tab_button(t,t,*t==tab)).collect::<Vec<_>>()}),
    ]
}
/// Filters worth keeping between visits. Pages, selections of one word or book
/// and open confirmations are not.
const PASSING: [&str; 87] = [
    "catalog",
    "compact",
    "shelf_size",
    "rm_keep",
    "rm_from",
    "told",
    "manage",
    "sync",
    "library",
    "src_find",
    "more",
    "find",
    "find_in",
    "ov_at",
    "ov_back",
    "draft_range",
    "draft_from",
    "draft_to",
    "draft_book",
    "draft_listening",
    "draft_weekly",
    "day",
    "ev",
    "rec",
    "rec_at",
    "sess",
    "award",
    "card_named",
    "shown",
    "opened",
    "tracker",
    "recap_all",
    "card",
    "card_covers",
    "card_titles",
    "card_words",
    "award_list",
    "compare",
    "mined_in",
    "level_part",
    "rank_dicts",
    "plan",
    "since",
    "open",
    "undo",
    "later",
    "pass_a",
    "pass_b",
    "at",
    "saved",
    "change",
    "if_name",
    "op",
    "lang",
    "today",
    "page",
    "word",
    "aggregate",
    "is_saved",
    "end",
    "token",
    "batch",
    "clock",
    "command",
    "restore",
    "confirm",
    "hide",
    "table",
    "choose",
    "blocked",
    "book",
    "month",
    "by",
    "id",
    "others",
    "draft",
    "goal_target",
    "goal_by",
    "goal_from",
    "made",
    "pick",
    "sel",
    "band",
    "ch",
    "lv",
    "rk",
    "evidence",
];
pub(super) fn command(c: &Connection, v: &Value, shelf: Option<&shelf::Shelf>) -> Result<Value> {
    let lang = required(v, "lang")?;
    let kept = meta(c, &format!("view:{lang}"))?;
    let mut q = v.clone();
    let mut patch = json!({});
    if v["restore"] == true
        && let Ok(Value::Object(old)) = serde_json::from_str(&kept)
    {
        for (k, x) in old {
            if q[&k].is_null() {
                q[&k] = x.clone();
                patch[&k] = x;
            }
        }
    }
    let mut need = false;
    if v["command"].is_object() {
        let today = num(v, "today", -1);
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end: today,
        };
        let noted = v["command"]["do"] == "aside";
        if noted {
            set(c, "aside", "")?
        }
        let done = match if noted {
            Some(json!({}))
        } else {
            shelf::view::command(&x, shelf, &v["command"])?
        } {
            None => match goal::command(&x, shelf, &v["command"])? {
                None => match forecast::view::command(&x, &v["command"])? {
                    None => match ranks::command(&x, shelf, &v["command"])? {
                        None => match reading::command(&x, &v["command"])? {
                            None => match journal::command(&x, &v["command"])? {
                                None => manage::command(&x, &v["command"])?,
                                done => done,
                            },
                            done => done,
                        },
                        done => done,
                    },
                    done => done,
                },
                done => done,
            },
            done => done,
        };
        match done {
            Some(Value::Object(p)) => {
                for (k, x) in p {
                    q[&k] = x.clone();
                    patch[&k] = x;
                }
            }
            _ => return Err("Update 夜读 to use this action.".into()),
        }
    }
    q["command"] = Value::Null;
    let compact = v["compact"] == true && v["more"] != true;
    let mut out = render(c, &q, shelf, &mut need)?;
    let aside = meta(c, "aside")?;
    if !aside.is_empty() {
        let msg = format!(
            "The Progress history was damaged, so a new one was started. The old file is kept as {aside}. Your reading sessions and known words are added again when 夜读 starts. Goals and achievements return with the next sync or from a backup."
        );
        if let Some(main) = out["board"]["main"].as_array_mut() {
            main.insert(
                0,
                json!({
                    "t": "note",
                    "tone": "yellow",
                    "icon": "warning",
                    "title": "Progress history restarted",
                    "text": msg,
                    "button": ui::send("Got it", json!({"do": "aside"})),
                }),
            );
        }
        if let Some(rows) = out["rows"].as_array_mut() {
            let at = rows.iter().take_while(|r| r["nav"] == true).count();
            rows.insert(at, line(msg));
            rows.insert(
                at + 1,
                ui::buttons(vec![ui::send("Got it", json!({"do":"aside"}))]),
            );
            if let Some(panel) = out["panel"].as_u64() {
                out["panel"] = json!(panel + 2)
            }
        }
    }
    // When a board client asks for a compact response (and is not expanding
    // "All figures and settings"), drop unused legacy rows while keeping any
    // rows that carry `image` / `excerpt` payloads or an `aside` warning.
    if compact
        && aside.is_empty()
        && let Some(board) = out["board"].as_object()
        && board.get("rows") != Some(&json!(true))
        && let Some(rows) = out["rows"].as_array_mut()
    {
        let had_content = rows.iter().any(|r| r["nav"] != true);
        rows.retain(|r| r["image"].is_object() || r["excerpt"].is_object());
        if had_content {
            out["has_rows"] = json!(true);
        }
    }
    if need {
        out["need"] = json!("shelf")
    }
    if patch != json!({}) {
        out["patch"] = patch
    }
    let keep = q
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, x)| !PASSING.contains(&k.as_str()) && !x.is_null())
        .collect::<Map<_, _>>();
    let keep = serde_json::to_string(&keep)?;
    // A new start never opens on the controls of the history.
    let away = manage::TABS.contains(&field(&q, "tab", ""));
    if keep != kept && keep.len() < 65536 && !away {
        out["remember"] = json!([format!("view:{lang}"), keep])
    }
    Ok(out)
}
/// A page, and the day opened over it. `panel` says where the day begins, so a
/// client can put it beside the page or in a sheet.
fn render(
    c: &Connection,
    v: &Value,
    shelf: Option<&shelf::Shelf>,
    need: &mut bool,
) -> Result<Value> {
    let compact_day = v["compact"] == true && v["more"] != true && v["day"].as_i64().is_some();
    let mut out = if compact_day {
        json!({"rows": []})
    } else {
        let mut p = page(c, v, shelf, need)?;
        filters::offer(&mut p);
        p
    };
    let Some(day) = v["day"].as_i64().and_then(|d| i32::try_from(d).ok()) else {
        return Ok(out);
    };
    let catalog = shelf
        .is_none()
        .then(|| shelf::Shelf::from_catalog(&v["catalog"]))
        .flatten();
    let Some(s) = shelf.or(catalog.as_ref()) else {
        *need = true;
        return Ok(out);
    };
    let lang = required(v, "lang")?;
    let today = num(v, "today", -1);
    let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
    let x = ui::Ctx {
        c,
        lang,
        l,
        v,
        today,
        end: today,
    };
    // Only require full word-profile Shelf when a book was actually finished on
    // this exact day (needed for the "Hardest book" starting-coverage record).
    if s.is_catalog_only() && s.books.iter().any(|b| b.info.finished == Some(day)) {
        *need = true;
        return Ok(out);
    }
    let mut rows = vec![];
    let board = journal::day(&x, s, day, &mut rows)?;
    let page = out["rows"].as_array_mut().ok_or("Missing rows")?;
    let start = page.len();
    page.append(&mut rows);
    out["panel"] = json!(start);
    // A client with boards shows the day in the page's place, and Back returns.
    out["board"] = board;
    Ok(out)
}
fn page(c: &Connection, v: &Value, shelf: Option<&shelf::Shelf>, need: &mut bool) -> Result<Value> {
    let lang = required(v, "lang")?;
    let today = num(v, "today", -1);
    if !(0..=2932896).contains(&today) {
        return Err("Invalid date".into());
    }
    let end = num(v, "end", today).clamp(0, today);
    let tab = field(v, "tab", "Vocabulary");
    let mut rows = navigation(
        match tab {
            "Goal" => field(v, "goal_from", "Vocabulary"),
            _ => tab,
        },
        lang,
    );
    if matches!(
        tab,
        "Overview" | "Dates" | "Filters" | "Explore" | "Activity"
    ) {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        let catalog = (tab == "Explore" && shelf.is_none())
            .then(|| shelf::Shelf::from_catalog(&v["catalog"]))
            .flatten();
        let board = match tab {
            "Overview" => board::overview(&x)?,
            "Dates" => board::dates(&x)?,
            "Activity" => board::activity(&x)?,
            "Filters" => board::filters(&x)?,
            _ => board::explore(&x, shelf.or(catalog.as_ref()))?,
        };
        return Ok(json!({"rows":[],"board":board}));
    }
    if manage::TABS.contains(&tab) {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        return Ok(json!({"rows":[],"board":manage::show(&x)?}));
    }
    if tab == "Goal" {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        goal::form(&x, &mut rows)?;
        return Ok(json!({"rows":rows}));
    }
    if journal::TABS.contains(&tab) {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        // Calendar and Timeline only need book metadata (titles & finish dates),
        // never per-book word profiles.
        let catalog = (matches!(tab, "Calendar" | "Timeline") && shelf.is_none())
            .then(|| shelf::Shelf::from_catalog(&v["catalog"]))
            .flatten();
        let Some(s) = shelf.or(catalog.as_ref()) else {
            *need = true;
            rows.push(line("Reading Library analysis…"));
            return Ok(json!({"rows":rows}));
        };
        let mut out = json!({});
        journal::show(&x, s, tab, &mut out, &mut rows)?;
        out["rows"] = json!(rows);
        return Ok(out);
    }
    if tab == "Collection" {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        let board = shelf::boards::collection(&x, &mut rows);
        return Ok(json!({"rows":rows,"board":board}));
    }
    if SECTIONS[2].1.contains(&tab)
        || matches!(tab, "Characters" | "Levels" | "Frequency" | "Mining")
    {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        // Calendar and Timeline only need book metadata (titles & finish dates),
        // never per-book word profiles.
        let catalog = (matches!(tab, "Calendar" | "Timeline") && shelf.is_none())
            .then(|| shelf::Shelf::from_catalog(&v["catalog"]))
            .flatten();
        let Some(s) = shelf.or(catalog.as_ref()) else {
            *need = true;
            rows.push(line("Reading Library analysis…"));
            return Ok(json!({"rows":rows}));
        };
        let board = match tab {
            "Coverage" => shelf::view::coverage(&x, s, &mut rows)?,
            "Unlocked" => shelf::view::unlocked(&x, s, &mut rows)?,
            "Prepare" => shelf::view::prepare(&x, s, &mut rows)?,
            "Characters" => chars::show(&x, s, &mut rows)?,
            "Levels" => levels::show(&x, s, &mut rows)?,
            "Frequency" => ranks::show(&x, s, &mut rows)?,
            "Mining" => mining::show(&x, s, &mut rows)?,
            "Productive books" => books::show(&x, s, &mut rows)?,
            "Reinforce" => reinforce::show(&x, s, &mut rows)?,
            _ => shelf::view::transfer(&x, s, &mut rows)?,
        };
        let mut out = json!({"rows":rows});
        if !board.is_null() {
            out["board"] = board
        }
        return Ok(out);
    }
    if matches!(tab, "Forecast" | "What if") || SECTIONS[1].1.contains(&tab) {
        let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
        let x = ui::Ctx {
            c,
            lang,
            l,
            v,
            today,
            end,
        };
        let mut out = json!({});
        let mut board = Value::Null;
        if tab == "Forecast" {
            board = forecast::view::forecast(&x, &mut rows)?
        } else if tab == "Time" {
            time::show(&x, shelf, need, &mut out, &mut rows)?
        } else if tab != "What if" {
            let Some(s) = shelf else {
                *need = true;
                rows.push(line("Reading Library analysis…"));
                return Ok(json!({"rows":rows}));
            };
            reading::show(&x, s, tab, &mut out, &mut rows)?
        } else {
            board = forecast::view::what_if(&x, shelf, need, &mut rows)?
        }
        if !board.is_null() {
            out["board"] = board
        }
        out["rows"] = json!(rows);
        return Ok(out);
    }
    let s = Study::load(c, lang, if tab == "Anki Today" { today } else { end }, v)?;
    let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
    let x = ui::Ctx {
        c,
        lang,
        l,
        v,
        today,
        end,
    };
    let mut out = json!({});
    // The only collection is meant without being chosen.
    let source = match field(v, "source", "") {
        "" if tab == "Import" && s.sources.len() == 1 => s.sources.keys().next().unwrap(),
        s => s,
    };
    if tab == "Import" {
        rows.push(line("Review snapshots · selected decks and fields only. Import replaces the matching collection. Re-link only if the two identities refer to the same collection."));
        let paused = c
            .prepare("SELECT 1 FROM meta WHERE key=?")?
            .exists([format!("review_cursor:{lang}")])?;
        let mut buttons = vec![
            action("Read Progress file", "read"),
            action(
                if paused {
                    "Resume Anki scan"
                } else {
                    "Scan Anki"
                },
                "scan",
            ),
        ];
        if paused {
            buttons.push(action("Discard paused scan", "drop_cursor"))
        }
        rows.push(json!({"buttons":buttons}));
        let preview = reviews::command(c, &json!({"lang":lang,"action":"preview"}))?;
        if !preview.is_null() {
            let mut b = vec![
                action("Confirm import", "commit"),
                action("Discard", "discard"),
            ];
            if s.sources.contains_key(source) && preview["identity"] != source {
                b.push(action("Re-link to selected", "link"))
            }
            rows.push(json!({"label":format!("Preview · {}\n{}",summary(&preview),preview["decks"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" · ")),"buttons":b}));
            out["token"] = preview["token"].clone();
        }
        let chosen = Some(source).filter(|id| s.sources.contains_key(*id));
        out["board"] = anki::data(&x, &s, chosen, &preview, paused);
    }
    let details = tab == "Import" || v["details"] == true;
    if !s.sources.is_empty() && tab != "Import" {
        let current = field(v, "deck", "");
        let title = if details {
            "Hide sources"
        } else {
            "Sources & decks"
        };
        rows.push(json!({"buttons":[button(title,json!({"details":!details}),details)],"label":format!("Imported reviews · {} · {}",if s.refreshed==0{"unavailable".into()}else{date(s.refreshed)},if current.is_empty(){"all decks"}else{current})}));
    }
    if !s.sources.is_empty() && details {
        let mut b = vec![button(
            "All collections",
            json!({"source":"","deck":"","page":0}),
            source.is_empty(),
        )];
        for (id, a) in &s.sources {
            b.push(button(
                &id[..10],
                json!({"source":id,"deck":"","page":0}),
                id == source,
            ));
            if id == source || source.is_empty() {
                rows.push(line(summary(&a.batch.summary())))
            }
            if id == source && tab == "Import" {
                out["batch"] = json!(a.key);
                rows.push(
                    json!({"buttons":[action("Export file","export"),action("Undo batch","undo")]}),
                )
            }
        }
        rows.push(json!({"buttons":b}));
        if tab != "Import" {
            let mut b = vec![button(
                "All decks",
                json!({"deck":"","page":0}),
                field(v, "deck", "").is_empty(),
            )];
            b.extend(
                s.decks
                    .iter()
                    .map(|d| button(d, json!({"deck":d,"page":0}), v["deck"] == *d)),
            );
            rows.push(json!({"buttons":b}));
            rows.push(line("Imported reviews · current deck and fields applied retrospectively. Historical maturity uses intervals, never current stability. Recorded Anki snapshots take precedence from the first observation."))
        }
    } else if s.sources.is_empty() && tab != "Vocabulary" && tab != "Import" {
        rows.push(line(
            "No review snapshot. Import a Progress file or enable review sync.",
        ))
    }
    if end != today {
        rows.push(json!({"buttons":[button("Back to today",json!({"end":today,"days":null,"page":0}),false)]}))
    }
    if tab == "Import" {
        anki::explain(&mut rows)
    }
    if tab == "Anki Today" {
        out["board"] = anki::reviews(&x, &s)
    }
    if tab == "Anki Today" && s.refreshed == 0 {
        rows.push(line(
            "Completed, due and streak unavailable until a review snapshot is imported.",
        ));
    } else if tab == "Anki Today" {
        let count = s.counts.get(&end).copied().unwrap_or_default();
        let mut streak = 0;
        while s.counts.contains_key(&(end - streak)) {
            streak += 1
        }
        let due = match s.due {
            Some(n) if end == s.refreshed => format!(
                "{} due when last read",
                hanstat_stats::stats::format_int_commas(n as u64)
            ),
            _ => "due unknown".into(),
        };
        let when = if s.refreshed < end {
            "Stale scan"
        } else if count == 0 {
            "No reviews"
        } else {
            "Recorded"
        };
        rows.push(json!({"label":format!("{} · {when} · {count} completed · {due} · {streak} day streak\nReading days · Anki rollover unavailable unless supplied",date(end)),
            "buttons":[button("Whole day",json!({"day":end}),false)]}));
        let heat = (today - 364..=today)
            .map(|d| s.counts.get(&d).copied().unwrap_or_default())
            .collect::<Vec<_>>();
        rows.push(json!({"heat":heat,"start":today-364}));
        paginate(
            &mut rows,
            v,
            s.activity
                .iter()
                .rev()
                .filter(|x| x.0 == end)
                .map(|x| item(x.1.clone(), &x.2))
                .collect(),
        )
    } else if tab == "Cohorts" {
        s.cohorts(c, lang, v, end, &mut rows)?;
        out["board"] = words::retention(&x, &s)
    } else if tab != "Import" {
        if let Some(w) = v["word"].as_str().filter(|s| !s.is_empty()) {
            let full_study = if s.scoped {
                Study::load(c, lang, end, &Value::Null)?
            } else {
                s
            };
            let (all, failures) = observations(c, lang, end, &full_study)?;
            if failures > 0 {
                rows.push(line(format!(
                    "{failures} unavailable scans · last observed membership retained"
                )))
            }
            out["board"] = timeline(
                &x,
                c,
                lang,
                w,
                &all,
                &full_study,
                v,
                end,
                shelf,
                need,
                &mut rows,
            )?
        } else {
            let (all, failures) = observations(c, lang, end, &s)?;
            if failures > 0 {
                rows.push(line(format!(
                    "{failures} unavailable scans · last observed membership retained"
                )))
            }
            let r = replay(&all, v);
            out["stock"] = json!(r.daily.last_key_value().map(|x| x.1));
            chart(&mut rows, &r, v, x.days(), end);
            out["board"] = words::growth(&x, &r);
        }
    }
    out["rows"] = json!(rows);
    Ok(out)
}

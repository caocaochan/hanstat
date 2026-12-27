//! An append-only operation has a device/sequence identity. The category-1
//! protocol replays it unchanged. Concurrent edits sort by logical clock then
//! identity, independently of arrival order. Only explicit correction can
//! clear a crossing. Archived and deleted goals never compete for the pin.
pub(super) mod boards;
mod objective;
mod options;
mod page;
mod planning;
mod scenario;
use super::*;
use crate::{MetricId, goals::*};
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::{format_ymd, parse_ymd};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Change {
    key: String,
    order: u64,
    id: String,
    day: i32,
    action: String,
    revision: String,
    definition: Option<Revision>,
    outcome: Option<Outcome>,
}
#[derive(Default)]
struct State {
    revisions: Vec<Revision>,
    outcomes: BTreeMap<String, Outcome>,
    paused: Vec<(i32, Option<i32>)>,
    archived: bool,
    deleted: bool,
}
impl State {
    fn apply(&mut self, change: &Change) {
        match change.action.as_str() {
            "create" | "edit" => {
                if let Some(r) = &change.definition {
                    self.revisions.retain(|prev| prev.effective < r.effective);
                    self.revisions.push(r.clone());
                }
            }
            "pause" if !self.is_paused() => self.paused.push((change.day, None)),
            "resume" if self.is_paused() => self.paused.last_mut().unwrap().1 = Some(change.day),
            "archive" => self.archived = true,
            "restore" => self.archived = false,
            "delete" => self.deleted = true,
            "correct" => {
                self.outcomes.retain(|key, _| {
                    key != &change.revision
                        && !key.starts_with(&format!("{}/", change.revision))
                        && !key.starts_with("step/")
                });
            }
            "result" => {
                if let Some(new) = &change.outcome {
                    let o = self.outcomes.entry(change.revision.clone()).or_default();
                    o.crossed = o.crossed.into_iter().chain(new.crossed).min();
                    if o.deadline_value.is_none() {
                        o.deadline_value = new.deadline_value;
                    }
                }
            }
            _ => {}
        }
    }
    fn is_paused(&self) -> bool {
        self.paused.last().is_some_and(|p| p.1.is_none())
    }
    fn current(&self, today: i32) -> Option<&Revision> {
        self.revisions
            .iter()
            .rev()
            .find(|r| r.effective <= today)
            .or_else(|| self.revisions.first())
    }
}
struct Journal<'a> {
    c: &'a Connection,
    lang: &'a str,
    clock: &'a Value,
    day: i32,
    order: u64,
    device: String,
}
impl Journal<'_> {
    fn next(&self) -> String {
        digest(format!("{}/{}/{}", self.device, self.lang, self.order + 1))[..32].to_owned()
    }
    fn append(
        &mut self,
        id: &str,
        action: &str,
        revision: &str,
        definition: Option<Revision>,
        outcome: Option<Outcome>,
    ) -> Result<Change> {
        let key = self.next();
        self.order += 1;
        let change = Change {
            key: key.clone(),
            id: id.to_owned(),
            order: self.order,
            day: self.day,
            action: action.to_owned(),
            revision: revision.to_owned(),
            definition,
            outcome,
        };
        let raw = serde_json::to_string(&change)?;
        if raw.len() > 45000 {
            return Err("Selection too large for a synced goal".into());
        }
        events::event(
            self.c,
            &json!({"kind":"goal","lang":self.lang,"clock":self.clock,
            "word":format!("g3/{}/{key}",self.lang),"extra":{"after":raw,"revision":"1"}}),
        )?;
        Ok(change)
    }
}
#[derive(Default)]
struct Inputs {
    today: i32,
    activity: Vec<(String, i32, i64, i64, i64)>,
    finished: BTreeMap<String, i32>,
    aliases: BTreeMap<String, String>,
    mature: BTreeMap<i32, i64>,
    net: BTreeMap<i32, i64>,
    stock: BTreeMap<i32, i64>,
    bulk: BTreeSet<i32>,
    unavailable: bool,
    guesses: lexicon::Guesses,
    /// Notes created, by day.
    cards: BTreeMap<i32, i64>,
    /// The first recorded day.
    recorded: Option<i32>,
    /// Analysis-based series, by [`series_key`].
    series: BTreeMap<String, (BTreeMap<i32, i64>, BTreeSet<i32>)>,
}
fn series_key(d: &GoalDefinition) -> String {
    let what = d.books.first().map_or(d.rule.as_str(), String::as_str);
    format!("{}:{:?}:{}", d.lang.tag(), d.metric, &digest(what)[..16])
}
/// Changed days only. The reader fills the gaps up to `today`.
#[derive(Default, Serialize, Deserialize)]
struct Series {
    fresh: String,
    days: Vec<(i32, i64)>,
    bulk: BTreeSet<i32>,
}
/// A value holds until it changes.
fn filled(changes: &BTreeMap<i32, i64>, today: i32) -> BTreeMap<i32, i64> {
    let mut out = BTreeMap::new();
    let ends = changes.keys().skip(1).copied().chain([today + 1]);
    for ((&day, &n), end) in changes.iter().zip(ends) {
        out.extend((day..end).map(|d| (d, n)))
    }
    out
}
impl Inputs {
    /// Goals on book coverage read a stored series, so an ordinary refresh
    /// needs no analysis. Returns whether one is out of date.
    fn analysis(
        &mut self,
        c: &Connection,
        shelf: Option<&shelf::Shelf>,
        d: &GoalDefinition,
    ) -> Result<bool> {
        let key = series_key(d);
        if self.series.contains_key(&key) {
            return Ok(false);
        }
        if d.metric.ratio() {
            let days = lexicon::reading::series(c, d.lang, self.today, d.metric, &d.rule)?;
            self.series.insert(key, (days, BTreeSet::new()));
            return Ok(false);
        }
        if matches!(d.metric, MetricId::Characters | MetricId::Curriculum) {
            let (days, bulk) = if d.metric == MetricId::Characters {
                lexicon::chars::series(c, d.lang, self.today, &d.rule)?
            } else {
                lexicon::levels::series(c, d.lang, self.today, &d.rule)?
            };
            self.series.insert(key, (filled(&days, self.today), bulk));
            return Ok(false);
        }
        if !d.metric.shelf() {
            return Ok(false);
        }
        let lang = d.lang.tag();
        let fresh = format!("{}/{}", shelf::evidence(c, lang)?, self.today);
        let slot = format!("series:{key}");
        let mut s: Series = serde_json::from_str(&meta(c, &slot)?).unwrap_or_default();
        if let Some(shelf) = shelf {
            let book = d.books.first().map(|id| self.aliases.get(id).unwrap_or(id));
            let (days, bulk) = lexicon::shelf_goal(
                c,
                shelf,
                lang,
                self.today,
                book.map(String::as_str),
                &d.rule,
            )?;
            // A removed book keeps the values it had.
            if !days.is_empty() {
                let mut last = None;
                s = Series {
                    fresh: fresh.clone(),
                    days: days
                        .into_iter()
                        .filter(|(_, n)| last.replace(*n) != Some(*n))
                        .collect(),
                    bulk,
                };
                set(c, &slot, serde_json::to_string(&s)?)?;
            }
        }
        let stale = s.fresh != fresh;
        let mut daily = filled(&s.days.iter().copied().collect(), self.today);
        // Without a current analysis, today is unknown rather than unchanged.
        if stale {
            daily.remove(&self.today);
        }
        self.series.insert(key, (daily, s.bulk));
        Ok(stale && shelf.is_none())
    }

    fn read(c: &Connection, v: &Value, lang: &str, today: i32, track: bool) -> Result<Self> {
        let mut s = Self {
            today,
            unavailable: v["unavailable"] == true,
            ..Default::default()
        };
        let mut stmt=c.prepare(
            "SELECT book,day,ms,listening,units FROM native_days WHERE lang=? AND day<=? ORDER BY day"
        )?;
        s.activity = stmt
            .query_map(params![lang, today], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        s.aliases = c
            .prepare("SELECT old,book FROM aliases")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for b in v["catalog"].as_array().into_iter().flatten() {
            if let (Some(id), Some(day)) = (b["id"].as_str(), b["finished"].as_i64())
                && (-25567..=today as i64).contains(&day)
            {
                let canonical = s.aliases.get(id).map_or(id, String::as_str);
                let stored = s.finished.entry(canonical.into()).or_insert(day as i32);
                *stored = (*stored).min(day as i32);
            }
        }
        s.cards = lexicon::mining::created(c, lang, today)?;
        s.recorded = c.query_row("SELECT min(day) FROM events WHERE lang=?", [lang], |r| {
            r.get(0)
        })?;
        let prefix = format!("stock:{lang}:");
        let mut stmt = c.prepare("SELECT key,value FROM meta WHERE key GLOB ?")?;
        for pair in stmt.query_map([format!("{prefix}*")], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (k, n) = pair?;
            let day = k[prefix.len()..].parse()?;
            if day < today {
                s.stock.insert(day, n.parse()?);
            }
        }
        if let Some(n) = v["known"]
            .as_i64()
            .filter(|n| (0..=1_000_000_000_000).contains(n))
        {
            s.stock.insert(today, n);
            if track && meta(c, "paused")? != "1" {
                set(c, &format!("{prefix}{today}"), n)?
            }
        }
        let mut stmt=c.prepare("SELECT DISTINCT day FROM events WHERE lang=? AND day BETWEEN ? AND ? AND
            (kind IN ('normalize','baseline') OR (kind='change' AND (source LIKE 'lists%' OR source LIKE 'levels%' OR source LIKE 'books%')))")?;
        s.bulk = stmt
            .query_map(params![lang, today - 27, today], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(s)
    }
    // A book-day with reading time but no page turn still contributes to elapsed time.
    // Use this same window in the simulator, including when a goal is backdated.
    fn pace(&self, accepts: impl Fn(&String) -> bool) -> (i64, i64) {
        self.activity
            .iter()
            .filter(|(id, day, _, _, _)| {
                *day >= self.today - 27 && !hanstat_stats::stats::is_comic(id) && accepts(id)
            })
            .fold((0i64, 0i64), |(units, ms), (_, _, t, _, n)| {
                (units.saturating_add(*n), ms.saturating_add(*t))
            })
    }
    fn guess(&self, metric: MetricId) -> Option<&lexicon::forecast::view::Guess> {
        let all = self.guesses.as_ref()?;
        all.iter()
            .find(|g| g.0 == metric)
            .map(|g| &g.1)
            .filter(|g| g.usable())
    }
    /// The review history says more about the coming months than last month's
    /// average. The average stays the fallback, and keeps its place as the
    /// observed rate.
    fn foresee(&self, d: &GoalDefinition, e: &mut Evidence) {
        if let Some(g) = self.guess(d.metric)
            && let Some(&n) = e.daily.get(&self.today)
        {
            e.path = g.path(n, self.today);
            e.basis = g.basis();
        }
    }
    fn evidence(&self, d: &GoalDefinition) -> Evidence {
        use MetricId::*;
        let mut e = Evidence::default();
        if d.metric.shelf() || d.metric.ratio() || matches!(d.metric, Characters | Curriculum) {
            if let Some((daily, bulk)) = self.series.get(&series_key(d)) {
                e.daily = daily.clone();
                e.bulk = bulk.clone();
            }
            e.observed_from = e.daily.keys().next().copied();
            return e;
        }
        if matches!(d.metric, MatureWords | NetGrowth) {
            e.daily = if d.metric == MatureWords {
                filled(&self.mature, self.today)
            } else {
                self.net.clone()
            };
            if d.metric == MatureWords {
                e.bulk = self.bulk.clone();
            }
            e.observed_from = self.mature.keys().next().copied();
            e.unavailable = e.observed_from.is_none();
            self.foresee(d, &mut e);
            return e;
        }
        if d.metric == Vocabulary {
            e.daily = self.stock.clone();
            e.bulk = self.bulk.clone();
            e.observed_from = e.daily.keys().next().copied();
            self.foresee(d, &mut e);
            return e;
        }
        if d.metric == Cards {
            e.daily = self.cards.clone();
            e.observed_from = self.recorded;
            return e;
        }
        e.unavailable = self.unavailable;
        let ids: BTreeSet<_> = d
            .books
            .iter()
            .map(|id| self.aliases.get(id).unwrap_or(id))
            .collect();
        let accepts =
            |id: &String| ids.is_empty() || ids.contains(self.aliases.get(id).unwrap_or(id));

        for (id, day, ms, listening, units) in &self.activity {
            if !accepts(id) {
                continue;
            }
            e.observed_from.get_or_insert(*day);
            let n = match d.metric {
                Reading => *ms,
                Listening => *listening,
                Volume => *units,
                ActiveDays => {
                    if *ms > 0 || *listening > 0 || *units > 0 {
                        e.daily.insert(*day, 1);
                    }
                    continue;
                }
                _ => continue,
            };
            let entry = e.daily.entry(*day).or_default();
            *entry = entry.saturating_add(n);
        }
        if d.metric == Volume {
            let (units, ms) = self.pace(accepts);
            e.speed = if let Some(manual) = d.plan.speed {
                Some(manual as f64)
            } else if ms > 0 && units > 0 {
                Some(units as f64 * 60000. / ms as f64)
            } else {
                None
            };
        }
        if matches!(d.metric, Finished | Series | Book) {
            for (id, day) in &self.finished {
                if accepts(id) {
                    *e.daily.entry(*day).or_default() += 1;
                }
            }
        }
        e
    }
}
/// A running goal, for the pages that plan towards it.
pub(super) struct Open {
    pub id: String,
    pub title: String,
    pub definition: GoalDefinition,
    pub paused: Vec<(i32, Option<i32>)>,
    /// Milestones still ahead, the final one included.
    pub steps: Vec<(i32, i64)>,
}
impl Open {
    fn new(id: &str, d: &GoalDefinition, s: &State, today: i32) -> Self {
        let mut steps = d.plan.steps.clone();
        if steps.is_empty() {
            steps.extend(d.deadline.map(|day| (day, d.target)))
        }
        steps.retain(|x| x.0 > today);
        Self {
            id: id.into(),
            title: title(d),
            definition: d.clone(),
            paused: s.paused.clone(),
            steps,
        }
    }
    /// The definition as an editor would send it back.
    pub fn draft(&self) -> Value {
        let d = &self.definition;
        json!({"metric":d.metric,"scope":d.scope,"books":d.books,"label":d.label,"rule":d.rule,
            "lifetime":d.lifetime,"target":d.target,"start":format_ymd(d.start),
            "deadline":d.deadline.map(format_ymd),"options":options::fields(d)})
    }
}
/// Goals of one metric that are neither archived, paused nor over, the pinned one first.
pub(super) fn open(c: &Connection, lang: Lang, today: i32, metric: MetricId) -> Result<Vec<Open>> {
    let (_, states, pin) = load(c, lang)?;
    let mut out = states
        .iter()
        .filter(|(_, s)| !s.archived && !s.deleted && !s.is_paused())
        .filter_map(|(id, s)| Some((id, s, s.current(today)?)))
        .filter(|(_, s, r)| {
            let d = &r.definition;
            d.metric == metric
                && d.deadline.is_none_or(|end| end >= today)
                && (!d.plan.steps.is_empty()
                    || s.outcomes.get(&r.key).is_none_or(|o| o.crossed.is_none()))
        })
        .map(|(id, s, r)| Open::new(id, &r.definition, s, today))
        .collect::<Vec<_>>();
    out.sort_by_key(|o| o.id != pin);
    Ok(out)
}
/// Every goal, period and milestone that was reached, by the day it happened.
/// A combined objective is named by its members.
pub(super) fn reached(
    c: &Connection,
    lang: Lang,
    today: i32,
) -> Result<Vec<lexicon::journal::Reached>> {
    let mut out = vec![];
    for (id, s) in load(c, lang)?.1.iter().filter(|(_, s)| !s.deleted) {
        for (key, o) in &s.outcomes {
            let Some(day) = o.crossed.filter(|d| *d <= today) else {
                continue;
            };
            let Some(r) = s
                .revisions
                .iter()
                .find(|r| *key == r.key || key.starts_with(&format!("{}/", r.key)))
                .or_else(|| s.current(today))
            else {
                continue;
            };
            let d = &r.definition;
            let step = key
                .strip_prefix("step/")
                .and_then(|k| k.rsplit('/').next()?.parse::<u64>().ok());
            let n = step.unwrap_or(d.target.max(0) as u64);
            let mut text = format!(
                "{} · {} {}",
                title(d),
                hanstat_stats::stats::format_int_commas(n),
                d.metric.goal(lang).unit
            );
            if step.is_some() {
                text += " · milestone"
            } else if let Some(from) = key
                .strip_prefix(&format!("{}/", r.key))
                .and_then(|k| k.parse::<i32>().ok())
            {
                text += &format!(" · period from {}", format_ymd(from))
            }
            let due = match step {
                Some(_) => key
                    .strip_prefix("step/")
                    .and_then(|k| k.split('/').next()?.parse().ok()),
                None => key
                    .strip_prefix(&format!("{}/", r.key))
                    .and_then(|k| k.parse::<i32>().ok())
                    .map(|from| {
                        if d.plan.cycle == crate::schedule::Cycle::Rolling {
                            from + d.plan.length.max(1) - 1
                        } else {
                            d.plan.bounds(d.start, from).1
                        }
                    })
                    .or(d.deadline),
            };
            out.push(lexicon::journal::Reached {
                day,
                text,
                id: id.clone(),
                name: boards::aim(d, n as i64),
                due,
            })
        }
    }
    out.sort_by(|a, b| (a.day, &a.text).cmp(&(b.day, &b.text)));
    Ok(out)
}
/// The page that plans towards this goal.
fn link(d: &GoalDefinition) -> Value {
    match d.metric {
        MetricId::MatureWords => {
            json!({"label":"Forecast","query":{"tab":"Forecast","measure":"Mature words"}})
        }
        MetricId::Vocabulary => {
            json!({"label":"Forecast","query":{"tab":"Forecast","measure":"Known words"}})
        }
        MetricId::Accessible => json!({"label":"Accessible books","query":{"tab":"Unlocked"}}),
        MetricId::Fluency => json!({"label":"Pace","query":{"tab":"Pace"}}),
        MetricId::Independence => json!({"label":"Lookups","query":{"tab":"Lookups"}}),
        MetricId::Characters => {
            let (rule, by) = d.rule.split_once('/').unwrap_or_default();
            json!({"label":"Characters","query":{"tab":"Characters","chars_rule":rule,"chars_by":by}})
        }
        MetricId::Curriculum => {
            let p = d.rule.split('/').collect::<Vec<_>>();
            let (from, to) = p
                .get(2)
                .and_then(|s| s.split_once('-'))
                .unwrap_or_default();
            let cumulative = from == "1" && to != "1";
            json!({"label":"Remaining words","query":{"tab":"Levels","edition":p.get(1),"edition_by":p.get(3),
                "cumulative":cumulative,"open":format!("level:{to}"),"level_part":"Remaining"}})
        }
        MetricId::Cards => json!({"label":"Mining","query":{"tab":"Mining"}}),
        _ => Value::Null,
    }
}
fn title(d: &GoalDefinition) -> String {
    let name = d.metric.goal(d.lang).name;
    if d.metric == MetricId::Combined {
        d.label.clone()
    } else if d.label.is_empty() {
        name.to_string()
    } else {
        format!("{name} · {}", d.label)
    }
}
fn load(c: &Connection, lang: Lang) -> Result<(Vec<Change>, BTreeMap<String, State>, String)> {
    let mut stmt = c.prepare("SELECT definition FROM goals WHERE id GLOB ?")?;
    let mut log = Vec::new();
    for row in stmt.query_map([format!("g3/{}/*", lang.tag())], |r| r.get::<_, String>(0))? {
        let raw = row?;
        if !known_metric(&raw) {
            continue;
        }
        let change: Change = serde_json::from_str(&raw)?;
        if change.order >= i64::MAX as u64 {
            return Err("Invalid goal order".into());
        }
        if let Some(r) = &change.definition {
            r.definition.validate()?;
            if r.definition.lang != lang {
                return Err("Inconsistent goal language".into());
            }
        }
        log.push(change);
    }
    log.sort_by(|a, b| (a.order, &a.key).cmp(&(b.order, &b.key)));
    let mut states = BTreeMap::<String, State>::new();
    let mut pin = String::new();
    for change in &log {
        if change.action == "pin" {
            pin = change.id.clone()
        }
        if change.action == "unpin" {
            pin.clear()
        }
        states.entry(change.id.clone()).or_default().apply(change);
    }
    Ok((log, states, pin))
}
fn date(s: &str) -> Result<i32> {
    if s.len() != 10 || !s.is_ascii() {
        return Err("Use YYYY-MM-DD".into());
    }
    parse_ymd(s)
        .filter(|n| format_ymd(*n) == s)
        .ok_or_else(|| "Enter a valid calendar date.".into())
}
fn make(v: &Value, lang: Lang) -> Result<GoalDefinition> {
    let metric: MetricId = serde_json::from_value(v["metric"].clone())?;
    let scope = required(v, "scope")?.to_owned();
    let plan = options::parse(&v["options"])?;
    let label = if metric == MetricId::Combined {
        options::field(&v["options"], "name").to_owned()
    } else {
        v["label"].as_str().unwrap_or("").to_owned()
    };
    let books: BTreeSet<String> = serde_json::from_value(v["books"].clone())?;
    let finish = matches!(metric, MetricId::Series | MetricId::Book);
    let deadline = match v["deadline"].as_str() {
        None if v["deadline"].is_null() => None,
        Some("") => None,
        Some(s) => Some(date(s)?),
        _ => return Err("Invalid deadline".into()),
    };
    let d = GoalDefinition {
        rule: v["rule"].as_str().unwrap_or("").to_owned(),
        metric,
        lang,
        scope,
        books: books.clone(),
        label,
        start: date(required(v, "start")?)?,
        deadline: if plan.cycle == crate::schedule::Cycle::Once && metric != MetricId::Combined {
            deadline
        } else {
            None
        },
        plan,
        lifetime: finish || v["lifetime"] == true,
        target: if metric == MetricId::Combined {
            100
        } else if finish {
            books.len() as i64
        } else {
            v["target"].as_i64().ok_or("Enter a whole number.")?
        },
    };
    d.validate()?;
    Ok(d)
}

/// A later version can add a metric. Its goals wait for the update.
fn known_metric(raw: &str) -> bool {
    serde_json::from_str::<Value>(raw).is_ok_and(|v| {
        let m = &v["definition"]["definition"]["metric"];
        m.is_null() || serde_json::from_value::<MetricId>(m.clone()).is_ok()
    })
}
pub(super) fn command(c: &Connection, v: &Value, shelf: Option<&shelf::Shelf>) -> Result<Value> {
    let code = required(v, "lang")?;
    let lang = Lang::from_code(code)
        .filter(|l| l.tag() == code)
        .ok_or("Unknown goal language")?;
    let today: i32 = v["today"].as_i64().ok_or("Missing study day")?.try_into()?;
    if !(-25567..=2932896).contains(&today) {
        return Err("Invalid study day".into());
    }
    let at = v["clock"]["at"]
        .as_i64()
        .ok_or("Missing evaluation instant")?;
    let action = v["action"].as_str().unwrap_or("list");
    if action == "simulate" {
        return scenario::simulate(v, lang);
    }
    if action == "annual" {
        return objective::annual(c, v, today, shelf);
    }
    let (log, mut states, mut pin) = load(c, lang)?;
    let mut journal = Journal {
        c,
        day: today,
        lang: code,
        clock: &v["clock"],
        order: log.last().map_or(0, |x| x.order),
        device: meta(c, "device")?,
    };
    let id = v["id"].as_str().unwrap_or_default();
    let track = states.values().any(|s| {
        !s.archived
            && !s.deleted
            && s.current(today)
                .is_some_and(|r| r.definition.metric == MetricId::Vocabulary)
    }) || (action == "create" && v["draft"]["metric"] == "Vocabulary");
    let mut input = Inputs::read(c, v, code, today, track && action != "preview")?;
    if matches!(
        v["draft"]["metric"].as_str(),
        Some("MatureWords" | "NetGrowth" | "Vocabulary")
    ) || states.values().any(|s| {
        !s.deleted
            && s.revisions.iter().any(|r| {
                matches!(
                    r.definition.metric,
                    MetricId::MatureWords | MetricId::NetGrowth | MetricId::Vocabulary
                )
            })
    }) {
        ((input.mature, input.net), input.guesses) = lexicon::goal_series(c, code, today)?;
    }
    let mut need = false;
    for s in states.values().filter(|s| !s.deleted) {
        for r in &s.revisions {
            need |= input.analysis(c, shelf, &r.definition)?
        }
    }
    let mut preview = None;
    let mut created = None;
    if action != "list" {
        let creating = action == "create" || action == "duplicate";
        let target = if creating {
            journal.next()
        } else {
            id.to_owned()
        };
        let previous = states
            .get(id)
            .filter(|s| !s.deleted)
            .and_then(|s| s.current(today))
            .cloned();
        if !matches!(action, "create" | "preview") && previous.is_none() {
            return Err("Goal unavailable. Refresh the list.".into());
        }
        let mut definition = None;
        match action {
            "create" | "edit" | "preview" | "duplicate" => {
                let mut d = if action == "duplicate" {
                    let mut d = previous.as_ref().unwrap().definition.clone();
                    d.deadline = d.deadline.map(|end| today + (end - d.start));
                    for (day, _) in &mut d.plan.steps {
                        *day += today - d.start;
                    }
                    d.start = today;
                    d.validate()?;
                    d
                } else {
                    make(&v["draft"], lang)?
                };
                let effective = if action == "edit"
                    || (action == "preview" && previous.is_some() && v["effective"].is_string())
                {
                    date(required(v, "effective")?)?
                } else {
                    d.start
                };
                if effective < d.start || d.deadline.is_some_and(|end| effective > end) {
                    return Err("Choose an edit date within the goal period.".into());
                }
                objective::check(&d, &states, today)?;
                if previous.as_ref().is_some_and(|r| {
                    (r.definition.metric == MetricId::Combined) != (d.metric == MetricId::Combined)
                }) && !creating
                {
                    return Err("Create a separate objective to change the goal type.".into());
                }
                need |= input.analysis(c, shelf, &d)?;
                let evidence = input.evidence(&d);
                if action != "duplicate" {
                    let baseline = if d.metric.stock() {
                        evidence.daily.get(&today).copied().unwrap_or_default() / d.metric.scale()
                    } else {
                        0
                    };
                    options::chain(
                        &mut d,
                        &v["draft"]["options"],
                        previous.as_ref(),
                        states.get(id),
                        today,
                        baseline,
                    )?;
                }
                let mut r = Revision {
                    key: journal.next(),
                    effective,
                    definition: d,
                    baseline: None,
                };
                let eval = Occurrence {
                    id: &target,
                    revision: &r,
                    pauses: vec![],
                    recorded: Outcome::default(),
                }
                .evaluate(&evidence, today);
                r.baseline = if r.definition.metric.stock() {
                    eval.value
                } else {
                    eval.value.zip(eval.delta).map(|(v, delta)| v - delta)
                };
                if action == "preview" {
                    let blank = State::default();
                    let state = states.get(id).unwrap_or(&blank);
                    let as_of = today.max(effective);
                    let mut view = planning::project(&r, state, &evidence, as_of);
                    if let Some(old) = &previous {
                        let prior =
                            planning::project(old, state, &input.evidence(&old.definition), as_of);
                        if old.definition.metric == r.definition.metric {
                            let effort = |x: Option<f64>| {
                                x.map(|n| format!("{:.0}", n.ceil()))
                                    .unwrap_or_else(|| "—".into())
                            };
                            view.notes.insert(0,format!("From {} · {} → {} {} on that day, assuming no additional activity",format_ymd(as_of),effort(prior.eval.today_work),effort(view.eval.today_work),view.eval.unit));
                        }
                    }
                    let mut info = serde_json::to_value(&view.eval)?;
                    info["notes"] = json!(view.notes);
                    info["calendar"] = json!(view.calendar);
                    info["periods"] = json!(view.periods);
                    info["options"] = options::fields(&r.definition);
                    info["description"] =
                        json!(describe(&view.eval, &view.revision.definition, as_of));
                    preview = Some(info);
                }
                definition = Some(r);
            }
            "pin" => pin = target.clone(),
            "unpin" => pin.clear(),
            "delete" if v["confirm"] != true => return Err("Confirm deletion first".into()),
            "correct" if v["confirm"] != true => return Err("Confirm recalculation first".into()),
            "delete" | "correct" | "archive" | "restore" | "pause" | "resume" => {}
            "ack" => set(c, &format!("celebrated:{id}"), 1)?,
            _ => return Err("Unknown goal action".into()),
        }
        if !matches!(action, "preview" | "ack") {
            if creating {
                created = Some(target.clone())
            }
            let change = journal.append(
                &target,
                if creating { "create" } else { action },
                previous.as_ref().map_or("", |r| &r.key),
                definition,
                None,
            )?;
            states.entry(target).or_default().apply(&change);
        }
    }
    let mut rows = Vec::new();
    let mut individual = BTreeMap::new();
    let mut ordered = states
        .iter()
        .filter(|(_, s)| !s.deleted)
        .filter_map(|(id, s)| s.current(today).map(|r| (id, s, r)))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(_, _, r)| r.definition.metric == MetricId::Combined);
    for (id, state, r) in ordered {
        let d = &r.definition;
        let evidence = input.evidence(d);
        let mut view = planning::project(r, state, &evidence, today);
        let combined = d.metric == MetricId::Combined;
        if combined {
            objective::combine(&mut view, &individual, today)
        }
        if let Some(g) = input
            .guess(d.metric)
            .filter(|_| view.eval.status == "Active")
        {
            view.notes.extend(g.notes(&Open::new(id, d, state, today)))
        }
        let mut celebrations = vec![];
        for (key, outcome) in &view.receipts {
            if !state.archived
                && action != "preview"
                && state.outcomes.get(key).cloned().unwrap_or_default() != *outcome
            {
                journal.append(id, "result", key, None, Some(outcome.clone()))?;
            }
            if outcome.crossed.is_some() && (key == &view.key || !view.steps.is_empty()) {
                let receipt = if key == &r.key {
                    id.clone()
                } else {
                    format!("{id}/{key}")
                };
                if meta(c, &format!("celebrated:{receipt}"))?.is_empty() {
                    celebrations.push(receipt)
                }
            }
        }
        let eval = &view.eval;
        if combined && eval.status == "Completed" {
            let receipt = format!("{id}/{}", view.key);
            if meta(c, &format!("celebrated:{receipt}"))?.is_empty() {
                celebrations.push(receipt)
            }
        }
        let active = &view.revision.definition;
        let title = title(d);
        let status = if state.archived {
            "Archived"
        } else {
            eval.status
        };
        let priority = match status {
            "Active" | "Awaiting data" if pin == *id => 0,
            "Active" | "Awaiting data" => 1,
            "Upcoming" => 2,
            "Missed" => 3,
            "Paused" => 4,
            "Completed" => 5,
            _ => 6,
        };
        let banner = !state.archived && !celebrations.is_empty();
        let mut labels = goal_chart::labels(active, eval);
        let plot = goal_chart::plot(&view.revision, eval, today, &view.steps, &state.paused);
        let mut description = describe(eval, active, today);
        if combined {
            description = view.notes[0].clone();
            labels["headline"] = json!(format!("{}% overall", eval.value.unwrap_or(0)));
            labels["detail"] = json!("Each member contributes up to 100% of its weight.");
        } else if !view.steps.is_empty()
            && eval.status == "Active"
            && !eval.exceeds_day(active.metric)
        {
            description = format!(
                "Next · {} by {} · {} {} today",
                active.target,
                format_ymd(active.deadline.unwrap()),
                eval.today_work.unwrap_or_default().ceil(),
                eval.unit
            );
        }
        let celebration = if !view.steps.is_empty() {
            let n = celebrations.len();
            format!(
                "{n} milestone{} reached · {title}",
                if n == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "{} · {description}",
                labels["target"].as_str().unwrap_or_default()
            )
        };
        let mut shown = serde_json::to_value(eval)?;
        shown["deadline_day"] = json!(active.deadline);
        shown["target"] = json!(active.target);
        let row = json!({"id":id,"steps":view.steps.iter().map(|(day,n,o)| json!([day,n,o.crossed])).collect::<Vec<_>>(),"card":page::card(id,&view,state,&evidence,today,&v["catalog"]),"definition":d,"revision":r.key,"baseline":r.baseline,
            "title":title,"status":status,"pinned":pin==*id,"paused":state.is_paused(),"banner":banner,"evaluation":shown,
            "labels":labels,"plot":plot,"versions":log.iter().filter(|x|x.id==*id).filter_map(|x|x.definition.as_ref()).collect::<Vec<_>>(),
            "description":description,"calendar":view.calendar,"periods":view.periods,"occurrence":view.key,
            "link":link(d),"notes":view.notes,"children":view.children,"options":options::fields(d),"receipts":celebrations,"celebration":celebration,"revisions":log.iter().filter(|x|x.id==*id && x.definition.is_some()).count(),
            "scheduled":state.revisions.iter().find(|rev|rev.effective>today).map(|rev|rev.effective)});
        if !combined {
            individual.insert(id.clone(),json!({"id":id,"card":row["card"],"aim":boards::aim(d,d.target),"title":row["title"],"status":row["status"],"labels":row["labels"],"evaluation":{"timing":eval.timing,"outcome":eval.outcome}}));
        }
        rows.push(((priority, active.deadline.unwrap_or(i32::MAX), id), row));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let selected = rows.iter().find(|r| r.0.0 <= 2).map(|r| r.0.2);
    let mut out = json!({"need":need.then_some("shelf"),"today":today,"created":created,"snapshot":scenario::snapshot(&input,today,lang),"as_of_ms":at,"metrics":MetricId::GOALS.iter().filter(|m|m.applies(lang)).map(|m|m.goal(lang)).collect::<Vec<_>>(),"preview":preview,"catalog":v["catalog"],
        "selected":selected,"rows":rows.iter().map(|r|&r.1).collect::<Vec<_>>()});
    out["hero"] = boards::hero(c, v, &out, lang, today)?;
    Ok(out)
}

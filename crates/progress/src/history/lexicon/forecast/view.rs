//! The Forecast and What if pages, and the notes a vocabulary goal shows.
use super::{super::ui::*, *};
use crate::{MetricId, history::targets::Open};

/// What counts, by name in the page and by level in the review log.
pub(super) const MEASURES: [(&str, u8, MetricId); 2] = [
    ("Mature words", 3, MetricId::MatureWords),
    ("Known words", 2, MetricId::Vocabulary),
];
/// The scenario's own fields. A saved scenario holds these and nothing else.
const FIELDS: [&str; 11] = [
    "measure",
    "ahead",
    "if_intro",
    "if_added",
    "if_minutes",
    "if_target",
    "if_by",
    "if_cover",
    "book",
    "held",
    "first",
];

pub(super) fn rate(n: f64) -> String {
    let s = format!("{n:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}
// Never round a required pace down to a rate that misses the deadline.
fn required_rate(n: f64) -> f64 {
    ((n * 10. - 1e-8).ceil() / 10.).max(0.)
}
fn many(n: f64, unit: &str) -> String {
    let n = rate(n);
    format!("{n} {unit}{}", if n == "1" { "" } else { "s" })
}
/// A change with its sign.
pub(super) fn signed(n: f64) -> String {
    let n = n.round();
    let size = hanstat_stats::stats::format_int_commas(n.abs() as u64);
    format!("{}{size}", if n < 0. { "-" } else { "+" })
}
fn words(n: f64) -> String {
    plural(n.round().max(0.) as usize, "word")
}
fn percent(n: f64) -> String {
    format!("{:.0}%", n * 100.)
}
fn flag(v: &Value, key: &str, default: bool) -> bool {
    v[key].as_bool().unwrap_or(default)
}
/// A typed number. Blank is `None`.
fn typed(v: &Value, key: &str) -> Result<Option<f64>> {
    let raw = match &v[key] {
        Value::Number(n) => return Ok(n.as_f64()),
        Value::String(s) => s.trim().trim_end_matches('%').replace(',', ""),
        _ => return Ok(None),
    };
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && (0. ..=1e9).contains(n))
        .map(Some)
        .ok_or_else(|| "Enter a number, or leave the field empty to keep your usual value.".into())
}
fn typed_day(v: &Value, key: &str) -> Result<Option<i32>> {
    let raw = field(v, key, "").trim();
    if raw.is_empty() {
        return Ok(None);
    }
    hanstat_stats::stats::parse_ymd(raw)
        .map(Some)
        .ok_or_else(|| "Enter the date as YYYY-MM-DD.".into())
}

/// Everything known about one measure on the day of the scan.
pub(in super::super::super) struct Guess {
    pub(super) s: Snapshot,
    checks: Vec<Check>,
    /// Counted words on each recorded day up to the scan.
    pub(super) past: Map<i32, i64>,
}
impl Guess {
    fn new(study: &Study, all: &[Change], v: &Value, level: u8) -> Self {
        let day = study.refreshed;
        let end = all.partition_point(|x| x.day <= day);
        let roll = replay(&all[..end], &Value::Null);
        let count = |n: &[i64; 6]| if level == 3 { n[0] } else { n.iter().sum() };
        let done = roll
            .units
            .iter()
            .filter(|(_, parts)| best(parts).is_some_and(|i| level == 2 || i == 0))
            .map(|x| x.0.as_str())
            .collect();
        let mut s = Snapshot::new(study, v, level, &done);
        if level == 2 {
            s.other = roll
                .moves
                .iter()
                .filter(|m| m.day > day - 28 && m.kind != "Adjustments" && m.segment >= 2)
                .map(|m| m.sign)
                .sum::<i64>() as f64
                / 28.;
        }
        Self {
            checks: s.check(),
            past: roll.daily.iter().map(|(d, n)| (*d, count(n))).collect(),
            s,
        }
    }
    /// What happens if nothing changes.
    fn habits(&self, days: i32) -> Plan {
        Plan {
            intro: Some(self.s.pace.0),
            capped: true,
            held: false,
            added: self.s.added,
            days,
        }
    }
    /// The check nearest to three months.
    fn check(&self) -> Option<&Check> {
        self.checks
            .iter()
            .rfind(|c| c.days <= 90)
            .or(self.checks.first())
    }
    /// Good enough to replace the plain pace on a goal.
    pub fn usable(&self) -> bool {
        self.s.day > 0
            && self.s.curve.supported()
            && self.check().is_none_or(|c| c.model <= c.pace * 1.1)
    }
    /// How much to widen a gain `days` ahead, where earlier checks support it.
    fn range(&self, days: i32) -> Option<(f64, f64)> {
        self.checks.iter().find(|c| c.days >= days)?.range
    }
    /// The count on each coming day, joined to `value` counted `today`.
    pub fn path(&self, value: i64, today: i32) -> Vec<(i32, i64)> {
        let run = self.s.run(&self.habits(LONGEST));
        let at = (today - self.s.day).max(0) as usize;
        let Some(base) = run.stock.get(at) else {
            return vec![];
        };
        run.stock[at..]
            .iter()
            .enumerate()
            .map(|(i, n)| (today + i as i32, value + (n - base).round() as i64))
            .collect()
    }
    pub fn basis(&self) -> String {
        format!(
            "Forecast from review history · {} in learning · {} new a day",
            words(self.s.learning.len() as f64),
            words(
                self.s
                    .pace
                    .1
                    .round()
                    .max(if self.s.pace.1 > 0. { 1. } else { 0. })
            )
        )
    }
    /// What a goal takes, in words for its details.
    pub fn notes(&self, o: &Open) -> Vec<String> {
        let s = &self.s;
        let mut out = vec![];
        let Some((needs, binding)) = s.need(
            &o.steps,
            |day| o.definition.plan.weight(day, &o.paused),
            false,
        ) else {
            return out;
        };
        let Some(i) = binding else {
            if let Some(n) = needs.last() {
                out.push(format!(
                    "Words already in learning are enough for {} by {}",
                    n.target,
                    date(n.day)
                ))
            }
            return out;
        };
        let n = &needs[i];
        let which = if needs.len() > 1 {
            format!(" · set by {} on {}", n.target, date(n.day))
        } else {
            String::new()
        };
        if n.late {
            out.push(format!(
                "Too late for new cards: half of your words take {} days or more. Extend {} or lower the target{which}",
                s.curve.median().map_or("too many".into(), |d| d.to_string()),
                date(n.day)
            ));
            return out;
        }
        out.push(format!(
            "Needs {} a day for {} · you introduce {}, {}{which}",
            many(required_rate(n.cards), "new card"),
            many(required_rate(n.words), "new word"),
            many(s.pace.0, "card"),
            many(s.pace.1, "word")
        ));
        out.push(if n.added > 0. {
            format!(
                "Needs {} more cards a day than the {} waiting · you add {}",
                rate(required_rate(n.added)),
                s.queue.len(),
                rate(s.added)
            )
        } else {
            format!("The {} waiting are enough", plural(s.queue.len(), "card"))
        });
        out.push(match s.capacity() {
            Some(0) => "New cards are off: the deck limits are 0".into(),
            Some(c) if f64::from(c) < n.cards => {
                format!("Deck limits allow {c} new a day, fewer than this needs")
            }
            _ if n.blocked => {
                "The current decks cannot deliver the required cards by the deadline.".into()
            }
            Some(c) => format!("Deck limits allow {c} new a day"),
            None => "Deck limits are not known here".into(),
        });
        out
    }
}
/// Both measures for the goals page. `None` without review history.
pub(in super::super) fn guesses(study: &Study, all: &[Change]) -> Option<[(MetricId, Guess); 2]> {
    (study.refreshed > 0).then(|| {
        MEASURES.map(|(_, level, metric)| (metric, Guess::new(study, all, &Value::Null, level)))
    })
}

pub(super) struct Page<'a> {
    x: &'a Ctx<'a>,
    pub study: Study,
    pub g: Guess,
    pub name: &'static str,
    pub metric: MetricId,
    pub ahead: i32,
}
/// Measure, sources and the reasons there is no estimate. `None` when the page
/// already says everything it can.
fn start<'a>(
    x: &'a Ctx<'a>,
    title: &str,
    board: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<Option<Page<'a>>> {
    let study = Study::load(x.c, x.lang, x.today, x.v)?;
    if study.refreshed == 0 {
        *board = boards::none(
            x,
            title,
            "No review history yet",
            "A forecast reads your Anki reviews".into(),
            super::super::board::to("Import reviews", "Import"),
        );
        rows.push(line(
            "Forecasts read your Anki review history. Import it once, and scan again to refresh.",
        ));
        rows.push(buttons(vec![button(
            "Import reviews",
            json!({"tab":"Import","page":0}),
            false,
        )]));
        rows.push(line("Goals use your recent pace until then."));
        return Ok(None);
    }
    rows.push(choices(x.v, "measure", &MEASURES.map(|m| m.0)));
    let (name, level, metric) = MEASURES
        .into_iter()
        .find(|m| m.0 == x.text("measure", MEASURES[0].0))
        .unwrap_or(MEASURES[0]);
    let (all, _) = observations(x.c, x.lang, x.today, &study)?;
    let g = Guess::new(&study, &all, x.v, level);
    let s = &g.s;
    if study.decks.len() > 1 {
        let deck = x.text("deck", "");
        let open = x.v["details"] == true;
        rows.push(json!({"label":if deck.is_empty(){"All decks"}else{deck},"buttons":[button(if open{"Hide decks"}else{"Decks"},json!({"details":!open}),open)]}));
        if open {
            let mut b = vec![button(
                "All decks",
                json!({"deck":"","page":0}),
                deck.is_empty(),
            )];
            b.extend(
                study
                    .decks
                    .iter()
                    .map(|d| button(d, json!({"deck":d,"page":0}), d == deck)),
            );
            rows.push(buttons(b))
        }
    }
    if x.today - s.day > 1 {
        rows.push(json!({"label":format!("Counted from the scan of {}. Scan again for a current forecast.",date(s.day)),"buttons":[button("Import",json!({"tab":"Import","page":0}),false)]}))
    }
    if !s.curve.supported() {
        *board = boards::none(
            x,
            title,
            "Not enough history yet",
            format!(
                "{} of {HITS} needed words got there in the last year",
                s.curve.hits
            ),
            super::super::board::to("Review data", "Import"),
        );
        rows.push(head("Not enough history yet"));
        rows.push(line(format!(
            "{} of {HITS} needed words first got there in the last year, from {} started. Goals use your recent pace until then.",
            s.curve.hits,
            plural(s.curve.sample, "word")
        )));
        if s.gaps > 0 {
            rows.push(line(format!(
                "{} left out: the log has no first review for them",
                plural(s.gaps, "word")
            )))
        }
        return Ok(None);
    }
    let ahead = x.num("ahead", 90).clamp(30, LONGEST);
    rows.push(buttons(
        [(90, "3 months"), (180, "6 months"), (365, "1 year")]
            .map(|(d, l)| button(l, json!({"ahead":d,"page":0}), d == ahead))
            .into(),
    ));
    Ok(Some(Page {
        x,
        ahead,
        name,
        metric,
        g,
        study,
    }))
}
/// Past values, then one line per run, on shared dates.
fn chart(p: &Page, runs: &[(&'static str, &Run)], band: Option<(f64, f64)>, rows: &mut Vec<Value>) {
    let s = &p.g.s;
    let back = p
        .ahead
        .min(s.day - p.g.past.keys().next().copied().unwrap_or(s.day));
    let at = days(s.day - back, s.day + p.ahead);
    let recorded = |d: i32| p.g.past.range(..=d).next_back().map(|x| *x.1 as f64);
    let ahead = |r: &Run, d: i32| (d >= s.day).then(|| r.stock[(d - s.day) as usize]);
    let mut lines = vec![Line {
        name: "Recorded",
        values: at
            .iter()
            .map(|&d| recorded(d).filter(|_| d <= s.day))
            .collect(),
    }];
    for (name, r) in runs {
        lines.push(Line {
            name,
            values: at.iter().map(|&d| ahead(r, d)).collect(),
        })
    }
    if let (Some((lo, hi)), Some((_, r))) = (band, runs.first()) {
        for (name, by) in [("Low", lo), ("High", hi)] {
            lines.push(Line {
                name,
                values: at
                    .iter()
                    .map(|&d| ahead(r, d).map(|n| r.stock[0] + (n - r.stock[0]) * by))
                    .collect(),
            })
        }
    }
    // The change is what matters, so the axis starts near the lowest value.
    let all = lines
        .iter()
        .flat_map(|l| l.values.iter().flatten().copied());
    let (lo, hi) = all.fold((f64::MAX, 0f64), |(a, b), n| (a.min(n), b.max(n)));
    let floor = (lo - (hi - lo) * 0.1).max(0.);
    Plot {
        at: at.iter().map(|&d| date(d)).collect(),
        picks: vec![],
        unit: "words",
        lines,
        bars: false,
        range: Some((floor.floor(), hi)),
        first: 0,
    }
    .show(p.x.v, rows)
}
pub(super) fn weekly(v: &[f64], day: usize) -> f64 {
    let from = day.saturating_sub(6).max(1).min(day);
    v[from..=day].iter().sum::<f64>() / (day - from + 1) as f64
}
/// One line per run of a daily figure, averaged over the week before.
fn load(
    p: &Page,
    unit: &str,
    runs: &[(&'static str, &[f64])],
    average: bool,
    rows: &mut Vec<Value>,
) {
    let day = p.g.s.day;
    let at = days(day + 1, day + p.ahead);
    Plot {
        at: at.iter().map(|&d| date(d)).collect(),
        picks: vec![],
        unit,
        lines: runs
            .iter()
            .map(|(name, v)| Line {
                name,
                values: at
                    .iter()
                    .map(|&d| {
                        let i = (d - day) as usize;
                        Some(if average { weekly(v, i) } else { v[i] })
                    })
                    .collect(),
            })
            .collect(),
        bars: false,
        range: None,
        first: 1,
    }
    .show(p.x.v, rows)
}
pub(super) fn peak(v: &[f64], ahead: i32) -> (usize, f64) {
    // A week needs seven days.
    (7..=ahead as usize)
        .map(|d| (d, weekly(v, d)))
        .fold((7, 0.), |a, b| if b.1 > a.1 { b } else { a })
}
fn supply(p: &Page, run: &Run, rows: &mut Vec<Value>) {
    let s = &p.g.s;
    let ends = match run.empty.filter(|d| *d <= s.day + p.ahead) {
        Some(d) if s.queue.is_empty() => {
            let _ = d;
            "nothing is waiting".to_owned()
        }
        Some(d) => format!(
            "used up {} ({})",
            date(d),
            plural((d - s.day) as usize, "day")
        ),
        None => format!("lasts past {}", date(s.day + p.ahead)),
    };
    rows.push(line(format!(
        "New cards waiting · {} with {} · {ends}",
        plural(s.queue.len(), "card"),
        plural(Snapshot::distinct(&s.queue), "new word")
    )));
    rows.push(line(format!(
        "You introduce {} cards a day, {} of them new words, and add {} · 4 weeks to {}",
        rate(s.pace.0),
        rate(s.pace.1),
        rate(s.added),
        date(s.day - 1)
    )));
    rows.push(line(match s.capacity() {
        Some(0) => "Deck limits · 0 new cards a day, so nothing new is introduced".into(),
        Some(n) => format!("Deck limits · {n} new cards a day together"),
        None if s.limits.is_empty() => {
            "Deck limits · not known. The scan did not supply them.".to_owned()
        }
        None => {
            let known = s.limits.iter().filter(|l| l.new.is_some()).count();
            format!(
                "Deck limits · known for {known} of {} decks, the rest are left open",
                s.limits.len()
            )
        }
    }));
    if !s.held.is_empty() {
        rows.push(line(format!(
            "Suspended · {} never studied, {}",
            plural(s.held.len(), "card"),
            plural(Snapshot::distinct(&s.held), "new word")
        )))
    }
}
/// Saved words with no card yet.
fn unsent(x: &Ctx, study: &Study) -> usize {
    let has = study
        .sources
        .values()
        .flat_map(|a| {
            a.batch
                .cards
                .iter()
                .flat_map(|c| c.words.iter().flat_map(|(k, w)| [k.as_str(), w]))
        })
        .collect::<Set<_>>();
    x.v["saved"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|w| hanstat_reading_core::knowledge::fold(w, x.lang == "zh"))
        .collect::<Set<_>>()
        .iter()
        .filter(|w| !has.contains(w.as_str()))
        .count()
}
fn workload(p: &Page, runs: &[(&'static str, &Run)], budget: Option<f64>, rows: &mut Vec<Value>) {
    let s = &p.g.s;
    let lines = runs
        .iter()
        .filter_map(|(n, r)| Some((*n, r.minutes.as_deref()?)))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        rows.push(line(format!(
            "Review time · not estimated. It needs 50 timed reviews in the last 90 days, there are {}.",
            s.timed
        )));
        return;
    }
    rows.push(head("Review time"));
    for (name, v) in &lines {
        let (day, top) = peak(v, p.ahead);
        rows.push(line(format!(
            "{}{} min a day next week · busiest week ends {} at {} min",
            if lines.len() > 1 {
                format!("{name} · ")
            } else {
                String::new()
            },
            weekly(v, 7).round(),
            date(s.day + day as i32),
            top.round()
        )))
    }
    rows.push(line(format!(
        "Last 4 weeks · {} reviews and {} min a day · {} s per review",
        s.reviews.0.round(),
        s.reviews.1.round(),
        rate(s.seconds.unwrap_or(0.))
    )));
    if let Some(minutes) = budget
        && let Some((n, over)) = s.afford(minutes, p.ahead)
    {
        rows.push(line(if over {
            format!("{minutes:.0} min a day is less than the reviews already scheduled need. New cards add to that.")
        } else {
            format!("{minutes:.0} min a day has room for {} new cards a day", rate(n))
        }))
    }
    load(p, "min", &lines, true, rows);
    rows.push(line("Scheduled reviews come from their due days, later ones from how often your cards came back at each age. Sibling burying, review limits and one-day limits are not simulated."));
    if s.undated > 0 {
        rows.push(line(format!(
            "{} without a due day left out",
            plural(s.undated, "studied card")
        )))
    }
}
fn evidence(p: &Page, rows: &mut Vec<Value>) {
    let s = &p.g.s;
    rows.push(head("How this is worked out"));
    rows.push(line(format!(
        "{} first reviewed between {} and {} · {} got there, half within {} · used up to day {} · {MODEL}",
        plural(s.curve.sample, "word"),
        date(s.day - curve::WINDOW + 1),
        date(s.day),
        s.curve.hits,
        s.curve
            .median()
            .map_or("no fixed time yet".into(), |d| plural(d, "day")),
        s.curve.tail.unwrap_or(0)
    )));
    rows.push(line(match s.loss {
        Some(l) => format!(
            "{} lapses in the last year. Net of recoveries that is {} of these words a month, and it is taken off.",
            s.lapses,
            format_args!("{:.1}%", l * 3000.)
        ),
        None => format!(
            "Counts first arrivals only: {} in the last year, {HITS} are needed to estimate what is lost again.",
            plural(s.lapses, "lapse")
        ),
    }));
    for c in &p.g.checks {
        let range = match c.range {
            Some(_) => format!("{} of {} fell inside the range shown", c.inside, c.checks),
            None if c.checks < 10 => "too few checks for a range".into(),
            None => "its range missed too often to show".into(),
        };
        rows.push(line(format!(
            "Checked {} days ahead from {} · off by {} · your plain pace {} · {range}",
            c.days,
            plural(c.checks, "earlier day"),
            percent(c.model),
            percent(c.pace)
        )))
    }
    if p.g.checks.is_empty() {
        rows.push(line(
            "One scenario without a range: there are no earlier days to check it against yet.",
        ))
    }
    if s.gaps + s.lapsed > 0 {
        rows.push(line(format!(
            "Left out of the estimate · {} without a recorded first review, {} that lapsed",
            plural(s.gaps, "word"),
            s.lapsed
        )))
    }
}
fn gain(p: &Page, run: &Run) -> f64 {
    run.stock[p.ahead as usize] - run.stock[0]
}

pub(in super::super) fn forecast(x: &Ctx, rows: &mut Vec<Value>) -> Result<Value> {
    let mut board = Value::Null;
    let Some(p) = start(x, "Vocabulary forecast", &mut board, rows)? else {
        return Ok(board);
    };
    let s = &p.g.s;
    let on = |key, default| flag(x.v, key, default);
    let (habit, cap, held, refill) = (
        on("habit", true),
        on("cap", true),
        on("held", false),
        on("refill", true),
    );
    rows.push(json!({"buttons":[
        button("Current habits",json!({"habit":!habit}),habit),
        button("Deck limits",json!({"cap":!cap}),cap),
        button("Suspended cards",json!({"held":!held}),held),
        button("Keep adding cards",json!({"refill":!refill}),refill),
    ]}));
    let plan = Plan {
        intro: habit.then_some(s.pace.0),
        capped: cap,
        held,
        added: if refill { s.added } else { 0. },
        days: p.ahead,
    };
    let run = s.run(&plan);
    let end = date(s.day + p.ahead);
    let up = gain(&p, &run);
    // Review data only supports a range for what usually happens.
    let usual = habit && cap && !held && refill;
    let range = p.g.range(p.ahead).filter(|_| usual);
    rows.push(head(format!(
        "{} {} by {end}{}\n{} → {}",
        signed(up),
        p.name.to_lowercase(),
        range
            .map(|(a, b)| format!(" · likely {} to {}", signed(up * a), signed(up * b)))
            .unwrap_or_default(),
        hanstat_stats::stats::format_int_commas(s.stock.max(0) as u64),
        hanstat_stats::stats::format_int_commas(run.stock[p.ahead as usize].round().max(0.) as u64)
    )));
    let idle = s.run(&Plan {
        intro: Some(0.),
        added: 0.,
        ..plan.clone()
    });
    chart(
        &p,
        &[("Forecast", &run), ("Nothing new", &idle)],
        range,
        rows,
    );
    if run.limited {
        rows.push(line("The deck limits hold back some new cards here."))
    }
    let n = p.ahead as usize;
    let sum = |v: &[f64]| v[..=n].iter().sum::<f64>();
    let (old, new) = (sum(&run.old), sum(&run.new));
    rows.push(line(format!(
        "Already in learning · {} · {}",
        plural(s.learning.len(), "word"),
        signed(old)
    )));
    rows.push(line(format!(
        "Introduced by then · {} on {} · {}",
        plural(sum(&run.words).round() as usize, "new word"),
        plural(sum(&run.cards).round() as usize, "card"),
        signed(new)
    )));
    if s.other != 0. {
        rows.push(line(format!(
            "Outside Anki, at the pace of the last 4 weeks · {}",
            signed(s.other * f64::from(p.ahead))
        )))
    }
    let lost = up - old - new - s.other * f64::from(p.ahead);
    if lost.abs() >= 0.5 {
        rows.push(line(format!("Lost again, net · {}", signed(lost))))
    }
    if let Some(day) = flat(&run, p.ahead) {
        rows.push(line(format!(
            "Levels off around {}: what is waiting has been learned by then.",
            date(s.day + day)
        )))
    }
    rows.push(head("New cards"));
    supply(&p, &run, rows);
    let saved = unsent(x, &p.study);
    if saved > 0 {
        rows.push(line(format!(
            "Saved words · {} without a card, not counted",
            saved
        )))
    }
    let released = (!held && !s.held.is_empty())
        .then(|| {
            s.run(&Plan {
                held: true,
                ..plan.clone()
            })
        })
        // The same line twice says nothing.
        .filter(|r| (r.stock[p.ahead as usize] - run.stock[p.ahead as usize]).abs() >= 1.);
    let far = s.run(&Plan {
        days: LONGEST,
        ..plan.clone()
    });
    let open = targets::open(x.c, x.l, x.today, p.metric)?;
    let next = open
        .iter()
        .filter(|g| g.definition.target > s.stock)
        .min_by_key(|g| g.definition.target)
        .or(open.first());
    board = boards::forecast(
        x,
        &p,
        boards::Ahead {
            run: &run,
            released: released.as_ref(),
            far: &far,
            goal: next,
            range,
            saved,
            usual,
            offer: goal::offer(
                "Set as goal",
                json!({"metric":p.metric,"scope":"language","books":[],"label":"","rule":"","by":date((s.day+p.ahead).max(x.today+1))}),
                (run.stock[p.ahead as usize].round() as i64).max(1),
                "Forecast",
            ),
        },
    );
    goals(&p, rows)?;
    workload(&p, &[("Review time", &run)], None, rows);
    evidence(&p, rows);
    rows.push(buttons(vec![button(
        "Try other values",
        json!({"tab":"What if","page":0}),
        false,
    )]));
    Ok(board)
}
/// The day after which less than one word is still to come.
pub(super) fn flat(run: &Run, ahead: i32) -> Option<i32> {
    let end = ahead as usize;
    let mut left = 0.;
    let mut day = end;
    while day > 0 {
        left += run.old[day] + run.new[day];
        if left >= 1. {
            break;
        }
        day -= 1;
    }
    (day + 14 < end).then_some(day as i32)
}
fn goals(p: &Page, rows: &mut Vec<Value>) -> Result<()> {
    let open = targets::open(p.x.c, p.x.l, p.x.today, p.metric)?;
    if open.is_empty() {
        rows.push(buttons(vec![goal::offer(
            "Set as goal",
            json!({"metric":p.metric,"scope":"language","books":[],"label":"","rule":"","by":date((p.g.s.day+p.ahead).max(p.x.today+1))}),
            ((p.g.s.run(&p.g.habits(p.ahead)).stock[p.ahead as usize]).round() as i64).max(1),
            p.x.text("tab", "Forecast"),
        )]));
        return Ok(());
    }
    rows.push(head("Goals"));
    let today = p.g.past.range(..=p.g.s.day).next_back().map_or(0, |x| *x.1);
    let path = p.g.path(today, p.g.s.day);
    for o in &open {
        let target = o.definition.target;
        let when = if today >= target {
            "reached".into()
        } else {
            path.iter().find(|x| x.1 >= target).map_or(
                "not reached within 5 years at your current habits".into(),
                |x| format!("expected {}", date(x.0)),
            )
        };
        rows.push(line(format!(
            "{} · {today} of {target}{} · {when}",
            o.title,
            o.definition
                .deadline
                .map(|d| format!(" by {}", date(d)))
                .unwrap_or_default()
        )));
        rows.extend(p.g.notes(o).into_iter().map(line));
    }
    Ok(())
}

pub(super) struct Scenario {
    pub intro: Option<f64>,
    added: Option<f64>,
    pub minutes: Option<f64>,
    target: Option<f64>,
    by: Option<i32>,
    cover: Option<f64>,
    pub held: bool,
    first: bool,
}
impl Scenario {
    fn read(v: &Value) -> Result<Self> {
        Ok(Self {
            intro: typed(v, "if_intro")?,
            added: typed(v, "if_added")?,
            minutes: typed(v, "if_minutes")?,
            target: typed(v, "if_target")?,
            by: typed_day(v, "if_by")?,
            cover: typed(v, "if_cover")?.filter(|n| *n <= 100.),
            held: flag(v, "held", false),
            first: flag(v, "first", false),
        })
    }
}
/// The first day a run holds `target`.
pub(super) fn reach(run: &Run, target: f64) -> Option<usize> {
    run.stock.iter().position(|n| n.round() >= target)
}
/// The book's known share on each day of a run. Cards added from now on are
/// taken from its most frequent words that have none.
fn cover(s: &Snapshot, run: &Run, b: &shelf::Book, terms: &shelf::Terms, days: usize) -> Vec<f64> {
    let learning = s
        .learning
        .iter()
        .map(|(w, d)| (w.as_str(), *d))
        .collect::<Map<_, _>>();
    let mut known = vec![b.counted.known as f64; days + 1];
    let mut total = vec![b.counted.total as f64; days + 1];
    let mut rest = vec![];
    let mut add = |t: &shelf::Term, chance: &dyn Fn(i32) -> f64| {
        for h in 1..=days {
            let n = t.count as f64 * chance(h as i32);
            known[h] += n;
            if t.name {
                total[h] += n
            }
        }
    };
    for (w, t) in terms.iter().filter(|(_, t)| !t.known) {
        if let Some(&intro) = learning.get(&**w) {
            let age = s.day - intro;
            add(t, &|h| s.curve.within(age, h).unwrap_or(0.))
        } else if let Some(&day) = run.starts.get(&**w) {
            let from = day - s.day;
            add(t, &|h| 1. - s.curve.waiting(h - from))
        } else if !t.name {
            rest.push(t)
        }
    }
    rest.sort_by_key(|t| std::cmp::Reverse(t.count));
    let mut made = 0.;
    let mut rest = rest.into_iter();
    for (day, mined) in run.mined.iter().enumerate().take(days + 1).skip(1) {
        made += mined;
        while made >= 1. {
            made -= 1.;
            let Some(t) = rest.next() else { break };
            add(t, &|h| 1. - s.curve.waiting(h - day as i32))
        }
    }
    known
        .iter()
        .zip(&total)
        .map(|(k, t)| 100. * k / t.max(1.))
        .collect()
}
pub(in super::super) fn what_if(
    x: &Ctx,
    shelf: Option<&shelf::Shelf>,
    need: &mut bool,
    rows: &mut Vec<Value>,
) -> Result<Value> {
    let mut board = Value::Null;
    if x.text("choose", "") == "book" && x.text("book", "").is_empty() {
        let Some(s) = shelf else {
            *need = true;
            rows.push(line("Reading Library analysis…"));
            return Ok(board);
        };
        rows.push(buttons(vec![button(
            "Back",
            json!({"choose":"","page":0}),
            false,
        )]));
        shelf::view::pick_book(x, s, "Choose the book to follow.", rows, |b| {
            b.profiled && b.counted.total > 0
        });
        board = shelf::boards::choose(
            "Try a study plan",
            "Its coverage is worked out with the plan",
            s.books.iter().any(|b| b.counted.total > 0),
        );
        board["back"] = button("Back", json!({"choose":"","page":0}), false);
        return Ok(board);
    }
    let Some(mut p) = start(x, "Try a study plan", &mut board, rows)? else {
        return Ok(board);
    };
    let mut wrong = None;
    let wish = match Scenario::read(x.v) {
        Ok(w) => w,
        Err(e) => {
            wrong = Some(e.to_string());
            rows.push(line(e));
            Scenario::read(&json!({"held":x.v["held"],"first":x.v["first"]}))?
        }
    };
    if let Some(day) = wish.by {
        if day <= p.g.s.day {
            rows.push(line("The deadline has passed. Choose a later date."))
        }
        p.ahead = p.ahead.max(day - p.g.s.day).clamp(30, LONGEST);
    }
    let s = &p.g.s;
    let usual = |n: f64| format!("empty = your usual {}", rate(n));
    let shown = |key: &str| x.text(key, "").to_owned();
    rows.push(input(
        "if_intro",
        &format!("New cards a day, {}", usual(s.pace.0)),
        shown("if_intro"),
        "number",
    ));
    rows.push(input(
        "if_added",
        &format!("Cards added a day, {}", usual(s.added)),
        shown("if_added"),
        "number",
    ));
    rows.push(input(
        "if_minutes",
        "Review minutes a day, empty = no limit",
        shown("if_minutes"),
        "number",
    ));
    rows.push(input(
        "if_target",
        &format!("Target, {}", p.name.to_lowercase()),
        shown("if_target"),
        "number",
    ));
    rows.push(input("if_by", "Deadline, optional", shown("if_by"), "date"));
    let mut toggles = vec![button(
        "Release suspended cards",
        json!({"held":!wish.held}),
        wish.held,
    )];
    let followed = x.text("book", "");
    if followed.is_empty() {
        toggles.push(button(
            "Follow a book",
            json!({"choose":"book","page":0}),
            false,
        ))
    } else {
        toggles.push(button(
            "Its cards first",
            json!({"first":!wish.first}),
            wish.first,
        ));
        toggles.push(button(
            "Without the book",
            json!({"book":"","choose":"","first":false,"if_cover":""}),
            false,
        ))
    }
    let mut reset = json!({});
    for k in FIELDS
        .iter()
        .filter(|k| !matches!(**k, "measure" | "ahead"))
    {
        reset[*k] = Value::Null
    }
    toggles.push(button("Reset", reset.clone(), false));
    rows.push(buttons(toggles));

    let long = LONGEST;
    let base = p.g.habits(long);
    let mut plan = base.clone();
    plan.held = wish.held;
    plan.added = wish.added.unwrap_or(s.added);
    let mut intro = wish.intro.unwrap_or(s.pace.0);
    let mut why = vec![];
    if let Some(minutes) = wish.minutes {
        match s.afford(minutes, p.ahead) {
            Some((n, over)) if n < intro => {
                why.push(if over {
                    format!("{minutes:.0} min a day does not cover the reviews already scheduled, so nothing new fits.")
                } else {
                    format!("{minutes:.0} min a day holds new cards to {} a day.", rate(n))
                });
                intro = n
            }
            Some(_) => {}
            None => why.push("The time limit is ignored: there are too few timed reviews.".into()),
        }
    }
    plan.intro = Some(intro);
    let now = s.run(&base);
    // A reordered queue is a copy. Nothing is written to Anki.
    let book = match (shelf, followed.is_empty()) {
        (_, true) => None,
        (None, _) => {
            *need = true;
            rows.push(line("Reading Library analysis…"));
            return Ok(board);
        }
        (Some(l), _) => match l.find(followed).filter(|i| l.books[*i].counted.total > 0) {
            Some(i) => Some((&l.books[i], l.terms(i)?)),
            None => None,
        },
    };
    let reordered = book
        .as_ref()
        .filter(|_| wish.first)
        .map(|(_, terms)| s.first(terms));
    let scenario = reordered.as_ref().unwrap_or(s);
    let then = scenario.run(&plan);
    let changed = wish.intro.is_some()
        || wish.added.is_some()
        || wish.minutes.is_some()
        || wish.held
        || wish.first;
    {
        let open = targets::open(x.c, x.l, x.today, p.metric)?;
        let goal = open.iter().find(|g| g.definition.target > s.stock);
        board = boards::trial(
            x,
            &p,
            boards::Trial {
                wish: &wish,
                intro,
                added: plan.added,
                now: &now,
                then: &then,
                changed,
                goal,
                target: wish
                    .target
                    .map(|n| n as i64)
                    .or(goal.map(|g| g.definition.target)),
                saved: records::all(x.c, x.lang, "scenario")?.len(),
                follows: book.is_some(),
                wrong,
                reset: button("Reset to current habits", reset, false),
            },
        );
    }
    let end = date(s.day + p.ahead);
    let (a, b) = (gain(&p, &now), gain(&p, &then));
    rows.push(head(if changed {
        format!(
            "{} {} by {end}\n{} at your current habits",
            signed(b),
            p.name.to_lowercase(),
            signed(a)
        )
    } else {
        format!(
            "{} {} by {end}\nChange a value to compare",
            signed(a),
            p.name.to_lowercase()
        )
    }));
    if let Some(target) = wish.target {
        let say = |r: &Run| match reach(r, target) {
            Some(0) => "already reached".to_owned(),
            Some(d) => date(s.day + d as i32),
            None => "not within 5 years".into(),
        };
        rows.push(line(if changed {
            format!("{target:.0} · {} instead of {}", say(&then), say(&now))
        } else {
            format!("{target:.0} · {}", say(&now))
        }));
        if let Some(day) = wish.by.filter(|d| *d > s.day)
            && let Some((needs, _)) = scenario.need(&[(day, target as i64)], |_| 1., wish.held)
            && let Some(n) = needs.first()
        {
            rows.push(line(if n.late {
                format!("By {} nothing introduced from now on can get there. Extend the deadline or lower the target.", date(day))
            } else if n.blocked {
                format!("The current deck limits prevent reaching the target by {}.", date(day))
            } else if n.cards == 0. {
                format!("By {} · the words already in learning are enough", date(day))
            } else {
                format!("By {} · introduce {} cards a day and add {} a day to the queue", date(day), rate(required_rate(n.cards)), rate(required_rate(n.added)))
            }))
        }
    }
    let runs: &[(&str, &Run)] = if changed {
        &[("What if", &then), ("Current habits", &now)]
    } else {
        &[("Current habits", &now)]
    };
    chart(&p, runs, None, rows);
    // What holds the scenario back.
    if then.limited {
        why.push(match s.capacity() {
            Some(n) => format!("The deck limits hold new cards to {n} a day."),
            None => "The known deck limits hold back some new cards.".into(),
        })
    }
    if let Some(d) = then
        .empty
        .filter(|d| *d < s.day + p.ahead && plan.added < intro)
    {
        why.push(format!(
            "The waiting cards are used up {}. After that only what you add is introduced.",
            date(d)
        ))
    }
    if let Some(d) = flat(&then, p.ahead) {
        why.push(format!("It levels off around {}.", date(s.day + d)))
    }
    if why.is_empty() && changed {
        why.push(format!(
            "Nothing else holds it back. New words take {} to count.",
            s.curve
                .median()
                .map_or("a while".into(), |d| format!("about {}", plural(d, "day")))
        ))
    }
    rows.extend(why.into_iter().map(line));
    if let Some((b, terms)) = &book {
        rows.push(super::super::ui::book(
            &b.info.id,
            format!("{}\n{:.1}% known now", b.info.title, b.counted.pct()),
            vec![open(&b.info.id)],
        ));
        rows.push(input(
            "if_cover",
            "Coverage target, %",
            shown("if_cover"),
            "number",
        ));
        if p.metric != MetricId::Vocabulary {
            rows.push(line("Coverage counts a word from its first day interval. Choose “Known words” for the usual meaning of coverage."))
        }
        let n = LONGEST as usize;
        let paths = runs
            .iter()
            .map(|(name, r)| (*name, cover(s, r, b, terms, n)))
            .collect::<Vec<_>>();
        for (name, v) in &paths {
            let mut text = format!("{name} · {:.1}% by {end}", v[p.ahead as usize]);
            if let Some(want) = wish.cover {
                text += &match v.iter().position(|c| *c >= want) {
                    Some(d) => format!(" · {want:.0}% on {}", date(s.day + d as i32)),
                    None => format!(" · {want:.0}% not within 5 years"),
                }
            }
            rows.push(line(text))
        }
        let at = days(s.day, s.day + p.ahead);
        let lines = paths
            .iter()
            .map(|(name, v)| Line {
                name,
                values: at.iter().map(|&d| Some(v[(d - s.day) as usize])).collect(),
            })
            .collect::<Vec<_>>();
        let low = b.counted.pct();
        Plot {
            at: at.iter().map(|&d| date(d)).collect(),
            picks: vec![],
            unit: "%",
            lines,
            bars: false,
            range: Some(((low / 5.).floor() * 5., 100.)),
            first: 1,
        }
        .show(x.v, rows);
        rows.push(line(
            "Added cards are taken from its most frequent words without a card.",
        ))
    }
    rows.push(head("Cards left to introduce"));
    let left = runs
        .iter()
        .map(|(n, r)| (*n, r.left.as_slice()))
        .collect::<Vec<_>>();
    load(&p, "cards", &left, false, rows);
    workload(&p, runs, wish.minutes, rows);
    if p.metric == MetricId::MatureWords || p.metric == MetricId::Vocabulary {
        keep(&p, &wish, &then, rows)?
    }
    Ok(board)
}
/// Saved scenarios, and the separate step that changes a real goal.
fn keep(p: &Page, wish: &Scenario, then: &Run, rows: &mut Vec<Value>) -> Result<()> {
    let x = p.x;
    rows.push(head("Keep"));
    rows.push(input(
        "if_name",
        "Scenario name",
        x.text("if_name", ""),
        "text",
    ));
    let mut b = vec![send("Save scenario", json!({"do":"scenario"}))];
    let target = wish
        .target
        .map(|n| n as i64)
        .unwrap_or(then.stock[p.ahead as usize].round() as i64)
        .max(1);
    let by = wish.by.unwrap_or(p.g.s.day + p.ahead).max(x.today + 1);
    let open = targets::open(x.c, x.l, x.today, p.metric)?;
    let asked = open.iter().find(|o| o.id == x.text("change", ""));
    if let Some(o) = open.first() {
        b.push(button(
            "Change goal…",
            json!({"change":o.id}),
            asked.is_some(),
        ))
    } else {
        b.push(goal::offer(
            "Set as goal…",
            json!({"metric":p.metric,"scope":"language","books":[],"label":"","rule":"","by":date(by)}),
            target,
            "What if",
        ))
    }
    rows.push(buttons(b));
    rows.push(line(
        "A saved scenario only keeps these values. It changes no goal, card or deck.",
    ));
    if let Some(o) = asked {
        if o.definition.plan.steps.is_empty() {
            rows.push(json!({"label":format!(
                "Change “{}” from {}{} to {target} by {}?",
                o.title,
                o.definition.target,
                o.definition.deadline.map(|d|format!(" by {}",date(d))).unwrap_or_default(),
                date(by)),
                "buttons":[send("Change goal",json!({"do":"regoal","id":o.id,"target":target,"by":date(by)})),button("Cancel",json!({"change":""}),false)]}))
        } else {
            rows.push(json!({"label":"This goal has milestones. Change them in its editor.","buttons":[action("Open goals","goals"),button("Cancel",json!({"change":""}),false)]}))
        }
    }
    let saved = records::all(x.c, x.lang, "scenario")?;
    if !saved.is_empty() {
        rows.push(head("Saved scenarios"));
        for (id, r) in &saved {
            let v = &r.value;
            let mut patch = json!({"page":0,"choose":"","change":""});
            for k in FIELDS {
                patch[k] = v["fields"][k].clone()
            }
            rows.push(json!({"label":format!("{} · saved {}",v["name"].as_str().unwrap_or("Scenario"),date(r.day)),
                "buttons":[button("Show",patch,false),send("Remove",json!({"do":"forget_scenario","id":id}))]}))
        }
    }
    Ok(())
}
pub(in super::super) fn command(x: &Ctx, cmd: &Value) -> Result<Option<Value>> {
    let clock = &cmd["clock"];
    match field(cmd, "do", "") {
        "scenario" => {
            let mut name = x
                .text("if_name", "")
                .trim()
                .chars()
                .take(80)
                .collect::<String>();
            let wish = Scenario::read(x.v)?;
            if name.is_empty() {
                // Named by what it changes until it gets a name of its own.
                let mut parts = vec![];
                for (n, what) in [
                    (wish.intro, "new"),
                    (wish.added, "made"),
                    (wish.minutes, "min"),
                ] {
                    if let Some(n) = n {
                        parts.push(format!("{} {what}", rate(n)))
                    }
                }
                if wish.held {
                    parts.push("suspended included".into())
                }
                name = if parts.is_empty() {
                    "Current habits".into()
                } else {
                    parts.join(" · ")
                }
            }
            let fields = FIELDS
                .iter()
                .filter(|k| !x.v[**k].is_null())
                .map(|k| (*k, x.v[*k].clone()))
                .collect::<Map<_, _>>();
            records::put(
                x.c,
                x.lang,
                clock,
                x.today,
                "scenario",
                &digest(&name)[..16],
                json!({"name":name,"fields":fields}),
            )?;
            Ok(Some(json!({"if_name":""})))
        }
        "forget_scenario" => {
            records::put(
                x.c,
                x.lang,
                clock,
                x.today,
                "scenario",
                required(cmd, "id")?,
                Value::Null,
            )?;
            Ok(Some(json!({"page":0})))
        }
        "regoal" => {
            let id = required(cmd, "id")?;
            let open = MEASURES
                .iter()
                .map(|m| targets::open(x.c, x.l, x.today, m.2))
                .collect::<Result<Vec<_>>>()?;
            let o = open
                .into_iter()
                .flatten()
                .find(|o| o.id == id)
                .ok_or("Goal unavailable. Refresh the list.")?;
            let mut draft = o.draft();
            draft["target"] = cmd["target"].clone();
            draft["deadline"] = cmd["by"].clone();
            targets::command(
                x.c,
                &json!({"op":"goals","action":"edit","id":id,"effective":date(x.today.max(o.definition.start)),
                    "lang":x.lang,"today":x.today,"clock":clock,"draft":draft}),
                None,
            )?;
            Ok(Some(json!({"change":"","made":"yes"})))
        }
        _ => Ok(None),
    }
}

//! Study days are inclusive. No evaluation reads the machine clock.
use super::{MAX_DAYS, MetricId};
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::format_ymd;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Debug)]
pub struct Metric {
    pub id: MetricId,
    pub name: &'static str,
    pub unit: &'static str,
    pub scopes: &'static [&'static str],
    pub aggregation: &'static str,
    pub direction: &'static str,
    pub baseline: &'static str,
    pub schedules: &'static [&'static str],
    pub evidence: &'static str,
    pub minimum_days: usize,
    pub forecast: &'static str,
    pub drill: &'static str,
    pub stock: bool,
    /// Named rules the editors offer, as (rule, name). Others stay valid.
    pub rules: Vec<(String, String)>,
}
impl MetricId {
    pub const GOALS: [Self; 17] = [
        Self::Volume,
        Self::Vocabulary,
        Self::Reading,
        Self::Listening,
        Self::ActiveDays,
        Self::Finished,
        Self::Book,
        Self::Series,
        Self::MatureWords,
        Self::NetGrowth,
        Self::Coverage,
        Self::Accessible,
        Self::Fluency,
        Self::Independence,
        Self::Characters,
        Self::Curriculum,
        Self::Cards,
    ];
    /// Characters only count in languages written with them.
    pub fn applies(self, lang: Lang) -> bool {
        self != Self::Characters || lang.is_zh() || lang == Lang::Ja
    }
    pub fn goal(self, lang: Lang) -> Metric {
        use MetricId::*;
        let (name, unit, evidence, drill) = match self {
            Combined => ("Combined objective", "%", "All members required", "Goals"),
            Volume => (
                "Reading volume",
                lang.spec().count_unit.plural(),
                "Reading tracker",
                "Activity",
            ),
            Vocabulary => (
                "Known words",
                "words",
                "Listed, young or mature",
                "Vocabulary",
            ),
            MatureWords => (
                "Mature words",
                "words",
                "Best eligible Anki status",
                "Vocabulary",
            ),
            NetGrowth => (
                "Net vocabulary growth",
                "words",
                "First gains + recoveries − losses, excluding adjustments",
                "Vocabulary",
            ),
            Reading => ("Reading time", "minutes", "Silent reading", "Activity"),
            Listening => ("Listening time", "minutes", "Listening tracker", "Activity"),
            ActiveDays => ("Active days", "days", "Reading or listening", "Activity"),
            Finished => ("Books finished", "books", "Dated finishes", "Library"),
            Book => ("Finish a book", "book", "Dated finish", "Book"),
            Series => ("Finish a series", "books", "Dated finishes", "Library"),
            Coverage => (
                "Book coverage",
                "%",
                "Known share of the book's running words, names excluded",
                "Prepare",
            ),
            Accessible => (
                "Accessible books",
                "books",
                "Analysed Library books that meet the rule",
                "Unlocked",
            ),
            Characters => ("Characters", "characters", "The chosen rule", "Characters"),
            Curriculum => ("Word list", "%", "The chosen list and rule", "Levels"),
            Fluency => (
                "Reading speed",
                lang.spec().count_unit.speed_short(),
                "Average pace of eligible sessions over the chosen window. No value until it holds enough reading",
                "Pace",
            ),
            Independence => (
                "Lookups per 1,000",
                "lookups",
                "Eligible sessions with recorded lookups over the chosen window. Lower is better",
                "Lookups",
            ),
            Cards => (
                "Cards made",
                "cards",
                "Notes created from 夜读, each counted once",
                "Mining",
            ),
        };
        let stock = self.stock();
        Metric {
            id: self,
            name,
            unit,
            evidence,
            drill,
            scopes: match self {
                Vocabulary | MatureWords | NetGrowth | Combined | Accessible | Characters
                | Curriculum | Fluency | Independence | Cards => &["language"],
                Book | Coverage => &["book"],
                Series => &["series"],
                _ => &["language", "book", "series"],
            },
            aggregation: match self.definition(lang).1 {
                super::Aggregation::Sum => "sum",
                super::Aggregation::Snapshot => "stock",
                super::Aggregation::Distinct => "distinct",
            },
            direction: if self.decreasing() {
                "decreasing"
            } else {
                "increasing"
            },
            stock,
            rules: self.rules(lang),
            baseline: if stock {
                "first observation"
            } else {
                "start of period"
            },
            schedules: match self {
                _ if stock => &["milestone"],
                Book | Series => &["lifetime"],
                _ => &[
                    "period", "lifetime", "Day", "Week", "Month", "Quarter", "Year", "Fixed",
                    "Rolling",
                ],
            },
            minimum_days: 7,
            forecast: if self.ratio() {
                "none"
            } else if stock {
                "observed net changes"
            } else {
                "trailing daily average"
            },
        }
    }
    fn rules(self, lang: Lang) -> Vec<(String, String)> {
        // About ten hours of reading in either kind of unit.
        let units = if lang.is_latin() { 50_000 } else { 100_000 };
        let amount = (
            format!("silent/{units}u/28"),
            format!(
                "Silent, {} {} in 28 days",
                hanstat_stats::stats::format_int_commas(units),
                lang.spec().count_unit.plural()
            ),
        );
        let list: &[(&str, &str)] = match self {
            Self::Accessible => &[
                ("90/0/100", "90% known"),
                ("95/0/50", "95% known"),
                ("98/0/20", "98% known"),
                ("95/90/50", "95% known, 90% of the opening"),
            ],
            Self::Fluency | Self::Independence => &[
                ("silent/10h/28", "Silent, 10 hours in 28 days"),
                ("silent/3h/28", "Silent, 3 hours in 28 days"),
                ("silent/10h/90", "Silent, 10 hours in 90 days"),
                ("aloud/10h/28", "Read aloud, 10 hours in 28 days"),
            ],
            _ => &[],
        };
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .chain(self.ratio().then_some(amount))
            .chain(super::history::listings(self, lang))
            .collect()
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GoalDefinition {
    pub metric: MetricId,
    pub lang: Lang,
    pub target: i64,
    pub start: i32,
    pub deadline: Option<i32>,
    #[serde(default)]
    pub books: BTreeSet<String>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub lifetime: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub plan: super::schedule::Plan,
    /// What qualifies, for metrics that can be counted in several ways.
    #[serde(default)]
    pub rule: String,
}
impl GoalDefinition {
    pub fn validate(&self) -> Result<(), &'static str> {
        let spec = self.metric.goal(self.lang);
        self.plan.validate(self)?;
        if self.metric == MetricId::Book && self.target < 1 {
            return Err("Choose a book.");
        }
        if !(1..=1_000_000_000_000).contains(&self.target) {
            return Err("Choose a positive target up to one trillion.");
        }
        if self.metric.scale() == 100 && self.target > 100 {
            return Err("Choose a target up to 100%.");
        }
        let known = match self.metric {
            MetricId::Accessible => super::history::shelf::Rule::parse(&self.rule).is_some(),
            MetricId::Fluency | MetricId::Independence => super::history::window(&self.rule),
            MetricId::Characters | MetricId::Curriculum => {
                super::history::listed(self.metric, self.lang, &self.rule)
            }
            _ => self.rule.len() <= 128,
        };
        if !known {
            return Err("Choose which rule counts.");
        }
        if !(-25567..=2932896).contains(&self.start)
            || self
                .deadline
                .is_some_and(|d| d < self.start || d > 2932896 || d - self.start >= MAX_DAYS)
        {
            return Err("Choose a valid start and a deadline within 100 years of it.");
        }
        if !spec.scopes.contains(&self.scope.as_str())
            || self.books.len() > 500
            || self
                .books
                .iter()
                .any(|id| id.trim().is_empty() || id.len() > 128)
            || self.label.len() > 512
            || match self.scope.as_str() {
                "language" => !self.books.is_empty(),
                "book" => self.books.len() != 1,
                _ => self.books.is_empty(),
            }
        {
            return Err("Select a compatible language, book or nonempty series.");
        }
        if (self.lifetime && !spec.schedules.contains(&"lifetime"))
            || (matches!(self.metric, MetricId::Book | MetricId::Series)
                && (!self.lifetime || self.target != self.books.len() as i64))
        {
            return Err("A finish goal counts each selected book once.");
        }
        if self.metric == MetricId::Finished
            && !self.books.is_empty()
            && self.target > self.books.len() as i64
        {
            return Err("The target exceeds the number of books selected.");
        }
        if !self.lifetime
            && self.metric == MetricId::ActiveDays
            && self
                .deadline
                .is_some_and(|d| self.target > i64::from(d - self.start + 1))
        {
            return Err("The period has fewer days than the target.");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revision {
    pub key: String,
    pub effective: i32,
    pub definition: GoalDefinition,
    pub baseline: Option<i64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Outcome {
    pub crossed: Option<i32>,
    pub deadline_value: Option<i64>,
}
#[derive(Debug)]
pub struct Occurrence<'a> {
    pub id: &'a str,
    pub revision: &'a Revision,
    pub pauses: Vec<(i32, Option<i32>)>,
    pub recorded: Outcome,
}
#[derive(Default, Debug)]
pub struct Evidence {
    // Stock entries are observations. Activity entries are increments in native units or ms.
    pub daily: BTreeMap<i32, i64>,
    pub bulk: BTreeSet<i32>,
    pub observed_from: Option<i32>,
    pub speed: Option<f64>,
    pub unavailable: bool,
    /// Expected values from today on, when something better than the average
    /// predicts them. Empty otherwise.
    pub path: Vec<(i32, i64)>,
    /// What `path` rests on, for people.
    pub basis: String,
}
#[derive(Debug, Serialize)]
pub struct Evaluation {
    pub status: &'static str,
    pub timing: &'static str,
    pub value: Option<i64>,
    pub delta: Option<i64>,
    pub outcome: Outcome,
    pub variance: Option<i64>,
    pub celebration: Option<String>,
    pub remaining: Option<i64>,
    pub required: Option<f64>,
    pub weights: f64,
    pub today_work: Option<f64>,
    pub minutes: Option<i64>,
    pub planned: Option<f64>,
    pub rate: Option<f64>,
    pub samples: usize,
    pub eta: Option<i32>,
    pub recent: Option<i64>,
    pub points: Vec<(i32, i64)>,
    pub projected: Option<(i32, i64)>,
    /// The expected values up to the estimate.
    #[serde(skip)]
    pub path: Vec<(i32, i64)>,
    pub basis: String,
    pub unit: &'static str,
}
impl Occurrence<'_> {
    pub fn evaluate(&self, e: &Evidence, today: i32) -> Evaluation {
        let r = self.revision;
        let d = &r.definition;
        let stock = d.metric.stock();
        let scale = d.metric.scale();
        let reached = |n: i64| {
            if d.metric.decreasing() {
                n <= d.target
            } else {
                n >= d.target
            }
        };
        let spec = d.metric.goal(d.lang);
        let paused = |day| {
            self.pauses
                .iter()
                .any(|&(s, t)| s <= day && t.is_none_or(|t| day < t))
        };
        let active = !paused(today);
        let from = if d.lifetime { -25567 } else { d.start };
        let convert = |n: i64| n / scale;
        let mut total = 0i64;
        let mut points = Vec::new();
        let mut result = self.recorded.clone();
        let mut per_day = BTreeMap::new();
        for (&day, &n) in e.daily.range(..=today) {
            if !stock && !paused(day) {
                per_day.insert(day, n);
            }
            if day < from || paused(day) {
                continue;
            }
            total = if stock { n } else { total.saturating_add(n) };
            let value = convert(total);
            if day >= d.start {
                points.push((day, value));
                if !e.unavailable
                    && day >= r.effective
                    && reached(value)
                    && result.crossed.is_none_or(|prev| day < prev)
                {
                    result.crossed = Some(day)
                }
            }
        }
        let value_at = |day: i32| -> Option<i64> {
            if day < d.start || e.unavailable {
                return None;
            }
            if stock {
                if paused(day) {
                    return None;
                }
                return e
                    .daily
                    .get(&day)
                    .or_else(|| {
                        (day < today)
                            .then(|| e.daily.range(..=day).next_back().map(|(_, n)| n))
                            .flatten()
                    })
                    .map(|n| convert(*n));
            }
            Some(convert(
                per_day
                    .range(from..=day)
                    .fold(0i64, |sum, (_, n)| sum.saturating_add(*n)),
            ))
        };
        let value = if !active {
            points.last().map(|p| p.1).or(r.baseline)
        } else {
            value_at(today)
        };
        if active && today >= r.effective && value.is_some_and(reached) && result.crossed.is_none()
        {
            result.crossed = Some(today);
        }
        if let Some(end) = d.deadline.filter(|end| *end < today)
            && result.deadline_value.is_none()
        {
            result.deadline_value = value_at(end)
        }
        let closed = d.deadline.is_some_and(|day| day < today);
        let status = if result.crossed.is_some() {
            "Completed"
        } else if today < d.start {
            "Upcoming"
        } else if !active {
            "Paused"
        } else if value.is_none() || (closed && result.deadline_value.is_none()) {
            "Awaiting data"
        } else if closed {
            "Missed"
        } else {
            "Active"
        };
        let timing = match (result.crossed, d.deadline) {
            (Some(a), Some(b)) if a < b => "early",
            (Some(a), Some(b)) if a > b => "late",
            (Some(_), Some(_)) => "on time",
            (Some(_), _) => "reached",
            _ => "",
        };
        let remaining = value.map(|v| {
            if d.metric.decreasing() {
                (v - d.target).max(0)
            } else {
                (d.target - v).max(0)
            }
        });
        // Backdated reading goals already include earlier activity when created.
        // Count only pre-period activity as a lifetime baseline. A stock milestone
        // needs a real observation and cannot infer a zero starting vocabulary.
        let baseline = if stock {
            r.baseline.or_else(|| points.first().map(|p| p.1))
        } else if d.lifetime {
            Some(convert(
                per_day
                    .range(..d.start)
                    .fold(0i64, |sum, (_, n)| sum.saturating_add(*n)),
            ))
        } else {
            Some(0)
        };
        let base = baseline.unwrap_or(0);
        let weight = |day| d.plan.weight(day, &self.pauses);
        let weights = d.deadline.map_or(0., |end| {
            (today.max(d.start)..=end).map(weight).sum::<f64>()
        });
        let ratio = d.metric.ratio();
        let required = (weights > 0. && active && result.crossed.is_none() && !ratio)
            .then(|| remaining.unwrap_or((d.target - base).max(0)) as f64 / weights);
        let today_work = required.map(|rate| {
            if today < d.start {
                0.
            } else {
                rate * weight(today)
            }
        });
        let planned = d.deadline.filter(|_| !ratio).and_then(|end| {
            let days = (d.start..=end).map(weight).sum::<f64>();
            let elapsed = (d.start..today.min(end + 1)).map(weight).sum::<f64>();
            (days > 0.).then(|| base as f64 + (d.target - base) as f64 * elapsed / days)
        });
        let mut samples = 0;
        let mut sum = 0.;
        let mut recent = 0i64;
        let mut recent_days = 0;
        for day in today - 27..=today {
            if paused(day) || e.observed_from.is_none_or(|first| day < first) {
                continue;
            }
            if stock {
                let (Some(n), Some(prev)) = (e.daily.get(&day), e.daily.get(&(day - 1))) else {
                    continue;
                };
                if day > today - 7 {
                    recent += n - prev;
                    recent_days += 1
                }
                if e.bulk.contains(&day) {
                    continue;
                }
                sum += (n - prev) as f64 / scale as f64;
            } else {
                let n = per_day.get(&day).copied().unwrap_or_default();
                if day > today - 7 {
                    recent = recent.saturating_add(n);
                    recent_days += 1
                }
                sum += n as f64 / scale as f64;
            }
            samples += 1
        }
        let rate =
            (samples >= spec.minimum_days && sum > 0. && !ratio).then_some(sum / samples as f64);
        let open = active && result.crossed.is_none() && !e.path.is_empty();
        let ahead = e.path.iter().find(|p| p.0 > today && reached(p.1));
        let average = rate.zip(remaining).and_then(|(rate, n)| {
            if n == 0 || !active || result.crossed.is_some() {
                return None;
            }
            let days = (n as f64 / rate).ceil();
            (days <= MAX_DAYS as f64)
                .then(|| today.max(d.start) + days as i32)
                .filter(|day| *day <= 2932896)
        });
        let eta = if open {
            ahead.map(|p| p.0)
        } else {
            average.filter(|_| e.path.is_empty())
        };
        if !stock && d.start <= today && !e.unavailable {
            if points.first().is_none_or(|p| p.0 > d.start) {
                points.insert(0, (d.start, value_at(d.start).unwrap_or(0)))
            }
            if points.last().is_none_or(|p| p.0 < today) {
                points.push((today, convert(total)))
            }
        }
        let stride = points.len().div_ceil(180).max(1);
        let last = points.len().saturating_sub(1);
        let points = points
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (i % stride == 0 || i == last || Some(p.0) == result.crossed).then_some(p)
            })
            .collect();
        Evaluation {
            status,
            timing,
            value,
            delta: value.zip(baseline).map(|(v, b)| v - b),
            variance: result.deadline_value.map(|n| n - d.target),
            celebration: result.crossed.map(|_| format!("goal:{}", self.id)),
            remaining,
            required,
            weights,
            today_work,
            planned,
            minutes: today_work
                .zip(e.speed)
                .filter(|(_, s)| *s > 0.)
                .map(|(n, s)| (n / s).ceil() as i64),
            rate,
            samples,
            eta,
            recent: (recent_days > 0).then(|| convert(recent)),
            points,
            projected: eta.map(|day| (day, d.target)),
            path: if open {
                let end = eta.or(d.deadline).unwrap_or(today + 365);
                e.path.iter().filter(|p| p.0 <= end).copied().collect()
            } else {
                vec![]
            },
            basis: if open { e.basis.clone() } else { String::new() },
            outcome: result,
            unit: spec.unit,
        }
    }
}

impl Evaluation {
    pub fn exceeds_day(&self, metric: MetricId) -> bool {
        match metric {
            MetricId::Volume => self.minutes.is_some_and(|min| min > 1440),
            MetricId::Reading | MetricId::Listening => {
                self.today_work.is_some_and(|min| min > 1440.)
            }
            MetricId::ActiveDays => self.today_work.is_some_and(|days| days > 1.),
            _ => false,
        }
    }
}

/// Less than one every second day reads better as one in so many days. It is
/// rounded towards the faster pace, so that following it meets the date.
pub(crate) fn spaced(per_day: f64) -> Option<i64> {
    (per_day > 0. && per_day <= 0.5).then(|| (1. / per_day + 1e-9).floor() as i64)
}

pub fn describe(v: &Evaluation, d: &GoalDefinition, today: i32) -> String {
    if let Some(day) = v.outcome.crossed {
        let mut s = format!("Reached {}", format_ymd(day));
        if let Some(end) = d.deadline {
            if end == day {
                s.push_str(" · on time")
            } else {
                let n = (end - day).abs();
                s += &format!(" · {n} day{} {}", if n == 1 { "" } else { "s" }, v.timing)
            }
        }
        return s;
    }
    if v.status == "Awaiting data" {
        return "Awaiting data · no reliable observation".into();
    }
    if v.status == "Paused" {
        return "Paused · no scheduled days".into();
    }
    if v.exceeds_day(d.metric) {
        return if d.metric == MetricId::ActiveDays {
            "Not enough eligible days · reduce the target or change the schedule".into()
        } else {
            "Today’s share would take more than 24 hours · revise the target or schedule".into()
        };
    }
    // Never round a needed amount down. A share of a list moves slowly, so a
    // whole percent would ask for too much.
    let need = |n: Option<f64>| {
        let n = n.unwrap_or_default();
        if v.unit == "%" {
            (n * 100. - 1e-6).ceil() / 100.
        } else {
            n.ceil()
        }
    };
    let mut s = if let Some(day) = d.deadline {
        if day < today {
            format!(
                "{} day{} overdue · {} at deadline ({:+})",
                today - day,
                if today - day == 1 { "" } else { "s" },
                v.outcome.deadline_value.unwrap_or_default(),
                v.variance.unwrap_or_default()
            )
        } else if d.metric.ratio() {
            format!("By {}", format_ymd(day))
        } else if v.weights == 0. {
            "No eligible days left · change the dates or rest days".into()
        } else if d.plan.weights != [1; 7] || !d.plan.breaks.is_empty() {
            format!(
                "By {} · {} {} today",
                format_ymd(day),
                need(v.today_work),
                v.unit
            )
        } else {
            let by = if day == today {
                "Due today".into()
            } else {
                format!("By {}", format_ymd(day))
            };
            match v.required.filter(|_| v.unit != "%").and_then(spaced) {
                Some(k) => format!(
                    "{by} · 1 {} every {k} days needed",
                    v.unit.trim_end_matches('s')
                ),
                None => format!("{by} · {} {}/day needed", need(v.required), v.unit),
            }
        }
    } else {
        "No deadline".into()
    };
    if let Some(m) = v.minutes {
        s += &format!(" · ~{m} min/day")
    }
    if let Some(eta) = v.eta {
        s += &format!(" · estimated {}", format_ymd(eta))
    }
    s
}

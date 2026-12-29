//! Progress reads native book/day totals. Session replay, rekeys and the local
//! day boundary have already been applied by the tracker. No session writes.
pub mod char_info;
pub mod directory;
pub mod exchange;
pub mod goals;
pub mod history;
pub mod schedule;
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::{format_ymd, nice_y_ticks};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MetricId {
    Reading,
    Finished,
    Vocabulary,
    MatureWords,
    NetGrowth,
    Volume,
    Listening,
    ActiveDays,
    Book,
    Series,
    Combined,
    /// Known share of one book's running words.
    Coverage,
    /// Books that meet an accessibility rule.
    Accessible,
    Characters,
    /// Evidence for a word list edition.
    Curriculum,
    /// Reading speed over a qualifying amount of reading.
    Fluency,
    /// Lookups per 1,000 units. Lower is better.
    Independence,
    /// Cards made while reading.
    Cards,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unit {
    Milliseconds,
    Books,
    Words,
    Percent,
    Days,
    Native(hanstat_reading_core::lang::CountUnit),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Aggregation {
    Sum,
    Distinct,
    Snapshot,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Increasing,
    Decreasing,
}
impl MetricId {
    /// The value of a day is an observation, not an increment.
    pub fn stock(self) -> bool {
        use MetricId::*;
        self.ratio()
            || matches!(
                self,
                Vocabulary | MatureWords | Coverage | Accessible | Characters | Curriculum
            )
    }
    /// A rate over a window. More work does not add up to it.
    pub fn ratio(self) -> bool {
        matches!(self, Self::Fluency | Self::Independence)
    }
    pub fn decreasing(self) -> bool {
        self == Self::Independence
    }
    /// Stored amounts per shown unit: milliseconds, or hundredths of a percent.
    /// A percentage is never rounded up to its target.
    pub fn scale(self) -> i64 {
        match self {
            Self::Reading | Self::Listening => 60000,
            Self::Coverage | Self::Curriculum => 100,
            _ => 1,
        }
    }
    /// Needs the Library's saved analysis.
    pub fn shelf(self) -> bool {
        matches!(self, Self::Coverage | Self::Accessible)
    }
    pub fn definition(self, language: Lang) -> (Unit, Aggregation, Direction) {
        use Aggregation::*;
        use Unit::*;
        let (unit, agg) = match self {
            Self::Reading | Self::Listening => (Milliseconds, Sum),
            Self::Finished | Self::Book | Self::Series => (Books, Distinct),
            Self::ActiveDays => (Days, Distinct),
            Self::Combined => (Percent, Snapshot),
            Self::Vocabulary | Self::MatureWords => (Words, Snapshot),
            Self::NetGrowth => (Words, Sum),
            Self::Volume => (Native(language.spec().count_unit), Sum),
            Self::Coverage | Self::Curriculum => (Percent, Snapshot),
            Self::Accessible => (Books, Snapshot),
            Self::Characters => (Words, Snapshot),
            Self::Fluency => (Native(language.spec().count_unit), Snapshot),
            Self::Independence => (Words, Snapshot),
            Self::Cards => (Words, Sum),
        };
        let direction = if self == Self::Independence {
            Direction::Decreasing
        } else {
            Direction::Increasing
        };
        (unit, agg, direction)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Quality {
    Recorded,
    Partial,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressScope {
    pub book: Option<String>,
    /// None means trailing 7 days. Explicit ranges are inclusive study days.
    pub range: Option<(i32, i32)>,
}
pub const MAX_DAYS: i32 = 36600;
impl ProgressScope {
    /// Inclusive ranges, anchored to the study day. Shift by a full period.
    pub fn move_range(&self, today: i32, action: &str) -> Result<(i32, i32), &'static str> {
        let (s, e) = self.bounds(today)?;
        let n = e - s + 1;
        let days = match action {
            "today" => 1,
            "week" => 7,
            "month" => 30,
            "year" => 365,
            "previous" if s - n >= -25567 => return Ok((s - n, s - 1)),
            "next" => {
                let last = (e + n).min(today);
                return Ok((last - n + 1, last));
            }
            _ => return Err("Invalid period"),
        };
        Ok((today - days + 1, today))
    }

    pub fn bounds(&self, today: i32) -> Result<(i32, i32), &'static str> {
        if !(-25567..=2932896).contains(&today) {
            return Err("Invalid study day");
        }
        let (start, end) = self.range.unwrap_or((today - 6, today));
        if start > end || end > today || start < -25567 || end - start >= MAX_DAYS {
            return Err("Choose an ordered range through today, up to 100 years.");
        }
        Ok((start, end))
    }
}
#[derive(Debug, Clone, Deserialize)]
pub struct Reading {
    pub book: String,
    pub title: String,
    pub day: i32,
    pub read_ms: u64,
    pub listen_ms: u64,
}
#[derive(Debug, Deserialize)]
pub struct Snapshot {
    pub language: Lang,
    pub today: i32,
    pub as_of_ms: u64,
    pub listening: bool,
    pub known: Option<u64>,
    pub finished: BTreeSet<String>,
    pub readings: Vec<Reading>,
}
impl Snapshot {
    pub fn validate_unit(&self, metric: MetricId, requested: Unit) -> Result<(), &'static str> {
        if metric.definition(self.language).0 == requested {
            Ok(())
        } else {
            Err("Incompatible progress units")
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub start: i32,
    pub end: i32,
    pub label: String,
    pub ms: u64,
    pub samples: usize,
    pub quality: Quality,
}
impl Point {
    fn new(start: i32, end: i32, days: &BTreeMap<i32, u64>) -> Self {
        let mut ms = 0u64;
        let mut samples = 0;
        for value in days.range(start..=end).map(|(_, v)| v) {
            ms = ms.saturating_add(*value);
            samples += 1;
        }
        let quality = if samples == 0 {
            Quality::Unavailable
        } else if samples < (end - start + 1) as usize {
            Quality::Partial
        } else {
            Quality::Recorded
        };
        let label = if start == end {
            format_ymd(start)
        } else {
            format!("{} – {}", format_ymd(start), format_ymd(end))
        };
        Self {
            start,
            end,
            label,
            ms,
            samples,
            quality,
        }
    }
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Series {
    pub points: Vec<Point>,
    pub ticks: Vec<f64>,
    pub stride: i32,
}
impl Series {
    fn new(start: i32, end: i32, days: &BTreeMap<i32, u64>, base: i32, limit: i32) -> Self {
        // Anchor weeks on Monday and clip partial first/last buckets.
        let origin = if base == 7 {
            start - (start + 3).rem_euclid(7)
        } else {
            start
        };
        let stride = base * (1 + (end - origin) / (base * limit));
        let points: Vec<_> = (origin..=end)
            .step_by(stride as usize)
            .map(|s| Point::new(s.max(start), (s + stride - 1).min(end), days))
            .collect();
        let max = points.iter().map(|p| p.ms).max().unwrap_or(0);
        let (_, ticks) = nice_y_ticks(max as f64 / 60000.);
        Self {
            points,
            ticks,
            stride,
        }
    }
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub ms: u64,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Overview {
    pub today: Point,
    pub week: Point,
    pub lifetime: Point,
    pub period: Point,
    pub language: Lang,
    pub known: Option<u64>,
    pub finished: usize,
    pub as_of_ms: u64,
    pub books: Vec<Book>,
    pub daily: Series,
    pub weekly: Series,
}
impl Snapshot {
    pub fn overview(&self, scope: &ProgressScope) -> Result<Overview, &'static str> {
        let (start, end) = scope.bounds(self.today)?;
        let mut days = BTreeMap::<i32, u64>::new();
        let mut books = BTreeMap::new();
        let matches = |id: &str| scope.book.as_deref().is_none_or(|b| b == id);
        for r in &self.readings {
            if r.day > self.today || r.day < -25567 {
                continue;
            }
            let ms = r
                .read_ms
                .saturating_add(if self.listening { r.listen_ms } else { 0 });
            let b = books.entry(&r.book).or_insert_with(|| Book {
                id: r.book.clone(),
                title: r.title.clone(),
                ms: 0,
            });
            if (start..=end).contains(&r.day) {
                b.ms = b.ms.saturating_add(ms)
            }
            if matches(&r.book) {
                let v = days.entry(r.day).or_default();
                *v = v.saturating_add(ms);
            }
        }
        let mut books: Vec<_> = books.into_values().collect();
        if let Some(id) = &scope.book
            && !books.iter().any(|b| &b.id == id)
        {
            return Err("This book has no recorded sessions. Reset filters.");
        }
        books.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.title.cmp(&b.title)));
        let point = |s, e| Point::new(s, e, &days);
        Ok(Overview {
            today: point(self.today, self.today),
            week: point(self.today - 6, self.today),
            lifetime: point(
                days.keys().next().copied().unwrap_or(self.today),
                self.today,
            ),
            period: point(start, end),
            language: self.language,
            known: self.known,
            finished: self.finished.iter().filter(|id| matches(id)).count(),
            as_of_ms: self.as_of_ms,
            books,
            daily: Series::new(start, end, &days, 1, 180),
            weekly: Series::new(start, end, &days, 7, 52),
        })
    }
}
#[cfg(test)]
mod tests;

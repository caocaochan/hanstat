//! Study days come from the native tracker, including its time zone and day boundary.
use super::{MetricId, goals::GoalDefinition};
use hanstat_stats::stats::{civil_from_days, days_from_civil};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cycle {
    #[default]
    Once,
    Day,
    Week,
    Month,
    Quarter,
    Year,
    Fixed,
    Rolling,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Plan {
    pub cycle: Cycle,
    pub length: i32,
    pub monday_offset: i32,
    pub weights: [u8; 7],
    pub breaks: Vec<(i32, i32)>,
    pub minimum: Option<i64>,
    pub stretch: Option<i64>,
    pub speed: Option<i64>,
    pub rollover: i64,
    pub steps: Vec<(i32, i64)>,
    pub members: Vec<(String, u32)>,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            cycle: Cycle::Once,
            length: 7,
            monday_offset: 0,
            weights: [1; 7],
            breaks: vec![],
            minimum: None,
            stretch: None,
            speed: None,
            rollover: 0,
            steps: vec![],
            members: vec![],
        }
    }
}
pub fn weekday(day: i32) -> usize {
    (day + 3).rem_euclid(7) as usize
}

impl Plan {
    pub fn validate(&self, d: &GoalDefinition) -> Result<(), &'static str> {
        use MetricId::*;
        if !(1..=3660).contains(&self.length)
            || !(0..7).contains(&self.monday_offset)
            || self.weights == [0; 7]
            || self.breaks.len() > 128
            || self
                .breaks
                .iter()
                .any(|&(a, b)| a > b || a < -25567 || b > 2932896)
        {
            return Err("Check period length, weekdays and rest dates.");
        }
        if self.minimum.is_some_and(|n| n < 1 || n > d.target)
            || self
                .stretch
                .is_some_and(|n| n < d.target || n > 1_000_000_000_000)
        {
            return Err("Choose a positive minimum ≤ target ≤ stretch.");
        }
        if d.metric.ratio()
            && (!self.steps.is_empty() || self.minimum.is_some() || self.stretch.is_some())
        {
            return Err(
                "A pace or lookup goal has one target. Make another goal for the next one.",
            );
        }
        if self.cycle != Cycle::Once
            && (d.lifetime
                || d.metric.stock()
                || matches!(d.metric, Book | Series)
                || d.deadline.is_some())
        {
            return Err("Repeating goals use their period end as the deadline.");
        }
        if self
            .speed
            .is_some_and(|s| d.metric != Volume || !(1..=1000000).contains(&s))
        {
            return Err("Use a positive volume speed up to one million.");
        }
        if self.rollover < 0
            || self.rollover > d.target
            || (self.rollover > 0
                && (!matches!(d.metric, Reading | Listening | Volume)
                    || matches!(self.cycle, Cycle::Once | Cycle::Rolling)))
        {
            return Err("Carry at most the normal target for a repeating time or volume budget.");
        }
        if d.metric == ActiveDays
            && d.target
                > match self.cycle {
                    Cycle::Day => 1,
                    Cycle::Week => 7,
                    Cycle::Month => 31,
                    Cycle::Quarter => 92,
                    Cycle::Year => 366,
                    Cycle::Fixed | Cycle::Rolling => self.length as i64,
                    Cycle::Once => i64::MAX,
                }
        {
            return Err("The period has fewer days than the consistency target.");
        }
        if !self.steps.is_empty()
            && (self.cycle != Cycle::Once
                || self.steps.len() > 60
                || self
                    .steps
                    .first()
                    .is_some_and(|&(day, n)| day < d.start || n <= 0)
                || self
                    .steps
                    .windows(2)
                    .any(|p| p[0].0 >= p[1].0 || p[0].1 >= p[1].1)
                || self
                    .steps
                    .last()
                    .is_none_or(|&(day, n)| Some(day) != d.deadline || n != d.target))
        {
            return Err(
                "Use ascending milestone quantities and dates, ending at the final target and deadline.",
            );
        }
        if d.metric == Combined {
            let ids: std::collections::BTreeSet<_> = self.members.iter().map(|m| &m.0).collect();
            if self.members.len() < 2
                || self.members.len() > 64
                || ids.len() != self.members.len()
                || self
                    .members
                    .iter()
                    .any(|(id, w)| id.len() != 32 || !(1..=1000).contains(w))
                || d.label.trim().is_empty()
                || !self.steps.is_empty()
            {
                return Err(
                    "Name the objective and choose 2–64 distinct goals with weights from 1 to 1000.",
                );
            }
        } else if !self.members.is_empty() {
            return Err("Only an objective may contain members.");
        }
        Ok(())
    }
    pub fn weight(&self, day: i32, pauses: &[(i32, Option<i32>)]) -> f64 {
        if self.breaks.iter().any(|&(a, b)| (a..=b).contains(&day))
            || pauses
                .iter()
                .any(|&(a, b)| day >= a && b.is_none_or(|end| day < end))
        {
            0.
        } else {
            self.weights[weekday(day)] as f64
        }
    }
    /// Constant time seek, including after years away. Rolling IDs use the
    /// logical window start even while collecting the first partial window.
    pub fn bounds(&self, start: i32, day: i32) -> (i32, i32) {
        let now = day.max(start);
        let (a, b) = match self.cycle {
            Cycle::Once => return (start, 2932896),
            Cycle::Day => (now, now),
            Cycle::Week => {
                let a = now - (weekday(now) as i32 - self.monday_offset).rem_euclid(7);
                (a, a + 6)
            }
            Cycle::Fixed => {
                let a = start + (now - start) / self.length * self.length;
                (a, a + self.length - 1)
            }
            Cycle::Rolling => return (now - self.length + 1, now),
            c => {
                let (year, month, _) = civil_from_days(now as i64);
                let width = match c {
                    Cycle::Month => 1,
                    Cycle::Quarter => 3,
                    _ => 12,
                };
                let m = (month as i64 - 1) / width * width;
                (
                    days_from_civil(year, m + 1, 1) as i32,
                    days_from_civil(year + (m + width) / 12, (m + width) % 12 + 1, 1) as i32 - 1,
                )
            }
        };
        (a.max(start), b.min(2932896))
    }
    pub fn range(&self, start: i32, from: i32, to: i32) -> impl Iterator<Item = (i32, i32)> + '_ {
        let mut day = from.max(start);
        std::iter::from_fn(move || {
            if day > to || day > 2932896 {
                return None;
            }
            let period = self.bounds(start, day);
            day = period.1 + 1;
            Some(period)
        })
    }
}

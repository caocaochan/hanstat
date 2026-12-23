//! How long a word takes from its first review to its first maturity, and how
//! often a card comes back at each age.
//!
//! **Time zero** is the study day of the first review. **The event** is the
//! first day a card of the word reaches the level. **Exits:** a word that has
//! not got there leaves the risk set after its last observed day: the scan, or
//! its last review when every card of it is suspended. **Ties:** an event is
//! counted before an exit of the same day. A word can reach the level on day
//! zero. A curve is not used past the last day with [`RISK`] words still at
//! risk: beyond that tail it stays flat, which is a lower bound.
/// Version of these rules, shown with every estimate.
pub(super) const MODEL: &str = "KM-1";
/// First maturities a supported estimate needs, and words still at risk.
pub(super) const HITS: usize = 20;
const RISK: usize = 20;
/// Words first reviewed in this many days before the scan are the sample.
pub(super) const WINDOW: i32 = 365;

/// One started word with a complete history.
#[derive(Clone, Debug)]
pub(in super::super) struct Term {
    pub intro: i32,
    pub hit: Option<i32>,
    /// The last day it was observed.
    pub until: i32,
    /// It has a card in study.
    pub active: bool,
}
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Curve {
    /// Share not there yet at the end of each day.
    s: Vec<f64>,
    pub sample: usize,
    pub hits: usize,
    /// The last supported day.
    pub tail: Option<usize>,
}
impl Curve {
    /// Only what was observable on `cutoff`.
    pub fn fit(terms: &[Term], cutoff: i32) -> Self {
        let mut leave = vec![0usize; WINDOW as usize + 1];
        let mut event = leave.clone();
        let (mut sample, mut hits) = (0, 0);
        for t in terms {
            if t.intro > cutoff || t.intro <= cutoff - WINDOW || t.until < t.intro {
                continue;
            }
            sample += 1;
            let end = t.until.min(cutoff);
            match t.hit.filter(|&d| d <= end) {
                Some(d) => {
                    hits += 1;
                    event[(d - t.intro) as usize] += 1
                }
                None => leave[(end - t.intro) as usize] += 1,
            }
        }
        let mut risk = sample;
        let mut left = 1.;
        let mut out = Self {
            sample,
            hits,
            ..Default::default()
        };
        for (day, (&d, &c)) in event.iter().zip(&leave).enumerate() {
            if risk == 0 {
                break;
            }
            if risk >= RISK {
                out.tail = Some(day)
            }
            left *= 1. - d as f64 / risk as f64;
            out.s.push(left);
            risk -= d + c;
        }
        out
    }
    pub fn supported(&self) -> bool {
        self.hits >= HITS && self.tail.is_some()
    }
    /// Share still waiting `days` after the first review. Flat past the tail.
    pub fn waiting(&self, days: i32) -> f64 {
        if days < 0 {
            return 1.;
        }
        let end = self.tail.unwrap_or(0);
        self.s
            .get((days as usize).min(end))
            .or(self.s.last())
            .copied()
            .unwrap_or(1.)
    }
    /// Chance that a word that waited `age` days gets there within `more`.
    /// `None` where the curve says nothing: past the tail, or when every
    /// observed word had already got there.
    pub fn within(&self, age: i32, more: i32) -> Option<f64> {
        let now = self.waiting(age);
        (age <= self.tail.map_or(-1, |t| t as i32) && now > 0.)
            .then(|| (1. - self.waiting(age.saturating_add(more)) / now).clamp(0., 1.))
    }
    /// The first day at least half of the words are there.
    pub fn median(&self) -> Option<usize> {
        let end = self.tail?;
        (0..=end).find(|&d| self.s[d] <= 0.5)
    }
}

/// Reviews a card gets on each day of its life, measured over the window.
/// Lapses and learning steps are already in the review log, so they need no
/// separate allowance.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Follow {
    /// (first age of the span, reviews per card and day)
    spans: Vec<(i32, f64)>,
}
/// Card-days a span needs before its rate is used on its own.
const EXPOSURE: i64 = 100;
/// Daily for a month, then weekly to half a year, then monthly.
fn span(age: i32) -> usize {
    (match age {
        ..=30 => age.max(0),
        31..=180 => 31 + (age - 31) / 7,
        _ => 53 + (age - 181) / 30,
    }) as usize
}
fn first(i: usize) -> i32 {
    let i = i as i32;
    match i {
        ..=30 => i,
        31..=52 => 31 + (i - 31) * 7,
        _ => 181 + (i - 53) * 30,
    }
}
impl Follow {
    /// `cards` are (first review, last observed day), `reviews` are
    /// (card's first review, day), both of cards with a complete history.
    pub fn fit(cards: &[(i32, i32)], reviews: impl Iterator<Item = (i32, i32)>, end: i32) -> Self {
        let from = end - WINDOW + 1;
        let mut days = Vec::<i64>::new();
        let mut seen = Vec::<i64>::new();
        for &(intro, until) in cards {
            let (a, b) = (from.max(intro) - intro, until.min(end) - intro);
            if b < a {
                continue;
            }
            if days.len() <= span(b) {
                days.resize(span(b) + 1, 0)
            }
            for (i, n) in days.iter_mut().enumerate().take(span(b) + 1).skip(span(a)) {
                *n += i64::from((first(i + 1) - 1).min(b) - first(i).max(a) + 1)
            }
        }
        seen.resize(days.len(), 0);
        for (intro, day) in reviews {
            if (from..=end).contains(&day)
                && let Some(n) = seen.get_mut(span(day - intro))
            {
                *n += 1
            }
        }
        let mut spans = vec![];
        // Thin spans are read together with their neighbours.
        let (mut at, mut d, mut n) = (0, 0, 0);
        for i in 0..days.len() {
            d += days[i];
            n += seen[i];
            if d >= EXPOSURE {
                spans.push((first(at), n as f64 / d as f64));
                (at, d, n) = (i + 1, 0, 0);
            }
        }
        Self { spans }
    }
    pub fn supported(&self) -> bool {
        self.spans.first().is_some_and(|s| s.0 == 0)
    }
    pub fn rate(&self, age: i32) -> f64 {
        let i = self.spans.partition_point(|s| s.0 <= age);
        if i == 0 { 0. } else { self.spans[i - 1].1 }
    }
}

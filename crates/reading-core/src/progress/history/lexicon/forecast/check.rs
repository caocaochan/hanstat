//! Repeats the forecast on earlier days with only what was known then, and
//! compares it with what happened and with carrying on at the last month's
//! pace. Cards deleted since are gone from the collection, so neither side
//! counts them.
use super::curve::{Curve, Term};

pub(super) const HORIZONS: [i32; 3] = [30, 90, 180];
/// Earlier days a range needs, and the share of them it must have covered.
const CHECKS: usize = 10;
const COVERED: f64 = 0.6;

#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Check {
    pub days: i32,
    pub checks: usize,
    /// Total error as a share of what happened.
    pub model: f64,
    pub pace: f64,
    /// What to multiply an estimated gain by, 10th to 90th percentile of what
    /// happened against the estimate. `None` when the checks are too few or
    /// a range from the others missed too many of them.
    pub range: Option<(f64, f64)>,
    pub inside: usize,
}
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let at = q * (sorted.len() - 1) as f64;
    let (i, part) = (at.floor() as usize, at.fract());
    sorted[i] + part * (sorted[(i + 1).min(sorted.len() - 1)] - sorted[i])
}
fn band(all: &[f64], skip: usize) -> (f64, f64) {
    let mut v = all
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != skip)
        .map(|x| *x.1)
        .collect::<Vec<_>>();
    v.sort_by(f64::total_cmp);
    (quantile(&v, 0.1), quantile(&v, 0.9))
}
/// Words expected to get there in `h` days after `day`: those already started,
/// plus new ones at the pace of the four weeks before.
fn expect(terms: &[Term], curve: &Curve, day: i32, h: i32) -> f64 {
    let mut sum = 0.;
    let mut fresh = 0;
    for t in terms {
        if t.intro > day {
            continue;
        }
        fresh += usize::from(t.intro > day - 28);
        if t.hit.is_none_or(|d| d > day) && t.until >= day {
            sum += curve.within(day - t.intro, h).unwrap_or(0.)
        }
    }
    sum + (1..=h).map(|d| 1. - curve.waiting(h - d)).sum::<f64>() * fresh as f64 / 28.
}
pub(super) fn run(terms: &[Term], end: i32) -> Vec<Check> {
    let first = terms.iter().map(|t| t.intro).min().unwrap_or(end);
    let mut out = vec![];
    for h in HORIZONS {
        let (mut ratio, mut model, mut pace, mut total) = (vec![], 0., 0., 0.);
        for i in 0..26 {
            let day = end - h - 14 * i;
            // The pace needs four observed weeks before the day.
            if day < first + 28 {
                break;
            }
            let curve = Curve::fit(terms, day);
            if !curve.supported() {
                continue;
            }
            let count = |a: i32, b: i32| {
                terms
                    .iter()
                    .filter(|t| t.hit.is_some_and(|d| d > a && d <= b))
                    .count() as f64
            };
            let truth = count(day, day + h);
            let guess = expect(terms, &curve, day, h);
            let plain = count(day - 28, day) / 28. * f64::from(h);
            model += (guess - truth).abs();
            pace += (plain - truth).abs();
            total += truth;
            ratio.push((truth + 0.5) / (guess + 0.5));
        }
        if ratio.is_empty() || total == 0. {
            continue;
        }
        let n = ratio.len();
        let inside = if n >= CHECKS {
            (0..n)
                .filter(|&i| {
                    let (a, b) = band(&ratio, i);
                    (a..=b).contains(&ratio[i])
                })
                .count()
        } else {
            0
        };
        out.push(Check {
            days: h,
            checks: n,
            model: model / total,
            pace: pace / total,
            range: (n >= CHECKS && inside as f64 >= COVERED * n as f64)
                .then(|| band(&ratio, usize::MAX)),
            inside,
        });
    }
    out
}

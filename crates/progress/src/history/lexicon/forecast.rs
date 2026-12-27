//! A dated planning snapshot of one language and collection, and what follows
//! from it: first maturities, supply, required introductions and review time.
//! Everything here reads. A scenario never changes a card, a deck or a goal.
//!
//! All dates count from the scan, not from the day a page is opened: nothing is
//! known about the days in between.
use super::*;
use reviews::{Card, Limit};
mod boards;
mod check;
mod curve;
#[cfg(test)]
mod tests;
pub(in super::super) mod view;
use check::Check;
use curve::{Curve, Follow, Term, WINDOW};
use curve::{HITS, MODEL};

/// Longest simulated period, in days.
pub(super) const LONGEST: i32 = 1825;
/// Days with more cards added than this are imports, not mining.
const IMPORT: usize = 200;

/// An unseen card and what it would add.
#[derive(Clone, Debug)]
pub(super) struct New {
    pub id: i64,
    pub deck: String,
    /// Words not counted and not started yet. Siblings share them.
    pub words: Vec<String>,
}
#[derive(Default)]
pub(super) struct Snapshot {
    /// The study day of the scan.
    pub day: i32,
    /// Words counted on that day.
    pub stock: i64,
    pub terms: Vec<Term>,
    /// Started words not counted yet: word and first review.
    pub learning: Vec<(String, i32)>,
    /// Words that lapsed after they first got there.
    pub lapsed: usize,
    /// Words whose first review is missing from the log.
    pub gaps: usize,
    pub queue: Vec<New>,
    pub held: Vec<New>,
    /// Suspended cards that have been studied.
    pub parked: usize,
    pub limits: Vec<Limit>,
    pub curve: Curve,
    pub follow: Follow,
    /// Scheduled reviews by day, overdue ones on the day of the scan, and the
    /// first review of each scheduled card.
    due: Vec<(i32, Option<i32>)>,
    /// Studied cards without a known due day.
    pub undated: usize,
    /// Seconds per review and the number of timed reviews behind it.
    pub seconds: Option<f64>,
    pub timed: usize,
    /// Cards and new words introduced per day over the last four full weeks.
    pub pace: (f64, f64),
    /// Cards added per day over the same weeks, imports left out.
    pub added: f64,
    /// Reviews and minutes per day over the same weeks.
    pub reviews: (f64, f64),
    /// New words per card, from every introduction of the window.
    pub fresh: Option<f64>,
    /// Net share of counted words lost per day, and the lapses behind it.
    pub loss: Option<f64>,
    pub lapses: usize,
    /// Net words per day that arrive without Anki.
    pub other: f64,
}
/// One set of assumptions.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    /// Cards introduced per day. `None` introduces whatever the limits allow.
    pub intro: Option<f64>,
    /// Keep to the deck limits that are known.
    pub capped: bool,
    /// Release suspended unseen cards. Only in the calculation.
    pub held: bool,
    /// Cards added per day.
    pub added: f64,
    pub days: i32,
}
/// Per day, starting with the day of the scan.
#[derive(Default, Debug)]
pub(super) struct Run {
    pub cards: Vec<f64>,
    pub words: Vec<f64>,
    /// Those of them on cards added after the scan.
    pub mined: Vec<f64>,
    /// First maturities from words already started, and from new ones.
    pub old: Vec<f64>,
    pub new: Vec<f64>,
    pub stock: Vec<f64>,
    pub minutes: Option<Vec<f64>>,
    pub left: Vec<f64>,
    /// The first day with nothing left to introduce.
    pub empty: Option<i32>,
    /// When each queued word is introduced.
    pub starts: Map<String, i32>,
    /// Introductions held back by a limit.
    pub limited: bool,
}
/// What one milestone takes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Need {
    pub day: i32,
    pub target: i64,
    /// Per eligible day. Zero when the words already started are enough.
    pub words: f64,
    pub cards: f64,
    pub added: f64,
    /// Nothing introduced from now on can mature by then.
    pub late: bool,
    /// A feasible rate without limits cannot be delivered by the selected decks.
    pub blocked: bool,
}

/// The deck, then each parent that has a limit of its own.
fn chain(limits: &[Limit], deck: &str) -> Vec<usize> {
    limits
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            deck.strip_prefix(l.deck.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
        })
        .map(|x| x.0)
        .collect()
}

// Index the queue once per forecast. Deadline searches revisit this order
// many times and need only the distinct yield of each card, not a string map.
struct Intake<'a> {
    snapshot: &'a Snapshot,
    decks: Vec<(Vec<usize>, Vec<Vec<usize>>)>,
    words: Vec<&'a str>,
    capacity: Option<u32>,
}
impl<'a> Intake<'a> {
    fn new(snapshot: &'a Snapshot, held: bool) -> Self {
        let mut ids = std::collections::HashMap::new();
        let mut words = vec![];
        let mut decks = Map::<&str, Vec<Vec<usize>>>::new();
        for c in snapshot
            .queue
            .iter()
            .chain(snapshot.held.iter().filter(|_| held))
        {
            let card = c
                .words
                .iter()
                .map(|w| {
                    *ids.entry(w.as_str()).or_insert_with(|| {
                        words.push(w.as_str());
                        words.len() - 1
                    })
                })
                .collect();
            decks.entry(&c.deck).or_default().push(card);
        }
        let decks = decks
            .into_iter()
            .map(|(d, cards)| (chain(&snapshot.limits, d), cards))
            .collect();
        Self {
            snapshot,
            decks,
            words,
            capacity: snapshot.capacity(),
        }
    }
    // A nonempty weights slice is a trial for the solver. Only a displayed
    // scenario needs individual start dates for the target-book chart.
    fn introduce(&self, plan: &Plan, weights: &[f64], out: &mut Run) {
        let n = out.words.len();
        let mut positions = vec![0; self.decks.len()];
        let mut seen = vec![false; self.words.len()];
        let every = self.capacity.filter(|_| plan.capped);
        let mut waiting = self
            .decks
            .iter()
            .map(|(_, cards)| cards.len())
            .sum::<usize>();
        let mut pool = 0.;
        let mut credit = 0.;
        let fresh = self.snapshot.fresh.unwrap_or(1.);
        out.left[0] = waiting as f64;
        for day in 1..n {
            let weight = weights.get(day).copied().unwrap_or(1.);
            if weight == 0. {
                out.left[day] = out.left[day - 1];
                continue;
            }
            pool += plan.added * weight;
            let mut room = self
                .snapshot
                .limits
                .iter()
                .map(|l| l.new.filter(|_| plan.capped).map(f64::from))
                .collect::<Vec<_>>();
            let mut used = 0.;
            credit = plan.intro.map_or(f64::INFINITY, |n| credit + n * weight);
            for ((path, cards), pos) in self.decks.iter().zip(&mut positions) {
                if *pos == cards.len() {
                    continue;
                }
                let free = path
                    .iter()
                    .filter_map(|&i| room[i])
                    .fold(f64::INFINITY, f64::min);
                let want = credit.min((cards.len() - *pos) as f64).floor();
                let take = want.min(free).floor().max(0.);
                out.limited |= free < want;
                let end = *pos + take as usize;
                for card in &cards[*pos..end] {
                    for &word in card {
                        if !seen[word] {
                            seen[word] = true;
                            if weights.is_empty() {
                                out.starts.insert(
                                    self.words[word].to_owned(),
                                    self.snapshot.day + day as i32,
                                );
                            }
                            out.words[day] += 1.;
                        }
                    }
                }
                *pos = end;
                waiting -= take as usize;
                used += take;
                credit -= take;
                for &i in path {
                    if let Some(r) = &mut room[i] {
                        *r -= take
                    }
                }
            }
            if pool > 0. && credit > 0. && (waiting == 0 || out.limited) {
                let free = every.map_or(f64::INFINITY, |c| (f64::from(c) - used).max(0.));
                let want = pool.min(credit);
                let take = want.min(free);
                out.limited |= free < want;
                out.words[day] += take * fresh;
                out.mined[day] = take * fresh;
                pool -= take;
                used += take;
                credit -= take;
            }
            // Days without cards do not save up.
            credit = credit.min(plan.intro.unwrap_or(0.).max(1.));
            out.cards[day] = used;
            out.left[day] = waiting as f64 + pool;
            if waiting == 0 && pool < 1. && out.empty.is_none() {
                out.empty = Some(self.snapshot.day + day as i32)
            }
        }
    }
}
impl Snapshot {
    /// `level` is 3 for mature, 2 for young or mature. `done` holds the words
    /// counted on the day of the scan.
    pub fn new(study: &Study, v: &Value, level: u8, done: &Set<&str>) -> Self {
        let mut s = Self {
            stock: done.len() as i64,
            ..Default::default()
        };
        let picked = || {
            let mut list: Vec<(&String, &reviews::Active)> = study
                .sources
                .iter()
                .filter(|(id, _)| {
                    v["source"]
                        .as_str()
                        .is_none_or(|x| x.is_empty() || x == id.as_str())
                })
                .collect();
            list.sort_by(|(id_a, a), (id_b, b)| {
                b.batch
                    .scanned
                    .cmp(&a.batch.scanned)
                    .then_with(|| {
                        (b.batch.source_name.as_deref() == Some("夜读 Review"))
                            .cmp(&(a.batch.source_name.as_deref() == Some("夜读 Review")))
                    })
                    .then_with(|| id_a.cmp(id_b))
            });
            list.into_iter().map(|(_, a)| a)
        };
        s.day = picked().map(|a| a.scanned_day).max().unwrap_or_default();
        #[derive(Default)]
        struct Seen {
            intro: Option<i32>,
            partial: bool,
            hit: Option<i32>,
            last: i32,
            at: bool,
        }
        struct Word {
            term: Term,
            partial: bool,
        }
        let mut words = Map::<&str, Word>::new();
        let mut unseen = vec![];
        let mut cards = vec![];
        let mut log = vec![];
        let mut added = Map::<i32, usize>::new();
        let mut taught = Map::<i32, usize>::new();
        let recent = s.day - 28..s.day;
        let (mut count, mut ms, mut timed, mut spent) = (0usize, 0i64, 0usize, 0i64);
        let (mut held_days, mut down, mut up) = (0i64, 0i64, 0i64);
        // Deduplicate cards present in both Anki and 夜读 (same `guid`) so
        // forecasts and totals count each card once.
        let mut seen_guids = Set::<&str>::new();
        for (collection, active) in picked().enumerate() {
            let b = active.batch.as_ref();
            // Deck names identify a limit only inside their own collection.
            // Keep the hierarchy intact for parent limits and queue ordering.
            let scoped = |deck: &str| format!("{collection}/{deck}");
            let mut seen = Map::<i64, Seen>::new();
            let own = b
                .cards
                .iter()
                .filter(|c| {
                    study::selected(c, v)
                        && c.guid
                            .as_deref()
                            .filter(|g| !g.is_empty())
                            .is_none_or(|g| seen_guids.insert(g))
                })
                .map(|c| (c.id, c))
                .collect::<Map<i64, &Card>>();
            for r in &b.reviews {
                if r.rating == 0 || r.kind >= 4 || !own.contains_key(&r.card) {
                    continue;
                }
                let t = seen.entry(r.card).or_default();
                if t.intro.is_none() {
                    t.intro = Some(r.day);
                    t.partial = r.previous > 0 || r.kind != 0;
                }
                if recent.contains(&r.day) {
                    count += 1;
                    ms += i64::from(r.duration);
                }
                if r.duration > 0 && r.day > s.day - 90 {
                    timed += 1;
                    spent += i64::from(r.duration);
                }
                let from = s.day - WINDOW;
                let now = study::next(r) >= level;
                if t.at {
                    held_days += i64::from((r.day - t.last.max(from)).max(0));
                }
                if r.day > from && t.at != now && t.hit.is_some() {
                    if now { up += 1 } else { down += 1 }
                }
                if now && t.hit.is_none() {
                    t.hit = Some(r.day)
                }
                (t.at, t.last) = (now, r.day);
                if !t.partial {
                    log.push((t.intro.unwrap(), r.day))
                }
            }
            for c in own.values() {
                let made = (c.id / 86400000) as i32;
                if recent.contains(&made) {
                    *added.entry(made).or_default() += 1
                }
                let Some(t) = seen.get(&c.id) else {
                    if c.status == "New" {
                        let list = c
                            .words
                            .keys()
                            .filter(|w| !done.contains(w.as_str()))
                            .cloned()
                            .collect();
                        unseen.push((
                            c.suspended,
                            New {
                                id: c.id,
                                deck: scoped(&c.deck),
                                words: list,
                            },
                        ))
                    } else if !c.suspended {
                        // Studied, but its reviews are not in the log.
                        s.undated += usize::from(c.due.is_none());
                        s.due.extend(c.due.map(|d| (d.max(s.day), None)));
                        for w in c.words.keys() {
                            words.entry(w).or_insert(Word {
                                term: Term {
                                    intro: s.day,
                                    hit: None,
                                    until: s.day,
                                    active: true,
                                },
                                partial: true,
                            });
                        }
                    }
                    continue;
                };
                let intro = t.intro.unwrap();
                *taught.entry(intro).or_default() += 1;
                let until = if c.suspended { t.last } else { s.day };
                if t.at {
                    held_days += i64::from((until - t.last.max(s.day - WINDOW)).max(0))
                }
                if c.suspended {
                    s.parked += 1
                } else if let Some(d) = c.due {
                    s.due.push((d.max(s.day), (!t.partial).then_some(intro)))
                } else {
                    s.undated += 1
                }
                if !t.partial {
                    cards.push((intro, until))
                }
                for w in c.words.keys() {
                    let next = Word {
                        term: Term {
                            intro,
                            hit: t.hit,
                            until,
                            active: !c.suspended,
                        },
                        partial: t.partial,
                    };
                    words
                        .entry(w)
                        .and_modify(|x| {
                            x.partial |= next.partial;
                            let (a, b) = (&mut x.term, &next.term);
                            a.intro = a.intro.min(b.intro);
                            a.hit = a.hit.into_iter().chain(b.hit).min();
                            a.until = a.until.max(b.until);
                            a.active |= b.active;
                        })
                        .or_insert(next);
                }
            }
            // A filtered queue is governed only by its deck and ancestors.
            // Scans can include limits for unrelated decks and languages.
            let mut relevant = Set::new();
            for card in own.values() {
                let mut deck = card.deck.as_str();
                while relevant.insert(deck) {
                    let Some((parent, _)) = deck.rsplit_once("::") else {
                        break;
                    };
                    deck = parent;
                }
            }
            for l in &b.limits {
                if relevant.contains(l.deck.as_str()) {
                    s.limits.push(Limit {
                        deck: scoped(&l.deck),
                        ..l.clone()
                    });
                }
            }
        }
        for (_, card) in &mut unseen {
            card.words.retain(|w| !words.contains_key(w.as_str()))
        }
        unseen.sort_by(|a, b| (&a.1.deck, a.1.id).cmp(&(&b.1.deck, b.1.id)));
        for (suspended, card) in unseen {
            if suspended {
                s.held.push(card)
            } else {
                s.queue.push(card)
            }
        }
        let mut first = Map::<i32, usize>::new();
        for (w, x) in &words {
            *first.entry(x.term.intro).or_default() += usize::from(!x.partial);
            if x.partial {
                s.gaps += usize::from(!done.contains(w) && x.term.active);
                continue;
            }
            if x.term.active && !done.contains(w) {
                if x.term.hit.is_some() {
                    s.lapsed += 1
                } else {
                    s.learning.push((w.to_string(), x.term.intro))
                }
            }
            s.terms.push(x.term.clone());
        }
        let mean = |m: &Map<i32, usize>| m.range(recent.clone()).map(|x| *x.1).sum::<usize>();
        s.pace = (mean(&taught) as f64 / 28., mean(&first) as f64 / 28.);
        s.added = added.values().filter(|n| **n <= IMPORT).sum::<usize>() as f64 / 28.;
        s.reviews = (count as f64 / 28., ms as f64 / 60000. / 28.);
        s.timed = timed;
        s.seconds = (timed >= 50).then_some(spent as f64 / 1000. / timed as f64);
        let year = s.day - WINDOW + 1..;
        let made = taught.range(year.clone()).map(|x| *x.1).sum::<usize>();
        let unique = first.range(year).map(|x| *x.1).sum::<usize>();
        s.fresh = (made >= HITS).then_some(unique as f64 / made as f64);
        s.lapses = down as usize;
        s.loss = (down >= HITS as i64 && held_days > 0)
            .then(|| ((down - up).max(0)) as f64 / held_days as f64);
        s.curve = Curve::fit(&s.terms, s.day);
        s.follow = Follow::fit(&cards, log.into_iter(), s.day);
        s
    }
    /// Distinct words `cards` would add.
    pub fn distinct(cards: &[New]) -> usize {
        cards
            .iter()
            .flat_map(|c| &c.words)
            .collect::<Set<_>>()
            .len()
    }
    /// New cards a day all limits allow together. A child deck's cards count
    /// against its parent once. `None` when a limit that matters is unknown.
    pub fn capacity(&self) -> Option<u32> {
        let inside =
            |l: &Limit, p: &str| l.deck.strip_prefix(p).is_some_and(|r| r.starts_with("::"));
        // Children come before their parent.
        let mut order = (0..self.limits.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| std::cmp::Reverse(self.limits[i].deck.matches("::").count()));
        let mut open = vec![true; order.len()];
        let mut caps = vec![None; order.len()];
        for &i in &order {
            let l = &self.limits[i];
            let mut below = None;
            for j in 0..caps.len() {
                if open[j] && inside(&self.limits[j], &l.deck) {
                    open[j] = false;
                    below = Some(below.unwrap_or(0u32).saturating_add(caps[j]?));
                }
            }
            let holds = self
                .queue
                .iter()
                .chain(&self.held)
                .any(|c| c.deck == l.deck);
            let own = l.new?;
            caps[i] = Some(below.filter(|_| !holds).map_or(own, |n| n.min(own)));
        }
        let mut sum = None;
        for i in 0..caps.len() {
            if open[i] {
                sum = Some(sum.unwrap_or(0u32).saturating_add(caps[i]?))
            }
        }
        sum
    }
    #[cfg(test)]
    pub fn unknown_limits(&self) -> bool {
        self.limits.is_empty() || self.limits.iter().any(|l| l.new.is_none())
    }
    pub fn run(&self, plan: &Plan) -> Run {
        let days = plan.days.clamp(1, LONGEST);
        let n = days as usize + 1;
        let mut out = Run {
            cards: vec![0.; n],
            words: vec![0.; n],
            mined: vec![0.; n],
            old: vec![0.; n],
            new: vec![0.; n],
            left: vec![0.; n],
            ..Default::default()
        };
        Intake::new(self, plan.held).introduce(plan, &[], &mut out);
        // First maturities.
        for (_, intro) in &self.learning {
            let age = self.day - intro;
            let mut before = 0.;
            for (h, x) in out.old.iter_mut().enumerate().skip(1) {
                let Some(p) = self.curve.within(age, h as i32) else {
                    break;
                };
                *x += p - before;
                before = p;
            }
        }
        let tail = self.curve.tail.unwrap_or(0);
        for start in 1..n {
            let words = out.words[start];
            if words == 0. {
                continue;
            }
            let mut before = 1.;
            for k in 0..=tail.min(n - 1 - start) {
                let left = self.curve.waiting(k as i32);
                out.new[start + k] += words * (before - left);
                before = left;
            }
        }
        let mut stock = self.stock as f64;
        for day in 0..n {
            if day > 0 {
                stock += out.old[day] + out.new[day] + self.other - stock * self.loss.unwrap_or(0.)
            }
            out.stock.push(stock.max(0.));
        }
        out.minutes = self.load(&out.cards);
        out
    }
    /// Minutes of review per day for scheduled cards plus `cards` introduced.
    /// A scheduled review counts once: what a card typically gets at its age is
    /// added only after the day it is due.
    pub fn load(&self, cards: &[f64]) -> Option<Vec<f64>> {
        let seconds = self.seconds.filter(|_| self.follow.supported())?;
        let mut out = vec![0.; cards.len()];
        let oldest = self
            .due
            .iter()
            .filter_map(|d| d.1)
            .map(|i| self.day - i)
            .max()
            .unwrap_or(0)
            .max(WINDOW * 3);
        let rate = (0..=oldest + cards.len() as i32)
            .map(|a| self.follow.rate(a))
            .collect::<Vec<_>>();
        let mut known = Map::<(i32, i32), f64>::new();
        for &(due, intro) in &self.due {
            // An unknown start is an old card.
            *known
                .entry((due - self.day, intro.map_or(WINDOW * 3, |i| self.day - i)))
                .or_default() += 1.;
        }
        for ((due, age), n) in known {
            for (h, x) in out.iter_mut().enumerate().skip(due as usize) {
                *x += n * if h as i32 == due {
                    1.
                } else {
                    rate[age.max(0) as usize + h]
                }
            }
        }
        for (start, n) in cards.iter().enumerate().filter(|x| *x.1 > 0.) {
            for (k, x) in out[start..].iter_mut().enumerate() {
                *x += n * rate[k]
            }
        }
        out.iter_mut().for_each(|x| *x *= seconds / 60.);
        Some(out)
    }
    /// The most cards a day that keep every week of the period, on average,
    /// inside `minutes`. The flag is set when scheduled reviews alone do not.
    pub fn afford(&self, minutes: f64, days: i32) -> Option<(f64, bool)> {
        let n = days.clamp(7, LONGEST) as usize + 1;
        let idle = self.load(&vec![0.; n])?;
        let mut one = vec![1.; n];
        one[0] = 0.;
        let one = self.load(&one)?;
        let mut best = f64::INFINITY;
        let mut over = false;
        for day in 7..n {
            let week = |v: &[f64]| v[day - 6..=day].iter().sum::<f64>() / 7.;
            let (base, both) = (week(&idle), week(&one));
            over |= base > minutes;
            if both > base {
                best = best.min((minutes - base).max(0.) / (both - base))
            }
        }
        best.is_finite().then_some((best, over))
    }
    /// What each milestone takes, and which one asks the most. `weight` is the
    /// share of a normal day the goal's schedule gives a date.
    pub fn need(
        &self,
        steps: &[(i32, i64)],
        weight: impl Fn(i32) -> f64,
        held: bool,
    ) -> Option<(Vec<Need>, Option<usize>)> {
        if !self.curve.supported() {
            return None;
        }
        let last = steps.iter().map(|s| s.0).max()?;
        let idle = self.run(&Plan {
            intro: Some(0.),
            capped: false,
            held: false,
            added: 0.,
            days: (last - self.day).clamp(1, LONGEST),
        });
        let intake = Intake::new(self, held);
        let weights = std::iter::once(0.)
            .chain((1..idle.stock.len()).map(|d| weight(self.day + d as i32)))
            .collect::<Vec<_>>();
        // Marginal contribution at the deadline from a word introduced k days
        // earlier. Apply the same daily losses as run(), after first maturity.
        let mut value = 0.;
        let delivery = (0..idle.stock.len() as i32)
            .map(|k| {
                value = value * (1. - self.loss.unwrap_or(0.))
                    + (self.curve.waiting(k - 1) - self.curve.waiting(k));
                value
            })
            .collect::<Vec<_>>();
        let needs = steps
            .iter()
            .filter(|s| s.0 > self.day && s.0 - self.day <= LONGEST)
            .map(|&(day, target)| {
                let gap = target as f64 - idle.stock[(day - self.day) as usize];
                let mut need = Need {
                    day,
                    target,
                    words: 0.,
                    cards: 0.,
                    added: 0.,
                    late: false,
                    blocked: false,
                };
                if gap <= 0. {
                    return need;
                }
                let days = day - self.day;
                let n = days as usize + 1;
                let factors = weights[..n].iter().zip(delivery[..n].iter().rev());
                let gain = factors.map(|(w, p)| w * p).sum::<f64>();
                if gain < 1e-6 {
                    need.late = true;
                    return need;
                }
                need.words = gap / gain;
                // Only simulate until the last day that can still contribute.
                let last = n - delivery[..n].iter().take_while(|p| **p == 0.).count();
                let reaches = |rate: f64, added: f64, capped: bool| {
                    let mut r = Run {
                        cards: vec![0.; last],
                        words: vec![0.; last],
                        left: vec![0.; last],
                        mined: vec![0.; last],
                        ..Default::default()
                    };
                    intake.introduce(
                        &Plan {
                            intro: Some(rate),
                            added,
                            held,
                            capped,
                            days,
                        },
                        &weights,
                        &mut r,
                    );
                    r.words
                        .iter()
                        .zip(delivery[..n].iter().rev())
                        .map(|(w, p)| w * p)
                        .sum::<f64>()
                        + 1e-9
                        >= gap
                };
                // First solve for introductions with replenishment, then find
                // the least mining that sustains that pace using actual stock.
                let first = weights[1..last].iter().copied().find(|w| *w > 0.).unwrap();
                let max = (self.queue.len() + self.held.len()) as f64 / first
                    + need.words / self.fresh.filter(|f| *f > 0.).unwrap_or(1.)
                    + 1.;
                let cap = intake.capacity.map_or(max, |n| max.min(n as f64));
                need.blocked = !reaches(cap, cap, true);
                let high = if need.blocked { max } else { cap };
                if need.blocked && !reaches(high, high, false) {
                    need.late = true;
                    return need;
                }
                let solve = |mut hi: f64, ok: &dyn Fn(f64) -> bool| {
                    let mut lo = 0.;
                    for _ in 0..48 {
                        if hi - lo < 1e-10 {
                            break;
                        }
                        let mid = (lo + hi) * 0.5;
                        if ok(mid) { hi = mid } else { lo = mid }
                    }
                    hi
                };
                need.cards = solve(high, &|r| reaches(r, r, !need.blocked));
                if !reaches(need.cards, 0., !need.blocked) {
                    need.added = solve(need.cards, &|a| reaches(need.cards, a, !need.blocked));
                }
                need
            })
            .collect::<Vec<_>>();
        let binding = needs
            .iter()
            .enumerate()
            .filter(|(_, n)| n.late || n.cards > 0.)
            .max_by(|a, b| {
                (a.1.late, a.1.blocked, a.1.cards)
                    .partial_cmp(&(b.1.late, b.1.blocked, b.1.cards))
                    .unwrap()
            })
            .map(|x| x.0);
        Some((needs, binding))
    }
    /// The same snapshot with the cards of a book's words first in each deck,
    /// the most frequent ones leading.
    pub fn first(&self, terms: &shelf::Terms) -> Self {
        let uses = |c: &New| {
            let n = c.words.iter().filter_map(|w| terms.get(w.as_str()));
            std::cmp::Reverse(n.map(|t| t.count).max().unwrap_or(0))
        };
        let mut s = Self {
            day: self.day,
            stock: self.stock,
            learning: self.learning.clone(),
            queue: self.queue.clone(),
            held: self.held.clone(),
            limits: self.limits.clone(),
            curve: self.curve.clone(),
            follow: self.follow.clone(),
            due: self.due.clone(),
            seconds: self.seconds,
            fresh: self.fresh,
            loss: self.loss,
            other: self.other,
            ..Default::default()
        };
        s.queue.sort_by_key(uses);
        s.held.sort_by_key(uses);
        s
    }
    pub fn check(&self) -> Vec<Check> {
        check::run(&self.terms, self.day)
    }
}

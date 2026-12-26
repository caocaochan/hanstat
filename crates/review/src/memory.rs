//! FSRS-7: what is remembered about a card, and when it should come back.

use crate::store::{How, Memory, Params, Review, made_at};
use crate::{Error, Result, day::DAY};
use fsrs::{CardPrefix, CardReviews, FSRS, FSRSItem, FSRSReview, ItemState, MemoryState};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;

/// No interval is longer.
pub const LONGEST: f64 = 36_500.0;

impl From<fsrs::FSRSError> for Error {
    fn from(e: fsrs::FSRSError) -> Self {
        Error::Said(format!("The next date could not be calculated: {e}"))
    }
}

fn to(m: Memory) -> MemoryState {
    MemoryState {
        stability: m.stability as f32,
        difficulty: m.difficulty as f32,
        stability_fast: m.stability_fast as f32,
    }
}

fn from(m: MemoryState) -> Memory {
    Memory {
        stability: m.stability.into(),
        difficulty: m.difficulty.into(),
        stability_fast: m.stability_fast.into(),
    }
}

/// The memory after an answer and the days until the chance of knowing the
/// card has fallen to what the user wants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Next {
    pub memory: Memory,
    pub days: f64,
}

/// FSRS-7 with the parameters of one language.
pub struct Model(FSRS);

impl Model {
    /// With `None` the default parameters.
    pub fn new(params: Option<&Params>) -> Result<Self> {
        // The library picks an older model for fewer numbers.
        let weights = match params {
            Some(p) if p.weights.len() == 34 => &p.weights[..],
            _ => &fsrs::DEFAULT_PARAMETERS,
        };
        Ok(Self(FSRS::new(weights)?))
    }

    /// For Again, Hard, Good and Easy, `elapsed` days after the last answer.
    pub fn next(&self, memory: Option<Memory>, elapsed: f64, retention: f64) -> Result<[Next; 4]> {
        let elapsed = elapsed.max(0.0) as f32;
        let states =
            self.0
                .next_states_with_elapsed_days(memory.map(to), retention as f32, elapsed)?;
        let next = |s: ItemState| Next {
            memory: from(s.memory),
            days: f64::from(s.interval).clamp(0.0, LONGEST),
        };
        Ok([
            next(states.again),
            next(states.hard),
            next(states.good),
            next(states.easy),
        ])
    }

    /// The chance of knowing a card now.
    pub fn recall(&self, memory: Memory, elapsed: f64) -> f64 {
        self.0
            .current_retrievability(to(memory), elapsed.max(0.0) as f32)
            .into()
    }

    pub fn days(&self, memory: Memory, retention: f64) -> f64 {
        let days = self.0.next_interval_for_state(to(memory), retention as f32);
        f64::from(days).clamp(0.0, LONGEST)
    }

    /// The best guess for a card without a history.
    pub fn guess(&self, days: f64) -> Result<Memory> {
        self.guess_with_ease(days, 2.5)
    }

    /// The best guess for an Anki card without a usable review history,
    /// using its SM-2 interval and ease factor (§6).
    pub fn guess_with_ease(&self, days: f64, ease: f64) -> Result<Memory> {
        let ease = if ease.is_finite() && ease > 0.0 {
            ease.clamp(1.3, 5.0) as f32
        } else {
            2.5
        };
        Ok(from(self.0.memory_state_from_sm2(
            ease,
            days.max(0.1) as f32,
            0.9,
        )?))
    }

    /// The chance of knowing the last answer of each of these histories.
    pub(crate) fn predict(&self, cards: &[CardReviews], of: &[CardPrefix]) -> Result<Vec<f32>> {
        if of.is_empty() {
            return Ok(vec![]);
        }
        let said = self
            .0
            .predict_retrievability_from_card_prefixes(cards, of, |_| true)?;
        Ok(said)
    }

    /// The memory from the whole history of a card. `None`: it is new.
    pub fn replay(&self, reviews: &[Review]) -> Result<Option<Memory>> {
        let (known, reviews) = history(reviews);
        if reviews.is_empty() {
            return Ok(None);
        }
        let start = match known {
            Some(days) => Some(self.0.memory_state_from_sm2(2.5, days, 0.9)?),
            None => None,
        };
        Ok(Some(from(
            self.0.memory_state(FSRSItem { reviews }, start)?,
        )))
    }
}

/// Whether an entry of the log says something about memory.
pub(crate) fn counts(r: &Review) -> bool {
    matches!(r.how, How::Learn | How::Review | How::Relearn) && (1..=4).contains(&r.rating)
}

/// The first answer to a new card. In a log from Anki there may be several:
/// not every version wrote down that a card was reset.
pub(crate) fn begins(r: &Review) -> bool {
    r.how == How::Learn && r.days_before == 0.0 && counts(r)
}

/// The answers since the card last started over, as FSRS wants them. If the
/// beginning is missing, as with some cards from Anki, also the interval the
/// card had by then.
fn history(reviews: &[Review]) -> (Option<f32>, Vec<FSRSReview>) {
    let start = reviews
        .iter()
        .rposition(|r| r.how == How::Reset || begins(r))
        .map_or(0, |i| if begins(&reviews[i]) { i } else { i + 1 });
    let mut known = None;
    let mut last = None;
    let mut out = vec![];
    for r in reviews[start..].iter().filter(|r| counts(r)) {
        let now = made_at(r.id);
        let days = match last {
            Some(last) => elapsed(last, now),
            None if r.days_before > 0.0 => {
                known = Some(r.days_before as f32);
                r.days_before
            }
            None => 0.0,
        };
        last = Some(now);
        out.push(FSRSReview {
            rating: r.rating.into(),
            delta_t: days as f32,
        });
    }
    (known, out)
}

/// Days between two moments. FSRS-7 wants parts of days too.
pub(crate) fn elapsed(from: i64, to: i64) -> f64 {
    (to - from).max(0) as f64 / DAY as f64
}

/// The model of each language, and the one of cards without a language.
pub struct Models(Vec<Model>);

impl Models {
    pub fn read(db: &Connection) -> Result<Self> {
        let langs = Lang::ALL.into_iter().map(Some).chain([None]);
        let model = |lang| Model::new(Params::read(db, lang)?.as_ref());
        Ok(Self(langs.map(model).collect::<Result<_>>()?))
    }
    pub fn of(&self, lang: Option<Lang>) -> &Model {
        &self.0[lang.map_or(Lang::COUNT, Lang::index)]
    }
}

//! Review medals: quiet milestones earned from studying, persisted in `review.db`
//! `meta`. Independent of `crates/progress` and `crates/stats`.

use crate::Result;
use crate::store::{Act, get};
use crate::study::Tally;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEY: &str = "review.medals";

/// A Review medal shown on the Finish screen (`done.png`) or in a medals list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Medal {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub day: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    /// True once historical milestones have been seeded so an existing
    /// collection doesn't announce old achievements all at once.
    seeded: bool,
    /// Map of medal id -> local day it was earned.
    earned: BTreeMap<String, i32>,
}

struct Def {
    id: &'static str,
    title: &'static str,
    detail: &'static str,
    kind: Kind,
    threshold: u64,
}

#[derive(Clone, Copy)]
enum Kind {
    FirstRound,
    Streak,
    BookWords,
    KnownWords,
    TotalReviews,
    CleanSweep,
}

const DEFS: &[Def] = &[
    Def {
        id: "first-round",
        title: "First round finished",
        detail: "Completed your first Review session",
        kind: Kind::FirstRound,
        threshold: 1,
    },
    Def {
        id: "streak-7",
        title: "7-day streak",
        detail: "Studied cards seven days running",
        kind: Kind::Streak,
        threshold: 7,
    },
    Def {
        id: "streak-30",
        title: "30-day streak",
        detail: "Studied cards thirty days running",
        kind: Kind::Streak,
        threshold: 30,
    },
    Def {
        id: "streak-100",
        title: "100-day streak",
        detail: "Studied cards a hundred days running",
        kind: Kind::Streak,
        threshold: 100,
    },
    Def {
        id: "streak-365",
        title: "365-day streak",
        detail: "Studied cards every day for a year",
        kind: Kind::Streak,
        threshold: 365,
    },
    Def {
        id: "book-words-100",
        title: "100 words from books",
        detail: "Learned 100 words mined from your books",
        kind: Kind::BookWords,
        threshold: 100,
    },
    Def {
        id: "book-words-500",
        title: "500 words from books",
        detail: "Learned 500 words mined from your books",
        kind: Kind::BookWords,
        threshold: 500,
    },
    Def {
        id: "book-words-1000",
        title: "1,000 words from books",
        detail: "Learned 1,000 words mined from your books",
        kind: Kind::BookWords,
        threshold: 1_000,
    },
    Def {
        id: "book-words-5000",
        title: "5,000 words from books",
        detail: "Learned 5,000 words mined from your books",
        kind: Kind::BookWords,
        threshold: 5_000,
    },
    Def {
        id: "known-100",
        title: "100 words known",
        detail: "100 cards graduated past their first day",
        kind: Kind::KnownWords,
        threshold: 100,
    },
    Def {
        id: "known-500",
        title: "500 words known",
        detail: "500 cards graduated past their first day",
        kind: Kind::KnownWords,
        threshold: 500,
    },
    Def {
        id: "known-1000",
        title: "1,000 words known",
        detail: "1,000 cards graduated past their first day",
        kind: Kind::KnownWords,
        threshold: 1_000,
    },
    Def {
        id: "known-5000",
        title: "5,000 words known",
        detail: "5,000 cards graduated past their first day",
        kind: Kind::KnownWords,
        threshold: 5_000,
    },
    Def {
        id: "reviews-1000",
        title: "1,000 reviews",
        detail: "Answered 1,000 flashcards",
        kind: Kind::TotalReviews,
        threshold: 1_000,
    },
    Def {
        id: "reviews-5000",
        title: "5,000 reviews",
        detail: "Answered 5,000 flashcards",
        kind: Kind::TotalReviews,
        threshold: 5_000,
    },
    Def {
        id: "reviews-10000",
        title: "10,000 reviews",
        detail: "Answered 10,000 flashcards",
        kind: Kind::TotalReviews,
        threshold: 10_000,
    },
    Def {
        id: "reviews-50000",
        title: "50,000 reviews",
        detail: "Answered 50,000 flashcards",
        kind: Kind::TotalReviews,
        threshold: 50_000,
    },
    Def {
        id: "clean-sweep",
        title: "Clean sweep",
        detail: "Remembered 20 or more cards in a row without missing one",
        kind: Kind::CleanSweep,
        threshold: 20,
    },
];

fn read_stored(db: &Connection) -> Result<Stored> {
    let raw = get(db, KEY)?;
    Ok(raw
        .and_then(|s| serde_json::from_str::<Stored>(&s).ok())
        .unwrap_or_default())
}

fn to_medal(def: &Def, day: i32) -> Medal {
    Medal {
        id: def.id.to_owned(),
        title: def.title.to_owned(),
        detail: def.detail.to_owned(),
        day,
    }
}

struct Metrics {
    total_reviews: u64,
    known_words: u64,
    book_words: u64,
}

fn query_metrics(db: &Connection) -> Result<Metrics> {
    let total_reviews: i64 = db.query_row(
        "SELECT COUNT(*) FROM reviews WHERE rating>0 AND how<4",
        [],
        |r| r.get(0),
    )?;
    let known_words: i64 = db.query_row(
        "SELECT COUNT(DISTINCT note) FROM cards WHERE paused=0 AND days>=1.0",
        [],
        |r| r.get(0),
    )?;
    let book_words: i64 = db.query_row(
        "SELECT COUNT(DISTINCT c.note)
         FROM cards c JOIN notes n ON n.id = c.note
         WHERE c.paused=0 AND c.days>=1.0 AND n.source IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    Ok(Metrics {
        total_reviews: total_reviews.max(0) as u64,
        known_words: known_words.max(0) as u64,
        book_words: book_words.max(0) as u64,
    })
}

/// Evaluates Review medals at the end of a study round and records any newly
/// unlocked medals. Returns ONLY medals earned during this round.
pub fn evaluate_after_round(
    act: &Act,
    today_day: i32,
    streak: u32,
    tally: Tally,
) -> Result<Vec<Medal>> {
    if tally.cards == 0 {
        return Ok(Vec::new());
    }
    let mut stored = read_stored(act)?;
    let metrics = query_metrics(act)?;

    // On the very first evaluation for an existing imported collection, quietly
    // record milestones that were ALREADY met *before* this round so we don't
    // flood the user with old history medals.
    if !stored.seeded {
        let prior_reviews = metrics
            .total_reviews
            .saturating_sub(u64::from(tally.answers));
        let prior_known = metrics.known_words.saturating_sub(u64::from(tally.known));
        let prior_book = metrics.book_words.saturating_sub(u64::from(tally.known));
        let prior_streak = streak.saturating_sub(1);
        for def in DEFS {
            let already = match def.kind {
                Kind::FirstRound => prior_reviews > 0,
                Kind::Streak => u64::from(prior_streak) >= def.threshold,
                Kind::BookWords => prior_book >= def.threshold,
                Kind::KnownWords => prior_known >= def.threshold,
                Kind::TotalReviews => prior_reviews >= def.threshold,
                Kind::CleanSweep => false,
            };
            if already {
                stored
                    .earned
                    .entry(def.id.to_owned())
                    .or_insert(today_day - 1);
            }
        }
        stored.seeded = true;
    }

    let mut newly_earned = Vec::new();
    for def in DEFS {
        if stored.earned.contains_key(def.id) {
            continue;
        }
        let hit = match def.kind {
            Kind::FirstRound => tally.cards > 0,
            Kind::Streak => u64::from(streak) >= def.threshold,
            Kind::BookWords => metrics.book_words >= def.threshold,
            Kind::KnownWords => metrics.known_words >= def.threshold,
            Kind::TotalReviews => metrics.total_reviews >= def.threshold,
            Kind::CleanSweep => {
                u64::from(tally.cards) >= def.threshold && tally.remembered == tally.cards
            }
        };
        if hit {
            stored.earned.insert(def.id.to_owned(), today_day);
            newly_earned.push(to_medal(def, today_day));
        }
    }

    act.set(KEY, &serde_json::to_string(&stored)?)?;
    Ok(newly_earned)
}

/// Lists all earned medals, newest first.
pub fn earned(db: &Connection) -> Result<Vec<Medal>> {
    let stored = read_stored(db)?;
    let mut out: Vec<Medal> = DEFS
        .iter()
        .filter_map(|def| stored.earned.get(def.id).map(|&day| to_medal(def, day)))
        .collect();
    out.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use tempfile::tempdir;

    #[test]
    fn first_round_and_clean_sweep_unlock_once() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("review.db")).unwrap();

        let tally = Tally {
            answers: 20,
            cards: 20,
            remembered: 20,
            took_ms: 120_000,
            known: 5,
        };
        let first = store
            .quietly(|act| evaluate_after_round(act, 20_000, 1, tally))
            .unwrap();
        let ids: Vec<&str> = first.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&"first-round"));
        assert!(ids.contains(&"clean-sweep"));

        // Second identical round should not re-announce already earned medals.
        let second = store
            .quietly(|act| evaluate_after_round(act, 20_000, 1, tally))
            .unwrap();
        assert!(second.is_empty());

        // Reaching 7-day streak announces only streak-7.
        let streak = store
            .quietly(|act| evaluate_after_round(act, 20_006, 7, tally))
            .unwrap();
        assert_eq!(streak.len(), 1);
        assert_eq!(streak[0].id, "streak-7");

        let all = earned(&store).unwrap();
        assert_eq!(all.len(), 3);
    }
}

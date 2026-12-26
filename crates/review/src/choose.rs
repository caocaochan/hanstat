//! "Choose cards": a round of other cards than those that wait today.

use crate::Result;
use crate::day::Today;
use crate::desk::Desk;
use crate::queue;
use crate::rules::Decks;
use crate::store::Source;
use crate::study::ahead;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Arc;

/// "Forgotten lately" goes back so many days, today included.
pub const LATELY: i32 = 7;

/// What there is to choose from.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Choices {
    pub day: i32,
    /// Answered with Again, the last one first.
    pub forgotten: Vec<i64>,
    /// Ids of books, with their cards; the book used last is first.
    pub books: Vec<(String, u32)>,
    /// Of the next day that has any.
    pub ahead: Vec<i64>,
    /// New cards that aren't part of today.
    pub new_left: u32,
    /// Milliseconds for a card.
    pub pace: Option<u32>,
}

impl Choices {
    /// Such as 3 for "about 3 minutes".
    pub fn minutes(&self, cards: u32) -> Option<u32> {
        let ms = u64::from(self.pace?) * u64::from(cards);
        Some((ms.div_ceil(60_000) as u32).max(1))
    }
}

pub fn choices(db: &Connection, today: &Today) -> Result<Choices> {
    let decks = Decks::read(db)?;
    let active = decks.active(None);
    let mut out = Choices {
        day: today.day,
        ahead: ahead(db, &decks, today)?,
        pace: queue::pace(db)?,
        ..Choices::default()
    };
    let mut q = db.prepare_cached(
        // The days first: the whole log is a hundred times as long.
        "SELECT c.id,c.deck FROM (SELECT card,max(id) last FROM reviews INDEXED BY review_day
          WHERE day BETWEEN ?1 AND ?2 AND how<4 AND rating=1 GROUP BY card) r
         JOIN cards c ON c.id=r.card WHERE c.paused=0 ORDER BY r.last DESC",
    )?;
    let mut rows = q.query([today.day + 1 - LATELY, today.day])?;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(1)?) {
            out.forgotten.push(r.get(0)?);
        }
    }
    let mut q = db.prepare_cached(
        "SELECT h.book,c.deck,c.id FROM heads h JOIN cards c ON c.note=h.note
         WHERE h.book IS NOT NULL AND c.paused=0",
    )?;
    let mut book_counts: std::collections::HashMap<String, (u32, i64)> =
        std::collections::HashMap::new();
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(1)?) {
            let book: String = r.get(0)?;
            let cid: i64 = r.get(2)?;
            let entry = book_counts.entry(book).or_insert((0, 0));
            entry.0 += 1;
            entry.1 = entry.1.max(cid);
        }
    }
    let mut books: Vec<(String, u32, i64)> = book_counts
        .into_iter()
        .map(|(b, (n, last))| (b, n, last))
        .collect();
    books.sort_unstable_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    out.books = books.into_iter().map(|(b, n, _)| (b, n)).collect();
    let mut q = db.prepare_cached(
        "SELECT deck,count(*) FROM cards WHERE paused=0 AND due_day IS NULL GROUP BY deck",
    )?;
    let mut rows = q.query([])?;
    let mut new = 0;
    while let Some(r) = rows.next()? {
        if active.contains(&r.get(0)?) {
            new += r.get::<_, u32>(1)?;
        }
    }
    let today_new = queue::overview(db, &decks, today)?.all.new;
    out.new_left = new.saturating_sub(today_new);
    Ok(out)
}

/// The cards from a book in the order of the text.
pub fn of_book(db: &Connection, book: &str) -> Result<Vec<i64>> {
    let decks = Decks::read(db)?;
    let active = decks.active(None);
    let mut q = db.prepare_cached(
        "SELECT c.id,c.deck,n.source FROM heads h JOIN cards c ON c.note=h.note JOIN notes n ON n.id=h.note
         WHERE h.book=?1 AND c.paused=0",
    )?;
    let mut rows = q.query([book])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        if !active.contains(&r.get(1)?) {
            continue;
        }
        let source: Option<Source> = r
            .get_ref(2)?
            .as_str_or_null()?
            .and_then(|s| serde_json::from_str(s).ok());
        let place = source.map(|s| (s.chapter, s.offset));
        out.push((place, r.get::<_, i64>(0)?));
    }
    out.sort_unstable();
    Ok(out.into_iter().map(|c| c.1).collect())
}

impl Desk {
    pub fn choices(self: &Arc<Self>) -> Result<Choices> {
        let desk = self.clone();
        self.read(move |db| {
            let today = desk.today(&crate::rules::Rules::read(db)?);
            choices(db, &today)
        })
    }

    pub fn of_book(&self, book: String) -> Result<Vec<i64>> {
        self.read(move |db| of_book(db, &book))
    }
}

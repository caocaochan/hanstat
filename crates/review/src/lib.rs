//! What the desktop app and Android share about flashcards ("Review",
//! `docs/review-plan.md`).
//!
//! - [`store`] is `review.db`: decks, note types, notes, cards and the review
//!   log. The log is the truth, a card's memory can be rebuilt from it.
//! - [`options`] are what the user sets about a deck, with its effect.
//! - [`day`] says when a day begins, [`rules`] what the user set, [`memory`]
//!   asks FSRS-7. [`schedule`] turns an answer into the next date, [`queue`]
//!   puts the cards of a day in order, and [`fit`] fits FSRS-7 to the user.
//! - [`desk`] holds the open cards for an app, [`study`] is a round of studying,
//!   and [`today`] what the start page shows.
//! - [`browse`] is the list of all cards, [`statistics`] the page of that
//!   name, [`choose`] offers other rounds, and [`catchup`] helps after a break.
//! - [`anki`] reads and writes the files of Anki, [`table`] reads CSV and TSV,
//!   and [`bring`] is an import as the user goes through it.
//! - [`card`] turns a note into what its card shows, for both apps to draw.
//! - [`own`] are the card types 夜读 makes, [`make`] writes new cards and
//!   [`edit`] changes the fields of any.
//! - [`undo`] keeps the last actions. Triggers write down what a row was
//!   before, so nothing that goes through [`Store::act`] can be forgotten.
//! - [`search`] turns fields into plain text and finds notes.
//! - [`media`] keeps pictures and sounds, each once, named by its content.
//! - [`backup`] copies the database while it is in use.
//! - [`sample`] makes up a collection of any size for tests and measuring.
//!
//! Nothing here opens a file until [`Store::open`] is called: with the
//! feature off there is no database.

pub mod about;
pub mod anki;
pub mod backup;
pub mod bring;
pub mod browse;
pub mod card;
pub mod catchup;
pub mod choose;
pub mod controls;
pub mod day;
pub mod desk;
pub mod edit;
pub mod fit;
pub mod fresh;
pub mod known;
pub mod make;
pub mod medals;
pub mod media;
pub mod memory;
pub mod options;
pub mod own;
pub mod prepare;
pub mod queue;
pub mod rules;
pub mod sample;
pub mod schedule;
pub mod search;
pub mod statistics;
pub mod storage;
pub mod store;
pub mod strokes;
pub mod study;
pub mod sync;
pub mod table;
pub mod today;
pub mod typography;
pub mod undo;

#[cfg(test)]
mod anki_tests;
#[cfg(test)]
mod bring_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod learning_tests;
#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod study_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;

pub use store::Store;

/// What went wrong. [`std::fmt::Display`] is for the user.
#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    /// The file is not a database, or a damaged one.
    Damaged,
    /// The user stopped it. Nothing has changed.
    Cancelled,
    Said(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sql(e) => write!(f, "The cards could not be read or saved: {e}"),
            Self::Io(e) => write!(f, "A file of your cards could not be read or saved: {e}"),
            Self::Json(e) => write!(f, "A card has unreadable data: {e}"),
            Self::Damaged => f.write_str("The file with your cards is damaged."),
            Self::Cancelled => f.write_str("Stopped."),
            Self::Said(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        match e.sqlite_error_code() {
            Some(DatabaseCorrupt | NotADatabase) => Self::Damaged,
            _ => Self::Sql(e),
        }
    }
}
impl From<rusqlite::types::FromSqlError> for Error {
    fn from(e: rusqlite::types::FromSqlError) -> Self {
        Self::Sql(e.into())
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}
pub(crate) fn said<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Said(s.into()))
}

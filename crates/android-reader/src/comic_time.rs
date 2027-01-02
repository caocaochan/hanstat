//! Reading time in comics, kept by the clock both apps share.

use crate::{ReaderError, comics::lang};
use hanstat_comics::sitting::{Clock, Now, Open, Seen, Session, book_id};
use std::sync::{Arc, Mutex, MutexGuard};

/// A text on the screen, and the page or chapter it is in.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicOpenText {
    pub part: String,
    pub text: String,
}

/// The comic on the screen.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicOpen {
    /// A file's id, `bilibili:24442` or `web:example.org`.
    pub comic: String,
    pub title: String,
    /// Changes with everything the reader does.
    pub place: String,
    pub texts: Vec<ComicOpenText>,
    pub language: String,
    /// Something else is open over the comic.
    pub away: bool,
}

/// A session to be stored in place of the one with the same id.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicSession {
    pub id: String,
    pub book: String,
    pub title: String,
    pub language: String,
    pub started: i64,
    pub ended: i64,
    pub ms: i64,
    pub chars: i64,
}

impl From<Session> for ComicSession {
    fn from(s: Session) -> Self {
        Self {
            id: s.id,
            book: s.book,
            title: s.title,
            language: s.lang.tag().to_owned(),
            started: s.started as i64,
            ended: s.ended as i64,
            ms: s.ms as i64,
            chars: s.chars as i64,
        }
    }
}

/// Whether reading time is a comic's.
#[uniffi::export]
pub fn is_comic_id(book: &str) -> bool {
    hanstat_stats::stats::is_comic(book)
}

#[derive(Default, uniffi::Object)]
pub struct ComicClock(Mutex<Clock>);

impl ComicClock {
    fn clock(&self) -> MutexGuard<'_, Clock> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl ComicClock {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Clock::new_foreground())))
    }

    /// To be called once a second, with `None` when no comic is open.
    /// Returns what is to be stored now.
    pub fn tick(
        &self,
        open: Option<ComicOpen>,
        now_ms: i64,
        day: i32,
        idle_mins: u32,
        auto_start: bool,
    ) -> Result<Vec<ComicSession>, ReaderError> {
        let now = Now {
            ms: now_ms.max(0) as u64,
            day,
            idle_mins,
            auto_start,
        };
        let open = match &open {
            None => None,
            Some(o) => Some(Open {
                book: book_id(&o.comic),
                title: o.title.clone(),
                seen: Seen {
                    place: o.place.clone(),
                    texts: o
                        .texts
                        .iter()
                        .map(|t| (t.part.clone(), t.text.as_str()))
                        .collect(),
                    lang: lang(&o.language)?,
                    away: o.away,
                },
            }),
        };
        let done = self.clock().tick(open, now);
        Ok(done.into_iter().map(Into::into).collect())
    }

    pub fn toggle(&self, now_ms: i64) {
        self.clock().toggle(now_ms.max(0) as u64);
    }

    pub fn running(&self) -> bool {
        self.clock().running()
    }

    pub fn summary(&self) -> String {
        self.clock().summary()
    }

    pub fn last_counted(&self) -> bool {
        self.clock().last_counted()
    }

    pub fn last_taken_back_ms(&self) -> u64 {
        self.clock().last_taken_back_ms()
    }
}

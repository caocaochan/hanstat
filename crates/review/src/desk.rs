//! The open cards of an app. One thread writes, in order, and one reads: the
//! screens never wait for the disk, and studying goes on during an import.

use crate::bring::Run;
use crate::day::Today;
use crate::edit::{Draft, Written};
use crate::fresh::{FreshSentence, SentenceFinder};
use crate::known::{self, ProgressSnapshot, WordStatus};
use crate::prepare::{self, BookOrder, ExistingCard, PrepareNewItem, PreparedResult};
use crate::rules::{Decks, Rules};
use crate::store::now_ms;
use crate::today::{self, Summary};
use crate::{Result, Store, backup, fit, make, media, said};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Duration;

type Job<T> = Box<dyn FnOnce(&mut T) + Send>;
/// Minutes the local time is ahead of UTC at a moment.
pub type Offset = Arc<dyn Fn(i64) -> i32 + Send + Sync>;

/// Where an app keeps its cards.
#[derive(Clone, Debug)]
pub struct Places {
    pub cards: PathBuf,
    pub media: PathBuf,
    pub backups: PathBuf,
    /// For what is being imported. Nothing here is kept.
    pub work: PathBuf,
}

impl Places {
    /// In the app's folder for data.
    pub fn within(folder: &Path) -> Self {
        Self {
            cards: folder.join("review.db"),
            media: folder.join("review-media"),
            backups: folder.join("review-backups"),
            work: folder.join("review-work"),
        }
    }
}

pub struct Desk {
    pub places: Places,
    offset: Offset,
    write: Sender<Job<Store>>,
    read: Sender<Job<Connection>>,
    /// Rounds being studied. Slow work waits for their end.
    pub(crate) studying: AtomicUsize,
    tending: AtomicBool,
    pub(crate) bringing: Mutex<Option<Arc<Run>>>,
    /// Word priority from the book being read, per language (`Order::Book`).
    book_orders: Mutex<HashMap<Lang, Arc<BookOrder>>>,
    /// Fresh-sentence finder over already-read chapters of the user's books.
    sentence_finder: Mutex<Option<SentenceFinder>>,
}

/// Runs jobs with `with` until the desk is gone and all are done.
fn worker<T: Send + 'static>(name: &str, mut with: T) -> Result<Sender<Job<T>>> {
    let (tx, rx) = channel::<Job<T>>();
    thread::Builder::new().name(name.into()).spawn(move || {
        for job in rx {
            job(&mut with);
        }
    })?;
    Ok(tx)
}

impl Desk {
    /// Opens or creates the cards. Not on the UI thread.
    pub fn open(places: Places, offset: Offset) -> Result<Arc<Self>> {
        if let Some(folder) = places.cards.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let store = Store::open(&places.cards)?;
        let reader = Store::reader(&places.cards)?;
        Ok(Arc::new(Self {
            write: worker("review-write", store)?,
            read: worker("review-read", reader)?,
            places,
            offset,
            studying: AtomicUsize::new(0),
            tending: AtomicBool::new(false),
            bringing: Mutex::new(None),
            book_orders: Mutex::new(HashMap::new()),
            sentence_finder: Mutex::new(None),
        }))
    }

    /// Writes when it is its turn.
    pub fn write_later(&self, f: impl FnOnce(&mut Store) + Send + 'static) {
        // The worker ends only with the desk.
        let _ = self.write.send(Box::new(f));
    }

    /// Reads soon, whether everything is written or not.
    pub fn read_later(&self, f: impl FnOnce(&Connection) + Send + 'static) {
        let _ = self.read.send(Box::new(|db| f(db)));
    }

    /// Writes and waits for it.
    pub fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = sync_channel(1);
        self.write_later(move |s| {
            let _ = tx.send(f(s));
        });
        rx.recv().unwrap_or_else(|_| said("The cards are closed."))
    }

    /// Reads after everything that was to be written so far. Waits for it.
    pub fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.flush();
        let (tx, rx) = sync_channel(1);
        self.read_later(move |db| {
            let _ = tx.send(f(db));
        });
        rx.recv().unwrap_or_else(|_| said("The cards are closed."))
    }

    /// Waits until everything is saved. Before the app closes.
    pub fn flush(&self) {
        let (tx, rx) = sync_channel(1);
        self.write_later(move |_| {
            let _ = tx.send(());
        });
        let _ = rx.recv();
    }

    pub(crate) fn offset(&self) -> Offset {
        self.offset.clone()
    }

    /// The present day with the user's rules.
    pub fn today(&self, rules: &Rules) -> Today {
        self.today_at(now_ms(), rules)
    }
    pub(crate) fn today_at(&self, now: i64, rules: &Rules) -> Today {
        let offset = self.offset.clone();
        Today::new(now, rules.day_starts, move |ms| offset(ms))
    }

    /// Saves the rules. When `day_starts` changed, re-buckets `reviews.day`
    /// using the desk's timezone offset and clears cached daily counts.
    pub fn set_rules(&self, rules: Rules) -> Result<()> {
        let offset = self.offset();
        self.write(move |s| {
            s.quietly(|act| {
                let prev = Rules::read(act)?.day_starts;
                rules.save(act)?;
                if rules.day_starts != prev {
                    today::rebucket_reviews(act, rules.day_starts, |ms| offset(ms))?;
                }
                Ok(())
            })
        })
    }

    /// Re-buckets `reviews.day` for the current `day_starts` if flagged by sync.
    pub(crate) fn rebucket_now(&self) -> Result<()> {
        let offset = self.offset();
        self.write(move |s| {
            s.quietly(|act| {
                if today::needs_rebucket(act)? {
                    let starts = Rules::read(act)?.day_starts;
                    today::rebucket_reviews(act, starts, |ms| offset(ms))?;
                }
                Ok(())
            })
        })
    }

    /// The start page, and when the day it shows ends.
    pub fn start_page(self: &Arc<Self>) -> Result<(Summary, i64)> {
        let desk = self.clone();
        let (summary, end, needs) = self.read(move |db| {
            if today::needs_rebucket(db)? {
                return Ok((None, 0, true));
            }
            let decks = Decks::read(db)?;
            let today = desk.today(&decks.rules);
            Ok((Some(today::read(db, &decks, &today)?), today.end, false))
        })?;
        if let Some(summary) = summary
            && !needs
        {
            return Ok((summary, end));
        }
        self.rebucket_now()?;
        let desk = self.clone();
        self.read(move |db| {
            let decks = Decks::read(db)?;
            let today = desk.today(&decks.rules);
            Ok((today::read(db, &decks, &today)?, today.end))
        })
    }

    /// Stores a picture or a sound for a card, see [`media::take`]. Slow.
    pub fn take(&self, name: Option<&str>, bytes: Vec<u8>) -> Result<(String, media::Stored)> {
        let taken = media::take(&self.places.media, name, bytes)?;
        // Known at once, so that it is found if no card ever uses it.
        let stored = taken.1.clone();
        self.write_later(move |s| {
            let _ = s.quietly(|act| media::add(act, &stored));
        });
        Ok(taken)
    }

    /// The same for a file.
    pub fn take_file(&self, name: Option<&str>, path: &Path) -> Result<(String, media::Stored)> {
        // Before it is read: a film may be larger than the memory.
        if std::fs::metadata(path)?.len() > media::LARGEST {
            let name = name.unwrap_or("This file");
            return said(format!("{name} is too large. A card takes up to 50 MB."));
        }
        self.take(name, std::fs::read(path)?)
    }

    /// The fields of a note, to be changed.
    pub fn draft(&self, note: i64) -> Result<Draft> {
        let media = self.places.media.clone();
        self.read(move |db| Draft::open(db, &media, note))
    }

    /// Whether a changed card can be saved like this.
    pub fn check(&self, draft: Draft) -> Result<()> {
        self.read(move |db| draft.check(db))
    }

    /// Adds the card of a new draft.
    pub fn add(&self, draft: Draft) -> Result<Written> {
        self.write(move |s| s.act("Add card", |act| make::add(act, &draft)))
    }

    /// Adds multiple drafts in one atomic, undoable step (e.g. popup `+` with multiple card types).
    pub fn add_many(&self, drafts: Vec<Draft>) -> Result<Vec<Written>> {
        let label = if drafts.len() == 1 {
            "Add card"
        } else {
            "Add cards"
        };
        self.write(move |s| {
            s.act(label, |act| {
                let mut out = Vec::with_capacity(drafts.len());
                for draft in &drafts {
                    out.push(make::add(act, draft)?);
                }
                Ok(out)
            })
        })
    }

    /// Saves the draft of a card that isn't being studied.
    pub fn save(&self, draft: Draft) -> Result<Written> {
        self.write(move |s| s.act("Edit card", |act| draft.write(act)))
    }

    /// Takes a new card back.
    pub fn take_back(&self, note: i64) -> Result<()> {
        self.write(move |s| s.act("Remove card", |act| make::take_back(act, note)))
    }

    /// Takes back multiple notes added together (e.g. popup `+` undo).
    pub fn take_back_many(&self, notes: Vec<i64>) -> Result<()> {
        let label = if notes.len() == 1 {
            "Remove card"
        } else {
            "Remove cards"
        };
        self.write(move |s| {
            s.act(label, |act| {
                for note in notes {
                    make::take_back(act, note)?;
                }
                Ok(())
            })
        })
    }

    /// Notes about a word.
    pub fn with_word(&self, lang: Option<Lang>, words: Vec<String>) -> Result<Vec<i64>> {
        self.read(move |db| {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            make::with_word(db, lang, &words)
        })
    }

    /// Sets or clears the current book's word priority for `Order::Book`.
    pub fn set_book_order(&self, lang: Lang, order: Option<BookOrder>) {
        let mut map = self
            .book_orders
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match order {
            Some(o) => {
                map.insert(lang, Arc::new(o));
            }
            None => {
                map.remove(&lang);
            }
        }
    }

    pub(crate) fn book_orders(&self) -> HashMap<Lang, Arc<BookOrder>> {
        self.book_orders
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Registers a finder for fresh sentences from parts of books already read.
    pub fn set_sentence_finder(&self, finder: Option<SentenceFinder>) {
        *self
            .sentence_finder
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = finder;
    }

    pub fn find_fresh_sentences(
        &self,
        lang: Lang,
        word: &str,
        current_sentence: &str,
        limit: usize,
    ) -> Vec<FreshSentence> {
        let finder = self
            .sentence_finder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match finder {
            Some(f) if limit > 0 && !word.trim().is_empty() => {
                f(lang, word, current_sentence, limit)
            }
            _ => vec![],
        }
    }

    /// Known words from all `known == true` decks.
    pub fn known_words(
        &self,
        mature_by_stability: bool,
        mature_days: f64,
        include_paused: bool,
    ) -> Result<Vec<WordStatus>> {
        self.read(move |db| {
            let decks = Decks::read(db)?;
            known::known_words(db, &decks, mature_by_stability, mature_days, include_paused)
        })
    }

    /// Exports one language's cards and reviews for Progress.
    pub fn export_progress(
        self: &Arc<Self>,
        lang: Lang,
        mature_by_stability: bool,
        mature_days: f64,
        include_paused: bool,
        fold_zh: bool,
    ) -> Result<ProgressSnapshot> {
        let desk = self.clone();
        self.read(move |db| {
            let decks = Decks::read(db)?;
            let today = desk.today(&decks.rules);
            known::export_progress(
                db,
                &decks,
                lang,
                &today,
                mature_by_stability,
                mature_days,
                include_paused,
                fold_zh,
            )
        })
    }

    /// Checks which candidate chapter words already have a 夜读 card.
    pub fn match_existing_cards(
        &self,
        lang: Lang,
        words: Vec<String>,
        fold_zh: bool,
    ) -> Result<HashMap<String, ExistingCard>> {
        self.read(move |db| prepare::match_existing_cards(db, lang, &words, fold_zh))
    }

    /// Pulls existing new cards forward and creates new cards for Chapter preparation.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_chapter(
        &self,
        deck: Option<i64>,
        lang: Lang,
        book_id: String,
        book_title: String,
        chapter: u32,
        new_items: Vec<PrepareNewItem>,
        pull_forward: Vec<i64>,
    ) -> Result<PreparedResult> {
        let media = self.places.media.clone();
        self.write(move |s| {
            s.act("Prepare chapter", |act| {
                prepare::commit_prepare(
                    act,
                    &media,
                    deck,
                    lang,
                    &book_id,
                    &book_title,
                    chapter,
                    &new_items,
                    &pull_forward,
                )
            })
        })
    }

    /// What was done on a day, or comes on it.
    pub fn day(self: &Arc<Self>, day: i32) -> Result<today::Day> {
        let desk = self.clone();
        self.read(move |db| today::day(db, day, &desk.today(&Rules::read(db)?)))
    }

    /// Counts unused media files on disk.
    pub fn find_unused_media(&self) -> Result<crate::storage::UnusedMedia> {
        self.read(crate::storage::find_unused_media)
    }

    /// Lists all earned Review medals, newest first.
    pub fn medals(&self) -> Result<Vec<crate::medals::Medal>> {
        self.read(crate::medals::earned)
    }

    /// Removes unused media files from disk and the database.
    pub fn remove_unused_media(&self) -> Result<crate::storage::UnusedMedia> {
        let dir = self.places.media.clone();
        self.write(move |s| crate::storage::remove_unused_media(s, &dir))
    }

    /// Writes a compressed copy of `review.db` to `to` (for `.yedubak` export).
    pub fn export_backup_zst(&self, to: PathBuf) -> Result<()> {
        self.read(move |db| backup::write_zst(db, &to))
    }

    /// Merges a `.db` or `.db.zst` backup into the live store (keeps pre-restore backup first).
    pub fn merge_backup(&self, from: PathBuf) -> Result<crate::sync::MergeStats> {
        let backups = self.places.backups.clone();
        let work = self.places.work.clone();
        self.write(move |s| {
            std::fs::create_dir_all(&work)?;
            let _ = backup::keep(s, &backups, "restore");
            backup::with_opened(&from, &work, |other| crate::sync::merge_from_db(s, other))
        })
    }

    /// Atomically replaces the live store with a `.db` or `.db.zst` backup.
    pub fn restore_backup(&self, from: PathBuf) -> Result<backup::Contents> {
        let backups = self.places.backups.clone();
        self.write(move |s| s.restore(&from, &backups))
    }

    /// A copy of the cards each day, and FSRS-7 fitted to the user each week.
    /// In the background, after opening and after studying.
    pub fn tend(self: &Arc<Self>) {
        if self.tending.swap(true, SeqCst) {
            return;
        }
        let desk = Arc::downgrade(self);
        let cards = self.places.cards.clone();
        let backups = self.places.backups.clone();
        let started = thread::Builder::new()
            .name("review-care".into())
            .spawn(move || {
                // What fails here is tried again the next time.
                let _ = tend(&desk, &cards, &backups);
                if let Some(desk) = desk.upgrade() {
                    desk.tending.store(false, SeqCst);
                }
            });
        if started.is_err() {
            self.tending.store(false, SeqCst);
        }
    }
}

/// The desk, once nobody is studying. `None`: it is closed.
fn quiet(desk: &Weak<Desk>) -> Option<Arc<Desk>> {
    loop {
        let open = desk.upgrade()?;
        if open.studying.load(SeqCst) == 0 {
            return Some(open);
        }
        drop(open);
        thread::sleep(Duration::from_millis(500));
    }
}

fn tend(desk: &Weak<Desk>, cards: &Path, backups: &Path) -> Result<()> {
    let db = Store::reader(cards)?;
    let empty = !db.prepare("SELECT 1 FROM cards LIMIT 1")?.exists([])?;
    if empty {
        return Ok(());
    }
    backup::daily(&db, backups)?;
    let Some(open) = quiet(desk) else {
        return Ok(());
    };
    if today::needs_rebucket(&db)? {
        open.rebucket_now()?;
    }
    let today = open.today(&Rules::read(&db)?);
    open.write(move |s| s.write(|act| crate::today::keep_count(act, &today)))?;
    drop(open);
    let now = now_ms();
    if fit::is_time(&db, now)? {
        let fitted = fit::fit(&db, now)?;
        let Some(open) = quiet(desk) else {
            return Ok(());
        };
        open.write(move |s| fit::save(s, &fitted, now))?;
    }
    while let Some(mut work) = fit::Recalculation::pending(&db)? {
        let mut more = true;
        while more {
            let Some(open) = quiet(desk) else {
                return Ok(());
            };
            (work, more) = open.write(move |s| {
                let more = work.step(s)?;
                Ok((work, more))
            })?;
        }
    }
    Ok(())
}

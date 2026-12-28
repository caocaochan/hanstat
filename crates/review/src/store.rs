//! `review.db` and what is in it. Reading works on any connection; writing
//! goes through [`Store::act`] (can be undone) or [`Store::quietly`] (import
//! and sync), each one transaction.

use crate::{Error, Result, said, search, undo};
use hanstat_reading_core::lang::Lang;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MIGRATIONS: [&str; 3] = [
    include_str!("schema.sql"),
    include_str!("schema2.sql"),
    include_str!("schema3.sql"),
];
/// `PRAGMA application_id`: "YDRV".
const APP: i32 = 0x5944_5256;
/// Bits of an id below its milliseconds.
const LOW: u32 = 20;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// An id made now. The low part counts up from a random start, so ids of one
/// millisecond differ here, and those of two devices practically always.
pub fn new_id() -> i64 {
    id_at(now_ms())
}

pub fn id_at(ms: i64) -> i64 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| NEXT.store(getrandom::u32().unwrap_or(1), Ordering::Relaxed));
    // Zero marks ids from Anki.
    let low = NEXT.fetch_add(1, Ordering::Relaxed) % ((1 << LOW) - 1) + 1;
    (ms << LOW) | i64::from(low)
}

/// The id here of something with this id in Anki, if it is one: milliseconds.
pub fn anki_id(id: i64) -> Option<i64> {
    (0..1 << (63 - LOW)).contains(&id).then_some(id << LOW)
}

/// When something was made.
pub fn made_at(id: i64) -> i64 {
    id >> LOW
}

/// What a field holds, whatever it is called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Word,
    Reading,
    Furigana,
    Meaning,
    Sentence,
    SentenceReading,
    Translation,
    Picture,
    WordAudio,
    SentenceAudio,
    Pitch,
    Frequency,
    Glossary,
    Notes,
    Hint,
    /// Chooses how the card asks, such as Lapis' `IsSentenceCard`.
    Mode,
    Hidden,
    /// Shown as it is. Also a role of a newer 夜读.
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub id: i64,
    pub parent: Option<i64>,
    pub name: String,
    pub lang: Option<Lang>,
    /// Only what differs from the default.
    pub options: serde_json::Map<String, Value>,
    pub place: i64,
    pub paused: bool,
    /// When each part changed last, for joining two devices.
    pub times: BTreeMap<String, i64>,
    pub changed: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub question: String,
    pub answer: String,
}

/// How the cards of a note type are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// By the roles, which the user has checked.
    Fields,
    /// In the order of the deck's own template.
    Template,
    /// 夜读 chooses. Also a choice of a newer 夜读.
    #[default]
    #[serde(other)]
    Auto,
}

/// A note type.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub id: i64,
    pub name: String,
    pub cloze: bool,
    pub fields: Vec<String>,
    /// One for each field.
    pub roles: Vec<Role>,
    pub templates: Vec<Template>,
    pub css: String,
    pub look: Look,
    /// Anki's other settings of it, only for export.
    pub original: Value,
    pub changed: i64,
}

/// Where in a book a note comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub book: String,
    pub chapter: u32,
    pub offset: u64,
    /// To find the place again if the text has moved.
    pub sentence: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i64,
    pub guid: String,
    pub kind: i64,
    pub lang: Option<Lang>,
    /// HTML, as in Anki.
    pub fields: Vec<String>,
    pub tags: Vec<String>,
    /// Name in the fields -> hash in [`crate::media`]. Two decks may use one
    /// name for different files.
    pub media: BTreeMap<String, String>,
    pub source: Option<Source>,
    /// The last change in Anki that is known here, in seconds, and when it
    /// was taken over.
    pub imported: Option<i64>,
    pub taken: Option<i64>,
    pub times: BTreeMap<String, i64>,
    pub changed: i64,
}

impl Note {
    pub fn new(kind: i64, lang: Option<Lang>, fields: Vec<String>) -> Self {
        let id = new_id();
        Self {
            id,
            guid: format!("yedu-{id:x}"),
            kind,
            lang,
            fields,
            tags: vec![],
            media: BTreeMap::new(),
            source: None,
            imported: None,
            taken: None,
            times: BTreeMap::new(),
            changed: made_at(id),
        }
    }
}

/// What FSRS-7 remembers about a card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub stability: f64,
    pub difficulty: f64,
    pub stability_fast: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: i64,
    pub note: i64,
    /// The template, or the number of the cloze less one.
    pub ord: u32,
    pub deck: i64,
    /// Order of new cards.
    pub place: i64,
    /// Local day number, `None` for a new card.
    pub due_day: Option<i32>,
    /// Milliseconds: comes again on the due day itself.
    pub due_at: Option<i64>,
    pub last_at: Option<i64>,
    /// The interval in days.
    pub days: f64,
    pub memory: Option<Memory>,
    pub reps: u32,
    pub lapses: u32,
    pub paused: bool,
    /// Not shown before this day.
    pub hidden: Option<i32>,
    pub flag: u8,
    pub changed: i64,
    pub phase: Phase,
}

/// Where a card is in being learned, with the step it is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Past the steps, or still new.
    #[default]
    Review,
    Learning(u8),
    Relearning(u8),
}

impl Phase {
    pub(crate) fn read(n: i64) -> Self {
        let step = (n.unsigned_abs().clamp(1, 100) - 1) as u8;
        match n {
            0 => Self::Review,
            1.. => Self::Learning(step),
            _ => Self::Relearning(step),
        }
    }
    pub(crate) fn number(self) -> i64 {
        match self {
            Self::Review => 0,
            Self::Learning(step) => i64::from(step) + 1,
            Self::Relearning(step) => -i64::from(step) - 1,
        }
    }
}

impl Card {
    pub fn new(note: i64, ord: u32, deck: i64) -> Self {
        let id = new_id();
        Self {
            id,
            note,
            ord,
            deck,
            place: id,
            due_day: None,
            due_at: None,
            last_at: None,
            days: 0.0,
            memory: None,
            reps: 0,
            lapses: 0,
            paused: false,
            hidden: None,
            flag: 0,
            changed: made_at(id),
            phase: Phase::Review,
        }
    }
}

/// Why there is an entry in the review log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum How {
    /// The first answer to a new card, or one on the same day.
    Learn = 0,
    Review = 1,
    /// After it was forgotten.
    Relearn = 2,
    /// Practice that changes no dates.
    Practice = 3,
    /// A date set by hand. Not an answer.
    Manual = 4,
    /// The card started over. Not an answer.
    Reset = 5,
}

impl How {
    pub(crate) fn read(n: u8) -> Self {
        [
            Self::Learn,
            Self::Review,
            Self::Relearn,
            Self::Practice,
            Self::Manual,
            Self::Reset,
        ]
        .into_iter()
        .find(|h| *h as u8 == n)
        // From a newer 夜读: nothing that is counted as an answer.
        .unwrap_or(Self::Manual)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    /// Holds the time of the answer, see [`made_at`].
    pub id: i64,
    pub card: i64,
    /// The local day it counted for, as it was then.
    pub day: i32,
    pub how: How,
    /// 1 Again, 2 Hard, 3 Good, 4 Easy; 0 if it wasn't an answer.
    pub rating: u8,
    pub took_ms: u32,
    pub days_before: f64,
    pub days_after: f64,
    /// The day that was chosen. Never calculated again on another device:
    /// processors differ in the last digits.
    pub due_day: Option<i32>,
}

/// FSRS-7's 34 numbers for one language.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// `None`: cards without a language.
    pub lang: Option<Lang>,
    pub weights: Vec<f32>,
    pub fitted: i64,
    pub reviews: u32,
    /// How far predictions were off with the old and with these numbers.
    pub before: f64,
    pub after: f64,
}

fn json<T: DeserializeOwned>(r: &Row, column: &str) -> rusqlite::Result<T> {
    let i = r.as_ref().column_index(column)?;
    let text = r.get_ref(i)?.as_str()?;
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(crate) fn lang(r: &Row) -> rusqlite::Result<Option<Lang>> {
    Ok(r.get::<_, Option<String>>("lang")?
        .and_then(|l| Lang::from_code(&l)))
}

fn all<T>(
    db: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    f: fn(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(db
        .prepare_cached(sql)?
        .query_map(p, f)?
        .collect::<rusqlite::Result<_>>()?)
}

impl Deck {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            parent: r.get("parent")?,
            name: r.get("name")?,
            lang: lang(r)?,
            options: json(r, "options")?,
            place: r.get("place")?,
            paused: r.get("paused")?,
            times: json(r, "times")?,
            changed: r.get("changed")?,
        })
    }
    pub fn read(db: &Connection, id: i64) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM decks WHERE id=?1")?;
        Ok(q.query_row([id], Self::row).optional()?)
    }
    /// In the user's order; a deck may come before the one it is in.
    pub fn all(db: &Connection) -> Result<Vec<Self>> {
        all(
            db,
            "SELECT * FROM decks ORDER BY place,name,id",
            [],
            Self::row,
        )
    }
    /// It and all decks inside it.
    pub fn within(db: &Connection, id: i64) -> Result<Vec<i64>> {
        let sql = "WITH RECURSIVE d(id) AS (SELECT ?1 UNION SELECT k.id FROM decks k JOIN d ON k.parent=d.id)
                   SELECT id FROM d";
        all(db, sql, [id], |r| r.get(0))
    }
    pub(crate) fn parts(&self) -> BTreeMap<String, Value> {
        let mut p: BTreeMap<_, _> = self
            .options
            .iter()
            .map(|(k, v)| (format!("options.{k}"), v.clone()))
            .collect();
        p.insert("name".into(), self.name.clone().into());
        p.insert("parent".into(), self.parent.into());
        p.insert("lang".into(), self.lang.map(Lang::tag).into());
        p.insert("place".into(), self.place.into());
        p.insert("paused".into(), self.paused.into());
        p
    }
}

impl Kind {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            name: r.get("name")?,
            cloze: r.get("cloze")?,
            fields: json(r, "fields")?,
            roles: json(r, "roles")?,
            templates: json(r, "templates")?,
            css: r.get("css")?,
            look: json(r, "look")?,
            original: json(r, "original")?,
            changed: r.get("changed")?,
        })
    }
    pub fn read(db: &Connection, id: i64) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM kinds WHERE id=?1")?;
        Ok(q.query_row([id], Self::row).optional()?)
    }
    pub fn all(db: &Connection) -> Result<Vec<Self>> {
        all(db, "SELECT * FROM kinds ORDER BY name,id", [], Self::row)
    }
}

impl Note {
    fn row(r: &Row) -> rusqlite::Result<Self> {
        let source = match r.get_ref("source")? {
            rusqlite::types::ValueRef::Null => None,
            _ => Some(json(r, "source")?),
        };
        let tags: String = r.get("tags")?;
        Ok(Self {
            id: r.get("id")?,
            guid: r.get("guid")?,
            kind: r.get("kind")?,
            lang: lang(r)?,
            fields: json(r, "fields")?,
            tags: tags.split_whitespace().map(str::to_owned).collect(),
            media: json(r, "media")?,
            source,
            imported: r.get("imported")?,
            taken: r.get("taken")?,
            times: json(r, "times")?,
            changed: r.get("changed")?,
        })
    }
    pub fn read(db: &Connection, id: i64) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM notes WHERE id=?1")?;
        Ok(q.query_row([id], Self::row).optional()?)
    }
    pub fn by_guid(db: &Connection, guid: &str) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM notes WHERE guid=?1")?;
        Ok(q.query_row([guid], Self::row).optional()?)
    }
    pub fn all(db: &Connection) -> Result<Vec<Self>> {
        all(db, "SELECT * FROM notes ORDER BY id", [], Self::row)
    }
}

/// The parts of a note that two devices may change apart from each other.
pub(crate) fn parts(n: &Note) -> Result<BTreeMap<String, Value>> {
    let mut p: BTreeMap<String, Value> = n
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| (i.to_string(), f.clone().into()))
        .collect();
    p.insert("tags".into(), n.tags.clone().into());
    p.insert("kind".into(), n.kind.into());
    p.insert("lang".into(), n.lang.map(Lang::tag).into());
    p.insert("source".into(), serde_json::to_value(&n.source)?);
    Ok(p)
}

pub(crate) fn restamp(
    was: &BTreeMap<String, Value>,
    is: &BTreeMap<String, Value>,
    times: &mut BTreeMap<String, i64>,
    now: i64,
) {
    for part in was.keys().chain(is.keys()) {
        if was.get(part) != is.get(part) {
            times.insert(part.clone(), now);
        }
    }
}

impl Card {
    pub(crate) fn row(r: &Row) -> rusqlite::Result<Self> {
        let memory = match (
            r.get("stability")?,
            r.get("difficulty")?,
            r.get("stability_fast")?,
        ) {
            (Some(stability), Some(difficulty), Some(stability_fast)) => Some(Memory {
                stability,
                difficulty,
                stability_fast,
            }),
            _ => None,
        };
        Ok(Self {
            id: r.get("id")?,
            note: r.get("note")?,
            ord: r.get("ord")?,
            deck: r.get("deck")?,
            place: r.get("place")?,
            due_day: r.get("due_day")?,
            due_at: r.get("due_at")?,
            phase: Phase::read(r.get("phase")?),
            last_at: r.get("last_at")?,
            days: r.get("days")?,
            memory,
            reps: r.get("reps")?,
            lapses: r.get("lapses")?,
            paused: r.get("paused")?,
            hidden: r.get("hidden")?,
            flag: r.get("flag")?,
            changed: r.get("changed")?,
        })
    }
    pub fn read(db: &Connection, id: i64) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM cards WHERE id=?1")?;
        Ok(q.query_row([id], Self::row).optional()?)
    }
    pub fn of_note(db: &Connection, note: i64) -> Result<Vec<Self>> {
        all(
            db,
            "SELECT * FROM cards WHERE note=?1 ORDER BY ord",
            [note],
            Self::row,
        )
    }
    pub fn all(db: &Connection) -> Result<Vec<Self>> {
        all(db, "SELECT * FROM cards ORDER BY id", [], Self::row)
    }
}

impl Review {
    pub(crate) fn row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            card: r.get("card")?,
            day: r.get("day")?,
            how: How::read(r.get("how")?),
            rating: r.get("rating")?,
            took_ms: r.get("took")?,
            days_before: r.get("days_before")?,
            days_after: r.get("days_after")?,
            due_day: r.get("due_day")?,
        })
    }
    /// The history of a card, also of one that was deleted. Oldest first.
    pub fn of_card(db: &Connection, card: i64) -> Result<Vec<Self>> {
        all(
            db,
            "SELECT * FROM reviews WHERE card=?1 ORDER BY id",
            [card],
            Self::row,
        )
    }
}

impl Params {
    pub fn read(db: &Connection, lang: Option<Lang>) -> Result<Option<Self>> {
        let mut q = db.prepare_cached("SELECT * FROM params WHERE lang=?1")?;
        let row = q.query_row([lang.map_or("", Lang::tag)], |r| {
            Ok(Self {
                lang,
                weights: json(r, "weights")?,
                fitted: r.get("fitted")?,
                reviews: r.get("reviews")?,
                before: r.get("before")?,
                after: r.get("after")?,
            })
        });
        Ok(row.optional()?)
    }
}

pub struct Store(Connection);

impl Store {
    /// Opens or creates `review.db`. A damaged file gives [`Error::Damaged`]
    /// and is left alone, see [`crate::backup::set_aside`].
    pub fn open(path: &Path) -> Result<Self> {
        Self::ready(Connection::open(path)?)
    }

    /// Without a file, for tests.
    pub fn in_memory() -> Result<Self> {
        Self::ready(Connection::open_in_memory()?)
    }

    fn ready(mut db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(5))?;
        db.set_prepared_statement_cache_capacity(64);
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
        migrate(&mut db)?;
        // Neither a crash nor a power cut damages the file or loses an
        // answer that was saved.
        let _mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        // After an import the journal shrinks again.
        #[cfg(target_os = "android")]
        db.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=16777216;")?;
        #[cfg(not(target_os = "android"))]
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA journal_size_limit=16777216;")?;
        undo::listen(&db)?;
        Ok(Self(db))
    }

    /// A connection that only reads, for another thread. It sees the last
    /// finished action and never waits for the one being written.
    pub fn reader(path: &Path) -> Result<Connection> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.set_prepared_statement_cache_capacity(64);
        check(&db)?;
        Ok(db)
    }

    /// Something the user does. `label` is for "Undo: …". If `f` fails,
    /// nothing has changed.
    pub fn act<T>(&mut self, label: &str, f: impl FnOnce(&Act) -> Result<T>) -> Result<T> {
        let act = Act(self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?);
        undo::begin(&act.0, label)?;
        let done = f(&act)?;
        undo::end(&act.0)?;
        act.0.commit()?;
        Ok(done)
    }

    /// Import and sync: one transaction, not to be undone as an action. It
    /// may use 128 MB of memory meanwhile: rows go all over the indexes.
    pub fn quietly<T>(&mut self, f: impl FnOnce(&Act) -> Result<T>) -> Result<T> {
        self.roomy(|s| s.write(f))
    }

    pub(crate) fn roomy<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let usual: i64 = self.0.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
        #[cfg(target_os = "android")]
        const ROOMY_CACHE_KIB: i64 = -16_384; // 16 MB cap on mobile / E-Ink RAM
        #[cfg(not(target_os = "android"))]
        const ROOMY_CACHE_KIB: i64 = -131_072; // 128 MB on desktop
        self.0.pragma_update(None, "cache_size", ROOMY_CACHE_KIB)?;
        let done = f(self);
        self.0.pragma_update(None, "cache_size", usual)?;
        self.0.execute_batch("PRAGMA shrink_memory;")?;
        done
    }

    /// Lightweight non-undoable transaction (UI toggles like fold_deck/more_new)
    /// without bumping SQLite cache_size.
    pub fn write<T>(&mut self, f: impl FnOnce(&Act) -> Result<T>) -> Result<T> {
        let act = Act(self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?);
        let done = f(&act)?;
        act.0.commit()?;
        Ok(done)
    }

    /// What [`Store::undo`] would undo.
    pub fn undoable(&self) -> Result<Option<undo::Action>> {
        undo::last(&self.0)
    }

    pub fn undo(&mut self) -> Result<Option<undo::Undone>> {
        if undo::is_large(&self.0)? {
            self.roomy(Self::undo_last)
        } else {
            self.undo_last()
        }
    }

    fn undo_last(&mut self) -> Result<Option<undo::Undone>> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let undone = undo::undo(&tx)?;
        tx.commit()?;
        Ok(undone)
    }

    pub(crate) fn raw(&mut self) -> &mut Connection {
        &mut self.0
    }
}

/// For reading.
impl Deref for Store {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.0
    }
}

/// Whether the file is ours and not from a newer 夜读. The version.
pub(crate) fn check(db: &Connection) -> Result<usize> {
    let version: u32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let app: i32 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version = version as usize;
    if app != APP {
        let tables: u32 = db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        if app != 0 || version != 0 || tables != 0 {
            return said("This file doesn't hold cards of 夜读.");
        }
    }
    if version > MIGRATIONS.len() {
        return said("Your cards were saved by a newer 夜读. Update this one.");
    }
    Ok(version)
}

pub(crate) fn migrate(db: &mut Connection) -> Result<()> {
    if check(db)? == MIGRATIONS.len() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another process may have been faster.
    let version = check(&tx)?;
    if version < MIGRATIONS.len() {
        for sql in &MIGRATIONS[version..] {
            tx.execute_batch(sql)?;
        }
        if version == 1 {
            search::rebuild(&tx, None)?;
        }
        undo::create(&tx)?;
        tx.pragma_update(None, "application_id", APP)?;
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
    }
    tx.commit()?;
    Ok(())
}

/// A transaction that writes. Reads see what it has written so far.
pub struct Act<'a>(Transaction<'a>);

impl Deref for Act<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Act<'_> {
    pub fn add_deck(&self, name: &str, parent: Option<i64>, lang: Option<Lang>) -> Result<Deck> {
        let id = new_id();
        let deck = Deck {
            id,
            parent,
            name: name.trim().to_owned(),
            lang,
            options: serde_json::Map::new(),
            place: id,
            paused: false,
            times: BTreeMap::new(),
            changed: made_at(id),
        };
        self.put_deck(deck.clone())?;
        Ok(deck)
    }

    /// Adds or changes it. Parts that differ are stamped with the time.
    pub fn put_deck(&self, mut deck: Deck) -> Result<()> {
        if deck.name.trim().is_empty() {
            return said("A deck needs a name.");
        }
        if let Some(p) = deck.parent
            && Deck::within(self, deck.id)?.contains(&p)
        {
            return said("A deck can't be moved into itself.");
        }
        if let Some(was) = Deck::read(self, deck.id)? {
            deck.changed = now_ms().max(was.changed + 1);
            restamp(&was.parts(), &deck.parts(), &mut deck.times, deck.changed);
        }
        self.prepare_cached(
            "INSERT INTO decks VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET
             parent=excluded.parent,name=excluded.name,lang=excluded.lang,options=excluded.options,
             place=excluded.place,paused=excluded.paused,times=excluded.times,changed=excluded.changed",
        )?
        .execute(params![
            deck.id,
            deck.parent,
            deck.name,
            deck.lang.map(Lang::tag),
            serde_json::to_string(&deck.options)?,
            deck.place,
            deck.paused,
            serde_json::to_string(&deck.times)?,
            deck.changed
        ])?;
        Ok(())
    }

    /// Deletes it and the decks inside. The cards go to deck `to`, or with
    /// `None` they are deleted as well.
    pub fn delete_deck(&self, id: i64, to: Option<i64>) -> Result<()> {
        let decks = Deck::within(self, id)?;
        if to.is_some_and(|to| decks.contains(&to)) {
            return said("The cards can't stay in a deck that is deleted.");
        }
        for &deck in &decks {
            let cards = all(self, "SELECT id FROM cards WHERE deck=?1", [deck], |r| {
                r.get(0)
            })?;
            match to {
                Some(to) => self.move_cards(&cards, to)?,
                None => self.delete_cards(&cards)?,
            }
        }
        for deck in decks.iter().rev() {
            self.execute("DELETE FROM decks WHERE id=?1", [deck])?;
        }
        Ok(())
    }

    pub fn put_kind(&self, kind: &Kind) -> Result<()> {
        if kind.fields.is_empty() || kind.fields.len() != kind.roles.len() {
            return said("A note type needs fields, and each one a role.");
        }
        let was = Kind::read(self, kind.id)?;
        self.prepare_cached(
            "INSERT INTO kinds VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(id) DO UPDATE SET
             name=excluded.name,cloze=excluded.cloze,fields=excluded.fields,roles=excluded.roles,
             templates=excluded.templates,css=excluded.css,look=excluded.look,original=excluded.original,changed=excluded.changed",
        )?
        .execute(params![
            kind.id,
            kind.name,
            kind.cloze,
            serde_json::to_string(&kind.fields)?,
            serde_json::to_string(&kind.roles)?,
            serde_json::to_string(&kind.templates)?,
            kind.css,
            serde_json::to_string(&kind.look)?,
            serde_json::to_string(&kind.original)?,
            was.as_ref().map_or(kind.changed, |w| now_ms().max(w.changed + 1))
        ])?;
        if was.is_some_and(|w| w.roles != kind.roles) {
            search::rebuild(self, Some(kind.id))?;
        }
        Ok(())
    }

    /// Adds or changes it, and what is found by searching. Its cards are
    /// separate, see [`Act::put_card`].
    pub fn put_note(&self, note: Note) -> Result<()> {
        let note = self.save_note(note)?;
        search::index(self, note.id, Some(&note))
    }

    /// Without search: for many notes, followed by [`Act::find_again`].
    pub fn put_note_later(&self, note: Note) -> Result<()> {
        self.save_note(note).map(drop)
    }

    pub fn find_again(&self) -> Result<()> {
        search::rebuild(self, None)
    }

    fn save_note(&self, mut note: Note) -> Result<Note> {
        if let Some(was) = Note::read(self, note.id)? {
            note.changed = now_ms().max(was.changed + 1);
            restamp(&parts(&was)?, &parts(&note)?, &mut note.times, note.changed);
        }
        self.prepare_cached(
            "INSERT INTO notes VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET
             guid=excluded.guid,kind=excluded.kind,lang=excluded.lang,fields=excluded.fields,tags=excluded.tags,
             media=excluded.media,source=excluded.source,imported=excluded.imported,taken=excluded.taken,
             times=excluded.times,changed=excluded.changed",
        )?
        .execute(params![
            note.id,
            note.guid,
            note.kind,
            note.lang.map(Lang::tag),
            serde_json::to_string(&note.fields)?,
            note.tags.join(" "),
            serde_json::to_string(&note.media)?,
            note.source.as_ref().map(serde_json::to_string).transpose()?,
            note.imported,
            note.taken,
            serde_json::to_string(&note.times)?,
            note.changed
        ])?;
        Ok(note)
    }

    /// Adds or changes it.
    pub fn put_card(&self, card: &Card) -> Result<()> {
        let m = card.memory;
        self.prepare_cached(
            "INSERT INTO cards VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
             ON CONFLICT(id) DO UPDATE SET note=excluded.note,ord=excluded.ord,deck=excluded.deck,
             place=excluded.place,due_day=excluded.due_day,due_at=excluded.due_at,last_at=excluded.last_at,
             days=excluded.days,stability=excluded.stability,difficulty=excluded.difficulty,
             stability_fast=excluded.stability_fast,reps=excluded.reps,lapses=excluded.lapses,
             paused=excluded.paused,hidden=excluded.hidden,flag=excluded.flag,
             changed=max(changed+1,excluded.changed),
             phase=excluded.phase",
        )?
        .execute(params![
            card.id,
            card.note,
            card.ord,
            card.deck,
            card.place,
            card.due_day,
            card.due_at,
            card.last_at,
            card.days,
            m.map(|m| m.stability),
            m.map(|m| m.difficulty),
            m.map(|m| m.stability_fast),
            card.reps,
            card.lapses,
            card.paused,
            card.hidden,
            card.flag,
            card.changed,
            card.phase.number()
        ])?;
        Ok(())
    }

    /// `card` as it is after the answer, and the entry in the log.
    pub fn answer(&self, card: &Card, review: &Review) -> Result<()> {
        if review.card != card.id {
            return said("The answer belongs to another card.");
        }
        self.put_card(card)?;
        self.put_review(review)
    }

    /// Like [`Act::put_review`] for each, in a quarter of the time: with
    /// triggers, SQLite keeps a journal for every statement. Returns how many
    /// weren't there.
    pub fn put_reviews(&self, reviews: &[Review]) -> Result<usize> {
        self.put_reviews_inner(reviews, true)
    }

    /// Sync variant: inserts reviews without tracking them into `sync_unpacked`
    /// when `track_unpacked` is false (e.g. received from a Dropbox pack).
    pub(crate) fn put_reviews_inner(
        &self,
        reviews: &[Review],
        track_unpacked: bool,
    ) -> Result<usize> {
        if reviews.is_empty() {
            return Ok(0);
        }
        self.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS incoming(id INTEGER,card,day,how,rating,took,before,after,due);
             DELETE FROM temp.incoming;",
        )?;
        let mut q =
            self.prepare_cached("INSERT INTO temp.incoming VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?;
        for r in reviews {
            q.execute(params![
                r.id,
                r.card,
                r.day,
                r.how as u8,
                r.rating,
                r.took_ms,
                r.days_before,
                r.days_after,
                r.due_day
            ])?;
        }
        if let Some(first) = reviews.iter().map(|r| r.day).min() {
            crate::today::recount(self, first)?;
        }
        if track_unpacked {
            self.execute(
                "INSERT OR IGNORE INTO sync_unpacked
                 SELECT i.id FROM temp.incoming i
                 LEFT JOIN reviews r ON r.id=i.id
                 WHERE r.id IS NULL",
                [],
            )?;
        } else {
            self.execute(
                "DELETE FROM sync_unpacked WHERE id IN (SELECT id FROM temp.incoming)",
                [],
            )?;
        }
        let sql = "INSERT OR IGNORE INTO reviews SELECT * FROM temp.incoming ORDER BY rowid";
        Ok(self.prepare_cached(sql)?.execute([])?)
    }

    /// One that is there already stays as it is.
    pub fn put_review(&self, r: &Review) -> Result<()> {
        crate::today::recount(self, r.day)?;
        let sql = "INSERT OR IGNORE INTO reviews VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)";
        let added = self.prepare_cached(sql)?.execute(params![
            r.id,
            r.card,
            r.day,
            r.how as u8,
            r.rating,
            r.took_ms,
            r.days_before,
            r.days_after,
            r.due_day
        ])?;
        if added > 0 {
            self.prepare_cached("INSERT OR IGNORE INTO sync_unpacked VALUES(?1)")?
                .execute([r.id])?;
        }
        Ok(())
    }

    fn each_card(&self, cards: &[i64], set: &str, value: impl rusqlite::ToSql) -> Result<()> {
        let mut q = self.prepare_cached(&format!(
            "UPDATE cards SET {set}=?2,changed=max(changed+1,?3) WHERE id=?1 AND {set} IS NOT ?2"
        ))?;
        let now = now_ms();
        for card in cards {
            q.execute(params![card, value, now])?;
        }
        Ok(())
    }

    pub fn move_cards(&self, cards: &[i64], deck: i64) -> Result<()> {
        self.each_card(cards, "deck", deck)
    }

    pub fn pause(&self, cards: &[i64], paused: bool) -> Result<()> {
        self.each_card(cards, "paused", paused)
    }

    /// Not shown before `day`, or with `None` shown again.
    pub fn hide(&self, cards: &[i64], day: Option<i32>) -> Result<()> {
        self.each_card(cards, "hidden", day)
    }

    /// 0: none.
    pub fn flag(&self, cards: &[i64], flag: u8) -> Result<()> {
        self.each_card(cards, "flag", flag)
    }

    /// Notes left without cards go too. The reviews stay: they count for
    /// statistics and for fitting FSRS-7.
    pub fn delete_cards(&self, cards: &[i64]) -> Result<()> {
        for card in cards {
            let sql = "SELECT note FROM cards WHERE id=?1";
            let note: Option<i64> = self
                .prepare_cached(sql)?
                .query_row([card], |r| r.get(0))
                .optional()?;
            let Some(note) = note else { continue };
            self.prepare_cached("DELETE FROM cards WHERE id=?1")?
                .execute([card])?;
            let sql =
                "DELETE FROM notes WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM cards WHERE note=?1)";
            if self.prepare_cached(sql)?.execute([note])? > 0 {
                search::index(self, note, None)?;
            }
        }
        Ok(())
    }

    pub fn put_params(&self, p: &Params) -> Result<()> {
        if p.weights.len() != 34 || p.weights.iter().any(|w| !w.is_finite()) {
            return said("These are not parameters of FSRS-7.");
        }
        self.execute(
            "INSERT OR REPLACE INTO params VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                p.lang.map_or("", Lang::tag),
                serde_json::to_string(&p.weights)?,
                p.fitted,
                p.reviews,
                p.before,
                p.after
            ],
        )?;
        Ok(())
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.execute("INSERT OR REPLACE INTO meta VALUES(?1,?2)", [key, value])?;
        Ok(())
    }
}

pub fn get(db: &Connection, key: &str) -> Result<Option<String>> {
    let mut q = db.prepare_cached("SELECT value FROM meta WHERE key=?1")?;
    Ok(q.query_row([key], |r| r.get(0)).optional()?)
}

impl From<Error> for String {
    fn from(e: Error) -> Self {
        e.to_string()
    }
}

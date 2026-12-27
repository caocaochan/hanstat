//! Bringing cards here, step by step as the import screens go: a file is
//! opened and counted, the user chooses, and the rest happens in the
//! background while they read on. An export goes the same way.
//!
//! The words of the progress and of the report are made here, so that both
//! apps say the same.

use crate::anki::collection::Collection;
use crate::anki::import::{self, Copying, MediaReport, Report, Summary, Why};
use crate::anki::package::{Origin, Package};
use crate::anki::{Stage, export, kinds};
use crate::card::{self, Drawn, Files};
use crate::day::Today;
use crate::desk::Desk;
use crate::rules::{Decks, Rules};
use crate::store::{Kind, Look, Note, Role, now_ms};
use crate::table::{self, Table};
use crate::{Error, Result, Store, queue, said, search};
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::Instant;

/// Roles in the order they are offered, and what the user calls them.
pub const ROLES: [(Role, &str); 18] = [
    (Role::Word, "Word"),
    (Role::Reading, "Reading"),
    (Role::Furigana, "Word with reading above"),
    (Role::Meaning, "Meaning"),
    (Role::Sentence, "Sentence"),
    (Role::SentenceReading, "Sentence with reading"),
    (Role::Translation, "Translation"),
    (Role::Picture, "Picture"),
    (Role::WordAudio, "Word audio"),
    (Role::SentenceAudio, "Sentence audio"),
    (Role::Pitch, "Pitch accent"),
    (Role::Frequency, "Frequency"),
    (Role::Glossary, "More dictionaries"),
    (Role::Notes, "Notes"),
    (Role::Hint, "Hint"),
    (Role::Other, "Shown as it is"),
    (Role::Mode, "Chooses the question"),
    (Role::Hidden, "Not shown"),
];

pub fn role_name(role: Role) -> &'static str {
    ROLES.iter().find(|r| r.0 == role).map_or("", |r| r.1)
}

/// `1,234`
pub fn many(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 card`, `1,234 cards`.
pub fn count(n: u32, one: &str) -> String {
    format!("{} {one}{}", many(n.into()), if n == 1 { "" } else { "s" })
}

/// A note type whose fields can be checked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fields {
    /// Its id in the file, or here.
    pub kind: i64,
    pub name: String,
    pub notes: u32,
    /// 夜读 knows it, or draws it as Anki does; else the user should look.
    pub known: bool,
    /// Cards with a cloze follow their template: there is nothing to choose.
    pub cloze: bool,
    pub fields: Vec<Field>,
    pub guess: Vec<Role>,
    /// What is used now.
    pub roles: Vec<Role>,
    /// Which of its notes the preview shows first.
    pub first: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    /// From a note that has something in it.
    pub example: String,
}

/// What is in a field, short enough for a list.
fn short(field: &str) -> String {
    let mut text = search::plain(field);
    if text.is_empty() {
        text = crate::media::names(field)
            .into_iter()
            .next()
            .unwrap_or_default();
    }
    if let Some((end, _)) = text.char_indices().nth(40) {
        text.truncate(end);
        text.push('…');
    }
    text
}

fn examples<'a>(names: &[String], notes: impl IntoIterator<Item = &'a [String]>) -> Vec<Field> {
    let mut out: Vec<Field> = names
        .iter()
        .map(|name| Field {
            name: name.clone(),
            example: String::new(),
        })
        .collect();
    for note in notes {
        for (to, field) in out.iter_mut().zip(note) {
            if to.example.is_empty() {
                to.example = short(field);
            }
        }
    }
    out
}

fn split(joined: &str) -> Vec<String> {
    joined.split('\u{1f}').map(str::to_owned).collect()
}

/// A file in the folder for this work goes with the import.
struct Work(Option<PathBuf>);

impl Drop for Work {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(&path);
            for tail in ["-wal", "-shm"] {
                let mut name = path.clone().into_os_string();
                name.push(tail);
                let _ = std::fs::remove_file(name);
            }
            // A copied collection has a folder to itself.
            let own = |p: &&Path| {
                let name = p.file_name().and_then(|n| n.to_str());
                name.is_some_and(|n| n.starts_with(ANKI_COPY))
            };
            if let Some(folder) = path.parent().filter(own) {
                let _ = std::fs::remove_dir_all(folder);
            }
        }
    }
}

/// Folders in the desk's folder for work begin with this when they hold a
/// copy of a collection.
pub const ANKI_COPY: &str = "anki-";

/// An opened file of Anki. Nothing has been written.
pub struct Opened {
    /// Such as `Anki on this computer · profile “User 1”`.
    pub from: String,
    pub found: Summary,
    pub kinds: Vec<Fields>,
    package: Mutex<Package>,
    // After the package: Windows doesn't delete an open file.
    work: Mutex<Work>,
    origin: Origin,
    theirs: HashMap<i64, Kind>,
    /// Pictures for the preview.
    shown: PathBuf,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.shown);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes the files of a note out of the package, for the preview.
struct Shown<'a> {
    package: &'a Mutex<Package>,
    to: &'a Path,
}

impl Files for Shown<'_> {
    fn file(&self, name: &str) -> Option<(PathBuf, String)> {
        let ending = Path::new(name).extension()?.to_str()?.to_lowercase();
        let hash = Sha256::digest(name.as_bytes());
        let to = self.to.join(
            hash[..12]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
        );
        if !to.is_file() {
            let mut package = lock(self.package);
            let mut bytes = package.media(name).ok()?;
            if bytes.is_none() {
                bytes = package.media(&crate::media::unquoted(name)?).ok()?;
            }
            std::fs::create_dir_all(self.to).ok()?;
            std::fs::write(&to, bytes?).ok()?;
        }
        Some((to, ending))
    }
}

/// Of the chosen decks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub cards: u32,
    pub reviews: u32,
    pub media: u32,
    pub media_size: u64,
}

/// `412 MB`
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => count(bytes as u32, "byte"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        1_000_000..10_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        10_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// What the user chose.
#[derive(Clone, Debug)]
pub struct Choice {
    /// Ids in Anki.
    pub decks: HashSet<i64>,
    /// Dates and history.
    pub schedule: bool,
    pub media: bool,
    /// Fields the user has checked, by the note type's id in Anki.
    pub roles: HashMap<i64, Vec<Role>>,
}

impl Opened {
    /// Opens and counts. Slow. A file inside the desk's folder for work is
    /// deleted when it isn't needed any more.
    pub fn open(desk: &Desk, origin: Origin, from: String) -> Result<Self> {
        let work = &desk.places.work;
        std::fs::create_dir_all(work)?;
        let (Origin::File(path) | Origin::Collection { copy: path, .. }) = &origin;
        let own = Work(path.starts_with(work).then(|| path.clone()));
        let package = origin.open(work)?;
        let offset = desk.offset();
        let here = Store::reader(&desk.places.cards)?;
        let found = import::look(&here, &package, &|ms| offset(ms))?;
        let c = Collection::read(&package.db, &|ms| offset(ms))?;
        let mut theirs = HashMap::new();
        let mut list = vec![];
        let mut q = package
            .db
            .prepare("SELECT flds FROM notes WHERE mid=?1 LIMIT 60")?;
        for info in &found.kinds {
            let k = &c.kinds[&info.id];
            let notes = q.query_map([info.id], |r| crate::anki::collection::text(r, 0))?;
            let notes: Vec<Vec<String>> = notes
                .map(|n| n.map(|n| split(&n)))
                .collect::<rusqlite::Result<_>>()?;
            let names = kinds::guess(&k.fields);
            let mut guess = names.clone();
            if info.known.is_none() {
                kinds::guess_text(&mut guess, &notes);
            }
            let kind = Kind {
                id: k.id,
                name: k.name.clone(),
                cloze: k.cloze,
                fields: k.fields.clone(),
                roles: names,
                templates: k.templates.clone(),
                css: String::new(),
                look: Look::Auto,
                original: k.original.clone(),
                changed: 0,
            };
            // What was chosen the last time is what the import keeps.
            let ours = import::ours(&here, k)?.filter(|o| o.look == Look::Fields);
            let of = |name: &String| {
                let ours = ours.as_ref()?;
                let at = ours.fields.iter().position(|f| f == name)?;
                Some(ours.roles[at])
            };
            let roles = k.fields.iter().zip(&guess);
            list.push(Fields {
                kind: k.id,
                name: k.name.clone(),
                notes: info.notes,
                known: info.known.is_some() || k.cloze || ours.is_some(),
                cloze: k.cloze,
                fields: examples(&k.fields, notes.iter().map(Vec::as_slice)),
                roles: roles.map(|(f, g)| of(f).unwrap_or(*g)).collect(),
                guess,
                first: 0,
            });
            theirs.insert(k.id, kind);
        }
        drop(q);
        Ok(Self {
            from,
            found,
            kinds: list,
            package: Mutex::new(package),
            work: Mutex::new(own),
            origin,
            theirs,
            shown: work.join(format!("shown-{:x}", crate::store::new_id())),
        })
    }

    /// For each of `found.decks`: its name and how deep it stands. A deck
    /// whose parent has no cards is called by its whole path.
    pub fn deck_names(&self) -> Vec<(String, u32)> {
        let decks = &self.found.decks;
        let there = |path: &[String]| !path.is_empty() && decks.iter().any(|d| d.path == path);
        let name = |d: &import::DeckInfo| {
            let mut from = d.path.len().saturating_sub(1);
            let depth = (1..d.path.len()).filter(|n| there(&d.path[..*n])).count();
            while from > 0 && !there(&d.path[..from]) {
                from -= 1;
            }
            (d.path[from..].join(" › "), depth as u32)
        };
        decks.iter().map(name).collect()
    }

    /// Takes a deck with everything inside it, or leaves it all out.
    pub fn toggle(&self, chosen: &mut HashSet<i64>, id: i64) {
        let Some(deck) = self.found.decks.iter().find(|d| d.id == id) else {
            return;
        };
        let on = !chosen.contains(&id);
        for d in &self.found.decks {
            if d.path.starts_with(&deck.path) {
                if on {
                    chosen.insert(d.id);
                } else {
                    chosen.remove(&d.id);
                }
            }
        }
    }

    pub fn totals(&self, chosen: &HashSet<i64>) -> Totals {
        let mut out = Totals::default();
        for d in self.found.decks.iter().filter(|d| chosen.contains(&d.id)) {
            out.cards += d.cards;
            out.reviews += d.reviews;
            out.media += d.media;
            out.media_size += d.media_size;
        }
        out
    }

    /// The first card of note `n` of a type, with the fields read as `roles`.
    pub fn preview(&self, kind: i64, n: u32, roles: &[Role]) -> Result<Drawn> {
        let Some(kind) = self.theirs.get(&kind) else {
            return said("This note type is not in the file.");
        };
        let (fields, ord) = {
            let package = lock(&self.package);
            package.db.query_row(
                "SELECT flds,(SELECT min(ord) FROM cards WHERE nid=notes.id) FROM notes WHERE mid=?1 ORDER BY id LIMIT 1 OFFSET ?2",
                params![kind.id, n],
                |r| Ok((crate::anki::collection::text(r, 0)?, r.get::<_, Option<u32>>(1)?)),
            )?
        };
        let mut fields = split(&fields);
        fields.resize(kind.fields.len(), String::new());
        let lang = guess_lang(&fields, roles);
        let note = Note::new(kind.id, lang, fields);
        let files = Shown {
            package: &self.package,
            to: &self.shown,
        };
        Ok(preview(&files, kind, &note, ord.unwrap_or(0), roles))
    }
}

fn guess_lang(fields: &[String], roles: &[Role]) -> Option<hanstat_reading_core::lang::Lang> {
    let of = |want: Role| roles.iter().zip(fields).filter(move |(r, _)| **r == want);
    let text = [Role::Word, Role::Sentence, Role::Reading, Role::Furigana];
    let text: String = text
        .into_iter()
        .flat_map(of)
        .map(|(_, f)| search::plain(f) + "\n")
        .collect();
    crate::edit::guess(&text)
}

fn preview(files: &dyn Files, kind: &Kind, note: &Note, ord: u32, roles: &[Role]) -> Drawn {
    let kind = Kind {
        roles: if roles.len() == kind.fields.len() {
            roles.to_vec()
        } else {
            kind.roles.clone()
        },
        look: if kind.cloze { kind.look } else { Look::Fields },
        ..kind.clone()
    };
    card::draw_with(files, &kind, note, ord, &card::Place::default())
}

/// The fields of a note type that is here, to be checked again because of
/// this note.
pub fn fields_here(db: &Connection, kind: i64, note: i64) -> Result<Fields> {
    let Some(k) = Kind::read(db, kind)? else {
        return said("This note type was deleted.");
    };
    let count = db.query_row("SELECT count(*) FROM notes WHERE kind=?1", [kind], |r| {
        r.get(0)
    })?;
    let mut q = db.prepare("SELECT fields FROM notes WHERE kind=?1 LIMIT 60")?;
    let notes = q.query_map([kind], |r| r.get::<_, String>(0))?;
    let mut examples_of: Vec<Vec<String>> = vec![];
    for n in notes {
        examples_of.push(serde_json::from_str(&n?)?);
    }
    let before = "SELECT count(*) FROM notes WHERE kind=?1 AND id<?2";
    let first: u32 = db.query_row(before, [kind, note], |r| r.get(0))?;
    let known = kinds::known(&k.fields, &k.original).is_some();
    let mut guess = kinds::guess(&k.fields);
    if !known {
        kinds::guess_text(&mut guess, &examples_of);
    }
    Ok(Fields {
        kind,
        name: k.name,
        notes: count,
        known: k.look == Look::Fields || known,
        cloze: k.cloze,
        fields: examples(&k.fields, examples_of.iter().map(Vec::as_slice)),
        guess,
        roles: k.roles,
        first,
    })
}

pub fn preview_here(
    db: &Connection,
    media: &Path,
    kind: i64,
    n: u32,
    roles: &[Role],
) -> Result<Drawn> {
    let Some(kind) = Kind::read(db, kind)? else {
        return said("This note type was deleted.");
    };
    let (id, ord): (i64, Option<u32>) = db.query_row(
        "SELECT id,(SELECT min(ord) FROM cards WHERE note=notes.id) FROM notes WHERE kind=?1 ORDER BY id LIMIT 1 OFFSET ?2",
        params![kind.id, n],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let note = Note::read(db, id)?.ok_or(Error::Damaged)?;
    let files = card::Stored {
        db,
        dir: media,
        note: &note,
        kind: &kind,
    };
    Ok(preview(&files, &kind, &note, ord.unwrap_or(0), roles))
}

pub fn use_fields(store: &mut Store, kind: i64, roles: Vec<Role>) -> Result<()> {
    store.act("Check fields", |act| {
        let Some(mut kind) = Kind::read(act, kind)? else {
            return said("This note type was deleted.");
        };
        kind.roles = roles;
        if !kind.cloze {
            kind.look = Look::Fields;
        }
        act.put_kind(&kind)
    })
}

/// A sign before a line of the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sign {
    Added,
    Updated,
    Kept,
    LeftOut,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub sign: Sign,
    pub title: String,
    pub detail: String,
    /// Behind "Look".
    pub items: Vec<Item>,
    /// There are more than are listed.
    pub more: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub title: String,
    pub detail: String,
    /// Changed in both: Anki's can be taken with this.
    pub guid: Option<String>,
}

/// The most lines behind "Look".
const LISTED: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Done,
    Now,
    Later,
}

/// What the screen shows of a running or finished import.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Progress {
    pub title: String,
    pub text: String,
    /// 0 to 1.
    pub part: f32,
    pub counted: String,
    /// Such as `about 40 seconds left`.
    pub left: String,
    pub steps: Vec<(Step, String)>,
    /// What the button does that ends it.
    pub stop: String,
    /// The cards are here and can be studied.
    pub cards_in: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finished {
    pub title: String,
    pub detail: String,
    pub rows: Vec<Row>,
    /// Cards that wait now.
    pub waiting: u32,
    pub undone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Now {
    Running(Progress),
    /// The user stopped it, and nothing has changed.
    Stopped,
    Failed(String),
    Finished(Arc<Finished>),
}

enum Job {
    Anki(Arc<Opened>, Choice),
    /// The rest of the pictures after a restart.
    Rest(Origin),
    Table(Arc<Table>, table::Shape),
    Export(PathBuf, export::Options),
}

struct State {
    stage: Stage,
    done: usize,
    all: usize,
    since: Instant,
    end: Option<std::result::Result<(), String>>,
    stopped: bool,
    report: Report,
    media: Option<MediaReport>,
    /// Pictures and sounds that weren't copied because the user stopped it.
    not_copied: u32,
    table: Option<table::Report>,
    exported: Option<export::Report>,
    /// Actions of this import, for undo.
    steps: Vec<i64>,
    finished: Option<Arc<Finished>>,
    undone: bool,
}

/// An import in the background. The desk keeps the last one until the user
/// has seen its report.
pub struct Run {
    pub from: String,
    desk: Weak<Desk>,
    work: Job,
    /// The file for this work, while a restart may still need it.
    file: Mutex<Option<PathBuf>>,
    stop: AtomicBool,
    state: Mutex<State>,
}

impl Run {
    fn start(desk: &Arc<Desk>, from: String, work: Job) -> Result<Arc<Self>> {
        let mut kept = lock(&desk.bringing);
        if kept.as_ref().is_some_and(|r| r.is_running()) {
            return said("Another import or export is still going on.");
        }
        let run = Arc::new(Self {
            from,
            desk: Arc::downgrade(desk),
            file: Mutex::new(None),
            stop: AtomicBool::new(false),
            state: Mutex::new(State {
                stage: if matches!(work, Job::Rest(_)) {
                    Stage::Media
                } else {
                    Stage::Notes
                },
                done: 0,
                all: 0,
                since: Instant::now(),
                end: None,
                stopped: false,
                report: Report::default(),
                media: None,
                not_copied: 0,
                table: None,
                exported: None,
                steps: vec![],
                finished: None,
                undone: false,
            }),
            work,
        });
        let of = run.clone();
        thread::Builder::new()
            .name("review-import".into())
            .spawn(move || {
                let end = of.go();
                of.end(end);
            })?;
        *kept = Some(run.clone());
        Ok(run)
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).end.is_none()
    }

    pub fn is_export(&self) -> bool {
        matches!(self.work, Job::Export(..))
    }

    /// The file an export writes.
    pub fn exports_to(&self) -> Option<&Path> {
        match &self.work {
            Job::Export(to, _) => Some(to),
            _ => None,
        }
    }

    /// Only the rest of the pictures, begun by itself after a restart.
    pub fn is_rest(&self) -> bool {
        matches!(self.work, Job::Rest(_))
    }

    pub fn stop(&self) {
        self.stop.store(true, SeqCst);
    }

    /// `false` once the user has stopped it.
    fn tell(&self, stage: Stage, done: usize, all: usize) -> bool {
        let mut s = lock(&self.state);
        if s.stage != stage {
            s.since = Instant::now();
        }
        (s.stage, s.done, s.all) = (stage, done, all);
        !self.stop.load(SeqCst)
    }

    fn desk(&self) -> Result<Arc<Desk>> {
        match self.desk.upgrade() {
            Some(desk) => Ok(desk),
            None => Err(Error::Cancelled),
        }
    }

    fn go(self: &Arc<Self>) -> Result<()> {
        match &self.work {
            Job::Anki(opened, choice) => {
                self.cards(HashSet::new())?;
                if choice.media {
                    self.media(&mut lock(&opened.package))?;
                    lock(&opened.work).0 = lock(&self.file).take();
                }
                Ok(())
            }
            Job::Rest(origin) => {
                let work = self.desk()?.places.work.clone();
                self.media(&mut origin.open(&work)?)?;
                let _ = std::fs::remove_dir_all(work);
                Ok(())
            }
            Job::Table(table, shape) => {
                let (run, table, shape) = (self.clone(), table.clone(), shape.clone());
                let done = self.desk()?.write(move |s| {
                    let mut watch = |stage, done, all| run.tell(stage, done, all);
                    let report = table::import(s, &table, &shape, &mut watch)?;
                    run.acted(s, report.added + report.updated > 0)?;
                    Ok(report)
                })?;
                lock(&self.state).table = Some(done);
                Ok(())
            }
            Job::Export(to, options) => {
                let desk = self.desk()?;
                let places = desk.places.clone();
                let offset = desk.offset();
                // On a connection of its own, so that answers are saved
                // meanwhile.
                drop(desk);
                let mut store = Store::open(&places.cards)?;
                let offset = |ms: i64| offset(ms);
                let today = Today::new(now_ms(), Rules::read(&store)?.day_starts, offset);
                let mut watch = |stage, done, all| self.tell(stage, done, all);
                let done = export::export(
                    &mut store,
                    to,
                    &places.work,
                    &places.media,
                    options,
                    &today,
                    &offset,
                    &mut watch,
                )?;
                lock(&self.state).exported = Some(done);
                Ok(())
            }
        }
    }

    /// Remembers the action that was just finished.
    fn acted(&self, store: &Store, anything: bool) -> Result<()> {
        if anything && let Some(action) = store.undoable()? {
            let mut s = lock(&self.state);
            if !s.steps.contains(&action.step) {
                s.steps.push(action.step);
            }
        }
        Ok(())
    }

    /// Cards and history, in one step. `theirs`: notes that changed in both,
    /// of which Anki's is wanted; then only for those.
    fn cards(self: &Arc<Self>, theirs: HashSet<String>) -> Result<()> {
        let Job::Anki(opened, choice) = &self.work else {
            return Ok(());
        };
        let desk = self.desk()?;
        let again = !theirs.is_empty();
        let all: HashSet<i64> = opened.found.decks.iter().map(|d| d.id).collect();
        let options = import::Options {
            decks: (all != choice.decks).then(|| choice.decks.clone()),
            schedule: choice.schedule,
            theirs,
            roles: choice.roles.clone(),
            backups: (!again).then(|| desk.places.backups.clone()),
            ..import::Options::default()
        };
        let (run, opened, media) = (self.clone(), opened.clone(), choice.media);
        let offset = desk.offset();
        let report = desk.write(move |store| {
            let offset = |ms: i64| offset(ms);
            let today = Today::new(now_ms(), Rules::read(store)?.day_starts, offset);
            let package = lock(&opened.package);
            let mut watch = |stage, done, all| again || run.tell(stage, done, all);
            let before = store.undoable()?.map(|a| a.step);
            let report = import::import(store, &package, &options, &today, &offset, &mut watch)?;
            let after = store.undoable()?.map(|a| a.step);
            run.acted(store, before != after)?;
            let today = Today::new(today.now, Rules::read(store)?.day_starts, offset);
            store.write(|act| crate::today::keep_count(act, &today))?;
            if media && !again {
                import::begin_media(store, &opened.origin)?;
                // Kept for a restart.
                *lock(&run.file) = lock(&opened.work).0.take();
            }
            Ok(report)
        })?;
        let mut s = lock(&self.state);
        if again {
            s.report.updated += report.updated;
            s.report.conflicts = report.conflicts;
        } else {
            s.report = report;
        }
        Ok(())
    }

    fn media(&self, package: &mut Package) -> Result<()> {
        let (cards, dir, offset) = {
            let desk = self.desk()?;
            let places = &desk.places;
            (places.cards.clone(), places.media.clone(), desk.offset())
        };
        self.tell(Stage::Media, 0, 0);
        let db = Store::reader(&cards)?;
        let mut copying = Copying::find(&db, package, &|ms| offset(ms))?;
        loop {
            // The desk isn't held meanwhile: Review can be switched off.
            let mut watch = |stage, done, all| self.tell(stage, done, all);
            let copied = match copying.copy(package, &dir, &mut watch) {
                Ok(Some(copied)) => copied,
                Ok(None) => break,
                Err(Error::Cancelled) => {
                    lock(&self.state).not_copied = copying.left() as u32;
                    break;
                }
                Err(e) => return Err(e),
            };
            copying = self.desk()?.write(move |s| {
                copying.save(s, &copied)?;
                Ok(copying)
            })?;
        }
        self.desk()?.write(import::forget_media)?;
        lock(&self.state).media = Some(copying.report);
        Ok(())
    }

    fn end(&self, end: Result<()>) {
        let done = end.and_then(|()| self.finish());
        let mut s = lock(&self.state);
        match done {
            Ok(finished) => {
                s.finished = Some(Arc::new(finished));
                s.end = Some(Ok(()));
            }
            Err(Error::Cancelled) => {
                s.stopped = true;
                s.end = Some(Ok(()));
            }
            Err(e) => s.end = Some(Err(e.to_string())),
        }
    }

    pub fn now(&self) -> Now {
        let s = lock(&self.state);
        match &s.end {
            None => Now::Running(self.progress(&s)),
            Some(Err(e)) => Now::Failed(e.clone()),
            Some(Ok(())) if s.stopped => Now::Stopped,
            Some(Ok(())) => match &s.finished {
                Some(f) => Now::Finished(f.clone()),
                None => Now::Stopped,
            },
        }
    }

    fn progress(&self, s: &State) -> Progress {
        let (cards, reviews, media) = match &self.work {
            Job::Anki(o, c) => {
                let decks = o.found.decks.iter().filter(|d| c.decks.contains(&d.id));
                let (cards, reviews) = decks.fold((0, 0), |n, d| (n.0 + d.cards, n.1 + d.reviews));
                (Some(cards), c.schedule.then_some(reviews), c.media)
            }
            Job::Rest(_) => (None, None, true),
            Job::Table(..) => (Some(s.all as u32), None, false),
            Job::Export(_, o) => return exporting(s, o),
        };
        let at = |stage: Stage| match stage {
            Stage::Notes => 0,
            Stage::Reviews => 1,
            Stage::Search => 2,
            Stage::Media | Stage::Packing => 3,
        };
        let now = at(s.stage);
        let step = |from: i32, to: i32| {
            if now > to {
                Step::Done
            } else if now >= from {
                Step::Now
            } else {
                Step::Later
            }
        };
        let mut steps = vec![];
        if let Some(n) = cards.filter(|_| !matches!(self.work, Job::Table(..))) {
            steps.push((step(0, 0), count(n, "card")));
        }
        if let Some(n) = reviews {
            steps.push((step(1, 1), count(n, "review")));
            steps.push((step(1, 1), "Memory worked out for every card".into()));
        }
        if media {
            steps.push((step(3, 3), "Pictures and audio".into()));
        }
        let part = if s.all == 0 {
            0.0
        } else {
            s.done as f32 / s.all as f32
        };
        // The first three stages take about as long as each other.
        let part = match s.stage {
            Stage::Notes | Stage::Reviews | Stage::Search => (now as f32 + part) / 3.0,
            _ => part,
        };
        let what = match s.stage {
            Stage::Notes => "cards",
            Stage::Reviews => "reviewed cards",
            Stage::Search => "notes",
            Stage::Media | Stage::Packing => "files",
        };
        Progress {
            title: "Importing…".into(),
            text: match s.stage {
                Stage::Notes => "Reading the cards.",
                Stage::Reviews => "Bringing in the history.",
                Stage::Search => "Making the cards easy to find.",
                Stage::Media | Stage::Packing => {
                    "Cards and history are in. Copying pictures and audio."
                }
            }
            .into(),
            part,
            counted: if s.all == 0 {
                String::new()
            } else {
                format!("{} of {} {what}", many(s.done as u64), many(s.all as u64))
            },
            left: left(s.since.elapsed().as_secs_f64(), s.done, s.all),
            steps,
            stop: if s.stage == Stage::Media {
                "Stop copying"
            } else {
                "Cancel"
            }
            .into(),
            cards_in: s.stage == Stage::Media,
        }
    }

    /// The report, from what has happened so far.
    fn finish(&self) -> Result<Finished> {
        let desk = self.desk()?;
        let (rows, decks) = {
            let s = lock(&self.state);
            match &self.work {
                Job::Anki(_, c) => (self.rows(&s, c.media), c.decks.len() as u32),
                Job::Rest(_) => (self.rows(&s, true), 0),
                Job::Table(..) => (table_rows(s.table.as_ref()), 1),
                Job::Export(to, _) => return Ok(exported(s.exported.as_ref(), to)),
            }
        };
        let undone = lock(&self.state).undone;
        let (waiting, rows) = {
            let desk2 = desk.clone();
            desk.read(move |db| {
                let decks = Decks::read(db)?;
                let today = desk2.today(&decks.rules);
                let waiting = queue::overview(db, &decks, &today)?.all.all();
                Ok((waiting, with_names(db, rows)?))
            })?
        };
        let mut detail = vec![];
        if !self.from.is_empty() {
            detail.push(self.from.clone());
        }
        if decks > 0 {
            detail.push(count(decks, "deck"));
        }
        detail.push(match waiting {
            0 => "nothing is due today".into(),
            1 => "1 card is due today".into(),
            n => format!("{} cards are due today", many(n.into())),
        });
        let any = rows
            .iter()
            .any(|r| matches!(r.sign, Sign::Added | Sign::Updated));
        Ok(Finished {
            title: match (undone, any) {
                (true, _) => "The import was undone",
                (_, true) => "Your cards are here",
                _ => "Nothing new",
            }
            .into(),
            detail: match undone {
                true => "Your cards are as they were before.".into(),
                false => detail.join(" · "),
            },
            rows: if undone { vec![] } else { rows },
            waiting,
            undone,
        })
    }

    fn rows(&self, s: &State, media: bool) -> Vec<Row> {
        let r = &s.report;
        let mut out = vec![];
        let row = |sign, title: String, detail: &str| Row {
            sign,
            title,
            detail: detail.into(),
            items: vec![],
            more: 0,
        };
        if r.cards_added > 0 {
            let detail = if r.reviews > 0 {
                format!("with {}", count(r.reviews, "review"))
            } else {
                "as new cards".into()
            };
            out.push(row(
                Sign::Added,
                format!("{} added", count(r.cards_added, "card")),
                &detail,
            ));
        } else if r.reviews > 0 {
            out.push(row(
                Sign::Added,
                format!("{} added", count(r.reviews, "review")),
                "answered in Anki since the last import",
            ));
        }
        if r.updated > 0 {
            out.push(row(
                Sign::Updated,
                format!("{} updated", count(r.updated, "note")),
                "changed in Anki since the last import",
            ));
        }
        if r.cards_updated > 0 {
            let title = format!("{} with a new date", count(r.cards_updated, "card"));
            out.push(row(
                Sign::Updated,
                title,
                "studied in Anki since the last import",
            ));
        }
        if !r.conflicts.is_empty() {
            let n = r.conflicts.len();
            let are = if n == 1 { "it is" } else { "they are" };
            out.push(Row {
                items: r
                    .conflicts
                    .iter()
                    .take(LISTED)
                    .map(|c| Item {
                        // Replaced by its name.
                        title: c.note.to_string(),
                        detail: format!("in Anki: {}", short(&changed(&c.theirs).join(" · "))),
                        guid: Some(c.guid.clone()),
                    })
                    .collect(),
                more: n.saturating_sub(LISTED) as u32,
                ..row(
                    Sign::Kept,
                    format!("{} kept as {are} here", count(n as u32, "note")),
                    "changed in Anki and here",
                )
            });
        }
        if !r.absent.is_empty() {
            let n = r.absent.len();
            out.push(Row {
                items: r
                    .absent
                    .iter()
                    .take(LISTED)
                    .map(|id| Item {
                        title: id.to_string(),
                        detail: String::new(),
                        guid: None,
                    })
                    .collect(),
                more: n.saturating_sub(LISTED) as u32,
                ..row(
                    Sign::Kept,
                    format!("{} not in the file any more", count(n as u32, "note")),
                    if n == 1 {
                        "it stays here"
                    } else {
                        "they stay here"
                    },
                )
            });
        }
        for (why, n, detail) in [
            (Why::Deleted, r.deleted, "deleted here by you"),
            (Why::Empty, r.empty, "without a card in Anki"),
            (Why::Damaged, r.damaged, "damaged in the file"),
        ] {
            if n == 0 {
                continue;
            }
            let items: Vec<Item> = r
                .left_out
                .iter()
                .filter(|l| l.0 == why)
                .map(|l| Item {
                    title: if l.1.is_empty() {
                        "(no text)".into()
                    } else {
                        l.1.clone()
                    },
                    detail: String::new(),
                    guid: None,
                })
                .collect();
            out.push(Row {
                more: n - items.len() as u32,
                items,
                ..row(
                    Sign::LeftOut,
                    format!("{} left out", count(n, "note")),
                    detail,
                )
            });
        }
        if s.not_copied > 0 {
            out.push(row(
                Sign::LeftOut,
                format!("{} not copied", count(s.not_copied, "file")),
                "import again to get the other pictures and sounds",
            ));
        } else if !media && self.media_there() {
            out.push(row(
                Sign::LeftOut,
                "Pictures and audio left out".into(),
                "import again to add them",
            ));
        }
        if let Some(m) = s.media.as_ref() {
            if self.is_rest() && m.files > 0 {
                out.push(row(
                    Sign::Added,
                    format!("{} copied", count(m.files, "file")),
                    "pictures and audio of the last import",
                ));
            }
            let sound = |n: &&String| crate::edit::field::is_sound(n);
            let sounds = m.missing.iter().filter(sound).count();
            let what = match sounds {
                0 => "picture",
                n if n == m.missing.len() => "sound",
                _ => "file",
            };
            if !m.missing.is_empty() {
                let missing = m.missing.iter().take(LISTED).map(|n| Item {
                    title: n.clone(),
                    detail: String::new(),
                    guid: None,
                });
                out.push(Row {
                    items: missing.collect(),
                    more: m.missing.len().saturating_sub(LISTED) as u32,
                    ..row(
                        Sign::Missing,
                        format!("{} missing", count(m.missing.len() as u32, what)),
                        "not in the file either",
                    )
                });
            }
        }
        out
    }

    fn media_there(&self) -> bool {
        matches!(&self.work, Job::Anki(o, _) if o.found.media > 0)
    }

    /// Takes Anki's text for notes that changed in both. Waits for it.
    pub fn use_theirs(self: &Arc<Self>, guids: HashSet<String>) -> Result<()> {
        if guids.is_empty() || self.is_running() {
            return Ok(());
        }
        self.cards(guids)?;
        self.refresh()
    }

    fn refresh(&self) -> Result<()> {
        let finished = self.finish()?;
        lock(&self.state).finished = Some(Arc::new(finished));
        Ok(())
    }

    /// Whether there is something to undo, and nothing was done after it.
    pub fn can_undo(&self) -> bool {
        let s = lock(&self.state);
        s.end.is_some() && !s.steps.is_empty() && !s.undone
    }

    /// Takes everything back that this import did. Waits for it.
    pub fn undo(self: &Arc<Self>) -> Result<()> {
        let mut steps = lock(&self.state).steps.clone();
        let steps = self.desk()?.write(move |store| {
            let last = |s: &Store| -> Result<Option<i64>> { Ok(s.undoable()?.map(|a| a.step)) };
            if last(store)? != steps.last().copied() {
                return said(
                    "You have done something with your cards since this import. Undo that first, or delete the imported decks.",
                );
            }
            while let Some(step) = steps.last() {
                if last(store)? != Some(*step) {
                    break;
                }
                store.undo()?;
                steps.pop();
            }
            Ok(steps)
        })?;
        {
            let mut s = lock(&self.state);
            s.undone = steps.is_empty();
            s.steps = steps;
        }
        self.refresh()
    }
}

/// Fields with something in them.
fn changed(fields: &[String]) -> Vec<String> {
    let all = fields.iter().map(|f| short(f));
    all.filter(|f| !f.is_empty()).take(4).collect()
}

/// The names of notes in place of their ids.
fn with_names(db: &Connection, mut rows: Vec<Row>) -> Result<Vec<Row>> {
    for row in rows.iter_mut().filter(|r| r.sign == Sign::Kept) {
        for item in &mut row.items {
            let Some(note) = item.title.parse().ok().map(|id| Note::read(db, id)) else {
                continue;
            };
            let name = note?.map(|n| n.fields.iter().map(|f| short(f)).find(|f| !f.is_empty()));
            item.title = name.flatten().unwrap_or_else(|| "(no text)".into());
        }
    }
    Ok(rows)
}

fn table_rows(report: Option<&table::Report>) -> Vec<Row> {
    let Some(r) = report else { return vec![] };
    let row = |sign, n: u32, title: String, detail: &str| {
        (n > 0).then(|| Row {
            sign,
            title,
            detail: detail.into(),
            items: vec![],
            more: 0,
        })
    };
    [
        row(
            Sign::Added,
            r.added,
            format!("{} added", count(r.cards, "card")),
            "as new cards",
        ),
        row(
            Sign::Updated,
            r.updated,
            format!("{} updated", count(r.updated, "note")),
            "changed in the table since the last import",
        ),
        row(
            Sign::Kept,
            r.here,
            format!("{} here already", count(r.here, "row")),
            "nothing has changed in them",
        ),
        row(
            Sign::LeftOut,
            r.left_out,
            format!("{} left out", count(r.left_out, "row")),
            r.why,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn exporting(s: &State, options: &export::Options) -> Progress {
    let now = match s.stage {
        Stage::Notes | Stage::Search => 0,
        Stage::Reviews => 1,
        Stage::Media | Stage::Packing => 2,
    };
    let step = |at: i32, text: &str| {
        let is = match now.cmp(&at) {
            std::cmp::Ordering::Greater => Step::Done,
            std::cmp::Ordering::Equal => Step::Now,
            std::cmp::Ordering::Less => Step::Later,
        };
        (is, text.to_owned())
    };
    let mut steps = vec![step(0, "Cards")];
    if options.schedule {
        steps.push(step(1, "Review history"));
    }
    steps.push(step(
        2,
        if options.media {
            "Pictures and audio"
        } else {
            "The file itself"
        },
    ));
    let part = if s.all == 0 {
        0.0
    } else {
        s.done as f32 / s.all as f32
    };
    let what = ["cards", "reviews", "files"][now as usize];
    Progress {
        title: "Exporting…".into(),
        text: "Writing the file for Anki.".into(),
        part,
        counted: if s.all == 0 {
            String::new()
        } else {
            format!("{} of {} {what}", many(s.done as u64), many(s.all as u64))
        },
        left: left(s.since.elapsed().as_secs_f64(), s.done, s.all),
        steps,
        stop: "Cancel".into(),
        cards_in: false,
    }
}

fn exported(report: Option<&export::Report>, to: &Path) -> Finished {
    let mut rows = vec![];
    if let Some(r) = report {
        let detail = match (r.reviews, r.media) {
            (0, 0) => String::new(),
            (0, m) => format!("with {}", count(m, "file")),
            (n, 0) => format!("with {}", count(n, "review")),
            (n, m) => format!("with {} and {}", count(n, "review"), count(m, "file")),
        };
        let row = |sign, title, detail: String, items| Row {
            sign,
            title,
            detail,
            items,
            more: 0,
        };
        rows.push(row(
            Sign::Added,
            format!("{} exported", count(r.cards, "card")),
            detail,
            vec![],
        ));
        if !r.missing.is_empty() {
            let items = r.missing.iter().take(LISTED).map(|n| Item {
                title: n.clone(),
                detail: String::new(),
                guid: None,
            });
            rows.push(Row {
                more: r.missing.len().saturating_sub(LISTED) as u32,
                ..row(
                    Sign::Missing,
                    format!("{} missing", count(r.missing.len() as u32, "file")),
                    "not on this device".into(),
                    items.collect(),
                )
            });
        }
    }
    let name = to.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    Finished {
        title: "The file for Anki is ready".into(),
        detail: name.to_owned(),
        rows,
        waiting: 0,
        undone: false,
    }
}

/// How long it still takes, once that can be said.
fn left(passed: f64, done: usize, all: usize) -> String {
    if passed < 2.0 || done == 0 || done >= all {
        return String::new();
    }
    let seconds = passed / done as f64 * (all - done) as f64;
    match seconds {
        s if s < 8.0 => "a few seconds left".into(),
        s if s < 55.0 => format!("about {} seconds left", ((s / 10.0).ceil() * 10.0) as u32),
        s if s < 90.0 => "about a minute left".into(),
        s => format!("about {} minutes left", (s / 60.0).ceil() as u32),
    }
}

impl Desk {
    /// Brings the chosen cards here, in the background.
    pub fn bring(self: &Arc<Self>, opened: &Arc<Opened>, choice: Choice) -> Result<Arc<Run>> {
        if choice.decks.is_empty() {
            return said("Choose at least one deck.");
        }
        let from = opened.from.clone();
        Run::start(self, from, Job::Anki(opened.clone(), choice))
    }

    pub fn bring_table(
        self: &Arc<Self>,
        table: &Arc<Table>,
        shape: table::Shape,
    ) -> Result<Arc<Run>> {
        let from = table.name.clone();
        Run::start(self, from, Job::Table(table.clone(), shape))
    }

    /// Writes a file for Anki, in the background.
    pub fn send(self: &Arc<Self>, to: PathBuf, options: export::Options) -> Result<Arc<Run>> {
        if options.decks.as_ref().is_some_and(HashSet::is_empty) {
            return said("Choose at least one deck.");
        }
        if options.cards.as_ref().is_some_and(HashSet::is_empty) {
            return said("Choose at least one card.");
        }
        Run::start(self, String::new(), Job::Export(to, options))
    }

    /// Bytes of the pictures and sounds in these decks.
    pub fn media_of(&self, decks: Vec<i64>) -> Result<u64> {
        self.read(move |db| {
            let decks = serde_json::to_string(&decks)?;
            let sql = "SELECT coalesce(sum(size),0) FROM media WHERE hash IN
                (SELECT m.value FROM notes n, json_each(n.media) m WHERE n.id IN
                 (SELECT note FROM cards WHERE deck IN (SELECT value FROM json_each(?1))))";
            Ok(db.query_row(sql, [decks], |r| r.get(0))?)
        })
    }

    /// Bytes of the pictures and sounds in these cards.
    pub fn media_of_cards(&self, cards: Vec<i64>) -> Result<u64> {
        self.read(move |db| {
            let cards = serde_json::to_string(&cards)?;
            let sql = "SELECT coalesce(sum(size),0) FROM media WHERE hash IN
                (SELECT m.value FROM notes n, json_each(n.media) m WHERE n.id IN
                 (SELECT note FROM cards WHERE id IN (SELECT value FROM json_each(?1))))";
            Ok(db.query_row(sql, [cards], |r| r.get(0))?)
        })
    }

    /// The import that is going on, or whose report wasn't closed yet.
    pub fn run(&self) -> Option<Arc<Run>> {
        lock(&self.bringing).clone()
    }

    /// The user has seen the report.
    pub fn close_run(&self) {
        let mut run = lock(&self.bringing);
        if run.as_ref().is_some_and(|r| !r.is_running()) {
            *run = None;
        }
    }

    /// Goes on with the pictures of an import that was cut off, or clears up
    /// after it. Once, when the cards were opened.
    pub fn go_on(self: &Arc<Self>) -> Result<()> {
        let rest = self.read(import::unfinished_media)?;
        let there = |o: &Origin| match o {
            Origin::File(path) => path.is_file(),
            Origin::Collection { copy, media } => copy.is_file() && media.is_dir(),
        };
        match rest {
            Some(origin) if there(&origin) => {
                Run::start(self, String::new(), Job::Rest(origin)).map(drop)
            }
            Some(_) => self.write(import::forget_media),
            None => {
                if lock(&self.bringing).is_none() {
                    let _ = std::fs::remove_dir_all(&self.places.work);
                }
                Ok(())
            }
        }
    }
}

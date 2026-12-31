//! Cards from Anki: first [`look`], then [`import`], and [`media`] after it.
//!
//! Importing a file again joins both sides. Notes are the same if their guid
//! is, reviews if card and time are. What changed only in Anki is taken over,
//! what changed only here stays, and of what changed in both ours stays and
//! is listed. Nothing is deleted.

use super::collection::{Collection, text, whole};
use super::kinds::{self, Known};
use super::package::{Origin, Package};
use super::{Stage, Watch, tell};
use crate::day::{DAY, Today};
use crate::fit::ENOUGH;
use crate::memory::Models;
use crate::rules::Rules;
use crate::store::{
    Act, Card, Deck, How, Kind, Look, Note, Phase, Review, Role, Store, anki_id, get, id_at,
    made_at, now_ms,
};
use crate::{Error, Result, media as files, said, search};
use hanstat_reading_core::extract::{epub::script_lang, latin_detect::detect_latin_lang};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Local time: minutes ahead of UTC at a moment.
pub type Offset<'a> = &'a dyn Fn(i64) -> i32;

/// The package whose pictures and sounds are still to be copied.
const COPYING: &str = "import.media";

#[derive(Clone, Debug, PartialEq)]
pub struct DeckInfo {
    pub id: i64,
    pub path: Vec<String>,
    pub cards: u32,
    pub reviews: u32,
    /// Pictures and sounds, each counted in one deck only, and their size.
    pub media: u32,
    pub media_size: u64,
    /// A guess from the text, for the user to check.
    pub lang: Option<Lang>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KindInfo {
    pub id: i64,
    pub name: String,
    pub notes: u32,
    /// `None`: the user should look at its fields.
    pub known: Option<Known>,
}

/// What is in a file. Nothing has been written yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// Those with cards, by name.
    pub decks: Vec<DeckInfo>,
    pub kinds: Vec<KindInfo>,
    pub notes: u32,
    /// Those that are here already.
    pub notes_here: u32,
    pub cards: u32,
    pub reviews: u32,
    /// Reviews of cards that were deleted in Anki.
    pub reviews_alone: u32,
    /// Pictures and sounds that notes use, and their size.
    pub media: u32,
    pub media_size: u64,
}

pub struct Options {
    /// Ids in Anki. `None`: all.
    pub decks: Option<HashSet<i64>>,
    /// Dates and history. Without them the cards start as new ones.
    pub schedule: bool,
    /// Also notes the user has deleted here.
    pub deleted: bool,
    /// Guids of notes that changed in both, of which Anki's is wanted.
    pub theirs: HashSet<String>,
    /// The language of a deck, by its id in Anki. Others are guessed.
    pub langs: HashMap<i64, Option<Lang>>,
    /// What the user says the fields of a note type hold, by its id in Anki.
    pub roles: HashMap<i64, Vec<Role>>,
    /// Where to keep a copy of the present cards first.
    pub backups: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            decks: None,
            schedule: true,
            deleted: false,
            theirs: HashSet::new(),
            langs: HashMap::new(),
            roles: HashMap::new(),
            backups: None,
        }
    }
}

/// Why a note was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The user has deleted it here.
    Deleted,
    /// It has no card.
    Empty,
    Damaged,
}

/// The most notes a report names one by one.
const NAMED: usize = 500;

/// A note that changed here and in Anki. Ours has stayed.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub note: i64,
    pub guid: String,
    pub theirs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub added: u32,
    pub updated: u32,
    pub unchanged: u32,
    /// Changed only here.
    pub ours: u32,
    pub conflicts: Vec<Conflict>,
    /// Left out: deleted here by the user, without a card, or damaged.
    pub deleted: u32,
    pub empty: u32,
    pub damaged: u32,
    /// The first of these, by what is in their first field.
    pub left_out: Vec<(Why, String)>,
    pub cards_added: u32,
    /// Got their dates or place from Anki.
    pub cards_updated: u32,
    pub reviews: u32,
    /// Of those, reviews of cards that are not in Anki any more.
    pub reviews_alone: u32,
    /// Notes from Anki in these decks that the file doesn't have.
    pub absent: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaReport {
    pub files: u32,
    pub size: u64,
    /// Names that notes use and the file doesn't have.
    pub missing: Vec<String>,
}

fn fields(joined: &str) -> impl Iterator<Item = &str> {
    joined.split('\u{1f}')
}

/// What a note is called in a list: its first field with any text.
fn titled(joined: &str) -> String {
    let mut plain = fields(joined).map(search::plain).filter(|f| !f.is_empty());
    let mut title: String = plain.next().unwrap_or_default();
    if let Some((end, _)) = title.char_indices().nth(60) {
        title.truncate(end);
        title.push('…');
    }
    title
}

/// The language of what is learned: from fields that hold it, not from the
/// English beside it.
fn language(collection: &Collection, notes: &[(i64, String)]) -> Option<Lang> {
    let (mut target, mut any) = (String::new(), String::new());
    for (kind, joined) in notes {
        let Some(kind) = collection.kinds.get(kind) else {
            continue;
        };
        use crate::store::Role::{Furigana, Meaning, Reading, Sentence, Word};
        let roles = kinds::guess(&kind.fields);
        for (field, role) in fields(joined).zip(roles) {
            let to = match role {
                Word | Sentence | Reading | Furigana => &mut target,
                Meaning => &mut any,
                _ => continue,
            };
            to.push_str(&search::plain(field));
            to.push('\n');
        }
    }
    let cjk = |s: &str| -> String {
        let of =
            |c: &char| matches!(*c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF);
        s.chars().filter(of).take(4000).collect()
    };
    for text in [target, any] {
        let own = cjk(&text);
        if own.chars().count() * 20 >= text.chars().count().max(20) {
            return Some(script_lang([own]));
        }
        if let Some(lang) = detect_latin_lang(&text.chars().take(4000).collect::<String>()) {
            return Some(lang);
        }
    }
    None
}

/// Of each deck. A card in a filtered deck belongs to another one.
fn languages(db: &Connection, c: &Collection) -> Result<HashMap<i64, Option<Lang>>> {
    let mut q = db.prepare(
        "SELECT n.mid,n.flds FROM notes n JOIN (SELECT DISTINCT nid FROM cards
         WHERE CASE WHEN odid<>0 THEN odid ELSE did END=?1 LIMIT 100) c ON n.id=c.nid",
    )?;
    let mut out = HashMap::new();
    for &deck in c.decks.keys() {
        let notes = q.query_map([deck], |r| Ok((whole(r, 0)?, text(r, 1)?)))?;
        let notes = notes.collect::<rusqlite::Result<Vec<_>>>()?;
        if !notes.is_empty() {
            out.insert(deck, language(c, &notes));
        }
    }
    Ok(out)
}

/// What is in the file, and how much of it is here already.
pub fn look(here: &Connection, package: &Package, offset: Offset) -> Result<Summary> {
    let db = &package.db;
    let c = Collection::read(db, offset)?;
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, u32>(0));
    let by = |sql: &str| -> Result<HashMap<i64, u32>> {
        let mut q = db.prepare(sql)?;
        let rows = q.query_map([], |r| Ok((whole(r, 0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    let langs = languages(db, &c)?;
    let sql = "SELECT CASE WHEN c.odid<>0 THEN c.odid ELSE c.did END,count(*)
               FROM revlog r JOIN cards c ON c.id=r.cid GROUP BY 1";
    let reviews = by(sql)?;
    let sql = "SELECT CASE WHEN odid<>0 THEN odid ELSE did END,count(*) FROM cards GROUP BY 1";
    let mut decks: Vec<DeckInfo> = by(sql)?
        .into_iter()
        .map(|(id, cards)| DeckInfo {
            id,
            path: c
                .decks
                .get(&id)
                .map_or_else(|| vec!["?".into()], |d| d.path.clone()),
            cards,
            reviews: reviews.get(&id).copied().unwrap_or(0),
            media: 0,
            media_size: 0,
            lang: langs.get(&id).copied().flatten(),
        })
        .collect();
    decks.sort_by(|a, b| a.path.cmp(&b.path));
    let mut kinds: Vec<KindInfo> = by("SELECT mid,count(*) FROM notes GROUP BY 1")?
        .into_iter()
        .filter_map(|(id, notes)| {
            let k = c.kinds.get(&id)?;
            Some(KindInfo {
                id,
                name: k.name.clone(),
                notes,
                known: kinds::known(&k.fields, &k.original),
            })
        })
        .collect();
    kinds.sort_by(|a, b| b.notes.cmp(&a.notes).then(a.name.cmp(&b.name)));

    let mut known = here.prepare("SELECT 1 FROM notes WHERE guid=?1")?;
    let (mut names, mut size, mut notes_here) = (HashSet::new(), 0, 0);
    let mut q = db.prepare(
        "SELECT guid,flds,(SELECT CASE WHEN odid<>0 THEN odid ELSE did END FROM cards WHERE nid=notes.id LIMIT 1) FROM notes",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        notes_here += u32::from(known.exists([text(r, 0)?])?);
        for name in files::names(&text(r, 1)?) {
            if let Some((name, bytes)) = there(package, &name)
                && names.insert(name)
            {
                size += bytes;
                let deck = whole(r, 2)?;
                if let Some(deck) = decks.iter_mut().find(|d| d.id == deck) {
                    deck.media += 1;
                    deck.media_size += bytes;
                }
            }
        }
    }
    Ok(Summary {
        decks,
        kinds,
        notes: count("SELECT count(*) FROM notes")?,
        notes_here,
        cards: count("SELECT count(*) FROM cards")?,
        reviews: count("SELECT count(*) FROM revlog")?,
        reviews_alone: count(
            "SELECT count(*) FROM revlog WHERE cid NOT IN (SELECT id FROM cards)",
        )?,
        media: names.len() as u32,
        media_size: size,
    })
}

/// The name in the package, and the size.
fn there(package: &Package, name: &str) -> Option<(String, u64)> {
    if let Some(size) = package.media_size(name) {
        return Some((name.to_owned(), size));
    }
    let name = files::unquoted(name)?;
    package.media_size(&name).map(|size| (name, size))
}

/// An entry of Anki's log. Small: there can be a million.
#[derive(Clone, Copy)]
struct Entry {
    /// Milliseconds, later our id.
    id: i64,
    card: i64,
    before: f32,
    after: f32,
    took: u32,
    day: i32,
    how: How,
    rating: u8,
    /// Belongs to a card that is imported, and isn't here yet.
    fresh: bool,
    joined: bool,
}

impl Entry {
    fn review(&self) -> Review {
        Review {
            id: self.id,
            card: self.card,
            day: self.day,
            how: self.how,
            rating: self.rating,
            took_ms: self.took,
            days_before: self.before.into(),
            days_after: self.after.into(),
            due_day: None,
        }
    }
}

/// Days, or below zero seconds.
fn days(interval: i64) -> f32 {
    if interval < 0 {
        (-interval) as f32 / 86_400.0
    } else {
        interval.min(100_000) as f32
    }
}

/// The whole log, by card and time.
fn log(db: &Connection, c: &Collection, starts: u16, offset: Offset) -> Result<Vec<Entry>> {
    let mut out: Vec<Entry> = vec![];
    let mut q = db.prepare("SELECT id,cid,ease,ivl,lastIvl,factor,time,type FROM revlog")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (id, card) = (whole(r, 0)?, whole(r, 1)?);
        // Without a time or a card it says nothing.
        if anki_id(id).is_none() || anki_id(card).is_none() {
            continue;
        }
        let (mut rating, factor, kind) = (whole(r, 2)?, whole(r, 5)?, whole(r, 7)?);
        if c.old_answers && matches!(kind, 0 | 2) && matches!(rating, 2 | 3) {
            rating += 1;
        }
        let how = match kind {
            4 if factor == 0 => How::Reset,
            4 | 5 => How::Manual,
            _ if !(1..=4).contains(&rating) => How::Manual,
            0 => How::Learn,
            2 => How::Relearn,
            // A filtered deck, there also only to practise.
            3 if factor == 0 => How::Practice,
            1 | 3 => How::Review,
            _ => How::Manual,
        };
        let answer = !matches!(how, How::Manual | How::Reset);
        out.push(Entry {
            id,
            card,
            before: days(whole(r, 4)?),
            after: days(whole(r, 3)?),
            took: whole(r, 6)?.clamp(0, 3_600_000) as u32,
            day: Today::day_at(id, starts, offset),
            how,
            rating: if answer { rating as u8 } else { 0 },
            fresh: true,
            joined: false,
        });
    }
    out.sort_unstable_by_key(|e| (e.card, e.id));
    let mut last: Option<Entry> = None;
    for e in &mut out {
        if e.how == How::Learn {
            // `before` 0 means here that the card was new. In Anki so does an
            // answer to a new card after others: it had been reset, which not
            // every version wrote down.
            let new = e.before == 0.0
                || last.is_none_or(|l| {
                    l.card != e.card || !matches!(l.how, How::Learn | How::Practice)
                });
            e.before = if new {
                0.0
            } else {
                e.before.max(1.0 / 86_400.0)
            };
        }
        last = Some(*e);
    }
    Ok(out)
}

/// A card as Anki has it.
struct Theirs {
    id: i64,
    note: i64,
    ord: u32,
    deck: i64,
    changed: i64,
    kind: i64,
    queue: i64,
    due: i64,
    days: i64,
    factor: i64,
    reps: u32,
    lapses: u32,
    flag: u8,
}

fn cards(db: &Connection) -> Result<Vec<Theirs>> {
    let mut q = db.prepare(
        "SELECT id,nid,ord,CASE WHEN odid<>0 THEN odid ELSE did END,mod,type,queue,
         CASE WHEN odid<>0 AND odue<>0 THEN odue ELSE due END,ivl,factor,reps,lapses,flags FROM cards ORDER BY nid,ord,id",
    )?;
    let rows = q.query_map([], |r| {
        Ok(Theirs {
            id: whole(r, 0)?,
            note: whole(r, 1)?,
            ord: whole(r, 2)?.clamp(0, 100_000) as u32,
            deck: whole(r, 3)?,
            changed: whole(r, 4)?,
            kind: whole(r, 5)?,
            queue: whole(r, 6)?,
            due: whole(r, 7)?,
            days: whole(r, 8)?,
            factor: whole(r, 9)?,
            reps: whole(r, 10)?.max(0) as u32,
            lapses: whole(r, 11)?.max(0) as u32,
            flag: (whole(r, 12)? & 7) as u8,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Where the parts of a note type are here.
#[derive(Clone)]
struct KindMap {
    id: i64,
    /// For each field, and each template, of theirs the number of ours.
    fields: Vec<usize>,
    templates: Vec<u32>,
    count: usize,
    cloze: bool,
}

/// The note type here that is the same as this one of a file.
pub(crate) fn ours(db: &Connection, theirs: &super::collection::Kind) -> Result<Option<Kind>> {
    let id = theirs.id;
    let of =
        |k: &Kind| k.original.get("id").and_then(Value::as_i64) == Some(id) || made_at(k.id) == id;
    let alike = |k: &Kind| {
        let shared = theirs
            .fields
            .iter()
            .filter(|f| k.fields.contains(f))
            .count();
        k.cloze == theirs.cloze && shared * 2 >= theirs.fields.len().min(k.fields.len())
    };
    Ok(Kind::all(db)?.into_iter().find(|k| of(k) && alike(k)))
}

struct Import<'a, 'b> {
    act: &'a Act<'b>,
    c: &'a Collection,
    options: &'a Options,
    today: &'a Today,
    starts: u16,
    offset: Offset<'a>,
    /// The time of everything that is written.
    now: i64,
    langs: HashMap<i64, Option<Lang>>,
    decks: HashMap<i64, i64>,
    kinds: HashMap<i64, KindMap>,
    models: Models,
    log: Vec<Entry>,
    /// Card in Anki -> its entries in `log`.
    of: HashMap<i64, std::ops::Range<usize>>,
    /// Cards with a history here.
    logged: HashSet<i64>,
    report: Report,
    /// Notes to be found by searching.
    index: Vec<i64>,
}

/// Brings the chosen cards here, in one step that can be undone.
pub fn import(
    store: &mut Store,
    package: &Package,
    options: &Options,
    today: &Today,
    offset: Offset,
    watch: Watch,
) -> Result<Report> {
    let c = Collection::read(&package.db, offset)?;
    if let Some(dir) = &options.backups {
        crate::backup::keep(store, dir, "import")?;
    }
    let mut langs = languages(&package.db, &c)?;
    langs.extend(options.langs.iter().map(|(&d, &l)| (d, l)));
    let mut rules = Rules::read(store)?;
    let user_set_day_starts = Rules::read_times(store)?.contains_key("day_starts")
        || rules.day_starts != Rules::default().day_starts;
    let has_revlog = options.schedule
        && package
            .db
            .prepare("SELECT 1 FROM revlog LIMIT 1")?
            .exists([])?;
    let adopted_rollover = if has_revlog
        && !user_set_day_starts
        && let Some(rollover) = c.rollover
        && rollover != rules.day_starts
    {
        rules.day_starts = rollover;
        true
    } else {
        false
    };
    let starts = rules.day_starts;
    let effective_today = if adopted_rollover {
        Today::new(today.now, starts, offset)
    } else {
        *today
    };
    store.roomy(|s| {
        s.act("Import from Anki", |act| {
            if adopted_rollover {
                rules.save(act)?;
                crate::today::rebucket_reviews(act, starts, offset)?;
            }
            let log = if options.schedule {
                log(&package.db, &c, starts, offset)?
            } else {
                vec![]
            };
            let mut of = HashMap::new();
            let mut from = 0;
            for part in log.chunk_by(|a, b| a.card == b.card) {
                of.insert(part[0].card, from..from + part.len());
                from += part.len();
            }
            let mut q = act.prepare("SELECT DISTINCT card FROM reviews")?;
            let logged = q
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut import = Import {
                act,
                c: &c,
                options,
                today: &effective_today,
                starts,
                offset,
                now: now_ms(),
                langs,
                decks: HashMap::new(),
                kinds: HashMap::new(),
                models: Models::read(act)?,
                log,
                of,
                logged,
                report: Report::default(),
                index: vec![],
            };
            let cards = cards(&package.db)?;
            let guids = import.notes(&package.db, &cards, watch)?;
            import.reviews(&cards, watch)?;
            import.absent(&guids)?;
            import.search(watch)?;
            Ok(import.report)
        })
    })
}

impl Import<'_, '_> {
    fn notes(
        &mut self,
        db: &Connection,
        cards: &[Theirs],
        watch: Watch,
    ) -> Result<HashSet<String>> {
        let all: usize = db.query_row("SELECT count(*) FROM notes", [], |r| r.get(0))?;
        let mut guids = HashSet::with_capacity(all);
        let mut q = db.prepare("SELECT id,guid,mid,mod,tags,flds FROM notes ORDER BY id")?;
        let mut rows = q.query([])?;
        let mut done = 0;
        while let Some(r) = rows.next()? {
            tell(watch, Stage::Notes, done, all)?;
            done += 1;
            let id = whole(r, 0)?;
            let mut guid = text(r, 1)?;
            let from = cards.partition_point(|c| c.note < id);
            let own = &cards[from..from + cards[from..].partition_point(|c| c.note == id)];
            let wanted: Vec<&Theirs> = own
                .iter()
                .filter(|c| {
                    self.options
                        .decks
                        .as_ref()
                        .is_none_or(|d| d.contains(&c.deck))
                })
                .collect();
            let left_out = |report: &mut Report, why| -> Result<()> {
                if report.left_out.len() < NAMED {
                    let title = titled(&text(r, 5)?);
                    report.left_out.push((why, title));
                }
                Ok(())
            };
            if own.is_empty() {
                self.report.empty += 1;
                left_out(&mut self.report, Why::Empty)?;
                continue;
            }
            if wanted.is_empty() {
                continue;
            }
            // Two notes with one guid can't come from Anki itself.
            if guid.is_empty() || guids.contains(&guid) {
                guid = format!("{guid}+{id}");
            }
            guids.insert(guid.clone());
            let kind = whole(r, 2)?;
            if !self.c.kinds.contains_key(&kind) || anki_id(id).is_none() {
                self.report.damaged += 1;
                left_out(&mut self.report, Why::Damaged)?;
                continue;
            }
            let kind = self.kind(kind)?;
            let mut values: Vec<Option<String>> = vec![None; kind.count];
            for (i, value) in fields(&text(r, 5)?).enumerate() {
                match kind.fields.get(i) {
                    Some(&at) => values[at] = Some(value.to_owned()),
                    // More than the note type has: keep the text.
                    None => {
                        let last =
                            values[*kind.fields.last().unwrap_or(&0)].get_or_insert_default();
                        last.push_str("<br>");
                        last.push_str(value);
                    }
                }
            }
            let tags = text(r, 4)?.split_whitespace().map(str::to_owned).collect();
            self.note(id, guid, whole(r, 3)?, &kind, values, tags, &wanted)?;
        }
        tell(watch, Stage::Notes, all, all)?;
        Ok(guids)
    }

    #[allow(clippy::too_many_arguments)]
    fn note(
        &mut self,
        id: i64,
        guid: String,
        changed: i64,
        kind: &KindMap,
        values: Vec<Option<String>>,
        tags: Vec<String>,
        cards: &[&Theirs],
    ) -> Result<()> {
        let newest = cards.iter().map(|c| c.changed).fold(changed, i64::max);
        let lang = self.langs.get(&cards[0].deck).copied().flatten();
        let Some(was) = Note::by_guid(self.act, &guid)? else {
            if !self.options.deleted && self.deleted("note", id)? {
                self.report.deleted += 1;
                if self.report.left_out.len() < NAMED {
                    let title = titled(
                        &values
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join("\u{1f}"),
                    );
                    self.report.left_out.push((Why::Deleted, title));
                }
                return Ok(());
            }
            let id = self.free("notes", id)?;
            let note = Note {
                id,
                guid,
                fields: values.into_iter().map(Option::unwrap_or_default).collect(),
                tags,
                imported: Some(newest),
                taken: Some(self.now),
                changed: self.now,
                ..Note::new(kind.id, lang, vec![])
            };
            self.act.put_note_later(note)?;
            self.index.push(id);
            self.report.added += 1;
            for card in cards {
                self.add_card(id, card, kind, lang)?;
            }
            return Ok(());
        };

        // Which side changed since the last import.
        let theirs_new = was.imported.is_none_or(|i| changed > i);
        let ours_new = was.imported.is_none() || was.times.values().any(|&t| Some(t) > was.taken);
        let mut note = was.clone();
        note.kind = kind.id;
        note.fields
            .resize(kind.count.max(note.fields.len()), String::new());
        for (to, value) in note.fields.iter_mut().zip(&values) {
            if let Some(value) = value {
                to.clone_from(value);
            }
        }
        note.tags = tags;
        let filled = |f: &[String]| f.iter().rposition(|f| !f.is_empty()).map_or(0, |i| i + 1);
        let same = note.kind == was.kind
            && note.tags == was.tags
            && note.fields[..filled(&note.fields)] == was.fields[..filled(&was.fields)];
        let mut written = false;
        if same {
            self.report.unchanged += 1;
        } else if theirs_new && (!ours_new || self.options.theirs.contains(&guid)) {
            note.imported = Some(newest);
            let id = note.id;
            self.act.put_note_later(note)?;
            self.index.push(id);
            self.report.updated += 1;
            written = true;
        } else if theirs_new {
            self.report.conflicts.push(Conflict {
                note: was.id,
                guid,
                theirs: note.fields,
            });
        } else if ours_new {
            self.report.ours += 1;
        } else {
            self.report.unchanged += 1;
        }

        let mut left = Card::of_note(self.act, was.id)?;
        // An export moves an id on if another card has its millisecond, and
        // then it can be the one of the card beside it. So the ids of cards
        // made here say something only if all of them are there.
        let times: HashSet<i64> = left.iter().map(|c| made_at(c.id)).collect();
        let sure =
            times.len() == left.len() && times.iter().all(|t| cards.iter().any(|c| c.id == *t));
        let mut later = vec![];
        for card in cards {
            // The same card may have become another number.
            let ord = Self::ord(card, kind);
            let by_id = left
                .iter()
                .position(|c| made_at(c.id) == card.id && (sure || anki_id(card.id) == Some(c.id)));
            match by_id.or_else(|| left.iter().position(|c| c.ord == ord)) {
                Some(i) => {
                    let ours = left.swap_remove(i);
                    written |= self.merge_card(ours, card, ord, &was, &left)?;
                }
                None => later.push(card),
            }
        }
        for card in later {
            let taken = left.iter().any(|c| c.ord == Self::ord(card, kind));
            if !taken && (self.options.deleted || !self.deleted("card", card.id)?) {
                self.add_card(was.id, card, kind, was.lang)?;
                written = true;
            }
        }
        if written || was.imported.is_none_or(|i| newest > i) {
            // A conflict stays one until the user decides.
            let open = !same && theirs_new && ours_new && !self.options.theirs.contains(&was.guid);
            if !open || was.imported.is_none() {
                self.act.prepare_cached(
                    "UPDATE notes SET imported=max(coalesce(imported,0),?2),taken=max(?3,changed,
                     (SELECT max(changed) FROM cards WHERE note=?1)) WHERE id=?1",
                )?
                .execute(params![was.id, newest, self.now])?;
            }
        }
        Ok(())
    }

    fn ord(card: &Theirs, kind: &KindMap) -> u32 {
        if kind.cloze {
            card.ord
        } else {
            kind.templates
                .get(card.ord as usize)
                .copied()
                .unwrap_or(card.ord)
        }
    }

    /// The user deleted what has this id in Anki.
    fn deleted(&self, what: &str, id: i64) -> Result<bool> {
        let Some(from) = anki_id(id) else {
            return Ok(false);
        };
        let sql = "SELECT 1 FROM gone g WHERE id BETWEEN ?1 AND ?1+1048575 AND what=?2
                   AND NOT EXISTS(SELECT 1 FROM gone WHERE id=g.id AND what=?2||' undone')";
        Ok(self.act.prepare_cached(sql)?.exists(params![from, what])?)
    }

    /// The id here, or a new one from the same time if another has it.
    fn free(&self, table: &str, id: i64) -> Result<i64> {
        let Some(ours) = anki_id(id) else {
            return said("A card in this file has an impossible number.");
        };
        let sql = format!("SELECT 1 FROM {table} WHERE id=?1");
        let taken = self.act.prepare_cached(&sql)?.exists([ours])?;
        Ok(if taken { id_at(id) } else { ours })
    }

    fn add_card(
        &mut self,
        note: i64,
        theirs: &Theirs,
        kind: &KindMap,
        lang: Option<Lang>,
    ) -> Result<()> {
        let id = self.free("cards", theirs.id)?;
        let deck = self.deck(theirs.deck)?;
        let new = Card {
            id,
            changed: self.now,
            ..Card::new(note, Self::ord(theirs, kind), deck)
        };
        let (_, card) = self.state(new, theirs, lang)?;
        self.act.put_card(&card)?;
        self.report.cards_added += 1;
        Ok(())
    }

    /// Joins the logs of both sides. Then the side with the last answer says
    /// when the card comes back; without a new answer Anki does, unless the
    /// card was changed here.
    fn merge_card(
        &mut self,
        ours: Card,
        theirs: &Theirs,
        ord: u32,
        note: &Note,
        others: &[Card],
    ) -> Result<bool> {
        let last = |log: &[Review]| log.last().map_or(0, |r| made_at(r.id));
        let own = Review::of_card(self.act, ours.id)?;
        let (joined, card) = self.state(ours.clone(), theirs, note.lang)?;
        let answered_there = last(&joined) > last(&own);
        let untouched = note.taken.is_some_and(|t| ours.changed <= t);
        let changed_there = note.imported.is_none_or(|i| theirs.changed > i);
        let mut to = ours.clone();
        if !others.iter().any(|c| c.ord == ord) {
            to.ord = ord;
        }
        if self.options.schedule && (answered_there || untouched && changed_there) {
            to = Card {
                ord: to.ord,
                deck: ours.deck,
                reps: ours.reps.max(card.reps),
                lapses: ours.lapses.max(card.lapses),
                ..card.clone()
            };
        }
        if untouched && changed_there {
            to.deck = self.deck(theirs.deck)?;
            to.paused = card.paused;
            to.flag = card.flag;
        } else {
            to.paused = ours.paused;
            to.flag = ours.flag;
        }
        // New entries that are older than ours still say something.
        if joined.len() > own.len() && to.due_day.is_some() {
            to.memory = card.memory.or(to.memory);
        }
        to.changed = ours.changed;
        if to == ours {
            return Ok(false);
        }
        let only_memory = Card {
            memory: ours.memory,
            ..to.clone()
        } == ours;
        to.changed = self.now.max(ours.changed + 1);
        self.act.put_card(&to)?;
        self.report.cards_updated += u32::from(!only_memory);
        Ok(true)
    }

    /// Its entries in the log, joined with ours, and `card` with what Anki
    /// says about it.
    fn state(
        &mut self,
        mut card: Card,
        theirs: &Theirs,
        lang: Option<Lang>,
    ) -> Result<(Vec<Review>, Card)> {
        card.deck = card.deck.max(0);
        card.paused = theirs.queue == -1;
        card.flag = theirs.flag;
        if !self.options.schedule {
            card.place = theirs.id;
            return Ok((vec![], card));
        }
        let log = self.join(theirs.id, card.id)?;
        if theirs.kind == 0 {
            // From many decks, by their own numbers.
            card.place = theirs.due.clamp(0, i64::from(i32::MAX));
            (card.due_day, card.due_at, card.last_at) = (None, None, None);
            (card.days, card.memory, card.reps, card.lapses) = (0.0, None, 0, 0);
            card.phase = Phase::Review;
            return Ok((log, card));
        }
        let (day, at) = self.c.due(theirs.due, self.starts, self.offset);
        card.due_day = Some(day);
        card.due_at = at.filter(|_| day == self.today.day);
        card.days = if theirs.kind == 2 {
            days(theirs.days).into()
        } else {
            0.0
        };
        (card.reps, card.lapses) = (theirs.reps, theirs.lapses);
        card.phase = match theirs.kind {
            1 => Phase::Learning(0),
            3 => Phase::Relearning(0),
            _ => Phase::Review,
        };
        let answered = log.iter().rev().find(|r| crate::memory::counts(r));
        // Without a history: the interval before the day it is due, at noon.
        let guess = self.today.start + i64::from(day - self.today.day) * DAY + DAY / 3
            - (card.days * DAY as f64) as i64;
        card.last_at = Some(answered.map_or(guess.min(self.today.now), |r| made_at(r.id)));
        if theirs.kind != 2 && card.due_at.is_none() {
            // Still being learned, with a step over night.
            let last = card.last_at.map_or(day, |at| self.today.day_of(at));
            card.days = f64::from((day - last).max(1));
        }
        let model = self.models.of(lang);
        let ease = if theirs.factor > 0 {
            theirs.factor as f64 / 1000.0
        } else {
            2.5
        };
        card.memory = match model.replay(&log)? {
            Some(m) => Some(m),
            None => Some(model.guess_with_ease(card.days, ease)?),
        };
        Ok((log, card))
    }

    /// The log of a card from both sides. What is here already is marked so.
    fn join(&mut self, theirs: i64, ours: i64) -> Result<Vec<Review>> {
        let Some(range) = self.of.get(&theirs).cloned() else {
            return Review::of_card(self.act, ours);
        };
        let entries = &mut self.log[range];
        for e in entries.iter_mut() {
            // Once only.
            if !e.joined {
                (e.id, e.card, e.joined) = (e.id << 20, ours, true);
            }
        }
        let mut all = if self.logged.contains(&ours) {
            Review::of_card(self.act, ours)?
        } else {
            vec![]
        };
        let here = all.len();
        for e in entries {
            // Nobody answers one card twice in a second. Ours have finer
            // ids than Anki, and one that was moved by a millisecond in an
            // export is still the same.
            let same =
                |r: &Review| (made_at(r.id) - made_at(e.id)).abs() < 1000 && r.rating == e.rating;
            let near = all[..here].partition_point(|r| made_at(r.id) <= made_at(e.id) - 1000);
            let mut close = all[near..here]
                .iter()
                .take_while(|r| made_at(r.id) < made_at(e.id) + 1000);
            e.fresh = !close.any(same);
            if e.fresh {
                all.push(e.review());
            }
        }
        all.sort_by_key(|r| r.id);
        Ok(all)
    }

    fn reviews(&mut self, cards: &[Theirs], watch: Watch) -> Result<()> {
        // Of deleted cards only when everything is imported: nobody knows
        // from which deck they were.
        let there: HashSet<i64> = cards.iter().map(|c| c.id).collect();
        let mut main: HashMap<Option<Lang>, u32> = HashMap::new();
        for c in cards {
            *main
                .entry(self.langs.get(&c.deck).copied().flatten())
                .or_default() += 1;
        }
        let main = main
            .into_iter()
            .max_by_key(|&(l, n)| (n, l.map(Lang::tag)))
            .and_then(|(l, _)| l);
        let alone: Vec<i64> = if self.options.decks.is_none() {
            self.of
                .keys()
                .copied()
                .filter(|c| !there.contains(c))
                .collect()
        } else {
            vec![]
        };
        let mut added = HashSet::new();
        for card in alone {
            let Some(ours) = anki_id(card) else { continue };
            self.join(card, ours)?;
            added.insert(ours);
            // For the language they count for. The user didn't delete them
            // here, so a later import may bring the cards back.
            let sql = "INSERT INTO gone SELECT ?1,?2,?3,?4 WHERE NOT EXISTS(SELECT 1 FROM cards WHERE id=?1)
                       ON CONFLICT(id,what) DO NOTHING";
            for what in ["card", "card undone"] {
                let known = self.logged.contains(&ours);
                if !known {
                    self.act.prepare_cached(sql)?.execute(params![
                        ours,
                        what,
                        self.now,
                        main.map(Lang::tag)
                    ])?;
                }
            }
        }
        let mut entries: Vec<Entry> = std::mem::take(&mut self.log);
        entries.retain(|e| e.joined && e.fresh);
        // The table is sorted by time: writing in that order is much faster.
        entries.sort_unstable_by_key(|e| e.id);
        let all = entries.len();
        let mut q = self.act.prepare("SELECT card FROM reviews WHERE id=?1")?;
        for (n, some) in entries.chunks(1024).enumerate() {
            tell(watch, Stage::Reviews, n * 1024, all)?;
            let mut fresh = Vec::with_capacity(some.len());
            for e in some {
                let mut r = e.review();
                let other: Option<i64> = q.query_row([r.id], |r| r.get(0)).optional()?;
                if other == Some(r.card) {
                    continue;
                }
                if other.is_some() {
                    // Two cards at one moment, from two collections. The same
                    // number again at the next import.
                    let part = (r.card >> 20) ^ r.card;
                    r.id += part.rem_euclid((1 << 20) - 1) + 1;
                }
                self.report.reviews_alone += u32::from(added.contains(&r.card));
                fresh.push(r);
            }
            self.report.reviews += self.act.put_reviews(&fresh)? as u32;
        }
        tell(watch, Stage::Reviews, all, all)?;
        if self.report.reviews >= ENOUGH {
            // Fit FSRS-7 now, not in a week.
            self.act
                .execute("DELETE FROM meta WHERE key LIKE 'fitted.%'", [])?;
        }
        Ok(())
    }

    fn deck(&mut self, id: i64) -> Result<i64> {
        if let Some(&ours) = self.decks.get(&id) {
            return Ok(ours);
        }
        let lang = self.langs.get(&id).copied().flatten();
        let path = match self.c.decks.get(&id) {
            Some(d) if !d.filtered => d.path.clone(),
            _ => vec!["Anki".to_owned()],
        };
        let all = Deck::all(self.act)?;
        // The number first: the user may have renamed the deck here. Every
        // Anki has a deck 1.
        let same = |d: &&Deck| id != 1 && made_at(d.id) == id;
        let ours = match all.iter().find(same) {
            Some(d) => d.id,
            None => {
                let mut parent = None;
                for (depth, name) in path.iter().enumerate() {
                    let here = Deck::all(self.act)?;
                    let there = here.iter().find(|d| {
                        d.parent == parent && d.name.to_lowercase() == name.to_lowercase()
                    });
                    parent = Some(match there {
                        Some(d) => d.id,
                        None => {
                            let own = depth + 1 == path.len();
                            let theirs = self.c.decks.values().find(|d| d.path == path[..=depth]);
                            let id = theirs.map_or_else(now_ms, |d| d.id);
                            let deck = Deck {
                                id: self.free("decks", id)?,
                                parent,
                                name: name.clone(),
                                lang: if own { lang } else { None },
                                options: serde_json::Map::new(),
                                place: 0,
                                paused: false,
                                times: BTreeMap::new(),
                                changed: self.now,
                            };
                            self.act.put_deck(deck.clone())?;
                            deck.id
                        }
                    });
                }
                parent.unwrap_or_default()
            }
        };
        self.decks.insert(id, ours);
        Ok(ours)
    }

    /// The note type here. Fields and templates are never taken away or put
    /// in another order: the notes that are here count on it.
    fn kind(&mut self, id: i64) -> Result<KindMap> {
        if let Some(map) = self.kinds.get(&id) {
            return Ok(map.clone());
        }
        let theirs = &self.c.kinds[&id];
        let ours = ours(self.act, theirs)?;
        let chosen = self.options.roles.get(&id);
        let chosen = chosen.filter(|r| r.len() == theirs.fields.len());
        let map = match ours {
            None => {
                let kind = Kind {
                    id: self.free("kinds", id)?,
                    name: theirs.name.clone(),
                    cloze: theirs.cloze,
                    fields: theirs.fields.clone(),
                    roles: match chosen {
                        Some(roles) => roles.clone(),
                        None => kinds::guess(&theirs.fields),
                    },
                    templates: theirs.templates.clone(),
                    css: theirs.css.clone(),
                    look: match chosen {
                        Some(_) if !theirs.cloze => Look::Fields,
                        _ => Look::Auto,
                    },
                    original: theirs.original.clone(),
                    changed: self.now,
                };
                self.act.put_kind(&kind)?;
                KindMap {
                    id: kind.id,
                    fields: (0..kind.fields.len()).collect(),
                    templates: (0..kind.templates.len() as u32).collect(),
                    count: kind.fields.len(),
                    cloze: kind.cloze,
                }
            }
            Some(was) => {
                let mut kind = was.clone();
                let of = |k: &Value| k.get("mod").and_then(Value::as_i64).unwrap_or(0);
                let newer = theirs.changed > of(&kind.original);
                let roles = kinds::guess(&theirs.fields);
                let mut fields = vec![];
                for (i, name) in theirs.fields.iter().enumerate() {
                    // Anki numbers fields, so a renamed one is still known.
                    let known = numbered(&theirs.original, |f| f["name"] == **name)
                        .and_then(|n| numbered_name(&kind.original, n));
                    let at = kind.fields.iter().position(|f| f == name).or_else(|| {
                        let old = known?;
                        kind.fields.iter().position(|f| *f == old)
                    });
                    fields.push(match at {
                        Some(at) => {
                            if newer {
                                kind.fields[at].clone_from(name);
                            }
                            at
                        }
                        None => {
                            kind.fields.push(name.clone());
                            kind.roles.push(roles[i]);
                            kind.fields.len() - 1
                        }
                    });
                }
                let mut templates = vec![];
                for t in &theirs.templates {
                    let at = kind.templates.iter().position(|o| o.name == t.name);
                    let at = at.unwrap_or_else(|| {
                        kind.templates.push(t.clone());
                        kind.templates.len() - 1
                    });
                    if newer {
                        kind.templates[at].clone_from(t);
                    }
                    templates.push(at as u32);
                }
                if newer {
                    let media = kind.original.get("media").cloned();
                    kind.original.clone_from(&theirs.original);
                    if let (Some(media), Some(o)) = (media, kind.original.as_object_mut()) {
                        o.insert("media".into(), media);
                    }
                    kind.css.clone_from(&theirs.css);
                }
                if let Some(roles) = chosen {
                    for (at, role) in fields.iter().zip(roles) {
                        kind.roles[*at] = *role;
                    }
                    if !kind.cloze {
                        kind.look = Look::Fields;
                    }
                }
                if kind != was {
                    self.act.put_kind(&kind)?;
                }
                KindMap {
                    id: kind.id,
                    fields,
                    templates,
                    count: kind.fields.len(),
                    cloze: kind.cloze,
                }
            }
        };
        self.kinds.insert(id, map.clone());
        Ok(map)
    }

    fn absent(&mut self, guids: &HashSet<String>) -> Result<()> {
        let mut q = self.act.prepare(
            "SELECT DISTINCT n.id,n.guid FROM cards c JOIN notes n ON n.id=c.note
             WHERE c.deck=?1 AND n.imported IS NOT NULL ORDER BY n.id",
        )?;
        let mut absent = std::collections::BTreeSet::new();
        for deck in self.decks.values() {
            let mut rows = q.query([deck])?;
            while let Some(r) = rows.next()? {
                if !guids.contains(&r.get::<_, String>(1)?) {
                    absent.insert(r.get(0)?);
                }
            }
        }
        self.report.absent = absent.into_iter().collect();
        Ok(())
    }

    fn search(&mut self, watch: Watch) -> Result<()> {
        let all = self.index.len();
        for (done, &id) in self.index.iter().enumerate() {
            tell(watch, Stage::Search, done, all)?;
            search::index(self.act, id, Note::read(self.act, id)?.as_ref())?;
        }
        tell(watch, Stage::Search, all, all)
    }
}

fn numbered(original: &Value, of: impl Fn(&Value) -> bool) -> Option<i64> {
    let field = original.get("flds")?.as_array()?.iter().find(|f| of(f))?;
    field.get("id")?.as_i64()
}

fn numbered_name(original: &Value, number: i64) -> Option<String> {
    let mut fields = original.get("flds")?.as_array()?.iter();
    let field = fields.find(|f| f.get("id").and_then(Value::as_i64) == Some(number))?;
    Some(field.get("name")?.as_str()?.to_owned())
}

/// Before [`media`] begins, so that it goes on after a restart: the package
/// must still be there then.
pub fn begin_media(store: &mut Store, from: &Origin) -> Result<()> {
    let from = serde_json::to_string(from)?;
    store.write(|act| act.set(COPYING, &from))
}

/// The package whose pictures and sounds were not copied to the end.
pub fn unfinished_media(db: &Connection) -> Result<Option<Origin>> {
    Ok(get(db, COPYING)?.and_then(|o| serde_json::from_str(&o).ok()))
}

/// The user doesn't want the rest, or the package is gone.
pub fn forget_media(store: &mut Store) -> Result<()> {
    store.write(|act| {
        act.execute("DELETE FROM meta WHERE key=?1", [COPYING])?;
        Ok(())
    })
}

/// The pictures and sounds that are still to be copied, and who uses them.
/// Copying needs no database of ours, so answers are saved in between.
pub struct Copying {
    /// Name in the package -> notes with the name they use.
    users: BTreeMap<String, Vec<(i64, String)>>,
    /// Name in the package -> note types whose templates use it.
    kinds: BTreeMap<String, Vec<i64>>,
    names: Vec<String>,
    at: usize,
    pub report: MediaReport,
}

/// Some of them, on the disk and not yet in the database.
pub struct Copied {
    files: Vec<(String, files::Stored)>,
    names: usize,
}

impl Copying {
    pub fn find(db: &Connection, package: &Package, offset: Offset) -> Result<Self> {
        let mut users: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
        let mut missing = std::collections::BTreeSet::new();
        let mut q = package.db.prepare("SELECT guid,id FROM notes")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let guid = text(r, 0)?;
            let mut note = Note::by_guid(db, &guid)?;
            if note.is_none() {
                note = Note::by_guid(db, &format!("{guid}+{}", whole(r, 1)?))?;
            }
            let Some(note) = note else { continue };
            for name in note.fields.iter().flat_map(|f| files::names(f)) {
                if note.media.contains_key(&name) {
                    continue;
                }
                match there(package, &name) {
                    Some((file, _)) => users.entry(file).or_default().push((note.id, name)),
                    None => {
                        missing.insert(name);
                    }
                }
            }
        }
        let kinds = template_media(db, package, offset)?;
        let mut names: Vec<String> = users.keys().cloned().collect();
        names.extend(kinds.keys().filter(|k| !users.contains_key(*k)).cloned());
        Ok(Self {
            users,
            kinds,
            names,
            at: 0,
            report: MediaReport {
                missing: missing.into_iter().collect(),
                ..MediaReport::default()
            },
        })
    }

    /// How many are still to come.
    pub fn left(&self) -> usize {
        self.names.len() - self.at
    }

    /// Copies the next ones. `None`: all are there.
    pub fn copy(&self, package: &mut Package, dir: &Path, watch: Watch) -> Result<Option<Copied>> {
        let batch = &self.names[self.at..self.names.len().min(self.at + 200)];
        if batch.is_empty() {
            return Ok(None);
        }
        let files = copy(package, dir, batch, &mut |done| {
            if watch(Stage::Media, self.at + done, self.names.len()) {
                Ok(())
            } else {
                Err(Error::Cancelled)
            }
        })?;
        Ok(Some(Copied {
            files,
            names: batch.len(),
        }))
    }

    pub fn save(&mut self, store: &mut Store, copied: &Copied) -> Result<()> {
        store.write(|act| {
            let mut notes: BTreeMap<i64, Vec<(&str, &str)>> = BTreeMap::new();
            let mut of_kinds: BTreeMap<i64, Vec<(&str, &str)>> = BTreeMap::new();
            for (name, file) in &copied.files {
                files::add(act, file)?;
                for (note, called) in self.users.get(name).into_iter().flatten() {
                    notes.entry(*note).or_default().push((called, &file.hash));
                }
                for kind in self.kinds.get(name).into_iter().flatten() {
                    of_kinds.entry(*kind).or_default().push((name, &file.hash));
                }
            }
            let now = now_ms();
            for (id, files) in notes {
                let Some(mut note) = Note::read(act, id)? else {
                    continue;
                };
                note.media
                    .extend(files.iter().map(|(n, h)| (n.to_string(), h.to_string())));
                act.prepare_cached(
                    "UPDATE notes SET media=?2, changed=max(changed+1,?3) WHERE id=?1",
                )?
                .execute(params![id, serde_json::to_string(&note.media)?, now])?;
            }
            for (id, files) in of_kinds {
                let Some(mut kind) = Kind::read(act, id)? else {
                    continue;
                };
                if let Some(o) = kind.original.as_object_mut() {
                    let media = o
                        .entry("media")
                        .or_insert_with(|| Value::Object(Default::default()));
                    for (name, hash) in files {
                        media[name] = hash.into();
                    }
                    act.execute(
                        "UPDATE kinds SET original=?2, changed=max(changed+1,?3) WHERE id=?1",
                        params![id, serde_json::to_string(&kind.original)?, now],
                    )?;
                }
            }
            Ok(())
        })?;
        let batch = &self.names[self.at..self.at + copied.names];
        let had: HashSet<&String> = copied.files.iter().map(|s| &s.0).collect();
        let gone = batch.iter().filter(|n| !had.contains(n));
        self.report.missing.extend(gone.cloned());
        self.report.files += copied.files.len() as u32;
        self.report.size += copied.files.iter().map(|f| f.1.size).sum::<u64>();
        self.at += copied.names;
        Ok(())
    }
}

/// Copies the pictures and sounds of the notes that are here. Cards can be
/// studied meanwhile. What was copied stays if it is stopped, and is not
/// copied twice.
pub fn media(
    store: &mut Store,
    package: &mut Package,
    dir: &Path,
    offset: Offset,
    watch: Watch,
) -> Result<MediaReport> {
    let mut copying = Copying::find(store, package, offset)?;
    while let Some(copied) = copying.copy(package, dir, watch)? {
        copying.save(store, &copied)?;
    }
    let all = copying.names.len();
    tell(watch, Stage::Media, all, all)?;
    forget_media(store)?;
    Ok(copying.report)
}

/// Fonts and scripts of templates, for going back to Anki -> note types here.
fn template_media(
    db: &Connection,
    package: &Package,
    offset: Offset,
) -> Result<BTreeMap<String, Vec<i64>>> {
    let c = Collection::read(&package.db, offset)?;
    let ours: Vec<(Kind, String)> = Kind::all(db)?
        .into_iter()
        .filter(|k| {
            k.original
                .get("id")
                .and_then(Value::as_i64)
                .is_some_and(|id| c.kinds.contains_key(&id))
        })
        .map(|k| {
            let parts = k
                .templates
                .iter()
                .flat_map(|t| [t.question.as_str(), &t.answer]);
            let all = parts.chain([k.css.as_str()]).collect::<Vec<_>>().join("\n");
            (k, all)
        })
        .collect();
    let mut out = BTreeMap::new();
    for name in package.template_media() {
        let named = |k: &&(Kind, String)| k.1.contains(&name);
        let mut kinds: Vec<&(Kind, String)> = ours.iter().filter(named).collect();
        if kinds.is_empty() && !package.is_folder() {
            // A script of a script. A package holds only what it needs.
            kinds = ours.iter().collect();
        }
        kinds.retain(|k| k.0.original["media"].get(&name).is_none());
        if !kinds.is_empty() {
            out.insert(name, kinds.iter().map(|k| k.0.id).collect());
        }
    }
    Ok(out)
}

/// Reads one file after the other and writes four at a time: the disk makes
/// each one wait.
fn copy(
    package: &mut Package,
    dir: &Path,
    names: &[String],
    tell: &mut dyn FnMut(usize) -> Result<()>,
) -> Result<Vec<(String, files::Stored)>> {
    use std::sync::{Mutex, mpsc::sync_channel};
    let (to, from) = sync_channel::<(String, Vec<u8>)>(4);
    let from = Mutex::new(from);
    let done = Mutex::new(vec![]);
    std::thread::scope(|s| {
        let work = || -> Result<()> {
            let mut result = Ok(());
            loop {
                let next = from.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok((name, bytes)) = next else {
                    return result;
                };
                // After an error the rest is only taken away, so that nobody
                // waits for a place in the queue.
                if result.is_ok() {
                    match files::write(dir, &name, &bytes) {
                        Ok(f) => done
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((name, f)),
                        Err(e) => result = Err(e),
                    }
                }
            }
        };
        let workers: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        let mut read = || -> Result<()> {
            for (i, name) in names.iter().enumerate() {
                tell(i)?;
                if let Some(bytes) = package.media(name)?
                    && to.send((name.clone(), bytes)).is_err()
                {
                    break;
                }
            }
            Ok(())
        };
        let read = read();
        drop(to);
        for w in workers {
            w.join()
                .unwrap_or_else(|_| said("A picture could not be saved."))?;
        }
        read
    })?;
    Ok(done.into_inner().unwrap_or_else(|e| e.into_inner()))
}

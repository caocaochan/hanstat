//! Writes `.apkg` and `.colpkg`.
//!
//! The database inside is of version 11, which every Anki since 2.1 reads
//! and brings up to date itself. What differs is the package around it.

use super::import::Offset;
use super::{Stage, Watch, tell, wire};
use crate::backup::part;
use crate::day::Today;
use crate::rules::{Decks, Rules};
use crate::store::{Card, Deck, How, Kind, Note, Phase, Review, Role, Store, made_at, now_ms};
use crate::{Error, Result, media as files, search};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Debug)]
pub struct Options {
    /// Exactly these decks. `None`: all decks.
    pub decks: Option<HashSet<i64>>,
    /// Exactly these cards. `None`: all cards of the chosen decks.
    /// When both `decks` and `cards` are `None`, also the reviews of deleted cards.
    pub cards: Option<HashSet<i64>>,
    /// Dates and history.
    pub schedule: bool,
    pub media: bool,
    /// For Anki before 2.1.50 and other programs.
    pub older: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub notes: u32,
    pub cards: u32,
    pub reviews: u32,
    pub media: u32,
    /// Files that notes use and that are not on this device.
    pub missing: Vec<String>,
}

const SCHEMA: &str = "
CREATE TABLE col(id integer PRIMARY KEY, crt integer NOT NULL, mod integer NOT NULL, scm integer NOT NULL,
 ver integer NOT NULL, dty integer NOT NULL, usn integer NOT NULL, ls integer NOT NULL, conf text NOT NULL,
 models text NOT NULL, decks text NOT NULL, dconf text NOT NULL, tags text NOT NULL);
CREATE TABLE notes(id integer PRIMARY KEY, guid text NOT NULL, mid integer NOT NULL, mod integer NOT NULL,
 usn integer NOT NULL, tags text NOT NULL, flds text NOT NULL, sfld integer NOT NULL, csum integer NOT NULL,
 flags integer NOT NULL, data text NOT NULL);
CREATE TABLE cards(id integer PRIMARY KEY, nid integer NOT NULL, did integer NOT NULL, ord integer NOT NULL,
 mod integer NOT NULL, usn integer NOT NULL, type integer NOT NULL, queue integer NOT NULL, due integer NOT NULL,
 ivl integer NOT NULL, factor integer NOT NULL, reps integer NOT NULL, lapses integer NOT NULL,
 left integer NOT NULL, odue integer NOT NULL, odid integer NOT NULL, flags integer NOT NULL, data text NOT NULL);
CREATE TABLE revlog(id integer PRIMARY KEY, cid integer NOT NULL, usn integer NOT NULL, ease integer NOT NULL,
 ivl integer NOT NULL, lastIvl integer NOT NULL, factor integer NOT NULL, time integer NOT NULL, type integer NOT NULL);
CREATE TABLE graves(usn integer NOT NULL, oid integer NOT NULL, type integer NOT NULL);
CREATE INDEX ix_notes_usn ON notes(usn);
CREATE INDEX ix_cards_usn ON cards(usn);
CREATE INDEX ix_revlog_usn ON revlog(usn);
CREATE INDEX ix_cards_nid ON cards(nid);
CREATE INDEX ix_cards_sched ON cards(did, queue, due);
CREATE INDEX ix_revlog_cid ON revlog(cid);
CREATE INDEX ix_notes_csum ON notes(csum);";

const LATEX: [&str; 2] = [
    "\\documentclass[12pt]{article}\n\\special{papersize=3in,5in}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amssymb,amsmath}\n\\pagestyle{empty}\n\\setlength{\\parindent}{0in}\n\\begin{document}\n",
    "\\end{document}",
];

/// For cards made in 夜读.
const CSS: &str = ".card { font-family: sans-serif; font-size: 20px; line-height: 1.5; text-align: center; color: #1f1f24; background: #fbfaf7; }
.nightMode.card { color: #e6e4df; background: #1c1c20; }
.word { font-size: 44px; }
.sentence { font-size: 24px; margin: 16px 0; }
.small { font-size: 16px; opacity: .75; }
img { max-width: 100%; max-height: 40vh; }
";

/// Ids of Anki are milliseconds: of two from one millisecond the second one
/// moves on.
#[derive(Default)]
struct Ids {
    given: HashMap<i64, i64>,
    taken: HashSet<i64>,
}

impl Ids {
    fn of(&mut self, id: i64) -> i64 {
        if let Some(&ms) = self.given.get(&id) {
            return ms;
        }
        let mut ms = made_at(id).max(1);
        while !self.taken.insert(ms) {
            ms += 1;
        }
        self.given.insert(id, ms);
        ms
    }
}

/// Below a day as seconds with a minus.
fn interval(days: f64) -> i64 {
    if days >= 1.0 || days <= 0.0 {
        days.round() as i64
    } else {
        -((days * 86_400.0).round() as i64).max(1)
    }
}

/// Anki finds duplicates by this number of the first field.
fn checksum(field: &str) -> u32 {
    let sum = Sha1::digest(search::plain(field).as_bytes());
    u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]])
}

/// Writes the chosen cards to `to`. `scratch` is a folder for the work,
/// `media` that of the pictures and sounds.
///
/// Notes keep a mark of what went to Anki, so that a later import knows what
/// changed there and what here.
#[allow(clippy::too_many_arguments)]
pub fn export(
    store: &mut Store,
    to: &Path,
    scratch: &Path,
    media: &Path,
    options: &Options,
    today: &Today,
    offset: Offset,
    watch: Watch,
) -> Result<Report> {
    fs::create_dir_all(scratch)?;
    let base = part(&scratch.join("export"));
    let mut out = Writer {
        db: blank(&base.0)?,
        store: &*store,
        options,
        report: Report::default(),
        notes: Ids::default(),
        cards: Ids::default(),
        kinds: Ids::default(),
        files: BTreeMap::new(),
        sent: vec![],
    };
    out.write(today, offset, watch)?;
    let Writer {
        db,
        mut report,
        files,
        sent,
        ..
    } = out;
    db.close().map_err(|(_, e)| e)?;
    let whole = part(to);
    pack(
        &base.0,
        &whole.0,
        store,
        media,
        options,
        &files,
        &mut report,
        watch,
    )?;
    fs::rename(&whole.0, to)?;
    store.write(|act| {
        let mut q = act.prepare(
            "UPDATE notes SET imported=max(coalesce(imported,0),?2),
             taken=max(?3,changed,(SELECT max(changed) FROM cards WHERE note=?1)) WHERE id=?1",
        )?;
        for (note, seconds) in sent {
            q.execute(params![note, seconds, today.now])?;
        }
        Ok(())
    })?;
    Ok(report)
}

fn blank(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-65536;")?;
    db.execute_batch(SCHEMA)?;
    Ok(db)
}

struct Writer<'a> {
    db: Connection,
    store: &'a Store,
    options: &'a Options,
    report: Report,
    notes: Ids,
    cards: Ids,
    kinds: Ids,
    /// Name in the package -> hash.
    files: BTreeMap<String, String>,
    /// Notes with the change time Anki gets for them.
    sent: Vec<(i64, i64)>,
}

impl Writer<'_> {
    fn write(&mut self, today: &Today, offset: Offset, watch: Watch) -> Result<()> {
        let store = self.store;
        let decks = Deck::all(store)?;
        let tree = Decks::read(store)?;
        let mut wanted: HashSet<i64> = match &self.options.decks {
            Some(d) => d.clone(),
            None => decks.iter().map(|d| d.id).collect(),
        };
        if let Some(chosen) = &self.options.cards {
            let mut used = HashSet::new();
            let mut q = store.prepare("SELECT id,deck FROM cards")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let (id, deck): (i64, i64) = (r.get(0)?, r.get(1)?);
                if chosen.contains(&id) && wanted.contains(&deck) {
                    used.insert(deck);
                }
            }
            wanted = used;
        }
        let starts = Rules::read(store)?.day_starts;
        // Day 0 of the collection: the user's first one, so that no date of a
        // review lies before it.
        let first: Option<i32> =
            store.query_row("SELECT min(day) FROM reviews", [], |r| r.get(0))?;
        let zero = first.unwrap_or(today.day).min(today.day);
        let mut ids = Ids::default();
        // Every Anki has a deck 1.
        ids.taken.insert(1);
        let mut deck_json = Map::new();
        deck_json.insert("1".into(), deck(1, "Default", 0));
        let mut deck_ids = HashMap::new();
        let mut names = HashSet::new();
        for d in &decks {
            let within = |id: &i64| tree.path(*id).any(|p| p.id == d.id);
            if !wanted.iter().any(within) {
                continue;
            }
            let mut path: Vec<String> =
                tree.path(d.id).map(|p| p.name.replace("::", ":")).collect();
            path.reverse();
            let mut name = path.join("::");
            while !names.insert(name.to_lowercase()) {
                name.push('+');
            }
            let id = if made_at(d.id) == 1 || name == "Default" {
                1
            } else {
                ids.of(d.id)
            };
            deck_ids.insert(d.id, id);
            deck_json.insert(id.to_string(), deck(id, &name, d.changed / 1000));
        }

        self.db.execute_batch("BEGIN")?;
        let mut kinds: HashMap<i64, Prepared> = HashMap::new();
        let mut models = Map::new();
        let all: usize = store.query_row("SELECT count(*) FROM cards", [], |r| r.get(0))?;
        let mut place = 0;
        let mut done = 0;
        let mut last_note = None;
        // By note, so that each one is read once.
        let mut q = store
            .prepare("SELECT c.* FROM cards c JOIN notes n ON n.id=c.note ORDER BY c.note,c.ord")?;
        let mut rows = q.query([])?;
        let mut places: Vec<(i64, i64)> = vec![];
        while let Some(r) = rows.next()? {
            tell(watch, Stage::Notes, done, all)?;
            done += 1;
            let card = Card::row(r)?;
            if !wanted.contains(&card.deck)
                || self
                    .options
                    .cards
                    .as_ref()
                    .is_some_and(|c| !c.contains(&card.id))
            {
                continue;
            }
            if last_note != Some(card.note) {
                last_note = Some(card.note);
                self.note(card.note, &mut kinds, &mut models)?;
            }
            let kind = kinds
                .values()
                .find(|k| k.last == card.note)
                .ok_or(Error::Damaged)?;
            let id = self.card(&card, kind, deck_ids[&card.deck], zero, today)?;
            if card.due_day.is_none() || !self.options.schedule {
                places.push((card.place, id));
            }
        }
        // New cards get the numbers 1, 2, 3 in our order.
        places.sort_unstable();
        let mut q = self.db.prepare("UPDATE cards SET due=?2 WHERE id=?1")?;
        for (_, id) in &places {
            place += 1;
            q.execute([*id, place])?;
        }
        drop(q);
        if self.options.schedule {
            self.reviews(watch)?;
        }

        let conf = json!({
            "schedVer": 2, "sched2021": true, "creationOffset": -offset(today.now), "rollover": starts / 60,
            "nextPos": place + 1, "curDeck": 1, "activeDecks": [1], "curModel": models.keys().next(),
            "newSpread": 0, "collapseTime": 1200, "timeLim": 0, "estTimes": true, "dueCounts": true,
            "sortType": "noteFld", "sortBackwards": false, "addToCur": true, "dayLearnFirst": false,
        });
        // The hour doesn't matter, only the local day.
        let created = i64::from(zero) * 86_400 + 43_200 - i64::from(offset(today.now)) * 60;
        let limits = json!({"1": {
            "id": 1, "mod": 0, "name": "Default", "usn": 0, "maxTaken": 60, "autoplay": true, "timer": 0, "replayq": true,
            "new": {"bury": false, "delays": [1.0, 10.0], "initialFactor": 2500, "ints": [1, 4, 0], "order": 1, "perDay": 20},
            "rev": {"bury": false, "ease4": 1.3, "ivlFct": 1.0, "maxIvl": 36500, "perDay": 200, "hardFactor": 1.2},
            "lapse": {"delays": [10.0], "leechAction": 1, "leechFails": 8, "minInt": 1, "mult": 0.0}, "dyn": false}});
        self.db.execute(
            "INSERT INTO col VALUES(1,?1,?2,?2,11,0,0,0,?3,?4,?5,?6,'{}')",
            params![
                created,
                now_ms(),
                conf.to_string(),
                Value::from(models).to_string(),
                Value::from(deck_json).to_string(),
                limits.to_string()
            ],
        )?;
        self.db.execute_batch("COMMIT")?;
        Ok(())
    }

    fn note(
        &mut self,
        id: i64,
        kinds: &mut HashMap<i64, Prepared>,
        models: &mut Map<String, Value>,
    ) -> Result<()> {
        let note = Note::read(self.store, id)?.ok_or(Error::Damaged)?;
        if let Entry::Vacant(entry) = kinds.entry(note.kind) {
            let kind = Kind::read(self.store, note.kind)?.ok_or(Error::Damaged)?;
            let mid = self.kinds.of(kind.id);
            if self.options.media
                && let Some(files) = kind.original.get("media").and_then(Value::as_object)
            {
                for (name, hash) in files {
                    if let Some(hash) = hash.as_str() {
                        self.files
                            .entry(name.clone())
                            .or_insert_with(|| hash.to_owned());
                    }
                }
            }
            let (prepared, model) = prepare(&kind, mid);
            models.insert(mid.to_string(), model);
            entry.insert(prepared);
        }
        let kind = kinds.get_mut(&note.kind).ok_or(Error::Damaged)?;
        kind.last = id;
        let mut fields = note.fields.clone();
        for (name, hash) in note.media.iter().filter(|_| self.options.media) {
            // Decks may use one name for different files. Anki can't.
            let mut own = name.clone();
            if self.files.get(name).is_some_and(|h| h != hash) {
                let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
                let hash = hash.get(..12).unwrap_or(hash);
                own = format!(
                    "{stem}-{hash}{}{ending}",
                    if ending.is_empty() { "" } else { "." }
                );
                fields.iter_mut().for_each(|f| *f = rename(f, name, &own));
            }
            self.files.insert(own, hash.clone());
        }
        // The separator can't be in a field.
        let fields: Vec<String> = kind
            .fields
            .iter()
            .map(|&i| {
                fields
                    .get(i)
                    .map_or(String::new(), |f| f.replace('\u{1f}', " "))
            })
            .collect();
        let first = fields.first().map_or("", String::as_str);
        let sort = fields.get(kind.sort).map_or("", String::as_str);
        let tags = match note.tags.join(" ") {
            t if t.is_empty() => t,
            t => format!(" {t} "),
        };
        let changed = note.changed / 1000;
        self.db
            .prepare_cached("INSERT INTO notes VALUES(?1,?2,?3,?4,-1,?5,?6,?7,?8,0,'')")?
            .execute(params![
                self.notes.of(id),
                note.guid,
                kind.id,
                changed,
                tags,
                fields.join("\u{1f}"),
                search::plain(sort),
                checksum(first)
            ])?;
        self.sent.push((id, changed));
        self.report.notes += 1;
        Ok(())
    }

    fn card(
        &mut self,
        card: &Card,
        kind: &Prepared,
        deck: i64,
        zero: i32,
        today: &Today,
    ) -> Result<i64> {
        let id = self.cards.of(card.id);
        // A cloze card keeps its number.
        let ord = match kind.templates.get(&card.ord) {
            Some(&o) if !kind.cloze => o,
            _ => card.ord,
        };
        let (mut kind, mut queue, mut due, mut days, mut left) = (0, 0, 0, 0, 0);
        if self.options.schedule
            && let Some(day) = card.due_day
        {
            days = (card.days.round() as i64).clamp(1, 36_500);
            match card.due_at.filter(|_| day == today.day) {
                // Again today: the last of its learning steps.
                Some(at) => {
                    (kind, queue, due, left) = (
                        if matches!(card.phase, Phase::Relearning(_)) {
                            3
                        } else {
                            1
                        },
                        1,
                        at / 1000,
                        1001,
                    );
                }
                None => (kind, queue, due) = (2, 2, i64::from(day - zero)),
            }
        }
        if card.paused {
            queue = -1;
        }
        let old = if self.options.schedule {
            (card.reps, card.lapses)
        } else {
            (0, 0)
        };
        // The time of the last answer, which FSRS in Anki counts from.
        let last = match card.last_at.filter(|_| self.options.schedule) {
            Some(at) => json!({"lrt": at / 1000}).to_string(),
            None => "{}".into(),
        };
        self.db
            .prepare_cached("INSERT INTO cards VALUES(?1,?2,?3,?4,?5,-1,?6,?7,?8,?9,?10,?11,?12,?13,0,0,?14,?15)")?
            .execute(params![
                id,
                self.notes.of(card.note),
                deck,
                ord,
                card.changed / 1000,
                kind,
                queue,
                due,
                days,
                if kind == 0 { 0 } else { 2500 },
                old.0,
                old.1,
                left,
                card.flag,
                last
            ])?;
        self.report.cards += 1;
        Ok(id)
    }

    fn reviews(&mut self, watch: Watch) -> Result<()> {
        let all: usize = self
            .store
            .query_row("SELECT count(*) FROM reviews", [], |r| r.get(0))?;
        let mut q = self.store.prepare("SELECT * FROM reviews ORDER BY id")?;
        let mut rows = q.query([])?;
        let mut done = 0;
        let mut last = 0;
        while let Some(r) = rows.next()? {
            tell(watch, Stage::Reviews, done, all)?;
            done += 1;
            let r = Review::row(r)?;
            let card = match self.cards.given.get(&r.card) {
                Some(&c) => c,
                None if self.options.decks.is_none() && self.options.cards.is_none() => {
                    self.cards.of(r.card)
                }
                None => continue,
            };
            // The log is in the order of time.
            last = made_at(r.id).max(last + 1);
            let (kind, factor) = match r.how {
                How::Learn => (0, 2500),
                How::Review => (1, 2500),
                How::Relearn => (2, 2500),
                How::Practice => (3, 0),
                How::Manual => (4, 2500),
                How::Reset => (4, 0),
            };
            self.db
                .prepare_cached("INSERT INTO revlog VALUES(?1,?2,-1,?3,?4,?5,?6,?7,?8)")?
                .execute(params![
                    last,
                    card,
                    r.rating,
                    interval(r.days_after),
                    interval(r.days_before),
                    factor,
                    r.took_ms,
                    kind
                ])?;
            self.report.reviews += 1;
        }
        Ok(())
    }
}

/// The file called `from` in this field gets another name.
fn rename(field: &str, from: &str, to: &str) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
    };
    let mut out = field.replace(&format!("[sound:{from}]"), &format!("[sound:{to}]"));
    for name in [from.to_owned(), escape(from)] {
        for (a, b) in [("=\"", "\""), ("='", "'"), ("=", ">"), ("=", " ")] {
            out = out.replace(&format!("{a}{name}{b}"), &format!("{a}{}{b}", escape(to)));
        }
    }
    out
}

/// How a note type goes to Anki.
struct Prepared {
    id: i64,
    cloze: bool,
    /// The number here of each field there.
    fields: Vec<usize>,
    /// The number there of each template here.
    templates: HashMap<u32, u32>,
    sort: usize,
    /// The note that is being written.
    last: i64,
}

/// Those of the original first, in its order: so Anki sees its own note type.
fn order<'a>(
    names: impl Iterator<Item = &'a String>,
    original: &Value,
    key: &str,
) -> Vec<(usize, Value)> {
    let names: Vec<&String> = names.collect();
    let mut out: Vec<(usize, Value)> = vec![];
    let list = original.get(key).and_then(Value::as_array);
    for old in list.into_iter().flatten() {
        let name = old.get("name").and_then(Value::as_str);
        if let Some(i) = names.iter().position(|n| Some(n.as_str()) == name) {
            out.push((i, old.clone()));
        }
    }
    let here: BTreeSet<usize> = out.iter().map(|o| o.0).collect();
    out.extend(
        (0..names.len())
            .filter(|i| !here.contains(i))
            .map(|i| (i, json!({}))),
    );
    out
}

fn prepare(kind: &Kind, id: i64) -> (Prepared, Value) {
    let own = kind.templates.is_empty();
    let templates = if own {
        own_templates(kind)
    } else {
        kind.templates.clone()
    };
    let fields = order(kind.fields.iter(), &kind.original, "flds");
    let shown = order(templates.iter().map(|t| &t.name), &kind.original, "tmpls");
    let with = |mut o: Value, more: &[(&str, Value)]| {
        if let Some(o) = o.as_object_mut() {
            for (k, v) in more {
                o.insert((*k).into(), v.clone());
            }
        }
        o
    };
    let default = |mut o: Value, more: Value| {
        if let (Some(o), Value::Object(more)) = (o.as_object_mut(), more) {
            for (k, v) in more {
                o.entry(k).or_insert(v);
            }
        }
        o
    };
    let field = |(ord, (i, old)): (usize, &(usize, Value))| {
        let more = [
            ("name", kind.fields[*i].clone().into()),
            ("ord", ord.into()),
        ];
        default(
            with(old.clone(), &more),
            json!({"sticky": false, "rtl": false, "font": "Arial", "size": 20, "media": []}),
        )
    };
    let template = |(ord, (i, old)): (usize, &(usize, Value))| {
        let t = &templates[*i];
        let more = [
            ("name", t.name.clone().into()),
            ("ord", ord.into()),
            ("qfmt", t.question.clone().into()),
            ("afmt", t.answer.clone().into()),
        ];
        default(
            with(old.clone(), &more),
            json!({"bqfmt": "", "bafmt": "", "did": null, "bfont": "", "bsize": 0}),
        )
    };
    let flds: Vec<Value> = fields.iter().enumerate().map(field).collect();
    let tmpls: Vec<Value> = shown.iter().enumerate().map(template).collect();
    let old = if kind.original.is_object() {
        kind.original.clone()
    } else {
        json!({})
    };
    let css = if own && kind.css.is_empty() {
        CSS
    } else {
        &kind.css
    };
    let req: Vec<Value> = (0..tmpls.len()).map(|i| json!([i, "any", [0]])).collect();
    let mut model = default(
        with(
            old,
            &[
                ("id", id.into()),
                ("name", kind.name.clone().into()),
                ("type", u8::from(kind.cloze).into()),
                ("mod", (kind.changed / 1000).into()),
                ("usn", (-1).into()),
                ("flds", flds.into()),
                ("tmpls", tmpls.into()),
                ("css", css.into()),
            ],
        ),
        json!({"sortf": 0, "did": null, "latexPre": LATEX[0], "latexPost": LATEX[1], "latexsvg": false,
               "req": req, "vers": [], "tags": []}),
    );
    let sort = model["sortf"].as_u64().unwrap_or(0) as usize;
    if let Some(m) = model.as_object_mut() {
        m.remove("media");
    }
    let prepared = Prepared {
        id,
        cloze: kind.cloze,
        fields: fields.iter().map(|f| f.0).collect(),
        templates: shown
            .iter()
            .enumerate()
            .map(|(there, t)| (t.0 as u32, there as u32))
            .collect(),
        sort,
        last: 0,
    };
    (prepared, model)
}

/// Front and back for a note type of our own: the word, then all the rest
/// that isn't empty.
fn own_templates(kind: &Kind) -> Vec<crate::store::Template> {
    let show = |i: usize, filter: &str| {
        let (name, role) = (&kind.fields[i], kind.roles[i]);
        let class = match role {
            Role::Word => "word",
            Role::Sentence => "sentence",
            Role::Meaning | Role::Picture | Role::WordAudio | Role::SentenceAudio => "",
            _ => "small",
        };
        format!(
            "{{{{#{name}}}}}<div class=\"{class}\">{{{{{filter}{name}}}}}</div>{{{{/{name}}}}}\n"
        )
    };
    let has = |role| kind.roles.iter().position(|r| *r == role);
    let first = has(Role::Word).or_else(|| has(Role::Sentence)).unwrap_or(0);
    let rest: String = (0..kind.fields.len())
        .filter(|&i| i != first && !matches!(kind.roles[i], Role::Hidden | Role::Mode))
        .map(|i| {
            show(
                i,
                if kind.roles[i] == Role::SentenceReading {
                    "furigana:"
                } else {
                    ""
                },
            )
        })
        .collect();
    let question = show(first, if kind.cloze { "cloze:" } else { "" });
    let front = if kind.cloze {
        question.clone()
    } else {
        "{{FrontSide}}".into()
    };
    vec![crate::store::Template {
        name: "Card 1".into(),
        question,
        answer: format!("{front}\n<hr id=answer>\n{rest}"),
    }]
}

fn deck(id: i64, name: &str, changed: i64) -> Value {
    json!({"id": id, "name": name, "mod": changed, "usn": -1, "desc": "", "dyn": 0, "conf": 1,
           "collapsed": false, "browserCollapsed": false, "extendNew": 0, "extendRev": 0,
           "newToday": [0, 0], "revToday": [0, 0], "lrnToday": [0, 0], "timeToday": [0, 0]})
}

/// What an Anki that can't read the package shows instead: one card.
fn notice(path: &Path) -> Result<()> {
    let db = blank(path)?;
    let kind = Kind {
        id: 1 << 20,
        name: "Basic".into(),
        cloze: false,
        fields: vec!["Front".into(), "Back".into()],
        roles: vec![Role::Word, Role::Meaning],
        templates: vec![],
        css: String::new(),
        look: Default::default(),
        original: Value::Null,
        changed: 0,
    };
    let model = prepare(&kind, 1).1;
    let text =
        "This file needs Anki 2.1.50 or newer. Or export it again in 夜读 for older versions.";
    db.execute(
        "INSERT INTO col VALUES(1,0,0,0,11,0,0,0,?1,?2,?3,'{}','{}')",
        params![
            json!({"schedVer": 2, "nextPos": 2, "curDeck": 1, "activeDecks": [1]}).to_string(),
            json!({"1": model}).to_string(),
            json!({"1": deck(1, "Default", 0)}).to_string()
        ],
    )?;
    db.execute(
        "INSERT INTO notes VALUES(1,'yedu-notice',1,0,-1,'',?1,?2,?3,0,'')",
        params![format!("{text}\u{1f}"), text, checksum(text)],
    )?;
    db.execute(
        "INSERT INTO cards VALUES(1,1,1,0,0,-1,0,0,1,0,0,0,0,0,0,0,0,'')",
        [],
    )?;
    db.close().map_err(|(_, e)| e)?;
    Ok(())
}

fn failed(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) => Error::Io(e),
        e => Error::Said(format!("The file could not be written: {e}")),
    }
}

#[allow(clippy::too_many_arguments)]
fn pack(
    db: &Path,
    to: &Path,
    store: &Store,
    dir: &Path,
    options: &Options,
    names: &BTreeMap<String, String>,
    report: &mut Report,
    watch: Watch,
) -> Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(to)?));
    let plain = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let small = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let start = |zip: &mut ZipWriter<_>, name: &str, how: SimpleFileOptions, large: bool| {
        zip.start_file(name, how.large_file(large)).map_err(failed)
    };
    let large = fs::metadata(db)?.len() > u64::from(u32::MAX) / 2;
    if options.older {
        start(&mut zip, "collection.anki2", small, large)?;
        io::copy(&mut File::open(db)?, &mut zip)?;
    } else {
        let mut meta = vec![];
        wire::put_number(&mut meta, 1, 3);
        start(&mut zip, "meta", plain, false)?;
        zip.write_all(&meta)?;
        start(&mut zip, "collection.anki21b", plain, large)?;
        zstd::stream::copy_encode(File::open(db)?, &mut zip, 3)?;
        let old = part(db);
        notice(&old.0)?;
        start(&mut zip, "collection.anki2", small, false)?;
        io::copy(&mut File::open(&old.0)?, &mut zip)?;
    }
    let all = names.len();
    let (mut list, mut new_list) = (Map::new(), vec![]);
    for (i, (name, hash)) in names.iter().enumerate() {
        if !watch(Stage::Packing, i, all) {
            return Err(Error::Cancelled);
        }
        let Some(path) = files::file(store, dir, hash)? else {
            report.missing.push(name.clone());
            continue;
        };
        let bytes = fs::read(path)?;
        let number = report.media.to_string();
        start(&mut zip, &number, plain, false)?;
        if options.older {
            zip.write_all(&bytes)?;
            list.insert(number, name.clone().into());
        } else {
            zstd::stream::copy_encode(&bytes[..], &mut zip, 0)?;
            let mut entry = vec![];
            wire::put_bytes(&mut entry, 1, name.as_bytes());
            wire::put_number(&mut entry, 2, bytes.len() as u64);
            wire::put_bytes(&mut entry, 3, &Sha1::digest(&bytes));
            wire::put_bytes(&mut new_list, 1, &entry);
        }
        report.media += 1;
    }
    start(&mut zip, "media", plain, false)?;
    if options.older {
        zip.write_all(Value::from(list).to_string().as_bytes())?;
    } else {
        zstd::stream::copy_encode(&new_list[..], &mut zip, 0)?;
    }
    let file = zip.finish().map_err(failed)?;
    let file = file.into_inner().map_err(|e| Error::Io(e.into_error()))?;
    file.sync_all()?;
    if !watch(Stage::Packing, all, all) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

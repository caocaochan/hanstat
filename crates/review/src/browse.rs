//! The list of all cards: finding, sorting, and changing several at once.
//!
//! The list is only the ids; a row is read when it is on the screen. All
//! filters are checked in one pass over the cards, which also counts what
//! each deck and state would show.

use crate::card::{self, Drawn, Place};
use crate::day::Today;
use crate::desk::Desk;
use crate::memory::{Models, elapsed};
use crate::own::Own;
use crate::rules::Decks;
use crate::store::{Act, Card, How, Kind, Memory, Note, Phase, Review, Source, id_at, made_at};
use crate::today::{Brief, MATURE, brief};
use crate::{Result, edit, said, search};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, Row as Sql};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Forgotten so often that something else than repeating has to help.
pub const LEECH: u32 = 8;

/// How far a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    New,
    /// Comes again today.
    Learning,
    /// Comes back sooner than after three weeks.
    Young,
    Mature,
    Leech,
    Paused,
}

impl State {
    pub const ALL: [Self; 6] = [
        Self::New,
        Self::Learning,
        Self::Young,
        Self::Mature,
        Self::Leech,
        Self::Paused,
    ];

    /// Of several cards.
    pub fn name(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Learning => "Learning",
            Self::Young => "Young",
            Self::Mature => "Mature",
            Self::Leech => "Leeches",
            Self::Paused => "Paused",
        }
    }

    /// On one card.
    pub fn one(self) -> &'static str {
        match self {
            Self::Leech => "Leech",
            other => other.name(),
        }
    }

    /// How far, whether it is paused or a leech or not.
    pub(crate) fn far(due_day: Option<i32>, due_at: Option<i64>, days: f64) -> Self {
        match (due_day, due_at) {
            (None, _) => Self::New,
            (_, Some(_)) => Self::Learning,
            _ if days >= MATURE => Self::Mature,
            _ => Self::Young,
        }
    }

    pub fn of(card: &Card) -> Self {
        let far = Self::far(card.due_day, card.due_at, card.days);
        match () {
            () if card.paused => Self::Paused,
            () if leech(card.lapses, far) => Self::Leech,
            () => far,
        }
    }
}

/// One that is known for three weeks by now isn't one any more.
fn leech(lapses: u32, far: State) -> bool {
    lapses >= LEECH && far != State::Mature
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    /// When it comes back; paused and new ones last.
    Next,
    Word,
    /// By how far it is.
    State,
    /// Forgotten most often.
    Forgotten,
    /// The least chance of knowing it.
    Weakest,
}

impl Sort {
    /// For a menu. `State` belongs to a column's head only.
    pub const MENU: [Self; 6] = [
        Self::Newest,
        Self::Oldest,
        Self::Next,
        Self::Word,
        Self::Forgotten,
        Self::Weakest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Newest => "newest first",
            Self::Oldest => "oldest first",
            Self::Next => "next first",
            Self::Word => "by word",
            Self::State => "by state",
            Self::Forgotten => "most forgotten first",
            Self::Weakest => "weakest first",
        }
    }
}

/// What the list shows. Everything that is set has to fit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub text: String,
    /// Books whose title fits the text. The app knows the titles.
    pub titles: Vec<String>,
    /// With the decks inside it.
    pub deck: Option<i64>,
    pub state: Option<State>,
    /// 1 to 7.
    pub flag: Option<u8>,
    /// With those below it: `book` finds `book::chapter`.
    pub tag: Option<String>,
    pub lang: Option<Lang>,
    pub kind: Option<i64>,
    pub book: Option<String>,
    pub sort: Sort,
}

impl Filter {
    /// Whether anything but the order is chosen.
    pub fn is_set(&self) -> bool {
        *self
            != Self {
                sort: self.sort,
                ..Self::default()
            }
    }

    /// Whether the table of notes is needed.
    fn asks_notes(&self) -> bool {
        self.tag.is_some() || self.lang.is_some() || self.kind.is_some() || self.book.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Found {
    pub cards: Vec<i64>,
    /// What each state would show with the other filters, as [`State::ALL`].
    /// Leeches are counted twice.
    pub states: [u32; 6],
    /// The same for each deck with those inside it.
    pub decks: BTreeMap<i64, u32>,
    pub all_decks: u32,
}

/// Notes that fit the text. `None`: nothing was typed.
fn typed(db: &Connection, filter: &Filter) -> Result<Option<HashSet<i64>>> {
    if filter.text.trim().is_empty() {
        return Ok(None);
    }
    let mut out = HashSet::new();
    if let Some(query) = search::query(&filter.text) {
        let mut q = db.prepare_cached("SELECT rowid FROM words WHERE words MATCH ?1")?;
        for id in q.query_map([query], |r| r.get(0))? {
            out.insert(id?);
        }
    }
    for book in &filter.titles {
        let mut q = db.prepare_cached("SELECT note FROM heads WHERE book=?1")?;
        for id in q.query_map([book], |r| r.get(0))? {
            out.insert(id?);
        }
    }
    Ok(Some(out))
}

pub(crate) fn has_tag(tags: &str, tag: &str) -> bool {
    tags.split(' ').any(|t| {
        t.strip_prefix(tag)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

/// Notes with this tag, language, type and book.
fn chosen(db: &Connection, filter: &Filter) -> Result<Option<HashSet<i64>>> {
    if !filter.asks_notes() {
        return Ok(None);
    }
    let mut q = db.prepare_cached(
        "SELECT note,tags FROM heads WHERE (?1 IS NULL OR lang=?1) AND (?2 IS NULL OR kind=?2)
         AND (?3 IS NULL OR book=?3)",
    )?;
    let mut rows = q.query((filter.lang.map(Lang::tag), filter.kind, &filter.book))?;
    let mut out = HashSet::new();
    while let Some(r) = rows.next()? {
        let fits = match &filter.tag {
            Some(tag) => has_tag(r.get_ref(1)?.as_str().unwrap_or(""), tag),
            None => true,
        };
        if fits {
            out.insert(r.get(0)?);
        }
    }
    Ok(Some(out))
}

pub(crate) fn memory(r: &Sql, from: usize) -> rusqlite::Result<Option<Memory>> {
    Ok(match (r.get(from)?, r.get(from + 1)?, r.get(from + 2)?) {
        (Some(stability), Some(difficulty), Some(stability_fast)) => Some(Memory {
            stability,
            difficulty,
            stability_fast,
        }),
        _ => None,
    })
}

/// The languages of all notes.
pub(crate) fn langs(db: &Connection) -> Result<HashMap<i64, Lang>> {
    let mut q = db.prepare_cached("SELECT note,lang FROM heads WHERE lang IS NOT NULL")?;
    let mut rows = q.query([])?;
    let mut out = HashMap::new();
    while let Some(r) = rows.next()? {
        if let Some(lang) = Lang::from_code(r.get_ref(1)?.as_str().unwrap_or("")) {
            out.insert(r.get(0)?, lang);
        }
    }
    Ok(out)
}

pub fn find(db: &Connection, filter: &Filter, today: &Today) -> Result<Found> {
    let decks = Decks::read(db)?;
    let (text, notes) = (typed(db, filter)?, chosen(db, filter)?);
    let inside: Option<HashSet<i64>> = filter.deck.map(|deck| {
        let ids = decks.iter().map(|d| d.id);
        ids.filter(|&id| decks.path(id).any(|p| p.id == deck))
            .collect()
    });
    let weakest = match filter.sort {
        Sort::Weakest => Some((Models::read(db)?, langs(db)?)),
        _ => None,
    };
    let words: HashMap<i64, String> = if filter.sort == Sort::Word {
        let mut q = db.prepare_cached("SELECT note,word FROM heads")?;
        let rows = q.query_map([], |r| {
            Ok((r.get(0)?, r.get_ref(1)?.as_str()?.to_lowercase()))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    } else {
        HashMap::new()
    };

    let mut found = Found::default();
    let mut own: HashMap<i64, u32> = HashMap::new();
    // What it is sorted by, as a number.
    let mut cards: Vec<(f64, i64, i64)> = vec![];
    let mut q = db.prepare_cached(
        "SELECT id,note,deck,paused,due_day,due_at,days,lapses,flag,last_at,stability,difficulty,stability_fast
         FROM cards",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (id, note, deck): (i64, i64, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if text.as_ref().is_some_and(|t| !t.contains(&note))
            || notes.as_ref().is_some_and(|n| !n.contains(&note))
        {
            continue;
        }
        if let Some(flag) = filter.flag
            && r.get::<_, u8>(8)? != flag
        {
            continue;
        }
        let (due_day, due_at): (Option<i32>, Option<i64>) = (r.get(4)?, r.get(5)?);
        let (paused, days, lapses): (bool, f64, u32) = (r.get(3)?, r.get(6)?, r.get(7)?);
        let far = State::far(due_day, due_at, days);
        let leech = leech(lapses, far);
        let main = if paused { State::Paused } else { far };
        let here = inside.as_ref().is_none_or(|i| i.contains(&deck));
        if here {
            found.states[main as usize] += 1;
            found.states[State::Leech as usize] += u32::from(leech);
        }
        let fits = |s: State| s == main || s == State::Leech && leech;
        if filter.state.is_some_and(|s| !fits(s)) {
            continue;
        }
        *own.entry(deck).or_default() += 1;
        if !here {
            continue;
        }
        let by = match filter.sort {
            Sort::Newest | Sort::Oldest | Sort::Word => 0.0,
            Sort::Next if paused => f64::MAX,
            Sort::Next => match (due_day, due_at) {
                (None, _) => f64::MAX / 2.0,
                (Some(day), at) => {
                    f64::from(day) + at.map_or(0.0, |at| (at - today.start) as f64 / 1e9)
                }
            },
            Sort::State => f64::from(main as u8) * 1e6 + if due_day.is_some() { days } else { 0.0 },
            Sort::Forgotten => -f64::from(lapses),
            Sort::Weakest => {
                let last: Option<i64> = r.get(9)?;
                match (&weakest, memory(r, 10)?, last) {
                    (Some((models, langs)), Some(m), Some(last)) => models
                        .of(langs.get(&note).copied())
                        .recall(m, elapsed(last, today.now)),
                    _ => 2.0,
                }
            }
        };
        cards.push((by, id, note));
    }
    match filter.sort {
        Sort::Oldest => cards.sort_unstable_by_key(|c| c.1),
        Sort::Word => {
            let word = |note: &i64| words.get(note).map_or("", String::as_str);
            cards.sort_by(|a, b| word(&a.2).cmp(word(&b.2)).then(a.1.cmp(&b.1)));
        }
        // Of equal ones the newest first.
        _ => cards.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1))),
    }
    found.cards = cards.into_iter().map(|c| c.1).collect();
    for (deck, n) in own {
        found.all_decks += n;
        for d in decks.path(deck) {
            *found.decks.entry(d.id).or_default() += n;
        }
    }
    Ok(found)
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub brief: Brief,
    pub note: i64,
    pub state: State,
    pub state_name: &'static str,
    /// When it comes back: "12 d".
    pub next: String,
    pub flag: u8,
}

/// `None`: "—", it doesn't come back by itself.
fn next(card: &Card, today: &Today) -> Option<i32> {
    let due = card.due_day.filter(|_| !card.paused)?;
    let due = card.hidden.map_or(due, |h| h.max(due));
    Some((due - today.day).max(0))
}

fn short_next(card: &Card, today: &Today) -> String {
    match next(card, today) {
        None => "—".into(),
        Some(0) => "Today".into(),
        Some(1) => "Tomorrow".into(),
        Some(d) if d < 31 => format!("{d} d"),
        Some(d) if d < 365 => format!("{} mo", (f64::from(d) / 30.4).round()),
        Some(d) => format!("{} y", (f64::from(d) / 36.5).round() / 10.0),
    }
}

/// These cards, in this order, without those that are gone.
pub fn rows(db: &Connection, cards: &[i64], today: &Today) -> Result<Vec<Row>> {
    let mut kinds: HashMap<i64, Option<Kind>> = HashMap::new();
    let mut out = Vec::with_capacity(cards.len());
    for &id in cards {
        let Some(card) = Card::read(db, id)? else {
            continue;
        };
        let Some(note) = Note::read(db, card.note)? else {
            continue;
        };
        let kind = match kinds.entry(note.kind) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(Kind::read(db, note.kind)?),
        }
        .as_ref();
        let state = State::of(&card);
        out.push(Row {
            brief: brief(id, 0, &note, kind),
            note: note.id,
            state,
            state_name: state.one(),
            next: short_next(&card, today),
            flag: card.flag,
        });
    }
    Ok(out)
}

/// What there is to filter by.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Offered {
    /// With how many notes have them, by name.
    pub tags: Vec<(String, u32)>,
    pub langs: Vec<Lang>,
    pub kinds: Vec<(i64, String)>,
    /// Ids of books, with their notes.
    pub books: Vec<(String, u32)>,
    pub flags: Vec<u8>,
}

pub fn offered(db: &Connection) -> Result<Offered> {
    let mut tags: BTreeMap<String, u32> = BTreeMap::new();
    let mut books: BTreeMap<String, u32> = BTreeMap::new();
    let (mut langs, mut kinds) = (HashSet::new(), HashSet::new());
    let mut q = db.prepare_cached("SELECT tags,lang,kind,book FROM heads")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        for tag in r.get_ref(0)?.as_str().unwrap_or("").split_whitespace() {
            match tags.get_mut(tag) {
                Some(n) => *n += 1,
                None => _ = tags.insert(tag.to_owned(), 1),
            }
        }
        if let Some(lang) = r.get_ref(1)?.as_str_or_null()? {
            langs.extend(Lang::from_code(lang));
        }
        kinds.insert(r.get::<_, i64>(2)?);
        if let Some(book) = r.get::<_, Option<String>>(3)? {
            *books.entry(book).or_default() += 1;
        }
    }
    let mut out = Offered {
        tags: tags.into_iter().collect(),
        langs: Lang::ALL
            .into_iter()
            .filter(|l| langs.contains(l))
            .collect(),
        books: books.into_iter().collect(),
        ..Offered::default()
    };
    out.tags.sort_by_cached_key(|t| t.0.to_lowercase());
    for kind in Kind::all(db)? {
        if kinds.contains(&kind.id) {
            out.kinds.push((kind.id, kind.name));
        }
    }
    let mut q = db.prepare_cached("SELECT DISTINCT flag FROM cards WHERE flag>0 ORDER BY flag")?;
    out.flags = q
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(out)
}

/// A card beside the list.
#[derive(Clone, Debug)]
pub struct Look {
    pub card: Card,
    pub drawn: Arc<Drawn>,
    pub tags: Vec<String>,
    /// Its note type, unless it is one of 夜读.
    pub kind: Option<i64>,
    pub source: Option<Source>,
    pub state: State,
    /// Days until it comes back.
    pub next: Option<i32>,
    /// When it was made, in milliseconds.
    pub added: i64,
    /// The chance of knowing it now.
    pub now: Option<f64>,
}

impl Desk {
    pub fn find(self: &Arc<Self>, filter: Filter) -> Result<Found> {
        let desk = self.clone();
        self.read(move |db| {
            let today = desk.today(&crate::rules::Rules::read(db)?);
            find(db, &filter, &today)
        })
    }

    pub fn rows(self: &Arc<Self>, cards: Vec<i64>) -> Result<Vec<Row>> {
        let desk = self.clone();
        self.read(move |db| {
            let today = desk.today(&crate::rules::Rules::read(db)?);
            rows(db, &cards, &today)
        })
    }

    pub fn offered(&self) -> Result<Offered> {
        self.read(offered)
    }

    /// `None`: it is gone.
    pub fn look(self: &Arc<Self>, card: i64) -> Result<Option<Look>> {
        let desk = self.clone();
        self.read(move |db| {
            let decks = Decks::read(db)?;
            let today = desk.today(&decks.rules);
            let Some(card) = Card::read(db, card)? else {
                return Ok(None);
            };
            let Some(note) = Note::read(db, card.note)? else {
                return Ok(None);
            };
            let Some(kind) = Kind::read(db, note.kind)? else {
                return Ok(None);
            };
            let place = Place::of(&decks, &card);
            let drawn = card::draw(db, &desk.places.media, &kind, &note, card.ord, &place)?;
            let models = Models::read(db)?;
            let lang = note
                .lang
                .or_else(|| decks.path(card.deck).find_map(|d| d.lang));
            let since = card.last_at.map_or(0.0, |at| elapsed(at, today.now));
            Ok(Some(Look {
                drawn: Arc::new(drawn),
                tags: note.tags,
                kind: Own::of(note.kind).is_none().then_some(note.kind),
                source: note.source,
                state: State::of(&card),
                next: next(&card, &today),
                added: made_at(card.id),
                now: card.memory.map(|m| models.of(lang).recall(m, since)),
                card,
            }))
        })
    }

    /// Does the same to several cards, as one step that can be undone.
    pub fn change(self: &Arc<Self>, cards: Vec<i64>, change: Change) -> Result<()> {
        let desk = self.clone();
        self.write(move |s| {
            let today = desk.today(&crate::rules::Rules::read(s)?);
            let label = change.label(cards.len());
            let many = cards.len() > 1000;
            let act = |s: &mut crate::Store| s.act(&label, |act| change.make(act, &cards, &today));
            if many { s.roomy(act) } else { act(s) }
        })
    }
}

/// What can be done to several cards at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Move(i64),
    /// Tags are of the note, so its other cards get them too.
    AddTags(String),
    RemoveTag(String),
    Pause(bool),
    Flag(u8),
    /// Converts notes to another card type, mapping fields by role while keeping history.
    Kind(Own),
    /// As new cards. Their answers stay in the log.
    StartOver,
    Delete,
}

impl Change {
    /// For "Undo: …".
    pub fn label(&self, cards: usize) -> String {
        let (one, many) = match self {
            Self::Move(_) => ("Move card", "Move cards"),
            Self::AddTags(_) | Self::RemoveTag(_) => ("Tags", "Tags"),
            Self::Pause(true) => ("Pause card", "Pause cards"),
            Self::Pause(false) => ("Go on with card", "Go on with cards"),
            Self::Flag(_) => ("Flag", "Flags"),
            Self::Kind(_) => ("Change card type", "Change card types"),
            Self::StartOver => ("Start card over", "Start cards over"),
            Self::Delete => ("Delete card", "Delete cards"),
        };
        if cards == 1 { one } else { many }.into()
    }

    pub fn make(&self, act: &Act, cards: &[i64], today: &Today) -> Result<()> {
        match self {
            Self::Move(deck) => {
                if crate::store::Deck::read(act, *deck)?.is_none() {
                    return said("This deck was deleted.");
                }
                act.move_cards(cards, *deck)
            }
            Self::AddTags(typed) => {
                let new = edit::tags(typed);
                each_note(act, cards, |tags| {
                    for t in &new {
                        if !tags.contains(t) {
                            tags.push(t.clone());
                        }
                    }
                })
            }
            Self::RemoveTag(tag) => each_note(act, cards, |tags| tags.retain(|t| t != tag)),
            Self::Pause(paused) => act.pause(cards, *paused),
            Self::Flag(flag) => act.flag(cards, *flag),
            Self::Kind(own) => edit::convert_notes(act, cards, *own).map(drop),
            Self::StartOver => start_over(act, cards, today),
            Self::Delete => act.delete_cards(cards),
        }
    }
}

fn each_note(act: &Act, cards: &[i64], change: impl Fn(&mut Vec<String>)) -> Result<()> {
    let mut done = HashSet::new();
    for card in cards {
        let note: Option<i64> = act
            .prepare_cached("SELECT note FROM cards WHERE id=?1")?
            .query_row([card], |r| r.get(0))
            .optional()?;
        let Some(note) = note.filter(|n| done.insert(*n)) else {
            continue;
        };
        if let Some(mut note) = Note::read(act, note)? {
            let was = note.tags.clone();
            change(&mut note.tags);
            if was != note.tags {
                act.put_note(note)?;
            }
        }
    }
    Ok(())
}

fn start_over(act: &Act, cards: &[i64], today: &Today) -> Result<()> {
    for &card in cards {
        let Some(card) = Card::read(act, card)? else {
            continue;
        };
        if card.due_day.is_none() && card.reps == 0 {
            continue;
        }
        act.put_review(&Review {
            id: id_at(today.now),
            card: card.id,
            day: today.day,
            how: How::Reset,
            rating: 0,
            took_ms: 0,
            days_before: card.days,
            days_after: 0.0,
            due_day: None,
        })?;
        act.put_card(&Card {
            due_day: None,
            due_at: None,
            phase: Phase::Review,
            last_at: None,
            days: 0.0,
            memory: None,
            reps: 0,
            lapses: 0,
            hidden: None,
            changed: today.now,
            ..card
        })?;
    }
    Ok(())
}

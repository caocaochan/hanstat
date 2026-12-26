//! Writing and changing cards. A [`Draft`] is what a window works with: the
//! fields of a note as texts, with their pictures and sounds. Nothing is
//! changed until [`Draft::write`].

pub mod covers;
pub mod field;
pub mod window;

use crate::media::{self, Stored};
use crate::own::Own;
use crate::store::{Act, Card, Kind, Note, Role, Source};
use crate::{Result, card, said};
use hanstat_reading_core::anki_template::AnkiCardData;
use hanstat_reading_core::extract::epub::script_lang;
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Where a field stands in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// What the user reads and writes.
    Main,
    /// Pictures and sounds.
    Side,
    /// Behind "More fields".
    More,
}

/// A picture or a sound in a field.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Medium {
    /// As the field calls it.
    pub name: String,
    pub sound: bool,
    /// `None`: the deck came without it.
    pub file: Option<PathBuf>,
    /// Of a picture, 0 if unknown, and what it really is.
    pub width: u32,
    pub height: u32,
    pub ending: String,
    #[serde(skip)]
    pub stored: Option<Stored>,
}

impl Medium {
    fn new(name: String, found: Option<(Stored, PathBuf)>) -> Self {
        let (stored, file) = found.map_or((None, None), |(s, f)| (Some(s), Some(f)));
        let sound = field::is_sound(&name);
        let ending = name.rsplit_once('.').map_or("", |n| n.1).to_lowercase();
        let (width, height, ending) = match &file {
            Some(f) if !sound => card::picture::size(f, &ending),
            _ => (0, 0, ending),
        };
        Self {
            name,
            sound,
            file,
            width,
            height,
            ending,
            stored,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    /// Its place in the note.
    pub at: usize,
    /// What the user reads above it.
    pub label: String,
    /// What the note type calls it.
    pub name: String,
    pub role: Role,
    pub place: Place,
    pub text: String,
    pub media: Vec<Medium>,
    /// The field as it was.
    #[serde(skip)]
    html: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Draft {
    /// `None`: a new card.
    pub note: Option<i64>,
    pub kind: i64,
    pub own: Option<Own>,
    pub lang: Option<Lang>,
    /// Where new cards go.
    pub deck: Option<i64>,
    pub fields: Vec<Field>,
    pub tags: String,
    /// Asked the other way round, too; the answer is typed. `None`: this note
    /// type has no such choice.
    pub reverse: Option<bool>,
    pub typed: Option<bool>,
    /// It has gaps, or covered parts.
    pub cloze: bool,
    /// What is covered on the picture, for [`covers::Drawing`].
    pub covers: Option<String>,
    #[serde(skip)]
    pub source: Option<Source>,
}

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Written {
    pub note: i64,
    pub added: Vec<i64>,
    pub removed: Vec<i64>,
}

/// Tags as the user types them, with commas or spaces between.
pub fn tags(typed: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let apart = |c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、');
    for t in typed.split(apart).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_owned());
        }
    }
    out
}

/// Any text as one tag.
pub fn tag(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、'))
        .filter(|w| !w.is_empty())
        .collect();
    words.join("-")
}

/// The numbers of the cards a note has.
pub fn cards(kind: &Kind, note: &Note) -> Vec<u32> {
    if !kind.cloze {
        let all = 0..kind.templates.len() as u32;
        return all.filter(|&n| card::shows(kind, note, n)).collect();
    }
    let mut out = std::collections::BTreeSet::new();
    for (name, field) in kind.fields.iter().zip(&note.fields) {
        let used = |t: &crate::store::Template| {
            let mut rest = t.question.as_str();
            while let Some(at) = rest.find("cloze:") {
                rest = &rest[at + 6..];
                let end = rest.find("}}").unwrap_or(rest.len());
                if rest[..end].trim() == name {
                    return true;
                }
            }
            false
        };
        if kind.templates.iter().any(used) {
            out.extend(card::cloze::numbers(field));
        }
    }
    out.into_iter().map(|n| n - 1).collect()
}

/// The field that says what is covered on a picture.
fn covered(kind: &Kind, note: &Note) -> Option<usize> {
    let mark = card::occlusion::MARK;
    let marked = note.fields.iter().position(|f| f.contains(mark));
    marked.or_else(|| {
        let own = kind.id == Own::Picture.id() || kind.original["originalStockKind"] == 6;
        own.then(|| kind.fields.iter().position(|f| f == "Occlusion"))?
    })
}

fn label(kind: &Kind, at: usize, before: &[Field]) -> String {
    let own = card::title(&kind.fields[at]);
    let role = kind.roles[at];
    if kind.id == Own::Picture.id() || kind.original["originalStockKind"] == 6 {
        return match own.as_str() {
            "Header" => "Title".into(),
            "Back Extra" => "Shown with the answer".into(),
            _ => own,
        };
    }
    let name = match role {
        Role::Word => "Word",
        Role::Reading => "Reading",
        Role::Meaning => "Meaning",
        Role::Sentence => "Sentence",
        Role::SentenceReading => "Sentence reading",
        Role::Translation => "Translation",
        Role::Picture => "Picture",
        Role::WordAudio => "Audio",
        Role::SentenceAudio => "Sentence audio",
        Role::Pitch => "Pitch accent",
        Role::Frequency => "Frequency",
        _ => return own,
    };
    // "Front" says more than "Word", and two fields of one role are told
    // apart by their own names.
    let plain = matches!(own.as_str(), "Front" | "Back" | "Text") || kind.cloze;
    if plain || before.iter().any(|f| f.label == name) {
        own
    } else {
        name.into()
    }
}

fn place(role: Role, filled: bool, own: bool) -> Place {
    match role {
        Role::Word | Role::Reading | Role::Meaning | Role::Sentence => Place::Main,
        Role::Translation if own || filled => Place::Main,
        Role::Picture | Role::WordAudio | Role::SentenceAudio => Place::Side,
        Role::Notes | Role::Other | Role::Hint if filled => Place::Main,
        _ => Place::More,
    }
}

impl Draft {
    /// A new card.
    pub fn new(own: Own, deck: Option<i64>, lang: Option<Lang>) -> Self {
        let kind = own.kind();
        let mut note = Note::new(kind.id, lang, vec![String::new(); kind.fields.len()]);
        note.id = 0;
        let mut draft = Self::of(&kind, &note, |_, _| None);
        (draft.note, draft.deck) = (None, deck);
        draft
    }

    pub fn open(db: &Connection, media: &Path, note: i64) -> Result<Self> {
        let Some(note) = Note::read(db, note)? else {
            return said("This card was deleted.");
        };
        let Some(kind) = Kind::read(db, note.kind)? else {
            return said("This card has no note type.");
        };
        Ok(Self::of(&kind, &note, |note, name| {
            let hash = note.media.get(name)?;
            let stored = media::find(db, hash).ok()??;
            let file = media::file(db, media, hash).ok()??;
            Some((stored, file))
        }))
    }

    fn of(
        kind: &Kind,
        note: &Note,
        find: impl Fn(&Note, &str) -> Option<(Stored, PathBuf)>,
    ) -> Self {
        let own = Own::of(kind.id);
        let covers = covered(kind, note);
        let mut fields: Vec<Field> = vec![];
        for (at, role) in kind.roles.iter().copied().enumerate() {
            let html = note.fields.get(at).cloned().unwrap_or_default();
            if covers == Some(at) || own.is_some() && role == Role::Mode {
                continue;
            }
            // Nothing to see in Anki either.
            if own == Some(Own::Picture) && role == Role::Hidden {
                continue;
            }
            let media = field::media(&html).into_iter().map(|name| {
                let found = find(note, &name);
                Medium::new(name, found)
            });
            let media: Vec<Medium> = media.collect();
            let text = field::text(&html);
            let filled = !text.trim().is_empty() || !media.is_empty();
            let place = match own {
                Some(Own::Picture | Own::Gaps | Own::Sides) if role == Role::Picture => Place::Side,
                Some(Own::Picture) => Place::Main,
                Some(Own::Gaps) if kind.fields[at] == "Extra" => Place::Main,
                _ => place(role, filled, own.is_some()),
            };
            fields.push(Field {
                at,
                label: label(kind, at, &fields),
                name: kind.fields[at].clone(),
                role,
                place,
                text,
                media,
                html,
            });
        }
        // Words first, whatever the order of the deck is.
        let order = |f: &Field| match (f.place, f.role) {
            (Place::Main, Role::Word) => 0,
            (Place::Main, Role::Reading) => 1,
            (Place::Main, Role::Meaning) => 2,
            (Place::Main, Role::Sentence) => 3,
            (Place::Main, Role::Translation) => 4,
            (Place::Main, _) => 5,
            (Place::Side, Role::Picture) => 6,
            (Place::Side, _) => 7,
            (Place::More, _) => 8,
        };
        if own.is_none_or(|o| matches!(o, Own::Word | Own::Write)) && !kind.cloze {
            fields.sort_by_key(order);
        }
        // A card without any field to see is no use.
        if !fields.iter().any(|f| f.place == Place::Main) {
            for f in &mut fields {
                f.place = Place::Main;
            }
        }
        let switch = |name: &str| {
            let at = own?.at(name)?;
            Some(note.fields.get(at).is_some_and(|f| !f.trim().is_empty()))
        };
        Self {
            note: Some(note.id),
            kind: kind.id,
            own,
            lang: note.lang,
            deck: None,
            fields,
            tags: note.tags.join(", "),
            reverse: switch("Reverse"),
            typed: switch("Type"),
            cloze: kind.cloze,
            covers: covers.map(|at| note.fields.get(at).cloned().unwrap_or_default()),
            source: note.source.clone(),
        }
    }

    pub fn field(&self, role: Role) -> Option<&Field> {
        self.fields.iter().find(|f| f.role == role)
    }

    pub fn field_mut(&mut self, role: Role) -> Option<&mut Field> {
        self.fields.iter_mut().find(|f| f.role == role)
    }

    /// The word, or whatever the card asks for.
    pub fn title(&self) -> String {
        let of = |r| self.field(r).map(|f| f.text.trim().to_owned());
        let title = of(Role::Word)
            .or_else(|| of(Role::Sentence))
            .or_else(|| of(Role::Other));
        crate::search::cloze(&title.unwrap_or_default()).replace('\n', " ")
    }

    /// Which field takes a picture or a sound that is pasted while `focus`
    /// (its place in `fields`) has the cursor.
    pub fn takes(&self, focus: Option<usize>, sound: bool) -> Option<usize> {
        let of = |role: Role| self.fields.iter().position(|f| f.role == role);
        let role = focus.and_then(|i| self.fields.get(i)).map(|f| f.role);
        let special = if sound {
            match role {
                Some(Role::Sentence | Role::Translation | Role::SentenceReading) => {
                    of(Role::SentenceAudio)
                }
                _ => of(Role::WordAudio).or_else(|| of(Role::SentenceAudio)),
            }
        } else {
            // A picture beside the word would give the answer away.
            match role {
                None | Some(Role::Word | Role::Reading | Role::WordAudio | Role::SentenceAudio) => {
                    of(Role::Picture)
                }
                _ => None,
            }
        };
        special.or(focus).or_else(|| {
            let last = self.fields.iter().rposition(|f| f.place == Place::Main);
            last.or(self.fields.len().checked_sub(1))
        })
    }

    /// Puts a file there that [`media::take`] stored. `instead`: what was in
    /// the field goes.
    pub fn give(&mut self, at: usize, name: &str, stored: &Stored, dir: &Path, instead: bool) {
        // Another file of this name stays what it is.
        let taken = |name: &str| {
            let mut all = self.fields.iter().flat_map(|f| &f.media);
            all.any(|m| m.name == name && m.stored.as_ref().is_none_or(|s| s.hash != stored.hash))
        };
        let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
        let mut own = name.to_owned();
        for n in 2.. {
            if !taken(&own) {
                break;
            }
            own = format!("{stem}-{n}.{ending}");
        }
        let Some(field) = self.fields.get_mut(at) else {
            return;
        };
        if instead {
            field.media.clear();
        }
        if field.media.iter().all(|m| m.name != own) {
            let found = (stored.clone(), stored.path(dir));
            field.media.push(Medium::new(own, Some(found)));
        }
    }

    /// What a dictionary says about the word, into fields that are empty.
    pub fn fill(&mut self, data: &AnkiCardData) {
        let own = self.own.unwrap_or(Own::Word);
        for (name, html) in crate::make::word_fields(data) {
            let Some(at) = own.at(name) else {
                continue;
            };
            let empty = |f: &&mut Field| f.at == at && f.text.trim().is_empty();
            if let Some(f) = self.fields.iter_mut().find(empty) {
                f.text = field::text(&html);
                f.html = html;
            }
        }
    }

    /// Why it can't be added yet.
    pub fn missing(&self) -> Option<&'static str> {
        let has =
            |f: Option<&Field>| f.is_some_and(|f| !f.text.trim().is_empty() || !f.media.is_empty());
        match self.own {
            Some(Own::Word | Own::Write) if !has(self.field(Role::Word)) => {
                Some("Write a word first")
            }
            Some(Own::Sides) if !has(self.field(Role::Word)) => Some("Write the front first"),
            Some(Own::Sides) if !has(self.field(Role::Meaning)) => Some("Write the back first"),
            Some(Own::Gaps) => {
                let text = self.field(Role::Sentence).map_or("", |f| f.text.as_str());
                if text.trim().is_empty() {
                    Some("Write a text first")
                } else if card::cloze::numbers(text).is_empty() {
                    Some("Select a word and make it a cloze")
                } else {
                    None
                }
            }
            Some(Own::Picture) if !has(self.field(Role::Picture)) => Some("Choose a picture first"),
            Some(Own::Picture)
                if self
                    .covers
                    .as_ref()
                    .is_none_or(|c| card::cloze::numbers(c).is_empty()) =>
            {
                Some("Cover a part of the picture first")
            }
            _ => None,
        }
    }

    /// Whether a changed card can be saved like this.
    pub fn check(&self, db: &Connection) -> Result<()> {
        let id = self.note.unwrap_or_default();
        let Some(mut note) = Note::read(db, id)? else {
            return said("This card was deleted meanwhile.");
        };
        let kind_changed = self.kind != note.kind;
        let kind = if kind_changed {
            if let Some(own) = self.own {
                own.kind()
            } else {
                let Some(k) = Kind::read(db, self.kind)? else {
                    return said("This card has no note type.");
                };
                k
            }
        } else {
            let Some(k) = Kind::read(db, note.kind)? else {
                return said("This card has no note type.");
            };
            k
        };
        if kind_changed {
            if let Some(missing) = self.missing() {
                return said(missing);
            }
            note.kind = kind.id;
            note.fields = vec![String::new(); kind.fields.len()];
        }
        self.apply(&kind, &mut note, kind_changed);
        self.asks(&kind, &note).map(drop)
    }

    fn asks(&self, kind: &Kind, note: &Note) -> Result<Vec<u32>> {
        let now = cards(kind, note);
        if now.is_empty() && self.note.is_none() {
            return said("This card would have no question.");
        }
        if now.is_empty() && kind.cloze {
            return said("Without a cloze nothing is left to ask.");
        }
        Ok(now)
    }

    /// Writes the fields and the tags into the note.
    fn apply(&self, kind: &Kind, note: &mut Note, force_all: bool) {
        note.fields.resize(kind.fields.len(), String::new());
        for f in &self.fields {
            let names: Vec<String> = f.media.iter().map(|m| m.name.clone()).collect();
            let html = field::change(&f.html, &f.text, &names);
            // Only what was changed here: another device may have changed the
            // rest meanwhile. When switching card type, write every field.
            if (self.note.is_none() || force_all || html != f.html) && f.at < note.fields.len() {
                note.fields[f.at] = html;
            }
            for m in &f.media {
                if let Some(stored) = &m.stored {
                    note.media.insert(m.name.clone(), stored.hash.clone());
                }
            }
        }
        let mut set = |name: &str, on: Option<bool>| {
            let at = self.own.and_then(|o| o.at(name));
            if let (Some(at), Some(on)) = (at, on) {
                note.fields[at] = if on { "1".into() } else { String::new() };
            }
        };
        set("Reverse", self.reverse);
        set("Type", self.typed);
        if let Some(covers) = &self.covers
            && let Some(at) = covered(kind, note)
        {
            note.fields[at].clone_from(covers);
        }
        let used: Vec<String> = note.fields.iter().flat_map(|f| media::names(f)).collect();
        note.media.retain(|name, _| {
            used.contains(name)
                || used
                    .iter()
                    .any(|u| media::unquoted(u).as_ref() == Some(name))
        });
        note.tags = tags(&self.tags);
    }

    /// Saves it. A new note gets its cards, and one that was changed those
    /// that belong to it now.
    pub fn write(&self, act: &Act) -> Result<Written> {
        if let (None, Some(missing)) = (self.note, self.missing()) {
            return said(missing);
        }
        let (kind, mut note, was, kind_changed) = match self.note {
            None => {
                let Some(own) = self.own else {
                    return said("A new card needs a type.");
                };
                let kind = own.ready(act)?;
                let note = Note::new(kind.id, self.lang, vec![String::new(); kind.fields.len()]);
                (kind, note, vec![], false)
            }
            Some(id) => {
                let Some(mut note) = Note::read(act, id)? else {
                    return said("This card was deleted meanwhile.");
                };
                let Some(old_kind) = Kind::read(act, note.kind)? else {
                    return said("This card has no note type.");
                };
                let was = cards(&old_kind, &note);
                if self.kind != note.kind {
                    if let Some(missing) = self.missing() {
                        return said(missing);
                    }
                    let kind = match self.own {
                        Some(own) => own.ready(act)?,
                        None => {
                            let Some(k) = Kind::read(act, self.kind)? else {
                                return said("This card has no note type.");
                            };
                            k
                        }
                    };
                    note.kind = kind.id;
                    note.fields = vec![String::new(); kind.fields.len()];
                    (kind, note, was, true)
                } else {
                    (old_kind, note, was, false)
                }
            }
        };
        self.apply(&kind, &mut note, kind_changed);
        for m in self.fields.iter().flat_map(|f| &f.media) {
            if let Some(stored) = &m.stored {
                media::add(act, stored)?;
            }
        }
        if self.note.is_none() {
            note.source.clone_from(&self.source);
            if note.lang.is_none() {
                note.lang = language(&kind, &note);
            }
        }
        let now = self.asks(&kind, &note)?;
        let mut out = Written {
            note: note.id,
            ..Written::default()
        };
        let id = note.id;
        act.put_note(note)?;
        let here = Card::of_note(act, id)?;
        let deck = here.first().map(|c| c.deck).or(self.deck);
        let Some(deck) = deck else {
            return said("Choose a deck first.");
        };
        // If converting between card types (e.g. a `{{c2::...}}` Cloze card with
        // only `ord = 1` converted to `Own::Write` expecting `ord = 0`), remap the
        // existing card's `ord` in place so its review history and dates stay intact.
        let mut here = here;
        if !now.is_empty()
            && !here.is_empty()
            && here.iter().all(|c| !now.contains(&c.ord))
            && let Some(first) = here.first_mut()
        {
            let target_ord = now[0];
            first.ord = target_ord;
            first.changed = crate::store::now_ms().max(first.changed + 1);
            act.put_card(first)?;
        }
        for &ord in now.iter().filter(|n| !was.contains(n)) {
            if here.iter().any(|c| c.ord == ord) {
                continue;
            }
            let card = Card::new(id, ord, deck);
            act.put_card(&card)?;
            out.added.push(card.id);
        }
        // In a deck from Anki a card stays, as it does there, unless its gap
        // is gone.
        if self.own.is_some() || kind.cloze {
            let gone = here
                .iter()
                .filter(|c| was.contains(&c.ord) && !now.contains(&c.ord));
            out.removed = gone.map(|c| c.id).collect();
            act.delete_cards(&out.removed)?;
        }
        Ok(out)
    }
}

/// By its script, if that says it.
pub fn guess(text: &str) -> Option<Lang> {
    let own = |c: char| matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF);
    text.contains(own).then(|| script_lang([text.to_owned()]))
}

/// The language of a word in a deck of the language `deck`. Characters alone
/// may be Chinese or Japanese; else the script knows better than the deck.
pub fn word_lang(word: &str, deck: Option<Lang>) -> Option<Lang> {
    match (guess(word), deck) {
        (Some(Lang::Zh), Some(d)) if !d.is_latin() => Some(d),
        (Some(g), _) => Some(g),
        (None, d) => d,
    }
}

/// By the script of what is asked.
fn language(kind: &Kind, note: &Note) -> Option<Lang> {
    let of = |want: &[Role]| -> String {
        let fields = kind.roles.iter().zip(&note.fields);
        let fields = fields.filter(|(r, _)| want.contains(r));
        fields.map(|(_, f)| field::text(f) + "\n").collect()
    };
    guess(&of(&[Role::Word, Role::Sentence]))
}

/// Wraps what is selected in a gap, with the next free number, or with `same`
/// the last one. The text, and where the cursor goes (in bytes).
pub fn make_gap(text: &str, from: usize, to: usize, same: bool) -> (String, usize) {
    let (from, to) = (from.min(to).min(text.len()), from.max(to).min(text.len()));
    if !text.is_char_boundary(from) || !text.is_char_boundary(to) {
        return (text.into(), to);
    }
    let last = card::cloze::numbers(text).last().copied().unwrap_or(0);
    let number = if same { last.max(1) } else { last + 1 };
    let inner = &text[from..to];
    // Spaces that were caught with it stay outside.
    let (a, b) = (
        inner.len() - inner.trim_start().len(),
        inner.trim_end().len(),
    );
    let (lead, inner, tail) = if a >= b {
        ("", "", inner)
    } else {
        (&inner[..a], &inner[a..b], &inner[b..])
    };
    let head = format!("{}{lead}{{{{c{number}::{inner}", &text[..from]);
    let cursor = head.len() + if inner.is_empty() { 0 } else { 2 };
    (format!("{head}}}}}{tail}{}", &text[to..]), cursor)
}

/// Extracts the first `{{cN::answer}}` inner answer from a cloze field (without hint).
pub(crate) fn first_cloze_answer(text: &str) -> Option<String> {
    let start = text.find("{{c")?;
    let after = &text[start + 3..];
    let sep = after.find("::")?;
    if after[..sep].is_empty() || !after[..sep].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let body = &after[sep + 2..];
    let end = body.find("}}")?;
    let inner = &body[..end];
    let answer = inner.split_once("::").map_or(inner, |(a, _)| a).trim();
    (!answer.is_empty()).then(|| answer.to_owned())
}

/// Wraps `word` in `{{c1::word}}` inside `sentence` (or returns `{{c1::word}}` alone).
pub(crate) fn wrap_cloze_word(sentence: &str, word: &str) -> String {
    let sentence = sentence.trim();
    let word = word.trim();
    if !card::cloze::numbers(sentence).is_empty() {
        return sentence.to_owned();
    }
    if sentence.is_empty() && !card::cloze::numbers(word).is_empty() {
        return word.to_owned();
    }
    if !sentence.is_empty() && !word.is_empty() {
        if let Some(pos) = sentence.find(word) {
            return format!(
                "{}{{{{c1::{word}}}}}{}",
                &sentence[..pos],
                &sentence[pos + word.len()..]
            );
        }
        return format!("{{{{c1::{word}}}}}<br>{sentence}");
    }
    if !word.is_empty() {
        return format!("{{{{c1::{word}}}}}");
    }
    if !sentence.is_empty() {
        return format!("{{{{c1::{sentence}}}}}");
    }
    String::new()
}

/// Maps fields of an existing note from `from_kind` into `to` (`Own::TEXT_KINDS`),
/// preserving content by [`Role`] and converting cleanly to/from Cloze and Front-and-back.
pub fn convert_note_fields(from_kind: &Kind, from_fields: &[String], to: Own) -> Vec<String> {
    let target = to.kind();
    let mut out = vec![String::new(); target.fields.len()];
    let find_role = |role: Role| -> Option<&str> {
        from_kind
            .roles
            .iter()
            .zip(from_fields)
            .find(|(r, v)| **r == role && !v.trim().is_empty())
            .map(|(_, v)| v.as_str())
    };
    let find_name = |name: &str| -> Option<&str> {
        from_kind
            .fields
            .iter()
            .zip(from_fields)
            .find(|(n, v)| n.eq_ignore_ascii_case(name) && !v.trim().is_empty())
            .map(|(_, v)| v.as_str())
    };

    // 1. Direct role-to-role transfer for all matching roles.
    for (i, role) in target.roles.iter().copied().enumerate() {
        if role == Role::Mode || role == Role::Hidden {
            continue;
        }
        if let Some(val) = find_role(role) {
            out[i] = val.to_owned();
        }
    }

    // 2. Smart bridge for Cloze (`Own::Gaps`) and Front-and-back (`Own::Sides`).
    match to {
        Own::Gaps => {
            let word = find_role(Role::Word).map(card::plain).unwrap_or_default();
            let sent = find_role(Role::Sentence).unwrap_or("");
            if let Some(text_at) = Own::Gaps.at("Text") {
                out[text_at] = wrap_cloze_word(sent, &word);
            }
            if let Some(extra_at) = Own::Gaps.at("Extra") {
                let mut parts = Vec::new();
                if let Some(r) = find_role(Role::Reading) {
                    parts.push(r.to_owned());
                }
                if let Some(m) = find_role(Role::Meaning) {
                    parts.push(m.to_owned());
                }
                if let Some(e) = find_name("Extra")
                    && parts.is_empty()
                {
                    parts.push(e.to_owned());
                }
                if !parts.is_empty() {
                    out[extra_at] = parts.join("<br>");
                }
            }
            if let Some(src_at) = Own::Gaps.at("Source")
                && let Some(src) = find_name("Source").or_else(|| find_role(Role::Notes))
            {
                out[src_at] = src.to_owned();
            }
        }
        Own::Sides => {
            if let Some(front_at) = Own::Sides.at("Front")
                && out[front_at].trim().is_empty()
                && let Some(sent) = find_role(Role::Sentence)
            {
                let plain_sent = crate::search::cloze(sent);
                out[front_at] = first_cloze_answer(sent).unwrap_or(plain_sent);
            }
            if let Some(back_at) = Own::Sides.at("Back") {
                if out[back_at].trim().is_empty()
                    && let Some(extra) = find_name("Extra").or_else(|| find_role(Role::Notes))
                {
                    out[back_at] = extra.to_owned();
                } else if let Some(reading) = find_role(Role::Reading)
                    && !out[back_at].contains(reading)
                {
                    out[back_at] = format!("{reading}<br>{}", out[back_at]);
                }
            }
        }
        Own::Word | Own::Write => {
            // Coming from Cloze: recover the clozed answer as Word, un-clozed Text as Sentence,
            // and Extra as Meaning if Meaning was empty.
            if from_kind.cloze {
                if let Some(sent) = find_role(Role::Sentence) {
                    if let Some(word_at) = to.at("Word")
                        && out[word_at].trim().is_empty()
                    {
                        out[word_at] = first_cloze_answer(sent)
                            .unwrap_or_else(|| crate::search::cloze(&card::plain(sent)));
                    }
                    if let Some(sent_at) = to.at("Sentence") {
                        out[sent_at] = crate::search::cloze(sent);
                    }
                }
                if let Some(mean_at) = to.at("Meaning")
                    && out[mean_at].trim().is_empty()
                    && let Some(extra) = find_name("Extra")
                {
                    out[mean_at] = extra.to_owned();
                }
                if let Some(src_at) = to.at("Source")
                    && let Some(src) = find_name("Source")
                {
                    out[src_at] = src.to_owned();
                } else if let Some(src_at) = to.at("Source")
                    && find_name("Extra").is_some_and(|e| out[src_at] == e)
                {
                    out[src_at].clear();
                }
            }
            // Senren and similar note types store the sentence only in SentenceReading.
            if let Some(sent_at) = to.at("Sentence")
                && out[sent_at].trim().is_empty()
                && let Some(sr) = find_role(Role::SentenceReading)
            {
                out[sent_at] = sr.to_owned();
            }
            // Fallback: if Word is still empty, take the first non-empty field.
            if let Some(word_at) = to.at("Word")
                && out[word_at].trim().is_empty()
                && let Some(first) = from_fields.iter().find(|f| !f.trim().is_empty())
            {
                out[word_at] = first.clone();
            }
        }
        Own::Picture => {}
    }

    out
}

/// Converts the notes of `cards` to card type `to`, mapping fields by role while
/// preserving all review history, scheduling dates, deck placement, tags, source,
/// and media. Returns how many notes changed type.
pub fn convert_notes(act: &Act, cards: &[i64], to: Own) -> Result<usize> {
    if !crate::own::TEXT_KINDS.contains(&to) {
        return said("Cards can only be converted to Word, Writing, Front and back, or Cloze.");
    }
    let target = to.ready(act)?;
    let mut done_notes = std::collections::HashSet::new();
    let mut changed = 0usize;
    for &card_id in cards {
        let Some(card) = Card::read(act, card_id)? else {
            continue;
        };
        if !done_notes.insert(card.note) {
            continue;
        }
        let Some(mut note) = Note::read(act, card.note)? else {
            continue;
        };
        if note.kind == target.id {
            continue;
        }
        let Some(from_kind) = Kind::read(act, note.kind)? else {
            continue;
        };
        let new_fields = convert_note_fields(&from_kind, &note.fields, to);
        note.kind = target.id;
        note.fields = new_fields;
        let used: Vec<String> = note.fields.iter().flat_map(|f| media::names(f)).collect();
        note.media.retain(|name, _| {
            used.contains(name)
                || used
                    .iter()
                    .any(|u| media::unquoted(u).as_ref() == Some(name))
        });
        let now_ords = self::cards(&target, &note);
        if now_ords.is_empty() {
            continue;
        }
        let note_id = note.id;
        act.put_note(note)?;
        // Preserve existing cards' review history: if no existing card matches
        // `now_ords` (e.g. a `{{c2::...}}` Cloze note with only `ord = 1`
        // converted to `Own::Write` needing `ord = 0`), remap the first card's
        // `ord` in place. Also create any newly required cards (e.g. multi-cloze)
        // and remove extra cards that no longer exist on the target kind.
        let mut existing = Card::of_note(act, note_id)?;
        let deck_id = existing.first().map(|c| c.deck);
        if !existing.is_empty()
            && existing.iter().all(|c| !now_ords.contains(&c.ord))
            && let Some(first) = existing.first_mut()
        {
            first.ord = now_ords[0];
            first.changed = crate::store::now_ms().max(first.changed + 1);
            act.put_card(first)?;
        }
        if let Some(deck) = deck_id {
            for &ord in &now_ords {
                if !existing.iter().any(|c| c.ord == ord) {
                    let card = Card::new(note_id, ord, deck);
                    act.put_card(&card)?;
                    existing.push(card);
                }
            }
        }
        let remove: Vec<i64> = existing
            .iter()
            .filter(|c| !now_ords.contains(&c.ord))
            .map(|c| c.id)
            .collect();
        if !remove.is_empty() && remove.len() < existing.len() {
            act.delete_cards(&remove)?;
        }
        changed += 1;
    }
    Ok(changed)
}

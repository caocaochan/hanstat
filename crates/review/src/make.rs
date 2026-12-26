//! New cards for words the user met while reading.

use crate::edit::{self, Draft, Written};
use crate::media::Stored;
use crate::own::Own;
use crate::store::{Act, Card, Deck, Kind, Note, Role, Source, get};
use crate::{Result, search};
use hanstat_reading_core::anki_template::{
    AnkiCardData, AnkiCardMedia, AnkiSentenceCloze, escape_anki_html, resolve_anki_marker,
};
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the + in the popup puts a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goes {
    Yedu,
    Anki,
    Both,
}

impl Goes {
    pub const ALL: [Self; 3] = [Self::Yedu, Self::Anki, Self::Both];

    pub fn here(self) -> bool {
        self != Self::Anki
    }
    pub fn to_anki(self) -> bool {
        self != Self::Yedu
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Yedu => "yedu",
            Self::Anki => "anki",
            Self::Both => "both",
        }
    }
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.tag() == tag)
    }

    /// Where a card goes now; `None`: the user is asked. `asked`: what they
    /// chose for this language. `review`, `anki`: what is set up.
    pub fn now(asked: Option<Self>, review: bool, anki: bool) -> Option<Self> {
        match (review, anki) {
            (true, true) => asked,
            (true, false) => Some(Self::Yedu),
            (false, _) => Some(Self::Anki),
        }
    }
}

/// The word a dictionary writes it, or the book.
pub fn headword(data: &AnkiCardData) -> &str {
    if data.headword.is_empty() {
        &data.book_word
    } else {
        &data.headword
    }
}

/// What the first dictionary says, short enough to be learnt.
fn meaning(data: &AnkiCardData) -> String {
    let none = AnkiCardMedia::default();
    let typed = || resolve_anki_marker("main-definition", data, &none).unwrap_or_default();
    let Some(first) = data.glossaries.first().filter(|_| !data.unlisted) else {
        return typed();
    };
    let lines: Vec<&str> = first
        .plain_lines
        .iter()
        .flat_map(|l| l.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let long = lines.len() > 12 || lines.iter().map(|l| l.chars().count()).sum::<usize>() > 600;
    let own = first.html_glossaries.iter().any(|h| !h.trim().is_empty());
    if lines.is_empty() || long && own {
        // As the dictionary lays it out, without its name before it.
        let html: String = first
            .html_glossaries
            .iter()
            .map(|h| {
                format!(
                    "<div>{}</div>",
                    hanstat_reading_core::anki_template::strip_anki_glossary_html(h)
                )
            })
            .collect();
        return if own { html } else { typed() };
    }
    if let [one] = lines[..] {
        return escape_anki_html(one).replace("&quot;", "\"");
    }
    let li: String = lines
        .iter()
        .map(|l| format!("<li>{}</li>", escape_anki_html(l).replace("&quot;", "\"")))
        .collect();
    format!("<ol>{li}</ol>")
}

/// The fields of a word, by their names in [`Own::Word`].
pub fn word_fields(data: &AnkiCardData) -> Vec<(&'static str, String)> {
    let none = AnkiCardMedia::default();
    let of = |marker: &str| resolve_anki_marker(marker, data, &none).unwrap_or_default();
    let furigana = of("furigana-plain");
    let sentence = data.cloze.full();
    let sentence = sentence.trim();
    let only_word = sentence == headword(data) || sentence == data.book_word;
    let mut out = vec![
        ("Word", of("expression")),
        ("Reading", of("reading")),
        ("Meaning", meaning(data)),
        ("Pitch", of("pitch-accent-positions")),
        ("Source", of("document-title")),
    ];
    if furigana.contains('[') {
        out.push(("Furigana", furigana));
    }
    if !sentence.is_empty() && !only_word {
        out.push(("Sentence", of("sentence")));
    }
    if data.glossaries.len() > 1 && !data.unlisted {
        out.push(("Dictionaries", of("glossary")));
    }
    out.retain(|f| !f.1.trim().is_empty());
    out
}

/// A file for a card: its name, and where it is.
pub type File = (String, Stored);

/// Everything for the card of a word.
#[derive(Clone, Debug, Default)]
pub struct Word {
    pub data: AnkiCardData,
    pub source: Option<Source>,
    pub picture: Option<File>,
    pub word_audio: Option<File>,
    pub sentence_audio: Option<File>,
    pub tags: Vec<String>,
}

impl Word {
    pub fn draft(&self, media: &Path) -> Draft {
        self.draft_as(Own::Word, media)
    }

    pub fn draft_as(&self, own: Own, media: &Path) -> Draft {
        match own {
            Own::Word | Own::Write => {
                let mut draft = Draft::new(own, None, Some(self.data.lang));
                draft.fill(&self.data);
                for (role, file) in [
                    (Role::Picture, &self.picture),
                    (Role::WordAudio, &self.word_audio),
                    (Role::SentenceAudio, &self.sentence_audio),
                ] {
                    let at = draft.fields.iter().position(|f| f.role == role);
                    if let (Some(at), Some((name, stored))) = (at, file) {
                        draft.give(at, name, stored, media, true);
                    }
                }
                draft.source.clone_from(&self.source);
                draft.tags = self.tags.join(", ");
                draft
            }
            Own::Gaps => {
                let mut draft = Draft::new(Own::Gaps, None, Some(self.data.lang));
                let word = headword(&self.data);
                let sentence = self.data.cloze.full();
                if let Some(f) = draft.field_mut(Role::Sentence) {
                    f.text = edit::wrap_cloze_word(sentence.trim(), word);
                }
                let reading = {
                    let none = AnkiCardMedia::default();
                    resolve_anki_marker("reading", &self.data, &none).unwrap_or_default()
                };
                let mean = crate::card::plain(&meaning(&self.data));
                let extra = [reading.trim(), mean.trim()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(extra_at) = draft.fields.iter().position(|f| f.name == "Extra") {
                    draft.fields[extra_at].text = extra;
                    for file in [&self.picture, &self.word_audio, &self.sentence_audio]
                        .into_iter()
                        .flatten()
                    {
                        draft.give(extra_at, &file.0, &file.1, media, false);
                    }
                }
                if let Some(src_at) = draft.fields.iter().position(|f| f.name == "Source") {
                    let none = AnkiCardMedia::default();
                    draft.fields[src_at].text =
                        resolve_anki_marker("document-title", &self.data, &none)
                            .unwrap_or_default();
                }
                draft.source.clone_from(&self.source);
                draft.tags = self.tags.join(", ");
                draft
            }
            Own::Sides => {
                let mut draft = Draft::new(Own::Sides, None, Some(self.data.lang));
                let word = headword(&self.data);
                if let Some(f) = draft.field_mut(Role::Word) {
                    f.text = word.to_owned();
                }
                let reading = {
                    let none = AnkiCardMedia::default();
                    resolve_anki_marker("reading", &self.data, &none).unwrap_or_default()
                };
                let mean = crate::card::plain(&meaning(&self.data));
                let sentence = self.data.cloze.full();
                let back = [reading.trim(), mean.trim(), sentence.trim()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(back_at) = draft.fields.iter().position(|f| f.role == Role::Meaning) {
                    draft.fields[back_at].text = back;
                    for file in [&self.picture, &self.word_audio, &self.sentence_audio]
                        .into_iter()
                        .flatten()
                    {
                        draft.give(back_at, &file.0, &file.1, media, false);
                    }
                }
                if let Some(src_at) = draft.fields.iter().position(|f| f.name == "Source") {
                    let none = AnkiCardMedia::default();
                    draft.fields[src_at].text =
                        resolve_anki_marker("document-title", &self.data, &none)
                            .unwrap_or_default();
                }
                draft.source.clone_from(&self.source);
                draft.tags = self.tags.join(", ");
                draft
            }
            Own::Picture => {
                let mut draft = Draft::new(Own::Picture, None, Some(self.data.lang));
                if let Some(f) = draft.fields.iter_mut().find(|f| f.name == "Header") {
                    f.text = headword(&self.data).to_owned();
                }
                if let Some(at) = draft.fields.iter().position(|f| f.role == Role::Picture)
                    && let Some((name, stored)) = &self.picture
                {
                    draft.give(at, name, stored, media, true);
                }
                draft.source.clone_from(&self.source);
                draft.tags = self.tags.join(", ");
                draft
            }
        }
    }
}

/// The sentence with the word marked, or without a mark if it isn't in it.
pub fn cloze_around(sentence: &str, word: &str) -> AnkiSentenceCloze {
    let at = Some(word).filter(|w| !w.is_empty());
    let at = at.and_then(|w| sentence.find(w));
    let (from, to) = at.map_or((0, 0), |from| (from, from + word.len()));
    AnkiSentenceCloze {
        prefix: sentence[..from].into(),
        body: sentence[from..to].into(),
        suffix: sentence[to..].into(),
        ..Default::default()
    }
}

/// What a dictionary says about a word that was only kept by name, such as a
/// saved one. What is known already stays.
pub fn complete(data: &mut AnkiCardData, found: AnkiCardData) {
    let mine = std::mem::replace(data, found);
    let (title, cloze) = (mine.book_title, mine.cloze);
    data.headword = mine.headword;
    data.book_word = mine.book_word;
    data.typed_definition = mine.typed_definition;
    data.typed_reading = mine.typed_reading;
    if data.reading.is_empty() {
        data.reading = mine.reading;
    }
    (data.book_title, data.cloze) = (title, cloze);
}

/// A passage as the front of a card, for the window: the user writes what is
/// on the back. A note the user made about it is there already.
pub fn passage(data: &AnkiCardData, source: Option<Source>, tags: &[String]) -> Draft {
    let mut draft = Draft::new(Own::Sides, None, Some(data.lang));
    let texts = [headword(data), data.typed_definition.trim()];
    for (field, text) in draft.fields.iter_mut().zip(texts) {
        field.text = text.into();
    }
    draft.source = source;
    draft.tags = tags.join(", ");
    draft
}

const WORDS: &str = "Words from books";

/// What [`words_deck`] is called.
pub fn words_deck_name(lang: Option<Lang>) -> String {
    match lang {
        Some(lang) => format!("{} · {WORDS}", lang.spec().native),
        None => "My cards".into(),
    }
}

/// A deck as the user chooses it from a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeckName {
    pub id: i64,
    pub name: String,
    /// With the one it is in.
    pub path: String,
    pub depth: u32,
    pub lang: Option<Lang>,
}

/// All decks, each one after the one it is in.
pub fn deck_names(db: &Connection) -> Result<Vec<DeckName>> {
    let mut all = Deck::all(db)?;
    all.sort_by_cached_key(|d| (d.place, d.name.to_lowercase(), d.id));
    let there = |id: i64| all.iter().any(|d| d.id == id);
    let top = |d: &Deck| d.parent.is_none_or(|p| !there(p));
    let mut open: Vec<(&Deck, u32, String, Option<Lang>)> = vec![];
    open.extend(
        all.iter()
            .rev()
            .filter(|d| top(d))
            .map(|d| (d, 0, String::new(), None)),
    );
    let mut out = vec![];
    while let Some((d, depth, above, lang)) = open.pop() {
        let lang = d.lang.or(lang);
        let path = if above.is_empty() {
            d.name.clone()
        } else {
            format!("{above} · {}", d.name)
        };
        let inside = all
            .iter()
            .rev()
            .filter(|c| c.parent == Some(d.id) && c.id != d.id);
        open.extend(inside.map(|c| (c, depth + 1, path.clone(), lang)));
        out.push(DeckName {
            id: d.id,
            name: d.name.clone(),
            path,
            depth,
            lang,
        });
    }
    Ok(out)
}

/// The deck for words from books in this language, or for cards in none.
/// Honours [`crate::rules::Rules::plus_decks`] first (falling back gracefully
/// if the chosen deck was deleted), then any legacy `words_deck_<lang>` meta
/// key, and finally creates `<Language> · Words from books` when needed.
pub fn words_deck(act: &Act, lang: Option<Lang>) -> Result<i64> {
    let mut rules = crate::rules::Rules::read(act)?;
    if let Some(l) = lang
        && let Some(chosen) = rules.plus_deck(l)
        && Deck::read(act, chosen)?.is_some()
    {
        return Ok(chosen);
    }
    let key = format!("words_deck_{}", lang.map_or("", Lang::tag));
    let kept = get(act, &key)?.and_then(|d| d.parse().ok());
    if let Some(deck) = kept
        && Deck::read(act, deck)?.is_some()
    {
        // Migrate legacy `words_deck_<lang>` meta entry into synced `Rules::plus_decks` (M11.6).
        if let Some(l) = lang
            && rules.plus_deck(l).is_none()
        {
            rules.set_plus_deck(l, Some(deck));
            let _ = rules.save(act);
        }
        return Ok(deck);
    }
    let all = Deck::all(act)?;
    let named = |name: &str, parent: Option<i64>| {
        let mut of = all.iter().filter(|d| d.name == name && d.parent == parent);
        of.next().map(|d| d.id)
    };
    let deck = |name: &str, above: Option<i64>| match named(name, above) {
        Some(d) => Ok(d),
        None => act.add_deck(name, above, lang).map(|d| d.id),
    };
    let deck = match lang {
        Some(l) => deck(WORDS, Some(deck(l.spec().native, None)?))?,
        None => deck(&words_deck_name(None), None)?,
    };
    act.set(&key, &deck.to_string())?;
    Ok(deck)
}

/// The language of a deck or of the one it is in.
pub fn deck_lang(db: &Connection, deck: i64) -> Result<Option<Lang>> {
    let mut at = Some(deck);
    for _ in 0..50 {
        let Some(deck) = at.map(|d| Deck::read(db, d)).transpose()?.flatten() else {
            break;
        };
        if deck.lang.is_some() {
            return Ok(deck.lang);
        }
        at = deck.parent;
    }
    Ok(None)
}

/// Where new cards went last, for the window.
pub fn last_deck(db: &Connection) -> Result<Option<i64>> {
    let kept = get(db, "new_card_deck")?.and_then(|d| d.parse().ok());
    match kept.map(|d| Deck::read(db, d)).transpose()?.flatten() {
        Some(d) => Ok(Some(d.id)),
        None => Ok(db
            .prepare("SELECT deck FROM cards ORDER BY id DESC LIMIT 1")?
            .query_row([], |r| r.get(0))
            .optional()?),
    }
}

/// Adds the card of a new draft. Without a deck, words go to the one for
/// words from books in their language.
pub fn add(act: &Act, draft: &Draft) -> Result<Written> {
    if draft.deck.is_some() {
        if let Some(deck) = draft.deck {
            act.set("new_card_deck", &deck.to_string())?;
        }
        let mut draft = draft.clone();
        if draft.lang.is_none() {
            draft.lang = draft.deck.map(|d| deck_lang(act, d)).transpose()?.flatten();
        }
        return draft.write(act);
    }
    let lang = draft.lang.or_else(|| edit::guess(&draft.title()));
    let deck = Some(words_deck(act, lang)?);
    Draft {
        deck,
        lang,
        ..draft.clone()
    }
    .write(act)
}

/// Takes back a note that was just added, whatever was done since.
pub fn take_back(act: &Act, note: i64) -> Result<()> {
    let cards: Vec<i64> = Card::of_note(act, note)?.iter().map(|c| c.id).collect();
    act.delete_cards(&cards)
}

/// Notes about one of these words, by the word as it is written, the oldest
/// first. For the mark in the popup: about a millisecond.
pub fn with_word(db: &Connection, lang: Option<Lang>, words: &[&str]) -> Result<Vec<i64>> {
    let mut out: Vec<i64> = vec![];
    let mut roles: BTreeMap<i64, Vec<Role>> = BTreeMap::new();
    let mut found = db.prepare_cached("SELECT rowid FROM words WHERE words MATCH ?1 LIMIT 400")?;
    for word in words {
        let word = search::plain(word);
        let Some(query) = search::begins(&word) else {
            continue;
        };
        let ids = found.query_map([query], |r| r.get(0))?;
        for id in ids.collect::<rusqlite::Result<Vec<i64>>>()? {
            let Some(note) = Note::read(db, id)?.filter(|_| !out.contains(&id)) else {
                continue;
            };
            if lang.is_some() && note.lang.is_some() && note.lang != lang {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(e) = roles.entry(note.kind) {
                e.insert(Kind::read(db, note.kind)?.map_or(vec![], |k| k.roles));
            }
            let fields = roles[&note.kind].iter().zip(&note.fields);
            let same = |f: &String| {
                let own = search::plain(f);
                own == word || own.split_whitespace().next() == Some(&word) && f.contains('[')
            };
            if fields
                .filter(|(r, _)| **r == Role::Word)
                .any(|(_, f)| same(f))
            {
                out.push(id);
            }
        }
    }
    out.sort_unstable();
    Ok(out)
}

/// How many cards say where in a book they are from.
pub fn from_book(db: &Connection, book: &str) -> Result<u32> {
    let sql = "SELECT count(*) FROM heads WHERE book=?1";
    Ok(db
        .prepare_cached(sql)?
        .query_row(params![book], |r| r.get(0))?)
}

/// The tags of a card from a book.
pub fn book_tags(title: &str, chapter: Option<u32>) -> Vec<String> {
    let mut out: Vec<String> = vec![edit::tag(title)];
    out.extend(chapter.map(|c| format!("chapter-{}", c + 1)));
    out.retain(|t| !t.is_empty());
    out
}

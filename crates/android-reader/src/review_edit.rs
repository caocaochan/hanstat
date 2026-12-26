//! Writing and changing flashcards for the Kotlin side: a window over the
//! same [`Editing`] as the desktop's, and the + of the popup. Calls that read
//! or write belong off the UI thread; `typed`, `state` and those that draw
//! return at once.
use crate::ReaderError;
use crate::anki::{AnkiTemplateInput, card_data};
use crate::review::error;
use crate::review_desk::{ReviewDesk, ReviewStudy, text};
use hanstat_reading_core::lang::Lang;
use hanstat_review::desk::Desk;
use hanstat_review::edit::Draft;
use hanstat_review::edit::covers::{Drawing, Tool};
use hanstat_review::edit::window::{self, Editing, TAGS, To};
use hanstat_review::make::{self, DeckName, Goes, Word};
use hanstat_review::media::{Stored, shown_name};
use hanstat_review::own::{ALL, Own};
use hanstat_review::store::Source;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A picture or a sound. Without a name it was copied.
#[derive(Clone, uniffi::Record)]
pub struct ReviewFile {
    pub path: String,
    pub name: Option<String>,
}

/// Where a word was found. In a comic: the page, and which bubble.
#[derive(uniffi::Record)]
pub struct ReviewSource {
    pub book: String,
    pub chapter: u32,
    pub offset: u64,
}

/// Everything for the card of a word, or of a passage.
#[derive(uniffi::Record)]
pub struct ReviewWord {
    pub card: AnkiTemplateInput,
    pub source: Option<ReviewSource>,
    /// The chapter that becomes a tag, from 0.
    pub chapter: Option<u32>,
    pub picture: Option<ReviewFile>,
    pub word_audio: Option<ReviewFile>,
    pub sentence_audio: Option<ReviewFile>,
}

#[derive(uniffi::Record)]
pub struct ReviewAdded {
    pub note: i64,
    /// All notes created (may be >1 when multiple card types are enabled for `+`).
    pub notes: Vec<i64>,
    /// What is missing on it, and why.
    pub problem: Option<String>,
}

/// Where a new card goes: `yedu`, `anki` or `both`. None: the user is asked.
/// `kept`: what they chose for the language.
#[uniffi::export]
pub fn review_goes(kept: Option<String>, review: bool, anki: bool) -> Option<String> {
    let kept = kept.and_then(|k| Goes::from_tag(&k));
    Goes::now(kept, review, anki).map(|g| g.tag().into())
}

/// The name of a file in a field, as the user reads it.
#[uniffi::export]
pub fn review_shown_name(file: String) -> String {
    shown_name(&file).into()
}

fn read(desk: &Desk, file: &ReviewFile) -> hanstat_review::Result<(String, Stored)> {
    desk.take_file(file.name.as_deref(), Path::new(&file.path))
}

fn word_of(desk: &Desk, w: ReviewWord) -> (Word, Option<String>) {
    let mut problem = None;
    let mut keep = |what: &str, file: Option<ReviewFile>| {
        let taken = read(desk, &file?);
        taken
            .inspect_err(|e| problem = Some(format!("no {what}: {e}")))
            .ok()
    };
    let word_audio = keep("word audio", w.word_audio);
    let sentence_audio = keep("sentence audio", w.sentence_audio);
    let picture = keep("picture", w.picture);
    let data = card_data(w.card);
    let sentence = data.cloze.full().trim().to_owned();
    let source = w.source.map(|s| Source {
        book: s.book,
        chapter: s.chapter,
        offset: s.offset,
        sentence,
    });
    let from = source.is_some() || !data.book_title.is_empty();
    let tags = match from {
        true => make::book_tags(&data.book_title, w.chapter),
        false => vec![],
    };
    let word = Word {
        data,
        source,
        picture,
        word_audio,
        sentence_audio,
        tags,
    };
    (word, problem)
}

#[uniffi::export]
impl ReviewDesk {
    /// The note of a word, the newest one.
    pub fn with_word(&self, lang: String, words: Vec<String>) -> Result<Option<i64>, ReaderError> {
        let notes = self.desk.with_word(Lang::from_code(&lang), words);
        Ok(notes.map_err(error)?.last().copied())
    }

    /// "+" in the popup. Creates every card type selected in `rules.plus_kinds`.
    pub fn add_word(&self, word: ReviewWord) -> Result<ReviewAdded, ReaderError> {
        let (word, problem) = word_of(&self.desk, word);
        let plus_kinds = self
            .desk
            .read(|db| Ok(hanstat_review::rules::Rules::read(db)?.effective_plus_kinds()))
            .unwrap_or_else(|_| vec![Own::Word]);
        let drafts: Vec<_> = plus_kinds
            .into_iter()
            .map(|own| word.draft_as(own, &self.desk.places.media))
            .collect();
        let written = self.desk.add_many(drafts).map_err(error)?;
        let notes: Vec<i64> = written.into_iter().map(|w| w.note).collect();
        let note = notes.first().copied().unwrap_or(0);
        Ok(ReviewAdded {
            note,
            notes,
            problem,
        })
    }

    /// Takes a card back that was just added.
    pub fn take_back(&self, note: i64) -> Result<(), ReaderError> {
        self.desk.take_back(note).map_err(error)
    }

    /// Takes multiple cards back that were added together.
    pub fn take_back_many(&self, notes: Vec<i64>) -> Result<(), ReaderError> {
        self.desk.take_back_many(notes).map_err(error)
    }

    /// The window for a new card.
    pub fn new_card(&self) -> Result<ReviewEditor, ReaderError> {
        let last = self.desk.read(|db| {
            let rules = hanstat_review::rules::Rules::read(db)?;
            let mut deck = make::last_deck(db)?;
            let mut lang = deck.map(|d| make::deck_lang(db, d)).transpose()?.flatten();
            if deck.is_none()
                && let Some((code, id)) = rules.plus_decks.iter().next()
            {
                deck = Some(*id);
                lang = Lang::from_code(code);
            }
            Ok(Draft::new(Own::Word, deck, lang))
        });
        self.window(last.map_err(error)?)
    }

    /// The window with the card that [`Self::add_word`] would add.
    pub fn new_word(&self, word: ReviewWord) -> Result<ReviewEditor, ReaderError> {
        let (word, _) = word_of(&self.desk, word);
        self.window(word.draft(&self.desk.places.media))
    }

    /// The window with a marked passage on the front.
    pub fn new_passage(&self, word: ReviewWord) -> Result<ReviewEditor, ReaderError> {
        let (word, _) = word_of(&self.desk, word);
        self.window(make::passage(&word.data, word.source, &word.tags))
    }

    pub fn edit(&self, note: i64) -> Result<ReviewEditor, ReaderError> {
        self.window(self.desk.draft(note).map_err(error)?)
    }
}

impl ReviewDesk {
    fn window(&self, draft: Draft) -> Result<ReviewEditor, ReaderError> {
        let (decks, plus_decks) = self
            .desk
            .read(|db| {
                Ok((
                    make::deck_names(db)?,
                    hanstat_review::rules::Rules::read(db)?.plus_decks,
                ))
            })
            .map_err(error)?;
        Ok(ReviewEditor {
            desk: self.desk.clone(),
            open: Mutex::new((Editing::new(draft), decks)),
            plus_decks,
        })
    }
}

#[derive(uniffi::Record)]
pub struct ReviewWritten {
    pub note: i64,
    /// What to tell the user.
    pub said: String,
}

#[derive(uniffi::Record)]
pub struct ReviewGap {
    pub text: String,
    /// Where the cursor goes.
    pub cursor: u32,
}

#[derive(uniffi::Object)]
pub struct ReviewEditor {
    desk: Arc<Desk>,
    open: Mutex<(Editing, Vec<DeckName>)>,
    plus_decks: BTreeMap<String, i64>,
}

impl ReviewEditor {
    fn open(&self) -> MutexGuard<'_, (Editing, Vec<DeckName>)> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn draw(&self, f: impl FnOnce(&mut Drawing)) {
        self.open().0.draw(f);
    }

    fn complete(&self) -> Result<Draft, ReaderError> {
        let draft = self.open().0.written();
        match draft.missing() {
            Some(missing) => Err(error(missing)),
            None => Ok(draft),
        }
    }
}

fn place(at: Option<u32>) -> Option<usize> {
    at.map(|a| a as usize)
}

/// Bytes before this many UTF-16 units.
fn byte(text: &str, units: u32) -> usize {
    let mut seen = 0;
    for (at, c) in text.char_indices() {
        if seen >= units {
            return at;
        }
        seen += c.len_utf16() as u32;
    }
    text.len()
}

#[uniffi::export]
impl ReviewEditor {
    /// The draft with what the window needs to know about it: `new`,
    /// `label` of its deck, `gaps`, `fills`, `undo`, `drawing`, and for each
    /// field `hint` and `hidden`.
    pub fn state(&self) -> Result<String, ReaderError> {
        let open = self.open();
        let (e, decks) = &*open;
        let mut all = serde_json::to_value(&e.draft).map_err(error)?;
        for (at, _) in e.draft.fields.iter().enumerate() {
            let field = &mut all["fields"][at];
            field["hint"] = json!(e.hint(at));
            field["hidden"] = json!(e.hides(at));
        }
        all["new"] = json!(e.is_new());
        all["can_change_kind"] = json!(e.can_change_kind());
        all["label"] = json!(e.deck_label_with_plus(decks, &self.plus_decks));
        all["gaps"] = json!(e.has_gaps());
        all["fills"] = json!(e.can_fill());
        all["undo"] = json!(e.can_undo());
        all["drawing"] = json!(e.drawing.is_some());
        text(&all)
    }

    /// `[DeckName]`
    pub fn decks(&self) -> Result<String, ReaderError> {
        text(&self.open().1)
    }

    /// `at`: the field, None for the tags.
    pub fn typed(&self, at: Option<u32>, text: String) {
        self.open().0.typed(place(at).unwrap_or(TAGS), &text);
    }

    pub fn step(&self, back: bool) {
        self.open().0.step(back);
    }

    /// Word, writing, front and back, gaps or picture, by its place in `ALL`.
    pub fn choose_kind(&self, at: u32) -> bool {
        let own = ALL.get(at as usize);
        own.is_some_and(|own| self.open().0.change_kind(*own))
    }

    /// Selects a card type by its tag (`word`, `write`, `sides`, `gaps`, `picture`).
    pub fn choose_kind_name(&self, own: String) -> bool {
        let parsed: Option<Own> = serde_json::from_value(serde_json::Value::String(own)).ok();
        parsed.is_some_and(|o| self.open().0.change_kind(o))
    }

    pub fn choose_deck(&self, deck: Option<i64>) {
        let (e, decks) = &mut *self.open();
        e.choose_deck(deck, decks);
    }

    pub fn add_deck(&self, name: String) -> Result<(), ReaderError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Ok(());
        }
        let made = self
            .desk
            .write(move |s| s.act("Add deck", |act| act.add_deck(&name, None, None)));
        let deck = made.map_err(error)?.id;
        let names = self.desk.read(make::deck_names).map_err(error)?;
        let (e, decks) = &mut *self.open();
        *decks = names;
        e.choose_deck(Some(deck), decks);
        Ok(())
    }

    pub fn set_reverse(&self, on: bool) {
        self.open().0.draft.reverse = Some(on);
    }
    pub fn set_typed(&self, on: bool) {
        self.open().0.draft.typed = Some(on);
    }

    /// Puts files on the card. `focus`: the field with the cursor, which may
    /// send it to a better one. `field`: this one and no other. `instead`:
    /// what it takes the place of. What is wrong with one of them.
    pub fn take(
        &self,
        files: Vec<ReviewFile>,
        focus: Option<u32>,
        field: Option<u32>,
        instead: Option<String>,
    ) -> Option<String> {
        let (mut good, mut bad) = (vec![], None);
        for file in &files {
            match read(&self.desk, file) {
                Ok(f) => good.push(f),
                Err(e) => bad = Some(e.to_string()),
            }
        }
        let to = To {
            focus: place(focus),
            field: place(field),
            instead,
        };
        self.open().0.give(&good, &to, &self.desk.places.media);
        bad
    }

    pub fn remove(&self, at: u32, name: String) {
        self.open().0.remove(at as usize, &name);
    }

    /// The language to look the word up in; empty: that of the Library.
    pub fn word_lang(&self) -> String {
        let lang = self.open().0.word_lang();
        lang.map_or("", Lang::tag).into()
    }

    /// The word, or whatever the card asks for.
    pub fn title(&self) -> String {
        self.open().0.draft.title()
    }

    /// What the dictionaries say about the word, into the empty fields.
    pub fn fill(&self, card: AnkiTemplateInput) {
        let data = card_data(card);
        let e = &mut self.open().0;
        e.keep();
        e.draft.fill(&data);
    }

    /// Where a gap is made, if `last` had the cursor last.
    pub fn gap_field(&self, last: Option<u32>) -> Option<u32> {
        self.open().0.gap_field(place(last)).map(|at| at as u32)
    }

    /// Makes what is selected a gap. `from` and `to` in UTF-16.
    pub fn gap(&self, at: u32, from: u32, to: u32, same: bool) -> Result<ReviewGap, ReaderError> {
        let e = &mut self.open().0;
        let at = at as usize;
        let Some(field) = e.draft.fields.get(at) else {
            return Err(error("There is no such field"));
        };
        let (from, to) = (byte(&field.text, from), byte(&field.text, to));
        let cursor = e.gap(at, from, to, same).map_err(error)?;
        let text = e.draft.fields[at].text.clone();
        let cursor = text[..cursor].encode_utf16().count() as u32;
        Ok(ReviewGap { text, cursor })
    }

    /// What to say before the window closes; None: it may.
    pub fn leave(&self) -> Option<String> {
        self.open().0.leave().err().map(Into::into)
    }

    /// Whether anything is to be saved.
    pub fn changed(&self) -> bool {
        self.open().0.changed()
    }

    /// Adds the card and is ready for the next one.
    pub fn add(&self) -> Result<ReviewWritten, ReaderError> {
        let draft = self.complete()?;
        let added = self.desk.add(draft.clone()).map_err(error)?;
        let names = self.desk.read(make::deck_names).map_err(error)?;
        let (e, decks) = &mut *self.open();
        *decks = names;
        e.next_card(&draft, decks);
        Ok(ReviewWritten {
            note: added.note,
            said: window::added(&draft, added.added.len()),
        })
    }

    /// Whether a changed card can be saved like this.
    pub fn check(&self) -> Result<(), ReaderError> {
        self.desk.check(self.complete()?).map_err(error)
    }

    /// Saves a card that isn't on the screen of a round.
    pub fn save(&self) -> Result<(), ReaderError> {
        let draft = self.open().0.written();
        self.desk.save(draft).map(drop).map_err(error)
    }

    /// Saves the card on the screen of a round, which stays there. False: it
    /// is another one.
    pub fn save_studied(&self, study: &ReviewStudy) -> bool {
        let draft = self.open().0.written();
        study.edit(draft)
    }

    // -------------------------------------------------------- the picture

    /// `covers::View`, with `all`: whether the other parts are covered, too.
    pub fn drawing(&self) -> Result<Option<String>, ReaderError> {
        let open = self.open();
        let Some(d) = &open.0.drawing else {
            return Ok(None);
        };
        let mut view = serde_json::to_value(d.view()).map_err(error)?;
        view["all"] = json!(d.all);
        view["wide"] = json!(d.wide());
        text(&view).map(Some)
    }

    pub fn choose_tool(&self, at: u32) {
        let tools = [Tool::Select, Tool::Rect, Tool::Ellipse, Tool::Polygon];
        if let Some(tool) = tools.get(at as usize) {
            self.draw(|d| d.choose(*tool));
        }
    }
    pub fn cover_all(&self, on: bool) {
        self.draw(|d| d.all = on);
    }
    /// Places are parts of the picture, from 0 to 1. `near`: how far off a
    /// finger may be, as part of its height.
    pub fn press(&self, x: f32, y: f32, near: f32) {
        self.draw(|d| d.press(x, y, near));
    }
    pub fn drag(&self, x: f32, y: f32) {
        self.draw(|d| d.drag(x, y));
    }
    pub fn release(&self) {
        self.draw(Drawing::release);
    }
    /// Back: the open polygon goes, or what is selected. Whether there was
    /// something.
    pub fn back(&self) -> bool {
        let mut had = false;
        self.draw(|d| had = d.leave());
        had
    }
    pub fn close_shape(&self) {
        self.draw(Drawing::close);
    }
    pub fn delete_cover(&self) {
        self.draw(Drawing::delete);
    }
    pub fn undo_cover(&self) {
        self.draw(Drawing::undo);
    }
    pub fn redo_cover(&self) {
        self.draw(Drawing::redo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn word(word: &str) -> ReviewWord {
        let empty = String::new;
        ReviewWord {
            card: AnkiTemplateInput {
                headword: word.into(),
                book_word: word.into(),
                reading: "wàng diào".into(),
                pron: vec![],
                pitch: vec![],
                gender: empty(),
                inflection_trace: empty(),
                unlisted: false,
                lang_code: "zh".into(),
                forms: vec![],
                typed_reading: empty(),
                typed_definition: "to forget".into(),
                glossaries: vec![],
                freqs: vec![],
                cloze_prefix: "一口下去，".into(),
                cloze_body: word.into(),
                cloze_suffix: "一件烦心事。".into(),
                multi_span_html: empty(),
                scripts_simp: empty(),
                scripts_trad: empty(),
                book_title: "猫巷 夜话".into(),
                word_audio_tag: empty(),
                sentence_audio_tag: empty(),
                picture_tag: empty(),
            },
            source: Some(ReviewSource {
                book: "abc".into(),
                chapter: 11,
                offset: 42,
            }),
            chapter: Some(11),
            picture: None,
            word_audio: None,
            sentence_audio: None,
        }
    }

    fn state(e: &ReviewEditor) -> Value {
        serde_json::from_str(&e.state().unwrap()).unwrap()
    }

    #[test]
    fn a_word_becomes_a_card_and_is_changed() {
        let dir = tempfile::tempdir().unwrap();
        let desk = ReviewDesk::open(dir.path().to_string_lossy().into(), vec![]).unwrap();
        let none = desk.with_word("zh".into(), vec!["忘掉".into()]).unwrap();
        assert_eq!(none, None);
        let mut w = word("忘掉");
        w.picture = Some(ReviewFile {
            path: dir.path().join("nothing.png").to_string_lossy().into(),
            name: None,
        });
        let added = desk.add_word(w).unwrap();
        assert!(added.problem.unwrap().starts_with("no picture: "));
        let found = desk.with_word("zh".into(), vec!["忘掉".into()]).unwrap();
        assert_eq!(found, Some(added.note));

        let e = desk.edit(added.note).unwrap();
        let s = state(&e);
        assert_eq!(
            (&s["new"], &s["tags"]),
            (&json!(false), &json!("猫巷-夜话, chapter-12"))
        );
        let meaning = s["fields"].as_array().unwrap().iter();
        let at = meaning
            .clone()
            .position(|f| f["role"] == "meaning")
            .unwrap() as u32;
        assert_eq!(s["fields"][at as usize]["text"], "to forget");
        assert!(!e.changed());
        e.typed(Some(at), "to put out of one's mind".into());
        assert!(e.leave().is_some());
        e.check().unwrap();
        e.save().unwrap();
        let s = state(&desk.edit(added.note).unwrap());
        assert_eq!(s["fields"][at as usize]["text"], "to put out of one's mind");
        desk.take_back(added.note).unwrap();
        assert!(desk.edit(added.note).is_err());
    }

    #[test]
    fn gaps_and_pictures_in_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let desk = ReviewDesk::open(dir.path().to_string_lossy().into(), vec![]).unwrap();
        let e = desk.new_passage(word("一口")).unwrap();
        assert_eq!(state(&e)["fields"][0]["text"], "一口");
        assert!(e.choose_kind_name("gaps".into()));
        let at = e.gap_field(None).unwrap();
        e.typed(Some(at), "😀一口下去".into());
        assert!(e.gap(at, 2, 2, false).is_err());
        let gap = e.gap(at, 2, 4, false).unwrap();
        assert_eq!((gap.text.as_str(), gap.cursor), ("😀{{c1::一口}}下去", 12));
        assert_eq!(e.add().unwrap().said, "Added “😀一口下去”");
        assert_eq!(state(&e)["own"], "gaps");

        let file = dir.path().join("map.png");
        let mut png = vec![];
        let mut out = png::Encoder::new(&mut png, 40, 20);
        out.set_color(png::ColorType::Grayscale);
        let mut out = out.write_header().unwrap();
        out.write_image_data(&[120; 800]).unwrap();
        out.finish().unwrap();
        std::fs::write(&file, png).unwrap();
        assert!(e.choose_kind_name("picture".into()));
        let file = |name: &str| ReviewFile {
            path: file.to_string_lossy().into(),
            name: Some(name.into()),
        };
        assert_eq!(e.take(vec![file("map.png")], None, None, None), None);
        assert_eq!(state(&e)["drawing"], true);
        e.press(0.1, 0.1, 0.05);
        assert!(e.back());
        assert!(!e.back());
        for x in [0.1, 0.6] {
            e.press(x, 0.1, 0.05);
            e.drag(x + 0.3, 0.5);
            e.release();
        }
        let view: Value = serde_json::from_str(&e.drawing().unwrap().unwrap()).unwrap();
        assert_eq!((&view["cards"], &view["all"]), (&json!(2), &json!(true)));
        assert_eq!(e.add().unwrap().said, "2 cards added");
        assert!(e.drawing().unwrap().is_none());
    }
}

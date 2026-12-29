//! Writing a new card and changing one: what the window holds and does.
//! How it looks: `views/review/edit.rs` and `views/review/covers.rs`.

use crate::app::{ActiveModal, YeduApp};
use crate::dict_popup::anki_card_data_from_group;
use crate::review_sound::{Clip, Player};
use crate::text_input::TextInput;
use crate::views::review::art::Art;
use gpui::{
    Bounds, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    KeyDownEvent, Pixels, ScrollHandle, WeakEntity, Window, prelude::*, px,
};
use hanstat_review::desk::Desk;
use hanstat_review::edit::Draft;
use hanstat_review::edit::covers::{Drawing, Tool};
pub use hanstat_review::edit::window::To;
use hanstat_review::edit::window::{self, Editing, TAGS};
use hanstat_review::make::DeckName;
use hanstat_review::media::{PICTURES, SOUNDS};
use hanstat_review::own::Own;
use hanstat_review::store::Role;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

pub enum EditorEvent {
    Close,
    /// The card was changed; not saved yet.
    Save(Box<Draft>),
    /// A new one is in its deck.
    Added,
    Said(String),
}

enum Given {
    File(PathBuf),
    Bytes(Vec<u8>),
}

pub struct CardEditor {
    app: WeakEntity<YeduApp>,
    desk: Arc<Desk>,
    edit: Editing,
    /// One for each field of the draft.
    pub inputs: Vec<Entity<TextInput>>,
    pub tags: Entity<TextInput>,
    pub decks: Vec<DeckName>,
    pub plus_decks: std::collections::BTreeMap<String, i64>,
    pub deck_open: bool,
    pub new_deck: Option<Entity<TextInput>>,
    /// Fields that are seldom needed.
    pub more: bool,
    /// Beside the buttons; `true`: something is wrong.
    pub said: Option<(String, bool)>,
    pub busy: usize,
    /// The field that had the cursor last.
    last: Option<usize>,
    pub art: Entity<Art>,
    player: Player,
    /// Where the picture is, for the mouse.
    pub stage: Rc<Cell<Bounds<Pixels>>>,
    pub focus: FocusHandle,
    wants_focus: Option<usize>,
    pub scroll: ScrollHandle,
}

impl std::ops::Deref for CardEditor {
    type Target = Editing;
    fn deref(&self) -> &Editing {
        &self.edit
    }
}

impl std::ops::DerefMut for CardEditor {
    fn deref_mut(&mut self) -> &mut Editing {
        &mut self.edit
    }
}

impl EventEmitter<EditorEvent> for CardEditor {}

impl CardEditor {
    pub fn new(
        app: WeakEntity<YeduApp>,
        desk: Arc<Desk>,
        draft: Draft,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.weak_entity();
        let tags = cx.new(|cx| {
            let mut input = TextInput::new("Optional", None, cx)
                .on_submit(|_, _, _| ())
                .on_change(move |text, _, cx| {
                    let _ = editor.update(cx, |e, cx| e.typed(TAGS, text, cx));
                });
            input.lines = Some(3);
            input
        });
        let art = cx.new(|_| Art::default());
        cx.observe(&art, |_, _, cx| cx.notify()).detach();
        let mut out = Self {
            app,
            desk,
            edit: Editing::new(draft),
            inputs: vec![],
            tags,
            decks: vec![],
            plus_decks: std::collections::BTreeMap::new(),
            deck_open: false,
            new_deck: None,
            more: false,
            said: None,
            busy: 0,
            last: None,
            art,
            player: Player::default(),
            stage: Rc::default(),
            focus: cx.focus_handle(),
            wants_focus: None,
            scroll: ScrollHandle::new(),
        };
        out.begin(cx);
        out.read_decks(cx);
        out
    }

    /// Fields for the draft, and the cursor in the first one.
    fn begin(&mut self, cx: &mut Context<Self>) {
        let fields = self.draft.fields.len();
        self.inputs = (0..fields).map(|i| self.input(i, cx)).collect();
        self.show(cx);
        self.last = None;
        self.wants_focus = Some(0);
    }

    fn input(&self, i: usize, cx: &mut Context<Self>) -> Entity<TextInput> {
        let hint = self.hint(i);
        let fills = self.can_fill() && self.draft.fields[i].role == Role::Word;
        let (a, b, c) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        cx.new(|cx| {
            let mut input = TextInput::new(hint, None, cx)
                .on_change(move |text, _, cx| {
                    let _ = a.update(cx, |e, cx| e.typed(i, text, cx));
                })
                .on_paste(move |item, _, cx| {
                    let pasted = b.update(cx, |e, cx| e.paste(item, Some(i), cx));
                    pasted.unwrap_or(false)
                });
            if fills {
                input = input.on_submit(move |_, _, cx| {
                    let _ = c.update(cx, |e, cx| e.fill(cx));
                });
            }
            input.lines = Some(8);
            input
        })
    }

    /// Writes the draft into the boxes that differ.
    fn show(&mut self, cx: &mut Context<Self>) {
        for (input, field) in self.inputs.iter().zip(&self.draft.fields) {
            if input.read(cx).value != field.text {
                input.update(cx, |input, _| input.set_value(field.text.clone()));
            }
        }
        if self.tags.read(cx).value != self.draft.tags {
            let tags = self.draft.tags.clone();
            self.tags.update(cx, |input, _| input.set_value(tags));
        }
        cx.notify();
    }

    fn read_decks(&mut self, cx: &mut Context<Self>) {
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            let read = async move {
                desk.read(|db| {
                    let decks = hanstat_review::make::deck_names(db)?;
                    let plus_decks = hanstat_review::rules::Rules::read(db)?.plus_decks;
                    Ok((decks, plus_decks))
                })
            };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |e, cx| {
                if let Ok((decks, plus_decks)) = read {
                    e.decks = decks;
                    e.plus_decks = plus_decks;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn typed(&mut self, i: usize, text: &str, cx: &mut Context<Self>) {
        self.edit.typed(i, text);
        self.said = None;
        cx.notify();
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.edit.step(back) {
            self.show(cx);
        }
    }

    pub fn draw(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Drawing)) {
        if self.edit.draw(f) {
            self.said = None;
            cx.notify();
        }
    }

    /// Another kind of card.
    pub fn change_kind(&mut self, own: Own, cx: &mut Context<Self>) {
        if self.edit.change_kind(own) {
            self.said = None;
            self.begin(cx);
        }
    }

    pub fn choose_deck(&mut self, deck: Option<i64>, cx: &mut Context<Self>) {
        self.deck_open = false;
        self.new_deck = None;
        self.edit.choose_deck(deck, &self.decks);
        cx.notify();
    }

    pub fn deck_label(&self) -> String {
        self.edit
            .deck_label_with_plus(&self.decks, &self.plus_decks)
    }

    pub fn name_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new("Name of the new deck", None, cx).on_submit(move |name, _, cx| {
                let _ = editor.update(cx, |e, cx| e.add_deck(name, cx));
            })
        });
        input.read(cx).focus(window);
        self.new_deck = Some(input);
        cx.notify();
    }

    fn add_deck(&mut self, name: &str, cx: &mut Context<Self>) {
        let (desk, name) = (self.desk.clone(), name.trim().to_owned());
        if name.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let work = async move {
                desk.write(move |s| s.act("Add deck", |act| act.add_deck(&name, None, None)))
            };
            let made = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |e, cx| match made {
                Ok(deck) => {
                    e.choose_deck(Some(deck.id), cx);
                    e.wants_focus = Some(e.last.unwrap_or(0));
                    e.read_decks(cx);
                    cx.emit(EditorEvent::Added);
                }
                Err(err) => e.fail(err.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn fail(&mut self, said: String, cx: &mut Context<Self>) {
        self.said = Some((said, true));
        cx.notify();
    }

    // ---------------------------------------------- pictures and sounds

    /// `true` when it was something else than text.
    fn paste(
        &mut self,
        item: &ClipboardItem,
        focus: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let given: Vec<Given> = match copied_files(item) {
            Some(files) => files.into_iter().map(Given::File).collect(),
            None => {
                let pictures = item.entries().iter().filter_map(|e| match e {
                    ClipboardEntry::Image(i) => Some(Given::Bytes(i.bytes.clone())),
                    ClipboardEntry::String(_) => None,
                });
                pictures.collect()
            }
        };
        if given.is_empty() {
            return false;
        }
        self.take(
            given,
            To {
                focus,
                ..To::default()
            },
            cx,
        );
        true
    }

    pub fn drop_files(&mut self, files: &[PathBuf], to: To, cx: &mut Context<Self>) {
        let given = files.iter().cloned().map(Given::File).collect();
        self.take(given, to, cx);
    }

    /// With the file dialog of the system.
    pub fn choose_files(&mut self, sound: bool, to: To, cx: &mut Context<Self>) {
        let (name, endings) = if sound {
            ("Sounds", &SOUNDS[..])
        } else {
            ("Pictures", &PICTURES[..])
        };
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().add_filter(name, endings);
            let files: Vec<PathBuf> = if to.instead.is_some() {
                let file = dialog.pick_file().await;
                file.iter().map(|f| f.path().to_path_buf()).collect()
            } else {
                let files = dialog.pick_files().await.unwrap_or_default();
                files.iter().map(|f| f.path().to_path_buf()).collect()
            };
            if !files.is_empty() {
                let _ = this.update(cx, |e, cx| e.drop_files(&files, to, cx));
            }
        })
        .detach();
    }

    fn take(&mut self, given: Vec<Given>, to: To, cx: &mut Context<Self>) {
        let desk = self.desk.clone();
        self.busy += 1;
        self.said = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let work = async move {
                let each = given.into_iter().map(|g| match g {
                    Given::Bytes(bytes) => desk.take(None, bytes),
                    Given::File(path) => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        desk.take_file(Some(&name), &path)
                    }
                });
                each.collect::<Vec<_>>()
            };
            let taken = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |e, cx| {
                e.busy -= 1;
                let (mut good, mut bad) = (vec![], None);
                for t in taken {
                    match t {
                        Ok(t) => good.push(t),
                        Err(err) => bad = Some(err.to_string()),
                    }
                }
                let focus = to.focus.or(e.last);
                let dir = e.desk.places.media.clone();
                e.edit.give(&good, &To { focus, ..to }, &dir);
                if let Some(bad) = bad {
                    e.said = Some((bad, true));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove(&mut self, at: usize, name: &str, cx: &mut Context<Self>) {
        self.edit.remove(at, name);
        self.said = None;
        cx.notify();
    }

    pub fn play(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let (tx, failed) = async_channel::bounded(4);
        self.player.play(vec![Clip::File(file)], move |e| {
            let _ = tx.try_send(e);
        });
        cx.spawn(async move |this, cx| {
            while let Ok(e) = failed.recv().await {
                let _ = this.update(cx, |this, cx| this.fail(e, cx));
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ text

    /// What the dictionaries say about the word, into the empty fields.
    pub fn fill(&mut self, cx: &mut Context<Self>) {
        let word = self.draft.title();
        if word.is_empty() {
            self.fail("Write a word first".into(), cx);
            return;
        }
        let own = self.edit.word_lang();
        let from = self.app.update(cx, |app, _| {
            let lang = own.unwrap_or(app.library_lang);
            (app.dict_engine.words(), lang)
        });
        let Ok((words, lang)) = from else { return };
        cx.spawn(async move |this, cx| {
            let of = word.clone();
            let work = async move {
                let found = words.lookup(&of, Some(lang));
                let group = found.into_iter().find(|g| !g.entries.is_empty())?;
                Some(anki_card_data_from_group(
                    &group,
                    lang,
                    String::new(),
                    String::new(),
                    vec![],
                    Default::default(),
                    String::new(),
                ))
            };
            let data = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |e, cx| {
                match data {
                    Some(data) if e.draft.title() == word => {
                        e.keep();
                        e.draft.fill(&data);
                        e.show(cx);
                    }
                    Some(_) => {}
                    None => e.fail(format!("“{word}” is not in your dictionaries"), cx),
                };
            });
        })
        .detach();
    }

    /// Makes what is selected a gap.
    pub fn gap(&mut self, same: bool, cx: &mut Context<Self>) {
        let Some(at) = self.edit.gap_field(self.last) else {
            return;
        };
        let selected = self.inputs[at].read(cx).selection();
        match self.edit.gap(at, selected.start, selected.end, same) {
            Err(e) => self.fail(e.into(), cx),
            Ok(cursor) => {
                self.said = None;
                self.show(cx);
                self.inputs[at].update(cx, |i, _| i.select(cursor..cursor));
                self.wants_focus = Some(at);
                cx.notify();
            }
        }
    }

    // ------------------------------------------------ saving and leaving

    /// Closes the window, but asks once if something would be lost.
    pub fn leave(&mut self, sure: bool, cx: &mut Context<Self>) {
        match self.edit.leave() {
            Err(what) if !sure => self.fail(what.into(), cx),
            _ => {
                self.player.stop();
                cx.emit(EditorEvent::Close);
            }
        }
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy > 0 {
            return;
        }
        let draft = self.written();
        if let Some(missing) = draft.missing() {
            self.fail(missing.into(), cx);
            return;
        }
        if !self.is_new() && !self.changed() {
            self.leave(true, cx);
            return;
        }
        self.busy += 1;
        self.said = None;
        cx.notify();
        let (desk, new) = (self.desk.clone(), self.is_new());
        cx.spawn(async move |this, cx| {
            let of = draft.clone();
            let work = async move {
                if new {
                    desk.add(of).map(|w| (w.added.len(), Some(w.note)))
                } else {
                    desk.check(of).map(|()| (0, None))
                }
            };
            let done = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |e, cx| {
                e.busy -= 1;
                match done {
                    Err(err) => e.fail(err.to_string(), cx),
                    Ok(_) if !new => {
                        // It closes now: nothing is saved a second time.
                        e.busy += 1;
                        e.player.stop();
                        cx.emit(EditorEvent::Save(Box::new(draft)));
                    }
                    Ok((cards, note_id)) => {
                        if let Some(nid) = note_id
                            && let Some(lang) = draft.lang
                        {
                            let word = draft
                                .fields
                                .first()
                                .map(|f| f.text.trim())
                                .unwrap_or_default();
                            let book_id = draft
                                .source
                                .as_ref()
                                .map(|s| s.book.as_str())
                                .unwrap_or_default();
                            crate::review_link::record_yedu_card_history(
                                lang, word, book_id, nid, "",
                            );
                        }
                        let said = window::added(&draft, cards);
                        cx.emit(EditorEvent::Said(said));
                        cx.emit(EditorEvent::Added);
                        e.next_card(&draft, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The window stays open for one more of the same kind.
    fn next_card(&mut self, last: &Draft, cx: &mut Context<Self>) {
        self.edit.next_card(last, &self.decks);
        self.begin(cx);
        self.scroll.set_offset(gpui::Point::default());
        if last.deck.is_none() {
            self.read_decks(cx);
        }
    }

    // ------------------------------------------------------------ keys

    /// The box with the cursor.
    pub fn focused(&self, window: &Window, cx: &gpui::App) -> Option<usize> {
        let mut inputs = self.inputs.iter();
        inputs.position(|i| i.read(cx).is_focused(window))
    }

    /// Before drawing.
    pub fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.wants_focus.take() {
            // A box that isn't drawn gets no keys.
            let page = self.draft.own == Some(Own::Picture) || self.drawing.is_some();
            match self.inputs.get(at).filter(|_| !page) {
                Some(input) => input.read(cx).focus(window),
                None => self.focus.focus(window),
            }
        }
        if let Some(at) = self.focused(window, cx) {
            self.last = Some(at);
        }
        self.art.update(cx, |a, cx| a.trim(window, cx));
    }

    pub fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let composing = |i: &Entity<TextInput>| i.read(cx).is_composing();
        if self.inputs.iter().chain([&self.tags]).any(composing) {
            return;
        }
        let mods = &ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        let cmd = mods.control || mods.platform;
        let drawing = self.drawing.is_some() && self.focus.is_focused(window);
        match key {
            "enter" if cmd => self.submit(cx),
            "z" if cmd => {
                let back = !mods.shift;
                if drawing {
                    self.draw(cx, |d| if back { d.undo() } else { d.redo() });
                } else {
                    self.step(back, cx);
                }
            }
            "y" if cmd => {
                if drawing {
                    self.draw(cx, Drawing::redo);
                } else {
                    self.step(false, cx);
                }
            }
            "c" if cmd && mods.shift && self.has_gaps() => self.gap(mods.alt, cx),
            "v" if cmd => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(&item, None, cx);
                }
            }
            "escape" => {
                if self.deck_open {
                    (self.deck_open, self.new_deck) = (false, None);
                    cx.notify();
                } else if self.drawing.as_mut().is_some_and(Drawing::leave) {
                    cx.notify();
                } else {
                    self.leave(false, cx);
                }
            }
            "tab" => self.next_box(mods.shift, window, cx),
            _ if !drawing || cmd => return,
            "v" => self.draw(cx, |d| d.choose(Tool::Select)),
            "r" => self.draw(cx, |d| d.choose(Tool::Rect)),
            "e" => self.draw(cx, |d| d.choose(Tool::Ellipse)),
            "p" => self.draw(cx, |d| d.choose(Tool::Polygon)),
            "enter" => self.draw(cx, Drawing::close),
            "delete" | "backspace" => self.draw(cx, Drawing::delete),
            "left" | "right" | "up" | "down" => {
                let by = if mods.shift { 0.02 } else { 0.004 };
                let (x, y) = match key {
                    "left" => (-by, 0.0),
                    "right" => (by, 0.0),
                    "up" => (0.0, -by),
                    _ => (0.0, by),
                };
                self.draw(cx, |d| d.nudge(x, y));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn next_box(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        use hanstat_review::edit::Place;
        let shown = |i: &usize| match self.draft.fields[*i].place {
            Place::Main => !self.hides(*i),
            Place::Side => false,
            Place::More => self.more,
        };
        let mut all: Vec<usize> = (0..self.inputs.len()).filter(shown).collect();
        all.push(TAGS);
        let at = self.focused(window, cx).unwrap_or(TAGS);
        let at = all.iter().position(|i| *i == at).unwrap_or(0);
        let next = if back { at + all.len() - 1 } else { at + 1 };
        let next = all[next % all.len()];
        let input = self.inputs.get(next).unwrap_or(&self.tags);
        input.update(cx, |i, _| i.select_everything());
        input.read(cx).focus(window);
        cx.notify();
    }
}

/// Files that were copied. A file manager on Linux may give their paths as
/// text.
pub fn copied_files(item: &ClipboardItem) -> Option<Vec<PathBuf>> {
    if let Some(files) = item.files() {
        return Some(files);
    }
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = item.text()?;
    let paths = text.lines().filter(|l| !l.trim().is_empty()).map(|l| {
        let path = match l.trim().strip_prefix("file://") {
            Some(uri) => PathBuf::from(unescaped(uri)?),
            None => PathBuf::from(l.trim()),
        };
        (path.is_absolute() && path.is_file()).then_some(path)
    });
    let paths: Option<Vec<PathBuf>> = paths.collect();
    paths.filter(|p| !p.is_empty())
}

/// `%20` and the like.
fn unescaped(uri: &str) -> Option<String> {
    let (mut out, mut rest) = (vec![], uri.as_bytes());
    while let [first, after @ ..] = rest {
        if *first == b'%' && after.len() >= 2 {
            let hex = std::str::from_utf8(&after[..2]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
        } else {
            out.push(*first);
            rest = after;
        }
    }
    String::from_utf8(out).ok()
}

impl YeduApp {
    pub fn new_card(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        self.review.menu = None;
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let read = async move {
                of.read(|db| {
                    let rules = hanstat_review::rules::Rules::read(db)?;
                    let deck = hanstat_review::make::last_deck(db)?
                        .or_else(|| rules.plus_decks.values().next().copied());
                    let lang = deck.map(|d| hanstat_review::make::deck_lang(db, d));
                    Ok((deck, lang.transpose()?.flatten()))
                })
            };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                let (deck, lang) = read.unwrap_or_default();
                app.open_editor(desk, Draft::new(Own::Word, deck, lang), cx);
            });
        })
        .detach();
    }

    pub fn new_passage_card(
        &mut self,
        passage: String,
        lang: Option<hanstat_reading_core::lang::Lang>,
        source: Option<hanstat_review::store::Source>,
        cx: &mut Context<Self>,
    ) {
        if !self.store.settings.review {
            return;
        }
        self.open_review(cx);
        let Some(desk) = self.review.desk.clone() else {
            self.push_toast("Review is still opening — try again in a moment", cx);
            return;
        };
        let book_title = source
            .as_ref()
            .and_then(|s| self.store.books.iter().find(|b| b.id == s.book))
            .map(|b| b.title.clone())
            .unwrap_or_default();
        let data = hanstat_reading_core::anki_template::AnkiCardData {
            headword: passage.clone(),
            book_word: passage.clone(),
            lang: lang.unwrap_or(hanstat_reading_core::lang::Lang::Zh),
            book_title: book_title.clone(),
            cloze: hanstat_reading_core::anki_template::AnkiSentenceCloze {
                body: passage.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let tags = source
            .as_ref()
            .map(|s| hanstat_review::make::book_tags(&book_title, Some(s.chapter)))
            .unwrap_or_default();
        let draft = hanstat_review::make::passage(&data, source, &tags);
        self.open_editor(desk, draft, cx);
    }

    /// Of the card on the screen.
    pub fn edit_shown_card(&mut self, cx: &mut Context<Self>) {
        let shown = self.review.study.as_ref().and_then(|s| s.shown());
        if let Some(note) = shown.map(|s| s.card.note) {
            self.edit_card(note, cx);
        }
    }

    pub fn edit_card(&mut self, note: i64, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let read = async move { of.draft(note) };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| match read {
                Ok(draft) => app.open_editor(desk, draft, cx),
                Err(e) => app.push_toast(e.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn open_editor(&mut self, desk: Arc<Desk>, draft: Draft, cx: &mut Context<Self>) {
        // Vocabulary comes back afterwards: a saved word or a passage was the start.
        if !matches!(self.active_modal, None | Some(ActiveModal::Vocabulary)) {
            return;
        }
        self.close_all_popups();
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            s.hush();
        }
        let app = cx.weak_entity();
        let editor = cx.new(|cx| CardEditor::new(app, desk, draft, cx));
        cx.subscribe(&editor, |app, _, event, cx| app.editor_event(event, cx))
            .detach();
        self.review.editor = Some(editor);
        self.push_modal(ActiveModal::CardEditor);
        cx.notify();
    }

    fn editor_event(&mut self, event: &EditorEvent, cx: &mut Context<Self>) {
        match event {
            EditorEvent::Said(what) => self.push_toast(what.clone(), cx),
            EditorEvent::Added => {
                self.card_words_changed(cx);
                self.refresh_review(cx);
                self.refresh_review_knowledge(cx);
            }
            EditorEvent::Close => self.close_editor(cx),
            EditorEvent::Save(draft) => {
                self.close_editor(cx);
                self.save_draft(draft, cx);
            }
        }
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.review.editor = None;
        self.review.wants_keys = true;
        self.close_active_modal(None, cx);
    }

    fn save_draft(&mut self, draft: &Draft, cx: &mut Context<Self>) {
        let studied = self.review.study.as_ref().and_then(|s| s.shown());
        if studied.is_some_and(|s| Some(s.card.note) == draft.note) {
            self.edit_studied(draft.clone(), cx);
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let draft = draft.clone();
        cx.spawn(async move |this, cx| {
            let work = async move { desk.save(draft) };
            let done = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |app, cx| {
                match done {
                    Ok(_) => app.push_toast("Card saved", cx),
                    Err(e) => app.push_toast(format!("Not saved: {e}"), cx),
                }
                if let Some(s) = &app.review.study {
                    s.draw_again();
                }
                app.card_words_changed(cx);
                app.refresh_review(cx);
                app.refresh_review_knowledge(cx);
                app.sync_review_progress(cx);
                if app.review.page == crate::review_tab::Page::Cards {
                    app.refresh_cards(cx);
                }
            });
        })
        .detach();
    }

    /// Below the editor's own buttons, which the user may not see.
    pub fn editor_fills_window(&self, cx: &gpui::App) -> bool {
        let editor = self.review.editor.as_ref();
        editor.is_some_and(|e| e.read(cx).drawing.is_some())
    }
}

/// Room for the buttons of the window at the right.
pub fn window_buttons_width(window: &Window, scale: f32) -> Pixels {
    let there = cfg!(windows) || cfg!(target_os = "linux");
    px(if there && !window.is_fullscreen() {
        150.0 * scale
    } else {
        12.0
    })
}

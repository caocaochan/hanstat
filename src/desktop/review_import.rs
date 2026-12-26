//! Bringing cards here: what the window holds and does, and what the app
//! does while an import goes on without it.
//! How it looks: `views/review/import.rs`.

use crate::app::{ActiveModal, Route, YeduApp};
use crate::review_sound::{Clip, Player};
use crate::views::review::art::Art;
use crate::views::review::card::{CardEvent, CardView, Look};
use crate::views::review::parts::Lists;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, SharedString, WeakEntity, Window,
    prelude::*,
};
use hanstat_review::anki::package::Origin;
use hanstat_review::bring::{
    self, ANKI_COPY, Choice, Fields, Finished, Now, Opened, Progress, Run, Totals,
};
use hanstat_review::card::Drawn;
use hanstat_review::desk::Desk;
use hanstat_review::make::DeckName;
use hanstat_review::own::Own;
use hanstat_review::store::{Role, now_ms};
use hanstat_review::study::What;
use hanstat_review::table::{Shape, Table, To};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Where the window begins.
pub enum Start {
    /// The user says where the cards are, or looks at what is going on.
    Ask,
    File(PathBuf),
    /// The fields of a note type that is here, and the note that is shown.
    Kind(i64, i64),
}

pub enum ImportEvent {
    Close,
    Study,
    /// Something goes on in the background now.
    Began,
    /// A note type is shown in another way.
    Shown,
    Said(String),
}

#[derive(Clone)]
pub enum Page {
    Source,
    /// A file is being opened: what is said meanwhile.
    Reading(String),
    Choose,
    Fields,
    Table,
    Running(Progress),
    Report(Arc<Finished>),
    /// What is behind a row of the report.
    Look(Arc<Finished>, usize),
}

/// A profile of Anki on this computer.
#[derive(Clone)]
pub struct Profile {
    pub name: String,
    pub about: String,
    collection: PathBuf,
}

/// The fields that are being looked at.
pub struct Check {
    pub fields: Fields,
    pub roles: Vec<Role>,
    /// It is here already, and not in the file.
    here: bool,
}

/// A card as it will look.
pub struct Preview {
    pub card: Entity<CardView>,
    pub answered: bool,
    pub at: u32,
    pub of: u32,
    pub problem: Option<String>,
    drawn: Arc<Drawn>,
    turn: u64,
    player: Player,
}

pub struct ImportWindow {
    app: WeakEntity<YeduApp>,
    desk: Arc<Desk>,
    pub page: Page,
    pub profiles: Vec<Profile>,
    pub opened: Option<Arc<Opened>>,
    pub choice: Choice,
    pub check: Option<Check>,
    pub table: Option<Arc<Table>>,
    pub shape: Shape,
    /// Rows that make a card, and those that don't.
    pub counts: (u32, u32),
    pub decks: Vec<DeckName>,
    pub preview: Preview,
    pub list: Option<SharedString>,
    /// Something went wrong.
    pub said: Option<String>,
    /// The report is being changed.
    pub busy: bool,
    /// Counts up with every file that is opened.
    turn: u64,
    pub focus: FocusHandle,
    wants_focus: bool,
    _card: gpui::Subscription,
}

impl EventEmitter<ImportEvent> for ImportWindow {}

impl Lists for ImportWindow {
    fn open(&mut self) -> &mut Option<SharedString> {
        &mut self.list
    }
}

fn ending(path: &Path) -> String {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ending.to_lowercase()
}

pub fn is_anki_file(path: &Path) -> bool {
    matches!(ending(path).as_str(), "apkg" | "colpkg")
}

pub fn is_table(path: &Path) -> bool {
    matches!(ending(path).as_str(), "csv" | "tsv" | "txt")
}

fn find_profiles() -> Vec<Profile> {
    let changed = |path: &Path| {
        let wal = path.with_extension("anki2-wal");
        let at = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
        let at = at(path).max(at(&wal))?;
        let ms = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        let day = |ms| hanstat::reading_stats::local(ms).date();
        let (then, today) = (day(ms), day(now_ms()));
        Some(match then.until(today).map(|s| s.get_days()) {
            Ok(0) => "last changed today".to_owned(),
            Ok(1) => "last changed yesterday".to_owned(),
            _ => format!("last changed {}", then.strftime("%-d %B %Y")),
        })
    };
    let of = |p: hanstat::anki::Profile| {
        let mut about = vec![format!("Profile “{}”", p.name)];
        about.extend(hanstat::anki::cards_in_copy(&p.collection).map(|n| bring::count(n, "card")));
        about.extend(changed(&p.collection));
        Profile {
            about: about.join(" · "),
            name: p.name,
            collection: p.collection,
        }
    };
    hanstat::anki::find_profiles().into_iter().map(of).collect()
}

impl ImportWindow {
    pub fn new(
        app: WeakEntity<YeduApp>,
        desk: Arc<Desk>,
        look: Look,
        start: Start,
        cx: &mut Context<Self>,
    ) -> Self {
        let art = cx.new(|_| Art::default());
        let card = cx.new(|cx| CardView::new(look, art, cx));
        let _card = cx.subscribe(&card, |w, _, event, cx| match event {
            CardEvent::Play(n) => w.play(*n, cx),
            CardEvent::Link(to) if to.starts_with("http") => cx.open_url(to),
            _ => (),
        });
        let mut out = Self {
            app,
            desk,
            page: Page::Source,
            profiles: vec![],
            opened: None,
            choice: Choice {
                decks: HashSet::new(),
                schedule: true,
                media: true,
                roles: HashMap::new(),
            },
            check: None,
            table: None,
            shape: Shape {
                own: Own::Word,
                deck: None,
                deck_name: String::new(),
                head: false,
                columns: vec![],
            },
            counts: (0, 0),
            decks: vec![],
            preview: Preview {
                card,
                answered: true,
                at: 0,
                of: 0,
                problem: None,
                drawn: Arc::default(),
                turn: 0,
                player: Player::default(),
            },
            list: None,
            said: None,
            busy: false,
            turn: 0,
            focus: cx.focus_handle(),
            wants_focus: true,
            _card,
        };
        match (start, out.desk.run()) {
            (Start::Kind(kind, note), _) => out.look_at(kind, note, cx),
            (_, Some(run)) => out.news(&run, cx),
            (Start::File(path), None) => out.open_path(path, cx),
            (Start::Ask, None) => (),
        }
        out.find(cx);
        out
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { find_profiles() });
            let found = found.await;
            let _ = this.update(cx, |w, cx| {
                w.profiles = found;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn prepare(&mut self, window: &mut Window, _: &mut Context<Self>) {
        if std::mem::take(&mut self.wants_focus) {
            self.focus.focus(window);
        }
    }

    pub fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" if self.list.take().is_some() => cx.notify(),
            "escape" => self.back(true, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// To the step before this one. `escape`: from the first it closes.
    pub fn back(&mut self, escape: bool, cx: &mut Context<Self>) {
        self.preview.player.stop();
        self.said = None;
        let here = self.check.take().is_some_and(|c| c.here);
        match &self.page {
            Page::Fields if !here => self.page = Page::Choose,
            Page::Look(f, _) => self.page = Page::Report(f.clone()),
            Page::Choose | Page::Table | Page::Reading(_) if !escape => {
                // What was opened is given back.
                self.turn += 1;
                (self.opened, self.table) = (None, None);
                self.page = Page::Source;
            }
            _ => {
                self.close(cx);
                return;
            }
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.preview.player.stop();
        cx.emit(ImportEvent::Close);
    }

    // ---------------------------------------------------------- source

    pub fn choose_file(&mut self, table: bool, cx: &mut Context<Self>) {
        let (name, endings): (_, &[&str]) = if table {
            ("Tables", &["csv", "tsv", "txt"])
        } else {
            ("Anki decks and collections", &["apkg", "colpkg"])
        };
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().add_filter(name, endings);
            if let Some(file) = dialog.pick_file().await {
                let path = file.path().to_path_buf();
                let _ = this.update(cx, |w, cx| w.open_path(path, cx));
            }
        })
        .detach();
    }

    pub fn dropped(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if matches!(self.page, Page::Source | Page::Choose | Page::Table)
            && let Some(path) = paths.first()
        {
            self.open_path(path.clone(), cx);
        }
    }

    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let name = name.to_owned();
        if is_anki_file(&path) {
            self.open_anki(name, move |_| Ok(Origin::File(path)), cx);
        } else if is_table(&path) {
            self.open_table(path, name, cx);
        } else {
            self.said = Some(format!("“{name}” is neither a file from Anki nor a table."));
            cx.notify();
        }
    }

    pub fn open_profile(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(p) = self.profiles.get(at).cloned() else {
            return;
        };
        let from = format!("Anki on this computer · profile “{}”", p.name);
        let origin = move |desk: &Desk| {
            let own = format!("{ANKI_COPY}{:x}", hanstat_review::store::new_id());
            let copy = hanstat::anki::copy_into(&p.collection, &desk.places.work.join(own))?;
            let media = p.collection.with_file_name("collection.media");
            Ok(Origin::Collection { copy, media })
        };
        self.open_anki(from, origin, cx);
    }

    fn open_anki(
        &mut self,
        from: String,
        origin: impl FnOnce(&Desk) -> Result<Origin, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.turn += 1;
        let turn = self.turn;
        self.said = None;
        self.page = Page::Reading("Counting what is in it…".into());
        cx.notify();
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            let open = async move {
                let origin = origin(&desk)?;
                Opened::open(&desk, origin, from).map_err(|e| e.to_string())
            };
            let opened = cx.background_executor().spawn(open).await;
            let _ = this.update(cx, |w, cx| {
                if w.turn != turn {
                    return;
                }
                match opened {
                    Ok(o) if o.found.cards == 0 => w.failed("There are no cards in it.".into()),
                    Ok(o) => {
                        w.choice.decks = o.found.decks.iter().map(|d| d.id).collect();
                        w.choice.roles.clear();
                        w.opened = Some(Arc::new(o));
                        w.page = Page::Choose;
                    }
                    Err(e) => w.failed(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn failed(&mut self, why: String) {
        self.page = Page::Source;
        self.said = Some(why);
    }

    // ---------------------------------------------------------- choose

    pub fn toggle_deck(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(o) = &self.opened {
            o.toggle(&mut self.choice.decks, id);
            cx.notify();
        }
    }

    pub fn totals(&self) -> Totals {
        let opened = self.opened.as_ref();
        opened.map_or_else(Totals::default, |o| o.totals(&self.choice.decks))
    }

    /// The roles a note type of the file has now.
    pub fn roles_of(&self, fields: &Fields) -> Vec<Role> {
        let chosen = self.choice.roles.get(&fields.kind);
        chosen.unwrap_or(&fields.roles).clone()
    }

    pub fn check_fields(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(fields) = self.opened.as_ref().and_then(|o| o.kinds.get(at)).cloned() else {
            return;
        };
        self.check = Some(Check {
            roles: self.roles_of(&fields),
            fields,
            here: false,
        });
        self.page = Page::Fields;
        self.first_card(cx);
    }

    fn look_at(&mut self, kind: i64, note: i64, cx: &mut Context<Self>) {
        self.page = Page::Reading("Reading the fields…".into());
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            let read = async move { desk.read(move |db| bring::fields_here(db, kind, note)) };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |w, cx| match read {
                Ok(fields) => {
                    w.check = Some(Check {
                        roles: fields.roles.clone(),
                        fields,
                        here: true,
                    });
                    w.page = Page::Fields;
                    w.first_card(cx);
                }
                Err(e) => {
                    cx.emit(ImportEvent::Said(e.to_string()));
                    cx.emit(ImportEvent::Close);
                }
            });
        })
        .detach();
    }

    pub fn set_role(&mut self, field: usize, role: Role, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.check {
            c.roles[field] = role;
            self.draw(cx);
        }
    }

    pub fn guess_again(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.check {
            c.roles = c.fields.guess.clone();
            self.draw(cx);
        }
    }

    pub fn use_fields(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.check.take() else { return };
        self.preview.player.stop();
        if !c.here {
            self.choice.roles.insert(c.fields.kind, c.roles);
            self.page = Page::Choose;
            cx.notify();
            return;
        }
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            let work =
                async move { desk.write(move |s| bring::use_fields(s, c.fields.kind, c.roles)) };
            let done = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |_, cx| {
                if let Err(e) = done {
                    cx.emit(ImportEvent::Said(format!("Not saved: {e}")));
                }
                cx.emit(ImportEvent::Shown);
                cx.emit(ImportEvent::Close);
            });
        })
        .detach();
    }

    // ----------------------------------------------------------- table

    fn open_table(&mut self, path: PathBuf, name: String, cx: &mut Context<Self>) {
        self.turn += 1;
        let turn = self.turn;
        self.said = None;
        self.page = Page::Reading("Reading the table…".into());
        cx.notify();
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            let open = async move {
                let table = Table::open(&path, &name)?;
                let (shape, decks) = (table.guess(), desk.read(hanstat_review::make::deck_names)?);
                Ok::<_, hanstat_review::Error>((table, shape, decks))
            };
            let opened = cx.background_executor().spawn(open).await;
            let _ = this.update(cx, |w, cx| {
                if w.turn != turn {
                    return;
                }
                match opened {
                    Ok((table, shape, decks)) => {
                        w.table = Some(Arc::new(table));
                        (w.shape, w.decks) = (shape, decks);
                        w.page = Page::Table;
                        w.first_card(cx);
                    }
                    Err(e) => w.failed(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_own(&mut self, own: Own, cx: &mut Context<Self>) {
        let Some(table) = &self.table else { return };
        if self.shape.own != own {
            self.shape.columns = table.guess_columns(own, self.shape.head);
            self.shape.own = own;
            self.draw(cx);
        }
    }

    pub fn flip_head(&mut self, cx: &mut Context<Self>) {
        self.shape.head = !self.shape.head;
        self.first_card(cx);
    }

    /// `None`: a new deck with the name of the table.
    pub fn set_deck(&mut self, deck: Option<i64>, cx: &mut Context<Self>) {
        self.shape.deck = deck;
        cx.notify();
    }

    pub fn set_column(&mut self, column: usize, to: To, cx: &mut Context<Self>) {
        self.shape.set(column, to);
        self.draw(cx);
    }

    // --------------------------------------------------------- preview

    fn first_card(&mut self, cx: &mut Context<Self>) {
        self.preview.at = self.check.as_ref().map_or(0, |c| c.fields.first);
        self.preview.of = match (&self.check, &self.table) {
            (Some(c), _) => c.fields.notes,
            (None, Some(t)) => t.len(self.shape.head) as u32,
            (None, None) => 0,
        };
        self.draw(cx);
    }

    pub fn turn_card(&mut self, by: i32, cx: &mut Context<Self>) {
        let (at, of) = (self.preview.at as i64 + i64::from(by), self.preview.of);
        self.preview.at = at.rem_euclid(i64::from(of.max(1))) as u32;
        self.draw(cx);
    }

    pub fn show_side(&mut self, answered: bool, cx: &mut Context<Self>) {
        self.preview.answered = answered;
        self.show(cx);
    }

    /// Draws the card for the preview in the background.
    fn draw(&mut self, cx: &mut Context<Self>) {
        self.preview.turn += 1;
        cx.notify();
        let (turn, n) = (self.preview.turn, self.preview.at);
        let (desk, opened) = (self.desk.clone(), self.opened.clone());
        let check = self.check.as_ref();
        let check = check.map(|c| (c.here, c.fields.kind, c.roles.clone()));
        let table = self.table.clone().filter(|_| check.is_none());
        let shape = self.shape.clone();
        cx.spawn(async move |this, cx| {
            let work = async move {
                let mut counts = (0, 0);
                let drawn = match (check, opened, table) {
                    (Some((true, kind, roles)), ..) => {
                        let media = desk.places.media.clone();
                        desk.read(move |db| bring::preview_here(db, &media, kind, n, &roles))
                    }
                    (Some((false, kind, roles)), Some(opened), _) => {
                        opened.preview(kind, n, &roles)
                    }
                    (_, _, Some(table)) => {
                        counts = table.count(&shape);
                        Ok(table.preview(&shape, n as usize))
                    }
                    _ => Ok(Drawn::default()),
                };
                (drawn, counts)
            };
            let (drawn, counts) = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |w, cx| {
                if w.preview.turn != turn {
                    return;
                }
                w.counts = counts;
                w.preview.problem = drawn.as_ref().err().map(|e| e.to_string());
                w.preview.drawn = Arc::new(drawn.unwrap_or_default());
                w.show(cx);
            });
        })
        .detach();
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        self.preview.player.stop();
        let p = &self.preview;
        let (drawn, answered) = (p.drawn.clone(), p.answered);
        let app = self.app.upgrade();
        let look = app.map(|a| a.read(cx).card_look(drawn.lang, drawn.traditional));
        p.card.update(cx, |v, cx| {
            if let Some(look) = look {
                v.set_look(look, cx);
            }
            v.show(drawn, cx);
            if answered {
                v.answer(cx);
            }
        });
        cx.notify();
    }

    fn play(&mut self, n: usize, cx: &mut Context<Self>) {
        let sound = self.preview.drawn.sounds.get(n);
        if let Some(file) = sound.filter(|s| !s.video).and_then(|s| s.file.clone()) {
            self.preview.player.play(vec![Clip::File(file)], |_| ());
        } else {
            cx.emit(ImportEvent::Said("This sound can't be played here".into()));
        }
    }

    // ------------------------------------------------------------- run

    pub fn begin(&mut self, cx: &mut Context<Self>) {
        let begun = match (&self.page, &self.opened, &self.table) {
            (Page::Choose, Some(o), _) => self.desk.bring(o, self.choice.clone()),
            (Page::Table, _, Some(t)) => self.desk.bring_table(t, self.shape.clone()),
            _ => return,
        };
        match begun {
            Ok(run) => {
                self.said = None;
                self.news(&run, cx);
                cx.emit(ImportEvent::Began);
            }
            Err(e) => self.said = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Shows how it goes.
    pub fn news(&mut self, run: &Arc<Run>, cx: &mut Context<Self>) {
        if self.check.as_ref().is_some_and(|c| c.here) {
            return;
        }
        match run.now() {
            Now::Running(p) => self.page = Page::Running(p),
            Now::Finished(f) => self.page = Page::Report(f),
            Now::Stopped => {
                self.desk.close_run();
                if run.is_export() {
                    cx.emit(ImportEvent::Close);
                    return;
                }
                // The file is still open, and can be chosen from again.
                self.page = match (&self.opened, &self.table) {
                    (Some(_), _) => Page::Choose,
                    (_, Some(_)) => Page::Table,
                    _ => Page::Source,
                };
                self.said = Some("Stopped. Nothing was changed.".into());
            }
            Now::Failed(e) => {
                self.desk.close_run();
                self.failed(e);
            }
        }
        cx.notify();
    }

    pub fn stop(&mut self) {
        if let Some(run) = self.desk.run() {
            run.stop();
        }
    }

    pub fn is_export(&self) -> bool {
        self.desk.run().is_some_and(|r| r.is_export())
    }

    pub fn can_undo(&self) -> bool {
        !self.busy && self.desk.run().is_some_and(|r| r.can_undo())
    }

    fn change_report(
        &mut self,
        f: impl FnOnce(&Arc<Run>) -> hanstat_review::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.desk.run().filter(|_| !self.busy) else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let of = run.clone();
            let done = cx.background_executor().spawn(async move { f(&of) }).await;
            let _ = this.update(cx, |w, cx| {
                w.busy = false;
                w.said = done.err().map(|e| e.to_string());
                w.news(&run, cx);
                cx.emit(ImportEvent::Shown);
            });
        })
        .detach();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.change_report(Run::undo, cx);
    }

    /// Takes notes as they are in Anki.
    pub fn use_theirs(&mut self, guids: HashSet<String>, cx: &mut Context<Self>) {
        self.change_report(move |run| run.use_theirs(guids), cx);
    }

    /// Shows the file that was written.
    pub fn show_file(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.desk.run()
            && let Some(file) = run.exports_to()
        {
            cx.reveal_path(file);
        }
    }
}

impl YeduApp {
    /// Opens the window that brings cards here.
    pub fn bring_cards(&mut self, start: Start, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            // As soon as the cards are open.
            self.review.to_bring = Some(start);
            self.open_review(cx);
            return;
        };
        if self.review.import.is_some() || self.review.editor.is_some() {
            return;
        }
        self.review.menu = None;
        self.close_all_popups();
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            s.hush();
        }
        let (app, look) = (cx.weak_entity(), self.card_look(None, false));
        let window = cx.new(|cx| ImportWindow::new(app, desk, look, start, cx));
        cx.subscribe(&window, |app, _, event, cx| app.import_event(event, cx))
            .detach();
        self.review.import = Some(window);
        self.push_modal(ActiveModal::CardImport);
        cx.notify();
    }

    /// The fields of the card on the screen.
    pub fn check_shown_fields(&mut self, cx: &mut Context<Self>) {
        let shown = self.review.study.as_ref().and_then(|s| s.shown());
        if let Some(s) = shown {
            self.bring_cards(Start::Kind(s.kind, s.card.note), cx);
        }
    }

    fn import_event(&mut self, event: &ImportEvent, cx: &mut Context<Self>) {
        match event {
            ImportEvent::Said(what) => self.push_toast(what.clone(), cx),
            ImportEvent::Began => self.watch_run(cx),
            ImportEvent::Shown => {
                if let Some(s) = &self.review.study {
                    s.draw_again();
                }
                self.card_words_changed(cx);
                self.refresh_review(cx);
            }
            ImportEvent::Close => self.close_import(cx),
            ImportEvent::Study => {
                self.close_import(cx);
                if self.active_modal == Some(ActiveModal::SetupWizard) {
                    self.push_toast("Your cards wait in Review. First finish the setup.", cx);
                    return;
                }
                self.active_modal = None;
                self.navigate(Route::Review, cx);
                self.study(What::All, cx);
            }
        }
    }

    fn close_import(&mut self, cx: &mut Context<Self>) {
        self.review.import = None;
        self.review.wants_keys = true;
        self.close_active_modal(None, cx);
        if let Some(desk) = &self.review.desk {
            // The report was seen; what is still going on stays.
            desk.close_run();
            self.review.run = desk.run().map(|r| r.now());
        }
        cx.notify();
    }

    /// Follows an import or export until its end, with its window or without.
    pub fn watch_run(&mut self, cx: &mut Context<Self>) {
        if self.review.watching {
            return;
        }
        self.review.watching = true;
        cx.spawn(async move |this, cx| {
            while this.update(cx, |app, cx| app.run_news(cx)).unwrap_or(false) {
                let wait = Duration::from_millis(250);
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    /// Whether it still goes on.
    fn run_news(&mut self, cx: &mut Context<Self>) -> bool {
        let run = self.review.desk.as_ref().and_then(|d| d.run());
        let Some(run) = run else {
            self.review.watching = false;
            self.review.run = None;
            return false;
        };
        let now = run.now();
        if self.review.run.as_ref() == Some(&now) {
            return true;
        }
        let in_now = |n: &Now| matches!(n, Now::Running(p) if p.cards_in);
        let came_in = in_now(&now) && !self.review.run.as_ref().is_some_and(in_now);
        let ended = !matches!(now, Now::Running(_));
        if came_in || ended {
            self.card_words_changed(cx);
            self.refresh_review(cx);
            self.refresh_review_knowledge(cx);
            self.sync_review_progress(cx);
        }
        self.review.run = Some(now.clone());
        match &self.review.import {
            Some(window) => window.update(cx, |w, cx| w.news(&run, cx)),
            None if ended => {
                let (what, seen) = match &now {
                    _ if run.is_rest() => (None, true),
                    Now::Finished(f) => (Some(f.title.clone()), false),
                    Now::Failed(e) if run.is_export() => (Some(format!("Not exported: {e}")), true),
                    Now::Failed(e) => (Some(format!("Not imported: {e}")), true),
                    _ => (None, true),
                };
                if let Some(what) = what {
                    self.push_toast_for(what, 8, None, cx);
                }
                if seen {
                    if let Some(desk) = &self.review.desk {
                        desk.close_run();
                    }
                    self.review.run = None;
                }
            }
            None => (),
        }
        if ended {
            self.review.watching = false;
        }
        cx.notify();
        !ended
    }
}

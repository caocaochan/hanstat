//! The options of a deck, and sending decks to Anki.
//! How it looks: `views/review/deck.rs`.

use crate::app::{ActiveModal, YeduApp};
use crate::review_import::Start;
use crate::views::review::parts::{Count, Lists};
use gpui::{Context, EventEmitter, FocusHandle, KeyDownEvent, SharedString, Window, prelude::*};
use hanstat_review::anki::export;
use hanstat_review::desk::Desk;
use hanstat_review::options::{self, Change, DeckView};
use hanstat_review::today::Row;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub enum DeckEvent {
    Close,
    /// Something is different now.
    Changed,
    Pause(bool),
    Delete,
    /// Open per-deck flashcard typography customization for `(deck_id, lang)`.
    Typography(i64, Option<hanstat_reading_core::lang::Lang>),
    /// An export goes on in the background.
    Began,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Options,
    Export,
}

pub struct DeckWindow {
    desk: Arc<Desk>,
    pub page: Page,
    /// The window began here, and goes back here.
    first: Page,
    pub deck: Option<DeckView>,
    /// All decks.
    pub rows: Vec<Row>,
    pub chosen: HashSet<i64>,
    /// Export only these specific cards instead of whole decks.
    pub only_cards: Option<Vec<i64>>,
    pub schedule: bool,
    pub media: bool,
    pub older: bool,
    /// Everything, as a file that replaces the collection in Anki.
    pub whole: bool,
    /// Bytes of the pictures and sounds that would come along.
    pub size: Option<u64>,
    turn: u64,
    pub sure: bool,
    pub list: Option<SharedString>,
    pub said: Option<String>,
    changes: async_channel::Sender<Change>,
    /// The field for new cards a day.
    pub new_cards: Count<Self>,
    /// Number of local per-deck typography overrides currently set for this deck.
    pub typo_overrides: usize,
    pub visible_langs: Vec<hanstat_reading_core::lang::Lang>,
    pub focus: FocusHandle,
    wants_focus: bool,
}

impl EventEmitter<DeckEvent> for DeckWindow {}

impl Lists for DeckWindow {
    fn open(&mut self) -> &mut Option<SharedString> {
        &mut self.list
    }
}

impl DeckWindow {
    pub fn new(
        desk: Arc<Desk>,
        deck: i64,
        page: Page,
        rows: Vec<Row>,
        typo_overrides: usize,
        visible_langs: Vec<hanstat_reading_core::lang::Lang>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (changes, to_do) = async_channel::unbounded::<Change>();
        let mut chosen = HashSet::new();
        options::toggle(&rows, &mut chosen, deck);
        let focus = cx.focus_handle();
        let new_cards = Count::new(focus.clone(), cx, |w: &mut Self, n, cx| {
            w.change(Change::New(n), cx)
        });
        let mut out = Self {
            desk: desk.clone(),
            page,
            first: page,
            deck: None,
            rows,
            chosen,
            only_cards: None,
            schedule: true,
            media: true,
            older: false,
            whole: false,
            size: None,
            turn: 0,
            sure: false,
            list: None,
            said: None,
            changes,
            new_cards,
            typo_overrides,
            visible_langs,
            focus,
            wants_focus: true,
        };
        // One after the other. Of a slider only where it stopped.
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let read = cx.background_executor().spawn(async move { of.deck(deck) });
            let read = read.await;
            let _ = this.update(cx, |w, cx| w.is_now(read, cx));
            while let Ok(mut change) = to_do.recv().await {
                let mut then = None;
                while let Ok(next) = to_do.try_recv() {
                    if std::mem::discriminant(&next) == std::mem::discriminant(&change) {
                        change = next;
                    } else {
                        then = Some(next);
                        break;
                    }
                }
                for change in [Some(change), then].into_iter().flatten() {
                    let of = desk.clone();
                    let work = async move { of.change_deck(deck, change) };
                    let done = cx.background_executor().spawn(work).await;
                    let more = !to_do.is_empty();
                    let _ = this.update(cx, |w, cx| {
                        // What is still to be written is shown already.
                        if !more || done.is_err() {
                            w.is_now(done, cx);
                        }
                        cx.emit(DeckEvent::Changed);
                    });
                }
            }
        })
        .detach();
        if page == Page::Export {
            out.measure(cx);
        }
        out
    }

    pub fn export_cards(desk: Arc<Desk>, cards: Vec<i64>, cx: &mut Context<Self>) -> Self {
        let (changes, _) = async_channel::unbounded::<Change>();
        let focus = cx.focus_handle();
        let new_cards = Count::new(focus.clone(), cx, |w: &mut Self, n, cx| {
            w.change(Change::New(n), cx)
        });
        let mut out = Self {
            desk,
            page: Page::Export,
            first: Page::Export,
            deck: None,
            rows: vec![],
            chosen: HashSet::new(),
            only_cards: Some(cards),
            schedule: true,
            media: true,
            older: false,
            whole: false,
            size: None,
            turn: 0,
            sure: false,
            list: None,
            said: None,
            changes,
            new_cards,
            typo_overrides: 0,
            visible_langs: Vec::new(),
            focus,
            wants_focus: true,
        };
        out.measure(cx);
        out
    }

    fn is_now(&mut self, deck: hanstat_review::Result<DeckView>, cx: &mut Context<Self>) {
        match deck {
            Ok(deck) => self.deck = Some(deck),
            Err(e) => self.said = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Shows the change at once, and writes it.
    pub fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        let Some(d) = &mut self.deck else { return };
        match change.clone() {
            Change::Name(name) => d.name = name,
            Change::Lang(lang) => d.lang = lang,
            Change::New(n) => d.new = n,
            Change::Order(o) => d.order = o,
            Change::Retention(r) => d.retention = r,
            Change::Ask(side) => d.ask = side,
            Change::Apart(on) => d.apart = on,
            Change::Known(on) => d.known = on,
        }
        let _ = self.changes.try_send(change);
        cx.notify();
    }

    pub fn prepare(&mut self, window: &mut Window) {
        if std::mem::take(&mut self.wants_focus) {
            self.focus.focus(window);
        }
    }

    pub fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key != "escape" {
            return;
        }
        cx.stop_propagation();
        if self.list.take().is_some() || std::mem::take(&mut self.sure) {
            cx.notify();
        } else {
            self.back(cx);
        }
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.said = None;
        if self.page == self.first {
            cx.emit(DeckEvent::Close);
        } else {
            self.page = self.first;
            cx.notify();
        }
    }

    // ---------------------------------------------------------- export

    pub fn show_export(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Export;
        self.measure(cx);
    }

    /// Cards in the chosen decks or selection.
    pub fn cards(&self) -> u32 {
        if let Some(cards) = &self.only_cards {
            return cards.len() as u32;
        }
        let own = options::own_cards(&self.rows);
        own.iter()
            .filter(|(id, _)| self.chosen.contains(id))
            .map(|(_, n)| n)
            .sum()
    }

    pub fn everything(&self) -> bool {
        self.only_cards.is_none() && self.rows.iter().all(|r| self.chosen.contains(&r.id))
    }

    pub fn toggle(&mut self, id: i64, cx: &mut Context<Self>) {
        options::toggle(&self.rows, &mut self.chosen, id);
        self.whole &= self.everything();
        self.measure(cx);
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        cx.notify();
        let (turn, desk) = (self.turn, self.desk.clone());
        let only = self.only_cards.clone();
        let decks: Vec<i64> = self.chosen.iter().copied().collect();
        cx.spawn(async move |this, cx| {
            let read = async move {
                match only {
                    Some(cards) => desk.media_of_cards(cards),
                    None => desk.media_of(decks),
                }
            };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |w, cx| {
                if w.turn == turn {
                    w.size = read.ok();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn export(&mut self, cx: &mut Context<Self>) {
        let ending = if self.whole { "colpkg" } else { "apkg" };
        let name = if self.only_cards.is_some() {
            "夜读-cards".to_owned()
        } else {
            let tops = |r: &&Row| {
                self.chosen.contains(&r.id) && r.parent.is_none_or(|p| !self.chosen.contains(&p))
            };
            let mut tops = self.rows.iter().filter(tops);
            match (tops.next(), tops.next()) {
                (Some(one), None) => one.name.clone(),
                _ => "夜读".to_owned(),
            }
        };
        let name: String = name
            .chars()
            .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
            .collect();
        let what = export::Options {
            decks: match &self.only_cards {
                Some(_) => None,
                None => (!self.whole).then(|| self.chosen.clone()),
            },
            cards: self
                .only_cards
                .as_ref()
                .map(|c| c.iter().copied().collect()),
            schedule: self.schedule,
            media: self.media,
            older: self.older,
        };
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new()
                .add_filter("Anki", &[ending])
                .set_file_name(format!("{name}.{ending}"));
            let Some(file) = dialog.save_file().await else {
                return;
            };
            let mut to: PathBuf = file.path().to_path_buf();
            if to.extension().and_then(|e| e.to_str()) != Some(ending) {
                to.as_mut_os_string().push(format!(".{ending}"));
            }
            let _ = this.update(cx, |w, cx| {
                match w.desk.send(to, what) {
                    Ok(_) => cx.emit(DeckEvent::Began),
                    Err(e) => w.said = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl YeduApp {
    pub fn open_deck(&mut self, id: i64, page: Page, cx: &mut Context<Self>) {
        if self.active_modal.is_some() {
            return;
        }
        self.ensure_card_typography_loaded();
        let (Some(desk), Some(summary)) = (&self.review.desk, &self.review.summary) else {
            return;
        };
        let (desk, rows) = (desk.clone(), summary.decks.clone());
        let typo_overrides = self.review.typography.deck_override_count(id);
        let deck_langs: Vec<hanstat_reading_core::lang::Lang> =
            rows.iter().filter_map(|r| r.lang).collect();
        let visible_langs = self.visible_languages(&deck_langs);
        self.review.menu = None;
        let window = cx.new(|cx| {
            DeckWindow::new(desk, id, page, rows, typo_overrides, visible_langs, cx)
        });
        cx.subscribe(&window, move |app, window, event, cx| match event {
            DeckEvent::Close => app.close_deck(cx),
            DeckEvent::Changed => {
                app.refresh_review(cx);
                app.refresh_review_knowledge(cx);
                app.sync_review_progress(cx);
            }
            DeckEvent::Typography(deck_id, lang) => {
                let script = hanstat_review::typography::ScriptKey::of(*lang, false);
                let deck_id = *deck_id;
                app.close_deck(cx);
                app.open_card_typography_modal(Some(script), Some(deck_id), cx);
            }
            DeckEvent::Pause(on) => {
                let on = *on;
                let label = if on { "Pause deck" } else { "Resume deck" };
                app.set_deck(label, id, move |d| d.paused = on, cx);
                window.update(cx, |w, cx| {
                    if let Some(d) = &mut w.deck {
                        d.paused = on;
                    }
                    cx.notify();
                });
            }
            DeckEvent::Delete => {
                let name = window.read(cx).deck.as_ref().map(|d| d.name.clone());
                app.close_deck(cx);
                app.delete_deck(id, &name.unwrap_or_default(), cx);
            }
            DeckEvent::Began => {
                app.close_deck(cx);
                app.bring_cards(Start::Ask, cx);
                app.watch_run(cx);
            }
        })
        .detach();
        self.review.deck = Some(window);
        self.push_modal(ActiveModal::CardDeck);
        cx.notify();
    }

    pub fn export_selected_cards(&mut self, cards: Vec<i64>, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        if cards.is_empty() || self.active_modal.is_some() {
            return;
        }
        let window = cx.new(|cx| DeckWindow::export_cards(desk, cards, cx));
        cx.subscribe(&window, move |app, _, event, cx| match event {
            DeckEvent::Close => app.close_deck(cx),
            DeckEvent::Began => {
                app.close_deck(cx);
                app.bring_cards(Start::Ask, cx);
                app.watch_run(cx);
            }
            _ => {}
        })
        .detach();
        self.review.deck = Some(window);
        self.push_modal(ActiveModal::CardDeck);
        cx.notify();
    }

    fn close_deck(&mut self, cx: &mut Context<Self>) {
        self.review.deck = None;
        self.review.wants_keys = true;
        self.close_active_modal(None, cx);
    }
}

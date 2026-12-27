//! The Review tab: flashcards. While it is off there is nothing of it: no
//! file, no thread, no button.

use crate::app::{ActiveModal, PopupSource, Route, YeduApp};
use crate::components::text_input;
use crate::fonts::{active_reader_font_for_script, active_reader_weight_for_script};
use crate::review_sound::{Clip, Player};
use crate::text_input::TextInput;
use crate::views::review::art::Art;
use crate::views::review::card::{CardEvent, CardLookParts, CardView, Look, Over, PartLook};
use crate::views::review::typography::CardTypographyUiState;
use gpui::{
    AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window, prelude::*, px,
};
use hanstat_reading_core::lang::Lang;
use hanstat_review::about::{self, About};
use hanstat_review::card::Picture;
use hanstat_review::desk::{Desk, Places};
use hanstat_review::edit::Draft;
use hanstat_review::rules::Rules;
use hanstat_review::store::{Act, now_ms};
use hanstat_review::study::{Shown, Step, Study, View, What};
use hanstat_review::today::{self, Summary};
use hanstat_review::typography::{CardFontChoice, CardPart, CardTypographyPrefs, ScriptKey};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Today,
    Cards,
    Statistics,
}

/// What is open on Today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Deck(i64),
    /// Where a deck goes.
    Move(i64),
    /// Choose which language's `+` cards go into this deck.
    PlusLang(i64),
    /// Asks before a deck goes.
    Delete(i64),
}

#[derive(Default)]
pub struct ReviewStorageState {
    pub summary: Option<hanstat_review::storage::StorageSummary>,
    pub unused: Option<hanstat_review::storage::UnusedMedia>,
    pub backups_open: bool,
    pub backups: Vec<hanstat_review::backup::Copy>,
    pub restore_confirm: Option<std::path::PathBuf>,
    pub busy: bool,
    pub delete_open: bool,
    pub delete_input: Option<Entity<TextInput>>,
    pub message: Option<String>,
}

#[derive(Default)]
pub struct ReviewTab {
    pub desk: Option<Arc<Desk>>,
    opening: bool,
    /// Why the cards could not be opened or read.
    pub problem: Option<String>,
    pub summary: Option<Arc<Summary>>,
    reading: bool,
    /// Something changed while it was read.
    again: bool,
    /// When the numbers are out of date by themselves.
    old_at: i64,
    /// An import or export, as it was a moment ago.
    pub run: Option<hanstat_review::bring::Now>,
    pub watching: bool,
    pub import: Option<Entity<crate::review_import::ImportWindow>>,
    /// To import once the cards are open.
    pub to_bring: Option<crate::review_import::Start>,
    pub deck: Option<Entity<crate::review_deck::DeckWindow>>,
    /// What Settings say about memory, and the turn it was read in.
    pub memory: Option<Arc<hanstat_review::options::Memory>>,
    pub memory_turn: u64,
    memory_reading: bool,
    /// Fitting, or moving dates.
    pub memory_busy: bool,
    pub list: Option<SharedString>,
    /// Extra languages shown in Settings > Review > + in the popup via "Add language…".
    pub plus_deck_langs: Vec<Lang>,
    /// Inline "New deck…" input inside Settings > Review > + in the popup.
    pub plus_new_deck: Option<(Lang, Entity<TextInput>)>,
    pub page: Page,
    pub menu: Option<Menu>,
    pub rename: Option<(i64, Entity<TextInput>)>,
    pub day: Option<Arc<today::Day>>,
    pub study: Option<Studying>,
    /// The window that writes or changes a card.
    pub editor: Option<Entity<crate::review_edit::CardEditor>>,
    /// The field for new cards a day, in Settings and the setup wizard.
    pub new_cards: std::cell::OnceCell<crate::views::review::parts::Count<YeduApp>>,
    /// Asks whether the user wants Review once no window is open.
    pub offer: bool,
    /// Notes with a word that was looked up: none, or some.
    pub words: std::collections::HashMap<(hanstat_reading_core::lang::Lang, String), Vec<i64>>,
    /// Counts up when `words` is read anew.
    pub words_turn: u64,
    /// Words whose card is being made.
    pub adding: std::collections::HashSet<(hanstat_reading_core::lang::Lang, String)>,
    /// The question where new cards go.
    pub ask: Option<crate::app::popup_cards::AskGoes>,
    /// The window of the app wants the keys back.
    pub wants_keys: bool,
    pub browse: crate::review_browse::CardsState,
    pub stats: crate::review_browse::StatsState,
    pub choose: Option<crate::review_browse::ChooseState>,
    pub catch_up: Option<crate::review_browse::CatchUpState>,
    pub catch_up_shown: bool,
    pub preview_player: Player,
    /// Active "Back to the sentence" state while peeking at a card's book source.
    pub return_to: Option<crate::review_link::ReviewReturn>,
    /// Active Chapter preparation modal state.
    pub prepare: Option<crate::review_link::PrepareState>,
    /// Active `gilrs` controller polling handle (ONLY alive while studying or
    /// when "Controller and keys" is open; Rule 1).
    pub controller: Option<crate::review_controller::ControllerHandle>,
    pub controller_name: Option<String>,
    pub controller_last: Option<(hanstat_review::controls::PadButton, std::time::Instant)>,
    pub controls_open: bool,
    pub controls_listen: Option<hanstat_review::controls::Action>,
    pub pending_open_book: bool,
    /// Per-device per-part flashcard typography preferences (`card-typography.json`).
    pub typography: CardTypographyPrefs,
    pub typography_loaded: bool,
    pub typo_ui: CardTypographyUiState,
}

/// A round on the screen.
pub struct Studying {
    study: Arc<Study>,
    what: What,
    pub view: View,
    pub card: Entity<CardView>,
    pub art: Entity<Art>,
    /// Of the card that is drawn.
    turn: u64,
    drawn: Arc<hanstat_review::card::Drawn>,
    pub answered: bool,
    pub menu: bool,
    pub kind_menu: bool,
    pub about: Option<About>,
    pub about_open: bool,
    pub tags: Option<Entity<TextInput>>,
    pub large: Option<Picture>,
    pub full_screen: bool,
    pub scroll: gpui::ScrollHandle,
    player: Player,
    /// Texts of the card that were pointed at; the popup knows them by place.
    texts: Vec<SharedString>,
    over: Option<Over>,
    /// The field of the card wants the keys.
    wants_keys: bool,
    /// Writing pad open for the current card (automatically populated on `Own::Write` fronts).
    pub writing: Option<crate::views::review::writing::WritingState>,
    /// Number of hints used on a Writing card before flipping to the answer.
    pub writing_hints: u32,
    /// When the finish screen opened (drives the 1.5 s confetti burst).
    pub confetti_started: Option<std::time::Instant>,
    pub finish_seed: u64,
    _card: Subscription,
}

impl Studying {
    pub fn shown(&self) -> Option<&Arc<Shown>> {
        match &self.view.step {
            Step::Card(shown) => Some(shown),
            _ => None,
        }
    }

    pub fn draw_again(&self) {
        self.study.draw_again();
    }

    /// Stops the sound.
    pub fn hush(&mut self) {
        self.player.stop();
    }

    pub fn is_done(&self) -> bool {
        matches!(self.view.step, Step::Done { .. })
    }

    /// Of one deck only.
    pub fn is_deck(&self) -> bool {
        matches!(self.what, What::Deck(_))
    }

    pub fn leech_seen(&self) {
        self.study.leech_seen();
    }

    pub fn pause_leech(&self) {
        self.study.pause_leech();
    }

    pub fn show_another_sentence(&self) -> bool {
        self.study.show_another_sentence()
    }

    pub fn sync_view(&mut self, cx: &mut Context<YeduApp>) {
        self.view = self.study.view();
        if let Some(shown) = self.shown().cloned() {
            self.drawn = shown.drawn.clone();
            let drawn = shown.drawn.clone();
            self.card.update(cx, |v, cx| v.redraw(drawn, cx));
        }
    }
}

fn open_desk() -> hanstat_review::Result<Arc<Desk>> {
    let places = Places::within(&hanstat::models::app_dir());
    let offset = |ms: i64| (hanstat::reading_stats::utc_offset(ms.div_euclid(1000)) / 60) as i32;
    Desk::open(places, Arc::new(offset))
}

impl YeduApp {
    // ------------------------------------------------------- on and off

    /// Opens the cards in the background, if the user wants them.
    pub fn open_review(&mut self, cx: &mut Context<Self>) {
        self.ensure_card_typography_loaded();
        let tab = &mut self.review;
        if !self.store.settings.review || tab.desk.is_some() || tab.opening {
            return;
        }
        tab.opening = true;
        cx.spawn(async move |this, cx| {
            let opened = cx.background_executor().spawn(async { open_desk() }).await;
            let _ = this.update(cx, |app, cx| {
                app.review.opening = false;
                if !app.store.settings.review {
                    return;
                }
                match opened {
                    Ok(desk) => {
                        app.review.problem = None;
                        desk.tend();
                        let of = desk.clone();
                        app.review.desk = Some(desk);
                        cx.spawn(async move |this, cx| {
                            let go_on = async move { of.go_on() };
                            // Without it only pictures are missing.
                            let _ = cx.background_executor().spawn(go_on).await;
                            let _ = this.update(cx, |app, cx| app.watch_run(cx));
                        })
                        .detach();
                        app.refresh_review(cx);
                        app.watch_review(cx);
                        app.refresh_review_knowledge(cx);
                        app.update_review_book_order(cx);
                        app.install_review_sentence_finder();
                        app.sync_review_progress(cx);
                        if let Some(start) = app.review.to_bring.take() {
                            app.bring_cards(start, cx);
                        }
                        if app
                            .review
                            .prepare
                            .as_ref()
                            .is_some_and(|p| p.error.is_some())
                        {
                            app.load_chapter_prepare_plan(cx);
                        }
                    }
                    Err(e) => app.review.problem = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Settings > Review.
    pub fn switch_review(&mut self, cx: &mut Context<Self>) {
        let on = !self.store.settings.review;
        if !on && self.route == Route::Review {
            self.navigate(Route::Home, cx);
        }
        self.store.settings.review = on;
        self.store.settings.review_asked = true;
        let _ = self.store.settings.save();
        if on {
            self.open_review(cx);
        } else {
            self.leave_study(cx);
            self.review.return_to = None;
            self.review.prepare = None;
            self.trigger_library_recompute(cx);
            // Threads end when everything is saved.
            self.review = ReviewTab::default();
        }
        cx.notify();
    }

    /// Turned on by someone who was asked: shows them the tab.
    pub fn start_review(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.review {
            self.switch_review(cx);
        }
        self.navigate(Route::Review, cx);
    }

    /// Refreshes Review views, known words, and Progress after LAN/Dropbox sync or backup restore.
    pub fn review_synced(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.review {
            self.measure_storage(false, cx);
            return;
        }
        // Close any active in-memory study round so stale pre-sync cards/undo cannot overwrite synced rows.
        if self.review.study.is_some() {
            self.leave_study(cx);
        }
        if self.review.desk.is_none() {
            self.open_review(cx);
            return;
        }
        self.refresh_review(cx);
        self.refresh_review_knowledge(cx);
        self.sync_review_progress(cx);
        if self.route == Route::Review {
            match self.review.page {
                Page::Cards => self.refresh_cards(cx),
                Page::Statistics => self.refresh_stats(cx),
                Page::Today => {}
            }
        }
        cx.notify();
    }

    /// Toggles and loads the list of local automatic `review-backups/` copies.
    pub fn toggle_review_backups(&mut self, cx: &mut Context<Self>) {
        self.review_storage.backups_open = !self.review_storage.backups_open;
        self.review_storage.restore_confirm = None;
        if !self.review_storage.backups_open {
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async {
                    let places = Places::within(&hanstat::models::app_dir());
                    hanstat_review::backup::list(&places.backups).unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_storage.backups = list;
                cx.notify();
            });
        })
        .detach();
    }

    /// Restores `review.db` from one of the local automatic backups (keeps a safety copy first).
    pub fn restore_review_backup(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if self.review_storage.busy {
            return;
        }
        self.review_storage.busy = true;
        self.review_storage.restore_confirm = None;
        self.review_storage.message = None;
        self.leave_study(cx);
        let desk = self.review.desk.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let places = Places::within(&hanstat::models::app_dir());
                    if let Some(desk) = desk {
                        desk.write(move |s| {
                            s.restore(&path, &places.backups)?;
                            Ok(())
                        })
                        .map_err(|e| e.to_string())
                    } else {
                        let mut s = hanstat_review::Store::open(&places.cards)
                            .map_err(|e| e.to_string())?;
                        s.restore(&path, &places.backups)
                            .map_err(|e| e.to_string())?;
                        Ok(())
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_storage.busy = false;
                match res {
                    Ok(()) => {
                        app.review_storage.message =
                            Some("Restored cards from automatic backup.".into());
                        app.push_toast("Restored cards from automatic backup", cx);
                        app.review_synced(cx);
                        app.measure_storage(false, cx);
                    }
                    Err(e) => {
                        app.review_storage.message = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Scans for unreferenced media files in `review-media/`.
    pub fn find_unused_review_media(&mut self, cx: &mut Context<Self>) {
        if self.review_storage.busy {
            return;
        }
        self.review_storage.busy = true;
        self.review_storage.message = None;
        let desk = self.review.desk.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    if let Some(desk) = desk {
                        desk.find_unused_media().map_err(|e| e.to_string())
                    } else {
                        let places = Places::within(&hanstat::models::app_dir());
                        if !places.cards.is_file() {
                            return Ok(hanstat_review::storage::UnusedMedia::default());
                        }
                        let db = hanstat_review::Store::reader(&places.cards)
                            .map_err(|e| e.to_string())?;
                        hanstat_review::storage::find_unused_media(&db).map_err(|e| e.to_string())
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_storage.busy = false;
                match res {
                    Ok(u) => {
                        app.review_storage.unused = Some(u);
                        app.review_storage.message = Some(if u.files == 0 {
                            "No unused card media found.".into()
                        } else {
                            format!(
                                "Found {} unused media file{} ({}).",
                                u.files,
                                if u.files == 1 { "" } else { "s" },
                                crate::sync_status::size_text(u.bytes)
                            )
                        });
                    }
                    Err(e) => app.review_storage.message = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Removes unreferenced files from `review-media/`.
    pub fn remove_unused_review_media(&mut self, cx: &mut Context<Self>) {
        if self.review_storage.busy {
            return;
        }
        self.review_storage.busy = true;
        let desk = self.review.desk.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    if let Some(desk) = desk {
                        desk.remove_unused_media().map_err(|e| e.to_string())
                    } else {
                        let places = Places::within(&hanstat::models::app_dir());
                        if !places.cards.is_file() {
                            return Ok(hanstat_review::storage::UnusedMedia::default());
                        }
                        let mut store = hanstat_review::Store::open(&places.cards)
                            .map_err(|e| e.to_string())?;
                        hanstat_review::storage::remove_unused_media(&mut store, &places.media)
                            .map_err(|e| e.to_string())
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_storage.busy = false;
                match res {
                    Ok(removed) => {
                        app.review_storage.unused =
                            Some(hanstat_review::storage::UnusedMedia::default());
                        let msg = format!(
                            "Removed {} unused media file{} (freed {}).",
                            removed.files,
                            if removed.files == 1 { "" } else { "s" },
                            crate::sync_status::size_text(removed.bytes)
                        );
                        app.review_storage.message = Some(msg.clone());
                        app.push_toast(msg, cx);
                        app.measure_storage(false, cx);
                    }
                    Err(e) => app.review_storage.message = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes all Review data (`review.db`, `review-media/`, `review-backups/`, `review-work/`).
    /// Requires the user to have typed `DELETE` first.
    pub fn delete_all_review_data(&mut self, cx: &mut Context<Self>) {
        let confirmed = self
            .review_storage
            .delete_input
            .as_ref()
            .is_some_and(|i| i.read(cx).value.trim() == "DELETE");
        if !confirmed || self.review_storage.busy {
            return;
        }
        if self.route == Route::Review {
            self.navigate(Route::Home, cx);
        }
        self.leave_study(cx);
        self.store.settings.review = false;
        let _ = self.store.settings.save();
        // Flush and drop `Desk` so all SQLite connections close before deleting files on Windows.
        if let Some(desk) = self.review.desk.take() {
            desk.flush();
            drop(desk);
        }
        self.review = ReviewTab::default();
        self.review_storage.busy = true;
        self.review_storage.delete_open = false;
        if let Some(inp) = &self.review_storage.delete_input {
            inp.update(cx, |i, cx| {
                i.set_value(String::new());
                cx.notify();
            });
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async {
                    // Brief pause for background worker threads to finish dropping connections.
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    let places = Places::within(&hanstat::models::app_dir());
                    hanstat_review::storage::delete_all(&places).map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_storage.busy = false;
                app.review_storage.unused = None;
                match res {
                    Ok(()) => {
                        app.review_storage.message = Some("All review data deleted.".into());
                        app.push_toast("Deleted all review data", cx);
                        app.trigger_library_recompute(cx);
                        app.measure_storage(false, cx);
                    }
                    Err(e) => {
                        app.review_storage.message = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Someone who used 夜读 before it had flashcards is asked once, after
    /// what is new.
    pub fn offer_review_at_start(&mut self) {
        let settings = &self.store.settings;
        self.review.offer = !settings.review && !settings.review_asked;
        self.offer_review(None);
    }

    /// A window was closed: asks if that is still to do, never over a book.
    pub fn offer_review(&mut self, closed: Option<ActiveModal>) {
        if closed == Some(ActiveModal::ReviewOffer) {
            self.review.offer = false;
            self.store.settings.review_asked = true;
            let _ = self.store.settings.save();
        }
        if closed == Some(ActiveModal::SetupWizard) {
            // One question is enough; the other comes with the next start.
            self.review.offer = false;
        }
        if self.review.offer
            && self.active_modal.is_none()
            && !self.is_reading()
            && !self.store.settings.review_asked
        {
            self.active_modal = Some(ActiveModal::ReviewOffer);
            self.modal_epoch += 1;
        }
    }

    /// Everything on the disk, before the app closes.
    pub fn flush_review(&mut self) {
        if let Some(desk) = self.review.desk.take() {
            desk.flush();
        }
    }

    /// Cards that wait, for the badge.
    pub fn review_waiting(&self) -> u32 {
        self.review.summary.as_ref().map_or(0, |s| s.counts.all())
    }

    /// Reads the numbers again.
    pub fn refresh_review(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        if self.active_modal != Some(crate::app::ActiveModal::Settings) {
            // Read again when it is looked at.
            self.review.memory = None;
        }
        if self.review.reading {
            self.review.again = true;
            return;
        }
        self.review.reading = true;
        cx.spawn(async move |this, cx| {
            let read = async move { desk.start_page() };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                let tab = &mut app.review;
                tab.reading = false;
                match read {
                    Ok((summary, end)) => {
                        tab.old_at = match summary.next {
                            Some(today::Next::At(at)) => at.min(end),
                            _ => end,
                        };
                        tab.summary = Some(Arc::new(summary));
                        tab.problem = None;
                    }
                    Err(e) => {
                        tab.old_at = now_ms() + 60_000;
                        tab.problem = Some(e.to_string());
                    }
                }
                if std::mem::take(&mut app.review.again) {
                    app.refresh_review(cx);
                }
                app.maybe_offer_catch_up(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn watch_review(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let wait = std::time::Duration::from_secs(3);
                cx.background_executor().timer(wait).await;
                let on = this.update(cx, |app, cx| {
                    app.tick_review(cx);
                    app.review.desk.is_some()
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Now and then: a card may have come back, or a new day begun.
    fn tick_review(&mut self, cx: &mut Context<Self>) {
        let tab = &self.review;
        if tab.summary.is_some() && !tab.reading && now_ms() >= tab.old_at {
            // Not again before the answer is there.
            self.review.old_at = i64::MAX;
            self.refresh_review(cx);
        }
    }

    // ----------------------------------------------------------- decks

    /// Changes something, in a way that can be undone, and shows it.
    pub fn change_review(
        &mut self,
        label: &'static str,
        f: impl FnOnce(&Act) -> hanstat_review::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.write_review(move |store| store.act(label, f), cx);
    }

    pub(crate) fn write_review(
        &mut self,
        f: impl FnOnce(&mut hanstat_review::Store) -> hanstat_review::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let done = cx.background_executor().spawn(async move { of.write(f) });
            let done = done.await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.push_toast(e.to_string(), cx);
                }
                app.refresh_review(cx);
            });
        })
        .detach();
    }

    /// Opens or shuts a deck. Nothing to undo.
    pub fn fold_deck(&mut self, id: i64, open: bool, cx: &mut Context<Self>) {
        if let Some(summary) = &mut self.review.summary {
            let summary = Arc::make_mut(summary);
            for r in summary.decks.iter_mut().filter(|r| r.id == id) {
                r.open = open;
            }
        }
        self.write_review(move |s| s.quietly(|act| today::fold(act, id, open)), cx);
        cx.notify();
    }

    pub fn change_rules(&mut self, f: impl FnOnce(&mut Rules), cx: &mut Context<Self>) {
        let Some(summary) = &mut self.review.summary else {
            return;
        };
        let summary = Arc::make_mut(summary);
        let prev_day_starts = summary.rules.day_starts;
        f(&mut summary.rules);
        let day_starts_changed = summary.rules.day_starts != prev_day_starts;
        let rules = summary.rules.clone();
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { desk.set_rules(rules) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.push_toast(e.to_string(), cx);
                }
                if day_starts_changed {
                    app.review.stats.stats = None;
                    if app.review.page == Page::Statistics {
                        app.refresh_stats(cx);
                    }
                }
                app.refresh_review(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn set_plus_deck(&mut self, lang: Lang, deck: Option<i64>, cx: &mut Context<Self>) {
        self.review.list = None;
        self.review.menu = None;
        self.review.plus_new_deck = None;
        self.change_rules(move |r| r.set_plus_deck(lang, deck), cx);
    }

    pub fn start_new_plus_deck(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity().downgrade();
        let input = cx.new(|cx| {
            TextInput::new("Name of the new deck", None, cx).on_submit(move |name, window, cx| {
                let name = name.trim().to_owned();
                let app = app.clone();
                window.defer(cx, move |window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.review.plus_new_deck = None;
                        app.review.list = None;
                        app.focus_handle.focus(window);
                        if !name.is_empty() {
                            app.create_plus_deck(lang, name, cx);
                        }
                        cx.notify();
                    });
                });
            })
        });
        input.read(cx).focus(window);
        self.review.plus_new_deck = Some((lang, input));
        cx.notify();
    }

    pub fn create_plus_deck(&mut self, lang: Lang, name: String, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let toast_name = name.clone();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    desk.write(move |s| {
                        s.act("Add deck", move |act| {
                            let deck = act.add_deck(&name, None, Some(lang))?;
                            let mut rules = Rules::read(act)?;
                            rules.set_plus_deck(lang, Some(deck.id));
                            rules.save(act)?;
                            Ok(deck.id)
                        })
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match done {
                    Ok(_) => app.push_toast(
                        format!(
                            "New {} cards (+) will go to “{toast_name}”",
                            lang.spec().name
                        ),
                        cx,
                    ),
                    Err(e) => app.push_toast(e.to_string(), cx),
                }
                app.refresh_review(cx);
            });
        })
        .detach();
    }

    /// Reads what Settings say about memory, after `wait` milliseconds in
    /// which nothing else was changed.
    pub fn read_memory(&mut self, wait: u64, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let reading = wait == 0 && self.review.memory.is_none() && self.review.memory_turn > 0;
        if reading && self.review.memory_reading {
            return;
        }
        self.review.memory_reading = true;
        self.review.memory_turn += 1;
        let turn = self.review.memory_turn;
        cx.spawn(async move |this, cx| {
            let pause = std::time::Duration::from_millis(wait);
            cx.background_executor().timer(pause).await;
            let same = this.update(cx, |app, _| app.review.memory_turn == turn);
            if !same.unwrap_or(false) {
                return;
            }
            let read = async move {
                desk.flush();
                desk.memory()
            };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                if app.review.memory_turn != turn {
                    return;
                }
                app.review.memory_reading = false;
                match read {
                    Ok(memory) => app.review.memory = Some(Arc::new(memory)),
                    Err(e) => app.push_toast(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn change_memory(
        &mut self,
        f: impl FnOnce(Arc<Desk>) -> hanstat_review::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(desk) = self
            .review
            .desk
            .clone()
            .filter(|_| !self.review.memory_busy)
        else {
            return;
        };
        self.review.memory_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx.background_executor().spawn(async move { f(desk) }).await;
            let _ = this.update(cx, |app, cx| {
                app.review.memory_busy = false;
                app.push_toast(done.unwrap_or_else(|e| e.to_string()), cx);
                app.refresh_review(cx);
                app.read_memory(1, cx);
            });
        })
        .detach();
    }

    /// Settings > Review > Fit to your memory.
    pub fn fit_memory(&mut self, cx: &mut Context<Self>) {
        self.change_memory(
            |desk| desk.fit_now().map(|()| "Fitted to your answers".into()),
            cx,
        );
    }

    pub fn move_dates(&mut self, cx: &mut Context<Self>) {
        let work = |desk: Arc<Desk>| {
            let moved = hanstat_review::bring::count(desk.reschedule()?, "card");
            Ok(format!("{moved} moved. Ctrl+Z in Review takes it back."))
        };
        self.change_memory(work, cx);
    }

    /// A card has been on the screen for as long as the user calls long.
    fn watch_time(&mut self, turn: u64, cx: &mut Context<Self>) {
        let slow = self.review.summary.as_ref().and_then(|s| s.rules.slow);
        let Some(slow) = slow else { return };
        cx.spawn(async move |this, cx| {
            let wait = std::time::Duration::from_secs(slow.into());
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |app, cx| {
                let s = app.review.study.as_ref();
                let there = s.is_some_and(|s| s.turn == turn && !s.answered);
                if there && app.route == Route::Review && app.active_modal.is_none() {
                    let said = format!("{slow} seconds on this card. It is fine to look.");
                    app.push_toast(said, cx);
                }
            });
        })
        .detach();
    }

    pub fn rename_deck(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.review.menu = None;
        let rows = self.review.summary.iter().flat_map(|s| &s.decks);
        let Some(name) = rows.filter(|r| r.id == id).map(|r| r.name.clone()).next() else {
            return;
        };
        let app = cx.entity().downgrade();
        let (save, leave) = (app.clone(), app);
        let input = cx.new(|cx| {
            let mut input = TextInput::new("Name of the deck", None, cx)
                .on_submit(move |name, window, cx| {
                    let name = name.trim().to_owned();
                    let save = save.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = save.update(cx, |app, cx| {
                            app.review.rename = None;
                            app.focus_handle.focus(window);
                            if !name.is_empty() {
                                app.set_deck("Rename deck", id, |d| d.name = name, cx);
                            }
                            cx.notify();
                        });
                    });
                })
                .on_cancel(move |window, cx| {
                    let leave = leave.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = leave.update(cx, |app, cx| {
                            app.review.rename = None;
                            app.focus_handle.focus(window);
                            cx.notify();
                        });
                    });
                });
            input.set_value(name);
            input.select_everything();
            input
        });
        input.read(cx).focus(window);
        self.review.rename = Some((id, input));
        cx.notify();
    }

    pub fn set_deck(
        &mut self,
        label: &'static str,
        id: i64,
        f: impl FnOnce(&mut hanstat_review::store::Deck) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.review.menu = None;
        let change = move |act: &Act| {
            if let Some(mut deck) = hanstat_review::store::Deck::read(act, id)? {
                f(&mut deck);
                act.put_deck(deck)?;
            }
            Ok(())
        };
        self.change_review(label, change, cx);
    }

    pub fn delete_deck(&mut self, id: i64, name: &str, cx: &mut Context<Self>) {
        self.review.menu = None;
        self.change_review("Delete deck", move |act| act.delete_deck(id, None), cx);
        self.push_toast(format!("Deleted “{name}”. Ctrl+Z brings it back."), cx);
    }

    /// Takes back the last change to decks and cards.
    pub fn undo_review(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let undo = async move { desk.write(|s| Ok(s.undo()?.map(|u| u.action.label))) };
            let undone = cx.background_executor().spawn(undo).await;
            let _ = this.update(cx, |app, cx| {
                let said = match undone {
                    Ok(Some(label)) => format!("Undone: {}", label.to_lowercase()),
                    Ok(None) => "Nothing to undo".to_owned(),
                    Err(e) => e.to_string(),
                };
                app.push_toast(said, cx);
                app.card_words_changed(cx);
                app.refresh_review(cx);
                app.refresh_review_knowledge(cx);
                app.sync_review_progress(cx);
                if app.review.page == Page::Cards {
                    app.refresh_cards(cx);
                } else if app.review.page == Page::Statistics {
                    app.refresh_stats(cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ days

    pub fn open_review_day(&mut self, day: i32, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = async move { desk.day(day) };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                match read {
                    Ok(day) => app.review.day = Some(Arc::new(day)),
                    Err(e) => app.push_toast(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------- studying

    pub fn study(&mut self, what: What, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let full_screen = self.review.study.as_ref().is_some_and(|s| s.full_screen);
        self.close_all_popups();
        self.review.menu = None;
        self.review.rename = None;
        let (tx, news) = async_channel::unbounded();
        let study = Study::start(&desk, what.clone(), move || {
            let _ = tx.try_send(());
        });
        cx.spawn(async move |this, cx| {
            while news.recv().await.is_ok() {
                if this.update(cx, |app, cx| app.study_news(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let art = cx.new(|_| Art::default());
        let look = self.card_look(None, false);
        let card = cx.new(|cx| CardView::new(look, art.clone(), cx));
        let events = cx.subscribe(&card, |app, _, event, cx| app.card_event(event, cx));
        self.review.study = Some(Studying {
            view: study.view(),
            study,
            what,
            card,
            art,
            turn: 0,
            drawn: Arc::default(),
            answered: false,
            menu: false,
            kind_menu: false,
            about: None,
            about_open: false,
            tags: None,
            large: None,
            full_screen,
            scroll: Default::default(),
            player: Player::default(),
            texts: vec![],
            over: None,
            wants_keys: false,
            writing: None,
            writing_hints: 0,
            confetti_started: None,
            finish_seed: 0,
            _card: events,
        });
        self.sync_controller_polling(cx);
        cx.notify();
    }

    pub fn leave_study(&mut self, cx: &mut Context<Self>) {
        self.close_all_popups();
        self.review.typo_ui.study_open = false;
        self.review.typo_ui.font_menu_open = false;
        if let Some(study) = self.review.study.take() {
            self.comic_full_screen |= study.full_screen;
            self.sync_controller_polling(cx);
            self.refresh_review(cx);
            self.refresh_review_knowledge(cx);
            self.sync_review_progress(cx);
            if let Some(desk) = &self.review.desk {
                desk.tend();
            }
            cx.notify();
        }
    }

    /// The study screen fills the window until the last card is answered.
    pub fn studying(&self) -> bool {
        let study = self.review.study.as_ref();
        self.route == Route::Review && study.is_some_and(|s| !s.is_done())
    }

    /// The user's theme and resolved per-part typography for a card.
    pub fn card_look(&self, lang: Option<Lang>, traditional: bool) -> Look {
        self.card_look_for(lang, traditional, None, None, false)
    }

    /// Resolves flashcard colours, fonts, weights, and sizes for `(lang, traditional, deck_id)`.
    pub fn card_look_for(
        &self,
        lang: Option<Lang>,
        traditional: bool,
        deck_id: Option<i64>,
        interactive_part: Option<CardPart>,
        interactive_deck_scope: bool,
    ) -> Look {
        let (prefs, fonts) = (&self.reader_prefs, &self.reader_fonts);
        let lang_val = lang.unwrap_or(Lang::En);
        let script = ScriptKey::of(lang, traditional);
        let reader_font: SharedString =
            active_reader_font_for_script(prefs, fonts, lang_val, traditional).into();
        let reader_weight_u16 =
            active_reader_weight_for_script(prefs, fonts, lang_val, traditional);
        let reader_weight = FontWeight(f32::from(reader_weight_u16));

        let chain = self.deck_chain(deck_id);
        let resolved = self.review.typography.resolve(script, &chain);

        let resolve_part = |part: CardPart| -> PartLook {
            let rp = resolved.part(part);
            let auto_resolve = || -> (SharedString, FontWeight, bool) {
                if part == CardPart::Dictionary {
                    (
                        crate::icons::popup_body_font(lang_val).into(),
                        FontWeight::NORMAL,
                        false,
                    )
                } else if part.auto_uses_reader_font(script) {
                    (
                        reader_font.clone(),
                        if part == CardPart::Reading {
                            FontWeight::MEDIUM
                        } else {
                            reader_weight
                        },
                        true,
                    )
                } else {
                    (
                        crate::icons::FONT_UI.into(),
                        if part == CardPart::Reading {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        },
                        false,
                    )
                }
            };
            let (font, base_w, custom_font, reader_opts) = match &rp.font {
                CardFontChoice::Auto => {
                    let (f, w, r) = auto_resolve();
                    (f, w, false, r)
                }
                CardFontChoice::Reader => (reader_font.clone(), reader_weight, true, true),
                CardFontChoice::Ui => (
                    crate::icons::FONT_UI.into(),
                    if part == CardPart::Reading {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    },
                    true,
                    false,
                ),
                CardFontChoice::Family(name) => {
                    if let Some(fam) = fonts.iter().find(|f| f.name.eq_ignore_ascii_case(name)) {
                        let snapped = fam.resolve_weight(rp.weight);
                        (
                            SharedString::from(fam.render_family().to_owned()),
                            FontWeight(f32::from(snapped)),
                            true,
                            true,
                        )
                    } else {
                        let (f, w, r) = auto_resolve();
                        (f, w, false, r)
                    }
                }
            };
            let weight = match (&rp.font, rp.weight) {
                (CardFontChoice::Family(_), _) => base_w,
                (_, Some(w)) => FontWeight(f32::from(w.clamp(100, 900))),
                (_, None) => base_w,
            };
            PartLook {
                font,
                weight,
                size: rp.size,
                custom_font,
                reader_opts,
                from_deck: rp.from_deck,
            }
        };

        let typo = CardLookParts {
            scale: resolved.scale,
            larger_question: resolved.larger_question,
            parts: [
                resolve_part(CardPart::Word),
                resolve_part(CardPart::Reading),
                resolve_part(CardPart::Meaning),
                resolve_part(CardPart::Sentence),
                resolve_part(CardPart::Dictionary),
                resolve_part(CardPart::Notes),
            ],
            interactive_part,
            interactive_deck_scope,
        };

        Look {
            th: self.theme(),
            rth: self.effective_reader_theme(),
            font: reader_font,
            weight: reader_weight,
            popup: self.dict_engine.config.clone(),
            typo,
        }
    }

    /// Keyboard shortcut (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`) adjusts the active card's overall scale
    /// in per-device card typography (respecting deck override scope when active).
    pub fn adjust_study_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.ensure_card_typography_loaded();
        let Some(shown) = self.review.study.as_ref().and_then(|s| s.shown()).cloned() else {
            return;
        };
        let script = ScriptKey::of(shown.drawn.lang, shown.drawn.traditional);
        let deck_scope = if self.review.typo_ui.deck_scope == Some(shown.card.deck)
            || self.review.typography.has_deck_override(shown.card.deck)
        {
            Some(shown.card.deck)
        } else {
            None
        };
        let cur = self
            .review
            .typography
            .resolve(script, &self.deck_chain(deck_scope))
            .scale;
        let next = if delta == 0.0 {
            1.0
        } else {
            hanstat_review::typography::clamp_scale(cur + delta)
        };
        self.mutate_card_typography(
            |p| match deck_scope {
                Some(id) => {
                    p.deck_scope_mut(id).scale = if delta == 0.0 { None } else { Some(next) };
                }
                None => {
                    p.script_scope_mut(script).scale =
                        ((next - 1.0).abs() >= 0.001).then_some(next);
                }
            },
            cx,
        );
    }

    /// Shows what the round says now.
    fn study_news(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        let was_done = s.is_done();
        s.view = s.study.view();
        let done = s.is_done();
        let new = s.shown().filter(|c| c.turn != s.turn).cloned();
        let edited = s.shown().filter(|c| !Arc::ptr_eq(&c.drawn, &s.drawn));
        let edited = edited.map(|c| c.drawn.clone());
        if let Some(shown) = new {
            self.show_card(&shown, cx);
        } else if let Some(drawn) = edited {
            s.drawn = drawn.clone();
            s.texts.clear();
            if !s.answered {
                if let Some(prompt) = drawn.writing.clone() {
                    let lib = hanstat_review::strokes::StrokeLibrary::bundled();
                    s.writing = Some(crate::views::review::writing::WritingState::from_prompt(
                        prompt, lib,
                    ));
                    s.writing_hints = 0;
                } else if s.writing.as_ref().is_some_and(|w| w.is_standalone()) {
                    s.writing = None;
                    s.writing_hints = 0;
                }
            }
            s.card.update(cx, |v, cx| v.redraw(drawn, cx));
        }
        if let Some(s) = &self.review.study {
            let next = s.study.ahead();
            if !next.is_empty() {
                s.card.update(cx, |v, cx| v.ahead(next, cx));
            }
        }
        if done && !was_done {
            self.finish_study(cx);
        }
        cx.notify();
    }

    fn show_card(&mut self, shown: &Arc<Shown>, cx: &mut Context<Self>) {
        self.close_all_popups();
        let interactive = self
            .review
            .typo_ui
            .study_open
            .then_some(self.review.typo_ui.selected_part);
        let deck_scope = self.review.typo_ui.deck_scope == Some(shown.card.deck);
        let look = self.card_look_for(
            shown.drawn.lang,
            shown.drawn.traditional,
            Some(shown.card.deck),
            interactive,
            deck_scope,
        );
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        s.turn = shown.turn;
        s.drawn = shown.drawn.clone();
        s.answered = false;
        s.menu = false;
        s.kind_menu = false;
        s.tags = None;
        s.large = None;
        s.about = None;
        s.writing_hints = 0;
        s.writing = shown.drawn.writing.clone().map(|prompt| {
            let lib = hanstat_review::strokes::StrokeLibrary::bundled();
            crate::views::review::writing::WritingState::from_prompt(prompt, lib)
        });
        s.texts.clear();
        s.over = None;
        s.scroll.set_offset(gpui::Point::default());
        s.wants_keys = shown.drawn.expects.is_some();
        let drawn = shown.drawn.clone();
        s.card.update(cx, |v, cx| {
            v.set_look(look, cx);
            v.show(drawn, cx);
        });
        s.player.stop();
        if s.about_open {
            self.read_about(cx);
        }
        self.play_side(false, cx);
        self.watch_time(shown.turn, cx);
    }

    fn finish_study(&mut self, cx: &mut Context<Self>) {
        self.close_all_popups();
        let confetti_on = !self.reduce_motion
            && self
                .review
                .summary
                .as_ref()
                .is_none_or(|s| s.rules.confetti);
        let had_cards = self
            .review
            .study
            .as_ref()
            .is_some_and(|s| s.view.tally.cards > 0);
        if let Some(s) = self.review.study.as_mut() {
            s.player.stop();
            s.turn = 0;
            s.about_open = false;
            s.menu = false;
            s.writing = None;
            s.finish_seed = now_ms() as u64;
            s.confetti_started = (confetti_on && had_cards).then(std::time::Instant::now);
            self.comic_full_screen |= std::mem::take(&mut s.full_screen);
        }
        if confetti_on && had_cards {
            cx.spawn(async move |this, cx| {
                let start = std::time::Instant::now();
                while start.elapsed() < std::time::Duration::from_millis(1600) {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    let keep = this
                        .update(cx, |app, cx| {
                            cx.notify();
                            app.review.study.as_ref().is_some_and(|s| s.is_done())
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            })
            .detach();
        }
        self.sync_controller_polling(cx);
        self.refresh_review(cx);
        if let Some(desk) = &self.review.desk {
            desk.tend();
        }
    }

    pub fn show_answer(&mut self, cx: &mut Context<Self>) {
        self.close_all_popups();
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        if s.answered || s.shown().is_none() {
            return;
        }
        if let Some(w) = s.writing.as_ref()
            && w.is_standalone()
        {
            s.writing_hints = w.pad.hints_used;
            s.writing = None;
        }
        s.answered = true;
        s.wants_keys = false;
        s.over = None;
        s.scroll.set_offset(gpui::Point::default());
        s.card.update(cx, |v, cx| v.answer(cx));
        self.play_side(false, cx);
        cx.notify();
    }

    /// 1 Again to 4 Easy.
    pub fn answer_card(&mut self, rating: u8, cx: &mut Context<Self>) {
        self.on_card(cx, |s| {
            if s.answered {
                s.study.answer(rating);
            }
        });
    }

    pub(crate) fn on_card(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Studying)) {
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            f(s);
            self.study_news(cx);
        }
    }

    pub fn edit_studied(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.study.edit(draft));
    }

    pub fn convert_shown_card_type(
        &mut self,
        own: hanstat_review::own::Own,
        cx: &mut Context<Self>,
    ) {
        self.on_card(cx, |s| {
            s.kind_menu = false;
            s.study.convert_kind(own);
        });
        self.push_toast(
            format!(
                "Changed card type to {}. Ctrl+Z brings it back.",
                own.label()
            ),
            cx,
        );
    }

    pub fn pause_card(&mut self, until_tomorrow: bool, cx: &mut Context<Self>) {
        self.on_card(cx, |s| {
            if until_tomorrow {
                s.study.pause_until_tomorrow();
            } else {
                s.study.pause();
            }
        });
        let until = if until_tomorrow {
            " until tomorrow"
        } else {
            ""
        };
        self.push_toast(format!("Card paused{until}. Ctrl+Z brings it back."), cx);
    }

    pub fn delete_card(&mut self, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.study.delete());
        self.push_toast("Card deleted. Ctrl+Z brings it back.", cx);
    }

    pub fn flag_card(&mut self, flag: u8, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.study.flag(flag));
    }

    pub fn undo_study(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        let undone = s.study.undo();
        self.study_news(cx);
        if let Some(label) = undone {
            self.push_toast(format!("Undone: {}", label.to_lowercase()), cx);
        }
    }

    /// Tries again to save.
    pub fn save_study(&mut self) {
        if let Some(s) = &self.review.study {
            s.study.save();
        }
    }

    /// A card has come back after the end.
    pub fn go_on_studying(&mut self, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.study.go_on_later());
    }

    pub fn more_new_cards(&mut self, cx: &mut Context<Self>) {
        let (Some(summary), Some(desk)) = (self.review.summary.clone(), self.review.desk.clone())
        else {
            return;
        };
        let (day, n) = (summary.day, 10);
        cx.spawn(async move |this, cx| {
            let res =
                cx.background_executor()
                    .spawn(async move {
                        desk.write(move |s| s.quietly(|act| today::more_new(act, day, n)))
                    })
                    .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.refresh_review(cx);
                    app.study(What::All, cx);
                }
                Err(e) => app.push_toast(e.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn edit_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity().downgrade();
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        let tags = s.shown().map(|c| c.tags.join(" ")).unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("Tags, apart by spaces", None, cx).on_submit(
                move |tags, window, cx| {
                    let tags: Vec<String> = tags.split_whitespace().map(str::to_owned).collect();
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.focus_handle.focus(window);
                            app.on_card(cx, |s| {
                                s.tags = None;
                                s.study.tag(tags);
                            });
                        });
                    });
                },
            );
            input.set_value(tags);
            input
        });
        input.read(cx).focus(window);
        s.tags = Some(input);
        cx.notify();
    }

    pub fn toggle_about(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            s.about_open = !s.about_open;
            if s.about_open {
                self.read_about(cx);
            }
            cx.notify();
        }
    }

    fn read_about(&mut self, cx: &mut Context<Self>) {
        let (Some(desk), Some(s)) = (self.review.desk.clone(), self.review.study.as_ref()) else {
            return;
        };
        let Some((turn, card)) = s.shown().map(|c| (c.turn, c.card.id)) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = async move { desk.read(move |db| about::read(db, card, now_ms())) };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |app, cx| {
                let study = app.review.study.as_mut().filter(|s| s.turn == turn);
                if let Some(s) = study {
                    s.about = read.ok().flatten();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Where the word was found.
    pub fn open_card_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.review.study.as_ref().and_then(|s| s.shown()).cloned();
        let Some(shown) = shown else {
            return;
        };
        let Some(source) = shown.source.clone() else {
            self.push_toast("This card is not from a book", cx);
            return;
        };
        let word = shown.word.clone();
        self.open_card_source_peek(source, word, true, window, cx);
    }

    fn scroll_card(&mut self, by: f32, cx: &mut Context<Self>) {
        if let Some(s) = &self.review.study {
            let (at, max) = (s.scroll.offset(), s.scroll.max_offset().height);
            let y = (at.y - px(by)).clamp(-max, px(0.0));
            s.scroll.set_offset(gpui::point(at.x, y));
            cx.notify();
        }
    }

    pub fn toggle_study_full_screen(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(s) = self.review.study.as_mut() {
            s.full_screen = !window.is_fullscreen();
            window.toggle_fullscreen();
            cx.notify();
        }
    }

    // ---------------------------------------------------------- sounds

    /// The sounds of this side. `asked`: the user wants to hear them.
    pub fn play_side(&mut self, asked: bool, cx: &mut Context<Self>) {
        let by_itself = (self.review.summary.as_ref()).is_none_or(|s| s.rules.sound);
        let Some(s) = self.review.study.as_ref() else {
            return;
        };
        let Some(shown) = s.shown().filter(|_| asked || by_itself).cloned() else {
            return;
        };
        let drawn = &shown.drawn;
        let list = match s.answered {
            true => &drawn.play_answer,
            false => &drawn.play_question,
        };
        let mut clips: Vec<Clip> = list.iter().filter_map(|&n| self.clip(&shown, n)).collect();
        if clips.is_empty() && asked {
            // No recording: a voice reads the word on the answer side, or on
            // a standalone Writing card front (hearing the word never spoils characters).
            if (s.answered || drawn.writing.is_some())
                && let Some(word) = s
                    .card
                    .read(cx)
                    .spoken()
                    .or_else(|| (!shown.word.trim().is_empty()).then_some(shown.word.as_str()))
            {
                clips.push(self.voice(word, drawn.lang, drawn.traditional));
            } else {
                self.push_toast("This side has no sound", cx);
            }
        }
        self.play(clips, asked, cx);
    }

    fn play(&mut self, clips: Vec<Clip>, asked: bool, cx: &mut Context<Self>) {
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        if clips.is_empty() {
            return;
        }
        let (tx, failed) = async_channel::bounded(4);
        s.player.play(clips, move |e| {
            let _ = tx.try_send(e);
        });
        cx.spawn(async move |this, cx| {
            while let Ok(e) = failed.recv().await {
                // What plays by itself fails quietly: the card is still there.
                if asked {
                    let _ = this.update(cx, |app, cx| app.push_toast(e, cx));
                }
            }
        })
        .detach();
    }

    pub(crate) fn voice(&self, text: &str, lang: Option<Lang>, traditional: bool) -> Clip {
        let ctx = crate::tts_engine::CardAudioContext {
            book_id: String::new(),
            chapter_idx: 0,
            para_idx: 0,
            sentence_byte_range: None,
            chapter_paragraphs: vec![],
            traditional,
            lang: lang.unwrap_or(Lang::En),
            native: None,
            tts_config: self.tts.config.clone(),
        };
        Clip::Say(text.to_owned(), Box::new(ctx))
    }

    fn clip(&self, shown: &Shown, n: usize) -> Option<Clip> {
        let sound = shown.drawn.sounds.get(n).filter(|s| !s.video)?;
        if let Some(text) = &sound.say {
            let lang = sound.lang.as_deref().and_then(lang_of);
            let lang = lang.or(shown.drawn.lang);
            return Some(self.voice(text, lang, shown.drawn.traditional));
        }
        sound.file.clone().map(Clip::File)
    }

    fn card_event(&mut self, event: &CardEvent, cx: &mut Context<Self>) {
        match event {
            CardEvent::Play(n) => {
                let Some(shown) = self.review.study.as_ref().and_then(|s| s.shown().cloned())
                else {
                    return;
                };
                let Some(sound) = shown.drawn.sounds.get(*n) else {
                    return;
                };
                if sound.video {
                    match &sound.file {
                        Some(file) => cx.open_with_system(file),
                        None => self.push_toast("This video is missing", cx),
                    }
                    return;
                }
                match self.clip(&shown, *n) {
                    Some(clip) => self.play(vec![clip], true, cx),
                    None => self.push_toast("This sound is missing", cx),
                }
            }
            CardEvent::Link(to) => {
                if to.starts_with("https://") || to.starts_with("http://") {
                    cx.open_url(to);
                }
            }
            CardEvent::Enlarge(picture) => {
                if let Some(s) = self.review.study.as_mut() {
                    s.large = Some(Picture::clone(picture));
                    cx.notify();
                }
            }
            CardEvent::Typed => self.show_answer(cx),
            CardEvent::Over(over) => self.over_card(over, false, cx),
            CardEvent::SelectPart(part) => {
                self.review.typo_ui.selected_part = *part;
                self.review.typo_ui.font_menu_open = false;
                cx.notify();
            }
        }
    }

    // ------------------------------------------------ words on a card

    /// Words on the card can be looked up.
    pub fn card_text_shown(&self) -> bool {
        let study = self.review.study.as_ref();
        self.route == Route::Review && study.is_some_and(|s| s.shown().is_some())
    }

    pub fn card_source(&self) -> Option<PopupSource> {
        let shown = self.review.study.as_ref()?.shown()?;
        self.card_text_shown().then(|| PopupSource {
            id: "review".to_owned(),
            title: self.deck_name(shown.card.deck),
            lang: shown.drawn.lang.unwrap_or(Lang::Zh),
        })
    }

    pub fn card_text(&self, n: usize) -> Option<String> {
        let texts = &self.review.study.as_ref()?.texts;
        texts.get(n).map(ToString::to_string)
    }

    pub fn deck_name(&self, id: i64) -> String {
        let rows = self.review.summary.iter().flat_map(|s| &s.decks);
        rows.filter(|r| r.id == id)
            .map(|r| r.name.clone())
            .next()
            .unwrap_or_default()
    }

    fn over_card(&mut self, over: &Over, now: bool, cx: &mut Context<Self>) {
        self.note_pointer_on_text(over.at);
        let modifier = self.dict_engine.modifier;
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        s.over = Some(over.clone());
        if s.menu || s.large.is_some() || !(now || modifier.is_held(&over.keys)) {
            return;
        }
        let turn = s.turn as usize;
        let n = s.texts.iter().position(|t| *t == over.text);
        let n = n.unwrap_or_else(|| {
            s.texts.push(over.text.clone());
            s.texts.len() - 1
        });
        let (text, place, anchor) = (&over.text, over.place, over.anchor.clone());
        if now {
            self.trigger_reader_hover_lookup(turn, n, 0, over.byte, text, place, anchor, cx);
        } else {
            self.schedule_or_trigger_reader_hover_lookup(
                turn, n, 0, over.byte, text, place, anchor, cx,
            );
        }
    }

    /// The key for lookups was pressed with the pointer on a card.
    pub fn card_lookup(&mut self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.card_text_shown() {
            return false;
        }
        let over = self.review.study.as_ref().and_then(|s| s.over.clone());
        if let Some(over) = over.filter(|o| o.at == at) {
            self.over_card(&over, true, cx);
        }
        true
    }

    /// Before drawing: the card knows its width, and which word is marked.
    pub fn prepare_card(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let marked = self.active_lookup.as_ref().and_then(|l| {
            let text = self.review.study.as_ref()?.texts.get(l.para_idx)?.clone();
            Some((text, l.highlight_byte_ranges.clone()))
        });
        let look = self.review.study.as_ref().and_then(|s| {
            let shown = s.shown()?;
            let interactive = self
                .review
                .typo_ui
                .study_open
                .then_some(self.review.typo_ui.selected_part);
            let deck_scope = self.review.typo_ui.deck_scope == Some(shown.card.deck);
            Some(self.card_look_for(
                shown.drawn.lang,
                shown.drawn.traditional,
                Some(shown.card.deck),
                interactive,
                deck_scope,
            ))
        });
        let Some(s) = self.review.study.as_mut() else {
            return;
        };
        let keys = std::mem::take(&mut s.wants_keys);
        s.card.update(cx, |v, cx| {
            if let Some(look) = look {
                v.set_look(look, cx);
            }
            v.set_width(width, cx);
            v.mark(marked, cx);
            if keys {
                v.input().read(cx).focus(window);
            }
        });
    }

    /// The user types an answer or tags: letters are not shortcuts.
    pub fn review_typing(&self, cx: &gpui::App) -> bool {
        let tags = (self.review.study.as_ref()).is_some_and(|s| s.tags.is_some());
        self.review.rename.is_some() || tags || self.review_answering(cx)
    }

    /// The answer of the card is being typed.
    pub fn review_answering(&self, cx: &gpui::App) -> bool {
        (self.review.study.as_ref()).is_some_and(|s| s.tags.is_none() && s.card.read(cx).typing())
    }

    pub fn field(
        &self,
        input: &Entity<TextInput>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = self.theme();
        gpui::div()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .min_w(px(180.0))
            .child(text_input(input, &th, window, cx))
            .into_any_element()
    }

    // ------------------------------------------------------------ keys

    /// Escape: closes the last thing that opened, then the round.
    pub fn review_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app_keys = !self.focus_handle.is_focused(window);
        if let Some(s) = self.review.study.as_mut() {
            if self.review.typo_ui.study_open {
                if self.review.typo_ui.font_menu_open {
                    self.review.typo_ui.font_menu_open = false;
                } else {
                    self.review.typo_ui.study_open = false;
                }
            } else if s.view.leech.is_some() {
                self.leech_seen(cx);
            } else if s.writing.as_ref().is_some_and(|w| !w.is_standalone()) {
                s.writing = None;
            } else if s.large.take().is_some() || s.tags.take().is_some() {
            } else if s.menu || s.about_open {
                s.about_open &= s.menu;
                s.menu = false;
                s.kind_menu = false;
            } else {
                self.leave_study(cx);
            }
        } else if self.review.browse.popover.take().is_some()
            || self.review.stats.popover.take().is_some()
            || self.review.menu.take().is_some()
            || self.review.rename.take().is_some()
        {
        } else {
            self.review.day = None;
        }
        if app_keys {
            self.focus_handle.focus(window);
        }
        cx.notify();
    }

    /// `true` when the key did something here.
    pub fn review_key(
        &mut self,
        combo: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pressed = |id: &str| {
            let keys = self.shortcut_combo(id);
            !keys.is_empty() && keys.eq_ignore_ascii_case(combo)
        };
        let undo = pressed("review-undo");
        let Some(s) = self.review.study.as_ref() else {
            if undo {
                self.undo_review(cx);
            } else if self.review.page == Page::Today
                && self.review.day.is_none()
                && self.review.menu.is_none()
                && (key == "enter" || pressed("review-answer"))
                && self.review_waiting() > 0
            {
                self.study(What::All, cx);
            } else {
                return false;
            }
            return true;
        };
        if undo {
            self.undo_study(cx);
            return true;
        }
        // Don't let study shortcuts grade/edit/pause cards behind the Leech
        // sheet or enlarged picture overlay.
        if s.view.leech.is_some() || s.large.is_some() {
            return false;
        }
        if s.is_done() {
            if key == "enter" || pressed("review-answer") {
                self.leave_study(cx);
                return true;
            }
            return false;
        }
        let answered = s.answered;
        let four = self.four_answers();
        let forward = key == "enter" || pressed("review-answer");
        if forward && !answered {
            self.show_answer(cx);
        } else if answered && pressed("review-again") {
            self.answer_card(1, cx);
        } else if answered && four && pressed("review-hard") {
            self.answer_card(2, cx);
        } else if answered && (forward || four && pressed("review-good")) {
            self.answer_card(3, cx);
        } else if answered && four && pressed("review-easy") {
            self.answer_card(4, cx);
        } else if pressed("review-audio") {
            self.play_side(true, cx);
        } else if pressed("review-pause") {
            self.pause_card(false, cx);
        } else if pressed("review-book") {
            self.open_card_book(window, cx);
        } else if pressed("review-edit") {
            self.edit_shown_card(cx);
        } else if matches!(key, "up" | "down" | "pageup" | "pagedown") {
            let far = f32::from(window.viewport_size().height) * 0.7;
            let by = if key.starts_with("page") { far } else { 60.0 };
            let up = key.ends_with("up");
            self.scroll_card(if up { -by } else { by }, cx);
        } else if self.active_lookup.is_some() && pressed("mark-known") {
            self.toggle_popup_word_known(cx);
        } else if key == "f11" || pressed("focus-mode") {
            self.toggle_study_full_screen(window, cx);
        } else if combo.eq_ignore_ascii_case("ctrl+=")
            || combo.eq_ignore_ascii_case("ctrl++")
            || combo.eq_ignore_ascii_case("cmd+=")
            || combo.eq_ignore_ascii_case("cmd++")
        {
            self.adjust_study_zoom(0.1, cx);
        } else if combo.eq_ignore_ascii_case("ctrl+-") || combo.eq_ignore_ascii_case("cmd+-") {
            self.adjust_study_zoom(-0.1, cx);
        } else if combo.eq_ignore_ascii_case("ctrl+0") || combo.eq_ignore_ascii_case("cmd+0") {
            self.adjust_study_zoom(0.0, cx);
        } else {
            return false;
        }
        true
    }

    /// Whether Hard and Easy are there too.
    pub fn four_answers(&self) -> bool {
        self.review.summary.as_ref().is_some_and(|s| s.rules.four)
    }

    // --------------------------------------------------- M11: writing pad

    pub fn toggle_writing_pad(&mut self, cx: &mut Context<Self>) {
        // Never hide the built-in pad on a standalone Writing card front.
        if self
            .review
            .study
            .as_ref()
            .is_some_and(|s| !s.answered && s.shown().is_some_and(|sh| sh.drawn.writing.is_some()))
        {
            if let Some(s) = self.review.study.as_mut() {
                s.menu = false;
            }
            cx.notify();
            return;
        }
        let already_open = self
            .review
            .study
            .as_ref()
            .is_some_and(|s| s.writing.is_some());
        if already_open {
            if let Some(s) = self.review.study.as_mut() {
                s.writing = None;
                s.menu = false;
            }
            cx.notify();
            return;
        }
        let Some(shown) = self.review.study.as_ref().and_then(|s| s.shown()).cloned() else {
            return;
        };
        let lib = hanstat_review::strokes::StrokeLibrary::bundled();
        let prefer_ja = shown.lang == Some(Lang::Ja) || shown.drawn.lang == Some(Lang::Ja);
        let (prompt, reading) = extract_writing_prompt(&shown.drawn, &shown.word);
        let state = crate::views::review::writing::WritingState::new(
            &shown.word,
            prompt,
            reading,
            prefer_ja,
            lib,
        );
        if let Some(s) = self.review.study.as_mut() {
            s.menu = false;
            s.writing = Some(state);
        }
        cx.notify();
    }

    pub fn open_writing_pad_for_leech(&mut self, cx: &mut Context<Self>) {
        let leech_word = self
            .review
            .study
            .as_ref()
            .and_then(|s| s.view.leech.as_ref())
            .map(|l| l.word.clone())
            .unwrap_or_default();
        self.leech_seen(cx);
        let shown = self.review.study.as_ref().and_then(|s| s.shown()).cloned();
        let lib = hanstat_review::strokes::StrokeLibrary::bundled();
        let word = if !leech_word.is_empty() {
            leech_word
        } else {
            shown.as_ref().map(|s| s.word.clone()).unwrap_or_default()
        };
        let prefer_ja = shown
            .as_ref()
            .is_some_and(|s| s.lang == Some(Lang::Ja) || s.drawn.lang == Some(Lang::Ja));
        let (prompt, reading) = shown
            .as_ref()
            .map(|s| extract_writing_prompt(&s.drawn, &word))
            .unwrap_or_else(|| (word.clone(), String::new()));
        let state = crate::views::review::writing::WritingState::new(
            &word, prompt, reading, prefer_ja, lib,
        );
        if let Some(s) = self.review.study.as_mut() {
            s.writing = Some(state);
        }
        cx.notify();
    }

    pub fn select_writing_char(&mut self, idx: usize, cx: &mut Context<Self>) {
        let lib = hanstat_review::strokes::StrokeLibrary::bundled();
        if let Some(w) = self.review.study.as_mut().and_then(|s| s.writing.as_mut()) {
            let ja = w.prefer_ja;
            w.pad.select_char(idx, lib, ja);
            w.active_stroke.clear();
            w.drawing = false;
            cx.notify();
        }
    }

    pub fn finish_writing_stroke(&mut self, cx: &mut Context<Self>) {
        let snap = self
            .review
            .summary
            .as_ref()
            .is_none_or(|s| s.rules.snap_strokes);
        let (turn, advance) = {
            let Some(s) = self.review.study.as_mut() else {
                return;
            };
            let turn = s.turn;
            let Some(w) = s.writing.as_mut() else {
                return;
            };
            if !w.drawing {
                return;
            }
            let prev_idx = w.pad.index;
            w.finish_stroke(snap);
            let next = if w.is_standalone() && w.pad.is_complete() {
                w.pad.next_incomplete().map(|next_idx| (prev_idx, next_idx))
            } else {
                None
            };
            (turn, next)
        };
        cx.notify();
        if let Some((from_idx, next_idx)) = advance {
            if self.reduce_motion {
                self.select_writing_char(next_idx, cx);
            } else {
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(450))
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        let same = app.review.study.as_ref().is_some_and(|s| {
                            s.turn == turn
                                && !s.answered
                                && s.writing
                                    .as_ref()
                                    .is_some_and(|w| w.pad.index == from_idx && w.pad.is_complete())
                        });
                        if same {
                            app.select_writing_char(next_idx, cx);
                        }
                    });
                })
                .detach();
            }
        }
    }

    pub fn play_writing_sound(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(shown) = self.review.study.as_ref().and_then(|s| s.shown().cloned()) else {
            return;
        };
        if let Some(clip) = self.clip(&shown, idx) {
            self.play(vec![clip], true, cx);
        }
    }

    // --------------------------------------------------- M11: controller

    /// Starts or stops `gilrs` polling per Rule 1 (ONLY active when Review is ON
    /// and either studying or viewing "Controller and keys").
    pub fn sync_controller_polling(&mut self, cx: &mut Context<Self>) {
        let should_poll = self.store.settings.review
            && (self.review.controls_open || self.review.study.is_some());
        if !should_poll {
            if let Some(handle) = self.review.controller.take() {
                handle.stop();
            }
            self.review.controller_last = None;
            return;
        }
        if self.review.controller.is_some() {
            return;
        }
        let handle = crate::review_controller::ControllerHandle::start();
        let rx = handle.rx.clone();
        self.review.controller = Some(handle);
        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let alive = this
                    .update(cx, |app, cx| {
                        match ev {
                            crate::review_controller::ControllerEvent::Connected(name) => {
                                app.review.controller_name = name;
                                cx.notify();
                            }
                            crate::review_controller::ControllerEvent::Pressed(btn) => {
                                app.handle_controller_button(btn, cx);
                            }
                        }
                        app.review.controller.is_some()
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn open_review_controls(&mut self, cx: &mut Context<Self>) {
        self.review.controls_open = true;
        self.review.controls_listen = None;
        self.sync_controller_polling(cx);
        cx.notify();
    }

    pub fn close_review_controls(&mut self, cx: &mut Context<Self>) {
        self.review.controls_open = false;
        self.review.controls_listen = None;
        self.sync_controller_polling(cx);
        cx.notify();
    }

    fn handle_controller_button(
        &mut self,
        btn: hanstat_review::controls::PadButton,
        cx: &mut Context<Self>,
    ) {
        use hanstat_review::controls::Action;
        self.review.controller_last = Some((btn, std::time::Instant::now()));

        if self.review.controls_open {
            if let Some(action) = self.review.controls_listen.take() {
                self.change_rules(move |r| r.controller.bind(action, btn), cx);
                self.push_toast(format!("{} bound to {}", action.label(), btn.label()), cx);
            }
            cx.notify();
            return;
        }

        if self.route != Route::Review || self.active_modal.is_some() {
            return;
        }
        let Some(s) = self.review.study.as_ref() else {
            return;
        };
        if s.view.leech.is_some() || s.large.is_some() {
            return;
        }
        if s.is_done() {
            if btn == hanstat_review::controls::PadButton::A {
                self.leave_study(cx);
            }
            return;
        }
        let answered = s.answered;
        let rules = self
            .review
            .summary
            .as_ref()
            .map(|sum| sum.rules.clone())
            .unwrap_or_default();
        let Some(action) = rules.controller.resolve(btn, answered, rules.four) else {
            return;
        };
        match action {
            Action::ShowOrGood => {
                if answered {
                    self.answer_card(3, cx);
                } else {
                    self.show_answer(cx);
                }
            }
            Action::Again => self.answer_card(1, cx),
            Action::Hard => self.answer_card(2, cx),
            Action::Good => self.answer_card(3, cx),
            Action::Easy => self.answer_card(4, cx),
            Action::Undo => self.undo_study(cx),
            Action::PlayAudio => self.play_side(true, cx),
            Action::OpenInBook => {
                self.review.pending_open_book = true;
                cx.notify();
            }
            Action::EditCard => self.edit_shown_card(cx),
            Action::PauseCard => self.pause_card(false, cx),
            Action::LookupWord => {
                if !answered {
                    self.push_toast("Show the answer first to look up words", cx);
                } else if let Some(over) = self.review.study.as_ref().and_then(|s| s.over.clone()) {
                    self.over_card(&over, true, cx);
                } else {
                    self.push_toast("Move the pointer over a word to look it up", cx);
                }
            }
        }
    }
}

/// Extracts a concise meaning & reading prompt for the writing pad header so the
/// user sees what to write without spoiling the character.
fn extract_writing_prompt(drawn: &hanstat_review::card::Drawn, word: &str) -> (String, String) {
    use hanstat_review::card::{Block, Style};
    let mut meaning = String::new();
    let mut reading = String::new();
    for block in drawn.question.iter().chain(&drawn.answer) {
        match block {
            Block::Word {
                reading: rd, lines, ..
            } if reading.is_empty() => {
                let r: String = rd.iter().map(|t| t.text.as_str()).collect();
                if !r.trim().is_empty() {
                    reading = r.trim().to_owned();
                } else {
                    let ruby: String = lines
                        .iter()
                        .flat_map(|l| l.spans.iter())
                        .filter_map(|sp| sp.ruby.as_deref())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !ruby.trim().is_empty() {
                        reading = ruby.trim().to_owned();
                    }
                }
            }
            Block::Text { style, lines } => {
                let txt: String = lines
                    .iter()
                    .map(|l| {
                        l.spans
                            .iter()
                            .map(|sp| sp.text.as_str())
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let txt = txt.trim();
                if txt.is_empty() || txt == word {
                    continue;
                }
                if matches!(style, Style::Lead | Style::Body) && meaning.is_empty() {
                    meaning = txt.chars().take(80).collect();
                }
            }
            _ => {}
        }
    }
    (meaning, reading)
}

/// From a voice's language in a deck, such as `ja_JP`.
fn lang_of(tag: &str) -> Option<Lang> {
    let tag = tag.split(['_', '-']).next()?;
    Lang::from_code(&tag.to_ascii_lowercase())
}

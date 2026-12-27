//! State and background work for M8 screens: Cards list, Statistics, Choose
//! cards, After a break (catch up), and Leeches.

use crate::app::{ActiveModal, Route, YeduApp};
use crate::review_tab::Page;
use crate::text_input::TextInput;
use crate::views::review::art::Art;
use crate::views::review::card::{CardEvent, CardView};
use gpui::{AppContext, Context, Entity, Subscription, UniformListScrollHandle, Window};
use hanstat_reading_core::lang::Lang;
use hanstat_review::browse::{Change, Filter, Found, Look, Offered, Row, Sort, State};
use hanstat_review::catchup::{Offer, Way};
use hanstat_review::choose::Choices;
use hanstat_review::statistics::{Prediction, Scope, Statistics};
use hanstat_review::study::What;
use hanstat_review::today;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

// ------------------------------------------------------------ Cards page

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardsPopover {
    Filter,
    Sort,
    Move,
    Tag,
    Flag,
    Kind,
    CardMenu,
    LookKind,
    ConfirmDelete,
    ConfirmReset,
    ConfirmLookDelete,
    ConfirmLookReset,
}

#[derive(Default)]
pub struct CardsState {
    pub filter: Filter,
    pub found: Found,
    pub offered: Offered,
    pub loaded: bool,
    pub loading: bool,
    pub problem: Option<String>,
    find_turn: u64,
    pub rows: HashMap<i64, Row>,
    fetching: HashSet<i64>,
    pub selected: HashSet<i64>,
    pub last_clicked: Option<usize>,
    pub look_id: Option<i64>,
    pub look: Option<Look>,
    pub look_card: Option<Entity<CardView>>,
    pub look_art: Option<Entity<Art>>,
    _look_sub: Option<Subscription>,
    look_turn: u64,
    pub search: Option<Entity<TextInput>>,
    pub tag_input: Option<Entity<TextInput>>,
    pub popover: Option<CardsPopover>,
    pub list_scroll: UniformListScrollHandle,
}

impl CardsState {
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.last_clicked = None;
        if matches!(
            self.popover,
            Some(
                CardsPopover::Move
                    | CardsPopover::Tag
                    | CardsPopover::Flag
                    | CardsPopover::Kind
                    | CardsPopover::ConfirmDelete
                    | CardsPopover::ConfirmReset
            )
        ) {
            self.popover = None;
        }
    }
}

// ------------------------------------------------------- Statistics page

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsPopover {
    Deck,
    Lang,
}

#[derive(Default)]
pub struct StatsTables {
    pub activity: bool,
    pub coming: bool,
    pub characters: bool,
    pub hours: bool,
    pub prediction: bool,
}

#[derive(Default)]
pub struct StatsState {
    pub scope: Scope,
    pub stats: Option<Arc<Statistics>>,
    pub prediction: Option<Arc<Prediction>>,
    pub offered_langs: Vec<Lang>,
    pub loading: bool,
    pub pred_loading: bool,
    pub problem: Option<String>,
    turn: u64,
    pub popover: Option<StatsPopover>,
    pub tables: StatsTables,
    pub show_all_chars: bool,
}

// ---------------------------------------------------------- Choose cards

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoosePick {
    Forgotten,
    Book,
    Ahead,
    MoreNew,
    CardsPage,
}

pub struct ChooseState {
    pub choices: Option<Choices>,
    pub loading: bool,
    pub problem: Option<String>,
    pub pick: ChoosePick,
    pub book_idx: usize,
    pub more_new: u32,
    pub count_answers: bool,
    pub book_menu: bool,
}

impl ChooseState {
    fn new() -> Self {
        Self {
            choices: None,
            loading: true,
            problem: None,
            pick: ChoosePick::Forgotten,
            book_idx: 0,
            more_new: 10,
            count_answers: true,
            book_menu: false,
        }
    }

    pub fn effective_count_answers(&self) -> bool {
        self.pick == ChoosePick::MoreNew || self.count_answers
    }
}

// -------------------------------------------------------------- Catch up

pub struct CatchUpState {
    pub offer: Offer,
    pub way: Way,
}

impl YeduApp {
    // -------------------------------------------------------- Cards page

    pub fn ensure_cards_search(&mut self, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some(input) = self.review.browse.search.clone() {
            return input;
        }
        let app = cx.entity().downgrade();
        let input = cx.new(|cx| {
            TextInput::new("Word, meaning, tag or book", None, cx).on_change(move |text, _, cx| {
                let text = text.to_owned();
                let _ = app.update(cx, |app, cx| {
                    if app.review.browse.filter.text != text {
                        app.review.browse.filter.text = text;
                        app.refresh_cards(cx);
                    }
                });
            })
        });
        self.review.browse.search = Some(input.clone());
        input
    }

    pub fn open_cards_page(&mut self, cx: &mut Context<Self>) {
        self.review.page = Page::Cards;
        self.review.day = None;
        self.review.menu = None;
        self.ensure_cards_search(cx);
        self.refresh_cards(cx);
        cx.notify();
    }

    /// Matching book ids for the typed search text (titles live in `self.store.books`).
    fn matching_book_ids(&self, text: &str) -> Vec<String> {
        let q = text.trim().to_lowercase();
        if q.is_empty() {
            return vec![];
        }
        self.store
            .books
            .iter()
            .filter(|b| b.title.to_lowercase().contains(&q))
            .map(|b| b.id.clone())
            .collect()
    }

    pub fn book_title_for(&self, id: &str) -> String {
        self.store
            .books
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.title.clone())
            .unwrap_or_else(|| "Book".to_owned())
    }

    pub fn refresh_cards(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let mut filter = self.review.browse.filter.clone();
        filter.titles = self.matching_book_ids(&filter.text);
        self.review.browse.find_turn += 1;
        let turn = self.review.browse.find_turn;
        self.review.browse.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let of = desk.clone();
            let work = cx.background_executor().spawn(async move {
                let found = of.find(filter)?;
                let offered = of.offered()?;
                let first: Vec<i64> = found.cards.iter().take(60).copied().collect();
                let initial_rows = if first.is_empty() {
                    vec![]
                } else {
                    of.rows(first)?
                };
                Ok::<_, hanstat_review::Error>((found, offered, initial_rows))
            });
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if app.review.browse.find_turn != turn {
                    return;
                }
                let b = &mut app.review.browse;
                b.loading = false;
                b.loaded = true;
                match result {
                    Ok((found, offered, initial_rows)) => {
                        b.problem = None;
                        b.rows.clear();
                        b.fetching.clear();
                        for r in initial_rows {
                            b.rows.insert(r.brief.card, r);
                        }
                        let valid: HashSet<i64> = found.cards.iter().copied().collect();
                        b.selected.retain(|id| valid.contains(id));
                        if b.look_id.is_none_or(|id| !valid.contains(&id)) {
                            b.look_id = found.cards.first().copied();
                        }
                        b.found = found;
                        b.offered = offered;
                        if let Some(id) = b.look_id {
                            app.load_look_card(id, cx);
                        } else {
                            b.look = None;
                        }
                    }
                    Err(e) => {
                        b.problem = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Loads visible rows that aren't cached yet.
    pub fn fetch_card_rows(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let b = &mut self.review.browse;
        let missing: Vec<i64> = ids
            .into_iter()
            .filter(|id| !b.rows.contains_key(id) && !b.fetching.contains(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        for &id in &missing {
            b.fetching.insert(id);
        }
        let turn = b.find_turn;
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move { desk.rows(missing) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.review.browse.find_turn != turn {
                    return;
                }
                if let Ok(rows) = fetched {
                    for r in rows {
                        app.review.browse.fetching.remove(&r.brief.card);
                        app.review.browse.rows.insert(r.brief.card, r);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn select_look_card(&mut self, id: i64, cx: &mut Context<Self>) {
        self.review.browse.look_id = Some(id);
        self.review.browse.popover = None;
        self.load_look_card(id, cx);
        cx.notify();
    }

    pub fn load_look_card(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        self.review.browse.look_turn += 1;
        let turn = self.review.browse.look_turn;
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { desk.look(id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.review.browse.look_turn != turn {
                    return;
                }
                match read {
                    Ok(Some(look)) => {
                        let card_look = app.card_look_for(
                            look.drawn.lang,
                            look.drawn.traditional,
                            Some(look.card.deck),
                            None,
                            false,
                        );
                        let drawn = look.drawn.clone();
                        let b = &mut app.review.browse;
                        let art = b
                            .look_art
                            .get_or_insert_with(|| cx.new(|_| Art::default()))
                            .clone();
                        let view = match b.look_card.clone() {
                            Some(v) => v,
                            None => {
                                let v = cx.new(|cx| CardView::new(card_look.clone(), art, cx));
                                let sub = cx.subscribe(&v, |app, _, ev, cx| {
                                    if let CardEvent::Link(to) = ev
                                        && (to.starts_with("https://") || to.starts_with("http://"))
                                    {
                                        cx.open_url(to);
                                    }
                                    if let CardEvent::Play(n) = ev {
                                        app.play_look_sound(*n, cx);
                                    }
                                });
                                b._look_sub = Some(sub);
                                b.look_card = Some(v.clone());
                                v
                            }
                        };
                        view.update(cx, |v, cx| {
                            v.set_look(card_look, cx);
                            v.show(drawn, cx);
                            v.answer(cx);
                        });
                        b.look = Some(look);
                    }
                    Ok(None) => {
                        app.review.browse.look = None;
                    }
                    Err(e) => app.push_toast(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play_look_sound(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(look) = self.review.browse.look.as_ref() else {
            return;
        };
        let Some(sound) = look.drawn.sounds.get(n) else {
            return;
        };
        if sound.video {
            if let Some(file) = &sound.file {
                cx.open_with_system(file);
            } else {
                self.push_toast("This video is missing", cx);
            }
            return;
        }
        if let Some(say) = &sound.say {
            let lang = sound
                .lang
                .as_deref()
                .and_then(|s| s.get(..2))
                .and_then(|s| Lang::from_code(&s.to_ascii_lowercase()))
                .or(look.drawn.lang);
            let clip = self.voice(say, lang, look.drawn.traditional);
            let player = &mut self.review.preview_player;
            player.play(vec![clip], |_| {});
        } else if let Some(file) = &sound.file {
            let player = &mut self.review.preview_player;
            player.play(vec![crate::review_sound::Clip::File(file.clone())], |_| {});
        } else {
            self.push_toast("This sound is missing", cx);
        }
    }

    pub fn set_cards_deck(&mut self, deck: Option<i64>, cx: &mut Context<Self>) {
        self.review.browse.filter.deck = deck;
        self.review.browse.popover = None;
        self.refresh_cards(cx);
    }

    pub fn toggle_cards_state(&mut self, state: State, cx: &mut Context<Self>) {
        let cur = &mut self.review.browse.filter.state;
        *cur = if *cur == Some(state) {
            None
        } else {
            Some(state)
        };
        self.review.browse.popover = None;
        self.refresh_cards(cx);
    }

    pub fn set_cards_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.review.browse.filter.sort = sort;
        self.review.browse.popover = None;
        self.refresh_cards(cx);
    }

    pub fn clear_cards_filters(&mut self, cx: &mut Context<Self>) {
        let sort = self.review.browse.filter.sort;
        self.review.browse.filter = Filter {
            sort,
            ..Filter::default()
        };
        if let Some(search) = &self.review.browse.search {
            search.update(cx, |i, cx| {
                i.set_value(String::new());
                cx.notify();
            });
        }
        self.review.browse.popover = None;
        self.refresh_cards(cx);
    }

    pub fn toggle_card_selected(
        &mut self,
        index: usize,
        id: i64,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let b = &mut self.review.browse;
        if shift && let Some(prev) = b.last_clicked {
            let (lo, hi) = (prev.min(index), prev.max(index));
            for &cid in b.found.cards.get(lo..=hi).unwrap_or(&[]) {
                b.selected.insert(cid);
            }
        } else if !b.selected.remove(&id) {
            b.selected.insert(id);
        }
        b.last_clicked = Some(index);
        cx.notify();
    }

    pub fn toggle_select_all_cards(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.review.browse;
        if b.selected.len() == b.found.cards.len() && !b.found.cards.is_empty() {
            b.clear_selection();
        } else {
            b.selected = b.found.cards.iter().copied().collect();
        }
        cx.notify();
    }

    pub fn open_bulk_tag_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity().downgrade();
        let input = cx.new(|cx| {
            TextInput::new("Tags, apart by spaces", None, cx).on_submit(move |tags, window, cx| {
                let tags = tags.trim().to_owned();
                let app = app.clone();
                window.defer(cx, move |window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.focus_handle.focus(window);
                        if !tags.is_empty() {
                            let ids: Vec<i64> =
                                app.review.browse.selected.iter().copied().collect();
                            app.apply_cards_change(ids, Change::AddTags(tags), cx);
                        }
                        app.review.browse.popover = None;
                        cx.notify();
                    });
                });
            })
        });
        input.read(cx).focus(window);
        self.review.browse.tag_input = Some(input);
        self.review.browse.popover = Some(CardsPopover::Tag);
        cx.notify();
    }

    pub fn apply_cards_change(&mut self, cards: Vec<i64>, change: Change, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        if cards.is_empty() {
            return;
        }
        let label = change.label(cards.len());
        self.review.browse.popover = None;
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { desk.change(cards, change) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match done {
                    Ok(()) => app.push_toast(format!("{label}. Ctrl+Z brings it back."), cx),
                    Err(e) => app.push_toast(e.to_string(), cx),
                }
                app.card_words_changed(cx);
                app.refresh_review(cx);
                app.refresh_cards(cx);
                app.refresh_review_knowledge(cx);
                app.sync_review_progress(cx);
            });
        })
        .detach();
    }

    pub fn open_look_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self
            .review
            .browse
            .look
            .as_ref()
            .and_then(|l| l.source.clone())
        else {
            return;
        };
        if !self.store.books.iter().any(|b| b.id == source.book) {
            self.push_toast("This book is not in your Library", cx);
            return;
        }
        self.open_saved_entry(
            source.book,
            source.chapter as usize,
            source.offset as u32,
            window,
            cx,
        );
    }

    // --------------------------------------------------- Statistics page

    pub fn open_stats_page(&mut self, cx: &mut Context<Self>) {
        self.review.page = Page::Statistics;
        self.review.day = None;
        self.review.menu = None;
        self.refresh_stats(cx);
        cx.notify();
    }

    pub fn set_stats_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.review.stats.scope = scope;
        self.review.stats.popover = None;
        self.refresh_stats(cx);
    }

    pub fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let scope = self.review.stats.scope;
        self.review.stats.turn += 1;
        let turn = self.review.stats.turn;
        self.review.stats.loading = true;
        self.review.stats.pred_loading = true;
        self.review.stats.prediction = None;
        cx.notify();

        let desk_stats = desk.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let stats = desk_stats.statistics(scope)?;
                    let langs = desk_stats.offered()?.langs;
                    Ok::<_, hanstat_review::Error>((stats, langs))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.review.stats.turn != turn {
                    return;
                }
                app.review.stats.loading = false;
                match res {
                    Ok((stats, langs)) => {
                        app.review.stats.problem = None;
                        app.review.stats.stats = Some(Arc::new(stats));
                        app.review.stats.offered_langs = langs;
                    }
                    Err(e) => app.review.stats.problem = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();

        // Prediction runs separately so the rest of Statistics appears fast.
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { desk.prediction(scope) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.review.stats.turn != turn {
                    return;
                }
                app.review.stats.pred_loading = false;
                if let Ok(pred) = res {
                    app.review.stats.prediction = Some(Arc::new(pred));
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------ Choose cards

    pub fn open_choose_cards(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        if self.active_modal.is_some() {
            return;
        }
        self.review.menu = None;
        self.review.choose = Some(ChooseState::new());
        self.push_modal(ActiveModal::ReviewChoose);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { desk.choices() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(state) = app.review.choose.as_mut() else {
                    return;
                };
                state.loading = false;
                match res {
                    Ok(c) => {
                        // Pick the first non-empty option by default.
                        state.pick = if !c.forgotten.is_empty() {
                            ChoosePick::Forgotten
                        } else if !c.books.is_empty() {
                            ChoosePick::Book
                        } else if !c.ahead.is_empty() {
                            ChoosePick::Ahead
                        } else if c.new_left > 0 {
                            ChoosePick::MoreNew
                        } else {
                            ChoosePick::CardsPage
                        };
                        state.more_new = 10.min(c.new_left.max(1));
                        state.choices = Some(c);
                    }
                    Err(e) => state.problem = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn close_choose_cards(&mut self, cx: &mut Context<Self>) {
        self.review.choose = None;
        self.close_active_modal(None, cx);
    }

    pub fn start_choose_cards(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.review.choose.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        let count = state.effective_count_answers();
        let Some(choices) = state.choices else {
            return;
        };
        let make = move |ids: Vec<i64>| {
            if count {
                What::Cards(ids)
            } else {
                What::Practice(ids)
            }
        };
        match state.pick {
            ChoosePick::Forgotten => {
                if !choices.forgotten.is_empty() {
                    self.study(make(choices.forgotten), cx);
                }
            }
            ChoosePick::Book => {
                let Some((book_id, _)) = choices.books.get(state.book_idx).cloned() else {
                    return;
                };
                let Some(desk) = self.review.desk.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let ids = cx
                        .background_executor()
                        .spawn(async move { desk.of_book(book_id) })
                        .await;
                    let _ = this.update(cx, |app, cx| match ids {
                        Ok(ids) if !ids.is_empty() => app.study(make(ids), cx),
                        Ok(_) => app.push_toast("No cards from that book", cx),
                        Err(e) => app.push_toast(e.to_string(), cx),
                    });
                })
                .detach();
            }
            ChoosePick::Ahead => {
                if !choices.ahead.is_empty() {
                    if count {
                        self.study(What::Ahead, cx);
                    } else {
                        self.study(What::Practice(choices.ahead), cx);
                    }
                }
            }
            ChoosePick::MoreNew => {
                let n = state.more_new.min(choices.new_left);
                if n == 0 {
                    return;
                }
                let day = choices.day;
                if let Some(desk) = self.review.desk.clone() {
                    cx.spawn(async move |this, cx| {
                        let res = cx
                            .background_executor()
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
            }
            ChoosePick::CardsPage => {
                let ids = if !self.review.browse.selected.is_empty() {
                    self.review
                        .browse
                        .found
                        .cards
                        .iter()
                        .copied()
                        .filter(|id| self.review.browse.selected.contains(id))
                        .collect()
                } else if self.review.browse.filter.is_set() {
                    self.review.browse.found.cards.clone()
                } else {
                    vec![]
                };
                if !ids.is_empty() {
                    self.study(make(ids), cx);
                } else {
                    self.open_cards_page(cx);
                    self.push_toast("Filter or select cards, then press Study", cx);
                }
            }
        }
    }

    // ---------------------------------------------------------- Catch up

    pub fn maybe_offer_catch_up(&mut self, cx: &mut Context<Self>) {
        if self.route != Route::Review
            || self.active_modal.is_some()
            || self.review.study.is_some()
            || self.review.catch_up_shown
        {
            return;
        }
        let Some(offer) = self.review.summary.as_ref().and_then(|s| s.catch_up) else {
            return;
        };
        self.review.catch_up_shown = true;
        self.review.catch_up = Some(CatchUpState {
            offer,
            way: Way::Spread,
        });
        self.push_modal(ActiveModal::ReviewCatchUp);
        cx.notify();
    }

    pub fn dismiss_catch_up(&mut self, cx: &mut Context<Self>) {
        self.review.catch_up = None;
        if self.active_modal == Some(ActiveModal::ReviewCatchUp) {
            self.close_active_modal(None, cx);
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { desk.not_now() })
                .await;
            let _ = this.update(cx, |app, cx| app.refresh_review(cx));
        })
        .detach();
    }

    pub fn confirm_catch_up(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.review.catch_up.take() else {
            return;
        };
        if self.active_modal == Some(ActiveModal::ReviewCatchUp) {
            self.close_active_modal(None, cx);
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let way = state.way;
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { desk.catch_up(way) })
                .await;
            let _ = this.update(cx, |app, cx| match done {
                Ok(()) => {
                    app.refresh_review(cx);
                    app.study(What::All, cx);
                }
                Err(e) => app.push_toast(e.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn new_cards_again(&mut self, cx: &mut Context<Self>) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { desk.new_again() })
                .await;
            let _ = this.update(cx, |app, cx| match done {
                Ok(()) => {
                    app.push_toast("New cards are back for today", cx);
                    app.refresh_review(cx);
                }
                Err(e) => app.push_toast(e.to_string(), cx),
            });
        })
        .detach();
    }

    // ----------------------------------------------------------- Leeches

    pub fn leech_seen(&mut self, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.leech_seen());
    }

    pub fn pause_leech(&mut self, cx: &mut Context<Self>) {
        self.on_card(cx, |s| s.pause_leech());
        self.push_toast("Card paused. Ctrl+Z brings it back.", cx);
    }

    pub fn edit_leech_note(&mut self, note: i64, cx: &mut Context<Self>) {
        self.leech_seen(cx);
        self.edit_card(note, cx);
    }
}

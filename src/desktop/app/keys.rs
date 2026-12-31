//! Keyboard.

use super::*;

impl YeduApp {
    pub(crate) fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = ev.keystroke.key.as_str();
        if self.guide.is_some() {
            self.guide_key(ev, window, cx);
            return;
        }
        let modifiers = &ev.keystroke.modifiers;
        if key.eq_ignore_ascii_case("f1")
            && !modifiers.control
            && !modifiers.platform
            && !modifiers.alt
            && !modifiers.shift
            && self.capturing_shortcut.is_none()
            && self.review.controls_listen.is_none()
            && self.guide_f1_available()
        {
            self.open_guide(window, cx);
            return;
        }
        if !matches!(
            key,
            "shift" | "control" | "alt" | "platform" | "super" | "meta"
        ) {
            self.lookup_key_close.on_other_input();
        }
        #[cfg(target_os = "linux")]
        if self.web_takes_key(ev, cx) {
            return;
        }
        let mods = &ev.keystroke.modifiers;
        let cmd = mods.control || mods.platform;

        if let Some(action_id) = self.capturing_shortcut.clone() {
            if key == "escape" {
                self.capturing_shortcut = None;
                cx.notify();
                return;
            }
            if let Some(combo) = format_keystroke(ev) {
                let default = SHORTCUT_SPECS
                    .iter()
                    .find(|s| s.id == action_id)
                    .map(|s| s.default_combo)
                    .unwrap_or("");
                if combo.eq_ignore_ascii_case(default) {
                    self.store.settings.shortcuts.remove(&action_id);
                } else {
                    self.store
                        .settings
                        .shortcuts
                        .insert(action_id.clone(), combo.clone());
                }
                let _ = self.store.settings.save();
                touch_sync_settings(&["shortcuts"]);
                self.capturing_shortcut = None;
                self.push_toast(format!("Shortcut updated to {combo}"), cx);
            }
            return;
        }

        // When a child `TextInput` has focus, let non-command keystrokes (other than Escape,
        // and Enter inside Reader Ctrl+F search) propagate untouched so OS IMEs (Pinyin, Hangul,
        // Kana) and `EntityInputHandler` receive them without triggering single-letter shortcuts.
        let allow_search_enter = key == "enter"
            && self.route == Route::Reader
            && self.active_modal.is_none()
            && self.reader_search_open;
        if !self.focus_handle.is_focused(window) && !cmd && key != "escape" && !allow_search_enter {
            return;
        }

        let pressed_combo = format_keystroke(ev).unwrap_or_default();
        let matches_action = |this: &Self, id: &str| -> bool {
            let c = this.shortcut_combo(id);
            !c.is_empty() && c.eq_ignore_ascii_case(&pressed_combo)
        };

        if self.review.ask.is_some() && key == "enter" {
            self.answer_goes(cx);
            return;
        }
        if matches_action(self, "close-window") || key == "escape" {
            if self.active_modal == Some(ActiveModal::SetupWizard) {
                if !self.wizard.downloads_started
                    && !matches!(self.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
                {
                    self.dismiss_setup_wizard(false, Some(window), cx);
                }
                return;
            }
            if self.review.controls_open {
                if self.review.controls_listen.take().is_none() {
                    self.close_review_controls(cx);
                } else {
                    cx.notify();
                }
            } else if self.close_goes(cx) {
            } else if self.review.list.is_some() || self.review.plus_new_deck.is_some() {
                self.review.list = None;
                self.review.plus_new_deck = None;
                cx.notify();
            } else if self
                .review
                .prepare
                .as_mut()
                .is_some_and(|p| p.chapter_menu_open || p.deck_menu_open)
            {
                if let Some(p) = self.review.prepare.as_mut() {
                    p.chapter_menu_open = false;
                    p.deck_menu_open = false;
                }
                cx.notify();
            } else if self.review.choose.as_mut().is_some_and(|c| c.book_menu) {
                if let Some(c) = self.review.choose.as_mut() {
                    c.book_menu = false;
                }
                cx.notify();
            } else if self.active_modal == Some(ActiveModal::Vocabulary)
                && self.vocab_page == VocabPage::Notes
                && (self.notes.confirm_delete.is_some() || self.notes.editing.is_some())
            {
                if self.notes.confirm_delete.take().is_none() {
                    self.notes.editing = None;
                }
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.active_modal.is_some() {
                self.close_active_modal(Some(window), cx);
            } else if self.reader_delete_confirm.is_some() {
                self.reader_delete_confirm = None;
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.reader_note_editor.is_some() {
                self.reader_note_editor = None;
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.home_cover_menu.is_some() {
                self.home_cover_menu = None;
                cx.notify();
            } else if self.stats_book_menu.is_some() {
                self.stats_book_menu = None;
                cx.notify();
            } else if self.open_menu.is_some() {
                self.open_menu = None;
                cx.notify();
            } else if self.lib_diff_menu_open || self.book_export_open || self.book_more_open {
                self.lib_diff_menu_open = false;
                self.book_export_open = false;
                self.book_more_open = false;
                cx.notify();
            } else if self.reader_context_menu.is_some() {
                self.reader_context_menu = None;
                cx.notify();
            } else if self.reader_footnote.is_some() {
                self.reader_footnote = None;
                cx.notify();
            } else if self.reader_translation.is_some() {
                self.dismiss_reader_translation();
                cx.notify();
            } else if self.clear_popup_selection(cx) {
                cx.notify();
            } else if self.reader_selection.is_some() {
                self.reader_selection = None;
                cx.notify();
            } else if !self.popup_children.is_empty() {
                self.popup_children.pop();
                self.cancel_child_popup_scan();
                self.sync_unlisted_inputs(cx);
                self.notify_dict_popup(cx);
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.active_lookup.is_some() {
                self.close_all_popups();
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.vn_backlog_open {
                self.vn_backlog_open = false;
                cx.notify();
            } else if self.vn_card_hidden {
                self.vn_card_hidden = false;
                cx.notify();
            } else if self.reader_aa_open
                || self.reader_more_open
                || self.reader_contents_open
                || self.reader_search_open
                || self.reader_stats_open
                || self.reader_tts_open
            {
                self.close_reader_overlays();
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.route == Route::Reader {
                self.exit_reader(cx);
            } else if self.route == Route::Comics && self.comic.is_some() {
                self.comic_escape(window, cx);
            } else if self.route == Route::Comics
                && self.web.section != crate::web_tab::Section::Mine
            {
                self.web_escape(window, cx);
            } else if self.route == Route::Comics {
                self.comics_escape(window, cx);
            } else if self.route == Route::Review {
                self.review_escape(window, cx);
            } else if self.route == Route::Progress {
                // Leaves a field first, then closes what is open.
                if !self.focus_handle.is_focused(window) {
                    self.focus_handle.focus(window);
                    cx.notify();
                } else {
                    crate::views::progress::key(self, key, window, cx);
                }
            }
            return;
        }

        if cmd && self.active_modal.is_none() && self.is_reading() {
            if key == "c" && self.copy_popup_selection(cx) {
                return;
            }
            if key == "a"
                && self.focus_handle.is_focused(window)
                && self.select_all_popup_text(None, cx)
            {
                return;
            }
        }

        if cmd && key == "v" && self.paste_cover(cx) {
            return;
        }
        if cmd && key == "c" && self.route == Route::Reader && self.active_modal.is_none() {
            if let Some(sel) = &self.reader_selection
                && !sel.text.is_empty()
            {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(sel.text.clone()));
                self.push_toast("Copied selection to clipboard", cx);
            }
            return;
        }

        if key == "enter" && !cmd && self.active_modal == Some(ActiveModal::SetupWizard) {
            use crate::views::wizard::WizardStep;
            match self.wizard.step {
                WizardStep::Languages => {
                    if !self.wizard.selected_langs.is_empty() {
                        self.wizard.go_next();
                        cx.notify();
                    }
                }
                WizardStep::Finish => {
                    let installed_titles: Vec<String> = self
                        .dict_engine
                        .installed_dict_titles()
                        .into_iter()
                        .map(|t| t.to_lowercase())
                        .collect();
                    let (queued_n, _) = self.wizard.queued_summary(&installed_titles);
                    if self.wizard.downloads_finished
                        || self.wizard.downloads_started
                        || queued_n == 0
                    {
                        self.dismiss_setup_wizard(true, Some(window), cx);
                    } else {
                        self.start_wizard_downloads(cx);
                    }
                }
                _ => {
                    self.wizard.go_next();
                    cx.notify();
                }
            }
            return;
        }

        let modal_open = self.active_modal.is_some();
        if !modal_open && cmd && mods.shift && key == "p" {
            self.navigate(Route::Progress, cx);
            return;
        }
        if !modal_open
            && self.route == Route::Progress
            && !cmd
            && crate::views::progress::key(self, key, window, cx)
        {
            return;
        }
        if !modal_open && matches_action(self, "open") {
            self.pick_and_open_book(cx);
            return;
        }
        if !modal_open && matches_action(self, "settings") {
            self.open_settings(self.settings_page, cx);
            return;
        }
        if !modal_open && matches_action(self, "home") {
            self.navigate(Route::Home, cx);
            return;
        }
        if !modal_open && matches_action(self, "library") {
            self.navigate(Route::Library, cx);
            return;
        }
        if !modal_open && matches_action(self, "book") && self.store.open_book.is_some() {
            self.navigate(Route::Book, cx);
            return;
        }
        if !modal_open && matches_action(self, "reader") {
            if self.store.open_book.is_some() {
                self.navigate(Route::Reader, cx);
            } else if let Some(id) = self.store.hero_book().map(|b| b.id.clone()) {
                self.open_book_in_reader(&id, cx);
            }
            return;
        }
        if !modal_open && self.store.settings.comics && matches_action(self, "comics") {
            self.navigate(Route::Comics, cx);
            return;
        }
        if !modal_open && self.store.settings.review && matches_action(self, "review") {
            self.navigate(Route::Review, cx);
            return;
        }
        if !modal_open
            && self.route == Route::Review
            && (self.focus_handle.is_focused(window)
                // While an answer is typed: that box undoes nothing itself.
                || self.review_answering(cx) && matches_action(self, "review-undo"))
            && self.review_key(&pressed_combo, key, window, cx)
        {
            return;
        }
        if !modal_open && matches_action(self, "filter") {
            match self.route {
                Route::Reader => {
                    self.toggle_reader_search(window, cx);
                    return;
                }
                Route::Library => {
                    self.library_tab = LibraryTab::Books;
                    self.lib_search.read(cx).focus(window);
                    cx.notify();
                    return;
                }
                Route::Book => {
                    match self.book_tab {
                        BookTab::Characters => self.book_char_search.read(cx).focus(window),
                        _ => {
                            self.book_tab = BookTab::Words;
                            self.book_word_search.read(cx).focus(window);
                        }
                    }
                    cx.notify();
                    return;
                }
                Route::Comics => {
                    if self.web.section == crate::web_tab::Section::Bilibili {
                        self.find_on_bilibili(window, cx);
                    } else if self.web.section == crate::web_tab::Section::Web {
                        self.edit_address(window, cx);
                    } else if self.comic.is_none() && self.comics.series.is_none() {
                        self.comics.search.read(cx).focus(window);
                    }
                    return;
                }
                Route::Review => {
                    if self.review.page == crate::review_tab::Page::Cards
                        && self.review.study.is_none()
                        && let Some(search) = &self.review.browse.search
                    {
                        search.read(cx).focus(window);
                    }
                    return;
                }
                Route::Home | Route::Progress => {
                    self.library_tab = LibraryTab::Books;
                    self.navigate(Route::Library, cx);
                    self.lib_search.read(cx).focus(window);
                    return;
                }
            }
        }

        if key == "enter"
            && self.route == Route::Reader
            && self.active_modal.is_none()
            && self.reader_search_open
            && !self.reader_search_hits.is_empty()
            && !self.reader_search_input.read(cx).is_composing()
        {
            let delta = if ev.keystroke.modifiers.shift { -1 } else { 1 };
            self.step_reader_search_hit(delta, cx);
            return;
        }

        if self.route == Route::Comics
            && self.web.section != crate::web_tab::Section::Mine
            && self.comic.is_none()
            && self.active_modal.is_none()
        {
            let known = self.active_lookup.is_some() && matches_action(self, "mark-known");
            self.web_key(&pressed_combo, known, window, cx);
            return;
        }

        if self.comic_shown().is_some() && self.active_modal.is_none() {
            let action = [
                "prev-page",
                "next-page",
                "focus-mode",
                "contents",
                "mark-known",
            ]
            .into_iter()
            .find(|id| matches_action(self, id));
            self.comic_key(action, key, mods.shift, cmd, window, cx);
            return;
        }

        if self.route == Route::Reader && self.active_modal.is_none() && !self.reader_search_open {
            let vertical = self.reader_layout == ReaderLayoutMode::Vertical;
            let in_vn = self.reader_layout == ReaderLayoutMode::VisualNovel;
            // Sentence keys act only while Read aloud is running; otherwise the key falls
            // through so a rebind onto a reader key (e.g. Left) keeps its usual meaning.
            if self.tts.is_active() && matches_action(self, "tts-prev-sentence") {
                self.tts.step_sentence(-1);
            } else if self.tts.is_active() && matches_action(self, "tts-next-sentence") {
                self.tts.step_sentence(1);
            } else if matches_action(self, "prev-page") {
                if in_vn {
                    self.vn_card_hidden = false;
                    self.step_reader_page(-1, cx);
                } else {
                    self.step_reader_page(if vertical { 1 } else { -1 }, cx);
                }
            } else if matches_action(self, "next-page") {
                if in_vn {
                    self.vn_advance(cx);
                } else {
                    self.step_reader_page(if vertical { -1 } else { 1 }, cx);
                }
            } else if matches_action(self, "pause-timing") {
                self.toggle_reader_tracking(cx);
            } else if matches_action(self, "focus-mode") {
                self.reader_prefs.autohide_bar = !self.reader_prefs.autohide_bar;
                self.reader_bar_hovered = false;
                self.save_reader_prefs();
                self.push_toast(
                    if self.reader_prefs.autohide_bar {
                        "Focus mode on — move pointer to top edge to show toolbar"
                    } else {
                        "Focus mode off"
                    },
                    cx,
                );
            } else if matches_action(self, "tts") {
                self.toggle_reader_tts(cx);
            } else if matches_action(self, "contents") {
                self.toggle_reader_contents(cx);
            } else if matches_action(self, "bookmark") {
                if let Some(open) = &self.store.open_book {
                    let bid = open.id.clone();
                    let ch_idx = open.current_chapter;
                    let label = open
                        .chapters
                        .get(ch_idx)
                        .map(|c| c.label.clone())
                        .unwrap_or_else(|| format!("Chapter {}", ch_idx + 1));
                    let excerpt = open
                        .chapters
                        .get(ch_idx)
                        .and_then(|c| c.paragraphs.first())
                        .map(|p| p.chars().take(60).collect())
                        .unwrap_or_default();
                    let offset = self.current_bookmark_offset();
                    let added = self
                        .bookmarks
                        .toggle_bookmark_at(&bid, ch_idx, offset, label, excerpt);
                    self.push_toast(
                        if added {
                            "Bookmarked chapter"
                        } else {
                            "Bookmark removed"
                        },
                        cx,
                    );
                }
            } else if matches_action(self, "translate") {
                if in_vn && self.reader_selection.is_none() {
                    self.vn_toggle_spoiler_or_translate(cx);
                } else {
                    let tr_lang = self.store.open_book.as_ref().map_or(Lang::Zh, |o| o.lang);
                    let txt = if let Some(sel) = &self.reader_selection {
                        sel.text.clone()
                    } else {
                        self.current_visible_paragraph().unwrap_or_default()
                    };
                    if !txt.is_empty() {
                        self.translate_reader_sentence(txt, None, tr_lang, None, cx);
                    }
                }
            } else if matches_action(self, "quote") {
                if let Some(open) = &self.store.open_book {
                    let quote = self
                        .reader_selection
                        .as_ref()
                        .map(|s| s.text.clone())
                        .or_else(|| self.current_visible_paragraph())
                        .unwrap_or_default();
                    let title = open.title.clone();
                    let ch = open
                        .chapters
                        .get(open.current_chapter)
                        .map(|c| c.label.clone())
                        .unwrap_or_default();
                    if !quote.is_empty() {
                        self.open_quote_modal(quote, title, ch, cx);
                    }
                }
            } else if matches_action(self, "mark-known") {
                self.toggle_popup_word_known(cx);
            } else if !cmd {
                if in_vn {
                    match key {
                        "enter" | "down" | "pagedown" => self.vn_advance(cx),
                        "space" => {
                            if ev.keystroke.modifiers.shift {
                                self.vn_card_hidden = false;
                                self.step_reader_page(-1, cx);
                            } else {
                                self.vn_advance(cx);
                            }
                        }
                        "up" | "backspace" | "pageup" => {
                            self.vn_card_hidden = false;
                            self.step_reader_page(-1, cx);
                        }
                        "home" => self.vn_jump_slide(0, cx),
                        "end" => {
                            self.ensure_vn_slides();
                            let last = self.vn_slides_cache.len().saturating_sub(1);
                            self.vn_jump_slide(last, cx);
                        }
                        "l" => {
                            let next = !self.vn_backlog_open;
                            self.close_reader_overlays();
                            self.vn_backlog_open = next;
                            cx.notify();
                        }
                        "h" => {
                            self.vn_card_hidden = !self.vn_card_hidden;
                            cx.notify();
                        }
                        "r" => {
                            let cur = self
                                .store
                                .open_book
                                .as_ref()
                                .map(|b| b.current_page)
                                .unwrap_or(0);
                            self.vn_speak_slide_idx(cur, cx);
                        }
                        _ => {}
                    }
                } else if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
                    match key {
                        "pageup" => {
                            if let Some((_, ls)) = &self.reader_scroll_list {
                                let cur = ls.logical_scroll_top().item_ix;
                                ls.scroll_to_reveal_item(cur.saturating_sub(6));
                                cx.notify();
                            }
                        }
                        "pagedown" | "space" => {
                            if let Some((_, ls)) = &self.reader_scroll_list {
                                let cur = ls.logical_scroll_top().item_ix;
                                let max_ix = ls.item_count().saturating_sub(1);
                                let step = if key == "space" && ev.keystroke.modifiers.shift {
                                    cur.saturating_sub(6)
                                } else {
                                    (cur + 6).min(max_ix)
                                };
                                ls.scroll_to_reveal_item(step);
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                } else {
                    match key {
                        "pageup" => self.step_reader_page(-1, cx),
                        "pagedown" => self.step_reader_page(1, cx),
                        "space" => {
                            let step = if ev.keystroke.modifiers.shift { -1 } else { 1 };
                            self.step_reader_page(step, cx);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Marks the word of the newest popup known, or takes that back.
    pub fn toggle_popup_word_known(&mut self, cx: &mut Context<Self>) {
        if let Some(word) = self
            .popup_children
            .last()
            .or(self.active_lookup.as_ref())
            .and_then(|l| l.groups.first())
            .map(|g| self.known_word_of(g).to_owned())
        {
            let lang = self.popup_lang(Lang::Zh);
            match self.word_known_state(&word, lang) {
                WordKnownState::FromAnki(st) => {
                    self.push_toast(
                        format!("“{word}” is already known in Anki ({})", st.label()),
                        cx,
                    );
                }
                WordKnownState::RemovableKnown => {
                    self.mark_word_unknown(&word, lang, cx);
                    self.notify_dict_popup(cx);
                }
                WordKnownState::Unknown => {
                    self.mark_word_known_for(&word, lang, cx);
                    self.notify_dict_popup(cx);
                }
            }
        }
    }

    pub(super) fn current_visible_paragraph(&self) -> Option<String> {
        let open = self.store.open_book.as_ref()?;
        let ch = open.chapters.get(open.current_chapter)?;
        match self.reader_layout {
            ReaderLayoutMode::VisualNovel => self
                .vn_slides_cache
                .get(open.current_page)
                .and_then(|s| s.text())
                .map(str::to_owned),
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                .reader_pages_cache
                .get(open.current_page)
                .and_then(|p| {
                    p.leaves().find_map(|it| match it {
                        crate::reader_state::PageItem::Paragraph {
                            para_idx, spoiler, ..
                        } if !*spoiler => ch.paragraphs.get(*para_idx).cloned(),
                        _ => None,
                    })
                }),
            ReaderLayoutMode::ContinuousScroll => {
                self.reader_scroll_list.as_ref().and_then(|(_, ls)| {
                    let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    let shown = ch.blocks.iter().skip(top_ix);
                    shown.flat_map(|b| ch.leaves_of(b)).find_map(|b| match b {
                        crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                            ch.paragraphs.get(*para_idx).cloned()
                        }
                        _ => None,
                    })
                })
            }
            ReaderLayoutMode::Vertical => self
                .last_vertical_para_pages
                .iter()
                .find(|(_, pg)| *pg == open.current_page)
                .and_then(|(p, _)| ch.paragraphs.get(*p).cloned()),
        }
        .or_else(|| ch.paragraphs.first().cloned())
    }

    pub fn open_reading_day(&mut self, day_num: i32, cx: &mut Context<Self>) {
        if self.route == Route::Home && day_num <= self.store.summary.today {
            self.progress.set_day(self.library_lang, day_num);
            self.navigate(Route::Progress, cx);
            return;
        }
        self.route = Route::Library;
        self.route_epoch += 1;
        self.library_tab = LibraryTab::Stats;
        self.library_stats_sub = LibraryStatsSub::Reading;
        self.reading_unit = ReadingUnit::Day;
        self.reading_anchor_day = Some(day_num);
        self.open_menu = None;
        self.active_modal = None;
        cx.notify();
    }

    pub(crate) fn handle_modifiers_changed(
        &mut self,
        ev: &gpui::ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_reading()
            || self.guide.is_some()
            || self.active_modal.is_some()
            || self.popup_resize_drag.is_some()
            || self.popup_lookup_off()
            || self.reader_selecting
            || !self.focus_handle.is_focused(window)
        {
            self.lookup_key_close.reset();
            return;
        }
        let modifier = self.dict_engine.modifier;
        if modifier == crate::dict_popup::LookupModifier::None {
            self.lookup_key_close.reset();
            return;
        }
        let held = modifier.is_held(&ev.modifiers);
        let dismiss_enabled = self.dict_engine.config.dismiss_on_lookup_key;
        let popup_open = self.active_lookup.is_some();
        let rev = (
            self.popup_lookup_rev[0],
            self.popup_lookup_seq,
            self.popup_child_lookup_seq,
            self.popup_children.len(),
        );
        match self
            .lookup_key_close
            .on_modifier_state(held, dismiss_enabled, popup_open, rev)
        {
            crate::dict_popup::LookupKeyAction::TriggerLookup => {
                let mouse = window.mouse_position();
                if !self.web_lookup_here(cx)
                    && !self.bili_lookup(mouse, true, cx)
                    && !self.card_lookup(mouse, cx)
                {
                    let targets = self.reader_hover_targets.clone();
                    targets.trigger_lookup_at_mouse(self, window, cx);
                }
            }
            crate::dict_popup::LookupKeyAction::DismissPopup => {
                if self.close_all_popups() {
                    self.popup_dismissed_at = Instant::now();
                    cx.notify();
                }
            }
            crate::dict_popup::LookupKeyAction::None => {}
        }
    }
}

//! The Reader: fonts, bookmarks, search, script.

use super::*;

impl YeduApp {
    pub fn toggle_reader_contents(&mut self, cx: &mut Context<Self>) {
        let next = !self.reader_contents_open;
        self.close_reader_overlays();
        self.reader_contents_open = next;
        if next {
            self.scroll_toc_to_current();
            self.refresh_chapter_audio(cx);
        }
        cx.notify();
    }

    /// Centre the Contents list on the entry holding the current chapter, as
    /// it is laid out next (also when the drawer opens on another tab and the
    /// list comes later). Before the first entry: the top.
    pub fn scroll_toc_to_current(&self) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.toc.is_empty() {
            return;
        }
        let ch = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let (ix, how) = match open.active_toc_index(ch) {
            Some(i) => (i, gpui::ScrollStrategy::Center),
            None => (0, gpui::ScrollStrategy::Top),
        };
        self.nested_list_scroll("reader-toc")
            .scroll_to_item(ix, how);
    }

    pub fn set_reader_font(
        &mut self,
        slot: crate::fonts::ReaderFontSlot,
        chosen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (lang, trad) = self.store.open_book.as_ref().map_or(
            (hanstat_reading_core::lang::Lang::Zh, false),
            |b| {
                let default_trad =
                    b.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
                let trad = match self.reader_font_script_override {
                    Some(hanstat_reading_core::typeset::ScriptLang::ZhHant) => true,
                    Some(hanstat_reading_core::typeset::ScriptLang::ZhHans) => false,
                    _ => default_trad,
                };
                (b.lang, trad)
            },
        );
        if let Some(ref name) = chosen {
            let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, name, cx);
        }
        *crate::fonts::slot_pref_mut_for_script(&mut self.reader_prefs, slot, lang, trad) = chosen;
        self.save_reader_prefs();
        self.reader_pages_cache_key = None;
        self.reader_font_dropdown = None;
        cx.notify();
    }

    /// Optional GPUI font family for Chinese UI text (book titles, TOC labels, etc.).
    pub fn chinese_ui_font_family(&self) -> Option<SharedString> {
        crate::fonts::resolve_chinese_ui_font(
            self.store.settings.chinese_ui_font.as_deref(),
            &self.reader_fonts,
        )
        .map(SharedString::from)
    }

    /// Appearance > App icon: save the design and show it now.
    pub fn set_app_icon(
        &mut self,
        icon: hanstat::settings::AppIcon,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.store.settings.app_icon = icon;
        let _ = self.store.settings.save();
        crate::app_icon::apply(window, icon);
        cx.notify();
    }

    pub fn set_chinese_ui_font(&mut self, chosen: Option<String>, cx: &mut Context<Self>) {
        if let Some(ref name) = chosen {
            let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, name, cx);
        }
        self.store.settings.chinese_ui_font = chosen;
        let _ = self.store.settings.save();
        self.chinese_ui_font_dropdown_open = false;
        cx.notify();
    }

    pub fn copy_reader_toc(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let needs_bg = open
            .chapters
            .iter()
            .any(|c| !c.loaded && c.char_count == 0 && c.spine_href.is_some())
            && open.epub.is_some();
        if !needs_bg {
            let counts: Vec<usize> = open.chapters.iter().map(|c| c.char_count).collect();
            let text = open.format_toc_with_counts(&counts);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.push_toast("Table of contents copied", cx);
            return;
        }
        self.push_toast("Counting chapters…", cx);
        let book_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let (counts, text) = cx
                .background_executor()
                .spawn(async move {
                    let counts = open.compute_all_chapter_char_counts();
                    let text = open.format_toc_with_counts(&counts);
                    (counts, text)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(cur) = app.store.open_book.as_mut()
                    && cur.id == book_id
                    && cur.chapters.len() == counts.len()
                {
                    let mut updated = (*cur.chapters).clone();
                    for (ch, cnt) in updated.iter_mut().zip(counts.iter().copied()) {
                        if ch.char_count == 0 && cnt > 0 {
                            ch.char_count = cnt;
                        }
                    }
                    cur.chapter_prefix_chars = std::sync::Arc::new(
                        crate::store::OpenBook::build_chapter_prefix_chars(&updated),
                    );
                    cur.chapters = std::sync::Arc::new(updated);
                }
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                app.push_toast("Table of contents copied", cx);
            });
        })
        .detach();
    }

    pub fn set_reader_body_weight(
        &mut self,
        family_name: String,
        weight: Option<u16>,
        cx: &mut Context<Self>,
    ) {
        let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, &family_name, cx);
        self.reader_prefs.set_body_weight(&family_name, weight);
        self.save_reader_prefs();
        self.close_all_popups();
        self.reader_pages_cache_key = None;
        cx.notify();
    }

    pub fn close_reader_overlays(&mut self) {
        self.reader_contents_open = false;
        self.reader_aa_open = false;
        self.reader_more_open = false;
        self.reader_font_dropdown = None;
        self.reader_search_open = false;
        self.reader_stats_open = false;
        self.reader_tts_open = false;
        self.tts_picker = None;
        self.chapter_audio_scan = None;
        self.chapter_audio = Arc::default();
        self.vn_backlog_open = false;
        self.reader_context_menu = None;
        self.dismiss_reader_translation();
        self.close_all_popups();
    }

    pub fn exit_reader(&mut self, cx: &mut Context<Self>) {
        if self.review.return_to.is_some() {
            self.return_to_review(cx);
            return;
        }
        let target = match self.reader_return_route {
            Route::Book if self.store.open_book.is_none() => Route::Library,
            Route::Reader | Route::Comics | Route::Review => Route::Home,
            other => other,
        };
        self.navigate(target, cx);
    }

    pub fn push_modal(&mut self, modal: ActiveModal) {
        self.open_menu = None;
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        self.lib_diff_menu_open = false;
        self.book_export_open = false;
        self.book_more_open = false;
        if let Some(prev) = self.active_modal
            && prev != modal
            && matches!(prev, ActiveModal::Settings | ActiveModal::Vocabulary)
        {
            self.modal_return = Some(prev);
        }
        self.active_modal = Some(modal);
        self.modal_epoch += 1;
    }

    pub fn close_active_modal(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let returning_to = self.modal_return.take();
        let closed = self.active_modal;
        self.active_modal = returning_to;
        self.modal_resize_drag = None;
        self.modal_resize_just_finished = false;
        match closed {
            Some(ActiveModal::Settings) => self.settings_modal.pos = None,
            Some(ActiveModal::CardTypography) => self.typo_modal.pos = None,
            _ => {}
        }
        if returning_to == Some(ActiveModal::SetupWizard)
            && matches!(self.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
            && self.wizard.step == crate::views::wizard::WizardStep::Welcome
            && !self.store.settings.studied_languages.is_empty()
        {
            let installed_titles: Vec<String> = self
                .dict_engine
                .installed_dict_titles()
                .into_iter()
                .map(|t| t.to_lowercase())
                .collect();
            self.wizard.selected_langs = self.store.settings.studied_languages.clone();
            self.wizard.seed_recommended_selections(&installed_titles);
            self.wizard.step = crate::views::wizard::WizardStep::Models;
        }
        self.reset_stats_armed = false;
        self.reset_book_confirm = None;
        self.duplicate_book = None;
        self.comic_epub = None;
        self.let_go_of_covers(cx);
        self.comics.removing = None;
        self.reading_dates = None;
        self.capturing_shortcut = None;
        self.chinese_ui_font_dropdown_open = false;
        self.settings_dict_theme_open = false;
        self.settings_dict_lang_open = None;
        self.settings_tts_lang_open = false;
        self.anki_marker_picker_idx = None;
        self.audiobook_export = None;
        self.pending_delete_books = None;
        self.pending_file_delete = None;
        self.vocab_clear_armed = false;
        self.names_clear_armed = false;
        self.vocab_ui.reset_for_context();
        self.forget_peer_armed = None;
        self.vocab_lang_menu_open = false;
        self.anki_picker = None;
        if closed == Some(ActiveModal::ReviewChoose) {
            self.review.choose = None;
        }
        if closed == Some(ActiveModal::ReviewPrepare) {
            self.review.prepare = None;
        }
        if closed == Some(ActiveModal::ReviewCatchUp) && self.review.catch_up.is_some() {
            self.dismiss_catch_up(cx);
        }
        if closed == Some(ActiveModal::CardEditor) {
            self.review.editor = None;
        }
        if closed == Some(ActiveModal::CardImport) {
            self.review.import = None;
        }
        if closed == Some(ActiveModal::CardDeck) {
            self.review.deck = None;
        }
        self.review.list = None;
        self.review.plus_new_deck = None;
        self.offer_review(closed);
        if self.active_modal.is_some() {
            self.modal_epoch += 1;
        } else if let Some(w) = window {
            self.focus_handle.focus(w);
        }
        cx.notify();
    }

    /// Persist the current book's exact `(raw_spine, char_offset)` reading place
    /// and book-position progress to `reading-stats.sqlite` (compatible with pre-GPUI desktop & Android sync).
    pub fn save_reading_position(&self) {
        if self.reader_peek_return.is_some() {
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.chapters.is_empty() {
            return;
        }
        let ch_idx = open.current_chapter.min(open.chapters.len() - 1);
        let ch = &open.chapters[ch_idx];
        let spine = ch.spine_idx;
        let pages_match = self
            .reader_pages_cache_key
            .as_ref()
            .is_some_and(|k| k.0 == open.id && k.1 == ch_idx && k.2 == self.reader_layout);
        let vn_match = self
            .vn_slides_cache_key
            .as_ref()
            .is_some_and(|k| k.0 == open.id && k.1 == ch_idx);

        let (char_offset, ch_through_chars): (usize, u64) = if let Some(pending) =
            open.pending_restore_offset
        {
            (pending, pending as u64)
        } else {
            match self.reader_layout {
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                    if pages_match && !self.reader_pages_cache.is_empty() {
                        let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                        let last_vis = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                            (cur + 1).min(self.reader_pages_cache.len() - 1)
                        } else {
                            cur
                        };
                        let off = self.reader_pages_cache[cur].chars_before as usize;
                        let through = self.reader_pages_cache[last_vis].chars_before
                            + self.reader_pages_cache[last_vis].chars_on_page;
                        (off, through)
                    } else {
                        (0, 0)
                    }
                }
                ReaderLayoutMode::VisualNovel => {
                    if vn_match && !self.vn_slides_cache.is_empty() {
                        let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                        let s = &self.vn_slides_cache[cur];
                        (s.chars_before as usize, s.chars_before + s.chars_on_slide)
                    } else {
                        (0, 0)
                    }
                }
                ReaderLayoutMode::Vertical => {
                    let total_pages = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                    {
                        self.last_vertical_total_pages.max(1)
                    } else {
                        let col_chars = 24usize;
                        let cols: usize = ch
                            .paragraphs
                            .iter()
                            .map(|p| (p.chars().count() + 2).div_ceil(col_chars).max(1))
                            .sum();
                        cols.div_ceil(18).max(1)
                    };
                    let cur = open.current_page.min(total_pages - 1);
                    // Compute exact UTF-16 offset for the first cell on this vertical page.
                    let exact_utf16 = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                    {
                        self.last_vertical_para_byte_pages
                            .iter()
                            .find(|(_, _, pg)| *pg == cur)
                            .map(|(p, r, _)| ch.utf16_for_para_byte(*p, r.start) as usize)
                            .or_else(|| {
                                self.last_vertical_para_pages
                                    .iter()
                                    .find(|(_, pg)| *pg == cur)
                                    .map(|(p, _)| ch.utf16_for_para_byte(*p, 0) as usize)
                            })
                    } else {
                        None
                    };
                    let off = exact_utf16.unwrap_or_else(|| {
                        ((cur as u64 * ch.char_count as u64) / total_pages as u64) as usize
                    });
                    let through = ((cur as u64 + 1) * ch.char_count as u64) / total_pages as u64;
                    (off, through)
                }
                ReaderLayoutMode::ContinuousScroll => {
                    if let Some((_, ls)) = &self.reader_scroll_list {
                        let top_item = ls.logical_scroll_top().item_ix;
                        let block_ix = top_item.saturating_sub(1);
                        let mut first_para: Option<usize> = None;
                        let mut before = 0u64;
                        for b in ch.blocks.iter().take(block_ix) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                                && let Some(p) = ch.paragraphs.get(*para_idx)
                            {
                                before += p.chars().count() as u64;
                            }
                        }
                        for b in ch.blocks.iter().skip(block_ix) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b {
                                first_para = Some(*para_idx);
                                break;
                            }
                        }
                        let mut vis = before;
                        for b in ch.blocks.iter().skip(block_ix).take(6) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                                && let Some(p) = ch.paragraphs.get(*para_idx)
                            {
                                vis += p.chars().count() as u64;
                            }
                        }
                        let exact_off = first_para
                            .map(|p| ch.utf16_for_para_byte(p, 0) as usize)
                            .unwrap_or((before as usize).min(ch.char_count));
                        // What is on screen is a guess, but not whether the
                        // last paragraph is (item 0 is the title).
                        let total = ch.char_count as u64;
                        let view = ls.viewport_bounds();
                        let last = ch.blocks.len();
                        let at_end = top_item > last
                            || view.size.height > gpui::px(0.0)
                                && ls
                                    .bounds_for_item(last)
                                    .is_some_and(|b| b.bottom() <= view.bottom() + gpui::px(2.0));
                        let through = if at_end {
                            total
                        } else {
                            vis.min(total.saturating_sub(1))
                        };
                        (exact_off, through)
                    } else {
                        (0, 0)
                    }
                }
            }
        };

        let ch_total = ch.char_count as u64;
        let all_loaded = open.chapters.iter().all(|c| c.loaded);
        let progress = if all_loaded {
            let book_total = open.book_total_chars();
            if book_total > 0 {
                let chars_before = open.chars_before_chapter(ch_idx);
                let through = (chars_before + ch_through_chars.min(ch_total)).min(book_total);
                Some((through as f32 / book_total as f32).clamp(0.0, 1.0))
            } else {
                None
            }
        } else {
            let existing_same = rs::left_at(&open.id).and_then(|p| {
                (p.spine as usize == spine && p.offset as usize == char_offset)
                    .then_some(p.progress)
                    .flatten()
            });
            existing_same.or_else(|| {
                let ch_frac = if ch_total > 0 {
                    (ch_through_chars.min(ch_total) as f32 / ch_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                Some(
                    ((ch_idx as f32 + ch_frac) / open.chapters.len().max(1) as f32).clamp(0.0, 1.0),
                )
            })
        };

        let source = ch.source_for_counted_offset(char_offset).or_else(|| {
            rs::left_at(&open.id).and_then(|p| {
                (p.spine as usize == spine && p.offset as usize == char_offset)
                    .then_some(p.source)
                    .flatten()
            })
        });
        rs::set_left_at_progress(&open.id, spine, char_offset, source, progress);
        let _ = rs::save();
    }

    /// Current chapter's shared source-character offset (matching Android's `SavedItem.start`)
    /// for creating bookmarks at the exact reading spot rather than `(0, 0)`.
    pub fn current_bookmark_offset(&self) -> u32 {
        let Some(open) = &self.store.open_book else {
            return 0;
        };
        let ch_idx = open.current_chapter;
        let Some(ch) = open.chapters.get(ch_idx) else {
            return 0;
        };
        let cache_match = self
            .reader_pages_cache_key
            .as_ref()
            .is_some_and(|(id, c, ..)| id == &open.id && *c == ch_idx);
        let vn_match = self
            .vn_slides_cache_key
            .as_ref()
            .is_some_and(|(id, c, ..)| id == &open.id && *c == ch_idx);
        let char_offset: usize = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                if cache_match && !self.reader_pages_cache.is_empty() {
                    let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                    self.reader_pages_cache[cur].chars_before as usize
                } else {
                    0
                }
            }
            ReaderLayoutMode::VisualNovel => {
                if vn_match && !self.vn_slides_cache.is_empty() {
                    let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                    self.vn_slides_cache[cur].chars_before as usize
                } else {
                    0
                }
            }
            ReaderLayoutMode::Vertical => {
                let total_pages = if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    self.last_vertical_total_pages.max(1)
                } else {
                    1
                };
                let cur = open.current_page.min(total_pages - 1);
                ((cur as u64 * ch.char_count as u64) / total_pages as u64) as usize
            }
            ReaderLayoutMode::ContinuousScroll => {
                if let Some((_, ls)) = &self.reader_scroll_list {
                    let block_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    let mut before = 0usize;
                    for b in ch.blocks.iter().take(block_ix) {
                        if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                            && let Some(p) = ch.paragraphs.get(*para_idx)
                        {
                            before += p.chars().count();
                        }
                    }
                    before.min(ch.char_count)
                } else {
                    0
                }
            }
        };
        ch.source_for_counted_offset(char_offset)
            .unwrap_or(char_offset as u32)
    }

    /// Compute and persist exact position-based progress for any saved places that
    /// don't have a cached `progress` yet (e.g. places saved before this update or
    /// synced from Android/Dropbox).
    pub fn backfill_place_progress_async(&self, cx: &mut Context<Self>) {
        let targets = self.store.missing_place_progress_targets();
        if targets.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let mut out = Vec::with_capacity(targets.len());
                    for (id, path, spine, offset) in targets {
                        if let Some(frac) =
                            crate::store::compute_place_progress_blocking(&path, spine, offset)
                        {
                            out.push((id, spine, offset, frac));
                        }
                    }
                    out
                })
                .await;
            if computed.is_empty() {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                let mut any = false;
                for (id, spine, offset, frac) in computed {
                    if rs::update_place_progress(&id, spine, offset, frac) {
                        any = true;
                    }
                }
                if any {
                    let _ = rs::save();
                    app.store.refresh_reading_summary();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Debounced, background-thread `Ctrl+F` in-book search so typing never stalls the UI thread.
    pub fn schedule_reader_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.reader_search_seq = self.reader_search_seq.wrapping_add(1);
        let seq = self.reader_search_seq;
        // A new search needs its results shown.
        if self.reader_search_panel.is_bar() {
            self.reader_search_panel = Default::default();
        }
        let norm_q = hanstat_reading_core::search::norm_query(&query);
        self.reader_search_norm_query = Arc::new(norm_q);
        self.reader_search_active_hit = None;
        self.reader_pending_search_jump = None;
        if self.reader_search_norm_query.is_empty() {
            self.reader_search_hits = Arc::new(Vec::new());
            self.reader_search_searching = false;
            cx.notify();
            return;
        }
        let Some((chapters, search_lang)) = self
            .store
            .open_book
            .as_ref()
            .map(|b| (Arc::clone(&b.chapters), b.lang))
        else {
            self.reader_search_hits = Arc::new(Vec::new());
            self.reader_search_searching = false;
            cx.notify();
            return;
        };
        self.reader_search_searching = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let still_current = this
                .read_with(cx, |app, _| app.reader_search_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let hits = cx
                .background_executor()
                .spawn(async move {
                    crate::reader_state::search_chapters_for_lang(&chapters, &query, search_lang)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.reader_search_seq == seq {
                    app.reader_search_hits = Arc::new(hits);
                    app.reader_search_searching = false;
                    app.reader_search_scroll
                        .scroll_to_item(0, gpui::ScrollStrategy::Top);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn current_reader_peek_snapshot(&self) -> Option<ReaderPeekReturn> {
        let open = self.store.open_book.as_ref()?;
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let char_offset = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                let pages_match = self
                    .reader_pages_cache_key
                    .as_ref()
                    .is_some_and(|k| k.0 == open.id && k.1 == ch_idx && k.2 == self.reader_layout);
                if pages_match && !self.reader_pages_cache.is_empty() {
                    let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                    Some(self.reader_pages_cache[cur].chars_before as usize)
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::VisualNovel => {
                let vn_match = self
                    .vn_slides_cache_key
                    .as_ref()
                    .is_some_and(|k| k.0 == open.id && k.1 == ch_idx);
                if vn_match && !self.vn_slides_cache.is_empty() {
                    let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                    Some(self.vn_slides_cache[cur].chars_before as usize)
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::Vertical => {
                if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    let ch = &open.chapters[ch_idx];
                    self.last_vertical_para_byte_pages
                        .iter()
                        .find(|(_, _, pg)| *pg == open.current_page)
                        .map(|(p, r, _)| ch.utf16_for_para_byte(*p, r.start) as usize)
                        .or_else(|| {
                            self.last_vertical_para_pages
                                .iter()
                                .find(|(_, pg)| *pg == open.current_page)
                                .map(|(p, _)| ch.utf16_for_para_byte(*p, 0) as usize)
                        })
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::ContinuousScroll => {
                if let Some((_, ls)) = &self.reader_scroll_list {
                    let top_item = ls.logical_scroll_top().item_ix;
                    let block_ix = top_item.saturating_sub(1);
                    let ch = &open.chapters[ch_idx];
                    ch.blocks.iter().skip(block_ix).find_map(|b| {
                        if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b {
                            Some(ch.utf16_for_para_byte(*para_idx, 0) as usize)
                        } else {
                            None
                        }
                    })
                } else {
                    open.pending_restore_offset
                }
            }
        };
        Some(ReaderPeekReturn {
            chapter: ch_idx,
            page: open.current_page,
            char_offset,
        })
    }

    /// Push a reading place onto the 16-entry navigation back stack.
    pub fn push_reader_back_stack(&mut self, snap: ReaderPeekReturn) {
        if self.reader_back_stack.last().copied() == Some(snap) {
            self.reader_peek_return = Some(snap);
            return;
        }
        self.reader_back_stack.push(snap);
        if self.reader_back_stack.len() > 16 {
            let excess = self.reader_back_stack.len() - 16;
            self.reader_back_stack.drain(0..excess);
        }
        self.reader_peek_return = self.reader_back_stack.last().copied();
    }

    /// Clear the navigation back stack ("Read here" / explicit non-peek navigation).
    pub fn clear_reader_back_stack(&mut self) {
        self.reader_back_stack.clear();
        self.reader_peek_return = None;
    }

    /// Commit the current peeked location as the new reading place ("Read here").
    pub fn accept_reader_peek_here(&mut self, cx: &mut Context<Self>) {
        self.clear_reader_back_stack();
        self.save_reading_position();
        cx.notify();
    }

    /// Return from a link/search/bookmark peek back to the previous reading place on the 16-entry stack.
    pub fn return_from_reader_peek(&mut self, cx: &mut Context<Self>) {
        let ret = self
            .reader_back_stack
            .pop()
            .or_else(|| self.reader_peek_return.take());
        self.reader_peek_return = self.reader_back_stack.last().copied();
        let Some(ret) = ret else {
            return;
        };
        self.reader_pending_search_jump = None;
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = ret.chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            b.current_chapter = clamped;
            b.current_page = ret.page;
            b.pending_restore_offset = ret.char_offset;
            if let Some(off) = ret.char_offset
                && let Some(ch) = b.chapters.get(clamped)
                && matches!(
                    self.reader_layout,
                    ReaderLayoutMode::Vertical | ReaderLayoutMode::ContinuousScroll
                )
            {
                let (para_idx, byte_offset) = ch.para_and_byte_for_utf16(off as u32);
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset,
                });
            }
            if chapter_changed {
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Follow an EPUB `<a href>` internal link (optional `#fragment` anchor), pushing onto the 16-entry back stack.
    pub fn jump_to_epub_link(
        &mut self,
        target_spine: Option<usize>,
        fragment: Option<&str>,
        external_url: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = external_url {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.to_owned()));
            self.push_toast(format!("Copied external link: {url}"), cx);
            return;
        }
        let Some(target_spine) = target_spine else {
            return;
        };
        if let Some(snap) = self.current_reader_peek_snapshot() {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let target_ch = b
                .chapters
                .iter()
                .position(|c| c.spine_idx == target_spine)
                .unwrap_or_else(|| target_spine.min(b.chapters.len().saturating_sub(1)));
            let chapter_changed = target_ch != b.current_chapter;
            b.ensure_chapter_loaded(target_ch);
            if chapter_changed {
                b.current_chapter = target_ch;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(target_ch);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            if let Some(frag) = fragment.filter(|f| !f.is_empty())
                && let Some(para_idx) = b.chapters[target_ch].para_for_anchor(frag)
            {
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: target_ch,
                    para_idx,
                    byte_offset: 0,
                });
            } else if !chapter_changed {
                b.current_page = 0;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Jump to a TOC item, honoring its `#fragment` anchor when present.
    pub fn jump_to_toc_item(
        &mut self,
        chapter_idx: usize,
        fragment: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.jump_reader_chapter(chapter_idx, false, cx);
        if let Some(frag) = fragment.filter(|f| !f.is_empty())
            && let Some(b) = &mut self.store.open_book
        {
            let clamped = chapter_idx.min(b.chapters.len().saturating_sub(1));
            b.ensure_chapter_loaded(clamped);
            if let Some(para_idx) = b.chapters[clamped].para_for_anchor(frag) {
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset: 0,
                });
                cx.notify();
            }
        }
    }

    /// Jump to an exact `(chapter, start_utf16)` position for a bookmark or saved passage.
    pub fn jump_to_saved_item(
        &mut self,
        chapter: usize,
        start_utf16: u32,
        is_peek: bool,
        cx: &mut Context<Self>,
    ) {
        if is_peek && let Some(snap) = self.current_reader_peek_snapshot() {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            if chapter_changed {
                b.current_chapter = clamped;
                b.current_page = 0;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            if !is_peek {
                self.reader_back_stack.clear();
                self.reader_peek_return = None;
            }
            if start_utf16 > 0 {
                let (para_idx, byte_offset) =
                    b.chapters[clamped].para_and_byte_for_utf16(start_utf16);
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset,
                });
            } else {
                b.current_page = 0;
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = None;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            if !is_peek {
                self.save_reading_position();
            }
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Open the Private Note editor modal for a bookmark or saved passage.
    pub fn open_saved_item_note_editor(
        &mut self,
        book_id: String,
        item_id: String,
        is_bookmark: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.bookmarks.find_item(&book_id, &item_id).cloned() else {
            return;
        };
        let initial_note = item.note.clone();
        self.reader_note_editor = Some(ReaderNoteEditor {
            book_id,
            item_id,
            is_bookmark,
            chapter_label: item.chapter_label,
            excerpt: item.excerpt,
        });
        self.reader_note_input.update(cx, |inp, cx| {
            inp.set_value(&initial_note);
            cx.notify();
        });
        cx.notify();
    }

    /// Save the edited private note back to `BookmarksStore` (synced via LAN & Dropbox).
    pub fn save_saved_item_note(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.reader_note_editor.take() else {
            return;
        };
        let note = self.reader_note_input.read(cx).value.trim().to_owned();
        if self.bookmarks.update_note(&ed.book_id, &ed.item_id, note) {
            self.push_toast("Saved private note", cx);
        }
        cx.notify();
    }

    /// Request deletion of a bookmark or passage; prompts for confirmation when it carries a non-empty note.
    pub fn request_delete_saved_item(
        &mut self,
        book_id: String,
        item_id: String,
        is_bookmark: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self.bookmarks.find_item(&book_id, &item_id)
            && !item.note.trim().is_empty()
        {
            self.reader_delete_confirm = Some(ReaderDeleteConfirm {
                book_id,
                item_id,
                is_bookmark,
                excerpt: item.excerpt.clone(),
                note: item.note.clone(),
            });
            cx.notify();
            return;
        }
        if is_bookmark {
            self.bookmarks.remove_bookmark_by_id(&book_id, &item_id);
        } else {
            self.bookmarks.remove_passage_by_id(&book_id, &item_id);
        }
        cx.notify();
    }

    pub fn confirm_delete_saved_item(&mut self, cx: &mut Context<Self>) {
        let Some(del) = self.reader_delete_confirm.take() else {
            return;
        };
        if del.is_bookmark {
            self.bookmarks
                .remove_bookmark_by_id(&del.book_id, &del.item_id);
        } else {
            self.bookmarks
                .remove_passage_by_id(&del.book_id, &del.item_id);
        }
        cx.notify();
    }

    /// Create an Anki card directly from selected text or a saved bookmark/passage (pre-filling its note).
    pub fn create_anki_card_from_text(
        &mut self,
        text: String,
        context_sentence: Option<String>,
        note: String,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let (lang, book_title) = self
            .store
            .open_book
            .as_ref()
            .map(|b| (b.lang, b.title.clone()))
            .unwrap_or((self.library_lang, String::new()));
        let goes = self.cards_go(lang);
        let profile = self.dict_engine.config.anki.profile(lang);
        if goes == Some(hanstat_review::make::Goes::Anki)
            && (!self.dict_engine.config.anki.enabled || !profile.configured())
        {
            self.push_toast(
                "Configure AnkiConnect deck & note type in Settings → Anki first",
                cx,
            );
            return;
        }
        let sentence = context_sentence
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| trimmed.to_owned());
        let mut cloze = hanstat_reading_core::anki_template::AnkiSentenceCloze::default();
        if let Some(pos) = sentence.find(trimmed) {
            cloze.prefix = sentence[..pos].to_owned();
            cloze.body = trimmed.to_owned();
            cloze.suffix = sentence[pos + trimmed.len()..].to_owned();
            cloze.sentence_byte_range = Some(pos..pos + trimmed.len());
        } else {
            cloze.body = trimmed.to_owned();
            cloze.suffix = sentence;
        }
        let data = AnkiCardData {
            headword: trimmed.to_owned(),
            book_word: trimmed.to_owned(),
            lang,
            typed_definition: note,
            cloze,
            book_title,
            ..Default::default()
        };
        let mut card = self.card_of(data, chapter_idx, para_idx, None);
        card.passage = true;
        self.make_card(card, None, cx);
    }

    /// Import a `.ttf`/`.otf`/`.ttc`/`.otc` font file via file picker into `%LOCALAPPDATA%\hanstat\fonts`.
    pub fn import_user_font_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import Reader Font")
            .add_filter("Fonts", &["ttf", "otf", "ttc", "otc"])
            .pick_file()
        else {
            return;
        };
        match crate::fonts::import_user_font_file(&path) {
            Ok(dest) => {
                let name = dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("font")
                    .to_owned();
                crate::sync_files::note_added("font", &[&name]);
                self.push_toast(format!("Imported font {name} — rescanning…"), cx);
                self.scan_reader_fonts_async(cx);
            }
            Err(e) => {
                self.push_toast(e, cx);
            }
        }
    }

    /// Remove a user-imported font family from `%LOCALAPPDATA%\hanstat\fonts`.
    pub fn remove_user_font(
        &mut self,
        family_name: &str,
        everywhere: bool,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let fam = self
            .reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(family_name))
            .cloned()
            .ok_or("This font is no longer here.")?;
        let removed = crate::fonts::remove_user_font_family(&fam)?;
        crate::sync_files::note_deleted("font", &removed, everywhere);
        self.scan_reader_fonts_async(cx);
        Ok(format!("Removed font “{}”", fam.name))
    }

    /// Effective font size for the currently open book (per-book override if set, else global).
    pub fn effective_reader_font_size(&self) -> f32 {
        let own = self
            .store
            .open_book
            .as_ref()
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.size);
        hanstat_sync::lan::clamp_text_size(own.unwrap_or(self.reader_font_size))
    }

    /// Effective line spacing multiplier for the currently open book.
    pub fn effective_reader_line_height(&self) -> f32 {
        self.store
            .open_book
            .as_ref()
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.line_spacing)
            .unwrap_or(self.reader_line_height)
            .clamp(1.2, 2.6)
    }

    /// Effective horizontal & vertical margin scales (`0.5..=2.0`).
    pub fn effective_reader_margins_hv(&self) -> (f32, f32) {
        let base = self.reader_prefs.margins.clamp(0.5, 2.0);
        let h = self.reader_prefs.margins_h.unwrap_or(base).clamp(0.5, 2.0);
        let v = self.reader_prefs.margins_v.unwrap_or(base).clamp(0.5, 2.0);
        (h, v)
    }

    /// Effective reader theme (honors per-book override, then `"Follow app"`, then selected reader theme).
    pub fn effective_reader_theme(&self) -> crate::theme::ReaderTheme {
        if let Some(ov_id) = self
            .store
            .open_book
            .as_ref()
            .filter(|_| !matches!(self.route, Route::Comics | Route::Review))
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.theme.as_deref())
        {
            return crate::theme::resolve_reader_theme(ov_id, &self.custom_themes);
        }
        if self.reader_prefs.follow_app_theme {
            return self.app_reader_theme();
        }
        crate::theme::resolve_reader_theme(&self.reader_theme_id, &self.custom_themes)
    }

    /// The reader theme with the colours of the app's own theme, for "Follow app theme".
    pub fn app_reader_theme(&self) -> crate::theme::ReaderTheme {
        *crate::theme::reader_theme_by_id(self.store.settings.theme.palette_id(self.system_dark))
    }

    /// Jump directly to a specific `Ctrl+F` search hit (exact chapter, paragraph, and page/slide).
    pub fn jump_to_search_hit(&mut self, hit_idx: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.reader_search_hits.get(hit_idx).cloned() else {
            return;
        };
        if self.reader_back_stack.is_empty()
            && let Some(snap) = self.current_reader_peek_snapshot()
        {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = hit.chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            if chapter_changed {
                b.current_chapter = clamped;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.reader_pending_search_jump = Some(PendingSearchJump {
                chapter: clamped,
                para_idx: hit.para_idx,
                byte_offset: hit.byte_range.start,
            });
            self.reader_search_active_hit = Some(hit_idx);
            self.reader_search_jumps += 1;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            if let Some(tr) = self.reader_translation.take() {
                tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Step to the next (`delta > 0`) or previous (`delta < 0`) search result, wrapping around.
    pub fn step_reader_search_hit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.reader_search_hits.len();
        if len == 0 {
            return;
        }
        let next = match self.reader_search_active_hit {
            Some(cur) => {
                if delta >= 0 {
                    (cur + 1) % len
                } else {
                    (cur + len - 1) % len
                }
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.reader_search_scroll
            .scroll_to_item(next, gpui::ScrollStrategy::Center);
        self.jump_to_search_hit(next, cx);
    }

    /// Decode missing embedded images for chapter `ch_idx` on a background thread
    /// so opening books and turning to illustrated chapters never block the UI thread.
    pub fn ensure_chapter_images_async(&mut self, ch_idx: usize, cx: &mut Context<Self>) {
        let Some((book_id, epub, paths)) = self.store.open_book.as_ref().and_then(|b| {
            b.missing_chapter_image_paths(ch_idx)
                .map(|(epub, paths)| (b.id.clone(), epub, paths))
        }) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { crate::store::decode_chapter_images_blocking(&epub, &paths) })
                .await;
            if decoded.is_empty() {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                if let Some(ob) = &mut app.store.open_book
                    && ob.id == book_id
                {
                    ob.insert_decoded_images(decoded);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn jump_reader_chapter(&mut self, chapter: usize, is_peek: bool, cx: &mut Context<Self>) {
        let peek_snap = if is_peek {
            self.current_reader_peek_snapshot()
        } else {
            None
        };
        let mut need_imgs: Option<usize> = None;
        let should_jump = self.store.open_book.as_ref().is_some_and(|b| {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            clamped != b.current_chapter || !is_peek
        });
        if should_jump {
            if is_peek {
                if let Some(snap) = peek_snap {
                    self.push_reader_back_stack(snap);
                }
            } else {
                self.clear_reader_back_stack();
            }
        }
        if let Some(b) = &mut self.store.open_book {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            if should_jump {
                b.current_chapter = clamped;
                b.current_page = 0;
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = None;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
                self.vn_reveal_start = None;
                self.vn_card_hidden = false;
                self.close_all_popups();
                if let Some(tr) = self.reader_translation.take() {
                    tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if !is_peek {
                    self.save_reading_position();
                }
                cx.notify();
            }
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    pub fn scan_reader_fonts_async(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async { crate::fonts::scan_disk_cjk_fonts_bg() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut fams = crate::fonts::finalize_scanned_fonts(scanned, cx);
                crate::fonts::ensure_prefs_fonts_loaded(&app.reader_prefs, &mut fams, cx);
                if let Some(ref zh_ui) = app.store.settings.chinese_ui_font {
                    let _ = crate::fonts::ensure_reader_font_loaded(&mut fams, zh_ui, cx);
                }
                app.ensure_card_typography_loaded();
                for name in app.review.typography.all_custom_families() {
                    let _ = crate::fonts::ensure_reader_font_loaded(&mut fams, &name, cx);
                }
                app.reader_fonts = fams;
                app.reader_fonts_scanned = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// The 简/繁 button: the first click converts the whole book (in the background, then cached
    /// on disk); later clicks swap between the converted text and the book's own.
    pub fn toggle_reader_script(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if open.script.busy {
            return;
        }
        let id = open.id.clone();
        if open.script.shown {
            crate::script_view::set_shown(open, false);
            self.script_saved.set(&id, false);
            self.after_script_swap(cx);
        } else if open.script.conversion.is_some() {
            crate::script_view::set_shown(open, true);
            self.script_saved.set(&id, true);
            self.after_script_swap(cx);
        } else {
            self.start_script_conversion(true, cx);
        }
    }

    /// Converts the open book and shows it converted; `by_click` also saves the state.
    pub(super) fn start_script_conversion(&mut self, by_click: bool, cx: &mut Context<Self>) {
        let official = self.reader_prefs.official_forms;
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if !open.lang.is_zh() {
            return;
        }
        // Unknown while only the cover is loaded: the job decides from the whole book.
        let direction =
            crate::script_view::book_direction_probing_epub(&open.chapters, open.epub.as_ref());
        let job = crate::script_view::Job::of(open, direction, official);
        open.script.busy = true;
        let id = open.id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { job.run() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(open) = app.store.open_book.as_mut().filter(|b| b.id == id) else {
                    return;
                };
                open.script.busy = false;
                match done {
                    Ok(done) => {
                        open.apply_hydrated_chapters(done.hydrated);
                        open.script.conversion = Some(Arc::new(done.conversion));
                        crate::script_view::set_shown(open, true);
                        if by_click {
                            app.script_saved.set(&id, true);
                        }
                        app.after_script_swap(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// After a book is opened: shows it converted again if it was left that way.
    /// Shows the open book the way its saved (or synced) state says.
    pub fn restore_reader_script(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        let wanted = self.script_saved.shown(&open.id);
        if !open.lang.is_zh() || open.script.busy || open.script.shown == wanted {
            return;
        }
        if !wanted {
            crate::script_view::set_shown(open, false);
            self.after_script_swap(cx);
        } else if open.script.conversion.is_some() {
            crate::script_view::set_shown(open, true);
            self.after_script_swap(cx);
        } else {
            self.start_script_conversion(false, cx);
        }
    }

    /// Official forms (臺, 祕, 瞭解) instead of the common ones in Traditional output.
    pub fn set_script_official_forms(&mut self, official: bool, cx: &mut Context<Self>) {
        if self.reader_prefs.official_forms == official {
            return;
        }
        self.reader_prefs.official_forms = official;
        self.save_reader_prefs();
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        let was_shown = open.script.shown;
        crate::script_view::set_shown(open, false);
        open.script.conversion = None;
        if was_shown {
            self.start_script_conversion(false, cx);
        }
        self.after_script_swap(cx);
    }

    /// The shown text changed: drop what was laid out or found in the old one.
    pub(super) fn after_script_swap(&mut self, cx: &mut Context<Self>) {
        self.reader_pages_cache_key = None;
        self.vn_slides_cache_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if self.reader_search_open {
            let q = self.reader_search_input.read(cx).value.clone();
            if !q.trim().is_empty() {
                self.schedule_reader_search(q, cx);
            }
        }
        cx.notify();
    }
}

//! Opening books and files.

use super::*;

impl YeduApp {
    /// Warm Kiwi or Sudachi on the background executor when opening or reading
    /// a Korean/Japanese book (using that language's forced-name list so the
    /// reader and book analysis share the exact same single-slot instance).
    pub fn prewarm_lang_analyzer(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if lang.is_ko() {
            if self.kiwi_warming
                || hanstat::korean::Analyzer::is_loaded()
                || !hanstat::models::KIWI.is_some_and(|m| m.is_cached())
            {
                return;
            }
            self.kiwi_warming = true;
            let words = crate::stats_engine::user_words_for(Lang::Ko, &self.store.known);
            cx.spawn(async move |this, cx| {
                let ok = cx
                    .background_executor()
                    .spawn(async move { hanstat::korean::Analyzer::shared(&words).is_ok() })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.kiwi_warming = false;
                    if ok {
                        crate::reader_state::invalidate_word_mark_cache();
                        cx.notify();
                    }
                });
            })
            .detach();
        } else if lang.is_ja() {
            if self.sudachi_warming
                || hanstat::japanese::is_loaded()
                || !hanstat::models::SUDACHI.is_cached()
            {
                return;
            }
            self.sudachi_warming = true;
            let words = crate::stats_engine::user_words_for(Lang::Ja, &self.store.known);
            cx.spawn(async move |this, cx| {
                let ok = cx
                    .background_executor()
                    .spawn(async move { hanstat::japanese::shared(&words).is_ok() })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.sudachi_warming = false;
                    if ok {
                        crate::reader_state::invalidate_word_mark_cache();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub fn finish_open_book(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &self.store.open_book {
            self.open_reading_dates(vec![open.id.clone()], false, true, cx);
        }
    }

    pub fn open_path_in_reader(
        &mut self,
        path: &std::path::Path,
        title: Option<&str>,
        navigate_to_reader: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.tts.stop();
        self.tts.clear_error();
        self.reader_tts_playing = false;
        self.flush_reading_session();
        self.store.open_book_from_path(path, None, title)?;
        self.restore_reader_script(cx);
        let (ch_idx, open_lang_slot, rid) = match &self.store.open_book {
            Some(b) => (b.current_chapter, b.lang, b.id.clone()),
            None => return Ok(()),
        };
        self.sync_tts_slot_for_book(open_lang_slot, cx);
        self.reader_pages_cache_key = None;
        self.vn_slides_cache_key = None;
        self.reader_scroll_list = None;
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.close_reader_overlays();
        self.close_all_popups();
        self.clear_reader_back_stack();
        self.reader_note_editor = None;
        self.reader_delete_confirm = None;
        self.dismiss_reader_translation();
        self.reader_revealed_spoilers.clear();
        self.reader_search_hits = Arc::new(Vec::new());
        self.reader_search_norm_query = Arc::new(Vec::new());
        self.reader_search_active_hit = None;
        self.reader_search_searching = false;
        self.reader_pending_search_jump = None;
        self.reader_search_input.update(cx, |inp, cx| {
            inp.set_value("");
            cx.notify();
        });
        self.reader_timer.reset();
        let hist_path = hanstat::history::History::path();
        let prof_path = hanstat::profile::path_in(&hist_path, &rid);
        self.book_word_counts =
            crate::dict_popup::WordCounts::of_single(&prof_path).map(std::sync::Arc::new);
        let open_lang = self
            .store
            .open_book
            .as_ref()
            .map(|b| b.lang)
            .unwrap_or(Lang::Zh);
        if open_lang.is_zh() {
            let user_names: Vec<String> = self.user_names.iter().cloned().collect();
            let pref_kind = self.store.settings.segmenter_kind();
            let prof_for_cutter = prof_path.clone();
            cx.spawn(async move |this, cx| {
                let cutter = cx
                    .background_executor()
                    .spawn(async move {
                        crate::reader_state::build_chinese_cutter_for_book(
                            &prof_for_cutter,
                            &user_names,
                            pref_kind,
                        )
                    })
                    .await;
                let _ = this.update(cx, |_, cx| {
                    crate::reader_state::set_active_chinese_cutter(cutter);
                    cx.notify();
                });
            })
            .detach();
        } else {
            crate::reader_state::set_active_chinese_cutter(None);
            self.prewarm_lang_analyzer(open_lang, cx);
        }
        self.ensure_chapter_images_async(ch_idx, cx);
        self.spawn_hydrate_unloaded_chapters(cx);
        self.trigger_book_analysis(cx);
        if navigate_to_reader {
            self.navigate(Route::Reader, cx);
        }
        Ok(())
    }

    pub fn open_book_in_reader(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.reader_then.take().is_some() {
            crate::reader_state::invalidate_word_mark_cache();
        }
        let switching_book_in_reader = self.route == Route::Reader
            && self.store.open_book.as_ref().is_some_and(|b| b.id != id);
        self.tts.stop();
        self.tts.clear_error();
        self.reader_tts_playing = false;
        self.book_sessions_expanded = false;
        if switching_book_in_reader {
            self.finish_reading_session(false, true, false, cx);
        } else {
            self.flush_reading_session();
        }
        // Fast path: if this exact book is already open in memory, switch straight to Reader!
        if let Some((cur_ch, open_lang_slot)) = self
            .store
            .open_book
            .as_ref()
            .filter(|b| b.id == id)
            .map(|b| (b.current_chapter, b.lang))
        {
            self.sync_tts_slot_for_book(open_lang_slot, cx);
            self.prewarm_lang_analyzer(open_lang_slot, cx);
            self.reader_pages_cache_key = None;
            self.vn_slides_cache_key = None;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_reader_overlays();
            self.clear_reader_back_stack();
            self.reader_note_editor = None;
            self.reader_delete_confirm = None;
            self.dismiss_reader_translation();
            self.reader_timer.reset();
            self.ensure_chapter_images_async(cur_ch, cx);
            if self.full_analysis.as_ref().is_none_or(|a| a.id != id) {
                self.trigger_book_analysis(cx);
            }
            self.navigate(Route::Reader, cx);
            return;
        }
        let (path, rid, title) = match self.store.resolve_book_open_target(id) {
            Ok(t) => t,
            Err(e) => {
                self.push_toast(e, cx);
                return;
            }
        };
        let need_cover = !self.store.covers.contains_key(&rid);
        self.book_open_gen = self.book_open_gen.wrapping_add(1);
        let run_gen = self.book_open_gen;
        let user_names_zh: Vec<String> = self.user_names.iter().cloned().collect();
        let pref_kind = self.store.settings.segmenter_kind();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let book_res = crate::store::load_open_book_blocking(
                        &path,
                        Some(&rid),
                        Some(&title),
                        need_cover,
                    );
                    let hist_path = hanstat::history::History::path();
                    let prof_path = hanstat::profile::path_in(&hist_path, &rid);
                    let word_counts = crate::dict_popup::WordCounts::of_single(&prof_path)
                        .map(std::sync::Arc::new);
                    let chinese_cutter =
                        if book_res.as_ref().is_ok_and(|(open, _)| open.lang.is_zh()) {
                            crate::reader_state::build_chinese_cutter_for_book(
                                &prof_path,
                                &user_names_zh,
                                pref_kind,
                            )
                        } else {
                            None
                        };
                    (book_res, word_counts, chinese_cutter, rid)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.book_open_gen != run_gen {
                    return;
                }
                let (book_res, word_counts, chinese_cutter, rid) = loaded;
                match book_res {
                    Ok((mut open, cover)) => {
                        let ch_idx = open.current_chapter;
                        let open_lang_slot = open.lang;
                        let relocate_warning = open.relocate_warning.take();
                        crate::reader_state::set_active_chinese_cutter(chinese_cutter);
                        app.store.install_open_book(open, cover);
                        if let Some(warn) = relocate_warning {
                            app.push_toast(warn, cx);
                        }
                        app.apply_layout_for_open_book();
                        app.restore_reader_script(cx);
                        app.sync_tts_slot_for_book(open_lang_slot, cx);
                        app.prewarm_lang_analyzer(open_lang_slot, cx);
                        app.reader_pages_cache_key = None;
                        app.reader_scroll_list = None;
                        app.vn_slides_cache_key = None;
                        app.vn_reveal_start = None;
                        app.vn_card_hidden = false;
                        app.close_reader_overlays();
                        if app.review.return_to.is_none() {
                            app.clear_reader_back_stack();
                        }
                        app.reader_note_editor = None;
                        app.reader_delete_confirm = None;
                        app.dismiss_reader_translation();
                        app.reader_revealed_spoilers.clear();
                        app.reader_search_hits = Arc::new(Vec::new());
                        app.reader_search_norm_query = Arc::new(Vec::new());
                        app.reader_search_active_hit = None;
                        app.reader_search_searching = false;
                        app.reader_pending_search_jump = None;
                        app.reader_search_input
                            .update(cx, |inp, _| inp.set_value(""));
                        app.reader_timer.reset();
                        app.book_word_counts = word_counts;
                        app.ensure_chapter_images_async(ch_idx, cx);
                        app.spawn_hydrate_unloaded_chapters(cx);
                        if app.full_analysis.as_ref().is_none_or(|a| a.id != rid) {
                            app.trigger_book_analysis(cx);
                        }
                        app.navigate(Route::Reader, cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn open_book_in_analysis(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.store.open_book.as_ref().is_none_or(|b| b.id != id) {
            self.book_sessions_expanded = false;
        }
        if self.store.open_book.as_ref().is_some_and(|b| b.id == id) {
            self.book_tab = BookTab::Overview;
            self.navigate(Route::Book, cx);
            if self.full_analysis.as_ref().is_none_or(|a| a.id != id) {
                self.trigger_book_analysis(cx);
            }
            return;
        }
        let (path, rid, title) = match self.store.resolve_book_open_target(id) {
            Ok(t) => t,
            Err(e) => {
                self.push_toast(e, cx);
                return;
            }
        };
        let need_cover = !self.store.covers.contains_key(&rid);
        self.book_open_gen = self.book_open_gen.wrapping_add(1);
        let run_gen = self.book_open_gen;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::store::load_open_book_blocking(
                        &path,
                        Some(&rid),
                        Some(&title),
                        need_cover,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.book_open_gen != run_gen {
                    return;
                }
                match res {
                    Ok((open, cover)) => {
                        app.store.install_open_book(open, cover);
                        app.apply_layout_for_open_book();
                        app.restore_reader_script(cx);
                        app.spawn_hydrate_unloaded_chapters(cx);
                        app.book_tab = BookTab::Overview;
                        app.navigate(Route::Book, cx);
                        app.trigger_book_analysis(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn handle_dropped_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        self.open_paths(paths.paths().to_vec(), cx);
    }

    pub(super) fn open_other_paths(
        &mut self,
        all: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = all.first().cloned() else {
            return;
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            // On the page of the cards a text is a table.
            "txt" if self.route == Route::Review => {
                self.bring_cards(crate::review_import::Start::File(path), cx);
            }
            "epub" | "txt" => {
                let extra: Vec<std::path::PathBuf> = all
                    .into_iter()
                    .skip(1)
                    .filter(|p| {
                        p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("epub") || e.eq_ignore_ascii_case("txt")
                        })
                    })
                    .collect();
                self.open_import(path, extra, cx);
            }
            "apkg" | "colpkg" | "csv" | "tsv" => {
                if self.store.settings.review {
                    self.bring_cards(crate::review_import::Start::File(path), cx);
                } else {
                    self.push_toast("Turn on Review in Settings to import cards", cx);
                }
            }
            "zip" => self.import_yomitan_bg(path, false, cx),
            "json" => self.import_yomitan_bg(path, true, cx),
            "hbook" => self.import_hbook_path(path, cx),
            _ => self.push_toast(
                if self.store.settings.comics {
                    "Drop an .epub, .txt, .hbook, comic, Yomitan .zip or collection .json"
                } else {
                    "Drop an .epub, .txt, .hbook, Yomitan .zip or collection .json"
                },
                cx,
            ),
        }
    }

    pub(super) fn open_import(
        &mut self,
        path: std::path::PathBuf,
        extra: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let comics = self.store.settings.comics;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let loaded = crate::store::load_open_book_blocking(&path, None, None, true);
                    let is_epub = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
                    let comic = comics
                        && is_epub
                        && loaded.is_ok()
                        && hanstat::comics::is_comic_epub(&path);
                    loaded.map(|(open, cover)| (open, cover, comic.then_some(path)))
                })
                .await;
            let _ = this.update(cx, |app, cx| match loaded {
                Ok((open, cover, comic)) => {
                    let incoming = IncomingBook::Document(Box::new(open), cover);
                    if let Some(path) = comic {
                        app.comic_epub = Some(ComicEpub {
                            path,
                            incoming,
                            extra,
                        });
                        app.push_modal(ActiveModal::ComicEpub);
                        cx.notify();
                    } else {
                        app.finish_open_import(incoming, extra, cx);
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub(super) fn finish_open_import(
        &mut self,
        incoming: IncomingBook,
        extra: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if extra.is_empty() {
            self.check_duplicate(incoming, cx);
        } else {
            self.finish_manual_import(incoming, None, cx);
            self.enqueue_import_paths(extra, cx);
        }
    }

    pub fn resolve_comic_epub(&mut self, comic: bool, cx: &mut Context<Self>) {
        let Some(pending) = self.comic_epub.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        if comic {
            self.add_comics(vec![pending.path], cx);
            let mut extra = pending.extra;
            if !extra.is_empty() {
                let first = extra.remove(0);
                self.open_import(first, extra, cx);
            }
        } else {
            self.finish_open_import(pending.incoming, pending.extra, cx);
        }
    }

    /// Dropped or picked files: comics go to Comics, the rest where it always
    /// went. A ZIP is looked into first, off the UI thread.
    pub fn open_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let is_ours = |p: &std::path::PathBuf| {
            p.is_dir()
                || hanstat::comics::is_archive(&p.to_string_lossy())
                || p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("mokuro"))
        };
        if paths.iter().any(|p| crate::cover_panel::is_picture_file(p))
            && !paths.iter().any(is_ours)
        {
            self.push_toast("Drop a picture on a book to make it its cover", cx);
            return;
        }
        let comics_on = self.store.settings.comics;
        if !comics_on && paths.iter().any(|p| hanstat::comics::is_comic_file(p)) {
            self.push_toast(
                "Comics are experimental. Turn them on in Settings > Comics.",
                cx,
            );
            return;
        }
        if !comics_on || !paths.iter().any(is_ours) {
            self.open_other_paths(paths, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let sorted = cx
                .background_executor()
                .spawn(async move {
                    let sorted = paths.into_iter().map(|p| (hanstat::comics::sort(&p), p));
                    sorted.collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                use hanstat::comics::Sort;
                let (mut comics, mut others) = (Vec::new(), Vec::new());
                for (sort, path) in sorted {
                    match sort {
                        Sort::Comic => comics.push(path),
                        Sort::Dictionary | Sort::NotOurs => others.push(path),
                        Sort::Unknown => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let text =
                                format!("{name} holds neither a comic nor a Yomitan dictionary");
                            app.push_toast(text, cx);
                        }
                    }
                }
                if !comics.is_empty() {
                    app.add_comics(comics, cx);
                }
                app.open_other_paths(others, cx);
            });
        })
        .detach();
    }

    pub(super) fn check_duplicate(&mut self, incoming: IncomingBook, cx: &mut Context<Self>) {
        let (id, title) = match &incoming {
            IncomingBook::Document(open, _) => (&open.id, open.title.clone()),
            IncomingBook::Package { id, title, .. } => (id, title.clone()),
        };
        let norm = conflict_title(&title);
        if self.store.history.find(id).is_none()
            && !norm.is_empty()
            && let Some(old) = self.store.books.iter().find(|b| {
                // A renamed book is still found by its file's title.
                let own = self.store.file_title(&b.id);
                own.into_iter()
                    .chain([b.title.as_str()])
                    .any(|t| conflict_title(t) == norm)
            })
        {
            self.duplicate_book = Some(DuplicateBook {
                title,
                old_id: old.id.clone(),
                incoming,
            });
            self.push_modal(ActiveModal::DuplicateBook);
            cx.notify();
            return;
        }
        self.finish_manual_import(incoming, None, cx);
    }

    pub fn resolve_duplicate(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Some(pending) = self.duplicate_book.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        match pending.incoming {
            IncomingBook::Document(open, _) if replace => {
                self.start_replacement(&pending.old_id, open.path, cx);
            }
            incoming => {
                self.finish_manual_import(incoming, replace.then_some(pending.old_id), cx);
            }
        }
    }

    pub(super) fn finish_manual_import(
        &mut self,
        incoming: IncomingBook,
        replace: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (open, cover) = match incoming {
            IncomingBook::Document(open, cover) => (open, cover),
            IncomingBook::Package { path, id, .. } => {
                self.install_hbook(path, id, replace, cx);
                return;
            }
        };
        self.flush_reading_session();
        let lang = open.lang;
        self.store.install_open_book(*open, cover);
        self.apply_layout_for_open_book();
        self.restore_reader_script(cx);
        self.spawn_hydrate_unloaded_chapters(cx);
        self.book_tab = BookTab::Overview;
        self.navigate(Route::Book, cx);
        self.analyse_import(replace, cx);
        self.maybe_prompt_new_languages(&[lang], cx);
    }

    pub fn pick_and_open_book(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        cx.notify();
        let comics_on = self.store.settings.comics;
        cx.spawn(async move |this, cx| {
            let comics = hanstat::comics::EXTENSIONS;
            let all = [&["epub", "txt"][..], &comics[..]].concat();
            let mut dialog = rfd::AsyncFileDialog::new();
            if comics_on {
                dialog = dialog
                    .add_filter("Books and comics", &all)
                    .add_filter("Comics", &comics);
            }
            let picked = dialog
                .add_filter("Books (EPUB, TXT)", &["epub", "txt"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            let _ = this.update(cx, |app, cx| app.open_paths(paths, cx));
        })
        .detach();
    }

    /// Background-hydrate any lazy EPUB chapter stubs remaining after initial fast book open
    /// so full-book char counts, TOC, and Ctrl+F search become complete without stalling open.
    pub fn spawn_hydrate_unloaded_chapters(&self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let Some((epub, lang, targets)) = open.unloaded_chapter_targets() else {
            return;
        };
        let book_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let hydrated = cx
                .background_executor()
                .spawn(async move {
                    crate::store::hydrate_unloaded_chapters_blocking(&epub, lang, targets)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ob) = &mut app.store.open_book
                    && ob.id == book_id
                {
                    ob.apply_hydrated_chapters(hydrated);
                    app.save_reading_position();
                    app.store.refresh_reading_summary();
                    if app.reader_search_open {
                        let q = app.reader_search_input.read(cx).value.clone();
                        if !q.trim().is_empty() {
                            app.schedule_reader_search(q, cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

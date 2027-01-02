//! Removing, resetting and exporting books.

use super::*;

impl YeduApp {
    pub fn open_catalogue_modal(&mut self, tab: CatalogueTab, cx: &mut Context<Self>) {
        self.open_menu = None;
        if !self.has_visible_catalogues() {
            cx.notify();
            return;
        }
        let has_zh = self.has_visible_lang(Lang::Zh);
        let has_ko = self.has_visible_lang(Lang::Ko);
        let tab_ok = match tab {
            CatalogueTab::DuChinese => has_zh && self.store.settings.duchinese.enabled,
            CatalogueTab::Jjwxc
            | CatalogueTab::Gongzicp
            | CatalogueTab::Myrics
            | CatalogueTab::SlowChinese => has_zh,
            CatalogueTab::Duru => has_ko,
        };
        let tab = if tab_ok {
            tab
        } else {
            self.default_catalogue_tab()
        };
        self.catalogue_tab = tab;
        self.push_modal(ActiveModal::Catalogues);
        if tab == CatalogueTab::DuChinese {
            self.refresh_duchinese_imported(cx);
            if self.du_entries.is_empty() {
                self.load_duchinese_catalogue(cx);
            } else {
                self.refresh_duchinese_estimates(cx);
            }
        } else if tab == CatalogueTab::Jjwxc && !self.jj_session_checked {
            self.check_jjwxc_session_status(cx);
        } else if tab == CatalogueTab::Gongzicp && !self.cp_session_checked {
            self.check_gongzicp_session_status(cx);
        } else if tab == CatalogueTab::Myrics && !self.my_session_checked {
            self.check_myrics_session_status(cx);
        } else if tab == CatalogueTab::SlowChinese && self.slow_episodes.is_empty() {
            self.load_slow_chinese_catalogue(cx);
        }
        cx.notify();
    }

    pub fn open_reset_book_modal(&mut self, book_id: &str, cx: &mut Context<Self>) {
        self.open_book_stats_reset_modal(book_id, false, cx);
    }

    pub fn open_delete_book_stats_modal(&mut self, book_id: &str, cx: &mut Context<Self>) {
        self.open_book_stats_reset_modal(book_id, true, cx);
    }

    pub(super) fn open_book_stats_reset_modal(
        &mut self,
        book_id: &str,
        from_stats_delete: bool,
        cx: &mut Context<Self>,
    ) {
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        let lib_title = self
            .store
            .books
            .iter()
            .find(|b| b.id == book_id)
            .map(|b| b.title.clone());
        let in_library = lib_title.is_some();
        // A book that has left the Library has only its totals.
        let lang = self
            .store
            .books
            .iter()
            .find(|b| b.id == book_id)
            .map_or(self.library_lang, |b| b.lang);
        let (stats_title, read_secs, read_chars, listen_secs, finished) = rs::with(|st| {
            st.books
                .get(book_id)
                .map(|b| {
                    let t = b.totals();
                    (
                        (!b.title.trim().is_empty()).then(|| b.title.clone()),
                        t.read_secs,
                        t.read_chars,
                        t.listen_secs,
                        b.finished.is_some(),
                    )
                })
                .unwrap_or((None, 0.0, 0, 0.0, false))
        });
        let title = lib_title
            .or(stats_title)
            .unwrap_or_else(|| "this book".to_owned());
        self.reset_book_confirm = Some(ResetBookConfirm {
            id: book_id.to_owned(),
            title,
            read_secs,
            read_chars,
            lang,
            listen_secs,
            finished,
            in_library,
            from_stats_delete,
        });
        self.push_modal(ActiveModal::ResetBookConfirm);
        cx.notify();
    }

    /// Delete a dictionary, font, background or goal sound, after asking where
    /// if that kind of file is synced.
    pub fn ask_delete_file(
        &mut self,
        kind: &'static str,
        id: String,
        title: String,
        cx: &mut Context<Self>,
    ) {
        self.pending_file_delete = Some(FileDelete {
            kind,
            id,
            title,
            everywhere: false,
        });
        if kind == "dict" || crate::sync_files::is_synced(kind) {
            self.push_modal(ActiveModal::DeleteFileConfirm);
            cx.notify();
        } else {
            self.confirm_delete_file(cx);
        }
    }

    pub fn confirm_delete_file(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.pending_file_delete.take() else {
            return;
        };
        if self.active_modal == Some(ActiveModal::DeleteFileConfirm) {
            self.active_modal = self.modal_return.take();
        }
        let done = match f.kind {
            "dict" => self
                .dict_engine
                .delete_dict(&f.id, f.everywhere)
                .map(|()| format!("Deleted dictionary “{}”", f.title)),
            "font" => self.remove_user_font(&f.id, f.everywhere, cx),
            "vn_bg" => self.remove_vn_background(&f.id, f.everywhere, cx),
            _ => {
                self.reset_custom_goal_sound(f.everywhere, cx);
                Ok("Reset daily-goal sound to built-in cheer".to_owned())
            }
        };
        if f.everywhere && done.is_ok() {
            self.trigger_dropbox_sync_soon(cx);
        }
        self.push_toast(done.unwrap_or_else(|e| e), cx);
        cx.notify();
    }

    pub fn is_sync_active(&self) -> bool {
        is_dropbox_connected()
            || self
                .lan_server
                .as_ref()
                .is_some_and(|srv| !srv.paired_peers().is_empty())
    }

    /// Kick off an automatic background Dropbox sync soon after a destructive local sync event
    /// (global book delete, book reset, or stats reset) so peers converge quickly.
    pub fn trigger_dropbox_sync_soon(&mut self, cx: &mut Context<Self>) {
        if !self.dropbox_syncing && self.dropbox_config.auto_sync && is_dropbox_connected() {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
    }

    pub(super) fn apply_remote_sync_tombstones(
        &mut self,
        deleted_book_ids: Vec<String>,
        reset_book_ids: Vec<String>,
        need_bookmarks_reload: bool,
        cx: &mut Context<Self>,
    ) {
        if need_bookmarks_reload {
            self.bookmarks = crate::reader_state::BookmarksStore::load();
        }
        // A 简/繁 switch synced in for the open book.
        self.script_saved = crate::script_view::SavedState::load();
        self.restore_reader_script(cx);
        if !reset_book_ids.is_empty() {
            let reset_set: HashSet<String> = reset_book_ids.into_iter().collect();
            let mut prefs_dirty = false;
            if let Some(pos_map) = self
                .reader_prefs
                .extra
                .get_mut("positions")
                .and_then(|v| v.as_object_mut())
            {
                for bid in &reset_set {
                    if pos_map.remove(bid).is_some() {
                        prefs_dirty = true;
                    }
                }
            }
            if prefs_dirty {
                self.reader_prefs.save();
            }
            if let Some(ob) = &mut self.store.open_book
                && reset_set.contains(&ob.id)
            {
                ob.current_chapter = 0;
                ob.current_page = 0;
                ob.pending_place = None;
            }
            self.store.refresh_reading_summary();
        }
        if !deleted_book_ids.is_empty() {
            let del_set: HashSet<String> = deleted_book_ids.into_iter().collect();
            if let Ok(taken) = self
                .store
                .history
                .take_matching(|e| del_set.contains(&e.id))
                && !taken.is_empty()
            {
                let mut cols_changed = false;
                let mut left_out_changed = false;
                for (_, entry) in &taken {
                    self.store.history.forget(&entry.id);
                    self.store.forget_names(&entry.id);
                    cols_changed |= self.store.columns.forget(&entry.id);
                    left_out_changed |= self.store.left_out.remove(&entry.id);
                }
                let _ = self.store.settings.save();
                if cols_changed {
                    let _ = self.store.columns.save();
                }
                if left_out_changed {
                    self.save_left_out();
                }
                self.store.books.retain(|b| !del_set.contains(&b.id));
                self.lib_selected_ids.retain(|id| !del_set.contains(id));
                if self
                    .full_analysis
                    .as_ref()
                    .is_some_and(|a| del_set.contains(&a.id))
                {
                    self.full_analysis = None;
                }
                if self
                    .store
                    .open_book
                    .as_ref()
                    .is_some_and(|b| del_set.contains(&b.id))
                {
                    self.store.open_book = None;
                    if self.route == Route::Book {
                        self.route = Route::Library;
                    } else if self.route == Route::Reader {
                        self.route = Route::Home;
                    }
                }
                self.store.refresh_reading_summary();
                let n = taken.len();
                let msg = if n == 1 {
                    format!("Removed “{}” (deleted on another device)", taken[0].1.title)
                } else {
                    format!("Removed {n} books deleted on another device")
                };
                self.push_toast(msg, cx);
            }
        }
    }

    pub fn confirm_reset_book(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.reset_book_confirm.take() else {
            return;
        };
        self.active_modal = None;
        self.stats_book_menu = None;
        let reset_ts_ms = hanstat::android_lan_core::tombstones::now_unix_ms()
            .max(rs::max_book_timestamp_ms(&info.id));
        rs::reset_book(&info.id);
        let _ = rs::save();
        let _ = hanstat::android_lan_core::revisions::Revisions::update(|r| r.forget(&info.id));
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
            ts.record_book_reset(&info.id, reset_ts_ms)
        });
        // Clear any legacy position saved in `reader.json`.
        if let Some(pos_map) = self
            .reader_prefs
            .extra
            .get_mut("positions")
            .and_then(|v| v.as_object_mut())
            && pos_map.remove(&info.id).is_some()
        {
            self.reader_prefs.save();
        }
        if let Some(ob) = &mut self.store.open_book
            && ob.id == info.id
        {
            ob.current_chapter = 0;
            ob.current_page = 0;
            ob.pending_place = None;
        }
        self.store.refresh_reading_summary();
        self.trigger_library_recompute(cx);
        self.trigger_dropbox_sync_soon(cx);
        let toast = if info.from_stats_delete {
            format!("Deleted reading stats for “{}”", info.title)
        } else {
            format!("Reset reading data for “{}”", info.title)
        };
        self.push_toast(toast, cx);
    }

    pub(super) fn finalize_pending_book_undo(&mut self, cx: &mut Context<Self>) {
        let Some(PendingBookUndo {
            taken,
            delete_all_devices,
            ..
        }) = self.pending_book_undo.take()
        else {
            return;
        };
        let sync_active = self.is_sync_active();
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut cols_changed = false;
        let mut left_out_changed = false;
        let taken_ids: Vec<String> = taken.iter().map(|(_, e)| e.id.clone()).collect();
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|tombstones| {
            for id in &taken_ids {
                if delete_all_devices || !sync_active {
                    // Always record global delete tombstone unless user explicitly chose "this device only" while sync is active.
                    tombstones.record_book_deleted_all(id, now_ms);
                } else {
                    tombstones.record_book_deleted_local(id);
                }
            }
        });
        for (_, entry) in taken {
            self.store.history.forget(&entry.id);
            self.store.forget_names(&entry.id);
            cols_changed |= self.store.columns.forget(&entry.id);
            left_out_changed |= self.store.left_out.remove(&entry.id);
        }
        let _ = self.store.settings.save();
        if cols_changed {
            let _ = self.store.columns.save();
        }
        if left_out_changed {
            self.save_left_out();
        }
        if delete_all_devices {
            self.trigger_dropbox_sync_soon(cx);
        }
    }

    pub fn request_remove_book_from_library(&mut self, book_id: &str, cx: &mut Context<Self>) {
        let mut ids = HashSet::with_capacity(1);
        ids.insert(book_id.to_owned());
        self.request_remove_books_from_library(&ids, cx);
    }

    pub fn request_remove_books_from_library(
        &mut self,
        book_ids: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        if book_ids.is_empty() {
            return;
        }
        self.home_cover_menu = None;
        self.book_export_open = false;
        let mut targets: Vec<(String, String)> = self
            .store
            .books
            .iter()
            .filter(|b| book_ids.contains(&b.id))
            .map(|b| (b.id.clone(), b.title.clone()))
            .collect();
        if targets.is_empty() {
            for id in book_ids {
                let title = self
                    .store
                    .open_book
                    .as_ref()
                    .filter(|b| &b.id == id)
                    .map(|b| b.title.clone())
                    .unwrap_or_else(|| id.clone());
                targets.push((id.clone(), title));
            }
        }
        self.pending_delete_all_devices = self.is_sync_active();
        self.pending_delete_books = Some(targets);
        self.push_modal(ActiveModal::DeleteBooksConfirm);
        cx.notify();
    }

    pub fn confirm_pending_delete_books(&mut self, cx: &mut Context<Self>) {
        let Some(targets) = self.pending_delete_books.take() else {
            return;
        };
        if self.active_modal == Some(ActiveModal::DeleteBooksConfirm) {
            self.active_modal = self.modal_return.take();
        }
        let delete_all = self.is_sync_active() && self.pending_delete_all_devices;
        let ids: HashSet<String> = targets.into_iter().map(|(id, _)| id).collect();
        self.remove_books_from_library(&ids, delete_all, cx);
    }

    pub fn remove_books_from_library(
        &mut self,
        book_ids: &HashSet<String>,
        delete_all_devices: bool,
        cx: &mut Context<Self>,
    ) {
        if book_ids.is_empty() {
            return;
        }
        self.home_cover_menu = None;
        self.book_export_open = false;
        // Finalize any prior pending undo first.
        self.finalize_pending_book_undo(cx);
        match self
            .store
            .history
            .take_matching(|e| book_ids.contains(&e.id))
        {
            Ok(taken) if !taken.is_empty() => {
                let removed_ids: HashSet<String> =
                    taken.iter().map(|(_, e)| e.id.clone()).collect();
                let toast = if taken.len() == 1 {
                    if delete_all_devices {
                        format!(
                            "Removed “{}” (will delete on all devices)",
                            taken[0].1.title
                        )
                    } else {
                        format!("Removed “{}” from this device", taken[0].1.title)
                    }
                } else if delete_all_devices {
                    format!("Removed {} books (will delete on all devices)", taken.len())
                } else {
                    format!("Removed {} books from this device", taken.len())
                };
                self.store.books.retain(|b| !removed_ids.contains(&b.id));
                self.lib_selected_ids.retain(|id| !removed_ids.contains(id));
                if self
                    .full_analysis
                    .as_ref()
                    .is_some_and(|a| removed_ids.contains(&a.id))
                {
                    self.full_analysis = None;
                }
                if self
                    .store
                    .open_book
                    .as_ref()
                    .is_some_and(|b| removed_ids.contains(&b.id))
                {
                    self.store.open_book = None;
                    if self.route == Route::Book {
                        self.route = Route::Library;
                    } else if self.route == Route::Reader {
                        self.route = Route::Home;
                    }
                }
                self.pending_book_undo = Some(PendingBookUndo {
                    taken,
                    delete_all_devices,
                    until: Instant::now() + Duration::from_secs(8),
                });
                self.store.refresh_reading_summary();
                self.trigger_library_recompute(cx);
                self.push_toast(toast, cx);
            }
            Ok(_) => {}
            Err(e) => self.push_toast(format!("Remove failed: {e}"), cx),
        }
    }

    pub fn undo_remove_book(&mut self, cx: &mut Context<Self>) {
        let Some(PendingBookUndo { taken, .. }) = self.pending_book_undo.take() else {
            return;
        };
        let toast = if taken.len() == 1 {
            format!("Restored “{}”", taken[0].1.title)
        } else {
            format!("Restored {} books", taken.len())
        };
        if let Err(e) = self.store.history.restore_taken(&taken) {
            self.push_toast(format!("Undo failed: {e}"), cx);
            return;
        }
        self.store.rebuild_books_from_history();
        self.trigger_library_recompute(cx);
        self.push_toast(toast, cx);
    }

    pub fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        self.whats_new_since = None;
        self.push_modal(ActiveModal::WhatsNew);
        cx.notify();
    }

    pub fn save_reader_prefs(&mut self) {
        self.save_reader_prefs_inner(true);
    }

    pub fn save_bottom_bar(&mut self) {
        let old = crate::reader_state::ReaderPrefs::load();
        self.reader_prefs.bottom_bar = self.bottom_bar;
        if let Some(backup) = &mut self.reader_global_backup {
            backup.prefs.bottom_bar = self.bottom_bar;
        }
        let mut disk = old.clone();
        disk.bottom_bar = self.bottom_bar;
        disk.save();
        if old.bottom_bar != self.bottom_bar {
            touch_sync_settings(&["reader_prefs"]);
        }
    }

    /// Global reader settings for sync/backup, ignoring any active per-book preset overlay.
    pub(crate) fn global_lan_reader_state(&self) -> LanReaderState {
        if let Some(backup) = &self.reader_global_backup {
            LanReaderState {
                layout: backup.layout_main,
                theme_id: backup.theme_id.clone(),
                font_size: backup.font_size,
                line_height: backup.line_height,
                prefs: backup.prefs.clone(),
            }
        } else {
            LanReaderState {
                layout: self.reader_layout_main,
                theme_id: self.reader_theme_id.clone(),
                font_size: self.reader_font_size,
                line_height: self.reader_line_height,
                prefs: self.reader_prefs.clone(),
            }
        }
    }

    pub(super) fn save_reader_prefs_inner(&mut self, touch_sync_ts: bool) {
        if self.active_book_preset.is_some() {
            // While a book-bound preset is active, in-reader tweaks live in memory
            // (and flag the preset as Modified so the user can Update or Save as new)
            // without overwriting global reader.json defaults.
            return;
        }
        let old = touch_sync_ts.then(crate::reader_state::ReaderPrefs::load);
        let new_spread = matches!(self.reader_layout_main, ReaderLayoutMode::TwoPageSpread);
        let new_vertical = matches!(self.reader_layout_main, ReaderLayoutMode::Vertical);

        self.reader_prefs.theme = self.reader_theme_id.clone();
        self.reader_prefs.size = self.reader_font_size;
        self.reader_prefs.line_spacing = self.reader_line_height;
        self.reader_prefs.spread = new_spread;
        self.reader_prefs.vertical = new_vertical;
        self.reader_prefs.extra.insert(
            "layout_ja".to_owned(),
            serde_json::Value::String(layout_name(self.reader_layout_ja).to_owned()),
        );
        self.reader_prefs.extra.insert(
            "ja_furigana".to_owned(),
            serde_json::Value::String(self.reader_furigana.pref_str().to_owned()),
        );
        let vm = match self.reader_layout_main {
            ReaderLayoutMode::ContinuousScroll => "Scroll",
            ReaderLayoutMode::VisualNovel => "VisualNovel",
            _ => "Pages",
        };
        self.reader_prefs.extra.insert(
            "view_mode".to_owned(),
            serde_json::Value::String(vm.to_owned()),
        );
        let marks_mode = match self.reader_word_highlights {
            WordHighlightMode::Off => "Off",
            WordHighlightMode::UnknownOnly => "Unknown",
            WordHighlightMode::ByAnkiStatus => "Anki",
        };
        let marks_obj = self
            .reader_prefs
            .extra
            .entry("marks".to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let serde_json::Value::Object(map) = marks_obj {
            map.insert(
                "mode".to_owned(),
                serde_json::Value::String(marks_mode.to_owned()),
            );
        }
        self.reader_prefs.bottom_bar = self.bottom_bar;
        self.reader_prefs.save();
        if let Some(old) = old {
            let keys = crate::sync_backend::changed_reader_settings(&old, &self.reader_prefs);
            if !keys.is_empty() {
                touch_sync_settings(&keys);
            }
        }
    }

    pub fn import_hbook_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("夜读 Audio Package (.hbook)", &["hbook", "zip"])
                .pick_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.import_hbook_path(path, cx);
            });
        })
        .detach();
    }

    pub fn import_hbook_path(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    hanstat_media::audio::inspect_hbook(&path).map(|info| IncomingBook::Package {
                        title: package_title(&path, &info.filename),
                        path,
                        id: info.book_id,
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(incoming) => app.check_duplicate(incoming, cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub(super) fn install_hbook(
        &mut self,
        path: std::path::PathBuf,
        expected_id: String,
        replace: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let library_books: Vec<(String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let extracted = cx
                .background_executor()
                .spawn(async move {
                    let info = hanstat_media::audio::inspect_hbook(&path)?;
                    if info.book_id != expected_id { return Err("The selected audio package changed.".to_owned()); }
                    let existing_path = if info.includes_book {
                        None
                    } else {
                        library_books
                            .iter()
                            .find(|(id, p)| id == &info.book_id && p.is_file())
                            .map(|(_, p)| p.clone())
                    };
                    let audio_root = hanstat::models::cache_dir().join("tts");
                    let books_dir = hanstat::models::app_dir().join("books").join(&info.book_id);
                    let res = hanstat_media::audio::import_hbook(
                        &path,
                        &audio_root,
                        &books_dir,
                        existing_path.as_deref(),
                    )?;
                    let book_dest = res
                        .extracted_book_path
                        .or(existing_path)
                        .ok_or_else(|| {
                            format!(
                                "This audio package does not include the book file ({}). Import the matching book first.",
                                res.filename
                            )
                        })?;
                    let (open, cover) = crate::store::load_open_book_blocking(
                        &book_dest,
                        None,
                        None,
                        true,
                    )?;
                    let stem = open.title.clone();
                    Ok::<_, String>((open, cover, stem, res.clip_count as usize))
                })
                .await;
            let _ = this.update(cx, |app, cx| match extracted {
                Ok((open, cover, stem, extracted_clips)) => {
                    let open_lang = open.lang;
                    app.active_modal = None;
                    app.store.install_open_book(open, cover);
                    app.apply_layout_for_open_book();
                    app.restore_reader_script(cx);
                    app.prewarm_lang_analyzer(open_lang, cx);
                    app.spawn_hydrate_unloaded_chapters(cx);
                    app.analyse_import(replace, cx);
                    app.navigate(Route::Reader, cx);
                    let msg = if extracted_clips > 0 {
                        format!("Imported .hbook “{stem}” with {extracted_clips} audio files")
                    } else {
                        format!("Imported .hbook “{stem}”")
                    };
                    app.push_toast(msg, cx);
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_saved_words_csv(&mut self, master: bool, cx: &mut Context<Self>) {
        let (id, default_name, empty) = if master {
            (
                None,
                "master-word-list.csv".to_owned(),
                "No dictionary words saved yet",
            )
        } else {
            let Some(book) = &self.store.open_book else {
                return;
            };
            let title = book
                .title
                .replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_");
            (
                Some(book.id.clone()),
                format!("{title}-saved-words.csv"),
                "No dictionary words saved for this book yet",
            )
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::saved_words::export(id.as_deref()) })
                .await;
            let csv = match result {
                Ok(Some(csv)) => csv,
                Ok(None) => {
                    let _ = this.update(cx, |app, cx| app.push_toast(empty, cx));
                    return;
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.push_toast(format!("Export failed: {e}"), cx)
                    });
                    return;
                }
            };
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await
            else {
                return;
            };
            let path = file.path().to_path_buf();
            let disp = path.display().to_string();
            let result = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, csv) })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_words_csv(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!("{}-words.csv", a.report.title.as_deref().unwrap_or("book"));
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let csv = hanstat::analyze::freq_csv(&report.word_freq, "word");
                    std::fs::write(&path, csv)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_chars_csv(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!("{}-chars.csv", a.report.title.as_deref().unwrap_or("book"));
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let pairs: Vec<(String, u32)> = report
                        .char_freq
                        .iter()
                        .map(|(c, n)| (c.to_string(), *n))
                        .collect();
                    let csv = hanstat::analyze::freq_csv(&pairs, "char");
                    std::fs::write(&path, csv)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_json(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!(
            "{}-report.json",
            a.report.title.as_deref().unwrap_or("book")
        );
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("JSON", &["json"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let json = serde_json::to_string_pretty(&*report)
                        .map_err(|e| format!("Serialize failed: {e}"))?;
                    std::fs::write(&path, json).map_err(|e| format!("Export failed: {e}"))
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_book_unknown_txt(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!(
            "{}-unknown-words.txt",
            a.report.title.as_deref().unwrap_or("book")
        );
        let words: Vec<String> = a
            .report
            .word_freq
            .iter()
            .filter(|(w, _)| !a.knowledge.word(w).is_known())
            .map(|(w, _)| w.clone())
            .collect();
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let count = words.len();
            let body = words.join("\n");
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported {count} unknown words"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn copy_book_unique_words(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let words: Vec<&str> = a.report.word_freq.iter().map(|(w, _)| w.as_str()).collect();
        let n = words.len();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words.join("\n")));
        self.push_toast(format!("Copied {n} unique words to clipboard"), cx);
    }

    pub fn copy_book_unique_chars(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let chars: String = a.report.char_freq.iter().map(|(c, _)| *c).collect();
        let n = a.report.char_freq.len();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(chars));
        self.push_toast(format!("Copied {n} unique characters to clipboard"), cx);
    }

    pub fn export_book_epub_copy(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let id = a.id.clone();
        let src = a.path.clone();
        if !src.is_file() {
            self.push_toast("Source book file not found on disk", cx);
            return;
        }
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("epub")
            .to_owned();
        let is_epub = ext.eq_ignore_ascii_case("epub");
        let effective_title = self
            .store
            .books
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.title.clone())
            .or_else(|| a.report.title.clone())
            .unwrap_or_else(|| "book".to_owned());
        let title_stem = effective_title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let default_name = format!("{title_stem}.{ext}");

        let title_edit = (is_epub
            && self.store.is_renamed(&id)
            && self.store.file_title(&id) != Some(effective_title.as_str()))
        .then(|| effective_title.clone());
        let author_edit = is_epub
            .then(|| {
                self.store
                    .settings
                    .book_authors
                    .get(&id)
                    .filter(|a| a.updated_at > 0)
                    .and_then(|a| {
                        let same_as_file = self
                            .store
                            .file_authors
                            .get(&id)
                            .is_some_and(|f| f == &a.author);
                        (!same_as_file).then(|| a.author.clone())
                    })
            })
            .flatten();
        let series_edit = is_epub
            .then(|| {
                self.store
                    .settings
                    .book_series
                    .get(&id)
                    .filter(|s| s.updated_at > 0)
                    .map(|s| {
                        s.series
                            .as_deref()
                            .map(str::trim)
                            .filter(|n| !n.is_empty())
                            .map(|name| (name.to_owned(), s.series_index_tenths.filter(|&v| v > 0)))
                    })
            })
            .flatten();
        let th = self.theme();

        let rx = cx.prompt_for_new_path(
            src.parent().unwrap_or_else(|| std::path::Path::new(".")),
            Some(&default_name),
        );
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let dest_out = dest.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    if !is_epub {
                        return std::fs::copy(&src, &dest_out)
                            .map(|_| ())
                            .map_err(|e| e.to_string());
                    }
                    let cover_jpeg = match hanstat::covers::store().export_cover(&id) {
                        hanstat::covers::ExportCover::Own => None,
                        hanstat::covers::ExportCover::Picture(bytes) => Some(bytes),
                        hanstat::covers::ExportCover::Card => {
                            Some(crate::book_report_export::render_title_card_jpeg(
                                &id,
                                &effective_title,
                                &th,
                            )?)
                        }
                    };
                    let edits = hanstat::covers::EpubExportEdits {
                        cover_jpeg,
                        title: title_edit,
                        author: author_edit,
                        series: series_edit,
                    };
                    hanstat::covers::export_epub(&src, &dest_out, &edits)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved copy to {}", dest.display()), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn add_selected_user_names(&mut self, words: Vec<String>, cx: &mut Context<Self>) {
        if words.is_empty() {
            return;
        }
        let lang = self
            .full_analysis
            .as_ref()
            .map_or(Lang::Zh, |a| a.book.lang);
        let n = words.len();
        for w in &words {
            self.save_forced_name(lang, w);
            self.user_names.insert(w.clone());
        }
        self.book_sug_selected.clear();
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if let Some(a) = &mut self.full_analysis {
            let set: HashSet<&str> = words.iter().map(String::as_str).collect();
            std::sync::Arc::make_mut(&mut a.suggestions).retain(|c| !set.contains(c.word.as_str()));
        }
        self.push_toast(
            format!("Added {n} name(s) — reanalyse to apply to word counts"),
            cx,
        );
        cx.notify();
    }

    pub fn open_book_analysis_options(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .full_analysis
            .as_ref()
            .map(|a| a.id.clone())
            .or_else(|| self.store.open_book.as_ref().map(|b| b.id.clone()))
        else {
            return;
        };
        let path = self
            .full_analysis
            .as_ref()
            .map(|a| a.path.as_path())
            .or_else(|| {
                self.store
                    .books
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| b.path.as_path())
            })
            .unwrap_or_else(|| std::path::Path::new(""));
        let cur = self.store.settings.inputs_for(path, Some(&id));
        self.book_opts_book_id = Some(id.clone());
        self.book_opts_lang = cur.language;
        self.book_opts_enc = cur.encoding;
        self.book_opts_seg = self.store.settings.book_segmenter_override(&id);
        self.push_modal(ActiveModal::BookAnalysisOptions);
        cx.notify();
    }

    pub fn save_book_analysis_options(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.book_opts_book_id.clone() else {
            return;
        };
        let opts = hanstat::extract::InputOptions {
            encoding: self.book_opts_enc,
            language: self.book_opts_lang,
        };
        self.store.settings.set_inputs_for(&id, opts);
        self.store
            .settings
            .set_segmenter_for(&id, self.book_opts_seg);
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        self.store
            .settings
            .book_inputs_updated
            .insert(id.clone(), now_ms);
        let _ = self.store.settings.save();
        self.active_modal = None;
        self.trigger_book_analysis(cx);
        self.push_toast("Saved per-book analysis options — reanalysing…", cx);
        cx.notify();
    }

    pub fn hide_book_from_recent(&mut self, book_id: &str, cx: &mut Context<Self>) {
        rs::hide_recent(book_id);
        let _ = rs::save();
        self.store.refresh_reading_summary();
        self.push_toast("Removed from Recently read", cx);
    }

    /// The open book's unknown words with their Library counts, frequency
    /// ranks and first paragraphs.
    pub fn export_book_study_list_tsv(&mut self, cx: &mut Context<Self>) {
        let Some(analysis) = self.full_analysis.clone() else {
            return;
        };
        let title = analysis.report.title.clone();
        let library = self.library_ids(analysis.report.lang);
        let known = self.store.known.clone();
        self.save_study_list_tsv(title.as_deref().unwrap_or("book"), cx, move || {
            let (text, count) = crate::stats_engine::study_list_tsv(&analysis, &library, &known);
            (text, count, None)
        });
    }

    /// The words to study before a book of the reading path, with the same
    /// columns as [`Self::export_book_study_list_tsv`].
    pub fn export_path_study_list_tsv(
        &mut self,
        step: crate::stats_engine::PlanStepRow,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.store.history.find(&step.book_id).cloned() else {
            return;
        };
        let lang = self.library_lang;
        let library = self.library_ids(lang);
        let kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known = self.store.known.clone();
        let words = step.study_words;
        self.save_study_list_tsv(&step.title, cx, move || {
            let sources = hanstat::study_list::Sources::load(lang, &library);
            let (text, problem) = sources.library_tsv(&entry, kind, &settings, &known, &words);
            (text, words.len(), problem)
        });
    }

    pub(super) fn library_ids(&self, lang: Lang) -> Vec<String> {
        let books = self.store.books.iter().filter(|b| b.lang == lang);
        books.map(|b| b.id.clone()).collect()
    }

    /// Ask where to save a study list, then make it in the background:
    /// `make` gives the text, its number of words and what is missing from it.
    pub(super) fn save_study_list_tsv(
        &mut self,
        title: &str,
        cx: &mut Context<Self>,
        make: impl FnOnce() -> (String, usize, Option<String>) + Send + 'static,
    ) {
        let default_name = format!("{title}-study-list.tsv");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("TSV study list", &["tsv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.push_toast("Writing the study list…", cx);
            });
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (text, count, problem) = make();
                    std::fs::write(&path, text).map(|()| (count, problem))
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((count, None)) => app.push_toast(format!("Exported {count} words to TSV"), cx),
                Ok((count, Some(e))) => app.push_toast(
                    format!("Exported {count} words to TSV without paragraphs: {e}"),
                    cx,
                ),
                Err(e) => app.push_toast(format!("TSV export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_study_list_txt(
        &mut self,
        book_title: &str,
        words: &[String],
        cx: &mut Context<Self>,
    ) {
        let default_name = format!("{book_title}-study-list.txt");
        let count = words.len();
        let body = words.join("\n");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {count} study words"), cx),
                Err(e) => app.push_toast(format!("Save failed: {e}"), cx),
            });
        })
        .detach();
    }
}

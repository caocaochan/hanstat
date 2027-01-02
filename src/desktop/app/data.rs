//! The data folder, models, updates and style ratings.

use super::*;

impl YeduApp {
    pub fn test_anki_connect(&mut self, cx: &mut Context<Self>) {
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        let shown_url = if url.trim().is_empty() {
            hanstat::anki_connect::DEFAULT_URL
        } else {
            url.trim()
        };
        self.anki_connect_status = Some(format!("Connecting to {shown_url}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { test_anki_connect_blocking(&url, &key) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok((ver, decks)) => {
                        app.anki_connect_status = Some(format!(
                            "Connected (v{ver}) · {} decks available",
                            decks.len()
                        ));
                    }
                    Err(e) => {
                        app.anki_connect_status = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_word_list_dialog(&mut self, cx: &mut Context<Self>) {
        let lang = self.vocab_lang;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Word lists (TXT, CSV)", &["txt", "csv"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            let parsed = cx
                .background_executor()
                .spawn(async move {
                    let mut lists = Vec::with_capacity(paths.len());
                    for path in paths {
                        let wl = hanstat::known::read_list_for(lang, &path)?;
                        lists.push(wl);
                    }
                    Ok::<_, String>(lists)
                })
                .await;
            let _ = this.update(cx, |app, cx| match parsed {
                Ok(lists) if !lists.is_empty() => {
                    let imported_files = lists.len();
                    let mut total_words = 0usize;
                    for wl in lists {
                        total_words += wl.words.len();
                        app.store.known.import_list(lang, wl);
                    }
                    let _ = app.store.known.save();
                    app.trigger_library_recompute(cx);
                    app.push_toast(
                        format!("Imported {total_words} words from {imported_files} list(s)"),
                        cx,
                    );
                }
                Ok(_) => {}
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn open_folder_in_os(path: &std::path::Path) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(path).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }

    pub(super) fn data_dir_busy_reason(&self) -> Option<&'static str> {
        if self.model_downloading.is_some() {
            Some("Wait for the model download to finish before moving the data folder.")
        } else if self.dropbox_syncing || self.dropbox_cloud_busy_id.is_some() {
            Some("Wait for Dropbox sync to finish before moving the data folder.")
        } else if self.book_analyzing || self.batch_status.is_some() {
            Some("Wait for book analysis to finish before moving the data folder.")
        } else if self.style_rater.is_some() {
            Some("Wait for writing-style rating to finish before moving the data folder.")
        } else if self.dict_importing
            || self.dict_checking_updates
            || !self.dict_updating_ids.is_empty()
        {
            Some("Wait for dictionary imports and updates to finish before moving the data folder.")
        } else if self.vd_busy {
            Some("Wait for voice synthesis to finish before moving the data folder.")
        } else if self.update_installing {
            Some("Wait for the update install to finish before moving the data folder.")
        } else if self.du_loading
            || !self.du_downloading.is_empty()
            || self.slow_loading
            || self.jj_loading
            || self.jj_downloading
            || self.jj_signing_in
        {
            Some("Wait for the catalogue operation to finish before moving the data folder.")
        } else {
            None
        }
    }

    /// Open a native folder picker to choose a custom data folder and move all
    /// existing data there.
    pub fn choose_custom_data_dir(&mut self, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some() {
            return;
        }
        if let Some(reason) = self.data_dir_busy_reason() {
            self.data_dir_error = Some(reason.to_owned());
            self.push_toast(reason, cx);
            cx.notify();
            return;
        }
        let current = hanstat::models::app_dir();
        let initial_dir = current
            .parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf);
        cx.spawn(async move |this, cx| {
            let mut dialog = rfd::AsyncFileDialog::new().set_title("Choose custom data folder");
            if let Some(dir) = initial_dir {
                dialog = dialog.set_directory(dir);
            }
            let Some(handle) = dialog.pick_folder().await else {
                return;
            };
            let picked = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.begin_data_dir_move(picked, cx);
            });
        })
        .detach();
    }

    /// Move all existing data back to the default OS app data folder and clear
    /// the custom data folder override.
    pub fn reset_custom_data_dir(&mut self, cx: &mut Context<Self>) {
        if !hanstat::data_dir::is_custom() {
            return;
        }
        self.begin_data_dir_move(hanstat::data_dir::default_app_dir(), cx);
    }

    pub(super) fn reload_dict_engine_bg(&mut self, cx: &mut Context<Self>) {
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let loaded =
                cx.background_executor()
                    .spawn(async move {
                        crate::dict_popup::load_dict_engine_blocking(freq_sort.as_deref())
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_engine.install_loaded(loaded);
                app.notify_dict_popup(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn begin_data_dir_move(
        &mut self,
        target: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.data_dir_moving.is_some() {
            return;
        }
        if let Some(reason) = self.data_dir_busy_reason() {
            self.data_dir_error = Some(reason.to_owned());
            self.push_toast(reason, cx);
            cx.notify();
            return;
        }
        if hanstat::data_dir::same_path(&target, &hanstat::models::app_dir()) {
            self.data_dir_error = None;
            self.push_toast("That is already the active data folder", cx);
            cx.notify();
            return;
        }

        self.data_dir_error = None;
        self.data_dir_moving = Some(DataDirMoveState {
            target: target.clone(),
            progress: hanstat::data_dir::MoveProgress::default(),
        });

        // Quiesce active I/O and release open file handles (EPUBs, memory-mapped
        // dictionaries, LAN server) before transferring files on disk.
        self.tts.stop();
        self.save_reading_position();
        self.flush_reading_session();
        if self.comic.is_some() {
            self.exit_comic(cx);
        }
        // The browser holds files of the folder open.
        self.web.page = None;
        self.bili.close_finder();
        let reopen_book_id = self.store.open_book.as_ref().map(|b| b.id.clone());
        self.store.open_book = None;
        self.lan_server = None;
        self.dict_engine.unload();
        self.close_all_popups();
        cx.notify();

        let shared_prog = std::sync::Arc::new(std::sync::Mutex::new(
            hanstat::data_dir::MoveProgress::default(),
        ));
        let done_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let prog_bg = std::sync::Arc::clone(&shared_prog);
        let prog_poll = std::sync::Arc::clone(&shared_prog);
        let done_poll = std::sync::Arc::clone(&done_flag);

        cx.spawn(async move |this, cx| {
            let poller = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    while !done_poll.load(std::sync::atomic::Ordering::Acquire) {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let snap = prog_poll.lock().ok().map(|g| g.clone());
                        if let Some(p) = snap {
                            let ok = this.update(cx, |app, cx| {
                                if let Some(st) = &mut app.data_dir_moving
                                    && st.progress != p
                                {
                                    st.progress = p;
                                    cx.notify();
                                }
                            });
                            if ok.is_err() {
                                break;
                            }
                        }
                    }
                }
            });

            let res = cx
                .background_executor()
                .spawn(async move {
                    // A LAN sync that was cut off just now may still be ending.
                    let _turn = loop {
                        match hanstat::android_lan_core::transport::Turn::try_take() {
                            Some(turn) => break turn,
                            None => std::thread::sleep(Duration::from_millis(100)),
                        }
                    };
                    hanstat::saver::flush();
                    hanstat::reading_stats::close_connection();
                    hanstat::tts_core::local::shutdown();
                    hanstat::llm::shutdown();
                    hanstat::ocr::shutdown();
                    hanstat::korean::Analyzer::unload();
                    hanstat::japanese::unload();
                    hanstat::data_dir::migrate_to(&target, |p| {
                        if let Ok(mut g) = prog_bg.lock() {
                            *g = p.clone();
                        }
                    })
                })
                .await;

            done_flag.store(true, std::sync::atomic::Ordering::Release);
            drop(poller);

            let _ = this.update(cx, |app, cx| {
                app.data_dir_moving = None;
                match res {
                    Ok(moved) => {
                        hanstat::reading_stats::reload_from_disk();
                        let old_covers = std::mem::take(&mut app.store.covers);
                        app.store = YeduStore::load();
                        app.store.covers = old_covers;
                        app.plan_settings = app.store.plan_settings.clone();
                        app.bookmarks = crate::reader_state::BookmarksStore::load();
                        app.reader_prefs = crate::reader_state::ReaderPrefs::load();
                        app.custom_themes = crate::theme::load_custom_themes();
                        app.reader_presets = crate::presets::ReaderPresetsStore::load();
                        app.mascot_custom_lines = load_custom_lines();
                        app.dropbox_config = load_dropbox_config();
                        crate::sync_status::reload();
                        app.reader_fonts_scanned = false;
                        app.scan_reader_fonts_async(cx);
                        #[cfg(feature = "lastingtales")]
                        {
                            app.lt.store = hanstat::lastingtales::store::Store::load();
                        }
                        let tts_cfg = crate::tts_engine::TtsConfig::load();
                        app.tts_pause_for_popup = tts_cfg.pause_for_popup;
                        app.tts.apply_loaded_config(tts_cfg);
                        app.dict_engine.config = crate::dict_popup::PopupConfig::load();
                        app.dict_engine.modifier = app.dict_engine.config.lookup_key;
                        app.reload_dict_engine_bg(cx);
                        app.init_lan_sync_async(cx);
                        app.load_missing_covers_async(cx);
                        app.trigger_library_recompute(cx);
                        app.reload_comics(None, cx);
                        if app.route == Route::Reader
                            && let Some(bid) = reopen_book_id
                        {
                            app.open_book_in_reader(&bid, cx);
                        }
                        if !moved.cleanup_warnings.is_empty() {
                            app.data_dir_error = Some(format!(
                                "Data moved, but some old files could not be removed:\n{}",
                                moved.cleanup_warnings.join("\n")
                            ));
                        } else {
                            app.data_dir_error = None;
                        }
                        let msg = if moved.is_custom {
                            format!("Data folder moved to {}", moved.new_dir.display())
                        } else {
                            format!("Data folder reset to default ({})", moved.new_dir.display())
                        };
                        app.push_toast(msg, cx);
                    }
                    Err(err) => {
                        app.data_dir_error = Some(err.clone());
                        app.reload_dict_engine_bg(cx);
                        app.init_lan_sync_async(cx);
                        if app.route == Route::Reader
                            && let Some(bid) = reopen_book_id
                        {
                            app.open_book_in_reader(&bid, cx);
                        }
                        app.push_toast(format!("Could not move data folder: {err}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_model_bg(
        &mut self,
        model: &'static hanstat::models::Model,
        cx: &mut Context<Self>,
    ) {
        self.download_models_bg(vec![model], cx);
    }

    /// One after the other; a failure drops the rest.
    pub fn download_models_bg(
        &mut self,
        mut models: Vec<&'static hanstat::models::Model>,
        cx: &mut Context<Self>,
    ) {
        if self.model_downloading.is_some() || models.is_empty() {
            return;
        }
        let model = models.remove(0);
        let title = model.title.to_owned();
        self.model_downloading = Some(title.clone());
        self.push_toast(format!("Downloading {title}…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { model.ensure(&|_, _| {}) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.model_downloading = None;
                app.tts.config.local_models_ready = hanstat::models::QWEN_TTS.is_cached()
                    && hanstat::models::QWEN_TTS_MODEL.is_cached()
                    && hanstat::models::QWEN_TTS_CODEC.is_cached();
                match res {
                    Ok(_) => {
                        app.push_toast(format!("Downloaded {title}"), cx);
                        if hanstat::models::FONT_DOWNLOADS
                            .iter()
                            .any(|f| f.model.id == model.id)
                        {
                            app.scan_reader_fonts_async(cx);
                        }
                        let upgraded_lang = if model.id == hanstat::models::LTP.id {
                            Some(Lang::Zh)
                        } else if hanstat::models::KIWI
                            .as_ref()
                            .is_some_and(|k| k.id == model.id)
                        {
                            Some(Lang::Ko)
                        } else if model.id == hanstat::models::SUDACHI.id {
                            Some(Lang::Ja)
                        } else {
                            None
                        };
                        if upgraded_lang == Some(Lang::Ko) {
                            std::thread::spawn(hanstat::models::remove_older_kiwi);
                        }
                        if let Some(lang) = upgraded_lang {
                            crate::reader_state::invalidate_word_mark_cache();
                            if app.store.open_book.as_ref().is_some_and(|b| b.lang == lang) {
                                app.trigger_book_analysis(cx);
                            }
                            app.trigger_library_recompute(cx);
                        }
                        if hanstat::models::is_ocr(model) && models.is_empty() {
                            app.comic_engine_changed();
                        }
                        app.download_models_bg(models, cx);
                    }
                    Err(e) => app.push_toast(format!("Download failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_model_now(
        &mut self,
        model: &'static hanstat::models::Model,
        cx: &mut Context<Self>,
    ) {
        if hanstat::models::is_ocr(model) {
            hanstat::ocr::shutdown();
        } else if hanstat::models::KIWI
            .as_ref()
            .is_some_and(|k| k.id == model.id)
        {
            hanstat::korean::Analyzer::unload();
        } else if model.id == hanstat::models::SUDACHI.id {
            hanstat::japanese::unload();
        }
        match model.delete() {
            Ok(()) => {
                self.tts.config.local_models_ready = hanstat::models::QWEN_TTS.is_cached()
                    && hanstat::models::QWEN_TTS_MODEL.is_cached()
                    && hanstat::models::QWEN_TTS_CODEC.is_cached();
                self.push_toast(format!("Removed {}", model.title), cx);
                if hanstat::models::FONT_DOWNLOADS
                    .iter()
                    .any(|f| f.model.id == model.id)
                {
                    self.scan_reader_fonts_async(cx);
                }
            }
            Err(e) => self.push_toast(format!("Delete failed: {e}"), cx),
        }
    }

    pub fn check_for_updates_bg(&mut self, cx: &mut Context<Self>) {
        self.check_for_updates_inner(false, cx);
    }

    pub(super) fn check_for_updates_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.update_installing || self.update_checking {
            return;
        }
        self.update_checking = true;
        if !silent {
            self.update_status = Some("Checking GitHub Releases…".to_owned());
            self.pending_update = None;
            self.update_ready = false;
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { hanstat::update::check() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.update_checking = false;
                match res {
                    Ok(Some(rel)) => {
                        if let Some((installed_ver, installed_tag)) = &app.installed_update
                            && rel.version <= *installed_ver
                        {
                            app.pending_update = None;
                            app.update_status = Some(format!(
                                "Installed {}! Restart 夜读 to launch the new version.",
                                format_update_tag(installed_tag)
                            ));
                        } else {
                            app.update_status = Some(format!(
                                "Update available: {} (current v{})",
                                format_update_tag(&rel.tag),
                                hanstat::update::version_string(),
                            ));
                            app.pending_update = Some(rel);
                            app.prepare_pending_update_bg(cx);
                        }
                    }
                    Ok(None) => {
                        app.pending_update = None;
                        if !silent {
                            if let Some((_, installed_tag)) = &app.installed_update {
                                app.update_status = Some(format!(
                                    "Installed {}! Restart 夜读 to launch the new version.",
                                    format_update_tag(installed_tag)
                                ));
                            } else {
                                app.update_status = Some(format!(
                                    "Up to date (v{})",
                                    hanstat::update::version_string()
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        if !silent {
                            app.update_status = Some(format!("Update check failed: {e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install_pending_update_bg(&mut self, restart_after: bool, cx: &mut Context<Self>) {
        if self.update_installing {
            if restart_after && !self.update_restart_after {
                self.update_restart_after = true;
                cx.notify();
            }
            return;
        }
        let Some(rel) = self.pending_update.clone() else {
            return;
        };
        if let Some(reason) = hanstat::update::disabled_reason() {
            self.update_status = Some(reason);
            cx.notify();
            return;
        }
        let vtag = format_update_tag(&rel.tag);
        self.update_installing = true;
        self.update_restart_after = restart_after;
        self.update_status = Some(format!("Downloading {vtag}…"));
        if !self.update_preparing {
            self.update_progress = Arc::default();
            self.update_progress.set(0, rel.size);
        }
        self.update_install_stage = Some(self.update_progress.stage());
        cx.notify();
        self.watch_update_progress(vtag, cx);
        // Else `prepare_pending_update_bg` goes on from here when it is done.
        if !self.update_preparing {
            self.run_update(rel, cx);
        }
    }

    /// Download the patch of a newer release without being asked, so that
    /// installing it takes a moment. Only with automatic updates on, and not
    /// on a metered connection (see `hanstat::update::prepare_by_itself`).
    fn prepare_pending_update_bg(&mut self, cx: &mut Context<Self>) {
        if self.update_preparing || self.update_installing || self.update_ready {
            return;
        }
        let Some(rel) = self.pending_update.clone().filter(|r| r.has_patch()) else {
            return;
        };
        if !hanstat::update::Settings::load().auto_update
            || hanstat::update::disabled_reason().is_some()
        {
            return;
        }
        self.update_preparing = true;
        self.update_progress = Arc::default();
        self.update_progress.set(0, rel.size);
        let progress = self.update_progress.clone();
        cx.spawn(async move |this, cx| {
            let tag = rel.tag.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    hanstat::update::prepare_by_itself(&rel, &|done, total| {
                        progress.set(done, total)
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.update_preparing = false;
                let same = app.pending_update.as_ref().is_some_and(|r| r.tag == tag);
                match res {
                    Ok(ready) => app.update_ready = ready && same,
                    // The update is offered all the same, in full.
                    Err(e) => {
                        eprintln!("夜读: update {tag}: {e}");
                        if let Some(rel) = app.pending_update.as_mut().filter(|_| same) {
                            rel.drop_patch();
                        }
                    }
                }
                if app.update_installing {
                    // Asked for meanwhile.
                    if let Some(rel) = app.pending_update.clone() {
                        app.run_update(rel, cx);
                    }
                } else if !same {
                    app.prepare_pending_update_bg(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Show the progress of the running update, at most 10 times a second.
    fn watch_update_progress(&mut self, vtag: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut last_stage: Option<UpdateInstallStage> = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if !app.update_installing {
                            return false;
                        }
                        let stage = app.update_progress.stage();
                        if last_stage != Some(stage) {
                            last_stage = Some(stage);
                            app.update_install_stage = Some(stage);
                            app.update_status = Some(match stage {
                                UpdateInstallStage::Downloading { done, total } if total > 0 => {
                                    let pct = ((done as f64 / total as f64) * 100.0).round() as u32;
                                    format!(
                                        "Downloading {vtag}… {:.1} / {:.1} MB ({pct}%)",
                                        done as f64 / (1024.0 * 1024.0),
                                        total as f64 / (1024.0 * 1024.0),
                                    )
                                }
                                UpdateInstallStage::Downloading { .. } => {
                                    format!("Downloading {vtag}…")
                                }
                                UpdateInstallStage::Installing => {
                                    format!("Installing {vtag}…")
                                }
                            });
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Get what is missing of `rel` and install it.
    fn run_update(&mut self, rel: hanstat::update::Release, cx: &mut Context<Self>) {
        let progress = self.update_progress.clone();
        cx.spawn(async move |this, cx| {
            let rel_version = rel.version;
            let tag = rel.tag.clone();
            let vtag = format_update_tag(&tag);
            let res = cx
                .background_executor()
                .spawn(async move {
                    hanstat::update::update(&rel, &|done, total| progress.set(done, total), &|| {
                        progress.installing.store(true, Ordering::Relaxed)
                    })
                })
                .await;

            let restart_args: Option<&'static [&'static str]> = this
                .update(cx, |app, cx| {
                    app.update_installing = false;
                    app.update_install_stage = None;
                    app.update_ready = false;
                    let should_restart = std::mem::take(&mut app.update_restart_after);
                    match res {
                        Ok(()) => {
                            app.pending_update = None;
                            app.installed_update = Some((rel_version, tag.clone()));
                            app.update_status = Some(format!(
                                "Installed {vtag}! Restart 夜读 to launch the new version."
                            ));
                            if should_restart {
                                app.open_menu = None;
                                Some(app.restart_launch_args())
                            } else {
                                app.push_toast(
                                    format!(
                                        "Update {vtag} installed — click the version bar to restart"
                                    ),
                                    cx,
                                );
                                cx.notify();
                                None
                            }
                        }
                        Err(e) => {
                            app.update_status = Some(format!("Install failed: {e}"));
                            app.push_toast(format!("Update install failed: {e}"), cx);
                            cx.notify();
                            None
                        }
                    }
                })
                .unwrap_or(None);

            if let Some(args) = restart_args {
                // Persist window bounds outside the `YeduApp` entity borrow to avoid re-entrancy.
                let _ = cx.update(|cx| {
                    for handle in cx.windows() {
                        let _ = handle.update(cx, |_, win, _| {
                            crate::store::persist_window_bounds(win);
                        });
                    }
                });
                let _ = this.update(cx, |app, cx| {
                    app.finish_restart(args, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn restart_launch_args(&self) -> &'static [&'static str] {
        match self.route {
            Route::Library => &["--tab", "library"],
            Route::Comics => &["--tab", "comics"],
            Route::Review => &["--tab", "review"],
            _ => &[],
        }
    }

    pub fn restart_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        crate::store::persist_window_bounds(window);
        let args = self.restart_launch_args();
        self.finish_restart(args, cx);
    }

    pub(super) fn finish_restart(&mut self, args: &[&str], cx: &mut Context<Self>) {
        self.tts.stop();
        self.save_reading_position();
        if let Some(save) = self.comic_place() {
            save();
        }
        self.save_comic_clock();
        self.flush_reading_session();
        hanstat::reading_stats::flush();
        hanstat::saver::flush();
        hanstat::tts_core::local::shutdown();
        hanstat::llm::shutdown();
        hanstat::ocr::shutdown();
        hanstat::korean::Analyzer::unload();
        hanstat::japanese::unload();
        self.lan_server = None;

        match hanstat::update::relaunch(args) {
            Ok(()) => {
                cx.quit();
            }
            Err(e) => {
                self.update_status = Some(format!("Restart failed: {e}"));
                self.push_toast(format!("Restart failed: {e}"), cx);
                cx.notify();
            }
        }
    }

    pub fn start_style_rating_bg(&mut self, cx: &mut Context<Self>) {
        self.start_style_rating_bg_inner(false, cx);
    }

    pub(super) fn start_style_rating_bg_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.style_rater.is_some() {
            return;
        }
        let (style_store, _) = hanstat::style::Store::load();
        let hist_path = hanstat::history::History::path();
        let books_dir = hanstat::books::dir_in(&hist_path);
        let jobs: Vec<hanstat::style::Job> = self
            .store
            .books
            .iter()
            .filter(|b| style_store.get_for(&b.id, b.lang).is_none())
            .filter_map(|b| {
                let path =
                    hanstat::books::stored(&books_dir, &b.id).unwrap_or_else(|| b.path.clone());
                path.is_file().then(|| hanstat::style::Job {
                    id: b.id.clone(),
                    path,
                    title: b.title.clone(),
                    lang: b.lang,
                })
            })
            .collect();
        if jobs.is_empty() {
            if !silent {
                self.push_toast("All books in your library are already rated", cx);
            }
            return;
        }
        let n = jobs.len();
        let rater = hanstat::style::Rater::new(|| {});
        for job in jobs {
            rater.push(job, false);
        }
        self.style_rater = Some(rater);
        self.style_rater_status = Some(format!("Queued {n} book(s) for Qwen3.5-4B style rating…"));
        if !silent {
            self.push_toast(
                format!("Started AI writing-style rating for {n} book(s)"),
                cx,
            );
        }
    }

    pub fn stop_style_rating(&mut self, cx: &mut Context<Self>) {
        self.style_rater = None;
        self.style_rater_status = Some("Style rating stopped".to_owned());
        self.push_toast("Stopped writing-style rating", cx);
    }

    pub fn poll_style_rater(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(rater) = self.style_rater.as_ref() else {
            return false;
        };
        let outcomes = rater.take();
        let phase = rater.phase();
        let pending = rater.pending();
        let mut changed = false;

        if !outcomes.is_empty() {
            let (mut style_store, _) = hanstat::style::Store::load();
            let mut rated_n = 0usize;
            for out in outcomes {
                if let hanstat::style::Outcome::Rated(id, rating) = out {
                    style_store.insert(id, rating);
                    rated_n += 1;
                }
            }
            if rated_n > 0 {
                let _ = style_store.save();
                crate::views::modals::invalidate_style_store_cache();
                if pending == 0 || self.style_recompute_at.elapsed() >= Duration::from_secs(3) {
                    self.style_recompute_at = Instant::now();
                    self.trigger_library_recompute(cx);
                }
            }
            changed = true;
        }

        let next_status = match phase {
            hanstat::style::Phase::Idle if pending == 0 => {
                self.style_rater = None;
                Some("Finished rating queued books".to_owned())
            }
            hanstat::style::Phase::Idle => Some(format!("{pending} book(s) queued…")),
            hanstat::style::Phase::Downloading { done, total } => {
                let pct = if total > 0 {
                    (done as f64 / total as f64 * 100.0).min(100.0)
                } else {
                    0.0
                };
                Some(format!("Downloading Qwen3.5-4B ({pct:.0}%)…"))
            }
            hanstat::style::Phase::WaitingForMemory(w) => Some(format!("Waiting for memory: {w}")),
            hanstat::style::Phase::Starting => Some("Starting local llama.cpp server…".to_owned()),
            hanstat::style::Phase::Rating { title, left } => {
                Some(format!("Rating “{title}” ({left} remaining)…"))
            }
            hanstat::style::Phase::Failed(e) => {
                self.style_rater = None;
                Some(format!("Failed: {e}"))
            }
            hanstat::style::Phase::Paused(w) => Some(w),
        };
        if self.style_rater_status != next_status {
            self.style_rater_status = next_status;
            changed = true;
        }
        changed
    }
}

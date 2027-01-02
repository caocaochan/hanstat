//! The setup wizard and what happens at start.

use super::*;

impl YeduApp {
    /// Languages visible across the Desktop UI: `studied_languages` unioned with
    /// languages present in the Library and any scope-specific `extra` languages.
    /// Falls back to `Lang::ALL` only when all sources are empty.
    pub fn visible_languages(&self, extra: &[Lang]) -> Vec<Lang> {
        let mut combined = self.store.book_langs();
        for &l in extra {
            if !combined.contains(&l) {
                combined.push(l);
            }
        }
        self.store.settings.visible_languages(&combined)
    }

    pub fn has_visible_lang(&self, lang: Lang) -> bool {
        self.visible_languages(&[]).contains(&lang)
    }

    pub fn has_visible_cjk(&self) -> bool {
        let v = self.visible_languages(&[]);
        v.contains(&Lang::Zh) || v.contains(&Lang::Ja) || v.contains(&Lang::Ko)
    }

    pub fn has_visible_latin(&self) -> bool {
        let v = self.visible_languages(&[]);
        v.iter()
            .any(|l| matches!(l, Lang::En | Lang::De | Lang::Fr | Lang::Es | Lang::Id))
    }

    pub fn has_visible_gender_lang(&self) -> bool {
        let v = self.visible_languages(&[]);
        v.iter()
            .any(|l| matches!(l, Lang::De | Lang::Fr | Lang::Es))
    }

    pub fn has_visible_catalogues(&self) -> bool {
        self.has_visible_lang(Lang::Zh) || self.has_visible_lang(Lang::Ko)
    }

    pub fn visible_voice_slots(&self) -> Vec<crate::tts_engine::VoiceLangSlot> {
        let vis = self.visible_languages(&[]);
        crate::tts_engine::VoiceLangSlot::ALL
            .into_iter()
            .filter(|s| vis.contains(&s.lang()))
            .collect()
    }

    pub fn default_catalogue_tab(&self) -> CatalogueTab {
        if self.has_visible_lang(Lang::Zh) {
            if self.store.settings.duchinese.enabled {
                CatalogueTab::DuChinese
            } else {
                CatalogueTab::Jjwxc
            }
        } else if self.has_visible_lang(Lang::Ko) {
            CatalogueTab::Duru
        } else if self.store.settings.duchinese.enabled {
            CatalogueTab::DuChinese
        } else {
            CatalogueTab::Jjwxc
        }
    }

    /// Clamp all active UI language selections after `studied_languages` changes
    /// so removed languages never remain pinned in tabs, modals, or pickers.
    pub fn clamp_language_selections(&mut self) -> bool {
        let vis = self.visible_languages(&[]);
        let fallback = vis.first().copied().unwrap_or(Lang::Zh);
        let mut settings_dirty = false;
        if !vis.contains(&self.library_lang) {
            self.library_lang = fallback;
            self.library_all_langs = false;
            self.lib_selected_ids.clear();
            self.store.settings.set_library_lang(fallback);
            settings_dirty = true;
        }
        if !vis.contains(&self.vocab_lang) {
            self.vocab_lang = fallback;
        }
        let anki = &self.dict_engine.config.anki;
        if !vis.contains(&self.anki_card_lang)
            && !(anki.enabled && anki.profile(self.anki_card_lang).configured())
        {
            self.anki_card_lang = fallback;
        }
        if !vis.contains(&self.tts.config.active_slot.lang()) {
            let slot = crate::tts_engine::VoiceLangSlot::from_lang(fallback);
            self.tts.config = crate::tts_engine::TtsConfig::load_for_slot(slot);
        }
        if !vis.contains(&self.vd_lang) {
            self.vd_lang = fallback;
        }
        let cur_script_vis = match self.review.typo_ui.script {
            hanstat_review::typography::ScriptKey::ZhHans
            | hanstat_review::typography::ScriptKey::ZhHant => vis.contains(&Lang::Zh),
            hanstat_review::typography::ScriptKey::Ja => vis.contains(&Lang::Ja),
            hanstat_review::typography::ScriptKey::Ko => vis.contains(&Lang::Ko),
            hanstat_review::typography::ScriptKey::Latin => vis
                .iter()
                .any(|l| matches!(l, Lang::En | Lang::De | Lang::Fr | Lang::Es | Lang::Id)),
        };
        if !cur_script_vis {
            self.review.typo_ui.script =
                hanstat_review::typography::ScriptKey::of(Some(fallback), false);
        }
        let cat_ok = match self.catalogue_tab {
            CatalogueTab::DuChinese => {
                self.has_visible_lang(Lang::Zh) && self.store.settings.duchinese.enabled
            }
            CatalogueTab::Jjwxc
            | CatalogueTab::Gongzicp
            | CatalogueTab::Myrics
            | CatalogueTab::SlowChinese => self.has_visible_lang(Lang::Zh),
            CatalogueTab::Duru => self.has_visible_lang(Lang::Ko),
        };
        if !cat_ok {
            self.catalogue_tab = self.default_catalogue_tab();
        }
        if !self.has_visible_lang(Lang::Zh) && self.web.section == crate::web_tab::Section::Bilibili
        {
            self.web.section = crate::web_tab::Section::Mine;
        }
        settings_dirty
    }

    pub fn open_setup_wizard(
        &mut self,
        mode: crate::views::wizard::WizardMode,
        cx: &mut Context<Self>,
    ) {
        let installed_titles: Vec<String> = self
            .dict_engine
            .installed_dict_titles()
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        let initial_langs = if !self.store.settings.studied_languages.is_empty() {
            self.store.settings.studied_languages.clone()
        } else {
            self.store.book_langs()
        };
        self.wizard =
            crate::views::wizard::WizardState::new(mode, &initial_langs, &installed_titles);
        self.open_menu = None;
        self.modal_return = None;
        self.active_modal = Some(ActiveModal::SetupWizard);
        self.modal_epoch += 1;
        cx.notify();
    }

    pub fn maybe_prompt_new_languages(&mut self, langs: &[Lang], cx: &mut Context<Self>) {
        if matches!(self.active_modal, Some(ActiveModal::SetupWizard)) {
            return;
        }
        let mut unseen: Vec<Lang> = Vec::new();
        for &l in langs {
            if self.store.settings.needs_language_setup(l) && !unseen.contains(&l) {
                unseen.push(l);
            }
        }
        if !unseen.is_empty() {
            self.open_setup_wizard(crate::views::wizard::WizardMode::AddLanguages(unseen), cx);
        }
    }

    pub fn dismiss_setup_wizard(
        &mut self,
        commit: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let mut dirty = false;
        if !self.store.settings.first_run_completed {
            self.store.settings.first_run_completed = true;
            dirty = true;
        }
        match &self.wizard.mode {
            crate::views::wizard::WizardMode::FirstRun
            | crate::views::wizard::WizardMode::Rerun => {
                if commit && !self.wizard.selected_langs.is_empty() {
                    if self.store.settings.studied_languages != self.wizard.selected_langs {
                        self.store.settings.studied_languages = self.wizard.selected_langs.clone();
                        crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                        dirty = true;
                    }
                    if let Some(&first) = self.wizard.selected_langs.first()
                        && self.store.books.is_empty()
                    {
                        self.library_lang = first;
                        self.store.settings.set_library_lang(first);
                        dirty = true;
                    }
                    dirty |= self
                        .store
                        .settings
                        .mark_languages_prompted(self.wizard.selected_langs.iter().copied());
                }
            }
            crate::views::wizard::WizardMode::AddLanguages(langs) => {
                let langs_c = langs.clone();
                if commit {
                    let mut added_any = false;
                    for l in &langs_c {
                        added_any |= self.store.settings.add_studied_language(*l);
                    }
                    if added_any {
                        crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                        dirty = true;
                    }
                } else {
                    dirty |= self.store.settings.mark_languages_prompted(langs_c);
                }
            }
        }
        dirty |= self.clamp_language_selections();
        if dirty {
            let _ = self.store.settings.save();
        }
        self.trigger_library_recompute(cx);
        self.close_active_modal(window, cx);
    }

    pub fn start_wizard_downloads(&mut self, cx: &mut Context<Self>) {
        if self.wizard.downloads_started {
            return;
        }
        let installed_titles: Vec<String> = self
            .dict_engine
            .installed_dict_titles()
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        let items = self.wizard.build_download_queue(&installed_titles);
        if items.is_empty() {
            self.wizard.downloads_finished = true;
            cx.notify();
            return;
        }
        // Persist studied languages & first-run completion immediately so closing to
        // background keeps everything saved.
        self.store.settings.first_run_completed = true;
        match &self.wizard.mode {
            crate::views::wizard::WizardMode::FirstRun
            | crate::views::wizard::WizardMode::Rerun => {
                if !self.wizard.selected_langs.is_empty() {
                    self.store.settings.studied_languages = self.wizard.selected_langs.clone();
                    self.store
                        .settings
                        .mark_languages_prompted(self.wizard.selected_langs.iter().copied());
                    crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                }
            }
            crate::views::wizard::WizardMode::AddLanguages(langs) => {
                let langs_c = langs.clone();
                for l in langs_c {
                    self.store.settings.add_studied_language(l);
                }
                crate::sync_backend::touch_sync_settings(&["studied_languages"]);
            }
        }
        self.clamp_language_selections();
        let _ = self.store.settings.save();
        self.wizard.downloads = items;
        self.wizard.downloads_started = true;
        self.wizard.downloads_finished = false;
        self.run_wizard_download_indices((0..self.wizard.downloads.len()).collect(), cx);
    }

    pub fn retry_failed_wizard_downloads(&mut self, cx: &mut Context<Self>) {
        let failed_indices: Vec<usize> = self
            .wizard
            .downloads
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                matches!(
                    item.status,
                    crate::views::wizard::WizardDownloadStatus::Failed(_)
                )
                .then_some(i)
            })
            .collect();
        if failed_indices.is_empty() {
            return;
        }
        for &i in &failed_indices {
            self.wizard.downloads[i].status = crate::views::wizard::WizardDownloadStatus::Queued;
        }
        self.wizard.downloads_finished = false;
        self.run_wizard_download_indices(failed_indices, cx);
    }

    pub(super) fn run_wizard_download_indices(
        &mut self,
        indices: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        let tasks: Vec<(usize, crate::views::wizard::WizardDownloadKind, String)> = indices
            .into_iter()
            .filter_map(|idx| {
                self.wizard
                    .downloads
                    .get(idx)
                    .map(|item| (idx, item.kind.clone(), item.title.clone()))
            })
            .collect();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut upgraded_langs: Vec<Lang> = Vec::new();
            let mut downloaded_any_font = false;
            for (idx, kind, title) in tasks {
                let _ = this.update(cx, |app, cx| {
                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                        item.status = crate::views::wizard::WizardDownloadStatus::Downloading;
                    }
                    app.model_downloading = Some(title.clone());
                    cx.notify();
                });
                match kind {
                    crate::views::wizard::WizardDownloadKind::Model(model) => {
                        let res = cx
                            .background_executor()
                            .spawn(async move { model.ensure(&|_, _| {}) })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            match res {
                                Ok(_) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                    if model.id == hanstat::models::LTP.id {
                                        upgraded_langs.push(Lang::Zh);
                                    } else if hanstat::models::KIWI
                                        .as_ref()
                                        .is_some_and(|k| k.id == model.id)
                                    {
                                        upgraded_langs.push(Lang::Ko);
                                    } else if model.id == hanstat::models::SUDACHI.id {
                                        upgraded_langs.push(Lang::Ja);
                                    } else if model.id == hanstat::models::STYLE_LLM.id {
                                        app.store.settings.writing_style = true;
                                        let _ = app.store.settings.save();
                                    } else if model.id == hanstat::models::QWEN_TTS_MODEL.id
                                        || model.id == hanstat::models::QWEN_TTS_DESIGN.id
                                    {
                                        app.tts.config.local_models_ready = true;
                                        if !app.tts.config.has_azure_key {
                                            app.tts.config.source =
                                                crate::tts_engine::TtsSource::Local;
                                            app.tts.config.save();
                                        }
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    crate::views::wizard::WizardDownloadKind::Font(model) => {
                        let res = cx
                            .background_executor()
                            .spawn(async move { model.ensure(&|_, _| {}) })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            match res {
                                Ok(_) => {
                                    downloaded_any_font = true;
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    crate::views::wizard::WizardDownloadKind::Dict { title: dt, url } => {
                        let inner_c = std::sync::Arc::clone(&shared_inner);
                        let freq_c = freq_sort.clone();
                        let (res, loaded) = cx
                            .background_executor()
                            .spawn(async move {
                                crate::dict_popup::install_dict_blocking(
                                    &inner_c,
                                    dt,
                                    url,
                                    freq_c.as_deref(),
                                    |_| {},
                                )
                            })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            if let Some(loaded) = loaded {
                                app.dict_engine.install_loaded(loaded);
                                app.notify_dict_popup(cx);
                            }
                            match res {
                                Ok(_) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                }
            }
            let _ = this.update(cx, |app, cx| {
                app.model_downloading = None;
                app.wizard.downloads_finished = true;
                if downloaded_any_font {
                    app.scan_reader_fonts_async(cx);
                }
                if !upgraded_langs.is_empty() {
                    crate::reader_state::invalidate_word_mark_cache();
                    if let Some(open_lang) = app
                        .store
                        .open_book
                        .as_ref()
                        .filter(|b| upgraded_langs.contains(&b.lang))
                        .map(|b| b.lang)
                    {
                        app.prewarm_lang_analyzer(open_lang, cx);
                        app.trigger_book_analysis(cx);
                    }
                    app.trigger_library_recompute(cx);
                }
                let ok_n = app
                    .wizard
                    .downloads
                    .iter()
                    .filter(|i| {
                        matches!(i.status, crate::views::wizard::WizardDownloadStatus::Done)
                    })
                    .count();
                let fail_n = app
                    .wizard
                    .downloads
                    .iter()
                    .filter(|i| {
                        matches!(
                            i.status,
                            crate::views::wizard::WizardDownloadStatus::Failed(_)
                        )
                    })
                    .count();
                if fail_n == 0 && ok_n > 0 {
                    app.push_toast(
                        format!(
                            "Finished downloading {ok_n} {}",
                            if ok_n == 1 { "item" } else { "items" }
                        ),
                        cx,
                    );
                } else if fail_n > 0 {
                    app.push_toast(
                        format!("Setup downloads finished ({ok_n} done, {fail_n} failed)"),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Covers that were chosen here or on another device, for all screens.
    pub fn make_due_covers(&mut self, cx: &mut Context<Self>) {
        let books = self.store.books.iter();
        let books = books.map(|b| (b.id.clone(), b.path.clone())).collect();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
                    let _one = ONE.lock();
                    let made = crate::store::make_due_covers(&books);
                    let load = |id: String| (crate::store::load_cover_from_disk(&id), id);
                    made.into_iter().map(load).collect::<Vec<_>>()
                })
                .await;
            if made.is_empty() {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                for (cover, id) in made {
                    match cover {
                        Some(cover) => app.store.covers.insert(id, cover),
                        None => app.store.covers.remove(&id),
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The authors in files that Progress has not read yet.
    fn read_missing_authors(&mut self, cx: &mut Context<Self>) {
        let known = &self.store.file_authors;
        let books = self.store.books.iter();
        let books = books.filter(|b| b.format.eq_ignore_ascii_case("epub"));
        let books = books.filter(|b| !known.contains_key(&b.id));
        let books: Vec<_> = books.map(|b| (b.id.clone(), b.path.clone())).collect();
        if books.is_empty() || self.authors_loading {
            return;
        }
        self.authors_loading = true;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { crate::store::read_file_authors(books) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.authors_loading = false;
                if !found.is_empty() {
                    app.store.file_authors.extend(found);
                    app.store.rebuild_books_from_history();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Decode missing book covers off the UI thread (priority Home covers first, then remaining in parallel).
    pub fn load_missing_covers_async(&mut self, cx: &mut Context<Self>) {
        self.make_due_covers(cx);
        self.read_missing_authors(cx);
        let missing = self.store.missing_cover_ids();
        if missing.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let split = missing.len().min(12);
            let (first_batch, rest) = missing.split_at(split);
            let first_ids = first_batch.to_vec();
            let rest_ids = rest.to_vec();
            let decoded_first = cx
                .background_executor()
                .spawn(async move { crate::store::decode_covers_parallel(&first_ids) })
                .await;
            if !decoded_first.is_empty() {
                let _ = this.update(cx, |app, cx| {
                    for (id, asset) in decoded_first {
                        app.store.covers.entry(id).or_insert(asset);
                    }
                    cx.notify();
                });
            }
            for chunk in rest_ids.chunks(24) {
                let ids = chunk.to_vec();
                let decoded = cx
                    .background_executor()
                    .spawn(async move { crate::store::decode_covers_parallel(&ids) })
                    .await;
                if !decoded.is_empty() {
                    let ok = this
                        .update(cx, |app, cx| {
                            for (id, asset) in decoded {
                                app.store.covers.entry(id).or_insert(asset);
                            }
                            cx.notify();
                        })
                        .is_ok();
                    if !ok {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// Load Anki collection metadata off the UI thread so delta-copy/SQLite open never blocks startup or clicks.
    pub fn load_anki_info_async(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res: (
                Option<hanstat::anki::CollectionInfo>,
                Option<String>,
                String,
            ) = cx
                .background_executor()
                .spawn(async {
                    let (mut anki_s, _) = hanstat::anki::Settings::load();
                    let path_str = anki_s
                        .collection
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let Some(col_path) = anki_s.collection.clone() else {
                        return (None, None, path_str);
                    };
                    if !anki_s.enabled {
                        return (None, None, path_str);
                    }
                    match hanstat::anki::Collection::open(&col_path) {
                        Ok(c) => {
                            // Before the choice of decks is shown.
                            c.sort_sources(&mut anki_s);
                            crate::views::vocab_modal::invalidate_anki_view_cache();
                            (Some((*c.info).clone()), None, path_str)
                        }
                        Err(e) => (None, Some(e), path_str),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let (info, err, path_str) = res;
                app.anki_info = info;
                app.anki_error = err;
                if !path_str.is_empty() && app.anki_path_input.read(cx).value.trim().is_empty() {
                    app.anki_path_input.update(cx, |inp, cx| {
                        inp.set_value(path_str);
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Initialize LAN sync (interface scan, TLS cert/peers, persistent server) off the UI thread.
    pub fn init_lan_sync_async(&mut self, cx: &mut Context<Self>) {
        if self.lan_server.is_some() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async { LanSyncServer::start_background() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.lan_server.is_none() {
                    match res {
                        Ok(srv) => {
                            app.lan_error = None;
                            app.lan_server = Some(srv);
                        }
                        Err(e) => {
                            app.lan_error = Some(e);
                        }
                    }
                }
                let paired = |s: &LanSyncServer| !s.paired_peers().is_empty();
                if app.lan_server.as_ref().is_some_and(paired) {
                    app.check_firewall(cx);
                }
            });
        })
        .detach();
    }

    /// Observe native move/resize/maximize/restore events so user-chosen window geometry
    /// (including maximized state and its restored normal size) always persists accurately.
    pub fn attach_window_observers(
        &mut self,
        window: &mut Window,
        expect_maximized: bool,
        cx: &mut Context<Self>,
    ) {
        if expect_maximized {
            self.pending_initial_maximize_until = Some(Instant::now() + Duration::from_millis(600));
        }
        let sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.record_window_bounds(window, cx);
            this.web_window_moved();
            cx.notify();
        });
        self._window_bounds_sub = Some(sub);
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_system_appearance(window);
            cx.notify();
        })
        .detach();
    }

    pub fn sync_system_appearance(&mut self, window: &Window) {
        let sys_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        self.system_dark = sys_dark;
        if self.dark_mode != self.store.settings.theme.is_dark(sys_dark) {
            self.apply_appearance();
        }
    }

    pub fn record_window_bounds(&mut self, window: &Window, cx: &mut Context<Self>) {
        let snap = crate::store::window_bounds_snapshot(window);
        if snap.2 < 300 || snap.3 < 240 {
            return;
        }
        if let Some(deadline) = self.pending_initial_maximize_until {
            if snap.4 {
                self.pending_initial_maximize_until = None;
            } else if Instant::now() < deadline {
                // Ignore the transient pre-SW_MAXIMIZE normal placement on startup so we don't
                // clobber `maximized: true` before Windows finishes maximizing asynchronously.
                return;
            } else {
                self.pending_initial_maximize_until = None;
            }
        }
        if self.last_saved_bounds != Some(snap) {
            self.last_saved_bounds = Some(snap);
            if let Some(saved) = crate::store::compute_window_bounds(window) {
                self.window_bounds_save_seq = self.window_bounds_save_seq.wrapping_add(1);
                let seq = self.window_bounds_save_seq;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    let still_latest = this
                        .read_with(cx, |app, _| app.window_bounds_save_seq == seq)
                        .unwrap_or(false);
                    if still_latest {
                        crate::store::save_window_geometry(saved);
                    }
                })
                .detach();
            }
        }
    }

    #[allow(dead_code)]
    pub fn init_lan_sync_background(&mut self) {
        if self.lan_server.is_some() {
            return;
        }
        match LanSyncServer::start_background() {
            Ok(srv) => {
                self.lan_error = None;
                self.lan_server = Some(srv);
            }
            Err(e) => {
                self.lan_error = Some(e);
            }
        }
    }

    pub fn poll_lan_sync(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut srv) = self.lan_server.take() else {
            return false;
        };
        // Not the open book's own layout or active book preset.
        let global_reader = self.global_lan_reader_state();
        let outcome = srv.poll(&mut self.store, || global_reader.clone());
        self.lan_server = Some(srv);
        if !outcome.changed {
            return false;
        }
        if !outcome.resolved_conflict_ids.is_empty() {
            self.sync_conflicts
                .retain(|c| !outcome.resolved_conflict_ids.contains(&c.book_id));
        }
        for c in outcome.new_conflicts {
            if let Some(existing) = self.sync_conflicts.iter_mut().find(|x| {
                x.book_id == c.book_id
                    && (x.source_device == c.source_device
                        || x.remote_place.revision == c.remote_place.revision)
            }) {
                *existing = c;
            } else {
                self.sync_conflicts.push(c);
            }
        }
        self.left_places = crate::sync_backend::left_places().0;
        if outcome.need_custom_themes_reload {
            self.custom_themes = crate::theme::load_custom_themes();
        }
        if outcome.need_reader_presets_reload {
            self.reload_reader_presets(cx);
        }
        if outcome.need_comics_reload {
            self.comics_synced(cx);
        }
        if outcome.need_review_reload {
            self.review_synced(cx);
        }
        if outcome.need_saved_words_reload {
            self.saved_words = crate::saved_words::words().unwrap_or_default();
        }
        if let Some((mut ps, choice)) = outcome.applied_reader_settings {
            if !outcome.sync_layout_across_form_factors
                && ps.form_factor.as_deref() != Some("desktop")
            {
                if let Some(dir) = &mut ps.direction {
                    dir.spread = global_reader.layout == ReaderLayoutMode::TwoPageSpread;
                    dir.continuous_scroll =
                        global_reader.layout == ReaderLayoutMode::ContinuousScroll;
                }
                if let Some(typo) = &mut ps.typography {
                    typo.font_size = global_reader.font_size.round() as u16;
                    typo.line_spacing_hundredths =
                        (global_reader.line_height * 100.0).round() as u16;
                    typo.paragraph_spacing_hundredths = global_reader
                        .prefs
                        .paragraph_spacing
                        .map(|v| (v * 100.0).round() as u16);
                    typo.margins_hundredths = (global_reader.prefs.margins * 100.0).round() as u16;
                }
            }
            self.apply_synced_reader_settings(&ps, choice, cx);
        }
        if outcome.need_dict_reload {
            self.dict_engine.reload();
        }
        if outcome.need_fonts_reload {
            self.scan_reader_fonts_async(cx);
        }
        if outcome.need_tts_reload {
            self.tts.config =
                crate::tts_engine::TtsConfig::load_for_slot(self.tts.config.active_slot);
        }
        self.apply_appearance();
        #[cfg(feature = "lastingtales")]
        if outcome.need_lt_reload {
            self.lt.store = hanstat::lastingtales::store::Store::load();
        }
        if !outcome.import_paths.is_empty() {
            self.enqueue_synced_import_paths(outcome.import_paths, cx);
        }
        self.apply_remote_sync_tombstones(
            outcome.deleted_book_ids,
            outcome.reset_book_ids,
            outcome.need_bookmarks_reload,
            cx,
        );
        if outcome.need_recompute {
            self.auto_refresh_done_key = None;
            let rule_changed = self.reload_synced_plan_settings(cx);
            self.trigger_read_rule_reconcile(rule_changed, 0, true, cx);
        }
        if let Some(msg) = outcome.toast {
            self.push_toast(msg, cx);
        }
        self.backfill_place_progress_async(cx);
        true
    }

    pub(super) fn startup_updates_and_whats_new(&mut self, cx: &mut Context<Self>) {
        // Capture our exe path before any self-update can rename it, then clean up
        // leftover `.hanstat-old` / `.hanstat-new` files off the UI thread (cleanup
        // retries for up to 10s while a just-restarted predecessor exits).
        let _ = hanstat::update::exe_path();
        if hanstat::update::disabled_reason().is_none() {
            std::thread::spawn(hanstat::update::clean_up_here);
        }

        // Check if the user just updated to a newer version and show What's New.
        let mut upd_settings = hanstat::update::Settings::load();
        let current = hanstat::update::current_version();
        let (since, record) = crate::views::extra_modals::whats_new_at_start(
            upd_settings.last_version.as_deref(),
            current,
        );
        if record {
            upd_settings.last_version = Some(hanstat::update::format_version(current));
            let _ = upd_settings.save();
        }
        if let Some(since_ver) = since {
            self.whats_new_since = Some(since_ver);
            self.push_modal(ActiveModal::WhatsNew);
        }

        // Another version of Kiwi needs its own model. Whoever had the last one gets it by itself.
        if let Some(kiwi) = hanstat::models::outdated_kiwi() {
            self.download_model_bg(kiwi, cx);
        }

        // Silent background update check at startup when auto-update is enabled.
        if upd_settings.auto_update && hanstat::update::disabled_reason().is_none() {
            self.check_for_updates_inner(true, cx);
        }
    }
}

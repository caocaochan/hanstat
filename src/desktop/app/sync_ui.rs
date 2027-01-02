//! Sync over LAN and Dropbox.

use super::*;

impl YeduApp {
    pub fn open_sync_modal(&mut self, tab: SyncTab, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.sync_tab = tab;
        if self.lan_server.is_none() {
            match LanSyncServer::start_background() {
                Ok(srv) => {
                    self.lan_error = None;
                    self.lan_server = Some(srv);
                }
                Err(e) => self.lan_error = Some(e),
            }
        }
        if tab == SyncTab::AndroidLan
            && let Some(srv) = self.lan_server.as_mut()
            && srv.pairing.is_none()
            && let Err(e) = srv.start_pairing(None)
        {
            self.lan_error = Some(e);
        }
        let review_on = self.store.settings.review;
        cx.spawn(async move |this, cx| {
            let (sizes, rev_media) = cx
                .background_executor()
                .spawn(async move {
                    let dicts = hanstat::dict::bundle::list(&hanstat::dict::root());
                    let rev = if review_on {
                        let places =
                            hanstat_review::desk::Places::within(&hanstat::models::app_dir());
                        let r = hanstat_review::storage::summary(&places);
                        (r.media_files as usize, r.media_bytes)
                    } else {
                        (0, 0)
                    };
                    (dicts, rev)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.sync_dictionaries = Some((sizes.len(), sizes.iter().map(|d| d.bytes).sum()));
                app.sync_review_media = Some(rev_media);
                cx.notify();
            });
        })
        .detach();
        self.left_places = crate::sync_backend::left_places().0;
        self.push_modal(ActiveModal::Sync);
        cx.notify();
    }

    /// A phone or Dropbox can't sync until the user does something, or it has
    /// failed several times.
    pub fn sync_needs_attention(&self) -> bool {
        let phones = self.lan_server.as_ref().map(|s| s.paired_peers());
        let phones = phones.unwrap_or_default();
        if !phones.is_empty() && self.firewall.blocks() {
            return true;
        }
        let mut keys: Vec<&str> = phones.iter().map(|p| p.id.as_str()).collect();
        if is_dropbox_connected() {
            keys.push(crate::sync_status::DROPBOX);
        }
        crate::sync_status::needs_attention(keys.into_iter())
    }

    pub fn connect_dropbox_pkce(&mut self, cx: &mut Context<Self>) {
        match start_dropbox_pkce_oauth() {
            Ok((url, rx)) => {
                cx.open_url(&url);
                self.dropbox_status = Some("Waiting for Dropbox browser authorization…".to_owned());
                self.push_toast("Opened Dropbox PKCE authorization in your browser", cx);
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            rx.recv()
                                .unwrap_or_else(|_| Err("Dropbox OAuth listener closed".to_owned()))
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        match res {
                            Ok(msg) => {
                                app.dropbox_config = load_dropbox_config();
                                app.dropbox_status = Some(msg.clone());
                                app.push_toast(msg, cx);
                                app.sync_dropbox_now(cx);
                            }
                            Err(e) => {
                                app.dropbox_status = Some(e.clone());
                                app.push_toast(e, cx);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(e) => {
                self.dropbox_status = Some(e.clone());
                self.push_toast(e, cx);
            }
        }
    }

    pub fn disconnect_dropbox_ui(&mut self, cx: &mut Context<Self>) {
        match disconnect_dropbox() {
            Ok(()) => {
                self.dropbox_config = load_dropbox_config();
                self.dropbox_ask_space = None;
                self.sync_conflicts.retain(|c| !c.dropbox);
                self.dropbox_cloud_books.clear();
                self.dropbox_status = Some("Disconnected from Dropbox".to_owned());
                self.push_toast("Dropbox disconnected", cx);
                cx.notify();
            }
            Err(e) => self.push_toast(format!("Disconnect failed: {e}"), cx),
        }
    }

    pub fn refresh_dropbox_cloud_books(&mut self, cx: &mut Context<Self>) {
        if self.dropbox_cloud_loading {
            return;
        }
        self.dropbox_cloud_loading = true;
        cx.notify();
        let local_titles: std::collections::HashMap<String, String> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.title.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { list_dropbox_cloud_books_blocking(&local_titles) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_loading = false;
                match res {
                    Ok((account_label, books)) => {
                        if let Some(lbl) = account_label {
                            app.dropbox_config.account_label = lbl;
                        }
                        let n = books.len();
                        app.dropbox_cloud_books = books;
                        app.dropbox_status = Some(match n {
                            0 => "There are no books in Dropbox.".to_owned(),
                            n => format!(
                                "{} in Dropbox",
                                crate::sync_status::count(n, "book", "books")
                            ),
                        });
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_dropbox_cloud_book(&mut self, entry: CloudBookEntry, cx: &mut Context<Self>) {
        if self.dropbox_cloud_busy_id.is_some() {
            return;
        }
        let bid = entry.book_id.clone();
        let title = entry.title.clone();
        self.dropbox_cloud_busy_id = Some(bid.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { download_dropbox_book_blocking(&entry) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_busy_id = None;
                match res {
                    Ok(path) => {
                        if let Some(item) = app
                            .dropbox_cloud_books
                            .iter_mut()
                            .find(|c| c.book_id == bid)
                        {
                            item.local_present = true;
                        }
                        app.push_toast(format!("Downloaded “{title}” from Dropbox"), cx);
                        app.enqueue_synced_import_paths(vec![path], cx);
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn upload_local_book_to_dropbox(&mut self, book_id: String, cx: &mut Context<Self>) {
        if self.dropbox_cloud_busy_id.is_some() {
            return;
        }
        let Some(row) = self.store.books.iter().find(|b| b.id == book_id).cloned() else {
            return;
        };
        let title = row.title.clone();
        let path = row.path.clone();
        let fmt = row.format.clone();
        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.dropbox_cloud_busy_id = Some(book_id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (bid_c, title_c) = (book_id.clone(), title.clone());
            let res = cx
                .background_executor()
                .spawn(async move { upload_dropbox_book_blocking(&bid_c, &title_c, &path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_busy_id = None;
                match res {
                    Ok(file) => {
                        if !app.dropbox_cloud_books.iter().any(|c| c.book_id == book_id) {
                            app.dropbox_cloud_books.push(CloudBookEntry {
                                book_id,
                                file,
                                title: title.clone(),
                                format: fmt,
                                size_bytes,
                                local_present: true,
                            });
                        }
                        app.push_toast(format!("Uploaded “{title}” to Dropbox"), cx);
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Find out whether phones get through the firewall, off the UI thread.
    pub fn check_firewall(&mut self, cx: &mut Context<Self>) {
        let Some(srv) = self.lan_server.as_ref().filter(|_| !self.firewall_busy) else {
            return;
        };
        self.firewall_busy = true;
        let (ip, ports) = (srv.ip, [srv.persistent_port(), srv.pairing_port]);
        cx.spawn(async move |this, cx| {
            let state = cx
                .background_executor()
                .spawn(async move { crate::firewall::check(ip, &ports) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.firewall_busy = false;
                if app.firewall != state {
                    app.firewall = state;
                    app.firewall_error = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Let phones through the firewall. Windows asks the user first.
    pub fn allow_in_firewall(&mut self, cx: &mut Context<Self>) {
        use crate::firewall::{Firewall, NotAllowed, allow, check};
        let Some(srv) = self.lan_server.as_ref().filter(|_| !self.firewall_asking) else {
            return;
        };
        self.firewall_asking = true;
        self.firewall_error = None;
        let (ip, ports) = (srv.ip, [srv.persistent_port(), srv.pairing_port]);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (done, state) = cx
                .background_executor()
                .spawn(async move { (allow(), check(ip, &ports)) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.firewall_asking = false;
                app.firewall_error = match done {
                    Err(NotAllowed::Failed(ref e)) => {
                        Some(format!("The firewall could not be changed: {e}"))
                    }
                    Ok(()) if state == Firewall::Blocked => Some(
                        "Windows still blocks 夜读. On a computer from work or school, only its \
                         administrators may be able to change this."
                            .to_owned(),
                    ),
                    _ => None,
                };
                if done.is_ok() && !state.blocks() {
                    app.push_toast("Phones can reach this computer now. Try again there.", cx);
                }
                app.firewall = state;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_lan_qr(&mut self, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.start_pairing(None) {
                Ok(()) => {
                    self.lan_error = None;
                    self.push_toast("New code", cx);
                    cx.notify();
                }
                Err(e) => {
                    self.lan_error = Some(e.clone());
                    self.push_toast(format!("No new code: {e}"), cx);
                }
            }
        }
    }

    pub fn select_lan_ip(&mut self, ip: std::net::Ipv4Addr, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.start_pairing(Some(ip)) {
                Ok(()) => {
                    self.lan_error = None;
                    self.push_toast(format!("The code now uses {ip}"), cx);
                    cx.notify();
                }
                Err(e) => {
                    self.lan_error = Some(e.clone());
                    self.push_toast(format!("Couldn’t use this network: {e}"), cx);
                }
            }
        }
    }

    pub fn forget_lan_peer(&mut self, peer_id: String, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.forget_peer(&peer_id) {
                Ok(()) => {
                    self.push_toast("Unpaired", cx);
                    cx.notify();
                }
                Err(e) => self.push_toast(format!("Couldn’t unpair: {e}"), cx),
            }
        }
    }

    pub fn update_lan_peer_prefs(
        &mut self,
        peer_id: String,
        prefs: hanstat_sync::lan::PeerSyncPrefs,
        cx: &mut Context<Self>,
    ) {
        if let Some(srv) = &self.lan_server {
            if let Err(e) = srv.set_peer_prefs(&peer_id, prefs) {
                self.push_toast(format!("Could not save sync preference: {e}"), cx);
            } else {
                cx.notify();
            }
        }
    }

    pub(crate) fn apply_synced_reader_settings(
        &mut self,
        ps: &hanstat_sync::lan::PortableSettings,
        choice: hanstat_sync::lan::SettingsChoice,
        cx: &mut Context<Self>,
    ) {
        let had_book_preset = self.active_book_preset.is_some();
        let live_preset_edits = had_book_preset
            .then(|| {
                self.active_preset_status()
                    .is_some_and(|(_, is_book, modified)| is_book && modified)
            })
            .filter(|&m| m)
            .map(|_| {
                (
                    self.reader_prefs.clone(),
                    self.reader_theme_id.clone(),
                    self.reader_font_size,
                    self.reader_line_height,
                    self.reader_layout,
                )
            });
        if had_book_preset {
            self.restore_global_reader_if_backed_up();
        }
        let mut prefs_dirty = false;
        if choice.direction
            && let Some(dir) = ps.direction
        {
            self.reader_layout_main = if dir.vertical {
                ReaderLayoutMode::Vertical
            } else if dir.continuous_scroll {
                ReaderLayoutMode::ContinuousScroll
            } else if dir.spread {
                ReaderLayoutMode::TwoPageSpread
            } else {
                ReaderLayoutMode::SinglePage
            };
            prefs_dirty = true;
        }
        if choice.typography
            && let Some(typo) = ps.typography
        {
            self.reader_prefs.sans_default = typo.sans_default;
            self.reader_font_size = hanstat_sync::lan::clamp_text_size(f32::from(typo.font_size));
            self.reader_line_height =
                (f32::from(typo.line_spacing_hundredths) / 100.0).clamp(1.2, 2.4);
            self.reader_prefs.paragraph_spacing = typo
                .paragraph_spacing_hundredths
                .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
            self.reader_prefs.margins =
                (f32::from(typo.margins_hundredths) / 100.0).clamp(0.5, 1.8);
            prefs_dirty = true;
        }
        if (choice.direction || choice.typography)
            && let Some(dl) = ps.layout_by_form.get("desktop")
        {
            if choice.direction && self.reader_layout_main != ReaderLayoutMode::Vertical {
                self.reader_layout_main = if dl.continuous_scroll {
                    ReaderLayoutMode::ContinuousScroll
                } else if dl.spread {
                    ReaderLayoutMode::TwoPageSpread
                } else {
                    ReaderLayoutMode::SinglePage
                };
            }
            if choice.typography {
                self.reader_font_size = hanstat_sync::lan::clamp_text_size(f32::from(dl.font_size));
                self.reader_line_height =
                    (f32::from(dl.line_spacing_hundredths) / 100.0).clamp(1.2, 2.4);
                self.reader_prefs.paragraph_spacing = dl
                    .paragraph_spacing_hundredths
                    .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
                self.reader_prefs.margins =
                    (f32::from(dl.margins_hundredths) / 100.0).clamp(0.5, 1.8);
            }
            prefs_dirty = true;
        }
        if choice.theme
            && let Some(th) = &ps.theme
            && !th.id.is_empty()
        {
            if let Some(builtin) = hanstat_reading_core::theme::reader_theme_by_id_opt(&th.id) {
                self.reader_theme_id = builtin.id.to_owned();
            } else {
                // Ensure a synced custom theme from another device exists locally with its (paper, ink) colors.
                let mut customs = crate::theme::load_custom_themes();
                if !customs.iter().any(|c| c.id == th.id) {
                    let base = if th.dark {
                        crate::theme::reader_theme_by_id("catppuccin-mocha")
                    } else {
                        crate::theme::reader_theme_by_id("catppuccin-latte")
                    };
                    let mut spec =
                        crate::theme::CustomThemeSpec::from_reader_theme(base, &th.id, &th.id);
                    if hanstat_sync::lan::is_hex_color(&th.paper) {
                        spec.page = th.paper.clone();
                    }
                    if hanstat_sync::lan::is_hex_color(&th.ink) {
                        spec.ink = th.ink.clone();
                        spec.text = th.ink.clone();
                    }
                    customs.push(spec);
                    let _ = crate::theme::save_custom_themes(&customs);
                    self.custom_themes = customs;
                }
                self.reader_theme_id = th.id.clone();
            }
            prefs_dirty = true;
        }
        if choice.reader_prefs
            && let Some(rp) = &ps.reader_prefs
        {
            crate::sync_backend::apply_reader_learning_to_prefs(&mut self.reader_prefs, rp);
            if self.reader_fonts_scanned {
                crate::fonts::ensure_prefs_fonts_loaded(
                    &self.reader_prefs,
                    &mut self.reader_fonts,
                    cx,
                );
            }
            if !rp.ja_furigana.trim().is_empty() {
                self.reader_furigana =
                    hanstat::japanese::FuriganaMode::from_pref(Some(&rp.ja_furigana));
            }
            if !rp.word_highlights.trim().is_empty() {
                self.reader_word_highlights =
                    resolve_saved_word_highlights(&self.reader_prefs.extra);
            }
            if !rp.layout_ja.trim().is_empty()
                && let Some(mode) = layout_from_name(&rp.layout_ja)
            {
                self.reader_layout_ja = mode;
            }
            self.bottom_bar = self.reader_prefs.bottom_bar;
            prefs_dirty = true;
        }
        if prefs_dirty {
            self.reader_pages_cache_key = None;
            self.save_reader_prefs_inner(false);
        }
        if had_book_preset || prefs_dirty {
            self.apply_layout_for_open_book();
            if let Some((mut live_prefs, theme_id, font_size, line_height, layout)) =
                live_preset_edits
                && self.active_book_preset.is_some()
            {
                if choice.reader_prefs
                    && let Some(backup) = &self.reader_global_backup
                {
                    live_prefs.bottom_bar = backup.prefs.bottom_bar;
                    live_prefs.vn = backup.prefs.vn.clone();
                    live_prefs.show_ruby = backup.prefs.show_ruby;
                    live_prefs.highlight_underline = backup.prefs.highlight_underline;
                    live_prefs.highlight_statuses = backup.prefs.highlight_statuses;
                    live_prefs.quote_prefs = backup.prefs.quote_prefs.clone();
                    live_prefs.official_forms = backup.prefs.official_forms;
                    live_prefs.translation_target = backup.prefs.translation_target;
                    live_prefs.extra = backup.prefs.extra.clone();
                }
                self.reader_prefs = live_prefs;
                self.reader_theme_id = theme_id;
                self.reader_font_size = font_size;
                self.reader_line_height = line_height;
                self.reader_layout = layout;
                self.reader_pages_cache_key = None;
            }
        }
        if prefs_dirty {
            self.sync_numeric_inputs(cx);
        }
    }

    pub(super) fn change_dropbox_config(
        &mut self,
        change: impl FnOnce(&mut DropboxDesktopConfig),
        cx: &mut Context<Self>,
    ) {
        match update_dropbox_config(change) {
            Ok(cfg) => self.dropbox_config = cfg,
            Err(e) => self.push_toast(format!("Could not save the Dropbox settings: {e}"), cx),
        }
        cx.notify();
    }

    pub fn set_dropbox_auto_sync(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.change_dropbox_config(|cfg| cfg.auto_sync = enabled, cx);
    }

    pub fn update_dropbox_prefs(
        &mut self,
        prefs: hanstat_sync::lan::PeerSyncPrefs,
        cx: &mut Context<Self>,
    ) {
        self.change_dropbox_config(|cfg| cfg.prefs = prefs, cx);
    }

    /// The answer to [`Self::dropbox_ask_space`].
    pub fn answer_dropbox_space(&mut self, upload: bool, cx: &mut Context<Self>) {
        let Some(ask) = self.dropbox_ask_space.take() else {
            return;
        };
        self.change_dropbox_config(
            |cfg| {
                if upload {
                    // Some room for what is added before the next sync.
                    cfg.dict_bytes_allowed = ask.need + ask.need / 10;
                } else {
                    cfg.prefs.dict_bundles = false;
                }
            },
            cx,
        );
        self.sync_dropbox_internal(true, cx);
    }

    pub fn maybe_auto_sync_dropbox(&mut self, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some()
            || self.dropbox_syncing
            || !self.dropbox_config.auto_sync
            || !is_dropbox_connected()
        {
            return;
        }
        let elapsed = self.dropbox_last_auto_sync.elapsed();
        let due = if !self.dropbox_startup_done {
            elapsed >= Duration::from_secs(4)
        } else {
            elapsed >= Duration::from_secs(180)
        };
        if due {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
    }

    pub fn sync_dropbox_now(&mut self, cx: &mut Context<Self>) {
        self.dropbox_startup_done = true;
        self.dropbox_last_auto_sync = Instant::now();
        self.sync_dropbox_internal(true, cx);
    }

    pub(super) fn sync_dropbox_internal(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.dropbox_syncing {
            return;
        }
        self.dropbox_syncing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            // What to sync is taken once no other sync can change it, and the
            // next one starts after this one's result is in the window.
            let turn = cx
                .background_executor()
                .spawn(async { wait_dropbox_turn() })
                .await;
            let (turn, res) = match turn {
                Ok(turn) => {
                    let Ok(input) = this.update(cx, |app, _| app.dropbox_input(manual)) else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move {
                            let res = sync_dropbox_now_blocking(input, &turn);
                            (Some(turn), res)
                        })
                        .await
                }
                Err(e) => (None, Err(e.into())),
            };
            let _ = this.update(cx, |app, cx| {
                app.dropbox_syncing = false;
                match res {
                    Ok(outcome) => app.apply_dropbox_outcome(outcome, manual, cx),
                    Err(e) => app.note_dropbox_failure(e, manual, cx),
                }
                cx.notify();
            });
            drop(turn);
        })
        .detach();
    }

    pub(super) fn note_dropbox_failure(
        &mut self,
        e: crate::sync_backend::SyncFailure,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        use hanstat::dict::dropbox_client::End;
        if e.end != Some(End::Cancelled) && is_dropbox_connected() {
            // A computer that is just offline needs no attention.
            let quiet = !manual && e.end == Some(End::Offline);
            crate::sync_status::failed(
                crate::sync_status::DROPBOX,
                e.text.clone(),
                e.end == Some(End::SignIn),
                quiet,
            );
        }
        self.dropbox_status = None;
        // Notes that arrived before it stopped are saved already, and the next
        // sync finds nothing new in them.
        self.bookmarks = crate::reader_state::BookmarksStore::load();
        if manual {
            self.push_toast(e.text, cx);
        }
    }

    pub(super) fn dropbox_input(&mut self, manual: bool) -> DropboxSyncInput {
        let books: Vec<(String, String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.title.clone(), b.path.clone()))
            .chain(crate::sync_backend::arriving_books(|id| {
                self.store.history.find(id).is_some()
            }))
            .collect();
        let expected_places: std::collections::BTreeMap<
            String,
            Option<hanstat::reading_stats::LeftAt>,
        > = books
            .iter()
            .map(|(id, _, _)| (id.clone(), hanstat::reading_stats::left_at(id)))
            .collect();
        let mut pending_delete_ids: HashSet<String> = HashSet::new();
        if let Some(ref undo) = self.pending_book_undo {
            for (_, entry) in &undo.taken {
                pending_delete_ids.insert(entry.id.clone());
            }
        }
        if let Some(ref targets) = self.pending_delete_books {
            for (id, _) in targets {
                pending_delete_ids.insert(id.clone());
            }
        }
        let active_reader_book_id = (self.route == Route::Reader)
            .then(|| self.store.open_book.as_ref().map(|b| b.id.clone()))
            .flatten();
        DropboxSyncInput {
            books,
            reader: self.global_lan_reader_state(),
            known: self.store.known.clone(),
            columns: self.store.columns.clone(),
            settings: self.store.settings.clone(),
            prefs: self.dropbox_config.prefs,
            manual,
            active_reader_book_id,
            expected_places,
            pending_delete_ids,
        }
    }

    pub(super) fn apply_dropbox_outcome(
        &mut self,
        mut outcome: DropboxSyncOutcome,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        outcome.keep_newer_settings(&crate::sync_backend::SettingsSyncTimestamps::load());
        self.dropbox_config = load_dropbox_config();
        self.dropbox_status = None;
        self.dropbox_ask_space = outcome.ask_space;
        crate::sync_status::good(
            crate::sync_status::DROPBOX,
            outcome.summary.clone(),
            outcome.warnings.clone(),
            outcome.ask_space.is_some(),
        );
        if manual {
            let toast = match outcome.warnings.as_slice() {
                [] => outcome.summary.clone(),
                [one] => one.clone(),
                [one, more @ ..] => format!("{one} And {} more, see Sync.", more.len()),
            };
            self.push_toast(toast, cx);
        }
        // The whole list. One that a phone also reported over LAN is kept once.
        self.sync_conflicts.retain(|c| !c.dropbox);
        for conf in outcome.conflicts {
            let same = |c: &SyncConflict| {
                c.book_id == conf.book_id && c.remote_place.revision == conf.remote_place.revision
            };
            if !self.sync_conflicts.iter().any(same) {
                self.sync_conflicts.push(conf);
            }
        }
        self.left_places = crate::sync_backend::left_places().0;

        let mut settings_dirty = false;
        for (id, opts) in outcome.applied_book_options {
            if self
                .store
                .settings
                .book_inputs_updated
                .get(&id)
                .is_some_and(|at| *at > opts.updated_at)
            {
                continue;
            }
            let inp = hanstat::extract::InputOptions {
                encoding: opts.encoding,
                language: opts.language,
            };
            if self
                .store
                .settings
                .book_inputs
                .get(&id)
                .copied()
                .unwrap_or_default()
                != inp
            {
                self.store.settings.set_inputs_for(&id, inp);
                settings_dirty = true;
            }
            if opts.updated_at > 0 {
                self.store
                    .settings
                    .book_inputs_updated
                    .insert(id, opts.updated_at);
                settings_dirty = true;
            }
        }
        for (id, seg) in outcome.applied_book_segmenters {
            if self.store.settings.book_segmenter_override(&id) != seg {
                self.store.settings.set_segmenter_for(&id, seg);
                settings_dirty = true;
            }
        }
        for (id, sections) in outcome.applied_book_sections {
            if self
                .store
                .history
                .set_sections(&id, sections.clone())
                .unwrap_or(false)
            {
                outcome.need_recompute = true;
            }
            if let Some(a) = &mut self.full_analysis
                && a.id == id
                && a.included.len() == sections.len()
            {
                a.included = sections;
            }
        }
        if let Some(skip) = outcome.applied_skip_hapax
            && self.store.settings.skip_hapax != skip
        {
            self.store.settings.skip_hapax = skip;
            settings_dirty = true;
        }
        if let Some(langs) = outcome.applied_studied_languages
            && self.store.settings.studied_languages != langs
        {
            self.store.settings.studied_languages = langs.clone();
            self.store.settings.mark_languages_prompted(langs);
            self.clamp_language_selections();
            settings_dirty = true;
        }
        if let Some(rs_sync) = outcome.applied_reading_speeds {
            if crate::sync_backend::apply_desktop_word_forms(&mut self.store.known, &rs_sync) {
                crate::reader_state::invalidate_word_mark_cache();
            }
            if crate::sync_backend::apply_desktop_reading_speeds(&mut self.store.settings, &rs_sync)
            {
                settings_dirty = true;
            }
        }
        if let Some(ms) = outcome.applied_mascot_sound
            && crate::sync_backend::apply_desktop_mascot_sound(&mut self.store.settings, &ms)
        {
            settings_dirty = true;
        }
        if let Some(sc) = outcome.applied_shortcuts
            && crate::sync_backend::apply_desktop_shortcuts(&mut self.store.settings, &sc)
        {
            settings_dirty = true;
        }
        if let Some(aa) = outcome.applied_app_appearance
            && crate::sync_backend::apply_desktop_app_appearance(&mut self.store.settings, &aa)
        {
            settings_dirty = true;
        }
        if outcome.need_tts_reload {
            self.tts.config =
                crate::tts_engine::TtsConfig::load_for_slot(self.tts.config.active_slot);
        }
        #[cfg(feature = "lastingtales")]
        if let Some((mode_opt, fetch_opt)) = outcome.applied_lt_settings {
            if let Some(mode_str) = mode_opt {
                let mode = match mode_str.as_str() {
                    "on_book_close" => hanstat::settings::LastingTalesPostMode::OnBookClose,
                    "on_chapter_finish" => hanstat::settings::LastingTalesPostMode::OnChapterFinish,
                    _ => hanstat::settings::LastingTalesPostMode::Manual,
                };
                if self.store.settings.lastingtales.post_mode != mode {
                    self.store.settings.lastingtales.post_mode = mode;
                    settings_dirty = true;
                }
            }
            if let Some(fetch) = fetch_opt
                && self.store.settings.lastingtales.fetch_journeys_on_start != fetch
            {
                self.store.settings.lastingtales.fetch_journeys_on_start = fetch;
                settings_dirty = true;
            }
        }
        if settings_dirty {
            let _ = self.store.settings.save();
        }

        let mut known_dirty = false;
        let sync_tombstones = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
        for vcfg in &outcome.applied_vocab {
            merge_vocabulary_config(&mut self.store.known, vcfg, &sync_tombstones);
            known_dirty = true;
        }
        // Saved by the sync just before; read marks taken away anywhere stay away.
        let unmarked = |id: &str| sync_tombstones.synced.unmarked_read.contains_key(id);
        for (id, meta) in outcome.applied_shelf {
            if let Some(mark) = meta.script {
                crate::script_view::SavedState::merge(&id, mark);
            }
            // Merge timestamped manual series override into settings.book_series (Decision D6).
            if meta.series.is_some() || meta.series_cleared {
                let local_ser_ts = self
                    .store
                    .settings
                    .book_series
                    .get(&id)
                    .map_or(0, |s| s.updated_at);
                let missing = !self.store.settings.book_series.contains_key(&id);
                if hanstat_sync::lan::should_apply_book_setting(
                    missing,
                    local_ser_ts,
                    meta.series_at,
                ) {
                    self.store.settings.book_series.insert(
                        id.clone(),
                        hanstat::settings::BookSeriesOverride {
                            series: if meta.series_cleared {
                                None
                            } else {
                                meta.series.clone()
                            },
                            series_index_tenths: if meta.series_cleared {
                                None
                            } else {
                                meta.series_index_tenths
                            },
                            updated_at: meta.series_at,
                        },
                    );
                    settings_dirty = true;
                }
            }
            if let Some(author) = &meta.author {
                settings_dirty |= self.store.merge_author(&id, author, meta.author_at);
            }
            if let Some(entry) = self.store.history.find(&id).cloned() {
                if let Some(title) = meta
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    && (entry.title != title || meta.title_at > 0)
                {
                    let local_title_ts = self
                        .store
                        .settings
                        .book_titles_updated
                        .get(&id)
                        .copied()
                        .unwrap_or(0);
                    if hanstat_sync::lan::should_apply_scalar_setting(local_title_ts, meta.title_at)
                    {
                        let _ = self.store.rename(&id, title, meta.title_at);
                        settings_dirty = true;
                        known_dirty = true;
                    }
                }
                if let Some(read) = meta.read {
                    // `read = Some(false)` MUST NEVER unset a local read mark (unmarking
                    // propagates exclusively via `unmarked_read` tombstones).
                    if read && self.store.known.read_book(&id).is_none() && !unmarked(&id) {
                        let mut rb = hanstat::known::ReadBook {
                            id: id.clone(),
                            title: entry.title.clone(),
                            read: 0, // A shelf flag has no mark timestamp.
                            no_words: true,
                            ..Default::default()
                        };
                        rb.set_lang(entry.stats.language.lang());
                        self.store.known.set_read(rb);
                        known_dirty = true;
                    }
                }
            } else if let Some(true) = meta.read
                && self.store.known.read_book(&id).is_none()
                && !unmarked(&id)
            {
                self.store.known.set_read(hanstat::known::ReadBook {
                    id: id.clone(),
                    korean: false,
                    title: meta.title.clone().unwrap_or_default(),
                    read: 0,
                    no_words: true,
                    ..Default::default()
                });
                known_dirty = true;
            }
        }
        if settings_dirty {
            let _ = self.store.settings.save();
        }
        if sync_tombstones.prune_unmarked_read(&mut self.store.known) {
            known_dirty = true;
        }
        if known_dirty {
            let _ = self.store.known.save();
        }

        let mut cols_dirty = false;
        for cols_sync in &outcome.applied_columns {
            if merge_custom_columns_sync(&mut self.store.columns, cols_sync) {
                cols_dirty = true;
            }
        }
        if let Some(cl) = outcome.applied_column_layout
            && crate::sync_backend::apply_desktop_column_layout(&mut self.store.columns, &cl)
        {
            cols_dirty = true;
        }
        if cols_dirty {
            let _ = self.store.columns.save();
        }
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

        if let Some((ps, choice)) = outcome.applied_reader_settings {
            self.apply_synced_reader_settings(&ps, choice, cx);
        }
        crate::sync_backend::SettingsSyncTimestamps(outcome.settings_at).merge_and_save();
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
        if outcome.need_voices_reload {
            self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
            if let Some(ref sel) = self.tts.config.local_designed
                && !self
                    .tts
                    .config
                    .saved_local_voices
                    .iter()
                    .any(|v| &v.id == sel)
            {
                self.tts.config.local_designed = None;
                self.tts.config.save();
            }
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
        self.store.rebuild_books_from_history();
        self.store.refresh_reading_summary();
        if outcome.need_recompute || known_dirty {
            self.auto_refresh_done_key = None;
            let rule_changed = self.reload_synced_plan_settings(cx);
            self.trigger_read_rule_reconcile(rule_changed, 0, true, cx);
        }
        self.backfill_place_progress_async(cx);
    }

    pub fn resolve_sync_conflict(
        &mut self,
        book_id: String,
        source_device: String,
        use_remote: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.sync_conflicts.iter().position(|c| {
            c.book_id == book_id && (source_device.is_empty() || c.source_device == source_device)
        }) else {
            return;
        };
        let conflict = self.sync_conflicts[pos].clone();
        let book_path = self
            .store
            .books
            .iter()
            .find(|b| b.id == conflict.book_id)
            .map(|b| b.path.clone());
        let settled = conflict.remote_place.revision.clone();
        let res = if use_remote {
            resolve_conflict_use_remote(
                &conflict.book_id,
                book_path.as_deref(),
                conflict.remote_place,
            )
        } else {
            resolve_conflict_keep_desktop(&conflict.book_id, &conflict.remote_place.revision)
        };
        match res {
            Ok(()) => {
                self.sync_conflicts.retain(|c| {
                    c.book_id != conflict.book_id
                        || !use_remote && c.remote_place.revision != settled
                });
                self.store.refresh_reading_summary();
                if use_remote {
                    self.backfill_place_progress_async(cx);
                }
                if is_dropbox_connected() {
                    self.sync_dropbox_internal(false, cx);
                }
                self.push_toast(
                    if use_remote {
                        format!(
                            "“{}” is now at the position from {}",
                            conflict.title, conflict.source_device
                        )
                    } else {
                        format!(
                            "Kept the position on this computer for “{}”",
                            conflict.title
                        )
                    },
                    cx,
                );
            }
            Err(e) => self.push_toast(format!("The position was not changed: {e}"), cx),
        }
    }

    pub fn go_back_to_left_place_ui(&mut self, book_id: String, cx: &mut Context<Self>) {
        let Some(left) = self
            .left_places
            .iter()
            .find(|l| l.book_id == book_id)
            .cloned()
        else {
            return;
        };
        let book_path = self
            .store
            .books
            .iter()
            .find(|b| b.id == left.book_id)
            .map(|b| b.path.clone());
        match crate::sync_backend::go_back_to_left_place(&left, book_path.as_deref()) {
            Ok(()) => {
                self.left_places = crate::sync_backend::left_places().0;
                self.store.refresh_reading_summary();
                self.backfill_place_progress_async(cx);
                if is_dropbox_connected() {
                    self.sync_dropbox_internal(false, cx);
                }
                self.push_toast(
                    format!(
                        "“{}” is back at chapter {}",
                        left.title,
                        left.place.locator.spine + 1
                    ),
                    cx,
                );
                cx.notify();
            }
            Err(e) => self.push_toast(format!("The position was not changed: {e}"), cx),
        }
    }

    pub fn dismiss_left_place(&mut self, book_id: String, cx: &mut Context<Self>) {
        crate::sync_backend::update_left_places(|places| {
            places.remove(&book_id);
        });
        self.left_places = crate::sync_backend::left_places().0;
        cx.notify();
    }
}

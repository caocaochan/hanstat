//! Desktop backup orchestration. Portable state is produced by the LAN snapshot exporter.
use crate::app::YeduApp;
use gpui::Context;
use hanstat_sync::backup::{self, Input, Manifest, Profile, Scope};
use std::path::{Path, PathBuf};

pub struct Prepared {
    pub _temporary: tempfile::TempDir,
    pub directory: PathBuf,
    pub manifest: Manifest,
    pub profile: Profile,
}
pub struct State {
    /// `[Books, Fonts & backgrounds, Audio, Dictionaries, Card pictures and audio]`
    pub scopes: [bool; 5],
    pub busy: bool,
    pub replace_armed: bool,
    pub prepared: Option<Prepared>,
    pub message: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            scopes: [true, false, false, false, false],
            busy: false,
            replace_armed: false,
            prepared: None,
            message: None,
        }
    }
}
fn collect(root: &Path, prefix: &str, scope: Scope, inputs: &mut Vec<Input>) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if entry
                .metadata()
                .map_err(|e| e.to_string())?
                .file_attributes()
                & 0x400
                != 0
            {
                continue;
            }
        }
        let path = format!("{prefix}/{name}");
        if kind.is_dir() {
            collect(&entry.path(), &path, scope.clone(), inputs)?;
        } else if kind.is_file() {
            inputs.push(Input {
                path,
                scope: scope.clone(),
                source: entry.path(),
            });
        }
    }
    Ok(())
}
pub fn export(
    path: &Path,
    profile: &Profile,
    books: &[(String, PathBuf)],
    scopes: [bool; 5],
) -> Result<Manifest, String> {
    let app = hanstat::models::app_dir();
    export_with_app_dir(path, profile, books, scopes, &app)
}

fn export_with_app_dir(
    path: &Path,
    profile: &Profile,
    books: &[(String, PathBuf)],
    scopes: [bool; 5],
    app: &Path,
) -> Result<Manifest, String> {
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let profile_path = temporary.path().join("profile.json");
    std::fs::write(
        &profile_path,
        serde_json::to_vec(profile).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let mut inputs = vec![Input {
        path: "profile.json".into(),
        scope: Scope::Profile,
        source: profile_path,
    }];
    let progress = temporary.path().join(backup::PROGRESS);
    hanstat::progress_history::flush();
    hanstat::progress_history::request(
        serde_json::json!({"op":"backup_write","path":progress.to_string_lossy()}),
    )
    .map_err(|e| e.to_string())?;
    inputs.push(Input {
        path: backup::PROGRESS.into(),
        scope: Scope::Profile,
        source: progress,
    });
    if let Some(comics) = hanstat::comics::backup()? {
        let list = temporary.path().join(backup::COMICS);
        std::fs::write(&list, comics).map_err(|e| e.to_string())?;
        inputs.push(Input {
            path: backup::COMICS.into(),
            scope: Scope::Profile,
            source: list,
        });
    }
    let pictures = hanstat::covers::store().pictures();
    for name in hanstat::covers::used_pictures()? {
        if pictures.has(&name) {
            inputs.push(Input {
                path: format!("{}{name}.jpg", backup::COVERS),
                scope: Scope::Profile,
                source: pictures.path(&name),
            });
        }
    }
    let analysis_dir = crate::sync_backend::synced_analysis_dir();
    let known: std::collections::HashSet<&str> = books.iter().map(|(id, _)| id.as_str()).collect();
    if let Ok(entries) = std::fs::read_dir(&analysis_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // Not those of books that are gone.
            let id = name.strip_suffix(".zst").unwrap_or(name);
            if !known.contains(id) {
                continue;
            }
            let rel = format!("{}{name}", backup::ANALYSIS);
            if p.is_file() && backup::is_analysis(&rel) {
                inputs.push(Input {
                    path: rel,
                    scope: Scope::Profile,
                    source: p,
                });
            }
        }
    }
    if scopes[0] {
        for (id, source) in books {
            if source.is_file() {
                let name = source
                    .file_name()
                    .ok_or("Missing book filename")?
                    .to_string_lossy();
                inputs.push(Input {
                    path: format!("books/{id}/{name}"),
                    scope: Scope::Books,
                    source: source.clone(),
                });
            }
        }
    }
    let review_places = hanstat_review::desk::Places::within(app);
    if review_places.cards.is_file() {
        let review_out = temporary.path().join(backup::REVIEW);
        let db = hanstat_review::Store::reader(&review_places.cards).map_err(|e| e.to_string())?;
        hanstat_review::backup::write_zst(&db, &review_out).map_err(|e| e.to_string())?;
        inputs.push(Input {
            path: backup::REVIEW.into(),
            scope: Scope::Profile,
            source: review_out,
        });
    }
    if scopes[1] {
        collect(
            &app.join("fonts"),
            "fonts",
            Scope::FontsAndBackgrounds,
            &mut inputs,
        )?;
        collect(
            &app.join("vn-backgrounds"),
            "vn-backgrounds",
            Scope::FontsAndBackgrounds,
            &mut inputs,
        )?;
    }
    if scopes[2] {
        collect(
            &hanstat::models::cache_dir().join("tts"),
            "audio",
            Scope::Audio,
            &mut inputs,
        )?;
    }
    if scopes[3] {
        collect(
            &hanstat::dict::root(),
            "dictionaries",
            Scope::Dictionaries,
            &mut inputs,
        )?;
    }
    if scopes[4] {
        collect(
            &review_places.media,
            "review-media",
            Scope::ReviewMedia,
            &mut inputs,
        )?;
    }
    let output = temporary.path().join("backup.yedubak");
    backup::export(&output, "desktop", &inputs, |_| {})?;
    std::fs::copy(&output, path).map_err(|e| e.to_string())?;
    backup::inspect(path)
}
pub fn prepare(path: &Path) -> Result<Prepared, String> {
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let directory = temporary.path().join("verified");
    let manifest = backup::stage(path, &directory, |_| {})?;
    let profile: Profile = serde_json::from_reader(
        std::fs::File::open(directory.join("profile.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for book in &profile.books {
        if !hanstat_sync::lan::is_book_id(&book.id) {
            return Err("Invalid backup book ID".into());
        }
    }
    Ok(Prepared {
        _temporary: temporary,
        directory,
        manifest,
        profile,
    })
}
/// A backup made before version 2 has no Progress history and leaves this one alone.
fn restore_progress(directory: &Path, replace: bool) -> Result<(), String> {
    use hanstat::progress_history as history;
    let file = directory.join(backup::PROGRESS);
    history::flush();
    if file.is_file() {
        history::request(
            serde_json::json!({"op":"backup_read","path":file.to_string_lossy(),"replace":replace}),
        )
        .map_err(|e| e.to_string())?;
        history::GOAL_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    history::reconcile(None);
    Ok(())
}
/// A backup without comics leaves these alone. Their files are not in it.
fn restore_comics(directory: &Path, replace: bool) -> Result<(), String> {
    let file = directory.join(backup::COMICS);
    if !file.is_file() {
        return Ok(());
    }
    let saved = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    hanstat::comics::restore(&saved, replace)
}
/// Restores `review.db.zst` from a backup; on replace with no review backup, clears local Review data.
fn restore_review(directory: &Path, replace: bool) -> Result<(), String> {
    let file = directory.join(backup::REVIEW);
    let places = hanstat_review::desk::Places::within(&hanstat::models::app_dir());
    if !file.is_file() {
        if replace {
            hanstat_review::storage::delete_all(&places).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    if let Some(parent) = places.cards.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut store = hanstat_review::Store::open(&places.cards).map_err(|e| e.to_string())?;
    if replace {
        store
            .restore(&file, &places.backups)
            .map_err(|e| e.to_string())?;
    } else {
        std::fs::create_dir_all(&places.work).map_err(|e| e.to_string())?;
        let _ = hanstat_review::backup::keep(&store, &places.backups, "restore");
        hanstat_review::backup::with_opened(&file, &places.work, |other| {
            hanstat_review::sync::merge_from_db(&mut store, other)
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
/// Everything a restore does below the window. Replacing moves the assets it
/// takes away to `replace`. The caller makes the rollback backup first.
pub fn restore(
    store: &mut crate::store::YeduStore,
    prepared: Prepared,
    replace: Option<&Path>,
) -> Result<crate::sync_backend::LanPollOutcome, String> {
    if let Some(rollback) = replace {
        let keep = prepared
            .profile
            .books
            .iter()
            .map(|b| b.id.clone())
            .collect();
        replace_assets(&prepared, rollback)?;
        crate::sync_backend::reset_portable_profile_for_replace(store, &keep)?;
        // A backup from before languages had their own decks: take its one
        // choice and divide that.
        if let Some(theirs) = &prepared.profile.settings.anki_config
            && theirs.sources.is_none()
        {
            let (mut anki, _) = hanstat::anki::Settings::load();
            anki.sources = None;
            anki.save()?;
        }
    } else {
        merge_assets(&prepared)?;
    }
    let pictures = hanstat::covers::store().pictures();
    for entry in &prepared.manifest.files {
        let name = entry.path.strip_prefix(backup::COVERS);
        if let Some(name) = name.and_then(|n| n.strip_suffix(".jpg")) {
            let bytes = std::fs::read(prepared.directory.join(&entry.path));
            pictures.put(name, &bytes.map_err(|e| e.to_string())?)?;
        }
    }
    let mut files = Vec::new();
    for entry in prepared
        .manifest
        .files
        .iter()
        .filter(|f| f.scope == Scope::Books)
    {
        let id = entry
            .path
            .split('/')
            .nth(1)
            .ok_or("Missing backup book ID")?;
        files.push(hanstat::books::import(
            &hanstat::books::dir_in(&hanstat::history::History::path()),
            &prepared.directory.join(&entry.path),
            Some(id),
        )?);
    }
    for entry in &prepared.manifest.files {
        if let Some(id) = entry
            .path
            .strip_prefix(backup::ANALYSIS)
            .and_then(|n| n.strip_suffix(".zst"))
            && let Ok(bytes) = std::fs::read(prepared.directory.join(&entry.path))
        {
            let _ = crate::sync_backend::import_synced_analysis_to_desktop(id, &bytes);
        }
    }
    if let Some(ref ak) = prepared.profile.settings.anki_known {
        crate::sync_backend::merge_remote_anki_known(ak);
    }
    let outcome = crate::sync_backend::merge_backup(store, prepared.profile, files)?;
    restore_progress(&prepared.directory, replace.is_some())?;
    restore_comics(&prepared.directory, replace.is_some())?;
    restore_review(&prepared.directory, replace.is_some())?;
    Ok(outcome)
}
pub fn merge_assets(prepared: &Prepared) -> Result<(), String> {
    for entry in &prepared.manifest.files {
        let target = match entry.scope {
            Scope::Profile | Scope::Books => continue,
            Scope::Audio => hanstat::models::cache_dir().join("tts").join(
                entry
                    .path
                    .strip_prefix("audio/")
                    .ok_or("Invalid audio path")?,
            ),
            _ => hanstat::models::app_dir().join(&entry.path),
        };
        if target.exists() {
            continue;
        }
        let parent = target.parent().ok_or("Invalid asset path")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        // Never follow a pre-existing parent symlink/junction out of the selected roots.
        let root = if entry.scope == Scope::Audio {
            hanstat::models::cache_dir().join("tts")
        } else {
            hanstat::models::app_dir()
        };
        if !parent
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("An asset destination leaves the profile directory".into());
        }
        let source = prepared.directory.join(&entry.path);
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|e| e.to_string())?;
        let mut input = std::fs::File::open(source).map_err(|e| e.to_string())?;
        std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
        output.sync_all().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Replace asset directories present in `prepared.manifest`, keeping pre-existing
/// live directories under `rollback_root` via `backup::replace_directory`.
pub fn replace_assets(prepared: &Prepared, rollback_root: &Path) -> Result<(), String> {
    let app = hanstat::models::app_dir();
    let specs: &[(&str, Scope, PathBuf)] = &[
        ("fonts", Scope::FontsAndBackgrounds, app.join("fonts")),
        (
            "vn-backgrounds",
            Scope::FontsAndBackgrounds,
            app.join("vn-backgrounds"),
        ),
        (
            "audio",
            Scope::Audio,
            hanstat::models::cache_dir().join("tts"),
        ),
        ("dictionaries", Scope::Dictionaries, hanstat::dict::root()),
        ("review-media", Scope::ReviewMedia, app.join("review-media")),
    ];
    for (prefix, scope, live_dir) in specs {
        let has_scope = prepared
            .manifest
            .files
            .iter()
            .any(|f| f.scope == *scope && f.path.starts_with(&format!("{prefix}/")));
        if !has_scope {
            continue;
        }
        let staged_dir = prepared.directory.join(prefix);
        if !staged_dir.is_dir() {
            continue;
        }
        if let Some(parent) = live_dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if live_dir.exists() {
            std::fs::create_dir_all(rollback_root).map_err(|e| e.to_string())?;
            let rollback_dir = rollback_root.join(prefix);
            let copy_stage = live_dir.with_extension("restore-stage");
            if copy_stage.exists() {
                let _ = std::fs::remove_dir_all(&copy_stage);
            }
            copy_dir_tree(&staged_dir, &copy_stage)?;
            backup::replace_directory(&copy_stage, live_dir, &rollback_dir)
                .inspect_err(|_| drop(std::fs::remove_dir_all(&copy_stage)))?;
        } else {
            copy_dir_tree(&staged_dir, live_dir)?;
        }
    }
    Ok(())
}

fn copy_dir_tree(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if kind.is_dir() {
            copy_dir_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            let mut input = std::fs::File::open(entry.path()).map_err(|e| e.to_string())?;
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|e| e.to_string())?;
            std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
            output.sync_all().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn backup_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl YeduApp {
    pub fn export_backup(&mut self, cx: &mut Context<Self>) {
        self.backup.busy = true;
        let reader = crate::sync_backend::LanReaderState {
            layout: self.reader_layout,
            theme_id: self.reader_theme_id.clone(),
            font_size: self.reader_font_size,
            line_height: self.reader_line_height,
            prefs: self.reader_prefs.clone(),
        };
        let profile = match crate::sync_backend::backup_snapshot(&self.store, &reader) {
            Ok(profile) => profile,
            Err(e) => {
                self.backup.busy = false;
                self.backup.message = Some(e);
                cx.notify();
                return;
            }
        };
        let books: Vec<_> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        let scopes = self.backup.scopes;
        cx.spawn(async move |this, cx| {
            let path = rfd::AsyncFileDialog::new()
                .set_file_name("夜读.yedubak")
                .add_filter("夜读 backup", &["yedubak"])
                .save_file()
                .await;
            let result = if let Some(path) = path {
                Some(
                    cx.background_executor()
                        .spawn(async move { export(path.path(), &profile, &books, scopes) })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update(cx, |a, cx| {
                a.backup.busy = false;
                a.backup.message = result.map(|r| {
                    r.map(|m| format!("Exported {} files · {} bytes", m.files.len(), m.total_bytes))
                        .unwrap_or_else(|e| e)
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub fn inspect_backup(&mut self, cx: &mut Context<Self>) {
        self.backup.busy = true;
        cx.spawn(async move |this, cx| {
            let path = rfd::AsyncFileDialog::new()
                .add_filter("夜读 backup", &["yedubak"])
                .pick_file()
                .await;
            let result = if let Some(path) = path {
                Some(
                    cx.background_executor()
                        .spawn(async move { prepare(path.path()) })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update(cx, |a, cx| {
                a.backup.busy = false;
                if let Some(result) = result {
                    match result {
                        Ok(prepared) => {
                            a.backup.prepared = Some(prepared);
                            a.backup.replace_armed = false;
                            a.backup.message = None;
                        }
                        Err(e) => {
                            a.backup.prepared = None;
                            a.backup.replace_armed = false;
                            a.backup.message = Some(e);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn merge_prepared_backup(&mut self, cx: &mut Context<Self>) {
        let Some(prepared) = self.backup.prepared.take() else {
            return;
        };
        let result = restore(&mut self.store, prepared, None);
        match result {
            Ok(outcome) => {
                if let Some((settings, choice)) = outcome.applied_reader_settings {
                    self.apply_synced_reader_settings(&settings, choice, cx);
                }
                if !outcome.import_paths.is_empty() {
                    self.enqueue_synced_import_paths(outcome.import_paths, cx);
                }
                self.saved_words = crate::saved_words::words().unwrap_or_default();
                self.custom_themes = crate::theme::load_custom_themes();
                self.reload_reader_presets(cx);
                self.bookmarks = crate::reader_state::BookmarksStore::load();
                self.dict_engine.reload();
                // Analyses that came with it are used now.
                self.auto_refresh_done_key = None;
                self.trigger_library_recompute(cx);
                self.reload_comics(None, cx);
                self.review_synced(cx);
                self.backup.replace_armed = false;
                self.backup.message = Some("Merged backup into the current profile.".into());
            }
            Err(e) => self.backup.message = Some(e),
        }
        cx.notify();
    }

    pub fn replace_prepared_backup(&mut self, cx: &mut Context<Self>) {
        let Some(prepared) = self.backup.prepared.take() else {
            return;
        };
        self.backup.replace_armed = false;
        let ts = backup_unix_secs();
        let backups_dir = hanstat::models::app_dir().join("backups");
        let rollback_name = format!("pre-replace-{ts}.yedubak");
        let rollback_path = backups_dir.join(&rollback_name);
        let rollback_assets_dir = backups_dir.join(format!("pre-replace-assets-{ts}"));

        // 1. Always create an automatic rollback backup before touching local state.
        let reader = crate::sync_backend::LanReaderState {
            layout: self.reader_layout,
            theme_id: self.reader_theme_id.clone(),
            font_size: self.reader_font_size,
            line_height: self.reader_line_height,
            prefs: self.reader_prefs.clone(),
        };
        // Without it nothing is replaced.
        let current_profile = match crate::sync_backend::backup_snapshot(&self.store, &reader) {
            Ok(profile) => profile,
            Err(e) => {
                self.backup.prepared = Some(prepared);
                self.backup.message = Some(e);
                cx.notify();
                return;
            }
        };
        let current_books: Vec<_> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        let has_scope = |s: Scope| prepared.manifest.files.iter().any(|f| f.scope == s);
        let rollback_scopes = [
            true,
            has_scope(Scope::FontsAndBackgrounds),
            has_scope(Scope::Audio),
            has_scope(Scope::Dictionaries),
            has_scope(Scope::ReviewMedia),
        ];

        let result = (|| {
            std::fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;
            export(
                &rollback_path,
                &current_profile,
                &current_books,
                rollback_scopes,
            )?;
            // Windows does not move a folder that has open files: release dictionary
            // and Review handles (active study, audio, and SQLite worker) before replacing.
            self.leave_study(cx);
            if let Some(desk) = self.review.desk.take() {
                desk.flush();
                drop(desk);
            }
            self.review.summary = None;
            self.dict_engine.unload();
            restore(&mut self.store, prepared, Some(&rollback_assets_dir))
        })();
        self.dict_engine.reload();

        match result {
            Ok(outcome) => {
                if let Some((settings, choice)) = outcome.applied_reader_settings {
                    self.apply_synced_reader_settings(&settings, choice, cx);
                }
                if !outcome.import_paths.is_empty() {
                    self.enqueue_synced_import_paths(outcome.import_paths, cx);
                }
                self.saved_words = crate::saved_words::words().unwrap_or_default();
                self.custom_themes = crate::theme::load_custom_themes();
                self.reload_reader_presets(cx);
                self.bookmarks = crate::reader_state::BookmarksStore::load();
                // Analyses that came with it are used now.
                self.auto_refresh_done_key = None;
                self.trigger_library_recompute(cx);
                self.reload_comics(None, cx);
                self.review_synced(cx);
                self.backup.message = Some(format!(
                    "Replaced local profile. Automatic rollback saved to backups/{rollback_name}."
                ));
            }
            Err(e) => {
                self.backup.message = Some(format!(
                    "Replace failed ({e}). Rollback backup: backups/{rollback_name}"
                ));
            }
        }
        cx.notify();
    }
}

pub fn render(app: &YeduApp, th: &crate::theme::YeduTheme, cx: &mut Context<YeduApp>) -> gpui::Div {
    use crate::components::{ButtonVariant, button, card};
    use crate::icons::Icon;
    use gpui::{div, prelude::*, px};
    let mut body = card(th)
        .p(px(18.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child("Backup and restore")
        .child("Profile & Data is always included. Backups contain no sign-in tokens or API keys.");
    let has_review = app.store.settings.review
        || app
            .review_storage
            .summary
            .as_ref()
            .is_some_and(|s| s.exists);
    for (index, label) in [
        "Books",
        "Custom fonts & VN backgrounds",
        "Generated audio",
        "Dictionaries",
        "Card pictures and audio",
    ]
    .into_iter()
    .enumerate()
    {
        if index == 4 && !has_review {
            continue;
        }
        let checked = app.backup.scopes[index];
        body = body.child(
            button(
                ("backup-scope", index),
                label,
                Some(if checked {
                    Icon::Selected
                } else {
                    Icon::Unselected
                }),
                ButtonVariant::Ghost,
                app.backup.busy,
                th,
            )
            .on_click(cx.listener(move |a, _, _, cx| {
                a.backup.scopes[index] = !a.backup.scopes[index];
                cx.notify();
            })),
        );
    }
    body = body.child(
        div()
            .flex()
            .gap(px(8.))
            .child(
                button(
                    "backup-export",
                    "Create backup",
                    Some(Icon::SaveFile),
                    ButtonVariant::Primary,
                    app.backup.busy,
                    th,
                )
                .on_click(cx.listener(|a, _, _, cx| a.export_backup(cx))),
            )
            .child(
                button(
                    "backup-inspect",
                    "Inspect backup…",
                    Some(Icon::Folder),
                    ButtonVariant::Secondary,
                    app.backup.busy,
                    th,
                )
                .on_click(cx.listener(|a, _, _, cx| a.inspect_backup(cx))),
            ),
    );
    if let Some(prepared) = &app.backup.prepared {
        let mut scope_lines = Vec::new();
        for (scope, label) in [
            (Scope::Profile, "Profile & Data"),
            (Scope::Books, "Books"),
            (Scope::FontsAndBackgrounds, "Fonts & VN backgrounds"),
            (Scope::Audio, "Generated audio"),
            (Scope::Dictionaries, "Dictionaries"),
            (Scope::ReviewMedia, "Card pictures and audio"),
        ] {
            let mut count = 0usize;
            let mut bytes = 0u64;
            for f in &prepared.manifest.files {
                if f.scope == scope {
                    count += 1;
                    bytes += f.bytes;
                }
            }
            if count > 0 {
                scope_lines.push(format!(
                    "{label}: {count} file(s) ({:.1} MB)",
                    bytes as f64 / (1024.0 * 1024.0)
                ));
            }
        }
        let armed = app.backup.replace_armed;
        body = body
            .child(format!(
                "{} · {} books · {} files · {:.1} MB · all SHA-256 checksums verified",
                prepared.manifest.device,
                prepared.profile.books.len(),
                prepared.manifest.files.len(),
                prepared.manifest.total_bytes as f64 / (1024.0 * 1024.0),
            ))
            .child(scope_lines.join(" · "))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        button(
                            "backup-merge",
                            "Merge into current profile",
                            Some(Icon::Import),
                            ButtonVariant::Primary,
                            app.backup.busy,
                            th,
                        )
                        .on_click(cx.listener(|a, _, _, cx| a.merge_prepared_backup(cx))),
                    )
                    .child(
                        button(
                            "backup-replace",
                            if armed {
                                "Confirm replace (saves rollback)"
                            } else {
                                "Replace local profile"
                            },
                            Some(Icon::Restore),
                            ButtonVariant::Danger,
                            app.backup.busy,
                            th,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            if a.backup.replace_armed {
                                a.replace_prepared_backup(cx);
                            } else {
                                a.backup.replace_armed = true;
                                a.backup.message = Some(
                                    "Click again to replace your local profile. An automatic rollback .yedubak will be saved first; sign-in tokens and API keys are preserved.".into(),
                                );
                                cx.notify();
                            }
                        })),
                    )
                    .child(
                        button(
                            "backup-cancel",
                            "Cancel",
                            None,
                            ButtonVariant::Ghost,
                            app.backup.busy,
                            th,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.backup.prepared = None;
                            a.backup.replace_armed = false;
                            a.backup.message = None;
                            cx.notify();
                        })),
                    ),
            );
    }
    if app.backup.busy {
        body = body.child("Processing backup…");
    }
    if let Some(message) = &app.backup.message {
        body = body.child(message.clone());
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_backup_export_prepare_and_copy_dir_tree_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let book_file = tmp.path().join("sample.txt");
        std::fs::write(&book_file, "Hello 夜读 backup test").unwrap();

        let book_id = "0".repeat(64);
        let mut profile = Profile::default();
        profile.books.push(hanstat_sync::lan::Offer {
            id: book_id.clone(),
            title: "Sample".into(),
            filename: "sample.txt".into(),
            format: hanstat_sync::lan::BookFormat::Txt,
            bytes: Some(23),
            place: None,
            options: None,
            shelf: None,
            saved_items: None,
            added_at: 1000,
            audio_files: Vec::new(),
            analysis: None,
        });

        let archive = tmp.path().join("out.yedubak");
        let manifest = export_with_app_dir(
            &archive,
            &profile,
            &[(book_id.clone(), book_file)],
            [true, false, false, false, false],
            tmp.path(),
        )
        .unwrap();
        assert_eq!(manifest.files.len(), 3);

        let prepared = prepare(&archive).unwrap();
        assert_eq!(prepared.profile.books.len(), 1);
        assert_eq!(prepared.profile.books[0].id, book_id);

        // Verify directory copy + atomic replace_directory rollback behavior.
        let src = tmp.path().join("src-dir");
        let live = tmp.path().join("live-dir");
        let stage = tmp.path().join("stage-dir");
        let rollback = tmp.path().join("rollback-dir");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("new.ttf"), b"new-font").unwrap();
        std::fs::create_dir_all(&live).unwrap();
        std::fs::write(live.join("old.ttf"), b"old-font").unwrap();

        copy_dir_tree(&src, &stage).unwrap();
        backup::replace_directory(&stage, &live, &rollback).unwrap();
        assert_eq!(std::fs::read(live.join("new.ttf")).unwrap(), b"new-font");
        assert_eq!(
            std::fs::read(rollback.join("old.ttf")).unwrap(),
            b"old-font"
        );
    }
}

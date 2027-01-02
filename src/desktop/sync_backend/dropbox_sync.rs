//! Dropbox sync and signing in.

use super::*;

/// One book entry stored in the user's Dropbox App Folder (`/books/`).
#[derive(Clone, Debug)]
pub struct CloudBookEntry {
    pub book_id: String,
    pub file: CloudFile,
    pub title: String,
    pub format: String,
    pub size_bytes: u64,
    pub local_present: bool,
}

/// One unresolved reading-position conflict between desktop and a synced phone/cloud device.
/// Chapter numbers (`local_chapter`, `remote_chapter`) are 1-based for display.
#[derive(Clone, Debug)]
pub struct SyncConflict {
    pub book_id: String,
    pub title: String,
    pub source_device: String,
    pub local_chapter: usize,
    pub remote_chapter: usize,
    pub remote_place: lan::Place,
    /// Found by a Dropbox sync. The next complete one brings the whole list again.
    pub dropbox: bool,
}

pub fn resolve_conflict_keep_desktop(book_id: &str, remote_rev: &str) -> Result<(), String> {
    Revisions::update(|revs| {
        revs.adopt_base(book_id, remote_rev);
    })
}

pub fn resolve_conflict_use_remote(
    book_id: &str,
    book_path: Option<&std::path::Path>,
    remote_place: lan::Place,
) -> Result<(), String> {
    let path = book_path.ok_or_else(|| {
        "Book file is missing locally; cannot apply remote reading position.".to_owned()
    })?;
    let (offset, _) =
        hanstat::android_lan_core::transport::read_position(path, book_id, &remote_place, None)
            .map_err(|e| format!("Could not resolve remote reading position in local book: {e}"))?;
    Revisions::update(|revs| revs.accept(book_id, remote_place, offset))?
}

/// Snapshot captured on the UI thread before running a full Dropbox cloud sync in the background.
pub struct DropboxSyncInput {
    pub books: Vec<(String, String, PathBuf)>,
    pub reader: LanReaderState,
    pub known: hanstat::known::Settings,
    pub columns: Columns,
    pub settings: hanstat::settings::Settings,
    pub prefs: PeerSyncPrefs,
    pub manual: bool,
    pub active_reader_book_id: Option<String>,
    /// Snapshot of local reading positions before HTTP sync so in-flight reader moves aren't clobbered.
    pub expected_places: BTreeMap<String, Option<LeftAt>>,
    /// Books currently in the 8-second undo-delete window (excluded from auto-upload/auto-download).
    pub pending_delete_ids: HashSet<String>,
}

pub(super) fn should_upload_dropbox_audio_batch(
    manual: bool,
    is_active_reader_book: bool,
    missing: &[(String, PathBuf)],
    now: std::time::SystemTime,
) -> bool {
    let rels: Vec<&str> = missing.iter().map(|(rel, _)| rel.as_str()).collect();
    let newest_mtime_secs = missing
        .iter()
        .filter_map(|(_, p)| {
            std::fs::metadata(p)
                .ok()?
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs())
        })
        .max();
    let now_secs = now
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    dropbox::should_upload_audio_batch(
        manual,
        is_active_reader_book,
        &rels,
        newest_mtime_secs,
        now_secs,
    )
}

/// Structured side-effects returned from `sync_dropbox_now_blocking` for `YeduApp` to apply on UI thread.
#[derive(Default)]
pub struct DropboxSyncOutcome {
    pub summary: String,
    pub warnings: Vec<String>,
    /// The dictionaries need so much space that the user has to agree.
    pub ask_space: Option<AskSpace>,
    pub conflicts: Vec<SyncConflict>,
    pub import_paths: Vec<PathBuf>,
    pub deleted_book_ids: Vec<String>,
    pub reset_book_ids: Vec<String>,
    pub applied_book_options: BTreeMap<String, BookOptions>,
    pub applied_book_segmenters: BTreeMap<String, Option<hanstat::segment::SegmenterKind>>,
    pub applied_book_sections: BTreeMap<String, Vec<bool>>,
    pub applied_shelf: BTreeMap<String, ShelfMeta>,
    pub applied_reader_settings: Option<(PortableSettings, SettingsChoice)>,
    pub applied_vocab: Vec<lan::VocabularyConfig>,
    pub applied_columns: Vec<CustomColumnsSync>,
    pub applied_skip_hapax: Option<bool>,
    pub applied_studied_languages: Option<Vec<hanstat_reading_core::lang::Lang>>,
    pub applied_lt_settings: Option<(Option<String>, Option<bool>)>,
    pub applied_reading_speeds: Option<lan::ReadingSpeedsSync>,
    pub applied_mascot_sound: Option<lan::MascotSyncSettings>,
    pub applied_shortcuts: Option<lan::ShortcutsSync>,
    pub applied_column_layout: Option<lan::ColumnLayoutSync>,
    pub applied_app_appearance: Option<lan::AppAppearanceSync>,
    /// The time stamps of the settings above. What the user has changed since
    /// then is newer.
    pub settings_at: lan::SettingsSyncTimestamps,
    pub need_dict_reload: bool,
    pub need_fonts_reload: bool,
    pub need_lt_reload: bool,
    pub need_bookmarks_reload: bool,
    pub need_voices_reload: bool,
    pub need_custom_themes_reload: bool,
    pub need_reader_presets_reload: bool,
    pub need_saved_words_reload: bool,
    pub need_comics_reload: bool,
    pub need_review_reload: bool,
    pub need_tts_reload: bool,
    pub need_recompute: bool,
}

impl DropboxSyncOutcome {
    /// Say that something of another device could not be kept here. The next
    /// sync tries it again.
    fn not_saved(&mut self, what: &str, error: &str) -> bool {
        let note = format!("Could not save {what} from another device: {error}");
        if !self.warnings.contains(&note) {
            self.warnings.push(note);
        }
        false
    }

    /// UI settings are applied after the network job returns. Never attach a
    /// winning remote clock to the old value in the captured desktop snapshot.
    pub(super) fn reflect_pending_settings(&self, published: &mut PortableSettings) {
        if let Some(value) = &self.applied_reading_speeds {
            published.reading_speeds = Some(value.clone());
        }
        if let Some(value) = &self.applied_mascot_sound {
            published.mascot_sound = Some(value.clone());
        }
        if let Some(value) = &self.applied_column_layout {
            published.column_layout = Some(value.clone());
        }
        if let Some(value) = &self.applied_shortcuts {
            published.shortcuts = Some(value.clone());
        }
        if let Some(value) = &self.applied_app_appearance {
            published.app_appearance = Some(value.clone());
        }
    }

    /// Drop the settings that the user changed while the sync was running.
    pub fn keep_newer_settings(&mut self, now: &lan::SettingsSyncTimestamps) {
        let was = &self.settings_at;
        let newer = |key: &str| now.get(key) > was.get(key);
        self.applied_skip_hapax.take_if(|_| newer("skip_hapax"));
        self.applied_studied_languages
            .take_if(|_| newer("studied_languages"));
        self.applied_reading_speeds
            .take_if(|_| newer("reading_speeds"));
        self.applied_mascot_sound.take_if(|_| newer("mascot_sound"));
        self.applied_shortcuts.take_if(|_| newer("shortcuts"));
        self.applied_column_layout
            .take_if(|_| newer("column_layout"));
        self.applied_app_appearance
            .take_if(|_| newer("app_appearance"));
        if let Some((_, choice)) = &mut self.applied_reader_settings {
            choice.direction &= !newer("direction");
            choice.typography &= !newer("typography");
            choice.theme &= !newer("theme");
            choice.reader_prefs &= !newer("reader_prefs");
        }
    }
}

pub(super) fn sync_review_cloud(
    client: &Client,
    sync_media: bool,
) -> Result<hanstat_review::sync::SyncOutcome, String> {
    let places = hanstat_review::desk::Places::within(&hanstat::models::app_dir());
    if let Some(parent) = places.cards.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut store = hanstat_review::Store::open(&places.cards).map_err(|e| e.to_string())?;
    hanstat_review::sync::sync_cloud_with(
        &mut store,
        &places.media,
        dropbox::REVIEW_FOLDER,
        dropbox::REVIEW_MEDIA_FOLDER,
        sync_media,
        |dir| Ok(client.list(dir)?.into_iter().map(|f| f.path).collect()),
        |path, max| client.get(path, max),
        |path, bytes| client.put(path, bytes),
    )
}

pub(super) fn sync_progress_cloud(
    client: &Client,
    mask: u8,
    say: Say,
) -> Result<Vec<String>, String> {
    use hanstat::progress_history as history;
    history::flush();
    // Files in the cloud stay there, so nothing that is about to be removed.
    let tidy = history::tidy_first(|| client.check().map(|_| history::tidy_step()), say)?;
    let paths = client.list("/progress-v1")?;
    let mut session = hanstat::progress_history::Session::open().map_err(|e| e.to_string())?;
    let mut left_out = sync_progress_pages(
        mask,
        tidy,
        paths.into_iter().map(|f| f.path).collect(),
        |v| session.request(v).map_err(|e| e.to_string()),
        |path| client.get(path, 1 << 20),
        |path, bytes| client.put(path, bytes),
        say,
    )?;
    if !tidy {
        left_out.push(history::NOT_TIDY.to_owned());
    }
    Ok(left_out)
}

/// Shows what is going on, and how much is done of how much.
pub(super) type Say<'a> = &'a dyn Fn(&str, u64, u64);
/// Files of the history that are on their way at once. Each is small, so most
/// of the time goes by waiting for Dropbox.
const PAGES_AT_ONCE: usize = 8;

/// Returns what was left out. One damaged page doesn't stop the others.
pub(super) fn sync_progress_pages(
    mask: u8,
    send: bool,
    paths: Vec<String>,
    mut request: impl FnMut(serde_json::Value) -> Result<serde_json::Value, String>,
    download: impl Fn(&str) -> Result<Vec<u8>, String> + Sync,
    mut upload: impl FnMut(&str, &[u8]) -> Result<(), String>,
    say: Say,
) -> Result<Vec<String>, String> {
    use serde_json::{Value, json};
    const DIR: &str = "/progress-v1";
    let names = paths
        .iter()
        .filter_map(|path| path.rsplit('/').next())
        .collect::<Vec<_>>();
    let manifest = request(json!({"op":"cloud","mask":mask,"names":names}))?;
    let mut failed = hanstat_progress::exchange::PageProblems::default();
    let mut in_a_row = 0;
    let names: Vec<_> = manifest["download"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut done = 0;
    let fetched = names.chunks(PAGES_AT_ONCE).flat_map(|names| {
        std::thread::scope(|threads| {
            let download = &download;
            let all: Vec<_> = names
                .iter()
                .map(|name| threads.spawn(move || download(&format!("{DIR}/{name}"))))
                .collect();
            let data = all.into_iter().map(|t| {
                t.join()
                    .unwrap_or_else(|_| Err("The download stopped.".into()))
            });
            names.iter().copied().zip(data).collect::<Vec<_>>()
        })
    });
    for (name, data) in fetched {
        done += 1;
        let (n, of) = (done, names.len() as u64);
        say(
            &format!("Receiving progress history: file {n} of {of}"),
            n,
            of,
        );
        let receive = || -> Result<Value, String> {
            let data = data?;
            let chunk: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
            let hash = chunk["checksum"].as_str().ok_or("Missing checksum")?;
            if !name.ends_with(&format!("-{hash}.json")) {
                return Err("Progress file mismatch".into());
            }
            let category = name.split('-').next().unwrap_or_default();
            let category = category.parse::<u8>().map_err(|e| e.to_string())?;
            request(json!({"op":"receive","category":category,"chunk":chunk}))
        };
        match receive() {
            Ok(ack) => {
                failed.skipped(&ack);
                in_a_row = 0;
            }
            Err(e) => {
                failed.add(1, &e);
                in_a_row += 1;
                // Not the pages, but the connection or the disk.
                if in_a_row == 5 {
                    break;
                }
            }
        }
    }
    let id = manifest["device"].as_str().ok_or("Missing device")?;
    let mut sent = 0;
    let skip_origins = manifest["skip_origins"].clone();
    for category in [1u8, 2, 4, 8].into_iter().filter(|n| send && mask & n != 0) {
        let mut cursor = manifest["cursor"][category.to_string()]
            .as_i64()
            .unwrap_or_default();
        loop {
            let page = request(
                json!({"op":"page","cursor":cursor,"category":category,"skip_origins":skip_origins}),
            )?;
            if page["done"] == true {
                break;
            }
            cursor = page["cursor"].as_i64().ok_or("Missing cursor")?;
            let hash = page["checksum"].as_str().ok_or("Missing checksum")?;
            upload(
                &format!("{DIR}/{category}-{id}-{cursor}-{hash}.json"),
                page.to_string().as_bytes(),
            )?;
            sent += page["entries"].as_u64().unwrap_or(0);
            say(&hanstat_progress::exchange::moving(true, sent, 0), 0, 0);
        }
    }
    Ok(failed.told())
}

/// The library's files in Dropbox by lowercase path.
pub(super) fn by_path(files: Vec<CloudFile>) -> BTreeMap<String, CloudFile> {
    files
        .into_iter()
        .map(|f| (f.path.to_lowercase(), f))
        .collect()
}

/// Files on their way to and from Dropbox.
pub(super) fn staging_dir() -> PathBuf {
    hanstat::models::app_dir().join(hanstat::books::SYNC_STAGING)
}

/// What is needed to go on with a transfer that broke off.
pub(super) fn transfer_dir() -> PathBuf {
    hanstat::dict::sync_files::cloud_dir(&hanstat::models::app_dir())
}

/// Get a book and check that it is the one it says. The file is in a folder of
/// its own below [`staging_dir`].
pub(super) fn fetch_book(
    client: &Client,
    id: &str,
    file: &CloudFile,
    name: &str,
    format: BookFormat,
    span: Span,
) -> Result<PathBuf, String> {
    if file.bytes > format.max_bytes() {
        return Err("The file is too large.".to_owned());
    }
    let safe: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"/\:<>"|?*"#.contains(*c))
        .take(75)
        .collect();
    let stem = match safe.trim() {
        "" => "Book",
        stem => stem,
    };
    let dir = staging_dir().join(id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let to = dir.join(format!("{stem}.{}", format.extension()));
    cloud::download(client, &transfer_dir(), file, &to, span)?;
    let (digest, _) = hanstat_media::models::sha256_file(&to).map_err(|e| e.to_string())?;
    if digest != id {
        return Err("The copy in Dropbox is damaged.".to_owned());
    }
    Ok(to)
}

/// Execute a full, automatic bidirectional Dropbox App Folder sync:
/// 1. Refresh access token & list `/devices`, `/books`, and `/audio` (paginated).
/// 2. Download missing cloud book files (SHA-256 verified) when `prefs.book_files` is enabled.
/// 3. Merge all remote device states: reading positions (with real offset & revision history),
///    reading sessions, saved items, book options, shelf metadata, vocabulary/lookups,
///    tracker goals, custom columns, dictionaries, reader layout/typography/theme, LastingTales,
///    and book audio packs (DuChinese native narration + Azure/Local TTS + profiles).
/// 4. Upload any missing local book files and incremental audio packs.
/// 5. Upload this desktop's merged `/devices/<device_id>.json` and advance place revisions.
pub fn sync_dropbox_now_blocking(
    input: DropboxSyncInput,
    turn: &DropboxTurn,
) -> Result<DropboxSyncOutcome, SyncFailure> {
    let run = || {
        let (client, token) = signed_in(Arc::clone(&turn.watch))?;
        let mut outcome = sync_dropbox_with(input, &client, &|what, done, total| {
            turn.watch.say(what, done, total)
        })
        .map_err(|text| SyncFailure {
            // Everything after the end fails, the last error says little.
            text: client.ended().map_or(text, |e| e.text().to_owned()),
            end: client.ended(),
        })?;
        outcome.warnings.extend(client.clock_warning());
        // The user may have signed out, or in to another account, meanwhile.
        if refresh_token().as_deref() == Some(token.as_str()) {
            let label = Some(load_dropbox_config().account_label)
                .filter(|l| !l.trim().is_empty())
                .or_else(|| client.account());
            let _ = update_dropbox_config(|cfg| {
                cfg.connected = true;
                cfg.last_sync_unix = crate::store::now_unix();
                cfg.account_label = label.unwrap_or_default();
            });
        } else {
            outcome.summary = "Synced. The sign-in has changed since.".to_owned();
        }
        Ok(outcome)
    };
    let result = run();
    let _ = std::fs::remove_dir_all(staging_dir());
    result
}

/// Why a Dropbox sync stopped.
pub struct SyncFailure {
    pub text: String,
    pub end: Option<hanstat::dict::dropbox_client::End>,
}

impl From<String> for SyncFailure {
    fn from(text: String) -> Self {
        use hanstat::dict::dropbox_client::End;
        let end = [End::Cancelled, End::SignIn, End::Offline]
            .into_iter()
            .find(|e| e.text() == text);
        Self { text, end }
    }
}

pub(super) fn sync_dropbox_with(
    mut input: DropboxSyncInput,
    client: &Client,
    say: Say,
) -> Result<DropboxSyncOutcome, String> {
    let _ = reading_stats::deduplicate_sessions_once();
    let device_id = DesktopIdentity::id()?;
    let cfg = load_dropbox_config();
    let device_name = cfg.device_name;
    let my_path = dropbox::device_state_path(&device_id);
    let mut prefs = input.prefs;
    let mut pre_warnings: Vec<String> = Vec::new();
    if prefs.progress_mask() != 0 {
        match sync_progress_cloud(client, prefs.progress_mask(), say) {
            Ok(problems) => pre_warnings.extend(problems),
            Err(e) => {
                client.check()?;
                pre_warnings.push(format!("Reading history was not synced: {e}"));
            }
        }
    }
    let mut review_sync = hanstat_review::sync::SyncOutcome::default();
    if input.settings.review && prefs.review_cards {
        match sync_review_cloud(client, prefs.review_media) {
            Ok(mut out) => {
                pre_warnings.append(&mut out.problems);
                review_sync = out;
            }
            Err(e) => {
                client.check()?;
                pre_warnings.push(format!("Review cards were not synced: {e}"));
            }
        }
    }

    // 2. List & download all remote device states (+ optional `_extra.json` sidecars), `/books`, and `/audio` (paginated)
    let device_entries = by_path(client.list(DEVICES_FOLDER)?);
    let mut extra_paths_by_lower: BTreeMap<String, String> = BTreeMap::new();
    for (p_lower, f) in &device_entries {
        if p_lower.ends_with("_extra.json") {
            extra_paths_by_lower.insert(p_lower.clone(), f.path.clone());
        }
    }
    let my_extra_path = dropbox::device_extra_state_path(&device_id);
    let own_had_extra = extra_paths_by_lower.contains_key(&my_extra_path.to_ascii_lowercase());
    let mut remotes: Vec<DeviceCloudState> = Vec::new();
    // Then what no device names is not used.
    let mut all_read = true;
    let mut own_previous_state: Option<DeviceCloudState> = None;
    for (p_lower, CloudFile { path: p_disp, .. }) in device_entries {
        if !p_lower.ends_with(".json") || p_lower.ends_with("_extra.json") {
            continue;
        }
        let own = p_lower.eq_ignore_ascii_case(&my_path);
        let raw = match client.get(&p_disp, 16 << 20) {
            Ok(b) => b,
            // Without it, everything this computer has uploaded would be new.
            Err(e) if own => return Err(e),
            Err(e) => {
                client.check()?;
                all_read = false;
                pre_warnings.push(format!("A device was skipped ({p_disp}): {e}"));
                continue;
            }
        };
        // Its words are in a second file if there are many.
        let extra_key = p_lower.replace(".json", "_extra.json");
        let mut extra = None;
        if let Some(path) = extra_paths_by_lower.get(&extra_key) {
            match client.get(path, dropbox::MAX_STATE_BYTES) {
                Ok(raw) => extra = Some(raw),
                Err(e) => {
                    client.check()?;
                    all_read = false;
                    pre_warnings.push(format!("The words of a device were skipped ({path}): {e}"));
                }
            }
        }
        let (state, notes) = match dropbox::read_device_state(&raw, extra.as_deref()) {
            Ok(read) => read,
            Err(e) => {
                all_read = false;
                pre_warnings.push(format!(
                    "A device was skipped, its data is not valid ({p_disp}): {e}"
                ));
                continue;
            }
        };
        all_read &= notes.is_empty();
        let device = &state.device_name;
        pre_warnings.extend(notes.iter().map(|n| format!("“{device}”: {n}")));
        if own || state.device_id == device_id {
            own_previous_state = Some(state);
        } else {
            remotes.push(state);
        }
    }
    remotes.sort_by_key(|r| r.updated_at);

    client.check()?;

    // A folder that can't be listed is not an empty one: leave that kind out
    // this time, and keep what was known about it.
    let mut unlisted = |what: &str, folder: &str, recursive: bool| {
        client.list_all(folder, recursive).map_err(|e| {
            pre_warnings.push(format!("{what} were not synced: {e}"));
        })
    };
    let book_entries = unlisted("Books", BOOKS_FOLDER, false);
    let books_listed = book_entries.is_ok();
    prefs.book_files &= books_listed;
    let mut cloud_books_map: BTreeMap<String, (CloudFile, BookFormat)> = BTreeMap::new();
    for (p_lower, f) in by_path(book_entries.unwrap_or_default()) {
        let fname = p_lower.rsplit('/').next().unwrap_or("");
        if let Some((stem, ext)) = fname.rsplit_once('.')
            && lan::is_book_id(stem)
        {
            let fmt = match ext {
                "txt" => BookFormat::Txt,
                "epub" => BookFormat::Epub,
                _ => continue,
            };
            cloud_books_map.insert(stem.to_owned(), (f, fmt));
        }
    }

    let mut audio_unlisted = false;
    let mut cloud_audio_paths: BTreeMap<String, CloudFile> = BTreeMap::new();
    let mut cloud_voices_map: BTreeMap<String, CloudFile> = BTreeMap::new();
    if prefs.audio {
        match (
            unlisted("Audio files", AUDIO_FOLDER, true),
            unlisted("Voices", VOICES_FOLDER, false),
        ) {
            (Ok(audio), Ok(voices)) => {
                cloud_audio_paths = by_path(audio);
                for (p_lower, f) in by_path(voices) {
                    let fname = p_lower.rsplit('/').next().unwrap_or("");
                    if let Some(stem) = fname.strip_suffix(".voice")
                        && lan::is_voice_id(stem)
                    {
                        cloud_voices_map.insert(stem.to_owned(), f);
                    }
                }
            }
            _ => {
                prefs.audio = false;
                audio_unlisted = true;
            }
        }
    }
    let mut cloud_analysis_paths: BTreeMap<String, CloudFile> = BTreeMap::new();
    let mut analyses_unlisted = false;
    if prefs.book_analysis {
        match unlisted("Book analyses", dropbox::ANALYSIS_FOLDER, true) {
            Ok(files) => cloud_analysis_paths = by_path(files),
            Err(()) => {
                prefs.book_analysis = false;
                analyses_unlisted = true;
            }
        }
    }
    client.check()?;

    let books_dir = hanstat::books::dir_in(&hanstat::history::History::path());
    let mut local_books: BTreeMap<String, (String, PathBuf)> = input
        .books
        .iter()
        .filter(|(id, _, _)| lan::is_book_id(id))
        .map(|(id, title, path)| (id.clone(), (title.clone(), path.clone())))
        .collect();

    let mut outcome = DropboxSyncOutcome {
        warnings: pre_warnings,
        ..Default::default()
    };
    // Saved at once: every sync has to give a position the same revision.
    let mut revisions = Revisions::update(|disk| {
        for id in local_books.keys() {
            disk.get(id);
        }
        disk.clone()
    })?;
    let mut ts = SettingsSyncTimestamps::load();
    let plan_languages = if prefs.reading_plan {
        book_langs(&hanstat::history::History::load().0)
            .into_iter()
            .map(|(id, lang)| (id, lang.tag().to_owned()))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut tombstones = LocalSyncTombstones::load();
    let mut accepted_places: Vec<(String, lan::Place, String)> = Vec::new();
    let mut forgotten_revs: Vec<String> = Vec::new();
    let mut acked_revs: Vec<(String, String)> = Vec::new();
    let mut same_revs: Vec<(String, String)> = Vec::new();
    let mut expected_places = std::mem::take(&mut input.expected_places);
    let prev_stats_reset = tombstones.synced.stats_reset_at;
    let prev_book_resets = tombstones.synced.book_resets.clone();
    let mut books_downloaded = 0usize;
    let mut books_uploaded = 0usize;
    let mut books_deleted = 0usize;
    let mut audio_downloaded = 0usize;
    let mut audio_uploaded = 0usize;
    let mut voices_downloaded = 0usize;
    let mut voices_uploaded = 0usize;
    let mut voices_deleted = 0usize;
    let mut places_applied = 0usize;
    let mut sessions_added = 0usize;
    let mut saved_merged = 0usize;
    let mut settings_applied = false;
    let mut known_cloud_packs: BTreeMap<String, Vec<CloudAudioPack>> = BTreeMap::new();
    // What this computer said last time, for what isn't looked at now.
    let mut said_before: BTreeMap<String, (bool, Vec<CloudAudioPack>)> = BTreeMap::new();
    let mut said_analyses = BTreeMap::new();
    let mut said_voices = BTreeMap::new();
    if let Some(prev) = own_previous_state {
        tombstones.merge_remote(&prev.tombstones);
        for (id, b) in &prev.books {
            said_before.insert(id.clone(), (b.has_cloud_file, b.audio_packs.clone()));
            if let Some(meta) = &b.analysis {
                said_analyses.insert(id.clone(), meta.clone());
            }
        }
        said_voices = prev.voices;
        for (bid, bstate) in prev.books {
            let valid: Vec<CloudAudioPack> = bstate
                .audio_packs
                .into_iter()
                .filter(|pack| {
                    let expected =
                        dropbox::cloud_audio_pack_path(&bid, &pack.hash).to_ascii_lowercase();
                    cloud_audio_paths.contains_key(&expected)
                })
                .collect();
            if !valid.is_empty() {
                known_cloud_packs.insert(bid, valid);
            }
        }
    }
    for remote in &remotes {
        tombstones.merge_remote(&remote.tombstones);
    }
    // Read marks taken away on any device (the window drops them from its own
    // copy when it applies this outcome).
    if tombstones.prune_unmarked_read(&mut input.known) {
        outcome.need_recompute = true;
    }

    // Apply incoming book resets & global reading-stats reset before merging remote sessions/places.
    let mut stats_pruned = false;
    if tombstones.synced.stats_reset_at > prev_stats_reset {
        stats_pruned |= reading_stats::prune_all_sessions_before(tombstones.synced.stats_reset_at);
    }
    for (bid, &reset_ts) in &tombstones.synced.book_resets {
        let prev = prev_book_resets.get(bid).copied().unwrap_or(0);
        if reset_ts > prev {
            let pruned_sessions = reading_stats::prune_book_sessions_before(bid, reset_ts);
            let cleared_place = reading_stats::clear_place_if_older(bid, reset_ts);
            if cleared_place {
                revisions.forget(bid);
                forgotten_revs.push(bid.clone());
            }
            if pruned_sessions || cleared_place {
                stats_pruned = true;
                outcome.reset_book_ids.push(bid.clone());
            }
        }
    }
    if stats_pruned {
        let _ = reading_stats::save();
        outcome.need_recompute = true;
    }

    // Apply incoming single-session discard tombstones locally.
    if !tombstones.synced.deleted_sessions.is_empty()
        && reading_stats::prune_deleted_sessions(&tombstones.synced.deleted_sessions)
    {
        let _ = reading_stats::save();
        outcome.need_recompute = true;
    }

    // A replaced book moves to its new file once that is here
    // (`YeduApp::follow_replacements`). Until then it stays on this computer,
    // but Dropbox no longer has it.
    let mut replaced = Vec::new();
    for (old, new) in tombstones.replaced_books() {
        if local_books.contains_key(old) && !tombstones.should_delete_local_book(old) {
            outcome.need_recompute |= local_books.contains_key(new);
            replaced.push(old.to_owned());
        }
    }
    local_books.retain(|id, _| !replaced.contains(id));

    // Apply incoming saved-item deletion tombstones locally.
    for (bid, del_map) in &tombstones.synced.deleted_saved_items {
        if lan_saved::prune_deleted(bid, del_map).unwrap_or(false) {
            outcome.need_bookmarks_reload = true;
            saved_merged += 1;
        }
    }
    // Prune locally cached audio & synced binary assets superseded by incoming tombstones.
    prune_local_audio_for_tombstones(&tombstones.synced);
    if sync_files::folders().apply_marks(
        &mut tombstones,
        |kind| hanstat::dict::sync_files::has_kind(&prefs, kind),
        sync_files::is_synced,
    ) {
        outcome.need_dict_reload = true;
    }

    // Remove local books superseded by a global deletion tombstone.
    let locally_deleted: Vec<String> = local_books
        .keys()
        .filter(|bid| {
            !input.pending_delete_ids.contains(*bid) && tombstones.should_delete_local_book(bid)
        })
        .cloned()
        .collect();
    for bid in locally_deleted {
        local_books.remove(&bid);
        outcome.deleted_book_ids.push(bid);
        outcome.need_recompute = true;
        books_deleted += 1;
    }

    // Clean up cloud book binaries & audio folders in Dropbox for globally deleted books
    // (unless some device re-imported that SHA-256 more recently than the tombstone).
    let mut max_live_added_at: BTreeMap<String, u64> = BTreeMap::new();
    for bid in local_books.keys() {
        let a = tombstones.added_at(bid);
        let e = max_live_added_at.entry(bid.clone()).or_insert(0);
        *e = (*e).max(a);
    }
    for remote in &remotes {
        for (bid, bstate) in &remote.books {
            let e = max_live_added_at.entry(bid.clone()).or_insert(0);
            *e = (*e).max(bstate.added_at);
        }
    }
    let cloud_to_delete: Vec<(String, String)> = cloud_books_map
        .iter()
        .filter(|(bid, _)| {
            let live_added = max_live_added_at.get(*bid).copied().unwrap_or(0);
            tombstones.synced.is_book_deleted(bid, live_added)
        })
        .map(|(bid, (f, _))| (bid.clone(), f.path.clone()))
        .collect();
    for (bid, remote_path) in cloud_to_delete {
        if client.delete(&remote_path).is_ok() {
            cloud_books_map.remove(&bid);
        }
        let audio_folder = format!("{AUDIO_FOLDER}/{bid}");
        let audio_prefix = format!("{}/", audio_folder.to_ascii_lowercase());
        if cloud_audio_paths
            .keys()
            .any(|p| p.starts_with(&audio_prefix))
            && client.delete(&audio_folder).is_ok()
        {
            cloud_audio_paths.retain(|p, _| !p.starts_with(&audio_prefix));
            known_cloud_packs.remove(&bid);
        }
    }

    let mut reader_settings_merged = PortableSettings::default();
    let mut reader_settings_choice = SettingsChoice::default();
    let mut conflicts_by_book: BTreeMap<(String, String), SyncConflict> = BTreeMap::new();

    // 3. Step A: Auto-download missing book files from Dropbox when `prefs.book_files` is enabled
    if prefs.book_files {
        let mut candidates: BTreeMap<String, (String, String, BookFormat, u64)> = BTreeMap::new();
        for remote in &remotes {
            for (bid, bstate) in &remote.books {
                if !local_books.contains_key(bid)
                    && !input.pending_delete_ids.contains(bid)
                    && !tombstones.is_auto_download_suppressed(bid, bstate.added_at)
                    && (bstate.has_cloud_file || cloud_books_map.contains_key(bid))
                    && let Some((_, fmt)) = cloud_books_map.get(bid)
                {
                    let prev_added = candidates.get(bid).map_or(0, |c| c.3);
                    candidates.insert(
                        bid.clone(),
                        (
                            bstate.title.clone(),
                            bstate.filename.clone(),
                            *fmt,
                            prev_added.max(bstate.added_at),
                        ),
                    );
                }
            }
        }
        // Also pick up any book binary in `/books/` that wasn't referenced by a peer state yet.
        for (bid, (_, fmt)) in &cloud_books_map {
            if !local_books.contains_key(bid)
                && !candidates.contains_key(bid)
                && !tombstones.is_auto_download_suppressed(bid, 0)
            {
                let fname = format!("{}.{}", &bid[..12], fmt.extension());
                candidates.insert(bid.clone(), (fname.clone(), fname, *fmt, 0));
            }
        }
        let mut candidates: Vec<_> = candidates
            .into_iter()
            .filter_map(|(bid, c)| Some((cloud_books_map.get(&bid)?.0.clone(), bid, c)))
            .collect();
        candidates.sort_by_key(|c| c.0.bytes);
        let total = candidates.iter().map(|c| c.0.bytes).sum();
        let mut before = 0;
        for (file, bid, (title, filename, fmt, remote_added_at)) in candidates {
            let name = filename.rsplit_once('.').map_or(filename.as_str(), |p| p.0);
            let span = Span {
                what: &title,
                before,
                total,
            };
            before += file.bytes;
            let tmp_file = match fetch_book(client, &bid, &file, name, fmt, span) {
                Ok(f) => f,
                Err(e) => {
                    client.check()?;
                    outcome
                        .warnings
                        .push(format!("“{title}” was not downloaded: {e}"));
                    continue;
                }
            };
            let imported = hanstat::books::import(&books_dir, &tmp_file, Some(&bid));
            let _ = std::fs::remove_file(&tmp_file);
            if let Err(e) = &imported {
                outcome
                    .warnings
                    .push(format!("“{title}” was not added: {e}"));
            }
            if let Ok(imported) = imported {
                tombstones.record_book_synced_import(&bid, remote_added_at);
                local_books.insert(bid.clone(), (title, imported.path.clone()));
                note_arriving(&bid, &imported.path);
                outcome.import_paths.push(imported.path);
                outcome.need_recompute = true;
                books_downloaded += 1;
            }
        }
    }

    // 4. Step B: Merge all remote device states (sessions, books, places, audio packs, settings, LastingTales, new v3 categories)
    let mut merged_catalogues = load_desktop_catalogue_registry(&local_books);
    // Collect remote reading places per book across all remote devices first, then reduce
    // in memory to a single winning place per book (zero redundant multi-device applies).
    let mut remote_place_candidates: BTreeMap<String, Vec<(String, String, String, lan::Place)>> =
        BTreeMap::new();
    for remote in &remotes {
        if prefs.sessions
            && !remote.sessions.is_empty()
            && let Ok(n) = hanstat::reading_stats::merge_sync_sessions_with_tombstones(
                &remote.sessions,
                &tombstones.synced,
            )
        {
            sessions_added += n;
        }

        for (bid, bstate) in &remote.books {
            if input.pending_delete_ids.contains(bid)
                || tombstones.synced.is_book_deleted(bid, bstate.added_at)
            {
                continue;
            }
            if prefs.saved_items
                && !bstate.saved_items.is_empty()
                && lan_saved::merge_book_with_tombstones(
                    bid,
                    &bstate.saved_items,
                    tombstones.synced.deleted_saved_items.get(bid),
                )
                .unwrap_or_else(|e| outcome.not_saved("notes and bookmarks", &e))
            {
                outcome.need_bookmarks_reload = true;
                saved_merged += 1;
            }

            if prefs.audio {
                for pack in &bstate.audio_packs {
                    let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                    if cloud_audio_paths.contains_key(&remote_pack.to_ascii_lowercase()) {
                        let list = known_cloud_packs.entry(bid.clone()).or_default();
                        if !list.iter().any(|p| p.hash == pack.hash) {
                            list.push(pack.clone());
                        }
                    }
                }
            }

            let Some((_, local_path)) = local_books.get(bid) else {
                continue;
            };

            if prefs.shelf {
                if let Some(opts) = bstate.options {
                    let local_opt_ts = input
                        .settings
                        .book_inputs_updated
                        .get(bid)
                        .copied()
                        .unwrap_or(0);
                    let missing = !input.settings.book_inputs.contains_key(bid);
                    if lan::should_apply_book_setting(missing, local_opt_ts, opts.updated_at) {
                        let inp = hanstat::extract::InputOptions {
                            encoding: opts.encoding,
                            language: opts.language,
                        };
                        if input
                            .settings
                            .book_inputs
                            .get(bid)
                            .copied()
                            .unwrap_or_default()
                            != inp
                            || opts.updated_at > local_opt_ts
                        {
                            input.settings.set_inputs_for(bid, inp);
                            if opts.updated_at > 0 {
                                input
                                    .settings
                                    .book_inputs_updated
                                    .insert(bid.clone(), opts.updated_at);
                            }
                            outcome.applied_book_options.insert(bid.clone(), opts);
                        }
                    }
                }
                if let Some(ref sh) = bstate.shelf {
                    if let Some(cover) = &sh.cover
                        && let Err(e) = hanstat::covers::store().merge(bid, cover)
                    {
                        outcome.warnings.push(e);
                    }
                    let told = outcome.applied_shelf.entry(bid.clone()).or_default();
                    told.take_newer(sh);
                }
            }

            let reset_ts = tombstones.synced.book_resets.get(bid).copied().unwrap_or(0);
            if prefs.places
                && let Some(ref incoming) = bstate.place
                && (reset_ts == 0 || incoming.updated_at > reset_ts)
            {
                remote_place_candidates
                    .entry(bid.clone())
                    .or_default()
                    .push((
                        remote.device_id.clone(),
                        remote.device_name.clone(),
                        bstate.title.clone(),
                        incoming.clone(),
                    ));
            }

            if prefs.book_analysis
                && let Some(ref incoming_meta) = bstate.analysis
            {
                let cur_meta =
                    hanstat_sync::analysis::read_analysis_meta(&synced_analysis_path(bid));
                if incoming_meta.beats_opt(cur_meta.as_ref()) {
                    let remote_path = dropbox::cloud_analysis_path(bid, &incoming_meta.hash);
                    if let Some(file) = cloud_analysis_paths.get(&remote_path.to_ascii_lowercase())
                        && file.bytes <= hanstat_sync::analysis::MAX_ANALYSIS_BYTES
                    {
                        let stage = staging_dir();
                        let _ = std::fs::create_dir_all(&stage);
                        let tmp = stage.join(format!("an_{}_{}.zst", bid, incoming_meta.hash));
                        let what = format!("Analysis of {}", bstate.title);
                        let res = cloud::download(
                            client,
                            &transfer_dir(),
                            file,
                            &tmp,
                            Span::of(&what, file.bytes),
                        )
                        .and_then(|()| {
                            let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
                            import_synced_analysis_to_desktop(bid, &bytes)
                        });
                        let _ = std::fs::remove_file(&tmp);
                        match res {
                            Ok(true) => outcome.need_recompute = true,
                            Ok(false) => {}
                            Err(e) => {
                                client.check()?;
                                outcome
                                    .warnings
                                    .push(format!("{what} was not downloaded: {e}"));
                            }
                        }
                    }
                }
            }

            if prefs.audio && !bstate.audio_packs.is_empty() {
                let local_audio = crate::tts_engine::collect_book_audio_files(bid, local_path);
                for pack in &bstate.audio_packs {
                    let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                    let Some(file) = cloud_audio_paths.get(&remote_pack.to_ascii_lowercase())
                    else {
                        continue;
                    };
                    let need_pack = pack.files.iter().any(|f| {
                        !local_audio.contains_key(f)
                            && !tombstones.synced.is_audio_deleted(
                                bid,
                                f,
                                remote.updated_at.saturating_mul(1000),
                            )
                    });
                    if !need_pack {
                        continue;
                    }
                    let stage = staging_dir();
                    let _ = std::fs::create_dir_all(&stage);
                    let tmp_zip = stage.join(format!("dl_{}_{}.zip", bid, pack.hash));
                    let what = format!("Audio of {}", bstate.title);
                    let got = if file.bytes > MAX_CLOUD_AUDIO_PACK_BYTES {
                        Err("The file is too large.".to_owned())
                    } else {
                        cloud::download(
                            client,
                            &transfer_dir(),
                            file,
                            &tmp_zip,
                            Span::of(&what, file.bytes),
                        )
                    };
                    let got = got.and_then(|()| {
                        dropbox::extract_audio_pack_zip_to_dir(
                            &tmp_zip,
                            &pack.hash,
                            &crate::tts_engine::book_audio_cache_dir(bid),
                        )
                        .map_err(|e| e.to_string())
                    });
                    let _ = std::fs::remove_file(&tmp_zip);
                    match got {
                        Ok(n) => audio_downloaded += n,
                        Err(e) => {
                            client.check()?;
                            outcome
                                .warnings
                                .push(format!("{what} was not downloaded: {e}"));
                        }
                    }
                }
            }
        }

        // Merge settings from this remote device (NEVER inflate with fallback_ts!)
        let rset = &remote.settings;
        if let Err(e) = Relay::update(|r| {
            r.take(rset, &prefs);
            if prefs.shelf {
                for (bid, bstate) in &remote.books {
                    if !input.pending_delete_ids.contains(bid)
                        && !tombstones.synced.is_book_deleted(bid, bstate.added_at)
                        && let Some(opts) = bstate.options
                    {
                        r.take_options(bid, &opts);
                    }
                }
            }
        }) {
            outcome.not_saved("the settings of other devices", &e);
        }
        let rts = |key: &str| rset.updated_at.get(key).copied().unwrap_or(0);
        let remote_form = rset
            .form_factor
            .as_deref()
            .unwrap_or(if remote.platform == "desktop" {
                "desktop"
            } else {
                "mobile"
            });
        let same_form = remote_form == "desktop";

        // Shared direction (`vertical`) applies across all form factors; `spread`/`continuous_scroll`
        // are form-factor scoped unless `sync_layout_across_form_factors` is enabled (Decision D1).
        if prefs.direction
            && let Some(dir) = rset.direction
            && ts.should_apply("direction", rts("direction"))
        {
            let mut merged_dir = reader_settings_merged
                .direction
                .unwrap_or(DirectionSettings {
                    vertical: input.reader.layout == ReaderLayoutMode::Vertical,
                    spread: input.reader.layout == ReaderLayoutMode::TwoPageSpread,
                    continuous_scroll: input.reader.layout == ReaderLayoutMode::ContinuousScroll,
                });
            merged_dir.vertical = dir.vertical;
            if same_form || prefs.sync_layout_across_form_factors {
                merged_dir.spread = dir.spread;
                merged_dir.continuous_scroll = dir.continuous_scroll;
            }
            reader_settings_merged.direction = Some(merged_dir);
            reader_settings_choice.direction = true;
            ts.adopt("direction", rts("direction"));
            settings_applied = true;
        }
        // Shared typography (`sans_default`) applies across all form factors; `font_size`/`margins`
        // are form-factor scoped unless `sync_layout_across_form_factors` is enabled (Decision D1).
        if prefs.typography
            && let Some(typo) = rset.typography
            && ts.should_apply("typography", rts("typography"))
        {
            let mut merged_typo = reader_settings_merged
                .typography
                .unwrap_or(TypographySettings {
                    sans_default: input.reader.prefs.sans_default,
                    font_size: hanstat_sync::lan::clamp_text_size(input.reader.font_size.round())
                        as u16,
                    line_spacing_hundredths: (input.reader.line_height * 100.0)
                        .round()
                        .clamp(110.0, 260.0) as u16,
                    paragraph_spacing_hundredths: input
                        .reader
                        .prefs
                        .paragraph_spacing
                        .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
                    margins_hundredths: (input.reader.prefs.margins * 100.0)
                        .round()
                        .clamp(40.0, 200.0) as u16,
                });
            merged_typo.sans_default = typo.sans_default;
            if same_form || prefs.sync_layout_across_form_factors {
                merged_typo.font_size = typo.font_size;
                merged_typo.line_spacing_hundredths = typo.line_spacing_hundredths;
                merged_typo.paragraph_spacing_hundredths = typo.paragraph_spacing_hundredths;
                merged_typo.margins_hundredths = typo.margins_hundredths;
            }
            reader_settings_merged.typography = Some(merged_typo);
            reader_settings_choice.typography = true;
            ts.adopt("typography", rts("typography"));
            settings_applied = true;
        }
        // Explicit per-form-factor layout (`layout:desktop`) always applies cleanly on Desktop.
        if (prefs.direction || prefs.typography)
            && let Some(layout) = rset.layout_by_form.get("desktop")
            && ts.should_apply("layout:desktop", rts("layout:desktop"))
        {
            if prefs.direction {
                let mut merged_dir =
                    reader_settings_merged
                        .direction
                        .unwrap_or(DirectionSettings {
                            vertical: input.reader.layout == ReaderLayoutMode::Vertical,
                            spread: input.reader.layout == ReaderLayoutMode::TwoPageSpread,
                            continuous_scroll: input.reader.layout
                                == ReaderLayoutMode::ContinuousScroll,
                        });
                merged_dir.spread = layout.spread;
                merged_dir.continuous_scroll = layout.continuous_scroll;
                reader_settings_merged.direction = Some(merged_dir);
                reader_settings_choice.direction = true;
            }
            if prefs.typography {
                let mut merged_typo =
                    reader_settings_merged
                        .typography
                        .unwrap_or(TypographySettings {
                            sans_default: input.reader.prefs.sans_default,
                            font_size: hanstat_sync::lan::clamp_text_size(
                                input.reader.font_size.round(),
                            ) as u16,
                            line_spacing_hundredths: (input.reader.line_height * 100.0)
                                .round()
                                .clamp(110.0, 260.0)
                                as u16,
                            paragraph_spacing_hundredths: input
                                .reader
                                .prefs
                                .paragraph_spacing
                                .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
                            margins_hundredths: (input.reader.prefs.margins * 100.0)
                                .round()
                                .clamp(40.0, 200.0)
                                as u16,
                        });
                if layout.font_size >= 12 {
                    merged_typo.font_size = layout.font_size;
                }
                if layout.margins_hundredths >= 30 {
                    merged_typo.margins_hundredths = layout.margins_hundredths;
                }
                if layout.line_spacing_hundredths >= 100 {
                    merged_typo.line_spacing_hundredths = layout.line_spacing_hundredths;
                }
                if layout.paragraph_spacing_hundredths.is_some() {
                    merged_typo.paragraph_spacing_hundredths = layout.paragraph_spacing_hundredths;
                }
                reader_settings_merged.typography = Some(merged_typo);
                reader_settings_choice.typography = true;
            }
            ts.adopt("layout:desktop", rts("layout:desktop"));
            settings_applied = true;
        }
        if prefs.theme
            && let Some(ref th) = rset.theme
            && ts.should_apply("theme", rts("theme"))
        {
            reader_settings_merged.theme = Some(th.clone());
            reader_settings_choice.theme = true;
            ts.adopt("theme", rts("theme"));
            settings_applied = true;
        }
        if (prefs.dict_order || prefs.dict_enabled)
            && let Some(ref dcfg) = rset.dictionaries
        {
            let do_order = prefs.dict_order && ts.is_newer("dict_order", rts("dict_order"));
            let do_enabled = prefs.dict_enabled && ts.is_newer("dict_enabled", rts("dict_enabled"));
            if (do_order || do_enabled)
                && apply_dictionary_config(dcfg, do_order, do_enabled)
                    .map(|_| true)
                    .unwrap_or_else(|e| outcome.not_saved("the dictionary order", &e))
            {
                if do_order {
                    ts.adopt("dict_order", rts("dict_order"));
                }
                if do_enabled {
                    ts.adopt("dict_enabled", rts("dict_enabled"));
                }
                outcome.need_dict_reload = true;
                settings_applied = true;
            }
        }
        if prefs.vocabulary
            && let Some(ref vcfg) = rset.vocabulary
        {
            merge_vocabulary_config(&mut input.known, vcfg, &tombstones);
            let lookups: Vec<_> = vcfg
                .lookups
                .iter()
                .map(|l| {
                    (
                        l.lang(),
                        reading_stats::LookedUp {
                            word: l.word.clone(),
                            count: l.count,
                            first: l.first,
                            last: l.last,
                            book: l.book.clone(),
                        },
                    )
                })
                .collect();
            if reading_stats::merge_lookups(&lookups) > 0 {
                let _ = reading_stats::save();
            }
            outcome.applied_vocab.push(vcfg.clone());
            outcome.need_recompute = true;
            settings_applied = true;
        }
        // Dated goals first: the current goal then adds a day only if it differs.
        if prefs.goal_history
            && let Some(ref gh) = rset.goal_history
            && reading_stats::merge_goal_history_sync(gh)
                .unwrap_or_else(|e| outcome.not_saved("reading goals", &e))
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.tracker
            && let Some(ref tracker) = rset.tracker
            && ts.is_newer("tracker", rts("tracker"))
            && reading_stats::apply_tracker_sync_settings(tracker.clone(), rts("tracker"))
                .map(|_| true)
                .unwrap_or_else(|e| outcome.not_saved("the reading tracker", &e))
        {
            ts.adopt("tracker", rts("tracker"));
            settings_applied = true;
        }
        if prefs.custom_columns
            && let Some(ref cols) = rset.custom_columns
        {
            if merge_custom_columns_sync(&mut input.columns, cols) {
                settings_applied = true;
            }
            outcome.applied_columns.push(cols.clone());
        }
        if prefs.skip_hapax
            && let Some(skip) = rset.skip_hapax
            && ts.should_apply("skip_hapax", rts("skip_hapax"))
        {
            if input.settings.skip_hapax != skip {
                input.settings.skip_hapax = skip;
                outcome.applied_skip_hapax = Some(skip);
                outcome.need_recompute = true;
            }
            ts.adopt("skip_hapax", rts("skip_hapax"));
            settings_applied = true;
        }
        if prefs.studied_languages
            && let Some(ref tags) = rset.studied_languages
            && ts.should_apply("studied_languages", rts("studied_languages"))
        {
            let parsed = hanstat::settings::Settings::parse_studied_language_tags(tags);
            // Allow clearing back to empty ("All languages") when explicitly timestamped (rts > 0).
            if (!parsed.is_empty() || rts("studied_languages") > 0)
                && input.settings.studied_languages != parsed
            {
                input.settings.studied_languages = parsed.clone();
                input
                    .settings
                    .mark_languages_prompted(parsed.iter().copied());
                outcome.applied_studied_languages = Some(parsed);
            }
            ts.adopt("studied_languages", rts("studied_languages"));
            settings_applied = true;
        }
        if prefs.lastingtales
            && let Some(ref lt_sync) = rset.lastingtales
            && apply_lastingtales_sync(&mut input.settings, lt_sync, &mut ts)
                .unwrap_or_else(|e| outcome.not_saved("the Lasting Tales links", &e))
        {
            outcome.need_lt_reload = true;
            #[cfg(feature = "lastingtales")]
            {
                let mode_str = match input.settings.lastingtales.post_mode {
                    hanstat::settings::LastingTalesPostMode::Manual => "manual",
                    hanstat::settings::LastingTalesPostMode::OnBookClose => "on_book_close",
                    hanstat::settings::LastingTalesPostMode::OnChapterFinish => "on_chapter_finish",
                };
                outcome.applied_lt_settings = Some((
                    Some(mode_str.to_owned()),
                    Some(input.settings.lastingtales.fetch_journeys_on_start),
                ));
            }
            settings_applied = true;
        }
        // --- New v3 Default-ON categories ---
        if prefs.saved_words
            && let Some(ref sw) = rset.saved_words
            && crate::saved_words::merge_sync(sw)
                .unwrap_or_else(|e| outcome.not_saved("saved words", &e))
        {
            outcome.need_saved_words_reload = true;
            settings_applied = true;
        }
        if prefs.comics
            && let Some(ref comics) = rset.comics
        {
            match hanstat::comics::sync_in(comics) {
                Ok(true) => {
                    outcome.need_comics_reload = true;
                    settings_applied = true;
                }
                Ok(false) => {}
                Err(e) => outcome.warnings.push(e),
            }
        }
        if prefs.hidden_recent
            && let Some(ref hr) = rset.hidden_recent
            && reading_stats::merge_hidden_recent_sync(hr)
                .unwrap_or_else(|e| outcome.not_saved("hidden books", &e))
        {
            settings_applied = true;
        }
        if prefs.custom_themes
            && let Some(ref ct) = rset.custom_themes
            && merge_desktop_custom_themes(ct)
                .unwrap_or_else(|e| outcome.not_saved("your own themes", &e))
        {
            outcome.need_custom_themes_reload = true;
            settings_applied = true;
        }
        if prefs.reader_presets
            && let Some(ref rp) = rset.reader_presets
            && merge_desktop_reader_presets(rp)
                .unwrap_or_else(|e| outcome.not_saved("reader presets", &e))
        {
            outcome.need_reader_presets_reload = true;
            settings_applied = true;
        }
        if prefs.reading_plan
            && let Some(ref rp) = rset.reading_plan
            && merge_desktop_reading_plan(rp, &plan_languages)
                .unwrap_or_else(|e| outcome.not_saved("the reading path", &e))
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.analysis_overrides
            && let Some(ref ao) = rset.analysis_overrides
        {
            let merged = merge_desktop_analysis_overrides(&mut input.settings, ao);
            for (bid, opts) in merged.applied_opts {
                outcome.applied_book_options.insert(bid, opts);
            }
            for (bid, seg) in merged.applied_segmenters {
                outcome.applied_book_segmenters.insert(bid, seg);
            }
            for (bid, secs) in merged.applied_sections {
                outcome.applied_book_sections.insert(bid, secs);
            }
            if merged.changed || !outcome.applied_book_sections.is_empty() {
                outcome.need_recompute = true;
                settings_applied = true;
            }
        }
        if prefs.reader_prefs
            && let Some(ref rp) = rset.reader_prefs
            && ts.should_apply("reader_prefs", rts("reader_prefs").max(rp.updated_at))
        {
            reader_settings_merged.reader_prefs = Some(rp.clone());
            reader_settings_choice.reader_prefs = true;
            ts.adopt("reader_prefs", rts("reader_prefs").max(rp.updated_at));
            settings_applied = true;
        }
        if prefs.catalogues
            && let Some(ref cats) = rset.catalogues
        {
            let (changed, rekeys) = merged_catalogues.merge_with_rekeys(cats);
            if changed {
                if let Err(e) = save_desktop_catalogue_registry(&merged_catalogues) {
                    outcome.not_saved("the catalogue books", &e);
                }
                settings_applied = true;
            }
            let now_ms = now_unix_ms();
            for (loser, winner) in rekeys {
                tombstones.record_book_rekeyed(&loser, &winner, now_ms);
                outcome.need_recompute |= local_books.contains_key(&loser);
            }
        }
        if prefs.reading_speeds
            && let Some(ref rs_sync) = rset.reading_speeds
            && ts.should_apply(
                "reading_speeds",
                rts("reading_speeds").max(rs_sync.updated_at),
            )
        {
            outcome.applied_reading_speeds = Some(rs_sync.clone());
            ts.adopt(
                "reading_speeds",
                rts("reading_speeds").max(rs_sync.updated_at),
            );
            settings_applied = true;
        }
        if prefs.anki_settings
            && let Some(ref anki_sync) = rset.anki_config
            && ts.is_newer("anki_config", rts("anki_config").max(anki_sync.updated_at))
            && apply_desktop_anki_config(anki_sync)
                .map(|_| true)
                .unwrap_or_else(|e| outcome.not_saved("the Anki settings", &e))
        {
            ts.adopt("anki_config", rts("anki_config").max(anki_sync.updated_at));
            settings_applied = true;
        }
        if prefs.anki_known
            && let Some(ref anki_known) = rset.anki_known
            && merge_remote_anki_known(anki_known)
                .unwrap_or_else(|e| outcome.not_saved("the words known in Anki", &e))
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.popup_settings
            && let Some(ref pop_sync) = rset.popup_settings
            && ts.is_newer(
                "popup_settings",
                rts("popup_settings").max(pop_sync.updated_at),
            )
        {
            if apply_desktop_popup_settings(pop_sync) {
                outcome.need_dict_reload = true;
            }
            ts.adopt(
                "popup_settings",
                rts("popup_settings").max(pop_sync.updated_at),
            );
            settings_applied = true;
        }
        // --- New v3 Opt-IN categories ---
        if prefs.mascot_sound
            && let Some(ref ms) = rset.mascot_sound
            && ts.should_apply("mascot_sound", rts("mascot_sound").max(ms.updated_at))
        {
            outcome.applied_mascot_sound = Some(ms.clone());
            ts.adopt("mascot_sound", rts("mascot_sound").max(ms.updated_at));
            settings_applied = true;
        }
        if prefs.shortcuts
            && let Some(ref sc) = rset.shortcuts
            && let Some((_, _, d_ts)) = sc.effective_desktop()
            && ts.should_apply("shortcuts", rts("shortcuts").max(d_ts))
        {
            outcome.applied_shortcuts = Some(sc.clone());
            ts.adopt("shortcuts", rts("shortcuts").max(d_ts));
            settings_applied = true;
        }
        if prefs.column_layout
            && let Some(ref cl) = rset.column_layout
            && ts.should_apply("column_layout", rts("column_layout").max(cl.updated_at))
        {
            outcome.applied_column_layout = Some(cl.clone());
            ts.adopt("column_layout", rts("column_layout").max(cl.updated_at));
            settings_applied = true;
        }
        // --- v4 categories ---
        if prefs.tts_prefs
            && let Some(ref tp) = rset.tts_prefs
            && ts.is_newer("tts_prefs", rts("tts_prefs").max(tp.updated_at))
        {
            if apply_desktop_tts_prefs(tp) {
                outcome.need_tts_reload = true;
            }
            ts.adopt("tts_prefs", rts("tts_prefs").max(tp.updated_at));
            settings_applied = true;
        }
        if prefs.book_style_ratings
            && let Some(ref ratings) = rset.book_style_ratings
            && merge_desktop_book_style_ratings(ratings)
                .unwrap_or_else(|e| outcome.not_saved("style ratings", &e))
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.app_appearance
            && let Some(ref aa) = rset.app_appearance
            && ts.should_apply("app_appearance", rts("app_appearance").max(aa.updated_at))
        {
            outcome.applied_app_appearance = Some(aa.clone());
            ts.adopt("app_appearance", rts("app_appearance").max(aa.updated_at));
            settings_applied = true;
        }
    }

    // Apply the winning remote reading position for each book (reduced across all remotes
    // in memory, with deferred relocation so zero book files are opened during sync).
    if prefs.places && !remote_place_candidates.is_empty() {
        let mut new_left_places: Vec<lan::LeftPlace> = Vec::new();
        for (bid, candidates) in &remote_place_candidates {
            let Some((_, local_path)) = local_books.get(bid) else {
                continue;
            };
            let reset_ts = tombstones.synced.book_resets.get(bid).copied().unwrap_or(0);
            let expected_left = expected_places.get(bid).copied().flatten();
            let current_left = reading_stats::left_at(bid);
            let same_as_expected = match (expected_left, current_left) {
                (Some(a), Some(b)) => a.same_location(b),
                (None, None) => true,
                _ => false,
            };
            if !same_as_expected {
                if let Some((_, _, title, _)) = candidates.last() {
                    outcome.warnings.push(format!(
                        "Kept your newer local reading position for \"{title}\" (moved while syncing)."
                    ));
                }
                continue;
            }
            let local_place = resolve_desktop_place(&mut revisions, bid, local_path)
                .or_else(|| revisions.get(bid));
            let reduced = lan::reduce_remote_places(
                local_place.as_ref(),
                local_place.is_none() && current_left.is_some(),
                reset_ts,
                candidates
                    .iter()
                    .enumerate()
                    .map(|(idx, (_, _, _, place))| (idx, place)),
            );
            if let Some((win_idx, incoming)) = reduced.winner {
                let (_, ref device_name, ref title, _) = candidates[win_idx];
                let opt_key = hanstat::android_lan_core::revisions::options_key(
                    input.settings.inputs_for(local_path, Some(bid)),
                );
                let left = lan::LeftPlace::of(
                    local_place.as_ref(),
                    incoming,
                    (bid, title),
                    device_name,
                    now_unix_ms(),
                );
                if revisions
                    .accept_deferred(bid, incoming.clone(), opt_key.clone())
                    .is_ok()
                {
                    expected_places.insert(bid.clone(), reading_stats::left_at(bid));
                    if let Some(left) = left {
                        new_left_places.push(left);
                    }
                    accepted_places.push((bid.clone(), incoming.clone(), opt_key));
                    places_applied += 1;
                }
            }
            if reduced.matched_local
                && let Some(ref lp) = local_place
            {
                revisions.acknowledge(bid, &lp.revision);
                acked_revs.push((bid.clone(), lp.revision.clone()));
                for rev in &reduced.same_revisions {
                    if &lp.revision != rev {
                        revisions.note_same(bid, rev);
                        same_revs.push((bid.clone(), rev.clone()));
                    }
                }
            }
            for (c_idx, incoming) in reduced.conflicts {
                let (ref dev_id, ref dev_name, ref title, _) = candidates[c_idx];
                let local_ch = local_place
                    .as_ref()
                    .map(|p| p.locator.spine as usize + 1)
                    .or_else(|| current_left.map(|p| p.spine as usize + 1))
                    .unwrap_or(1);
                conflicts_by_book.insert(
                    (bid.clone(), dev_id.clone()),
                    SyncConflict {
                        book_id: bid.clone(),
                        title: title.clone(),
                        source_device: dev_name.clone(),
                        local_chapter: local_ch,
                        remote_chapter: incoming.locator.spine as usize + 1,
                        remote_place: incoming.clone(),
                        dropbox: true,
                    },
                );
            }
        }
        if places_applied > 0 {
            let _ = reading_stats::save();
        }
        if !new_left_places.is_empty() {
            update_left_places(|places| {
                for left in new_left_places {
                    places.add(left);
                }
            });
        }
    }

    if reader_settings_choice.any() {
        outcome.applied_reader_settings =
            Some((reader_settings_merged.clone(), reader_settings_choice));
        // Reflect newly merged reader settings (including paragraph_spacing!) into uploaded snapshot.
        if reader_settings_choice.direction
            && let Some(dir) = reader_settings_merged.direction
        {
            input.reader.layout = if dir.vertical {
                ReaderLayoutMode::Vertical
            } else if dir.continuous_scroll {
                ReaderLayoutMode::ContinuousScroll
            } else if dir.spread {
                ReaderLayoutMode::TwoPageSpread
            } else {
                ReaderLayoutMode::SinglePage
            };
        }
        if reader_settings_choice.typography
            && let Some(typo) = reader_settings_merged.typography
        {
            input.reader.prefs.sans_default = typo.sans_default;
            input.reader.font_size = hanstat_sync::lan::clamp_text_size(f32::from(typo.font_size));
            input.reader.line_height =
                (f32::from(typo.line_spacing_hundredths) / 100.0).clamp(1.2, 2.4);
            input.reader.prefs.paragraph_spacing = typo
                .paragraph_spacing_hundredths
                .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
            input.reader.prefs.margins =
                (f32::from(typo.margins_hundredths) / 100.0).clamp(0.5, 1.8);
        }
        if reader_settings_choice.theme
            && let Some(ref th) = reader_settings_merged.theme
            && !th.id.is_empty()
        {
            input.reader.theme_id = th.id.clone();
        }
        if reader_settings_choice.reader_prefs
            && let Some(ref rp) = reader_settings_merged.reader_prefs
        {
            apply_reader_learning_to_prefs(&mut input.reader.prefs, rp);
        }
    }
    // The foreground applies these settings only after a successful transfer.
    // On failure the next pull must still be able to accept them.
    outcome.settings_at = ts.0.clone();

    // 5. Step C: Auto-upload local books missing from Dropbox when `prefs.book_files` is enabled
    if prefs.book_files {
        let mut missing: Vec<_> = local_books
            .iter()
            .filter(|(bid, _)| {
                !cloud_books_map.contains_key(*bid) && !input.pending_delete_ids.contains(*bid)
            })
            .filter_map(|(bid, (title, path))| {
                let bytes = std::fs::metadata(path).ok()?.len();
                (bytes > 0).then_some((bytes, bid, title, path))
            })
            .collect();
        missing.sort_by_key(|m| m.0);
        let total = missing.iter().map(|m| m.0).sum();
        let mut before = 0;
        for (bytes, bid, title, path) in missing {
            let is_txt = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
            let fmt = if is_txt {
                BookFormat::Txt
            } else {
                BookFormat::Epub
            };
            let span = Span {
                what: title,
                before,
                total,
            };
            before += bytes;
            let remote_book = dropbox::cloud_book_path(bid, fmt);
            let same =
                || hanstat_media::models::sha256_file(path).is_ok_and(|(hash, _)| hash == *bid);
            let sent = if bytes > fmt.max_bytes() {
                Err("The file is too large.".to_owned())
            } else if !same() {
                Err("The file has changed since it was added.".to_owned())
            } else {
                cloud::upload(client, &transfer_dir(), &remote_book, path, 0, span)
            };
            match sent {
                Ok(()) => {
                    let file = CloudFile {
                        path: remote_book,
                        ..Default::default()
                    };
                    cloud_books_map.insert(bid.clone(), (file, fmt));
                    books_uploaded += 1;
                }
                Err(e) => {
                    client.check()?;
                    outcome
                        .warnings
                        .push(format!("“{title}” was not uploaded: {e}"));
                }
            }
        }
    }

    // 6. Step D: Auto-upload incremental audio packs (DuChinese + TTS + profiles) when `prefs.audio` is enabled.
    // While a book is actively open in the reader during background auto-sync, wait until either
    // native chapter audio arrives, >= 20 TTS clips accumulate, or 5 minutes of quiet pass (closing
    // the reader or clicking Sync now flushes immediately). Compact packs when approaching the 64-pack cap.
    if prefs.audio {
        let now_sys = std::time::SystemTime::now();
        for (bid, (title, path)) in &local_books {
            let what = format!("Audio of {title}");
            let mut send = |zip: &std::path::Path, to: &str| {
                let bytes = std::fs::metadata(zip).map_or(0, |m| m.len());
                cloud::upload(client, &transfer_dir(), to, zip, 0, Span::of(&what, bytes))
                    .inspect_err(|e| {
                        outcome
                            .warnings
                            .push(format!("{what} was not uploaded: {e}"));
                    })
                    .is_ok()
            };
            client.check()?;
            let local_audio = crate::tts_engine::collect_book_audio_files(bid, path);
            if local_audio.is_empty() {
                continue;
            }
            let existing_packs = known_cloud_packs.entry(bid.clone()).or_default();
            let covered: HashSet<String> = existing_packs
                .iter()
                .flat_map(|p| p.files.iter().cloned())
                .collect();
            let missing: Vec<(String, PathBuf)> = local_audio
                .iter()
                .filter(|(rel, _)| !covered.contains(*rel))
                .map(|(rel, p)| (rel.clone(), p.clone()))
                .collect();
            let is_active = input.active_reader_book_id.as_deref() == Some(bid.as_str());
            if !should_upload_dropbox_audio_batch(input.manual, is_active, &missing, now_sys) {
                continue;
            }
            let compacting = existing_packs.len() >= dropbox::AUDIO_PACK_COMPACT_THRESHOLD;
            let to_pack: Vec<(String, PathBuf)> = if compacting {
                local_audio.into_iter().collect()
            } else {
                missing
            };
            let stage = staging_dir();
            let _ = std::fs::create_dir_all(&stage);
            if let Ok(new_packs) = dropbox::build_audio_pack_zips_to_dir(
                &to_pack,
                &stage,
                dropbox::DEFAULT_AUDIO_PACK_MAX_BYTES,
            ) {
                if compacting {
                    let mut compacted = Vec::new();
                    let mut all_ok = !new_packs.is_empty();
                    for (pack, zip_path) in new_packs {
                        if compacted.len() >= dropbox::MAX_AUDIO_PACKS_PER_BOOK {
                            let _ = std::fs::remove_file(&zip_path);
                            continue;
                        }
                        let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                        let lower_pack = remote_pack.to_ascii_lowercase();
                        let uploaded_ok = cloud_audio_paths.contains_key(&lower_pack)
                            || send(&zip_path, &remote_pack);
                        let _ = std::fs::remove_file(&zip_path);
                        if uploaded_ok {
                            cloud_audio_paths.insert(lower_pack, CloudFile::default());
                            compacted.push(pack);
                        } else {
                            all_ok = false;
                        }
                    }
                    if all_ok {
                        audio_uploaded += to_pack.len().saturating_sub(covered.len()).max(1);
                        let other_packs: Vec<CloudAudioPack> = remotes
                            .iter()
                            .filter_map(|r| r.books.get(bid))
                            .flat_map(|b| b.audio_packs.iter().cloned())
                            .collect();
                        let obsolete = dropbox::obsolete_audio_pack_paths(
                            bid,
                            existing_packs,
                            &compacted,
                            &other_packs,
                        );
                        for del_path in obsolete {
                            if client.delete(&del_path).is_ok() {
                                cloud_audio_paths.remove(&del_path.to_ascii_lowercase());
                            }
                        }
                        *existing_packs = compacted;
                    }
                } else {
                    for (pack, zip_path) in new_packs {
                        if existing_packs.len() >= dropbox::MAX_AUDIO_PACKS_PER_BOOK {
                            let _ = std::fs::remove_file(&zip_path);
                            continue;
                        }
                        let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                        let lower_pack = remote_pack.to_ascii_lowercase();
                        let uploaded_ok = cloud_audio_paths.contains_key(&lower_pack)
                            || send(&zip_path, &remote_pack);
                        let _ = std::fs::remove_file(&zip_path);
                        if uploaded_ok {
                            cloud_audio_paths.insert(lower_pack, CloudFile::default());
                            audio_uploaded += pack.files.len();
                            existing_packs.push(pack);
                        }
                    }
                }
            }
        }
    }

    // 7. Step E: Build merged DeviceCloudState, upload `/devices/<id>.json`, and acknowledge places
    let mut cloud_books = BTreeMap::new();
    let script_marks = crate::script_view::SavedState::load();
    let covers = hanstat::covers::store().marks();
    let mut exported_revs: Vec<(String, String)> = Vec::new();
    let mut listed: Vec<_> = local_books.iter().collect();
    if listed.len() > lan::MAX_ALL_BOOKS {
        listed.sort_by_key(|(id, _)| {
            std::cmp::Reverse(reading_stats::left_at(id).map_or(0, |p| p.saved_ms_eff()))
        });
        let left = listed.len() - lan::MAX_ALL_BOOKS;
        outcome.warnings.push(format!(
            "Positions and notes of {} were left out: Dropbox sync has those of the {} books you opened last.",
            count(left, "book", "books"),
            lan::MAX_ALL_BOOKS
        ));
        listed.truncate(lan::MAX_ALL_BOOKS);
    }
    if prefs.places {
        for (id, (_, path)) in &listed {
            find_place_source(id, path);
        }
    }
    // On the file as it is now: the reader may have moved on since.
    let (mut places, disk_revisions) = Revisions::update(|disk| {
        for bid in &forgotten_revs {
            disk.forget(bid);
        }
        for (bid, place, opt_key) in &accepted_places {
            disk.keep_accepted_deferred(bid, place.clone(), opt_key.clone());
        }
        for (bid, rev) in &acked_revs {
            disk.acknowledge(bid, rev);
        }
        for (bid, rev) in &same_revs {
            disk.note_same(bid, rev);
        }
        let place = |(id, _): &(&String, _)| Some(((*id).clone(), disk.get(id)?));
        let map = listed.iter().filter_map(place).collect::<BTreeMap<_, _>>();
        (map, disk.clone())
    })?;
    let mut resolved_passages: BTreeMap<String, lan::Passage> = BTreeMap::new();
    if prefs.places && !places.is_empty() {
        let mut passage_items = Vec::with_capacity(places.len());
        for (id, (_, path)) in &listed {
            if let Some(p) = places.get(*id) {
                let inp = input.settings.inputs_for(path, Some(id));
                passage_items.push(((*id).clone(), path.clone(), p.clone(), inp));
            }
        }
        let progress_cb = |done: u64, total: u64| {
            say(
                &format!("Preparing reading positions: {done} of {total}"),
                done,
                total,
            );
        };
        let resolved = hanstat::android_lan_core::transport::resolve_passages_parallel(
            &passage_items,
            &disk_revisions,
            Some(&progress_cb),
        );
        for ((id, _, _, _), res) in passage_items.into_iter().zip(resolved.passages) {
            if let Ok(passage) = res {
                resolved_passages.insert(id, passage);
            }
        }
        if !resolved.newly_extracted.is_empty() {
            let _ = Revisions::update(|disk| {
                for ext in resolved.newly_extracted {
                    disk.cache_passage(&ext.book_id, &ext.revision, ext.options_key, ext.passage);
                }
            });
        }
    }
    let relay = Relay::load();
    for (id, (title, path)) in listed {
        let format = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        {
            BookFormat::Txt
        } else {
            BookFormat::Epub
        };
        let filename: String = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Book")
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
            .take(60)
            .collect();
        let filename = if filename.trim().is_empty() {
            format!("{}.{}", &id[..12], format.extension())
        } else {
            filename
        };
        let place = if prefs.places {
            places.remove(id).map(|mut p| {
                if let Some(passage) = resolved_passages.remove(id) {
                    p.passage = Some(passage);
                }
                exported_revs.push((id.clone(), p.revision.clone()));
                p
            })
        } else {
            None
        };
        let opt_ts = input
            .settings
            .book_inputs_updated
            .get(id)
            .copied()
            .unwrap_or(0);
        let options = if prefs.shelf {
            let inp = input
                .settings
                .book_inputs
                .get(id)
                .copied()
                .unwrap_or_default();
            if inp != hanstat::extract::InputOptions::default() || opt_ts > 0 {
                Some(BookOptions {
                    encoding: inp.encoding,
                    language: inp.language,
                    traditional: relay.traditional(id, opt_ts),
                    updated_at: opt_ts,
                })
            } else {
                None
            }
        } else {
            None
        };
        let shelf = if prefs.shelf {
            let ser = input.settings.book_series.get(id);
            let author = input.settings.book_authors.get(id);
            Some(ShelfMeta {
                title: Some(title.chars().take(250).collect()),
                series: ser.and_then(|s| s.series.clone()),
                series_index_tenths: ser.and_then(|s| s.series_index_tenths),
                read: Some(input.known.read_book(id).is_some()),
                script: script_marks.mark(id),
                title_at: input
                    .settings
                    .book_titles_updated
                    .get(id)
                    .copied()
                    .unwrap_or(0),
                series_at: ser.map_or(0, |s| s.updated_at),
                series_cleared: ser.is_some_and(|s| s.series.is_none() && s.updated_at > 0),
                author: author.map(|a| a.author.clone()),
                author_at: author.map_or(0, |a| a.updated_at),
                cover: covers.get(id).cloned(),
            })
        } else {
            None
        };
        let saved_items = if prefs.saved_items {
            lan_saved::load_book(id)
        } else {
            Vec::new()
        };
        let audio_packs = if prefs.audio {
            known_cloud_packs.get(id).cloned().unwrap_or_default()
        } else if audio_unlisted {
            said_before.get(id).map(|b| b.1.clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let analysis = if prefs.book_analysis {
            let local_meta = hanstat_sync::analysis::read_analysis_meta(&synced_analysis_path(id));
            if let Some(meta) = local_meta {
                let remote_path = dropbox::cloud_analysis_path(id, &meta.hash);
                let lower = remote_path.to_ascii_lowercase();
                let uploaded = if let std::collections::btree_map::Entry::Vacant(e) =
                    cloud_analysis_paths.entry(lower)
                {
                    let src = synced_analysis_path(id);
                    if let Ok(bytes) = std::fs::read(&src)
                        && client.put(&remote_path, &bytes).is_ok()
                    {
                        e.insert(CloudFile::default());
                        true
                    } else {
                        false
                    }
                } else {
                    true
                };
                uploaded.then_some(meta)
            } else {
                None
            }
        } else if analyses_unlisted {
            said_analyses.get(id).cloned()
        } else {
            None
        };
        cloud_books.insert(
            id.clone(),
            CloudBookState {
                id: id.clone(),
                title: title.chars().take(250).collect(),
                filename,
                format,
                bytes: std::fs::metadata(path)
                    .ok()
                    .map(|m| m.len())
                    .filter(|&n| n > 0),
                has_cloud_file: if books_listed {
                    cloud_books_map.contains_key(id)
                } else {
                    said_before.get(id).is_some_and(|b| b.0)
                },
                place,
                options,
                shelf,
                saved_items,
                audio_packs,
                analysis,
                added_at: tombstones.added_at(id),
            },
        );
    }

    let mut exported_settings = export_portable_reader_settings(
        &input.reader,
        SettingsChoice {
            direction: prefs.direction,
            typography: prefs.typography,
            theme: prefs.theme,
            ..Default::default()
        },
    );
    if prefs.dict_order || prefs.dict_enabled {
        exported_settings.dictionaries = export_dictionary_config();
    }
    if prefs.vocabulary {
        exported_settings.vocabulary = export_vocabulary_config(&input.known);
    }
    if prefs.tracker {
        exported_settings.tracker = Some(reading_stats::export_tracker_sync_settings());
    }
    if prefs.custom_columns {
        exported_settings.custom_columns = export_custom_columns_sync(&input.columns);
    }
    if prefs.skip_hapax {
        exported_settings.skip_hapax = Some(input.settings.skip_hapax);
    }
    if prefs.studied_languages
        && (!input.settings.studied_languages.is_empty() || ts.get("studied_languages") > 0)
    {
        exported_settings.studied_languages = Some(input.settings.studied_language_tags());
    }
    if prefs.lastingtales {
        exported_settings.lastingtales =
            export_lastingtales_sync(&input.settings, ts.get("lastingtales"));
    }
    // Export new v3 Default-ON categories
    if prefs.saved_words {
        match crate::saved_words::export_sync() {
            Ok(sw) => exported_settings.saved_words = sw.any().then_some(sw),
            Err(e) => {
                let note = format!("Your saved words were not sent: {e}");
                outcome.warnings.push(note);
            }
        }
    }
    if prefs.comics {
        match hanstat::comics::sync_out() {
            Ok(comics) => exported_settings.comics = comics,
            Err(e) => {
                let note = format!("Your comics were not sent: {e}");
                outcome.warnings.push(note);
            }
        }
    }
    if prefs.goal_history {
        let gh = reading_stats::export_goal_history_sync();
        if gh.any() {
            exported_settings.goal_history = Some(gh);
        }
    }
    if prefs.hidden_recent {
        let hr = reading_stats::export_hidden_recent_sync();
        if hr.any() {
            exported_settings.hidden_recent = Some(hr);
        }
    }
    if prefs.custom_themes {
        let ct = export_desktop_custom_themes();
        if ct.any() {
            exported_settings.custom_themes = Some(ct);
        }
    }
    if prefs.reader_presets {
        let rp = export_desktop_reader_presets();
        if rp.any() {
            exported_settings.reader_presets = Some(rp);
        }
    }
    if prefs.reading_plan {
        let rp = export_desktop_reading_plan(&plan_languages);
        if rp.any() {
            exported_settings.reading_plan = Some(rp);
        }
    }
    if prefs.catalogues && merged_catalogues.any() {
        exported_settings.catalogues = Some(merged_catalogues);
    }
    if prefs.reading_speeds {
        exported_settings.reading_speeds = Some(export_desktop_reading_speeds(
            &input.settings,
            ts.get("reading_speeds"),
        ));
    }
    if prefs.analysis_overrides {
        let ao = export_desktop_analysis_overrides(&input.settings);
        if ao.any() {
            exported_settings.analysis_overrides = Some(ao);
        }
    }
    if prefs.reader_prefs {
        exported_settings.reader_prefs = Some(export_desktop_reader_prefs(
            &input.reader,
            ts.get("reader_prefs"),
        ));
    }
    if prefs.anki_settings {
        exported_settings.anki_config = export_desktop_anki_config(ts.get("anki_config"));
    }
    if prefs.anki_known {
        exported_settings.anki_known = export_desktop_anki_known(&input.known);
    }
    if prefs.popup_settings {
        exported_settings.popup_settings =
            Some(export_desktop_popup_settings(ts.get("popup_settings")));
    }
    // Export new v3 Opt-IN categories
    if prefs.mascot_sound {
        exported_settings.mascot_sound = Some(export_desktop_mascot_sound(
            &input.settings,
            ts.get("mascot_sound"),
        ));
    }
    if prefs.shortcuts {
        exported_settings.shortcuts = Some(export_desktop_shortcuts(
            &input.settings,
            ts.get("shortcuts"),
        ));
    }
    if prefs.column_layout {
        exported_settings.column_layout = Some(export_desktop_column_layout(
            &input.columns,
            ts.get("column_layout"),
        ));
    }
    if prefs.tts_prefs {
        exported_settings.tts_prefs = Some(export_desktop_tts_prefs(ts.get("tts_prefs")));
    }
    if prefs.book_style_ratings {
        let (hist, _) = hanstat::history::History::load();
        let ratings = export_desktop_book_style_ratings(&book_langs(&hist));
        if ratings.any() {
            exported_settings.book_style_ratings = Some(ratings);
        }
    }
    if prefs.app_appearance {
        exported_settings.app_appearance = Some(export_desktop_app_appearance(
            &input.settings,
            ts.get("app_appearance"),
        ));
    }
    outcome.reflect_pending_settings(&mut exported_settings);
    // These were read from their files just now, where a choice may be newer
    // than this sync.
    let live = SettingsSyncTimestamps::load();
    for key in [
        "dict_order",
        "dict_enabled",
        "tracker",
        "anki_config",
        "popup_settings",
        "tts_prefs",
    ] {
        ts.adopt(key, live.get(key));
    }
    exported_settings.updated_at = ts.0.updated_at;
    relay.give(&mut exported_settings, &prefs);

    let exported_sessions = if prefs.sessions {
        hanstat::reading_stats::export_newest_sessions(lan::MAX_ALL_SESSIONS)
    } else {
        Vec::new()
    };

    let mut exported_voices: BTreeMap<String, CloudVoiceState> = BTreeMap::new();
    if audio_unlisted {
        exported_voices = said_voices;
    }
    if prefs.audio {
        let voice_store = hanstat::tts_core::local::VoiceStore::default();
        let mut local_voices: BTreeMap<String, String> = voice_store
            .list_voices()
            .unwrap_or_default()
            .into_iter()
            .filter(|v| lan::is_voice_id(&v.id))
            .map(|v| (v.id, v.info.name))
            .collect();

        // 1. Delete local custom voices superseded by a newer deletion tombstone.
        let local_voices_to_delete: Vec<String> = local_voices
            .keys()
            .filter(|vid| tombstones.should_delete_local_voice(vid))
            .cloned()
            .collect();
        for vid in local_voices_to_delete {
            if voice_store.delete_voice(&vid).is_ok() {
                local_voices.remove(&vid);
                outcome.need_voices_reload = true;
                voices_deleted += 1;
            }
        }

        // 2. Compute highest live `added_at` per voice across local & remote devices so cloud
        //    cleanup never deletes a voice that another device re-imported after deletion.
        let mut max_live_voice_added: BTreeMap<String, u64> = BTreeMap::new();
        for vid in local_voices.keys() {
            let a = tombstones.voice_added_at(vid);
            let e = max_live_voice_added.entry(vid.clone()).or_insert(0);
            *e = (*e).max(a);
        }
        for remote in &remotes {
            for (vid, vstate) in &remote.voices {
                let e = max_live_voice_added.entry(vid.clone()).or_insert(0);
                *e = (*e).max(vstate.added_at);
            }
        }

        // 3. Remove deleted `.voice` archives from Dropbox `/voices/`.
        let cloud_voices_to_delete: Vec<(String, String)> = cloud_voices_map
            .iter()
            .filter(|(vid, _)| {
                let live_added = max_live_voice_added.get(*vid).copied().unwrap_or(0);
                tombstones.synced.is_voice_deleted(vid, live_added)
            })
            .map(|(vid, f)| (vid.clone(), f.path.clone()))
            .collect();
        for (vid, remote_path) in cloud_voices_to_delete {
            if client.delete(&remote_path).is_ok() {
                cloud_voices_map.remove(&vid);
            }
        }

        // 4. Download missing `.voice` backups from Dropbox (including unreferenced `/voices/*.voice`
        //    files so signing in on a fresh PC restores all backed-up voices automatically).
        let mut voice_candidates: BTreeMap<String, u64> = BTreeMap::new();
        for remote in &remotes {
            for (vid, vstate) in &remote.voices {
                if !local_voices.contains_key(vid)
                    && cloud_voices_map.contains_key(vid)
                    && !tombstones.is_voice_download_suppressed(vid, vstate.added_at)
                {
                    let e = voice_candidates.entry(vid.clone()).or_insert(0);
                    *e = (*e).max(vstate.added_at);
                }
            }
        }
        for vid in cloud_voices_map.keys() {
            if !local_voices.contains_key(vid)
                && !voice_candidates.contains_key(vid)
                && !tombstones.is_voice_download_suppressed(vid, 0)
            {
                voice_candidates.insert(vid.clone(), 0);
            }
        }
        for (vid, remote_added_at) in voice_candidates.into_iter().take(MAX_CLOUD_VOICES) {
            let Some(file) = cloud_voices_map.get(&vid) else {
                continue;
            };
            let tmp = staging_dir().join(format!("{vid}.voice"));
            let _ = std::fs::create_dir_all(staging_dir());
            let got = if file.bytes > MAX_CLOUD_VOICE_BYTES {
                Err("The file is too large.".to_owned())
            } else {
                let span = Span::of("Voice", file.bytes);
                cloud::download(client, &transfer_dir(), file, &tmp, span)
            };
            let bytes = match got.and_then(|()| std::fs::read(&tmp).map_err(|e| e.to_string())) {
                Ok(bytes) => bytes,
                Err(e) => {
                    client.check()?;
                    outcome
                        .warnings
                        .push(format!("A voice was not downloaded: {e}"));
                    continue;
                }
            };
            let _ = std::fs::remove_file(&tmp);
            if let Ok(Some((imported_id, name))) =
                voice_store.import_voice_bytes(&bytes, Some(&vid))
            {
                tombstones.record_voice_synced_import(&imported_id, remote_added_at);
                local_voices.insert(imported_id, name);
                outcome.need_voices_reload = true;
                voices_downloaded += 1;
            }
        }

        // 5. Upload any local `.voice` missing from Dropbox `/voices/`.
        for (vid, name) in local_voices.iter().take(MAX_CLOUD_VOICES) {
            if cloud_voices_map.contains_key(vid) {
                continue;
            }
            let Ok(bytes) = voice_store.export_voice_bytes(vid) else {
                continue;
            };
            let remote_path = dropbox::cloud_voice_path(vid);
            let tmp = staging_dir().join(format!("up_{vid}.voice"));
            let _ = std::fs::create_dir_all(staging_dir());
            let span = Span::of(name, bytes.len() as u64);
            let sent = std::fs::write(&tmp, &bytes)
                .map_err(|e| e.to_string())
                .and_then(|()| cloud::upload(client, &transfer_dir(), &remote_path, &tmp, 0, span));
            let _ = std::fs::remove_file(&tmp);
            match sent {
                Ok(()) => {
                    let file = CloudFile {
                        path: remote_path,
                        ..Default::default()
                    };
                    cloud_voices_map.insert(vid.clone(), file);
                    voices_uploaded += 1;
                }
                Err(e) => {
                    client.check()?;
                    outcome
                        .warnings
                        .push(format!("Voice “{name}” was not uploaded: {e}"));
                }
            }
        }

        for (vid, name) in local_voices.into_iter().take(MAX_CLOUD_VOICES) {
            let clean_name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
            exported_voices.insert(
                vid.clone(),
                CloudVoiceState {
                    id: vid.clone(),
                    name: clean_name,
                    added_at: tombstones.voice_added_at(&vid),
                },
            );
        }
    }

    // 6b. Fonts, backgrounds, the goal sound and dictionaries.
    let mut folders = sync_files::folders();
    let pictures = remotes.iter().flat_map(DeviceCloudState::cover_pictures);
    // Nothing is deleted there when what is used here is not known.
    let sure = all_read && hanstat::covers::used_pictures().is_ok();
    folders.covers.elsewhere = sure.then(|| pictures.collect());
    let files = folders.sync_cloud(client, &prefs, &mut tombstones, cfg.dict_bytes_allowed);
    client.check()?;
    outcome.need_dict_reload |= files.dictionaries > 0;
    outcome.need_fonts_reload |= files.downloaded > 0;
    outcome.warnings.extend(files.warnings);
    outcome.ask_space = files.ask;

    let mut local_state = DeviceCloudState {
        version: STATE_VERSION,
        device_id: device_id.clone(),
        device_name,
        platform: "desktop".to_owned(),
        updated_at: crate::store::now_unix(),
        books: cloud_books,
        settings: exported_settings,
        sessions: exported_sessions,
        voices: exported_voices,
        tombstones: tombstones.synced.clone(),
    };
    let left_out = lan::clean_settings(&mut local_state.settings);
    if !left_out.is_empty() {
        outcome.warnings.push(format!(
            "Settings that are not valid or too long were not sent: {}.",
            left_out.join(", ")
        ));
    }
    dropbox::sanitize_device_state(&mut local_state);
    if let Err(reason) = dropbox::validate_device_state(&local_state) {
        return Err(format!(
            "Refused to upload invalid Dropbox sync state: {reason}"
        ));
    }
    let mut upload = dropbox::device_upload(&mut local_state)?;
    outcome.warnings.append(&mut upload.left_out);
    if let Some(extra) = &upload.extra {
        client.put(&my_extra_path, extra)?;
    }
    client.put(&my_path, &upload.main)?;
    if upload.extra.is_none() && own_had_extra {
        let _ = client.delete(&my_extra_path);
    }
    // Analyses replaced by newer ones, or of books deleted everywhere. Only
    // when every device's list was read: what one of them names is in use.
    if prefs.book_analysis && all_read {
        let listed: Vec<(String, u64)> = cloud_analysis_paths
            .values()
            .filter(|f| !f.path.is_empty())
            .map(|f| (f.path.clone(), f.server_ms))
            .collect();
        let kept: Vec<String> = remotes
            .iter()
            .chain([&local_state])
            .flat_map(|d| &d.books)
            .filter_map(|(id, b)| {
                Some(dropbox::cloud_analysis_path(id, &b.analysis.as_ref()?.hash))
            })
            .collect();
        let now = now_unix_ms();
        for path in hanstat_sync::analysis::obsolete_analysis_paths(&listed, &kept, now) {
            let _ = client.delete(&path);
        }
    }
    // Atomic reload-merge-save of tombstones so concurrent foreground UI deletes/resets are NEVER clobbered!
    if let Err(e) = LocalSyncTombstones::update(|disk| disk.absorb(&tombstones)) {
        outcome
            .warnings
            .push(format!("Could not save what was deleted: {e}"));
    }

    // Dropbox has them now.
    let _ = Revisions::update(|disk| {
        for (bid, rev) in &exported_revs {
            disk.acknowledge(bid, rev);
        }
    });

    let mut parts = Vec::new();
    let mut part = |n: usize, one: &str, many: &str, what: &str| {
        if n > 0 {
            parts.push(format!("{}{what}", count(n, one, many)));
        }
    };
    part(books_downloaded, "book", "books", " received");
    part(books_uploaded, "book", "books", " sent");
    part(books_deleted, "book", "books", " deleted");
    part(
        audio_downloaded + audio_uploaded,
        "audio file",
        "audio files",
        "",
    );
    part(voices_downloaded + voices_uploaded, "voice", "voices", "");
    part(voices_deleted, "voice", "voices", " deleted");
    part(
        files.dictionaries,
        "dictionary",
        "dictionaries",
        " received",
    );
    let other = (files.downloaded + files.uploaded).saturating_sub(files.dictionaries);
    part(other, "file", "files", "");
    part(places_applied, "position", "positions", "");
    part(sessions_added, "reading session", "reading sessions", "");
    part(saved_merged, "book’s notes", "books’ notes", "");
    let review_updates = review_sync.total_items() as usize
        + review_sync.uploaded_packs
        + usize::from(review_sync.uploaded_state && review_sync.merged.reviews == 0);
    part(review_updates, "review update", "review updates", "");
    part(
        review_sync.media_downloaded + review_sync.media_uploaded,
        "card media file",
        "card media files",
        "",
    );
    outcome.need_review_reload |= review_sync.merged.any() || review_sync.media_downloaded > 0;
    if settings_applied {
        parts.push("settings".to_owned());
    }
    outcome.summary = if !parts.is_empty() {
        format!("Synced: {}", parts.join(", "))
    } else if remotes.is_empty() {
        "Uploaded. No other device uses this Dropbox yet.".to_owned()
    } else {
        "Everything is up to date.".to_owned()
    };
    outcome.conflicts = conflicts_by_book.into_values().collect();
    Ok(outcome)
}

/// List books currently stored in Dropbox `/books/` together with friendly titles
/// resolved from synced device states and local library presence.
pub fn list_dropbox_cloud_books_blocking(
    local_titles: &HashMap<String, String>,
) -> Result<(Option<String>, Vec<CloudBookEntry>), String> {
    let (client, token) = signed_in(Arc::default())?;
    let books = cloud_books(&client, local_titles)?;
    // Only for show, so the list doesn't depend on it.
    let account_label = client.account();
    if let Some(label) = &account_label
        && refresh_token().as_deref() == Some(token.as_str())
    {
        let _ = update_dropbox_config(|cfg| cfg.account_label.clone_from(label));
    }
    Ok((account_label, books))
}

pub(super) fn cloud_books(
    client: &Client,
    local_titles: &HashMap<String, String>,
) -> Result<Vec<CloudBookEntry>, String> {
    let mut titles: HashMap<String, String> = local_titles.clone();
    if let Ok(dev_entries) = client.list(DEVICES_FOLDER) {
        for f in dev_entries {
            if !f.path.to_lowercase().ends_with(".json") {
                continue;
            }
            if let Ok(raw) = client.get(&f.path, 16 << 20)
                && let Ok(state) = serde_json::from_slice::<DeviceCloudState>(&raw)
            {
                for (bid, b) in state.books {
                    if !b.title.trim().is_empty() {
                        titles.entry(bid).or_insert(b.title);
                    }
                }
            }
        }
    }

    let entries = client.list(BOOKS_FOLDER)?;
    let mut out = Vec::new();
    for file in entries {
        let p_lower = file.path.to_lowercase();
        let fname = p_lower.rsplit('/').next().unwrap_or("");
        if let Some((stem, ext)) = fname.rsplit_once('.')
            && lan::is_book_id(stem)
            && matches!(ext, "epub" | "txt")
        {
            let bid = stem.to_owned();
            let title = titles
                .get(&bid)
                .cloned()
                .unwrap_or_else(|| format!("{}.{}", &bid[..12.min(bid.len())], ext));
            let local_present = local_titles.contains_key(&bid);
            out.push(CloudBookEntry {
                book_id: bid,
                title,
                format: ext.to_ascii_uppercase(),
                size_bytes: file.bytes,
                file,
                local_present,
            });
        }
    }
    out.sort_by(|a, b| {
        a.local_present
            .cmp(&b.local_present)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(out)
}

/// Download a book the user picked and add it to the Library's folder.
pub fn download_dropbox_book_blocking(entry: &CloudBookEntry) -> Result<PathBuf, String> {
    let turn = wait_dropbox_turn()?;
    let (client, _) = signed_in(Arc::clone(&turn.watch))?;
    let format = if entry.format.eq_ignore_ascii_case("txt") {
        BookFormat::Txt
    } else {
        BookFormat::Epub
    };
    let span = Span::of(&entry.title, entry.file.bytes);
    let id = &entry.book_id;
    let file = fetch_book(&client, id, &entry.file, &entry.title, format, span)?;
    let books = hanstat::books::dir_in(&hanstat::history::History::path());
    let imported = hanstat::books::import(&books, &file, Some(id));
    let _ = std::fs::remove_file(&file);
    imported
        .map(|i| i.path)
        .map_err(|e| format!("The book could not be added: {e}"))
}

/// Upload a book the user picked.
pub fn upload_dropbox_book_blocking(
    book_id: &str,
    title: &str,
    local_path: &std::path::Path,
) -> Result<CloudFile, String> {
    if !lan::is_book_id(book_id) {
        return Err("Invalid book id".to_owned());
    }
    let turn = wait_dropbox_turn()?;
    let (client, _) = signed_in(Arc::clone(&turn.watch))?;
    let is_txt = local_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    let format = if is_txt {
        BookFormat::Txt
    } else {
        BookFormat::Epub
    };
    let path = dropbox::cloud_book_path(book_id, format);
    let bytes = std::fs::metadata(local_path).map_or(0, |m| m.len());
    let span = Span::of(title, bytes);
    cloud::upload(&client, &transfer_dir(), &path, local_path, 0, span)?;
    Ok(CloudFile {
        path,
        bytes,
        ..Default::default()
    })
}

/// Start a real Dropbox OAuth 2.0 PKCE authorization flow:
/// returns `(authorize_url, receiver_for_result)`.
pub fn start_dropbox_pkce_oauth()
-> Result<(String, std::sync::mpsc::Receiver<Result<String, String>>), String> {
    let (verifier, challenge) =
        dropbox::generate_pkce_pair().map_err(|e| format!("Random error: {e}"))?;
    let mut state_raw = [0u8; 16];
    getrandom::fill(&mut state_raw).map_err(|e| format!("Random error: {e}"))?;
    let state = dropbox::base64url_no_pad(&state_raw);

    // Canonical argument order: (redirect_uri, code_challenge, state)
    let url = dropbox::authorize_url(DESKTOP_REDIRECT_URI, &challenge, &state);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, DESKTOP_REDIRECT_PORT))
        .map_err(|e| format!("Cannot listen on port {DESKTOP_REDIRECT_PORT}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Cannot configure OAuth listener: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();

    std::thread::Builder::new()
        .name("yedu-dropbox-oauth".into())
        .spawn(move || {
            let res = handle_dropbox_callback(listener, &verifier, &state);
            let _ = tx.send(res);
        })
        .ok();

    Ok((url, rx))
}

pub(super) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(v) = u8::from_str_radix(hex, 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn handle_dropbox_callback(
    listener: TcpListener,
    verifier: &str,
    expected_state: &str,
) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("Dropbox sign-in timed out after 3 minutes".to_owned());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("OAuth callback failed: {e}")),
        }
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(&stream);
    let mut req_line = String::new();
    let _ = reader.read_line(&mut req_line);

    let full_path = req_line.split_whitespace().nth(1).unwrap_or("");
    let (route, query) = full_path.split_once('?').unwrap_or((full_path, ""));
    if route != "/callback" {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
        return Err(format!("Unexpected OAuth callback path: {route}"));
    }

    let mut code = None;
    let mut state = None;
    let mut err_param = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = percent_decode(v);
            match k {
                "code" => code = Some(decoded),
                "state" => state = Some(decoded),
                "error" => err_param = Some(decoded),
                _ => {}
            }
        }
    }

    let reply = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
        <html><body style='font-family:sans-serif;background:#1e1e2e;color:#cdd6f4;padding:40px;text-align:center'>\
        <h2>夜读 Dropbox Sync Connected</h2><p>You can close this tab and return to 夜读.</p></body></html>";
    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.flush();

    if let Some(err) = err_param {
        return Err(format!("Dropbox authorization declined: {err}"));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("Dropbox OAuth state mismatch".to_owned());
    }
    let Some(code) = code else {
        return Err("No authorization code returned by Dropbox".to_owned());
    };

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let form = format!(
        "code={}&grant_type=authorization_code&client_id={}&redirect_uri={}&code_verifier={}",
        percent_encode_form(&code),
        APP_KEY,
        percent_encode_form(DESKTOP_REDIRECT_URI),
        percent_encode_form(verifier),
    );
    let mut resp = agent
        .post(dropbox::OAUTH_TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form)
        .map_err(|e| format!("Dropbox token exchange failed: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid Dropbox token JSON: {e}"))?;
    let refresh = v
        .get("refresh_token")
        .and_then(|s| s.as_str())
        .ok_or_else(|| {
            v.get("error_description")
                .and_then(|s| s.as_str())
                .unwrap_or("Dropbox did not return a refresh token")
                .to_owned()
        })?;
    DROPBOX_SLOT.store(refresh)?;
    invalidate_dropbox_connected_cache();

    let account_label = client(Arc::default(), refresh)
        .account()
        .unwrap_or_default();
    update_dropbox_config(|cfg| {
        cfg.connected = true;
        cfg.account_label.clone_from(&account_label);
        cfg.dict_bytes_allowed = 0;
    })?;
    Ok(if account_label.is_empty() {
        "Connected to Dropbox".to_owned()
    } else {
        format!("Connected to Dropbox as {account_label}")
    })
}

pub(super) fn percent_encode_form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

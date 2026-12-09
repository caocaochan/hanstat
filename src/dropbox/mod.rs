//! Dropbox App Folder OAuth 2.0 PKCE sync for desktop (Stage 1D).
//!
//! Each device writes only its own `/devices/<device_id>.json` and reads every other
//! device's state file. Refresh tokens are stored via [`crate::secret::Slot`] (DPAPI on
//! Windows, Keychain on macOS, Secret Service on Linux) — never in plain text.

use crate::android_lan;
use crate::android_lan::revisions::Revisions;
use crate::reading_stats;
use crate::{App, BatchMode};
use eframe::egui::{self, RichText};
use hanstat_reading_core::dropbox::{
    self, APP_KEY, BOOKS_FOLDER, CloudBookState, DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI,
    DEVICES_FOLDER, DeviceCloudState, OAUTH_TOKEN_URL, STATE_VERSION,
};
use hanstat_reading_core::lan::{
    self, BookFormat, PeerSyncPrefs, Place, PlaceChange, PortableSettings, SettingsChoice,
    ShelfMeta,
};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TOKEN_SLOT: crate::secret::Slot = crate::secret::Slot {
    what: "Dropbox sync token",
    file: "dropbox-token.dpapi",
    entropy: b"yedu-dropbox-refresh-v1",
    service: "io.github.caocaochan.hanstat",
    account: "dropbox-refresh",
    purpose: "dropbox-sync",
    label: "Yedu Dropbox sync token",
};

const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;
const AUTO_SYNC_INTERVAL: Duration = Duration::from_secs(180);

fn dropbox_dir() -> PathBuf {
    hanstat::models::app_dir().join("dropbox")
}

fn config_path() -> PathBuf {
    dropbox_dir().join("config.json")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn random_bytes(len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; len];
    getrandom::fill(&mut buf).map_err(|e| format!("Random generator failed: {e}"))?;
    Ok(buf)
}

fn random_hex(len_bytes: usize) -> Result<String, String> {
    Ok(hex_encode(&random_bytes(len_bytes)?))
}

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Desktop".to_owned())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
struct StoredConfig {
    device_id: String,
    device_name: String,
    connected: bool,
    account_label: String,
    last_sync: u64,
    auto_sync: bool,
    prefs: PeerSyncPrefs,
    uploaded_books: BTreeSet<String>,
}

impl Default for StoredConfig {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            device_name: default_device_name(),
            connected: false,
            account_label: String::new(),
            last_sync: 0,
            auto_sync: true,
            prefs: PeerSyncPrefs::default(),
            uploaded_books: BTreeSet::new(),
        }
    }
}

impl StoredConfig {
    fn load() -> Self {
        let mut cfg: Self = hanstat::saver::load_json(&config_path()).unwrap_or_default();
        if cfg.device_id.is_empty() {
            // Reuse the LAN desktop identity ID when available so LAN and Dropbox share identity.
            let lan_id_path = hanstat::models::app_dir()
                .join("android-lan")
                .join("identity.json");
            #[derive(Deserialize)]
            struct LanId {
                #[serde(default)]
                device_id: String,
            }
            if let Some(lan_id) = hanstat::saver::load_json::<LanId>(&lan_id_path)
                && !lan_id.device_id.is_empty()
            {
                cfg.device_id = lan_id.device_id;
            } else {
                cfg.device_id = random_hex(16).unwrap_or_else(|_| "desktop-01".to_owned());
            }
            let _ = cfg.save();
        }
        if cfg.device_name.is_empty() {
            cfg.device_name = default_device_name();
        }
        cfg
    }

    fn save(&self) -> Result<(), String> {
        let dir = dropbox_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        hanstat::saver::write(&config_path(), data)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CloudConflict {
    pub device_name: String,
    pub book_id: String,
    pub book_title: String,
    pub desktop_chapter: usize,
    pub cloud_chapter: usize,
    pub cloud_excerpt: String,
    pub cloud_place: Place,
}

#[derive(Clone, Debug)]
pub(crate) struct RemoteBookEntry {
    pub id: String,
    pub title: String,
    pub filename: String,
    pub format: BookFormat,
    pub device_name: String,
}

enum WorkerEvent {
    SignedIn {
        account_label: String,
    },
    AuthFailed(String),
    AuthExpired(String),
    Synced {
        remote_states: Vec<DeviceCloudState>,
        cloud_book_files: BTreeSet<String>,
    },
    BookUploaded {
        book_id: String,
        title: String,
    },
    BookDownloaded {
        title: String,
        path: PathBuf,
    },
    Error(String),
}

pub(crate) struct Manager {
    config: StoredConfig,
    busy: Option<String>,
    auth_expired: bool,
    status: Option<String>,
    error: Option<String>,
    conflicts: Vec<CloudConflict>,
    remote_books: Vec<RemoteBookEntry>,
    cloud_files: BTreeSet<String>,
    show_options: bool,
    show_books: bool,
    confirm_sign_out: bool,
    startup_synced: bool,
    last_auto_sync: Option<Instant>,
    rx: Option<mpsc::Receiver<WorkerEvent>>,
}

impl Default for Manager {
    fn default() -> Self {
        Self {
            config: StoredConfig::load(),
            busy: None,
            auth_expired: false,
            status: None,
            error: None,
            conflicts: Vec::new(),
            remote_books: Vec::new(),
            cloud_files: BTreeSet::new(),
            show_options: false,
            show_books: false,
            confirm_sign_out: false,
            startup_synced: false,
            last_auto_sync: None,
            rx: None,
        }
    }
}

impl Manager {
    pub fn poll(&mut self, app: &mut App, ctx: &egui::Context) {
        if let Some(rx) = self.rx.take() {
            let mut done = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    WorkerEvent::SignedIn { account_label } => {
                        self.config.connected = true;
                        self.config.account_label = account_label;
                        let _ = self.config.save();
                        self.auth_expired = false;
                        self.busy = None;
                        self.error = None;
                        self.status = Some("Signed in to Dropbox. Starting first sync…".to_owned());
                        done = true;
                    }
                    WorkerEvent::AuthFailed(msg) => {
                        self.busy = None;
                        self.error = Some(msg);
                        done = true;
                    }
                    WorkerEvent::AuthExpired(msg) => {
                        self.busy = None;
                        self.auth_expired = true;
                        self.error = Some(msg);
                        done = true;
                    }
                    WorkerEvent::Synced {
                        remote_states,
                        cloud_book_files,
                    } => {
                        self.busy = None;
                        self.auth_expired = false;
                        self.cloud_files = cloud_book_files;
                        let summary = self.apply_remote_states(app, ctx, &remote_states);
                        self.config.last_sync = now_unix();
                        let _ = self.config.save();
                        self.status = Some(summary);
                        self.error = None;
                        self.last_auto_sync = Some(Instant::now());
                        done = true;
                    }
                    WorkerEvent::BookUploaded { book_id, title } => {
                        self.busy = None;
                        self.config.uploaded_books.insert(book_id.clone());
                        self.cloud_files.insert(book_id);
                        let _ = self.config.save();
                        self.status = Some(format!("Uploaded \"{title}\" to Dropbox."));
                        self.error = None;
                        done = true;
                    }
                    WorkerEvent::BookDownloaded { title, path } => {
                        self.busy = None;
                        let can_queue =
                            app.batch.as_ref().is_none_or(|b| b.mode == BatchMode::Auto);
                        if can_queue {
                            let item = app.batch_item(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                path,
                                app.default_segmenter,
                            );
                            app.start_batch(vec![item], None, BatchMode::Open, ctx);
                            self.status = Some(format!("Downloaded \"{title}\" from Dropbox."));
                        } else {
                            self.status = Some(format!(
                                "Downloaded \"{title}\". Open it once the current analysis finishes."
                            ));
                        }
                        self.error = None;
                        done = true;
                    }
                    WorkerEvent::Error(msg) => {
                        self.busy = None;
                        self.error = Some(msg);
                        done = true;
                    }
                }
            }
            if done {
                // Trigger initial sync right after OAuth sign-in completes.
                if self.config.connected && self.config.last_sync == 0 && self.error.is_none() {
                    self.start_sync(app, ctx);
                }
            } else {
                self.rx = Some(rx);
            }
        }

        // Gentle automatic sync on startup and periodically when connected & enabled.
        if self.config.connected
            && self.config.auto_sync
            && !self.auth_expired
            && self.busy.is_none()
            && self.rx.is_none()
        {
            let due = !self.startup_synced
                || self
                    .last_auto_sync
                    .is_some_and(|t| t.elapsed() >= AUTO_SYNC_INTERVAL);
            if due {
                self.startup_synced = true;
                self.last_auto_sync = Some(Instant::now());
                self.start_sync(app, ctx);
            }
        }
    }

    pub fn settings_ui(&mut self, ui: &mut egui::Ui, app: &mut App, ctx: &egui::Context) {
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Dropbox Cloud Sync");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.config.connected {
                        if self.auth_expired {
                            if ui.button("Reconnect…").clicked() && self.busy.is_none() {
                                self.start_sign_in(ctx);
                            }
                            ui.label(
                                RichText::new("● Auth expired")
                                    .small()
                                    .color(crate::palette::warn()),
                            );
                        } else {
                            let syncing = self.busy.is_some();
                            if ui
                                .add_enabled(!syncing, egui::Button::new("Sync now"))
                                .clicked()
                            {
                                self.start_sync(app, ctx);
                            }
                            ui.label(
                                RichText::new("● Connected")
                                    .small()
                                    .color(crate::palette::good()),
                            );
                        }
                    } else if ui
                        .add_enabled(
                            self.busy.is_none(),
                            egui::Button::new("Sign in with Dropbox…"),
                        )
                        .clicked()
                    {
                        self.start_sign_in(ctx);
                    }
                });
            });

            if !self.config.connected {
                ui.add_space(4.0);
                ui.weak(format!(
                    "Sync reading positions, sessions, vocabulary, saved notes and settings across devices even when your PC is off. Uses a private Dropbox App Folder; your refresh token stays {}.",
                    crate::secret::where_kept()
                ));
            } else {
                let acct = if self.config.account_label.is_empty() {
                    "Dropbox App Folder".to_owned()
                } else {
                    self.config.account_label.clone()
                };
                let age = if self.config.last_sync > 0 {
                    format!("Last synced {}", format_age(self.config.last_sync))
                } else {
                    "Not synced yet".to_owned()
                };
                ui.horizontal(|ui| {
                    ui.weak(format!("{acct} · {age}"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.checkbox(&mut self.config.auto_sync, "Auto-sync").changed() {
                            let _ = self.config.save();
                        }
                    });
                });
            }

            if let Some(busy) = &self.busy {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(busy);
                });
            }
            if let Some(status) = &self.status {
                ui.weak(status);
            }
            if let Some(err) = &self.error {
                ui.label(RichText::new(err).small().color(crate::palette::error()));
            }

            // Reading position conflicts (explicit user choice, never silently overwritten).
            if !self.conflicts.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "Reading position conflicts ({})",
                        self.conflicts.len()
                    ))
                    .strong()
                    .color(crate::palette::warn()),
                );
                let mut resolve: Option<(String, bool)> = None;
                for c in &self.conflicts {
                    ui.group(|ui| {
                        ui.label(RichText::new(&c.book_title).strong());
                        ui.weak(format!(
                            "Desktop Ch {} · {} Ch {}",
                            c.desktop_chapter, c.device_name, c.cloud_chapter
                        ));
                        if !c.cloud_excerpt.is_empty() {
                            ui.weak(format!("“{}”", c.cloud_excerpt));
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Keep desktop").clicked() {
                                resolve = Some((c.book_id.clone(), false));
                            }
                            if ui.button("Use cloud").clicked() {
                                resolve = Some((c.book_id.clone(), true));
                            }
                        });
                    });
                }
                if let Some((book_id, use_cloud)) = resolve {
                    self.resolve_conflict(&book_id, use_cloud);
                }
            }

            if self.config.connected {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .small_button(if self.show_options {
                            "▾ Sync options"
                        } else {
                            "▸ Sync options"
                        })
                        .clicked()
                    {
                        self.show_options = !self.show_options;
                    }
                    if ui
                        .small_button(if self.show_books {
                            "▾ Cloud books"
                        } else {
                            "▸ Cloud books"
                        })
                        .clicked()
                    {
                        self.show_books = !self.show_books;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Sign out").clicked() {
                            self.confirm_sign_out = true;
                        }
                    });
                });

                if self.show_options {
                    let prefs = &mut self.config.prefs;
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Reading:");
                        changed |= ui.toggle_value(&mut prefs.places, "Positions").changed();
                        changed |= ui.toggle_value(&mut prefs.sessions, "Sessions").changed();
                        changed |= ui
                            .toggle_value(&mut prefs.saved_items, "Saved notes")
                            .changed();
                        changed |= ui.toggle_value(&mut prefs.shelf, "Shelf metadata").changed();
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Study & settings:");
                        changed |= ui.toggle_value(&mut prefs.vocabulary, "Vocabulary").changed();
                        changed |= ui.toggle_value(&mut prefs.direction, "Direction").changed();
                        changed |= ui
                            .toggle_value(&mut prefs.typography, "Typography")
                            .changed();
                        changed |= ui.toggle_value(&mut prefs.dict_order, "Dict order").changed();
                        changed |= ui
                            .toggle_value(&mut prefs.dict_enabled, "Dict enabled")
                            .changed();
                        changed |= ui.toggle_value(&mut prefs.tracker, "Goals & timer").changed();
                        changed |= ui.toggle_value(&mut prefs.theme, "Reader theme").changed();
                        changed |= ui
                            .toggle_value(&mut prefs.custom_columns, "Custom columns")
                            .changed();
                        changed |= ui
                            .toggle_value(&mut prefs.skip_hapax, "Skip hapax")
                            .changed();
                    });
                    if changed {
                        let _ = self.config.save();
                    }
                }

                if self.show_books {
                    ui.separator();
                    let local_ids: BTreeSet<String> = app
                        .history
                        .all()
                        .filter(|e| e.path.is_file())
                        .map(|e| e.id.clone())
                        .collect();
                    let downloadable: Vec<RemoteBookEntry> = self
                        .remote_books
                        .iter()
                        .filter(|b| !local_ids.contains(&b.id))
                        .cloned()
                        .collect();
                    if !downloadable.is_empty() {
                        ui.weak("Available on Dropbox:");
                        for rb in downloadable.iter().take(12) {
                            ui.horizontal(|ui| {
                                ui.label(&rb.title);
                                ui.weak(format!("({})", rb.device_name));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                self.busy.is_none(),
                                                egui::Button::new("Download").small(),
                                            )
                                            .clicked()
                                        {
                                            self.start_download_book(rb.clone(), ctx);
                                        }
                                    },
                                );
                            });
                        }
                    }
                    ui.weak("Upload local books to Dropbox (opt-in):");
                    let local_books: Vec<(String, String, PathBuf, BookFormat)> = app
                        .history
                        .all()
                        .filter_map(|e| {
                            if !e.path.is_file() {
                                return None;
                            }
                            let fmt = book_format_for_path(&e.path)?;
                            Some((e.id.clone(), e.title.clone(), e.path.clone(), fmt))
                        })
                        .take(12)
                        .collect();
                    for (id, title, path, fmt) in local_books {
                        let uploaded = self.cloud_files.contains(&id)
                            || self.config.uploaded_books.contains(&id);
                        ui.horizontal(|ui| {
                            ui.label(&title);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if uploaded {
                                        ui.weak("In Dropbox");
                                    } else if ui
                                        .add_enabled(
                                            self.busy.is_none(),
                                            egui::Button::new("Upload").small(),
                                        )
                                        .clicked()
                                    {
                                        self.start_upload_book(id, title, path, fmt, ctx);
                                    }
                                },
                            );
                        });
                    }
                }

                if self.confirm_sign_out {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Disconnect Dropbox on this PC? Local books stay untouched.");
                        if ui.button("Confirm sign out").clicked() {
                            self.sign_out();
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_sign_out = false;
                        }
                    });
                }
            }
        });
    }

    fn start_sign_in(&mut self, ctx: &egui::Context) {
        let Ok(verifier_bytes) = random_bytes(32) else {
            self.error = Some("Could not generate PKCE verifier.".to_owned());
            return;
        };
        let verifier = dropbox::base64url_no_pad(&verifier_bytes);
        let challenge = dropbox::base64url_no_pad(&Sha256::digest(verifier.as_bytes()));
        let Ok(state) = random_hex(16) else {
            self.error = Some("Could not generate OAuth state.".to_owned());
            return;
        };
        let auth_url = dropbox::authorize_url(DESKTOP_REDIRECT_URI, &challenge, &state);
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, DESKTOP_REDIRECT_PORT)) {
            Ok(l) => l,
            Err(e) => {
                self.error = Some(format!(
                    "Could not listen on 127.0.0.1:{DESKTOP_REDIRECT_PORT} for Dropbox sign-in: {e}"
                ));
                return;
            }
        };
        let _ = listener.set_nonblocking(true);
        ctx.open_url(egui::OpenUrl::new_tab(auth_url));
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = Some("Waiting for Dropbox sign-in in your browser…".to_owned());
        self.error = None;
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let outcome = wait_for_oauth_callback(listener, &state).and_then(|code| {
                let agent = http_agent();
                let token = exchange_oauth_code(&agent, &code, &verifier)?;
                let label = fetch_account_label(&agent, &token.access_token)
                    .unwrap_or_else(|_| "Dropbox account".to_owned());
                TOKEN_SLOT.store(&token.refresh_token)?;
                Ok(label)
            });
            let ev = match outcome {
                Ok(account_label) => WorkerEvent::SignedIn { account_label },
                Err(msg) => WorkerEvent::AuthFailed(msg),
            };
            let _ = tx.send(ev);
            ctx_clone.request_repaint();
        });
    }

    fn sign_out(&mut self) {
        let _ = TOKEN_SLOT.store("");
        self.config.connected = false;
        self.config.account_label.clear();
        self.config.last_sync = 0;
        let _ = self.config.save();
        self.auth_expired = false;
        self.confirm_sign_out = false;
        self.conflicts.clear();
        self.remote_books.clear();
        self.cloud_files.clear();
        self.status = Some("Signed out of Dropbox.".to_owned());
        self.error = None;
    }

    fn start_sync(&mut self, app: &App, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let local_state = self.export_local_state(app, ctx);
        let device_id = self.config.device_id.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = Some("Syncing with Dropbox…".to_owned());
        self.error = None;
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let ev = match run_sync_worker(&device_id, &local_state) {
                Ok((remote_states, cloud_book_files)) => WorkerEvent::Synced {
                    remote_states,
                    cloud_book_files,
                },
                Err(DropboxErr::AuthExpired(msg)) => WorkerEvent::AuthExpired(msg),
                Err(DropboxErr::Other(msg)) => WorkerEvent::Error(msg),
            };
            let _ = tx.send(ev);
            ctx_clone.request_repaint();
        });
    }

    fn start_upload_book(
        &mut self,
        book_id: String,
        title: String,
        path: PathBuf,
        format: BookFormat,
        ctx: &egui::Context,
    ) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = Some(format!("Uploading \"{title}\" to Dropbox…"));
        self.error = None;
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let ev = match upload_book_worker(&book_id, &path, format) {
                Ok(()) => WorkerEvent::BookUploaded { book_id, title },
                Err(DropboxErr::AuthExpired(msg)) => WorkerEvent::AuthExpired(msg),
                Err(DropboxErr::Other(msg)) => WorkerEvent::Error(msg),
            };
            let _ = tx.send(ev);
            ctx_clone.request_repaint();
        });
    }

    fn start_download_book(&mut self, book: RemoteBookEntry, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = Some(format!("Downloading \"{}\" from Dropbox…", book.title));
        self.error = None;
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let ev = match download_book_worker(&book) {
                Ok(path) => WorkerEvent::BookDownloaded {
                    title: book.title,
                    path,
                },
                Err(DropboxErr::AuthExpired(msg)) => WorkerEvent::AuthExpired(msg),
                Err(DropboxErr::Other(msg)) => WorkerEvent::Error(msg),
            };
            let _ = tx.send(ev);
            ctx_clone.request_repaint();
        });
    }

    fn export_local_state(&self, app: &App, ctx: &egui::Context) -> DeviceCloudState {
        let mut revisions = Revisions::load();
        let prefs = self.config.prefs;
        let mut books = BTreeMap::new();
        for entry in app.history.all() {
            if !lan::is_book_id(&entry.id) {
                continue;
            }
            let format = book_format_for_path(&entry.path).unwrap_or(BookFormat::Epub);
            let filename = entry
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{}.{}", &entry.id[..12], format.extension()));
            let title: String = entry.title.chars().take(250).collect();
            let bytes = std::fs::metadata(&entry.path).ok().map(|m| m.len());
            let place = if prefs.places {
                revisions.get(&entry.id)
            } else {
                None
            };
            let shelf = if prefs.shelf {
                let series = crate::book_series::meta(&entry.id);
                Some(ShelfMeta {
                    title: Some(title.clone()),
                    series: series.as_ref().map(|m| m.name.chars().take(250).collect()),
                    series_index_tenths: series
                        .as_ref()
                        .map(|m| (m.index.clamp(0.0, 10_000.0) * 10.0).round() as u32),
                    read: Some(app.known.settings.read_book(&entry.id).is_some()),
                })
            } else {
                None
            };
            let saved_items = if prefs.saved_items {
                android_lan::saved::load_book(&entry.id)
            } else {
                Vec::new()
            };
            books.insert(
                entry.id.clone(),
                CloudBookState {
                    id: entry.id.clone(),
                    title,
                    filename,
                    format,
                    bytes,
                    has_cloud_file: self.cloud_files.contains(&entry.id)
                        || self.config.uploaded_books.contains(&entry.id),
                    place,
                    options: None,
                    shelf,
                    saved_items,
                },
            );
        }
        let _ = revisions.save();

        let mut settings: PortableSettings = crate::reader::portable_settings(
            ctx,
            SettingsChoice {
                direction: prefs.direction,
                typography: prefs.typography,
                theme: prefs.theme,
                ..Default::default()
            },
        );
        if prefs.dict_order || prefs.dict_enabled {
            settings.dictionaries = android_lan::export_dictionary_config();
        }
        if prefs.vocabulary {
            settings.vocabulary = android_lan::export_vocabulary_config(&app.known.settings);
        }
        if prefs.tracker {
            settings.tracker = Some(reading_stats::export_tracker_sync_settings());
        }
        if prefs.custom_columns {
            settings.custom_columns = android_lan::export_custom_columns_sync(&app.columns.cols);
        }
        if prefs.skip_hapax {
            settings.skip_hapax = Some(app.settings.skip_hapax);
        }

        let sessions = if prefs.sessions {
            reading_stats::export_sync_sessions()
        } else {
            Vec::new()
        };

        DeviceCloudState {
            version: STATE_VERSION,
            device_id: self.config.device_id.clone(),
            device_name: self.config.device_name.clone(),
            platform: "desktop".to_owned(),
            updated_at: now_unix(),
            books,
            settings,
            sessions,
        }
    }

    fn apply_remote_states(
        &mut self,
        app: &mut App,
        ctx: &egui::Context,
        remotes: &[DeviceCloudState],
    ) -> String {
        let mut revisions = Revisions::load();
        let prefs = self.config.prefs;
        let mut places_updated = 0usize;
        let mut sessions_merged = 0usize;
        let mut saved_merged = 0usize;
        let mut vocab_merged = false;
        let mut known_dirty = false;
        let mut new_conflicts = Vec::new();
        let mut discovered_books: BTreeMap<String, RemoteBookEntry> = BTreeMap::new();
        let now_secs = now_unix();

        // Process oldest to newest so the most recent device's non-conflicting updates win.
        let mut ordered: Vec<&DeviceCloudState> = remotes.iter().collect();
        ordered.sort_by_key(|s| s.updated_at);

        for remote in ordered {
            for (book_id, book) in &remote.books {
                if book.has_cloud_file || self.cloud_files.contains(book_id) {
                    discovered_books.insert(
                        book_id.clone(),
                        RemoteBookEntry {
                            id: book.id.clone(),
                            title: book.title.clone(),
                            filename: book.filename.clone(),
                            format: book.format,
                            device_name: remote.device_name.clone(),
                        },
                    );
                }

                let local_entry = app.history.find(book_id).cloned();
                if prefs.places
                    && let Some(incoming) = &book.place
                    && let Some(entry) = &local_entry
                {
                    let local_place = revisions.get(book_id);
                    let left = reading_stats::left_at(book_id);
                    let mut change = lan::compare_places(local_place.as_ref(), incoming);
                    if local_place.is_none() && left.is_some() {
                        change = PlaceChange::Conflict;
                    }
                    match change {
                        PlaceChange::Apply => {
                            if revisions
                                .accept(book_id, incoming.clone(), incoming.locator.source as usize)
                                .is_ok()
                            {
                                places_updated += 1;
                            }
                        }
                        PlaceChange::Conflict => {
                            new_conflicts.push(CloudConflict {
                                device_name: remote.device_name.clone(),
                                book_id: book_id.clone(),
                                book_title: entry.title.clone(),
                                desktop_chapter: left.map_or(0, |p| p.spine as usize + 1),
                                cloud_chapter: incoming.locator.spine as usize + 1,
                                cloud_excerpt: incoming
                                    .passage
                                    .as_ref()
                                    .map(|p| p.excerpt.clone())
                                    .unwrap_or_default(),
                                cloud_place: incoming.clone(),
                            });
                        }
                        PlaceChange::Same | PlaceChange::Older => {}
                    }
                }

                if prefs.shelf
                    && let Some(meta) = &book.shelf
                {
                    if let Some(mut entry) = local_entry.clone() {
                        if let Some(title) = meta
                            .title
                            .as_deref()
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                            && entry.title != title
                        {
                            entry.title = title.to_owned();
                            let _ = app.history.record(entry.clone(), false);
                        }
                        if let Some(read) = meta.read {
                            if read && app.known.settings.read_book(book_id).is_none() {
                                app.known.settings.set_read(hanstat::known::ReadBook {
                                    id: book_id.clone(),
                                    korean: entry.stats.language.is_korean(),
                                    title: entry.title.clone(),
                                    read: now_secs,
                                    no_words: true,
                                    ..Default::default()
                                });
                                known_dirty = true;
                            } else if !read && app.known.settings.unset_read(book_id) {
                                known_dirty = true;
                            }
                        }
                    }
                    if let Some(series) = meta.series.as_deref().map(str::trim) {
                        let next = (!series.is_empty()).then(|| hanstat::series::Meta {
                            name: series.to_owned(),
                            index: meta.series_index_tenths.map_or(1.0, |t| t as f64 / 10.0),
                        });
                        crate::book_series::set_meta(book_id, next);
                    }
                }

                if prefs.saved_items
                    && !book.saved_items.is_empty()
                    && local_entry.is_some()
                    && android_lan::saved::merge_book(book_id, &book.saved_items).unwrap_or(false)
                {
                    saved_merged += 1;
                }
            }

            if prefs.sessions
                && !remote.sessions.is_empty()
                && let Ok(n) = reading_stats::merge_sync_sessions(&remote.sessions)
            {
                sessions_merged += n;
            }

            if (prefs.direction || prefs.typography || prefs.theme)
                && (remote.settings.direction.is_some()
                    || remote.settings.typography.is_some()
                    || remote.settings.theme.is_some())
            {
                let choice = SettingsChoice {
                    direction: prefs.direction,
                    typography: prefs.typography,
                    theme: prefs.theme,
                    ..Default::default()
                };
                let _ = crate::reader::apply_portable_settings(
                    ctx,
                    &remote.settings,
                    choice,
                    app.reader.as_mut(),
                );
            }

            if (prefs.dict_order || prefs.dict_enabled)
                && let Some(dict_cfg) = &remote.settings.dictionaries
                && android_lan::apply_dictionary_config(
                    dict_cfg,
                    prefs.dict_order,
                    prefs.dict_enabled,
                )
                .is_ok()
            {
                app.app_dict.reload_after_sync();
            }

            if prefs.vocabulary
                && let Some(vocab) = &remote.settings.vocabulary
                && vocab.any()
            {
                android_lan::merge_vocabulary_config(&mut app.known.settings, vocab);
                known_dirty = true;
                let lookups: Vec<_> = vocab
                    .lookups
                    .iter()
                    .map(|l| {
                        (
                            l.korean,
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
                vocab_merged = true;
            }

            if prefs.tracker
                && let Some(tracker) = remote.settings.tracker
            {
                let _ = reading_stats::apply_tracker_sync_settings(tracker);
            }

            if prefs.custom_columns
                && let Some(cols_sync) = &remote.settings.custom_columns
                && android_lan::merge_custom_columns_sync(&mut app.columns.cols, cols_sync)
            {
                let _ = app.columns.cols.save();
            }

            if prefs.skip_hapax
                && let Some(skip) = remote.settings.skip_hapax
                && app.settings.skip_hapax != skip
            {
                app.settings.skip_hapax = skip;
                let _ = app.settings.save();
            }
        }

        if known_dirty {
            app.known_changed(ctx);
        }
        let _ = revisions.save();
        self.conflicts = new_conflicts;
        self.remote_books = discovered_books.into_values().collect();

        let mut parts = Vec::new();
        if places_updated > 0 {
            parts.push(format!("{places_updated} position(s)"));
        }
        if sessions_merged > 0 {
            parts.push(format!("{sessions_merged} session(s)"));
        }
        if saved_merged > 0 {
            parts.push(format!("{saved_merged} book(s) notes"));
        }
        if vocab_merged {
            parts.push("vocabulary".to_owned());
        }
        if parts.is_empty() {
            if remotes.is_empty() {
                "Uploaded desktop snapshot (no other devices yet)".to_owned()
            } else {
                format!("Up to date ({} other device(s))", remotes.len())
            }
        } else {
            format!("Synced {}", parts.join(" · "))
        }
    }

    fn resolve_conflict(&mut self, book_id: &str, use_cloud: bool) {
        let Some(pos) = self.conflicts.iter().position(|c| c.book_id == book_id) else {
            return;
        };
        let conflict = self.conflicts.remove(pos);
        let mut revisions = Revisions::load();
        if use_cloud {
            let _ = revisions.accept(
                book_id,
                conflict.cloud_place.clone(),
                conflict.cloud_place.locator.source as usize,
            );
            self.status = Some(format!(
                "Applied cloud position for \"{}\".",
                conflict.book_title
            ));
        } else {
            revisions.adopt_base(book_id, &conflict.cloud_place.revision);
            self.status = Some(format!(
                "Kept desktop position for \"{}\".",
                conflict.book_title
            ));
        }
        let _ = revisions.save();
    }
}

fn book_format_for_path(path: &Path) -> Option<BookFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "epub" => Some(BookFormat::Epub),
        "txt" => Some(BookFormat::Txt),
        _ => None,
    }
}

fn format_age(unix_secs: u64) -> String {
    let diff = now_unix().saturating_sub(unix_secs);
    match diff {
        0..=45 => "just now".to_owned(),
        46..=3599 => format!("{}m ago", diff / 60),
        3600..=86399 => format!("{}h ago", diff / 3600),
        _ => format!("{}d ago", diff / 86400),
    }
}

enum DropboxErr {
    AuthExpired(String),
    Other(String),
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}

#[derive(Deserialize)]
struct OAuthTokenResp {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
}

fn wait_for_oauth_callback(listener: TcpListener, expected_state: &str) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                let _ = reader.read_line(&mut line);
                let path = line.split_whitespace().nth(1).unwrap_or("");
                if !path.starts_with("/callback") {
                    let _ =
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                let query = path.split_once('?').map_or("", |(_, q)| q);
                let params = parse_query(query);
                if let Some(err) = params.get("error") {
                    let body = format!(
                        "<html><body style='font-family:sans-serif;padding:2rem'><h2>Dropbox sign-in cancelled</h2><p>{err}</p></body></html>"
                    );
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    return Err(format!("Dropbox sign-in declined: {err}"));
                }
                let matched = params.get("state").map(String::as_str) == Some(expected_state);
                let html = if matched {
                    "<html><body style='font-family:sans-serif;padding:2rem'><h2>Signed in to 夜读</h2><p>You can close this browser tab and return to 夜读.</p></body></html>"
                } else {
                    "<html><body style='font-family:sans-serif;padding:2rem'><h2>Sign-in state mismatch</h2><p>Please try again from 夜读.</p></body></html>"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                    html.len(),
                    html
                );
                if !matched {
                    return Err("Dropbox OAuth state mismatch.".to_owned());
                }
                let code = params
                    .get("code")
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .ok_or_else(|| "Dropbox did not return an authorization code.".to_owned())?;
                return Ok(code);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("OAuth callback listener failed: {e}")),
        }
    }
    Err("Dropbox sign-in timed out. Please try again.".to_owned())
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let key = percent_decode_str(k).decode_utf8_lossy().into_owned();
            let val = percent_decode_str(&v.replace('+', " "))
                .decode_utf8_lossy()
                .into_owned();
            out.insert(key, val);
        }
    }
    out
}

fn exchange_oauth_code(
    agent: &ureq::Agent,
    code: &str,
    verifier: &str,
) -> Result<OAuthTokenResp, String> {
    let mut resp = agent
        .post(OAUTH_TOKEN_URL)
        .send_form([
            ("code", code),
            ("grant_type", "authorization_code"),
            ("client_id", APP_KEY),
            ("code_verifier", verifier),
            ("redirect_uri", DESKTOP_REDIRECT_URI),
        ])
        .map_err(|e| format!("Dropbox token exchange failed: {e}"))?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Could not read Dropbox response: {e}"))?;
    if !(200..300).contains(&status) {
        return Err(format!("Dropbox token exchange rejected (HTTP {status})."));
    }
    let parsed: OAuthTokenResp =
        serde_json::from_str(&body).map_err(|e| format!("Invalid Dropbox token response: {e}"))?;
    if parsed.refresh_token.is_empty() {
        return Err("Dropbox did not return an offline refresh token.".to_owned());
    }
    Ok(parsed)
}

fn refresh_access_token(agent: &ureq::Agent) -> Result<String, DropboxErr> {
    let refresh = TOKEN_SLOT
        .load()
        .map_err(DropboxErr::Other)?
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            DropboxErr::AuthExpired(
                "Dropbox sign-in is missing. Click Reconnect to sign in again.".to_owned(),
            )
        })?;
    let mut resp = agent
        .post(OAUTH_TOKEN_URL)
        .send_form([
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", APP_KEY),
        ])
        .map_err(|e| DropboxErr::Other(format!("Could not reach Dropbox: {e}")))?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| DropboxErr::Other(format!("Could not read Dropbox token response: {e}")))?;
    if status == 400 || status == 401 {
        return Err(DropboxErr::AuthExpired(
            "Dropbox authorization expired or was revoked. Click Reconnect.".to_owned(),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(DropboxErr::Other(format!(
            "Dropbox token refresh failed (HTTP {status})."
        )));
    }
    let parsed: OAuthTokenResp = serde_json::from_str(&body)
        .map_err(|e| DropboxErr::Other(format!("Invalid Dropbox token response: {e}")))?;
    Ok(parsed.access_token)
}

fn fetch_account_label(agent: &ureq::Agent, access_token: &str) -> Result<String, String> {
    let mut resp = agent
        .post("https://api.dropboxapi.com/2/users/get_current_account")
        .header("Authorization", &format!("Bearer {access_token}"))
        .send_empty()
        .map_err(|e| e.to_string())?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return Err("Could not fetch Dropbox account.".to_owned());
    }
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let val: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let name = val["name"]["display_name"].as_str().unwrap_or("");
    let email = val["email"].as_str().unwrap_or("");
    Ok(match (name.is_empty(), email.is_empty()) {
        (false, false) => format!("{name} ({email})"),
        (false, true) => name.to_owned(),
        (true, false) => email.to_owned(),
        (true, true) => "Dropbox account".to_owned(),
    })
}

fn list_folder_paths(
    agent: &ureq::Agent,
    access_token: &str,
    folder: &str,
) -> Result<Vec<String>, DropboxErr> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut resp = if let Some(c) = &cursor {
            agent
                .post("https://api.dropboxapi.com/2/files/list_folder/continue")
                .header("Authorization", &format!("Bearer {access_token}"))
                .header("Content-Type", "application/json")
                .send(serde_json::json!({ "cursor": c }).to_string())
        } else {
            agent
                .post("https://api.dropboxapi.com/2/files/list_folder")
                .header("Authorization", &format!("Bearer {access_token}"))
                .header("Content-Type", "application/json")
                .send(serde_json::json!({ "path": folder }).to_string())
        }
        .map_err(|e| DropboxErr::Other(format!("Dropbox list failed: {e}")))?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| DropboxErr::Other(e.to_string()))?;
        if status == 401 {
            return Err(DropboxErr::AuthExpired(
                "Dropbox authorization expired. Click Reconnect.".to_owned(),
            ));
        }
        if status == 409 && body.contains("not_found") {
            return Ok(out);
        }
        if !(200..300).contains(&status) {
            return Err(DropboxErr::Other(format!(
                "Dropbox list_folder failed (HTTP {status})."
            )));
        }
        let val: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| DropboxErr::Other(e.to_string()))?;
        if let Some(entries) = val["entries"].as_array() {
            for entry in entries {
                if entry[".tag"].as_str() == Some("file")
                    && let Some(p) = entry["path_display"].as_str()
                {
                    out.push(p.to_owned());
                }
            }
        }
        if val["has_more"].as_bool() == Some(true)
            && let Some(next) = val["cursor"].as_str()
        {
            cursor = Some(next.to_owned());
        } else {
            break;
        }
    }
    Ok(out)
}

fn dropbox_api_arg_header(val: &serde_json::Value) -> String {
    // Dropbox-API-Arg must be ASCII-safe JSON (escape non-ASCII chars as \uXXXX).
    let raw = val.to_string();
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

fn download_bytes(
    agent: &ureq::Agent,
    access_token: &str,
    path: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, DropboxErr> {
    let arg = dropbox_api_arg_header(&serde_json::json!({ "path": path }));
    let mut resp = agent
        .post("https://content.dropboxapi.com/2/files/download")
        .header("Authorization", &format!("Bearer {access_token}"))
        .header("Dropbox-API-Arg", &arg)
        .send_empty()
        .map_err(|e| DropboxErr::Other(format!("Dropbox download failed: {e}")))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err(DropboxErr::AuthExpired(
            "Dropbox authorization expired. Click Reconnect.".to_owned(),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(DropboxErr::Other(format!(
            "Dropbox download failed for {path} (HTTP {status})."
        )));
    }
    let mut out = Vec::new();
    let mut reader = resp.body_mut().as_reader().take(max_bytes + 1);
    reader
        .read_to_end(&mut out)
        .map_err(|e| DropboxErr::Other(format!("Could not read Dropbox download: {e}")))?;
    if out.len() as u64 > max_bytes {
        return Err(DropboxErr::Other(format!(
            "Dropbox file {path} exceeds size limit."
        )));
    }
    Ok(out)
}

fn upload_bytes(
    agent: &ureq::Agent,
    access_token: &str,
    path: &str,
    data: &[u8],
) -> Result<(), DropboxErr> {
    let arg = dropbox_api_arg_header(&serde_json::json!({
        "path": path,
        "mode": "overwrite",
        "autorename": false,
        "mute": true,
    }));
    let resp = agent
        .post("https://content.dropboxapi.com/2/files/upload")
        .header("Authorization", &format!("Bearer {access_token}"))
        .header("Dropbox-API-Arg", &arg)
        .header("Content-Type", "application/octet-stream")
        .send(data)
        .map_err(|e| DropboxErr::Other(format!("Dropbox upload failed: {e}")))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err(DropboxErr::AuthExpired(
            "Dropbox authorization expired. Click Reconnect.".to_owned(),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(DropboxErr::Other(format!(
            "Dropbox upload failed for {path} (HTTP {status})."
        )));
    }
    Ok(())
}

fn run_sync_worker(
    device_id: &str,
    local_state: &DeviceCloudState,
) -> Result<(Vec<DeviceCloudState>, BTreeSet<String>), DropboxErr> {
    let agent = http_agent();
    let access_token = refresh_access_token(&agent)?;

    let device_files = list_folder_paths(&agent, &access_token, DEVICES_FOLDER)?;
    let own_path = dropbox::device_state_path(device_id);
    let mut remotes = Vec::new();
    for path in device_files {
        if path.eq_ignore_ascii_case(&own_path) || !path.ends_with(".json") {
            continue;
        }
        if let Ok(bytes) = download_bytes(&agent, &access_token, &path, MAX_STATE_BYTES)
            && let Ok(parsed) = serde_json::from_slice::<DeviceCloudState>(&bytes)
            && dropbox::validate_device_state(&parsed).is_ok()
            && parsed.device_id != device_id
        {
            remotes.push(parsed);
        }
    }

    let book_paths = list_folder_paths(&agent, &access_token, BOOKS_FOLDER)?;
    let mut cloud_books = BTreeSet::new();
    for p in book_paths {
        if let Some(stem) = Path::new(&p).file_stem().and_then(|s| s.to_str())
            && lan::is_book_id(stem)
        {
            cloud_books.insert(stem.to_owned());
        }
    }

    let payload = serde_json::to_vec(local_state)
        .map_err(|e| DropboxErr::Other(format!("Could not encode Dropbox state: {e}")))?;
    upload_bytes(&agent, &access_token, &own_path, &payload)?;
    Ok((remotes, cloud_books))
}

fn upload_book_worker(book_id: &str, path: &Path, format: BookFormat) -> Result<(), DropboxErr> {
    let data = std::fs::read(path)
        .map_err(|e| DropboxErr::Other(format!("Could not read {}: {e}", path.display())))?;
    if data.is_empty() || data.len() as u64 > format.max_bytes() {
        return Err(DropboxErr::Other(
            "Book file exceeds the cloud sync size limit.".to_owned(),
        ));
    }
    let digest = hex_encode(&Sha256::digest(&data));
    if digest != book_id {
        return Err(DropboxErr::Other(
            "Book file changed on disk; re-open it before uploading.".to_owned(),
        ));
    }
    let agent = http_agent();
    let access_token = refresh_access_token(&agent)?;
    let remote = dropbox::cloud_book_path(book_id, format);
    upload_bytes(&agent, &access_token, &remote, &data)
}

fn download_book_worker(book: &RemoteBookEntry) -> Result<PathBuf, DropboxErr> {
    let agent = http_agent();
    let access_token = refresh_access_token(&agent)?;
    let remote = dropbox::cloud_book_path(&book.id, book.format);
    let data = download_bytes(&agent, &access_token, &remote, book.format.max_bytes())?;
    let digest = hex_encode(&Sha256::digest(&data));
    if digest != book.id {
        return Err(DropboxErr::Other(
            "Downloaded book failed SHA-256 verification.".to_owned(),
        ));
    }
    let dir = dropbox_dir().join("books");
    std::fs::create_dir_all(&dir)
        .map_err(|e| DropboxErr::Other(format!("{}: {e}", dir.display())))?;
    let safe_name: String = book
        .filename
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .take(80)
        .collect();
    let final_name = if safe_name.is_empty() {
        format!("{}.{}", &book.id[..12], book.format.extension())
    } else {
        safe_name
    };
    let dest = dir.join(final_name);
    let tmp = dir.join(format!("{}.part", &book.id[..12]));
    std::fs::write(&tmp, &data)
        .map_err(|e| DropboxErr::Other(format!("{}: {e}", tmp.display())))?;
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&tmp, &dest)
        .map_err(|e| DropboxErr::Other(format!("{}: {e}", dest.display())))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_arg_escapes_non_ascii_as_utf16_json() {
        let header = dropbox_api_arg_header(&serde_json::json!({ "path": "/books/雾渡.epub" }));
        assert!(header.is_ascii());
        assert!(header.contains("\\u96fe\\u6e21"));
    }

    #[test]
    fn parse_query_decodes_oauth_params() {
        let q = parse_query("code=abc%20123&state=xyz_9");
        assert_eq!(q.get("code").map(String::as_str), Some("abc 123"));
        assert_eq!(q.get("state").map(String::as_str), Some("xyz_9"));
    }
}

//! Live background Sync workers for the GPUI desktop app, using the exact
//! production protocols & on-disk formats shared with legacy desktop & Android:
//! 1. Android LAN sync via `hanstat::android_lan_core` (`yedu://pair?v=...`,
//!    persistent `android-lan/identity.json` & `android-lan/peers.json`, mDNS
//!    `_yedu._tcp.local.`, and TLS 1.3 `PersistentServer` / `Pairing`).
//! 2. Dropbox App Folder OAuth 2.0 PKCE + real cloud sync (`/devices/<id>.json`
//!    and `/books/`), storing the refresh token encrypted via `hanstat::secret::Slot`.

use crate::app::ReaderLayoutMode;
use crate::reader_state::ReaderPrefs;
use crate::store::YeduStore;
use hanstat::android_lan_core::peers::{DesktopIdentity, PairedPeer, PeerStore};
use hanstat::android_lan_core::revisions::Revisions;
use hanstat::android_lan_core::saved as lan_saved;
use hanstat::android_lan_core::server::{PersistentServer, ServerEvent};
use hanstat::android_lan_core::tombstones::LocalSyncTombstones;
use hanstat::android_lan_core::transport::{
    AppliedTransfer, Event as PairingEvent, LocalAssetOffer, LocalOffer, Pairing, PendingPeer,
    SessionInput,
};
use hanstat::library_columns::{Columns, Field, FieldType, HistCol, Value as ColValue};
use hanstat::reading_stats::{self, LeftAt};
use hanstat::secret::Slot;
use hanstat_reading_core::dropbox::{
    self, APP_KEY, AUDIO_FOLDER, BOOKS_FOLDER, CloudAudioPack, CloudBookState, CloudVoiceState,
    DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI, DEVICES_FOLDER, DeviceCloudState,
    MAX_CLOUD_AUDIO_PACK_BYTES, MAX_CLOUD_VOICE_BYTES, MAX_CLOUD_VOICES, OAUTH_TOKEN_URL,
    STATE_VERSION, VOICES_FOLDER,
};
use hanstat_reading_core::lan::{
    self, AudioFileOffer, BookFormat, BookOptions, Choice, CustomColumnDefSync, CustomColumnsSync,
    DictionaryConfig, DirectionSettings, LastingTalesSync, Offer, PeerSyncPrefs, PlaceChange,
    PortableSettings, Proposal, Receipt, SettingsChoice, ShelfMeta, ThemeSettings, TransferPlan,
    TypographySettings,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DROPBOX_SLOT: Slot = Slot {
    what: "Dropbox sync token",
    target: "Yedu/Dropbox",
    file: "dropbox-token.dpapi",
    entropy: b"yedu-dropbox-refresh-v1",
    service: "io.github.caocaochan.hanstat",
    account: "dropbox-refresh",
    purpose: "dropbox-sync",
    label: "Yedu Dropbox sync token",
};

struct ActiveSyncCtx {
    offered: Vec<Offer>,
    proposal: Proposal,
    expected: BTreeMap<String, Option<LeftAt>>,
}

/// Snapshot of desktop reader preferences exported during LAN sync.
#[derive(Clone)]
pub struct LanReaderState {
    pub layout: ReaderLayoutMode,
    pub theme_id: String,
    pub font_size: f32,
    pub line_height: f32,
    pub prefs: ReaderPrefs,
}

/// Side-effects returned by `LanSyncServer::poll` for `YeduApp` to apply on the UI thread.
#[derive(Default)]
pub struct LanPollOutcome {
    pub changed: bool,
    pub need_recompute: bool,
    pub need_dict_reload: bool,
    pub need_lt_reload: bool,
    pub need_bookmarks_reload: bool,
    pub need_saved_words_reload: bool,
    pub need_custom_themes_reload: bool,
    pub need_tts_reload: bool,
    pub import_paths: Vec<PathBuf>,
    pub deleted_book_ids: Vec<String>,
    pub reset_book_ids: Vec<String>,
    pub rekeyed_books: Vec<(String, String)>,
    pub new_conflicts: Vec<SyncConflict>,
    pub resolved_conflict_ids: Vec<String>,
    pub toast: Option<String>,
    pub applied_reader_settings: Option<(PortableSettings, SettingsChoice)>,
}

/// Per-category Unix millisecond timestamps persisted locally so bidirectional scalar
/// settings sync (LAN & Dropbox) uses last-write-wins without ping-pong overwrites.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct SettingsSyncTimestamps(pub lan::SettingsSyncTimestamps);

impl std::ops::Deref for SettingsSyncTimestamps {
    type Target = lan::SettingsSyncTimestamps;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SettingsSyncTimestamps {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

static SETTINGS_TS_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();

fn settings_ts_lock() -> std::sync::MutexGuard<'static, ()> {
    SETTINGS_TS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl SettingsSyncTimestamps {
    fn path() -> PathBuf {
        hanstat::models::app_dir().join("sync-settings-ts.json")
    }

    pub fn load() -> Self {
        let _g = settings_ts_lock();
        hanstat::saver::load_json(&Self::path()).unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn save(&self) {
        let _g = settings_ts_lock();
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = hanstat::saver::write(&Self::path(), bytes);
        }
    }

    /// Atomically reload, merge/mutate, and persist setting timestamps under a
    /// process-wide lock so background Dropbox sync never clobbers foreground UI bumps.
    pub fn update<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        let _g = settings_ts_lock();
        let mut ts: Self = hanstat::saver::load_json(&Self::path()).unwrap_or_default();
        let res = f(&mut ts);
        if let Ok(bytes) = serde_json::to_vec(&ts) {
            let _ = hanstat::saver::write(&Self::path(), bytes);
        }
        res
    }

    /// Merge adopted timestamps into the on-disk file using monotonic max per key.
    pub fn merge_and_save(&self) {
        Self::update(|disk| {
            for (k, &v) in &self.0.updated_at {
                disk.0.adopt(k, v);
            }
        });
    }

    #[allow(dead_code)]
    pub fn touch(&mut self, key: &str) {
        self.0.touch_at(key, now_unix_ms());
    }
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Record a local timestamp bump for one or more scalar setting categories.
pub fn touch_sync_settings(keys: &[&str]) {
    let now = now_unix_ms();
    SettingsSyncTimestamps::update(|ts| {
        for &k in keys {
            ts.0.touch_at(k, now);
        }
    });
}

/// Active Android LAN TLS 1.3 pairing & persistent sync controller using
/// the canonical `hanstat::android_lan_core` engine (`android-lan/identity.json`
/// & `android-lan/peers.json`).
pub struct LanSyncServer {
    pub identity: DesktopIdentity,
    pub peers: Arc<Mutex<PeerStore>>,
    pub persistent: Option<PersistentServer>,
    pub pairing: Option<Pairing>,
    pub ip: Ipv4Addr,
    pub cert_fingerprint: String,
    pub pairing_uri: String,
    pub word_code: String,
    pub pairing_port: u16,
    pub status: String,
    revisions: Revisions,
    active_auto: Option<ActiveSyncCtx>,
    active_pairing: Option<ActiveSyncCtx>,
    pending_peer: Option<PendingPeer>,
    pairing_offered: Vec<Offer>,
}

impl LanSyncServer {
    /// Load or create the persistent desktop identity and start the background
    /// persistent TLS 1.3 + mDNS listener whenever at least one Android device
    /// is paired (does NOT open a temporary QR pairing socket until requested).
    pub fn start_background() -> Result<Self, String> {
        let identity = DesktopIdentity::load_or_create()?;
        let peers = Arc::new(Mutex::new(PeerStore::load()));
        let ip = first_lan_ipv4_addr().unwrap_or(Ipv4Addr::LOCALHOST);
        let cert_fingerprint = identity.fingerprint.clone();

        let mut srv = Self {
            identity,
            peers,
            persistent: None,
            pairing: None,
            ip,
            cert_fingerprint,
            pairing_uri: String::new(),
            word_code: String::new(),
            pairing_port: lan::DEFAULT_PAIRING_PORT,
            status: format!("Ready on {ip}"),
            revisions: Revisions::load(),
            active_auto: None,
            active_pairing: None,
            pending_peer: None,
            pairing_offered: Vec::new(),
        };
        srv.ensure_persistent();
        Ok(srv)
    }

    pub fn ensure_persistent(&mut self) {
        let has_peers = self
            .peers
            .lock()
            .map(|p| p.has_active_peers())
            .unwrap_or(false);
        if has_peers && self.persistent.is_none() {
            match PersistentServer::start(
                self.identity.clone(),
                Arc::clone(&self.peers),
                hanstat::noop_repaint(),
            ) {
                Ok(ps) => {
                    self.status = format!(
                        "Listening on {}:{} (TLS 1.3 · mDNS active)",
                        self.ip, ps.port
                    );
                    self.persistent = Some(ps);
                }
                Err(e) => {
                    self.status = format!("LAN listener error: {e}");
                }
            }
        } else if !has_peers && self.persistent.is_some() {
            self.persistent = None;
            if self.pairing.is_none() {
                self.status = format!("Ready on {}", self.ip);
            }
        }
    }

    pub fn persistent_port(&self) -> u16 {
        self.persistent
            .as_ref()
            .map_or(lan::DEFAULT_PERSISTENT_PORT, |s| s.port)
    }

    /// Start (or restart) a QR pairing + initial sync session with a real desktop snapshot.
    pub fn start_pairing(
        &mut self,
        store: &YeduStore,
        reader: &LanReaderState,
        chosen_ip: Option<Ipv4Addr>,
    ) -> Result<(), String> {
        if let Some(ip) = chosen_ip {
            self.ip = ip;
        } else if self.ip.is_loopback()
            && let Some(lan_ip) = first_lan_ipv4_addr()
        {
            self.ip = lan_ip;
        }
        self.ensure_persistent();
        self.revisions = Revisions::load();
        let prefs = PeerSyncPrefs::default();
        let input = build_lan_snapshot(store, reader, &mut self.revisions, prefs, None);
        let _ = self.revisions.save();
        self.pairing_offered = input.offers.iter().map(|o| o.offer.clone()).collect();
        self.pending_peer = None;
        self.active_pairing = None;

        let persistent_port = self.persistent_port();
        let pairing = Pairing::start(
            self.ip,
            &self.identity,
            persistent_port,
            true,
            input.offers,
            input.settings,
            input.sessions,
            input.tombstones,
            input.shelf,
            input.books_dir,
            input.audio_dir,
            input.assets,
            hanstat::noop_repaint(),
        )?;
        self.pairing_uri = pairing.code.clone();
        self.word_code = pairing.word_code.clone();
        self.pairing_port = pairing.port;
        self.status = if let Some(ps) = &self.persistent {
            format!("Pairing ready on {} · auto-sync port {}", self.ip, ps.port)
        } else {
            format!("Pairing ready on {}", self.ip)
        };
        self.pairing = Some(pairing);
        Ok(())
    }

    pub fn paired_peers(&self) -> Vec<PairedPeer> {
        self.peers
            .lock()
            .map(|p| p.active_peers())
            .unwrap_or_default()
    }

    pub fn set_peer_prefs(&self, peer_id: &str, prefs: PeerSyncPrefs) -> Result<(), String> {
        let mut store = self.peers.lock().map_err(|_| "Peer lock poisoned")?;
        store.update_prefs(peer_id, prefs)
    }

    pub fn forget_peer(&mut self, peer_id: &str) -> Result<(), String> {
        let mut store = self.peers.lock().map_err(|_| "Peer lock poisoned")?;
        store.forget(peer_id)?;
        let has_active = store.has_active_peers();
        drop(store);
        if !has_active {
            self.persistent = None;
        }
        Ok(())
    }

    /// Poll both the persistent background LAN server and any active QR pairing session.
    /// Must be called periodically from the desktop event loop so Android sync requests
    /// receive snapshots, transfer plans, and receipts promptly.
    pub fn poll(
        &mut self,
        store: &mut YeduStore,
        make_reader: impl FnOnce() -> LanReaderState,
    ) -> LanPollOutcome {
        let mut out = LanPollOutcome::default();
        let mut reader_slot: Option<LanReaderState> = None;
        let mut make_reader = Some(make_reader);

        // 1. Drain PersistentServer events (automatic LAN sync from paired Android devices)
        let srv_events: Vec<ServerEvent> = match &self.persistent {
            Some(srv) => srv.events.try_iter().collect(),
            None => Vec::new(),
        };
        for event in srv_events {
            out.changed = true;
            match event {
                ServerEvent::NeedSnapshot { peer, reply } => {
                    let reader = reader_slot.get_or_insert_with(|| (make_reader.take().unwrap())());
                    self.status = format!("Syncing with {}…", peer.name);
                    self.revisions = Revisions::load();
                    let input =
                        build_lan_snapshot(store, reader, &mut self.revisions, peer.prefs, None);
                    let _ = self.revisions.save();
                    let offered = input.offers.iter().map(|o| o.offer.clone()).collect();
                    self.active_auto = Some(ActiveSyncCtx {
                        offered,
                        proposal: Proposal::default(),
                        expected: BTreeMap::new(),
                    });
                    let _ = reply.send(input);
                }
                ServerEvent::AutoReview {
                    peer,
                    proposal,
                    offered,
                    reply,
                } => {
                    let (plan, expected, conflicts, resolved) = build_transfer_plan(
                        store,
                        &mut self.revisions,
                        &proposal,
                        peer.prefs,
                        &peer.name,
                    );
                    out.new_conflicts.extend(conflicts);
                    out.resolved_conflict_ids.extend(resolved);
                    self.active_auto = Some(ActiveSyncCtx {
                        offered,
                        proposal: *proposal,
                        expected,
                    });
                    let _ = reply.send(plan);
                }
                ServerEvent::Applying {
                    peer_id,
                    peer_addr,
                    applied,
                    reply,
                } => {
                    let ctx_auto = self.active_auto.take();
                    let (offered, proposal_upload, expected) = match ctx_auto {
                        Some(a) => (a.offered, a.proposal.upload, a.expected),
                        None => (Vec::new(), Vec::new(), BTreeMap::new()),
                    };
                    let phone_places = applied.phone.places.clone();
                    let receipt = apply_lan_transfer(
                        store,
                        &mut self.revisions,
                        *applied,
                        &offered,
                        &proposal_upload,
                        &expected,
                        &mut out,
                    );
                    out.resolved_conflict_ids.extend(receipt.places.clone());
                    out.resolved_conflict_ids.extend(phone_places);
                    let _ = self
                        .peers
                        .lock()
                        .map(|mut p| p.mark_synced(&peer_id, &peer_addr));
                    let summary = format_sync_summary(&receipt);
                    self.status = format!("Synced with Android ({summary})");
                    out.toast = Some(format!("Android LAN sync complete · {summary}"));
                    let _ = reply.send(receipt);
                }
                ServerEvent::RemoteForget { peer_id } => {
                    let _ = self.peers.lock().map(|mut p| p.forget(&peer_id));
                    self.status = "A paired phone disconnected and was forgotten.".to_owned();
                    self.ensure_persistent();
                }
                ServerEvent::Status(msg) => {
                    self.status = msg;
                }
            }
        }

        // 2. Drain active QR Pairing session events (initial pairing + first sync)
        let pair_events: Vec<PairingEvent> = match &self.pairing {
            Some(p) => p.events.try_iter().collect(),
            None => Vec::new(),
        };
        for event in pair_events {
            out.changed = true;
            match event {
                PairingEvent::Connected => {
                    self.status = "Android phone connected — exchanging library…".to_owned();
                }
                PairingEvent::Paired(peer) => {
                    self.status = format!("Paired with {} — syncing…", peer.name);
                    self.pending_peer = Some(peer);
                }
                PairingEvent::Review { proposal, offered } => {
                    self.pairing_offered = offered.clone();
                    let peer_name = self
                        .pending_peer
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "Android".to_owned());
                    let prefs = PeerSyncPrefs::default();
                    let (plan, expected, conflicts, resolved) = build_transfer_plan(
                        store,
                        &mut self.revisions,
                        &proposal,
                        prefs,
                        &peer_name,
                    );
                    out.new_conflicts.extend(conflicts);
                    out.resolved_conflict_ids.extend(resolved);
                    self.active_pairing = Some(ActiveSyncCtx {
                        offered,
                        proposal: *proposal,
                        expected,
                    });
                    if let Some(p) = &self.pairing {
                        let _ = p.review.send(plan);
                    }
                    self.status = format!("Transferring sync data with {peer_name}…");
                }
                PairingEvent::Applying(applied) => {
                    let ctx_pair = self.active_pairing.take();
                    let (offered, proposal_upload, expected) = match ctx_pair {
                        Some(a) => (a.offered, a.proposal.upload, a.expected),
                        None => (self.pairing_offered.clone(), Vec::new(), BTreeMap::new()),
                    };
                    let phone_places = applied.phone.places.clone();
                    let receipt = apply_lan_transfer(
                        store,
                        &mut self.revisions,
                        *applied,
                        &offered,
                        &proposal_upload,
                        &expected,
                        &mut out,
                    );
                    out.resolved_conflict_ids.extend(receipt.places.clone());
                    out.resolved_conflict_ids.extend(phone_places);

                    if let Some(peer) = self.pending_peer.take() {
                        let peer_name = peer.name.clone();
                        let auto_prefs = PeerSyncPrefs::default();
                        let reg: Result<(), String> = match self.peers.lock() {
                            Ok(mut p) => {
                                p.register(peer.id, peer.name, peer.secret, peer.addr, auto_prefs)
                            }
                            Err(_) => Err("Peer lock poisoned".to_owned()),
                        };
                        match reg {
                            Ok(()) => {
                                self.ensure_persistent();
                                out.toast =
                                    Some(format!("Paired with {peer_name} for automatic LAN sync"));
                            }
                            Err(e) => {
                                self.status = format!("Could not save paired device: {e}");
                            }
                        }
                    }
                    if let Some(p) = &self.pairing {
                        let _ = p.applied.send(receipt);
                    }
                }
                PairingEvent::Done => {
                    self.pairing = None;
                    self.word_code.clear();
                    if let Some(ps) = &self.persistent {
                        self.status = format!(
                            "Paired & synced! Listening on {}:{} for automatic sync",
                            self.ip, ps.port
                        );
                    } else {
                        self.status = "Pairing sync finished!".to_owned();
                    }
                }
                PairingEvent::Error(err) => {
                    self.pairing = None;
                    self.word_code.clear();
                    self.status = format!("LAN sync error: {err}");
                    out.toast = Some(format!("LAN sync: {err}"));
                }
            }
        }

        // Refresh expired QR/code automatically if pairing timed out without connecting
        if let Some(p) = &self.pairing
            && Instant::now() >= p.expires
        {
            self.pairing = None;
            self.word_code.clear();
            self.status = "Pairing code expired — click Refresh to generate a new one".to_owned();
            out.changed = true;
        }

        out
    }

    pub fn status_text(&self) -> String {
        self.status.clone()
    }
}

fn format_sync_summary(receipt: &Receipt) -> String {
    let mut parts = Vec::new();
    if !receipt.stored.is_empty() {
        parts.push(format!("{} book(s)", receipt.stored.len()));
    }
    if receipt.audio_files > 0 {
        parts.push(format!("{} audio file(s)", receipt.audio_files));
    }
    if receipt.assets > 0 {
        parts.push(format!("{} asset(s)", receipt.assets));
    }
    if !receipt.places.is_empty() {
        parts.push(format!("{} position(s)", receipt.places.len()));
    }
    if receipt.sessions > 0 {
        parts.push(format!("{} session(s)", receipt.sessions));
    }
    if !receipt.saved_items.is_empty() {
        parts.push(format!("{} saved list(s)", receipt.saved_items.len()));
    }
    if parts.is_empty() {
        "up to date".to_owned()
    } else {
        parts.join(", ")
    }
}

struct ShelfBook {
    id: String,
    title: String,
    format: BookFormat,
    path: PathBuf,
}

fn collect_shelf(store: &YeduStore) -> Vec<ShelfBook> {
    let hist_path = hanstat::history::History::path();
    let books_dir = hanstat::books::dir_in(&hist_path);
    store
        .history
        .all()
        .filter_map(|book| {
            let path =
                hanstat::books::stored(&books_dir, &book.id).unwrap_or_else(|| book.path.clone());
            let format = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("epub") => BookFormat::Epub,
                Some("txt" | "text") => BookFormat::Txt,
                _ => return None,
            };
            if !lan::is_book_id(&book.id) {
                return None;
            }
            Some(ShelfBook {
                id: book.id.clone(),
                title: book.title.clone(),
                format,
                path,
            })
        })
        .collect()
}

fn export_portable_reader_settings(
    reader: &LanReaderState,
    choice: SettingsChoice,
) -> PortableSettings {
    let mut ps = PortableSettings {
        form_factor: Some("desktop".to_owned()),
        ..Default::default()
    };
    if choice.direction {
        ps.direction = Some(DirectionSettings {
            vertical: reader.layout == ReaderLayoutMode::Vertical,
            spread: reader.layout == ReaderLayoutMode::TwoPageSpread,
            continuous_scroll: reader.layout == ReaderLayoutMode::ContinuousScroll,
        });
    }
    if choice.typography {
        ps.typography = Some(TypographySettings {
            sans_default: reader.prefs.sans_default,
            font_size: reader.font_size.round().clamp(12.0, 48.0) as u16,
            line_spacing_hundredths: (reader.line_height * 100.0).round().clamp(110.0, 260.0)
                as u16,
            paragraph_spacing_hundredths: reader
                .prefs
                .paragraph_spacing
                .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
            margins_hundredths: (reader.prefs.margins * 100.0).round().clamp(40.0, 200.0) as u16,
        });
    }
    if choice.direction || choice.typography {
        ps.layout_by_form.insert(
            "desktop".to_owned(),
            lan::FormFactorLayoutSettings {
                font_size: reader.font_size.round().clamp(12.0, 48.0) as u16,
                margins_hundredths: (reader.prefs.margins * 100.0).round().clamp(40.0, 200.0)
                    as u16,
                spread: reader.layout == ReaderLayoutMode::TwoPageSpread,
                line_spacing_hundredths: (reader.line_height * 100.0).round().clamp(110.0, 260.0)
                    as u16,
                paragraph_spacing_hundredths: reader
                    .prefs
                    .paragraph_spacing
                    .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
                continuous_scroll: reader.layout == ReaderLayoutMode::ContinuousScroll,
            },
        );
    }
    if choice.theme {
        let custom_themes = crate::theme::load_custom_themes();
        let rth = crate::theme::resolve_reader_theme(&reader.theme_id, &custom_themes);
        ps.theme = Some(ThemeSettings {
            id: rth.id.to_owned(),
            dark: rth.dark,
            paper: format!("#{:06x}", rth.page),
            ink: format!("#{:06x}", rth.ink),
        });
    }
    ps
}

fn resolve_desktop_place(
    revisions: &mut Revisions,
    id: &str,
    path: &std::path::Path,
) -> Option<lan::Place> {
    if let Some(place) = revisions.get(id) {
        return Some(place);
    }
    let local = reading_stats::left_at(id)?;
    if local.source.is_some() {
        return None;
    }
    let input = hanstat::settings::Settings::load().inputs_for(path, Some(id));
    let epub = hanstat_reading_core::epub::Epub::open_bounded(path, input.encoding, input.language)
        .ok()?;
    let spine_path = epub.spine.get(local.spine as usize)?;
    let source = if local.offset == 0 {
        0u32
    } else {
        let ch = hanstat_reading_core::tree::build(
            &epub,
            spine_path,
            &mut hanstat_reading_core::tree::SheetCache::default(),
        );
        ch.source_for_counted_offset(local.offset as usize)
    };
    if reading_stats::update_place_source(id, local.spine, local.offset, source) {
        let _ = reading_stats::save();
    }
    revisions.get(id)
}

fn build_lan_snapshot(
    store: &YeduStore,
    reader: &LanReaderState,
    revisions: &mut Revisions,
    prefs: PeerSyncPrefs,
    grant: Option<lan::PairingGrant>,
) -> SessionInput {
    let _ = reading_stats::deduplicate_sessions_once();
    let shelf = collect_shelf(store);
    let tombstones = LocalSyncTombstones::load();
    let script_marks = crate::script_view::SavedState::load();
    let mut local = Vec::new();
    for book in &shelf {
        let bytes = if prefs.book_files {
            book.path
                .metadata()
                .ok()
                .map(|m| m.len())
                .filter(|&size| size > 0 && size <= book.format.max_bytes())
        } else {
            None
        };
        let place = if prefs.places {
            resolve_desktop_place(revisions, &book.id, &book.path)
        } else {
            None
        };
        let shelf_meta = if prefs.shelf {
            let ser = store.settings.book_series.get(&book.id);
            Some(ShelfMeta {
                title: Some(book.title.chars().take(250).collect()),
                series: ser.and_then(|s| s.series.clone()),
                series_index_tenths: ser.and_then(|s| s.series_index_tenths),
                read: Some(store.known.read_book(&book.id).is_some()),
                script: script_marks.mark(&book.id),
                title_at: store
                    .settings
                    .book_titles_updated
                    .get(&book.id)
                    .copied()
                    .unwrap_or(0),
                series_at: ser.map_or(0, |s| s.updated_at),
                series_cleared: ser.is_some_and(|s| s.series.is_none() && s.updated_at > 0),
            })
        } else {
            None
        };
        let saved_items = prefs
            .saved_items
            .then(|| lan_saved::load_book(&book.id))
            .filter(|items| !items.is_empty());
        let opt_ts = store
            .settings
            .book_inputs_updated
            .get(&book.id)
            .copied()
            .unwrap_or(0);
        let options = if prefs.shelf {
            let inp = store
                .settings
                .book_inputs
                .get(&book.id)
                .copied()
                .unwrap_or_default();
            if inp != hanstat::extract::InputOptions::default() || opt_ts > 0 {
                Some(BookOptions {
                    encoding: inp.encoding,
                    language: inp.language,
                    traditional: None,
                    updated_at: opt_ts,
                })
            } else {
                None
            }
        } else {
            None
        };
        let (audio_files, audio_paths) = if prefs.audio {
            let collected = crate::tts_engine::collect_book_audio_files(&book.id, &book.path);
            let mut offers_vec = Vec::new();
            let mut paths_map = BTreeMap::new();
            for (rel, path) in collected {
                if offers_vec.len() >= lan::MAX_AUDIO_FILES_PER_BOOK {
                    break;
                }
                if let Ok(meta) = path.metadata()
                    && meta.len() > 0
                    && meta.len() <= lan::MAX_AUDIO_FILE_BYTES
                {
                    offers_vec.push(AudioFileOffer {
                        path: rel.clone(),
                        bytes: meta.len(),
                    });
                    paths_map.insert(rel, path);
                }
            }
            (offers_vec, paths_map)
        } else {
            (Vec::new(), BTreeMap::new())
        };
        if bytes.is_none()
            && place.is_none()
            && options.is_none()
            && shelf_meta.is_none()
            && saved_items.is_none()
            && audio_files.is_empty()
        {
            continue;
        }
        let filename = book
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Book")
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
            .take(60)
            .collect();
        local.push(LocalOffer {
            offer: Offer {
                id: book.id.clone(),
                title: book.title.chars().take(250).collect(),
                filename,
                format: book.format,
                bytes,
                place,
                options,
                shelf: shelf_meta,
                saved_items,
                audio_files,
                added_at: tombstones.added_at(&book.id),
            },
            path: book.path.clone(),
            audio_paths,
        });
    }

    let ts = SettingsSyncTimestamps::load();
    let mut offered_settings = export_portable_reader_settings(
        reader,
        SettingsChoice {
            direction: prefs.direction,
            typography: prefs.typography,
            theme: prefs.theme,
            ..Default::default()
        },
    );
    if prefs.dict_order || prefs.dict_enabled {
        offered_settings.dictionaries = export_dictionary_config();
    }
    if prefs.vocabulary {
        offered_settings.vocabulary = export_vocabulary_config(&store.known);
    }
    if prefs.tracker {
        offered_settings.tracker = Some(reading_stats::export_tracker_sync_settings());
    }
    if prefs.custom_columns {
        offered_settings.custom_columns = export_custom_columns_sync(&store.columns);
    }
    if prefs.skip_hapax {
        offered_settings.skip_hapax = Some(store.settings.skip_hapax);
    }
    if prefs.studied_languages
        && (!store.settings.studied_languages.is_empty() || ts.get("studied_languages") > 0)
    {
        offered_settings.studied_languages = Some(store.settings.studied_language_tags());
    }
    if prefs.lastingtales {
        offered_settings.lastingtales =
            export_lastingtales_sync(&store.settings, ts.get("lastingtales"));
    }
    if prefs.saved_words
        && let Ok(sw) = crate::saved_words::export_sync()
        && sw.any()
    {
        offered_settings.saved_words = Some(sw);
    }
    if prefs.goal_history {
        let gh = reading_stats::export_goal_history_sync();
        if gh.any() {
            offered_settings.goal_history = Some(gh);
        }
    }
    if prefs.hidden_recent {
        let hr = reading_stats::export_hidden_recent_sync();
        if hr.any() {
            offered_settings.hidden_recent = Some(hr);
        }
    }
    if prefs.custom_themes {
        let ct = export_desktop_custom_themes();
        if ct.any() {
            offered_settings.custom_themes = Some(ct);
        }
    }
    if prefs.reading_plan {
        let book_langs: BTreeMap<String, String> = store
            .history
            .all()
            .map(|e| (e.id.clone(), e.stats.language.lang().tag().to_owned()))
            .collect();
        let rp = export_desktop_reading_plan(&book_langs);
        if rp.any() {
            offered_settings.reading_plan = Some(rp);
        }
    }
    if prefs.catalogues {
        let local_books_map: BTreeMap<String, (String, PathBuf)> = shelf
            .iter()
            .map(|b| (b.id.clone(), (b.title.clone(), b.path.clone())))
            .collect();
        let cats = load_desktop_catalogue_registry(&local_books_map);
        if cats.any() {
            offered_settings.catalogues = Some(cats);
        }
    }
    if prefs.reading_speeds {
        offered_settings.reading_speeds = Some(export_desktop_reading_speeds(
            &store.settings,
            ts.get("reading_speeds"),
        ));
    }
    if prefs.analysis_overrides {
        let ao = export_desktop_analysis_overrides(&store.settings);
        if ao.any() {
            offered_settings.analysis_overrides = Some(ao);
        }
    }
    if prefs.reader_prefs {
        offered_settings.reader_prefs =
            Some(export_desktop_reader_prefs(reader, ts.get("reader_prefs")));
    }
    if prefs.anki_settings {
        offered_settings.anki_config = export_desktop_anki_config(ts.get("anki_config"));
    }
    if prefs.popup_settings {
        offered_settings.popup_settings =
            Some(export_desktop_popup_settings(ts.get("popup_settings")));
    }
    if prefs.mascot_sound {
        offered_settings.mascot_sound = Some(export_desktop_mascot_sound(
            &store.settings,
            ts.get("mascot_sound"),
        ));
    }
    if prefs.column_layout {
        offered_settings.column_layout = Some(export_desktop_column_layout(
            &store.columns,
            ts.get("column_layout"),
        ));
    }
    if prefs.shortcuts {
        offered_settings.shortcuts = Some(export_desktop_shortcuts(
            &store.settings,
            ts.get("shortcuts"),
        ));
    }
    if prefs.dict_bundles {
        offered_settings.dict_manifest = export_desktop_dict_manifest(ts.get("dict_manifest"));
    }
    if prefs.tts_prefs {
        offered_settings.tts_prefs = Some(export_desktop_tts_prefs(ts.get("tts_prefs")));
    }
    if prefs.book_style_ratings {
        let ratings = export_desktop_book_style_ratings(&store.history);
        if ratings.any() {
            offered_settings.book_style_ratings = Some(ratings);
        }
    }
    if prefs.user_dict_overrides {
        let ud = export_desktop_user_dict_overrides();
        if ud.any() {
            offered_settings.user_dict_overrides = Some(ud);
        }
    }
    if prefs.app_appearance {
        offered_settings.app_appearance = Some(export_desktop_app_appearance(
            &store.settings,
            ts.get("app_appearance"),
        ));
    }
    offered_settings.updated_at = ts.0.updated_at;
    let offered_sessions = if prefs.sessions {
        reading_stats::export_sync_sessions()
    } else {
        Vec::new()
    };
    let shelf_map = shelf.into_iter().map(|b| (b.id, b.path)).collect();
    let local_assets = collect_desktop_lan_assets(prefs);
    SessionInput {
        offers: local,
        settings: offered_settings,
        sessions: offered_sessions,
        tombstones: tombstones.0.synced,
        shelf: shelf_map,
        books_dir: hanstat::books::dir_in(&hanstat::history::History::path()),
        audio_dir: hanstat::models::cache_dir().join("tts"),
        assets: local_assets,
        assets_dir: hanstat::models::app_dir(),
        grant,
    }
}

fn collect_desktop_lan_assets(prefs: PeerSyncPrefs) -> Vec<LocalAssetOffer> {
    let mut out = Vec::new();
    let app_dir = hanstat::models::app_dir();
    let tombstones = LocalSyncTombstones::load();
    let mut push_dir = |kind: &str, dir: PathBuf, exts: &[&str], max_bytes: u64| {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                if out.len() >= lan::MAX_LAN_ASSETS {
                    break;
                }
                let path = ent.path();
                if !path.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let Ok(meta) = ent.metadata() else {
                    continue;
                };
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                if tombstones.synced.is_asset_deleted(kind, name, mtime_ms) {
                    continue;
                }
                let ext = name
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if is_safe_asset_filename(name)
                    && exts.contains(&ext.as_str())
                    && meta.len() > 0
                    && meta.len() <= max_bytes
                {
                    out.push(LocalAssetOffer {
                        offer: lan::AssetOffer {
                            kind: kind.to_owned(),
                            name: name.to_owned(),
                            bytes: meta.len(),
                        },
                        path,
                    });
                }
            }
        }
    };
    if prefs.custom_fonts {
        push_dir(
            "font",
            app_dir.join("fonts"),
            &["ttf", "otf", "woff2", "ttc"],
            dropbox::MAX_CLOUD_FONT_BYTES,
        );
    }
    if prefs.vn_backgrounds {
        push_dir(
            "vn_bg",
            app_dir.join("vn-backgrounds"),
            &["jpg", "jpeg", "png", "webp"],
            dropbox::MAX_CLOUD_VN_BG_BYTES,
        );
    }
    if prefs.audio {
        push_dir(
            "voice",
            app_dir.join("voices"),
            &["voice"],
            dropbox::MAX_CLOUD_VOICE_BYTES,
        );
    }
    drop(push_dir);
    if prefs.mascot_sound && out.len() < lan::MAX_LAN_ASSETS {
        let sound = app_dir.join("goal-sound.opus");
        if let Ok(meta) = sound.metadata()
            && meta.len() > 0
            && meta.len() <= dropbox::MAX_CLOUD_GOAL_SOUND_BYTES
        {
            out.push(LocalAssetOffer {
                offer: lan::AssetOffer {
                    kind: "goal_sound".to_owned(),
                    name: "goal-sound.opus".to_owned(),
                    bytes: meta.len(),
                },
                path: sound,
            });
        }
    }
    if prefs.dict_bundles && out.len() < lan::MAX_LAN_ASSETS {
        let root = hanstat::dict::root();
        let stage = hanstat::models::cache_dir().join("lan-dict-stage");
        let _ = std::fs::create_dir_all(&stage);
        let mut seen_slugs = HashSet::new();
        for (entry, meta) in hanstat::dict::manage::list(&root).into_iter().take(24) {
            if out.len() >= lan::MAX_LAN_ASSETS {
                break;
            }
            let Some(m) = meta else {
                continue;
            };
            let title = m.title.trim();
            if title.is_empty() {
                continue;
            }
            let dir = root.join(&entry.id);
            let meta_path = dir.join(hanstat::dict::format::META);
            if !meta_path.is_file() {
                continue;
            }
            let slug = hanstat::android_lan_core::transport::dict_bundle_slug(title);
            let meta_mtime_ms = meta_path
                .metadata()
                .ok()
                .and_then(|md| md.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            if tombstones
                .synced
                .is_asset_deleted("dict", &slug, meta_mtime_ms)
            {
                continue;
            }
            if !seen_slugs.insert(slug.clone()) {
                continue;
            }
            let staged_zip = stage.join(&slug);
            let meta_mtime = meta_path.metadata().and_then(|md| md.modified()).ok();
            let cached_len = staged_zip
                .metadata()
                .ok()
                .filter(|md| {
                    md.len() > 0
                        && md.len() <= lan::MAX_LAN_ASSET_BYTES
                        && match (md.modified().ok(), meta_mtime) {
                            (Some(zm), Some(mm)) => zm >= mm,
                            _ => false,
                        }
                })
                .map(|md| md.len());
            let zip_bytes = match cached_len {
                Some(len) => Ok(len),
                None => hanstat::android_lan_core::transport::pack_dict_bundle_zip(
                    &dir,
                    &staged_zip,
                    lan::MAX_LAN_ASSET_BYTES,
                ),
            };
            if let Ok(bytes) = zip_bytes
                && bytes > 0
                && bytes <= lan::MAX_LAN_ASSET_BYTES
            {
                out.push(LocalAssetOffer {
                    offer: lan::AssetOffer {
                        kind: "dict_bundle".to_owned(),
                        name: slug,
                        bytes,
                    },
                    path: staged_zip,
                });
            }
        }
    }
    out
}

fn build_transfer_plan(
    store: &YeduStore,
    revisions: &mut Revisions,
    proposal: &Proposal,
    prefs: PeerSyncPrefs,
    peer_name: &str,
) -> (
    TransferPlan,
    BTreeMap<String, Option<LeftAt>>,
    Vec<SyncConflict>,
    Vec<String>,
) {
    let shelf = collect_shelf(store);
    let mut tombstones = LocalSyncTombstones::load();
    tombstones.merge_remote(&proposal.tombstones);
    let mut expected = BTreeMap::new();
    let mut upload = Vec::new();
    let mut conflicts = Vec::new();
    let mut resolved = Vec::new();

    for offer in &proposal.upload {
        let local = shelf.iter().find(|b| b.id == offer.id);
        let suppressed_new =
            local.is_none() && tombstones.is_auto_download_suppressed(&offer.id, offer.added_at);
        let deleted_local = local.is_some() && tombstones.should_delete_local_book(&offer.id);
        if suppressed_new || deleted_local {
            continue;
        }
        let place = match local {
            Some(book) => resolve_desktop_place(revisions, &offer.id, &book.path),
            None => revisions.get(&offer.id),
        };
        let left = reading_stats::left_at(&offer.id);
        expected.insert(offer.id.clone(), left);
        let file =
            prefs.book_files && offer.bytes.is_some() && local.is_none_or(|b| !b.path.is_file());
        let mut accept_place = false;
        let reset_ts = tombstones
            .synced
            .book_resets
            .get(&offer.id)
            .copied()
            .unwrap_or(0);
        if prefs.places
            && let Some(incoming) = &offer.place
            && (reset_ts == 0 || incoming.updated_at > reset_ts)
        {
            let mut change = lan::compare_places(place.as_ref(), incoming);
            if place.is_none() && left.is_some() {
                change = PlaceChange::Conflict;
            }
            if change == PlaceChange::Conflict && local.is_some() {
                conflicts.push(SyncConflict {
                    book_id: offer.id.clone(),
                    title: offer.title.clone(),
                    source_device: peer_name.to_owned(),
                    local_chapter: left.map_or(0, |p| p.spine as usize + 1),
                    remote_chapter: incoming.locator.spine as usize + 1,
                    remote_place: incoming.clone(),
                });
            } else {
                if change == PlaceChange::Same {
                    resolved.push(offer.id.clone());
                }
                accept_place = matches!(change, PlaceChange::Apply | PlaceChange::Same)
                    && (local.is_some() || file);
            }
        }
        let missing_audio: Vec<String> =
            if prefs.audio && !offer.audio_files.is_empty() && (local.is_some() || file) {
                let existing_audio = local
                    .map(|b| crate::tts_engine::collect_book_audio_files(&offer.id, &b.path))
                    .unwrap_or_default();
                let offer_ts = offer
                    .added_at
                    .max(offer.place.as_ref().map_or(0, |p| p.updated_at));
                offer
                    .audio_files
                    .iter()
                    .filter(|af| {
                        !tombstones
                            .synced
                            .is_audio_deleted(&offer.id, &af.path, offer_ts)
                            && existing_audio
                                .get(&af.path)
                                .and_then(|p| p.metadata().ok())
                                .is_none_or(|m| m.len() != af.bytes)
                    })
                    .map(|af| af.path.clone())
                    .collect()
            } else {
                Vec::new()
            };
        let choice = Choice {
            id: offer.id.clone(),
            file,
            place: accept_place,
            options: prefs.shelf && offer.options.is_some() && (local.is_some() || file),
            shelf: prefs.shelf && offer.shelf.is_some() && (local.is_some() || file),
            saved_items: prefs.saved_items
                && offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
            audio_files: missing_audio,
        };
        if choice.selected() {
            upload.push(choice);
        }
    }

    let local_ts = SettingsSyncTimestamps::load();
    let inc_ts = &proposal.upload_settings.updated_at;
    let allowed_settings = prefs.settings_choice();
    let download_settings = SettingsChoice {
        direction: proposal.download_settings.direction && allowed_settings.direction,
        typography: proposal.download_settings.typography && allowed_settings.typography,
        theme: proposal.download_settings.theme && allowed_settings.theme,
        dict_order: proposal.download_settings.dict_order && allowed_settings.dict_order,
        dict_enabled: proposal.download_settings.dict_enabled && allowed_settings.dict_enabled,
        vocabulary: proposal.download_settings.vocabulary && allowed_settings.vocabulary,
        tracker: proposal.download_settings.tracker && allowed_settings.tracker,
        custom_columns: proposal.download_settings.custom_columns
            && allowed_settings.custom_columns,
        skip_hapax: proposal.download_settings.skip_hapax && allowed_settings.skip_hapax,
        lastingtales: proposal.download_settings.lastingtales && allowed_settings.lastingtales,
        studied_languages: proposal.download_settings.studied_languages
            && allowed_settings.studied_languages,
        reading_plan: proposal.download_settings.reading_plan && allowed_settings.reading_plan,
        analysis_overrides: proposal.download_settings.analysis_overrides
            && allowed_settings.analysis_overrides,
        hidden_recent: proposal.download_settings.hidden_recent && allowed_settings.hidden_recent,
        goal_history: proposal.download_settings.goal_history && allowed_settings.goal_history,
        custom_themes: proposal.download_settings.custom_themes && allowed_settings.custom_themes,
        catalogues: proposal.download_settings.catalogues && allowed_settings.catalogues,
        anki_settings: proposal.download_settings.anki_settings && allowed_settings.anki_settings,
        popup_settings: proposal.download_settings.popup_settings
            && allowed_settings.popup_settings,
        reader_prefs: proposal.download_settings.reader_prefs && allowed_settings.reader_prefs,
        reading_speeds: proposal.download_settings.reading_speeds
            && allowed_settings.reading_speeds,
        saved_words: proposal.download_settings.saved_words && allowed_settings.saved_words,
        mascot_sound: proposal.download_settings.mascot_sound && allowed_settings.mascot_sound,
        column_layout: proposal.download_settings.column_layout && allowed_settings.column_layout,
        shortcuts: proposal.download_settings.shortcuts && allowed_settings.shortcuts,
        dict_manifest: proposal.download_settings.dict_manifest && allowed_settings.dict_manifest,
        tts_prefs: proposal.download_settings.tts_prefs && allowed_settings.tts_prefs,
        book_style_ratings: proposal.download_settings.book_style_ratings
            && allowed_settings.book_style_ratings,
        user_dict_overrides: proposal.download_settings.user_dict_overrides
            && allowed_settings.user_dict_overrides,
        app_appearance: proposal.download_settings.app_appearance
            && allowed_settings.app_appearance,
    };
    let take_scalar = |key: &str, allowed: bool, present: bool, downloaded: bool| -> bool {
        if !allowed || !present || downloaded {
            return false;
        }
        let rts = inc_ts.get(key).copied().unwrap_or(0);
        // Untouched remote setting (rts == 0) only applies when local_ts == 0;
        // otherwise incoming must be strictly newer than local.
        local_ts.should_apply(key, rts)
    };
    let upload_settings = SettingsChoice {
        direction: take_scalar(
            "direction",
            allowed_settings.direction,
            proposal.upload_settings.direction.is_some(),
            download_settings.direction,
        ),
        typography: take_scalar(
            "typography",
            allowed_settings.typography,
            proposal.upload_settings.typography.is_some(),
            download_settings.typography,
        ),
        theme: take_scalar(
            "theme",
            allowed_settings.theme,
            proposal.upload_settings.theme.is_some(),
            download_settings.theme,
        ),
        dict_order: take_scalar(
            "dict_order",
            allowed_settings.dict_order,
            proposal.upload_settings.dictionaries.is_some(),
            download_settings.dict_order,
        ),
        dict_enabled: take_scalar(
            "dict_enabled",
            allowed_settings.dict_enabled,
            proposal.upload_settings.dictionaries.is_some(),
            download_settings.dict_enabled,
        ),
        vocabulary: allowed_settings.vocabulary && proposal.upload_settings.vocabulary.is_some(),
        tracker: take_scalar(
            "tracker",
            allowed_settings.tracker,
            proposal.upload_settings.tracker.is_some(),
            download_settings.tracker,
        ),
        custom_columns: allowed_settings.custom_columns
            && proposal.upload_settings.custom_columns.is_some(),
        skip_hapax: take_scalar(
            "skip_hapax",
            allowed_settings.skip_hapax,
            proposal.upload_settings.skip_hapax.is_some(),
            download_settings.skip_hapax,
        ),
        lastingtales: allowed_settings.lastingtales
            && proposal.upload_settings.lastingtales.is_some(),
        studied_languages: take_scalar(
            "studied_languages",
            allowed_settings.studied_languages,
            proposal.upload_settings.studied_languages.is_some(),
            download_settings.studied_languages,
        ),
        reading_plan: allowed_settings.reading_plan
            && proposal.upload_settings.reading_plan.is_some(),
        analysis_overrides: allowed_settings.analysis_overrides
            && proposal.upload_settings.analysis_overrides.is_some(),
        hidden_recent: allowed_settings.hidden_recent
            && proposal.upload_settings.hidden_recent.is_some(),
        goal_history: allowed_settings.goal_history
            && proposal.upload_settings.goal_history.is_some(),
        custom_themes: allowed_settings.custom_themes
            && proposal.upload_settings.custom_themes.is_some(),
        catalogues: allowed_settings.catalogues && proposal.upload_settings.catalogues.is_some(),
        anki_settings: take_scalar(
            "anki_config",
            allowed_settings.anki_settings,
            proposal.upload_settings.anki_config.is_some(),
            download_settings.anki_settings,
        ),
        popup_settings: take_scalar(
            "popup_settings",
            allowed_settings.popup_settings,
            proposal.upload_settings.popup_settings.is_some(),
            download_settings.popup_settings,
        ),
        reader_prefs: take_scalar(
            "reader_prefs",
            allowed_settings.reader_prefs,
            proposal.upload_settings.reader_prefs.is_some(),
            download_settings.reader_prefs,
        ),
        reading_speeds: take_scalar(
            "reading_speeds",
            allowed_settings.reading_speeds,
            proposal.upload_settings.reading_speeds.is_some(),
            download_settings.reading_speeds,
        ),
        saved_words: allowed_settings.saved_words && proposal.upload_settings.saved_words.is_some(),
        mascot_sound: take_scalar(
            "mascot_sound",
            allowed_settings.mascot_sound,
            proposal.upload_settings.mascot_sound.is_some(),
            download_settings.mascot_sound,
        ),
        column_layout: take_scalar(
            "column_layout",
            allowed_settings.column_layout,
            proposal.upload_settings.column_layout.is_some(),
            download_settings.column_layout,
        ),
        shortcuts: take_scalar(
            "shortcuts",
            allowed_settings.shortcuts,
            proposal
                .upload_settings
                .shortcuts
                .as_ref()
                .and_then(lan::ShortcutsSync::effective_desktop)
                .is_some(),
            download_settings.shortcuts,
        ),
        dict_manifest: take_scalar(
            "dict_manifest",
            allowed_settings.dict_manifest,
            proposal.upload_settings.dict_manifest.is_some(),
            download_settings.dict_manifest,
        ),
        tts_prefs: take_scalar(
            "tts_prefs",
            allowed_settings.tts_prefs,
            proposal.upload_settings.tts_prefs.is_some(),
            download_settings.tts_prefs,
        ),
        book_style_ratings: allowed_settings.book_style_ratings
            && proposal.upload_settings.book_style_ratings.is_some(),
        user_dict_overrides: allowed_settings.user_dict_overrides
            && proposal.upload_settings.user_dict_overrides.is_some(),
        app_appearance: take_scalar(
            "app_appearance",
            allowed_settings.app_appearance,
            proposal.upload_settings.app_appearance.is_some(),
            download_settings.app_appearance,
        ),
    };
    let asset_allowed = |kind: &str| match kind {
        "font" => prefs.custom_fonts,
        "vn_bg" => prefs.vn_backgrounds,
        "goal_sound" => prefs.mascot_sound,
        "voice" => prefs.audio,
        "dict_bundle" => prefs.dict_bundles,
        _ => false,
    };
    let download_assets: Vec<String> = proposal
        .download_assets
        .iter()
        .filter(|k| {
            k.split_once('/')
                .is_some_and(|(kind, _)| asset_allowed(kind))
        })
        .cloned()
        .collect();
    let local_asset_keys: HashMap<String, u64> = collect_desktop_lan_assets(prefs)
        .into_iter()
        .map(|a| (a.offer.key(), a.offer.bytes))
        .collect();
    let upload_assets: Vec<String> = proposal
        .upload_assets
        .iter()
        .filter(|a| {
            asset_allowed(&a.kind)
                && if a.kind == "dict_bundle" {
                    !local_asset_keys.contains_key(&a.key())
                } else {
                    local_asset_keys
                        .get(&a.key())
                        .is_none_or(|&sz| sz != a.bytes)
                }
        })
        .map(lan::AssetOffer::key)
        .collect();
    let plan = TransferPlan {
        progress: prefs.progress_mask() & proposal.progress,
        download: proposal.download.clone(),
        upload,
        download_settings,
        upload_settings,
        download_sessions: prefs.sessions && proposal.download_sessions,
        upload_sessions: prefs.sessions && !proposal.upload_sessions.is_empty(),
        download_assets,
        upload_assets,
    };
    (plan, expected, conflicts, resolved)
}

fn apply_lan_transfer(
    store: &mut YeduStore,
    revisions: &mut Revisions,
    applied: AppliedTransfer,
    offered: &[Offer],
    proposal_upload: &[Offer],
    expected: &BTreeMap<String, Option<LeftAt>>,
    out: &mut LanPollOutcome,
) -> Receipt {
    let AppliedTransfer {
        plan,
        files,
        phone,
        errors,
        positions,
        options,
        shelf,
        saved_items,
        settings,
        sessions,
        tombstones: incoming_tombstones,
        audio_files_stored,
        assets_stored,
    } = applied;
    let mut desktop = Receipt {
        errors,
        audio_files: audio_files_stored,
        assets: assets_stored,
        ..Receipt::default()
    };
    if assets_stored > 0
        && plan
            .upload_assets
            .iter()
            .any(|k| k.starts_with("dict_bundle/"))
    {
        out.need_dict_reload = true;
    }

    let mut tombstones = LocalSyncTombstones::load();
    let prev_stats_reset = tombstones.synced.stats_reset_at;
    let prev_book_resets = tombstones.synced.book_resets.clone();
    let mut tombstones_dirty = tombstones.merge_remote(&incoming_tombstones);

    // Apply incoming book resets & global stats reset before merging new sessions/places.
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
            }
            if pruned_sessions || cleared_place {
                stats_pruned = true;
                out.reset_book_ids.push(bid.clone());
            }
        }
    }
    if stats_pruned {
        let _ = reading_stats::save();
        out.need_recompute = true;
    }

    // Apply incoming global book deletion tombstones to existing local books (Chinese & Korean).
    for entry in store.history.all() {
        if tombstones.should_delete_local_book(&entry.id) {
            out.deleted_book_ids.push(entry.id.clone());
        }
    }
    let deleted_set: HashSet<&str> = out.deleted_book_ids.iter().map(String::as_str).collect();

    // Apply incoming saved-item deletion tombstones.
    for (bid, del_map) in &tombstones.synced.deleted_saved_items {
        if lan_saved::prune_deleted(bid, del_map).unwrap_or(false) {
            out.need_bookmarks_reload = true;
        }
    }
    // Apply incoming single-session discard tombstones even if incoming sessions list is empty.
    if !tombstones.synced.deleted_sessions.is_empty()
        && reading_stats::prune_deleted_sessions(&tombstones.synced.deleted_sessions)
    {
        let _ = reading_stats::save();
        out.need_recompute = true;
    }
    // Apply incoming rekeyed_books tombstones locally.
    for (old_id, rk) in &tombstones.synced.rekeyed_books {
        if store.history.find(old_id).is_some() && old_id != &rk.new_id {
            out.rekeyed_books.push((old_id.clone(), rk.new_id.clone()));
            out.need_recompute = true;
        }
    }
    // Prune locally cached audio & synced assets superseded by incoming tombstones.
    prune_local_audio_for_tombstones(&tombstones.synced);
    if prune_local_assets_for_tombstones(&tombstones.synced) {
        out.need_dict_reload = true;
    }

    let offer_added_at: HashMap<&str, u64> = proposal_upload
        .iter()
        .map(|o| (o.id.as_str(), o.added_at))
        .collect();

    for book in files {
        let peer_added = offer_added_at.get(book.id.as_str()).copied().unwrap_or(0);
        if tombstones.is_auto_download_suppressed(&book.id, peer_added) {
            continue;
        }
        tombstones.record_book_synced_import(&book.id, peer_added);
        tombstones_dirty = true;
        if let Some(existing) = store.history.find(&book.id).cloned() {
            if existing.path.is_file() {
                desktop.stored.push(book.id);
                continue;
            }
            let mut entry = existing;
            entry.path = book.path;
            if let Err(e) = store.history.record(entry, false) {
                desktop.errors.push(e);
                continue;
            }
            out.need_recompute = true;
        } else {
            out.import_paths.push(book.path);
        }
        desktop.stored.push(book.id);
    }

    let mut options_failed = BTreeSet::new();
    for (id, opts) in options {
        let local_opts_ts = store
            .settings
            .book_inputs_updated
            .get(&id)
            .copied()
            .unwrap_or(0);
        if !lan::should_apply_scalar_setting(local_opts_ts, opts.updated_at) {
            desktop.options.push(id);
            continue;
        }
        let before = store
            .settings
            .book_inputs
            .get(&id)
            .copied()
            .unwrap_or_default();
        let before_ts = store.settings.book_inputs_updated.get(&id).copied();
        let input = hanstat::extract::InputOptions {
            encoding: opts.encoding,
            language: opts.language,
        };
        store.settings.set_inputs_for(&id, input);
        if opts.updated_at > 0 {
            store
                .settings
                .book_inputs_updated
                .insert(id.clone(), opts.updated_at);
        }
        match store.settings.save() {
            Ok(()) => desktop.options.push(id),
            Err(e) => {
                store.settings.set_inputs_for(&id, before);
                match before_ts {
                    Some(t) => {
                        store.settings.book_inputs_updated.insert(id.clone(), t);
                    }
                    None => {
                        store.settings.book_inputs_updated.remove(&id);
                    }
                }
                options_failed.insert(id);
                desktop.errors.push(e);
            }
        }
    }

    let mut known_dirty = false;
    let mut lan_settings_dirty = false;
    let now_secs = crate::store::now_unix();
    for (id, meta) in shelf {
        let mut applied_any = false;
        let mut failed = false;
        if meta.series.is_some() || meta.series_cleared {
            let local_ser_ts = store
                .settings
                .book_series
                .get(&id)
                .map_or(0, |s| s.updated_at);
            if lan::should_apply_scalar_setting(local_ser_ts, meta.series_at) {
                store.settings.book_series.insert(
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
                lan_settings_dirty = true;
                applied_any = true;
                out.need_recompute = true;
            }
        }
        if let Some(mut entry) = store.history.find(&id).cloned() {
            if let Some(title) = meta
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                && entry.title != title
            {
                let local_title_ts = store
                    .settings
                    .book_titles_updated
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                if lan::should_apply_scalar_setting(local_title_ts, meta.title_at) {
                    entry.title = title.to_owned();
                    match store.history.record(entry.clone(), false) {
                        Ok(_) => {
                            if meta.title_at > 0 {
                                store
                                    .settings
                                    .book_titles_updated
                                    .insert(id.clone(), meta.title_at);
                                lan_settings_dirty = true;
                            }
                            applied_any = true;
                            out.need_recompute = true;
                        }
                        Err(e) => {
                            desktop.errors.push(e);
                            failed = true;
                        }
                    }
                }
            }
            if let Some(mark) = meta.script
                && crate::script_view::SavedState::merge(&id, mark)
            {
                applied_any = true;
            }
            if let Some(read) = meta.read {
                // Shelf marks carry no time: `Some(false)` NEVER unsets a local read mark
                // (unmarking propagates exclusively via `unmarked_read` tombstones).
                if read
                    && store.known.read_book(&id).is_none()
                    && !tombstones.synced.unmarked_read.contains_key(&id)
                {
                    let mut rb = hanstat::known::ReadBook {
                        id: id.clone(),
                        title: entry.title.clone(),
                        read: now_secs,
                        no_words: true,
                        ..Default::default()
                    };
                    rb.set_lang(entry.stats.language.lang());
                    store.known.set_read(rb);
                    known_dirty = true;
                    applied_any = true;
                }
            }
        } else if let Some(true) = meta.read
            && store.known.read_book(&id).is_none()
            && !tombstones.synced.unmarked_read.contains_key(&id)
        {
            // Newly uploaded book awaiting background analysis: still record its read state now.
            store.known.set_read(hanstat::known::ReadBook {
                id: id.clone(),
                korean: false,
                title: meta.title.clone().unwrap_or_default(),
                read: now_secs,
                no_words: true,
                ..Default::default()
            });
            known_dirty = true;
            applied_any = true;
        }
        if !failed
            && (applied_any
                || meta.read.is_some()
                || meta.title.is_some()
                || meta.series.is_some()
                || meta.series_cleared)
        {
            desktop.shelf.push(id);
        }
    }
    if lan_settings_dirty && let Err(e) = store.settings.save() {
        desktop.errors.push(e);
    }

    for (id, items) in saved_items {
        if deleted_set.contains(id.as_str()) {
            continue;
        }
        let del_map = tombstones.synced.deleted_saved_items.get(&id);
        match lan_saved::merge_book_with_tombstones(&id, &items, del_map) {
            Ok(changed) => {
                if changed {
                    out.need_bookmarks_reload = true;
                }
                desktop.saved_items.push(id);
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.direction
        || plan.upload_settings.typography
        || plan.upload_settings.theme
        || plan.upload_settings.reader_prefs
    {
        desktop.settings.direction = plan.upload_settings.direction && settings.direction.is_some();
        desktop.settings.typography =
            plan.upload_settings.typography && settings.typography.is_some();
        desktop.settings.theme = plan.upload_settings.theme && settings.theme.is_some();
        desktop.settings.reader_prefs =
            plan.upload_settings.reader_prefs && settings.reader_prefs.is_some();
        out.applied_reader_settings = Some((settings.clone(), plan.upload_settings));
    }

    if (plan.upload_settings.dict_order || plan.upload_settings.dict_enabled)
        && let Some(dict_cfg) = &settings.dictionaries
    {
        match apply_dictionary_config(
            dict_cfg,
            plan.upload_settings.dict_order,
            plan.upload_settings.dict_enabled,
        ) {
            Ok(()) => {
                out.need_dict_reload = true;
                desktop.settings.dict_order = plan.upload_settings.dict_order;
                desktop.settings.dict_enabled = plan.upload_settings.dict_enabled;
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.vocabulary
        && let Some(vocab_cfg) = &settings.vocabulary
    {
        merge_vocabulary_config(&mut store.known, vocab_cfg);
        known_dirty = true;
        let lookups: Vec<_> = vocab_cfg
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
        if reading_stats::merge_lookups(&lookups) > 0
            && let Err(e) = reading_stats::save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.vocabulary = true;
    }

    // Read marks taken away on any device stay away, whichever source brought them.
    if tombstones.prune_unmarked_read(&mut store.known) {
        known_dirty = true;
    }
    if known_dirty {
        let _ = store.known.save();
        out.need_recompute = true;
    }

    // Dated goals first: the current goal then adds a day only if it differs.
    if plan.upload_settings.goal_history
        && let Some(ref gh) = settings.goal_history
    {
        match reading_stats::merge_goal_history_sync(gh) {
            Ok(changed) => {
                if changed {
                    out.need_recompute = true;
                }
                desktop.settings.goal_history = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.tracker
        && let Some(tracker) = settings.tracker
    {
        match reading_stats::apply_tracker_sync_settings(tracker) {
            Ok(()) => desktop.settings.tracker = true,
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.custom_columns
        && let Some(cols_sync) = &settings.custom_columns
    {
        if merge_custom_columns_sync(&mut store.columns, cols_sync) {
            if let Err(e) = store.columns.save() {
                desktop.errors.push(e);
            } else {
                desktop.settings.custom_columns = true;
            }
        } else {
            desktop.settings.custom_columns = true;
        }
    }

    if plan.upload_settings.skip_hapax
        && let Some(skip) = settings.skip_hapax
    {
        if store.settings.skip_hapax != skip {
            store.settings.skip_hapax = skip;
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.skip_hapax = true;
    }

    if plan.upload_settings.studied_languages
        && let Some(ref tags) = settings.studied_languages
    {
        let parsed = hanstat::settings::Settings::parse_studied_language_tags(tags);
        let rts = settings
            .updated_at
            .get("studied_languages")
            .copied()
            .unwrap_or(0);
        if (!parsed.is_empty() || rts > 0) && store.settings.studied_languages != parsed {
            store.settings.studied_languages = parsed.clone();
            store.settings.mark_languages_prompted(parsed);
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            }
        }
        desktop.settings.studied_languages = true;
    }

    if plan.upload_settings.lastingtales
        && let Some(lt_sync) = &settings.lastingtales
    {
        let mut ts = SettingsSyncTimestamps::load();
        match apply_lastingtales_sync(&mut store.settings, lt_sync, &mut ts) {
            Ok(lt_changed) => {
                if lt_changed {
                    out.need_lt_reload = true;
                }
                ts.merge_and_save();
                desktop.settings.lastingtales = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.saved_words
        && let Some(ref sw) = settings.saved_words
    {
        match crate::saved_words::merge_sync(sw) {
            Ok(changed) => {
                if changed {
                    out.need_saved_words_reload = true;
                }
                desktop.settings.saved_words = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.hidden_recent
        && let Some(ref hr) = settings.hidden_recent
    {
        match reading_stats::merge_hidden_recent_sync(hr) {
            Ok(_) => desktop.settings.hidden_recent = true,
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.custom_themes
        && let Some(ref ct) = settings.custom_themes
    {
        match merge_desktop_custom_themes(ct) {
            Ok(changed) => {
                if changed {
                    out.need_custom_themes_reload = true;
                }
                desktop.settings.custom_themes = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.reading_plan
        && let Some(ref rp) = settings.reading_plan
    {
        let book_langs: BTreeMap<String, String> = store
            .history
            .all()
            .map(|e| (e.id.clone(), e.stats.language.lang().tag().to_owned()))
            .collect();
        match merge_desktop_reading_plan(rp, &book_langs) {
            Ok(changed) => {
                if changed {
                    out.need_recompute = true;
                }
                desktop.settings.reading_plan = true;
            }
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.analysis_overrides
        && let Some(ref ao) = settings.analysis_overrides
    {
        let (changed, applied_opts) = merge_desktop_analysis_overrides(&mut store.settings, ao);
        if changed || !applied_opts.is_empty() {
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.analysis_overrides = true;
    }
    if plan.upload_settings.catalogues
        && let Some(ref cats) = settings.catalogues
    {
        let local_books_map: BTreeMap<String, (String, PathBuf)> = collect_shelf(store)
            .into_iter()
            .map(|b| (b.id, (b.title, b.path)))
            .collect();
        let mut merged_cats = load_desktop_catalogue_registry(&local_books_map);
        let (cats_changed, rekeys) = merged_cats.merge_with_rekeys(cats);
        if cats_changed {
            let _ = save_desktop_catalogue_registry(&merged_cats);
        }
        let now_ms = now_unix_ms();
        for (loser, winner) in rekeys {
            tombstones.record_book_rekeyed(&loser, &winner, now_ms);
            tombstones_dirty = true;
            if local_books_map.contains_key(&loser) {
                out.rekeyed_books.push((loser, winner));
                out.need_recompute = true;
            }
        }
        desktop.settings.catalogues = true;
    }
    if plan.upload_settings.reading_speeds
        && let Some(ref rs_sync) = settings.reading_speeds
    {
        apply_desktop_word_forms(&mut store.known, rs_sync);
        if apply_desktop_reading_speeds(&mut store.settings, rs_sync) {
            if let Err(e) = store.settings.save() {
                desktop.errors.push(e);
            } else {
                out.need_recompute = true;
            }
        }
        desktop.settings.reading_speeds = true;
    }
    if plan.upload_settings.anki_settings
        && let Some(ref anki_sync) = settings.anki_config
    {
        match apply_desktop_anki_config(anki_sync) {
            Ok(_) => desktop.settings.anki_settings = true,
            Err(e) => desktop.errors.push(e),
        }
    }
    if plan.upload_settings.popup_settings
        && let Some(ref pop_sync) = settings.popup_settings
    {
        if apply_desktop_popup_settings(pop_sync) {
            out.need_dict_reload = true;
        }
        desktop.settings.popup_settings = true;
    }
    if plan.upload_settings.mascot_sound
        && let Some(ref ms) = settings.mascot_sound
    {
        if apply_desktop_mascot_sound(&mut store.settings, ms)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.mascot_sound = true;
    }
    if plan.upload_settings.shortcuts
        && let Some(ref sc) = settings.shortcuts
    {
        if apply_desktop_shortcuts(&mut store.settings, sc)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.shortcuts = true;
    }
    if plan.upload_settings.column_layout
        && let Some(ref cl) = settings.column_layout
    {
        if apply_desktop_column_layout(&mut store.columns, cl)
            && let Err(e) = store.columns.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.column_layout = true;
    }
    if plan.upload_settings.tts_prefs
        && let Some(ref tp) = settings.tts_prefs
    {
        if apply_desktop_tts_prefs(tp) {
            out.need_tts_reload = true;
        }
        desktop.settings.tts_prefs = true;
    }
    if plan.upload_settings.book_style_ratings
        && let Some(ref ratings) = settings.book_style_ratings
    {
        if merge_desktop_book_style_ratings(ratings) {
            out.need_recompute = true;
        }
        desktop.settings.book_style_ratings = true;
    }
    if plan.upload_settings.user_dict_overrides
        && let Some(ref ud) = settings.user_dict_overrides
    {
        if merge_desktop_user_dict_overrides(ud) {
            out.need_recompute = true;
        }
        desktop.settings.user_dict_overrides = true;
    }
    if plan.upload_settings.app_appearance
        && let Some(ref app_app) = settings.app_appearance
    {
        if apply_desktop_app_appearance(&mut store.settings, app_app)
            && let Err(e) = store.settings.save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.app_appearance = true;
    }

    // Persist incoming scalar setting timestamps so subsequent syncs know what won.
    if !settings.updated_at.is_empty() {
        let mut ts = SettingsSyncTimestamps::load();
        for (choice_on, key) in [
            (desktop.settings.direction, "direction"),
            (desktop.settings.typography, "typography"),
            (
                desktop.settings.direction || desktop.settings.typography,
                "layout:desktop",
            ),
            (desktop.settings.theme, "theme"),
            (desktop.settings.dict_order, "dict_order"),
            (desktop.settings.dict_enabled, "dict_enabled"),
            (desktop.settings.tracker, "tracker"),
            (desktop.settings.skip_hapax, "skip_hapax"),
            (desktop.settings.studied_languages, "studied_languages"),
            (desktop.settings.anki_settings, "anki_config"),
            (desktop.settings.popup_settings, "popup_settings"),
            (desktop.settings.reader_prefs, "reader_prefs"),
            (desktop.settings.reading_speeds, "reading_speeds"),
            (desktop.settings.mascot_sound, "mascot_sound"),
            (desktop.settings.column_layout, "column_layout"),
            (desktop.settings.shortcuts, "shortcuts"),
            (desktop.settings.dict_manifest, "dict_manifest"),
            (desktop.settings.tts_prefs, "tts_prefs"),
            (desktop.settings.app_appearance, "app_appearance"),
        ] {
            if choice_on && let Some(&rts) = settings.updated_at.get(key) {
                ts.adopt(key, rts);
            }
        }
        ts.merge_and_save();
    }

    if plan.upload_sessions && !sessions.is_empty() {
        match reading_stats::merge_sync_sessions_with_tombstones(&sessions, &tombstones.synced) {
            Ok(count) => desktop.sessions = count as u32,
            Err(e) => desktop.errors.push(e),
        }
    }

    for (id, offset) in positions {
        if options_failed.contains(&id) || deleted_set.contains(id.as_str()) {
            continue;
        }
        let reset_ts = tombstones.synced.book_resets.get(&id).copied().unwrap_or(0);
        let same_as_expected = match (
            expected.get(&id).copied().flatten(),
            reading_stats::left_at(&id),
        ) {
            (Some(a), Some(b)) => a.same_location(b),
            (None, None) => true,
            _ => false,
        };
        if !same_as_expected {
            desktop
                .errors
                .push("A desktop reading position changed during sync and was kept.".to_owned());
            continue;
        }
        let incoming = proposal_upload
            .iter()
            .find(|book| book.id == id)
            .and_then(|book| book.place.clone());
        if let Some(place) = incoming {
            if reset_ts > 0 && place.updated_at <= reset_ts {
                continue;
            }
            match revisions.accept(&id, place, offset) {
                Ok(()) => desktop.places.push(id),
                Err(e) => desktop.errors.push(e),
            }
        }
    }

    if tombstones_dirty {
        let _ = tombstones.save();
    }

    for id in &phone.places {
        if plan
            .download
            .iter()
            .any(|pick| pick.place && &pick.id == id)
            && let Some(place) = offered
                .iter()
                .find(|book| &book.id == id)
                .and_then(|book| book.place.as_ref())
        {
            revisions.acknowledge(id, &place.revision);
        }
    }

    if let Err(e) = revisions.save() {
        desktop.errors.push(e);
    }
    store.rebuild_books_from_history();
    store.refresh_reading_summary();
    desktop
}

fn export_dictionary_config() -> Option<DictionaryConfig> {
    let root = hanstat::dict::root();
    let rows = hanstat::dict::manage::list(&root);
    let mut ordered_titles = Vec::new();
    let mut enabled_titles = Vec::new();
    for (entry, meta) in rows {
        let Some(title) = meta
            .map(|m| m.title.trim().to_owned())
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        if !ordered_titles.contains(&title) {
            ordered_titles.push(title.clone());
            if entry.enabled {
                enabled_titles.push(title);
            }
        }
    }
    (!ordered_titles.is_empty()).then_some(DictionaryConfig {
        ordered_titles,
        enabled_titles,
    })
}

fn apply_dictionary_config(
    cfg: &DictionaryConfig,
    apply_order: bool,
    apply_enabled: bool,
) -> Result<(), String> {
    let root = hanstat::dict::root();
    hanstat::dict::manage::apply_synced_config(
        &root,
        &cfg.ordered_titles,
        apply_enabled.then_some(cfg.enabled_titles.as_slice()),
        apply_order,
        apply_enabled,
    )
    .map(|_| ())
}

fn export_custom_columns_sync(cols: &Columns) -> Option<CustomColumnsSync> {
    if cols.fields.is_empty() && cols.deleted_fields.is_empty() && cols.value_updated.is_empty() {
        return None;
    }
    let valid_fids: HashSet<u32> = cols
        .fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS)
        .map(|f| f.id)
        .collect();
    let columns: Vec<CustomColumnDefSync> = cols
        .fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS)
        .map(|f| CustomColumnDefSync {
            id: f.id.to_string(),
            name: f.name.clone(),
            kind: f.ty.wire_kind().to_owned(),
            created_at: f.created_at,
            uid: f.uid.clone(),
            renamed_at: f.renamed_at,
        })
        .collect();
    let mut values = BTreeMap::new();
    let mut updated: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for (book_id, map) in &cols.values {
        if !lan::is_book_id(book_id) || values.len() >= lan::MAX_CUSTOM_COLUMN_BOOKS {
            continue;
        }
        let mut book_vals = BTreeMap::new();
        for (&fid, val) in map {
            if !valid_fids.contains(&fid) {
                continue;
            }
            let s = match val {
                ColValue::Text(t) => t.clone(),
                ColValue::Number(n) => format!("{n}"),
                ColValue::Yes(b) => b.to_string(),
                ColValue::Stars(n) => n.to_string(),
                ColValue::Date(days) => {
                    let (y, m, d) = reading_stats::civil(i64::from(*days));
                    format!("{y:04}-{m:02}-{d:02}")
                }
            };
            if !s.is_empty() {
                book_vals.insert(fid.to_string(), s);
            }
        }
        if !book_vals.is_empty() {
            values.insert(book_id.clone(), book_vals);
        }
    }
    for (book_id, ts_map) in &cols.value_updated {
        if !lan::is_book_id(book_id) || updated.len() >= lan::MAX_CUSTOM_COLUMN_BOOKS {
            continue;
        }
        let mut book_updated = BTreeMap::new();
        for (&fid, &ts) in ts_map {
            if ts > 0 && valid_fids.contains(&fid) {
                book_updated.insert(fid.to_string(), ts);
            }
        }
        if !book_updated.is_empty() {
            updated.insert(book_id.clone(), book_updated);
        }
    }
    let deleted_columns: BTreeMap<String, u64> = cols
        .deleted_fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS * 4)
        .filter(|(k, v)| !k.trim().is_empty() && **v > 0)
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    let sync = CustomColumnsSync {
        columns,
        values,
        updated,
        deleted_columns,
    };
    sync.any().then_some(sync)
}

fn parse_iso_date_days(s: &str) -> Option<i32> {
    let mut parts = s.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let date = jiff::civil::date(y as i16, m as i8, d as i8);
    let epoch = jiff::civil::date(1970, 1, 1);
    Some(epoch.until(date).ok()?.get_days())
}

pub fn merge_custom_columns_sync(cols: &mut Columns, incoming: &CustomColumnsSync) -> bool {
    let mut changed = false;

    let field_is_deleted = |f: &Field, del: &BTreeMap<String, u64>| -> bool {
        let eff_ts = f.created_at.max(f.renamed_at);
        if !f.uid.is_empty()
            && del
                .get(&f.uid)
                .copied()
                .is_some_and(|del_ts| del_ts > f.created_at)
        {
            return true;
        }
        del.get(&f.canonical_key())
            .copied()
            .is_some_and(|del_ts| del_ts > eff_ts)
    };

    // 1. Merge deleted-column tombstones (LWW max timestamp).
    for (key, &del_ts) in &incoming.deleted_columns {
        if key.trim().is_empty() || del_ts == 0 {
            continue;
        }
        let entry = cols.deleted_fields.entry(key.clone()).or_insert(0);
        if del_ts > *entry {
            *entry = del_ts;
            changed = true;
        }
    }

    // 2. Map, rename (by UID), or create incoming columns BEFORE pruning by old name,
    //    using canonical Unicode trim+lowercase matching for legacy peers.
    let mut id_map: HashMap<String, (u32, FieldType)> = HashMap::new();
    for def in &incoming.columns {
        let ty = match def.kind.as_str() {
            "text" => FieldType::Text,
            "number" => FieldType::Number,
            "bool" | "yesno" => FieldType::YesNo,
            "rating" => FieldType::Rating,
            "date" => FieldType::Date,
            _ => continue,
        };
        let clean_name = def.name.trim();
        if clean_name.is_empty() {
            continue;
        }
        let key = lan::canonical_column_key(ty.wire_kind(), clean_name);
        let eff_ts = def.created_at.max(def.renamed_at);
        if (!def.uid.is_empty()
            && cols
                .deleted_fields
                .get(&def.uid)
                .copied()
                .is_some_and(|del_ts| del_ts > def.created_at))
            || cols
                .deleted_fields
                .get(&key)
                .copied()
                .is_some_and(|del_ts| del_ts > eff_ts)
        {
            continue;
        }
        let matched = if !def.uid.is_empty() {
            cols.fields
                .iter_mut()
                .find(|f| !f.uid.is_empty() && f.uid == def.uid && f.ty == ty)
        } else {
            None
        };
        let matched = match matched {
            Some(f) => Some(f),
            None => cols
                .fields
                .iter_mut()
                .find(|f| f.ty == ty && f.canonical_key() == key),
        };
        if let Some(existing) = matched {
            if def.created_at > existing.created_at {
                existing.created_at = def.created_at;
                changed = true;
            }
            let adopt_uid = !def.uid.is_empty()
                && (existing.uid.is_empty()
                    || (def.uid < existing.uid && existing.canonical_key() == key));
            if adopt_uid {
                existing.uid = def.uid.clone();
                changed = true;
            }
            if def.renamed_at > existing.renamed_at {
                if existing.name != clean_name {
                    existing.name = clean_name.to_owned();
                }
                existing.renamed_at = def.renamed_at;
                changed = true;
            }
            id_map.insert(def.id.clone(), (existing.id, ty));
        } else {
            let new_id = cols.next_id;
            cols.next_id += 1;
            cols.fields.push(Field {
                id: new_id,
                name: clean_name.to_owned(),
                ty,
                created_at: def.created_at,
                uid: def.uid.clone(),
                renamed_at: def.renamed_at,
            });
            cols.order.push((HistCol::Field(new_id), true));
            id_map.insert(def.id.clone(), (new_id, ty));
            changed = true;
        }
    }

    // 2b. Prune local columns superseded by tombstones (after UID renames applied).
    let to_remove: Vec<u32> = cols
        .fields
        .iter()
        .filter(|f| field_is_deleted(f, &cols.deleted_fields))
        .map(|f| f.id)
        .collect();
    for fid in to_remove {
        cols.fields.retain(|f| f.id != fid);
        cols.order.retain(|(c, _)| *c != HistCol::Field(fid));
        for vals in cols.values.values_mut() {
            vals.remove(&fid);
        }
        for ts_map in cols.value_updated.values_mut() {
            ts_map.remove(&fid);
        }
        cols.values.retain(|_, v| !v.is_empty());
        cols.value_updated.retain(|_, v| !v.is_empty());
        cols.filters.retain(|(c, _)| *c != HistCol::Field(fid));
        cols.widths.remove(&HistCol::Field(fid));
        id_map.retain(|_, (mapped_fid, _)| *mapped_fid != fid);
        changed = true;
    }

    // 3. Merge cell values AND cell-clear timestamps (an `updated` entry with no `values` entry).
    let mut all_books: BTreeSet<&str> = BTreeSet::new();
    for bid in incoming.values.keys() {
        all_books.insert(bid.as_str());
    }
    for bid in incoming.updated.keys() {
        all_books.insert(bid.as_str());
    }
    for book_id in all_books {
        if !lan::is_book_id(book_id) {
            continue;
        }
        let inc_val_map = incoming.values.get(book_id);
        let inc_ts_map = incoming.updated.get(book_id);
        let mut raw_col_ids: BTreeSet<&str> = BTreeSet::new();
        if let Some(m) = inc_val_map {
            for k in m.keys() {
                raw_col_ids.insert(k.as_str());
            }
        }
        if let Some(m) = inc_ts_map {
            for k in m.keys() {
                raw_col_ids.insert(k.as_str());
            }
        }
        for raw_col_id in raw_col_ids {
            let Some(&(fid, ty)) = id_map.get(raw_col_id) else {
                continue;
            };
            let inc_ts = inc_ts_map
                .and_then(|m| m.get(raw_col_id))
                .copied()
                .unwrap_or(0);
            let local_ts = cols.value_updated_at(book_id, fid);
            let inc_val = inc_val_map
                .and_then(|m| m.get(raw_col_id))
                .and_then(|raw| match ty {
                    FieldType::Text => {
                        let t = raw.trim();
                        (!t.is_empty()).then(|| ColValue::Text(raw.clone()))
                    }
                    FieldType::Number => raw.trim().parse::<f64>().ok().map(ColValue::Number),
                    FieldType::YesNo => match raw.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" | "yes" => Some(ColValue::Yes(true)),
                        "false" | "0" | "no" => Some(ColValue::Yes(false)),
                        _ => None,
                    },
                    FieldType::Rating => raw
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|&n| (1..=5).contains(&n))
                        .map(ColValue::Stars),
                    FieldType::Date => parse_iso_date_days(raw.trim()).map(ColValue::Date),
                });
            let local_val = cols.value(book_id, fid);
            match lan::lww_custom_cell(
                local_val.is_some(),
                local_val.is_some() && local_val == inc_val.as_ref(),
                local_ts,
                inc_val.is_some(),
                inc_ts,
            ) {
                lan::CustomCellAction::Keep => {}
                lan::CustomCellAction::Set => {
                    cols.set_value_at(book_id, fid, inc_val, inc_ts);
                    changed = true;
                }
                lan::CustomCellAction::Clear => {
                    cols.set_value_at(book_id, fid, None, inc_ts);
                    changed = true;
                }
            }
        }
    }
    changed
}

fn export_vocabulary_config(known: &hanstat::known::Settings) -> Option<lan::VocabularyConfig> {
    export_vocabulary_config_with(
        known,
        hanstat::load_user_dict().0,
        reading_stats::all_lookups(),
    )
}

fn export_vocabulary_config_with(
    known: &hanstat::known::Settings,
    names_zh: Vec<String>,
    all_lookups: Vec<(hanstat_reading_core::lang::Lang, reading_stats::LookedUp)>,
) -> Option<lan::VocabularyConfig> {
    let mut lists = Vec::new();
    for list in &known.lists {
        lists.push(lan::VocabularyListSync {
            lang: Some(hanstat_reading_core::lang::Lang::Zh),
            name: list.name.clone(),
            korean: false,
            words: list.words.clone(),
            id: list.id.clone(),
            updated_at: list.updated_at,
            word_added: list.word_added.clone(),
            word_removed: list.word_removed.clone(),
        });
    }
    for list in &known.korean.lists {
        lists.push(lan::VocabularyListSync {
            lang: Some(hanstat_reading_core::lang::Lang::Ko),
            name: list.name.clone(),
            korean: true,
            words: list.words.clone(),
            id: list.id.clone(),
            updated_at: list.updated_at,
            word_added: list.word_added.clone(),
            word_removed: list.word_removed.clone(),
        });
    }
    let mut langs = std::collections::BTreeMap::new();
    for (tag, bucket) in &known.langs {
        let Some(lang) =
            hanstat_reading_core::lang::Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko())
        else {
            continue;
        };
        for list in &bucket.lists {
            lists.push(lan::VocabularyListSync {
                lang: Some(lang),
                name: list.name.clone(),
                korean: false,
                words: list.words.clone(),
                id: list.id.clone(),
                updated_at: list.updated_at,
                word_added: list.word_added.clone(),
                word_removed: list.word_removed.clone(),
            });
        }
        let sync_bucket = lan::VocabLangSync {
            levels: bucket.levels.clone(),
            marked: bucket.marked.clone(),
            unknown: bucket.unknown.clone(),
            names: bucket.names.clone(),
            taken_back: bucket.taken_back.clone(),
        };
        if !sync_bucket.is_empty() {
            langs.insert(lang.tag().to_owned(), sync_bucket);
        }
    }
    lists.truncate(lan::MAX_VOCAB_LISTS);
    let cfg = lan::VocabularyConfig {
        hsk2025: known.levels.clone(),
        hsk2021: known.hsk2021.clone(),
        hsk2: known.hsk2.clone(),
        tocfl: known.tocfl.clone(),
        korean_levels: known.korean.levels.clone(),
        marked_zh: known.marked.clone(),
        unknown_zh: known.unknown.clone(),
        names_zh,
        marked_ko: known.korean.marked.clone(),
        unknown_ko: known.korean.unknown.clone(),
        names_ko: known.korean.names.clone(),
        langs,
        lists,
        read_books: known
            .read
            .iter()
            .map(|b| lan::ReadBookSync {
                lang: Some(b.lang()),
                id: b.id.clone(),
                korean: b.korean,
                title: b.title.clone(),
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words.clone(),
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
            })
            .collect(),
        taken_back_zh: known.taken_back.clone(),
        taken_back_ko: known.korean.taken_back.clone(),
        lookups: all_lookups
            .into_iter()
            .take(lan::MAX_LOOKUPS)
            .map(|(lang, l)| lan::LookupSync {
                word: l.word,
                korean: lang.is_ko(),
                lang: Some(lang),
                count: l.count,
                first: l.first,
                last: l.last,
                book: l.book,
            })
            .collect(),
        level_states: known.sync_meta.level_states.clone(),
        word_states: known.sync_meta.word_states.clone(),
        name_states: known.sync_meta.name_states.clone(),
        taken_back_states: known.sync_meta.taken_back_states.clone(),
        deleted_lists: known.sync_meta.deleted_lists.clone(),
        lookup_removed: reading_stats::lookup_removed_snapshot(),
    };
    cfg.any().then_some(cfg)
}

pub fn merge_vocabulary_config(
    known: &mut hanstat::known::Settings,
    incoming: &lan::VocabularyConfig,
) {
    let (mut names_zh, _) = hanstat::load_user_dict();
    let names_zh_before = names_zh.clone();
    if merge_vocabulary_config_with(known, &mut names_zh, incoming) && names_zh != names_zh_before {
        let _ = hanstat::save_user_dict(&names_zh);
        crate::views::vocab_modal::invalidate_user_dict_cache();
    }
}

fn merge_vocabulary_config_with(
    known: &mut hanstat::known::Settings,
    names_zh: &mut Vec<String>,
    incoming: &lan::VocabularyConfig,
) -> bool {
    let mut current =
        export_vocabulary_config_with(known, names_zh.clone(), Vec::new()).unwrap_or_default();
    current.names_zh = names_zh.clone();
    if !current.merge(incoming) {
        return false;
    }
    known.levels = current.hsk2025;
    known.hsk2021 = current.hsk2021;
    known.hsk2 = current.hsk2;
    known.tocfl = current.tocfl;
    known.korean.levels = current.korean_levels;
    known.unknown = current.unknown_zh;
    known.marked = current.marked_zh;
    known.korean.unknown = current.unknown_ko;
    known.korean.marked = current.marked_ko;
    known.korean.names = current.names_ko;
    known.taken_back = current.taken_back_zh;
    known.korean.taken_back = current.taken_back_ko;
    known.sync_meta.level_states = current.level_states;
    known.sync_meta.word_states = current.word_states;
    known.sync_meta.name_states = current.name_states;
    known.sync_meta.taken_back_states = current.taken_back_states;
    known.sync_meta.deleted_lists = current.deleted_lists.clone();

    if !incoming.lookup_removed.is_empty()
        && reading_stats::merge_lookup_removed(&incoming.lookup_removed)
    {
        let _ = reading_stats::save();
    }

    for (tag, bucket) in current.langs {
        let Some(lang) =
            hanstat_reading_core::lang::Lang::from_code(&tag).filter(|l| !l.is_zh() && !l.is_ko())
        else {
            continue;
        };
        if let Some(dst) = known.lang_words_mut(lang) {
            dst.levels = bucket.levels;
            dst.unknown = bucket.unknown;
            dst.marked = bucket.marked;
            dst.names = bucket.names;
            dst.taken_back = bucket.taken_back;
        }
    }

    *names_zh = current.names_zh;

    let added: HashMap<String, usize> =
        known.read.iter().map(|b| (b.id.clone(), b.added)).collect();
    known.read = current
        .read_books
        .into_iter()
        .map(|b| {
            let lang = b.lang();
            let mut rb = hanstat::known::ReadBook {
                added: added.get(&b.id).copied().unwrap_or(0),
                id: b.id,
                title: b.title,
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words,
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
                ..Default::default()
            };
            rb.set_lang(lang);
            rb
        })
        .collect();

    // Remove locally deleted lists superseded by `deleted_lists` tombstones.
    let retain_list = |lang_tag: &str, l: &hanstat::known::WordList| -> bool {
        let del = &known.sync_meta.deleted_lists;
        let by_id = !l.id.is_empty()
            && del
                .get(&l.id)
                .copied()
                .is_some_and(|ts| ts > 0 && ts >= l.updated_at);
        let legacy_key = format!("{lang_tag}|{}", l.name.trim());
        let by_name = del
            .get(&legacy_key)
            .copied()
            .is_some_and(|ts| ts > 0 && ts >= l.updated_at);
        !(by_id || by_name)
    };
    known.lists.retain(|l| retain_list("zh", l));
    known.korean.lists.retain(|l| retain_list("ko", l));
    for (tag, bucket) in &mut known.langs {
        let t = tag.clone();
        bucket.lists.retain(|l| retain_list(&t, l));
    }

    for list in current.lists {
        let list_lang = list.lang();
        let target = match list_lang {
            hanstat_reading_core::lang::Lang::Zh => &mut known.lists,
            hanstat_reading_core::lang::Lang::Ko => &mut known.korean.lists,
            other => match known.lang_words_mut(other) {
                Some(w) => &mut w.lists,
                None => continue,
            },
        };
        let existing = if !list.id.is_empty() {
            target
                .iter_mut()
                .find(|l| !l.id.is_empty() && l.id == list.id)
        } else {
            None
        };
        let existing = match existing {
            Some(e) => Some(e),
            None => target.iter_mut().find(|l| l.name == list.name),
        };
        if let Some(existing) = existing {
            if !list.id.is_empty() && existing.id.is_empty() {
                existing.id = list.id;
            }
            if list.updated_at > existing.updated_at {
                existing.name = list.name;
                existing.updated_at = list.updated_at;
            }
            existing.words = list.words;
            existing.word_added = list.word_added;
            existing.word_removed = list.word_removed;
        } else {
            target.push(hanstat::known::WordList {
                name: list.name,
                path: PathBuf::new(),
                words: list.words,
                enabled: true,
                id: list.id,
                updated_at: list.updated_at,
                word_added: list.word_added,
                word_removed: list.word_removed,
            });
        }
    }
    true
}

#[cfg(feature = "lastingtales")]
fn export_lastingtales_sync(
    settings: &hanstat::settings::Settings,
    settings_updated_at: u64,
) -> Option<LastingTalesSync> {
    let lt_store = hanstat::lastingtales::store::Store::load();
    let mode_str = match settings.lastingtales.post_mode {
        hanstat::settings::LastingTalesPostMode::Manual => "manual",
        hanstat::settings::LastingTalesPostMode::OnBookClose => "on_book_close",
        hanstat::settings::LastingTalesPostMode::OnChapterFinish => "on_chapter_finish",
    };
    let sync = lt_store.export_sync(
        Some(mode_str.to_owned()),
        Some(settings.lastingtales.fetch_journeys_on_start),
        settings_updated_at,
    );
    sync.any().then_some(sync)
}

#[cfg(not(feature = "lastingtales"))]
fn export_lastingtales_sync(
    _settings: &hanstat::settings::Settings,
    _settings_updated_at: u64,
) -> Option<LastingTalesSync> {
    None
}

#[cfg(feature = "lastingtales")]
fn apply_lastingtales_sync(
    settings: &mut hanstat::settings::Settings,
    incoming: &LastingTalesSync,
    ts: &mut SettingsSyncTimestamps,
) -> Result<bool, String> {
    let mut lt_store = hanstat::lastingtales::store::Store::load();
    let mut changed = lt_store.merge_sync(incoming);
    if changed {
        lt_store.save()?;
    }
    if ts.should_apply("lastingtales", incoming.settings_updated_at) {
        let mut settings_dirty = false;
        if let Some(ref mode_str) = incoming.post_mode {
            let mode = match mode_str.as_str() {
                "on_book_close" => hanstat::settings::LastingTalesPostMode::OnBookClose,
                "on_chapter_finish" => hanstat::settings::LastingTalesPostMode::OnChapterFinish,
                _ => hanstat::settings::LastingTalesPostMode::Manual,
            };
            if settings.lastingtales.post_mode != mode {
                settings.lastingtales.post_mode = mode;
                settings_dirty = true;
            }
        }
        if let Some(fetch) = incoming.fetch_journeys_on_start
            && settings.lastingtales.fetch_journeys_on_start != fetch
        {
            settings.lastingtales.fetch_journeys_on_start = fetch;
            settings_dirty = true;
        }
        if settings_dirty {
            settings.save()?;
            changed = true;
        }
        ts.adopt("lastingtales", incoming.settings_updated_at);
    }
    Ok(changed)
}

#[cfg(not(feature = "lastingtales"))]
fn apply_lastingtales_sync(
    _settings: &mut hanstat::settings::Settings,
    _incoming: &LastingTalesSync,
    _ts: &mut SettingsSyncTimestamps,
) -> Result<bool, String> {
    Ok(false)
}

fn default_true_bool() -> bool {
    true
}

fn export_desktop_custom_themes() -> lan::CustomThemesSync {
    let themes = crate::theme::load_custom_themes();
    let meta = crate::theme::load_custom_themes_meta();
    let items = themes
        .into_iter()
        .map(|t| {
            let page_u32 = crate::theme::parse_hex_u32(&t.page).unwrap_or(0x1e1e2e);
            let r = ((page_u32 >> 16) & 0xff) as f32;
            let g = ((page_u32 >> 8) & 0xff) as f32;
            let b = (page_u32 & 0xff) as f32;
            let dark = (0.299 * r + 0.587 * g + 0.114 * b) < 128.0;
            let updated_at = meta.updated_at.get(&t.id).copied().unwrap_or(1).max(1);
            lan::CustomThemeSync {
                id: t.id,
                name: t.name,
                dark,
                page: t.page,
                desk: t.desk,
                bar: t.bar,
                ink: t.ink,
                text: t.text,
                subtle: t.subtle,
                muted: t.muted,
                accent: t.accent,
                yellow: t.yellow,
                cyan: t.cyan,
                red: t.red,
                orange: t.orange,
                words: t.words.to_vec(),
                updated_at,
            }
        })
        .collect();
    lan::CustomThemesSync {
        themes: items,
        deleted: meta.deleted,
    }
}

fn merge_desktop_custom_themes(incoming: &lan::CustomThemesSync) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_desktop_custom_themes();
    if !local.merge(incoming) {
        return Ok(false);
    }
    let mut next_meta = crate::theme::CustomThemesSyncMeta {
        updated_at: BTreeMap::new(),
        deleted: local.deleted.clone(),
    };
    let specs: Vec<crate::theme::CustomThemeSpec> = local
        .themes
        .into_iter()
        .map(|t| {
            next_meta
                .updated_at
                .insert(t.id.clone(), t.updated_at.max(1));
            let mut words = crate::theme::CustomThemeSpec::default().words;
            for (i, w) in t.words.into_iter().take(5).enumerate() {
                words[i] = w;
            }
            crate::theme::CustomThemeSpec {
                id: t.id,
                name: t.name,
                page: t.page,
                desk: t.desk,
                bar: t.bar,
                ink: t.ink,
                text: t.text,
                subtle: t.subtle,
                muted: t.muted,
                accent: t.accent,
                yellow: t.yellow,
                cyan: t.cyan,
                red: t.red,
                orange: t.orange,
                words,
            }
        })
        .collect();
    crate::theme::save_custom_themes_raw(&specs)?;
    let _ = crate::theme::save_custom_themes_meta(&next_meta);
    Ok(true)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct ReadingPlanMarksFile {
    excluded_by_lang: BTreeMap<String, BTreeMap<String, lan::BookBoolMark>>,
    manual_order: BTreeMap<String, lan::ManualOrderMark>,
    reinforce: BTreeMap<String, lan::ReinforceMark>,
}

fn reading_plan_marks_path() -> PathBuf {
    hanstat::models::app_dir().join("reading-plan-marks.json")
}

fn load_reading_plan_marks() -> ReadingPlanMarksFile {
    std::fs::read_to_string(reading_plan_marks_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_reading_plan_marks(m: &ReadingPlanMarksFile) {
    let p = reading_plan_marks_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(json) = serde_json::to_string_pretty(m) {
        let _ = std::fs::write(&p, json);
    }
}

fn export_desktop_reading_plan(book_langs: &BTreeMap<String, String>) -> lan::ReadingPlanSync {
    let (p, _) = hanstat::plan::Settings::load();
    let mut marks = load_reading_plan_marks();
    let mode = match p.mode {
        hanstat::plan::Mode::Read => "read",
        hanstat::plan::Mode::Study => "study",
    };
    let objective = match p.objective {
        hanstat::plan::Objective::Peak => "peak",
        hanstat::plan::Objective::Total => "total",
    };
    let now_ms = now_unix_ms().max(1);
    let left_out_set: HashSet<&str> = p.left_out.iter().map(String::as_str).collect();
    let mut marks_dirty = false;
    // Detect books newly un-excluded locally and record `value: false` tombstones.
    for lang_map in marks.excluded_by_lang.values_mut() {
        for (bid, mark) in lang_map.iter_mut() {
            if mark.value && !left_out_set.contains(bid.as_str()) {
                mark.value = false;
                mark.at = now_ms;
                marks_dirty = true;
            }
        }
    }
    let mut excluded = BTreeMap::new();
    for bid in &p.left_out {
        if !lan::is_book_id(bid) {
            continue;
        }
        let lang_tag = book_langs
            .get(bid)
            .cloned()
            .unwrap_or_else(|| "zh".to_owned());
        let lang_map = marks.excluded_by_lang.entry(lang_tag).or_default();
        let entry = lang_map.entry(bid.clone()).or_insert_with(|| {
            marks_dirty = true;
            lan::BookBoolMark {
                value: true,
                at: now_ms,
            }
        });
        if !entry.value {
            entry.value = true;
            entry.at = now_ms;
            marks_dirty = true;
        }
        excluded.insert(bid.clone(), *entry);
    }
    // Also mirror un-exclusion tombstones into flat `excluded` for older peers.
    for lang_map in marks.excluded_by_lang.values() {
        for (bid, &mark) in lang_map {
            excluded
                .entry(bid.clone())
                .and_modify(|cur| {
                    if mark.at > cur.at {
                        *cur = mark;
                    }
                })
                .or_insert(mark);
        }
    }
    if marks_dirty {
        save_reading_plan_marks(&marks);
    }
    let mut orders = lan::ReadingPlanSync {
        manual_order: marks.manual_order,
        reinforce: marks.reinforce,
        ..Default::default()
    };
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let order = p.manual_order(lang).cloned().unwrap_or_default();
        // An order from before changes were dated is older than any other.
        let first = (!order.is_empty()).then(|| lan::ReinforceMark {
            at: 1,
            ..Default::default()
        });
        if let Some(mark) = p.ordered.get(lang.tag()).copied().or(first) {
            orders.set_order(lang.tag(), &order, mark, |id| book_langs.get(id).cloned())
        }
    }
    lan::ReadingPlanSync {
        mode: mode.to_owned(),
        objective: objective.to_owned(),
        fixed_books: u32::from(p.fixed),
        target_pct_tenths: (p.target * 10.0).round().clamp(0.0, 1000.0) as u16,
        learn_words: p.learn as u32,
        incidental: p.incidental_on,
        lookahead: (p.lookahead * 10.0).round().clamp(0.0, 500.0) as u32,
        read_percent: p.read_percent,
        read_min_count: p.read_min_count,
        keep_series: p.keep_series,
        duchinese_out: p.duchinese_out != hanstat::plan::DuChineseOut::Nothing,
        settings_updated_at: SettingsSyncTimestamps::load().get("reading_plan"),
        excluded,
        excluded_by_lang: marks.excluded_by_lang,
        manual_order: orders.manual_order,
        reinforce: orders.reinforce,
    }
}

fn merge_desktop_reading_plan(
    incoming: &lan::ReadingPlanSync,
    book_langs: &BTreeMap<String, String>,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_desktop_reading_plan(book_langs);
    let changed = local.merge(incoming);
    let (mut p, _) = hanstat::plan::Settings::load();
    // Also without news: books can have arrived after their places did.
    let mut moved = false;
    for lang in hanstat_reading_core::lang::Lang::ALL {
        if let Some((order, mark)) = local.order(lang.tag(), |id| book_langs.get(id).cloned())
            && (p.manual_order(lang).map_or(&[][..], Vec::as_slice) != order
                || p.ordered.get(lang.tag()) != Some(&mark))
        {
            p.set_order(lang, order, mark);
            moved = true
        }
    }
    if !changed && !moved {
        return Ok(false);
    }
    if !local.mode.is_empty() {
        p.mode = if local.mode == "study" {
            hanstat::plan::Mode::Study
        } else {
            hanstat::plan::Mode::Read
        };
    }
    if !local.objective.is_empty() {
        p.objective = if local.objective == "total" || local.objective == "average" {
            hanstat::plan::Objective::Total
        } else {
            hanstat::plan::Objective::Peak
        };
    }
    p.fixed = local.fixed_books != 0;
    if local.target_pct_tenths > 0 {
        p.target = f64::from(local.target_pct_tenths) / 10.0;
    }
    if local.learn_words > 0 {
        p.learn = local.learn_words as usize;
    }
    p.incidental_on = local.incidental;
    // `lookahead` is encoded in tenths (0..=50 -> 0.0..=5.0x) on v4, or legacy 0..=5 integers.
    if local.lookahead > 0 {
        p.lookahead = if local.lookahead <= 5 {
            local.lookahead as f32
        } else {
            (local.lookahead as f32 / 10.0).clamp(0.0, 5.0)
        };
    }
    p.read_percent = local.read_percent.clamp(1, 100);
    p.read_min_count = local.read_min_count.max(1);
    p.keep_series = local.keep_series;
    p.duchinese_out = if local.duchinese_out {
        hanstat::plan::DuChineseOut::Articles
    } else {
        hanstat::plan::DuChineseOut::Nothing
    };
    let mut merged_marks: BTreeMap<String, lan::BookBoolMark> = local.excluded.clone();
    for lang_map in local.excluded_by_lang.values() {
        for (bid, &mark) in lang_map {
            merged_marks
                .entry(bid.clone())
                .and_modify(|cur| {
                    if mark.at > cur.at {
                        *cur = mark;
                    }
                })
                .or_insert(mark);
        }
    }
    for (bid, mark) in &merged_marks {
        if mark.value {
            if !p.left_out.contains(bid) {
                p.left_out.push(bid.clone());
            }
        } else {
            p.left_out.retain(|x| x != bid);
        }
    }
    save_reading_plan_marks(&ReadingPlanMarksFile {
        excluded_by_lang: local.excluded_by_lang.clone(),
        manual_order: local.manual_order.clone(),
        reinforce: local.reinforce.clone(),
    });
    if local.settings_updated_at > 0 {
        let mut ts = SettingsSyncTimestamps::load();
        ts.adopt("reading_plan", local.settings_updated_at);
        ts.merge_and_save();
    }
    p.save()?;
    Ok(true)
}

fn catalogue_sync_cache_path() -> PathBuf {
    hanstat::models::app_dir().join("catalogue-sync.json")
}

fn save_desktop_catalogue_registry(reg: &lan::CatalogueRegistrySync) -> Result<(), String> {
    let p = catalogue_sync_cache_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let json = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| e.to_string())
}

fn load_desktop_catalogue_registry(
    local_books: &BTreeMap<String, (String, PathBuf)>,
) -> lan::CatalogueRegistrySync {
    let mut reg: lan::CatalogueRegistrySync = std::fs::read_to_string(catalogue_sync_cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let dc = hanstat::duchinese_core::store::Records::load();
    for rec in &dc.books {
        let Some((book_id, _)) = local_books.iter().find(|(_, (_, p))| {
            p == &rec.path
                || (p.exists()
                    && rec.path.exists()
                    && std::fs::canonicalize(p).ok() == std::fs::canonicalize(&rec.path).ok())
        }) else {
            continue;
        };
        if !lan::is_book_id(book_id) {
            continue;
        }
        reg.entries.insert(
            format!(
                "duchinese:{}:{}",
                rec.course.id,
                if rec.traditional { "trad" } else { "simp" }
            ),
            lan::CatalogueEntrySync {
                book_id: book_id.clone(),
                chapter_count: rec.chapters.len() as u32,
                has_audio: rec.audio,
                updated_at: rec.added_at.max(rec.checked).saturating_mul(1000).max(1),
                options_json: String::new(),
            },
        );
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let jjwxc = hanstat::jjwxc_core::store::Store::new();
        for st in jjwxc.all_states() {
            if !lan::is_book_id(&st.book_id) || !local_books.contains_key(&st.book_id) {
                continue;
            }
            reg.entries.insert(
                format!("jjwxc:{}", st.novel_id),
                lan::CatalogueEntrySync {
                    book_id: st.book_id.clone(),
                    chapter_count: st.chapters.len() as u32,
                    has_audio: false,
                    updated_at: 1,
                    options_json: String::new(),
                },
            );
        }
    }
    reg
}

fn export_desktop_reading_speeds(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::ReadingSpeedsSync {
    let mut speeds = BTreeMap::new();
    let mut cleared_speeds = Vec::new();
    if settings.cpm_by_hand {
        speeds.insert(
            "zh".to_owned(),
            settings.cpm.round().clamp(10.0, 5000.0) as u32,
        );
    } else {
        cleared_speeds.push("zh".to_owned());
    }
    if settings.ko_cpm_by_hand {
        speeds.insert(
            "ko".to_owned(),
            settings.ko_cpm.round().clamp(10.0, 5000.0) as u32,
        );
    } else {
        cleared_speeds.push("ko".to_owned());
    }
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let tag = lang.tag();
        if tag == "zh" || tag == "ko" {
            continue;
        }
        if let Some(ls) = settings.speeds.get(tag)
            && ls.by_hand
        {
            speeds.insert(tag.to_owned(), ls.cpm.round().clamp(10.0, 5000.0) as u32);
        } else {
            cleared_speeds.push(tag.to_owned());
        }
    }
    let (plan_s, _) = hanstat::plan::Settings::load();
    let (anki_s, _) = hanstat::anki::Settings::load();
    lan::ReadingSpeedsSync {
        speeds,
        cleared_speeds,
        writing_style: if settings.writing_style {
            "on".to_owned()
        } else {
            "off".to_owned()
        },
        style_weight_hundredths: (settings.style_weight * 100.0).round().clamp(0.0, 1000.0) as u16,
        match_script_variants: anki_s.match_across_scripts,
        match_word_forms: Some(hanstat::known::Settings::load().0.match_word_forms),
        read_mark_percent: plan_s.read_percent.clamp(1, 100),
        read_mark_min_count: plan_s.read_min_count.clamp(1, 999),
        updated_at,
    }
}

fn export_desktop_anki_config(updated_at: u64) -> Option<lan::AnkiSyncConfig> {
    let popup = crate::dict_popup::PopupConfig::load();
    let (anki_s, _) = hanstat::anki::Settings::load();
    let cards = &popup.anki;
    let mut profiles = BTreeMap::new();
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let p = cards.profile(lang);
        if p.deck.trim().is_empty() && p.model.trim().is_empty() && p.fields.is_empty() {
            continue;
        }
        let fields: BTreeMap<String, String> = p.fields.iter().cloned().collect();
        let tags: Vec<String> = p
            .tags
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
        let scope_key = match p.duplicate_scope {
            hanstat::anki_connect::DuplicateScope::Deck => "deck",
            hanstat::anki_connect::DuplicateScope::Collection => "collection",
        };
        profiles.insert(
            lang.tag().to_owned(),
            lan::AnkiCardProfileSync {
                deck_name: p.deck.clone(),
                model_name: p.model.clone(),
                fields,
                tags,
                duplicate_scope: scope_key.to_owned(),
            },
        );
    }
    let source = |s: &hanstat::anki::Source| lan::AnkiSourceSync {
        decks: s.decks.iter().map(|d| d.name.clone()).collect(),
        note_types: s
            .note_types
            .iter()
            .map(|nt| lan::AnkiNoteTypeScanSync {
                note_type: nt.name.clone(),
                fields: nt.fields.clone(),
                lang: String::new(),
            })
            .collect(),
    };
    let sources = anki_s.sources.as_ref().map(|m| {
        m.iter()
            .filter(|(_, s)| !s.is_empty())
            .map(|(lang, s)| (lang.clone(), source(s)))
            .collect::<BTreeMap<_, _>>()
    });
    let lan::AnkiSourceSync {
        decks: scan_decks,
        note_types: scan_note_types,
    } = source(&anki_s.shared);
    if profiles.is_empty() && scan_decks.is_empty() && scan_note_types.is_empty() && updated_at == 0
    {
        return None;
    }
    // Strictly excludes `cards.url` and `cards.key` (local AnkiConnect credentials stay local).
    Some(lan::AnkiSyncConfig {
        sources,
        scan_decks,
        scan_note_types,
        include_suspended: anki_s.include_suspended,
        match_across_scripts: anki_s.match_across_scripts,
        mature_by_stability: anki_s.mature_by_stability,
        mature_stability_days: anki_s.mature_stability_days,
        profiles,
        updated_at,
    })
}

/// Take over the decks and note types that count, language by language.
fn apply_anki_sources(anki: &mut hanstat::anki::Settings, incoming: &lan::AnkiSyncConfig) -> bool {
    use hanstat::anki::{DeckRef, NoteTypeSel, Source};
    // Ids differ between collections; a name finds its deck (`Source::rebind`).
    let known = anki.shared.clone();
    let source = |decks: &[String], types: &[lan::AnkiNoteTypeScanSync]| Source {
        decks: decks
            .iter()
            .map(|name| DeckRef {
                id: known
                    .decks
                    .iter()
                    .find(|d| d.name == *name)
                    .map_or(0, |d| d.id),
                name: name.clone(),
            })
            .collect(),
        note_types: types
            .iter()
            .map(|nt| NoteTypeSel {
                id: known
                    .note_types
                    .iter()
                    .find(|n| n.name == nt.note_type)
                    .map_or(0, |n| n.id),
                name: nt.note_type.clone(),
                fields: nt.fields.clone(),
            })
            .collect(),
    };
    if let Some(inc) = &incoming.sources {
        let next: BTreeMap<String, Source> = inc
            .iter()
            .map(|(lang, s)| (lang.clone(), source(&s.decks, &s.note_types)))
            .collect();
        let changed = anki.sources.as_ref() != Some(&next);
        anki.sources = Some(next);
        return changed;
    }
    // One choice for all languages. It says nothing about which language a deck
    // is for, so it only counts here while ours isn't divided either.
    if anki.sources.is_some() {
        return false;
    }
    let mut next = anki.shared.clone();
    let inc = source(&incoming.scan_decks, &incoming.scan_note_types);
    if !inc.decks.is_empty() {
        next.decks = inc.decks;
    }
    if !inc.note_types.is_empty() {
        next.note_types = inc.note_types;
    }
    let changed = anki.shared != next;
    anki.shared = next;
    changed
}

fn apply_desktop_anki_config(incoming: &lan::AnkiSyncConfig) -> Result<bool, String> {
    let mut popup = crate::dict_popup::PopupConfig::load();
    let mut popup_changed = false;
    for (tag, prof) in &incoming.profiles {
        let Some(lang) = hanstat_reading_core::lang::Lang::from_code(tag) else {
            continue;
        };
        let dst = popup.anki.profile_mut(lang);
        let new_fields: Vec<(String, String)> = prof
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let new_tags = prof.tags.join(" ");
        let new_scope = match prof.duplicate_scope.to_ascii_lowercase().as_str() {
            "collection" => hanstat::anki_connect::DuplicateScope::Collection,
            "deck" | "deck-root" | "deckroot" => hanstat::anki_connect::DuplicateScope::Deck,
            _ => dst.duplicate_scope,
        };
        if dst.deck != prof.deck_name
            || dst.model != prof.model_name
            || dst.fields != new_fields
            || dst.tags != new_tags
            || dst.duplicate_scope != new_scope
        {
            dst.deck = prof.deck_name.clone();
            dst.model = prof.model_name.clone();
            dst.fields = new_fields;
            dst.tags = new_tags;
            dst.duplicate_scope = new_scope;
            popup_changed = true;
        }
    }
    if popup_changed {
        popup.save_from_sync();
    }

    let (mut anki_s, _) = hanstat::anki::Settings::load();
    let mut anki_changed = false;
    if anki_s.include_suspended != incoming.include_suspended {
        anki_s.include_suspended = incoming.include_suspended;
        anki_changed = true;
    }
    if anki_s.match_across_scripts != incoming.match_across_scripts {
        anki_s.match_across_scripts = incoming.match_across_scripts;
        anki_changed = true;
    }
    if anki_s.mature_by_stability != incoming.mature_by_stability {
        anki_s.mature_by_stability = incoming.mature_by_stability;
        anki_changed = true;
    }
    if incoming.mature_stability_days > 0
        && anki_s.mature_stability_days != incoming.mature_stability_days
    {
        anki_s.mature_stability_days = incoming.mature_stability_days;
        anki_changed = true;
    }
    anki_changed |= apply_anki_sources(&mut anki_s, incoming);
    if anki_changed {
        let _ = anki_s.save();
    }
    Ok(popup_changed || anki_changed)
}

fn export_desktop_popup_settings(updated_at: u64) -> lan::PopupSyncSettings {
    let p = crate::dict_popup::PopupConfig::load();
    let tone_rgb = p
        .custom_tone_colors
        .map(|arr| {
            arr.iter()
                .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
                .collect()
        })
        .unwrap_or_default();
    let dict_root = hanstat::dict::root();
    let collapsed_dicts: Vec<String> = hanstat::dict::manage::list(&dict_root)
        .into_iter()
        .filter(|(entry, _)| entry.collapsed)
        .filter_map(|(_, meta)| meta.map(|m| m.title))
        .collect();
    lan::PopupSyncSettings {
        show_counts: p.show_counts,
        show_lookups: p.show_lookups,
        show_levels: p.show_levels,
        show_dict_names: p.show_dict_names,
        show_freq: p.show_freq,
        show_pitch: p.pitch_line,
        show_kanji: p.show_kanji,
        harmonic_freq: p.harmonic_freq,
        tone_colors: p.tone_colors,
        tone_rgb,
        pitch_colors: p.pitch_colors,
        gender_colors: p.gender_colors,
        gender_palette: p.gender_palette,
        popup_theme_id: p.popup_theme,
        freq_sort_dict: p.freq_sort.unwrap_or_default(),
        collapsed_dicts,
        updated_at,
    }
}

fn apply_desktop_popup_settings(incoming: &lan::PopupSyncSettings) -> bool {
    let mut p = crate::dict_popup::PopupConfig::load();
    let mut changed = false;
    macro_rules! set_if {
        ($field:expr, $val:expr) => {
            if $field != $val {
                $field = $val;
                changed = true;
            }
        };
    }
    set_if!(p.show_counts, incoming.show_counts);
    set_if!(p.show_lookups, incoming.show_lookups);
    set_if!(p.show_levels, incoming.show_levels);
    set_if!(p.show_dict_names, incoming.show_dict_names);
    set_if!(p.show_freq, incoming.show_freq);
    set_if!(p.pitch_line, incoming.show_pitch);
    set_if!(p.show_kanji, incoming.show_kanji);
    set_if!(p.harmonic_freq, incoming.harmonic_freq);
    set_if!(p.tone_colors, incoming.tone_colors);
    set_if!(p.pitch_colors, incoming.pitch_colors);
    set_if!(p.gender_colors, incoming.gender_colors);
    if !incoming.gender_palette.is_empty() && p.gender_palette != incoming.gender_palette {
        p.gender_palette = incoming.gender_palette.clone();
        changed = true;
    }
    if !incoming.popup_theme_id.is_empty() && p.popup_theme != incoming.popup_theme_id {
        p.popup_theme = incoming.popup_theme_id.clone();
        changed = true;
    }
    let next_freq_sort =
        (!incoming.freq_sort_dict.is_empty()).then(|| incoming.freq_sort_dict.clone());
    if p.freq_sort != next_freq_sort {
        p.freq_sort = next_freq_sort;
        changed = true;
    }
    if incoming.tone_rgb.len() == 4 {
        let mut parsed = [[0u8; 3]; 4];
        let mut ok = true;
        for (i, hex) in incoming.tone_rgb.iter().enumerate() {
            let h = hex.trim().trim_start_matches('#');
            if h.len() == 6
                && let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&h[0..2], 16),
                    u8::from_str_radix(&h[2..4], 16),
                    u8::from_str_radix(&h[4..6], 16),
                )
            {
                parsed[i] = [r, g, b];
            } else {
                ok = false;
                break;
            }
        }
        if ok && p.custom_tone_colors != Some(parsed) {
            p.custom_tone_colors = Some(parsed);
            changed = true;
        }
    }
    // Apply synced collapsed dictionary titles into `dictionaries.json`.
    let collapsed_keys: HashSet<String> = incoming
        .collapsed_dicts
        .iter()
        .map(|t| lan::dict_title_key(t).to_owned())
        .collect();
    let dict_root = hanstat::dict::root();
    for (entry, meta) in hanstat::dict::manage::list(&dict_root) {
        if let Some(m) = meta {
            let want = collapsed_keys.contains(lan::dict_title_key(&m.title));
            if entry.collapsed != want {
                let _ = hanstat::dict::manage::set_collapsed(&dict_root, &entry.id, want);
                changed = true;
            }
        }
    }
    if changed {
        p.save_from_sync();
    }
    changed
}

fn export_desktop_mascot_sound(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::MascotSyncSettings {
    let goal_sound_path = hanstat::models::app_dir().join("goal-sound.opus");
    let goal_sound_name = if goal_sound_path.is_file() {
        "goal-sound.opus".to_owned()
    } else {
        String::new()
    };
    lan::MascotSyncSettings {
        enabled: settings.mascot,
        design: format!("{}", settings.mascot_design.number()),
        shuffle: settings.mascot_shuffle,
        in_reader: settings.mascot_in_reader,
        night_start_hour: (settings.mascot_night / 60).min(23) as u8,
        night_end_hour: (settings.mascot_night_end / 60).min(23) as u8,
        goal_sound_name,
        updated_at,
    }
}

/// The synced "every form of a known word is known"; whether it changed.
pub fn apply_desktop_word_forms(
    known: &mut hanstat::known::Settings,
    rs_sync: &lan::ReadingSpeedsSync,
) -> bool {
    let Some(on) = rs_sync
        .match_word_forms
        .filter(|on| *on != known.match_word_forms)
    else {
        return false;
    };
    known.match_word_forms = on;
    let _ = known.save();
    true
}

pub fn apply_desktop_reading_speeds(
    settings: &mut hanstat::settings::Settings,
    rs_sync: &lan::ReadingSpeedsSync,
) -> bool {
    let mut dirty = false;
    for tag in &rs_sync.cleared_speeds {
        match tag.as_str() {
            "zh" if settings.cpm_by_hand => {
                settings.cpm_by_hand = false;
                dirty = true;
            }
            "ko" if settings.ko_cpm_by_hand => {
                settings.ko_cpm_by_hand = false;
                dirty = true;
            }
            other => {
                if let Some(ls) = settings.speeds.get_mut(other)
                    && ls.by_hand
                {
                    ls.by_hand = false;
                    dirty = true;
                }
            }
        }
    }
    for (tag, &cpm) in &rs_sync.speeds {
        if cpm == 0 {
            continue;
        }
        match tag.as_str() {
            "zh" => {
                settings.cpm = cpm as f32;
                settings.cpm_by_hand = true;
                dirty = true;
            }
            "ko" => {
                settings.ko_cpm = cpm as f32;
                settings.ko_cpm_by_hand = true;
                dirty = true;
            }
            other => {
                settings.speeds.insert(
                    other.to_owned(),
                    hanstat::settings::LangSpeed {
                        cpm: cpm as f32,
                        by_hand: true,
                    },
                );
                dirty = true;
            }
        }
    }
    if !rs_sync.writing_style.is_empty() {
        let on = rs_sync.writing_style == "on";
        if settings.writing_style != on {
            settings.writing_style = on;
            dirty = true;
        }
    }
    if rs_sync.style_weight_hundredths > 0 {
        let w = f32::from(rs_sync.style_weight_hundredths) / 100.0;
        if (settings.style_weight - w).abs() > 0.001 {
            settings.style_weight = w;
            dirty = true;
        }
    }
    // Apply synced script-variant matching & read-mark thresholds.
    let (mut anki_s, _) = hanstat::anki::Settings::load();
    if anki_s.match_across_scripts != rs_sync.match_script_variants {
        anki_s.match_across_scripts = rs_sync.match_script_variants;
        let _ = anki_s.save();
        dirty = true;
    }
    let (mut plan_s, _) = hanstat::plan::Settings::load();
    let mut plan_dirty = false;
    if rs_sync.read_mark_percent > 0
        && plan_s.read_percent != rs_sync.read_mark_percent.clamp(1, 100)
    {
        plan_s.read_percent = rs_sync.read_mark_percent.clamp(1, 100);
        plan_dirty = true;
    }
    if rs_sync.read_mark_min_count > 0
        && plan_s.read_min_count != rs_sync.read_mark_min_count.clamp(1, 999)
    {
        plan_s.read_min_count = rs_sync.read_mark_min_count.clamp(1, 999);
        plan_dirty = true;
    }
    if plan_dirty {
        let _ = plan_s.save();
        dirty = true;
    }
    dirty
}

pub fn apply_desktop_mascot_sound(
    settings: &mut hanstat::settings::Settings,
    ms: &lan::MascotSyncSettings,
) -> bool {
    settings.mascot = ms.enabled;
    if let Ok(n) = ms.design.parse::<u8>()
        && let Some(d) = hanstat::settings::MascotDesign::from_number(n)
    {
        settings.mascot_design = d;
    }
    settings.mascot_shuffle = ms.shuffle;
    settings.mascot_in_reader = ms.in_reader;
    settings.mascot_night = u16::from(ms.night_start_hour.min(23)) * 60;
    settings.mascot_night_end = u16::from(ms.night_end_hour.min(23)) * 60;
    true
}

pub fn apply_desktop_shortcuts(
    settings: &mut hanstat::settings::Settings,
    sc: &lan::ShortcutsSync,
) -> bool {
    let Some((global_map, reader_map, _)) = sc.effective_desktop() else {
        return false;
    };
    settings.shortcuts = global_map.clone();
    settings.reader_shortcuts = reader_map
        .iter()
        .filter(|(k, _)| !k.starts_with("android:"))
        .map(|(k, v)| {
            (
                k.clone(),
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect();
    true
}

pub fn apply_desktop_column_layout(cols: &mut Columns, cl: &lan::ColumnLayoutSync) -> bool {
    let hidden_set: HashSet<&str> = cl.hidden_columns.iter().map(String::as_str).collect();
    for (col, shown) in &mut cols.order {
        *shown = !hidden_set.contains(col.key().as_str());
    }
    if !cl.column_order.is_empty() {
        let rank: HashMap<&str, usize> = cl
            .column_order
            .iter()
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        cols.order
            .sort_by_key(|(c, _)| rank.get(c.key().as_str()).copied().unwrap_or(usize::MAX));
    }
    true
}

pub fn export_desktop_reader_prefs(
    reader: &LanReaderState,
    updated_at: u64,
) -> lan::ReaderLearningSync {
    let mut lang_fonts = BTreeMap::new();
    for (key, val) in [
        ("serif", &reader.prefs.serif),
        ("sans", &reader.prefs.sans),
        ("kai", &reader.prefs.kai),
        ("ko_serif", &reader.prefs.ko_serif),
        ("ko_sans", &reader.prefs.ko_sans),
        ("ja_serif", &reader.prefs.ja_serif),
        ("ja_sans", &reader.prefs.ja_sans),
        ("ja_kai", &reader.prefs.ja_kai),
        ("latin_serif", &reader.prefs.latin_serif),
        ("latin_sans", &reader.prefs.latin_sans),
    ] {
        if let Some(f) = val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            lang_fonts.insert(key.to_owned(), f.to_owned());
        }
    }
    let ja_furigana = reader
        .prefs
        .extra
        .get("ja_furigana")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let word_highlights = reader
        .prefs
        .extra
        .get("marks")
        .and_then(|v| v.get("mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let layout_ja = reader
        .prefs
        .extra
        .get("layout_ja")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let bottom_bar = serde_json::to_string(&reader.prefs.bottom_bar).unwrap_or_default();
    let vn_settings_json = serde_json::to_string(&reader.prefs.vn).unwrap_or_default();
    let translation_target = serde_json::to_string(&reader.prefs.translation_target)
        .unwrap_or_default()
        .trim_matches('"')
        .to_owned();
    let ko_breaks = serde_json::to_string(&reader.prefs.ko_breaks)
        .unwrap_or_default()
        .trim_matches('"')
        .to_owned();
    lan::ReaderLearningSync {
        ja_furigana,
        word_highlights,
        bottom_bar,
        official_forms: reader.prefs.official_forms,
        translation_target,
        layout_ja,
        vn_settings_json,
        lang_fonts,
        latin_hyphenation: reader.prefs.latin_hyphenation
            != hanstat_reading_core::typeset::HyphenationMode::Off,
        latin_optical_margins: reader.prefs.latin_optical_margins,
        squeeze_punct: reader.prefs.squeeze_punct,
        latin_gap: reader.prefs.latin_gap,
        ko_breaks,
        ko_indent: reader.prefs.ko_indent != hanstat_reading_core::typeset::KoIndent::None,
        updated_at,
    }
}

pub fn apply_reader_learning_to_prefs(prefs: &mut ReaderPrefs, rp: &lan::ReaderLearningSync) {
    if !rp.ja_furigana.trim().is_empty() {
        prefs.extra.insert(
            "ja_furigana".to_owned(),
            serde_json::Value::String(rp.ja_furigana.clone()),
        );
    }
    if !rp.word_highlights.trim().is_empty() {
        let marks_obj = prefs
            .extra
            .entry("marks".to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let serde_json::Value::Object(map) = marks_obj {
            map.insert(
                "mode".to_owned(),
                serde_json::Value::String(rp.word_highlights.clone()),
            );
        }
    }
    if !rp.layout_ja.trim().is_empty() {
        prefs.extra.insert(
            "layout_ja".to_owned(),
            serde_json::Value::String(rp.layout_ja.clone()),
        );
    }
    if !rp.bottom_bar.trim().is_empty()
        && let Ok(bb) = serde_json::from_str::<crate::reader_state::BottomBarConfig>(&rp.bottom_bar)
    {
        prefs.bottom_bar = bb;
    }
    if !rp.vn_settings_json.trim().is_empty()
        && let Ok(vn) = serde_json::from_str::<crate::vn::VnSettings>(&rp.vn_settings_json)
    {
        prefs.vn = vn;
    }
    prefs.official_forms = rp.official_forms;
    if !rp.translation_target.trim().is_empty()
        && let Ok(tt) = serde_json::from_value::<hanstat::llm::TranslationTarget>(
            serde_json::Value::String(rp.translation_target.clone()),
        )
    {
        prefs.translation_target = tt;
    }
    for (k, v) in &rp.lang_fonts {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val = Some(trimmed.to_owned());
        match k.as_str() {
            "serif" => prefs.serif = val,
            "sans" => prefs.sans = val,
            "kai" => prefs.kai = val,
            "ko_serif" => prefs.ko_serif = val,
            "ko_sans" => prefs.ko_sans = val,
            "ja_serif" => prefs.ja_serif = val,
            "ja_sans" => prefs.ja_sans = val,
            "ja_kai" => prefs.ja_kai = val,
            "latin_serif" => prefs.latin_serif = val,
            "latin_sans" => prefs.latin_sans = val,
            _ => {}
        }
    }
    prefs.latin_hyphenation = if rp.latin_hyphenation {
        if prefs.latin_hyphenation == hanstat_reading_core::typeset::HyphenationMode::Off {
            hanstat_reading_core::typeset::HyphenationMode::Auto
        } else {
            prefs.latin_hyphenation
        }
    } else {
        hanstat_reading_core::typeset::HyphenationMode::Off
    };
    prefs.latin_optical_margins = rp.latin_optical_margins;
    prefs.squeeze_punct = rp.squeeze_punct;
    prefs.latin_gap = rp.latin_gap;
    if !rp.ko_breaks.trim().is_empty()
        && let Ok(kb) = serde_json::from_value::<hanstat_reading_core::typeset::KoBreaks>(
            serde_json::Value::String(rp.ko_breaks.clone()),
        )
    {
        prefs.ko_breaks = kb;
    }
    prefs.ko_indent = if rp.ko_indent {
        if prefs.ko_indent == hanstat_reading_core::typeset::KoIndent::None {
            hanstat_reading_core::typeset::KoIndent::EveryParagraph
        } else {
            prefs.ko_indent
        }
    } else {
        hanstat_reading_core::typeset::KoIndent::None
    };
}

fn analysis_overrides_path() -> PathBuf {
    hanstat::models::app_dir().join("book-analysis-overrides.json")
}

fn encoding_to_wire(e: hanstat::extract::EncodingChoice) -> String {
    if e == hanstat::extract::EncodingChoice::Auto {
        String::new()
    } else {
        serde_json::to_string(&e)
            .unwrap_or_default()
            .trim_matches('"')
            .to_owned()
    }
}

fn parse_encoding_wire(s: &str) -> hanstat::extract::EncodingChoice {
    let t = s.trim();
    if t.is_empty() {
        return hanstat::extract::EncodingChoice::Auto;
    }
    serde_json::from_value(serde_json::Value::String(t.to_ascii_lowercase()))
        .ok()
        .or_else(|| hanstat::extract::EncodingChoice::from_label(t))
        .unwrap_or(hanstat::extract::EncodingChoice::Auto)
}

fn language_to_wire(l: hanstat::extract::LanguageChoice) -> String {
    if l == hanstat::extract::LanguageChoice::Auto {
        String::new()
    } else {
        serde_json::to_string(&l)
            .unwrap_or_default()
            .trim_matches('"')
            .to_owned()
    }
}

fn parse_language_wire(s: &str) -> hanstat::extract::LanguageChoice {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "" | "auto" => hanstat::extract::LanguageChoice::Auto,
        "zh" | "chinese" => hanstat::extract::LanguageChoice::Chinese,
        "ko" | "korean" => hanstat::extract::LanguageChoice::Korean,
        "ja" | "japanese" => hanstat::extract::LanguageChoice::Japanese,
        "en" | "english" => hanstat::extract::LanguageChoice::English,
        "de" | "german" => hanstat::extract::LanguageChoice::German,
        "fr" | "french" => hanstat::extract::LanguageChoice::French,
        "es" | "spanish" => hanstat::extract::LanguageChoice::Spanish,
        _ => serde_json::from_value(serde_json::Value::String(t))
            .unwrap_or(hanstat::extract::LanguageChoice::Auto),
    }
}

pub fn export_desktop_analysis_overrides(
    settings: &hanstat::settings::Settings,
) -> lan::AnalysisOverridesSync {
    let mut out: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&analysis_overrides_path()).unwrap_or_default();
    for (bid, &inp) in &settings.book_inputs {
        if !lan::is_book_id(bid) {
            continue;
        }
        let ts = settings.book_inputs_updated.get(bid).copied().unwrap_or(1);
        let entry = out.books.entry(bid.clone()).or_default();
        if ts >= entry.updated_at {
            entry.encoding = encoding_to_wire(inp.encoding);
            entry.language = language_to_wire(inp.language);
            entry.updated_at = ts.max(entry.updated_at);
        }
    }
    out
}

pub fn merge_desktop_analysis_overrides(
    settings: &mut hanstat::settings::Settings,
    incoming: &lan::AnalysisOverridesSync,
) -> (bool, BTreeMap<String, BookOptions>) {
    let mut local = export_desktop_analysis_overrides(settings);
    let changed = local.merge(incoming);
    if changed && let Ok(bytes) = serde_json::to_vec(&local) {
        let _ = hanstat::saver::write(&analysis_overrides_path(), bytes);
    }
    let mut applied_opts = BTreeMap::new();
    for (bid, ov) in &local.books {
        let local_ts = settings.book_inputs_updated.get(bid).copied().unwrap_or(0);
        if lan::should_apply_scalar_setting(local_ts, ov.updated_at) {
            let inp = hanstat::extract::InputOptions {
                encoding: parse_encoding_wire(&ov.encoding),
                language: parse_language_wire(&ov.language),
            };
            let prev = settings.book_inputs.get(bid).copied().unwrap_or_default();
            if prev != inp || ov.updated_at > local_ts {
                settings.set_inputs_for(bid, inp);
                if ov.updated_at > 0 {
                    settings
                        .book_inputs_updated
                        .insert(bid.clone(), ov.updated_at);
                }
                applied_opts.insert(
                    bid.clone(),
                    BookOptions {
                        encoding: inp.encoding,
                        language: inp.language,
                        traditional: None,
                        updated_at: ov.updated_at,
                    },
                );
            }
        }
    }
    (changed, applied_opts)
}

pub fn export_desktop_dict_manifest(updated_at: u64) -> Option<lan::DictManifestSync> {
    let root = hanstat::dict::root();
    let rows = hanstat::dict::manage::list(&root);
    let mut entries = Vec::new();
    for (entry, meta) in rows {
        let Some(m) = meta else {
            continue;
        };
        let title = m.title.trim().to_owned();
        if title.is_empty() {
            continue;
        }
        let lang = entry
            .lang
            .or(m.detected_lang)
            .map(|l| l.tag().to_owned())
            .or(m.source_language)
            .unwrap_or_default();
        let update_url = m
            .update
            .as_ref()
            .map(|u| u.index_url.clone())
            .unwrap_or_default();
        entries.push(lan::DictManifestEntrySync {
            title,
            revision: m.revision,
            update_url,
            lang,
        });
    }
    (!entries.is_empty()).then_some(lan::DictManifestSync {
        entries,
        updated_at,
    })
}

fn is_safe_asset_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

#[allow(clippy::too_many_arguments)]
fn sync_dropbox_asset_folder(
    rpc_agent: &ureq::Agent,
    content_agent: &ureq::Agent,
    auth: &str,
    kind: &str,
    remote_folder: &str,
    local_dir: &std::path::Path,
    allowed_exts: &[&str],
    max_file_bytes: u64,
    max_files: usize,
    tombstones: &lan::SyncTombstones,
) -> (usize, usize) {
    let mut downloaded = 0usize;
    let mut uploaded = 0usize;
    let _ = std::fs::create_dir_all(local_dir);
    let remote_entries =
        dropbox_list_folder_all_meta(rpc_agent, auth, remote_folder, false).unwrap_or_default();
    let mut remote_by_lower: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for (p_lower, p_disp, sz) in remote_entries {
        let fname = p_disp.rsplit('/').next().unwrap_or("");
        if tombstones.is_asset_deleted(kind, fname, 0) {
            let _ = dropbox_delete_path(rpc_agent, auth, &p_disp);
            continue;
        }
        let ext = fname
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        if is_safe_asset_filename(fname)
            && allowed_exts.contains(&ext.as_str())
            && sz > 0
            && sz <= max_file_bytes
        {
            let key = p_lower.rsplit('/').next().unwrap_or("").to_owned();
            remote_by_lower.insert(key, (p_disp, sz));
        }
    }
    let mut local_by_lower: BTreeMap<String, (String, PathBuf, u64)> = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(local_dir) {
        for ent in rd.flatten() {
            let path = ent.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(meta) = ent.metadata() else {
                continue;
            };
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            if tombstones.is_asset_deleted(kind, fname, mtime_ms) {
                continue;
            }
            let ext = fname
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            if is_safe_asset_filename(fname)
                && allowed_exts.contains(&ext.as_str())
                && meta.len() > 0
                && meta.len() <= max_file_bytes
            {
                local_by_lower.insert(
                    fname.to_ascii_lowercase(),
                    (fname.to_owned(), path, meta.len()),
                );
            }
        }
    }
    for (key, (remote_path, remote_sz)) in remote_by_lower.iter().take(max_files) {
        if local_by_lower
            .get(key)
            .is_some_and(|(_, _, local_sz)| local_sz == remote_sz)
        {
            continue;
        }
        let fname = remote_path.rsplit('/').next().unwrap_or("");
        let dest = local_dir.join(fname);
        let tmp = local_dir.join(format!(".tmp-{fname}"));
        if dropbox_download_to_file(content_agent, auth, remote_path, &tmp, max_file_bytes).is_ok()
        {
            let _ = hanstat::android_lan_core::transport::atomic_replace_file(&tmp, &dest);
            downloaded += 1;
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    for (key, (fname, local_path, local_sz)) in local_by_lower.iter().take(max_files) {
        if remote_by_lower
            .get(key)
            .is_some_and(|(_, remote_sz)| remote_sz == local_sz)
        {
            continue;
        }
        let remote_path = format!("{remote_folder}/{fname}");
        if dropbox_upload_file(content_agent, auth, &remote_path, local_path).is_ok() {
            uploaded += 1;
        }
    }
    (downloaded, uploaded)
}

fn sync_dropbox_dict_bundles(
    rpc_agent: &ureq::Agent,
    content_agent: &ureq::Agent,
    auth: &str,
    tombstones: &lan::SyncTombstones,
) -> (usize, usize) {
    let mut downloaded = 0usize;
    let mut uploaded = 0usize;
    let root = hanstat::dict::root();
    let local_rows = hanstat::dict::manage::list(&root);
    let mut local_bundle_slugs: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
    for (entry, meta) in &local_rows {
        let Some(m) = meta else {
            continue;
        };
        let title = m.title.trim();
        if title.is_empty() {
            continue;
        }
        let dir = root.join(&entry.id);
        if dir.join(hanstat::dict::format::META).is_file() {
            let slug = hanstat::android_lan_core::transport::dict_bundle_slug(title);
            let meta_mtime_ms = dir
                .join(hanstat::dict::format::META)
                .metadata()
                .ok()
                .and_then(|md| md.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            if tombstones.is_asset_deleted("dict", &slug, meta_mtime_ms) {
                continue;
            }
            local_bundle_slugs.insert(slug, (entry.id.clone(), dir));
        }
    }
    let remote_entries =
        dropbox_list_folder_all_meta(rpc_agent, auth, dropbox::ASSETS_DICTS_FOLDER, false)
            .unwrap_or_default();
    let mut remote_slugs: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for (p_lower, p_disp, sz) in remote_entries {
        let fname = p_lower.rsplit('/').next().unwrap_or("");
        if tombstones.is_asset_deleted("dict", fname, 0) {
            let _ = dropbox_delete_path(rpc_agent, auth, &p_disp);
            continue;
        }
        if is_safe_asset_filename(fname)
            && fname.ends_with(".zip")
            && sz > 0
            && sz <= dropbox::MAX_CLOUD_DICT_BUNDLE_BYTES
        {
            remote_slugs.insert(fname.to_owned(), (p_disp, sz));
        }
    }
    let stage = dropbox_staging_dir();
    let _ = std::fs::create_dir_all(&stage);

    // Download missing compiled dictionary bundles (streaming from zip to disk, never loading Yomitan JSONs).
    for (slug, (remote_path, _)) in remote_slugs.iter().take(24) {
        if local_bundle_slugs.contains_key(slug) {
            continue;
        }
        let tmp_zip = stage.join(format!("dict_{slug}"));
        if dropbox_download_to_file(
            content_agent,
            auth,
            remote_path,
            &tmp_zip,
            dropbox::MAX_CLOUD_DICT_BUNDLE_BYTES,
        )
        .is_err()
        {
            let _ = std::fs::remove_file(&tmp_zip);
            continue;
        }
        let installed_ok = hanstat::android_lan_core::transport::install_dict_bundle_zip(
            &root,
            &tmp_zip,
            dropbox::MAX_CLOUD_DICT_BUNDLE_BYTES,
        );
        let _ = std::fs::remove_file(&tmp_zip);
        if matches!(installed_ok, Ok(true)) {
            downloaded += 1;
        }
    }

    // Upload missing local compiled dictionary bundles (stored streaming file-by-file).
    for (slug, (_, dir)) in local_bundle_slugs.iter().take(24) {
        if remote_slugs.contains_key(slug) {
            continue;
        }
        let tmp_zip = stage.join(format!("up_dict_{slug}"));
        if hanstat::android_lan_core::transport::pack_dict_bundle_zip(
            dir,
            &tmp_zip,
            dropbox::MAX_CLOUD_DICT_BUNDLE_BYTES,
        )
        .is_ok()
        {
            let remote_path = format!("{}/{slug}", dropbox::ASSETS_DICTS_FOLDER);
            if dropbox_upload_file(content_agent, auth, &remote_path, &tmp_zip).is_ok() {
                uploaded += 1;
            }
        }
        let _ = std::fs::remove_file(&tmp_zip);
    }
    (downloaded, uploaded)
}

fn export_desktop_shortcuts(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::ShortcutsSync {
    let reader_shortcuts: BTreeMap<String, String> = settings
        .reader_shortcuts
        .iter()
        .filter(|(k, _)| !k.starts_with("android:"))
        .map(|(k, v)| (k.clone(), v.join(",")))
        .collect();
    lan::ShortcutsSync {
        shortcuts: settings.shortcuts.clone(),
        reader_shortcuts: reader_shortcuts.clone(),
        desktop_shortcuts: Some(settings.shortcuts.clone()),
        desktop_reader_shortcuts: Some(reader_shortcuts),
        android_reader_shortcuts: None,
        desktop_updated_at: updated_at,
        android_updated_at: 0,
        updated_at,
    }
}

/// Delete locally cached book audio files superseded by incoming `deleted_audio` tombstones.
fn prune_local_audio_for_tombstones(tombstones: &lan::SyncTombstones) {
    for (bid, files) in &tombstones.deleted_audio {
        let dir = crate::tts_engine::book_audio_cache_dir(bid);
        if !dir.is_dir() {
            continue;
        }
        let wild_ts = files.get("*").copied().unwrap_or(0);
        let mut stack = vec![(dir.clone(), String::new())];
        while let Some((cur, prefix)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&cur) else {
                continue;
            };
            for ent in rd.flatten() {
                let path = ent.path();
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let rel = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                };
                if path.is_dir() {
                    stack.push((path, rel));
                } else if path.is_file() {
                    let exact_ts = files.get(&rel).copied().unwrap_or(0);
                    let del_ts = wild_ts.max(exact_ts);
                    if del_ts == 0 {
                        continue;
                    }
                    let mtime_ms = ent
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_millis() as u64);
                    if del_ts > mtime_ms {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
    }
}

/// Delete locally stored synced binary assets (`font`, `vn_bg`, `goal_sound`, `dict`)
/// superseded by incoming `deleted_assets` tombstones. Returns `true` if a dictionary was removed.
fn prune_local_assets_for_tombstones(tombstones: &lan::SyncTombstones) -> bool {
    let app_dir = hanstat::models::app_dir();
    let mut dict_removed = false;
    let file_mtime_ms = |p: &std::path::Path| -> u64 {
        std::fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64)
    };
    for (kind, names) in &tombstones.deleted_assets {
        match kind.as_str() {
            "font" | "vn_bg" => {
                let dir = if kind == "font" {
                    app_dir.join("fonts")
                } else {
                    app_dir.join("vn-backgrounds")
                };
                for (name, &del_ts) in names {
                    if !lan::is_valid_asset_tombstone_name(name) {
                        continue;
                    }
                    let p = dir.join(name);
                    if p.is_file() && del_ts > file_mtime_ms(&p) {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            "goal_sound" => {
                let p = app_dir.join("goal-sound.opus");
                if let Some(&del_ts) = names.get("goal-sound.opus")
                    && p.is_file()
                    && del_ts > file_mtime_ms(&p)
                {
                    let _ = std::fs::remove_file(&p);
                }
            }
            "dict" => {
                let root = hanstat::dict::root();
                for (entry, meta) in hanstat::dict::manage::list(&root) {
                    let Some(m) = meta else { continue };
                    let slug = hanstat::android_lan_core::transport::dict_bundle_slug(&m.title);
                    if let Some(&del_ts) = names.get(&slug) {
                        let meta_path = root.join(&entry.id).join(hanstat::dict::format::META);
                        if del_ts > file_mtime_ms(&meta_path)
                            && hanstat::dict::manage::delete(&root, &entry.id).is_ok()
                        {
                            dict_removed = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    dict_removed
}

/// Export portable per-language TTS prefs (Azure voice, playback speed, Azure rate,
/// `pause_for_popup`, `prefer_duchinese_audio`). Never exports API keys or engine choice.
fn export_desktop_tts_prefs(updated_at: u64) -> lan::TtsPrefsSync {
    let mut langs = BTreeMap::new();
    for slot in crate::tts_engine::VoiceLangSlot::ALL {
        let cfg = crate::tts_engine::TtsConfig::load_for_slot(slot);
        let tag = match slot {
            crate::tts_engine::VoiceLangSlot::Simplified => "zh-Hans",
            crate::tts_engine::VoiceLangSlot::Traditional => "zh-Hant",
            crate::tts_engine::VoiceLangSlot::Korean => "ko",
            crate::tts_engine::VoiceLangSlot::Japanese => "ja",
            crate::tts_engine::VoiceLangSlot::English => "en",
            crate::tts_engine::VoiceLangSlot::German => "de",
            crate::tts_engine::VoiceLangSlot::French => "fr",
            crate::tts_engine::VoiceLangSlot::Spanish => "es",
        };
        let voice = match slot {
            crate::tts_engine::VoiceLangSlot::Simplified => cfg.voice_zh,
            crate::tts_engine::VoiceLangSlot::Traditional => cfg.voice_trad,
            crate::tts_engine::VoiceLangSlot::Korean => cfg.voice_ko,
            crate::tts_engine::VoiceLangSlot::Japanese => cfg.voice_ja,
            crate::tts_engine::VoiceLangSlot::English => cfg.voice_en,
            crate::tts_engine::VoiceLangSlot::German => cfg.voice_de,
            crate::tts_engine::VoiceLangSlot::French => cfg.voice_fr,
            crate::tts_engine::VoiceLangSlot::Spanish => cfg.voice_es,
        };
        langs.insert(
            tag.to_owned(),
            lan::TtsLangPrefsSync {
                azure_voice: voice,
                playback_speed_hundredths: (cfg.playback_speed * 100.0).round().clamp(50.0, 250.0)
                    as u16,
                azure_rate: cfg.azure_rate.clamp(-50, 100) as i16,
                pause_for_popup: Some(cfg.pause_for_popup),
                prefer_duchinese_audio: Some(cfg.prefer_duchinese_audio),
            },
        );
    }
    lan::TtsPrefsSync { langs, updated_at }
}

fn apply_desktop_tts_prefs(incoming: &lan::TtsPrefsSync) -> bool {
    let mut any_changed = false;
    for (tag, pref) in &incoming.langs {
        let slot = match tag.as_str() {
            "zh" | "zh-Hans" => crate::tts_engine::VoiceLangSlot::Simplified,
            "zh-Hant" => crate::tts_engine::VoiceLangSlot::Traditional,
            "ko" => crate::tts_engine::VoiceLangSlot::Korean,
            "ja" => crate::tts_engine::VoiceLangSlot::Japanese,
            "en" => crate::tts_engine::VoiceLangSlot::English,
            "de" => crate::tts_engine::VoiceLangSlot::German,
            "fr" => crate::tts_engine::VoiceLangSlot::French,
            "es" => crate::tts_engine::VoiceLangSlot::Spanish,
            _ => continue,
        };
        let mut cfg = crate::tts_engine::TtsConfig::load_for_slot(slot);
        let mut changed = false;
        if !pref.azure_voice.is_empty() {
            let dst = match slot {
                crate::tts_engine::VoiceLangSlot::Simplified => &mut cfg.voice_zh,
                crate::tts_engine::VoiceLangSlot::Traditional => &mut cfg.voice_trad,
                crate::tts_engine::VoiceLangSlot::Korean => &mut cfg.voice_ko,
                crate::tts_engine::VoiceLangSlot::Japanese => &mut cfg.voice_ja,
                crate::tts_engine::VoiceLangSlot::English => &mut cfg.voice_en,
                crate::tts_engine::VoiceLangSlot::German => &mut cfg.voice_de,
                crate::tts_engine::VoiceLangSlot::French => &mut cfg.voice_fr,
                crate::tts_engine::VoiceLangSlot::Spanish => &mut cfg.voice_es,
            };
            if *dst != pref.azure_voice {
                *dst = pref.azure_voice.clone();
                changed = true;
            }
        }
        if pref.playback_speed_hundredths >= 50 {
            let sp = (f32::from(pref.playback_speed_hundredths) / 100.0).clamp(0.5, 2.5);
            if (cfg.playback_speed - sp).abs() > 0.005 {
                cfg.playback_speed = sp;
                changed = true;
            }
        }
        let rate = i32::from(pref.azure_rate.clamp(-50, 100));
        if cfg.azure_rate != rate {
            cfg.azure_rate = rate;
            changed = true;
        }
        if let Some(p) = pref.pause_for_popup
            && cfg.pause_for_popup != p
        {
            cfg.pause_for_popup = p;
            changed = true;
        }
        if let Some(d) = pref.prefer_duchinese_audio
            && cfg.prefer_duchinese_audio != d
        {
            cfg.prefer_duchinese_audio = d;
            changed = true;
        }
        if changed {
            cfg.save_from_sync();
            any_changed = true;
        }
    }
    any_changed
}

fn export_desktop_book_style_ratings(
    history: &hanstat::history::History,
) -> lan::BookStyleRatingsSync {
    let (style_store, _) = hanstat::style::Store::load();
    let settings = hanstat::settings::Settings::load();
    let mut books = BTreeMap::new();
    for entry in history.all() {
        if let Some(rating) = style_store.get_for(&entry.id, entry.stats.language.lang()) {
            let offset = hanstat::style::target_offset(rating.score, settings.style_weight);
            books.insert(
                entry.id.clone(),
                lan::BookStyleRatingSync {
                    score_hundredths: (rating.score * 100.0).round().clamp(100.0, 900.0) as u16,
                    style_offset_hundredths: (offset * 100.0).round().clamp(-3000.0, 3000.0) as i16,
                    updated_at: rating.rated.saturating_mul(1000).max(1),
                },
            );
        }
    }
    lan::BookStyleRatingsSync { books }
}

fn merge_desktop_book_style_ratings(incoming: &lan::BookStyleRatingsSync) -> bool {
    if !incoming.any() {
        return false;
    }
    let (mut style_store, _) = hanstat::style::Store::load();
    let mut changed = false;
    for (bid, inc) in &incoming.books {
        if !lan::is_book_id(bid) || inc.score_hundredths == 0 {
            continue;
        }
        let inc_secs = (inc.updated_at / 1000).max(1);
        let should = match style_store.get(bid) {
            Some(cur) => inc_secs > cur.rated,
            None => true,
        };
        if should {
            style_store.insert(
                bid.clone(),
                hanstat::style::Rating {
                    score: f32::from(inc.score_hundredths) / 100.0,
                    samples: Vec::new(),
                    method: hanstat::style::method().to_owned(),
                    rated: inc_secs,
                },
            );
            changed = true;
        }
    }
    if changed {
        let _ = style_store.save();
    }
    changed
}

fn user_dict_overrides_sync_path() -> PathBuf {
    hanstat::models::app_dir().join("user-dict-sync.json")
}

fn export_desktop_user_dict_overrides() -> lan::UserDictOverridesSync {
    let mut sync: lan::UserDictOverridesSync =
        std::fs::read_to_string(user_dict_overrides_sync_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    let user_dict_path = hanstat::models::app_dir().join("user-dict.txt");
    if let Ok(text) = std::fs::read_to_string(&user_dict_path) {
        let now_ms = now_unix_ms().max(1);
        let target = sync.entries.entry("zh".to_owned()).or_default();
        let present: HashSet<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        for w in &present {
            target.entry((*w).to_owned()).or_insert(lan::BookBoolMark {
                value: true,
                at: now_ms,
            });
        }
        for (w, mark) in target.iter_mut() {
            if mark.value && !present.contains(w.as_str()) {
                mark.value = false;
                mark.at = now_ms;
            }
        }
    }
    sync
}

fn merge_desktop_user_dict_overrides(incoming: &lan::UserDictOverridesSync) -> bool {
    if !incoming.any() {
        return false;
    }
    let mut local = export_desktop_user_dict_overrides();
    if !local.merge(incoming) {
        return false;
    }
    if let Ok(json) = serde_json::to_string_pretty(&local) {
        let _ = std::fs::write(user_dict_overrides_sync_path(), json);
    }
    if let Some(zh_words) = local.entries.get("zh") {
        let lines: Vec<&str> = zh_words
            .iter()
            .filter(|(_, m)| m.value)
            .map(|(w, _)| w.as_str())
            .collect();
        let _ = std::fs::write(
            hanstat::models::app_dir().join("user-dict.txt"),
            lines.join("\n"),
        );
    }
    true
}

fn export_desktop_app_appearance(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::AppAppearanceSync {
    let app_theme = match settings.theme {
        hanstat::settings::Theme::YeduSystem => "yedu_system",
        hanstat::settings::Theme::YeduDay => "yedu_day",
        hanstat::settings::Theme::YeduNight => "yedu_night",
        hanstat::settings::Theme::System => "system",
        hanstat::settings::Theme::Light => "light",
        hanstat::settings::Theme::Frappe => "frappe",
        hanstat::settings::Theme::Macchiato => "macchiato",
        hanstat::settings::Theme::Dark => "dark",
    };
    lan::AppAppearanceSync {
        app_theme: app_theme.to_owned(),
        seasonal_effects: Some(settings.seasonal_effects),
        mascot_pos_x_tenths: settings.mascot_pos.map(|[x, _]| (x * 10.0).round() as i32),
        mascot_pos_y_tenths: settings.mascot_pos.map(|[_, y]| (y * 10.0).round() as i32),
        mascot_scale_hundredths: Some(u16::from(settings.mascot_scale).clamp(50, 250)),
        mascot_night_mins: Some(settings.mascot_night.min(1439)),
        mascot_night_end_mins: Some(settings.mascot_night_end.min(1439)),
        updated_at,
    }
}

pub fn apply_desktop_app_appearance(
    settings: &mut hanstat::settings::Settings,
    app: &lan::AppAppearanceSync,
) -> bool {
    let mut dirty = false;
    let parsed_theme = match app.app_theme.as_str() {
        "yedu_system" => Some(hanstat::settings::Theme::YeduSystem),
        "yedu_day" => Some(hanstat::settings::Theme::YeduDay),
        "yedu_night" => Some(hanstat::settings::Theme::YeduNight),
        "system" => Some(hanstat::settings::Theme::System),
        "light" => Some(hanstat::settings::Theme::Light),
        "frappe" => Some(hanstat::settings::Theme::Frappe),
        "macchiato" => Some(hanstat::settings::Theme::Macchiato),
        "dark" => Some(hanstat::settings::Theme::Dark),
        _ => None,
    };
    if let Some(th) = parsed_theme
        && settings.theme != th
    {
        settings.theme = th;
        dirty = true;
    }
    if let Some(se) = app.seasonal_effects
        && settings.seasonal_effects != se
    {
        settings.seasonal_effects = se;
        dirty = true;
    }
    if let (Some(x), Some(y)) = (app.mascot_pos_x_tenths, app.mascot_pos_y_tenths) {
        let pos = Some([x as f32 / 10.0, y as f32 / 10.0]);
        if settings.mascot_pos != pos {
            settings.mascot_pos = pos;
            dirty = true;
        }
    }
    if let Some(s) = app.mascot_scale_hundredths {
        let scale = s.clamp(50, 250) as u8;
        if settings.mascot_scale != scale {
            settings.mascot_scale = scale;
            dirty = true;
        }
    }
    if let Some(m) = app.mascot_night_mins
        && settings.mascot_night != m.min(1439)
    {
        settings.mascot_night = m.min(1439);
        dirty = true;
    }
    if let Some(m) = app.mascot_night_end_mins
        && settings.mascot_night_end != m.min(1439)
    {
        settings.mascot_night_end = m.min(1439);
        dirty = true;
    }
    dirty
}

fn export_desktop_column_layout(cols: &Columns, updated_at: u64) -> lan::ColumnLayoutSync {
    let column_order: Vec<String> = cols.order.iter().map(|(c, _)| c.key()).collect();
    let hidden_columns: Vec<String> = cols
        .order
        .iter()
        .filter(|(_, shown)| !*shown)
        .map(|(c, _)| c.key())
        .collect();
    lan::ColumnLayoutSync {
        hidden_columns,
        column_order,
        updated_at,
    }
}

pub const DROPBOX_CONFIG_VERSION: u32 = 4;

/// Persisted Desktop Dropbox sync configuration (`dropbox/config.json`).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct DropboxDesktopConfig {
    #[serde(default)]
    pub config_version: u32,
    pub connected: bool,
    pub device_name: String,
    #[serde(default)]
    pub account_label: String,
    #[serde(default = "default_true_bool")]
    pub auto_sync: bool,
    pub last_sync_unix: u64,
    #[serde(default)]
    pub prefs: PeerSyncPrefs,
}

impl Default for DropboxDesktopConfig {
    fn default() -> Self {
        let device_name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Desktop".to_owned());
        Self {
            config_version: DROPBOX_CONFIG_VERSION,
            connected: false,
            device_name,
            account_label: String::new(),
            auto_sync: true,
            last_sync_unix: 0,
            prefs: PeerSyncPrefs::default(),
        }
    }
}

/// One book entry stored in the user's Dropbox App Folder (`/books/`).
#[derive(Clone, Debug)]
pub struct CloudBookEntry {
    pub book_id: String,
    pub remote_path: String,
    pub title: String,
    pub format: String,
    pub size_bytes: u64,
    pub local_present: bool,
}

fn dropbox_config_path() -> PathBuf {
    hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json")
}

pub fn load_dropbox_config() -> DropboxDesktopConfig {
    let path = dropbox_config_path();
    let raw = std::fs::read_to_string(&path).ok();
    let had_file = raw.is_some();
    let mut cfg: DropboxDesktopConfig = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if cfg.device_name.trim().is_empty() {
        cfg.device_name = DropboxDesktopConfig::default().device_name;
    }
    if had_file && cfg.config_version < DROPBOX_CONFIG_VERSION {
        cfg.prefs.migrate_to_v3(cfg.config_version);
        cfg.config_version = DROPBOX_CONFIG_VERSION;
        let _ = save_dropbox_config(&cfg);
    } else if !had_file {
        cfg.config_version = DROPBOX_CONFIG_VERSION;
    }
    cfg
}

pub fn save_dropbox_config(cfg: &DropboxDesktopConfig) -> Result<(), String> {
    let path = dropbox_config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    hanstat::saver::write(&path, json)?;
    invalidate_dropbox_connected_cache();
    Ok(())
}

static DROPBOX_CONN_CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> =
    std::sync::Mutex::new(None);

pub fn invalidate_dropbox_connected_cache() {
    if let Ok(mut g) = DROPBOX_CONN_CACHE.lock() {
        *g = None;
    }
}

/// `HANSTAT_NO_SYNC` set: no Dropbox sync at all. For test runs on a scratch
/// profile, which would otherwise find the user's Dropbox sign-in in the
/// system credential store and sync as a new device.
pub fn sync_disabled() -> bool {
    std::env::var_os("HANSTAT_NO_SYNC").is_some()
}

/// Check whether Dropbox sync is currently connected (cached 15s so `render()` never hits disk/DPAPI).
#[allow(dead_code)]
pub fn is_dropbox_connected() -> bool {
    if sync_disabled() {
        return false;
    }
    if let Ok(g) = DROPBOX_CONN_CACHE.lock()
        && let Some((at, v)) = *g
        && at.elapsed() < std::time::Duration::from_secs(15)
    {
        return v;
    }
    let cfg = load_dropbox_config();
    let val = cfg.connected || DROPBOX_SLOT.load().ok().flatten().is_some();
    if let Ok(mut g) = DROPBOX_CONN_CACHE.lock() {
        *g = Some((std::time::Instant::now(), val));
    }
    val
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

fn should_upload_dropbox_audio_batch(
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
    pub conflicts: Vec<SyncConflict>,
    pub import_paths: Vec<PathBuf>,
    pub deleted_book_ids: Vec<String>,
    pub reset_book_ids: Vec<String>,
    pub rekeyed_books: Vec<(String, String)>,
    pub applied_book_options: BTreeMap<String, BookOptions>,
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
    pub need_dict_reload: bool,
    pub need_lt_reload: bool,
    pub need_bookmarks_reload: bool,
    pub need_voices_reload: bool,
    pub need_custom_themes_reload: bool,
    pub need_saved_words_reload: bool,
    pub need_tts_reload: bool,
    pub need_recompute: bool,
}

/// Escape non-ASCII characters as `\uXXXX` for the `Dropbox-API-Arg` HTTP header.
fn dropbox_api_arg(v: &serde_json::Value) -> String {
    dropbox::api_arg_header(&v.to_string())
}

fn dropbox_post_with_retry<F>(mut call: F) -> Result<ureq::http::Response<ureq::Body>, String>
where
    F: FnMut() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
{
    let mut attempt = 0u32;
    loop {
        match call() {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if (status == 429 || status == 503) && attempt < 3 {
                    attempt += 1;
                    let wait = resp
                        .headers()
                        .get("Retry-After")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .unwrap_or(2u64 * u64::from(attempt))
                        .min(15);
                    std::thread::sleep(Duration::from_secs(wait));
                    continue;
                }
                return Ok(resp);
            }
            Err(e) => {
                if attempt < 2 {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(600 * u64::from(attempt)));
                    continue;
                }
                return Err(e.to_string());
            }
        }
    }
}

fn dropbox_fetch_account_label(agent: &ureq::Agent, auth: &str) -> Option<String> {
    let mut resp = dropbox_post_with_retry(|| {
        agent
            .post("https://api.dropboxapi.com/2/users/get_current_account")
            .header("Authorization", auth)
            .send(&[][..])
    })
    .ok()?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return None;
    }
    let body = resp.body_mut().read_to_string().ok()?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    let name = json
        .get("name")
        .and_then(|n| n.get("display_name"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .unwrap_or("");
    let email = json
        .get("email")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .unwrap_or("");
    match (!name.is_empty(), !email.is_empty()) {
        (true, true) => Some(format!("{name} ({email})")),
        (true, false) => Some(name.to_owned()),
        (false, true) => Some(email.to_owned()),
        (false, false) => None,
    }
}

fn dropbox_refresh_access_token(rpc_agent: &ureq::Agent) -> Result<String, String> {
    if sync_disabled() {
        return Err("Sync is off (HANSTAT_NO_SYNC)".to_owned());
    }
    let refresh_token = DROPBOX_SLOT
        .load()?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Dropbox is not connected yet. Sign in first.".to_owned())?;
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        percent_encode_form(refresh_token.trim()),
        APP_KEY
    );
    let mut tok_resp = dropbox_post_with_retry(|| {
        rpc_agent
            .post(OAUTH_TOKEN_URL)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(form.as_str())
    })
    .map_err(|e| format!("Dropbox token refresh failed: {e}"))?;
    let tok_status = tok_resp.status().as_u16();
    let tok_body = tok_resp.body_mut().read_to_string().unwrap_or_default();
    if tok_status != 200 {
        return Err(format!(
            "Dropbox auth error (HTTP {tok_status}): reconnect Dropbox"
        ));
    }
    let tok_json: serde_json::Value =
        serde_json::from_str(&tok_body).map_err(|e| format!("Invalid token JSON: {e}"))?;
    tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| "Dropbox did not return an access_token".to_owned())
}

fn dropbox_list_folder_all_meta(
    agent: &ureq::Agent,
    auth: &str,
    folder: &str,
    recursive: bool,
) -> Result<Vec<(String, String, u64)>, String> {
    dropbox_list_pages(folder, recursive, |url, body| {
        let mut resp = dropbox_post_with_retry(|| {
            agent
                .post(url)
                .header("Authorization", auth)
                .header("Content-Type", "application/json")
                .send(body.as_str())
        })
        .map_err(|e| format!("Dropbox list_folder failed: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        Ok((status, text))
    })
}

fn dropbox_list_pages(
    folder: &str,
    recursive: bool,
    mut post: impl FnMut(&str, String) -> Result<(u16, String), String>,
) -> Result<Vec<(String, String, u64)>, String> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    let mut relisted = false;
    loop {
        let (url, body) = match &cursor {
            None => (
                "https://api.dropboxapi.com/2/files/list_folder",
                serde_json::json!({ "path": folder, "recursive": recursive }).to_string(),
            ),
            Some(c) => (
                "https://api.dropboxapi.com/2/files/list_folder/continue",
                serde_json::json!({ "cursor": c }).to_string(),
            ),
        };
        let (status, text) = post(url, body)?;
        if status == 401 {
            return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
        }
        if status == 409 && cursor.is_some() && !relisted && text.contains("reset") {
            relisted = true;
            out.clear();
            cursor = None;
            continue;
        }
        if status == 409 && text.contains("not_found") {
            return Ok(Vec::new());
        }
        if !(200..300).contains(&status) {
            return Err(format!("Dropbox list_folder HTTP {status}: {text}"));
        }
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let entries = json["entries"]
            .as_array()
            .ok_or("Missing Dropbox entries")?;
        for ent in entries {
            if ent.get(".tag").and_then(|s| s.as_str()) != Some("file") {
                continue;
            }
            let lower = ent
                .get("path_lower")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_owned();
            let display = ent
                .get("path_display")
                .and_then(|s| s.as_str())
                .unwrap_or(&lower)
                .to_owned();
            let size = ent.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if !lower.is_empty() {
                out.push((lower, display, size));
            }
        }
        if !json["has_more"]
            .as_bool()
            .ok_or("Missing Dropbox pagination flag")?
        {
            break;
        }
        let next = json["cursor"]
            .as_str()
            .filter(|v| !v.is_empty() && Some(*v) != cursor.as_deref())
            .ok_or("Invalid Dropbox continuation cursor")?;
        cursor = Some(next.to_owned());
    }
    Ok(out)
}

fn dropbox_list_folder_all(
    agent: &ureq::Agent,
    auth: &str,
    folder: &str,
    recursive: bool,
) -> Result<Vec<(String, String)>, String> {
    Ok(
        dropbox_list_folder_all_meta(agent, auth, folder, recursive)?
            .into_iter()
            .map(|(l, d, _)| (l, d))
            .collect(),
    )
}

fn sync_progress_cloud(
    rpc: &ureq::Agent,
    content: &ureq::Agent,
    auth: &str,
    mask: u8,
) -> Result<(), String> {
    hanstat::progress_history::flush();
    let paths = dropbox_list_folder_all(rpc, auth, "/progress-v1", false)?
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    sync_progress_pages(
        mask,
        paths,
        |v| hanstat::progress_history::request(v).map_err(|e| e.to_string()),
        |path| dropbox_download_bytes(content, auth, path, 1048576),
        |path, bytes| dropbox_upload_bytes(content, auth, path, bytes).map(|_| ()),
    )
}

fn sync_progress_pages(
    mask: u8,
    paths: Vec<String>,
    mut request: impl FnMut(serde_json::Value) -> Result<serde_json::Value, String>,
    mut download: impl FnMut(&str) -> Result<Vec<u8>, String>,
    mut upload: impl FnMut(&str, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    use serde_json::{Value, json};
    const DIR: &str = "/progress-v1";
    let names = paths
        .iter()
        .filter_map(|path| path.rsplit('/').next())
        .collect::<Vec<_>>();
    let manifest = request(json!({"op":"cloud","mask":mask,"names":names}))?;
    for name in manifest["download"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let data = download(&format!("{DIR}/{name}"))?;
        let chunk: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        let hash = chunk["checksum"].as_str().ok_or("Missing checksum")?;
        if !name.ends_with(&format!("-{hash}.json")) {
            return Err("Progress file mismatch".into());
        }
        let category = name
            .split('-')
            .next()
            .unwrap_or_default()
            .parse::<u8>()
            .map_err(|e| e.to_string())?;
        request(json!({"op":"receive","category":category,"chunk":chunk}))?;
    }
    let id = manifest["device"].as_str().ok_or("Missing device")?;
    for category in [1u8, 2, 4, 8].into_iter().filter(|n| mask & n != 0) {
        let mut cursor = manifest["cursor"][category.to_string()]
            .as_i64()
            .unwrap_or_default();
        loop {
            let page = request(json!({"op":"page","cursor":cursor,"category":category}))?;
            if page["done"] == true {
                break;
            }
            cursor = page["cursor"].as_i64().ok_or("Missing cursor")?;
            let hash = page["checksum"].as_str().ok_or("Missing checksum")?;
            upload(
                &format!("{DIR}/{category}-{id}-{cursor}-{hash}.json"),
                page.to_string().as_bytes(),
            )?;
        }
    }
    Ok(())
}

fn dropbox_download_bytes(
    agent: &ureq::Agent,
    auth: &str,
    remote_path: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let arg = dropbox_api_arg(&serde_json::json!({ "path": remote_path }));
    let mut resp = dropbox_post_with_retry(|| {
        agent
            .post("https://content.dropboxapi.com/2/files/download")
            .header("Authorization", auth)
            .header("Dropbox-API-Arg", &arg)
            .send(&[][..])
    })
    .map_err(|e| format!("Dropbox download {remote_path} failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
    }
    if !(200..300).contains(&status) {
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox download HTTP {status} for {remote_path}: {body}"
        ));
    }
    resp.body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()
        .map_err(|e| format!("Dropbox download read failed for {remote_path}: {e}"))
}

fn dropbox_upload_bytes(
    agent: &ureq::Agent,
    auth: &str,
    remote_path: &str,
    data: &[u8],
) -> Result<(), String> {
    let arg = dropbox_api_arg(&serde_json::json!({
        "path": remote_path,
        "mode": "overwrite",
        "autorename": false,
        "mute": true,
    }));
    let mut resp = dropbox_post_with_retry(|| {
        agent
            .post("https://content.dropboxapi.com/2/files/upload")
            .header("Authorization", auth)
            .header("Dropbox-API-Arg", &arg)
            .header("Content-Type", "application/octet-stream")
            .send(data)
    })
    .map_err(|e| format!("Dropbox upload {remote_path} failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
    }
    if !(200..300).contains(&status) {
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox upload HTTP {status} for {remote_path}: {body}"
        ));
    }
    Ok(())
}

fn dropbox_download_to_file(
    agent: &ureq::Agent,
    auth: &str,
    remote_path: &str,
    dest_path: &std::path::Path,
    max_bytes: u64,
) -> Result<u64, String> {
    use std::io::Read as _;
    let arg = dropbox_api_arg(&serde_json::json!({ "path": remote_path }));
    let mut resp = dropbox_post_with_retry(|| {
        agent
            .post("https://content.dropboxapi.com/2/files/download")
            .header("Authorization", auth)
            .header("Dropbox-API-Arg", &arg)
            .send(&[][..])
    })
    .map_err(|e| format!("Dropbox download {remote_path} failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
    }
    if !(200..300).contains(&status) {
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox download HTTP {status} for {remote_path}: {body}"
        ));
    }
    let mut out =
        std::fs::File::create(dest_path).map_err(|e| format!("Cannot create staging file: {e}"))?;
    let mut reader = resp
        .body_mut()
        .as_reader()
        .take(max_bytes.saturating_add(1));
    let copied = std::io::copy(&mut reader, &mut out)
        .map_err(|e| format!("Dropbox download read failed for {remote_path}: {e}"))?;
    if copied > max_bytes {
        let _ = std::fs::remove_file(dest_path);
        return Err(format!("Dropbox file {remote_path} exceeds size limit."));
    }
    Ok(copied)
}

fn dropbox_upload_file(
    agent: &ureq::Agent,
    auth: &str,
    remote_path: &str,
    src_path: &std::path::Path,
) -> Result<(), String> {
    let arg = dropbox_api_arg(&serde_json::json!({
        "path": remote_path,
        "mode": "overwrite",
        "autorename": false,
        "mute": true,
    }));
    let mut resp = dropbox_post_with_retry(|| {
        let file = std::fs::File::open(src_path).map_err(ureq::Error::Io)?;
        agent
            .post("https://content.dropboxapi.com/2/files/upload")
            .header("Authorization", auth)
            .header("Dropbox-API-Arg", &arg)
            .header("Content-Type", "application/octet-stream")
            .send(file)
    })
    .map_err(|e| format!("Dropbox upload {remote_path} failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
    }
    if !(200..300).contains(&status) {
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox upload HTTP {status} for {remote_path}: {body}"
        ));
    }
    Ok(())
}

/// Best-effort Dropbox `/2/files/delete_v2` call. Treats `409 path_lookup/not_found` as success.
fn dropbox_delete_path(agent: &ureq::Agent, auth: &str, remote_path: &str) -> Result<(), String> {
    let body = serde_json::json!({ "path": remote_path }).to_string();
    let mut resp = dropbox_post_with_retry(|| {
        agent
            .post("https://api.dropboxapi.com/2/files/delete_v2")
            .header("Authorization", auth)
            .header("Content-Type", "application/json")
            .send(body.as_str())
    })
    .map_err(|e| format!("Dropbox delete {remote_path} failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err("Dropbox authorization expired. Reconnect Dropbox.".to_owned());
    }
    if (200..300).contains(&status) {
        return Ok(());
    }
    let resp_body = resp.body_mut().read_to_string().unwrap_or_default();
    if status == 409 && resp_body.contains("not_found") {
        return Ok(());
    }
    Err(format!(
        "Dropbox delete HTTP {status} for {remote_path}: {resp_body}"
    ))
}

fn dropbox_staging_dir() -> PathBuf {
    hanstat::models::cache_dir().join("dropbox-stage")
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
    mut input: DropboxSyncInput,
) -> Result<DropboxSyncOutcome, String> {
    if sync_disabled() {
        return Err("Sync is off (HANSTAT_NO_SYNC)".to_owned());
    }
    let _ = reading_stats::deduplicate_sessions_once();
    let refresh_token = DROPBOX_SLOT
        .load()?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Dropbox is not connected yet. Sign in first.".to_owned())?;

    let rpc_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let content_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .build()
        .into();

    // 1. Exchange refresh token for fresh short-lived access token
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        percent_encode_form(refresh_token.trim()),
        APP_KEY
    );
    let mut tok_resp = dropbox_post_with_retry(|| {
        rpc_agent
            .post(OAUTH_TOKEN_URL)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(form.as_str())
    })
    .map_err(|e| format!("Dropbox token refresh failed: {e}"))?;
    let tok_status = tok_resp.status().as_u16();
    let tok_body = tok_resp.body_mut().read_to_string().unwrap_or_default();
    if tok_status != 200 {
        return Err(format!(
            "Dropbox auth error (HTTP {tok_status}): reconnect Dropbox"
        ));
    }
    let tok_json: serde_json::Value =
        serde_json::from_str(&tok_body).map_err(|e| format!("Invalid token JSON: {e}"))?;
    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Dropbox did not return an access_token".to_owned())?
        .to_owned();
    let auth_header = format!("Bearer {access_token}");

    let identity = DesktopIdentity::load_or_create()?;
    let device_id = identity.device_id.clone();
    let mut cfg = load_dropbox_config();
    if cfg.account_label.trim().is_empty()
        && let Some(label) = dropbox_fetch_account_label(&rpc_agent, &auth_header)
    {
        cfg.account_label = label;
    }
    let device_name = cfg.device_name.clone();
    let my_path = dropbox::device_state_path(&device_id);
    let prefs = input.prefs;
    if prefs.progress_mask() != 0 {
        sync_progress_cloud(
            &rpc_agent,
            &content_agent,
            &auth_header,
            prefs.progress_mask(),
        )?;
    }

    // 2. List & download all remote device states (+ optional `_extra.json` sidecars), `/books`, and `/audio` (paginated)
    let device_entries = dropbox_list_folder_all(&rpc_agent, &auth_header, DEVICES_FOLDER, false)?;
    let mut extra_paths_by_lower: BTreeMap<String, String> = BTreeMap::new();
    for (p_lower, p_disp) in &device_entries {
        if p_lower.ends_with("_extra.json") {
            extra_paths_by_lower.insert(p_lower.clone(), p_disp.clone());
        }
    }
    let my_extra_path = dropbox::device_extra_state_path(&device_id);
    let own_had_extra = extra_paths_by_lower.contains_key(&my_extra_path.to_ascii_lowercase());
    let mut remotes: Vec<DeviceCloudState> = Vec::new();
    let mut own_previous_state: Option<DeviceCloudState> = None;
    let mut pre_warnings: Vec<String> = Vec::new();
    for (p_lower, p_disp) in device_entries {
        if !p_lower.ends_with(".json") || p_lower.ends_with("_extra.json") {
            continue;
        }
        let raw = match dropbox_download_bytes(&content_agent, &auth_header, &p_disp, 16 << 20) {
            Ok(b) => b,
            Err(e) => {
                pre_warnings.push(format!("Could not download {p_disp}: {e}"));
                continue;
            }
        };
        let mut state = match serde_json::from_slice::<DeviceCloudState>(&raw) {
            Ok(s) => s,
            Err(e) => {
                pre_warnings.push(format!("Skipped unreadable device state {p_disp}: {e}"));
                continue;
            }
        };
        if let Err(reason) = dropbox::validate_device_state(&state) {
            pre_warnings.push(format!(
                "Skipped invalid device state {} ({}): {reason}",
                state.device_name, p_disp
            ));
            continue;
        }
        let extra_key = dropbox::device_extra_state_path(&state.device_id).to_ascii_lowercase();
        if let Some(extra_disp) = extra_paths_by_lower.get(&extra_key)
            && let Ok(extra_raw) = dropbox_download_bytes(
                &content_agent,
                &auth_header,
                extra_disp,
                dropbox::MAX_STATE_BYTES,
            )
            && let Ok(extra) = serde_json::from_slice::<dropbox::DeviceExtraState>(&extra_raw)
        {
            if state.settings.saved_words.is_none() && extra.saved_words.is_some() {
                state.settings.saved_words = extra.saved_words;
            }
            if state.settings.vocabulary.is_none() && extra.vocabulary.is_some() {
                state.settings.vocabulary = extra.vocabulary;
            }
        }
        if p_lower.eq_ignore_ascii_case(&my_path) || state.device_id == device_id {
            own_previous_state = Some(state);
        } else {
            remotes.push(state);
        }
    }
    remotes.sort_by_key(|r| r.updated_at);

    let book_entries =
        dropbox_list_folder_all(&rpc_agent, &auth_header, BOOKS_FOLDER, false).unwrap_or_default();
    let mut cloud_books_map: BTreeMap<String, (String, BookFormat)> = BTreeMap::new();
    for (p_lower, p_disp) in book_entries {
        let fname = p_lower.rsplit('/').next().unwrap_or("");
        if let Some((stem, ext)) = fname.rsplit_once('.')
            && lan::is_book_id(stem)
        {
            let fmt = if ext == "txt" {
                BookFormat::Txt
            } else if ext == "epub" {
                BookFormat::Epub
            } else {
                continue;
            };
            cloud_books_map.insert(stem.to_owned(), (p_disp, fmt));
        }
    }

    let audio_entries = if prefs.audio {
        dropbox_list_folder_all(&rpc_agent, &auth_header, AUDIO_FOLDER, true).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut cloud_audio_paths: HashSet<String> =
        audio_entries.into_iter().map(|(lower, _)| lower).collect();

    let voice_entries = if prefs.audio {
        dropbox_list_folder_all(&rpc_agent, &auth_header, VOICES_FOLDER, false).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut cloud_voices_map: BTreeMap<String, String> = BTreeMap::new();
    for (p_lower, p_disp) in voice_entries {
        let fname = p_lower.rsplit('/').next().unwrap_or("");
        if let Some(stem) = fname.strip_suffix(".voice")
            && lan::is_voice_id(stem)
        {
            cloud_voices_map.insert(stem.to_owned(), p_disp);
        }
    }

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
    let mut revisions = Revisions::load();
    let mut ts = SettingsSyncTimestamps::load();
    let mut tombstones = LocalSyncTombstones::load();
    let mut accepted_places: Vec<(String, lan::Place, usize)> = Vec::new();
    let mut forgotten_revs: Vec<String> = Vec::new();
    let mut acked_revs: Vec<(String, String)> = Vec::new();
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
    if let Some(prev) = own_previous_state {
        tombstones.merge_remote(&prev.tombstones);
        for (bid, bstate) in prev.books {
            let valid: Vec<CloudAudioPack> = bstate
                .audio_packs
                .into_iter()
                .filter(|pack| {
                    let expected =
                        dropbox::cloud_audio_pack_path(&bid, &pack.hash).to_ascii_lowercase();
                    cloud_audio_paths.contains(&expected)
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

    // Apply incoming rekeyed_books tombstones (migrate local books/stats/places/saved-items).
    for (old_id, rk) in &tombstones.synced.rekeyed_books {
        if local_books.contains_key(old_id)
            && !input.pending_delete_ids.contains(old_id)
            && old_id != &rk.new_id
        {
            outcome
                .rekeyed_books
                .push((old_id.clone(), rk.new_id.clone()));
            outcome.need_recompute = true;
        }
    }

    // Apply incoming saved-item deletion tombstones locally.
    for (bid, del_map) in &tombstones.synced.deleted_saved_items {
        if lan_saved::prune_deleted(bid, del_map).unwrap_or(false) {
            outcome.need_bookmarks_reload = true;
            saved_merged += 1;
        }
    }
    // Prune locally cached audio & synced binary assets superseded by incoming tombstones.
    prune_local_audio_for_tombstones(&tombstones.synced);
    if prune_local_assets_for_tombstones(&tombstones.synced) {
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
        .map(|(bid, (path, _))| (bid.clone(), path.clone()))
        .collect();
    for (bid, remote_path) in cloud_to_delete {
        if dropbox_delete_path(&rpc_agent, &auth_header, &remote_path).is_ok() {
            cloud_books_map.remove(&bid);
        }
        let audio_folder = format!("{AUDIO_FOLDER}/{bid}");
        let audio_prefix = format!("{}/", audio_folder.to_ascii_lowercase());
        if cloud_audio_paths
            .iter()
            .any(|p| p.starts_with(&audio_prefix))
            && dropbox_delete_path(&rpc_agent, &auth_header, &audio_folder).is_ok()
        {
            cloud_audio_paths.retain(|p| !p.starts_with(&audio_prefix));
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
        let staging = tempfile::tempdir().ok();
        for (bid, (title, filename, fmt, remote_added_at)) in candidates {
            let Some((remote_path, _)) = cloud_books_map.get(&bid) else {
                continue;
            };
            let Some(ref stg) = staging else {
                continue;
            };
            let safe_stem: String = filename
                .rsplit_once('.')
                .map_or(filename.as_str(), |(s, _)| s)
                .chars()
                .filter(|c| {
                    !c.is_control()
                        && !matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
                })
                .take(75)
                .collect();
            let clean_name = if safe_stem.trim().is_empty() {
                format!("Book.{}", fmt.extension())
            } else {
                format!("{}.{}", safe_stem.trim(), fmt.extension())
            };
            let tmp_dir = stg.path().join(&bid);
            if std::fs::create_dir_all(&tmp_dir).is_err() {
                continue;
            }
            let tmp_file = tmp_dir.join(&clean_name);
            if dropbox_download_to_file(
                &content_agent,
                &auth_header,
                remote_path,
                &tmp_file,
                fmt.max_bytes(),
            )
            .is_err()
            {
                continue;
            }
            let Ok((digest, _)) = hanstat_reading_core::models::sha256_file(&tmp_file) else {
                let _ = std::fs::remove_file(&tmp_file);
                continue;
            };
            if digest != bid {
                let _ = std::fs::remove_file(&tmp_file);
                continue;
            }
            if let Ok(imported) = hanstat::books::import(&books_dir, &tmp_file, Some(&bid)) {
                tombstones.record_book_synced_import(&bid, remote_added_at);
                local_books.insert(bid.clone(), (title, imported.path.clone()));
                outcome.import_paths.push(imported.path);
                outcome.need_recompute = true;
                books_downloaded += 1;
            }
        }
    }

    // 4. Step B: Merge all remote device states (sessions, books, places, audio packs, settings, LastingTales, new v3 categories)
    let mut merged_catalogues = load_desktop_catalogue_registry(&local_books);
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
                .unwrap_or(false)
            {
                outcome.need_bookmarks_reload = true;
                saved_merged += 1;
            }

            if prefs.audio {
                for pack in &bstate.audio_packs {
                    let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                    if cloud_audio_paths.contains(&remote_pack.to_ascii_lowercase()) {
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
                    if lan::should_apply_scalar_setting(local_opt_ts, opts.updated_at) {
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
                    outcome.applied_shelf.insert(bid.clone(), sh.clone());
                }
            }

            let reset_ts = tombstones.synced.book_resets.get(bid).copied().unwrap_or(0);
            if prefs.places
                && let Some(ref incoming) = bstate.place
                && (reset_ts == 0 || incoming.updated_at > reset_ts)
            {
                let expected_left = input.expected_places.get(bid).copied().flatten();
                let current_left = reading_stats::left_at(bid);
                let same_as_expected = match (expected_left, current_left) {
                    (Some(a), Some(b)) => a.same_location(b),
                    (None, None) => true,
                    _ => false,
                };
                if !same_as_expected {
                    outcome.warnings.push(format!(
                        "Kept your newer local reading position for \"{}\" (moved while syncing).",
                        bstate.title
                    ));
                } else {
                    let local_place = resolve_desktop_place(&mut revisions, bid, local_path)
                        .or_else(|| revisions.get(bid));
                    let mut change = lan::compare_places(local_place.as_ref(), incoming);
                    if local_place.is_none() && current_left.is_some() {
                        change = PlaceChange::Conflict;
                    }
                    match change {
                        PlaceChange::Apply => {
                            match hanstat::android_lan_core::transport::read_position(
                                local_path,
                                bid,
                                incoming,
                                bstate.options,
                            ) {
                                Ok((offset, _)) => {
                                    if revisions.accept(bid, incoming.clone(), offset).is_ok() {
                                        accepted_places.push((
                                            bid.clone(),
                                            incoming.clone(),
                                            offset,
                                        ));
                                        places_applied += 1;
                                        conflicts_by_book
                                            .remove(&(bid.clone(), remote.device_id.clone()));
                                    }
                                }
                                Err(e) => {
                                    outcome.warnings.push(format!(
                                        "Could not apply remote position for \"{}\" (kept local position): {e}",
                                        bstate.title
                                    ));
                                }
                            }
                        }
                        PlaceChange::Same => {
                            if let Some(ref lp) = local_place {
                                revisions.acknowledge(bid, &lp.revision);
                                acked_revs.push((bid.clone(), lp.revision.clone()));
                            }
                            conflicts_by_book.remove(&(bid.clone(), remote.device_id.clone()));
                        }
                        PlaceChange::Conflict => {
                            let local_ch = local_place
                                .as_ref()
                                .map(|p| p.locator.spine as usize + 1)
                                .or_else(|| current_left.map(|p| p.spine as usize + 1))
                                .unwrap_or(1);
                            conflicts_by_book.insert(
                                (bid.clone(), remote.device_id.clone()),
                                SyncConflict {
                                    book_id: bid.clone(),
                                    title: bstate.title.clone(),
                                    source_device: remote.device_name.clone(),
                                    local_chapter: local_ch,
                                    remote_chapter: incoming.locator.spine as usize + 1,
                                    remote_place: incoming.clone(),
                                },
                            );
                        }
                        PlaceChange::Older => {}
                    }
                }
            }

            if prefs.audio && !bstate.audio_packs.is_empty() {
                let local_audio = crate::tts_engine::collect_book_audio_files(bid, local_path);
                for pack in &bstate.audio_packs {
                    let remote_pack = dropbox::cloud_audio_pack_path(bid, &pack.hash);
                    if !cloud_audio_paths.contains(&remote_pack.to_ascii_lowercase()) {
                        continue;
                    }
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
                    let stage = dropbox_staging_dir();
                    let _ = std::fs::create_dir_all(&stage);
                    let tmp_zip = stage.join(format!("dl_{}_{}.zip", bid, pack.hash));
                    if dropbox_download_to_file(
                        &content_agent,
                        &auth_header,
                        &remote_pack,
                        &tmp_zip,
                        MAX_CLOUD_AUDIO_PACK_BYTES,
                    )
                    .is_ok()
                    {
                        if let Ok(n) = dropbox::extract_audio_pack_zip_to_dir(
                            &tmp_zip,
                            &pack.hash,
                            &crate::tts_engine::book_audio_cache_dir(bid),
                        ) {
                            audio_downloaded += n;
                        }
                        let _ = std::fs::remove_file(&tmp_zip);
                    }
                }
            }
        }

        // Merge settings from this remote device (NEVER inflate with fallback_ts!)
        let rset = &remote.settings;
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
                    font_size: input.reader.font_size.round().clamp(12.0, 48.0) as u16,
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
                            font_size: input.reader.font_size.round().clamp(12.0, 48.0) as u16,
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
            let do_order = prefs.dict_order && ts.should_apply("dict_order", rts("dict_order"));
            let do_enabled =
                prefs.dict_enabled && ts.should_apply("dict_enabled", rts("dict_enabled"));
            if (do_order || do_enabled)
                && apply_dictionary_config(dcfg, do_order, do_enabled).is_ok()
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
            merge_vocabulary_config(&mut input.known, vcfg);
            tombstones.prune_unmarked_read(&mut input.known);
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
            && reading_stats::merge_goal_history_sync(gh).unwrap_or(false)
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.tracker
            && let Some(tracker) = rset.tracker
            && ts.should_apply("tracker", rts("tracker"))
            && reading_stats::apply_tracker_sync_settings(tracker).is_ok()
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
            && let Ok(lt_changed) = apply_lastingtales_sync(&mut input.settings, lt_sync, &mut ts)
            && lt_changed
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
            && crate::saved_words::merge_sync(sw).unwrap_or(false)
        {
            outcome.need_saved_words_reload = true;
            settings_applied = true;
        }
        if prefs.hidden_recent
            && let Some(ref hr) = rset.hidden_recent
            && reading_stats::merge_hidden_recent_sync(hr).unwrap_or(false)
        {
            settings_applied = true;
        }
        if prefs.custom_themes
            && let Some(ref ct) = rset.custom_themes
            && merge_desktop_custom_themes(ct).unwrap_or(false)
        {
            outcome.need_custom_themes_reload = true;
            settings_applied = true;
        }
        if prefs.reading_plan
            && let Some(ref rp) = rset.reading_plan
            && merge_desktop_reading_plan(rp, &BTreeMap::new()).unwrap_or(false)
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.analysis_overrides
            && let Some(ref ao) = rset.analysis_overrides
        {
            let (ao_changed, applied_opts) =
                merge_desktop_analysis_overrides(&mut input.settings, ao);
            for (bid, opts) in applied_opts {
                outcome.applied_book_options.insert(bid, opts);
            }
            if ao_changed {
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
                let _ = save_desktop_catalogue_registry(&merged_catalogues);
                settings_applied = true;
            }
            let now_ms = now_unix_ms();
            for (loser, winner) in rekeys {
                tombstones.record_book_rekeyed(&loser, &winner, now_ms);
                if local_books.contains_key(&loser) {
                    outcome.rekeyed_books.push((loser, winner));
                    outcome.need_recompute = true;
                }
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
            && ts.should_apply("anki_config", rts("anki_config").max(anki_sync.updated_at))
            && apply_desktop_anki_config(anki_sync).unwrap_or(false)
        {
            ts.adopt("anki_config", rts("anki_config").max(anki_sync.updated_at));
            settings_applied = true;
        }
        if prefs.popup_settings
            && let Some(ref pop_sync) = rset.popup_settings
            && ts.should_apply(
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
            && ts.should_apply("tts_prefs", rts("tts_prefs").max(tp.updated_at))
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
        {
            outcome.need_recompute = true;
            settings_applied = true;
        }
        if prefs.user_dict_overrides
            && let Some(ref ud) = rset.user_dict_overrides
            && merge_desktop_user_dict_overrides(ud)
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
            input.reader.font_size = f32::from(typo.font_size).clamp(12.0, 48.0);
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
    ts.merge_and_save();

    // 5. Step C: Auto-upload local books missing from Dropbox when `prefs.book_files` is enabled
    if prefs.book_files {
        for (bid, (_, path)) in &local_books {
            if cloud_books_map.contains_key(bid) || input.pending_delete_ids.contains(bid) {
                continue;
            }
            let fmt = if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
            {
                BookFormat::Txt
            } else {
                BookFormat::Epub
            };
            let Ok(meta) = std::fs::metadata(path) else {
                continue;
            };
            if meta.len() == 0 || meta.len() > fmt.max_bytes() {
                continue;
            }
            let Ok((actual_hash, _)) = hanstat_reading_core::models::sha256_file(path) else {
                continue;
            };
            if actual_hash != *bid {
                continue;
            }
            let remote_book = dropbox::cloud_book_path(bid, fmt);
            if dropbox_upload_file(&content_agent, &auth_header, &remote_book, path).is_ok() {
                cloud_books_map.insert(bid.clone(), (remote_book, fmt));
                books_uploaded += 1;
            }
        }
    }

    // 6. Step D: Auto-upload incremental audio packs (DuChinese + TTS + profiles) when `prefs.audio` is enabled.
    // While a book is actively open in the reader during background auto-sync, wait until either
    // native chapter audio arrives, >= 20 TTS clips accumulate, or 5 minutes of quiet pass (closing
    // the reader or clicking Sync now flushes immediately). Compact packs when approaching the 64-pack cap.
    if prefs.audio {
        let now_sys = std::time::SystemTime::now();
        for (bid, (_, path)) in &local_books {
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
            let stage = dropbox_staging_dir();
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
                        let uploaded_ok = if cloud_audio_paths.contains(&lower_pack) {
                            true
                        } else {
                            dropbox_upload_file(
                                &content_agent,
                                &auth_header,
                                &remote_pack,
                                &zip_path,
                            )
                            .is_ok()
                        };
                        let _ = std::fs::remove_file(&zip_path);
                        if uploaded_ok {
                            cloud_audio_paths.insert(lower_pack);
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
                            if dropbox_delete_path(&rpc_agent, &auth_header, &del_path).is_ok() {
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
                        let uploaded_ok = if cloud_audio_paths.contains(&lower_pack) {
                            true
                        } else {
                            dropbox_upload_file(
                                &content_agent,
                                &auth_header,
                                &remote_pack,
                                &zip_path,
                            )
                            .is_ok()
                        };
                        let _ = std::fs::remove_file(&zip_path);
                        if uploaded_ok {
                            cloud_audio_paths.insert(lower_pack);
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
    let mut exported_revs: Vec<(String, String)> = Vec::new();
    for (id, (title, path)) in local_books.iter().take(lan::MAX_BOOKS) {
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
            resolve_desktop_place(&mut revisions, id, path).map(|mut p| {
                if let Ok((_, passage)) =
                    hanstat::android_lan_core::transport::read_position(path, id, &p, None)
                {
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
                    traditional: None,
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
        } else {
            Vec::new()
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
                has_cloud_file: cloud_books_map.contains_key(id),
                place,
                options,
                shelf,
                saved_items,
                audio_packs,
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
    if prefs.saved_words
        && let Ok(sw) = crate::saved_words::export_sync()
        && sw.any()
    {
        exported_settings.saved_words = Some(sw);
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
    if prefs.reading_plan {
        let rp = export_desktop_reading_plan(&BTreeMap::new());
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
    if prefs.dict_bundles {
        exported_settings.dict_manifest = export_desktop_dict_manifest(ts.get("dict_manifest"));
    }
    if prefs.tts_prefs {
        exported_settings.tts_prefs = Some(export_desktop_tts_prefs(ts.get("tts_prefs")));
    }
    if prefs.book_style_ratings {
        let (hist, _) = hanstat::history::History::load();
        let ratings = export_desktop_book_style_ratings(&hist);
        if ratings.any() {
            exported_settings.book_style_ratings = Some(ratings);
        }
    }
    if prefs.user_dict_overrides {
        let ud = export_desktop_user_dict_overrides();
        if ud.any() {
            exported_settings.user_dict_overrides = Some(ud);
        }
    }
    if prefs.app_appearance {
        exported_settings.app_appearance = Some(export_desktop_app_appearance(
            &input.settings,
            ts.get("app_appearance"),
        ));
    }
    exported_settings.updated_at = ts.0.updated_at;

    let exported_sessions = if prefs.sessions {
        hanstat::reading_stats::export_sync_sessions()
    } else {
        Vec::new()
    };

    let mut exported_voices: BTreeMap<String, CloudVoiceState> = BTreeMap::new();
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
            .map(|(vid, p)| (vid.clone(), p.clone()))
            .collect();
        for (vid, remote_path) in cloud_voices_to_delete {
            if dropbox_delete_path(&rpc_agent, &auth_header, &remote_path).is_ok() {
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
            let Some(remote_path) = cloud_voices_map.get(&vid) else {
                continue;
            };
            let Ok(bytes) = dropbox_download_bytes(
                &content_agent,
                &auth_header,
                remote_path,
                MAX_CLOUD_VOICE_BYTES,
            ) else {
                continue;
            };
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
        for (vid, _) in local_voices.iter().take(MAX_CLOUD_VOICES) {
            if cloud_voices_map.contains_key(vid) {
                continue;
            }
            let Ok(bytes) = voice_store.export_voice_bytes(vid) else {
                continue;
            };
            let remote_path = dropbox::cloud_voice_path(vid);
            if dropbox_upload_bytes(&content_agent, &auth_header, &remote_path, &bytes).is_ok() {
                cloud_voices_map.insert(vid.clone(), remote_path);
                voices_uploaded += 1;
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

    // 6b. Opt-IN Dropbox binary asset folders (Decision D4: all default OFF).
    let mut assets_synced = 0usize;
    if prefs.custom_fonts {
        let (dl, ul) = sync_dropbox_asset_folder(
            &rpc_agent,
            &content_agent,
            &auth_header,
            "font",
            dropbox::ASSETS_FONTS_FOLDER,
            &hanstat::models::app_dir().join("fonts"),
            &["ttf", "otf", "woff2", "ttc"],
            dropbox::MAX_CLOUD_FONT_BYTES,
            64,
            &tombstones.synced,
        );
        assets_synced += dl + ul;
    }
    if prefs.vn_backgrounds {
        let (dl, ul) = sync_dropbox_asset_folder(
            &rpc_agent,
            &content_agent,
            &auth_header,
            "vn_bg",
            dropbox::ASSETS_VN_BG_FOLDER,
            &hanstat::models::app_dir().join("vn-backgrounds"),
            &["jpg", "jpeg", "png", "webp"],
            dropbox::MAX_CLOUD_VN_BG_BYTES,
            64,
            &tombstones.synced,
        );
        assets_synced += dl + ul;
    }
    if prefs.mascot_sound {
        let local_sound = hanstat::models::app_dir().join("goal-sound.opus");
        let remote_sound = format!("{}/goal-sound.opus", dropbox::ASSETS_GOAL_SOUND_FOLDER);
        let remote_meta = dropbox_list_folder_all_meta(
            &rpc_agent,
            &auth_header,
            dropbox::ASSETS_GOAL_SOUND_FOLDER,
            false,
        )
        .unwrap_or_default();
        let remote_entry = remote_meta
            .into_iter()
            .find(|(low, _, _)| low.ends_with("/goal-sound.opus"));
        let local_sz = std::fs::metadata(&local_sound).ok().map(|m| m.len());
        match (local_sz, remote_entry) {
            (Some(lsz), None) if lsz > 0 && lsz <= dropbox::MAX_CLOUD_GOAL_SOUND_BYTES => {
                if dropbox_upload_file(&content_agent, &auth_header, &remote_sound, &local_sound)
                    .is_ok()
                {
                    assets_synced += 1;
                }
            }
            (None, Some((_, rdisp, rsz)))
                if rsz > 0 && rsz <= dropbox::MAX_CLOUD_GOAL_SOUND_BYTES =>
            {
                let tmp = hanstat::models::app_dir().join(".tmp-goal-sound.opus");
                if dropbox_download_to_file(
                    &content_agent,
                    &auth_header,
                    &rdisp,
                    &tmp,
                    dropbox::MAX_CLOUD_GOAL_SOUND_BYTES,
                )
                .is_ok()
                {
                    let _ = hanstat::android_lan_core::transport::atomic_replace_file(
                        &tmp,
                        &local_sound,
                    );
                    assets_synced += 1;
                } else {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            (Some(lsz), Some((_, rdisp, rsz))) if lsz != rsz => {
                if lsz > 0
                    && lsz <= dropbox::MAX_CLOUD_GOAL_SOUND_BYTES
                    && outcome.applied_mascot_sound.is_none()
                {
                    if dropbox_upload_file(
                        &content_agent,
                        &auth_header,
                        &remote_sound,
                        &local_sound,
                    )
                    .is_ok()
                    {
                        assets_synced += 1;
                    }
                } else if rsz > 0 && rsz <= dropbox::MAX_CLOUD_GOAL_SOUND_BYTES {
                    let tmp = hanstat::models::app_dir().join(".tmp-goal-sound.opus");
                    if dropbox_download_to_file(
                        &content_agent,
                        &auth_header,
                        &rdisp,
                        &tmp,
                        dropbox::MAX_CLOUD_GOAL_SOUND_BYTES,
                    )
                    .is_ok()
                    {
                        let _ = hanstat::android_lan_core::transport::atomic_replace_file(
                            &tmp,
                            &local_sound,
                        );
                        assets_synced += 1;
                    } else {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
            }
            _ => {}
        }
    }
    if prefs.dict_bundles {
        let (dl, ul) =
            sync_dropbox_dict_bundles(&rpc_agent, &content_agent, &auth_header, &tombstones.synced);
        if dl > 0 {
            outcome.need_dict_reload = true;
        }
        assets_synced += dl + ul;
    }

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
    dropbox::sanitize_device_state(&mut local_state);
    if let Err(reason) = dropbox::validate_device_state(&local_state) {
        return Err(format!(
            "Refused to upload invalid Dropbox sync state: {reason}"
        ));
    }
    let mut payload = serde_json::to_vec(&local_state).map_err(|e| e.to_string())?;
    let mut extra_state = dropbox::DeviceExtraState {
        version: STATE_VERSION,
        device_id: device_id.clone(),
        updated_at: local_state.updated_at,
        saved_words: None,
        vocabulary: None,
    };
    if payload.len() > dropbox::STATE_SIDECAR_THRESHOLD_BYTES {
        if local_state.settings.saved_words.is_some() {
            extra_state.saved_words = local_state.settings.saved_words.take();
            payload = serde_json::to_vec(&local_state).map_err(|e| e.to_string())?;
        }
        if payload.len() > dropbox::STATE_SIDECAR_THRESHOLD_BYTES
            && local_state.settings.vocabulary.is_some()
        {
            extra_state.vocabulary = local_state.settings.vocabulary.take();
            payload = serde_json::to_vec(&local_state).map_err(|e| e.to_string())?;
        }
    }
    if !extra_state.is_empty() {
        let extra_payload = serde_json::to_vec(&extra_state).map_err(|e| e.to_string())?;
        if (extra_payload.len() as u64) <= dropbox::MAX_STATE_BYTES {
            dropbox_upload_bytes(&content_agent, &auth_header, &my_extra_path, &extra_payload)?;
        }
    } else if own_had_extra {
        let _ = dropbox_delete_path(&rpc_agent, &auth_header, &my_extra_path);
    }
    dropbox_upload_bytes(&content_agent, &auth_header, &my_path, &payload)?;
    // Atomic reload-merge-save of tombstones so concurrent foreground UI deletes/resets are NEVER clobbered!
    let merged_tombstones_synced = tombstones.synced.clone();
    let merged_book_added = tombstones.book_added_at.clone();
    let merged_voice_added = tombstones.voice_added_at.clone();
    let _ = LocalSyncTombstones::update(|disk| {
        disk.merge_remote(&merged_tombstones_synced);
        for (bid, ts) in merged_book_added {
            disk.record_book_synced_import(&bid, ts);
        }
        for (vid, ts) in merged_voice_added {
            disk.record_voice_synced_import(&vid, ts);
        }
    });

    // Atomic reload-merge-save of revisions so concurrent foreground reader moves are NEVER clobbered!
    let _ = Revisions::update(|disk| {
        for bid in &forgotten_revs {
            disk.forget(bid);
        }
        for (bid, place, offset) in &accepted_places {
            let _ = disk.accept(bid, place.clone(), *offset);
        }
        for (bid, rev) in acked_revs.iter().chain(exported_revs.iter()) {
            disk.acknowledge(bid, rev);
        }
    });

    cfg.connected = true;
    cfg.last_sync_unix = crate::store::now_unix();
    let _ = save_dropbox_config(&cfg);

    let mut parts = Vec::new();
    let total_books = books_downloaded + books_uploaded;
    if total_books > 0 {
        parts.push(format!("{total_books} book(s)"));
    }
    if books_deleted > 0 {
        parts.push(format!("-{books_deleted} deleted"));
    }
    let total_audio = audio_downloaded + audio_uploaded;
    if total_audio > 0 {
        parts.push(format!("{total_audio} audio file(s)"));
    }
    let total_voices = voices_downloaded + voices_uploaded;
    if total_voices > 0 {
        parts.push(format!("{total_voices} voice(s)"));
    }
    if voices_deleted > 0 {
        parts.push(format!("-{voices_deleted} voice(s)"));
    }
    if places_applied > 0 {
        parts.push(format!("{places_applied} position(s)"));
    }
    if sessions_added > 0 {
        parts.push(format!("+{sessions_added} session(s)"));
    }
    if saved_merged > 0 {
        parts.push(format!("{saved_merged} saved list(s)"));
    }
    if assets_synced > 0 {
        parts.push(format!("{assets_synced} asset(s)"));
    }
    if settings_applied {
        parts.push("settings".to_owned());
    }
    outcome.summary = if !parts.is_empty() {
        format!(
            "Dropbox synced ({} device(s)): {}",
            remotes.len(),
            parts.join(" · ")
        )
    } else if remotes.is_empty() {
        "Dropbox uploaded snapshot (no other devices yet)".to_owned()
    } else {
        format!("Dropbox up to date ({} other device(s))", remotes.len())
    };
    outcome.conflicts = conflicts_by_book.into_values().collect();
    Ok(outcome)
}

/// List books currently stored in Dropbox `/books/` together with friendly titles
/// resolved from synced device states and local library presence.
pub fn list_dropbox_cloud_books_blocking(
    local_titles: &HashMap<String, String>,
) -> Result<(Option<String>, Vec<CloudBookEntry>), String> {
    let rpc_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let content_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into();
    let access_token = dropbox_refresh_access_token(&rpc_agent)?;
    let auth_header = format!("Bearer {access_token}");

    let account_label = dropbox_fetch_account_label(&rpc_agent, &auth_header);
    if let Some(ref lbl) = account_label {
        let mut cfg = load_dropbox_config();
        if cfg.account_label != *lbl {
            cfg.account_label = lbl.clone();
            let _ = save_dropbox_config(&cfg);
        }
    }

    let mut titles: HashMap<String, String> = local_titles.clone();
    if let Ok(dev_entries) =
        dropbox_list_folder_all(&rpc_agent, &auth_header, DEVICES_FOLDER, false)
    {
        for (p_lower, p_disp) in dev_entries {
            if !p_lower.ends_with(".json") {
                continue;
            }
            if let Ok(raw) = dropbox_download_bytes(&content_agent, &auth_header, &p_disp, 16 << 20)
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

    let entries = dropbox_list_folder_all_meta(&rpc_agent, &auth_header, BOOKS_FOLDER, false)?;
    let mut out = Vec::new();
    for (p_lower, p_disp, size_bytes) in entries {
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
                remote_path: p_disp,
                title,
                format: ext.to_ascii_uppercase(),
                size_bytes,
                local_present,
            });
        }
    }
    out.sort_by(|a, b| {
        a.local_present
            .cmp(&b.local_present)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok((account_label, out))
}

/// Stream-download a specific cloud book from Dropbox `/books/` to disk, verify its
/// SHA-256 hash, and import it into the local Library.
pub fn download_dropbox_book_blocking(
    book_id: &str,
    remote_path: &str,
    title: &str,
    format: &str,
) -> Result<PathBuf, String> {
    let rpc_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let content_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into();
    let access_token = dropbox_refresh_access_token(&rpc_agent)?;
    let auth_header = format!("Bearer {access_token}");
    let fmt = if format.eq_ignore_ascii_case("txt") {
        BookFormat::Txt
    } else {
        BookFormat::Epub
    };
    let stg = tempfile::tempdir().map_err(|e| format!("Staging dir error: {e}"))?;
    let safe_stem: String = title
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
        .take(75)
        .collect();
    let clean_name = if safe_stem.trim().is_empty() {
        format!("Book.{}", fmt.extension())
    } else {
        format!("{}.{}", safe_stem.trim(), fmt.extension())
    };
    let tmp_file = stg.path().join(clean_name);
    dropbox_download_to_file(
        &content_agent,
        &auth_header,
        remote_path,
        &tmp_file,
        fmt.max_bytes(),
    )?;
    let (digest, _) = hanstat_reading_core::models::sha256_file(&tmp_file)
        .map_err(|e| format!("Hash verification failed: {e}"))?;
    if digest != book_id {
        return Err("Downloaded cloud book failed SHA-256 verification".to_owned());
    }
    let books_dir = hanstat::models::app_dir().join("books");
    let imported = hanstat::books::import(&books_dir, &tmp_file, Some(book_id))
        .map_err(|e| format!("Failed to import downloaded book: {e}"))?;
    Ok(imported.path)
}

/// Stream-upload a local Library book file to Dropbox `/books/<book_id>.<ext>`.
pub fn upload_dropbox_book_blocking(
    book_id: &str,
    local_path: &std::path::Path,
) -> Result<String, String> {
    if !lan::is_book_id(book_id) {
        return Err("Invalid book id".to_owned());
    }
    let ext = local_path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| e == "epub" || e == "txt")
        .unwrap_or_else(|| "epub".to_owned());
    let rpc_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let content_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into();
    let access_token = dropbox_refresh_access_token(&rpc_agent)?;
    let auth_header = format!("Bearer {access_token}");
    let remote_path = format!("{BOOKS_FOLDER}/{book_id}.{ext}");
    dropbox_upload_file(&content_agent, &auth_header, &remote_path, local_path)?;
    Ok(remote_path)
}

/// Disconnect Dropbox: delete the stored refresh token and clear `connected` in `dropbox/config.json`.
#[allow(dead_code)]
pub fn disconnect_dropbox() -> Result<(), String> {
    let _ = DROPBOX_SLOT.store("");
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    if let Ok(raw) = hanstat::saver::read(&cfg_path)
        && let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&raw)
        && let Some(obj) = v.as_object_mut()
    {
        obj.insert("connected".to_owned(), serde_json::Value::Bool(false));
        obj.insert(
            "account_label".to_owned(),
            serde_json::Value::String(String::new()),
        );
        if let Ok(json) = serde_json::to_vec_pretty(&v) {
            let _ = hanstat::saver::write(&cfg_path, json);
        }
    }
    invalidate_dropbox_connected_cache();
    Ok(())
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

fn percent_decode(s: &str) -> String {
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

fn handle_dropbox_callback(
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
        .post(OAUTH_TOKEN_URL)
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

    let account_label = v
        .get("access_token")
        .and_then(|s| s.as_str())
        .and_then(|tok| dropbox_fetch_account_label(&agent, &format!("Bearer {tok}")))
        .unwrap_or_default();

    // Mark connected in dropbox/config.json (preserving existing fields)
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    if let Some(dir) = cfg_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut cfg_obj = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    cfg_obj.insert("connected".to_owned(), serde_json::Value::Bool(true));
    if !account_label.is_empty() {
        cfg_obj.insert(
            "account_label".to_owned(),
            serde_json::Value::String(account_label.clone()),
        );
    }
    if let Ok(json) = serde_json::to_string_pretty(&serde_json::Value::Object(cfg_obj)) {
        let _ = std::fs::write(cfg_path, json);
    }
    Ok(if account_label.is_empty() {
        "Dropbox connected and refresh token saved securely!".to_owned()
    } else {
        format!("Connected to Dropbox as {account_label}")
    })
}

fn percent_encode_form(s: &str) -> String {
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

fn is_virtual_or_vpn_iface(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    [
        "protun",
        "proton",
        "vethernet",
        "wsl",
        "hyper-v",
        "virtual",
        "vmware",
        "vbox",
        "docker",
        "tailscale",
        "wireguard",
        "nordlynx",
        "zerotier",
        "utun",
        "wg",
        "tun",
        "tap",
        "loopback",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

type LanIfacesEntry = (std::time::Instant, Vec<(String, Ipv4Addr)>);
static LAN_IFACES_CACHE: std::sync::Mutex<Option<LanIfacesEntry>> = std::sync::Mutex::new(None);

/// Enumerate private/LAN IPv4 interfaces with real physical adapters (Ethernet / Wi-Fi)
/// ranked ahead of VPN and virtual switch adapters (cached 10s so `render()` never calls `get_if_addrs`).
pub fn lan_ipv4_interfaces() -> Vec<(String, Ipv4Addr)> {
    if let Ok(g) = LAN_IFACES_CACHE.lock()
        && let Some((at, ref list)) = *g
        && at.elapsed() < std::time::Duration::from_secs(10)
    {
        return list.clone();
    }
    let mut physical = Vec::new();
    let mut virtual_ifaces = Vec::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if iface.is_loopback() {
            continue;
        }
        if let std::net::IpAddr::V4(v4) = iface.ip()
            && !v4.is_link_local()
            && v4.is_private()
        {
            if is_virtual_or_vpn_iface(&iface.name) {
                virtual_ifaces.push((iface.name, v4));
            } else {
                physical.push((iface.name, v4));
            }
        }
    }
    physical.sort_by_key(|(_, ip)| *ip);
    physical.dedup_by_key(|(_, ip)| *ip);
    virtual_ifaces.sort_by_key(|(_, ip)| *ip);
    virtual_ifaces.dedup_by_key(|(_, ip)| *ip);
    physical.extend(virtual_ifaces);
    if let Ok(mut g) = LAN_IFACES_CACHE.lock() {
        *g = Some((std::time::Instant::now(), physical.clone()));
    }
    physical
}

pub fn first_lan_ipv4_addr() -> Option<Ipv4Addr> {
    lan_ipv4_interfaces().into_iter().next().map(|(_, ip)| ip)
}

pub fn first_lan_ipv4() -> Option<String> {
    first_lan_ipv4_addr().map(|ip| ip.to_string())
}

pub fn backup_snapshot(
    store: &YeduStore,
    reader: &LanReaderState,
) -> hanstat_reading_core::backup::Profile {
    let prefs = PeerSyncPrefs {
        column_layout: true,
        shortcuts: true,
        app_appearance: true,
        mascot_sound: true,
        ..Default::default()
    };
    let input = build_lan_snapshot(store, reader, &mut Revisions::load(), prefs, None);
    hanstat_reading_core::backup::Profile {
        settings: input.settings,
        books: input.offers.into_iter().map(|b| b.offer).collect(),
        sessions: input.sessions,
        tombstones: input.tombstones,
    }
}

/// Backup imports deliberately go through the same conflict/tombstone merge as LAN sync.
pub fn merge_backup(
    store: &mut YeduStore,
    profile: hanstat_reading_core::backup::Profile,
    files: Vec<hanstat::books::Imported>,
) -> Result<LanPollOutcome, String> {
    let prefs = PeerSyncPrefs {
        column_layout: true,
        shortcuts: true,
        app_appearance: true,
        mascot_sound: true,
        ..Default::default()
    };
    let offers = profile.books;
    let positions = offers
        .iter()
        .filter_map(|b| {
            b.place
                .as_ref()
                .map(|p| (b.id.clone(), p.locator.source as usize))
        })
        .collect();
    let options = offers
        .iter()
        .filter_map(|b| b.options.map(|v| (b.id.clone(), v)))
        .collect();
    let shelf = offers
        .iter()
        .filter_map(|b| b.shelf.clone().map(|v| (b.id.clone(), v)))
        .collect();
    let saved_items = offers
        .iter()
        .filter_map(|b| b.saved_items.clone().map(|v| (b.id.clone(), v)))
        .collect();
    let plan = TransferPlan {
        upload_settings: prefs.settings_choice(),
        upload_sessions: true,
        upload: offers
            .iter()
            .map(|b| Choice {
                id: b.id.clone(),
                file: b.bytes.is_some(),
                place: b.place.is_some(),
                options: b.options.is_some(),
                shelf: b.shelf.is_some(),
                saved_items: b.saved_items.is_some(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let applied = AppliedTransfer {
        plan,
        files,
        phone: Receipt::default(),
        errors: Vec::new(),
        positions,
        options,
        shelf,
        saved_items,
        settings: profile.settings,
        sessions: profile.sessions,
        tombstones: profile.tombstones,
        audio_files_stored: 0,
        assets_stored: 0,
    };
    let mut out = LanPollOutcome::default();
    let expected = offers
        .iter()
        .map(|b| (b.id.clone(), reading_stats::left_at(&b.id)))
        .collect();
    let receipt = apply_lan_transfer(
        store,
        &mut Revisions::load(),
        applied,
        &[],
        &offers,
        &expected,
        &mut out,
    );
    if !receipt.errors.is_empty() {
        return Err(receipt.errors.join("\n"));
    }
    out.changed = true;
    Ok(out)
}

/// Clear local portable profile state prior to a verified `Replace local profile`
/// restore (never touching credentials, OAuth tokens, or API keys).
pub fn reset_portable_profile_for_replace(
    store: &mut YeduStore,
    keep_book_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    // First, since it stops here if the statistics cannot be copied aside.
    reading_stats::reset_for_replace()?;
    let books_dir = hanstat::books::dir_in(&hanstat::history::History::path());
    let existing_ids: Vec<String> = store.books.iter().map(|b| b.id.clone()).collect();
    for id in existing_ids {
        if !keep_book_ids.contains(&id) {
            let _ = store.history.remove(&id);
            let dir = books_dir.join(&id);
            if dir.is_dir() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    store.books.retain(|b| keep_book_ids.contains(&b.id));
    store.books_rev = store.books_rev.wrapping_add(1);

    crate::saved_words::clear_all()?;
    let saved_items_dir = hanstat::models::app_dir().join("saved-items");
    if saved_items_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&saved_items_dir);
    }
    let _ = crate::theme::save_custom_themes(&[]);
    store.known = hanstat::known::Settings::default();
    let _ = store.known.save();
    store.plan_settings = hanstat::plan::Settings::default();
    store.left_out.clear();
    let _ = store.plan_settings.save();
    store.columns = hanstat::library_columns::Columns::default();
    store.columns_rev = store.columns_rev.wrapping_add(1);
    let _ = store.columns.save();
    let _ = LocalSyncTombstones::default().save();
    let revs_path = hanstat::models::app_dir().join("android-sync-places.json");
    if revs_path.is_file() {
        let _ = std::fs::remove_file(&revs_path);
    }
    Ok(())
}

#[cfg(test)]
#[path = "progress_sync_tests.rs"]
mod progress_sync_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anki_sources_sync_by_language() {
        use hanstat::anki;
        let deck = |name: &str| anki::DeckRef {
            id: 7,
            name: name.into(),
        };
        let mut ours = anki::Settings::default();
        ours.shared.decks = vec![deck("中文")];
        // An older device: one choice, taken while ours isn't divided.
        let old = lan::AnkiSyncConfig {
            scan_decks: vec!["中文".into(), "日本語".into()],
            ..Default::default()
        };
        assert!(apply_anki_sources(&mut ours, &old));
        assert!(ours.sources.is_none());
        assert_eq!(ours.shared.decks[0], deck("中文"), "the id is kept");
        // A current one: language by language.
        let source = |d: &str| lan::AnkiSourceSync {
            decks: vec![d.into()],
            ..Default::default()
        };
        let new = lan::AnkiSyncConfig {
            sources: Some(BTreeMap::from([
                ("zh".into(), source("中文")),
                ("ja".into(), source("日本語")),
            ])),
            ..old.clone()
        };
        assert!(apply_anki_sources(&mut ours, &new));
        assert!(!apply_anki_sources(&mut ours, &new));
        let ja = ours.source(hanstat_reading_core::lang::Lang::Ja).unwrap();
        assert_eq!(ja.decks[0].name, "日本語");
        // The older device can't undo that.
        assert!(!apply_anki_sources(&mut ours, &old));
        let json = serde_json::to_string(&new).unwrap();
        assert_eq!(
            serde_json::from_str::<lan::AnkiSyncConfig>(&json).unwrap(),
            new
        );
        assert!(!serde_json::to_string(&old).unwrap().contains("sources"));
    }

    #[test]
    fn custom_columns_sync_propagates_deleted_columns_and_cleared_cells() {
        let book_id = "c".repeat(64);
        let mut desk_a = Columns::default();
        let fid_rating = desk_a.add_field("Rating", FieldType::Rating);
        let fid_notes = desk_a.add_field("Notes", FieldType::Text);
        desk_a.set_value_at(&book_id, fid_rating, Some(ColValue::Stars(5)), 1_000);
        desk_a.set_value_at(
            &book_id,
            fid_notes,
            Some(ColValue::Text("great".into())),
            1_000,
        );

        // Clone state to Device B via sync export/merge.
        let mut desk_b = Columns::default();
        let initial_sync = export_custom_columns_sync(&desk_a).unwrap();
        assert!(merge_custom_columns_sync(&mut desk_b, &initial_sync));
        assert_eq!(desk_b.fields.len(), 2);

        // Device A deletes "Notes" column and clears Rating cell at t = 2_000.
        let _ = desk_a.delete_field(fid_notes);
        desk_a.set_value_at(&book_id, fid_rating, None, 2_000);
        let delete_sync = export_custom_columns_sync(&desk_a).unwrap();

        // Device B merges Device A's update: "Notes" column is removed and Rating cell is cleared!
        assert!(merge_custom_columns_sync(&mut desk_b, &delete_sync));
        assert_eq!(desk_b.fields.len(), 1);
        assert_eq!(desk_b.fields[0].name, "Rating");
        let b_rating_id = desk_b.fields[0].id;
        assert_eq!(desk_b.value(&book_id, b_rating_id), None);
        assert_eq!(desk_b.value_updated_at(&book_id, b_rating_id), 2_000);

        // Stale snapshot from Device A before the clear/delete must NOT resurrect either one!
        assert!(!merge_custom_columns_sync(&mut desk_b, &initial_sync));
        assert_eq!(desk_b.fields.len(), 1);
        assert_eq!(desk_b.value(&book_id, b_rating_id), None);
    }

    #[test]
    fn vocabulary_sync_preserves_six_languages_and_lists() {
        use hanstat_reading_core::lang::Lang;

        let mut source = hanstat::known::Settings::default();
        for (lang, word, name, list_name, list_word) in [
            (Lang::Ja, "読む", "田中", "JLPT Extra", "図書館"),
            (Lang::En, "reading", "Sherlock", "Core EN", "ephemeral"),
            (Lang::De, "lesen", "Faust", "Core DE", "Fernweh"),
            (Lang::Fr, "lire", "Valjean", "Core FR", "flâner"),
            (Lang::Es, "leer", "Quijote", "Core ES", "madrugada"),
        ] {
            let bucket = source.lang_words_mut(lang).unwrap();
            bucket.levels = vec![1, 2];
            bucket.marked = vec![word.to_owned()];
            bucket.names = vec![name.to_owned()];
            bucket.lists.push(hanstat::known::WordList {
                name: list_name.to_owned(),
                path: PathBuf::new(),
                words: vec![list_word.to_owned()],
                ..Default::default()
            });
        }
        let mut de_read = hanstat::known::ReadBook {
            id: "d".repeat(64),
            title: "Faust".into(),
            read: 1_700_000_000,
            ..Default::default()
        };
        de_read.set_lang(Lang::De);
        source.read.push(de_read);

        let exported = export_vocabulary_config_with(&source, Vec::new(), Vec::new()).unwrap();
        let mut dest = hanstat::known::Settings::default();
        let mut names_zh = Vec::new();
        assert!(merge_vocabulary_config_with(
            &mut dest,
            &mut names_zh,
            &exported
        ));

        assert!(
            dest.marked.is_empty(),
            "non-Chinese words must not leak into zh"
        );
        assert!(
            dest.lists.is_empty(),
            "non-Chinese lists must not leak into zh"
        );
        for (lang, word, name, list_name, list_word) in [
            (Lang::Ja, "読む", "田中", "JLPT Extra", "図書館"),
            (Lang::En, "reading", "Sherlock", "Core EN", "ephemeral"),
            (Lang::De, "lesen", "Faust", "Core DE", "Fernweh"),
            (Lang::Fr, "lire", "Valjean", "Core FR", "flâner"),
            (Lang::Es, "leer", "Quijote", "Core ES", "madrugada"),
        ] {
            let bucket = dest.lang_words(lang).expect("bucket should be merged");
            assert_eq!(bucket.levels, vec![1, 2]);
            assert_eq!(bucket.marked, vec![word.to_owned()]);
            assert_eq!(bucket.names, vec![name.to_owned()]);
            assert_eq!(bucket.lists.len(), 1);
            assert_eq!(bucket.lists[0].name, list_name);
            assert_eq!(bucket.lists[0].words, vec![list_word.to_owned()]);
        }
        assert_eq!(dest.read.len(), 1);
        assert_eq!(dest.read[0].lang(), Lang::De);
    }

    #[test]
    fn custom_column_rename_preserves_uid_and_unicode_case_dedups() {
        let book_id = "e".repeat(64);
        let mut desk_a = Columns::default();
        let fid = desk_a.add_field("Übung", FieldType::Text);
        desk_a.set_value_at(
            &book_id,
            fid,
            Some(ColValue::Text("Kapitel 1".into())),
            1_000,
        );

        // Device B syncs initial state.
        let mut desk_b = Columns::default();
        let snap1 = export_custom_columns_sync(&desk_a).unwrap();
        assert!(merge_custom_columns_sync(&mut desk_b, &snap1));
        assert_eq!(desk_b.fields.len(), 1);
        let orig_uid = desk_b.fields[0].uid.clone();
        assert!(!orig_uid.is_empty());

        // Device A renames "Übung" -> "Übungen" (same UID, newer renamed_at).
        assert!(desk_a.rename_field(fid, "Übungen"));
        let snap2 = export_custom_columns_sync(&desk_a).unwrap();
        assert!(merge_custom_columns_sync(&mut desk_b, &snap2));
        // Must rename in place without duplicating or losing cell values!
        assert_eq!(desk_b.fields.len(), 1);
        assert_eq!(desk_b.fields[0].name, "Übungen");
        assert_eq!(desk_b.fields[0].uid, orig_uid);
        assert_eq!(
            desk_b.value(&book_id, desk_b.fields[0].id),
            Some(&ColValue::Text("Kapitel 1".into()))
        );

        // Non-ASCII case variant "übungen" on a third device must dedup rather than duplicate.
        let mut desk_c = Columns::default();
        let fid_c = desk_c.add_field("übungen", FieldType::Text);
        desk_c.set_value_at(
            &book_id,
            fid_c,
            Some(ColValue::Text("Kapitel 2".into())),
            2_000,
        );
        let snap_c = export_custom_columns_sync(&desk_c).unwrap();
        assert!(merge_custom_columns_sync(&mut desk_b, &snap_c));
        assert_eq!(desk_b.fields.len(), 1);
        assert_eq!(
            desk_b.value(&book_id, desk_b.fields[0].id),
            Some(&ColValue::Text("Kapitel 2".into()))
        );
    }

    #[test]
    fn dropbox_v1_to_v3_migration_preserves_existing_off_and_enables_new_defaults() {
        // Simulate an existing v1 user who intentionally disabled `audio` and `vocabulary`.
        let legacy_json = r#"{
            "connected": true,
            "device_name": "MyPC",
            "prefs": {
                "book_files": true,
                "places": true,
                "sessions": true,
                "saved_items": true,
                "audio": false,
                "vocabulary": false,
                "theme": false
            }
        }"#;
        let mut cfg: DropboxDesktopConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(cfg.config_version, 0);
        cfg.prefs.migrate_to_v3(cfg.config_version);
        // Existing toggles MUST remain untouched (Decision D2)!
        assert!(!cfg.prefs.audio);
        assert!(!cfg.prefs.vocabulary);
        assert!(!cfg.prefs.theme);
        // Brand-new v3 Default-ON categories are auto-enabled!
        assert!(cfg.prefs.saved_words);
        assert!(cfg.prefs.reading_plan);
        assert!(cfg.prefs.custom_themes);
        assert!(cfg.prefs.goal_history);
        assert!(cfg.prefs.hidden_recent);
        assert!(cfg.prefs.catalogues);
        assert!(cfg.prefs.anki_settings);
        assert!(cfg.prefs.popup_settings);
        assert!(cfg.prefs.reader_prefs);
        assert!(cfg.prefs.reading_speeds);
        // Opt-IN categories remain OFF by default (Decision D4)!
        assert!(!cfg.prefs.mascot_sound);
        assert!(!cfg.prefs.column_layout);
        assert!(!cfg.prefs.shortcuts);
        assert!(!cfg.prefs.sync_layout_across_form_factors);
        assert!(!cfg.prefs.dict_bundles);
    }

    #[test]
    fn vocabulary_lww_deletes_and_unknown_to_known_round_trip() {
        let mut a = hanstat::known::Settings::default();
        a.set_band(1, true);
        a.set_marked("苹果", true);
        a.set_unknown("香蕉", true, false);
        let snap1 = export_vocabulary_config_with(&a, Vec::new(), Vec::new()).unwrap();

        let mut b = hanstat::known::Settings::default();
        let mut names_zh = Vec::new();
        assert!(merge_vocabulary_config_with(&mut b, &mut names_zh, &snap1));
        assert!(b.levels.contains(&1));
        assert!(b.marked.contains(&"苹果".to_owned()));
        assert!(b.unknown.contains(&"香蕉".to_owned()));

        // Wait 2ms so LWW timestamps strictly advance, then uncheck HSK1, remove 苹果,
        // and promote 香蕉 from Unknown -> Known on Device A.
        std::thread::sleep(std::time::Duration::from_millis(2));
        a.set_band(1, false);
        a.set_marked("苹果", false);
        a.set_marked("香蕉", true);
        let snap2 = export_vocabulary_config_with(&a, Vec::new(), Vec::new()).unwrap();

        assert!(merge_vocabulary_config_with(&mut b, &mut names_zh, &snap2));
        assert!(!b.levels.contains(&1), "unchecked level must propagate");
        assert!(
            !b.marked.contains(&"苹果".to_owned()),
            "removed word must propagate"
        );
        assert!(
            b.marked.contains(&"香蕉".to_owned()),
            "Unknown -> Known promotion must stick"
        );
        assert!(
            !b.unknown.contains(&"香蕉".to_owned()),
            "promoted word must leave unknown"
        );
    }

    #[test]
    fn desktop_reader_prefs_export_and_apply_round_trip() {
        let mut prefs = ReaderPrefs {
            serif: Some("Songti".into()),
            ja_serif: Some("Hiragino Mincho".into()),
            official_forms: true,
            squeeze_punct: false,
            latin_gap: false,
            latin_optical_margins: false,
            latin_hyphenation: hanstat_reading_core::typeset::HyphenationMode::Off,
            ko_breaks: hanstat_reading_core::typeset::KoBreaks::Words,
            ko_indent: hanstat_reading_core::typeset::KoIndent::EveryParagraph,
            ..Default::default()
        };
        prefs.extra.insert(
            "ja_furigana".into(),
            serde_json::Value::String("All".into()),
        );
        prefs.extra.insert(
            "layout_ja".into(),
            serde_json::Value::String("Vertical".into()),
        );
        let state = LanReaderState {
            layout: ReaderLayoutMode::SinglePage,
            theme_id: "catppuccin-mocha".into(),
            font_size: 20.0,
            line_height: 1.7,
            prefs,
        };
        let exported = export_desktop_reader_prefs(&state, 42_000);
        assert_eq!(exported.ja_furigana, "All");
        assert_eq!(exported.layout_ja, "Vertical");
        assert_eq!(exported.ko_breaks, "words");
        assert!(exported.ko_indent);
        assert!(!exported.latin_hyphenation);
        assert!(exported.official_forms);
        assert_eq!(
            exported.lang_fonts.get("serif").map(String::as_str),
            Some("Songti")
        );

        let mut dest = ReaderPrefs::default();
        apply_reader_learning_to_prefs(&mut dest, &exported);
        assert_eq!(dest.serif.as_deref(), Some("Songti"));
        assert_eq!(dest.ja_serif.as_deref(), Some("Hiragino Mincho"));
        assert!(dest.official_forms);
        assert!(!dest.squeeze_punct);
        assert!(!dest.latin_gap);
        assert_eq!(
            dest.latin_hyphenation,
            hanstat_reading_core::typeset::HyphenationMode::Off
        );
        assert_eq!(
            dest.ko_breaks,
            hanstat_reading_core::typeset::KoBreaks::Words
        );
        assert_eq!(
            dest.ko_indent,
            hanstat_reading_core::typeset::KoIndent::EveryParagraph
        );
    }

    #[test]
    fn deduplicate_sessions_globally_preserves_pre_session_days() {
        let mut stats = hanstat::reading_stats::ReadingStats::default();
        let day_a =
            hanstat::reading_stats::local_day(1_770_000_000.0, stats.settings.day_start_hour);
        let pre_day = day_a - 10;
        let dup_sess = hanstat::reading_stats::Session {
            id: Some("dup-sess-1".into()),
            start: 1_770_000_000,
            end: 1_770_000_120,
            totals: hanstat::reading_stats::Day {
                read_secs: 120.0,
                read_chars: 400,
                ..Default::default()
            },
            start_progress: None,
            end_progress: None,
        };
        let mut book_a = hanstat::reading_stats::BookStats::default();
        book_a.days.insert(
            pre_day,
            hanstat::reading_stats::Day {
                read_secs: 600.0,
                read_chars: 2000,
                ..Default::default()
            },
        );
        book_a.days.insert(day_a, dup_sess.totals);
        book_a.sessions.push(dup_sess.clone());

        let mut book_b = hanstat::reading_stats::BookStats::default();
        let mut bigger = dup_sess;
        bigger.totals.read_chars = 500;
        book_b.days.insert(day_a, bigger.totals);
        book_b.sessions.push(bigger);

        stats.books.insert("a".repeat(64), book_a);
        stats.books.insert("b".repeat(64), book_b);

        let dirty = hanstat::reading_stats::deduplicate_sessions_globally(&mut stats);
        assert_eq!(dirty.len(), 1);
        let kept_a = stats.books.get(&"a".repeat(64)).unwrap();
        assert!(
            kept_a.sessions.is_empty(),
            "duplicate session removed from losing book"
        );
        assert!(
            kept_a.days.contains_key(&pre_day),
            "historical pre-session day entry must NOT be wiped"
        );
        assert_eq!(kept_a.days[&pre_day].read_chars, 2000);
        assert!(
            !kept_a.days.contains_key(&day_a),
            "removed duplicate day subtracted cleanly"
        );
    }
}

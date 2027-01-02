//! Live background Sync workers for the GPUI desktop app, using the exact
//! production protocols & on-disk formats shared with legacy desktop & Android:
//! 1. Android LAN sync via `hanstat::android_lan_core` (`yedu://pair?v=...`,
//!    persistent `android-lan/identity.json` & `android-lan/peers.json`, mDNS
//!    `_yedu._tcp.local.`, and TLS 1.3 `PersistentServer` / `Pairing`).
//! 2. Dropbox App Folder OAuth 2.0 PKCE + real cloud sync (`/devices/<id>.json`
//!    and `/books/`), storing the refresh token encrypted via `hanstat::secret::Slot`.

use crate::app::ReaderLayoutMode;
use crate::dropbox_link::DROPBOX_SLOT;
pub use crate::dropbox_link::*;
use crate::reader_state::ReaderPrefs;
use crate::store::YeduStore;
use crate::sync_files;
use crate::sync_status::{self, Live, count};
use hanstat::android_lan_core::peers::{DesktopIdentity, PairedPeer, PeerStore};
use hanstat::android_lan_core::revisions::Revisions;
use hanstat::android_lan_core::saved as lan_saved;
use hanstat::android_lan_core::server::{PersistentServer, ServerEvent};
use hanstat::android_lan_core::tombstones::LocalSyncTombstones;
use hanstat::android_lan_core::transport::{
    AppliedTransfer, Event as PairingEvent, LocalOffer, Pairing, PendingPeer, SessionInput,
};
use hanstat::dict::cloud::{self, Cloud, CloudFile, Span};
use hanstat::dict::dropbox_client::Client;
use hanstat::dict::sync_files::AskSpace;
use hanstat::library_columns::{Columns, Field, FieldType, HistCol, Value as ColValue};
use hanstat::reading_stats::{self, LeftAt};
use hanstat_sync::dropbox::{
    self, APP_KEY, AUDIO_FOLDER, BOOKS_FOLDER, CloudAudioPack, CloudBookState, CloudVoiceState,
    DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI, DEVICES_FOLDER, DeviceCloudState,
    MAX_CLOUD_AUDIO_PACK_BYTES, MAX_CLOUD_VOICE_BYTES, MAX_CLOUD_VOICES, STATE_VERSION,
    VOICES_FOLDER,
};
use hanstat_sync::lan::{
    self, AudioFileOffer, BookFormat, BookOptions, Choice, CustomColumnDefSync, CustomColumnsSync,
    DictionaryConfig, DirectionSettings, LastingTalesSync, Offer, PeerSyncPrefs, PlaceChange,
    PortableSettings, Proposal, Receipt, SettingsChoice, ShelfMeta, ThemeSettings, TransferPlan,
    TypographySettings,
};
use hanstat_sync::lan_wire::{self, SharedPrefs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

#[path = "sync_backend/anki_known.rs"]
mod anki_known;
#[path = "sync_backend/dropbox_sync.rs"]
mod dropbox_sync;
#[path = "sync_backend/lan_transfer.rs"]
mod lan_transfer;
#[path = "sync_backend/net.rs"]
mod net;
#[path = "sync_backend/portable.rs"]
mod portable;
#[path = "sync_backend/profile.rs"]
mod profile;
#[path = "sync_backend/relay.rs"]
mod relay;
#[path = "sync_backend/synced_analysis.rs"]
mod synced_analysis;

pub use anki_known::*;
pub use dropbox_sync::*;
pub use lan_transfer::*;
pub use net::*;
pub use portable::*;
pub use profile::*;
pub use relay::*;
pub use synced_analysis::*;

#[derive(Default)]
struct ActiveSyncCtx {
    offered: Vec<Offer>,
    upload: Vec<Offer>,
    expected: BTreeMap<String, Option<LeftAt>>,
    conflicts: Vec<SyncConflict>,
    resolved: Vec<String>,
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
    pub need_fonts_reload: bool,
    pub need_lt_reload: bool,
    pub need_bookmarks_reload: bool,
    pub need_saved_words_reload: bool,
    pub need_comics_reload: bool,
    pub need_review_reload: bool,
    pub need_custom_themes_reload: bool,
    pub need_reader_presets_reload: bool,
    pub need_tts_reload: bool,
    pub import_paths: Vec<PathBuf>,
    pub deleted_book_ids: Vec<String>,
    pub reset_book_ids: Vec<String>,
    pub new_conflicts: Vec<SyncConflict>,
    pub resolved_conflict_ids: Vec<String>,
    pub toast: Option<String>,
    pub applied_reader_settings: Option<(PortableSettings, SettingsChoice)>,
    pub sync_layout_across_form_factors: bool,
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

    /// Whether a choice made at `at` on another device is newer than the one
    /// here, which the user may have changed since `self` was read.
    pub fn is_newer(&self, key: &str, at: u64) -> bool {
        self.should_apply(key, at) && Self::load().should_apply(key, at)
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
    pub pairing_uri: String,
    pub word_code: String,
    pub pairing_port: u16,
    pub status: String,
    /// The running sync of a paired phone.
    pub activity: Option<SyncActivity>,
    /// The one of the phone that has used the code. It waits for the other one.
    pairing_activity: Option<SyncActivity>,
    /// What was agreed for it, filled in by the thread that made the plan.
    active: Arc<Mutex<Option<ActiveSyncCtx>>>,
    pending_peer: Option<PendingPeer>,
    pairing_prefs: SharedPrefs,
    /// This computer's address, looked up every few seconds on another thread.
    network: Arc<Mutex<Option<Ipv4Addr>>>,
    /// The one the user picked.
    chosen_ip: Option<Ipv4Addr>,
}

impl LanSyncServer {
    /// Load or create the persistent desktop identity and start the background
    /// persistent TLS 1.3 + mDNS listener whenever at least one Android device
    /// is paired (does NOT open a temporary QR pairing socket until requested).
    pub fn start_background() -> Result<Self, String> {
        if !cfg!(test) && !crate::dropbox_link::sync_disabled() {
            hanstat::android_lan_core::seal::turn_on();
        }
        let identity = DesktopIdentity::load_or_create()?;
        let mut peers = PeerStore::load();
        peers.seal()?;
        let peers = Arc::new(Mutex::new(peers));
        let ip = first_lan_ipv4_addr().unwrap_or(Ipv4Addr::LOCALHOST);

        let mut srv = Self {
            identity,
            peers,
            persistent: None,
            pairing: None,
            ip,
            pairing_uri: String::new(),
            word_code: String::new(),
            pairing_port: lan::DEFAULT_PAIRING_PORT,
            status: format!("Ready on {ip}"),
            activity: None,
            pairing_activity: None,
            active: Arc::default(),
            pending_peer: None,
            pairing_prefs: SharedPrefs::default(),
            network: watch_network(ip),
            chosen_ip: None,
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
                    self.status = "Waiting for the paired phones.".to_owned();
                    self.persistent = Some(ps);
                }
                Err(e) => {
                    self.status = format!("LAN listener error: {e}");
                }
            }
        } else if !has_peers && self.persistent.is_some() {
            self.persistent = None;
            self.activity = None;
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

    /// Show a new pairing code. What to offer is prepared once a phone uses it.
    pub fn start_pairing(&mut self, chosen_ip: Option<Ipv4Addr>) -> Result<(), String> {
        if chosen_ip.is_some() {
            self.chosen_ip = chosen_ip;
        }
        // The network may have changed since the last code. A picked address
        // counts as long as this computer has it.
        let here = lan_ipv4_interfaces();
        self.chosen_ip = self
            .chosen_ip
            .filter(|ip| here.iter().any(|(_, a)| a == ip));
        self.ip = self
            .chosen_ip
            .or_else(first_lan_ipv4_addr)
            .unwrap_or(self.ip);
        self.ensure_persistent();
        self.pending_peer = None;
        let pairing = Pairing::start(
            self.ip,
            &self.identity,
            self.persistent_port(),
            hanstat::noop_repaint(),
        )?;
        self.pairing_uri = pairing.code.clone();
        self.word_code = pairing.word_code.clone();
        self.pairing_port = pairing.port;
        self.status = "Waiting for a phone to use the code.".to_owned();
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
            self.activity = None;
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
        let mut make_reader = Some(make_reader);
        let mut reader_slot: Option<LanReaderState> = None;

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
                    self.activity = Some(SyncActivity::new(&peer.id, &peer.name));
                    let input = LanSnapshotInput::of(store, reader);
                    prepare_snapshot(input, peer.prefs, peer.wire, reply);
                }
                ServerEvent::AutoReview {
                    peer,
                    proposal,
                    offered,
                    reply,
                } => self.prepare_plan(store, *proposal, offered, peer.prefs, peer.name, reply),
                ServerEvent::Progress { peer_id, progress } => {
                    if let Some(a) = self.activity.as_mut().filter(|a| a.peer_id == peer_id) {
                        a.live.set(progress);
                    }
                }
                ServerEvent::Partial { books, assets } => {
                    keep_partial(store, books, &assets, &mut out)
                }
                ServerEvent::Applying {
                    peer_id,
                    peer_addr,
                    applied,
                    reply,
                } => {
                    let prefs = self
                        .paired_peers()
                        .into_iter()
                        .find(|p| p.id == peer_id)
                        .map(|p| p.prefs)
                        .unwrap_or_default();
                    let receipt = self.apply(store, *applied, &prefs, &mut out, &peer_id);
                    let _ = self
                        .peers
                        .lock()
                        .map(|mut p| p.mark_synced(&peer_id, &peer_addr));
                    let _ = reply.send(receipt);
                }
                ServerEvent::Done { .. } => self.activity = None,
                // None is running any more if it was cancelled here.
                ServerEvent::Failed { peer_id, error } if self.activity.take().is_some() => {
                    let name = self.peer_name(&peer_id);
                    self.status = format!("Sync with {name} stopped: {error}");
                    sync_status::failed(&peer_id, self.status.clone(), false, false);
                }
                ServerEvent::Failed { .. } => {}
                ServerEvent::Refused { peer_id, reason } => {
                    let name = self.peer_name(&peer_id);
                    self.status = match reason {
                        lan_wire::reason::CLOCK => format!(
                            "{name} can't sync: its clock and the one of this computer differ by more than 5 minutes."
                        ),
                        lan_wire::reason::VERSION => {
                            format!(
                                "{name} can't sync: its version of 夜读 doesn't fit. Update both apps."
                            )
                        }
                        _ => format!("{name} can't sign in. Pair it again with a new code."),
                    };
                    if self.paired_peers().iter().any(|p| p.id == peer_id) {
                        sync_status::failed(&peer_id, self.status.clone(), true, false);
                    }
                }
                ServerEvent::RemoteForget { peer_id } => {
                    let name = self.peer_name(&peer_id);
                    let _ = self.peers.lock().map(|mut p| p.forget(&peer_id));
                    sync_status::forget(&peer_id);
                    self.status = format!("{name} was unpaired on the phone.");
                    self.ensure_persistent();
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
                PairingEvent::Connected {
                    wire,
                    device_id,
                    input: reply,
                } => {
                    let reader = reader_slot.get_or_insert_with(|| (make_reader.take().unwrap())());
                    // A phone that was paired before keeps its choices.
                    let known = device_id
                        .as_deref()
                        .and_then(|id| self.peers.lock().ok()?.prefs_of(id));
                    self.pairing_prefs = known.unwrap_or(SharedPrefs {
                        prefs: if wire >= lan_wire::WIRE {
                            PeerSyncPrefs::for_new_pair()
                        } else {
                            PeerSyncPrefs::default()
                        },
                        at: 0,
                    });
                    self.pairing_activity = Some(SyncActivity::new("", "the phone"));
                    let input = LanSnapshotInput::of(store, reader);
                    prepare_snapshot(input, self.pairing_prefs.prefs, wire, reply);
                }
                PairingEvent::Paired(peer) => {
                    self.pairing_activity = Some(SyncActivity::new(&peer.id, &peer.name));
                    self.pending_peer = Some(peer);
                }
                PairingEvent::Progress(progress) => {
                    if let Some(a) = &mut self.pairing_activity {
                        a.live.set(progress);
                    }
                }
                PairingEvent::Partial { books, assets } => {
                    keep_partial(store, books, &assets, &mut out);
                }
                PairingEvent::Review { proposal, offered } => {
                    if let Some(prefs) = proposal.prefs {
                        self.pairing_prefs = SharedPrefs {
                            prefs,
                            at: proposal.prefs_at.max(1),
                        };
                    }
                    // The user has confirmed on the phone: from here on it is
                    // paired, even if this first sync breaks off.
                    let mut name = "the phone".to_owned();
                    // The user may have chosen not to remember this computer.
                    let remember = proposal.prefs.is_some();
                    if let Some(peer) = self
                        .pending_peer
                        .take()
                        .filter(|p| remember || p.wire < lan_wire::WIRE)
                    {
                        name.clone_from(&peer.name);
                        let registered = match self.peers.lock() {
                            Ok(mut p) => p.register(
                                peer.id,
                                peer.name,
                                peer.secret,
                                peer.addr,
                                self.pairing_prefs,
                                (peer.wire, peer.app),
                            ),
                            Err(_) => Err("Peer lock poisoned".to_owned()),
                        };
                        match registered {
                            Ok(()) => {
                                self.ensure_persistent();
                                out.toast = Some(format!("Paired with {name}"));
                            }
                            Err(e) => out.toast = Some(format!("Could not save {name}: {e}")),
                        }
                    }
                    if let Some(p) = &self.pairing {
                        let review = p.review.clone();
                        let prefs = self.pairing_prefs.prefs;
                        self.prepare_plan(store, *proposal, offered, prefs, name, review);
                    }
                }
                PairingEvent::Applying(applied) => {
                    let prefs = self.pairing_prefs.prefs;
                    let peer = self.pairing_activity.as_ref().map(|a| a.peer_id.clone());
                    let peer = peer.unwrap_or_default();
                    let receipt = self.apply(store, *applied, &prefs, &mut out, &peer);
                    if let Some(p) = &self.pairing {
                        let _ = p.applied.send(receipt);
                    }
                }
                PairingEvent::Done => self.end_pairing(),
                // Nothing has failed, and nobody has to be told.
                PairingEvent::Expired => {
                    self.end_pairing();
                    self.status =
                        "The code has run out. Click New code to pair a phone.".to_owned();
                }
                PairingEvent::Error(err) => {
                    if let Some(a) = &self.pairing_activity
                        && !a.peer_id.is_empty()
                        && self.paired_peers().iter().any(|p| p.id == a.peer_id)
                    {
                        sync_status::failed(
                            &a.peer_id,
                            format!("Sync with {} stopped: {err}", a.name),
                            false,
                            false,
                        );
                    }
                    self.end_pairing();
                    self.status = format!("Pairing stopped: {err}");
                    out.toast = Some(format!("Pairing stopped: {err}"));
                }
            }
        }

        // Another network: the address in the code no longer works.
        if let Some(p) = &self.pairing
            && !p.connected.load(Ordering::Relaxed)
            && self.chosen_ip.is_none()
            && let Some(ip) = self.network.lock().ok().and_then(|n| *n)
            && ip != self.ip
        {
            let _ = self.start_pairing(None);
            out.changed = true;
        }

        out
    }

    /// The syncs that are running or waiting, the one of the code first.
    pub fn activities(&self) -> impl Iterator<Item = &SyncActivity> {
        self.pairing_activity.iter().chain(&self.activity)
    }

    pub fn activity_of(&self, peer_id: &str) -> Option<&SyncActivity> {
        self.activities().find(|a| a.peer_id == peer_id)
    }

    fn end_pairing(&mut self) {
        self.pairing = None;
        self.pending_peer = None;
        self.word_code.clear();
        self.pairing_activity = None;
    }

    fn peer_name(&self, id: &str) -> String {
        self.paired_peers()
            .into_iter()
            .find(|p| p.id == id)
            .map_or_else(|| "A phone".to_owned(), |p| p.name)
    }

    /// Decide what to transfer, off the window's thread: it looks at books and
    /// their audio on disk.
    fn prepare_plan(
        &self,
        store: &YeduStore,
        proposal: Proposal,
        offered: Vec<Offer>,
        prefs: PeerSyncPrefs,
        peer_name: String,
        reply: mpsc::Sender<TransferPlan>,
    ) {
        let books = shelf_rows(store);
        let review_enabled = store.settings.review;
        let slot = Arc::clone(&self.active);
        std::thread::spawn(move || {
            let shelf = collect_shelf(books);
            let (plan, expected, conflicts, resolved) = build_transfer_plan(
                &shelf,
                &mut Revisions::load(),
                &proposal,
                prefs,
                review_enabled,
                &peer_name,
            );
            *slot.lock().unwrap() = Some(ActiveSyncCtx {
                offered,
                upload: proposal.upload,
                expected,
                conflicts,
                resolved,
            });
            let _ = reply.send(plan);
        });
    }

    fn apply(
        &mut self,
        store: &mut YeduStore,
        applied: AppliedTransfer,
        prefs: &PeerSyncPrefs,
        out: &mut LanPollOutcome,
        peer: &str,
    ) -> Receipt {
        let ctx = self.active.lock().unwrap().take().unwrap_or_default();
        out.new_conflicts.extend(ctx.conflicts);
        out.resolved_conflict_ids.extend(ctx.resolved);
        out.resolved_conflict_ids
            .extend(applied.phone.places.iter().cloned());
        let phone = applied.phone.clone();
        let receipt = apply_lan_transfer(
            store,
            applied,
            prefs,
            (&self.peer_name(peer), &ctx.offered),
            &ctx.upload,
            &ctx.expected,
            out,
        );
        out.resolved_conflict_ids.extend(receipt.places.clone());
        self.status = lan::sync_summary(&phone, &receipt);
        if !peer.is_empty() {
            let mut problems = receipt.errors.clone();
            problems.extend(phone.errors);
            sync_status::good(peer, self.status.clone(), problems, false);
        }
        receipt
    }

    /// Stop the sync with this phone. What has arrived stays.
    pub fn cancel_sync(&mut self, peer_id: &str) {
        if self
            .pairing_activity
            .as_ref()
            .is_some_and(|a| a.peer_id == peer_id)
        {
            self.cancel_pairing();
        } else if self.activity.take_if(|a| a.peer_id == peer_id).is_some() {
            if let Some(srv) = &self.persistent {
                srv.cancel(Some(peer_id));
            }
            self.status = "Sync cancelled.".to_owned();
        }
    }

    /// Stop the sync of the phone that has used the code.
    pub fn cancel_pairing(&mut self) {
        self.end_pairing();
        self.status = "Sync cancelled.".to_owned();
    }

    pub fn status_text(&self) -> String {
        self.activities()
            .next()
            .map_or_else(|| self.status.clone(), SyncActivity::text)
    }
}

#[cfg(test)]
#[path = "dropbox_tests.rs"]
mod dropbox_tests;
#[cfg(test)]
#[path = "progress_sync_tests.rs"]
mod progress_sync_tests;

#[cfg(test)]
#[path = "sync_backend/tests.rs"]
mod tests;

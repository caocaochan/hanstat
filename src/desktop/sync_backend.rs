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
use hanstat::android_lan_core::transport::{
    AppliedTransfer, Event as PairingEvent, LocalOffer, Pairing, PendingPeer, SessionInput,
};
use hanstat::library_columns::{Columns, Field, FieldType, HistCol, Value as ColValue};
use hanstat::reading_stats::{self, LeftAt};
use hanstat::secret::Slot;
use hanstat_reading_core::dropbox::{
    self, APP_KEY, CloudBookState, DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI, DEVICES_FOLDER,
    DeviceCloudState, OAUTH_TOKEN_URL, STATE_VERSION,
};
use hanstat_reading_core::lan::{
    self, BookFormat, Choice, CustomColumnDefSync, CustomColumnsSync, DictionaryConfig,
    DirectionSettings, Offer, PeerSyncPrefs, PlaceChange, PortableSettings, Proposal, Receipt,
    SettingsChoice, ShelfMeta, ThemeSettings, TransferPlan, TypographySettings,
};
use sha2::{Digest, Sha256};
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
    pub import_paths: Vec<PathBuf>,
    pub new_conflicts: Vec<SyncConflict>,
    pub resolved_conflict_ids: Vec<String>,
    pub toast: Option<String>,
    pub applied_reader_settings: Option<(PortableSettings, SettingsChoice)>,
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
        let prefs = PeerSyncPrefs {
            book_files: true,
            ..Default::default()
        };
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
            input.shelf,
            input.books_dir,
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
                        proposal: Proposal {
                            download: Vec::new(),
                            upload: Vec::new(),
                            download_settings: SettingsChoice::default(),
                            upload_settings: PortableSettings::default(),
                            download_sessions: false,
                            upload_sessions: Vec::new(),
                        },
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
                    let prefs = PeerSyncPrefs {
                        book_files: true,
                        ..Default::default()
                    };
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
                        let auto_prefs = PeerSyncPrefs {
                            book_files: false,
                            ..Default::default()
                        };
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
    let mut ps = PortableSettings::default();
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
            paragraph_spacing_hundredths: None,
            margins_hundredths: (reader.prefs.margins * 100.0).round().clamp(40.0, 200.0) as u16,
        });
    }
    if choice.theme {
        let rth = crate::theme::resolve_reader_theme(&reader.theme_id, &[]);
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
    let shelf = collect_shelf(store);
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
            Some(ShelfMeta {
                title: Some(book.title.chars().take(250).collect()),
                series: None,
                series_index_tenths: None,
                read: Some(store.known.read_book(&book.id).is_some()),
            })
        } else {
            None
        };
        let saved_items = prefs
            .saved_items
            .then(|| lan_saved::load_book(&book.id))
            .filter(|items| !items.is_empty());
        if bytes.is_none() && place.is_none() && shelf_meta.is_none() && saved_items.is_none() {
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
                options: None,
                shelf: shelf_meta,
                saved_items,
            },
            path: book.path.clone(),
        });
    }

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
    let offered_sessions = if prefs.sessions {
        reading_stats::export_sync_sessions()
    } else {
        Vec::new()
    };
    let shelf_map = shelf.into_iter().map(|b| (b.id, b.path)).collect();
    SessionInput {
        offers: local,
        settings: offered_settings,
        sessions: offered_sessions,
        shelf: shelf_map,
        books_dir: hanstat::books::dir_in(&hanstat::history::History::path()),
        grant,
    }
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
    let mut expected = BTreeMap::new();
    let mut upload = Vec::new();
    let mut conflicts = Vec::new();
    let mut resolved = Vec::new();

    for offer in &proposal.upload {
        let local = shelf.iter().find(|b| b.id == offer.id);
        let place = match local {
            Some(book) => resolve_desktop_place(revisions, &offer.id, &book.path),
            None => revisions.get(&offer.id),
        };
        let left = reading_stats::left_at(&offer.id);
        expected.insert(offer.id.clone(), left);
        let file =
            prefs.book_files && offer.bytes.is_some() && local.is_none_or(|b| !b.path.is_file());
        let mut accept_place = false;
        if prefs.places
            && let Some(incoming) = &offer.place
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
        let choice = Choice {
            id: offer.id.clone(),
            file,
            place: accept_place,
            options: false,
            shelf: prefs.shelf && offer.shelf.is_some() && (local.is_some() || file),
            saved_items: prefs.saved_items
                && offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
        };
        if choice.selected() {
            upload.push(choice);
        }
    }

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
    };
    let upload_settings = SettingsChoice {
        direction: allowed_settings.direction
            && proposal.upload_settings.direction.is_some()
            && !download_settings.direction,
        typography: allowed_settings.typography
            && proposal.upload_settings.typography.is_some()
            && !download_settings.typography,
        theme: allowed_settings.theme
            && proposal.upload_settings.theme.is_some()
            && !download_settings.theme,
        dict_order: allowed_settings.dict_order
            && proposal.upload_settings.dictionaries.is_some()
            && !download_settings.dict_order,
        dict_enabled: allowed_settings.dict_enabled
            && proposal.upload_settings.dictionaries.is_some()
            && !download_settings.dict_enabled,
        vocabulary: allowed_settings.vocabulary && proposal.upload_settings.vocabulary.is_some(),
        tracker: allowed_settings.tracker
            && proposal.upload_settings.tracker.is_some()
            && !download_settings.tracker,
        custom_columns: allowed_settings.custom_columns
            && proposal.upload_settings.custom_columns.is_some(),
        skip_hapax: allowed_settings.skip_hapax
            && proposal.upload_settings.skip_hapax.is_some()
            && !download_settings.skip_hapax,
    };
    let plan = TransferPlan {
        download: proposal.download.clone(),
        upload,
        download_settings,
        upload_settings,
        download_sessions: prefs.sessions && proposal.download_sessions,
        upload_sessions: prefs.sessions && !proposal.upload_sessions.is_empty(),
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
    } = applied;
    let mut desktop = Receipt {
        errors,
        ..Receipt::default()
    };

    for book in files {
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
        let before = store
            .settings
            .book_inputs
            .get(&id)
            .copied()
            .unwrap_or_default();
        let input = hanstat::extract::InputOptions {
            encoding: opts.encoding,
            language: opts.language,
        };
        store.settings.set_inputs_for(&id, input);
        match store.settings.save() {
            Ok(()) => desktop.options.push(id),
            Err(e) => {
                store.settings.set_inputs_for(&id, before);
                options_failed.insert(id);
                desktop.errors.push(e);
            }
        }
    }

    let mut known_dirty = false;
    let now_secs = crate::store::now_unix();
    for (id, meta) in shelf {
        let mut applied_any = false;
        let mut failed = false;
        if let Some(mut entry) = store.history.find(&id).cloned() {
            if let Some(title) = meta
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                && entry.title != title
            {
                entry.title = title.to_owned();
                match store.history.record(entry.clone(), false) {
                    Ok(_) => {
                        applied_any = true;
                        out.need_recompute = true;
                    }
                    Err(e) => {
                        desktop.errors.push(e);
                        failed = true;
                    }
                }
            }
            if let Some(read) = meta.read {
                if read && store.known.read_book(&id).is_none() {
                    store.known.set_read(hanstat::known::ReadBook {
                        id: id.clone(),
                        korean: entry.stats.language.is_korean(),
                        title: entry.title.clone(),
                        read: now_secs,
                        no_words: true,
                        ..Default::default()
                    });
                    known_dirty = true;
                    applied_any = true;
                } else if !read && store.known.unset_read(&id) {
                    known_dirty = true;
                    applied_any = true;
                }
            }
        }
        if !failed && (applied_any || meta.read.is_some() || meta.title.is_some()) {
            desktop.shelf.push(id);
        }
    }

    for (id, items) in saved_items {
        match lan_saved::merge_book(&id, &items) {
            Ok(_) => desktop.saved_items.push(id),
            Err(e) => desktop.errors.push(e),
        }
    }

    if plan.upload_settings.direction
        || plan.upload_settings.typography
        || plan.upload_settings.theme
    {
        desktop.settings.direction = plan.upload_settings.direction && settings.direction.is_some();
        desktop.settings.typography =
            plan.upload_settings.typography && settings.typography.is_some();
        desktop.settings.theme = plan.upload_settings.theme && settings.theme.is_some();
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
        if reading_stats::merge_lookups(&lookups) > 0
            && let Err(e) = reading_stats::save()
        {
            desktop.errors.push(e);
        }
        desktop.settings.vocabulary = true;
    }

    if known_dirty {
        let _ = store.known.save();
        out.need_recompute = true;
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

    if plan.upload_sessions && !sessions.is_empty() {
        match reading_stats::merge_sync_sessions(&sessions) {
            Ok(count) => desktop.sessions = count as u32,
            Err(e) => desktop.errors.push(e),
        }
    }

    for (id, offset) in positions {
        if options_failed.contains(&id) {
            continue;
        }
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
            match revisions.accept(&id, place, offset) {
                Ok(()) => desktop.places.push(id),
                Err(e) => desktop.errors.push(e),
            }
        }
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
    if !apply_order && !apply_enabled {
        return Ok(());
    }
    let root = hanstat::dict::root();
    let rows = hanstat::dict::manage::list(&root);
    let title_by_id: HashMap<String, String> = rows
        .into_iter()
        .filter_map(|(entry, meta)| {
            let title = meta?.title.trim().to_owned();
            (!title.is_empty()).then_some((entry.id, title))
        })
        .collect();
    let rank: HashMap<&str, usize> = cfg
        .ordered_titles
        .iter()
        .enumerate()
        .map(|(idx, title)| (title.as_str(), idx))
        .collect();
    let known: HashSet<&str> = cfg.ordered_titles.iter().map(String::as_str).collect();
    let enabled_set: HashSet<&str> = cfg.enabled_titles.iter().map(String::as_str).collect();
    hanstat::dict::manage::edit_manifest(&root, |manifest| {
        if apply_order {
            let mut indexed: Vec<_> = manifest.dicts.drain(..).enumerate().collect();
            indexed.sort_by_key(|(orig, entry)| {
                let r = title_by_id
                    .get(&entry.id)
                    .and_then(|t| rank.get(t.as_str()).copied())
                    .unwrap_or(usize::MAX);
                (r, *orig)
            });
            manifest.dicts = indexed.into_iter().map(|(_, entry)| entry).collect();
        }
        if apply_enabled {
            for entry in &mut manifest.dicts {
                if let Some(title) = title_by_id.get(&entry.id)
                    && known.contains(title.as_str())
                {
                    entry.enabled = enabled_set.contains(title.as_str());
                }
            }
        }
    })
}

fn export_custom_columns_sync(cols: &Columns) -> Option<CustomColumnsSync> {
    if cols.fields.is_empty() {
        return None;
    }
    let columns: Vec<CustomColumnDefSync> = cols
        .fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS)
        .map(|f| CustomColumnDefSync {
            id: f.id.to_string(),
            name: f.name.clone(),
            kind: match f.ty {
                FieldType::Text => "text",
                FieldType::Number => "number",
                FieldType::YesNo => "bool",
                FieldType::Rating => "rating",
                FieldType::Date => "date",
            }
            .to_owned(),
        })
        .collect();
    let mut values = BTreeMap::new();
    let mut updated = BTreeMap::new();
    for (book_id, map) in &cols.values {
        if !lan::is_book_id(book_id) || values.len() >= lan::MAX_CUSTOM_COLUMN_BOOKS {
            continue;
        }
        let mut book_vals = BTreeMap::new();
        let mut book_updated = BTreeMap::new();
        for (&fid, val) in map {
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
                let key = fid.to_string();
                let ts = cols.value_updated_at(book_id, fid);
                if ts > 0 {
                    book_updated.insert(key.clone(), ts);
                }
                book_vals.insert(key, s);
            }
        }
        if !book_vals.is_empty() {
            values.insert(book_id.clone(), book_vals);
            if !book_updated.is_empty() {
                updated.insert(book_id.clone(), book_updated);
            }
        }
    }
    Some(CustomColumnsSync {
        columns,
        values,
        updated,
    })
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

fn merge_custom_columns_sync(cols: &mut Columns, incoming: &CustomColumnsSync) -> bool {
    let mut changed = false;
    let mut id_map: HashMap<String, (u32, FieldType)> = HashMap::new();
    for def in &incoming.columns {
        let ty = match def.kind.as_str() {
            "text" => FieldType::Text,
            "number" => FieldType::Number,
            "bool" => FieldType::YesNo,
            "rating" => FieldType::Rating,
            "date" => FieldType::Date,
            _ => continue,
        };
        if let Some(existing) = cols
            .fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&def.name) && f.ty == ty)
        {
            id_map.insert(def.id.clone(), (existing.id, ty));
        } else {
            let new_id = cols.next_id;
            cols.next_id += 1;
            cols.fields.push(Field {
                id: new_id,
                name: def.name.clone(),
                ty,
            });
            cols.order.push((HistCol::Field(new_id), true));
            id_map.insert(def.id.clone(), (new_id, ty));
            changed = true;
        }
    }
    for (book_id, map) in &incoming.values {
        if !lan::is_book_id(book_id) {
            continue;
        }
        let inc_ts_map = incoming.updated.get(book_id);
        for (raw_col_id, raw_val) in map {
            let Some(&(fid, ty)) = id_map.get(raw_col_id) else {
                continue;
            };
            let parsed = match ty {
                FieldType::Text => Some(ColValue::Text(raw_val.clone())),
                FieldType::Number => raw_val.trim().parse::<f64>().ok().map(ColValue::Number),
                FieldType::YesNo => match raw_val.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" => Some(ColValue::Yes(true)),
                    "false" | "0" | "no" => Some(ColValue::Yes(false)),
                    _ => None,
                },
                FieldType::Rating => raw_val
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|&n| (1..=5).contains(&n))
                    .map(ColValue::Stars),
                FieldType::Date => parse_iso_date_days(raw_val.trim()).map(ColValue::Date),
            };
            if let Some(val) = parsed {
                let inc_ts = inc_ts_map
                    .and_then(|m| m.get(raw_col_id))
                    .copied()
                    .unwrap_or(0);
                let local_ts = cols.value_updated_at(book_id, fid);
                match cols.value(book_id, fid) {
                    None => {
                        cols.set_value_at(book_id, fid, Some(val), inc_ts);
                        changed = true;
                    }
                    Some(existing) if existing == &val => {
                        if inc_ts > local_ts {
                            cols.set_value_at(book_id, fid, Some(val), inc_ts);
                            changed = true;
                        }
                    }
                    Some(_) if inc_ts > local_ts => {
                        cols.set_value_at(book_id, fid, Some(val), inc_ts);
                        changed = true;
                    }
                    Some(_) => {}
                }
            }
        }
    }
    changed
}

fn export_vocabulary_config(known: &hanstat::known::Settings) -> Option<lan::VocabularyConfig> {
    let mut lists = Vec::new();
    for list in &known.lists {
        lists.push(lan::VocabularyListSync {
            name: list.name.clone(),
            korean: false,
            words: list.words.clone(),
        });
    }
    for list in &known.korean.lists {
        lists.push(lan::VocabularyListSync {
            name: list.name.clone(),
            korean: true,
            words: list.words.clone(),
        });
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
        names_zh: Vec::new(),
        marked_ko: known.korean.marked.clone(),
        unknown_ko: known.korean.unknown.clone(),
        names_ko: known.korean.names.clone(),
        lists,
        read_books: known
            .read
            .iter()
            .map(|b| lan::ReadBookSync {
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
        lookups: reading_stats::all_lookups()
            .into_iter()
            .take(lan::MAX_LOOKUPS)
            .map(|(korean, l)| lan::LookupSync {
                word: l.word,
                korean,
                count: l.count,
                first: l.first,
                last: l.last,
                book: l.book,
            })
            .collect(),
    };
    cfg.any().then_some(cfg)
}

fn merge_vocabulary_config(known: &mut hanstat::known::Settings, incoming: &lan::VocabularyConfig) {
    fn union_u8(dst: &mut Vec<u8>, src: &[u8]) {
        for &v in src {
            if !dst.contains(&v) {
                dst.push(v);
            }
        }
        dst.sort_unstable();
    }
    fn union_str(dst: &mut Vec<String>, src: &[String]) {
        let mut seen: HashSet<String> = dst.iter().cloned().collect();
        for w in src {
            let t = w.trim();
            if !t.is_empty() && seen.insert(t.to_owned()) {
                dst.push(t.to_owned());
            }
        }
    }
    union_u8(&mut known.levels, &incoming.hsk2025);
    union_u8(&mut known.hsk2021, &incoming.hsk2021);
    union_u8(&mut known.hsk2, &incoming.hsk2);
    union_u8(&mut known.tocfl, &incoming.tocfl);
    union_u8(&mut known.korean.levels, &incoming.korean_levels);
    union_str(&mut known.unknown, &incoming.unknown_zh);
    union_str(&mut known.marked, &incoming.marked_zh);
    known.marked.retain(|w| !known.unknown.contains(w));
    union_str(&mut known.korean.unknown, &incoming.unknown_ko);
    union_str(&mut known.korean.marked, &incoming.marked_ko);
    known
        .korean
        .marked
        .retain(|w| !known.korean.unknown.contains(w));
    union_str(&mut known.korean.names, &incoming.names_ko);
    union_str(&mut known.taken_back, &incoming.taken_back_zh);
    union_str(&mut known.korean.taken_back, &incoming.taken_back_ko);
    let mut read: Vec<lan::ReadBookSync> = known
        .read
        .iter()
        .map(|b| lan::ReadBookSync {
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
        .collect();
    if lan::ReadBookSync::merge(&mut read, &incoming.read_books) {
        let added: HashMap<&str, usize> = known
            .read
            .iter()
            .map(|b| (b.id.as_str(), b.added))
            .collect();
        known.read = read
            .into_iter()
            .map(|b| hanstat::known::ReadBook {
                added: added.get(b.id.as_str()).copied().unwrap_or(0),
                id: b.id,
                korean: b.korean,
                title: b.title,
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words,
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
            })
            .collect();
    }
    for list in &incoming.lists {
        let target = if list.korean {
            &mut known.korean.lists
        } else {
            &mut known.lists
        };
        if let Some(existing) = target.iter_mut().find(|l| l.name == list.name) {
            union_str(&mut existing.words, &list.words);
        } else {
            target.push(hanstat::known::WordList {
                name: list.name.clone(),
                path: PathBuf::new(),
                words: list.words.clone(),
            });
        }
    }
}

static DROPBOX_CONN_CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> =
    std::sync::Mutex::new(None);

pub fn invalidate_dropbox_connected_cache() {
    if let Ok(mut g) = DROPBOX_CONN_CACHE.lock() {
        *g = None;
    }
}

/// Check whether Dropbox sync is currently connected (cached 15s so `render()` never hits disk/DPAPI).
#[allow(dead_code)]
pub fn is_dropbox_connected() -> bool {
    if let Ok(g) = DROPBOX_CONN_CACHE.lock()
        && let Some((at, v)) = *g
        && at.elapsed() < std::time::Duration::from_secs(15)
    {
        return v;
    }
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    let cfg_ok = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("connected").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    let val = cfg_ok || DROPBOX_SLOT.load().ok().flatten().is_some();
    if let Ok(mut g) = DROPBOX_CONN_CACHE.lock() {
        *g = Some((std::time::Instant::now(), val));
    }
    val
}

/// One unresolved reading-position conflict between desktop and a synced phone/cloud device.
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
    let mut revs = Revisions::load();
    revs.adopt_base(book_id, remote_rev);
    revs.save()
}

pub fn resolve_conflict_use_remote(book_id: &str, remote_place: lan::Place) -> Result<(), String> {
    let mut revs = Revisions::load();
    revs.accept(book_id, remote_place, 0)
}

/// Execute a full bidirectional Dropbox App Folder sync:
/// 1. Refresh access token from encrypted DPAPI/Keychain refresh token.
/// 2. Upload this desktop's `/devices/<device_id>.json`.
/// 3. Download all peer `/devices/*.json` files and merge reading positions,
///    sessions, and saved items idempotently (returning any position conflicts).
pub fn sync_dropbox_now_blocking(
    books: &[(String, String, std::path::PathBuf)],
) -> Result<(String, Vec<SyncConflict>), String> {
    let refresh_token = DROPBOX_SLOT
        .load()?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Dropbox is not connected yet. Sign in first.".to_owned())?;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();

    // 1. Exchange refresh token for fresh short-lived access token
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        refresh_token.trim(),
        APP_KEY
    );
    let mut tok_resp = agent
        .post(OAUTH_TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form)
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

    // 2. Build local DeviceCloudState using canonical Revisions + sessions + saved items
    let identity = DesktopIdentity::load_or_create()?;
    let device_id = identity.device_id.clone();
    let device_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Desktop".to_owned());

    let mut revisions = Revisions::load();
    let mut cloud_books = BTreeMap::new();
    for (id, title, path) in books {
        if !lan::is_book_id(id) {
            continue;
        }
        let format = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        {
            BookFormat::Txt
        } else {
            BookFormat::Epub
        };
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.{}", &id[..id.len().min(12)], format.extension()));
        let place = resolve_desktop_place(&mut revisions, id, path);
        let saved_items = lan_saved::load_book(id);
        cloud_books.insert(
            id.clone(),
            CloudBookState {
                id: id.clone(),
                title: title.chars().take(250).collect(),
                filename,
                format,
                bytes: std::fs::metadata(path).ok().map(|m| m.len()),
                has_cloud_file: false,
                place,
                options: None,
                shelf: None,
                saved_items,
            },
        );
    }
    let _ = revisions.save();

    let local_state = DeviceCloudState {
        version: STATE_VERSION,
        device_id: device_id.clone(),
        device_name,
        platform: "desktop".to_owned(),
        updated_at: crate::store::now_unix(),
        books: cloud_books,
        settings: PortableSettings::default(),
        sessions: hanstat::reading_stats::export_sync_sessions(),
    };
    let payload = serde_json::to_vec(&local_state).map_err(|e| e.to_string())?;
    let my_path = format!("{DEVICES_FOLDER}/{device_id}.json");
    let up_arg = serde_json::json!({
        "path": my_path,
        "mode": "overwrite",
        "mute": true,
    })
    .to_string();

    let mut up_resp = agent
        .post("https://content.dropboxapi.com/2/files/upload")
        .header("Authorization", &auth_header)
        .header("Dropbox-API-Arg", &up_arg)
        .header("Content-Type", "application/octet-stream")
        .send(payload)
        .map_err(|e| format!("Dropbox upload failed: {e}"))?;
    if up_resp.status().as_u16() != 200 {
        let body = up_resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox upload HTTP {}: {body}",
            up_resp.status().as_u16()
        ));
    }

    // 3. List `/devices` and merge every remote device's JSON
    let mut list_resp = agent
        .post("https://api.dropboxapi.com/2/files/list_folder")
        .header("Authorization", &auth_header)
        .header("Content-Type", "application/json")
        .send(serde_json::json!({ "path": DEVICES_FOLDER }).to_string())
        .map_err(|e| format!("Dropbox list_folder failed: {e}"))?;
    let list_body = list_resp.body_mut().read_to_string().unwrap_or_default();
    let list_json: serde_json::Value =
        serde_json::from_str(&list_body).unwrap_or(serde_json::Value::Null);

    let mut peers_synced = 0usize;
    let mut places_applied = 0usize;
    let mut sessions_added = 0usize;
    let mut saved_merged = 0usize;
    let mut conflicts = Vec::new();

    if let Some(entries) = list_json.get("entries").and_then(|e| e.as_array()) {
        for ent in entries {
            let Some(p_lower) = ent.get("path_lower").and_then(|s| s.as_str()) else {
                continue;
            };
            if !p_lower.ends_with(".json") || p_lower.eq_ignore_ascii_case(&my_path) {
                continue;
            }
            let dl_arg = serde_json::json!({ "path": p_lower }).to_string();
            let Ok(mut dl_resp) = agent
                .post("https://content.dropboxapi.com/2/files/download")
                .header("Authorization", &auth_header)
                .header("Dropbox-API-Arg", &dl_arg)
                .send(&[][..])
            else {
                continue;
            };
            if dl_resp.status().as_u16() != 200 {
                continue;
            }
            let Ok(raw) = dl_resp.body_mut().read_to_string() else {
                continue;
            };
            let Ok(remote) = serde_json::from_str::<DeviceCloudState>(&raw) else {
                continue;
            };
            if remote.device_id == device_id {
                continue;
            }
            peers_synced += 1;

            if !remote.sessions.is_empty()
                && let Ok(n) = hanstat::reading_stats::merge_sync_sessions(&remote.sessions)
            {
                sessions_added += n;
            }

            for (bid, bstate) in &remote.books {
                if !bstate.saved_items.is_empty()
                    && lan_saved::merge_book(bid, &bstate.saved_items).unwrap_or(false)
                {
                    saved_merged += 1;
                }
                if let Some(ref incoming) = bstate.place {
                    let local_place = books
                        .iter()
                        .find(|(id, _, _)| id == bid)
                        .and_then(|(_, _, path)| resolve_desktop_place(&mut revisions, bid, path))
                        .or_else(|| revisions.get(bid));
                    match lan::compare_places(local_place.as_ref(), incoming) {
                        PlaceChange::Apply => {
                            if revisions.accept(bid, incoming.clone(), 0).is_ok() {
                                places_applied += 1;
                            }
                        }
                        PlaceChange::Conflict => {
                            let local_ch = local_place
                                .as_ref()
                                .map(|p| p.locator.spine as usize)
                                .unwrap_or(0);
                            conflicts.push(SyncConflict {
                                book_id: bid.clone(),
                                title: bstate.title.clone(),
                                source_device: remote.device_name.clone(),
                                local_chapter: local_ch,
                                remote_chapter: incoming.locator.spine as usize,
                                remote_place: incoming.clone(),
                            });
                        }
                        PlaceChange::Same | PlaceChange::Older => {}
                    }
                }
            }
        }
    }
    let _ = revisions.save();

    let summary = format!(
        "Synced with {peers_synced} device(s) · {places_applied} position(s) · +{sessions_added} session(s) · {saved_merged} saved-item book(s)"
    );
    Ok((summary, conflicts))
}

/// Disconnect Dropbox: delete the stored refresh token and clear `connected` in `dropbox/config.json`.
#[allow(dead_code)]
pub fn disconnect_dropbox() -> Result<(), String> {
    let _ = DROPBOX_SLOT.store("");
    invalidate_dropbox_connected_cache();
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    if let Ok(raw) = std::fs::read_to_string(&cfg_path)
        && let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(obj) = v.as_object_mut()
    {
        obj.insert("connected".to_owned(), serde_json::Value::Bool(false));
        if let Ok(json) = serde_json::to_string_pretty(&v) {
            let _ = std::fs::write(&cfg_path, json);
        }
    }
    Ok(())
}

/// Start a real Dropbox OAuth 2.0 PKCE authorization flow:
/// returns `(authorize_url, receiver_for_result)`.
pub fn start_dropbox_pkce_oauth()
-> Result<(String, std::sync::mpsc::Receiver<Result<String, String>>), String> {
    let mut verifier_raw = [0u8; 32];
    getrandom::fill(&mut verifier_raw).map_err(|e| format!("Random error: {e}"))?;
    let verifier = dropbox::base64url_no_pad(&verifier_raw);
    let challenge = dropbox::base64url_no_pad(&Sha256::digest(verifier.as_bytes()));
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
    if let Ok(json) = serde_json::to_string_pretty(&serde_json::Value::Object(cfg_obj)) {
        let _ = std::fs::write(cfg_path, json);
    }
    Ok("Dropbox connected and refresh token saved securely!".to_owned())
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

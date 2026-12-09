//! Desktop end of Android LAN sync — both QR pairing and Stage 1C+ persistent LAN sync.

mod mdns;
mod peers;
pub(crate) mod revisions;
pub(crate) mod saved;
mod server;
mod transport;

use crate::library_columns::{Columns, Field, FieldType, HistCol, Value};
use crate::reading_stats::{self, LeftAt};
use crate::{App, BatchMode};
use eframe::egui::{self, Color32, RichText, Sense, Vec2, pos2};
use hanstat_reading_core::lan::{
    self, BookFormat, Choice, CustomColumnDefSync, CustomColumnsSync, DictionaryConfig, Offer,
    PeerSyncPrefs, Place, PlaceChange, PortableSettings, Proposal, Receipt, SettingsChoice,
    ShelfMeta, TransferPlan,
};
use peers::{DesktopIdentity, PeerStore, now_unix};
use revisions::Revisions;
use server::{PersistentServer, ServerEvent};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use transport::{AppliedTransfer, Event, LocalOffer, Pairing, PendingPeer, SessionInput};

struct ShelfBook {
    id: String,
    title: String,
    format: BookFormat,
    path: PathBuf,
}

/// A reading position where both desktop and phone moved since the last shared revision.
#[derive(Clone, Debug)]
pub(crate) struct PositionConflict {
    pub peer_name: String,
    pub book_id: String,
    pub book_title: String,
    pub desktop_chapter: usize,
    pub phone_chapter: usize,
    pub phone_excerpt: String,
    pub phone_place: Place,
}

struct AutoContext {
    offered: Vec<Offer>,
    proposal: Proposal,
    expected: BTreeMap<String, Option<LeftAt>>,
}

/// Persistent LAN sync controller held on [`App`]. Runs a background TLS 1.3 listener and
/// mDNS advertiser whenever at least one Android device is paired.
pub(crate) struct Manager {
    identity: Option<DesktopIdentity>,
    peers: Arc<Mutex<PeerStore>>,
    server: Option<PersistentServer>,
    revisions: Revisions,
    active_auto: Option<AutoContext>,
    pub conflicts: Vec<PositionConflict>,
    pub last_status: Option<String>,
    expanded_peer: Option<String>,
    confirm_forget: Option<String>,
    initialized: bool,
}

impl Default for Manager {
    fn default() -> Self {
        Self {
            identity: None,
            peers: Arc::new(Mutex::new(PeerStore::load())),
            server: None,
            revisions: Revisions::load(),
            active_auto: None,
            conflicts: Vec::new(),
            last_status: None,
            expanded_peer: None,
            confirm_forget: None,
            initialized: false,
        }
    }
}

impl Manager {
    pub fn identity(&mut self) -> Result<DesktopIdentity, String> {
        if let Some(id) = &self.identity {
            return Ok(id.clone());
        }
        let id = DesktopIdentity::load_or_create()?;
        self.identity = Some(id.clone());
        Ok(id)
    }

    pub fn persistent_port(&self) -> u16 {
        self.server
            .as_ref()
            .map_or(lan::DEFAULT_PERSISTENT_PORT, |s| s.port)
    }

    pub fn ensure_server(&mut self, ctx: &egui::Context) {
        let has_peers = self.peers.lock().unwrap().has_active_peers();
        if has_peers && self.server.is_none() {
            match self
                .identity()
                .and_then(|id| PersistentServer::start(id, Arc::clone(&self.peers), ctx.clone()))
            {
                Ok(srv) => self.server = Some(srv),
                Err(err) => self.last_status = Some(err),
            }
        } else if !has_peers && self.server.is_some() {
            self.server = None;
        }
    }

    fn register_paired(&mut self, peer: PendingPeer, prefs: PeerSyncPrefs, ctx: &egui::Context) {
        let res = self.peers.lock().unwrap().register(
            peer.id,
            peer.name.clone(),
            peer.secret,
            peer.addr,
            prefs,
        );
        if let Err(err) = res {
            self.last_status = Some(err);
        } else {
            self.last_status = Some(format!("Paired with {} for automatic LAN sync.", peer.name));
            self.ensure_server(ctx);
        }
    }

    pub fn poll(&mut self, app: &mut App, ctx: &egui::Context) {
        if !self.initialized {
            self.initialized = true;
            self.ensure_server(ctx);
        }
        let events: Vec<ServerEvent> = match &self.server {
            Some(srv) => srv.events.try_iter().collect(),
            None => return,
        };
        for event in events {
            match event {
                ServerEvent::NeedSnapshot { peer, reply } => {
                    self.revisions = Revisions::load();
                    let input =
                        build_snapshot(app, ctx, &mut self.revisions, None, peer.prefs, None);
                    let _ = self.revisions.save();
                    let offered = input.offers.iter().map(|o| o.offer.clone()).collect();
                    self.active_auto = Some(AutoContext {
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
                    let shelf = collect_shelf(app);
                    let mut expected = BTreeMap::new();
                    let mut upload = Vec::new();
                    for offer in &proposal.upload {
                        let local = shelf.iter().find(|b| b.id == offer.id);
                        let place = self.revisions.get(&offer.id);
                        let left = reading_stats::left_at(&offer.id);
                        expected.insert(offer.id.clone(), left);
                        let file = peer.prefs.book_files
                            && offer.bytes.is_some()
                            && local.is_none_or(|b| !b.path.is_file());
                        let mut accept_place = false;
                        if peer.prefs.places
                            && let Some(incoming) = &offer.place
                        {
                            let mut change = lan::compare_places(place.as_ref(), incoming);
                            if place.is_none() && left.is_some() {
                                change = PlaceChange::Conflict;
                            }
                            if change == PlaceChange::Conflict && local.is_some() {
                                self.record_conflict(PositionConflict {
                                    peer_name: peer.name.clone(),
                                    book_id: offer.id.clone(),
                                    book_title: offer.title.clone(),
                                    desktop_chapter: left.map_or(0, |p| p.spine as usize + 1),
                                    phone_chapter: incoming.locator.spine as usize + 1,
                                    phone_excerpt: incoming
                                        .passage
                                        .as_ref()
                                        .map(|p| p.excerpt.clone())
                                        .unwrap_or_default(),
                                    phone_place: incoming.clone(),
                                });
                            } else {
                                if change == PlaceChange::Same {
                                    self.conflicts.retain(|c| c.book_id != offer.id);
                                }
                                accept_place =
                                    matches!(change, PlaceChange::Apply | PlaceChange::Same)
                                        && (local.is_some() || file);
                            }
                        }
                        let choice = Choice {
                            id: offer.id.clone(),
                            file,
                            place: accept_place,
                            options: false,
                            shelf: peer.prefs.shelf
                                && offer.shelf.is_some()
                                && (local.is_some() || file),
                            saved_items: peer.prefs.saved_items
                                && offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
                        };
                        if choice.selected() {
                            upload.push(choice);
                        }
                    }
                    let allowed_settings = peer.prefs.settings_choice();
                    let download_settings = SettingsChoice {
                        direction: proposal.download_settings.direction
                            && allowed_settings.direction,
                        typography: proposal.download_settings.typography
                            && allowed_settings.typography,
                        theme: proposal.download_settings.theme && allowed_settings.theme,
                        dict_order: proposal.download_settings.dict_order
                            && allowed_settings.dict_order,
                        dict_enabled: proposal.download_settings.dict_enabled
                            && allowed_settings.dict_enabled,
                        vocabulary: proposal.download_settings.vocabulary
                            && allowed_settings.vocabulary,
                        tracker: proposal.download_settings.tracker && allowed_settings.tracker,
                        custom_columns: proposal.download_settings.custom_columns
                            && allowed_settings.custom_columns,
                        skip_hapax: proposal.download_settings.skip_hapax
                            && allowed_settings.skip_hapax,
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
                        vocabulary: allowed_settings.vocabulary
                            && proposal.upload_settings.vocabulary.is_some(),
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
                        download_sessions: peer.prefs.sessions && proposal.download_sessions,
                        upload_sessions: peer.prefs.sessions
                            && !proposal.upload_sessions.is_empty(),
                    };
                    self.active_auto = Some(AutoContext {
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
                    let receipt = apply_transfer(
                        app,
                        ctx,
                        &mut self.revisions,
                        *applied,
                        &offered,
                        &proposal_upload,
                        &expected,
                    );
                    self.conflicts.retain(|c| {
                        !receipt.places.contains(&c.book_id) && !phone_places.contains(&c.book_id)
                    });
                    let _ = self.peers.lock().unwrap().mark_synced(&peer_id, &peer_addr);
                    let _ = reply.send(receipt);
                }
                ServerEvent::RemoteForget { peer_id } => {
                    let _ = self.peers.lock().unwrap().forget(&peer_id);
                    self.last_status =
                        Some("A paired phone disconnected and was forgotten.".into());
                    self.ensure_server(ctx);
                }
                ServerEvent::Status(msg) => {
                    self.last_status = Some(msg);
                }
            }
        }
    }

    fn record_conflict(&mut self, conflict: PositionConflict) {
        if let Some(existing) = self
            .conflicts
            .iter_mut()
            .find(|c| c.book_id == conflict.book_id)
        {
            *existing = conflict;
        } else {
            self.conflicts.push(conflict);
        }
    }

    /// Clean, modern Paired Devices & LAN Sync section rendered in `Settings → System`.
    pub fn settings_ui(&mut self, ui: &mut egui::Ui, app: &mut App, ctx: &egui::Context) -> bool {
        let mut open_pair_dialog = false;
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Android LAN Sync");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Pair phone…").clicked() {
                        open_pair_dialog = true;
                    }
                    if let Some(srv) = &self.server {
                        ui.label(
                            RichText::new(format!("● Listening (port {})", srv.port))
                                .small()
                                .color(crate::palette::good()),
                        );
                    }
                });
            });

            let active = self.peers.lock().unwrap().active_peers();
            if active.is_empty() {
                ui.add_space(4.0);
                ui.weak(
                    "Pair your Android phone once with a QR code. After that, whenever both apps are open on the same Wi-Fi, reading progress, sessions, vocabulary and settings sync automatically.",
                );
            } else {
                ui.add_space(6.0);
                let now = now_unix();
                for peer in active {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&peer.name);
                            let sync_label = format_age(now, peer.last_sync);
                            ui.weak(format!("· Last synced {sync_label}"));
                            if !peer.last_addr.is_empty() {
                                ui.weak(format!("({})", peer.last_addr));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if self.confirm_forget.as_deref() == Some(peer.id.as_str()) {
                                        if ui
                                            .button(
                                                RichText::new("Confirm forget")
                                                    .color(crate::palette::warn()),
                                            )
                                            .clicked()
                                        {
                                            let _ = self.peers.lock().unwrap().forget(&peer.id);
                                            self.confirm_forget = None;
                                            self.ensure_server(ctx);
                                        }
                                        if ui.button("Cancel").clicked() {
                                            self.confirm_forget = None;
                                        }
                                    } else if ui.button("Forget").clicked() {
                                        self.confirm_forget = Some(peer.id.clone());
                                    }
                                    let is_open =
                                        self.expanded_peer.as_deref() == Some(peer.id.as_str());
                                    if ui
                                        .button(if is_open { "Hide options" } else { "Options" })
                                        .clicked()
                                    {
                                        self.expanded_peer =
                                            if is_open { None } else { Some(peer.id.clone()) };
                                    }
                                },
                            );
                        });
                        if self.expanded_peer.as_deref() == Some(peer.id.as_str()) {
                            ui.add_space(4.0);
                            let mut prefs = peer.prefs;
                            let changed = peer_prefs_chips_ui(ui, &mut prefs);
                            if changed {
                                let _ = self.peers.lock().unwrap().update_prefs(&peer.id, prefs);
                            }
                        }
                    });
                }
            }

            if !self.conflicts.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "Position conflicts ({}) — both devices moved:",
                        self.conflicts.len()
                    ))
                    .strong()
                    .color(crate::palette::warn()),
                );
                let mut resolved_idx: Option<(usize, bool)> = None;
                for (i, c) in self.conflicts.iter().enumerate() {
                    ui.group(|ui| {
                        ui.strong(&c.book_title);
                        ui.weak(format!(
                            "Desktop: Chapter {} · {}: Chapter {}",
                            c.desktop_chapter, c.peer_name, c.phone_chapter
                        ));
                        if !c.phone_excerpt.is_empty() {
                            ui.weak(format!("“{}”", c.phone_excerpt));
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Keep desktop").clicked() {
                                resolved_idx = Some((i, false));
                            }
                            if ui.button("Use phone position").clicked() {
                                resolved_idx = Some((i, true));
                            }
                        });
                    });
                }
                if let Some((idx, use_phone)) = resolved_idx {
                    let c = self.conflicts.remove(idx);
                    self.revisions = Revisions::load();
                    if use_phone {
                        if let Some(entry) = app.history.find(&c.book_id).cloned()
                            && let Ok((offset, _)) = transport_read_pos(&entry.path, &c.book_id, &c.phone_place)
                        {
                            let _ = self.revisions.accept(&c.book_id, c.phone_place, offset);
                            let _ = self.revisions.save();
                        }
                    } else {
                        self.revisions.adopt_base(&c.book_id, &c.phone_place.revision);
                        let _ = self.revisions.save();
                    }
                }
            }

            if let Some(status) = &self.last_status {
                ui.add_space(4.0);
                ui.weak(status);
            }
        });
        open_pair_dialog
    }
}

fn transport_read_pos(
    path: &std::path::Path,
    id: &str,
    place: &Place,
) -> Result<(usize, hanstat_reading_core::lan::Passage), String> {
    use hanstat_reading_core::{epub::Epub, tree};
    let input = hanstat::settings::Settings::load().inputs_for(path, Some(id));
    let epub = Epub::open_bounded(path, input.encoding, input.language)?;
    let chapter = epub
        .spine
        .get(place.locator.spine as usize)
        .ok_or("Reading position is outside this book.")?;
    let tree = tree::build(&epub, chapter, &mut tree::SheetCache::default());
    let offset = tree
        .text_offset_for_source(place.locator.source)
        .ok_or("Reading position is outside this chapter.")?;
    Ok((
        offset,
        hanstat_reading_core::lan::Passage {
            encoding: epub.text_encoding.map(str::to_owned),
            chapter: format!("Chapter {}", place.locator.spine + 1),
            excerpt: tree
                .source_excerpt(place.locator.source)
                .unwrap_or_default(),
        },
    ))
}

fn format_age(now: u64, then: u64) -> String {
    if then == 0 {
        return "never".to_owned();
    }
    let diff = now.saturating_sub(then);
    match diff {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{}m ago", diff / 60),
        3600..=86399 => format!("{}h ago", diff / 3600),
        _ => format!("{}d ago", diff / 86400),
    }
}

fn peer_prefs_chips_ui(ui: &mut egui::Ui, prefs: &mut PeerSyncPrefs) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.weak("Reading:");
        changed |= ui.toggle_value(&mut prefs.places, "Positions").changed();
        changed |= ui.toggle_value(&mut prefs.sessions, "Sessions").changed();
        changed |= ui
            .toggle_value(&mut prefs.saved_items, "Saved items")
            .changed();
        changed |= ui.toggle_value(&mut prefs.shelf, "Shelf info").changed();
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Study & settings:");
        changed |= ui
            .toggle_value(&mut prefs.vocabulary, "Vocabulary")
            .changed();
        changed |= ui
            .toggle_value(&mut prefs.tracker, "Goals & speed")
            .changed();
        changed |= ui
            .toggle_value(&mut prefs.custom_columns, "Custom columns")
            .changed();
        changed |= ui.toggle_value(&mut prefs.direction, "Direction").changed();
        changed |= ui
            .toggle_value(&mut prefs.typography, "Typography")
            .changed();
        changed |= ui
            .toggle_value(&mut prefs.dict_order, "Dict order")
            .changed();
        changed |= ui
            .toggle_value(&mut prefs.skip_hapax, "Skip once-words")
            .changed();
        changed |= ui.toggle_value(&mut prefs.theme, "Theme").changed();
        changed |= ui
            .toggle_value(&mut prefs.dict_enabled, "Dict enabled")
            .changed();
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Files:");
        changed |= ui
            .toggle_value(
                &mut prefs.book_files,
                "Transfer missing book files automatically",
            )
            .changed();
    });
    changed
}

fn collect_shelf(app: &App) -> Vec<ShelfBook> {
    app.history
        .all()
        .filter_map(|book| {
            let format = match book
                .path
                .extension()?
                .to_str()?
                .to_ascii_lowercase()
                .as_str()
            {
                "epub" => BookFormat::Epub,
                "txt" | "text" => BookFormat::Txt,
                _ => return None,
            };
            if !lan::is_book_id(&book.id) {
                return None;
            }
            Some(ShelfBook {
                id: book.id.clone(),
                title: book.title.clone(),
                format,
                path: book.path.clone(),
            })
        })
        .collect()
}

fn build_snapshot(
    app: &App,
    ctx: &egui::Context,
    revisions: &mut Revisions,
    chosen_ids: Option<&BTreeSet<String>>,
    prefs: PeerSyncPrefs,
    grant: Option<lan::PairingGrant>,
) -> SessionInput {
    let shelf = collect_shelf(app);
    let mut local = Vec::new();
    for book in &shelf {
        let explicitly_chosen = chosen_ids.is_none_or(|set| set.contains(&book.id));
        let bytes = if prefs.book_files && explicitly_chosen {
            book.path
                .metadata()
                .ok()
                .map(|m| m.len())
                .filter(|&size| size > 0 && size <= book.format.max_bytes())
        } else {
            None
        };
        let place = if prefs.places {
            revisions.get(&book.id)
        } else {
            None
        };
        let shelf_meta = if prefs.shelf && (explicitly_chosen || place.is_some()) {
            let series = crate::book_series::meta(&book.id);
            Some(ShelfMeta {
                title: Some(book.title.chars().take(250).collect()),
                series: series.as_ref().map(|m| m.name.chars().take(250).collect()),
                series_index_tenths: series
                    .as_ref()
                    .map(|m| (m.index.clamp(0.0, 10_000.0) * 10.0).round() as u32),
                read: Some(app.known.settings.read_book(&book.id).is_some()),
            })
        } else {
            None
        };
        let saved_items = prefs
            .saved_items
            .then(|| saved::load_book(&book.id))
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
    let mut offered_settings = crate::reader::portable_settings(
        ctx,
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
        offered_settings.vocabulary = export_vocabulary_config(&app.known.settings);
    }
    if prefs.tracker {
        offered_settings.tracker = Some(reading_stats::export_tracker_sync_settings());
    }
    if prefs.custom_columns {
        offered_settings.custom_columns = export_custom_columns_sync(&app.columns.cols);
    }
    if prefs.skip_hapax {
        offered_settings.skip_hapax = Some(app.settings.skip_hapax);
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
        books_dir: app.history.books(),
        grant,
    }
}

fn apply_transfer(
    app: &mut App,
    ctx: &egui::Context,
    revisions: &mut Revisions,
    applied: AppliedTransfer,
    offered: &[Offer],
    proposal_upload: &[Offer],
    expected: &BTreeMap<String, Option<LeftAt>>,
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
    let can_queue = app
        .batch
        .as_ref()
        .is_none_or(|batch| batch.mode == BatchMode::Auto);
    let mut analyse = Vec::new();
    for book in files {
        if let Some(existing) = app.history.find(&book.id) {
            if existing.path.is_file() {
                desktop.stored.push(book.id);
                continue;
            }
            let mut entry = existing.clone();
            entry.path = book.path;
            if let Err(error) = app.history.record(entry, false) {
                desktop.errors.push(error);
                continue;
            }
        } else if can_queue {
            analyse.push(
                app.batch_item(
                    book.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    book.path,
                    app.default_segmenter,
                ),
            );
        } else {
            desktop.errors.push(
                "Finish the current library analysis and sync again to add books.".to_owned(),
            );
            continue;
        }
        desktop.stored.push(book.id);
    }
    let mut options_failed = BTreeSet::new();
    for (id, options) in options {
        let before = app
            .settings
            .book_inputs
            .get(&id)
            .copied()
            .unwrap_or_default();
        let input = hanstat::extract::InputOptions {
            encoding: options.encoding,
            language: options.language,
        };
        app.settings.set_inputs_for(&id, input);
        match app.settings.save() {
            Ok(()) => desktop.options.push(id),
            Err(error) => {
                app.settings.set_inputs_for(&id, before);
                options_failed.insert(id);
                desktop.errors.push(error);
            }
        }
    }
    let mut known_dirty = false;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for (id, meta) in shelf {
        let mut applied_any = false;
        let mut failed = false;
        let existing = app.history.find(&id).cloned();
        if let Some(mut entry) = existing {
            if let Some(title) = meta
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                && entry.title != title
            {
                entry.title = title.to_owned();
                match app.history.record(entry.clone(), false) {
                    Ok(_) => applied_any = true,
                    Err(error) => {
                        desktop.errors.push(error);
                        failed = true;
                    }
                }
            }
            if let Some(read) = meta.read {
                if read && app.known.settings.read_book(&id).is_none() {
                    app.known.settings.set_read(hanstat::known::ReadBook {
                        id: id.clone(),
                        korean: entry.stats.language.is_korean(),
                        title: entry.title.clone(),
                        read: now_secs,
                        no_words: true,
                        ..Default::default()
                    });
                    known_dirty = true;
                    applied_any = true;
                } else if !read && app.known.settings.unset_read(&id) {
                    known_dirty = true;
                    applied_any = true;
                }
            }
        }
        if let Some(series) = meta.series.as_deref().map(str::trim) {
            let next = (!series.is_empty()).then(|| hanstat::series::Meta {
                name: series.to_owned(),
                index: meta.series_index_tenths.map_or(1.0, |t| t as f64 / 10.0),
            });
            crate::book_series::set_meta(&id, next);
            applied_any = true;
        }
        if !failed && (applied_any || meta.read.is_some() || meta.title.is_some()) {
            desktop.shelf.push(id);
        }
    }
    if known_dirty {
        app.known_changed(ctx);
    }
    for (id, items) in saved_items {
        match saved::merge_book(&id, &items) {
            Ok(_) => desktop.saved_items.push(id),
            Err(error) => desktop.errors.push(error),
        }
    }
    if plan.upload_settings.direction
        || plan.upload_settings.typography
        || plan.upload_settings.theme
    {
        match crate::reader::apply_portable_settings(
            ctx,
            &settings,
            plan.upload_settings,
            app.reader.as_mut(),
        ) {
            Ok(applied) => {
                desktop.settings.direction = applied.direction;
                desktop.settings.typography = applied.typography;
                desktop.settings.theme = applied.theme;
            }
            Err(error) => desktop.errors.push(error),
        }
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
                app.app_dict.reload_after_sync();
                desktop.settings.dict_order = plan.upload_settings.dict_order;
                desktop.settings.dict_enabled = plan.upload_settings.dict_enabled;
            }
            Err(error) => desktop.errors.push(error),
        }
    }
    if plan.upload_settings.vocabulary
        && let Some(vocab_cfg) = &settings.vocabulary
    {
        merge_vocabulary_config(&mut app.known.settings, vocab_cfg);
        app.known_changed(ctx);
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
            && let Err(error) = reading_stats::save()
        {
            desktop.errors.push(error);
        }
        desktop.settings.vocabulary = true;
    }
    if plan.upload_settings.tracker
        && let Some(tracker) = settings.tracker
    {
        match reading_stats::apply_tracker_sync_settings(tracker) {
            Ok(()) => desktop.settings.tracker = true,
            Err(error) => desktop.errors.push(error),
        }
    }
    if plan.upload_settings.custom_columns
        && let Some(cols_sync) = &settings.custom_columns
    {
        if merge_custom_columns_sync(&mut app.columns.cols, cols_sync) {
            if let Err(error) = app.columns.cols.save() {
                desktop.errors.push(error);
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
        if app.settings.skip_hapax != skip {
            app.settings.skip_hapax = skip;
            if let Err(error) = app.settings.save() {
                desktop.errors.push(error);
            }
        }
        desktop.settings.skip_hapax = true;
    }
    if plan.upload_sessions && !sessions.is_empty() {
        match reading_stats::merge_sync_sessions(&sessions) {
            Ok(count) => desktop.sessions = count as u32,
            Err(error) => desktop.errors.push(error),
        }
    }
    for (id, offset) in positions {
        if options_failed.contains(&id) {
            continue;
        }
        if expected.get(&id).copied().flatten() != reading_stats::left_at(&id) {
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
                Err(error) => desktop.errors.push(error),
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
    if let Err(error) = revisions.save() {
        desktop.errors.push(error);
    }
    if !analyse.is_empty() {
        app.start_batch(analyse, None, BatchMode::Open, ctx);
    }
    desktop
}

struct Review {
    proposal: Proposal,
    selected: TransferPlan,
    expected: BTreeMap<String, Option<LeftAt>>,
    comparison: BTreeMap<String, PlaceChange>,
}

enum Phase {
    Draft,
    Pairing,
    Connected,
    Review(Box<Review>),
    Transfer(Box<Review>),
    Applying(Receipt, Receipt),
    Done(Receipt, Receipt),
    Error(String),
}

pub(crate) struct Dialog {
    phase: Phase,
    pairing: Option<Pairing>,
    pending_peer: Option<PendingPeer>,
    paired_persistently: bool,
    interfaces: Vec<(String, Ipv4Addr)>,
    address: Option<Ipv4Addr>,
    shelf: Vec<ShelfBook>,
    chosen: BTreeSet<String>,
    remember_device: bool,
    prefs: PeerSyncPrefs,
    show_books: bool,
    show_categories: bool,
    show_review_details: bool,
    search: String,
    offered: Vec<Offer>,
    offered_settings: PortableSettings,
    offered_sessions_count: usize,
    revisions: Revisions,
}

impl Dialog {
    pub fn new(app: &App) -> Self {
        let interfaces = transport::addresses();
        let shelf = collect_shelf(app);
        let prefs = PeerSyncPrefs {
            book_files: true,
            ..Default::default()
        };
        Self {
            phase: Phase::Draft,
            pairing: None,
            pending_peer: None,
            paired_persistently: false,
            address: interfaces.first().map(|(_, ip)| *ip),
            interfaces,
            shelf,
            chosen: BTreeSet::new(),
            remember_device: true,
            prefs,
            show_books: false,
            show_categories: false,
            show_review_details: false,
            search: String::new(),
            offered: Vec::new(),
            offered_settings: PortableSettings::default(),
            offered_sessions_count: 0,
            revisions: Revisions::load(),
        }
    }

    fn start(&mut self, app: &mut App, ctx: &egui::Context) -> Result<(), String> {
        let address = self.address.ok_or("Choose a local network interface.")?;
        let (identity, persistent_port) = {
            let mgr = app
                .android_lan_manager
                .as_mut()
                .ok_or("LAN sync manager is unavailable.")?;
            (mgr.identity()?, mgr.persistent_port())
        };
        let chosen_ref = if self.chosen.is_empty() {
            // Even with no book files picked, offer reading places/shelf/saved items for all books.
            let empty = BTreeSet::new();
            let mut p = self.prefs;
            p.book_files = false;
            let input = build_snapshot(app, ctx, &mut self.revisions, Some(&empty), p, None);
            return self.launch_pairing(address, &identity, persistent_port, input, ctx);
        } else {
            &self.chosen
        };
        let input = build_snapshot(
            app,
            ctx,
            &mut self.revisions,
            Some(chosen_ref),
            self.prefs,
            None,
        );
        self.launch_pairing(address, &identity, persistent_port, input, ctx)
    }

    fn launch_pairing(
        &mut self,
        address: Ipv4Addr,
        identity: &DesktopIdentity,
        persistent_port: u16,
        input: SessionInput,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.offered = input.offers.iter().map(|book| book.offer.clone()).collect();
        self.offered_settings = input.settings.clone();
        self.offered_sessions_count = input.sessions.len();
        self.revisions.save()?;
        self.pending_peer = None;
        self.paired_persistently = false;
        self.pairing = Some(Pairing::start(
            address,
            identity,
            persistent_port,
            self.remember_device,
            input.offers,
            input.settings,
            input.sessions,
            input.shelf,
            input.books_dir,
            ctx.clone(),
        )?);
        self.phase = Phase::Pairing;
        Ok(())
    }

    fn proposal(&mut self, proposal: Proposal) -> Review {
        let mut expected = BTreeMap::new();
        let mut comparison = BTreeMap::new();
        let mut upload = Vec::new();
        for offer in &proposal.upload {
            let local = self.shelf.iter().find(|book| book.id == offer.id);
            let place = self.revisions.get(&offer.id);
            expected.insert(offer.id.clone(), reading_stats::left_at(&offer.id));
            let file = offer.bytes.is_some() && local.is_none_or(|book| !book.path.is_file());
            let mut accept_place = false;
            if let Some(incoming) = &offer.place {
                let changes = lan::compare_places(place.as_ref(), incoming);
                let changes = if place.is_none() && expected[&offer.id].is_some() {
                    PlaceChange::Conflict
                } else {
                    changes
                };
                comparison.insert(offer.id.clone(), changes);
                accept_place = matches!(changes, PlaceChange::Apply | PlaceChange::Same)
                    && (local.is_some() || file);
            }
            upload.push(Choice {
                id: offer.id.clone(),
                file,
                place: accept_place,
                options: false,
                shelf: offer.shelf.is_some() && (local.is_some() || file),
                saved_items: offer.saved_items.as_ref().is_some_and(|i| !i.is_empty()),
            });
        }
        let upload_settings = SettingsChoice {
            direction: proposal.upload_settings.direction.is_some()
                && !proposal.download_settings.direction,
            typography: proposal.upload_settings.typography.is_some()
                && !proposal.download_settings.typography,
            theme: false,
            dict_order: proposal.upload_settings.dictionaries.is_some()
                && !proposal.download_settings.dict_order,
            dict_enabled: false,
            vocabulary: proposal.upload_settings.vocabulary.is_some(),
            tracker: proposal.upload_settings.tracker.is_some()
                && !proposal.download_settings.tracker,
            custom_columns: proposal.upload_settings.custom_columns.is_some(),
            skip_hapax: proposal.upload_settings.skip_hapax.is_some()
                && !proposal.download_settings.skip_hapax,
        };
        let selected = TransferPlan {
            download: proposal.download.clone(),
            upload,
            download_settings: proposal.download_settings,
            upload_settings,
            download_sessions: proposal.download_sessions,
            upload_sessions: !proposal.upload_sessions.is_empty(),
        };
        let has_conflict = comparison.values().any(|&c| c == PlaceChange::Conflict);
        self.show_review_details = has_conflict;
        Review {
            proposal,
            selected,
            expected,
            comparison,
        }
    }

    fn poll(&mut self, app: &mut App, ctx: &egui::Context) {
        let events: Vec<_> = match &self.pairing {
            Some(session) => session.events.try_iter().collect(),
            None => return,
        };
        for event in events {
            match event {
                Event::Connected => self.phase = Phase::Connected,
                Event::Paired(peer) => {
                    self.pending_peer = Some(peer);
                }
                Event::Review { proposal, offered } => {
                    self.offered = offered;
                    self.phase = Phase::Review(Box::new(self.proposal(*proposal)));
                }
                Event::Applying(applied) => {
                    let Phase::Transfer(review) = std::mem::replace(&mut self.phase, Phase::Draft)
                    else {
                        continue;
                    };
                    let phone = applied.phone.clone();
                    let desktop = apply_transfer(
                        app,
                        ctx,
                        &mut self.revisions,
                        *applied,
                        &self.offered,
                        &review.proposal.upload,
                        &review.expected,
                    );
                    if let Some(peer) = self.pending_peer.take()
                        && let Some(mgr) = app.android_lan_manager.as_mut()
                    {
                        let mut auto_prefs = self.prefs;
                        auto_prefs.book_files = false;
                        mgr.register_paired(peer, auto_prefs, ctx);
                        self.paired_persistently = true;
                    }
                    if let Some(session) = &self.pairing {
                        let _ = session.applied.send(desktop.clone());
                    }
                    self.phase = Phase::Applying(desktop, phone);
                }
                Event::Done => {
                    let state = std::mem::replace(&mut self.phase, Phase::Draft);
                    if let Phase::Applying(desktop, phone) = state {
                        self.phase = Phase::Done(desktop, phone);
                    }
                    self.pairing = None;
                }
                Event::Error(error) => {
                    self.phase = Phase::Error(error);
                    self.pairing = None;
                }
            }
        }
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        self.poll(app, ctx);
        let mut close = false;
        let mut pair = false;
        let mut reset = false;
        let mut approve = false;
        let response = egui::Modal::new(egui::Id::unique("android-lan")).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.horizontal(|ui| {
                ui.heading("Sync with Android");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(6.0);
            match &mut self.phase {
                Phase::Draft => {
                    if self.interfaces.is_empty() {
                        ui.label("Connect this computer to your local network to pair.");
                        if ui.button("Refresh network interfaces").clicked() {
                            self.interfaces = transport::addresses();
                            self.address = self.interfaces.first().map(|(_, ip)| *ip);
                        }
                    } else if self.interfaces.len() > 1 {
                        ui.horizontal(|ui| {
                            ui.weak("Network:");
                            egui::ComboBox::from_id_salt("network")
                                .selected_text(
                                    self.address
                                        .map_or("Choose an interface".to_owned(), |ip| ip.to_string()),
                                )
                                .show_ui(ui, |ui| {
                                    for (name, ip) in &self.interfaces {
                                        ui.selectable_value(
                                            &mut self.address,
                                            Some(*ip),
                                            format!("{name} · {ip}"),
                                        );
                                    }
                                });
                        });
                    }
                    ui.group(|ui| {
                        ui.strong("Ready to pair");
                        ui.weak(
                            "Syncs reading positions, sessions, saved items, vocabulary, reading goals and layout settings. Active theme stays local by default.",
                        );
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut self.remember_device,
                            "Remember this phone for automatic LAN sync when both apps are open",
                        );
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let book_label = if self.chosen.is_empty() {
                            "Send book files (optional) ▸".to_owned()
                        } else {
                            format!(
                                "Send book files ({} selected) {}",
                                self.chosen.len(),
                                if self.show_books { "▾" } else { "▸" }
                            )
                        };
                        if ui.button(book_label).clicked() {
                            self.show_books = !self.show_books;
                        }
                        let cat_label = if self.show_categories {
                            "Categories ▾"
                        } else {
                            "Categories ▸"
                        };
                        if ui.button(cat_label).clicked() {
                            self.show_categories = !self.show_categories;
                        }
                    });

                    if self.show_books {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search)
                                        .hint_text("Search library…")
                                        .desired_width(240.0),
                                );
                                if ui.button("All").clicked() {
                                    for b in &self.shelf {
                                        self.chosen.insert(b.id.clone());
                                    }
                                }
                                if ui.button("None").clicked() {
                                    self.chosen.clear();
                                }
                            });
                            let query = self.search.trim().to_lowercase();
                            egui::ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
                                for book in self.shelf.iter().filter(|b| {
                                    query.is_empty() || b.title.to_lowercase().contains(&query)
                                }) {
                                    let mut checked = self.chosen.contains(&book.id);
                                    if ui.checkbox(&mut checked, &book.title).changed() {
                                        if checked {
                                            self.chosen.insert(book.id.clone());
                                        } else {
                                            self.chosen.remove(&book.id);
                                        }
                                    }
                                }
                            });
                        });
                    }

                    if self.show_categories {
                        ui.group(|ui| {
                            peer_prefs_chips_ui(ui, &mut self.prefs);
                        });
                    }

                    ui.add_space(8.0);
                    let valid = self.address.is_some() && self.chosen.len() <= lan::MAX_BOOKS;
                    pair = ui
                        .add_enabled(valid, egui::Button::new("Show pairing QR code"))
                        .clicked();
                }
                Phase::Pairing => {
                    let session = self.pairing.as_ref().expect("pairing state has a session");
                    ui.label("Open Sync on your phone and scan this QR code.");
                    ui.vertical_centered(|ui| draw_qr(ui, &session.qr));
                    ui.horizontal(|ui| {
                        let left = session
                            .expires
                            .saturating_duration_since(Instant::now())
                            .as_secs();
                        ui.weak(format!("Expires in {left}s"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Copy pairing code").clicked() {
                                ctx.copy_text(session.code.clone());
                            }
                        });
                    });
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
                Phase::Connected => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Phone connected. Choose what to sync on your phone…");
                    });
                }
                Phase::Review(review) => {
                    let send_files = review.selected.download.iter().filter(|c| c.file).count();
                    let send_places = review.selected.download.iter().filter(|c| c.place).count();
                    let recv_files = review.selected.upload.iter().filter(|c| c.file).count();
                    let recv_places = review.selected.upload.iter().filter(|c| c.place).count();
                    let conflicts = review
                        .comparison
                        .values()
                        .filter(|&&c| c == PlaceChange::Conflict)
                        .count();

                    ui.group(|ui| {
                        ui.strong("Sync summary");
                        ui.label(format!(
                            "To phone: {send_files} book files · {send_places} positions · {} settings groups{}",
                            review.selected.download_settings.count(),
                            if review.selected.download_sessions {
                                format!(" · {} sessions", self.offered_sessions_count)
                            } else {
                                String::new()
                            }
                        ));
                        ui.label(format!(
                            "From phone: {recv_files} book files · {recv_places} positions · {} settings groups{}",
                            review.selected.upload_settings.count(),
                            if review.selected.upload_sessions {
                                format!(" · {} sessions", review.proposal.upload_sessions.len())
                            } else {
                                String::new()
                            }
                        ));
                        if conflicts > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{conflicts} reading position conflict(s) — choose which chapter to keep below."
                                ))
                                .color(crate::palette::warn()),
                            );
                        }
                    });

                    ui.add_space(4.0);
                    let detail_btn = if self.show_review_details {
                        "Hide details ▾"
                    } else {
                        "Customize details ▸"
                    };
                    if ui.button(detail_btn).clicked() {
                        self.show_review_details = !self.show_review_details;
                    }

                    if self.show_review_details {
                        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                            if !review.selected.download.is_empty() {
                                ui.strong("Send to phone");
                                for (pick, requested) in review
                                    .selected
                                    .download
                                    .iter_mut()
                                    .zip(&review.proposal.download)
                                {
                                    let Some(book) = self.offered.iter().find(|b| b.id == pick.id)
                                    else {
                                        continue;
                                    };
                                    choice_row(ui, &book.title, pick, requested, None);
                                }
                            }
                            if review.proposal.download_settings.any() {
                                ui.strong("Send settings");
                                settings_row(
                                    ui,
                                    &mut review.selected.download_settings,
                                    review.proposal.download_settings,
                                    &self.offered_settings,
                                );
                            }
                            if review.proposal.download_sessions && self.offered_sessions_count > 0 {
                                ui.checkbox(
                                    &mut review.selected.download_sessions,
                                    format!("Send reading sessions ({})", self.offered_sessions_count),
                                );
                            }
                            if !review.selected.upload.is_empty() {
                                ui.strong("Receive from phone");
                                for (pick, book) in review
                                    .selected
                                    .upload
                                    .iter_mut()
                                    .zip(&review.proposal.upload)
                                {
                                    let comparison = review.comparison.get(&book.id).copied();
                                    let description = match comparison {
                                        Some(PlaceChange::Conflict) => {
                                            book.place.as_ref().map(|place| {
                                                let current = review.expected[&book.id]
                                                    .map_or(0, |p| p.spine + 1);
                                                format!(
                                                    "Conflict: Desktop Ch. {current}, Phone Ch. {}.",
                                                    place.locator.spine + 1
                                                )
                                            })
                                        }
                                        Some(PlaceChange::Older) => {
                                            Some("Desktop already has a newer position.".into())
                                        }
                                        _ => book
                                            .place
                                            .as_ref()
                                            .and_then(|place| place.passage.as_ref())
                                            .filter(|passage| !passage.excerpt.is_empty())
                                            .map(|passage| {
                                                format!("{} · {}", passage.chapter, passage.excerpt)
                                            }),
                                    };
                                    let installed = self.shelf.iter().any(|local| {
                                        local.id == book.id && local.path.is_file()
                                    });
                                    let can_place = book.place.is_some()
                                        && comparison != Some(PlaceChange::Older)
                                        && (book.bytes.is_some() || installed);
                                    let available = Choice {
                                        id: book.id.clone(),
                                        file: book.bytes.is_some() && !installed,
                                        place: can_place,
                                        options: book.options.is_some()
                                            && (installed || book.bytes.is_some()),
                                        shelf: book.shelf.is_some()
                                            && (installed || book.bytes.is_some()),
                                        saved_items: book
                                            .saved_items
                                            .as_ref()
                                            .is_some_and(|i| !i.is_empty()),
                                    };
                                    choice_row(
                                        ui,
                                        &book.title,
                                        pick,
                                        &available,
                                        description.as_deref(),
                                    );
                                    pick.place &= installed || pick.file;
                                    pick.options &= installed || pick.file;
                                    pick.shelf &= installed || pick.file;
                                }
                            }
                            if review.proposal.upload_settings.any() {
                                ui.strong("Receive settings");
                                let available = SettingsChoice {
                                    direction: review.proposal.upload_settings.direction.is_some()
                                        && !review.selected.download_settings.direction,
                                    typography: review.proposal.upload_settings.typography.is_some()
                                        && !review.selected.download_settings.typography,
                                    theme: review.proposal.upload_settings.theme.is_some()
                                        && !review.selected.download_settings.theme,
                                    dict_order: review
                                        .proposal
                                        .upload_settings
                                        .dictionaries
                                        .is_some()
                                        && !review.selected.download_settings.dict_order,
                                    dict_enabled: review
                                        .proposal
                                        .upload_settings
                                        .dictionaries
                                        .is_some()
                                        && !review.selected.download_settings.dict_enabled,
                                    vocabulary: review.proposal.upload_settings.vocabulary.is_some(),
                                    tracker: review.proposal.upload_settings.tracker.is_some()
                                        && !review.selected.download_settings.tracker,
                                    custom_columns: review
                                        .proposal
                                        .upload_settings
                                        .custom_columns
                                        .is_some(),
                                    skip_hapax: review.proposal.upload_settings.skip_hapax.is_some()
                                        && !review.selected.download_settings.skip_hapax,
                                };
                                review.selected.upload_settings.direction &= available.direction;
                                review.selected.upload_settings.typography &= available.typography;
                                review.selected.upload_settings.theme &= available.theme;
                                review.selected.upload_settings.dict_order &= available.dict_order;
                                review.selected.upload_settings.dict_enabled &=
                                    available.dict_enabled;
                                review.selected.upload_settings.vocabulary &= available.vocabulary;
                                review.selected.upload_settings.tracker &= available.tracker;
                                review.selected.upload_settings.custom_columns &=
                                    available.custom_columns;
                                review.selected.upload_settings.skip_hapax &= available.skip_hapax;
                                settings_row(
                                    ui,
                                    &mut review.selected.upload_settings,
                                    available,
                                    &review.proposal.upload_settings,
                                );
                            }
                            if !review.proposal.upload_sessions.is_empty() {
                                ui.checkbox(
                                    &mut review.selected.upload_sessions,
                                    format!(
                                        "Receive reading sessions ({})",
                                        review.proposal.upload_sessions.len()
                                    ),
                                );
                            }
                        });
                    }

                    ui.add_space(6.0);
                    let enabled = review
                        .selected
                        .download
                        .iter()
                        .chain(&review.selected.upload)
                        .any(Choice::selected)
                        || review.selected.download_settings.any()
                        || review.selected.upload_settings.any()
                        || review.selected.download_sessions
                        || review.selected.upload_sessions;
                    approve = ui
                        .add_enabled(enabled, egui::Button::new("Confirm & sync"))
                        .clicked();
                }
                Phase::Transfer(_) | Phase::Applying(_, _) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Syncing books, positions and settings…");
                    });
                }
                Phase::Done(desktop, phone) => {
                    ui.label(
                        RichText::new("✓ Sync finished")
                            .strong()
                            .color(crate::palette::good()),
                    );
                    if self.paired_persistently {
                        ui.weak("Device remembered — future changes will sync automatically when both apps are open on Wi-Fi.");
                    }
                    ui.add_space(4.0);
                    ui.group(|ui| {
                        let files = desktop.stored.len() + phone.stored.len();
                        let places = desktop.places.len() + phone.places.len();
                        let saved = desktop.saved_items.len() + phone.saved_items.len();
                        let settings = desktop.settings.count() + phone.settings.count();
                        let sessions = desktop.sessions + phone.sessions;
                        ui.label(format!(
                            "{files} book files · {places} positions · {saved} saved-item books · {settings} settings groups · {sessions} sessions"
                        ));
                    });
                    for error in desktop.errors.iter().chain(&phone.errors) {
                        ui.label(RichText::new(error).color(crate::palette::warn()));
                    }
                    ui.add_space(4.0);
                    reset = ui.button("Pair another phone").clicked();
                }
                Phase::Error(error) => {
                    ui.label(RichText::new(error.as_str()).color(crate::palette::warn()));
                    reset = ui.button("Back").clicked();
                }
            }
        });
        if close || response.should_close() {
            return false;
        }
        if pair && let Err(error) = self.start(app, ctx) {
            self.phase = Phase::Error(error);
        }
        if reset {
            self.phase = Phase::Draft;
            self.pairing = None;
        }
        if approve && let Phase::Review(review) = std::mem::replace(&mut self.phase, Phase::Draft) {
            let mut plan = review.selected.clone();
            plan.download.retain(Choice::selected);
            plan.upload.retain(Choice::selected);
            if self
                .pairing
                .as_ref()
                .is_some_and(|session| session.review.send(plan).is_ok())
            {
                self.phase = Phase::Transfer(review);
            } else {
                self.phase = Phase::Error("The phone disconnected before confirmation.".into());
            }
        }
        true
    }
}

fn choice_row(
    ui: &mut egui::Ui,
    title: &str,
    choice: &mut Choice,
    available: &Choice,
    detail: Option<&str>,
) {
    ui.group(|ui| {
        ui.label(title);
        if let Some(detail) = detail {
            ui.weak(detail);
        }
        ui.horizontal_wrapped(|ui| {
            if available.file {
                ui.checkbox(&mut choice.file, "File");
            }
            if available.shelf {
                ui.checkbox(&mut choice.shelf, "Shelf");
            }
            if available.place {
                ui.checkbox(&mut choice.place, "Position");
            }
            if available.options {
                ui.checkbox(&mut choice.options, "Options");
            }
            if available.saved_items {
                ui.checkbox(&mut choice.saved_items, "Saved items");
            }
        });
    });
}

pub(crate) fn export_custom_columns_sync(cols: &Columns) -> Option<CustomColumnsSync> {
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
                Value::Text(t) => t.clone(),
                Value::Number(n) => format!("{n}"),
                Value::Yes(b) => b.to_string(),
                Value::Stars(n) => n.to_string(),
                Value::Date(days) => {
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

pub(crate) fn merge_custom_columns_sync(cols: &mut Columns, incoming: &CustomColumnsSync) -> bool {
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
                FieldType::Text => Some(Value::Text(raw_val.clone())),
                FieldType::Number => raw_val.trim().parse::<f64>().ok().map(Value::Number),
                FieldType::YesNo => match raw_val.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" => Some(Value::Yes(true)),
                    "false" | "0" | "no" => Some(Value::Yes(false)),
                    _ => None,
                },
                FieldType::Rating => raw_val
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|&n| (1..=5).contains(&n))
                    .map(Value::Stars),
                FieldType::Date => parse_iso_date_days(raw_val.trim()).map(Value::Date),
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
                    // Strictly newer phone edit wins; on tie (including untimestamped 0 == 0),
                    // desktop wins so both peers converge identically instead of swapping values.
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

pub(crate) fn export_dictionary_config() -> Option<DictionaryConfig> {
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

pub(crate) fn apply_dictionary_config(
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

fn settings_row(
    ui: &mut egui::Ui,
    choice: &mut SettingsChoice,
    available: SettingsChoice,
    settings: &PortableSettings,
) {
    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            if available.direction && settings.direction.is_some() {
                ui.checkbox(&mut choice.direction, "Direction");
            }
            if available.typography && settings.typography.is_some() {
                ui.checkbox(&mut choice.typography, "Typography");
            }
            if available.theme && settings.theme.is_some() {
                ui.checkbox(&mut choice.theme, "Theme");
            }
            if settings.dictionaries.is_some() {
                if available.dict_order {
                    ui.checkbox(&mut choice.dict_order, "Dict order");
                }
                if available.dict_enabled {
                    ui.checkbox(&mut choice.dict_enabled, "Dict enabled");
                }
            }
            if available.vocabulary && settings.vocabulary.is_some() {
                ui.checkbox(&mut choice.vocabulary, "Vocabulary");
            }
            if available.tracker && settings.tracker.is_some() {
                ui.checkbox(&mut choice.tracker, "Goals & speed");
            }
            if available.custom_columns && settings.custom_columns.is_some() {
                ui.checkbox(&mut choice.custom_columns, "Custom columns");
            }
            if available.skip_hapax && settings.skip_hapax.is_some() {
                ui.checkbox(&mut choice.skip_hapax, "Skip once-words");
            }
        });
    });
}

pub(crate) fn export_vocabulary_config(
    known: &hanstat::known::Settings,
) -> Option<lan::VocabularyConfig> {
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

pub(crate) fn merge_vocabulary_config(
    known: &mut hanstat::known::Settings,
    incoming: &lan::VocabularyConfig,
) {
    fn union_u8(dst: &mut Vec<u8>, src: &[u8]) {
        for &v in src {
            if !dst.contains(&v) {
                dst.push(v);
            }
        }
        dst.sort_unstable();
    }
    fn union_str(dst: &mut Vec<String>, src: &[String]) {
        let mut seen: std::collections::HashSet<String> = dst.iter().cloned().collect();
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
        let added: std::collections::HashMap<&str, usize> = known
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

fn draw_qr(ui: &mut egui::Ui, qr: &qrcodegen::QrCode) {
    let pixels = (qr.size() + 8) as f32;
    let scale = (280.0 / pixels).floor().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(pixels * scale), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
    for row in 0..qr.size() {
        for col in 0..qr.size() {
            if qr.get_module(col, row) {
                let top =
                    rect.min + pos2((col + 4) as f32 * scale, (row + 4) as f32 * scale).to_vec2();
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(top, Vec2::splat(scale)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_merge_takes_read_books_and_taken_back() {
        let mut known = hanstat::known::Settings::default();
        known.read.push(hanstat::known::ReadBook {
            id: "ab".repeat(32),
            title: "雾渡".into(),
            read: 100,
            percent: 90,
            min_count: 10,
            words: vec!["渡船".into()],
            added: 7,
            started: Some(20_000),
            ..Default::default()
        });
        let incoming = lan::VocabularyConfig {
            read_books: vec![
                lan::ReadBookSync {
                    id: "ab".repeat(32),
                    title: "雾渡".into(),
                    read: 200,
                    percent: 80,
                    min_count: 10,
                    words: vec!["渡船".into(), "河堤".into()],
                    ..Default::default()
                },
                lan::ReadBookSync {
                    id: "cd".repeat(32),
                    korean: true,
                    title: "t".into(),
                    read: 50,
                    words: vec!["사람".into()],
                    ..Default::default()
                },
            ],
            taken_back_zh: vec!["河堤".into()],
            ..Default::default()
        };
        merge_vocabulary_config(&mut known, &incoming);
        assert_eq!(known.read.len(), 2);
        let first = &known.read[0];
        assert_eq!((first.read, first.percent, first.words.len()), (200, 80, 2));
        assert_eq!((first.started, first.added), (Some(20_000), 7));
        assert!(known.read[1].korean);
        assert_eq!(known.taken_back, ["河堤"]);
        let again = known.clone();
        merge_vocabulary_config(&mut known, &incoming);
        assert_eq!(known, again);
        let out = export_vocabulary_config(&known).unwrap();
        assert_eq!(out.read_books.len(), 2);
        assert_eq!(out.taken_back_zh, ["河堤"]);
    }

    #[test]
    fn custom_columns_merge_uses_timestamps_and_desktop_tiebreak() {
        let book_a = "aa".repeat(32);
        let book_b = "bb".repeat(32);
        let book_c = "cc".repeat(32);
        let mut cols = Columns::default();
        let fid = cols.add_field("Rating", FieldType::Rating);
        cols.set_value_at(&book_a, fid, Some(Value::Stars(5)), 2_000);
        cols.set_value_at(&book_b, fid, Some(Value::Stars(4)), 1_000);
        // Untimestamped legacy cell on desktop.
        cols.set_value_at(&book_c, fid, Some(Value::Stars(3)), 0);

        let incoming = CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "phone-col".into(),
                name: "Rating".into(),
                kind: "rating".into(),
            }],
            values: BTreeMap::from([
                // Stale phone value (older timestamp) must NOT overwrite desktop.
                (
                    book_a.clone(),
                    BTreeMap::from([("phone-col".into(), "2".into())]),
                ),
                // Newer phone edit MUST overwrite desktop and preserve phone timestamp.
                (
                    book_b.clone(),
                    BTreeMap::from([("phone-col".into(), "5".into())]),
                ),
                // Tied untimestamped conflict (0 == 0): desktop wins to prevent swapping.
                (
                    book_c.clone(),
                    BTreeMap::from([("phone-col".into(), "1".into())]),
                ),
            ]),
            updated: BTreeMap::from([
                (
                    book_a.clone(),
                    BTreeMap::from([("phone-col".into(), 1_000)]),
                ),
                (
                    book_b.clone(),
                    BTreeMap::from([("phone-col".into(), 3_000)]),
                ),
            ]),
        };

        assert!(merge_custom_columns_sync(&mut cols, &incoming));
        assert_eq!(cols.value(&book_a, fid), Some(&Value::Stars(5)));
        assert_eq!(cols.value_updated_at(&book_a, fid), 2_000);
        assert_eq!(cols.value(&book_b, fid), Some(&Value::Stars(5)));
        assert_eq!(cols.value_updated_at(&book_b, fid), 3_000);
        assert_eq!(cols.value(&book_c, fid), Some(&Value::Stars(3)));
        assert_eq!(cols.value_updated_at(&book_c, fid), 0);

        // Replaying the same batch is a no-op, and export carries timestamps forward.
        assert!(!merge_custom_columns_sync(&mut cols, &incoming));
        let exported = export_custom_columns_sync(&cols).unwrap();
        assert_eq!(exported.updated[&book_a][&fid.to_string()], 2_000);
        assert_eq!(exported.updated[&book_b][&fid.to_string()], 3_000);
        assert!(!exported.updated.contains_key(&book_c));
    }
}

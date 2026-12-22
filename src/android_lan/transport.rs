use super::mdns;
use super::pake;
use super::peers::{self, DesktopIdentity};
use hanstat_reading_core::lan::{
    self, BookOptions, Hello, Manifest, Offer, PairingGrant, PakeConfirm, PakeServerHello,
    PakeVerify, Passage, Place, PortableSettings, Proposal, Receipt, SavedItem, SettingsChoice,
    ShelfMeta, SyncSession, SyncTombstones, TransferPlan,
};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

const QR_LIFETIME: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(90);
const REVIEW_TIMEOUT: Duration = Duration::from_secs(240);

#[derive(Clone)]
pub struct LocalOffer {
    pub offer: Offer,
    pub path: PathBuf,
    /// Relative audio path (`native/0.mp3`, `<16hex>.opus`, etc.) -> source file on disk.
    pub audio_paths: BTreeMap<String, PathBuf>,
}

#[derive(Clone)]
pub struct LocalAssetOffer {
    pub offer: lan::AssetOffer,
    pub path: PathBuf,
}

pub struct AppliedTransfer {
    pub plan: TransferPlan,
    pub files: Vec<crate::books::Imported>,
    pub phone: Receipt,
    pub errors: Vec<String>,
    pub positions: BTreeMap<String, usize>,
    pub options: BTreeMap<String, BookOptions>,
    pub shelf: BTreeMap<String, ShelfMeta>,
    pub saved_items: BTreeMap<String, Vec<SavedItem>>,
    pub settings: PortableSettings,
    pub sessions: Vec<SyncSession>,
    pub tombstones: SyncTombstones,
    pub audio_files_stored: u32,
    pub assets_stored: u32,
}

pub struct PendingPeer {
    pub id: String,
    pub name: String,
    pub secret: String,
    pub addr: String,
}

pub enum Event {
    Connected,
    Paired(PendingPeer),
    Review {
        proposal: Box<Proposal>,
        offered: Vec<Offer>,
    },
    Applying(Box<AppliedTransfer>),
    Done,
    Error(String),
}

pub struct SessionInput {
    pub offers: Vec<LocalOffer>,
    pub settings: PortableSettings,
    pub sessions: Vec<SyncSession>,
    pub tombstones: SyncTombstones,
    pub shelf: BTreeMap<String, PathBuf>,
    pub books_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub assets: Vec<LocalAssetOffer>,
    pub assets_dir: PathBuf,
    pub grant: Option<PairingGrant>,
}

pub struct Pairing {
    pub qr: QrCode,
    pub code: String,
    /// Canonical 3-word danmei pairing code (`word1-word2-word3`) for manual PAKE entry.
    pub word_code: String,
    pub port: u16,
    pub expires: Instant,
    pub events: mpsc::Receiver<Event>,
    pub review: mpsc::Sender<TransferPlan>,
    pub applied: mpsc::Sender<Receipt>,
    _mdns_pair: mdns::PairingAdvertiser,
    control: Arc<Control>,
}

#[derive(Default)]
struct Control {
    cancelled: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.control.cancelled.store(true, Ordering::Relaxed);
        if let Ok(guard) = self.control.socket.lock()
            && let Some(socket) = guard.as_ref()
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

pub fn addresses() -> Vec<(String, Ipv4Addr)> {
    let mut list: Vec<(String, Ipv4Addr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match interface.ip() {
            IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() => Some((interface.name, ip)),
            _ => None,
        })
        .collect();
    list.sort();
    list.dedup_by_key(|(_, ip)| *ip);
    list
}

impl Pairing {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        ip: Ipv4Addr,
        identity: &DesktopIdentity,
        persistent_port: u16,
        allow_persistent: bool,
        offers: Vec<LocalOffer>,
        settings: PortableSettings,
        sessions: Vec<SyncSession>,
        tombstones: SyncTombstones,
        shelf: BTreeMap<String, PathBuf>,
        books_dir: PathBuf,
        audio_dir: PathBuf,
        assets: Vec<LocalAssetOffer>,
        repaint: crate::Repaint,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((ip, lan::DEFAULT_PAIRING_PORT))
            .or_else(|_| TcpListener::bind((ip, 0)))
            .map_err(|e| format!("Cannot listen on {ip}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let fingerprint = identity.fingerprint.clone();
        let tls = identity.tls_config()?;
        let desktop_id = identity.device_id.clone();
        let desktop_name = identity.device_name.clone();
        let token = peers::random_hex(32)?;
        let word_code = pake::random_danmei_code()?;
        let session_tag = peers::random_hex(4)?;
        let mdns_pair = mdns::PairingAdvertiser::start(
            ip,
            desktop_id.clone(),
            desktop_name.clone(),
            port,
            session_tag,
        );
        let expires = Instant::now() + QR_LIFETIME;
        let expires_unix = (SystemTime::now() + QR_LIFETIME)
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let code = format!(
            "yedu://pair?v={}&host={ip}&port={port}&cert={fingerprint}&token={token}&expires={expires_unix}",
            lan::PROTOCOL_VERSION,
        );
        let qr = QrCode::encode_text(&code, QrCodeEcc::Medium).map_err(|e| e.to_string())?;
        let control = Arc::new(Control::default());
        let (send, events) = mpsc::channel();
        let (review, approved) = mpsc::channel();
        let (applied, receive_applied) = mpsc::channel();
        let worker_control = Arc::clone(&control);
        let worker_word_code = word_code.clone();
        std::thread::Builder::new()
            .name("android-lan-sync".into())
            .spawn(move || {
                let report = |event| {
                    if send.send(event).is_ok() {
                        repaint();
                    }
                };
                let result = (|| {
                    let (mut stream, hello, peer_addr) = authenticate(
                        listener,
                        tls,
                        &token,
                        &worker_word_code,
                        &fingerprint,
                        expires,
                        &worker_control,
                    )?;
                    report(Event::Connected);
                    let grant = if allow_persistent
                        && hello.want_persistent
                        && let Some(device_id) = hello
                            .device_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| s.len() >= 8 && s.len() <= 64)
                    {
                        let secret = peers::random_hex(32).map_err(io::Error::other)?;
                        let name = hello
                            .device_name
                            .clone()
                            .unwrap_or_else(|| "Android device".to_owned());
                        report(Event::Paired(PendingPeer {
                            id: device_id.to_owned(),
                            name,
                            secret: secret.clone(),
                            addr: peer_addr,
                        }));
                        Some(PairingGrant {
                            desktop_id,
                            desktop_name,
                            cert_pin: fingerprint,
                            secret,
                            persistent_port,
                        })
                    } else {
                        None
                    };
                    exchange(
                        &mut stream,
                        SessionInput {
                            offers,
                            settings,
                            sessions,
                            tombstones,
                            shelf,
                            books_dir,
                            audio_dir,
                            assets,
                            assets_dir: crate::models::app_dir(),
                            grant,
                        },
                        approved,
                        receive_applied,
                        &report,
                    )
                })();
                if !worker_control.cancelled.load(Ordering::Relaxed) {
                    match result {
                        Ok(()) => report(Event::Done),
                        Err(error) => report(Event::Error(error.to_string())),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            qr,
            code,
            word_code,
            port,
            expires,
            events,
            review,
            applied,
            _mdns_pair: mdns_pair,
            control,
        })
    }
}

pub type Tls = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

fn authenticate(
    listener: TcpListener,
    config: Arc<rustls::ServerConfig>,
    token: &str,
    word_code: &str,
    cert_fingerprint: &str,
    expires: Instant,
    control: &Control,
) -> io::Result<(Tls, Hello, String)> {
    let mut pake_attempts: usize = 0;
    // Close the listening socket as soon as the first valid QR or word-code pairing succeeds.
    while Instant::now() < expires && !control.cancelled.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((socket, peer)) => {
                if !is_allowed_lan_ip(peer.ip()) {
                    continue;
                }
                // Winsock can inherit the listener's nonblocking mode.
                socket.set_nonblocking(false)?;
                socket.set_read_timeout(Some(CONNECT_TIMEOUT))?;
                socket.set_write_timeout(Some(CONNECT_TIMEOUT))?;
                // Use a single wall-clock deadline across the complete handshake, hello, and PAKE,
                // including a peer that trickles data within each individual read timeout.
                let cancellation = socket.try_clone()?;
                let shutdown = cancellation.try_clone()?;
                let finished = Arc::new(AtomicBool::new(false));
                let checked = finished.clone();
                let (finished_tx, finished_rx) = mpsc::channel::<()>();
                std::thread::spawn(move || {
                    if finished_rx.recv_timeout(CONNECT_TIMEOUT).is_err()
                        && !checked.load(Ordering::Acquire)
                    {
                        let _ = shutdown.shutdown(Shutdown::Both);
                    }
                });
                *control.socket.lock().unwrap() = Some(cancellation);
                let conn =
                    rustls::ServerConnection::new(config.clone()).map_err(io::Error::other)?;
                let mut stream = Tls::new(conn, socket);
                let mut authenticated = None;
                let mut too_many_pake = false;

                if let Ok(hello) = read_frame::<Hello>(&mut stream)
                    && hello.version == lan::PROTOCOL_VERSION
                    && Instant::now() < expires
                    && !control.cancelled.load(Ordering::Relaxed)
                {
                    if !hello.token.is_empty() {
                        if bool::from(token.as_bytes().ct_eq(hello.token.as_bytes())) {
                            authenticated = Some(hello);
                        }
                    } else if let Some(client_pub) = hello.pake_pub.as_deref()
                        && pake_attempts < lan::MAX_PAKE_ATTEMPTS
                    {
                        match pake::ServerHandshake::respond(
                            word_code,
                            cert_fingerprint,
                            client_pub,
                        ) {
                            Ok(hs) => {
                                if write_frame(
                                    &mut stream,
                                    &PakeServerHello {
                                        pake_pub: hs.server_pub_hex.clone(),
                                    },
                                )
                                .is_ok()
                                    && let Ok(confirm) = read_frame::<PakeConfirm>(&mut stream)
                                {
                                    if hs.verify_client_mac(&confirm.mac)
                                        && Instant::now() < expires
                                        && !control.cancelled.load(Ordering::Relaxed)
                                    {
                                        if write_frame(
                                            &mut stream,
                                            &PakeVerify {
                                                ok: true,
                                                mac: hs.server_mac,
                                                remaining: 0,
                                            },
                                        )
                                        .is_ok()
                                        {
                                            authenticated = Some(hello);
                                        }
                                    } else {
                                        pake_attempts += 1;
                                        let remaining = lan::MAX_PAKE_ATTEMPTS
                                            .saturating_sub(pake_attempts)
                                            as u8;
                                        let _ = write_frame(
                                            &mut stream,
                                            &PakeVerify {
                                                ok: false,
                                                mac: String::new(),
                                                remaining,
                                            },
                                        );
                                        stream.conn.send_close_notify();
                                        let _ = stream.flush();
                                        if pake_attempts >= lan::MAX_PAKE_ATTEMPTS {
                                            too_many_pake = true;
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                pake_attempts += 1;
                                if pake_attempts >= lan::MAX_PAKE_ATTEMPTS {
                                    too_many_pake = true;
                                }
                            }
                        }
                    }
                }

                finished.store(true, Ordering::Release);
                let _ = finished_tx.send(());
                if let Some(hello) = authenticated {
                    stream.sock.set_read_timeout(Some(REVIEW_TIMEOUT))?;
                    stream.sock.set_write_timeout(Some(TRANSFER_TIMEOUT))?;
                    return Ok((stream, hello, peer.ip().to_string()));
                }
                *control.socket.lock().unwrap() = None;
                if too_many_pake {
                    return Err(io::Error::other(
                        "Too many wrong pairing codes. Generate a new code and try again.",
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(
        "Pairing code expired. Show a new code and try again.",
    ))
}

pub fn exchange(
    stream: &mut Tls,
    input: SessionInput,
    approved: mpsc::Receiver<TransferPlan>,
    applied: mpsc::Receiver<Receipt>,
    report: &impl Fn(Event),
) -> io::Result<()> {
    let SessionInput {
        offers: local,
        settings: offered_settings,
        sessions: offered_sessions,
        tombstones: offered_tombstones,
        mut shelf,
        books_dir,
        audio_dir,
        assets: local_assets,
        assets_dir,
        grant,
    } = input;
    let books_dir = books_dir.as_path();
    let mut offers = Vec::with_capacity(local.len());
    for book in &local {
        let mut offer = book.offer.clone();
        if let Some(place) = &mut offer.place {
            let (_, passage) =
                read_position(&book.path, &offer.id, place, None).map_err(io::Error::other)?;
            place.passage = Some(passage);
        }
        offers.push(offer);
    }
    let asset_offers: Vec<lan::AssetOffer> = local_assets.iter().map(|a| a.offer.clone()).collect();
    lan::validate_offers(&offers)
        .map_err(|e| io::Error::other(format!("Local offer validation failed: {e}")))?;
    lan::validate_assets(&asset_offers)
        .map_err(|e| io::Error::other(format!("Local asset offer validation failed: {e}")))?;
    lan::validate_settings(&offered_settings)
        .map_err(|e| io::Error::other(format!("Local settings validation failed: {e}")))?;
    lan::validate_sessions(&offered_sessions)
        .map_err(|e| io::Error::other(format!("Local reading session validation failed: {e}")))?;
    lan::validate_tombstones(&offered_tombstones)
        .map_err(|e| io::Error::other(format!("Local sync tombstone validation failed: {e}")))?;
    write_frame(
        stream,
        &Manifest {
            offers: offers.clone(),
            settings: offered_settings.clone(),
            sessions: offered_sessions.clone(),
            persistent: grant,
            revoked: false,
            tombstones: offered_tombstones,
            assets: asset_offers.clone(),
        },
    )?;
    let mut proposal: Proposal = read_frame(stream)?;
    lan::validate_offers(&proposal.upload).map_err(io::Error::other)?;
    lan::select(&offers, &proposal.download).map_err(io::Error::other)?;
    lan::validate_assets(&proposal.upload_assets).map_err(io::Error::other)?;
    lan::select_assets(&asset_offers, &proposal.download_assets).map_err(io::Error::other)?;
    lan::validate_settings(&proposal.upload_settings).map_err(io::Error::other)?;
    // Phones up to 2026.12.22.00 ask for every category they sync when pairing,
    // offered or not. There is nothing to send for the others, so drop them.
    proposal.download_settings = proposal.download_settings.and(offered_settings.offered());
    lan::validate_sessions(&proposal.upload_sessions).map_err(io::Error::other)?;
    lan::validate_tombstones(&proposal.tombstones).map_err(io::Error::other)?;
    if proposal.download_sessions && offered_sessions.is_empty() {
        return Err(io::Error::other(
            "The peer requested reading sessions outside the offer.",
        ));
    }
    report(Event::Review {
        proposal: Box::new(proposal.clone()),
        offered: offers.clone(),
    });
    let plan = approved
        .recv_timeout(REVIEW_TIMEOUT)
        .map_err(|_| io::Error::other("Desktop approval expired."))?;
    let downloads = lan::select(&offers, &plan.download).map_err(io::Error::other)?;
    let uploads = lan::select(&proposal.upload, &plan.upload).map_err(io::Error::other)?;
    let download_assets =
        lan::select_assets(&asset_offers, &plan.download_assets).map_err(io::Error::other)?;
    let upload_assets = lan::select_assets(&proposal.upload_assets, &plan.upload_assets)
        .map_err(io::Error::other)?;
    if !plan.download_settings.within(proposal.download_settings) {
        return Err(io::Error::other(
            "Desktop confirmed settings outside the phone request.",
        ));
    }
    if (plan.download_sessions && !proposal.download_sessions)
        || (plan.upload_sessions && proposal.upload_sessions.is_empty())
    {
        return Err(io::Error::other(
            "Desktop confirmed reading sessions outside the phone request.",
        ));
    }
    lan::select_settings(&offered_settings, plan.download_settings).map_err(io::Error::other)?;
    lan::select_settings(&proposal.upload_settings, plan.upload_settings)
        .map_err(io::Error::other)?;
    let paths: BTreeMap<_, _> = local
        .iter()
        .map(|book| (book.offer.id.as_str(), book.path.as_path()))
        .collect();
    let audio_map: BTreeMap<_, _> = local
        .iter()
        .map(|book| (book.offer.id.as_str(), &book.audio_paths))
        .collect();

    // The chosen SHA-256 ID must still identify the local file at send time.
    // Keep open handles so replaced pathnames can't switch files during transfer.
    let mut outgoing: Vec<(File, u64)> = Vec::new();
    for (pick, offer) in plan.download.iter().zip(downloads) {
        if pick.file {
            outgoing.push(check_file(paths[offer.id.as_str()], offer)?);
        }
        if !pick.audio_files.is_empty() {
            let book_audio = audio_map.get(offer.id.as_str()).copied();
            for rel_path in &pick.audio_files {
                let expected_bytes = offer
                    .audio_files
                    .iter()
                    .find(|f| &f.path == rel_path)
                    .map(|f| f.bytes)
                    .ok_or_else(|| io::Error::other("Audio file not in offer."))?;
                let disk_path = book_audio.and_then(|m| m.get(rel_path)).ok_or_else(|| {
                    io::Error::other("Offered audio file is no longer available.")
                })?;
                let file = File::open(disk_path)?;
                if file.metadata()?.len() != expected_bytes {
                    return Err(io::Error::other(
                        "A selected local audio file changed. Start a new sync.",
                    ));
                }
                outgoing.push((file, expected_bytes));
            }
        }
    }
    let asset_paths: BTreeMap<String, &Path> = local_assets
        .iter()
        .map(|a| (a.offer.key(), a.path.as_path()))
        .collect();
    for asset in download_assets {
        let disk_path = asset_paths
            .get(&asset.key())
            .copied()
            .ok_or_else(|| io::Error::other("Offered binary asset is no longer available."))?;
        let file = File::open(disk_path)?;
        if file.metadata()?.len() != asset.bytes {
            return Err(io::Error::other(
                "A selected local asset changed. Start a new sync.",
            ));
        }
        outgoing.push((file, asset.bytes));
    }
    write_frame(stream, &plan)?;
    stream.sock.set_read_timeout(Some(TRANSFER_TIMEOUT))?;
    if plan.progress != 0 {
        if plan.progress & !proposal.progress != 0 {
            return Err(io::Error::other("Unselected progress transfer"));
        }
        crate::progress_history::flush();
        exchange_progress(stream, plan.progress, |v| {
            crate::progress_history::request(v).map_err(io::Error::other)
        })?;
    }
    for (mut file, bytes) in outgoing {
        copy_exact(&mut file, stream, bytes)?;
        stream.flush()?;
    }
    let phone: Receipt = read_frame(stream)?;
    validate_receipt(
        &phone,
        &plan.download,
        plan.download_settings,
        if plan.download_sessions {
            offered_sessions.len()
        } else {
            0
        },
    )?;

    let staging = tempfile::tempdir()?;
    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut positions = BTreeMap::new();
    let mut options = BTreeMap::new();
    let mut shelf_meta = BTreeMap::new();
    let mut saved_items = BTreeMap::new();
    let mut audio_files_stored: u32 = 0;
    for (pick, offer) in plan.upload.iter().zip(uploads) {
        if pick.file {
            let path = staging.path().join(&offer.id);
            std::fs::create_dir(&path)?;
            let output = path.join(safe_filename(offer));
            if let Some(book) = receive_book(stream, offer, &output, books_dir, &mut errors)? {
                shelf.insert(book.id.clone(), book.path.clone());
                files.push(book);
            }
        }
        for rel_path in &pick.audio_files {
            let expected_bytes = offer
                .audio_files
                .iter()
                .find(|f| &f.path == rel_path)
                .map(|f| f.bytes)
                .unwrap_or(0);
            match receive_audio_file(stream, &offer.id, rel_path, expected_bytes, &audio_dir) {
                Ok(true) => audio_files_stored = audio_files_stored.saturating_add(1),
                Ok(false) => {}
                Err(error) => errors.push(format!("{}: audio {rel_path}: {error}", offer.title)),
            }
        }
        let received_options = offer.options.filter(|_| pick.options);
        if let Some(book_options) = received_options {
            if shelf.contains_key(&offer.id) {
                options.insert(offer.id.clone(), book_options);
            } else {
                errors.push(format!(
                    "{}: Import the matching book before applying reading options.",
                    offer.title
                ));
            }
        }
        if let Some(meta) = offer.shelf.as_ref().filter(|_| pick.shelf) {
            if shelf.contains_key(&offer.id) {
                shelf_meta.insert(offer.id.clone(), meta.clone());
            } else {
                errors.push(format!(
                    "{}: Import the matching book before applying shelf metadata.",
                    offer.title
                ));
            }
        }
        if let Some(items) = offer.saved_items.as_ref().filter(|_| pick.saved_items) {
            saved_items.insert(offer.id.clone(), items.clone());
        }
        if let Some(place) = offer.place.as_ref().filter(|_| pick.place) {
            match shelf
                .get(&offer.id)
                .ok_or_else(|| "Import the matched book before syncing its position.".to_owned())
                .and_then(|path| {
                    read_position(path, &offer.id, place, received_options)
                        .map(|(offset, _)| offset)
                }) {
                Ok(offset) => {
                    positions.insert(offer.id.clone(), offset);
                }
                Err(error) => errors.push(format!("{}: {error}", offer.title)),
            }
        }
    }
    let mut assets_stored: u32 = 0;
    for asset in upload_assets {
        match receive_asset_file(stream, asset, &assets_dir) {
            Ok(true) => assets_stored = assets_stored.saturating_add(1),
            Ok(false) => {}
            Err(error) => errors.push(format!("Asset {}: {error}", asset.key())),
        }
    }
    let incoming_settings = PortableSettings {
        direction: plan
            .upload_settings
            .direction
            .then_some(proposal.upload_settings.direction)
            .flatten(),
        typography: plan
            .upload_settings
            .typography
            .then_some(proposal.upload_settings.typography)
            .flatten(),
        theme: plan
            .upload_settings
            .theme
            .then_some(proposal.upload_settings.theme)
            .flatten(),
        dictionaries: (plan.upload_settings.dict_order || plan.upload_settings.dict_enabled)
            .then_some(proposal.upload_settings.dictionaries)
            .flatten(),
        vocabulary: plan
            .upload_settings
            .vocabulary
            .then_some(proposal.upload_settings.vocabulary)
            .flatten(),
        tracker: plan
            .upload_settings
            .tracker
            .then_some(proposal.upload_settings.tracker)
            .flatten(),
        custom_columns: plan
            .upload_settings
            .custom_columns
            .then_some(proposal.upload_settings.custom_columns)
            .flatten(),
        skip_hapax: plan
            .upload_settings
            .skip_hapax
            .then_some(proposal.upload_settings.skip_hapax)
            .flatten(),
        lastingtales: plan
            .upload_settings
            .lastingtales
            .then_some(proposal.upload_settings.lastingtales)
            .flatten(),
        studied_languages: plan
            .upload_settings
            .studied_languages
            .then_some(proposal.upload_settings.studied_languages)
            .flatten(),
        form_factor: proposal.upload_settings.form_factor,
        layout_by_form: if plan.upload_settings.direction || plan.upload_settings.typography {
            proposal.upload_settings.layout_by_form
        } else {
            BTreeMap::new()
        },
        reading_plan: plan
            .upload_settings
            .reading_plan
            .then_some(proposal.upload_settings.reading_plan)
            .flatten(),
        analysis_overrides: plan
            .upload_settings
            .analysis_overrides
            .then_some(proposal.upload_settings.analysis_overrides)
            .flatten(),
        hidden_recent: plan
            .upload_settings
            .hidden_recent
            .then_some(proposal.upload_settings.hidden_recent)
            .flatten(),
        goal_history: plan
            .upload_settings
            .goal_history
            .then_some(proposal.upload_settings.goal_history)
            .flatten(),
        custom_themes: plan
            .upload_settings
            .custom_themes
            .then_some(proposal.upload_settings.custom_themes)
            .flatten(),
        catalogues: plan
            .upload_settings
            .catalogues
            .then_some(proposal.upload_settings.catalogues)
            .flatten(),
        anki_config: plan
            .upload_settings
            .anki_settings
            .then_some(proposal.upload_settings.anki_config)
            .flatten(),
        popup_settings: plan
            .upload_settings
            .popup_settings
            .then_some(proposal.upload_settings.popup_settings)
            .flatten(),
        reader_prefs: plan
            .upload_settings
            .reader_prefs
            .then_some(proposal.upload_settings.reader_prefs)
            .flatten(),
        reading_speeds: plan
            .upload_settings
            .reading_speeds
            .then_some(proposal.upload_settings.reading_speeds)
            .flatten(),
        saved_words: plan
            .upload_settings
            .saved_words
            .then_some(proposal.upload_settings.saved_words)
            .flatten(),
        mascot_sound: plan
            .upload_settings
            .mascot_sound
            .then_some(proposal.upload_settings.mascot_sound)
            .flatten(),
        column_layout: plan
            .upload_settings
            .column_layout
            .then_some(proposal.upload_settings.column_layout)
            .flatten(),
        shortcuts: plan
            .upload_settings
            .shortcuts
            .then_some(proposal.upload_settings.shortcuts)
            .flatten(),
        dict_manifest: plan
            .upload_settings
            .dict_manifest
            .then_some(proposal.upload_settings.dict_manifest)
            .flatten(),
        tts_prefs: plan
            .upload_settings
            .tts_prefs
            .then_some(proposal.upload_settings.tts_prefs)
            .flatten(),
        book_style_ratings: plan
            .upload_settings
            .book_style_ratings
            .then_some(proposal.upload_settings.book_style_ratings)
            .flatten(),
        user_dict_overrides: plan
            .upload_settings
            .user_dict_overrides
            .then_some(proposal.upload_settings.user_dict_overrides)
            .flatten(),
        app_appearance: plan
            .upload_settings
            .app_appearance
            .then_some(proposal.upload_settings.app_appearance)
            .flatten(),
        updated_at: proposal.upload_settings.updated_at,
    };
    let incoming_sessions = if plan.upload_sessions {
        proposal.upload_sessions
    } else {
        Vec::new()
    };
    report(Event::Applying(Box::new(AppliedTransfer {
        plan,
        files,
        phone,
        errors,
        positions,
        options,
        shelf: shelf_meta,
        saved_items,
        settings: incoming_settings,
        sessions: incoming_sessions,
        tombstones: proposal.tombstones,
        audio_files_stored,
        assets_stored,
    })));
    let desktop = applied
        .recv_timeout(REVIEW_TIMEOUT)
        .map_err(|_| io::Error::other("Desktop library update expired."))?;
    write_frame(stream, &desktop)?;
    stream.conn.send_close_notify();
    stream.flush()?;
    Ok(())
}

fn is_safe_bundle_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

/// Deterministic filename slug (`<16hex>.zip`) for a compiled dictionary bundle,
/// derived from the trimmed dictionary title so Desktop and Android match by title.
pub fn dict_bundle_slug(title: &str) -> String {
    use sha2::Digest as _;
    let sum = sha2::Sha256::digest(title.trim().as_bytes());
    let mut out = String::with_capacity(20);
    for b in &sum[..8] {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{b:02x}"));
    }
    out.push_str(".zip");
    out
}

/// Stream a compiled dictionary directory (`meta.json`, `gloss.bin`, …) into a
/// single `.zip` archive on disk without loading Yomitan JSONs into memory.
pub fn pack_dict_bundle_zip(dir: &Path, zip_path: &Path, max_bytes: u64) -> Result<u64, String> {
    if let Some(parent) = zip_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = zip_path.with_extension("zip.tmp");
    let res = (|| -> Result<u64, String> {
        let f = File::create(&tmp).map_err(|e| e.to_string())?;
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut total = 0u64;
        let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_safe_bundle_filename(fname) {
                continue;
            }
            let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
            total = total.saturating_add(sz);
            if total > max_bytes {
                return Err("Dictionary bundle exceeds transfer size limit".to_owned());
            }
            zw.start_file(fname, opts).map_err(|e| e.to_string())?;
            let mut src = File::open(&p).map_err(|e| e.to_string())?;
            io::copy(&mut src, &mut zw).map_err(|e| e.to_string())?;
        }
        let mut f = zw.finish().map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        drop(f);
        let zip_len = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len();
        if zip_len == 0 || zip_len > max_bytes {
            return Err("Dictionary bundle archive exceeds transfer size limit".to_owned());
        }
        if std::fs::rename(&tmp, zip_path).is_err() {
            std::fs::copy(&tmp, zip_path).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(zip_len)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Unpack a pre-compiled dictionary bundle `.zip` into `dict_root` if its format
/// version matches and no dictionary with the same title is already installed.
pub fn install_dict_bundle_zip(
    dict_root: &Path,
    zip_path: &Path,
    max_bytes: u64,
) -> Result<bool, String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let meta_bytes = {
        let mut mf = archive
            .by_name(crate::dict::format::META)
            .map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        mf.by_ref()
            .take(4 << 20)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        buf
    };
    let meta: crate::dict::format::Meta =
        serde_json::from_slice(&meta_bytes).map_err(|e| e.to_string())?;
    let clean_title = meta.title.trim();
    if meta.version != crate::dict::format::VERSION || clean_title.is_empty() {
        return Ok(false);
    }
    let title_lower = clean_title.to_lowercase();
    let already_installed = crate::dict::manage::list(dict_root)
        .into_iter()
        .any(|(_, m)| {
            m.is_some_and(|existing| existing.title.trim().to_lowercase() == title_lower)
        });
    if already_installed {
        return Ok(false);
    }
    std::fs::create_dir_all(dict_root).map_err(|e| e.to_string())?;
    let id = crate::dict::format::new_id();
    let tmp_dir = crate::dict::manage::tmp_dir(dict_root, &id);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let mut total_unpacked = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            continue;
        };
        if !is_safe_bundle_filename(&name) {
            continue;
        }
        let out_path = tmp_dir.join(&name);
        let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
        let mut limited = entry
            .by_ref()
            .take(max_bytes.saturating_sub(total_unpacked));
        let n = io::copy(&mut limited, &mut out_f).map_err(|e| e.to_string())?;
        total_unpacked = total_unpacked.saturating_add(n);
    }
    if let Err(e) = crate::dict::manage::swap(dict_root, &id)
        .and_then(|_| crate::dict::manage::add_to_manifest(dict_root, &id))
    {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(e);
    }
    Ok(true)
}

/// Replace `dest` with `tmp` safely on both Unix and Windows (where `std::fs::rename`
/// fails with `AlreadyExists` if `dest` already exists).
pub fn atomic_replace_file(tmp: &Path, dest: &Path) -> io::Result<()> {
    match std::fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            #[cfg(windows)]
            {
                if dest.exists() {
                    let _ = std::fs::remove_file(dest);
                    if std::fs::rename(tmp, dest).is_ok() {
                        return Ok(());
                    }
                }
            }
            Err(first_err)
        }
    }
}

fn receive_asset_file<R: Read>(
    stream: &mut R,
    asset: &lan::AssetOffer,
    assets_dir: &Path,
) -> io::Result<bool> {
    if !lan::is_valid_asset_offer(asset) {
        return Err(io::Error::other("Invalid LAN asset offer."));
    }
    if asset.kind == "dict_bundle" {
        let dict_root = assets_dir.join("dictionaries");
        std::fs::create_dir_all(&dict_root)?;
        let tmp_zip = dict_root.join(format!(".lan-dict-{}", asset.name));
        let copy_res = (|| -> io::Result<()> {
            let mut out = File::create(&tmp_zip)?;
            copy_exact(stream, &mut out, asset.bytes)?;
            out.flush()?;
            Ok(())
        })();
        if let Err(err) = copy_res {
            let _ = std::fs::remove_file(&tmp_zip);
            return Err(err);
        }
        let install_res = install_dict_bundle_zip(&dict_root, &tmp_zip, lan::MAX_LAN_ASSET_BYTES)
            .map_err(io::Error::other);
        let _ = std::fs::remove_file(&tmp_zip);
        return install_res;
    }
    let dest = match asset.kind.as_str() {
        "font" => assets_dir.join("fonts").join(&asset.name),
        "vn_bg" => assets_dir.join("vn-backgrounds").join(&asset.name),
        "goal_sound" => assets_dir.join("goal-sound.opus"),
        "voice" => assets_dir.join("voices").join(&asset.name),
        _ => {
            let mut sink = io::sink();
            copy_exact(stream, &mut sink, asset.bytes)?;
            return Ok(false);
        }
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("lan-tmp");
    let res = (|| -> io::Result<()> {
        let mut out = File::create(&tmp)?;
        copy_exact(stream, &mut out, asset.bytes)?;
        out.flush()?;
        drop(out);
        atomic_replace_file(&tmp, &dest)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return res.map(|_| false);
    }
    Ok(true)
}

pub fn read_position(
    path: &Path,
    id: &str,
    place: &Place,
    received: Option<BookOptions>,
) -> Result<(usize, Passage), String> {
    use hanstat_reading_core::{epub::Epub, tree};
    let locator = place.locator;
    let input = received
        .map(|options| hanstat::extract::InputOptions {
            encoding: options.encoding,
            language: options.language,
        })
        .unwrap_or_else(|| hanstat::settings::Settings::load().inputs_for(path, Some(id)));
    let epub = Epub::open_bounded(path, input.encoding, input.language)?;
    let chapter = epub
        .spine
        .get(locator.spine as usize)
        .ok_or("Reading position is outside this book.")?;
    let tree = tree::build(&epub, chapter, &mut tree::SheetCache::default());
    let offset = tree
        .text_offset_for_source(locator.source)
        .ok_or("Reading position is outside this chapter.")?;
    let passage = Passage {
        encoding: epub.text_encoding.map(str::to_owned),
        chapter: epub
            .toc
            .iter()
            .find(|entry| entry.spine == locator.spine as usize)
            .map_or_else(
                || format!("Chapter {}", locator.spine + 1),
                |entry| entry.label.chars().take(250).collect(),
            ),
        excerpt: tree.source_excerpt(locator.source).unwrap_or_default(),
    };
    if let Some(proof) = &place.passage
        && (proof.encoding != passage.encoding || proof.excerpt != passage.excerpt)
    {
        return Err("The phone and desktop decoded this passage differently. Match the book’s reading options.".into());
    }
    Ok((offset, passage))
}

fn check_file(path: &Path, offer: &Offer) -> io::Result<(File, u64)> {
    let bytes = offer
        .bytes
        .ok_or_else(|| io::Error::other("The file was not offered."))?;
    let mut file = File::open(path)?;
    if file.metadata()?.len() != bytes {
        return Err(io::Error::other(
            "A selected local book changed. Start a new sync.",
        ));
    }
    if hanstat::history::reader_id(&mut file)? != offer.id {
        return Err(io::Error::other(
            "A selected local book changed. Start a new sync.",
        ));
    }
    file.rewind()?;
    Ok((file, bytes))
}

fn receive_audio_file(
    stream: &mut Tls,
    book_id: &str,
    rel_path: &str,
    bytes: u64,
    audio_dir: &Path,
) -> io::Result<bool> {
    if !lan::is_book_id(book_id) || !lan::is_valid_audio_rel_path(rel_path) {
        let mut sink = io::sink();
        copy_exact(stream, &mut sink, bytes)?;
        return Err(io::Error::other("Invalid audio file path."));
    }
    let target = audio_dir.join(book_id).join(rel_path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = target.with_extension("lan.tmp");
    let mut file = File::create(&tmp)?;
    copy_exact(stream, &mut file, bytes)?;
    drop(file);
    if std::fs::rename(&tmp, &target).is_err() {
        std::fs::copy(&tmp, &target)?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(true)
}

fn receive_book(
    stream: &mut Tls,
    offer: &Offer,
    output: &Path,
    books_dir: &Path,
    errors: &mut Vec<String>,
) -> io::Result<Option<crate::books::Imported>> {
    let mut file = File::create(output)?;
    copy_exact(stream, &mut file, offer.bytes.unwrap_or(0))?;
    drop(file);
    let validation = hanstat_reading_core::epub::Epub::open_bounded(
        output,
        Default::default(),
        Default::default(),
    );
    if let Err(error) = validation {
        errors.push(format!("{}: {error}", offer.title));
        return Ok(None);
    }
    match crate::books::import(books_dir, output, Some(&offer.id)) {
        Ok(book) => Ok(Some(book)),
        Err(error) => {
            errors.push(format!("{}: {error}", offer.title));
            Ok(None)
        }
    }
}

fn safe_filename(offer: &Offer) -> String {
    let stem = offer
        .filename
        .rsplit_once('.')
        .map_or(offer.filename.as_str(), |(stem, _)| stem);
    let cleaned: String = stem
        .chars()
        .take(75)
        .map(|c| {
            if matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | '.') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = cleaned.trim();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM", "LPT"];
    let upper = name.to_ascii_uppercase();
    let is_reserved = reserved[..4].contains(&upper.as_str())
        || reserved[4..].iter().any(|prefix| {
            upper
                .strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        });
    let name = if name.is_empty() || is_reserved {
        "Book"
    } else {
        name
    };
    format!("{name}.{}", offer.format.extension())
}

fn validate_receipt(
    receipt: &Receipt,
    agreed: &[lan::Choice],
    agreed_settings: SettingsChoice,
    agreed_sessions: usize,
) -> io::Result<()> {
    lan::validate_receipt(receipt, agreed, agreed_settings, agreed_sessions)
        .map_err(io::Error::other)
}

fn copy_exact(reader: &mut impl Read, writer: &mut impl Write, bytes: u64) -> io::Result<()> {
    if io::copy(&mut reader.take(bytes), writer)? != bytes {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Book transfer ended early.",
        ));
    }
    Ok(())
}

fn exchange_progress(
    stream: &mut (impl Read + Write),
    mask: u8,
    mut apply: impl FnMut(serde_json::Value) -> io::Result<serde_json::Value>,
) -> io::Result<()> {
    use serde_json::{Value, json};
    for category in [1u8, 2, 4, 8].into_iter().filter(|n| mask & n != 0) {
        let mut cursor = 0;
        loop {
            let page = apply(json!({"op":"page","cursor":cursor,"category":category}))?;
            write_frame(stream, &page)?;
            if page["done"] == true {
                break;
            }
            let ack: Value = read_frame(stream)?;
            if ack["ack"] != page["checksum"] {
                return Err(io::Error::other("Missing Progress receipt"));
            }
            cursor = page["cursor"]
                .as_i64()
                .ok_or_else(|| io::Error::other("Bad cursor"))?;
        }
        loop {
            let chunk: Value = read_frame(stream)?;
            if chunk["done"] == true {
                break;
            }
            let ack = apply(json!({"op":"receive","chunk":chunk,"category":category}))?;
            write_frame(stream, &ack)?;
        }
    }
    Ok(())
}

#[test]
fn progress_lan_retries_with_real_frames_and_independent_stores() {
    use hanstat_reading_core::progress::history::Store;
    use serde_json::{Value, json};
    #[derive(Default)]
    struct Wire {
        incoming: io::Cursor<Vec<u8>>,
        outgoing: Vec<u8>,
    }
    impl Read for Wire {
        fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
            self.incoming.read(dst)
        }
    }
    impl Write for Wire {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.outgoing.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut desktop = Store::open(Path::new(":memory:")).unwrap();
    let mut phone = Store::open(Path::new(":memory:")).unwrap();
    let page = json!({"op":"page","category":4});
    for peer in [&mut desktop, &mut phone] {
        peer.apply(
            json!({"op":"event","lang":"zh","kind":"lookup","word":"明","clock":{"at":10000}}),
        )
        .unwrap();
    }
    let mut wire = Wire::default();
    exchange_progress(&mut wire, 0, |_| panic!("legacy peer")).unwrap();
    assert!(wire.outgoing.is_empty());
    assert!(
        exchange_progress(&mut wire, 4, |v| desktop.apply(v).map_err(io::Error::other)).is_err()
    );
    for _ in 0..2 {
        let mut wire = Wire::default();
        let data = desktop.apply(page.clone()).unwrap();
        let ack = phone
            .apply(json!({"op":"receive","category":4,"chunk":data}))
            .unwrap();
        let upload = phone.apply(page.clone()).unwrap();
        for v in [ack, upload.clone(), json!({"done":true})] {
            write_frame(&mut wire.incoming, &v).unwrap();
        }
        wire.incoming.set_position(0);
        exchange_progress(&mut wire, 4, |v| desktop.apply(v).map_err(io::Error::other)).unwrap();
        let mut frames = io::Cursor::new(wire.outgoing);
        assert_eq!(read_frame::<Value>(&mut frames).unwrap(), data);
        assert_eq!(read_frame::<Value>(&mut frames).unwrap()["done"], true);
        assert_eq!(
            read_frame::<Value>(&mut frames).unwrap()["ack"],
            upload["checksum"]
        );
        for peer in [&mut desktop, &mut phone] {
            assert_eq!(
                peer.apply(json!({"op":"status","lang":"zh"})).unwrap()["lookups"],
                2
            );
        }
    }
}

pub fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > lan::MAX_FRAME {
        return Err(io::Error::other("Invalid sync message size."));
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

pub fn write_frame(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > lan::MAX_FRAME {
        return Err(io::Error::other("Sync message exceeds the transfer limit."));
    }
    output.write_all(&(bytes.len() as u32).to_be_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::lan::{
        BookFormat, Choice, DictionaryConfig, DirectionSettings, ThemeSettings, TypographySettings,
    };
    use hanstat_reading_core::position::BookPosition;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme};
    use sha2::{Digest, Sha256};

    #[derive(Debug)]
    struct PinVerifier {
        fingerprint: String,
    }

    impl ServerCertVerifier for PinVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            let digest = hex(&Sha256::digest(end_entity.as_ref()));
            if digest == self.fingerprint {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(rustls::Error::General("certificate pin mismatch".into()))
            }
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![
                SignatureScheme::ECDSA_NISTP256_SHA256,
                SignatureScheme::ECDSA_NISTP384_SHA384,
                SignatureScheme::ED25519,
                SignatureScheme::RSA_PSS_SHA256,
            ]
        }
    }

    fn parse_param<'a>(code: &'a str, key: &str) -> &'a str {
        code.split_once('?')
            .unwrap()
            .1
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
            .unwrap()
    }

    #[test]
    fn bidirectional_lan_transfer_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let desktop_book = dir.path().join("desktop.txt");
        let desktop_bytes = "第一章 渡口\n\n江面起雾时，渡口就只剩下那盏灯了。\n".as_bytes();
        std::fs::write(&desktop_book, desktop_bytes).unwrap();
        let desktop_id = hex(&Sha256::digest(desktop_bytes));

        let phone_book = dir.path().join("phone.txt");
        let phone_bytes = "第一章 尾声\n\n夜色渐深，岸边灯火微明。\n".as_bytes();
        std::fs::write(&phone_book, phone_bytes).unwrap();
        let phone_id = hex(&Sha256::digest(phone_bytes));

        let books_dir = dir.path().join("books");
        std::fs::create_dir_all(&books_dir).unwrap();
        let audio_dir = dir.path().join("audio");
        std::fs::create_dir_all(&audio_dir).unwrap();
        let desktop_audio_mp3 = dir.path().join("desk-ch0.mp3");
        let desktop_audio_bytes = b"ID3-fake-duchinese-audio-desktop";
        std::fs::write(&desktop_audio_mp3, desktop_audio_bytes).unwrap();
        let phone_audio_bytes = b"ID3-fake-duchinese-audio-phone";

        let desktop_settings = PortableSettings {
            direction: Some(DirectionSettings {
                vertical: true,
                spread: false,
                continuous_scroll: false,
            }),
            typography: Some(TypographySettings {
                sans_default: true,
                font_size: 24,
                line_spacing_hundredths: 190,
                paragraph_spacing_hundredths: Some(90),
                margins_hundredths: 120,
            }),
            theme: Some(ThemeSettings {
                id: "paper-dark".into(),
                dark: true,
                paper: "#2c1f1b".into(),
                ink: "#ede6d3".into(),
            }),
            dictionaries: Some(DictionaryConfig {
                ordered_titles: vec!["CC-CEDICT".into(), "汉语大词典".into()],
                enabled_titles: vec!["CC-CEDICT".into()],
            }),
            vocabulary: None,
            ..Default::default()
        };

        let desktop_sessions = vec![SyncSession {
            lang: None,
            id: "desk-sess-1".into(),
            book_id: desktop_id.clone(),
            book_title: "雾渡".into(),
            korean: false,
            day_epoch: 20_500,
            started_secs: 1_770_000_000,
            ended_secs: 1_770_000_240,
            read_secs: 240,
            read_chars: 900,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 8,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: None,
            end_progress_bps: None,
        }];

        let rev = hex(&Sha256::digest(b"rev-desktop-1"));
        let offer = Offer {
            id: desktop_id.clone(),
            title: "雾渡".into(),
            filename: "desktop.txt".into(),
            format: BookFormat::Txt,
            bytes: Some(desktop_bytes.len() as u64),
            place: Some(Place {
                locator: BookPosition {
                    spine: 0,
                    source: 6,
                },
                revision: rev,
                base: None,
                passage: None,
                history: Vec::new(),
                updated_at: 0,
            }),
            options: None,
            shelf: Some(ShelfMeta {
                title: Some("雾渡".into()),
                series: Some("江南夜行".into()),
                series_index_tenths: Some(10),
                read: Some(false),
                script: None,
                ..Default::default()
            }),
            saved_items: Some(vec![SavedItem {
                id: "desk-saved-1".into(),
                spine: 0,
                start: 6,
                end: 12,
                passage: Some("江面起雾时".into()),
                note: "desktop highlight".into(),
                updated_at: 0,
            }]),
            audio_files: vec![lan::AudioFileOffer {
                path: "native/0.mp3".into(),
                bytes: desktop_audio_bytes.len() as u64,
            }],
            added_at: 0,
        };

        let identity = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        let pairing = Pairing::start(
            Ipv4Addr::LOCALHOST,
            &identity,
            lan::DEFAULT_PERSISTENT_PORT,
            true,
            vec![LocalOffer {
                offer,
                path: desktop_book.clone(),
                audio_paths: BTreeMap::from([(
                    "native/0.mp3".to_owned(),
                    desktop_audio_mp3.clone(),
                )]),
            }],
            desktop_settings.clone(),
            desktop_sessions.clone(),
            SyncTombstones::default(),
            BTreeMap::from([(desktop_id.clone(), desktop_book)]),
            books_dir.clone(),
            audio_dir.clone(),
            Vec::new(),
            crate::noop_repaint(),
        )
        .unwrap();

        let port: u16 = parse_param(&pairing.code, "port").parse().unwrap();
        let cert_pin = parse_param(&pairing.code, "cert").to_owned();
        let token = parse_param(&pairing.code, "token").to_owned();

        let phone_id_copy = phone_id.clone();
        let desktop_id_copy = desktop_id.clone();
        let client = std::thread::spawn(move || {
            let config =
                rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(PinVerifier {
                        fingerprint: cert_pin,
                    }))
                    .with_no_client_auth();
            let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            let conn = rustls::ClientConnection::new(
                Arc::new(config),
                ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into()),
            )
            .unwrap();
            let mut stream = rustls::StreamOwned::new(conn, tcp);
            write_frame(
                &mut stream,
                &Hello {
                    version: lan::PROTOCOL_VERSION,
                    token,
                    device_id: Some("pixel-test-0001".into()),
                    device_name: Some("Pixel 8 Pro".into()),
                    want_persistent: true,
                    ..Default::default()
                },
            )
            .unwrap();

            let manifest: Manifest = read_frame(&mut stream).unwrap();
            assert_eq!(manifest.offers.len(), 1);
            assert!(manifest.persistent.is_some());
            assert_eq!(
                manifest.persistent.as_ref().unwrap().persistent_port,
                lan::DEFAULT_PERSISTENT_PORT
            );
            assert_eq!(
                manifest.offers[0].shelf.as_ref().unwrap().series.as_deref(),
                Some("江南夜行")
            );
            assert_eq!(manifest.offers[0].saved_items.as_ref().unwrap().len(), 1);
            assert_eq!(manifest.settings, desktop_settings);
            assert_eq!(manifest.sessions.len(), 1);

            let phone_rev = hex(&Sha256::digest(b"rev-phone-1"));
            let proposal = Proposal {
                progress: 0,
                download: vec![Choice {
                    id: desktop_id_copy.clone(),
                    file: true,
                    place: true,
                    options: false,
                    shelf: true,
                    saved_items: true,
                    audio_files: vec!["native/0.mp3".into()],
                }],
                upload: vec![Offer {
                    id: phone_id_copy.clone(),
                    title: "岸灯".into(),
                    filename: "phone.txt".into(),
                    format: BookFormat::Txt,
                    bytes: Some(phone_bytes.len() as u64),
                    place: Some(Place {
                        locator: BookPosition {
                            spine: 0,
                            source: 6,
                        },
                        revision: phone_rev,
                        base: None,
                        passage: None,
                        history: Vec::new(),
                        updated_at: 0,
                    }),
                    options: None,
                    shelf: Some(ShelfMeta {
                        title: Some("岸灯".into()),
                        series: Some("夜灯集".into()),
                        series_index_tenths: Some(20),
                        read: Some(true),
                        script: None,
                        ..Default::default()
                    }),
                    saved_items: Some(vec![SavedItem {
                        id: "phone-saved-1".into(),
                        spine: 0,
                        start: 4,
                        end: 8,
                        passage: Some("夜色渐深".into()),
                        note: "phone note".into(),
                        updated_at: 0,
                    }]),
                    audio_files: vec![lan::AudioFileOffer {
                        path: "native/0.mp3".into(),
                        bytes: phone_audio_bytes.len() as u64,
                    }],
                    added_at: 0,
                }],
                download_settings: SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                    dict_order: true,
                    dict_enabled: false,
                    // Not offered: dropped from the plan, not an error.
                    vocabulary: true,
                    hidden_recent: true,
                    tts_prefs: true,
                    ..Default::default()
                },
                upload_settings: PortableSettings {
                    direction: None,
                    typography: None,
                    theme: Some(ThemeSettings {
                        id: "paper".into(),
                        dark: false,
                        paper: "#fdfdfc".into(),
                        ink: "#1b1b1b".into(),
                    }),
                    dictionaries: None,
                    vocabulary: None,
                    ..Default::default()
                },
                download_sessions: true,
                upload_sessions: vec![SyncSession {
                    lang: None,
                    id: "phone-sess-1".into(),
                    book_id: phone_id_copy.clone(),
                    book_title: "岸灯".into(),
                    korean: false,
                    day_epoch: 20_501,
                    started_secs: 1_770_086_400,
                    ended_secs: 1_770_086_580,
                    read_secs: 180,
                    read_chars: 520,
                    listen_secs: 0,
                    listen_chars: 0,
                    page_turns: 5,
                    audio_secs_ms: 0,
                    audio_chars: 0,
                    start_progress_bps: None,
                    end_progress_bps: None,
                }],
                tombstones: SyncTombstones::default(),
                download_assets: Vec::new(),
                upload_assets: Vec::new(),
            };
            write_frame(&mut stream, &proposal).unwrap();

            let plan: TransferPlan = read_frame(&mut stream).unwrap();
            assert_eq!(plan.download.len(), 1);
            assert_eq!(plan.upload.len(), 1);
            assert!(plan.download_settings.direction && plan.download_settings.typography);
            assert!(plan.download_settings.dict_order && !plan.download_settings.dict_enabled);
            assert_eq!(plan.download_settings.count(), 3);
            assert!(plan.upload_settings.theme);
            assert!(plan.download_sessions && plan.upload_sessions);

            let mut received = vec![0u8; desktop_bytes.len()];
            stream.read_exact(&mut received).unwrap();
            assert_eq!(received, desktop_bytes);
            let mut received_audio = vec![0u8; desktop_audio_bytes.len()];
            stream.read_exact(&mut received_audio).unwrap();
            assert_eq!(received_audio, desktop_audio_bytes);

            let phone_receipt = Receipt {
                stored: vec![desktop_id_copy.clone()],
                places: vec![desktop_id_copy.clone()],
                options: Vec::new(),
                shelf: vec![desktop_id_copy.clone()],
                saved_items: vec![desktop_id_copy],
                settings: SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                    dict_order: true,
                    dict_enabled: false,
                    vocabulary: false,
                    ..Default::default()
                },
                sessions: 1,
                audio_files: 1,
                assets: 0,
                errors: Vec::new(),
            };
            write_frame(&mut stream, &phone_receipt).unwrap();

            stream.write_all(phone_bytes).unwrap();
            stream.write_all(phone_audio_bytes).unwrap();
            stream.flush().unwrap();

            let desktop_receipt: Receipt = read_frame(&mut stream).unwrap();
            assert_eq!(desktop_receipt.stored, vec![phone_id_copy.clone()]);
            assert_eq!(desktop_receipt.shelf, vec![phone_id_copy.clone()]);
            assert_eq!(desktop_receipt.saved_items, vec![phone_id_copy]);
            assert!(desktop_receipt.settings.theme);
            assert_eq!(desktop_receipt.sessions, 1);
            assert_eq!(desktop_receipt.audio_files, 1);
        });

        let mut got_applying = false;
        let mut got_paired = false;
        while let Ok(event) = pairing.events.recv_timeout(Duration::from_secs(10)) {
            match event {
                Event::Connected => {}
                Event::Paired(p) => {
                    assert_eq!(p.id, "pixel-test-0001");
                    assert_eq!(p.name, "Pixel 8 Pro");
                    assert_eq!(p.secret.len(), 64);
                    got_paired = true;
                }
                Event::Review { proposal, .. } => {
                    let plan = TransferPlan {
                        download: proposal.download,
                        upload: vec![Choice {
                            id: phone_id.clone(),
                            file: true,
                            place: true,
                            options: false,
                            shelf: true,
                            saved_items: true,
                            audio_files: vec!["native/0.mp3".into()],
                        }],
                        download_settings: proposal.download_settings,
                        upload_settings: SettingsChoice {
                            direction: false,
                            typography: false,
                            theme: true,
                            dict_order: false,
                            dict_enabled: false,
                            vocabulary: false,
                            ..Default::default()
                        },
                        download_sessions: proposal.download_sessions,
                        upload_sessions: !proposal.upload_sessions.is_empty(),
                        ..TransferPlan::default()
                    };
                    pairing.review.send(plan).unwrap();
                }
                Event::Applying(applied) => {
                    assert_eq!(applied.files.len(), 1);
                    assert_eq!(applied.files[0].id, phone_id);
                    assert_eq!(applied.audio_files_stored, 1);
                    assert_eq!(
                        std::fs::read(audio_dir.join(&phone_id).join("native/0.mp3")).unwrap(),
                        phone_audio_bytes
                    );
                    assert_eq!(applied.shelf[&phone_id].series.as_deref(), Some("夜灯集"));
                    assert_eq!(applied.saved_items[&phone_id].len(), 1);
                    assert!(applied.positions.contains_key(&phone_id));
                    assert_eq!(applied.settings.theme.as_ref().unwrap().id, "paper");
                    assert_eq!(applied.sessions.len(), 1);
                    assert_eq!(applied.phone.stored, vec![desktop_id.clone()]);
                    assert_eq!(applied.phone.shelf, vec![desktop_id.clone()]);
                    assert_eq!(applied.phone.saved_items, vec![desktop_id.clone()]);
                    assert_eq!(applied.phone.sessions, 1);
                    assert_eq!(applied.phone.audio_files, 1);
                    assert!(applied.phone.settings.direction && applied.phone.settings.typography);
                    assert!(
                        applied.phone.settings.dict_order && !applied.phone.settings.dict_enabled
                    );
                    got_applying = true;
                    pairing
                        .applied
                        .send(Receipt {
                            stored: vec![phone_id.clone()],
                            places: vec![phone_id.clone()],
                            options: Vec::new(),
                            shelf: vec![phone_id.clone()],
                            saved_items: vec![phone_id.clone()],
                            settings: SettingsChoice {
                                direction: false,
                                typography: false,
                                theme: true,
                                dict_order: false,
                                dict_enabled: false,
                                vocabulary: false,
                                ..Default::default()
                            },
                            sessions: 1,
                            audio_files: 1,
                            assets: 0,
                            errors: Vec::new(),
                        })
                        .unwrap();
                }
                Event::Done => break,
                Event::Error(err) => panic!("unexpected sync error: {err}"),
            }
        }
        assert!(got_applying);
        assert!(got_paired);
        client.join().unwrap();
    }

    #[derive(Debug)]
    struct CapturingVerifier {
        captured: Arc<Mutex<Option<String>>>,
    }

    impl ServerCertVerifier for CapturingVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            let digest = hex(&Sha256::digest(end_entity.as_ref()));
            *self.captured.lock().unwrap() = Some(digest);
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![
                SignatureScheme::ECDSA_NISTP256_SHA256,
                SignatureScheme::ECDSA_NISTP384_SHA384,
                SignatureScheme::ED25519,
                SignatureScheme::RSA_PSS_SHA256,
            ]
        }
    }

    #[test]
    fn manual_danmei_code_pake_round_trip_and_attempt_cap() {
        let dir = tempfile::tempdir().unwrap();
        let books_dir = dir.path().join("books");
        std::fs::create_dir_all(&books_dir).unwrap();
        let identity = DesktopIdentity::load_or_create_in(dir.path()).unwrap();

        let pairing = Pairing::start(
            Ipv4Addr::LOCALHOST,
            &identity,
            lan::DEFAULT_PERSISTENT_PORT,
            true,
            Vec::new(),
            PortableSettings::default(),
            Vec::new(),
            SyncTombstones::default(),
            BTreeMap::new(),
            books_dir.clone(),
            dir.path().join("audio"),
            Vec::new(),
            crate::noop_repaint(),
        )
        .unwrap();

        let port = pairing.port;
        let word_code = pairing.word_code.clone();
        assert_eq!(lan::parse_danmei_code(&word_code).unwrap(), word_code);

        // Pick a guaranteed different valid 3-word code for a negative attempt.
        let wrong_code = if word_code == "jade-lotus-shizun" {
            "plum-peach-gege".to_owned()
        } else {
            "jade-lotus-shizun".to_owned()
        };

        let expected_fp = identity.fingerprint.clone();
        let client = std::thread::spawn(move || {
            let connect_pake = |code: &str,
                                cert_override: Option<&str>|
             -> (
                rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
                PakeVerify,
                String,
                String,
            ) {
                let captured = Arc::new(Mutex::new(None));
                let config = rustls::ClientConfig::builder_with_protocol_versions(&[
                    &rustls::version::TLS13,
                ])
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(CapturingVerifier {
                    captured: Arc::clone(&captured),
                }))
                .with_no_client_auth();
                let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                let conn = rustls::ClientConnection::new(
                    Arc::new(config),
                    ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into()),
                )
                .unwrap();
                let mut stream = rustls::StreamOwned::new(conn, tcp);
                let hs = pake::ClientHandshake::start(code).unwrap();
                write_frame(
                    &mut stream,
                    &Hello {
                        version: lan::PROTOCOL_VERSION,
                        token: String::new(),
                        device_id: Some("boox-ereader-0001".into()),
                        device_name: Some("Boox Leaf 2".into()),
                        want_persistent: true,
                        pake_pub: Some(hs.client_pub_hex.clone()),
                        ..Default::default()
                    },
                )
                .unwrap();
                let server_hello: PakeServerHello = read_frame(&mut stream).unwrap();
                let seen_fp = captured.lock().unwrap().clone().unwrap();
                let fp_for_mac = cert_override.unwrap_or(&seen_fp);
                let (c_mac, expected_s_mac) =
                    hs.finish(fp_for_mac, &server_hello.pake_pub).unwrap();
                write_frame(&mut stream, &PakeConfirm { mac: c_mac }).unwrap();
                let verify: PakeVerify = read_frame(&mut stream).unwrap();
                (stream, verify, expected_s_mac, seen_fp)
            };

            // 1. Wrong danmei word code must be rejected and decrement remaining attempts.
            let (_s1, v1, _, _) = connect_pake(&wrong_code, None);
            assert!(!v1.ok);
            assert_eq!(v1.remaining, (lan::MAX_PAKE_ATTEMPTS - 1) as u8);

            // 2. Simulated MITM with mismatched cert fingerprint must be rejected even with right code.
            let fake_fp = "ff".repeat(32);
            let (_s2, v2, _, _) = connect_pake(&word_code, Some(&fake_fp));
            assert!(!v2.ok);
            assert_eq!(v2.remaining, (lan::MAX_PAKE_ATTEMPTS - 2) as u8);

            // 3. Valid 3-word danmei code + real TLS cert succeeds and receives PairingGrant.
            let (mut stream, v3, expected_s_mac, seen_fp) = connect_pake(&word_code, None);
            assert!(v3.ok);
            assert_eq!(v3.mac, expected_s_mac);
            assert_eq!(seen_fp, expected_fp);

            let manifest: Manifest = read_frame(&mut stream).unwrap();
            let grant = manifest.persistent.expect("expected persistent grant");
            assert_eq!(grant.cert_pin, seen_fp);
            assert_eq!(grant.secret.len(), 64);

            // Send empty proposal to finish the session cleanly.
            write_frame(
                &mut stream,
                &Proposal {
                    ..Proposal::default()
                },
            )
            .unwrap();
            let _plan: TransferPlan = read_frame(&mut stream).unwrap();
            write_frame(&mut stream, &Receipt::default()).unwrap();
            let _desktop_receipt: Receipt = read_frame(&mut stream).unwrap();
        });

        let mut got_paired = false;
        while let Ok(event) = pairing.events.recv_timeout(Duration::from_secs(10)) {
            match event {
                Event::Connected => {}
                Event::Paired(p) => {
                    assert_eq!(p.id, "boox-ereader-0001");
                    assert_eq!(p.name, "Boox Leaf 2");
                    got_paired = true;
                }
                Event::Review { .. } => {
                    pairing.review.send(TransferPlan::default()).unwrap();
                }
                Event::Applying(_) => {
                    pairing.applied.send(Receipt::default()).unwrap();
                }
                Event::Done => break,
                Event::Error(err) => panic!("unexpected manual pairing error: {err}"),
            }
        }
        assert!(got_paired);
        client.join().unwrap();
    }

    #[test]
    fn dict_bundle_pack_install_and_skip_existing_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src_dict");
        std::fs::create_dir_all(&src_dir).unwrap();
        let meta = crate::dict::format::Meta {
            version: crate::dict::format::VERSION,
            title: "CC-CEDICT Test".to_owned(),
            revision: "2026-01".to_owned(),
            ..Default::default()
        };
        std::fs::write(
            src_dir.join(crate::dict::format::META),
            serde_json::to_vec(&meta).unwrap(),
        )
        .unwrap();
        std::fs::write(src_dir.join("gloss.bin"), b"compiled-gloss-bytes").unwrap();

        let slug = dict_bundle_slug("CC-CEDICT Test");
        assert!(slug.ends_with(".zip") && slug.len() == 20);

        let zip_path = dir.path().join(&slug);
        let zip_len = pack_dict_bundle_zip(&src_dir, &zip_path, lan::MAX_LAN_ASSET_BYTES).unwrap();
        assert!(zip_len > 0);

        let dest_root = dir.path().join("dictionaries");
        let installed =
            install_dict_bundle_zip(&dest_root, &zip_path, lan::MAX_LAN_ASSET_BYTES).unwrap();
        assert!(installed, "first install should succeed");
        let list = crate::dict::manage::list(&dest_root);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].1.as_ref().unwrap().title, "CC-CEDICT Test");

        // Second install of the same dictionary title must skip cleanly.
        let installed_again =
            install_dict_bundle_zip(&dest_root, &zip_path, lan::MAX_LAN_ASSET_BYTES).unwrap();
        assert!(!installed_again, "duplicate title should skip cleanly");
        assert_eq!(crate::dict::manage::list(&dest_root).len(), 1);
    }
}

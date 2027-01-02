use super::mdns;
use super::pake;
use super::peers::{self, DesktopIdentity};
use crate::dict::sync_files::{Folders, LocalAsset};
use crate::dict::transfer::{self, Sink, Source};
use hanstat_sync::lan::{
    self, BookOptions, Hello, Manifest, Offer, PairingGrant, PakeConfirm, PakeServerHello,
    PakeVerify, Passage, Place, PortableSettings, Proposal, Receipt, SavedItem, ShelfMeta,
    SyncSession, SyncTombstones, TransferPlan,
};
use hanstat_sync::lan_wire::{self as wire, LeftOut, Limits, SharedPrefs};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap};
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
/// A device that is at work says so this often...
const BUSY_EVERY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
/// ...so one that is silent for this long is gone.
const SILENCE: Duration = Duration::from_secs(45);
/// The longest this computer may take to prepare or to save.
const WORK_LIMIT: Duration = Duration::from_secs(1_800);

static TAKEN: AtomicBool = AtomicBool::new(false);

/// One sync at a time, over LAN or with Dropbox: they all work on the same
/// data. The next one can start when this is dropped.
pub struct Turn(());

impl Turn {
    pub fn try_take() -> Option<Self> {
        let free = TAKEN.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed);
        // Not `then_some`: a turn that is made and dropped frees the lock.
        free.is_ok().then(|| Self(()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::Release);
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn app_version() -> String {
    hanstat::update::format_version(hanstat::update::current_version())
}

/// What to tell the user about a sync that broke off.
pub fn plain_error(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::NotConnected => "The connection to the phone was lost.".into(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            "The phone stopped answering.".into()
        }
        _ => e.to_string(),
    }
}

/// Closes a connection that is not done with its first messages in time, also
/// one that sends a byte now and then.
pub struct Deadline(#[allow(dead_code)] mpsc::Sender<()>);

impl Deadline {
    pub fn new(socket: &TcpStream, limit: Duration) -> io::Result<Self> {
        let socket = socket.try_clone()?;
        let (send, done) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if done.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        });
        Ok(Self(send))
    }
}

#[derive(Clone)]
pub struct LocalOffer {
    pub offer: Offer,
    pub path: PathBuf,
    /// Relative audio path (`native/0.mp3`, `<16hex>.opus`, etc.) -> source file on disk.
    pub audio_paths: BTreeMap<String, PathBuf>,
    /// Optional zstd-compressed portable book analysis file on disk.
    pub analysis_path: Option<PathBuf>,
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
    pub analyses: BTreeMap<String, Vec<u8>>,
    pub assets_stored: Vec<lan::AssetOffer>,
    pub review_items: u32,
    pub review_media: u32,
}

pub struct PendingPeer {
    pub id: String,
    pub name: String,
    pub secret: String,
    pub addr: String,
    pub wire: u32,
    pub app: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Preparing,
    Sending,
    Receiving,
    Saving,
}

/// How far a sync is. `total` is 0 where it is not known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Progress {
    pub step: Step,
    /// The file on its way.
    pub name: String,
    pub done: u64,
    pub total: u64,
}

pub enum Event {
    /// A phone used the pairing code. `input` takes what to offer it.
    Connected {
        wire: u32,
        device_id: Option<String>,
        input: mpsc::Sender<Result<SessionInput, String>>,
    },
    Progress(Progress),
    /// The connection broke off after these had arrived whole.
    Partial {
        books: Vec<crate::books::Imported>,
        assets: Vec<lan::AssetOffer>,
    },
    Paired(PendingPeer),
    Review {
        proposal: Box<Proposal>,
        offered: Vec<Offer>,
    },
    Applying(Box<AppliedTransfer>),
    Done,
    /// The pairing code ran out before a phone used it.
    Expired,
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
    pub assets: Vec<LocalAsset>,
    pub assets_dir: PathBuf,
    /// What was left out, for the user to read.
    pub notes: Vec<String>,
}

/// What one sync needs besides the connection.
pub struct Session {
    pub wire: u32,
    /// The phone takes pictures of covers.
    pub covers: bool,
    pub input: mpsc::Receiver<Result<SessionInput, String>>,
    pub approved: mpsc::Receiver<TransferPlan>,
    pub applied: mpsc::Receiver<Receipt>,
    pub grant: Option<PairingGrant>,
    /// The choices both devices use from now on.
    pub shared: Option<SharedPrefs>,
    /// What was on at only one end before that.
    pub differed: Option<lan::PeerSyncPrefs>,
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
    /// A phone has used the code: it no longer runs out.
    pub connected: Arc<AtomicBool>,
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
    pub fn start(
        ip: Ipv4Addr,
        identity: &DesktopIdentity,
        persistent_port: u16,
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
        let connected = Arc::new(AtomicBool::new(false));
        let worker_connected = Arc::clone(&connected);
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
                let result: io::Result<Event> = (|| {
                    let Some((mut stream, hello, peer_addr)) = authenticate(
                        listener,
                        tls,
                        &token,
                        &worker_word_code,
                        &fingerprint,
                        expires,
                        &worker_control,
                    )?
                    else {
                        return Ok(Event::Expired);
                    };
                    worker_connected.store(true, Ordering::Relaxed);
                    let (give, input) = mpsc::channel();
                    report(Event::Connected {
                        wire: hello.wire,
                        device_id: hello.device_id.clone(),
                        input: give,
                    });
                    let grant = if hello.want_persistent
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
                            wire: hello.wire,
                            app: hello.app.clone(),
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
                    // One sync at a time. The phone hears that this computer is busy.
                    let _turn = wait_turn(&mut stream, wire::is_new(&hello))?;
                    exchange(
                        &mut stream,
                        Session {
                            wire: hello.wire,
                            covers: hello.covers,
                            input,
                            approved,
                            applied: receive_applied,
                            grant,
                            shared: None,
                            differed: None,
                        },
                        &report,
                    )?;
                    Ok(Event::Done)
                })();
                if !worker_control.cancelled.load(Ordering::Relaxed) {
                    report(result.unwrap_or_else(|e| Event::Error(plain_error(&e))));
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
            connected,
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

/// `None`: the code ran out, or was cancelled, before a phone used it.
fn authenticate(
    listener: TcpListener,
    config: Arc<rustls::ServerConfig>,
    token: &str,
    word_code: &str,
    cert_fingerprint: &str,
    expires: Instant,
    control: &Control,
) -> io::Result<Option<(Tls, Hello, String)>> {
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
                let deadline = Deadline::new(&socket, CONNECT_TIMEOUT)?;
                let cancellation = socket.try_clone()?;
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

                drop(deadline);
                if let Some(hello) = authenticated {
                    stream.sock.set_read_timeout(Some(REVIEW_TIMEOUT))?;
                    stream.sock.set_write_timeout(Some(TRANSFER_TIMEOUT))?;
                    return Ok(Some((stream, hello, peer.ip().to_string())));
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
    Ok(None)
}

/// Wait for another thread's answer. Meanwhile tell the phone, if it knows
/// that message, that this computer is at work.
fn wait<T>(stream: &mut Tls, new: bool, from: &mpsc::Receiver<T>, what: &str) -> io::Result<T> {
    let start = Instant::now();
    let limit = if new { WORK_LIMIT } else { REVIEW_TIMEOUT };
    loop {
        match from.recv_timeout(BUSY_EVERY) {
            Ok(v) => return Ok(v),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("The sync was stopped on this computer."));
            }
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() > limit => {
                return Err(io::Error::other("This computer took too long to answer."));
            }
            Err(mpsc::RecvTimeoutError::Timeout) if new => wire::write_busy(stream, what)?,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn wait_turn(stream: &mut Tls, new: bool) -> io::Result<Turn> {
    let (start, mut said) = (Instant::now(), Instant::now());
    loop {
        if let Some(turn) = Turn::try_take() {
            return Ok(turn);
        }
        if start.elapsed() > REVIEW_TIMEOUT {
            return Err(io::Error::other("Another sync is still running."));
        }
        if new && said.elapsed() > BUSY_EVERY {
            wire::write_busy(stream, "waiting")?;
            said = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Run `work` on another thread and [`wait`] for it.
fn working<T: Send>(
    stream: &mut Tls,
    new: bool,
    what: &str,
    work: impl FnOnce() -> T + Send,
) -> io::Result<T> {
    std::thread::scope(|threads| {
        let (send, done) = mpsc::channel();
        threads.spawn(move || {
            let _ = send.send(work());
        });
        wait(stream, new, &done, what)
    })
}

/// The passages at the reading positions, kept because every sync needs them
/// and most positions stay the same. By book, revision and reading options.
static PASSAGES: Mutex<Option<HashMap<String, Passage>>> = Mutex::new(None);

/// A newly extracted passage to persist in `Revisions`.
pub struct ExtractedPassage {
    pub book_id: String,
    pub revision: String,
    pub options_key: String,
    pub passage: Passage,
}

/// Output of [`resolve_passages_parallel`].
pub struct ResolvedPassages {
    pub passages: Vec<Result<Passage, String>>,
    pub newly_extracted: Vec<ExtractedPassage>,
}

/// Extract missing `Place.passage` entries using the persisted `Revisions` cache
/// first, then the in-memory `PASSAGES` cache, and finally a bounded parallel worker
/// pool (up to 4 threads) for any uncached books. Newly extracted passages are stored
/// in `PASSAGES` and returned so the caller can persist them into `Revisions`.
pub fn resolve_passages_parallel(
    items: &[(String, PathBuf, Place, hanstat::extract::InputOptions)],
    revisions: &super::revisions::Revisions,
    progress: Option<&dyn Fn(u64, u64)>,
) -> ResolvedPassages {
    type ComputedRow = (usize, String, Result<Passage, String>);

    let mut results: Vec<Option<Result<Passage, String>>> = vec![None; items.len()];
    let mut misses: Vec<(usize, String, &Path, &Place, hanstat::extract::InputOptions)> =
        Vec::new();
    {
        let mem = PASSAGES.lock().unwrap();
        for (idx, (id, path, place, input)) in items.iter().enumerate() {
            let opt_key = super::revisions::options_key(*input);
            if let Some(p) = revisions.cached_passage(id, &place.revision, &opt_key) {
                results[idx] = Some(Ok(p));
                continue;
            }
            let mem_key = format!("{id} {} {opt_key}", place.revision);
            if let Some(p) = mem.as_ref().and_then(|m| m.get(&mem_key).cloned()) {
                results[idx] = Some(Ok(p));
                continue;
            }
            misses.push((idx, opt_key, path.as_path(), place, *input));
        }
    }

    let mut newly_extracted = Vec::new();
    if !misses.is_empty() {
        let total = misses.len() as u64;
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 4)
            .min(misses.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done_count = std::sync::atomic::AtomicU64::new(0);
        let computed: Mutex<Vec<ComputedRow>> = Mutex::new(Vec::with_capacity(misses.len()));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let next = &next;
                let done_count = &done_count;
                let misses = &misses;
                let computed = &computed;
                scope.spawn(move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= misses.len() {
                            break;
                        }
                        let (idx, ref opt_key, path, place, input) = misses[i];
                        let res = read_passage(path, place, input).map(|(_, p)| p);
                        computed.lock().unwrap().push((idx, opt_key.clone(), res));
                        done_count.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
            if let Some(report) = progress {
                loop {
                    let d = done_count.load(Ordering::Relaxed);
                    report(d, total);
                    if d >= total {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
            }
        });
        let computed = computed.into_inner().unwrap();
        let mut kept = PASSAGES.lock().unwrap();
        let kept = kept.get_or_insert_default();
        if kept.len() + computed.len() > 50_000 {
            kept.clear();
        }
        for (idx, opt_key, res) in computed {
            if let Ok(ref p) = res {
                let (ref id, _, ref place, _) = items[idx];
                let mem_key = format!("{id} {} {opt_key}", place.revision);
                kept.insert(mem_key, p.clone());
                newly_extracted.push(ExtractedPassage {
                    book_id: id.clone(),
                    revision: place.revision.clone(),
                    options_key: opt_key,
                    passage: p.clone(),
                });
            }
            results[idx] = Some(res);
        }
    }

    let passages = results
        .into_iter()
        .map(|r| r.unwrap_or_else(|| Err("Position passage missing.".into())))
        .collect();
    ResolvedPassages {
        passages,
        newly_extracted,
    }
}

/// Test/benchmark helper: cold-start `prepare_offers` with an empty in-memory passage cache.
#[doc(hidden)]
pub fn prepare_offers_for_bench(local: &[LocalOffer], errors: &mut Vec<String>) -> Vec<Offer> {
    if let Ok(mut guard) = PASSAGES.lock() {
        *guard = None;
    }
    prepare_offers(local, errors)
}

/// The offers with their passages. A position that can't be read is left out
/// and reported: one damaged book doesn't stop the sync.
fn prepare_offers(local: &[LocalOffer], errors: &mut Vec<String>) -> Vec<Offer> {
    let settings = hanstat::settings::Settings::load();
    let revisions = super::revisions::Revisions::load();
    let mut offers: Vec<Offer> = local.iter().map(|b| b.offer.clone()).collect();
    let mut need_indices = Vec::new();
    let mut items = Vec::new();
    for (idx, book) in local.iter().enumerate() {
        if let Some(place) = &book.offer.place {
            let input = settings.inputs_for(&book.path, Some(&book.offer.id));
            need_indices.push(idx);
            items.push((
                book.offer.id.clone(),
                book.path.clone(),
                place.clone(),
                input,
            ));
        }
    }
    let resolved = resolve_passages_parallel(&items, &revisions, None);
    for (idx, res) in need_indices.into_iter().zip(resolved.passages) {
        match res {
            Ok(p) => {
                if let Some(place) = &mut offers[idx].place {
                    place.passage = Some(p);
                }
            }
            Err(e) => {
                errors.push(format!("{}: {e}", offers[idx].title));
                offers[idx].place = None;
            }
        }
    }
    if !resolved.newly_extracted.is_empty() {
        let _ = super::revisions::Revisions::update(|disk| {
            for ext in resolved.newly_extracted {
                disk.cache_passage(&ext.book_id, &ext.revision, ext.options_key, ext.passage);
            }
        });
    }
    offers
}

/// A file to send.
struct Outgoing {
    key: String,
    name: String,
    path: PathBuf,
    bytes: u64,
    /// An old phone gets exactly the bytes that were offered.
    open: Option<File>,
}

/// Send one file to a phone that knows [`wire`]. A file that can't be read is
/// told, and the sync goes on.
fn send_file(
    stream: &mut Tls,
    file: &Outgoing,
    offset: u64,
    mut sent: impl FnMut(u64),
) -> io::Result<()> {
    let opened = Source::open(&file.path).and_then(|mut source| {
        let offset = if offset < source.bytes() { offset } else { 0 };
        source.skip(offset)?;
        Ok((source, offset))
    });
    let (mut source, offset) = match opened {
        Ok(v) => v,
        Err(e) => {
            return write_frame(
                stream,
                &wire::FileHead {
                    key: file.key.clone(),
                    error: e.to_string(),
                    ..Default::default()
                },
            );
        }
    };
    write_frame(
        stream,
        &wire::FileHead {
            key: file.key.clone(),
            offset,
            files: source
                .parts()
                .iter()
                .map(|p| wire::FilePart {
                    name: p.name.clone(),
                    bytes: p.bytes,
                })
                .collect(),
            error: String::new(),
        },
    )?;
    sent(offset);
    let mut buf = vec![0; transfer::CHUNK];
    let mut error = String::new();
    loop {
        match source.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                wire::write_chunk(stream, &buf[..n])?;
                sent(n as u64);
            }
            Err(e) => {
                error = e.to_string();
                break;
            }
        }
    }
    wire::write_chunk(stream, &[])?;
    write_frame(
        stream,
        &wire::FileEnd {
            sha256: source.finish(),
            error,
        },
    )
}

/// Receive the file `key` into `root`. The outer error ends the sync, the inner
/// one is about this file.
fn receive_part(
    stream: &mut Tls,
    root: &Path,
    key: &str,
    stamp: &str,
    mut got: impl FnMut(u64),
) -> io::Result<Result<PathBuf, String>> {
    let head: wire::FileHead = wire::read(stream)?;
    if head.key != key {
        return Err(io::Error::other("The phone sent another file than agreed."));
    }
    if !head.error.is_empty() {
        return Ok(Err(head.error));
    }
    let parts = head
        .files
        .into_iter()
        .map(|p| transfer::Part {
            name: p.name,
            bytes: p.bytes,
        })
        .collect();
    let mut sink = Sink::open(root, key, stamp, parts, head.offset);
    got(head.offset);
    let mut buf = Vec::new();
    loop {
        let n = wire::read_chunk(stream, &mut buf)?;
        if n == 0 {
            break;
        }
        sink.write(&buf);
        got(n as u64);
    }
    let end: wire::FileEnd = wire::read(stream)?;
    if !end.error.is_empty() {
        return Ok(Err(end.error));
    }
    Ok(sink.finish(&end.sha256))
}

/// What has arrived and is in place, in case the connection breaks off.
#[derive(Default)]
struct Received {
    books: Vec<crate::books::Imported>,
    assets: Vec<lan::AssetOffer>,
}

pub fn exchange(stream: &mut Tls, session: Session, report: &impl Fn(Event)) -> io::Result<()> {
    let mut received = Received::default();
    let result = run_exchange(stream, session, report, &mut received);
    if result.is_err() && !(received.books.is_empty() && received.assets.is_empty()) {
        report(Event::Partial {
            books: received.books,
            assets: received.assets,
        });
    }
    result
}

fn run_exchange(
    stream: &mut Tls,
    session: Session,
    report: &impl Fn(Event),
    received: &mut Received,
) -> io::Result<()> {
    let Session {
        wire: version,
        covers,
        input,
        approved,
        applied,
        grant,
        shared,
        differed,
    } = session;
    let new = version >= wire::WIRE;
    let limits = Limits::of(version);
    let shown = std::cell::Cell::new(None::<Instant>);
    let step = |step, name: &str, done, total| {
        shown.set(Some(Instant::now()));
        report(Event::Progress(Progress {
            step,
            name: name.to_owned(),
            done,
            total,
        }));
    };
    // Not for every chunk.
    let due = || {
        shown
            .get()
            .is_none_or(|t| t.elapsed() > Duration::from_millis(250))
    };
    if new {
        stream.sock.set_read_timeout(Some(SILENCE))?;
        // It reads on only when it has saved the file before.
        stream.sock.set_write_timeout(Some(REVIEW_TIMEOUT))?;
    }
    step(Step::Preparing, "", 0, 0);
    let SessionInput {
        offers: mut local,
        settings: offered_settings,
        sessions: offered_sessions,
        tombstones: offered_tombstones,
        mut shelf,
        books_dir,
        audio_dir,
        assets: mut local_assets,
        assets_dir,
        mut notes,
    } = wait(stream, new, &input, "preparing")?.map_err(io::Error::other)?;
    if !covers {
        local_assets.retain(|a| a.offer.kind != "cover");
    }
    let books_dir = books_dir.as_path();
    let partial = assets_dir.join(".sync-partial");
    transfer::prune(&partial);

    let mut errors = Vec::new();
    // An old phone refuses the whole list if it is longer. The books are in the
    // order they were last opened.
    if local.len() > limits.books {
        notes.push(format!(
            "{} books were left out: this version of 夜读 on the phone takes {} at most. Update it to sync all.",
            local.len() - limits.books,
            limits.books
        ));
        local.truncate(limits.books);
    }
    let mut offered = Manifest {
        settings: offered_settings,
        sessions: offered_sessions,
        tombstones: offered_tombstones,
        assets: local_assets.iter().map(|a| a.offer.clone()).collect(),
        ..Default::default()
    };
    let left_out = working(stream, new, "preparing", || {
        let mut left_out = LeftOut::default();
        offered.offers = prepare_offers(&local, &mut errors);
        wire::clean_manifest(&mut offered, limits, &mut left_out);
        left_out
    })?;
    notes.extend(left_out.notes(""));
    let mut manifest = offered.clone();
    manifest.persistent = grant;
    if new {
        manifest.wire = wire::WIRE;
        manifest.sent_at = now_ms();
        manifest.app = app_version();
        manifest.covers = true;
        manifest.prefs = shared.map(|s| s.prefs);
        manifest.prefs_at = shared.map_or(0, |s| s.at);
        manifest.differed = differed;
        manifest.notes = notes.clone();
        wire::write_parts(stream, manifest)?;
    } else {
        errors.append(&mut notes);
        write_frame(stream, &manifest)?;
    }

    step(Step::Preparing, "Waiting for the phone", 0, 0);
    let (mut proposal, entries): (Proposal, _) = wire::read_parts(stream)?;
    step(Step::Preparing, "", 0, 0);
    let mut left_out = LeftOut {
        entries,
        ..Default::default()
    };
    wire::clean_proposal(&mut proposal, &offered, limits, &mut left_out);
    errors.extend(left_out.notes(" from the phone"));
    report(Event::Review {
        proposal: Box::new(proposal.clone()),
        offered: offered.offers.clone(),
    });
    let mut plan = wait(stream, new, &approved, "preparing")?;
    // Nothing but what the two devices have told each other.
    plan.download = lan::clean_picks(&offered.offers, plan.download);
    plan.upload = lan::clean_picks(&proposal.upload, plan.upload);
    plan.download_settings = plan.download_settings.and(proposal.download_settings);
    plan.upload_settings = plan.upload_settings.and(proposal.upload_settings.offered());
    plan.download_sessions &= proposal.download_sessions;
    plan.upload_sessions &= !proposal.upload_sessions.is_empty();
    plan.progress &= proposal.progress;
    plan.review &= proposal.review;

    // Leave out what doesn't fit on this disk before it is sent.
    if new {
        leave_out_too_large(&mut plan, &proposal, &assets_dir, &mut errors);
    }
    let outgoing = working(stream, new, "preparing", || {
        collect_outgoing(
            &mut plan,
            &offered.offers,
            &local,
            &local_assets,
            new,
            &mut errors,
        )
    })??;
    let uploads: Vec<Offer> = lan::select(&proposal.upload, &plan.upload)
        .map_err(io::Error::other)?
        .into_iter()
        .cloned()
        .collect();
    let upload_assets: Vec<lan::AssetOffer> =
        pick_assets(&proposal.upload_assets, &plan.upload_assets)?;
    let stamp_of = |bytes: u64| bytes.to_string();
    if new {
        let mut have = BTreeMap::new();
        let mut known = |key: String, stamp: &str| {
            let n = transfer::have(&partial, &key, stamp);
            if n > 0 {
                have.insert(key, n);
            }
        };
        for (pick, offer) in plan.upload.iter().zip(&uploads) {
            if pick.file {
                known(wire::book_key(&offer.id), &offer.id);
            }
            for a in offer
                .audio_files
                .iter()
                .filter(|a| a.bytes > transfer::RESUME_FROM && pick.audio_files.contains(&a.path))
            {
                known(wire::audio_key(&offer.id, &a.path), &stamp_of(a.bytes));
            }
        }
        for a in &upload_assets {
            known(a.key(), &wire::asset_stamp(a));
        }
        plan.have = have;
        if plan.progress != 0 {
            // Without it the phone sends everything, which also works.
            plan.progress_held = crate::progress_history::request(serde_json::json!({"op":"held"}))
                .ok()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
        }
        wire::write_parts(stream, plan.clone())?;
    } else {
        write_frame(stream, &plan)?;
        stream.sock.set_read_timeout(Some(TRANSFER_TIMEOUT))?;
    }
    // Books and files follow on the same connection. So what fails here is
    // told, and the messages go on to their end.
    if plan.progress != 0 {
        step(Step::Preparing, "Syncing progress history", 0, 0);
        working(stream, new, "preparing", crate::progress_history::flush)?;
        let tidy = crate::progress_history::tidy_first(
            || working(stream, new, "preparing", crate::progress_history::tidy_step),
            |what, done, total| step(Step::Preparing, what, done, total),
        )?;
        if !tidy {
            errors.push(crate::progress_history::NOT_TIDY.to_owned());
        }
        let mut history = crate::progress_history::Session::open().map_err(|e| e.to_string());
        let problems = hanstat_progress::exchange::exchange(
            stream,
            true,
            plan.progress,
            &proposal.progress_held,
            tidy,
            |v| {
                let history = history.as_mut().map_err(|e| e.clone())?;
                history.request(v).map_err(|e| e.to_string())
            },
            |sends, done, total| {
                if due() || done == total {
                    let what = hanstat_progress::exchange::moving(sends, done, total);
                    step(Step::Preparing, &what, done, total);
                }
            },
        )?;
        errors.extend(problems);
    }
    let mut review_items = 0u32;
    let mut review_media = 0u32;
    if plan.review != 0 {
        step(Step::Preparing, "Syncing review cards", 0, 0);
        let places = hanstat_review::desk::Places::within(&crate::models::app_dir());
        let out = hanstat_review::sync::exchange_lan_at(&places, plan.review, true, stream)?;
        review_items = out.total_items();
        review_media = out.media_downloaded as u32;
        errors.extend(out.problems);
    }

    let total: u64 = outgoing.iter().map(|f| f.bytes).sum();
    let mut done = 0;
    for file in outgoing {
        step(Step::Sending, &file.name, done, total);
        if let Some(mut open) = file.open {
            copy_exact(&mut open, stream, file.bytes)?;
            stream.flush()?;
        } else {
            let offset = proposal.have.get(&file.key).copied().unwrap_or(0);
            let mut sent = done;
            send_file(stream, &file, offset, |n| {
                sent += n;
                if due() {
                    step(Step::Sending, &file.name, sent, total);
                }
            })?;
        }
        done += file.bytes;
    }
    let (mut phone, _): (Receipt, _) = wire::read_some(stream)?;
    lan::clean_receipt(
        &mut phone,
        &plan.download,
        plan.download_settings,
        if plan.download_sessions {
            offered.sessions.len()
        } else {
            0
        },
    );

    let total: u64 = plan
        .upload
        .iter()
        .zip(&uploads)
        .map(|(pick, offer)| {
            let file = offer.bytes.filter(|_| pick.file).unwrap_or(0);
            let audio = offer
                .audio_files
                .iter()
                .filter(|a| pick.audio_files.contains(&a.path))
                .map(|a| a.bytes);
            let analysis = offer
                .analysis
                .as_ref()
                .filter(|_| pick.analysis)
                .map_or(0, |a| a.bytes);
            file + analysis + audio.sum::<u64>()
        })
        .chain(upload_assets.iter().map(|a| a.bytes))
        .sum();
    let mut done = 0u64;
    let staging = tempfile::tempdir()?;
    let incoming = assets_dir.join(".sync-tmp");
    // One file from the phone, in the way it knows. Then it is moved into place.
    let mut receive = |stream: &mut Tls,
                       key: &str,
                       stamp: &str,
                       name: &str,
                       bytes: u64|
     -> io::Result<Result<PathBuf, String>> {
        step(Step::Receiving, name, done, total);
        let start = done;
        done += bytes;
        if new {
            let mut got = start;
            return receive_part(stream, &partial, key, stamp, |n| {
                got += n;
                if due() {
                    step(Step::Receiving, name, got, total);
                }
            });
        }
        let path = incoming.join("file");
        match receive_file(stream, &path, bytes) {
            Ok(()) => Ok(Ok(path)),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(e),
            Err(e) => Ok(Err(e.to_string())),
        }
    };
    let mut positions = BTreeMap::new();
    let mut options = BTreeMap::new();
    let mut shelf_meta = BTreeMap::new();
    let mut saved_items = BTreeMap::new();
    let mut audio_files_stored: u32 = 0;
    let mut analyses: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (pick, offer) in plan.upload.iter().zip(&uploads) {
        if pick.file {
            let key = wire::book_key(&offer.id);
            let bytes = offer.bytes.unwrap_or(0);
            match receive(stream, &key, &offer.id, &offer.title, bytes)? {
                Ok(path) => {
                    let book = working(stream, false, "saving", || {
                        add_book(offer, &path, staging.path(), books_dir, &mut errors)
                    })?;
                    if let Some(book) = book {
                        shelf.insert(book.id.clone(), book.path.clone());
                        received.books.push(book);
                    }
                    transfer::clear(&partial, &key);
                }
                Err(e) => errors.push(format!("{}: {e}", offer.title)),
            }
        }
        for rel_path in &pick.audio_files {
            let bytes = offer
                .audio_files
                .iter()
                .find(|f| &f.path == rel_path)
                .map_or(0, |f| f.bytes);
            let key = wire::audio_key(&offer.id, rel_path);
            let stored = receive(stream, &key, &stamp_of(bytes), &offer.title, bytes)?
                .and_then(|path| place_audio(&path, &offer.id, rel_path, &audio_dir));
            transfer_done(&partial, &key, &stored);
            match stored {
                Ok(()) => audio_files_stored = audio_files_stored.saturating_add(1),
                Err(error) => errors.push(format!("{}: audio {rel_path}: {error}", offer.title)),
            }
        }
        if pick.analysis
            && let Some(meta) = &offer.analysis
        {
            let key = wire::analysis_key(&offer.id);
            let got =
                receive(stream, &key, &meta.hash, &offer.title, meta.bytes)?.and_then(|path| {
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(&path);
                    Ok(bytes)
                });
            transfer_done(&partial, &key, &got);
            match got {
                Ok(bytes) => {
                    analyses.insert(offer.id.clone(), bytes);
                }
                Err(error) => errors.push(format!("{}: analysis: {error}", offer.title)),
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
        if offer.place.as_ref().filter(|_| pick.place).is_some() {
            if shelf.contains_key(&offer.id) {
                // Deferred relocation: accept immediately without opening the book on disk;
                // `tree.relocate()` runs when the user opens the book.
                positions.insert(offer.id.clone(), 0);
            } else {
                errors.push(format!(
                    "{}: Import the matched book before syncing its position.",
                    offer.title
                ));
            }
        }
    }
    for asset in &upload_assets {
        let (key, name) = (asset.key(), asset_label(asset));
        let stored = receive(stream, &key, &wire::asset_stamp(asset), &name, asset.bytes)?
            .and_then(|path| asset_folders(&assets_dir).place(asset, &path));
        transfer_done(&partial, &key, &stored);
        match stored {
            Ok(true) => received.assets.push(asset.clone()),
            Ok(false) => {}
            Err(error) => errors.push(format!("{name}: {error}")),
        }
    }
    let _ = std::fs::remove_dir_all(&incoming);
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
        reader_presets: plan
            .upload_settings
            .reader_presets
            .then_some(proposal.upload_settings.reader_presets)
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
        anki_known: plan
            .upload_settings
            .anki_known
            .then_some(proposal.upload_settings.anki_known)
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
        comics: plan
            .upload_settings
            .comics
            .then_some(proposal.upload_settings.comics)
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
    let files = std::mem::take(&mut received.books);
    let assets_stored = std::mem::take(&mut received.assets);
    step(Step::Saving, "", 0, 0);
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
        analyses,
        assets_stored,
        review_items,
        review_media,
    })));
    let desktop = wait(stream, new, &applied, "saving")?;
    write_frame(stream, &desktop)?;
    stream.conn.send_close_notify();
    stream.flush()?;
    Ok(())
}

/// What to call a file on screen.
pub fn asset_label(a: &lan::AssetOffer) -> String {
    match a.kind.as_str() {
        _ if !a.title.is_empty() => a.title.clone(),
        "goal_sound" => "Goal sound".into(),
        "vn_bg" => "Reader background".into(),
        "cover" => "Cover".into(),
        "dict_bundle" => "Dictionary".into(),
        _ => a.name.clone(),
    }
}

/// Clean up after a file that is in place. One that failed keeps what arrived.
fn transfer_done<T>(partial: &Path, key: &str, stored: &Result<T, String>) {
    if stored.is_ok() {
        transfer::clear(partial, key);
    }
}

fn pick_assets(offered: &[lan::AssetOffer], keys: &[String]) -> io::Result<Vec<lan::AssetOffer>> {
    let mut seen = std::collections::BTreeSet::new();
    keys.iter()
        .map(|k| {
            offered
                .iter()
                .find(|o| o.key() == *k && seen.insert(k))
                .cloned()
                .ok_or_else(|| io::Error::other("A file outside the offer was requested."))
        })
        .collect()
}

/// Take the files out of the plan that this disk has no room for, smallest
/// first so that most of them arrive.
fn leave_out_too_large(
    plan: &mut TransferPlan,
    proposal: &Proposal,
    root: &Path,
    errors: &mut Vec<String>,
) {
    let mut need = 0;
    for pick in &mut plan.upload {
        let Some(offer) = proposal.upload.iter().find(|o| o.id == pick.id) else {
            continue;
        };
        let bytes = offer.bytes.filter(|_| pick.file).unwrap_or(0);
        if bytes > 0 && !transfer::fits(root, need + bytes) {
            errors.push(format!("{}: not enough free space.", offer.title));
            // The rest of it needs the book.
            *pick = lan::Choice {
                id: pick.id.clone(),
                file: false,
                place: false,
                options: false,
                shelf: false,
                saved_items: pick.saved_items,
                audio_files: Vec::new(),
                analysis: false,
            };
        } else {
            need += bytes;
        }
        for a in &offer.audio_files {
            if pick.audio_files.contains(&a.path) {
                need += a.bytes;
            }
        }
    }
    plan.upload.retain(lan::Choice::selected);
    let mut assets: Vec<&lan::AssetOffer> = proposal
        .upload_assets
        .iter()
        .filter(|a| plan.upload_assets.contains(&a.key()))
        .collect();
    assets.sort_by_key(|a| a.bytes);
    let mut kept = Vec::new();
    for a in assets {
        if transfer::fits(root, need + a.bytes) {
            need += a.bytes;
            kept.push(a.key());
        } else {
            errors.push(format!("{}: not enough free space.", asset_label(a)));
        }
    }
    plan.upload_assets = kept;
}

/// The files the phone gets. One that is gone or changed is taken out of the
/// plan and reported.
fn collect_outgoing(
    plan: &mut TransferPlan,
    offers: &[Offer],
    local: &[LocalOffer],
    local_assets: &[LocalAsset],
    new: bool,
    errors: &mut Vec<String>,
) -> io::Result<Vec<Outgoing>> {
    lan::select(offers, &plan.download).map_err(io::Error::other)?;
    let by_id: BTreeMap<&str, (&Offer, &LocalOffer)> = local
        .iter()
        .filter_map(|b| {
            let offer = offers.iter().find(|o| o.id == b.offer.id)?;
            Some((offer.id.as_str(), (offer, b)))
        })
        .collect();
    // An old phone counts on every byte that was offered, so look first.
    let open = |path: &Path, bytes: u64| -> io::Result<Option<File>> {
        let file = File::open(path)?;
        if file.metadata()?.len() != bytes {
            return Err(io::Error::other("The file changed. It is sent next time."));
        }
        Ok((!new).then_some(file))
    };
    let mut out = Vec::new();
    for pick in &mut plan.download {
        let Some(&(offer, book)) = by_id.get(pick.id.as_str()) else {
            return Err(io::Error::other("The phone requested an unknown book."));
        };
        if pick.file {
            let bytes = offer.bytes.unwrap_or(0);
            let checked = if new {
                open(&book.path, bytes)
            } else {
                check_file(&book.path, offer).map(|(file, _)| Some(file))
            };
            match checked {
                Ok(open) => out.push(Outgoing {
                    key: wire::book_key(&offer.id),
                    name: offer.title.clone(),
                    path: book.path.clone(),
                    bytes,
                    open,
                }),
                Err(e) => {
                    errors.push(format!("{}: {e}", offer.title));
                    pick.file = false;
                }
            }
        }
        pick.audio_files.retain(|rel| {
            let bytes = offer
                .audio_files
                .iter()
                .find(|f| &f.path == rel)
                .map_or(0, |f| f.bytes);
            let Some(path) = book.audio_paths.get(rel) else {
                return false;
            };
            match open(path, bytes) {
                Ok(open) => {
                    out.push(Outgoing {
                        key: wire::audio_key(&offer.id, rel),
                        name: offer.title.clone(),
                        path: path.clone(),
                        bytes,
                        open,
                    });
                    true
                }
                Err(e) => {
                    errors.push(format!("{}: audio {rel}: {e}", offer.title));
                    false
                }
            }
        });
        if pick.analysis {
            let sent = offer
                .analysis
                .as_ref()
                .zip(book.analysis_path.as_ref())
                .map(|(meta, path)| {
                    open(path, meta.bytes).map(|fh| (meta.bytes, path.clone(), fh))
                });
            match sent {
                Some(Ok((bytes, path, fh))) => out.push(Outgoing {
                    key: wire::analysis_key(&offer.id),
                    name: offer.title.clone(),
                    path,
                    bytes,
                    open: fh,
                }),
                Some(Err(e)) => {
                    errors.push(format!("{}: analysis: {e}", offer.title));
                    pick.analysis = false;
                }
                None => {
                    pick.analysis = false;
                }
            }
        }
    }
    plan.download.retain(lan::Choice::selected);
    let mut kept = Vec::new();
    for key in &plan.download_assets {
        let Some(asset) = local_assets.iter().find(|a| a.offer.key() == *key) else {
            continue;
        };
        let name = asset_label(&asset.offer);
        // A dictionary is a folder for a new phone.
        let opened = if new {
            asset.path.metadata().map(|_| None)
        } else {
            open(&asset.path, asset.offer.bytes)
        };
        match opened {
            Ok(open) => {
                kept.push(key.clone());
                out.push(Outgoing {
                    key: key.clone(),
                    name,
                    path: asset.path.clone(),
                    bytes: asset.offer.bytes,
                    open,
                });
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    plan.download_assets = kept;
    Ok(out)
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

/// Read exactly `bytes` into a new file. If the file can't be written (a full
/// disk), the rest is still read, so the next message starts where it should.
fn receive_file(stream: &mut impl Read, path: &Path, bytes: u64) -> io::Result<()> {
    let mut input = stream.take(bytes);
    let written = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut out = File::create(path)?;
        io::copy(&mut input, &mut out)?;
        out.flush()
    })();
    io::copy(&mut input, &mut io::sink())?;
    if input.limit() > 0 {
        let _ = std::fs::remove_file(path);
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "The transfer ended early.",
        ));
    }
    written.inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

/// Folders of this app for received files, with everything under `root`.
fn asset_folders(root: &Path) -> Folders<'static> {
    Folders {
        app: root.to_path_buf(),
        fonts: root.join("fonts"),
        sound: root.join(crate::dict::sync_files::GOAL_SOUND),
        dicts: root.join("dictionaries"),
        cache: root.join("cache"),
        phone: false,
        // Only to put files in place.
        covers: Default::default(),
        unload: &crate::dict::unload,
    }
}

pub fn read_position(
    path: &Path,
    id: &str,
    place: &Place,
    received: Option<BookOptions>,
) -> Result<(usize, Passage), String> {
    let input = received
        .map(|options| hanstat::extract::InputOptions {
            encoding: options.encoding,
            language: options.language,
        })
        .unwrap_or_else(|| hanstat::settings::Settings::load().inputs_for(path, Some(id)));
    read_passage(path, place, input)
}

pub fn read_position_with_input(
    path: &Path,
    place: &Place,
    input: hanstat::extract::InputOptions,
) -> Result<(usize, Passage), String> {
    read_passage(path, place, input)
}

fn read_passage(
    path: &Path,
    place: &Place,
    input: hanstat::extract::InputOptions,
) -> Result<(usize, Passage), String> {
    use hanstat_reading_core::{epub::Epub, tree};
    let locator = place.locator;
    let epub = Epub::open_bounded(path, input.encoding, input.language)?;
    let chapter = epub
        .spine
        .get(locator.spine as usize)
        .ok_or("Reading position is outside this book.")?;
    let tree = tree::build(&epub, chapter, &mut tree::SheetCache::default());
    let source = match &place.passage {
        Some(proof) => tree.relocate(locator.source, &proof.excerpt).ok_or(
            "The phone and desktop decoded this passage differently. Match the book’s reading options.",
        )?,
        None => locator.source,
    };
    let offset = tree
        .text_offset_for_source(source)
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
        excerpt: tree.source_excerpt(source).unwrap_or_default(),
    };
    if let Some(proof) = &place.passage
        && proof.encoding != passage.encoding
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

fn place_audio(received: &Path, id: &str, rel_path: &str, dir: &Path) -> Result<(), String> {
    if !lan::is_book_id(id) || !lan::is_valid_audio_rel_path(rel_path) {
        return Err("The name of the recording is not valid.".into());
    }
    let target = dir.join(id).join(rel_path);
    let tmp = target.with_extension("lan.tmp");
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if std::fs::rename(received, &tmp).is_err() {
        // Another disk.
        std::fs::copy(received, &tmp).map_err(|e| e.to_string())?;
    }
    atomic_replace_file(&tmp, &target).map_err(|e| e.to_string())
}

/// Check a received book and copy it into the Library's folder.
fn add_book(
    offer: &Offer,
    received: &Path,
    staging: &Path,
    books_dir: &Path,
    errors: &mut Vec<String>,
) -> Option<crate::books::Imported> {
    let named = staging.join(&offer.id).join(safe_filename(offer));
    let ready = std::fs::create_dir_all(staging.join(&offer.id))
        .and_then(|()| match std::fs::rename(received, &named) {
            Ok(()) => Ok(()),
            // Another disk.
            Err(_) => std::fs::copy(received, &named).map(|_| ()),
        })
        .map_err(|e| e.to_string())
        .and_then(|()| {
            hanstat_reading_core::epub::Epub::open_bounded(
                &named,
                Default::default(),
                Default::default(),
            )
            .map(|_| ())
        })
        .and_then(|()| crate::books::import(books_dir, &named, Some(&offer.id)));
    let _ = std::fs::remove_dir_all(staging.join(&offer.id));
    ready
        .map_err(|e| errors.push(format!("{}: {e}", offer.title)))
        .ok()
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

fn copy_exact(reader: &mut impl Read, writer: &mut impl Write, bytes: u64) -> io::Result<()> {
    if io::copy(&mut reader.take(bytes), writer)? != bytes {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Book transfer ended early.",
        ));
    }
    Ok(())
}

#[test]
fn review_lan_exchange_with_two_stores_and_legacy_peer() {
    use hanstat_review::day::Today;
    use hanstat_review::memory::Models;
    use hanstat_review::own::Own;
    use hanstat_review::rules::Decks;
    use hanstat_review::schedule;
    use hanstat_review::store::{Card, Note, Review, Store};
    use hanstat_review::sync;
    use std::sync::mpsc;

    struct Pipe {
        rx: mpsc::Receiver<Vec<u8>>,
        tx: mpsc::Sender<Vec<u8>>,
        buf: Vec<u8>,
        pos: usize,
    }
    impl Read for Pipe {
        fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
            if self.pos >= self.buf.len() {
                self.buf = self
                    .rx
                    .recv()
                    .map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?;
                self.pos = 0;
            }
            let n = dst.len().min(self.buf.len() - self.pos);
            dst[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }
    impl Write for Pipe {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.tx
                .send(b.to_vec())
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let mut a = Store::open(&dir_a.path().join("review.db")).unwrap();
    let mut b = Store::open(&dir_b.path().join("review.db")).unwrap();

    // Legacy peer (mask == 0) sends nothing and leaves stores untouched.
    let (tx1, rx2) = mpsc::channel();
    let (_tx2, rx1) = mpsc::channel();
    let mut s_legacy = Pipe {
        rx: rx1,
        tx: tx1,
        buf: vec![],
        pos: 0,
    };
    let legacy = sync::exchange_lan(&mut a, dir_a.path(), 0, true, &mut s_legacy).unwrap();
    assert!(!legacy.any());
    assert!(rx2.try_recv().is_err());

    // Seed a shared card + PNG media on A, sync once to B, then study offline on both.
    let png = b"\x89PNG\r\n\x1a\nlan-test-image";
    let (card_id, media_hash) = a
        .quietly(|act| {
            let deck = act.add_deck("Deck", None, Some(hanstat_reading_core::lang::Lang::Zh))?;
            let kind = Own::Word.ready(act)?;
            let stored = hanstat_review::media::put(act, &dir_a.path().join("m"), "pic.png", png)?;
            let mut note = Note::new(
                kind.id,
                Some(hanstat_reading_core::lang::Lang::Zh),
                vec![
                    "水".into(),
                    "shuǐ".into(),
                    "water".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    "<img src=\"pic.png\">".into(),
                    String::new(),
                ],
            );
            note.media.insert("pic.png".into(), stored.hash.clone());
            act.put_note(note.clone())?;
            let card = Card::new(note.id, 0, deck.id);
            act.put_card(&card)?;
            Ok((card.id, stored.hash))
        })
        .unwrap();

    let run_exchange = |a: &mut Store, b: &mut Store, media_a: &Path, media_b: &Path| {
        let (tx1, rx2) = mpsc::channel();
        let (tx2, rx1) = mpsc::channel();
        let mut pa = Pipe {
            rx: rx1,
            tx: tx1,
            buf: vec![],
            pos: 0,
        };
        let mut pb = Pipe {
            rx: rx2,
            tx: tx2,
            buf: vec![],
            pos: 0,
        };
        let mb = media_b.to_path_buf();
        std::thread::scope(|s| {
            let h = s.spawn(move || sync::exchange_lan(b, &mb, 3, false, &mut pb).unwrap());
            let oa = sync::exchange_lan(a, media_a, 3, true, &mut pa).unwrap();
            let ob = h.join().unwrap();
            (oa, ob)
        })
    };

    let ma = dir_a.path().join("m");
    let mb = dir_b.path().join("m");
    let (_, ob) = run_exchange(&mut a, &mut b, &ma, &mb);
    assert_eq!(ob.media_downloaded, 1);
    assert_eq!(
        sync::read_media_bytes(&mb, &media_hash).unwrap().as_deref(),
        Some(&png[..])
    );

    // Study offline on both A and B.
    let answer = |store: &mut Store, at_ms: i64| {
        store
            .act("Answer", |act| {
                let decks = Decks::read(act)?;
                let models = Models::read(act)?;
                let card = Card::read(act, card_id)?.unwrap();
                let note = Note::read(act, card.note)?.unwrap();
                let today = Today::new(at_ms, decks.rules.day_starts, |_| 0);
                let choices = schedule::choices(&decks, models.of(note.lang), &card, &today)?;
                let (after, rev) = schedule::answer(&card, &choices, 3, 1500, &today)?;
                act.answer(&after, &rev)?;
                Ok(())
            })
            .unwrap();
    };
    answer(&mut a, 1_750_000_010_000);
    answer(&mut b, 1_750_086_420_000);

    run_exchange(&mut a, &mut b, &ma, &mb);
    assert_eq!(Review::of_card(&a, card_id).unwrap().len(), 2);
    assert_eq!(Review::of_card(&b, card_id).unwrap().len(), 2);
    assert_eq!(
        Card::read(&a, card_id).unwrap().unwrap().memory,
        Card::read(&b, card_id).unwrap().unwrap().memory
    );
}

#[test]
fn progress_lan_retries_with_real_frames_and_independent_stores() {
    use hanstat_progress::history::Store;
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
    let exchange = |wire: &mut Wire, mask, store: &mut Store| {
        hanstat_progress::exchange::exchange(
            wire,
            true,
            mask,
            &Default::default(),
            true,
            |v| store.apply(v).map_err(|e| e.to_string()),
            |_, _, _| {},
        )
    };
    exchange(&mut wire, 0, &mut desktop).unwrap();
    assert!(wire.outgoing.is_empty());
    assert!(exchange(&mut wire, 4, &mut desktop).is_err());
    // Nothing works at this computer, and a page of the phone is damaged. What
    // comes after it on the connection is still in its place.
    let mut broken = Wire::default();
    for v in [
        json!({"checksum": "a", "data": 5}),
        json!({"done": true}),
        json!({"next": 1}),
    ] {
        write_frame(&mut broken.incoming, &v).unwrap();
    }
    broken.incoming.set_position(0);
    let told = hanstat_progress::exchange::exchange(
        &mut broken,
        true,
        4,
        &Default::default(),
        true,
        |_| Err("no space".to_owned()),
        |_, _, _| {},
    )
    .unwrap();
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("2 parts") && told[0].ends_with("no space"));
    assert_eq!(
        read_frame::<Value>(&mut broken.incoming).unwrap()["next"],
        1
    );
    let mut said = io::Cursor::new(broken.outgoing);
    assert_eq!(read_frame::<Value>(&mut said).unwrap()["done"], true);
    assert_eq!(read_frame::<Value>(&mut said).unwrap()["ack"], "a");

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
        assert!(exchange(&mut wire, 4, &mut desktop).unwrap().is_empty());
        let mut frames = io::Cursor::new(wire.outgoing);
        let mut sent = read_frame::<Value>(&mut frames).unwrap();
        assert!(sent["total"].take().as_u64() > Some(0));
        sent.as_object_mut().unwrap().remove("total");
        assert_eq!(sent, data);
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

/// The next message. Skips the ones that only say that the phone is at work.
pub fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
    loop {
        let mut size = [0; 4];
        input.read_exact(&mut size)?;
        let size = u32::from_be_bytes(size) as usize;
        if size == 0 || size > lan::MAX_FRAME {
            return Err(io::Error::other("Invalid sync message size."));
        }
        let mut bytes = vec![0; size];
        input.read_exact(&mut bytes)?;
        if !bytes.starts_with(b"{\"busy\":") {
            return serde_json::from_slice(&bytes).map_err(io::Error::other);
        }
    }
}

pub fn write_frame(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > lan::MAX_FRAME {
        return Err(io::Error::other("Sync message exceeds the transfer limit."));
    }
    output.write_all(&wire::framed(&bytes))?;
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
pub(super) mod tests_v2;

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::position::BookPosition;
    use hanstat_sync::lan::{
        BookFormat, Choice, DictionaryConfig, DirectionSettings, SettingsChoice, ThemeSettings,
        TypographySettings,
    };
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme};
    use sha2::{Digest, Sha256};

    #[derive(Debug)]
    pub(super) struct PinVerifier {
        pub(super) fingerprint: String,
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
            vocabulary: Some(lan::VocabularyConfig {
                read_books: [desktop_id.clone(), phone_id.clone()]
                    .into_iter()
                    .map(|id| lan::ReadBookSync {
                        id,
                        read: 100,
                        percent: 90,
                        min_count: 10,
                        ..Default::default()
                    })
                    .collect(),
                across: [(
                    "zh".into(),
                    lan::AcrossSync {
                        words: vec!["雾气".into()],
                        meta: lan::AcrossMeta {
                            profiles: 2,
                            min_count: 10,
                            fold: true,
                        },
                    },
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            }),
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
                finished: false,
                progress_bps: None,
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
            analysis: None,
            added_at: 0,
        };

        let input = SessionInput {
            offers: vec![LocalOffer {
                offer,
                path: desktop_book.clone(),
                audio_paths: BTreeMap::from([(
                    "native/0.mp3".to_owned(),
                    desktop_audio_mp3.clone(),
                )]),
                analysis_path: None,
            }],
            settings: desktop_settings.clone(),
            sessions: desktop_sessions.clone(),
            shelf: BTreeMap::from([(desktop_id.clone(), desktop_book)]),
            audio_dir: audio_dir.clone(),
            ..super::tests_v2::input(dir.path())
        };
        let mut input = Some(input);

        let identity = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        let pairing = Pairing::start(
            Ipv4Addr::LOCALHOST,
            &identity,
            lan::DEFAULT_PERSISTENT_PORT,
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
                    analysis: false,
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
                        finished: false,
                        progress_bps: None,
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
                    analysis: None,
                    added_at: 0,
                }],
                download_settings: SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                    dict_order: true,
                    dict_enabled: false,
                    vocabulary: true,
                    // Not offered: dropped from the plan, not an error.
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
                    vocabulary: manifest.settings.vocabulary,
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
                ..Default::default()
            };
            write_frame(&mut stream, &proposal).unwrap();

            let plan: TransferPlan = read_frame(&mut stream).unwrap();
            assert_eq!(plan.download.len(), 1);
            assert_eq!(plan.upload.len(), 1);
            assert!(plan.download_settings.direction && plan.download_settings.typography);
            assert!(plan.download_settings.dict_order && !plan.download_settings.dict_enabled);
            assert_eq!(plan.download_settings.count(), 4);
            assert!(plan.download_settings.vocabulary && plan.upload_settings.vocabulary);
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
                    vocabulary: true,
                    ..Default::default()
                },
                sessions: 1,
                audio_files: 1,
                assets: 0,
                errors: Vec::new(),
                ..Default::default()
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
                Event::Connected { input: give, .. } => {
                    assert!(give.send(Ok(input.take().unwrap())).is_ok());
                }
                Event::Progress(_) | Event::Partial { .. } => {}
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
                            analysis: false,
                        }],
                        download_settings: proposal.download_settings,
                        upload_settings: SettingsChoice {
                            direction: false,
                            typography: false,
                            theme: true,
                            dict_order: false,
                            dict_enabled: false,
                            vocabulary: true,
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
                    assert_eq!(
                        applied.settings.vocabulary.as_ref().unwrap().across["zh"].words,
                        ["雾气"]
                    );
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
                                vocabulary: true,
                                ..Default::default()
                            },
                            sessions: 1,
                            audio_files: 1,
                            assets: 0,
                            errors: Vec::new(),
                            ..Default::default()
                        })
                        .unwrap();
                }
                Event::Done => break,
                Event::Expired => panic!("the code ran out"),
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
                Event::Connected { input: give, .. } => {
                    assert!(give.send(Ok(super::tests_v2::input(dir.path()))).is_ok());
                }
                Event::Progress(_) | Event::Partial { .. } => {}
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
                Event::Expired => panic!("the code ran out"),
                Event::Error(err) => panic!("unexpected manual pairing error: {err}"),
            }
        }
        assert!(got_paired);
        client.join().unwrap();
    }
}

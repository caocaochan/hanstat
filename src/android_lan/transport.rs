use hanstat_reading_core::lan::{
    self, BookOptions, Hello, Manifest, Offer, Passage, Place, Proposal, Receipt, TransferPlan,
};
use qrcodegen::{QrCode, QrCodeEcc};
use rustls::pki_types::PrivatePkcs8KeyDer;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

const QR_LIFETIME: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(90);
const REVIEW_TIMEOUT: Duration = Duration::from_secs(240);

#[derive(Clone)]
pub(super) struct LocalOffer {
    pub offer: Offer,
    pub path: PathBuf,
}

pub(super) enum Event {
    Connected,
    Review {
        proposal: Proposal,
        offered: Vec<Offer>,
    },
    Applying {
        plan: TransferPlan,
        files: Vec<crate::books::Imported>,
        phone: Receipt,
        errors: Vec<String>,
        positions: BTreeMap<String, usize>,
        options: BTreeMap<String, BookOptions>,
    },
    Done,
    Error(String),
}

pub(super) struct Pairing {
    pub qr: QrCode,
    pub code: String,
    pub expires: Instant,
    pub events: mpsc::Receiver<Event>,
    pub review: mpsc::Sender<TransferPlan>,
    pub applied: mpsc::Sender<Receipt>,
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

pub(super) fn addresses() -> Vec<(String, Ipv4Addr)> {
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
        offers: Vec<LocalOffer>,
        shelf: BTreeMap<String, PathBuf>,
        books_dir: PathBuf,
        ctx: eframe::egui::Context,
    ) -> Result<Self, String> {
        let listener =
            TcpListener::bind((ip, 0)).map_err(|e| format!("Cannot listen on {ip}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec![ip.to_string()]).map_err(|e| e.to_string())?;
        let fingerprint = hex(&Sha256::digest(cert.der().as_ref()));
        let tls = rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
            )
            .map_err(|e| e.to_string())?;
        let mut token_bytes = [0; 32];
        getrandom::fill(&mut token_bytes).map_err(|e| e.to_string())?;
        let token = hex(&token_bytes);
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
        std::thread::Builder::new()
            .name("android-lan-sync".into())
            .spawn(move || {
                let report = |event| {
                    if send.send(event).is_ok() {
                        ctx.request_repaint();
                    }
                };
                let result = (|| {
                    let mut stream =
                        authenticate(listener, Arc::new(tls), &token, expires, &worker_control)?;
                    report(Event::Connected);
                    exchange(
                        &mut stream,
                        offers,
                        shelf,
                        &books_dir,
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
            expires,
            events,
            review,
            applied,
            control,
        })
    }
}

type Tls = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

fn authenticate(
    listener: TcpListener,
    config: Arc<rustls::ServerConfig>,
    token: &str,
    expires: Instant,
    control: &Control,
) -> io::Result<Tls> {
    // Close the listening socket as soon as the first valid QR is redeemed.
    while Instant::now() < expires && !control.cancelled.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((socket, _)) => {
                // Winsock can inherit the listener's nonblocking mode.
                socket.set_nonblocking(false)?;
                socket.set_read_timeout(Some(CONNECT_TIMEOUT))?;
                socket.set_write_timeout(Some(CONNECT_TIMEOUT))?;
                // Use a single wall-clock deadline across the complete handshake and hello,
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
                let hello = read_frame::<Hello>(&mut stream);
                finished.store(true, Ordering::Release);
                let _ = finished_tx.send(());
                if hello.is_ok_and(|hello| {
                    hello.version == lan::PROTOCOL_VERSION
                        && Instant::now() < expires
                        && bool::from(token.as_bytes().ct_eq(hello.token.as_bytes()))
                }) && !control.cancelled.load(Ordering::Relaxed)
                {
                    stream.sock.set_read_timeout(Some(REVIEW_TIMEOUT))?;
                    stream.sock.set_write_timeout(Some(TRANSFER_TIMEOUT))?;
                    return Ok(stream);
                }
                *control.socket.lock().unwrap() = None;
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

fn exchange(
    stream: &mut Tls,
    local: Vec<LocalOffer>,
    mut shelf: BTreeMap<String, PathBuf>,
    books_dir: &Path,
    approved: mpsc::Receiver<TransferPlan>,
    applied: mpsc::Receiver<Receipt>,
    report: &impl Fn(Event),
) -> io::Result<()> {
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
    lan::validate_offers(&offers).map_err(io::Error::other)?;
    write_frame(
        stream,
        &Manifest {
            offers: offers.clone(),
        },
    )?;
    let proposal: Proposal = read_frame(stream)?;
    lan::validate_offers(&proposal.upload).map_err(io::Error::other)?;
    lan::select(&offers, &proposal.download).map_err(io::Error::other)?;
    report(Event::Review {
        proposal: proposal.clone(),
        offered: offers.clone(),
    });
    let plan = approved
        .recv_timeout(REVIEW_TIMEOUT)
        .map_err(|_| io::Error::other("Desktop approval expired."))?;
    let downloads = lan::select(&offers, &plan.download).map_err(io::Error::other)?;
    let uploads = lan::select(&proposal.upload, &plan.upload).map_err(io::Error::other)?;
    let paths: BTreeMap<_, _> = local
        .iter()
        .map(|book| (book.offer.id.as_str(), book.path.as_path()))
        .collect();

    // The chosen SHA-256 ID must still identify the local file at send time.
    // Keep an open handle so a replaced pathname can't switch the file during transfer.
    let mut outgoing = Vec::new();
    for (pick, offer) in plan.download.iter().zip(downloads) {
        if pick.file {
            outgoing.push(check_file(paths[offer.id.as_str()], offer)?);
        }
    }
    write_frame(stream, &plan)?;
    stream.sock.set_read_timeout(Some(TRANSFER_TIMEOUT))?;
    for (mut file, bytes) in outgoing {
        copy_exact(&mut file, stream, bytes)?;
        stream.flush()?;
    }
    let phone: Receipt = read_frame(stream)?;
    validate_receipt(&phone, &plan.download)?;

    let staging = tempfile::tempdir()?;
    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut positions = BTreeMap::new();
    let mut options = BTreeMap::new();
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
    report(Event::Applying {
        plan,
        files,
        phone,
        errors,
        positions,
        options,
    });
    let desktop = applied
        .recv_timeout(REVIEW_TIMEOUT)
        .map_err(|_| io::Error::other("Desktop library update expired."))?;
    write_frame(stream, &desktop)?;
    stream.conn.send_close_notify();
    stream.flush()?;
    Ok(())
}

fn read_position(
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

fn validate_receipt(receipt: &Receipt, agreed: &[lan::Choice]) -> io::Result<()> {
    let files: BTreeSet<_> = agreed
        .iter()
        .filter(|pick| pick.file)
        .map(|pick| pick.id.as_str())
        .collect();
    let places: BTreeSet<_> = agreed
        .iter()
        .filter(|pick| pick.place)
        .map(|pick| pick.id.as_str())
        .collect();
    let options: BTreeSet<_> = agreed
        .iter()
        .filter(|pick| pick.options)
        .map(|pick| pick.id.as_str())
        .collect();
    if receipt.stored.len() > files.len()
        || receipt.places.len() > places.len()
        || receipt.options.len() > options.len()
        || receipt.errors.len() > lan::MAX_BOOKS
        || receipt.stored.iter().any(|id| !files.contains(id.as_str()))
        || receipt
            .places
            .iter()
            .any(|id| !places.contains(id.as_str()))
        || receipt
            .options
            .iter()
            .any(|id| !options.contains(id.as_str()))
    {
        return Err(io::Error::other(
            "The phone reported data outside the confirmed transfer.",
        ));
    }
    Ok(())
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

fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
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

fn write_frame(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > lan::MAX_FRAME {
        return Err(io::Error::other("Sync message exceeds the transfer limit."));
    }
    output.write_all(&(bytes.len() as u32).to_be_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

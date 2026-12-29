//! Persistent background TLS 1.3 LAN listener + mDNS advertiser for paired Android devices (Stage 1C+).

use super::mdns;
use super::peers::{DesktopIdentity, PairedPeer, PeerAuth, PeerStore, now_unix};
use super::transport::{self, AppliedTransfer, Event, Progress, Session, SessionInput, Tls};
use hanstat_sync::lan::{self, Hello, Manifest, Offer, Proposal, Receipt, TransferPlan};
use hanstat_sync::lan_wire::{self as wire, SharedPrefs, reason};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// For the first message, also from one that sends a byte now and then.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_CONNECTIONS: usize = 4;

pub enum ServerEvent {
    NeedSnapshot {
        peer: PairedPeer,
        reply: mpsc::Sender<Result<SessionInput, String>>,
    },
    AutoReview {
        peer: PairedPeer,
        proposal: Box<Proposal>,
        offered: Vec<Offer>,
        reply: mpsc::Sender<TransferPlan>,
    },
    Progress {
        peer_id: String,
        progress: Progress,
    },
    /// The connection broke off after these had arrived.
    Partial {
        books: Vec<crate::books::Imported>,
        assets: Vec<lan::AssetOffer>,
    },
    Applying {
        peer_id: String,
        peer_addr: String,
        applied: Box<AppliedTransfer>,
        reply: mpsc::Sender<Receipt>,
    },
    Done {
        peer_id: String,
    },
    Failed {
        peer_id: String,
        error: String,
    },
    /// A phone paired here could not sign in ([`reason`]).
    Refused {
        peer_id: String,
        reason: &'static str,
    },
    RemoteForget {
        peer_id: String,
    },
}

/// What the connections share.
struct Shared {
    tls: Arc<rustls::ServerConfig>,
    desktop_id: String,
    peers: Arc<Mutex<PeerStore>>,
    seen_nonces: Mutex<BTreeMap<String, u64>>,
    stop: AtomicBool,
    open: AtomicUsize,
    next: AtomicUsize,
    /// The open connections, to close them: by number, with the phone once it
    /// has signed in.
    sockets: Mutex<HashMap<usize, (Option<String>, TcpStream)>>,
    tx: mpsc::Sender<ServerEvent>,
    repaint: crate::Repaint,
}

impl Shared {
    fn tell(&self, event: ServerEvent) {
        if self.tx.send(event).is_ok() {
            (self.repaint)();
        }
    }

    /// Close the connections of a phone, except `but`. All for None.
    fn close(&self, peer: Option<&str>, but: Option<usize>) {
        for (n, (id, socket)) in self.sockets.lock().unwrap().iter() {
            if Some(*n) != but && (peer.is_none() || id.as_deref() == peer) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}

pub struct PersistentServer {
    pub port: u16,
    pub events: mpsc::Receiver<ServerEvent>,
    shared: Arc<Shared>,
    _mdns: mdns::Advertiser,
}

impl PersistentServer {
    pub fn start(
        identity: DesktopIdentity,
        peers: Arc<Mutex<PeerStore>>,
        repaint: crate::Repaint,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, lan::DEFAULT_PERSISTENT_PORT))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))
            .map_err(|e| format!("Cannot start persistent LAN sync listener: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let tls = identity.tls_config()?;
        let desktop_id = identity.device_id.clone();
        let mdns_adv = mdns::Advertiser::start(desktop_id.clone(), port);

        let (tx, events) = mpsc::channel();
        let shared = Arc::new(Shared {
            tls,
            desktop_id,
            peers,
            seen_nonces: Mutex::default(),
            stop: AtomicBool::new(false),
            open: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            sockets: Mutex::default(),
            tx,
            repaint,
        });
        let accepting = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("yedu-persistent-lan".into())
            .spawn(move || {
                while !accepting.stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((socket, addr)) => accept(&accepting, socket, addr.ip()),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(80));
                        }
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(250));
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            port,
            events,
            shared,
            _mdns: mdns_adv,
        })
    }

    /// Stop the sync with one phone, or all.
    pub fn cancel(&self, peer: Option<&str>) {
        self.shared.close(peer, None);
    }
}

impl Drop for PersistentServer {
    /// Never waits for the threads: this runs on the window's thread.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.close(None, None);
    }
}

fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

fn accept(shared: &Arc<Shared>, socket: TcpStream, ip: IpAddr) {
    if !is_allowed_lan_ip(ip) || shared.open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
        return;
    }
    let Ok(copy) = socket.try_clone() else { return };
    let n = shared.next.fetch_add(1, Ordering::Relaxed);
    shared.open.fetch_add(1, Ordering::Relaxed);
    shared.sockets.lock().unwrap().insert(n, (None, copy));
    let own = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("yedu-lan-sync".into())
        .spawn(move || {
            /// Also after a panic.
            struct Close(Arc<Shared>, usize);
            impl Drop for Close {
                fn drop(&mut self) {
                    self.0.open.fetch_sub(1, Ordering::Relaxed);
                    if let Ok(mut sockets) = self.0.sockets.lock() {
                        sockets.remove(&self.1);
                    }
                }
            }
            let close = Close(own, n);
            let _ = handle_connection(&close.0, n, socket, ip.to_string());
        });
    if spawned.is_err() {
        shared.open.fetch_sub(1, Ordering::Relaxed);
        shared.sockets.lock().unwrap().remove(&n);
    }
}

fn say_and_close(stream: &mut Tls, message: &Manifest) {
    let _ = transport::write_frame(stream, message);
    stream.conn.send_close_notify();
    let _ = io::Write::flush(stream);
}

fn handle_connection(
    shared: &Shared,
    number: usize,
    socket: TcpStream,
    peer_addr: String,
) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    // Many short messages that each wait for an answer.
    let _ = socket.set_nodelay(true);
    socket.set_read_timeout(Some(HANDSHAKE_LIMIT))?;
    socket.set_write_timeout(Some(HANDSHAKE_LIMIT))?;
    let deadline = transport::Deadline::new(&socket, HANDSHAKE_LIMIT)?;
    let conn = rustls::ServerConnection::new(Arc::clone(&shared.tls)).map_err(io::Error::other)?;
    let mut stream = Tls::new(conn, socket);
    let hello: Hello = transport::read_frame(&mut stream)?;
    let new = wire::is_new(&hello);
    // An old phone would take any answer for an empty library.
    let refusal = |reason: &str| Manifest {
        wire: wire::WIRE,
        rejected: Some(reason.to_owned()),
        sent_at: transport::now_ms(),
        app: transport::app_version(),
        ..Default::default()
    };

    let auth = shared.peers.lock().unwrap().verify_hello(
        &hello,
        &shared.desktop_id,
        now_unix(),
        &mut shared.seen_nonces.lock().unwrap(),
    );
    drop(deadline);
    let peer = match auth {
        PeerAuth::Authenticated(peer) => *peer,
        PeerAuth::Forget(_) | PeerAuth::Revoked => {
            if let PeerAuth::Forget(peer_id) = auth {
                shared.tell(ServerEvent::RemoteForget { peer_id });
            }
            say_and_close(
                &mut stream,
                &Manifest {
                    revoked: true,
                    ..Default::default()
                },
            );
            return Ok(());
        }
        PeerAuth::Rejected(reason) => {
            let known = hello.peer_id.filter(|id| {
                let peers = shared.peers.lock().unwrap();
                peers.active_peers().iter().any(|p| p.id == *id)
            });
            if let Some(peer_id) = known {
                shared.tell(ServerEvent::Refused { peer_id, reason });
            }
            if new {
                say_and_close(&mut stream, &refusal(reason));
            }
            return Ok(());
        }
    };
    if let Some(entry) = shared.sockets.lock().unwrap().get_mut(&number) {
        entry.0 = Some(peer.id.clone());
    }
    // A phone that comes back has given up its earlier connection.
    shared.close(Some(&peer.id), Some(number));
    stream.sock.set_read_timeout(Some(EXCHANGE_TIMEOUT))?;
    stream.sock.set_write_timeout(Some(EXCHANGE_TIMEOUT))?;

    // One sync at a time, also with Dropbox and a phone that is being paired.
    let start = Instant::now();
    let mut said = Instant::now();
    let _turn = loop {
        if let Some(turn) = transport::Turn::try_take() {
            break turn;
        }
        if start.elapsed() > Duration::from_secs(if new { 900 } else { 60 }) {
            if new {
                say_and_close(&mut stream, &refusal(reason::BUSY));
            }
            return Ok(());
        }
        if new && said.elapsed() > Duration::from_secs(5) {
            wire::write_busy(&mut stream, "waiting")?;
            said = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    // The choices may have changed on either device since the last sync.
    let peer = shared
        .peers
        .lock()
        .unwrap()
        .share_prefs(&peer.id, &hello)
        .unwrap_or(peer);

    let (give, input) = mpsc::channel();
    let (plan_tx, approved) = mpsc::channel();
    let (receipt_tx, applied) = mpsc::channel();
    shared.tell(ServerEvent::NeedSnapshot {
        peer: peer.clone(),
        reply: give,
    });
    let report = |event: Event| match event {
        Event::Review { proposal, offered } => shared.tell(ServerEvent::AutoReview {
            peer: peer.clone(),
            proposal,
            offered,
            reply: plan_tx.clone(),
        }),
        Event::Applying(applied) => shared.tell(ServerEvent::Applying {
            peer_id: peer.id.clone(),
            peer_addr: peer_addr.clone(),
            applied,
            reply: receipt_tx.clone(),
        }),
        Event::Progress(progress) => shared.tell(ServerEvent::Progress {
            peer_id: peer.id.clone(),
            progress,
        }),
        Event::Partial { books, assets } => shared.tell(ServerEvent::Partial { books, assets }),
        Event::Connected { .. }
        | Event::Paired(_)
        | Event::Done
        | Event::Expired
        | Event::Error(_) => {}
    };
    let session = Session {
        wire: hello.wire,
        covers: hello.covers,
        input,
        approved,
        applied,
        grant: None,
        shared: new.then_some(SharedPrefs {
            prefs: peer.prefs,
            at: peer.prefs_at,
        }),
        differed: peer.differed,
    };
    let result = transport::exchange(&mut stream, session, &report);
    if !shared.stop.load(Ordering::Relaxed) {
        shared.tell(match &result {
            Ok(()) => ServerEvent::Done { peer_id: peer.id },
            Err(e) => ServerEvent::Failed {
                peer_id: peer.id,
                error: transport::plain_error(e),
            },
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::peers::hmac_sha256_hex;
    use super::super::transport::tests_v2::{Phone, connect, input};
    use super::*;
    use hanstat_sync::lan::PeerSyncPrefs;

    struct Desk {
        shared: Arc<Shared>,
        events: mpsc::Receiver<ServerEvent>,
        port: u16,
        fingerprint: String,
        dir: tempfile::TempDir,
    }

    /// The server on the loopback address only, with two paired phones.
    fn desk() -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let identity = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        let mut peers = PeerStore::load_in(dir.path());
        for id in ["one", "two"] {
            peers
                .register(
                    id.into(),
                    id.into(),
                    "a".repeat(64),
                    String::new(),
                    SharedPrefs::default(),
                    (0, String::new()),
                )
                .unwrap();
        }
        let (tx, events) = mpsc::channel();
        let shared = Arc::new(Shared {
            tls: identity.tls_config().unwrap(),
            desktop_id: identity.device_id.clone(),
            peers: Arc::new(Mutex::new(peers)),
            seen_nonces: Mutex::default(),
            stop: AtomicBool::new(false),
            open: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            sockets: Mutex::default(),
            tx,
            repaint: crate::noop_repaint(),
        });
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let own = Arc::clone(&shared);
        std::thread::spawn(move || {
            while let Ok((socket, addr)) = listener.accept() {
                accept(&own, socket, addr.ip());
            }
        });
        Desk {
            shared,
            events,
            port,
            fingerprint: identity.fingerprint.clone(),
            dir,
        }
    }

    impl Desk {
        fn sign_in(&self, id: &str, nonce: u8, wire: u32, clock_off: u64) -> Phone {
            let nonce = format!("{nonce:032}");
            let now = now_unix() + clock_off;
            let desk = &self.shared.desktop_id;
            let payload = lan::persistent_auth_message("sync", id, desk, now, &nonce);
            let hello = Hello {
                version: lan::PROTOCOL_VERSION,
                peer_id: Some(id.into()),
                timestamp: Some(now),
                nonce: Some(nonce),
                auth_mac: Some(hmac_sha256_hex(
                    "a".repeat(64).as_bytes(),
                    payload.as_bytes(),
                )),
                auto_sync: true,
                wire,
                prefs: (wire > 0).then(|| PeerSyncPrefs {
                    dict_bundles: true,
                    ..Default::default()
                }),
                prefs_at: 5,
                ..Default::default()
            };
            let mut phone = connect(self.port, &self.fingerprint);
            transport::write_frame(&mut phone, &hello).unwrap();
            phone
        }
        fn next(&self) -> ServerEvent {
            loop {
                match self.events.recv_timeout(Duration::from_secs(20)).unwrap() {
                    ServerEvent::Progress { .. } => {}
                    e => return e,
                }
            }
        }
        /// Answer for one sync until it ends.
        fn finish(&self, id: &str, reply: mpsc::Sender<Result<SessionInput, String>>) {
            reply.send(Ok(input(self.dir.path()))).unwrap();
            let ServerEvent::AutoReview { reply, .. } = self.next() else {
                panic!()
            };
            reply.send(TransferPlan::default()).unwrap();
            let ServerEvent::Applying { reply, .. } = self.next() else {
                panic!()
            };
            reply.send(Receipt::default()).unwrap();
            assert!(matches!(self.next(), ServerEvent::Done { peer_id } if peer_id == id));
        }
        fn snapshot(&self, id: &str) -> mpsc::Sender<Result<SessionInput, String>> {
            let ServerEvent::NeedSnapshot { peer, reply } = self.next() else {
                panic!()
            };
            assert_eq!(peer.id, id);
            reply
        }
    }

    fn sync(mut phone: Phone) -> Manifest {
        let (manifest, _): (Manifest, _) = wire::read_parts(&mut phone).unwrap();
        wire::write_parts(&mut phone, Proposal::default()).unwrap();
        let (_, _): (TransferPlan, _) = wire::read_parts(&mut phone).unwrap();
        wire::write(&mut phone, &Receipt::default()).unwrap();
        let _: Receipt = wire::read(&mut phone).unwrap();
        manifest
    }

    #[test]
    fn two_phones_wait_for_each_other_and_a_wrong_clock_is_told() {
        let desk = desk();
        let one = desk.sign_in("one", 1, wire::WIRE, 0);
        let reply = desk.snapshot("one");
        // The second one comes while the first is at it.
        let two = desk.sign_in("two", 2, wire::WIRE, 0);
        std::thread::sleep(Duration::from_millis(600));
        for e in desk.events.try_iter() {
            match e {
                ServerEvent::Progress { .. } => {}
                ServerEvent::Failed { peer_id, error } => panic!("{peer_id}: {error}"),
                ServerEvent::Refused { peer_id, reason } => panic!("{peer_id}: {reason}"),
                ServerEvent::NeedSnapshot { peer, .. } => panic!("{} came in between", peer.id),
                _ => panic!("another event"),
            }
        }
        let one = std::thread::spawn(move || sync(one));
        desk.finish("one", reply);
        // The choices of the phone were newer.
        let manifest = one.join().unwrap();
        assert_eq!(
            (manifest.prefs_at, manifest.prefs.unwrap().dict_bundles),
            (5, true)
        );
        let two = std::thread::spawn(move || sync(two));
        let reply = desk.snapshot("two");
        desk.finish("two", reply);
        two.join().unwrap();

        // A phone whose clock is an hour ahead hears why.
        let mut late = desk.sign_in("one", 3, wire::WIRE, 3_600);
        let no: Manifest = wire::read(&mut late).unwrap();
        assert_eq!(no.rejected.as_deref(), Some(reason::CLOCK));
        assert!(matches!(
            desk.next(),
            ServerEvent::Refused {
                reason: reason::CLOCK,
                ..
            }
        ));
        // An older one would take an answer for an empty library.
        let mut late = desk.sign_in("one", 4, 0, 3_600);
        assert!(wire::read::<Manifest>(&mut late).is_err());
        desk.next();
        // One that is not paired is no news here.
        let mut unknown = desk.sign_in("three", 5, wire::WIRE, 0);
        let no: Manifest = wire::read(&mut unknown).unwrap();
        assert_eq!(no.rejected.as_deref(), Some(reason::UNKNOWN));
        assert!(desk.events.try_recv().is_err());

        // A phone that comes back takes the place of its lost connection.
        let lost = desk.sign_in("one", 6, wire::WIRE, 0);
        let _reply = desk.snapshot("one");
        let again = desk.sign_in("one", 7, wire::WIRE, 0);
        let again = std::thread::spawn(move || sync(again));
        assert!(matches!(desk.next(), ServerEvent::Failed { .. }));
        let reply = desk.snapshot("one");
        desk.finish("one", reply);
        again.join().unwrap();
        drop(lost);
    }
}

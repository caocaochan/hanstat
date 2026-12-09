//! Persistent background TLS 1.3 LAN listener + mDNS advertiser for paired Android devices (Stage 1C+).

use super::mdns;
use super::peers::{DesktopIdentity, PairedPeer, PeerAuth, PeerStore, now_unix};
use super::transport::{self, AppliedTransfer, Event, SessionInput, Tls};
use hanstat_reading_core::lan::{self, Hello, Manifest, Offer, Proposal, Receipt, TransferPlan};
use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(7);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(90);

pub(crate) enum ServerEvent {
    NeedSnapshot {
        peer: PairedPeer,
        reply: mpsc::Sender<SessionInput>,
    },
    AutoReview {
        peer: PairedPeer,
        proposal: Box<Proposal>,
        offered: Vec<Offer>,
        reply: mpsc::Sender<TransferPlan>,
    },
    Applying {
        peer_id: String,
        peer_addr: String,
        applied: Box<AppliedTransfer>,
        reply: mpsc::Sender<Receipt>,
    },
    RemoteForget {
        peer_id: String,
    },
    Status(String),
}

pub(crate) struct PersistentServer {
    pub port: u16,
    pub events: mpsc::Receiver<ServerEvent>,
    stop: Arc<AtomicBool>,
    _mdns: mdns::Advertiser,
    handle: Option<JoinHandle<()>>,
}

impl PersistentServer {
    pub fn start(
        identity: DesktopIdentity,
        peers: Arc<Mutex<PeerStore>>,
        ctx: eframe::egui::Context,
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
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let peers_worker = Arc::clone(&peers);
        let handle = std::thread::Builder::new()
            .name("yedu-persistent-lan".into())
            .spawn(move || {
                let mut seen_nonces = BTreeMap::new();
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((socket, addr)) => {
                            if !is_allowed_lan_ip(addr.ip()) {
                                continue;
                            }
                            let _ = handle_connection(
                                socket,
                                addr.ip().to_string(),
                                &tls,
                                &desktop_id,
                                &peers_worker,
                                &mut seen_nonces,
                                &tx,
                                &ctx,
                            );
                        }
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
            stop,
            _mdns: mdns_adv,
            handle: Some(handle),
        })
    }
}

impl Drop for PersistentServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_connection(
    socket: TcpStream,
    peer_addr: String,
    tls: &Arc<rustls::ServerConfig>,
    desktop_id: &str,
    peers: &Arc<Mutex<PeerStore>>,
    seen_nonces: &mut BTreeMap<String, u64>,
    tx: &mpsc::Sender<ServerEvent>,
    ctx: &eframe::egui::Context,
) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    socket.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let conn = rustls::ServerConnection::new(Arc::clone(tls)).map_err(io::Error::other)?;
    let mut stream = Tls::new(conn, socket);
    let hello: Hello = transport::read_frame(&mut stream)?;

    let auth = {
        let store = peers.lock().unwrap();
        store.verify_hello(&hello, desktop_id, now_unix(), seen_nonces)
    };
    let peer = match auth {
        PeerAuth::Authenticated(peer) => peer,
        PeerAuth::Revoked => {
            let _ = transport::write_frame(
                &mut stream,
                &Manifest {
                    revoked: true,
                    ..Default::default()
                },
            );
            stream.conn.send_close_notify();
            let _ = std::io::Write::flush(&mut stream);
            return Ok(());
        }
        PeerAuth::Forget(peer_id) => {
            let _ = tx.send(ServerEvent::RemoteForget { peer_id });
            ctx.request_repaint();
            let _ = transport::write_frame(
                &mut stream,
                &Manifest {
                    revoked: true,
                    ..Default::default()
                },
            );
            stream.conn.send_close_notify();
            let _ = std::io::Write::flush(&mut stream);
            return Ok(());
        }
        PeerAuth::Rejected(_) => return Ok(()),
    };

    stream.sock.set_read_timeout(Some(EXCHANGE_TIMEOUT))?;
    stream.sock.set_write_timeout(Some(EXCHANGE_TIMEOUT))?;

    let (snap_tx, snap_rx) = mpsc::channel();
    if tx
        .send(ServerEvent::NeedSnapshot {
            peer: peer.clone(),
            reply: snap_tx,
        })
        .is_err()
    {
        return Ok(());
    }
    ctx.request_repaint();
    let input = snap_rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| io::Error::other("Desktop busy."))?;

    let (plan_tx, plan_rx) = mpsc::channel();
    let (receipt_tx, receipt_rx) = mpsc::channel();
    let peer_for_report = peer.clone();
    let peer_addr_copy = peer_addr.clone();
    let report = |event: Event| match event {
        Event::Review { proposal, offered } => {
            let _ = tx.send(ServerEvent::AutoReview {
                peer: peer_for_report.clone(),
                proposal,
                offered,
                reply: plan_tx.clone(),
            });
            ctx.request_repaint();
        }
        Event::Applying(applied) => {
            let _ = tx.send(ServerEvent::Applying {
                peer_id: peer_for_report.id.clone(),
                peer_addr: peer_addr_copy.clone(),
                applied,
                reply: receipt_tx.clone(),
            });
            ctx.request_repaint();
        }
        Event::Connected | Event::Paired(_) | Event::Done => {}
        Event::Error(err) => {
            let _ = tx.send(ServerEvent::Status(format!(
                "{}: {err}",
                peer_for_report.name
            )));
            ctx.request_repaint();
        }
    };

    let result = transport::exchange(&mut stream, input, plan_rx, receipt_rx, &report);
    if result.is_ok() {
        let _ = tx.send(ServerEvent::Status(format!("Synced with {}", peer.name)));
        ctx.request_repaint();
    }
    result
}

//! Minimal pure-Rust RFC 6762 / 6763 mDNS responder & announcer for `_yedu._tcp.local.`.
//!
//! Advertises ONLY the desktop's opaque `device_id`, protocol version, listening port,
//! and active private IPv4 addresses—never book titles, tokens, or personal data.

use hanstat_reading_core::lan::{MDNS_PAIR_SERVICE_TYPE, MDNS_SERVICE_TYPE, PROTOCOL_VERSION};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(20);
const PAIR_ANNOUNCE_INTERVAL: Duration = Duration::from_secs(3);
const TTL_SECONDS: u32 = 120;
const PAIR_TTL_SECONDS: u32 = 60;

pub struct Advertiser {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Advertiser {
    pub fn start(device_id: String, port: u16) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("yedu-mdns".into())
            .spawn(move || run_mdns(&device_id, port, &stop_flag))
            .ok();
        Self { stop, handle }
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Short-lived mDNS advertiser for `_yedu-pair._tcp.local.` while a manual/QR pairing window is open.
pub struct PairingAdvertiser {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PairingAdvertiser {
    pub fn start(
        bind_ip: Ipv4Addr,
        device_id: String,
        device_name: String,
        port: u16,
        session_tag: String,
    ) -> Self {
        if bind_ip.is_loopback() {
            return Self {
                stop: Arc::new(AtomicBool::new(true)),
                handle: None,
            };
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("yedu-mdns-pair".into())
            .spawn(move || {
                run_pair_mdns(
                    bind_ip,
                    &device_id,
                    &device_name,
                    port,
                    &session_tag,
                    &stop_flag,
                );
            })
            .ok();
        Self { stop, handle }
    }
}

impl Drop for PairingAdvertiser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct PairService<'a> {
    bind_ip: Ipv4Addr,
    device_id: &'a str,
    device_name: &'a str,
    port: u16,
    session_tag: &'a str,
}

fn send_pair_announcement(socket: &UdpSocket, dest: SocketAddrV4, svc: &PairService<'_>, ttl: u32) {
    let mut ips = vec![svc.bind_ip];
    for ip in private_ipv4s() {
        if ip != svc.bind_ip {
            ips.push(ip);
        }
    }
    let pkt = build_pair_announcement(
        svc.device_id,
        svc.device_name,
        svc.port,
        svc.session_tag,
        &ips,
        ttl,
    );
    let mut sent_any = false;
    for &ip in &ips {
        if let Ok(tx) = UdpSocket::bind(SocketAddrV4::new(ip, 0)) {
            let _ = tx.set_multicast_ttl_v4(255);
            if tx.send_to(&pkt, dest).is_ok() {
                sent_any = true;
            }
        }
    }
    if !sent_any {
        let _ = socket.send_to(&pkt, dest);
    }
}

fn run_pair_mdns(
    bind_ip: Ipv4Addr,
    device_id: &str,
    device_name: &str,
    port: u16,
    session_tag: &str,
    stop: &AtomicBool,
) {
    let svc = PairService {
        bind_ip,
        device_id,
        device_name,
        port,
        session_tag,
    };
    let dest = SocketAddrV4::new(MDNS_ADDR, MDNS_PORT);
    let (socket, listening) =
        match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT)) {
            Ok(sock) => {
                let _ = sock.join_multicast_v4(&MDNS_ADDR, &bind_ip);
                let _ = sock.join_multicast_v4(&MDNS_ADDR, &Ipv4Addr::UNSPECIFIED);
                let _ = sock.set_multicast_ttl_v4(255);
                let _ = sock.set_read_timeout(Some(Duration::from_millis(300)));
                (sock, true)
            }
            Err(_) => match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) {
                Ok(sock) => {
                    let _ = sock.set_multicast_ttl_v4(255);
                    (sock, false)
                }
                Err(_) => return,
            },
        };

    let mut last_announce = Instant::now() - PAIR_ANNOUNCE_INTERVAL;
    let mut buf = [0u8; 1500];
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now.duration_since(last_announce) >= PAIR_ANNOUNCE_INTERVAL {
            send_pair_announcement(&socket, dest, &svc, PAIR_TTL_SECONDS);
            last_announce = now;
        }
        if listening {
            if let Ok((n, _)) = socket.recv_from(&mut buf)
                && is_yedu_pair_query(&buf[..n])
            {
                send_pair_announcement(&socket, dest, &svc, PAIR_TTL_SECONDS);
            }
        } else {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    send_pair_announcement(&socket, dest, &svc, 0);
}

fn send_announcement_on_all_interfaces(
    socket: &UdpSocket,
    dest: SocketAddrV4,
    device_id: &str,
    port: u16,
    ttl: u32,
) {
    let ips = private_ipv4s();
    if ips.is_empty() {
        return;
    }
    let mut sent_any = false;
    for &ip in &ips {
        // Advertise this interface's own IP first (followed by other private LAN IPs)
        // and send the multicast packet explicitly out this interface so an active VPN
        // default route does not swallow LAN mDNS packets.
        let mut ordered = Vec::with_capacity(ips.len());
        ordered.push(ip);
        for &other in &ips {
            if other != ip {
                ordered.push(other);
            }
        }
        let pkt = build_announcement(device_id, port, &ordered, ttl);
        // Binding an ephemeral UDP socket to `ip` forces the OS to transmit multicast
        // packets out that specific LAN interface rather than a VPN default route.
        if let Ok(tx) = UdpSocket::bind(SocketAddrV4::new(ip, 0)) {
            let _ = tx.set_multicast_ttl_v4(255);
            if tx.send_to(&pkt, dest).is_ok() {
                sent_any = true;
            }
        }
    }
    if !sent_any {
        let pkt = build_announcement(device_id, port, &ips, ttl);
        let _ = socket.send_to(&pkt, dest);
    }
}

fn run_mdns(device_id: &str, port: u16, stop: &AtomicBool) {
    let dest = SocketAddrV4::new(MDNS_ADDR, MDNS_PORT);
    // Try listening on UDP 5353 to answer active queries; if the OS mDNS daemon holds it
    // exclusively, fall back to unsolicited multicast announcements from an ephemeral port.
    let (socket, listening) =
        match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT)) {
            Ok(sock) => {
                for ip in private_ipv4s() {
                    let _ = sock.join_multicast_v4(&MDNS_ADDR, &ip);
                }
                let _ = sock.join_multicast_v4(&MDNS_ADDR, &Ipv4Addr::UNSPECIFIED);
                let _ = sock.set_multicast_ttl_v4(255);
                let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
                (sock, true)
            }
            Err(_) => match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) {
                Ok(sock) => {
                    let _ = sock.set_multicast_ttl_v4(255);
                    (sock, false)
                }
                Err(_) => return,
            },
        };

    let mut last_announce = Instant::now() - ANNOUNCE_INTERVAL;
    let mut buf = [0u8; 1500];
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now.duration_since(last_announce) >= ANNOUNCE_INTERVAL {
            send_announcement_on_all_interfaces(&socket, dest, device_id, port, TTL_SECONDS);
            last_announce = now;
        }
        if listening {
            if let Ok((n, _)) = socket.recv_from(&mut buf)
                && is_yedu_query(&buf[..n], device_id)
            {
                send_announcement_on_all_interfaces(&socket, dest, device_id, port, TTL_SECONDS);
            }
        } else {
            std::thread::sleep(Duration::from_millis(400));
        }
    }
    // Send goodbye packet (TTL = 0) so Android's NsdManager drops the service promptly.
    send_announcement_on_all_interfaces(&socket, dest, device_id, port, 0);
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

fn private_ipv4s() -> Vec<Ipv4Addr> {
    let mut physical = Vec::new();
    let mut virtual_ips = Vec::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let std::net::IpAddr::V4(ip) = iface.ip()
            && ip.is_private()
        {
            if is_virtual_or_vpn_iface(&iface.name) {
                virtual_ips.push(ip);
            } else {
                physical.push(ip);
            }
        }
    }
    physical.sort();
    physical.dedup();
    if !physical.is_empty() {
        return physical;
    }
    virtual_ips.sort();
    virtual_ips.dedup();
    virtual_ips
}

fn encode_dns_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

fn push_rr(out: &mut Vec<u8>, name: &str, rtype: u16, class: u16, ttl: u32, rdata: &[u8]) {
    encode_dns_name(out, name);
    out.extend_from_slice(&rtype.to_be_bytes());
    out.extend_from_slice(&class.to_be_bytes());
    out.extend_from_slice(&ttl.to_be_bytes());
    out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(rdata);
}

/// Build an RFC 6762 DNS-SD announcement packet containing PTR, SRV, TXT, and A records.
pub fn build_announcement(device_id: &str, port: u16, ips: &[Ipv4Addr], ttl: u32) -> Vec<u8> {
    let short_id: String = device_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    let instance = format!("yedu-{short_id}.{MDNS_SERVICE_TYPE}");
    let host = format!("yedu-{short_id}.local.");

    let answer_count = (3 + ips.len()) as u16;
    let mut pkt = Vec::with_capacity(256);
    // DNS Header: ID=0, Flags=0x8400 (Response + Authoritative), QD=0, AN=answer_count, NS=0, AR=0
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&answer_count.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());

    // 1. PTR: _yedu._tcp.local. -> <instance>
    let mut ptr_data = Vec::new();
    encode_dns_name(&mut ptr_data, &instance);
    push_rr(&mut pkt, MDNS_SERVICE_TYPE, 12, 0x0001, ttl, &ptr_data);

    // 2. SRV: <instance> -> priority=0, weight=0, port, target=<host> (cache-flush bit 0x8001)
    let mut srv_data = Vec::new();
    srv_data.extend_from_slice(&0u16.to_be_bytes());
    srv_data.extend_from_slice(&0u16.to_be_bytes());
    srv_data.extend_from_slice(&port.to_be_bytes());
    encode_dns_name(&mut srv_data, &host);
    push_rr(&mut pkt, &instance, 33, 0x8001, ttl, &srv_data);

    // 3. TXT: id=<device_id>, v=<PROTOCOL_VERSION>
    let mut txt_data = Vec::new();
    let id_kv = format!("id={device_id}");
    let v_kv = format!("v={PROTOCOL_VERSION}");
    for kv in [id_kv.as_bytes(), v_kv.as_bytes()] {
        if kv.len() <= 255 {
            txt_data.push(kv.len() as u8);
            txt_data.extend_from_slice(kv);
        }
    }
    push_rr(&mut pkt, &instance, 16, 0x8001, ttl, &txt_data);

    // 4. A records for each private IPv4 interface
    for ip in ips {
        push_rr(&mut pkt, &host, 1, 0x8001, ttl, &ip.octets());
    }
    pkt
}

/// Build an RFC 6762 DNS-SD announcement for `_yedu-pair._tcp.local.` during an active pairing window.
pub fn build_pair_announcement(
    device_id: &str,
    device_name: &str,
    port: u16,
    session_tag: &str,
    ips: &[Ipv4Addr],
    ttl: u32,
) -> Vec<u8> {
    let tag: String = session_tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let tag = if tag.is_empty() { "pair" } else { tag.as_str() };
    let instance = format!("yedu-pair-{tag}.{MDNS_PAIR_SERVICE_TYPE}");
    let host = format!("yedu-pair-{tag}.local.");

    let answer_count = (3 + ips.len()) as u16;
    let mut pkt = Vec::with_capacity(280);
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&answer_count.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());

    let mut ptr_data = Vec::new();
    encode_dns_name(&mut ptr_data, &instance);
    push_rr(&mut pkt, MDNS_PAIR_SERVICE_TYPE, 12, 0x0001, ttl, &ptr_data);

    let mut srv_data = Vec::new();
    srv_data.extend_from_slice(&0u16.to_be_bytes());
    srv_data.extend_from_slice(&0u16.to_be_bytes());
    srv_data.extend_from_slice(&port.to_be_bytes());
    encode_dns_name(&mut srv_data, &host);
    push_rr(&mut pkt, &instance, 33, 0x8001, ttl, &srv_data);

    let clean_name: String = device_name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect();
    let mut txt_data = Vec::new();
    let id_kv = format!("id={device_id}");
    let name_kv = format!("name={clean_name}");
    let v_kv = format!("v={PROTOCOL_VERSION}");
    for kv in [id_kv.as_bytes(), name_kv.as_bytes(), v_kv.as_bytes()] {
        if kv.len() <= 255 {
            txt_data.push(kv.len() as u8);
            txt_data.extend_from_slice(kv);
        }
    }
    push_rr(&mut pkt, &instance, 16, 0x8001, ttl, &txt_data);

    for ip in ips {
        push_rr(&mut pkt, &host, 1, 0x8001, ttl, &ip.octets());
    }
    pkt
}

/// Fast check whether an incoming mDNS query asks for `_yedu-pair`.
pub fn is_yedu_pair_query(packet: &[u8]) -> bool {
    if packet.len() < 12 {
        return false;
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    if (flags & 0x8000) != 0 {
        return false;
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    if qdcount == 0 {
        return false;
    }
    let lower: Vec<u8> = packet[12..].iter().map(u8::to_ascii_lowercase).collect();
    lower.windows(10).any(|w| w == b"_yedu-pair")
}

/// Fast check whether an incoming mDNS query asks for `_yedu` or our host.
pub fn is_yedu_query(packet: &[u8], device_id: &str) -> bool {
    if packet.len() < 12 {
        return false;
    }
    // QR bit (0x8000) == 0 means query.
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    if (flags & 0x8000) != 0 {
        return false;
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    if qdcount == 0 {
        return false;
    }
    let lower: Vec<u8> = packet[12..].iter().map(u8::to_ascii_lowercase).collect();
    let short_id = device_id.to_ascii_lowercase();
    lower.windows(5).any(|w| w == b"_yedu")
        || (!short_id.is_empty()
            && lower
                .windows(short_id.len().min(12))
                .any(|w| w == &short_id.as_bytes()[..short_id.len().min(12)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdns_announcement_encodes_service_port_and_ip() {
        let pkt = build_announcement(
            "abcdef0123456789abcdef0123456789",
            41835,
            &[Ipv4Addr::new(192, 168, 1, 42)],
            120,
        );
        assert_eq!(u16::from_be_bytes([pkt[2], pkt[3]]), 0x8400);
        assert_eq!(u16::from_be_bytes([pkt[6], pkt[7]]), 4); // PTR + SRV + TXT + A
        assert!(pkt.windows(5).any(|w| w == b"_yedu"));
        assert!(pkt.windows(4).any(|w| w == [192, 168, 1, 42]));
        assert!(pkt.windows(2).any(|w| w == 41835u16.to_be_bytes()));
    }

    #[test]
    fn mdns_query_detection_matches_yedu_questions_only() {
        let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        encode_dns_name(&mut q, MDNS_SERVICE_TYPE);
        q.extend_from_slice(&[0, 12, 0, 1]);
        assert!(is_yedu_query(&q, "deadbeef"));

        // Response packet (QR=1) must not trigger a reply loop.
        let resp = build_announcement("deadbeef", 41835, &[Ipv4Addr::new(192, 168, 1, 2)], 120);
        assert!(!is_yedu_query(&resp, "deadbeef"));
    }

    #[test]
    fn pair_mdns_announcement_encodes_service_name_port_and_ip() {
        let pkt = build_pair_announcement(
            "abcdef0123456789",
            "My Desktop",
            41836,
            "a1b2c3d4",
            &[Ipv4Addr::new(192, 168, 1, 42)],
            60,
        );
        assert_eq!(u16::from_be_bytes([pkt[2], pkt[3]]), 0x8400);
        assert_eq!(u16::from_be_bytes([pkt[6], pkt[7]]), 4);
        assert!(pkt.windows(10).any(|w| w == b"_yedu-pair"));
        assert!(pkt.windows(15).any(|w| w == b"name=My Desktop"));
        assert!(pkt.windows(4).any(|w| w == [192, 168, 1, 42]));
        assert!(pkt.windows(2).any(|w| w == 41836u16.to_be_bytes()));

        let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        encode_dns_name(&mut q, MDNS_PAIR_SERVICE_TYPE);
        q.extend_from_slice(&[0, 12, 0, 1]);
        assert!(is_yedu_pair_query(&q));
        assert!(!is_yedu_pair_query(&pkt));
    }
}

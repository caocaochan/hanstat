//! Minimal pure-Rust RFC 6762 / 6763 mDNS responder & announcer for `_yedu._tcp.local.`.
//!
//! Advertises ONLY the desktop's opaque `device_id`, protocol version, listening port,
//! and active private IPv4 addresses—never book titles, tokens, or personal data.

use hanstat_reading_core::lan::{MDNS_SERVICE_TYPE, PROTOCOL_VERSION};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(20);
const TTL_SECONDS: u32 = 120;

pub(crate) struct Advertiser {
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

fn run_mdns(device_id: &str, port: u16, stop: &AtomicBool) {
    let dest = SocketAddrV4::new(MDNS_ADDR, MDNS_PORT);
    // Try listening on UDP 5353 to answer active queries; if the OS mDNS daemon holds it
    // exclusively, fall back to unsolicited multicast announcements from an ephemeral port.
    let (socket, listening) =
        match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT)) {
            Ok(sock) => {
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
            let ips = private_ipv4s();
            if !ips.is_empty() {
                let pkt = build_announcement(device_id, port, &ips, TTL_SECONDS);
                let _ = socket.send_to(&pkt, dest);
            }
            last_announce = now;
        }
        if listening {
            if let Ok((n, _)) = socket.recv_from(&mut buf)
                && is_yedu_query(&buf[..n], device_id)
            {
                let ips = private_ipv4s();
                if !ips.is_empty() {
                    let pkt = build_announcement(device_id, port, &ips, TTL_SECONDS);
                    let _ = socket.send_to(&pkt, dest);
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(400));
        }
    }
    // Send goodbye packet (TTL = 0) so Android's NsdManager drops the service promptly.
    let ips = private_ipv4s();
    if !ips.is_empty() {
        let goodbye = build_announcement(device_id, port, &ips, 0);
        let _ = socket.send_to(&goodbye, dest);
    }
}

fn private_ipv4s() -> Vec<Ipv4Addr> {
    let mut ips: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| match iface.ip() {
            std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect();
    ips.sort();
    ips.dedup();
    ips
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
pub(crate) fn build_announcement(
    device_id: &str,
    port: u16,
    ips: &[Ipv4Addr],
    ttl: u32,
) -> Vec<u8> {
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

/// Fast check whether an incoming mDNS query asks for `_yedu` or our host.
pub(crate) fn is_yedu_query(packet: &[u8], device_id: &str) -> bool {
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
}

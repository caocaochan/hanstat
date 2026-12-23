//! The network addresses of this computer.

use super::*;

pub(super) fn is_virtual_or_vpn_iface(name: &str) -> bool {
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

pub(super) type LanIfacesEntry = (std::time::Instant, Vec<(String, Ipv4Addr)>);

pub(super) static LAN_IFACES_CACHE: std::sync::Mutex<Option<LanIfacesEntry>> =
    std::sync::Mutex::new(None);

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

/// Keep looking up this computer's address: a laptop changes networks.
pub(super) fn watch_network(now: Ipv4Addr) -> Arc<Mutex<Option<Ipv4Addr>>> {
    let found = Arc::new(Mutex::new(Some(now)));
    let watched = Arc::downgrade(&found);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let ip = first_lan_ipv4_addr();
            match watched.upgrade() {
                Some(found) => *found.lock().unwrap() = ip,
                None => return,
            }
        }
    });
    found
}

pub fn first_lan_ipv4_addr() -> Option<Ipv4Addr> {
    lan_ipv4_interfaces().into_iter().next().map(|(_, ip)| ip)
}

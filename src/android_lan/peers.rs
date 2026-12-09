//! Long-lived desktop TLS identity and paired Android device trust store (Stage 1C+).

use hanstat_reading_core::lan::{self, Hello, PeerSyncPrefs};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

const REPLAY_WINDOW_SECS: u64 = 300;
const MAX_SEEN_NONCES: usize = 2_048;

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub(crate) fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// RFC 2104 HMAC-SHA256 returning lowercase 64-char hex.
pub(crate) fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        k[..32].copy_from_slice(&digest);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    hex_encode(&outer.finalize())
}

pub(crate) fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(hex_encode(&buf))
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn default_desktop_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().chars().take(64).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Desktop".to_owned())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct StoredIdentity {
    device_id: String,
    device_name: String,
    cert_hex: String,
    key_hex: String,
}

#[derive(Clone)]
pub(crate) struct DesktopIdentity {
    pub device_id: String,
    pub device_name: String,
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    pub fingerprint: String,
}

impl DesktopIdentity {
    pub fn load_or_create() -> Result<Self, String> {
        Self::load_or_create_in(&lan_dir())
    }

    pub fn load_or_create_in(dir: &Path) -> Result<Self, String> {
        let path = dir.join("identity.json");
        if path.is_file()
            && let Some(stored) = hanstat::saver::load_json::<StoredIdentity>(&path)
            && !stored.device_id.is_empty()
            && let (Some(cert_der), Some(key_der)) =
                (hex_decode(&stored.cert_hex), hex_decode(&stored.key_hex))
        {
            let fingerprint = hex_encode(&Sha256::digest(&cert_der));
            return Ok(Self {
                device_id: stored.device_id,
                device_name: if stored.device_name.is_empty() {
                    default_desktop_name()
                } else {
                    stored.device_name
                },
                cert_der,
                key_der,
                fingerprint,
            });
        }
        let device_id = random_hex(16)?;
        let device_name = default_desktop_name();
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["yedu.local".to_owned(), "localhost".into()])
                .map_err(|e| e.to_string())?;
        let cert_der = cert.der().as_ref().to_vec();
        let key_der = signing_key.serialize_der();
        let fingerprint = hex_encode(&Sha256::digest(&cert_der));
        let stored = StoredIdentity {
            device_id: device_id.clone(),
            device_name: device_name.clone(),
            cert_hex: hex_encode(&cert_der),
            key_hex: hex_encode(&key_der),
        };
        let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        hanstat::saver::write(&path, bytes)?;
        Ok(Self {
            device_id,
            device_name,
            cert_der,
            key_der,
            fingerprint,
        })
    }

    pub fn tls_config(&self) -> Result<Arc<rustls::ServerConfig>, String> {
        let cfg = rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.cert_der.clone())],
                PrivatePkcs8KeyDer::from(self.key_der.clone()).into(),
            )
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(cfg))
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct PairedPeer {
    pub id: String,
    pub name: String,
    pub secret: String,
    pub paired_at: u64,
    pub last_sync: u64,
    pub last_addr: String,
    pub prefs: PeerSyncPrefs,
    pub revoked: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct StoredPeers {
    #[serde(default)]
    peers: Vec<PairedPeer>,
}

pub(crate) enum PeerAuth {
    Authenticated(PairedPeer),
    Revoked,
    Forget(String),
    Rejected(#[allow(dead_code)] &'static str),
}

pub(crate) struct PeerStore {
    path: PathBuf,
    peers: Vec<PairedPeer>,
}

impl PeerStore {
    pub fn load() -> Self {
        Self::load_in(&lan_dir())
    }

    pub fn load_in(dir: &Path) -> Self {
        let path = dir.join("peers.json");
        let stored: StoredPeers = hanstat::saver::load_json(&path).unwrap_or_default();
        Self {
            path,
            peers: stored.peers,
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let data = serde_json::to_vec_pretty(&StoredPeers {
            peers: self.peers.clone(),
        })
        .map_err(|e| e.to_string())?;
        hanstat::saver::write(&self.path, data)
    }

    pub fn active_peers(&self) -> Vec<PairedPeer> {
        self.peers.iter().filter(|p| !p.revoked).cloned().collect()
    }

    pub fn has_active_peers(&self) -> bool {
        self.peers.iter().any(|p| !p.revoked)
    }

    pub fn register(
        &mut self,
        id: String,
        name: String,
        secret: String,
        addr: String,
        prefs: PeerSyncPrefs,
    ) -> Result<(), String> {
        let now = now_unix();
        let clean_name = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>();
        let clean_name = if clean_name.is_empty() {
            "Android device".to_owned()
        } else {
            clean_name
        };
        if let Some(existing) = self.peers.iter_mut().find(|p| p.id == id) {
            existing.name = clean_name;
            existing.secret = secret;
            existing.paired_at = now;
            existing.last_sync = now;
            existing.last_addr = addr;
            existing.prefs = prefs;
            existing.revoked = false;
        } else {
            self.peers.push(PairedPeer {
                id,
                name: clean_name,
                secret,
                paired_at: now,
                last_sync: now,
                last_addr: addr,
                prefs,
                revoked: false,
            });
        }
        self.save()
    }

    pub fn mark_synced(&mut self, id: &str, addr: &str) -> Result<(), String> {
        if let Some(peer) = self.peers.iter_mut().find(|p| p.id == id && !p.revoked) {
            peer.last_sync = now_unix();
            if !addr.is_empty() {
                peer.last_addr = addr.to_owned();
            }
            self.save()?;
        }
        Ok(())
    }

    pub fn update_prefs(&mut self, id: &str, prefs: PeerSyncPrefs) -> Result<(), String> {
        if let Some(peer) = self.peers.iter_mut().find(|p| p.id == id && !p.revoked) {
            peer.prefs = prefs;
            self.save()?;
        }
        Ok(())
    }

    /// Marks the peer revoked (keeping id + secret so next contact notifies Android).
    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        if let Some(peer) = self.peers.iter_mut().find(|p| p.id == id) {
            peer.revoked = true;
            self.save()?;
        }
        Ok(())
    }

    pub fn verify_hello(
        &self,
        hello: &Hello,
        desktop_id: &str,
        now_secs: u64,
        seen_nonces: &mut BTreeMap<String, u64>,
    ) -> PeerAuth {
        if hello.version != lan::PROTOCOL_VERSION {
            return PeerAuth::Rejected("Protocol version mismatch. Update both apps.");
        }
        let Some(peer_id) = hello.peer_id.as_deref().filter(|s| !s.is_empty()) else {
            return PeerAuth::Rejected("Missing peer identity.");
        };
        let Some(ts) = hello.timestamp else {
            return PeerAuth::Rejected("Missing authentication timestamp.");
        };
        let Some(nonce) = hello
            .nonce
            .as_deref()
            .filter(|s| s.len() >= 16 && s.len() <= 64)
        else {
            return PeerAuth::Rejected("Missing authentication nonce.");
        };
        let Some(mac) = hello.auth_mac.as_deref().filter(|s| s.len() == 64) else {
            return PeerAuth::Rejected("Missing authentication code.");
        };
        if now_secs.abs_diff(ts) > REPLAY_WINDOW_SECS {
            return PeerAuth::Rejected("Device clocks differ too much for persistent sync.");
        }
        seen_nonces
            .retain(|_, &mut seen_at| now_secs.saturating_sub(seen_at) <= REPLAY_WINDOW_SECS);
        let nonce_key = format!("{peer_id}:{nonce}");
        if seen_nonces.contains_key(&nonce_key) {
            return PeerAuth::Rejected("Replayed sync handshake rejected.");
        }
        let Some(peer) = self.peers.iter().find(|p| p.id == peer_id) else {
            return PeerAuth::Rejected("Unknown device. Pair again with a QR code.");
        };
        let action = if hello.forget { "forget" } else { "sync" };
        let payload = lan::persistent_auth_message(action, peer_id, desktop_id, ts, nonce);
        let expected = hmac_sha256_hex(peer.secret.as_bytes(), payload.as_bytes());
        if !bool::from(expected.as_bytes().ct_eq(mac.as_bytes())) {
            return PeerAuth::Rejected("Authentication failed. Pair again with a QR code.");
        }
        if seen_nonces.len() >= MAX_SEEN_NONCES {
            seen_nonces.clear();
        }
        seen_nonces.insert(nonce_key, now_secs);
        if peer.revoked {
            return PeerAuth::Revoked;
        }
        if hello.forget {
            return PeerAuth::Forget(peer.id.clone());
        }
        PeerAuth::Authenticated(peer.clone())
    }
}

pub(crate) fn lan_dir() -> PathBuf {
    hanstat::models::app_dir().join("android-lan")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc4231_case_2() {
        let got = hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            got,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn peer_store_auth_replay_and_revocation() {
        let dir = tempfile::tempdir().unwrap();
        let identity = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        let again = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        assert_eq!(identity.device_id, again.device_id);
        assert_eq!(identity.fingerprint, again.fingerprint);

        let mut store = PeerStore::load_in(dir.path());
        store
            .register(
                "phone-1".into(),
                "Pixel 8 Pro".into(),
                "a".repeat(64),
                "192.168.1.50".into(),
                PeerSyncPrefs::default(),
            )
            .unwrap();
        let store = PeerStore::load_in(dir.path());
        assert_eq!(store.active_peers().len(), 1);

        let now = 1_770_000_000u64;
        let nonce = "0123456789abcdef0123456789abcdef";
        let payload =
            lan::persistent_auth_message("sync", "phone-1", &identity.device_id, now, nonce);
        let mac = hmac_sha256_hex("a".repeat(64).as_bytes(), payload.as_bytes());
        let hello = Hello {
            version: lan::PROTOCOL_VERSION,
            peer_id: Some("phone-1".into()),
            timestamp: Some(now),
            nonce: Some(nonce.into()),
            auth_mac: Some(mac),
            auto_sync: true,
            ..Default::default()
        };
        let mut seen = BTreeMap::new();
        assert!(matches!(
            store.verify_hello(&hello, &identity.device_id, now + 5, &mut seen),
            PeerAuth::Authenticated(_)
        ));
        // Exact replay must be rejected.
        assert!(matches!(
            store.verify_hello(&hello, &identity.device_id, now + 6, &mut seen),
            PeerAuth::Rejected(_)
        ));
        // Revoked peer receives Revoked notice so Android forgets it too.
        let mut store = PeerStore::load_in(dir.path());
        store.forget("phone-1").unwrap();
        let nonce2 = "fedcba9876543210fedcba9876543210";
        let payload2 =
            lan::persistent_auth_message("sync", "phone-1", &identity.device_id, now + 10, nonce2);
        let mac2 = hmac_sha256_hex("a".repeat(64).as_bytes(), payload2.as_bytes());
        let hello2 = Hello {
            version: lan::PROTOCOL_VERSION,
            peer_id: Some("phone-1".into()),
            timestamp: Some(now + 10),
            nonce: Some(nonce2.into()),
            auth_mac: Some(mac2),
            auto_sync: true,
            ..Default::default()
        };
        assert!(matches!(
            store.verify_hello(&hello2, &identity.device_id, now + 10, &mut seen),
            PeerAuth::Revoked
        ));
    }
}

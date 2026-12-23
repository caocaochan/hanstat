//! Long-lived desktop TLS identity and paired Android device trust store (Stage 1C+).

use super::seal;
use hanstat_reading_core::lan::{self, Hello, PeerSyncPrefs};
use hanstat_reading_core::lan_wire::{self as wire, SharedPrefs, reason};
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

pub use hanstat_reading_core::pake::{hex_decode, hex_encode, hmac_sha256_hex};

pub fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(hex_encode(&buf))
}

pub fn now_unix() -> u64 {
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

impl StoredIdentity {
    fn load(dir: &Path) -> Option<Self> {
        let path = dir.join("identity.json");
        if !path.is_file() {
            return None;
        }
        hanstat::saver::load_json::<Self>(&path).filter(|s| !s.device_id.is_empty())
    }

    /// Encrypt a key that is still as older versions wrote it.
    fn seal(dir: &Path) -> Result<(), String> {
        let Some(mut stored) = Self::load(dir).filter(|s| !seal::is_sealed(&s.key_hex)) else {
            return Ok(());
        };
        stored.key_hex = seal::seal(&stored.key_hex);
        if !seal::is_sealed(&stored.key_hex) {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        hanstat::saver::write(&dir.join("identity.json"), bytes)
    }
}

#[derive(Clone)]
pub struct DesktopIdentity {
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

    /// Only the id, without a look into the system's store for the key.
    pub fn id() -> Result<String, String> {
        match StoredIdentity::load(&lan_dir()) {
            Some(stored) => Ok(stored.device_id),
            None => Ok(Self::load_or_create()?.device_id),
        }
    }

    pub fn load_or_create_in(dir: &Path) -> Result<Self, String> {
        let path = dir.join("identity.json");
        let stored = StoredIdentity::load(dir);
        let key = match stored.as_ref().map(|s| seal::open(&s.key_hex)) {
            Some(Ok(key)) => hex_decode(&key),
            // A new key here would end every pairing, so wait until it opens.
            Some(Err(seal::Error::Closed(e))) => {
                return Err(format!(
                    "Sync with phones is off, because the key {} can't be read: {e}",
                    crate::secret::where_kept()
                ));
            }
            Some(Err(seal::Error::Lost)) => {
                // Nothing can open the secrets of the paired phones either.
                let peers = dir.join("peers.json");
                let _ = std::fs::rename(&peers, dir.join("peers.json.lost"));
                None
            }
            None => None,
        };
        if let (Some(stored), Some(key_der)) = (stored, key)
            && let Some(cert_der) = hex_decode(&stored.cert_hex)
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
pub struct PairedPeer {
    pub id: String,
    pub name: String,
    /// As in the file: [`seal::open`] gives the secret itself.
    pub secret: String,
    pub paired_at: u64,
    pub last_sync: u64,
    pub last_addr: String,
    pub prefs: PeerSyncPrefs,
    /// When `prefs` was last changed on either device, Unix ms. 0: they were
    /// never shared with this phone.
    pub prefs_at: u64,
    /// The messages and app version of the phone, as last seen.
    pub wire: u32,
    pub app: String,
    /// What was on at only one end when the choices became shared, to offer
    /// turning it on. Shown once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differed: Option<PeerSyncPrefs>,
    pub revoked: bool,
}

pub const PEERS_CONFIG_VERSION: u32 = 3;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct StoredPeers {
    #[serde(default)]
    config_version: u32,
    #[serde(default)]
    peers: Vec<PairedPeer>,
}

pub enum PeerAuth {
    Authenticated(Box<PairedPeer>),
    Revoked,
    Forget(String),
    /// A [`reason`].
    Rejected(&'static str),
}

pub struct PeerStore {
    path: PathBuf,
    peers: Vec<PairedPeer>,
}

impl PeerStore {
    pub fn load() -> Self {
        Self::load_in(&lan_dir())
    }

    pub fn load_in(dir: &Path) -> Self {
        let path = dir.join("peers.json");
        let mut stored: StoredPeers = hanstat::saver::load_json(&path).unwrap_or_default();
        let migrated = stored.config_version < PEERS_CONFIG_VERSION && !stored.peers.is_empty();
        if migrated {
            for peer in &mut stored.peers {
                peer.prefs.migrate_to_v3(stored.config_version);
            }
        }
        let store = Self {
            path,
            peers: stored.peers,
        };
        if migrated {
            let _ = store.save();
        }
        store
    }

    pub fn save(&self) -> Result<(), String> {
        let data = serde_json::to_vec_pretty(&StoredPeers {
            config_version: PEERS_CONFIG_VERSION,
            peers: self.peers.clone(),
        })
        .map_err(|e| e.to_string())?;
        hanstat::saver::write(&self.path, data)
    }

    /// Encrypt what older versions wrote as it is: the secrets of the phones
    /// and this computer's TLS key. Only once a phone is paired, so that
    /// nobody else is asked to unlock a keyring.
    pub fn seal(&mut self) -> Result<(), String> {
        if !self.has_active_peers() {
            return Ok(());
        }
        let mut changed = false;
        for peer in &mut self.peers {
            if !seal::is_sealed(&peer.secret) {
                peer.secret = seal::seal(&peer.secret);
                changed |= seal::is_sealed(&peer.secret);
            }
        }
        if changed {
            self.save()?;
        }
        self.path.parent().map_or(Ok(()), StoredIdentity::seal)
    }

    pub fn active_peers(&self) -> Vec<PairedPeer> {
        self.peers.iter().filter(|p| !p.revoked).cloned().collect()
    }

    pub fn has_active_peers(&self) -> bool {
        self.peers.iter().any(|p| !p.revoked)
    }

    /// The choices of a phone that is paired here, also if it was forgotten.
    pub fn prefs_of(&self, id: &str) -> Option<SharedPrefs> {
        self.peers.iter().find(|p| p.id == id).map(|p| SharedPrefs {
            prefs: p.prefs,
            at: p.prefs_at,
        })
    }

    /// Bring the choices here and on the phone together ([`wire::share_prefs`]).
    pub fn share_prefs(&mut self, id: &str, hello: &Hello) -> Option<PairedPeer> {
        let peer = self.peers.iter_mut().find(|p| p.id == id && !p.revoked)?;
        let before = peer.clone();
        peer.wire = hello.wire;
        if !hello.app.is_empty() {
            peer.app = hello.app.chars().take(40).collect();
        }
        if wire::is_new(hello)
            && let Some(prefs) = hello.prefs
        {
            let here = SharedPrefs {
                prefs: peer.prefs,
                at: peer.prefs_at,
            };
            let there = SharedPrefs {
                prefs,
                // A clock that is ahead must not win for good.
                at: hello.prefs_at.min(now_unix() * 1000 + 300_000),
            };
            let (both, differed) = wire::share_prefs(here, there);
            if differed {
                peer.differed = Some(here.prefs.or(there.prefs));
            }
            (peer.prefs, peer.prefs_at) = (both.prefs, both.at);
        }
        let peer = peer.clone();
        if peer != before {
            let _ = self.save();
        }
        Some(peer)
    }

    pub fn register(
        &mut self,
        id: String,
        name: String,
        secret: String,
        addr: String,
        prefs: SharedPrefs,
        (wire, app): (u32, String),
    ) -> Result<(), String> {
        let SharedPrefs {
            prefs,
            at: prefs_at,
        } = prefs;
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
            existing.prefs_at = prefs_at;
            (existing.wire, existing.app) = (wire, app);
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
                prefs_at,
                wire,
                app,
                differed: None,
                revoked: false,
            });
        }
        self.save()?;
        self.seal()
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
            peer.prefs_at = (now_unix() * 1000).max(peer.prefs_at + 1);
            peer.differed = None;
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
            return PeerAuth::Rejected(reason::VERSION);
        }
        let Some(peer_id) = hello.peer_id.as_deref().filter(|s| !s.is_empty()) else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        let Some(ts) = hello.timestamp else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        let Some(nonce) = hello
            .nonce
            .as_deref()
            .filter(|s| s.len() >= 16 && s.len() <= 64)
        else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        let Some(mac) = hello.auth_mac.as_deref().filter(|s| s.len() == 64) else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        if now_secs.abs_diff(ts) > REPLAY_WINDOW_SECS {
            return PeerAuth::Rejected(reason::CLOCK);
        }
        seen_nonces
            .retain(|_, &mut seen_at| now_secs.saturating_sub(seen_at) <= REPLAY_WINDOW_SECS);
        let nonce_key = format!("{peer_id}:{nonce}");
        if seen_nonces.contains_key(&nonce_key) {
            return PeerAuth::Rejected(reason::UNKNOWN);
        }
        let Some(peer) = self.peers.iter().find(|p| p.id == peer_id) else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        let Ok(secret) = seal::open(&peer.secret) else {
            return PeerAuth::Rejected(reason::UNKNOWN);
        };
        let action = if hello.forget { "forget" } else { "sync" };
        let payload = lan::persistent_auth_message(action, peer_id, desktop_id, ts, nonce);
        let expected = hmac_sha256_hex(secret.as_bytes(), payload.as_bytes());
        if !bool::from(expected.as_bytes().ct_eq(mac.as_bytes())) {
            return PeerAuth::Rejected(reason::UNKNOWN);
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
        PeerAuth::Authenticated(Box::new(peer.clone()))
    }
}

pub fn lan_dir() -> PathBuf {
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
    fn keys_of_an_older_version_are_sealed_and_still_work() {
        let dir = tempfile::tempdir().unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        let write = |name: &str, v: &serde_json::Value| {
            std::fs::write(dir.path().join(name), v.to_string()).unwrap();
        };
        let old = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        let secret = "ab".repeat(32);
        write(
            "peers.json",
            &serde_json::json!({"config_version": PEERS_CONFIG_VERSION, "peers": [
                {"id": "phone", "name": "Phone", "secret": secret}
            ]}),
        );
        seal::use_test_key();
        PeerStore::load_in(dir.path()).seal().unwrap();
        assert!(!read("peers.json").contains(&secret));
        assert!(!read("identity.json").contains(&hex_encode(&old.key_der)));

        let now = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        assert_eq!(now.fingerprint, old.fingerprint);
        assert_eq!(now.key_der, old.key_der);
        let store = PeerStore::load_in(dir.path());
        let nonce = "0123456789abcdef0123456789abcdef";
        let payload = lan::persistent_auth_message("sync", "phone", &now.device_id, 1_000, nonce);
        let hello = Hello {
            version: lan::PROTOCOL_VERSION,
            peer_id: Some("phone".into()),
            timestamp: Some(1_000),
            nonce: Some(nonce.into()),
            auth_mac: Some(hmac_sha256_hex(secret.as_bytes(), payload.as_bytes())),
            ..Default::default()
        };
        assert!(matches!(
            store.verify_hello(&hello, &now.device_id, 1_000, &mut BTreeMap::new()),
            PeerAuth::Authenticated(_)
        ));

        // Copied to another computer: a new key, and the phones pair again.
        let mut v: serde_json::Value = serde_json::from_str(&read("identity.json")).unwrap();
        v["key_hex"] = "sealed:0011".into();
        write("identity.json", &v);
        let new = DesktopIdentity::load_or_create_in(dir.path()).unwrap();
        assert_ne!(new.device_id, old.device_id);
        assert!(!PeerStore::load_in(dir.path()).has_active_peers());
        assert!(dir.path().join("peers.json.lost").is_file());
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
                SharedPrefs::default(),
                (0, String::new()),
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

    #[test]
    fn choices_are_shared_and_a_later_change_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PeerStore::load_in(dir.path());
        let of = |at| SharedPrefs {
            prefs: PeerSyncPrefs {
                dict_bundles: true,
                ..Default::default()
            },
            at,
        };
        store
            .register(
                "p".into(),
                "P".into(),
                "s".into(),
                String::new(),
                of(0),
                (0, String::new()),
            )
            .unwrap();
        // An old phone says nothing.
        assert!(
            store
                .share_prefs("p", &Hello::default())
                .unwrap()
                .prefs
                .dict_bundles
        );
        // Off on the phone: off for both, with a note about it.
        let mut hello = Hello {
            wire: wire::WIRE,
            app: "2026.12.23.00".into(),
            prefs: Some(PeerSyncPrefs::default()),
            ..Default::default()
        };
        let peer = store.share_prefs("p", &hello).unwrap();
        assert!(!peer.prefs.dict_bundles && peer.differed.unwrap().dict_bundles);
        assert_eq!((peer.prefs_at, peer.app.as_str()), (1, "2026.12.23.00"));
        // Turned on here: the phone's older choice no longer counts.
        store.update_prefs("p", of(0).prefs).unwrap();
        hello.prefs_at = 1;
        let peer = PeerStore::load_in(dir.path())
            .share_prefs("p", &hello)
            .unwrap();
        assert!(peer.prefs.dict_bundles && peer.differed.is_none());
        // A clock years ahead doesn't win for good.
        hello.prefs_at = u64::MAX;
        assert!(store.share_prefs("p", &hello).unwrap().prefs_at < u64::MAX / 2);
    }
}

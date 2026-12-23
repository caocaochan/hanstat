//! The pairing secrets and the TLS key of this computer, encrypted in the
//! app's files. The key for that is in the system's store ([`crate::secret`]).

use super::peers::{hex_decode, hex_encode};
use crate::secret::Slot;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const PREFIX: &str = "sealed:";

const SLOT: Slot = Slot {
    what: "key for paired devices",
    target: "Yedu/LanPairing",
    file: "",
    entropy: b"",
    service: "io.github.caocaochan.hanstat",
    account: "lan-pairing",
    purpose: "lan-pairing",
    label: "Yedu: paired phones",
};

#[derive(Debug)]
pub enum Error {
    /// It was sealed on another computer or account, or the key was deleted.
    Lost,
    /// The system's store does not answer now, for example because it is locked.
    Closed(String),
}

/// Encrypts with one key.
pub struct Sealer(LessSafeKey);

impl Sealer {
    fn new(key: &[u8]) -> Option<Self> {
        UnboundKey::new(&AES_256_GCM, key)
            .ok()
            .map(|k| Self(LessSafeKey::new(k)))
    }

    fn seal(&self, plain: &str) -> Option<String> {
        let mut nonce = [0; NONCE_LEN];
        getrandom::fill(&mut nonce).ok()?;
        let mut data = plain.as_bytes().to_vec();
        let n = Nonce::assume_unique_for_key(nonce);
        self.0
            .seal_in_place_append_tag(n, Aad::empty(), &mut data)
            .ok()?;
        Some(format!(
            "{PREFIX}{}{}",
            hex_encode(&nonce),
            hex_encode(&data)
        ))
    }

    fn open(&self, sealed: &str) -> Option<String> {
        let mut all = hex_decode(sealed)?;
        let (nonce, data) = all.split_at_mut_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let plain = self.0.open_in_place(nonce, Aad::empty(), data).ok()?;
        String::from_utf8(plain.to_vec()).ok()
    }
}

/// The key, once it was read. A failure is not kept: the store may be unlocked later.
static KEY: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// `None`: there is none in the store.
fn stored_key() -> Result<Option<Vec<u8>>, String> {
    let mut known = KEY.lock().unwrap_or_else(|e| e.into_inner());
    if known.is_none() {
        *known = SLOT
            .load()?
            .and_then(|hex| hex_decode(&hex))
            .filter(|k| k.len() == 32);
    }
    Ok(known.clone())
}

#[cfg(test)]
pub fn use_test_key() {
    *KEY.lock().unwrap() = Some(vec![9; 32]);
    turn_on();
}

/// Off for tests and scratch profiles, which leave the system's store alone.
static ON: AtomicBool = AtomicBool::new(false);

pub fn turn_on() {
    ON.store(true, Ordering::Relaxed);
}

fn sealer() -> Option<Sealer> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    if let Some(key) = stored_key().ok()? {
        return Sealer::new(&key);
    }
    let mut key = [0; 32];
    getrandom::fill(&mut key).ok()?;
    SLOT.store(&hex_encode(&key)).ok()?;
    // Only what the store gives back is safe to rely on.
    stored_key().ok()?.and_then(|k| Sealer::new(&k))
}

pub fn is_sealed(stored: &str) -> bool {
    stored.starts_with(PREFIX)
}

/// `plain` for a file. As it is, if this system has no store to keep the key in.
pub fn seal(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    sealer()
        .and_then(|s| {
            s.seal(plain)
                .filter(|sealed| open_with(&s, sealed).is_some())
        })
        .unwrap_or_else(|| plain.to_owned())
}

fn open_with(s: &Sealer, stored: &str) -> Option<String> {
    s.open(stored.strip_prefix(PREFIX)?)
}

pub fn open(stored: &str) -> Result<String, Error> {
    if !is_sealed(stored) {
        return Ok(stored.to_owned());
    }
    let key = stored_key().map_err(Error::Closed)?.ok_or(Error::Lost)?;
    Sealer::new(&key)
        .and_then(|s| open_with(&s, stored))
        .ok_or(Error::Lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let s = Sealer::new(&[7; 32]).unwrap();
        let (a, b) = (s.seal("secret").unwrap(), s.seal("secret").unwrap());
        assert!(is_sealed(&a) && a != b && !a.contains("secret"));
        assert_eq!(open_with(&s, &a).as_deref(), Some("secret"));
        let other = Sealer::new(&[8; 32]).unwrap();
        assert_eq!(open_with(&other, &a), None);
        assert_eq!(open_with(&s, &a[..a.len() - 2]), None);
        assert_eq!(open_with(&s, "sealed:00"), None);
        // What older versions wrote.
        assert_eq!(open("0a1b").unwrap(), "0a1b");
        assert_eq!(seal(""), "");
    }
}

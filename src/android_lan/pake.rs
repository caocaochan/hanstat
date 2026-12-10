//! SPEKE (Simple Password Exponential Key Exchange) over RFC 3526 Group 14 (2048-bit MODP),
//! channel-bound to the desktop TLS 1.3 leaf certificate SHA-256 fingerprint.
//!
//! Used for short 3-word danmei manual pairing codes so devices without cameras can pair
//! securely over local Wi-Fi without offline dictionary attacks or MITM interception.

use super::peers::{hex_decode, hex_encode, hmac_sha256_hex};
use hanstat_reading_core::lan;
use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use subtle::ConstantTimeEq;

/// RFC 3526 §3 — 2048-bit MODP Group 14 safe prime (`p = 2q + 1`).
const MODP_2048_P_HEX: &str = concat!(
    "ffffffffffffffffc90fdaa22168c234c4c6628b80dc1cd1",
    "29024e088a67cc74020bbea63b139b22514a08798e3404dd",
    "ef9519b3cd3a431b302b0a6df25f14374fe1356d6d51c245",
    "e485b576625e7ec6f44c42e9a637ed6b0bff5cb6f406b7ed",
    "ee386bfb5a899fa5ae9f24117c4b1fe649286651ece45b3d",
    "c2007cb8a163bf0598da48361c55d39a69163fa8fd24cf5f",
    "83655d23dca3ad961c62f356208552bb9ed529077096966d",
    "670c354e4abc9804f1746c08ca18217c32905e462e36ce3b",
    "e39e772c180e86039b2783a2ec07a28fb5c55df06f4c52c9",
    "de2bcbf6955817183995497cea956ae515d2261898fa0510",
    "15728e5a8aacaa68ffffffffffffffff"
);

const GROUP_BYTES: usize = 256;
const GROUP_HEX_LEN: usize = GROUP_BYTES * 2;

struct Group {
    p: BigUint,
    q: BigUint,
    p_minus_1: BigUint,
    p_minus_3: BigUint,
    one: BigUint,
    two: BigUint,
}

fn group() -> &'static Group {
    static GROUP: OnceLock<Group> = OnceLock::new();
    GROUP.get_or_init(|| {
        let p_bytes = hex_decode(MODP_2048_P_HEX).expect("valid RFC 3526 Group 14 hex");
        let p = BigUint::from_bytes_be(&p_bytes);
        let one = BigUint::from(1u32);
        let two = BigUint::from(2u32);
        let three = BigUint::from(3u32);
        let p_minus_1 = &p - &one;
        let p_minus_3 = &p - &three;
        let q = &p_minus_1 >> 1;
        Group {
            p,
            q,
            p_minus_1,
            p_minus_3,
            one,
            two,
        }
    })
}

/// Generate a uniformly random 3-word canonical danmei pairing code (`word1-word2-word3`).
pub fn random_danmei_code() -> Result<String, String> {
    let mut bytes = [0u8; 3];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(lan::format_danmei_code(bytes))
}

/// Derive the prime-order-`q` SPEKE generator `g = h^2 mod p` from a canonical pairing code.
pub fn derive_generator(canonical_code: &str) -> BigUint {
    let grp = group();
    let mut buf = [0u8; GROUP_BYTES];
    for i in 0u8..8 {
        let mut h = Sha256::new();
        h.update(b"yedu-pake-v1-gen|");
        h.update(canonical_code.as_bytes());
        h.update([i]);
        let block = h.finalize();
        let start = (i as usize) * 32;
        buf[start..start + 32].copy_from_slice(&block);
    }
    let h_raw = BigUint::from_bytes_be(&buf);
    let h = (h_raw % &grp.p_minus_3) + &grp.two;
    h.modpow(&grp.two, &grp.p)
}

/// Encode a group element as a fixed 512-char lowercase hex string (256-byte big-endian).
pub fn to_fixed_hex(val: &BigUint) -> String {
    let raw = val.to_bytes_be();
    let mut padded = [0u8; GROUP_BYTES];
    let len = raw.len().min(GROUP_BYTES);
    padded[GROUP_BYTES - len..].copy_from_slice(&raw[raw.len() - len..]);
    hex_encode(&padded)
}

/// Parse a fixed 512-char lowercase hex group element.
pub fn from_fixed_hex(hex_str: &str) -> Option<BigUint> {
    if hex_str.len() != GROUP_HEX_LEN
        || !hex_str
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let bytes = hex_decode(hex_str)?;
    Some(BigUint::from_bytes_be(&bytes))
}

/// Validate that a peer's public key lies in the prime-order-`q` subgroup and is non-trivial.
pub fn is_valid_public(val: &BigUint) -> bool {
    let grp = group();
    val > &grp.one && val < &grp.p_minus_1 && val.modpow(&grp.q, &grp.p) == grp.one
}

/// Generate a random 256-bit private exponent `2 <= priv < 2^256 < q`.
pub fn random_exponent() -> Result<BigUint, String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    let mut val = BigUint::from_bytes_be(&buf);
    if val < group().two {
        val += &group().two;
    }
    Ok(val)
}

/// Derive `(client_mac, server_mac)` bound to the server's TLS leaf certificate fingerprint.
pub fn derive_macs(
    cert_fp_hex: &str,
    client_pub_hex: &str,
    server_pub_hex: &str,
    shared_hex: &str,
) -> (String, String) {
    let mut h = Sha256::new();
    h.update(b"yedu-pake-v1-key|");
    h.update(cert_fp_hex.as_bytes());
    h.update(b"|");
    h.update(client_pub_hex.as_bytes());
    h.update(b"|");
    h.update(server_pub_hex.as_bytes());
    h.update(b"|");
    h.update(shared_hex.as_bytes());
    let session_key = h.finalize();
    let client_mac = hmac_sha256_hex(&session_key, b"client-confirm");
    let server_mac = hmac_sha256_hex(&session_key, b"server-confirm");
    (client_mac, server_mac)
}

/// Server-side SPEKE state produced after receiving the client's `A` (`pake_pub`).
pub struct ServerHandshake {
    pub server_pub_hex: String,
    expected_client_mac: String,
    pub server_mac: String,
}

impl ServerHandshake {
    pub fn respond(
        canonical_code: &str,
        cert_fp_hex: &str,
        client_pub_hex: &str,
    ) -> Result<Self, &'static str> {
        let b = random_exponent().map_err(|_| "Cannot generate PAKE randomness.")?;
        Self::respond_with_exponent(canonical_code, cert_fp_hex, client_pub_hex, &b)
    }

    pub fn respond_with_exponent(
        canonical_code: &str,
        cert_fp_hex: &str,
        client_pub_hex: &str,
        b: &BigUint,
    ) -> Result<Self, &'static str> {
        let client_pub = from_fixed_hex(client_pub_hex).ok_or("Invalid PAKE public key.")?;
        if !is_valid_public(&client_pub) {
            return Err("PAKE public key failed subgroup validation.");
        }
        let grp = group();
        let g = derive_generator(canonical_code);
        let server_pub = g.modpow(b, &grp.p);
        let server_pub_hex = to_fixed_hex(&server_pub);
        let shared = client_pub.modpow(b, &grp.p);
        let shared_hex = to_fixed_hex(&shared);
        let (expected_client_mac, server_mac) =
            derive_macs(cert_fp_hex, client_pub_hex, &server_pub_hex, &shared_hex);
        Ok(Self {
            server_pub_hex,
            expected_client_mac,
            server_mac,
        })
    }

    pub fn verify_client_mac(&self, client_mac: &str) -> bool {
        client_mac.len() == 64
            && bool::from(
                self.expected_client_mac
                    .as_bytes()
                    .ct_eq(client_mac.as_bytes()),
            )
    }
}

/// Client-side SPEKE state (used in Rust tests & reference verification).
pub struct ClientHandshake {
    pub client_pub_hex: String,
    a: BigUint,
}

impl ClientHandshake {
    pub fn start(canonical_code: &str) -> Result<Self, String> {
        let a = random_exponent()?;
        Ok(Self::start_with_exponent(canonical_code, a))
    }

    pub fn start_with_exponent(canonical_code: &str, a: BigUint) -> Self {
        let grp = group();
        let g = derive_generator(canonical_code);
        let client_pub = g.modpow(&a, &grp.p);
        Self {
            client_pub_hex: to_fixed_hex(&client_pub),
            a,
        }
    }

    pub fn finish(
        &self,
        cert_fp_hex: &str,
        server_pub_hex: &str,
    ) -> Result<(String, String), &'static str> {
        let server_pub = from_fixed_hex(server_pub_hex).ok_or("Invalid server PAKE key.")?;
        if !is_valid_public(&server_pub) {
            return Err("Server PAKE key failed subgroup validation.");
        }
        let shared = server_pub.modpow(&self.a, &group().p);
        let shared_hex = to_fixed_hex(&shared);
        Ok(derive_macs(
            cert_fp_hex,
            &self.client_pub_hex,
            server_pub_hex,
            &shared_hex,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3526_group14_prime_sanity_check() {
        let grp = group();
        assert_eq!(grp.p.to_bytes_be().len(), GROUP_BYTES);
        // For RFC 3526 Group 14, p ≡ 7 (mod 8), so 2 is a quadratic residue: 2^q mod p == 1.
        assert_eq!(grp.two.modpow(&grp.q, &grp.p), grp.one);
        // Reject trivial / invalid subgroup elements.
        assert!(!is_valid_public(&BigUint::from(0u32)));
        assert!(!is_valid_public(&grp.one));
        assert!(!is_valid_public(&grp.p_minus_1));
        assert!(!is_valid_public(&grp.p));
    }

    #[test]
    fn speke_matching_wrong_code_and_mitm_cert() {
        let cert_real = "ab".repeat(32);
        let cert_mitm = "cd".repeat(32);
        let code = "jade-lotus-shizun";

        // Matching code + matching cert succeeds.
        let client = ClientHandshake::start(code).unwrap();
        let server = ServerHandshake::respond(code, &cert_real, &client.client_pub_hex).unwrap();
        let (c_mac, expected_s_mac) = client.finish(&cert_real, &server.server_pub_hex).unwrap();
        assert!(server.verify_client_mac(&c_mac));
        assert_eq!(expected_s_mac, server.server_mac);

        // Wrong code fails MAC verification.
        let bad_client = ClientHandshake::start("jade-plum-shizun").unwrap();
        let server2 =
            ServerHandshake::respond(code, &cert_real, &bad_client.client_pub_hex).unwrap();
        let (bad_c_mac, bad_s_mac) = bad_client
            .finish(&cert_real, &server2.server_pub_hex)
            .unwrap();
        assert!(!server2.verify_client_mac(&bad_c_mac));
        assert_ne!(bad_s_mac, server2.server_mac);

        // Active MITM presenting a different TLS cert fails both MACs even with the right code.
        let (mitm_c_mac, mitm_s_mac) = client.finish(&cert_mitm, &server.server_pub_hex).unwrap();
        assert!(!server.verify_client_mac(&mitm_c_mac));
        assert_ne!(mitm_s_mac, server.server_mac);
    }

    #[test]
    fn cross_platform_test_vector() {
        // Deterministic vector verified identically on Android in Kotlin (`ReaderNativeTest`).
        let wordlist_hash = hex_encode(&Sha256::digest(lan::DANMEI_WORDS.join(",").as_bytes()));
        let code = "jade-lotus-shizun";
        let cert = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let a = BigUint::from(0x1234_5678_9abc_def0u64);
        let b = BigUint::from(0xfedc_ba98_7654_3210u64);
        let client = ClientHandshake::start_with_exponent(code, a);
        let server =
            ServerHandshake::respond_with_exponent(code, cert, &client.client_pub_hex, &b).unwrap();
        let (c_mac, s_mac) = client.finish(cert, &server.server_pub_hex).unwrap();
        assert!(server.verify_client_mac(&c_mac));
        assert_eq!(s_mac, server.server_mac);
        assert_eq!(
            wordlist_hash,
            "9dcb171c9b9eeebd5b5db50b07fb6e3cd9f70d3562bb631f266590c70d7cdaf8"
        );
        assert_eq!(
            c_mac,
            "f0365a751ca3c990e1c53d922457a0863dac4c334abc0a24b80d8a3c3eb7020b"
        );
        assert_eq!(
            s_mac,
            "23e81442707bdc0954347458e0a2df459fc258256181fbb4eee487d4371deb6d"
        );
    }
}

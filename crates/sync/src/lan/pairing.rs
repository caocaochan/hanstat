//! Pairing: messages, codes and addresses.

use super::*;

/// Returned inside `Manifest` over the pinned TLS 1.3 tunnel after a QR pairing succeeds,
/// establishing lasting trust between the phone and desktop.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PairingGrant {
    pub desktop_id: String,
    pub desktop_name: String,
    pub cert_pin: String,
    pub secret: String,
    pub persistent_port: u16,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Hello {
    pub version: u32,
    pub token: String,
    /// Stable device ID of the Android phone (32–64 hex/UUID chars).
    pub device_id: Option<String>,
    /// Friendly name of the Android phone (e.g., "Pixel 8 Pro").
    pub device_name: Option<String>,
    /// True during QR pairing when Android wants to establish persistent trust.
    pub want_persistent: bool,
    /// Present on persistent reconnects (replaces one-time QR `token`).
    pub peer_id: Option<String>,
    /// Unix seconds for replay-window validation on persistent reconnects.
    pub timestamp: Option<u64>,
    /// 32-hex random nonce for replay protection.
    pub nonce: Option<String>,
    /// 64-hex HMAC-SHA256 of `persistent_auth_message` using the shared pairing secret.
    pub auth_mac: Option<String>,
    /// True when reconnecting automatically (skip manual confirmation dialog on desktop).
    pub auto_sync: bool,
    /// True when Android is notifying the desktop that the user tapped "Forget".
    pub forget: bool,
    /// Optional 512-hex SPEKE public value (`A = g^a mod p`) for short-code manual pairing.
    pub pake_pub: Option<String>,
    /// The messages this device knows ([`crate::lan_wire::WIRE`]), 0 from an older app.
    pub wire: u32,
    /// Its clock, Unix ms, and its app version.
    pub sent_at: u64,
    pub app: String,
    /// It takes pictures of covers. Another device would call them left out.
    pub covers: bool,
    /// What it syncs with this computer, and when that was last changed.
    pub prefs: Option<PeerSyncPrefs>,
    pub prefs_at: u64,
}

/// Server SPEKE public value (`B = g^b mod p`) sent in response to a manual-code `Hello`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PakeServerHello {
    pub pake_pub: String,
}

/// Client key-confirmation MAC (`HMAC-SHA256(session_key, "client-confirm")`).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PakeConfirm {
    pub mac: String,
}

/// Server key-confirmation verdict & MAC (`HMAC-SHA256(session_key, "server-confirm")`).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PakeVerify {
    pub ok: bool,
    pub mac: String,
    pub remaining: u8,
}

/// 256 short (3–6 letter) danmei-themed words for manual LAN pairing codes (3 words = 24 bits).
/// Must stay byte-for-byte identical to `LanPairingWords.WORDS` on Android.
pub const DANMEI_WORDS: [&str; 256] = [
    // Iconic danmei & relationship terms (32)
    "shizun", "gege", "didi", "shidi", "shifu", "gong", "shou", "baobei", "ship", "canon", "trope",
    "angst", "fluff", "sweet", "knife", "candy", "sugar", "honey", "blush", "smile", "kiss", "hug",
    "gaze", "vow", "oath", "fate", "bond", "trust", "wish", "secret", "dream", "heart",
    // Xianxia & cultivation (32)
    "jade", "lotus", "sword", "dao", "sect", "peak", "cloud", "mist", "crane", "pill", "core",
    "aura", "soul", "spirit", "realm", "abyss", "void", "seal", "charm", "robe", "sleeve",
    "ribbon", "veil", "elder", "master", "demon", "ghost", "fox", "dragon", "sage", "array",
    "elixir", // Flora, nature & weather (32)
    "plum", "peach", "peony", "orchid", "pine", "bamboo", "willow", "cassia", "petal", "bloom",
    "rose", "lily", "iris", "maple", "thorn", "vine", "moss", "snow", "frost", "dew", "rain",
    "wind", "storm", "flame", "ember", "ash", "moon", "star", "dawn", "dusk", "night", "spring",
    // Music, arts, scholarly & objects (32)
    "guqin", "flute", "lute", "zither", "bell", "drum", "song", "tune", "brush", "ink", "scroll",
    "paper", "poem", "verse", "letter", "fan", "silk", "gauze", "pearl", "amber", "coral", "ivory",
    "agate", "mirror", "comb", "pin", "sash", "cloak", "mask", "lamp", "candle", "smoke",
    // Historical, court & wuxia (32)
    "prince", "duke", "king", "lord", "heir", "envoy", "guard", "knight", "rogue", "hero", "bandit",
    "spy", "monk", "noble", "court", "throne", "crown", "edict", "banner", "palace", "manor",
    "inn", "tavern", "gate", "wall", "steed", "horse", "camp", "truce", "honor", "mercy", "blade",
    // Weapons, places & tea/wine (32)
    "spear", "bow", "arrow", "whip", "dagger", "chain", "cage", "scar", "knot", "tassel", "pouch",
    "token", "coin", "tael", "gold", "silver", "bronze", "wine", "tea", "cup", "jar", "bowl",
    "cake", "bun", "soup", "pear", "cave", "cliff", "grove", "lake", "river", "ferry",
    // Landmarks, creatures & animals (32)
    "boat", "bridge", "tower", "shrine", "temple", "altar", "garden", "alley", "roof", "tiger",
    "deer", "koi", "carp", "rabbit", "bunny", "cat", "kitten", "wolf", "hound", "crow", "raven",
    "swan", "dove", "moth", "cicada", "snake", "bird", "wing", "plume", "fang", "claw", "tail",
    // Quick transmigration, unlimited flow, modern, ABO & interstellar (32)
    "system", "host", "quest", "task", "plot", "arc", "extra", "novel", "book", "page", "tale",
    "story", "boss", "actor", "idol", "stage", "script", "film", "campus", "dorm", "bike",
    "coffee", "scarf", "coat", "key", "train", "neon", "alpha", "omega", "scent", "mecha", "orbit",
];

/// Format 3 random byte indices into a canonical hyphenated danmei pairing code (`word1-word2-word3`).
pub fn format_danmei_code(bytes: [u8; 3]) -> String {
    format!(
        "{}-{}-{}",
        DANMEI_WORDS[bytes[0] as usize],
        DANMEI_WORDS[bytes[1] as usize],
        DANMEI_WORDS[bytes[2] as usize]
    )
}

/// Format a canonical pairing code for human display (`word1 · word2 · word3`).
pub fn display_danmei_code(canonical: &str) -> String {
    canonical.split('-').collect::<Vec<_>>().join(" · ")
}

/// Split user input into lowercase alphabetic tokens for danmei pairing codes.
pub fn split_danmei_tokens(input: &str) -> Vec<String> {
    input
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Normalize and validate a user-entered 3-word danmei pairing code into canonical `w1-w2-w3`.
pub fn parse_danmei_code(input: &str) -> Result<String, String> {
    let words = split_danmei_tokens(input);
    if words.len() != 3 {
        return Err("Enter all 3 words from the pairing code on desktop.".to_owned());
    }
    for word in &words {
        if !DANMEI_WORDS.contains(&word.as_str()) {
            if let Some(hint) = closest_danmei_word(word) {
                return Err(format!(
                    "Unknown word \"{word}\" — did you mean \"{hint}\"?"
                ));
            }
            return Err(format!(
                "Unknown word \"{word}\" — check the 3-word code on desktop."
            ));
        }
    }
    Ok(words.join("-"))
}

/// Suggest matching words for the trailing partial word in `input`.
/// Returns empty once 3 complete valid words are already entered.
pub fn danmei_suggestions(input: &str, limit: usize) -> Vec<&'static str> {
    let trimmed = input.trim_start();
    if trimmed.is_empty()
        || trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("yedu://"))
    {
        return Vec::new();
    }
    let ends_with_sep = trimmed
        .chars()
        .last()
        .is_some_and(|c| !c.is_ascii_alphabetic());
    let tokens = split_danmei_tokens(trimmed);
    if ends_with_sep || tokens.len() > 3 {
        return Vec::new();
    }
    let Some(active) = tokens.last() else {
        return Vec::new();
    };
    if tokens.len() == 3 && DANMEI_WORDS.contains(&active.as_str()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for &w in &DANMEI_WORDS {
        if w == active.as_str() {
            out.push(w);
        }
    }
    for &w in &DANMEI_WORDS {
        if w != active.as_str() && w.starts_with(active.as_str()) {
            out.push(w);
        }
    }
    out.truncate(limit);
    out
}

/// Replace the active trailing partial word with `chosen` and append a space if more words remain.
pub fn apply_danmei_suggestion(input: &str, chosen: &str) -> String {
    let mut tokens = split_danmei_tokens(input);
    if tokens.is_empty() {
        return format!("{chosen} ");
    }
    let ends_with_sep = input
        .chars()
        .last()
        .is_some_and(|c| !c.is_ascii_alphabetic());
    if ends_with_sep {
        if tokens.len() < 3 {
            tokens.push(chosen.to_owned());
        }
    } else if let Some(last) = tokens.last_mut() {
        *last = chosen.to_owned();
    }
    let joined = tokens.join(" ");
    if tokens.len() < 3 {
        format!("{joined} ")
    } else {
        joined
    }
}

pub fn closest_danmei_word(word: &str) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for &candidate in &DANMEI_WORDS {
        let dist = levenshtein(word, candidate);
        if dist <= 2 && best.is_none_or(|(_, d)| dist < d) {
            best = Some((candidate, dist));
        }
    }
    best.map(|(w, _)| w)
}

/// Returns true for RFC 1918 private (`10/8`, `172.16/12`, `192.168/16`) and
/// RFC 3927 link-local (`169.254/16`) canonical IPv4 dotted-quad addresses.
pub fn is_private_ipv4(address: &str) -> bool {
    let mut parts = address.split('.');
    let mut nums = [0u8; 4];
    for slot in &mut nums {
        let Some(part) = parts.next() else {
            return false;
        };
        let Ok(n) = part.parse::<u8>() else {
            return false;
        };
        if n.to_string() != part {
            return false;
        }
        *slot = n;
    }
    if parts.next().is_some() {
        return false;
    }
    nums[0] == 10
        || (nums[0] == 172 && (16..=31).contains(&nums[1]))
        || (nums[0] == 192 && nums[1] == 168)
        || (nums[0] == 169 && nums[1] == 254)
}

/// Parsed `yedu://pair?...` QR pairing URI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingUri {
    pub host: String,
    pub port: u16,
    pub cert_hex: String,
    pub token: String,
    pub expires: u64,
}

/// Validate and parse a `yedu://pair?v=1&host=...&port=...&cert=...&token=...&expires=...` URI.
pub fn parse_pairing_uri(text: &str, now_unix_secs: u64) -> Result<PairingUri, &'static str> {
    let trimmed = text.trim();
    let Some(rest) = trimmed.strip_prefix("yedu://pair") else {
        return Err("This is not a Yedu pairing code.");
    };
    if rest.contains('#') {
        return Err("This is not a Yedu pairing code.");
    }
    let Some(query) = rest.strip_prefix('?') else {
        return Err(if rest.is_empty() {
            "The pairing code is incomplete."
        } else {
            "This is not a Yedu pairing code."
        });
    };
    let mut params: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        // Duplicate parameter keys are rejected by storing None.
        params
            .entry(k)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(v));
    }
    let param = |key: &str| -> Result<&str, &'static str> {
        params
            .get(key)
            .and_then(|v| *v)
            .ok_or("The pairing code is incomplete.")
    };
    let version = param("v")?
        .parse::<u32>()
        .map_err(|_| "The desktop uses a different sync version.")?;
    if version != PROTOCOL_VERSION {
        return Err("The desktop uses a different sync version.");
    }
    let host = param("host")?;
    if !is_private_ipv4(host) {
        return Err("Pairing requires a local IPv4 address.");
    }
    let port = param("port")?
        .parse::<u16>()
        .ok()
        .filter(|&p| p >= 1)
        .ok_or("The pairing port is invalid.")?;
    let cert_hex = param("cert")?;
    if !is_book_id(cert_hex) {
        return Err("The desktop certificate fingerprint is invalid.");
    }
    let token = param("token")?;
    if !is_book_id(token) {
        return Err("The pairing token is invalid.");
    }
    let expires = param("expires")?
        .parse::<u64>()
        .map_err(|_| "The expiry time is missing.")?;
    if expires <= now_unix_secs {
        return Err("Pairing code expired. Show a new code on desktop.");
    }
    Ok(PairingUri {
        host: host.to_owned(),
        port,
        cert_hex: cert_hex.to_owned(),
        token: token.to_owned(),
        expires,
    })
}

pub(super) fn levenshtein(a: &str, b: &str) -> usize {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, &ac) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

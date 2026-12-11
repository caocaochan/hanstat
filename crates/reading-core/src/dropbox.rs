//! Shared wire schema and OAuth 2.0 PKCE constants for Dropbox App Folder sync (Stage 1D).
//!
//! Each device writes only its own `/devices/<device_id>.json` state file and reads every
//! other device's state file, avoiding write-write conflicts when devices sync offline at
//! different times. Opt-in book files live under `/books/<sha256>.<ext>` and are verified
//! against their SHA-256 before import.

use crate::lan::{
    self, BookFormat, BookOptions, Place, PortableSettings, SavedItem, ShelfMeta, SyncSession,
    SyncTombstones,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// RFC 3986 unreserved characters (`ALPHA / DIGIT / "-" / "." / "_" / "~"`) stay unencoded.
const QUERY_ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Public OAuth 2.0 PKCE App Key (App Folder scoped; no App Secret shipped in clients).
pub const APP_KEY: &str = "7uvxsvd5x9vuysi";
pub const DESKTOP_REDIRECT_PORT: u16 = 41836;
pub const DESKTOP_REDIRECT_URI: &str = "http://127.0.0.1:41836/callback";
pub const ANDROID_REDIRECT_URI: &str = "yedu://dropbox/callback";
pub const OAUTH_AUTHORIZE_URL: &str = "https://www.dropbox.com/oauth2/authorize";
pub const OAUTH_TOKEN_URL: &str = "https://api.dropboxapi.com/oauth2/token";
pub const OAUTH_SCOPES: &str = "files.metadata.read files.content.read files.content.write";
pub const STATE_VERSION: u32 = 1;
pub const DEVICES_FOLDER: &str = "/devices";
pub const BOOKS_FOLDER: &str = "/books";
pub const AUDIO_FOLDER: &str = "/audio";
pub const VOICES_FOLDER: &str = "/voices";
pub const MAX_CLOUD_AUDIO_PACK_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_AUDIO_PACKS_PER_BOOK: usize = 64;
pub const MAX_CLOUD_VOICE_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_CLOUD_VOICES: usize = 500;

/// Metadata for one portable `.voice` archive stored at `/voices/<id>.voice` in Dropbox.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CloudVoiceState {
    pub id: String,
    pub name: String,
    /// Unix milliseconds when this voice was saved or manually imported (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub added_at: u64,
}

/// One immutable, content-addressed ZIP archive of audio assets for a book stored
/// at `/audio/<book_id>/<hash>.zip` in Dropbox.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct CloudAudioPack {
    /// Lowercase 16-char SHA-256 prefix of the ZIP bytes.
    pub hash: String,
    pub bytes: u64,
    /// Canonical relative audio paths inside this pack (`native/0.mp3`, `<16hex>.opus`, etc.).
    #[serde(default)]
    pub files: Vec<String>,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// One book's synced state in a device's `/devices/<device_id>.json`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CloudBookState {
    pub id: String,
    pub title: String,
    pub filename: String,
    pub format: BookFormat,
    #[serde(default)]
    pub bytes: Option<u64>,
    /// True when the full book file is available at `/books/<id>.<format>`.
    #[serde(default)]
    pub has_cloud_file: bool,
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub options: Option<BookOptions>,
    #[serde(default)]
    pub shelf: Option<ShelfMeta>,
    #[serde(default)]
    pub saved_items: Vec<SavedItem>,
    /// Immutable audio packs uploaded to `/audio/<id>/<hash>.zip`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_packs: Vec<CloudAudioPack>,
    /// Unix milliseconds when this book was imported/re-imported by the user (0 = legacy/unknown).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub added_at: u64,
}

/// Complete cloud sync state authored by one device.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DeviceCloudState {
    pub version: u32,
    pub device_id: String,
    pub device_name: String,
    /// `"desktop"` or `"android"`.
    pub platform: String,
    /// Unix seconds when this snapshot was written.
    pub updated_at: u64,
    pub books: BTreeMap<String, CloudBookState>,
    pub settings: PortableSettings,
    pub sessions: Vec<SyncSession>,
    /// Custom Qwen3-TTS `.voice` backups stored at `/voices/<id>.voice`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub voices: BTreeMap<String, CloudVoiceState>,
    #[serde(default, skip_serializing_if = "SyncTombstones::is_empty")]
    pub tombstones: SyncTombstones,
}

/// Remote Dropbox path for a custom `.voice` archive.
pub fn cloud_voice_path(voice_id: &str) -> String {
    format!("{VOICES_FOLDER}/{voice_id}.voice")
}

/// Remote Dropbox path for a device's state file.
pub fn device_state_path(device_id: &str) -> String {
    format!("{DEVICES_FOLDER}/{device_id}.json")
}

/// Remote Dropbox path for an uploaded book binary.
pub fn cloud_book_path(book_id: &str, format: BookFormat) -> String {
    format!("{BOOKS_FOLDER}/{book_id}.{}", format.extension())
}

/// Remote Dropbox path for an immutable audio pack ZIP.
pub fn cloud_audio_pack_path(book_id: &str, pack_hash: &str) -> String {
    format!("{AUDIO_FOLDER}/{book_id}/{pack_hash}.zip")
}

pub fn is_audio_pack_hash(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// RFC 4648 base64url encoding without `=` padding (used for PKCE verifier and S256 challenge).
pub fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | (bytes[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    let rem = bytes.len() - i;
    if rem == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
    } else if rem == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
    }
    out
}

/// Build the Dropbox OAuth 2.0 PKCE browser authorization URL requesting an offline refresh token.
pub fn authorize_url(redirect_uri: &str, code_challenge: &str, state: &str) -> String {
    format!(
        "{OAUTH_AUTHORIZE_URL}?client_id={}&response_type=code&token_access_type=offline&code_challenge_method=S256&code_challenge={}&redirect_uri={}&scope={}&state={}",
        utf8_percent_encode(APP_KEY, QUERY_ENCODE),
        utf8_percent_encode(code_challenge, QUERY_ENCODE),
        utf8_percent_encode(redirect_uri, QUERY_ENCODE),
        utf8_percent_encode(OAUTH_SCOPES, QUERY_ENCODE),
        utf8_percent_encode(state, QUERY_ENCODE),
    )
}

/// Validate a parsed `DeviceCloudState` received from Dropbox before applying any of it.
pub fn validate_device_state(state: &DeviceCloudState) -> Result<(), &'static str> {
    if state.version != STATE_VERSION {
        return Err("Unsupported Dropbox sync state version.");
    }
    if state.device_id.trim().is_empty()
        || state.device_id.len() > 64
        || state
            .device_id
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    {
        return Err("Invalid Dropbox device identifier.");
    }
    if state.books.len() > lan::MAX_BOOKS {
        return Err("Too many books in Dropbox state file.");
    }
    for (id, book) in &state.books {
        if id != &book.id
            || !lan::is_book_id(&book.id)
            || book.title.len() > 1024
            || book.filename.len() > 255
            || book.filename.trim().is_empty()
            || book
                .filename
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
            || book
                .bytes
                .is_some_and(|size| size == 0 || size > book.format.max_bytes())
            || book.saved_items.len() > lan::MAX_SAVED_ITEMS_PER_BOOK
            || book.audio_packs.len() > MAX_AUDIO_PACKS_PER_BOOK
            || book.audio_packs.iter().any(|p| {
                !is_audio_pack_hash(&p.hash)
                    || p.bytes == 0
                    || p.bytes > MAX_CLOUD_AUDIO_PACK_BYTES
                    || p.files.is_empty()
                    || p.files.len() > lan::MAX_AUDIO_FILES_PER_BOOK
                    || p.files.iter().any(|f| !lan::is_valid_audio_rel_path(f))
            })
        {
            return Err("Invalid book record in Dropbox state file.");
        }
    }
    if state.voices.len() > MAX_CLOUD_VOICES {
        return Err("Too many custom voices in Dropbox state file.");
    }
    for (id, voice) in &state.voices {
        if id != &voice.id
            || !lan::is_voice_id(&voice.id)
            || voice.name.len() > 256
            || voice.name.chars().any(char::is_control)
        {
            return Err("Invalid custom voice record in Dropbox state file.");
        }
    }
    lan::validate_settings(&state.settings)?;
    lan::validate_sessions(&state.sessions)?;
    lan::validate_tombstones(&state.tombstones)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc4648_and_rfc7636_lengths() {
        assert_eq!(base64url_no_pad(b""), "");
        assert_eq!(base64url_no_pad(b"f"), "Zg");
        assert_eq!(base64url_no_pad(b"fo"), "Zm8");
        assert_eq!(base64url_no_pad(b"foo"), "Zm9v");
        assert_eq!(base64url_no_pad(&[0xfb, 0xff, 0xbf]), "-_-_");
        assert_eq!(base64url_no_pad(&[0u8; 32]).len(), 43);
    }

    #[test]
    fn authorize_url_contains_pkce_and_offline_params() {
        let url = authorize_url(DESKTOP_REDIRECT_URI, "abc123", "st-1");
        assert!(url.contains(&format!("client_id={APP_KEY}")));
        assert!(url.contains("token_access_type=offline"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("code_challenge=abc123"));
        assert!(url.contains("state=st-1"));
        assert!(url.contains("127.0.0.1%3A41836"));
    }

    #[test]
    fn device_state_validation_accepts_clean_state_and_rejects_bad_id() {
        let book_id = "a".repeat(64);
        let mut books = BTreeMap::new();
        books.insert(
            book_id.clone(),
            CloudBookState {
                id: book_id,
                title: "雾渡".into(),
                filename: "wudu.epub".into(),
                format: BookFormat::Epub,
                bytes: Some(12345),
                has_cloud_file: true,
                place: None,
                options: None,
                shelf: None,
                saved_items: Vec::new(),
                audio_packs: vec![CloudAudioPack {
                    hash: "0123456789abcdef".into(),
                    bytes: 4096,
                    files: vec!["native/0.mp3".into(), "native/0.json".into()],
                }],
                added_at: 1_700_000_000_000,
            },
        );
        let good = DeviceCloudState {
            version: STATE_VERSION,
            device_id: "desk_01".into(),
            device_name: "Workstation".into(),
            platform: "desktop".into(),
            updated_at: 1_770_000_000,
            books,
            settings: PortableSettings::default(),
            sessions: Vec::new(),
            voices: BTreeMap::new(),
            tombstones: SyncTombstones::default(),
        };
        assert!(validate_device_state(&good).is_ok());

        let mut bad = good;
        bad.device_id = "../escape".into();
        assert!(validate_device_state(&bad).is_err());
    }
}

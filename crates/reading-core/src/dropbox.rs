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
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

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
pub const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;
pub const DEFAULT_AUDIO_PACK_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_CLOUD_AUDIO_PACK_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_AUDIO_PACKS_PER_BOOK: usize = 64;
pub const MAX_CLOUD_VOICE_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_CLOUD_VOICES: usize = 500;
pub const AUTO_AUDIO_BATCH_MIN_FILES: usize = 20;
pub const AUTO_AUDIO_QUIET_SECS: u64 = 300;
pub const AUDIO_PACK_COMPACT_THRESHOLD: usize = 48;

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

/// RFC 7636 S256 PKCE code challenge for `verifier`.
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url_no_pad(&digest)
}

/// Generate a random RFC 7636 PKCE `(verifier, challenge)` pair.
pub fn generate_pkce_pair() -> Result<(String, String), String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let verifier = base64url_no_pad(&bytes);
    let challenge = pkce_challenge(&verifier);
    Ok((verifier, challenge))
}

/// Escape non-ASCII characters in a JSON string as `\uXXXX` (including UTF-16
/// surrogate pairs for astral code points) for the `Dropbox-API-Arg` HTTP header.
pub fn api_arg_header(raw_json: &str) -> String {
    let mut out = String::with_capacity(raw_json.len());
    for ch in raw_json.chars() {
        let code = ch as u32;
        if code < 0x80 {
            out.push(ch);
        } else if code <= 0xFFFF {
            use std::fmt::Write as _;
            let _ = write!(out, "\\u{code:04x}");
        } else {
            use std::fmt::Write as _;
            let cp = code - 0x10000;
            let hi = 0xD800 + (cp >> 10);
            let lo = 0xDC00 + (cp & 0x3FF);
            let _ = write!(out, "\\u{hi:04x}\\u{lo:04x}");
        }
    }
    out
}

/// Decide whether newly missing local audio files for a book should be uploaded now.
/// Manual syncs, background books, native audio, batches of `AUTO_AUDIO_BATCH_MIN_FILES`+,
/// or clips quiet for `AUTO_AUDIO_QUIET_SECS` upload immediately.
pub fn should_upload_audio_batch(
    manual: bool,
    is_active_reader_book: bool,
    missing_rel_paths: &[&str],
    newest_mtime_secs: Option<u64>,
    now_secs: u64,
) -> bool {
    if missing_rel_paths.is_empty() {
        return false;
    }
    if manual || !is_active_reader_book {
        return true;
    }
    if missing_rel_paths
        .iter()
        .any(|rel| rel.starts_with("native/"))
    {
        return true;
    }
    if missing_rel_paths.len() >= AUTO_AUDIO_BATCH_MIN_FILES {
        return true;
    }
    match newest_mtime_secs {
        Some(ts) if ts > 0 => now_secs.saturating_sub(ts) >= AUTO_AUDIO_QUIET_SECS,
        _ => true,
    }
}

/// Build uncompressed (`STORED`) incremental audio pack ZIP files directly on disk
/// inside `staging_dir` (at most `max_pack_bytes` per pack), streaming every source
/// file and SHA-256 hash so large packs never buffer in RAM.
pub fn build_audio_pack_zips_to_dir(
    files: &[(String, PathBuf)],
    staging_dir: &Path,
    max_pack_bytes: u64,
) -> Result<Vec<(CloudAudioPack, PathBuf)>, String> {
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    fs::create_dir_all(staging_dir).map_err(|e| e.to_string())?;
    let limit = if max_pack_bytes == 0 {
        DEFAULT_AUDIO_PACK_MAX_BYTES
    } else {
        max_pack_bytes
    };
    let mut packs = Vec::new();
    let mut batch: Vec<(String, PathBuf)> = Vec::new();
    let mut batch_bytes = 0u64;
    let mut seq = 0u32;

    let flush_batch = |batch: &mut Vec<(String, PathBuf)>,
                       packs: &mut Vec<(CloudAudioPack, PathBuf)>,
                       seq: &mut u32|
     -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        *seq += 1;
        let tmp_path = staging_dir.join(format!("pack_{}_{}.zip", std::process::id(), *seq));
        let mut included = Vec::new();
        let write_res: Result<(), String> = (|| {
            let file = File::create(&tmp_path).map_err(|e| e.to_string())?;
            let mut zw = ZipWriter::new(io::BufWriter::new(file));
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            let mut buf = [0u8; 64 * 1024];
            for (rel, path) in batch.drain(..) {
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() || meta.len() == 0 || meta.len() > lan::MAX_AUDIO_FILE_BYTES {
                    continue;
                }
                let Ok(mut src) = File::open(&path) else {
                    continue;
                };
                zw.start_file(&rel, opts).map_err(|e| e.to_string())?;
                loop {
                    let n = src.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    zw.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                }
                included.push(rel);
            }
            let mut writer = zw.finish().map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
        if included.is_empty() {
            let _ = fs::remove_file(&tmp_path);
            return Ok(());
        }
        let hash = sha256_file_prefix16(&tmp_path).inspect_err(|_| {
            let _ = fs::remove_file(&tmp_path);
        })?;
        let bytes = fs::metadata(&tmp_path)
            .map(|m| m.len())
            .map_err(|e| e.to_string())?;
        packs.push((
            CloudAudioPack {
                hash,
                bytes,
                files: included,
            },
            tmp_path,
        ));
        Ok(())
    };

    for (rel, path) in files {
        let len = path.metadata().ok().map(|m| m.len()).unwrap_or(0);
        if len == 0 || len > lan::MAX_AUDIO_FILE_BYTES {
            continue;
        }
        if !batch.is_empty() && batch_bytes + len > limit {
            flush_batch(&mut batch, &mut packs, &mut seq)?;
            batch_bytes = 0;
        }
        batch.push((rel.clone(), path.clone()));
        batch_bytes += len;
    }
    flush_batch(&mut batch, &mut packs, &mut seq)?;
    Ok(packs)
}

fn sha256_file_prefix16(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(crate::pake::hex_encode(&h.finalize())[..16].to_owned())
}

/// Stream-verify a downloaded audio pack ZIP's 16-hex SHA-256 prefix and extract
/// validated missing audio files into `target_dir` atomically.
pub fn extract_audio_pack_zip_to_dir(
    zip_path: &Path,
    expected_hash: &str,
    target_dir: &Path,
) -> Result<usize, String> {
    let actual_hash = sha256_file_prefix16(zip_path)?;
    if !actual_hash.eq_ignore_ascii_case(expected_hash) {
        return Err("Downloaded audio pack failed SHA-256 verification.".to_owned());
    }
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut za = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut written = 0usize;
    let mut buf = [0u8; 64 * 1024];
    for i in 0..za.len() {
        let Ok(mut entry) = za.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            continue;
        };
        let size = entry.size();
        if !lan::is_valid_audio_rel_path(&name) || size == 0 || size > lan::MAX_AUDIO_FILE_BYTES {
            continue;
        }
        let dest = target_dir.join(&name);
        if dest
            .metadata()
            .ok()
            .is_some_and(|m| m.is_file() && m.len() == size)
        {
            continue;
        }
        if let Some(parent) = dest.parent()
            && fs::create_dir_all(parent).is_err()
        {
            continue;
        }
        let tmp = dest.with_extension(format!("tmp.{}", std::process::id()));
        let copy_ok = (|| -> io::Result<u64> {
            let mut out = File::create(&tmp)?;
            let mut total = 0u64;
            loop {
                let n = entry.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > lan::MAX_AUDIO_FILE_BYTES {
                    return Err(io::Error::other("audio entry exceeded max bytes"));
                }
                out.write_all(&buf[..n])?;
            }
            out.flush()?;
            Ok(total)
        })();
        match copy_ok {
            Ok(n) if n > 0 => {
                if fs::rename(&tmp, &dest).is_err() {
                    let _ = fs::copy(&tmp, &dest);
                    let _ = fs::remove_file(&tmp);
                }
                written += 1;
            }
            _ => {
                let _ = fs::remove_file(&tmp);
            }
        }
    }
    Ok(written)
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

    #[test]
    fn api_arg_pkce_batch_and_audio_pack_round_trip() {
        assert_eq!(
            api_arg_header(r#"{"path":"/books/雾渡😀.epub"}"#),
            r#"{"path":"/books/\u96fe\u6e21\ud83d\ude00.epub"}"#
        );
        let (verifier, challenge) = generate_pkce_pair().unwrap();
        assert_eq!(verifier.len(), 43);
        assert_eq!(challenge, pkce_challenge(&verifier));

        assert!(!should_upload_audio_batch(false, true, &[], None, 1000));
        assert!(should_upload_audio_batch(
            false,
            true,
            &["native/0.mp3"],
            Some(999),
            1000
        ));
        assert!(!should_upload_audio_batch(
            false,
            true,
            &["0123456789abcdef.mp3"],
            Some(950),
            1000
        ));
        assert!(should_upload_audio_batch(
            false,
            true,
            &["0123456789abcdef.mp3"],
            Some(600),
            1000
        ));

        let tmp =
            std::env::temp_dir().join(format!("yedu_dropbox_pack_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("src");
        let stage_dir = tmp.join("stage");
        let dst_dir = tmp.join("dst");
        fs::create_dir_all(src_dir.join("native")).unwrap();
        let clip_a = src_dir.join("0123456789abcdef.mp3");
        let clip_b = src_dir.join("native/0.json");
        fs::write(&clip_a, b"fake-mp3-bytes").unwrap();
        fs::write(&clip_b, b"{\"spans\":[]}").unwrap();

        let packs = build_audio_pack_zips_to_dir(
            &[
                ("0123456789abcdef.mp3".into(), clip_a),
                ("native/0.json".into(), clip_b),
            ],
            &stage_dir,
            DEFAULT_AUDIO_PACK_MAX_BYTES,
        )
        .unwrap();
        assert_eq!(packs.len(), 1);
        let (meta, zip_path) = &packs[0];
        assert_eq!(meta.files.len(), 2);
        assert!(is_audio_pack_hash(&meta.hash));

        let extracted = extract_audio_pack_zip_to_dir(zip_path, &meta.hash, &dst_dir).unwrap();
        assert_eq!(extracted, 2);
        assert_eq!(
            fs::read(dst_dir.join("0123456789abcdef.mp3")).unwrap(),
            b"fake-mp3-bytes"
        );
        // Second extraction skips identical existing files.
        let extracted2 = extract_audio_pack_zip_to_dir(zip_path, &meta.hash, &dst_dir).unwrap();
        assert_eq!(extracted2, 0);
        // Wrong hash is rejected.
        assert!(extract_audio_pack_zip_to_dir(zip_path, "0000000000000000", &dst_dir).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }
}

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
use crate::lan_wire::LeftOut;
use hanstat_reading_core::salvage;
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
/// `account_info.read` is for the name of the account and the free space only.
/// Sign-ins from before 2026-12-30 don't have it, and can't get it later.
pub const OAUTH_SCOPES: &str =
    "account_info.read files.metadata.read files.content.read files.content.write";
pub const STATE_VERSION: u32 = 1;
pub const DEVICES_FOLDER: &str = "/devices";
pub const BOOKS_FOLDER: &str = "/books";
pub const ANALYSIS_FOLDER: &str = "/analysis";
pub const AUDIO_FOLDER: &str = "/audio";
pub const VOICES_FOLDER: &str = "/voices";
pub const REVIEW_FOLDER: &str = "/review-v1";
pub const REVIEW_MEDIA_FOLDER: &str = "/review-media";
pub const ASSETS_FONTS_FOLDER: &str = "/assets/fonts";
pub const ASSETS_VN_BG_FOLDER: &str = "/assets/vn-backgrounds";
pub const ASSETS_GOAL_SOUND_FOLDER: &str = "/assets/goal-sound";
pub const ASSETS_DICTS_FOLDER: &str = "/assets/dicts";
pub const ASSETS_COVERS_FOLDER: &str = "/assets/covers";
/// Legacy Android-only dictionary folder prior to 2026-12-19 path unification.
/// Android migrates existing bundles from this folder into [`ASSETS_DICTS_FOLDER`] via `move_v2`.
pub const LEGACY_ANDROID_DICTS_FOLDER: &str = "/assets/dictionaries";
pub const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;
pub const STATE_SIDECAR_THRESHOLD_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_CLOUD_FONT_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_CLOUD_VN_BG_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_CLOUD_GOAL_SOUND_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_COVER_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CLOUD_DICT_BUNDLE_BYTES: u64 = 120 * 1024 * 1024;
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
    /// Portable book analysis uploaded to `/analysis/<id>/<hash>.zst`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<crate::analysis::AnalysisMeta>,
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

impl DeviceCloudState {
    /// The kept pictures its covers were cut from, of books and comics.
    pub fn cover_pictures(&self) -> std::collections::BTreeSet<String> {
        let shelves = self.books.values().filter_map(|b| b.shelf.as_ref());
        lan::cover_pictures(shelves, self.settings.comics.as_ref())
    }
}

/// Remote Dropbox path for a custom `.voice` archive.
pub fn cloud_voice_path(voice_id: &str) -> String {
    format!("{VOICES_FOLDER}/{voice_id}.voice")
}

/// Remote Dropbox path for a device's state file.
pub fn device_state_path(device_id: &str) -> String {
    format!("{DEVICES_FOLDER}/{device_id}.json")
}

/// Optional sidecar path for oversized vocab/saved-words payloads when the main
/// device state approaches [`MAX_STATE_BYTES`].
pub fn device_extra_state_path(device_id: &str) -> String {
    format!("{DEVICES_FOLDER}/{device_id}_extra.json")
}

/// Optional sidecar state uploaded to `/devices/<device_id>_extra.json` when the
/// primary `/devices/<device_id>.json` approaches [`MAX_STATE_BYTES`].
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DeviceExtraState {
    pub version: u32,
    pub device_id: String,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_words: Option<lan::SavedWordsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<lan::VocabularyConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_known: Option<lan::AnkiKnownSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comics: Option<serde_json::Value>,
    // What versions up to 2027.01.01.01 don't take in the first file, which
    // they would refuse or cut down. They don't look for it here.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, CloudBookState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SyncSession>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_ratings: Option<lan::BookStyleRatingsSync>,
}

impl DeviceExtraState {
    pub fn is_empty(&self) -> bool {
        self.saved_words.is_none()
            && self.vocabulary.is_none()
            && self.anki_known.is_none()
            && self.comics.is_none()
            && self.books.is_empty()
            && self.sessions.is_empty()
            && self.style_ratings.is_none()
    }

    /// Put everything back into the state it belongs to.
    fn give_back(&mut self, state: &mut DeviceCloudState) {
        let s = &mut state.settings;
        s.saved_words = s.saved_words.take().or(self.saved_words.take());
        s.vocabulary = s.vocabulary.take().or(self.vocabulary.take());
        s.anki_known = s.anki_known.take().or(self.anki_known.take());
        s.comics = s.comics.take().or(self.comics.take());
        for (id, book) in std::mem::take(&mut self.books) {
            state.books.entry(id).or_insert(book);
        }
        state.sessions.append(&mut self.sessions);
        if let Some(more) = self.style_ratings.take() {
            let ratings = s.book_style_ratings.get_or_insert_default();
            ratings.merge(&more);
        }
    }
}

pub struct DeviceUpload {
    pub main: Vec<u8>,
    pub extra: Option<Vec<u8>>,
    /// What there was no room for.
    pub left_out: Vec<String>,
}

/// Prepare both files before publishing either. A device that skips a large
/// sidecar would advertise a successful sync without its vocabulary.
pub fn device_upload(state: &mut DeviceCloudState) -> Result<DeviceUpload, String> {
    fit_state(
        state,
        STATE_SIDECAR_THRESHOLD_BYTES,
        MAX_STATE_BYTES as usize,
    )
}

/// [`pack_state`], with less of what there is most of if it has no room.
fn fit_state(
    state: &mut DeviceCloudState,
    threshold: usize,
    limit: usize,
) -> Result<DeviceUpload, String> {
    let mut left_out = Vec::new();
    let mut error = match pack_state(state, threshold, limit) {
        Ok(upload) => return Ok(upload),
        Err(e) => e,
    };
    // Sessions are left out first: every device that saw them has them.
    let all = state.sessions.len();
    while state.sessions.len() > lan::MAX_SYNC_SESSIONS {
        let keep = (state.sessions.len() / 2).max(lan::MAX_SYNC_SESSIONS);
        newest_first(&mut state.sessions);
        state.sessions.truncate(keep);
        match pack_state(state, threshold, limit) {
            Ok(mut upload) => {
                upload.left_out = vec![sessions_left_out(all - keep)];
                return Ok(upload);
            }
            Err(e) => error = e,
        }
    }
    if all > state.sessions.len() {
        left_out.push(sessions_left_out(all - state.sessions.len()));
    }
    let words = lan::clean_settings_for(&mut state.settings, lan::WordLimits::OLD);
    left_out.extend(
        words
            .iter()
            .map(|w| format!("Dropbox had no room for {w}.")),
    );
    if let Ok(mut upload) = pack_state(state, threshold, limit) {
        upload.left_out = left_out;
        return Ok(upload);
    }
    Err(error)
}

fn sessions_left_out(n: usize) -> String {
    format!("Dropbox had no room for the {n} oldest reading sessions.")
}

fn newest_first(sessions: &mut [SyncSession]) {
    sessions.sort_by(|a, b| {
        b.ended_secs
            .cmp(&a.ended_secs)
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// The ids of the books that were read or added last.
fn newest_books(books: &BTreeMap<String, CloudBookState>, max: usize) -> Vec<String> {
    let at = |b: &CloudBookState| b.place.as_ref().map_or(0, |p| p.updated_at).max(b.added_at);
    let mut ranked: Vec<_> = books.iter().map(|(id, b)| (at(b), id)).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    ranked
        .into_iter()
        .take(max)
        .map(|(_, id)| id.clone())
        .collect()
}

/// Move what older versions don't take into the second file.
fn overflow(state: &mut DeviceCloudState, extra: &mut DeviceExtraState) {
    if state.books.len() > lan::MAX_BOOKS {
        let all = std::mem::take(&mut state.books);
        let first = newest_books(&all, lan::MAX_BOOKS);
        let first: std::collections::BTreeSet<_> = first.into_iter().collect();
        (state.books, extra.books) = all.into_iter().partition(|(id, _)| first.contains(id));
    }
    if state.sessions.len() > lan::MAX_SYNC_SESSIONS {
        newest_first(&mut state.sessions);
        extra.sessions = state.sessions.split_off(lan::MAX_SYNC_SESSIONS);
    }
    let old = lan::WordLimits::OLD.ratings;
    if let Some(ratings) = &mut state.settings.book_style_ratings
        && ratings.books.len() > old
    {
        let mut ranked: Vec<_> = std::mem::take(&mut ratings.books).into_iter().collect();
        ranked.sort_by_key(|(_, r)| std::cmp::Reverse(r.updated_at));
        let rest = ranked.split_off(old);
        ratings.books = ranked.into_iter().collect();
        extra.style_ratings = Some(lan::BookStyleRatingsSync {
            books: rest.into_iter().collect(),
        });
    }
}

fn pack_state(
    state: &mut DeviceCloudState,
    threshold: usize,
    limit: usize,
) -> Result<DeviceUpload, String> {
    let mut extra = DeviceExtraState {
        version: state.version,
        device_id: state.device_id.clone(),
        updated_at: state.updated_at,
        ..Default::default()
    };
    overflow(state, &mut extra);
    let packed = split_state(state, &mut extra, threshold, limit);
    extra.give_back(state);
    packed
}

fn split_state(
    state: &mut DeviceCloudState,
    extra: &mut DeviceExtraState,
    threshold: usize,
    limit: usize,
) -> Result<DeviceUpload, String> {
    let done = |main, extra| DeviceUpload {
        main,
        extra,
        left_out: Vec::new(),
    };
    let main = serde_json::to_vec(&state).map_err(|e| e.to_string())?;
    let second = if extra.is_empty() {
        None
    } else {
        Some(serde_json::to_vec(&extra).map_err(|e| e.to_string())?)
    };
    let fits = second.as_ref().is_none_or(|bytes| bytes.len() <= limit);
    if main.len() <= threshold && fits {
        return Ok(done(main, second));
    }
    let mut fallback = (main.len() <= limit && fits).then(|| done(main, second));
    // Try whole-section splits, considering Anki and saved words before
    // moving vocabulary or comics. Both files must fit the download limit.
    let s = &state.settings;
    let available = u8::from(s.anki_known.is_some())
        | (u8::from(s.saved_words.is_some()) << 1)
        | (u8::from(s.vocabulary.is_some()) << 2)
        | (u8::from(s.comics.is_some()) << 3);
    for mask in 1..=available {
        if mask & available != mask {
            continue;
        }
        let swap = |s: &mut lan::PortableSettings, e: &mut DeviceExtraState| {
            if mask & 1 != 0 {
                std::mem::swap(&mut s.anki_known, &mut e.anki_known);
            }
            if mask & 2 != 0 {
                std::mem::swap(&mut s.saved_words, &mut e.saved_words);
            }
            if mask & 4 != 0 {
                std::mem::swap(&mut s.vocabulary, &mut e.vocabulary);
            }
            if mask & 8 != 0 {
                std::mem::swap(&mut s.comics, &mut e.comics);
            }
        };
        swap(&mut state.settings, extra);
        let second = serde_json::to_vec(&extra);
        let first = second
            .as_ref()
            .is_ok_and(|bytes| bytes.len() <= limit)
            .then(|| serde_json::to_vec(&state));
        swap(&mut state.settings, extra);
        let extra = Some(second.map_err(|e| e.to_string())?);
        let Some(first) = first else { continue };
        let main = first.map_err(|e| e.to_string())?;
        if main.len() <= threshold {
            return Ok(done(main, extra));
        }
        if main.len() <= limit && fallback.is_none() {
            fallback = Some(done(main, extra));
        }
    }
    fallback.ok_or_else(|| format!("Dropbox sync data cannot fit in two files of up to {limit} bytes each. No device state was published."))
}

/// Return Dropbox paths of compacted/replaced audio packs for `book_id` that are
/// no longer referenced by either `new_packs` or any other remote device's `other_device_packs`.
pub fn obsolete_audio_pack_paths(
    book_id: &str,
    old_packs: &[CloudAudioPack],
    new_packs: &[CloudAudioPack],
    other_device_packs: &[CloudAudioPack],
) -> Vec<String> {
    if !lan::is_book_id(book_id) {
        return Vec::new();
    }
    let keep: std::collections::BTreeSet<&str> = new_packs
        .iter()
        .chain(other_device_packs.iter())
        .map(|p| p.hash.as_str())
        .collect();
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for old in old_packs {
        if is_audio_pack_hash(&old.hash)
            && !keep.contains(old.hash.as_str())
            && seen.insert(old.hash.as_str())
        {
            out.push(cloud_audio_pack_path(book_id, &old.hash));
        }
    }
    out
}

/// Read what a device wrote, `/devices/<id>.json` and, if it has one, its
/// `_extra.json`. What can't be read or isn't valid is left out and told, so
/// that all the rest is synced. An error: nothing of it can be used.
pub fn read_device_state(
    json: &[u8],
    extra: Option<&[u8]>,
) -> Result<(DeviceCloudState, Vec<String>), String> {
    let (mut state, mut entries) =
        salvage::read::<DeviceCloudState>(json).map_err(|e| e.to_string())?;
    if state.version != STATE_VERSION || !is_device_id(&state.device_id) {
        validate_device_state(&state)?;
    }
    let mut notes = Vec::new();
    if let Some(extra) = extra {
        match salvage::read::<DeviceExtraState>(extra) {
            Ok((extra, _))
                if (!extra.device_id.is_empty() && extra.device_id != state.device_id)
                    || (extra.updated_at != 0 && extra.updated_at != state.updated_at)
                    || (extra.version != 0 && extra.version != state.version) =>
            {
                notes.push(
                    "Its second file belongs to a different sync and was skipped. Sync again."
                        .to_owned(),
                );
            }
            Ok((mut extra, bad)) => {
                entries += bad;
                extra.give_back(&mut state);
            }
            Err(_) => notes.push("Its words could not be read.".to_owned()),
        }
    }
    let books = state.books.len();
    let settings = lan::clean_settings(&mut state.settings);
    lan::clean_tombstones(&mut state.tombstones);
    state
        .books
        .values_mut()
        .for_each(|b| lan::clean_place(&mut b.place));
    if validate_device_state(&state).is_err() {
        sanitize_device_state(&mut state);
        validate_device_state(&state)?;
    }
    let left_out = LeftOut {
        entries,
        settings,
        books: books - state.books.len(),
        ..Default::default()
    };
    notes.extend(left_out.notes(""));
    Ok((state, notes))
}

/// Sanitize a `DeviceCloudState` in-place before uploading so oversized fields,
/// control characters, duplicate session IDs, or tombstone growth can never cause
/// upload or remote validation failure.
pub fn sanitize_device_state(state: &mut DeviceCloudState) {
    state.version = STATE_VERSION;
    state
        .books
        .retain(|id, b| id == &b.id && lan::is_book_id(id));
    for book in state.books.values_mut() {
        lan::clean_title(&mut book.title, 1024);
        book.filename = lan::clean_filename(&book.filename, &book.id, book.format);
        if book
            .bytes
            .is_some_and(|sz| sz == 0 || sz > book.format.max_bytes())
        {
            book.bytes = None;
            book.has_cloud_file = false;
        }
        lan::clean_place(&mut book.place);
        if let Some(shelf) = &mut book.shelf {
            lan::clean_shelf(shelf);
        }
        lan::clean_saved_items(&mut book.saved_items);
        book.audio_packs.retain(|p| {
            is_audio_pack_hash(&p.hash)
                && p.bytes > 0
                && p.bytes <= MAX_CLOUD_AUDIO_PACK_BYTES
                && !p.files.is_empty()
                && p.files.len() <= lan::MAX_AUDIO_FILES_PER_BOOK
                && p.files.iter().all(|f| lan::is_valid_audio_rel_path(f))
        });
        book.audio_packs.truncate(MAX_AUDIO_PACKS_PER_BOOK);
        book.analysis
            .take_if(|a| !crate::analysis::is_valid_analysis_meta(a));
    }
    if state.books.len() > lan::MAX_ALL_BOOKS {
        let keep = newest_books(&state.books, lan::MAX_ALL_BOOKS);
        let keep: std::collections::BTreeSet<_> = keep.into_iter().collect();
        state.books.retain(|id, _| keep.contains(id));
    }
    state
        .voices
        .retain(|id, v| id == &v.id && lan::is_voice_id(id));
    for v in state.voices.values_mut() {
        lan::clean_title(&mut v.name, 256);
    }
    while state.voices.len() > MAX_CLOUD_VOICES {
        if let Some(k) = state.voices.keys().next().cloned() {
            state.voices.remove(&k);
        }
    }
    lan::sanitize_settings(&mut state.settings);
    lan::clean_settings(&mut state.settings);
    let mut seen_sessions = std::collections::BTreeSet::new();
    state.sessions.retain(|s| {
        !s.id.trim().is_empty()
            && s.id.len() <= 64
            && !s.id.chars().any(char::is_control)
            && lan::is_book_id(&s.book_id)
            && seen_sessions.insert(s.id.clone())
    });
    for s in &mut state.sessions {
        lan::clean_session(s);
    }
    if state.sessions.len() > lan::MAX_ALL_SESSIONS {
        newest_first(&mut state.sessions);
        state.sessions.truncate(lan::MAX_ALL_SESSIONS);
    }
    lan::clean_tombstones(&mut state.tombstones);
}

/// Remote Dropbox path for an uploaded book binary.
pub fn cloud_book_path(book_id: &str, format: BookFormat) -> String {
    format!("{BOOKS_FOLDER}/{book_id}.{}", format.extension())
}

/// Remote Dropbox path for an immutable audio pack ZIP.
pub fn cloud_audio_pack_path(book_id: &str, pack_hash: &str) -> String {
    format!("{AUDIO_FOLDER}/{book_id}/{pack_hash}.zip")
}

/// Remote Dropbox path for a portable book analysis blob.
pub fn cloud_analysis_path(book_id: &str, hash: &str) -> String {
    format!("{ANALYSIS_FOLDER}/{book_id}/{hash}.zst")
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

fn is_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Validate a parsed `DeviceCloudState` received from Dropbox before applying any of it.
pub fn validate_device_state(state: &DeviceCloudState) -> Result<(), &'static str> {
    if state.version != STATE_VERSION {
        return Err("Unsupported Dropbox sync state version.");
    }
    if !is_device_id(&state.device_id) {
        return Err("Invalid Dropbox device identifier.");
    }
    if state.books.len() > lan::MAX_ALL_BOOKS {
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
            || book
                .analysis
                .as_ref()
                .is_some_and(|a| !crate::analysis::is_valid_analysis_meta(a))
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
    fn split_upload_preserves_vocabulary_and_rejects_stale_or_oversized_files() {
        let mut state = DeviceCloudState {
            version: STATE_VERSION,
            device_id: "reader".into(),
            updated_at: 20,
            ..Default::default()
        };
        let threshold = serde_json::to_vec(&state).unwrap().len();
        state.settings.vocabulary = Some(lan::VocabularyConfig {
            marked_zh: vec!["渡口".into()],
            ..Default::default()
        });
        let original = state.clone();
        let upload = pack_state(&mut state, threshold, 4096).unwrap();
        assert_eq!(state, original);
        assert!(upload.extra.is_some());
        let (roundtrip, notes) = read_device_state(&upload.main, upload.extra.as_deref()).unwrap();
        assert!(notes.is_empty());
        assert_eq!(roundtrip, original);
        let mut stale: DeviceExtraState =
            serde_json::from_slice(upload.extra.as_ref().unwrap()).unwrap();
        stale.updated_at -= 1;
        let bytes = serde_json::to_vec(&stale).unwrap();
        let (read, notes) = read_device_state(&upload.main, Some(&bytes)).unwrap();
        assert!(read.settings.vocabulary.is_none());
        assert!(!notes.is_empty());
        assert!(pack_state(&mut state, 10, 30).is_err());
        assert_eq!(state, original);
    }

    /// Older versions take the first file as it is and find no more in it
    /// than they can hold. This one gets everything back.
    #[test]
    fn what_older_versions_dont_take_is_in_the_second_file() {
        let id = |n: usize| format!("{n:064x}");
        let books = (0..lan::MAX_BOOKS + 30).map(|n| {
            let book = serde_json::json!({"id": id(n), "title": "雾渡", "filename": "a.epub",
                "format": "epub", "added_at": n + 1});
            (id(n), serde_json::from_value(book).unwrap())
        });
        let sessions = (0..lan::MAX_SYNC_SESSIONS + 7).map(|n| {
            let s = serde_json::json!({"id": format!("s{n}"), "book_id": id(1), "book_title": "雾渡",
                "day_epoch": 1, "started_secs": n, "ended_secs": n + 1, "read_secs": 1,
                "read_chars": 1});
            serde_json::from_value(s).unwrap()
        });
        let rating = |n: u64| lan::BookStyleRatingSync {
            score_hundredths: 500,
            style_offset_hundredths: 0,
            updated_at: n,
        };
        let old = lan::WordLimits::OLD.ratings;
        let mut state = DeviceCloudState {
            version: STATE_VERSION,
            device_id: "desk".into(),
            updated_at: 9,
            books: books.collect(),
            sessions: sessions.collect(),
            ..Default::default()
        };
        state.settings.book_style_ratings = Some(lan::BookStyleRatingsSync {
            books: (0..old + 3)
                .map(|n| (id(n), rating(n as u64 + 1)))
                .collect(),
        });
        newest_first(&mut state.sessions);
        let original = state.clone();
        let upload = device_upload(&mut state).unwrap();
        assert!(state == original && upload.left_out.is_empty());

        let first: DeviceCloudState = serde_json::from_slice(&upload.main).unwrap();
        assert_eq!(first.books.len(), lan::MAX_BOOKS);
        // The ones added last.
        assert!(!first.books.contains_key(&id(29)) && first.books.contains_key(&id(30)));
        assert_eq!(first.sessions.len(), lan::MAX_SYNC_SESSIONS);
        assert_eq!(first.settings.book_style_ratings.unwrap().books.len(), old);
        let (whole, notes) = read_device_state(&upload.main, upload.extra.as_deref()).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(whole == original);

        // No room for all of it: the newest sessions stay, and it says so.
        let limit = upload.main.len() + upload.extra.unwrap().len();
        for n in 0..3 * lan::MAX_SYNC_SESSIONS {
            let mut s = original.sessions[0].clone();
            (s.id, s.ended_secs) = (format!("old{n}"), 0);
            state.sessions.push(s);
        }
        let upload = fit_state(&mut state, limit, limit).unwrap();
        assert_eq!(upload.left_out.len(), 1, "{:?}", upload.left_out);
        let (got, _) = read_device_state(&upload.main, upload.extra.as_deref()).unwrap();
        assert!(got.sessions.len() >= lan::MAX_SYNC_SESSIONS);
        assert!(got.sessions.iter().any(|s| s.id == original.sessions[0].id));
    }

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
        assert!(url.contains("account_info.read"));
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
                analysis: None,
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
    fn covers_are_told_and_their_pictures_known() {
        use hanstat_reading_core::cover::{CoverMark, Frame};
        let mark = |c: &str| CoverMark {
            at: 5,
            picture: Some(c.repeat(64)),
            frame: Frame::ALL,
            ..Default::default()
        };
        let mut state = DeviceCloudState::default();
        for (n, cover) in [("1", Some(mark("a"))), ("2", None), ("3", Some(mark("?")))] {
            let mut shelf = lan::ShelfMeta {
                author: Some("刘\u{7}慈欣".into()),
                author_at: 7,
                cover,
                ..Default::default()
            };
            lan::clean_shelf(&mut shelf);
            assert_eq!(shelf.author.as_deref(), Some("刘慈欣"));
            assert_eq!(shelf.cover.is_some(), n == "1", "not the name of a picture");
            let book = CloudBookState {
                id: n.repeat(64),
                title: n.into(),
                filename: "a.epub".into(),
                format: BookFormat::Epub,
                bytes: None,
                has_cloud_file: false,
                place: None,
                options: None,
                shelf: Some(shelf),
                saved_items: Vec::new(),
                audio_packs: Vec::new(),
                analysis: None,
                added_at: 0,
            };
            state.books.insert(n.repeat(64), book);
        }
        state.settings.comics = Some(serde_json::json!({"comics": [
            {"id": "x", "cover": serde_json::to_value(mark("b")).unwrap()},
            {"id": "y"},
        ]}));
        let names = state.cover_pictures();
        assert_eq!(names, ["a".repeat(64), "b".repeat(64)].into());
    }

    #[test]
    fn a_damaged_device_state_is_read_as_far_as_possible() {
        let id = |n: usize| format!("{n:064x}");
        let book = |n: usize| {
            serde_json::json!({"id": id(n), "title": "雾渡", "filename": "a.epub", "format": "epub",
                "place": {"locator": {"spine": 1, "source": 2}, "revision": id(9), "base": null}})
        };
        let mut state = serde_json::json!({
            "version": STATE_VERSION, "device_id": "phone-1", "updated_at": 1.7e9,
            "books": {id(1): book(1), id(2): book(2), id(3): book(3), id(4): book(4), id(5): book(6)},
            "settings": {
                "typography": {"sans_default": true, "font_size": 5000, "line_spacing_hundredths": 150,
                    "paragraph_spacing_hundredths": null, "margins_hundredths": 100},
                "theme": {"id": "x", "dark": true, "paper": "red", "ink": "#000000"},
                "skip_hapax": "yes",
                "custom_columns": {"columns": [{"id": "a", "name": "A", "kind": "new kind"}]},
            },
            "sessions": [{"id": "s"}],
            "tombstones": {"deleted_books": {"nonsense": 5, id(8): 5}},
        });
        state["books"][id(2)]["format"] = "pdf".into();
        state["books"][id(3)]["place"]["revision"] = "x".into();
        state["books"][id(4)]["place"]["locator"]["spine"] =
            serde_json::json!(1.757595773650582e19);
        let extra =
            serde_json::json!({"vocabulary": {"marked_zh": ["渡口", 5]}, "comics": {"a": 1}});
        let (got, notes) = read_device_state(
            state.to_string().as_bytes(),
            Some(extra.to_string().as_bytes()),
        )
        .unwrap();
        validate_device_state(&got).unwrap();
        assert_eq!(got.updated_at, 1_700_000_000);
        // 2 has a format that is not known here, 5 another book in its place.
        assert_eq!(
            got.books.keys().collect::<Vec<_>>(),
            [&id(1), &id(3), &id(4)]
        );
        assert!(got.books[&id(1)].place.is_some());
        assert!(got.books[&id(3)].place.is_none() && got.books[&id(4)].place.is_none());
        assert_eq!(got.settings.typography.unwrap().font_size, 96);
        assert!(got.settings.theme.is_none() && got.settings.skip_hapax.is_none());
        assert_eq!(got.settings.vocabulary.unwrap().marked_zh, ["渡口"]);
        assert!(got.settings.comics.is_some());
        assert_eq!(got.tombstones.deleted_books.len(), 1);
        assert_eq!(notes.len(), 3, "{notes:?}");

        assert!(read_device_state(b"{\"version\": 1", None).is_err());
        assert!(read_device_state(b"{\"version\": 2, \"device_id\": \"a\"}", None).is_err());
        let (_, notes) =
            read_device_state(b"{\"version\": 1, \"device_id\": \"a\"}", None).unwrap();
        assert!(notes.is_empty());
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

    #[test]
    fn sanitize_device_state_and_obsolete_audio_pack_cleanup() {
        let book_id = "a".repeat(64);
        let mut state = DeviceCloudState {
            version: 0,
            device_id: "desk_01".into(),
            device_name: "Workstation".into(),
            platform: "desktop".into(),
            updated_at: 1_770_000_000,
            books: BTreeMap::from([(
                book_id.clone(),
                CloudBookState {
                    id: book_id.clone(),
                    title: "长".repeat(500), // > 1024 UTF-8 bytes
                    filename: "bad/name:file.epub".into(),
                    format: BookFormat::Epub,
                    bytes: Some(1024),
                    has_cloud_file: true,
                    place: None,
                    options: None,
                    shelf: None,
                    saved_items: vec![SavedItem {
                        id: "s1".into(),
                        spine: 0,
                        start: 1,
                        end: 5,
                        passage: Some("文".repeat(2000)), // > 4096 bytes
                        note: "注".repeat(2000),
                        updated_at: 100,
                    }],
                    audio_packs: Vec::new(),
                    analysis: None,
                    added_at: 100,
                },
            )]),
            settings: PortableSettings {
                custom_columns: Some(lan::CustomColumnsSync {
                    columns: vec![lan::CustomColumnDefSync {
                        id: "1".into(),
                        name: "Notes".into(),
                        kind: "text".into(),
                        created_at: 1,
                        ..Default::default()
                    }],
                    values: BTreeMap::from([(
                        book_id.clone(),
                        BTreeMap::from([("1".into(), "x".repeat(5_000))]), // > 4096 bytes
                    )]),
                    ..Default::default()
                }),
                ..Default::default()
            },
            sessions: Vec::new(),
            voices: BTreeMap::new(),
            tombstones: SyncTombstones::default(),
        };
        assert!(validate_device_state(&state).is_err());
        sanitize_device_state(&mut state);
        assert!(validate_device_state(&state).is_ok());

        let old_p1 = CloudAudioPack {
            hash: "0123456789abcdef".into(),
            bytes: 100,
            files: vec!["native/0.mp3".into()],
        };
        let old_p2 = CloudAudioPack {
            hash: "fedcba9876543210".into(),
            bytes: 100,
            files: vec!["native/1.mp3".into()],
        };
        let compacted = CloudAudioPack {
            hash: "aaaaaaaaaaaaaaaa".into(),
            bytes: 200,
            files: vec!["native/0.mp3".into(), "native/1.mp3".into()],
        };
        // old_p2 is still referenced by another device, so only old_p1 is safe to delete.
        let obsolete =
            obsolete_audio_pack_paths(&book_id, &[old_p1, old_p2.clone()], &[compacted], &[old_p2]);
        assert_eq!(
            obsolete,
            vec![cloud_audio_pack_path(&book_id, "0123456789abcdef")]
        );
    }
}

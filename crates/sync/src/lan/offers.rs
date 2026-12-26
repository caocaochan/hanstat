//! What each side offers, chooses and sends.

use super::*;

/// One audio asset belonging to a book (DuChinese native narration, Azure MP3 clip,
/// Local Qwen3-TTS Opus clip, or voice profile metadata).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AudioFileOffer {
    pub path: String,
    pub bytes: u64,
}

/// Strictly validate a relative book-audio path so path traversal is impossible.
/// Permitted forms:
/// - `<16 lowercase hex>.mp3` or `<16 lowercase hex>.opus`
/// - `native/<canonical u32>.mp3` or `native/<canonical u32>.json`
/// - `profiles/<16 lowercase hex>.json`
/// - `imported-voice.json`
pub fn is_valid_audio_rel_path(path: &str) -> bool {
    fn is_hex16(s: &str) -> bool {
        s.len() == 16
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
    if path == "imported-voice.json" {
        return true;
    }
    if let Some(rest) = path.strip_prefix("native/") {
        if let Some((idx, ext)) = rest.split_once('.')
            && let Ok(n) = idx.parse::<u32>()
        {
            return idx == n.to_string() && matches!(ext, "mp3" | "json");
        }
        return false;
    }
    if let Some(rest) = path.strip_prefix("profiles/") {
        return rest.strip_suffix(".json").is_some_and(is_hex16);
    }
    path.rsplit_once('.')
        .is_some_and(|(stem, ext)| is_hex16(stem) && matches!(ext, "mp3" | "opus"))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    /// TXT uses the file name as its title. Paths never go on the wire.
    pub filename: String,
    pub format: BookFormat,
    /// None when only reading progress is offered.
    pub bytes: Option<u64>,
    pub place: Option<Place>,
    #[serde(default)]
    pub options: Option<BookOptions>,
    #[serde(default)]
    pub shelf: Option<ShelfMeta>,
    #[serde(default)]
    pub saved_items: Option<Vec<SavedItem>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_files: Vec<AudioFileOffer>,
    /// Unix milliseconds when this book was imported/re-imported by the user (0 = legacy/unknown).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub added_at: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BookOptions {
    pub encoding: EncodingChoice,
    pub language: LanguageChoice,
    /// Chinese script used for reader typography on peers that offer a choice.
    pub traditional: Option<bool>,
    /// Unix milliseconds when options were explicitly set or reset to Auto (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

pub fn is_book_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn validate_sessions(sessions: &[SyncSession]) -> Result<(), &'static str> {
    if sessions.len() > MAX_SYNC_SESSIONS {
        return Err("Too many reading sessions in this transfer.");
    }
    let mut ids = BTreeSet::new();
    for s in sessions {
        if s.id.trim().is_empty() || s.id.len() > 64 || s.id.chars().any(char::is_control) {
            return Err("The peer sent a reading session with an invalid id.");
        }
        if !ids.insert(s.id.as_str()) {
            return Err("The peer sent a duplicate reading session id.");
        }
        if !is_book_id(&s.book_id) {
            return Err("The peer sent a reading session with an invalid book id.");
        }
        if s.book_title.len() > 512 {
            return Err("The peer sent a reading session with an oversized title.");
        }
        if s.read_secs > 86_400 * 7
            || s.listen_secs > 86_400 * 7
            || s.read_chars > 50_000_000
            || s.listen_chars > 50_000_000
            || s.audio_secs_ms > 86_400_000 * 7
            || s.audio_chars > 50_000_000
            || s.start_progress_bps.is_some_and(|bps| bps > 10_000)
            || s.end_progress_bps.is_some_and(|bps| bps > 10_000)
        {
            return Err("The peer sent a reading session with out-of-range totals.");
        }
    }
    Ok(())
}

pub fn validate_offers(offers: &[Offer]) -> Result<(), &'static str> {
    if offers.len() > MAX_BOOKS {
        return Err("Too many books in this transfer.");
    }
    let mut ids = BTreeSet::new();
    for offer in offers {
        if !is_book_id(&offer.id)
            || offer.title.len() > 1024
            || offer.filename.len() > 255
            || offer.filename.trim().is_empty()
            || offer
                .filename
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
            || offer
                .bytes
                .is_some_and(|size| size == 0 || size > offer.format.max_bytes())
            || offer.place.as_ref().is_some_and(|p| {
                !is_book_id(&p.revision)
                    || p.base.as_ref().is_some_and(|base| !is_book_id(base))
                    || p.history.len() > MAX_PLACE_HISTORY
                    || p.history.iter().any(|h| !is_book_id(h))
                    || p.passage.as_ref().is_some_and(|passage| {
                        passage.chapter.len() > 1024
                            || passage.excerpt.len() > 512
                            || passage
                                .encoding
                                .as_ref()
                                .is_some_and(|encoding| encoding.len() > 64)
                    })
            })
            || offer.shelf.as_ref().is_some_and(|shelf| {
                shelf.title.as_ref().is_some_and(|t| t.len() > 1024)
                    || shelf.series.as_ref().is_some_and(|s| s.len() > 512)
                    || shelf.series_index_tenths.is_some_and(|idx| idx > 100_000)
            })
            || offer.saved_items.as_ref().is_some_and(|items| {
                items.len() > MAX_SAVED_ITEMS_PER_BOOK
                    || items.iter().any(|item| {
                        item.id.trim().is_empty()
                            || item.id.len() > 64
                            || item.id.chars().any(char::is_control)
                            || item.end < item.start
                            || item.passage.as_ref().is_some_and(|p| p.len() > 4096)
                            || item.note.len() > 4096
                    })
            })
            || offer.audio_files.len() > MAX_AUDIO_FILES_PER_BOOK
            || {
                let mut seen_audio = BTreeSet::new();
                offer.audio_files.iter().any(|f| {
                    !is_valid_audio_rel_path(&f.path)
                        || f.bytes == 0
                        || f.bytes > MAX_AUDIO_FILE_BYTES
                        || !seen_audio.insert(f.path.as_str())
                })
            }
            || (offer.bytes.is_none()
                && offer.place.is_none()
                && offer.options.is_none()
                && offer.shelf.is_none()
                && offer.saved_items.is_none()
                && offer.audio_files.is_empty())
            || !ids.insert(offer.id.as_str())
        {
            return Err("The peer sent an invalid book offer.");
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Choice {
    pub id: String,
    pub file: bool,
    pub place: bool,
    #[serde(default)]
    pub options: bool,
    #[serde(default)]
    pub shelf: bool,
    #[serde(default)]
    pub saved_items: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_files: Vec<String>,
}

impl Choice {
    pub fn selected(&self) -> bool {
        self.file
            || self.place
            || self.options
            || self.shelf
            || self.saved_items
            || !self.audio_files.is_empty()
    }
}

/// Resolve in the order agreed over the connection, rejecting duplicate or unoffered requests.
pub fn select<'a>(offers: &'a [Offer], picks: &[Choice]) -> Result<Vec<&'a Offer>, &'static str> {
    if picks.len() > offers.len() {
        return Err("The peer requested more books than were offered.");
    }
    let by_id: BTreeMap<_, _> = offers
        .iter()
        .map(|offer| (offer.id.as_str(), offer))
        .collect();
    let mut used = BTreeSet::new();
    picks
        .iter()
        .map(|pick| {
            let Some(offer) = by_id.get(pick.id.as_str()).copied() else {
                return Err("The peer requested a book outside the offer.");
            };
            let audio_bad = if pick.audio_files.is_empty() {
                false
            } else {
                let offered_audio: BTreeSet<&str> =
                    offer.audio_files.iter().map(|f| f.path.as_str()).collect();
                let mut seen_pick_audio = BTreeSet::new();
                pick.audio_files.iter().any(|p| {
                    !offered_audio.contains(p.as_str()) || !seen_pick_audio.insert(p.as_str())
                })
            };
            if !pick.selected()
                || (pick.file && offer.bytes.is_none())
                || (pick.place && offer.place.is_none())
                || (pick.options && offer.options.is_none())
                || (pick.shelf && offer.shelf.is_none())
                || (pick.saved_items && offer.saved_items.is_none())
                || audio_bad
                || !used.insert(pick.id.as_str())
            {
                return Err("The peer requested data outside the offer.");
            }
            Ok(offer)
        })
        .collect()
}

pub const MAX_LAN_ASSETS: usize = 128;

pub const MAX_LAN_ASSET_BYTES: u64 = 120 * 1024 * 1024;

/// Optional binary asset offered over LAN (custom font, VN background, goal sound, `.voice`, or dict bundle).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AssetOffer {
    /// `"font"`, `"vn_bg"`, `"goal_sound"`, `"voice"`, or `"dict_bundle"`.
    pub kind: String,
    /// Single-segment safe filename (e.g. `"LXGWWenKai.ttf"`, `"local-abc.jpg"`, `"goal-sound.opus"`).
    pub name: String,
    pub bytes: u64,
    /// Unix ms when it was added on the offering device (0 from an older app).
    #[serde(skip_serializing_if = "is_zero")]
    pub added_at: u64,
    /// The file's own time, Unix ms (0 from an older app).
    #[serde(skip_serializing_if = "is_zero")]
    pub modified_at: u64,
    /// [`crate::sync_assets::content_hash`] of a font, background or sound.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// A dictionary's title, revision and update address.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub update_url: String,
}

impl AssetOffer {
    pub fn key(&self) -> String {
        format!("{}/{}", self.kind, self.name)
    }

    /// The names its deletion marks may have.
    pub fn mark_names(&self) -> Vec<String> {
        let mut names = vec![self.name.clone()];
        if !self.title.is_empty() {
            names.extend(crate::sync_assets::dict_mark_names(&self.title));
            names.dedup();
        }
        names
    }
}

pub fn is_valid_asset_offer(offer: &AssetOffer) -> bool {
    is_safe_asset_offer(offer) && offer.bytes <= MAX_LAN_ASSET_BYTES
}

/// A known kind of file with a name that can't leave its folder.
pub fn is_safe_asset_offer(offer: &AssetOffer) -> bool {
    let kind_ok = matches!(
        offer.kind.as_str(),
        "font" | "vn_bg" | "goal_sound" | "voice" | "dict_bundle"
    );
    let name_ok = !offer.name.is_empty()
        && offer.name.len() <= 180
        && !offer.name.starts_with('.')
        && !offer.name.contains('/')
        && !offer.name.contains('\\')
        && !offer.name.contains("..")
        && !offer.name.chars().any(char::is_control);
    kind_ok && name_ok && offer.bytes > 0
}

pub fn validate_assets(assets: &[AssetOffer]) -> Result<(), &'static str> {
    if assets.len() > MAX_LAN_ASSETS {
        return Err("Too many binary assets in LAN sync offer.");
    }
    let mut seen = BTreeSet::new();
    for a in assets {
        if !is_valid_asset_offer(a) || !seen.insert(a.key()) {
            return Err("Invalid or duplicate binary asset in LAN sync offer.");
        }
    }
    Ok(())
}

pub fn select_assets<'a>(
    offered: &'a [AssetOffer],
    keys: &[String],
) -> Result<Vec<&'a AssetOffer>, &'static str> {
    if keys.len() > MAX_LAN_ASSETS {
        return Err("Too many binary assets requested.");
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(keys.len());
    for k in keys {
        if !seen.insert(k.as_str()) {
            return Err("Duplicate binary asset requested.");
        }
        let Some(found) = offered.iter().find(|o| o.key() == *k) else {
            return Err("Requested binary asset is not in the offer.");
        };
        out.push(found);
    }
    Ok(out)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Manifest {
    pub offers: Vec<Offer>,
    pub settings: PortableSettings,
    pub sessions: Vec<SyncSession>,
    /// Sent on QR pairing when `Hello.want_persistent` is true.
    pub persistent: Option<PairingGrant>,
    /// True if desktop forgot this peer; Android should remove the stored pairing.
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "SyncTombstones::is_empty")]
    pub tombstones: SyncTombstones,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetOffer>,
    // The rest is only sent to a device that knows `lan_wire`.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub wire: u32,
    /// More of the lists follows in another message.
    #[serde(skip_serializing_if = "is_false")]
    pub more: bool,
    /// Why this device was refused ([`crate::lan_wire::reason`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejected: Option<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub sent_at: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app: String,
    /// The choices both devices use from now on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefs: Option<PeerSyncPrefs>,
    #[serde(skip_serializing_if = "is_zero")]
    pub prefs_at: u64,
    /// What was on at only one end when the choices became shared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differed: Option<PeerSyncPrefs>,
    /// What was left out of the lists, for the user to read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

pub(super) fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Proposal {
    #[serde(default)]
    pub progress: u8,
    #[serde(default, skip_serializing_if = "no_progress")]
    pub review: u8,
    /// Phone's proposed downloads, picked from the desktop's manifest.
    pub download: Vec<Choice>,
    /// Phone's selected books to offer to desktop.
    pub upload: Vec<Offer>,
    #[serde(default)]
    pub download_settings: SettingsChoice,
    #[serde(default)]
    pub upload_settings: PortableSettings,
    #[serde(default)]
    pub download_sessions: bool,
    #[serde(default)]
    pub upload_sessions: Vec<SyncSession>,
    #[serde(default, skip_serializing_if = "SyncTombstones::is_empty")]
    pub tombstones: SyncTombstones,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub download_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upload_assets: Vec<AssetOffer>,
    #[serde(skip_serializing_if = "is_false")]
    pub more: bool,
    /// How much of a requested file the phone already has.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub have: BTreeMap<String, u64>,
    /// When pairing: the choices from the review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefs: Option<PeerSyncPrefs>,
    #[serde(skip_serializing_if = "is_zero")]
    pub prefs_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TransferPlan {
    #[serde(default, skip_serializing_if = "no_progress")]
    pub progress: u8,
    #[serde(default, skip_serializing_if = "no_progress")]
    pub review: u8,
    pub download: Vec<Choice>,
    pub upload: Vec<Choice>,
    #[serde(default)]
    pub download_settings: SettingsChoice,
    #[serde(default)]
    pub upload_settings: SettingsChoice,
    #[serde(default)]
    pub download_sessions: bool,
    #[serde(default)]
    pub upload_sessions: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub download_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upload_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub more: bool,
    /// How much of an accepted file the computer already has.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub have: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Receipt {
    pub stored: Vec<String>,
    pub places: Vec<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub shelf: Vec<String>,
    #[serde(default)]
    pub saved_items: Vec<String>,
    #[serde(default)]
    pub settings: SettingsChoice,
    #[serde(default)]
    pub sessions: u32,
    #[serde(default)]
    pub audio_files: u32,
    #[serde(default)]
    pub assets: u32,
    #[serde(default)]
    pub review_items: u32,
    #[serde(default)]
    pub review_media: u32,
    pub errors: Vec<String>,
}

impl SettingsChoice {
    /// Whether a newer setting took the place of an older one. Lists, such as
    /// known words, are put together every time, also if nothing is new.
    pub fn replaces(self) -> bool {
        Self {
            vocabulary: false,
            custom_columns: false,
            lastingtales: false,
            reading_plan: false,
            analysis_overrides: false,
            hidden_recent: false,
            goal_history: false,
            custom_themes: false,
            catalogues: false,
            saved_words: false,
            comics: false,
            dict_manifest: false,
            book_style_ratings: false,
            user_dict_overrides: false,
            ..self
        }
        .any()
    }
}

/// What a LAN sync did, in both directions.
pub fn sync_summary(phone: &Receipt, desktop: &Receipt) -> String {
    let both = |count: fn(&Receipt) -> usize| count(phone) + count(desktop);
    let mut parts = Vec::new();
    for (n, one, many) in [
        (both(|r| r.stored.len()), "book", "books"),
        (
            both(|r| r.audio_files as usize),
            "audio file",
            "audio files",
        ),
        (
            both(|r| r.assets as usize),
            "dictionary, font or other file",
            "dictionaries, fonts and other files",
        ),
        (both(|r| r.places.len()), "position", "positions"),
        (
            both(|r| r.sessions as usize),
            "reading session",
            "reading sessions",
        ),
        (
            both(|r| r.saved_items.len()),
            "book’s notes",
            "books’ notes",
        ),
        (
            both(|r| r.review_items as usize),
            "review update",
            "review updates",
        ),
        (
            both(|r| r.review_media as usize),
            "card media file",
            "card media files",
        ),
    ] {
        if n > 0 {
            parts.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    }
    if phone.settings.replaces() || desktop.settings.replaces() {
        parts.push("settings".to_owned());
    }
    if parts.is_empty() {
        "Everything is up to date.".to_owned()
    } else {
        format!("Synced: {}", parts.join(", "))
    }
}

pub(super) fn no_progress(mask: &u8) -> bool {
    *mask == 0
}

/// Validate a transfer receipt against the agreed choices, settings, and session count,
/// rejecting out-of-scope or duplicate IDs.
pub fn validate_receipt(
    receipt: &Receipt,
    agreed: &[Choice],
    agreed_settings: SettingsChoice,
    agreed_sessions: usize,
) -> Result<(), &'static str> {
    fn unique_subset(reported: &[String], allowed: &BTreeSet<&str>) -> bool {
        if reported.len() > allowed.len() {
            return false;
        }
        let mut seen = BTreeSet::new();
        reported
            .iter()
            .all(|id| allowed.contains(id.as_str()) && seen.insert(id.as_str()))
    }
    let files: BTreeSet<&str> = agreed
        .iter()
        .filter(|pick| pick.file)
        .map(|pick| pick.id.as_str())
        .collect();
    let places: BTreeSet<&str> = agreed
        .iter()
        .filter(|pick| pick.place)
        .map(|pick| pick.id.as_str())
        .collect();
    let options: BTreeSet<&str> = agreed
        .iter()
        .filter(|pick| pick.options)
        .map(|pick| pick.id.as_str())
        .collect();
    let shelf: BTreeSet<&str> = agreed
        .iter()
        .filter(|pick| pick.shelf)
        .map(|pick| pick.id.as_str())
        .collect();
    let saved_items: BTreeSet<&str> = agreed
        .iter()
        .filter(|pick| pick.saved_items)
        .map(|pick| pick.id.as_str())
        .collect();
    let agreed_audio_files: usize = agreed.iter().map(|pick| pick.audio_files.len()).sum();
    if !unique_subset(&receipt.stored, &files)
        || !unique_subset(&receipt.places, &places)
        || !unique_subset(&receipt.options, &options)
        || !unique_subset(&receipt.shelf, &shelf)
        || !unique_subset(&receipt.saved_items, &saved_items)
        || (receipt.sessions as usize) > agreed_sessions
        || (receipt.audio_files as usize) > agreed_audio_files
        || receipt.assets > 20_000
        || !receipt.settings.within(agreed_settings)
        || receipt.errors.len() > 200_000
    {
        return Err("The peer reported data outside the confirmed transfer.");
    }
    Ok(())
}

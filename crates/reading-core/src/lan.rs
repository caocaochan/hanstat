//! Wire records for the desktop and Android LAN transfer.

use crate::extract::{EncodingChoice, LanguageChoice};
use crate::lang::Lang;
use crate::position::BookPosition;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PERSISTENT_PORT: u16 = 41835;
pub const DEFAULT_PAIRING_PORT: u16 = 41836;
pub const MDNS_SERVICE_TYPE: &str = "_yedu._tcp.local.";
pub const MDNS_PAIR_SERVICE_TYPE: &str = "_yedu-pair._tcp.local.";
pub const MAX_PAKE_ATTEMPTS: usize = 5;
pub const MAX_FRAME: usize = 16 * 1024 * 1024;
pub const MAX_BOOKS: usize = 500;
pub const MAX_SAVED_ITEMS_PER_BOOK: usize = 2_000;
pub const MAX_SYNC_SESSIONS: usize = 5_000;
pub const MAX_DICTIONARIES: usize = 200;
pub const MAX_VOCAB_WORDS: usize = 25_000;
pub const MAX_VOCAB_LISTS: usize = 50;
pub const MAX_READ_BOOKS: usize = 5_000;
/// All read books' words together.
pub const MAX_READ_WORDS: usize = 500_000;
pub const MAX_LOOKUPS: usize = 100_000;
pub const MAX_CUSTOM_COLUMNS: usize = 64;
pub const MAX_CUSTOM_COLUMN_BOOKS: usize = 5_000;
pub const MAX_PLACE_HISTORY: usize = 32;
pub const MAX_AUDIO_FILES_PER_BOOK: usize = 10_000;
pub const MAX_AUDIO_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LASTINGTALES_LINKS: usize = 5_000;
pub const MAX_TOMBSTONES: usize = 5_000;

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// Canonical payload signed with HMAC-SHA256(pairing_secret) for persistent LAN auth.
pub fn persistent_auth_message(
    action: &str,
    peer_id: &str,
    desktop_id: &str,
    timestamp: u64,
    nonce: &str,
) -> String {
    format!("yedu-lan-v{PROTOCOL_VERSION}|{action}|{peer_id}|{desktop_id}|{timestamp}|{nonce}")
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BookFormat {
    Epub,
    Txt,
}

impl BookFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Txt => "txt",
        }
    }

    pub fn max_bytes(self) -> u64 {
        let mib = match self {
            Self::Epub => 128,
            Self::Txt => 16,
        };
        mib * 1024 * 1024
    }
}

/// One version of a reading place, its immediately preceding shared version,
/// and a bounded ancestor history so multi-step offline syncs fast-forward cleanly.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Place {
    pub locator: BookPosition,
    pub revision: String,
    pub base: Option<String>,
    #[serde(default)]
    pub passage: Option<Passage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<String>,
    /// Unix milliseconds when this reading place was last updated (0 = legacy/unknown).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Passage {
    pub encoding: Option<String>,
    pub chapter: String,
    pub excerpt: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceChange {
    Apply,
    Same,
    Older,
    Conflict,
}

impl Place {
    pub fn has_ancestor(&self, rev: &str) -> bool {
        self.base.as_deref() == Some(rev) || self.history.iter().any(|h| h == rev)
    }
}

pub fn compare_places(local: Option<&Place>, incoming: &Place) -> PlaceChange {
    let Some(local) = local else {
        return PlaceChange::Apply;
    };
    if local.locator == incoming.locator {
        PlaceChange::Same
    } else if local.revision == incoming.revision {
        PlaceChange::Conflict
    } else if incoming.has_ancestor(&local.revision) {
        PlaceChange::Apply
    } else if local.has_ancestor(&incoming.revision) {
        PlaceChange::Older
    } else {
        PlaceChange::Conflict
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ShelfMeta {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub series_index_tenths: Option<u32>,
    #[serde(default)]
    pub read: Option<bool>,
    /// The reader's 简/繁 switch for this book. Older peers ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptMark>,
}

/// Whether a book is shown in the other Chinese script, and when that last
/// changed (unix milliseconds): the newest change wins on every device.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScriptMark {
    pub shown: bool,
    pub at: u64,
}

impl ScriptMark {
    /// `incoming` replaces `local` when it is newer.
    pub fn newer(local: Option<ScriptMark>, incoming: ScriptMark) -> bool {
        local.is_none_or(|l| incoming.at > l.at)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct DirectionSettings {
    pub vertical: bool,
    pub spread: bool,
    #[serde(default)]
    pub continuous_scroll: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TypographySettings {
    pub sans_default: bool,
    pub font_size: u16,
    pub line_spacing_hundredths: u16,
    #[serde(default)]
    pub paragraph_spacing_hundredths: Option<u16>,
    pub margins_hundredths: u16,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ThemeSettings {
    pub id: String,
    pub dark: bool,
    pub paper: String,
    pub ink: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct DictionaryConfig {
    /// Dictionary titles in lookup priority order.
    #[serde(default)]
    pub ordered_titles: Vec<String>,
    /// Enabled dictionary titles (applied only when `dict_enabled` is explicitly chosen).
    #[serde(default)]
    pub enabled_titles: Vec<String>,
}

/// A dictionary title without a trailing `[...]`: Yomitan dictionaries such as
/// CC-CEDICT put their revision there (`CC-CEDICT [2026-11-16]`), so an update
/// on one device renames the dictionary the other device still knows.
pub fn dict_title_key(title: &str) -> &str {
    let t = title.trim();
    if let Some(inner) = t.strip_suffix(']')
        && let Some(open) = inner.rfind('[')
    {
        let base = inner[..open].trim_end();
        if !base.is_empty() {
            return base;
        }
    }
    t
}

impl DictionaryConfig {
    /// Where `title` is in [`Self::ordered_titles`]: the same title, else the
    /// same title with another `[revision]` (see [`dict_title_key`]).
    pub fn rank_of(&self, title: &str) -> Option<usize> {
        let t = title.trim();
        self.ordered_titles
            .iter()
            .position(|o| o.trim() == t)
            .or_else(|| {
                let key = dict_title_key(t);
                self.ordered_titles
                    .iter()
                    .position(|o| dict_title_key(o) == key)
            })
    }

    /// Whether the other device has `title` on (`None` when it doesn't list it).
    pub fn enabled_of(&self, title: &str) -> Option<bool> {
        let theirs = self.ordered_titles[self.rank_of(title)?].trim();
        Some(self.enabled_titles.iter().any(|e| e.trim() == theirs))
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabularyListSync {
    pub name: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    #[serde(default)]
    pub words: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabularyConfig {
    #[serde(default)]
    pub hsk2025: Vec<u8>,
    #[serde(default)]
    pub hsk2021: Vec<u8>,
    #[serde(default)]
    pub hsk2: Vec<u8>,
    #[serde(default)]
    pub tocfl: Vec<u8>,
    #[serde(default)]
    pub korean_levels: Vec<u8>,
    #[serde(default)]
    pub marked_zh: Vec<String>,
    #[serde(default)]
    pub unknown_zh: Vec<String>,
    #[serde(default)]
    pub names_zh: Vec<String>,
    #[serde(default)]
    pub marked_ko: Vec<String>,
    #[serde(default)]
    pub unknown_ko: Vec<String>,
    #[serde(default)]
    pub names_ko: Vec<String>,
    #[serde(default)]
    pub lists: Vec<VocabularyListSync>,
    /// Books marked read and the words each made known (desktop `known::ReadBook`).
    /// Merged by book id; the later mark wins. Unmarking stays local.
    #[serde(default)]
    pub read_books: Vec<ReadBookSync>,
    /// Words taken back from the books read. Merged as a union.
    #[serde(default)]
    pub taken_back_zh: Vec<String>,
    #[serde(default)]
    pub taken_back_ko: Vec<String>,
    /// Popup lookup counts. Merged per word: the larger count, the earliest first
    /// and the latest last lookup, so a repeated sync changes nothing.
    #[serde(default)]
    pub lookups: Vec<LookupSync>,
}

/// One book marked read.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReadBookSync {
    /// The book's SHA-256 id.
    pub id: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    #[serde(default)]
    pub title: String,
    /// When it was marked read, Unix seconds.
    #[serde(default)]
    pub read: u64,
    #[serde(default)]
    pub percent: u8,
    #[serde(default)]
    pub min_count: u32,
    /// The words it made known, as its profile keys them, most frequent first.
    #[serde(default)]
    pub words: Vec<String>,
    /// Read, but none of its words count as known.
    #[serde(default)]
    pub no_words: bool,
    /// Reading dates given by hand, days since 1970-01-01.
    #[serde(default)]
    pub started: Option<i32>,
    #[serde(default)]
    pub finished: Option<i32>,
    /// Its Chinese characters when it was marked (0: not kept).
    #[serde(default)]
    pub han: u64,
}

/// How often a word was looked up in the popup.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct LookupSync {
    /// As the book wrote it, the last time.
    pub word: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    pub count: u32,
    /// Unix seconds.
    pub first: u64,
    pub last: u64,
    /// The book id, the last time.
    #[serde(default)]
    pub book: String,
}

/// The language of a synced record: its `lang`, or its `korean` flag from
/// an older build.
macro_rules! sync_lang {
    ($($t:ty),*) => {$(
        impl $t {
            pub fn lang(&self) -> Lang {
                self.lang.unwrap_or(Lang::from_korean(self.korean))
            }

            /// Sets both fields, for new and old builds.
            pub fn set_lang(&mut self, lang: Lang) {
                self.korean = lang.is_ko();
                self.lang = Some(lang);
            }
        }
    )*};
}
sync_lang!(VocabularyListSync, ReadBookSync, LookupSync, SyncSession);

impl ReadBookSync {
    /// Merges `incoming` into `local` by book id: a book not here is added; for one marked
    /// on both, the later mark wins, keeping the other's reading dates if it has none.
    pub fn merge(local: &mut Vec<ReadBookSync>, incoming: &[ReadBookSync]) -> bool {
        let mut changed = false;
        for b in incoming.iter().filter(|b| !b.id.is_empty()) {
            match local.iter_mut().find(|l| l.id == b.id) {
                None => {
                    local.push(b.clone());
                    changed = true;
                }
                Some(l) => {
                    let mut next = if b.read > l.read {
                        b.clone()
                    } else {
                        l.clone()
                    };
                    let other = if b.read > l.read { &*l } else { b };
                    if next.started.is_none() && next.finished.is_none() {
                        next.started = other.started;
                        next.finished = other.finished;
                    }
                    if next.han == 0 {
                        next.han = other.han;
                    }
                    if *l != next {
                        *l = next;
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

impl LookupSync {
    /// The merged record of two counts of the same word: idempotent and order-free.
    pub fn merged(&self, other: &LookupSync) -> LookupSync {
        let newer = if other.last > self.last { other } else { self };
        LookupSync {
            word: newer.word.clone(),
            korean: self.korean,
            lang: self.lang,
            count: self.count.max(other.count),
            first: match (self.first, other.first) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            },
            last: self.last.max(other.last),
            book: newer.book.clone(),
        }
    }
}

impl VocabularyConfig {
    pub fn any(&self) -> bool {
        !self.hsk2025.is_empty()
            || !self.hsk2021.is_empty()
            || !self.hsk2.is_empty()
            || !self.tocfl.is_empty()
            || !self.korean_levels.is_empty()
            || !self.marked_zh.is_empty()
            || !self.unknown_zh.is_empty()
            || !self.names_zh.is_empty()
            || !self.marked_ko.is_empty()
            || !self.unknown_ko.is_empty()
            || !self.names_ko.is_empty()
            || !self.lists.is_empty()
            || !self.read_books.is_empty()
            || !self.taken_back_zh.is_empty()
            || !self.taken_back_ko.is_empty()
            || !self.lookups.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SavedItem {
    pub id: String,
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub passage: Option<String>,
    #[serde(default)]
    pub note: String,
    /// Unix milliseconds when this saved item was created or last edited (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncSession {
    pub id: String,
    pub book_id: String,
    pub book_title: String,
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    /// Local epoch day (days since 1970-01-01).
    pub day_epoch: i32,
    /// Unix timestamps in seconds.
    pub started_secs: u64,
    pub ended_secs: u64,
    pub read_secs: u32,
    pub read_chars: u64,
    #[serde(default)]
    pub listen_secs: u32,
    #[serde(default)]
    pub listen_chars: u64,
    #[serde(default)]
    pub page_turns: u32,
    /// Completed read-aloud sentence audio duration (milliseconds at playback speed).
    #[serde(default)]
    pub audio_secs_ms: u64,
    /// Completed read-aloud sentence characters/syllables.
    #[serde(default)]
    pub audio_chars: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TrackerSyncSettings {
    pub daily_goal_minutes: u32,
    pub daily_goal_chars: u32,
    pub idle_minutes: u32,
    pub day_start_hour: u8,
    pub auto_start: bool,
    pub goal_listening: bool,
    pub speed_audio: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct CustomColumnDefSync {
    pub id: String,
    pub name: String,
    /// One of: "text", "number", "bool", "rating", "date".
    pub kind: String,
    /// Unix milliseconds when this column was created (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created_at: u64,
}

/// Canonical cross-device identifier for a custom column (`"<kind>|<lowercase_name>"`).
pub fn canonical_column_key(kind: &str, name: &str) -> String {
    let norm_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "yesno" | "bool" => "bool",
        "number" => "number",
        "rating" => "rating",
        "date" => "date",
        _ => "text",
    };
    format!("{norm_kind}|{}", name.trim().to_lowercase())
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomColumnsSync {
    pub columns: Vec<CustomColumnDefSync>,
    /// Book SHA-256 id -> (column id -> serialized string value).
    pub values: BTreeMap<String, BTreeMap<String, String>>,
    /// Book SHA-256 id -> (column id -> Unix milliseconds when that cell was last edited or cleared).
    /// A timestamp present here with no matching entry in `values` represents a cleared cell.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub updated: BTreeMap<String, BTreeMap<String, u64>>,
    /// Canonical column key (`canonical_column_key`) -> Unix milliseconds when deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_columns: BTreeMap<String, u64>,
}

impl CustomColumnsSync {
    pub fn any(&self) -> bool {
        !self.columns.is_empty()
            || !self.values.is_empty()
            || !self.updated.is_empty()
            || !self.deleted_columns.is_empty()
    }
}

/// Cross-device deletion and reset tombstones (LWW Unix millisecond timestamps).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SyncTombstones {
    /// Book SHA-256 id -> Unix ms when deleted across all devices.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_books: BTreeMap<String, u64>,
    /// Book SHA-256 id -> Unix ms when reading stats & saved page were reset.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_resets: BTreeMap<String, u64>,
    /// Unix ms when "Reset all reading stats" was last invoked (0 = never).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stats_reset_at: u64,
    /// Book SHA-256 id -> (saved item id -> Unix ms when deleted).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_saved_items: BTreeMap<String, BTreeMap<String, u64>>,
    /// Custom designed voice 32-hex id -> Unix ms when deleted across synced devices.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_voices: BTreeMap<String, u64>,
    /// Book SHA-256 id -> Unix ms when its read mark was taken away. A read mark
    /// ([`ReadBookSync::read`], Unix seconds) at or before it is dropped wherever
    /// it is met, so a device that still has the mark can't bring it back, even
    /// for a book no longer in any Library. A later mark wins again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unmarked_read: BTreeMap<String, u64>,
}

pub fn is_voice_id(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl SyncTombstones {
    pub fn is_empty(&self) -> bool {
        self.deleted_books.is_empty()
            && self.book_resets.is_empty()
            && self.stats_reset_at == 0
            && self.deleted_saved_items.is_empty()
            && self.deleted_voices.is_empty()
            && self.unmarked_read.is_empty()
    }

    /// Merge another device's tombstones using LWW maximum timestamps.
    /// Returns `true` if any timestamp advanced.
    pub fn merge(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for (book_id, &ts) in &other.deleted_books {
            if !is_book_id(book_id) || ts == 0 {
                continue;
            }
            let entry = self.deleted_books.entry(book_id.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        for (book_id, &ts) in &other.book_resets {
            if !is_book_id(book_id) || ts == 0 {
                continue;
            }
            let entry = self.book_resets.entry(book_id.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        if other.stats_reset_at > self.stats_reset_at {
            self.stats_reset_at = other.stats_reset_at;
            changed = true;
        }
        for (book_id, items) in &other.deleted_saved_items {
            if !is_book_id(book_id) {
                continue;
            }
            let target = self.deleted_saved_items.entry(book_id.clone()).or_default();
            for (item_id, &ts) in items {
                if item_id.trim().is_empty()
                    || item_id.len() > 64
                    || item_id.chars().any(char::is_control)
                    || ts == 0
                {
                    continue;
                }
                let entry = target.entry(item_id.clone()).or_insert(0);
                if ts > *entry {
                    *entry = ts;
                    changed = true;
                }
            }
            if target.is_empty() {
                self.deleted_saved_items.remove(book_id);
            }
        }
        for (voice_id, &ts) in &other.deleted_voices {
            if !is_voice_id(voice_id) || ts == 0 {
                continue;
            }
            let entry = self.deleted_voices.entry(voice_id.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        for (book_id, &ts) in &other.unmarked_read {
            if !is_book_id(book_id) || ts == 0 {
                continue;
            }
            let entry = self.unmarked_read.entry(book_id.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        changed
    }

    /// Whether a read mark of `book_id` made at `read_secs` (Unix seconds) was
    /// taken away afterwards.
    pub fn is_read_unmarked(&self, book_id: &str, read_secs: u64) -> bool {
        self.unmarked_read
            .get(book_id)
            .is_some_and(|&ts| ts > read_secs.saturating_mul(1000))
    }

    /// The time (Unix seconds) to give a new read mark of `book_id` made at
    /// `now_secs`: after any earlier unmarking, so the new mark survives it.
    pub fn read_mark_secs(&self, book_id: &str, now_secs: u64) -> u64 {
        match self.unmarked_read.get(book_id) {
            Some(&ts) if ts > 0 => now_secs.max(ts / 1000 + 1),
            _ => now_secs,
        }
    }

    /// Cutoff timestamp (Unix ms) at or before which sessions for `book_id` were reset.
    pub fn session_cutoff_ms(&self, book_id: &str) -> u64 {
        self.stats_reset_at
            .max(self.book_resets.get(book_id).copied().unwrap_or(0))
    }

    /// Whether a book with `added_at` (Unix ms, 0 = legacy) is superseded by a deletion tombstone.
    pub fn is_book_deleted(&self, book_id: &str, added_at: u64) -> bool {
        self.deleted_books
            .get(book_id)
            .copied()
            .is_some_and(|del_ts| del_ts > added_at)
    }

    /// Whether a saved item for `book_id` with `updated_at` (Unix ms) is superseded by a tombstone.
    pub fn is_saved_item_deleted(&self, book_id: &str, item_id: &str, updated_at: u64) -> bool {
        self.deleted_saved_items
            .get(book_id)
            .and_then(|m| m.get(item_id))
            .copied()
            .is_some_and(|del_ts| del_ts > 0 && del_ts >= updated_at)
    }

    /// Whether a custom voice with `added_at` (Unix ms, 0 = legacy) is superseded by a deletion tombstone.
    pub fn is_voice_deleted(&self, voice_id: &str, added_at: u64) -> bool {
        self.deleted_voices
            .get(voice_id)
            .copied()
            .is_some_and(|del_ts| del_ts > added_at)
    }
}

pub fn validate_tombstones(t: &SyncTombstones) -> Result<(), &'static str> {
    if t.deleted_books.len() > MAX_TOMBSTONES
        || t.book_resets.len() > MAX_TOMBSTONES
        || t.deleted_saved_items.len() > MAX_TOMBSTONES
        || t.deleted_voices.len() > MAX_TOMBSTONES
        || t.unmarked_read.len() > MAX_TOMBSTONES
    {
        return Err("Too many sync tombstones in this transfer.");
    }
    if t.deleted_books.keys().any(|id| !is_book_id(id))
        || t.book_resets.keys().any(|id| !is_book_id(id))
        || t.deleted_voices.keys().any(|id| !is_voice_id(id))
        || t.unmarked_read.keys().any(|id| !is_book_id(id))
    {
        return Err("The peer sent an invalid book tombstone.");
    }
    for (book_id, items) in &t.deleted_saved_items {
        if !is_book_id(book_id)
            || items.len() > MAX_SAVED_ITEMS_PER_BOOK
            || items
                .keys()
                .any(|k| k.trim().is_empty() || k.len() > 64 || k.chars().any(char::is_control))
        {
            return Err("The peer sent an invalid saved-item tombstone.");
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LastingTalesLinkSync {
    pub media_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey_id: Option<String>,
    pub title: String,
    /// `"book"` or `"web_novel"`.
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_posted_progress: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_total: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_chapter_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_chapter_count: Option<u32>,
    pub chapter_offset: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_suggestion_id: Option<String>,
    /// Unix milliseconds when this link was last modified.
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LastingTalesSync {
    /// Book SHA-256 id -> LastingTales link state.
    pub links: BTreeMap<String, LastingTalesLinkSync>,
    /// Tombstones: book SHA-256 id -> Unix ms when unlinked.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, u64>,
    /// `"manual"`, `"on_book_close"`, or `"on_chapter_finish"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_journeys_on_start: Option<bool>,
    #[serde(default)]
    pub settings_updated_at: u64,
}

impl LastingTalesSync {
    pub fn any(&self) -> bool {
        !self.links.is_empty()
            || !self.removed.is_empty()
            || self.post_mode.is_some()
            || self.fetch_journeys_on_start.is_some()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct PortableSettings {
    #[serde(default)]
    pub direction: Option<DirectionSettings>,
    #[serde(default)]
    pub typography: Option<TypographySettings>,
    #[serde(default)]
    pub theme: Option<ThemeSettings>,
    #[serde(default)]
    pub dictionaries: Option<DictionaryConfig>,
    #[serde(default)]
    pub vocabulary: Option<VocabularyConfig>,
    #[serde(default)]
    pub tracker: Option<TrackerSyncSettings>,
    #[serde(default)]
    pub custom_columns: Option<CustomColumnsSync>,
    #[serde(default)]
    pub skip_hapax: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lastingtales: Option<LastingTalesSync>,
    /// Per-category Unix millisecond timestamps for LWW merging of scalar settings
    /// (`direction`, `typography`, `theme`, `dict_order`, `dict_enabled`, `tracker`, `skip_hapax`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub updated_at: BTreeMap<String, u64>,
}

impl PortableSettings {
    pub fn any(&self) -> bool {
        self.direction.is_some()
            || self.typography.is_some()
            || self.theme.is_some()
            || self.dictionaries.is_some()
            || self.vocabulary.is_some()
            || self.tracker.is_some()
            || self.custom_columns.is_some()
            || self.skip_hapax.is_some()
            || self
                .lastingtales
                .as_ref()
                .is_some_and(LastingTalesSync::any)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SettingsChoice {
    #[serde(default)]
    pub direction: bool,
    #[serde(default)]
    pub typography: bool,
    #[serde(default)]
    pub theme: bool,
    #[serde(default)]
    pub dict_order: bool,
    #[serde(default)]
    pub dict_enabled: bool,
    #[serde(default)]
    pub vocabulary: bool,
    #[serde(default)]
    pub tracker: bool,
    #[serde(default)]
    pub custom_columns: bool,
    #[serde(default)]
    pub skip_hapax: bool,
    #[serde(default)]
    pub lastingtales: bool,
}

impl SettingsChoice {
    pub fn any(self) -> bool {
        self.direction
            || self.typography
            || self.theme
            || self.dict_order
            || self.dict_enabled
            || self.vocabulary
            || self.tracker
            || self.custom_columns
            || self.skip_hapax
            || self.lastingtales
    }

    pub fn count(self) -> usize {
        usize::from(self.direction)
            + usize::from(self.typography)
            + usize::from(self.theme)
            + usize::from(self.dict_order || self.dict_enabled)
            + usize::from(self.vocabulary)
            + usize::from(self.tracker)
            + usize::from(self.custom_columns)
            + usize::from(self.skip_hapax)
            + usize::from(self.lastingtales)
    }

    pub fn within(self, allowed: Self) -> bool {
        (!self.direction || allowed.direction)
            && (!self.typography || allowed.typography)
            && (!self.theme || allowed.theme)
            && (!self.dict_order || allowed.dict_order)
            && (!self.dict_enabled || allowed.dict_enabled)
            && (!self.vocabulary || allowed.vocabulary)
            && (!self.tracker || allowed.tracker)
            && (!self.custom_columns || allowed.custom_columns)
            && (!self.skip_hapax || allowed.skip_hapax)
            && (!self.lastingtales || allowed.lastingtales)
    }
}

fn default_true() -> bool {
    true
}

/// Categories synced automatically with a persistently paired peer or Dropbox.
/// Every category defaults to `true` so devices stay completely in sync unless
/// the user explicitly disables a category.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PeerSyncPrefs {
    #[serde(default = "default_true")]
    pub book_files: bool,
    #[serde(default = "default_true")]
    pub audio: bool,
    #[serde(default = "default_true")]
    pub places: bool,
    #[serde(default = "default_true")]
    pub shelf: bool,
    #[serde(default = "default_true")]
    pub saved_items: bool,
    #[serde(default = "default_true")]
    pub sessions: bool,
    #[serde(default = "default_true")]
    pub vocabulary: bool,
    #[serde(default = "default_true")]
    pub direction: bool,
    #[serde(default = "default_true")]
    pub typography: bool,
    #[serde(default = "default_true")]
    pub theme: bool,
    #[serde(default = "default_true")]
    pub dict_order: bool,
    #[serde(default = "default_true")]
    pub dict_enabled: bool,
    #[serde(default = "default_true")]
    pub tracker: bool,
    #[serde(default = "default_true")]
    pub custom_columns: bool,
    #[serde(default = "default_true")]
    pub skip_hapax: bool,
    #[serde(default = "default_true")]
    pub lastingtales: bool,
}

impl Default for PeerSyncPrefs {
    fn default() -> Self {
        Self {
            book_files: true,
            audio: true,
            places: true,
            shelf: true,
            saved_items: true,
            sessions: true,
            vocabulary: true,
            direction: true,
            typography: true,
            theme: true,
            dict_order: true,
            dict_enabled: true,
            tracker: true,
            custom_columns: true,
            skip_hapax: true,
            lastingtales: true,
        }
    }
}

impl PeerSyncPrefs {
    pub fn settings_choice(self) -> SettingsChoice {
        SettingsChoice {
            direction: self.direction,
            typography: self.typography,
            theme: self.theme,
            dict_order: self.dict_order,
            dict_enabled: self.dict_enabled,
            vocabulary: self.vocabulary,
            tracker: self.tracker,
            custom_columns: self.custom_columns,
            skip_hapax: self.skip_hapax,
            lastingtales: self.lastingtales,
        }
    }
}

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
}

pub fn is_book_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_hex_color(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn validate_settings(settings: &PortableSettings) -> Result<(), &'static str> {
    if let Some(typo) = &settings.typography
        && (!(12..=48).contains(&typo.font_size)
            || !(100..=300).contains(&typo.line_spacing_hundredths)
            || typo.paragraph_spacing_hundredths.is_some_and(|p| p > 300)
            || !(30..=300).contains(&typo.margins_hundredths))
    {
        return Err("The peer sent invalid typography settings.");
    }
    if let Some(theme) = &settings.theme
        && (theme.id.len() > 128
            || theme.id.chars().any(char::is_control)
            || !is_hex_color(&theme.paper)
            || !is_hex_color(&theme.ink))
    {
        return Err("The peer sent an invalid theme setting.");
    }
    if let Some(dicts) = &settings.dictionaries
        && (dicts.ordered_titles.len() > MAX_DICTIONARIES
            || dicts.enabled_titles.len() > MAX_DICTIONARIES
            || dicts
                .ordered_titles
                .iter()
                .chain(&dicts.enabled_titles)
                .any(|t| t.trim().is_empty() || t.len() > 256 || t.chars().any(char::is_control)))
    {
        return Err("The peer sent an invalid dictionary configuration.");
    }
    if let Some(vocab) = &settings.vocabulary {
        if vocab.lists.len() > MAX_VOCAB_LISTS {
            return Err("Too many vocabulary lists in this transfer.");
        }
        let total_words = vocab.marked_zh.len()
            + vocab.unknown_zh.len()
            + vocab.names_zh.len()
            + vocab.marked_ko.len()
            + vocab.unknown_ko.len()
            + vocab.names_ko.len()
            + vocab.lists.iter().map(|l| l.words.len()).sum::<usize>();
        if total_words > MAX_VOCAB_WORDS {
            return Err("Too many vocabulary entries in this transfer.");
        }
        let bad_word = vocab
            .marked_zh
            .iter()
            .chain(&vocab.unknown_zh)
            .chain(&vocab.names_zh)
            .chain(&vocab.marked_ko)
            .chain(&vocab.unknown_ko)
            .chain(&vocab.names_ko)
            .chain(vocab.lists.iter().flat_map(|l| l.words.iter()))
            .any(|w| w.trim().is_empty() || w.len() > 128 || w.chars().any(char::is_control));
        let bad_list = vocab.lists.iter().any(|l| {
            l.name.trim().is_empty() || l.name.len() > 256 || l.name.chars().any(char::is_control)
        });
        if bad_word || bad_list {
            return Err("The peer sent invalid vocabulary data.");
        }
        let read_words: usize = vocab.read_books.iter().map(|b| b.words.len()).sum();
        if vocab.read_books.len() > MAX_READ_BOOKS
            || read_words > MAX_READ_WORDS
            || vocab.taken_back_zh.len() + vocab.taken_back_ko.len() > MAX_VOCAB_WORDS
            || vocab.lookups.len() > MAX_LOOKUPS
        {
            return Err("Too many vocabulary entries in this transfer.");
        }
        let bad = |w: &str| w.trim().is_empty() || w.len() > 128 || w.chars().any(char::is_control);
        let bad_book = vocab.read_books.iter().any(|b| {
            !is_book_id(&b.id)
                || b.percent > 100
                || b.title.len() > 1024
                || b.title.chars().any(char::is_control)
                || b.words.iter().any(|w| bad(w))
        });
        let bad_taken = vocab
            .taken_back_zh
            .iter()
            .chain(&vocab.taken_back_ko)
            .any(|w| bad(w));
        let bad_lookup = vocab.lookups.iter().any(|l| {
            bad(&l.word)
                || l.count == 0
                || l.book.len() > 128
                || l.book.chars().any(char::is_control)
        });
        if bad_book || bad_taken || bad_lookup {
            return Err("The peer sent invalid vocabulary data.");
        }
    }
    if let Some(tracker) = &settings.tracker
        && (tracker.daily_goal_minutes > 600
            || tracker.daily_goal_chars > 200_000
            || tracker.idle_minutes > 60
            || tracker.day_start_hour > 23)
    {
        return Err("The peer sent invalid reading tracker settings.");
    }
    if let Some(cols) = &settings.custom_columns {
        if cols.columns.len() > MAX_CUSTOM_COLUMNS
            || cols.values.len() > MAX_CUSTOM_COLUMN_BOOKS
            || cols.updated.len() > MAX_CUSTOM_COLUMN_BOOKS
            || cols.deleted_columns.len() > MAX_CUSTOM_COLUMNS * 4
        {
            return Err("Too many custom library columns in this transfer.");
        }
        let bad_col = cols.columns.iter().any(|c| {
            c.id.trim().is_empty()
                || c.id.len() > 64
                || c.name.trim().is_empty()
                || c.name.len() > 128
                || c.id.chars().any(char::is_control)
                || c.name.chars().any(char::is_control)
                || !matches!(
                    c.kind.as_str(),
                    "text" | "number" | "bool" | "rating" | "date"
                )
        });
        let bad_vals = cols.values.iter().any(|(book_id, map)| {
            !is_book_id(book_id)
                || map.len() > MAX_CUSTOM_COLUMNS
                || map.iter().any(|(k, v)| {
                    k.len() > 64
                        || v.len() > 512
                        || k.chars().any(char::is_control)
                        || v.chars().any(char::is_control)
                })
        });
        let bad_updated = cols.updated.iter().any(|(book_id, map)| {
            !is_book_id(book_id)
                || map.len() > MAX_CUSTOM_COLUMNS
                || map
                    .keys()
                    .any(|k| k.len() > 64 || k.chars().any(char::is_control))
        });
        let bad_deleted_cols = cols
            .deleted_columns
            .keys()
            .any(|k| k.trim().is_empty() || k.len() > 160 || k.chars().any(char::is_control));
        if bad_col || bad_vals || bad_updated || bad_deleted_cols {
            return Err("The peer sent invalid custom column data.");
        }
    }
    if let Some(lt) = &settings.lastingtales {
        if lt.links.len() > MAX_LASTINGTALES_LINKS || lt.removed.len() > MAX_LASTINGTALES_LINKS {
            return Err("Too many LastingTales entries in this transfer.");
        }
        let bad_mode = lt
            .post_mode
            .as_deref()
            .is_some_and(|m| !matches!(m, "manual" | "on_book_close" | "on_chapter_finish"));
        let bad_link = lt.links.iter().any(|(book_id, link)| {
            !is_book_id(book_id)
                || link.media_id.len() > 128
                || link.media_id.chars().any(char::is_control)
                || link.title.len() > 1024
                || link.title.chars().any(char::is_control)
                || !matches!(link.media_type.as_str(), "" | "book" | "web_novel")
                || link
                    .journey_id
                    .as_ref()
                    .is_some_and(|j| j.len() > 128 || j.chars().any(char::is_control))
                || link
                    .pending_suggestion_id
                    .as_ref()
                    .is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control))
        });
        let bad_removed = lt.removed.keys().any(|book_id| !is_book_id(book_id));
        if bad_mode || bad_link || bad_removed {
            return Err("The peer sent invalid LastingTales data.");
        }
    }
    if settings.updated_at.len() > 32
        || settings
            .updated_at
            .keys()
            .any(|k| k.is_empty() || k.len() > 64 || k.chars().any(char::is_control))
    {
        return Err("The peer sent invalid setting timestamps.");
    }
    Ok(())
}

pub fn select_settings(
    offered: &PortableSettings,
    pick: SettingsChoice,
) -> Result<(), &'static str> {
    if (pick.direction && offered.direction.is_none())
        || (pick.typography && offered.typography.is_none())
        || (pick.theme && offered.theme.is_none())
        || ((pick.dict_order || pick.dict_enabled) && offered.dictionaries.is_none())
        || (pick.vocabulary && offered.vocabulary.is_none())
        || (pick.tracker && offered.tracker.is_none())
        || (pick.custom_columns && offered.custom_columns.is_none())
        || (pick.skip_hapax && offered.skip_hapax.is_none())
        || (pick.lastingtales && offered.lastingtales.is_none())
    {
        return Err("The peer requested settings outside the offer.");
    }
    Ok(())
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

/// Normalize and validate a user-entered 3-word danmei pairing code into canonical `w1-w2-w3`.
pub fn parse_danmei_code(input: &str) -> Result<String, String> {
    let words: Vec<String> = input
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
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

fn closest_danmei_word(word: &str) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for &candidate in &DANMEI_WORDS {
        let dist = levenshtein(word, candidate);
        if dist <= 2 && best.is_none_or(|(_, d)| dist < d) {
            best = Some((candidate, dist));
        }
    }
    best.map(|(w, _)| w)
}

fn levenshtein(a: &str, b: &str) -> usize {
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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Proposal {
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
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TransferPlan {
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
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: char) -> String {
        std::iter::repeat_n(byte, 64).collect()
    }

    #[test]
    fn dictionary_titles_match_across_revisions() {
        assert_eq!(dict_title_key("CC-CEDICT [2026-11-16]"), "CC-CEDICT");
        assert_eq!(dict_title_key(" 汉语大词典 "), "汉语大词典");
        assert_eq!(dict_title_key("[only]"), "[only]");
        let cfg = DictionaryConfig {
            ordered_titles: vec![
                "Moe [v1]".into(),
                "CC-CEDICT [2026-11-16]".into(),
                "Moe [v2]".into(),
                "汉语大词典".into(),
            ],
            enabled_titles: vec!["CC-CEDICT [2026-11-16]".into(), "Moe [v2]".into()],
        };
        // The phone updated CC-CEDICT: its new title still ranks second.
        assert_eq!(cfg.rank_of("CC-CEDICT [2026-12-10]"), Some(1));
        assert_eq!(cfg.enabled_of("CC-CEDICT [2026-12-10]"), Some(true));
        // An exact title wins over another revision of the same name.
        assert_eq!(cfg.rank_of("Moe [v2]"), Some(2));
        assert_eq!(cfg.enabled_of("Moe [v1]"), Some(false));
        assert_eq!(cfg.rank_of("Moe [v3]"), Some(0));
        assert_eq!(cfg.rank_of("Unknown"), None);
        assert_eq!(cfg.enabled_of("Unknown"), None);
    }

    #[test]
    fn settings_validation_and_selection() {
        let valid = PortableSettings {
            direction: Some(DirectionSettings {
                vertical: true,
                spread: false,
                continuous_scroll: false,
            }),
            typography: Some(TypographySettings {
                sans_default: true,
                font_size: 22,
                line_spacing_hundredths: 180,
                paragraph_spacing_hundredths: Some(84),
                margins_hundredths: 100,
            }),
            theme: Some(ThemeSettings {
                id: "paper-dark".into(),
                dark: true,
                paper: "#2c1f1b".into(),
                ink: "#ede6d3".into(),
            }),
            dictionaries: Some(DictionaryConfig {
                ordered_titles: vec!["CC-CEDICT".into(), "汉语大词典".into()],
                enabled_titles: vec!["CC-CEDICT".into()],
            }),
            vocabulary: None,
            ..Default::default()
        };
        assert!(validate_settings(&valid).is_ok());
        assert!(
            select_settings(
                &valid,
                SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                    dict_order: true,
                    dict_enabled: false,
                    vocabulary: false,
                    ..Default::default()
                }
            )
            .is_ok()
        );

        let partial = PortableSettings {
            direction: valid.direction,
            ..Default::default()
        };
        assert!(
            select_settings(
                &partial,
                SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                    dict_order: false,
                    dict_enabled: false,
                    vocabulary: false,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            select_settings(
                &partial,
                SettingsChoice {
                    dict_order: true,
                    ..SettingsChoice::default()
                }
            )
            .is_err()
        );

        let bad_color = PortableSettings {
            theme: Some(ThemeSettings {
                id: "paper".into(),
                dark: false,
                paper: "not-hex".into(),
                ink: "#1b1b1b".into(),
            }),
            ..PortableSettings::default()
        };
        assert!(validate_settings(&bad_color).is_err());

        let bad_font = PortableSettings {
            typography: Some(TypographySettings {
                sans_default: false,
                font_size: 99,
                line_spacing_hundredths: 180,
                paragraph_spacing_hundredths: None,
                margins_hundredths: 100,
            }),
            ..PortableSettings::default()
        };
        assert!(validate_settings(&bad_font).is_err());
    }

    #[test]
    fn shelf_only_offer_validates_and_selects() {
        let offer = Offer {
            id: id('a'),
            title: "雾渡".into(),
            filename: "wudu.epub".into(),
            format: BookFormat::Epub,
            bytes: None,
            place: None,
            options: None,
            shelf: Some(ShelfMeta {
                title: Some("雾渡".into()),
                series: Some("江南夜行".into()),
                series_index_tenths: Some(25),
                read: Some(true),
                script: None,
            }),
            saved_items: None,
            audio_files: Vec::new(),
            added_at: 0,
        };
        assert!(validate_offers(std::slice::from_ref(&offer)).is_ok());
        let pick = Choice {
            id: offer.id.clone(),
            shelf: true,
            ..Choice::default()
        };
        assert_eq!(
            select(std::slice::from_ref(&offer), &[pick]).unwrap().len(),
            1
        );

        let unoffered_file = Choice {
            id: offer.id.clone(),
            file: true,
            ..Choice::default()
        };
        assert!(select(std::slice::from_ref(&offer), &[unoffered_file]).is_err());
    }

    #[test]
    fn compare_places_handles_backward_and_conflicts() {
        let base_rev = id('1');
        let next_rev = id('2');
        let other_rev = id('3');
        let local = Place {
            locator: BookPosition {
                spine: 3,
                source: 500,
            },
            revision: base_rev.clone(),
            base: Some(base_rev.clone()),
            passage: None,
            history: Vec::new(),
            updated_at: 0,
        };
        // Peer intentionally moved backward from our synced revision: must apply, not conflict.
        let backward = Place {
            locator: BookPosition {
                spine: 1,
                source: 40,
            },
            revision: next_rev.clone(),
            base: Some(base_rev.clone()),
            passage: None,
            history: vec![base_rev.clone()],
            updated_at: 0,
        };
        assert_eq!(compare_places(Some(&local), &backward), PlaceChange::Apply);

        // Multi-step offline advance (base_rev -> next_rev -> rev3) still fast-forwards via history.
        let rev3 = id('4');
        let multi_step = Place {
            locator: BookPosition {
                spine: 6,
                source: 20,
            },
            revision: rev3,
            base: Some(next_rev.clone()),
            passage: None,
            history: vec![base_rev.clone(), next_rev],
            updated_at: 0,
        };
        assert_eq!(
            compare_places(Some(&local), &multi_step),
            PlaceChange::Apply
        );
        assert_eq!(
            compare_places(Some(&multi_step), &local),
            PlaceChange::Older
        );

        // Divergent edit from an unrelated base is a conflict.
        let divergent = Place {
            locator: BookPosition {
                spine: 4,
                source: 10,
            },
            revision: other_rev,
            base: None,
            passage: None,
            history: Vec::new(),
            updated_at: 0,
        };
        assert_eq!(
            compare_places(Some(&local), &divergent),
            PlaceChange::Conflict
        );
    }

    #[test]
    fn saved_items_and_sessions_validate() {
        let offer = Offer {
            id: id('b'),
            title: "雾渡".into(),
            filename: "wudu.epub".into(),
            format: BookFormat::Epub,
            bytes: None,
            place: None,
            options: None,
            shelf: None,
            saved_items: Some(vec![SavedItem {
                id: "saved-1".into(),
                spine: 0,
                start: 10,
                end: 18,
                passage: Some("渡口就只剩下".into()),
                note: "opening scene".into(),
                updated_at: 1_700_000_000_000,
            }]),
            audio_files: vec![
                AudioFileOffer {
                    path: "native/0.mp3".into(),
                    bytes: 4096,
                },
                AudioFileOffer {
                    path: "native/0.json".into(),
                    bytes: 1024,
                },
                AudioFileOffer {
                    path: "0123456789abcdef.opus".into(),
                    bytes: 2048,
                },
                AudioFileOffer {
                    path: "profiles/0123456789abcdef.json".into(),
                    bytes: 256,
                },
                AudioFileOffer {
                    path: "imported-voice.json".into(),
                    bytes: 256,
                },
            ],
            added_at: 1_700_000_000_000,
        };
        assert!(validate_offers(std::slice::from_ref(&offer)).is_ok());
        assert!(!is_valid_audio_rel_path("../escape.mp3"));
        assert!(!is_valid_audio_rel_path("native/01.mp3"));
        assert!(!is_valid_audio_rel_path("profiles/nothex.json"));
        assert!(PeerSyncPrefs::default().book_files);
        assert!(PeerSyncPrefs::default().audio);
        assert!(PeerSyncPrefs::default().lastingtales);
        assert!(PeerSyncPrefs::default().theme);
        assert!(PeerSyncPrefs::default().dict_enabled);

        let sess = SyncSession {
            lang: None,
            id: "uuid-sess-1".into(),
            book_id: id('b'),
            book_title: "雾渡".into(),
            korean: false,
            day_epoch: 20_500,
            started_secs: 1_770_000_000,
            ended_secs: 1_770_000_180,
            read_secs: 180,
            read_chars: 650,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 6,
            audio_secs_ms: 0,
            audio_chars: 0,
        };
        assert!(validate_sessions(std::slice::from_ref(&sess)).is_ok());
        // Duplicate session IDs must be rejected with a specific reason.
        let dup_err = validate_sessions(&[sess.clone(), sess.clone()]).unwrap_err();
        assert!(dup_err.contains("duplicate"), "unexpected err: {dup_err}");

        // Oversized UTF-8 book_title (>512 bytes) must be rejected.
        let mut long_title = sess.clone();
        long_title.book_title = "天".repeat(171); // 513 UTF-8 bytes
        let title_err = validate_sessions(&[long_title]).unwrap_err();
        assert!(title_err.contains("title"), "unexpected err: {title_err}");

        // Out-of-range audio totals must be rejected (parity with Android).
        let mut huge_audio = sess;
        huge_audio.audio_secs_ms = 86_400_000 * 7 + 1;
        let audio_err = validate_sessions(&[huge_audio]).unwrap_err();
        assert!(audio_err.contains("totals"), "unexpected err: {audio_err}");
    }

    #[test]
    fn persistent_tracker_and_custom_columns_validate() {
        let mut values = BTreeMap::new();
        values.insert(
            id('a'),
            BTreeMap::from([("col1".to_owned(), "5".to_owned())]),
        );
        let settings = PortableSettings {
            tracker: Some(TrackerSyncSettings {
                daily_goal_minutes: 30,
                daily_goal_chars: 5000,
                idle_minutes: 3,
                day_start_hour: 4,
                auto_start: true,
                goal_listening: true,
                speed_audio: true,
            }),
            custom_columns: Some(CustomColumnsSync {
                columns: vec![CustomColumnDefSync {
                    id: "col1".into(),
                    name: "Rating".into(),
                    kind: "rating".into(),
                    created_at: 1_700_000_000_000,
                }],
                values,
                updated: BTreeMap::from([(
                    id('a'),
                    BTreeMap::from([("col1".to_owned(), 1_700_000_000_000)]),
                )]),
                deleted_columns: BTreeMap::from([(
                    canonical_column_key("text", "OldCol"),
                    1_700_000_000_500,
                )]),
            }),
            skip_hapax: Some(true),
            ..Default::default()
        };
        assert!(validate_settings(&settings).is_ok());
        assert!(select_settings(&settings, PeerSyncPrefs::default().settings_choice()).is_err());
        assert!(
            select_settings(
                &settings,
                SettingsChoice {
                    tracker: true,
                    custom_columns: true,
                    skip_hapax: true,
                    ..Default::default()
                }
            )
            .is_ok()
        );
        assert_eq!(
            persistent_auth_message("sync", "peer1", "desk1", 1234, "abcd"),
            "yedu-lan-v1|sync|peer1|desk1|1234|abcd"
        );
    }

    #[test]
    fn vocabulary_settings_validate_and_select() {
        let mut settings = PortableSettings {
            vocabulary: Some(VocabularyConfig {
                hsk2025: vec![1, 2],
                marked_zh: vec!["渡口".into()],
                lists: vec![VocabularyListSync {
                    lang: None,
                    name: "Travel".into(),
                    korean: false,
                    words: vec!["灯笼".into()],
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(validate_settings(&settings).is_ok());
        assert!(
            select_settings(
                &settings,
                SettingsChoice {
                    vocabulary: true,
                    ..Default::default()
                }
            )
            .is_ok()
        );
        let book = ReadBookSync {
            id: "ab".repeat(32),
            title: "美人剑".into(),
            read: 100,
            percent: 90,
            min_count: 10,
            words: vec!["江湖".into()],
            ..Default::default()
        };
        settings.vocabulary.as_mut().unwrap().read_books = vec![book.clone()];
        settings.vocabulary.as_mut().unwrap().lookups = vec![LookupSync {
            word: "渡口".into(),
            count: 2,
            first: 5,
            last: 9,
            ..Default::default()
        }];
        assert!(validate_settings(&settings).is_ok());
        settings.vocabulary.as_mut().unwrap().read_books[0].id = "not-a-hash".into();
        assert!(validate_settings(&settings).is_err());
        settings.vocabulary = None;
        assert!(
            select_settings(
                &settings,
                SettingsChoice {
                    vocabulary: true,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn read_books_and_lookups_merge_idempotently() {
        let id = "cd".repeat(32);
        let old = ReadBookSync {
            id: id.clone(),
            read: 100,
            words: vec!["一".into()],
            started: Some(20_000),
            finished: Some(20_005),
            ..Default::default()
        };
        let newer = ReadBookSync {
            id: id.clone(),
            read: 200,
            words: vec!["二".into()],
            ..Default::default()
        };
        let mut local = vec![old.clone()];
        assert!(ReadBookSync::merge(
            &mut local,
            std::slice::from_ref(&newer)
        ));
        assert_eq!(local[0].words, ["二"]);
        // The later mark had no dates: the earlier one's are kept.
        assert_eq!(local[0].started, Some(20_000));
        assert!(!ReadBookSync::merge(
            &mut local,
            std::slice::from_ref(&newer)
        ));
        // An older mark arriving later changes nothing.
        assert!(!ReadBookSync::merge(&mut local, &[old]));
        let other = ReadBookSync {
            id: "ef".repeat(32),
            read: 1,
            ..Default::default()
        };
        assert!(ReadBookSync::merge(&mut local, &[other]));
        assert_eq!(local.len(), 2);

        let a = LookupSync {
            word: "渡口".into(),
            count: 3,
            first: 10,
            last: 50,
            book: "x".into(),
            ..Default::default()
        };
        let b = LookupSync {
            word: "渡口".into(),
            count: 2,
            first: 5,
            last: 60,
            book: "y".into(),
            ..Default::default()
        };
        let m = a.merged(&b);
        assert_eq!((m.count, m.first, m.last, m.book.as_str()), (3, 5, 60, "y"));
        assert_eq!(m.merged(&b), m);
        assert_eq!(b.merged(&a), m);
    }

    #[test]
    fn danmei_wordlist_and_code_parsing() {
        assert_eq!(DANMEI_WORDS.len(), 256);
        let mut seen = BTreeSet::new();
        for &w in &DANMEI_WORDS {
            assert!(
                (3..=6).contains(&w.len()),
                "word {w:?} outside 3..=6 letter bound"
            );
            assert!(
                w.bytes().all(|b| b.is_ascii_lowercase()),
                "word {w:?} is not lowercase ASCII"
            );
            assert!(seen.insert(w), "duplicate danmei word: {w}");
        }
        let canonical = format_danmei_code([32, 33, 0]);
        assert_eq!(canonical, "jade-lotus-shizun");
        assert_eq!(display_danmei_code(&canonical), "jade · lotus · shizun");
        assert_eq!(
            parse_danmei_code("  JADE   lotus · Shizun ").unwrap(),
            "jade-lotus-shizun"
        );
        let typo = parse_danmei_code("jade louts shizun").unwrap_err();
        assert!(typo.contains("lotus"), "expected suggestion, got: {typo}");
        assert!(parse_danmei_code("jade lotus").is_err());
    }
}

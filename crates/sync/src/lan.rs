//! Wire records for the desktop and Android LAN transfer.

use hanstat_reading_core::cover::CoverMark;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::position::BookPosition;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod anki_words;
mod clean;
mod columns;
mod features;
mod items;
mod keys;
mod left_places;
mod offers;
mod pairing;
mod settings;
mod tombstones;
mod vocabulary;

pub use anki_words::*;
pub use clean::*;
pub use columns::*;
pub use features::*;
pub use items::*;
pub use keys::*;
pub use left_places::*;
pub use offers::*;
pub use pairing::*;
pub use settings::*;
pub use tombstones::*;
pub use vocabulary::*;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PERSISTENT_PORT: u16 = 41835;
pub const DEFAULT_PAIRING_PORT: u16 = 41836;
pub const MDNS_SERVICE_TYPE: &str = "_yedu._tcp.local.";
pub const MDNS_PAIR_SERVICE_TYPE: &str = "_yedu-pair._tcp.local.";
pub const MAX_PAKE_ATTEMPTS: usize = 5;
pub const MAX_FRAME: usize = 16 * 1024 * 1024;
/// What a device that knows neither `lan_wire` nor the rest of a Dropbox state
/// takes. More books and sessions go where it doesn't look.
pub const MAX_BOOKS: usize = 500;
pub const MAX_SAVED_ITEMS_PER_BOOK: usize = 2_000;
pub const MAX_SYNC_SESSIONS: usize = 5_000;
/// What this version takes.
pub const MAX_ALL_BOOKS: usize = 20_000;
pub const MAX_ALL_SESSIONS: usize = 200_000;
pub const MAX_DICTIONARIES: usize = 200;
pub const MAX_VOCAB_WORDS: usize = 500_000;
pub const MAX_VOCAB_LISTS: usize = 200;
pub const MAX_READ_BOOKS: usize = 5_000;
/// All read books' words together.
pub const MAX_READ_WORDS: usize = 1_500_000;
pub const MAX_LOOKUPS: usize = 100_000;
pub const MAX_CUSTOM_COLUMNS: usize = 64;
pub const MAX_CUSTOM_COLUMN_BOOKS: usize = 5_000;
pub const MAX_CUSTOM_COLUMN_VALUE_BYTES: usize = MAX_TEXT_BYTES;
/// A note, a saved passage or the text in a custom column.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
/// What versions up to 2027.01.01.01 take of one. The rest is sent beside it.
const OLD_TEXT_BYTES: usize = 4_096;
pub const MAX_PLACE_HISTORY: usize = 128;
pub const MAX_AUDIO_FILES_PER_BOOK: usize = 10_000;
pub const MAX_AUDIO_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LASTINGTALES_LINKS: usize = 5_000;
pub const MAX_TOMBSTONES: usize = 10_000;
pub const MAX_SAVED_WORDS: usize = 100_000;
pub const MAX_CUSTOM_THEMES: usize = 64;
pub const MAX_CATALOGUE_ENTRIES: usize = 5_000;
pub const MAX_ANALYSIS_OVERRIDES: usize = 5_000;
pub const MAX_STYLE_RATINGS: usize = 20_000;
pub const MAX_UPDATED_AT_KEYS: usize = 128;

fn is_zero(v: &u64) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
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
    /// The last page of the book was on screen. The place is only where that
    /// page begins, and another screen may need more pages from there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finished: bool,
    /// Optional book-level progress in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`).
    /// Carried so receivers immediately know progress without parsing every chapter after sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_bps: Option<u16>,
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

    /// Record `rev` into a bounded ancestor history (`MAX_PLACE_HISTORY`).
    pub fn push_history(history: &mut Vec<String>, rev: &str) {
        if !is_book_id(rev) {
            return;
        }
        history.retain(|h| h != rev);
        history.push(rev.to_owned());
        if history.len() > MAX_PLACE_HISTORY {
            let excess = history.len() - MAX_PLACE_HISTORY;
            history.drain(0..excess);
        }
    }

    /// Normalize an incoming place when accepting it locally: fold its previous
    /// `base` and `revision` into `history`, set `base = Some(revision)`, and
    /// backfill `updated_at` if zero.
    pub fn accept_incoming(&mut self, fallback_updated_at: u64) {
        if let Some(prev_base) = self.base.clone() {
            Self::push_history(&mut self.history, &prev_base);
        }
        let rev = self.revision.clone();
        Self::push_history(&mut self.history, &rev);
        self.base = Some(rev);
        if self.updated_at == 0 {
            self.updated_at = fallback_updated_at;
        }
    }

    /// Advance `base` and `history` after a peer acknowledged `revision`.
    pub fn acknowledge(&mut self, revision: &str) -> bool {
        if self.revision != revision {
            return false;
        }
        self.base = Some(revision.to_owned());
        Self::push_history(&mut self.history, revision);
        true
    }

    /// Mark a peer's `base_revision` as superseded by this local place so the
    /// next sync fast-forwards the peer to this place.
    pub fn adopt_base(&mut self, base_revision: &str) {
        self.base = Some(base_revision.to_owned());
        Self::push_history(&mut self.history, base_revision);
    }
}

/// Whether both devices read on from different places, and neither knows the
/// place of the other.
pub fn places_parted(local: &Place, incoming: &Place) -> bool {
    local.locator != incoming.locator
        && (local.revision == incoming.revision
            || !incoming.has_ancestor(&local.revision) && !local.has_ancestor(&incoming.revision))
}

/// Which of two parted places a book goes on from: the later one. The first
/// page, where a book is that was only looked at, gives way to any other.
fn later_place(local: &Place, incoming: &Place) -> PlaceChange {
    let is_start = |p: &Place| p.locator.spine == 0 && p.locator.source == 0 && !p.finished;
    match (is_start(local), is_start(incoming)) {
        (true, false) => return PlaceChange::Apply,
        (false, true) => return PlaceChange::Older,
        _ => {}
    }
    // A place from before places had times can't be compared.
    match (local.updated_at, incoming.updated_at) {
        (0, _) | (_, 0) => PlaceChange::Conflict,
        (a, b) => match b.cmp(&a) {
            std::cmp::Ordering::Greater => PlaceChange::Apply,
            std::cmp::Ordering::Less => PlaceChange::Older,
            std::cmp::Ordering::Equal => PlaceChange::Conflict,
        },
    }
}

/// What to do with the place of another device. One that was read on from the
/// place here wins over it, and so does the later of two that parted.
pub fn compare_places(local: Option<&Place>, incoming: &Place) -> PlaceChange {
    let Some(local) = local else {
        return PlaceChange::Apply;
    };
    if local.locator == incoming.locator {
        // The end of the book reached on one device counts on the other.
        match (local.finished, incoming.finished) {
            (false, true) => PlaceChange::Apply,
            (true, false) => PlaceChange::Older,
            _ => PlaceChange::Same,
        }
    } else if places_parted(local, incoming) {
        later_place(local, incoming)
    } else if incoming.has_ancestor(&local.revision) {
        PlaceChange::Apply
    } else {
        PlaceChange::Older
    }
}

/// Result of reducing all remote devices' places for one book in memory before
/// applying anything locally.
#[derive(Debug)]
pub struct ReducedRemotePlaces<'a, D> {
    /// The single winning remote place to apply locally (if any).
    pub winner: Option<(D, &'a Place)>,
    /// Revisions of remote devices already at the same spot (for ack / `note_same`).
    pub same_revisions: Vec<String>,
    /// Whether at least one remote device was already at `local`'s exact spot.
    pub matched_local: bool,
    /// Unresolved conflicts that remain even against the winning place.
    pub conflicts: Vec<(D, &'a Place)>,
}

/// Reduce candidate remote places for one book (sorted oldest-to-newest by remote
/// snapshot time) into at most one winning `Place` to apply, eliminating redundant
/// multi-device overwrites during Dropbox sync.
pub fn reduce_remote_places<'a, D: Eq>(
    local: Option<&Place>,
    local_has_unmapped_place: bool,
    reset_ts: u64,
    candidates: impl IntoIterator<Item = (D, &'a Place)>,
) -> ReducedRemotePlaces<'a, D> {
    let mut effective: Option<Place> = local.cloned();
    let mut winner: Option<(D, &'a Place)> = None;
    let mut same_revisions: Vec<String> = Vec::new();
    let mut matched_local = false;
    let mut conflicts: Vec<(D, &'a Place)> = Vec::new();

    for (dev, incoming) in candidates {
        if reset_ts > 0 && incoming.updated_at <= reset_ts {
            continue;
        }
        let mut change = compare_places(effective.as_ref(), incoming);
        if effective.is_none() && local_has_unmapped_place {
            change = PlaceChange::Conflict;
        }
        match change {
            PlaceChange::Apply => {
                conflicts.retain(|(d, _)| *d != dev);
                let mut next = incoming.clone();
                next.accept_incoming(next.updated_at);
                effective = Some(next);
                winner = Some((dev, incoming));
            }
            PlaceChange::Same => {
                conflicts.retain(|(d, _)| *d != dev);
                if winner.is_none() {
                    matched_local = true;
                }
                if !same_revisions.iter().any(|r| r == &incoming.revision) {
                    same_revisions.push(incoming.revision.clone());
                }
            }
            PlaceChange::Conflict => {
                conflicts.retain(|(d, _)| *d != dev);
                conflicts.push((dev, incoming));
            }
            PlaceChange::Older => {}
        }
    }

    if let Some(ref eff) = effective {
        conflicts.retain(|(_, p)| compare_places(Some(eff), p) == PlaceChange::Conflict);
    }

    ReducedRemotePlaces {
        winner,
        same_revisions,
        matched_local,
        conflicts,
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
    /// Legacy/informative read flag. `Some(false)` MUST NEVER unset a local read mark —
    /// only `SyncTombstones.unmarked_read` propagates read unmarking across devices.
    #[serde(default)]
    pub read: Option<bool>,
    /// The reader's 简/繁 switch for this book. Older peers ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptMark>,
    /// Unix milliseconds when `title` was manually renamed (0 = legacy/auto).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub title_at: u64,
    /// Unix milliseconds when `series` / `series_index_tenths` was changed or cleared (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub series_at: u64,
    /// True when `series` was explicitly cleared at `series_at`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub series_cleared: bool,
    /// The author the user typed, which may be empty, and when (Unix
    /// milliseconds). Not told without a time: the file says it already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub author_at: u64,
    /// The cover the user chose. Its picture syncs as a file ("cover").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<CoverMark>,
}

impl ShelfMeta {
    /// Takes in what another device says of the same book, each thing by its
    /// own time. One device may not know what another one changed.
    pub fn take_newer(&mut self, other: &Self) {
        if self.title.is_none() || other.title.is_some() && other.title_at > self.title_at {
            self.title.clone_from(&other.title);
            self.title_at = other.title_at;
        }
        let tells = |m: &Self| m.series.is_some() || m.series_cleared;
        if !tells(self) || tells(other) && other.series_at > self.series_at {
            self.series.clone_from(&other.series);
            self.series_index_tenths = other.series_index_tenths;
            self.series_cleared = other.series_cleared;
            self.series_at = other.series_at;
        }
        if other.author.is_some() && other.author_at > self.author_at {
            self.author.clone_from(&other.author);
            self.author_at = other.author_at;
        }
        if let Some(cover) = &other.cover
            && CoverMark::newer(self.cover.as_ref(), cover)
        {
            self.cover = Some(cover.clone());
        }
        if let Some(script) = other.script
            && ScriptMark::newer(self.script, script)
        {
            self.script = Some(script);
        }
        self.read = match (self.read, other.read) {
            (Some(a), Some(b)) => Some(a || b),
            (a, b) => a.or(b),
        };
    }
}

/// The kept pictures that covers of books and of a synced comics list were cut
/// from.
pub fn cover_pictures<'a>(
    shelves: impl IntoIterator<Item = &'a ShelfMeta>,
    comics: Option<&serde_json::Value>,
) -> BTreeSet<String> {
    let books = shelves
        .into_iter()
        .filter_map(|m| m.cover.as_ref()?.picture.clone());
    let comics = comics.and_then(|c| c["comics"].as_array());
    let comics = comics.into_iter().flatten();
    let comics = comics.filter_map(|c| c["cover"]["picture"].as_str().map(str::to_owned));
    books
        .chain(comics)
        .filter(|n| hanstat_reading_core::cover::is_picture(n))
        .collect()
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

/// The text sizes of the reader, on every platform.
pub const TEXT_SIZES: std::ops::RangeInclusive<u16> = 8..=96;

/// What versions up to 2026.12.28.00 take as `font_size`; they refuse the whole sync for any other.
const OLD_TEXT_SIZES: std::ops::RangeInclusive<u16> = 12..=48;

/// [`TEXT_SIZES`] for a size kept as `f32`.
pub fn clamp_text_size(size: f32) -> f32 {
    size.clamp(f32::from(*TEXT_SIZES.start()), f32::from(*TEXT_SIZES.end()))
}

/// A text size is sent as one that older versions take, and if that isn't the real one, that as `text_size` too.
pub(crate) fn text_size_to_wire(size: u16) -> (u16, Option<u16>) {
    let old = size.clamp(*OLD_TEXT_SIZES.start(), *OLD_TEXT_SIZES.end());
    if size == 0 || old == size {
        (size, None)
    } else {
        (old, Some(size))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "TypographyWire", into = "TypographyWire")]
pub struct TypographySettings {
    pub sans_default: bool,
    pub font_size: u16,
    pub line_spacing_hundredths: u16,
    pub paragraph_spacing_hundredths: Option<u16>,
    pub margins_hundredths: u16,
}

impl From<TypographyWire> for TypographySettings {
    fn from(w: TypographyWire) -> Self {
        Self {
            sans_default: w.sans_default,
            font_size: w.text_size.unwrap_or(w.font_size),
            line_spacing_hundredths: w.line_spacing_hundredths,
            paragraph_spacing_hundredths: w.paragraph_spacing_hundredths,
            margins_hundredths: w.margins_hundredths,
        }
    }
}

impl From<TypographySettings> for TypographyWire {
    fn from(t: TypographySettings) -> Self {
        let (font_size, text_size) = text_size_to_wire(t.font_size);
        Self {
            sans_default: t.sans_default,
            font_size,
            text_size,
            line_spacing_hundredths: t.line_spacing_hundredths,
            paragraph_spacing_hundredths: t.paragraph_spacing_hundredths,
            margins_hundredths: t.margins_hundredths,
        }
    }
}

#[derive(Deserialize, Serialize)]
struct TypographyWire {
    sans_default: bool,
    font_size: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_size: Option<u16>,
    line_spacing_hundredths: u16,
    #[serde(default)]
    paragraph_spacing_hundredths: Option<u16>,
    margins_hundredths: u16,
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

#[cfg(test)]
mod tests;

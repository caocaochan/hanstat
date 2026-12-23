//! Wire records for the desktop and Android LAN transfer.

use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::position::BookPosition;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
pub const MAX_VOCAB_WORDS: usize = 250_000;
pub const MAX_VOCAB_LISTS: usize = 200;
pub const MAX_READ_BOOKS: usize = 5_000;
/// All read books' words together.
pub const MAX_READ_WORDS: usize = 500_000;
pub const MAX_LOOKUPS: usize = 100_000;
pub const MAX_CUSTOM_COLUMNS: usize = 64;
pub const MAX_CUSTOM_COLUMN_BOOKS: usize = 5_000;
pub const MAX_CUSTOM_COLUMN_VALUE_BYTES: usize = 4_096;
pub const MAX_PLACE_HISTORY: usize = 128;
pub const MAX_AUDIO_FILES_PER_BOOK: usize = 10_000;
pub const MAX_AUDIO_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LASTINGTALES_LINKS: usize = 5_000;
pub const MAX_TOMBSTONES: usize = 10_000;
pub const MAX_SAVED_WORDS: usize = 100_000;
pub const MAX_CUSTOM_THEMES: usize = 64;
pub const MAX_CATALOGUE_ENTRIES: usize = 5_000;
pub const MAX_ANALYSIS_OVERRIDES: usize = 5_000;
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VocabWordStatus {
    #[default]
    Known,
    Unknown,
    Removed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabWordMark {
    pub status: VocabWordStatus,
    pub at: u64,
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
    /// Stable list identifier so renames update in-place without duplication.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Unix milliseconds when this list's name/metadata was last modified (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
    /// word -> Unix ms when added to this list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_added: BTreeMap<String, u64>,
    /// word -> Unix ms when removed from this list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_removed: BTreeMap<String, u64>,
}

/// Per-language vocabulary bucket for non-Chinese/non-Korean languages (`"ja"`, `"en"`, `"de"`, `"fr"`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabLangSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<String>,
}

impl VocabLangSync {
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
            && self.marked.is_empty()
            && self.unknown.is_empty()
            && self.names.is_empty()
            && self.taken_back.is_empty()
    }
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
    /// Additional per-language vocabulary buckets keyed by BCP-47 tag (`"ja"`, `"en"`, `"de"`, `"fr"`).
    /// Chinese and Korean stay in the top-level fields above for backward compatibility with older peers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub langs: BTreeMap<String, VocabLangSync>,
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
    /// Per-level LWW timestamps: key e.g. `"hsk2025:3"`, `"tocfl:2"`, `"ko:1"`, `"ja:5"`.
    /// Positive = enabled at `ts` ms; negative = unchecked at `-ts` ms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub level_states: BTreeMap<String, i64>,
    /// Per-language word LWW states (`lang_tag -> word -> { status, at }`), enabling
    /// `Unknown -> Known` transitions and removals to propagate cleanly.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_states: BTreeMap<String, BTreeMap<String, VocabWordMark>>,
    /// Per-language name LWW states (`lang_tag -> name -> signed_ms`; >0 added, <0 removed).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_states: BTreeMap<String, BTreeMap<String, i64>>,
    /// Per-language taken-back LWW states (`lang_tag -> word -> signed_ms`; >0 taken back, <0 restored).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub taken_back_states: BTreeMap<String, BTreeMap<String, i64>>,
    /// Deleted vocabulary lists keyed by stable `id` or legacy `"<lang_tag>|<name>"` -> Unix ms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_lists: BTreeMap<String, u64>,
    /// Forgotten popup lookups keyed by [`lookup_key`] -> Unix ms when forgotten.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lookup_removed: BTreeMap<String, u64>,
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

/// Canonical lookup map key for `(word, lang)`: Chinese folds T→S, other
/// languages carry a `\0<lang_tag>:` prefix.
pub fn lookup_key(word: &str, lang: Lang) -> String {
    let w = word.trim();
    if w.is_empty() {
        return String::new();
    }
    match lang {
        Lang::Zh => hanstat_reading_core::script::fold_t2s(w),
        _ => format!("\0{}:{w}", lang.tag()),
    }
}

/// Language of a key produced by [`lookup_key`].
pub fn lookup_key_lang(key: &str) -> Lang {
    key.strip_prefix('\0')
        .and_then(|k| k.split_once(':'))
        .and_then(|(tag, _)| Lang::from_code(tag))
        .unwrap_or(Lang::Zh)
}

impl LookupSync {
    /// Canonical deduplication key for this lookup record.
    pub fn key(&self) -> String {
        lookup_key(&self.word, self.lang())
    }

    /// The merged record of two counts of the same word: idempotent and order-free.
    pub fn merged(&self, other: &LookupSync) -> LookupSync {
        let newer = if other.last > self.last { other } else { self };
        let lang = self.lang.or(other.lang);
        LookupSync {
            word: newer.word.clone(),
            korean: lang.map_or(self.korean, Lang::is_ko),
            lang,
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

/// Merge `incoming` lookup records into `local` idempotently by [`LookupSync::key`].
/// Returns the number of records inserted or updated.
pub fn merge_lookups(local: &mut Vec<LookupSync>, incoming: &[LookupSync]) -> usize {
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (i, item) in local.iter().enumerate() {
        let k = item.key();
        if !k.is_empty() {
            index.entry(k).or_insert(i);
        }
    }
    let mut changed = 0usize;
    for inc in incoming {
        if inc.count == 0 {
            continue;
        }
        let k = inc.key();
        if k.is_empty() {
            continue;
        }
        if let Some(&pos) = index.get(&k) {
            let next = local[pos].merged(inc);
            if next != local[pos] {
                local[pos] = next;
                changed += 1;
            }
        } else {
            let pos = local.len();
            local.push(inc.clone());
            index.insert(k, pos);
            changed += 1;
        }
    }
    changed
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
            || self.langs.values().any(|l| !l.is_empty())
            || !self.lists.is_empty()
            || !self.read_books.is_empty()
            || !self.taken_back_zh.is_empty()
            || !self.taken_back_ko.is_empty()
            || !self.lookups.is_empty()
            || !self.level_states.is_empty()
            || !self.word_states.is_empty()
            || !self.name_states.is_empty()
            || !self.taken_back_states.is_empty()
            || !self.deleted_lists.is_empty()
            || !self.lookup_removed.is_empty()
    }

    /// Merge `incoming` vocabulary sets, imported word lists, read books,
    /// taken-back words, lookups, and LWW removal tombstones into `self`.
    /// Falls back cleanly to additive union for legacy peers that omit timestamps.
    /// Returns `true` if anything changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        fn union_u8(dst: &mut Vec<u8>, src: &[u8]) -> bool {
            let mut changed = false;
            for &v in src {
                if !dst.contains(&v) {
                    dst.push(v);
                    changed = true;
                }
            }
            if changed {
                dst.sort_unstable();
            }
            changed
        }
        fn union_str(dst: &mut Vec<String>, src: &[String]) -> bool {
            let mut seen: BTreeSet<String> = dst.iter().cloned().collect();
            let mut changed = false;
            for w in src {
                let t = w.trim();
                if !t.is_empty() && seen.insert(t.to_owned()) {
                    dst.push(t.to_owned());
                    changed = true;
                }
            }
            changed
        }
        fn merge_signed_map(dst: &mut BTreeMap<String, i64>, src: &BTreeMap<String, i64>) -> bool {
            let mut changed = false;
            for (k, &v) in src {
                if k.trim().is_empty() || v == 0 {
                    continue;
                }
                let entry = dst.entry(k.clone()).or_insert(0);
                if v.unsigned_abs() > entry.unsigned_abs() {
                    *entry = v;
                    changed = true;
                }
            }
            changed
        }
        fn apply_level_states(
            dst: &mut Vec<u8>,
            prefix: &str,
            states: &BTreeMap<String, i64>,
        ) -> bool {
            let mut changed = false;
            let pfx = format!("{prefix}:");
            for (k, &ts) in states {
                let Some(rest) = k.strip_prefix(&pfx) else {
                    continue;
                };
                let Ok(lvl) = rest.parse::<u8>() else {
                    continue;
                };
                if ts > 0 {
                    if !dst.contains(&lvl) {
                        dst.push(lvl);
                        dst.sort_unstable();
                        changed = true;
                    }
                } else if ts < 0 {
                    let before = dst.len();
                    dst.retain(|&x| x != lvl);
                    if dst.len() != before {
                        changed = true;
                    }
                }
            }
            changed
        }
        fn apply_word_states(
            marked: &mut Vec<String>,
            unknown: &mut Vec<String>,
            states: Option<&BTreeMap<String, VocabWordMark>>,
        ) -> bool {
            let mut changed = false;
            let mut marked_set: BTreeSet<String> = marked.iter().cloned().collect();
            let mut unknown_set: BTreeSet<String> = unknown.iter().cloned().collect();
            if let Some(map) = states {
                for (word, mark) in map {
                    let w = word.trim();
                    if w.is_empty() || mark.at == 0 {
                        continue;
                    }
                    match mark.status {
                        VocabWordStatus::Known => {
                            if marked_set.insert(w.to_owned()) {
                                marked.push(w.to_owned());
                                changed = true;
                            }
                            if unknown_set.remove(w) {
                                unknown.retain(|x| x != w);
                                changed = true;
                            }
                        }
                        VocabWordStatus::Unknown => {
                            if unknown_set.insert(w.to_owned()) {
                                unknown.push(w.to_owned());
                                changed = true;
                            }
                            if marked_set.remove(w) {
                                marked.retain(|x| x != w);
                                changed = true;
                            }
                        }
                        VocabWordStatus::Removed => {
                            if marked_set.remove(w) {
                                marked.retain(|x| x != w);
                                changed = true;
                            }
                            if unknown_set.remove(w) {
                                unknown.retain(|x| x != w);
                                changed = true;
                            }
                        }
                    }
                }
            }
            // Legacy words without an explicit word_state keep the historical
            // invariant that unknown beats marked.
            let before = marked.len();
            marked.retain(|w| {
                let has_known_state = states
                    .and_then(|m| m.get(w))
                    .is_some_and(|mark| mark.at > 0 && mark.status == VocabWordStatus::Known);
                has_known_state || !unknown_set.contains(w)
            });
            if marked.len() != before {
                changed = true;
            }
            changed
        }
        fn apply_signed_str_states(
            dst: &mut Vec<String>,
            states: Option<&BTreeMap<String, i64>>,
        ) -> bool {
            let Some(map) = states else {
                return false;
            };
            let mut changed = false;
            let mut set: BTreeSet<String> = dst.iter().cloned().collect();
            for (word, &ts) in map {
                let w = word.trim();
                if w.is_empty() || ts == 0 {
                    continue;
                }
                if ts > 0 {
                    if set.insert(w.to_owned()) {
                        dst.push(w.to_owned());
                        changed = true;
                    }
                } else if set.remove(w) {
                    dst.retain(|x| x != w);
                    changed = true;
                }
            }
            changed
        }

        let mut changed = false;

        // 1. Merge LWW state maps first so they govern reconciliation below.
        changed |= merge_signed_map(&mut self.level_states, &incoming.level_states);
        for (lang_tag, inc_map) in &incoming.word_states {
            let target = self.word_states.entry(lang_tag.clone()).or_default();
            for (word, &mark) in inc_map {
                let w = word.trim();
                if w.is_empty() || mark.at == 0 {
                    continue;
                }
                match target.get_mut(w) {
                    Some(cur) if mark.at > cur.at => {
                        *cur = mark;
                        changed = true;
                    }
                    None => {
                        target.insert(w.to_owned(), mark);
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        for (lang_tag, inc_map) in &incoming.name_states {
            let target = self.name_states.entry(lang_tag.clone()).or_default();
            changed |= merge_signed_map(target, inc_map);
        }
        for (lang_tag, inc_map) in &incoming.taken_back_states {
            let target = self.taken_back_states.entry(lang_tag.clone()).or_default();
            changed |= merge_signed_map(target, inc_map);
        }
        for (k, &ts) in &incoming.deleted_lists {
            if k.trim().is_empty() || ts == 0 {
                continue;
            }
            let entry = self.deleted_lists.entry(k.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        for (k, &ts) in &incoming.lookup_removed {
            if k.is_empty() || ts == 0 {
                continue;
            }
            let entry = self.lookup_removed.entry(k.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }

        // 2. Union legacy level vectors, then apply LWW level_states.
        changed |= union_u8(&mut self.hsk2025, &incoming.hsk2025);
        changed |= union_u8(&mut self.hsk2021, &incoming.hsk2021);
        changed |= union_u8(&mut self.hsk2, &incoming.hsk2);
        changed |= union_u8(&mut self.tocfl, &incoming.tocfl);
        changed |= union_u8(&mut self.korean_levels, &incoming.korean_levels);
        changed |= apply_level_states(&mut self.hsk2025, "hsk2025", &self.level_states);
        changed |= apply_level_states(&mut self.hsk2021, "hsk2021", &self.level_states);
        changed |= apply_level_states(&mut self.hsk2, "hsk2", &self.level_states);
        changed |= apply_level_states(&mut self.tocfl, "tocfl", &self.level_states);
        changed |= apply_level_states(&mut self.korean_levels, "ko", &self.level_states);

        // 3. Union legacy word/name/taken_back vectors, then reconcile with LWW states.
        changed |= union_str(&mut self.unknown_zh, &incoming.unknown_zh);
        changed |= union_str(&mut self.marked_zh, &incoming.marked_zh);
        changed |= apply_word_states(
            &mut self.marked_zh,
            &mut self.unknown_zh,
            self.word_states.get("zh"),
        );
        changed |= union_str(&mut self.names_zh, &incoming.names_zh);
        changed |= apply_signed_str_states(&mut self.names_zh, self.name_states.get("zh"));

        changed |= union_str(&mut self.unknown_ko, &incoming.unknown_ko);
        changed |= union_str(&mut self.marked_ko, &incoming.marked_ko);
        changed |= apply_word_states(
            &mut self.marked_ko,
            &mut self.unknown_ko,
            self.word_states.get("ko"),
        );
        changed |= union_str(&mut self.names_ko, &incoming.names_ko);
        changed |= apply_signed_str_states(&mut self.names_ko, self.name_states.get("ko"));

        changed |= union_str(&mut self.taken_back_zh, &incoming.taken_back_zh);
        changed |=
            apply_signed_str_states(&mut self.taken_back_zh, self.taken_back_states.get("zh"));
        changed |= union_str(&mut self.taken_back_ko, &incoming.taken_back_ko);
        changed |=
            apply_signed_str_states(&mut self.taken_back_ko, self.taken_back_states.get("ko"));

        // Non-zh/ko languages: iterate over both incoming.langs and any language present in LWW maps.
        let mut extra_tags: BTreeSet<String> = BTreeSet::new();
        for tag in incoming.langs.keys().chain(self.langs.keys()) {
            if let Some(l) = Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko()) {
                extra_tags.insert(l.tag().to_owned());
            }
        }
        for tag in self
            .word_states
            .keys()
            .chain(self.name_states.keys())
            .chain(self.taken_back_states.keys())
        {
            if let Some(l) = Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko()) {
                extra_tags.insert(l.tag().to_owned());
            }
        }
        for tag in extra_tags {
            let inc_bucket = incoming.langs.get(&tag);
            let has_states = self.word_states.contains_key(&tag)
                || self.name_states.contains_key(&tag)
                || self.taken_back_states.contains_key(&tag)
                || self
                    .level_states
                    .keys()
                    .any(|k| k.starts_with(&format!("{tag}:")));
            if inc_bucket.is_none_or(VocabLangSync::is_empty)
                && !self.langs.contains_key(&tag)
                && !has_states
            {
                continue;
            }
            let entry = self.langs.entry(tag.clone()).or_default();
            if let Some(inc) = inc_bucket {
                changed |= union_u8(&mut entry.levels, &inc.levels);
                changed |= union_str(&mut entry.unknown, &inc.unknown);
                changed |= union_str(&mut entry.marked, &inc.marked);
                changed |= union_str(&mut entry.names, &inc.names);
                changed |= union_str(&mut entry.taken_back, &inc.taken_back);
            }
            changed |= apply_level_states(&mut entry.levels, &tag, &self.level_states);
            changed |= apply_word_states(
                &mut entry.marked,
                &mut entry.unknown,
                self.word_states.get(&tag),
            );
            changed |= apply_signed_str_states(&mut entry.names, self.name_states.get(&tag));
            changed |=
                apply_signed_str_states(&mut entry.taken_back, self.taken_back_states.get(&tag));
        }
        self.langs.retain(|_, b| !b.is_empty());

        // 4. Merge vocabulary lists (matching by stable `id` first so renames don't duplicate,
        //    applying `deleted_lists` and per-list `word_removed`).
        let is_list_deleted = |list: &VocabularyListSync, del: &BTreeMap<String, u64>| -> bool {
            let legacy_key = format!("{}|{}", list.lang().tag(), list.name.trim());
            let by_id = !list.id.is_empty()
                && del
                    .get(&list.id)
                    .copied()
                    .is_some_and(|ts| ts > 0 && ts >= list.updated_at);
            let by_name = del
                .get(&legacy_key)
                .copied()
                .is_some_and(|ts| ts > 0 && ts >= list.updated_at);
            by_id || by_name
        };

        let before_lists = self.lists.len();
        self.lists
            .retain(|l| !is_list_deleted(l, &self.deleted_lists));
        if self.lists.len() != before_lists {
            changed = true;
        }

        for list in &incoming.lists {
            if is_list_deleted(list, &self.deleted_lists) {
                continue;
            }
            let inc_lang = list.lang();
            let existing = if !list.id.is_empty() {
                self.lists
                    .iter_mut()
                    .find(|l| !l.id.is_empty() && l.id == list.id)
            } else {
                None
            };
            let existing = match existing {
                Some(e) => Some(e),
                None => self
                    .lists
                    .iter_mut()
                    .find(|l| l.name == list.name && l.lang() == inc_lang),
            };
            if let Some(existing) = existing {
                if existing.lang.is_none() && list.lang.is_some() {
                    existing.set_lang(inc_lang);
                    changed = true;
                }
                if existing.id.is_empty() && !list.id.is_empty() {
                    existing.id = list.id.clone();
                    changed = true;
                }
                if list.updated_at > existing.updated_at {
                    if existing.name != list.name {
                        existing.name = list.name.clone();
                    }
                    existing.updated_at = list.updated_at;
                    changed = true;
                }
                for (w, &ts) in &list.word_added {
                    let e = existing.word_added.entry(w.clone()).or_insert(0);
                    if ts > *e {
                        *e = ts;
                        changed = true;
                    }
                }
                for (w, &ts) in &list.word_removed {
                    let e = existing.word_removed.entry(w.clone()).or_insert(0);
                    if ts > *e {
                        *e = ts;
                        changed = true;
                    }
                }
                changed |= union_str(&mut existing.words, &list.words);
                let before_w = existing.words.len();
                existing.words.retain(|w| {
                    let rem = existing.word_removed.get(w).copied().unwrap_or(0);
                    let add = existing.word_added.get(w).copied().unwrap_or(0);
                    !(rem > 0 && rem >= add)
                });
                if existing.words.len() != before_w {
                    changed = true;
                }
            } else {
                let mut words = Vec::new();
                union_str(&mut words, &list.words);
                words.retain(|w| {
                    let rem = list.word_removed.get(w).copied().unwrap_or(0);
                    let add = list.word_added.get(w).copied().unwrap_or(0);
                    !(rem > 0 && rem >= add)
                });
                self.lists.push(VocabularyListSync {
                    lang: list.lang.or(Some(inc_lang)),
                    name: list.name.clone(),
                    korean: inc_lang.is_ko(),
                    words,
                    id: list.id.clone(),
                    updated_at: list.updated_at,
                    word_added: list.word_added.clone(),
                    word_removed: list.word_removed.clone(),
                });
                changed = true;
            }
        }

        // 5. Merge read books and lookups (respecting lookup_removed tombstones).
        if ReadBookSync::merge(&mut self.read_books, &incoming.read_books) {
            changed = true;
        }
        let lookup_is_removed = |l: &LookupSync, removed: &BTreeMap<String, u64>| -> bool {
            let k = l.key();
            removed
                .get(&k)
                .copied()
                .is_some_and(|rem_ms| rem_ms > 0 && rem_ms >= l.last.saturating_mul(1000))
        };
        if !self.lookup_removed.is_empty() {
            let before = self.lookups.len();
            self.lookups
                .retain(|l| !lookup_is_removed(l, &self.lookup_removed));
            if self.lookups.len() != before {
                changed = true;
            }
        }
        let surviving_incoming: Vec<LookupSync> = incoming
            .lookups
            .iter()
            .filter(|l| !lookup_is_removed(l, &self.lookup_removed))
            .cloned()
            .collect();
        if merge_lookups(&mut self.lookups, &surviving_incoming) > 0 {
            changed = true;
        }
        changed
    }
}

/// Canonical keys tracked for LWW scalar settings sync across desktop and Android.
pub const SYNC_SETTING_KEYS: [&str; 22] = [
    "direction",
    "typography",
    "theme",
    "dict_order",
    "dict_enabled",
    "tracker",
    "skip_hapax",
    "lastingtales",
    "studied_languages",
    "layout:desktop",
    "layout:mobile",
    "layout:ereader",
    "reading_plan",
    "anki_config",
    "popup_settings",
    "reader_prefs",
    "reading_speeds",
    "mascot_sound",
    "column_layout",
    "shortcuts",
    "dict_manifest",
    "sync_layout_across_form_factors",
];

/// Pure LWW predicate for scalar settings sync.
/// A remote setting nobody touched (`incoming_ts == 0`) never overwrites the
/// local one. Two devices that both have none would undo each other for ever.
pub fn should_apply_scalar_setting(local_ts: u64, incoming_ts: u64) -> bool {
    incoming_ts > local_ts
}

/// [`should_apply_scalar_setting`] for something of a book that this device may
/// not have at all (`missing`): then one without a time stamp is welcome too.
pub fn should_apply_book_setting(missing: bool, local_ts: u64, incoming_ts: u64) -> bool {
    incoming_ts > local_ts || missing && local_ts == 0
}

/// Canonical `SettingsSyncTimestamps` keys for every LWW scalar setting category.
pub const SYNC_KEY_STUDIED_LANGUAGES: &str = "studied_languages";
pub const SYNC_KEY_READING_PLAN: &str = "reading_plan";
pub const SYNC_KEY_THEME: &str = "theme";
pub const SYNC_KEY_DIRECTION: &str = "direction";
pub const SYNC_KEY_TYPOGRAPHY: &str = "typography";
pub const SYNC_KEY_LAYOUT_DESKTOP: &str = "layout:desktop";
pub const SYNC_KEY_LAYOUT_MOBILE: &str = "layout:mobile";
pub const SYNC_KEY_LAYOUT_EREADER: &str = "layout:ereader";
pub const SYNC_KEY_READER_PREFS: &str = "reader_prefs";
pub const SYNC_KEY_DICT_ENABLED: &str = "dict_enabled";
pub const SYNC_KEY_DICT_ORDER: &str = "dict_order";
pub const SYNC_KEY_LASTINGTALES: &str = "lastingtales";
pub const SYNC_KEY_TRACKER: &str = "tracker";
pub const SYNC_KEY_SKIP_HAPAX: &str = "skip_hapax";
pub const SYNC_KEY_ANKI_CONFIG: &str = "anki_config";
pub const SYNC_KEY_POPUP_SETTINGS: &str = "popup_settings";
pub const SYNC_KEY_READING_SPEEDS: &str = "reading_speeds";
pub const SYNC_KEY_MASCOT_SOUND: &str = "mascot_sound";
pub const SYNC_KEY_COLUMN_LAYOUT: &str = "column_layout";
pub const SYNC_KEY_SHORTCUTS: &str = "shortcuts";
pub const SYNC_KEY_DICT_MANIFEST: &str = "dict_manifest";
pub const SYNC_KEY_TTS_PREFS: &str = "tts_prefs";
pub const SYNC_KEY_APP_APPEARANCE: &str = "app_appearance";

/// Per-category Unix millisecond timestamps for LWW scalar settings sync.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SettingsSyncTimestamps {
    pub updated_at: BTreeMap<String, u64>,
}

impl SettingsSyncTimestamps {
    pub fn get(&self, key: &str) -> u64 {
        self.updated_at.get(key).copied().unwrap_or(0)
    }

    pub fn touch_at(&mut self, key: &str, now_ms: u64) {
        let entry = self.updated_at.entry(key.to_owned()).or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    pub fn adopt(&mut self, key: &str, ts: u64) {
        if ts == 0 {
            return;
        }
        let entry = self.updated_at.entry(key.to_owned()).or_insert(0);
        if ts > *entry {
            *entry = ts;
        }
    }

    pub fn should_apply(&self, key: &str, incoming_ts: u64) -> bool {
        should_apply_scalar_setting(self.get(key), incoming_ts)
    }
}

/// Truncate `text` to at most `max_bytes` UTF-8 bytes without splitting a code point.
pub fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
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

/// Stable <=64-char content fingerprint for a saved item so deleting a
/// content-matched item with a different ID on one device still deletes it on peers.
pub fn saved_item_fingerprint(item: &SavedItem) -> String {
    let passage = item.passage.as_deref().unwrap_or("").trim();
    let digest = Sha256::digest(passage.as_bytes());
    let hex16 = &crate::pake::hex_encode(&digest)[..16];
    format!("fp:{}:{}:{}:{hex16}", item.spine, item.start, item.end)
}

/// Offset-independent passage fingerprint for Desktop/Android saved passages
/// where a legacy Desktop passage may have `start == 0 && end == 0`.
pub fn saved_item_passage_fingerprint(item: &SavedItem) -> Option<String> {
    let passage = item.passage.as_deref()?.trim();
    if passage.is_empty() {
        return None;
    }
    let digest = Sha256::digest(passage.as_bytes());
    let hex16 = &crate::pake::hex_encode(&digest)[..16];
    Some(format!("fpp:{}:{hex16}", item.spine))
}

fn saved_item_matches_deleted(item: &SavedItem, del_map: &BTreeMap<String, u64>) -> bool {
    let check = |key: &str| {
        del_map
            .get(key)
            .copied()
            .is_some_and(|del_ts| del_ts > 0 && del_ts >= item.updated_at)
    };
    if check(&item.id) || check(&saved_item_fingerprint(item)) {
        return true;
    }
    if let Some(fpp) = saved_item_passage_fingerprint(item)
        && check(&fpp)
    {
        return true;
    }
    false
}

fn saved_items_same_content(a: &SavedItem, b: &SavedItem) -> bool {
    if a.id == b.id {
        return true;
    }
    if a.spine != b.spine {
        return false;
    }
    let pa = a
        .passage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let pb = b
        .passage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if a.start == b.start && a.end == b.end && pa == pb {
        return true;
    }
    // Legacy Desktop passages had `start == 0 && end == 0`; deduplicate against
    // real-offset passages with the exact same chapter and trimmed passage text.
    if pa.is_some() && pa == pb && ((a.start == 0 && a.end == 0) || (b.start == 0 && b.end == 0)) {
        return true;
    }
    false
}

/// Merge `incoming` saved items into `existing` idempotently (matching by `id`
/// or identical content/passage), applying LWW deletion tombstones (by `id` or
/// content fingerprint) and note-edit timestamps. Returns whether `existing` changed.
pub fn merge_saved_items(
    existing: &mut Vec<SavedItem>,
    incoming: &[SavedItem],
    deleted: Option<&BTreeMap<String, u64>>,
) -> bool {
    let mut changed = false;
    if let Some(del_map) = deleted
        && !del_map.is_empty()
    {
        let before = existing.len();
        existing.retain(|cur| !saved_item_matches_deleted(cur, del_map));
        if existing.len() != before {
            changed = true;
        }
    }
    for item in incoming {
        if let Some(del_map) = deleted
            && saved_item_matches_deleted(item, del_map)
        {
            continue;
        }
        if let Some(prev) = existing
            .iter_mut()
            .find(|cur| saved_items_same_content(cur, item))
        {
            // Prefer real non-zero offsets if one side had legacy Desktop (0, 0).
            if prev.start == 0 && prev.end == 0 && (item.start > 0 || item.end > 0) {
                prev.start = item.start;
                prev.end = item.end;
                changed = true;
            }
            // Deterministically canonicalize divergent IDs for content-matched items
            // so future deletes converge on the same ID across devices.
            if prev.id != item.id && !item.id.is_empty() && item.id < prev.id {
                prev.id = item.id.clone();
                changed = true;
            }
            if item.updated_at > prev.updated_at {
                if prev.note != item.note || prev.updated_at != item.updated_at {
                    prev.note = item.note.clone();
                    prev.updated_at = item.updated_at;
                    changed = true;
                }
            } else if item.updated_at == 0
                && prev.updated_at == 0
                && prev.note.trim().is_empty()
                && !item.note.trim().is_empty()
            {
                prev.note = item.note.clone();
                changed = true;
            }
        } else {
            existing.push(item.clone());
            changed = true;
        }
    }
    changed
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncSession {
    pub id: String,
    pub book_id: String,
    pub book_title: String,
    #[serde(default)]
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
    /// Book progress in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`) at session start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_progress_bps: Option<u16>,
    /// Book progress in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`) at session end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_progress_bps: Option<u16>,
}

fn default_session_summary_popup() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TrackerSyncSettings {
    pub daily_goal_minutes: u32,
    pub daily_goal_chars: u32,
    pub idle_minutes: u32,
    pub day_start_hour: u8,
    pub auto_start: bool,
    pub goal_listening: bool,
    pub speed_audio: bool,
    #[serde(default = "default_session_summary_popup")]
    pub session_summary_popup: bool,
}

impl Default for TrackerSyncSettings {
    fn default() -> Self {
        Self {
            daily_goal_minutes: 0,
            daily_goal_chars: 0,
            idle_minutes: 0,
            day_start_hour: 0,
            auto_start: false,
            goal_listening: false,
            speed_audio: false,
            session_summary_popup: true,
        }
    }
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
    /// Stable cross-device UUID so renames update in-place instead of duplicating.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// Unix milliseconds when `name` was last renamed (0 = never renamed).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub renamed_at: u64,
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

/// LWW merge decision for one custom column cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CustomCellAction {
    Keep,
    /// Set cell value (or advance its timestamp when the value is unchanged).
    Set,
    /// Clear cell value with an explicit deletion timestamp.
    Clear,
}

/// Decide how an incoming custom column cell `(inc_has_value, inc_ts)` merges
/// into a local cell `(has_local, same_value, local_ts)`.
pub fn lww_custom_cell(
    has_local: bool,
    same_value: bool,
    local_ts: u64,
    inc_has_value: bool,
    inc_ts: u64,
) -> CustomCellAction {
    if inc_has_value {
        if !has_local {
            if local_ts == 0 || inc_ts > local_ts {
                CustomCellAction::Set
            } else {
                CustomCellAction::Keep
            }
        } else if same_value {
            if inc_ts > local_ts {
                CustomCellAction::Set
            } else {
                CustomCellAction::Keep
            }
        } else if inc_ts > local_ts {
            CustomCellAction::Set
        } else {
            CustomCellAction::Keep
        }
    } else if inc_ts > local_ts {
        CustomCellAction::Clear
    } else {
        CustomCellAction::Keep
    }
}

fn norm_column_kind(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "yesno" | "bool" => "bool",
        "number" => "number",
        "rating" => "rating",
        "date" => "date",
        _ => "text",
    }
}

impl CustomColumnsSync {
    pub fn any(&self) -> bool {
        !self.columns.is_empty()
            || !self.values.is_empty()
            || !self.updated.is_empty()
            || !self.deleted_columns.is_empty()
    }

    /// Merge `incoming` custom columns, cell values, clear timestamps, and
    /// deleted-column tombstones into `self`. Returns `true` if `self` changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;

        let col_is_deleted = |col: &CustomColumnDefSync, del: &BTreeMap<String, u64>| -> bool {
            let eff_ts = col.created_at.max(col.renamed_at);
            if !col.uid.is_empty()
                && del
                    .get(&col.uid)
                    .copied()
                    .is_some_and(|del_ts| del_ts > col.created_at)
            {
                return true;
            }
            let key = canonical_column_key(&col.kind, &col.name);
            del.get(&key).copied().is_some_and(|del_ts| del_ts > eff_ts)
        };

        // 1. Merge deleted-column tombstones (LWW max).
        for (key, &del_ts) in &incoming.deleted_columns {
            if key.trim().is_empty() || del_ts == 0 {
                continue;
            }
            let entry = self.deleted_columns.entry(key.clone()).or_insert(0);
            if del_ts > *entry {
                *entry = del_ts;
                changed = true;
            }
        }

        // 2. Map, rename, or create incoming columns BEFORE pruning by old name,
        //    so a UID-matched rename updates `existing.name` and survives old-name tombstones.
        let mut id_map: BTreeMap<String, String> = BTreeMap::new();
        for inc in incoming.columns.iter().take(MAX_CUSTOM_COLUMNS) {
            let clean_name = inc.name.trim();
            if clean_name.is_empty() {
                continue;
            }
            let norm_kind = norm_column_kind(&inc.kind);
            let key = canonical_column_key(norm_kind, clean_name);
            let inc_norm = CustomColumnDefSync {
                id: inc.id.clone(),
                name: clean_name.to_owned(),
                kind: norm_kind.to_owned(),
                created_at: inc.created_at,
                uid: inc.uid.clone(),
                renamed_at: inc.renamed_at,
            };
            if col_is_deleted(&inc_norm, &self.deleted_columns) {
                continue;
            }
            let matched = if !inc.uid.is_empty() {
                self.columns.iter_mut().find(|c| {
                    !c.uid.is_empty() && c.uid == inc.uid && norm_column_kind(&c.kind) == norm_kind
                })
            } else {
                None
            };
            let matched = match matched {
                Some(c) => Some(c),
                None => self
                    .columns
                    .iter_mut()
                    .find(|c| canonical_column_key(&c.kind, &c.name) == key),
            };
            if let Some(existing) = matched {
                if inc.created_at > existing.created_at {
                    existing.created_at = inc.created_at;
                    changed = true;
                }
                let adopt_uid = !inc.uid.is_empty()
                    && (existing.uid.is_empty()
                        || (inc.uid < existing.uid
                            && canonical_column_key(&existing.kind, &existing.name) == key));
                if adopt_uid {
                    existing.uid = inc.uid.clone();
                    changed = true;
                }
                if inc.renamed_at > existing.renamed_at {
                    if existing.name != clean_name {
                        existing.name = clean_name.to_owned();
                    }
                    existing.renamed_at = inc.renamed_at;
                    changed = true;
                }
                id_map.insert(inc.id.clone(), existing.id.clone());
            } else if self.columns.len() < MAX_CUSTOM_COLUMNS {
                let new_id =
                    if !inc.id.trim().is_empty() && self.columns.iter().all(|c| c.id != inc.id) {
                        inc.id.clone()
                    } else {
                        let mut n = self.columns.len() + 1;
                        loop {
                            let candidate = format!("col-{n}");
                            if self.columns.iter().all(|c| c.id != candidate) {
                                break candidate;
                            }
                            n += 1;
                        }
                    };
                self.columns.push(CustomColumnDefSync {
                    id: new_id.clone(),
                    name: clean_name.to_owned(),
                    kind: norm_kind.to_owned(),
                    created_at: inc.created_at,
                    uid: inc.uid.clone(),
                    renamed_at: inc.renamed_at,
                });
                id_map.insert(inc.id.clone(), new_id);
                changed = true;
            }
        }

        // 2b. Prune local columns superseded by tombstones (after UID renames have been applied).
        let removed_ids: BTreeSet<String> = self
            .columns
            .iter()
            .filter(|col| col_is_deleted(col, &self.deleted_columns))
            .map(|col| col.id.clone())
            .collect();
        if !removed_ids.is_empty() {
            self.columns.retain(|c| !removed_ids.contains(&c.id));
            for row in self.values.values_mut() {
                row.retain(|cid, _| !removed_ids.contains(cid));
            }
            for row in self.updated.values_mut() {
                row.retain(|cid, _| !removed_ids.contains(cid));
            }
            self.values.retain(|_, row| !row.is_empty());
            self.updated.retain(|_, row| !row.is_empty());
            id_map.retain(|_, local_id| !removed_ids.contains(local_id));
            changed = true;
        }

        // 3. Merge cell values and explicit clear timestamps.
        let mut all_books: BTreeSet<&str> = BTreeSet::new();
        for bid in incoming.values.keys() {
            all_books.insert(bid.as_str());
        }
        for bid in incoming.updated.keys() {
            all_books.insert(bid.as_str());
        }
        for book_id in all_books {
            if !is_book_id(book_id) {
                continue;
            }
            let inc_val_row = incoming.values.get(book_id);
            let inc_ts_row = incoming.updated.get(book_id);
            let mut raw_col_ids: BTreeSet<&str> = BTreeSet::new();
            if let Some(m) = inc_val_row {
                for k in m.keys() {
                    raw_col_ids.insert(k.as_str());
                }
            }
            if let Some(m) = inc_ts_row {
                for k in m.keys() {
                    raw_col_ids.insert(k.as_str());
                }
            }
            for raw_col_id in raw_col_ids {
                let Some(local_col_id) = id_map.get(raw_col_id) else {
                    continue;
                };
                let inc_ts = inc_ts_row
                    .and_then(|m| m.get(raw_col_id))
                    .copied()
                    .unwrap_or(0);
                let clean = inc_val_row
                    .and_then(|m| m.get(raw_col_id))
                    .map(|s| s.trim())
                    .unwrap_or("");
                let local_val = self
                    .values
                    .get(book_id)
                    .and_then(|m| m.get(local_col_id))
                    .map(String::as_str);
                let local_ts = self
                    .updated
                    .get(book_id)
                    .and_then(|m| m.get(local_col_id))
                    .copied()
                    .unwrap_or(0);
                match lww_custom_cell(
                    local_val.is_some(),
                    local_val == Some(clean),
                    local_ts,
                    !clean.is_empty(),
                    inc_ts,
                ) {
                    CustomCellAction::Keep => {}
                    CustomCellAction::Set => {
                        self.values
                            .entry(book_id.to_owned())
                            .or_default()
                            .insert(local_col_id.clone(), clean.to_owned());
                        if inc_ts > 0 {
                            self.updated
                                .entry(book_id.to_owned())
                                .or_default()
                                .insert(local_col_id.clone(), inc_ts);
                        }
                        changed = true;
                    }
                    CustomCellAction::Clear => {
                        if let Some(row) = self.values.get_mut(book_id) {
                            row.remove(local_col_id);
                            if row.is_empty() {
                                self.values.remove(book_id);
                            }
                        }
                        self.updated
                            .entry(book_id.to_owned())
                            .or_default()
                            .insert(local_col_id.clone(), inc_ts);
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

/// Records that a book's SHA-256 changed (rebuilt/replaced/catalogue-merged)
/// so synced peers migrate stats, places, bookmarks, columns, and links from
/// `old_id` to `new_id` instead of duplicating the book or double-counting sessions.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct RekeyTombstone {
    pub new_id: String,
    pub at: u64,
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
    /// Book SHA-256 id -> (saved item id or content fingerprint -> Unix ms when deleted).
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
    /// Individual reading session id -> Unix ms when discarded by the user.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_sessions: BTreeMap<String, u64>,
    /// Book SHA-256 id -> (canonical audio rel_path or `"*"` for all -> Unix ms when cleared).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_audio: BTreeMap<String, BTreeMap<String, u64>>,
    /// Old book SHA-256 id -> canonical replacement book SHA-256 id + Unix ms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rekeyed_books: BTreeMap<String, RekeyTombstone>,
    /// Asset kind (`"font"`, `"vn_bg"`, `"goal_sound"`, `"dict"`) -> (filename/slug -> Unix ms deleted).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_assets: BTreeMap<String, BTreeMap<String, u64>>,
}

pub fn is_valid_asset_tombstone_kind(kind: &str) -> bool {
    matches!(kind, "font" | "vn_bg" | "goal_sound" | "dict")
}

pub fn is_valid_asset_tombstone_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.chars().any(char::is_control)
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
            && self.deleted_sessions.is_empty()
            && self.deleted_audio.is_empty()
            && self.rekeyed_books.is_empty()
            && self.deleted_assets.is_empty()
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
        for (session_id, &ts) in &other.deleted_sessions {
            if session_id.trim().is_empty()
                || session_id.len() > 64
                || session_id.chars().any(char::is_control)
                || ts == 0
            {
                continue;
            }
            let entry = self.deleted_sessions.entry(session_id.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        for (book_id, files) in &other.deleted_audio {
            if !is_book_id(book_id) {
                continue;
            }
            let target = self.deleted_audio.entry(book_id.clone()).or_default();
            for (rel, &ts) in files {
                if (rel != "*" && !is_valid_audio_rel_path(rel)) || ts == 0 {
                    continue;
                }
                let entry = target.entry(rel.clone()).or_insert(0);
                if ts > *entry {
                    *entry = ts;
                    changed = true;
                }
            }
            if target.is_empty() {
                self.deleted_audio.remove(book_id);
            }
        }
        for (old_id, rekey) in &other.rekeyed_books {
            if !is_book_id(old_id)
                || !is_book_id(&rekey.new_id)
                || old_id == &rekey.new_id
                || rekey.at == 0
            {
                continue;
            }
            match self.rekeyed_books.get_mut(old_id) {
                Some(cur) if rekey.at > cur.at => {
                    *cur = rekey.clone();
                    changed = true;
                }
                None => {
                    self.rekeyed_books.insert(old_id.clone(), rekey.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        for (kind, names) in &other.deleted_assets {
            if !is_valid_asset_tombstone_kind(kind) {
                continue;
            }
            let target = self.deleted_assets.entry(kind.clone()).or_default();
            for (name, &ts) in names {
                if !is_valid_asset_tombstone_name(name) || ts == 0 {
                    continue;
                }
                let entry = target.entry(name.clone()).or_insert(0);
                if ts > *entry {
                    *entry = ts;
                    changed = true;
                }
            }
            if target.is_empty() {
                self.deleted_assets.remove(kind);
            }
        }
        changed
    }

    /// Prune oldest tombstone entries if any map approaches [`MAX_TOMBSTONES`]
    /// so validation can never fail from unbounded tombstone growth.
    pub fn prune_to_limit(&mut self) {
        fn trim_u64_map(map: &mut BTreeMap<String, u64>, limit: usize) {
            if map.len() <= limit {
                return;
            }
            let mut entries: Vec<(u64, String)> =
                map.iter().map(|(k, &v)| (v, k.clone())).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let drop_n = map.len() - limit;
            for (_, k) in entries.into_iter().take(drop_n) {
                map.remove(&k);
            }
        }
        fn trim_nested_map(
            map: &mut BTreeMap<String, BTreeMap<String, u64>>,
            outer_limit: usize,
            inner_limit: usize,
        ) {
            for inner in map.values_mut() {
                trim_u64_map(inner, inner_limit);
            }
            map.retain(|_, inner| !inner.is_empty());
            if map.len() <= outer_limit {
                return;
            }
            let mut entries: Vec<(u64, String)> = map
                .iter()
                .map(|(k, inner)| (inner.values().copied().max().unwrap_or(0), k.clone()))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let drop_n = map.len() - outer_limit;
            for (_, k) in entries.into_iter().take(drop_n) {
                map.remove(&k);
            }
        }
        trim_u64_map(&mut self.deleted_books, MAX_TOMBSTONES);
        trim_u64_map(&mut self.book_resets, MAX_TOMBSTONES);
        trim_u64_map(&mut self.deleted_voices, MAX_TOMBSTONES);
        trim_u64_map(&mut self.unmarked_read, MAX_TOMBSTONES);
        trim_u64_map(&mut self.deleted_sessions, MAX_TOMBSTONES);
        trim_nested_map(
            &mut self.deleted_saved_items,
            MAX_TOMBSTONES,
            MAX_SAVED_ITEMS_PER_BOOK,
        );
        trim_nested_map(
            &mut self.deleted_audio,
            MAX_TOMBSTONES,
            MAX_AUDIO_FILES_PER_BOOK,
        );
        if self.rekeyed_books.len() > MAX_TOMBSTONES {
            let mut entries: Vec<(u64, String)> = self
                .rekeyed_books
                .iter()
                .map(|(k, v)| (v.at, k.clone()))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let drop_n = self.rekeyed_books.len() - MAX_TOMBSTONES;
            for (_, k) in entries.into_iter().take(drop_n) {
                self.rekeyed_books.remove(&k);
            }
        }
        trim_nested_map(&mut self.deleted_assets, 8, MAX_TOMBSTONES);
    }

    /// Follow any `rekeyed_books` chain (with cycle protection) to find the
    /// canonical target book ID for `book_id`, if it was rekeyed.
    pub fn resolve_rekey_target<'a>(&'a self, book_id: &'a str) -> Option<&'a str> {
        let mut cur = book_id;
        let mut hops = 0usize;
        while let Some(rk) = self.rekeyed_books.get(cur) {
            if rk.new_id == cur || hops >= 16 {
                break;
            }
            cur = rk.new_id.as_str();
            hops += 1;
        }
        (cur != book_id).then_some(cur)
    }

    /// Whether a single reading session was explicitly discarded.
    pub fn is_session_deleted(&self, session_id: &str) -> bool {
        self.deleted_sessions
            .get(session_id)
            .copied()
            .is_some_and(|ts| ts > 0)
    }

    /// Whether an audio file for `book_id` was explicitly deleted/cleared at or after `mtime_ms`.
    pub fn is_audio_deleted(&self, book_id: &str, rel_path: &str, mtime_ms: u64) -> bool {
        let Some(files) = self.deleted_audio.get(book_id) else {
            return false;
        };
        let wild = files.get("*").copied().unwrap_or(0);
        let exact = files.get(rel_path).copied().unwrap_or(0);
        let del_ts = wild.max(exact);
        del_ts > 0 && del_ts > mtime_ms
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

/// Persistent cross-device sync tombstones, local-only ignore list, and
/// per-book/per-voice import timestamps shared by desktop and Android.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LocalSyncTombstones {
    /// Synced LWW tombstones shared over LAN & Dropbox.
    pub synced: SyncTombstones,
    /// Book IDs removed "from this device only" (never auto-re-downloaded, never synced).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ignored_books: BTreeSet<String>,
    /// Book SHA-256 id -> Unix ms when imported/re-imported (or synced peer's `added_at`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_added_at: BTreeMap<String, u64>,
    /// Custom voice 32-hex id -> Unix ms when saved/imported (or synced peer's `added_at`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub voice_added_at: BTreeMap<String, u64>,
    /// `<kind>/<name in lower case>` of a font, background, goal sound or
    /// dictionary -> Unix ms when added (see [`crate::sync_assets`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asset_added_at: BTreeMap<String, u64>,
    /// The same keys, for files removed "from this device only".
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ignored_assets: BTreeSet<String>,
}

impl LocalSyncTombstones {
    pub fn added_at(&self, book_id: &str) -> u64 {
        self.book_added_at.get(book_id).copied().unwrap_or(0)
    }

    pub fn voice_added_at(&self, voice_id: &str) -> u64 {
        self.voice_added_at.get(voice_id).copied().unwrap_or(0)
    }

    /// Record a user-initiated custom voice save or `.voice` import (supersedes any older deletion).
    pub fn record_voice_added_manual(&mut self, voice_id: &str, now_ms: u64) {
        if !is_voice_id(voice_id) {
            return;
        }
        let prev_del = self
            .synced
            .deleted_voices
            .get(voice_id)
            .copied()
            .unwrap_or(0);
        let eff = now_ms.max(prev_del.saturating_add(1));
        let entry = self.voice_added_at.entry(voice_id.to_owned()).or_insert(0);
        *entry = (*entry).max(eff);
    }

    /// Record a custom voice restored from cloud sync while preserving the peer's `added_at`.
    pub fn record_voice_synced_import(&mut self, voice_id: &str, peer_added_at: u64) {
        if !is_voice_id(voice_id) || peer_added_at == 0 {
            return;
        }
        let entry = self.voice_added_at.entry(voice_id.to_owned()).or_insert(0);
        *entry = (*entry).max(peer_added_at);
    }

    /// Record deletion of a custom voice across synced devices.
    pub fn record_voice_deleted(&mut self, voice_id: &str, now_ms: u64) {
        if !is_voice_id(voice_id) || now_ms == 0 {
            return;
        }
        let prev_added = self.voice_added_at.remove(voice_id).unwrap_or(0);
        let eff = now_ms.max(prev_added.saturating_add(1));
        let entry = self
            .synced
            .deleted_voices
            .entry(voice_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(eff);
    }

    pub fn is_voice_download_suppressed(&self, voice_id: &str, remote_added_at: u64) -> bool {
        self.synced.is_voice_deleted(voice_id, remote_added_at)
    }

    pub fn should_delete_local_voice(&self, voice_id: &str) -> bool {
        self.synced
            .is_voice_deleted(voice_id, self.voice_added_at(voice_id))
    }

    /// Record a user-initiated "Delete on all devices".
    pub fn record_book_deleted_all(&mut self, book_id: &str, now_ms: u64) {
        if !is_book_id(book_id) || now_ms == 0 {
            return;
        }
        let prev_added = self.book_added_at.remove(book_id).unwrap_or(0);
        let eff = now_ms.max(prev_added.saturating_add(1));
        let entry = self
            .synced
            .deleted_books
            .entry(book_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(eff);
        self.ignored_books.remove(book_id);
    }

    /// Record a user-initiated "Remove from this device only".
    pub fn record_book_deleted_local(&mut self, book_id: &str) {
        if !is_book_id(book_id) {
            return;
        }
        self.ignored_books.insert(book_id.to_owned());
    }

    /// Record a user-initiated import or manual cloud download (clears local ignore
    /// and supersedes any older deletion tombstone for this SHA-256).
    pub fn record_book_added_manual(&mut self, book_id: &str, now_ms: u64) {
        if !is_book_id(book_id) {
            return;
        }
        self.ignored_books.remove(book_id);
        let prev_del = self.synced.deleted_books.get(book_id).copied().unwrap_or(0);
        let effective_ts = now_ms.max(prev_del.saturating_add(1));
        let entry = self.book_added_at.entry(book_id.to_owned()).or_insert(0);
        *entry = (*entry).max(effective_ts);
    }

    /// Record a sync-imported book while preserving the peer's original `added_at`
    /// timestamp (so an offline deletion tombstone from a third device can still win).
    pub fn record_book_synced_import(&mut self, book_id: &str, peer_added_at: u64) {
        if !is_book_id(book_id) {
            return;
        }
        self.ignored_books.remove(book_id);
        if peer_added_at > 0 {
            let entry = self.book_added_at.entry(book_id.to_owned()).or_insert(0);
            *entry = (*entry).max(peer_added_at);
        }
    }

    /// Record a user-initiated "Reset reading data" for one book.
    pub fn record_book_reset(&mut self, book_id: &str, now_ms: u64) {
        if !is_book_id(book_id) || now_ms == 0 {
            return;
        }
        let entry = self
            .synced
            .book_resets
            .entry(book_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Record a user-initiated "Reset all reading stats".
    pub fn record_stats_reset(&mut self, now_ms: u64) {
        self.synced.stats_reset_at = self.synced.stats_reset_at.max(now_ms);
    }

    /// Record deletion of a bookmark/highlight/saved passage by id and optional content fingerprint.
    pub fn record_saved_item_deleted(&mut self, book_id: &str, item_id: &str, now_ms: u64) {
        if !is_book_id(book_id) || item_id.trim().is_empty() || item_id.len() > 64 || now_ms == 0 {
            return;
        }
        let map = self
            .synced
            .deleted_saved_items
            .entry(book_id.to_owned())
            .or_default();
        let entry = map.entry(item_id.to_owned()).or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Record deletion of a saved item along with its content fingerprint(s) so
    /// content-matched items with divergent IDs on peers are also deleted.
    pub fn record_saved_item_deleted_item(&mut self, book_id: &str, item: &SavedItem, now_ms: u64) {
        self.record_saved_item_deleted(book_id, &item.id, now_ms);
        self.record_saved_item_deleted(book_id, &saved_item_fingerprint(item), now_ms);
        if let Some(fpp) = saved_item_passage_fingerprint(item) {
            self.record_saved_item_deleted(book_id, &fpp, now_ms);
        }
    }

    /// Record deletion of a single reading session across synced devices.
    pub fn record_session_deleted(&mut self, session_id: &str, now_ms: u64) {
        if session_id.trim().is_empty()
            || session_id.len() > 64
            || session_id.chars().any(char::is_control)
            || now_ms == 0
        {
            return;
        }
        let entry = self
            .synced
            .deleted_sessions
            .entry(session_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Record deletion/clearing of a book's audio file (`rel_path` or `"*"` for all).
    pub fn record_audio_deleted(&mut self, book_id: &str, rel_path: &str, now_ms: u64) {
        if !is_book_id(book_id)
            || (rel_path != "*" && !is_valid_audio_rel_path(rel_path))
            || now_ms == 0
        {
            return;
        }
        let map = self
            .synced
            .deleted_audio
            .entry(book_id.to_owned())
            .or_default();
        let entry = map.entry(rel_path.to_owned()).or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Record deletion of a synced binary asset (`font`, `vn_bg`, `goal_sound`, `dict`).
    pub fn record_asset_deleted(&mut self, kind: &str, name: &str, now_ms: u64) {
        if !is_valid_asset_tombstone_kind(kind)
            || !is_valid_asset_tombstone_name(name)
            || now_ms == 0
        {
            return;
        }
        let map = self
            .synced
            .deleted_assets
            .entry(kind.to_owned())
            .or_default();
        let entry = map.entry(name.to_owned()).or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Record that `old_id` was replaced/rekeyed into `new_id` (and mark `old_id` deleted).
    pub fn record_book_rekeyed(&mut self, old_id: &str, new_id: &str, now_ms: u64) {
        if !is_book_id(old_id) || !is_book_id(new_id) || old_id == new_id || now_ms == 0 {
            return;
        }
        self.record_book_deleted_all(old_id, now_ms);
        self.record_book_added_manual(new_id, now_ms);
        match self.synced.rekeyed_books.get_mut(old_id) {
            Some(cur) if now_ms > cur.at => {
                cur.new_id = new_id.to_owned();
                cur.at = now_ms;
            }
            None => {
                self.synced.rekeyed_books.insert(
                    old_id.to_owned(),
                    RekeyTombstone {
                        new_id: new_id.to_owned(),
                        at: now_ms,
                    },
                );
            }
            _ => {}
        }
    }

    /// Record a book's read mark taken away, so a synced device that still has the
    /// mark can't bring it back (in Library or not).
    pub fn record_read_unmarked(&mut self, book_id: &str, now_ms: u64) {
        if !is_book_id(book_id) || now_ms == 0 {
            return;
        }
        let entry = self
            .synced
            .unmarked_read
            .entry(book_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Whether auto-sync should skip downloading `book_id` with the given remote `added_at`.
    pub fn is_auto_download_suppressed(&self, book_id: &str, remote_added_at: u64) -> bool {
        self.ignored_books.contains(book_id)
            || self.synced.is_book_deleted(book_id, remote_added_at)
    }

    /// Whether an existing local book should be removed due to a newer global deletion tombstone.
    pub fn should_delete_local_book(&self, book_id: &str) -> bool {
        self.synced.is_book_deleted(book_id, self.added_at(book_id))
    }

    /// Take over what a finished sync learned, into the state on disk, which
    /// may have changed meanwhile.
    pub fn absorb(&mut self, synced: &Self) {
        fn newest(ours: &mut BTreeMap<String, u64>, theirs: &BTreeMap<String, u64>) {
            for (k, &at) in theirs {
                let e = ours.entry(k.clone()).or_insert(0);
                *e = (*e).max(at);
            }
        }
        self.synced.merge(&synced.synced);
        newest(&mut self.book_added_at, &synced.book_added_at);
        newest(&mut self.voice_added_at, &synced.voice_added_at);
        newest(&mut self.asset_added_at, &synced.asset_added_at);
    }

    /// Merge incoming synced tombstones. Returns `true` if our stored tombstones changed.
    pub fn merge_remote(&mut self, incoming: &SyncTombstones) -> bool {
        self.synced.merge(incoming)
    }
}

pub fn validate_tombstones(t: &SyncTombstones) -> Result<(), &'static str> {
    if t.deleted_books.len() > MAX_TOMBSTONES
        || t.book_resets.len() > MAX_TOMBSTONES
        || t.deleted_saved_items.len() > MAX_TOMBSTONES
        || t.deleted_voices.len() > MAX_TOMBSTONES
        || t.unmarked_read.len() > MAX_TOMBSTONES
        || t.deleted_sessions.len() > MAX_TOMBSTONES
        || t.deleted_audio.len() > MAX_TOMBSTONES
        || t.rekeyed_books.len() > MAX_TOMBSTONES
    {
        return Err("Too many sync tombstones in this transfer.");
    }
    if t.deleted_books.keys().any(|id| !is_book_id(id))
        || t.book_resets.keys().any(|id| !is_book_id(id))
        || t.deleted_voices.keys().any(|id| !is_voice_id(id))
        || t.unmarked_read.keys().any(|id| !is_book_id(id))
        || t.rekeyed_books.iter().any(|(old_id, rk)| {
            !is_book_id(old_id) || !is_book_id(&rk.new_id) || old_id == &rk.new_id
        })
    {
        return Err("The peer sent an invalid book tombstone.");
    }
    if t.deleted_sessions
        .keys()
        .any(|id| id.trim().is_empty() || id.len() > 64 || id.chars().any(char::is_control))
    {
        return Err("The peer sent an invalid session tombstone.");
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
    for (book_id, files) in &t.deleted_audio {
        if !is_book_id(book_id)
            || files.len() > MAX_AUDIO_FILES_PER_BOOK
            || files
                .keys()
                .any(|rel| rel != "*" && !is_valid_audio_rel_path(rel))
        {
            return Err("The peer sent an invalid audio tombstone.");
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

    /// Merge `incoming` LastingTales links, unlink tombstones, and sync settings
    /// into `self` (LWW by `updated_at`, preserving the higher
    /// `last_posted_progress` on identical journeys). Returns `true` if anything
    /// changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &del_ts) in &incoming.removed {
            if !is_book_id(book_id) {
                continue;
            }
            let prev_del = self.removed.get(book_id).copied().unwrap_or(0);
            if del_ts > prev_del {
                self.removed.insert(book_id.clone(), del_ts);
                changed = true;
            }
            if let Some(local) = self.links.get(book_id)
                && local.updated_at < del_ts
            {
                self.links.remove(book_id);
                changed = true;
            }
        }
        for (book_id, inc) in &incoming.links {
            if !is_book_id(book_id) {
                continue;
            }
            if let Some(&del_ts) = self.removed.get(book_id)
                && del_ts > inc.updated_at
            {
                continue;
            }
            match self.links.get_mut(book_id) {
                None => {
                    self.removed.remove(book_id);
                    self.links.insert(book_id.clone(), inc.clone());
                    changed = true;
                }
                Some(local) => {
                    let same_journey =
                        local.journey_id.is_some() && local.journey_id == inc.journey_id;
                    let max_progress = match (local.last_posted_progress, inc.last_posted_progress)
                    {
                        (Some(a), Some(b)) if same_journey => Some(a.max(b)),
                        (Some(a), None) if same_journey => Some(a),
                        (None, Some(b)) => Some(b),
                        (_, b) => b,
                    };
                    let adopt_incoming = inc.updated_at > local.updated_at
                        || (inc.updated_at == local.updated_at
                            && local.journey_id.is_none()
                            && inc.journey_id.is_some());
                    if adopt_incoming {
                        let mut next = inc.clone();
                        if same_journey {
                            next.last_posted_progress = max_progress;
                        }
                        if *local != next {
                            *local = next;
                            changed = true;
                        }
                    } else if same_journey && local.last_posted_progress != max_progress {
                        local.last_posted_progress = max_progress;
                        changed = true;
                    }
                }
            }
        }
        if incoming.settings_updated_at > self.settings_updated_at {
            if incoming.post_mode.is_some() && incoming.post_mode != self.post_mode {
                self.post_mode = incoming.post_mode.clone();
                changed = true;
            }
            if incoming.fetch_journeys_on_start.is_some()
                && incoming.fetch_journeys_on_start != self.fetch_journeys_on_start
            {
                self.fetch_journeys_on_start = incoming.fetch_journeys_on_start;
                changed = true;
            }
            self.settings_updated_at = incoming.settings_updated_at;
        } else {
            // Older or untimestamped snapshot: fill missing fields individually
            // without ever overwriting an already-set newer field.
            if self.post_mode.is_none() && incoming.post_mode.is_some() {
                self.post_mode = incoming.post_mode.clone();
                changed = true;
            }
            if self.fetch_journeys_on_start.is_none() && incoming.fetch_journeys_on_start.is_some()
            {
                self.fetch_journeys_on_start = incoming.fetch_journeys_on_start;
                changed = true;
            }
        }
        changed
    }
}

/// Form-factor-scoped reader layout settings (`font_size`, `margins`, `spread`,
/// line/paragraph spacing, continuous scroll) so desktop, mobile, and e-reader
/// devices don't clobber each other's screen-appropriate typography.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct FormFactorLayoutSettings {
    pub font_size: u16,
    pub margins_hundredths: u16,
    pub spread: bool,
    #[serde(default)]
    pub line_spacing_hundredths: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraph_spacing_hundredths: Option<u16>,
    #[serde(default)]
    pub continuous_scroll: bool,
}

/// Timestamped boolean mark for per-book toggles (excluded from Reading Path, hidden from Recent).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BookBoolMark {
    pub value: bool,
    pub at: u64,
}

/// Timestamped manual order rank for Reading Path.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ManualOrderMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    pub at: u64,
}

/// When the order of a language was last set, and from which recently learned
/// words. Zero days: by hand, or cleared.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReinforceMark {
    pub days: u32,
    pub floor: u8,
    pub at: u64,
}

/// Synced Reading Path plan settings, exclusions, and manual book ordering.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReadingPlanSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub objective: String,
    pub fixed_books: u32,
    pub target_pct_tenths: u16,
    pub learn_words: u32,
    pub incidental: bool,
    pub lookahead: u32,
    pub read_percent: u8,
    pub read_min_count: u32,
    pub keep_series: bool,
    pub duchinese_out: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub settings_updated_at: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub excluded: BTreeMap<String, BookBoolMark>,
    /// Language-scoped excluded books (`lang tag` -> `book_id` -> `BookBoolMark`).
    /// Supersedes legacy flat `excluded` so JA/KO/EU exclusions never collide with ZH.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub excluded_by_lang: BTreeMap<String, BTreeMap<String, BookBoolMark>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_order: BTreeMap<String, ManualOrderMark>,
    /// By language tag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reinforce: BTreeMap<String, ReinforceMark>,
}

impl ReadingPlanSync {
    pub fn any(&self) -> bool {
        self.settings_updated_at > 0
            || !self.mode.is_empty()
            || !self.excluded.is_empty()
            || !self.excluded_by_lang.is_empty()
            || !self.manual_order.is_empty()
            || !self.reinforce.is_empty()
    }

    /// The order this device uses for `lang`, set at `mark.at`. Books of the
    /// language that it leaves out lose their place. Later marks stay.
    pub fn set_order(
        &mut self,
        lang: &str,
        order: &[String],
        mark: ReinforceMark,
        lang_of: impl Fn(&str) -> Option<String>,
    ) {
        let at = mark.at;
        for (id, m) in &mut self.manual_order {
            if m.at < at && !order.contains(id) && lang_of(id).as_deref() == Some(lang) {
                *m = ManualOrderMark { rank: None, at }
            }
        }
        for (i, id) in order.iter().filter(|id| is_book_id(id)).enumerate() {
            let m = self.manual_order.entry(id.clone()).or_default();
            if m.at < at {
                *m = ManualOrderMark {
                    rank: Some(i as u32),
                    at,
                }
            }
        }
        let r = self.reinforce.entry(lang.to_owned()).or_default();
        if r.at < at {
            *r = mark
        }
    }

    /// The newest order of `lang`, or `None` if no device ever set one.
    pub fn order(
        &self,
        lang: &str,
        lang_of: impl Fn(&str) -> Option<String>,
    ) -> Option<(Vec<String>, ReinforceMark)> {
        let mine = self
            .manual_order
            .iter()
            .filter(|(id, _)| lang_of(id).as_deref() == Some(lang))
            .collect::<Vec<_>>();
        let at = mine.iter().map(|(_, m)| m.at).max()?;
        let mut v = mine
            .iter()
            .filter_map(|(id, m)| Some((m.rank?, *id)))
            .collect::<Vec<_>>();
        v.sort_unstable();
        let mark = self.reinforce.get(lang).copied().filter(|m| m.at >= at);
        Some((
            v.into_iter().map(|(_, id)| id.clone()).collect(),
            mark.unwrap_or(ReinforceMark {
                at,
                ..Default::default()
            }),
        ))
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (lang, &mark) in &incoming.reinforce {
            if hanstat_reading_core::lang::Lang::from_code(lang).is_some()
                && mark.at > self.reinforce.get(lang).map_or(0, |m| m.at)
            {
                self.reinforce.insert(lang.clone(), mark);
                changed = true
            }
        }
        let should_take = incoming.settings_updated_at > self.settings_updated_at
            || (self.settings_updated_at == 0 && !incoming.mode.is_empty() && self.mode.is_empty());
        if should_take
            && (self.mode != incoming.mode
                || self.objective != incoming.objective
                || self.fixed_books != incoming.fixed_books
                || self.target_pct_tenths != incoming.target_pct_tenths
                || self.learn_words != incoming.learn_words
                || self.incidental != incoming.incidental
                || self.lookahead != incoming.lookahead
                || self.read_percent != incoming.read_percent
                || self.read_min_count != incoming.read_min_count
                || self.keep_series != incoming.keep_series
                || self.duchinese_out != incoming.duchinese_out
                || self.settings_updated_at != incoming.settings_updated_at)
        {
            self.mode = incoming.mode.clone();
            self.objective = incoming.objective.clone();
            self.fixed_books = incoming.fixed_books;
            self.target_pct_tenths = incoming.target_pct_tenths;
            self.learn_words = incoming.learn_words;
            self.incidental = incoming.incidental;
            self.lookahead = incoming.lookahead;
            self.read_percent = incoming.read_percent;
            self.read_min_count = incoming.read_min_count;
            self.keep_series = incoming.keep_series;
            self.duchinese_out = incoming.duchinese_out;
            self.settings_updated_at = incoming.settings_updated_at;
            changed = true;
        }
        for (book_id, &mark) in &incoming.excluded {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.excluded.get_mut(book_id) {
                Some(cur) if mark.at > cur.at => {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.excluded.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        for (lang, books) in &incoming.excluded_by_lang {
            let clean_lang = lang.trim();
            if clean_lang.is_empty() || clean_lang.len() > 16 {
                continue;
            }
            let target = self
                .excluded_by_lang
                .entry(clean_lang.to_owned())
                .or_default();
            for (book_id, &mark) in books {
                if !is_book_id(book_id) || mark.at == 0 {
                    continue;
                }
                match target.get_mut(book_id) {
                    Some(cur) if mark.at > cur.at => {
                        *cur = mark;
                        changed = true;
                    }
                    None => {
                        target.insert(book_id.clone(), mark);
                        changed = true;
                    }
                    _ => {}
                }
            }
            if target.is_empty() {
                self.excluded_by_lang.remove(clean_lang);
            }
        }
        for (book_id, &mark) in &incoming.manual_order {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.manual_order.get_mut(book_id) {
                Some(cur) if mark.at > cur.at => {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.manual_order.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

/// Per-book analysis overrides (excluded chapters/sections, segmenter, language, encoding).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookAnalysisOverrideSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub segmenter: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub encoding: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_sections: Vec<u32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnalysisOverridesSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookAnalysisOverrideSync>,
}

impl AnalysisOverridesSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, ov) in &incoming.books {
            if !is_book_id(book_id) {
                continue;
            }
            match self.books.get_mut(book_id) {
                Some(cur) if ov.updated_at > cur.updated_at => {
                    *cur = ov.clone();
                    changed = true;
                }
                None => {
                    self.books.insert(book_id.clone(), ov.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

/// Per-book hidden-from-recently-read state (LWW).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct HiddenRecentSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookBoolMark>,
}

impl HiddenRecentSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &mark) in &incoming.books {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.books.get_mut(book_id) {
                Some(cur) if mark.at > cur.at => {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.books.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct GoalHistoryEntrySync {
    pub from_day: i32,
    pub minutes: u32,
    pub chars: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookFinishedMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
}

/// Dated daily-goal history and per-book finished timestamps.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct GoalHistorySync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<GoalHistoryEntrySync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_finished: BTreeMap<String, BookFinishedMark>,
}

impl GoalHistorySync {
    pub fn any(&self) -> bool {
        !self.goals.is_empty() || !self.book_finished.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for inc in &incoming.goals {
            if let Some(cur) = self.goals.iter_mut().find(|g| g.from_day == inc.from_day) {
                if inc.updated_at > cur.updated_at
                    || (inc.updated_at == 0
                        && cur.updated_at == 0
                        && (inc.minutes > cur.minutes || inc.chars > cur.chars))
                {
                    *cur = *inc;
                    changed = true;
                }
            } else {
                self.goals.push(*inc);
                changed = true;
            }
        }
        if changed {
            self.goals.sort_by_key(|g| g.from_day);
        }
        for (book_id, &mark) in &incoming.book_finished {
            if !is_book_id(book_id) {
                continue;
            }
            match self.book_finished.get_mut(book_id) {
                Some(cur) if mark.at > cur.at => {
                    *cur = mark;
                    changed = true;
                }
                Some(cur)
                    if mark.at == 0
                        && cur.at == 0
                        && cur.finished_secs.is_none()
                        && mark.finished_secs.is_some() =>
                {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.book_finished.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

/// One user-created custom reader theme.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomThemeSync {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub page: String,
    pub desk: String,
    pub bar: String,
    pub ink: String,
    pub text: String,
    pub subtle: String,
    pub muted: String,
    pub accent: String,
    pub yellow: String,
    pub cyan: String,
    pub red: String,
    pub orange: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomThemesSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<CustomThemeSync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted: BTreeMap<String, u64>,
}

impl CustomThemesSync {
    pub fn any(&self) -> bool {
        !self.themes.is_empty() || !self.deleted.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (id, &ts) in &incoming.deleted {
            if id.trim().is_empty() || ts == 0 {
                continue;
            }
            let e = self.deleted.entry(id.clone()).or_insert(0);
            if ts > *e {
                *e = ts;
                changed = true;
            }
        }
        let before = self.themes.len();
        self.themes.retain(|t| {
            !self
                .deleted
                .get(&t.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= t.updated_at)
        });
        if self.themes.len() != before {
            changed = true;
        }
        for inc in incoming.themes.iter().take(MAX_CUSTOM_THEMES) {
            if inc.id.trim().is_empty() {
                continue;
            }
            if self
                .deleted
                .get(&inc.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= inc.updated_at)
            {
                continue;
            }
            if let Some(cur) = self.themes.iter_mut().find(|t| t.id == inc.id) {
                if inc.updated_at > cur.updated_at && *cur != *inc {
                    *cur = inc.clone();
                    changed = true;
                }
            } else if self.themes.len() < MAX_CUSTOM_THEMES {
                self.themes.push(inc.clone());
                changed = true;
            }
        }
        changed
    }
}

/// Canonical catalogue edition entry (DuChinese / JJWXC / Slow Chinese / Duru)
/// used to deterministically auto-merge independently downloaded editions.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CatalogueEntrySync {
    pub book_id: String,
    pub chapter_count: u32,
    pub has_audio: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub options_json: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DuChinesePrefsSync {
    pub include_audio: bool,
    pub include_english: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CatalogueRegistrySync {
    /// Canonical key (e.g. `"duchinese:1234"`, `"jjwxc:567890"`, `"slowchinese:42"`, `"duru:99"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, CatalogueEntrySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duchinese_prefs: Option<DuChinesePrefsSync>,
}

/// Deterministic winner selection for two editions of the same catalogue work:
/// returns `true` if `incoming` beats `local` (more chapters, tie-break newer
/// `updated_at`, tie-break lexicographically larger `book_id`).
pub fn catalogue_entry_beats(local: &CatalogueEntrySync, incoming: &CatalogueEntrySync) -> bool {
    (
        incoming.chapter_count,
        incoming.updated_at,
        incoming.book_id.as_str(),
    ) > (
        local.chapter_count,
        local.updated_at,
        local.book_id.as_str(),
    )
}

impl CatalogueRegistrySync {
    pub fn any(&self) -> bool {
        !self.entries.is_empty() || self.duchinese_prefs.is_some()
    }

    /// Merge `incoming` catalogue entries and return `(changed, rekey_pairs)` where each
    /// `(loser_book_id, winner_book_id)` indicates two independently downloaded editions
    /// of the same catalogue work that should be auto-merged via `rekeyed_books`.
    pub fn merge_with_rekeys(&mut self, incoming: &Self) -> (bool, Vec<(String, String)>) {
        let mut changed = false;
        let mut rekeys = Vec::new();
        for (key, inc) in &incoming.entries {
            if key.trim().is_empty() || !is_book_id(&inc.book_id) {
                continue;
            }
            match self.entries.get_mut(key) {
                None => {
                    if self.entries.len() < MAX_CATALOGUE_ENTRIES {
                        self.entries.insert(key.clone(), inc.clone());
                        changed = true;
                    }
                }
                Some(cur) => {
                    if cur.book_id == inc.book_id {
                        if inc.updated_at > cur.updated_at || inc.chapter_count > cur.chapter_count
                        {
                            cur.chapter_count = cur.chapter_count.max(inc.chapter_count);
                            cur.has_audio |= inc.has_audio;
                            cur.updated_at = cur.updated_at.max(inc.updated_at);
                            if !inc.options_json.is_empty() && inc.updated_at >= cur.updated_at {
                                cur.options_json = inc.options_json.clone();
                            }
                            changed = true;
                        }
                    } else if catalogue_entry_beats(cur, inc) {
                        rekeys.push((cur.book_id.clone(), inc.book_id.clone()));
                        *cur = inc.clone();
                        changed = true;
                    } else {
                        rekeys.push((inc.book_id.clone(), cur.book_id.clone()));
                    }
                }
            }
        }
        if let Some(inc_p) = incoming.duchinese_prefs {
            match self.duchinese_prefs {
                None => {
                    self.duchinese_prefs = Some(inc_p);
                    changed = true;
                }
                Some(cur_p) if inc_p.updated_at > cur_p.updated_at => {
                    self.duchinese_prefs = Some(inc_p);
                    changed = true;
                }
                _ => {}
            }
        }
        (changed, rekeys)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiNoteTypeScanSync {
    pub note_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiCardProfileSync {
    pub deck_name: String,
    pub model_name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duplicate_scope: String,
}

/// One language's decks and note types that count as known words.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiSourceSync {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub note_types: Vec<AnkiNoteTypeScanSync>,
}

/// Synced Anki scan config and card export templates (strictly excluding local
/// AnkiConnect URL and API key).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiSyncConfig {
    /// By language tag. `None` from a device that has one choice for all
    /// languages (before 2026-12-22) or hasn't divided it yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<BTreeMap<String, AnkiSourceSync>>,
    /// The decks and note types of all languages together, which is what
    /// older versions read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_decks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_note_types: Vec<AnkiNoteTypeScanSync>,
    pub include_suspended: bool,
    pub match_across_scripts: bool,
    pub mature_by_stability: bool,
    pub mature_stability_days: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, AnkiCardProfileSync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Synced dictionary popup display settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PopupSyncSettings {
    pub show_counts: bool,
    pub show_lookups: bool,
    pub show_levels: bool,
    pub show_dict_names: bool,
    pub show_freq: bool,
    pub show_pitch: bool,
    pub show_kanji: bool,
    pub harmonic_freq: bool,
    pub tone_colors: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tone_rgb: Vec<String>,
    pub pitch_colors: bool,
    pub gender_colors: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gender_palette: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub popup_theme_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub freq_sort_dict: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed_dicts: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Synced reader learning & display preferences.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReaderLearningSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ja_furigana: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub word_highlights: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bottom_bar: String,
    pub official_forms: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub translation_target: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layout_ja: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vn_settings_json: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lang_fonts: BTreeMap<String, String>,
    pub latin_hyphenation: bool,
    pub latin_optical_margins: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ko_breaks: String,
    pub ko_indent: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Synced manual reading speeds & vocabulary matching/read-mark rules.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReadingSpeedsSync {
    /// BCP-47 lang tag -> manual reading speed (CPM/WPM; 0 = auto).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub speeds: BTreeMap<String, u32>,
    /// BCP-47 lang tags explicitly reset back to Auto (speed = 0), so peers clear
    /// previous manual overrides instead of treating omitted keys as unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared_speeds: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub writing_style: String,
    pub style_weight_hundredths: u16,
    pub match_script_variants: bool,
    /// Every form of a known word is known. Absent from versions without the
    /// setting: leave it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_word_forms: Option<bool>,
    pub read_mark_percent: u8,
    pub read_mark_min_count: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// One entry in the Saved Words notebook (`saved-words.sqlite3`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedWordSync {
    pub word: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fields_json: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedWordsSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SavedWordSync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted: BTreeMap<String, u64>,
}

impl SavedWordsSync {
    pub fn any(&self) -> bool {
        !self.items.is_empty() || !self.deleted.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (word, &ts) in &incoming.deleted {
            let w = word.trim();
            if w.is_empty() || ts == 0 {
                continue;
            }
            let e = self.deleted.entry(w.to_owned()).or_insert(0);
            if ts > *e {
                *e = ts;
                changed = true;
            }
        }
        let is_deleted = |item: &SavedWordSync, del: &BTreeMap<String, u64>| -> bool {
            del.get(item.word.trim())
                .copied()
                .is_some_and(|d| d > 0 && d >= item.updated_at)
        };
        let before = self.items.len();
        self.items.retain(|it| !is_deleted(it, &self.deleted));
        if self.items.len() != before {
            changed = true;
        }
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        for (i, it) in self.items.iter().enumerate() {
            index.entry(it.word.trim().to_owned()).or_insert(i);
        }
        for inc in incoming.items.iter().take(MAX_SAVED_WORDS) {
            let w = inc.word.trim();
            if w.is_empty() || is_deleted(inc, &self.deleted) {
                continue;
            }
            if let Some(&pos) = index.get(w) {
                let cur = &mut self.items[pos];
                if inc.updated_at > cur.updated_at
                    || (inc.updated_at == 0
                        && cur.updated_at == 0
                        && cur.fields_json.len() < inc.fields_json.len())
                {
                    *cur = inc.clone();
                    changed = true;
                }
            } else if self.items.len() < MAX_SAVED_WORDS {
                let pos = self.items.len();
                self.items.push(inc.clone());
                index.insert(w.to_owned(), pos);
                changed = true;
            }
        }
        changed
    }
}

/// Opt-in mascot & goal celebration sound settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct MascotSyncSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub design: String,
    pub shuffle: bool,
    pub in_reader: bool,
    pub night_start_hour: u8,
    pub night_end_hour: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal_sound_name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in library column visibility & order.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ColumnLayoutSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in keyboard shortcuts, platform-scoped so Desktop and Android never clobber
/// each other's bindings while still preserving legacy `shortcuts`/`reader_shortcuts`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ShortcutsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reader_shortcuts: BTreeMap<String, String>,
    /// Desktop global app shortcuts (`action` -> keystroke).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_shortcuts: Option<BTreeMap<String, String>>,
    /// Desktop reader shortcuts (`action` -> keystroke).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_reader_shortcuts: Option<BTreeMap<String, String>>,
    /// Android reader/workspace shortcuts (`android:<Cmd>` -> `keyCode:mods`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_reader_shortcuts: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub desktop_updated_at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub android_updated_at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

pub type DesktopShortcutsView<'a> = (
    &'a BTreeMap<String, String>,
    &'a BTreeMap<String, String>,
    u64,
);

impl ShortcutsSync {
    /// Extract Desktop shortcuts from this payload, safely ignoring Android-only
    /// `"android:..."` payloads from older Android clients.
    pub fn effective_desktop(&self) -> Option<DesktopShortcutsView<'_>> {
        if let (Some(g), Some(r)) = (&self.desktop_shortcuts, &self.desktop_reader_shortcuts) {
            return Some((g, r, self.desktop_updated_at.max(self.updated_at)));
        }
        let is_legacy_android_only = self.shortcuts.is_empty()
            && !self.reader_shortcuts.is_empty()
            && self
                .reader_shortcuts
                .keys()
                .all(|k| k.starts_with("android:"));
        if is_legacy_android_only || (self.shortcuts.is_empty() && self.reader_shortcuts.is_empty())
        {
            return None;
        }
        Some((&self.shortcuts, &self.reader_shortcuts, self.updated_at))
    }

    /// Extract Android shortcuts from this payload, safely ignoring Desktop-only payloads.
    pub fn effective_android(&self) -> Option<(&BTreeMap<String, String>, u64)> {
        if let Some(a) = &self.android_reader_shortcuts {
            return Some((a, self.android_updated_at.max(self.updated_at)));
        }
        let has_android = self
            .reader_shortcuts
            .keys()
            .any(|k| k.starts_with("android:"));
        if has_android {
            Some((&self.reader_shortcuts, self.updated_at))
        } else {
            None
        }
    }
}

/// Portable per-language TTS playback preferences (excludes API keys, local engine
/// selection, and OS-specific voice names so Desktop and Android keep device engines).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TtsLangPrefsSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub azure_voice: String,
    /// Playback speed in hundredths (50..=250 -> 0.50x..=2.50x; 0 = unset).
    #[serde(default)]
    pub playback_speed_hundredths: u16,
    /// Azure SSML synthesis rate percent (-50..=100).
    #[serde(default)]
    pub azure_rate: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_for_popup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_duchinese_audio: Option<bool>,
}

/// Portable TTS preferences across all language slots (`zh-Hans`, `zh-Hant`, `ko`, `ja`,
/// `en`, `de`, `fr`, `es`). Never carries Azure API keys, regions, or local/OS engines.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TtsPrefsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub langs: BTreeMap<String, TtsLangPrefsSync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in (default OFF) app UI appearance, seasonal toggle, and mascot placement/schedule.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AppAppearanceSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_theme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasonal_effects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_pos_x_tenths: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_pos_y_tenths: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_scale_hundredths: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_night_mins: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_night_end_mins: Option<u16>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Cached AI writing-style rating (produced on Desktop by Qwen3.5-4B) synced per book
/// so Android displays identical style-adjusted difficulty pills and Reading Path.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookStyleRatingSync {
    /// Writing-style rating on 1.00..=9.00 scale stored as hundredths (100..=900).
    pub score_hundredths: u16,
    /// Computed difficulty style offset in percentage points * 100 (signed).
    pub style_offset_hundredths: i16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookStyleRatingsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookStyleRatingSync>,
}

impl BookStyleRatingsSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &inc) in &incoming.books {
            if !is_book_id(book_id) || inc.score_hundredths == 0 {
                continue;
            }
            if let Some(cur) = self.books.get_mut(book_id) {
                if inc.updated_at > cur.updated_at {
                    *cur = inc;
                    changed = true;
                }
            } else if self.books.len() < MAX_BOOKS {
                self.books.insert(book_id.clone(), inc);
                changed = true;
            }
        }
        changed
    }
}

/// Custom user-dictionary segmentation overrides (`lang` -> `word` -> `BookBoolMark` LWW).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct UserDictOverridesSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, BTreeMap<String, BookBoolMark>>,
}

impl UserDictOverridesSync {
    pub fn any(&self) -> bool {
        self.entries.values().any(|m| !m.is_empty())
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (lang, words) in &incoming.entries {
            let clean_lang = lang.trim();
            if clean_lang.is_empty() || clean_lang.len() > 16 {
                continue;
            }
            let target = self.entries.entry(clean_lang.to_owned()).or_default();
            for (word, &mark) in words {
                let w = word.trim();
                if w.is_empty() || w.len() > 128 || w.chars().any(char::is_control) || mark.at == 0
                {
                    continue;
                }
                if let Some(cur) = target.get_mut(w) {
                    if mark.at > cur.at {
                        *cur = mark;
                        changed = true;
                    }
                } else if target.len() < MAX_VOCAB_WORDS {
                    target.insert(w.to_owned(), mark);
                    changed = true;
                }
            }
            if target.is_empty() {
                self.entries.remove(clean_lang);
            }
        }
        changed
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DictManifestEntrySync {
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub update_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

/// Opt-in Yomitan dictionary manifest (for cross-device comparison / LAN bundle sync).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DictManifestSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<DictManifestEntrySync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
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
    /// Ordered BCP-47 primary subtags of languages the user is actively studying
    /// (e.g. `["zh", "ja"]`). Empty `Some(vec![])` with `updated_at["studied_languages"] > 0`
    /// explicitly represents unfiltered / all languages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studied_languages: Option<Vec<String>>,
    /// Form factor of the authoring device (`"desktop"`, `"mobile"`, or `"ereader"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_factor: Option<String>,
    /// Form-factor-scoped reader layout settings (`font_size`, `margins`, `spread`, spacing).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layout_by_form: BTreeMap<String, FormFactorLayoutSettings>,
    // --- New Default-ON categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_plan: Option<ReadingPlanSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_overrides: Option<AnalysisOverridesSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_recent: Option<HiddenRecentSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_history: Option<GoalHistorySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_themes: Option<CustomThemesSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogues: Option<CatalogueRegistrySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_config: Option<AnkiSyncConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup_settings: Option<PopupSyncSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_prefs: Option<ReaderLearningSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_speeds: Option<ReadingSpeedsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_words: Option<SavedWordsSync>,
    // --- New Opt-IN categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_sound: Option<MascotSyncSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_layout: Option<ColumnLayoutSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<ShortcutsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dict_manifest: Option<DictManifestSync>,
    // --- v4 categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_prefs: Option<TtsPrefsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_style_ratings: Option<BookStyleRatingsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_dict_overrides: Option<UserDictOverridesSync>,
    /// Opt-in (default OFF) app UI theme, seasonal toggle, and mascot geometry/schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_appearance: Option<AppAppearanceSync>,
    /// Per-category Unix millisecond timestamps for LWW merging of scalar settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub updated_at: BTreeMap<String, u64>,
}

impl PortableSettings {
    /// The categories this offer holds data for: all a peer may ask of it.
    pub fn offered(&self) -> SettingsChoice {
        SettingsChoice {
            direction: self.direction.is_some(),
            typography: self.typography.is_some(),
            theme: self.theme.is_some(),
            dict_order: self.dictionaries.is_some(),
            dict_enabled: self.dictionaries.is_some(),
            vocabulary: self.vocabulary.is_some(),
            tracker: self.tracker.is_some(),
            custom_columns: self.custom_columns.is_some(),
            skip_hapax: self.skip_hapax.is_some(),
            lastingtales: self.lastingtales.is_some(),
            studied_languages: self.studied_languages.is_some(),
            reading_plan: self.reading_plan.is_some(),
            analysis_overrides: self.analysis_overrides.is_some(),
            hidden_recent: self.hidden_recent.is_some(),
            goal_history: self.goal_history.is_some(),
            custom_themes: self.custom_themes.is_some(),
            catalogues: self.catalogues.is_some(),
            anki_settings: self.anki_config.is_some(),
            popup_settings: self.popup_settings.is_some(),
            reader_prefs: self.reader_prefs.is_some(),
            reading_speeds: self.reading_speeds.is_some(),
            saved_words: self.saved_words.is_some(),
            mascot_sound: self.mascot_sound.is_some(),
            column_layout: self.column_layout.is_some(),
            shortcuts: self.shortcuts.is_some(),
            dict_manifest: self.dict_manifest.is_some(),
            tts_prefs: self.tts_prefs.is_some(),
            book_style_ratings: self.book_style_ratings.is_some(),
            user_dict_overrides: self.user_dict_overrides.is_some(),
            app_appearance: self.app_appearance.is_some(),
        }
    }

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
            || self.studied_languages.is_some()
            || !self.layout_by_form.is_empty()
            || self.reading_plan.as_ref().is_some_and(ReadingPlanSync::any)
            || self
                .analysis_overrides
                .as_ref()
                .is_some_and(AnalysisOverridesSync::any)
            || self
                .hidden_recent
                .as_ref()
                .is_some_and(HiddenRecentSync::any)
            || self.goal_history.as_ref().is_some_and(GoalHistorySync::any)
            || self
                .custom_themes
                .as_ref()
                .is_some_and(CustomThemesSync::any)
            || self
                .catalogues
                .as_ref()
                .is_some_and(CatalogueRegistrySync::any)
            || self.anki_config.is_some()
            || self.popup_settings.is_some()
            || self.reader_prefs.is_some()
            || self.reading_speeds.is_some()
            || self.saved_words.as_ref().is_some_and(SavedWordsSync::any)
            || self.mascot_sound.is_some()
            || self.column_layout.is_some()
            || self.shortcuts.is_some()
            || self.dict_manifest.is_some()
            || self.tts_prefs.is_some()
            || self
                .book_style_ratings
                .as_ref()
                .is_some_and(BookStyleRatingsSync::any)
            || self
                .user_dict_overrides
                .as_ref()
                .is_some_and(UserDictOverridesSync::any)
            || self.app_appearance.is_some()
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
    #[serde(default)]
    pub studied_languages: bool,
    #[serde(default)]
    pub reading_plan: bool,
    #[serde(default)]
    pub analysis_overrides: bool,
    #[serde(default)]
    pub hidden_recent: bool,
    #[serde(default)]
    pub goal_history: bool,
    #[serde(default)]
    pub custom_themes: bool,
    #[serde(default)]
    pub catalogues: bool,
    #[serde(default)]
    pub anki_settings: bool,
    #[serde(default)]
    pub popup_settings: bool,
    #[serde(default)]
    pub reader_prefs: bool,
    #[serde(default)]
    pub reading_speeds: bool,
    #[serde(default)]
    pub saved_words: bool,
    #[serde(default)]
    pub mascot_sound: bool,
    #[serde(default)]
    pub column_layout: bool,
    #[serde(default)]
    pub shortcuts: bool,
    #[serde(default)]
    pub dict_manifest: bool,
    #[serde(default)]
    pub tts_prefs: bool,
    #[serde(default)]
    pub book_style_ratings: bool,
    #[serde(default)]
    pub user_dict_overrides: bool,
    #[serde(default)]
    pub app_appearance: bool,
}

impl SettingsChoice {
    /// The categories chosen on both sides.
    pub fn and(self, other: Self) -> Self {
        Self {
            direction: self.direction && other.direction,
            typography: self.typography && other.typography,
            theme: self.theme && other.theme,
            dict_order: self.dict_order && other.dict_order,
            dict_enabled: self.dict_enabled && other.dict_enabled,
            vocabulary: self.vocabulary && other.vocabulary,
            tracker: self.tracker && other.tracker,
            custom_columns: self.custom_columns && other.custom_columns,
            skip_hapax: self.skip_hapax && other.skip_hapax,
            lastingtales: self.lastingtales && other.lastingtales,
            studied_languages: self.studied_languages && other.studied_languages,
            reading_plan: self.reading_plan && other.reading_plan,
            analysis_overrides: self.analysis_overrides && other.analysis_overrides,
            hidden_recent: self.hidden_recent && other.hidden_recent,
            goal_history: self.goal_history && other.goal_history,
            custom_themes: self.custom_themes && other.custom_themes,
            catalogues: self.catalogues && other.catalogues,
            anki_settings: self.anki_settings && other.anki_settings,
            popup_settings: self.popup_settings && other.popup_settings,
            reader_prefs: self.reader_prefs && other.reader_prefs,
            reading_speeds: self.reading_speeds && other.reading_speeds,
            saved_words: self.saved_words && other.saved_words,
            mascot_sound: self.mascot_sound && other.mascot_sound,
            column_layout: self.column_layout && other.column_layout,
            shortcuts: self.shortcuts && other.shortcuts,
            dict_manifest: self.dict_manifest && other.dict_manifest,
            tts_prefs: self.tts_prefs && other.tts_prefs,
            book_style_ratings: self.book_style_ratings && other.book_style_ratings,
            user_dict_overrides: self.user_dict_overrides && other.user_dict_overrides,
            app_appearance: self.app_appearance && other.app_appearance,
        }
    }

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
            || self.studied_languages
            || self.reading_plan
            || self.analysis_overrides
            || self.hidden_recent
            || self.goal_history
            || self.custom_themes
            || self.catalogues
            || self.anki_settings
            || self.popup_settings
            || self.reader_prefs
            || self.reading_speeds
            || self.saved_words
            || self.mascot_sound
            || self.column_layout
            || self.shortcuts
            || self.dict_manifest
            || self.tts_prefs
            || self.book_style_ratings
            || self.user_dict_overrides
            || self.app_appearance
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
            + usize::from(self.studied_languages)
            + usize::from(self.reading_plan)
            + usize::from(self.analysis_overrides)
            + usize::from(self.hidden_recent)
            + usize::from(self.goal_history)
            + usize::from(self.custom_themes)
            + usize::from(self.catalogues)
            + usize::from(self.anki_settings)
            + usize::from(self.popup_settings)
            + usize::from(self.reader_prefs)
            + usize::from(self.reading_speeds)
            + usize::from(self.saved_words)
            + usize::from(self.mascot_sound)
            + usize::from(self.column_layout)
            + usize::from(self.shortcuts)
            + usize::from(self.dict_manifest)
            + usize::from(self.tts_prefs)
            + usize::from(self.book_style_ratings)
            + usize::from(self.user_dict_overrides)
            + usize::from(self.app_appearance)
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
            && (!self.studied_languages || allowed.studied_languages)
            && (!self.reading_plan || allowed.reading_plan)
            && (!self.analysis_overrides || allowed.analysis_overrides)
            && (!self.hidden_recent || allowed.hidden_recent)
            && (!self.goal_history || allowed.goal_history)
            && (!self.custom_themes || allowed.custom_themes)
            && (!self.catalogues || allowed.catalogues)
            && (!self.anki_settings || allowed.anki_settings)
            && (!self.popup_settings || allowed.popup_settings)
            && (!self.reader_prefs || allowed.reader_prefs)
            && (!self.reading_speeds || allowed.reading_speeds)
            && (!self.saved_words || allowed.saved_words)
            && (!self.mascot_sound || allowed.mascot_sound)
            && (!self.column_layout || allowed.column_layout)
            && (!self.shortcuts || allowed.shortcuts)
            && (!self.dict_manifest || allowed.dict_manifest)
            && (!self.tts_prefs || allowed.tts_prefs)
            && (!self.book_style_ratings || allowed.book_style_ratings)
            && (!self.user_dict_overrides || allowed.user_dict_overrides)
            && (!self.app_appearance || allowed.app_appearance)
    }
}

fn default_true() -> bool {
    true
}

/// Categories synced automatically with a persistently paired peer or Dropbox.
/// Lightweight study, library, and reader categories default to `true`; heavy
/// binary assets and device-specific layout/shortcut categories default to `false`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PeerSyncPrefs {
    #[serde(default)]
    pub progress: u8,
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
    #[serde(default = "default_true")]
    pub studied_languages: bool,
    // --- New Default-ON categories (v3) ---
    #[serde(default = "default_true")]
    pub reading_plan: bool,
    #[serde(default = "default_true")]
    pub analysis_overrides: bool,
    #[serde(default = "default_true")]
    pub hidden_recent: bool,
    #[serde(default = "default_true")]
    pub goal_history: bool,
    #[serde(default = "default_true")]
    pub custom_themes: bool,
    #[serde(default = "default_true")]
    pub catalogues: bool,
    #[serde(default = "default_true")]
    pub anki_settings: bool,
    #[serde(default = "default_true")]
    pub popup_settings: bool,
    #[serde(default = "default_true")]
    pub reader_prefs: bool,
    #[serde(default = "default_true")]
    pub reading_speeds: bool,
    #[serde(default = "default_true")]
    pub saved_words: bool,
    // --- New Opt-IN categories (default false) ---
    #[serde(default)]
    pub sync_layout_across_form_factors: bool,
    #[serde(default)]
    pub custom_fonts: bool,
    #[serde(default)]
    pub vn_backgrounds: bool,
    #[serde(default)]
    pub dict_bundles: bool,
    #[serde(default)]
    pub mascot_sound: bool,
    #[serde(default)]
    pub column_layout: bool,
    #[serde(default)]
    pub shortcuts: bool,
    // --- New Default-ON categories (v4) ---
    #[serde(default = "default_true")]
    pub tts_prefs: bool,
    #[serde(default = "default_true")]
    pub book_style_ratings: bool,
    #[serde(default = "default_true")]
    pub user_dict_overrides: bool,
    // --- New Opt-IN category (v4, default false) ---
    #[serde(default)]
    pub app_appearance: bool,
}

impl Default for PeerSyncPrefs {
    fn default() -> Self {
        Self {
            progress: 0,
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
            studied_languages: true,
            reading_plan: true,
            analysis_overrides: true,
            hidden_recent: true,
            goal_history: true,
            custom_themes: true,
            catalogues: true,
            anki_settings: true,
            popup_settings: true,
            reader_prefs: true,
            reading_speeds: true,
            saved_words: true,
            sync_layout_across_form_factors: false,
            custom_fonts: false,
            vn_backgrounds: false,
            dict_bundles: false,
            mascot_sound: false,
            column_layout: false,
            shortcuts: false,
            tts_prefs: true,
            book_style_ratings: true,
            user_dict_overrides: true,
            app_appearance: false,
        }
    }
}

impl PeerSyncPrefs {
    /// Never route a disabled parent category via Progress.
    pub fn progress_mask(self) -> u8 {
        self.progress
            & (1 | if self.sessions { 2 } else { 0 }
                | if self.vocabulary && self.saved_words && self.sessions {
                    4
                } else {
                    0
                }
                | if self.vocabulary { 8 } else { 0 })
    }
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
            studied_languages: self.studied_languages,
            reading_plan: self.reading_plan,
            analysis_overrides: self.analysis_overrides,
            hidden_recent: self.hidden_recent,
            goal_history: self.goal_history,
            custom_themes: self.custom_themes,
            catalogues: self.catalogues,
            anki_settings: self.anki_settings,
            popup_settings: self.popup_settings,
            reader_prefs: self.reader_prefs,
            reading_speeds: self.reading_speeds,
            saved_words: self.saved_words,
            mascot_sound: self.mascot_sound,
            column_layout: self.column_layout,
            shortcuts: self.shortcuts,
            dict_manifest: self.dict_bundles,
            tts_prefs: self.tts_prefs,
            book_style_ratings: self.book_style_ratings,
            user_dict_overrides: self.user_dict_overrides,
            app_appearance: self.app_appearance,
        }
    }

    /// Upgrade a pre-v3 `PeerSyncPrefs` to v3: strictly preserves all existing
    /// toggles untouched and enables only the newly added Default-ON categories.
    /// For a phone paired from now on: dictionaries too.
    pub fn for_new_pair() -> Self {
        Self {
            dict_bundles: true,
            ..Self::default()
        }
    }

    /// What is on in both.
    pub fn and(self, other: Self) -> Self {
        self.combine(other, |a, b| a && b, |a, b| a & b)
    }

    /// What is on in either.
    pub fn or(self, other: Self) -> Self {
        self.combine(other, |a, b| a || b, |a, b| a | b)
    }

    fn combine(self, other: Self, on: fn(bool, bool) -> bool, mask: fn(u8, u8) -> u8) -> Self {
        let (Ok(serde_json::Value::Object(mut a)), Ok(serde_json::Value::Object(b))) =
            (serde_json::to_value(self), serde_json::to_value(other))
        else {
            return self;
        };
        for (k, v) in &mut a {
            if let Some(here) = v.as_bool() {
                let there = b.get(k).and_then(serde_json::Value::as_bool) == Some(true);
                *v = on(here, there).into();
            }
        }
        let progress = mask(self.progress_mask(), other.progress_mask());
        a.insert("progress".into(), progress.into());
        serde_json::from_value(a.into()).unwrap_or(self)
    }

    pub fn migrate_to_v3(&mut self, from_version: u32) {
        if from_version < 3 {
            self.reading_plan = true;
            self.analysis_overrides = true;
            self.hidden_recent = true;
            self.goal_history = true;
            self.custom_themes = true;
            self.catalogues = true;
            self.anki_settings = true;
            self.popup_settings = true;
            self.reader_prefs = true;
            self.reading_speeds = true;
            self.saved_words = true;
        }
        if from_version < 4 {
            self.tts_prefs = true;
            self.book_style_ratings = true;
            self.user_dict_overrides = true;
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
        let lang_words: usize = vocab
            .langs
            .values()
            .map(|b| b.marked.len() + b.unknown.len() + b.names.len())
            .sum();
        let lang_taken: usize = vocab.langs.values().map(|b| b.taken_back.len()).sum();
        let total_words = vocab.marked_zh.len()
            + vocab.unknown_zh.len()
            + vocab.names_zh.len()
            + vocab.marked_ko.len()
            + vocab.unknown_ko.len()
            + vocab.names_ko.len()
            + lang_words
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
            .chain(
                vocab
                    .langs
                    .values()
                    .flat_map(|b| b.marked.iter().chain(&b.unknown).chain(&b.names)),
            )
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
            || vocab.taken_back_zh.len() + vocab.taken_back_ko.len() + lang_taken > MAX_VOCAB_WORDS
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
            .chain(vocab.langs.values().flat_map(|b| b.taken_back.iter()))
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
                        || v.len() > MAX_CUSTOM_COLUMN_VALUE_BYTES
                        || k.chars().any(char::is_control)
                        || v.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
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
    if let Some(ff) = &settings.form_factor
        && !matches!(ff.as_str(), "desktop" | "mobile" | "ereader")
    {
        return Err("The peer sent an invalid device form factor.");
    }
    if settings.layout_by_form.len() > 8
        || settings.layout_by_form.iter().any(|(k, l)| {
            !matches!(k.as_str(), "desktop" | "mobile" | "ereader")
                || (l.font_size != 0 && !(12..=48).contains(&l.font_size))
                || (l.margins_hundredths != 0 && !(30..=300).contains(&l.margins_hundredths))
                || (l.line_spacing_hundredths != 0
                    && !(100..=300).contains(&l.line_spacing_hundredths))
                || l.paragraph_spacing_hundredths.is_some_and(|p| p > 300)
        })
    {
        return Err("The peer sent invalid form-factor layout settings.");
    }
    if let Some(themes) = &settings.custom_themes
        && (themes.themes.len() > MAX_CUSTOM_THEMES || themes.deleted.len() > MAX_CUSTOM_THEMES * 4)
    {
        return Err("Too many custom themes in this transfer.");
    }
    if let Some(sw) = &settings.saved_words
        && (sw.items.len() > MAX_SAVED_WORDS || sw.deleted.len() > MAX_SAVED_WORDS)
    {
        return Err("Too many saved words in this transfer.");
    }
    if let Some(cats) = &settings.catalogues
        && cats.entries.len() > MAX_CATALOGUE_ENTRIES
    {
        return Err("Too many catalogue entries in this transfer.");
    }
    if let Some(ov) = &settings.analysis_overrides
        && ov.books.len() > MAX_ANALYSIS_OVERRIDES
    {
        return Err("Too many book analysis overrides in this transfer.");
    }
    if let Some(ratings) = &settings.book_style_ratings
        && ratings.books.len() > MAX_BOOKS
    {
        return Err("Too many book style ratings in this transfer.");
    }
    if let Some(tts) = &settings.tts_prefs
        && tts.langs.len() > 16
    {
        return Err("Too many TTS language entries in this transfer.");
    }
    if let Some(ud) = &settings.user_dict_overrides
        && (ud.entries.len() > 16
            || ud.entries.values().map(BTreeMap::len).sum::<usize>() > MAX_VOCAB_WORDS)
    {
        return Err("Too many user dictionary overrides in this transfer.");
    }
    if settings.updated_at.len() > MAX_UPDATED_AT_KEYS
        || settings
            .updated_at
            .keys()
            .any(|k| k.is_empty() || k.len() > 64 || k.chars().any(char::is_control))
    {
        return Err("The peer sent invalid setting timestamps.");
    }
    Ok(())
}

/// Sanitize a `PortableSettings` snapshot before upload/send so oversized strings,
/// control characters, or excessive counts can never cause remote validation rejection.
pub fn sanitize_settings(settings: &mut PortableSettings) {
    fn strip_ctrl(s: &str, allow_newlines: bool) -> String {
        s.chars()
            .filter(|&c| !c.is_control() || (allow_newlines && (c == '\n' || c == '\t')))
            .collect()
    }
    if let Some(typo) = &mut settings.typography {
        typo.font_size = typo.font_size.clamp(12, 48);
        typo.line_spacing_hundredths = typo.line_spacing_hundredths.clamp(100, 300);
        typo.paragraph_spacing_hundredths = typo.paragraph_spacing_hundredths.map(|p| p.min(300));
        typo.margins_hundredths = typo.margins_hundredths.clamp(30, 300);
    }
    for layout in settings.layout_by_form.values_mut() {
        if layout.font_size != 0 {
            layout.font_size = layout.font_size.clamp(12, 48);
        }
        if layout.margins_hundredths != 0 {
            layout.margins_hundredths = layout.margins_hundredths.clamp(30, 300);
        }
        if layout.line_spacing_hundredths != 0 {
            layout.line_spacing_hundredths = layout.line_spacing_hundredths.clamp(100, 300);
        }
        layout.paragraph_spacing_hundredths =
            layout.paragraph_spacing_hundredths.map(|p| p.min(300));
    }
    settings
        .layout_by_form
        .retain(|k, _| matches!(k.as_str(), "desktop" | "mobile" | "ereader"));
    if let Some(theme) = &mut settings.theme {
        theme.id = truncate_utf8_bytes(&strip_ctrl(&theme.id, false), 128).to_owned();
        if !is_hex_color(&theme.paper) || !is_hex_color(&theme.ink) {
            settings.theme = None;
        }
    }
    if let Some(dicts) = &mut settings.dictionaries {
        let clean_vec = |v: &mut Vec<String>| {
            for t in v.iter_mut() {
                *t = truncate_utf8_bytes(&strip_ctrl(t.trim(), false), 256).to_owned();
            }
            v.retain(|t| !t.is_empty());
            v.truncate(MAX_DICTIONARIES);
        };
        clean_vec(&mut dicts.ordered_titles);
        clean_vec(&mut dicts.enabled_titles);
    }
    if let Some(vocab) = &mut settings.vocabulary {
        let clean_words = |v: &mut Vec<String>| {
            for w in v.iter_mut() {
                *w = truncate_utf8_bytes(&strip_ctrl(w.trim(), false), 128).to_owned();
            }
            v.retain(|w| !w.is_empty());
        };
        clean_words(&mut vocab.marked_zh);
        clean_words(&mut vocab.unknown_zh);
        clean_words(&mut vocab.names_zh);
        clean_words(&mut vocab.marked_ko);
        clean_words(&mut vocab.unknown_ko);
        clean_words(&mut vocab.names_ko);
        clean_words(&mut vocab.taken_back_zh);
        clean_words(&mut vocab.taken_back_ko);
        for b in vocab.langs.values_mut() {
            clean_words(&mut b.marked);
            clean_words(&mut b.unknown);
            clean_words(&mut b.names);
            clean_words(&mut b.taken_back);
        }
        vocab.lists.truncate(MAX_VOCAB_LISTS);
        for l in &mut vocab.lists {
            l.name = truncate_utf8_bytes(&strip_ctrl(l.name.trim(), false), 256).to_owned();
            clean_words(&mut l.words);
        }
        vocab.lists.retain(|l| !l.name.is_empty());
        vocab.read_books.retain(|b| is_book_id(&b.id));
        vocab.read_books.truncate(MAX_READ_BOOKS);
        for b in &mut vocab.read_books {
            b.percent = b.percent.min(100);
            b.title = truncate_utf8_bytes(&strip_ctrl(&b.title, false), 1024).to_owned();
            clean_words(&mut b.words);
        }
        for l in &mut vocab.lookups {
            l.word = truncate_utf8_bytes(&strip_ctrl(l.word.trim(), false), 128).to_owned();
            l.book = truncate_utf8_bytes(&strip_ctrl(&l.book, false), 128).to_owned();
        }
        vocab.lookups.retain(|l| !l.word.is_empty() && l.count > 0);
        vocab.lookups.truncate(MAX_LOOKUPS);
    }
    if let Some(tracker) = &mut settings.tracker {
        tracker.daily_goal_minutes = tracker.daily_goal_minutes.min(600);
        tracker.daily_goal_chars = tracker.daily_goal_chars.min(200_000);
        tracker.idle_minutes = tracker.idle_minutes.min(60);
        tracker.day_start_hour = tracker.day_start_hour.min(23);
    }
    if let Some(cols) = &mut settings.custom_columns {
        cols.columns.truncate(MAX_CUSTOM_COLUMNS);
        for c in &mut cols.columns {
            c.id = truncate_utf8_bytes(&strip_ctrl(c.id.trim(), false), 64).to_owned();
            c.name = truncate_utf8_bytes(&strip_ctrl(c.name.trim(), false), 128).to_owned();
            c.kind = norm_column_kind(&c.kind).to_owned();
        }
        cols.columns
            .retain(|c| !c.id.is_empty() && !c.name.is_empty());
        cols.values.retain(|bid, _| is_book_id(bid));
        for row in cols.values.values_mut() {
            let mut next = BTreeMap::new();
            for (k, v) in row.iter() {
                let ck = truncate_utf8_bytes(&strip_ctrl(k.trim(), false), 64).to_owned();
                let cv = truncate_utf8_bytes(&strip_ctrl(v, true), MAX_CUSTOM_COLUMN_VALUE_BYTES)
                    .to_owned();
                if !ck.is_empty() && next.len() < MAX_CUSTOM_COLUMNS {
                    next.insert(ck, cv);
                }
            }
            *row = next;
        }
        while cols.values.len() > MAX_CUSTOM_COLUMN_BOOKS {
            if let Some(k) = cols.values.keys().next().cloned() {
                cols.values.remove(&k);
            }
        }
        cols.updated.retain(|bid, _| is_book_id(bid));
        while cols.updated.len() > MAX_CUSTOM_COLUMN_BOOKS {
            if let Some(k) = cols.updated.keys().next().cloned() {
                cols.updated.remove(&k);
            }
        }
        cols.deleted_columns.retain(|k, _| {
            !k.trim().is_empty() && k.len() <= 160 && !k.chars().any(char::is_control)
        });
        while cols.deleted_columns.len() > MAX_CUSTOM_COLUMNS * 4 {
            if let Some(k) = cols
                .deleted_columns
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
            {
                cols.deleted_columns.remove(&k);
            }
        }
    }
    if let Some(lt) = &mut settings.lastingtales {
        lt.links.retain(|bid, _| is_book_id(bid));
        lt.removed.retain(|bid, _| is_book_id(bid));
        for link in lt.links.values_mut() {
            link.media_id = truncate_utf8_bytes(&strip_ctrl(&link.media_id, false), 128).to_owned();
            link.title = truncate_utf8_bytes(&strip_ctrl(&link.title, false), 1024).to_owned();
            if !matches!(link.media_type.as_str(), "" | "book" | "web_novel") {
                link.media_type = "book".to_owned();
            }
            link.journey_id = link
                .journey_id
                .as_ref()
                .map(|j| truncate_utf8_bytes(&strip_ctrl(j, false), 128).to_owned());
            link.pending_suggestion_id = link
                .pending_suggestion_id
                .as_ref()
                .map(|s| truncate_utf8_bytes(&strip_ctrl(s, false), 128).to_owned());
        }
    }
    if let Some(themes) = &mut settings.custom_themes {
        themes.themes.truncate(MAX_CUSTOM_THEMES);
    }
    if let Some(sw) = &mut settings.saved_words {
        sw.items.truncate(MAX_SAVED_WORDS);
    }
    if let Some(tts) = &mut settings.tts_prefs {
        tts.langs
            .retain(|k, _| !k.trim().is_empty() && k.len() <= 16);
        for slot in tts.langs.values_mut() {
            slot.azure_voice =
                truncate_utf8_bytes(&strip_ctrl(&slot.azure_voice, false), 128).to_owned();
            if slot.playback_speed_hundredths != 0 {
                slot.playback_speed_hundredths = slot.playback_speed_hundredths.clamp(50, 250);
            }
            slot.azure_rate = slot.azure_rate.clamp(-50, 100);
        }
    }
    if let Some(app) = &mut settings.app_appearance {
        app.app_theme = truncate_utf8_bytes(&strip_ctrl(&app.app_theme, false), 64).to_owned();
        if let Some(s) = &mut app.mascot_scale_hundredths {
            *s = (*s).clamp(50, 250);
        }
        if let Some(m) = &mut app.mascot_night_mins {
            *m = (*m).min(1439);
        }
        if let Some(m) = &mut app.mascot_night_end_mins {
            *m = (*m).min(1439);
        }
    }
    if let Some(ratings) = &mut settings.book_style_ratings {
        ratings.books.retain(|bid, r| {
            is_book_id(bid) && r.score_hundredths > 0 && r.score_hundredths <= 900
        });
    }
    if let Some(ud) = &mut settings.user_dict_overrides {
        ud.entries
            .retain(|lang, _| !lang.trim().is_empty() && lang.len() <= 16);
        for words in ud.entries.values_mut() {
            words.retain(|w, m| !w.trim().is_empty() && w.len() <= 128 && m.at > 0);
        }
    }
    settings
        .updated_at
        .retain(|k, _| !k.is_empty() && k.len() <= 64 && !k.chars().any(char::is_control));
    while settings.updated_at.len() > MAX_UPDATED_AT_KEYS {
        if let Some(k) = settings
            .updated_at
            .iter()
            .min_by_key(|(_, ts)| **ts)
            .map(|(k, _)| k.clone())
        {
            settings.updated_at.remove(&k);
        }
    }
}

pub fn select_settings(
    offered: &PortableSettings,
    pick: SettingsChoice,
) -> Result<(), &'static str> {
    if !pick.within(offered.offered()) {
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

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Proposal {
    #[serde(default)]
    pub progress: u8,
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

fn no_progress(mask: &u8) -> bool {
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
                ..Default::default()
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
            start_progress_bps: Some(1_250),
            end_progress_bps: Some(1_600),
        };
        assert!(validate_sessions(std::slice::from_ref(&sess)).is_ok());
        // Out-of-range progress basis points (>10_000) must be rejected.
        let mut bad_prog = sess.clone();
        bad_prog.end_progress_bps = Some(10_001);
        assert!(validate_sessions(&[bad_prog]).is_err());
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
                session_summary_popup: false,
            }),
            custom_columns: Some(CustomColumnsSync {
                columns: vec![CustomColumnDefSync {
                    id: "col1".into(),
                    name: "Rating".into(),
                    kind: "rating".into(),
                    created_at: 1_700_000_000_000,
                    ..Default::default()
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
    fn default_choice_is_cut_down_to_what_was_offered() {
        let offered = PortableSettings {
            skip_hapax: Some(true),
            dictionaries: Some(DictionaryConfig {
                ordered_titles: vec!["CC-CEDICT".into()],
                enabled_titles: Vec::new(),
            }),
            ..Default::default()
        };
        let wanted = PeerSyncPrefs::default().settings_choice();
        assert!(select_settings(&offered, wanted).is_err());
        let cut = wanted.and(offered.offered());
        assert_eq!(
            cut,
            SettingsChoice {
                skip_hapax: true,
                dict_order: true,
                dict_enabled: true,
                ..Default::default()
            }
        );
        assert!(select_settings(&offered, cut).is_ok());
        // Every category is checked, the newest ones too.
        let newest = SettingsChoice {
            tts_prefs: true,
            ..Default::default()
        };
        assert!(select_settings(&offered, newest).is_err());
    }

    #[test]
    fn studied_languages_round_trip_and_select() {
        let settings = PortableSettings {
            studied_languages: Some(vec!["zh".into(), "ja".into()]),
            updated_at: BTreeMap::from([("studied_languages".into(), 1_700_000_000_000)]),
            ..Default::default()
        };
        assert!(settings.any());
        assert!(
            select_settings(
                &settings,
                SettingsChoice {
                    studied_languages: true,
                    ..Default::default()
                }
            )
            .is_ok()
        );
        assert!(
            select_settings(
                &PortableSettings::default(),
                SettingsChoice {
                    studied_languages: true,
                    ..Default::default()
                }
            )
            .is_err()
        );
        let json = serde_json::to_string(&settings).unwrap();
        let back: PortableSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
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
                    ..Default::default()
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

    #[test]
    fn shared_saved_items_custom_columns_and_lastingtales_merges() {
        let book = id('a');
        let item = SavedItem {
            id: "s1".into(),
            spine: 0,
            start: 10,
            end: 20,
            passage: Some("渡口".into()),
            note: String::new(),
            updated_at: 1000,
        };
        let mut saved = vec![item.clone()];
        let edited = SavedItem {
            note: "ferry".into(),
            updated_at: 2000,
            ..item
        };
        assert!(merge_saved_items(&mut saved, &[edited], None));
        assert_eq!(saved[0].note, "ferry");
        let del = BTreeMap::from([("s1".to_owned(), 3000)]);
        assert!(merge_saved_items(&mut saved, &[], Some(&del)));
        assert!(saved.is_empty());

        let mut cols = CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "c1".into(),
                name: "Rating".into(),
                kind: "rating".into(),
                created_at: 100,
                ..Default::default()
            }],
            values: BTreeMap::from([(book.clone(), BTreeMap::from([("c1".into(), "4".into())]))]),
            updated: BTreeMap::from([(book.clone(), BTreeMap::from([("c1".into(), 1000)]))]),
            deleted_columns: BTreeMap::new(),
        };
        let inc_cols = CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "other-id".into(),
                name: "rating".into(),
                kind: "rating".into(),
                created_at: 150,
                ..Default::default()
            }],
            values: BTreeMap::from([(
                book.clone(),
                BTreeMap::from([("other-id".into(), "5".into())]),
            )]),
            updated: BTreeMap::from([(book.clone(), BTreeMap::from([("other-id".into(), 2000)]))]),
            deleted_columns: BTreeMap::new(),
        };
        assert!(cols.merge(&inc_cols));
        assert_eq!(cols.columns.len(), 1);
        assert_eq!(cols.values[&book]["c1"], "5");

        let mut lt = LastingTalesSync::default();
        let inc_lt = LastingTalesSync {
            links: BTreeMap::from([(
                book.clone(),
                LastingTalesLinkSync {
                    media_id: "m1".into(),
                    journey_id: Some("j1".into()),
                    title: "T".into(),
                    media_type: "web_novel".into(),
                    last_posted_progress: Some(12),
                    updated_at: 1000,
                    ..Default::default()
                },
            )]),
            post_mode: Some("on_book_close".into()),
            settings_updated_at: 500,
            ..Default::default()
        };
        assert!(lt.merge(&inc_lt));
        assert_eq!(lt.links[&book].last_posted_progress, Some(12));
        assert_eq!(lt.post_mode.as_deref(), Some("on_book_close"));
    }

    #[test]
    fn pairing_uri_suggestions_receipt_and_vocab_merge() {
        assert_eq!(
            danmei_suggestions("shi", 5),
            vec!["shizun", "shidi", "shifu", "ship"]
        );
        assert_eq!(
            danmei_suggestions("jade lotus shizun", 5),
            Vec::<&str>::new()
        );
        assert_eq!(apply_danmei_suggestion("jade lot", "lotus"), "jade lotus ");
        assert_eq!(
            apply_danmei_suggestion("jade lotus shi", "shizun"),
            "jade lotus shizun"
        );

        assert!(is_private_ipv4("192.168.1.42"));
        assert!(is_private_ipv4("10.0.0.1"));
        assert!(is_private_ipv4("172.16.0.5"));
        assert!(!is_private_ipv4("8.8.8.8"));
        assert!(!is_private_ipv4("192.168.01.1"));

        let cert = id('a');
        let token = id('b');
        let uri = format!(
            "yedu://pair?v=1&host=192.168.1.9&port=41836&cert={cert}&token={token}&expires=2000"
        );
        let parsed = parse_pairing_uri(&uri, 1000).unwrap();
        assert_eq!(parsed.host, "192.168.1.9");
        assert_eq!(parsed.port, 41836);
        assert!(parse_pairing_uri(&uri, 2000).is_err());

        let agreed = vec![Choice {
            id: id('c'),
            file: true,
            place: true,
            options: false,
            shelf: false,
            saved_items: false,
            audio_files: Vec::new(),
        }];
        let dup_receipt = Receipt {
            stored: vec![id('c'), id('c')],
            ..Default::default()
        };
        assert!(validate_receipt(&dup_receipt, &agreed, SettingsChoice::default(), 0).is_err());

        let mut v1 = VocabularyConfig {
            marked_zh: vec!["渡口".into(), "星河".into()],
            names_zh: vec!["魏无羡".into()],
            ..Default::default()
        };
        let v2 = VocabularyConfig {
            unknown_zh: vec!["星河".into()],
            names_zh: vec!["蓝忘机".into()],
            ..Default::default()
        };
        assert!(v1.merge(&v2));
        assert_eq!(v1.marked_zh, vec!["渡口"]);
        assert_eq!(v1.unknown_zh, vec!["星河"]);
        assert_eq!(v1.names_zh, vec!["魏无羡", "蓝忘机"]);
    }

    #[test]
    fn vocabulary_langs_and_lookup_lang_merge() {
        let mut a = VocabularyConfig::default();
        a.langs.insert(
            "ja".into(),
            VocabLangSync {
                levels: vec![5],
                marked: vec!["猫".into(), "犬".into()],
                names: vec!["太郎".into()],
                ..Default::default()
            },
        );
        let mut b = VocabularyConfig::default();
        b.langs.insert(
            "ja".into(),
            VocabLangSync {
                levels: vec![4],
                unknown: vec!["犬".into()],
                taken_back: vec!["本".into()],
                ..Default::default()
            },
        );
        b.langs.insert(
            "de".into(),
            VocabLangSync {
                marked: vec!["Haus".into()],
                ..Default::default()
            },
        );
        assert!(a.merge(&b));
        let ja = a.langs.get("ja").unwrap();
        assert_eq!(ja.levels, vec![4, 5]);
        assert_eq!(ja.marked, vec!["猫"]);
        assert_eq!(ja.unknown, vec!["犬"]);
        assert_eq!(ja.names, vec!["太郎"]);
        assert_eq!(ja.taken_back, vec!["本"]);
        assert_eq!(a.langs.get("de").unwrap().marked, vec!["Haus"]);

        // Legacy peer lookup (lang: None) merged with newer peer lookup (lang: Some(De)) keeps Some(De).
        let legacy = LookupSync {
            word: "Haus".into(),
            korean: false,
            lang: None,
            count: 2,
            first: 100,
            last: 200,
            book: "b1".into(),
        };
        let newer = LookupSync {
            word: "Haus".into(),
            korean: false,
            lang: Some(Lang::De),
            count: 3,
            first: 90,
            last: 250,
            book: "b2".into(),
        };
        let merged = legacy.merged(&newer);
        assert_eq!(merged.lang, Some(Lang::De));
        assert!(!merged.korean);
        assert_eq!(merged.count, 3);
    }

    #[test]
    fn scalar_lww_untouched_remote_never_overwrites_local() {
        assert!(!should_apply_scalar_setting(0, 0));
        assert!(should_apply_scalar_setting(0, 1000));
        assert!(!should_apply_scalar_setting(5000, 0));
        assert!(!should_apply_scalar_setting(5000, 4999));
        assert!(!should_apply_scalar_setting(5000, 5000));
        assert!(should_apply_scalar_setting(5000, 5001));
        assert!(should_apply_book_setting(true, 0, 0));
        assert!(!should_apply_book_setting(false, 0, 0));
        assert!(!should_apply_book_setting(true, 5000, 0));
    }

    #[test]
    fn vocabulary_removals_and_unknown_to_known_propagate_with_tombstones() {
        let mut device_a = VocabularyConfig {
            hsk2025: vec![1, 2],
            marked_zh: vec!["渡口".into()],
            unknown_zh: vec![],
            level_states: BTreeMap::from([("hsk2025:3".into(), -2000)]),
            word_states: BTreeMap::from([(
                "zh".into(),
                BTreeMap::from([(
                    "渡口".into(),
                    VocabWordMark {
                        status: VocabWordStatus::Known,
                        at: 3000,
                    },
                )]),
            )]),
            lookup_removed: BTreeMap::from([(lookup_key("星河", Lang::Zh), 500_000)]),
            ..Default::default()
        };
        // Device B is an older/unsynced peer still holding HSK 3, 渡口 in unknown_zh, and forgotten lookup 星河.
        let device_b = VocabularyConfig {
            hsk2025: vec![1, 2, 3],
            unknown_zh: vec!["渡口".into()],
            lookups: vec![LookupSync {
                word: "星河".into(),
                count: 4,
                first: 100,
                last: 400, // 400s = 400_000ms <= 500_000ms tombstone
                ..Default::default()
            }],
            ..Default::default()
        };
        device_a.merge(&device_b);
        assert_eq!(device_a.hsk2025, vec![1, 2]); // HSK 3 stays unchecked
        assert_eq!(device_a.marked_zh, vec!["渡口"]); // Unknown -> Known wins!
        assert!(device_a.unknown_zh.is_empty());
        assert!(device_a.lookups.is_empty()); // Forgotten lookup does not resurrect!

        // Merging A back into B propagates every removal & Unknown->Known transition to B.
        let mut b_copy = device_b.clone();
        assert!(b_copy.merge(&device_a));
        assert_eq!(b_copy.hsk2025, vec![1, 2]);
        assert_eq!(b_copy.marked_zh, vec!["渡口"]);
        assert!(b_copy.unknown_zh.is_empty());
        assert!(b_copy.lookups.is_empty());
    }

    #[test]
    fn custom_column_rename_deduplicates_and_unicode_case_matches() {
        let book = id('a');
        let mut a = CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "1".into(),
                name: "Übersetzung".into(),
                kind: "text".into(),
                created_at: 100,
                uid: "uid-1".into(),
                renamed_at: 0,
            }],
            values: BTreeMap::from([(book.clone(), BTreeMap::from([("1".into(), "Good".into())]))]),
            updated: BTreeMap::from([(book.clone(), BTreeMap::from([("1".into(), 1000)]))]),
            deleted_columns: BTreeMap::new(),
        };
        // Peer renamed "Übersetzung" -> "Translation" and emitted legacy old-name tombstone.
        let b = CustomColumnsSync {
            columns: vec![CustomColumnDefSync {
                id: "col-1".into(),
                name: "Translation".into(),
                kind: "text".into(),
                created_at: 100,
                uid: "uid-1".into(),
                renamed_at: 2000,
            }],
            values: BTreeMap::from([(
                book.clone(),
                BTreeMap::from([("col-1".into(), "Great".into())]),
            )]),
            updated: BTreeMap::from([(book.clone(), BTreeMap::from([("col-1".into(), 2500)]))]),
            deleted_columns: BTreeMap::from([(canonical_column_key("text", "Übersetzung"), 2000)]),
        };
        assert!(a.merge(&b));
        assert_eq!(a.columns.len(), 1);
        assert_eq!(a.columns[0].name, "Translation");
        assert_eq!(a.values[&book]["1"], "Great");
    }

    #[test]
    fn saved_items_content_match_delete_propagates_and_desktop_zero_offset_dedups() {
        let android_item = SavedItem {
            id: "uuid-android".into(),
            spine: 2,
            start: 120,
            end: 135,
            passage: Some("明月松间照".into()),
            note: "poem".into(),
            updated_at: 1000,
        };
        let desktop_item = SavedItem {
            id: "uuid-desktop".into(),
            spine: 2,
            start: 0,
            end: 0,
            passage: Some("明月松间照".into()),
            note: String::new(),
            updated_at: 900,
        };
        let mut local = vec![desktop_item.clone()];
        assert!(merge_saved_items(
            &mut local,
            std::slice::from_ref(&android_item),
            None
        ));
        // Deduplicated into one item with real offsets and canonicalized smaller ID.
        assert_eq!(local.len(), 1);
        assert_eq!((local[0].start, local[0].end), (120, 135));
        assert_eq!(local[0].id, "uuid-android");

        // Deleting via desktop item fingerprint still removes the Android-ID item.
        let mut tombstones = LocalSyncTombstones::default();
        tombstones.record_saved_item_deleted_item(&id('a'), &desktop_item, 5000);
        let del = tombstones.synced.deleted_saved_items.get(&id('a'));
        assert!(merge_saved_items(&mut local, &[android_item], del));
        assert!(local.is_empty());
    }

    #[test]
    fn lastingtales_older_snapshot_never_overwrites_newer_post_mode() {
        let mut local = LastingTalesSync {
            post_mode: Some("on_chapter_finish".into()),
            fetch_journeys_on_start: None,
            settings_updated_at: 5000,
            ..Default::default()
        };
        let older = LastingTalesSync {
            post_mode: Some("manual".into()),
            fetch_journeys_on_start: Some(true),
            settings_updated_at: 1000,
            ..Default::default()
        };
        assert!(local.merge(&older));
        // Older snapshot fills missing fetch_journeys_on_start, but NEVER overwrites newer post_mode!
        assert_eq!(local.post_mode.as_deref(), Some("on_chapter_finish"));
        assert_eq!(local.fetch_journeys_on_start, Some(true));
        assert_eq!(local.settings_updated_at, 5000);
    }

    #[test]
    fn catalogue_duplicate_editions_auto_merge_into_higher_chapter_count_with_rekey() {
        let mut a = CatalogueRegistrySync::default();
        a.entries.insert(
            "jjwxc:12345".into(),
            CatalogueEntrySync {
                book_id: id('1'),
                chapter_count: 50,
                has_audio: false,
                updated_at: 2000,
                options_json: String::new(),
            },
        );
        let mut b = CatalogueRegistrySync::default();
        b.entries.insert(
            "jjwxc:12345".into(),
            CatalogueEntrySync {
                book_id: id('2'),
                chapter_count: 85,
                has_audio: false,
                updated_at: 1500,
                options_json: String::new(),
            },
        );
        let (changed, rekeys) = a.merge_with_rekeys(&b);
        assert!(changed);
        assert_eq!(a.entries["jjwxc:12345"].book_id, id('2'));
        assert_eq!(rekeys, vec![(id('1'), id('2'))]);
    }

    #[test]
    fn form_factor_layout_scoping_and_new_sync_categories_round_trip() {
        let mut prefs = PeerSyncPrefs {
            vocabulary: false,
            book_files: false,
            reading_plan: false,
            saved_words: false,
            ..Default::default()
        };
        prefs.migrate_to_v3(1);
        // Existing OFF toggles strictly preserved (Decision D2); new v3 defaults enabled.
        assert!(!prefs.vocabulary);
        assert!(!prefs.book_files);
        assert!(prefs.reading_plan);
        assert!(prefs.saved_words);
        assert!(!prefs.sync_layout_across_form_factors);
        assert!(!prefs.custom_fonts);
        assert!(!prefs.vn_backgrounds);
        assert!(!prefs.dict_bundles);
        assert!(!prefs.mascot_sound);
        assert!(!prefs.column_layout);
        assert!(!prefs.shortcuts);

        let mut settings = PortableSettings {
            form_factor: Some("mobile".into()),
            layout_by_form: BTreeMap::from([(
                "mobile".into(),
                FormFactorLayoutSettings {
                    font_size: 20,
                    margins_hundredths: 60,
                    spread: false,
                    line_spacing_hundredths: 160,
                    paragraph_spacing_hundredths: Some(60),
                    continuous_scroll: true,
                },
            )]),
            saved_words: Some(SavedWordsSync {
                items: vec![SavedWordSync {
                    word: "渡口".into(),
                    book_id: id('a'),
                    fields_json: r#"{"reading":"dùkǒu"}"#.into(),
                    updated_at: 1000,
                }],
                deleted: BTreeMap::new(),
            }),
            ..Default::default()
        };
        sanitize_settings(&mut settings);
        assert!(validate_settings(&settings).is_ok());
        let json = serde_json::to_string(&settings).unwrap();
        let back: PortableSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
    }

    #[test]
    fn backward_compat_old_v1_device_state_deserializes_cleanly() {
        let legacy_json = r#"{
            "direction": {"vertical": false, "spread": true},
            "typography": {"sans_default": false, "font_size": 20, "line_spacing_hundredths": 170, "margins_hundredths": 100},
            "vocabulary": {"hsk2025": [1, 2], "marked_zh": ["你好"]}
        }"#;
        let parsed: PortableSettings = serde_json::from_str(legacy_json).unwrap();
        assert!(validate_settings(&parsed).is_ok());
        assert!(parsed.layout_by_form.is_empty());
        assert!(parsed.reading_plan.is_none());
        assert!(parsed.saved_words.is_none());
    }

    #[test]
    fn lan_asset_offers_validate_and_remain_backward_compatible() {
        let valid = vec![
            AssetOffer {
                kind: "font".into(),
                name: "LXGWWenKai.ttf".into(),
                bytes: 4096,
                ..Default::default()
            },
            AssetOffer {
                kind: "vn_bg".into(),
                name: "local-1234abcd.jpg".into(),
                bytes: 8192,
                ..Default::default()
            },
            AssetOffer {
                kind: "goal_sound".into(),
                name: "goal-sound.opus".into(),
                bytes: 2048,
                ..Default::default()
            },
        ];
        assert!(validate_assets(&valid).is_ok());
        let picked = select_assets(&valid, &["font/LXGWWenKai.ttf".into()]).unwrap();
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].bytes, 4096);

        // Path traversal and unknown kinds are rejected.
        let bad_traversal = vec![AssetOffer {
            kind: "font".into(),
            name: "../evil.ttf".into(),
            bytes: 100,
            ..Default::default()
        }];
        assert!(validate_assets(&bad_traversal).is_err());
        let bad_kind = vec![AssetOffer {
            kind: "exe".into(),
            name: "a.bin".into(),
            bytes: 100,
            ..Default::default()
        }];
        assert!(validate_assets(&bad_kind).is_err());

        // Legacy Manifest/Proposal/TransferPlan/Receipt JSON without `assets` fields deserialize cleanly.
        let legacy_manifest: Manifest = serde_json::from_str(r#"{"offers":[]}"#).unwrap();
        assert!(legacy_manifest.assets.is_empty());
        let legacy_proposal: Proposal =
            serde_json::from_str(r#"{"download":[],"upload":[]}"#).unwrap();
        assert!(legacy_proposal.download_assets.is_empty());
        assert!(legacy_proposal.upload_assets.is_empty());
        let legacy_plan: TransferPlan =
            serde_json::from_str(r#"{"download":[],"upload":[]}"#).unwrap();
        assert!(legacy_plan.download_assets.is_empty());
        assert!(legacy_plan.upload_assets.is_empty());
        let legacy_receipt: Receipt =
            serde_json::from_str(r#"{"stored":[],"places":[],"errors":[]}"#).unwrap();
        assert_eq!(legacy_receipt.assets, 0);
    }

    #[test]
    fn shortcuts_sync_is_platform_scoped_and_does_not_clobber() {
        // Legacy Android payload putting "android:..." into reader_shortcuts with empty shortcuts
        let legacy_android = ShortcutsSync {
            shortcuts: BTreeMap::new(),
            reader_shortcuts: BTreeMap::from([("android:Next".into(), "22:0".into())]),
            updated_at: 500,
            ..Default::default()
        };
        assert!(legacy_android.effective_desktop().is_none());
        let (a_map, a_ts) = legacy_android.effective_android().unwrap();
        assert_eq!(a_map.get("android:Next").map(String::as_str), Some("22:0"));
        assert_eq!(a_ts, 500);

        // New v4 platform-scoped payload carries both safely
        let v4 = ShortcutsSync {
            desktop_shortcuts: Some(BTreeMap::from([("open".into(), "ctrl-o".into())])),
            desktop_reader_shortcuts: Some(BTreeMap::from([("tts".into(), "k".into())])),
            android_reader_shortcuts: Some(BTreeMap::from([(
                "android:Find".into(),
                "34:1".into(),
            )])),
            desktop_updated_at: 1000,
            android_updated_at: 2000,
            ..Default::default()
        };
        let (dg, dr, dts) = v4.effective_desktop().unwrap();
        assert_eq!(dg.get("open").map(String::as_str), Some("ctrl-o"));
        assert_eq!(dr.get("tts").map(String::as_str), Some("k"));
        assert_eq!(dts, 1000);
        let (ar, ats) = v4.effective_android().unwrap();
        assert_eq!(ar.get("android:Find").map(String::as_str), Some("34:1"));
        assert_eq!(ats, 2000);
    }

    #[test]
    fn deleted_assets_tombstones_merge_and_filter() {
        let mut a = LocalSyncTombstones::default();
        a.record_asset_deleted("font", "LXGWWenKai.ttf", 5000);
        a.record_asset_deleted("dict", "deadbeef01234567.zip", 7000);
        assert!(a.is_local_asset_deleted("font", &["LXGWWenKai.ttf"], 4000));
        assert!(!a.is_local_asset_deleted("font", &["LXGWWenKai.ttf"], 6000));
        assert!(!a.is_local_asset_deleted("font", &["../evil.ttf"], 0));

        let mut b = LocalSyncTombstones::default();
        assert!(b.merge_remote(&a.synced));
        assert!(b.is_local_asset_deleted("dict", &["deadbeef01234567.zip"], 1000));
    }

    #[test]
    fn reading_plan_order_follows_the_last_change() {
        let [a, b, c, k] = ["a", "b", "c", "d"].map(|s| s.repeat(64));
        let lang_of = |id: &str| Some(if id == k { "ko" } else { "zh" }.to_owned());
        let mark = |days, at| ReinforceMark {
            days,
            floor: 85,
            at,
        };
        let v = |x: &[&String]| x.iter().map(|s| (*s).clone()).collect::<Vec<_>>();
        let mut pc = ReadingPlanSync::default();
        assert!(pc.order("zh", lang_of).is_none());
        pc.set_order("zh", &v(&[&b, &a]), mark(60, 10), lang_of);
        pc.set_order("ko", &v(&[&k]), mark(0, 5), lang_of);
        let mut phone = ReadingPlanSync::default();
        assert!(phone.merge(&pc));
        assert_eq!(
            phone.order("zh", lang_of),
            Some((v(&[&b, &a]), mark(60, 10)))
        );
        // Exporting again without a change stamps nothing.
        let same = phone.clone();
        phone.set_order("zh", &v(&[&b, &a]), mark(60, 10), lang_of);
        assert_eq!(phone, same);
        // Changed by hand on the phone: it is no longer the chosen strategy.
        phone.set_order("zh", &v(&[&c, &a, &b]), mark(0, 20), lang_of);
        assert!(pc.merge(&phone) && !pc.merge(&phone));
        assert_eq!(
            pc.order("zh", lang_of),
            Some((v(&[&c, &a, &b]), mark(0, 20)))
        );
        // Back to automatic on the desktop, while another language stays.
        pc.set_order("zh", &[], mark(0, 30), lang_of);
        assert!(phone.merge(&pc));
        assert_eq!(phone.order("zh", lang_of), Some((vec![], mark(0, 30))));
        assert_eq!(phone.order("ko", lang_of).unwrap().0, v(&[&k]));
        // A device without the books keeps their places for later.
        assert!(phone.order("zh", |_| None).is_none());
    }

    #[test]
    fn reading_plan_excluded_by_lang_and_book_style_ratings_merge() {
        let b1 = "11".repeat(32);
        let b2 = "22".repeat(32);
        let mut local = ReadingPlanSync::default();
        local
            .excluded_by_lang
            .entry("ja".into())
            .or_default()
            .insert(
                b1.clone(),
                BookBoolMark {
                    value: true,
                    at: 100,
                },
            );
        let mut incoming = ReadingPlanSync::default();
        incoming
            .excluded_by_lang
            .entry("ja".into())
            .or_default()
            .insert(
                b1.clone(),
                BookBoolMark {
                    value: false,
                    at: 200,
                },
            );
        incoming
            .excluded_by_lang
            .entry("ko".into())
            .or_default()
            .insert(
                b2.clone(),
                BookBoolMark {
                    value: true,
                    at: 150,
                },
            );
        assert!(local.merge(&incoming));
        assert!(!local.excluded_by_lang["ja"][&b1].value);
        assert!(local.excluded_by_lang["ko"][&b2].value);

        let mut ratings = BookStyleRatingsSync::default();
        let mut inc_ratings = BookStyleRatingsSync::default();
        inc_ratings.books.insert(
            b1.clone(),
            BookStyleRatingSync {
                score_hundredths: 640,
                style_offset_hundredths: -120,
                updated_at: 500,
            },
        );
        assert!(ratings.merge(&inc_ratings));
        assert_eq!(ratings.books[&b1].score_hundredths, 640);
        assert_eq!(ratings.books[&b1].style_offset_hundredths, -120);
    }
}

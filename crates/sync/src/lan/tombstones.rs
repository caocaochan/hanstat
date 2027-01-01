//! What was deleted.

use super::*;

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
                Some(cur) if (rekey.at, &rekey.new_id) > (cur.at, &cur.new_id) => {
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

    /// The mark that `old_id` is another book now, while it still counts. It no
    /// longer does once a later mark leads *to* `old_id`: its first file was put
    /// back, or it was added again as a book of its own.
    fn live_rekey(&self, old_id: &str) -> Option<&RekeyTombstone> {
        let mark = self.rekeyed_books.get(old_id)?;
        let back = self
            .rekeyed_books
            .values()
            .any(|m| m.new_id == old_id && m.at > mark.at);
        (!back).then_some(mark)
    }

    /// The book that `book_id` is now, if its file was replaced: the end of the
    /// chain of marks that still count.
    pub fn resolve_rekey_target<'a>(&'a self, book_id: &'a str) -> Option<&'a str> {
        let mut cur = book_id;
        // Marks that count get later along the chain, so it can't be a circle.
        // Equal times could make one.
        for _ in 0..64 {
            match self.live_rekey(cur) {
                Some(mark) => cur = mark.new_id.as_str(),
                None => break,
            }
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
        // It had been replaced by another file. Now it is a book of its own
        // again, also on the other devices: a later mark that leads to it says
        // so in a form that every version accepts.
        if let Some(mark) = self.synced.live_rekey(book_id) {
            let at = effective_ts.max(mark.at.saturating_add(1));
            let from = crate::pake::hex_encode(&Sha256::digest(format!("added again:{book_id}")));
            let new_id = book_id.to_owned();
            self.synced
                .rekeyed_books
                .insert(from, RekeyTombstone { new_id, at });
        }
    }

    /// What book `old` is now, if its file was replaced.
    pub fn replaced_by<'a>(&'a self, old: &'a str) -> Option<&'a str> {
        let mark = self.synced.rekeyed_books.get(old)?;
        let new = self.synced.resolve_rekey_target(old)?;
        (self.added_at(old) <= mark.at).then_some(new)
    }

    /// The books whose file was replaced by another one, with what they are now.
    pub fn replaced_books(&self) -> impl Iterator<Item = (&str, &str)> {
        let marks = self.synced.rekeyed_books.keys();
        marks.filter_map(|old| Some((old.as_str(), self.replaced_by(old)?)))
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
        if now_ms == 0 {
            return;
        }
        let eff = now_ms.max(item.updated_at);
        self.record_saved_item_deleted(book_id, &item.id, eff);
        self.record_saved_item_deleted(book_id, &saved_item_fingerprint(item), eff);
        if let Some(fpp) = saved_item_passage_fingerprint(item) {
            self.record_saved_item_deleted(book_id, &fpp, eff);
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
        // Later than what happened to both files before, whatever the clock says.
        let marks = self.synced.rekeyed_books.iter();
        let before = marks.filter(|(id, m)| id.as_str() == new_id || m.new_id == old_id);
        let before = before.map(|(_, m)| m.at).max().unwrap_or(0);
        let now_ms = now_ms.max(before.saturating_add(1));
        self.record_book_deleted_all(old_id, now_ms);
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
        self.record_book_added_manual(new_id, now_ms);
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
    /// One whose file was replaced goes when its data moves to the new file,
    /// which may still be on its way.
    pub fn should_delete_local_book(&self, book_id: &str) -> bool {
        let Some(new) = self.replaced_by(book_id) else {
            return self.synced.is_book_deleted(book_id, self.added_at(book_id));
        };
        // Put back after it was deleted, by a replacement that leads to it.
        let marks = self.synced.rekeyed_books.values();
        let back = marks.filter(|m| m.new_id == new).map(|m| m.at).max();
        self.synced
            .is_book_deleted(new, self.added_at(new).max(back.unwrap_or(0)))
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

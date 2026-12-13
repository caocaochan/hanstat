//! Persistent cross-device sync tombstones, local-only ignore list, and book import timestamps.
//!
//! Stored at `%LOCALAPPDATA%\hanstat\sync-tombstones.json` (via [`crate::saver`]).
//!
//! - `synced` (`SyncTombstones`) is exchanged over both LAN sync and Dropbox sync so deletions
//!   and resets propagate across devices instead of resurrecting.
//! - `ignored_books` is strictly local to this device ("Remove from this device only"):
//!   auto-sync skips these IDs until the user manually re-imports or manually downloads them.
//! - `book_added_at` tracks when each book was imported/re-imported so re-importing a previously
//!   deleted SHA-256 cleanly supersedes older deletion tombstones.

use hanstat_reading_core::lan::{self, SyncTombstones};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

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
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl LocalSyncTombstones {
    pub fn path() -> PathBuf {
        crate::models::app_dir().join("sync-tombstones.json")
    }

    pub fn load() -> Self {
        crate::saver::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        crate::saver::write(&Self::path(), bytes)
    }

    pub fn added_at(&self, book_id: &str) -> u64 {
        self.book_added_at.get(book_id).copied().unwrap_or(0)
    }

    pub fn voice_added_at(&self, voice_id: &str) -> u64 {
        self.voice_added_at.get(voice_id).copied().unwrap_or(0)
    }

    /// Record a user-initiated custom voice save or `.voice` import (supersedes any older deletion).
    pub fn record_voice_added_manual(&mut self, voice_id: &str, now_ms: u64) {
        if !lan::is_voice_id(voice_id) {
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

    /// Record a custom voice restored from Dropbox sync while preserving the peer's `added_at`.
    pub fn record_voice_synced_import(&mut self, voice_id: &str, peer_added_at: u64) {
        if !lan::is_voice_id(voice_id) || peer_added_at == 0 {
            return;
        }
        let entry = self.voice_added_at.entry(voice_id.to_owned()).or_insert(0);
        *entry = (*entry).max(peer_added_at);
    }

    /// Record deletion of a custom voice across synced devices.
    pub fn record_voice_deleted(&mut self, voice_id: &str, now_ms: u64) {
        if !lan::is_voice_id(voice_id) || now_ms == 0 {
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
        if !lan::is_book_id(book_id) || now_ms == 0 {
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
        if !lan::is_book_id(book_id) {
            return;
        }
        self.ignored_books.insert(book_id.to_owned());
    }

    /// Record a user-initiated import or manual cloud download (clears local ignore and supersedes
    /// any older deletion tombstone for this SHA-256).
    pub fn record_book_added_manual(&mut self, book_id: &str, now_ms: u64) {
        if !lan::is_book_id(book_id) {
            return;
        }
        self.ignored_books.remove(book_id);
        let prev_del = self.synced.deleted_books.get(book_id).copied().unwrap_or(0);
        let effective_ts = now_ms.max(prev_del.saturating_add(1));
        let entry = self.book_added_at.entry(book_id.to_owned()).or_insert(0);
        *entry = (*entry).max(effective_ts);
    }

    /// Record a sync-imported book while preserving the peer's original `added_at` timestamp
    /// (so an offline deletion tombstone from a third device can still win cleanly).
    pub fn record_book_synced_import(&mut self, book_id: &str, peer_added_at: u64) {
        if !lan::is_book_id(book_id) {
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
        if !lan::is_book_id(book_id) || now_ms == 0 {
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

    /// Record deletion of a bookmark/highlight/saved passage.
    pub fn record_saved_item_deleted(&mut self, book_id: &str, item_id: &str, now_ms: u64) {
        if !lan::is_book_id(book_id)
            || item_id.trim().is_empty()
            || item_id.len() > 64
            || now_ms == 0
        {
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

    /// Record a book's read mark taken away, so a synced device that still has the
    /// mark can't bring it back (in Library or not).
    pub fn record_read_unmarked(&mut self, book_id: &str, now_ms: u64) {
        if !lan::is_book_id(book_id) || now_ms == 0 {
            return;
        }
        let entry = self
            .synced
            .unmarked_read
            .entry(book_id.to_owned())
            .or_insert(0);
        *entry = (*entry).max(now_ms);
    }

    /// Drop the read marks in `known` taken away later on some device. True if
    /// any was dropped.
    pub fn prune_unmarked_read(&self, known: &mut crate::known::Settings) -> bool {
        if self.synced.unmarked_read.is_empty() {
            return false;
        }
        let n = known.read.len();
        known
            .read
            .retain(|b| !self.synced.is_read_unmarked(&b.id, b.read));
        known.read.len() != n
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

    /// Merge incoming synced tombstones. Returns `true` if our stored tombstones changed.
    pub fn merge_remote(&mut self, incoming: &SyncTombstones) -> bool {
        self.synced.merge(incoming)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(ch: char) -> String {
        std::iter::repeat_n(ch, 64).collect()
    }

    #[test]
    fn delete_all_and_reimport_supersedes_tombstone() {
        let mut store = LocalSyncTombstones::default();
        let b = id('a');
        store.record_book_deleted_all(&b, 1_000);
        assert!(store.is_auto_download_suppressed(&b, 0));
        assert!(store.is_auto_download_suppressed(&b, 999));
        assert!(store.should_delete_local_book(&b));

        // Peer re-imported at 2_000 -> no longer suppressed.
        assert!(!store.is_auto_download_suppressed(&b, 2_000));

        // Manual re-import locally sets added_at > 1_000 so local book is kept.
        store.record_book_added_manual(&b, 2_000);
        assert!(!store.should_delete_local_book(&b));
        assert_eq!(store.added_at(&b), 2_000);
    }

    #[test]
    fn local_only_delete_suppresses_auto_download_without_syncing_tombstone() {
        let mut store = LocalSyncTombstones::default();
        let b = id('b');
        store.record_book_deleted_local(&b);
        assert!(store.synced.is_empty());
        assert!(store.is_auto_download_suppressed(&b, 0));
        assert!(store.is_auto_download_suppressed(&b, 9_999_999));

        // Manual re-import clears local ignore.
        store.record_book_added_manual(&b, 5_000);
        assert!(!store.is_auto_download_suppressed(&b, 5_000));
    }

    #[test]
    fn saved_item_and_reset_tombstones_merge_lww() {
        let mut a = LocalSyncTombstones::default();
        let mut b = LocalSyncTombstones::default();
        let book = id('c');
        a.record_book_reset(&book, 1_000);
        b.record_book_reset(&book, 2_500);
        b.record_stats_reset(3_000);
        b.record_saved_item_deleted(&book, "bm-1", 4_000);

        assert!(a.merge_remote(&b.synced));
        assert_eq!(a.synced.book_resets.get(&book), Some(&2_500));
        assert_eq!(a.synced.stats_reset_at, 3_000);
        assert_eq!(a.synced.session_cutoff_ms(&book), 3_000);
        assert!(a.synced.is_saved_item_deleted(&book, "bm-1", 0));
        assert!(a.synced.is_saved_item_deleted(&book, "bm-1", 4_000));
        assert!(!a.synced.is_saved_item_deleted(&book, "bm-1", 4_001));
    }

    #[test]
    fn unmarked_read_drops_older_marks_and_a_later_mark_wins() {
        let book = id('d');
        let mark = |read: u64| crate::known::ReadBook {
            id: book.clone(),
            title: "Gone from the Library".into(),
            read,
            ..Default::default()
        };
        // Marked at 10 s, unmarked at 10.5 s (same second) on another device.
        let mut phone = LocalSyncTombstones::default();
        phone.record_read_unmarked(&book, 10_500);
        let mut desktop = LocalSyncTombstones::default();
        assert!(desktop.merge_remote(&phone.synced));
        assert!(
            !desktop.merge_remote(&phone.synced),
            "merging again changes nothing"
        );

        let mut known = crate::known::Settings::default();
        known.set_read(mark(10));
        assert!(desktop.prune_unmarked_read(&mut known));
        assert!(known.read.is_empty());
        assert!(!desktop.prune_unmarked_read(&mut known));

        // Marking it again, even within the same second, survives the tombstone.
        let again = desktop.synced.read_mark_secs(&book, 10);
        assert_eq!(again, 11);
        known.set_read(mark(again));
        assert!(!desktop.prune_unmarked_read(&mut known));
        assert_eq!(known.read.len(), 1);
        assert_eq!(desktop.synced.read_mark_secs(&id('e'), 10), 10);

        // Invalid ids are never recorded.
        desktop.record_read_unmarked("not-a-hash", 1);
        assert!(!desktop.synced.unmarked_read.contains_key("not-a-hash"));
        assert!(lan::validate_tombstones(&desktop.synced).is_ok());
    }

    #[test]
    fn voice_tombstone_deletes_and_reimport_supersedes() {
        let mut store = LocalSyncTombstones::default();
        let vid = "a".repeat(32);
        store.record_voice_deleted(&vid, 5_000);
        assert!(store.should_delete_local_voice(&vid));
        assert!(store.is_voice_download_suppressed(&vid, 0));
        assert!(store.is_voice_download_suppressed(&vid, 4_999));
        assert!(!store.is_voice_download_suppressed(&vid, 6_000));

        // Manually re-importing the same voice later supersedes the deletion tombstone.
        store.record_voice_added_manual(&vid, 6_000);
        assert!(!store.should_delete_local_voice(&vid));
        assert_eq!(store.voice_added_at(&vid), 6_000);
    }
}

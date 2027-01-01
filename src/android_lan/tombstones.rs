//! Persistent cross-device sync tombstones, local-only ignore list, and book import timestamps.
//!
//! Stored at `%LOCALAPPDATA%\hanstat\sync-tombstones.json` (via [`crate::saver`]).
//! The tombstone state and LWW merge rules live in [`hanstat_sync::lan::LocalSyncTombstones`].

use hanstat_sync::lan::LocalSyncTombstones as CoreLocalSyncTombstones;
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static TOMBSTONES_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TOMBSTONES_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct LocalSyncTombstones(pub CoreLocalSyncTombstones);

impl Deref for LocalSyncTombstones {
    type Target = CoreLocalSyncTombstones;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for LocalSyncTombstones {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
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
        let _g = lock();
        crate::saver::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let _g = lock();
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        crate::saver::write(&Self::path(), bytes)
    }

    /// Atomically load, mutate, and persist tombstones under a process-wide lock
    /// so background sync threads and foreground UI edits can never clobber each other.
    pub fn update<R>(f: impl FnOnce(&mut Self) -> R) -> Result<R, String> {
        let _g = lock();
        let mut state: Self = crate::saver::load_json(&Self::path()).unwrap_or_default();
        let before = state.clone();
        let res = f(&mut state);
        if state != before {
            state.synced.prune_to_limit();
            let bytes = serde_json::to_vec(&state).map_err(|e| e.to_string())?;
            crate::saver::write(&Self::path(), bytes)?;
        }
        Ok(res)
    }

    /// Drop the read marks in `known` taken away later on some device. True if
    /// any was dropped.
    pub fn prune_unmarked_read(&self, known: &mut crate::known::Settings) -> bool {
        if self.synced.unmarked_read.is_empty() {
            return false;
        }
        let n = known.read.len();
        let mut removed = std::collections::BTreeSet::new();
        known.read.retain(|b| {
            let drop = self.synced.is_read_unmarked(&b.id, b.read);
            if drop && !b.no_words {
                removed.insert(b.lang());
            }
            !drop
        });
        for lang in removed {
            known.set_across_snapshot(lang, Default::default());
        }
        known.read.len() != n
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
        assert!(hanstat_sync::lan::validate_tombstones(&desktop.synced).is_ok());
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

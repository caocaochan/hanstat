//! Desktop storage and idempotent merging for per-book saved passages,
//! bookmarks, and private notes shared with Android over LAN sync.

use hanstat_reading_core::lan::{self, SavedItem};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static SAVED_ITEMS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub fn lock() -> std::sync::MutexGuard<'static, ()> {
    SAVED_ITEMS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn book_path(book_id: &str) -> PathBuf {
    hanstat::models::app_dir()
        .join("saved-items")
        .join(format!("{book_id}.json"))
}

pub fn load_book(book_id: &str) -> Vec<SavedItem> {
    if !lan::is_book_id(book_id) {
        return Vec::new();
    }
    let _g = lock();
    hanstat::saver::load_json::<Vec<SavedItem>>(&book_path(book_id)).unwrap_or_default()
}

/// Atomically write a book's saved items under the shared saved-items lock.
pub fn write_book(book_id: &str, items: &[SavedItem]) -> Result<(), String> {
    if !lan::is_book_id(book_id) {
        return Err("Invalid book identifier for saved items.".into());
    }
    let _g = lock();
    let path = book_path(book_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let data = serde_json::to_vec(items).map_err(|e| e.to_string())?;
    hanstat::saver::write(&path, data)
}

/// Migrate saved items from `old_id` to `new_id` (remapping chapter spine indices)
/// when a book is rebuilt/rekeyed in place.
pub fn rekey_book(old_id: &str, new_id: &str, spine_map: &[u32]) -> Result<bool, String> {
    if !lan::is_book_id(old_id) || !lan::is_book_id(new_id) || old_id == new_id {
        return Ok(false);
    }
    let _g = lock();
    let old_path = book_path(old_id);
    if !old_path.is_file() {
        return Ok(false);
    }
    let mut old_items = hanstat::saver::load_json::<Vec<SavedItem>>(&old_path).unwrap_or_default();
    if old_items.is_empty() {
        let _ = std::fs::remove_file(&old_path);
        return Ok(false);
    }
    for item in &mut old_items {
        item.spine = spine_map
            .get(item.spine as usize)
            .copied()
            .unwrap_or(item.spine);
    }
    let new_path = book_path(new_id);
    let mut target = hanstat::saver::load_json::<Vec<SavedItem>>(&new_path).unwrap_or_default();
    let changed = merge_into(&mut target, &old_items);
    if changed || !new_path.is_file() {
        if let Some(parent) = new_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let data = serde_json::to_vec(&target).map_err(|e| e.to_string())?;
        hanstat::saver::write(&new_path, data)?;
    }
    let _ = std::fs::remove_file(&old_path);
    Ok(true)
}

/// Merge `incoming` items into `existing` idempotently (matching by `id` or
/// identical `(spine, start, end, passage)`), applying LWW deletion tombstones
/// and note-edit timestamps. Returns whether `existing` changed.
pub fn merge_into_with_tombstones(
    existing: &mut Vec<SavedItem>,
    incoming: &[SavedItem],
    deleted: Option<&BTreeMap<String, u64>>,
) -> bool {
    lan::merge_saved_items(existing, incoming, deleted)
}

/// Merge `incoming` items into `existing` idempotently without deletion tombstones.
pub fn merge_into(existing: &mut Vec<SavedItem>, incoming: &[SavedItem]) -> bool {
    merge_into_with_tombstones(existing, incoming, None)
}

pub fn merge_book(book_id: &str, incoming: &[SavedItem]) -> Result<bool, String> {
    merge_book_with_tombstones(book_id, incoming, None)
}

pub fn merge_book_with_tombstones(
    book_id: &str,
    incoming: &[SavedItem],
    deleted: Option<&BTreeMap<String, u64>>,
) -> Result<bool, String> {
    if !lan::is_book_id(book_id) {
        return Err("Invalid book identifier for saved items.".into());
    }
    let _g = lock();
    let path = book_path(book_id);
    let mut existing = hanstat::saver::load_json::<Vec<SavedItem>>(&path).unwrap_or_default();
    if merge_into_with_tombstones(&mut existing, incoming, deleted) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let data = serde_json::to_vec(&existing).map_err(|e| e.to_string())?;
        hanstat::saver::write(&path, data)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Prune deleted saved items for `book_id` based on LWW tombstones.
pub fn prune_deleted(book_id: &str, deleted: &BTreeMap<String, u64>) -> Result<bool, String> {
    if deleted.is_empty() {
        return Ok(false);
    }
    merge_book_with_tombstones(book_id, &[], Some(deleted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_is_idempotent_and_fills_blank_notes() {
        let a = SavedItem {
            id: "id-1".into(),
            spine: 0,
            start: 10,
            end: 20,
            passage: Some("渡口就只剩下".into()),
            note: String::new(),
            updated_at: 0,
        };
        let b = SavedItem {
            id: "id-2".into(),
            spine: 1,
            start: 5,
            end: 5,
            passage: None,
            note: "chapter 2 bookmark".into(),
            updated_at: 0,
        };
        let mut items = vec![a.clone()];
        assert!(!merge_into(&mut items, std::slice::from_ref(&a)));
        assert_eq!(items.len(), 1);

        let a_with_note = SavedItem {
            note: "river ferry".into(),
            ..a
        };
        assert!(merge_into(&mut items, &[a_with_note.clone(), b.clone()]));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].note, "river ferry");
        assert_eq!(items[1].id, "id-2");

        // Replaying the same batch is a no-op.
        assert!(!merge_into(&mut items, &[a_with_note, b]));
        assert_eq!(items.len(), 2);

        // Tombstone deletes item and suppresses resurrection.
        let mut deleted = BTreeMap::new();
        deleted.insert("id-1".to_owned(), 5_000);
        assert!(merge_into_with_tombstones(&mut items, &[], Some(&deleted)));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "id-2");

        let stale_reappear = SavedItem {
            id: "id-1".into(),
            spine: 0,
            start: 10,
            end: 20,
            passage: Some("渡口就只剩下".into()),
            note: "old".into(),
            updated_at: 4_000,
        };
        assert!(!merge_into_with_tombstones(
            &mut items,
            &[stale_reappear],
            Some(&deleted)
        ));
        assert_eq!(items.len(), 1);

        // Newer note edit updates existing item's note.
        let edited_b = SavedItem {
            id: "id-2".into(),
            spine: 1,
            start: 5,
            end: 5,
            passage: None,
            note: "updated note".into(),
            updated_at: 6_000,
        };
        assert!(merge_into_with_tombstones(
            &mut items,
            &[edited_b],
            Some(&deleted)
        ));
        assert_eq!(items[0].note, "updated note");
    }
}

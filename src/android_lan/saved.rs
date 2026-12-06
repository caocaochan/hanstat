//! Desktop storage and idempotent merging for per-book saved passages,
//! bookmarks, and private notes shared with Android over LAN sync.

use hanstat_reading_core::lan::{self, SavedItem};
use std::path::PathBuf;

fn book_path(book_id: &str) -> PathBuf {
    hanstat::models::app_dir()
        .join("saved-items")
        .join(format!("{book_id}.json"))
}

pub(super) fn load_book(book_id: &str) -> Vec<SavedItem> {
    if !lan::is_book_id(book_id) {
        return Vec::new();
    }
    hanstat::saver::load_json::<Vec<SavedItem>>(&book_path(book_id)).unwrap_or_default()
}

/// Merge `incoming` items into `existing` idempotently (matching by `id` or
/// identical `(spine, start, end, passage)`). Returns whether `existing` changed.
pub(super) fn merge_into(existing: &mut Vec<SavedItem>, incoming: &[SavedItem]) -> bool {
    let mut changed = false;
    for item in incoming {
        if let Some(prev) = existing.iter_mut().find(|cur| {
            cur.id == item.id
                || (cur.spine == item.spine
                    && cur.start == item.start
                    && cur.end == item.end
                    && cur.passage == item.passage)
        }) {
            if prev.note.trim().is_empty() && !item.note.trim().is_empty() {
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

pub(super) fn merge_book(book_id: &str, incoming: &[SavedItem]) -> Result<bool, String> {
    if !lan::is_book_id(book_id) {
        return Err("Invalid book identifier for saved items.".into());
    }
    let path = book_path(book_id);
    let mut existing = hanstat::saver::load_json::<Vec<SavedItem>>(&path).unwrap_or_default();
    if merge_into(&mut existing, incoming) {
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
        };
        let b = SavedItem {
            id: "id-2".into(),
            spine: 1,
            start: 5,
            end: 5,
            passage: None,
            note: "chapter 2 bookmark".into(),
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
    }
}

//! Storage usage, unused-media cleanup, and complete deletion of Review data.
//!
//! Works even when Review is turned off (without opening or creating any file
//! when no Review files exist on disk).

use crate::Result;
use crate::desk::Places;
use crate::media;
use crate::store::{Store, now_ms};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Grace period so media added for an in-progress card/import is never removed.
const UNUSED_GRACE_MS: i64 = 60_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageSummary {
    pub exists: bool,
    pub cards_db_bytes: u64,
    pub notes: u32,
    pub cards: u32,
    pub reviews: u32,
    pub media_files: u32,
    pub media_bytes: u64,
    pub backup_files: u32,
    pub backup_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedMedia {
    pub files: u32,
    pub bytes: u64,
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| if m.is_file() { m.len() } else { 0 })
}

fn dir_stats(dir: &Path) -> (u32, u64) {
    let mut files = 0u32;
    let mut bytes = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let (f, b) = dir_stats(&entry.path());
            files = files.saturating_add(f);
            bytes = bytes.saturating_add(b);
        } else if ft.is_file() {
            files = files.saturating_add(1);
            bytes = bytes.saturating_add(entry.metadata().map_or(0, |m| m.len()));
        }
    }
    (files, bytes)
}

fn side_path(base: &Path, suffix: &str) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Measures all Review files on disk without creating `review.db`.
pub fn summary(places: &Places) -> StorageSummary {
    let db_exists = places.cards.is_file();
    let cards_db_bytes = file_len(&places.cards)
        + file_len(&side_path(&places.cards, "-wal"))
        + file_len(&side_path(&places.cards, "-shm"));
    let (media_files, media_bytes) = dir_stats(&places.media);
    let (backup_files, backup_bytes) = dir_stats(&places.backups);
    let work_bytes = dir_stats(&places.work).1;
    let exists = db_exists
        || places.media.exists()
        || places.backups.exists()
        || cards_db_bytes > 0
        || media_files > 0
        || backup_files > 0;
    let (notes, cards, reviews) = if db_exists {
        read_counts(&places.cards).unwrap_or((0, 0, 0))
    } else {
        (0, 0, 0)
    };
    let total_bytes = cards_db_bytes
        .saturating_add(media_bytes)
        .saturating_add(backup_bytes)
        .saturating_add(work_bytes);
    StorageSummary {
        exists,
        cards_db_bytes,
        notes,
        cards,
        reviews,
        media_files,
        media_bytes,
        backup_files,
        backup_bytes,
        total_bytes,
    }
}

fn read_counts(path: &Path) -> Result<(u32, u32, u32)> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    let count = |t: &str| {
        db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| {
            r.get::<_, u32>(0)
        })
    };
    Ok((count("notes")?, count("cards")?, count("reviews")?))
}

/// Counts media files no note, template, or undo step references.
pub fn find_unused_media(db: &Connection) -> Result<UnusedMedia> {
    let before = now_ms().saturating_sub(UNUSED_GRACE_MS);
    let items = media::unused(db, before)?;
    Ok(UnusedMedia {
        files: items.len() as u32,
        bytes: items.iter().map(|s| s.size).sum(),
    })
}

/// Deletes unused media files from disk and the `media` table.
pub fn remove_unused_media(store: &mut Store, media_dir: &Path) -> Result<UnusedMedia> {
    let before = now_ms().saturating_sub(UNUSED_GRACE_MS);
    let (files, bytes) = store.quietly(|act| media::delete_unused(act, media_dir, before))?;
    Ok(UnusedMedia { files, bytes })
}

/// Deletes `review.db`, its WAL/SHM journals, `review-media/`, `review-backups/`,
/// and `review-work/`. Any open [`crate::desk::Desk`] MUST be dropped first.
pub fn delete_all(places: &Places) -> Result<()> {
    for p in [
        places.cards.clone(),
        side_path(&places.cards, "-wal"),
        side_path(&places.cards, "-shm"),
    ] {
        match fs::remove_file(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    for d in [&places.media, &places.backups, &places.work] {
        match fs::remove_dir_all(d) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    Ok(())
}

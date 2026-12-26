//! UniFFI bindings for M10: Review sync (LAN & Dropbox), backup/restore, and storage.

use crate::ReaderError;
use hanstat_review::desk::Places;
use hanstat_review::storage;
use hanstat_review::sync::{self, DEFAULT_REVIEWS_PER_PACK, ReviewBucket};
use hanstat_review::{Store, backup};
use std::path::Path;

fn fail(e: impl std::fmt::Display) -> ReaderError {
    ReaderError::Open {
        detail: e.to_string(),
    }
}

fn open_store(dir: &str) -> Result<(Places, Store), ReaderError> {
    let places = Places::within(Path::new(dir));
    if let Some(parent) = places.cards.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let store = Store::open(&places.cards).map_err(fail)?;
    Ok((places, store))
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReviewLanLocal {
    pub hello_json: String,
    pub state_zst: Vec<u8>,
    pub device: String,
    pub buckets_json: String,
    pub media_json: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReviewCloudPlan {
    pub device: String,
    pub my_state_name: String,
    pub seen_packs: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReviewCloudPackUpload {
    pub name: String,
    pub bytes: Vec<u8>,
    pub ids_json: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReviewCloudUploads {
    pub state_name: Option<String>,
    pub state_fp: Option<String>,
    pub state_bytes: Option<Vec<u8>>,
    pub packs: Vec<ReviewCloudPackUpload>,
}

// --- Storage & Backup ---

#[uniffi::export]
pub fn review_storage_summary_json(dir: String) -> Result<String, ReaderError> {
    let places = Places::within(Path::new(&dir));
    let sum = storage::summary(&places);
    serde_json::to_string(&sum).map_err(fail)
}

#[uniffi::export]
pub fn review_find_unused_media_json(dir: String) -> Result<String, ReaderError> {
    let places = Places::within(Path::new(&dir));
    if !places.cards.is_file() {
        return serde_json::to_string(&storage::UnusedMedia::default()).map_err(fail);
    }
    let db = Store::reader(&places.cards).map_err(fail)?;
    let unused = storage::find_unused_media(&db).map_err(fail)?;
    serde_json::to_string(&unused).map_err(fail)
}

#[uniffi::export]
pub fn review_remove_unused_media_json(dir: String) -> Result<String, ReaderError> {
    let places = Places::within(Path::new(&dir));
    if !places.cards.is_file() {
        return serde_json::to_string(&storage::UnusedMedia::default()).map_err(fail);
    }
    let mut store = Store::open(&places.cards).map_err(fail)?;
    let removed = storage::remove_unused_media(&mut store, &places.media).map_err(fail)?;
    serde_json::to_string(&removed).map_err(fail)
}

#[uniffi::export]
pub fn review_delete_all(dir: String) -> Result<(), ReaderError> {
    let places = Places::within(Path::new(&dir));
    storage::delete_all(&places).map_err(fail)
}

/// Writes a compressed copy of `review.db` to `to_zst` if `review.db` exists.
#[uniffi::export]
pub fn review_backup_export(dir: String, to_zst: String) -> Result<bool, ReaderError> {
    let places = Places::within(Path::new(&dir));
    if !places.cards.is_file() {
        return Ok(false);
    }
    let db = Store::reader(&places.cards).map_err(fail)?;
    backup::write_zst(&db, Path::new(&to_zst)).map_err(fail)?;
    Ok(true)
}

/// Lists local automatic `review-backups/` copies (newest first) as JSON.
#[uniffi::export]
pub fn review_backup_list_json(dir: String) -> Result<String, ReaderError> {
    let places = Places::within(Path::new(&dir));
    let copies = backup::list(&places.backups).map_err(fail)?;
    let arr: Vec<serde_json::Value> = copies
        .into_iter()
        .map(|c| {
            let name = c
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            serde_json::json!({
                "path": c.path.to_string_lossy(),
                "name": name,
                "at": c.at,
                "why": c.why,
                "size": c.size,
            })
        })
        .collect();
    serde_json::to_string(&arr).map_err(fail)
}

/// Restores or merges a `.db.zst` backup into `dir/review.db`.
#[uniffi::export]
pub fn review_backup_restore(
    dir: String,
    from_zst: String,
    replace: bool,
) -> Result<(), ReaderError> {
    let from = Path::new(&from_zst);
    if !from.is_file() {
        return Ok(());
    }
    let (places, mut store) = open_store(&dir)?;
    if replace {
        store.restore(from, &places.backups).map_err(fail)?;
    } else {
        std::fs::create_dir_all(&places.work).map_err(fail)?;
        let _ = backup::keep(&store, &places.backups, "restore");
        backup::with_opened(from, &places.work, |other| {
            sync::merge_from_db(&mut store, other)
        })
        .map_err(fail)?;
    }
    Ok(())
}

// --- LAN Sync ---

#[uniffi::export]
pub fn review_lan_prepare(dir: String, sync_media: bool) -> Result<ReviewLanLocal, ReaderError> {
    let (places, mut store) = open_store(&dir)?;
    let dev = sync::device_id(&mut store).map_err(fail)?;
    let state = sync::export_state(&store, &dev).map_err(fail)?;
    let state_zst = sync::encode_state(&state).map_err(fail)?;
    let buckets = sync::review_buckets(&store).map_err(fail)?;
    let media = if sync_media {
        sync::list_media(&store, &places.media).map_err(fail)?
    } else {
        vec![]
    };
    let hello = serde_json::json!({
        "kind": "review_hello",
        "device": dev,
        "buckets": buckets,
        "media": media,
    });
    Ok(ReviewLanLocal {
        hello_json: hello.to_string(),
        state_zst,
        device: dev,
        buckets_json: serde_json::to_string(&buckets).map_err(fail)?,
        media_json: serde_json::to_string(&media).map_err(fail)?,
    })
}

#[uniffi::export]
pub fn review_lan_export_packs(
    dir: String,
    device: String,
    local_buckets_json: String,
    peer_buckets_json: String,
) -> Result<Vec<Vec<u8>>, ReaderError> {
    let (_places, store) = open_store(&dir)?;
    let local: Vec<ReviewBucket> = serde_json::from_str(&local_buckets_json).map_err(fail)?;
    let peer: Vec<ReviewBucket> = serde_json::from_str(&peer_buckets_json).map_err(fail)?;
    let diff = sync::diff_buckets(&local, &peer);
    let packs = sync::export_reviews_in_buckets(&store, &device, &diff, DEFAULT_REVIEWS_PER_PACK)
        .map_err(fail)?;
    packs
        .iter()
        .map(|p| sync::encode_reviews(p).map_err(fail))
        .collect()
}

#[uniffi::export]
pub fn review_lan_merge(
    dir: String,
    peer_state_zst: Vec<u8>,
    incoming_packs_zst: Vec<Vec<u8>>,
) -> Result<String, ReaderError> {
    let (_places, mut store) = open_store(&dir)?;
    let state = sync::decode_state(&peer_state_zst).map_err(fail)?;
    let mut packs = Vec::with_capacity(incoming_packs_zst.len());
    for raw in &incoming_packs_zst {
        packs.push(sync::decode_reviews(raw).map_err(fail)?);
    }
    let refs: Vec<(Option<&str>, &sync::ReviewPack)> = packs.iter().map(|p| (None, p)).collect();
    let stats = sync::merge_all(&mut store, &[state], &refs).map_err(fail)?;
    let total = (stats.decks
        + stats.kinds
        + stats.notes
        + stats.cards
        + stats.reviews
        + stats.params
        + stats.deleted) as u32;
    Ok(serde_json::json!({
        "total": total,
        "any": stats.any(),
        "reviews": stats.reviews,
        "cards": stats.cards,
        "notes": stats.notes,
        "undo_dropped": stats.undo_dropped,
    })
    .to_string())
}

// --- Dropbox Cloud Sync ---

#[uniffi::export]
pub fn review_cloud_plan(dir: String) -> Result<ReviewCloudPlan, ReaderError> {
    let (_places, mut store) = open_store(&dir)?;
    let dev = sync::device_id(&mut store).map_err(fail)?;
    let seen: Vec<String> = sync::seen_packs(&store)
        .map_err(fail)?
        .into_iter()
        .collect();
    Ok(ReviewCloudPlan {
        my_state_name: format!("state-{dev}.zst"),
        device: dev,
        seen_packs: seen,
    })
}

#[uniffi::export]
pub fn review_cloud_apply(
    dir: String,
    state_blobs: Vec<Vec<u8>>,
    pack_names: Vec<String>,
    pack_blobs: Vec<Vec<u8>>,
) -> Result<String, ReaderError> {
    if pack_names.len() != pack_blobs.len() {
        return Err(fail("Mismatched review pack names and blobs."));
    }
    let (_places, mut store) = open_store(&dir)?;
    let mut states = Vec::with_capacity(state_blobs.len());
    for raw in &state_blobs {
        states.push(sync::decode_state(raw).map_err(fail)?);
    }
    let mut packs = Vec::with_capacity(pack_blobs.len());
    for (name, raw) in pack_names.iter().zip(&pack_blobs) {
        packs.push((name.as_str(), sync::decode_reviews(raw).map_err(fail)?));
    }
    let refs: Vec<(Option<&str>, &sync::ReviewPack)> =
        packs.iter().map(|(n, p)| (Some(*n), p)).collect();
    let stats = sync::merge_all(&mut store, &states, &refs).map_err(fail)?;
    let total = (stats.decks
        + stats.kinds
        + stats.notes
        + stats.cards
        + stats.reviews
        + stats.params
        + stats.deleted) as u32;
    Ok(serde_json::json!({
        "total": total,
        "any": stats.any(),
        "reviews": stats.reviews,
        "cards": stats.cards,
        "notes": stats.notes,
        "undo_dropped": stats.undo_dropped,
    })
    .to_string())
}

#[uniffi::export]
pub fn review_cloud_prepare_uploads(
    dir: String,
    own_state_exists: bool,
) -> Result<ReviewCloudUploads, ReaderError> {
    let (_places, mut store) = open_store(&dir)?;
    let dev = sync::device_id(&mut store).map_err(fail)?;
    let local_state = sync::export_state(&store, &dev).map_err(fail)?;
    let fp = sync::state_fingerprint(&local_state).map_err(fail)?;
    let prev_fp = sync::last_state_fingerprint(&store).map_err(fail)?;
    let (state_name, state_fp, state_bytes) =
        if !own_state_exists || prev_fp.as_deref() != Some(fp.as_str()) {
            (
                Some(format!("state-{dev}.zst")),
                Some(fp),
                Some(sync::encode_state(&local_state).map_err(fail)?),
            )
        } else {
            (None, None, None)
        };
    let packs = sync::build_unpacked_review_packs(&store, &dev, DEFAULT_REVIEWS_PER_PACK)
        .map_err(fail)?
        .into_iter()
        .map(|p| {
            Ok(ReviewCloudPackUpload {
                name: p.name,
                bytes: p.bytes,
                ids_json: serde_json::to_string(&p.review_ids).map_err(fail)?,
            })
        })
        .collect::<Result<Vec<_>, ReaderError>>()?;
    Ok(ReviewCloudUploads {
        state_name,
        state_fp,
        state_bytes,
        packs,
    })
}

#[uniffi::export]
pub fn review_cloud_mark_state_uploaded(dir: String, fp: String) -> Result<(), ReaderError> {
    let (_places, mut store) = open_store(&dir)?;
    sync::set_last_state_fingerprint(&mut store, &fp).map_err(fail)
}

#[uniffi::export]
pub fn review_cloud_mark_pack_uploaded(
    dir: String,
    name: String,
    device: String,
    ids_json: String,
) -> Result<(), ReaderError> {
    let (_places, mut store) = open_store(&dir)?;
    let ids: Vec<i64> = serde_json::from_str(&ids_json).map_err(fail)?;
    sync::mark_pack_uploaded(&mut store, &name, &device, &ids).map_err(fail)
}

// --- Media ---

#[uniffi::export]
pub fn review_media_list_json(dir: String) -> Result<String, ReaderError> {
    let (places, store) = open_store(&dir)?;
    let items = sync::list_media(&store, &places.media).map_err(fail)?;
    serde_json::to_string(&items).map_err(fail)
}

#[uniffi::export]
pub fn review_media_needed(dir: String) -> Result<Vec<String>, ReaderError> {
    let (places, store) = open_store(&dir)?;
    sync::needed_media(&store, &places.media).map_err(fail)
}

#[uniffi::export]
pub fn review_media_read(dir: String, hash: String) -> Result<Option<Vec<u8>>, ReaderError> {
    let places = Places::within(Path::new(&dir));
    sync::read_media_bytes(&places.media, &hash).map_err(fail)
}

#[uniffi::export]
pub fn review_media_store(
    dir: String,
    hash: String,
    ending: String,
    bytes: Vec<u8>,
) -> Result<bool, ReaderError> {
    let (places, mut store) = open_store(&dir)?;
    sync::store_media_bytes(&mut store, &places.media, &hash, &ending, &bytes).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_sync_backup_and_storage_bindings_round_trip() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let sa = dir_a.path().to_string_lossy().into_owned();
        let sb = dir_b.path().to_string_lossy().into_owned();

        // Storage summary on empty folder reports exists=false without creating review.db.
        let sum0: storage::StorageSummary =
            serde_json::from_str(&review_storage_summary_json(sa.clone()).unwrap()).unwrap();
        assert!(!sum0.exists);
        assert!(!dir_a.path().join("review.db").exists());

        // Seed a card in A and test LAN + backup bindings.
        {
            let (_, mut store) = open_store(&sa).unwrap();
            store
                .quietly(|act| {
                    let deck =
                        act.add_deck("Deck", None, Some(hanstat_reading_core::lang::Lang::Zh))?;
                    let kind = hanstat_review::own::Own::Word.ready(act)?;
                    let note = hanstat_review::store::Note::new(
                        kind.id,
                        Some(hanstat_reading_core::lang::Lang::Zh),
                        vec![
                            "风".into(),
                            "fēng".into(),
                            "wind".into(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ],
                    );
                    act.put_note(note.clone())?;
                    act.put_card(&hanstat_review::store::Card::new(note.id, 0, deck.id))?;
                    Ok(())
                })
                .unwrap();
        }

        let lan_a = review_lan_prepare(sa.clone(), false).unwrap();
        let merged: serde_json::Value =
            serde_json::from_str(&review_lan_merge(sb.clone(), lan_a.state_zst, vec![]).unwrap())
                .unwrap();
        assert_eq!(merged["cards"], 1);

        let bak = dir_a.path().join("review.db.zst");
        assert!(review_backup_export(sa.clone(), bak.to_string_lossy().into_owned()).unwrap());
        let dir_c = tempfile::tempdir().unwrap();
        let sc = dir_c.path().to_string_lossy().into_owned();
        review_backup_restore(sc.clone(), bak.to_string_lossy().into_owned(), true).unwrap();
        let sum_c: storage::StorageSummary =
            serde_json::from_str(&review_storage_summary_json(sc.clone()).unwrap()).unwrap();
        assert!(sum_c.exists);
        assert_eq!(sum_c.cards, 1);

        review_delete_all(sc.clone()).unwrap();
        let sum_after: storage::StorageSummary =
            serde_json::from_str(&review_storage_summary_json(sc).unwrap()).unwrap();
        assert!(!sum_after.exists);
    }
}

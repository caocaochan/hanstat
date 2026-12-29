//! UniFFI bindings for M10: Review sync (LAN & Dropbox), backup/restore, and storage.

use crate::ReaderError;
use crate::dropbox::Dropbox;
use crate::sync_files::SyncCloudError;
use hanstat_dict::cloud::Cloud;
use hanstat_review::desk::Places;
use hanstat_review::storage;
use hanstat_review::sync;
use hanstat_review::{Store, backup};
use hanstat_sync::dropbox::{REVIEW_FOLDER, REVIEW_MEDIA_FOLDER};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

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

// --- Sync ---

/// What a sync of the review cards did. `problems`: what was left out.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReviewSynced {
    pub items: u32,
    pub media: u32,
    pub problems: Vec<String>,
}

/// The connection to the computer, which is in Kotlin.
#[uniffi::export(with_foreign)]
pub trait LanPipe: Send + Sync {
    /// Exactly `bytes` bytes.
    fn read(&self, bytes: u32) -> Result<Vec<u8>, SyncCloudError>;
    /// Whole messages. Nothing else may come between them.
    fn write(&self, bytes: Vec<u8>) -> Result<(), SyncCloudError>;
}

pub(crate) struct Stream<'a> {
    pub pipe: &'a dyn LanPipe,
    pub out: Vec<u8>,
}

impl Read for Stream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(1 << 20);
        let bytes = self.pipe.read(want as u32).map_err(io::Error::other)?;
        if bytes.len() != want {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf[..want].copy_from_slice(&bytes);
        Ok(want)
    }
}

impl Write for Stream<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.out.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// The phone says every few seconds that it is still there. So a message
    /// goes out in one piece.
    fn flush(&mut self) -> io::Result<()> {
        let bytes = std::mem::take(&mut self.out);
        self.pipe.write(bytes).map_err(io::Error::other)
    }
}

/// The phone's side of the exchange with a computer. An error: the connection
/// is broken.
#[uniffi::export]
pub fn review_sync_lan(
    dir: String,
    mask: u8,
    pipe: Arc<dyn LanPipe>,
) -> Result<ReviewSynced, ReaderError> {
    let places = Places::within(Path::new(&dir));
    let mut stream = Stream {
        pipe: &*pipe,
        out: Vec::new(),
    };
    let out = sync::exchange_lan_at(&places, mask, false, &mut stream).map_err(fail)?;
    Ok(ReviewSynced {
        items: out.total_items(),
        media: out.media_downloaded as u32,
        problems: out.problems,
    })
}

#[uniffi::export]
pub fn review_sync_cloud(
    dir: String,
    dropbox: Arc<Dropbox>,
    media: bool,
) -> Result<ReviewSynced, ReaderError> {
    let (places, mut store) = open_store(&dir)?;
    let client = &dropbox.client;
    let out = sync::sync_cloud_with(
        &mut store,
        &places.media,
        REVIEW_FOLDER,
        REVIEW_MEDIA_FOLDER,
        media,
        |dir| Ok(client.list(dir)?.into_iter().map(|f| f.path).collect()),
        |path, max| client.get(path, max),
        |path, bytes| client.put(path, bytes),
    )
    .map_err(fail)?;
    let received = out.total_items();
    let state = u32::from(received == 0 && out.uploaded_state);
    Ok(ReviewSynced {
        items: received + state + out.uploaded_packs as u32,
        media: (out.media_downloaded + out.media_uploaded) as u32,
        problems: out.problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    struct Tcp(TcpStream);

    impl LanPipe for Tcp {
        fn read(&self, bytes: u32) -> Result<Vec<u8>, SyncCloudError> {
            let mut out = vec![0; bytes as usize];
            (&self.0).read_exact(&mut out).unwrap();
            Ok(out)
        }

        fn write(&self, bytes: Vec<u8>) -> Result<(), SyncCloudError> {
            (&self.0).write_all(&bytes).unwrap();
            Ok(())
        }
    }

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

        // The computer's side of a sync, over a real connection.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let places = Places::within(dir_a.path());
        let computer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let out = sync::exchange_lan_at(&places, 3, true, &mut stream).unwrap();
            // What follows on the connection is still in its place.
            stream.write_all(b"books").unwrap();
            out
        });
        let pipe = Arc::new(Tcp(TcpStream::connect(("127.0.0.1", port)).unwrap()));
        let phone = review_sync_lan(sb.clone(), 3, pipe.clone()).unwrap();
        assert!(phone.items > 0 && phone.problems.is_empty(), "{phone:?}");
        assert_eq!(pipe.read(5).unwrap(), b"books");
        assert!(computer.join().unwrap().problems.is_empty());
        let (_, store) = open_store(&sb).unwrap();
        assert_eq!(sync::export_state(&store, "x").unwrap().cards.len(), 1);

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

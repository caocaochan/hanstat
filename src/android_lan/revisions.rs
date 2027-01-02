use hanstat_reading_core::position::BookPosition;
use hanstat_sync::lan::Place;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use super::transport::hex;
use crate::reading_stats::{self, LeftAt};

static REVISIONS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, ()> {
    REVISIONS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Deserialize, Serialize)]
struct RecordedPlace {
    saved: u64,
    place: Place,
    /// Options fingerprint (`options_key`) for which `place.passage` is valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    passage_options: Option<String>,
    /// True when accepted from sync without opening the book yet; relocated on first open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pending_relocate: bool,
}

/// Canonical cache key for the `InputOptions` that affect chapter text/passage extraction.
pub fn options_key(input: hanstat::extract::InputOptions) -> String {
    format!("{:?}/{:?}", input.encoding, input.language)
}

fn progress_to_bps(progress: Option<f32>) -> Option<u16> {
    progress
        .filter(|p| p.is_finite())
        .map(|p| (p.clamp(0.0, 1.0) * 10_000.0).round() as u16)
}

fn progress_from_place(place: &Place) -> Option<f32> {
    if place.finished {
        Some(1.0)
    } else {
        place
            .progress_bps
            .filter(|&bps| bps <= 10_000)
            .map(|bps| (f32::from(bps) / 10_000.0).clamp(0.0, 1.0))
    }
}

/// Revisions are created locally and retained when an incoming place is
/// applied. Acknowledgements advance the base and append to `history` only
/// if the local place is still the one the other device / cloud received.
#[derive(Clone)]
pub struct Revisions {
    path: PathBuf,
    records: BTreeMap<String, RecordedPlace>,
}

impl Revisions {
    pub fn load() -> Self {
        let _g = lock();
        let path = hanstat::models::app_dir().join("android-sync-places.json");
        let records = hanstat::saver::load_json(&path).unwrap_or_default();
        Self { path, records }
    }

    /// Atomically reload, mutate, and persist revisions under a process-wide lock
    /// so long-running Dropbox HTTP syncs never clobber concurrent reader edits.
    /// The only way to save: nothing `f` calls may take the lock again.
    pub fn update<R>(f: impl FnOnce(&mut Self) -> R) -> Result<R, String> {
        let _g = lock();
        let path = hanstat::models::app_dir().join("android-sync-places.json");
        let records = hanstat::saver::load_json(&path).unwrap_or_default();
        let mut revs = Self { path, records };
        let res = f(&mut revs);
        let data = serde_json::to_vec(&revs.records).map_err(|error| error.to_string())?;
        hanstat::saver::write(&revs.path, data)?;
        Ok(res)
    }

    /// Migrate revision history from `old_id` to `new_id` on book rekey.
    pub fn rekey(&mut self, old_id: &str, new_id: &str) -> bool {
        if let Some(rec) = self.records.remove(old_id) {
            self.records.entry(new_id.to_owned()).or_insert(rec);
            true
        } else {
            false
        }
    }

    pub fn get(&mut self, id: &str) -> Option<Place> {
        let local = reading_stats::left_at(id)?;
        let locator = BookPosition {
            spine: local.spine,
            source: local.source?,
        };
        let finished = local.is_finished();
        let progress_bps = progress_to_bps(local.progress);
        let previous = self.records.get(id);
        if let Some(record) =
            previous.filter(|r| r.saved == local.saved && r.place.locator == locator)
        {
            let mut place = record.place.clone();
            if place.updated_at == 0 {
                place.updated_at = local.saved_ms_eff();
            }
            place.finished = finished;
            if progress_bps.is_some() {
                place.progress_bps = progress_bps;
            }
            return Some(place);
        }
        let mut random = [0; 32];
        getrandom::fill(&mut random).ok()?;
        let base = previous.and_then(|r| r.place.base.clone());
        let mut history = previous
            .map(|r| r.place.history.clone())
            .unwrap_or_default();
        if let Some(ref b) = base {
            Place::push_history(&mut history, b);
        }
        let place = Place {
            locator,
            revision: hex(&random),
            base,
            passage: None,
            history,
            updated_at: local.saved_ms_eff(),
            finished,
            progress_bps,
        };
        self.record(id, local, place.clone());
        Some(place)
    }

    pub fn forget(&mut self, id: &str) -> bool {
        self.records.remove(id).is_some()
    }

    /// Return the persisted `Passage` if `revision` and `options_key` match.
    pub fn cached_passage(
        &self,
        id: &str,
        revision: &str,
        options_key: &str,
    ) -> Option<hanstat_sync::lan::Passage> {
        let rec = self.records.get(id)?;
        if rec.place.revision != revision {
            return None;
        }
        if rec.passage_options.as_deref() != Some(options_key) {
            return None;
        }
        rec.place.passage.clone()
    }

    /// Persist a freshly extracted or read-time captured `Passage` for `revision`.
    pub fn cache_passage(
        &mut self,
        id: &str,
        revision: &str,
        options_key: String,
        passage: hanstat_sync::lan::Passage,
    ) {
        if let Some(rec) = self.records.get_mut(id)
            && rec.place.revision == revision
        {
            rec.place.passage = Some(passage);
            rec.passage_options = Some(options_key);
        }
    }

    /// Accept an incoming place without opening the book on disk (lazy relocation
    /// runs the first time the user opens the book). Caller flushes `reading_stats::save()`
    /// once after a batch.
    pub fn accept_deferred(
        &mut self,
        id: &str,
        incoming: Place,
        options_key: String,
    ) -> Result<(), String> {
        let locator = incoming.locator;
        if let Some(error) = reading_stats::problem() {
            return Err(error);
        }
        reading_stats::receive_left_at(
            id,
            locator.spine as usize,
            0,
            Some(locator.source),
            progress_from_place(&incoming),
            incoming.updated_at,
        );
        let saved = reading_stats::left_at(id).ok_or("Could not save reading position.")?;
        let mut incoming = incoming;
        let has_passage = incoming.passage.is_some();
        incoming.accept_incoming(saved.saved_ms_eff());
        self.record_full(id, saved, incoming, Some(options_key), has_passage);
        Ok(())
    }

    pub fn accept(&mut self, id: &str, incoming: Place, offset: usize) -> Result<(), String> {
        let locator = incoming.locator;
        if let Some(error) = reading_stats::problem() {
            return Err(error);
        }
        reading_stats::receive_left_at(
            id,
            locator.spine as usize,
            offset,
            Some(locator.source),
            progress_from_place(&incoming),
            incoming.updated_at,
        );
        reading_stats::save()?;
        let saved = reading_stats::left_at(id).ok_or("Could not save reading position.")?;
        let mut incoming = incoming;
        incoming.accept_incoming(saved.saved_ms_eff());
        self.record(id, saved, incoming);
        Ok(())
    }

    /// Keep the revision of a place that [`Self::accept_deferred`] applied earlier,
    /// on another copy, unless the reader has moved on since.
    pub fn keep_accepted_deferred(&mut self, id: &str, mut incoming: Place, options_key: String) {
        if let Some(now) = reading_stats::left_at(id)
            && now.spine == incoming.locator.spine
            && now.source == Some(incoming.locator.source)
        {
            let has_passage = incoming.passage.is_some();
            incoming.accept_incoming(now.saved_ms_eff());
            self.record_full(id, now, incoming, Some(options_key), has_passage);
        }
    }

    /// Keep the revision of a place that [`Self::accept`] applied earlier, on
    /// another copy, unless the reader has moved on since.
    pub fn keep_accepted(&mut self, id: &str, mut incoming: Place, offset: usize) {
        if let Some(now) = reading_stats::left_at(id)
            && now.spine == incoming.locator.spine
            && now.offset as usize == offset
            && now.source == Some(incoming.locator.source)
        {
            incoming.accept_incoming(now.saved_ms_eff());
            self.record(id, now, incoming);
        }
    }

    /// Return the stored `Place` if this book was synced lazily and still needs
    /// `tree.relocate()` verification on first open.
    pub fn pending_relocate(&self, id: &str) -> Option<Place> {
        let rec = self.records.get(id)?;
        (rec.pending_relocate && rec.place.passage.is_some()).then(|| rec.place.clone())
    }

    /// Clear `pending_relocate` after opening the book and relocating its `source`.
    pub fn finish_relocate(
        &mut self,
        id: &str,
        revision: &str,
        new_source: u32,
        new_offset: usize,
        passage: Option<hanstat_sync::lan::Passage>,
        options_key: String,
    ) {
        let Some(rec) = self.records.get_mut(id) else {
            return;
        };
        if rec.place.revision != revision {
            return;
        }
        rec.pending_relocate = false;
        rec.passage_options = passage.as_ref().map(|_| options_key);
        if let Some(p) = passage {
            rec.place.passage = Some(p);
        }
        if let Some(now) = reading_stats::left_at(id)
            && now.spine == rec.place.locator.spine
            && (now.source != Some(new_source) || now.offset as usize != new_offset)
        {
            reading_stats::receive_left_at(
                id,
                now.spine as usize,
                new_offset,
                Some(new_source),
                now.progress,
                now.saved_ms_eff(),
            );
            let _ = reading_stats::save();
            if let Some(updated) = reading_stats::left_at(id) {
                rec.saved = updated.saved;
            }
        }
        rec.place.locator.source = new_source;
    }

    pub fn acknowledge(&mut self, id: &str, revision: &str) {
        if let Some(place) = self.get(id)
            && place.revision == revision
            && let Some(record) = self.records.get_mut(id)
        {
            record.place.acknowledge(revision);
        }
    }

    /// Another device is at the same spot under `revision`: a place read on
    /// from here is later than that one too.
    pub fn note_same(&mut self, id: &str, revision: &str) {
        if self.get(id).is_some()
            && let Some(record) = self.records.get_mut(id)
        {
            Place::push_history(&mut record.place.history, revision);
        }
    }

    /// Mark the peer's `base_revision` as superseded by the current local
    /// position so the next sync applies desktop's position to that peer.
    pub fn adopt_base(&mut self, id: &str, base_revision: &str) {
        if self.get(id).is_some() {
            self.set_base(id, base_revision);
        }
    }

    fn set_base(&mut self, id: &str, base_revision: &str) {
        if let Some(record) = self.records.get_mut(id) {
            record.place.adopt_base(base_revision);
        }
    }

    fn record(&mut self, id: &str, local: LeftAt, place: Place) {
        self.record_full(id, local, place, None, false);
    }

    fn record_full(
        &mut self,
        id: &str,
        local: LeftAt,
        place: Place,
        passage_options: Option<String>,
        pending_relocate: bool,
    ) {
        self.records.insert(
            id.to_owned(),
            RecordedPlace {
                saved: local.saved,
                place,
                passage_options,
                pending_relocate,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_sync::lan::{Passage, PlaceChange, compare_places};

    #[test]
    fn adopt_base_resolves_position_conflict_in_desktops_favor() {
        let book_id = "ab".repeat(32);
        let desktop_rev = "11".repeat(32);
        let phone_rev = "22".repeat(32);
        let desktop_place = Place {
            locator: BookPosition {
                spine: 5,
                source: 10,
            },
            revision: desktop_rev.clone(),
            base: None,
            passage: None,
            history: Vec::new(),
            updated_at: 0,
            finished: false,
            progress_bps: None,
        };
        let phone_place = Place {
            locator: BookPosition {
                spine: 3,
                source: 4,
            },
            revision: phone_rev.clone(),
            base: None,
            passage: None,
            history: Vec::new(),
            updated_at: 0,
            finished: false,
            progress_bps: None,
        };
        // Initially both devices conflict.
        assert_eq!(
            compare_places(Some(&phone_place), &desktop_place),
            PlaceChange::Conflict
        );
        assert_eq!(
            compare_places(Some(&desktop_place), &phone_place),
            PlaceChange::Conflict
        );

        let mut revs = Revisions {
            path: PathBuf::new(),
            records: BTreeMap::from([(
                book_id.clone(),
                RecordedPlace {
                    saved: 100,
                    place: desktop_place,
                    passage_options: None,
                    pending_relocate: false,
                },
            )]),
        };
        revs.set_base(&book_id, &phone_rev);
        let updated = &revs.records[&book_id].place;
        assert_eq!(updated.revision, desktop_rev);
        assert_eq!(updated.base.as_deref(), Some(phone_rev.as_str()));
        // Next sync: phone applies desktop's position; desktop sees phone's as older.
        assert_eq!(
            compare_places(Some(&phone_place), updated),
            PlaceChange::Apply
        );
        assert_eq!(
            compare_places(Some(updated), &phone_place),
            PlaceChange::Older
        );
    }

    #[test]
    fn deferred_accept_preserves_passage_and_progress_until_relocated() {
        let book_id = "cd".repeat(32);
        let rev = "33".repeat(32);
        let passage = Passage {
            encoding: Some("UTF-8".into()),
            chapter: "Chapter 3".into(),
            excerpt: "江面起雾时，渡口就只剩下那盏灯了。".into(),
        };
        let incoming = Place {
            locator: BookPosition {
                spine: 2,
                source: 42,
            },
            revision: rev.clone(),
            base: None,
            passage: Some(passage.clone()),
            history: Vec::new(),
            updated_at: 1_760_000_000_000,
            finished: false,
            progress_bps: Some(3_450),
        };
        let opt_key = options_key(hanstat::extract::InputOptions::default());
        let mut revs = Revisions {
            path: PathBuf::new(),
            records: BTreeMap::new(),
        };
        revs.accept_deferred(&book_id, incoming, opt_key.clone())
            .unwrap();

        let left = reading_stats::left_at(&book_id).unwrap();
        assert_eq!(left.spine, 2);
        assert_eq!(left.source, Some(42));
        assert!((left.progress.unwrap() - 0.345).abs() < 0.001);

        // Cached passage hits immediately for matching options, misses for changed options.
        assert_eq!(
            revs.cached_passage(&book_id, &rev, &opt_key),
            Some(passage.clone())
        );
        assert_eq!(revs.cached_passage(&book_id, &rev, "other/opts"), None);
        assert!(revs.pending_relocate(&book_id).is_some());

        // Finishing lazy relocation updates source and clears pending_relocate.
        revs.finish_relocate(
            &book_id,
            &rev,
            48,
            30,
            Some(passage.clone()),
            opt_key.clone(),
        );
        assert!(revs.pending_relocate(&book_id).is_none());
        let left_after = reading_stats::left_at(&book_id).unwrap();
        assert_eq!(left_after.source, Some(48));
        assert_eq!(left_after.offset, 30);
        assert_eq!(revs.cached_passage(&book_id, &rev, &opt_key), Some(passage));
    }
}

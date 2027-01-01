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
        let previous = self.records.get(id);
        if let Some(record) =
            previous.filter(|r| r.saved == local.saved && r.place.locator == locator)
        {
            let mut place = record.place.clone();
            if place.updated_at == 0 {
                place.updated_at = local.saved_ms_eff();
            }
            place.finished = finished;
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
        };
        self.record(id, local, place.clone());
        Some(place)
    }

    pub fn forget(&mut self, id: &str) -> bool {
        self.records.remove(id).is_some()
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
            incoming.finished.then_some(1.0),
            incoming.updated_at,
        );
        reading_stats::save()?;
        let saved = reading_stats::left_at(id).ok_or("Could not save reading position.")?;
        let mut incoming = incoming;
        incoming.accept_incoming(saved.saved_ms_eff());
        self.record(id, saved, incoming);
        Ok(())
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
        self.records.insert(
            id.to_owned(),
            RecordedPlace {
                saved: local.saved,
                place,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_sync::lan::{PlaceChange, compare_places};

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
}

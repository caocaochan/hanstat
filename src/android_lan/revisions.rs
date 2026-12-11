use hanstat_reading_core::lan::{self, Place};
use hanstat_reading_core::position::BookPosition;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

use super::transport::hex;
use crate::reading_stats::{self, LeftAt};

#[derive(Deserialize, Serialize)]
struct RecordedPlace {
    saved: u64,
    place: Place,
}

fn push_history(history: &mut Vec<String>, rev: &str) {
    if !lan::is_book_id(rev) {
        return;
    }
    history.retain(|h| h != rev);
    history.push(rev.to_owned());
    if history.len() > lan::MAX_PLACE_HISTORY {
        let excess = history.len() - lan::MAX_PLACE_HISTORY;
        history.drain(0..excess);
    }
}

/// Revisions are created locally and retained when an incoming place is
/// applied. Acknowledgements advance the base and append to `history` only
/// if the local place is still the one the other device / cloud received.
pub struct Revisions {
    path: PathBuf,
    records: BTreeMap<String, RecordedPlace>,
}

impl Revisions {
    pub fn load() -> Self {
        let path = hanstat::models::app_dir().join("android-sync-places.json");
        let records = hanstat::saver::load_json(&path).unwrap_or_default();
        Self { path, records }
    }

    pub fn get(&mut self, id: &str) -> Option<Place> {
        let local = reading_stats::left_at(id)?;
        let locator = BookPosition {
            spine: local.spine,
            source: local.source?,
        };
        let previous = self.records.get(id);
        if let Some(record) =
            previous.filter(|r| r.saved == local.saved && r.place.locator == locator)
        {
            let mut place = record.place.clone();
            if place.updated_at == 0 {
                place.updated_at = local.saved.saturating_mul(1000);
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
            push_history(&mut history, b);
        }
        let place = Place {
            locator,
            revision: hex(&random),
            base,
            passage: None,
            history,
            updated_at: local.saved.saturating_mul(1000),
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
        reading_stats::set_left_at(id, locator.spine as usize, offset, Some(locator.source));
        reading_stats::save()?;
        let saved = reading_stats::left_at(id).ok_or("Could not save reading position.")?;
        let mut incoming = incoming;
        if let Some(ref prev_base) = incoming.base.clone() {
            push_history(&mut incoming.history, prev_base);
        }
        push_history(&mut incoming.history, &incoming.revision.clone());
        incoming.base = Some(incoming.revision.clone());
        if incoming.updated_at == 0 {
            incoming.updated_at = saved.saved.saturating_mul(1000);
        }
        self.record(id, saved, incoming);
        self.save()
    }

    pub fn acknowledge(&mut self, id: &str, revision: &str) {
        if let Some(place) = self.get(id)
            && place.revision == revision
            && let Some(record) = self.records.get_mut(id)
        {
            record.place.base = Some(revision.to_owned());
            push_history(&mut record.place.history, revision);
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
            record.place.base = Some(base_revision.to_owned());
            push_history(&mut record.place.history, base_revision);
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

    pub fn save(&self) -> Result<(), String> {
        let data = serde_json::to_vec(&self.records).map_err(|error| error.to_string())?;
        hanstat::saver::write(&self.path, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::lan::{PlaceChange, compare_places};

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

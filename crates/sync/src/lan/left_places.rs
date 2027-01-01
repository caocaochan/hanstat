//! The places a device left because another one read on later somewhere else
//! in the book ([`compare_places`]). The user can go back to them.

use super::*;

/// How many are kept, and for how long.
const MAX_LEFT_PLACES: usize = 50;
const KEEP_MS: u64 = 30 * 86_400_000;
/// So near to each other that going back isn't worth a mention.
const NEAR: u32 = 400;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LeftPlace {
    pub book_id: String,
    pub title: String,
    /// The device whose place the book has now.
    pub device: String,
    /// Where this device was, and when it read there.
    pub place: Place,
    /// The chapter the book is at now, from 1.
    pub chapter: u32,
    /// When it was left, Unix milliseconds.
    pub left_at: u64,
}

impl LeftPlace {
    /// The place here that `incoming` of `device` takes over from, if the two
    /// devices read on apart and it is worth going back to.
    pub fn of(
        local: Option<&Place>,
        incoming: &Place,
        (book_id, title): (&str, &str),
        device: &str,
        now_ms: u64,
    ) -> Option<Self> {
        let place = local.filter(|l| places_parted(l, incoming))?;
        let (from, to) = (place.locator, incoming.locator);
        let near = from.spine == to.spine && from.source.abs_diff(to.source) < NEAR;
        let start = from.spine == 0 && from.source < NEAR;
        (!near && !start).then(|| Self {
            book_id: book_id.to_owned(),
            title: title.to_owned(),
            device: device.to_owned(),
            place: place.clone(),
            chapter: to.spine + 1,
            left_at: now_ms,
        })
    }
}

/// The newest first, one for each book.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct LeftPlaces(pub Vec<LeftPlace>);

impl LeftPlaces {
    pub fn add(&mut self, left: LeftPlace) {
        self.0.retain(|l| l.book_id != left.book_id);
        self.0.insert(0, left);
        self.0.truncate(MAX_LEFT_PLACES);
    }

    /// The place was gone back to, or is of no use.
    pub fn remove(&mut self, book_id: &str) -> Option<LeftPlace> {
        let i = self.0.iter().position(|l| l.book_id == book_id)?;
        Some(self.0.remove(i))
    }

    pub fn prune(&mut self, now_ms: u64) {
        self.0
            .retain(|l| now_ms.saturating_sub(l.left_at) < KEEP_MS);
    }
}

//! Card list, statistics, choosing cards and catching up for the Kotlin side,
//! over [`hanstat_review::browse`], [`hanstat_review::statistics`],
//! [`hanstat_review::choose`] and [`hanstat_review::catchup`].
//! Calls belong off the UI thread.
use crate::ReaderError;
use crate::review::{ReviewCard, card_of, error};
use crate::review_desk::{ReviewDesk, text};
use hanstat_reading_core::lang::Lang;
use hanstat_review::browse::{Change, Filter};
use hanstat_review::catchup::Way;
use hanstat_review::statistics::Scope;
use serde_json::json;

/// One card's details and drawn face for the preview beside the list.
#[derive(uniffi::Record)]
pub struct ReviewLook {
    pub json: String,
    pub card: ReviewCard,
}

fn scope_of(deck: Option<i64>, lang: Option<String>) -> Scope {
    Scope {
        deck,
        lang: lang.as_deref().and_then(Lang::from_code),
    }
}

#[uniffi::export]
impl ReviewDesk {
    /// Cards matching `filter` (JSON of [`Filter`]). Returns [`browse::Found`].
    pub fn find_cards(&self, filter: String) -> Result<String, ReaderError> {
        let filter: Filter = serde_json::from_str(&filter).map_err(error)?;
        text(&self.desk.find(filter).map_err(error)?)
    }

    /// Rows for these card ids, in this order. Returns `Vec<browse::Row>`.
    pub fn card_rows(&self, cards: Vec<i64>) -> Result<String, ReaderError> {
        text(&self.desk.rows(cards).map_err(error)?)
    }

    /// What can be filtered by: tags, languages (code + name), note types, books, flags.
    pub fn offered_filters(&self) -> Result<String, ReaderError> {
        let o = self.desk.offered().map_err(error)?;
        let langs: Vec<_> = o
            .langs
            .iter()
            .map(|l| json!({"code": l.tag(), "name": l.spec().name}))
            .collect();
        text(&json!({
            "tags": o.tags,
            "langs": langs,
            "kinds": o.kinds,
            "books": o.books,
            "flags": o.flags,
        }))
    }

    /// One card's preview and details, or `None` if it is gone.
    pub fn look_card(&self, card: i64) -> Result<Option<ReviewLook>, ReaderError> {
        let Some(look) = self.desk.look(card).map_err(error)? else {
            return Ok(None);
        };
        let info = json!({
            "id": look.card.id,
            "note": look.card.note,
            "deck": look.card.deck,
            "reps": look.card.reps,
            "lapses": look.card.lapses,
            "paused": look.card.paused,
            "flag": look.card.flag,
            "tags": look.tags,
            "kind": look.kind,
            "source": look.source,
            "state": look.state,
            "state_name": look.state.one(),
            "next": look.next,
            "added": look.added,
            "now": look.now,
        });
        Ok(Some(ReviewLook {
            json: text(&info)?,
            card: card_of((*look.drawn).clone())?,
        }))
    }

    /// Applies `change` (JSON of [`Change`]) to all `cards` as one undoable step.
    pub fn change_cards(&self, cards: Vec<i64>, change: String) -> Result<(), ReaderError> {
        let change: Change = serde_json::from_str(&change).map_err(error)?;
        self.desk.change(cards, change).map_err(error)
    }

    /// [`hanstat_review::statistics::Statistics`] for a deck and/or language.
    pub fn statistics(
        &self,
        deck: Option<i64>,
        lang: Option<String>,
    ) -> Result<String, ReaderError> {
        let stats = self.desk.statistics(scope_of(deck, lang)).map_err(error)?;
        text(&stats)
    }

    /// [`hanstat_review::statistics::Prediction`] for a deck and/or language.
    pub fn prediction(
        &self,
        deck: Option<i64>,
        lang: Option<String>,
    ) -> Result<String, ReaderError> {
        let pred = self.desk.prediction(scope_of(deck, lang)).map_err(error)?;
        text(&pred)
    }

    /// [`hanstat_review::choose::Choices`] for "Choose cards".
    pub fn choices(&self) -> Result<String, ReaderError> {
        text(&self.desk.choices().map_err(error)?)
    }

    /// Cards from a book in text order.
    pub fn cards_of_book(&self, book: String) -> Result<Vec<i64>, ReaderError> {
        self.desk.of_book(book).map_err(error)
    }

    /// After a break: `spread`, `all`, or `urgent`.
    pub fn catch_up(&self, way: String) -> Result<(), ReaderError> {
        let way = match way.as_str() {
            "spread" => Way::Spread,
            "all" => Way::All,
            "urgent" => Way::Urgent,
            _ => return Err(error("Unknown catch-up option.")),
        };
        self.desk.catch_up(way).map_err(error)
    }

    /// Dismisses the catch-up offer ("Not now").
    pub fn catch_up_not_now(&self) -> Result<(), ReaderError> {
        self.desk.not_now().map_err(error)
    }

    /// Lets new cards come again while catching up.
    pub fn catch_up_new_again(&self) -> Result<(), ReaderError> {
        self.desk.new_again().map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_review::store::now_ms;
    use serde_json::Value;

    #[test]
    fn browse_statistics_choose_and_catchup_through_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let desk = ReviewDesk::open(folder, vec![]).unwrap();
        let size = hanstat_review::sample::Size {
            cards: 40,
            reviews: 400,
            media: 0,
        };
        desk.desk
            .write(move |s| hanstat_review::sample::fill(s, size, None, now_ms()))
            .unwrap();

        let found: Value = serde_json::from_str(&desk.find_cards("{}".into()).unwrap()).unwrap();
        let cards: Vec<i64> = found["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        assert_eq!(cards.len(), 40);

        let rows: Value =
            serde_json::from_str(&desk.card_rows(cards[..5].to_vec()).unwrap()).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 5);

        let offered: Value = serde_json::from_str(&desk.offered_filters().unwrap()).unwrap();
        assert!(offered["langs"].is_array());

        let look = desk.look_card(cards[0]).unwrap().unwrap();
        let look_json: Value = serde_json::from_str(&look.json).unwrap();
        assert_eq!(look_json["id"].as_i64(), Some(cards[0]));

        desk.change_cards(vec![cards[0]], "{\"pause\":true}".into())
            .unwrap();
        let look2: Value =
            serde_json::from_str(&desk.look_card(cards[0]).unwrap().unwrap().json).unwrap();
        assert_eq!(look2["paused"].as_bool(), Some(true));

        let stats: Value = serde_json::from_str(&desk.statistics(None, None).unwrap()).unwrap();
        assert!(stats["coming"].is_array());
        assert!(desk.prediction(None, None).is_ok());

        let choices: Value = serde_json::from_str(&desk.choices().unwrap()).unwrap();
        assert!(choices["day"].is_i64());

        desk.catch_up("spread".into()).unwrap();
        desk.catch_up_new_again().unwrap();
        desk.catch_up_not_now().unwrap();
    }
}

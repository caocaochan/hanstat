//! Wire records for the desktop and Android LAN transfer.

use crate::extract::{EncodingChoice, LanguageChoice};
use crate::position::BookPosition;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME: usize = 2 * 1024 * 1024;
pub const MAX_BOOKS: usize = 500;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BookFormat {
    Epub,
    Txt,
}

impl BookFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Txt => "txt",
        }
    }

    pub fn max_bytes(self) -> u64 {
        let mib = match self {
            Self::Epub => 128,
            Self::Txt => 16,
        };
        mib * 1024 * 1024
    }
}

/// One version of a reading place, and the immediately preceding shared version if any.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Place {
    pub locator: BookPosition,
    pub revision: String,
    pub base: Option<String>,
    #[serde(default)]
    pub passage: Option<Passage>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Passage {
    pub encoding: Option<String>,
    pub chapter: String,
    pub excerpt: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceChange {
    Apply,
    Same,
    Older,
    Conflict,
}

pub fn compare_places(local: Option<&Place>, incoming: &Place) -> PlaceChange {
    let Some(local) = local else {
        return PlaceChange::Apply;
    };
    if local.locator == incoming.locator {
        PlaceChange::Same
    } else if local.revision == incoming.revision {
        PlaceChange::Conflict
    } else if incoming.base.as_deref() == Some(&local.revision) {
        PlaceChange::Apply
    } else if local.base.as_deref() == Some(&incoming.revision) {
        PlaceChange::Older
    } else {
        PlaceChange::Conflict
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    /// TXT uses the file name as its title. Paths never go on the wire.
    pub filename: String,
    pub format: BookFormat,
    /// None when only reading progress is offered.
    pub bytes: Option<u64>,
    pub place: Option<Place>,
    #[serde(default)]
    pub options: Option<BookOptions>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BookOptions {
    pub encoding: EncodingChoice,
    pub language: LanguageChoice,
    /// Chinese script used for reader typography on peers that offer a choice.
    pub traditional: Option<bool>,
}

pub fn is_book_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn validate_offers(offers: &[Offer]) -> Result<(), &'static str> {
    if offers.len() > MAX_BOOKS {
        return Err("Too many books in this transfer.");
    }
    let mut ids = BTreeSet::new();
    for offer in offers {
        if !is_book_id(&offer.id)
            || offer.title.len() > 1024
            || offer.filename.len() > 255
            || offer.filename.trim().is_empty()
            || offer
                .filename
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
            || offer
                .bytes
                .is_some_and(|size| size == 0 || size > offer.format.max_bytes())
            || offer.place.as_ref().is_some_and(|p| {
                !is_book_id(&p.revision)
                    || p.base.as_ref().is_some_and(|base| !is_book_id(base))
                    || p.passage.as_ref().is_some_and(|passage| {
                        passage.chapter.len() > 1024
                            || passage.excerpt.len() > 512
                            || passage
                                .encoding
                                .as_ref()
                                .is_some_and(|encoding| encoding.len() > 64)
                    })
            })
            || (offer.bytes.is_none() && offer.place.is_none() && offer.options.is_none())
            || !ids.insert(offer.id.as_str())
        {
            return Err("The peer sent an invalid book offer.");
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Choice {
    pub id: String,
    pub file: bool,
    pub place: bool,
    #[serde(default)]
    pub options: bool,
}

impl Choice {
    pub fn selected(&self) -> bool {
        self.file || self.place || self.options
    }
}

/// Resolve in the order agreed over the connection, rejecting duplicate or unoffered requests.
pub fn select<'a>(offers: &'a [Offer], picks: &[Choice]) -> Result<Vec<&'a Offer>, &'static str> {
    if picks.len() > offers.len() {
        return Err("The peer requested more books than were offered.");
    }
    let by_id: BTreeMap<_, _> = offers
        .iter()
        .map(|offer| (offer.id.as_str(), offer))
        .collect();
    let mut used = BTreeSet::new();
    picks
        .iter()
        .map(|pick| {
            let Some(offer) = by_id.get(pick.id.as_str()).copied() else {
                return Err("The peer requested a book outside the offer.");
            };
            if !pick.selected()
                || (pick.file && offer.bytes.is_none())
                || (pick.place && offer.place.is_none())
                || (pick.options && offer.options.is_none())
                || !used.insert(pick.id.as_str())
            {
                return Err("The peer requested data outside the offer.");
            }
            Ok(offer)
        })
        .collect()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Hello {
    pub version: u32,
    pub token: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub offers: Vec<Offer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Proposal {
    /// Phone's proposed downloads, picked from the desktop's manifest.
    pub download: Vec<Choice>,
    /// Phone's selected books to offer to desktop.
    pub upload: Vec<Offer>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TransferPlan {
    pub download: Vec<Choice>,
    pub upload: Vec<Choice>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Receipt {
    pub stored: Vec<String>,
    pub places: Vec<String>,
    #[serde(default)]
    pub options: Vec<String>,
    pub errors: Vec<String>,
}

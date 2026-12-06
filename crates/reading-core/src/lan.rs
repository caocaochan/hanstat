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

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ShelfMeta {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub series_index_tenths: Option<u32>,
    #[serde(default)]
    pub read: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct DirectionSettings {
    pub vertical: bool,
    pub spread: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TypographySettings {
    pub sans_default: bool,
    pub font_size: u16,
    pub line_spacing_hundredths: u16,
    #[serde(default)]
    pub paragraph_spacing_hundredths: Option<u16>,
    pub margins_hundredths: u16,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ThemeSettings {
    pub id: String,
    pub dark: bool,
    pub paper: String,
    pub ink: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct PortableSettings {
    #[serde(default)]
    pub direction: Option<DirectionSettings>,
    #[serde(default)]
    pub typography: Option<TypographySettings>,
    #[serde(default)]
    pub theme: Option<ThemeSettings>,
}

impl PortableSettings {
    pub fn any(&self) -> bool {
        self.direction.is_some() || self.typography.is_some() || self.theme.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SettingsChoice {
    #[serde(default)]
    pub direction: bool,
    #[serde(default)]
    pub typography: bool,
    #[serde(default)]
    pub theme: bool,
}

impl SettingsChoice {
    pub fn any(self) -> bool {
        self.direction || self.typography || self.theme
    }

    pub fn count(self) -> usize {
        usize::from(self.direction) + usize::from(self.typography) + usize::from(self.theme)
    }

    pub fn within(self, allowed: Self) -> bool {
        (!self.direction || allowed.direction)
            && (!self.typography || allowed.typography)
            && (!self.theme || allowed.theme)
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
    #[serde(default)]
    pub shelf: Option<ShelfMeta>,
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

pub fn is_hex_color(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn validate_settings(settings: &PortableSettings) -> Result<(), &'static str> {
    if let Some(typo) = &settings.typography
        && (!(12..=48).contains(&typo.font_size)
            || !(100..=300).contains(&typo.line_spacing_hundredths)
            || typo.paragraph_spacing_hundredths.is_some_and(|p| p > 300)
            || !(30..=300).contains(&typo.margins_hundredths))
    {
        return Err("The peer sent invalid typography settings.");
    }
    if let Some(theme) = &settings.theme
        && (theme.id.len() > 128
            || theme.id.chars().any(char::is_control)
            || !is_hex_color(&theme.paper)
            || !is_hex_color(&theme.ink))
    {
        return Err("The peer sent an invalid theme setting.");
    }
    Ok(())
}

pub fn select_settings(
    offered: &PortableSettings,
    pick: SettingsChoice,
) -> Result<(), &'static str> {
    if (pick.direction && offered.direction.is_none())
        || (pick.typography && offered.typography.is_none())
        || (pick.theme && offered.theme.is_none())
    {
        return Err("The peer requested settings outside the offer.");
    }
    Ok(())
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
            || offer.shelf.as_ref().is_some_and(|shelf| {
                shelf.title.as_ref().is_some_and(|t| t.len() > 1024)
                    || shelf.series.as_ref().is_some_and(|s| s.len() > 512)
                    || shelf.series_index_tenths.is_some_and(|idx| idx > 100_000)
            })
            || (offer.bytes.is_none()
                && offer.place.is_none()
                && offer.options.is_none()
                && offer.shelf.is_none())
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
    #[serde(default)]
    pub shelf: bool,
}

impl Choice {
    pub fn selected(&self) -> bool {
        self.file || self.place || self.options || self.shelf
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
                || (pick.shelf && offer.shelf.is_none())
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
    #[serde(default)]
    pub settings: PortableSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Proposal {
    /// Phone's proposed downloads, picked from the desktop's manifest.
    pub download: Vec<Choice>,
    /// Phone's selected books to offer to desktop.
    pub upload: Vec<Offer>,
    #[serde(default)]
    pub download_settings: SettingsChoice,
    #[serde(default)]
    pub upload_settings: PortableSettings,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TransferPlan {
    pub download: Vec<Choice>,
    pub upload: Vec<Choice>,
    #[serde(default)]
    pub download_settings: SettingsChoice,
    #[serde(default)]
    pub upload_settings: SettingsChoice,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Receipt {
    pub stored: Vec<String>,
    pub places: Vec<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub shelf: Vec<String>,
    #[serde(default)]
    pub settings: SettingsChoice,
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: char) -> String {
        std::iter::repeat_n(byte, 64).collect()
    }

    #[test]
    fn settings_validation_and_selection() {
        let valid = PortableSettings {
            direction: Some(DirectionSettings {
                vertical: true,
                spread: false,
            }),
            typography: Some(TypographySettings {
                sans_default: true,
                font_size: 22,
                line_spacing_hundredths: 180,
                paragraph_spacing_hundredths: Some(84),
                margins_hundredths: 100,
            }),
            theme: Some(ThemeSettings {
                id: "paper-dark".into(),
                dark: true,
                paper: "#2c1f1b".into(),
                ink: "#ede6d3".into(),
            }),
        };
        assert!(validate_settings(&valid).is_ok());
        assert!(
            select_settings(
                &valid,
                SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                }
            )
            .is_ok()
        );

        let partial = PortableSettings {
            direction: valid.direction,
            typography: None,
            theme: None,
        };
        assert!(
            select_settings(
                &partial,
                SettingsChoice {
                    direction: true,
                    typography: true,
                    theme: false,
                }
            )
            .is_err()
        );

        let bad_color = PortableSettings {
            theme: Some(ThemeSettings {
                id: "paper".into(),
                dark: false,
                paper: "not-hex".into(),
                ink: "#1b1b1b".into(),
            }),
            ..PortableSettings::default()
        };
        assert!(validate_settings(&bad_color).is_err());

        let bad_font = PortableSettings {
            typography: Some(TypographySettings {
                sans_default: false,
                font_size: 99,
                line_spacing_hundredths: 180,
                paragraph_spacing_hundredths: None,
                margins_hundredths: 100,
            }),
            ..PortableSettings::default()
        };
        assert!(validate_settings(&bad_font).is_err());
    }

    #[test]
    fn shelf_only_offer_validates_and_selects() {
        let offer = Offer {
            id: id('a'),
            title: "雾渡".into(),
            filename: "wudu.epub".into(),
            format: BookFormat::Epub,
            bytes: None,
            place: None,
            options: None,
            shelf: Some(ShelfMeta {
                title: Some("雾渡".into()),
                series: Some("江南夜行".into()),
                series_index_tenths: Some(25),
                read: Some(true),
            }),
        };
        assert!(validate_offers(std::slice::from_ref(&offer)).is_ok());
        let pick = Choice {
            id: offer.id.clone(),
            shelf: true,
            ..Choice::default()
        };
        assert_eq!(
            select(std::slice::from_ref(&offer), &[pick]).unwrap().len(),
            1
        );

        let unoffered_file = Choice {
            id: offer.id.clone(),
            file: true,
            ..Choice::default()
        };
        assert!(select(std::slice::from_ref(&offer), &[unoffered_file]).is_err());
    }

    #[test]
    fn compare_places_handles_backward_and_conflicts() {
        let base_rev = id('1');
        let next_rev = id('2');
        let other_rev = id('3');
        let local = Place {
            locator: BookPosition {
                spine: 3,
                source: 500,
            },
            revision: base_rev.clone(),
            base: Some(base_rev.clone()),
            passage: None,
        };
        // Peer intentionally moved backward from our synced revision: must apply, not conflict.
        let backward = Place {
            locator: BookPosition {
                spine: 1,
                source: 40,
            },
            revision: next_rev.clone(),
            base: Some(base_rev.clone()),
            passage: None,
        };
        assert_eq!(compare_places(Some(&local), &backward), PlaceChange::Apply);

        // Divergent edit from an unrelated base is a conflict.
        let divergent = Place {
            locator: BookPosition {
                spine: 4,
                source: 10,
            },
            revision: other_rev,
            base: None,
            passage: None,
        };
        assert_eq!(
            compare_places(Some(&local), &divergent),
            PlaceChange::Conflict
        );
    }
}

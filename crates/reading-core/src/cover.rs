//! The cover the user chose for a book or a comic, as devices tell each other.

use serde::{Deserialize, Serialize};

/// Which part of a picture is the cover, in ten-thousandths of its sides.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Frame {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Frame {
    pub const ONE: u16 = 10_000;
    pub const ALL: Self = Self {
        x: 0,
        y: 0,
        w: Self::ONE,
        h: Self::ONE,
    };

    pub fn is_valid(&self) -> bool {
        let fits = |at: u16, size: u16| size > 0 && u32::from(at) + u32::from(size) <= 10_000;
        fits(self.x, self.w) && fits(self.y, self.h)
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self::ALL
    }
}

/// Without a picture and not a card it is the cover from the file: going back
/// to that is a choice too, which other devices must hear of.
#[derive(Clone, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CoverMark {
    /// Unix milliseconds of the choice. First, so that the later mark is the
    /// greater one, and all devices agree on one of two made at once.
    pub at: u64,
    /// SHA-256 of the kept picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The drawn cover with the title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card: bool,
    #[serde(default)]
    pub frame: Frame,
    /// The whole picture on its edge colour, whatever `frame` says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

impl CoverMark {
    pub fn original(at: u64) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    pub fn title_card(at: u64) -> Self {
        Self {
            card: true,
            ..Self::original(at)
        }
    }

    pub fn is_original(&self) -> bool {
        self.picture.is_none() && !self.card
    }

    pub fn is_valid(&self) -> bool {
        self.at > 0 && self.frame.is_valid() && self.picture.as_deref().is_none_or(is_picture)
    }

    /// Whether `incoming` replaces `local`.
    pub fn newer(local: Option<&Self>, incoming: &Self) -> bool {
        incoming.is_valid() && local.is_none_or(|l| incoming > l)
    }
}

/// Whether `name` can name a kept picture: SHA-256 in lowercase hex.
pub fn is_picture(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_choice_wins_and_a_bad_one_never() {
        let (one, two) = (CoverMark::original(5), CoverMark::title_card(5));
        assert!(CoverMark::newer(None, &one));
        // Made at the same moment: one of them wins on both devices.
        assert_ne!(
            CoverMark::newer(Some(&one), &two),
            CoverMark::newer(Some(&two), &one)
        );
        assert!(CoverMark::newer(Some(&two), &CoverMark::original(6)));
        assert!(!CoverMark::newer(Some(&two), &two.clone()));
        let picture = |name: &str| CoverMark {
            picture: Some(name.into()),
            ..CoverMark::original(9)
        };
        assert!(CoverMark::newer(Some(&two), &picture(&"a1".repeat(32))));
        assert!(!CoverMark::newer(None, &picture("../../x")));
        let mut out = picture(&"a1".repeat(32));
        out.frame.x = 1;
        assert!(!CoverMark::newer(None, &out));
        assert!(!CoverMark::newer(None, &CoverMark::default()));
    }

    #[test]
    fn a_mark_from_another_version_is_read() {
        let mark: CoverMark = serde_json::from_str(r#"{"at":7,"sparkles":true}"#).unwrap();
        assert_eq!(mark, CoverMark::original(7));
        let text = serde_json::to_string(&CoverMark::title_card(7)).unwrap();
        assert_eq!(serde_json::from_str::<CoverMark>(&text).unwrap().at, 7);
    }
}

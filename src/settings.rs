//! Settings that apply everywhere, from the Settings window (⚙): `settings.json` in
//! [`crate::models::app_dir`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Rate the writing style of Chinese books with a local language model
    /// ([`crate::style`]) and count it toward their difficulty and the
    /// reading path.
    pub writing_style: bool,
    /// Percentage points of running words known that one point of writing
    /// style counts for ([`crate::style::target_offset`]).
    pub style_weight: f32,
    /// Leave words that occur only once in a book out of its known-word
    /// shares, difficulty and the reading path
    /// ([`crate::anki::BookCoverage::compute`], [`crate::plan::Library::build`]).
    pub skip_hapax: bool,
    /// Default reading speeds, for the Library and each book's Overview (where
    /// a book's speed can be changed on its own to try another).
    /// Characters per minute. Used when `cpm_by_hand` is on, and until a
    /// speed is measured in the reader otherwise.
    pub cpm: f32,
    /// Use `cpm` instead of the speed measured in the reader.
    pub cpm_by_hand: bool,
    /// Size of the interface's text, as a factor of the default
    /// ([`Settings::text_scale`] keeps it in range).
    pub ui_text: f32,
    /// Show the mascot (the app's `mascot` module).
    pub mascot: bool,
    /// He stays in the reader too, instead of only coming out for the goal.
    pub mascot_in_reader: bool,
    /// Where he was dragged to: shares (0 to 1) of the room the window leaves
    /// beside and above him, so that he stays in the window at any size.
    /// `None`: the lower right corner.
    pub mascot_pos: Option<[f32; 2]>,
    /// Keyboard shortcuts changed from their defaults, by action, as
    /// `Ctrl+Shift+K` (empty: none). Read by the app's `shortcuts` module.
    pub shortcuts: BTreeMap<String, String>,
    /// Importing DuChinese stories (the app's `duchinese` module).
    pub duchinese: DuChinese,
}

/// How DuChinese stories are imported and kept up to date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuChinese {
    /// Where imported books are saved; `None`: `DuChinese books` in the app folder
    /// (`duchinese` there is the cache).
    pub folder: Option<PathBuf>,
    /// New imports in Traditional characters (DuChinese's own `tc_hanzi`).
    pub traditional: bool,
    /// Each paragraph followed by DuChinese's English translation of it.
    pub translations: bool,
    /// Download DuChinese's native narration for each chapter; the reader
    /// plays it synced to the text instead of TTS.
    pub audio: bool,
    /// Check imported stories for new chapters and add them on their own.
    pub auto_update: bool,
    /// Fetch every story's first chapter to show how much of it is known
    /// (asked for, at the user's own risk).
    pub fit_all: bool,
}

impl Default for DuChinese {
    fn default() -> Self {
        DuChinese {
            folder: None,
            traditional: false,
            translations: false,
            audio: true,
            auto_update: true,
            fit_all: false,
        }
    }
}

impl DuChinese {
    /// The folder imported books go to.
    pub fn folder(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(|| crate::models::app_dir().join("DuChinese books"))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            writing_style: false,
            style_weight: crate::style::DEFAULT_WEIGHT,
            skip_hapax: false,
            cpm: 300.0,
            cpm_by_hand: false,
            ui_text: 1.0,
            mascot: true,
            mascot_in_reader: false,
            mascot_pos: None,
            shortcuts: BTreeMap::new(),
            duchinese: DuChinese::default(),
        }
    }
}

/// What [`Settings::ui_text`] may be.
pub const UI_TEXT: std::ops::RangeInclusive<f32> = 0.75..=1.5;

impl Settings {
    /// [`Settings::ui_text`], within [`UI_TEXT`].
    pub fn text_scale(&self) -> f32 {
        if self.ui_text.is_finite() {
            self.ui_text.clamp(*UI_TEXT.start(), *UI_TEXT.end())
        } else {
            1.0
        }
    }

    fn path() -> PathBuf {
        crate::models::app_dir().join("settings.json")
    }

    /// Missing → defaults; unreadable → defaults, the file kept aside
    /// ([`crate::saver::load_json`]).
    pub fn load() -> Self {
        crate::saver::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        crate::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scale_defaults_and_stays_in_range() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.text_scale(), 1.0);
        for (set, got) in [(1.2, 1.2), (9.0, 1.5), (0.0, 0.75), (f32::NAN, 1.0)] {
            let s = Settings {
                ui_text: set,
                ..Settings::default()
            };
            assert_eq!(s.text_scale(), got);
        }
    }
}

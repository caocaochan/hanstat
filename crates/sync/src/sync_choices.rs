//! What a sync can include, as both apps show it: one name, explanation and
//! group per choice. Each covers one or more fields of [`PeerSyncPrefs`].

use crate::lan::PeerSyncPrefs;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Part {
    /// A field of [`PeerSyncPrefs`], or `progress:<bit>`.
    pub key: &'static str,
    pub name: &'static str,
    /// Only under "More choices": the choice neither counts nor changes it.
    pub extra: bool,
}

const fn part(key: &'static str, name: &'static str) -> Part {
    Part {
        key,
        name,
        extra: false,
    }
}

const fn extra(key: &'static str, name: &'static str) -> Part {
    Part {
        key,
        name,
        extra: true,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Choice {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub parts: &'static [Part],
}

/// How much of a choice is on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Off,
    Some,
    On,
}

const READING: &str = "Books and reading";
const WORDS: &str = "Words";
const FILES: &str = "Files";
const SETTINGS: &str = "Settings";

pub const CHOICES: &[Choice] = &[
    Choice {
        id: "books",
        group: READING,
        name: "Books",
        about: "The book files, so every device has the same library",
        parts: &[part("book_files", "Book files")],
    },
    Choice {
        id: "positions",
        group: READING,
        name: "Positions",
        about: "Where you stopped reading, and which books Recent shows",
        parts: &[
            part("places", "Positions"),
            part("hidden_recent", "Books hidden from Recent"),
        ],
    },
    Choice {
        id: "notes",
        group: READING,
        name: "Bookmarks and notes",
        about: "Bookmarks, saved passages and your notes",
        parts: &[part("saved_items", "Bookmarks and notes")],
    },
    Choice {
        id: "comics",
        group: READING,
        name: "Comics",
        about: "Where you stopped, bookmarks and corrected text in Comics (experimental). \
                Not the files, pages or sign-ins",
        parts: &[part("comics", "Comics")],
    },
    Choice {
        id: "time",
        group: READING,
        name: "Reading time and goals",
        about: "Reading sessions, streaks, daily goals and the reading timer",
        parts: &[
            part("sessions", "Reading time"),
            part("tracker", "Goals and timer"),
            part("goal_history", "Past goals"),
            part("reading_speeds", "Reading speeds"),
        ],
    },
    Choice {
        id: "progress",
        group: READING,
        name: "Progress history",
        about: "Everything behind the Progress page, including words you looked up. Can be large. \
                Needs Reading time, Known words and Saved words",
        parts: &[
            part("progress:1", "Progress goals"),
            part("progress:2", "Reading history"),
            part("progress:4", "Word history"),
            part("progress:8", "Anki history"),
        ],
    },
    Choice {
        id: "words",
        group: WORDS,
        name: "Known words and lists",
        about: "Known words, levels, languages, the Reading path and your word corrections",
        parts: &[
            part("vocabulary", "Known words and levels"),
            part("studied_languages", "Languages"),
            part("reading_plan", "Reading path"),
            part("book_analysis", "Book analysis"),
            part("analysis_overrides", "Book corrections"),
            part("user_dict_overrides", "Word corrections"),
            part("skip_hapax", "Skipping words that appear once"),
        ],
    },
    Choice {
        id: "saved_words",
        group: WORDS,
        name: "Saved words",
        about: "Words you saved while reading",
        parts: &[part("saved_words", "Saved words")],
    },
    Choice {
        id: "anki",
        group: WORDS,
        name: "Anki",
        about: "Decks, note types, card fields, and known Anki words across devices",
        parts: &[
            part("anki_settings", "Anki settings"),
            part("anki_known", "Anki known words"),
        ],
    },
    Choice {
        id: "review_cards",
        group: WORDS,
        name: "Review cards",
        about: "Flashcard decks, cards, schedules and review history",
        parts: &[part("review_cards", "Review cards")],
    },
    Choice {
        id: "audio",
        group: FILES,
        name: "Audio",
        about: "Audio that came with books, and Read aloud clips",
        parts: &[part("audio", "Audio")],
    },
    Choice {
        id: "review_media",
        group: FILES,
        name: "Card pictures and audio",
        about: "Pictures and sounds on your flashcards. Off by default on Dropbox",
        parts: &[part("review_media", "Card pictures and audio")],
    },
    Choice {
        id: "dictionaries",
        group: FILES,
        name: "Dictionaries",
        about: "The dictionaries themselves, so you install each only once",
        parts: &[part("dict_bundles", "Dictionaries")],
    },
    Choice {
        id: "fonts",
        group: FILES,
        name: "Fonts",
        about: "Reader fonts you added",
        parts: &[part("custom_fonts", "Fonts")],
    },
    Choice {
        id: "backgrounds",
        group: FILES,
        name: "Reader backgrounds",
        about: "Background pictures you added",
        parts: &[part("vn_backgrounds", "Reader backgrounds")],
    },
    Choice {
        id: "goal_sound",
        group: FILES,
        name: "Goal sound and mascot",
        about: "Your sound for a reached goal, and the mascot's settings",
        parts: &[part("mascot_sound", "Goal sound and mascot")],
    },
    Choice {
        id: "look",
        group: SETTINGS,
        name: "Reader look",
        about: "Reader theme, font, spacing, text direction and Read aloud settings",
        parts: &[
            part("typography", "Font and spacing"),
            part("direction", "Text direction"),
            part("theme", "Reader theme"),
            part("custom_themes", "Your own themes"),
            part("reader_presets", "Reader presets"),
            part("reader_prefs", "Reader options"),
            part("tts_prefs", "Read aloud settings"),
        ],
    },
    Choice {
        id: "popup",
        group: SETTINGS,
        name: "Dictionary order and popup",
        about: "The order of dictionaries, which are on, and how the popup looks",
        parts: &[
            part("dict_order", "Dictionary order"),
            part("dict_enabled", "Dictionaries on or off"),
            part("popup_settings", "Popup settings"),
        ],
    },
    Choice {
        id: "library",
        group: SETTINGS,
        name: "Library columns, titles and covers",
        about: "Titles, authors and covers you changed, tags, read marks, your own columns and where \
                books came from",
        parts: &[
            part("shelf", "Titles, covers, tags and read marks"),
            part("custom_columns", "Your own columns"),
            part("book_style_ratings", "Style ratings"),
            part("catalogues", "Catalogue books"),
            part("lastingtales", "LastingTales links"),
            extra("column_layout", "Which columns show, and their order"),
        ],
    },
    Choice {
        id: "app_theme",
        group: SETTINGS,
        name: "App theme",
        about: "Light or dark, and the app's colours",
        parts: &[part("app_appearance", "App theme")],
    },
    Choice {
        id: "layout",
        group: SETTINGS,
        name: "Same font size everywhere",
        about: "Font size and margins on all devices. Off: each screen keeps its own",
        parts: &[part(
            "sync_layout_across_form_factors",
            "Same font size everywhere",
        )],
    },
    Choice {
        id: "shortcuts",
        group: SETTINGS,
        name: "Shortcuts",
        about: "Keyboard shortcuts you changed",
        parts: &[part("shortcuts", "Shortcuts")],
    },
];

pub fn choice(id: &str) -> Option<&'static Choice> {
    CHOICES.iter().find(|c| c.id == id)
}

/// The parts that are on.
pub fn on_parts(prefs: PeerSyncPrefs) -> Vec<&'static str> {
    let v = serde_json::to_value(prefs).unwrap_or_default();
    let on = |key: &str| match key.strip_prefix("progress:") {
        Some(bit) => bit.parse().is_ok_and(|bit: u8| prefs.progress & bit != 0),
        None => v[key] == true,
    };
    let parts = CHOICES.iter().flat_map(|c| c.parts);
    parts.map(|p| p.key).filter(|key| on(key)).collect()
}

pub fn set_part(prefs: PeerSyncPrefs, key: &str, on: bool) -> PeerSyncPrefs {
    if let Some(bit) = key.strip_prefix("progress:") {
        let bit: u8 = bit.parse().unwrap_or(0);
        let mut next = prefs;
        next.progress = if on {
            prefs.progress | bit
        } else {
            prefs.progress & !bit
        };
        return next;
    }
    let Ok(Value::Object(mut v)) = serde_json::to_value(prefs) else {
        return prefs;
    };
    if let Some(field) = v.get_mut(key).filter(|f| f.is_boolean()) {
        *field = on.into();
    }
    serde_json::from_value(v.into()).unwrap_or(prefs)
}

impl Choice {
    /// `on` is from [`on_parts`]; `hidden` parts don't exist in this build.
    pub fn state(&self, on: &[&str], hidden: &[&str]) -> State {
        let mut parts = self
            .parts
            .iter()
            .filter(|p| !p.extra && !hidden.contains(&p.key))
            .map(|p| on.contains(&p.key));
        let first = parts.next().unwrap_or(false);
        match (first, parts.all(|p| p == first)) {
            (_, false) => State::Some,
            (true, _) => State::On,
            (false, _) => State::Off,
        }
    }

    /// Switch all of it on, or off if it was.
    pub fn toggle(&self, prefs: PeerSyncPrefs, hidden: &[&str]) -> PeerSyncPrefs {
        let on = self.state(&on_parts(prefs), hidden) != State::On;
        self.parts
            .iter()
            .filter(|p| !p.extra)
            .fold(prefs, |prefs, p| set_part(prefs, p.key, on))
    }
}

/// The names of what is on in `other` but not in `prefs`, to offer it.
pub fn missing(prefs: PeerSyncPrefs, other: PeerSyncPrefs) -> Vec<&'static str> {
    let (here, there) = (on_parts(prefs), on_parts(other));
    CHOICES
        .iter()
        .filter(|c| {
            c.parts
                .iter()
                .any(|p| there.contains(&p.key) && !here.contains(&p.key))
        })
        .map(|c| c.name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_setting_is_in_one_choice() {
        let Value::Object(fields) = serde_json::to_value(PeerSyncPrefs::default()).unwrap() else {
            panic!()
        };
        let mut want: BTreeSet<String> = fields.keys().cloned().collect();
        want.remove("progress");
        want.extend([1, 2, 4, 8].map(|b| format!("progress:{b}")));
        let parts: Vec<_> = CHOICES.iter().flat_map(|c| c.parts).collect();
        let got: BTreeSet<String> = parts.iter().map(|p| p.key.to_owned()).collect();
        assert_eq!(parts.len(), got.len());
        assert_eq!(got, want);
        let ids: BTreeSet<_> = CHOICES.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), CHOICES.len());
    }

    #[test]
    fn a_choice_sets_all_its_parts() {
        let start = PeerSyncPrefs::default();
        let on = on_parts(start);
        for c in CHOICES {
            assert_ne!(c.state(&on, &[]), State::Some, "{}", c.id);
            let other = c.toggle(start, &[]);
            assert_ne!(c.state(&on_parts(other), &[]), c.state(&on, &[]));
            assert_eq!(c.toggle(other, &[]), start, "{}", c.id);
        }
        // Only some of it on: a click turns on the rest.
        let time = choice("time").unwrap();
        let some = set_part(start, "goal_history", false);
        assert_eq!(time.state(&on_parts(some), &[]), State::Some);
        assert_eq!(time.state(&on_parts(some), &["goal_history"]), State::On);
        assert_eq!(time.toggle(some, &[]), start);
        // The part under More choices is on its own.
        let library = choice("library").unwrap();
        let layout = set_part(start, "column_layout", true);
        assert_eq!(library.state(&on_parts(layout), &[]), State::On);
        assert!(library.toggle(layout, &[]).column_layout);
        assert_eq!(set_part(start, "progress:4", true).progress, 4);
        assert_eq!(set_part(start, "no such", true), start);
        assert_eq!(
            missing(start, PeerSyncPrefs::for_new_pair()),
            ["Card pictures and audio", "Dictionaries"]
        );
    }
}

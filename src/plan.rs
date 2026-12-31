//! Desktop Reading Path wrapper over [`hanstat_stats::plan`]: adds
//! desktop `plan.json` [`Settings`] persistence and [`Profile`] /
//! [`crate::profile::Positions`] adapters.

use crate::anki::Knowledge;
use crate::profile::{self, Profile};
use hanstat_reading_core::lang::Lang;
use hanstat_stats::plan as core;
use hanstat_sync::lan::ReinforceMark;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

pub use hanstat_stats::plan::{
    BookData, BookPositions, BookProfile, DEFAULT_LOOKAHEAD, DuChineseOut, Key, Known, LibBook,
    Mode, OPENING, Objective, Params, Path, PosSection, SEARCH_BUDGET, Step, Study, width_for,
};

/// The Reading path's choices, saved in `plan.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Learn while reading, or study before each book.
    pub mode: Mode,
    /// What makes one order better than another, in either mode.
    pub objective: Objective,
    /// Study a fixed number of words before each book instead of to a target.
    pub fixed: bool,
    pub target: f64,
    pub learn: usize,
    pub incidental_on: bool,
    pub incidental: u32,
    pub lookahead: f32,
    /// Marking a book read: the share of its words occurring at least
    /// `read_min_count` times that count as known
    /// ([`crate::known::read_selection`]), as last chosen.
    pub read_percent: u8,
    pub read_min_count: u32,
    /// Keep each series' books together, in either mode ([`Params::keep_series`]).
    pub keep_series: bool,
    /// History ids of the books left out of the path.
    pub left_out: Vec<String>,
    /// DuChinese imports kept off the path altogether.
    pub duchinese_out: DuChineseOut,
    /// The reading order set by hand (History ids), one per language.
    pub manual: HashMap<String, Vec<String>>,
    /// When each language's order was set (by tag), and from which recently
    /// learned words, for sync and for naming the order in use.
    pub ordered: HashMap<String, ReinforceMark>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_millis() as u64)
}

/// The key of `lang`'s manual order: its English name (`"Chinese"`).
fn manual_key(lang: Lang) -> &'static str {
    lang.name()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Read,
            objective: Objective::Peak,
            fixed: false,
            target: 95.0,
            learn: 300,
            incidental_on: false,
            incidental: 10,
            lookahead: DEFAULT_LOOKAHEAD,
            read_percent: 90,
            read_min_count: 10,
            keep_series: false,
            left_out: Vec::new(),
            duchinese_out: DuChineseOut::Articles,
            manual: HashMap::new(),
            ordered: HashMap::new(),
        }
    }
}

impl Settings {
    pub fn path() -> std::path::PathBuf {
        crate::models::app_dir().join("plan.json")
    }

    /// Missing → defaults; unreadable → defaults and a warning.
    pub fn load() -> (Settings, Option<String>) {
        // An unreadable file is kept aside and reported by the saver.
        (
            crate::saver::load_json(&Self::path()).unwrap_or_default(),
            None,
        )
    }

    pub fn save(&self) -> Result<(), String> {
        crate::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }

    pub fn params(&self) -> Params {
        match self.mode {
            Mode::Read => Params {
                study: Study::Read {
                    percent: self.read_percent,
                    min_count: self.read_min_count,
                },
                objective: self.objective,
                incidental: None,
                lookahead: 0.0,
                keep_series: self.keep_series,
            },
            Mode::Study => Params {
                study: if self.fixed {
                    Study::Fixed(self.learn)
                } else {
                    Study::Target(self.target)
                },
                objective: self.objective,
                incidental: self.incidental_on.then_some(self.incidental),
                lookahead: self.lookahead,
                keep_series: self.keep_series,
            },
        }
    }

    /// The hand-set order, if any.
    pub fn manual_order(&self, lang: Lang) -> Option<&Vec<String>> {
        self.manual.get(manual_key(lang))
    }

    pub fn set_manual_order(&mut self, lang: Lang, ids: Vec<String>) {
        self.set_order(
            lang,
            ids,
            ReinforceMark {
                at: now(),
                ..Default::default()
            },
        )
    }

    /// Book `old` has another file now: it keeps its place in every hand-set
    /// order. `false` if it is in none.
    pub fn rekey(&mut self, old: &str, new: &str) -> bool {
        let mut changed = false;
        for ids in self.manual.values_mut().chain([&mut self.left_out]) {
            if let Some(at) = ids.iter().position(|id| id == old) {
                changed = true;
                if ids.iter().any(|id| id == new) {
                    ids.remove(at);
                } else {
                    new.clone_into(&mut ids[at]);
                }
            }
        }
        changed
    }

    /// An order that repeats the words learned in the last `days`.
    pub fn set_reinforced(&mut self, lang: Lang, ids: Vec<String>, days: u32, floor: u8) {
        self.set_order(
            lang,
            ids,
            ReinforceMark {
                days,
                floor,
                at: now(),
            },
        )
    }

    pub fn clear_manual_order(&mut self, lang: Lang) {
        self.set_manual_order(lang, vec![])
    }

    /// The days and lowest known share behind the order in use, unless it was
    /// made by hand.
    pub fn reinforced(&self, lang: Lang) -> Option<ReinforceMark> {
        self.ordered.get(lang.tag()).copied().filter(|m| m.days > 0)
    }

    pub fn set_order(&mut self, lang: Lang, ids: Vec<String>, mark: ReinforceMark) {
        if ids.is_empty() {
            self.manual.remove(manual_key(lang));
        } else {
            self.manual.insert(manual_key(lang).to_owned(), ids);
        }
        self.ordered.insert(lang.tag().to_owned(), mark);
    }
}

/// A book for [`Library::rebuild`].
pub enum Source {
    /// Read from its profile, with where its words occur when known.
    Read(Profile, Option<profile::Positions>),
    /// The book at this index in the earlier library, as it was read there.
    Kept(usize),
}

fn to_book_positions(p: profile::Positions) -> BookPositions {
    BookPositions {
        sections: p
            .sections
            .into_iter()
            .map(|s| PosSection {
                href: s.href,
                start: s.start,
                words: s.words,
            })
            .collect(),
        words: p.words,
    }
}

fn to_book_profile(title: String, p: Profile, pos: Option<profile::Positions>) -> BookProfile {
    BookProfile {
        id: p.id,
        title,
        segmenter: p.segmenter,
        words: p.words,
        names: p.names,
        positions: pos.map(to_book_positions),
    }
}

/// Desktop wrapper around [`hanstat_stats::plan::Library`].
#[derive(Clone, Debug)]
pub struct Library(pub core::Library);

impl Deref for Library {
    type Target = core::Library;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Library {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Library {
    /// `books`: (title, profile). `fold` must be the
    /// knowledge's (see [`Library::fold_for`]). `skip_hapax`: leave out a
    /// book's words that occur only once in it, as the Overview does.
    pub fn build(fold: bool, skip_hapax: bool, books: Vec<(String, Profile)>) -> Library {
        Self::build_with(
            fold,
            skip_hapax,
            books.into_iter().map(|(t, p)| (t, p, None)).collect(),
        )
    }

    /// [`Library::build`], with where each book's words occur, where known
    /// ([`crate::profile::Positions`] made with that profile).
    pub fn build_with(
        fold: bool,
        skip_hapax: bool,
        books: Vec<(String, Profile, Option<profile::Positions>)>,
    ) -> Library {
        let profiles = books
            .into_iter()
            .map(|(t, p, pos)| to_book_profile(t, p, pos))
            .collect();
        Library(core::Library::build_profiles(fold, skip_hapax, profiles))
    }

    /// [`Library::build_with`], with books that have not changed since
    /// `old` was built taken from it ([`Source::Kept`]) instead of read
    /// again. `old` must have been built with the same `fold` and
    /// `skip_hapax`. The library is the same as one built from the files.
    pub fn rebuild(
        fold: bool,
        skip_hapax: bool,
        books: Vec<(String, Source)>,
        old: Option<&Library>,
    ) -> Library {
        let src = books
            .into_iter()
            .map(|(t, s)| match s {
                Source::Read(p, pos) => {
                    let bp = to_book_profile(t.clone(), p, pos);
                    (t, core::Source::Read(bp))
                }
                Source::Kept(i) => (t, core::Source::Kept(i)),
            })
            .collect();
        Library(core::Library::rebuild_profiles(
            fold,
            skip_hapax,
            src,
            old.map(|o| &o.0),
        ))
    }

    /// The folding a library must be built with to match `k`.
    pub fn fold_for(k: Option<&Knowledge>, match_across_scripts: bool) -> bool {
        core::Library::fold_for(k.map(|k| &**k), match_across_scripts)
    }

    /// The library's words that `k` knows.
    pub fn known(&self, k: Option<&Knowledge>) -> Known {
        self.0.known(k.map(|k| &**k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duchinese_out_rule_and_old_files() {
        use DuChineseOut::*;
        assert!(!Nothing.leaves_out(true) && !Nothing.leaves_out(false));
        assert!(Articles.leaves_out(true) && !Articles.leaves_out(false));
        assert!(All.leaves_out(true) && All.leaves_out(false));
        // A plan.json from before the setting: articles kept off.
        let old: Settings = serde_json::from_str(r#"{"mode":"read"}"#).unwrap();
        assert_eq!(old.duchinese_out, Articles);
        let s = Settings {
            duchinese_out: All,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.duchinese_out, All);
    }

    #[test]
    fn settings_default_to_learning_while_reading() {
        let s: Settings = serde_json::from_str(r#"{"fixed": true, "learn": 50}"#).unwrap();
        assert_eq!(
            (s.mode, s.objective, s.fixed, s.learn),
            (Mode::Read, Objective::Peak, true, 50)
        );
        assert_eq!(
            s.params().study,
            Study::Read {
                percent: 90,
                min_count: 10
            }
        );
        let mut t = s.clone();
        t.mode = Mode::Study;
        t.objective = Objective::Total;
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains(r#""mode":"study""#) && json.contains(r#""objective":"total""#));
        let u: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(u, t);
        assert_eq!(u.params().study, Study::Fixed(50));
        assert_eq!(u.params().objective, Objective::Total);
    }

    #[test]
    fn keep_series_is_saved_and_off_in_older_files() {
        let s: Settings = serde_json::from_str(r#"{"mode": "study", "target": 98.0}"#).unwrap();
        assert!(!s.keep_series && !s.params().keep_series);
        let mut t = s.clone();
        t.keep_series = true;
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains(r#""keep_series":true"#));
        let u: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(u, t);
        assert!(u.params().keep_series);
        t.mode = Mode::Read;
        assert!(t.params().keep_series);
    }
}

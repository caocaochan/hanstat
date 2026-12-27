//! What the user set about learning: for all decks, and what a deck does
//! differently.

use crate::Result;
use crate::card::Side;
use crate::controls::ControllerMap;
use crate::own::{Own, TEXT_KINDS};
use crate::store::{Act, Deck, get};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const LEAST_RETENTION: f64 = 0.70;
pub const MOST_RETENTION: f64 = 0.97;
pub const DEFAULT_LEARN_AHEAD: u16 = 20;
pub const MIN_LEARN_AHEAD: u16 = 5;
pub const MAX_LEARN_AHEAD: u16 = 60;
pub const LEARN_AHEAD_STEP: u16 = 5;
const KEY: &str = "rules";
pub(crate) const TIMES_KEY: &str = "rules.times";

/// Which new cards come first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// Words of the book being read, then as added.
    Book,
    Random,
    #[default]
    #[serde(other)]
    Added,
}

/// For all decks together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub new: u32,
    /// `None`, unless the user wants a limit: whatever is due is shown.
    pub repeats: Option<u32>,
    /// The chance of knowing a card on the day it comes back.
    pub retention: f64,
    /// Minutes after midnight.
    pub day_starts: u16,
    /// Dates may move by a few days, so that cards that were learned together
    /// don't always come together: the "fuzz" of FSRS, off as there.
    pub fuzz: bool,
    /// Minutes ahead of schedule to pull same-day learning/relearning cards
    /// when no other cards are ready ("learn ahead"). `None` (off) by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learn_ahead: Option<u16>,
    /// Of the cards of one note only one a day.
    pub apart: bool,
    pub order: Order,
    /// All four answers, else Again and Good.
    pub four: bool,
    /// When a card comes back stands on the answers.
    pub dates: bool,
    /// Sounds play by themselves.
    pub sound: bool,
    /// Seconds after which a card is pointed out as taking long. `None`:
    /// never.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow: Option<u16>,
    /// Show another sentence from books already read on 1 in 4 mature repeats.
    pub fresh_sentences: bool,
    /// Snap accepted strokes on the writing pad to the clean guide path.
    /// Off: keeps the user's raw drawn strokes to compare handwriting.
    pub snap_strokes: bool,
    /// Card types created when pressing `+` in the reader popup (multi-select; defaults to `[Word]`).
    pub plus_kinds: Vec<Own>,
    /// Target deck ID per language tag (`"zh"`, `"ja"`, …) for cards added via `+` in the popup.
    /// Absent or deleted deck falls back to `<Language> · Words from books`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plus_decks: BTreeMap<String, i64>,
    /// Whether standalone Writing cards (`Own::Write`) count toward known-word status.
    /// Off by default so writing practice stays separate from reading knowledge.
    pub writing_counts_as_known: bool,
    /// Show the mascot on the Finish screen.
    pub mascot: bool,
    /// Earn and display Review medals.
    pub medals: bool,
    /// Show 1.5 s celebratory confetti when finishing a round (never on E-Ink or reduced motion).
    pub confetti: bool,
    /// Game controller button mapping for studying.
    pub controller: ControllerMap,
    /// More new cards on this day, asked for by the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<(i32, u32)>,
    /// None until this day: the user is catching up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_new_before: Option<i32>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            new: 10,
            repeats: None,
            retention: 0.9,
            day_starts: 240,
            fuzz: false,
            learn_ahead: None,
            apart: true,
            order: Order::Book,
            four: false,
            dates: true,
            sound: true,
            slow: None,
            fresh_sentences: true,
            snap_strokes: true,
            plus_kinds: vec![Own::Word],
            plus_decks: BTreeMap::new(),
            writing_counts_as_known: false,
            mascot: true,
            medals: true,
            confetti: true,
            controller: ControllerMap::default(),
            more: None,
            no_new_before: None,
        }
    }
}

impl Rules {
    pub fn read(db: &Connection) -> Result<Self> {
        let rules = get(db, KEY)?.and_then(|r| serde_json::from_str(&r).ok());
        Ok(rules.unwrap_or_default())
    }
    pub fn read_times(db: &Connection) -> Result<std::collections::BTreeMap<String, i64>> {
        let times = get(db, TIMES_KEY)?.and_then(|r| serde_json::from_str(&r).ok());
        Ok(times.unwrap_or_default())
    }
    pub fn save(&self, act: &Act) -> Result<()> {
        let prev = Self::read(act).unwrap_or_default();
        let mut times = Self::read_times(act).unwrap_or_default();
        let now = crate::store::now_ms();
        if let (Ok(serde_json::Value::Object(a)), Ok(serde_json::Value::Object(b))) =
            (serde_json::to_value(&prev), serde_json::to_value(self))
        {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                if a.get(key) != b.get(key) {
                    let prev_t = times.get(key).copied().unwrap_or(0);
                    times.insert(key.clone(), now.max(prev_t + 1));
                }
            }
        }
        // Track per-language timestamps for `plus_decks` so concurrent offline
        // choices for different languages merge cleanly across devices.
        let lang_keys: std::collections::BTreeSet<&String> = prev
            .plus_decks
            .keys()
            .chain(self.plus_decks.keys())
            .collect();
        for lang in lang_keys {
            if prev.plus_decks.get(lang) != self.plus_decks.get(lang) {
                let tk = format!("plus_decks.{lang}");
                let prev_t = times.get(&tk).copied().unwrap_or(0);
                times.insert(tk, now.max(prev_t + 1));
            }
        }
        act.set(KEY, &serde_json::to_string(self)?)?;
        act.set(TIMES_KEY, &serde_json::to_string(&times)?)
    }
    /// Saves rules and per-field timestamps verbatim (used by sync merge).
    pub(crate) fn save_raw(
        &self,
        act: &Act,
        times: &std::collections::BTreeMap<String, i64>,
    ) -> Result<()> {
        act.set(KEY, &serde_json::to_string(self)?)?;
        act.set(TIMES_KEY, &serde_json::to_string(times)?)
    }
    /// New cards of all decks on `day`.
    pub fn new_on(&self, day: i32) -> u32 {
        match self.no_new_before {
            Some(before) if day < before => 0,
            _ => self.new,
        }
    }
    /// New cards the user wants on `day` beyond the limits.
    pub fn more_on(&self, day: i32) -> u32 {
        self.more.map_or(0, |(on, n)| if on == day { n } else { 0 })
    }
    /// Learn-ahead window in milliseconds (`0` when off, clamped to [`MAX_LEARN_AHEAD`]).
    pub fn learn_ahead_ms(&self) -> i64 {
        i64::from(self.learn_ahead.unwrap_or(0).min(MAX_LEARN_AHEAD)) * 60_000
    }
    /// Deduplicated, valid card types created by `+` in the reader popup (always at least one).
    pub fn effective_plus_kinds(&self) -> Vec<Own> {
        let mut out = Vec::new();
        for &own in &self.plus_kinds {
            if TEXT_KINDS.contains(&own) && !out.contains(&own) {
                out.push(own);
            }
        }
        if out.is_empty() {
            out.push(Own::Word);
        }
        out
    }

    /// Configured target deck for `+` in `lang`, if any.
    pub fn plus_deck(&self, lang: Lang) -> Option<i64> {
        self.plus_decks.get(lang.tag()).copied()
    }

    /// Sets or clears (`None` -> default `<Language> · Words from books`) the `+` target deck for `lang`.
    pub fn set_plus_deck(&mut self, lang: Lang, deck: Option<i64>) {
        match deck {
            Some(id) => {
                self.plus_decks.insert(lang.tag().to_owned(), id);
            }
            None => {
                self.plus_decks.remove(lang.tag());
            }
        }
    }
}

/// The rules with the decks they apply to. A deck takes over retention,
/// siblings and order from the one it is in. Its limits are its own: they
/// hold for it and everything inside, below the limits of all.
pub struct Decks {
    pub rules: Rules,
    all: HashMap<i64, Deck>,
}

impl Decks {
    pub fn read(db: &Connection) -> Result<Self> {
        let all = Deck::all(db)?.into_iter().map(|d| (d.id, d)).collect();
        Ok(Self {
            rules: Rules::read(db)?,
            all,
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &Deck> {
        self.all.values()
    }

    /// The deck and those it is in, from the inside out.
    pub fn path(&self, deck: i64) -> impl Iterator<Item = &Deck> {
        // Joining two devices could close a circle.
        let mut left = self.all.len();
        std::iter::successors(self.all.get(&deck), move |d| {
            left = left.checked_sub(1)?;
            d.parent.and_then(|p| self.all.get(&p))
        })
        .take(self.all.len())
    }

    /// `deck` and everything in it, without what is paused. `None`: all.
    pub fn active(&self, deck: Option<i64>) -> HashSet<i64> {
        let ids = self.all.keys().copied();
        ids.filter(|&id| {
            deck.is_none_or(|d| self.path(id).any(|p| p.id == d))
                && !self.path(id).any(|p| p.paused)
        })
        .collect()
    }

    fn option<T: DeserializeOwned>(&self, deck: i64, key: &str) -> Option<T> {
        let value = self.path(deck).find_map(|d| d.options.get(key))?;
        T::deserialize(value).ok()
    }

    pub fn retention(&self, deck: i64) -> f64 {
        let own = self
            .option(deck, "retention")
            .unwrap_or(self.rules.retention);
        let own = if own.is_finite() { own } else { 0.9 };
        own.clamp(LEAST_RETENTION, MOST_RETENTION)
    }
    pub fn apart(&self, deck: i64) -> bool {
        self.option(deck, "apart").unwrap_or(self.rules.apart)
    }
    pub fn order(&self, deck: i64) -> Order {
        self.option(deck, "order").unwrap_or(self.rules.order)
    }
    /// What the question shows; `None`: as the cards are made.
    pub fn ask(&self, deck: i64) -> Option<Side> {
        self.option(deck, "ask")
    }
    /// Whether its cards count as known words.
    pub fn known(&self, deck: i64) -> bool {
        self.option(deck, "known").unwrap_or(true)
    }
    /// The limits a deck has of its own.
    pub fn limits(&self, deck: i64) -> (Option<u32>, Option<u32>) {
        let own = |key: &str| -> Option<u32> {
            u32::deserialize(self.all.get(&deck)?.options.get(key)?).ok()
        };
        (own("new"), own("repeats"))
    }
}

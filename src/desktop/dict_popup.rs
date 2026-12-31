//! Real Yomitan dictionary lookup bridge for the GPUI Reader.
//!
//! Uses `hanstat::dict::lookup::Engine` directly on the user's imported
//! dictionaries in `hanstat::dict::root()`, parses structured-content / plain
//! Yomitan JSON glossaries into clean entries, and tones Pinyin syllables with
//! `hanstat_reading_core::pinyin::tones`.

use gpui::{Bounds, Pixels, Point};
use hanstat::anki_connect::{Client as AnkiClient, DEFAULT_URL, DuplicateScope, Note};
use hanstat::dict::lookup::{Engine, Group, JaHint, MarkedAs};
use hanstat::dict::{format as dict_format, import as dict_import, manage as dict_manage, split};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::pinyin;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Which modifier key triggers hover lookup (drop-in compatible with `popup_dictionary.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookupModifier {
    #[default]
    Shift,
    #[serde(alias = "Control", alias = "ctrl")]
    Ctrl,
    #[serde(alias = "alt")]
    Alt,
    /// Rest pointer on word without holding a modifier key.
    None,
}

#[allow(dead_code)]
impl LookupModifier {
    pub const ALL: [Self; 4] = [Self::Shift, Self::Ctrl, Self::Alt, Self::None];

    pub fn load() -> Self {
        PopupConfig::load().lookup_key
    }

    pub fn is_held(self, mods: &gpui::Modifiers) -> bool {
        match self {
            Self::Shift => mods.shift,
            Self::Alt => mods.alt,
            Self::Ctrl => mods.control || mods.platform,
            Self::None => true,
        }
    }

    /// True only when an explicit lookup modifier key (`Shift`/`Alt`/`Ctrl`) is actively held.
    /// Returns `false` for `LookupModifier::None` so hover-only lookup never blocks normal clicks,
    /// drag text selection, VN click-to-advance, or child-popup dismissal.
    pub fn is_modifier_held(self, mods: &gpui::Modifiers) -> bool {
        !matches!(self, Self::None) && self.is_held(mods)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::None => "No key (hover)",
        }
    }

    pub fn save(self) {
        let mut cfg = PopupConfig::load();
        cfg.lookup_key = self;
        cfg.save();
    }
}

/// Action returned by [`LookupKeyCloseTracker::on_modifier_state`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupKeyAction {
    None,
    TriggerLookup,
    DismissPopup,
}

/// Tracks a fresh lookup-key press (e.g. Shift) started while the dictionary popup
/// was already open: if released without opening a different lookup or pressing
/// another key / mouse button, the popup closes.
#[derive(Clone, Copy, Debug, Default)]
pub struct LookupKeyCloseTracker {
    prev_held: bool,
    watch: Option<(u64, u64, u64, usize, bool)>,
}

impl LookupKeyCloseTracker {
    pub fn reset(&mut self) {
        self.prev_held = false;
        self.watch = None;
    }

    pub fn on_other_input(&mut self) {
        if let Some(w) = &mut self.watch {
            w.4 = true;
        }
    }

    pub fn on_modifier_state(
        &mut self,
        held: bool,
        dismiss_enabled: bool,
        popup_open: bool,
        rev: (u64, u64, u64, usize),
    ) -> LookupKeyAction {
        let was_held = self.prev_held;
        self.prev_held = held;
        if held && !was_held {
            if dismiss_enabled && popup_open {
                self.watch = Some((rev.0, rev.1, rev.2, rev.3, false));
            } else {
                self.watch = None;
            }
            LookupKeyAction::TriggerLookup
        } else if !held && was_held {
            if let Some((r0, r1, r2, r3, other_input)) = self.watch.take()
                && dismiss_enabled
                && popup_open
                && !other_input
                && (r0, r1, r2, r3) == rev
            {
                return LookupKeyAction::DismissPopup;
            }
            LookupKeyAction::None
        } else {
            LookupKeyAction::None
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnkiCardProfile {
    pub deck: String,
    pub model: String,
    pub fields: Vec<(String, String)>,
    pub tags: String,
    pub duplicate_scope: DuplicateScope,
    pub check_all_models: bool,
    pub allow_duplicates: bool,
    /// When `true` (default), clicking "Add to Anki" sends directly (Shift+click previews);
    /// when `false`, clicking always opens the interactive Card Preview modal first.
    #[serde(default = "default_true")]
    pub quick_add: bool,
}

impl Default for AnkiCardProfile {
    fn default() -> Self {
        Self {
            deck: String::new(),
            model: String::new(),
            fields: Vec::new(),
            tags: "yedu".to_owned(),
            duplicate_scope: DuplicateScope::Deck,
            check_all_models: false,
            allow_duplicates: false,
            quick_add: true,
        }
    }
}

impl AnkiCardProfile {
    pub fn configured(&self) -> bool {
        !self.deck.trim().is_empty()
            && self
                .fields
                .iter()
                .any(|(name, template)| !name.trim().is_empty() && !template.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnkiCardSettings {
    pub enabled: bool,
    pub url: String,
    pub key: String,
    #[serde(flatten)]
    pub chinese: AnkiCardProfile,
    pub korean: AnkiCardProfile,
    pub japanese: AnkiCardProfile,
    pub english: AnkiCardProfile,
    pub german: AnkiCardProfile,
    pub french: AnkiCardProfile,
    pub spanish: AnkiCardProfile,
    pub indonesian: AnkiCardProfile,
    /// Legacy pre-2026.12.09.01 Korean deck field before Korean had its own profile.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub korean_deck: String,
}

impl Default for AnkiCardSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            url: DEFAULT_URL.to_owned(),
            key: String::new(),
            chinese: AnkiCardProfile::default(),
            korean: AnkiCardProfile::default(),
            japanese: AnkiCardProfile::default(),
            english: AnkiCardProfile::default(),
            german: AnkiCardProfile::default(),
            french: AnkiCardProfile::default(),
            spanish: AnkiCardProfile::default(),
            indonesian: AnkiCardProfile::default(),
            korean_deck: String::new(),
        }
    }
}

impl AnkiCardSettings {
    /// Migrate legacy `korean_deck` (from before Korean had a separate profile)
    /// into `self.korean` without disturbing an already-configured Korean profile.
    pub fn migrate_legacy(&mut self) {
        if self.korean_deck.is_empty() {
            return;
        }
        let deck = std::mem::take(&mut self.korean_deck);
        if self.korean == AnkiCardProfile::default() {
            self.korean = AnkiCardProfile {
                deck: if deck == self.chinese.deck {
                    String::new()
                } else {
                    deck
                },
                ..self.chinese.clone()
            };
        }
    }

    pub fn profile(&self, lang: hanstat_reading_core::lang::Lang) -> &AnkiCardProfile {
        use hanstat_reading_core::lang::Lang;
        match lang {
            Lang::Zh => &self.chinese,
            Lang::Ko => &self.korean,
            Lang::Ja => &self.japanese,
            Lang::En => &self.english,
            Lang::De => &self.german,
            Lang::Fr => &self.french,
            Lang::Es => &self.spanish,
            Lang::Id => &self.indonesian,
        }
    }

    pub fn profile_mut(&mut self, lang: hanstat_reading_core::lang::Lang) -> &mut AnkiCardProfile {
        use hanstat_reading_core::lang::Lang;
        match lang {
            Lang::Zh => &mut self.chinese,
            Lang::Ko => &mut self.korean,
            Lang::Ja => &mut self.japanese,
            Lang::En => &mut self.english,
            Lang::De => &mut self.german,
            Lang::Fr => &mut self.french,
            Lang::Es => &mut self.spanish,
            Lang::Id => &mut self.indonesian,
        }
    }
}

/// Full drop-in representation of `%LOCALAPPDATA%\hanstat\popup_dictionary.json`.
/// Unknown fields are preserved round-trip.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
    /// Local to this device. Absent keys keep today's UI, including controls added later.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hidden_controls: std::collections::BTreeSet<String>,
    pub lookup_key: LookupModifier,
    pub dismiss_on_lookup_key: bool,
    pub scan_delay_ms: u32,
    pub auto_hide: bool,
    pub hide_delay_ms: u32,
    pub freq_sort: Option<String>,
    pub show_dict_names: bool,
    pub show_freq: bool,
    pub harmonic_freq: bool,
    pub tone_colors: bool,
    pub tone_colors_word: bool,
    pub custom_tone_colors: Option<[[u8; 3]; 4]>,
    /// Japanese: draw the pitch-accent downstep line over the reading, from
    /// installed pitch dictionaries.
    pub pitch_line: bool,
    /// Japanese: colour the reading, and the headword, by accent pattern
    /// (平板, 頭高, 中高, 尾高). Off by default (user request 2026-12-15).
    pub pitch_colors: bool,
    pub pitch_colors_word: bool,
    pub custom_pitch_colors: Option<[[u8; 3]; 4]>,
    /// German / French: colour the grammatical gender badge (`der`/`die`/`das`, `le`/`la`)
    /// and/or headword by noun gender. Off by default.
    pub gender_colors: bool,
    pub gender_colors_word: bool,
    /// `[masculine, feminine, neuter]` custom RGB overrides (defaults: blue / red / green).
    pub custom_gender_colors: Option<[[u8; 3]; 3]>,
    /// Named gender color palette (`""` / `"theme"` / `"bright"` / `"pastel"` / `"custom"`).
    pub gender_palette: String,
    /// Give a word of the book that no dictionary has an entry of its own above the others. Off:
    /// only when there are no others.
    pub show_unlisted: bool,
    /// Show collapsible Kanji info cards when kanji dictionaries are installed.
    pub show_kanji: bool,
    pub show_lookups: bool,
    pub show_counts: bool,
    /// HSK / TOCFL / NIKL level pills under the headword.
    pub show_levels: bool,
    pub check_updates: bool,
    pub auto_install: bool,
    pub popup_size: Option<[f32; 2]>,
    pub font_size: Option<f32>,
    pub popup_theme: String,
    pub anki: AnkiCardSettings,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self {
            hidden_controls: Default::default(),
            lookup_key: LookupModifier::Shift,
            dismiss_on_lookup_key: true,
            scan_delay_ms: 250,
            auto_hide: false,
            hide_delay_ms: 0,
            freq_sort: None,
            show_dict_names: true,
            show_freq: true,
            harmonic_freq: true,
            tone_colors: true,
            tone_colors_word: false,
            custom_tone_colors: None,
            pitch_line: true,
            pitch_colors: false,
            pitch_colors_word: false,
            custom_pitch_colors: None,
            gender_colors: false,
            gender_colors_word: false,
            custom_gender_colors: None,
            gender_palette: String::new(),
            show_unlisted: true,
            show_kanji: true,
            show_lookups: true,
            show_counts: true,
            show_levels: true,
            check_updates: true,
            auto_install: false,
            popup_size: None,
            font_size: None,
            popup_theme: "pages".to_owned(),
            anki: AnkiCardSettings::default(),
            extra: Map::new(),
        }
    }
}

impl PopupConfig {
    pub fn shows(&self, key: &str) -> bool {
        !self.hidden_controls.contains(key)
    }

    pub fn show_gloss(&self, line: &hanstat_dict::gloss::GlossLine) -> bool {
        use hanstat_dict::gloss::{GlossLineKind::*, GlossPill};
        if line.summary != 0 {
            return true;
        }
        if !self.shows("tags")
            && line.spans.iter().all(|span| {
                span.link.is_none()
                    && match span.pill {
                        GlossPill::None => span.text.trim().is_empty(),
                        GlossPill::Own
                        | GlossPill::Variant
                        | GlossPill::Simplified
                        | GlossPill::Traditional => false,
                        _ => true,
                    }
            })
        {
            return false;
        }
        match line.kind {
            Example => self.shows("examples"),
            Note => self.shows("notes"),
            Footer => self.shows("sources"),
            Plain => true,
        }
    }

    /// A summary can still be useful when only some of its children are hidden.
    pub fn hidden_gloss_folds(
        &self,
        lines: &[hanstat_dict::gloss::GlossLine],
    ) -> std::collections::HashSet<u32> {
        let mut hidden = std::collections::HashSet::new();
        if ["tags", "examples", "notes", "sources"]
            .iter()
            .all(|k| self.shows(k))
        {
            return hidden;
        }
        for line in lines.iter().filter(|l| !self.show_gloss(l)) {
            hidden.extend(line.folds.iter().copied());
        }
        if !hidden.is_empty() {
            for line in lines
                .iter()
                .filter(|l| l.summary == 0 && self.show_gloss(l))
            {
                for fold in &line.folds {
                    hidden.remove(fold);
                }
            }
        }
        hidden
    }

    /// Keep the colour tied to the installed list even when some lists miss this word.
    pub fn frequency_badges(
        &self,
        freqs: &[AnkiFreqEntry],
        installed: &[String],
    ) -> Vec<(String, Option<usize>)> {
        if !self.show_freq {
            return Vec::new();
        }
        if self.harmonic_freq {
            return hanstat_reading_core::anki_template::harmonic_rank_for_entries(freqs)
                .map(|rank| (format!("Harmonic mean: {rank}"), None))
                .into_iter()
                .collect();
        }
        freqs
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let title = &entry.dict_title;
                let slot = installed.iter().position(|t| t == title).unwrap_or(i);
                let mut label = String::new();
                if self.show_dict_names && !title.is_empty() {
                    label.push_str(title);
                    label.push_str(": ");
                }
                for (j, (display, _)) in entry.values.iter().enumerate() {
                    if j > 0 {
                        label.push_str(", ");
                    }
                    label.push_str(display);
                }
                (label, Some(slot))
            })
            .collect()
    }

    pub fn path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("popup_dictionary.json")
    }

    fn legacy_reader_path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("reader.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path(), &Self::legacy_reader_path())
    }

    fn load_from(path: &Path, legacy_reader_path: &Path) -> Self {
        if let Ok(bytes) = hanstat::saver::read(path)
            && let Some(cfg) = Self::parse_tolerant(&bytes)
        {
            return cfg;
        }
        if !path.is_file()
            && let Ok(bytes) = hanstat::saver::read(legacy_reader_path)
            && let Some(cfg) = Self::parse_legacy_reader(&bytes)
        {
            return cfg;
        }
        Self::default()
    }

    /// Deserialize `popup_dictionary.json`, falling back per field (including
    /// nested `anki` and per-language Anki profiles) when one field fails to
    /// parse so all other dictionary and Anki settings survive.
    fn parse_tolerant(bytes: &[u8]) -> Option<Self> {
        if let Ok(mut cfg) = serde_json::from_slice::<Self>(bytes) {
            cfg.anki.migrate_legacy();
            return Some(cfg);
        }
        let Value::Object(map) = serde_json::from_slice::<Value>(bytes).ok()? else {
            return None;
        };
        let cleaned = Self::prune_invalid_fields(map, &[]);
        let mut cfg = serde_json::from_value::<Self>(Value::Object(cleaned)).ok()?;
        cfg.anki.migrate_legacy();
        Some(cfg)
    }

    /// Extract only popup-dictionary and Anki keys from a legacy `reader.json`
    /// (for users upgrading from builds before `popup_dictionary.json` existed),
    /// without pulling unrelated reader settings into `extra`.
    fn parse_legacy_reader(bytes: &[u8]) -> Option<Self> {
        const POPUP_KEYS: &[&str] = &[
            "lookup_key",
            "dismiss_on_lookup_key",
            "scan_delay_ms",
            "auto_hide",
            "hide_delay_ms",
            "freq_sort",
            "show_freq",
            "harmonic_freq",
            "tone_colors",
            "tone_colors_word",
            "custom_tone_colors",
            "pitch_line",
            "pitch_colors",
            "pitch_colors_word",
            "custom_pitch_colors",
            "show_lookups",
            "show_counts",
            "show_levels",
            "check_updates",
            "auto_install",
            "popup_size",
            "font_size",
            "popup_theme",
            "anki",
        ];
        let Value::Object(map) = serde_json::from_slice::<Value>(bytes).ok()? else {
            return None;
        };
        let mut subset = Map::new();
        for &key in POPUP_KEYS {
            if let Some(v) = map.get(key) {
                subset.insert(key.to_owned(), v.clone());
            }
        }
        if subset.is_empty() {
            return None;
        }
        let raw = serde_json::to_vec(&Value::Object(subset)).ok()?;
        Self::parse_tolerant(&raw)
    }

    fn probe_field_at_path(path: &[String], key: &str, val: Value) -> bool {
        let mut cur = Map::new();
        cur.insert(key.to_owned(), val);
        let mut wrapped = Value::Object(cur);
        for parent in path.iter().rev() {
            let mut outer = Map::new();
            outer.insert(parent.clone(), wrapped);
            wrapped = Value::Object(outer);
        }
        serde_json::from_value::<Self>(wrapped).is_ok()
    }

    fn prune_invalid_fields(map: Map<String, Value>, path: &[String]) -> Map<String, Value> {
        let mut cleaned = Map::with_capacity(map.len());
        for (k, v) in map {
            if Self::probe_field_at_path(path, &k, v.clone()) {
                cleaned.insert(k, v);
            } else if path.len() < 2
                && let Value::Object(sub) = v
            {
                let mut next_path = path.to_vec();
                next_path.push(k.clone());
                let sub_clean = Self::prune_invalid_fields(sub, &next_path);
                if !sub_clean.is_empty() {
                    cleaned.insert(k, Value::Object(sub_clean));
                }
            }
        }
        cleaned
    }

    pub fn save_from_sync(&self) {
        let p = Self::path();
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = hanstat::saver::write(&p, json);
        }
    }

    pub fn save(&self) {
        self.save_from_sync();
        crate::sync_backend::touch_sync_settings(&["popup_settings", "anki_config"]);
    }
}

/// One parsed dictionary section inside a lookup group.
#[derive(Clone, Debug)]
pub struct DictEntry {
    pub dict_idx: usize,
    pub dict_title: String,
    pub collapsed: bool,
    pub definitions: Vec<String>,
    /// Raw glossary JSON strings (kept for lazy popup parsing, CSV export, and Anki HTML glossaries).
    pub raw_glossaries: Vec<String>,
    /// Space-separated `def_tags` + `term_tags` parallel to `raw_glossaries` for Yomitan Anki glossaries.
    pub gloss_tags: Vec<String>,
    pub lines_loaded: bool,
    /// Structured, CSS-styled lines parsed by `crate::gloss` (lists, pills, colors, `<details>`).
    pub lines: Vec<crate::gloss::GlossLine>,
    /// A kanji dictionary's entries for the headword's kanji ([`kanji_entries`]):
    /// shown, but not a definition of the word (not on Anki cards).
    pub kanji: bool,
    /// Shared stylesheet table from the lookup engine (so collapsed/card parsing
    /// applies the dictionary's CSS `display: none` rules consistently).
    pub sheet_store: Option<std::sync::Arc<Vec<crate::gloss::Sheet>>>,
}

impl DictEntry {
    pub fn sheet(&self) -> Option<&crate::gloss::Sheet> {
        self.sheet_store.as_deref()?.get(self.dict_idx)
    }

    /// Return plain-text definitions even when this dictionary entry was collapsed
    /// (and therefore skipped eager structured-content parsing).
    pub fn plain_definitions(&self, headword: &str) -> Vec<String> {
        if !self.definitions.is_empty() {
            return self.definitions.clone();
        }
        parse_entry_glossaries(&self.raw_glossaries, self.sheet(), headword).1
    }

    /// Clean plain-text definitions for Anki and 夜读 cards (strips headword
    /// echoes, CSS-hidden elements such as Zhuyin in Pinyin editions, folds,
    /// and source footers).
    pub fn card_plain_definitions(&self, headword: &str) -> Vec<String> {
        if self.raw_glossaries.is_empty() {
            return self.plain_definitions(headword);
        }
        let sheet = self.sheet();
        let mut out = Vec::new();
        for json in &self.raw_glossaries {
            for line in crate::gloss::card_plain_lines(json.as_bytes(), sheet) {
                if !out.contains(&line) {
                    out.push(line);
                }
            }
        }
        out
    }

    /// Include folded details and dictionaries the reader never expanded.
    pub fn export_text(&self, headword: &str, forms: &mut Vec<String>) -> String {
        let parsed;
        let lines = if self.raw_glossaries.is_empty() {
            &self.lines
        } else {
            parsed = parse_full_glossaries(&self.raw_glossaries, self.sheet(), headword);
            for form in parsed.2 {
                if !forms.contains(&form) {
                    forms.push(form);
                }
            }
            &parsed.0
        };
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
            })
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Cached per-group display metadata computed once when a lookup opens
/// (avoids acquiring the `reading_stats` mutex and running `fold_t2s` per frame).
#[derive(Clone, Debug, Default)]
pub struct PopupGroupMeta {
    pub counts_line: Option<String>,
    /// `(count, first_unix, last_unix)` from `reading_stats::lookup_of`.
    pub lookup_stats: Option<(u32, u64, u64)>,
}

#[cfg(test)]
use hanstat_reading_core::anki_template::harmonic_rank;
pub use hanstat_reading_core::anki_template::{
    AnkiCardMedia, AnkiFreqEntry, AnkiSentenceCloze, extract_surrounding_cloze_for_lang,
    resolve_anki_marker,
};

/// One rendered headword group inside the Yomitan popup.
#[derive(Clone, Debug)]
pub struct PopupGroup {
    pub headword: String,
    /// What is marked known, counted and looked up in the history
    /// ([`hanstat::dict::lookup::MarkedAs::word`]: 뽀뽀했다 → 뽀뽀하다).
    pub book_word: String,
    /// `book_word` where every form counts apart
    /// ([`hanstat::dict::lookup::MarkedAs::form`]).
    pub form: String,
    /// The matched text as the book writes it (cloze, forced names).
    pub written: String,
    /// Raw dictionary reading before tone splitting (e.g. Pinyin or Korean reading).
    pub raw_reading: String,
    /// Dictionary-named Simplified/Traditional forms (from `gl.scripts`), when specified.
    pub scripts_simp: Option<String>,
    pub scripts_trad: Option<String>,
    /// True when no installed dictionary contains this word (allows custom reading/definition).
    pub unlisted: bool,
    /// Combined Traditional / Simplified / variant forms lifted from all dictionaries, shown at top.
    pub forms: Vec<String>,
    /// Korean standard pronunciations from pronunciation dictionaries.
    pub pron: Vec<String>,
    /// Japanese pitch accents (downstep positions) from pitch dictionaries.
    pub pitch: Vec<u8>,
    /// German / French grammatical gender badge (`der`/`die`/`das`, `le`/`la`).
    pub gender: Option<hanstat::dict::lookup::GrammaticalGender>,
    /// Deinflection / separable-verb / compound trace labels.
    pub trace: Vec<String>,
    pub reading_tones: Vec<(String, u8)>,
    pub freqs_full: Vec<AnkiFreqEntry>,
    pub entries: Vec<DictEntry>,
}

/// One installed dictionary's concise excerpt for a Korean grammar ending.
#[derive(Clone, Debug)]
pub struct KoreanGrammarDictGloss {
    pub dict_title: String,
    pub headword: String,
    pub summary: String,
    /// Query to pass to nested lookup when clicking to open the full entry.
    pub query: String,
}

/// One grammar piece (ending, prefinal, irregular rule, or contraction) inside
/// the popup's Korean grammar explanation panel.
#[derive(Clone, Debug)]
pub struct KoreanGrammarNoteCard {
    pub note: hanstat_reading_core::ko_grammar::GrammarNote,
    pub dict_glosses: Vec<KoreanGrammarDictGloss>,
}

/// On-demand conjugation and grammar breakdown for a Korean popup entry.
#[derive(Clone, Debug)]
pub struct KoreanGrammarCard {
    pub surface: String,
    pub headword: String,
    pub steps: Vec<hanstat_reading_core::ko::ConjugationStep>,
    pub notes: Vec<KoreanGrammarNoteCard>,
}

/// Active Shift-hover dictionary lookup state anchored to exact word bounds.
#[derive(Clone, Debug)]
pub struct ActiveLookup {
    pub chapter_idx: usize,
    pub para_idx: usize,
    /// UTF-8 byte offset in the full paragraph, including text on earlier pages.
    pub byte_start: usize,
    /// Highlighted UTF-8 byte ranges in the full paragraph (usually 1 range, or 2 for separable
    /// verbs). They can go on over a page.
    pub highlight_byte_ranges: Vec<Range<usize>>,
    /// Exact window-space bounding box of the highlighted word (plus ruby clearance),
    /// which the popup must never overlap.
    pub word_bounds: Bounds<Pixels>,
    /// Start origin of the looked-up word (used for secondary-axis alignment when a word wraps).
    pub anchor_origin: Point<Pixels>,
    /// True when the looked-up word lives in vertical-rl text (popup opens left/right instead of below/above).
    pub vertical: bool,
    /// Language of the entries shown in this popup (root = book language; child = resolved gloss language).
    pub lang: Lang,
    pub groups: Vec<PopupGroup>,
    pub meta: Vec<PopupGroupMeta>,
}

/// Owned Yomitan dictionary engine + full `popup_dictionary.json` settings.
/// Metadata row for Settings → Dictionary Manager (split by Chinese vs Korean).
#[derive(Clone, Debug)]
pub struct DictMetaRow {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub collapsed: bool,
    pub count: usize,
    pub kind: &'static str,
    pub rev: String,
    pub lang: Lang,
    pub lang_override: Option<Lang>,
    pub description: Option<String>,
    pub has_update_url: bool,
    pub update_check: Option<dict_format::CheckResult>,
}

pub struct DictEngineInner {
    engine: Engine,
    sheets: std::sync::Arc<Vec<crate::gloss::Sheet>>,
    collapsed_titles: std::collections::HashSet<String>,
    dict_count: usize,
}

/// Off-thread loaded dictionary bundle ready to install into `DictPopupEngine`.
pub struct LoadedDictEngine {
    pub inner: DictEngineInner,
    pub meta_rows: Vec<DictMetaRow>,
    pub anki_markers: Vec<(String, String)>,
    pub freq_dicts: Vec<(String, String)>,
    pub installed_titles: Vec<String>,
    pub has_latin_term_dicts: bool,
}

/// Looks words up in the installed dictionaries, on any thread.
#[derive(Clone)]
pub struct WordLookup {
    inner: std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
}
impl WordLookup {
    pub fn lookup(&self, word: &str, lang: Option<Lang>) -> Vec<PopupGroup> {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        if let Some(l) = lang {
            guard.engine.set_book_lang(l);
        }
        let res = match lang {
            Some(l) if l.is_latin() => {
                let pos_hint = hanstat_analysis::european::pos_hint_at_byte(l, trimmed, 0);
                guard
                    .engine
                    .lookup_latin_in_context_hinted(l, trimmed, 0, pos_hint, 5, true)
            }
            _ => guard.engine.lookup_limit(trimmed, 5, true),
        };
        let text = if res.text.is_empty() {
            trimmed
        } else {
            &res.text
        };
        let word_lang = lang
            .filter(|l| l.is_latin())
            .unwrap_or_else(|| guard.engine.lang_of(trimmed));
        let hint = word_lang
            .is_ja()
            .then(|| hanstat::japanese::hint_at(trimmed, 0))
            .flatten();
        res.groups
            .iter()
            .take(5)
            .enumerate()
            .filter_map(|(gi, g)| {
                let pg = build_popup_group(
                    &guard.engine,
                    &guard.sheets,
                    &guard.collapsed_titles,
                    g,
                    text,
                    marked_as(g, text, word_lang, hint.as_ref()),
                    gi < 3,
                );
                if !g.is_unlisted() && pg.entries.is_empty() {
                    return None;
                }
                Some(pg)
            })
            .collect()
    }
}

type LookupHit = (Vec<Range<usize>>, Vec<PopupGroup>);
type CachedLookup = Option<(Vec<Range<usize>>, std::sync::Arc<Vec<PopupGroup>>)>;
pub type PopupContextHit = Option<(Vec<Range<usize>>, std::sync::Arc<Vec<PopupGroup>>, Lang)>;

const LOOKUP_CACHE_CAP: usize = 512;

pub struct DictPopupEngine {
    inner: std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    sheets: std::sync::Arc<Vec<crate::gloss::Sheet>>,
    meta_rows: Vec<DictMetaRow>,
    anki_markers: Vec<(String, String)>,
    freq_dicts_cache: Vec<(String, String)>,
    installed_titles: Vec<String>,
    lookup_clock: u64,
    lookup_cache: std::collections::HashMap<(String, usize), (u64, CachedLookup)>,
    /// The book language the cached lookups were made for.
    lookup_lang: Option<Lang>,
    pub config: PopupConfig,
    pub modifier: LookupModifier,
    pub dict_count: usize,
    pub has_latin_term_dicts: bool,
}

fn build_meta_and_markers(
    root: &Path,
    loaded_langs: Option<&std::collections::HashMap<String, Lang>>,
) -> (Vec<DictMetaRow>, Vec<(String, String)>) {
    let mut markers: Vec<(String, String)> = ANKI_MARKERS
        .iter()
        .map(|&(m, d)| (m.to_owned(), d.to_owned()))
        .collect();
    let mut rows = Vec::new();
    for (entry, meta) in dict_manage::list(root) {
        match meta {
            Some(m) => {
                if entry.enabled && m.has_freq() {
                    let slug = freq_marker_name(&m.title);
                    if !slug.is_empty() {
                        markers.push((
                            format!("{{single-frequency-{slug}}}"),
                            format!("Rank from frequency list “{}”", m.title),
                        ));
                    }
                }
                let kind = m.kind_label();
                let lang = dict_manage::resolved_lang(
                    root,
                    &entry,
                    &m,
                    loaded_langs.and_then(|map| map.get(&entry.id).copied()),
                );
                let mut tip_parts = Vec::new();
                if !m.revision.is_empty() {
                    tip_parts.push(format!("Revision {}", m.revision));
                }
                let lang_src = if entry.lang.is_some() {
                    "manual"
                } else {
                    m.source_language
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("auto-detected")
                };
                tip_parts.push(format!("Language: {} ({lang_src})", lang.name()));
                if let Some(a) = &m.author {
                    tip_parts.push(format!("By: {a}"));
                }
                if let Some(d) = &m.description {
                    tip_parts.push(d.clone());
                }
                rows.push(DictMetaRow {
                    id: entry.id,
                    title: m.title.clone(),
                    enabled: entry.enabled,
                    collapsed: entry.collapsed,
                    count: m.terms.max(m.freqs).max(m.kanji) as usize,
                    kind,
                    rev: m.revision.clone(),
                    lang,
                    lang_override: entry.lang,
                    description: (!tip_parts.is_empty()).then(|| tip_parts.join("\n")),
                    has_update_url: m.update.is_some(),
                    update_check: entry.check.map(|c| c.result),
                });
            }
            None => rows.push(DictMetaRow {
                id: entry.id.clone(),
                title: entry.id,
                enabled: entry.enabled,
                collapsed: entry.collapsed,
                count: 0,
                kind: "Terms",
                rev: String::new(),
                lang: entry.lang.unwrap_or(Lang::Zh),
                lang_override: entry.lang,
                description: None,
                has_update_url: false,
                update_check: entry.check.map(|c| c.result),
            }),
        }
    }
    (rows, markers)
}

/// Load all enabled dictionaries, parse CSS sheets, read manager metadata, and
/// launch low-priority OS page-cache prefetching — safe to run off the UI thread.
pub fn load_dict_engine_blocking(freq_sort: Option<&str>) -> LoadedDictEngine {
    let root = hanstat::dict::root();
    let (engine, _errs) = Engine::load(&root, freq_sort);
    hanstat::dict::service::prefetch_engine(&engine);
    let sheets = std::sync::Arc::new(
        engine
            .dicts
            .iter()
            .map(|d| crate::gloss::Sheet::parse(&d.styles))
            .collect::<Vec<_>>(),
    );
    let collapsed_titles: std::collections::HashSet<String> = engine
        .dicts
        .iter()
        .filter(|d| d.collapsed)
        .map(|d| d.title.clone())
        .collect();
    let dict_count = engine.dicts.len();
    let has_latin_term_dicts = engine.has_latin_term_dicts();
    let freq_dicts: Vec<(String, String)> = engine
        .dicts
        .iter()
        .filter(|d| d.has_freq)
        .map(|d| (d.id.clone(), d.title.clone()))
        .collect();
    let installed_titles: Vec<String> = engine.dicts.iter().map(|d| d.title.clone()).collect();
    let loaded_langs: std::collections::HashMap<String, Lang> = engine
        .dicts
        .iter()
        .map(|d| (d.id.clone(), d.lang))
        .collect();
    let (meta_rows, anki_markers) = build_meta_and_markers(&root, Some(&loaded_langs));
    LoadedDictEngine {
        inner: DictEngineInner {
            engine,
            sheets,
            collapsed_titles,
            dict_count,
        },
        meta_rows,
        anki_markers,
        freq_dicts,
        installed_titles,
        has_latin_term_dicts,
    }
}

impl DictPopupEngine {
    /// Instant startup constructor (reads only `popup_dictionary.json`; call
    /// `load_dict_engine_blocking` on a background thread and pass to `install_loaded`).
    pub fn new_deferred() -> Self {
        let config = PopupConfig::load();
        let modifier = config.lookup_key;
        let sheets = std::sync::Arc::new(Vec::new());
        let inner = std::sync::Arc::new(std::sync::Mutex::new(DictEngineInner {
            engine: Engine::empty(),
            sheets: std::sync::Arc::clone(&sheets),
            collapsed_titles: std::collections::HashSet::new(),
            dict_count: 0,
        }));
        let shared = std::sync::Arc::downgrade(&inner);
        hanstat::dict::set_unloader(move |id| {
            hanstat::dict::service::stop_prefetch_threads();
            if let Some(inner) = shared.upgrade()
                && let Ok(mut guard) = inner.lock()
            {
                guard.engine.unload(&[id.to_owned()]);
            }
        });
        let anki_markers: Vec<(String, String)> = ANKI_MARKERS
            .iter()
            .map(|&(m, d)| (m.to_owned(), d.to_owned()))
            .collect();
        Self {
            inner,
            sheets,
            meta_rows: Vec::new(),
            anki_markers,
            freq_dicts_cache: Vec::new(),
            installed_titles: Vec::new(),
            lookup_clock: 0,
            lookup_cache: std::collections::HashMap::with_capacity(256),
            lookup_lang: None,
            config,
            modifier,
            dict_count: 0,
            has_latin_term_dicts: false,
        }
    }

    pub fn install_loaded(&mut self, loaded: LoadedDictEngine) {
        self.sheets = std::sync::Arc::clone(&loaded.inner.sheets);
        self.dict_count = loaded.inner.dict_count;
        self.has_latin_term_dicts = loaded.has_latin_term_dicts;
        self.meta_rows = loaded.meta_rows;
        self.anki_markers = loaded.anki_markers;
        self.freq_dicts_cache = loaded.freq_dicts;
        self.installed_titles = loaded.installed_titles;
        if let Ok(mut guard) = self.inner.lock() {
            *guard = loaded.inner;
        }
        self.lookup_cache.clear();
    }

    /// Release all memory-mapped dictionary handles (e.g. before moving the
    /// data folder on Windows). Callers should reload via `install_loaded`.
    pub fn unload(&mut self) {
        hanstat::dict::service::stop_prefetch_threads();
        let empty_sheets = std::sync::Arc::new(Vec::new());
        if let Ok(mut guard) = self.inner.lock() {
            guard.engine = Engine::empty();
            guard.sheets = std::sync::Arc::clone(&empty_sheets);
            guard.collapsed_titles.clear();
            guard.dict_count = 0;
        }
        self.sheets = empty_sheets;
        self.dict_count = 0;
        self.has_latin_term_dicts = false;
        self.lookup_cache.clear();
    }

    pub fn shared_inner(&self) -> std::sync::Arc<std::sync::Mutex<DictEngineInner>> {
        std::sync::Arc::clone(&self.inner)
    }

    #[allow(dead_code)]
    pub fn load() -> Self {
        let mut me = Self::new_deferred();
        let loaded = load_dict_engine_blocking(me.config.freq_sort.as_deref());
        me.install_loaded(loaded);
        me
    }

    pub fn freq_dicts(&self) -> Vec<(String, String)> {
        self.freq_dicts_cache.clone()
    }

    pub fn save_config(&mut self) {
        self.modifier = self.config.lookup_key;
        self.config.save();
    }

    pub fn installed_dict_titles(&self) -> Vec<String> {
        self.installed_titles.clone()
    }

    /// Cached Yomitan markers including `{single-frequency-NAME}` (zero disk I/O in `render`).
    pub fn all_anki_markers(&self) -> Vec<(String, String)> {
        self.anki_markers.clone()
    }

    /// Cached metadata for every installed dictionary (zero disk I/O in `render`).
    pub fn list_dicts_meta(&self) -> Vec<DictMetaRow> {
        self.meta_rows.clone()
    }

    /// Re-read `dictionaries.json` metadata rows (e.g. after checking for updates) without
    /// reloading all memory-mapped dictionary files.
    pub fn refresh_meta_rows(&mut self) {
        let loaded_langs: Option<std::collections::HashMap<String, Lang>> =
            self.inner.lock().ok().map(|guard| {
                guard
                    .engine
                    .dicts
                    .iter()
                    .map(|d| (d.id.clone(), d.lang))
                    .collect()
            });
        let (meta_rows, anki_markers) =
            build_meta_and_markers(&hanstat::dict::root(), loaded_langs.as_ref());
        self.meta_rows = meta_rows;
        self.anki_markers = anki_markers;
    }

    /// Compute the on-demand Korean conjugation & grammar breakdown (curated
    /// offline notes + live KRDICT/STDICT ending excerpts from installed
    /// Korean dictionaries).
    pub fn explain_korean_grammar(
        &self,
        surface: &str,
        headword: &str,
        trace: &[String],
    ) -> KoreanGrammarCard {
        let trace_refs: Vec<&str> = trace.iter().map(String::as_str).collect();
        let base = hanstat_reading_core::ko_grammar::explain(surface, headword, &trace_refs);
        let mut notes = Vec::with_capacity(base.notes.len());
        let mut guard = self.inner.lock().ok();
        for note in base.notes {
            let mut dict_glosses = Vec::new();
            if !note.dict_queries.is_empty()
                && let Some(ref mut inner) = guard
            {
                let res = inner
                    .engine
                    .lookup_korean_ending(&note.dict_queries, 2, false);
                for g in res.groups.iter().take(2) {
                    for part in g.parts.iter().take(2) {
                        let dict_title = inner
                            .engine
                            .dicts
                            .get(part.dict)
                            .map(|d| d.title.clone())
                            .unwrap_or_default();
                        let raw_refs: Vec<&str> = part
                            .glossaries
                            .iter()
                            .filter_map(|gl| gl.json.as_deref().ok())
                            .collect();
                        let summary =
                            hanstat_dict::gloss::ending_gloss_summary(&raw_refs, &g.headword);
                        if !summary.is_empty() {
                            dict_glosses.push(KoreanGrammarDictGloss {
                                dict_title,
                                headword: g.headword.clone(),
                                summary,
                                query: g.headword.clone(),
                            });
                            if dict_glosses.len() >= 2 {
                                break;
                            }
                        }
                    }
                    if dict_glosses.len() >= 2 {
                        break;
                    }
                }
            }
            notes.push(KoreanGrammarNoteCard { note, dict_glosses });
        }
        KoreanGrammarCard {
            surface: base.surface,
            headword: base.headword,
            steps: base.steps,
            notes,
        }
    }

    /// Lazily parse `GlossLine`s for a collapsed dictionary entry when the user expands it.
    pub fn ensure_entry_lines(&self, entry: &mut DictEntry) {
        if entry.lines_loaded {
            return;
        }
        let sheet = self.sheets.get(entry.dict_idx);
        let (all_lines, plain_defs, _) = parse_entry_glossaries(&entry.raw_glossaries, sheet, "");
        entry.lines = all_lines;
        if entry.definitions.is_empty() {
            entry.definitions = plain_defs;
        }
        entry.lines_loaded = true;
    }

    /// Lazily parse `GlossLine`s for all non-collapsed entries in a deferred group (groups 3+).
    pub fn ensure_group_lines(
        &self,
        group: &mut PopupGroup,
        collapsed_overrides: &std::collections::HashMap<String, bool>,
    ) {
        for entry in &mut group.entries {
            let is_collapsed = collapsed_overrides
                .get(&entry.dict_title)
                .copied()
                .unwrap_or(entry.collapsed);
            if !is_collapsed && !entry.lines_loaded {
                let sheet = self.sheets.get(entry.dict_idx);
                let (all_lines, plain_defs, lifted) =
                    parse_entry_glossaries(&entry.raw_glossaries, sheet, &group.headword);
                for f in lifted {
                    if !group.forms.contains(&f) {
                        group.forms.push(f);
                    }
                }
                entry.lines = all_lines;
                if entry.definitions.is_empty() {
                    entry.definitions = plain_defs;
                }
                entry.lines_loaded = true;
            }
        }
    }

    pub fn toggle_dict_enabled(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        dict_manage::edit_manifest(&root, |m| {
            if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                d.enabled = !d.enabled;
            }
        })?;
        self.reload();
        crate::sync_backend::touch_sync_settings(&["dict_enabled"]);
        Ok(())
    }

    pub fn toggle_dict_collapsed(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        dict_manage::edit_manifest(&root, |m| {
            if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                d.collapsed = !d.collapsed;
            }
        })?;
        // Fast path: update collapsed flag in-memory without reloading all memory maps!
        if let Some(row) = self.meta_rows.iter_mut().find(|r| r.id == id) {
            row.collapsed = !row.collapsed;
            let title = row.title.clone();
            let now_collapsed = row.collapsed;
            if let Ok(mut guard) = self.inner.lock() {
                for d in &mut guard.engine.dicts {
                    if d.id == id {
                        d.collapsed = now_collapsed;
                    }
                }
                if now_collapsed {
                    guard.collapsed_titles.insert(title);
                } else {
                    guard.collapsed_titles.remove(&title);
                }
            }
            self.lookup_cache.clear();
            return Ok(());
        }
        self.reload();
        Ok(())
    }

    pub fn move_dict_to(&mut self, id: &str, target_id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        dict_manage::edit_manifest(&root, |m| {
            if let (Some(from), Some(to)) = (
                m.dicts.iter().position(|d| d.id == id),
                m.dicts.iter().position(|d| d.id == target_id),
            ) && from != to
            {
                let item = m.dicts.remove(from);
                m.dicts.insert(to, item);
            }
        })?;
        self.reload();
        crate::sync_backend::touch_sync_settings(&["dict_order"]);
        Ok(())
    }

    pub fn set_dict_language(&mut self, id: &str, lang: Option<Lang>) -> Result<(), String> {
        let root = hanstat::dict::root();
        let res = dict_manage::set_language(&root, id, lang, |unload_id| {
            hanstat::dict::service::stop_prefetch_threads();
            if let Ok(mut guard) = self.inner.lock() {
                guard.engine.unload(&[unload_id.to_owned()]);
            }
            Ok(())
        });
        self.reload();
        res
    }

    pub fn delete_dict(&mut self, id: &str, everywhere: bool) -> Result<(), String> {
        let root = hanstat::dict::root();
        let title = dict_manage::read_meta(&root.join(id)).map(|m| m.title);
        hanstat::dict::service::stop_prefetch_threads();
        // Drop active memory maps before deleting the folder
        if let Ok(mut guard) = self.inner.lock() {
            guard.engine = Engine::empty();
        }
        let res = dict_manage::delete(&root, id);
        if res.is_ok() {
            if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                let names = hanstat_sync::sync_assets::dict_mark_names(&title);
                crate::sync_files::note_deleted("dict", &names, everywhere);
            }
            crate::sync_backend::touch_sync_settings(&["dict_manifest"]);
        }
        self.reload();
        res
    }

    pub fn reload(&mut self) {
        let loaded = load_dict_engine_blocking(self.config.freq_sort.as_deref());
        self.install_loaded(loaded);
    }

    /// Standalone word lookup (for Book Analysis).
    pub fn lookup_word_standalone(&mut self, word: &str, lang: Option<Lang>) -> Vec<PopupGroup> {
        self.words().lookup(word, lang)
    }
    /// The dictionaries for background work.
    pub fn words(&self) -> WordLookup {
        WordLookup {
            inner: self.inner.clone(),
        }
    }

    /// Check the UI-thread O(1) LRU lookup cache without touching the engine lock.
    /// Returns `Some(cached_result)` on cache hit, or `None` on cache miss.
    pub fn lookup_cache_get(
        &mut self,
        rendered_para: &str,
        byte_start: usize,
        book_word_chars: usize,
        ko_lemma: Option<&str>,
    ) -> Option<Option<LookupHit>> {
        let slice = rendered_para.get(byte_start..)?;
        let first = slice.chars().next()?;
        if first.is_whitespace() || is_non_word_punct(first) {
            return Some(None);
        }
        let cache_key =
            lookup_cache_key(slice, book_word_chars, ko_lemma, self.config.show_unlisted);
        if let Some((tick, cached)) = self.lookup_cache.get_mut(&cache_key) {
            self.lookup_clock = self.lookup_clock.wrapping_add(1);
            *tick = self.lookup_clock;
            return Some(cached.as_ref().map(|(rel_ranges, groups)| {
                let shifted = rel_ranges
                    .iter()
                    .map(|r| (r.start + byte_start)..(r.end + byte_start))
                    .collect();
                (shifted, (**groups).clone())
            }));
        }
        None
    }

    /// Store a background lookup result into the bounded LRU cache.
    /// Forget cached lookups when the open book's language changes (kanji
    /// text is looked up in that language).
    pub fn note_book_lang(&mut self, lang: Lang) {
        if self.lookup_lang != Some(lang) {
            self.lookup_lang = Some(lang);
            self.lookup_cache.clear();
        }
    }

    pub fn lookup_cache_put(&mut self, cache_key: (String, usize), rel: CachedLookup) {
        if self.lookup_cache.len() >= LOOKUP_CACHE_CAP
            && !self.lookup_cache.contains_key(&cache_key)
        {
            let mut ticks: Vec<u64> = self.lookup_cache.values().map(|(t, _)| *t).collect();
            let evict_idx = ticks.len() / 4;
            let (_, cutoff, _) = ticks.select_nth_unstable(evict_idx);
            let cutoff = *cutoff;
            self.lookup_cache.retain(|_, (t, _)| *t > cutoff);
        }
        self.lookup_clock = self.lookup_clock.wrapping_add(1);
        self.lookup_cache
            .insert(cache_key, (self.lookup_clock, rel));
    }

    /// Look up the text starting at `byte_start` inside `rendered_para`.
    /// `book_word_chars`: character length of the segmented word starting here (0 if none/child lookup).
    /// Returns `(matched_byte_ranges, popup_groups)` if a word was matched or unlisted.
    #[allow(dead_code)]
    pub fn lookup_in_paragraph(
        &mut self,
        rendered_para: &str,
        byte_start: usize,
        book_word_chars: usize,
    ) -> Option<(Vec<Range<usize>>, Vec<PopupGroup>)> {
        if let Some(hit) = self.lookup_cache_get(rendered_para, byte_start, book_word_chars, None) {
            return hit;
        }
        let slice = rendered_para.get(byte_start..)?;
        let show_unlisted = self.config.show_unlisted;
        let cache_key = lookup_cache_key(slice, book_word_chars, None, show_unlisted);
        let rel = lookup_slice_with_inner(&self.inner, slice, book_word_chars, show_unlisted);
        self.lookup_cache_put(cache_key, rel.clone());
        rel.map(|(rel_ranges, groups)| {
            let byte_ranges = rel_ranges
                .into_iter()
                .map(|r| (r.start + byte_start)..(r.end + byte_start))
                .collect();
            (byte_ranges, (*groups).clone())
        })
    }
}

/// A lookup's key in the cache. The same Korean text can be another word in
/// another sentence, so its lemma is part of it; so is [`PopupConfig::show_unlisted`].
pub fn lookup_cache_key(
    slice: &str,
    book_word_chars: usize,
    ko_lemma: Option<&str>,
    show_unlisted: bool,
) -> (String, usize) {
    let mut key: String = slice.chars().take(16).collect();
    if let Some(lemma) = ko_lemma {
        key.push('\0');
        key.push_str(lemma);
    }
    if !show_unlisted {
        key.push('\u{1}');
    }
    (key, book_word_chars)
}

/// Run an uncached dictionary lookup against the shared engine with coalescing:
/// returns `None` immediately (without doing lookup work) if `latest_seq` has
/// already moved past `my_seq`, preventing stale hover tasks from piling up on
/// the engine mutex during rapid pointer sweeps.
#[allow(clippy::too_many_arguments)]
pub fn lookup_slice_coalesced(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    slice: &str,
    book_word_chars: usize,
    latest_seq: &std::sync::atomic::AtomicU64,
    my_seq: u64,
    book_lang: Option<Lang>,
    ja_hint: Option<&JaHint>,
    ko_lemma: Option<&str>,
    show_unlisted: bool,
) -> Option<CachedLookup> {
    use std::sync::atomic::Ordering;
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    let Some(first) = slice.chars().next() else {
        return Some(None);
    };
    if first.is_whitespace() || is_non_word_punct(first) {
        return Some(None);
    }
    let Ok(mut guard) = inner.lock() else {
        return Some(None);
    };
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    Some(lookup_slice_locked(
        &mut guard,
        slice,
        book_word_chars,
        book_lang,
        ja_hint,
        ko_lemma,
        show_unlisted,
    ))
}

/// Context-aware Latin lookup (English, German, French) returning **paragraph-absolute**
/// highlight byte ranges (so hovering any letter snaps to the whole word, and hovering
/// either part of a German separable verb `ruft … an` or English phrasal verb `picked … up`
/// highlights both spans simultaneously!).
pub fn lookup_latin_context_coalesced(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    paragraph: &str,
    hover_byte: usize,
    book_lang: Lang,
    latest_seq: &std::sync::atomic::AtomicU64,
    my_seq: u64,
    show_unlisted: bool,
) -> Option<CachedLookup> {
    use std::sync::atomic::Ordering;
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    let ch = paragraph.get(hover_byte..)?.chars().next()?;
    if ch.is_whitespace() || is_non_word_punct(ch) {
        return Some(None);
    }
    let Ok(mut guard) = inner.lock() else {
        return Some(None);
    };
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    guard.engine.set_book_lang(book_lang);
    let pos_hint = hanstat_analysis::european::pos_hint_at_byte(book_lang, paragraph, hover_byte);
    let mut res = guard
        .engine
        .lookup_latin_in_context_hinted(book_lang, paragraph, hover_byte, pos_hint, 5, true);
    if !show_unlisted {
        res = res.without_unlisted();
    }
    if res.groups.is_empty() {
        return Some(None);
    }

    let primary = &res.groups[0];
    let abs_ranges: Vec<Range<usize>> = if !primary.extra_spans.is_empty() {
        primary.extra_spans.clone()
    } else {
        let spans = hanstat_reading_core::eu_morph::tokenize_latin_spans(paragraph);
        if let Some(tok) = spans
            .into_iter()
            .find(|r| r.start <= hover_byte && hover_byte < r.end)
        {
            let slice_from_tok = &paragraph[tok.start..];
            let end_rel = slice_from_tok
                .char_indices()
                .nth(primary.matched)
                .map(|(i, _)| i)
                .unwrap_or(slice_from_tok.len());
            std::iter::once(tok.start..(tok.start + end_rel)).collect()
        } else {
            return Some(None);
        }
    };

    let groups: Vec<PopupGroup> = res
        .groups
        .iter()
        .take(5)
        .enumerate()
        .filter_map(|(gi, g)| {
            let pg = build_popup_group(
                &guard.engine,
                &guard.sheets,
                &guard.collapsed_titles,
                g,
                &res.text,
                marked_as(g, &res.text, book_lang, None),
                gi < 2,
            );
            if !g.is_unlisted() && pg.entries.is_empty() {
                return None;
            }
            Some(pg)
        })
        .collect();
    if groups.is_empty() {
        return Some(None);
    }
    Some(Some((abs_ranges, std::sync::Arc::new(groups))))
}

/// Context-aware nested popup lookup (Desktop child popups), sharing `Engine::lookup_in_popup_context`
/// with Android so bilingual glosses (`DE→EN`, `FR→EN`, `ES→EN`, `CC-CEDICT`, `Jitendex`, etc.)
/// automatically resolve in the gloss language or fall back to other installed dictionaries.
#[allow(clippy::too_many_arguments)]
pub fn lookup_popup_context_coalesced(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    line_text: &str,
    hover_byte: usize,
    primary_lang: Lang,
    source_dict_idx: Option<usize>,
    is_explicit_link: bool,
    is_example_line: bool,
    latest_seq: &std::sync::atomic::AtomicU64,
    my_seq: u64,
    show_unlisted: bool,
) -> Option<PopupContextHit> {
    use std::sync::atomic::Ordering;
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    let ch = line_text.get(hover_byte..)?.chars().next()?;
    if !is_explicit_link && (ch.is_whitespace() || is_non_word_punct(ch)) {
        return Some(None);
    }
    let Ok(mut guard) = inner.lock() else {
        return Some(None);
    };
    if latest_seq.load(Ordering::Acquire) != my_seq {
        return None;
    }
    let ctx = hanstat::dict::lookup::PopupLookupCtx {
        primary_lang,
        source_dict_idx,
        source_dict_id: None,
        is_explicit_link,
        is_example_line,
    };
    let (mut res, resolved_lang) = guard.engine.lookup_in_popup_context(
        line_text,
        hover_byte,
        ctx,
        hanstat_analysis::european::pos_hint_at_byte,
        |slice| hanstat::japanese::hint_at(slice, 0),
        5,
        true,
    );
    if !show_unlisted {
        res = res.without_unlisted();
    }
    if res.groups.is_empty() {
        return Some(None);
    }

    let primary = &res.groups[0];
    let abs_ranges: Vec<Range<usize>> = if resolved_lang.is_latin() {
        if !primary.extra_spans.is_empty() {
            primary.extra_spans.clone()
        } else {
            let spans = hanstat_reading_core::eu_morph::tokenize_latin_spans(line_text);
            if let Some(tok) = spans
                .into_iter()
                .find(|r| r.start <= hover_byte && hover_byte < r.end)
            {
                let slice_from_tok = &line_text[tok.start..];
                let end_rel = slice_from_tok
                    .char_indices()
                    .nth(primary.matched)
                    .map(|(i, _)| i)
                    .unwrap_or(slice_from_tok.len());
                std::iter::once(tok.start..(tok.start + end_rel)).collect()
            } else {
                std::iter::once(hover_byte..line_text.len()).collect()
            }
        }
    } else {
        let slice = line_text.get(hover_byte..).unwrap_or("");
        let char_spans = primary.spans();
        let rel = char_spans_to_byte_ranges(slice, 0, &char_spans);
        if rel.is_empty() {
            std::iter::once(hover_byte..line_text.len()).collect()
        } else {
            rel.into_iter()
                .map(|r| (r.start + hover_byte)..(r.end + hover_byte))
                .collect()
        }
    };

    let slice_for_group = if resolved_lang.is_latin() {
        res.text.as_str()
    } else {
        line_text.get(hover_byte..).unwrap_or(res.text.as_str())
    };
    let hint = resolved_lang
        .is_ja()
        .then(|| hanstat::japanese::hint_at(slice_for_group, 0))
        .flatten();
    let mut groups: Vec<PopupGroup> = res
        .groups
        .iter()
        .take(5)
        .enumerate()
        .filter_map(|(gi, g)| {
            let pg = build_popup_group(
                &guard.engine,
                &guard.sheets,
                &guard.collapsed_titles,
                g,
                slice_for_group,
                marked_as(g, slice_for_group, resolved_lang, hint.as_ref()),
                gi < 2,
            );
            if !g.is_unlisted() && pg.entries.is_empty() {
                return None;
            }
            Some(pg)
        })
        .collect();
    if resolved_lang == Lang::Ja
        && let Some(g0) = groups.first_mut()
    {
        let k = kanji_entries(&guard.engine, &guard.collapsed_titles, &g0.headword);
        g0.entries.extend(k);
    }
    if groups.is_empty() {
        return Some(None);
    }
    Some(Some((
        abs_ranges,
        std::sync::Arc::new(groups),
        resolved_lang,
    )))
}

/// Run an uncached dictionary lookup against the shared engine (safe on background threads!).
#[allow(dead_code)]
pub fn lookup_slice_with_inner(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    slice: &str,
    book_word_chars: usize,
    show_unlisted: bool,
) -> CachedLookup {
    let first = slice.chars().next()?;
    if first.is_whitespace() || is_non_word_punct(first) {
        return None;
    }
    let Ok(mut guard) = inner.lock() else {
        return None;
    };
    lookup_slice_locked(
        &mut guard,
        slice,
        book_word_chars,
        None,
        None,
        None,
        show_unlisted,
    )
}

/// `book_lang`: the open book's language (kanji text is looked up as it);
/// `ja_hint`: the book's analysis of the Japanese word there; `ko_lemma`:
/// the dictionary form of the Korean one; `show_unlisted`: [`PopupConfig::show_unlisted`].
fn lookup_slice_locked(
    guard: &mut DictEngineInner,
    slice: &str,
    book_word_chars: usize,
    book_lang: Option<Lang>,
    ja_hint: Option<&JaHint>,
    ko_lemma: Option<&str>,
    show_unlisted: bool,
) -> CachedLookup {
    let first = slice.chars().next()?;
    if let Some(lang) = book_lang {
        guard.engine.set_book_lang(lang);
    }
    // Japanese: the book word is Sudachi's word at the pointer, when it
    // stands alone (not inflected, not inside another word).
    let ja_plain = ja_hint.filter(|h| h.plain && !h.inner);
    let book_word_chars = match ja_plain {
        Some(h) if book_word_chars == 0 => h.len,
        _ => book_word_chars,
    };
    // Korean: Kiwi's word at the pointer names the entry (뽀뽀했다 → 뽀뽀하다),
    // listed or not.
    let ko_lemma = ko_lemma.filter(|_| book_word_chars > 0);
    let mut res = match (ja_hint, ko_lemma) {
        (Some(h), _) => guard.engine.lookup_ja_hinted(slice, h, 5, true),
        (None, Some(lemma)) => {
            guard
                .engine
                .lookup_korean_lemma(slice, lemma, book_word_chars, true, 5, true)
                .0
        }
        (None, None) => guard.engine.lookup_limit(slice, 5, true),
    };
    // Also check separable verbs & doubled forms (e.g. 说了梦话 → 说梦话, 高高兴兴 → 高兴)
    if guard.dict_count > 0
        && !first.is_ascii()
        && !hanstat::korean::is_syllable(first)
        && guard.engine.lang_of(slice) == Lang::Zh
    {
        let chars: Vec<char> = slice.chars().take(split::SCAN).collect();
        if split::may_start(&chars) {
            let ends: Vec<usize> = (1..=chars.len()).collect();
            let mut split_groups = Vec::new();
            for f in split::find(&chars, &ends) {
                for mut sg in guard.engine.lookup_exact_zh_limit(&f.word, 3, true) {
                    sg.matched = f.span;
                    sg.gap = f.gap;
                    sg.picked = None;
                    split_groups.push(sg);
                }
            }
            if let Some(d) = split::doubled(&chars, &ends) {
                for mut sg in guard.engine.lookup_exact_zh_limit(&d.word, 3, true) {
                    sg.matched = split::DOUBLED;
                    sg.gap = 0;
                    sg.picked = Some(d.picked);
                    split_groups.push(sg);
                }
            }
            if !split_groups.is_empty() {
                let mut merged = (*res).clone();
                for sg in split_groups {
                    if !merged
                        .groups
                        .iter()
                        .any(|g| g.headword == sg.headword && g.reading == sg.reading)
                    {
                        merged.groups.push(sg);
                    }
                }
                merged.groups.sort_by_key(|g| std::cmp::Reverse(g.matched));
                res = std::sync::Arc::new(merged);
            }
        }
    }

    // Insert an unlisted group directly without re-running `engine.lookup(&word)` (since
    // `engine.lookup(slice)` already checked every prefix up to `scan_len()`).
    // (Japanese: only when no match is as long, so a dictionary word that
    // runs past Sudachi's never gets a guess above it.)
    let has_book_word = if ja_plain.is_some() {
        res.groups.iter().any(|g| g.matched >= book_word_chars)
    } else {
        res.groups.iter().any(|g| g.matched == book_word_chars)
    };
    if book_word_chars > 0 && !has_book_word && ko_lemma.is_none() {
        let word: String = slice.chars().take(book_word_chars).collect();
        if word.chars().count() == book_word_chars {
            let mut merged = (*res).clone();
            if merged.text.chars().count() < book_word_chars {
                merged.text = word.clone();
            }
            let at = merged
                .groups
                .iter()
                .position(|g| g.matched < book_word_chars)
                .unwrap_or(merged.groups.len());
            merged.groups.insert(at, Group::unlisted(&word));
            res = std::sync::Arc::new(merged);
        }
    }
    if !show_unlisted {
        res = res.without_unlisted();
    }

    if res.groups.is_empty() {
        if hanstat::chars::is_han(first) || hanstat::korean::is_syllable(first) {
            let len_chars = book_word_chars.max(1);
            let len_bytes = slice
                .char_indices()
                .nth(len_chars)
                .map(|(i, _)| i)
                .unwrap_or(slice.len());
            let word = slice[..len_bytes].to_owned();
            let rel_ranges: Vec<Range<usize>> = std::iter::once(0..len_bytes).collect();
            // A kanji/hanzi no dictionary has as a word still gets its kanji entry (Ja/Zh/Ko).
            let lang = guard.engine.lang_of(slice);
            let kanji = if matches!(lang, Lang::Ja | Lang::Zh | Lang::Ko) {
                kanji_entries(&guard.engine, &guard.collapsed_titles, &word)
            } else {
                Vec::new()
            };
            let marked = marked_as(&Group::unlisted(&word), &word, lang, ja_hint);
            let groups = std::sync::Arc::new(vec![PopupGroup {
                headword: word,
                written: marked.written,
                book_word: marked.word,
                form: marked.form,
                raw_reading: String::new(),
                scripts_simp: None,
                scripts_trad: None,
                unlisted: true,
                forms: Vec::new(),
                pron: Vec::new(),
                pitch: Vec::new(),
                gender: None,
                trace: Vec::new(),
                reading_tones: Vec::new(),
                freqs_full: Vec::new(),
                entries: kanji,
            }]);
            return Some((rel_ranges, groups));
        }
        return None;
    }

    let primary = &res.groups[0];
    let char_spans = primary.spans();
    let rel_ranges = char_spans_to_byte_ranges(slice, 0, &char_spans);
    if rel_ranges.is_empty() {
        return None;
    }

    let lang = guard.engine.lang_of(slice);
    let mut groups: Vec<PopupGroup> = res
        .groups
        .iter()
        .take(5)
        .enumerate()
        .map(|(gi, g)| {
            build_popup_group(
                &guard.engine,
                &guard.sheets,
                &guard.collapsed_titles,
                g,
                slice,
                marked_as(g, slice, lang, ja_hint),
                gi < 3,
            )
        })
        .collect();
    // The first word's kanji/hanzi, from installed kanji dictionaries (Ja/Zh/Ko).
    if matches!(lang, Lang::Ja | Lang::Zh | Lang::Ko)
        && let Some(g0) = groups.first_mut()
    {
        let k = kanji_entries(&guard.engine, &guard.collapsed_titles, &g0.headword);
        g0.entries.extend(k);
    }
    Some((rel_ranges, std::sync::Arc::new(groups)))
}

pub fn fetch_anki_connect_schema(
    url: &str,
    key: &str,
) -> Result<(Vec<String>, Vec<String>), String> {
    let client = AnkiClient::new(
        if url.trim().is_empty() {
            DEFAULT_URL
        } else {
            url
        },
        if key.trim().is_empty() {
            None
        } else {
            Some(key)
        },
    );
    let mut decks = client.deck_names()?;
    let mut models = client.model_names()?;
    decks.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    models.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    Ok((decks, models))
}

pub fn fetch_anki_model_fields(url: &str, key: &str, model: &str) -> Result<Vec<String>, String> {
    let client = AnkiClient::new(
        if url.trim().is_empty() {
            DEFAULT_URL
        } else {
            url
        },
        if key.trim().is_empty() {
            None
        } else {
            Some(key)
        },
    );
    client.model_field_names(model)
}

pub use hanstat_reading_core::anki_template::{
    ANKI_MARKERS, default_field_template as default_anki_field_template, freq_marker_name,
};

/// Complete structured data for expanding Yomitan Anki note templates.
pub type AnkiCardData = hanstat_reading_core::anki_template::AnkiCardData;

pub fn anki_card_data_from_group(
    g: &PopupGroup,
    lang: hanstat_reading_core::lang::Lang,
    typed_reading: String,
    typed_definition: String,
    _installed_freq_titles: Vec<String>,
    cloze: AnkiSentenceCloze,
    book_title: String,
) -> AnkiCardData {
    let glossaries = g
        .entries
        .iter()
        .filter(|e| !e.kanji)
        .map(|e| {
            let plain = e.card_plain_definitions(&g.headword);
            let brief = plain
                .first()
                .map(|s| s.split(';').next().unwrap_or(s).trim().to_owned())
                .unwrap_or_default();
            let mut html_glossaries = Vec::new();
            let mut gloss_tags = Vec::new();
            let sheet = e.sheet();
            for (idx, json) in e.raw_glossaries.iter().enumerate() {
                if let Some(html) = hanstat::dict::sc::glossary_for_anki_with_sheet(json, sheet) {
                    html_glossaries.push(html);
                    gloss_tags.push(e.gloss_tags.get(idx).cloned().unwrap_or_default());
                }
            }
            hanstat_reading_core::anki_template::AnkiGlossEntry {
                dict_title: e.dict_title.clone(),
                html_glossaries,
                gloss_tags,
                plain_lines: plain,
                plain_brief: brief,
            }
        })
        .collect();
    let reading = if !g.raw_reading.is_empty() {
        g.raw_reading.clone()
    } else {
        g.reading_tones
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let headword = if !g.headword.is_empty() {
        g.headword.as_str()
    } else {
        g.book_word.as_str()
    };
    let furigana_plain = (!reading.is_empty() && reading != headword)
        .then(|| hanstat::japanese::format_anki_furigana(headword, &reading));
    let gender = g
        .gender
        .map(|gd| gd.short_label().to_owned())
        .unwrap_or_default();
    let article = g
        .gender
        .and_then(|gd| gd.article(lang))
        .unwrap_or("")
        .to_owned();
    let inflection_trace = g.trace.join(", ");
    AnkiCardData {
        headword: g.headword.clone(),
        book_word: g.book_word.clone(),
        reading,
        furigana_plain,
        pron: g.pron.clone(),
        pitch: g.pitch.clone(),
        gender,
        article,
        inflection_trace,
        unlisted: g.unlisted,
        lang,
        scripts_simp: g.scripts_simp.clone(),
        scripts_trad: g.scripts_trad.clone(),
        forms: g.forms.clone(),
        typed_reading,
        typed_definition,
        glossaries,
        freqs: g.freqs_full.clone(),
        cloze,
        book_title,
    }
}

pub fn anki_card_data_for_duplicate_check(
    g: &PopupGroup,
    lang: hanstat_reading_core::lang::Lang,
) -> AnkiCardData {
    anki_card_data_from_group(
        g,
        lang,
        String::new(),
        String::new(),
        Vec::new(),
        AnkiSentenceCloze::default(),
        String::new(),
    )
}

/// Single-pass Yomitan template expander (delegates to `hanstat_reading_core::anki_template`).
pub fn expand_template_for_card(tpl: &str, data: &AnkiCardData, audio: &AnkiCardMedia) -> String {
    if data.furigana_plain.is_none()
        && tpl.contains("{furigana")
        && !data.reading.is_empty()
        && data.reading != data.headword
    {
        let mut enriched = data.clone();
        enriched.furigana_plain = Some(hanstat::japanese::format_anki_furigana(
            &data.headword,
            &data.reading,
        ));
        return hanstat_reading_core::anki_template::expand_template_for_card(
            tpl, &enriched, audio,
        );
    }
    hanstat_reading_core::anki_template::expand_template_for_card(tpl, data, audio)
}

/// Returns `(wants_word_audio, wants_sentence_audio)` for `profile`'s configured field templates.
pub fn profile_wants_audio(profile: &AnkiCardProfile) -> (bool, bool) {
    let has = |m: &str| profile.fields.iter().any(|(_, t)| t.contains(m));
    (has("{audio}"), has("{sentence-audio}"))
}

fn build_note_from_profile(
    profile: &AnkiCardProfile,
    client: &AnkiClient,
    data: &AnkiCardData,
    audio: &AnkiCardMedia,
) -> Result<Note, String> {
    let deck = if !profile.deck.trim().is_empty() {
        profile.deck.clone()
    } else {
        client
            .deck_names()?
            .into_iter()
            .next()
            .ok_or_else(|| "No Anki decks found".to_owned())?
    };
    let model = if !profile.model.trim().is_empty() {
        profile.model.clone()
    } else {
        let models = client.model_names()?;
        models
            .iter()
            .find(|m| m.eq_ignore_ascii_case("Basic"))
            .or_else(|| models.first())
            .cloned()
            .ok_or_else(|| "No Anki note types found".to_owned())?
    };

    let fields =
        if !profile.fields.is_empty() && profile.fields.iter().any(|(_, t)| !t.trim().is_empty()) {
            profile
                .fields
                .iter()
                .map(|(fname, tpl)| (fname.clone(), expand_template_for_card(tpl, data, audio)))
                .collect()
        } else {
            let field_names = client.model_field_names(&model)?;
            if field_names.is_empty() {
                return Err(format!("Note type “{model}” has no fields"));
            }
            let expr = resolve_anki_marker("expression", data, audio).unwrap_or_default();
            let read = resolve_anki_marker("reading", data, audio).unwrap_or_default();
            let gloss = resolve_anki_marker("glossary", data, audio).unwrap_or_default();
            let sent = resolve_anki_marker("sentence", data, audio).unwrap_or_default();
            let title = resolve_anki_marker("document-title", data, audio).unwrap_or_default();
            let front = if read.is_empty() {
                expr
            } else {
                format!("{expr}<br><small>{read}</small>")
            };
            let back = if sent.is_empty() {
                gloss
            } else {
                format!("{gloss}<br><br><small>{sent} — {title}</small>")
            };
            field_names
                .iter()
                .enumerate()
                .map(|(i, fname)| {
                    let val = match i {
                        0 => front.clone(),
                        1 => back.clone(),
                        _ => String::new(),
                    };
                    (fname.clone(), val)
                })
                .collect()
        };

    let tags: Vec<String> = profile.tags.split_whitespace().map(str::to_owned).collect();
    Ok(Note {
        deck,
        model,
        fields,
        tags: if tags.is_empty() {
            vec!["yedu".to_owned()]
        } else {
            tags
        },
        duplicate_scope: profile.duplicate_scope,
        check_all_models: profile.check_all_models,
    })
}

/// What the place a word was found in gives its card.
#[derive(Clone)]
pub struct CardPlace {
    /// The book or comic, for Progress. Empty when there is none.
    pub book: String,
    pub audio: crate::tts_engine::CardAudioContext,
    pub picture: Option<CardPicture>,
}

type MakePicture = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

/// The panel of a comic for `{screenshot}`, a JPEG. Made by the first who
/// needs it, off the UI thread.
#[derive(Clone)]
pub struct CardPicture(std::sync::Arc<std::sync::LazyLock<Result<Vec<u8>, String>, MakePicture>>);

impl CardPicture {
    pub fn new(make: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) -> Self {
        Self(std::sync::Arc::new(std::sync::LazyLock::new(Box::new(
            make,
        ))))
    }

    pub fn jpeg(&self) -> Result<&[u8], String> {
        (**self.0).as_deref().map_err(String::clone)
    }
}

impl std::fmt::Debug for CardPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CardPicture")
    }
}

pub fn profile_wants_picture(profile: &AnkiCardProfile) -> bool {
    profile
        .fields
        .iter()
        .any(|(_, t)| t.contains("{screenshot}"))
}

fn store_to_anki(client: &AnkiClient, name: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = std::env::temp_dir().join("hanstat-anki-media");
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join(format!("{}_{name}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("Could not prepare it for Anki: {e}"))?;
    let res = client.store_media(name, &tmp);
    let _ = std::fs::remove_file(&tmp);
    res
}

fn store_audio_clip_to_anki(
    client: &AnkiClient,
    clip: &crate::tts_engine::CardAudioClip,
) -> Result<String, String> {
    store_to_anki(client, &clip.media_name, &clip.bytes)
}

/// Gives Anki the picture: its tag for the card's field.
fn store_picture_to_anki(client: &AnkiClient, picture: &CardPicture) -> Result<String, String> {
    let jpeg = picture.jpeg()?;
    let name = hanstat_reading_core::xxh64::xxh64(jpeg, 0);
    let stored = store_to_anki(client, &format!("yedu_panel_{name:016x}.jpg"), jpeg)?;
    Ok(hanstat_reading_core::anki_template::picture_tag(&stored))
}

pub fn check_anki_duplicates_blocking(
    cfg: &AnkiCardSettings,
    items: &[AnkiCardData],
    lang: hanstat_reading_core::lang::Lang,
) -> Result<Vec<String>, String> {
    if !cfg.enabled || !cfg.profile(lang).configured() || items.is_empty() {
        return Ok(Vec::new());
    }
    let profile = cfg.profile(lang);
    let client = AnkiClient::new(
        if cfg.url.trim().is_empty() {
            DEFAULT_URL
        } else {
            &cfg.url
        },
        if cfg.key.trim().is_empty() {
            None
        } else {
            Some(&cfg.key)
        },
    );
    let deck = if !profile.deck.trim().is_empty() {
        profile.deck.clone()
    } else {
        client
            .deck_names()?
            .into_iter()
            .next()
            .ok_or_else(|| "No Anki decks found".to_owned())?
    };
    let model = if !profile.model.trim().is_empty() {
        profile.model.clone()
    } else {
        let models = client.model_names()?;
        models
            .iter()
            .find(|m| m.eq_ignore_ascii_case("Basic"))
            .or_else(|| models.first())
            .cloned()
            .ok_or_else(|| "No Anki note types found".to_owned())?
    };
    let has_custom_fields =
        !profile.fields.is_empty() && profile.fields.iter().any(|(_, t)| !t.trim().is_empty());
    let fallback_fields = if has_custom_fields {
        Vec::new()
    } else {
        let names = client.model_field_names(&model)?;
        if names.is_empty() {
            return Err(format!("Note type “{model}” has no fields"));
        }
        names
    };
    let tags: Vec<String> = {
        let t: Vec<String> = profile.tags.split_whitespace().map(str::to_owned).collect();
        if t.is_empty() {
            vec!["yedu".to_owned()]
        } else {
            t
        }
    };
    let no_audio = AnkiCardMedia::default();

    let mut notes = Vec::with_capacity(items.len());
    for item in items {
        let key_word = if !item.headword.is_empty() {
            item.headword.clone()
        } else {
            item.book_word.clone()
        };
        let fields = if has_custom_fields {
            profile
                .fields
                .iter()
                .map(|(fname, tpl)| {
                    (
                        fname.clone(),
                        expand_template_for_card(tpl, item, &no_audio),
                    )
                })
                .collect()
        } else {
            let expr = resolve_anki_marker("expression", item, &no_audio).unwrap_or_default();
            let read = resolve_anki_marker("reading", item, &no_audio).unwrap_or_default();
            let front = if read.is_empty() {
                expr
            } else {
                format!("{expr}<br><small>{read}</small>")
            };
            fallback_fields
                .iter()
                .enumerate()
                .map(|(i, fname)| {
                    let val = if i == 0 { front.clone() } else { String::new() };
                    (fname.clone(), val)
                })
                .collect()
        };
        notes.push((
            key_word,
            Note {
                deck: deck.clone(),
                model: model.clone(),
                fields,
                tags: tags.clone(),
                duplicate_scope: profile.duplicate_scope,
                check_all_models: profile.check_all_models,
            },
        ));
    }
    let just_notes: Vec<Note> = notes.iter().map(|(_, n)| n.clone()).collect();
    let res = client.can_add(&just_notes)?;
    Ok(notes
        .into_iter()
        .zip(res)
        .filter_map(|((w, _), st)| {
            matches!(st, hanstat::anki_connect::CanAdd::Duplicate).then_some(w)
        })
        .collect())
}

pub fn gui_browse_word_blocking(word: &str) -> Result<(), String> {
    gui_browse_query_blocking(&format!("\"{word}\""))
}

pub fn gui_browse_query_blocking(query: &str) -> Result<(), String> {
    let cfg = PopupConfig::load().anki;
    let client = AnkiClient::new(
        if cfg.url.trim().is_empty() {
            DEFAULT_URL
        } else {
            &cfg.url
        },
        if cfg.key.trim().is_empty() {
            None
        } else {
            Some(&cfg.key)
        },
    );
    let _ = client.call("guiBrowse", serde_json::json!({ "query": query }))?;
    Ok(())
}

/// What became of a card, with the book and dictionary it came from.
fn record_card(data: &AnkiCardData, book: &str, made: &Result<i64, String>) {
    let mut extra = serde_json::json!({});
    if let Some(g) = data.glossaries.first().filter(|_| !data.unlisted) {
        extra["dict"] = g.dict_title.clone().into()
    }
    let kind = match made {
        Ok(id) => {
            extra["note"] = (*id).into();
            "card"
        }
        Err(e) => {
            let exists = e.to_lowercase().contains("duplicate");
            extra["reason"] = if exists { "exists" } else { "failed" }.into();
            "attempt"
        }
    };
    hanstat::progress_history::event(kind, data.lang.tag(), &data.book_word, book, "", extra)
}

/// Add a looked-up word to Anki via AnkiConnect using the configured card template,
/// attaching DuChinese / native chapter narration or Read Aloud TTS audio when
/// `{audio}` / `{sentence-audio}` are used in the profile's templates, and a
/// comic's panel for `{screenshot}`.
pub fn add_to_anki_blocking(
    data: &AnkiCardData,
    place: &CardPlace,
    force_duplicate: bool,
) -> Result<String, String> {
    let cfg = PopupConfig::load().anki;
    add_to_anki_with_settings(&cfg, data, place, force_duplicate)
}

fn add_to_anki_with_settings(
    cfg: &AnkiCardSettings,
    data: &AnkiCardData,
    place: &CardPlace,
    force_duplicate: bool,
) -> Result<String, String> {
    let ctx = &place.audio;
    let client = AnkiClient::new(
        if cfg.url.trim().is_empty() {
            DEFAULT_URL
        } else {
            &cfg.url
        },
        if cfg.key.trim().is_empty() {
            None
        } else {
            Some(&cfg.key)
        },
    );
    let profile = cfg.profile(data.lang);
    let (want_word, want_sentence) = profile_wants_audio(profile);
    let mut media = AnkiCardMedia::default();
    let mut missing: Vec<String> = Vec::new();
    let mut word_no_voice = false;
    let mut sentence_no_voice = false;

    let speak_word = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    if want_word && !speak_word.trim().is_empty() {
        match crate::tts_engine::resolve_card_tts_audio(ctx, speak_word, false) {
            Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                Ok(stored) => media.word = format!("[sound:{stored}]"),
                Err(e) => missing.push(format!("word audio: {e}")),
            },
            Ok(None) => word_no_voice = true,
            Err(e) => missing.push(format!("word audio: {e}")),
        }
    }

    let sentence_full = data.cloze.full();
    let sentence_clean = sentence_full.trim();
    if want_sentence && !sentence_clean.is_empty() {
        let mut native_failed = false;
        match crate::tts_engine::resolve_card_native_sentence_audio(ctx, sentence_clean) {
            Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                Ok(stored) => media.sentence = format!("[sound:{stored}]"),
                Err(e) => {
                    missing.push(format!("sentence audio: {e}"));
                    native_failed = true;
                }
            },
            Ok(None) => {}
            Err(e) => {
                missing.push(format!("sentence audio: {e}"));
                native_failed = true;
            }
        }
        if media.sentence.is_empty() && !native_failed {
            match crate::tts_engine::resolve_card_tts_audio(ctx, sentence_clean, true) {
                Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                    Ok(stored) => media.sentence = format!("[sound:{stored}]"),
                    Err(e) => missing.push(format!("sentence audio: {e}")),
                },
                Ok(None) => sentence_no_voice = true,
                Err(e) => missing.push(format!("sentence audio: {e}")),
            }
        }
    }

    if let Some(picture) = place
        .picture
        .as_ref()
        .filter(|_| profile_wants_picture(profile))
    {
        match store_picture_to_anki(&client, picture) {
            Ok(tag) => media.picture = tag,
            Err(e) => missing.push(format!("no picture: {e}")),
        }
    }

    if word_no_voice && sentence_no_voice {
        missing.push("no read-aloud voice set up".to_owned());
    } else if word_no_voice {
        missing.push("no word audio (no read-aloud voice set up)".to_owned());
    } else if sentence_no_voice {
        missing.push("no sentence audio (no read-aloud voice set up)".to_owned());
    }

    let note = build_note_from_profile(profile, &client, data, &media)
        .inspect_err(|e| record_card(data, &place.book, &Err(e.clone())))?;
    let deck = note.deck.clone();
    let made = client.add_note(&note, force_duplicate || profile.allow_duplicates);
    record_card(data, &place.book, &made);
    made?;
    let display_word = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    if missing.is_empty() {
        Ok(format!("Added “{display_word}” to Anki deck “{deck}”"))
    } else {
        Ok(format!(
            "Added “{display_word}” to Anki deck “{deck}” ({})",
            missing.join("; ")
        ))
    }
}

/// Expand all fields of an [`AnkiCardProfile`] for the interactive Card Preview
/// modal (audio markers render as `[audio: pending]` / `[sentence-audio: pending]`
/// until submission so preview opening never blocks on TTS synthesis).
pub fn preview_anki_fields(
    profile: &AnkiCardProfile,
    data: &AnkiCardData,
    picture: bool,
) -> Vec<(String, String)> {
    let placeholder_audio = AnkiCardMedia {
        word: "[word-audio]".to_owned(),
        sentence: "[sentence-audio]".to_owned(),
        picture: if picture { "[picture]" } else { "" }.to_owned(),
    };
    if !profile.fields.is_empty() {
        profile
            .fields
            .iter()
            .map(|(fname, tpl)| {
                (
                    fname.clone(),
                    expand_template_for_card(tpl, data, &placeholder_audio),
                )
            })
            .collect()
    } else {
        vec![
            (
                "Front".to_owned(),
                expand_template_for_card("{expression}", data, &placeholder_audio),
            ),
            (
                "Back".to_owned(),
                expand_template_for_card("{glossary-brief}", data, &placeholder_audio),
            ),
        ]
    }
}

/// Submit user-edited fields from the interactive Anki Card Preview modal.
pub fn add_edited_fields_to_anki_blocking(
    cfg: &AnkiCardSettings,
    data: &AnkiCardData,
    mut edited_fields: Vec<(String, String)>,
    tags: &str,
    place: &CardPlace,
    force_duplicate: bool,
) -> Result<String, String> {
    let ctx = &place.audio;
    let client = AnkiClient::new(
        if cfg.url.trim().is_empty() {
            DEFAULT_URL
        } else {
            &cfg.url
        },
        if cfg.key.trim().is_empty() {
            None
        } else {
            Some(&cfg.key)
        },
    );
    let profile = cfg.profile(data.lang);
    let want_word = edited_fields
        .iter()
        .any(|(_, v)| v.contains("[word-audio]") || v.contains("{audio}"));
    let want_sentence = edited_fields
        .iter()
        .any(|(_, v)| v.contains("[sentence-audio]") || v.contains("{sentence-audio}"));

    let mut word_tag = String::new();
    let mut sentence_tag = String::new();
    let mut missing: Vec<String> = Vec::new();
    let speak_word = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    if want_word {
        match crate::tts_engine::resolve_card_tts_audio(ctx, speak_word, false) {
            Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                Ok(stored) => word_tag = format!("[sound:{stored}]"),
                Err(e) => missing.push(format!("word audio upload failed ({e})")),
            },
            Ok(None) => missing.push("no word audio".to_owned()),
            Err(e) => missing.push(format!("word audio failed ({e})")),
        }
    }
    if want_sentence {
        let sentence_full = data.cloze.full();
        let sentence_clean = sentence_full.trim();
        let mut native_failed = false;
        match crate::tts_engine::resolve_card_native_sentence_audio(ctx, sentence_clean) {
            Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                Ok(stored) => sentence_tag = format!("[sound:{stored}]"),
                Err(e) => {
                    missing.push(format!("sentence audio upload failed ({e})"));
                    native_failed = true;
                }
            },
            Ok(None) => {}
            Err(e) => {
                missing.push(format!("sentence audio failed ({e})"));
                native_failed = true;
            }
        }
        if sentence_tag.is_empty() && !native_failed {
            match crate::tts_engine::resolve_card_tts_audio(ctx, sentence_clean, true) {
                Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                    Ok(stored) => sentence_tag = format!("[sound:{stored}]"),
                    Err(e) => missing.push(format!("sentence audio upload failed ({e})")),
                },
                Ok(None) => missing.push("no sentence audio".to_owned()),
                Err(e) => missing.push(format!("sentence audio failed ({e})")),
            }
        }
    }
    let mut picture_tag = String::new();
    let shown = |(_, v): &(String, String)| v.contains("[picture]");
    if let Some(picture) = &place.picture
        && edited_fields.iter().any(shown)
    {
        match store_picture_to_anki(&client, picture) {
            Ok(tag) => picture_tag = tag,
            Err(e) => missing.push(format!("no picture ({e})")),
        }
    }
    for (_, val) in &mut edited_fields {
        for (name, tag) in [
            ("[word-audio]", &word_tag),
            ("{audio}", &word_tag),
            ("[sentence-audio]", &sentence_tag),
            ("{sentence-audio}", &sentence_tag),
        ] {
            *val = val.replace(name, tag);
        }
        if place.picture.is_some() {
            *val = val.replace("[picture]", &picture_tag);
        }
    }

    let deck = if !profile.deck.trim().is_empty() {
        profile.deck.clone()
    } else {
        client
            .deck_names()?
            .into_iter()
            .next()
            .ok_or_else(|| "No Anki decks found".to_owned())?
    };
    let model = if !profile.model.trim().is_empty() {
        profile.model.clone()
    } else {
        let models = client.model_names()?;
        models
            .iter()
            .find(|m| m.eq_ignore_ascii_case("Basic"))
            .or_else(|| models.first())
            .cloned()
            .ok_or_else(|| "No Anki note types found".to_owned())?
    };
    let tag_list: Vec<String> = tags.split_whitespace().map(str::to_owned).collect();
    let note = Note {
        deck: deck.clone(),
        model,
        fields: edited_fields,
        tags: if tag_list.is_empty() {
            vec!["yedu".to_owned()]
        } else {
            tag_list
        },
        duplicate_scope: profile.duplicate_scope,
        check_all_models: profile.check_all_models,
    };
    let made = client.add_note(&note, force_duplicate || profile.allow_duplicates);
    record_card(data, &place.book, &made);
    made?;
    let display_word = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    if missing.is_empty() {
        Ok(format!("Added “{display_word}” to Anki deck “{deck}”"))
    } else {
        Ok(format!(
            "Added “{display_word}” to Anki deck “{deck}” ({})",
            missing.join("; ")
        ))
    }
}

/// Check whether `first_field_val` already exists in the configured Anki scope.
pub fn check_single_duplicate_blocking(
    cfg: &AnkiCardSettings,
    lang: hanstat_reading_core::lang::Lang,
    first_field_val: &str,
) -> Result<bool, String> {
    let trimmed = first_field_val.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let profile = cfg.profile(lang);
    let client = AnkiClient::new(
        if cfg.url.trim().is_empty() {
            DEFAULT_URL
        } else {
            &cfg.url
        },
        if cfg.key.trim().is_empty() {
            None
        } else {
            Some(&cfg.key)
        },
    );
    let deck = if !profile.deck.trim().is_empty() {
        profile.deck.clone()
    } else {
        client.deck_names()?.into_iter().next().unwrap_or_default()
    };
    let model = if !profile.model.trim().is_empty() {
        profile.model.clone()
    } else {
        client.model_names()?.into_iter().next().unwrap_or_default()
    };
    let first_field_name = profile
        .fields
        .first()
        .map(|(n, _)| n.clone())
        .unwrap_or_else(|| "Front".to_owned());
    let probe = Note {
        deck,
        model,
        fields: vec![(first_field_name, trimmed.to_owned())],
        tags: Vec::new(),
        duplicate_scope: profile.duplicate_scope,
        check_all_models: profile.check_all_models,
    };
    let res = client.can_add(&[probe])?;
    Ok(matches!(
        res.first(),
        Some(hanstat::anki_connect::CanAdd::Duplicate)
    ))
}

/// Compute recursive on-disk size in bytes for one installed dictionary folder.
pub fn dict_dir_size_bytes(id: &str) -> u64 {
    fn walk(dir: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut total = 0u64;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(walk(&p));
            } else if let Ok(md) = entry.metadata() {
                total = total.saturating_add(md.len());
            }
        }
        total
    }
    walk(&hanstat::dict::root().join(id))
}

/// Test AnkiConnect connectivity and return version + deck list (run off the UI thread).
pub fn test_anki_connect_blocking(url: &str, key: &str) -> Result<(u64, Vec<String>), String> {
    let effective_url = if url.trim().is_empty() {
        DEFAULT_URL
    } else {
        url.trim()
    };
    let effective_key = if key.trim().is_empty() {
        None
    } else {
        Some(key.trim())
    };
    let client = AnkiClient::new(effective_url, effective_key);
    let ver = client.version()?;
    let decks = client.deck_names()?;
    Ok((ver, decks))
}

/// Import a Yomitan `.zip` dictionary into `hanstat::dict::root()` (run off the UI thread).
pub fn import_yomitan_zip_blocking(zip: &Path) -> Result<String, String> {
    let root = hanstat::dict::root();
    let _ = std::fs::create_dir_all(&root);
    let progress = dict_import::Progress::default();
    let cancel = AtomicBool::new(false);
    let (_, meta) =
        dict_manage::install(&root, zip, None, &progress, &cancel, hanstat::dict::unload)?;
    crate::sync_files::note_dictionary_added(&meta.title);
    Ok(format!("Imported {} ({} entries)", meta.title, meta.terms))
}

/// Download a dictionary's updated zip over HTTPS, import it to a staging directory while the
/// existing dictionary stays usable, briefly drop active memory maps to swap the folder safely
/// on Windows, and reload the engine off the UI thread.
pub fn update_dict_blocking(
    shared_inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    id: &str,
    title: &str,
    url: &str,
    expected_rev: &str,
    freq_sort: Option<&str>,
    on_status: impl Fn(String),
) -> (Result<String, String>, Option<LoadedDictEngine>) {
    let root = hanstat::dict::root();
    if let Err(e) = std::fs::create_dir_all(&root) {
        return (Err(format!("{}: {e}", root.display())), None);
    }
    let known_size = dict_manage::read_meta(&root.join(id)).and_then(|m| m.source.map(|s| s.size));
    let zip = dict_manage::download_path(&root, id);
    let room = |len: Option<u64>| -> Result<(), String> {
        let need = dict_manage::space_needed(len.or(known_size).unwrap_or(300 << 20));
        match dict_manage::free_space(&root) {
            Some(free) if free < need => Err(format!(
                "not enough disk space: {} MB needed, {} MB free",
                need >> 20,
                free >> 20
            )),
            _ => Ok(()),
        }
    };
    on_status(format!("Downloading {title}…"));
    let last_tick = std::sync::Mutex::new(std::time::Instant::now());
    let progress = |done: u64, total: Option<u64>| {
        if let Ok(mut t) = last_tick.lock()
            && t.elapsed().as_millis() >= 150
        {
            *t = std::time::Instant::now();
            let done_mb = done as f64 / (1024.0 * 1024.0);
            let msg = match total {
                Some(tot) if tot > 0 => {
                    format!(
                        "Downloading {title} ({done_mb:.1} / {:.1} MB)…",
                        tot as f64 / (1024.0 * 1024.0)
                    )
                }
                _ => format!("Downloading {title} ({done_mb:.1} MB)…"),
            };
            on_status(msg);
        }
    };
    let cancel = AtomicBool::new(false);
    let agent = hanstat::dict::update::agent(true);
    if let Err(e) = hanstat::dict::update::download(&agent, url, &zip, &room, &progress, &cancel) {
        let _ = std::fs::remove_file(&zip);
        return (Err(e), None);
    }

    on_status(format!("Importing {title}…"));
    let tmp = dict_manage::tmp_dir(&root, id);
    let import_progress = dict_import::Progress::default();
    let meta = match dict_import::import(&zip, &tmp, &import_progress, &cancel) {
        Ok(m) => {
            let _ = std::fs::remove_file(&zip);
            m
        }
        Err(e) => {
            let _ = std::fs::remove_file(&zip);
            let _ = std::fs::remove_dir_all(&tmp);
            return (Err(e), None);
        }
    };

    // Drop active memory maps before swapping folders (required on Windows).
    hanstat::dict::service::stop_prefetch_threads();
    if let Ok(mut guard) = shared_inner.lock() {
        guard.engine = Engine::empty();
    }
    let placed = dict_manage::swap(&root, id).and_then(|_| dict_manage::add_to_manifest(&root, id));
    if placed.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let reloaded = load_dict_engine_blocking(freq_sort);
    match placed {
        Ok(()) => {
            crate::sync_files::note_dictionary_added(&meta.title);
            let got = dict_manage::read_meta(&root.join(id))
                .map(|m| m.revision)
                .unwrap_or_else(|| meta.revision.clone());
            let msg = if !expected_rev.is_empty() && got != expected_rev {
                format!(
                    "Updated {} (rev {}; index announced {})",
                    meta.title, got, expected_rev
                )
            } else if !got.is_empty() {
                format!("Updated {} (rev {})", meta.title, got)
            } else {
                format!("Updated {}", meta.title)
            };
            (Ok(msg), Some(reloaded))
        }
        Err(e) => (Err(e), Some(reloaded)),
    }
}

/// Download a dictionary not installed yet from `url` and install it under
/// a new id ([`update_dict_blocking`]'s download, import and reload).
pub fn install_dict_blocking(
    shared_inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    title: &str,
    url: &str,
    freq_sort: Option<&str>,
    on_status: impl Fn(String),
) -> (Result<String, String>, Option<LoadedDictEngine>) {
    let id = dict_format::new_id();
    let (r, loaded) = update_dict_blocking(shared_inner, &id, title, url, "", freq_sort, on_status);
    let r = r.map(|_| {
        let root = hanstat::dict::root();
        match dict_manage::read_meta(&root.join(&id)) {
            Some(m) => format!("Installed {}", m.title),
            None => format!("Installed {title}"),
        }
    });
    (r, loaded)
}

const POPUP_LINE_LIMIT: usize = 140;

fn parse_entry_glossaries(
    raw_glossaries: &[String],
    sheet: Option<&crate::gloss::Sheet>,
    headword: &str,
) -> (Vec<crate::gloss::GlossLine>, Vec<String>, Vec<String>) {
    let mut parsed = parse_full_glossaries(raw_glossaries, sheet, headword);
    parsed.0.truncate(POPUP_LINE_LIMIT);
    parsed
}

fn parse_full_glossaries(
    raw_glossaries: &[String],
    sheet: Option<&crate::gloss::Sheet>,
    headword: &str,
) -> (Vec<crate::gloss::GlossLine>, Vec<String>, Vec<String>) {
    let mut all_lines: Vec<crate::gloss::GlossLine> = Vec::new();
    let mut plain_defs: Vec<String> = Vec::new();
    let mut lifted_forms: Vec<String> = Vec::new();
    let multi_gloss = raw_glossaries.len() > 1;
    let mut fold_offset: u32 = 0;

    for json_str in raw_glossaries {
        let mut gl = crate::gloss::gloss_lines(json_str.as_bytes(), sheet);
        for f in crate::gloss::take_forms(&mut gl) {
            let t = f.trim().trim_start_matches('*').trim();
            if !t.is_empty() && t != headword {
                lifted_forms.push(t.to_owned());
            }
        }
        if gl.is_empty() {
            let mut fallback = Vec::new();
            extract_gloss_lines(json_str, &mut fallback);
            fallback.retain(|s| !s.trim().is_empty());
            if !fallback.is_empty() {
                gl = crate::gloss::plain_lines(&fallback);
            }
        }
        if gl.is_empty() {
            continue;
        }
        if multi_gloss && gl.len() == 1 && gl[0].depth == 0 && gl[0].marker.is_empty() {
            gl[0].depth = 1;
            gl[0].marker = "•".to_owned();
        }
        let mut max_fold = 0u32;
        for line in &mut gl {
            if line.summary != 0 {
                max_fold = max_fold.max(line.summary);
                line.summary += fold_offset;
            }
            for f in &mut line.folds {
                max_fold = max_fold.max(*f);
                *f += fold_offset;
            }
        }
        fold_offset += max_fold;

        if plain_defs.len() < 6 {
            for line in &gl {
                if !crate::gloss::is_definition_line(line)
                    || line.kind == crate::gloss::GlossLineKind::Footer
                {
                    continue;
                }
                let txt: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                let t = txt.trim();
                if !t.is_empty() {
                    plain_defs.push(t.to_owned());
                    if plain_defs.len() >= 6 {
                        break;
                    }
                }
            }
        }
        all_lines.extend(gl);
    }
    (all_lines, plain_defs, lifted_forms)
}

fn build_popup_group(
    engine: &Engine,
    sheets: &std::sync::Arc<Vec<crate::gloss::Sheet>>,
    collapsed_titles: &std::collections::HashSet<String>,
    g: &Group,
    slice: &str,
    marked: MarkedAs,
    eager_parse: bool,
) -> PopupGroup {
    let headword_han = g
        .headword
        .chars()
        .filter(|&c| hanstat::chars::is_han(c))
        .count();
    // Japanese: the reading as one kana run (no tones), none when the
    // headword is already kana. Latin: omit redundant reading equal to headword.
    let reading_tones = if g.reading.chars().any(hanstat_reading_core::chars::is_kana) {
        if g.reading == g.headword {
            Vec::new()
        } else {
            vec![(g.reading.clone(), 5)]
        }
    } else if g.reading.is_empty() || g.reading.eq_ignore_ascii_case(&g.headword) {
        Vec::new()
    } else {
        split_reading_with_tones(&g.reading, headword_han)
    };

    let mut freqs_full = Vec::new();
    for fb in &g.freqs {
        let title = engine
            .dicts
            .get(fb.dict)
            .map(|d| d.title.clone())
            .unwrap_or_default();
        let values: Vec<(String, i64)> = fb
            .values
            .iter()
            .map(|v| {
                let disp = if !v.display.is_empty() {
                    v.display.clone()
                } else {
                    v.value.to_string()
                };
                (disp, i64::from(v.value))
            })
            .collect();
        if !values.is_empty() {
            freqs_full.push(AnkiFreqEntry {
                dict_title: title,
                values,
            });
        }
    }
    let is_ja_group = g
        .parts
        .iter()
        .any(|p| engine.dicts.get(p.dict).is_some_and(|d| d.lang.is_ja()));
    if is_ja_group
        && freqs_full.is_empty()
        && !engine.has_freq_for(hanstat_reading_core::lang::Lang::Ja)
        && let Some(rank) = hanstat::japanese::jiten_rank_for_headword(&g.headword)
    {
        freqs_full.push(AnkiFreqEntry {
            dict_title: "Jiten Novel".to_owned(),
            values: vec![(format!("#{rank}"), i64::from(rank))],
        });
    }

    let mut scripts_simp: Option<String> = None;
    let mut scripts_trad: Option<String> = None;
    for part in &g.parts {
        for gl in &part.glossaries {
            if scripts_simp.is_none()
                && let Some(s) = &gl.scripts.simplified
            {
                scripts_simp = Some(s.clone());
            }
            if scripts_trad.is_none()
                && let Some(t) = &gl.scripts.traditional
            {
                scripts_trad = Some(t.clone());
            }
        }
    }

    let mut forms: Vec<String> = Vec::new();
    let mut forms_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for f in &g.forms {
        let t = f.trim().trim_start_matches('*').trim();
        if !t.is_empty() && t != g.headword && forms_seen.insert(t.to_owned()) {
            forms.push(t.to_owned());
        }
    }

    let mut entries = Vec::new();
    for part in &g.parts {
        let dict_title = engine
            .dicts
            .get(part.dict)
            .map(|d| d.title.clone())
            .unwrap_or_else(|| "Dictionary".to_owned());
        let mut raw_glossaries = Vec::new();
        let mut gloss_tags = Vec::new();
        for gl in &part.glossaries {
            if let Ok(json) = &gl.json {
                raw_glossaries.push(json.clone());
                let combined_tags: Vec<&str> = gl
                    .def_tags
                    .split_whitespace()
                    .chain(gl.term_tags.split_whitespace())
                    .collect();
                gloss_tags.push(combined_tags.join(" "));
            }
        }
        if raw_glossaries.is_empty() {
            continue;
        }
        let collapsed = collapsed_titles.contains(&dict_title);
        if collapsed || !eager_parse {
            // Defer structured-content JSON parsing + CSS matching until the user expands
            // this dictionary or clicks "Show more matches".
            entries.push(DictEntry {
                dict_idx: part.dict,
                dict_title,
                collapsed,
                definitions: Vec::new(),
                raw_glossaries,
                gloss_tags,
                lines_loaded: false,
                lines: Vec::new(),
                kanji: false,
                sheet_store: Some(std::sync::Arc::clone(sheets)),
            });
            continue;
        }
        let sheet = sheets.get(part.dict);
        let (all_lines, plain_defs, lifted) =
            parse_entry_glossaries(&raw_glossaries, sheet, &g.headword);
        for f in lifted {
            if forms_seen.insert(f.clone()) {
                forms.push(f);
            }
        }
        if !all_lines.is_empty() {
            entries.push(DictEntry {
                dict_idx: part.dict,
                dict_title,
                collapsed: false,
                definitions: plain_defs,
                raw_glossaries,
                gloss_tags,
                lines_loaded: true,
                lines: all_lines,
                kanji: false,
                sheet_store: Some(std::sync::Arc::clone(sheets)),
            });
        }
    }

    PopupGroup {
        headword: g.headword.clone(),
        book_word: marked.word,
        form: marked.form,
        written: marked.written,
        raw_reading: g.reading.clone(),
        scripts_simp,
        scripts_trad,
        unlisted: g.is_unlisted(),
        forms,
        pron: g.pron.clone(),
        pitch: g.pitch.clone(),
        gender: g.gender,
        trace: g.trace_labels(slice),
        reading_tones,
        freqs_full,
        entries,
    }
}

/// [`Group::marked_as`] with the desktop's Japanese analyzer.
fn marked_as(g: &Group, text: &str, lang: Lang, hint: Option<&JaHint>) -> MarkedAs {
    g.marked_as(text, lang, hint, hanstat::japanese::word_key)
}

/// At most this many kanji of a headword get kanji entries.
const KANJI_PER_WORD: usize = 4;

/// For a Japanese headword, each kanji dictionary's entries for its kanji
/// (先生 → 先, 生), one entry per dictionary, after the word's own.
fn kanji_entries(
    engine: &Engine,
    collapsed_titles: &std::collections::HashSet<String>,
    headword: &str,
) -> Vec<DictEntry> {
    if !engine.dicts.iter().any(|d| d.kanji) {
        return Vec::new();
    }
    let mut chars: Vec<char> = Vec::new();
    for c in headword.chars().filter(|&c| hanstat::chars::is_han(c)) {
        if !chars.contains(&c) && chars.len() < KANJI_PER_WORD {
            chars.push(c);
        }
    }
    let mut per_dict: Vec<(usize, Vec<String>)> = Vec::new();
    for c in chars {
        for (di, k) in engine.kanji(c) {
            let json = kanji_glossary(c, &k);
            match per_dict.iter_mut().find(|(d, _)| *d == di) {
                Some((_, v)) => v.push(json),
                None => per_dict.push((di, vec![json])),
            }
        }
    }
    per_dict
        .into_iter()
        .map(|(di, raw_glossaries)| {
            let dict_title = engine
                .dicts
                .get(di)
                .map(|d| d.title.clone())
                .unwrap_or_else(|| "Kanji".to_owned());
            let collapsed = collapsed_titles.contains(&dict_title);
            let (lines, definitions, _) = if collapsed {
                (Vec::new(), Vec::new(), Vec::new())
            } else {
                parse_entry_glossaries(&raw_glossaries, None, headword)
            };
            DictEntry {
                dict_idx: di,
                dict_title,
                collapsed,
                definitions,
                gloss_tags: vec![String::new(); raw_glossaries.len()],
                raw_glossaries,
                lines_loaded: !collapsed,
                lines,
                kanji: true,
                sheet_store: None,
            }
        })
        .collect()
}

/// One kanji's entry as Yomitan structured content: the kanji with its on
/// and kun readings, the meanings, then strokes, grade, JLPT and frequency.
fn kanji_glossary(c: char, k: &hanstat::dict::store::KanjiEntry) -> String {
    use serde_json::json;
    let mut head = vec![json!({
        "tag": "span",
        "style": {"fontSize": "130%", "fontWeight": "bold"},
        "content": c.to_string()
    })];
    if !k.onyomi.is_empty() {
        head.push(json!(format!("  {}", k.onyomi.join("、"))));
    }
    if !k.kunyomi.is_empty() {
        head.push(json!(format!("  {}", k.kunyomi.join("、"))));
    }
    let mut content = vec![json!({"tag": "div", "content": head})];
    if !k.meanings.is_empty() {
        content.push(json!({"tag": "div", "content": k.meanings.join("; ")}));
    }
    let stat = |key: &str| {
        k.stats
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let mut facts = Vec::new();
    if let Some(v) = stat("strokes") {
        facts.push(format!("{v} strokes"));
    }
    if let Some(v) = stat("grade") {
        facts.push(format!("grade {v}"));
    }
    // KANJIDIC keeps the old four-level JLPT (4 easiest).
    if let Some(v) = stat("jlpt") {
        facts.push(format!("old JLPT {v}"));
    }
    if let Some(v) = stat("freq") {
        facts.push(format!("frequency #{v}"));
    }
    if !facts.is_empty() {
        content.push(json!({
            "tag": "div",
            "style": {"fontSize": "85%"},
            "content": facts.join(" · ")
        }));
    }
    json!({"type": "structured-content", "content": content}).to_string()
}

fn split_reading_with_tones(reading: &str, headword_chars: usize) -> Vec<(String, u8)> {
    if reading.trim().is_empty() {
        return Vec::new();
    }
    if let Some(spans) = pinyin::tones(reading, headword_chars) {
        let mut out = Vec::with_capacity(spans.len());
        for (range, tone) in spans {
            if let Some(syl) = reading.get(range) {
                out.push((syl.to_owned(), tone));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![(reading.to_owned(), 5)]
}

fn extract_gloss_lines(json_str: &str, out: &mut Vec<String>) {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        let trimmed = json_str.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_owned());
        }
        return;
    };
    // Top-level array items inside a Yomitan glossary array are deinflection/redirect
    // entries (`["Kuh", ["Akkusativ Plural"]]`), not displayable definitions.
    if let Value::Array(items) = &val {
        for item in items {
            if !item.is_array() {
                collect_value_text(item, out);
            }
        }
        return;
    }
    collect_value_text(&val, out);
}

fn collect_value_text(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            for line in s.lines() {
                let t = line.trim();
                if !t.is_empty() {
                    out.push(t.to_owned());
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::String(s) => {
                        let t = s.trim();
                        if !t.is_empty() {
                            out.push(t.to_owned());
                        }
                    }
                    Value::Object(obj) => {
                        if let Some(content) = obj.get("content") {
                            let mut buf = String::new();
                            flatten_sc(content, &mut buf);
                            let t = buf.trim();
                            if !t.is_empty() {
                                out.push(t.to_owned());
                            }
                        }
                    }
                    other => collect_value_text(other, out),
                }
            }
        }
        Value::Object(obj) => {
            if let Some(content) = obj.get("content") {
                let mut buf = String::new();
                flatten_sc(content, &mut buf);
                let t = buf.trim();
                if !t.is_empty() {
                    out.push(t.to_owned());
                }
            }
        }
        _ => {}
    }
}

fn flatten_sc(v: &Value, buf: &mut String) {
    match v {
        Value::String(s) => buf.push_str(s),
        Value::Array(arr) => {
            for (i, item) in arr.iter().enumerate() {
                let before = buf.len();
                flatten_sc(item, buf);
                if i + 1 < arr.len()
                    && buf.len() > before
                    && !buf.ends_with(' ')
                    && !buf.ends_with('\n')
                {
                    buf.push(' ');
                }
            }
        }
        Value::Object(obj) => {
            // Skip ruby reading tags inside gloss text so prose reads cleanly
            if obj.get("tag").and_then(|t| t.as_str()) == Some("rt") {
                return;
            }
            if let Some(content) = obj.get("content") {
                flatten_sc(content, buf);
            }
        }
        _ => {}
    }
}

fn char_spans_to_byte_ranges(
    slice: &str,
    base_offset: usize,
    spans: &[Range<usize>],
) -> Vec<Range<usize>> {
    let max_end = spans.iter().map(|s| s.end).max().unwrap_or(0);
    if max_end == 0 {
        return Vec::new();
    }
    let mut char_byte_starts: Vec<usize> = Vec::with_capacity(max_end + 1);
    for (i, _) in slice.char_indices().take(max_end + 1) {
        char_byte_starts.push(i);
    }
    if char_byte_starts.len() <= max_end {
        char_byte_starts.push(slice.len());
    }

    let mut out = Vec::with_capacity(spans.len());
    for sp in spans {
        if sp.start < sp.end && sp.end < char_byte_starts.len() {
            let b0 = base_offset + char_byte_starts[sp.start];
            let b1 = base_offset + char_byte_starts[sp.end];
            if b0 < b1 {
                out.push(b0..b1);
            }
        }
    }
    out
}

/// Word occurrence counts across a book or the entire Library (shared core in
/// `hanstat_reading_core::word_counts`).
#[derive(Clone, Debug, Default)]
pub struct WordCounts(hanstat_reading_core::word_counts::WordCounts);

impl std::ops::Deref for WordCounts {
    type Target = hanstat_reading_core::word_counts::WordCounts;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for WordCounts {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl WordCounts {
    pub fn of_profiles(paths: &[std::path::PathBuf]) -> Self {
        let mut out = Self::default();
        for p in paths {
            if let Some(prof) = hanstat::profile::Profile::load(p) {
                out.add(&prof.words);
            }
        }
        out
    }

    pub fn of_single(path: &std::path::Path) -> Option<Self> {
        let prof = hanstat::profile::Profile::load(path)?;
        let mut out = Self::default();
        out.add(&prof.words);
        Some(out)
    }
}

pub use hanstat_reading_core::word_counts::counts_line;

fn is_non_word_punct(c: char) -> bool {
    matches!(
        c,
        '　' | '，'
            | '。'
            | '、'
            | '！'
            | '？'
            | '：'
            | '；'
            | '「'
            | '」'
            | '『'
            | '』'
            | '（'
            | '）'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '—'
            | '…'
            | '·'
            | ','
            | '.'
            | '!'
            | '?'
            | ':'
            | ';'
            | '"'
            | '\''
            | '('
            | ')'
    )
}

#[cfg(test)]
mod lookup_key_close_tests {
    use super::*;

    #[test]
    fn tap_shift_again_dismisses_unless_new_word_or_other_input_or_disabled() {
        let mut t = LookupKeyCloseTracker::default();
        // Press Shift while closed -> triggers lookup.
        assert_eq!(
            t.on_modifier_state(true, true, false, (0, 0, 0, 0)),
            LookupKeyAction::TriggerLookup
        );
        // Release Shift after popup opened -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(false, true, true, (1, 1, 0, 0)),
            LookupKeyAction::None
        );
        // Press & release Shift again without changing word -> dismisses popup.
        assert_eq!(
            t.on_modifier_state(true, true, true, (1, 1, 0, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (1, 1, 0, 0)),
            LookupKeyAction::DismissPopup
        );

        // Press Shift over a new word (rev changes before release) -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(true, true, true, (2, 2, 0, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 0, 0)),
            LookupKeyAction::None
        );

        // Tap Shift over a word inside an open popup (child seq increments synchronously even
        // while async Latin lookup is still running) -> keeps popup open on release!
        assert_eq!(
            t.on_modifier_state(true, true, true, (3, 3, 0, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 1, 0)),
            LookupKeyAction::None
        );

        // Tap Shift over a second word while a child popup is already open (len stays 1,
        // child seq increments 1 -> 2) -> keeps popup open on release!
        assert_eq!(
            t.on_modifier_state(true, true, true, (3, 3, 1, 1)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 2, 1)),
            LookupKeyAction::None
        );

        // Press Shift + another key -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(true, true, true, (3, 3, 2, 1)),
            LookupKeyAction::TriggerLookup
        );
        t.on_other_input();
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 2, 1)),
            LookupKeyAction::None
        );

        // Disabled setting -> tapping Shift again never dismisses.
        assert_eq!(
            t.on_modifier_state(true, false, true, (3, 3, 2, 1)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, false, true, (3, 3, 2, 1)),
            LookupKeyAction::None
        );
    }

    #[test]
    fn popup_config_dismiss_on_lookup_key_defaults_true() {
        let cfg: PopupConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.dismiss_on_lookup_key);
    }

    #[test]
    fn popup_controls_are_opt_out_and_independent() {
        let mut cfg = PopupConfig::parse_tolerant(br#"{"show_levels":false}"#).unwrap();
        assert!(cfg.shows("card"));
        cfg.hidden_controls.insert("card".into());
        let restored = PopupConfig::parse_tolerant(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert!(!restored.shows("card"));
        assert!(restored.shows("save"));
        assert!(!restored.show_levels);
    }

    #[test]
    fn popup_example_controls_drop_only_empty_folds() {
        use hanstat_dict::gloss::{GlossLine, GlossLineKind};
        let example = GlossLine {
            folds: vec![1],
            kind: GlossLineKind::Example,
            ..Default::default()
        };
        let meaning = GlossLine {
            folds: vec![1],
            ..Default::default()
        };
        let mut cfg = PopupConfig::default();
        assert!(cfg.show_gloss(&example));
        cfg.hidden_controls.insert("examples".into());
        assert!(!cfg.show_gloss(&example));
        assert!(
            cfg.hidden_gloss_folds(std::slice::from_ref(&example))
                .contains(&1)
        );
        assert!(cfg.hidden_gloss_folds(&[meaning, example]).is_empty());
    }

    #[test]
    fn popup_config_show_levels_defaults_true_and_round_trips_off() {
        let cfg: PopupConfig = serde_json::from_str(r#"{"show_counts":false}"#).unwrap();
        assert!(
            cfg.show_levels,
            "configs saved before the toggle keep levels on"
        );
        let mut cfg = cfg;
        cfg.show_levels = false;
        let restored: PopupConfig =
            serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
        assert!(!restored.show_levels);
    }

    #[test]
    fn popup_frequency_badges_use_all_lists_and_keep_their_colours() {
        let mut cfg: PopupConfig = serde_json::from_str("{}").unwrap();
        let installed: Vec<String> = (0..7).map(|i| format!("List {i}")).collect();
        let mut freqs: Vec<_> = [100, 100, 100, 100, 200, -1]
            .into_iter()
            .enumerate()
            .map(|(i, v)| AnkiFreqEntry {
                dict_title: installed[i + 1].clone(),
                values: vec![(format!("#{v}"), v)],
            })
            .collect();
        freqs[0].values.insert(0, ("?".into(), 0));
        freqs[0].values.push(("1".into(), 1));
        assert!(cfg.harmonic_freq, "new installs default to harmonic mean");
        assert_eq!(
            cfg.frequency_badges(&freqs, &installed),
            [("Harmonic mean: 111".into(), None)]
        );
        cfg.harmonic_freq = false;
        let badges = cfg.frequency_badges(&freqs, &installed);
        assert_eq!(badges.len(), 6);
        assert_eq!(badges[4], ("List 5: #200".into(), Some(5)));
        cfg.show_dict_names = false;
        assert_eq!(
            cfg.frequency_badges(&freqs, &installed)[4],
            ("#200".into(), Some(5))
        );
        cfg.harmonic_freq = true;
        let mut cfg: PopupConfig =
            serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert!(!cfg.show_dict_names);
        assert_eq!(
            cfg.frequency_badges(&freqs, &installed),
            [("Harmonic mean: 111".into(), None)]
        );
        assert!(cfg.frequency_badges(&freqs[5..], &installed).is_empty());
        for count in [1, 2, 7, 100] {
            assert_eq!(harmonic_rank(std::iter::repeat_n(93, count)), Some(93));
        }
        cfg.show_freq = false;
        assert!(cfg.frequency_badges(&freqs, &installed).is_empty());
    }

    #[test]
    fn anki_destination_survives_settings_round_trip_for_each_language() {
        use hanstat_reading_core::lang::Lang;
        let mut cfg = PopupConfig::default();
        let destinations = [
            (Lang::Zh, "Study::中文::课本"),
            (Lang::Ko, "Study::한국어"),
            (Lang::Ja, "Study::日本語"),
        ];
        for (lang, deck) in destinations {
            let profile = cfg.anki.profile_mut(lang);
            profile.deck = deck.into();
            profile.model = "Basic".into();
            profile.fields = vec![("Front".into(), "{expression}".into())];
        }
        let saved = serde_json::to_vec(&cfg).unwrap();
        let restored: PopupConfig = serde_json::from_slice(&saved).unwrap();
        let client = AnkiClient::new("http://127.0.0.1:0", None);
        for (lang, deck) in destinations {
            let data = AnkiCardData {
                lang,
                headword: "test".into(),
                ..Default::default()
            };
            let profile = restored.anki.profile(data.lang);
            assert!(profile.configured());
            let note = build_note_from_profile(profile, &client, &data, &AnkiCardMedia::default())
                .unwrap();
            assert_eq!(note.deck, deck);
        }
    }

    #[test]
    fn default_anki_field_templates_cover_lapis_and_sentence_audio() {
        assert_eq!(
            default_anki_field_template("SentenceAudio", false),
            "{sentence-audio}"
        );
        assert_eq!(
            default_anki_field_template("sentence_audio", false),
            "{sentence-audio}"
        );
        assert_eq!(
            default_anki_field_template("ExampleAudio", false),
            "{sentence-audio}"
        );
        assert_eq!(
            default_anki_field_template("ExpressionAudio", false),
            "{audio}"
        );
        assert_eq!(default_anki_field_template("Audio", false), "{audio}");
        assert_eq!(default_anki_field_template("WordAudio", false), "{audio}");
        assert_eq!(
            default_anki_field_template("Sentence", false),
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
        );
        assert_eq!(
            default_anki_field_template("Simplified", false),
            "{expression-simplified}"
        );
        assert_eq!(
            default_anki_field_template("Traditional", false),
            "{expression-traditional}"
        );
        assert_eq!(default_anki_field_template("IPA", false), "{ipa}");
        assert_eq!(
            default_anki_field_template("Source", false),
            "{document-title}"
        );
    }

    #[test]
    fn extract_surrounding_cloze_tracks_exact_occurrence_and_quotes() {
        // Repeated word "吃": hovering the second occurrence picks the second sentence.
        let para = "我喜欢吃苹果。他也爱吃辣！";
        let second_chi = para.rfind("吃").unwrap();
        let c = extract_surrounding_cloze_for_lang(para, Some(second_chi), "吃", Lang::Zh, &[]);
        assert_eq!(c.prefix, "他也爱");
        assert_eq!(c.body, "吃");
        assert_eq!(c.suffix, "辣！");
        assert_eq!(c.full(), "他也爱吃辣！");
        let r = c.sentence_byte_range.unwrap();
        assert_eq!(&para[r], "他也爱吃辣！");

        // Closing quote stays attached to its sentence and doesn't leak into the next.
        let quoted = "他说：“很好吃。”我也觉得好吃。";
        let second_hao = quoted.rfind("好吃").unwrap();
        let c2 =
            extract_surrounding_cloze_for_lang(quoted, Some(second_hao), "好吃", Lang::Zh, &[]);
        assert_eq!(c2.full(), "我也觉得好吃。");

        // Korean Western periods split sentences cleanly.
        let ko = "밥을 먹었어요. 정말 맛있었어요.";
        let pos = ko.find("먹었어요").unwrap();
        let c3 = extract_surrounding_cloze_for_lang(ko, Some(pos), "먹었어요", Lang::Ko, &[]);
        assert_eq!(c3.prefix, "밥을 ");
        assert_eq!(c3.body, "먹었어요");
        assert_eq!(c3.suffix, ".");
    }

    #[test]
    fn expand_template_for_card_covers_all_handlebars_and_escapes_html() {
        let data = AnkiCardData {
            headword: "发现".into(),
            book_word: "發現".into(),
            reading: "fā xiàn".into(),
            furigana_plain: None,
            pron: vec!["fa˥ ɕjɛn˥˩".into()],
            pitch: Vec::new(),
            gender: String::new(),
            article: String::new(),
            inflection_trace: String::new(),
            unlisted: false,
            lang: hanstat_reading_core::lang::Lang::Zh,
            scripts_simp: Some("发现".into()),
            scripts_trad: Some("發現".into()),
            forms: Vec::new(),
            typed_reading: String::new(),
            typed_definition: String::new(),
            glossaries: vec![
                hanstat_reading_core::anki_template::AnkiGlossEntry {
                    dict_title: "CC-CEDICT".into(),
                    html_glossaries: vec![
                        hanstat_dict::sc::glossary_for_anki(
                            r#"["to find; to discover", "to notice"]"#,
                        )
                        .unwrap_or_default(),
                    ],
                    gloss_tags: vec!["v".into()],
                    plain_lines: Vec::new(),
                    plain_brief: "to find".into(),
                },
                hanstat_reading_core::anki_template::AnkiGlossEntry {
                    dict_title: "Dict2".into(),
                    html_glossaries: vec![
                        hanstat_dict::sc::glossary_for_anki(r#"["uncover <secret>"]"#)
                            .unwrap_or_default(),
                    ],
                    gloss_tags: vec![String::new()],
                    plain_lines: Vec::new(),
                    plain_brief: "uncover <secret>".into(),
                },
            ],
            freqs: vec![
                AnkiFreqEntry {
                    dict_title: "Danmei Rank".into(),
                    values: vec![("100".into(), 100), ("#100".into(), 100)],
                },
                AnkiFreqEntry {
                    dict_title: "Web Novels".into(),
                    values: vec![("300".into(), 300)],
                },
            ],
            cloze: AnkiSentenceCloze {
                prefix: "我<".into(),
                body: "發現".into(),
                suffix: ">了{reading}。".into(),
                sentence_byte_range: None,
                multi_span_html: None,
            },
            book_title: "Book & <Title>".into(),
        };
        let audio = AnkiCardMedia {
            word: "[sound:hanstat_word.mp3]".into(),
            sentence: "[sound:hanstat_du_sent.opus]".into(),
            picture: "<img src=\"p.jpg\">".to_owned(),
        };

        assert_eq!(
            expand_template_for_card("{expression}", &data, &audio),
            "发现"
        );
        assert_eq!(
            expand_template_for_card("{expression-simplified}", &data, &audio),
            "发现"
        );
        assert_eq!(
            expand_template_for_card("{expression-traditional}", &data, &audio),
            "發現"
        );
        assert_eq!(
            expand_template_for_card("{reading}", &data, &audio),
            "fā xiàn"
        );
        assert_eq!(
            expand_template_for_card("{ipa}", &data, &audio),
            "fa˥ ɕjɛn˥˩"
        );
        assert_eq!(
            expand_template_for_card("{pronunciation}", &data, &audio),
            "fa˥ ɕjɛn˥˩"
        );
        assert_eq!(
            expand_template_for_card(
                "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
                &data,
                &audio
            ),
            "我&lt;<b>發現</b>&gt;了{reading}。"
        );
        assert_eq!(
            expand_template_for_card("{sentence}", &data, &audio),
            "我&lt;<b>發現</b>&gt;了{reading}。"
        );
        assert_eq!(
            expand_template_for_card("{document-title}", &data, &audio),
            "Book &amp; &lt;Title&gt;"
        );
        assert_eq!(
            expand_template_for_card("{book}", &data, &audio),
            "Book &amp; &lt;Title&gt;"
        );
        assert_eq!(
            expand_template_for_card("{audio}", &data, &audio),
            "[sound:hanstat_word.mp3]"
        );
        assert_eq!(
            expand_template_for_card("{sentence-audio}", &data, &audio),
            "[sound:hanstat_du_sent.opus]"
        );
        assert_eq!(
            expand_template_for_card("{screenshot}", &data, &audio),
            "<img src=\"p.jpg\">"
        );
        assert_eq!(
            expand_template_for_card("{popup-selection-text}", &data, &audio),
            ""
        );
        assert_eq!(
            expand_template_for_card("{frequencies}", &data, &audio),
            r#"<ul style="text-align: left;"><li>Danmei Rank: 100, #100</li><li>Web Novels: 300</li></ul>"#
        );
        // Harmonic mean of 100 and 300 = 2 / (1/100 + 1/300) = 150.
        assert_eq!(
            expand_template_for_card("{frequency-harmonic-rank}", &data, &audio),
            "150"
        );
        assert_eq!(
            expand_template_for_card("{single-frequency-Danmei-Rank}", &data, &audio),
            "100, #100"
        );
        assert_eq!(
            expand_template_for_card("{single-frequency-unused}", &data, &audio),
            ""
        );
        // Unknown non-frequency markers stay literal.
        assert_eq!(
            expand_template_for_card("{unknown-marker}", &data, &audio),
            "{unknown-marker}"
        );

        let main_def = expand_template_for_card("{main-definition}", &data, &audio);
        let first_def = expand_template_for_card("{glossary-first}", &data, &audio);
        let all_def = expand_template_for_card("{glossary}", &data, &audio);
        assert_eq!(main_def, first_def);
        assert!(main_def.contains("yomitan-glossary"));
        assert!(main_def.contains(r#"data-dictionary="CC-CEDICT""#));
        assert!(main_def.contains("<i>(v)</i> "));
        assert!(!main_def.contains("<i>(v, CC-CEDICT)</i>"));
        assert!(!main_def.contains("Dict2"));
        assert!(all_def.contains("<i>(v, CC-CEDICT)</i> "));
        assert!(all_def.contains("<i>(Dict2)</i> "));
        assert!(all_def.contains("&lt;secret&gt;"));
        assert_eq!(
            expand_template_for_card("{glossary-brief}", &data, &audio),
            "to find"
        );

        // Korean reading falls back to IPA when reading is empty or equals headword.
        let ko = AnkiCardData {
            headword: "먹다".into(),
            book_word: "먹었어요".into(),
            reading: "먹다".into(),
            pron: vec!["mʌk̚t͈a".into()],
            pitch: Vec::new(),
            lang: hanstat_reading_core::lang::Lang::Ko,
            ..Default::default()
        };
        assert_eq!(
            expand_template_for_card("{expression}", &ko, &audio),
            "먹다"
        );
        assert_eq!(expand_template_for_card("{reading}", &ko, &audio), "mʌk̚t͈a");
        assert_eq!(expand_template_for_card("{ipa}", &ko, &audio), "mʌk̚t͈a");
    }

    #[test]
    fn anki_pitch_accent_markers() {
        let data = AnkiCardData {
            headword: "橋".into(),
            reading: "はし".into(),
            pitch: vec![2, 0],
            ..Default::default()
        };
        let audio = AnkiCardMedia::default();
        assert_eq!(
            expand_template_for_card("{pitch-accent-positions}", &data, &audio),
            "2, 0"
        );
        assert_eq!(
            expand_template_for_card("{pitch-accent-categories}", &data, &audio),
            "odaka, heiban"
        );
        let kyou = AnkiCardData {
            headword: "今日".into(),
            reading: "きょう".into(),
            pitch: vec![1],
            ..Default::default()
        };
        assert_eq!(
            expand_template_for_card("{pitch-accent-categories}", &kyou, &audio),
            "atamadaka"
        );
        let taberu = AnkiCardData {
            headword: "食べる".into(),
            reading: "たべる".into(),
            lang: hanstat_reading_core::lang::Lang::Ja,
            ..Default::default()
        };
        assert_eq!(
            expand_template_for_card("{furigana-plain}", &taberu, &audio),
            "食[た]べる"
        );
        assert_eq!(
            default_anki_field_template("ExpressionFurigana", false),
            "{furigana-plain}"
        );
    }

    /// Dictionaries made from `(id, files)` zips under `dir`, imported and
    /// enabled in order, as the popup's engine.
    fn test_engine(dir: &std::path::Path, dicts: &[(&str, &[(&str, &str)])]) -> DictEngineInner {
        use std::io::Write as _;
        let root = dir.join("dicts");
        let mut entries = Vec::new();
        for (id, files) in dicts {
            let z = dir.join(format!("{id}.zip"));
            let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
            for (n, body) in *files {
                w.start_file(*n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
            dict_import::import(
                &z,
                &dict_manage::tmp_dir(&root, id),
                &dict_import::Progress::default(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            dict_manage::swap(&root, id).unwrap();
            entries.push(dict_format::Entry {
                id: (*id).into(),
                enabled: true,
                check: None,
                collapsed: false,
                lang: None,
            });
        }
        dict_format::Manifest {
            dicts: entries,
            last_auto_check: 0,
            default_installed: true,
            ko_default_installed: false,
            ja_default_installed: false,
            extra_defaults_installed: Default::default(),
        }
        .save(&root)
        .unwrap();
        let (engine, errors) = Engine::load(&root, None);
        assert!(errors.is_empty(), "{errors:?}");
        DictEngineInner {
            dict_count: engine.dicts.len(),
            engine,
            sheets: std::sync::Arc::new(Vec::new()),
            collapsed_titles: std::collections::HashSet::new(),
        }
    }

    /// A Japanese word gets its kanji from a kanji dictionary after its own
    /// entries (not on Anki cards); a kanji no dictionary has as a word gets
    /// its kanji entry alone.
    #[test]
    fn japanese_popup_lists_the_word_kanji() {
        let tmp = tempfile::tempdir().unwrap();
        let mut inner = test_engine(
            tmp.path(),
            &[
                (
                    "terms",
                    &[
                        (
                            "index.json",
                            r#"{"title":"JA terms","revision":"1","format":3,"sourceLanguage":"ja"}"#,
                        ),
                        (
                            "term_bank_1.json",
                            r#"[["先生","せんせい","","",0,["teacher"],1,""]]"#,
                        ),
                    ],
                ),
                (
                    "kanji",
                    &[
                        (
                            "index.json",
                            r#"{"title":"KANJIDIC test","revision":"1","format":3}"#,
                        ),
                        (
                            "kanji_bank_1.json",
                            r#"[["先","セン","さき","",["before"],{"strokes":"6","jlpt":"4"}],
                        ["生","セイ ショウ","い.きる","",["life"],{"strokes":"5"}],
                        ["鬱","ウツ","","",["gloom"],{"strokes":"29"}]]"#,
                        ),
                    ],
                ),
            ],
        );

        let (_, groups) = lookup_slice_locked(
            &mut inner,
            "先生が来た",
            0,
            Some(Lang::Ja),
            None,
            None,
            true,
        )
        .unwrap();
        let g = &groups[0];
        assert_eq!(g.headword, "先生");
        let titles: Vec<&str> = g.entries.iter().map(|e| e.dict_title.as_str()).collect();
        assert_eq!(titles, ["JA terms", "KANJIDIC test"]);
        let k = &g.entries[1];
        assert!(k.kanji);
        assert_eq!(k.raw_glossaries.len(), 2);
        let text = k.export_text(&g.headword, &mut Vec::new());
        assert!(text.contains("先") && text.contains("セン") && text.contains("before"));
        assert!(text.contains("6 strokes") && text.contains("old JLPT 4"));
        assert!(text.contains("セイ、ショウ") && text.contains("life"));
        let card = anki_card_data_from_group(
            g,
            Lang::Ja,
            String::new(),
            String::new(),
            Vec::new(),
            AnkiSentenceCloze::default(),
            String::new(),
        );
        assert_eq!(card.glossaries.len(), 1);

        let (_, groups) =
            lookup_slice_locked(&mut inner, "鬱だ", 0, Some(Lang::Ja), None, None, true).unwrap();
        assert!(groups[0].unlisted);
        assert_eq!(groups[0].entries.len(), 1);
        assert!(
            groups[0].entries[0]
                .lines
                .iter()
                .any(|l| l.spans.iter().any(|s| s.text.contains("gloom")))
        );
    }

    /// "Show words your dictionaries don't have" off: the entries below such a word come first,
    /// and the word itself only shows when there are none.
    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn unlisted_words_can_be_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let mut inner = test_engine(
            tmp.path(),
            &[(
                "zh",
                &[
                    (
                        "index.json",
                        r#"{"title":"ZH","revision":"1","format":3,"sourceLanguage":"zh"}"#,
                    ),
                    (
                        "term_bank_1.json",
                        r#"[["桌","zhuō","","",0,["table"],1,""]]"#,
                    ),
                ],
            )],
        );
        let mut heads = |text: &str, show: bool| {
            let (ranges, groups) =
                lookup_slice_locked(&mut inner, text, 2, Some(Lang::Zh), None, None, show).unwrap();
            let heads: Vec<String> = groups.iter().map(|g| g.headword.clone()).collect();
            (ranges, heads)
        };
        let whole = "桌肚".len();
        assert_eq!(
            heads("桌肚里", true),
            (vec![0..whole], vec!["桌肚".to_owned(), "桌".to_owned()])
        );
        assert_eq!(
            heads("桌肚里", false),
            (vec![0.."桌".len()], vec!["桌".to_owned()])
        );
        assert_eq!(
            heads("沧溟里", false),
            (vec![0..whole], vec!["沧溟".to_owned()])
        );
    }

    /// A Japanese group marks the word the book counts (呼んでいた → 呼ぶ),
    /// keeps the text as written for cloze and names, and a word no
    /// dictionary has gets an unlisted entry from Sudachi's word. Needs the
    /// Sudachi dictionary (`HANSTAT_MODEL_DIR`); skipped without it.
    #[test]
    fn japanese_popup_marks_the_analysis_key() {
        let para = "彼を呼んでいた。鉛筆を買った。";
        let Some(hint) = hanstat::japanese::hint_at(para, "彼を".len()) else {
            eprintln!("no Sudachi dictionary: skipped");
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut inner = test_engine(
            tmp.path(),
            &[(
                "terms",
                &[
                    (
                        "index.json",
                        r#"{"title":"JA terms","revision":"1","format":3,"sourceLanguage":"ja"}"#,
                    ),
                    (
                        "term_bank_1.json",
                        r#"[["呼ぶ","よぶ","","v5",0,["to call"],1,""],
                            ["買う","かう","","v5",0,["to buy"],2,""]]"#,
                    ),
                ],
            )],
        );
        assert_eq!(hint.key, "呼ぶ");
        let at = "彼を".len();
        let (_, groups) = lookup_slice_locked(
            &mut inner,
            &para[at..],
            0,
            Some(Lang::Ja),
            Some(&hint),
            None,
            true,
        )
        .unwrap();
        let g = &groups[0];
        assert_eq!(
            (
                g.headword.as_str(),
                g.book_word.as_str(),
                g.written.as_str()
            ),
            ("呼ぶ", "呼ぶ", "呼んでいた")
        );

        let at = para.find("鉛筆").unwrap();
        let hint = hanstat::japanese::hint_at(para, at).unwrap();
        let (_, groups) = lookup_slice_locked(
            &mut inner,
            &para[at..],
            0,
            Some(Lang::Ja),
            Some(&hint),
            None,
            true,
        )
        .unwrap();
        assert!(groups[0].unlisted);
        assert_eq!(groups[0].book_word, "鉛筆");
        assert_eq!(groups[0].written, "鉛筆");
    }

    /// Inflected Japanese and Korean words highlight the entire matched surface
    /// span (e.g. `座ります` → `座る`, `먹었어요` → `먹다`), not just the
    /// dictionary headword's length.
    #[test]
    fn inflected_lookup_highlights_full_matched_word() {
        let tmp = tempfile::tempdir().unwrap();
        let mut inner = test_engine(
            tmp.path(),
            &[
                (
                    "ja_terms",
                    &[
                        (
                            "index.json",
                            r#"{"title":"JA terms","revision":"1","format":3,"sourceLanguage":"ja"}"#,
                        ),
                        (
                            "term_bank_1.json",
                            r#"[["座る","すわる","","v5",0,["to sit"],1,""],
                                ["座り","すわり","","n",0,["sitting"],2,""],
                                ["食べる","たべる","","v1",0,["to eat"],3,""]]"#,
                        ),
                    ],
                ),
                (
                    "ko_terms",
                    &[
                        (
                            "index.json",
                            r#"{"title":"KO terms","revision":"1","format":3,"sourceLanguage":"ko"}"#,
                        ),
                        (
                            "term_bank_1.json",
                            r#"[["먹다","먹다","","v",0,["to eat"],1,""]]"#,
                        ),
                    ],
                ),
            ],
        );

        let ja_slice = "座りますか？」";
        let (ja_ranges, ja_groups) =
            lookup_slice_locked(&mut inner, ja_slice, 0, Some(Lang::Ja), None, None, true).unwrap();
        assert_eq!(ja_groups[0].headword, "座る");
        assert_eq!(ja_groups[0].written, "座ります");
        assert_eq!(ja_ranges, vec![0.."座ります".len()]);
        assert_eq!(&ja_slice[ja_ranges[0].clone()], "座ります");

        let kana_slice = "たべていた。";
        let (kana_ranges, kana_groups) =
            lookup_slice_locked(&mut inner, kana_slice, 0, Some(Lang::Ja), None, None, true)
                .unwrap();
        assert_eq!(kana_groups[0].headword, "食べる");
        assert_eq!(kana_ranges, vec![0.."たべていた".len()]);
        assert_eq!(&kana_slice[kana_ranges[0].clone()], "たべていた");

        let ko_slice = "먹었어요.";
        let (ko_ranges, ko_groups) =
            lookup_slice_locked(&mut inner, ko_slice, 0, Some(Lang::Ko), None, None, true).unwrap();
        assert_eq!(ko_groups[0].headword, "먹다");
        assert_eq!(ko_ranges, vec![0.."먹었어요".len()]);
        assert_eq!(&ko_slice[ko_ranges[0].clone()], "먹었어요");
    }

    #[test]
    fn anki_card_profile_duplicate_scope_defaults_to_deck_and_round_trips() {
        let legacy: AnkiCardSettings = serde_json::from_str(
            r#"{"enabled":true,"deck":"Mining","model":"Lapis","check_all_models":true}"#,
        )
        .unwrap();
        assert_eq!(legacy.chinese.duplicate_scope, DuplicateScope::Deck);
        assert!(!legacy.chinese.allow_duplicates);
        assert!(legacy.chinese.check_all_models);
        assert_eq!(legacy.korean.duplicate_scope, DuplicateScope::Deck);
        assert_eq!(legacy.japanese.duplicate_scope, DuplicateScope::Deck);

        let mut custom = legacy;
        custom.chinese.duplicate_scope = DuplicateScope::Collection;
        custom.chinese.allow_duplicates = true;
        custom.japanese.duplicate_scope = DuplicateScope::Collection;
        let json = serde_json::to_string(&custom).unwrap();
        let back: AnkiCardSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.chinese.duplicate_scope, DuplicateScope::Collection);
        assert!(back.chinese.allow_duplicates);
        assert_eq!(back.korean.duplicate_scope, DuplicateScope::Deck);
        assert!(!back.korean.allow_duplicates);
        assert_eq!(back.japanese.duplicate_scope, DuplicateScope::Collection);
    }

    #[test]
    fn popup_config_tolerant_parse_preserves_valid_fields_and_anki_profiles() {
        let mixed = br#"{
            "lookup_key": "UnknownFutureKey",
            "scan_delay_ms": 400,
            "tone_colors_word": true,
            "popup_theme": "nord",
            "anki": {
                "enabled": true,
                "deck": "Chinese::Mining",
                "model": "Lapis",
                "fields": [["Expression", "{expression}"]],
                "duplicate_scope": "future_scope",
                "korean": {
                    "deck": "Korean::Mining",
                    "model": "KoCard",
                    "duplicate_scope": "bad_scope",
                    "allow_duplicates": true
                }
            }
        }"#;
        let cfg = PopupConfig::parse_tolerant(mixed).expect("valid fields must survive");
        assert_eq!(cfg.lookup_key, LookupModifier::Shift);
        assert_eq!(cfg.scan_delay_ms, 400);
        assert!(cfg.tone_colors_word);
        assert_eq!(cfg.popup_theme, "nord");
        assert_eq!(cfg.anki.chinese.deck, "Chinese::Mining");
        assert_eq!(cfg.anki.chinese.model, "Lapis");
        assert_eq!(cfg.anki.chinese.duplicate_scope, DuplicateScope::Deck);
        assert_eq!(cfg.anki.korean.deck, "Korean::Mining");
        assert_eq!(cfg.anki.korean.model, "KoCard");
        assert!(cfg.anki.korean.allow_duplicates);
        assert_eq!(cfg.anki.korean.duplicate_scope, DuplicateScope::Deck);
    }

    #[test]
    fn popup_config_migrates_legacy_reader_json_and_korean_deck() {
        let dir = tempfile::tempdir().unwrap();
        let popup_path = dir.path().join("popup_dictionary.json");
        let reader_path = dir.path().join("reader.json");
        std::fs::write(
            &reader_path,
            br#"{
                "serif": "Source Han Serif SC",
                "size": 24.0,
                "positions": { "abc": 1 },
                "lookup_key": "Alt",
                "show_counts": false,
                "anki": {
                    "enabled": true,
                    "deck": "ZH",
                    "model": "Lapis",
                    "fields": [["Expression", "{expression}"]],
                    "korean_deck": "KO"
                }
            }"#,
        )
        .unwrap();

        let cfg = PopupConfig::load_from(&popup_path, &reader_path);
        assert_eq!(cfg.lookup_key, LookupModifier::Alt);
        assert!(!cfg.show_counts);
        assert_eq!(cfg.anki.chinese.deck, "ZH");
        assert_eq!(cfg.anki.korean.deck, "KO");
        assert_eq!(cfg.anki.korean.model, "Lapis");
        assert_eq!(cfg.anki.korean.fields, cfg.anki.chinese.fields);
        assert!(cfg.anki.korean_deck.is_empty());
        // Unrelated reader.json keys must not leak into popup_dictionary.json's `extra`.
        assert!(!cfg.extra.contains_key("serif"));
        assert!(!cfg.extra.contains_key("positions"));
    }

    #[test]
    fn popup_config_defaults_harmonic_freq_true_and_preserves_explicit_false() {
        assert!(PopupConfig::default().harmonic_freq);
        let empty: PopupConfig = serde_json::from_str("{}").unwrap();
        assert!(empty.harmonic_freq);
        let explicit_off: PopupConfig = serde_json::from_str(r#"{"harmonic_freq":false}"#).unwrap();
        assert!(!explicit_off.harmonic_freq);
    }

    #[test]
    fn extract_gloss_lines_skips_yomitan_deinflection_arrays() {
        let mut out = Vec::new();
        extract_gloss_lines(
            r#"[["Kuh",["Akkusativ Plural"]],["Kuh",["Genitiv Plural"]]]"#,
            &mut out,
        );
        assert!(
            out.is_empty(),
            "redirect arrays must not become fallback lines: {out:?}"
        );

        let mut mixed = Vec::new();
        extract_gloss_lines(
            r#"["Muttertier des Hausrinds",["Bulle",["feminine"]]]"#,
            &mut mixed,
        );
        assert_eq!(mixed, vec!["Muttertier des Hausrinds"]);
    }

    #[test]
    fn lookup_word_standalone_resolves_european_languages() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = test_engine(
            tmp.path(),
            &[
                (
                    "de_terms",
                    &[
                        (
                            "index.json",
                            r#"{"title":"wty-de-en","revision":"1","format":3,"sourceLanguage":"de","targetLanguage":"en"}"#,
                        ),
                        (
                            "term_bank_1.json",
                            r#"[["Haus","","n neut","",0,["house"],1,""],
                                ["Häuser","","pl","",0,[["Haus",["plural"]]],2,""]]"#,
                        ),
                    ],
                ),
                (
                    "en_terms",
                    &[
                        (
                            "index.json",
                            r#"{"title":"wty-en-en","revision":"1","format":3,"sourceLanguage":"en","targetLanguage":"en"}"#,
                        ),
                        (
                            "term_bank_1.json",
                            r#"[["house","","n","",0,["a building for human habitation"],1,""]]"#,
                        ),
                    ],
                ),
            ],
        );
        let mut engine = DictPopupEngine::new_deferred();
        engine.inner = std::sync::Arc::new(std::sync::Mutex::new(inner));
        engine.has_latin_term_dicts = true;

        let de_groups = engine.lookup_word_standalone("Häuser", Some(Lang::De));
        assert_eq!(de_groups.len(), 1);
        assert_eq!(de_groups[0].headword, "Haus");
        assert_eq!(
            de_groups[0].gender,
            Some(hanstat::dict::lookup::GrammaticalGender::Neuter)
        );

        let en_groups = engine.lookup_word_standalone("houses", Some(Lang::En));
        assert_eq!(en_groups.len(), 1);
        assert_eq!(en_groups[0].headword, "house");
    }
}

//! Real Yomitan dictionary lookup bridge for the GPUI Reader.
//!
//! Uses `hanstat::dict::lookup::Engine` directly on the user's imported
//! dictionaries in `hanstat::dict::root()`, parses structured-content / plain
//! Yomitan JSON glossaries into clean entries, and tones Pinyin syllables with
//! `hanstat_reading_core::pinyin::tones`.

use gpui::{Bounds, Pixels};
use hanstat::anki_connect::{Client as AnkiClient, DEFAULT_URL, Note};
use hanstat::dict::lookup::{Engine, Group, JaHint};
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
    watch: Option<(u64, u64, usize, bool)>,
}

impl LookupKeyCloseTracker {
    pub fn reset(&mut self) {
        self.prev_held = false;
        self.watch = None;
    }

    pub fn on_other_input(&mut self) {
        if let Some(w) = &mut self.watch {
            w.3 = true;
        }
    }

    pub fn on_modifier_state(
        &mut self,
        held: bool,
        dismiss_enabled: bool,
        popup_open: bool,
        rev: (u64, u64, usize),
    ) -> LookupKeyAction {
        let was_held = self.prev_held;
        self.prev_held = held;
        if held && !was_held {
            if dismiss_enabled && popup_open {
                self.watch = Some((rev.0, rev.1, rev.2, false));
            } else {
                self.watch = None;
            }
            LookupKeyAction::TriggerLookup
        } else if !held && was_held {
            if let Some((r0, r1, r2, other_input)) = self.watch.take()
                && dismiss_enabled
                && popup_open
                && !other_input
                && (r0, r1, r2) == rev
            {
                return LookupKeyAction::DismissPopup;
            }
            LookupKeyAction::None
        } else {
            LookupKeyAction::None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnkiCardProfile {
    pub deck: String,
    pub model: String,
    pub fields: Vec<(String, String)>,
    pub tags: String,
    pub check_all_models: bool,
}

impl Default for AnkiCardProfile {
    fn default() -> Self {
        Self {
            deck: String::new(),
            model: String::new(),
            fields: Vec::new(),
            tags: "hanstat".to_owned(),
            check_all_models: false,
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
}

impl Default for AnkiCardSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            url: DEFAULT_URL.to_owned(),
            key: String::new(),
            chinese: AnkiCardProfile::default(),
            korean: AnkiCardProfile::default(),
        }
    }
}

impl AnkiCardSettings {
    pub fn profile(&self, korean: bool) -> &AnkiCardProfile {
        if korean { &self.korean } else { &self.chinese }
    }

    pub fn profile_mut(&mut self, korean: bool) -> &mut AnkiCardProfile {
        if korean {
            &mut self.korean
        } else {
            &mut self.chinese
        }
    }
}

/// Full drop-in representation of `%LOCALAPPDATA%\hanstat\popup_dictionary.json`.
/// Unknown fields are preserved round-trip.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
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
            lookup_key: LookupModifier::Shift,
            dismiss_on_lookup_key: true,
            scan_delay_ms: 250,
            auto_hide: false,
            hide_delay_ms: 0,
            freq_sort: None,
            show_dict_names: true,
            show_freq: true,
            harmonic_freq: false,
            tone_colors: true,
            tone_colors_word: false,
            custom_tone_colors: None,
            pitch_line: true,
            pitch_colors: false,
            pitch_colors_word: false,
            custom_pitch_colors: None,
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
            let ranks = freqs
                .iter()
                .filter_map(|entry| entry.values.iter().find(|(_, v)| *v > 0).map(|(_, v)| *v));
            return harmonic_rank(ranks)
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

    pub fn load() -> Self {
        let p = Self::path();
        if let Ok(bytes) = hanstat::saver::read(&p)
            && let Ok(cfg) = serde_json::from_slice::<Self>(&bytes)
        {
            return cfg;
        }
        Self::default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = hanstat::saver::write(&p, json);
        }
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
}

impl DictEntry {
    /// Return plain-text definitions even when this dictionary entry was collapsed
    /// (and therefore skipped eager structured-content parsing).
    pub fn plain_definitions(&self, headword: &str) -> Vec<String> {
        if !self.definitions.is_empty() {
            return self.definitions.clone();
        }
        parse_entry_glossaries(&self.raw_glossaries, None, headword).1
    }

    /// Include folded details and dictionaries the reader never expanded.
    pub fn export_text(&self, headword: &str, forms: &mut Vec<String>) -> String {
        let parsed;
        let lines = if self.raw_glossaries.is_empty() {
            &self.lines
        } else {
            parsed = parse_full_glossaries(&self.raw_glossaries, None, headword);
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

/// Full frequency-list data for a headword group (all values + numeric ranks for Anki).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiFreqEntry {
    pub dict_title: String,
    /// `(display, numeric_rank)` pairs in dictionary order.
    pub values: Vec<(String, i64)>,
}

fn harmonic_rank(ranks: impl Iterator<Item = i64>) -> Option<i64> {
    let mut count = 0;
    let mut reciprocal_sum = 0.0;
    for rank in ranks.filter(|&v| v > 0) {
        count += 1;
        reciprocal_sum += 1.0 / rank as f64;
    }
    if count == 0 {
        return None;
    }
    let mean = count as f64 / reciprocal_sum;
    // Account for accumulated reciprocal roundoff before flooring (e.g. 93, 93).
    Some((mean + mean * f64::EPSILON * count as f64).floor() as i64)
}

/// One rendered headword group inside the Yomitan popup.
#[derive(Clone, Debug)]
pub struct PopupGroup {
    pub headword: String,
    /// What is marked known, counted and looked up in the history: the text
    /// as written for Chinese and Korean, the analysis key for Japanese
    /// (呼んでいた → 呼ぶ; [`ja_book_word`]).
    pub book_word: String,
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
    /// Korean deinflection trace (e.g. `-아/어요`, `-았/었-`).
    pub trace: Vec<String>,
    pub reading_tones: Vec<(String, u8)>,
    pub freqs_full: Vec<AnkiFreqEntry>,
    pub entries: Vec<DictEntry>,
}

/// Active Shift-hover dictionary lookup state anchored to exact word bounds.
#[derive(Clone, Debug)]
pub struct ActiveLookup {
    pub chapter_idx: usize,
    pub para_idx: usize,
    /// UTF-8 byte offset in the full paragraph, including text on earlier pages.
    pub byte_start: usize,
    /// Highlighted UTF-8 byte ranges within the rendered paragraph string (usually 1 range, or 2 for separable verbs).
    pub highlight_byte_ranges: Vec<Range<usize>>,
    /// Exact window-space bounding box of the highlighted word (for anchoring above/below).
    pub word_bounds: Bounds<Pixels>,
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
    pub is_korean: bool,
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
}

type LookupHit = (Vec<Range<usize>>, Vec<PopupGroup>);
type CachedLookup = Option<(Vec<Range<usize>>, std::sync::Arc<Vec<PopupGroup>>)>;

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
}

fn build_meta_and_markers(root: &Path) -> (Vec<DictMetaRow>, Vec<(String, String)>) {
    let mut markers: Vec<(String, String)> = ANKI_MARKERS
        .iter()
        .map(|&(m, d)| (m.to_owned(), d.to_owned()))
        .collect();
    let mut rows = Vec::new();
    for (entry, meta) in dict_manage::list(root) {
        match meta {
            Some(m) => {
                if entry.enabled && m.freqs > 0 {
                    let slug = freq_marker_name(&m.title);
                    if !slug.is_empty() {
                        markers.push((
                            format!("{{single-frequency-{slug}}}"),
                            format!("Rank from frequency list “{}”", m.title),
                        ));
                    }
                }
                let kind = if m.has_pron() {
                    "Pronunciation"
                } else if m.has_terms() && m.has_freq() {
                    "Terms, frequency"
                } else if m.has_freq() {
                    "Frequency"
                } else {
                    "Terms"
                };
                let mut tip_parts = Vec::new();
                if !m.revision.is_empty() {
                    tip_parts.push(format!("Revision {}", m.revision));
                }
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
                    count: m.terms.max(m.freqs) as usize,
                    kind,
                    rev: m.revision.clone(),
                    is_korean: m.is_korean(),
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
                is_korean: false,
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
    let freq_dicts: Vec<(String, String)> = engine
        .dicts
        .iter()
        .filter(|d| d.has_freq)
        .map(|d| (d.id.clone(), d.title.clone()))
        .collect();
    let installed_titles: Vec<String> = engine.dicts.iter().map(|d| d.title.clone()).collect();
    let (meta_rows, anki_markers) = build_meta_and_markers(&root);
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
        }
    }

    pub fn install_loaded(&mut self, loaded: LoadedDictEngine) {
        self.sheets = std::sync::Arc::clone(&loaded.inner.sheets);
        self.dict_count = loaded.inner.dict_count;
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
        let (meta_rows, anki_markers) = build_meta_and_markers(&hanstat::dict::root());
        self.meta_rows = meta_rows;
        self.anki_markers = anki_markers;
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

    pub fn delete_dict(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        hanstat::dict::service::stop_prefetch_threads();
        // Drop active memory maps before deleting the folder
        if let Ok(mut guard) = self.inner.lock() {
            guard.engine = Engine::empty();
        }
        let res = dict_manage::delete(&root, id);
        self.reload();
        res
    }

    pub fn reload(&mut self) {
        let loaded = load_dict_engine_blocking(self.config.freq_sort.as_deref());
        self.install_loaded(loaded);
    }

    /// Standalone word lookup (for nested definition lookups and Book Analysis).
    pub fn lookup_word_standalone(&mut self, word: &str) -> Vec<PopupGroup> {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let res = guard.engine.lookup_limit(trimmed, 5, true);
        res.groups
            .iter()
            .take(5)
            .enumerate()
            .map(|(gi, g)| {
                build_popup_group(
                    &guard.engine,
                    &guard.sheets,
                    &guard.collapsed_titles,
                    g,
                    trimmed,
                    gi < 3,
                )
            })
            .collect()
    }

    /// Check the UI-thread O(1) LRU lookup cache without touching the engine lock.
    /// Returns `Some(cached_result)` on cache hit, or `None` on cache miss.
    pub fn lookup_cache_get(
        &mut self,
        rendered_para: &str,
        byte_start: usize,
        book_word_chars: usize,
    ) -> Option<Option<LookupHit>> {
        let slice = rendered_para.get(byte_start..)?;
        let first = slice.chars().next()?;
        if first.is_whitespace() || is_non_word_punct(first) {
            return Some(None);
        }
        let cache_key = (slice.chars().take(16).collect::<String>(), book_word_chars);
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
        if let Some(hit) = self.lookup_cache_get(rendered_para, byte_start, book_word_chars) {
            return hit;
        }
        let slice = rendered_para.get(byte_start..)?;
        let cache_key = (slice.chars().take(16).collect::<String>(), book_word_chars);
        let rel = lookup_slice_with_inner(&self.inner, slice, book_word_chars);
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

/// Run an uncached dictionary lookup against the shared engine with coalescing:
/// returns `None` immediately (without doing lookup work) if `latest_seq` has
/// already moved past `my_seq`, preventing stale hover tasks from piling up on
/// the engine mutex during rapid pointer sweeps.
pub fn lookup_slice_coalesced(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    slice: &str,
    book_word_chars: usize,
    latest_seq: &std::sync::atomic::AtomicU64,
    my_seq: u64,
    book_lang: Option<Lang>,
    ja_hint: Option<&JaHint>,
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
    ))
}

/// Run an uncached dictionary lookup against the shared engine (safe on background threads!).
#[allow(dead_code)]
pub fn lookup_slice_with_inner(
    inner: &std::sync::Arc<std::sync::Mutex<DictEngineInner>>,
    slice: &str,
    book_word_chars: usize,
) -> CachedLookup {
    let first = slice.chars().next()?;
    if first.is_whitespace() || is_non_word_punct(first) {
        return None;
    }
    let Ok(mut guard) = inner.lock() else {
        return None;
    };
    lookup_slice_locked(&mut guard, slice, book_word_chars, None, None)
}

/// `book_lang`: the open book's language (kanji text is looked up as it);
/// `ja_hint`: the book's analysis of the Japanese word there.
fn lookup_slice_locked(
    guard: &mut DictEngineInner,
    slice: &str,
    book_word_chars: usize,
    book_lang: Option<Lang>,
    ja_hint: Option<&JaHint>,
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
    let mut res = match ja_hint {
        Some(h) => guard.engine.lookup_ja_hinted(slice, h, 5, true),
        None => guard.engine.lookup_limit(slice, 5, true),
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
    if book_word_chars > 0 && !has_book_word {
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
            // A kanji no dictionary has as a word still gets its kanji entry.
            let ja = guard.engine.lang_of(slice) == Lang::Ja;
            let kanji = if ja {
                kanji_entries(&guard.engine, &guard.collapsed_titles, &word)
            } else {
                Vec::new()
            };
            let book_word = if ja {
                ja_book_word(&Group::unlisted(&word), ja_hint)
            } else {
                word.clone()
            };
            let groups = std::sync::Arc::new(vec![PopupGroup {
                headword: word.clone(),
                written: word,
                book_word,
                raw_reading: String::new(),
                scripts_simp: None,
                scripts_trad: None,
                unlisted: true,
                forms: Vec::new(),
                pron: Vec::new(),
                pitch: Vec::new(),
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

    let ja = guard.engine.lang_of(slice) == Lang::Ja;
    let mut groups: Vec<PopupGroup> = res
        .groups
        .iter()
        .take(5)
        .enumerate()
        .map(|(gi, g)| {
            let mut pg = build_popup_group(
                &guard.engine,
                &guard.sheets,
                &guard.collapsed_titles,
                g,
                slice,
                gi < 3,
            );
            if ja {
                pg.book_word = ja_book_word(g, ja_hint);
            }
            pg
        })
        .collect();
    // The first word's kanji, from kanji dictionaries (Japanese only).
    if ja && let Some(g0) = groups.first_mut() {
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

pub fn freq_marker_name(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// All Yomitan-compatible template markers supported by Anki Card Setup.
pub const ANKI_MARKERS: &[(&str, &str)] = &[
    ("{expression}", "The word, as the dictionary writes it"),
    (
        "{expression-simplified}",
        "The word in Simplified characters (dictionary form or OpenCC)",
    ),
    (
        "{expression-traditional}",
        "The word in Traditional characters (dictionary form or OpenCC)",
    ),
    ("{reading}", "Pinyin for Chinese, reading or IPA for Korean"),
    ("{ipa}", "IPA pronunciation from pronunciation dictionaries"),
    (
        "{pitch-accent-positions}",
        "Japanese: where the pitch falls, from pitch dictionaries (0 平板)",
    ),
    (
        "{pitch-accent-categories}",
        "Japanese: the accent pattern (heiban, atamadaka, nakadaka, odaka)",
    ),
    ("{main-definition}", "The first dictionary's definitions"),
    ("{glossary}", "Every dictionary's definitions"),
    (
        "{glossary-first}",
        "The first dictionary's definitions (same as {main-definition})",
    ),
    (
        "{glossary-brief}",
        "Brief first gloss from the first dictionary",
    ),
    (
        "{sentence}",
        "The book's sentence with the looked-up word in bold",
    ),
    ("{cloze-prefix}", "The sentence before the word"),
    ("{cloze-body}", "The word as the book writes it"),
    ("{cloze-suffix}", "The sentence after the word"),
    ("{document-title}", "The book's title"),
    ("{frequencies}", "The frequency lists' ranks, as a list"),
    (
        "{frequency-harmonic-rank}",
        "Combined harmonic mean frequency rank for sorting (9999999 if none)",
    ),
    (
        "{audio}",
        "The word, spoken by the Read Aloud voice (empty if none set up)",
    ),
    (
        "{sentence-audio}",
        "The sentence, from downloaded DuChinese/book audio or the Read Aloud voice",
    ),
    ("{screenshot}", "Empty placeholder (Yomitan compatibility)"),
    (
        "{popup-selection-text}",
        "Empty placeholder (Yomitan compatibility)",
    ),
];

/// Guess Yomitan / Lapis default template for a note type field name.
pub fn default_anki_field_template(field: &str, first: bool) -> &'static str {
    let exact: &[(&str, &str)] = &[
        ("Expression", "{expression}"),
        ("ExpressionReading", "{reading}"),
        ("ExpressionAudio", "{audio}"),
        ("SentenceAudio", "{sentence-audio}"),
        ("SelectionText", "{popup-selection-text}"),
        ("MainDefinition", "{main-definition}"),
        (
            "Sentence",
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
        ),
        ("Picture", "{screenshot}"),
        ("Glossary", "{glossary}"),
        ("Frequency", "{frequencies}"),
        ("FreqSort", "{frequency-harmonic-rank}"),
        ("MiscInfo", "{document-title}"),
    ];
    if let Some((_, t)) = exact.iter().find(|(f, _)| f.eq_ignore_ascii_case(field)) {
        return t;
    }
    let low: String = field
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match low.as_str() {
        "simplified" => "{expression-simplified}",
        "traditional" => "{expression-traditional}",
        "word" | "term" | "vocab" | "vocabulary" | "hanzi" | "front" | "key" | "targetword" => {
            "{expression}"
        }
        "reading" | "pinyin" | "wordreading" => "{reading}",
        "ipa" | "pronunciation" => "{ipa}",
        "pitch" | "pitchaccent" | "accent" | "pitchposition" => "{pitch-accent-positions}",
        "pitchpattern" | "pitchcategory" | "accentpattern" => "{pitch-accent-categories}",
        "definition" | "meaning" | "meanings" | "english" | "back" | "gloss" => "{main-definition}",
        "definitions" | "glossaries" => "{glossary}",
        "example" | "examplesentence" | "context" => {
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
        }
        "sentenceaudio" | "exampleaudio" => "{sentence-audio}",
        "audio" | "wordaudio" | "expressionaudio" | "vocabaudio" => "{audio}",
        "frequencysort" => "{frequency-harmonic-rank}",
        "frequencies" => "{frequencies}",
        "source" | "book" => "{document-title}",
        _ if first => "{expression}",
        _ => "",
    }
}

/// Surrounding sentence split into `(prefix, body, suffix)` around the exact looked-up word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiSentenceCloze {
    pub prefix: String,
    pub body: String,
    pub suffix: String,
    /// UTF-8 byte range of `prefix + body + suffix` inside the source paragraph (when known).
    pub sentence_byte_range: Option<Range<usize>>,
}

impl AnkiSentenceCloze {
    pub fn full(&self) -> String {
        let mut s = String::with_capacity(self.prefix.len() + self.body.len() + self.suffix.len());
        s.push_str(&self.prefix);
        s.push_str(&self.body);
        s.push_str(&self.suffix);
        s
    }
}

fn is_sentence_end_punct(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

fn is_sentence_closer(c: char) -> bool {
    matches!(
        c,
        '」' | '』' | '”' | '’' | '）' | ')' | '》' | '】' | '〉' | '"' | '\''
    )
}

fn matching_closer(open: char) -> Option<char> {
    Some(match open {
        '「' => '」',
        '『' => '』',
        '“' => '”',
        '‘' => '’',
        '（' => '）',
        '(' => ')',
        '《' => '》',
        '【' => '】',
        '〈' => '〉',
        _ => return None,
    })
}

fn sentence_end_char_idx(chars: &[char], at: usize, korean: bool) -> Option<usize> {
    let c = chars[at];
    let western = korean && matches!(c, '.' | '?' | '!');
    if !is_sentence_end_punct(c) && !western {
        return None;
    }
    let end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&ch| {
                is_sentence_end_punct(ch) || is_sentence_closer(ch) || (korean && ch == '.')
            })
            .count();
    (!western
        || chars
            .get(end)
            .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
    .then_some(end)
}

/// Extract the exact sentence and `(prefix, body, suffix)` cloze around `word` at `byte_start`
/// inside `paragraph`, matching CJK & Korean sentence boundaries and closing quotes.
pub fn extract_surrounding_cloze(
    paragraph: &str,
    byte_start: Option<usize>,
    word: &str,
    korean: bool,
) -> AnkiSentenceCloze {
    if paragraph.trim().is_empty() {
        return AnkiSentenceCloze {
            body: word.to_owned(),
            ..Default::default()
        };
    }

    // Locate the exact hovered occurrence of `word` when `byte_start` points to it,
    // otherwise fall back to `paragraph.find(word)`.
    let pos_byte = byte_start
        .filter(|&b| b <= paragraph.len() && paragraph.is_char_boundary(b))
        .and_then(|b| {
            if !word.is_empty() && paragraph[b..].starts_with(word) {
                Some(b)
            } else if !word.is_empty() {
                // Allow slight offset drift (e.g. leading punctuation/whitespace) within a small window.
                let win_lo = paragraph[..b]
                    .char_indices()
                    .rev()
                    .nth(3)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                paragraph[win_lo..]
                    .find(word)
                    .map(|rel| win_lo + rel)
                    .or_else(|| paragraph.find(word))
            } else {
                Some(b)
            }
        })
        .or_else(|| (!word.is_empty()).then(|| paragraph.find(word)).flatten());

    let Some(pos_byte) = pos_byte else {
        let trimmed = paragraph.trim();
        let excerpt: String = trimmed.chars().take(150).collect();
        return AnkiSentenceCloze {
            prefix: excerpt,
            body: String::new(),
            suffix: String::new(),
            sentence_byte_range: None,
        };
    };

    let char_starts: Vec<(usize, char)> = paragraph.char_indices().collect();
    let chars: Vec<char> = char_starts.iter().map(|(_, c)| *c).collect();
    let src = char_starts
        .binary_search_by_key(&pos_byte, |(b, _)| *b)
        .unwrap_or(0);
    let word_chars = word.chars().count();
    let side = 150usize;
    let is_block = |c: char| c == '\0' || c == '\n' || c == '\r';

    let mut start = src;
    while start > 0 && src - start < side {
        let c = chars[start - 1];
        if is_block(c)
            || if korean {
                sentence_end_char_idx(&chars, start - 1, true).is_some_and(|e| e <= src)
            } else {
                is_sentence_end_punct(c)
            }
        {
            break;
        }
        start -= 1;
    }
    while start < src && is_sentence_closer(chars[start]) {
        start += 1;
    }

    let mut end = (src + word_chars).min(chars.len());
    while end < chars.len() && end - src < side {
        let c = chars[end];
        if is_block(c) {
            break;
        }
        if let Some(boundary) = sentence_end_char_idx(&chars, end, korean) {
            end = boundary;
            break;
        }
        end += 1;
    }

    // Trim surrounding whitespace while tracking exact offsets.
    while start < src && chars[start].is_whitespace() {
        start += 1;
    }
    while end > (src + word_chars).min(chars.len()) && chars[end - 1].is_whitespace() {
        end -= 1;
    }

    // Trim unmatched opening quote before the word / unmatched closing quote after it.
    let rel_src = src.saturating_sub(start);
    let slice_chars = &chars[start..end];
    let mut trim_lead = 0usize;
    if let Some(i) = (0..rel_src).rev().find(|&i| {
        matching_closer(slice_chars[i]).is_some_and(|close| !slice_chars[i + 1..].contains(&close))
    }) {
        trim_lead = i + 1;
    }
    start += trim_lead;
    let slice_chars = &chars[start..end];
    let rel_after = (src + word_chars)
        .saturating_sub(start)
        .min(slice_chars.len());
    if let Some(i) = (rel_after..slice_chars.len()).find(|&i| {
        let c = slice_chars[i];
        is_sentence_closer(c)
            && !matches!(c, '"' | '\'')
            && !slice_chars[..i]
                .iter()
                .any(|&o| matching_closer(o) == Some(c))
    }) {
        end = start + i;
    }

    let byte_of = |ci: usize| -> usize {
        char_starts
            .get(ci)
            .map(|(b, _)| *b)
            .unwrap_or(paragraph.len())
    };
    let s_byte = byte_of(start);
    let e_byte = byte_of(end);
    let body_start = pos_byte.clamp(s_byte, e_byte);
    let body_end = (pos_byte + word.len()).clamp(body_start, e_byte);

    AnkiSentenceCloze {
        prefix: paragraph[s_byte..body_start].to_owned(),
        body: paragraph[body_start..body_end].to_owned(),
        suffix: paragraph[body_end..e_byte].to_owned(),
        sentence_byte_range: (s_byte < e_byte).then_some(s_byte..e_byte),
    }
}

/// One dictionary's data for Anki card glossary rendering.
#[derive(Clone, Debug, Default)]
pub struct AnkiGlossEntry {
    pub dict_title: String,
    pub raw_glossaries: Vec<String>,
    pub gloss_tags: Vec<String>,
    pub plain_brief: String,
}

/// Complete structured data for expanding Yomitan Anki note templates.
#[derive(Clone, Debug, Default)]
pub struct AnkiCardData {
    pub headword: String,
    pub book_word: String,
    pub reading: String,
    pub pron: Vec<String>,
    /// Japanese pitch accents (downstep positions).
    pub pitch: Vec<u8>,
    pub unlisted: bool,
    pub korean: bool,
    pub scripts_simp: Option<String>,
    pub scripts_trad: Option<String>,
    pub typed_reading: String,
    pub typed_definition: String,
    pub glossaries: Vec<AnkiGlossEntry>,
    pub freqs: Vec<AnkiFreqEntry>,
    pub installed_freq_titles: Vec<String>,
    pub cloze: AnkiSentenceCloze,
    pub book_title: String,
}

impl AnkiCardData {
    pub fn from_group(
        g: &PopupGroup,
        korean: bool,
        typed_reading: String,
        typed_definition: String,
        installed_freq_titles: Vec<String>,
        cloze: AnkiSentenceCloze,
        book_title: String,
    ) -> Self {
        let glossaries = g
            .entries
            .iter()
            .filter(|e| !e.kanji)
            .map(|e| {
                let plain = e.plain_definitions(&g.headword);
                let brief = plain
                    .first()
                    .map(|s| s.split(';').next().unwrap_or(s).trim().to_owned())
                    .unwrap_or_default();
                AnkiGlossEntry {
                    dict_title: e.dict_title.clone(),
                    raw_glossaries: e.raw_glossaries.clone(),
                    gloss_tags: e.gloss_tags.clone(),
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
        Self {
            headword: g.headword.clone(),
            book_word: g.book_word.clone(),
            reading,
            pron: g.pron.clone(),
            pitch: g.pitch.clone(),
            unlisted: g.unlisted,
            korean,
            scripts_simp: g.scripts_simp.clone(),
            scripts_trad: g.scripts_trad.clone(),
            typed_reading,
            typed_definition,
            glossaries,
            freqs: g.freqs_full.clone(),
            installed_freq_titles,
            cloze,
            book_title,
        }
    }

    pub fn for_duplicate_check(g: &PopupGroup, korean: bool) -> Self {
        Self::from_group(
            g,
            korean,
            String::new(),
            String::new(),
            Vec::new(),
            AnkiSentenceCloze::default(),
            String::new(),
        )
    }
}

/// `[sound:...]` tags resolved for `{audio}` and `{sentence-audio}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnkiCardAudio {
    pub word: String,
    pub sentence: String,
}

fn escape_anki_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    hanstat::dict::sc::escape(s, &mut o);
    o
}

fn typed_anki_html(s: &str) -> String {
    escape_anki_html(s.trim())
        .replace("\r\n", "\n")
        .replace('\n', "<br>")
}

fn glossary_html_for_anki(html: &str) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"<a href="[^"]*""#).unwrap());
    static IMG: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"<img [^>]*>"#).unwrap());
    let s = LINK.replace_all(html, "<span");
    let s = s.replace("</a>", "</span>");
    IMG.replace_all(&s, "").into_owned()
}

fn format_anki_glossary(data: &AnkiCardData, first_only: bool) -> String {
    if data.unlisted {
        return typed_anki_html(&data.typed_definition);
    }
    let slice = if first_only {
        &data.glossaries[..data.glossaries.len().min(1)]
    } else {
        &data.glossaries[..]
    };
    let mut items: Vec<(&str, String)> = Vec::new();
    for entry in slice {
        let title = entry.dict_title.as_str();
        for (idx, json) in entry.raw_glossaries.iter().enumerate() {
            let mut body = String::new();
            if hanstat::dict::sc::glossary(json, &mut body).is_err() || body.trim().is_empty() {
                continue;
            }
            let extra_tags = entry.gloss_tags.get(idx).map(String::as_str).unwrap_or("");
            let tags: Vec<&str> = extra_tags
                .split_whitespace()
                .chain(std::iter::once(title).filter(|t| !t.is_empty()))
                .collect();
            let prefix = if tags.is_empty() {
                String::new()
            } else {
                format!("<i>({})</i> ", escape_anki_html(&tags.join(", ")))
            };
            items.push((
                title,
                format!("{prefix}<span>{}</span>", glossary_html_for_anki(&body)),
            ));
        }
        // Fallback when raw JSON wasn't present (e.g. plain-text synthetic entries).
        if entry.raw_glossaries.is_empty() && !entry.plain_brief.is_empty() {
            let prefix = if title.is_empty() {
                String::new()
            } else {
                format!("<i>({})</i> ", escape_anki_html(title))
            };
            items.push((
                title,
                format!(
                    "{prefix}<span>{}</span>",
                    escape_anki_html(&entry.plain_brief)
                ),
            ));
        }
    }
    if items.is_empty() {
        return String::new();
    }
    let mut out = String::from(r#"<div style="text-align: left;" class="yomitan-glossary">"#);
    if items.len() == 1 {
        out.push_str(&format!(
            r#"<div data-dictionary="{}">{}</div>"#,
            escape_anki_html(items[0].0),
            items[0].1
        ));
    } else {
        out.push_str("<ol>");
        for (t, h) in &items {
            out.push_str(&format!(
                r#"<li data-dictionary="{}">{h}</li>"#,
                escape_anki_html(t)
            ));
        }
        out.push_str("</ol>");
    }
    out.push_str("</div>");
    out
}

fn resolve_anki_marker(name: &str, data: &AnkiCardData, audio: &AnkiCardAudio) -> Option<String> {
    let headword = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    Some(match name {
        "expression" => escape_anki_html(headword),
        "expression-simplified" => {
            if data.korean {
                escape_anki_html(headword)
            } else {
                let s = data
                    .scripts_simp
                    .clone()
                    .unwrap_or_else(|| hanstat::script::fold_t2s(headword));
                escape_anki_html(&s)
            }
        }
        "expression-traditional" => {
            if data.korean {
                escape_anki_html(headword)
            } else {
                let t = data
                    .scripts_trad
                    .clone()
                    .unwrap_or_else(|| hanstat::script::fold_s2t(headword));
                escape_anki_html(&t)
            }
        }
        "reading" => {
            if data.unlisted {
                typed_anki_html(&data.typed_reading)
            } else if data.korean {
                if !data.reading.is_empty() && data.reading != headword {
                    escape_anki_html(&data.reading)
                } else if !data.pron.is_empty() {
                    escape_anki_html(&data.pron.join(" · "))
                } else {
                    String::new()
                }
            } else if !data.reading.is_empty() && data.reading != headword {
                escape_anki_html(&data.reading)
            } else {
                String::new()
            }
        }
        "ipa" | "pronunciation" => escape_anki_html(&data.pron.join(" · ")),
        "pitch-accent-positions" => data
            .pitch
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", "),
        "pitch-accent-categories" => {
            let reading = if data.reading.is_empty() {
                headword
            } else {
                data.reading.as_str()
            };
            let n = hanstat_reading_core::ja::morae(reading).len();
            let mut names: Vec<&str> = Vec::new();
            for &p in &data.pitch {
                let name = hanstat_reading_core::ja::Accent::of(p, n).name();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            names.join(", ")
        }
        "glossary" => format_anki_glossary(data, false),
        "glossary-first" | "main-definition" => format_anki_glossary(data, true),
        "glossary-brief" => {
            if data.unlisted {
                let brief = data
                    .typed_definition
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim();
                escape_anki_html(brief)
            } else {
                let brief = data
                    .glossaries
                    .first()
                    .map(|e| e.plain_brief.as_str())
                    .unwrap_or("");
                escape_anki_html(brief)
            }
        }
        "sentence" => {
            if !data.cloze.body.is_empty() {
                format!(
                    "{}<b>{}</b>{}",
                    escape_anki_html(&data.cloze.prefix),
                    escape_anki_html(&data.cloze.body),
                    escape_anki_html(&data.cloze.suffix)
                )
            } else {
                escape_anki_html(&data.cloze.full())
            }
        }
        "cloze-prefix" => escape_anki_html(&data.cloze.prefix),
        "cloze-body" => escape_anki_html(&data.cloze.body),
        "cloze-suffix" => escape_anki_html(&data.cloze.suffix),
        "document-title" | "book" => escape_anki_html(&data.book_title),
        "frequencies" => {
            let items: Vec<String> = data
                .freqs
                .iter()
                .filter(|b| !b.values.is_empty())
                .map(|b| {
                    let vals: Vec<&str> = b.values.iter().map(|(d, _)| d.as_str()).collect();
                    format!(
                        "<li>{}: {}</li>",
                        escape_anki_html(&b.dict_title),
                        escape_anki_html(&vals.join(", "))
                    )
                })
                .collect();
            if items.is_empty() {
                String::new()
            } else {
                format!(r#"<ul style="text-align: left;">{}</ul>"#, items.concat())
            }
        }
        "frequency-harmonic-rank" => harmonic_rank(
            data.freqs
                .iter()
                .filter_map(|b| b.values.first().map(|(_, v)| *v)),
        )
        .unwrap_or(9_999_999)
        .to_string(),
        "audio" => audio.word.clone(),
        "sentence-audio" => audio.sentence.clone(),
        "screenshot" | "popup-selection-text" => String::new(),
        other => {
            let slug = other.strip_prefix("single-frequency-")?;
            let slug_low = slug.to_lowercase();
            if let Some(entry) = data
                .freqs
                .iter()
                .find(|b| freq_marker_name(&b.dict_title) == slug_low)
            {
                let vals: Vec<&str> = entry.values.iter().map(|(d, _)| d.as_str()).collect();
                return Some(escape_anki_html(&vals.join(", ")));
            }
            // Known installed frequency list without a rank for this word (or stale/uninstalled
            // `{single-frequency-...}` marker): expand cleanly to empty so raw placeholders never
            // land on Anki cards.
            let _ = &data.installed_freq_titles;
            return Some(String::new());
        }
    })
}

/// Single-pass Yomitan template expander (matching pre-GPUI `Fill::apply` and Android `fillAnkiTemplate`):
/// unknown non-`single-frequency` markers stay literal, and values containing `{...}` are never re-expanded.
pub fn expand_template_for_card(tpl: &str, data: &AnkiCardData, audio: &AnkiCardAudio) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if !after[..j].contains('{') => {
                match resolve_anki_marker(&after[..j], data, audio) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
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
    audio: &AnkiCardAudio,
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
            vec!["hanstat".to_owned()]
        } else {
            tags
        },
        check_all_models: profile.check_all_models,
    })
}

fn store_audio_clip_to_anki(
    client: &AnkiClient,
    clip: &crate::tts_engine::CardAudioClip,
) -> Result<String, String> {
    let dir = std::env::temp_dir().join("hanstat-anki-audio");
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join(format!("{}_{}", std::process::id(), clip.media_name));
    std::fs::write(&tmp, &clip.bytes).map_err(|e| format!("Could not stage audio clip: {e}"))?;
    let res = client.store_media(&clip.media_name, &tmp);
    let _ = std::fs::remove_file(&tmp);
    res
}

pub fn check_anki_duplicates_blocking(
    cfg: &AnkiCardSettings,
    items: &[AnkiCardData],
    korean: bool,
) -> Result<Vec<String>, String> {
    if !cfg.enabled || !cfg.profile(korean).configured() || items.is_empty() {
        return Ok(Vec::new());
    }
    let profile = cfg.profile(korean);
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
            vec!["hanstat".to_owned()]
        } else {
            t
        }
    };
    let no_audio = AnkiCardAudio::default();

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
    let _ = client.call(
        "guiBrowse",
        serde_json::json!({ "query": format!("\"{word}\"") }),
    )?;
    Ok(())
}

/// Add a looked-up word to Anki via AnkiConnect using the configured card template,
/// attaching DuChinese / native chapter narration or Read Aloud TTS audio when
/// `{audio}` / `{sentence-audio}` are used in the profile's templates.
pub fn add_to_anki_blocking(
    data: &AnkiCardData,
    audio_ctx: Option<&crate::tts_engine::CardAudioContext>,
) -> Result<String, String> {
    let cfg = PopupConfig::load().anki;
    add_to_anki_with_settings(&cfg, data, audio_ctx)
}

fn add_to_anki_with_settings(
    cfg: &AnkiCardSettings,
    data: &AnkiCardData,
    audio_ctx: Option<&crate::tts_engine::CardAudioContext>,
) -> Result<String, String> {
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
    let profile = cfg.profile(data.korean);
    let (want_word, want_sentence) = profile_wants_audio(profile);
    let mut audio = AnkiCardAudio::default();
    let mut missing: Vec<String> = Vec::new();
    let mut word_no_voice = false;
    let mut sentence_no_voice = false;

    let speak_word = if !data.headword.is_empty() {
        data.headword.as_str()
    } else {
        data.book_word.as_str()
    };
    if want_word && !speak_word.trim().is_empty() {
        if let Some(ctx) = audio_ctx {
            match crate::tts_engine::resolve_card_tts_audio(ctx, speak_word, false) {
                Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                    Ok(stored) => audio.word = format!("[sound:{stored}]"),
                    Err(e) => missing.push(format!("word audio: {e}")),
                },
                Ok(None) => word_no_voice = true,
                Err(e) => missing.push(format!("word audio: {e}")),
            }
        } else {
            word_no_voice = true;
        }
    }

    let sentence_full = data.cloze.full();
    let sentence_clean = sentence_full.trim();
    if want_sentence && !sentence_clean.is_empty() {
        if let Some(ctx) = audio_ctx {
            let mut native_failed = false;
            match crate::tts_engine::resolve_card_native_sentence_audio(ctx, sentence_clean) {
                Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                    Ok(stored) => audio.sentence = format!("[sound:{stored}]"),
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
            if audio.sentence.is_empty() && !native_failed {
                match crate::tts_engine::resolve_card_tts_audio(ctx, sentence_clean, true) {
                    Ok(Some(clip)) => match store_audio_clip_to_anki(&client, &clip) {
                        Ok(stored) => audio.sentence = format!("[sound:{stored}]"),
                        Err(e) => missing.push(format!("sentence audio: {e}")),
                    },
                    Ok(None) => sentence_no_voice = true,
                    Err(e) => missing.push(format!("sentence audio: {e}")),
                }
            }
        } else {
            sentence_no_voice = true;
        }
    }

    if word_no_voice && sentence_no_voice {
        missing.push("no read-aloud voice set up".to_owned());
    } else if word_no_voice {
        missing.push("no word audio (no read-aloud voice set up)".to_owned());
    } else if sentence_no_voice {
        missing.push("no sentence audio (no read-aloud voice set up)".to_owned());
    }

    let note = build_note_from_profile(profile, &client, data, &audio)?;
    let deck = note.deck.clone();
    let _id = client.add_note(&note)?;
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
    let index = dict_import::read_index(zip)?;
    let id = dict_manage::existing(&root, &index).unwrap_or_else(dict_format::new_id);
    let tmp = dict_manage::tmp_dir(&root, &id);
    let progress = dict_import::Progress::default();
    let cancel = AtomicBool::new(false);
    let meta = match dict_import::import(zip, &tmp, &progress, &cancel) {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    if let Err(e) =
        dict_manage::swap(&root, &id).and_then(|_| dict_manage::add_to_manifest(&root, &id))
    {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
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
                if !line.folds.is_empty() {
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
    sheets: &[crate::gloss::Sheet],
    collapsed_titles: &std::collections::HashSet<String>,
    g: &Group,
    slice: &str,
    eager_parse: bool,
) -> PopupGroup {
    let book_word = g.book_word(slice);
    let written = book_word.clone();
    let headword_han = g
        .headword
        .chars()
        .filter(|&c| hanstat::chars::is_han(c))
        .count();
    // Japanese: the reading as one kana run (no tones), none when the
    // headword is already kana.
    let reading_tones = if g.reading.chars().any(hanstat_reading_core::chars::is_kana) {
        if g.reading == g.headword {
            Vec::new()
        } else {
            vec![(g.reading.clone(), 5)]
        }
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
            });
        }
    }

    PopupGroup {
        headword: g.headword.clone(),
        book_word,
        written,
        raw_reading: g.reading.clone(),
        scripts_simp,
        scripts_trad,
        unlisted: g.is_unlisted(),
        forms,
        pron: g.pron.clone(),
        pitch: g.pitch.clone(),
        trace: g.trace.iter().map(|&s| s.to_owned()).collect(),
        reading_tones,
        freqs_full,
        entries,
    }
}

/// What a Japanese group marks known: Sudachi's key for the word at the
/// pointer when the group is that word (or the unlisted entry for it), else
/// the headword's own key when Sudachi reads it as one word, else the
/// headword (一緒に).
fn ja_book_word(g: &Group, hint: Option<&JaHint>) -> String {
    if let Some(h) = hint {
        let same = if g.is_unlisted() {
            h.plain && !h.inner && g.matched == h.len
        } else {
            h.fits(g)
        };
        if same {
            return h.key.clone();
        }
    }
    hanstat::japanese::word_key(&g.headword).unwrap_or_else(|| g.headword.clone())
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

/// Word occurrence counts across a book or the entire Library (drop-in mirror of `src/reader/word_info.rs`).
#[derive(Clone, Debug, Default)]
pub struct WordCounts {
    /// Folded Simplified word -> (total occurrences, number of books it appears in).
    words: std::collections::HashMap<String, (u32, u32)>,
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

    pub fn add(&mut self, words: &[(String, u32)]) {
        let mut seen = std::collections::HashSet::new();
        for (w, n) in words {
            let key = hanstat::script::fold_t2s(w);
            let e = self.words.entry(key.clone()).or_default();
            e.0 = e.0.saturating_add(*n);
            if seen.insert(key) {
                e.1 += 1;
            }
        }
    }

    pub fn get(&self, word: &str) -> Option<(u32, u32)> {
        self.words
            .get(&hanstat::script::fold_t2s(word))
            .copied()
            .filter(|c| c.0 > 0)
    }
}

/// Format `"12× in this book · 340× in 25 books"` (or whichever half is known).
pub fn counts_line(book: Option<u32>, library: Option<(u32, u32)>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = book {
        parts.push(format!(
            "{}× in this book",
            crate::store::fmt_int(u64::from(n))
        ));
    }
    if let Some((n, b)) = library {
        parts.push(format!(
            "{}× in {} {}",
            crate::store::fmt_int(u64::from(n)),
            crate::store::fmt_int(u64::from(b)),
            if b == 1 { "book" } else { "books" }
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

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
            t.on_modifier_state(true, true, false, (0, 0, 0)),
            LookupKeyAction::TriggerLookup
        );
        // Release Shift after popup opened -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(false, true, true, (1, 1, 0)),
            LookupKeyAction::None
        );
        // Press & release Shift again without changing word -> dismisses popup.
        assert_eq!(
            t.on_modifier_state(true, true, true, (1, 1, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (1, 1, 0)),
            LookupKeyAction::DismissPopup
        );

        // Press Shift over a new word (rev changes before release) -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(true, true, true, (2, 2, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 0)),
            LookupKeyAction::None
        );

        // Press Shift + another key -> keeps popup open.
        assert_eq!(
            t.on_modifier_state(true, true, true, (3, 3, 0)),
            LookupKeyAction::TriggerLookup
        );
        t.on_other_input();
        assert_eq!(
            t.on_modifier_state(false, true, true, (3, 3, 0)),
            LookupKeyAction::None
        );

        // Disabled setting -> tapping Shift again never dismisses.
        assert_eq!(
            t.on_modifier_state(true, false, true, (3, 3, 0)),
            LookupKeyAction::TriggerLookup
        );
        assert_eq!(
            t.on_modifier_state(false, false, true, (3, 3, 0)),
            LookupKeyAction::None
        );
    }

    #[test]
    fn popup_config_dismiss_on_lookup_key_defaults_true() {
        let cfg: PopupConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.dismiss_on_lookup_key);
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
        let mut cfg = PopupConfig::default();
        let destinations = [(false, "Study::中文::课本"), (true, "Study::한국어")];
        for (korean, deck) in destinations {
            let profile = cfg.anki.profile_mut(korean);
            profile.deck = deck.into();
            profile.model = "Basic".into();
            profile.fields = vec![("Front".into(), "{expression}".into())];
        }
        let saved = serde_json::to_vec(&cfg).unwrap();
        let restored: PopupConfig = serde_json::from_slice(&saved).unwrap();
        let client = AnkiClient::new("http://127.0.0.1:0", None);
        for (korean, deck) in destinations {
            let data = AnkiCardData {
                korean,
                headword: "test".into(),
                ..Default::default()
            };
            let profile = restored.anki.profile(data.korean);
            assert!(profile.configured());
            let note = build_note_from_profile(profile, &client, &data, &AnkiCardAudio::default())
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
        let c = extract_surrounding_cloze(para, Some(second_chi), "吃", false);
        assert_eq!(c.prefix, "他也爱");
        assert_eq!(c.body, "吃");
        assert_eq!(c.suffix, "辣！");
        assert_eq!(c.full(), "他也爱吃辣！");
        let r = c.sentence_byte_range.unwrap();
        assert_eq!(&para[r], "他也爱吃辣！");

        // Closing quote stays attached to its sentence and doesn't leak into the next.
        let quoted = "他说：“很好吃。”我也觉得好吃。";
        let second_hao = quoted.rfind("好吃").unwrap();
        let c2 = extract_surrounding_cloze(quoted, Some(second_hao), "好吃", false);
        assert_eq!(c2.full(), "我也觉得好吃。");

        // Korean Western periods split sentences cleanly.
        let ko = "밥을 먹었어요. 정말 맛있었어요.";
        let pos = ko.find("먹었어요").unwrap();
        let c3 = extract_surrounding_cloze(ko, Some(pos), "먹었어요", true);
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
            pron: vec!["fa˥ ɕjɛn˥˩".into()],
            pitch: Vec::new(),
            unlisted: false,
            korean: false,
            scripts_simp: Some("发现".into()),
            scripts_trad: Some("發現".into()),
            typed_reading: String::new(),
            typed_definition: String::new(),
            glossaries: vec![
                AnkiGlossEntry {
                    dict_title: "CC-CEDICT".into(),
                    raw_glossaries: vec![r#"["to find; to discover", "to notice"]"#.into()],
                    gloss_tags: vec!["v".into()],
                    plain_brief: "to find".into(),
                },
                AnkiGlossEntry {
                    dict_title: "Dict2".into(),
                    raw_glossaries: vec![r#"["uncover <secret>"]"#.into()],
                    gloss_tags: vec![String::new()],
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
            installed_freq_titles: vec!["Danmei Rank".into(), "Web Novels".into(), "Unused".into()],
            cloze: AnkiSentenceCloze {
                prefix: "我<".into(),
                body: "發現".into(),
                suffix: ">了{reading}。".into(),
                sentence_byte_range: None,
            },
            book_title: "Book & <Title>".into(),
        };
        let audio = AnkiCardAudio {
            word: "[sound:hanstat_word.mp3]".into(),
            sentence: "[sound:hanstat_du_sent.opus]".into(),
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
        assert_eq!(expand_template_for_card("{screenshot}", &data, &audio), "");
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
        assert!(main_def.contains("CC-CEDICT"));
        assert!(!main_def.contains("Dict2"));
        assert!(all_def.contains("CC-CEDICT"));
        assert!(all_def.contains("Dict2"));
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
            korean: true,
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
        let audio = AnkiCardAudio::default();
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
            });
        }
        dict_format::Manifest {
            dicts: entries,
            last_auto_check: 0,
            default_installed: true,
            ko_default_installed: false,
            ja_default_installed: false,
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

        let (_, groups) =
            lookup_slice_locked(&mut inner, "先生が来た", 0, Some(Lang::Ja), None).unwrap();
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
        let card = AnkiCardData::from_group(
            g,
            false,
            String::new(),
            String::new(),
            Vec::new(),
            AnkiSentenceCloze::default(),
            String::new(),
        );
        assert_eq!(card.glossaries.len(), 1);

        let (_, groups) = lookup_slice_locked(&mut inner, "鬱だ", 0, Some(Lang::Ja), None).unwrap();
        assert!(groups[0].unlisted);
        assert_eq!(groups[0].entries.len(), 1);
        assert!(
            groups[0].entries[0]
                .lines
                .iter()
                .any(|l| l.spans.iter().any(|s| s.text.contains("gloom")))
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
        let (_, groups) =
            lookup_slice_locked(&mut inner, &para[at..], 0, Some(Lang::Ja), Some(&hint)).unwrap();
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
        let (_, groups) =
            lookup_slice_locked(&mut inner, &para[at..], 0, Some(Lang::Ja), Some(&hint)).unwrap();
        assert!(groups[0].unlisted);
        assert_eq!(groups[0].book_word, "鉛筆");
        assert_eq!(groups[0].written, "鉛筆");
    }
}

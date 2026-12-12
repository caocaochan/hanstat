//! Real Yomitan dictionary lookup bridge for the GPUI Reader.
//!
//! Uses `hanstat::dict::lookup::Engine` directly on the user's imported
//! dictionaries in `hanstat::dict::root()`, parses structured-content / plain
//! Yomitan JSON glossaries into clean entries, and tones Pinyin syllables with
//! `hanstat_reading_core::pinyin::tones`.

use gpui::{Bounds, Pixels};
use hanstat::anki_connect::{Client as AnkiClient, DEFAULT_URL, Note};
use hanstat::dict::lookup::{Engine, Group};
use hanstat::dict::{format as dict_format, import as dict_import, manage as dict_manage, split};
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
    pub show_freq: bool,
    pub tone_colors: bool,
    pub tone_colors_word: bool,
    pub custom_tone_colors: Option<[[u8; 3]; 4]>,
    pub show_lookups: bool,
    pub show_counts: bool,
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
            show_freq: true,
            tone_colors: true,
            tone_colors_word: false,
            custom_tone_colors: None,
            show_lookups: true,
            show_counts: true,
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
/// One parsed dictionary section inside a lookup group.
#[derive(Clone, Debug)]
pub struct DictEntry {
    pub dict_idx: usize,
    pub dict_title: String,
    pub collapsed: bool,
    pub definitions: Vec<String>,
    /// Raw glossary JSON strings kept for collapsed dictionaries so we skip
    /// structured-content parsing until the user actually expands the entry.
    pub raw_glossaries: Vec<String>,
    pub lines_loaded: bool,
    /// Structured, CSS-styled lines parsed by `crate::gloss` (lists, pills, colors, `<details>`).
    pub lines: Vec<crate::gloss::GlossLine>,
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

/// One rendered headword group inside the Yomitan popup.
#[derive(Clone, Debug)]
pub struct PopupGroup {
    pub headword: String,
    pub book_word: String,
    /// True when no installed dictionary contains this word (allows custom reading/definition).
    pub unlisted: bool,
    /// Combined Traditional / Simplified / variant forms lifted from all dictionaries, shown at top.
    pub forms: Vec<String>,
    /// Korean standard pronunciations from pronunciation dictionaries.
    pub pron: Vec<String>,
    /// Korean deinflection trace (e.g. `-아/어요`, `-았/었-`).
    pub trace: Vec<String>,
    pub reading_tones: Vec<(String, u8)>,
    pub freq_badges: Vec<(String, String)>,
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
    Some(lookup_slice_locked(&mut guard, slice, book_word_chars))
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
    lookup_slice_locked(&mut guard, slice, book_word_chars)
}

fn lookup_slice_locked(
    guard: &mut DictEngineInner,
    slice: &str,
    book_word_chars: usize,
) -> CachedLookup {
    let first = slice.chars().next()?;
    let mut res = guard.engine.lookup_limit(slice, 5, true);
    // Also check separable verbs & doubled forms (e.g. 说了梦话 → 说梦话, 高高兴兴 → 高兴)
    if guard.dict_count > 0 && !first.is_ascii() && !hanstat::korean::is_syllable(first) {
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
    if book_word_chars > 0 && !res.groups.iter().any(|g| g.matched == book_word_chars) {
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
            let groups = std::sync::Arc::new(vec![PopupGroup {
                headword: word.clone(),
                book_word: word,
                unlisted: true,
                forms: Vec::new(),
                pron: Vec::new(),
                trace: Vec::new(),
                reading_tones: Vec::new(),
                freq_badges: Vec::new(),
                entries: Vec::new(),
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

    let groups = std::sync::Arc::new(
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
                    slice,
                    gi < 3,
                )
            })
            .collect(),
    );
    Some((rel_ranges, groups))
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
        "The word in Simplified characters (converted via OpenCC if needed)",
    ),
    (
        "{expression-traditional}",
        "The word in Traditional characters (converted via OpenCC if needed)",
    ),
    ("{reading}", "Pinyin for Chinese, IPA / reading for Korean"),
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
    ("{frequencies}", "The frequency lists' ranks"),
    (
        "{frequency-harmonic-rank}",
        "Combined harmonic mean frequency rank for sorting",
    ),
    ("{audio}", "Word audio clip (when available)"),
    ("{sentence-audio}", "Sentence audio clip (when available)"),
    ("{screenshot}", "Empty placeholder (Yomitan compatibility)"),
    (
        "{popup-selection-text}",
        "Selected popup text (Yomitan compatibility)",
    ),
];

/// Guess Yomitan / Lapis default template for a note type field name.
pub fn default_anki_field_template(field: &str, first: bool) -> &'static str {
    let exact: &[(&str, &str)] = &[
        ("Expression", "{expression}"),
        ("ExpressionReading", "{reading}"),
        ("ExpressionAudio", "{audio}"),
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
    if low.contains("word") || low.contains("expr") || low.contains("vocab") || low == "front" {
        "{expression}"
    } else if low.contains("read") || low.contains("pinyin") {
        "{reading}"
    } else if low.contains("sent") {
        "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
    } else if low.contains("mean") || low.contains("gloss") || low.contains("def") || low == "back"
    {
        "{glossary}"
    } else if first {
        "{expression}"
    } else {
        ""
    }
}

/// Extract the sentence containing `word` from `paragraph` (bounded by CJK/Latin sentence
/// punctuation), or a centered window around `word` if no punctuation is present.
pub fn extract_surrounding_sentence(paragraph: &str, word: &str) -> String {
    let para = paragraph.trim();
    if para.is_empty() {
        return String::new();
    }
    let Some(pos) = (!word.is_empty()).then(|| para.find(word)).flatten() else {
        return para.chars().take(120).collect();
    };
    let is_sep = |c: char| matches!(c, '。' | '！' | '？' | '!' | '?' | '\n' | '\r');
    let start = para[..pos]
        .char_indices()
        .rev()
        .find(|(_, c)| is_sep(*c))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let after_word = pos + word.len();
    let end = para[after_word..]
        .char_indices()
        .find(|(_, c)| is_sep(*c))
        .map(|(i, c)| after_word + i + c.len_utf8())
        .unwrap_or(para.len());
    let sent = para[start..end].trim();
    if sent.chars().count() <= 240 {
        return sent.to_owned();
    }
    // Very long unpunctuated passage: take a ~120-char window centered around `word`.
    let before_chars: Vec<(usize, char)> = para[..pos].char_indices().collect();
    let win_start = before_chars
        .len()
        .checked_sub(45)
        .and_then(|i| before_chars.get(i).map(|(b, _)| *b))
        .unwrap_or(0);
    let win_end = para[after_word..]
        .char_indices()
        .nth(75)
        .map(|(i, _)| after_word + i)
        .unwrap_or(para.len());
    para[win_start..win_end].trim().to_owned()
}

fn parse_freq_rank(display: &str) -> Option<f64> {
    let mut digits = String::new();
    let mut started = false;
    for c in display.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            started = true;
        } else if started && c == ',' {
            continue;
        } else if started {
            break;
        }
    }
    digits
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .map(|n| n as f64)
}

#[allow(clippy::too_many_arguments)]
fn expand_template(
    tpl: &str,
    word: &str,
    reading: &str,
    gloss: &str,
    first_gloss: &str,
    freqs: &[(String, String)],
    sentence: &str,
    book_title: &str,
) -> String {
    let simp = hanstat::script::fold_t2s(word);
    let trad = hanstat::script::fold_s2t(word);
    let primary = if first_gloss.is_empty() {
        gloss
    } else {
        first_gloss
    };
    let brief = primary.split(';').next().unwrap_or(primary).trim();
    let (cloze_prefix, cloze_body, cloze_suffix) = if let Some(pos) = sentence.find(word) {
        (&sentence[..pos], word, &sentence[pos + word.len()..])
    } else {
        (sentence, word, "")
    };
    let bold_sentence = if !sentence.is_empty() && !word.is_empty() {
        format!("{cloze_prefix}<b>{cloze_body}</b>{cloze_suffix}")
    } else {
        sentence.to_owned()
    };
    let freqs_str: String = freqs
        .iter()
        .map(|(d, v)| format!("{d}: {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    let ranks: Vec<f64> = freqs
        .iter()
        .filter_map(|(_, v)| parse_freq_rank(v))
        .collect();
    let harmonic_rank = if ranks.is_empty() {
        "9999999".to_owned()
    } else {
        let sum_inv: f64 = ranks.iter().map(|r| 1.0 / r).sum();
        if sum_inv > 0.0 {
            ((ranks.len() as f64) / sum_inv).round().max(1.0) as u64
        } else {
            9_999_999
        }
        .to_string()
    };
    let mut out = tpl
        .replace("{expression}", word)
        .replace("{expression-simplified}", &simp)
        .replace("{expression-traditional}", &trad)
        .replace("{reading}", reading)
        .replace("{main-definition}", primary)
        .replace("{glossary}", gloss)
        .replace("{glossary-first}", primary)
        .replace("{glossary-brief}", brief)
        .replace("{sentence}", &bold_sentence)
        .replace("{document-title}", book_title)
        .replace("{book}", book_title)
        .replace("{cloze-prefix}", cloze_prefix)
        .replace("{cloze-body}", cloze_body)
        .replace("{cloze-suffix}", cloze_suffix)
        .replace("{frequencies}", &freqs_str)
        .replace("{frequency-harmonic-rank}", &harmonic_rank)
        .replace("{audio}", "")
        .replace("{sentence-audio}", "")
        .replace("{screenshot}", "")
        .replace("{popup-selection-text}", "");
    for (title, val) in freqs {
        let slug = freq_marker_name(title);
        if !slug.is_empty() {
            let marker = format!("{{single-frequency-{slug}}}");
            out = out.replace(&marker, val);
        }
    }
    // Strip any unmatched `{single-frequency-...}` markers so raw placeholders never land on cards.
    while let Some(s) = out.find("{single-frequency-") {
        if let Some(rel_e) = out[s..].find('}') {
            out.replace_range(s..=s + rel_e, "");
        } else {
            break;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn build_note_from_profile(
    profile: &AnkiCardProfile,
    client: &AnkiClient,
    word: &str,
    reading: &str,
    gloss: &str,
    first_gloss: &str,
    freqs: &[(String, String)],
    sentence: &str,
    book_title: &str,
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
                .map(|(fname, tpl)| {
                    (
                        fname.clone(),
                        expand_template(
                            tpl,
                            word,
                            reading,
                            gloss,
                            first_gloss,
                            freqs,
                            sentence,
                            book_title,
                        ),
                    )
                })
                .collect()
        } else {
            let field_names = client.model_field_names(&model)?;
            if field_names.is_empty() {
                return Err(format!("Note type “{model}” has no fields"));
            }
            let front = if reading.is_empty() {
                word.to_owned()
            } else {
                format!("{word}<br><small>{reading}</small>")
            };
            let back = if sentence.is_empty() {
                gloss.to_owned()
            } else {
                format!("{gloss}<br><br><small>{sentence} — {book_title}</small>")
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

pub fn check_anki_duplicates_blocking(
    cfg: &AnkiCardSettings,
    items: &[(String, String)],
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

    let mut notes = Vec::with_capacity(items.len());
    for (w, reading) in items {
        let fields = if has_custom_fields {
            profile
                .fields
                .iter()
                .map(|(fname, tpl)| {
                    (
                        fname.clone(),
                        expand_template(tpl, w, reading, "", "", &[], "", ""),
                    )
                })
                .collect()
        } else {
            let front = if reading.is_empty() {
                w.clone()
            } else {
                format!("{w}<br><small>{reading}</small>")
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
            w.clone(),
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

/// Add a looked-up word to Anki via AnkiConnect using the configured card template.
#[allow(clippy::too_many_arguments)]
pub fn add_to_anki_blocking(
    word: &str,
    reading: &str,
    gloss: &str,
    first_gloss: &str,
    freqs: &[(String, String)],
    sentence: &str,
    book_title: &str,
    korean: bool,
) -> Result<String, String> {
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
    let profile = cfg.profile(korean);
    let note = build_note_from_profile(
        profile,
        &client,
        word,
        reading,
        gloss,
        first_gloss,
        freqs,
        sentence,
        book_title,
    )?;
    let deck = note.deck.clone();
    let _id = client.add_note(&note)?;
    Ok(format!("Added “{word}” to Anki deck “{deck}”"))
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
    let headword_han = g
        .headword
        .chars()
        .filter(|&c| hanstat::chars::is_han(c))
        .count();
    let reading_tones = split_reading_with_tones(&g.reading, headword_han);

    let mut freq_badges = Vec::new();
    for fb in &g.freqs {
        let title = engine
            .dicts
            .get(fb.dict)
            .map(|d| d.title.clone())
            .unwrap_or_default();
        if let Some(first) = fb.values.first() {
            let val = if !first.display.is_empty() {
                first.display.clone()
            } else {
                first.value.to_string()
            };
            freq_badges.push((title, val));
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
        let raw_glossaries: Vec<String> = part
            .glossaries
            .iter()
            .filter_map(|gl| gl.json.as_ref().ok().cloned())
            .collect();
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
                lines_loaded: false,
                lines: Vec::new(),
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
                raw_glossaries: if all_lines.len() == POPUP_LINE_LIMIT {
                    raw_glossaries
                } else {
                    Vec::new()
                },
                lines_loaded: true,
                lines: all_lines,
            });
        }
    }

    PopupGroup {
        headword: g.headword.clone(),
        book_word,
        unlisted: g.is_unlisted(),
        forms,
        pron: g.pron.clone(),
        trace: g.trace.iter().map(|&s| s.to_owned()).collect(),
        reading_tones,
        freq_badges,
        entries,
    }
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
}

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
        if let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(cfg) = serde_json::from_str::<Self>(&raw)
        {
            return cfg;
        }
        Self::default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, json);
        }
    }
}

/// One parsed dictionary section inside a lookup group.
#[derive(Clone, Debug)]
pub struct DictEntry {
    pub dict_title: String,
    pub collapsed: bool,
    pub definitions: Vec<String>,
    /// Structured, CSS-styled lines parsed by `crate::gloss` (lists, pills, colors, `<details>`).
    pub lines: Vec<crate::gloss::GlossLine>,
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
    /// UTF-8 byte offset within the rendered paragraph string where the word begins.
    pub byte_start: usize,
    /// Highlighted UTF-8 byte ranges within the rendered paragraph string (usually 1 range, or 2 for separable verbs).
    pub highlight_byte_ranges: Vec<Range<usize>>,
    /// Exact window-space bounding box of the highlighted word (for anchoring above/below).
    pub word_bounds: Bounds<Pixels>,
    pub groups: Vec<PopupGroup>,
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
}

type CachedLookup = Option<(Vec<Range<usize>>, Vec<PopupGroup>)>;

pub struct DictPopupEngine {
    engine: Engine,
    sheets: Vec<crate::gloss::Sheet>,
    collapsed_titles: std::collections::HashSet<String>,
    lookup_cache: std::collections::HashMap<(String, usize), CachedLookup>,
    pub config: PopupConfig,
    pub modifier: LookupModifier,
    pub dict_count: usize,
}

fn load_collapsed_titles() -> std::collections::HashSet<String> {
    let root = hanstat::dict::root();
    dict_manage::list(&root)
        .into_iter()
        .filter(|(entry, _)| entry.collapsed)
        .filter_map(|(_, meta)| meta.map(|m| m.title))
        .collect()
}

impl DictPopupEngine {
    pub fn load() -> Self {
        let root = hanstat::dict::root();
        let config = PopupConfig::load();
        let (engine, _errs) = Engine::load(&root, config.freq_sort.as_deref());
        let sheets: Vec<crate::gloss::Sheet> = engine
            .dicts
            .iter()
            .map(|d| crate::gloss::Sheet::parse(&d.styles))
            .collect();
        let dict_count = engine.dicts.len();
        let collapsed_titles = load_collapsed_titles();
        let modifier = config.lookup_key;
        Self {
            engine,
            sheets,
            collapsed_titles,
            lookup_cache: std::collections::HashMap::with_capacity(256),
            config,
            modifier,
            dict_count,
        }
    }

    pub fn freq_dicts(&self) -> Vec<(String, String)> {
        self.engine
            .dicts
            .iter()
            .filter(|d| d.has_freq)
            .map(|d| (d.id.clone(), d.title.clone()))
            .collect()
    }

    pub fn save_config(&mut self) {
        self.modifier = self.config.lookup_key;
        self.config.save();
    }

    pub fn installed_dict_titles(&self) -> Vec<String> {
        self.engine.dicts.iter().map(|d| d.title.clone()).collect()
    }

    /// All Yomitan markers including `{single-frequency-NAME}` for every installed frequency list.
    pub fn all_anki_markers(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = ANKI_MARKERS
            .iter()
            .map(|&(m, d)| (m.to_owned(), d.to_owned()))
            .collect();
        let root = hanstat::dict::root();
        for (entry, meta) in dict_manage::list(&root) {
            if entry.enabled
                && let Some(m) = meta
                && m.freqs > 0
            {
                let slug = freq_marker_name(&m.title);
                if !slug.is_empty() {
                    out.push((
                        format!("{{single-frequency-{slug}}}"),
                        format!("Rank from frequency list “{}”", m.title),
                    ));
                }
            }
        }
        out
    }

    /// Full metadata for every installed dictionary (enabled + disabled, in manifest order).
    pub fn list_dicts_meta(&self) -> Vec<DictMetaRow> {
        let root = hanstat::dict::root();
        dict_manage::list(&root)
            .into_iter()
            .map(|(entry, meta)| match meta {
                Some(m) => {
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
                    DictMetaRow {
                        id: entry.id,
                        title: m.title.clone(),
                        enabled: entry.enabled,
                        collapsed: entry.collapsed,
                        count: m.terms.max(m.freqs) as usize,
                        kind,
                        rev: m.revision.clone(),
                        is_korean: m.is_korean(),
                        description: (!tip_parts.is_empty()).then(|| tip_parts.join("\n")),
                    }
                }
                None => DictMetaRow {
                    id: entry.id.clone(),
                    title: entry.id,
                    enabled: entry.enabled,
                    collapsed: entry.collapsed,
                    count: 0,
                    kind: "Terms",
                    rev: String::new(),
                    is_korean: false,
                    description: None,
                },
            })
            .collect()
    }

    pub fn toggle_dict_enabled(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        dict_manage::edit_manifest(&root, |m| {
            if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                d.enabled = !d.enabled;
            }
        })?;
        self.reload();
        Ok(())
    }

    pub fn toggle_dict_collapsed(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        dict_manage::edit_manifest(&root, |m| {
            if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                d.collapsed = !d.collapsed;
            }
        })?;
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
        Ok(())
    }

    pub fn delete_dict(&mut self, id: &str) -> Result<(), String> {
        let root = hanstat::dict::root();
        // Drop active memory maps before deleting the folder
        self.engine = Engine::load(&root.join(".empty-drop"), None).0;
        let res = dict_manage::delete(&root, id);
        self.reload();
        res
    }

    pub fn reload(&mut self) {
        let root = hanstat::dict::root();
        let (engine, _) = Engine::load(&root, self.config.freq_sort.as_deref());
        self.sheets = engine
            .dicts
            .iter()
            .map(|d| crate::gloss::Sheet::parse(&d.styles))
            .collect();
        self.dict_count = engine.dicts.len();
        self.engine = engine;
        self.collapsed_titles = load_collapsed_titles();
        self.lookup_cache.clear();
    }

    /// Standalone word lookup (for nested definition lookups and Book Analysis).
    pub fn lookup_word_standalone(&mut self, word: &str) -> Vec<PopupGroup> {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let res = self.engine.lookup(trimmed);
        res.groups
            .iter()
            .take(5)
            .map(|g| {
                build_popup_group(
                    &self.engine,
                    &self.sheets,
                    &self.collapsed_titles,
                    g,
                    trimmed,
                )
            })
            .collect()
    }

    /// Look up the text starting at `byte_start` inside `rendered_para`.
    /// `book_word_chars`: character length of the segmented word starting here (0 if none/child lookup).
    /// Returns `(matched_byte_ranges, popup_groups)` if a word was matched or unlisted.
    pub fn lookup_in_paragraph(
        &mut self,
        rendered_para: &str,
        byte_start: usize,
        book_word_chars: usize,
    ) -> Option<(Vec<Range<usize>>, Vec<PopupGroup>)> {
        let slice = rendered_para.get(byte_start..)?;
        let first = slice.chars().next()?;
        // Skip whitespace and punctuation
        if first.is_whitespace() || is_non_word_punct(first) {
            return None;
        }

        // Fast O(1) cache keyed by (lookup prefix up to 16 chars, segmented book word len)
        // so sweeping back and forth across words never re-runs decompression or JSON parsing.
        let cache_key = (slice.chars().take(16).collect::<String>(), book_word_chars);
        if let Some(cached) = self.lookup_cache.get(&cache_key) {
            return cached.as_ref().map(|(rel_ranges, groups)| {
                let shifted = rel_ranges
                    .iter()
                    .map(|r| (r.start + byte_start)..(r.end + byte_start))
                    .collect();
                (shifted, groups.clone())
            });
        }

        let mut res = self.engine.lookup(slice);
        // Also check separable verbs & doubled forms (e.g. 说了梦话 → 说梦话, 高高兴兴 → 高兴)
        if self.dict_count > 0 && !first.is_ascii() && !hanstat::korean::is_syllable(first) {
            let chars: Vec<char> = slice.chars().take(split::SCAN).collect();
            if split::may_start(&chars) {
                let ends: Vec<usize> = (1..=chars.len()).collect();
                let mut split_groups = Vec::new();
                for f in split::find(&chars, &ends) {
                    let word_len = f.word.chars().count();
                    let cand = self.engine.lookup(&f.word);
                    for g in &cand.groups {
                        if g.matched == word_len {
                            let mut sg = g.clone();
                            sg.matched = f.span;
                            sg.gap = f.gap;
                            sg.picked = None;
                            split_groups.push(sg);
                        }
                    }
                }
                if let Some(d) = split::doubled(&chars, &ends) {
                    let cand = self.engine.lookup(&d.word);
                    for g in &cand.groups {
                        if g.matched == 2 {
                            let mut sg = g.clone();
                            sg.matched = split::DOUBLED;
                            sg.gap = 0;
                            sg.picked = Some(d.picked);
                            split_groups.push(sg);
                        }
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

        // If the book's segmented word at this position is not in any dictionary whole,
        // insert an unlisted group (just like `Engine::lookup_unlisted`) so the user can
        // mark it known, force it as a name, or enter a custom reading/definition for Anki.
        if book_word_chars > 0
            && !res.groups.iter().any(|g| g.matched == book_word_chars)
            && let Some(unlisted_res) = self.engine.lookup_unlisted(slice, book_word_chars)
        {
            res = unlisted_res;
        }

        if res.groups.is_empty() {
            // Even when no dictionaries matched (or none are installed), still offer an
            // unlisted entry for CJK/Hangul characters so custom definitions & Anki work.
            if hanstat::chars::is_han(first) || hanstat::korean::is_syllable(first) {
                let len_chars = book_word_chars.max(1);
                let len_bytes = slice
                    .char_indices()
                    .nth(len_chars)
                    .map(|(i, _)| i)
                    .unwrap_or(slice.len());
                let word = slice[..len_bytes].to_owned();
                let rel_ranges: Vec<Range<usize>> = std::iter::once(0..len_bytes).collect();
                let groups = vec![PopupGroup {
                    headword: word.clone(),
                    book_word: word,
                    unlisted: true,
                    forms: Vec::new(),
                    pron: Vec::new(),
                    trace: Vec::new(),
                    reading_tones: Vec::new(),
                    freq_badges: Vec::new(),
                    entries: Vec::new(),
                }];
                if self.lookup_cache.len() >= 256 {
                    self.lookup_cache.clear();
                }
                self.lookup_cache
                    .insert(cache_key, Some((rel_ranges.clone(), groups.clone())));
                let shifted = rel_ranges
                    .into_iter()
                    .map(|r| (r.start + byte_start)..(r.end + byte_start))
                    .collect();
                return Some((shifted, groups));
            }
            if self.lookup_cache.len() >= 256 {
                self.lookup_cache.clear();
            }
            self.lookup_cache.insert(cache_key, None);
            return None;
        }

        let primary = &res.groups[0];
        let char_spans = primary.spans();
        let rel_ranges = char_spans_to_byte_ranges(slice, 0, &char_spans);
        if rel_ranges.is_empty() {
            if self.lookup_cache.len() >= 256 {
                self.lookup_cache.clear();
            }
            self.lookup_cache.insert(cache_key, None);
            return None;
        }

        let groups: Vec<PopupGroup> = res
            .groups
            .iter()
            .take(5)
            .map(|g| {
                build_popup_group(&self.engine, &self.sheets, &self.collapsed_titles, g, slice)
            })
            .collect();

        if self.lookup_cache.len() >= 256 {
            self.lookup_cache.clear();
        }
        self.lookup_cache
            .insert(cache_key, Some((rel_ranges.clone(), groups.clone())));

        let byte_ranges = rel_ranges
            .into_iter()
            .map(|r| (r.start + byte_start)..(r.end + byte_start))
            .collect();
        Some((byte_ranges, groups))
    }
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
    let decks = client.deck_names()?;
    let models = client.model_names()?;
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

fn expand_template(
    tpl: &str,
    word: &str,
    reading: &str,
    gloss: &str,
    sentence: &str,
    book_title: &str,
) -> String {
    let simp = hanstat::script::fold_t2s(word);
    let trad = hanstat::script::fold_s2t(word);
    let brief = gloss.split(';').next().unwrap_or(gloss).trim();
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
    tpl.replace("{expression}", word)
        .replace("{expression-simplified}", &simp)
        .replace("{expression-traditional}", &trad)
        .replace("{reading}", reading)
        .replace("{main-definition}", gloss)
        .replace("{glossary}", gloss)
        .replace("{glossary-first}", gloss)
        .replace("{glossary-brief}", brief)
        .replace("{sentence}", &bold_sentence)
        .replace("{document-title}", book_title)
        .replace("{book}", book_title)
        .replace("{cloze-prefix}", cloze_prefix)
        .replace("{cloze-body}", cloze_body)
        .replace("{cloze-suffix}", cloze_suffix)
        .replace("{frequencies}", "")
        .replace("{frequency-harmonic-rank}", "9999999")
        .replace("{audio}", "")
        .replace("{sentence-audio}", "")
        .replace("{screenshot}", "")
        .replace("{popup-selection-text}", "")
}

fn build_note_from_profile(
    profile: &AnkiCardProfile,
    client: &AnkiClient,
    word: &str,
    reading: &str,
    gloss: &str,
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
                        expand_template(tpl, word, reading, gloss, sentence, book_title),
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
    words: &[String],
    korean: bool,
) -> Vec<String> {
    if !cfg.enabled || words.is_empty() {
        return Vec::new();
    }
    let profile = cfg.profile(korean);
    if profile.deck.trim().is_empty() || profile.model.trim().is_empty() {
        return Vec::new();
    }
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
    let mut notes = Vec::with_capacity(words.len());
    for w in words {
        if let Ok(n) = build_note_from_profile(profile, &client, w, "", "", "", "") {
            notes.push((w.clone(), n));
        }
    }
    let just_notes: Vec<Note> = notes.iter().map(|(_, n)| n.clone()).collect();
    let Ok(res) = client.can_add(&just_notes) else {
        return Vec::new();
    };
    notes
        .into_iter()
        .zip(res)
        .filter_map(|((w, _), st)| {
            matches!(st, hanstat::anki_connect::CanAdd::Duplicate).then_some(w)
        })
        .collect()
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
pub fn add_to_anki_blocking(
    word: &str,
    reading: &str,
    gloss: &str,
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
    let note =
        build_note_from_profile(profile, &client, word, reading, gloss, sentence, book_title)?;
    let deck = note.deck.clone();
    let _id = client.add_note(&note)?;
    Ok(format!("Added “{word}” to Anki deck “{deck}”"))
}

/// Test AnkiConnect connectivity and return version + deck list (run off the UI thread).
pub fn test_anki_connect_blocking() -> Result<(u64, Vec<String>), String> {
    let client = AnkiClient::new(DEFAULT_URL, None);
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

fn build_popup_group(
    engine: &Engine,
    sheets: &[crate::gloss::Sheet],
    collapsed_titles: &std::collections::HashSet<String>,
    g: &Group,
    slice: &str,
) -> PopupGroup {
    let book_word = g.book_word(slice);
    let reading_tones = split_reading_with_tones(&g.reading, g.headword.chars().count());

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

    // Collect Traditional / Simplified / variant forms from the engine + any remaining
    // dictionary form headers (`【繁・简】` or `simp`/`trad` pills), deduplicated and
    // excluding the headword itself (matching Android `ReaderLookupSheet` & desktop `popup.rs`).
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
        let sheet = sheets.get(part.dict);
        let mut all_lines: Vec<crate::gloss::GlossLine> = Vec::new();
        let mut plain_defs: Vec<String> = Vec::new();
        let multi_gloss = part.glossaries.len() > 1;
        let mut fold_offset: u32 = 0;

        for gloss in &part.glossaries {
            let Ok(json_str) = &gloss.json else {
                continue;
            };
            let mut gl = crate::gloss::gloss_lines(json_str.as_bytes(), sheet);
            for f in crate::gloss::take_forms(&mut gl) {
                let t = f.trim().trim_start_matches('*').trim();
                if !t.is_empty() && t != g.headword && forms_seen.insert(t.to_owned()) {
                    forms.push(t.to_owned());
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
            // If this part has multiple glossary blocks (e.g. multiple CC-CEDICT senses),
            // make sure each distinct un-indented block gets a bullet marker when needed.
            if multi_gloss && gl.len() == 1 && gl[0].depth == 0 && gl[0].marker.is_empty() {
                gl[0].depth = 1;
                gl[0].marker = "•".to_owned();
            }
            // Offset fold IDs across multiple glossaries in the same dictionary entry so
            // expanding a <details> in glossary #2 doesn't collide with glossary #1.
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

            // Collect clean plain text (visible lines only) for Anki cards & Book Analysis.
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

        if !all_lines.is_empty() {
            if all_lines.len() > 140 {
                all_lines.truncate(140);
            }
            let collapsed = collapsed_titles.contains(&dict_title);
            entries.push(DictEntry {
                dict_title,
                collapsed,
                definitions: plain_defs,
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
    let mut char_byte_starts: Vec<usize> = slice.char_indices().map(|(i, _)| i).collect();
    char_byte_starts.push(slice.len());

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

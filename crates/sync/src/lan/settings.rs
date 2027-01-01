//! All settings, which of them are synced, and what a pair chose.

use super::*;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct PortableSettings {
    #[serde(default)]
    pub direction: Option<DirectionSettings>,
    #[serde(default)]
    pub typography: Option<TypographySettings>,
    #[serde(default)]
    pub theme: Option<ThemeSettings>,
    #[serde(default)]
    pub dictionaries: Option<DictionaryConfig>,
    #[serde(default)]
    pub vocabulary: Option<VocabularyConfig>,
    #[serde(default)]
    pub tracker: Option<TrackerSyncSettings>,
    #[serde(default)]
    pub custom_columns: Option<CustomColumnsSync>,
    #[serde(default)]
    pub skip_hapax: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lastingtales: Option<LastingTalesSync>,
    /// Ordered BCP-47 primary subtags of languages the user is actively studying
    /// (e.g. `["zh", "ja"]`). Empty `Some(vec![])` with `updated_at["studied_languages"] > 0`
    /// explicitly represents unfiltered / all languages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studied_languages: Option<Vec<String>>,
    /// Form factor of the authoring device (`"desktop"`, `"mobile"`, or `"ereader"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_factor: Option<String>,
    /// Form-factor-scoped reader layout settings (`font_size`, `margins`, `spread`, spacing).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layout_by_form: BTreeMap<String, FormFactorLayoutSettings>,
    // --- New Default-ON categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_plan: Option<ReadingPlanSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_overrides: Option<AnalysisOverridesSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_recent: Option<HiddenRecentSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_history: Option<GoalHistorySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_themes: Option<CustomThemesSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_presets: Option<ReaderPresetsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogues: Option<CatalogueRegistrySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_config: Option<AnkiSyncConfig>,
    /// Synced Anki known/tracked words across devices (quality-ranked per language).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_known: Option<AnkiKnownSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup_settings: Option<PopupSyncSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_prefs: Option<ReaderLearningSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_speeds: Option<ReadingSpeedsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_words: Option<SavedWordsSync>,
    /// Places, bookmarks and corrections in Comics, as `hanstat_comics` writes
    /// and reads them. Never files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comics: Option<serde_json::Value>,
    // --- New Opt-IN categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_sound: Option<MascotSyncSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_layout: Option<ColumnLayoutSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<ShortcutsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dict_manifest: Option<DictManifestSync>,
    // --- v4 categories ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_prefs: Option<TtsPrefsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_style_ratings: Option<BookStyleRatingsSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_dict_overrides: Option<UserDictOverridesSync>,
    /// Opt-in (default OFF) app UI theme, seasonal toggle, and mascot geometry/schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_appearance: Option<AppAppearanceSync>,
    /// Per-category Unix millisecond timestamps for LWW merging of scalar settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub updated_at: BTreeMap<String, u64>,
}

impl PortableSettings {
    /// LAN proposals from some clients have only the embedded edit time.
    /// Always negotiate and acknowledge the same clock as Dropbox.
    pub fn edit_time(&self, key: &str) -> u64 {
        let nested = match key {
            "anki_config" => self.anki_config.as_ref().map(|value| value.updated_at),
            "popup_settings" => self.popup_settings.as_ref().map(|value| value.updated_at),
            "reader_prefs" => self.reader_prefs.as_ref().map(|value| value.updated_at),
            "reading_speeds" => self.reading_speeds.as_ref().map(|value| value.updated_at),
            "mascot_sound" => self.mascot_sound.as_ref().map(|value| value.updated_at),
            "column_layout" => self.column_layout.as_ref().map(|value| value.updated_at),
            "tts_prefs" => self.tts_prefs.as_ref().map(|value| value.updated_at),
            "app_appearance" => self.app_appearance.as_ref().map(|value| value.updated_at),
            "dict_manifest" => self.dict_manifest.as_ref().map(|value| value.updated_at),
            "shortcuts" => self
                .shortcuts
                .as_ref()
                .and_then(ShortcutsSync::effective_desktop)
                .map(|(_, _, at)| at),
            _ => None,
        };
        self.updated_at
            .get(key)
            .copied()
            .unwrap_or_default()
            .max(nested.unwrap_or_default())
    }

    /// The categories this offer holds data for: all a peer may ask of it.
    pub fn offered(&self) -> SettingsChoice {
        SettingsChoice {
            direction: self.direction.is_some(),
            typography: self.typography.is_some(),
            theme: self.theme.is_some(),
            dict_order: self.dictionaries.is_some(),
            dict_enabled: self.dictionaries.is_some(),
            vocabulary: self.vocabulary.is_some(),
            tracker: self.tracker.is_some(),
            custom_columns: self.custom_columns.is_some(),
            skip_hapax: self.skip_hapax.is_some(),
            lastingtales: self.lastingtales.is_some(),
            studied_languages: self.studied_languages.is_some(),
            reading_plan: self.reading_plan.is_some(),
            analysis_overrides: self.analysis_overrides.is_some(),
            hidden_recent: self.hidden_recent.is_some(),
            goal_history: self.goal_history.is_some(),
            custom_themes: self.custom_themes.is_some(),
            reader_presets: self.reader_presets.is_some(),
            catalogues: self.catalogues.is_some(),
            anki_settings: self.anki_config.is_some(),
            anki_known: self.anki_known.is_some(),
            popup_settings: self.popup_settings.is_some(),
            reader_prefs: self.reader_prefs.is_some(),
            reading_speeds: self.reading_speeds.is_some(),
            saved_words: self.saved_words.is_some(),
            comics: self.comics.is_some(),
            mascot_sound: self.mascot_sound.is_some(),
            column_layout: self.column_layout.is_some(),
            shortcuts: self.shortcuts.is_some(),
            dict_manifest: self.dict_manifest.is_some(),
            tts_prefs: self.tts_prefs.is_some(),
            book_style_ratings: self.book_style_ratings.is_some(),
            user_dict_overrides: self.user_dict_overrides.is_some(),
            app_appearance: self.app_appearance.is_some(),
        }
    }

    pub fn any(&self) -> bool {
        self.direction.is_some()
            || self.typography.is_some()
            || self.theme.is_some()
            || self.dictionaries.is_some()
            || self.vocabulary.is_some()
            || self.tracker.is_some()
            || self.custom_columns.is_some()
            || self.skip_hapax.is_some()
            || self
                .lastingtales
                .as_ref()
                .is_some_and(LastingTalesSync::any)
            || self.studied_languages.is_some()
            || !self.layout_by_form.is_empty()
            || self.reading_plan.as_ref().is_some_and(ReadingPlanSync::any)
            || self
                .analysis_overrides
                .as_ref()
                .is_some_and(AnalysisOverridesSync::any)
            || self
                .hidden_recent
                .as_ref()
                .is_some_and(HiddenRecentSync::any)
            || self.goal_history.as_ref().is_some_and(GoalHistorySync::any)
            || self
                .custom_themes
                .as_ref()
                .is_some_and(CustomThemesSync::any)
            || self
                .reader_presets
                .as_ref()
                .is_some_and(ReaderPresetsSync::any)
            || self
                .catalogues
                .as_ref()
                .is_some_and(CatalogueRegistrySync::any)
            || self.anki_config.is_some()
            || self.anki_known.as_ref().is_some_and(AnkiKnownSync::any)
            || self.popup_settings.is_some()
            || self.reader_prefs.is_some()
            || self.reading_speeds.is_some()
            || self.saved_words.as_ref().is_some_and(SavedWordsSync::any)
            || self.comics.is_some()
            || self.mascot_sound.is_some()
            || self.column_layout.is_some()
            || self.shortcuts.is_some()
            || self.dict_manifest.is_some()
            || self.tts_prefs.is_some()
            || self
                .book_style_ratings
                .as_ref()
                .is_some_and(BookStyleRatingsSync::any)
            || self
                .user_dict_overrides
                .as_ref()
                .is_some_and(UserDictOverridesSync::any)
            || self.app_appearance.is_some()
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
    #[serde(default)]
    pub dict_order: bool,
    #[serde(default)]
    pub dict_enabled: bool,
    #[serde(default)]
    pub vocabulary: bool,
    #[serde(default)]
    pub tracker: bool,
    #[serde(default)]
    pub custom_columns: bool,
    #[serde(default)]
    pub skip_hapax: bool,
    #[serde(default)]
    pub lastingtales: bool,
    #[serde(default)]
    pub studied_languages: bool,
    #[serde(default)]
    pub reading_plan: bool,
    #[serde(default)]
    pub analysis_overrides: bool,
    #[serde(default)]
    pub hidden_recent: bool,
    #[serde(default)]
    pub goal_history: bool,
    #[serde(default)]
    pub custom_themes: bool,
    #[serde(default)]
    pub reader_presets: bool,
    #[serde(default)]
    pub catalogues: bool,
    #[serde(default)]
    pub anki_settings: bool,
    #[serde(default)]
    pub anki_known: bool,
    #[serde(default)]
    pub popup_settings: bool,
    #[serde(default)]
    pub reader_prefs: bool,
    #[serde(default)]
    pub reading_speeds: bool,
    #[serde(default)]
    pub saved_words: bool,
    #[serde(default)]
    pub comics: bool,
    #[serde(default)]
    pub mascot_sound: bool,
    #[serde(default)]
    pub column_layout: bool,
    #[serde(default)]
    pub shortcuts: bool,
    #[serde(default)]
    pub dict_manifest: bool,
    #[serde(default)]
    pub tts_prefs: bool,
    #[serde(default)]
    pub book_style_ratings: bool,
    #[serde(default)]
    pub user_dict_overrides: bool,
    #[serde(default)]
    pub app_appearance: bool,
}

impl SettingsChoice {
    /// The categories chosen on both sides.
    pub fn and(self, other: Self) -> Self {
        Self {
            direction: self.direction && other.direction,
            typography: self.typography && other.typography,
            theme: self.theme && other.theme,
            dict_order: self.dict_order && other.dict_order,
            dict_enabled: self.dict_enabled && other.dict_enabled,
            vocabulary: self.vocabulary && other.vocabulary,
            tracker: self.tracker && other.tracker,
            custom_columns: self.custom_columns && other.custom_columns,
            skip_hapax: self.skip_hapax && other.skip_hapax,
            lastingtales: self.lastingtales && other.lastingtales,
            studied_languages: self.studied_languages && other.studied_languages,
            reading_plan: self.reading_plan && other.reading_plan,
            analysis_overrides: self.analysis_overrides && other.analysis_overrides,
            hidden_recent: self.hidden_recent && other.hidden_recent,
            goal_history: self.goal_history && other.goal_history,
            custom_themes: self.custom_themes && other.custom_themes,
            reader_presets: self.reader_presets && other.reader_presets,
            catalogues: self.catalogues && other.catalogues,
            anki_settings: self.anki_settings && other.anki_settings,
            anki_known: self.anki_known && other.anki_known,
            popup_settings: self.popup_settings && other.popup_settings,
            reader_prefs: self.reader_prefs && other.reader_prefs,
            reading_speeds: self.reading_speeds && other.reading_speeds,
            saved_words: self.saved_words && other.saved_words,
            comics: self.comics && other.comics,
            mascot_sound: self.mascot_sound && other.mascot_sound,
            column_layout: self.column_layout && other.column_layout,
            shortcuts: self.shortcuts && other.shortcuts,
            dict_manifest: self.dict_manifest && other.dict_manifest,
            tts_prefs: self.tts_prefs && other.tts_prefs,
            book_style_ratings: self.book_style_ratings && other.book_style_ratings,
            user_dict_overrides: self.user_dict_overrides && other.user_dict_overrides,
            app_appearance: self.app_appearance && other.app_appearance,
        }
    }

    pub fn any(self) -> bool {
        self.direction
            || self.typography
            || self.theme
            || self.dict_order
            || self.dict_enabled
            || self.vocabulary
            || self.tracker
            || self.custom_columns
            || self.skip_hapax
            || self.lastingtales
            || self.studied_languages
            || self.reading_plan
            || self.analysis_overrides
            || self.hidden_recent
            || self.goal_history
            || self.custom_themes
            || self.reader_presets
            || self.catalogues
            || self.anki_settings
            || self.anki_known
            || self.popup_settings
            || self.reader_prefs
            || self.reading_speeds
            || self.saved_words
            || self.comics
            || self.mascot_sound
            || self.column_layout
            || self.shortcuts
            || self.dict_manifest
            || self.tts_prefs
            || self.book_style_ratings
            || self.user_dict_overrides
            || self.app_appearance
    }

    pub fn count(self) -> usize {
        usize::from(self.direction)
            + usize::from(self.typography)
            + usize::from(self.theme)
            + usize::from(self.dict_order || self.dict_enabled)
            + usize::from(self.vocabulary)
            + usize::from(self.tracker)
            + usize::from(self.custom_columns)
            + usize::from(self.skip_hapax)
            + usize::from(self.lastingtales)
            + usize::from(self.studied_languages)
            + usize::from(self.reading_plan)
            + usize::from(self.analysis_overrides)
            + usize::from(self.hidden_recent)
            + usize::from(self.goal_history)
            + usize::from(self.custom_themes)
            + usize::from(self.reader_presets)
            + usize::from(self.catalogues)
            + usize::from(self.anki_settings)
            + usize::from(self.anki_known)
            + usize::from(self.popup_settings)
            + usize::from(self.reader_prefs)
            + usize::from(self.reading_speeds)
            + usize::from(self.saved_words)
            + usize::from(self.comics)
            + usize::from(self.mascot_sound)
            + usize::from(self.column_layout)
            + usize::from(self.shortcuts)
            + usize::from(self.dict_manifest)
            + usize::from(self.tts_prefs)
            + usize::from(self.book_style_ratings)
            + usize::from(self.user_dict_overrides)
            + usize::from(self.app_appearance)
    }

    pub fn within(self, allowed: Self) -> bool {
        (!self.direction || allowed.direction)
            && (!self.typography || allowed.typography)
            && (!self.theme || allowed.theme)
            && (!self.dict_order || allowed.dict_order)
            && (!self.dict_enabled || allowed.dict_enabled)
            && (!self.vocabulary || allowed.vocabulary)
            && (!self.tracker || allowed.tracker)
            && (!self.custom_columns || allowed.custom_columns)
            && (!self.skip_hapax || allowed.skip_hapax)
            && (!self.lastingtales || allowed.lastingtales)
            && (!self.studied_languages || allowed.studied_languages)
            && (!self.reading_plan || allowed.reading_plan)
            && (!self.analysis_overrides || allowed.analysis_overrides)
            && (!self.hidden_recent || allowed.hidden_recent)
            && (!self.goal_history || allowed.goal_history)
            && (!self.custom_themes || allowed.custom_themes)
            && (!self.reader_presets || allowed.reader_presets)
            && (!self.catalogues || allowed.catalogues)
            && (!self.anki_settings || allowed.anki_settings)
            && (!self.anki_known || allowed.anki_known)
            && (!self.popup_settings || allowed.popup_settings)
            && (!self.reader_prefs || allowed.reader_prefs)
            && (!self.reading_speeds || allowed.reading_speeds)
            && (!self.saved_words || allowed.saved_words)
            && (!self.comics || allowed.comics)
            && (!self.mascot_sound || allowed.mascot_sound)
            && (!self.column_layout || allowed.column_layout)
            && (!self.shortcuts || allowed.shortcuts)
            && (!self.dict_manifest || allowed.dict_manifest)
            && (!self.tts_prefs || allowed.tts_prefs)
            && (!self.book_style_ratings || allowed.book_style_ratings)
            && (!self.user_dict_overrides || allowed.user_dict_overrides)
            && (!self.app_appearance || allowed.app_appearance)
    }
}

pub(super) fn default_true() -> bool {
    true
}

/// Categories synced automatically with a persistently paired peer or Dropbox.
/// Lightweight study, library, and reader categories default to `true`; heavy
/// binary assets and device-specific layout/shortcut categories default to `false`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PeerSyncPrefs {
    #[serde(default)]
    pub progress: u8,
    #[serde(default = "default_true")]
    pub book_files: bool,
    #[serde(default = "default_true")]
    pub audio: bool,
    #[serde(default = "default_true")]
    pub places: bool,
    #[serde(default = "default_true")]
    pub shelf: bool,
    #[serde(default = "default_true")]
    pub saved_items: bool,
    #[serde(default = "default_true")]
    pub sessions: bool,
    #[serde(default = "default_true")]
    pub vocabulary: bool,
    #[serde(default = "default_true")]
    pub direction: bool,
    #[serde(default = "default_true")]
    pub typography: bool,
    #[serde(default = "default_true")]
    pub theme: bool,
    #[serde(default = "default_true")]
    pub dict_order: bool,
    #[serde(default = "default_true")]
    pub dict_enabled: bool,
    #[serde(default = "default_true")]
    pub tracker: bool,
    #[serde(default = "default_true")]
    pub custom_columns: bool,
    #[serde(default = "default_true")]
    pub skip_hapax: bool,
    #[serde(default = "default_true")]
    pub lastingtales: bool,
    #[serde(default = "default_true")]
    pub studied_languages: bool,
    // --- New Default-ON categories (v3) ---
    #[serde(default = "default_true")]
    pub reading_plan: bool,
    #[serde(default = "default_true")]
    pub analysis_overrides: bool,
    #[serde(default = "default_true")]
    pub hidden_recent: bool,
    #[serde(default = "default_true")]
    pub goal_history: bool,
    #[serde(default = "default_true")]
    pub custom_themes: bool,
    #[serde(default = "default_true")]
    pub reader_presets: bool,
    #[serde(default = "default_true")]
    pub catalogues: bool,
    #[serde(default = "default_true")]
    pub anki_settings: bool,
    #[serde(default = "default_true")]
    pub anki_known: bool,
    #[serde(default = "default_true")]
    pub book_analysis: bool,
    #[serde(default = "default_true")]
    pub popup_settings: bool,
    #[serde(default = "default_true")]
    pub reader_prefs: bool,
    #[serde(default = "default_true")]
    pub reading_speeds: bool,
    #[serde(default = "default_true")]
    pub saved_words: bool,
    #[serde(default = "default_true")]
    pub comics: bool,
    // --- New Opt-IN categories (default false) ---
    #[serde(default)]
    pub sync_layout_across_form_factors: bool,
    #[serde(default)]
    pub custom_fonts: bool,
    #[serde(default)]
    pub vn_backgrounds: bool,
    #[serde(default)]
    pub dict_bundles: bool,
    #[serde(default)]
    pub mascot_sound: bool,
    #[serde(default)]
    pub column_layout: bool,
    #[serde(default)]
    pub shortcuts: bool,
    // --- New Default-ON categories (v4) ---
    #[serde(default = "default_true")]
    pub tts_prefs: bool,
    #[serde(default = "default_true")]
    pub book_style_ratings: bool,
    #[serde(default = "default_true")]
    pub user_dict_overrides: bool,
    // --- New Opt-IN category (v4, default false) ---
    #[serde(default)]
    pub app_appearance: bool,
    // --- Review (M10): cards on once Review is on; media on for LAN, off for Dropbox ---
    #[serde(default = "default_true")]
    pub review_cards: bool,
    #[serde(default)]
    pub review_media: bool,
}

impl Default for PeerSyncPrefs {
    fn default() -> Self {
        Self {
            progress: 0,
            book_files: true,
            audio: true,
            places: true,
            shelf: true,
            saved_items: true,
            sessions: true,
            vocabulary: true,
            direction: true,
            typography: true,
            theme: true,
            dict_order: true,
            dict_enabled: true,
            tracker: true,
            custom_columns: true,
            skip_hapax: true,
            lastingtales: true,
            studied_languages: true,
            reading_plan: true,
            analysis_overrides: true,
            hidden_recent: true,
            goal_history: true,
            custom_themes: true,
            reader_presets: true,
            catalogues: true,
            anki_settings: true,
            anki_known: true,
            book_analysis: true,
            popup_settings: true,
            reader_prefs: true,
            reading_speeds: true,
            saved_words: true,
            comics: true,
            sync_layout_across_form_factors: false,
            custom_fonts: false,
            vn_backgrounds: false,
            dict_bundles: false,
            mascot_sound: false,
            column_layout: false,
            shortcuts: false,
            tts_prefs: true,
            book_style_ratings: true,
            user_dict_overrides: true,
            app_appearance: false,
            review_cards: true,
            review_media: false,
        }
    }
}

impl PeerSyncPrefs {
    /// Bitmask for Review LAN sync: bit 1 = cards/decks/reviews, bit 2 = media.
    /// Returns 0 when Review is off on this device or `review_cards` is off.
    pub fn review_mask(self, review_enabled: bool) -> u8 {
        if !review_enabled || !self.review_cards {
            0
        } else if self.review_media {
            3
        } else {
            1
        }
    }

    /// Never route a disabled parent category via Progress.
    pub fn progress_mask(self) -> u8 {
        self.progress
            & (1 | if self.sessions { 2 } else { 0 }
                | if self.vocabulary && self.saved_words && self.sessions {
                    4
                } else {
                    0
                }
                | if self.vocabulary { 8 } else { 0 })
    }
    pub fn settings_choice(self) -> SettingsChoice {
        SettingsChoice {
            direction: self.direction,
            typography: self.typography,
            theme: self.theme,
            dict_order: self.dict_order,
            dict_enabled: self.dict_enabled,
            vocabulary: self.vocabulary,
            tracker: self.tracker,
            custom_columns: self.custom_columns,
            skip_hapax: self.skip_hapax,
            lastingtales: self.lastingtales,
            studied_languages: self.studied_languages,
            reading_plan: self.reading_plan,
            analysis_overrides: self.analysis_overrides,
            hidden_recent: self.hidden_recent,
            goal_history: self.goal_history,
            custom_themes: self.custom_themes,
            reader_presets: self.reader_presets,
            catalogues: self.catalogues,
            anki_settings: self.anki_settings,
            anki_known: self.anki_known,
            popup_settings: self.popup_settings,
            reader_prefs: self.reader_prefs,
            reading_speeds: self.reading_speeds,
            saved_words: self.saved_words,
            comics: self.comics,
            mascot_sound: self.mascot_sound,
            column_layout: self.column_layout,
            shortcuts: self.shortcuts,
            dict_manifest: self.dict_bundles,
            tts_prefs: self.tts_prefs,
            book_style_ratings: self.book_style_ratings,
            user_dict_overrides: self.user_dict_overrides,
            app_appearance: self.app_appearance,
        }
    }

    /// Upgrade a pre-v3 `PeerSyncPrefs` to v3: strictly preserves all existing
    /// toggles untouched and enables only the newly added Default-ON categories.
    /// For a phone paired from now on: dictionaries and card media too.
    pub fn for_new_pair() -> Self {
        Self {
            dict_bundles: true,
            review_media: true,
            ..Self::default()
        }
    }

    /// What is on in both.
    pub fn and(self, other: Self) -> Self {
        self.combine(other, |a, b| a && b, |a, b| a & b)
    }

    /// What is on in either.
    pub fn or(self, other: Self) -> Self {
        self.combine(other, |a, b| a || b, |a, b| a | b)
    }

    pub(super) fn combine(
        self,
        other: Self,
        on: fn(bool, bool) -> bool,
        mask: fn(u8, u8) -> u8,
    ) -> Self {
        let (Ok(serde_json::Value::Object(mut a)), Ok(serde_json::Value::Object(b))) =
            (serde_json::to_value(self), serde_json::to_value(other))
        else {
            return self;
        };
        for (k, v) in &mut a {
            if let Some(here) = v.as_bool() {
                let there = b.get(k).and_then(serde_json::Value::as_bool) == Some(true);
                *v = on(here, there).into();
            }
        }
        let progress = mask(self.progress_mask(), other.progress_mask());
        a.insert("progress".into(), progress.into());
        serde_json::from_value(a.into()).unwrap_or(self)
    }

    pub fn migrate_to_v3(&mut self, from_version: u32) {
        if from_version < 3 {
            self.reading_plan = true;
            self.analysis_overrides = true;
            self.hidden_recent = true;
            self.goal_history = true;
            self.custom_themes = true;
            self.catalogues = true;
            self.anki_settings = true;
            self.popup_settings = true;
            self.reader_prefs = true;
            self.reading_speeds = true;
            self.saved_words = true;
        }
        if from_version < 4 {
            self.tts_prefs = true;
            self.book_style_ratings = true;
            self.user_dict_overrides = true;
        }
        if from_version < 5 {
            self.reader_presets = true;
        }
        if from_version < 6 {
            self.anki_known = true;
            self.book_analysis = true;
        }
    }
}

pub fn is_hex_color(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn validate_settings(settings: &PortableSettings) -> Result<(), &'static str> {
    if let Some(typo) = &settings.typography
        && (!super::TEXT_SIZES.contains(&typo.font_size)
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
    if let Some(dicts) = &settings.dictionaries
        && (dicts.ordered_titles.len() > MAX_DICTIONARIES
            || dicts.enabled_titles.len() > MAX_DICTIONARIES
            || dicts
                .ordered_titles
                .iter()
                .chain(&dicts.enabled_titles)
                .any(|t| t.trim().is_empty() || t.len() > 256 || t.chars().any(char::is_control)))
    {
        return Err("The peer sent an invalid dictionary configuration.");
    }
    if let Some(vocab) = &settings.vocabulary {
        if vocab.lists.len() > MAX_VOCAB_LISTS {
            return Err("Too many vocabulary lists in this transfer.");
        }
        let lang_words: usize = vocab
            .langs
            .values()
            .map(|b| b.marked.len() + b.unknown.len() + b.names.len())
            .sum();
        let lang_taken: usize = vocab.langs.values().map(|b| b.taken_back.len()).sum();
        let total_words = vocab.marked_zh.len()
            + vocab.unknown_zh.len()
            + vocab.names_zh.len()
            + vocab.marked_ko.len()
            + vocab.unknown_ko.len()
            + vocab.names_ko.len()
            + lang_words
            + vocab.lists.iter().map(|l| l.words.len()).sum::<usize>();
        if total_words > MAX_VOCAB_WORDS {
            return Err("Too many vocabulary entries in this transfer.");
        }
        let bad_word = vocab
            .marked_zh
            .iter()
            .chain(&vocab.unknown_zh)
            .chain(&vocab.names_zh)
            .chain(&vocab.marked_ko)
            .chain(&vocab.unknown_ko)
            .chain(&vocab.names_ko)
            .chain(
                vocab
                    .langs
                    .values()
                    .flat_map(|b| b.marked.iter().chain(&b.unknown).chain(&b.names)),
            )
            .chain(vocab.lists.iter().flat_map(|l| l.words.iter()))
            .any(|w| w.trim().is_empty() || w.len() > 128 || w.chars().any(char::is_control));
        let bad_list = vocab.lists.iter().any(|l| {
            l.name.trim().is_empty() || l.name.len() > 256 || l.name.chars().any(char::is_control)
        });
        if bad_word || bad_list {
            return Err("The peer sent invalid vocabulary data.");
        }
        let read_words: usize = vocab.read_books.iter().map(|b| b.words.len()).sum();
        if vocab.read_books.len() > MAX_READ_BOOKS
            || read_words > MAX_READ_WORDS
            || vocab.across.values().map(|s| s.words.len()).sum::<usize>() > MAX_READ_WORDS
            || vocab.taken_back_zh.len() + vocab.taken_back_ko.len() + lang_taken > MAX_VOCAB_WORDS
            || vocab.lookups.len() > MAX_LOOKUPS
        {
            return Err("Too many vocabulary entries in this transfer.");
        }
        let bad = |w: &str| w.trim().is_empty() || w.len() > 128 || w.chars().any(char::is_control);
        let bad_book = vocab.read_books.iter().any(|b| {
            !is_book_id(&b.id)
                || b.percent > 100
                || b.title.len() > 1024
                || b.title.chars().any(char::is_control)
                || b.words.iter().any(|w| bad(w))
        });
        let bad_taken = vocab
            .taken_back_zh
            .iter()
            .chain(&vocab.taken_back_ko)
            .chain(vocab.langs.values().flat_map(|b| b.taken_back.iter()))
            .any(|w| bad(w));
        let bad_lookup = vocab.lookups.iter().any(|l| {
            bad(&l.word)
                || l.count == 0
                || l.book.len() > 128
                || l.book.chars().any(char::is_control)
        });
        let bad_across = vocab.across.iter().any(|(tag, s)| {
            Lang::from_code(tag).is_none_or(|lang| {
                lang.tag() != tag
                    || s.meta.profiles
                        > vocab
                            .read_books
                            .iter()
                            .filter(|b| b.lang() == lang && !b.no_words)
                            .count()
            }) || s.words.iter().any(|w| bad(w))
        });
        if bad_book || bad_taken || bad_lookup || bad_across {
            return Err("The peer sent invalid vocabulary data.");
        }
    }
    if let Some(tracker) = &settings.tracker {
        let bad_reminders = tracker.reminders.as_ref().is_some_and(|r| {
            r.eyes_mins > 120
                || r.posture_mins > 120
                || r.water_mins > 120
                || r.cat
                    .as_ref()
                    .is_some_and(|c| c.len() > 32 || c.chars().any(char::is_control))
        });
        if tracker.daily_goal_minutes > 600
            || tracker.daily_goal_chars > 200_000
            || tracker.idle_minutes > 60
            || tracker.day_start_hour > 23
            || tracker.week_start_day.is_some_and(|w| w > 6)
            || bad_reminders
        {
            return Err("The peer sent invalid reading tracker settings.");
        }
    }
    if let Some(cols) = &settings.custom_columns {
        if cols.columns.len() > MAX_CUSTOM_COLUMNS
            || cols.values.len() > MAX_CUSTOM_COLUMN_BOOKS
            || cols.updated.len() > MAX_CUSTOM_COLUMN_BOOKS
            || cols.deleted_columns.len() > MAX_CUSTOM_COLUMNS * 4
        {
            return Err("Too many custom library columns in this transfer.");
        }
        let bad_col = cols.columns.iter().any(|c| {
            c.id.trim().is_empty()
                || c.id.len() > 64
                || c.name.trim().is_empty()
                || c.name.len() > 128
                || c.id.chars().any(char::is_control)
                || c.name.chars().any(char::is_control)
                || !matches!(
                    c.kind.as_str(),
                    "text" | "number" | "bool" | "rating" | "date"
                )
        });
        let bad_vals = cols.values.iter().any(|(book_id, map)| {
            !is_book_id(book_id)
                || map.len() > MAX_CUSTOM_COLUMNS
                || map.iter().any(|(k, v)| {
                    k.len() > 64
                        || v.len() > MAX_CUSTOM_COLUMN_VALUE_BYTES
                        || k.chars().any(char::is_control)
                        || v.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
                })
        });
        let bad_updated = cols.updated.iter().any(|(book_id, map)| {
            !is_book_id(book_id)
                || map.len() > MAX_CUSTOM_COLUMNS
                || map
                    .keys()
                    .any(|k| k.len() > 64 || k.chars().any(char::is_control))
        });
        let bad_deleted_cols = cols
            .deleted_columns
            .keys()
            .any(|k| k.trim().is_empty() || k.len() > 160 || k.chars().any(char::is_control));
        if bad_col || bad_vals || bad_updated || bad_deleted_cols {
            return Err("The peer sent invalid custom column data.");
        }
    }
    if let Some(lt) = &settings.lastingtales {
        if lt.links.len() > MAX_LASTINGTALES_LINKS || lt.removed.len() > MAX_LASTINGTALES_LINKS {
            return Err("Too many LastingTales entries in this transfer.");
        }
        let bad_mode = lt
            .post_mode
            .as_deref()
            .is_some_and(|m| !matches!(m, "manual" | "on_book_close" | "on_chapter_finish"));
        let bad_link = lt.links.iter().any(|(book_id, link)| {
            !is_book_id(book_id)
                || link.media_id.len() > 128
                || link.media_id.chars().any(char::is_control)
                || link.title.len() > 1024
                || link.title.chars().any(char::is_control)
                || !matches!(link.media_type.as_str(), "" | "book" | "web_novel")
                || link
                    .journey_id
                    .as_ref()
                    .is_some_and(|j| j.len() > 128 || j.chars().any(char::is_control))
                || link
                    .pending_suggestion_id
                    .as_ref()
                    .is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control))
        });
        let bad_removed = lt.removed.keys().any(|book_id| !is_book_id(book_id));
        if bad_mode || bad_link || bad_removed {
            return Err("The peer sent invalid LastingTales data.");
        }
    }
    if let Some(ff) = &settings.form_factor
        && !matches!(ff.as_str(), "desktop" | "mobile" | "ereader")
    {
        return Err("The peer sent an invalid device form factor.");
    }
    if settings.layout_by_form.len() > 8
        || settings.layout_by_form.iter().any(|(k, l)| {
            !matches!(k.as_str(), "desktop" | "mobile" | "ereader")
                || (l.font_size != 0 && !super::TEXT_SIZES.contains(&l.font_size))
                || (l.margins_hundredths != 0 && !(30..=300).contains(&l.margins_hundredths))
                || (l.line_spacing_hundredths != 0
                    && !(100..=300).contains(&l.line_spacing_hundredths))
                || l.paragraph_spacing_hundredths.is_some_and(|p| p > 300)
        })
    {
        return Err("The peer sent invalid form-factor layout settings.");
    }
    if let Some(themes) = &settings.custom_themes
        && (themes.themes.len() > MAX_CUSTOM_THEMES || themes.deleted.len() > MAX_CUSTOM_THEMES * 4)
    {
        return Err("Too many custom themes in this transfer.");
    }
    if let Some(rp) = &settings.reader_presets {
        use hanstat_reading_core::presets::{
            MAX_BOOK_PRESET_LINKS, MAX_READER_PRESETS, validate_preset,
        };
        if rp.presets.len() > MAX_READER_PRESETS
            || rp.deleted.len() > MAX_READER_PRESETS * 4
            || rp.book_presets.len() > MAX_BOOK_PRESET_LINKS
        {
            return Err("Too many reader presets in this transfer.");
        }
        for p in &rp.presets {
            validate_preset(p)?;
        }
        if rp
            .deleted
            .keys()
            .any(|k| k.trim().is_empty() || k.len() > 64 || k.chars().any(char::is_control))
            || rp.book_presets.iter().any(|(bid, m)| {
                !is_book_id(bid)
                    || m.preset_id
                        .as_ref()
                        .is_some_and(|id| id.len() > 64 || id.chars().any(char::is_control))
            })
        {
            return Err("The peer sent invalid reader preset data.");
        }
    }
    if let Some(sw) = &settings.saved_words
        && (sw.items.len() > MAX_SAVED_WORDS || sw.deleted.len() > MAX_SAVED_WORDS)
    {
        return Err("Too many saved words in this transfer.");
    }
    if let Some(cats) = &settings.catalogues
        && cats.entries.len() > MAX_CATALOGUE_ENTRIES
    {
        return Err("Too many catalogue entries in this transfer.");
    }
    if let Some(ov) = &settings.analysis_overrides
        && ov.books.len() > MAX_ANALYSIS_OVERRIDES
    {
        return Err("Too many book analysis overrides in this transfer.");
    }
    if let Some(ratings) = &settings.book_style_ratings
        && ratings.books.len() > MAX_STYLE_RATINGS
    {
        return Err("Too many book style ratings in this transfer.");
    }
    if let Some(tts) = &settings.tts_prefs
        && tts.langs.len() > 16
    {
        return Err("Too many TTS language entries in this transfer.");
    }
    if let Some(ud) = &settings.user_dict_overrides
        && (ud.entries.len() > 16
            || ud.entries.values().map(BTreeMap::len).sum::<usize>() > MAX_VOCAB_WORDS)
    {
        return Err("Too many user dictionary overrides in this transfer.");
    }
    if let Some(ak) = &settings.anki_known {
        validate_anki_known(ak)?;
    }
    if settings.updated_at.len() > MAX_UPDATED_AT_KEYS
        || settings
            .updated_at
            .keys()
            .any(|k| k.is_empty() || k.len() > 64 || k.chars().any(char::is_control))
    {
        return Err("The peer sent invalid setting timestamps.");
    }
    Ok(())
}

/// Sanitize a `PortableSettings` snapshot before upload/send so oversized strings,
/// control characters, or excessive counts can never cause remote validation rejection.
pub fn sanitize_settings(settings: &mut PortableSettings) {
    fn strip_ctrl(s: &str, allow_newlines: bool) -> String {
        s.chars()
            .filter(|&c| !c.is_control() || (allow_newlines && (c == '\n' || c == '\t')))
            .collect()
    }
    if let Some(typo) = &mut settings.typography {
        typo.font_size = typo
            .font_size
            .clamp(*super::TEXT_SIZES.start(), *super::TEXT_SIZES.end());
        typo.line_spacing_hundredths = typo.line_spacing_hundredths.clamp(100, 300);
        typo.paragraph_spacing_hundredths = typo.paragraph_spacing_hundredths.map(|p| p.min(300));
        typo.margins_hundredths = typo.margins_hundredths.clamp(30, 300);
    }
    for layout in settings.layout_by_form.values_mut() {
        if layout.font_size != 0 {
            layout.font_size = layout
                .font_size
                .clamp(*super::TEXT_SIZES.start(), *super::TEXT_SIZES.end());
        }
        if layout.margins_hundredths != 0 {
            layout.margins_hundredths = layout.margins_hundredths.clamp(30, 300);
        }
        if layout.line_spacing_hundredths != 0 {
            layout.line_spacing_hundredths = layout.line_spacing_hundredths.clamp(100, 300);
        }
        layout.paragraph_spacing_hundredths =
            layout.paragraph_spacing_hundredths.map(|p| p.min(300));
    }
    settings
        .layout_by_form
        .retain(|k, _| matches!(k.as_str(), "desktop" | "mobile" | "ereader"));
    if let Some(theme) = &mut settings.theme {
        theme.id = truncate_utf8_bytes(&strip_ctrl(&theme.id, false), 128).to_owned();
        if !is_hex_color(&theme.paper) || !is_hex_color(&theme.ink) {
            settings.theme = None;
        }
    }
    if let Some(dicts) = &mut settings.dictionaries {
        let clean_vec = |v: &mut Vec<String>| {
            for t in v.iter_mut() {
                *t = truncate_utf8_bytes(&strip_ctrl(t.trim(), false), 256).to_owned();
            }
            v.retain(|t| !t.is_empty());
            v.truncate(MAX_DICTIONARIES);
        };
        clean_vec(&mut dicts.ordered_titles);
        clean_vec(&mut dicts.enabled_titles);
    }
    if let Some(vocab) = &mut settings.vocabulary {
        let clean_words = |v: &mut Vec<String>| {
            for w in v.iter_mut() {
                *w = truncate_utf8_bytes(&strip_ctrl(w.trim(), false), 128).to_owned();
            }
            v.retain(|w| !w.is_empty());
        };
        clean_words(&mut vocab.marked_zh);
        clean_words(&mut vocab.unknown_zh);
        clean_words(&mut vocab.names_zh);
        clean_words(&mut vocab.marked_ko);
        clean_words(&mut vocab.unknown_ko);
        clean_words(&mut vocab.names_ko);
        clean_words(&mut vocab.taken_back_zh);
        clean_words(&mut vocab.taken_back_ko);
        for b in vocab.langs.values_mut() {
            clean_words(&mut b.marked);
            clean_words(&mut b.unknown);
            clean_words(&mut b.names);
            clean_words(&mut b.taken_back);
        }
        vocab.lists.truncate(MAX_VOCAB_LISTS);
        for l in &mut vocab.lists {
            l.name = truncate_utf8_bytes(&strip_ctrl(l.name.trim(), false), 256).to_owned();
            clean_words(&mut l.words);
        }
        vocab.lists.retain(|l| !l.name.is_empty());
        vocab.read_books.retain(|b| is_book_id(&b.id));
        vocab.read_books.truncate(MAX_READ_BOOKS);
        for b in &mut vocab.read_books {
            b.percent = b.percent.min(100);
            b.title = truncate_utf8_bytes(&strip_ctrl(&b.title, false), 1024).to_owned();
            clean_words(&mut b.words);
        }
        for l in &mut vocab.lookups {
            l.word = truncate_utf8_bytes(&strip_ctrl(l.word.trim(), false), 128).to_owned();
            l.book = truncate_utf8_bytes(&strip_ctrl(&l.book, false), 128).to_owned();
        }
        vocab.lookups.retain(|l| !l.word.is_empty() && l.count > 0);
        vocab.lookups.truncate(MAX_LOOKUPS);
    }
    if let Some(tracker) = &mut settings.tracker {
        tracker.daily_goal_minutes = tracker.daily_goal_minutes.min(600);
        tracker.daily_goal_chars = tracker.daily_goal_chars.min(200_000);
        tracker.idle_minutes = tracker.idle_minutes.min(60);
        tracker.day_start_hour = tracker.day_start_hour.min(23);
        if let Some(w) = &mut tracker.week_start_day {
            *w = (*w).min(6);
        }
        if let Some(r) = &mut tracker.reminders {
            r.eyes_mins = r.eyes_mins.clamp(5, 120);
            r.posture_mins = r.posture_mins.clamp(5, 120);
            r.water_mins = r.water_mins.clamp(5, 120);
            if let Some(c) = &mut r.cat {
                *c = truncate_utf8_bytes(&strip_ctrl(c.trim(), false), 32).to_owned();
                if c.is_empty() {
                    r.cat = None;
                }
            }
        }
    }
    if let Some(cols) = &mut settings.custom_columns {
        cols.columns.truncate(MAX_CUSTOM_COLUMNS);
        for c in &mut cols.columns {
            c.id = truncate_utf8_bytes(&strip_ctrl(c.id.trim(), false), 64).to_owned();
            c.name = truncate_utf8_bytes(&strip_ctrl(c.name.trim(), false), 128).to_owned();
            c.kind = norm_column_kind(&c.kind).to_owned();
        }
        cols.columns
            .retain(|c| !c.id.is_empty() && !c.name.is_empty());
        cols.values.retain(|bid, _| is_book_id(bid));
        for row in cols.values.values_mut() {
            let mut next = BTreeMap::new();
            for (k, v) in row.iter() {
                let ck = truncate_utf8_bytes(&strip_ctrl(k.trim(), false), 64).to_owned();
                let cv = truncate_utf8_bytes(&strip_ctrl(v, true), MAX_CUSTOM_COLUMN_VALUE_BYTES)
                    .to_owned();
                if !ck.is_empty() && next.len() < MAX_CUSTOM_COLUMNS {
                    next.insert(ck, cv);
                }
            }
            *row = next;
        }
        while cols.values.len() > MAX_CUSTOM_COLUMN_BOOKS {
            if let Some(k) = cols.values.keys().next().cloned() {
                cols.values.remove(&k);
            }
        }
        cols.updated.retain(|bid, _| is_book_id(bid));
        while cols.updated.len() > MAX_CUSTOM_COLUMN_BOOKS {
            if let Some(k) = cols.updated.keys().next().cloned() {
                cols.updated.remove(&k);
            }
        }
        cols.deleted_columns.retain(|k, _| {
            !k.trim().is_empty() && k.len() <= 160 && !k.chars().any(char::is_control)
        });
        while cols.deleted_columns.len() > MAX_CUSTOM_COLUMNS * 4 {
            if let Some(k) = cols
                .deleted_columns
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
            {
                cols.deleted_columns.remove(&k);
            }
        }
    }
    if let Some(lt) = &mut settings.lastingtales {
        lt.links.retain(|bid, _| is_book_id(bid));
        lt.removed.retain(|bid, _| is_book_id(bid));
        for link in lt.links.values_mut() {
            link.media_id = truncate_utf8_bytes(&strip_ctrl(&link.media_id, false), 128).to_owned();
            link.title = truncate_utf8_bytes(&strip_ctrl(&link.title, false), 1024).to_owned();
            if !matches!(link.media_type.as_str(), "" | "book" | "web_novel") {
                link.media_type = "book".to_owned();
            }
            link.journey_id = link
                .journey_id
                .as_ref()
                .map(|j| truncate_utf8_bytes(&strip_ctrl(j, false), 128).to_owned());
            link.pending_suggestion_id = link
                .pending_suggestion_id
                .as_ref()
                .map(|s| truncate_utf8_bytes(&strip_ctrl(s, false), 128).to_owned());
        }
    }
    if let Some(themes) = &mut settings.custom_themes {
        themes.themes.truncate(MAX_CUSTOM_THEMES);
    }
    if let Some(rp) = &mut settings.reader_presets {
        use hanstat_reading_core::presets::{
            MAX_BOOK_PRESET_LINKS, MAX_READER_PRESETS, sanitize_preset,
        };
        for p in &mut rp.presets {
            sanitize_preset(p);
        }
        rp.presets
            .retain(|p| !p.id.is_empty() && !p.name.is_empty());
        rp.presets.truncate(MAX_READER_PRESETS);
        rp.deleted.retain(|k, _| {
            !k.trim().is_empty() && k.len() <= 64 && !k.chars().any(char::is_control)
        });
        while rp.deleted.len() > MAX_READER_PRESETS * 4 {
            if let Some(k) = rp
                .deleted
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
            {
                rp.deleted.remove(&k);
            }
        }
        rp.book_presets.retain(|bid, m| {
            if !is_book_id(bid) {
                return false;
            }
            if let Some(pid) = &mut m.preset_id {
                let clean = truncate_utf8_bytes(&strip_ctrl(pid.trim(), false), 64).to_owned();
                if clean.is_empty() {
                    m.preset_id = None;
                } else {
                    *pid = clean;
                }
            }
            true
        });
        while rp.book_presets.len() > MAX_BOOK_PRESET_LINKS {
            if let Some(k) = rp
                .book_presets
                .iter()
                .min_by_key(|(_, m)| m.at)
                .map(|(k, _)| k.clone())
            {
                rp.book_presets.remove(&k);
            }
        }
    }
    if let Some(sw) = &mut settings.saved_words {
        sw.items.truncate(MAX_SAVED_WORDS);
    }
    if let Some(tts) = &mut settings.tts_prefs {
        tts.langs
            .retain(|k, _| !k.trim().is_empty() && k.len() <= 16);
        for slot in tts.langs.values_mut() {
            slot.azure_voice =
                truncate_utf8_bytes(&strip_ctrl(&slot.azure_voice, false), 128).to_owned();
            if slot.playback_speed_hundredths != 0 {
                slot.playback_speed_hundredths = slot.playback_speed_hundredths.clamp(50, 250);
            }
            slot.azure_rate = slot.azure_rate.clamp(-50, 100);
        }
    }
    if let Some(app) = &mut settings.app_appearance {
        app.app_theme = truncate_utf8_bytes(&strip_ctrl(&app.app_theme, false), 64).to_owned();
        if let Some(s) = &mut app.mascot_scale_hundredths {
            *s = (*s).clamp(50, 250);
        }
        if let Some(m) = &mut app.mascot_night_mins {
            *m = (*m).min(1439);
        }
        if let Some(m) = &mut app.mascot_night_end_mins {
            *m = (*m).min(1439);
        }
    }
    if let Some(ratings) = &mut settings.book_style_ratings {
        ratings.books.retain(|bid, r| {
            is_book_id(bid) && r.score_hundredths > 0 && r.score_hundredths <= 900
        });
    }
    if let Some(ud) = &mut settings.user_dict_overrides {
        ud.entries
            .retain(|lang, _| !lang.trim().is_empty() && lang.len() <= 16);
        for words in ud.entries.values_mut() {
            words.retain(|w, m| !w.trim().is_empty() && w.len() <= 128 && m.at > 0);
        }
    }
    if let Some(ak) = &mut settings.anki_known {
        sanitize_anki_known(ak);
    }
    settings
        .updated_at
        .retain(|k, _| !k.is_empty() && k.len() <= 64 && !k.chars().any(char::is_control));
    while settings.updated_at.len() > MAX_UPDATED_AT_KEYS {
        if let Some(k) = settings
            .updated_at
            .iter()
            .min_by_key(|(_, ts)| **ts)
            .map(|(k, _)| k.clone())
        {
            settings.updated_at.remove(&k);
        }
    }
}

pub fn select_settings(
    offered: &PortableSettings,
    pick: SettingsChoice,
) -> Result<(), &'static str> {
    if !pick.within(offered.offered()) {
        return Err("The peer requested settings outside the offer.");
    }
    Ok(())
}

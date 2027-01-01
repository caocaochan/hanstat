//! The keys of synced settings and when they changed.

use super::*;

/// Canonical keys tracked for LWW scalar settings sync across desktop and Android.
pub const SYNC_SETTING_KEYS: [&str; 22] = [
    "direction",
    "typography",
    "theme",
    "dict_order",
    "dict_enabled",
    "tracker",
    "skip_hapax",
    "lastingtales",
    "studied_languages",
    "layout:desktop",
    "layout:mobile",
    "layout:ereader",
    "reading_plan",
    "anki_config",
    "popup_settings",
    "reader_prefs",
    "reading_speeds",
    "mascot_sound",
    "column_layout",
    "shortcuts",
    "dict_manifest",
    "sync_layout_across_form_factors",
];

/// Pure LWW predicate for scalar settings sync.
/// A remote setting nobody touched (`incoming_ts == 0`) never overwrites the
/// local one. Two devices that both have none would undo each other for ever.
pub fn should_apply_scalar_setting(local_ts: u64, incoming_ts: u64) -> bool {
    incoming_ts > local_ts
}

/// [`should_apply_scalar_setting`] for something of a book that this device may
/// not have at all (`missing`): then one without a time stamp is welcome too.
pub fn should_apply_book_setting(missing: bool, local_ts: u64, incoming_ts: u64) -> bool {
    incoming_ts > local_ts || missing && local_ts == 0
}

/// Canonical `SettingsSyncTimestamps` keys for every LWW scalar setting category.
pub const SYNC_KEY_STUDIED_LANGUAGES: &str = "studied_languages";

pub const SYNC_KEY_READING_PLAN: &str = "reading_plan";

pub const SYNC_KEY_THEME: &str = "theme";

pub const SYNC_KEY_DIRECTION: &str = "direction";

pub const SYNC_KEY_TYPOGRAPHY: &str = "typography";

pub const SYNC_KEY_LAYOUT_DESKTOP: &str = "layout:desktop";

pub const SYNC_KEY_LAYOUT_MOBILE: &str = "layout:mobile";

pub const SYNC_KEY_LAYOUT_EREADER: &str = "layout:ereader";

pub const SYNC_KEY_READER_PREFS: &str = "reader_prefs";

pub const SYNC_KEY_DICT_ENABLED: &str = "dict_enabled";

pub const SYNC_KEY_DICT_ORDER: &str = "dict_order";

pub const SYNC_KEY_LASTINGTALES: &str = "lastingtales";

pub const SYNC_KEY_TRACKER: &str = "tracker";

pub const SYNC_KEY_SKIP_HAPAX: &str = "skip_hapax";

pub const SYNC_KEY_ANKI_CONFIG: &str = "anki_config";

pub const SYNC_KEY_POPUP_SETTINGS: &str = "popup_settings";

pub const SYNC_KEY_READING_SPEEDS: &str = "reading_speeds";

pub const SYNC_KEY_MASCOT_SOUND: &str = "mascot_sound";

pub const SYNC_KEY_COLUMN_LAYOUT: &str = "column_layout";

pub const SYNC_KEY_SHORTCUTS: &str = "shortcuts";

pub const SYNC_KEY_DICT_MANIFEST: &str = "dict_manifest";

pub const SYNC_KEY_TTS_PREFS: &str = "tts_prefs";

pub const SYNC_KEY_APP_APPEARANCE: &str = "app_appearance";

/// Per-category Unix millisecond timestamps for LWW scalar settings sync.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SettingsSyncTimestamps {
    pub updated_at: BTreeMap<String, u64>,
}

impl SettingsSyncTimestamps {
    pub fn get(&self, key: &str) -> u64 {
        self.updated_at.get(key).copied().unwrap_or(0)
    }

    pub fn touch_at(&mut self, key: &str, now_ms: u64) {
        let entry = self.updated_at.entry(key.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1).max(now_ms);
    }

    pub fn adopt(&mut self, key: &str, ts: u64) {
        if ts == 0 {
            return;
        }
        let entry = self.updated_at.entry(key.to_owned()).or_insert(0);
        if ts > *entry {
            *entry = ts;
        }
    }

    pub fn should_apply(&self, key: &str, incoming_ts: u64) -> bool {
        should_apply_scalar_setting(self.get(key), incoming_ts)
    }
}

/// Truncate `text` to at most `max_bytes` UTF-8 bytes without splitting a code point.
pub fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

//! Saved items and reading sessions.

use super::*;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "SavedItemWire", into = "SavedItemWire")]
pub struct SavedItem {
    pub id: String,
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    pub passage: Option<String>,
    pub note: String,
    /// Unix milliseconds when this saved item was created or last edited (0 = legacy).
    pub updated_at: u64,
}

/// A long text in two parts: older versions only take the first.
pub(super) fn split_text(mut text: String) -> (String, String) {
    let rest = text.split_off(truncate_utf8_bytes(&text, OLD_TEXT_BYTES).len());
    (text, rest)
}

#[derive(Deserialize, Serialize)]
struct SavedItemWire {
    id: String,
    spine: u32,
    start: u32,
    end: u32,
    #[serde(default)]
    passage: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    passage_rest: String,
    #[serde(default)]
    note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note_rest: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    updated_at: u64,
}

impl From<SavedItemWire> for SavedItem {
    fn from(w: SavedItemWire) -> Self {
        Self {
            id: w.id,
            spine: w.spine,
            start: w.start,
            end: w.end,
            passage: w.passage.map(|p| p + &w.passage_rest),
            note: w.note + &w.note_rest,
            updated_at: w.updated_at,
        }
    }
}

impl From<SavedItem> for SavedItemWire {
    fn from(i: SavedItem) -> Self {
        let (passage, passage_rest) = i.passage.map(split_text).unzip();
        let (note, note_rest) = split_text(i.note);
        Self {
            id: i.id,
            spine: i.spine,
            start: i.start,
            end: i.end,
            passage,
            passage_rest: passage_rest.unwrap_or_default(),
            note,
            note_rest,
            updated_at: i.updated_at,
        }
    }
}

/// Stable <=64-char content fingerprint for a saved item so deleting a
/// content-matched item with a different ID on one device still deletes it on peers.
pub fn saved_item_fingerprint(item: &SavedItem) -> String {
    let passage = item.passage.as_deref().unwrap_or("").trim();
    let digest = Sha256::digest(passage.as_bytes());
    let hex16 = &crate::pake::hex_encode(&digest)[..16];
    format!("fp:{}:{}:{}:{hex16}", item.spine, item.start, item.end)
}

/// Offset-independent passage fingerprint for Desktop/Android saved passages
/// where a legacy Desktop passage may have `start == 0 && end == 0`.
pub fn saved_item_passage_fingerprint(item: &SavedItem) -> Option<String> {
    let passage = item.passage.as_deref()?.trim();
    if passage.is_empty() {
        return None;
    }
    let digest = Sha256::digest(passage.as_bytes());
    let hex16 = &crate::pake::hex_encode(&digest)[..16];
    Some(format!("fpp:{}:{hex16}", item.spine))
}

pub(super) fn saved_item_matches_deleted(
    item: &SavedItem,
    del_map: &BTreeMap<String, u64>,
) -> bool {
    let check = |key: &str| {
        del_map
            .get(key)
            .copied()
            .is_some_and(|del_ts| del_ts > 0 && del_ts >= item.updated_at)
    };
    if check(&item.id) || check(&saved_item_fingerprint(item)) {
        return true;
    }
    if let Some(fpp) = saved_item_passage_fingerprint(item)
        && check(&fpp)
    {
        return true;
    }
    false
}

pub(super) fn saved_items_same_content(a: &SavedItem, b: &SavedItem) -> bool {
    if a.id == b.id {
        return true;
    }
    if a.spine != b.spine {
        return false;
    }
    let pa = a
        .passage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let pb = b
        .passage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if a.start == b.start && a.end == b.end && pa == pb {
        return true;
    }
    // Legacy Desktop passages had `start == 0 && end == 0`; deduplicate against
    // real-offset passages with the exact same chapter and trimmed passage text.
    if pa.is_some() && pa == pb && ((a.start == 0 && a.end == 0) || (b.start == 0 && b.end == 0)) {
        return true;
    }
    false
}

/// Merge `incoming` saved items into `existing` idempotently (matching by `id`
/// or identical content/passage), applying LWW deletion tombstones (by `id` or
/// content fingerprint) and note-edit timestamps. Returns whether `existing` changed.
pub fn merge_saved_items(
    existing: &mut Vec<SavedItem>,
    incoming: &[SavedItem],
    deleted: Option<&BTreeMap<String, u64>>,
) -> bool {
    let mut changed = false;
    if let Some(del_map) = deleted
        && !del_map.is_empty()
    {
        let before = existing.len();
        existing.retain(|cur| !saved_item_matches_deleted(cur, del_map));
        if existing.len() != before {
            changed = true;
        }
    }
    for item in incoming {
        if let Some(del_map) = deleted
            && saved_item_matches_deleted(item, del_map)
        {
            continue;
        }
        if let Some(prev) = existing
            .iter_mut()
            .find(|cur| saved_items_same_content(cur, item))
        {
            // Prefer real non-zero offsets if one side had legacy Desktop (0, 0).
            if prev.start == 0 && prev.end == 0 && (item.start > 0 || item.end > 0) {
                prev.start = item.start;
                prev.end = item.end;
                changed = true;
            }
            // An older version passed it on cut short.
            if let (Some(mine), Some(whole)) = (&prev.passage, &item.passage)
                && mine.len() >= OLD_TEXT_BYTES - 3
                && whole.len() > mine.len()
                && whole.starts_with(mine.as_str())
            {
                prev.passage = Some(whole.clone());
                changed = true;
            }
            // Deterministically canonicalize divergent IDs for content-matched items
            // so future deletes converge on the same ID across devices.
            if prev.id != item.id && !item.id.is_empty() && item.id < prev.id {
                prev.id = item.id.clone();
                changed = true;
            }
            // Concurrent edits use the same winner in both directions. A
            // timestamped empty note is an intentional clear.
            let priority = |s: &SavedItem| (s.updated_at, s.updated_at > 0 && s.note.is_empty());
            if (priority(item), &item.note) > (priority(prev), &prev.note) {
                prev.note.clone_from(&item.note);
                prev.updated_at = item.updated_at;
                changed = true;
            }
        } else {
            existing.push(item.clone());
            changed = true;
        }
    }
    changed
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncSession {
    pub id: String,
    pub book_id: String,
    pub book_title: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    /// Local epoch day (days since 1970-01-01).
    pub day_epoch: i32,
    /// Unix timestamps in seconds.
    pub started_secs: u64,
    pub ended_secs: u64,
    pub read_secs: u32,
    pub read_chars: u64,
    #[serde(default)]
    pub listen_secs: u32,
    #[serde(default)]
    pub listen_chars: u64,
    #[serde(default)]
    pub page_turns: u32,
    /// Completed read-aloud sentence audio duration (milliseconds at playback speed).
    #[serde(default)]
    pub audio_secs_ms: u64,
    /// Completed read-aloud sentence characters/syllables.
    #[serde(default)]
    pub audio_chars: u64,
    /// Book progress in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`) at session start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_progress_bps: Option<u16>,
    /// Book progress in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`) at session end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_progress_bps: Option<u16>,
}

pub(super) fn default_session_summary_popup() -> bool {
    true
}

fn default_idle_minutes() -> u32 {
    10
}

fn default_true() -> bool {
    true
}

fn default_eyes_mins() -> u16 {
    20
}

fn default_posture_mins() -> u16 {
    30
}

fn default_water_mins() -> u16 {
    60
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReminderSync {
    pub on: bool,
    #[serde(default = "default_true")]
    pub aloud: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat: Option<String>,
    #[serde(default = "default_true")]
    pub eyes_on: bool,
    #[serde(default = "default_eyes_mins")]
    pub eyes_mins: u16,
    #[serde(default = "default_true")]
    pub posture_on: bool,
    #[serde(default = "default_posture_mins")]
    pub posture_mins: u16,
    #[serde(default = "default_true")]
    pub water_on: bool,
    #[serde(default = "default_water_mins")]
    pub water_mins: u16,
}

impl Default for ReminderSync {
    fn default() -> Self {
        Self {
            on: false,
            aloud: true,
            cat: None,
            eyes_on: true,
            eyes_mins: 20,
            posture_on: true,
            posture_mins: 30,
            water_on: true,
            water_mins: 60,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TrackerSyncSettings {
    pub daily_goal_minutes: u32,
    pub daily_goal_chars: u32,
    /// Minutes of inactivity before pausing the timer (`0` = off, `1..=60`).
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
    pub day_start_hour: u8,
    /// First day of the week: `0 = Monday .. 6 = Sunday`. `None` for older peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_start_day: Option<u8>,
    pub auto_start: bool,
    pub goal_listening: bool,
    pub speed_audio: bool,
    #[serde(default = "default_session_summary_popup")]
    pub session_summary_popup: bool,
    /// Max gap in minutes to merge consecutive sessions of the same book (`0` = off, `1..=120`).
    /// `None` for older peers so they do not overwrite a newer peer's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_merge_gap_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<ReminderSync>,
}

impl Default for TrackerSyncSettings {
    fn default() -> Self {
        Self {
            daily_goal_minutes: 0,
            daily_goal_chars: 0,
            idle_minutes: default_idle_minutes(),
            day_start_hour: 0,
            week_start_day: None,
            auto_start: false,
            goal_listening: false,
            speed_audio: false,
            session_summary_popup: true,
            session_merge_gap_minutes: None,
            reminders: None,
        }
    }
}

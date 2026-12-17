use crate::ReaderError;
use crate::sync::SyncMergeJson;
use hanstat_reading_core::lan::{SyncSession, SyncTombstones};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::stats;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StreakSummary {
    pub current: u32,
    pub longest: u32,
}

fn json_err(err: serde_json::Error) -> ReaderError {
    ReaderError::Open {
        detail: err.to_string(),
    }
}

#[uniffi::export]
pub fn stats_count_chars_lang(text: String, lang: String) -> u32 {
    stats::count_chars(&text, Lang::from_code(&lang).unwrap_or(Lang::Zh)) as u32
}

#[uniffi::export]
pub fn stats_count_chars_batch(paragraphs: Vec<String>, lang: String) -> Vec<u32> {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    paragraphs
        .iter()
        .map(|p| stats::count_chars(p, l) as u32)
        .collect()
}

#[uniffi::export]
pub fn stats_speed_cpm(chars: u64, seconds: f64, min_seconds: f64) -> Option<u32> {
    let cpm = stats::speed_cpm(chars, seconds, min_seconds)?;
    let floored = cpm as u32;
    (floored > 0).then_some(floored)
}

#[uniffi::export]
pub fn stats_compute_streaks(
    day_epochs: Vec<i64>,
    day_seconds: Vec<u32>,
    today_epoch: i64,
) -> StreakSummary {
    let mut days = BTreeMap::new();
    for (day, secs) in day_epochs.into_iter().zip(day_seconds) {
        if let Ok(d) = i32::try_from(day) {
            days.insert(d, f64::from(secs));
        }
    }
    let today = i32::try_from(today_epoch).unwrap_or(i32::MAX);
    let (current, longest) = stats::read_streaks(&days, today, stats::DAY_READ_SECS);
    StreakSummary { current, longest }
}

#[uniffi::export]
pub fn stats_merge_sessions_json(
    existing_json: String,
    incoming_json: String,
    tombstones_json: Option<String>,
) -> Result<SyncMergeJson, ReaderError> {
    let mut existing: Vec<SyncSession> = serde_json::from_str(&existing_json).map_err(json_err)?;
    let incoming: Vec<SyncSession> = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let tombstones: Option<SyncTombstones> = match tombstones_json {
        Some(raw) => Some(serde_json::from_str(&raw).map_err(json_err)?),
        None => None,
    };
    let applied = stats::merge_sync_sessions(&mut existing, &incoming, tombstones.as_ref());
    let json = serde_json::to_string(&existing).map_err(json_err)?;
    Ok(SyncMergeJson {
        json,
        changed: applied > 0,
    })
}

#[uniffi::export]
pub fn stats_split_proportional(total: u64, weights: Vec<u64>) -> Vec<u64> {
    stats::split_proportional(total, &weights)
}

#[uniffi::export]
pub fn stats_goal_progress(seconds: u64, chars: u64, goal_minutes: u32, goal_chars: u64) -> f32 {
    stats::Goal {
        from_day: 0,
        minutes: goal_minutes,
        chars: goal_chars,
    }
    .progress_values(seconds as f64, chars)
}

#[uniffi::export]
pub fn stats_goal_met(seconds: u64, chars: u64, goal_minutes: u32, goal_chars: u64) -> bool {
    stats::Goal {
        from_day: 0,
        minutes: goal_minutes,
        chars: goal_chars,
    }
    .met_values(seconds as f64, chars)
}

#[uniffi::export]
pub fn stats_heatmap_level(seconds: u64, chars: u64) -> u8 {
    stats::heatmap_level(seconds as f64, chars)
}

#[uniffi::export]
pub fn stats_short_book_title(title: String, lang: String) -> String {
    stats::short_book_title(&title, Lang::from_code(&lang).unwrap_or(Lang::Zh))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DaySpan {
    pub start_day: i32,
    pub end_day: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PackedSpanRow {
    pub index: u32,
    pub row: u32,
}

#[uniffi::export]
pub fn stats_pack_inclusive_spans(spans: Vec<DaySpan>) -> Vec<PackedSpanRow> {
    let raw: Vec<(i32, i32)> = spans.iter().map(|s| (s.start_day, s.end_day)).collect();
    let rows = stats::pack_inclusive_spans(&raw);
    let mut out = Vec::with_capacity(spans.len());
    for (row_idx, items) in rows.into_iter().enumerate() {
        for idx in items {
            out.push(PackedSpanRow {
                index: idx as u32,
                row: row_idx as u32,
            });
        }
    }
    out
}

#[uniffi::export]
pub fn stats_dated_book_through(
    start_day: i32,
    end_day: i32,
    extra: u64,
    exclusive_day: i32,
) -> u64 {
    stats::dated_book_through(start_day, end_day, extra, exclusive_day)
}

#[uniffi::export]
pub fn stats_format_compact_count(value: f64) -> String {
    stats::format_compact_count(value)
}

#[uniffi::export]
pub fn stats_format_bytes(bytes: u64) -> String {
    stats::format_bytes(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NativeTimerTick {
    pub seconds: u32,
    pub trimmed_now: bool,
    pub idle_paused: bool,
}

#[derive(uniffi::Object)]
pub struct NativeReadingTimer {
    inner: std::sync::Mutex<stats::SessionTimerCore>,
}

#[uniffi::export]
impl NativeReadingTimer {
    #[uniffi::constructor]
    pub fn new(initial_seconds: u32, now_ms: u64) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            inner: std::sync::Mutex::new(stats::SessionTimerCore::new(
                u64::from(initial_seconds) * 1_000,
                now_ms,
            )),
        })
    }

    pub fn seconds(&self) -> u32 {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (g.active_ms / 1_000) as u32
    }

    pub fn idle_paused(&self) -> bool {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.idle_paused
    }

    pub fn note_interaction(&self, now_ms: u64) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .note_activity(now_ms);
    }

    pub fn resume_clock(&self, now_ms: u64) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resume_clock(now_ms);
    }

    pub fn reset(&self, now_ms: u64) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset(now_ms);
    }

    pub fn restore_seconds(&self, saved_seconds: u32, now_ms: u64) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .restore_ms(u64::from(saved_seconds) * 1_000, now_ms);
    }

    pub fn tick(&self, now_ms: u64, idle_minutes: u32) -> NativeTimerTick {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let res = g.tick(now_ms, false, false, idle_minutes.clamp(1, 60));
        NativeTimerTick {
            seconds: (res.active_ms / 1_000) as u32,
            trimmed_now: res.trimmed_now,
            idle_paused: res.idle_paused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_bridge_counts_streaks_and_speed() {
        assert_eq!(stats_count_chars_lang("你好世界！".into(), "zh".into()), 4);
        assert_eq!(stats_count_chars_lang("안녕하세요".into(), "ko".into()), 5);
        assert_eq!(
            stats_count_chars_lang("Hello brave world!".into(), "en".into()),
            3
        );
        assert_eq!(
            stats_count_chars_batch(vec!["你好".into(), "世界".into()], "zh".into()),
            vec![2, 2]
        );
        assert_eq!(
            stats_count_chars_batch(
                vec!["One two".into(), "three four five".into()],
                "en".into()
            ),
            vec![2, 3]
        );
        assert_eq!(stats_speed_cpm(300, 60.0, 15.0), Some(300));
        assert_eq!(stats_speed_cpm(300, 10.0, 15.0), None);
        assert_eq!(
            stats_compute_streaks(vec![100, 101, 102], vec![60, 120, 60], 102),
            StreakSummary {
                current: 3,
                longest: 3
            }
        );
    }
}

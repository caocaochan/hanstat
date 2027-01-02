//! Reading stats counting, speed, streak, and session merge rules shared by
//! desktop (`src/reading_stats.rs`) and Android (`ReadingStatsStore.kt`).

use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::tree;
use hanstat_sync::lan::{SyncSession, SyncTombstones};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The start of a comic's id in reading time. What is read in comics counts
/// for goals, days and sessions, but not for reading speed, which is about prose.
pub const COMIC: &str = "comic:";

/// Whether reading time is a comic's.
pub fn is_comic(book: &str) -> bool {
    book.starts_with(COMIC)
}

/// Days whose reading counts toward the measured speed.
pub const SPEED_DAYS: i32 = 30;
/// Reading time a long-term speed needs before it is shown or used.
pub const MIN_SPEED_SECS: f64 = 600.0;
/// Reading time a single day needs to plot on a daily reading-speed chart.
pub const DAILY_SPEED_MIN_SECS: f64 = 120.0;
/// Reading a day needs to count as a day read (for streaks).
pub const DAY_READ_SECS: f64 = 60.0;
/// Default reading speed (characters/syllables per minute) before enough timed reading exists.
pub const DEFAULT_CPM: u32 = 250;
/// Activity heatmap minute thresholds: level 1 (<15m), level 2 (<35m), level 3 (<75m), level 4 (75m+).
pub const HEATMAP_MINS: [u32; 3] = [15, 35, 75];
/// Earliest valid epoch day accepted for manual dated-book ranges (`1900-01-01`).
pub const MIN_VALID_EPOCH_DAY: i32 = -25_567;
/// Minimum effective reading duration (strictly greater than 5 minutes) to auto-show the session summary popup.
pub const SESSION_SUMMARY_MIN_SECS: f64 = 300.0;
/// Default reading idle pause timeout in minutes (`0` disables idle pause).
pub const DEFAULT_IDLE_MINS: u32 = 10;
/// Maximum configurable idle pause timeout in minutes (kept at 60 for sync compatibility).
pub const MAX_IDLE_MINS: u32 = 60;
/// Default maximum gap in minutes between consecutive book sessions to merge them in Book Overview (`0` disables merging).
pub const DEFAULT_SESSION_MERGE_GAP_MINS: u32 = 15;
/// Maximum configurable gap in minutes for merging nearby book sessions (2 hours).
pub const MAX_SESSION_MERGE_GAP_MINS: u32 = 120;
/// Default maximum gap (strictly less than 15 minutes) between consecutive book sessions to merge them in Book Overview.
pub const SESSION_MERGE_GAP_SECS: u64 = (DEFAULT_SESSION_MERGE_GAP_MINS as u64) * 60;
/// Minimum active duration (seconds) before a single session's reading speed is shown.
pub const SESSION_SPEED_MIN_SECS: f64 = 15.0;

/// Encode a `0.0..=1.0` book progress fraction as basis points (`0..=10_000`).
pub fn progress_to_bps(progress: f32) -> Option<u16> {
    progress
        .is_finite()
        .then(|| (progress.clamp(0.0, 1.0) * 10_000.0).round() as u16)
}

/// Decode basis points (`0..=10_000`) to a `0.0..=1.0` book progress fraction.
pub fn bps_to_progress(bps: u16) -> Option<f32> {
    (bps <= 10_000).then(|| f32::from(bps) / 10_000.0)
}

/// Count the units `lang` counts in `text` (Han characters, Hangul syllables,
/// Japanese kana + kanji, or English/German/French words), matching
/// `tree::count_units` and Library analysis.
pub fn count_chars(text: &str, lang: Lang) -> u64 {
    tree::count_units(lang, text) as u64
}

/// Characters per minute once there is at least `min_secs` of reading time.
pub fn speed_cpm(chars: u64, secs: f64, min_secs: f64) -> Option<f64> {
    (secs >= min_secs && chars > 0).then_some(chars as f64 / (secs / 60.0))
}

/// Current and longest consecutive runs of days passing `ok`, ending at `today`.
/// Today doesn't break the current run until it is over.
pub fn streaks_by<T>(
    days: &BTreeMap<i32, T>,
    today: i32,
    ok: impl Fn(i32, &T) -> bool,
) -> (u32, u32) {
    let pass = |d: i32| days.get(&d).is_some_and(|v| ok(d, v));
    let mut longest = 0u32;
    let mut run = 0u32;
    let mut prev: Option<i32> = None;
    for (&d, v) in days.range(..=today) {
        if !ok(d, v) {
            run = 0;
            prev = None;
            continue;
        }
        run = if prev == Some(d - 1) { run + 1 } else { 1 };
        prev = Some(d);
        longest = longest.max(run);
    }
    let mut current = 0u32;
    let mut d = if pass(today) { today } else { today - 1 };
    while pass(d) {
        current += 1;
        d -= 1;
    }
    (current, longest)
}

/// Current and longest reading streaks for a map of `day_epoch -> seconds`.
pub fn read_streaks(day_secs: &BTreeMap<i32, f64>, today: i32, min_secs: f64) -> (u32, u32) {
    streaks_by(day_secs, today, |_, &secs| secs >= min_secs)
}

/// Totals for a single reading day or session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTotals {
    pub read_secs: f64,
    pub read_chars: u64,
    pub listen_secs: f64,
    pub listen_chars: u64,
    pub audio_secs: f64,
    pub audio_chars: u64,
}

impl SessionTotals {
    pub fn is_empty(&self) -> bool {
        self.read_secs <= 0.0
            && self.read_chars == 0
            && self.listen_secs <= 0.0
            && self.listen_chars == 0
            && self.audio_secs <= 0.0
            && self.audio_chars == 0
    }

    pub fn add(&mut self, other: &Self) {
        self.read_secs += other.read_secs;
        self.read_chars += other.read_chars;
        self.listen_secs += other.listen_secs;
        self.listen_chars += other.listen_chars;
        self.audio_secs += other.audio_secs;
        self.audio_chars += other.audio_chars;
    }
}

/// Positive monotonic delta applied when merging two versions of the same session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SessionDelta {
    pub read_secs: f64,
    pub read_chars: u64,
    pub listen_secs: f64,
    pub listen_chars: u64,
    pub audio_secs: f64,
    pub audio_chars: u64,
}

impl SessionDelta {
    pub fn is_significant(&self) -> bool {
        self.read_secs >= 0.5
            || self.read_chars > 0
            || self.listen_secs >= 0.5
            || self.listen_chars > 0
            || self.audio_secs >= 0.05
            || self.audio_chars > 0
    }
}

/// Compute the positive monotonic delta from `existing` to `incoming` and apply
/// it to `existing` if significant.
pub fn merge_session_totals(
    existing: &mut SessionTotals,
    incoming: &SessionTotals,
) -> SessionDelta {
    let delta = SessionDelta {
        read_secs: (incoming.read_secs - existing.read_secs).max(0.0),
        read_chars: incoming.read_chars.saturating_sub(existing.read_chars),
        listen_secs: (incoming.listen_secs - existing.listen_secs).max(0.0),
        listen_chars: incoming.listen_chars.saturating_sub(existing.listen_chars),
        audio_secs: (incoming.audio_secs - existing.audio_secs).max(0.0),
        audio_chars: incoming.audio_chars.saturating_sub(existing.audio_chars),
    };
    if delta.is_significant() {
        existing.read_secs += delta.read_secs;
        existing.read_chars += delta.read_chars;
        existing.listen_secs += delta.listen_secs;
        existing.listen_chars += delta.listen_chars;
        existing.audio_secs += delta.audio_secs;
        existing.audio_chars += delta.audio_chars;
    }
    delta
}

/// Whether `session` survives individual session discard tombstones and any
/// book or global reading-stats reset watermark.
pub fn session_survives_tombstones(session: &SyncSession, tombstones: &SyncTombstones) -> bool {
    if tombstones.is_session_deleted(&session.id) {
        return false;
    }
    let eff_book = tombstones
        .resolve_rekey_target(&session.book_id)
        .unwrap_or(&session.book_id);
    let cutoff = tombstones
        .session_cutoff_ms(&session.book_id)
        .max(tombstones.session_cutoff_ms(eff_book));
    if cutoff == 0 {
        true
    } else {
        session
            .ended_secs
            .max(session.started_secs)
            .saturating_mul(1000)
            > cutoff
    }
}

fn sync_session_empty(s: &SyncSession) -> bool {
    s.read_secs == 0
        && s.read_chars == 0
        && s.page_turns == 0
        && s.listen_secs == 0
        && s.listen_chars == 0
        && s.audio_chars == 0
        && s.audio_secs_ms == 0
}

/// Idempotently and monotonically merge `incoming` sync sessions into `existing`
/// by `id`, optionally filtering out sessions superseded by `tombstones`.
/// Returns the number of sessions inserted or updated.
pub fn merge_sync_sessions(
    existing: &mut Vec<SyncSession>,
    incoming: &[SyncSession],
    tombstones: Option<&SyncTombstones>,
) -> usize {
    let mut applied = 0usize;
    if let Some(t) = tombstones {
        let before = existing.len();
        existing.retain(|s| session_survives_tombstones(s, t));
        if existing.len() != before {
            applied += before - existing.len();
        }
        for s in existing.iter_mut() {
            if let Some(new_id) = t.resolve_rekey_target(&s.book_id) {
                s.book_id = new_id.to_owned();
                applied += 1;
            }
        }
    }
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (i, s) in existing.iter().enumerate() {
        index.entry(s.id.clone()).or_insert(i);
    }
    for s in incoming {
        if s.id.trim().is_empty() || sync_session_empty(s) {
            continue;
        }
        if let Some(t) = tombstones
            && !session_survives_tombstones(s, t)
        {
            continue;
        }
        let target_book_id = tombstones
            .and_then(|t| t.resolve_rekey_target(&s.book_id))
            .unwrap_or(&s.book_id);
        if let Some(&pos) = index.get(&s.id) {
            let cur = &mut existing[pos];
            let next_book_id = if cur.book_id != target_book_id
                && tombstones
                    .and_then(|t| t.resolve_rekey_target(&cur.book_id))
                    .is_some()
            {
                target_book_id.to_owned()
            } else {
                cur.book_id.clone()
            };
            let next_title = if cur.book_title.trim().is_empty() {
                s.book_title.clone()
            } else {
                cur.book_title.clone()
            };
            let next_lang = if cur.lang().is_zh() && !s.lang().is_zh() {
                s.lang()
            } else {
                cur.lang()
            };
            let next_start = match (cur.started_secs, s.started_secs) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            };
            let next_end = cur.ended_secs.max(s.ended_secs);
            let next_read_secs = cur.read_secs.max(s.read_secs);
            let next_read_chars = cur.read_chars.max(s.read_chars);
            let next_turns = cur.page_turns.max(s.page_turns);
            let next_listen_secs = cur.listen_secs.max(s.listen_secs);
            let next_listen_chars = cur.listen_chars.max(s.listen_chars);
            let next_audio_ms = cur.audio_secs_ms.max(s.audio_secs_ms);
            let next_audio_chars = cur.audio_chars.max(s.audio_chars);
            let next_start_bps = match (cur.start_progress_bps, s.start_progress_bps) {
                (Some(a), Some(b)) => {
                    if s.started_secs > 0
                        && (cur.started_secs == 0 || s.started_secs < cur.started_secs)
                    {
                        Some(b)
                    } else {
                        Some(a)
                    }
                }
                (a, b) => a.or(b),
            };
            let next_end_bps = match (cur.end_progress_bps, s.end_progress_bps) {
                (Some(a), Some(b)) => {
                    if s.ended_secs > cur.ended_secs || (s.ended_secs == cur.ended_secs && b > a) {
                        Some(b)
                    } else {
                        Some(a)
                    }
                }
                (a, b) => a.or(b),
            };
            let changed = next_book_id != cur.book_id
                || next_title != cur.book_title
                || next_lang != cur.lang()
                || next_start != cur.started_secs
                || next_end != cur.ended_secs
                || next_read_secs != cur.read_secs
                || next_read_chars != cur.read_chars
                || next_turns != cur.page_turns
                || next_listen_secs != cur.listen_secs
                || next_listen_chars != cur.listen_chars
                || next_audio_ms > cur.audio_secs_ms.saturating_add(50)
                || next_audio_chars != cur.audio_chars
                || next_start_bps != cur.start_progress_bps
                || next_end_bps != cur.end_progress_bps;
            if changed {
                cur.book_id = next_book_id;
                cur.book_title = next_title;
                cur.set_lang(next_lang);
                cur.started_secs = next_start;
                cur.ended_secs = next_end;
                cur.read_secs = next_read_secs;
                cur.read_chars = next_read_chars;
                cur.page_turns = next_turns;
                cur.listen_secs = next_listen_secs;
                cur.listen_chars = next_listen_chars;
                cur.audio_secs_ms = next_audio_ms;
                cur.audio_chars = next_audio_chars;
                cur.start_progress_bps = next_start_bps;
                cur.end_progress_bps = next_end_bps;
                applied += 1;
            }
        } else {
            let mut inserted = s.clone();
            if inserted.book_id != target_book_id {
                inserted.book_id = target_book_id.to_owned();
            }
            let pos = existing.len();
            existing.push(inserted);
            index.insert(s.id.clone(), pos);
            applied += 1;
        }
    }
    applied
}

/// Split an integer `total` across buckets proportionally to `weights`,
/// preserving the exact sum in the last bucket.
pub fn split_proportional(total: u64, weights: &[u64]) -> Vec<u64> {
    if weights.is_empty() {
        return Vec::new();
    }
    if total == 0 {
        return vec![0; weights.len()];
    }
    let total_w: f64 = weights.iter().map(|&w| w.max(1) as f64).sum();
    let mut out = vec![0u64; weights.len()];
    let mut assigned = 0u64;
    for i in 0..weights.len() - 1 {
        let frac = weights[i].max(1) as f64 / total_w;
        let v = ((total as f64 * frac) as u64).min(total - assigned);
        out[i] = v;
        assigned += v;
    }
    out[weights.len() - 1] = total.saturating_sub(assigned);
    out
}

// ---------------------------------------------------------------------------
// Hinnant civil-date calendar math (days since 1970-01-01)
// ---------------------------------------------------------------------------

/// Convert days since 1970-01-01 to `(year, month 1..=12, day 1..=31)`.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Convert `(year, month 1..=12, day 1..=31)` to days since 1970-01-01.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Format an epoch day as `"YYYY-MM-DD"`.
pub fn format_ymd(day: i32) -> String {
    let (y, m, d) = civil_from_days(i64::from(day));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parse `"YYYY-MM-DD"` into an epoch day, validating calendar bounds (e.g. rejects Feb 30).
pub fn parse_ymd(s: &str) -> Option<i32> {
    let mut parts = s.trim().split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let epoch = days_from_civil(y, i64::from(m), i64::from(d));
    if civil_from_days(epoch) != (y, m, d) {
        return None;
    }
    i32::try_from(epoch).ok()
}

// ---------------------------------------------------------------------------
// Shared display formatters
// ---------------------------------------------------------------------------

/// Format an integer with comma thousands separators (`12,480`).
pub fn format_int_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Format a reading duration (`0 min`, `<1 min`, `14 min`, `2 h`, `2 h 15 min`).
pub fn format_duration_hm(secs: f64) -> String {
    if secs < 1.0 {
        "0 min".to_owned()
    } else if secs < 60.0 {
        "<1 min".to_owned()
    } else {
        let total_mins = (secs / 60.0).round() as u64;
        let h = total_mins / 60;
        let m = total_mins % 60;
        if h == 0 {
            format!("{m} min")
        } else if m == 0 {
            format!("{h} h")
        } else {
            format!("{h} h {m} min")
        }
    }
}

/// Compact human-readable count for chart axis ticks (`950`, `1.2k`, `35k`, `1.4M`).
pub fn format_compact_count(v: f64) -> String {
    if v >= 999_500.0 {
        let m = v / 1_000_000.0;
        if m >= 10.0 {
            format!("{m:.0}M")
        } else {
            format!("{m:.1}M")
        }
    } else if v >= 999.5 {
        let k = v / 1_000.0;
        if k >= 10.0 {
            format!("{k:.0}k")
        } else {
            format!("{k:.1}k")
        }
    } else {
        format!("{:.0}", v.max(0.0))
    }
}

/// Human-readable byte size (`512 B`, `12.4 KB`, `3.2 MB`, `1.1 GB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// ---------------------------------------------------------------------------
// Daily goal & dated goal history
// ---------------------------------------------------------------------------

/// A daily goal, in force from `from_day` until the next change. `0` disables that target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Goal {
    pub from_day: i32,
    pub minutes: u32,
    pub chars: u64,
}

impl Goal {
    pub fn is_set(&self) -> bool {
        self.minutes > 0 || self.chars > 0
    }

    pub fn met_values(&self, read_secs: f64, read_chars: u64) -> bool {
        self.is_set() && read_secs >= f64::from(self.minutes) * 60.0 && read_chars >= self.chars
    }

    /// Progress toward the goal in `0.0..=1.0` (the minimum across enabled targets; `0.0` if unset).
    pub fn progress_values(&self, read_secs: f64, read_chars: u64) -> f32 {
        if !self.is_set() {
            return 0.0;
        }
        let mut p: f32 = 1.0;
        if self.minutes > 0 {
            p = p.min((read_secs / (f64::from(self.minutes) * 60.0)) as f32);
        }
        if self.chars > 0 {
            p = p.min(read_chars as f32 / self.chars as f32);
        }
        p.clamp(0.0, 1.0)
    }
}

/// The active goal from `goals` (oldest first) in force on `day`.
pub fn goal_in(goals: &[Goal], day: i32) -> Option<Goal> {
    goals
        .iter()
        .rev()
        .find(|g| g.from_day <= day)
        .copied()
        .filter(Goal::is_set)
}

/// Record a goal change effective from `today`; earlier days keep their historical goals.
pub fn record_goal_change(goals: &mut Vec<Goal>, today: i32, minutes: u32, chars: u64) {
    goals.retain(|g| g.from_day < today);
    let g = Goal {
        from_day: today,
        minutes,
        chars,
    };
    if goals.last().map(|l| (l.minutes, l.chars)) != Some((minutes, chars)) || goals.is_empty() {
        goals.push(g);
    }
}

// ---------------------------------------------------------------------------
// Option A idle-rewind reading session timer
// ---------------------------------------------------------------------------

/// Default maximum single-tick delta (`10 s`) for callers without an OS
/// foreground/background lifecycle hook (e.g. desktop OS sleep).
pub const DEFAULT_MAX_TICK_MS: u64 = 10_000;

/// Result of a single [`SessionTimerCore::tick`] step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerTickResult {
    pub active_ms: u64,
    pub listen_ms: u64,
    pub trimmed_now: bool,
    pub trimmed_ms: u64,
    pub idle_paused: bool,
    /// Milliseconds elapsed since `last_activity_ms` when `idle_paused` is true
    /// (zero while active). Lets callers rewind session `end` to the last real
    /// interaction and detect long away gaps across CPU sleep.
    pub idle_elapsed_ms: u64,
}

/// Pure monotonic reading session timer with Option A idle handling:
/// when the idle timeout elapses, pauses and rewinds ONLY the exact time
/// actually ticked since the last user interaction (never wall-clock time
/// across sleep, menus, or manual pauses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTimerCore {
    pub active_ms: u64,
    pub listen_ms: u64,
    pub last_tick_ms: u64,
    pub last_activity_ms: u64,
    pub idle_ticked_ms: u64,
    pub idle_paused: bool,
}

impl SessionTimerCore {
    pub fn new(initial_active_ms: u64, now_ms: u64) -> Self {
        Self {
            active_ms: initial_active_ms,
            listen_ms: 0,
            last_tick_ms: now_ms,
            last_activity_ms: now_ms,
            idle_ticked_ms: 0,
            idle_paused: false,
        }
    }

    pub fn note_activity(&mut self, now_ms: u64) {
        self.last_activity_ms = now_ms;
        self.idle_ticked_ms = 0;
        self.idle_paused = false;
    }

    pub fn resume_clock(&mut self, now_ms: u64) {
        self.last_tick_ms = now_ms;
        self.last_activity_ms = now_ms;
        self.idle_ticked_ms = 0;
        self.idle_paused = false;
    }

    pub fn reset(&mut self, now_ms: u64) {
        *self = Self::new(0, now_ms);
    }

    pub fn restore_ms(&mut self, saved_active_ms: u64, now_ms: u64) {
        self.active_ms = saved_active_ms;
        self.last_tick_ms = now_ms;
        self.last_activity_ms = now_ms;
        self.idle_ticked_ms = 0;
        self.idle_paused = false;
    }

    /// Advance the timer to `now_ms`. `idle_mins == 0` disables idle pause.
    /// Gaps of [`DEFAULT_MAX_TICK_MS`] or longer without ticking are treated as
    /// OS sleep and not added to active time.
    pub fn tick(
        &mut self,
        now_ms: u64,
        menus_or_paused: bool,
        tts_playing: bool,
        idle_mins: u32,
    ) -> TimerTickResult {
        self.tick_with_max_dt(
            now_ms,
            menus_or_paused,
            tts_playing,
            idle_mins,
            DEFAULT_MAX_TICK_MS,
        )
    }

    /// Advance a foreground-lifecycle-managed timer (e.g. Android inside
    /// `repeatOnLifecycle(RESUMED)`, where `ON_PAUSE` stops ticking and
    /// `ON_RESUME` calls [`Self::resume_clock`]). Allows tick gaps shorter than
    /// the idle timeout so e-ink CPU suspension or timer throttling between
    /// page turns does not discard active reading time; if `idle_mins` elapses
    /// without interaction, Option A still rewinds the idle period cleanly.
    pub fn tick_foreground(
        &mut self,
        now_ms: u64,
        menus_or_paused: bool,
        tts_playing: bool,
        idle_mins: u32,
    ) -> TimerTickResult {
        let max_dt_ms = if idle_mins > 0 {
            u64::from(idle_mins).saturating_mul(60_000)
        } else {
            u64::MAX
        };
        self.tick_with_max_dt(now_ms, menus_or_paused, tts_playing, idle_mins, max_dt_ms)
    }

    /// Catch up a running foreground timer on user interaction (`turnPage`,
    /// word lookup, scroll, etc.) before clearing idle state. Returns the tick
    /// result from right before the interaction cleared `idle_paused`.
    pub fn note_activity_while_running(&mut self, now_ms: u64, idle_mins: u32) -> TimerTickResult {
        let res = self.tick_foreground(now_ms, false, false, idle_mins);
        self.note_activity(now_ms);
        res
    }

    pub fn tick_with_max_dt(
        &mut self,
        now_ms: u64,
        menus_or_paused: bool,
        tts_playing: bool,
        idle_mins: u32,
        max_dt_ms: u64,
    ) -> TimerTickResult {
        let dt = now_ms.saturating_sub(self.last_tick_ms);
        self.last_tick_ms = now_ms;
        let valid_dt = if dt > 0 && dt < max_dt_ms { dt } else { 0 };

        if tts_playing {
            self.listen_ms = self.listen_ms.saturating_add(valid_dt);
            self.last_activity_ms = now_ms;
            self.idle_ticked_ms = 0;
            self.idle_paused = false;
            return TimerTickResult {
                active_ms: self.active_ms,
                listen_ms: self.listen_ms,
                trimmed_now: false,
                trimmed_ms: 0,
                idle_paused: false,
                idle_elapsed_ms: 0,
            };
        }

        if menus_or_paused {
            self.last_activity_ms = now_ms;
            self.idle_ticked_ms = 0;
            return TimerTickResult {
                active_ms: self.active_ms,
                listen_ms: self.listen_ms,
                trimmed_now: false,
                trimmed_ms: 0,
                idle_paused: self.idle_paused,
                idle_elapsed_ms: 0,
            };
        }

        let idle_ms = u64::from(idle_mins).saturating_mul(60_000);
        if idle_ms == 0 && self.idle_paused {
            self.idle_paused = false;
            self.idle_ticked_ms = 0;
            self.last_activity_ms = now_ms;
        }
        let since_activity = now_ms.saturating_sub(self.last_activity_ms);
        if !self.idle_paused && idle_ms > 0 && since_activity >= idle_ms {
            self.idle_paused = true;
            let trim = self.idle_ticked_ms.min(self.active_ms);
            self.active_ms = self.active_ms.saturating_sub(trim);
            self.idle_ticked_ms = 0;
            return TimerTickResult {
                active_ms: self.active_ms,
                listen_ms: self.listen_ms,
                trimmed_now: true,
                trimmed_ms: trim,
                idle_paused: true,
                idle_elapsed_ms: since_activity,
            };
        }

        if !self.idle_paused && valid_dt > 0 {
            self.active_ms = self.active_ms.saturating_add(valid_dt);
            self.idle_ticked_ms = self.idle_ticked_ms.saturating_add(valid_dt);
        }

        TimerTickResult {
            active_ms: self.active_ms,
            listen_ms: self.listen_ms,
            trimmed_now: false,
            trimmed_ms: 0,
            idle_paused: self.idle_paused,
            idle_elapsed_ms: if self.idle_paused { since_activity } else { 0 },
        }
    }
}

/// Pure Option A idle-rewind step in floating-point seconds, for callers (like
/// desktop `ReaderSessionTimer`) that track `Instant` deltas directly.
/// Returns `(reset_activity, trimmed_now)`.
#[allow(clippy::too_many_arguments)]
pub fn tick_option_a_secs(
    active_secs: &mut f64,
    listen_secs: &mut f64,
    idle_ticked_secs: &mut f64,
    idle_paused: &mut bool,
    dt_secs: f64,
    since_activity_secs: f64,
    menus_or_paused: bool,
    tts_playing: bool,
    idle_mins: u32,
) -> (bool, bool) {
    let valid_dt = dt_secs > 0.0 && dt_secs < 10.0;
    if tts_playing {
        if valid_dt {
            *listen_secs += dt_secs;
        }
        *idle_ticked_secs = 0.0;
        *idle_paused = false;
        return (true, false);
    }
    if menus_or_paused {
        *idle_ticked_secs = 0.0;
        return (true, false);
    }
    let mut trimmed = false;
    if idle_mins == 0 && *idle_paused {
        *idle_paused = false;
        *idle_ticked_secs = 0.0;
    }
    if !*idle_paused && idle_mins > 0 && since_activity_secs >= f64::from(idle_mins) * 60.0 {
        *idle_paused = true;
        let trim = idle_ticked_secs.min(*active_secs);
        *active_secs = (*active_secs - trim).max(0.0);
        *idle_ticked_secs = 0.0;
        trimmed = true;
    }
    if !*idle_paused && valid_dt {
        *active_secs += dt_secs;
        *idle_ticked_secs += dt_secs;
    }
    (false, trimmed)
}

// ---------------------------------------------------------------------------
// Chart & activity data-prep helpers
// ---------------------------------------------------------------------------

/// Activity heatmap intensity level `0..=4` using [`HEATMAP_MINS`] (`15`, `35`, `75` min).
pub fn heatmap_level(secs: f64, chars: u64) -> u8 {
    let mins = secs / 60.0;
    if mins < 1.0 && chars == 0 {
        0
    } else if mins < f64::from(HEATMAP_MINS[0]) {
        1
    } else if mins < f64::from(HEATMAP_MINS[1]) {
        2
    } else if mins < f64::from(HEATMAP_MINS[2]) {
        3
    } else {
        4
    }
}

/// Compute clean, round Y-axis tick values up to `max_val`.
pub fn nice_y_ticks(max_val: f64) -> (f64, Vec<f64>) {
    if max_val <= 0.0 || !max_val.is_finite() {
        return (1.0, vec![0.0, 1.0]);
    }
    let raw_step = max_val / 4.0;
    let mag = 10.0_f64.powf(raw_step.log10().floor());
    let norm = raw_step / mag;
    let step = if norm <= 1.0 {
        1.0 * mag
    } else if norm <= 2.0 {
        2.0 * mag
    } else if norm <= 2.5 {
        2.5 * mag
    } else if norm <= 5.0 {
        5.0 * mag
    } else {
        10.0 * mag
    };
    let top = (max_val / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut v = 0.0;
    while v <= top + step * 0.01 {
        ticks.push(v);
        v += step;
    }
    (top.max(max_val), ticks)
}

/// Pack inclusive `(start_day, end_day)` spans into non-overlapping timeline rows.
/// Returns a list of rows, each containing the original indices into `spans`.
pub fn pack_inclusive_spans(spans: &[(i32, i32)]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].0, spans[i].1));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row_ends: Vec<i32> = Vec::new();
    for idx in order {
        let (s, e) = spans[idx];
        if let Some(r) = row_ends.iter().position(|&end| s > end) {
            rows[r].push(idx);
            row_ends[r] = e;
        } else {
            rows.push(vec![idx]);
            row_ends.push(e);
        }
    }
    rows
}

/// Short book title for chart callouts: 16-char cap with `…`, wrapped in `《…》` for Chinese.
pub fn short_book_title(title: &str, lang: Lang) -> String {
    let raw = title.trim();
    let base = if raw.is_empty() { "?" } else { raw };
    let chars: Vec<char> = base.chars().collect();
    let short = if chars.len() > 16 {
        let prefix: String = chars[..15].iter().collect();
        format!("{prefix}…")
    } else {
        base.to_owned()
    };
    if lang.is_zh() {
        format!("《{short}》")
    } else {
        short
    }
}

/// Cumulative whole-character allocation of `extra` characters across inclusive
/// `[start, end]` up to `exclusive` day, putting any remainder on the earliest days.
pub fn dated_book_through(start: i32, end: i32, extra: u64, exclusive: i32) -> u64 {
    if extra == 0 || start > end {
        return 0;
    }
    let n = (i64::from(end) - i64::from(start) + 1) as u64;
    let clamped = i64::from(exclusive).clamp(i64::from(start), i64::from(end) + 1);
    let days = (clamped - i64::from(start)) as u64;
    days * (extra / n) + days.min(extra % n)
}

// ---------------------------------------------------------------------------
// Reading session summary & 15-minute proximity merging
// ---------------------------------------------------------------------------

/// Input record for [`merge_nearby_sessions`] (one raw stored session segment).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawBookSession {
    /// Stable session ID (or synthesized legacy key) for removing this segment.
    pub id: String,
    pub start_secs: u64,
    pub end_secs: u64,
    pub totals: SessionTotals,
    pub page_turns: u32,
    pub start_progress: Option<f32>,
    pub end_progress: Option<f32>,
}

/// One or more nearby sessions of the same book merged into a single reading sitting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergedBookSession {
    /// Individual session IDs combined into this row (chronological order).
    pub session_ids: Vec<String>,
    pub start_secs: u64,
    pub end_secs: u64,
    pub segment_count: u32,
    pub totals: SessionTotals,
    pub page_turns: u32,
    pub start_progress: Option<f32>,
    pub end_progress: Option<f32>,
}

/// Effective reading duration for a session, folding listening time in when `goal_listening` is enabled.
pub fn session_effective_secs(totals: &SessionTotals, goal_listening: bool) -> f64 {
    if goal_listening {
        totals.read_secs.max(0.0) + totals.listen_secs.max(0.0)
    } else {
        totals.read_secs.max(0.0)
    }
}

/// Effective character/word count for a session, folding listening chars in when `goal_listening` is enabled.
pub fn session_effective_chars(totals: &SessionTotals, goal_listening: bool) -> u64 {
    if goal_listening {
        totals.read_chars.saturating_add(totals.listen_chars)
    } else {
        totals.read_chars
    }
}

/// Whether an ended session should automatically open the reading session summary popup
/// (strictly more than 5 minutes of effective reading time).
pub fn should_show_session_summary(totals: &SessionTotals, goal_listening: bool) -> bool {
    session_effective_secs(totals, goal_listening) > SESSION_SUMMARY_MIN_SECS
}

/// Reading speed (characters/syllables/words per minute) for a single or merged session.
pub fn session_speed_cpm(totals: &SessionTotals, speed_audio: bool) -> Option<f64> {
    let (chars, secs) = if speed_audio {
        (
            totals.read_chars.saturating_add(totals.audio_chars),
            totals.read_secs.max(0.0) + totals.audio_secs.max(0.0),
        )
    } else {
        (totals.read_chars, totals.read_secs.max(0.0))
    };
    speed_cpm(chars, secs, SESSION_SPEED_MIN_SECS)
}

fn raw_session_empty(s: &RawBookSession) -> bool {
    s.totals.read_secs < 1.0
        && s.totals.read_chars == 0
        && s.totals.listen_secs < 1.0
        && s.totals.listen_chars == 0
        && s.totals.audio_chars == 0
}

/// Merge consecutive sessions of the same book whose gap (`next.start - cur.end`) is
/// strictly less than `max_gap_secs` (typically [`SESSION_MERGE_GAP_SECS`] = 15 minutes).
/// When `max_gap_secs == 0`, merging is disabled and each non-empty session is returned
/// individually. Returns sessions sorted newest-first.
pub fn merge_nearby_sessions(
    sessions: &[RawBookSession],
    max_gap_secs: u64,
) -> Vec<MergedBookSession> {
    let mut items: Vec<RawBookSession> = sessions
        .iter()
        .filter(|s| !raw_session_empty(s))
        .cloned()
        .map(|mut s| {
            s.end_secs = s.end_secs.max(s.start_secs);
            s
        })
        .collect();
    if items.is_empty() {
        return Vec::new();
    }
    items.sort_by(|a, b| {
        (a.start_secs, a.end_secs)
            .cmp(&(b.start_secs, b.end_secs))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut merged: Vec<MergedBookSession> = Vec::with_capacity(items.len());
    for s in items {
        let should_merge = max_gap_secs > 0
            && merged.last().is_some_and(|cur| {
                cur.start_secs > 0
                    && s.start_secs > 0
                    && s.start_secs.saturating_sub(cur.end_secs) < max_gap_secs
            });
        if should_merge {
            let cur = merged.last_mut().expect("checked above");
            if !s.id.is_empty() {
                cur.session_ids.push(s.id);
            }
            cur.end_secs = cur.end_secs.max(s.end_secs);
            cur.segment_count = cur.segment_count.saturating_add(1);
            cur.totals.add(&s.totals);
            cur.page_turns = cur.page_turns.saturating_add(s.page_turns);
            if cur.start_progress.is_none() {
                cur.start_progress = s.start_progress;
            }
            if s.end_progress.is_some() {
                cur.end_progress = s.end_progress;
            }
        } else {
            let session_ids = if s.id.is_empty() {
                Vec::new()
            } else {
                vec![s.id]
            };
            merged.push(MergedBookSession {
                session_ids,
                start_secs: s.start_secs,
                end_secs: s.end_secs,
                segment_count: 1,
                totals: s.totals,
                page_turns: s.page_turns,
                start_progress: s.start_progress,
                end_progress: s.end_progress,
            });
        }
    }
    merged.reverse();
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_chars_by_language() {
        assert_eq!(count_chars("你好，世界！abc 123", Lang::Zh), 4);
        assert_eq!(count_chars("안녕하세요! 123", Lang::Ko), 5);
        // Standalone Hangul Jamo should not count as syllables.
        assert_eq!(count_chars("ㄱㄴㄷ가나", Lang::Ko), 2);
        assert_eq!(count_chars("日本語のテスト。", Lang::Ja), 7);
    }

    #[test]
    fn streaks_and_speed_match_rules() {
        let days = BTreeMap::from([(10, 60.0), (11, 120.0), (12, 30.0), (13, 65.0), (14, 90.0)]);
        assert_eq!(read_streaks(&days, 14, DAY_READ_SECS), (2, 2));
        // Today (15) has no reading yet: yesterday (14) keeps current streak alive.
        assert_eq!(read_streaks(&days, 15, DAY_READ_SECS), (2, 2));
        // Two days later (16): current streak resets to 0.
        assert_eq!(read_streaks(&days, 16, DAY_READ_SECS), (0, 2));

        assert_eq!(speed_cpm(300, 60.0, 60.0), Some(300.0));
        assert_eq!(speed_cpm(300, 59.9, 60.0), None);
        assert_eq!(speed_cpm(0, 120.0, 60.0), None);
    }

    #[test]
    fn monotonic_session_merge_is_idempotent_and_respects_tombstones() {
        let book = "ab".repeat(32);
        let s1 = SyncSession {
            id: "sess-1".into(),
            book_id: book.clone(),
            book_title: String::new(),
            korean: false,
            lang: Some(Lang::Zh),
            day_epoch: 20_000,
            started_secs: 1000,
            ended_secs: 1100,
            read_secs: 90,
            read_chars: 400,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 3,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: Some(1_000),
            end_progress_bps: Some(1_200),
        };
        let mut local = vec![s1.clone()];
        assert_eq!(
            merge_sync_sessions(&mut local, std::slice::from_ref(&s1), None),
            0
        );

        let updated = SyncSession {
            book_title: "雾渡".into(),
            ended_secs: 1200,
            read_secs: 150,
            read_chars: 700,
            page_turns: 5,
            end_progress_bps: Some(1_550),
            ..s1.clone()
        };
        assert_eq!(
            merge_sync_sessions(&mut local, std::slice::from_ref(&updated), None),
            1
        );
        assert_eq!(local[0].book_title, "雾渡");
        assert_eq!(local[0].read_secs, 150);
        assert_eq!(local[0].read_chars, 700);
        assert_eq!(local[0].start_progress_bps, Some(1_000));
        assert_eq!(local[0].end_progress_bps, Some(1_550));
        assert_eq!(merge_sync_sessions(&mut local, &[updated], None), 0);

        let mut tomb = SyncTombstones::default();
        tomb.book_resets.insert(book.clone(), 1_600_000);
        let kept = SyncSession {
            id: "sess-new".into(),
            started_secs: 1700,
            ended_secs: 1800,
            ..s1.clone()
        };
        let mut local_after = vec![kept];
        let stale = SyncSession {
            id: "sess-old".into(),
            ended_secs: 1500,
            ..s1.clone()
        };
        assert_eq!(
            merge_sync_sessions(&mut local_after, &[stale], Some(&tomb)),
            0
        );
        assert_eq!(local_after.len(), 1);

        // Single discarded session tombstone removes existing & ignores incoming.
        tomb.deleted_sessions.insert("sess-new".into(), 2_000_000);
        assert_eq!(merge_sync_sessions(&mut local_after, &[], Some(&tomb)), 1);
        assert!(local_after.is_empty());

        // Rekeyed book remaps incoming & existing sessions onto the new book ID without duplication.
        let new_book = "cd".repeat(32);
        let mut rekey_tomb = SyncTombstones::default();
        rekey_tomb.rekeyed_books.insert(
            book.clone(),
            hanstat_sync::lan::RekeyTombstone {
                new_id: new_book.clone(),
                at: 3_000_000,
            },
        );
        let mut rekeyed_local = vec![SyncSession {
            id: "sess-rk".into(),
            book_id: book,
            ..s1
        }];
        let inc_new = SyncSession {
            id: "sess-rk".into(),
            book_id: new_book.clone(),
            read_secs: 120,
            ..rekeyed_local[0].clone()
        };
        assert!(merge_sync_sessions(&mut rekeyed_local, &[inc_new], Some(&rekey_tomb)) > 0);
        assert_eq!(rekeyed_local.len(), 1);
        assert_eq!(rekeyed_local[0].book_id, new_book);
        assert_eq!(rekeyed_local[0].read_secs, 120);
    }

    #[test]
    fn proportional_split_preserves_total() {
        let parts = split_proportional(101, &[1, 1, 1]);
        assert_eq!(parts.iter().sum::<u64>(), 101);
        assert_eq!(parts, vec![33, 33, 35]);
    }

    #[test]
    fn civil_date_round_trip_and_validation() {
        let day = days_from_civil(2026, 4, 15) as i32;
        assert_eq!(format_ymd(day), "2026-04-15");
        assert_eq!(parse_ymd("2026-04-15"), Some(day));
        assert_eq!(parse_ymd("2026-02-30"), None);
        assert_eq!(
            parse_ymd("2024-02-29"),
            Some(days_from_civil(2024, 2, 29) as i32)
        );
        assert_eq!(parse_ymd("2025-02-29"), None);
    }

    #[test]
    fn goal_history_and_progress_rules() {
        let mut goals = Vec::new();
        record_goal_change(&mut goals, 100, 30, 5000);
        record_goal_change(&mut goals, 105, 20, 0);
        assert_eq!(goal_in(&goals, 99), None);
        let g100 = goal_in(&goals, 100).unwrap();
        assert!(g100.met_values(1800.0, 5000));
        assert!(!g100.met_values(1800.0, 4999));
        assert!((g100.progress_values(1800.0, 2500) - 0.5).abs() < 1e-5);
        assert_eq!(goal_in(&goals, 105).unwrap().minutes, 20);
        let unset = Goal {
            from_day: 0,
            minutes: 0,
            chars: 0,
        };
        assert_eq!(unset.progress_values(3600.0, 10_000), 0.0);
        assert!(!unset.met_values(3600.0, 10_000));
    }

    #[test]
    fn session_timer_option_a_rewinds_only_idle_ticked_time() {
        let mut t = SessionTimerCore::new(0, 0);
        // Active reading for 10 seconds with interaction at 10s
        for s in 1..=10 {
            t.tick(s * 1_000, false, false, 1);
        }
        assert_eq!(t.active_ms, 10_000);
        t.note_activity(10_000);
        // Tick 59 seconds without interaction
        for s in 11..=69 {
            t.tick(s * 1_000, false, false, 1);
        }
        assert_eq!(t.active_ms, 69_000);
        // At 70s (60s since last activity), idle triggers and trims only the 59s ticked while idle
        let res = t.tick(70_000, false, false, 1);
        assert!(res.trimmed_now);
        assert!(res.idle_paused);
        assert_eq!(res.active_ms, 10_000);
        assert_eq!(res.idle_elapsed_ms, 60_000);
    }

    #[test]
    fn foreground_timer_preserves_eink_cpu_sleep_reading_and_still_trims_real_idle() {
        let mut t = SessionTimerCore::new(0, 0);
        // Simulate Boox e-ink reading: 5 normal 1s ticks, then 25s CPU suspend while reading
        // a page, then user turns the page at t=30s (repeated across 6 pages = 3 full minutes).
        let mut now = 0u64;
        for _page in 0..6 {
            for _ in 0..5 {
                now += 1_000;
                let r = t.tick_foreground(now, false, false, 10);
                assert!(!r.idle_paused);
            }
            now += 25_000;
            let r = t.note_activity_while_running(now, 10);
            assert!(!r.idle_paused);
            assert!(!r.trimmed_now);
        }
        assert_eq!(t.active_ms, 180_000);

        // If CPU suspends for 30s and wakes without user interaction, then the user stays away
        // past the 10-minute idle threshold, Option A rewinds the entire idle period (including
        // the 30s gap) back to the 180s of real reading.
        now += 30_000;
        let mid = t.tick_foreground(now, false, false, 10);
        assert!(!mid.idle_paused);
        assert_eq!(mid.active_ms, 210_000);

        now += 570_000; // total 600s since last interaction at 180s
        let idle = t.tick_foreground(now, false, false, 10);
        assert!(idle.trimmed_now);
        assert!(idle.idle_paused);
        assert_eq!(idle.trimmed_ms, 30_000);
        assert_eq!(idle.idle_elapsed_ms, 600_000);
        assert_eq!(idle.active_ms, 180_000);

        // If CPU suspends for 15 minutes right after 5s of ticks and user finally taps to wake:
        // note_activity_while_running must trim the 5s, NOT credit the 15-minute gap, and report
        // idle_paused + idle_elapsed_ms so the host can rewind ended_ms / roll over the session.
        t.note_activity(now);
        for _ in 0..5 {
            now += 1_000;
            t.tick_foreground(now, false, false, 10);
        }
        assert_eq!(t.active_ms, 185_000);
        now += 900_000;
        let wake = t.note_activity_while_running(now, 10);
        assert!(wake.trimmed_now);
        assert!(wake.idle_paused);
        assert_eq!(wake.trimmed_ms, 5_000);
        assert_eq!(wake.idle_elapsed_ms, 905_000);
        assert_eq!(wake.active_ms, 180_000);
        assert!(
            !t.idle_paused,
            "interaction cleared idle_paused for new reading"
        );
    }

    #[test]
    fn chart_helpers_and_dated_book_spread() {
        assert_eq!(heatmap_level(0.0, 0), 0);
        assert_eq!(heatmap_level(60.0, 100), 1);
        assert_eq!(heatmap_level(20.0 * 60.0, 100), 2);
        assert_eq!(heatmap_level(40.0 * 60.0, 100), 3);
        assert_eq!(heatmap_level(80.0 * 60.0, 100), 4);
        assert_eq!(
            pack_inclusive_spans(&[(1, 3), (3, 3), (4, 5)]),
            vec![vec![0, 2], vec![1]]
        );
        assert_eq!(short_book_title("红楼梦", Lang::Zh), "《红楼梦》");
        assert_eq!(short_book_title("소설", Lang::Ko), "소설");
        assert_eq!(
            short_book_title("吾輩は猫である", Lang::Ja),
            "吾輩は猫である"
        );
        assert_eq!(short_book_title("Moby-Dick", Lang::En), "Moby-Dick");
        assert_eq!(dated_book_through(10, 12, 10, 11), 4);
        assert_eq!(dated_book_through(10, 12, 10, 12), 7);
        assert_eq!(dated_book_through(10, 12, 10, 13), 10);
        assert_eq!(format_int_commas(12_480), "12,480");
        assert_eq!(format_duration_hm(45.0), "<1 min");
        assert_eq!(format_duration_hm(3660.0), "1 h 1 min");
        assert_eq!(format_compact_count(12_400.0), "12k");
        assert_eq!(format_bytes(1536), "1.5 KB");
    }

    #[test]
    fn session_summary_threshold_respects_five_mins_and_listening_setting() {
        let exactly_five = SessionTotals {
            read_secs: 300.0,
            read_chars: 1_200,
            ..Default::default()
        };
        assert!(!should_show_session_summary(&exactly_five, false));
        assert!(!should_show_session_summary(&exactly_five, true));

        let over_five = SessionTotals {
            read_secs: 301.0,
            read_chars: 1_200,
            ..Default::default()
        };
        assert!(should_show_session_summary(&over_five, false));

        let mixed = SessionTotals {
            read_secs: 180.0,
            listen_secs: 180.0,
            ..Default::default()
        };
        assert!(!should_show_session_summary(&mixed, false));
        assert!(should_show_session_summary(&mixed, true));
    }

    #[test]
    fn merge_nearby_sessions_combines_under_15m_gaps_and_orders_newest_first() {
        let mk = |id: &str,
                  start: u64,
                  end: u64,
                  secs: f64,
                  chars: u64,
                  sp: Option<f32>,
                  ep: Option<f32>| {
            RawBookSession {
                id: id.to_owned(),
                start_secs: start,
                end_secs: end,
                totals: SessionTotals {
                    read_secs: secs,
                    read_chars: chars,
                    ..Default::default()
                },
                page_turns: 4,
                start_progress: sp,
                end_progress: ep,
            }
        };
        let input = vec![
            // Out-of-order newer sitting (gap = 900s = exactly 15m after chain -> stays separate)
            mk(
                "s-new",
                10_000 + 600 + 899 + 600 + 900,
                10_000 + 600 + 899 + 600 + 900 + 400,
                400.0,
                1_500,
                Some(0.40),
                Some(0.45),
            ),
            // Earlier sitting, 2nd segment (gap = 899s < 900s -> merges with 1st)
            mk(
                "s-2",
                10_000 + 600 + 899,
                10_000 + 600 + 899 + 600,
                500.0,
                2_000,
                Some(0.25),
                Some(0.32),
            ),
            // Earlier sitting, 1st segment + day-boundary 0s split
            mk(
                "s-1a",
                10_000,
                10_000 + 300,
                300.0,
                1_000,
                Some(0.10),
                Some(0.16),
            ),
            mk(
                "s-1b",
                10_000 + 300,
                10_000 + 600,
                250.0,
                900,
                None,
                Some(0.21),
            ),
            // Empty session ignored
            mk("s-empty", 5_000, 5_000, 0.0, 0, None, None),
        ];

        let merged = merge_nearby_sessions(&input, SESSION_MERGE_GAP_SECS);
        assert_eq!(merged.len(), 2);

        // Newest first
        assert_eq!(merged[0].segment_count, 1);
        assert_eq!(merged[0].session_ids, vec!["s-new"]);
        assert_eq!(merged[0].totals.read_secs, 400.0);
        assert_eq!(merged[0].start_progress, Some(0.40));
        assert_eq!(merged[0].end_progress, Some(0.45));

        // 3 chained segments merged into one sitting
        assert_eq!(merged[1].segment_count, 3);
        assert_eq!(merged[1].session_ids, vec!["s-1a", "s-1b", "s-2"]);
        assert_eq!(merged[1].start_secs, 10_000);
        assert_eq!(merged[1].end_secs, 10_000 + 600 + 899 + 600);
        assert_eq!(merged[1].totals.read_secs, 1_050.0);
        assert_eq!(merged[1].totals.read_chars, 3_900);
        assert_eq!(merged[1].page_turns, 12);
        assert_eq!(merged[1].start_progress, Some(0.10));
        assert_eq!(merged[1].end_progress, Some(0.32));
    }

    #[test]
    fn merge_nearby_sessions_zero_disables_merging_and_custom_gaps_apply() {
        let mk = |id: &str, start: u64, end: u64| RawBookSession {
            id: id.to_owned(),
            start_secs: start,
            end_secs: end,
            totals: SessionTotals {
                read_secs: (end - start) as f64,
                read_chars: 1_000,
                ..Default::default()
            },
            page_turns: 2,
            start_progress: Some(0.1),
            end_progress: Some(0.2),
        };
        // s1 and s2 touch (0s gap); s3 is 20 minutes (1200s) after s2.
        let input = vec![
            mk("s1", 10_000, 10_300),
            mk("s2", 10_300, 10_600),
            mk("s3", 10_600 + 1_200, 10_600 + 1_500),
        ];

        // 0 disables merging completely, even for touching sessions.
        let off = merge_nearby_sessions(&input, 0);
        assert_eq!(off.len(), 3);
        assert_eq!(off[0].session_ids, vec!["s3"]);
        assert_eq!(off[1].session_ids, vec!["s2"]);
        assert_eq!(off[2].session_ids, vec!["s1"]);
        assert!(off.iter().all(|m| m.segment_count == 1));

        // 30-minute gap merges all three into one sitting.
        let wide = merge_nearby_sessions(&input, 30 * 60);
        assert_eq!(wide.len(), 1);
        assert_eq!(wide[0].segment_count, 3);
        assert_eq!(wide[0].session_ids, vec!["s1", "s2", "s3"]);

        // Exact 20-minute gap stays separate (strictly less than).
        let exact = merge_nearby_sessions(&input, 20 * 60);
        assert_eq!(exact.len(), 2);
        assert_eq!(exact[0].session_ids, vec!["s3"]);
        assert_eq!(exact[1].session_ids, vec!["s1", "s2"]);
    }

    #[test]
    fn idle_zero_disables_idle_pause_and_preserves_foreground_time() {
        let mut t = SessionTimerCore::new(0, 0);
        // 30 minutes of foreground reading with throttled 90s ticks and no input: never idles or trims.
        let mut now = 0u64;
        for _ in 0..20 {
            now += 90_000;
            let r = t.tick_foreground(now, false, false, 0);
            assert!(!r.idle_paused);
            assert!(!r.trimmed_now);
        }
        assert_eq!(t.active_ms, 20 * 90_000);

        // If already idle-paused and user disables idle pause (0), ticking clears idle_paused.
        let r_idle = t.tick_foreground(now + 600_000, false, false, 1);
        assert!(r_idle.idle_paused);
        let r_off = t.tick_foreground(now + 601_000, false, false, 0);
        assert!(!r_off.idle_paused);
        assert_eq!(r_off.active_ms, r_idle.active_ms + 1_000);

        // Desktop Option A helper also respects idle_mins == 0 and clears idle_paused.
        let (mut active, mut listen, mut idle_ticked, mut idle_paused) = (100.0, 0.0, 50.0, true);
        let (_, trimmed) = tick_option_a_secs(
            &mut active,
            &mut listen,
            &mut idle_ticked,
            &mut idle_paused,
            1.0,
            3_600.0,
            false,
            false,
            0,
        );
        assert!(!trimmed);
        assert!(!idle_paused);
        assert_eq!(active, 101.0);
    }

    #[test]
    fn tracker_sync_settings_defaults_summary_popup_true_for_legacy_json() {
        let legacy: hanstat_sync::lan::TrackerSyncSettings = serde_json::from_str(
            r#"{"daily_goal_minutes":30,"daily_goal_chars":0,"idle_minutes":10,"day_start_hour":4,"auto_start":true,"goal_listening":false,"speed_audio":false}"#,
        )
        .unwrap();
        assert!(legacy.session_summary_popup);
        assert_eq!(legacy.idle_minutes, 10);
        assert_eq!(legacy.session_merge_gap_minutes, None);

        let disabled: hanstat_sync::lan::TrackerSyncSettings =
            serde_json::from_str(r#"{"daily_goal_minutes":30,"session_summary_popup":false}"#)
                .unwrap();
        assert!(!disabled.session_summary_popup);
        assert_eq!(disabled.idle_minutes, 10);
        assert_eq!(disabled.session_merge_gap_minutes, None);

        let explicit_off: hanstat_sync::lan::TrackerSyncSettings = serde_json::from_str(
            r#"{"daily_goal_minutes":30,"idle_minutes":0,"session_merge_gap_minutes":0}"#,
        )
        .unwrap();
        assert_eq!(explicit_off.idle_minutes, 0);
        assert_eq!(explicit_off.session_merge_gap_minutes, Some(0));
    }
}

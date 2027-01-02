//! Reading stats: time and Chinese characters read in the reader, per book
//! and per local day, kept in `reading-stats.sqlite` in the app's folder.
//!
//! The reader's tracker (`reader/tracker.rs`) writes them; the reader's
//! stats panel, the Library's book view and Library Stats read them. One
//! copy lives in memory ([`with`], [`edit`]); [`revision`] changes with
//! every change, so views build their summaries again only then. [`save`]
//! writes the books that changed, in one transaction, off the UI thread.
//!
//! Days are local days that start at [`TrackerSettings::day_start_hour`]:
//! the local offset comes from the OS, through functions declared here, so
//! no dependency (and no feature of one) is added.

use hanstat_reading_core::lang::{Lang, PerLang};
use hanstat_reading_core::reminders::{
    self, Every as ReminderEvery, Kind as ReminderKind, ReminderCat,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard};

const DB_FILE: &str = "reading-stats.sqlite";
/// What builds before the database saved; read once if there is no database.
const OLD_JSON: &str = "reading-stats.json";
/// Days whose reading counts toward the measured speed.
pub const SPEED_DAYS: i32 = hanstat_stats::stats::SPEED_DAYS;
/// Reading time a speed needs before it is shown or used.
pub const MIN_SPEED_SECS: f64 = hanstat_stats::stats::MIN_SPEED_SECS;
/// Reading a day needs to count as a day read.
pub const DAY_READ_SECS: f64 = hanstat_stats::stats::DAY_READ_SECS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackerSettings {
    /// Start timing when a book opens; otherwise wait for P.
    pub auto_start: bool,
    /// Pause after this many minutes with no input (`0` disables idle pause, max `60`).
    pub idle_mins: u32,
    /// The local hour a new day begins.
    pub day_start_hour: u32,
    /// First day of the week (`0 = Monday .. 6 = Sunday`).
    #[serde(default)]
    pub week_start_day: u8,
    /// Show the stats line in the reader's bottom margin.
    pub live_line: bool,
    /// Listening (read aloud playing) counts as reading everywhere: its time
    /// and characters, days read, goals and streaks. Speed has its own
    /// switch ([`TrackerSettings::speed_audio`]).
    pub goal_listening: bool,
    /// Read aloud counts toward reading speed: each sentence heard to the
    /// end adds its characters and the length of its audio
    /// ([`Day::audio_secs`]), so pauses and page timing don't change it.
    pub speed_audio: bool,
    /// A rainbow glow around the window when the reader sees today's goal met.
    pub goal_glow: bool,
    /// A voice says so when the reader sees today's goal met.
    pub goal_sound: bool,
    /// The sound's voice: `None` the built-in sound; else a local voice
    /// (`designed:<id>` or `speaker:<id>`) saying `goal_sound_text`.
    pub goal_sound_voice: Option<String>,
    /// What that voice says (empty: the built-in sound's words).
    pub goal_sound_text: String,
    /// The voice and message the kept sound (`goal-sound.opus` in the
    /// app's folder) was made for: it plays only while they are chosen.
    pub goal_sound_made: String,
    /// Show the reading session summary popup when stopping tracking or leaving
    /// the reader after more than 5 minutes.
    #[serde(default = "default_true")]
    pub session_summary_popup: bool,
    /// Maximum gap in minutes between consecutive sessions of the same book to
    /// merge them in Book Overview (`0` disables merging, default `15`, max `120`).
    #[serde(default = "default_session_merge_gap_mins")]
    pub session_merge_gap_mins: u32,
    /// Optional break reminders during reading.
    #[serde(default)]
    pub remind_on: bool,
    /// Speak reminders aloud when a mascot is enabled.
    #[serde(default = "default_true")]
    pub remind_aloud: bool,
    /// Selected reminder cat icon set (`ginger`, `tuxedo`, `calico`).
    #[serde(default, deserialize_with = "de_remind_cat_or_default")]
    pub remind_cat: ReminderCat,
    #[serde(default = "default_true")]
    pub remind_eyes_on: bool,
    #[serde(default = "default_remind_eyes_mins")]
    pub remind_eyes_mins: u16,
    #[serde(default = "default_true")]
    pub remind_posture_on: bool,
    #[serde(default = "default_remind_posture_mins")]
    pub remind_posture_mins: u16,
    #[serde(default = "default_true")]
    pub remind_water_on: bool,
    #[serde(default = "default_remind_water_mins")]
    pub remind_water_mins: u16,
}

fn default_true() -> bool {
    true
}

fn default_session_merge_gap_mins() -> u32 {
    hanstat_stats::stats::DEFAULT_SESSION_MERGE_GAP_MINS
}

fn default_remind_eyes_mins() -> u16 {
    ReminderKind::Eyes.default_minutes()
}

fn default_remind_posture_mins() -> u16 {
    ReminderKind::Posture.default_minutes()
}

fn default_remind_water_mins() -> u16 {
    ReminderKind::Water.default_minutes()
}

fn de_remind_cat_or_default<'de, D>(deserializer: D) -> Result<ReminderCat, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(raw
        .as_deref()
        .and_then(ReminderCat::from_id)
        .unwrap_or_default())
}

impl Default for TrackerSettings {
    fn default() -> Self {
        TrackerSettings {
            auto_start: true,
            idle_mins: hanstat_stats::stats::DEFAULT_IDLE_MINS,
            day_start_hour: 4,
            week_start_day: 0,
            live_line: true,
            goal_listening: false,
            speed_audio: false,
            goal_glow: true,
            goal_sound: true,
            goal_sound_voice: None,
            goal_sound_text: String::new(),
            goal_sound_made: String::new(),
            session_summary_popup: true,
            session_merge_gap_mins: hanstat_stats::stats::DEFAULT_SESSION_MERGE_GAP_MINS,
            remind_on: false,
            remind_aloud: true,
            remind_cat: ReminderCat::Ginger,
            remind_eyes_on: true,
            remind_eyes_mins: ReminderKind::Eyes.default_minutes(),
            remind_posture_on: true,
            remind_posture_mins: ReminderKind::Posture.default_minutes(),
            remind_water_on: true,
            remind_water_mins: ReminderKind::Water.default_minutes(),
        }
    }
}

impl TrackerSettings {
    pub fn reminder_settings(&self) -> reminders::Settings {
        reminders::Settings {
            on: self.remind_on,
            aloud: self.remind_aloud,
            cat: self.remind_cat,
            every: [
                ReminderEvery::new(self.remind_eyes_on, self.remind_eyes_mins),
                ReminderEvery::new(self.remind_posture_on, self.remind_posture_mins),
                ReminderEvery::new(self.remind_water_on, self.remind_water_mins),
            ],
        }
        .normalized()
    }

    pub fn apply_reminder_sync(&mut self, incoming: Option<&hanstat_sync::lan::ReminderSync>) {
        let Some(r) = incoming else {
            return;
        };
        self.remind_on = r.on;
        self.remind_aloud = r.aloud;
        if let Some(cat) = r.cat.as_deref().and_then(ReminderCat::from_id) {
            self.remind_cat = cat;
        }
        self.remind_eyes_on = r.eyes_on;
        self.remind_eyes_mins = r
            .eyes_mins
            .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES);
        self.remind_posture_on = r.posture_on;
        self.remind_posture_mins = r
            .posture_mins
            .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES);
        self.remind_water_on = r.water_on;
        self.remind_water_mins = r
            .water_mins
            .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES);
    }

    /// `d` as reading stats measure it: listening folded into reading when
    /// it counts. Speed uses [`Day::speed_parts`] instead.
    pub fn goal_day(&self, d: &Day) -> Day {
        goal_day(d, self.goal_listening)
    }
}

/// `d` with listening added to reading when `listening` counts as reading.
pub fn goal_day(d: &Day, listening: bool) -> Day {
    let mut g = *d;
    if listening {
        g.read_secs += d.listen_secs;
        g.read_chars += d.listen_chars;
        g.listen_secs = 0.0;
        g.listen_chars = 0;
    }
    g
}

/// Reading and listening (read aloud playing) in one day, or one session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub read_secs: f64,
    pub read_chars: u64,
    /// While read aloud played (wall time), and the characters it paged past.
    pub listen_secs: f64,
    pub listen_chars: u64,
    /// Read aloud measured by sentence: each sentence heard to the end adds
    /// the length of its audio (at the playback speed) and its characters.
    /// Only speed uses it ([`TrackerSettings::speed_audio`]).
    pub audio_secs: f64,
    pub audio_chars: u64,
}

impl Day {
    pub fn add(&mut self, o: &Day) {
        self.read_secs += o.read_secs;
        self.read_chars += o.read_chars;
        self.listen_secs += o.listen_secs;
        self.listen_chars += o.listen_chars;
        self.audio_secs += o.audio_secs;
        self.audio_chars += o.audio_chars;
    }

    pub fn is_empty(&self) -> bool {
        self.read_secs < 1.0
            && self.read_chars == 0
            && self.listen_secs < 1.0
            && self.listen_chars == 0
            && self.audio_secs < 1.0
            && self.audio_chars == 0
    }

    /// The characters and seconds speed is measured from: reading, and the
    /// read-aloud audio when it counts (`audio`).
    pub fn speed_parts(&self, audio: bool) -> (u64, f64) {
        if audio {
            (
                self.read_chars + self.audio_chars,
                self.read_secs + self.audio_secs,
            )
        } else {
            (self.read_chars, self.read_secs)
        }
    }

    /// Characters per minute once there is `min_secs` of it (reading, and
    /// read-aloud audio when `audio`).
    pub fn speed_over(&self, audio: bool, min_secs: f64) -> Option<f64> {
        let (chars, secs) = self.speed_parts(audio);
        hanstat_stats::stats::speed_cpm(chars, secs, min_secs)
    }
}

/// The reader open on a book, from opening to closing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Stable unique ID for idempotent cross-device sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Unix times.
    pub start: u64,
    pub end: u64,
    #[serde(flatten)]
    pub totals: Day,
    /// Book progress fraction (`0.0..=1.0`) when this session started, if recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_progress: Option<f32>,
    /// Book progress fraction (`0.0..=1.0`) when this session ended, if recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_progress: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookStats {
    pub title: String,
    /// The book's language: what its characters are (Hangul syllables in
    /// a Korean book), and whose figures its reading counts in (time,
    /// characters, speed, goals). Older files have `korean`.
    #[serde(
        alias = "korean",
        deserialize_with = "hanstat_reading_core::lang::de_lang_or_korean"
    )]
    pub lang: Lang,
    /// The book's Chinese characters (Hangul syllables in a Korean book),
    /// as the reader counts them.
    pub han_total: u64,
    /// Unix times.
    pub first_read: Option<u64>,
    pub finished: Option<u64>,
    /// Characters paged back over beyond what today had: paged forward
    /// again, they pay this off before they count.
    pub debt: u64,
    /// By local day number ([`local_day`]).
    pub days: BTreeMap<i32, Day>,
    pub sessions: Vec<Session>,
}

impl BookStats {
    pub fn totals(&self) -> Day {
        let mut t = Day::default();
        for d in self.days.values() {
            t.add(d);
        }
        t
    }

    /// Characters per minute of reading (and read-aloud audio when
    /// `audio`), once there is enough of it.
    pub fn speed(&self, audio: bool) -> Option<f64> {
        self.totals().speed_over(audio, MIN_SPEED_SECS)
    }
}

/// A daily goal, in force from `from_day` until the next one. 0: no goal
/// of that kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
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

    pub fn met(&self, d: &Day) -> bool {
        hanstat_stats::stats::Goal {
            from_day: self.from_day,
            minutes: self.minutes,
            chars: self.chars,
        }
        .met_values(d.read_secs, d.read_chars)
    }

    /// How far `d` is toward the goal, 0..=1 (the lesser part when both are set).
    pub fn progress(&self, d: &Day) -> f32 {
        hanstat_stats::stats::Goal {
            from_day: self.from_day,
            minutes: self.minutes,
            chars: self.chars,
        }
        .progress_values(d.read_secs, d.read_chars)
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// Sync metadata persisted alongside `reading-stats.sqlite` in the `meta` table
/// (`sync_meta` key) for LWW propagation of forgotten lookups, hidden-recent
/// marks, dated goals, and book finished timestamps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsSyncMeta {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lookup_removed: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden_recent_marks: BTreeMap<String, hanstat_sync::lan::BookBoolMark>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub goal_updated_at: BTreeMap<i32, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub finished_updated_at: BTreeMap<String, u64>,
    /// Start days given by hand ([`set_started`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub started_marks: BTreeMap<String, hanstat_sync::lan::BookStartedMark>,
}

impl StatsSyncMeta {
    pub fn is_empty(&self) -> bool {
        self.lookup_removed.is_empty()
            && self.hidden_recent_marks.is_empty()
            && self.goal_updated_at.is_empty()
            && self.finished_updated_at.is_empty()
            && self.started_marks.is_empty()
    }
}

/// Where the reader left a book: a chapter (spine index) and the text
/// offset in it, and when (Unix time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftAt {
    pub spine: u32,
    pub offset: u64,
    pub saved: u64,
    /// Source-character index shared with Android, where available.
    pub source: Option<u32>,
    /// Book-position fraction (`0.0..=1.0`) at this reading place, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    /// Sub-second Unix millisecond save timestamp (0 = fall back to `saved * 1000`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub saved_ms: u64,
    /// `source` is where the page began. Versions until 2026.12.31 do not say
    /// so: theirs was only right for the page layouts of Asian books.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
}

impl LeftAt {
    /// Effective Unix millisecond timestamp for LWW / reset watermark comparisons.
    pub fn saved_ms_eff(self) -> u64 {
        if self.saved_ms > 0 {
            self.saved_ms
        } else {
            self.saved.saturating_mul(1000)
        }
    }

    /// Whether the last page of the book was on screen.
    pub fn is_finished(self) -> bool {
        self.progress.is_some_and(|p| p >= 1.0)
    }

    /// The first page, where a book is that was only added or looked at.
    fn is_start(self) -> bool {
        self.spine == 0 && self.offset == 0 && self.source.unwrap_or(0) == 0
    }

    /// The place that stays when this one and `other` become one: the later
    /// one, but the start of a book gives way to any other place. That one then
    /// counts as the later one, also on the other devices.
    pub fn or_later(self, other: Self) -> Self {
        let (mine, theirs) = (self.saved_ms_eff(), other.saved_ms_eff());
        let (kept, left) = match (self.is_start(), other.is_start()) {
            (true, false) => (other, mine),
            (false, true) => (self, theirs),
            _ if theirs > mine => return other,
            _ => return self,
        };
        if kept.saved_ms_eff() > left {
            return kept;
        }
        Self {
            saved: (left + 1) / 1000,
            saved_ms: left + 1,
            ..kept
        }
    }

    /// Whether two saved places refer to the exact same location and save timestamp,
    /// ignoring cached display `progress`.
    pub fn same_location(self, other: Self) -> bool {
        (
            self.spine,
            self.offset,
            self.saved,
            self.source,
            self.saved_ms,
        ) == (
            other.spine,
            other.offset,
            other.saved,
            other.source,
            other.saved_ms,
        )
    }
}

/// A word looked up in the reader's dictionary popup: each time its popup
/// was shown for a second counts ([`looked_up`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LookedUp {
    /// As the book wrote it, the last time.
    pub word: String,
    pub count: u32,
    /// Unix time.
    pub first: u64,
    pub last: u64,
    /// The reader's book id, the last time.
    pub book: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingStats {
    pub settings: TrackerSettings,
    /// Dated goal changes, oldest first.
    pub goals: Vec<Goal>,
    /// By the reader's book id (the Library id, or the file's path).
    pub books: BTreeMap<String, BookStats>,
    /// Where each book was left, by the same id; kept when a book's stats
    /// are removed.
    pub places: BTreeMap<String, LeftAt>,
    /// Books hidden from Home's recently read list; kept with their place and
    /// stats until opened again in the reader.
    pub hidden_recent: BTreeSet<String>,
    /// Words looked up in the reader, by the word folded to Simplified.
    /// Only in the database (not in the old JSON file).
    #[serde(skip)]
    pub lookups: BTreeMap<String, LookedUp>,
    /// LWW sync metadata for forgotten lookups, hidden-recent, goals, and finished dates.
    #[serde(default, skip_serializing_if = "StatsSyncMeta::is_empty")]
    pub sync_meta: StatsSyncMeta,
}

impl ReadingStats {
    /// The goal in force on `day`.
    pub fn goal_on(&self, day: i32) -> Option<Goal> {
        goal_in(&self.goals, day)
    }

    /// Change the goal from `today` on; days before keep theirs.
    pub fn set_goal(&mut self, today: i32, minutes: u32, chars: u64) {
        let old = self
            .sync_meta
            .goal_updated_at
            .get(&today)
            .copied()
            .unwrap_or_default();
        self.set_goal_at(today, minutes, chars, now_ms().max(old.saturating_add(1)));
    }

    fn set_goal_at(&mut self, today: i32, minutes: u32, chars: u64, at: u64) {
        // Keep an explicit entry even when changing back to yesterday's goal.
        // Otherwise another device can bring back the superseded value.
        let previous = self.sync_meta.goal_updated_at.entry(today).or_default();
        if *previous > at {
            return;
        }
        *previous = at;
        let goal = Goal {
            from_day: today,
            minutes,
            chars,
        };
        match self.goals.binary_search_by_key(&today, |g| g.from_day) {
            Ok(i) => self.goals[i] = goal,
            Err(i) => self.goals.insert(i, goal),
        }
    }

    /// Every Chinese book's days added up.
    pub fn days(&self) -> BTreeMap<i32, Day> {
        self.days_of(Lang::Zh)
    }

    /// Every `lang` book's days added up.
    pub fn days_of(&self, lang: Lang) -> BTreeMap<i32, Day> {
        let mut out: BTreeMap<i32, Day> = BTreeMap::new();
        for b in self.books.values().filter(|b| b.lang == lang) {
            for (d, v) in &b.days {
                out.entry(*d).or_default().add(v);
            }
        }
        out
    }

    fn put_comic_session(&mut self, new: &hanstat_comics::sitting::Session) {
        let (start, end) = (new.started / 1000, new.ended / 1000);
        let day = day_of(start, &self.settings);
        let b = self.books.entry(new.book.clone()).or_default();
        b.title.clone_from(&new.title);
        b.lang = new.lang;
        let is = Day {
            read_secs: new.ms as f64 / 1000.0,
            read_chars: new.chars,
            ..Default::default()
        };
        let at = b
            .sessions
            .iter()
            .position(|s| s.id.as_ref() == Some(&new.id));
        let was = at.map_or_else(Day::default, |i| b.sessions[i].totals);
        let total = b.days.entry(day).or_default();
        total.read_secs = (total.read_secs - was.read_secs + is.read_secs).max(0.0);
        total.read_chars = (total.read_chars + is.read_chars).saturating_sub(was.read_chars);
        if total.is_empty() {
            b.days.remove(&day);
        }
        match at {
            Some(i) if is.is_empty() => {
                b.sessions.remove(i);
            }
            Some(i) => {
                b.sessions[i].end = end;
                b.sessions[i].totals = is;
            }
            None if is.is_empty() => {}
            None => {
                b.first_read.get_or_insert(start);
                b.sessions.push(Session {
                    id: Some(new.id.clone()),
                    start,
                    end,
                    totals: is,
                    start_progress: None,
                    end_progress: None,
                });
            }
        }
    }

    /// What reading speed is measured in: books, not comics.
    fn prose(&self, lang: Lang) -> impl Iterator<Item = &BookStats> {
        self.books
            .iter()
            .filter(move |(id, b)| b.lang == lang && !hanstat_stats::stats::is_comic(id))
            .map(|(_, b)| b)
    }

    /// Chinese characters per minute over the last [`SPEED_DAYS`] days up
    /// to `today` (read aloud included only with
    /// [`TrackerSettings::speed_audio`]), once there is enough reading.
    pub fn measured_speed(&self, today: i32) -> Option<f64> {
        self.measured_speed_of(today, Lang::Zh)
    }

    /// [`ReadingStats::measured_speed`] of `lang` books, in its count unit
    /// a minute (syllables for Korean).
    pub fn measured_speed_of(&self, today: i32, lang: Lang) -> Option<f64> {
        let (mut chars, mut secs) = (0u64, 0.0);
        for b in self.prose(lang) {
            for (_, d) in b.days.range(today - SPEED_DAYS + 1..=today) {
                let (c, t) = d.speed_parts(self.settings.speed_audio);
                chars += c;
                secs += t;
            }
        }
        speed_of(chars, secs)
    }
}

/// The goal of `goals` (dated changes, oldest first) in force on `day`.
pub fn goal_in(goals: &[Goal], day: i32) -> Option<Goal> {
    goals
        .iter()
        .rev()
        .find(|g| g.from_day <= day)
        .copied()
        .filter(Goal::is_set)
}

/// Every day of `days` in `a..b` added up.
pub fn sum_range(days: &BTreeMap<i32, Day>, a: i32, b: i32) -> Day {
    let mut t = Day::default();
    if a < b {
        for (_, d) in days.range(a..b) {
            t.add(d);
        }
    }
    t
}

pub fn speed_of(chars: u64, secs: f64) -> Option<f64> {
    hanstat_stats::stats::speed_cpm(chars, secs, MIN_SPEED_SECS)
}

/// Current and longest runs of days that pass `ok`, ending today. Today
/// doesn't break the current run until it is over.
pub fn streaks(
    days: &BTreeMap<i32, Day>,
    today: i32,
    ok: impl Fn(i32, &Day) -> bool,
) -> (u32, u32) {
    hanstat_stats::stats::streaks_by(days, today, ok)
}

/// What Library Stats and the stats panel show, made once per [`revision`].
/// Its figures are one language's: Chinese, unless [`ReadingStats::summary_for`]
/// is asked for another ([`Summary::langs`] has the others), except the
/// reading streak, which counts days any was read.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub today: i32,
    pub days: BTreeMap<i32, Day>,
    pub totals: Day,
    /// The days without comics, for reading speed.
    pub prose: BTreeMap<i32, Day>,
    pub books_finished: usize,
    /// Days with timed reading (and listening when it counts), including days
    /// below the streak threshold.
    pub days_read: usize,
    /// Days in a row with reading in either language (listening included when
    /// it counts).
    pub read_streak: (u32, u32),
    pub goal_streak: (u32, u32),
    pub goal: Option<Goal>,
    /// Every goal change, for [`goal_in`].
    pub goals: Vec<Goal>,
    pub goal_days: std::collections::HashSet<i32>,
    /// Listening counts as reading ([`TrackerSettings::goal_listening`]).
    pub goal_listening: bool,
    /// Read aloud counts toward speed ([`TrackerSettings::speed_audio`]).
    pub speed_audio: bool,
    pub speed: Option<f64>,
    /// Per book, of every language asked for: id, stats without the session lists.
    pub books: Vec<(String, BookRow)>,
    /// The other languages' reading, never added into the main figures
    /// (empty when a single language was asked for, and for the main one).
    pub langs: PerLang<LanguageSummary>,
}

/// One language's reading: its days, totals, speed and books finished.
#[derive(Clone, Debug, Default)]
pub struct LanguageSummary {
    pub days: BTreeMap<i32, Day>,
    pub totals: Day,
    /// Syllables a minute over the last [`SPEED_DAYS`] days.
    pub speed: Option<f64>,
    pub books_finished: usize,
}

impl LanguageSummary {
    /// Nothing read, nothing finished.
    pub fn is_empty(&self) -> bool {
        self.totals.is_empty() && self.books_finished == 0
    }
}

impl Summary {
    /// `d` as reading stats measure it when listening counts.
    pub fn goal_day(&self, d: &Day) -> Day {
        goal_day(d, self.goal_listening)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BookRow {
    pub title: String,
    pub lang: Lang,
    pub totals: Day,
    pub first_read: Option<u64>,
    pub finished: Option<u64>,
    pub last_day: Option<i32>,
    /// By local day, for totals over a stretch of days.
    pub days: BTreeMap<i32, Day>,
}

impl ReadingStats {
    /// The start day given by hand for book `id` ([`set_started`]).
    pub fn started_day(&self, id: &str) -> Option<i32> {
        self.sync_meta.started_marks.get(id)?.day
    }

    pub fn summary(&self, today: i32) -> Summary {
        self.summary_for(today, None)
    }

    /// Chinese figures and every other language's apart (`language`
    /// `None`), or one language's alone.
    pub fn summary_for(&self, today: i32, language: Option<Lang>) -> Summary {
        let main = language.unwrap_or(Lang::Zh);
        let days = self.days_of(main);
        let mut totals = Day::default();
        for d in days.values() {
            totals.add(d);
        }
        let mut langs: PerLang<LanguageSummary> = PerLang::default();
        if language.is_none() {
            for lang in Lang::ALL.into_iter().filter(|&l| l != main) {
                let days = self.days_of(lang);
                let mut totals = Day::default();
                for d in days.values() {
                    totals.add(d);
                }
                langs[lang] = LanguageSummary {
                    days,
                    totals,
                    speed: self.measured_speed_of(today, lang),
                    books_finished: self
                        .books
                        .values()
                        .filter(|b| b.lang == lang && b.finished.is_some())
                        .count(),
                };
            }
        }
        let mut prose: BTreeMap<i32, Day> = BTreeMap::new();
        for b in self.prose(main) {
            for (d, v) in &b.days {
                prose.entry(*d).or_default().add(v);
            }
        }
        // The streak counts a day read in any language.
        let mut all = days.clone();
        for (_, l) in langs.iter() {
            for (k, v) in &l.days {
                all.entry(*k).or_default().add(v);
            }
        }
        let read = |_: i32, d: &Day| self.settings.goal_day(d).read_secs >= DAY_READ_SECS;
        let goal_ok = |day: i32, d: &Day| {
            self.goal_on(day)
                .is_some_and(|g| g.met(&self.settings.goal_day(d)))
        };
        let goal_days = days
            .iter()
            .filter(|(k, v)| goal_ok(**k, v))
            .map(|(k, _)| *k)
            .collect();
        let mut books: Vec<(String, BookRow)> = self
            .books
            .iter()
            .filter(|(_, b)| language.is_none_or(|l| b.lang == l))
            .filter(|(_, b)| !b.totals().is_empty() || b.finished.is_some())
            .map(|(id, b)| {
                (
                    id.clone(),
                    BookRow {
                        title: b.title.clone(),
                        lang: b.lang,
                        totals: b.totals(),
                        first_read: b.first_read,
                        finished: b.finished,
                        last_day: b.days.keys().next_back().copied(),
                        days: b.days.clone(),
                    },
                )
            })
            .collect();
        books.sort_by_key(|b| std::cmp::Reverse(b.1.last_day));
        Summary {
            today,
            totals,
            books_finished: self
                .books
                .values()
                .filter(|b| b.lang == main && b.finished.is_some())
                .count(),
            days_read: days
                .values()
                .filter(|d| self.settings.goal_day(d).read_secs >= 1.0)
                .count(),
            read_streak: streaks(&all, today, read),
            goal_streak: streaks(&days, today, goal_ok),
            goal: self.goal_on(today),
            goals: self.goals.clone(),
            goal_days,
            goal_listening: self.settings.goal_listening,
            speed_audio: self.settings.speed_audio,
            speed: self.measured_speed_of(today, main),
            prose,
            days,
            books,
            langs,
        }
    }
}

// The copy in memory, kept in SQLite (`reading-stats.sqlite`): read once,
// then each changed book written again in one transaction, off the UI
// thread. A database that can't be read is never written to.

struct Store {
    stats: ReadingStats,
    loaded: bool,
    revision: u64,
    /// Changed since the last save: books (rewritten whole), books
    /// removed, and the settings and goals.
    dirty: BTreeSet<String>,
    removed: BTreeSet<String>,
    meta_dirty: bool,
    places_dirty: BTreeSet<String>,
    /// Places of books whose id changed ([`rekey`]): deleted.
    places_removed: BTreeSet<String>,
    /// Lookups changed and removed, by key.
    lookups_dirty: BTreeSet<String>,
    lookups_removed: BTreeSet<String>,
    /// Why the database couldn't be read; nothing is saved then. `bool`:
    /// said once.
    broken: Option<(String, bool)>,
    /// [`measured_now`] for (revision, day), Chinese and Korean.
    speed: PerLang<Option<(u64, i32, Option<f64>)>>,
}

impl Store {
    fn new() -> Store {
        Store {
            stats: ReadingStats::default(),
            loaded: false,
            revision: 1,
            dirty: BTreeSet::new(),
            removed: BTreeSet::new(),
            meta_dirty: false,
            places_dirty: BTreeSet::new(),
            places_removed: BTreeSet::new(),
            lookups_dirty: BTreeSet::new(),
            lookups_removed: BTreeSet::new(),
            broken: None,
            speed: PerLang::default(),
        }
    }

    /// Every book's stats gone (to be deleted at the next save); places,
    /// goals and settings kept.
    fn clear_books(&mut self) {
        let ids: Vec<String> = self.stats.books.keys().cloned().collect();
        self.stats.books.clear();
        self.dirty.clear();
        self.removed.extend(ids);
        self.revision += 1;
    }
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::new()));

fn path() -> std::path::PathBuf {
    crate::models::app_dir().join(DB_FILE)
}

fn store() -> MutexGuard<'static, Store> {
    let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    // Tests never read (or write) the user's stats.
    if !s.loaded && !cfg!(test) {
        s.loaded = true;
        let p = path();
        if p.exists() {
            match db::open(&p).and_then(|c| db::read(&c)) {
                Ok(v) => s.stats = v,
                Err(e) => {
                    s.broken = Some((
                        format!(
                            "The reading stats in {} can't be read ({e}). They are left as they are, \
                             and nothing new is saved until 夜读 can read them.",
                            p.display()
                        ),
                        false,
                    ))
                }
            }
        } else if let Ok(b) = std::fs::read(crate::models::app_dir().join(OLD_JSON))
            && let Ok(old) = serde_json::from_slice::<ReadingStats>(&b)
        {
            // Saved by a build before the database: written to it at the
            // next save (the JSON file is left as it is).
            s.dirty = old.books.keys().cloned().collect();
            s.meta_dirty = true;
            s.stats = old;
        }
        if s.broken.is_none() {
            crate::progress_history::reconcile(None);
            crate::progress_history::tidy_later();
        }
    }
    s
}

pub fn with<R>(f: impl FnOnce(&ReadingStats) -> R) -> R {
    f(&store().stats)
}

/// Change the stats in place without marking anything changed: the
/// reader's tracker, once a frame, says with [`book_changed`] when it did.
pub fn edit<R>(f: impl FnOnce(&mut ReadingStats) -> R) -> R {
    f(&mut store().stats)
}

/// Stores a comic's session as it is now, in place of what was stored of it.
pub fn put_comic_session(new: &hanstat_comics::sitting::Session) {
    edit(|st| st.put_comic_session(new));
    book_changed(&new.book);
}

/// Book `id`'s stats changed; [`save`] writes them.
pub fn book_changed(id: &str) {
    let mut s = store();
    s.revision += 1;
    s.removed.remove(id);
    s.dirty.insert(id.to_owned());
}

/// Change the tracker settings or the goals; [`save`] writes them.
pub fn update_meta<R>(f: impl FnOnce(&mut ReadingStats) -> R) -> R {
    let mut s = store();
    let r = f(&mut s.stats);
    s.revision += 1;
    s.meta_dirty = true;
    r
}

/// Remove book `id`'s stats; [`save`] deletes them.
pub fn remove_book(id: &str) {
    let mut s = store();
    let erased: Vec<String> = s
        .stats
        .books
        .remove(id)
        .map(|b| b.sessions.into_iter().filter_map(|x| x.id).collect())
        .unwrap_or_default();
    s.revision += 1;
    s.dirty.remove(id);
    s.removed.insert(id.to_owned());
    drop(s);
    for sid in erased {
        if !sid.trim().is_empty() {
            crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
        }
    }
}

/// The user renamed book `id`. [`save`] persists it.
pub fn rename(id: &str, title: &str) {
    let s = &mut *store();
    if let Some(b) = s.stats.books.get_mut(id)
        && b.title != title
    {
        title.clone_into(&mut b.title);
        s.dirty.insert(id.to_owned());
        s.revision += 1;
    }
}

/// Remove all reading data for book `id`: its reading stats, where it was
/// left, its start day given by hand, and any hidden-from-recently-read
/// mark. [`save`] persists it.
pub fn reset_book(id: &str) {
    let mut s = store();
    let erased: Vec<String> = s
        .stats
        .books
        .remove(id)
        .map(|b| b.sessions.into_iter().filter_map(|x| x.id).collect())
        .unwrap_or_default();
    s.dirty.remove(id);
    s.removed.insert(id.to_owned());
    s.stats.places.remove(id);
    s.places_dirty.remove(id);
    s.places_removed.insert(id.to_owned());
    s.stats.hidden_recent.remove(id);
    let at = now_ms().max(1);
    s.stats.sync_meta.hidden_recent_marks.insert(
        id.into(),
        hanstat_sync::lan::BookBoolMark { value: false, at },
    );
    s.stats.sync_meta.finished_updated_at.insert(id.into(), at);
    s.meta_dirty = true;
    s.revision += 1;
    drop(s);
    for sid in erased {
        if !sid.trim().is_empty() {
            crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
        }
    }
    set_started(&[id.to_owned()], None);
}

/// Latest recorded timestamp (Unix ms) across sessions, first/finished dates, and
/// saved reading place for `id` (0 if none). Used to guarantee a `book_resets`
/// tombstone watermark is never older than the local data being deleted.
pub fn max_book_timestamp_ms(id: &str) -> u64 {
    let s = store();
    let mut max_ms = 0u64;
    if let Some(book) = s.stats.books.get(id) {
        if let Some(fr) = book.first_read {
            max_ms = max_ms.max(fr.saturating_mul(1000));
        }
        if let Some(fin) = book.finished {
            max_ms = max_ms.max(fin.saturating_mul(1000));
        }
        for sess in &book.sessions {
            max_ms = max_ms.max(sess.end.max(sess.start).saturating_mul(1000));
        }
    }
    if let Some(place) = s.stats.places.get(id) {
        max_ms = max_ms.max(place.saved_ms_eff());
    }
    max_ms
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn rebuild_book_days(book: &mut BookStats, day_start_hour: u32) {
    let mut days: BTreeMap<i32, Day> = BTreeMap::new();
    let mut first_read: Option<u64> = None;
    for sess in &book.sessions {
        let ts = if sess.start > 0 { sess.start } else { sess.end };
        if ts > 0 {
            first_read = Some(first_read.map_or(ts, |prev| prev.min(ts)));
        }
        let d = local_day(ts as f64, day_start_hour);
        days.entry(d).or_default().add(&sess.totals);
    }
    book.days = days;
    if !book.sessions.is_empty() {
        book.first_read = first_read;
    }
}

/// One-time idempotent deduplication of sessions that share the same `session.id`
/// across multiple books (e.g. from a prior rekey before global ID indexing).
/// Keeps the copy with larger totals (or later book ID) and subtracts ONLY the
/// removed duplicate session's totals from its day in `book.days` so historical
/// pre-session day entries are never wiped.
pub fn deduplicate_sessions_globally(stats: &mut ReadingStats) -> BTreeSet<String> {
    let day_start = stats.settings.day_start_hour;
    let mut owner: BTreeMap<String, (String, f64, u64)> = BTreeMap::new();
    for (bid, book) in &stats.books {
        for sess in &book.sessions {
            let Some(sid) = sess.id.as_deref().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let score_secs = sess.totals.read_secs + sess.totals.listen_secs;
            let score_chars = sess.totals.read_chars + sess.totals.listen_chars;
            match owner.get(sid) {
                None => {
                    owner.insert(sid.to_owned(), (bid.clone(), score_secs, score_chars));
                }
                Some((cur_bid, cur_secs, cur_chars)) => {
                    if (score_chars, score_secs.to_bits(), bid.as_str())
                        > (*cur_chars, cur_secs.to_bits(), cur_bid.as_str())
                    {
                        owner.insert(sid.to_owned(), (bid.clone(), score_secs, score_chars));
                    }
                }
            }
        }
    }
    let mut changed = BTreeSet::new();
    let mut seen_per_book: HashSet<String> = HashSet::new();
    for (bid, book) in &mut stats.books {
        seen_per_book.clear();
        let mut removed_sessions: Vec<Session> = Vec::new();
        let mut kept: Vec<Session> = Vec::with_capacity(book.sessions.len());
        for sess in book.sessions.drain(..) {
            let keep = match sess.id.as_deref().filter(|s| !s.trim().is_empty()) {
                None => true,
                Some(sid) => {
                    owner.get(sid).is_some_and(|(win_bid, _, _)| win_bid == bid)
                        && seen_per_book.insert(sid.to_owned())
                }
            };
            if keep {
                kept.push(sess);
            } else {
                removed_sessions.push(sess);
            }
        }
        book.sessions = kept;
        if !removed_sessions.is_empty() {
            for rem in &removed_sessions {
                let d_key = local_day(rem.start.max(rem.end) as f64, day_start);
                if let Some(day) = book.days.get_mut(&d_key) {
                    day.read_secs = (day.read_secs - rem.totals.read_secs).max(0.0);
                    day.read_chars = day.read_chars.saturating_sub(rem.totals.read_chars);
                    day.listen_secs = (day.listen_secs - rem.totals.listen_secs).max(0.0);
                    day.listen_chars = day.listen_chars.saturating_sub(rem.totals.listen_chars);
                    day.audio_secs = (day.audio_secs - rem.totals.audio_secs).max(0.0);
                    day.audio_chars = day.audio_chars.saturating_sub(rem.totals.audio_chars);
                    if day.is_empty() {
                        book.days.remove(&d_key);
                    }
                }
            }
            changed.insert(bid.clone());
        }
    }
    changed
}

static SESSIONS_DEDUP_ONCE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Run [`deduplicate_sessions_globally`] once per process against the live
/// reading-stats store and persist if any duplicate sessions were removed.
pub fn deduplicate_sessions_once() -> bool {
    if SESSIONS_DEDUP_ONCE.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return false;
    }
    let changed = {
        let mut s = store();
        let dirty = deduplicate_sessions_globally(&mut s.stats);
        if dirty.is_empty() {
            false
        } else {
            for bid in dirty {
                s.removed.remove(&bid);
                s.dirty.insert(bid);
            }
            s.revision += 1;
            true
        }
    };
    if changed {
        let _ = save();
    }
    changed
}

/// Stable key identifying a stored session (real sync ID, or synthesized legacy key matching Progress).
/// It doesn't depend on the sessions around it, which can be removed.
pub fn session_key(book_id: &str, sess: &Session) -> String {
    sess.id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("legacy-{book_id}-{}-{}", sess.start, sess.end))
}

fn session_day_in_book(sess: &Session, days: &BTreeMap<i32, Day>, day_start_hour: u32) -> i32 {
    let mut day = sess
        .id
        .as_deref()
        .and_then(|id| id.rsplit_once("-d"))
        .and_then(|(_, d)| d.parse::<i32>().ok())
        .unwrap_or_else(|| {
            let ts = if sess.start > 0 { sess.start } else { sess.end };
            local_day(ts as f64, day_start_hour)
        });
    if !days.contains_key(&day) {
        let end_day = local_day(sess.end.max(sess.start) as f64, day_start_hour);
        if days.contains_key(&end_day) {
            day = end_day;
        } else if days.contains_key(&(day + 1)) {
            day += 1;
        } else if days.contains_key(&(day - 1)) {
            day -= 1;
        }
    }
    day
}

fn days_match_sessions(day: &Day, sum: &Day) -> bool {
    (day.read_secs - sum.read_secs).abs() <= 1.0
        && day.read_chars == sum.read_chars
        && (day.listen_secs - sum.listen_secs).abs() <= 1.0
        && day.listen_chars == sum.listen_chars
        && (day.audio_secs - sum.audio_secs).abs() <= 1.0
        && day.audio_chars == sum.audio_chars
}

/// Remove matching sessions from `book`, updating `book.days` and `book.first_read`
/// without wiping pre-session legacy day entries or touching reading position / finished mark.
/// Returns `(session_key, has_real_id)` for every removed session.
fn remove_sessions_from_book(
    book_id: &str,
    book: &mut BookStats,
    targets: &HashSet<String>,
    day_start_hour: u32,
) -> Vec<(String, bool)> {
    if targets.is_empty() || book.sessions.is_empty() {
        return Vec::new();
    }
    let mut before_by_day: BTreeMap<i32, Day> = BTreeMap::new();
    let mut after_by_day: BTreeMap<i32, Day> = BTreeMap::new();
    let mut removed_by_day: BTreeMap<i32, Day> = BTreeMap::new();
    let mut removed = Vec::new();
    let mut kept = Vec::with_capacity(book.sessions.len());

    for sess in book.sessions.drain(..) {
        let d_key = session_day_in_book(&sess, &book.days, day_start_hour);
        before_by_day.entry(d_key).or_default().add(&sess.totals);
        let key = session_key(book_id, &sess);
        let real_id = sess
            .id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let is_hit =
            targets.contains(&key) || real_id.as_deref().is_some_and(|id| targets.contains(id));
        if is_hit {
            removed_by_day.entry(d_key).or_default().add(&sess.totals);
            removed.push((real_id.clone().unwrap_or(key), real_id.is_some()));
        } else {
            after_by_day.entry(d_key).or_default().add(&sess.totals);
            kept.push(sess);
        }
    }
    book.sessions = kept;
    if removed.is_empty() {
        return removed;
    }

    for (d_key, rem) in &removed_by_day {
        let Some(cur) = book.days.get(d_key).copied() else {
            continue;
        };
        let before = before_by_day.get(d_key).copied().unwrap_or_default();
        if days_match_sessions(&cur, &before) {
            match after_by_day.get(d_key).copied() {
                Some(after) if !after.is_empty() => {
                    book.days.insert(*d_key, after);
                }
                _ => {
                    book.days.remove(d_key);
                }
            }
        } else {
            let mut next = cur;
            next.read_secs = (next.read_secs - rem.read_secs).max(0.0);
            next.read_chars = next.read_chars.saturating_sub(rem.read_chars);
            next.listen_secs = (next.listen_secs - rem.listen_secs).max(0.0);
            next.listen_chars = next.listen_chars.saturating_sub(rem.listen_chars);
            next.audio_secs = (next.audio_secs - rem.audio_secs).max(0.0);
            next.audio_chars = next.audio_chars.saturating_sub(rem.audio_chars);
            if next.is_empty() {
                book.days.remove(d_key);
            } else {
                book.days.insert(*d_key, next);
            }
        }
    }

    let earliest_sess = book
        .sessions
        .iter()
        .filter_map(|s| {
            let ts = if s.start > 0 { s.start } else { s.end };
            (ts > 0).then_some(ts)
        })
        .min();
    let earliest_day = book.days.keys().next().copied();
    if book.sessions.is_empty() && book.days.is_empty() {
        book.first_read = None;
    } else if let Some(es) = earliest_sess {
        let has_earlier_legacy_day =
            earliest_day.is_some_and(|ed| ed < local_day(es as f64, day_start_hour));
        if !has_earlier_legacy_day {
            book.first_read = Some(es);
        }
    }

    removed
}

/// Remove any individual reading sessions present in `deleted_sessions` across
/// all books, updating per-day totals cleanly without wiping pre-session days.
/// Returns whether anything changed.
pub fn prune_deleted_sessions(deleted_sessions: &BTreeMap<String, u64>) -> bool {
    let targets: HashSet<String> = deleted_sessions
        .iter()
        .filter(|(_, ts)| **ts > 0)
        .map(|(sid, _)| sid.clone())
        .collect();
    if targets.is_empty() {
        return false;
    }
    let mut s = store();
    let day_start = s.stats.settings.day_start_hour;
    let mut changed = false;
    let mut to_remove = Vec::new();
    let mut dirty = Vec::new();
    let mut erased: Vec<String> = Vec::new();
    for (bid, book) in &mut s.stats.books {
        let removed = remove_sessions_from_book(bid, book, &targets, day_start);
        if !removed.is_empty() {
            changed = true;
            erased.extend(removed.into_iter().map(|(k, _)| k));
            if book.sessions.is_empty() && book.days.is_empty() && book.finished.is_none() {
                to_remove.push(bid.clone());
            } else {
                dirty.push(bid.clone());
            }
        }
    }
    for bid in to_remove {
        s.stats.books.remove(&bid);
        s.dirty.remove(&bid);
        s.removed.insert(bid);
    }
    for bid in dirty {
        s.removed.remove(&bid);
        s.dirty.insert(bid);
    }
    if changed {
        s.revision += 1;
    }
    drop(s);
    for sid in erased {
        crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
    }
    changed
}

/// Remove one or more past reading sessions by session ID (or synthesized legacy key),
/// preserving reading position, read mark, notes, saved words, known words, and flashcards.
/// Persists to disk, erases from Progress history, and records cross-device `deleted_sessions`
/// tombstones for synced sessions. Returns the number of sessions removed.
pub fn remove_sessions(session_ids: &[String]) -> usize {
    let targets: HashSet<String> = session_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if targets.is_empty() {
        return 0;
    }
    let mut s = store();
    let day_start = s.stats.settings.day_start_hour;
    let mut to_remove = Vec::new();
    let mut dirty = Vec::new();
    let mut removed_all: Vec<(String, bool)> = Vec::new();
    for (bid, book) in &mut s.stats.books {
        let removed = remove_sessions_from_book(bid, book, &targets, day_start);
        if !removed.is_empty() {
            removed_all.extend(removed);
            if book.sessions.is_empty() && book.days.is_empty() && book.finished.is_none() {
                to_remove.push(bid.clone());
            } else {
                dirty.push(bid.clone());
            }
        }
    }
    if removed_all.is_empty() {
        return 0;
    }
    for bid in to_remove {
        s.stats.books.remove(&bid);
        s.dirty.remove(&bid);
        s.removed.insert(bid);
    }
    for bid in dirty {
        s.removed.remove(&bid);
        s.dirty.insert(bid);
    }
    s.revision += 1;
    drop(s);

    let ts = now_ms().max(1);
    let real_ids: Vec<String> = removed_all
        .iter()
        .filter(|(_, has_real_id)| *has_real_id)
        .map(|(sid, _)| sid.clone())
        .collect();
    if !real_ids.is_empty() {
        let _ = crate::android_lan_core::tombstones::LocalSyncTombstones::update(|t| {
            for sid in &real_ids {
                t.record_session_deleted(sid, ts);
            }
        });
    }
    let _ = save();
    for (sid, _) in &removed_all {
        crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
    }
    removed_all.len()
}

/// Discard one reading session by `session_id`, rebuilding `days` and recording a
/// cross-device `deleted_sessions` tombstone.
pub fn discard_session(book_id: &str, session_id: &str) -> bool {
    let _ = book_id;
    if session_id.trim().is_empty() {
        return false;
    }
    remove_sessions(&[session_id.to_owned()]) > 0
}

/// Remove reading sessions for `book_id` that ended at or before `cutoff_ms` (Unix ms),
/// rebuilding per-day totals from remaining sessions. Returns whether anything changed.
pub fn prune_book_sessions_before(book_id: &str, cutoff_ms: u64) -> bool {
    if cutoff_ms == 0 {
        return false;
    }
    let mut s = store();
    let day_start_hour = s.stats.settings.day_start_hour;
    let Some(book) = s.stats.books.get_mut(book_id) else {
        return false;
    };
    let had_sessions = !book.sessions.is_empty();
    let before = book.sessions.len();
    let mut erased: Vec<String> = Vec::new();
    book.sessions.retain(|sess| {
        let keep = sess.end.max(sess.start).saturating_mul(1000) > cutoff_ms;
        if !keep && let Some(sid) = sess.id.as_ref().filter(|x| !x.trim().is_empty()) {
            erased.push(sid.clone());
        }
        keep
    });
    let finished_kept = book
        .finished
        .is_some_and(|f| f.saturating_mul(1000) > cutoff_ms);
    let finished_cleared = book
        .finished
        .is_some_and(|f| f.saturating_mul(1000) <= cutoff_ms);
    let legacy_empty = !had_sessions
        && !finished_kept
        && book.first_read.unwrap_or(0).saturating_mul(1000) <= cutoff_ms;
    if book.sessions.len() == before && !legacy_empty && !finished_cleared {
        return false;
    }
    if book.sessions.is_empty() && !finished_kept {
        s.stats.books.remove(book_id);
        s.dirty.remove(book_id);
        s.removed.insert(book_id.to_owned());
    } else {
        let mut days: BTreeMap<i32, Day> = BTreeMap::new();
        let mut first_read: Option<u64> = None;
        for sess in &book.sessions {
            let ts = if sess.start > 0 { sess.start } else { sess.end };
            if ts > 0 {
                first_read = Some(first_read.map_or(ts, |prev| prev.min(ts)));
            }
            let d = local_day(ts as f64, day_start_hour);
            days.entry(d).or_default().add(&sess.totals);
        }
        book.days = days;
        book.first_read = first_read;
        if finished_cleared {
            book.finished = None;
        }
        s.removed.remove(book_id);
        s.dirty.insert(book_id.to_owned());
    }
    s.revision += 1;
    drop(s);
    for sid in erased {
        crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
    }
    true
}

/// Remove reading sessions across every book that ended at or before `cutoff_ms` (Unix ms).
/// Keeps reading places and goals intact (matching `reset_all`). Returns whether anything changed.
pub fn prune_all_sessions_before(cutoff_ms: u64) -> bool {
    if cutoff_ms == 0 {
        return false;
    }
    let book_ids: Vec<String> = store().stats.books.keys().cloned().collect();
    let mut changed = false;
    for bid in book_ids {
        changed |= prune_book_sessions_before(&bid, cutoff_ms);
    }
    changed
}

/// Clear the saved reading place for `book_id` if it was last saved at or before `cutoff_ms`
/// (Unix ms). Returns whether the place was cleared.
pub fn clear_place_if_older(book_id: &str, cutoff_ms: u64) -> bool {
    if cutoff_ms == 0 {
        return false;
    }
    let mut s = store();
    let is_older = s
        .stats
        .places
        .get(book_id)
        .is_some_and(|p| p.saved_ms_eff() <= cutoff_ms);
    if !is_older {
        return false;
    }
    s.stats.places.remove(book_id);
    s.places_dirty.remove(book_id);
    s.places_removed.insert(book_id.to_owned());
    if s.stats.hidden_recent.remove(book_id) {
        s.meta_dirty = true;
    }
    s.revision += 1;
    true
}

/// Hide book `id` from Home's recently read list without deleting its saved
/// place or reading stats. Opening it in the reader brings it back.
pub fn hide_recent(id: &str) {
    let mut s = store();
    let ts = now_ms().max(1);
    s.stats.sync_meta.hidden_recent_marks.insert(
        id.to_owned(),
        hanstat_sync::lan::BookBoolMark {
            value: true,
            at: ts,
        },
    );
    s.stats.hidden_recent.insert(id.to_owned());
    s.meta_dirty = true;
    s.revision += 1;
}

/// Remember the day the user says each book was started, without a read mark.
/// `None` takes it away again.
pub fn set_started(ids: &[String], day: Option<i32>) {
    let mut s = store();
    for id in ids {
        let marks = &mut s.stats.sync_meta.started_marks;
        let old = marks.get(id).copied().unwrap_or_default();
        if old.day == day {
            continue;
        }
        let at = now_ms().max(old.at + 1);
        marks.insert(id.clone(), hanstat_sync::lan::BookStartedMark { day, at });
        s.meta_dirty = true;
        s.revision += 1;
    }
}

/// Tracking begins in book `id`: today becomes its start day, unless it has one
/// or was read here before. Whether it did.
pub fn start_with_tracking(id: &str) -> bool {
    let mut s = store();
    let today = day_of(now_ms() / 1000, &s.stats.settings);
    let read = |b: &BookStats| !b.days.is_empty() || b.finished.is_some();
    let old = s.stats.sync_meta.started_marks.get(id).copied();
    let old = old.unwrap_or_default();
    if old.day.is_some() || s.stats.books.get(id).is_some_and(read) {
        return false;
    }
    let mark = hanstat_sync::lan::BookStartedMark {
        day: Some(today),
        at: old.at + 1,
    };
    let marks = &mut s.stats.sync_meta.started_marks;
    marks.insert(id.to_owned(), mark);
    s.meta_dirty = true;
    s.revision += 1;
    true
}

/// Whether book `id` is hidden from Home's recently read list.
pub fn is_hidden_recent(id: &str) -> bool {
    store().stats.hidden_recent.contains(id)
}

const MAX_SYNC_SESSION_SECS: f64 = 86_400.0 * 7.0;
const MAX_SYNC_SESSION_CHARS: u64 = 50_000_000;
const MAX_SYNC_SESSION_AUDIO_MS: u64 = 86_400_000 * 7;
const MAX_SYNC_SESSION_TITLE_BYTES: usize = 512;

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    s[..end].to_owned()
}

fn is_valid_sync_session_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 64 && !id.chars().any(char::is_control)
}

fn make_unique_sync_session_id(
    seen: &HashSet<String>,
    prefix: &str,
    start: u64,
    end: u64,
    seq: usize,
) -> String {
    let base = format!("d-{prefix}-{start}-{end}-{seq}");
    let base = if base.len() <= 56 {
        base
    } else {
        format!("d-{prefix}-{:x}-{seq}", start ^ end.rotate_left(17))
    };
    if is_valid_sync_session_id(&base) && !seen.contains(&base) {
        return base;
    }
    for n in 2usize.. {
        let candidate = format!("{base}-{n}");
        if candidate.len() <= 64 && !seen.contains(&candidate) {
            return candidate;
        }
        if candidate.len() > 64 {
            let short = format!("d-{prefix}-{seq}-{n}");
            if short.len() <= 64 && !seen.contains(&short) {
                return short;
            }
        }
    }
    unreachable!()
}

fn clamp_session_secs(secs: f64) -> u32 {
    if secs.is_finite() {
        secs.round().clamp(0.0, MAX_SYNC_SESSION_SECS) as u32
    } else {
        0
    }
}

fn clamp_session_audio_ms(secs: f64) -> u64 {
    if secs.is_finite() {
        ((secs.clamp(0.0, MAX_SYNC_SESSION_SECS) * 1000.0).round() as u64)
            .min(MAX_SYNC_SESSION_AUDIO_MS)
    } else {
        0
    }
}

/// Export reading sessions from `stats` with guaranteed-valid, globally unique IDs,
/// UTF-8 byte-bounded titles, and clamped totals. Returns `(sessions, dirty_book_ids)`.
pub fn export_sync_sessions_from(
    stats: &mut ReadingStats,
    max: usize,
) -> (Vec<hanstat_sync::lan::SyncSession>, Vec<String>) {
    let day_start = stats.settings.day_start_hour;
    let mut dirty_books = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut out = Vec::new();
    for (book_id, book) in &mut stats.books {
        if !hanstat_sync::lan::is_book_id(book_id) {
            continue;
        }
        let prefix = &book_id[..12];
        let book_title = truncate_utf8_bytes(&book.title, MAX_SYNC_SESSION_TITLE_BYTES);
        let mut book_dirty = false;
        for (seq, sess) in book.sessions.iter_mut().enumerate() {
            if sess.totals.is_empty() {
                continue;
            }
            let id = match &sess.id {
                Some(id) if is_valid_sync_session_id(id) && !seen_ids.contains(id) => id.clone(),
                _ => {
                    let generated =
                        make_unique_sync_session_id(&seen_ids, prefix, sess.start, sess.end, seq);
                    sess.id = Some(generated.clone());
                    book_dirty = true;
                    generated
                }
            };
            seen_ids.insert(id.clone());
            let day_epoch = local_day(sess.start as f64, day_start);
            out.push(hanstat_sync::lan::SyncSession {
                id,
                book_id: book_id.clone(),
                book_title: book_title.clone(),
                korean: book.lang.is_ko(),
                lang: Some(book.lang),
                day_epoch,
                started_secs: sess.start,
                ended_secs: sess.end.max(sess.start),
                read_secs: clamp_session_secs(sess.totals.read_secs),
                read_chars: sess.totals.read_chars.min(MAX_SYNC_SESSION_CHARS),
                listen_secs: clamp_session_secs(sess.totals.listen_secs),
                listen_chars: sess.totals.listen_chars.min(MAX_SYNC_SESSION_CHARS),
                page_turns: 0,
                audio_secs_ms: clamp_session_audio_ms(sess.totals.audio_secs),
                audio_chars: sess.totals.audio_chars.min(MAX_SYNC_SESSION_CHARS),
                start_progress_bps: sess
                    .start_progress
                    .and_then(hanstat_stats::stats::progress_to_bps),
                end_progress_bps: sess
                    .end_progress
                    .and_then(hanstat_stats::stats::progress_to_bps),
            });
        }
        if book_dirty {
            dirty_books.push(book_id.clone());
        }
    }
    out.sort_by_key(|sess| std::cmp::Reverse(sess.started_secs));
    out.truncate(max);
    out.reverse();
    (out, dirty_books)
}

/// Export desktop reading sessions with stable IDs for cross-device sync.
/// Legacy desktop sessions without a stored ID (or with duplicate/invalid IDs)
/// are assigned a deterministic unique ID derived from `(book_id, start, end, seq)`.
pub fn export_sync_sessions() -> Vec<hanstat_sync::lan::SyncSession> {
    export_newest_sessions(hanstat_sync::lan::MAX_SYNC_SESSIONS)
}

/// The newest `max` of them.
pub fn export_newest_sessions(max: usize) -> Vec<hanstat_sync::lan::SyncSession> {
    let (out, has_dirty) = {
        let mut s = store();
        let (out, dirty_books) = export_sync_sessions_from(&mut s.stats, max);
        let has_dirty = !dirty_books.is_empty();
        for id in dirty_books {
            s.dirty.insert(id);
            s.revision += 1;
        }
        (out, has_dirty)
    };
    if has_dirty {
        let _ = save();
    }
    out
}

/// Idempotently merge incoming sessions into `stats` with global `session.id`
/// deduplication across all books (preventing double-counting after `rekey`).
/// Returns `(changed_books, applied_sessions)`.
pub fn merge_sessions_into_counted(
    stats: &mut ReadingStats,
    incoming: &[hanstat_sync::lan::SyncSession],
) -> (BTreeSet<String>, usize) {
    merge_sessions_into_counted_with_tombstones(
        stats,
        incoming,
        &hanstat_sync::lan::SyncTombstones::default(),
    )
}

pub fn merge_sessions_into_counted_with_tombstones(
    stats: &mut ReadingStats,
    incoming: &[hanstat_sync::lan::SyncSession],
    tombstones: &hanstat_sync::lan::SyncTombstones,
) -> (BTreeSet<String>, usize) {
    let day_start = stats.settings.day_start_hour;
    let mut changed_books = BTreeSet::new();
    let mut applied_sessions = 0usize;

    // Build global index: session_id -> owning book_id so a rekeyed book's sessions
    // update or migrate cleanly instead of being duplicated across two books.
    let mut global_index: HashMap<String, String> = HashMap::new();
    for (bid, book) in &stats.books {
        for sess in &book.sessions {
            if let Some(sid) = sess.id.as_deref().filter(|id| !id.trim().is_empty()) {
                global_index
                    .entry(sid.to_owned())
                    .or_insert_with(|| bid.clone());
            }
        }
    }

    for s in incoming {
        if !hanstat_sync::lan::is_book_id(&s.book_id) || s.id.trim().is_empty() {
            continue;
        }
        if !hanstat_stats::stats::session_survives_tombstones(s, tombstones) {
            continue;
        }
        let next_day = Day {
            read_secs: f64::from(s.read_secs),
            read_chars: s.read_chars,
            listen_secs: f64::from(s.listen_secs),
            listen_chars: s.listen_chars,
            audio_secs: (s.audio_secs_ms as f64) / 1000.0,
            audio_chars: s.audio_chars,
        };
        if next_day.is_empty() {
            continue;
        }
        let target_book_id = tombstones
            .resolve_rekey_target(&s.book_id)
            .unwrap_or(&s.book_id)
            .to_owned();

        // If this session ID already exists under a DIFFERENT book ID:
        // - If the old book was rekeyed into target_book_id, move the session to target_book_id.
        // - Otherwise, merge totals into the existing owning book without inserting a duplicate!
        let effective_book_id = if let Some(prev_bid) = global_index.get(&s.id).cloned() {
            if prev_bid != target_book_id {
                let prev_rekeyed = tombstones
                    .resolve_rekey_target(&prev_bid)
                    .is_some_and(|dest| dest == target_book_id);
                if prev_rekeyed {
                    if let Some(prev_book) = stats.books.get_mut(&prev_bid)
                        && let Some(pos) = prev_book
                            .sessions
                            .iter()
                            .position(|sess| sess.id.as_deref() == Some(s.id.as_str()))
                    {
                        let moved = prev_book.sessions.remove(pos);
                        let moved_day = local_day(moved.start as f64, day_start);
                        if let Some(d) = prev_book.days.get_mut(&moved_day) {
                            d.read_secs = (d.read_secs - moved.totals.read_secs).max(0.0);
                            d.read_chars = d.read_chars.saturating_sub(moved.totals.read_chars);
                            d.listen_secs = (d.listen_secs - moved.totals.listen_secs).max(0.0);
                            d.listen_chars =
                                d.listen_chars.saturating_sub(moved.totals.listen_chars);
                            d.audio_secs = (d.audio_secs - moved.totals.audio_secs).max(0.0);
                            d.audio_chars = d.audio_chars.saturating_sub(moved.totals.audio_chars);
                            if d.is_empty() {
                                prev_book.days.remove(&moved_day);
                            }
                        }
                        changed_books.insert(prev_bid.clone());
                        let dest_book = stats.books.entry(target_book_id.clone()).or_default();
                        dest_book
                            .days
                            .entry(moved_day)
                            .or_default()
                            .add(&moved.totals);
                        dest_book.sessions.push(moved);
                        changed_books.insert(target_book_id.clone());
                        global_index.insert(s.id.clone(), target_book_id.clone());
                    }
                    target_book_id.clone()
                } else {
                    prev_bid
                }
            } else {
                prev_bid
            }
        } else {
            target_book_id.clone()
        };

        let book = stats.books.entry(effective_book_id.clone()).or_default();
        if book.title.is_empty() && !s.book_title.is_empty() {
            book.title = s.book_title.clone();
        }
        if !s.lang().is_zh() {
            book.lang = s.lang();
        }
        if let Some(existing) = book
            .sessions
            .iter_mut()
            .find(|sess| sess.id.as_deref() == Some(s.id.as_str()))
        {
            let mut cur_totals = hanstat_stats::stats::SessionTotals {
                read_secs: existing.totals.read_secs,
                read_chars: existing.totals.read_chars,
                listen_secs: existing.totals.listen_secs,
                listen_chars: existing.totals.listen_chars,
                audio_secs: existing.totals.audio_secs,
                audio_chars: existing.totals.audio_chars,
            };
            let inc_totals = hanstat_stats::stats::SessionTotals {
                read_secs: next_day.read_secs,
                read_chars: next_day.read_chars,
                listen_secs: next_day.listen_secs,
                listen_chars: next_day.listen_chars,
                audio_secs: next_day.audio_secs,
                audio_chars: next_day.audio_chars,
            };
            let delta = hanstat_stats::stats::merge_session_totals(&mut cur_totals, &inc_totals);
            let inc_start_prog = s
                .start_progress_bps
                .and_then(hanstat_stats::stats::bps_to_progress);
            let inc_end_prog = s
                .end_progress_bps
                .and_then(hanstat_stats::stats::bps_to_progress);
            let mut progress_changed = false;
            if existing.start_progress.is_none() && inc_start_prog.is_some() {
                existing.start_progress = inc_start_prog;
                progress_changed = true;
            }
            if let Some(ep) = inc_end_prog
                && (existing.end_progress.is_none()
                    || s.ended_secs > existing.end
                    || (s.ended_secs == existing.end
                        && existing.end_progress.is_some_and(|cur| ep > cur + 1e-4)))
            {
                existing.end_progress = Some(ep);
                progress_changed = true;
            }
            if delta.is_significant() {
                existing.totals.read_secs = cur_totals.read_secs;
                existing.totals.read_chars = cur_totals.read_chars;
                existing.totals.listen_secs = cur_totals.listen_secs;
                existing.totals.listen_chars = cur_totals.listen_chars;
                existing.totals.audio_secs = cur_totals.audio_secs;
                existing.totals.audio_chars = cur_totals.audio_chars;
                existing.end = existing.end.max(s.ended_secs);
                book.days.entry(s.day_epoch).or_default().add(&Day {
                    read_secs: delta.read_secs,
                    read_chars: delta.read_chars,
                    listen_secs: delta.listen_secs,
                    listen_chars: delta.listen_chars,
                    audio_secs: delta.audio_secs,
                    audio_chars: delta.audio_chars,
                });
                changed_books.insert(effective_book_id.clone());
                applied_sessions += 1;
            } else if progress_changed {
                changed_books.insert(effective_book_id.clone());
                applied_sessions += 1;
            }
        } else {
            if s.started_secs > 0 {
                book.first_read = Some(
                    book.first_read
                        .map_or(s.started_secs, |prev| prev.min(s.started_secs)),
                );
            }
            book.days.entry(s.day_epoch).or_default().add(&next_day);
            book.sessions.push(Session {
                id: Some(s.id.clone()),
                start: s.started_secs,
                end: s.ended_secs.max(s.started_secs),
                totals: next_day,
                start_progress: s
                    .start_progress_bps
                    .and_then(hanstat_stats::stats::bps_to_progress),
                end_progress: s
                    .end_progress_bps
                    .and_then(hanstat_stats::stats::bps_to_progress),
            });
            global_index.insert(s.id.clone(), effective_book_id.clone());
            changed_books.insert(effective_book_id.clone());
            applied_sessions += 1;
        }
    }
    (changed_books, applied_sessions)
}

/// Idempotently merge incoming sessions into `stats`, returning the set of book IDs modified.
pub fn merge_sessions_into(
    stats: &mut ReadingStats,
    incoming: &[hanstat_sync::lan::SyncSession],
) -> BTreeSet<String> {
    merge_sessions_into_counted(stats, incoming).0
}

/// Idempotently merge incoming cross-device sessions and persist them to SQLite.
/// Returns the number of sessions newly added or updated.
pub fn merge_sync_sessions(incoming: &[hanstat_sync::lan::SyncSession]) -> Result<usize, String> {
    merge_sync_sessions_with_tombstones(incoming, &hanstat_sync::lan::SyncTombstones::default())
}

/// Idempotently merge incoming cross-device sessions while skipping any session that ended
/// at or before a book/global reading-stats reset watermark in `tombstones`.
pub fn merge_sync_sessions_with_tombstones(
    incoming: &[hanstat_sync::lan::SyncSession],
    tombstones: &hanstat_sync::lan::SyncTombstones,
) -> Result<usize, String> {
    if let Some(error) = problem() {
        return Err(error);
    }
    let pruned = prune_deleted_sessions(&tombstones.deleted_sessions);
    if incoming.is_empty() {
        if pruned {
            save()?;
        }
        return Ok(0);
    }
    let filtered: Vec<hanstat_sync::lan::SyncSession> = incoming
        .iter()
        .filter(|s| hanstat_stats::stats::session_survives_tombstones(s, tombstones))
        .cloned()
        .collect();
    if filtered.is_empty() {
        if pruned {
            save()?;
        }
        return Ok(0);
    }
    let (changed, applied) = {
        let mut s = store();
        let (changed, applied) =
            merge_sessions_into_counted_with_tombstones(&mut s.stats, &filtered, tombstones);
        for id in &changed {
            s.removed.remove(id);
            s.dirty.insert(id.clone());
        }
        if !changed.is_empty() {
            s.revision += 1;
        }
        (changed, applied)
    };
    if !changed.is_empty() || pruned {
        save()?;
    }
    Ok(applied)
}

pub fn export_tracker_sync_settings() -> hanstat_sync::lan::TrackerSyncSettings {
    let s = store();
    let day = local_day(now(), s.stats.settings.day_start_hour);
    let goal = s.stats.goal_on(day);
    hanstat_sync::lan::TrackerSyncSettings {
        daily_goal_minutes: goal.map_or(0, |g| g.minutes),
        daily_goal_chars: goal.map_or(0, |g| g.chars.min(200_000) as u32),
        idle_minutes: s
            .stats
            .settings
            .idle_mins
            .min(hanstat_stats::stats::MAX_IDLE_MINS),
        day_start_hour: s.stats.settings.day_start_hour.min(23) as u8,
        week_start_day: Some(s.stats.settings.week_start_day.min(6)),
        auto_start: s.stats.settings.auto_start,
        goal_listening: s.stats.settings.goal_listening,
        speed_audio: s.stats.settings.speed_audio,
        session_summary_popup: s.stats.settings.session_summary_popup,
        session_merge_gap_minutes: Some(
            s.stats
                .settings
                .session_merge_gap_mins
                .min(hanstat_stats::stats::MAX_SESSION_MERGE_GAP_MINS),
        ),
        reminders: Some(hanstat_sync::lan::ReminderSync {
            on: s.stats.settings.remind_on,
            aloud: s.stats.settings.remind_aloud,
            cat: Some(s.stats.settings.remind_cat.id().to_owned()),
            eyes_on: s.stats.settings.remind_eyes_on,
            eyes_mins: s
                .stats
                .settings
                .remind_eyes_mins
                .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES),
            posture_on: s.stats.settings.remind_posture_on,
            posture_mins: s
                .stats
                .settings
                .remind_posture_mins
                .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES),
            water_on: s.stats.settings.remind_water_on,
            water_mins: s
                .stats
                .settings
                .remind_water_mins
                .clamp(reminders::MIN_MINUTES, reminders::MAX_MINUTES),
        }),
    }
}

pub fn apply_tracker_sync_settings(
    incoming: hanstat_sync::lan::TrackerSyncSettings,
    edited_at: u64,
) -> Result<(), String> {
    if let Some(error) = problem() {
        return Err(error);
    }
    {
        let mut s = store();
        let set = &mut s.stats.settings;
        set.idle_mins = incoming
            .idle_minutes
            .min(hanstat_stats::stats::MAX_IDLE_MINS);
        set.day_start_hour = u32::from(incoming.day_start_hour.min(23));
        if let Some(w) = incoming.week_start_day {
            set.week_start_day = w.min(6);
        }
        set.auto_start = incoming.auto_start;
        set.goal_listening = incoming.goal_listening;
        set.speed_audio = incoming.speed_audio;
        set.session_summary_popup = incoming.session_summary_popup;
        if let Some(m) = incoming.session_merge_gap_minutes {
            set.session_merge_gap_mins = m.min(hanstat_stats::stats::MAX_SESSION_MERGE_GAP_MINS);
        }
        set.apply_reminder_sync(incoming.reminders.as_ref());
        let today = local_day(now(), set.day_start_hour);
        let minutes = incoming.daily_goal_minutes.min(600);
        let chars = u64::from(incoming.daily_goal_chars.min(200_000));
        if s.stats.goal_on(today).map(|g| (g.minutes, g.chars)) != Some((minutes, chars)) {
            s.stats.set_goal_at(today, minutes, chars, edited_at);
        }
        s.meta_dirty = true;
        s.revision += 1;
    }
    save()
}

/// Remove every book's reading stats: time, characters, days, sessions and
/// the first-read and finished dates. Where each book was left, the goals
/// and the settings stay. The saved database is copied first, and nothing
/// is removed if that fails; the copy's path is returned (`None`: nothing
/// was saved yet). A book open in the reader must restart its session
/// (`Tracker::restart`).
pub fn reset_all() -> Result<Option<std::path::PathBuf>, String> {
    if let Some(msg) = problem() {
        return Err(msg);
    }
    save()?;
    flush();
    let p = path();
    let backup = if cfg!(test) || !p.exists() {
        None
    } else {
        Some(backup(&p)?)
    };
    let erased: Vec<String> = {
        let mut s = store();
        let ids = s
            .stats
            .books
            .values()
            .flat_map(|b| b.sessions.iter().filter_map(|x| x.id.clone()))
            .filter(|sid| !sid.trim().is_empty())
            .collect();
        s.clear_books();
        ids
    };
    save()?;
    for sid in erased {
        crate::progress_history::send(serde_json::json!({"op":"erase","session":sid}));
    }
    Ok(backup)
}

/// [`reset_all`] for a restored backup that replaces this profile: the goals,
/// lookups, hidden books and the Library's places go too, so nothing of the
/// old profile mixes with the new one.
pub fn reset_for_replace() -> Result<(), String> {
    reset_all()?;
    {
        let mut guard = store();
        let s = &mut *guard;
        s.stats.goals.clear();
        s.stats.hidden_recent.clear();
        s.stats.sync_meta = StatsSyncMeta::default();
        s.lookups_dirty.clear();
        s.lookups_removed
            .extend(std::mem::take(&mut s.stats.lookups).into_keys());
        let mut gone = Vec::new();
        s.stats.places.retain(|id, _| {
            let keep = !hanstat_sync::lan::is_book_id(id);
            if !keep {
                gone.push(id.clone());
            }
            keep
        });
        s.places_dirty.retain(|id| !gone.contains(id));
        s.places_removed.extend(gone);
        s.meta_dirty = true;
        s.revision += 1;
    }
    save()
}

/// A copy of the database at `p`, beside it: `reading-stats-before-reset-
/// <date>.sqlite` (then `-2`, `-3`… on the same day).
fn backup(p: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let day = local_day(now(), with(|s| s.settings.day_start_hour));
    let dir = p.parent().unwrap_or(std::path::Path::new("."));
    let stem = format!("reading-stats-before-reset-{}", date(day));
    let mut out = dir.join(format!("{stem}.sqlite"));
    let mut n = 2;
    while out.exists() {
        out = dir.join(format!("{stem}-{n}.sqlite"));
        n += 1;
    }
    let c = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Cannot copy the reading stats: {e}"))?;
    c.execute("VACUUM INTO ?1", [out.to_string_lossy()])
        .map_err(|e| format!("Cannot copy the reading stats to {}: {e}", out.display()))?;
    Ok(out)
}

/// Book `old` is now book `new` (its file was rebuilt, so its Library id
/// changed): its stats move over, and its place to where `place` says it is in
/// the new file. [`save`] writes it.
pub fn rekey(old: &str, new: &str, place: impl FnOnce(LeftAt) -> LeftAt) {
    if old == new {
        return;
    }
    crate::progress_history::send(serde_json::json!({"op":"alias","old":old,"book":new}));
    let mut s = store();
    let day_start = s.stats.settings.day_start_hour;
    if let Some(old_book) = s.stats.books.remove(old) {
        if let Some(existing_new) = s.stats.books.get_mut(new) {
            if existing_new.title.is_empty() && !old_book.title.is_empty() {
                existing_new.title = old_book.title;
            }
            if existing_new.lang.is_zh() && !old_book.lang.is_zh() {
                existing_new.lang = old_book.lang;
            }
            existing_new.first_read = match (existing_new.first_read, old_book.first_read) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            existing_new.finished = match (existing_new.finished, old_book.finished) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            for sess in old_book.sessions {
                if let Some(sid) = sess.id.as_deref()
                    && existing_new
                        .sessions
                        .iter()
                        .any(|cur| cur.id.as_deref() == Some(sid))
                {
                    continue;
                }
                existing_new.sessions.push(sess);
            }
            rebuild_book_days(existing_new, day_start);
        } else {
            s.stats.books.insert(new.to_owned(), old_book);
        }
        s.dirty.remove(old);
        s.removed.insert(old.to_owned());
        s.removed.remove(new);
        s.dirty.insert(new.to_owned());
    }
    if let Some(p) = s.stats.places.remove(old) {
        let p = place(p);
        let cur = s.stats.places.get(new).copied();
        let p = cur.map_or(p, |cur| cur.or_later(p));
        if cur != Some(p) {
            s.stats.places.insert(new.to_owned(), p);
            s.places_removed.remove(new);
            s.places_dirty.insert(new.to_owned());
        }
        s.places_dirty.remove(old);
        s.places_removed.insert(old.to_owned());
    }
    if s.stats.hidden_recent.remove(old) {
        s.stats.hidden_recent.insert(new.to_owned());
        s.meta_dirty = true;
    }
    if let Some(mark) = s.stats.sync_meta.hidden_recent_marks.remove(old) {
        s.stats
            .sync_meta
            .hidden_recent_marks
            .entry(new.to_owned())
            .or_insert(mark);
        s.meta_dirty = true;
    }
    if let Some(mark) = s.stats.sync_meta.started_marks.remove(old) {
        let marks = &mut s.stats.sync_meta.started_marks;
        marks.entry(new.to_owned()).or_insert(mark);
        s.meta_dirty = true;
    }
    if let Some(at) = s.stats.sync_meta.finished_updated_at.remove(old) {
        let marks = &mut s.stats.sync_meta.finished_updated_at;
        let mark = marks.entry(new.to_owned()).or_insert(at);
        *mark = (*mark).max(at);
        s.meta_dirty = true;
    }
    s.revision += 1;
}

/// Where the reader left book `id`, if it is saved here.
pub fn left_at(id: &str) -> Option<LeftAt> {
    store().stats.places.get(id).copied()
}

/// The book among those `keep` accepts whose place moved last: the one last read.
pub fn last_read(keep: impl Fn(&str) -> bool) -> Option<String> {
    let s = store();
    s.stats
        .places
        .iter()
        .filter(|(id, _)| !s.stats.hidden_recent.contains(*id) && keep(id))
        .max_by_key(|(_, p)| p.saved)
        .map(|(id, _)| id.clone())
}

/// The reader left book `id` at `spine`, `offset`; [`save`] writes it.
pub fn set_left_at(id: &str, spine: usize, offset: usize, source: Option<u32>) {
    set_left_at_progress(id, spine, offset, source, None);
}

/// The reader left book `id` at `spine`, `offset`, with optional exact book
/// progress (`0.0..=1.0`); [`save`] writes it.
pub fn set_left_at_progress(
    id: &str,
    spine: usize,
    offset: usize,
    source: Option<u32>,
    progress: Option<f32>,
) {
    move_left_at(id, spine, offset, source, progress, None);
}

/// Another device left book `id` there at `at_ms` (0: not known when). The
/// book counts as read then, not now, and stays hidden from Recent unless that
/// was after it was hidden.
pub fn receive_left_at(
    id: &str,
    spine: usize,
    offset: usize,
    source: Option<u32>,
    progress: Option<f32>,
    at_ms: u64,
) {
    let at = if at_ms == 0 {
        now_ms()
    } else {
        at_ms.min(now_ms())
    };
    move_left_at(id, spine, offset, source, progress, Some(at));
}

fn move_left_at(
    id: &str,
    spine: usize,
    offset: usize,
    source: Option<u32>,
    progress: Option<f32>,
    received: Option<u64>,
) {
    let mut s = store();
    let progress = progress
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0));
    let prev = s.stats.places.get(id).copied();
    let spine_u32 = spine as u32;
    let offset_u64 = offset as u64;
    let same_pos =
        prev.is_some_and(|p| (p.spine, p.offset, p.source) == (spine_u32, offset_u64, source));
    let hidden_at = s.stats.sync_meta.hidden_recent_marks.get(id);
    let hidden_at = hidden_at.map_or(u64::MAX, |mark| mark.at);
    let unhid = received.is_none_or(|at| at > hidden_at) && s.stats.hidden_recent.remove(id);
    if unhid {
        s.stats.sync_meta.hidden_recent_marks.insert(
            id.to_owned(),
            hanstat_sync::lan::BookBoolMark {
                value: false,
                at: received.unwrap_or_else(now_ms).max(1),
            },
        );
        s.meta_dirty = true;
    }
    let next_progress = if same_pos {
        progress.or_else(|| prev.and_then(|p| p.progress))
    } else {
        progress
    };
    let (saved, saved_ms) = if let Some(ms) = received {
        (ms / 1000, ms)
    } else if same_pos && !unhid {
        (
            prev.map(|p| p.saved).unwrap_or_else(|| now() as u64),
            prev.map(|p| p.saved_ms_eff()).unwrap_or_else(now_ms),
        )
    } else {
        let ms = now_ms();
        (ms / 1000, ms)
    };
    let at = LeftAt {
        spine: spine_u32,
        offset: offset_u64,
        saved,
        source,
        progress: next_progress,
        saved_ms,
        exact: true,
    };
    if unhid || prev != Some(at) {
        s.stats.places.insert(id.to_owned(), at);
        s.places_dirty.insert(id.to_owned());
        s.places_removed.remove(id);
        s.revision += 1;
        let rev = s.revision;
        // Updating reading place does not change sessions or reading speed.
        for slot in s.speed.0.iter_mut().flatten() {
            slot.0 = rev;
        }
    }
}

/// Backfill cached `progress` (`0.0..=1.0`) for an existing saved place whose
/// `(spine, offset)` still matches, preserving its `saved` timestamp.
pub fn update_place_progress(id: &str, spine: u32, offset: u64, progress: f32) -> bool {
    if !progress.is_finite() {
        return false;
    }
    let clamped = progress.clamp(0.0, 1.0);
    let mut s = store();
    let Some(existing) = s.stats.places.get_mut(id) else {
        return false;
    };
    if existing.spine != spine || existing.offset != offset || existing.progress == Some(clamped) {
        return false;
    }
    existing.progress = Some(clamped);
    s.places_dirty.insert(id.to_owned());
    s.places_removed.remove(id);
    true
}

/// The place of `id` that an earlier version saved is really at `source`, with
/// `offset` counted characters before it. It keeps its time.
pub fn correct_place(id: &str, offset: u64, source: Option<u32>) {
    let mut s = store();
    let Some(place) = s.stats.places.get_mut(id) else {
        return;
    };
    (place.offset, place.source, place.exact) = (offset, source, true);
    s.places_dirty.insert(id.to_owned());
    s.places_removed.remove(id);
}

/// Backfill portable `source` offset for an existing saved place whose
/// `(spine, offset)` still matches, preserving its `saved` timestamp and `progress`.
pub fn update_place_source(id: &str, spine: u32, offset: u64, source: u32) -> bool {
    let mut s = store();
    let Some(existing) = s.stats.places.get_mut(id) else {
        return false;
    };
    if existing.spine != spine || existing.offset != offset || existing.source == Some(source) {
        return false;
    }
    existing.source = Some(source);
    s.places_dirty.insert(id.to_owned());
    s.places_removed.remove(id);
    true
}

/// The Chinese reading speed measured in the reader (characters a minute
/// over the last [`SPEED_DAYS`] days), once there is enough reading; kept
/// until the stats or the day change, so it is cheap to ask every frame.
pub fn measured_now() -> Option<f64> {
    measured_now_of(Lang::Zh)
}

/// [`measured_now`] of `lang` books (syllables a minute for Korean).
pub fn measured_now_of(lang: Lang) -> Option<f64> {
    let now = now();
    let mut s = store();
    let today = local_day(now, s.stats.settings.day_start_hour);
    if let Some((rev, day, v)) = s.speed[lang]
        && rev == s.revision
        && day == today
    {
        return v;
    }
    let v = s.stats.measured_speed_of(today, lang);
    s.speed[lang] = Some((s.revision, today, v));
    v
}

/// `word` (as the book wrote it) was looked up in book `book` at `now`
/// (Unix time), its popup shown for a second (`reader` decides):
/// counted. False for an empty word.
pub fn looked_up(word: &str, book: &str, now: u64, lang: Lang) -> bool {
    if word.is_empty() {
        return false;
    }
    let key = lookup_key(word, lang);
    let mut s = store();
    let e = s.stats.lookups.entry(key.clone()).or_default();
    if e.count == 0 {
        e.first = now;
    }
    e.count += 1;
    e.last = now;
    e.word = word.to_owned();
    e.book = book.to_owned();
    s.lookups_removed.remove(&key);
    s.lookups_dirty.insert(key);
    s.revision += 1;
    let rev = s.revision;
    // Counting a lookup does not change sessions or reading speed.
    for slot in s.speed.0.iter_mut().flatten() {
        slot.0 = rev;
    }
    true
}

/// A lookup's key: a Chinese word folded to Simplified; another
/// language's word as written, after `\0<tag>:` (`\0ko:`).
fn lookup_key(word: &str, lang: Lang) -> String {
    hanstat_sync::lan::lookup_key(word, lang)
}

/// The language of a lookup's key ([`lookup_key`]).
fn key_lang(key: &str) -> Lang {
    hanstat_sync::lan::lookup_key_lang(key)
}

/// How often `word` was looked up in this language.
pub fn lookup_of(word: &str, lang: Lang) -> Option<LookedUp> {
    store().stats.lookups.get(&lookup_key(word, lang)).cloned()
}

/// Every word looked up in `lang`.
pub fn lookups(lang: Lang) -> Vec<LookedUp> {
    store()
        .stats
        .lookups
        .iter()
        .filter(|(key, value)| {
            key_lang(key) == lang
                && (!lang.is_zh() || !value.word.chars().any(crate::korean::is_syllable))
        })
        .map(|(_, value)| value.clone())
        .collect()
}

/// Every word looked up, with its language (LAN sync).
pub fn all_lookups() -> Vec<(Lang, LookedUp)> {
    store()
        .stats
        .lookups
        .iter()
        .map(|(key, value)| (key_lang(key), value.clone()))
        .collect()
}

/// Lookups from another device (LAN sync), merged per word: the larger count,
/// the earliest first and the latest last lookup (word and book from the
/// latest), so syncing the same records again changes nothing. How many changed.
pub fn merge_lookups(incoming: &[(Lang, LookedUp)]) -> usize {
    let mut s = store();
    let mut changed = 0;
    for (lang, l) in incoming {
        if l.word.is_empty() || l.count == 0 {
            continue;
        }
        let key = lookup_key(&l.word, *lang);
        let cur = s.stats.lookups.get(&key).cloned().unwrap_or_default();
        let newer = if l.last > cur.last { l } else { &cur };
        let next = LookedUp {
            word: newer.word.clone(),
            count: cur.count.max(l.count),
            first: match (cur.first, l.first) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            },
            last: cur.last.max(l.last),
            book: newer.book.clone(),
        };
        if next != cur {
            s.stats.lookups.insert(key.clone(), next);
            s.lookups_removed.remove(&key);
            s.lookups_dirty.insert(key);
            changed += 1;
        }
    }
    if changed > 0 {
        s.revision += 1;
    }
    changed
}

/// Forget a word's lookups and record a cross-device removal tombstone.
pub fn forget_lookup(word: &str, lang: Lang) {
    let key = lookup_key(word, lang);
    crate::progress_history::send(serde_json::json!({"op":"erase","lang":lang.tag(),"word":word}));
    let ts = now_ms().max(1);
    let mut s = store();
    s.stats.sync_meta.lookup_removed.insert(key.clone(), ts);
    s.meta_dirty = true;
    if s.stats.lookups.remove(&key).is_some() {
        s.lookups_dirty.remove(&key);
        s.lookups_removed.insert(key);
    }
    s.revision += 1;
}

/// Snapshot of forgotten popup lookups (`lookup_key -> Unix ms`).
pub fn lookup_removed_snapshot() -> BTreeMap<String, u64> {
    store().stats.sync_meta.lookup_removed.clone()
}

/// Merge incoming forgotten-lookup tombstones and drop any local lookup
/// whose `last * 1000 <= removed_at_ms`. Returns whether anything changed.
pub fn merge_lookup_removed(incoming: &BTreeMap<String, u64>) -> bool {
    if incoming.is_empty() {
        return false;
    }
    let mut s = store();
    let mut changed = false;
    for (k, &ts) in incoming {
        if k.is_empty() || ts == 0 {
            continue;
        }
        let entry = s
            .stats
            .sync_meta
            .lookup_removed
            .entry(k.clone())
            .or_insert(0);
        if ts > *entry {
            *entry = ts;
            s.meta_dirty = true;
            changed = true;
        }
    }
    let to_drop: Vec<String> = s
        .stats
        .lookups
        .iter()
        .filter(|(k, l)| {
            s.stats
                .sync_meta
                .lookup_removed
                .get(*k)
                .copied()
                .is_some_and(|rem| rem > 0 && rem >= l.last.saturating_mul(1000))
        })
        .map(|(k, _)| k.clone())
        .collect();
    for k in to_drop {
        s.stats.lookups.remove(&k);
        s.lookups_dirty.remove(&k);
        s.lookups_removed.insert(k);
        changed = true;
    }
    if changed {
        s.revision += 1;
    }
    changed
}

/// Export dated daily-goal history and per-book finished timestamps for sync.
pub fn export_goal_history_sync() -> hanstat_sync::lan::GoalHistorySync {
    let s = store();
    let goals = s
        .stats
        .goals
        .iter()
        .map(|g| hanstat_sync::lan::GoalHistoryEntrySync {
            from_day: g.from_day,
            minutes: g.minutes,
            chars: g.chars,
            updated_at: s
                .stats
                .sync_meta
                .goal_updated_at
                .get(&g.from_day)
                .copied()
                .unwrap_or(0),
        })
        .collect();
    let mut book_finished = BTreeMap::new();
    for (bid, book) in &s.stats.books {
        if !hanstat_sync::lan::is_book_id(bid) {
            continue;
        }
        if let Some(fin) = book.finished {
            let at = s
                .stats
                .sync_meta
                .finished_updated_at
                .get(bid)
                .copied()
                .unwrap_or_else(|| fin.saturating_mul(1000));
            book_finished.insert(
                bid.clone(),
                hanstat_sync::lan::BookFinishedMark {
                    finished_secs: Some(fin),
                    at,
                },
            );
        } else if let Some(&at) = s.stats.sync_meta.finished_updated_at.get(bid)
            && at > 0
        {
            book_finished.insert(
                bid.clone(),
                hanstat_sync::lan::BookFinishedMark {
                    finished_secs: None,
                    at,
                },
            );
        }
    }
    // A reset or a clear may have no remaining book row to export.
    for (id, &at) in &s.stats.sync_meta.finished_updated_at {
        if at > 0 && hanstat_sync::lan::is_book_id(id) {
            book_finished
                .entry(id.clone())
                .or_insert(hanstat_sync::lan::BookFinishedMark {
                    finished_secs: None,
                    at,
                });
        }
    }
    let mut book_started = s.stats.sync_meta.started_marks.clone();
    book_started.retain(|id, _| hanstat_sync::lan::is_book_id(id));
    hanstat_sync::lan::GoalHistorySync {
        goals,
        book_finished,
        book_started,
    }
}

/// Merge incoming dated goal history and book finished timestamps.
pub fn merge_goal_history_sync(
    incoming: &hanstat_sync::lan::GoalHistorySync,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_goal_history_sync();
    if !local.merge(incoming) {
        return Ok(false);
    }
    {
        let mut s = store();
        s.stats.goals = local
            .goals
            .iter()
            .map(|g| Goal {
                from_day: g.from_day,
                minutes: g.minutes,
                chars: g.chars,
            })
            .collect();
        for g in &local.goals {
            if g.updated_at > 0 {
                s.stats
                    .sync_meta
                    .goal_updated_at
                    .insert(g.from_day, g.updated_at);
            }
        }
        s.stats.sync_meta.started_marks.extend(local.book_started);
        for (bid, mark) in &local.book_finished {
            if mark.at > 0 {
                s.stats
                    .sync_meta
                    .finished_updated_at
                    .insert(bid.clone(), mark.at);
            }
            if let Some(book) = s.stats.books.get_mut(bid) {
                if book.finished != mark.finished_secs {
                    book.finished = mark.finished_secs;
                    s.dirty.insert(bid.clone());
                }
            } else if let Some(fin) = mark.finished_secs {
                let b = BookStats {
                    finished: Some(fin),
                    ..Default::default()
                };
                s.stats.books.insert(bid.clone(), b);
                s.dirty.insert(bid.clone());
            }
        }
        s.meta_dirty = true;
        s.revision += 1;
    }
    save()?;
    Ok(true)
}

/// Export hidden-from-recently-read state for sync.
pub fn export_hidden_recent_sync() -> hanstat_sync::lan::HiddenRecentSync {
    let s = store();
    let mut books = s.stats.sync_meta.hidden_recent_marks.clone();
    for bid in &s.stats.hidden_recent {
        if hanstat_sync::lan::is_book_id(bid) {
            books
                .entry(bid.clone())
                .or_insert(hanstat_sync::lan::BookBoolMark { value: true, at: 1 });
        }
    }
    books.retain(|bid, _| hanstat_sync::lan::is_book_id(bid));
    hanstat_sync::lan::HiddenRecentSync { books }
}

/// Merge incoming hidden-from-recently-read state.
pub fn merge_hidden_recent_sync(
    incoming: &hanstat_sync::lan::HiddenRecentSync,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_hidden_recent_sync();
    if !local.merge(incoming) {
        return Ok(false);
    }
    {
        let mut s = store();
        for (bid, mark) in &local.books {
            s.stats
                .sync_meta
                .hidden_recent_marks
                .insert(bid.clone(), *mark);
            if mark.value {
                s.stats.hidden_recent.insert(bid.clone());
            } else {
                s.stats.hidden_recent.remove(bid);
            }
        }
        s.meta_dirty = true;
        s.revision += 1;
    }
    save()?;
    Ok(true)
}

/// Changes with every change to the stats.
pub fn revision() -> u64 {
    store().revision
}

/// Queue what changed for the writer thread. An error: the last write
/// failed, or the database couldn't be read (said once).
pub fn save() -> Result<(), String> {
    let mut s = store();
    if let Some((msg, told)) = &mut s.broken {
        let first = !*told;
        *told = true;
        return if first { Err(msg.clone()) } else { Ok(()) };
    }
    if cfg!(test)
        || (s.dirty.is_empty()
            && s.removed.is_empty()
            && !s.meta_dirty
            && s.places_dirty.is_empty()
            && s.places_removed.is_empty()
            && s.lookups_dirty.is_empty()
            && s.lookups_removed.is_empty())
    {
        return writer::take_error().map_or(Ok(()), Err);
    }
    let dirty = std::mem::take(&mut s.dirty);
    let meta_dirty = std::mem::take(&mut s.meta_dirty);
    let batch = db::Batch {
        books: dirty
            .into_iter()
            .filter_map(|id| s.stats.books.get(&id).cloned().map(|b| (id, b)))
            .collect(),
        removed: std::mem::take(&mut s.removed).into_iter().collect(),
        meta: meta_dirty.then(|| {
            (
                s.stats.settings.clone(),
                s.stats.goals.clone(),
                s.stats.hidden_recent.clone(),
            )
        }),
        sync_meta: if s.stats.sync_meta.is_empty() && !meta_dirty {
            None
        } else {
            Some(s.stats.sync_meta.clone())
        },
        places: std::mem::take(&mut s.places_dirty)
            .into_iter()
            .filter_map(|id| s.stats.places.get(&id).map(|p| (id, *p)))
            .collect(),
        places_removed: std::mem::take(&mut s.places_removed).into_iter().collect(),
        lookups: std::mem::take(&mut s.lookups_dirty)
            .into_iter()
            .filter_map(|k| s.stats.lookups.get(&k).cloned().map(|l| (k, l)))
            .collect(),
        lookups_removed: std::mem::take(&mut s.lookups_removed).into_iter().collect(),
    };
    drop(s);
    writer::queue(path(), batch);
    writer::take_error().map_or(Ok(()), Err)
}

/// Why the saved stats couldn't be read, if they couldn't.
pub fn problem() -> Option<String> {
    store().broken.as_ref().map(|b| b.0.clone())
}

/// Wait until everything queued is written (on exit).
pub fn flush() {
    writer::flush();
    crate::progress_history::flush();
}

/// Flush any pending reading-stats changes to disk and close the background
/// SQLite connection so `reading-stats.sqlite` can be moved cleanly on Windows.
pub fn close_connection() {
    let _ = save();
    writer::close_connection();
    crate::progress_history::flush();
}

/// Drop the in-memory cache so the next access reloads `reading-stats.sqlite`
/// from the current [`crate::models::app_dir`].
pub fn reload_from_disk() {
    writer::close_connection();
    let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    *s = Store::new();
}

/// The database: one row per book, per book and day, per session and per
/// goal change, and the settings as JSON (new fields need no migration).
mod db {
    use super::{
        BookStats, Day, Goal, LeftAt, LookedUp, ReadingStats, Session, StatsSyncMeta,
        TrackerSettings,
    };
    use rusqlite::{Connection, params};
    use std::collections::BTreeSet;
    use std::path::Path;

    /// `PRAGMA user_version`: a database from a newer build isn't touched.
    const VERSION: i32 = 1;

    pub struct Batch {
        pub books: Vec<(String, BookStats)>,
        pub removed: Vec<String>,
        pub meta: Option<(TrackerSettings, Vec<Goal>, BTreeSet<String>)>,
        pub sync_meta: Option<StatsSyncMeta>,
        pub places: Vec<(String, LeftAt)>,
        pub places_removed: Vec<String>,
        pub lookups: Vec<(String, LookedUp)>,
        pub lookups_removed: Vec<String>,
    }

    pub fn open(path: &Path) -> Result<Connection, String> {
        let c = Connection::open(path).map_err(|e| e.to_string())?;
        c.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        // WAL: a crash or power cut loses at most the transaction being
        // written, never the file; FULL syncs every commit.
        c.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        c.pragma_update(None, "synchronous", "FULL")
            .map_err(|e| e.to_string())?;
        let v: i32 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if v > VERSION {
            return Err(format!(
                "they were saved by a newer 夜读 (format {v}, this one reads {VERSION})"
            ));
        }
        c.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS books (
                 id TEXT PRIMARY KEY, title TEXT NOT NULL, han_total INTEGER NOT NULL,
                 first_read INTEGER, finished INTEGER, debt INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS days (
                 book TEXT NOT NULL, day INTEGER NOT NULL,
                 read_secs REAL NOT NULL, read_chars INTEGER NOT NULL,
                 listen_secs REAL NOT NULL, listen_chars INTEGER NOT NULL,
                 PRIMARY KEY (book, day)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS sessions (
                 book TEXT NOT NULL, seq INTEGER NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
                 read_secs REAL NOT NULL, read_chars INTEGER NOT NULL,
                 listen_secs REAL NOT NULL, listen_chars INTEGER NOT NULL,
                 PRIMARY KEY (book, seq)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS goals (
                 from_day INTEGER PRIMARY KEY, minutes INTEGER NOT NULL, chars INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS places (
                 book TEXT PRIMARY KEY, spine INTEGER NOT NULL, offset INTEGER NOT NULL,
                 saved INTEGER NOT NULL, source INTEGER, progress REAL);
             CREATE TABLE IF NOT EXISTS lookups (
                 key TEXT PRIMARY KEY, word TEXT NOT NULL, count INTEGER NOT NULL,
                 first INTEGER NOT NULL, last INTEGER NOT NULL, book TEXT NOT NULL)
                 WITHOUT ROWID;
             COMMIT;",
        )
        .map_err(|e| e.to_string())?;
        // Added for Korean books. Builds before it read and write the
        // columns they name, so the format stays 1: a book they write again
        // is Chinese until a newer build reads it in the reader again.
        let has_korean = c
            .prepare("SELECT 1 FROM pragma_table_info('books') WHERE name = 'korean'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_korean {
            c.execute(
                "ALTER TABLE books ADD COLUMN korean INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .map_err(|e| e.to_string())?;
        }
        // A book's language as a tag (`ja`), for languages after Korean.
        // `korean` is still written: older builds read it, and a book they
        // write again keeps `korean` and loses `lang` (NULL), reading back
        // as Chinese or Korean.
        let has_lang = c
            .prepare("SELECT 1 FROM pragma_table_info('books') WHERE name = 'lang'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_lang {
            c.execute("ALTER TABLE books ADD COLUMN lang TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        let has_source = c
            .prepare("SELECT 1 FROM pragma_table_info('places') WHERE name = 'source'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_source {
            c.execute("ALTER TABLE places ADD COLUMN source INTEGER", [])
                .map_err(|e| e.to_string())?;
        }
        let has_progress = c
            .prepare("SELECT 1 FROM pragma_table_info('places') WHERE name = 'progress'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_progress {
            c.execute("ALTER TABLE places ADD COLUMN progress REAL", [])
                .map_err(|e| e.to_string())?;
        }
        let has_saved_ms = c
            .prepare("SELECT 1 FROM pragma_table_info('places') WHERE name = 'saved_ms'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_saved_ms {
            c.execute("ALTER TABLE places ADD COLUMN saved_ms INTEGER", [])
                .map_err(|e| e.to_string())?;
        }
        // Builds before it leave it out, so a place they save is NULL again.
        let has_exact = c
            .prepare("SELECT 1 FROM pragma_table_info('places') WHERE name = 'exact'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_exact {
            c.execute("ALTER TABLE places ADD COLUMN exact INTEGER", [])
                .map_err(|e| e.to_string())?;
        }
        // Read aloud measured by sentence (speed only). Like `korean`, the
        // format stays 1: builds before them keep reading and writing the
        // columns they name, and a book they write again loses its audio
        // figures (0 by default), which only speed uses.
        for table in ["days", "sessions"] {
            let has_audio = c
                .prepare(&format!(
                    "SELECT 1 FROM pragma_table_info('{table}') WHERE name = 'audio_secs'"
                ))
                .and_then(|mut q| q.exists([]))
                .map_err(|e| e.to_string())?;
            if !has_audio {
                c.execute_batch(&format!(
                    "BEGIN;
                     ALTER TABLE {table} ADD COLUMN audio_secs REAL NOT NULL DEFAULT 0;
                     ALTER TABLE {table} ADD COLUMN audio_chars INTEGER NOT NULL DEFAULT 0;
                     COMMIT;"
                ))
                .map_err(|e| e.to_string())?;
            }
        }
        let has_sync_id = c
            .prepare("SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'sync_id'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_sync_id {
            c.execute("ALTER TABLE sessions ADD COLUMN sync_id TEXT", [])
                .map_err(|e| e.to_string())?;
        }
        let has_start_progress = c
            .prepare("SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'start_progress'")
            .and_then(|mut q| q.exists([]))
            .map_err(|e| e.to_string())?;
        if !has_start_progress {
            c.execute_batch(
                "BEGIN;
                 ALTER TABLE sessions ADD COLUMN start_progress REAL;
                 ALTER TABLE sessions ADD COLUMN end_progress REAL;
                 COMMIT;",
            )
            .map_err(|e| e.to_string())?;
        }
        if v < VERSION {
            c.pragma_update(None, "user_version", VERSION)
                .map_err(|e| e.to_string())?;
        }
        Ok(c)
    }

    pub fn read(c: &Connection) -> Result<ReadingStats, String> {
        let e = |e: rusqlite::Error| e.to_string();
        let mut s = ReadingStats::default();
        if let Some(json) = c
            .query_row("SELECT value FROM meta WHERE key = 'settings'", [], |r| {
                r.get::<_, String>(0)
            })
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })
            .map_err(e)?
        {
            s.settings = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        }
        if let Some(json) = c
            .query_row(
                "SELECT value FROM meta WHERE key = 'hidden_recent'",
                [],
                |r| r.get::<_, String>(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })
            .map_err(e)?
        {
            s.hidden_recent = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        }
        if let Some(json) = c
            .query_row("SELECT value FROM meta WHERE key = 'sync_meta'", [], |r| {
                r.get::<_, String>(0)
            })
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })
            .map_err(e)?
        {
            s.sync_meta = serde_json::from_str(&json).unwrap_or_default();
        }
        let mut q = c
            .prepare("SELECT from_day, minutes, chars FROM goals ORDER BY from_day")
            .map_err(e)?;
        s.goals = q
            .query_map([], |r| {
                Ok(Goal {
                    from_day: r.get(0)?,
                    minutes: r.get(1)?,
                    chars: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?;
        let mut q = c
            .prepare(
                "SELECT id, title, han_total, first_read, finished, debt, korean, lang FROM books",
            )
            .map_err(e)?;
        let books = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    BookStats {
                        title: r.get(1)?,
                        han_total: r.get::<_, i64>(2)? as u64,
                        first_read: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                        finished: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                        debt: r.get::<_, i64>(5)? as u64,
                        lang: r
                            .get::<_, Option<String>>(7)?
                            .and_then(|t| hanstat_reading_core::lang::Lang::from_code(&t))
                            .unwrap_or(hanstat_reading_core::lang::Lang::from_korean(
                                r.get::<_, i64>(6)? != 0,
                            )),
                        ..BookStats::default()
                    },
                ))
            })
            .map_err(e)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(e)?;
        s.books = books.into_iter().collect();
        let mut q = c
            .prepare("SELECT book, day, read_secs, read_chars, listen_secs, listen_chars, audio_secs, audio_chars FROM days")
            .map_err(e)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i32>(1)?,
                    Day {
                        audio_secs: r.get(6)?,
                        audio_chars: r.get::<_, i64>(7)? as u64,
                        ..day_of_row(r, 2)?
                    },
                ))
            })
            .map_err(e)?;
        for row in rows {
            let (book, d, v) = row.map_err(e)?;
            s.books.entry(book).or_default().days.insert(d, v);
        }
        let mut q = c
            .prepare(
                "SELECT book, start, end, read_secs, read_chars, listen_secs, listen_chars, sync_id,
                        audio_secs, audio_chars, start_progress, end_progress
                 FROM sessions ORDER BY book, seq",
            )
            .map_err(e)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Session {
                        id: r.get::<_, Option<String>>(7)?,
                        start: r.get::<_, i64>(1)? as u64,
                        end: r.get::<_, i64>(2)? as u64,
                        totals: Day {
                            audio_secs: r.get(8)?,
                            audio_chars: r.get::<_, i64>(9)?.max(0) as u64,
                            ..day_of_row(r, 3)?
                        },
                        start_progress: r
                            .get::<_, Option<f64>>(10)?
                            .map(|v| v as f32)
                            .filter(|v| v.is_finite())
                            .map(|v| v.clamp(0.0, 1.0)),
                        end_progress: r
                            .get::<_, Option<f64>>(11)?
                            .map(|v| v as f32)
                            .filter(|v| v.is_finite())
                            .map(|v| v.clamp(0.0, 1.0)),
                    },
                ))
            })
            .map_err(e)?;
        for row in rows {
            let (book, sess) = row.map_err(e)?;
            s.books.entry(book).or_default().sessions.push(sess);
        }
        let mut q = c
            .prepare(
                "SELECT book, spine, offset, saved, source, progress, saved_ms, exact FROM places",
            )
            .map_err(e)?;
        s.places = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    LeftAt {
                        spine: r.get(1)?,
                        offset: r.get::<_, i64>(2)? as u64,
                        saved: r.get::<_, i64>(3)? as u64,
                        source: r.get(4)?,
                        progress: r
                            .get::<_, Option<f64>>(5)?
                            .map(|v| v as f32)
                            .filter(|v| v.is_finite())
                            .map(|v| v.clamp(0.0, 1.0)),
                        saved_ms: r.get::<_, Option<i64>>(6)?.unwrap_or(0).max(0) as u64,
                        exact: r.get::<_, Option<bool>>(7)?.unwrap_or(false),
                    },
                ))
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?;
        let mut q = c
            .prepare("SELECT key, word, count, first, last, book FROM lookups")
            .map_err(e)?;
        s.lookups = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    LookedUp {
                        word: r.get(1)?,
                        count: r.get::<_, i64>(2)? as u32,
                        first: r.get::<_, i64>(3)? as u64,
                        last: r.get::<_, i64>(4)? as u64,
                        book: r.get(5)?,
                    },
                ))
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?;
        Ok(s)
    }

    fn day_of_row(r: &rusqlite::Row, i: usize) -> rusqlite::Result<Day> {
        Ok(Day {
            read_secs: r.get(i)?,
            read_chars: r.get::<_, i64>(i + 1)?.max(0) as u64,
            listen_secs: r.get(i + 2)?,
            listen_chars: r.get::<_, i64>(i + 3)?.max(0) as u64,
            ..Day::default()
        })
    }

    /// Write a batch in one transaction: each book's rows replaced whole.
    pub fn write(c: &mut Connection, b: &Batch) -> rusqlite::Result<()> {
        let t = c.transaction()?;
        for id in &b.removed {
            for sql in [
                "DELETE FROM books WHERE id = ?1",
                "DELETE FROM days WHERE book = ?1",
                "DELETE FROM sessions WHERE book = ?1",
            ] {
                t.execute(sql, [id])?;
            }
        }
        for (id, book) in &b.books {
            t.execute(
                "INSERT OR REPLACE INTO books (id, title, han_total, first_read, finished, debt, korean, lang)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    book.title,
                    book.han_total as i64,
                    book.first_read.map(|v| v as i64),
                    book.finished.map(|v| v as i64),
                    book.debt as i64,
                    book.lang.is_ko() as i64,
                    book.lang.tag()
                ],
            )?;
            t.execute("DELETE FROM days WHERE book = ?1", [id])?;
            t.execute("DELETE FROM sessions WHERE book = ?1", [id])?;
            let mut q = t.prepare(
                "INSERT INTO days (book, day, read_secs, read_chars, listen_secs, listen_chars,
                                   audio_secs, audio_chars)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (d, v) in &book.days {
                q.execute(params![
                    id,
                    d,
                    v.read_secs,
                    v.read_chars as i64,
                    v.listen_secs,
                    v.listen_chars as i64,
                    v.audio_secs,
                    v.audio_chars as i64
                ])?;
            }
            let mut q = t.prepare(
                "INSERT INTO sessions (book, seq, start, end, read_secs, read_chars, listen_secs, listen_chars, sync_id,
                                       audio_secs, audio_chars, start_progress, end_progress)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?;
            for (i, s) in book.sessions.iter().enumerate() {
                let v = &s.totals;
                q.execute(params![
                    id,
                    i as i64,
                    s.start as i64,
                    s.end as i64,
                    v.read_secs,
                    v.read_chars as i64,
                    v.listen_secs,
                    v.listen_chars as i64,
                    s.id.as_deref(),
                    v.audio_secs,
                    v.audio_chars as i64,
                    s.start_progress.map(f64::from),
                    s.end_progress.map(f64::from)
                ])?;
            }
        }
        for id in &b.places_removed {
            t.execute("DELETE FROM places WHERE book = ?1", [id])?;
        }
        for (id, p) in &b.places {
            t.execute(
                "INSERT OR REPLACE INTO places (book, spine, offset, saved, source, progress, saved_ms, exact) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    p.spine,
                    p.offset as i64,
                    p.saved as i64,
                    p.source,
                    p.progress.map(f64::from),
                    if p.saved_ms > 0 { Some(p.saved_ms as i64) } else { None },
                    p.exact
                ],
            )?;
        }
        for k in &b.lookups_removed {
            t.execute("DELETE FROM lookups WHERE key = ?1", [k])?;
        }
        for (k, l) in &b.lookups {
            t.execute(
                "INSERT OR REPLACE INTO lookups (key, word, count, first, last, book)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![k, l.word, l.count, l.first as i64, l.last as i64, l.book],
            )?;
        }
        if let Some((settings, goals, hidden_recent)) = &b.meta {
            let json = serde_json::to_string(settings).unwrap_or_default();
            t.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('settings', ?1)",
                [json],
            )?;
            if hidden_recent.is_empty() {
                t.execute("DELETE FROM meta WHERE key = 'hidden_recent'", [])?;
            } else {
                let json = serde_json::to_string(hidden_recent).unwrap_or_default();
                t.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES ('hidden_recent', ?1)",
                    [json],
                )?;
            }
            t.execute("DELETE FROM goals", [])?;
            for g in goals {
                t.execute(
                    "INSERT OR REPLACE INTO goals (from_day, minutes, chars) VALUES (?1, ?2, ?3)",
                    params![g.from_day, g.minutes, g.chars as i64],
                )?;
            }
        }
        if let Some(sm) = &b.sync_meta {
            if sm.is_empty() {
                t.execute("DELETE FROM meta WHERE key = 'sync_meta'", [])?;
            } else {
                let json = serde_json::to_string(sm).unwrap_or_default();
                t.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES ('sync_meta', ?1)",
                    [json],
                )?;
            }
        }
        t.commit()
    }
}

/// The thread that writes batches, one after another.
mod writer {
    use super::db;
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Condvar, LazyLock, Mutex, Once};

    #[derive(Default)]
    struct State {
        queue: VecDeque<(PathBuf, db::Batch)>,
        busy: bool,
        close_requested: bool,
        started: bool,
        error: Option<String>,
    }

    static STATE: LazyLock<(Mutex<State>, Condvar)> =
        LazyLock::new(|| (Mutex::new(State::default()), Condvar::new()));
    static START: Once = Once::new();

    pub fn queue(path: PathBuf, batch: db::Batch) {
        START.call_once(|| {
            STATE.0.lock().unwrap_or_else(|e| e.into_inner()).started = true;
            let _ = std::thread::Builder::new()
                .name("reading-stats".into())
                .spawn(run);
        });
        let (m, cv) = &*STATE;
        m.lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue
            .push_back((path, batch));
        cv.notify_all();
    }

    pub fn take_error() -> Option<String> {
        STATE
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .error
            .take()
    }

    pub fn flush() {
        let (m, cv) = &*STATE;
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        while !st.queue.is_empty() || st.busy {
            st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn close_connection() {
        let (m, cv) = &*STATE;
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        if !st.started {
            return;
        }
        st.close_requested = true;
        cv.notify_all();
        while !st.queue.is_empty() || st.busy || st.close_requested {
            st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn run() {
        let (m, cv) = &*STATE;
        let mut conn: Option<(PathBuf, rusqlite::Connection)> = None;
        loop {
            let next = {
                let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
                while st.queue.is_empty() && !st.close_requested {
                    st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                }
                if let Some(item) = st.queue.pop_front() {
                    st.busy = true;
                    Some(item)
                } else {
                    st.busy = true;
                    None
                }
            };
            let Some((path, batch)) = next else {
                // Drain complete and close requested: drop SQLite handle so the
                // file and any WAL sidecars are released before moving app_dir.
                conn = None;
                let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
                st.close_requested = false;
                st.busy = false;
                cv.notify_all();
                continue;
            };
            if conn.as_ref().is_none_or(|(p, _)| *p != path) {
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                conn = db::open(&path).ok().map(|c| (path.clone(), c));
            }
            let result = match &mut conn {
                Some((_, c)) => db::write(c, &batch).map_err(|e| e.to_string()),
                None => Err(format!("Cannot open {}", path.display())),
            };
            if result.is_ok() && (!batch.books.is_empty() || !batch.removed.is_empty()) {
                crate::progress_history::reconcile(Some(
                    batch
                        .books
                        .iter()
                        .map(|(id, _)| id.clone())
                        .chain(batch.removed.iter().cloned())
                        .collect(),
                ));
            }
            let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = result {
                st.error = Some(format!("Cannot save the reading stats: {e}"));
                conn = None;
            }
            st.busy = false;
            cv.notify_all();
        }
    }
}

// Local time.

/// Unix time `ms` on this computer's clock. `jiff` is built without its own time zones,
/// so `Zoned::now()` and `TimeZone::system()` would silently be UTC.
pub fn local(ms: i64) -> jiff::Zoned {
    let offset = jiff::tz::Offset::from_seconds(utc_offset(ms.div_euclid(1000)) as i32);
    jiff::Timestamp::from_millisecond(ms)
        .unwrap_or_default()
        .to_zoned(jiff::tz::TimeZone::fixed(
            offset.unwrap_or(jiff::tz::Offset::UTC),
        ))
}

pub fn local_now() -> jiff::Zoned {
    local(jiff::Timestamp::now().as_millisecond())
}

/// Seconds east of UTC at Unix time `t`, as the OS's time zone has it
/// (0 where unknown). Cached per hour across historical timestamps.
pub fn utc_offset(t: i64) -> i64 {
    static CACHE: LazyLock<Mutex<HashMap<i64, i64>>> = LazyLock::new(Mutex::default);
    let hour = t.div_euclid(3600);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&off) = c.get(&hour) {
        return off;
    }
    let off = os_offset(hour * 3600);
    if c.len() >= 2048 {
        c.clear();
    }
    c.insert(hour, off);
    off
}

#[cfg(windows)]
fn os_offset(t: i64) -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const std::ffi::c_void,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
    }
    let days = t.div_euclid(86_400);
    let (y, m, d) = civil(days);
    let secs = t.rem_euclid(86_400);
    let utc = SystemTime {
        year: y as u16,
        month: m as u16,
        day: d as u16,
        hour: (secs / 3600) as u16,
        minute: (secs / 60 % 60) as u16,
        second: (secs % 60) as u16,
        ..Default::default()
    };
    let mut local = SystemTime::default();
    // SAFETY: both structs are SYSTEMTIME-shaped and live for the call; a
    // null zone means the current one.
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
    if ok == 0 {
        return 0;
    }
    let local_t = days_from_civil(local.year as i64, local.month as i64, local.day as i64) * 86_400
        + local.hour as i64 * 3600
        + local.minute as i64 * 60
        + local.second as i64;
    local_t - t
}

#[cfg(target_os = "linux")]
fn os_offset(t: i64) -> i64 {
    let tt = t as libc::time_t;
    // SAFETY: `tm` is plain data, written by localtime_r.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::localtime_r(&tt, &mut tm) };
    if r.is_null() { 0 } else { tm.tm_gmtoff as i64 }
}

#[cfg(target_os = "macos")]
fn os_offset(t: i64) -> i64 {
    use std::ffi::{c_char, c_int, c_long};
    #[repr(C)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *mut c_char,
    }
    unsafe extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    // SAFETY: `Tm` matches <time.h>'s struct tm on macOS; plain data.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    let r = unsafe { localtime_r(&t, &mut tm) };
    if r.is_null() { 0 } else { tm.tm_gmtoff as i64 }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn os_offset(_: i64) -> i64 {
    0
}

/// (year, month, day) of a day number (days since 1970-01-01), Hinnant's
/// days-to-civil.
pub fn civil(z: i64) -> (i64, u32, u32) {
    hanstat_stats::stats::civil_from_days(z)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    hanstat_stats::stats::days_from_civil(y, m, d)
}

/// Seconds since local midnight at Unix time `t`.
pub fn local_secs(t: f64) -> f64 {
    (t + utc_offset(t as i64) as f64).rem_euclid(86_400.0)
}

/// Local `(hour, minute)` (`0..24`, `0..60`) for Unix timestamp `t` (seconds).
pub fn local_hm(t: u64) -> (u32, u32) {
    let s = local_secs(t as f64).floor() as u32;
    ((s / 3600) % 24, (s % 3600) / 60)
}

/// Local calendar epoch day (midnight-based, independent of `day_start_hour`) for Unix timestamp `t`.
pub fn local_calendar_day(t: u64) -> i32 {
    let ti = t as i64;
    (ti + utc_offset(ti)).div_euclid(86_400) as i32
}

/// Merge all recorded sessions for `book_id` using the user's configured
/// [`TrackerSettings::session_merge_gap_mins`] (`0` disables merging), returning newest-first.
pub fn merged_book_sessions(book_id: &str) -> Vec<hanstat_stats::stats::MergedBookSession> {
    with(|st| {
        let Some(book) = st.books.get(book_id) else {
            return Vec::new();
        };
        let gap_secs = u64::from(
            st.settings
                .session_merge_gap_mins
                .min(hanstat_stats::stats::MAX_SESSION_MERGE_GAP_MINS),
        ) * 60;
        merged_sessions_of_book_with_gap(book_id, book, gap_secs)
    })
}

/// Merge all sessions in `book` whose gap is strictly less than the default 15 minutes, newest-first.
pub fn merged_sessions_of_book(
    book_id: &str,
    book: &BookStats,
) -> Vec<hanstat_stats::stats::MergedBookSession> {
    merged_sessions_of_book_with_gap(book_id, book, hanstat_stats::stats::SESSION_MERGE_GAP_SECS)
}

/// Merge all sessions in `book` whose gap is strictly less than `max_gap_secs` (`0` disables merging), newest-first.
pub fn merged_sessions_of_book_with_gap(
    book_id: &str,
    book: &BookStats,
    max_gap_secs: u64,
) -> Vec<hanstat_stats::stats::MergedBookSession> {
    let raw: Vec<hanstat_stats::stats::RawBookSession> = book
        .sessions
        .iter()
        .map(|s| hanstat_stats::stats::RawBookSession {
            id: session_key(book_id, s),
            start_secs: s.start,
            end_secs: s.end,
            totals: hanstat_stats::stats::SessionTotals {
                read_secs: s.totals.read_secs,
                read_chars: s.totals.read_chars,
                listen_secs: s.totals.listen_secs,
                listen_chars: s.totals.listen_chars,
                audio_secs: s.totals.audio_secs,
                audio_chars: s.totals.audio_chars,
            },
            page_turns: 0,
            start_progress: s.start_progress,
            end_progress: s.end_progress,
        })
        .collect();
    hanstat_stats::stats::merge_nearby_sessions(&raw, max_gap_secs)
}

/// Historical day reading snapshot for `lang` on reading `day`:
/// `(day_totals_for_lang, goal_active_on_day, goal_was_met)`.
pub fn day_snapshot(day: i32, lang: Lang) -> (Day, Option<Goal>, bool) {
    with(|st| {
        let mut day_totals = Day::default();
        for b in st.books.values().filter(|b| b.lang == lang) {
            if let Some(d) = b.days.get(&day) {
                day_totals.add(d);
            }
        }
        let goal = st.goal_on(day);
        let eff = st.settings.goal_day(&day_totals);
        let met = goal.is_some_and(|g| g.met(&eff));
        (day_totals, goal, met)
    })
}

/// The reading day of Unix time `t`: local days that begin at `start_hour`.
pub fn local_day(t: f64, start_hour: u32) -> i32 {
    day_with(t, start_hour, &utc_offset)
}

fn day_with(t: f64, start_hour: u32, off: &dyn Fn(i64) -> i64) -> i32 {
    let ti = t.floor() as i64;
    (ti + off(ti) - start_hour as i64 * 3600).div_euclid(86_400) as i32
}

/// When reading day `day` begins, in Unix time.
fn day_begins(day: i32, start_hour: u32, off: &dyn Fn(i64) -> i64) -> f64 {
    let local = day as i64 * 86_400 + start_hour as i64 * 3600;
    // The offset of the moment itself, found from a guess one step away.
    let guess = local - off(local);
    (local - off(guess)) as f64
}

/// Split the span `a..b` (Unix times) into its reading days.
pub fn split_days(a: f64, b: f64, start_hour: u32) -> Vec<(i32, f64)> {
    split_with(a, b, start_hour, &utc_offset)
}

fn split_with(a: f64, b: f64, start_hour: u32, off: &dyn Fn(i64) -> i64) -> Vec<(i32, f64)> {
    let mut out = Vec::new();
    let mut t = a;
    while t < b {
        let d = day_with(t, start_hour, off);
        let end = day_begins(d + 1, start_hour, off).max(t + 1.0).min(b);
        out.push((d, end - t));
        t = end;
    }
    out
}

/// "2026-11-23" for a day number.
pub fn date(day: i32) -> String {
    hanstat_stats::stats::format_ymd(day)
}

/// The local calendar date of Unix time `t`: 2026-12-03.
pub fn date_of(t: u64) -> String {
    date(local_day(t as f64, 0))
}

/// "Mon 23 Nov 2026".
pub fn long_date(day: i32) -> String {
    const WD: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (y, m, d) = civil(day as i64);
    format!(
        "{} {d} {} {y}",
        WD[weekday(day) as usize],
        MON[m as usize - 1]
    )
}

/// 0 = Monday.
pub fn weekday(day: i32) -> u32 {
    (day as i64 + 3).rem_euclid(7) as u32
}

/// The reading day of a Unix time, by the saved day start.
pub fn day_of(t: u64, s: &TrackerSettings) -> i32 {
    local_day(t as f64, s.day_start_hour)
}

#[cfg(test)]
static TEST_CLOCK: Mutex<Option<f64>> = Mutex::new(None);

/// Tests: [`now`] returns this while set.
#[cfg(test)]
pub fn set_test_clock(t: Option<f64>) {
    *TEST_CLOCK.lock().unwrap() = t;
}

/// Tests: the stats in memory.
#[cfg(test)]
pub fn reset_for_test(s: ReadingStats) {
    let mut st = STORE.lock().unwrap_or_else(|e| e.into_inner());
    st.stats = s;
    st.revision += 1;
}

pub fn now() -> f64 {
    #[cfg(test)]
    if let Some(t) = *TEST_CLOCK.lock().unwrap() {
        return t;
    }
    // Screens are compared with their design on the day the design shows.
    #[cfg(debug_assertions)]
    if let Some(t) = fixed_now() {
        return t;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// `HANSTAT_FIXED_NOW`, in Unix seconds, stops the clock of a debug build.
#[cfg(debug_assertions)]
fn fixed_now() -> Option<f64> {
    static AT: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| std::env::var("HANSTAT_FIXED_NOW").ok()?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(read_mins: f64, chars: u64) -> Day {
        Day {
            read_secs: read_mins * 60.0,
            read_chars: chars,
            ..Day::default()
        }
    }

    #[test]
    fn civil_round_trips() {
        for z in [-800_000i64, -1, 0, 1, 10_957, 20_415, 60_000] {
            let (y, m, d) = civil(z);
            assert_eq!(days_from_civil(y, m as i64, d as i64), z);
        }
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(weekday(0), 3); // a Thursday
        assert_eq!(date(days_from_civil(2026, 11, 23) as i32), "2026-11-23");
        assert_eq!(
            long_date(days_from_civil(2026, 11, 23) as i32),
            "Mon 23 Nov 2026"
        );
    }

    #[test]
    fn days_start_at_the_hour_set() {
        let utc = |_: i64| 0;
        let midnight = days_from_civil(2026, 11, 23) as f64 * 86_400.0;
        let d = days_from_civil(2026, 11, 23) as i32;
        // 03:59 is still the day before; 04:00 is the new day.
        assert_eq!(
            day_with(midnight + 3.0 * 3600.0 + 59.0 * 60.0, 4, &utc),
            d - 1
        );
        assert_eq!(day_with(midnight + 4.0 * 3600.0, 4, &utc), d);
        assert_eq!(day_with(midnight, 0, &utc), d);
        // UTC+8: 20:00 UTC is 04:00 the next morning there.
        let east = |_: i64| 8 * 3600;
        assert_eq!(day_with(midnight + 20.0 * 3600.0, 4, &east), d + 1);
    }

    #[test]
    fn a_span_over_the_day_start_is_split() {
        let utc = |_: i64| 0;
        let midnight = days_from_civil(2026, 11, 23) as f64 * 86_400.0;
        let d = days_from_civil(2026, 11, 23) as i32;
        let parts = split_with(midnight + 3.5 * 3600.0, midnight + 4.25 * 3600.0, 4, &utc);
        assert_eq!(parts, vec![(d - 1, 1800.0), (d, 900.0)]);
        assert_eq!(split_with(10.0, 10.0, 4, &utc), vec![]);
    }

    #[test]
    fn a_dst_change_moves_the_day_start() {
        // A zone at UTC+1 that moves to UTC+2 at 2026-03-29 01:00 UTC.
        let change = days_from_civil(2026, 3, 29) * 86_400 + 3600;
        let off = move |t: i64| if t >= change { 7200 } else { 3600 };
        let d = days_from_civil(2026, 3, 29) as i32;
        // The day begins at 04:00 local = 02:00 UTC (after the change).
        let begins = day_begins(d, 4, &off);
        assert_eq!(
            begins,
            (days_from_civil(2026, 3, 29) * 86_400 + 2 * 3600) as f64
        );
        assert_eq!(day_with(begins - 1.0, 4, &off), d - 1);
        assert_eq!(day_with(begins, 4, &off), d);
        // That day is 24 h long again by the next morning.
        let next = day_begins(d + 1, 4, &off);
        assert_eq!(next - begins, 86_400.0);
    }

    #[test]
    fn local_offset_is_sane() {
        let t = now() as i64;
        let o = utc_offset(t);
        assert!(o.abs() <= 14 * 3600, "{o}");
        assert_eq!(o % 900, 0, "{o}");
    }

    #[test]
    fn streaks_count_back_from_today() {
        let mut days = BTreeMap::new();
        for d in [1, 2, 3, 5, 6, 7, 8, 10] {
            days.insert(d, day(10.0, 100));
        }
        days.insert(4, day(0.5, 10)); // under a minute
        let ok = |_: i32, d: &Day| d.read_secs >= DAY_READ_SECS;
        assert_eq!(streaks(&days, 10, ok), (1, 4));
        // Today not read yet: yesterday's run still counts.
        assert_eq!(streaks(&days, 9, ok), (4, 4));
        // Two days missed: none.
        assert_eq!(streaks(&days, 12, ok), (0, 4));
    }

    #[test]
    fn goals_apply_from_their_day_on() {
        let mut s = ReadingStats::default();
        s.set_goal(10, 30, 0);
        s.set_goal(20, 0, 5000);
        s.set_goal(20, 0, 6000); // changed again the same day
        assert_eq!(s.goals.len(), 2);
        assert_eq!(s.goal_on(9), None);
        assert_eq!(s.goal_on(15).unwrap().minutes, 30);
        assert_eq!(s.goal_on(25).unwrap().chars, 6000);
        s.set_goal(30, 0, 0);
        assert_eq!(s.goal_on(31), None);
        assert_eq!(s.goal_on(25).unwrap().chars, 6000);
        let g = Goal {
            from_day: 0,
            minutes: 30,
            chars: 6000,
        };
        assert!(!g.met(&day(40.0, 5000)));
        assert!(g.met(&day(30.0, 6000)));
        assert_eq!(g.progress(&day(15.0, 6000)), 0.5);
    }

    #[test]
    fn listening_counts_toward_the_goal_only_when_set() {
        let mut s = ReadingStats::default();
        s.set_goal(10, 30, 0);
        let mut d = day(20.0, 1000);
        d.listen_secs = 15.0 * 60.0;
        d.listen_chars = 4000;
        s.books.entry("a".into()).or_default().days.insert(12, d);
        let g = s.goal_on(12).unwrap();
        assert!(!g.met(&s.settings.goal_day(&d)));
        let sum = s.summary(12);
        assert!(!sum.goal_days.contains(&12));
        assert_eq!(sum.goal_streak.0, 0);

        s.settings.goal_listening = true;
        let folded = s.settings.goal_day(&d);
        assert_eq!(folded.read_secs, 35.0 * 60.0);
        assert_eq!(folded.read_chars, 5000);
        assert!(g.met(&folded));
        let sum = s.summary(12);
        assert!(sum.goal_listening);
        assert!(sum.goal_days.contains(&12));
        assert_eq!(sum.goal_streak.0, 1);
        // Only speed stays reading-only.
        assert_eq!(sum.days_read, 1);
        assert_eq!(s.measured_speed(12), Some(1000.0 / 20.0));
    }

    #[test]
    fn listening_only_days_count_toward_days_read_and_streaks() {
        let mut s = ReadingStats::default();
        s.books.entry("a".into()).or_default().days.insert(
            12,
            Day {
                listen_secs: 90.0,
                listen_chars: 500,
                ..Day::default()
            },
        );
        let sum = s.summary(12);
        assert_eq!(sum.days_read, 0);
        assert_eq!(sum.read_streak, (0, 0));

        s.settings.goal_listening = true;
        let sum = s.summary(12);
        assert_eq!(sum.days_read, 1);
        assert_eq!(sum.read_streak, (1, 1));
        assert_eq!(sum.goal_day(&sum.totals).read_secs, 90.0);
        assert_eq!(sum.goal_day(&sum.totals).read_chars, 500);
        assert_eq!(s.measured_speed(12), None, "speed excludes listening");
    }

    #[test]
    fn sub_minute_reading_days_count_toward_time_but_not_streaks() {
        let mut stats = ReadingStats::default();
        let book = stats.books.entry("a".into()).or_default();
        for date in [10, 11] {
            book.days.insert(
                date,
                Day {
                    read_secs: 35.0,
                    ..Default::default()
                },
            );
        }
        let sum = stats.summary(11);
        assert_eq!(sum.days_read, 2);
        assert_eq!(sum.read_streak, (0, 0));
        assert_eq!(sum.totals.read_secs, 70.0);
    }

    #[test]
    fn settings_from_before_the_goal_options_keep_the_defaults() {
        let s: TrackerSettings = serde_json::from_str(
            r#"{"auto_start":false,"idle_mins":5,"day_start_hour":4,"live_line":true}"#,
        )
        .unwrap();
        assert!(!s.auto_start);
        assert!(!s.goal_listening);
        assert!(s.goal_glow);
        assert!(s.goal_sound);
        assert!(s.session_summary_popup);
        assert_eq!(s.session_merge_gap_mins, 15);
        assert!(!s.remind_on);
        assert!(s.remind_aloud);
        assert_eq!(s.remind_cat, ReminderCat::Ginger);
        assert_eq!(s.remind_eyes_mins, 20);
        assert_eq!(s.remind_posture_mins, 30);
        assert_eq!(s.remind_water_mins, 60);

        let off: TrackerSettings =
            serde_json::from_str(r#"{"idle_mins":0,"session_merge_gap_mins":0}"#).unwrap();
        assert_eq!(off.idle_mins, 0);
        assert_eq!(off.session_merge_gap_mins, 0);
    }

    #[test]
    fn reminder_sync_none_and_unknown_cat_leave_local_values_untouched() {
        let mut local = TrackerSettings {
            remind_on: true,
            remind_aloud: false,
            remind_cat: ReminderCat::Calico,
            remind_eyes_on: false,
            remind_eyes_mins: 15,
            remind_posture_on: true,
            remind_posture_mins: 45,
            remind_water_on: true,
            remind_water_mins: 75,
            ..TrackerSettings::default()
        };

        // Older device sends reminders: None -> changes nothing.
        let legacy: hanstat_sync::lan::TrackerSyncSettings =
            serde_json::from_str(r#"{"daily_goal_minutes":30}"#).unwrap();
        assert!(legacy.reminders.is_none());
        local.apply_reminder_sync(legacy.reminders.as_ref());
        assert!(local.remind_on);
        assert!(!local.remind_aloud);
        assert_eq!(local.remind_cat, ReminderCat::Calico);
        assert_eq!(local.remind_eyes_mins, 15);

        // Missing or unknown cat ID leaves local cat alone while applying other fields.
        local.apply_reminder_sync(Some(&hanstat_sync::lan::ReminderSync {
            on: true,
            aloud: true,
            cat: Some("siamese".into()),
            eyes_on: true,
            eyes_mins: 25,
            posture_on: false,
            posture_mins: 35,
            water_on: true,
            water_mins: 50,
        }));
        assert_eq!(local.remind_cat, ReminderCat::Calico);
        assert!(local.remind_aloud);
        assert_eq!(local.remind_eyes_mins, 25);

        // Known cat ID updates local selection; local JSON round-trips remind_cat.
        for cat in ReminderCat::ALL {
            local.apply_reminder_sync(Some(&hanstat_sync::lan::ReminderSync {
                cat: Some(cat.id().into()),
                ..Default::default()
            }));
            assert_eq!(local.remind_cat, cat);
            let json = serde_json::to_string(&local).unwrap();
            assert!(json.contains(&format!(r#""remind_cat":"{}""#, cat.id())));
            let parsed: TrackerSettings = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed.remind_cat, cat);
        }

        // Invalid local JSON remind_cat falls back to Ginger.
        let bad: TrackerSettings = serde_json::from_str(r#"{"remind_cat":"unknown"}"#).unwrap();
        assert_eq!(bad.remind_cat, ReminderCat::Ginger);
    }

    #[test]
    fn measured_speed_uses_the_last_30_days() {
        let mut s = ReadingStats::default();
        let b = s.books.entry("a".into()).or_default();
        b.days.insert(100, day(20.0, 6000)); // 300/min
        b.days.insert(60, day(100.0, 100)); // too old
        assert_eq!(s.measured_speed(100), Some(300.0));
        assert_eq!(s.measured_speed(130), None);
        let b = s.books.entry("b".into()).or_default();
        b.days.insert(99, day(5.0, 0));
        b.days.get_mut(&99).unwrap().listen_secs = 3600.0;
        b.days.get_mut(&99).unwrap().listen_chars = 99_999;
        // Listening is left out; reading time without characters lowers it.
        assert_eq!(s.measured_speed(100), Some(6000.0 / 25.0));
    }

    #[test]
    fn speed_counts_read_aloud_audio_only_when_set() {
        let mut s = ReadingStats::default();
        let b = s.books.entry("a".into()).or_default();
        b.days.insert(100, day(20.0, 6000)); // 300/min reading
        let d = b.days.get_mut(&100).unwrap();
        // Read aloud: wall time and paged characters (never in speed), and
        // 10 min of sentence audio for 2000 characters (200/min).
        d.listen_secs = 3600.0;
        d.listen_chars = 50;
        d.audio_secs = 600.0;
        d.audio_chars = 2000;
        assert_eq!(s.measured_speed(100), Some(300.0));
        assert_eq!(s.books["a"].speed(false), Some(300.0));
        assert_eq!(s.summary(100).speed, Some(300.0));
        s.settings.speed_audio = true;
        // Weighted by time: 8000 characters in 30 minutes.
        assert_eq!(s.measured_speed(100), Some(8000.0 / 30.0));
        assert_eq!(s.books["a"].speed(true), Some(8000.0 / 30.0));
        let sum = s.summary(100);
        assert!(sum.speed_audio);
        assert_eq!(sum.speed, Some(8000.0 / 30.0));
        // Goals and time read are unchanged by it.
        assert_eq!(
            s.settings.goal_day(&s.books["a"].days[&100]).read_secs,
            1200.0
        );
        // Ten minutes of audio alone is enough for a speed.
        let mut heard = ReadingStats::default();
        heard.settings.speed_audio = true;
        heard.books.entry("b".into()).or_default().days.insert(
            7,
            Day {
                audio_secs: 600.0,
                audio_chars: 2500,
                ..Day::default()
            },
        );
        assert_eq!(heard.measured_speed(7), Some(250.0));
        heard.settings.speed_audio = false;
        assert_eq!(heard.measured_speed(7), None);
        // Audio alone keeps a day from being empty (a session can be kept).
        assert!(!heard.books["b"].days[&7].is_empty());
    }

    #[test]
    fn old_databases_get_the_audio_columns() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stats.sqlite");
        // A database of a build before sentence audio.
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE books (
                     id TEXT PRIMARY KEY, title TEXT NOT NULL, han_total INTEGER NOT NULL,
                     first_read INTEGER, finished INTEGER, debt INTEGER NOT NULL);
                 CREATE TABLE days (
                     book TEXT NOT NULL, day INTEGER NOT NULL,
                     read_secs REAL NOT NULL, read_chars INTEGER NOT NULL,
                     listen_secs REAL NOT NULL, listen_chars INTEGER NOT NULL,
                     PRIMARY KEY (book, day)) WITHOUT ROWID;
                 CREATE TABLE sessions (
                     book TEXT NOT NULL, seq INTEGER NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
                     read_secs REAL NOT NULL, read_chars INTEGER NOT NULL,
                     listen_secs REAL NOT NULL, listen_chars INTEGER NOT NULL,
                     PRIMARY KEY (book, seq)) WITHOUT ROWID;
                 INSERT INTO books VALUES ('old', '书', 5, NULL, NULL, 0);
                 INSERT INTO days VALUES ('old', 9, 60.0, 30, 5.0, 2);
                 INSERT INTO sessions VALUES ('old', 0, 1, 2, 60.0, 30, 5.0, 2);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let mut c = db::open(&p).unwrap();
        let mut read = db::read(&c).unwrap();
        let old = &read.books["old"];
        assert_eq!(
            old.days[&9],
            Day {
                listen_secs: 5.0,
                listen_chars: 2,
                ..day(1.0, 30)
            }
        );
        assert_eq!(old.sessions[0].totals, old.days[&9]);
        let b = read.books.get_mut("old").unwrap();
        b.days.get_mut(&9).unwrap().audio_secs = 12.5;
        b.days.get_mut(&9).unwrap().audio_chars = 40;
        b.sessions[0].totals.audio_secs = 12.5;
        b.sessions[0].totals.audio_chars = 40;
        db::write(&mut c, &batch_all(&read)).unwrap();
        let back = db::read(&db::open(&p).unwrap()).unwrap();
        assert_eq!(back.books["old"], read.books["old"]);
        // Still format 1, like the `korean` column.
        let v: i32 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn korean_reading_is_kept_apart() {
        let mut s = ReadingStats::default();
        let zh = s.books.entry("zh".into()).or_default();
        zh.days.insert(100, day(20.0, 6000)); // 300/min
        zh.finished = Some(1);
        let ko = s.books.entry("ko".into()).or_default();
        ko.lang = Lang::Ko;
        ko.days.insert(99, day(10.0, 5000)); // 500/min
        ko.days.insert(100, day(10.0, 5000));
        ko.finished = Some(2);
        // The Chinese figures never see the Korean book.
        assert_eq!(s.days().len(), 1);
        assert_eq!(s.days()[&100], day(20.0, 6000));
        assert_eq!(s.measured_speed(100), Some(300.0));
        assert_eq!(s.measured_speed_of(100, Lang::Ko), Some(500.0));
        let sum = s.summary(100);
        assert_eq!(sum.totals, day(20.0, 6000));
        assert_eq!(sum.books_finished, 1);
        assert_eq!(sum.speed, Some(300.0));
        assert_eq!(sum.langs[Lang::Ko].totals, day(20.0, 10_000));
        assert_eq!(sum.langs[Lang::Ko].books_finished, 1);
        assert_eq!(sum.langs[Lang::Ko].speed, Some(500.0));
        assert!(!sum.langs[Lang::Ko].is_empty());
        // The streak counts day 99, read in Korean alone.
        assert_eq!(sum.read_streak, (2, 2));
        // Both books are listed, each with its language.
        assert_eq!(sum.books.len(), 2);
        assert!(sum.books.iter().any(|(id, b)| id == "ko" && b.lang.is_ko()));
        let zh_only = s.summary_for(100, Some(Lang::Zh));
        assert_eq!(zh_only.totals, day(20.0, 6000));
        assert_eq!(zh_only.read_streak, (1, 1));
        assert_eq!(zh_only.books.len(), 1);
        assert_eq!(zh_only.books[0].0, "zh");
        let ko_only = s.summary_for(100, Some(Lang::Ko));
        assert_eq!(ko_only.totals, day(20.0, 10_000));
        assert_eq!(ko_only.read_streak, (2, 2));
        assert_eq!(ko_only.books.len(), 1);
        assert_eq!(ko_only.books[0].0, "ko");
        // No Korean reading: empty.
        s.books.remove("ko");
        assert!(s.summary(100).langs[Lang::Ko].is_empty());
    }

    #[test]
    fn korean_books_round_trip_and_old_databases_get_the_column() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stats.sqlite");
        // A database of a build before Korean books: no `korean` column.
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE books (
                     id TEXT PRIMARY KEY, title TEXT NOT NULL, han_total INTEGER NOT NULL,
                     first_read INTEGER, finished INTEGER, debt INTEGER NOT NULL);
                 INSERT INTO books VALUES ('old', '书', 5, NULL, NULL, 0);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let mut c = db::open(&p).unwrap();
        let read = db::read(&c).unwrap();
        assert!(read.books["old"].lang.is_zh());
        let mut s = sample();
        s.books.get_mut("lib-1").unwrap().lang = Lang::Ko;
        s.books.get_mut("C:\\书\\b.epub").unwrap().lang = Lang::Ja;
        db::write(&mut c, &batch_all(&s)).unwrap();
        let back = db::read(&db::open(&p).unwrap()).unwrap();
        assert!(back.books["lib-1"].lang.is_ko());
        assert!(back.books["C:\\书\\b.epub"].lang.is_ja());
        // Still format 1: builds before it read and write it as they did.
        let v: i32 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn synced_goal_revert_survives_stale_replay_and_preserves_later_days() {
        let mut s = ReadingStats::default();
        s.set_goal_at(1, 20, 0, 100);
        s.set_goal_at(2, 40, 0, 200);
        s.set_goal_at(3, 10, 0, 300);
        s.set_goal_at(2, 20, 0, 400);
        s.set_goal_at(2, 40, 0, 200);
        assert_eq!(
            s.goals.iter().map(|g| g.minutes).collect::<Vec<_>>(),
            [20, 20, 10]
        );
        assert_eq!(s.sync_meta.goal_updated_at[&2], 400);
    }

    fn sample() -> ReadingStats {
        let mut s = ReadingStats::default();
        s.settings.idle_mins = 7;
        s.set_goal(5, 20, 0);
        s.set_goal(9, 0, 3000);
        for (id, title) in [("lib-1", "书"), ("C:\\书\\b.epub", "另一本")] {
            let b = s.books.entry(id.into()).or_default();
            b.title = title.into();
            b.han_total = 123_456;
            b.first_read = Some(1_790_000_000);
            b.debt = 17;
            b.days.insert(20_000, day(12.5, 3456));
            b.days.insert(
                20_001,
                Day {
                    listen_secs: 61.25,
                    listen_chars: 9,
                    audio_secs: 48.5,
                    audio_chars: 211,
                    ..day(0.0, 0)
                },
            );
            b.sessions.push(Session {
                id: Some("sess-a".into()),
                start: 1,
                end: 2,
                totals: Day {
                    audio_secs: 3.25,
                    audio_chars: 14,
                    ..day(1.0, 2)
                },
                start_progress: Some(0.12),
                end_progress: Some(0.18),
            });
            b.sessions.push(Session {
                id: None,
                start: 3,
                end: 4,
                totals: day(2.0, 5),
                start_progress: None,
                end_progress: None,
            });
        }
        s.books.get_mut("lib-1").unwrap().finished = Some(1_790_100_000);
        s.places.insert(
            "lib-1".into(),
            LeftAt {
                spine: 12,
                offset: 3456,
                saved: 1_790_100_001,
                source: Some(3521),
                progress: Some(0.42),
                saved_ms: 0,
                exact: false,
            },
        );
        s.hidden_recent.insert("C:\\书\\b.epub".into());
        s
    }

    fn batch_all(s: &ReadingStats) -> db::Batch {
        db::Batch {
            books: s.books.clone().into_iter().collect(),
            removed: vec![],
            meta: Some((s.settings.clone(), s.goals.clone(), s.hidden_recent.clone())),
            sync_meta: Some(s.sync_meta.clone()),
            places: s.places.clone().into_iter().collect(),
            places_removed: vec![],
            lookups: vec![],
            lookups_removed: vec![],
        }
    }

    #[test]
    fn progress_reconciles_tracker_without_mutating_sessions_or_goals() {
        use hanstat_progress::history::Store as Progress;
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let tracker = dir.path().join("stats.sqlite");
        let path = dir.path().join("progress.sqlite");
        let mut fixture = sample();
        fixture.books.retain(|id, _| id == "lib-1");
        let h = fixture.settings.day_start_hour;
        let book = fixture.books.get_mut("lib-1").unwrap();
        let start = 20_000 * 86400 + 12 * 3600;
        let day = local_day(start as f64, h);
        let mut tracked = book.days.remove(&20_000).unwrap();
        tracked.read_secs = 750.123;
        let old = book.days.remove(&20_001).unwrap();
        book.days.insert(day, tracked);
        book.days.insert(day - 1, old);
        book.sessions.truncate(1);
        book.sessions[0].start = start;
        book.sessions[0].end = start + 750;
        book.sessions[0].totals = tracked;
        let mut c = db::open(&tracker).unwrap();
        db::write(&mut c, &batch_all(&fixture)).unwrap();
        let before = db::read(&c).unwrap();
        let summary = before.summary(day);
        assert!(summary.goals.len() >= 2);
        for _ in 0..2 {
            let mut store = Progress::open(&path).unwrap();
            let input = crate::progress_history::snapshot("lib-1", &before.books["lib-1"], h);
            store.apply(input).unwrap();
            store.apply(json!({"op":"rebuild"})).unwrap();
            let status = store.apply(json!({"op":"status","lang":"zh"})).unwrap();
            assert_eq!(status["ms"], 750123);
            assert_eq!(status["listening"], 61250);
            assert_eq!(status["sessions"], 1);
            assert_eq!(status["covered_days"], 1);
            assert_eq!(status["aggregate_days"], 1);
        }
        let after = db::read(&db::open(&tracker).unwrap()).unwrap();
        assert_eq!(before, after);
        assert_eq!(summary.read_streak, after.summary(day).read_streak);
        assert_eq!(summary.goal_streak, after.summary(day).goal_streak);
    }

    #[test]
    fn database_round_trips_and_rewrites_books_whole() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stats.sqlite");
        let mut c = db::open(&p).unwrap();
        let mut s = sample();
        db::write(&mut c, &batch_all(&s)).unwrap();
        assert_eq!(db::read(&db::open(&p).unwrap()).unwrap(), s);
        // A discarded session: the book's days and sessions shrink.
        let b = s.books.get_mut("lib-1").unwrap();
        b.days.remove(&20_001);
        b.sessions.pop();
        let one = db::Batch {
            books: vec![("lib-1".into(), b.clone())],
            removed: vec![],
            meta: None,
            sync_meta: None,
            places: vec![],
            places_removed: vec![],
            lookups: vec![],
            lookups_removed: vec![],
        };
        db::write(&mut c, &one).unwrap();
        assert_eq!(db::read(&c).unwrap(), s);
        // A removed book is gone, the other kept.
        let gone = db::Batch {
            books: vec![],
            removed: vec!["lib-1".into()],
            meta: None,
            sync_meta: None,
            places: vec![],
            places_removed: vec![],
            lookups: vec![],
            lookups_removed: vec![],
        };
        db::write(&mut c, &gone).unwrap();
        s.books.remove("lib-1");
        assert_eq!(db::read(&c).unwrap(), s);
    }

    #[test]
    fn a_rebuilt_book_keeps_its_stats_and_place() {
        // Ids of its own: the store is shared with the other tests.
        edit(|s| {
            s.books
                .insert("rekey-old".into(), sample().books["lib-1"].clone());
            s.places.insert(
                "rekey-old".into(),
                LeftAt {
                    spine: 3,
                    offset: 70,
                    saved: 1,
                    source: None,
                    progress: None,
                    saved_ms: 0,
                    exact: false,
                },
            );
        });
        let before = with(|s| s.books["rekey-old"].clone());
        rekey("rekey-old", "rekey-new", |mut p| {
            p.spine += 2;
            p
        });
        with(|s| {
            assert!(!s.books.contains_key("rekey-old"));
            assert!(!s.places.contains_key("rekey-old"));
            assert_eq!(s.books["rekey-new"], before);
            assert_eq!(
                (s.places["rekey-new"].spine, s.places["rekey-new"].offset),
                (5, 70)
            );
        });
        // In the database, the old id's place is deleted.
        let dir = tempfile::tempdir().unwrap();
        let mut c = db::open(&dir.path().join("stats.sqlite")).unwrap();
        let mut s = sample();
        db::write(&mut c, &batch_all(&s)).unwrap();
        let at = s.places.remove("lib-1").unwrap();
        s.places.insert("lib-9".into(), at);
        let moved = db::Batch {
            books: vec![],
            removed: vec![],
            meta: None,
            sync_meta: None,
            places: vec![("lib-9".into(), at)],
            places_removed: vec!["lib-1".into()],
            lookups: vec![],
            lookups_removed: vec![],
        };
        db::write(&mut c, &moved).unwrap();
        assert_eq!(db::read(&c).unwrap(), s);
    }

    #[test]
    fn the_start_of_a_book_gives_way() {
        let at = |spine, saved_ms| LeftAt {
            spine,
            saved: saved_ms / 1000,
            saved_ms,
            ..Default::default()
        };
        // Read: the later one. A tie changes nothing.
        assert_eq!(at(3, 10).or_later(at(5, 20)), at(5, 20));
        assert_eq!(at(3, 20).or_later(at(5, 10)), at(3, 20));
        assert_eq!(at(3, 10).or_later(at(5, 10)), at(3, 10));
        // Only opened: never, and the other one is the later one now.
        assert_eq!(at(3, 10).or_later(at(0, 2000)), at(3, 2001));
        assert_eq!(at(0, 2000).or_later(at(3, 10)), at(3, 2001));
        assert_eq!(at(0, 10).or_later(at(3, 20)), at(3, 20));
        assert_eq!(at(0, 10).or_later(at(0, 20)), at(0, 20));
    }

    #[test]
    fn tracking_starts_a_book_once() {
        // Ids of its own: the store is shared with the other tests.
        let id = "start-new".to_owned();
        let day = || with(|s| s.started_day(&id));
        assert!(start_with_tracking(&id));
        let today = with(|s| day_of(now_ms() / 1000, &s.settings));
        assert_eq!(day(), Some(today));
        // A day given by hand stays, and one taken away comes with the next tracking.
        set_started(std::slice::from_ref(&id), Some(5));
        assert!(!start_with_tracking(&id));
        assert_eq!(day(), Some(5));
        reset_book(&id);
        assert_eq!(day(), None);
        assert!(start_with_tracking(&id));
        // A new edition of the book keeps it.
        rekey(&id, "start-newer", |p| p);
        assert_eq!(day(), None);
        assert_eq!(with(|s| s.started_day("start-newer")), Some(today));
        // One read here before has its first day already.
        edit(|s| {
            s.books
                .insert("start-read".into(), sample().books["lib-1"].clone());
        });
        assert!(!start_with_tracking("start-read"));
        assert_eq!(with(|s| s.started_day("start-read")), None);
        edit(|s| s.books.remove("start-read"));
    }

    #[test]
    fn resetting_clears_every_book_and_keeps_places_and_goals() {
        let mut st = Store::new();
        st.stats = sample();
        st.dirty.insert("lib-1".into());
        let rev = st.revision;
        st.clear_books();
        assert!(st.stats.books.is_empty());
        assert!(st.dirty.is_empty());
        assert_eq!(
            st.removed.iter().map(String::as_str).collect::<Vec<_>>(),
            ["C:\\书\\b.epub", "lib-1"]
        );
        assert!(st.revision > rev);
        let kept = sample();
        assert_eq!(st.stats.places, kept.places);
        assert_eq!(st.stats.goals, kept.goals);
        assert_eq!(st.stats.settings, kept.settings);
        // Written: the books are gone from the database, the place stays.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("reading-stats.sqlite");
        let mut c = db::open(&p).unwrap();
        db::write(&mut c, &batch_all(&kept)).unwrap();
        // The copy taken first has everything, under a new name each time.
        let a = backup(&p).unwrap();
        let b = backup(&p).unwrap();
        assert_ne!(a, b);
        assert!(
            b.to_string_lossy().ends_with("-2.sqlite"),
            "{}",
            b.display()
        );
        assert_eq!(db::read(&db::open(&a).unwrap()).unwrap(), kept);
        let removed = db::Batch {
            books: vec![],
            removed: st.removed.iter().cloned().collect(),
            meta: None,
            sync_meta: None,
            places: vec![],
            places_removed: vec![],
            lookups: vec![],
            lookups_removed: vec![],
        };
        db::write(&mut c, &removed).unwrap();
        let after = db::read(&c).unwrap();
        assert!(after.books.is_empty());
        assert_eq!(after.places, kept.places);
        assert_eq!(after.goals, kept.goals);
        assert_eq!(db::read(&db::open(&a).unwrap()).unwrap(), kept);
    }

    #[test]
    fn every_lookup_counts_in_either_script() {
        // Words of their own: the store is shared with other tests.
        let t = 1_800_000_000;
        assert!(looked_up("鬱悶測試", "book-a", t, Lang::from_korean(false)));
        assert!(
            looked_up("郁闷测试", "book-a", t + 60, Lang::from_korean(false)),
            "a minute later too"
        );
        assert!(looked_up(
            "郁闷测试",
            "book-b",
            t + 61,
            Lang::from_korean(false)
        ));
        assert!(!looked_up("", "book-b", t + 62, Lang::from_korean(false)));
        let l = lookup_of("鬱悶測試", Lang::from_korean(false)).unwrap();
        assert_eq!(
            (l.word.as_str(), l.count, l.first, l.last, l.book.as_str()),
            ("郁闷测试", 3, t, t + 61, "book-b")
        );
        assert!(
            lookups(Lang::from_korean(false))
                .iter()
                .any(|l| l.word == "郁闷测试")
        );
        assert!(looked_up(
            "鬱悶測試",
            "ko-book",
            t + 62,
            Lang::from_korean(true)
        ));
        assert_eq!(
            lookup_of("鬱悶測試", Lang::from_korean(true))
                .unwrap()
                .count,
            1
        );
        assert_eq!(
            lookup_of("鬱悶測試", Lang::from_korean(false))
                .unwrap()
                .count,
            3
        );
        forget_lookup("郁闷测试", Lang::from_korean(false));
        assert!(lookup_of("郁闷测试", Lang::from_korean(false)).is_none());
        assert!(lookup_of("鬱悶測試", Lang::from_korean(true)).is_some());
        forget_lookup("鬱悶測試", Lang::from_korean(true));
    }

    #[test]
    fn lookups_round_trip_through_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stats.sqlite");
        let mut c = db::open(&p).unwrap();
        let l = LookedUp {
            word: "說話".into(),
            count: 3,
            first: 10,
            last: 20,
            book: "lib-1".into(),
        };
        let mut b = batch_all(&ReadingStats::default());
        b.lookups = vec![("说话".into(), l.clone())];
        db::write(&mut c, &b).unwrap();
        let read = db::read(&db::open(&p).unwrap()).unwrap();
        assert_eq!(read.lookups.get("说话"), Some(&l));
        let mut gone = batch_all(&ReadingStats::default());
        gone.meta = None;
        gone.lookups_removed = vec!["说话".into()];
        db::write(&mut c, &gone).unwrap();
        assert!(db::read(&c).unwrap().lookups.is_empty());
    }

    #[test]
    fn the_writer_thread_saves_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub").join("stats.sqlite");
        let mut s = sample();
        writer::queue(p.clone(), batch_all(&s));
        s.books.get_mut("lib-1").unwrap().debt = 0;
        writer::queue(
            p.clone(),
            db::Batch {
                books: vec![("lib-1".into(), s.books["lib-1"].clone())],
                removed: vec![],
                meta: None,
                sync_meta: None,
                places: vec![],
                places_removed: vec![],
                lookups: vec![],
                lookups_removed: vec![],
            },
        );
        writer::flush();
        assert_eq!(writer::take_error(), None);
        assert_eq!(db::read(&db::open(&p).unwrap()).unwrap(), s);
    }

    #[test]
    fn unreadable_or_newer_databases_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.sqlite");
        std::fs::write(
            &junk,
            b"not a database at all, just text that is long enough",
        )
        .unwrap();
        assert!(db::open(&junk).and_then(|c| db::read(&c)).is_err());
        assert_eq!(
            std::fs::read(&junk).unwrap(),
            b"not a database at all, just text that is long enough"
        );
        let newer = dir.path().join("newer.sqlite");
        {
            let c = rusqlite::Connection::open(&newer).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        let e = db::open(&newer).err().unwrap();
        assert!(e.contains("newer 夜读"), "{e}");
    }

    #[test]
    fn file_round_trips_and_old_files_load() {
        let mut s = ReadingStats::default();
        s.set_goal(5, 20, 0);
        let b = s.books.entry("lib-1".into()).or_default();
        b.title = "书".into();
        b.days.insert(20_000, day(12.5, 3456));
        b.sessions.push(Session {
            id: None,
            start: 1,
            end: 2,
            totals: day(1.0, 2),
            start_progress: None,
            end_progress: None,
        });
        let json = serde_json::to_vec(&s).unwrap();
        let back: ReadingStats = serde_json::from_slice(&json).unwrap();
        assert_eq!(back, s);
        let old: ReadingStats =
            serde_json::from_str(r#"{"books":{"x":{"days":{"3":{"read_secs":5}}}}}"#).unwrap();
        assert_eq!(old.settings, TrackerSettings::default());
        assert_eq!(old.books["x"].days[&3].read_secs, 5.0);
        assert!(old.hidden_recent.is_empty());
    }

    #[test]
    fn hide_recent_and_reset_book_behave_as_expected() {
        let a = "home-menu-test-a";
        let b = "home-menu-test-b";
        edit(|s| {
            let mut bs = BookStats {
                title: "Book A".into(),
                ..Default::default()
            };
            bs.days.insert(20_000, day(10.0, 2000));
            s.books.insert(a.into(), bs);
            s.places.insert(
                a.into(),
                LeftAt {
                    spine: 4,
                    offset: 120,
                    saved: 200,
                    source: None,
                    progress: None,
                    saved_ms: 0,
                    exact: false,
                },
            );
            s.places.insert(
                b.into(),
                LeftAt {
                    spine: 1,
                    offset: 10,
                    saved: 100,
                    source: None,
                    progress: None,
                    saved_ms: 0,
                    exact: false,
                },
            );
            s.hidden_recent.remove(a);
            s.hidden_recent.remove(b);
        });
        assert_eq!(last_read(|id| id == a || id == b).as_deref(), Some(a));
        // Hiding A keeps its place and stats, but skips it in last_read.
        hide_recent(a);
        assert!(is_hidden_recent(a));
        assert_eq!(left_at(a).map(|p| (p.spine, p.offset)), Some((4, 120)));
        assert!(with(|s| s.books.contains_key(a)));
        assert_eq!(last_read(|id| id == a || id == b).as_deref(), Some(b));
        // Opening/saving A's place unhides it, even at the same spine/offset.
        set_left_at(a, 4, 120, None);
        assert!(!is_hidden_recent(a));
        assert_eq!(last_read(|id| id == a || id == b).as_deref(), Some(a));
        // Resetting A wipes both its reading stats and its saved place.
        hide_recent(a);
        reset_book(a);
        assert!(!is_hidden_recent(a));
        assert_eq!(left_at(a), None);
        assert!(!with(|s| s.books.contains_key(a)));
        assert_eq!(last_read(|id| id == a || id == b).as_deref(), Some(b));
        // Clean up shared test store entries.
        reset_book(b);
    }

    #[test]
    fn sync_sessions_merge_idempotently() {
        let book_id = "a".repeat(64);
        let mut stats = ReadingStats::default();
        let incoming = vec![hanstat_sync::lan::SyncSession {
            id: "android-uuid-1".into(),
            book_id: book_id.clone(),
            book_title: "雾渡".into(),
            korean: false,
            lang: None,
            day_epoch: 20_500,
            started_secs: 1_770_000_000,
            ended_secs: 1_770_000_120,
            read_secs: 120,
            read_chars: 480,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 4,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: Some(1_000),
            end_progress_bps: Some(1_400),
        }];
        let first = merge_sessions_into(&mut stats, &incoming);
        assert_eq!(first.len(), 1);
        assert_eq!(stats.books[&book_id].days[&20_500].read_secs, 120.0);
        assert_eq!(stats.books[&book_id].days[&20_500].read_chars, 480);
        assert_eq!(stats.books[&book_id].sessions[0].start_progress, Some(0.10));
        assert_eq!(stats.books[&book_id].sessions[0].end_progress, Some(0.14));

        // Replaying the exact same sync must leave totals completely unchanged.
        let replay = merge_sessions_into(&mut stats, &incoming);
        assert!(replay.is_empty());
        assert_eq!(stats.books[&book_id].days[&20_500].read_secs, 120.0);
        assert_eq!(stats.books[&book_id].days[&20_500].read_chars, 480);
        assert_eq!(stats.books[&book_id].sessions.len(), 1);

        // Updating the same session ID with higher progress applies only the delta.
        let mut grown = incoming;
        grown[0].read_secs = 180;
        grown[0].read_chars = 700;
        grown[0].ended_secs = 1_770_000_180;
        let (updated, changed) = merge_sessions_into_counted(&mut stats, &grown);
        assert_eq!(updated.len(), 1);
        assert_eq!(changed, 1);
        assert_eq!(stats.books[&book_id].days[&20_500].read_secs, 180.0);
        assert_eq!(stats.books[&book_id].days[&20_500].read_chars, 700);
        assert_eq!(stats.books[&book_id].sessions.len(), 1);

        // Replaying the same grown session returns 0 changes.
        let (again, changed_again) = merge_sessions_into_counted(&mut stats, &grown);
        assert!(again.is_empty());
        assert_eq!(changed_again, 0);

        // Nearby session (< 15 min) merges in `merged_sessions_of_book` with preserved progress range.
        let nearby = vec![hanstat_sync::lan::SyncSession {
            id: "android-uuid-2".into(),
            book_id: book_id.clone(),
            book_title: "雾渡".into(),
            korean: false,
            lang: Some(Lang::Zh),
            day_epoch: 20_500,
            started_secs: 1_770_000_600, // 420s after grown ended (< 900s)
            ended_secs: 1_770_000_900,
            read_secs: 300,
            read_chars: 1_100,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 8,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: Some(1_400),
            end_progress_bps: Some(2_100),
        }];
        assert_eq!(merge_sessions_into(&mut stats, &nearby).len(), 1);
        let merged = merged_sessions_of_book(&book_id, &stats.books[&book_id]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].segment_count, 2);
        assert_eq!(merged[0].totals.read_secs, 480.0);
        assert_eq!(merged[0].totals.read_chars, 1_800);
        assert_eq!(merged[0].start_progress, Some(0.10));
        assert_eq!(merged[0].end_progress, Some(0.21));
    }

    #[test]
    fn export_sync_sessions_sanitizes_duplicates_long_cjk_titles_and_bounds() {
        let book_a = "a".repeat(64);
        let book_b = "b".repeat(64);
        let mut stats = ReadingStats::default();

        // Book A: 250-char CJK title (750 UTF-8 bytes > 512 limit), duplicate IDs within the
        // same book, invalid/control/oversized IDs, and out-of-range totals.
        stats.books.insert(
            book_a.clone(),
            BookStats {
                title: "天官赐福".repeat(70), // 280 chars = 840 UTF-8 bytes
                sessions: vec![
                    Session {
                        id: Some("gpui-1796850000".into()),
                        start: 1_796_849_900,
                        end: 1_796_850_000,
                        totals: Day {
                            read_secs: 100.0,
                            read_chars: 99_000_000, // > 50_000_000
                            listen_secs: 999_999.0, // > 86_400 * 7
                            listen_chars: 77_000_000,
                            audio_secs: 999_999.0,
                            audio_chars: 88_000_000,
                        },
                        start_progress: None,
                        end_progress: None,
                    },
                    // Same-second collision inside the same book:
                    Session {
                        id: Some("gpui-1796850000".into()),
                        start: 1_796_849_950,
                        end: 1_796_850_000,
                        totals: Day {
                            read_secs: 50.0,
                            read_chars: 200,
                            ..Day::default()
                        },
                        start_progress: None,
                        end_progress: None,
                    },
                    // Blank / control / >64-byte IDs:
                    Session {
                        id: Some("   ".into()),
                        start: 1_796_850_100,
                        end: 1_796_850_160,
                        totals: Day {
                            read_secs: 60.0,
                            read_chars: 300,
                            ..Day::default()
                        },
                        start_progress: None,
                        end_progress: None,
                    },
                    Session {
                        id: Some("x".repeat(80)),
                        start: 1_796_850_200,
                        end: 1_796_850_260,
                        totals: Day {
                            read_secs: 60.0,
                            read_chars: 300,
                            ..Day::default()
                        },
                        start_progress: None,
                        end_progress: None,
                    },
                    Session {
                        id: Some("bad\nid".into()),
                        start: 1_796_850_300,
                        end: 1_796_850_360,
                        totals: Day {
                            read_secs: f64::NAN,
                            read_chars: 10,
                            ..Day::default()
                        },
                        start_progress: None,
                        end_progress: None,
                    },
                ],
                ..BookStats::default()
            },
        );

        // Book B: cross-book duplicate `sync_id` matching Book A's first session.
        stats.books.insert(
            book_b.clone(),
            BookStats {
                title: "雾渡".into(),
                sessions: vec![Session {
                    id: Some("gpui-1796850000".into()),
                    start: 1_796_849_900,
                    end: 1_796_850_000,
                    totals: Day {
                        read_secs: 100.0,
                        read_chars: 400,
                        ..Day::default()
                    },
                    start_progress: None,
                    end_progress: None,
                }],
                ..BookStats::default()
            },
        );

        let (exported, dirty) =
            export_sync_sessions_from(&mut stats, hanstat_sync::lan::MAX_SYNC_SESSIONS);
        assert_eq!(exported.len(), 6);
        assert!(dirty.contains(&book_a));
        assert!(dirty.contains(&book_b));

        // Every exported session must pass strict wire validation.
        hanstat_sync::lan::validate_sessions(&exported)
            .expect("exported sessions must always validate");

        // Long CJK title must be truncated to <= 512 UTF-8 bytes on char boundaries.
        for s in exported.iter().filter(|s| s.book_id == book_a) {
            assert!(s.book_title.len() <= 512);
            assert!(s.book_title.len() >= 509); // 170 CJK chars = 510 bytes
        }

        // Totals must be clamped to validator bounds.
        let first = exported
            .iter()
            .find(|s| s.id == "gpui-1796850000")
            .expect("first valid id preserved");
        assert_eq!(first.read_chars, 50_000_000);
        assert_eq!(first.listen_secs, 86_400 * 7);
        assert_eq!(first.listen_chars, 50_000_000);
        assert_eq!(first.audio_secs_ms, 86_400_000 * 7);
        assert_eq!(first.audio_chars, 50_000_000);

        // Re-exporting after repair must be stable with zero dirty books.
        let (exported_again, dirty_again) =
            export_sync_sessions_from(&mut stats, hanstat_sync::lan::MAX_SYNC_SESSIONS);
        assert!(dirty_again.is_empty());
        assert_eq!(exported, exported_again);
    }

    #[test]
    fn place_progress_updates_without_bumping_saved_timestamp() {
        let id = "place-progress-test";
        reset_book(id);
        set_left_at(id, 5, 240, Some(999));
        let initial = left_at(id).expect("saved place");
        assert_eq!(initial.progress, None);

        // Backfilling progress for the matching (spine, offset) preserves `saved`.
        assert!(update_place_progress(id, 5, 240, 0.35));
        let backfilled = left_at(id).expect("backfilled place");
        assert_eq!(backfilled.progress, Some(0.35));
        assert!(initial.same_location(backfilled));

        // Mismatched spine/offset does not overwrite.
        assert!(!update_place_progress(id, 6, 0, 0.50));
        assert_eq!(left_at(id).and_then(|p| p.progress), Some(0.35));

        // Saving a new place with explicit progress updates location & progress.
        set_left_at_progress(id, 8, 100, None, Some(0.62));
        let moved = left_at(id).expect("moved place");
        assert_eq!(
            (moved.spine, moved.offset, moved.progress),
            (8, 100, Some(0.62))
        );

        // Re-saving the same location with `None` progress preserves the cached progress.
        set_left_at(id, 8, 100, None);
        assert_eq!(left_at(id).and_then(|p| p.progress), Some(0.62));

        // Backfilling source preserves saved timestamp and progress.
        let before_src = left_at(id).expect("saved before source");
        assert!(update_place_source(id, 8, 100, 142));
        let with_src = left_at(id).expect("saved with source");
        assert_eq!(with_src.source, Some(142));
        assert_eq!(with_src.saved, before_src.saved);
        assert_eq!(with_src.progress, Some(0.62));
        assert!(!update_place_source(id, 8, 100, 142));
        assert!(!update_place_source(id, 9, 100, 200));

        reset_book(id);
    }

    #[test]
    fn reset_watermarks_prune_and_block_stale_sessions_and_places() {
        let book_a = "a".repeat(64);
        let book_b = "b".repeat(64);
        reset_book(&book_a);
        reset_book(&book_b);

        let old_a = hanstat_sync::lan::SyncSession {
            id: "sess-old-a".into(),
            book_id: book_a.clone(),
            book_title: "Book A".into(),
            korean: false,
            lang: None,
            day_epoch: 20_500,
            started_secs: 1_700_000_000,
            ended_secs: 1_700_000_120,
            read_secs: 120,
            read_chars: 400,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 4,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: None,
            end_progress_bps: None,
        };
        let new_a = hanstat_sync::lan::SyncSession {
            id: "sess-new-a".into(),
            book_id: book_a.clone(),
            book_title: "Book A".into(),
            korean: false,
            lang: None,
            day_epoch: 20_501,
            started_secs: 1_700_005_000,
            ended_secs: 1_700_005_180,
            read_secs: 180,
            read_chars: 600,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 6,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: None,
            end_progress_bps: None,
        };
        let old_b = hanstat_sync::lan::SyncSession {
            id: "sess-old-b".into(),
            book_id: book_b.clone(),
            book_title: "Book B".into(),
            korean: false,
            lang: None,
            day_epoch: 20_500,
            started_secs: 1_700_000_000,
            ended_secs: 1_700_000_100,
            read_secs: 100,
            read_chars: 300,
            listen_secs: 0,
            listen_chars: 0,
            page_turns: 3,
            audio_secs_ms: 0,
            audio_chars: 0,
            start_progress_bps: None,
            end_progress_bps: None,
        };

        let reset_ts_ms = 1_700_001_000_000u64;
        let mut tombstones = hanstat_sync::lan::SyncTombstones::default();
        tombstones.book_resets.insert(book_a.clone(), reset_ts_ms);

        // Merging with tombstone must skip `old_a` (ended before reset) and keep `new_a` + `old_b`.
        assert_eq!(
            merge_sync_sessions_with_tombstones(
                &[old_a.clone(), new_a.clone(), old_b.clone()],
                &tombstones
            )
            .unwrap(),
            2
        );
        assert_eq!(
            with(|s| s.books.get(&book_a).map_or(0, |b| b.totals().read_chars)),
            600
        );
        assert_eq!(
            with(|s| s.books.get(&book_b).map_or(0, |b| b.totals().read_chars)),
            300
        );

        // Pruning book_b before reset_ts_ms removes old_b.
        assert!(prune_book_sessions_before(&book_b, reset_ts_ms));
        assert_eq!(
            with(|s| s.books.get(&book_b).map_or(0, |b| b.totals().read_chars)),
            0
        );

        // Place clearing obeys cutoff timestamp.
        set_left_at(&book_a, 3, 50, Some(100));
        let saved_ms = left_at(&book_a).unwrap().saved_ms_eff();
        assert!(!clear_place_if_older(&book_a, saved_ms - 1_000));
        assert!(left_at(&book_a).is_some());
        assert!(clear_place_if_older(&book_a, saved_ms));
        assert!(left_at(&book_a).is_none());

        reset_book(&book_a);
        reset_book(&book_b);
    }

    #[test]
    fn a_comic_counts_for_the_day_but_not_for_speed() {
        let mut s = ReadingStats::default();
        let start = 1_800_000_000;
        let day = day_of(start, &s.settings);
        let days = BTreeMap::from([(
            day,
            Day {
                read_secs: 1200.0,
                read_chars: 6000,
                ..Default::default()
            },
        )]);
        s.books.entry("book".into()).or_default().days = days;
        let mut comic = hanstat_comics::sitting::Session {
            id: "comic-1".into(),
            book: hanstat_comics::sitting::book_id("bilibili:1"),
            title: "柯南".into(),
            lang: Lang::Zh,
            started: start * 1000,
            ended: start * 1000 + 700_000,
            ms: 600_000,
            chars: 100,
        };
        s.put_comic_session(&comic);
        comic.ms = 900_000;
        comic.chars = 150;
        s.put_comic_session(&comic);
        let sum = s.summary_for(day, Some(Lang::Zh));
        assert_eq!(sum.totals.read_secs, 2100.0);
        assert_eq!(sum.totals.read_chars, 6150);
        assert_eq!(sum.prose[&day].read_secs, 1200.0);
        assert_eq!(sum.speed, Some(300.0));
        let b = &s.books[&comic.book];
        assert_eq!((b.sessions.len(), b.title.as_str()), (1, "柯南"));
        // The minutes before the reader walked away are taken back.
        comic.ms = 0;
        comic.chars = 0;
        s.put_comic_session(&comic);
        assert!(s.books[&comic.book].days.is_empty());
        assert!(s.books[&comic.book].sessions.is_empty());
    }

    #[test]
    fn prune_book_sessions_handles_finished_only_and_max_timestamp() {
        let fin_book = "d".repeat(64);
        reset_book(&fin_book);
        {
            let mut s = store();
            s.stats.books.insert(
                fin_book.clone(),
                BookStats {
                    title: "Finished Only".to_owned(),
                    finished: Some(1_700_000_500),
                    ..BookStats::default()
                },
            );
        }
        assert_eq!(max_book_timestamp_ms(&fin_book), 1_700_000_500_000);
        // An older cutoff must NOT remove a newer finished timestamp.
        assert!(!prune_book_sessions_before(&fin_book, 1_700_000_000_000));
        assert!(with(|s| s.books.contains_key(&fin_book)));
        // A cutoff >= finished removes the finished-only entry completely.
        assert!(prune_book_sessions_before(&fin_book, 1_700_000_500_000));
        assert!(with(|s| !s.books.contains_key(&fin_book)));
        reset_book(&fin_book);
    }

    #[test]
    fn remove_sessions_keeps_other_sessions_legacy_days_place_and_finished() {
        let book_id = "e".repeat(64);
        reset_book(&book_id);
        let hour = with(|s| s.settings.day_start_hour);
        let mon_start = 20_100 * 86_400 + 12 * 3600;
        let tue_start = 20_101 * 86_400 + 12 * 3600;
        let wed_start = 20_102 * 86_400 + 12 * 3600;
        let sun_day = local_day(mon_start as f64, hour) - 1;
        let mon_day = local_day(mon_start as f64, hour);
        let tue_day = local_day(tue_start as f64, hour);
        let wed_day = local_day(wed_start as f64, hour);

        let mon_t = Day {
            read_secs: 1800.0,
            read_chars: 3000,
            ..Default::default()
        };
        let tue_t = Day {
            read_secs: 120.0,
            read_chars: 9000,
            ..Default::default()
        };
        let wed_t = Day {
            read_secs: 1500.0,
            read_chars: 2500,
            ..Default::default()
        };
        let sun_t = Day {
            read_secs: 1200.0,
            read_chars: 2000,
            ..Default::default()
        };

        edit(|st| {
            let mut days = BTreeMap::new();
            days.insert(sun_day, sun_t); // Pre-session legacy day with no Session entry
            days.insert(mon_day, mon_t);
            days.insert(tue_day, tue_t);
            days.insert(wed_day, wed_t);
            st.books.insert(
                book_id.clone(),
                BookStats {
                    title: "Issue 11 Example".to_owned(),
                    lang: Lang::Zh,
                    first_read: Some(mon_start - 86_400),
                    finished: Some(wed_start + 1500),
                    days,
                    sessions: vec![
                        Session {
                            id: Some("sess-mon".to_owned()),
                            start: mon_start,
                            end: mon_start + 1800,
                            totals: mon_t,
                            start_progress: Some(0.0),
                            end_progress: Some(0.25),
                        },
                        Session {
                            id: Some("sess-tue-bad".to_owned()),
                            start: tue_start,
                            end: tue_start + 120,
                            totals: tue_t,
                            start_progress: Some(0.25),
                            end_progress: Some(0.95),
                        },
                        Session {
                            id: Some("sess-wed".to_owned()),
                            start: wed_start,
                            end: wed_start + 1500,
                            totals: wed_t,
                            start_progress: Some(0.25),
                            end_progress: Some(0.50),
                        },
                    ],
                    ..BookStats::default()
                },
            );
        });
        set_left_at(&book_id, 5, 42, Some(100));

        // Remove only Tuesday's bad session.
        assert_eq!(remove_sessions(&["sess-tue-bad".to_owned()]), 1);

        with(|st| {
            let b = st.books.get(&book_id).expect("book kept");
            assert_eq!(b.sessions.len(), 2);
            assert!(
                b.sessions
                    .iter()
                    .all(|s| s.id.as_deref() != Some("sess-tue-bad"))
            );
            // Tuesday is completely removed; Monday, Wednesday, and pre-session Sunday stay intact.
            assert!(!b.days.contains_key(&tue_day));
            assert_eq!(b.days.get(&sun_day), Some(&sun_t));
            assert_eq!(b.days.get(&mon_day), Some(&mon_t));
            assert_eq!(b.days.get(&wed_day), Some(&wed_t));
            assert_eq!(b.finished, Some(wed_start + 1500));
            // Reading position is untouched.
            let place = st.places.get(&book_id).expect("reading position kept");
            assert_eq!(place.spine, 5);
            assert_eq!(place.offset, 42);
        });
        reset_book(&book_id);
    }

    #[test]
    fn remove_sessions_handles_merged_row_and_legacy_idless_session() {
        let book_id = "f".repeat(64);
        reset_book(&book_id);
        let hour = with(|s| s.settings.day_start_hour);
        let s1_start = 20_110 * 86_400 + 14 * 3600;
        let s2_start = s1_start + 600 + 300; // 5 min gap (< 15 min -> merged)
        let day = local_day(s1_start as f64, hour);
        let t1 = Day {
            read_secs: 600.0,
            read_chars: 1200,
            ..Default::default()
        };
        let t2 = Day {
            read_secs: 400.0,
            read_chars: 800,
            ..Default::default()
        };
        let mut combined = t1;
        combined.add(&t2);
        edit(|st| {
            st.books.insert(
                book_id.clone(),
                BookStats {
                    title: "Merged Legacy".to_owned(),
                    lang: Lang::Zh,
                    days: BTreeMap::from([(day, combined)]),
                    sessions: vec![
                        Session {
                            id: None, // Legacy session without stored sync ID
                            start: s1_start,
                            end: s1_start + 600,
                            totals: t1,
                            ..Default::default()
                        },
                        Session {
                            id: Some("sess-part2".to_owned()),
                            start: s2_start,
                            end: s2_start + 400,
                            totals: t2,
                            ..Default::default()
                        },
                    ],
                    ..BookStats::default()
                },
            );
        });

        let merged = merged_book_sessions(&book_id);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].segment_count, 2);
        assert_eq!(merged[0].session_ids.len(), 2);

        assert_eq!(remove_sessions(&merged[0].session_ids), 2);
        assert!(merged_book_sessions(&book_id).is_empty());
        assert!(with(|st| !st.books.contains_key(&book_id)));
        reset_book(&book_id);
    }

    #[test]
    fn merged_sessions_of_book_with_gap_supports_off_and_custom_thresholds() {
        let book_id = "e".repeat(64);
        let s1_start = 20_115 * 86_400 + 10 * 3600;
        let s2_start = s1_start + 600 + 1_200; // 20 min gap after s1
        let t = Day {
            read_secs: 600.0,
            read_chars: 1_000,
            ..Default::default()
        };
        let book = BookStats {
            title: "Gap Test".to_owned(),
            lang: Lang::Zh,
            sessions: vec![
                Session {
                    id: Some("s1".to_owned()),
                    start: s1_start,
                    end: s1_start + 600,
                    totals: t,
                    ..Default::default()
                },
                Session {
                    id: Some("s2".to_owned()),
                    start: s2_start,
                    end: s2_start + 600,
                    totals: t,
                    ..Default::default()
                },
            ],
            ..BookStats::default()
        };

        assert_eq!(
            merged_sessions_of_book_with_gap(&book_id, &book, 0).len(),
            2
        );
        assert_eq!(
            merged_sessions_of_book_with_gap(&book_id, &book, 15 * 60).len(),
            2
        );
        let wide = merged_sessions_of_book_with_gap(&book_id, &book, 30 * 60);
        assert_eq!(wide.len(), 1);
        assert_eq!(wide[0].segment_count, 2);
    }
}

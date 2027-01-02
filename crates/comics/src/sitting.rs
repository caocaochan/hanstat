//! Reading time in a comic, for goals, days read and the list of sessions.
//! The apps say once a second what is on the screen and store the result as a
//! session of a book with an id of its own ([`hanstat_stats::stats::COMIC`]),
//! which keeps it out of reading speed.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::{COMIC, SessionTimerCore, count_chars, format_int_commas};

/// Text that was on the screen for less was passed by, not read.
const READ_MS: u64 = 1500;
/// How often a session is saved while it goes on.
const SAVE_MS: u64 = 30_000;
/// A look into a comic is no session.
const LEAST_MS: u64 = 5000;
/// Back within this time, at the next chapter say, the session goes on.
const RETURN_MS: u64 = 300_000;

/// The id of a comic in reading time: a file's, `bilibili:24442` or `web:example.org`.
pub fn book_id(comic: &str) -> String {
    format!("{COMIC}{comic}")
}

/// What is on the screen.
pub struct Seen<'a> {
    /// Changes with everything the reader does. Without a change the clock
    /// stops after the minutes that are set.
    pub place: String,
    /// The page or chapter, and a text in it.
    pub texts: Vec<(String, &'a str)>,
    pub lang: Lang,
    /// Something else is open over the comic.
    pub away: bool,
}

/// The comic that is open.
pub struct Open<'a> {
    /// See [`book_id`].
    pub book: String,
    pub title: String,
    pub seen: Seen<'a>,
}

/// When it is, and how reading time is measured.
#[derive(Clone, Copy)]
pub struct Now {
    /// Milliseconds since 1970.
    pub ms: u64,
    /// The day it counts for.
    pub day: i32,
    pub idle_mins: u32,
    /// The clock starts by itself.
    pub auto_start: bool,
}

/// The clock of whichever comic is open.
#[derive(Default)]
pub struct Clock {
    sitting: Option<Sitting>,
    day: i32,
    /// Since when no comic is open.
    left: Option<u64>,
    last_counted: bool,
    last_taken_back_ms: u64,
    /// True for foreground-lifecycle-managed hosts (Android `RESUMED` loop),
    /// allowing CPU-sleep tick gaps shorter than `idle_mins` to be counted.
    foreground: bool,
}

impl Clock {
    /// Clock for a host with an OS foreground pause hook (Android).
    pub fn new_foreground() -> Self {
        Self {
            foreground: true,
            ..Self::default()
        }
    }

    /// To be called once a second. Returns what is to be stored now.
    pub fn tick(&mut self, open: Option<Open>, now: Now) -> Vec<Session> {
        self.last_counted = false;
        self.last_taken_back_ms = 0;
        let mut out = Vec::new();
        let Some(open) = open else {
            if self.left.is_none() {
                self.left = Some(now.ms);
                out.extend(self.save(now.ms));
            }
            return out;
        };
        let since = self.left.take().unwrap_or(now.ms);
        let same = |s: &Sitting| s.book == open.book && now.ms.saturating_sub(since) < RETURN_MS;
        if !self.sitting.as_ref().is_some_and(same) {
            out.extend(self.save(now.ms));
            let paused = !now.auto_start;
            let lang = open.seen.lang;
            self.sitting = Some(Sitting::new(open.book, &open.title, lang, now.ms, paused));
        } else if self.day != now.day {
            out.extend(self.save(now.ms));
            self.sitting.as_mut().unwrap().renew(now.ms);
        }
        self.day = now.day;
        let sitting = self.sitting.as_mut().unwrap();
        sitting.title = open.title;
        if since < now.ms {
            sitting.clock.resume_clock(now.ms);
        }
        let (saved, counted, taken_back_ms) =
            sitting.tick(open.seen, now.ms, now.idle_mins, self.foreground);
        self.last_counted = counted;
        self.last_taken_back_ms = taken_back_ms;
        out.extend(saved);
        out
    }

    /// Whether the most recent `tick` counted reading time.
    pub fn last_counted(&self) -> bool {
        self.last_counted
    }

    /// Idle time rewound during the most recent `tick`, in milliseconds.
    pub fn last_taken_back_ms(&self) -> u64 {
        self.last_taken_back_ms
    }

    /// What is not stored yet, before the app closes.
    pub fn save(&mut self, now: u64) -> Option<Session> {
        self.sitting.as_mut()?.save(now)
    }

    pub fn running(&self) -> bool {
        self.sitting.as_ref().is_some_and(Sitting::is_running)
    }

    pub fn toggle(&mut self, now: u64) {
        if let Some(s) = &mut self.sitting {
            s.toggle(now);
        }
    }

    /// `12 min · 340 characters`
    pub fn summary(&self) -> String {
        let s = self.sitting.as_ref();
        s.map_or_else(|| "Not started".into(), Sitting::summary)
    }
}

/// A session as it is to be stored. It replaces the one with the same id.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub book: String,
    pub title: String,
    pub lang: Lang,
    pub started: u64,
    pub ended: u64,
    pub ms: u64,
    pub chars: u64,
}

struct Sitting {
    id: String,
    book: String,
    title: String,
    lang: Lang,
    clock: SessionTimerCore,
    paused: bool,
    started: u64,
    place: u64,
    /// How long each text was on the screen, until it counts.
    shown: HashMap<u64, u64>,
    counted: HashSet<u64>,
    chars: u64,
    saved: (u64, u64),
    saved_at: u64,
}

fn hash(of: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

fn new_id(book: &str, now: u64) -> String {
    let more = std::collections::hash_map::RandomState::new();
    let more = std::hash::BuildHasher::hash_one(&more, book);
    format!("comic-{now}-{more:016x}")
}

impl Sitting {
    fn new(book: String, title: &str, lang: Lang, now: u64, paused: bool) -> Self {
        Self {
            id: new_id(&book, now),
            book,
            title: title.to_owned(),
            lang,
            clock: SessionTimerCore::new(0, now),
            paused,
            started: now,
            place: 0,
            shown: HashMap::new(),
            counted: HashSet::new(),
            chars: 0,
            saved: (0, 0),
            saved_at: now,
        }
    }

    /// A session of its own from here, for a new day. No text counts again.
    fn renew(&mut self, now: u64) {
        self.id = new_id(&self.book, now);
        self.clock.reset(now);
        self.started = now;
        self.chars = 0;
        self.saved = (0, 0);
        self.saved_at = now;
    }

    /// Returns `(saved_session, counted, taken_back_ms)`.
    fn tick(
        &mut self,
        seen: Seen,
        now: u64,
        idle_mins: u32,
        foreground: bool,
    ) -> (Option<Session>, bool, u64) {
        let place = hash(&seen.place);
        let moved = place != self.place;
        self.place = place;
        self.lang = seen.lang;
        let before = self.clock.active_ms;
        let still = seen.away || self.paused;
        let tick = if foreground {
            if moved && !still {
                self.clock.note_activity_while_running(now, idle_mins)
            } else {
                if moved {
                    self.clock.note_activity(now);
                }
                self.clock.tick_foreground(now, still, false, idle_mins)
            }
        } else {
            if moved {
                self.clock.note_activity(now);
            }
            self.clock.tick(now, still, false, idle_mins)
        };
        let counted = self.clock.active_ms > before;
        if counted {
            let more = self.clock.active_ms - before;
            for text in &seen.texts {
                let key = hash(text);
                if self.counted.contains(&key) {
                    continue;
                }
                let shown = self.shown.entry(key).or_default();
                *shown += more;
                if *shown >= READ_MS {
                    self.shown.remove(&key);
                    self.counted.insert(key);
                    self.chars += count_chars(text.1, seen.lang);
                }
            }
        }
        let saved = if tick.trimmed_now {
            let end = now.saturating_sub(tick.idle_elapsed_ms).max(self.started);
            self.save(end)
        } else if now.saturating_sub(self.saved_at) >= SAVE_MS {
            self.save(now)
        } else {
            None
        };
        (saved, counted, tick.trimmed_ms)
    }

    fn save(&mut self, now: u64) -> Option<Session> {
        self.saved_at = now;
        let is = (self.clock.active_ms, self.chars);
        let begun = is.0 >= LEAST_MS || self.saved != (0, 0);
        if !begun || is == self.saved {
            return None;
        }
        self.saved = is;
        Some(Session {
            id: self.id.clone(),
            book: self.book.clone(),
            title: self.title.clone(),
            lang: self.lang,
            started: self.started,
            ended: now,
            ms: is.0,
            chars: is.1,
        })
    }

    /// The clock runs, as far as the reader is concerned.
    fn is_running(&self) -> bool {
        !self.paused && !self.clock.idle_paused
    }

    /// The button stops the clock, or starts it again.
    fn toggle(&mut self, now: u64) {
        self.paused = self.is_running();
        self.clock.resume_clock(now);
    }

    fn summary(&self) -> String {
        let minutes = self.clock.active_ms / 60_000;
        let time = match minutes {
            0 => "Less than a minute".to_owned(),
            n if n < 60 => format!("{n} min"),
            n => format!("{} h {} min", n / 60, n % 60),
        };
        let unit = self.lang.spec().count_unit;
        match self.chars {
            0 => time,
            n => format!("{time} · {} {}", format_int_commas(n), unit.plural()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen<'a>(place: &str, texts: &[(&str, &'a str)]) -> Seen<'a> {
        Seen {
            place: place.into(),
            texts: texts.iter().map(|t| (t.0.to_owned(), t.1)).collect(),
            lang: Lang::Zh,
            away: false,
        }
    }

    #[test]
    fn text_counts_once_and_only_when_there_was_time_to_read_it() {
        let mut s = Sitting::new(book_id("a"), "柯南", Lang::Zh, 0, false);
        let mut now = 0;
        let mut on = |s: &mut Sitting, place: &str, texts: &[(&str, &'static str)], secs| {
            let mut out = None;
            for _ in 0..secs {
                now += 1000;
                out = s.tick(seen(place, texts), now, 5, false).0.or(out);
            }
            out
        };
        assert_eq!(on(&mut s, "1", &[("1", "你好！")], 1), None);
        assert_eq!(s.chars, 0, "turned over after a second");
        on(&mut s, "2", &[("2", "再见"), ("2", "再见")], 3);
        assert_eq!(s.chars, 2);
        on(&mut s, "1", &[("1", "你好！")], 3);
        on(&mut s, "2", &[("2", "再见")], 3);
        assert_eq!(s.chars, 4);
        let saved = on(&mut s, "2", &[("2", "再见")], 25).unwrap();
        assert_eq!((saved.ms, saved.chars), (30_000, 4));
        assert_eq!(saved.book, "comic:a");
        assert!(hanstat_stats::stats::is_comic(&saved.book));

        let id = saved.id;
        s.renew(100_000);
        assert_eq!(s.save(100_000), None);
        for n in 1..=6 {
            s.tick(seen("3", &[("2", "再见")]), 100_000 + n * 1000, 5, false);
        }
        let next = s.save(106_000).unwrap();
        assert_eq!((next.ms, next.chars), (6000, 0));
        assert_ne!(next.id, id);
    }

    #[test]
    fn foreground_clock_counts_eink_cpu_sleep_gaps_under_idle() {
        let mut c = Clock::new_foreground();
        let open = |place: &str| Open {
            book: book_id("boox"),
            title: "漫画".into(),
            seen: seen(place, &[("1", "你好世界")]),
        };
        let mut now = Now {
            ms: 1_000,
            day: 1,
            idle_mins: 10,
            auto_start: true,
        };
        // Start on page 1 and tick 5 normal seconds.
        c.tick(Some(open("p1")), now);
        for _ in 0..5 {
            now.ms += 1_000;
            c.tick(Some(open("p1")), now);
        }
        // Boox suspends CPU for 25 s while user reads page 1, then flips to page 2.
        now.ms += 25_000;
        let saved = c.tick(Some(open("p2")), now);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].ms, 30_000);
    }

    #[test]
    fn a_session_goes_on_at_the_next_chapter_and_ends_with_the_day() {
        let mut c = Clock::default();
        let mut now = Now {
            ms: 0,
            day: 1,
            idle_mins: 5,
            auto_start: true,
        };
        let mut all = Vec::new();
        let mut on = |c: &mut Clock, book: Option<&str>, secs: u64, day: i32| {
            now.day = day;
            for _ in 0..secs {
                now.ms += 1000;
                let open = book.map(|b| Open {
                    book: book_id(b),
                    title: b.into(),
                    seen: seen(&now.ms.to_string(), &[]),
                });
                all.extend(c.tick(open, now));
            }
            std::mem::take(&mut all)
        };
        assert!(on(&mut c, Some("a"), 11, 1).is_empty());
        let left = on(&mut c, None, 60, 1);
        assert_eq!((left.len(), left[0].ms), (1, 10_000));
        let back = on(&mut c, Some("a"), 40, 1);
        assert_eq!(back.last().unwrap().id, left[0].id);
        assert!(back.last().unwrap().ms < 51_000, "not the minute away");
        let next = on(&mut c, Some("a"), 40, 2);
        assert_eq!(next[0].id, left[0].id);
        assert_ne!(next[1].id, left[0].id);
        assert!(next[1].ms <= 31_000);
        assert!(on(&mut c, Some("b"), 1, 2).iter().all(|s| s.title == "a"));
        on(&mut c, None, 400, 2);
        assert_eq!(on(&mut c, Some("b"), 40, 2).last().unwrap().title, "b");
    }

    #[test]
    fn a_comic_left_open_and_a_stopped_clock_count_nothing() {
        let mut s = Sitting::new(book_id("a"), "柯南", Lang::Zh, 0, false);
        for n in 1..=10 {
            s.tick(seen("1", &[]), n * 1000, 1, false);
        }
        let mut trimmed = None;
        for n in 11..=200 {
            trimmed = s.tick(seen("1", &[]), n * 1000, 1, false).0.or(trimmed);
        }
        assert!(!s.is_running());
        assert_eq!(
            s.clock.active_ms, 0,
            "all of it was after the last movement"
        );
        assert_eq!(
            trimmed.map(|t| t.ms),
            Some(0),
            "what was stored is taken back"
        );
        s.tick(seen("2", &[]), 201_000, 1, false);
        assert!(s.is_running());
        s.toggle(201_000);
        assert!(!s.is_running());
        s.tick(seen("3", &[("3", "你")]), 209_000, 1, false);
        assert_eq!((s.clock.active_ms, s.chars), (1000, 0));
        assert_eq!(s.summary(), "Less than a minute");
    }
}

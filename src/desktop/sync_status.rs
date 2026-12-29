//! What the window shows about syncs: how far a running one is, and how the
//! last one went, with each phone and with Dropbox.

use hanstat::android_lan_core::transport::{Progress, Step, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

/// The key of Dropbox. Phones have their ids.
pub const DROPBOX: &str = "dropbox";

pub fn size_text(bytes: u64) -> String {
    match bytes {
        0..=999_999 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..=9_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        10_000_000..=999_999_999 => format!("{:.0} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// `1 book`, `3 books`.
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// A running sync.
#[derive(Default)]
pub struct Live {
    progress: Option<Progress>,
    /// When this amount began to move, and what was there already.
    began: Option<(Instant, u64)>,
    /// When the last news came.
    heard: Option<Instant>,
}

impl Live {
    pub fn set(&mut self, p: Progress) {
        let same = self
            .progress
            .as_ref()
            .is_some_and(|q| q.step == p.step && q.total == p.total && q.done <= p.done);
        if !same {
            self.began = Some((Instant::now(), p.done));
        }
        self.progress = Some(p);
        self.heard = Some(Instant::now());
    }

    /// Between 0 and 1, if it is known.
    pub fn part(&self) -> Option<f32> {
        let p = self.progress.as_ref().filter(|p| p.total > 0)?;
        Some((p.done as f64 / p.total as f64).min(1.0) as f32)
    }

    fn left(&self) -> Option<u64> {
        let p = self.progress.as_ref()?;
        let (since, from) = self.began?;
        time_left(
            since.elapsed().as_secs_f64(),
            p.done - from.min(p.done),
            p.total - p.done.min(p.total),
        )
    }

    pub fn text(&self, name: &str) -> String {
        let Some(p) = &self.progress else {
            return format!("Connected with {name}…");
        };
        let mut far = String::new();
        if p.total > 5_000_000 {
            let done = size_text(p.done.min(p.total));
            far = format!(" · {done} of {}", size_text(p.total));
            match self.left() {
                Some(s @ 0..60) => {
                    far.push_str(&format!(" · {} s left", s.max(1).next_multiple_of(5)))
                }
                Some(s) => far.push_str(&format!(" · {} min left", s.div_ceil(60))),
                None => {}
            }
        }
        // It is given up later, but the user may know why.
        if let Some(s @ 10..) = self.heard.map(|t| t.elapsed().as_secs()) {
            far = format!(" · nothing has moved for {s} s");
        }
        match p.step {
            Step::Preparing if !p.name.is_empty() => format!("{}…{far}", p.name),
            Step::Preparing => format!("Preparing the sync with {name}…{far}"),
            Step::Sending => format!("Sending “{}” to {name}{far}", p.name),
            Step::Receiving => format!("Receiving “{}” from {name}{far}", p.name),
            Step::Saving => format!("Saving what {name} sent…{far}"),
        }
    }
}

/// Seconds, once there is enough to go by.
fn time_left(seconds: f64, moved: u64, rest: u64) -> Option<u64> {
    (seconds > 5.0 && moved > 2_000_000).then_some((rest as f64 * seconds / moved as f64) as u64)
}

/// How the last sync went.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SyncResult {
    /// Unix ms.
    pub at: u64,
    pub ok: bool,
    /// What was synced, or why it stopped.
    pub text: String,
    /// What was left out or failed, each with its reason.
    pub problems: Vec<String>,
    /// Trying again doesn't help before the user does something.
    pub needs_user: bool,
    /// How many have failed since the last good one.
    pub failures: u32,
    pub last_good: u64,
}

impl SyncResult {
    /// Worth a mark on the Sync entry.
    pub fn needs_attention(&self) -> bool {
        self.needs_user || !self.ok && self.failures >= 3
    }
}

static ALL: Mutex<Option<BTreeMap<String, SyncResult>>> = Mutex::new(None);

fn path() -> PathBuf {
    hanstat::models::app_dir().join("sync-results.json")
}

fn with<R>(f: impl FnOnce(&mut BTreeMap<String, SyncResult>) -> (R, bool)) -> R {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(|| hanstat::saver::load_json(&path()).unwrap_or_default());
    let (r, changed) = f(all);
    if changed && let Ok(json) = serde_json::to_vec(all) {
        let _ = hanstat::saver::write(&path(), json);
    }
    r
}

/// The data folder has moved.
pub fn reload() {
    *ALL.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn last(key: &str) -> Option<SyncResult> {
    with(|all| (all.get(key).cloned(), false))
}

pub fn good(key: &str, text: String, mut problems: Vec<String>, needs_user: bool) {
    let mut seen = std::collections::HashSet::new();
    problems.retain(|p| seen.insert(p.clone()));
    problems.truncate(200);
    let at = now_ms();
    let result = SyncResult {
        at,
        ok: true,
        text,
        problems,
        needs_user,
        failures: 0,
        last_good: at,
    };
    with(|all| (all.insert(key.to_owned(), result), true));
}

/// `quiet`: it was only offline, which counts after a day.
pub fn failed(key: &str, text: String, needs_user: bool, quiet: bool) {
    with(|all| {
        let r = all.entry(key.to_owned()).or_default();
        r.at = now_ms();
        r.ok = false;
        r.text = text;
        r.problems.clear();
        r.needs_user = needs_user;
        if !quiet || r.at.saturating_sub(r.last_good) > 86_400_000 {
            r.failures += 1;
        }
        ((), true)
    });
}

pub fn forget(key: &str) {
    with(|all| {
        let had = all.remove(key).is_some();
        ((), had)
    });
}

/// Whether one of these (or Dropbox) needs the user.
pub fn needs_attention<'a>(mut keys: impl Iterator<Item = &'a str>) -> bool {
    with(|all| {
        let any = keys.any(|k| all.get(k).is_some_and(SyncResult::needs_attention));
        (any, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_with_time_left() {
        assert_eq!(time_left(2.0, 50_000_000, 1), None);
        assert_eq!(time_left(10.0, 50_000_000, 100_000_000), Some(20));
        let mut live = Live::default();
        assert_eq!(live.text("Dropbox"), "Connected with Dropbox…");
        let mut at = |done| {
            live.set(Progress {
                step: Step::Sending,
                name: "A".into(),
                done,
                total: 200_000_000,
            });
            live.began = live
                .began
                .map(|(_, from)| (Instant::now() - std::time::Duration::from_secs(10), from));
            (live.text("Dropbox"), live.part())
        };
        // What was there already doesn't count as speed.
        assert_eq!(
            at(100_000_000).0,
            "Sending “A” to Dropbox · 100 MB of 200 MB"
        );
        let (text, part) = at(110_000_000);
        assert_eq!(
            text,
            "Sending “A” to Dropbox · 110 MB of 200 MB · 2 min left"
        );
        assert_eq!(part, Some(0.55));
        live.heard = Some(Instant::now() - std::time::Duration::from_secs(12));
        assert_eq!(
            live.text("Dropbox"),
            "Sending “A” to Dropbox · nothing has moved for 12 s"
        );
        live.set(Progress {
            step: Step::Preparing,
            name: "Sending progress history: 512 of 20,000 entries".into(),
            done: 0,
            total: 0,
        });
        assert_eq!(
            live.text("Phone"),
            "Sending progress history: 512 of 20,000 entries…"
        );
        live.heard = Some(Instant::now() - std::time::Duration::from_secs(15));
        assert_eq!(
            live.text("Phone"),
            "Sending progress history: 512 of 20,000 entries… · nothing has moved for 15 s"
        );
    }

    #[test]
    fn counts_and_sizes() {
        assert_eq!(count(1, "book", "books"), "1 book");
        assert_eq!(count(0, "book", "books"), "0 books");
        assert_eq!(size_text(1), "1 KB");
        assert_eq!(size_text(1_550_000_000), "1.6 GB");
    }
}

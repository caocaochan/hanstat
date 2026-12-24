//! The last lists on the disk: they show at once after a restart, while the
//! site, which can be slow from abroad, is asked for new ones.

use super::{Screen, Shows};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Counts up when [`Shows`] changes its meaning.
const FORMAT: u32 = 1;
const FILES: usize = 60;
/// Older ones say too little about today.
const OLDEST: i64 = 60 * 24 * 60 * 60 * 1000;

#[derive(Serialize)]
struct Out<'a> {
    format: u32,
    at: i64,
    url: &'a str,
    shows: &'a Shows,
}

#[derive(Deserialize)]
struct In {
    format: u32,
    at: i64,
    url: String,
    shows: Shows,
}

/// Without a folder nothing is kept.
#[derive(Default)]
pub(super) struct Lists(Option<PathBuf>);

/// Searches are not written down.
fn name(screen: &Screen) -> Option<String> {
    let safe = |id: &str| {
        let ok = !id.is_empty() && id.len() < 40;
        (ok && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then(|| id.to_owned())
    };
    Some(match screen {
        Screen::Home => "home.json".into(),
        Screen::Ranking(list) => format!("ranking-{}.json", safe(list)?),
        Screen::Updates => "updates.json".into(),
        Screen::Categories => "categories.json".into(),
        Screen::Shelf => "shelf.json".into(),
        Screen::Search(_) => return None,
        Screen::Comic(id) => format!("comic-{}.json", safe(id)?),
    })
}

impl Lists {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self(Some(dir))
    }

    fn file(&self, screen: &Screen) -> Option<PathBuf> {
        Some(self.0.as_ref()?.join(name(screen)?))
    }

    pub(super) fn load(&self, screen: &Screen, now: i64) -> Option<(Shows, String)> {
        let kept = std::fs::read(self.file(screen)?).ok()?;
        let kept: In = serde_json::from_slice(&kept).ok()?;
        let good = kept.format == FORMAT && now - kept.at < OLDEST && screen.is(&kept.url);
        good.then_some((kept.shows, kept.url))
    }

    pub(super) fn save(&self, screen: &Screen, shows: &Shows, url: &str, now: i64) {
        let (Some(dir), Some(file)) = (&self.0, self.file(screen)) else {
            return;
        };
        let kept = Out {
            format: FORMAT,
            at: now,
            url,
            shows,
        };
        let Ok(kept) = serde_json::to_vec(&kept) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        let is_new = !file.exists();
        // One that was cut off cannot be read, and is asked for again.
        let _ = std::fs::write(file, kept);
        if is_new {
            trim(dir);
        }
    }

    pub(super) fn remove(&self, screen: &Screen) {
        if let Some(file) = self.file(screen) {
            let _ = std::fs::remove_file(file);
        }
    }

    /// What may differ for another account.
    pub(super) fn remove_personal(&self) {
        for (_, path) in self.0.as_deref().map(files).unwrap_or_default() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !name.starts_with("ranking-") {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

fn files(dir: &Path) -> Vec<(std::time::SystemTime, PathBuf)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect()
}

fn trim(dir: &Path) {
    let mut files = files(dir);
    files.sort();
    let over = files.len().saturating_sub(FILES);
    for (_, path) in files.into_iter().take(over) {
        let _ = std::fs::remove_file(path);
    }
}

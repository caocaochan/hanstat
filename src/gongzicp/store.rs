//! What has been downloaded for each Gongzicp novel, in `gongzicp/novels/<id>`
//! in the app folder: cached chapter text keyed by Gongzicp `cid` (so adding
//! chapters later rebuilds the EPUB without fetching again), cover, and state.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookState {
    pub novel_id: String,
    pub title: String,
    pub author: String,
    /// The EPUB, rebuilt in place when chapters are added.
    pub path: PathBuf,
    /// Its Library id (content hash) when last written.
    pub book_id: String,
    /// Downloaded Gongzicp chapter IDs (`cid`).
    pub chapters: Vec<u64>,
    /// Spine item ids of that EPUB, in order.
    pub spine: Vec<String>,
    /// Whether the book carries the author's notes (`postscript`).
    #[serde(default)]
    pub notes: bool,
    /// Whether the book keeps the author's intentional blank lines.
    #[serde(default = "default_true")]
    pub blank_lines: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct SavedChapter {
    lines: Vec<String>,
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new() -> Store {
        Store::at(crate::models::app_dir().join("gongzicp").join("novels"))
    }

    pub fn at(root: PathBuf) -> Store {
        Store { root }
    }

    /// The default folder for built Gongzicp EPUBs.
    pub fn books_folder() -> PathBuf {
        crate::models::app_dir().join("Gongzicp books")
    }

    fn dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn chapter(&self, id: &str, cid: u64) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.dir(id).join(format!("ch_{cid}.json"))).ok()?;
        serde_json::from_str::<SavedChapter>(&text)
            .map(|c| c.lines)
            .ok()
    }

    pub fn save_chapter(&self, id: &str, cid: u64, paragraphs: &[String]) -> Result<(), String> {
        write_atomically(
            &self.dir(id).join(format!("ch_{cid}.json")),
            serde_json::to_string(&SavedChapter {
                lines: paragraphs.to_vec(),
            })
            .map_err(|e| e.to_string())?
            .as_bytes(),
        )
    }

    pub fn note(&self, id: &str, cid: u64) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.dir(id).join(format!("note_{cid}.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_note(&self, id: &str, cid: u64, note: &[String]) -> Result<(), String> {
        write_atomically(
            &self.dir(id).join(format!("note_{cid}.json")),
            serde_json::to_string(note)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
    }

    pub fn cover(&self, id: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir(id).join("cover.bin")).ok()
    }

    pub fn save_cover(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        write_atomically(&self.dir(id).join("cover.bin"), bytes)
    }

    pub fn state(&self, id: &str) -> Option<BookState> {
        let text = std::fs::read_to_string(self.dir(id).join("state.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_state(&self, s: &BookState) -> Result<(), String> {
        write_atomically(
            &self.dir(&s.novel_id).join("state.json"),
            serde_json::to_string_pretty(s)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
    }

    /// Every novel's state, most recently modified first.
    pub fn all_states(&self) -> Vec<BookState> {
        let Ok(dirs) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut states: Vec<(std::time::SystemTime, BookState)> = dirs
            .flatten()
            .filter(|d| d.path().is_dir())
            .filter_map(|d| {
                let id = d.file_name().to_string_lossy().into_owned();
                let changed = std::fs::metadata(self.dir(&id).join("state.json"))
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((changed, self.state(&id)?))
            })
            .collect();
        states.sort_by_key(|s| std::cmp::Reverse(s.0));
        states.into_iter().map(|(_, s)| s).collect()
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't make {}: {e}", dir.display()))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(|e| format!("Can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!(
            "Can't replace {} (is it open in another program?): {e}",
            path.display()
        )
    })
}

pub fn file_name(title: &str, id: &str) -> String {
    hanstat_media::catalogues::gongzicp::file_name(title, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::at(dir.path().to_owned());
        assert!(s.chapter("273600", 1896248).is_none());
        s.save_chapter("273600", 1896248, &["一".into(), "".into(), "二".into()])
            .unwrap();
        assert_eq!(s.chapter("273600", 1896248).unwrap(), ["一", "", "二"]);
        s.save_note("273600", 1896248, &["后记".into()]).unwrap();
        assert_eq!(s.note("273600", 1896248), Some(vec!["后记".into()]));
        let st = BookState {
            novel_id: "273600".into(),
            title: "有名".into(),
            author: "木更木更".into(),
            path: dir.path().join("有名.epub"),
            book_id: "abc".into(),
            chapters: vec![1896248],
            spine: vec!["titlepage".into(), "ch_1896248".into()],
            notes: true,
            blank_lines: true,
        };
        s.save_state(&st).unwrap();
        assert_eq!(s.state("273600").unwrap(), st);
        assert_eq!(s.all_states(), [st]);
    }
}

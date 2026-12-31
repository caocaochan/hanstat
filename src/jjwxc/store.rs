//! What has been downloaded for each novel, in `jjwxc/novels/<id>` in the
//! app folder: the text of every fetched chapter (so adding chapters later
//! rebuilds the book without fetching again), the cover, and the book's
//! state (which file holds which chapters, and its spine).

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
    pub chapters: Vec<u32>,
    /// Spine item ids of that EPUB, in order: a rebuilt edition maps the
    /// old positions to new ones by them.
    pub spine: Vec<String>,
    /// The book carries the author's notes (作者有话说).
    #[serde(default)]
    pub notes: bool,
    /// The book shows the author's blank lines. Books of earlier versions
    /// don't have them.
    #[serde(default)]
    pub blank_lines: bool,
}

impl BookState {
    /// The `incomplete` chapters of the book ([`Store::incomplete`]) to fetch
    /// again: all for the author's blank lines, otherwise those of VIP
    /// chapters, which miss text. Not when only adding chapters or changing
    /// what the book shows; that needn't wait for them.
    pub fn fetch_again(
        &self,
        incomplete: &[u32],
        novel: &super::client::Novel,
        adding: bool,
        notes: bool,
        blank_lines: bool,
    ) -> Vec<u32> {
        let changed = notes != self.notes || blank_lines != self.blank_lines;
        let for_blank_lines = blank_lines && !self.blank_lines;
        if !for_blank_lines && (adding || changed) {
            return Vec::new();
        }
        let vip = |n: &u32| novel.chapters.iter().any(|c| c.number == *n && c.vip);
        let mut again = incomplete.to_vec();
        again.retain(|n| blank_lines || vip(n));
        again
    }
}

/// `ch_<n>.json`: an empty line is a blank line of the author's. Files of
/// earlier versions hold the bare list of lines, without blank ones and, in
/// VIP chapters, without the text JJWXC keeps in the page's styles.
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
        Store::at(hanstat::models::app_dir().join("jjwxc").join("novels"))
    }

    pub fn at(root: PathBuf) -> Store {
        Store { root }
    }

    /// The default folder for the books themselves.
    pub fn books_folder() -> PathBuf {
        hanstat::models::app_dir().join("JJWXC books")
    }

    fn dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    fn chapter_file(&self, id: &str, number: u32) -> Option<String> {
        std::fs::read_to_string(self.dir(id).join(format!("ch_{number}.json"))).ok()
    }

    pub fn chapter(&self, id: &str, number: u32) -> Option<Vec<String>> {
        let text = self.chapter_file(id, number)?;
        serde_json::from_str::<SavedChapter>(&text)
            .map(|c| c.lines)
            .or_else(|_| serde_json::from_str(&text))
            .ok()
    }

    /// Whether a chapter was fetched with all its text and blank lines.
    pub fn is_complete(&self, id: &str, number: u32) -> bool {
        self.chapter_file(id, number)
            .is_some_and(|t| serde_json::from_str::<SavedChapter>(&t).is_ok())
    }

    /// The chapters of `book` that an earlier version saved incomplete and that
    /// JJWXC still offers.
    pub fn incomplete(&self, book: &BookState, novel: &super::client::Novel) -> Vec<u32> {
        book.chapters
            .iter()
            .copied()
            .filter(|n| novel.chapters.iter().any(|c| c.number == *n && c.available))
            .filter(|n| !self.is_complete(&book.novel_id, *n))
            .collect()
    }

    pub fn save_chapter(&self, id: &str, number: u32, paragraphs: &[String]) -> Result<(), String> {
        write_atomically(
            &self.dir(id).join(format!("ch_{number}.json")),
            serde_json::to_string(&SavedChapter {
                lines: paragraphs.to_vec(),
            })
            .map_err(|e| e.to_string())?
            .as_bytes(),
        )
    }

    /// A chapter's author's note; `None` when it was never fetched (chapters
    /// saved before notes were kept), empty when it has none.
    pub fn note(&self, id: &str, number: u32) -> Option<Vec<String>> {
        let text =
            std::fs::read_to_string(self.dir(id).join(format!("note_{number}.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_note(&self, id: &str, number: u32, note: &[String]) -> Result<(), String> {
        write_atomically(
            &self.dir(id).join(format!("note_{number}.json")),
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

    /// Every novel's state, the one changed last first.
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

/// A file name from a title: what Windows and macOS refuse, replaced.
pub fn file_name(title: &str, id: &str) -> String {
    hanstat_media::catalogues::jjwxc::file_name(title, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::at(dir.path().to_owned());
        assert!(s.chapter("5", 1).is_none());
        s.save_chapter("5", 1, &["一".into(), "".into(), "二".into()])
            .unwrap();
        assert_eq!(s.chapter("5", 1).unwrap(), ["一", "", "二"]);
        assert!(s.is_complete("5", 1));
        // A chapter saved by an earlier version.
        std::fs::write(s.dir("5").join("ch_2.json"), r#"["一","二"]"#).unwrap();
        assert_eq!(s.chapter("5", 2).unwrap(), ["一", "二"]);
        assert!(!s.is_complete("5", 2) && !s.is_complete("5", 3));
        assert!(s.note("5", 1).is_none());
        s.save_note("5", 1, &[]).unwrap();
        assert_eq!(s.note("5", 1), Some(vec![]));
        let st = BookState {
            novel_id: "5".into(),
            title: "书".into(),
            author: String::new(),
            path: dir.path().join("书.epub"),
            book_id: "abc".into(),
            chapters: vec![1, 2, 3],
            spine: vec!["titlepage".into(), "ch0001".into()],
            notes: true,
            blank_lines: true,
        };
        let listed = |number, available| super::super::client::ChapterInfo {
            number,
            name: String::new(),
            summary: String::new(),
            words: 0,
            vip: false,
            available,
            ordinal: number,
        };
        let mut novel = super::super::client::Novel {
            id: "5".into(),
            title: "书".into(),
            author: String::new(),
            cover_url: None,
            tagline: String::new(),
            intro: Vec::new(),
            tags: Vec::new(),
            status: String::new(),
            chapters: vec![listed(1, true), listed(2, true), listed(3, false)],
        };
        assert_eq!(s.incomplete(&st, &novel), [2]);
        novel.chapters[1].vip = true;
        let again = |book: &BookState, adding, notes, blank_lines| {
            book.fetch_again(&[1, 2], &novel, adding, notes, blank_lines)
        };
        let without = BookState {
            blank_lines: false,
            ..st.clone()
        };
        // Turning blank lines on needs every chapter, a repair the VIP ones.
        assert_eq!(again(&without, true, true, true), [1, 2]);
        assert_eq!(again(&without, false, true, false), [2]);
        assert_eq!(again(&st, false, true, true), [1, 2]);
        for (adding, notes, blank_lines) in [
            (true, true, true),
            (false, false, true),
            (false, true, false),
        ] {
            assert!(again(&st, adding, notes, blank_lines).is_empty());
        }
        s.save_state(&st).unwrap();
        assert_eq!(s.state("5").unwrap(), st);
        assert_eq!(s.all_states(), [st]);
    }

    #[test]
    fn names() {
        assert_eq!(file_name("放学等我", "1"), "放学等我.epub");
        assert_eq!(file_name("a/b: c?", "1"), "a_b_ c_.epub");
        assert_eq!(file_name("  ", "9"), "jjwxc-9.epub");
    }
}

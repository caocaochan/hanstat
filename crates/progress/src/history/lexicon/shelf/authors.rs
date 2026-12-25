//! What only the book file says: author, subjects and series. Read once per
//! book and kept beside the Progress database. Nothing here is synced.
use super::*;
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    /// The file was read for the fields below.
    read: bool,
    /// Earliest day the book is known to have been here. Reading or copying a
    /// book makes new files, so the oldest date seen counts.
    added: Option<i32>,
    author: String,
    subjects: Vec<String>,
    series: String,
    volume: Option<i32>,
}
#[derive(Default)]
pub struct Authors {
    path: PathBuf,
    books: Map<String, Entry>,
    changed: bool,
}
impl Authors {
    pub fn open(path: &Path) -> Self {
        Self {
            path: path.into(),
            books: std::fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
            changed: false,
        }
    }
    /// Fill what the Library does not know itself. `series` lets the file name
    /// the series. The Reading Path's title rule applies when nothing else does.
    pub fn fill(&mut self, info: &mut Edition, document: &Path, series: bool) {
        let e = self.books.entry(info.id.clone()).or_default();
        let first = [e.added, info.added].into_iter().flatten().min();
        self.changed |= first != e.added;
        e.added = first;
        info.added = first;
        if document
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
        {
            if !e.read {
                self.changed = true;
                e.read = true;
                if let Ok(b) = hanstat_reading_core::epub::Epub::open_bounded(
                    document,
                    hanstat_reading_core::extract::EncodingChoice::Auto,
                    hanstat_reading_core::extract::LanguageChoice::Auto,
                ) {
                    e.author = b.author;
                    e.subjects = b.subjects
                }
                if let Ok(Some(s)) = hanstat_reading_core::series::read_epub(document) {
                    e.series = s.name;
                    e.volume = Some((s.index * 10.).round() as i32)
                }
            }
            if info.author.is_empty() {
                info.author = e.author.clone()
            }
            if info.genre.is_empty() {
                info.genre = e.subjects.first().cloned().unwrap_or_default()
            }
            if series && info.series.is_empty() {
                info.series = e.series.clone();
                info.volume = e.volume
            }
        }
        if series
            && info.series.is_empty()
            && let Some((name, n)) = hanstat_reading_core::series::detect_from_title(&info.title)
        {
            info.series = name;
            info.volume = Some((n as i32).saturating_mul(10))
        }
    }
    /// A lost cache is read again from the books. Saving now and then on the
    /// way keeps what was read of a large Library if the app is closed.
    pub fn save(&mut self) {
        if self.changed
            && let Ok(bytes) = serde_json::to_vec(&self.books)
        {
            let part = self.path.with_extension("part");
            if std::fs::write(&part, bytes).is_ok() {
                self.changed = std::fs::rename(part, &self.path).is_err();
            }
        }
    }
}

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
/// `true` when there was something to read.
fn read(e: &mut Entry, document: &Path) -> bool {
    if e.read || !is_epub(document) {
        return false;
    }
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
    true
}
#[derive(Default)]
pub struct Authors {
    path: PathBuf,
    books: Map<String, Entry>,
    changed: bool,
}
fn is_epub(document: &Path) -> bool {
    document
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}
fn load(path: &Path) -> Map<String, Entry> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
/// What the file may say when the user has not said it.
#[derive(Clone, Copy, Debug)]
pub struct Unsaid {
    pub author: bool,
    pub series: bool,
}
impl Authors {
    pub fn open(path: &Path) -> Self {
        Self {
            path: path.into(),
            books: load(path),
            changed: false,
        }
    }
    /// The author in the file of a book that was read before. Empty for none.
    pub fn author(&self, id: &str) -> Option<&str> {
        self.books
            .get(id)
            .filter(|e| e.read)
            .map(|e| e.author.as_str())
    }
    /// As [`Self::author`], from the file if need be.
    pub fn read(&mut self, id: &str, document: &Path) -> &str {
        let e = self.books.entry(id.to_owned()).or_default();
        self.changed |= read(e, document);
        &e.author
    }
    /// Fill what the Library does not know itself. The Reading Path's title
    /// rule applies when nothing else names the series.
    pub fn fill(&mut self, info: &mut Edition, document: &Path, unsaid: Unsaid) {
        let series = unsaid.series;
        let e = self.books.entry(info.id.clone()).or_default();
        let first = [e.added, info.added].into_iter().flatten().min();
        self.changed |= first != e.added;
        e.added = first;
        info.added = first;
        if is_epub(document) {
            self.changed |= read(e, document);
            if unsaid.author && info.author.is_empty() {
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
        // The Library reads authors while Progress does.
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        if !self.changed {
            return;
        }
        let _guard = LOCK.lock();
        for (id, theirs) in load(&self.path) {
            let ours = self.books.entry(id).or_default();
            if !ours.read && theirs.read {
                let added = [ours.added, theirs.added].into_iter().flatten().min();
                *ours = Entry { added, ..theirs }
            }
        }
        if let Ok(bytes) = serde_json::to_vec(&self.books) {
            let part = self.path.with_extension("part");
            if std::fs::write(&part, bytes).is_ok() {
                self.changed = std::fs::rename(part, &self.path).is_err();
            }
        }
    }
}

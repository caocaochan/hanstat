//! The books analysed before, with their headline statistics, for the
//! History view. Kept in `%LOCALAPPDATA%\hanstat\history.json` (on macOS
//! `~/Library/Application Support/hanstat/history.json`, on Linux
//! `~/.local/share/hanstat/history.json`; see [`crate::models::app_dir`]).
//!
//! A book is identified by the SHA-256 of its file, so a renamed or moved
//! copy is still the same book; a file changed in place is recognised by its
//! path. Recording a book replaces any entry that matches either way.
//! An entry's path is normally the Library's own copy of the book
//! ([`crate::books`]); a copy is deleted with its entry.
//!
//! An entry holds what the Overview showed when it was recorded: the
//! sections included then, the segmenter used, and the known-word coverage
//! from the Anki cards and word lists in use at the time.
//!
//! Rows of every language share a file and are kept in one list per
//! language ([`Lang`]).

use hanstat_reading_core::lang::{Lang, PerLang};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Layout of the file; a file of a later layout is not overwritten.
/// 2: rows may be Japanese. Builds of format 1 dropped Japanese rows when
/// they read the file, so they must open it read-only.
const FORMAT: u32 = 2;

mod coverage;
mod row;

pub use coverage::Known;
pub use row::{Entry, RowLanguage, Stats};

#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    books: Vec<Entry>,
}

/// The saved list, newest first.
#[derive(Default)]
pub struct History {
    /// Each language's books, newest first.
    lists: PerLang<Vec<Entry>>,
    path: PathBuf,
    /// The file is of a later layout, or unreadable: it is left alone.
    read_only: bool,
}

impl History {
    pub fn path() -> PathBuf {
        crate::models::app_dir().join("history.json")
    }

    /// Missing file → empty. An unreadable one is reported and never overwritten.
    pub fn load() -> (History, Option<String>) {
        Self::load_from(Self::path())
    }

    pub fn load_from(path: PathBuf) -> (History, Option<String>) {
        let mut h = History {
            lists: PerLang::default(),
            path,
            read_only: false,
        };
        let warn = match crate::saver::read(&h.path) {
            Err(_) => None,
            Ok(b) => match serde_json::from_slice::<File>(&b) {
                Ok(f) if f.format <= FORMAT => {
                    for mut e in f.books {
                        let lang = e.stats.language.lang();
                        // Korean and Japanese rows of a build that analysed
                        // them with another analyzer come back uncounted.
                        let current = match lang {
                            Lang::Zh => true,
                            Lang::Ko => {
                                e.stats.segmenter == crate::segment::SegmenterKind::Kiwi.label()
                            }
                            Lang::Ja => {
                                e.stats.segmenter == crate::segment::SegmenterKind::Sudachi.label()
                            }
                            l if l.is_latin() => {
                                e.stats.segmenter == crate::segment::SegmenterKind::European.label()
                            }
                            _ => true,
                        };
                        if !current {
                            e.stats = Stats::uncounted(lang, &e.stats.format);
                            e.sections = None;
                            e.inputs.clear();
                        }
                        h.lists[lang].push(e);
                    }
                    for list in &mut h.lists.0 {
                        list.sort_by_key(|e| std::cmp::Reverse(e.analysed));
                    }
                    None
                }
                Ok(f) => {
                    h.read_only = true;
                    Some(format!(
                        "{} is from a newer 夜读 (format {}); the library is not saved",
                        h.path.display(),
                        f.format
                    ))
                }
                Err(e) => {
                    h.read_only = true;
                    Some(format!(
                        "Ignoring unreadable {}: {e}; the library is not saved",
                        h.path.display()
                    ))
                }
            },
        };
        (h, warn)
    }

    /// Add `entry`, replacing any entry for the same file or the same path,
    /// and save. Nothing is written if the book's entry already has these
    /// statistics, unless `touch` (a fresh analysis, which moves it to the top).
    pub fn record(&mut self, mut entry: Entry, touch: bool) -> Result<bool, String> {
        self.keep_own_path(&mut entry);
        let same = |e: &Entry| e.id == entry.id || same_path(&e.path, &entry.path);
        if !touch
            && let Some(e) = self.all().find(|e| same(e))
            && e.id == entry.id
            && e.stats == entry.stats
            && e.title == entry.title
            && e.path == entry.path
            && e.sections == entry.sections
            && e.inputs == entry.inputs
        {
            return Ok(false);
        }
        // A replaced entry of another file (same path, changed contents) takes
        // its cover and vocabulary profile with it.
        for old in self.all().filter(|e| same(e) && e.id != entry.id) {
            let _ = self.covers().rekey(&old.id, &entry.id);
            self.delete_files(&old.id);
        }
        for list in &mut self.lists.0 {
            list.retain(|e| !same(e));
        }
        self.list_for(&entry).insert(0, entry);
        self.save().map(|_| true)
    }

    /// Replace the book's entry with `entry`, a background re-analysis, where
    /// it is: the entry keeps its place and the time it was analysed. Nothing
    /// happens if the book is no longer in the list (removed meanwhile).
    pub fn refresh(&mut self, mut entry: Entry) -> Result<bool, String> {
        self.keep_own_path(&mut entry);
        let same = |e: &Entry| e.id == entry.id || same_path(&e.path, &entry.path);
        let lang = entry.stats.language.lang();
        let Some(i) = self.rows(lang).iter().position(same) else {
            if self.all().any(same) {
                return self.record(entry, false);
            }
            return Ok(false);
        };
        // Other entries of the same file or path (a book changed in place:
        // its old contents) go, with their covers and word data.
        let stale: Vec<String> = self
            .rows(lang)
            .iter()
            .filter(|e| same(e) && e.id != entry.id)
            .map(|e| e.id.clone())
            .collect();
        let mut k = 0;
        self.list_for(&entry).retain(|e| {
            k += 1;
            k - 1 == i || !same(e)
        });
        if !self.read_only {
            for id in &stale {
                let _ = self.covers().rekey(id, &entry.id);
                self.delete_files(id);
            }
        }
        // Only the first match is left, so it is still the first.
        let list = self.list_for(&entry);
        let i = list.iter().position(same).unwrap();
        entry.analysed = list[i].analysed;
        list[i] = entry;
        self.save().map(|_| true)
    }

    /// Add book `entry`, not analysed ([`Stats::uncounted`]), at the top of
    /// its language's list, replacing any row for the same file or path, and save.
    pub fn record_uncounted(&mut self, mut entry: Entry) -> Result<(), String> {
        let lang = entry.stats.language.lang();
        let app = self.path.parent().unwrap_or(&self.path);
        if let Some(e) = self.lists[lang].iter().find(|e| e.id == entry.id)
            && crate::books::is_own_in(app, &e.path)
            && !crate::books::is_own_in(app, &entry.path)
        {
            entry.path = e.path.clone();
        }
        self.lists[lang].retain(|e| e.id != entry.id && !same_path(&e.path, &entry.path));
        self.lists[lang].insert(0, entry);
        self.save()
    }

    /// Book `id`'s row, of any language.
    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.all().find(|e| e.id == id)
    }

    /// Update book `id`'s included-sections mask (`None`: not chosen yet) and
    /// clear its cached `inputs` fingerprint so the next Library refresh
    /// re-analyses it.
    pub fn set_sections(
        &mut self,
        id: &str,
        sections: impl Into<Option<Vec<bool>>>,
    ) -> Result<bool, String> {
        let sections = sections.into();
        let mut changed = false;
        for list in &mut self.lists.0 {
            if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                if e.sections != sections {
                    e.sections = sections;
                    e.inputs.clear();
                    changed = true;
                }
                break;
            }
        }
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    /// Every row, language by language (for what the languages share: the
    /// Library, Home, covers, copies).
    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.lists.0.iter().flatten()
    }

    /// One language's rows, newest first.
    pub fn rows(&self, lang: Lang) -> &[Entry] {
        &self.lists[lang]
    }

    /// The languages that have rows, in [`Lang::ALL`] order.
    pub fn langs(&self) -> impl Iterator<Item = Lang> + '_ {
        self.lists
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(lang, _)| lang)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        for list in &mut self.lists.0 {
            list.retain(|e| e.id != id);
        }
        if !self.read_only {
            self.delete_files(id);
        }
        self.save()
    }

    /// Book `old` is now book `new`: its file was rebuilt in place (a
    /// DuChinese story that gained chapters). Its entry keeps its place and
    /// takes the new id, with its cover and word data, until it is analysed
    /// again. `false` if there is no such entry.
    pub fn rekey(&mut self, old: &str, new: &str) -> Result<bool, String> {
        if old == new || self.read_only || self.find(new).is_some() {
            return Ok(false);
        }
        let moves = [
            (self.cover(old), self.cover(new)),
            (self.large_cover(old), self.large_cover(new)),
            (self.profile(old), self.profile(new)),
        ];
        let Some(e) = self.lists.0.iter_mut().flatten().find(|e| e.id == old) else {
            return Ok(false);
        };
        e.id = new.to_owned();
        for (from, to) in moves {
            if from.is_file() {
                let _ = std::fs::rename(&from, &to);
            }
        }
        self.save().map(|_| true)
    }

    /// Where the cover thumbnail of book `id` is kept (it may not exist).
    pub fn cover(&self, id: &str) -> PathBuf {
        cover_in(&self.path, id)
    }

    /// Where the large cover of book `id` is kept, for Home (it may not exist).
    pub fn large_cover(&self, id: &str) -> PathBuf {
        large_cover_in(&self.path, id)
    }

    /// Where the vocabulary profile of book `id` is kept (it may not exist);
    /// see [`crate::profile`].
    pub fn profile(&self, id: &str) -> PathBuf {
        crate::profile::path_in(&self.path, id)
    }

    /// Where book `id`'s words occur ([`crate::profile::Positions`]).
    pub fn positions(&self, id: &str) -> PathBuf {
        crate::profile::positions_path_in(&self.path, id)
    }

    /// Through [`crate::saver`]: in the window, written in the background.
    fn save(&self) -> Result<(), String> {
        if self.read_only {
            return Ok(());
        }
        #[derive(Serialize)]
        struct FileRef<'a> {
            format: u32,
            books: Vec<&'a Entry>,
        }
        let file = FileRef {
            format: FORMAT,
            books: self.all().collect(),
        };
        crate::saver::write(&self.path, serde_json::to_vec_pretty(&file).unwrap())
    }

    /// Take book `id` out of the list without deleting its cover and word
    /// data, so that [`Self::restore`] can put it back: its place and entry.
    pub fn take(&mut self, id: &str) -> Result<Option<(usize, Entry)>, String> {
        let mut found = false;
        let taken = self.take_matching(|e| {
            let matched = !found && e.id == id;
            found |= matched;
            matched
        })?;
        Ok(taken.into_iter().next())
    }

    /// Take a group of books, of any language, and save the updated list
    /// once. Each comes with its place in its own list.
    pub fn take_matching(
        &mut self,
        mut matches: impl FnMut(&Entry) -> bool,
    ) -> Result<Vec<(usize, Entry)>, String> {
        let mut taken = Vec::new();
        for list in &mut self.lists.0 {
            let mut index = 0;
            list.retain_mut(|e| {
                let remove = matches(e);
                if remove {
                    taken.push((index, e.clone()));
                }
                index += 1;
                !remove
            });
        }
        if !taken.is_empty()
            && let Err(err) = self.save()
        {
            for (index, entry) in taken.iter().cloned() {
                let list = self.list_for(&entry);
                list.insert(index.min(list.len()), entry);
            }
            return Err(err);
        }
        Ok(taken)
    }

    /// The list a row belongs in: its language's.
    fn list_for(&mut self, e: &Entry) -> &mut Vec<Entry> {
        &mut self.lists[e.stats.language.lang()]
    }

    /// Put back an entry [`Self::take`] took, unless the book has been
    /// recorded again meanwhile.
    pub fn restore(&mut self, i: usize, e: Entry) -> Result<(), String> {
        self.restore_taken(&[(i, e)])
    }

    /// Restore a group returned by [`Self::take_matching`], in its original order.
    pub fn restore_taken(&mut self, taken: &[(usize, Entry)]) -> Result<(), String> {
        let mut inserted = Vec::new();
        for (index, entry) in taken {
            if self
                .all()
                .any(|e| e.id == entry.id || same_path(&e.path, &entry.path))
            {
                continue;
            }
            let list = self.list_for(entry);
            let index = (*index).min(list.len());
            list.insert(index, entry.clone());
            inserted.push(entry.id.clone());
        }
        if !inserted.is_empty()
            && let Err(err) = self.save()
        {
            for list in &mut self.lists.0 {
                list.retain(|e| !inserted.contains(&e.id));
            }
            return Err(err);
        }
        Ok(())
    }

    /// Delete the cover and word data of a book taken out with
    /// [`Self::take`], unless it is in the list again.
    pub fn forget(&self, id: &str) {
        if self.read_only || self.find(id).is_some() {
            return;
        }
        self.delete_files(id);
    }

    /// Delete book `id`'s cover, word data and copy.
    fn delete_files(&self, id: &str) {
        let _ = std::fs::remove_file(self.cover(id));
        let _ = std::fs::remove_file(self.large_cover(id));
        let _ = self.covers().forget(id);
        let _ = std::fs::remove_file(self.profile(id));
        let _ = std::fs::remove_file(self.positions(id));
        // Its analysis as other devices get it (`sync_backend::synced_analysis`).
        let synced = self.path.with_file_name("synced-analysis");
        let _ = std::fs::remove_file(synced.join(format!("{id}.zst")));
        crate::books::delete(&self.books(), id);
    }

    /// The covers the user chose.
    fn covers(&self) -> hanstat_comics::covers::Covers {
        hanstat_comics::covers::Covers::new(self.path.parent().unwrap_or(&self.path))
    }

    /// The Library's own copies of its books ([`crate::books`]).
    pub fn books(&self) -> PathBuf {
        crate::books::dir_in(&self.path)
    }

    /// A book recorded from elsewhere (its copy could not be made, or an
    /// analysis started before the copy was) keeps the copy its entry has.
    fn keep_own_path(&self, entry: &mut Entry) {
        let app = self.path.parent().unwrap_or(&self.path);
        if let Some(e) = self.find(&entry.id)
            && crate::books::is_own_in(app, &e.path)
            && !crate::books::is_own_in(app, &entry.path)
        {
            entry.path = e.path.clone();
        }
    }

    /// The books whose entries point outside hanstat's folder (added before
    /// the Library kept copies): id and path. None while the file is not saved.
    pub fn outside(&self) -> Vec<(String, PathBuf)> {
        if self.read_only {
            return Vec::new();
        }
        let app = self.path.parent().unwrap_or(&self.path);
        self.all()
            .filter(|e| !crate::books::is_own_in(app, &e.path))
            .map(|e| (e.id.clone(), e.path.clone()))
            .collect()
    }

    /// Books copied into the Library: each id's entry now points at its copy.
    pub fn relocate(&mut self, moved: &[(String, PathBuf)]) -> Result<(), String> {
        let mut changed = false;
        for (id, path) in moved {
            if let Some(e) = self.lists.0.iter_mut().flatten().find(|e| e.id == *id) {
                e.path = path.clone();
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }
}

/// Cover thumbnails are no larger than this (pixels), about four times the
/// size they're drawn at, for high-DPI screens and the larger hover view.
pub const COVER_MAX: (u32, u32) = (120, 168);

/// `covers/<id>.png` next to the history file.
fn cover_in(history: &Path, id: &str) -> PathBuf {
    history.with_file_name("covers").join(format!("{id}.png"))
}

/// Where the cover thumbnail of book `id` is kept, in the default folder.
pub fn cover_path(id: &str) -> PathBuf {
    cover_in(&History::path(), id)
}

/// Large covers, for Home's books (pixels): sharp at the size Home draws
/// them on a screen at twice the usual density.
pub const LARGE_COVER_MAX: (u32, u32) = (480, 720);

/// `covers/large/<id>.png` next to the history file.
fn large_cover_in(history: &Path, id: &str) -> PathBuf {
    history
        .with_file_name("covers")
        .join("large")
        .join(format!("{id}.png"))
}

/// Where the large cover of book `id` is kept, in the default folder.
pub fn large_cover_path(id: &str) -> PathBuf {
    large_cover_in(&History::path(), id)
}

/// Shrink a book's cover (JPEG, PNG, GIF or WebP) to fit [`COVER_MAX`] and
/// save it as PNG at `dest`, under a temporary name first.
pub fn save_cover(image: &[u8], dest: &Path) -> Result<(), String> {
    let img = image::load_from_memory(image).map_err(|e| format!("Cannot read the cover: {e}"))?;
    write_png(img.thumbnail(COVER_MAX.0, COVER_MAX.1).into_rgba8(), dest)
}

/// As [`save_cover`], at most [`LARGE_COVER_MAX`]: never larger than the
/// image itself.
pub fn save_large_cover(image: &[u8], dest: &Path) -> Result<(), String> {
    let img = image::load_from_memory(image).map_err(|e| format!("Cannot read the cover: {e}"))?;
    let (w, h) = LARGE_COVER_MAX;
    let img = if img.width() > w || img.height() > h {
        img.resize(w, h, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    write_png(img.into_rgba8(), dest)
}

/// Save `thumb` as PNG at `dest`, under a temporary name first.
fn write_png(thumb: image::RgbaImage, dest: &Path) -> Result<(), String> {
    let dir = dest.parent().unwrap();
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let tmp = dest.with_extension(format!("png.{}.tmp", std::process::id()));
    thumb
        .save_with_format(&tmp, image::ImageFormat::Png)
        .map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot write {}: {e}", dest.display())
    })
}

/// Windows paths compare without regard to case.
pub fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// SHA-256 of a file, lowercase hex: what identifies a book in the history.
pub fn file_id(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    reader_id(&mut f)
}

/// SHA-256 from an open file handle, so callers can verify the exact file they use.
pub fn reader_id(reader: &mut impl Read) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "12 days ago", "2025-03-14".
pub fn age(then: u64, now: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        _ if s < 60 * 86_400 => format!("{} days ago", s / 86_400),
        _ => date(then),
    }
}

/// UTC date and time, "2025-03-14 18:05 UTC".
pub fn date_time(t: u64) -> String {
    let (h, m) = ((t % 86_400) / 3600, (t % 3600) / 60);
    format!("{} {h:02}:{m:02} UTC", date(t))
}

/// UTC calendar date of a Unix time (Hinnant's days-to-civil).
pub fn date(t: u64) -> String {
    hanstat_stats::stats::format_ymd((t / 86_400) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: &str, words: u64, at: u64) -> Entry {
        Entry {
            id: id.into(),
            path: path.into(),
            title: "t".into(),
            analysed: at,
            stats: Stats {
                format: "EPUB".into(),
                language: Default::default(),
                variant: "Simplified".into(),
                segmenter: "LTP perceptron".into(),
                sections_included: 1,
                sections_total: 1,
                han_total: 1,
                han_unique: 1,
                words_total: words,
                words_unique: 1,
                words_for_98: 1,
                known: None,
            },
            sections: None,
            inputs: String::new(),
        }
    }

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "hanstat-history-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d.join("history.json")
    }

    fn korean(id: &str, at: u64) -> Entry {
        Entry {
            stats: Stats::uncounted(Lang::Ko, "EPUB"),
            ..entry(id, &format!("C:/books/{id}.epub"), 0, at)
        }
    }

    /// Korean rows are kept apart from the Chinese ones, saved in the same
    /// file, and taken out and put back with them.
    #[test]
    fn korean_rows_apart() {
        let p = temp().with_file_name("korean.json");
        let (mut h, _) = History::load_from(p.clone());
        h.record(entry("zh", "C:/books/zh.epub", 10, 1), true)
            .unwrap();
        h.record_uncounted(korean("k1", 2)).unwrap();
        h.record_uncounted(korean("k2", 3)).unwrap();
        // The same book again moves to the top, once.
        h.record_uncounted(korean("k1", 4)).unwrap();
        assert_eq!(h.rows(Lang::Zh).len(), 1);
        let ids = |h: &History| {
            h.rows(Lang::Ko)
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&h), ["k1", "k2"]);
        assert!(h.find("k2").is_some() && h.find("zh").is_some());
        // Saved together, read back apart.
        let (mut h, w) = History::load_from(p.clone());
        assert!(w.is_none());
        assert_eq!(h.rows(Lang::Zh).len(), 1);
        assert_eq!(ids(&h), ["k1", "k2"]);
        // Taken out with a Chinese book, and put back in their own lists.
        let taken = h.take_matching(|e| e.id == "k1" || e.id == "zh").unwrap();
        assert!(h.rows(Lang::Zh).is_empty());
        assert_eq!(ids(&h), ["k2"]);
        h.restore_taken(&taken).unwrap();
        assert_eq!(h.rows(Lang::Zh).len(), 1);
        assert_eq!(ids(&h), ["k1", "k2"]);
        h.remove("k2").unwrap();
        assert_eq!(ids(&h), ["k1"]);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// A Korean row of a build that still analysed Korean comes back without
    /// its counts, and so does a Japanese one (no Japanese analysis yet).
    /// A file of format 1 is read and saved as format 2.
    #[test]
    fn old_korean_and_japanese_rows_lose_their_counts() {
        let p = temp().with_file_name("old.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let row = |id: &str, lang: &str| {
            let mut e = entry(id, &format!("C:/books/{id}.epub"), 5, 1);
            e.stats.language = serde_json::from_value(serde_json::json!(lang)).unwrap();
            e
        };
        let file = serde_json::json!({
            "format": 1,
            "books": [row("ko", "Korean"), row("ja", "Japanese"), row("zh", "Chinese")],
        });
        std::fs::write(&p, serde_json::to_vec(&file).unwrap()).unwrap();
        let (mut h, w) = History::load_from(p.clone());
        assert!(w.is_none());
        assert_eq!(h.rows(Lang::Zh).len(), 1);
        assert_eq!(h.rows(Lang::Ko).len(), 1);
        assert_eq!(
            h.rows(Lang::Ko)[0].stats,
            Stats::uncounted(Lang::Ko, "EPUB")
        );
        assert_eq!(
            h.rows(Lang::Ja)[0].stats,
            Stats::uncounted(Lang::Ja, "EPUB")
        );
        assert_eq!(
            h.langs().collect::<Vec<_>>(),
            vec![Lang::Zh, Lang::Ko, Lang::Ja]
        );
        h.remove("zh").unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(saved["format"], FORMAT);
        assert_eq!(saved["books"].as_array().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn refresh_keeps_place_and_date() {
        let p = temp().with_file_name("refresh.json");
        let (mut h, _) = History::load_from(p.clone());
        for (i, id) in ["a", "b", "c"].into_iter().enumerate() {
            h.record(
                entry(id, &format!("C:/books/{id}.epub"), 10, i as u64),
                true,
            )
            .unwrap();
        }
        // Newest first: c, b, a. b is analysed again in the background.
        let mut e = entry("b", "C:/books/b.epub", 99, 50);
        e.inputs = "new".into();
        e.sections = Some(vec![true, false]);
        assert!(h.refresh(e).unwrap());
        let got: Vec<(&str, u64, u64)> = h
            .rows(Lang::Zh)
            .iter()
            .map(|e| (e.id.as_str(), e.stats.words_total, e.analysed))
            .collect();
        assert_eq!(got, [("c", 10, 2), ("b", 99, 1), ("a", 10, 0)]);
        assert_eq!(
            h.rows(Lang::Zh)[1].sections_for(2),
            Some(&[true, false][..])
        );
        assert_eq!(h.rows(Lang::Zh)[1].sections_for(3), None);
        // The file changed in place: the new contents take the old row's place.
        assert!(h.refresh(entry("b2", "C:/books/b.epub", 7, 60)).unwrap());
        let ids: Vec<&str> = h.rows(Lang::Zh).iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["c", "b2", "a"]);
        // Removed while it was being analysed: not brought back.
        h.remove("a").unwrap();
        assert!(!h.refresh(entry("a", "C:/books/a.epub", 1, 70)).unwrap());
        assert_eq!(h.rows(Lang::Zh).len(), 2);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn replaces_same_file_or_path() {
        let p = temp();
        let (mut h, w) = History::load_from(p.clone());
        assert!(w.is_none() && h.rows(Lang::Zh).is_empty());
        h.record(entry("a", "C:/books/a.epub", 10, 1), true)
            .unwrap();
        h.record(entry("b", "C:/books/b.epub", 20, 2), true)
            .unwrap();
        // Same file, moved: replaced.
        h.record(entry("a", "D:/a.epub", 11, 3), true).unwrap();
        // Same path, file changed: replaced (on Windows, whatever the case).
        let b = if cfg!(windows) {
            "c:/BOOKS/b.epub"
        } else {
            "C:/books/b.epub"
        };
        h.record(entry("c", b, 21, 4), true).unwrap();
        let ids: Vec<&str> = h.rows(Lang::Zh).iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["c", "a"]);
        // Unchanged statistics are not rewritten unless touched.
        assert!(!h.record(entry("a", "D:/a.epub", 11, 9), false).unwrap());
        assert!(h.record(entry("a", "D:/a.epub", 12, 9), false).unwrap());

        let (h2, w) = History::load_from(p.clone());
        assert!(w.is_none());
        let got: Vec<(&str, u64)> = h2
            .rows(Lang::Zh)
            .iter()
            .map(|e| (e.id.as_str(), e.stats.words_total))
            .collect();
        assert_eq!(got, [("a", 12), ("c", 21)]);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn covers_are_shrunk_and_go_with_their_entry() {
        let p = temp();
        let (mut h, _) = History::load_from(p.clone());
        let mut big = Vec::new();
        image::RgbImage::from_pixel(600, 840, image::Rgb([200, 30, 30]))
            .write_to(
                &mut std::io::Cursor::new(&mut big),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        for id in ["a", "b"] {
            save_cover(&big, &h.cover(id)).unwrap();
        }
        let t = image::open(h.cover("a")).unwrap();
        assert_eq!((t.width(), t.height()), COVER_MAX);
        assert!(save_cover(b"not an image", &h.cover("x")).is_err());

        h.record(entry("a", "a.epub", 1, 1), true).unwrap();
        h.record(entry("b", "b.epub", 1, 2), true).unwrap();
        // b.epub changed in place: the old file's cover goes.
        h.record(entry("b2", "b.epub", 1, 3), true).unwrap();
        assert!(!h.cover("b").exists());
        h.remove("a").unwrap();
        assert!(!h.cover("a").exists());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn bulk_removal_can_restore_nonadjacent_books_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let (mut h, _) = History::load_from(path.clone());
        for id in ["d", "c", "b", "a"] {
            h.record(entry(id, id, 1, 1), true).unwrap();
        }

        let taken = h
            .take_matching(|e| matches!(e.id.as_str(), "a" | "c"))
            .unwrap();
        let ids = |h: &History| {
            h.rows(Lang::Zh)
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&History::load_from(path.clone()).0), ["b", "d"]);
        h.restore_taken(&taken).unwrap();
        assert_eq!(ids(&History::load_from(path).0), ["a", "b", "c", "d"]);
    }

    #[test]
    fn unreadable_file_is_left_alone() {
        let p = temp();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "not json").unwrap();
        let (mut h, w) = History::load_from(p.clone());
        assert!(w.is_some());
        h.record(entry("a", "a", 1, 1), true).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "not json");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// Rows go to their language's list by the name they were saved with.
    #[test]
    fn rows_keep_their_language() {
        let p = temp().with_file_name("languages.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let (mut h, _) = History::load_from(p.clone());
        h.record(entry("zh", "zh.epub", 1, 3), true).unwrap();
        h.record(entry("ko", "ko.epub", 1, 2), true).unwrap();
        h.record(entry("ja", "ja.epub", 1, 1), true).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        for b in json["books"].as_array_mut().unwrap() {
            let lang = match b["id"].as_str().unwrap() {
                "ko" => "Korean",
                "ja" => "Japanese",
                _ => continue,
            };
            b["stats"]["language"] = lang.into();
        }
        std::fs::write(&p, serde_json::to_vec(&json).unwrap()).unwrap();
        let (h, w) = History::load_from(p.clone());
        assert!(w.is_none());
        for (lang, id) in [(Lang::Zh, "zh"), (Lang::Ko, "ko"), (Lang::Ja, "ja")] {
            let ids: Vec<&str> = h.rows(lang).iter().map(|e| e.id.as_str()).collect();
            assert_eq!(ids, [id]);
        }
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn entries_keep_and_lose_their_copies() {
        let p = temp().with_file_name("copies.json");
        let (mut h, _) = History::load_from(p.clone());
        let books = h.books();
        // Outside hanstat's folder (the history file's).
        let src = p.parent().unwrap().with_extension("source");
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(&src).unwrap();
        let (a, b) = (src.join("a.epub"), src.join("b.epub"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let ia = crate::books::import(&books, &a, None).unwrap();
        let ib_id = file_id(&b).unwrap();
        // One recorded at its copy, one added before the Library kept copies.
        h.record(entry(&ia.id, ia.path.to_str().unwrap(), 1, 1), true)
            .unwrap();
        h.record(entry(&ib_id, b.to_str().unwrap(), 1, 2), true)
            .unwrap();
        assert_eq!(h.outside(), [(ib_id.clone(), b.clone())]);
        // A background analysis of the original keeps the copy.
        h.refresh(entry(&ia.id, a.to_str().unwrap(), 5, 9)).unwrap();
        let e = h.rows(Lang::Zh).iter().find(|e| e.id == ia.id).unwrap();
        assert_eq!((e.path.clone(), e.stats.words_total), (ia.path.clone(), 5));
        // Copied at start: the entry follows.
        let ib = crate::books::import(&books, &b, Some(&ib_id)).unwrap();
        h.relocate(&[(ib_id.clone(), ib.path.clone())]).unwrap();
        assert!(h.outside().is_empty());
        // The originals don't matter any more; removing a book deletes its copy.
        std::fs::remove_dir_all(&src).unwrap();
        assert!(ib.path.is_file());
        h.take(&ib_id).unwrap();
        h.forget(&ib_id);
        assert!(!ib.path.exists());
        h.remove(&ia.id).unwrap();
        assert!(!ia.path.exists());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date_time(1_763_312_400), "2025-11-16 17:00 UTC");
        assert_eq!(age(100, 130), "just now");
        assert_eq!(age(0, 7200), "2 h ago");
        assert_eq!(age(0, 86_400 * 3), "3 days ago");
    }
}

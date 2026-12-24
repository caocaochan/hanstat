//! The user's comics on this device: the [`Store`], covers, copies 夜读 keeps,
//! and unpacked archives. The desktop app and Android differ only in how they
//! open a file.

use crate::book::{Book, Input, Progress, copy_file, trim, write_file};
use crate::reading::TextCache;
use crate::store::{Added, Comic, Store};
use crate::{library, mokuro};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct Shelf {
    data: PathBuf,
    cache: PathBuf,
    /// Room for unpacked archives.
    limit: u64,
}

/// A Mokuro text and where it is, unless it is inside the comic.
pub type Text = Option<(Option<String>, mokuro::Volume)>;

impl Shelf {
    /// `data` is backed up by the user, `cache` may be emptied at any time.
    pub fn new(data: PathBuf, cache: PathBuf, limit: u64) -> Self {
        Self { data, cache, limit }
    }

    pub fn store(&self) -> Result<Store, String> {
        Store::open(&self.data.join("comics.sqlite"))
    }

    pub fn has_store(&self) -> bool {
        self.data.join("comics.sqlite").is_file()
    }

    /// Text read on this device before.
    pub fn texts(&self) -> Result<TextCache, String> {
        TextCache::open(&self.cache.join("ocr.sqlite"), 200 << 20)
    }

    fn unpacked(&self) -> PathBuf {
        self.cache.join("unpacked")
    }

    pub fn cover(&self, id: &str) -> PathBuf {
        self.cache.join("covers").join(format!("{id}.jpg"))
    }

    /// The last lists of a website, for [`crate::bilibili::Browse`].
    pub fn site_lists(&self) -> PathBuf {
        self.cache.join("site-lists")
    }

    /// Where a comic's file or text is. 夜读's own copies are saved relative to
    /// the data folder, which the user can move.
    pub fn path(&self, saved: &str) -> PathBuf {
        self.data.join(saved)
    }

    fn saved(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.data);
        let text = inside.unwrap_or(path).to_string_lossy().into_owned();
        if path.starts_with(&self.data) {
            text.replace('\\', "/")
        } else {
            text
        }
    }

    fn copies(&self) -> PathBuf {
        self.data.join("comics")
    }

    pub fn open(&self, input: Input, progress: Progress) -> Result<Book, String> {
        let book = Book::open(input, &self.unpacked(), progress)?;
        trim(&self.unpacked(), Some(book.id()), self.limit);
        Ok(book)
    }

    /// Reads a file's details, makes its cover and lists it.
    pub fn add(
        &self,
        input: Input,
        name: &str,
        location: &str,
        copied: bool,
        text: Text,
        progress: Progress,
    ) -> Result<(Comic, Added), String> {
        let mut book = self.open(input, progress)?;
        // Damaged text only means that OCR is needed.
        let text = text.or_else(|| Some((None, book.text_inside()?.ok()?)));
        let mut comic = library::describe(&mut book, name, text.as_ref().map(|(_, t)| t));
        comic.location = location.to_owned();
        comic.copied = copied;
        comic.text = text.and_then(|(at, _)| at);
        self.make_cover(&comic.id, &mut book);
        let mut store = self.store()?;
        let earlier = store.get(&comic.id)?;
        let added = store.add(&comic)?;
        let comic = store.get(&comic.id)?.unwrap_or(comic);
        // The copy a new location replaces has no owner now.
        if let Some(old) = earlier.filter(|e| e.copied && e.location != comic.location) {
            self.delete_copy(&old);
        }
        Ok((comic, added))
    }

    /// Makes the cover of a listed comic if there is none: the cache may have
    /// been emptied, or the list come from a backup. A comic whose first pages
    /// are damaged goes without. `true` when there is a new one.
    pub fn make_cover(&self, id: &str, book: &mut Book) -> bool {
        let cover = self.cover(id);
        !cover.is_file()
            && library::cover(book).is_ok_and(|jpeg| {
                write_file(&cover, |out| {
                    std::io::Write::write_all(out, &jpeg).map_err(|e| e.to_string())
                })
                .is_ok()
            })
    }

    /// Copies a file into 夜读's own folder and adds the copy, for files that
    /// cannot be opened again later.
    pub fn add_copy(
        &self,
        from: &mut dyn Read,
        name: &str,
        bytes: u64,
        progress: Progress,
    ) -> Result<(Comic, Added), String> {
        let waiting = self.copies().join(format!("new-{}", std::process::id()));
        let _ = fs::remove_file(&waiting);
        copy_file(from, &waiting, progress, bytes)?;
        let result = (|| {
            let id = self.open(Input::at(&waiting)?, progress)?.id().to_owned();
            let copy = self.copy_name(&id, name);
            fs::create_dir_all(copy.parent().unwrap_or(&copy)).map_err(|e| e.to_string())?;
            fs::rename(&waiting, &copy).map_err(|e| e.to_string())?;
            let location = self.saved(&copy);
            self.add(Input::at(&copy)?, name, &location, true, None, progress)
        })();
        let _ = fs::remove_file(&waiting);
        result
    }

    /// Only the extension of the user's name, and only one that is ours.
    fn copy_name(&self, id: &str, name: &str) -> PathBuf {
        let extension = crate::order::extension(&name.replace('\\', "/"));
        let known = crate::book::is_archive(name) || extension == "epub";
        let extension = if known { extension.as_str() } else { "cbz" };
        self.copies().join(id).join(format!("comic.{extension}"))
    }

    /// Makes a copy of a listed comic; a folder becomes a CBZ. The original
    /// is not touched.
    pub fn keep_copy(
        &self,
        id: &str,
        input: Input,
        name: &str,
        bytes: u64,
        progress: Progress,
    ) -> Result<Comic, String> {
        let store = self.store()?;
        let comic = store
            .get(id)?
            .ok_or("This comic is no longer in the list.")?;
        if comic.copied {
            return Ok(comic);
        }
        let (copy, name) = match input {
            Input::File(mut file) => {
                let copy = self.copy_name(id, name);
                copy_file(&mut file, &copy, progress, bytes)?;
                (copy, name)
            }
            folder => {
                let copy = self.copy_name(id, "comic.cbz");
                let mut book = self.open(folder, progress)?;
                write_file(&copy, |out| book.write_cbz(out))?;
                (copy, "comic.cbz")
            }
        };
        // Read it back before the original may go away.
        let same = self
            .open(Input::at(&copy)?, &mut |_, _| true)
            .is_ok_and(|b| b.len() as u32 == comic.pages);
        if !same {
            self.remove_copy(id);
            return Err(format!("The copy of {name} is not complete."));
        }
        store.set_location(id, &self.saved(&copy), true)?;
        // Mokuro's text goes with it.
        if let Some(text) = comic.text.as_deref().map(|t| self.path(t))
            && text.is_file()
        {
            let beside = copy.with_extension("mokuro");
            fs::copy(&text, &beside).map_err(|e| e.to_string())?;
            store.set_text(id, Some(&self.saved(&beside)), None)?;
        }
        store
            .get(id)?
            .ok_or_else(|| "This comic is no longer in the list.".into())
    }

    /// Gives a listed comic the file `input`, after the old one was moved.
    /// `Ok(false)` when it is another comic and `force` is off.
    pub fn find_again(
        &self,
        id: &str,
        input: Input,
        location: &str,
        force: bool,
        progress: Progress,
    ) -> Result<bool, String> {
        let store = self.store()?;
        let comic = store
            .get(id)?
            .ok_or("This comic is no longer in the list.")?;
        let mut book = self.open(input, progress)?;
        let text = book.text_inside().and_then(Result::ok);
        let found = library::describe(&mut book, location, text.as_ref());
        if !library::is_same(&comic, &found) {
            if !force {
                return Ok(false);
            }
            store.set_pages(id, found.pages)?;
            // What was made from the old file's pages.
            let _ = fs::remove_file(self.cover(id));
            if let Ok(texts) = self.texts() {
                texts.keep_sizes(id, &[]);
            }
        }
        store.set_location(id, location, false)?;
        self.make_cover(id, &mut book);
        Ok(true)
    }

    /// Adds a Mokuro text to a listed comic. Returns how many pages it fits.
    pub fn add_text(&self, id: &str, input: Input, text: &Path) -> Result<usize, String> {
        let volume = library::read_text(text)?;
        let book = self.open(input, &mut |_, _| true)?;
        let fits = volume.matched(&book.page_names());
        let fits = fits.iter().flatten().count();
        if fits == 0 {
            return Err("This text belongs to another comic.".into());
        }
        let uuid = Some(volume.volume_uuid.as_str()).filter(|u| !u.is_empty());
        self.store()?
            .set_text(id, Some(&text.to_string_lossy()), uuid)?;
        Ok(fits)
    }

    /// Takes a comic off the list, with its cover and 夜读's own copy. The
    /// user's file stays.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let store = self.store()?;
        let comic = store.get(id)?;
        store.remove(id)?;
        let _ = fs::remove_file(self.cover(id));
        if let Some(comic) = comic.filter(|c| c.copied) {
            self.delete_copy(&comic);
        }
        Ok(())
    }

    fn delete_copy(&self, comic: &Comic) {
        // The folder is named after the comic, or after the one it replaced.
        let id = self
            .path(&comic.location)
            .parent()
            .filter(|p| p.parent() == Some(&self.copies()))
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        if let Some(id) = id {
            self.remove_copy(&id);
        }
    }

    fn remove_copy(&self, id: &str) {
        if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            let _ = fs::remove_dir_all(self.copies().join(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::tests::zip;
    use crate::picture::tests::png;

    fn yes(_: u64, _: u64) -> bool {
        true
    }

    #[test]
    fn a_comic_is_added_copied_found_again_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("data"), dir.path().join("cache"), u64::MAX);
        assert!(!shelf.has_store());
        let pages: Vec<_> = ["001.png", "003.png"]
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, png(20 + i as u32, 30)))
            .collect();
        let file = dir.path().join("本 第2巻.cbz");
        fs::write(&file, zip(&pages)).unwrap();
        let text = dir.path().join("本 第2巻.mokuro");
        fs::write(&text, crate::mokuro::tests::FILE).unwrap();
        let at = file.to_string_lossy().into_owned();
        let input = || Input::at(&file).unwrap();

        let (comic, added) = shelf
            .add(input(), "本 第2巻.cbz", &at, false, None, &mut yes)
            .unwrap();
        assert_eq!((added, comic.text.clone()), (Added::New, None));
        assert!(shelf.cover(&comic.id).is_file());
        assert_eq!(shelf.add_text(&comic.id, input(), &text), Ok(2));

        // Its own copy outlives the original, with the text.
        let copied = shelf
            .keep_copy(&comic.id, input(), "本 第2巻.cbz", 0, &mut yes)
            .unwrap();
        assert_eq!(copied.location, format!("comics/{}/comic.cbz", comic.id));
        assert!(copied.copied && shelf.path(copied.text.as_ref().unwrap()).is_file());
        assert!(shelf.path(&copied.location).is_file() && file.is_file());

        // Added again from elsewhere: the copy is not needed any more.
        shelf
            .add(input(), "x.cbz", &at, false, None, &mut yes)
            .unwrap();
        assert!(!shelf.path(&copied.location).exists());
        let store = shelf.store().unwrap();
        assert_eq!(store.list().unwrap().len(), 1);

        // Another comic is not taken for it by accident.
        let other = dir.path().join("other.cbz");
        fs::write(&other, zip(&pages[..1])).unwrap();
        let find = |force| {
            let input = Input::at(&other).unwrap();
            shelf.find_again(&comic.id, input, "other", force, &mut yes)
        };
        assert_eq!(find(false), Ok(false));
        assert_eq!(find(true), Ok(true));
        assert_eq!(store.get(&comic.id).unwrap().unwrap().pages, 1);
        fs::remove_file(shelf.cover(&comic.id)).unwrap();
        let mut book = shelf.open(input(), &mut yes).unwrap();
        assert!(shelf.make_cover(&comic.id, &mut book));
        assert!(!shelf.make_cover(&comic.id, &mut book));

        // A file that is only lent.
        let mut lent = fs::File::open(&other).unwrap();
        let (lent, added) = shelf.add_copy(&mut lent, "o.zip", 0, &mut yes).unwrap();
        assert!(added == Added::New && lent.copied && lent.location.ends_with("comic.zip"));
        shelf.remove(&lent.id).unwrap();
        shelf.remove(&comic.id).unwrap();
        assert!(!shelf.path(&lent.location).exists() && other.is_file() && file.is_file());
        assert_eq!(
            fs::read_dir(dir.path().join("data/comics"))
                .unwrap()
                .count(),
            0
        );
        let mut bad = &b"nothing"[..];
        assert!(shelf.add_copy(&mut bad, "a.cbz", 7, &mut yes).is_err());
        assert_eq!(
            fs::read_dir(dir.path().join("data/comics"))
                .unwrap()
                .count(),
            0
        );
    }
}

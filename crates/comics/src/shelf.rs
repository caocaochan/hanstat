//! The user's comics on this device: the [`Store`], covers, copies 夜读 keeps,
//! and unpacked archives. The desktop app and Android differ only in how they
//! open a file.

use crate::book::{Book, Input, Progress, copy_file, trim, write_file};
use crate::covers::{Covers, Frame};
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

    fn own_cover(&self, id: &str) -> PathBuf {
        self.cache.join("covers").join(format!("{id}.jpg"))
    }

    /// The pictures the user chose, for books as well.
    pub fn covers(&self) -> Covers {
        Covers::new(&self.data)
    }

    /// The file with a comic's cover. Another choice is another file, so that
    /// nothing shows an old one. There is none for a title card.
    pub fn cover(&self, comic: &Comic) -> PathBuf {
        let named = |what: &str| self.own_cover(&format!("{}.{what}", comic.id));
        match &comic.cover {
            Some(mark) if mark.card => named("card"),
            Some(mark) => match mark.picture.as_deref() {
                // Until its picture arrives the comic keeps its own.
                Some(p) if self.covers().pictures().has(p) => {
                    let Frame { x, y, w, h } = mark.frame;
                    named(&match mark.whole {
                        true => format!("{}.whole", &p[..16]),
                        false => format!("{}.{x}-{y}-{w}-{h}", &p[..16]),
                    })
                }
                _ => self.own_cover(&comic.id),
            },
            None => self.own_cover(&comic.id),
        }
    }

    /// Whether [`Self::make_cover`] or [`Self::make_chosen_cover`] has
    /// something to do.
    pub fn needs_cover(&self, comic: &Comic) -> bool {
        !comic.cover.as_ref().is_some_and(|m| m.card) && !self.cover(comic).is_file()
    }

    /// Makes the cover the user chose, which needs no file of the comic.
    /// `false` when the comic's own is wanted.
    pub fn make_chosen_cover(&self, comic: &Comic) -> bool {
        let to = self.cover(comic);
        let made = comic
            .cover
            .as_ref()
            .filter(|_| to != self.own_cover(&comic.id) && !to.is_file())
            .and_then(|mark| self.covers().pictures().render(mark))
            .and_then(|image| crate::covers::jpeg(&image).ok());
        made.is_some_and(|jpeg| {
            self.remove_chosen_covers(&comic.id);
            save(&to, &jpeg)
        })
    }

    fn remove_chosen_covers(&self, id: &str) {
        let start = format!("{id}.");
        for file in fs::read_dir(self.cache.join("covers"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with(&start) && name[start.len()..].contains('.') {
                let _ = fs::remove_file(file.path());
            }
        }
    }

    /// Pictures that marks of comics name.
    pub fn used_pictures(&self) -> Result<std::collections::HashSet<String>, String> {
        if !self.has_store() {
            return Ok(Default::default());
        }
        let store = self.store()?;
        let comics = store.list()?.into_iter().chain(store.elsewhere()?);
        Ok(comics.filter_map(|c| c.cover?.picture).collect())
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
        self.make_cover(&comic, &mut book);
        let mut store = self.store()?;
        let earlier = store.get(&comic.id)?;
        let added = store.add(&comic)?;
        let comic = store.get(&comic.id)?.unwrap_or(comic);
        // It may have come with a choice made on another device.
        self.make_chosen_cover(&comic);
        // The copy a new location replaces has no owner now.
        if let Some(old) = earlier.filter(|e| e.copied && e.location != comic.location) {
            self.delete_copy(&old);
        }
        Ok((comic, added))
    }

    /// Makes the own cover of a listed comic if there is none: the cache may have
    /// been emptied, or the list come from a backup. A comic whose first pages
    /// are damaged goes without. `true` when there is a new one.
    pub fn make_cover(&self, comic: &Comic, book: &mut Book) -> bool {
        let cover = self.own_cover(&comic.id);
        !cover.is_file() && library::cover(book).is_ok_and(|jpeg| save(&cover, &jpeg))
    }

    /// The comic's own cover, whatever the user chose. It may not be there.
    pub fn first_page_cover(&self, comic: &Comic) -> PathBuf {
        self.own_cover(&comic.id)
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
            let _ = fs::remove_file(self.own_cover(id));
            if let Ok(texts) = self.texts() {
                texts.keep_sizes(id, &[]);
            }
        }
        store.set_location(id, location, false)?;
        self.make_cover(&comic, &mut book);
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
        let _ = fs::remove_file(self.own_cover(id));
        self.remove_chosen_covers(id);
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

fn save(to: &Path, bytes: &[u8]) -> bool {
    write_file(to, |out| {
        std::io::Write::write_all(out, bytes).map_err(|e| e.to_string())
    })
    .is_ok()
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
        assert!(shelf.cover(&comic).is_file());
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
        fs::remove_file(shelf.cover(&comic)).unwrap();
        let mut book = shelf.open(input(), &mut yes).unwrap();
        assert!(shelf.make_cover(&comic, &mut book));
        assert!(!shelf.make_cover(&comic, &mut book));

        // A chosen picture is a file of its own, and going back is instant.
        let own = shelf.cover(&comic);
        let pictures = shelf.covers().pictures();
        let page = crate::covers::read_picture(&png(40, 60)).unwrap();
        let mark = crate::covers::CoverMark {
            picture: Some(pictures.keep(&page).unwrap()),
            ..crate::covers::CoverMark::original(5)
        };
        store.set_cover(&comic.id, &mark).unwrap();
        let get = || store.get(&comic.id).unwrap().unwrap();
        let chosen = shelf.cover(&get());
        assert!(chosen != own && shelf.needs_cover(&get()));
        assert!(shelf.make_chosen_cover(&get()) && chosen.is_file());
        assert!(!shelf.make_chosen_cover(&get()) && own.is_file());
        assert_eq!(shelf.used_pictures().unwrap().len(), 1);
        // Its picture is not here yet.
        let missing = crate::covers::CoverMark {
            picture: Some("ab".repeat(32)),
            ..crate::covers::CoverMark::original(5)
        };
        store.set_cover(&comic.id, &missing).unwrap();
        assert_eq!(shelf.cover(&get()), own);
        let card = crate::covers::CoverMark::title_card(5);
        store.set_cover(&comic.id, &card).unwrap();
        assert!(!shelf.cover(&get()).is_file() && !shelf.needs_cover(&get()));
        store.set_cover(&comic.id, &mark).unwrap();
        assert!(shelf.make_chosen_cover(&get()) || chosen.is_file());

        // A file that is only lent.
        let mut lent = fs::File::open(&other).unwrap();
        let (lent, added) = shelf.add_copy(&mut lent, "o.zip", 0, &mut yes).unwrap();
        assert!(added == Added::New && lent.copied && lent.location.ends_with("comic.zip"));
        shelf.remove(&lent.id).unwrap();
        shelf.remove(&comic.id).unwrap();
        assert!(!own.is_file() && !chosen.is_file());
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

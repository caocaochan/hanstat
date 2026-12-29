//! Comic files on Android. Kotlin finds the documents and lends their file
//! descriptors; everything else is `hanstat_comics::shelf`, as on the desktop.

use crate::ReaderError;
use crate::bilibili::BiliGoing;
use crate::comic_view::ComicSize;
use crate::comics::{ComicReader, ComicRect, ComicText, direction, korean_spacing, lang};
use hanstat_comics::book::{Book, Folder, Input, Source};
use hanstat_comics::cards::{self, Sort};
use hanstat_comics::mokuro::Volume;
use hanstat_comics::pages::Size;
use hanstat_comics::reading::{TextCache, Wanted, page_text, picture_hash};
use hanstat_comics::shelf::Shelf;
use hanstat_comics::store::{Added, Comic, Mode};
use hanstat_comics::text::Rect;
use hanstat_comics::{card, home, library, mokuro, panels, picture};
use hanstat_ocr::{Engine, Page};
use hanstat_reading_core::series;
use hanstat_sync::backup;
use std::cell::OnceCell;
use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Room for unpacked archives.
const UNPACKED_LIMIT: u64 = 2 << 30;

fn failed(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicEntry {
    pub id: String,
    pub title: String,
    pub author: String,
    pub series: String,
    /// Entries with the same one are volumes of one series.
    pub series_key: String,
    /// `Volume 2`; empty when there is none.
    pub volume: String,
    /// `2`, to change it.
    pub number: String,
    /// `Page 41 of 188`, `Finished` or `Not started`.
    pub place: String,
    /// How much is read, 0 to 1.
    pub progress: f32,
    /// `zip`, `tar`, `7z`, `rar`, `epub` or `folder`.
    pub kind: String,
    pub language: Option<String>,
    pub right_to_left: bool,
    /// `single`, `spread` or `strip`.
    pub mode: String,
    pub shift: bool,
    pub pages: u32,
    /// A document address, or a path when `copied`.
    pub location: String,
    pub copied: bool,
    pub has_text: bool,
    pub opened: Option<i64>,
    pub finished: Option<i64>,
    pub page: u32,
    pub offset: f32,
    pub cover: String,
    /// The choice of a cover, if the user made one.
    pub chosen: Option<String>,
}

/// A comic or a series on the shelf. Numbers are places in the list.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicCard {
    pub key: String,
    pub title: String,
    pub note: String,
    pub progress: f32,
    /// The one to read now; its cover is the card's.
    pub next: u32,
    /// In reading order; several are volumes of a series.
    pub comics: Vec<u32>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicList {
    pub comics: Vec<ComicEntry>,
    pub cards: Vec<ComicCard>,
    /// What to go on reading, the last one first.
    pub going: Vec<u32>,
    pub languages: Vec<String>,
    /// Only on other devices: their file was not added here.
    pub elsewhere: Vec<ComicEntry>,
}

/// A comic Home offers to go on with: from a file, or from Bilibili.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicGoing {
    /// Milliseconds since 1970.
    pub read: i64,
    pub title: String,
    /// `File · Volume 2 · 40%` or `Bilibili · Ch. 12 · 60%`.
    pub note: String,
    pub progress: f32,
    pub file: Option<ComicEntry>,
    pub bilibili: Option<BiliGoing>,
}

/// Told how many bytes of how many are done; `false` cancels.
#[uniffi::export(with_foreign)]
pub trait ComicProgress: Send + Sync {
    fn report(&self, done: u64, total: u64) -> bool;
}

/// A folder's documents, opened when they are read.
#[uniffi::export(with_foreign)]
pub trait ComicDocuments: Send + Sync {
    /// A detached file descriptor, which Rust closes. Negative on failure.
    fn open(&self, index: u32) -> i32;
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicDocument {
    /// Relative to the folder, `/` between its parts.
    pub name: String,
    pub bytes: u64,
}

#[cfg(unix)]
fn file(fd: i32) -> std::io::Result<File> {
    use std::os::fd::FromRawFd;
    if fd < 0 {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    // SAFETY: `detachFd` gave its ownership to this call.
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(not(unix))]
fn file(_: i32) -> std::io::Result<File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn input(fd: i32) -> Result<Input, ReaderError> {
    let file = file(fd).map_err(|e| failed(format!("This comic cannot be opened: {e}")))?;
    Ok(Input::File(Box::new(file) as Box<dyn Source>))
}

fn folder(files: Vec<ComicDocument>, documents: Arc<dyn ComicDocuments>) -> Input {
    Input::Folder(Folder {
        files: files.into_iter().map(|f| (f.name, f.bytes)).collect(),
        open: Box::new(move |i| Ok(Box::new(file(documents.open(i as u32))?))),
    })
}

#[derive(uniffi::Object)]
pub struct ComicShelf(pub(crate) Arc<Shelf>);

impl ComicShelf {
    fn entry(&self, c: Comic) -> ComicEntry {
        let cover = self.0.cover(&c).to_string_lossy().into_owned();
        ComicEntry {
            volume: c.volume_name().unwrap_or_default(),
            number: match series::volume_label(&c.volume) {
                zero if zero == "0" => String::new(),
                number => number,
            },
            place: cards::place(&c),
            progress: cards::progress(&c),
            kind: c.kind,
            cover,
            chosen: c.cover.as_ref().and_then(|m| serde_json::to_string(m).ok()),
            id: c.id,
            title: c.title,
            author: c.author,
            series: c.series,
            series_key: c.series_key,
            language: c.lang,
            right_to_left: c.right_to_left,
            mode: c.mode.tag().to_owned(),
            shift: c.shift,
            pages: c.pages,
            location: if c.copied {
                self.0.path(&c.location).to_string_lossy().into_owned()
            } else {
                c.location
            },
            copied: c.copied,
            has_text: c.text.is_some(),
            opened: c.opened,
            finished: c.finished,
            page: c.page,
            offset: c.offset,
        }
    }

    fn added(&self, (comic, added): (Comic, Added)) -> ComicAdded {
        ComicAdded {
            comic: self.entry(comic),
            known: added != Added::New,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicAdded {
    pub comic: ComicEntry,
    /// It was in the list before.
    pub known: bool,
}

/// All calls block; make them off the main thread.
#[uniffi::export]
impl ComicShelf {
    #[uniffi::constructor]
    pub fn new(data: String, cache: String) -> Arc<Self> {
        Arc::new(Self(Arc::new(Shelf::new(
            data.into(),
            cache.into(),
            UNPACKED_LIMIT,
        ))))
    }

    /// Last read first.
    pub fn list(&self) -> Result<Vec<ComicEntry>, ReaderError> {
        if !self.0.has_store() {
            return Ok(Vec::new());
        }
        let comics = self.0.store().and_then(|s| s.list()).map_err(failed)?;
        Ok(comics.into_iter().map(|c| self.entry(c)).collect())
    }

    /// What Home offers to go on with, the last one first.
    pub fn going(&self, most: u32) -> Result<Vec<ComicGoing>, ReaderError> {
        if !self.0.has_store() {
            return Ok(Vec::new());
        }
        let store = self.0.store().map_err(failed)?;
        let going = home::going(&store, most as usize).map_err(failed)?;
        drop(store);
        let tell = |g: home::Going| {
            let (file, bilibili) = match g.from {
                home::From::File(c) => (Some(self.entry(*c)), None),
                home::From::Bilibili(of) => (None, Some((*of).into())),
            };
            ComicGoing {
                read: g.at,
                title: g.title,
                note: g.note,
                progress: g.progress,
                file,
                bilibili,
            }
        };
        Ok(going.into_iter().map(tell).collect())
    }

    /// The shelf as the user searches, filters and sorts it. `sort` is
    /// `recent`, `title` or `added`.
    pub fn view(
        &self,
        find: String,
        language: Option<String>,
        sort: String,
    ) -> Result<ComicList, ReaderError> {
        let (comics, elsewhere) = if self.0.has_store() {
            let store = self.0.store().map_err(failed)?;
            let list = || Ok::<_, String>((store.list()?, store.elsewhere()?));
            list().map_err(failed)?
        } else {
            Default::default()
        };
        let languages = cards::languages(&comics);
        // The last comic in it is gone.
        let language = language.filter(|l| languages.contains(l));
        let cards = cards::cards(&comics, &find, language.as_deref(), Sort::from_tag(&sort));
        let number = |i: usize| i as u32;
        Ok(ComicList {
            cards: cards
                .into_iter()
                .map(|c| ComicCard {
                    key: c.key,
                    title: c.title,
                    note: c.note,
                    progress: c.progress,
                    next: number(c.next),
                    comics: c.comics.into_iter().map(number).collect(),
                })
                .collect(),
            going: cards::continue_reading(&comics, 4)
                .into_iter()
                .map(number)
                .collect(),
            comics: comics.into_iter().map(|c| self.entry(c)).collect(),
            languages,
            elsewhere: elsewhere.into_iter().map(|c| self.entry(c)).collect(),
        })
    }

    pub fn get(&self, id: String) -> Result<Option<ComicEntry>, ReaderError> {
        let comic = self.0.store().and_then(|s| s.get(&id)).map_err(failed)?;
        Ok(comic.map(|c| self.entry(c)))
    }

    /// The volume or chapter to read after this one.
    pub fn after(&self, id: String) -> Result<Option<ComicEntry>, ReaderError> {
        let next = self.0.store().and_then(|s| match s.get(&id)? {
            Some(comic) => s.after(&comic),
            None => Ok(None),
        });
        Ok(next.map_err(failed)?.map(|c| self.entry(c)))
    }

    pub fn set_place(&self, id: String, page: u32, offset: f32) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.set_place(&id, page, offset).map_err(failed)
    }

    pub fn set_finished(&self, id: String, finished: bool) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.set_finished(&id, finished).map_err(failed)
    }

    pub fn set_unread(&self, id: String) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        store.set_unread(&id).map_err(failed)
    }

    /// What the user typed in the details. `number` is empty for no volume.
    pub fn set_details(
        &self,
        id: String,
        title: String,
        series: String,
        number: String,
        language: Option<String>,
        right_to_left: bool,
    ) -> Result<(), ReaderError> {
        let save = || {
            let store = self.0.store()?;
            let Some(mut comic) = store.get(&id)? else {
                return Ok(());
            };
            cards::rename(&mut comic, &title, &series, &number)?;
            comic.lang = language;
            comic.right_to_left = right_to_left;
            store.set_details(&comic)
        };
        save().map_err(failed)
    }

    /// Whether [`Self::make_cover`] would have something to do.
    pub fn has_cover(&self, id: String) -> Result<bool, ReaderError> {
        let comic = self.0.store().and_then(|s| s.get(&id)).map_err(failed)?;
        Ok(comic.is_none_or(|c| !self.0.needs_cover(&c)))
    }

    /// Makes a cover the cache has lost.
    pub fn make_cover(&self, id: String, fd: i32) -> Result<bool, ReaderError> {
        let mut book = self.0.open(input(fd)?, &mut |_, _| true).map_err(failed)?;
        let comic = self.0.store().and_then(|s| s.get(&id)).map_err(failed)?;
        Ok(comic.is_some_and(|c| self.0.make_cover(&c, &mut book)))
    }

    /// Copies a comic into the app's own storage.
    pub fn keep_copy(
        &self,
        id: String,
        fd: i32,
        name: String,
        bytes: u64,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<(), ReaderError> {
        let mut report = |done, total| progress.report(done, total);
        self.0
            .keep_copy(&id, input(fd)?, &name, bytes, &mut report)
            .map(|_| ())
            .map_err(failed)
    }

    pub fn keep_copy_of_folder(
        &self,
        id: String,
        files: Vec<ComicDocument>,
        documents: Arc<dyn ComicDocuments>,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<(), ReaderError> {
        let mut report = |done, total| progress.report(done, total);
        let input = folder(files, documents);
        self.0
            .keep_copy(&id, input, "", 0, &mut report)
            .map(|_| ())
            .map_err(failed)
    }

    /// Gives a comic another document, after the old one was moved. `false`
    /// when that is another comic and `force` is off.
    pub fn find_again(
        &self,
        id: String,
        fd: i32,
        location: String,
        force: bool,
    ) -> Result<bool, ReaderError> {
        self.0
            .find_again(&id, input(fd)?, &location, force, &mut |_, _| true)
            .map_err(failed)
    }

    pub fn find_folder_again(
        &self,
        id: String,
        files: Vec<ComicDocument>,
        documents: Arc<dyn ComicDocuments>,
        location: String,
        force: bool,
    ) -> Result<bool, ReaderError> {
        let input = folder(files, documents);
        self.0
            .find_again(&id, input, &location, force, &mut |_, _| true)
            .map_err(failed)
    }

    /// Saves how a comic is read: its language, direction, mode and shift.
    pub fn set_reading(&self, comic: ComicEntry) -> Result<(), ReaderError> {
        let save = || {
            let store = self.0.store()?;
            let Some(mut saved) = store.get(&comic.id)? else {
                return Ok(());
            };
            saved.lang = comic.language;
            saved.right_to_left = comic.right_to_left;
            saved.mode = Mode::from_tag(&comic.mode);
            saved.shift = comic.shift;
            store.set_details(&saved)
        };
        save().map_err(failed)
    }

    /// Whether an EPUB is a comic: nearly every page is one picture.
    pub fn holds_pictures(&self, fd: i32) -> bool {
        input(fd).is_ok_and(|i| self.0.open(i, &mut |_, _| true).is_ok())
    }

    /// Adds a document that can be opened again at `location`. `fd` must be
    /// seekable and is closed here.
    pub fn add(
        &self,
        fd: i32,
        name: String,
        location: String,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<ComicAdded, ReaderError> {
        let mut report = |done, total| progress.report(done, total);
        self.0
            .add(input(fd)?, &name, &location, false, None, &mut report)
            .map(|a| self.added(a))
            .map_err(failed)
    }

    /// Adds a copy of a document that is only lent, or cannot be read out of
    /// order.
    pub fn add_copy(
        &self,
        fd: i32,
        name: String,
        bytes: u64,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<ComicAdded, ReaderError> {
        let mut from = file(fd).map_err(|e| failed(format!("This comic cannot be opened: {e}")))?;
        let mut report = |done, total| progress.report(done, total);
        self.0
            .add_copy(&mut from, &name, bytes, &mut report)
            .map(|a| self.added(a))
            .map_err(failed)
    }

    pub fn add_folder(
        &self,
        files: Vec<ComicDocument>,
        documents: Arc<dyn ComicDocuments>,
        name: String,
        location: String,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<ComicAdded, ReaderError> {
        let mut report = |done, total| progress.report(done, total);
        let input = folder(files, documents);
        self.0
            .add(input, &name, &location, false, None, &mut report)
            .map(|a| self.added(a))
            .map_err(failed)
    }

    /// Adds Mokuro's text, a file in the app's own storage. Returns how many
    /// pages it fits.
    pub fn add_text(&self, id: String, fd: i32, text: String) -> Result<u32, ReaderError> {
        self.0
            .add_text(&id, input(fd)?, Path::new(&text))
            .map(|n| n as u32)
            .map_err(failed)
    }

    /// Takes a comic off the list. The user's own file stays.
    pub fn remove(&self, id: String) -> Result<(), ReaderError> {
        self.0.remove(&id).map_err(failed)
    }

    /// Opens a comic to read it. `fd` as in [`Self::add`].
    pub fn open(
        &self,
        id: String,
        fd: i32,
        progress: Arc<dyn ComicProgress>,
    ) -> Result<Arc<OpenComic>, ReaderError> {
        let mut report = |done, total| progress.report(done, total);
        let book = self.0.open(input(fd)?, &mut report).map_err(failed)?;
        Ok(OpenComic::new(id, book, &self.0))
    }

    pub fn open_folder(
        &self,
        id: String,
        files: Vec<ComicDocument>,
        documents: Arc<dyn ComicDocuments>,
    ) -> Result<Arc<OpenComic>, ReaderError> {
        let input = folder(files, documents);
        let book = self.0.open(input, &mut |_, _| true).map_err(failed)?;
        Ok(OpenComic::new(id, book, &self.0))
    }

    /// The list for a backup, without the files, and the bookmarks; `None`
    /// without either.
    pub fn backup(&self) -> Result<Option<String>, ReaderError> {
        let store = self.0.store().map_err(failed)?;
        if store.is_empty().map_err(failed)? {
            return Ok(None);
        }
        store.save().map(Some).map_err(failed)
    }

    /// What other devices are to know, without files.
    pub fn sync_out(&self) -> Result<Option<String>, ReaderError> {
        if !self.0.has_store() {
            return Ok(None);
        }
        let ours = self.0.store().and_then(|s| s.sync_out()).map_err(failed)?;
        Ok(ours.map(|v| v.to_string()))
    }

    /// Takes in what another device said. `true` when something is new.
    pub fn sync_in(&self, theirs: String) -> Result<bool, ReaderError> {
        let theirs = serde_json::from_str(&theirs).map_err(|e| failed(e.to_string()))?;
        let mut store = self.0.store().map_err(failed)?;
        store.sync_in(&theirs).map_err(failed)
    }

    pub fn restore(&self, saved: String, replace: bool) -> Result<(), ReaderError> {
        let mut store = self.0.store().map_err(failed)?;
        store.restore(&saved, replace).map_err(failed)
    }
}

/// The name of the list in a backup.
#[uniffi::export]
pub fn comic_backup_name() -> String {
    backup::COMICS.to_owned()
}

/// Whether a document's name says it is a comic. `.zip`, `.rar`, `.7z` and
/// `.tar` count as well.
#[uniffi::export]
pub fn is_comic_name(name: String) -> bool {
    hanstat_comics::book::is_archive(&name)
}

/// Mokuro's text and which of its pages each page of the comic is.
type Given = Option<(Volume, Vec<Option<usize>>)>;

/// A comic being read. Pictures, sizes and text may be asked for at the same
/// time from several threads.
#[derive(uniffi::Object)]
pub struct OpenComic {
    /// The comic's in the list. The file may be another one the user chose.
    id: String,
    book: Mutex<Book>,
    shelf: Arc<Shelf>,
    texts: Mutex<Option<TextCache>>,
    given: OnceLock<Given>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl OpenComic {
    fn new(id: String, mut book: Book, shelf: &Arc<Shelf>) -> Arc<Self> {
        if let Ok(Some(comic)) = shelf.store().and_then(|s| s.get(&id)) {
            shelf.make_cover(&comic, &mut book);
        }
        let texts = shelf.texts().ok();
        if let Some(texts) = &texts {
            texts.trim();
        }
        Arc::new(Self {
            id,
            book: Mutex::new(book),
            shelf: Arc::clone(shelf),
            texts: Mutex::new(texts),
            given: OnceLock::new(),
        })
    }

    fn kept_frames(&self, hash: &str) -> Option<Vec<Rect>> {
        locked(&self.texts).as_ref()?.frames(hash)
    }

    fn given(&self) -> &Given {
        self.given.get_or_init(|| {
            let id = self.id();
            let comic = self.shelf.store().and_then(|s| s.get(&id)).ok().flatten();
            let beside = comic
                .and_then(|c| c.text)
                .and_then(|t| library::read_text(&self.shelf.path(&t)).ok());
            // Parsing takes long: the first page needs the file meanwhile.
            let inside = || {
                let bytes = locked(&self.book).text_file()?.ok()?;
                mokuro::parse(&bytes).ok()
            };
            let volume = beside.or_else(inside)?;
            let pages = volume.matched(&locked(&self.book).page_names());
            Some((volume, pages))
        })
    }
}

/// Why a page has no text.
enum Untold {
    NoEngine,
    Failed(String),
}

#[uniffi::export]
impl OpenComic {
    pub fn id(&self) -> String {
        self.id.clone()
    }

    pub fn pages(&self) -> u32 {
        locked(&self.book).len() as u32
    }

    /// A page's picture file.
    pub fn page(&self, index: u32) -> Result<Vec<u8>, ReaderError> {
        locked(&self.book).page(index as usize).map_err(failed)
    }

    /// Width, height and RGBA pixels, for every format on every Android.
    pub fn pixels(&self, index: u32) -> Result<ComicPixels, ReaderError> {
        let bytes = self.page(index)?;
        let image = picture::decode(&bytes).map_err(failed)?;
        Ok(ComicPixels {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    }

    /// The sizes of all pages, as far as they were known before.
    pub fn sizes(&self) -> Vec<ComicSize> {
        let kept = locked(&self.texts).as_ref().map(|t| t.sizes(&self.id()));
        let mut kept = kept.unwrap_or_default();
        kept.resize(self.pages() as usize, None);
        kept.into_iter().map(ComicSize::from).collect()
    }

    /// Looks at the pages from `first` on that are not known yet, for about
    /// `millis`. Returns their sizes from `first` to where it stopped.
    pub fn measure(&self, first: u32, known: Vec<ComicSize>, millis: u32) -> Vec<ComicSize> {
        let start = std::time::Instant::now();
        let mut out = Vec::new();
        for (i, size) in known.into_iter().enumerate().skip(first as usize) {
            if start.elapsed().as_millis() >= u128::from(millis) && !out.is_empty() {
                break;
            }
            out.push(if Size::from(size).is_some() {
                size
            } else {
                let bytes = self.page(i as u32).ok();
                ComicSize::from(bytes.and_then(|b| picture::size(&b).ok()))
            });
        }
        out
    }

    pub fn keep_sizes(&self, sizes: Vec<ComicSize>) {
        if let Some(texts) = &*locked(&self.texts) {
            let sizes: Vec<Size> = sizes.into_iter().map(Size::from).collect();
            texts.keep_sizes(&self.id(), &sizes);
        }
    }

    /// Whether the text came with the comic, from Mokuro. Slow the first time.
    pub fn has_given_text(&self) -> bool {
        self.given().is_some()
    }

    /// A page's text: given, kept, or read with `reader`, about a second.
    /// `None` when it would have to be read and `reader` is not there.
    pub fn text(
        &self,
        index: u32,
        language: String,
        right_to_left: bool,
        reader: Option<Arc<ComicReader>>,
    ) -> Result<Option<Arc<ComicText>>, ReaderError> {
        let lang = lang(&language)?;
        let direction = direction(right_to_left);
        let bytes = self.page(index)?;
        let size = picture::size(&bytes).map_err(failed)?;
        let corrections = self.shelf.store();
        let corrections = corrections
            .and_then(|s| s.corrections(&self.id(), index))
            .unwrap_or_default();
        let given = self.given().as_ref();
        let given = given.and_then(|(volume, pages)| {
            let page = pages.get(index as usize).copied().flatten()?;
            Some((volume, page))
        });
        let decoded = OnceCell::new();
        let decode = || -> Result<Arc<Page>, Untold> {
            if let Some(page) = decoded.get() {
                return Ok(Arc::clone(page));
            }
            let image = picture::decode(&bytes).map_err(Untold::Failed)?;
            let page = Page::new(image.width(), image.height(), picture::rgb(&image));
            let page = Arc::new(page.map_err(Untold::Failed)?);
            Ok(Arc::clone(decoded.get_or_init(|| page)))
        };
        // One connection for each call: reading a page takes long.
        let texts = self.shelf.texts().ok();
        let found = page_text(
            texts.as_ref(),
            &Wanted {
                hash: &picture_hash(&bytes),
                size,
                engine: Engine::PpOcr.id(lang),
                lang,
                direction,
                given,
                korean_space: &*korean_spacing(lang),
                corrections: &corrections,
            },
            &mut || Ok(panels::panels(size.0, size.1, &decode()?.rgb, direction)),
            &mut || {
                let reader = reader.as_ref().ok_or(Untold::NoEngine)?;
                reader.lines(&*decode()?, lang).map_err(Untold::Failed)
            },
        );
        match found {
            Ok(bubbles) => Ok(Some(ComicText::new(bubbles))),
            Err(Untold::NoEngine) => Ok(None),
            Err(Untold::Failed(why)) => Err(failed(why)),
        }
    }

    /// The panel around a text on a page, for an Anki card: a JPEG.
    pub fn card_picture(&self, index: u32, text: ComicRect) -> Result<Vec<u8>, ReaderError> {
        let bytes = self.page(index)?;
        let kept = self.kept_frames(&picture_hash(&bytes));
        let image = picture::on_white(picture::decode(&bytes).map_err(failed)?);
        card::of_page(&image, kept.as_deref(), &text.into()).map_err(failed)
    }

    /// The panels of a page, in picture pixels: kept, or found in a moment.
    pub fn frames(&self, index: u32) -> Result<Vec<ComicRect>, ReaderError> {
        let bytes = self.page(index)?;
        let hash = picture_hash(&bytes);
        let kept = self.kept_frames(&hash);
        let found = match kept {
            Some(kept) => kept,
            None => {
                let image = picture::on_white(picture::decode(&bytes).map_err(failed)?);
                let found = panels::frames(image.width(), image.height(), image.as_raw());
                if let Some(texts) = &*locked(&self.texts) {
                    texts.keep_frames(&hash, &found);
                }
                found
            }
        };
        Ok(found.into_iter().map(ComicRect::from).collect())
    }

    /// Keeps the user's text for a bubble; `None` goes back to what was read.
    pub fn correct(
        &self,
        index: u32,
        bubble: String,
        text: Option<String>,
    ) -> Result<(), ReaderError> {
        let store = self.shelf.store().map_err(failed)?;
        store
            .correct(&self.id(), index, &bubble, text.as_deref())
            .map_err(failed)
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ComicPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

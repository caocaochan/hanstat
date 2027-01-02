//! Covers the user chose ([`hanstat_comics::covers`]) on Android. A
//! `CoverMark` crosses as JSON, as Kotlin sends it on in a sync.

use crate::comic_files::ComicShelf;
use crate::{ReaderBook, ReaderError};
use hanstat_comics::covers::{
    self, BookPicture, CoverMark, Covers, EpubExportEdits, ExportCover, Frame, RgbaImage, SMALL,
    View, Wanted,
};
use hanstat_reading_core::lang::Lang;
use hanstat_sync::lan;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

fn failed(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

fn parse(mark: &str) -> Result<CoverMark, ReaderError> {
    serde_json::from_str(mark).map_err(|e| failed(e.to_string()))
}

fn text(mark: &CoverMark) -> String {
    serde_json::to_string(mark).unwrap_or_default()
}

/// Pictures that the books and comics of the app with this data folder use.
pub(crate) fn used(files: &Path) -> Result<HashSet<String>, String> {
    let shelf = hanstat_comics::shelf::Shelf::new(files.into(), files.join("comics"), 0);
    let mut used = shelf.used_pictures()?;
    used.extend(
        Covers::new(files)
            .marks()
            .into_values()
            .filter_map(|m| m.picture),
    );
    Ok(used)
}

/// What a cover shows. `None` of the marks is the file's own.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CoverShows {
    pub card: bool,
    /// The name of the kept picture.
    pub picture: Option<String>,
    pub frame: CoverFrame,
    pub whole: bool,
}

/// A part of a picture in ten-thousandths of its sides.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct CoverFrame {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl From<Frame> for CoverFrame {
    fn from(Frame { x, y, w, h }: Frame) -> Self {
        Self { x, y, w, h }
    }
}

/// [`View`]
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct CoverView {
    pub zoom: f32,
    pub x: f32,
    pub y: f32,
}

impl From<View> for CoverView {
    fn from(View { zoom, x, y }: View) -> Self {
        Self { zoom, x, y }
    }
}

impl From<CoverView> for View {
    fn from(CoverView { zoom, x, y }: CoverView) -> Self {
        Self { zoom, x, y }
    }
}

#[uniffi::export]
pub fn cover_shows(mark: String) -> Option<CoverShows> {
    let mark = parse(&mark).ok()?;
    Some(CoverShows {
        card: mark.card,
        picture: mark.picture,
        frame: mark.frame.into(),
        whole: mark.whole,
    })
}

/// The choice of the title card, or of the file's own cover.
#[uniffi::export]
pub fn cover_plain(card: bool) -> String {
    text(&match card {
        true => CoverMark::title_card(0),
        false => CoverMark::original(0),
    })
}

/// Whether both show the same. `None` is the file's own cover.
#[uniffi::export]
pub fn cover_same(a: Option<String>, b: Option<String>) -> bool {
    let shown = |m: Option<String>| {
        let mark = m.and_then(|m| parse(&m).ok()).unwrap_or_default();
        CoverMark { at: 0, ..mark }
    };
    shown(a) == shown(b)
}

/// Pictures that covers other devices told of were cut from. `shelves` are
/// their `ShelfMeta`s, `comics` their lists of comics.
#[uniffi::export]
pub fn cover_pictures_of(shelves: Vec<String>, comics: Vec<String>) -> Vec<String> {
    let shelves: Vec<lan::ShelfMeta> = shelves
        .iter()
        .filter_map(|s| serde_json::from_str(s).ok())
        .collect();
    let mut names = lan::cover_pictures(&shelves, None);
    for list in &comics {
        let list = serde_json::from_str(list).ok();
        names.extend(lan::cover_pictures([], list.as_ref()));
    }
    names.into_iter().collect()
}

/// The names of pictures that books and comics here use.
#[uniffi::export]
pub fn cover_pictures_here(files: String) -> Vec<String> {
    used(Path::new(&files))
        .unwrap_or_default()
        .into_iter()
        .collect()
}

/// An image search for the cover of a book.
#[uniffi::export]
pub fn cover_search_page(title: String, author: String, language: Option<String>) -> String {
    let lang = language.as_deref().and_then(Lang::from_code);
    covers::search_page(&title, &author, lang.unwrap_or_default())
}

/// A book whose cover file must be made anew.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CoverDue {
    pub id: String,
    /// When it was chosen; 0 for the book's own cover.
    pub at: u64,
    /// The drawn cover, which has no file.
    pub card: bool,
    /// The choice of a picture.
    pub mark: Option<String>,
}

/// The covers chosen for books. All calls block.
#[derive(uniffi::Object)]
pub struct BookCovers {
    covers: Covers,
    files: std::path::PathBuf,
}

impl BookCovers {
    pub(crate) fn chosen(&self, id: &str) -> Option<Option<Vec<u8>>> {
        self.covers.chosen(id)
    }
}

#[uniffi::export]
impl BookCovers {
    /// `files` is the app's data folder.
    #[uniffi::constructor]
    pub fn new(files: String) -> Arc<Self> {
        let files = std::path::PathBuf::from(files);
        let covers = Covers::new(&files);
        Arc::new(Self { covers, files })
    }

    pub fn marks(&self) -> HashMap<String, String> {
        let marks = self.covers.marks().into_iter();
        marks
            .filter(|(_, m)| m.at > 0)
            .map(|(id, m)| (id, text(&m)))
            .collect()
    }

    pub fn mark(&self, id: String) -> Option<String> {
        self.covers.mark(&id).filter(|m| m.at > 0).map(|m| text(&m))
    }

    /// The user's choice, which counts from now on.
    pub fn choose(&self, id: String, mark: String, now: u64) -> Result<(), ReaderError> {
        let mark = CoverMark {
            at: now,
            ..parse(&mark)?
        };
        self.covers.choose(&id, mark).map(drop).map_err(failed)
    }

    /// Takes in the choice of another device. `true` when it is newer.
    pub fn merge(&self, id: String, mark: String) -> Result<bool, ReaderError> {
        self.covers.merge(&id, &parse(&mark)?).map_err(failed)
    }

    /// Forgets all choices, before a backup takes their place.
    pub fn clear(&self) -> Result<(), ReaderError> {
        self.covers.replace(Default::default()).map_err(failed)
    }

    /// The book's file was replaced.
    pub fn rekey(&self, old: String, new: String) -> Result<(), ReaderError> {
        self.covers.rekey(&old, &new).map_err(failed)
    }

    pub fn forget(&self, id: String) -> Result<(), ReaderError> {
        self.covers.forget(&id).map_err(failed)
    }

    pub fn due(&self) -> Vec<CoverDue> {
        let due = self.covers.due().into_iter();
        due.map(|(id, wanted)| CoverDue {
            at: match &wanted {
                Wanted::Own => 0,
                Wanted::Card => self.covers.mark(&id).map_or(0, |m| m.at),
                Wanted::Picture(m) => m.at,
            },
            card: wanted == Wanted::Card,
            mark: match &wanted {
                Wanted::Picture(m) => Some(text(m)),
                _ => None,
            },
            id,
        })
        .collect()
    }

    /// Writes the cover of a chosen picture to `path`.
    pub fn make(&self, due: CoverDue, path: String) -> Result<(), ReaderError> {
        let mark = parse(due.mark.as_deref().unwrap_or_default())?;
        let image = self.covers.pictures().render(&mark);
        let image = image.ok_or_else(|| failed("The picture of the cover is not here.".into()))?;
        let bytes = covers::jpeg(&image).map_err(failed)?;
        std::fs::write(path, bytes).map_err(|e| failed(e.to_string()))
    }

    /// The app shows what was due.
    pub fn made(&self, due: CoverDue) -> Result<(), ReaderError> {
        let wanted = match &due.mark {
            Some(mark) => Wanted::Picture(parse(mark)?),
            None if due.card => Wanted::Card,
            None => Wanted::Own,
        };
        self.covers.made(&due.id, &wanted).map_err(failed)
    }

    /// Deletes pictures that no book and no comic uses.
    pub fn clean(&self) {
        if let Ok(used) = used(&self.files) {
            self.covers.pictures().clean(&used);
        }
    }

    /// What cover an exported EPUB should get: `"own"`, `"card"`, or `"picture"`.
    pub fn export_cover_kind(&self, id: String) -> String {
        match self.covers.wanted(&id) {
            Wanted::Own => "own".to_owned(),
            Wanted::Card => "card".to_owned(),
            Wanted::Picture(_) => "picture".to_owned(),
        }
    }

    /// Export an EPUB copy from `src` to `dest`, embedding the user's chosen cover
    /// (using `card_jpeg` when the book's cover is the Title Card) and any edited
    /// title, author, or series metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn export_epub(
        &self,
        id: String,
        src: String,
        dest: String,
        card_jpeg: Option<Vec<u8>>,
        title: Option<String>,
        author: Option<String>,
        series_set: bool,
        series_name: Option<String>,
        series_index_tenths: Option<u32>,
    ) -> Result<(), ReaderError> {
        let cover_jpeg = match self.covers.export_cover(&id) {
            ExportCover::Own => None,
            ExportCover::Picture(bytes) => Some(bytes),
            ExportCover::Card => card_jpeg,
        };
        let series = series_set.then(|| {
            series_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|name| (name.to_owned(), series_index_tenths.filter(|&v| v > 0)))
        });
        let edits = EpubExportEdits {
            cover_jpeg,
            title,
            author,
            series,
        };
        covers::export_epub(Path::new(&src), Path::new(&dest), &edits).map_err(failed)
    }
}

/// A picture that can become a cover.
#[derive(uniffi::Object)]
pub struct CoverPicture(RgbaImage);

#[uniffi::export]
impl CoverPicture {
    #[uniffi::constructor]
    pub fn read(bytes: Vec<u8>) -> Result<Arc<Self>, ReaderError> {
        let image = covers::read_picture(&bytes).map_err(failed)?;
        Ok(Arc::new(Self(image)))
    }

    /// One that was kept, by its name.
    #[uniffi::constructor]
    pub fn kept(files: String, name: String) -> Result<Arc<Self>, ReaderError> {
        let pictures = Covers::new(Path::new(&files)).pictures();
        Ok(Arc::new(Self(pictures.read(&name).map_err(failed)?)))
    }

    pub fn width(&self) -> u32 {
        self.0.width()
    }

    pub fn height(&self) -> u32 {
        self.0.height()
    }

    /// The colour around the whole picture, as `0xRRGGBB`.
    pub fn edge(&self) -> u32 {
        let [r, g, b] = covers::edge(&self.0);
        u32::from_be_bytes([0, r, g, b])
    }

    /// As a file that Android reads.
    pub fn jpeg(&self) -> Result<Vec<u8>, ReaderError> {
        covers::jpeg(&self.0).map_err(failed)
    }

    /// Whether there is nothing to choose: it has the shape of a cover.
    pub fn fits(&self) -> bool {
        covers::is_cover_shaped(self.0.width(), self.0.height())
    }

    /// Where it starts.
    pub fn start(&self, right_to_left: bool) -> CoverView {
        View::start(self.0.width(), self.0.height(), right_to_left).into()
    }

    pub fn view(&self, frame: CoverFrame) -> CoverView {
        let CoverFrame { x, y, w, h } = frame;
        View::of(Frame { x, y, w, h }, self.0.width(), self.0.height()).into()
    }

    /// Kept inside the picture.
    pub fn within(&self, view: CoverView) -> CoverView {
        View::from(view)
            .within(self.0.width(), self.0.height())
            .into()
    }

    /// The part that is shown.
    pub fn frame(&self, view: CoverView) -> CoverFrame {
        View::from(view)
            .frame(self.0.width(), self.0.height())
            .into()
    }

    pub fn is_blurry(&self, view: CoverView, whole: bool) -> bool {
        let (_, h) = self.0.dimensions();
        let shown = match whole {
            true => h,
            false => (f32::from(self.frame(view).h) / 1e4 * h as f32) as u32,
        };
        shown < SMALL
    }

    /// The choice of this picture. It is kept, unless it has a name already.
    pub fn choice(
        &self,
        files: String,
        name: Option<String>,
        view: CoverView,
        whole: bool,
    ) -> Result<String, ReaderError> {
        let name = match name {
            Some(name) => name,
            None => {
                let pictures = Covers::new(Path::new(&files)).pictures();
                pictures.keep(&self.0).map_err(failed)?
            }
        };
        Ok(text(&CoverMark {
            at: 0,
            picture: Some(name),
            card: false,
            frame: View::from(view).frame(self.0.width(), self.0.height()),
            whole,
        }))
    }
}

/// The pictures inside a book.
#[derive(uniffi::Object)]
pub struct BookPictures {
    book: Arc<ReaderBook>,
    found: Vec<BookPicture>,
}

#[uniffi::export]
impl BookPictures {
    #[uniffi::constructor]
    pub fn new(book: Arc<ReaderBook>) -> Arc<Self> {
        let found = covers::pictures(book.epub_ref(), &mut || true);
        Arc::new(Self { book, found })
    }

    /// The chapter each one is in.
    pub fn chapters(&self) -> Vec<u32> {
        self.found.iter().map(|p| p.spine).collect()
    }

    pub fn right_to_left(&self) -> bool {
        covers::is_right_to_left(self.book.epub_ref())
    }

    pub fn bytes(&self, index: u32) -> Option<Vec<u8>> {
        let picture = self.found.get(index as usize)?;
        self.book.epub_ref().read(&picture.name)
    }
}

/// A picture made small enough for a place `width` wide and half as high
/// again, as a JPEG file.
#[uniffi::export]
pub fn cover_thumb(bytes: Vec<u8>, width: u32) -> Option<Vec<u8>> {
    covers::thumb(&bytes, width).ok()
}

#[uniffi::export]
impl ComicShelf {
    /// The first page's cover, whatever the user chose. It may not be there.
    pub fn first_page_cover(&self, id: String) -> Result<Option<String>, ReaderError> {
        let comic = self.0.store().and_then(|s| s.get(&id)).map_err(failed)?;
        Ok(comic.map(|c| self.0.first_page_cover(&c).to_string_lossy().into_owned()))
    }

    /// Makes the cover the user chose, which needs no file of the comic.
    pub fn make_chosen_cover(&self, id: String) -> Result<bool, ReaderError> {
        let comic = self.0.store().and_then(|s| s.get(&id)).map_err(failed)?;
        Ok(comic.is_some_and(|c| self.0.make_chosen_cover(&c)))
    }

    /// The user's choice of a comic's author and cover.
    pub fn set_looks(
        &self,
        id: String,
        author: String,
        cover: Option<String>,
        now: u64,
    ) -> Result<(), ReaderError> {
        let store = self.0.store().map_err(failed)?;
        let Some(comic) = store.get(&id).map_err(failed)? else {
            return Ok(());
        };
        if comic.author != author.trim() {
            store.set_author(&id, &author).map_err(failed)?;
        }
        if let Some(cover) = cover {
            let mark = CoverMark {
                at: now,
                ..parse(&cover)?
            };
            store.set_cover(&id, &mark).map_err(failed)?;
        }
        Ok(())
    }
}

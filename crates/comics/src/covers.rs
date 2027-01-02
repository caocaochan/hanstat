//! Covers the user chose, for books and comics (docs/book-covers-plan.md).
//!
//! The picture is kept whole, and a [`CoverMark`] says which part of it is
//! shown, so a cover can be cut anew without losing anything. The small files
//! the apps draw are made from both. A comic's mark is in its [`Store`] entry,
//! a book's in [`Covers`].
//!
//! [`Store`]: crate::store::Store

use crate::book::write_file;
use crate::picture;
use hanstat_reading_core::cover::is_picture;
pub use hanstat_reading_core::cover::{CoverMark, Frame};
use hanstat_reading_core::epub::{Epub, dir_of, resolve, xml_opts};
use hanstat_reading_core::lang::Lang;
use image::Rgba;
pub use image::RgbaImage;
use image::imageops::{self, FilterType};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// A made cover, two wide and three high.
pub const MADE: (u32, u32) = (480, 720);
/// Maximum size of a cover rendered for EPUB export (2:3, matching `KEPT_SIDE`).
pub const EXPORT_COVER_MAX: (u32, u32) = (1066, 1600);
/// The longer side of a kept picture.
const KEPT_SIDE: u32 = 1600;
/// Below this height a cover looks blurry on Home.
pub const SMALL: u32 = 300;
pub const MAX_ZOOM: f32 = 4.0;
/// What another device or a backup may send as one picture.
pub const MAX_KEPT_BYTES: u64 = 8 << 20;

/// Width by height of a cover.
const SHAPE: f32 = 2.0 / 3.0;

/// How the user looks at a picture: `zoom` 1 shows as much of it as fits the
/// shape of a cover, `x` and `y` are the middle, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f32,
    pub x: f32,
    pub y: f32,
}

/// The part of a picture shown at zoom 1.
fn largest(width: u32, height: u32) -> (f32, f32) {
    let shape = width.max(1) as f32 / height.max(1) as f32;
    if shape > SHAPE {
        (SHAPE / shape, 1.0)
    } else {
        (1.0, shape / SHAPE)
    }
}

impl View {
    /// Where a picture starts: on the front of an unfolded jacket or a double
    /// page, at the top of a strip, else in the middle.
    pub fn start(width: u32, height: u32, right_to_left: bool) -> Self {
        let x = match width as f32 > height as f32 * 1.1 {
            true if right_to_left => 0.0,
            true => 1.0,
            false => 0.5,
        };
        let y = if height > width.saturating_mul(3) {
            0.0
        } else {
            0.5
        };
        Self { zoom: 1.0, x, y }.within(width, height)
    }

    /// Kept inside the picture.
    pub fn within(self, width: u32, height: u32) -> Self {
        let zoom = self.zoom.clamp(1.0, MAX_ZOOM);
        let (w, h) = largest(width, height);
        let inside = |at: f32, part: f32| {
            let half = part / zoom / 2.0;
            at.clamp(half, (1.0 - half).max(half))
        };
        Self {
            zoom,
            x: inside(self.x, w),
            y: inside(self.y, h),
        }
    }

    pub fn frame(self, width: u32, height: u32) -> Frame {
        let v = self.within(width, height);
        let (w, h) = largest(width, height);
        let side = |at: f32, part: f32| {
            let size = ((part / v.zoom * 1e4).round() as u16).clamp(1, Frame::ONE);
            let from = ((at * 1e4) - f32::from(size) / 2.0).round().max(0.0) as u16;
            (from.min(Frame::ONE - size), size)
        };
        let ((x, w), (y, h)) = (side(v.x, w), side(v.y, h));
        Frame { x, y, w, h }
    }

    pub fn of(frame: Frame, width: u32, height: u32) -> Self {
        let (w, _) = largest(width, height);
        let middle = |at: u16, size: u16| (f32::from(at) + f32::from(size) / 2.0) / 1e4;
        Self {
            zoom: w * 1e4 / f32::from(frame.w.max(1)),
            x: middle(frame.x, frame.w),
            y: middle(frame.y, frame.h),
        }
        .within(width, height)
    }
}

/// Whether a picture has the shape of a cover already, so that showing all of
/// it makes no difference.
pub fn is_cover_shaped(width: u32, height: u32) -> bool {
    let (w, h) = largest(width, height);
    w.min(h) > 0.95
}

/// The colour around a picture that is shown whole.
pub fn edge(image: &RgbaImage) -> [u8; 3] {
    let (w, h) = image.dimensions();
    let sides = w as f32 / h.max(1) as f32 <= SHAPE;
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for i in 0..if sides { h } else { w } {
        let ends = if sides {
            [(0, i), (w - 1, i)]
        } else {
            [(i, 0), (i, h - 1)]
        };
        for (x, y) in ends {
            for (s, c) in sum.iter_mut().zip(image.get_pixel(x, y).0) {
                *s += u64::from(c);
            }
            count += 1;
        }
    }
    sum.map(|s| (s / count.max(1)) as u8)
}

/// The cover a mark describes, at most [`MADE`] large and never enlarged. Not
/// `sharp` is quicker, for a cover that is being moved.
pub fn render(image: &RgbaImage, frame: Frame, whole: bool, sharp: bool) -> RgbaImage {
    render_sized(image, frame, whole, MADE, sharp)
}

/// The cover a mark describes, at most `max` large and never enlarged.
pub fn render_sized(
    image: &RgbaImage,
    frame: Frame,
    whole: bool,
    max: (u32, u32),
    sharp: bool,
) -> RgbaImage {
    let filter = if sharp {
        FilterType::Lanczos3
    } else {
        FilterType::Triangle
    };
    let scaled = |image: &RgbaImage, w, h| scaled(image, w, h, filter);
    let (w, h) = (image.width().max(1), image.height().max(1));
    if whole {
        let shape = w as f32 / h as f32;
        let (cw, ch) = if shape > SHAPE {
            (w as f32, w as f32 / SHAPE)
        } else {
            (h as f32 * SHAPE, h as f32)
        };
        let scale = (max.0 as f32 / cw).min(1.0);
        let side = |n: f32| ((n * scale).round() as u32).max(1);
        let small = scaled(image, side(w as f32), side(h as f32));
        let [r, g, b] = edge(image);
        let mut out = RgbaImage::from_pixel(side(cw), side(ch), Rgba([r, g, b, 255]));
        let middle = |all: u32, part: u32| i64::from(all.saturating_sub(part) / 2);
        let at = (
            middle(out.width(), small.width()),
            middle(out.height(), small.height()),
        );
        imageops::replace(&mut out, &small, at.0, at.1);
        return out;
    }
    let part = |at: u16, side: u32| (f32::from(at) / 1e4 * side as f32).round() as u32;
    let (x, y) = (part(frame.x, w).min(w - 1), part(frame.y, h).min(h - 1));
    let cw = part(frame.w, w).clamp(1, w - x);
    let ch = part(frame.h, h).clamp(1, h - y);
    let cut = imageops::crop_imm(image, x, y, cw, ch).to_image();
    let width = cw.min(max.0);
    let height = ((width as f32 * ch as f32 / cw as f32).round() as u32).clamp(1, max.1);
    scaled(&cut, width, height)
}

fn scaled(image: &RgbaImage, width: u32, height: u32, filter: FilterType) -> RgbaImage {
    if (width, height) == image.dimensions() {
        return image.clone();
    }
    imageops::resize(image, width, height, filter)
}

pub fn jpeg(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let rgb = picture::rgb(image);
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode(
            &rgb,
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A picture the user picked, on white and no larger than is kept.
pub fn read_picture(bytes: &[u8]) -> Result<RgbaImage, String> {
    let image = picture::on_white(picture::decode(bytes)?);
    let (w, h) = image.dimensions();
    let scale = KEPT_SIDE as f32 / w.max(h) as f32;
    // A strip must stay wide enough for its top to be a cover.
    let scale = scale.max(MADE.0 as f32 / w as f32);
    if scale >= 1.0 {
        return Ok(image);
    }
    let side = |n: u32| ((n as f32 * scale).round() as u32).max(1);
    Ok(scaled(&image, side(w), side(h), FilterType::Lanczos3))
}

/// The kept pictures, shared by books and comics.
#[derive(Clone, Debug)]
pub struct Pictures(PathBuf);

impl Pictures {
    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.jpg"))
    }

    pub fn has(&self, name: &str) -> bool {
        is_picture(name) && self.path(name).is_file()
    }

    /// Keeps a picture and returns its name.
    pub fn keep(&self, image: &RgbaImage) -> Result<String, String> {
        let bytes = jpeg(image)?;
        let name = name_of(&bytes);
        self.put(&name, &bytes)?;
        Ok(name)
    }

    /// Takes in a picture of another device or a backup.
    pub fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !is_picture(name) || name_of(bytes) != name {
            return Err("A cover picture did not arrive whole.".into());
        }
        let to = self.path(name);
        if to.is_file() {
            return Ok(());
        }
        write_file(&to, |out| {
            std::io::Write::write_all(out, bytes).map_err(|e| e.to_string())
        })
    }

    pub fn read(&self, name: &str) -> Result<RgbaImage, String> {
        let bytes = std::fs::read(self.path(name)).map_err(|e| e.to_string())?;
        picture::decode(&bytes)
    }

    pub fn names(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut names: Vec<String> = files
            .filter_map(|f| {
                f.file_name()
                    .to_str()?
                    .strip_suffix(".jpg")
                    .map(str::to_owned)
            })
            .filter(|n| is_picture(n))
            .collect();
        names.sort();
        names
    }

    /// The cover `mark` describes; `None` while its picture is not here.
    pub fn render(&self, mark: &CoverMark) -> Option<RgbaImage> {
        let name = mark.picture.as_deref().filter(|n| self.has(n))?;
        let image = self.read(name).ok()?;
        Some(render(&image, mark.frame, mark.whole, true))
    }

    /// The cover `mark` describes at full kept resolution (up to [`EXPORT_COVER_MAX`]),
    /// for embedding in an exported EPUB.
    pub fn render_export(&self, mark: &CoverMark) -> Option<RgbaImage> {
        let name = mark.picture.as_deref().filter(|n| self.has(n))?;
        let image = self.read(name).ok()?;
        Some(render_sized(
            &image,
            mark.frame,
            mark.whole,
            EXPORT_COVER_MAX,
            true,
        ))
    }

    /// Deletes pictures nothing uses. New ones stay for a day: their mark may
    /// still be on its way, and a change can be undone.
    pub fn clean(&self, used: &HashSet<String>) {
        const NEW: Duration = Duration::from_secs(24 * 3600);
        for name in self.names() {
            let path = self.path(&name);
            let age = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok());
            if !used.contains(&name) && age.is_some_and(|a| a > NEW) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn name_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A picture that fits a place `width` wide and half as high again, as JPEG.
pub fn thumb(bytes: &[u8], width: u32) -> Result<Vec<u8>, String> {
    let image = picture::on_white(picture::decode(bytes)?);
    let (w, h) = (
        u64::from(image.width().max(1)),
        u64::from(image.height().max(1)),
    );
    let width = u64::from(width);
    let wide = width.min(width * 3 * w / (2 * h)).clamp(1, w);
    let high = (h * wide / w).max(1);
    let small = imageops::resize(&image, wide as u32, high as u32, FilterType::Triangle);
    jpeg(&small)
}

/// The marks of books, and the pictures of all.
#[derive(Clone, Debug)]
pub struct Covers {
    dir: PathBuf,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    mark: CoverMark,
    /// What the files the app draws were made from; `None` for the file's own
    /// cover. Only about this device.
    #[serde(skip_serializing_if = "Option::is_none")]
    made: Option<CoverMark>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Marks {
    books: BTreeMap<String, Saved>,
}

/// What a book's made cover files should show.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Own,
    Card,
    Picture(CoverMark),
}

/// Cover to embed when exporting an EPUB copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportCover {
    /// Keep the EPUB's own cover untouched.
    Own,
    /// Embed the app's rendered Title Card as the EPUB cover.
    Card,
    /// Embed this high-resolution JPEG of the user's chosen cover picture.
    Picture(Vec<u8>),
}

pub use crate::epub_export::{EpubExportEdits, export_epub, export_epub_to_writer};

/// Reading, changing and writing the marks is one step.
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

impl Covers {
    /// `data` is the app's data folder.
    pub fn new(data: &Path) -> Self {
        Self {
            dir: data.join("covers"),
        }
    }

    pub fn pictures(&self) -> Pictures {
        Pictures(self.dir.join("custom"))
    }

    fn file(&self) -> PathBuf {
        self.dir.join("marks.json")
    }

    fn load(&self) -> Marks {
        let Ok(bytes) = std::fs::read(self.file()) else {
            return Marks::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            let _ = std::fs::rename(self.file(), self.dir.join("marks.json.unreadable"));
            Marks::default()
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut Marks) -> (T, bool)) -> Result<T, String> {
        let _guard = lock();
        let mut marks = self.load();
        let (result, changed) = change(&mut marks);
        if changed {
            let bytes = serde_json::to_vec(&marks).map_err(|e| e.to_string())?;
            write_file(&self.file(), |out| {
                std::io::Write::write_all(out, &bytes).map_err(|e| e.to_string())
            })?;
        }
        Ok(result)
    }

    pub fn marks(&self) -> BTreeMap<String, CoverMark> {
        let _guard = lock();
        let marks = self.load().books.into_iter();
        marks.map(|(id, s)| (id, s.mark)).collect()
    }

    pub fn mark(&self, id: &str) -> Option<CoverMark> {
        let _guard = lock();
        self.load().books.remove(id).map(|s| s.mark)
    }

    /// The user's choice. It counts from now on, whatever the clocks of other
    /// devices said before.
    pub fn choose(&self, id: &str, mut mark: CoverMark) -> Result<CoverMark, String> {
        self.change(|m| {
            let saved = m.books.entry(id.to_owned()).or_default();
            mark.at = mark.at.max(saved.mark.at + 1);
            saved.mark = mark.clone();
            (mark, true)
        })
    }

    /// Takes in the choice of another device. `true` when it is newer.
    pub fn merge(&self, id: &str, mark: &CoverMark) -> Result<bool, String> {
        self.change(|m| {
            let mine = m.books.get(id).map(|s| &s.mark);
            if !CoverMark::newer(mine.filter(|m| m.at > 0), mark) {
                return (false, false);
            }
            m.books.entry(id.to_owned()).or_default().mark = mark.clone();
            (true, true)
        })
    }

    /// Replaces all marks, for a backup.
    pub fn replace(&self, marks: BTreeMap<String, CoverMark>) -> Result<(), String> {
        self.change(|m| {
            for saved in m.books.values_mut() {
                saved.mark = CoverMark::default();
            }
            for (id, mark) in marks.into_iter().filter(|(_, mark)| mark.is_valid()) {
                m.books.entry(id).or_default().mark = mark;
            }
            m.books.retain(|_, s| s.mark.at > 0 || s.made.is_some());
            ((), true)
        })
    }

    /// The book's file was replaced, and `new` is its id now. What was made
    /// from a chosen cover must be made again.
    pub fn rekey(&self, old: &str, new: &str) -> Result<(), String> {
        self.change(|m| {
            let Some(saved) = m.books.remove(old) else {
                return ((), false);
            };
            let there = m.books.entry(new.to_owned()).or_default();
            // Files that must go back to the book's own cover are still due.
            there.made = saved.made.filter(|_| saved.mark.is_original());
            if saved.mark > there.mark {
                there.mark = saved.mark;
            }
            ((), true)
        })
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        self.change(|m| {
            let gone = m.books.remove(id).is_some();
            ((), gone)
        })
    }

    fn wanted_by(&self, mark: Option<&CoverMark>) -> Wanted {
        match mark {
            Some(m) if m.card => Wanted::Card,
            // Until its picture arrives the book keeps its own.
            Some(m) if m.picture.as_deref().is_some_and(|p| self.pictures().has(p)) => {
                Wanted::Picture(m.clone())
            }
            _ => Wanted::Own,
        }
    }

    pub fn wanted(&self, id: &str) -> Wanted {
        self.wanted_by(self.mark(id).as_ref())
    }

    /// Books whose made files show something else than they should.
    pub fn due(&self) -> Vec<(String, Wanted)> {
        let marks = {
            let _guard = lock();
            self.load().books
        };
        let books = marks.into_iter().filter_map(|(id, s)| {
            let wanted = self.wanted_by(Some(&s.mark));
            let should = (wanted != Wanted::Own).then_some(&s.mark);
            (s.made.as_ref() != should).then_some((id, wanted))
        });
        books.collect()
    }

    /// The made files of a book show `wanted` now.
    pub fn made(&self, id: &str, wanted: &Wanted) -> Result<(), String> {
        self.change(|m| {
            let Some(saved) = m.books.get_mut(id) else {
                return ((), false);
            };
            let made = match wanted {
                Wanted::Own => None,
                Wanted::Card => Some(saved.mark.clone()),
                Wanted::Picture(mark) => Some(mark.clone()),
            };
            let changed = saved.made != made;
            saved.made = made;
            ((), changed)
        })
    }

    /// The chosen cover as a picture file, for what takes one instead of the
    /// book's own. `Some(None)` for a title card.
    pub fn chosen(&self, id: &str) -> Option<Option<Vec<u8>>> {
        match self.wanted(id) {
            Wanted::Own => None,
            Wanted::Card => Some(None),
            Wanted::Picture(mark) => {
                let image = self.pictures().render(&mark)?;
                Some(jpeg(&image).ok())
            }
        }
    }

    /// What cover an exported EPUB should embed.
    pub fn export_cover(&self, id: &str) -> ExportCover {
        match self.wanted(id) {
            Wanted::Own => ExportCover::Own,
            Wanted::Card => ExportCover::Card,
            Wanted::Picture(mark) => self
                .pictures()
                .render_export(&mark)
                .and_then(|img| jpeg(&img).ok())
                .map_or(ExportCover::Own, ExportCover::Picture),
        }
    }
}

/// A picture inside a book, and the chapter it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct BookPicture {
    pub name: String,
    pub spine: u32,
}

/// The pictures of a book that could be its cover, in book order. The cover it
/// has is not among them.
pub fn pictures(epub: &Epub, more: &mut dyn FnMut() -> bool) -> Vec<BookPicture> {
    let mut seen = HashSet::new();
    let mut same = HashSet::new();
    if let Some(cover) = &epub.cover {
        seen.insert(cover.to_lowercase());
        same.extend(epub.read(cover).map(|b| name_of(&b)));
    }
    let mut found = Vec::new();
    for (spine, document) in epub.spine.iter().enumerate() {
        if !more() {
            break;
        }
        let Some(text) = epub.read_text(document) else {
            continue;
        };
        for href in links(&text) {
            let name = resolve(dir_of(document), &href);
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            let Some(bytes) = epub.read(&name) else {
                continue;
            };
            if picture::size(&bytes).is_ok_and(is_usable) && same.insert(name_of(&bytes)) {
                found.push(BookPicture {
                    name,
                    spine: spine as u32,
                });
            }
        }
    }
    found
}

/// Large enough, and neither a line nor a banner.
fn is_usable((w, h): (u32, u32)) -> bool {
    let (short, long) = (w.min(h), w.max(h));
    short >= 200 && long <= short.saturating_mul(3)
}

/// What the `<img>` and SVG `<image>` elements of a chapter point at.
fn links(text: &str) -> Vec<String> {
    if !text.contains("<im") && !text.contains(":im") {
        return Vec::new();
    }
    let href = |name: &str, value: &str| {
        let wanted = matches!(name, "src" | "href" | "xlink:href");
        (wanted && !value.trim().is_empty()).then(|| value.trim().to_owned())
    };
    if let Ok(doc) = roxmltree::Document::parse_with_options(text, xml_opts()) {
        return doc
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "img" | "image"))
            .filter_map(|n| n.attributes().find_map(|a| href(a.name(), a.value())))
            .collect();
    }
    let doc = scraper::Html::parse_document(text);
    let selector = scraper::Selector::parse("img, image").expect("a valid selector");
    doc.select(&selector)
        .filter_map(|e| e.value().attrs().find_map(|(n, v)| href(n, v)))
        .collect()
}

/// Whether a book is turned from right to left.
pub fn is_right_to_left(epub: &Epub) -> bool {
    let find = || {
        let container = epub.read_text("META-INF/container.xml")?;
        let doc = roxmltree::Document::parse_with_options(&container, xml_opts()).ok()?;
        let root = doc
            .descendants()
            .find_map(|n| n.attribute("full-path"))?
            .to_owned();
        let package = epub.read_text(&root)?;
        let doc = roxmltree::Document::parse_with_options(&package, xml_opts()).ok()?;
        let spine = doc.descendants().find(|n| n.tag_name().name() == "spine")?;
        Some(spine.attribute("page-progression-direction") == Some("rtl"))
    };
    find().unwrap_or(false)
}

/// An image search for the cover of a book, to copy a picture from.
pub fn search_page(title: &str, author: &str, lang: Lang) -> String {
    let cover = match lang {
        Lang::Zh => "封面",
        Lang::Ja => "表紙",
        Lang::Ko => "표지",
        Lang::Fr => "couverture",
        Lang::Es => "portada",
        Lang::Id => "sampul",
        _ => "cover",
    };
    let words = [title.trim(), author.trim(), cover];
    let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
    let mut url = String::from("https://www.google.com/search?udm=2&q=");
    for b in words.join(" ").bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

#[cfg(test)]
#[path = "covers_tests.rs"]
mod tests;

//! From a file someone picked to an entry of the [`crate::store`].

use crate::book::{Book, is_archive, is_comic};
use crate::mokuro;
use crate::order::{extension, is_junk, is_picture, natural};
use crate::picture;
use crate::store::{Comic, Mode, now};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::series;
use std::path::{Path, PathBuf};

/// Covers are shown at up to 240 by 360 points.
const COVER: (u32, u32) = (480, 720);
/// Height by width from which a page belongs to a strip.
const STRIP: f32 = 2.5;

/// Everything that can be told about a comic. `name` is the file's name, and
/// `text` what Mokuro wrote about it. The caller sets `location`, `copied`
/// and `text`.
pub fn describe(book: &mut Book, name: &str, text: Option<&mokuro::Volume>) -> Comic {
    let info = book.info().clone();
    let known = |t: &str| Some(t.trim().to_owned()).filter(|t| !t.is_empty());
    let from_name = || {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let name = if is_archive(name) || extension(name) == "epub" {
            crate::order::stem(name)
        } else {
            name
        };
        known(&name.replace('_', " ")).unwrap_or_else(|| "Comic".into())
    };
    let number = info.number.as_deref().or(info.volume.as_deref());
    let (title, meta) = match &info.series {
        Some(s) => {
            let numbered = number.map_or_else(|| s.clone(), |n| format!("{s} {n}"));
            // Titles of chapters say little without their series.
            let title = match &info.title {
                Some(t) if t.contains(s.as_str()) => t.clone(),
                Some(t) => format!("{numbered} {t}"),
                None => numbered,
            };
            let index = number.and_then(|n| n.parse::<f64>().ok());
            let meta = index.map(|index| series::Meta {
                name: s.clone(),
                index,
            });
            (title, meta)
        }
        None => {
            let theirs = text.and_then(|t| known(&t.volume).or_else(|| known(&t.title)));
            (
                info.title.clone().or(theirs).unwrap_or_else(from_name),
                None,
            )
        }
    };
    let (volume, shown) = series::named(
        info.series
            .as_deref()
            .filter(|_| meta.is_none())
            .unwrap_or(&title),
        meta.as_ref(),
    );
    let lang = info
        .lang
        .or(text.map(|_| Lang::Ja))
        .or_else(|| script(&title))
        .or_else(|| script(&from_name()));
    let at = now();
    Comic {
        id: book.id().to_owned(),
        series: known(&shown).unwrap_or_else(|| title.clone()),
        series_key: volume.key,
        volume: volume.number.unwrap_or_default(),
        lang: lang.map(|l| l.tag().to_owned()),
        right_to_left: info.right_to_left || text.is_some() || lang == Some(Lang::Ja),
        mode: mode(book),
        pages: book.len() as u32,
        kind: book.kind().tag().to_owned(),
        volume_uuid: text.and_then(|t| known(&t.volume_uuid)),
        added: at,
        // What the user sets on another device is to count.
        changed: 0,
        title,
        author: info.author.clone().unwrap_or_default(),
        ..Comic::default()
    }
}

/// The language a title is certainly in. Latin letters say nothing.
fn script(title: &str) -> Option<Lang> {
    let any = |from: char, to: char| title.chars().any(|c| (from..=to).contains(&c));
    if any('\u{3041}', '\u{30FA}') {
        Some(Lang::Ja)
    } else if any('\u{AC00}', '\u{D7A3}') {
        Some(Lang::Ko)
    } else if any('\u{4E00}', '\u{9FFF}') || any('\u{3400}', '\u{4DBF}') {
        Some(Lang::Zh)
    } else {
        None
    }
}

fn mode(book: &mut Book) -> Mode {
    let n = book.len();
    // Not the first page: strips often have an ordinary cover.
    let mut shapes: Vec<f32> = [n / 6, n / 3, n / 2, n * 2 / 3, n - 1]
        .into_iter()
        .filter_map(|p| book.page(p).ok())
        .filter_map(|bytes| picture::size(&bytes).ok())
        .map(|(w, h)| h as f32 / w as f32)
        .collect();
    shapes.sort_by(f32::total_cmp);
    match shapes.get(shapes.len() / 2) {
        Some(&shape) if shape >= STRIP => Mode::Strip,
        _ => Mode::Single,
    }
}

/// The first page that can be read, as a small JPEG.
pub fn cover(book: &mut Book) -> Result<Vec<u8>, String> {
    let mut error = String::new();
    for page in 0..book.len().min(5) {
        match book.page(page).and_then(|b| picture::decode(&b)) {
            Ok(mut image) => {
                // The top of a strip, in the shape of a cover.
                let tall = image.width() * 3 / 2;
                if image.height() > image.width().saturating_mul(3) && tall > 0 {
                    image = image::imageops::crop_imm(&image, 0, 0, image.width(), tall).to_image();
                }
                return picture::thumbnail(&image, COVER.0, COVER.1);
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// Mokuro's text for a comic on disk: `<name>.mokuro` beside it, else the
/// older `_ocr/<name>` folder.
pub fn text_beside(comic: &Path) -> Option<PathBuf> {
    let name = if comic.is_dir() {
        comic.file_name()?
    } else {
        comic.file_stem()?
    };
    let mut file = name.to_owned();
    file.push(".mokuro");
    let dir = comic.parent()?;
    let file = dir.join(file);
    let folder = dir.join("_ocr").join(name);
    [file, folder].into_iter().find(|p| p.exists())
}

pub fn read_text(path: &Path) -> Result<mokuro::Volume, String> {
    if path.is_dir() {
        return mokuro::read_folder(path);
    }
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if size.len() > mokuro::MAX_BYTES {
        return Err("This text file is too large.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    mokuro::parse(&bytes)
}

/// The pictures a `.mokuro` file belongs to.
pub fn comic_of(text: &Path) -> Option<PathBuf> {
    let folder = text.with_extension("");
    if folder.is_dir() {
        return Some(folder);
    }
    ["cbz", "zip", "cbr", "rar", "cb7", "7z", "cbt", "tar"]
        .iter()
        // Not `with_extension`: a volume may be called `Vol. 1`.
        .map(|e| {
            let mut name = folder.clone().into_os_string();
            name.push(".");
            name.push(e);
            PathBuf::from(name)
        })
        .find(|p| p.is_file())
}

/// The comics in a folder: every archive in it, every folder with a
/// `.mokuro` file beside it, or else the folder itself with its pictures.
pub fn comics_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pictures = false;
    let mut folders = vec![(folder.to_owned(), 0)];
    while let Some((dir, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let (path, name) = (
                entry.path(),
                entry.file_name().to_string_lossy().into_owned(),
            );
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if is_junk(&name) || name == "_ocr" {
                continue;
            }
            if kind.is_dir() {
                if depth < 4 {
                    folders.push((path, depth + 1));
                }
            } else if is_comic(&name) {
                found.push(path);
            } else if extension(&name) == "mokuro" {
                found.extend(comic_of(&path));
            } else {
                pictures |= is_picture(&name);
            }
        }
    }
    found.sort_by(|a, b| natural(&a.to_string_lossy(), &b.to_string_lossy()));
    found.dedup();
    if found.is_empty() && pictures {
        found.push(folder.to_owned());
    }
    found
}

/// Whether `found` is the file `comic` was made from, or as good as it.
pub fn is_same(comic: &Comic, found: &Comic) -> bool {
    comic.id == found.id
        || (comic.pages == found.pages
            && comic.volume_uuid.is_some()
            && comic.volume_uuid == found.volume_uuid)
}

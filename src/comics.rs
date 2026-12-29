//! Comics on the desktop. Files stay where the user has them; the list of
//! them, covers and unpacked archives are in 夜读's folders
//! (docs/comics-plan.md §6).

pub use hanstat_comics::book::{Book, ZipHolds, is_archive, is_comic};
use hanstat_comics::book::{Input, Progress, zip_holds};
use hanstat_comics::library;
use hanstat_comics::mokuro::Volume;
use hanstat_comics::shelf::Shelf;
pub use hanstat_comics::store::{Added, Comic};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Shown when a comic's file was moved or deleted.
pub const MISSING: &str = "This comic is not where it was.";

/// What the file picker offers.
pub const EXTENSIONS: [&str; 9] = [
    "cbz", "cbr", "cb7", "cbt", "zip", "rar", "7z", "tar", "mokuro",
];

/// Cache folder, also in `data_dir::LINUX_CACHE_SUBDIRS`.
const CACHE: &str = "comics-cache";
const UNPACKED_LIMIT: u64 = 8 << 30;

/// Opened for each use: the data folder can move.
pub fn shelf() -> Shelf {
    // As in `progress_history::path`: tests never open the user's list.
    static TEST: OnceLock<bool> = OnceLock::new();
    let test = *TEST.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| Some(p.file_stem()?.to_str()?.rsplit_once('-')?.1.to_owned()))
            .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            // Those of the sync have a scratch profile of their own.
            && std::env::var_os("HANSTAT_PAIR_TEST").is_none()
    });
    if test {
        let root = std::env::temp_dir().join(format!("hanstat-tests-{}", std::process::id()));
        return Shelf::new(root.clone(), root.join(CACHE), UNPACKED_LIMIT);
    }
    let cache = crate::models::cache_dir().join(CACHE);
    Shelf::new(crate::models::app_dir(), cache, UNPACKED_LIMIT)
}

/// Certainly a comic by its name: a `.zip` may be something else.
pub fn is_comic_file(path: &Path) -> bool {
    let known = ["cbz", "cbr", "cb7", "cbt", "mokuro"];
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    extension.is_some_and(|e| known.contains(&e.as_str()))
}

/// What to do with a dropped or picked path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Comic,
    Dictionary,
    /// A ZIP that is neither, or a damaged one.
    Unknown,
    NotOurs,
}

/// Looks into a ZIP, so not for the UI thread.
pub fn sort(path: &Path) -> Sort {
    let name = path.to_string_lossy();
    if path.is_dir() || name.to_ascii_lowercase().ends_with(".mokuro") {
        return Sort::Comic;
    }
    if name.to_ascii_lowercase().ends_with(".zip") {
        let holds = std::fs::File::open(path)
            .map_err(|e| e.to_string())
            .and_then(zip_holds);
        return match holds {
            Ok(ZipHolds::Comic) => Sort::Comic,
            Ok(ZipHolds::Dictionary) => Sort::Dictionary,
            _ => Sort::Unknown,
        };
    }
    if is_archive(&name) {
        Sort::Comic
    } else {
        Sort::NotOurs
    }
}

/// The comics behind a picked path: those in a folder, and the pictures a
/// `.mokuro` file belongs to.
pub fn comics_at(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_dir() {
        let found = library::comics_in(path);
        if found.is_empty() {
            return Err(format!("There are no comics in {}.", path.display()));
        }
        return Ok(found);
    }
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mokuro"))
    {
        return library::comic_of(path).map(|c| vec![c]).ok_or_else(|| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            format!("Put this file beside the folder or archive “{name}”.")
        });
    }
    Ok(vec![path.to_owned()])
}

fn text_of(path: &Path) -> Option<(Option<String>, Volume)> {
    let file = library::text_beside(path)?;
    let text = library::read_text(&file).ok()?;
    Some((Some(file.to_string_lossy().into_owned()), text))
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Adds one comic (see [`comics_at`]). Takes long only for a solid archive.
pub fn add(path: &Path, progress: Progress) -> Result<(Comic, Added), String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let input = Input::at(&path)?;
    let location = path.to_string_lossy();
    shelf().add(
        input,
        &name(&path),
        &location,
        false,
        text_of(&path),
        progress,
    )
}

#[derive(Default)]
pub struct List {
    /// Last read first.
    pub comics: Vec<Comic>,
    /// Only on other devices: their file was not added here.
    pub elsewhere: Vec<Comic>,
    /// The name a damaged list was kept under.
    pub set_aside: Option<String>,
}

/// What Home offers to go on with.
pub fn going(most: usize) -> Result<Vec<hanstat_comics::home::Going>, String> {
    let shelf = shelf();
    if !shelf.has_store() {
        return Ok(Vec::new());
    }
    hanstat_comics::home::going(&shelf.store()?, most)
}

pub fn list() -> Result<List, String> {
    let shelf = shelf();
    if !shelf.has_store() {
        return Ok(Default::default());
    }
    let store = shelf.store()?;
    Ok(List {
        comics: store.list()?,
        elsewhere: store.elsewhere()?,
        set_aside: store.set_aside.clone(),
    })
}

/// "CBZ · 87 MB · 223 pages"
pub fn about(comic: &Comic) -> String {
    let path = shelf().path(&comic.location);
    let kind = match path.extension() {
        Some(e) if comic.kind != "folder" => e.to_string_lossy().to_uppercase(),
        _ => "Folder".into(),
    };
    let size = std::fs::metadata(&path).ok().filter(|m| m.is_file());
    let size = size.map(|m| match m.len() {
        n if n < 10_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        n => format!("{:.0} MB", n as f64 / 1e6),
    });
    let mut parts = vec![kind];
    parts.extend(size);
    parts.push(hanstat_comics::cards::pages(comic.pages));
    if comic.text.is_some() {
        parts.push("Mokuro text".into());
    }
    parts.join(" · ")
}

/// Title, series, language and direction from the dialog. The reader may have
/// changed the rest in the meantime.
pub fn save_details(comic: &Comic) -> Result<(), String> {
    let store = shelf().store()?;
    let Some(mut now) = store.get(&comic.id)? else {
        return Ok(());
    };
    now.title.clone_from(&comic.title);
    now.series.clone_from(&comic.series);
    now.series_key.clone_from(&comic.series_key);
    now.volume.clone_from(&comic.volume);
    now.lang.clone_from(&comic.lang);
    now.right_to_left = comic.right_to_left;
    store.set_details(&now)?;
    if now.author != comic.author.trim() {
        store.set_author(&comic.id, &comic.author)?;
    }
    if let Some(cover) = comic
        .cover
        .as_ref()
        .filter(|c| now.cover.as_ref() != Some(c))
    {
        store.set_cover(&comic.id, cover)?;
    }
    Ok(())
}

/// Makes the cover a comic lacks, unless its archive would have to be
/// unpacked. `true` when there is a new one.
pub fn make_cover(comic: &Comic) -> bool {
    let shelf = shelf();
    if !shelf.needs_cover(comic) {
        return false;
    }
    if shelf.make_chosen_cover(comic) {
        return true;
    }
    if matches!(comic.kind.as_str(), "7z" | "rar") || !shelf.path(&comic.location).exists() {
        return false;
    }
    Input::at(&shelf.path(&comic.location))
        .and_then(|i| shelf.open(i, &mut |_, _| true))
        .is_ok_and(|mut book| shelf.make_cover(comic, &mut book))
}

/// Mokuro's text for a comic that has none beside it. Returns how many pages
/// it fits.
pub fn add_text(comic: &Comic, text: &Path) -> Result<u32, String> {
    let shelf = shelf();
    let path = shelf.path(&comic.location);
    if !path.exists() {
        return Err(MISSING.into());
    }
    let fits = shelf.add_text(&comic.id, Input::at(&path)?, text)?;
    Ok(fits as u32)
}

/// Whether an EPUB is a comic: nearly every page is one picture.
pub fn is_comic_epub(path: &Path) -> bool {
    Input::at(path)
        .and_then(|i| shelf().open(i, &mut |_, _| true))
        .is_ok()
}

/// A comic to read, with Mokuro's text if it has any.
pub fn open(comic: &Comic, progress: Progress) -> Result<(Book, Option<Volume>), String> {
    let path = &shelf().path(&comic.location);
    if !path.exists() {
        return Err(MISSING.into());
    }
    let mut book = shelf().open(Input::at(path)?, progress)?;
    shelf().make_cover(comic, &mut book);
    let text = comic
        .text
        .as_deref()
        .and_then(|t| library::read_text(&shelf().path(t)).ok())
        .or_else(|| text_of(path).map(|(_, t)| t))
        .or_else(|| book.text_inside()?.ok());
    Ok((book, text))
}

/// Copies a comic into 夜读's data folder.
pub fn keep_copy(comic: &Comic, progress: Progress) -> Result<Comic, String> {
    let path = &shelf().path(&comic.location);
    if !path.exists() {
        return Err(MISSING.into());
    }
    let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    shelf().keep_copy(&comic.id, Input::at(path)?, &name(path), bytes, progress)
}

/// `Ok(false)` when the file is another comic and `force` is off.
pub fn find_again(id: &str, path: &Path, force: bool) -> Result<bool, String> {
    let input = Input::at(path)?;
    let location = path.to_string_lossy();
    shelf().find_again(id, input, &location, force, &mut |_, _| true)
}

/// The list for a backup; `None` when there are no comics.
pub fn backup() -> Result<Option<String>, String> {
    let shelf = shelf();
    if !shelf.has_store() {
        return Ok(None);
    }
    let store = shelf.store()?;
    if store.is_empty()? {
        return Ok(None);
    }
    store.save().map(Some)
}

/// What other devices are to know, without files.
pub fn sync_out() -> Result<Option<serde_json::Value>, String> {
    let shelf = shelf();
    if !shelf.has_store() {
        return Ok(None);
    }
    shelf.store()?.sync_out()
}

/// Takes in what another device said. `true` when something is new.
pub fn sync_in(theirs: &serde_json::Value) -> Result<bool, String> {
    shelf().store()?.sync_in(theirs)
}

pub fn restore(saved: &str, replace: bool) -> Result<(), String> {
    shelf().store()?.restore(saved, replace)
}

/// Whether the computer runs on its battery; `false` where that is unknown.
pub fn on_battery() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: the pointer is to a whole, writable structure.
        unsafe { GetSystemPowerStatus(&mut status) != 0 && status.ACLineStatus == 0 }
    }
    #[cfg(target_os = "linux")]
    {
        let state = |name: &str| {
            let Ok(all) = std::fs::read_dir("/sys/class/power_supply") else {
                return Vec::new();
            };
            all.flatten()
                .filter_map(|d| std::fs::read_to_string(d.path().join(name)).ok())
                .collect()
        };
        let mains: Vec<String> = state("online");
        !mains.is_empty() && mains.iter().all(|s| s.trim() == "0")
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths_are_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, inside: &str| {
            let path = dir.path().join(name);
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            zip.start_file(inside, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.finish().unwrap();
            path
        };
        assert_eq!(sort(&file("a.zip", "index.json")), Sort::Dictionary);
        assert_eq!(sort(&file("b.ZIP", "1.jpg")), Sort::Comic);
        assert_eq!(sort(&file("c.zip", "1.txt")), Sort::Unknown);
        assert_eq!(sort(&file("d.cbz", "1.txt")), Sort::Comic);
        assert_eq!(sort(dir.path()), Sort::Comic);
        assert_eq!(sort(Path::new("a.epub")), Sort::NotOurs);
        assert_eq!(comics_at(dir.path()).unwrap(), [dir.path().join("d.cbz")]);
        let text = dir.path().join("e.mokuro");
        assert!(comics_at(&text).unwrap_err().contains("beside"));
        std::fs::write(dir.path().join("e.cbr"), "").unwrap();
        assert_eq!(comics_at(&text).unwrap(), [dir.path().join("e.cbr")]);
        assert!(add(&dir.path().join("e.cbr"), &mut |_, _| true).is_err());
        assert_eq!(backup(), Ok(None));
    }
}

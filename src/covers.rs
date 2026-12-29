//! What the desktop draws for a book: its own cover, or the one the user chose
//! ([`hanstat_comics::covers`]). Every screen reads the two small files next to
//! the Library's list ([`crate::history::cover_path`]); they are made here.

use crate::history;
pub use hanstat_comics::covers::*;
use std::collections::BTreeSet;
use std::path::Path;

pub fn store() -> Covers {
    crate::comics::shelf().covers()
}

/// The cover in a book's file.
pub fn own(id: &str, file: &Path) -> Option<Vec<u8>> {
    let input = crate::settings::Settings::load().inputs_for(file, Some(id));
    let epub = hanstat_reading_core::epub::Epub::open(file, input.encoding, input.language).ok()?;
    epub.read(epub.cover.as_deref()?).filter(|b| !b.is_empty())
}

/// Saves the cover of a book that was just read, where there is none yet and
/// the user chose no other.
pub fn keep_own(id: &str, cover: &[u8]) {
    let (small, large) = (history::cover_path(id), history::large_cover_path(id));
    if small.is_file() && large.is_file() || store().wanted(id) != Wanted::Own {
        return;
    }
    if !small.is_file() {
        let _ = history::save_cover(cover, &small);
    }
    if !large.is_file() {
        let _ = history::save_large_cover(cover, &large);
    }
}

/// Makes the files of book `id` anew. `file` is only read for its own cover.
pub fn make(id: &str, wanted: &Wanted, file: &Path) -> Result<(), String> {
    let covers = store();
    let picture = match wanted {
        Wanted::Card => None,
        Wanted::Own => own(id, file),
        Wanted::Picture(mark) => {
            let image = covers.pictures().render(mark);
            Some(jpeg(
                &image.ok_or("The picture of the cover is not here.")?,
            )?)
        }
    };
    let (small, large) = (history::cover_path(id), history::large_cover_path(id));
    for old in [&small, &large] {
        let _ = std::fs::remove_file(old);
    }
    if let Some(picture) = picture {
        // A cover that can't be read is none, as on an analysis.
        let _ = history::save_cover(&picture, &small);
        let _ = history::save_large_cover(&picture, &large);
    }
    covers.made(id, wanted)
}

/// Pictures that books and comics here use.
pub fn used_pictures() -> Result<BTreeSet<String>, String> {
    let books = store().marks().into_values().filter_map(|m| m.picture);
    Ok(books
        .chain(crate::comics::shelf().used_pictures()?)
        .collect())
}

/// Deletes pictures nothing uses any more.
pub fn clean() {
    if let Ok(used) = used_pictures() {
        store().pictures().clean(&used.into_iter().collect());
    }
}

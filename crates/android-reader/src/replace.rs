//! A book of the Library gets another file: where the text of the old one is
//! in the new one ([`hanstat_reading_core::realign`]).

use crate::{ReaderBook, ReaderError};
use hanstat_reading_core::realign::{Found, OTHER_BOOK, Realign};
use hanstat_sync::lan::SyncTombstones;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum PlaceFound {
    /// The same text.
    Same,
    /// Between texts that are the same.
    Near,
    /// As far into the book.
    Rough,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReplacedPlace {
    pub spine: u32,
    pub source: u32,
    pub progress: f32,
    pub found: PlaceFound,
}

/// A saved passage, or a bookmark (`start` = `end`), in UTF-16.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReplacedPassage {
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    pub text: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReplacedPassageAt {
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    pub found: bool,
}

/// The texts of a book's old and new file, compared.
#[derive(uniffi::Object)]
pub struct ReplacedText(Realign);

#[uniffi::export]
impl ReplacedText {
    #[uniffi::constructor]
    pub fn compare(old: Arc<ReaderBook>, new: Arc<ReaderBook>) -> Arc<Self> {
        Arc::new(Self(Realign::of(&old.epub, &new.epub)))
    }

    /// The share of the old text that is in the new file.
    pub fn shared(&self) -> f32 {
        self.0.shared
    }

    pub fn other_book(&self) -> bool {
        self.0.shared < OTHER_BOOK
    }

    /// The new file ends where the old one did.
    pub fn same_end(&self) -> bool {
        self.0.same_end()
    }

    /// For each old chapter, the new one with exactly its text.
    pub fn same_chapters(&self) -> Vec<Option<u32>> {
        let old = self.0.chapters().0 as u32;
        (0..old).map(|spine| self.0.same_chapter(spine)).collect()
    }

    pub fn place(&self, spine: u32, source: u32) -> ReplacedPlace {
        let to = self.0.place(spine, source);
        ReplacedPlace {
            spine: to.spine,
            source: to.source,
            progress: to.progress,
            found: match to.found {
                Found::Same => PlaceFound::Same,
                Found::Near => PlaceFound::Near,
                Found::Rough => PlaceFound::Rough,
            },
        }
    }

    pub fn passages(&self, all: Vec<ReplacedPassage>) -> Vec<ReplacedPassageAt> {
        let all = all.iter();
        let moved = (self.0).passages(all.map(|p| (p.spine, p.start, p.end, p.text.as_deref())));
        let at = |m: hanstat_reading_core::realign::MovedPassage| ReplacedPassageAt {
            spine: m.spine,
            start: m.start,
            end: m.end,
            found: m.found,
        };
        moved.into_iter().map(at).collect()
    }
}

/// The read-aloud audio of a replaced book goes to the new one's folder.
/// `chapters`: for each old chapter, the new one with its text.
#[uniffi::export]
pub fn move_book_audio(
    from: String,
    to: String,
    chapters: Vec<Option<u32>>,
) -> Result<(), ReaderError> {
    let chapter = |spine: usize| chapters.get(spine).copied().flatten().map(|s| s as usize);
    hanstat_media::audio::move_book_audio(Path::new(&from), Path::new(&to), chapter).map_err(|e| {
        ReaderError::Open {
            detail: e.to_string(),
        }
    })
}

/// What each replaced book is now, from the marks of [`SyncTombstones`].
#[uniffi::export]
pub fn sync_replaced_ids(tombstones_json: String) -> Result<HashMap<String, String>, ReaderError> {
    let marks: SyncTombstones =
        serde_json::from_str(&tombstones_json).map_err(|e| ReaderError::Open {
            detail: e.to_string(),
        })?;
    let to = |old: &String| Some((old.clone(), marks.resolve_rekey_target(old)?.to_owned()));
    Ok(marks.rekeyed_books.keys().filter_map(to).collect())
}

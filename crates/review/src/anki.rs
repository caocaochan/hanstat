//! Files of Anki: [`package`] opens them, [`collection`] reads what is
//! inside, [`import`] brings it here and [`export`] writes such files.
//!
//! Only the formats are Anki's, the code is our own.

pub mod collection;
pub mod export;
pub mod import;
pub mod kinds;
pub mod package;
mod wire;

use crate::{Error, Result};

/// What an import or export is doing. Each stage counts from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Notes,
    Reviews,
    Search,
    Media,
    Packing,
}

/// Told about progress; `false` stops everything, and nothing has changed.
pub type Watch<'a> = &'a mut dyn FnMut(Stage, usize, usize) -> bool;

pub(crate) fn tell(watch: Watch, stage: Stage, done: usize, all: usize) -> Result<()> {
    // Often enough to look smooth and to stop at once.
    if (done.is_multiple_of(256) || done == all) && !watch(stage, done, all) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

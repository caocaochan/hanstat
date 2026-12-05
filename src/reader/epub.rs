//! Opens a reader book with the desktop's per-book input settings.

use hanstat_reading_core::epub::Epub as CoreEpub;
use std::ops::Deref;
use std::path::Path;

pub use hanstat_reading_core::epub::{TocEntry, dir_of, resolve, xml_opts};

pub struct Epub(CoreEpub);

impl Epub {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_for_id(path, None)
    }

    pub fn open_for_id(path: &Path, id: Option<&str>) -> Result<Self, String> {
        let input = hanstat::settings::Settings::load().inputs_for(path, id);
        CoreEpub::open(path, input.encoding, input.language).map(Self)
    }
}

impl Deref for Epub {
    type Target = CoreEpub;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

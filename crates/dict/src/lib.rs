//! Yomitan dictionaries, shared by the desktop app and Android: importing
//! their zips into hanstat's own files ([`format`], [`import`]), looking text
//! up in them ([`store`], [`lookup`]) and managing the list ([`manage`],
//! [`revision`]). [`sc`] turns structured-content glossaries into HTML;
//! [`forms`] takes a headword's other written forms out of them.
//!
//! The design follows hoshidicts (Manhhao; GPL, so no code of it is used):
//! glossaries compressed once each with a trained zstd dictionary, hashed
//! headword indexes in memory-mapped files.

pub mod anki_sources;
mod bloom;
pub mod bundle;
pub mod cloud;
pub mod defaults;
pub mod dropbox_client;
mod fake_dropbox;
pub mod format;
pub mod forms;
pub mod gloss;
pub mod import;
pub mod lang_detect;
pub mod lookup;
pub mod manage;
pub mod revision;
pub mod sc;
pub mod store;
pub mod study_list;
pub mod sync_files;
pub mod transfer;
pub use hanstat_reading_core::{hangul, ko, split, xxh64};

/// Helpers for the tests of this crate and of the apps that use it.
#[doc(hidden)]
pub mod testing {
    pub use crate::fake_dropbox::FakeDropbox;
    use std::io::Write;
    use std::path::Path;

    /// A small dictionary zip for tests: entries are (name, bytes).
    pub fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = std::fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        for (name, data) in entries {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    pub fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hanstat-dict-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Import the dictionary zip into `root`, enabled; its id.
    pub fn install(root: &Path, zip: &Path) -> String {
        let id = crate::manage::install(
            root,
            zip,
            None,
            &crate::import::Progress::default(),
            &std::sync::atomic::AtomicBool::new(false),
            |_| Ok(()),
        )
        .unwrap();
        id.0
    }
}

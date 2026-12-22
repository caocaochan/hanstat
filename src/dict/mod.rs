//! Yomitan dictionaries for the reader's popup. The engine (import, store,
//! lookup, the list) is the `hanstat-dict` crate, shared with Android; this
//! module adds the desktop's parts: the lookup worker ([`service`]), default
//! downloads and imports as jobs ([`jobs`]) and updates from the authors'
//! sites ([`update`]).

pub use hanstat_dict::{
    format, forms, hangul, import, ko, lookup, manage, revision, sc, split, store, study_list,
    xxh64,
};
pub mod jobs;
pub mod service;
#[cfg(test)]
mod tests;
pub mod update;

/// Where the dictionaries are kept: `dictionaries/` in the app folder.
pub fn root() -> std::path::PathBuf {
    crate::models::app_dir().join("dictionaries")
}

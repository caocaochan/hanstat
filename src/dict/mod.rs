//! Yomitan dictionaries for the reader's popup. The engine (import, store,
//! lookup, the list) is the `hanstat-dict` crate, shared with Android; this
//! module adds the desktop's parts: the lookup worker ([`service`]), default
//! downloads and imports as jobs ([`jobs`]) and updates from the authors'
//! sites ([`update`]).

pub use hanstat_dict::{
    bundle, cloud, dropbox_client, format, forms, hangul, import, ko, lookup, manage, revision, sc,
    split, store, study_list, sync_files, transfer, xxh64,
};
pub mod jobs;
pub mod service;
#[cfg(test)]
mod tests;
pub mod update;

type Unloader = Box<dyn Fn(&str) + Send + Sync>;
static UNLOADER: std::sync::OnceLock<Unloader> = std::sync::OnceLock::new();

/// Set by the window: drops its maps of a dictionary, so that a sync thread can
/// replace or delete the folder (Windows refuses while a file is mapped).
pub fn set_unloader(f: impl Fn(&str) + Send + Sync + 'static) {
    let _ = UNLOADER.set(Box::new(f));
}

/// Drop every map of dictionary `id` before its folder is touched.
pub fn unload(id: &str) -> Result<(), String> {
    if let Some(f) = UNLOADER.get() {
        f(id);
    }
    Ok(())
}

/// Where the dictionaries are kept: `dictionaries/` in the app folder.
pub fn root() -> std::path::PathBuf {
    crate::models::app_dir().join("dictionaries")
}

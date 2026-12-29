//! The desktop's side of [`hanstat::dict::sync_files`]: its folders, and what is
//! recorded when the user adds or deletes a font, background, goal sound or
//! dictionary.

use crate::sync_backend::load_dropbox_config;
use hanstat::android_lan_core::tombstones::{LocalSyncTombstones, now_unix_ms};
use hanstat::dict::sync_files::{CoverNames, Folders, has_kind};
use hanstat_sync::sync_assets;

pub use hanstat::dict::sync_files::GOAL_SOUND;

pub fn folders() -> Folders<'static> {
    let app = hanstat::models::app_dir();
    Folders {
        fonts: app.join("fonts"),
        sound: app.join(GOAL_SOUND),
        app,
        dicts: hanstat::dict::root(),
        cache: hanstat::models::cache_dir(),
        phone: false,
        covers: CoverNames {
            here: hanstat::covers::used_pictures().unwrap_or_default(),
            elsewhere: None,
        },
        unload: &hanstat::dict::unload,
    }
}

/// Whether any paired device or Dropbox syncs this kind of file.
pub fn is_synced(kind: &str) -> bool {
    hanstat::android_lan_core::peers::PeerStore::load()
        .active_peers()
        .iter()
        .any(|p| has_kind(&p.prefs, kind))
        || (crate::sync_backend::is_dropbox_connected()
            && has_kind(&load_dropbox_config().prefs, kind))
}

/// The user added a file here.
pub fn note_added<S: AsRef<str>>(kind: &str, names: &[S]) {
    let _ = LocalSyncTombstones::update(|t| t.record_asset_added(kind, names, now_unix_ms()));
}

/// The user deleted a file here, on all devices or only here.
pub fn note_deleted<S: AsRef<str>>(kind: &str, names: &[S], everywhere: bool) {
    let synced = is_synced(kind);
    let _ = LocalSyncTombstones::update(|t| {
        if !synced {
            t.forget_asset(kind, names);
        } else if everywhere {
            t.record_asset_deleted_all(kind, names, now_unix_ms());
        } else {
            t.record_asset_deleted_local(kind, names);
        }
    });
}

/// A dictionary was imported or updated by the user.
pub fn note_dictionary_added(title: &str) {
    note_added("dict", &sync_assets::dict_mark_names(title));
}

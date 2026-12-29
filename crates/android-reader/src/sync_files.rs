//! Fonts, reader backgrounds, the goal sound and dictionaries in sync: the
//! desktop's engine ([`hanstat_dict::sync_files`]) with this app's folders and
//! Dropbox client. JSON goes across where Kotlin keeps or sends it as JSON.

use crate::dict::{DictError, DictionaryEngine};
use crate::dropbox::Dropbox;
use hanstat_dict::bundle;
use hanstat_dict::sync_files::{self, CoverNames, Folders};
use hanstat_sync::lan::{AssetOffer, LocalSyncTombstones, PeerSyncPrefs, SyncTombstones};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The app's files folder and its cache folder.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncDirs {
    pub files: String,
    pub cache: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncCloudFile {
    pub path: String,
    pub bytes: u64,
    pub hash: String,
    pub server_ms: u64,
    pub client_ms: u64,
}

#[derive(thiserror::Error, Debug, uniffi::Error)]
pub enum SyncCloudError {
    #[error("{detail}")]
    Failed { detail: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for SyncCloudError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { detail: e.reason }
    }
}

/// The marks after a step, and what became of the files.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncFilesResult {
    /// The updated `LocalSyncTombstones`.
    pub marks: String,
    pub downloaded: u32,
    pub uploaded: u32,
    /// Dictionaries were added, replaced or deleted.
    pub dictionaries_changed: bool,
    pub warnings: Vec<String>,
    /// Dictionaries are waiting: they need so much more than half of the free
    /// space in Dropbox.
    pub ask: Option<SyncAskSpace>,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct SyncAskSpace {
    pub need: u64,
    pub free: u64,
}

fn parse<T: DeserializeOwned>(json: &str) -> Result<T, DictError> {
    serde_json::from_str(json).map_err(|e| DictError::from(e.to_string()))
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<String, DictError> {
    serde_json::to_string(v).map_err(|e| DictError::from(e.to_string()))
}

/// Whether these sync choices (`PeerSyncPrefs`) include a kind of file.
#[uniffi::export]
pub fn sync_has_kind(prefs: String, kind: String) -> bool {
    serde_json::from_str(&prefs).is_ok_and(|p| sync_files::has_kind(&p, &kind))
}

/// What a LAN sync did, from the two `Receipt`s.
#[uniffi::export]
pub fn sync_summary(phone: String, desktop: String) -> Result<String, DictError> {
    let (phone, desktop) = (parse(&phone)?, parse(&desktop)?);
    Ok(hanstat_sync::lan::sync_summary(&phone, &desktop))
}

/// The keys of the offers in `theirs` that the device with `ours` should get.
#[uniffi::export]
pub fn sync_wanted_files(
    ours: String,
    theirs: String,
    marks: String,
    their_marks: String,
) -> Result<Vec<String>, DictError> {
    let (ours, theirs): (Vec<AssetOffer>, Vec<AssetOffer>) = (parse(&ours)?, parse(&theirs)?);
    let marks: LocalSyncTombstones = parse(&marks)?;
    let their_marks: SyncTombstones = parse(&their_marks)?;
    Ok(bundle::wanted(&ours, &theirs, &marks, &their_marks))
}

impl DictionaryEngine {
    fn with_folders<R>(&self, dirs: &SyncDirs, f: impl FnOnce(&Folders) -> R) -> R {
        self.with_covers(dirs, None, f)
    }

    /// `elsewhere`: pictures of covers that other devices in Dropbox use, if
    /// all of them could be read.
    fn with_covers<R>(
        &self,
        dirs: &SyncDirs,
        elsewhere: Option<Vec<String>>,
        f: impl FnOnce(&Folders) -> R,
    ) -> R {
        let app = PathBuf::from(&dirs.files);
        let here = crate::covers::used(&app);
        // Nothing is deleted there when what is used here is not known.
        let elsewhere = elsewhere.filter(|_| here.is_ok());
        let here = here.unwrap_or_default();
        let folders = Folders {
            fonts: app.join("fonts/own"),
            sound: app.join("goal-sound"),
            app,
            dicts: self.root().to_path_buf(),
            cache: PathBuf::from(&dirs.cache),
            phone: true,
            covers: CoverNames {
                here: here.into_iter().collect(),
                elsewhere: elsewhere.map(|e| e.into_iter().collect()),
            },
            unload: &|id| {
                self.unload(id);
                Ok(())
            },
        };
        folders.adopt_fonts();
        f(&folders)
    }
}

#[uniffi::export]
impl DictionaryEngine {
    /// What this phone offers over LAN, as a JSON list of `{offer, path}`.
    /// `pack` makes the dictionaries' zips.
    pub fn sync_offers(
        &self,
        dirs: SyncDirs,
        prefs: String,
        marks: String,
        pack: bool,
    ) -> Result<String, DictError> {
        let (prefs, marks): (PeerSyncPrefs, LocalSyncTombstones) = (parse(&prefs)?, parse(&marks)?);
        to_json(&self.with_folders(&dirs, |f| f.offers(&prefs, &marks, pack)))
    }

    /// Put a received file in place. False if the copy here is as good or
    /// better. The caller reloads the dictionaries after the last one.
    pub fn sync_place(
        &self,
        dirs: SyncDirs,
        offer: String,
        file: String,
    ) -> Result<bool, DictError> {
        let offer: AssetOffer = parse(&offer)?;
        Ok(self.with_folders(&dirs, |f| f.place(&offer, Path::new(&file)))?)
    }

    /// Apply deletion marks to the kinds synced with the device they came from
    /// (`here`). `all` has the choices of everything this phone syncs with.
    pub fn sync_apply_marks(
        &self,
        dirs: SyncDirs,
        marks: String,
        here: String,
        all: Vec<String>,
    ) -> Result<SyncFilesResult, DictError> {
        let mut marks: LocalSyncTombstones = parse(&marks)?;
        let here: PeerSyncPrefs = parse(&here)?;
        let all: Vec<PeerSyncPrefs> = all.iter().map(|p| parse(p)).collect::<Result<_, _>>()?;
        let removed = self.with_folders(&dirs, |f| {
            f.apply_marks(
                &mut marks,
                |k| sync_files::has_kind(&here, k),
                |k| all.iter().any(|p| sync_files::has_kind(p, k)),
            )
        });
        if removed {
            self.reload();
        }
        Ok(SyncFilesResult {
            marks: to_json(&marks)?,
            downloaded: 0,
            uploaded: 0,
            dictionaries_changed: removed,
            warnings: Vec::new(),
            ask: None,
        })
    }

    /// Sync the chosen kinds of files with Dropbox. Dictionaries that need more
    /// than half of the free space and `allowed` bytes are left out (`ask`).
    pub fn sync_with_cloud(
        &self,
        dirs: SyncDirs,
        dropbox: Arc<Dropbox>,
        prefs: String,
        marks: String,
        allowed: u64,
        covers_elsewhere: Option<Vec<String>>,
    ) -> Result<SyncFilesResult, DictError> {
        let prefs: PeerSyncPrefs = parse(&prefs)?;
        let mut marks: LocalSyncTombstones = parse(&marks)?;
        let r = self.with_covers(&dirs, covers_elsewhere, |f| {
            f.sync_cloud(&dropbox.client, &prefs, &mut marks, allowed)
        });
        if r.dictionaries > 0 {
            self.reload();
        }
        Ok(SyncFilesResult {
            marks: to_json(&marks)?,
            downloaded: r.downloaded as u32,
            uploaded: r.uploaded as u32,
            dictionaries_changed: r.dictionaries > 0,
            warnings: r.warnings,
            ask: r.ask.map(|a| SyncAskSpace {
                need: a.need,
                free: a.free,
            }),
        })
    }
}

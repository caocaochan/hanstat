//! Updates by patch (`crates/update`). An APK is the only file of its target,
//! and the installed one is the released one, byte for byte.

use super::ReaderError;
use hanstat_update::{MANIFEST_NAME, Section, Target};
use std::path::{Path, PathBuf};

/// The names of a release's files for `target`, e.g. `android-arm64`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct UpdatePackNames {
    pub manifest: String,
    pub pack: String,
}

#[uniffi::export]
pub fn update_pack_names(target: String) -> UpdatePackNames {
    UpdatePackNames {
        manifest: MANIFEST_NAME.to_owned(),
        pack: hanstat_update::pack_name(&target),
    }
}

/// A part of the pack that makes the new APK.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct UpdateRoute {
    /// The release it needs; none for the full APK, compressed.
    pub from: Option<String>,
    pub offset: u64,
    pub length: u64,
    pub sha256: String,
}

fn failed(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

fn target(manifest: &str, tag: &str, target: &str) -> Result<Target, ReaderError> {
    let mut manifest = hanstat_update::parse(manifest, tag).map_err(failed)?;
    manifest
        .targets
        .remove(target)
        .filter(|t| t.files.len() == 1)
        .ok_or_else(|| failed(format!("The release has no update pack for {target}")))
}

/// The ways to get release `tag`'s APK, the smallest first: a patch if there
/// is one from the installed version and the installed APK is the released
/// one, then the full APK. `pack_size` and `apk_sha256` are what GitHub says.
#[uniffi::export]
pub fn update_routes(
    manifest: String,
    tag: String,
    target_name: String,
    installed_version: String,
    installed_apk: String,
    pack_size: u64,
    apk_sha256: String,
) -> Result<Vec<UpdateRoute>, ReaderError> {
    let t = target(&manifest, &tag, &target_name)?;
    if t.pack_size != pack_size || !t.files[0].sha256.eq_ignore_ascii_case(&apk_sha256) {
        return Err(failed("The update pack is not for this release".into()));
    }
    let installed = Path::new(&installed_apk);
    let patch = t
        .patch_from(&installed_version)
        .filter(|s| hanstat_update::is_installed(&t, s, &|_| installed.to_owned()));
    Ok(patch
        .into_iter()
        .chain([&t.full])
        .map(|s| UpdateRoute {
            from: s.from.clone(),
            offset: s.offset,
            length: s.length,
            sha256: s.sha256.clone(),
        })
        .collect())
}

/// Make the new APK at `output` from a downloaded part and the installed APK.
/// Both the part and the result are checked.
#[uniffi::export]
pub fn update_rebuild_apk(
    manifest: String,
    tag: String,
    target_name: String,
    route: UpdateRoute,
    downloaded: String,
    installed_apk: String,
    output: String,
) -> Result<(), ReaderError> {
    let t = target(&manifest, &tag, &target_name)?;
    let section: &Section = match &route.from {
        Some(from) => t.patch_from(from),
        None => Some(&t.full),
    }
    .ok_or_else(|| failed("No such update part".into()))?;
    let downloaded = Path::new(&downloaded);
    if !hanstat_update::check_file(downloaded, section.length, &section.sha256) {
        return Err(failed("Checksum mismatch for the downloaded update".into()));
    }
    hanstat_update::rebuild(
        &t,
        section,
        downloaded,
        &|_| PathBuf::from(&installed_apk),
        &|_| PathBuf::from(&output),
        &mut |_| true,
    )
    .map_err(failed)
}

//! File operations run on the platform's IO executor.
use crate::ReaderError;
use hanstat_reading_core::backup;
use std::path::Path;
fn fail(detail: String) -> ReaderError {
    ReaderError::Open { detail }
}

#[uniffi::export]
pub fn backup_inspect(archive: String) -> Result<String, ReaderError> {
    serde_json::to_string(&backup::inspect(Path::new(&archive)).map_err(fail)?)
        .map_err(|e| fail(e.to_string()))
}
#[uniffi::export]
pub fn backup_export(
    destination: String,
    device: String,
    sources_json: String,
) -> Result<String, ReaderError> {
    let inputs: Vec<backup::Input> =
        serde_json::from_str(&sources_json).map_err(|e| fail(e.to_string()))?;
    let manifest =
        backup::export(Path::new(&destination), &device, &inputs, |_| {}).map_err(fail)?;
    serde_json::to_string(&manifest).map_err(|e| fail(e.to_string()))
}
#[uniffi::export]
pub fn backup_stage(archive: String, destination: String) -> Result<String, ReaderError> {
    let manifest =
        backup::stage(Path::new(&archive), Path::new(&destination), |_| {}).map_err(fail)?;
    serde_json::to_string(&manifest).map_err(|e| fail(e.to_string()))
}

#[uniffi::export]
pub fn backup_profile_json(profile: String) -> Result<String, ReaderError> {
    let profile: backup::Profile =
        serde_json::from_str(&profile).map_err(|e| fail(e.to_string()))?;
    serde_json::to_string(&profile).map_err(|e| fail(e.to_string()))
}

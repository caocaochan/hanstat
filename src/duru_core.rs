//! Pure-Rust 두루책방 (Duru) SHA-256 verified edition downloader over
//! [`hanstat_reading_core::catalogues::duru`].

pub use hanstat_reading_core::catalogues::duru::*;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub fn download(edition: &Edition, http: &ureq::Agent, dir: &Path) -> Result<PathBuf, String> {
    let dest = dir.join(edition.file);
    if hanstat::history::file_id(&dest).is_ok_and(|hash| hash == edition.hash) {
        return Ok(dest);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let url = edition.download_url();
    let mut response = http.get(&url).call().map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let n = std::io::copy(
        &mut response.body_mut().as_reader().take(edition.bytes + 1),
        &mut tmp,
    )
    .map_err(|e| e.to_string())?;
    tmp.flush().map_err(|e| e.to_string())?;
    if n != edition.bytes
        || !hanstat::history::file_id(tmp.path()).is_ok_and(|hash| hash == edition.hash)
    {
        return Err("File differs from the verified publisher edition".into());
    }
    tmp.persist(&dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

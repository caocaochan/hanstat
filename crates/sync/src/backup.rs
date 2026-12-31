//! Streaming .yedubak container. Callers supply portable sync data, never raw profiles.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// 2 added the Progress history, 3 the list of comics, 4 Review cards and media,
/// 5 pictures of covers, 6 synced book analysis blobs.
pub const VERSION: u32 = 6;
/// Progress as the pages of sync. Not in a backup of version 1.
pub const PROGRESS: &str = "progress.jsonl";
/// The list of comics, without their files. Missing when there are none.
pub const COMICS: &str = "comics.json";
/// Compressed copy of `review.db` (undo tables stripped). Missing when there are no cards.
pub const REVIEW: &str = "review.db.zst";
/// Pictures the user's covers were cut from, by SHA-256.
pub const COVERS: &str = "covers/";
/// Portable per-book analysis blobs (`analysis/<book_id>.zst`).
pub const ANALYSIS: &str = "analysis/";
const MANIFEST_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Profile,
    Books,
    FontsAndBackgrounds,
    Audio,
    Dictionaries,
    ReviewMedia,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub path: String,
    pub scope: Scope,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format_version: u32,
    pub created_at: u64,
    pub device: String,
    pub total_bytes: u64,
    pub files: Vec<Item>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Input {
    pub path: String,
    pub scope: Scope,
    pub source: PathBuf,
}

/// The same portable data consumed by LAN sync, with no credential fields.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub settings: crate::lan::PortableSettings,
    pub books: Vec<crate::lan::Offer>,
    pub sessions: Vec<crate::lan::SyncSession>,
    pub tombstones: crate::lan::SyncTombstones,
}
#[derive(Clone, Copy, Default)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub fn is_cover(path: &str) -> bool {
    path.strip_prefix(COVERS)
        .and_then(|n| n.strip_suffix(".jpg"))
        .is_some_and(hanstat_reading_core::cover::is_picture)
}
pub fn is_analysis(path: &str) -> bool {
    path.strip_prefix(ANALYSIS)
        .and_then(|n| n.strip_suffix(".zst"))
        .is_some_and(crate::lan::is_book_id)
}
fn valid_scope(path: &str, scope: &Scope) -> bool {
    match scope {
        Scope::Profile => {
            ["profile.json", PROGRESS, COMICS, REVIEW].contains(&path)
                || is_cover(path)
                || is_analysis(path)
        }
        Scope::Books => path.starts_with("books/"),
        Scope::FontsAndBackgrounds => {
            path.starts_with("fonts/") || path.starts_with("vn-backgrounds/")
        }
        Scope::Audio => path.starts_with("audio/"),
        Scope::Dictionaries => path.starts_with("dictionaries/"),
        Scope::ReviewMedia => path.starts_with("review-media/"),
    }
}

fn valid_path(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.contains(['\\', ':', '\0'])
        && !name.split('/').any(|p| {
            p.is_empty()
                || p == "."
                || p == ".."
                || p.ends_with(['.', ' '])
                || p.chars().any(|c| c.is_control())
                || matches!(
                    p.split('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase()
                        .as_str(),
                    "CON"
                        | "PRN"
                        | "AUX"
                        | "NUL"
                        | "COM1"
                        | "COM2"
                        | "COM3"
                        | "COM4"
                        | "COM5"
                        | "COM6"
                        | "COM7"
                        | "COM8"
                        | "COM9"
                        | "LPT1"
                        | "LPT2"
                        | "LPT3"
                        | "LPT4"
                        | "LPT5"
                        | "LPT6"
                        | "LPT7"
                        | "LPT8"
                        | "LPT9"
                )
        })
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}
fn hash_copy(
    mut input: impl Read,
    mut output: impl Write,
    progress: &mut Progress,
    notify: &mut impl FnMut(Progress),
) -> Result<(u64, String), String> {
    let mut buffer = [0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    loop {
        let n = input.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n]).map_err(err)?;
        hash.update(&buffer[..n]);
        bytes += n as u64;
        progress.done = progress.done.saturating_add(n as u64);
        notify(*progress);
    }
    output.flush().map_err(err)?;
    Ok((
        bytes,
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

/// Destination must be new. A failed export is removed and never appears complete.
pub fn export(
    destination: &Path,
    device: &str,
    inputs: &[Input],
    mut notify: impl FnMut(Progress),
) -> Result<Manifest, String> {
    if inputs.len() > MAX_ENTRIES {
        return Err("Too many backup files".into());
    }
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for input in inputs {
        if !valid_scope(&input.path, &input.scope)
            || !valid_path(&input.path)
            || input.path == "manifest.json"
            || !names.insert(input.path.to_lowercase())
        {
            return Err("Invalid or duplicate backup path".into());
        }
        let m = fs::symlink_metadata(&input.source).map_err(err)?;
        if !m.is_file() || m.file_type().is_symlink() {
            return Err("Backup source must be a regular file".into());
        }
        total = total.checked_add(m.len()).ok_or("Backup is too large")?;
    }
    let file = File::create_new(destination).map_err(err)?;
    let result = (|| {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true);
        let mut manifest = Manifest {
            // Keep the lowest version that covers the included files so older 夜读
            // still opens backups without comics, review cards, covers or analyses.
            format_version: if inputs.iter().any(|i| is_analysis(&i.path)) {
                VERSION
            } else if inputs.iter().any(|i| is_cover(&i.path)) {
                5
            } else if inputs
                .iter()
                .any(|i| i.path == REVIEW || i.scope == Scope::ReviewMedia)
            {
                4
            } else if inputs.iter().any(|i| i.path == COMICS) {
                3
            } else {
                2
            },
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(err)?
                .as_secs(),
            device: device.into(),
            total_bytes: 0,
            files: Vec::new(),
        };
        let mut progress = Progress { done: 0, total };
        notify(progress);
        for input in inputs {
            // Text of our own shrinks to a tenth. Already-compressed files stay stored.
            let method = match input.scope {
                Scope::Profile
                    if input.path != REVIEW
                        && !is_cover(&input.path)
                        && !is_analysis(&input.path) =>
                {
                    CompressionMethod::Deflated
                }
                _ => CompressionMethod::Stored,
            };
            zip.start_file(&input.path, options.compression_method(method))
                .map_err(err)?;
            let (bytes, sha256) = hash_copy(
                BufReader::new(File::open(&input.source).map_err(err)?),
                &mut zip,
                &mut progress,
                &mut notify,
            )?;
            manifest.total_bytes = manifest
                .total_bytes
                .checked_add(bytes)
                .ok_or("Backup is too large")?;
            manifest.files.push(Item {
                path: input.path.clone(),
                scope: input.scope.clone(),
                bytes,
                sha256,
            });
        }
        zip.start_file("manifest.json", options).map_err(err)?;
        serde_json::to_writer(&mut zip, &manifest).map_err(err)?;
        let mut writer = zip.finish().map_err(err)?;
        writer.flush().map_err(err)?;
        writer.get_ref().sync_all().map_err(err)?;
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

fn read_manifest(zip: &mut ZipArchive<BufReader<File>>) -> Result<Manifest, String> {
    if zip.len() > MAX_ENTRIES + 1 {
        return Err("Too many backup files".into());
    }
    let entry = zip.by_name("manifest.json").map_err(err)?;
    if entry.size() > MANIFEST_LIMIT {
        return Err("Backup manifest is too large".into());
    }
    let manifest: Manifest = serde_json::from_reader(entry.take(MANIFEST_LIMIT)).map_err(err)?;
    if !(1..=VERSION).contains(&manifest.format_version) {
        return Err("Unsupported backup format version. Update 夜读.".into());
    }
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for item in &manifest.files {
        if !valid_scope(&item.path, &item.scope)
            || !valid_path(&item.path)
            || item.path == "manifest.json"
            || !names.insert(item.path.to_lowercase())
            || item.sha256.len() != 64
            || !item.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err("Invalid backup manifest entry".into());
        }
        total = total.checked_add(item.bytes).ok_or("Backup is too large")?;
    }
    if total != manifest.total_bytes || manifest.files.len() + 1 != zip.len() {
        return Err("Backup totals do not match".into());
    }
    let mut actual = BTreeSet::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(err)?;
        let name = entry.name().map_err(err)?;
        if !actual.insert(name.to_lowercase())
            || (name != "manifest.json" && !names.contains(&name.to_lowercase()))
            || entry.is_symlink()
        {
            return Err("Unexpected backup file".into());
        }
    }
    Ok(manifest)
}
/// Reads only the bounded manifest. No profile writes occur during inspection.
pub fn inspect(archive: &Path) -> Result<Manifest, String> {
    read_manifest(
        &mut ZipArchive::new(BufReader::new(File::open(archive).map_err(err)?)).map_err(err)?,
    )
}

/// Verifies every byte before the caller can install any restored data.
/// Stage must be a newly created directory owned by this operation.
pub fn stage(
    archive: &Path,
    destination: &Path,
    mut notify: impl FnMut(Progress),
) -> Result<Manifest, String> {
    let mut zip =
        ZipArchive::new(BufReader::new(File::open(archive).map_err(err)?)).map_err(err)?;
    let manifest = read_manifest(&mut zip)?;
    fs::create_dir(destination).map_err(err)?;
    let result = (|| {
        let mut progress = Progress {
            done: 0,
            total: manifest.total_bytes,
        };
        notify(progress);
        for item in &manifest.files {
            let input = zip.by_name(&item.path).map_err(err)?;
            if input.size() != item.bytes {
                return Err("Backup file size mismatch".into());
            }
            let target = destination.join(&item.path);
            fs::create_dir_all(target.parent().ok_or("Missing backup parent")?).map_err(err)?;
            let file = File::create_new(&target).map_err(err)?;
            let (size, hash) = hash_copy(
                input.take(item.bytes.saturating_add(1)),
                BufWriter::new(file),
                &mut progress,
                &mut notify,
            )?;
            if size != item.bytes || hash != item.sha256 {
                return Err(format!("Backup checksum mismatch for {}", item.path));
            }
        }
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    result
}

/// Install an already-verified directory. Keep the prior directory for rollback.
pub fn replace_directory(stage: &Path, current: &Path, rollback: &Path) -> Result<(), String> {
    if rollback.exists() || !stage.is_dir() {
        return Err("Invalid restore staging or rollback directory".into());
    }
    fs::rename(current, rollback).map_err(err)?;
    if let Err(e) = fs::rename(stage, current) {
        fs::rename(rollback, current)
            .map_err(|r| format!("Restore failed ({e}) and rollback failed ({r})"))?;
        return Err(err(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn workspace() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "yedubak-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        path
    }
    #[test]
    fn only_pictures_of_covers_need_the_newest_format() {
        let root = workspace();
        let source = root.join("source");
        fs::write(&source, "x").unwrap();
        let version = |paths: &[String]| {
            let inputs: Vec<Input> = paths
                .iter()
                .map(|p| Input {
                    path: p.clone(),
                    scope: Scope::Profile,
                    source: source.clone(),
                })
                .collect();
            let to = root.join("b.yedubak");
            let _ = fs::remove_file(&to);
            export(&to, "test", &inputs, |_| {}).map(|m| m.format_version)
        };
        let cover = format!("{COVERS}{}.jpg", "a".repeat(64));
        assert_eq!(version(&["profile.json".into()]), Ok(2));
        assert_eq!(version(&["profile.json".into(), REVIEW.into()]), Ok(4));
        assert_eq!(version(&["profile.json".into(), cover]), Ok(5));
        assert!(version(&["covers/other.jpg".into()]).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn streams_large_file_and_rejects_tampering_before_restore() {
        let root = workspace();
        let source = root.join("source");
        let mut f = File::create(&source).unwrap();
        let chunk = [7u8; 65536];
        for _ in 0..128 {
            f.write_all(&chunk).unwrap();
        }
        drop(f);
        let archive = root.join("test.yedubak");
        let manifest = export(
            &archive,
            "test",
            &[Input {
                path: "books/id/book.txt".into(),
                scope: Scope::Books,
                source,
            }],
            |_| {},
        )
        .unwrap();
        assert_eq!(manifest.total_bytes, 8 * 1024 * 1024);
        assert_eq!(inspect(&archive).unwrap().files.len(), 1);
        let stage_dir = root.join("stage");
        stage(&archive, &stage_dir, |_| {}).unwrap();
        assert_eq!(
            fs::metadata(stage_dir.join("books/id/book.txt"))
                .unwrap()
                .len(),
            manifest.total_bytes
        );
        let current = root.join("current");
        fs::create_dir(&current).unwrap();
        fs::write(current.join("original"), b"keep").unwrap();
        replace_directory(&stage_dir, &current, &root.join("rollback")).unwrap();
        assert_eq!(fs::read(root.join("rollback/original")).unwrap(), b"keep");
        // Mutate the manifest digest while keeping a well-formed ZIP and its CRCs.
        let bad = root.join("bad.yedubak");
        let mut zip = ZipWriter::new(File::create(&bad).unwrap());
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut m = manifest;
        m.files[0].sha256 = "0".repeat(64);
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
        zip.start_file("books/id/book.txt", opts).unwrap();
        for _ in 0..128 {
            zip.write_all(&chunk).unwrap();
        }
        zip.finish().unwrap();
        assert!(
            stage(&bad, &root.join("bad-stage"), |_| {})
                .unwrap_err()
                .contains("checksum")
        );
        assert!(!root.join("bad-stage").exists());
        assert!(current.join("books/id/book.txt").is_file());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn only_a_backup_with_comics_needs_the_newest_version() {
        let root = workspace();
        let source = root.join("source");
        fs::write(&source, b"{}").unwrap();
        for (path, version) in [("profile.json", 2), (COMICS, 3)] {
            let archive = root.join(format!("{version}.yedubak"));
            let input = Input {
                path: path.into(),
                scope: Scope::Profile,
                source: source.clone(),
            };
            let made = export(&archive, "test", &[input], |_| {}).unwrap();
            assert_eq!(made.format_version, version);
            let staged = root.join(format!("stage{version}"));
            stage(&archive, &staged, |_| {}).unwrap();
            assert!(staged.join(path).is_file());
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_paths_and_preserves_existing_destination() {
        for p in [
            "../escape",
            "/absolute",
            "C:/profile",
            "x\\y",
            "books/CON.txt",
            "a//b",
            "a/./b",
            "a/b.",
        ] {
            assert!(!valid_path(p), "{p}");
        }
        let root = workspace();
        let file = root.join("existing");
        fs::write(&file, b"keep").unwrap();
        assert!(export(&file, "test", &[], |_| {}).is_err());
        assert_eq!(fs::read(file).unwrap(), b"keep");
        fs::remove_dir_all(root).unwrap();
    }
}

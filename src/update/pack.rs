//! Getting an update's files ready without touching the installed ones: the
//! patch from this version, or all files compressed, from the release's pack
//! (see `crates/update`).
//!
//! All of it happens in `update/<tag>` in the cache folder. What was
//! downloaded or rebuilt before 夜读 was closed is used the next time.

use super::*;
use hanstat_update::{MANIFEST_NAME, Section, Target, check_file, pack_name};
use std::io::Write;
use std::sync::{Arc, Mutex, TryLockError};

/// This build's target in the manifest, if it has one (see [`HAS_RELEASE`]).
const TARGET: &str = if cfg!(target_os = "macos") {
    "macos-arm64"
} else {
    "windows-x64"
};

/// How often to go on with a download that has stopped without any progress.
const TRIES: u32 = 3;

/// What a release offers this copy besides the zip.
#[derive(Clone, Debug)]
pub struct Pack {
    url: String,
    target: Arc<Target>,
    /// Index of the patch from the installed files, if there is one.
    patch: Option<usize>,
}

impl Pack {
    fn patch(&self) -> Option<&Section> {
        self.patch.map(|i| &self.target.patches[i])
    }

    /// Bytes to download.
    pub(super) fn size(&self) -> u64 {
        self.patch().unwrap_or(&self.target.full).length
    }

    pub(super) fn has_patch(&self) -> bool {
        self.patch.is_some()
    }

    pub(super) fn drop_patch(&mut self) {
        self.patch = None;
    }
}

/// Held while files in the download folder are written or deleted.
static DOWNLOAD_LOCK: Mutex<()> = Mutex::new(());

fn downloads() -> PathBuf {
    crate::models::cache_dir().join("update")
}

/// Look up this copy in the release's manifest. `None`: the release has no
/// manifest, or it says nothing about this platform.
pub(super) fn find(json: &str, tag: &str) -> Result<Option<Pack>, String> {
    let Ok(manifest) = core_update::parse_github_release(json, MANIFEST_NAME, false) else {
        return Ok(None);
    };
    // GitHub's own hash of the file: the root of all the others in it.
    let Some(digest) = manifest.sha256_digest else {
        return Err(format!("GitHub gives no SHA-256 for {MANIFEST_NAME}"));
    };
    let text = get(&manifest.download_url)?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    if hex(&Sha256::digest(text.as_bytes())) != digest {
        return Err(format!("Checksum mismatch for {MANIFEST_NAME}"));
    }
    let mut all = hanstat_update::parse(&text, tag)?;
    let Some(target) = all.targets.remove(TARGET) else {
        return Ok(None);
    };
    let pack = core_update::parse_github_release(json, &pack_name(TARGET), false)?;
    if pack.size != target.pack_size {
        return Err(format!("{} has the wrong size", pack.asset_name));
    }
    let installed = Installed::here()?;
    let patch = target
        .patches
        .iter()
        .position(|s| s.from.as_deref() == Some(version_string().as_str()))
        .filter(|&i| {
            hanstat_update::is_installed(&target, &target.patches[i], &|p| installed.path(p))
        });
    Ok(Some(Pack {
        url: pack.download_url,
        target: Arc::new(target),
        patch,
    }))
}

/// Delete everything but the files for release `keep`. Skipped while a
/// download is running.
pub(super) fn tidy(keep: Option<&str>) {
    let _lock = match DOWNLOAD_LOCK.try_lock() {
        Ok(lock) => lock,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    tidy_folder(&downloads(), keep);
}

fn tidy_folder(dir: &Path, keep: Option<&str>) {
    let Some(tag) = keep else {
        let _ = std::fs::remove_dir_all(dir);
        return;
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name() != tag {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Files ready to install, all of them checked.
pub(super) struct Ready {
    pub dir: PathBuf,
    pub files: Vec<NewFile>,
}

/// Get the new files from the release's pack.
pub(super) fn prepare(
    tag: &str,
    pack: &Pack,
    kind: Kind,
    progress: &dyn Fn(u64, u64),
) -> Result<Ready, String> {
    let _lock = DOWNLOAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let section = match kind {
        Kind::Patch => pack.patch().ok_or("No patch for these files")?,
        Kind::Full => &pack.target.full,
    };
    let installed = Installed::here()?;
    prepare_in(
        &downloads().join(tag),
        &pack.target,
        section,
        &|p| installed.path(p),
        &|from, to| open_range(&pack.url, from, to),
        progress,
    )
}

/// Where a section is downloaded to. Named after its contents, so a patch and
/// the full files don't mix.
fn part_file(dir: &Path, section: &Section) -> PathBuf {
    dir.join(format!("{}.part", &section.sha256[..16]))
}

/// Whether the download of the patch can go on later. A patch that has failed
/// leaves nothing behind.
pub(super) fn is_unfinished(tag: &str, pack: &Pack) -> bool {
    pack.patch()
        .is_some_and(|s| part_file(&downloads().join(tag), s).exists())
}

/// Get the new files from the downloaded zip.
pub(super) fn unpack(tag: &str, zip: std::fs::File) -> Result<Ready, String> {
    let _lock = DOWNLOAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = downloads().join(tag).join("new");
    let _ = std::fs::remove_dir_all(&dir);
    #[cfg(target_os = "macos")]
    let files = unpack_bundle(zip, &dir)?;
    #[cfg(not(target_os = "macos"))]
    let files = unpack_files(zip, &dir)?;
    Ok(Ready { dir, files })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Patch,
    Full,
}

/// Opens bytes `from..to` of the pack.
type OpenRange<'a> = dyn Fn(u64, u64) -> Result<Box<dyn Read>, String> + 'a;

fn prepare_in(
    dir: &Path,
    target: &Target,
    section: &Section,
    installed: &dyn Fn(&str) -> PathBuf,
    open: &OpenRange,
    progress: &dyn Fn(u64, u64),
) -> Result<Ready, String> {
    let new = dir.join("new");
    let ready = || Ready {
        dir: new.clone(),
        files: target
            .files
            .iter()
            .map(|f| NewFile {
                path: f.path.clone(),
                executable: f.executable,
            })
            .collect(),
    };
    // Rebuilt earlier. Checked again: the files may have been here for days.
    if target
        .files
        .iter()
        .all(|f| check_file(&new.join(&f.path), f.size, &f.sha256))
    {
        progress(section.length, section.length);
        return Ok(ready());
    }
    let err = |what: &str, p: &Path, e: std::io::Error| format!("{what} {}: {e}", p.display());
    if new.exists() {
        std::fs::remove_dir_all(&new).map_err(|e| err("Cannot remove", &new, e))?;
    }
    for f in &target.files {
        let to = new.join(&f.path);
        let folder = to.parent().unwrap_or(&new);
        std::fs::create_dir_all(folder).map_err(|e| err("Cannot create", folder, e))?;
    }
    let part = part_file(dir, section);
    download_section(&part, section, open, progress)?;
    let result = hanstat_update::rebuild(
        target,
        section,
        &part,
        installed,
        &|f| new.join(&f.path),
        &mut |_| true,
    );
    // Of no use any more, whether it worked or not.
    let _ = std::fs::remove_file(&part);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    result.map(|()| ready())
}

/// Download a section to `to`, going on where an earlier try stopped, and
/// check it.
fn download_section(
    to: &Path,
    section: &Section,
    open: &OpenRange,
    progress: &dyn Fn(u64, u64),
) -> Result<(), String> {
    let err = |e: std::io::Error| format!("Cannot write {}: {e}", to.display());
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(to)
        .map_err(err)?;
    let mut done = file.metadata().map_err(err)?.len();
    if done > section.length {
        file.set_len(0).map_err(err)?;
        done = 0;
    }
    progress(done, section.length);
    let mut tries = 0;
    while done < section.length {
        let before = done;
        let result = open(section.offset + done, section.offset + section.length).and_then(
            |reader| -> Result<(), String> {
                let mut reader = reader.take(section.length - done);
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        return Ok(());
                    }
                    file.write_all(&buf[..n]).map_err(err)?;
                    done += n as u64;
                    progress(done, section.length);
                }
            },
        );
        if done == section.length {
            break;
        }
        tries = if done > before { 1 } else { tries + 1 };
        if tries >= TRIES {
            return Err(result.err().unwrap_or("The download was cut off".into()));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    file.sync_all().map_err(err)?;
    drop(file);
    if !check_file(to, section.length, &section.sha256) {
        let _ = std::fs::remove_file(to);
        return Err("Checksum mismatch for the downloaded update".into());
    }
    Ok(())
}

fn open_range(url: &str, from: u64, to: u64) -> Result<Box<dyn Read>, String> {
    let range = format!("bytes={from}-{}", to - 1);
    let resp = request(url)
        .header("Range", &range)
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    // Without this check a server that ignores the header would have us save
    // the start of the pack, and download all of it.
    let sent = resp
        .headers()
        .get("Content-Range")
        .and_then(|v| v.to_str().ok());
    if resp.status().as_u16() != 206 || !sent.is_some_and(|s| starts_at(s, from)) {
        return Err(format!("{url}: the server sent another part of the file"));
    }
    Ok(Box::new(resp.into_body().into_reader()))
}

/// Whether a `Content-Range` (`bytes 100-199/5000`) starts at `from`.
fn starts_at(content_range: &str, from: u64) -> bool {
    content_range
        .trim()
        .strip_prefix("bytes ")
        .and_then(|r| r.split_once('-'))
        .is_some_and(|(start, _)| start.trim().parse() == Ok(from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_update::{File, Part};
    use std::cell::{Cell, RefCell};

    /// A pack with junk before and after its only section, which holds the
    /// one new file, compressed.
    struct Case {
        dir: tempfile::TempDir,
        pack: Vec<u8>,
        target: Target,
    }

    impl Case {
        fn new() -> Self {
            let new: Vec<u8> = (0..300_000u32).flat_map(|i| i.to_le_bytes()).collect();
            let data = zstd::encode_all(&new[..], 1).unwrap();
            let section = Section {
                from: None,
                offset: 1000,
                length: data.len() as u64,
                sha256: hex(&Sha256::digest(&data)),
                parts: vec![Part::Whole {
                    offset: 0,
                    length: data.len() as u64,
                }],
            };
            let mut pack = vec![7; 1000];
            pack.extend_from_slice(&data);
            pack.extend_from_slice(&[9; 500]);
            let target = Target {
                pack_size: pack.len() as u64,
                files: vec![File {
                    path: "Contents/MacOS/yedu".into(),
                    size: new.len() as u64,
                    sha256: hex(&Sha256::digest(&new)),
                    executable: true,
                }],
                full: section,
                patches: vec![],
            };
            Self {
                dir: tempfile::tempdir().unwrap(),
                pack,
                target,
            }
        }

        fn prepare(&self, open: &OpenRange) -> Result<Ready, String> {
            prepare_in(
                &self.dir.path().join("2026.12.31.00"),
                &self.target,
                &self.target.full,
                &|_| unreachable!(),
                open,
                &|done, total| assert!(done <= total),
            )
        }

        fn bytes(&self, from: u64, to: u64) -> Box<dyn Read> {
            Box::new(std::io::Cursor::new(
                self.pack[from as usize..to as usize].to_vec(),
            ))
        }
    }

    #[test]
    fn a_broken_download_goes_on_where_it_stopped() {
        let c = Case::new();
        let asked = RefCell::new(Vec::new());
        // Each answer stops after 30,000 bytes.
        let ready = c
            .prepare(&|from, to| {
                asked.borrow_mut().push(from);
                Ok(c.bytes(from, to.min(from + 30_000)))
            })
            .unwrap();
        let asked = asked.into_inner();
        assert!(asked.len() > 2);
        assert!(
            asked
                .iter()
                .enumerate()
                .all(|(i, &from)| from == 1000 + 30_000 * i as u64)
        );
        assert!(ready.files[0].executable);
        assert!(ready.dir.join("Contents/MacOS/yedu").is_file());
        // Nothing is left but the new files, which are used again.
        assert_eq!(ready.dir.parent().unwrap().read_dir().unwrap().count(), 1);
        c.prepare(&|_, _| panic!("downloads again")).unwrap();
        // Damaged while they were waiting: downloaded again.
        std::fs::write(ready.dir.join("Contents/MacOS/yedu"), b"x").unwrap();
        c.prepare(&|from, to| Ok(c.bytes(from, to))).unwrap();
    }

    #[test]
    fn a_later_start_goes_on_with_the_download() {
        let c = Case::new();
        let calls = Cell::new(0);
        let r = c.prepare(&|from, to| {
            calls.set(calls.get() + 1);
            match calls.get() {
                1 => Ok(c.bytes(from, to.min(from + 5000))),
                _ => Err("offline".into()),
            }
        });
        assert_eq!(r.err().unwrap(), "offline");
        assert_eq!(calls.get(), TRIES);
        c.prepare(&|from, to| {
            assert_eq!(from, 6000);
            Ok(c.bytes(from, to))
        })
        .unwrap();
    }

    #[test]
    fn wrong_bytes_are_thrown_away() {
        let c = Case::new();
        let wrong = |from: u64, to: u64| -> Result<Box<dyn Read>, String> {
            Ok(Box::new(std::io::repeat(0).take(to - from)))
        };
        assert!(c.prepare(&wrong).err().unwrap().contains("Checksum"));
        // More than was asked for is cut off.
        let too_much = |from: u64, _: u64| Ok(c.bytes(from, c.pack.len() as u64));
        c.prepare(&too_much).unwrap();
    }

    /// Real files: an unpacked older release (on macOS its bundle), and the
    /// packs of a newer one with a patch from it. Prints nothing private, and
    /// changes only copies of them.
    ///
    /// ```text
    /// HANSTAT_TEST_INSTALLED=<folder> HANSTAT_TEST_INSTALLED_TAG=<tag>
    /// HANSTAT_TEST_PACKS=<folder> HANSTAT_TEST_TAG=<tag>
    /// cargo test --lib a_released_copy -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs a release and its packs"]
    fn a_released_copy_is_updated_by_patch_and_by_full_files() {
        let var = |v: &str| std::env::var(v).unwrap_or_else(|_| panic!("{v} is not set"));
        let released = PathBuf::from(var("HANSTAT_TEST_INSTALLED"));
        let packs = PathBuf::from(var("HANSTAT_TEST_PACKS"));
        let json = std::fs::read_to_string(packs.join(MANIFEST_NAME)).unwrap();
        let target = hanstat_update::parse(&json, &var("HANSTAT_TEST_TAG"))
            .unwrap()
            .targets
            .remove(TARGET)
            .unwrap();
        let pack = packs.join(pack_name(TARGET));
        let patch = target
            .patch_from(&var("HANSTAT_TEST_INSTALLED_TAG"))
            .unwrap();
        for section in [patch, &target.full] {
            let tmp = tempfile::tempdir().unwrap();
            let here = tmp.path().join("hanstat.app");
            copy_folder(&released, &here);
            let start = std::time::Instant::now();
            let ready = prepare_in(
                &tmp.path().join("update"),
                &target,
                section,
                &|p| here.join(p),
                &|from, to| {
                    let mut f = std::fs::File::open(&pack).unwrap();
                    f.seek(std::io::SeekFrom::Start(from)).unwrap();
                    Ok(Box::new(f.take(to - from)))
                },
                &|_, _| {},
            )
            .unwrap();
            println!(
                "from {:?}: {} bytes, ready after {:?}",
                section.from,
                section.length,
                start.elapsed()
            );
            #[cfg(target_os = "macos")]
            {
                let old = tmp.path().join("old");
                install_bundle(&ready.dir, &ready.files, &here, &old).unwrap();
                let codesign = std::process::Command::new("codesign")
                    .args(["--verify", "--deep", "--strict"])
                    .arg(&here)
                    .status()
                    .unwrap();
                assert!(codesign.success());
            }
            #[cfg(not(target_os = "macos"))]
            {
                let exe = target
                    .files
                    .iter()
                    .find(|f| is_windows_gui_exe(&f.path))
                    .unwrap();
                install_files(&ready.dir, &ready.files, &here, &exe.path, |p| {
                    unused_old_path(p, 1)
                })
                .unwrap();
            }
            for f in &target.files {
                assert!(
                    check_file(&here.join(&f.path), f.size, &f.sha256),
                    "{}",
                    f.path
                );
            }
        }
    }

    fn copy_folder(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in from.read_dir().unwrap().flatten() {
            let to = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_folder(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }

    #[test]
    fn other_releases_are_tidied_away() {
        let dir = tempfile::tempdir().unwrap();
        for tag in ["2026.12.30.00", "2026.12.31.00"] {
            std::fs::create_dir_all(dir.path().join(tag).join("new")).unwrap();
        }
        tidy_folder(dir.path(), Some("2026.12.31.00"));
        assert!(!dir.path().join("2026.12.30.00").exists());
        assert!(dir.path().join("2026.12.31.00/new").exists());
        tidy_folder(dir.path(), None);
        assert!(!dir.path().exists());
    }

    #[test]
    fn content_ranges() {
        assert!(starts_at("bytes 100-199/5000", 100));
        assert!(starts_at("bytes 0-0/*", 0));
        assert!(!starts_at("bytes 0-199/5000", 100));
        assert!(!starts_at("bytes */5000", 0));
        assert!(!starts_at("", 0));
    }
}

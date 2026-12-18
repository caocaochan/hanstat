//! Self-update from GitHub releases.
//!
//! The latest release is looked up through the GitHub API. Its zip is
//! downloaded into memory and checked against the release's `.sha256` file.
//! On Windows each file in it then replaces the one next to the running exe.
//! Windows lets a running exe be renamed but not overwritten, so the old file
//! is renamed to `<name>.<pid>.hanstat-old` first and deleted at the next start.
//! Every rename is rolled back if any step fails, so a failed update leaves the
//! old version in place.
//!
//! On macOS (from linlin56's PR #1) the zip holds `hanstat.app`, which
//! replaces the whole bundle the running exe is in: it is unpacked next to it
//! as `hanstat.app.hanstat-new`, the running bundle is renamed to
//! `hanstat.app.<pid>.hanstat-old` (macOS keeps running a moved executable)
//! and the new one takes its name. Writing new files rather than overwriting
//! the running ones also keeps the kernel's cached code signature valid.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use hanstat_reading_core::update as core_update;
pub use hanstat_reading_core::update::{
    RELEASES_PAGE, REPO_ID, REPOS, Version, WEBSITE, format_version, parse_version,
};

const OLD_SUFFIX: &str = "yedu-old";
const NEW_SUFFIX: &str = "yedu-new";
const LEGACY_OLD_SUFFIX: &str = "hanstat-old";
const LEGACY_NEW_SUFFIX: &str = "hanstat-new";
const USER_AGENT: &str = concat!("Yedu/", env!("CARGO_PKG_VERSION"));

fn from_cargo(s: &str) -> Option<Version> {
    core_update::from_cargo_version(s)
}

pub fn current_version() -> Version {
    from_cargo(env!("CARGO_PKG_VERSION")).expect("Cargo.toml version is yyyy.Mdd.n")
}

/// This build's version as released, e.g. `2026.11.15.00`.
pub fn version_string() -> String {
    format_version(current_version())
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    /// `v1.2.3`
    pub tag: String,
    /// Release notes (the version's CHANGELOG.md section), as Markdown.
    pub notes: String,
    /// Matched release zip asset name (used to look up its SHA-256 entry).
    pub zip_name: String,
    pub zip_url: String,
    pub sha256_url: String,
    pub size: u64,
}

/// Candidate release zip asset names for this platform, in preference order.
/// New releases publish `yedu-*`; older releases (and the Stage 2 transition
/// window) use `hanstat-*`. Platforms without a release of their own never
/// update (see [`disabled_reason`]). Linux is distributed through its own
/// Flatpak repository, so Flatpak handles updates there; these names are never
/// looked up on Linux.
#[cfg(not(target_os = "macos"))]
const ZIP_NAMES: &[&str] = &[
    "yedu-x86_64-pc-windows-msvc.zip",
    "hanstat-x86_64-pc-windows-msvc.zip",
];

#[cfg(target_os = "macos")]
const ZIP_NAMES: &[&str] = &[
    "yedu-aarch64-apple-darwin.zip",
    "hanstat-aarch64-apple-darwin.zip",
];

/// Whether this build's platform has a release to update to: Windows x64
/// and Apple silicon. An Intel Mac must not install the arm64 app.
const HAS_RELEASE: bool = cfg!(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
));

/// Parse the `releases/latest` API response via shared `hanstat_reading_core::update`,
/// preferring `yedu-*` assets and falling back to legacy `hanstat-*` assets.
fn parse_release(json: &str) -> Result<Release, String> {
    let mut first_err = None;
    for &zip_name in ZIP_NAMES {
        match core_update::parse_github_release(json, zip_name, true) {
            Ok(parsed) => {
                return Ok(Release {
                    version: parsed.version,
                    tag: parsed.tag,
                    notes: parsed.notes,
                    zip_name: parsed.asset_name,
                    zip_url: parsed.download_url,
                    sha256_url: parsed.sha256_url.unwrap_or_default(),
                    size: parsed.size,
                });
            }
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| "Release has no matching archive".into()))
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    ureq::get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("{url}: {e}"))
}

/// The latest release, if it is newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    let json = get(&format!(
        "https://api.github.com/repositories/{REPO_ID}/releases/latest"
    ))?
    .body_mut()
    .read_to_string()
    .map_err(|e| e.to_string())?;
    let rel = parse_release(&json)?;
    Ok((rel.version > current_version()).then_some(rel))
}

/// The hash from a `sha256sum`-style line: `<hex>  <file name>`.
fn parse_sha256_file(text: &str, file: &str) -> Result<String, String> {
    core_update::parse_sha256_file(text, file)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Download the release zip and verify it against the release's `.sha256`.
/// `progress(done_bytes, total_bytes)`.
pub fn download(rel: &Release, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    let zip_name = rel.zip_name.as_str();
    let sha_text = get(&rel.sha256_url)?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let want = parse_sha256_file(&sha_text, zip_name)?;

    let mut resp = get(&rel.zip_url)?;
    let mut reader = resp.body_mut().as_reader();
    let mut data = Vec::with_capacity(rel.size as usize);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        progress(data.len() as u64, rel.size.max(data.len() as u64));
    }
    let got = hex(&Sha256::digest(&data));
    if got != want {
        return Err(format!(
            "Checksum mismatch for {zip_name} (expected {want}, got {got}, {} bytes)",
            data.len()
        ));
    }
    Ok(data)
}

/// Path of the running exe, captured once: after an update renames it, the
/// OS may report either name, and a restart must launch the original path.
pub fn exe_path() -> Result<&'static Path, String> {
    static EXE: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    EXE.get_or_init(|| {
        std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .map_err(|e| format!("Cannot locate the running exe: {e}"))
    })
    .as_ref()
    .map(PathBuf::as_path)
    .map_err(Clone::clone)
}

/// Why this copy shouldn't update itself, if it shouldn't: a platform with
/// no release (see [`HAS_RELEASE`]), a debug build, a build run from Cargo's
/// `target` folder, `HANSTAT_NO_UPDATE` set, or on macOS an exe that isn't
/// inside an `.app` bundle or that macOS runs from a read-only copy.
pub fn disabled_reason() -> Option<String> {
    // The Flatpak's files are read-only and belong to Flatpak.
    if cfg!(target_os = "linux") && std::env::var_os("FLATPAK_ID").is_some() {
        return Some(
            "Installed as a Flatpak: Flatpak handles updates (run \"flatpak update\" or use your software centre)."
                .into(),
        );
    }
    if !HAS_RELEASE {
        return Some(
            "No release for this platform: updates are off. New versions are on 夜读's GitHub releases page."
                .into(),
        );
    }
    if cfg!(debug_assertions) {
        return Some("Debug build: updates are off.".into());
    }
    if std::env::var_os("HANSTAT_NO_UPDATE").is_some() {
        return Some("HANSTAT_NO_UPDATE is set: updates are off.".into());
    }
    let p = match exe_path() {
        Err(e) => return Some(e),
        Ok(p) => p,
    };
    let in_target = p
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|n| n.eq_ignore_ascii_case("target"));
    if in_target {
        return Some("Running from a Cargo build folder: updates are off.".into());
    }
    if cfg!(target_os = "macos") {
        if bundle_of(p).is_none() {
            return Some("Not running from Yedu.app: updates are off.".into());
        }
        if is_translocated(p) {
            return Some(
                "macOS is running 夜读 from a read-only copy. Move Yedu.app to Applications to get updates."
                    .into(),
            );
        }
    }
    None
}

/// Whether macOS runs this app through App Translocation: a quarantined app
/// opened where it was unpacked runs from a randomised read-only mount, so
/// the bundle there can't be replaced.
fn is_translocated(exe: &Path) -> bool {
    exe.components()
        .any(|c| c.as_os_str() == std::ffi::OsStr::new("AppTranslocation"))
}

/// Held while [`clean_up_here`] or [`install_here`] work in the install
/// folder: the startup clean-up deletes `*.hanstat-new`, which is exactly what
/// an update installed meanwhile stages.
static INSTALL_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Install a downloaded release zip over the running copy: the files next to
/// the exe on Windows, the `.app` bundle on macOS.
pub fn install_here(zip: &[u8]) -> Result<(), String> {
    let _lock = INSTALL_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let exe = exe_path()?;
    #[cfg(target_os = "macos")]
    {
        let bundle = bundle_of(exe)
            .ok_or_else(|| format!("{} is not inside an .app bundle", exe.display()))?;
        install_app(zip, bundle)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
            return Err(format!("Unexpected exe path {}", exe.display()));
        };
        install(zip, dir, &name.to_string_lossy())
    }
}

/// Delete what an earlier update left next to the running copy (see [`clean_up`]).
pub fn clean_up_here() {
    let _lock = INSTALL_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(exe) = exe_path() else { return };
    let dir = if cfg!(target_os = "macos") {
        bundle_of(exe).and_then(Path::parent)
    } else {
        exe.parent()
    };
    if let Some(dir) = dir {
        clean_up(dir);
    }
}

/// Strip Windows's `\\?\` verbatim prefix from normal drive paths before
/// passing an exe path to `Command::new`, keeping UNC and long paths intact.
#[cfg(any(windows, test))]
fn strip_windows_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with(r"UNC\")
        && rest.len() >= 2
        && rest.len() < 250
        && rest.as_bytes()[1] == b':'
    {
        return PathBuf::from(rest);
    }
    p.to_path_buf()
}

/// Spawn a fresh instance of the (possibly just-updated) application at its
/// original install path so the caller can quit cleanly into the new version.
///
/// On macOS, launches the `.app` bundle via `open -n <bundle>` so LaunchServices
/// activates the updated bundle cleanly (falling back to running the binary
/// directly if `open` fails). On Windows and Linux, spawns the exe directly.
pub fn relaunch(args: &[&str]) -> Result<(), String> {
    let exe = exe_path()?;
    #[cfg(target_os = "macos")]
    if let Some(bundle) = bundle_of(exe) {
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-n").arg(bundle);
        if !args.is_empty() {
            cmd.arg("--args").args(args);
        }
        if matches!(cmd.status(), Ok(status) if status.success()) {
            return Ok(());
        }
    }
    #[cfg(windows)]
    let target = strip_windows_verbatim(exe);
    #[cfg(target_os = "macos")]
    let target = bundle_of(exe)
        .and_then(|bundle| {
            ["Contents/MacOS/yedu", "Contents/MacOS/hanstat"]
                .into_iter()
                .map(|rel| bundle.join(rel))
                .find(|p| p.is_file())
        })
        .unwrap_or_else(|| exe.to_path_buf());
    #[cfg(not(any(windows, target_os = "macos")))]
    let target = exe.to_path_buf();

    std::process::Command::new(&target)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot start {}: {e}", target.display()))
}

/// The `.app` bundle an exe is in: `<name>.app/Contents/MacOS/<exe>`.
fn bundle_of(exe: &Path) -> Option<&Path> {
    let macos = exe
        .parent()
        .filter(|p| p.file_name() == Some("MacOS".as_ref()))?;
    let contents = macos
        .parent()
        .filter(|p| p.file_name() == Some("Contents".as_ref()))?;
    contents
        .parent()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
}

/// A plain file name that can safely be joined onto the install folder.
fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with('.')
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
}

#[cfg(any(not(target_os = "macos"), test))]
fn is_windows_gui_exe(name: &str) -> bool {
    name.eq_ignore_ascii_case("yedu.exe") || name.eq_ignore_ascii_case("hanstat.exe")
}

/// The release's files: `(file name, contents)`. The zip holds one top-level
/// folder (`yedu/` or legacy `hanstat/`; `hanstat-<tag>-<target>/` up to 0.3.1)
/// with the files directly inside it. The folder's name doesn't matter here.
#[cfg(any(not(target_os = "macos"), test))]
fn release_files(zip: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut ar =
        zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| format!("Bad release zip: {e}"))?;
    let mut out = Vec::new();
    for i in 0..ar.len() {
        let mut f = ar
            .by_index(i)
            .map_err(|e| format!("Bad release zip: {e}"))?;
        if f.is_dir() {
            continue;
        }
        let name = f
            .name()
            .map_err(|e| format!("Bad release zip: {e}"))?
            .into_owned();
        // Compress-Archive has written both `/` and `\` separators over time.
        let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let base = match parts.as_slice() {
            [_, base] | [base] => *base,
            _ => continue, // deeper folders: none today; ignore rather than guess
        };
        if !safe_file_name(base) {
            return Err(format!("Release zip has an unsafe file name: {name:?}"));
        }
        let mut data = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut data)
            .map_err(|e| format!("Bad release zip ({name}): {e}"))?;
        out.push((base.to_owned(), data));
    }
    if !out.iter().any(|(n, _)| is_windows_gui_exe(n)) {
        return Err("Release zip has no yedu.exe".into());
    }
    Ok(out)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(suffix);
    PathBuf::from(s)
}

fn path_exists_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Pick a `<path>.<pid>[.<n>].hanstat-old` backup path that does not already
/// exist. A second update in the same process (before restarting) or a PID
/// collision with a leftover backup would otherwise try to rename onto a
/// non-empty directory (macOS `ENOTEMPTY`, os error 66) or a locked running
/// executable (Windows access denied).
fn unused_old_path(path: &Path, pid: u32) -> PathBuf {
    let first = with_suffix(path, &format!("{pid}.{OLD_SUFFIX}"));
    if !path_exists_no_follow(&first) {
        return first;
    }
    for n in 1u32.. {
        let candidate = with_suffix(path, &format!("{pid}.{n}.{OLD_SUFFIX}"));
        if !path_exists_no_follow(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// Install the release zip's files into `dir`. The zip's `hanstat.exe` is
/// written as `gui_name` (the running exe's file name, in case it was renamed).
#[cfg(any(not(target_os = "macos"), test))]
fn install(zip: &[u8], dir: &Path, gui_name: &str) -> Result<(), String> {
    let pid = std::process::id();
    install_with_old(zip, dir, gui_name, |dest| unused_old_path(dest, pid))
}

#[cfg(any(not(target_os = "macos"), test))]
fn install_with_old(
    zip: &[u8],
    dir: &Path,
    gui_name: &str,
    mut old_for: impl FnMut(&Path) -> PathBuf,
) -> Result<(), String> {
    let mut files = release_files(zip)?;
    for (name, _) in &mut files {
        if is_windows_gui_exe(name) {
            *name = gui_name.to_owned();
        }
    }
    let err = |what: &str, p: &Path, e: std::io::Error| format!("{what} {}: {e}", p.display());

    // Stage every file first so a full disk or a permissions problem stops the
    // update before anything is replaced.
    let mut staged = Vec::new();
    let stage = |staged: &mut Vec<PathBuf>| -> Result<(), String> {
        for (name, data) in &files {
            let new = with_suffix(&dir.join(name), NEW_SUFFIX);
            std::fs::write(&new, data).map_err(|e| err("Cannot write", &new, e))?;
            staged.push(new);
        }
        Ok(())
    };
    if let Err(e) = stage(&mut staged) {
        for p in &staged {
            let _ = std::fs::remove_file(p);
        }
        return Err(e);
    }

    // Swap them in. `done` records each finished swap for the rollback:
    // (installed path, where the previous file went, if there was one).
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let mut result = Ok(());
    for (name, _) in &files {
        let dest = dir.join(name);
        let new = with_suffix(&dest, NEW_SUFFIX);
        let old = old_for(&dest);
        let moved = if dest.exists() {
            if let Err(e) = std::fs::rename(&dest, &old) {
                result = Err(err("Cannot move aside", &dest, e));
                break;
            }
            Some(old)
        } else {
            None
        };
        if let Err(e) = std::fs::rename(&new, &dest) {
            if let Some(old) = &moved {
                let _ = std::fs::rename(old, &dest);
            }
            result = Err(err("Cannot replace", &dest, e));
            break;
        }
        done.push((dest, moved));
    }
    if result.is_err() {
        for (dest, old) in done.iter().rev() {
            match old {
                Some(old) => {
                    let _ = std::fs::rename(old, dest);
                }
                None => {
                    let _ = std::fs::remove_file(dest);
                }
            }
        }
        for p in &staged {
            let _ = std::fs::remove_file(p);
        }
    }
    result
}

/// The `Yedu.app` (or legacy `hanstat.app`) bundle's files in the release zip:
/// `(path inside the bundle, contents, Unix mode)`. Anything outside the
/// recognised `.app/` root is ignored (`__MACOSX/` included); links, unsafe
/// names, and zips mixing two bundles are refused.
#[cfg(any(target_os = "macos", test))]
fn release_app_files(zip: &[u8]) -> Result<Vec<(PathBuf, Vec<u8>, u32)>, String> {
    let bad = |e: zip::result::ZipError| format!("Bad release zip: {e}");
    let mut ar = zip::ZipArchive::new(Cursor::new(zip)).map_err(bad)?;
    let mut out = Vec::new();
    let mut bundle_root: Option<String> = None;
    for i in 0..ar.len() {
        let mut f = ar.by_index(i).map_err(bad)?;
        let name = f.name().map_err(bad)?.into_owned();
        let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
        let Some((&top, rest)) = parts.split_first() else {
            continue;
        };
        if top != "Yedu.app" && top != "hanstat.app" {
            continue;
        }
        if let Some(prev) = &bundle_root {
            if prev != top {
                return Err("Release zip contains multiple app bundles".into());
            }
        } else {
            bundle_root = Some(top.to_owned());
        }
        if f.is_dir() || rest.is_empty() {
            continue;
        }
        if f.is_symlink() {
            return Err(format!("Release zip has a link: {name:?}"));
        }
        if !rest.iter().all(|p| safe_file_name(p)) {
            return Err(format!("Release zip has an unsafe file name: {name:?}"));
        }
        if rest.last().is_some_and(|p| p.starts_with("._")) {
            continue; // AppleDouble metadata, not part of the bundle
        }
        let mut data = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut data)
            .map_err(|e| format!("Bad release zip ({name}): {e}"))?;
        // Only two modes: executable (anything in Contents/MacOS, even if the
        // zip lost its mode bits, or marked executable) or not. A zip written
        // without Unix modes reports synthesised ones (0o775 for DOS entries).
        let executable = rest.starts_with(&["Contents", "MacOS"])
            || f.unix_mode().is_some_and(|m| m & 0o111 != 0);
        let mode = if executable { 0o755 } else { 0o644 };
        out.push((rest.iter().collect(), data, mode));
    }
    let root_label = bundle_root.as_deref().unwrap_or("Yedu.app");
    if !out
        .iter()
        .any(|(p, ..)| p == Path::new("Contents/Info.plist"))
    {
        return Err(format!(
            "Release zip has no {root_label}/Contents/Info.plist"
        ));
    }
    let has_exe = out.iter().any(|(p, ..)| {
        p == Path::new("Contents/MacOS/yedu") || p == Path::new("Contents/MacOS/hanstat")
    });
    if !has_exe {
        return Err(format!(
            "Release zip has no {root_label}/Contents/MacOS/yedu"
        ));
    }
    Ok(out)
}

/// Replace the `bundle` (`…/hanstat.app`) with the release zip's
/// `hanstat.app`. Either the new bundle is in place, or the old one is back
/// and nothing is left behind but, at worst, a `.hanstat-new` folder that
/// [`clean_up`] removes.
#[cfg(any(target_os = "macos", test))]
fn install_app(zip: &[u8], bundle: &Path) -> Result<(), String> {
    let old = unused_old_path(bundle, std::process::id());
    install_app_with_old(zip, bundle, &old)
}

#[cfg(any(target_os = "macos", test))]
fn install_app_with_old(zip: &[u8], bundle: &Path, old: &Path) -> Result<(), String> {
    let files = release_app_files(zip)?;
    let err = |what: &str, p: &Path, e: std::io::Error| format!("{what} {}: {e}", p.display());
    let new = with_suffix(bundle, NEW_SUFFIX);

    let unpack = || -> Result<(), String> {
        if let Ok(meta) = std::fs::symlink_metadata(&new) {
            let rm = if meta.file_type().is_dir() {
                std::fs::remove_dir_all(&new)
            } else {
                std::fs::remove_file(&new)
            };
            rm.map_err(|e| err("Cannot remove", &new, e))?;
        }
        for (rel, data, mode) in &files {
            let dest = new.join(rel);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(|e| err("Cannot create", d, e))?;
            }
            std::fs::write(&dest, data).map_err(|e| err("Cannot write", &dest, e))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let perm = std::fs::Permissions::from_mode(*mode);
                std::fs::set_permissions(&dest, perm).map_err(|e| err("Cannot set", &dest, e))?;
            }
            #[cfg(not(unix))]
            let _ = mode;
        }
        Ok(())
    };
    if let Err(e) = unpack() {
        let _ = std::fs::remove_dir_all(&new);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(bundle, old) {
        let _ = std::fs::remove_dir_all(&new);
        return Err(err("Cannot move aside", bundle, e));
    }
    if let Err(e) = std::fs::rename(&new, bundle) {
        let _ = std::fs::rename(old, bundle);
        let _ = std::fs::remove_dir_all(&new);
        return Err(err("Cannot replace", bundle, e));
    }
    Ok(())
}

/// Delete files (macOS: bundles) an earlier update left in `dir`. The
/// previous exe is still running for a moment after the restart, so keep
/// trying for a few seconds.
fn clean_up(dir: &Path) {
    for _ in 0..40 {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut left = false;
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            let is_temp = [OLD_SUFFIX, NEW_SUFFIX, LEGACY_OLD_SUFFIX, LEGACY_NEW_SUFFIX]
                .iter()
                .any(|s| name.ends_with(&format!(".{s}")));
            if is_temp {
                // `file_type` doesn't follow links: a link is removed, never
                // what it points to.
                let removed = match e.file_type() {
                    Ok(t) if t.is_dir() => std::fs::remove_dir_all(e.path()),
                    _ => std::fs::remove_file(e.path()),
                };
                left |= removed.is_err();
            }
        }
        if !left {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Saved in `update.json` in [`crate::models::app_dir`].
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    /// Check at startup and install a newer release in the background.
    pub auto_update: bool,
    /// The version started last (`2026.11.17.15`), for the app's What's new
    /// window: its release notes show once, on the first start of a newer one.
    pub last_version: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_update: true,
            last_version: None,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        crate::models::app_dir().join("update.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, serde_json::to_vec_pretty(self).unwrap())
            .map_err(|e| format!("Cannot save {}: {e}", p.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.3.1"), Some((0, 3, 1, 0)));
        assert_eq!(parse_version("10.20.30"), Some((10, 20, 30, 0)));
        assert_eq!(parse_version("2026.11.15.0"), Some((2026, 11, 15, 0)));
        assert_eq!(parse_version("2027.01.05.12"), Some((2027, 1, 5, 12)));
        assert_eq!(parse_version("v1.2"), None);
        assert_eq!(parse_version("2026.13.01.0"), None);
        assert_eq!(parse_version("v1.2.3-rc1"), None);
        assert_eq!(parse_version("1.2.3.4.5"), None);
        assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
        assert!(parse_version("2026.11.15.0") > parse_version("v0.8.0"));
        assert!(parse_version("2026.11.15.1") > parse_version("2026.11.15.0"));
        assert!(parse_version("2026.11.16.0") > parse_version("2026.11.15.9"));
        assert!(parse_version("2027.01.01.0") > parse_version("2026.12.31.3"));
        // Two-digit counts, and against the one-digit ones before them.
        assert_eq!(parse_version("2026.11.18.05"), Some((2026, 11, 18, 5)));
        assert!(parse_version("2026.11.17.11") > parse_version("2026.11.17.9"));
        assert!(parse_version("2026.11.18.00") > parse_version("2026.11.17.10"));

        assert_eq!(from_cargo("2026.1115.0"), Some((2026, 11, 15, 0)));
        assert_eq!(from_cargo("2027.105.2"), Some((2027, 1, 5, 2)));
        assert_eq!(from_cargo("0.8.0"), None);
        assert_eq!(format_version((2027, 1, 5, 2)), "2027.01.05.02");
        assert_eq!(format_version((2026, 11, 17, 11)), "2026.11.17.11");
        assert_eq!(format_version((0, 8, 0, 0)), "0.8.0");
        // The release tag (made by CI from Cargo.toml) round-trips.
        assert_eq!(parse_version(&version_string()), Some(current_version()));
    }

    fn api_json_with_assets(tag: &str, repo: &str, zips: &[&str]) -> String {
        let mut assets = Vec::new();
        for &zip in zips {
            assets.push(serde_json::json!({
                "name": zip,
                "size": 123,
                "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{zip}"),
            }));
            assets.push(serde_json::json!({
                "name": format!("{zip}.sha256"),
                "size": 99,
                "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{zip}.sha256"),
            }));
        }
        serde_json::json!({
            "tag_name": tag,
            "body": "### Fixed\n- Things.\n",
            "draft": false,
            "prerelease": false,
            "assets": assets,
        })
        .to_string()
    }

    fn api_json(tag: &str, repo: &str) -> String {
        api_json_with_assets(tag, repo, &[ZIP_NAMES[0]])
    }

    #[test]
    fn release_parsing() {
        let primary = ZIP_NAMES[0];
        let legacy = ZIP_NAMES[1];
        let r = parse_release(&api_json("v9.8.7", REPOS[0])).unwrap();
        assert_eq!(r.version, (9, 8, 7, 0));
        let r = parse_release(&api_json("2026.11.15.1", REPOS[0])).unwrap();
        assert_eq!(r.version, (2026, 11, 15, 1));
        let r = parse_release(&api_json("v9.8.7", REPOS[0])).unwrap();
        assert_eq!(r.size, 123);
        assert_eq!(r.notes, "### Fixed\n- Things.");
        assert_eq!(r.zip_name, primary);
        assert!(
            r.zip_url
                .ends_with(&format!("/releases/download/v9.8.7/{primary}"))
        );
        // Falls back to legacy hanstat-* zip when yedu-* is not yet published.
        let r_legacy =
            parse_release(&api_json_with_assets("2026.12.18.00", REPOS[0], &[legacy])).unwrap();
        assert_eq!(r_legacy.zip_name, legacy);
        assert!(
            r_legacy
                .zip_url
                .ends_with(&format!("/releases/download/2026.12.18.00/{legacy}"))
        );
        // Prefers yedu-* when both yedu-* and legacy hanstat-* assets are present.
        let r_both = parse_release(&api_json_with_assets(
            "2026.12.19.00",
            "caocaochan/yedu",
            &[legacy, primary],
        ))
        .unwrap();
        assert_eq!(r_both.zip_name, primary);
        assert_eq!(
            r_both.zip_url,
            format!("https://github.com/caocaochan/yedu/releases/download/2026.12.19.00/{primary}")
        );
        // After the repository's rename, the API gives the new name's URLs.
        for repo in ["caocaochan/hanstat", "caocaochan/yedu"] {
            let r = parse_release(&api_json("2026.12.01.0", repo)).unwrap();
            assert_eq!(
                r.zip_url,
                format!("https://github.com/{repo}/releases/download/2026.12.01.0/{primary}")
            );
            assert_eq!(r.sha256_url, format!("{}.sha256", r.zip_url));
        }
        // Assets hosted anywhere else are refused.
        for repo in [
            "someone/else",
            "someone/hanstat",
            "someone/yedu",
            "caocaochan/else",
            "caocaochan/yedu-2",
            "caocaochan/yedu/../else",
        ] {
            assert!(parse_release(&api_json("v9.8.7", repo)).is_err(), "{repo}");
        }
        assert!(parse_release(&api_json("nightly", REPOS[0])).is_err());
    }

    /// Asks GitHub: `cargo test --release --lib live_release -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_release() {
        let json = get(&format!(
            "https://api.github.com/repositories/{REPO_ID}/releases/latest"
        ))
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
        let r = parse_release(&json).unwrap();
        println!("{} {}", r.tag, r.zip_url);
        let sha = get(&r.sha256_url)
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        parse_sha256_file(&sha, &r.zip_name).unwrap();
    }

    #[test]
    fn sha256_file() {
        let h = "AB".repeat(32);
        let text = format!("\u{feff}{h}  hanstat-v1.0.0-x.zip\r\n");
        assert_eq!(
            parse_sha256_file(&text, "hanstat-v1.0.0-x.zip").unwrap(),
            h.to_lowercase()
        );
        assert!(parse_sha256_file(&text, "other.zip").is_err());
        assert!(parse_sha256_file("abc  f.zip", "f.zip").is_err());
    }

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("hanstat-update-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn install_replaces_files_and_cleans_up() {
        let dir = temp_dir("ok");
        std::fs::write(dir.join("my-hanstat.exe"), b"old gui").unwrap();
        std::fs::write(dir.join("hanstat-cli.exe"), b"old cli").unwrap();
        std::fs::write(dir.join("notes.txt"), b"user file").unwrap();
        let top = "hanstat-v9.9.9-x86_64-pc-windows-msvc";
        let zip = make_zip(&[
            (&format!("{top}/hanstat.exe"), b"new gui"),
            (&format!("{top}\\hanstat-cli.exe"), b"new cli"),
            (&format!("{top}/README.md"), b"readme"),
        ]);
        install(&zip, &dir, "my-hanstat.exe").unwrap();
        assert_eq!(
            std::fs::read(dir.join("my-hanstat.exe")).unwrap(),
            b"new gui"
        );
        assert_eq!(
            std::fs::read(dir.join("hanstat-cli.exe")).unwrap(),
            b"new cli"
        );
        assert_eq!(std::fs::read(dir.join("README.md")).unwrap(), b"readme");
        assert!(!dir.join("hanstat.exe").exists());
        assert_eq!(std::fs::read(dir.join("notes.txt")).unwrap(), b"user file");
        let old = dir.join(format!(
            "my-hanstat.exe.{}.{OLD_SUFFIX}",
            std::process::id()
        ));
        assert_eq!(std::fs::read(&old).unwrap(), b"old gui");
        clean_up(&dir);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "README.md",
                "hanstat-cli.exe",
                "my-hanstat.exe",
                "notes.txt"
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_rolls_back_on_failure() {
        let dir = temp_dir("fail");
        std::fs::write(dir.join("hanstat.exe"), b"old gui").unwrap();
        std::fs::write(dir.join("README.md"), b"old readme").unwrap();
        // A non-empty folder at the fixed backup path makes the second swap
        // fail after the first succeeded.
        let pid = std::process::id();
        let blocker = dir.join(format!("README.md.{pid}.{OLD_SUFFIX}"));
        std::fs::create_dir(&blocker).unwrap();
        std::fs::write(blocker.join("x"), b"x").unwrap();
        let zip = make_zip(&[("t/hanstat.exe", b"new gui"), ("t/README.md", b"readme")]);
        assert!(
            install_with_old(&zip, &dir, "hanstat.exe", |dest| {
                with_suffix(dest, &format!("{pid}.{OLD_SUFFIX}"))
            })
            .is_err()
        );
        assert_eq!(std::fs::read(dir.join("hanstat.exe")).unwrap(), b"old gui");
        assert_eq!(std::fs::read(dir.join("README.md")).unwrap(), b"old readme");
        std::fs::remove_dir_all(&blocker).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["README.md", "hanstat.exe"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_succeeds_twice_in_same_process() {
        let dir = temp_dir("twice");
        std::fs::write(dir.join("hanstat.exe"), b"v1").unwrap();
        let zip2 = make_zip(&[("t/hanstat.exe", b"v2")]);
        let zip3 = make_zip(&[("t/hanstat.exe", b"v3")]);
        install(&zip2, &dir, "hanstat.exe").unwrap();
        install(&zip3, &dir, "hanstat.exe").unwrap();
        let pid = std::process::id();
        assert_eq!(std::fs::read(dir.join("hanstat.exe")).unwrap(), b"v3");
        assert_eq!(
            std::fs::read(dir.join(format!("hanstat.exe.{pid}.{OLD_SUFFIX}"))).unwrap(),
            b"v1"
        );
        assert_eq!(
            std::fs::read(dir.join(format!("hanstat.exe.{pid}.1.{OLD_SUFFIX}"))).unwrap(),
            b"v2"
        );
        clean_up(&dir);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["hanstat.exe"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unsafe_or_incomplete_zips_are_refused() {
        let dir = temp_dir("bad");
        let zip = make_zip(&[("t/hanstat.exe", b"x"), ("t/a:b", b"x")]);
        assert!(install(&zip, &dir, "hanstat.exe").is_err());
        let zip = make_zip(&[("t/hanstat-cli.exe", b"x")]);
        assert!(install(&zip, &dir, "hanstat.exe").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn make_app_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data, mode) in entries {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(*mode);
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn make_bundle(dir: &Path, exe: &[u8]) -> PathBuf {
        let app = dir.join("hanstat.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), b"old plist").unwrap();
        std::fs::write(app.join("Contents/MacOS/hanstat"), exe).unwrap();
        std::fs::write(app.join("Contents/MacOS/gone"), b"only in the old one").unwrap();
        app
    }

    fn app_zip() -> Vec<u8> {
        make_app_zip(&[
            ("hanstat.app/Contents/Info.plist", b"new plist", 0o644),
            ("hanstat.app/Contents/MacOS/hanstat", b"new gui", 0o755),
            ("hanstat.app/Contents/MacOS/hanstat-cli", b"new cli", 0o755),
            ("hanstat.app/Contents/MacOS/._hanstat", b"xattrs", 0o644),
            ("__MACOSX/hanstat.app/._Info.plist", b"xattrs", 0o644),
        ])
    }

    #[test]
    fn bundle_paths() {
        let exe = Path::new("/Applications/hanstat.app/Contents/MacOS/hanstat");
        assert_eq!(bundle_of(exe), Some(Path::new("/Applications/hanstat.app")));
        assert_eq!(bundle_of(Path::new("/usr/local/bin/hanstat")), None);
        assert_eq!(bundle_of(Path::new("/x/Contents/MacOS/hanstat")), None);
    }

    #[test]
    fn install_app_replaces_bundle_and_cleans_up() {
        let dir = temp_dir("app-ok");
        let app = make_bundle(&dir, b"old gui");
        install_app(&app_zip(), &app).unwrap();
        let exe = app.join("Contents/MacOS/hanstat");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new gui");
        assert_eq!(
            std::fs::read(app.join("Contents/Info.plist")).unwrap(),
            b"new plist"
        );
        assert!(!app.join("Contents/MacOS/gone").exists());
        assert!(!app.join("Contents/MacOS/._hanstat").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&exe), 0o755);
            assert_eq!(mode(&app.join("Contents/Info.plist")), 0o644);
        }
        let old = dir.join(format!("hanstat.app.{}.{OLD_SUFFIX}", std::process::id()));
        assert_eq!(
            std::fs::read(old.join("Contents/MacOS/hanstat")).unwrap(),
            b"old gui"
        );
        std::fs::write(dir.join("notes.txt"), b"user file").unwrap();
        clean_up(&dir);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["hanstat.app", "notes.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_app_rolls_back_on_failure() {
        let dir = temp_dir("app-fail");
        let app = make_bundle(&dir, b"old gui");
        // A non-empty folder at the fixed backup path makes moving aside fail.
        let blocker = dir.join(format!("hanstat.app.{}.{OLD_SUFFIX}", std::process::id()));
        std::fs::create_dir_all(blocker.join("x")).unwrap();
        assert!(install_app_with_old(&app_zip(), &app, &blocker).is_err());
        assert_eq!(
            std::fs::read(app.join("Contents/MacOS/hanstat")).unwrap(),
            b"old gui"
        );
        assert!(!dir.join(format!("hanstat.app.{NEW_SUFFIX}")).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_app_succeeds_twice_in_same_process() {
        let dir = temp_dir("app-twice");
        let app = make_bundle(&dir, b"v1 gui");
        let zip2 = make_app_zip(&[
            ("hanstat.app/Contents/Info.plist", b"v2 plist", 0o644),
            ("hanstat.app/Contents/MacOS/hanstat", b"v2 gui", 0o755),
        ]);
        let zip3 = make_app_zip(&[
            ("hanstat.app/Contents/Info.plist", b"v3 plist", 0o644),
            ("hanstat.app/Contents/MacOS/hanstat", b"v3 gui", 0o755),
        ]);
        install_app(&zip2, &app).unwrap();
        // A second install without restarting must not collide with
        // `hanstat.app.<pid>.hanstat-old` (ENOTEMPTY / os error 66 on macOS).
        install_app(&zip3, &app).unwrap();
        let pid = std::process::id();
        assert_eq!(
            std::fs::read(app.join("Contents/MacOS/hanstat")).unwrap(),
            b"v3 gui"
        );
        assert_eq!(
            std::fs::read(
                dir.join(format!("hanstat.app.{pid}.{OLD_SUFFIX}"))
                    .join("Contents/MacOS/hanstat")
            )
            .unwrap(),
            b"v1 gui"
        );
        assert_eq!(
            std::fs::read(
                dir.join(format!("hanstat.app.{pid}.1.{OLD_SUFFIX}"))
                    .join("Contents/MacOS/hanstat")
            )
            .unwrap(),
            b"v2 gui"
        );
        clean_up(&dir);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["hanstat.app"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unsafe_or_incomplete_app_zips_are_refused() {
        let dir = temp_dir("app-bad");
        let app = make_bundle(&dir, b"old gui");
        let no_exe = make_app_zip(&[("hanstat.app/Contents/Info.plist", b"p", 0o644)]);
        let unsafe_name = make_app_zip(&[
            ("hanstat.app/Contents/Info.plist", b"p", 0o644),
            ("hanstat.app/Contents/MacOS/hanstat", b"x", 0o755),
            ("hanstat.app/Contents/../../evil", b"x", 0o644),
        ]);
        let wrong_top = make_app_zip(&[
            ("other.app/Contents/Info.plist", b"p", 0o644),
            ("other.app/Contents/MacOS/hanstat", b"x", 0o755),
        ]);
        for zip in [no_exe, unsafe_name, wrong_top] {
            assert!(install_app(&zip, &app).is_err());
            assert_eq!(
                std::fs::read(app.join("Contents/MacOS/hanstat")).unwrap(),
                b"old gui"
            );
        }
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["hanstat.app"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn programs_stay_executable_without_zip_modes() {
        // A zip written without Unix modes (DOS entries).
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("hanstat.app/Contents/Info.plist", &b"p"[..]),
            ("hanstat.app/Contents/MacOS/hanstat", &b"x"[..]),
        ] {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .system(zip::System::Dos);
            w.start_file(name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        let zip = w.finish().unwrap().into_inner();
        let files = release_app_files(&zip).unwrap();
        let mode = |p: &str| files.iter().find(|(q, ..)| q == Path::new(p)).unwrap().2;
        assert_eq!(mode("Contents/MacOS/hanstat"), 0o755);
        assert_eq!(mode("Contents/Info.plist"), 0o644);
    }

    #[test]
    fn translocated_paths() {
        let t = Path::new(
            "/private/var/folders/ab/T/AppTranslocation/1234/d/hanstat.app/Contents/MacOS/hanstat",
        );
        assert!(is_translocated(t));
        assert!(!is_translocated(Path::new(
            "/Applications/hanstat.app/Contents/MacOS/hanstat"
        )));
    }

    #[test]
    fn strip_windows_verbatim_preserves_unc_and_long_paths() {
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\C:\Apps\hanstat\hanstat.exe")),
            Path::new(r"C:\Apps\hanstat\hanstat.exe")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\UNC\server\share\hanstat.exe")),
            Path::new(r"\\?\UNC\server\share\hanstat.exe")
        );
        let long = format!(r"\\?\C:\{}\hanstat.exe", "a".repeat(260));
        assert_eq!(strip_windows_verbatim(Path::new(&long)), Path::new(&long));
        assert_eq!(
            strip_windows_verbatim(Path::new(r"C:\Apps\hanstat\hanstat.exe")),
            Path::new(r"C:\Apps\hanstat\hanstat.exe")
        );
    }

    #[test]
    fn install_bridges_yedu_zip_onto_hanstat_and_yedu_exes() {
        // Existing user running hanstat.exe updates from a yedu/yedu.exe zip.
        let dir = temp_dir("bridge-win-legacy");
        std::fs::write(dir.join("hanstat.exe"), b"old gui").unwrap();
        let zip = make_zip(&[
            ("yedu/yedu.exe", b"new yedu gui"),
            ("yedu/yedu-cli.exe", b"new yedu cli"),
            ("yedu/README.md", b"readme"),
        ]);
        install(&zip, &dir, "hanstat.exe").unwrap();
        assert_eq!(
            std::fs::read(dir.join("hanstat.exe")).unwrap(),
            b"new yedu gui"
        );
        assert!(!dir.join("yedu.exe").exists());
        assert_eq!(
            std::fs::read(dir.join("yedu-cli.exe")).unwrap(),
            b"new yedu cli"
        );
        // Clean up removes both new .yedu-old and any leftover .hanstat-old/.hanstat-new.
        std::fs::write(dir.join(format!("leftover.1.{LEGACY_OLD_SUFFIX}")), b"old").unwrap();
        std::fs::write(dir.join(format!("leftover.{LEGACY_NEW_SUFFIX}")), b"new").unwrap();
        clean_up(&dir);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["README.md", "hanstat.exe", "yedu-cli.exe"]);
        std::fs::remove_dir_all(&dir).unwrap();

        // Fresh user running yedu.exe updates from a yedu/yedu.exe zip.
        let dir2 = temp_dir("bridge-win-yedu");
        std::fs::write(dir2.join("yedu.exe"), b"old yedu").unwrap();
        install(&zip, &dir2, "yedu.exe").unwrap();
        assert_eq!(
            std::fs::read(dir2.join("yedu.exe")).unwrap(),
            b"new yedu gui"
        );
        clean_up(&dir2);
        std::fs::remove_dir_all(&dir2).unwrap();
    }

    #[test]
    fn install_app_bridges_yedu_bundle_onto_hanstat_and_yedu_bundles() {
        let yedu_zip = make_app_zip(&[
            ("Yedu.app/Contents/Info.plist", b"yedu plist", 0o644),
            ("Yedu.app/Contents/MacOS/yedu", b"yedu gui", 0o755),
            ("Yedu.app/Contents/MacOS/yedu-cli", b"yedu cli", 0o755),
        ]);
        // Existing macOS user on hanstat.app receives Yedu.app zip in place.
        let dir = temp_dir("bridge-mac-legacy");
        let app = make_bundle(&dir, b"old gui");
        install_app(&yedu_zip, &app).unwrap();
        assert_eq!(
            std::fs::read(app.join("Contents/MacOS/yedu")).unwrap(),
            b"yedu gui"
        );
        assert!(!app.join("Contents/MacOS/hanstat").exists());
        assert_eq!(
            std::fs::read(app.join("Contents/Info.plist")).unwrap(),
            b"yedu plist"
        );
        // Legacy leftover bundle dirs are also cleaned up.
        let legacy_old = dir.join(format!("hanstat.app.99.{LEGACY_OLD_SUFFIX}"));
        std::fs::create_dir_all(&legacy_old).unwrap();
        clean_up(&dir);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["hanstat.app"]);
        std::fs::remove_dir_all(&dir).unwrap();

        // Mixed-bundle zip is refused.
        let mixed = make_app_zip(&[
            ("Yedu.app/Contents/Info.plist", b"p", 0o644),
            ("hanstat.app/Contents/MacOS/hanstat", b"x", 0o755),
        ]);
        assert!(release_app_files(&mixed).is_err());

        // bundle_of accepts Yedu.app as well as hanstat.app.
        assert_eq!(
            bundle_of(Path::new("/Applications/Yedu.app/Contents/MacOS/yedu")),
            Some(Path::new("/Applications/Yedu.app"))
        );
    }
}

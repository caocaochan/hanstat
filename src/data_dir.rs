//! Custom desktop data folder selection and crash-safe migration.
//!
//! By default, 夜读 stores its per-user data in the OS application data folder
//! (`%LOCALAPPDATA%\hanstat` on Windows, `~/Library/Application Support/hanstat`
//! on macOS, `$XDG_DATA_HOME/hanstat` on Linux). Because books, dictionaries,
//! TTS caches, and local AI models can grow to several gigabytes, users on
//! desktop platforms can point 夜读 at a custom folder (for example on a larger
//! drive) from System Settings.
//!
//! A tiny bootstrap file (`data-dir.json`) stays in the default OS app folder
//! so both `hanstat` and `hanstat-cli` find the custom folder on startup before
//! loading `settings.json`. When moving to a new folder (or resetting back to
//! the default), all existing data is transferred safely, stored paths inside
//! JSON files are rewritten to the new root, the pointer is flipped atomically,
//! and the old copy is cleaned up last.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, RwLock};

/// Name of the bootstrap pointer file stored inside [`default_app_dir`].
pub const POINTER_FILE: &str = "data-dir.json";

/// Crash-recovery journal written in [`default_app_dir`] while a data folder
/// migration is in flight, and deleted once cleanup finishes.
pub const MIGRATION_JOURNAL: &str = "data-dir-migration.json";

/// Safety headroom required on the destination volume when performing a
/// cross-device copy (16 MiB).
const COPY_SPACE_HEADROOM: u64 = 16 * 1024 * 1024;

/// Top-level subdirectories that belong in `$XDG_CACHE_HOME/hanstat` on Linux
/// when using the default (non-custom) data layout.
const LINUX_CACHE_SUBDIRS: &[&str] = &[
    "models",
    "cache",
    "tts",
    "anki-copy",
    "slow-chinese",
    "duru",
    "cover-thumbs",
    "voice-previews",
    "comics-cache",
];

/// Top-level subdirectories holding purely regenerable caches that don't need
/// per-file `sync_all()` during cross-drive copies (user data such as books,
/// SQLite stats, JSON settings, dictionaries, voices, and models ARE synced).
const SKIP_PER_FILE_SYNC_DIRS: &[&str] = &[
    "tts",
    "gpui-tts-cache",
    "cache",
    "cover-thumbs",
    "voice-previews",
    "anki-copy",
    "comics-cache",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pointer {
    path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TransferMode {
    Rename,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum JournalPhase {
    Transferring,
    CleaningUp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MigrationJournal {
    old_app: PathBuf,
    old_cache: PathBuf,
    new_app: PathBuf,
    new_cache: PathBuf,
    to_default: bool,
    mode: TransferMode,
    phase: JournalPhase,
    created_new_app: bool,
}

#[derive(Debug, Clone)]
struct CachedOverride {
    default_root: PathBuf,
    custom: Option<PathBuf>,
}

static OVERRIDE_CACHE: LazyLock<RwLock<Option<CachedOverride>>> =
    LazyLock::new(|| RwLock::new(None));

/// Stage of an in-progress data folder migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovePhase {
    Preparing,
    Moving,
    UpdatingPaths,
    CleaningUp,
    Done,
}

/// Live progress snapshot reported while moving the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveProgress {
    pub phase: MovePhase,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl Default for MoveProgress {
    fn default() -> Self {
        Self {
            phase: MovePhase::Preparing,
            files_done: 0,
            files_total: 0,
            bytes_done: 0,
            bytes_total: 0,
        }
    }
}

/// Summary returned after a successful data folder move.
#[derive(Debug, Clone)]
pub struct MoveResult {
    pub old_dir: PathBuf,
    pub new_dir: PathBuf,
    pub is_custom: bool,
    pub files_moved: u64,
    pub bytes_moved: u64,
    pub rewritten_paths: usize,
    pub cleanup_warnings: Vec<String>,
}

/// Default OS per-user data folder (ignoring any custom override, unless
/// `HANSTAT_DATA_DIR` is set for isolated scratch runs).
pub fn default_app_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("HANSTAT_DATA_DIR")
        && !d.is_empty()
    {
        return PathBuf::from(d);
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        crate::models::xdg_dir("XDG_DATA_HOME", ".local/share")
    };
    base.unwrap_or_else(std::env::temp_dir).join("hanstat")
}

/// Default OS per-user cache folder (ignoring any custom override).
pub fn default_cache_dir() -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        return default_app_dir();
    }
    crate::models::xdg_dir("XDG_CACHE_HOME", ".cache")
        .unwrap_or_else(std::env::temp_dir)
        .join("hanstat")
}

/// Path to the bootstrap pointer file (`<default_app_dir>/data-dir.json`).
pub fn pointer_path() -> PathBuf {
    default_app_dir().join(POINTER_FILE)
}

/// Active custom data folder override, if configured and distinct from
/// [`default_app_dir`].
pub fn custom_app_dir() -> Option<PathBuf> {
    let default_root = default_app_dir();
    if let Ok(guard) = OVERRIDE_CACHE.read()
        && let Some(cached) = guard.as_ref()
        && cached.default_root == default_root
    {
        return cached.custom.clone();
    }
    recover_pending_migration_in(&default_root);
    let loaded = read_pointer_in(&default_root);
    if let Ok(mut guard) = OVERRIDE_CACHE.write() {
        *guard = Some(CachedOverride {
            default_root,
            custom: loaded.clone(),
        });
    }
    loaded
}

/// Whether 夜读 is currently using a user-chosen custom data folder.
pub fn is_custom() -> bool {
    custom_app_dir().is_some()
}

/// Active per-user data folder (custom folder if set, else [`default_app_dir`]).
pub fn app_dir() -> PathBuf {
    custom_app_dir().unwrap_or_else(default_app_dir)
}

/// Active per-user cache folder (custom folder if set, else [`default_cache_dir`]).
///
/// When a custom data folder is configured on Linux, caches and models also live
/// inside it so everything moves off the default drive together (matching
/// Windows and macOS).
pub fn cache_dir() -> PathBuf {
    custom_app_dir().unwrap_or_else(default_cache_dir)
}

fn update_cache(default_root: PathBuf, custom: Option<PathBuf>) {
    if let Ok(mut guard) = OVERRIDE_CACHE.write() {
        *guard = Some(CachedOverride {
            default_root,
            custom,
        });
    }
}

fn read_pointer_in(default_root: &Path) -> Option<PathBuf> {
    let bytes = fs::read(default_root.join(POINTER_FILE)).ok()?;
    let ptr: Pointer = serde_json::from_slice(&bytes).ok()?;
    if ptr.path.as_os_str().is_empty() || !ptr.path.is_absolute() {
        return None;
    }
    let normalized = normalize_path(&ptr.path);
    if same_path(&normalized, default_root) {
        return None;
    }
    Some(normalized)
}

fn is_bootstrap_file(name: &std::ffi::OsStr) -> bool {
    let s = name.to_string_lossy();
    s.eq_ignore_ascii_case(POINTER_FILE) || s.eq_ignore_ascii_case(MIGRATION_JOURNAL)
}

fn write_journal_in(default_root: &Path, journal: &MigrationJournal) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(journal)
        .map_err(|e| format!("Cannot serialize migration journal: {e}"))?;
    write_atomic_synced(&default_root.join(MIGRATION_JOURNAL), &bytes)
}

fn remove_journal_in(default_root: &Path) {
    let _ = fs::remove_file(default_root.join(MIGRATION_JOURNAL));
}

/// Recover from an interrupted migration (e.g. sudden crash or power cut while
/// moving the data folder). Safe to call on every startup before opening files.
fn recover_pending_migration_in(default_root: &Path) {
    let journal_path = default_root.join(MIGRATION_JOURNAL);
    let Ok(bytes) = fs::read(&journal_path) else {
        return;
    };
    let Ok(journal) = serde_json::from_slice::<MigrationJournal>(&bytes) else {
        remove_journal_in(default_root);
        return;
    };

    let pointer_points_to_new = if journal.to_default {
        read_pointer_in(default_root).is_none()
    } else {
        read_pointer_in(default_root).is_some_and(|p| same_path(&p, &journal.new_app))
    };

    match journal.mode {
        TransferMode::Rename => {
            // Complete the interrupted same-volume rename forward so data is
            // never split across old_app and new_app.
            let _ = fs::create_dir_all(&journal.new_app);
            let has_separate_new_cache = !same_path(&journal.new_cache, &journal.new_app);
            if has_separate_new_cache {
                let _ = fs::create_dir_all(&journal.new_cache);
            }
            let skip_boot = same_path(&journal.old_app, default_root);
            if let Ok(entries) = fs::read_dir(&journal.old_app) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    if skip_boot && is_bootstrap_file(&name) {
                        continue;
                    }
                    let dst = if has_separate_new_cache
                        && LINUX_CACHE_SUBDIRS
                            .iter()
                            .any(|&c| name.to_string_lossy() == c)
                    {
                        journal.new_cache.join(&name)
                    } else {
                        journal.new_app.join(&name)
                    };
                    if !dst.exists() {
                        let _ = fs::rename(entry.path(), &dst);
                    }
                }
            }
            let has_separate_old_cache = !same_path(&journal.old_cache, &journal.old_app);
            if has_separate_old_cache && let Ok(entries) = fs::read_dir(&journal.old_cache) {
                for entry in entries.flatten() {
                    let dst = journal.new_cache.join(entry.file_name());
                    if !dst.exists() {
                        let _ = fs::rename(entry.path(), &dst);
                    }
                }
            }
            let _ = rewrite_stored_paths(&journal.new_app, &journal.old_app, &journal.new_app);
            let font_cache = journal.new_app.join("font-scan-cache-v2.json");
            if font_cache.is_file() {
                let _ = fs::remove_file(&font_cache);
            }
            let ptr_target = if journal.to_default {
                None
            } else {
                Some(journal.new_app.as_path())
            };
            if write_pointer_in(default_root, ptr_target).is_ok() {
                if !same_path(&journal.old_app, default_root) {
                    let _ = fs::remove_dir(&journal.old_app);
                }
                if has_separate_old_cache {
                    let _ = fs::remove_dir(&journal.old_cache);
                }
                remove_journal_in(default_root);
            }
        }
        TransferMode::Copy => {
            if journal.phase == JournalPhase::CleaningUp || pointer_points_to_new {
                // Pointer already flipped to `new_app` (which holds the verified
                // copy). Finish cleaning up the previous folder.
                let skip_boot = same_path(&journal.old_app, default_root);
                if let Ok(entries) = fs::read_dir(&journal.old_app) {
                    for entry in entries.flatten() {
                        if skip_boot && is_bootstrap_file(&entry.file_name()) {
                            continue;
                        }
                        let _ = remove_tree_force(&entry.path());
                    }
                }
                let has_separate_old_cache = !same_path(&journal.old_cache, &journal.old_app);
                if has_separate_old_cache && let Ok(entries) = fs::read_dir(&journal.old_cache) {
                    for entry in entries.flatten() {
                        let _ = remove_tree_force(&entry.path());
                    }
                    let _ = fs::remove_dir(&journal.old_cache);
                }
                if !same_path(&journal.old_app, default_root) {
                    let _ = fs::remove_dir(&journal.old_app);
                }
                remove_journal_in(default_root);
            } else {
                // Interrupted before pointer flip: `old_app` is untouched and
                // still active. Discard the partial copy in `new_app`.
                let skip_boot = same_path(&journal.new_app, default_root);
                if let Ok(entries) = fs::read_dir(&journal.new_app) {
                    for entry in entries.flatten() {
                        if skip_boot && is_bootstrap_file(&entry.file_name()) {
                            continue;
                        }
                        let _ = remove_tree_force(&entry.path());
                    }
                }
                if journal.created_new_app && !same_path(&journal.new_app, default_root) {
                    let _ = fs::remove_dir(&journal.new_app);
                }
                remove_journal_in(default_root);
            }
        }
    }
}

fn write_pointer_in(default_root: &Path, custom: Option<&Path>) -> Result<(), String> {
    let ptr_path = default_root.join(POINTER_FILE);
    match custom {
        None => match fs::remove_file(&ptr_path) {
            Ok(()) => {
                sync_parent_dir(&ptr_path);
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Cannot remove {}: {e}", ptr_path.display())),
        },
        Some(target) => {
            let ptr = Pointer {
                path: normalize_path(target),
            };
            let bytes = serde_json::to_vec_pretty(&ptr)
                .map_err(|e| format!("Cannot serialize data folder config: {e}"))?;
            write_atomic_synced(&ptr_path, &bytes)
        }
    }
}

/// Move all existing data from the active data folder (and Linux cache folder,
/// if separate) into `target`, rewrite stored paths, flip the bootstrap pointer,
/// and clean up the previous folder.
///
/// Pass [`default_app_dir()`] as `target` to move data back to the default OS
/// location and clear the custom override.
///
/// Callers in the desktop app MUST flush and release open handles (SQLite,
/// memory-mapped dictionaries, open EPUBs, LLM/TTS child processes, saver queue)
/// before calling this function.
pub fn migrate_to<F>(target: &Path, on_progress: F) -> Result<MoveResult, String>
where
    F: Fn(&MoveProgress),
{
    let default_app = normalize_path(&default_app_dir());
    let default_cache = normalize_path(&default_cache_dir());
    let old_app = normalize_path(&app_dir());
    let old_cache = normalize_path(&cache_dir());

    let res = migrate_between(
        &default_app,
        &default_cache,
        &old_app,
        &old_cache,
        target,
        on_progress,
    )?;
    update_cache(
        default_app,
        if res.is_custom {
            Some(res.new_dir.clone())
        } else {
            None
        },
    );
    Ok(res)
}

/// Core testable migration engine parameterized over the default and active
/// directories so tests run in isolated temp directories without mutating
/// environment variables.
fn migrate_between<F>(
    default_app: &Path,
    default_cache: &Path,
    old_app: &Path,
    old_cache: &Path,
    raw_target: &Path,
    on_progress: F,
) -> Result<MoveResult, String>
where
    F: Fn(&MoveProgress),
{
    if raw_target.as_os_str().is_empty() {
        return Err("Please choose a valid folder.".into());
    }
    let target = normalize_path(raw_target);
    let to_default = same_path(&target, default_app);
    let new_app = if to_default {
        default_app.to_path_buf()
    } else {
        target
    };
    let new_cache = if to_default {
        default_cache.to_path_buf()
    } else {
        new_app.clone()
    };

    // 1. Validate target location against current folders.
    if same_path(old_app, &new_app) {
        return Err("That is already the active data folder.".into());
    }
    if is_same_or_descendant(old_app, &new_app) || is_same_or_descendant(&new_app, old_app) {
        return Err("Cannot move the data folder inside itself or into a parent folder.".into());
    }
    let has_separate_old_cache = !same_path(old_cache, old_app);
    if has_separate_old_cache
        && (is_same_or_descendant(old_cache, &new_app)
            || is_same_or_descendant(&new_app, old_cache))
    {
        return Err("Cannot move the data folder inside or around the cache folder.".into());
    }

    let mut progress = MoveProgress {
        phase: MovePhase::Preparing,
        ..MoveProgress::default()
    };
    on_progress(&progress);

    // 2. Ensure target exists (or can be created), is a directory, is writable, and is empty.
    let target_existed = new_app.exists();
    if target_existed && !new_app.is_dir() {
        return Err(format!("{} is a file, not a folder.", new_app.display()));
    }
    if !target_existed {
        fs::create_dir_all(&new_app)
            .map_err(|e| format!("Cannot create {}: {e}", new_app.display()))?;
    }
    if let Err(e) = check_writable(&new_app) {
        if !target_existed {
            let _ = fs::remove_dir(&new_app);
        }
        return Err(e);
    }
    if let Err(e) = check_empty(&new_app, to_default) {
        if !target_existed {
            let _ = fs::remove_dir(&new_app);
        }
        return Err(e);
    }

    let has_separate_new_cache = !same_path(&new_cache, &new_app);
    if has_separate_new_cache {
        fs::create_dir_all(&new_cache)
            .map_err(|e| format!("Cannot create {}: {e}", new_cache.display()))?;
        check_writable(&new_cache)?;
    }

    // Ensure the default OS folder is writable for the crash-recovery journal
    // and `data-dir.json` pointer BEFORE moving any files.
    fs::create_dir_all(default_app)
        .map_err(|e| format!("Cannot create {}: {e}", default_app.display()))?;
    if !same_path(default_app, &new_app)
        && let Err(e) = check_writable(default_app)
    {
        if !target_existed {
            let _ = fs::remove_dir(&new_app);
        }
        return Err(e);
    }

    // 3. Collect all transfer items: (source_path, dest_path).
    let mut items: Vec<(PathBuf, PathBuf)> = Vec::new();
    let skip_bootstrap = same_path(old_app, default_app);
    if old_app.is_dir() {
        let entries =
            fs::read_dir(old_app).map_err(|e| format!("Cannot read {}: {e}", old_app.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Cannot list {}: {e}", old_app.display()))?;
            let name = entry.file_name();
            if skip_bootstrap && is_bootstrap_file(&name) {
                continue;
            }
            let src = entry.path();
            let dst = if has_separate_new_cache
                && LINUX_CACHE_SUBDIRS
                    .iter()
                    .any(|&c| name.to_string_lossy() == c)
            {
                new_cache.join(&name)
            } else {
                new_app.join(&name)
            };
            items.push((src, dst));
        }
    }
    if has_separate_old_cache && old_cache.is_dir() {
        let entries = fs::read_dir(old_cache)
            .map_err(|e| format!("Cannot read {}: {e}", old_cache.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Cannot list {}: {e}", old_cache.display()))?;
            let name = entry.file_name();
            let src = entry.path();
            let dst = new_cache.join(&name);
            items.push((src, dst));
        }
    }

    // Measure total files & bytes for progress and space checks.
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    for (src, _) in &items {
        measure_tree(src, &mut total_files, &mut total_bytes)?;
    }

    progress.phase = MovePhase::Moving;
    progress.files_total = total_files;
    progress.bytes_total = total_bytes;
    on_progress(&progress);

    // 4. Write crash-recovery journal before touching any user data, then transfer.
    // Use pure instant rename when every item is on the same volume with no
    // colliding destination; otherwise use verified copy-then-flip-then-cleanup
    // so a crash or power cut at any point can recover cleanly without splitting data.
    let mut seen_dsts: HashSet<PathBuf> = HashSet::new();
    let all_renameable = items.iter().all(|(src, dst)| {
        !dst.exists() && seen_dsts.insert(dst.clone()) && likely_same_volume(src, dst)
    });
    let mut mode = if all_renameable {
        TransferMode::Rename
    } else {
        TransferMode::Copy
    };
    let mut journal = MigrationJournal {
        old_app: old_app.to_path_buf(),
        old_cache: old_cache.to_path_buf(),
        new_app: new_app.clone(),
        new_cache: new_cache.clone(),
        to_default,
        mode,
        phase: JournalPhase::Transferring,
        created_new_app: !target_existed,
    };
    if let Err(e) = write_journal_in(default_app, &journal) {
        if !target_existed {
            let _ = fs::remove_dir(&new_app);
        }
        return Err(e);
    }

    let mut renamed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut copied_sources: Vec<PathBuf> = Vec::new();
    let mut copied_dests: Vec<PathBuf> = Vec::new();

    if mode == TransferMode::Rename {
        let mut cross_device_hit = false;
        for (src, dst) in &items {
            match fs::rename(src, dst) {
                Ok(()) => {
                    let mut f = 0u64;
                    let mut b = 0u64;
                    let _ = measure_tree(dst, &mut f, &mut b);
                    progress.files_done = progress.files_done.saturating_add(f);
                    progress.bytes_done = progress.bytes_done.saturating_add(b);
                    on_progress(&progress);
                    renamed.push((src.clone(), dst.clone()));
                }
                Err(e) if is_cross_device(&e) => {
                    // Volume mount point / junction crossed devices: roll back any
                    // partial renames and switch cleanly to full Copy mode.
                    for (s, d) in renamed.drain(..).rev() {
                        let _ = fs::rename(&d, &s);
                    }
                    progress.files_done = 0;
                    progress.bytes_done = 0;
                    on_progress(&progress);
                    cross_device_hit = true;
                    break;
                }
                Err(e) => {
                    rollback_transfer(&renamed, &copied_dests, !target_existed, &new_app);
                    remove_journal_in(default_app);
                    return Err(format!(
                        "Cannot move {} to {}: {e}",
                        src.display(),
                        dst.display()
                    ));
                }
            }
        }
        if cross_device_hit {
            mode = TransferMode::Copy;
            journal.mode = TransferMode::Copy;
            if let Err(e) = write_journal_in(default_app, &journal) {
                if !target_existed {
                    let _ = fs::remove_dir(&new_app);
                }
                remove_journal_in(default_app);
                return Err(e);
            }
        }
    }

    if mode == TransferMode::Copy {
        let mut checked_space_roots: HashSet<PathBuf> = HashSet::new();
        for (src, dst) in &items {
            let dst_root = dst.parent().unwrap_or(&new_app).to_path_buf();
            if checked_space_roots.insert(dst_root.clone()) {
                let remaining = progress.bytes_total.saturating_sub(progress.bytes_done);
                if let Some(avail) = crate::dict::manage::free_space(&dst_root) {
                    let needed = remaining.saturating_add(COPY_SPACE_HEADROOM);
                    if avail < needed {
                        rollback_transfer(&renamed, &copied_dests, !target_existed, &new_app);
                        remove_journal_in(default_app);
                        return Err(format!(
                            "Not enough free space in {} (need about {}, available {}).",
                            new_app.display(),
                            format_bytes(needed),
                            format_bytes(avail)
                        ));
                    }
                }
            }

            let sync_files = !src.file_name().is_some_and(|n| {
                let s = n.to_string_lossy();
                SKIP_PER_FILE_SYNC_DIRS
                    .iter()
                    .any(|&c| s.eq_ignore_ascii_case(c))
            });
            let mut created_for_item: Vec<PathBuf> = Vec::new();
            if let Err(e) = copy_tree(
                src,
                dst,
                sync_files,
                &mut created_for_item,
                &mut progress,
                &on_progress,
            ) {
                copied_dests.extend(created_for_item);
                rollback_transfer(&renamed, &copied_dests, !target_existed, &new_app);
                remove_journal_in(default_app);
                return Err(e);
            }
            copied_sources.push(src.clone());
            copied_dests.extend(created_for_item);
        }
    }

    // 5. Rewrite stored absolute paths inside JSON files in `new_app`.
    progress.phase = MovePhase::UpdatingPaths;
    on_progress(&progress);
    let rewritten_paths = match rewrite_stored_paths(&new_app, old_app, &new_app) {
        Ok(n) => n,
        Err(e) => {
            rollback_transfer(&renamed, &copied_dests, !target_existed, &new_app);
            remove_journal_in(default_app);
            return Err(e);
        }
    };

    // Invalidate font scan cache so fonts inside `new_app/fonts` are picked up fresh.
    let font_cache = new_app.join("font-scan-cache-v2.json");
    if font_cache.is_file() {
        let _ = fs::remove_file(&font_cache);
    }

    // 6. Atomically flip the bootstrap pointer file in `default_app`.
    let ptr_target = if to_default {
        None
    } else {
        Some(new_app.as_path())
    };
    if let Err(e) = write_pointer_in(default_app, ptr_target) {
        // Attempt to undo path rewrites and roll back before reporting failure.
        let _ = rewrite_stored_paths(&new_app, &new_app, old_app);
        rollback_transfer(&renamed, &copied_dests, !target_existed, &new_app);
        remove_journal_in(default_app);
        return Err(e);
    }

    // Record CleaningUp phase in the journal before deleting originals.
    journal.phase = JournalPhase::CleaningUp;
    let _ = write_journal_in(default_app, &journal);

    // 7. Pointer is live! Clean up copied originals and empty old directories.
    progress.phase = MovePhase::CleaningUp;
    on_progress(&progress);
    let mut cleanup_warnings = Vec::new();
    for src in &copied_sources {
        if let Err(e) = remove_tree_force(src) {
            cleanup_warnings.push(format!("Could not remove old {}: {e}", src.display()));
        }
    }
    if !same_path(old_app, default_app) && old_app.is_dir() {
        // Only removes if empty; never deletes unrelated files.
        let _ = fs::remove_dir(old_app);
    }
    if has_separate_old_cache && old_cache.is_dir() {
        let _ = fs::remove_dir(old_cache);
    }
    remove_journal_in(default_app);

    progress.phase = MovePhase::Done;
    progress.files_done = progress.files_total;
    progress.bytes_done = progress.bytes_total;
    on_progress(&progress);

    Ok(MoveResult {
        old_dir: old_app.to_path_buf(),
        new_dir: new_app,
        is_custom: !to_default,
        files_moved: total_files,
        bytes_moved: total_bytes,
        rewritten_paths,
        cleanup_warnings,
    })
}

fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".hanstat-write-test-{}", std::process::id()));
    let mut f = fs::File::create(&probe)
        .map_err(|e| format!("Folder {} is not writable: {e}", dir.display()))?;
    let write_res = f.write_all(b"ok").and_then(|()| f.sync_all());
    drop(f);
    let remove_res = fs::remove_file(&probe);
    write_res.map_err(|e| format!("Folder {} is not writable: {e}", dir.display()))?;
    remove_res.map_err(|e| {
        format!(
            "Folder {} does not allow deleting files: {e}",
            dir.display()
        )
    })
}

fn check_empty(dir: &Path, ignore_bootstrap: bool) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
        let name = entry.file_name();
        if ignore_bootstrap && is_bootstrap_file(&name) {
            continue;
        }
        return Err(format!(
            "The selected folder ({}) is not empty. Please create or choose an empty folder.",
            dir.display()
        ));
    }
    Ok(())
}

fn measure_tree(path: &Path, files: &mut u64, bytes: &mut u64) -> Result<(), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot inspect {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        *files += 1;
        return Ok(());
    }
    if meta.is_file() {
        *files += 1;
        *bytes = bytes.saturating_add(meta.len());
        return Ok(());
    }
    if meta.is_dir() {
        let entries =
            fs::read_dir(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Cannot list {}: {e}", path.display()))?;
            measure_tree(&entry.path(), files, bytes)?;
        }
    }
    Ok(())
}

fn copy_tree<F>(
    src: &Path,
    dst: &Path,
    sync_files: bool,
    created: &mut Vec<PathBuf>,
    progress: &mut MoveProgress,
    on_progress: &F,
) -> Result<(), String>
where
    F: Fn(&MoveProgress),
{
    let meta =
        fs::symlink_metadata(src).map_err(|e| format!("Cannot inspect {}: {e}", src.display()))?;

    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(src)
                .map_err(|e| format!("Cannot read link {}: {e}", src.display()))?;
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| format!("Cannot create {}: {e}", p.display()))?;
            }
            if dst.symlink_metadata().is_ok() {
                let _ = fs::remove_file(dst);
            }
            std::os::unix::fs::symlink(&target, dst)
                .map_err(|e| format!("Cannot create link {}: {e}", dst.display()))?;
            created.push(dst.to_path_buf());
        }
        progress.files_done = progress.files_done.saturating_add(1);
        on_progress(progress);
        return Ok(());
    }

    if meta.is_dir() {
        let existed = dst.exists();
        if !existed {
            fs::create_dir_all(dst).map_err(|e| format!("Cannot create {}: {e}", dst.display()))?;
            created.push(dst.to_path_buf());
        }
        let entries =
            fs::read_dir(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Cannot list {}: {e}", src.display()))?;
            copy_tree(
                &entry.path(),
                &dst.join(entry.file_name()),
                sync_files,
                created,
                progress,
                on_progress,
            )?;
        }
        return Ok(());
    }

    if meta.is_file() {
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p).map_err(|e| format!("Cannot create {}: {e}", p.display()))?;
        }
        let expected_len = meta.len();
        let mut reader =
            fs::File::open(src).map_err(|e| format!("Cannot open {}: {e}", src.display()))?;
        let mut writer =
            fs::File::create(dst).map_err(|e| format!("Cannot create {}: {e}", dst.display()))?;
        created.push(dst.to_path_buf());

        let mut buf = [0u8; 64 * 1024];
        let mut copied = 0u64;
        let mut since_report = 0u64;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("Cannot write {}: {e}", dst.display()))?;
            copied += n as u64;
            progress.bytes_done = progress.bytes_done.saturating_add(n as u64);
            since_report += n as u64;
            if since_report >= 512 * 1024 {
                since_report = 0;
                on_progress(progress);
            }
        }
        if sync_files {
            writer
                .sync_all()
                .map_err(|e| format!("Cannot sync {}: {e}", dst.display()))?;
        } else {
            writer
                .flush()
                .map_err(|e| format!("Cannot flush {}: {e}", dst.display()))?;
        }
        drop(writer);

        if copied != expected_len {
            return Err(format!(
                "Incomplete copy for {} (copied {copied} of {expected_len} bytes).",
                src.display()
            ));
        }
        let _ = fs::set_permissions(dst, meta.permissions());
        progress.files_done = progress.files_done.saturating_add(1);
        on_progress(progress);
    }

    Ok(())
}

fn rollback_transfer(
    renamed: &[(PathBuf, PathBuf)],
    copied_dests: &[PathBuf],
    remove_new_root: bool,
    new_root: &Path,
) {
    // Delete copied destinations in reverse creation order (children before parents).
    for path in copied_dests.iter().rev() {
        let _ = remove_tree_force(path);
    }
    // Move renamed top-level entries back to their original locations.
    for (src, dst) in renamed.iter().rev() {
        let _ = fs::rename(dst, src);
    }
    if remove_new_root {
        let _ = fs::remove_dir(new_root);
    }
}

fn remove_tree_force(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        if let Err(e) = fs::remove_file(path) {
            if e.kind() == io::ErrorKind::PermissionDenied {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(path, perms);
                    return fs::remove_file(path);
                }
            }
            return Err(e);
        }
        return Ok(());
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            remove_tree_force(&entry.path())?;
        }
        if let Err(e) = fs::remove_dir(path) {
            if e.kind() == io::ErrorKind::PermissionDenied {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(path, perms);
                    return fs::remove_dir(path);
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Rewrite stored absolute paths inside known JSON state files under `root`
/// whenever those paths pointed inside `old_root`.
fn rewrite_stored_paths(root: &Path, old_root: &Path, new_root: &Path) -> Result<usize, String> {
    let mut total = 0usize;

    // 1. history.json -> books[*].path
    total += rewrite_json_file(&root.join("history.json"), |v| {
        rewrite_array_field(v, &["books"], "path", old_root, new_root)
    })?;

    // 2. duchinese.json -> books[*].path
    total += rewrite_json_file(&root.join("duchinese.json"), |v| {
        rewrite_array_field(v, &["books"], "path", old_root, new_root)
    })?;

    // 3. settings.json -> duchinese.folder
    total += rewrite_json_file(&root.join("settings.json"), |v| {
        rewrite_nested_string(v, &["duchinese", "folder"], old_root, new_root)
    })?;

    // 4. known.json -> lists[*].path and korean.lists[*].path
    total += rewrite_json_file(&root.join("known.json"), |v| {
        let a = rewrite_array_field(v, &["lists"], "path", old_root, new_root);
        let b = rewrite_array_field(v, &["korean", "lists"], "path", old_root, new_root);
        a + b
    })?;

    // 5. jjwxc/novels/*/state.json -> path
    let jjwxc_novels = root.join("jjwxc").join("novels");
    if let Ok(entries) = fs::read_dir(&jjwxc_novels) {
        for entry in entries.flatten() {
            let state_path = entry.path().join("state.json");
            if state_path.is_file() {
                total += rewrite_json_file(&state_path, |v| {
                    rewrite_nested_string(v, &["path"], old_root, new_root)
                })?;
            }
        }
    }

    Ok(total)
}

fn rewrite_json_file(
    path: &Path,
    mutator: impl FnOnce(&mut serde_json::Value) -> usize,
) -> Result<usize, String> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        // Leave unreadable/corrupt files untouched (their own loaders handle them).
        return Ok(0);
    };
    let changed = mutator(&mut val);
    if changed > 0 {
        let out = serde_json::to_vec_pretty(&val)
            .map_err(|e| format!("Cannot serialize {}: {e}", path.display()))?;
        write_atomic_synced(path, &out)?;
    }
    Ok(changed)
}

fn rewrite_array_field(
    root: &mut serde_json::Value,
    array_path: &[&str],
    field: &str,
    old_root: &Path,
    new_root: &Path,
) -> usize {
    let mut cur = root;
    for &key in array_path {
        let Some(next) = cur.get_mut(key) else {
            return 0;
        };
        cur = next;
    }
    let Some(arr) = cur.as_array_mut() else {
        return 0;
    };
    let mut changed = 0usize;
    for item in arr {
        if let Some(slot) = item.get_mut(field)
            && let Some(raw) = slot.as_str()
            && let Some(updated) = replace_path_prefix(raw, old_root, new_root)
        {
            *slot = serde_json::Value::String(updated);
            changed += 1;
        }
    }
    changed
}

fn rewrite_nested_string(
    root: &mut serde_json::Value,
    keys: &[&str],
    old_root: &Path,
    new_root: &Path,
) -> usize {
    let mut cur = root;
    for &key in keys {
        let Some(next) = cur.get_mut(key) else {
            return 0;
        };
        cur = next;
    }
    if let Some(raw) = cur.as_str()
        && let Some(updated) = replace_path_prefix(raw, old_root, new_root)
    {
        *cur = serde_json::Value::String(updated);
        return 1;
    }
    0
}

fn replace_path_prefix(raw: &str, old_root: &Path, new_root: &Path) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let rel = strip_prefix_compat(Path::new(raw), old_root)?;
    let replaced = if rel.as_os_str().is_empty() {
        new_root.to_path_buf()
    } else {
        new_root.join(rel)
    };
    Some(replaced.to_string_lossy().into_owned())
}

fn write_atomic_synced(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    }
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let write_res = (|| -> io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Cannot write {}: {e}", tmp.display()));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Cannot save {}: {e}", path.display())
    })?;
    sync_parent_dir(path);
    Ok(())
}

fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn normalize_path(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn component_eq(a: Component<'_>, b: Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    } else {
        a == b
    }
}

fn strip_prefix_compat(path: &Path, prefix: &Path) -> Option<PathBuf> {
    let p = normalize_path(path);
    let pre = normalize_path(prefix);
    let mut p_it = p.components();
    for c in pre.components() {
        let next = p_it.next()?;
        if !component_eq(next, c) {
            return None;
        }
    }
    let mut rel = PathBuf::new();
    for c in p_it {
        rel.push(c.as_os_str());
    }
    Some(rel)
}

/// Compare two paths for equality (case-insensitively on Windows), also
/// resolving canonical paths when both exist.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let na = normalize_path(a);
    let nb = normalize_path(b);
    if na.components().count() == nb.components().count()
        && na
            .components()
            .zip(nb.components())
            .all(|(x, y)| component_eq(x, y))
    {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(&na), fs::canonicalize(&nb)) {
        return ca == cb;
    }
    false
}

fn is_same_or_descendant(parent: &Path, candidate: &Path) -> bool {
    if strip_prefix_compat(candidate, parent).is_some() {
        return true;
    }
    if let (Ok(cp), Ok(cc)) = (fs::canonicalize(parent), fs::canonicalize(candidate)) {
        return cc.starts_with(&cp);
    }
    false
}

fn likely_same_volume(src: &Path, dst: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dst_existing = existing_ancestor(dst);
        if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst_existing)) {
            return sm.dev() == dm.dev();
        }
        false
    }
    #[cfg(windows)]
    {
        let ns = normalize_path(src);
        let nd = normalize_path(dst);
        match (ns.components().next(), nd.components().next()) {
            (Some(Component::Prefix(a)), Some(Component::Prefix(b))) => a
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
            _ => false,
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (src, dst);
        false
    }
}

#[cfg(unix)]
fn existing_ancestor(path: &Path) -> &Path {
    let mut cur = path;
    while !cur.exists() {
        match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() => cur = p,
            _ => break,
        }
    }
    cur
}

fn is_cross_device(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_NOT_SAME_DEVICE (17)
        if err.raw_os_error() == Some(17) {
            return true;
        }
    }
    #[cfg(unix)]
    {
        // EXDEV (18 on both Linux and macOS)
        if err.raw_os_error() == Some(18) {
            return true;
        }
    }
    false
}

fn format_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else {
        format!("{:.0} MB", (bytes as f64 / MIB).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_sandbox(tag: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!("hanstat-datadir-{tag}-"))
            .tempdir()
            .unwrap()
    }

    #[test]
    fn pointer_round_trip_and_default_filtering() {
        let tmp = temp_sandbox("ptr");
        let default_app = tmp.path().join("default_hanstat");
        let custom = tmp.path().join("custom_hanstat");
        fs::create_dir_all(&default_app).unwrap();

        assert_eq!(read_pointer_in(&default_app), None);

        write_pointer_in(&default_app, Some(&custom)).unwrap();
        assert_eq!(read_pointer_in(&default_app), Some(normalize_path(&custom)));

        // Writing default_app as pointer is ignored on read.
        write_pointer_in(&default_app, Some(&default_app)).unwrap();
        assert_eq!(read_pointer_in(&default_app), None);

        // Clearing removes the pointer file.
        write_pointer_in(&default_app, Some(&custom)).unwrap();
        write_pointer_in(&default_app, None).unwrap();
        assert!(!default_app.join(POINTER_FILE).exists());
        assert_eq!(read_pointer_in(&default_app), None);
    }

    #[test]
    fn migrate_moves_files_rewrites_paths_and_resets_to_default() {
        let tmp = temp_sandbox("move");
        let default_app = tmp.path().join("default_hanstat");
        let custom_app = tmp.path().join("custom_hanstat");
        fs::create_dir_all(default_app.join("books").join("0123456789abcdef")).unwrap();
        fs::create_dir_all(default_app.join("jjwxc").join("novels").join("42")).unwrap();
        fs::create_dir_all(default_app.join("models").join("ltp")).unwrap();

        let book_old = default_app
            .join("books")
            .join("0123456789abcdef")
            .join("test.epub");
        fs::write(&book_old, b"fake epub bytes").unwrap();
        let outside_book = tmp.path().join("outside.txt");
        fs::write(&outside_book, b"outside").unwrap();

        let history_json = serde_json::json!({
            "format": 1,
            "extra_future_field": true,
            "books": [
                { "id": "abc", "path": book_old.to_string_lossy() },
                { "id": "ext", "path": outside_book.to_string_lossy() }
            ]
        });
        fs::write(
            default_app.join("history.json"),
            serde_json::to_vec_pretty(&history_json).unwrap(),
        )
        .unwrap();

        let du_old = default_app.join("DuChinese books").join("story.epub");
        let duchinese_json = serde_json::json!({
            "books": [{ "path": du_old.to_string_lossy() }]
        });
        fs::write(
            default_app.join("duchinese.json"),
            serde_json::to_vec_pretty(&duchinese_json).unwrap(),
        )
        .unwrap();

        let settings_json = serde_json::json!({
            "vsync": true,
            "duchinese": { "folder": default_app.join("DuChinese books").to_string_lossy() }
        });
        fs::write(
            default_app.join("settings.json"),
            serde_json::to_vec_pretty(&settings_json).unwrap(),
        )
        .unwrap();

        let known_json = serde_json::json!({
            "lists": [{ "name": "l1", "path": default_app.join("wordlists").join("a.txt").to_string_lossy() }],
            "korean": {
                "lists": [{ "name": "k1", "path": default_app.join("wordlists").join("k.txt").to_string_lossy() }]
            }
        });
        fs::write(
            default_app.join("known.json"),
            serde_json::to_vec_pretty(&known_json).unwrap(),
        )
        .unwrap();

        let jjwxc_state = serde_json::json!({
            "novel_id": "42",
            "path": default_app.join("JJWXC books").join("n.epub").to_string_lossy()
        });
        fs::write(
            default_app
                .join("jjwxc")
                .join("novels")
                .join("42")
                .join("state.json"),
            serde_json::to_vec_pretty(&jjwxc_state).unwrap(),
        )
        .unwrap();

        fs::write(
            default_app.join("models").join("ltp").join("m.bin"),
            b"123456",
        )
        .unwrap();
        fs::write(default_app.join("font-scan-cache-v2.json"), b"{}").unwrap();

        // Move default -> custom.
        let res = migrate_between(
            &default_app,
            &default_app,
            &default_app,
            &default_app,
            &custom_app,
            |_| {},
        )
        .unwrap();
        assert!(res.is_custom);
        assert_eq!(res.rewritten_paths, 6);
        assert!(res.cleanup_warnings.is_empty());

        // Pointer stays in default_app; data is in custom_app.
        assert_eq!(
            read_pointer_in(&default_app),
            Some(normalize_path(&custom_app))
        );
        assert!(!default_app.join("history.json").exists());
        assert!(!default_app.join("books").exists());
        assert!(
            custom_app
                .join("books")
                .join("0123456789abcdef")
                .join("test.epub")
                .is_file()
        );
        assert!(
            custom_app
                .join("models")
                .join("ltp")
                .join("m.bin")
                .is_file()
        );
        assert!(!custom_app.join("font-scan-cache-v2.json").exists());

        // Verify rewritten paths & preserved unknown fields.
        let hist: serde_json::Value =
            serde_json::from_slice(&fs::read(custom_app.join("history.json")).unwrap()).unwrap();
        assert_eq!(hist["extra_future_field"], true);
        let expected_book = custom_app
            .join("books")
            .join("0123456789abcdef")
            .join("test.epub");
        assert_eq!(
            hist["books"][0]["path"].as_str().unwrap(),
            expected_book.to_string_lossy()
        );
        assert_eq!(
            hist["books"][1]["path"].as_str().unwrap(),
            outside_book.to_string_lossy()
        );

        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(custom_app.join("settings.json")).unwrap()).unwrap();
        assert_eq!(
            settings["duchinese"]["folder"].as_str().unwrap(),
            custom_app.join("DuChinese books").to_string_lossy()
        );

        // Now reset custom -> default.
        let res2 = migrate_between(
            &default_app,
            &default_app,
            &custom_app,
            &custom_app,
            &default_app,
            |_| {},
        )
        .unwrap();
        assert!(!res2.is_custom);
        assert_eq!(res2.rewritten_paths, 6);
        assert!(!default_app.join(POINTER_FILE).exists());
        assert!(book_old.is_file());
        assert!(!custom_app.exists());

        let hist2: serde_json::Value =
            serde_json::from_slice(&fs::read(default_app.join("history.json")).unwrap()).unwrap();
        assert_eq!(
            hist2["books"][0]["path"].as_str().unwrap(),
            book_old.to_string_lossy()
        );
    }

    #[test]
    fn migrate_rejects_same_nested_parent_and_nonempty_targets() {
        let tmp = temp_sandbox("validate");
        let default_app = tmp.path().join("hanstat");
        fs::create_dir_all(&default_app).unwrap();
        fs::write(default_app.join("settings.json"), b"{}").unwrap();

        // Same directory.
        assert!(
            migrate_between(
                &default_app,
                &default_app,
                &default_app,
                &default_app,
                &default_app,
                |_| {}
            )
            .is_err()
        );

        // Nested child directory.
        let child = default_app.join("sub");
        assert!(
            migrate_between(
                &default_app,
                &default_app,
                &default_app,
                &default_app,
                &child,
                |_| {}
            )
            .is_err()
        );

        // Parent directory.
        assert!(
            migrate_between(
                &default_app,
                &default_app,
                &default_app,
                &default_app,
                tmp.path(),
                |_| {}
            )
            .is_err()
        );

        // Non-empty directory.
        let nonempty = tmp.path().join("other");
        fs::create_dir_all(&nonempty).unwrap();
        fs::write(nonempty.join("unrelated.txt"), b"keep me").unwrap();
        assert!(
            migrate_between(
                &default_app,
                &default_app,
                &default_app,
                &default_app,
                &nonempty,
                |_| {}
            )
            .is_err()
        );
        // Unrelated file untouched, original data untouched.
        assert!(nonempty.join("unrelated.txt").is_file());
        assert!(default_app.join("settings.json").is_file());
    }

    #[test]
    fn linux_split_cache_merges_into_custom_and_splits_back_on_reset() {
        let tmp = temp_sandbox("linux");
        let def_app = tmp.path().join("share").join("hanstat");
        let def_cache = tmp.path().join("cache").join("hanstat");
        let custom = tmp.path().join("bigdrive").join("hanstat");
        fs::create_dir_all(&def_app).unwrap();
        fs::create_dir_all(def_cache.join("models").join("ltp")).unwrap();
        fs::create_dir_all(def_cache.join("tts").join("book1")).unwrap();
        fs::write(def_app.join("settings.json"), b"{}").unwrap();
        fs::write(def_cache.join("models").join("ltp").join("m.bin"), b"model").unwrap();
        fs::write(def_cache.join("tts").join("book1").join("0.opus"), b"audio").unwrap();

        let res =
            migrate_between(&def_app, &def_cache, &def_app, &def_cache, &custom, |_| {}).unwrap();
        assert!(res.is_custom);
        assert!(custom.join("settings.json").is_file());
        assert!(custom.join("models").join("ltp").join("m.bin").is_file());
        assert!(custom.join("tts").join("book1").join("0.opus").is_file());
        assert!(!def_cache.exists());

        // Reset back to default: cache subdirs return to def_cache, app files to def_app.
        let res2 =
            migrate_between(&def_app, &def_cache, &custom, &custom, &def_app, |_| {}).unwrap();
        assert!(!res2.is_custom);
        assert!(def_app.join("settings.json").is_file());
        assert!(def_cache.join("models").join("ltp").join("m.bin").is_file());
        assert!(def_cache.join("tts").join("book1").join("0.opus").is_file());
        assert!(!def_app.join("models").exists());
        assert!(!custom.exists());
    }

    #[test]
    fn copy_tree_reports_progress_and_cleans_up_readonly_files() {
        let tmp = temp_sandbox("copy");
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("nested")).unwrap();
        let ro_file = src.join("nested").join("locked.bin");
        let payload = vec![42u8; 1024 * 64 + 17];
        fs::write(&ro_file, &payload).unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        let mut progress = MoveProgress {
            phase: MovePhase::Moving,
            files_total: 1,
            bytes_total: payload.len() as u64,
            ..MoveProgress::default()
        };
        let mut created = Vec::new();
        let reports = std::cell::Cell::new(0usize);
        copy_tree(&src, &dst, true, &mut created, &mut progress, &|_| {
            reports.set(reports.get() + 1);
        })
        .unwrap();

        assert!(reports.get() >= 1);
        assert_eq!(progress.files_done, 1);
        assert_eq!(progress.bytes_done, payload.len() as u64);
        assert_eq!(
            fs::read(dst.join("nested").join("locked.bin")).unwrap(),
            payload
        );

        // Cleaning up read-only files works on Windows and Unix.
        remove_tree_force(&src).unwrap();
        assert!(!src.exists());
        remove_tree_force(&dst).unwrap();
        assert!(!dst.exists());
    }

    #[test]
    fn recovery_completes_interrupted_same_volume_rename() {
        let tmp = temp_sandbox("recover-rename");
        let default_app = tmp.path().join("default_hanstat");
        let custom_app = tmp.path().join("custom_hanstat");
        fs::create_dir_all(&default_app).unwrap();
        fs::create_dir_all(&custom_app).unwrap();

        // Simulate crash halfway through a same-volume rename:
        // `books/` already moved to custom_app, `history.json` still in default_app,
        // and `data-dir.json` not written yet.
        fs::create_dir_all(custom_app.join("books").join("0123456789abcdef")).unwrap();
        fs::write(
            custom_app
                .join("books")
                .join("0123456789abcdef")
                .join("b.epub"),
            b"epub",
        )
        .unwrap();
        let old_book = default_app
            .join("books")
            .join("0123456789abcdef")
            .join("b.epub");
        fs::write(
            default_app.join("history.json"),
            serde_json::to_vec(&serde_json::json!({
                "books": [{ "id": "1", "path": old_book.to_string_lossy() }]
            }))
            .unwrap(),
        )
        .unwrap();
        write_journal_in(
            &default_app,
            &MigrationJournal {
                old_app: default_app.clone(),
                old_cache: default_app.clone(),
                new_app: custom_app.clone(),
                new_cache: custom_app.clone(),
                to_default: false,
                mode: TransferMode::Rename,
                phase: JournalPhase::Transferring,
                created_new_app: true,
            },
        )
        .unwrap();

        recover_pending_migration_in(&default_app);

        assert!(!default_app.join(MIGRATION_JOURNAL).exists());
        assert_eq!(
            read_pointer_in(&default_app),
            Some(normalize_path(&custom_app))
        );
        assert!(!default_app.join("history.json").exists());
        let hist: serde_json::Value =
            serde_json::from_slice(&fs::read(custom_app.join("history.json")).unwrap()).unwrap();
        assert_eq!(
            hist["books"][0]["path"].as_str().unwrap(),
            custom_app
                .join("books")
                .join("0123456789abcdef")
                .join("b.epub")
                .to_string_lossy()
        );
    }

    #[test]
    fn recovery_rolls_back_interrupted_copy_before_pointer_flip() {
        let tmp = temp_sandbox("recover-copy-rollback");
        let default_app = tmp.path().join("default_hanstat");
        let custom_app = tmp.path().join("custom_hanstat");
        fs::create_dir_all(&default_app).unwrap();
        fs::create_dir_all(&custom_app).unwrap();

        // Simulate crash mid-copy: original untouched, partial copy in custom_app,
        // pointer not yet written.
        fs::write(default_app.join("settings.json"), b"{\"vsync\":true}").unwrap();
        fs::write(custom_app.join("partial.bin"), b"half").unwrap();
        write_journal_in(
            &default_app,
            &MigrationJournal {
                old_app: default_app.clone(),
                old_cache: default_app.clone(),
                new_app: custom_app.clone(),
                new_cache: custom_app.clone(),
                to_default: false,
                mode: TransferMode::Copy,
                phase: JournalPhase::Transferring,
                created_new_app: true,
            },
        )
        .unwrap();

        recover_pending_migration_in(&default_app);

        assert!(!default_app.join(MIGRATION_JOURNAL).exists());
        assert_eq!(read_pointer_in(&default_app), None);
        assert!(default_app.join("settings.json").is_file());
        assert!(!custom_app.exists());
    }

    #[test]
    fn recovery_finishes_cleanup_when_crash_happens_after_pointer_flip() {
        let tmp = temp_sandbox("recover-copy-cleanup");
        let default_app = tmp.path().join("default_hanstat");
        let custom_app = tmp.path().join("custom_hanstat");
        fs::create_dir_all(&default_app).unwrap();
        fs::create_dir_all(&custom_app).unwrap();

        // Simulate crash right after pointer flipped (even BEFORE journal phase
        // updated to CleaningUp!): new_app is live, old copy still in default_app.
        fs::write(default_app.join("settings.json"), b"{\"vsync\":true}").unwrap();
        fs::write(custom_app.join("settings.json"), b"{\"vsync\":true}").unwrap();
        write_pointer_in(&default_app, Some(&custom_app)).unwrap();
        write_journal_in(
            &default_app,
            &MigrationJournal {
                old_app: default_app.clone(),
                old_cache: default_app.clone(),
                new_app: custom_app.clone(),
                new_cache: custom_app.clone(),
                to_default: false,
                mode: TransferMode::Copy,
                phase: JournalPhase::Transferring,
                created_new_app: false,
            },
        )
        .unwrap();

        recover_pending_migration_in(&default_app);

        assert!(!default_app.join(MIGRATION_JOURNAL).exists());
        assert_eq!(
            read_pointer_in(&default_app),
            Some(normalize_path(&custom_app))
        );
        assert!(!default_app.join("settings.json").exists());
        assert!(custom_app.join("settings.json").is_file());
    }
}

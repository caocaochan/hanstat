//! The dictionaries' folders: putting an import or update in place (a swap
//! that is rolled back if any step fails), cleaning up after a crash, finding
//! a dictionary already installed, deleting.
//!
//! A dictionary's folder is only ever replaced whole: the new one is
//! written to `.tmp-<id>`, the old one renamed to `.old-<id>`, the new one
//! renamed in, and the old one deleted. The lookup worker must have dropped
//! the old one's maps first (Windows can't rename or delete a mapped file).

use super::format::{self, Entry, Manifest, Meta};
use super::import::Index;
use hanstat_reading_core::lang::Lang;
use std::path::{Path, PathBuf};

/// Enabled frequency dictionaries of a language, as (id, title).
pub fn rank_lists(root: &Path, lang: Lang) -> Vec<(String, String)> {
    list(root)
        .into_iter()
        .filter_map(|(entry, meta)| {
            let m = meta.filter(|m| entry.enabled && m.has_freq())?;
            (resolved_lang(root, &entry, &m, None) == lang).then_some((entry.id, m.title))
        })
        .collect()
}
/// One of them as a list file: its title, how to read the numbers, its text.
pub fn rank_list(root: &Path, id: &str) -> Result<(String, &'static str, String), String> {
    if !list(root).iter().any(|(e, _)| e.id == id) {
        return Err("This dictionary is no longer installed.".into());
    }
    let s = super::store::Store::open(&root.join(id))?;
    let numbers = match s.meta.frequency_mode.as_deref() {
        Some("rank-based") => "Ranks",
        Some("occurrence-based") => "Counts",
        _ => "Detect",
    };
    Ok((s.meta.title.clone(), numbers, s.ranks()))
}

pub fn tmp_dir(root: &Path, id: &str) -> PathBuf {
    root.join(format!(".tmp-{id}"))
}

pub fn old_dir(root: &Path, id: &str) -> PathBuf {
    root.join(format!(".old-{id}"))
}

pub fn download_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!(".download-{id}.zip"))
}

/// The failure points of [`swap`], for tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fail {
    MoveOld,
    MoveNew,
}

fn rename_path(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Put `.tmp-<id>` in place as `<id>`. If any step fails, the old folder is
/// back where it was and the error is returned.
pub fn swap(root: &Path, id: &str) -> Result<(), String> {
    swap_impl(root, id, rename_path, rename_path)
}

#[cfg(test)]
fn swap_with(root: &Path, id: &str, fail: Fail) -> Result<(), String> {
    fn fail_rename(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("test failure"))
    }
    match fail {
        Fail::MoveOld => swap_impl(root, id, fail_rename, rename_path),
        Fail::MoveNew => swap_impl(root, id, rename_path, fail_rename),
    }
}

fn swap_impl(
    root: &Path,
    id: &str,
    move_old: fn(&Path, &Path) -> std::io::Result<()>,
    move_new: fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let (cur, tmp, old) = (root.join(id), tmp_dir(root, id), old_dir(root, id));
    if !tmp.join(format::META).exists() {
        return Err(format!(
            "{}: the new dictionary is incomplete",
            tmp.display()
        ));
    }
    let _ = std::fs::remove_dir_all(&old);
    let had_old = cur.exists();
    if had_old {
        move_old(&cur, &old).map_err(|e| format!("{}: {e}", cur.display()))?;
    }
    if let Err(e) = move_new(&tmp, &cur) {
        if had_old {
            let _ = std::fs::rename(&old, &cur);
        }
        return Err(format!("{}: {e}", cur.display()));
    }
    if had_old {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

/// After a crash: put back a dictionary left as `.old-<id>` with no `<id>`,
/// and delete unfinished imports and downloads.
pub fn recover(root: &Path) {
    let Ok(dir) = std::fs::read_dir(root) else {
        return;
    };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if let Some(id) = name.strip_prefix(".old-") {
            if root.join(id).join(format::META).exists() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_dir_all(root.join(id));
                let _ = std::fs::rename(&p, root.join(id));
            }
        } else if name.starts_with(".tmp-") {
            let _ = std::fs::remove_dir_all(&p);
        } else if name.starts_with(".download-") || name.starts_with(".import-") {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// The dictionaries with their metadata (`None`: unreadable or from another
/// format version).
pub fn list(root: &Path) -> Vec<(Entry, Option<Meta>)> {
    Manifest::load(root)
        .dicts
        .into_iter()
        .map(|e| {
            let m = read_meta(&root.join(&e.id));
            (e, m)
        })
        .collect()
}

pub fn read_meta(dir: &Path) -> Option<Meta> {
    serde_json::from_slice(&std::fs::read(dir.join(format::META)).ok()?).ok()
}

/// An installed dictionary the zip `index` would replace: the same update
/// URLs, or else the same title.
pub fn existing(root: &Path, index: &Index) -> Option<String> {
    let list = list(root);
    if let Some(u) = &index.update
        && let Some((e, _)) = list.iter().find(|(_, m)| {
            m.as_ref()
                .and_then(|m| m.update.as_ref())
                .is_some_and(|mu| mu.index_url == u.index_url || mu.download_url == u.download_url)
        })
    {
        return Some(e.id.clone());
    }
    list.iter()
        .find(|(_, m)| m.as_ref().is_some_and(|m| m.title == index.title))
        .map(|(e, _)| e.id.clone())
}

/// Changes to the list go through here, one at a time (imports and updates
/// finish on another thread than the window's).
static MANIFEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Change the list and save it.
pub fn edit_manifest(root: &Path, f: impl FnOnce(&mut Manifest)) -> Result<(), String> {
    let _g = MANIFEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = Manifest::load(root);
    f(&mut m);
    m.save(root)
}

/// Add `id` to the end of the list (enabled), or keep its place if it is there.
pub fn add_to_manifest(root: &Path, id: &str) -> Result<(), String> {
    edit_manifest(root, |m| {
        if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
            // A new revision: the last check's result no longer applies.
            d.check = None;
        } else {
            m.dicts.push(Entry {
                id: id.to_owned(),
                enabled: true,
                check: None,
                collapsed: false,
                lang: None,
            });
        }
    })
}

/// Remove `id`'s folder and its place in the list. Its maps must be dropped.
pub fn delete(root: &Path, id: &str) -> Result<(), String> {
    let dir = root.join(id);
    if dir.exists() {
        // Renamed first, so a failed delete never leaves half a dictionary in use.
        let old = old_dir(root, id);
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&dir, &old).map_err(|e| format!("{}: {e}", dir.display()))?;
        let _ = std::fs::remove_dir_all(&old);
    }
    edit_manifest(root, |m| m.dicts.retain(|d| d.id != id))
}

/// Import `zip` and put it in place: as dictionary `replace` (a new
/// revision keeps its id, place and on/off state), else as the one installed
/// from the same source ([`existing`]), else as a new one at the end of the
/// list. `unload` runs just before the swap and must drop every map of the
/// id it is given (Windows can't replace a mapped file). Returns the id and
/// the dictionary's [`Meta`].
pub fn install(
    root: &Path,
    zip: &Path,
    replace: Option<&str>,
    progress: &super::import::Progress,
    cancel: &std::sync::atomic::AtomicBool,
    unload: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(String, Meta), String> {
    let index = super::import::read_index(zip)?;
    install_with(root, &index, replace, unload, |tmp| {
        super::import::import(zip, tmp, progress, cancel)
    })
}

/// Like [`install`], reading from an in-memory or memory-mapped zip slice
/// instead of opening a path (used on Android where a `ParcelFileDescriptor`
/// cannot be re-opened via `/proc/self/fd/N` under scoped storage / SELinux).
pub fn install_bytes(
    root: &Path,
    zip_bytes: &[u8],
    label: &str,
    replace: Option<&str>,
    progress: &super::import::Progress,
    cancel: &std::sync::atomic::AtomicBool,
    unload: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(String, Meta), String> {
    let index = super::import::read_index_bytes(zip_bytes, label)?;
    install_with(root, &index, replace, unload, |tmp| {
        super::import::import_bytes(zip_bytes, label, tmp, progress, cancel)
    })
}

fn install_with(
    root: &Path,
    index: &Index,
    replace: Option<&str>,
    unload: impl FnOnce(&str) -> Result<(), String>,
    run_import: impl FnOnce(&Path) -> Result<Meta, String>,
) -> Result<(String, Meta), String> {
    let id = replace
        .map(str::to_owned)
        .or_else(|| existing(root, index))
        .unwrap_or_else(format::new_id);
    let tmp = tmp_dir(root, &id);
    let mut meta = match run_import(&tmp) {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    let placed = unload(&id)
        .and_then(|_| swap(root, &id))
        .and_then(|_| add_to_manifest(root, &id));
    if let Err(e) = placed {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    if let Some(override_lang) = Manifest::load(root)
        .dicts
        .into_iter()
        .find(|d| d.id == id)
        .and_then(|d| d.lang)
        && meta.terms > 0
        && ((override_lang == Lang::Ja && !meta.by_reading)
            || (override_lang.is_latin() && !meta.latin_keys))
    {
        super::import::rebuild_term_index(&root.join(&id), &mut meta, override_lang)?;
    }
    Ok((id, meta))
}

/// Free bytes on the disk holding `path` (`None` where unknown).
pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut p = path.to_path_buf();
        while !p.exists() {
            p = p.parent()?.to_path_buf();
        }
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // Safety: a NUL-terminated path and a valid out pointer.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(free)
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut p = path.to_path_buf();
        while !p.exists() {
            p = p.parent()?.to_path_buf();
        }
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
        // Safety: a NUL-terminated path and a zeroed out struct.
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::statvfs(c.as_ptr(), &mut s) };
        (ok == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    {
        let _ = path;
        None
    }
}

/// Room needed to install a dictionary from a zip of `zip_bytes`: the zip,
/// the imported files (measured at about 2.5 times the zip; 3 allowed) and
/// a 1 GB margin.
pub fn space_needed(zip_bytes: u64) -> u64 {
    zip_bytes * 4 + (1 << 30)
}

/// Persist a dictionary's collapsed state in `dictionaries.json`.
pub fn set_collapsed(root: &Path, id: &str, collapsed: bool) -> Result<(), String> {
    edit_manifest(root, |m| {
        if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
            d.collapsed = collapsed;
        }
    })
}

/// The effective language of a dictionary, consistently shared by desktop and
/// Android (enabled and disabled dictionaries alike):
/// 1. User manual override (`entry.lang`)
/// 2. Declared `index.json` `sourceLanguage` (`meta.declared_lang()`)
/// 3. Already-loaded `Store` language (`loaded_lang`)
/// 4. Import-time detected language (`meta.detected_lang`)
/// 5. Fast on-disk sample + title detection for legacy dictionaries (`store::guess_lang_at_dir`)
pub fn resolved_lang(root: &Path, entry: &Entry, meta: &Meta, loaded_lang: Option<Lang>) -> Lang {
    if let Some(lang) = entry.lang {
        return lang;
    }
    if let Some(lang) = meta.declared_lang() {
        return lang;
    }
    if let Some(lang) = loaded_lang {
        return lang;
    }
    if let Some(lang) = meta.detected_lang {
        return lang;
    }
    super::store::guess_lang_at_dir(&root.join(&entry.id), meta)
}

/// Set (or clear with `None` to return to automatic detection) a dictionary's
/// manual language override in `dictionaries.json`.
///
/// When moving a term dictionary into Japanese (without `by_reading`) or into a
/// Latin language (without `latin_keys`), drops active maps via `unload` and
/// rebuilds `keys.idx` + `keys.bloom` from `terms.bin` so reading and
/// case-folded lookups work immediately without re-importing the original zip.
pub fn set_language(
    root: &Path,
    id: &str,
    lang: Option<Lang>,
    unload: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    let mut found = false;
    edit_manifest(root, |m| {
        if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
            d.lang = lang;
            found = true;
        }
    })?;
    if !found {
        return Ok(());
    }
    let dir = root.join(id);
    let Some(mut meta) = read_meta(&dir) else {
        return Ok(());
    };
    let target = lang.unwrap_or_else(|| {
        meta.declared_lang()
            .or(meta.detected_lang)
            .unwrap_or_else(|| super::store::guess_lang_at_dir(&dir, &meta))
    });
    let need_reindex = meta.terms > 0
        && ((target == Lang::Ja && !meta.by_reading) || (target.is_latin() && !meta.latin_keys));
    if need_reindex {
        unload(id)?;
        super::import::rebuild_term_index(&dir, &mut meta, target)?;
    }
    Ok(())
}

/// Apply synced dictionary order and/or enabled flags independently, matching
/// titles ignoring trailing `[revision]` suffixes.
pub fn apply_synced_config(
    root: &Path,
    ordered_titles: &[String],
    enabled_titles: Option<&[String]>,
    apply_order: bool,
    apply_enabled: bool,
) -> Result<bool, String> {
    if !apply_order && !apply_enabled {
        return Ok(false);
    }
    let cfg = hanstat_reading_core::lan::DictionaryConfig {
        ordered_titles: ordered_titles.to_vec(),
        enabled_titles: enabled_titles.map(|s| s.to_vec()).unwrap_or_default(),
    };
    let titles: std::collections::HashMap<String, String> = list(root)
        .into_iter()
        .filter_map(|(e, m)| m.map(|m| (e.id, m.title)))
        .collect();
    let mut changed = false;
    edit_manifest(root, |m| {
        let title = |id: &str| titles.get(id).map(String::as_str).unwrap_or("");
        if apply_order && !cfg.ordered_titles.is_empty() {
            let old_ids: Vec<String> = m.dicts.iter().map(|d| d.id.clone()).collect();
            let mut indexed: Vec<(usize, Entry)> = m.dicts.drain(..).enumerate().collect();
            indexed
                .sort_by_key(|(orig, d)| (cfg.rank_of(title(&d.id)).unwrap_or(usize::MAX), *orig));
            m.dicts = indexed.into_iter().map(|(_, d)| d).collect();
            let new_ids: Vec<String> = m.dicts.iter().map(|d| d.id.clone()).collect();
            if new_ids != old_ids {
                changed = true;
            }
        }
        if apply_enabled {
            for d in &mut m.dicts {
                if let Some(on) = cfg.enabled_of(title(&d.id))
                    && d.enabled != on
                {
                    d.enabled = on;
                    changed = true;
                }
            }
        }
    })?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn fake_dict(dir: &Path, title: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let m = Meta {
            version: format::VERSION,
            title: title.into(),
            ..Default::default()
        };
        std::fs::write(dir.join(format::META), serde_json::to_vec(&m).unwrap()).unwrap();
    }

    fn title(dir: &Path) -> String {
        read_meta(dir).unwrap().title
    }

    #[test]
    fn swap_replaces_and_rolls_back() {
        let root = temp_dir("swap");
        fake_dict(&root.join("a"), "old");
        // Each failure leaves the old one in place.
        for fail in [Fail::MoveOld, Fail::MoveNew] {
            fake_dict(&tmp_dir(&root, "a"), "new");
            assert!(swap_with(&root, "a", fail).is_err(), "{fail:?}");
            assert_eq!(title(&root.join("a")), "old", "{fail:?}");
            assert!(!old_dir(&root, "a").exists(), "{fail:?}");
        }
        fake_dict(&tmp_dir(&root, "a"), "new");
        swap(&root, "a").unwrap();
        assert_eq!(title(&root.join("a")), "new");
        assert!(!tmp_dir(&root, "a").exists() && !old_dir(&root, "a").exists());
        // A first install has nothing to move away.
        fake_dict(&tmp_dir(&root, "b"), "first");
        swap(&root, "b").unwrap();
        assert_eq!(title(&root.join("b")), "first");
        // An incomplete import is never swapped in.
        std::fs::create_dir_all(tmp_dir(&root, "a")).unwrap();
        assert!(swap(&root, "a").is_err());
        assert_eq!(title(&root.join("a")), "new");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn recovery_after_a_crash() {
        let root = temp_dir("recover");
        // Crashed between moving the old one away and the new one in.
        fake_dict(&old_dir(&root, "a"), "a");
        // Crashed after the new one was in, before the old one was deleted.
        fake_dict(&root.join("b"), "b new");
        fake_dict(&old_dir(&root, "b"), "b old");
        // Unfinished import and download.
        fake_dict(&tmp_dir(&root, "c"), "c");
        std::fs::write(download_path(&root, "d"), b"partial").unwrap();
        std::fs::write(root.join(".import-e.zip"), b"partial").unwrap();
        recover(&root);
        assert_eq!(title(&root.join("a")), "a");
        assert_eq!(title(&root.join("b")), "b new");
        let left: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.iter().all(|n| !n.starts_with('.')), "{left:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn free_space_is_known_here() {
        if cfg!(any(windows, target_os = "linux")) {
            assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        }
    }

    #[test]
    fn unspecified_french_term_and_freq_dicts_auto_detect_and_lookup() {
        use crate::lookup::Engine;
        use crate::testing::make_zip;
        use std::sync::atomic::AtomicBool;

        let root = temp_dir("fr-auto-detect");
        let term_zip = root.join("vicon.zip");
        make_zip(
            &term_zip,
            &[
                (
                    "index.json",
                    br#"{"title":"Vicon_FR-EN","revision":"3_7_2023","format":3}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[
                        ["Maison","","","n",0,["house"],1,""],
                        ["être","","","v",0,["to be"],2,""],
                        ["château","","","n",0,["castle"],3,""],
                        ["l'homme","","","n",0,["the man"],4,""]
                    ]"#
                    .as_bytes(),
                ),
            ],
        );
        let freq_zip = root.join("flelex.zip");
        make_zip(
            &freq_zip,
            &[
                (
                    "index.json",
                    br#"{"title":"FleLex_B","revision":"1","format":3}"#,
                ),
                (
                    "term_meta_bank_1.json",
                    r#"[
                        ["maison","freq",42],
                        ["être","freq",1],
                        ["château","freq",880],
                        ["garçon","freq",310],
                        ["fenêtre","freq",420],
                        ["bibliothèque","freq",950]
                    ]"#
                    .as_bytes(),
                ),
            ],
        );

        let (term_id, term_meta) = install(
            &root,
            &term_zip,
            None,
            &super::super::import::Progress::default(),
            &AtomicBool::new(false),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(term_meta.detected_lang, Some(Lang::Fr));
        assert!(term_meta.latin_keys);

        let (freq_id, freq_meta) = install(
            &root,
            &freq_zip,
            None,
            &super::super::import::Progress::default(),
            &AtomicBool::new(false),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(freq_meta.detected_lang, Some(Lang::Fr));

        let (mut eng, errs) = Engine::load(&root, None);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(
            eng.dicts.iter().find(|d| d.id == term_id).unwrap().lang,
            Lang::Fr
        );
        assert_eq!(
            eng.dicts.iter().find(|d| d.id == freq_id).unwrap().lang,
            Lang::Fr
        );

        // Lowercase query finds capitalized `"Maison"` (latin_keys built at import)
        // and attaches lowercase freq `"maison"` = 42 from FleLex_B!
        let found = eng.lookup_latin_in_context(Lang::Fr, "une maison blanche", 4, 5, true);
        assert_eq!(found.groups.len(), 1);
        assert_eq!(found.groups[0].headword, "Maison");
        assert_eq!(found.groups[0].freqs.len(), 1);
        assert_eq!(found.groups[0].freqs[0].values[0].value, 42);

        // The same dictionary as a frequency list for Progress.
        drop(eng);
        assert_eq!(
            rank_lists(&root, Lang::Fr),
            [(freq_id.clone(), "FleLex_B".to_owned())]
        );
        assert!(rank_lists(&root, Lang::Zh).is_empty());
        let (name, numbers, text) = rank_list(&root, &freq_id).unwrap();
        assert_eq!((name.as_str(), numbers), ("FleLex_B", "Detect"));
        let mut lines = text.lines().collect::<Vec<_>>();
        lines.sort_unstable();
        assert_eq!(lines.len(), 6);
        assert!(lines.contains(&"42\tmaison") && lines.contains(&"1\têtre"));
        assert!(rank_list(&root, "gone").is_err());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn manual_language_override_reindexes_and_survives_update() {
        use crate::lookup::Engine;
        use crate::testing::make_zip;
        use std::sync::atomic::AtomicBool;

        let root = temp_dir("manual-lang-override");
        let zip_v1 = root.join("ambig_v1.zip");
        // Deliberately declare wrong sourceLanguage = "zh" on a German dict
        // so latin_keys is initially false!
        make_zip(
            &zip_v1,
            &[
                (
                    "index.json",
                    br#"{"title":"Custom Dict","revision":"1","format":3,"sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["Haus","","","",0,["house"],1,""]]"#.as_bytes(),
                ),
            ],
        );

        let (id, meta) = install(
            &root,
            &zip_v1,
            None,
            &super::super::import::Progress::default(),
            &AtomicBool::new(false),
            |_| Ok(()),
        )
        .unwrap();
        assert!(!meta.latin_keys);

        // Manually move it to German: rebuilds keys.idx so lowercase "haus" finds "Haus"!
        set_language(&root, &id, Some(Lang::De), |_| Ok(())).unwrap();
        let updated_meta = read_meta(&root.join(&id)).unwrap();
        assert!(updated_meta.latin_keys);

        let (mut eng, errs) = Engine::load(&root, None);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(eng.dicts[0].lang, Lang::De);
        let found = eng.lookup_latin_in_context(Lang::De, "ein haus", 4, 5, true);
        assert_eq!(found.groups.len(), 1);
        assert_eq!(found.groups[0].headword, "Haus");
        drop(eng);

        // Updating the dictionary keeps the manual German override.
        let zip_v2 = root.join("ambig_v2.zip");
        make_zip(
            &zip_v2,
            &[
                (
                    "index.json",
                    br#"{"title":"Custom Dict","revision":"2","format":3,"sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["Haus","","","",0,["house v2"],1,""]]"#.as_bytes(),
                ),
            ],
        );
        install(
            &root,
            &zip_v2,
            Some(&id),
            &super::super::import::Progress::default(),
            &AtomicBool::new(false),
            |_| Ok(()),
        )
        .unwrap();
        let entry = Manifest::load(&root).dicts.into_iter().next().unwrap();
        assert_eq!(entry.lang, Some(Lang::De));

        // Clearing the override returns it to its declared language (Chinese).
        set_language(&root, &id, None, |_| Ok(())).unwrap();
        let entry = Manifest::load(&root).dicts.into_iter().next().unwrap();
        assert_eq!(entry.lang, None);
        let meta = read_meta(&root.join(&id)).unwrap();
        assert_eq!(resolved_lang(&root, &entry, &meta, None), Lang::Zh);

        std::fs::remove_dir_all(&root).ok();
    }
}

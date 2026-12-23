//! Compiled dictionaries sent between devices: listing the ones here, packing
//! one into a stored zip, deciding whether one from another device is new or
//! newer, and putting it in place. Never touches the Yomitan JSON.

use super::format::{self, Meta};
use super::{manage, revision};
use hanstat_reading_core::lan::{AssetOffer, LocalSyncTombstones, SyncTombstones};
use hanstat_reading_core::sync_assets::{
    self, AssetCopy, dict_family, dict_mark_names, dict_slug, mark_kind, takes_copy,
};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// An installed dictionary that can be sent.
#[derive(Clone, Debug)]
pub struct Bundle {
    pub id: String,
    pub dir: PathBuf,
    /// Its file name in sync ([`dict_slug`]).
    pub slug: String,
    pub title: String,
    pub revision: String,
    pub update_url: String,
    /// All its files together.
    pub bytes: u64,
    /// When it was installed, Unix ms.
    pub mtime_ms: u64,
}

impl Bundle {
    pub fn mark_names(&self) -> Vec<String> {
        if self.title.is_empty() {
            vec![self.slug.clone()]
        } else {
            dict_mark_names(&self.title)
        }
    }

    /// An offered one, to compare with: its id is its file name.
    pub fn of_offer(o: &AssetOffer) -> Self {
        Self {
            id: o.name.clone(),
            dir: PathBuf::new(),
            slug: o.name.clone(),
            title: o.title.clone(),
            revision: o.revision.clone(),
            update_url: o.update_url.clone(),
            bytes: o.bytes,
            mtime_ms: o.modified_at,
        }
    }
}

/// A dictionary another device offers. From an older app only `slug` is known.
#[derive(Clone, Debug, Default)]
pub struct Offered {
    pub slug: String,
    pub title: String,
    pub revision: String,
    pub update_url: String,
}

impl From<&AssetOffer> for Offered {
    fn from(o: &AssetOffer) -> Self {
        Self {
            slug: o.name.clone(),
            title: o.title.clone(),
            revision: o.revision.clone(),
            update_url: o.update_url.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    New,
    /// A newer revision of this installed one.
    Replace(String),
    Same,
    /// The one here is newer.
    Older,
}

/// What became of a received dictionary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Placed {
    Installed(String),
    Updated(String),
    /// Already here, in this revision or a newer one.
    Kept,
    /// Made by an app version with another file format.
    OtherFormat,
}

pub fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

/// The files of one dictionary, sorted, with their sizes.
pub fn files(dir: &Path) -> io::Result<Vec<(String, u64)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let meta = e.metadata()?;
        if let Some(name) = e.file_name().to_str()
            && meta.is_file()
            && is_safe_file_name(name)
        {
            out.push((name.to_owned(), meta.len()));
        }
    }
    out.sort();
    Ok(out)
}

/// The installed dictionaries, in the user's order; of two with the same title
/// the first.
pub fn list(root: &Path) -> Vec<Bundle> {
    let mut out: Vec<Bundle> = Vec::new();
    for (e, m) in manage::list(root) {
        let Some(m) = m.filter(|m| m.version == format::VERSION) else {
            continue;
        };
        let title = m.title.trim();
        let slug = dict_slug(title);
        if title.is_empty() || out.iter().any(|b| b.slug == slug) {
            continue;
        }
        let dir = root.join(&e.id);
        let Ok(files) = files(&dir) else { continue };
        out.push(Bundle {
            bytes: files.iter().map(|f| f.1).sum(),
            mtime_ms: sync_assets::mtime_ms(&dir.join(format::META)),
            id: e.id,
            slug,
            title: title.to_owned(),
            revision: m.revision,
            update_url: m.update.map(|u| u.index_url).unwrap_or_default(),
            dir,
        });
    }
    out
}

/// Whether to take an offered dictionary. The same one is found as an import
/// finds it ([`manage::existing`]): the same update address, or else the same
/// title, here without its revision.
pub fn decide(here: &[Bundle], o: &Offered) -> Decision {
    if o.title.is_empty() {
        let known = here
            .iter()
            .any(|b| b.slug == o.slug || b.mark_names().contains(&o.slug));
        return if known { Decision::Same } else { Decision::New };
    }
    let family = dict_family(&o.title).to_lowercase();
    let by_url = || {
        here.iter()
            .find(|b| !b.update_url.is_empty() && b.update_url == o.update_url)
    };
    let by_title = || {
        here.iter()
            .find(|b| b.title.eq_ignore_ascii_case(o.title.trim()))
            .or_else(|| {
                here.iter()
                    .find(|b| dict_family(&b.title).to_lowercase() == family)
            })
    };
    match by_url().or_else(by_title) {
        None => Decision::New,
        Some(b) if revision::is_newer(&b.revision, &o.revision) => Decision::Replace(b.id.clone()),
        Some(b) if revision::is_newer(&o.revision, &b.revision) => Decision::Older,
        Some(_) => Decision::Same,
    }
}

/// Which of `theirs` the device with `ours` should get: missing or newer files
/// that were not deleted since, by `marks` (what this device knows, with the
/// other's marks merged in) and `their_marks` (what the other device sent).
pub fn wanted(
    ours: &[AssetOffer],
    theirs: &[AssetOffer],
    marks: &LocalSyncTombstones,
    their_marks: &SyncTombstones,
) -> Vec<String> {
    let mut dicts: Vec<Bundle> = ours
        .iter()
        .filter(|o| o.kind == "dict_bundle")
        .map(Bundle::of_offer)
        .collect();
    let mut out = Vec::new();
    for o in theirs {
        let (kind, names) = (mark_kind(&o.kind), o.mark_names());
        if marks.is_asset_ignored(kind, &names)
            || marks.is_remote_asset_deleted(kind, &names, o.added_at, Some(their_marks))
        {
            continue;
        }
        let take = if o.kind == "dict_bundle" {
            let take = matches!(
                decide(&dicts, &o.into()),
                Decision::New | Decision::Replace(_)
            );
            if take {
                // A second revision of it in the same offer must be newer still.
                dicts.insert(0, Bundle::of_offer(o));
            }
            take
        } else {
            fn copy(o: &AssetOffer) -> AssetCopy<'_> {
                AssetCopy {
                    bytes: o.bytes,
                    hash: &o.hash,
                    modified_at: o.modified_at,
                }
            }
            let ours = ours
                .iter()
                .find(|m| m.kind == o.kind && m.name.eq_ignore_ascii_case(&o.name));
            takes_copy(ours.map(copy), copy(o))
        };
        if take {
            out.push(o.key());
        }
    }
    out
}

/// Pack a dictionary into `zip_path`, stored without compression.
pub fn pack(dir: &Path, zip_path: &Path, max_bytes: u64) -> Result<u64, String> {
    let files = files(dir).map_err(|e| e.to_string())?;
    if files.iter().map(|f| f.1).sum::<u64>() > max_bytes {
        return Err("The dictionary is too large.".into());
    }
    if let Some(parent) = zip_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = zip_path.with_extension("zip.tmp");
    let write = || -> Result<u64, String> {
        let err = |e: io::Error| e.to_string();
        let mut w = zip::ZipWriter::new(io::BufWriter::new(File::create(&tmp).map_err(err)?));
        for (name, bytes) in &files {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                // The same bytes each time: an upload can go on after a break.
                .last_modified_time(zip::DateTime::default())
                .large_file(*bytes >= u32::MAX as u64);
            w.start_file(name.as_str(), opts)
                .map_err(|e| e.to_string())?;
            io::copy(&mut File::open(dir.join(name)).map_err(err)?, &mut w).map_err(err)?;
        }
        w.finish()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(err)?;
        let len = std::fs::metadata(&tmp).map_err(err)?.len();
        if len > max_bytes {
            return Err("The dictionary is too large.".into());
        }
        let _ = std::fs::remove_file(zip_path);
        std::fs::rename(&tmp, zip_path).map_err(err)?;
        Ok(len)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// What a packed dictionary is, and its format's version.
pub fn read_zip_meta(zip: impl Read + io::Seek) -> Option<(u32, Offered)> {
    let mut archive = zip::ZipArchive::new(zip).ok()?;
    let meta = archive.by_name(format::META).ok()?.take(4 << 20);
    let meta: Meta = serde_json::from_reader(io::BufReader::new(meta)).ok()?;
    Some((meta.version, offered(&meta)))
}

fn offered(m: &Meta) -> Offered {
    Offered {
        slug: dict_slug(&m.title),
        title: m.title.trim().to_owned(),
        revision: m.revision.clone(),
        update_url: m
            .update
            .as_ref()
            .map(|u| u.index_url.clone())
            .unwrap_or_default(),
    }
}

/// Put a received zip in place: as a new dictionary, or over the older revision
/// here, which keeps its place in the list, on/off state and language.
/// `unload` must drop every map of the id it is given.
pub fn install_zip(
    root: &Path,
    zip_path: &Path,
    max_bytes: u64,
    unload: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Placed, String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut meta = Vec::new();
    archive
        .by_name(format::META)
        .map_err(|e| e.to_string())?
        .take(4 << 20)
        .read_to_end(&mut meta)
        .map_err(|e| e.to_string())?;
    let id = format::new_id();
    // Read from the zip only when it is wanted.
    place(root, &meta, &id, unload, |tmp| {
        let mut left = max_bytes;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let Ok(name) = entry.name().map(|n| n.into_owned()) else {
                continue;
            };
            if !is_safe_file_name(&name) {
                continue;
            }
            if entry.size() > left {
                return Err("The dictionary is too large.".into());
            }
            left -= entry.size();
            let mut out = File::create(tmp.join(&name)).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Put a received folder in place, as [`install_zip`] does. The folder must be
/// on the same disk; it is gone afterwards.
pub fn install_dir(
    root: &Path,
    dir: &Path,
    unload: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Placed, String> {
    let meta = std::fs::read(dir.join(format::META)).map_err(|e| e.to_string())?;
    let r = place(root, &meta, &format::new_id(), unload, |tmp| {
        std::fs::remove_dir_all(tmp)
            .and_then(|_| std::fs::rename(dir, tmp))
            .map_err(|e| e.to_string())
    });
    let _ = std::fs::remove_dir_all(dir);
    r
}

fn place(
    root: &Path,
    meta: &[u8],
    new_id: &str,
    unload: impl FnOnce(&str) -> Result<(), String>,
    fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<Placed, String> {
    let meta: Meta = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
    if meta.version != format::VERSION || meta.title.trim().is_empty() {
        return Ok(Placed::OtherFormat);
    }
    let (id, placed) = match decide(&list(root), &offered(&meta)) {
        Decision::New => (new_id.to_owned(), Placed::Installed(new_id.to_owned())),
        Decision::Replace(id) => (id.clone(), Placed::Updated(id)),
        Decision::Same | Decision::Older => return Ok(Placed::Kept),
    };
    let tmp = manage::tmp_dir(root, &id);
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    fill(&tmp)
        .and_then(|_| {
            // Its install time here, whatever time the file came with.
            let meta = tmp.join(format::META);
            let bytes = std::fs::read(&meta).map_err(|e| e.to_string())?;
            std::fs::write(&meta, bytes).map_err(|e| e.to_string())
        })
        .and_then(|_| unload(&id))
        .and_then(|_| manage::swap(root, &id))
        .and_then(|_| manage::add_to_manifest(root, &id))
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&tmp);
        })?;
    Ok(placed)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn dict(root: &Path, id: &str, title: &str, revision: &str, url: &str) {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let meta = Meta {
            version: format::VERSION,
            title: title.into(),
            revision: revision.into(),
            update: (!url.is_empty()).then(|| format::UpdateUrls {
                index_url: url.into(),
                download_url: String::new(),
            }),
            ..Default::default()
        };
        std::fs::write(dir.join(format::META), serde_json::to_vec(&meta).unwrap()).unwrap();
        std::fs::write(dir.join("gloss.bin"), revision).unwrap();
        manage::add_to_manifest(root, id).unwrap();
    }

    fn titles(root: &Path) -> Vec<String> {
        list(root).into_iter().map(|b| b.title).collect()
    }

    #[test]
    fn a_newer_revision_takes_the_place_of_the_older() {
        let t = tempfile::tempdir().unwrap();
        let (pc, phone) = (t.path().join("pc"), t.path().join("phone"));
        dict(&pc, "a", "CC-CEDICT [2026-12-11]", "2026-12-11", "");
        dict(&phone, "x", "CC-CEDICT [2026-11-16]", "2026-11-16", "");
        dict(&phone, "y", "Moe", "1", "");
        manage::edit_manifest(&phone, |m| m.dicts[0].enabled = false).unwrap();
        let zip = t.path().join("b.zip");
        let max = 1 << 20;
        pack(&pc.join("a"), &zip, max).unwrap();
        let unloaded = std::cell::RefCell::new(String::new());
        let put = |zip: &Path| {
            install_zip(&phone, zip, max, |id| {
                unloaded.borrow_mut().push_str(id);
                Ok(())
            })
        };
        assert_eq!(put(&zip), Ok(Placed::Updated("x".into())));
        assert_eq!(*unloaded.borrow(), "x");
        assert_eq!(titles(&phone), ["CC-CEDICT [2026-12-11]", "Moe"]);
        assert!(!manage::list(&phone)[0].0.enabled, "stays off");
        assert_eq!(put(&zip), Ok(Placed::Kept));
        // The older one never comes back.
        dict(&pc, "b", "CC-CEDICT [2026-10-01]", "2026-10-01", "");
        pack(&pc.join("b"), &zip, max).unwrap();
        assert_eq!(put(&zip), Ok(Placed::Kept));
        assert_eq!(titles(&phone).len(), 2);
        assert!(pack(&pc.join("b"), &zip, 10).is_err());
    }

    #[test]
    fn matches_by_address_then_title() {
        let t = tempfile::tempdir().unwrap();
        dict(t.path(), "a", "Old name", "1", "https://x/i.json");
        dict(t.path(), "b", "JMdict [German]", "1", "");
        let here = list(t.path());
        let o = |title: &str, revision: &str, url: &str| {
            decide(
                &here,
                &Offered {
                    slug: dict_slug(title),
                    title: title.into(),
                    revision: revision.into(),
                    update_url: url.into(),
                },
            )
        };
        assert_eq!(
            o("New name", "2", "https://x/i.json"),
            Decision::Replace("a".into())
        );
        assert_eq!(o("New name", "1", "https://x/i.json"), Decision::Same);
        assert_eq!(o("Old name", "0", ""), Decision::Older);
        assert_eq!(o("JMdict [French]", "1", ""), Decision::New);
        // An older app names only the file.
        let slug = |s: &str| {
            decide(
                &here,
                &Offered {
                    slug: dict_slug(s),
                    ..Default::default()
                },
            )
        };
        assert_eq!(slug("Old name"), Decision::Same);
        assert_eq!(slug("Else"), Decision::New);
    }

    #[test]
    fn wants_missing_and_newer_files_that_were_not_deleted() {
        let dict = |title: &str, revision: &str, added_at| AssetOffer {
            kind: "dict_bundle".into(),
            name: dict_slug(title),
            title: title.into(),
            revision: revision.into(),
            bytes: 9,
            added_at,
            ..Default::default()
        };
        let font = |name: &str, hash: &str, modified_at| AssetOffer {
            kind: "font".into(),
            name: name.into(),
            bytes: 9,
            hash: hash.into(),
            modified_at,
            added_at: modified_at,
            ..Default::default()
        };
        let ours = [dict("Moe [2026-01]", "2026-01", 5), font("a.ttf", "x", 5)];
        let theirs = [
            dict("Moe [2026-02]", "2026-02", 5),
            dict("Moe [2025-12]", "2025-12", 5),
            dict("Gone", "1", 5),
            dict("Back", "1", 50),
            dict("Not here", "1", 50),
            font("A.ttf", "y", 6),
            font("b.ttf", "z", 1),
        ];
        let mut marks = LocalSyncTombstones::default();
        marks.record_asset_deleted_all("dict", &dict_mark_names("Gone"), 10);
        marks.record_asset_deleted_all("dict", &dict_mark_names("Back"), 10);
        marks.record_asset_deleted_local("dict", &dict_mark_names("Not here"));
        let none = SyncTombstones::default();
        let got = wanted(&ours, &theirs, &marks, &none);
        let want: Vec<String> = [0, 3, 5, 6].map(|i: usize| theirs[i].key()).into();
        assert_eq!(got, want);
        // The other way round, nothing here is newer.
        assert!(wanted(&theirs, &ours, &marks, &none).is_empty());
    }

    #[test]
    fn a_folder_goes_in_whole_or_not_at_all() {
        let t = tempfile::tempdir().unwrap();
        let (pc, phone) = (t.path().join("pc"), t.path().join("phone"));
        dict(&pc, "a", "Moe", "1", "");
        dict(&pc, "b", "Other", "1", "");
        std::fs::create_dir_all(&phone).unwrap();
        let got = install_dir(&phone, &pc.join("a"), |_| Ok(())).unwrap();
        assert!(matches!(got, Placed::Installed(_)));
        assert_eq!(titles(&phone), ["Moe"]);
        assert!(install_dir(&phone, &pc.join("b"), |_| Err("in use".into())).is_err());
        assert_eq!(titles(&phone), ["Moe"]);
        assert_eq!(
            std::fs::read_dir(&phone).unwrap().count(),
            2,
            "list and one folder"
        );
    }
}

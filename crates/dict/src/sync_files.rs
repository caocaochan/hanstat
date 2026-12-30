//! Files that sync next to books: fonts, reader backgrounds, the goal sound,
//! made voices and dictionaries. What this device has, what deletion marks do
//! to it, where received files go, and the whole Dropbox side. Used by both
//! apps, which bring their folders ([`Folders`]) and their Dropbox client
//! ([`Cloud`]). The rules are in [`hanstat_sync::sync_assets`] and
//! [`crate::bundle`].

use crate::bundle::{self, Bundle, Decision, Offered, Placed};
use crate::cloud::{self, Span};
pub use crate::cloud::{Cloud, CloudFile};
use crate::{format, manage};
use hanstat_sync::dropbox;
use hanstat_sync::lan::{self, AssetOffer, LocalSyncTombstones, PeerSyncPrefs};
use hanstat_sync::sync_assets::{self, HashCache, mtime_ms};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const GOAL_SOUND: &str = "goal-sound.opus";

/// One kind of plain file.
struct FileKind {
    kind: &'static str,
    exts: &'static [&'static str],
    max_bytes: u64,
    cloud: &'static str,
}

const FONTS: FileKind = FileKind {
    kind: "font",
    exts: &["ttf", "otf", "ttc", "otc", "woff2"],
    max_bytes: dropbox::MAX_CLOUD_FONT_BYTES,
    cloud: dropbox::ASSETS_FONTS_FOLDER,
};
const BACKGROUNDS: FileKind = FileKind {
    kind: "vn_bg",
    exts: &["jpg", "jpeg", "png", "webp"],
    max_bytes: dropbox::MAX_CLOUD_VN_BG_BYTES,
    cloud: dropbox::ASSETS_VN_BG_FOLDER,
};
const SOUND: FileKind = FileKind {
    kind: "goal_sound",
    exts: &["opus"],
    max_bytes: dropbox::MAX_CLOUD_GOAL_SOUND_BYTES,
    cloud: dropbox::ASSETS_GOAL_SOUND_FOLDER,
};
/// Made voices: LAN only, Dropbox syncs them with their own state.
const VOICES: FileKind = FileKind {
    kind: "voice",
    exts: &["voice"],
    max_bytes: dropbox::MAX_CLOUD_VOICE_BYTES,
    cloud: "",
};

/// Pictures the user's covers were cut from, named by their own SHA-256: the
/// same name is the same picture, and none is ever changed.
const COVERS: FileKind = FileKind {
    kind: "cover",
    exts: &["jpg"],
    max_bytes: dropbox::MAX_COVER_BYTES,
    cloud: dropbox::ASSETS_COVERS_FOLDER,
};

/// Which of those pictures books and comics use.
#[derive(Clone, Debug, Default)]
pub struct CoverNames {
    pub here: BTreeSet<String>,
    /// On the other devices in Dropbox. `None` if one could not be read: then
    /// no picture is deleted there.
    pub elsewhere: Option<BTreeSet<String>>,
}

impl CoverNames {
    /// Whether nothing uses a picture in Dropbox any more.
    fn is_unused(&self, name: &str) -> bool {
        let elsewhere = self.elsewhere.as_ref();
        !self.here.contains(name) && elsewhere.is_some_and(|e| !e.contains(name))
    }
}

/// A new picture in Dropbox can be there before its device says who uses it.
const COVER_WAITS: Duration = Duration::from_secs(3 * 24 * 3600);

impl FileKind {
    fn takes(&self, name: &str, bytes: u64) -> bool {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        bundle::is_safe_file_name(name)
            && (self.kind != SOUND.kind || name.eq_ignore_ascii_case(GOAL_SOUND))
            && (self.kind != COVERS.kind || cover_name(name).is_some())
            && ext.is_some_and(|e| self.exts.contains(&e.as_str()))
            && bytes > 0
            && bytes <= self.max_bytes
    }
}

/// The SHA-256 in the name of a cover's picture.
fn cover_name(name: &str) -> Option<&str> {
    name.strip_suffix(".jpg")
        .filter(|n| hanstat_reading_core::cover::is_picture(n))
}

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|s| s.to_str()).unwrap_or("")
}

/// Whether these sync choices include a kind of file.
pub fn has_kind(prefs: &PeerSyncPrefs, kind: &str) -> bool {
    match sync_assets::mark_kind(kind) {
        "font" => prefs.custom_fonts,
        "vn_bg" => prefs.vn_backgrounds,
        "goal_sound" => prefs.mascot_sound,
        "voice" => prefs.audio,
        "dict" => prefs.dict_bundles,
        "cover" => prefs.shelf || prefs.comics,
        _ => false,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A file here and what other devices are told about it.
#[derive(Clone, Debug, Serialize)]
pub struct LocalAsset {
    pub offer: AssetOffer,
    pub path: PathBuf,
}

/// Where an app keeps its files.
pub struct Folders<'a> {
    pub app: PathBuf,
    /// The fonts the user added.
    pub fonts: PathBuf,
    /// The goal sound's file: named [`GOAL_SOUND`] in sync, whatever its name here.
    pub sound: PathBuf,
    pub dicts: PathBuf,
    pub cache: PathBuf,
    /// The phone app: it makes no voices and can't draw WOFF2 fonts.
    pub phone: bool,
    pub covers: CoverNames,
    /// Closes a dictionary, so its folder can be replaced or deleted.
    pub unload: &'a dyn Fn(&str) -> Result<(), String>,
}

/// Whether both apps can play this file as the goal sound: Opus, MP3 or WAV.
/// The phone takes any other sound Android knows too, for itself.
fn plays_everywhere(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(64).read_to_end(&mut head));
    read.is_ok()
        && ((head.starts_with(b"OggS") && head.windows(8).any(|w| w == b"OpusHead"))
            || head.starts_with(b"ID3")
            || head.starts_with(b"RIFF")
            || matches!(head[..], [0xff, b, ..] if b & 0xe6 == 0xe2))
}

fn dictionary_offer(b: &Bundle, marks: &LocalSyncTombstones) -> AssetOffer {
    AssetOffer {
        kind: "dict_bundle".into(),
        name: b.slug.clone(),
        bytes: b.bytes,
        added_at: marks.asset_added_or("dict", &b.mark_names(), b.mtime_ms),
        modified_at: b.mtime_ms,
        title: b.title.clone(),
        revision: b.revision.clone(),
        update_url: b.update_url.clone(),
        ..Default::default()
    }
}

/// Record files that came from another device, with the time it added them.
pub fn note_received(marks: &mut LocalSyncTombstones, got: &[AssetOffer]) {
    for o in got {
        let at = if o.added_at > 0 { o.added_at } else { now_ms() };
        marks.record_asset_synced(sync_assets::mark_kind(&o.kind), &o.mark_names(), at);
    }
}

/// Give a received file the time it had on the other device, so both agree on
/// which copy is newer.
fn set_mtime(path: &Path, at_ms: u64) -> Result<(), String> {
    if at_ms == 0 {
        return Ok(());
    }
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(UNIX_EPOCH + Duration::from_millis(at_ms)))
        .map_err(|e| e.to_string())
}

impl Folders<'_> {
    fn dir(&self, k: &FileKind) -> PathBuf {
        match k.kind {
            "font" => self.fonts.clone(),
            "vn_bg" => self.app.join("vn-backgrounds"),
            "cover" => self.app.join("covers").join("custom"),
            _ => self.app.join("voices"),
        }
    }

    /// The files of a kind, each with its name in sync.
    fn files(&self, k: &FileKind) -> Vec<(String, PathBuf)> {
        if k.kind == SOUND.kind {
            let p = self.sound.clone();
            return if p.is_file() {
                vec![(GOAL_SOUND.to_owned(), p)]
            } else {
                Vec::new()
            };
        }
        let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(self.dir(k))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .map(|p| (file_name(&p).to_owned(), p))
            .collect();
        out.sort();
        out
    }

    fn uses(&self, k: &FileKind, name: &str, bytes: u64) -> bool {
        k.takes(name, bytes)
            && !(self.phone && name.to_ascii_lowercase().ends_with(".woff2"))
            && (k.kind != COVERS.kind
                || cover_name(name).is_some_and(|n| self.covers.here.contains(n)))
    }

    /// Up to 2026.12.22.01 the phone put synced fonts next to its font folders,
    /// where it never looked for them.
    pub fn adopt_fonts(&self) {
        let Some(above) = self.fonts.parent().filter(|_| self.phone) else {
            return;
        };
        for e in std::fs::read_dir(above).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_file() && self.uses(&FONTS, file_name(&p), 1) {
                let to = self.fonts.join(file_name(&p));
                let _ = std::fs::create_dir_all(&self.fonts);
                let _ = if to.exists() {
                    std::fs::remove_file(&p)
                } else {
                    std::fs::rename(&p, &to)
                };
            }
        }
    }

    fn plain_offers(
        &self,
        k: &FileKind,
        marks: &LocalSyncTombstones,
        hashes: &mut HashCache,
    ) -> Vec<LocalAsset> {
        self.files(k)
            .into_iter()
            .filter_map(|(name, path)| {
                let bytes = path.metadata().ok()?.len();
                let at = mtime_ms(&path);
                if !k.takes(&name, bytes)
                    || (k.kind == COVERS.kind && !self.uses(k, &name, bytes))
                    || marks.is_local_asset_deleted(k.kind, &[&name], at)
                    || (k.kind == SOUND.kind && !plays_everywhere(&path))
                {
                    return None;
                }
                Some(LocalAsset {
                    offer: AssetOffer {
                        kind: k.kind.into(),
                        bytes,
                        added_at: marks.asset_added_or(k.kind, &[&name], at),
                        modified_at: at,
                        hash: hashes.of(&path),
                        name,
                        ..Default::default()
                    },
                    path,
                })
            })
            .collect()
    }

    fn hashes(&self) -> HashCache {
        HashCache::load(&self.cache.join("sync-hashes.json"))
    }

    /// The dictionaries here that were not deleted on all devices.
    fn dictionaries(&self, marks: &LocalSyncTombstones) -> Vec<Bundle> {
        bundle::list(&self.dicts)
            .into_iter()
            .filter(|b| !marks.is_local_asset_deleted("dict", &b.mark_names(), b.mtime_ms))
            .collect()
    }

    /// What this device offers over LAN. `pack` makes the zips of the
    /// dictionaries; without it their sizes are those of the installed files,
    /// which is enough to decide what to take.
    pub fn offers(
        &self,
        prefs: &PeerSyncPrefs,
        marks: &LocalSyncTombstones,
        pack: bool,
    ) -> Vec<LocalAsset> {
        let mut hashes = self.hashes();
        let mut out = Vec::new();
        for k in [&FONTS, &BACKGROUNDS, &VOICES, &SOUND, &COVERS] {
            if has_kind(prefs, k.kind) && !(self.phone && k.kind == VOICES.kind) {
                out.extend(self.plain_offers(k, marks, &mut hashes));
            }
        }
        hashes.save();
        if prefs.dict_bundles {
            let stage = self.cache.join("lan-dict-stage");
            for b in self.dictionaries(marks) {
                let mut offer = dictionary_offer(&b, marks);
                let mut path = b.dir.clone();
                if pack {
                    path = stage.join(&b.slug);
                    let packed = path
                        .metadata()
                        .ok()
                        .filter(|m| m.len() > 0 && mtime_ms(&path) >= b.mtime_ms)
                        .map(|m| m.len());
                    let Some(bytes) = packed
                        .or_else(|| bundle::pack(&b.dir, &path, lan::MAX_LAN_ASSET_BYTES).ok())
                        .filter(|&n| n <= lan::MAX_LAN_ASSET_BYTES)
                    else {
                        continue;
                    };
                    offer.bytes = bytes;
                }
                out.push(LocalAsset { offer, path });
            }
        }
        if pack {
            out.truncate(lan::MAX_LAN_ASSETS);
        }
        out
    }

    /// Packed dictionaries, which only a phone with an older app needs.
    pub fn remove_packed(&self) {
        let _ = std::fs::remove_dir_all(self.cache.join("lan-dict-stage"));
    }

    /// The dictionaries an older app can't receive.
    pub fn too_large(&self, marks: &LocalSyncTombstones) -> Vec<String> {
        self.dictionaries(marks)
            .into_iter()
            .filter(|b| b.bytes > lan::MAX_LAN_ASSET_BYTES)
            .map(|b| b.title)
            .collect()
    }

    /// Put a file, or a dictionary's folder, that arrived whole at `tmp` in its place. False if the copy
    /// here is as good or better. `tmp` is gone afterwards.
    pub fn place(&self, offer: &AssetOffer, tmp: &Path) -> Result<bool, String> {
        let placed = self.place_file(offer, tmp);
        let _ = if tmp.is_dir() {
            std::fs::remove_dir_all(tmp)
        } else {
            std::fs::remove_file(tmp)
        };
        placed
    }

    /// Its own time is that of its arrival: one nothing uses is deleted after
    /// a while, and what uses it may still be on its way.
    fn place_cover(&self, offer: &AssetOffer, tmp: &Path) -> Result<bool, String> {
        let name = cover_name(&offer.name).ok_or("This is not the name of a cover.")?;
        let dir = self.dir(&COVERS);
        let to = dir.join(&offer.name);
        if to.is_file() {
            return Ok(false);
        }
        let bytes = std::fs::read(tmp).map_err(|e| e.to_string())?;
        if sync_assets::sha256_hex(&bytes) != name {
            return Err("It did not arrive whole.".into());
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, &to).map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn place_file(&self, offer: &AssetOffer, tmp: &Path) -> Result<bool, String> {
        if offer.kind == "dict_bundle" {
            let max = lan::MAX_LAN_ASSET_BYTES;
            let placed = if tmp.is_dir() {
                bundle::install_dir(&self.dicts, tmp, self.unload)
            } else {
                bundle::install_zip(&self.dicts, tmp, max, self.unload)
            };
            return match placed? {
                Placed::Installed(_) | Placed::Updated(_) => Ok(true),
                Placed::Kept => Ok(false),
                Placed::OtherFormat => Err(OTHER_FORMAT.into()),
            };
        }
        if offer.kind == COVERS.kind {
            return self.place_cover(offer, tmp);
        }
        let k = [&FONTS, &BACKGROUNDS, &VOICES, &SOUND]
            .into_iter()
            .find(|k| k.kind == offer.kind && self.uses(k, &offer.name, offer.bytes))
            .ok_or("This kind of file is not used here.")?;
        // Over the copy here, whatever case its name has.
        let here = self.files(k).into_iter();
        let dest = match here
            .into_iter()
            .find(|f| f.0.eq_ignore_ascii_case(&offer.name))
        {
            Some((_, path)) => path,
            None if k.kind == SOUND.kind => self.sound.clone(),
            None => self.dir(k).join(&offer.name),
        };
        set_mtime(tmp, offer.modified_at)?;
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::rename(tmp, &dest).map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Apply deletion marks to the files here, but only of the kinds synced
    /// with the device they came from (`here`). Files of a kind that nothing on
    /// this device syncs (`anywhere`) are kept for good. Returns whether a
    /// dictionary was deleted.
    pub fn apply_marks(
        &self,
        marks: &mut LocalSyncTombstones,
        here: impl Fn(&str) -> bool,
        anywhere: impl Fn(&str) -> bool,
    ) -> bool {
        if marks.synced.deleted_assets.is_empty() {
            return false;
        }
        for k in [&FONTS, &BACKGROUNDS, &SOUND] {
            for (name, path) in self.files(k) {
                let at = mtime_ms(&path);
                if !marks.is_local_asset_deleted(k.kind, &[&name], at) {
                    continue;
                }
                if here(k.kind) {
                    let _ = std::fs::remove_file(&path);
                } else if !anywhere(k.kind) {
                    marks.keep_asset(k.kind, &[&name], at);
                }
            }
        }
        let mut removed = false;
        for b in bundle::list(&self.dicts) {
            let names = b.mark_names();
            if !marks.is_local_asset_deleted("dict", &names, b.mtime_ms) {
                continue;
            }
            if here("dict") {
                let gone = (self.unload)(&b.id).and_then(|()| manage::delete(&self.dicts, &b.id));
                removed |= gone.is_ok();
            } else if !anywhere("dict") {
                marks.keep_asset("dict", &names, b.mtime_ms);
            }
        }
        removed
    }

    /// Sync the chosen kinds of files with Dropbox. One kind that fails becomes
    /// a warning; the others go on. Dictionaries are uploaded without asking if
    /// they need up to half of the free space, or up to `allowed` bytes.
    pub fn sync_cloud(
        &self,
        cloud: &dyn Cloud,
        prefs: &PeerSyncPrefs,
        marks: &mut LocalSyncTombstones,
        allowed: u64,
    ) -> CloudResult {
        cloud::prune(&self.cloud_dir());
        let mut out = CloudResult::default();
        let mut hashes = self.hashes();
        for (k, what) in [
            (&FONTS, "Fonts"),
            (&BACKGROUNDS, "Reader backgrounds"),
            (&SOUND, "Goal sound"),
            (&COVERS, "Covers"),
        ] {
            if has_kind(prefs, k.kind)
                && let Err(e) = self.sync_plain(cloud, k, marks, &mut hashes, &mut out)
            {
                out.warnings.push(format!("{what}: {e}"));
            }
        }
        hashes.save();
        if prefs.dict_bundles
            && let Err(e) = self.sync_dictionaries(cloud, marks, allowed, &mut out)
        {
            out.warnings.push(format!("Dictionaries: {e}"));
        }
        out
    }

    fn sync_plain(
        &self,
        cloud: &dyn Cloud,
        k: &FileKind,
        marks: &mut LocalSyncTombstones,
        hashes: &mut HashCache,
        out: &mut CloudResult,
    ) -> Result<(), String> {
        let mut remote = Vec::new();
        for f in cloud.list(k.cloud)? {
            let name = f.name().to_owned();
            let unused = k.kind == COVERS.kind
                && cover_name(&name).is_none_or(|n| self.covers.is_unused(n))
                && f.added_ms() + (COVER_WAITS.as_millis() as u64) < now_ms();
            if unused || marks.is_remote_asset_deleted(k.kind, &[&name], f.added_ms(), None) {
                cloud.delete(&f.path)?;
            } else if self.uses(k, &name, f.bytes) {
                let offer = AssetOffer {
                    kind: k.kind.into(),
                    name,
                    bytes: f.bytes,
                    added_at: f.added_ms(),
                    modified_at: f.client_ms,
                    hash: f.hash.clone(),
                    ..Default::default()
                };
                remote.push((f, offer));
            }
        }
        let local = self.plain_offers(k, marks, hashes);
        let ours: Vec<AssetOffer> = local.iter().map(|l| l.offer.clone()).collect();
        let theirs: Vec<AssetOffer> = remote.iter().map(|r| r.1.clone()).collect();
        let none = LocalSyncTombstones::default();
        let get = bundle::wanted(&ours, &theirs, marks, &none.synced);
        let put = bundle::wanted(&theirs, &ours, &none, &none.synced);
        let stage = self.stage()?;
        let missing: Vec<_> = remote.iter().filter(|r| get.contains(&r.1.key())).collect();
        let total = missing.iter().map(|r| r.1.bytes).sum();
        let mut before = 0;
        for (f, o) in missing {
            let tmp = stage.join(&o.name);
            let span = Span {
                what: &o.name,
                before,
                total,
            };
            before += o.bytes;
            let got = cloud::download(cloud, &self.cloud_dir(), f, &tmp, span)
                .and_then(|()| self.place(o, &tmp));
            match got {
                Ok(_) => {
                    note_received(marks, std::slice::from_ref(o));
                    out.downloaded += 1;
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    out.warnings.push(format!("{}: {e}", o.name));
                }
            }
        }
        let ours: Vec<_> = local
            .iter()
            .filter(|l| put.contains(&l.offer.key()))
            .collect();
        let total = ours.iter().map(|l| l.offer.bytes).sum();
        let mut before = 0;
        for l in ours {
            let to = format!("{}/{}", k.cloud, l.offer.name);
            let span = Span {
                what: &l.offer.name,
                before,
                total,
            };
            before += l.offer.bytes;
            let at = l.offer.modified_at;
            match cloud::upload(cloud, &self.cloud_dir(), &to, &l.path, at, span) {
                Ok(()) => out.uploaded += 1,
                Err(e) => out.warnings.push(format!("{}: {e}", l.offer.name)),
            }
        }
        Ok(())
    }

    /// Inside the app folder: a download is then moved, never copied.
    fn stage(&self) -> Result<PathBuf, String> {
        let dir = self.app.join(".sync-tmp");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    fn cloud_dir(&self) -> PathBuf {
        cloud_dir(&self.app)
    }

    fn sync_dictionaries(
        &self,
        cloud: &dyn Cloud,
        marks: &mut LocalSyncTombstones,
        allowed: u64,
        out: &mut CloudResult,
    ) -> Result<(), String> {
        let stage = self.stage()?;
        let mut remote = Vec::new();
        for d in cloud_dictionaries(cloud, &self.cloud_dir(), out)? {
            if marks.is_remote_asset_deleted("dict", &d.offer.mark_names(), d.offer.added_at, None)
            {
                cloud.delete(&d.file.path)?;
                cloud.delete(&info_path(&d.file.path))?;
            } else {
                remote.push(d);
            }
        }
        let ours: Vec<AssetOffer> = self
            .dictionaries(marks)
            .iter()
            .map(|b| dictionary_offer(b, marks))
            .collect();
        let theirs: Vec<AssetOffer> = remote.iter().map(|r| r.offer.clone()).collect();
        let get = bundle::wanted(&ours, &theirs, marks, &Default::default());
        // The smallest first, so a slow line still gets most of them.
        let mut missing: Vec<&CloudDict> = remote
            .iter()
            .filter(|r| get.contains(&r.offer.key()) && !r.newer_format)
            .collect();
        missing.sort_by_key(|r| r.offer.bytes);
        let total = missing.iter().map(|r| r.offer.bytes).sum();
        let (mut before, mut lost) = (0, 0);
        for r in missing {
            let title = format!("“{}”", r.offer.title);
            let tmp = stage.join(format!("dict_{}", r.offer.name));
            let span = Span {
                what: &r.offer.title,
                before,
                total,
            };
            before += r.offer.bytes;
            let got = cloud::download(cloud, &self.cloud_dir(), &r.file, &tmp, span);
            lost = if got.is_ok() { 0 } else { lost + 1 };
            if lost >= GIVE_UP {
                return Err(got.unwrap_err());
            }
            let placed =
                got.and_then(|()| bundle::install_zip(&self.dicts, &tmp, u64::MAX, self.unload));
            let _ = std::fs::remove_file(&tmp);
            match placed {
                Ok(Placed::Installed(_) | Placed::Updated(_)) => {
                    note_received(marks, std::slice::from_ref(&r.offer));
                    out.downloaded += 1;
                    out.dictionaries += 1;
                }
                Ok(Placed::Kept) => {}
                Ok(Placed::OtherFormat) => out.warnings.push(format!("{title}: {OTHER_FORMAT}")),
                Err(e) => out.warnings.push(format!("{title}: {e}")),
            }
        }

        let known: Vec<Bundle> = remote.iter().map(|r| Bundle::of_offer(&r.offer)).collect();
        // What Dropbox doesn't have, and the older revision it replaces.
        let mut local: Vec<(Bundle, AssetOffer, Option<String>)> = Vec::new();
        for b in self.dictionaries(marks) {
            let offer = dictionary_offer(&b, marks);
            match bundle::decide(&known, &Offered::from(&offer)) {
                Decision::New => local.push((b, offer, None)),
                Decision::Replace(name)
                    if !remote
                        .iter()
                        .any(|r| r.newer_format && r.offer.name == name) =>
                {
                    local.push((b, offer, Some(name)));
                }
                _ => {}
            }
        }
        local.sort_by_key(|l| l.0.bytes);
        let total: u64 = local.iter().map(|l| l.0.bytes).sum();
        if let Some(free) = cloud.free().filter(|_| total > 0) {
            if total > free / 2 && total > allowed {
                out.ask = Some(AskSpace { need: total, free });
                return Ok(());
            }
            if total > free {
                // As many as fit, the smallest first.
                let mut left = free;
                local.retain(|(b, ..)| {
                    let fits = b.bytes < left;
                    if fits {
                        left -= b.bytes;
                    } else {
                        let title = &b.title;
                        out.warnings
                            .push(format!("“{title}”: not enough free space in Dropbox."));
                    }
                    fits
                });
            }
        }
        let total = local.iter().map(|l| l.0.bytes).sum();
        let (mut before, mut lost) = (0, 0);
        for (b, offer, old) in local {
            let to = format!("{}/{}", dropbox::ASSETS_DICTS_FOLDER, b.slug);
            let tmp = stage.join(format!("up_dict_{}", b.slug));
            let span = Span {
                what: &b.title,
                before,
                total,
            };
            before += b.bytes;
            if !crate::transfer::fits(&stage, b.bytes) {
                out.warnings.push(format!(
                    "“{}”: not enough free space on this device.",
                    b.title
                ));
                continue;
            }
            let sent = bundle::pack(&b.dir, &tmp, u64::MAX).and_then(|bytes| {
                cloud::upload(cloud, &self.cloud_dir(), &to, &tmp, 0, span)
                    .inspect_err(|_| lost += 1)?;
                lost = 0;
                write_info(cloud, &to, &offer, bytes)
            });
            let _ = std::fs::remove_file(&tmp);
            match sent {
                Ok(()) => {
                    out.uploaded += 1;
                    // The older revision went under another name.
                    if let Some(r) = old
                        .filter(|name| *name != b.slug)
                        .and_then(|name| remote.iter().find(|r| r.offer.name == name))
                    {
                        let _ = cloud.delete(&r.file.path);
                        let _ = cloud.delete(&info_path(&r.file.path));
                    }
                }
                Err(e) if lost >= GIVE_UP => return Err(e),
                Err(e) => out.warnings.push(format!("“{}”: {e}", b.title)),
            }
        }
        Ok(())
    }
}

/// After so many failed files in a row the connection is lost.
const GIVE_UP: u32 = 2;

/// For [`crate::cloud`], in the app's folder.
pub fn cloud_dir(app: &Path) -> PathBuf {
    app.join(".sync-cloud")
}

const OTHER_FORMAT: &str =
    "It was made by another version of 夜读. Update 夜读 on all your devices.";

/// Dictionaries that need more of the free space in Dropbox than may be used
/// without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct AskSpace {
    pub need: u64,
    pub free: u64,
}

/// What a Dropbox file sync did.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CloudResult {
    /// Not uploaded yet: more than half of the free space is needed.
    pub ask: Option<AskSpace>,
    pub downloaded: usize,
    pub uploaded: usize,
    pub dictionaries: usize,
    pub warnings: Vec<String>,
}

/// Next to each dictionary in Dropbox (`<name>.json`): what it is, so other
/// devices can tell without downloading it. Older apps ignore it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct CloudDictInfo {
    title: String,
    revision: String,
    update_url: String,
    added_at: u64,
    /// Size of the zip it describes: another size means an older app replaced it.
    bytes: u64,
    /// Its [`crate::format::VERSION`].
    format: u32,
}

/// A file in Dropbox, read in parts.
struct Remote<'a> {
    cloud: &'a dyn Cloud,
    file: &'a CloudFile,
    pos: u64,
    part: (u64, Vec<u8>),
    /// What went wrong on the way, to tell a bad line from a bad file.
    failed: &'a RefCell<Option<String>>,
}

impl Read for Remote<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        const PART: u64 = 64 << 10;
        if self.pos >= self.file.bytes || buf.is_empty() {
            return Ok(0);
        }
        let inside = |(at, part): &(u64, Vec<u8>), pos| pos >= *at && pos < at + part.len() as u64;
        if !inside(&self.part, self.pos) {
            let start = self.pos - self.pos % PART;
            let len = PART.min(self.file.bytes - start);
            let part = self.cloud.read(&self.file.path, start, len).map_err(|e| {
                *self.failed.borrow_mut() = Some(e.clone());
                io::Error::other(e)
            })?;
            self.part = (start, part);
            if !inside(&self.part, self.pos) {
                return Ok(0);
            }
        }
        let part = &self.part.1[(self.pos - self.part.0) as usize..];
        let n = part.len().min(buf.len());
        buf[..n].copy_from_slice(&part[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Remote<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.file.bytes.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

struct CloudDict {
    file: CloudFile,
    offer: AssetOffer,
    /// From a newer version: neither fetched nor replaced here.
    newer_format: bool,
}

fn info_path(zip_path: &str) -> String {
    format!("{zip_path}.json")
}

fn write_info(cloud: &dyn Cloud, zip_path: &str, o: &AssetOffer, bytes: u64) -> Result<(), String> {
    let info = CloudDictInfo {
        title: o.title.clone(),
        revision: o.revision.clone(),
        update_url: o.update_url.clone(),
        added_at: o.added_at,
        bytes,
        format: format::VERSION,
    };
    let json = serde_json::to_vec(&info).map_err(|e| e.to_string())?;
    cloud.write(&info_path(zip_path), &json, 0)
}

/// The dictionaries in Dropbox this version can use. The descriptions stay in
/// `dir`, by their hash: only new ones are fetched.
fn cloud_dictionaries(
    cloud: &dyn Cloud,
    dir: &Path,
    out: &mut CloudResult,
) -> Result<Vec<CloudDict>, String> {
    let files = cloud.list(dropbox::ASSETS_DICTS_FOLDER)?;
    let kept = dir.join("descriptions.json");
    let known: BTreeMap<String, CloudDictInfo> = std::fs::read(&kept)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut seen = BTreeMap::new();
    let mut found = Vec::new();
    for f in &files {
        if !f.name().to_ascii_lowercase().ends_with(".zip") || !bundle::is_safe_file_name(f.name())
        {
            continue;
        }
        let info_file = info_path(f.name());
        let described = files
            .iter()
            .find(|i| i.name().eq_ignore_ascii_case(&info_file) && i.bytes < 64 << 10)
            .and_then(|i| {
                let info: CloudDictInfo = match known.get(&i.hash) {
                    Some(info) => info.clone(),
                    None => serde_json::from_slice(&cloud.read(&i.path, 0, i.bytes).ok()?).ok()?,
                };
                seen.insert(i.hash.clone(), info.clone());
                Some(info)
            })
            .filter(|i: &CloudDictInfo| i.bytes == f.bytes);
        let added = |at| if at == 0 { f.added_ms() } else { at };
        let info = match &described {
            Some(i) => i.clone(),
            // From an older app: look into the zip, then describe it.
            None => {
                let failed = RefCell::new(None);
                let remote = Remote {
                    cloud,
                    file: f,
                    pos: 0,
                    part: (0, Vec::new()),
                    failed: &failed,
                };
                let Some((version, o)) = bundle::read_zip_meta(remote) else {
                    match failed.take() {
                        Some(e) => return Err(e),
                        // Not a dictionary: a good copy may take its place.
                        None => continue,
                    }
                };
                CloudDictInfo {
                    title: o.title,
                    revision: o.revision,
                    update_url: o.update_url,
                    bytes: f.bytes,
                    format: version,
                    ..Default::default()
                }
            }
        };
        if info.format > format::VERSION {
            out.warnings
                .push(format!("“{}”: {OTHER_FORMAT}", info.title));
        }
        // A dictionary in an older format is replaced, as if it wasn't there.
        if info.format < format::VERSION || info.title.is_empty() {
            continue;
        }
        let d = CloudDict {
            offer: AssetOffer {
                kind: "dict_bundle".into(),
                name: f.name().to_ascii_lowercase(),
                bytes: f.bytes,
                added_at: added(info.added_at),
                title: info.title,
                revision: info.revision,
                update_url: info.update_url,
                ..Default::default()
            },
            file: f.clone(),
            newer_format: info.format > format::VERSION,
        };
        if described.is_none() && !d.newer_format {
            let _ = write_info(cloud, &f.path, &d.offer, f.bytes);
        }
        found.push(d);
    }
    if !seen.keys().eq(known.keys())
        && let Ok(json) = serde_json::to_vec(&seen)
    {
        let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(kept, json));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::tests::dict;
    use crate::cloud::tests::Fake;

    fn folders(app: &Path) -> Folders<'static> {
        Folders {
            app: app.into(),
            fonts: app.join("fonts"),
            sound: app.join("goal-sound"),
            dicts: app.join("dictionaries"),
            cache: app.join("cache"),
            phone: false,
            covers: CoverNames::default(),
            unload: &|_| Ok(()),
        }
    }

    fn everything() -> PeerSyncPrefs {
        PeerSyncPrefs {
            custom_fonts: true,
            vn_backgrounds: true,
            mascot_sound: true,
            dict_bundles: true,
            ..Default::default()
        }
    }

    fn font(app: &Path, name: &str, bytes: &str, at: u64) -> PathBuf {
        let p = app.join("fonts").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        set_mtime(&p, at).unwrap();
        p
    }

    fn dict_titles(app: &Path) -> Vec<String> {
        let list = bundle::list(&app.join("dictionaries"));
        list.into_iter().map(|b| b.title).collect()
    }

    const DAY: u64 = 86_400_000;
    const T: u64 = 1_700_000_000_000;

    #[test]
    fn deletion_marks_only_reach_older_files_of_synced_kinds() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let old = font(app, "Old.ttf", "a", T);
        // Added again after the deletion, by a version that recorded no time.
        let again = font(app, "Again.ttf", "b", T + 2 * DAY);
        let recorded = font(app, "Recorded.ttf", "c", T);
        dict(&app.join("dictionaries"), "d", "Moe [2026-01]", "1", "");
        let mut marks = LocalSyncTombstones::default();
        for n in ["old.ttf", "again.ttf", "recorded.ttf"] {
            marks.record_asset_deleted("font", n, T + DAY);
        }
        marks.record_asset_added("font", &["Recorded.ttf"], T + 3 * DAY);
        let far = now_ms() + DAY;
        for n in sync_assets::dict_mark_names("Moe [2025-01]") {
            marks.record_asset_deleted("dict", &n, far);
        }
        let f = folders(app);
        // Neither kind is synced with that device, but fonts are elsewhere.
        let mut other = marks.clone();
        assert!(!f.apply_marks(&mut other, |_| false, |k| k == "font"));
        assert!(old.exists());
        assert_eq!(dict_titles(app), ["Moe [2026-01]"]);
        assert!(
            !f.apply_marks(&mut other, |_| true, |_| true),
            "turning dictionaries on later must not delete them"
        );
        assert!(!old.exists() && again.exists() && recorded.exists());
        assert!(f.apply_marks(&mut marks, |_| true, |_| true));
        assert!(dict_titles(app).is_empty());
    }

    #[test]
    fn cloud_keeps_what_was_added_again() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let cloud = Fake::default();
        cloud.now.set(T + 5 * DAY);
        cloud.put("/assets/fonts/Gone.ttf", b"x", T);
        cloud.put("/assets/fonts/Back.ttf", b"y", T + 2 * DAY);
        font(app, "Mine.ttf", "z", T);
        let mut marks = LocalSyncTombstones::default();
        for n in ["gone.ttf", "back.ttf"] {
            marks.record_asset_deleted("font", n, T + DAY);
        }
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (1, 1), "{:?}", r.warnings);
        assert_eq!(
            cloud.names(),
            ["/assets/fonts/Back.ttf", "/assets/fonts/Mine.ttf"]
        );
        assert!(app.join("fonts/Back.ttf").exists());
        assert!(!marks.is_local_asset_deleted("font", &["Back.ttf"], T));
        // Deleted here only: not fetched again, and not deleted in Dropbox.
        std::fs::remove_file(app.join("fonts/Back.ttf")).unwrap();
        marks.record_asset_deleted_local("font", &["Back.ttf"]);
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (0, 0), "{:?}", r.warnings);
        assert_eq!(cloud.names().len(), 2);
    }

    #[test]
    fn the_newer_copy_wins_both_ways() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let cloud = Fake::default();
        cloud.put("/assets/fonts/A.ttf", b"new!", T + DAY);
        cloud.put("/assets/fonts/B.ttf", b"old", T);
        let a = font(app, "a.ttf", "old", T);
        font(app, "B.ttf", "new", T + DAY);
        let mut marks = LocalSyncTombstones::default();
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (1, 1), "{:?}", r.warnings);
        assert_eq!(std::fs::read(&a).unwrap(), b"new!", "over the other case");
        assert_eq!(cloud.files.borrow()["/assets/fonts/B.ttf"].0, b"new");
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (0, 0), "settled");
    }

    #[test]
    fn pictures_of_covers_go_where_they_are_used() {
        let t = tempfile::tempdir().unwrap();
        let (pc, phone) = (t.path().join("pc"), t.path().join("phone"));
        let [a, b, c] = ["a", "b", "c"].map(|s| sync_assets::sha256_hex(s.as_bytes()));
        let file = |app: &Path, n: &str| app.join("covers/custom").join(format!("{n}.jpg"));
        let custom = pc.join("covers/custom");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(file(&pc, &a), "a").unwrap();
        std::fs::write(file(&pc, &b), "b").unwrap();
        std::fs::write(custom.join("mine.jpg"), "x").unwrap();
        let with = |app: &Path, used: &[&String]| Folders {
            covers: CoverNames {
                here: used.iter().map(|n| n.to_string()).collect(),
                elsewhere: Some(BTreeSet::new()),
            },
            ..folders(app)
        };
        let cloud = Fake::default();
        cloud.now.set(now_ms());
        let cloud_c = format!("/assets/covers/{c}.jpg");
        cloud.put(&cloud_c, b"c", now_ms() - DAY);
        let prefs = PeerSyncPrefs {
            shelf: true,
            ..Default::default()
        };
        let mut marks = LocalSyncTombstones::default();
        // Only what a book uses is sent. A picture nothing names yet stays.
        let r = with(&pc, &[&a]).sync_cloud(&cloud, &prefs, &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (0, 1), "{:?}", r.warnings);
        let mut names = [format!("/assets/covers/{a}.jpg"), cloud_c.clone()];
        names.sort();
        assert_eq!(cloud.names(), names);
        let r = with(&phone, &[&a]).sync_cloud(&cloud, &prefs, &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded), (1, 0), "{:?}", r.warnings);
        assert_eq!(std::fs::read(file(&phone, &a)).unwrap(), b"a");
        // Later it goes, if every device could be read.
        cloud.put(&cloud_c, b"c", now_ms() - 9 * DAY);
        let mut unsure = with(&pc, &[&a]);
        unsure.covers.elsewhere = None;
        unsure.sync_cloud(&cloud, &prefs, &mut marks, 0);
        assert_eq!(cloud.names().len(), 2);
        let mut other = with(&pc, &[&a]);
        other.covers.elsewhere = Some([c.clone()].into());
        other.sync_cloud(&cloud, &prefs, &mut marks, 0);
        assert_eq!(cloud.names().len(), 2);
        assert!(!file(&pc, &c).exists(), "used, but not here");
        with(&pc, &[&a]).sync_cloud(&cloud, &prefs, &mut marks, 0);
        assert_eq!(cloud.names(), [format!("/assets/covers/{a}.jpg")]);

        // Over LAN it must be what its name says.
        let offers = with(&pc, &[&a, &b]).offers(&prefs, &marks, false);
        assert_eq!(offers.iter().filter(|o| o.offer.kind == "cover").count(), 2);
        let tmp = t.path().join("tmp");
        let mut offer = offers[0].offer.clone();
        offer.name = format!("{b}.jpg");
        std::fs::write(&tmp, "wrong").unwrap();
        assert!(folders(&phone).place(&offer, &tmp).is_err());
        std::fs::write(&tmp, "b").unwrap();
        assert!(folders(&phone).place(&offer, &tmp).unwrap());
        assert_eq!(std::fs::read(file(&phone, &b)).unwrap(), b"b");
    }

    #[test]
    fn choices_that_are_off_touch_nothing() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let cloud = Fake::default();
        cloud.put("/assets/fonts/Gone.ttf", b"x", T);
        font(app, "Mine.ttf", "z", T);
        dict(&app.join("dictionaries"), "d", "Moe", "1", "");
        let mut marks = LocalSyncTombstones::default();
        marks.record_asset_deleted("font", "gone.ttf", T + DAY);
        let none = PeerSyncPrefs {
            custom_fonts: false,
            vn_backgrounds: false,
            mascot_sound: false,
            dict_bundles: false,
            shelf: false,
            comics: false,
            ..Default::default()
        };
        let r = folders(app).sync_cloud(&cloud, &none, &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded, r.warnings.len()), (0, 0, 0));
        assert_eq!(cloud.names(), ["/assets/fonts/Gone.ttf"]);
        // A listing that fails is a warning, never "nothing there".
        cloud.broken.set(true);
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.downloaded, r.uploaded, r.warnings.len()), (0, 0, 5));
        assert_eq!(cloud.names(), ["/assets/fonts/Gone.ttf"]);
    }

    #[test]
    fn dictionaries_go_through_the_cloud_once() {
        let t = tempfile::tempdir().unwrap();
        let (pc, phone) = (t.path().join("pc"), t.path().join("phone"));
        let cloud = Fake::default();
        cloud.now.set(now_ms());
        dict(
            &pc.join("dictionaries"),
            "a",
            "CC-CEDICT [2026-11]",
            "2026-11",
            "",
        );
        let mut on_pc = LocalSyncTombstones::default();
        let mut on_phone = LocalSyncTombstones::default();
        let sync = |app: &Path, marks: &mut LocalSyncTombstones| {
            let r = folders(app).sync_cloud(&cloud, &everything(), marks, 0);
            assert!(r.warnings.is_empty(), "{:?}", r.warnings);
            (r.downloaded, r.uploaded)
        };
        let zips = |fetched: Vec<String>| fetched.len();
        assert_eq!(sync(&pc, &mut on_pc), (0, 1));
        assert_eq!(sync(&phone, &mut on_phone), (1, 0));
        assert_eq!(zips(cloud.fetched.take()), 1);
        assert_eq!(sync(&phone, &mut on_phone), (0, 0));
        assert_eq!(zips(cloud.fetched.take()), 0, "known from its description");

        // A newer revision replaces it everywhere, under its new name.
        manage::delete(&pc.join("dictionaries"), "a").unwrap();
        dict(
            &pc.join("dictionaries"),
            "b",
            "CC-CEDICT [2026-12]",
            "2026-12",
            "",
        );
        assert_eq!(sync(&pc, &mut on_pc), (0, 1));
        assert_eq!(cloud.names().len(), 2, "{:?}", cloud.names());
        assert_eq!(sync(&phone, &mut on_phone), (1, 0));
        assert_eq!(dict_titles(&phone), ["CC-CEDICT [2026-12]"]);

        // From an older app without a description: only looked into.
        cloud
            .files
            .borrow_mut()
            .retain(|p, _| !p.ends_with(".json"));
        cloud.fetched.take();
        assert_eq!(sync(&phone, &mut on_phone), (0, 0));
        assert_eq!(zips(cloud.fetched.take()), 0);
        assert_eq!(cloud.names().len(), 2, "now it has a description");

        // Deleted on all devices, then added again on one.
        let names = sync_assets::dict_mark_names("CC-CEDICT [2026-12]");
        manage::delete(&pc.join("dictionaries"), "b").unwrap();
        let later = now_ms() + 10;
        on_pc.record_asset_deleted_all("dict", &names, later);
        assert_eq!(sync(&pc, &mut on_pc), (0, 0));
        assert!(cloud.names().is_empty());
        on_phone.synced.merge(&on_pc.synced);
        assert!(folders(&phone).apply_marks(&mut on_phone, |_| true, |_| true));
        dict(
            &phone.join("dictionaries"),
            "c",
            "CC-CEDICT [2026-12]",
            "2026-12",
            "",
        );
        on_phone.record_asset_added("dict", &names, later + 10);
        cloud.now.set(later + 20);
        assert_eq!(sync(&phone, &mut on_phone), (0, 1));
        assert_eq!(sync(&pc, &mut on_pc), (1, 0));
        assert_eq!(dict_titles(&pc), ["CC-CEDICT [2026-12]"]);
    }

    #[test]
    fn asks_before_filling_dropbox() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let cloud = Fake::default();
        for (id, title, bytes) in [("a", "Small", 1000), ("b", "Large", 100_000)] {
            dict(&app.join("dictionaries"), id, title, "1", "");
            let file = app.join("dictionaries").join(id).join("gloss.bin");
            std::fs::write(file, vec![7; bytes]).unwrap();
        }
        let mut marks = LocalSyncTombstones::default();
        let mut sync = |free, allowed| {
            cloud.free.set(Some(free));
            folders(app).sync_cloud(&cloud, &everything(), &mut marks, allowed)
        };
        let r = sync(150_000, 0);
        let ask = r.ask.unwrap();
        assert!(ask.free == 150_000 && ask.need > 101_000 && r.uploaded == 0);
        assert!(cloud.names().is_empty());
        // Allowed, but by now only one of them fits.
        let r = sync(50_000, ask.need);
        assert_eq!((r.uploaded, r.warnings.len(), r.ask), (1, 1, None));
        let r = sync(150_000, ask.need);
        assert_eq!((r.uploaded, r.warnings.len(), r.ask), (1, 0, None));
        assert_eq!(cloud.names().len(), 4);
    }

    #[test]
    fn dictionaries_go_up_when_the_free_space_may_not_be_known() {
        use crate::dropbox_client::Client;
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        for id in ["a", "b", "c"] {
            dict(&app.join("dictionaries"), id, id, "1", "");
        }
        let fake = std::sync::Arc::new(crate::testing::FakeDropbox::default());
        fake.set(|f| f.no_account_info = true);
        let cloud = Client::new(fake.clone(), "refresh");
        let mut marks = LocalSyncTombstones::default();
        let r = folders(app).sync_cloud(&cloud, &everything(), &mut marks, 0);
        assert_eq!((r.uploaded, r.ask), (3, None), "{:?}", r.warnings);
        assert!(cloud.ended().is_none(), "the sync goes on");
    }

    #[test]
    fn only_wanted_offers_are_taken_over_lan() {
        let t = tempfile::tempdir().unwrap();
        let (pc, phone) = (t.path().join("pc"), t.path().join("phone"));
        font(&pc, "Kai.ttf", "abc", T);
        dict(&pc.join("dictionaries"), "a", "Moe", "2", "");
        dict(&phone.join("dictionaries"), "x", "Moe", "1", "");
        let none = LocalSyncTombstones::default();
        let theirs = folders(&pc).offers(&everything(), &none, true);
        let offers: Vec<AssetOffer> = theirs.iter().map(|a| a.offer.clone()).collect();
        let ours = |app: &Path| -> Vec<AssetOffer> {
            let list = folders(app).offers(&everything(), &none, false);
            list.into_iter().map(|a| a.offer).collect()
        };
        let want = bundle::wanted(&ours(&phone), &offers, &none, &none.synced);
        assert_eq!(want.len(), 2);
        for a in &theirs {
            let tmp = t.path().join("arrived");
            std::fs::copy(&a.path, &tmp).unwrap();
            assert_eq!(folders(&phone).place(&a.offer, &tmp), Ok(true));
            assert!(!tmp.exists());
        }
        assert!(bundle::wanted(&ours(&phone), &offers, &none, &none.synced).is_empty());
        assert_eq!(mtime_ms(&phone.join("fonts/Kai.ttf")), T);
    }

    #[test]
    fn the_phone_has_its_own_places() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path();
        let mut f = folders(app);
        f.fonts = app.join("fonts/own");
        f.phone = true;
        font(app, "Stray.ttf", "a", T);
        f.adopt_fonts();
        assert!(app.join("fonts/own/Stray.ttf").exists());
        assert!(!app.join("fonts/Stray.ttf").exists());
        std::fs::write(&f.sound, b"fLaC....").unwrap();
        let none = LocalSyncTombstones::default();
        let names = |f: &Folders| -> Vec<String> {
            let list = f.offers(&everything(), &none, false);
            list.into_iter().map(|a| a.offer.key()).collect()
        };
        assert_eq!(names(&f), ["font/Stray.ttf"], "the desktop can't play FLAC");
        std::fs::write(&f.sound, b"ID3....").unwrap();
        assert_eq!(names(&f), ["font/Stray.ttf", "goal_sound/goal-sound.opus"]);
        let sound = f.offers(&everything(), &none, false).pop().unwrap();
        let tmp = app.join("arrived");
        std::fs::write(&tmp, b"ID3new!").unwrap();
        assert_eq!(f.place(&sound.offer, &tmp), Ok(true));
        assert_eq!(std::fs::read(&f.sound).unwrap(), b"ID3new!");
        let mut marks = none.clone();
        marks.record_asset_deleted("goal_sound", GOAL_SOUND, now_ms() + DAY);
        f.apply_marks(&mut marks, |_| true, |_| true);
        assert!(!f.sound.exists());
    }
}

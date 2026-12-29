//! Rules for the files that sync next to books: fonts, reader backgrounds, the
//! goal sound and dictionaries. Which copy counts as deleted, which of two
//! copies is newer, and which dictionaries are the same one. Shared by LAN and
//! Dropbox sync on desktop and Android.

use crate::lan::{
    LocalSyncTombstones, SyncTombstones, is_valid_asset_tombstone_kind,
    is_valid_asset_tombstone_name,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::Path;

/// A dictionary's title without a trailing revision: `CC-CEDICT [2026-12-11]`
/// is `CC-CEDICT`. Unlike [`crate::lan::dict_title_key`] a bracket without a
/// digit stays (`JMdict [German]`), as this decides which files are replaced
/// and deleted.
pub fn dict_family(title: &str) -> &str {
    let t = title.trim();
    let key = crate::lan::dict_title_key(t);
    if t[key.len()..].bytes().any(|b| b.is_ascii_digit()) {
        key
    } else {
        t
    }
}

/// File name of a dictionary in sync (`<16 hex>.zip`), from its title, so both
/// devices give the same dictionary the same name.
pub fn dict_slug(title: &str) -> String {
    let sum = Sha256::digest(title.trim().as_bytes());
    let mut out = hex(&sum[..8]);
    out.push_str(".zip");
    out
}

/// The names deletion marks of a dictionary go under: its title, and its title
/// without the revision, so a mark also reaches another revision of it.
pub fn dict_mark_names(title: &str) -> Vec<String> {
    let mut names = vec![dict_slug(title)];
    let family = dict_slug(dict_family(title));
    if family != names[0] {
        names.push(family);
    }
    names
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The kind marks are kept under for a LAN offer's kind.
pub fn mark_kind(offer_kind: &str) -> &str {
    if offer_kind == "dict_bundle" {
        "dict"
    } else {
        offer_kind
    }
}

fn local_key(kind: &str, name: &str) -> String {
    format!("{kind}/{}", name.trim().to_lowercase())
}

fn valid(kind: &str, name: &str) -> bool {
    is_valid_asset_tombstone_kind(kind) && is_valid_asset_tombstone_name(name)
}

impl SyncTombstones {
    /// When a file with any of these names was last deleted on all devices
    /// (Unix ms, 0 = never). Android keeps the names in lower case.
    pub fn asset_mark<S: AsRef<str>>(&self, kind: &str, names: &[S]) -> u64 {
        let Some(marks) = self.deleted_assets.get(kind) else {
            return 0;
        };
        names
            .iter()
            .map(|n| n.as_ref().trim().to_lowercase())
            .flat_map(|n| {
                marks
                    .iter()
                    .filter(move |(m, _)| m.to_lowercase() == n)
                    .map(|(_, &ts)| ts)
            })
            .max()
            .unwrap_or(0)
    }
}

impl LocalSyncTombstones {
    fn asset_added<S: AsRef<str>>(&self, kind: &str, names: &[S]) -> u64 {
        names
            .iter()
            .filter_map(|n| self.asset_added_at.get(&local_key(kind, n.as_ref())))
            .copied()
            .max()
            .unwrap_or(0)
    }

    /// When a file here was added: as recorded, or else its own time.
    pub fn asset_added_or<S: AsRef<str>>(&self, kind: &str, names: &[S], mtime_ms: u64) -> u64 {
        match self.asset_added(kind, names) {
            0 => mtime_ms,
            at => at,
        }
    }

    fn set_asset_added<S: AsRef<str>>(&mut self, kind: &str, names: &[S], at: u64) {
        for n in names {
            let n = n.as_ref();
            if valid(kind, n) {
                let key = local_key(kind, n);
                self.ignored_assets.remove(&key);
                if at > 0 {
                    let e = self.asset_added_at.entry(key).or_insert(0);
                    *e = (*e).max(at);
                }
            }
        }
    }

    /// The user added the file here. It outlives every earlier deletion.
    pub fn record_asset_added<S: AsRef<str>>(&mut self, kind: &str, names: &[S], now_ms: u64) {
        let at = now_ms.max(self.synced.asset_mark(kind, names).saturating_add(1));
        self.set_asset_added(kind, names, at);
    }

    /// The file came from another device, which added it at `peer_added_at`. A
    /// deletion in between, not known here yet, still wins later.
    pub fn record_asset_synced<S: AsRef<str>>(
        &mut self,
        kind: &str,
        names: &[S],
        peer_added_at: u64,
    ) {
        self.set_asset_added(kind, names, peer_added_at);
    }

    /// The user deleted the file on all devices.
    pub fn record_asset_deleted_all<S: AsRef<str>>(
        &mut self,
        kind: &str,
        names: &[S],
        now_ms: u64,
    ) {
        let at = now_ms.max(self.asset_added(kind, names).saturating_add(1));
        for n in names {
            let key = local_key(kind, n.as_ref());
            self.asset_added_at.remove(&key);
            self.ignored_assets.remove(&key);
            self.record_asset_deleted(kind, n.as_ref(), at);
        }
    }

    /// The user deleted the file here only: it is not fetched again.
    pub fn record_asset_deleted_local<S: AsRef<str>>(&mut self, kind: &str, names: &[S]) {
        for n in names {
            if valid(kind, n.as_ref()) {
                let key = local_key(kind, n.as_ref());
                self.asset_added_at.remove(&key);
                self.ignored_assets.insert(key);
            }
        }
    }

    /// The user deleted a file of a kind that isn't synced: nothing to tell
    /// other devices, and sync may bring it back once it is turned on.
    pub fn forget_asset<S: AsRef<str>>(&mut self, kind: &str, names: &[S]) {
        for n in names {
            self.asset_added_at.remove(&local_key(kind, n.as_ref()));
        }
    }

    pub fn is_asset_ignored<S: AsRef<str>>(&self, kind: &str, names: &[S]) -> bool {
        names
            .iter()
            .any(|n| self.ignored_assets.contains(&local_key(kind, n.as_ref())))
    }

    /// Whether the file here was deleted on all devices after it was added.
    pub fn is_local_asset_deleted<S: AsRef<str>>(
        &self,
        kind: &str,
        names: &[S],
        mtime_ms: u64,
    ) -> bool {
        let mark = self.synced.asset_mark(kind, names);
        mark > 0 && mark > self.asset_added_or(kind, names, mtime_ms)
    }

    /// Whether another device's file was deleted on all devices after it was
    /// added there. An older app sends no time (0): then it is deleted unless
    /// that device knew of the deletion (`its_marks`) and offers it all the same.
    pub fn is_remote_asset_deleted<S: AsRef<str>>(
        &self,
        kind: &str,
        names: &[S],
        added_at: u64,
        its_marks: Option<&SyncTombstones>,
    ) -> bool {
        let mark = self.synced.asset_mark(kind, names);
        if mark == 0 {
            return false;
        }
        if added_at == 0 {
            return its_marks.is_none_or(|m| m.asset_mark(kind, names) < mark);
        }
        mark > added_at
    }

    /// The file stays although it was deleted on all devices, because nothing on
    /// this device syncs that kind. Turning it on later must not delete it.
    /// Returns whether anything changed.
    pub fn keep_asset<S: AsRef<str>>(&mut self, kind: &str, names: &[S], mtime_ms: u64) -> bool {
        if !self.is_local_asset_deleted(kind, names, mtime_ms) {
            return false;
        }
        let at = self.synced.asset_mark(kind, names).saturating_add(1);
        self.set_asset_added(kind, names, at);
        true
    }
}

/// One copy of a font, background or sound.
#[derive(Clone, Copy, Debug, Default)]
pub struct AssetCopy<'a> {
    pub bytes: u64,
    /// [`content_hash`], empty when unknown.
    pub hash: &'a str,
    /// Unix ms, 0 when unknown.
    pub modified_at: u64,
}

/// Whether `theirs` should replace `ours`. Without a time (an older app) the
/// file here stays: sizes alone don't tell which one is newer.
pub fn takes_copy(ours: Option<AssetCopy>, theirs: AssetCopy) -> bool {
    let Some(ours) = ours else { return true };
    let same = if ours.hash.is_empty() || theirs.hash.is_empty() {
        ours.bytes == theirs.bytes
    } else {
        ours.hash == theirs.hash
    };
    !same && theirs.modified_at > ours.modified_at
}

/// Dropbox's content hash of a file: SHA-256 over the SHA-256 of each 4 MiB
/// block. LAN uses it too, so a file is hashed once for both.
pub fn content_hash(mut r: impl Read) -> io::Result<String> {
    const BLOCK: usize = 4 << 20;
    let mut outer = Sha256::new();
    let mut block = Sha256::new();
    let mut in_block = 0usize;
    let mut buf = vec![0u8; 256 << 10];
    loop {
        let want = buf.len().min(BLOCK - in_block);
        let n = match r.read(&mut buf[..want]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        block.update(&buf[..n]);
        in_block += n;
        if in_block == BLOCK {
            outer.update(block.finalize_reset());
            in_block = 0;
        }
    }
    if in_block > 0 {
        outer.update(block.finalize());
    }
    Ok(hex(&outer.finalize()))
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct CachedHash {
    bytes: u64,
    mtime_ms: u64,
    hash: String,
}

/// The hashes of local files by path, size and time, kept in a small JSON file.
#[derive(Debug, Default)]
pub struct HashCache {
    path: std::path::PathBuf,
    map: BTreeMap<String, CachedHash>,
    dirty: bool,
}

pub fn mtime_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

impl HashCache {
    pub fn load(path: &Path) -> Self {
        let map = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path: path.to_owned(),
            map,
            dirty: false,
        }
    }

    /// The file's [`content_hash`], empty if it can't be read.
    pub fn of(&mut self, file: &Path) -> String {
        let Ok(meta) = std::fs::metadata(file) else {
            return String::new();
        };
        let (bytes, mtime) = (meta.len(), mtime_ms(file));
        let key = file.to_string_lossy().into_owned();
        if let Some(c) = self.map.get(&key)
            && c.bytes == bytes
            && c.mtime_ms == mtime
        {
            return c.hash.clone();
        }
        let Ok(hash) = std::fs::File::open(file).and_then(content_hash) else {
            return String::new();
        };
        self.map.insert(
            key,
            CachedHash {
                bytes,
                mtime_ms: mtime,
                hash: hash.clone(),
            },
        );
        self.dirty = true;
        hash
    }

    /// Write it back, without files that are gone.
    pub fn save(mut self) {
        if self.dirty {
            self.map.retain(|p, _| Path::new(p).is_file());
            if let Ok(b) = serde_json::to_vec(&self.map) {
                let _ = std::fs::write(&self.path, b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;

    #[test]
    fn deleted_and_added_again_stays() {
        let dict = dict_mark_names("CC-CEDICT [2026-11-16]");
        let mut pc = LocalSyncTombstones::default();
        let mut phone = LocalSyncTombstones::default();
        pc.record_asset_deleted_all("dict", &dict, 10 * DAY);
        assert!(phone.merge_remote(&pc.synced));
        assert!(phone.is_local_asset_deleted("dict", &dict, 5 * DAY));
        // Installed again later: by its recorded time, and by the file's own
        // time for one installed before times were recorded.
        assert!(!phone.is_local_asset_deleted("dict", &dict, 11 * DAY));
        phone.record_asset_added("dict", &dict, 11 * DAY);
        assert!(!phone.is_local_asset_deleted("dict", &dict, 5 * DAY));
        let at = phone.asset_added_or("dict", &dict, 0);
        assert!(!pc.is_remote_asset_deleted("dict", &dict, at, None));
        // Even with a clock that is behind.
        phone.record_asset_added("dict", &dict, DAY);
        assert!(!phone.is_local_asset_deleted("dict", &dict, 0));
        // Deleting it again wins again.
        pc.record_asset_synced("dict", &dict, at);
        pc.record_asset_deleted_all("dict", &dict, DAY);
        phone.merge_remote(&pc.synced);
        assert!(phone.is_local_asset_deleted("dict", &dict, 0));
    }

    #[test]
    fn a_mark_reaches_another_revision_but_no_other_dictionary() {
        let mut t = LocalSyncTombstones::default();
        t.record_asset_deleted_all("dict", &dict_mark_names("Jitendex.org [2026-11-23]"), DAY);
        let gone = |title: &str| t.is_local_asset_deleted("dict", &dict_mark_names(title), 1);
        assert!(gone("Jitendex.org [2026-11-23]"));
        assert!(gone("Jitendex.org [2026-12-20]"));
        assert!(gone("Jitendex.org"));
        assert!(!gone("CC-CEDICT [2026-11-23]"));
        assert_eq!(dict_family("JMdict [German]"), "JMdict [German]");
        assert_eq!(dict_family("JMdict [2026-01-02]"), "JMdict");
        assert_eq!(dict_family("[2026]"), "[2026]");
        assert_eq!(dict_mark_names("汉语大词典").len(), 1);
    }

    #[test]
    fn an_older_app_sends_no_times() {
        let font = ["LXGW.ttf"];
        let mut t = LocalSyncTombstones::default();
        t.record_asset_deleted_all("font", &font, DAY);
        // It hadn't heard of the deletion: deleted. It had, and offers it: added again.
        let mut peer = SyncTombstones::default();
        assert!(t.is_remote_asset_deleted("font", &font, 0, Some(&peer)));
        peer.merge(&t.synced);
        assert!(!t.is_remote_asset_deleted("font", &font, 0, Some(&peer)));
        assert!(t.is_remote_asset_deleted("font", &["lxgw.TTF"], DAY - 1, None));
        assert!(!t.is_remote_asset_deleted("font", &["other.ttf"], 0, None));
    }

    #[test]
    fn kept_where_the_kind_is_not_synced() {
        let mut t = LocalSyncTombstones::default();
        let names = dict_mark_names("Moe");
        t.record_asset_deleted("dict", &names[0], 10 * DAY);
        assert!(t.keep_asset("dict", &names, DAY));
        assert!(!t.is_local_asset_deleted("dict", &names, DAY));
        assert!(!t.keep_asset("dict", &names, DAY));
    }

    #[test]
    fn removed_here_only_is_not_fetched_until_added_again() {
        let mut t = LocalSyncTombstones::default();
        t.record_asset_deleted_local("vn_bg", &["a.jpg"]);
        assert!(t.is_asset_ignored("vn_bg", &["A.jpg"]));
        assert!(t.synced.is_empty(), "never sent");
        let back: LocalSyncTombstones =
            serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        t.record_asset_added("vn_bg", &["a.jpg"], DAY);
        assert!(!t.is_asset_ignored("vn_bg", &["a.jpg"]));
    }

    #[test]
    fn the_newer_copy_wins_even_with_the_same_size() {
        let c = |hash, modified_at| AssetCopy {
            bytes: 5,
            hash,
            modified_at,
        };
        assert!(takes_copy(None, c("a", 0)));
        assert!(takes_copy(Some(c("a", 1)), c("b", 2)));
        assert!(!takes_copy(Some(c("a", 2)), c("b", 1)));
        assert!(!takes_copy(Some(c("a", 1)), c("a", 9)));
        assert!(!takes_copy(Some(c("a", 1)), c("", 9)), "same size, no hash");
        assert!(!takes_copy(
            Some(c("a", 1)),
            AssetCopy {
                bytes: 9,
                ..Default::default()
            }
        ));
    }

    #[test]
    fn hashes_match_dropbox_and_are_cached() {
        // Block boundaries: one block is the hash of its hash.
        let one = hex(&Sha256::digest(Sha256::digest(b"abc")));
        assert_eq!(content_hash(&b"abc"[..]).unwrap(), one);
        assert_eq!(content_hash(&b""[..]).unwrap(), hex(&Sha256::digest(b"")));
        let big = vec![7u8; (4 << 20) + 1];
        let mut o = Sha256::new();
        o.update(Sha256::digest(&big[..4 << 20]));
        o.update(Sha256::digest(&big[4 << 20..]));
        assert_eq!(content_hash(&big[..]).unwrap(), hex(&o.finalize()));

        let dir = std::env::temp_dir().join(format!("yedu-hash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (f, c) = (dir.join("a.ttf"), dir.join("hashes.json"));
        std::fs::write(&f, b"abc").unwrap();
        let mut cache = HashCache::load(&c);
        assert_eq!(cache.of(&f), one);
        cache.save();
        let mut cache = HashCache::load(&c);
        assert_eq!(cache.of(&f), one);
        assert!(!cache.dirty);
        assert_eq!(cache.of(&dir.join("none")), "");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

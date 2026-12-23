//! One file, or one dictionary's folder, on its way between two devices. The
//! sender reads it in chunks through [`Source`], the receiver writes them
//! through [`Sink`]. An interrupted large one goes on where it stopped. Both
//! ends hash the whole content, so a mixed-up or changed file is never used.

use crate::bundle::{self, is_safe_file_name};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What is sent at a time.
pub const CHUNK: usize = 256 * 1024;
/// A smaller part of a file is not kept for next time.
pub const RESUME_FROM: u64 = 8 << 20;
/// Kept free on the receiver's disk.
pub const KEEP_FREE: u64 = 300 << 20;

const ABOUT: &str = "about.json";
const DATA: &str = "data";

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Part {
    pub name: String,
    pub bytes: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn changed() -> io::Error {
    io::Error::other("The file changed while it was being sent.")
}

/// Whether `bytes` more fit on the disk of `root`, with some left over.
pub fn fits(root: &Path, bytes: u64) -> bool {
    crate::manage::free_space(root).is_none_or(|free| free >= bytes.saturating_add(KEEP_FREE))
}

pub struct Source {
    parts: Vec<Part>,
    files: Vec<File>,
    /// The file being read, and what is left of it.
    at: usize,
    left: u64,
    hash: Sha256,
}

impl Source {
    /// Open a file, or every file of a dictionary's folder. All stay open, so a
    /// replaced file can't get mixed in.
    pub fn open(path: &Path) -> io::Result<Self> {
        let paths = if path.is_dir() {
            let names = bundle::files(path)?;
            names.into_iter().map(|f| (path.join(&f.0), f.0)).collect()
        } else {
            vec![(path.to_path_buf(), DATA.to_owned())]
        };
        let (mut parts, mut files) = (Vec::new(), Vec::new());
        for (path, name) in paths {
            let file = File::open(path)?;
            parts.push(Part {
                name,
                bytes: file.metadata()?.len(),
            });
            files.push(file);
        }
        let left = parts.first().map_or(0, |p| p.bytes);
        Ok(Self {
            parts,
            files,
            at: 0,
            left,
            hash: Sha256::new(),
        })
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub fn bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.bytes).sum()
    }

    /// Fill `buf`, as far as there is something left. 0 is the end.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            if self.at + 1 >= self.parts.len() {
                return Ok(0);
            }
            self.at += 1;
            self.left = self.parts[self.at].bytes;
        }
        let max = buf
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.files[self.at].read(&mut buf[..max])?;
        if n == 0 {
            return Err(changed());
        }
        self.hash.update(&buf[..n]);
        self.left -= n as u64;
        Ok(n)
    }

    /// Go past what the receiver has.
    pub fn skip(&mut self, mut bytes: u64) -> io::Result<()> {
        let mut buf = vec![0; CHUNK];
        while bytes > 0 {
            let max = buf.len().min(usize::try_from(bytes).unwrap_or(usize::MAX));
            match self.read(&mut buf[..max])? {
                0 => return Err(changed()),
                n => bytes -= n as u64,
            }
        }
        Ok(())
    }

    /// The hash of everything read, which must be the whole content.
    pub fn finish(self) -> String {
        hex(&self.hash.finalize())
    }
}

#[derive(Deserialize, Serialize)]
struct About {
    key: String,
    stamp: String,
    parts: Vec<Part>,
}

fn place(root: &Path, key: &str) -> PathBuf {
    root.join(&hex(&Sha256::digest(key.as_bytes()))[..24])
}

fn about(dir: &Path) -> Option<About> {
    serde_json::from_slice(&std::fs::read(dir.join(ABOUT)).ok()?).ok()
}

/// How much of each part is there. A later part only counts after a whole one.
fn stored(dir: &Path, parts: &[Part]) -> u64 {
    let mut sum = 0;
    for p in parts {
        let n = std::fs::metadata(dir.join("files").join(&p.name)).map_or(0, |m| m.len());
        if n > p.bytes {
            return 0;
        }
        sum += n;
        if n < p.bytes {
            break;
        }
    }
    sum
}

/// How much of `key` is here from an interrupted transfer. `stamp` tells one
/// version of the file from another.
pub fn have(root: &Path, key: &str, stamp: &str) -> u64 {
    let dir = place(root, key);
    about(&dir)
        .filter(|a| a.key == key && a.stamp == stamp)
        .map_or(0, |a| stored(&dir, &a.parts))
}

/// Delete what an interrupted transfer left more than two weeks ago.
pub fn prune(root: &Path) {
    let old = SystemTime::now() - Duration::from_secs(14 * 86_400);
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let about = e.path().join(ABOUT);
        if about
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < old)
        {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Where a file is received. An error is kept until [`Sink::finish`]: the caller
/// goes on reading what the sender sends, so that the next message is found.
pub struct Sink {
    dir: PathBuf,
    parts: Vec<Part>,
    at: usize,
    left: u64,
    done: u64,
    out: Option<File>,
    hash: Sha256,
    error: Option<String>,
}

impl Sink {
    /// `offset` is where the sender begins: 0, or what [`have`] returned.
    pub fn open(root: &Path, key: &str, stamp: &str, parts: Vec<Part>, offset: u64) -> Self {
        let mut sink = Self {
            dir: place(root, key),
            left: parts.first().map_or(0, |p| p.bytes),
            parts,
            at: 0,
            done: 0,
            out: None,
            hash: Sha256::new(),
            error: None,
        };
        sink.error = sink.start(root, key, stamp, offset).err();
        sink
    }

    fn start(&mut self, root: &Path, key: &str, stamp: &str, offset: u64) -> Result<(), String> {
        let mut names = std::collections::BTreeSet::new();
        if self.parts.is_empty()
            || !self
                .parts
                .iter()
                .all(|p| is_safe_file_name(&p.name) && names.insert(p.name.to_lowercase()))
        {
            return Err("The file list is not valid.".into());
        }
        let files = self.dir.join("files");
        if offset == 0 {
            let _ = std::fs::remove_dir_all(&self.dir);
            std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
            let total: u64 = self.parts.iter().map(|p| p.bytes).sum();
            if !fits(root, total) {
                return Err("There is not enough free space.".into());
            }
            let about = About {
                key: key.into(),
                stamp: stamp.into(),
                parts: self.parts.clone(),
            };
            let about = serde_json::to_vec(&about).map_err(|e| e.to_string())?;
            return std::fs::write(self.dir.join(ABOUT), about).map_err(|e| e.to_string());
        }
        let known = about(&self.dir).is_some_and(|a| a.stamp == stamp && a.parts == self.parts);
        if !known || stored(&self.dir, &self.parts) != offset {
            let _ = std::fs::remove_dir_all(&self.dir);
            return Err(
                "The part received earlier no longer fits. It starts over next time.".into(),
            );
        }
        // The hash is of the whole content, so read what is here.
        let mut buf = vec![0; CHUNK];
        while self.done < offset {
            self.next_part();
            let mut file = std::fs::OpenOptions::new()
                .read(true)
                .append(true)
                .open(files.join(&self.parts[self.at].name))
                .map_err(|e| e.to_string())?;
            loop {
                let n = file.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                self.hash.update(&buf[..n]);
                self.done += n as u64;
                self.left -= n as u64;
            }
            file.seek(io::SeekFrom::End(0)).map_err(|e| e.to_string())?;
            self.out = Some(file);
        }
        Ok(())
    }

    /// Move on from a whole part.
    fn next_part(&mut self) {
        while self.left == 0 && self.at + 1 < self.parts.len() {
            self.at += 1;
            self.left = self.parts[self.at].bytes;
            self.out = None;
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        if self.error.is_none() {
            self.error = self.try_write(bytes).err();
        }
    }

    fn try_write(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        while !bytes.is_empty() {
            self.next_part();
            if self.left == 0 {
                return Err("More arrived than was announced.".into());
            }
            if self.out.is_none() {
                let path = self.dir.join("files").join(&self.parts[self.at].name);
                self.out = Some(File::create(path).map_err(|e| e.to_string())?);
            }
            let n = bytes
                .len()
                .min(usize::try_from(self.left).unwrap_or(usize::MAX));
            let out = self.out.as_mut().unwrap();
            out.write_all(&bytes[..n]).map_err(|e| e.to_string())?;
            self.hash.update(&bytes[..n]);
            self.left -= n as u64;
            self.done += n as u64;
            bytes = &bytes[n..];
        }
        Ok(())
    }

    /// Check the content against the sender's hash. Returns the file, or the
    /// folder of a dictionary, to be moved to its place. Then [`clear`] the rest.
    pub fn finish(mut self, sha256: &str) -> Result<PathBuf, String> {
        if self.error.is_none() {
            // A part of 0 bytes has had no write.
            let files = self.dir.join("files");
            for p in self.parts.iter().filter(|p| p.bytes == 0) {
                if let Err(e) = File::create(files.join(&p.name)) {
                    self.error = Some(e.to_string());
                }
            }
            let total: u64 = self.parts.iter().map(|p| p.bytes).sum();
            if self.done != total {
                self.error = Some("The transfer ended early.".into());
            } else if hex(&self.hash.finalize_reset()) != sha256 {
                self.error =
                    Some("The file was damaged on the way. It starts over next time.".into());
                self.done = 0;
            }
        }
        self.out = None;
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.done = u64::MAX;
        let files = self.dir.join("files");
        Ok(match self.parts.as_slice() {
            [one] if one.name == DATA => files.join(DATA),
            _ => files,
        })
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.out = None;
        if self.done < RESUME_FROM {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Delete what is left of `key` after its file was moved.
pub fn clear(root: &Path, key: &str) {
    let _ = std::fs::remove_dir_all(place(root, key));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Send up to `stop` bytes, as over a connection.
    fn send(from: &Path, root: &Path, key: &str, stop: u64) -> (u64, Result<PathBuf, String>) {
        let mut source = Source::open(from).unwrap();
        let offset = have(root, key, "v1");
        source.skip(offset).unwrap();
        let mut sink = Sink::open(root, key, "v1", source.parts().to_vec(), offset);
        let (mut buf, mut sent) = (vec![0; CHUNK], offset);
        while sent < stop {
            let n = source.read(&mut buf).unwrap();
            if n == 0 {
                return (offset, sink.finish(&source.finish()));
            }
            sink.write(&buf[..n]);
            sent += n as u64;
        }
        (offset, Err("cut".into()))
    }

    fn content(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i / 7) as u8 ^ seed).collect()
    }

    #[test]
    fn a_large_dictionary_goes_on_where_it_stopped() {
        let t = tempfile::tempdir().unwrap();
        let (from, root) = (t.path().join("dict"), t.path().join("tmp"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        for (name, bytes) in [
            ("a.bin", content(5 << 20, 1)),
            ("b.bin", Vec::new()),
            ("c.bin", content(9 << 20, 2)),
            ("meta.json", b"{}".to_vec()),
        ] {
            std::fs::write(from.join(name), bytes).unwrap();
        }
        assert!(send(&from, &root, "dict/x", 10 << 20).1.is_err());
        assert_eq!(have(&root, "dict/x", "v2"), 0, "another version");
        let (offset, got) = send(&from, &root, "dict/x", u64::MAX);
        assert_eq!(offset, 10 << 20);
        let got = got.unwrap();
        for (name, _) in bundle::files(&from).unwrap() {
            assert!(
                std::fs::read(got.join(&name)).unwrap() == std::fs::read(from.join(&name)).unwrap(),
                "{name}"
            );
        }
        clear(&root, "dict/x");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn small_changed_and_unsafe_files_leave_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (from, root) = (t.path().join("book"), t.path().join("tmp"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&from, content(1 << 20, 3)).unwrap();
        assert!(send(&from, &root, "book/1", 1 << 19).1.is_err());
        assert_eq!(have(&root, "book/1", "v1"), 0, "too small to keep");
        assert!(send(&from, &root, "book/1", u64::MAX).1.unwrap().is_file());

        // The same length, other content than the part received before.
        std::fs::write(&from, content(12 << 20, 4)).unwrap();
        assert!(send(&from, &root, "book/2", 9 << 20).1.is_err());
        std::fs::write(&from, content(12 << 20, 5)).unwrap();
        let (offset, r) = send(&from, &root, "book/2", u64::MAX);
        assert_eq!(offset, 9 << 20);
        assert!(r.unwrap_err().contains("damaged"));
        assert_eq!(have(&root, "book/2", "v1"), 0, "starts over");

        for name in ["../x", ".x", "a/b"] {
            let part = Part {
                name: name.into(),
                bytes: 1,
            };
            let mut sink = Sink::open(&root, "k", "v", vec![part], 0);
            sink.write(b"x");
            assert!(sink.finish("").is_err());
        }
        assert!(!t.path().join("x").exists());
    }
}

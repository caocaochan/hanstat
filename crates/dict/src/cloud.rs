//! Files to and from Dropbox, whatever their size. A large file goes in parts:
//! one that takes too long is a dead connection, and after a break the transfer
//! goes on at the last full part, also in a later sync. Dropbox takes at most
//! 150 MB in one request; its upload sessions last 7 days.

use hanstat_reading_core::sync_assets::content_hash;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The size of a part. Files up to this size go in one request.
pub const PART: u64 = 8 << 20;
const SESSION_LIFE: u64 = 6 * 86_400;
const SESSIONS: &str = "uploads.json";

/// A file in the app's Dropbox folder.
#[derive(Clone, Debug, Default)]
pub struct CloudFile {
    pub path: String,
    pub bytes: u64,
    /// Dropbox's content hash ([`content_hash`]).
    pub hash: String,
    /// When it was uploaded, Unix ms.
    pub server_ms: u64,
    /// The time the uploading device gave it, Unix ms.
    pub client_ms: u64,
}

impl CloudFile {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }

    /// When it was added, to compare with a deletion mark. At least 1: a file
    /// that is there was added at some time.
    pub fn added_ms(&self) -> u64 {
        self.server_ms.max(1)
    }
}

/// What Dropbox answered to a part of an upload.
#[derive(Clone, Debug, PartialEq)]
pub enum Uploaded {
    /// The session to send the next part to.
    Session(String),
    /// Dropbox has this many bytes, not as many as were assumed.
    At(u64),
    /// The session has ended or is unknown.
    Gone,
    Done,
}

/// The app's Dropbox client.
pub trait Cloud {
    /// The files of a folder. A folder that isn't there is empty; any other
    /// problem is an error, never an empty list.
    fn list(&self, folder: &str) -> Result<Vec<CloudFile>, String>;
    /// A file that isn't there is no error.
    fn delete(&self, path: &str) -> Result<(), String>;
    /// Part of a file.
    fn read(&self, path: &str, start: u64, len: u64) -> Result<Vec<u8>, String>;
    /// A small file. `modified_at` (Unix ms, 0 for none) is kept with it.
    fn write(&self, path: &str, data: &[u8], modified_at: u64) -> Result<(), String>;
    /// `upload_session/start` without a session.
    fn append(&self, session: Option<&str>, offset: u64, data: &[u8]) -> Result<Uploaded, String>;
    /// `upload_session/finish`, with no more data.
    fn finish(
        &self,
        session: &str,
        offset: u64,
        path: &str,
        modified_at: u64,
    ) -> Result<Uploaded, String>;
    /// How many bytes are free. `None` if Dropbox doesn't say.
    fn free(&self) -> Option<u64>;
    /// `done` of `total` bytes, now at `what`. Sending or receiving is `sends`.
    fn progress(&self, _sends: bool, _what: &str, _done: u64, _total: u64) {}
}

/// Where a file is in all that is to be moved.
#[derive(Clone, Copy, Debug, Default)]
pub struct Span<'a> {
    pub what: &'a str,
    pub before: u64,
    pub total: u64,
}

impl<'a> Span<'a> {
    /// Only this file.
    pub fn of(what: &'a str, bytes: u64) -> Self {
        Self {
            what,
            before: 0,
            total: bytes,
        }
    }

    /// Never above the total: a packed file is a little larger than its parts.
    fn at(&self, done: u64) -> u64 {
        (self.before + done).min(self.total)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Session {
    id: String,
    hash: String,
    sent: u64,
    at: u64,
}

fn sessions(dir: &Path) -> BTreeMap<String, Session> {
    let mut all: BTreeMap<String, Session> = std::fs::read(dir.join(SESSIONS))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let oldest = now().saturating_sub(SESSION_LIFE);
    all.retain(|_, s| s.at > oldest);
    all
}

fn save(dir: &Path, all: &BTreeMap<String, Session>) {
    let file = dir.join(SESSIONS);
    if all.is_empty() {
        let _ = std::fs::remove_file(file);
    } else if let Ok(json) = serde_json::to_vec(all) {
        let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(file, json));
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn text(e: io::Error) -> String {
    e.to_string()
}

/// Upload `from`. `dir` keeps what is needed to go on after a break.
pub fn upload(
    cloud: &dyn Cloud,
    dir: &Path,
    path: &str,
    from: &Path,
    modified_at: u64,
    span: Span,
) -> Result<(), String> {
    let mut file = File::open(from).map_err(text)?;
    let bytes = file.metadata().map_err(text)?.len();
    if bytes == 0 {
        return Err("The file is empty.".into());
    }
    let tell = |done| cloud.progress(true, span.what, span.at(done), span.total);
    tell(0);
    let mut part = Vec::new();
    if bytes <= PART {
        file.read_to_end(&mut part).map_err(text)?;
        cloud.write(path, &part, modified_at)?;
        tell(bytes);
        return Ok(());
    }
    let hash = content_hash(&mut file).map_err(text)?;
    let mut all = sessions(dir);
    let mut open = all.remove(path).filter(|s| s.hash == hash);
    let mut restarted = 0;
    loop {
        let sent = open.as_ref().map_or(0, |s| s.sent).min(bytes);
        let answer = if let Some(s) = open.as_ref().filter(|_| sent == bytes) {
            cloud.finish(&s.id, sent, path, modified_at)?
        } else {
            part.clear();
            file.seek(SeekFrom::Start(sent)).map_err(text)?;
            (&mut file)
                .take(PART)
                .read_to_end(&mut part)
                .map_err(text)?;
            if part.is_empty() {
                return Err("The file changed during the upload.".into());
            }
            cloud.append(open.as_ref().map(|s| s.id.as_str()), sent, &part)?
        };
        match answer {
            Uploaded::Done => break,
            Uploaded::Session(id) => {
                let sent = sent + part.len() as u64;
                open = Some(Session {
                    id,
                    hash: hash.clone(),
                    sent,
                    at: open.map_or_else(now, |s| s.at),
                });
                tell(sent);
            }
            // The answer to the last part was lost.
            Uploaded::At(there) if there != sent && restarted < 3 => {
                restarted += 1;
                if let Some(s) = &mut open {
                    s.sent = there;
                }
            }
            Uploaded::Gone if open.is_some() && restarted < 3 => {
                // Or it was the answer to the end that was lost.
                if sent == bytes && is_there(cloud, path, &hash) {
                    break;
                }
                restarted += 1;
                open = None;
            }
            _ => return Err("Dropbox did not accept the upload.".into()),
        }
        match &open {
            Some(s) => all.insert(path.to_owned(), s.clone()),
            None => all.remove(path),
        };
        save(dir, &all);
    }
    all.remove(path);
    save(dir, &all);
    Ok(())
}

fn is_there(cloud: &dyn Cloud, path: &str, hash: &str) -> bool {
    let folder = path.rsplit_once('/').map_or("", |p| p.0);
    cloud.list(folder).is_ok_and(|all| {
        all.iter()
            .any(|f| f.hash == hash && f.path.to_lowercase() == path.to_lowercase())
    })
}

fn part_file(dir: &Path, f: &CloudFile) -> PathBuf {
    let name: String = f.hash.chars().filter(char::is_ascii_alphanumeric).collect();
    dir.join(if name.is_empty() { "file" } else { &name })
        .with_extension("part")
}

/// Download `f` to `to`, which must be on the same disk as `dir`.
pub fn download(
    cloud: &dyn Cloud,
    dir: &Path,
    f: &CloudFile,
    to: &Path,
    span: Span,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(text)?;
    let tmp = part_file(dir, f);
    if f.hash.is_empty() {
        // Nothing to tell whether it is still the same file.
        let _ = std::fs::remove_file(&tmp);
    }
    let mut done = std::fs::metadata(&tmp).map_or(0, |m| m.len());
    if done > f.bytes {
        let _ = std::fs::remove_file(&tmp);
        done = 0;
    }
    if !crate::transfer::fits(dir, f.bytes - done) {
        return Err("There is not enough free space on this device.".into());
    }
    let tell = |done| cloud.progress(false, span.what, span.at(done), span.total);
    tell(done);
    let mut out = File::options()
        .create(true)
        .append(true)
        .open(&tmp)
        .map_err(text)?;
    while done < f.bytes {
        let part = cloud.read(&f.path, done, PART.min(f.bytes - done))?;
        if part.is_empty() || part.len() as u64 > f.bytes - done {
            return Err("Dropbox sent an unexpected answer.".into());
        }
        out.write_all(&part).map_err(text)?;
        done += part.len() as u64;
        tell(done);
    }
    out.flush().map_err(text)?;
    drop(out);
    if !f.hash.is_empty() {
        let got = File::open(&tmp).and_then(content_hash).map_err(text)?;
        if got != f.hash {
            let _ = std::fs::remove_file(&tmp);
            return Err("The file changed during the download, or arrived damaged.".into());
        }
    }
    std::fs::rename(&tmp, to).map_err(text)
}

/// Remove downloads that broke off more than a week ago.
pub fn prune(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    for f in files.flatten() {
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
            t.elapsed()
                .is_ok_and(|age| age > Duration::from_secs(7 * 86_400))
        });
        if old {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Bytes, uploaded at, file time.
    type Stored = (Vec<u8>, u64, u64);

    /// A Dropbox in memory.
    #[derive(Default)]
    pub(crate) struct Fake {
        /// By path.
        pub files: RefCell<BTreeMap<String, Stored>>,
        /// What was downloaded.
        pub fetched: RefCell<Vec<String>>,
        pub now: Cell<u64>,
        pub broken: Cell<bool>,
        pub free: Cell<Option<u64>>,
        pub sessions: RefCell<BTreeMap<String, Vec<u8>>>,
        /// Requests with file data until the connection breaks.
        pub left: Cell<Option<u32>>,
        /// The next part arrives, but not its answer.
        pub lose_answer: Cell<bool>,
        pub moved: Cell<u64>,
    }

    impl Fake {
        pub fn put(&self, path: &str, bytes: &[u8], at: u64) {
            let file = (bytes.to_vec(), at, at);
            self.files.borrow_mut().insert(path.into(), file);
        }
        pub fn names(&self) -> Vec<String> {
            self.files.borrow().keys().cloned().collect()
        }
        fn ask(&self, bytes: usize) -> Result<(), String> {
            if let Some(n) = self.left.get() {
                if n == 0 {
                    return Err("no answer".into());
                }
                self.left.set(Some(n - 1));
            }
            self.moved.set(self.moved.get() + bytes as u64);
            Ok(())
        }
    }

    impl Cloud for Fake {
        fn list(&self, folder: &str) -> Result<Vec<CloudFile>, String> {
            if self.broken.get() {
                return Err("no answer".into());
            }
            let files = self.files.borrow();
            let here = files
                .iter()
                .filter(|(p, _)| p.starts_with(&format!("{folder}/")));
            Ok(here
                .map(|(p, (b, server_ms, client_ms))| CloudFile {
                    path: p.clone(),
                    bytes: b.len() as u64,
                    hash: content_hash(b.as_slice()).unwrap(),
                    server_ms: *server_ms,
                    client_ms: *client_ms,
                })
                .collect())
        }
        fn delete(&self, path: &str) -> Result<(), String> {
            self.files.borrow_mut().remove(path);
            Ok(())
        }
        fn read(&self, path: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
            self.ask(len as usize)?;
            let files = self.files.borrow();
            let bytes = &files.get(path).ok_or("not there")?.0;
            Ok(bytes[start as usize..(start + len) as usize].to_vec())
        }
        fn write(&self, path: &str, data: &[u8], modified_at: u64) -> Result<(), String> {
            self.ask(data.len())?;
            let file = (data.to_vec(), self.now.get(), modified_at);
            self.files.borrow_mut().insert(path.into(), file);
            Ok(())
        }
        fn append(&self, id: Option<&str>, offset: u64, data: &[u8]) -> Result<Uploaded, String> {
            self.ask(data.len())?;
            let mut all = self.sessions.borrow_mut();
            let id = id.map_or_else(|| format!("s{}", all.len()), str::to_owned);
            if offset == 0 {
                all.insert(id.clone(), vec![]);
            }
            let Some(there) = all.get_mut(&id) else {
                return Ok(Uploaded::Gone);
            };
            if there.len() as u64 != offset {
                return Ok(Uploaded::At(there.len() as u64));
            }
            there.extend_from_slice(data);
            if self.lose_answer.take() {
                return Err("no answer".into());
            }
            Ok(Uploaded::Session(id))
        }
        fn finish(&self, id: &str, offset: u64, path: &str, at: u64) -> Result<Uploaded, String> {
            let Some(data) = self.sessions.borrow_mut().remove(id) else {
                return Ok(Uploaded::Gone);
            };
            assert_eq!(data.len() as u64, offset);
            let file = (data, self.now.get(), at);
            self.files.borrow_mut().insert(path.into(), file);
            Ok(Uploaded::Done)
        }
        fn free(&self) -> Option<u64> {
            self.free.get()
        }
        fn progress(&self, sends: bool, what: &str, done: u64, total: u64) {
            assert!(done <= total, "{what}: {done} of {total}");
            let mut fetched = self.fetched.borrow_mut();
            if !sends && fetched.last().is_none_or(|w| w != what) {
                fetched.push(what.into());
            }
        }
    }

    const MB: u64 = 1 << 20;

    fn big(dir: &Path) -> (PathBuf, Vec<u8>) {
        let data: Vec<u8> = (0..(20 * MB / 4) as u32)
            .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect();
        let file = dir.join("big");
        std::fs::write(&file, &data).unwrap();
        (file, data)
    }

    #[test]
    fn a_large_upload_goes_on_where_it_broke_off() {
        let t = tempfile::tempdir().unwrap();
        let (file, data) = big(t.path());
        let (dir, cloud) = (t.path().join("cloud"), Fake::default());
        let up = || upload(&cloud, &dir, "/a/big", &file, 5_000, Span::default());
        cloud.left.set(Some(1));
        assert!(up().is_err());
        assert!(cloud.names().is_empty());
        cloud.left.set(None);
        // The second part arrives, but nobody hears of it.
        cloud.lose_answer.set(true);
        assert!(up().is_err());
        up().unwrap();
        let (there, _, at) = cloud.files.borrow()["/a/big"].clone();
        assert!(there == data && at == 5_000);
        assert!(cloud.moved.get() < 32 * MB, "{}", cloud.moved.get());
        assert!(!dir.join(SESSIONS).exists());

        // A session Dropbox has forgotten starts over.
        cloud.left.set(Some(1));
        assert!(up().is_err());
        cloud.left.set(None);
        cloud.sessions.borrow_mut().clear();
        up().unwrap();
        assert!(cloud.files.borrow()["/a/big"].0 == data);
    }

    #[test]
    fn a_large_download_goes_on_and_is_checked() {
        let t = tempfile::tempdir().unwrap();
        let (_, data) = big(t.path());
        let (dir, to) = (t.path().join("cloud"), t.path().join("got"));
        let cloud = Fake::default();
        cloud.put("/a/big", &data, 1);
        let mut f = cloud.list("/a").unwrap().remove(0);
        cloud.left.set(Some(2));
        assert!(download(&cloud, &dir, &f, &to, Span::default()).is_err());
        cloud.left.set(None);
        cloud.moved.set(0);
        download(&cloud, &dir, &f, &to, Span::default()).unwrap();
        assert!(std::fs::read(&to).unwrap() == data);
        assert_eq!(cloud.moved.get(), 4 * MB, "only the rest");
        // Another file than the one that was listed.
        f.hash = content_hash(&b"other"[..]).unwrap();
        assert!(download(&cloud, &dir, &f, &to, Span::default()).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}

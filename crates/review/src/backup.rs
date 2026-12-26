//! Copies of `review.db`, compressed: one a day, the newest seven, and one
//! before anything big such as an import. Pictures and sounds are not in them,
//! they are never changed and only deleted when no note uses them.

use crate::store::{self, Store, now_ms};
use crate::{Error, Result, said, undo};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};

const DAILY: &str = "daily";
const KEPT: usize = 7;

/// A copy, as listed in Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub path: PathBuf,
    pub at: i64,
    /// `daily`, or before what it was made, such as `import`.
    pub why: String,
    pub size: u64,
}

/// What is in a backup, to show before restoring it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contents {
    pub notes: u32,
    pub cards: u32,
    pub reviews: u32,
}

fn contents(db: &Connection) -> Result<Contents> {
    let count = |table: &str| {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
            r.get::<_, u32>(0)
        })
    };
    Ok(Contents {
        notes: count("notes")?,
        cards: count("cards")?,
        reviews: count("reviews")?,
    })
}

/// A file that is deleted unless it was renamed.
pub(crate) struct Part(pub PathBuf);
impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) fn part(beside: &Path) -> Part {
    let mut name = beside.as_os_str().to_owned();
    name.push(format!(".{:x}.part", store::new_id()));
    Part(name.into())
}

/// Writes the cards to `to`, a plain database. Works from any connection and
/// doesn't hold up answers meanwhile.
pub fn copy(db: &Connection, to: &Path) -> Result<()> {
    let part = part(to);
    let path = part
        .0
        .to_str()
        .ok_or_else(|| Error::Said("The folder has an unreadable name.".into()))?;
    db.execute("VACUUM INTO ?1", [path])?;
    let copy = Connection::open(&part.0)?;
    undo::clear(&copy)?;
    copy.close().map_err(|(_, e)| e)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&part.0)?
        .sync_all()?;
    fs::rename(&part.0, to)?;
    Ok(())
}

/// A copy in the folder of backups. Of the daily ones the newest seven stay,
/// and of the others too.
pub fn keep(db: &Connection, dir: &Path, why: &str) -> Result<Copy> {
    if why.is_empty() || !why.bytes().all(|b| b.is_ascii_lowercase()) {
        return said("A backup needs a plain name.");
    }
    fs::create_dir_all(dir)?;
    let at = now_ms();
    let to = dir.join(format!("review-{at}-{why}.db.zst"));
    let plain = part(&to);
    copy(db, &plain.0)?;
    let packed = part(&to);
    let mut file = fs::File::create(&packed.0)?;
    zstd::stream::copy_encode(fs::File::open(&plain.0)?, &mut file, 3)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&packed.0, &to)?;
    let all = list(dir)?;
    for daily in [true, false] {
        for old in all.iter().filter(|c| (c.why == DAILY) == daily).skip(KEPT) {
            fs::remove_file(&old.path)?;
        }
    }
    Ok(Copy {
        size: fs::metadata(&to)?.len(),
        path: to,
        at,
        why: why.to_owned(),
    })
}

/// Today's copy, if there is none yet. For the background, after the cards
/// were opened.
pub fn daily(db: &Connection, dir: &Path) -> Result<Option<Copy>> {
    const DAY: i64 = 86_400_000;
    let fresh = |c: &Copy| c.why == DAILY && (0..DAY).contains(&(now_ms() - c.at));
    if list(dir)?.iter().any(fresh) {
        Ok(None)
    } else {
        keep(db, dir, DAILY).map(Some)
    }
}

/// Newest first.
pub fn list(dir: &Path) -> Result<Vec<Copy>> {
    let mut out = vec![];
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let parts = name
            .to_str()
            .and_then(|n| n.strip_prefix("review-")?.strip_suffix(".db.zst"));
        let Some((at, why)) = parts.and_then(|p| p.split_once('-')) else {
            continue;
        };
        let Ok(at) = at.parse() else { continue };
        out.push(Copy {
            path: entry.path(),
            at,
            why: why.to_owned(),
            size: entry.metadata()?.len(),
        });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.at));
    Ok(out)
}

/// Closed before the unpacked file is deleted: Windows needs that order.
struct Opened {
    db: Connection,
    _part: Option<Part>,
}

/// Opens a copy, packed or not, without changing it.
fn open(from: &Path, beside: &Path) -> Result<Opened> {
    let packed = from.extension().is_some_and(|e| e == "zst");
    let unpacked = if packed {
        let part = part(beside);
        zstd::stream::copy_decode(fs::File::open(from)?, fs::File::create(&part.0)?)
            .map_err(|_| Error::Damaged)?;
        Some(part)
    } else {
        None
    };
    let path = unpacked.as_ref().map_or(from, |p| &p.0);
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if store::check(&db)? == 0 {
        return said("This file doesn't hold cards of 夜读.");
    }
    let fine: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if fine != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Error::Damaged);
    }
    Ok(Opened {
        db,
        _part: unpacked,
    })
}

/// Writes a compressed copy of `db` to `to` (used by `.yedubak` backup export).
pub fn write_zst(db: &Connection, to: &Path) -> Result<()> {
    let plain = part(to);
    copy(db, &plain.0)?;
    let packed = part(to);
    let mut file = fs::File::create(&packed.0)?;
    zstd::stream::copy_encode(fs::File::open(&plain.0)?, &mut file, 3)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&packed.0, to)?;
    Ok(())
}

/// Opens a verified read-only copy of a backup (`plain` or `.zst`) and passes it
/// to `f` before cleaning up any unpacked temporary file.
pub fn with_opened<T>(
    from: &Path,
    scratch: &Path,
    f: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    let opened = open(from, &scratch.join("merge"))?;
    f(&opened.db)
}

/// What a copy holds. `scratch` is a folder for unpacking it.
pub fn look(from: &Path, scratch: &Path) -> Result<Contents> {
    contents(&open(from, &scratch.join("look"))?.db)
}

impl Store {
    /// All cards as they were in the copy `from`. The present ones are kept
    /// in `dir` first. Other connections may stay open, and if it fails
    /// nothing has changed.
    pub fn restore(&mut self, from: &Path, dir: &Path) -> Result<Contents> {
        fs::create_dir_all(dir)?;
        let copy = open(from, &dir.join("restore"))?;
        keep(self, dir, "restore")?;
        let db = self.raw();
        undo::stop_listening(db)?;
        let run = rusqlite::backup::Backup::new(&copy.db, db)
            .and_then(|b| b.run_to_completion(1024, std::time::Duration::from_millis(1), None));
        // The triggers come back also if it failed.
        let migrated = store::migrate(db);
        undo::listen(db)?;
        run?;
        migrated?;
        contents(db)
    }
}

/// Moves a damaged `review.db` out of the way, so that a backup can be
/// restored into a new one. Nothing is deleted. The new name.
pub fn set_aside(path: &Path) -> Result<PathBuf> {
    let with = |s: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(s);
        PathBuf::from(name)
    };
    let to = format!(".damaged-{}", now_ms());
    // What the journal holds belongs to the damaged file.
    for journal in ["-wal", "-shm"] {
        match fs::rename(with(journal), with(&format!("{to}{journal}"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    fs::rename(path, with(&to))?;
    Ok(with(&to))
}

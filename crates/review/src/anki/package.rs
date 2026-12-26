//! `.apkg`, `.colpkg` and Anki's own collection.
//!
//! A package can come from anybody: names in it never become paths, and what
//! is unpacked has a limit.

use super::wire;
use crate::backup::{Part, part};
use crate::{Error, Result, said};
use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;
use zip::ZipArchive;

const MB: u64 = 1 << 20;
/// Of one picture or sound: it is read into memory.
pub const LARGEST_MEDIA: u64 = 100 * MB;
const LARGEST_DATABASE: u64 = 4096 * MB;
const MOST_FILES: usize = 500_000;

type Zip = ZipArchive<BufReader<File>>;

struct Entry {
    /// Its number, the name inside the archive.
    file: String,
    size: u64,
}

enum Files {
    Zip {
        zip: Box<Zip>,
        /// By the name the notes use.
        entries: HashMap<String, Entry>,
        packed: bool,
        /// How much may still be unpacked.
        left: u64,
    },
    Folder(PathBuf),
}

/// Where cards come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// `.apkg` or `.colpkg`.
    File(PathBuf),
    /// A copy of a collection, and Anki's own folder of pictures and sounds.
    Collection { copy: PathBuf, media: PathBuf },
}

impl Origin {
    pub fn open(&self, scratch: &Path) -> Result<Package> {
        match self {
            Self::File(path) => Package::open(path, scratch),
            Self::Collection { copy, media } => Package::collection(copy, media),
        }
    }
}

/// An open file of Anki.
pub struct Package {
    // Closed before the file is deleted.
    pub(crate) db: Connection,
    files: Files,
    _part: Option<Part>,
}

fn newer<T>() -> Result<T> {
    said(
        "This file is from a newer Anki. In Anki, export again with “Support older Anki versions” switched on.",
    )
}

fn broken(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) if e.kind() != io::ErrorKind::UnexpectedEof => Error::Io(e),
        _ => Error::Said("This file is damaged or not from Anki.".into()),
    }
}

/// Reads at most `most` bytes. More is an error, not a part of it.
fn read(from: impl Read, most: u64) -> Result<Vec<u8>> {
    let mut out = vec![];
    from.take(most + 1).read_to_end(&mut out)?;
    if out.len() as u64 > most {
        return said("A part of this file is too large.");
    }
    Ok(out)
}

fn unpacked<'a>(from: impl Read + 'a, packed: bool) -> Result<Box<dyn Read + 'a>> {
    Ok(if packed {
        Box::new(zstd::Decoder::new(from)?)
    } else {
        Box::new(from)
    })
}

impl Package {
    /// Opens `.apkg` or `.colpkg`. The database is unpacked into `scratch`,
    /// until the package is dropped.
    pub fn open(path: &Path, scratch: &Path) -> Result<Self> {
        let size = fs::metadata(path)?.len();
        let mut zip = Zip::new(BufReader::new(File::open(path)?)).map_err(broken)?;
        if zip.len() > MOST_FILES {
            return said("There are too many files in this package.");
        }
        let has = |zip: &Zip, name: &str| zip.index_for_name(name).is_some();
        let version = if has(&zip, "meta") {
            let meta = read(zip.by_name("meta").map_err(broken)?, 1024)?;
            let meta = wire::fields(&meta)?;
            meta.iter().find(|f| f.0 == 1).map_or(0, |f| f.1.number())
        } else if has(&zip, "collection.anki21") {
            2
        } else {
            1
        };
        let (name, packed) = match version {
            1 => ("collection.anki2", false),
            2 => ("collection.anki21", false),
            3 => ("collection.anki21b", true),
            _ => return newer(),
        };
        if !has(&zip, name) {
            return said("There are no cards in this file. Is it from Anki?");
        }
        fs::create_dir_all(scratch)?;
        let part = part(&scratch.join("anki"));
        {
            let from = unpacked(zip.by_name(name).map_err(broken)?, packed)?;
            let mut to = File::create(&part.0)?;
            // A database shrinks to a tenth, not to a thousandth.
            let most = LARGEST_DATABASE.min(size * 200 + 64 * MB);
            if io::copy(&mut from.take(most + 1), &mut to).map_err(cut)? > most {
                return said("The cards in this file would be too large when unpacked.");
            }
        }
        let list = match zip.by_name("media") {
            Ok(f) => read(unpacked(f, packed)?, 64 * MB)?,
            Err(zip::result::ZipError::FileNotFound) => vec![],
            Err(e) => return Err(broken(e)),
        };
        let entries = media(&list, packed, &mut zip)?;
        Ok(Self {
            db: database(&part.0)?,
            files: Files::Zip {
                zip: Box::new(zip),
                entries,
                packed,
                left: size * 20 + 1024 * MB,
            },
            _part: Some(part),
        })
    }

    /// A copy of Anki's `collection.anki2`, never the one Anki uses, and its
    /// folder `collection.media`, which is only read.
    pub fn collection(copy: &Path, media: &Path) -> Result<Self> {
        Ok(Self {
            db: database(copy)?,
            files: Files::Folder(media.to_owned()),
            _part: None,
        })
    }

    /// The size of a picture or sound, if it is there.
    pub fn media_size(&self, name: &str) -> Option<u64> {
        match &self.files {
            Files::Zip { entries, .. } => entries.get(&key(name)).map(|e| e.size),
            Files::Folder(dir) => {
                let meta = fs::metadata(dir.join(harmless(name)?)).ok()?;
                meta.is_file().then_some(meta.len())
            }
        }
    }

    /// `None`: not there, or too large.
    pub fn media(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        if self.media_size(name).is_none_or(|s| s > LARGEST_MEDIA) {
            return Ok(None);
        }
        match &mut self.files {
            Files::Folder(dir) => match harmless(name) {
                Some(name) => Ok(Some(read(File::open(dir.join(name))?, LARGEST_MEDIA)?)),
                None => Ok(None),
            },
            Files::Zip {
                zip,
                entries,
                packed,
                left,
            } => {
                let Some(entry) = entries.get(&key(name)) else {
                    return Ok(None);
                };
                let file = match zip.by_name(&entry.file) {
                    Ok(f) => f,
                    Err(zip::result::ZipError::FileNotFound) => return Ok(None),
                    Err(e) => return Err(broken(e)),
                };
                let mut out = vec![];
                let most = LARGEST_MEDIA.min(*left);
                let n = unpacked(file, *packed)
                    .and_then(|f| f.take(most + 1).read_to_end(&mut out).map_err(cut));
                // One damaged picture is no reason to give up all others.
                let Ok(n) = n else { return Ok(None) };
                if n as u64 > most {
                    if most == LARGEST_MEDIA {
                        return Ok(None);
                    }
                    return said("The pictures and sounds would be too large when unpacked.");
                }
                *left -= n as u64;
                Ok(Some(out))
            }
        }
    }

    /// Names of files that belong to templates: they begin with `_`.
    pub(crate) fn template_media(&self) -> Vec<String> {
        let mut names: Vec<String> = match &self.files {
            Files::Zip { entries, .. } => entries.keys().cloned().collect(),
            Files::Folder(dir) => fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|f| f.ok()?.file_name().into_string().ok())
                .collect(),
        };
        names.retain(|n| n.starts_with('_'));
        names.sort_unstable();
        names
    }

    /// Whether it is a whole folder: then `_` files of all note types are in
    /// one place.
    pub(crate) fn is_folder(&self) -> bool {
        matches!(self.files, Files::Folder(_))
    }
}

/// The archive ends too early.
fn cut(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData | io::ErrorKind::Other => {
            Error::Said("This file is damaged.".into())
        }
        _ => Error::Io(e),
    }
}

/// Two systems write ü in two ways.
fn key(name: &str) -> String {
    name.nfc().collect()
}

/// A plain file name, nothing that leads to another folder or a device.
fn harmless(name: &str) -> Option<&str> {
    let mut parts = Path::new(name).components();
    let plain = matches!(
        (parts.next(), parts.next()),
        (Some(std::path::Component::Normal(_)), None)
    );
    (plain && !name.contains(['/', '\\', ':', '\0'])).then_some(name)
}

fn media(list: &[u8], packed: bool, zip: &mut Zip) -> Result<HashMap<String, Entry>> {
    let mut out = HashMap::new();
    if packed {
        for (n, entry) in wire::fields(list)?.into_iter().enumerate() {
            let entry = wire::fields(entry.1.bytes())?;
            let of = |n| entry.iter().find(|f| f.0 == n).map(|f| f.1);
            let file = of(255).map_or(n as i64, |v| v.number()).to_string();
            let size = of(2).map_or(0, |v| v.number().max(0) as u64);
            if let Some(name) = of(1) {
                out.insert(key(&name.text()), Entry { file, size });
            }
        }
    } else if !list.is_empty() {
        let list: HashMap<String, String> = serde_json::from_slice(list)?;
        for (file, name) in list {
            // Nothing but numbers: never one of the databases.
            if file.bytes().all(|b| b.is_ascii_digit())
                && let Some(i) = zip.index_for_name(&file)
            {
                let size = zip.by_index(i).map_err(broken)?.size();
                out.insert(key(&name), Entry { file, size });
            }
        }
    }
    Ok(out)
}

fn database(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA cell_size_check=ON; PRAGMA query_only=ON; PRAGMA cache_size=-16384;",
    )?;
    // One field can't fill the memory.
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 64 << 20)?;
    db.create_collation("unicase", |a, b| a.to_lowercase().cmp(&b.to_lowercase()))?;
    // Only real tables: a view could be made to run forever.
    let sql = "SELECT count(*) FROM sqlite_master WHERE type='table' AND lower(sql) NOT LIKE '%virtual table%'
               AND name IN ('col','notes','cards','revlog')";
    if db.query_row(sql, [], |r| r.get::<_, u32>(0))? != 4 {
        return said("There are no cards in this file. Is it from Anki?");
    }
    let version: i64 = db.query_row("SELECT ver FROM col", [], |r| r.get(0))?;
    match version {
        11..=18 => Ok(db),
        19.. => newer(),
        _ => {
            said("This file is from a very old Anki. Open it in a present one and export it again.")
        }
    }
}

//! Pictures and sounds of cards, in the folder `review-media`. A file is
//! named by its content, so one that ten decks use is there once, and a name
//! from a deck never becomes a path.

use crate::Result;
use crate::store::{Act, new_id, now_ms};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Endings of sounds.
pub const SOUNDS: [&str; 10] = [
    "mp3", "ogg", "opus", "oga", "wav", "flac", "m4a", "aac", "3gp", "webm",
];
/// Endings of pictures.
pub const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp"];
/// Larger files aren't taken for a card.
pub const LARGEST: u64 = 50_000_000;

/// What the user sees as the name of a file in a field. Read aloud names its
/// clips after what is said, as a number.
pub fn shown_name(file: &str) -> &str {
    let clip = file
        .strip_prefix("hanstat_")
        .and_then(|f| f.split_once('.'));
    let number = clip.map(|(n, _)| n.rsplit('_').next().unwrap_or(n));
    match number {
        Some(n) if n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()) => "Read-aloud voice",
        _ => file,
    }
}

/// A pasted picture is made this wide or high at most: a screenshot of a
/// large screen would be many megabytes on every device.
const SIDE: u32 = 1600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub hash: String,
    /// Such as `jpg`, may be empty. Only a hint, not part of the file's name.
    pub ending: String,
    pub size: u64,
}

impl Stored {
    pub fn path(&self, dir: &Path) -> PathBuf {
        // 256 folders: no folder with tens of thousands of files.
        let valid = self.hash.len() == 64 && self.hash.bytes().all(|b| b.is_ascii_hexdigit());
        if !valid {
            return dir.join("_invalid");
        }
        dir.join(&self.hash[..2]).join(&self.hash)
    }
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Only letters and digits: it comes from a deck.
fn ending(name: &str) -> String {
    let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
    let fine = ending.len() <= 5 && ending.bytes().all(|b| b.is_ascii_alphanumeric());
    if fine {
        ending.to_ascii_lowercase()
    } else {
        String::new()
    }
}

pub fn find(db: &Connection, hash: &str) -> Result<Option<Stored>> {
    let mut q = db.prepare_cached("SELECT hash,ending,size FROM media WHERE hash=?1")?;
    let read = |r: &rusqlite::Row| {
        Ok(Stored {
            hash: r.get(0)?,
            ending: r.get(1)?,
            size: r.get(2)?,
        })
    };
    Ok(q.query_row([hash], read).optional()?)
}

/// The file, if it is whole. `None` also for one that a power cut left short.
pub fn file(db: &Connection, dir: &Path, hash: &str) -> Result<Option<PathBuf>> {
    let Some(stored) = find(db, hash)? else {
        return Ok(None);
    };
    let path = stored.path(dir);
    let whole = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == stored.size);
    Ok(whole.then_some(path))
}

/// Writes a file, called `name` in a deck. Slow, as it waits for the disk: do
/// it outside a transaction, then [`add`] it. Safe from several threads.
pub fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<Stored> {
    let stored = Stored {
        hash: hash(bytes),
        ending: ending(name),
        size: bytes.len() as u64,
    };
    let path = stored.path(dir);
    if !fs::metadata(&path).is_ok_and(|m| m.len() == stored.size) {
        fs::create_dir_all(path.parent().unwrap_or(dir))?;
        let part = path.with_extension(format!("{:x}.part", new_id()));
        let write_res = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&part)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&part, &path)
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&part);
            return Err(e.into());
        }
    }
    Ok(stored)
}

/// Makes a file that was written known. Of two names of one file the first
/// one's ending stays.
pub fn add(act: &Act, stored: &Stored) -> Result<()> {
    act.prepare_cached("INSERT OR IGNORE INTO media VALUES(?1,?2,?3,?4)")?
        .execute(params![stored.hash, stored.ending, stored.size, now_ms()])?;
    Ok(())
}

/// Both for one file, such as the picture of a card the user makes.
pub fn put(act: &Act, dir: &Path, name: &str, bytes: &[u8]) -> Result<Stored> {
    let stored = write(dir, name, bytes)?;
    add(act, &stored)?;
    Ok(stored)
}

/// What a file is by what is in it, as an ending.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let at = |i: usize, what: &[u8]| bytes.get(i..).is_some_and(|b| b.starts_with(what));
    Some(match bytes {
        b if b.starts_with(b"\x89PNG") => "png",
        b if b.starts_with(b"\xff\xd8\xff") => "jpg",
        b if b.starts_with(b"GIF8") => "gif",
        b if b.starts_with(b"BM") && at(6, &[0; 4]) => "bmp",
        b if b.starts_with(b"RIFF") && at(8, b"WEBP") => "webp",
        b if b.starts_with(b"RIFF") && at(8, b"WAVE") => "wav",
        b if b.starts_with(b"OggS") => "ogg",
        b if b.starts_with(b"fLaC") => "flac",
        b if b.starts_with(b"ID3") => "mp3",
        b if b.starts_with(b"\x1a\x45\xdf\xa3") => "webm",
        _ if at(4, b"ftypavif") => "avif",
        _ if at(4, b"ftyp3g") => "3gp",
        _ if at(4, b"ftyp") => "m4a",
        // Sound without a head: AAC, then the layers of MPEG.
        [0xff, b, ..] if b & 0xf6 == 0xf0 => "aac",
        [0xff, b, ..] if b & 0xe0 == 0xe0 && b & 0x06 != 0 => "mp3",
        _ => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1000)]);
            let head = head.trim_start_matches('\u{feff}').trim_start();
            let drawing = head.starts_with("<svg")
                || (head.starts_with("<?xml") || head.starts_with("<!")) && head.contains("<svg");
            return drawing.then_some("svg");
        }
    })
}

/// A copied picture as it is stored: not too large.
fn shrink(bytes: Vec<u8>, ending: &'static str) -> Result<(Vec<u8>, &'static str)> {
    use image::{DynamicImage, ImageFormat, codecs::jpeg::JpegEncoder};
    if !matches!(ending, "png" | "jpg" | "bmp") {
        return Ok((bytes, ending));
    }
    let bad = |e: image::ImageError| crate::Error::Said(format!("The picture can't be read: {e}"));
    let size = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
    let (w, h) = size.into_dimensions().map_err(bad)?;
    if w.max(h) <= SIDE && bytes.len() < 600_000 && ending != "bmp" {
        return Ok((bytes, ending));
    }
    if u64::from(w) * u64::from(h) > 100_000_000 {
        return crate::said("The picture is too large.");
    }
    let mut picture = image::load_from_memory(&bytes).map_err(bad)?;
    if w.max(h) > SIDE {
        picture = picture.resize(SIDE, SIDE, image::imageops::FilterType::Triangle);
    }
    let clear = picture.color().has_alpha() && {
        let rgba = picture.to_rgba8();
        rgba.pixels().any(|p| p.0[3] < 255)
    };
    let mut png = vec![];
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)
        .map_err(bad)?;
    if clear || png.len() < 600_000 {
        return Ok((png, "png"));
    }
    let mut jpg = vec![];
    DynamicImage::from(picture.to_rgb8())
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpg, 88))
        .map_err(bad)?;
    Ok((jpg, "jpg"))
}

/// A picture or a sound the user gives to a card: its name for the fields
/// and the file. `name`: that of the file, `None` for a copied picture.
/// Slow, not on the UI thread. Followed by [`add`].
pub fn take(dir: &Path, name: Option<&str>, bytes: Vec<u8>) -> Result<(String, Stored)> {
    if bytes.len() as u64 > LARGEST {
        return crate::said("The file is too large. A card takes up to 50 MB.");
    }
    let Some(mut is) = sniff(&bytes) else {
        return crate::said("This file is neither a picture nor a sound.");
    };
    let mut bytes = bytes;
    if name.is_none() || is == "bmp" {
        (bytes, is) = shrink(bytes, is)?;
    }
    let hash = hash(&bytes);
    let given = name.map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n));
    let stem = given.map_or("", |n| n.rsplit_once('.').map_or(n, |n| n.0));
    // Letters Anki doesn't take, and those that mean something in a field.
    let stem: String = stem
        .chars()
        .filter(|c| !c.is_control() && !"[]<>:\"/?*^|\\'&#%{}".contains(*c))
        .take(60)
        .collect();
    let own = ending(given.unwrap_or(""));
    let same = own == is
        || (own == "jpeg" && is == "jpg")
        || SOUNDS.contains(&own.as_str()) && SOUNDS.contains(&is);
    let ending = if same { own.as_str() } else { is };
    let stem = match stem.trim().trim_matches('.') {
        "" => format!("yedu-{}", &hash[..16]),
        stem => stem.to_owned(),
    };
    let name = format!("{stem}.{ending}");
    let stored = write(dir, &name, &bytes)?;
    Ok((name, stored))
}

/// Files no note uses, also none that undo could bring back. Those added
/// after `before` are left out: their note may still be on its way.
pub fn unused(db: &Connection, before: i64) -> Result<Vec<Stored>> {
    let mut used = HashSet::new();
    for sql in [
        "SELECT DISTINCT m.value FROM notes n, json_each(n.media) m",
        "SELECT DISTINCT m.value FROM undo_notes n, json_each(n.media) m WHERE n.media IS NOT NULL",
        // What templates from Anki need goes back to Anki with them.
        "SELECT DISTINCT m.value FROM kinds k, json_each(k.original,'$.media') m",
        "SELECT DISTINCT m.value FROM undo_kinds k, json_each(k.original,'$.media') m WHERE k.original IS NOT NULL",
    ] {
        let mut q = db.prepare(sql)?;
        for hash in q.query_map([], |r| r.get::<_, String>(0))? {
            used.insert(hash?);
        }
    }
    let mut q = db.prepare("SELECT hash,ending,size FROM media WHERE added<?1 ORDER BY hash")?;
    let all = q.query_map([before], |r| {
        Ok(Stored {
            hash: r.get(0)?,
            ending: r.get(1)?,
            size: r.get(2)?,
        })
    })?;
    let mut out = all.collect::<rusqlite::Result<Vec<_>>>()?;
    out.retain(|s| !used.contains(&s.hash));
    Ok(out)
}

/// Deletes what [`unused`] finds. How many, and how many bytes.
pub fn delete_unused(act: &Act, dir: &Path, before: i64) -> Result<(u32, u64)> {
    let (mut files, mut bytes) = (0, 0);
    for stored in unused(act, before)? {
        match fs::remove_file(stored.path(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        act.execute("DELETE FROM media WHERE hash=?1", [&stored.hash])?;
        files += 1;
        bytes += stored.size;
    }
    Ok((files, bytes))
}

/// Number of files and their size, for Storage.
pub fn total(db: &Connection) -> Result<(u32, u64)> {
    let sql = "SELECT count(*),coalesce(sum(size),0) FROM media";
    Ok(db.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// Names of the pictures and sounds a field shows, as they are called in a
/// deck. Not those on the web.
pub fn names(field: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut put = |name: &str| {
        let name = crate::search::unescape(name.trim());
        let web = name.contains("://") || name.starts_with("data:") || name.starts_with("//");
        if !name.is_empty() && !web && !out.contains(&name) {
            out.push(name);
        }
    };
    let mut rest = field;
    while let Some(at) = rest.find("[sound:") {
        rest = &rest[at + 7..];
        let Some(end) = rest.find(']') else { break };
        put(&rest[..end]);
        rest = &rest[end..];
    }
    let mut rest = field;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let name = rest.split(|c: char| !c.is_ascii_alphanumeric()).next();
        const TAGS: [(&str, &str); 6] = [
            ("img", "src"),
            ("audio", "src"),
            ("video", "src"),
            ("source", "src"),
            ("embed", "src"),
            ("object", "data"),
        ];
        let Some((tag, wanted)) = name.and_then(|n| {
            let of = TAGS.iter().find(|t| t.0.eq_ignore_ascii_case(n))?;
            Some((n, of.1))
        }) else {
            continue;
        };
        rest = &rest[tag.len()..];
        // One attribute after the other, up to the end of the tag.
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/'));
            let Some(end) = end.filter(|&e| e > 0) else {
                break;
            };
            let key = &rest[..end];
            rest = rest[end..].trim_start();
            let Some(value) = rest.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let (value, after) = match value.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let value = &value[1..];
                    let end = value.find(q).unwrap_or(value.len());
                    (&value[..end], value.get(end + 1..).unwrap_or(""))
                }
                _ => value.split_at(
                    value
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(value.len()),
                ),
            };
            if key.eq_ignore_ascii_case(wanted) {
                put(value);
            }
            rest = after;
        }
    }
    out
}

/// `%20` as a space, for names that aren't found as they are.
pub fn unquoted(name: &str) -> Option<String> {
    let mut out = vec![];
    let mut rest = name.as_bytes();
    while let Some((&b, more)) = rest.split_first() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        match (b, more) {
            (b'%', [a, c, after @ ..]) if hex(*a).is_some() && hex(*c).is_some() => {
                out.push(hex(*a)? << 4 | hex(*c)?);
                rest = after;
            }
            _ => {
                out.push(b);
                rest = more;
            }
        }
    }
    let out = String::from_utf8(out).ok()?;
    (out != name).then_some(out)
}

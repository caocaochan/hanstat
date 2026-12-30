//! Rebuilding files. A patch is bsdiff's: a list of steps, each of which adds
//! byte differences to a stretch of the old file, then copies new bytes, then
//! moves to another place of the old file. The numbers, the differences and
//! the new bytes are three zstd streams.

use crate::manifest::{File, Part, Section, Target};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Before a patch: this, then the number of steps and the lengths of the
/// first two streams as little-endian `u64`.
pub(crate) const MAGIC: &[u8; 8] = b"YEDUPAT1";
pub(crate) const HEADER: u64 = 32;

/// zstd's window, 8 MB: what a stream needs in memory while it is read.
pub(crate) const WINDOW_LOG: u32 = 23;

const BUFFER: usize = 1 << 16;

type Progress<'a> = dyn FnMut(u64) -> bool + 'a;

fn err(what: &str, path: &Path, e: io::Error) -> String {
    format!("{what} {}: {e}", path.display())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file, as lowercase hex.
pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| err("Cannot read", path, e))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return Ok(hex(&hash.finalize())),
            Ok(n) => hash.update(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(err("Cannot read", path, e)),
        }
    }
}

/// Whether `path` is a file of this size and SHA-256.
pub fn check_file(path: &Path, size: u64, sha256: &str) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size)
        && hash_file(path).is_ok_and(|h| h == sha256)
}

/// Whether the installed files are the ones `section` starts from. `old`
/// says where an installed file is.
pub fn is_installed(target: &Target, section: &Section, old: &dyn Fn(&str) -> PathBuf) -> bool {
    target
        .files
        .iter()
        .zip(&section.parts)
        .all(|(f, p)| match p {
            Part::Keep { old: path } => check_file(&old(path), f.size, &f.sha256),
            Part::Patch {
                old: path,
                old_sha256,
                ..
            } => hash_file(&old(path)).is_ok_and(|h| h == *old_sha256),
            Part::Whole { .. } => true,
        })
}

/// Write the new files from a downloaded section, which [`check_file`] has
/// approved, and the installed files. Each one is checked against its
/// SHA-256 and is on the disk when this returns.
///
/// - `old`: where an installed file is.
/// - `new`: where to write a new file. Its folder must exist.
/// - `progress`: bytes written so far, of [`Target::size`]; `false` stops.
pub fn rebuild(
    target: &Target,
    section: &Section,
    downloaded: &Path,
    old: &dyn Fn(&str) -> PathBuf,
    new: &dyn Fn(&File) -> PathBuf,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), String> {
    let mut before = 0;
    for (f, part) in target.files.iter().zip(&section.parts) {
        let to = new(f);
        let mut on_write = |n: u64| progress(before + n);
        let result = Output::create(&to, f.size, &mut on_write).and_then(|mut out| {
            match part {
                Part::Keep { old: path } => {
                    copy(&mut open(&old(path))?, &mut out)?;
                }
                Part::Whole { offset, length } => {
                    copy(&mut unzstd(range(downloaded, *offset, *length)?)?, &mut out)?;
                }
                Part::Patch {
                    offset,
                    length,
                    old: path,
                    ..
                } => apply(&old(path), downloaded, (*offset, *length), &mut out)?,
            }
            out.finish(&f.sha256)
        });
        if let Err(e) = result {
            let _ = fs::remove_file(&to);
            return Err(err("Cannot rebuild", Path::new(&f.path), e));
        }
        before += f.size;
    }
    Ok(())
}

fn open(path: &Path) -> io::Result<fs::File> {
    fs::File::open(path)
}

fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// A part of the downloaded file.
fn range(path: &Path, offset: u64, length: u64) -> io::Result<io::Take<fs::File>> {
    let mut f = open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    Ok(f.take(length))
}

fn unzstd(r: impl Read) -> io::Result<impl Read> {
    let mut d = zstd::stream::read::Decoder::new(r)?;
    d.window_log_max(WINDOW_LOG)?;
    Ok(BufReader::with_capacity(BUFFER, d))
}

fn copy(from: &mut impl Read, to: &mut Output) -> io::Result<()> {
    let mut buf = vec![0; BUFFER];
    loop {
        match from.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => to.write(&buf[..n])?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A new file: never longer than it should be, and hashed as it is written.
struct Output<'a, 'b> {
    file: BufWriter<fs::File>,
    hash: Sha256,
    size: u64,
    written: u64,
    /// Written when `progress` was last told.
    told: u64,
    progress: &'a mut Progress<'b>,
}

impl<'a, 'b> Output<'a, 'b> {
    fn create(path: &Path, size: u64, progress: &'a mut Progress<'b>) -> io::Result<Self> {
        Ok(Self {
            file: BufWriter::with_capacity(1 << 20, fs::File::create(path)?),
            hash: Sha256::new(),
            size,
            written: 0,
            told: 0,
            progress,
        })
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.written += data.len() as u64;
        if self.written > self.size {
            return Err(wrong("the patch makes a file that is too long"));
        }
        self.hash.update(data);
        self.file.write_all(data)?;
        if self.written - self.told >= 1 << 20 {
            self.told = self.written;
            if !(self.progress)(self.written) {
                return Err(io::Error::other("stopped"));
            }
        }
        Ok(())
    }

    fn finish(self, sha256: &str) -> io::Result<()> {
        if self.written != self.size || hex(&self.hash.finalize()) != sha256 {
            return Err(wrong("the result is not the released file"));
        }
        self.file.into_inner()?.sync_all()
    }
}

/// The old file, read in blocks. The steps of a patch are small and jump
/// about, mostly near where they were: 4 MB of blocks answers nearly all of
/// them without going to the disk.
struct Old {
    file: fs::File,
    blocks: Vec<Block>,
}

struct Block {
    at: u64,
    data: Vec<u8>,
}

const BLOCK: u64 = 1 << 14;
const BLOCKS: u64 = 256;

impl Old {
    fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: open(path)?,
            blocks: (0..BLOCKS)
                .map(|_| Block {
                    at: u64::MAX,
                    data: Vec::new(),
                })
                .collect(),
        })
    }

    /// The bytes from `pos` to the end of its block. Empty at the end of the file.
    fn at(&mut self, pos: u64) -> io::Result<&[u8]> {
        let at = pos / BLOCK * BLOCK;
        let block = &mut self.blocks[(pos / BLOCK % BLOCKS) as usize];
        if block.at != at {
            block.at = u64::MAX;
            block.data.clear();
            self.file.seek(SeekFrom::Start(at))?;
            (&self.file).take(BLOCK).read_to_end(&mut block.data)?;
            block.at = at;
        }
        Ok(block.data.get((pos - at) as usize..).unwrap_or(&[]))
    }
}

fn read_number(r: &mut impl Read) -> io::Result<i64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let mut b = [0];
        r.read_exact(&mut b)?;
        v |= u64::from(b[0] & 127) << shift;
        if b[0] < 128 {
            return Ok((v >> 1) as i64 ^ -((v & 1) as i64));
        }
    }
    Err(wrong("the patch has a bad number"))
}

fn apply(old: &Path, pack: &Path, part: (u64, u64), out: &mut Output) -> io::Result<()> {
    let (start, length) = part;
    let mut head = [0u8; HEADER as usize];
    range(pack, start, length)?.read_exact(&mut head)?;
    if &head[..8] != MAGIC {
        return Err(wrong("not a patch"));
    }
    let number = |i: usize| u64::from_le_bytes(head[i * 8..i * 8 + 8].try_into().unwrap());
    let (steps, steps_len, diff_len) = (number(1), number(2), number(3));
    let new_len = length
        .checked_sub(HEADER)
        .and_then(|l| l.checked_sub(steps_len))
        .and_then(|l| l.checked_sub(diff_len))
        .ok_or_else(|| wrong("the patch is cut off"))?;
    let start = start + HEADER;
    let mut numbers = unzstd(range(pack, start, steps_len)?)?;
    let mut diffs = unzstd(range(pack, start + steps_len, diff_len)?)?;
    let mut news = unzstd(range(pack, start + steps_len + diff_len, new_len)?)?;

    let mut old = Old::open(old)?;
    let mut buf = vec![0; BLOCK as usize];
    let mut pos = 0u64;
    let length_of = |n: i64| u64::try_from(n).map_err(|_| wrong("the patch has a bad length"));
    for _ in 0..steps {
        let mut add = length_of(read_number(&mut numbers)?)?;
        let mut copy = length_of(read_number(&mut numbers)?)?;
        let jump = read_number(&mut numbers)?;
        while add > 0 {
            let from = old.at(pos)?;
            let n = from.len().min(add.min(BLOCK) as usize);
            if n == 0 {
                return Err(wrong("the patch reads past the end of the old file"));
            }
            let part = &mut buf[..n];
            diffs.read_exact(part)?;
            for (b, o) in part.iter_mut().zip(from) {
                *b = b.wrapping_add(*o);
            }
            out.write(part)?;
            add -= n as u64;
            pos += n as u64;
        }
        while copy > 0 {
            let part = &mut buf[..copy.min(BLOCK) as usize];
            news.read_exact(part)?;
            out.write(part)?;
            copy -= part.len() as u64;
        }
        pos = pos
            .checked_add_signed(jump)
            .ok_or_else(|| wrong("the patch reads before the start of the old file"))?;
    }
    Ok(())
}

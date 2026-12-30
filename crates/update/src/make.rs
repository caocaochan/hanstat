//! Making patches and packs, for the release workflow.

mod serve;

pub use serve::serve;

use crate::manifest::{File, Part, Section, Target, safe_path};
use crate::patch::{MAGIC, WINDOW_LOG, hash_file, is_installed, rebuild};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::Path;

/// Files up to this size are always sent whole. The licences and the
/// changelog cost next to nothing, and an update then works although the
/// user has edited or deleted one of them.
const ALWAYS_WHOLE: usize = 1 << 20;

/// One release's files: path to contents and whether it is a program.
pub type Release = BTreeMap<String, (Vec<u8>, bool)>;

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn compress(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut e = zstd::stream::Encoder::new(Vec::new(), 19)?;
    e.long_distance_matching(true)?;
    e.window_log(WINDOW_LOG)?;
    e.set_pledged_src_size(Some(data.len() as u64))?;
    e.write_all(data)?;
    e.finish()
}

fn push_number(out: &mut Vec<u8>, v: i64) {
    let mut v = ((v << 1) ^ (v >> 63)) as u64;
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A patch as `crate::patch` reads it: qbsdiff's steps in streams of our own.
/// qbsdiff's format is bsdiff 4's: a 32-byte header, then the steps (three
/// numbers each), the differences and the new bytes, each with bzip2.
pub fn make_patch(old: &[u8], new: &[u8]) -> Result<Vec<u8>, String> {
    let bad = |e: io::Error| format!("Cannot make the patch: {e}");
    let mut bsdiff = Vec::new();
    qbsdiff::Bsdiff::new(old, new)
        .compression_level(1)
        .compare(io::Cursor::new(&mut bsdiff))
        .map_err(bad)?;
    // Sign and magnitude, not two's complement.
    let number = |b: &[u8]| {
        let v = u64::from_le_bytes(b.try_into().unwrap());
        let n = (v & !(1 << 63)) as i64;
        if v >> 63 == 1 { -n } else { n }
    };
    let (steps_len, diff_len) = (
        number(&bsdiff[8..16]) as usize,
        number(&bsdiff[16..24]) as usize,
    );
    let unpack = |part: &[u8]| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        bzip2::read::BzDecoder::new(part)
            .read_to_end(&mut out)
            .map_err(bad)?;
        Ok(out)
    };
    let (steps, rest) = bsdiff[32..].split_at(steps_len);
    let (diff, extra) = rest.split_at(diff_len);
    let steps = unpack(steps)?;
    let mut numbers = Vec::new();
    for n in steps.as_chunks::<8>().0 {
        push_number(&mut numbers, number(n));
    }
    let streams = [numbers, unpack(diff)?, unpack(extra)?];
    let streams = std::thread::scope(|s| {
        streams
            .each_ref()
            .map(|d| s.spawn(|| compress(d)))
            .map(|t| t.join().expect("compression"))
    });
    let mut out = MAGIC.to_vec();
    let [numbers, diff, extra] = streams;
    let (numbers, diff, extra) = (
        numbers.map_err(bad)?,
        diff.map_err(bad)?,
        extra.map_err(bad)?,
    );
    for n in [steps.len() / 24, numbers.len(), diff.len()] {
        out.extend_from_slice(&(n as u64).to_le_bytes());
    }
    for s in [numbers, diff, extra] {
        out.extend_from_slice(&s);
    }
    Ok(out)
}

/// The files of a release archive. A Windows zip has them in one folder, a
/// macOS zip in the `.app` bundle; both without that folder here. Anything
/// else is one file, an APK. These are the rules of `src/update.rs`.
pub fn read_release(archive: &Path) -> Result<Release, String> {
    let bad = |e: &dyn std::fmt::Display| format!("{}: {e}", archive.display());
    let data = std::fs::read(archive).map_err(|e| bad(&e))?;
    let mut out = Release::new();
    if archive
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("zip"))
    {
        out.insert("yedu.apk".into(), (data, false));
        return Ok(out);
    }
    let mut zip = zip::ZipArchive::new(io::Cursor::new(data)).map_err(|e| bad(&e))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| bad(&e))?;
        let name = f.name().map_err(|e| bad(&e))?.replace('\\', "/");
        let Some((top, path)) = name.split_once('/') else {
            continue;
        };
        let bundle = top.ends_with(".app");
        if f.is_dir()
            || top == "__MACOSX"
            || path.rsplit('/').next().is_some_and(|n| n.starts_with("._"))
        {
            continue;
        }
        if f.is_symlink() || !safe_path(path) || (!bundle && path.contains('/')) {
            return Err(bad(&format!("unexpected entry {name:?}")));
        }
        let program = bundle
            && (path.starts_with("Contents/MacOS/")
                || f.unix_mode().is_some_and(|m| m & 0o111 != 0));
        let path = path.to_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).map_err(|e| bad(&e))?;
        out.insert(path, (data, program));
    }
    if out.is_empty() {
        return Err(bad(&"no files"));
    }
    Ok(out)
}

/// The file `path` in an older release, whose programs may still have the
/// app's former name.
fn older<'a>(old: &'a Release, path: &str) -> Option<(&'a String, &'a Vec<u8>)> {
    [path.to_owned(), path.replace("yedu", "hanstat")]
        .iter()
        .find_map(|p| old.get_key_value(p))
        .map(|(p, (data, _))| (p, data))
}

/// What [`Packer::patch`] has made: each new file's part and its bytes.
pub struct Patch(Vec<(Part, Vec<u8>)>);

/// Writes a pack and describes it.
pub struct Packer<'a, W> {
    new: &'a Release,
    /// Each file of `new` compressed, in order.
    whole: Vec<Vec<u8>>,
    out: W,
    offset: u64,
    patches: Vec<Section>,
}

impl<'a, W: Write> Packer<'a, W> {
    pub fn new(new: &'a Release, out: W) -> Result<Self, String> {
        let whole = new
            .values()
            .map(|(data, _)| compress(data).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            new,
            whole,
            out,
            offset: 0,
            patches: Vec::new(),
        })
    }

    fn write(
        &mut self,
        from: Option<&str>,
        parts: Vec<(Part, Vec<u8>)>,
    ) -> Result<Section, String> {
        let data: Vec<u8> = parts.iter().flat_map(|(_, d)| d).copied().collect();
        let mut at = 0;
        let parts = parts
            .into_iter()
            .map(|(mut part, d)| {
                if let Part::Whole { offset, length } | Part::Patch { offset, length, .. } =
                    &mut part
                {
                    (*offset, *length) = (at, d.len() as u64);
                }
                at += d.len() as u64;
                part
            })
            .collect();
        self.out.write_all(&data).map_err(|e| e.to_string())?;
        let section = Section {
            from: from.map(str::to_owned),
            offset: self.offset,
            length: data.len() as u64,
            sha256: sha256(&data),
            parts,
        };
        self.offset += section.length;
        Ok(section)
    }

    /// Make the patch from an older release. Takes most of the time and may
    /// run for several releases at once.
    pub fn patch(&self, old: &Release) -> Result<Patch, String> {
        let full = |d: &Vec<u8>| {
            let part = Part::Whole {
                offset: 0,
                length: 0,
            };
            (part, d.clone())
        };
        let mut parts = Vec::new();
        for ((path, (data, _)), whole) in self.new.iter().zip(&self.whole) {
            let before = older(old, path).filter(|_| data.len() > ALWAYS_WHOLE);
            parts.push(match before {
                None => full(whole),
                Some((path, before)) if before == data => {
                    (Part::Keep { old: path.clone() }, Vec::new())
                }
                Some((path, before)) => {
                    let patch = make_patch(before, data)?;
                    if patch.len() < whole.len() {
                        let part = Part::Patch {
                            offset: 0,
                            length: 0,
                            old: path.clone(),
                            old_sha256: sha256(before),
                        };
                        (part, patch)
                    } else {
                        full(whole)
                    }
                }
            });
        }
        Ok(Patch(parts))
    }

    /// Add the patch from release `tag`. Call it for the newest first.
    pub fn add(&mut self, tag: &str, patch: Patch) -> Result<&Section, String> {
        let section = self.write(Some(tag), patch.0)?;
        self.patches.push(section);
        Ok(self.patches.last().unwrap())
    }

    /// Add the full files and finish.
    pub fn finish(mut self) -> Result<Target, String> {
        let parts = std::mem::take(&mut self.whole)
            .into_iter()
            .map(|d| {
                let part = Part::Whole {
                    offset: 0,
                    length: 0,
                };
                (part, d)
            })
            .collect();
        let full = self.write(None, parts)?;
        self.out.flush().map_err(|e| e.to_string())?;
        Ok(Target {
            pack_size: self.offset,
            files: self
                .new
                .iter()
                .map(|(path, (data, executable))| File {
                    path: path.clone(),
                    size: data.len() as u64,
                    sha256: sha256(data),
                    executable: *executable,
                })
                .collect(),
            full,
            patches: self.patches,
        })
    }
}

/// Do with a finished pack what the app does, for the patch from `old` or
/// (without one) for the full files, in the empty folder `dir`.
pub fn try_out(
    target: &Target,
    section: &Section,
    pack: &Path,
    old: Option<&Release>,
    dir: &Path,
) -> Result<(), String> {
    let e = |e: io::Error| e.to_string();
    let (old_dir, new_dir) = (dir.join("old"), dir.join("new"));
    for (path, (data, _)) in old.into_iter().flatten() {
        let to = old_dir.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).map_err(e)?;
        std::fs::write(to, data).map_err(e)?;
    }
    for f in &target.files {
        std::fs::create_dir_all(new_dir.join(&f.path).parent().unwrap()).map_err(e)?;
    }
    let downloaded = dir.join("section");
    {
        use std::io::{Seek, SeekFrom};
        let mut from = std::fs::File::open(pack).map_err(e)?;
        from.seek(SeekFrom::Start(section.offset)).map_err(e)?;
        let mut to = std::fs::File::create(&downloaded).map_err(e)?;
        io::copy(&mut from.take(section.length), &mut to).map_err(e)?;
    }
    if hash_file(&downloaded)? != section.sha256 {
        return Err("The pack has other bytes than the manifest says".into());
    }
    let old = |p: &str| old_dir.join(p);
    if !is_installed(target, section, &old) {
        return Err("The patch starts from other files".into());
    }
    // Checks every result's SHA-256.
    rebuild(
        target,
        section,
        &downloaded,
        &old,
        &|f| new_dir.join(&f.path),
        &mut |_| true,
    )
}

#[cfg(test)]
mod tests;

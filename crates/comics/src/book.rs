//! Opens a comic: CBZ/ZIP, CBT/TAR, CB7/7z, CBR/RAR, an EPUB made of
//! pictures, or a folder. What a file is comes from its content; a `.cbr`
//! that is really a ZIP opens.
//!
//! Files may be hostile or damaged. Counts and sizes are limited, and **no
//! name from a file is ever used as a path on disk**.

use crate::info::{self, Info};
use crate::order::{extension, is_junk, is_picture, natural, shared_root};
use crate::{epub, mokuro};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 50_000;
const MAX_PAGES: usize = 10_000;
/// One page or text.
const MAX_FILE: u64 = 128 << 20;
/// All pages of a solid archive, which are unpacked together.
const MAX_UNPACKED: u64 = 16 << 30;
const MAX_INFO: u64 = 1 << 20;
/// For the dictionaries of 7z and RAR 7. Phones have no more to give.
const MAX_DICTIONARY: u64 = if cfg!(target_os = "android") {
    256 << 20
} else {
    1 << 30
};

pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

type OpenFile = Box<dyn Fn(usize) -> io::Result<Box<dyn Read + Send>> + Send>;

/// A folder's files, wherever they are: names relative to it with `/`
/// between them, sizes, and a way to open one.
pub struct Folder {
    pub files: Vec<(String, u64)>,
    pub open: OpenFile,
}

impl Folder {
    /// Links are not followed.
    pub fn at(root: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        let mut folders = vec![(root.to_owned(), String::new(), 0)];
        while let Some((dir, prefix, depth)) = folders.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let entry = entry.map_err(|e| e.to_string())?;
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let name = format!("{prefix}{name}");
                if kind.is_dir() && depth < 6 {
                    folders.push((entry.path(), format!("{name}/"), depth + 1));
                } else if kind.is_file() {
                    let size = entry.metadata().map_err(|e| e.to_string())?.len();
                    files.push((name, size));
                    if files.len() > MAX_FILES {
                        return Err(too_many());
                    }
                }
            }
        }
        let root = root.to_owned();
        let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
        Ok(Self {
            files,
            // These names come from the disk itself.
            open: Box::new(move |i| Ok(Box::new(File::open(root.join(&names[i]))?))),
        })
    }
}

pub enum Input {
    File(Box<dyn Source>),
    Folder(Folder),
}

impl Input {
    pub fn at(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            return Folder::at(path).map(Self::Folder);
        }
        File::open(path)
            .map(|f| Self::File(Box::new(f)))
            .map_err(|e| format!("{} cannot be opened: {e}", path.display()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Tar,
    SevenZip,
    Rar,
    Epub,
    Folder,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::SevenZip => "7z",
            Self::Rar => "rar",
            Self::Epub => "epub",
            Self::Folder => "folder",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    /// `/` between folders. Only shown and compared.
    name: String,
    bytes: u64,
    /// The archive's own checksum, if it has one.
    sum: Vec<u8>,
    /// Where the backend finds it.
    at: u64,
}

enum Backend {
    Zip(zip::ZipArchive<BufReader<Box<dyn Source>>>),
    Tar(Box<dyn Source>),
    SevenZip(Box<sevenz_rust2::Archive>, BufReader<Box<dyn Source>>),
    Rar(Box<rars::Archive>),
    Folder(OpenFile),
    /// A solid archive's files, each named by its number.
    Unpacked(PathBuf),
}

pub struct Book {
    kind: Kind,
    id: String,
    backend: Backend,
    pages: Vec<Entry>,
    /// `.mokuro` files.
    texts: Vec<Entry>,
    info: Info,
}

fn too_many() -> String {
    "This comic has too many files.".into()
}

fn damaged(e: impl std::fmt::Display) -> String {
    format!("This comic is damaged ({e}).")
}

fn locked() -> String {
    "This comic is locked with a password. Unpack it first.".into()
}

fn rar_error(e: rars::Error) -> String {
    // Even the names are locked, and that code is left out.
    if matches!(e, rars::Error::FeatureDisabled { .. }) {
        return locked();
    }
    match e.kind() {
        rars::ErrorKind::PasswordRequired | rars::ErrorKind::BadPassword => locked(),
        rars::ErrorKind::ResourceLimit => format!("This comic is too large to unpack ({e})."),
        _ => damaged(e),
    }
}

fn seven_error(e: sevenz_rust2::Error) -> String {
    use sevenz_rust2::Error as E;
    match e {
        E::PasswordRequired | E::MaybeBadPassword(_) => locked(),
        E::MaxMemLimited { .. } => "This comic needs too much memory to unpack.".into(),
        e => damaged(e),
    }
}

/// A page's bytes, never more than it may have.
fn read_all(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(damaged)?;
    if bytes.len() as u64 > limit {
        return Err("This page is too large.".into());
    }
    Ok(bytes)
}

/// Told how many bytes of how many are unpacked; `false` cancels.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

pub const CANCELLED: &str = "Cancelled.";

impl Book {
    /// Opens a comic. Only a solid archive takes long: it is unpacked into
    /// `cache` first, unless it is still there.
    pub fn open(input: Input, cache: &Path, progress: Progress) -> Result<Self, String> {
        let (kind, backend, entries) = match input {
            Input::Folder(folder) => {
                let entries = folder.files.into_iter().enumerate();
                let entries = entries.map(|(i, (name, bytes))| Entry {
                    name,
                    bytes,
                    sum: Vec::new(),
                    at: i as u64,
                });
                (
                    Kind::Folder,
                    Backend::Folder(folder.open),
                    entries.collect(),
                )
            }
            Input::File(source) => open_file(source)?,
        };
        if entries.len() > MAX_FILES {
            return Err(too_many());
        }
        let find = |name: &str| {
            entries
                .iter()
                .find(|e| {
                    let last = e.name.rsplit('/').next().unwrap_or_default();
                    last.eq_ignore_ascii_case(name) && !is_junk(&e.name)
                })
                .cloned()
        };
        let mut book = Self {
            kind,
            id: String::new(),
            backend,
            pages: Vec::new(),
            texts: Vec::new(),
            info: Info::default(),
        };
        if kind == Kind::Zip && find("container.xml").is_some() {
            book.kind = Kind::Epub;
            let by_name: BTreeMap<&str, &Entry> =
                entries.iter().map(|e| (e.name.as_str(), e)).collect();
            let comic = epub::read(|name| {
                let entry = by_name.get(name)?;
                book.read(entry, MAX_FILE.min(16 << 20)).ok()
            })
            .ok_or("This EPUB is a book, not a comic.")?;
            book.pages = comic
                .pages
                .iter()
                .filter_map(|p| by_name.get(p.as_str()).map(|e| (*e).clone()))
                .collect();
            book.info = comic.info;
        } else {
            let mut pages: Vec<Entry> = entries
                .iter()
                .filter(|e| e.bytes > 0 && is_picture(&e.name) && !is_junk(&e.name))
                .cloned()
                .collect();
            if pages.is_empty() {
                return Err(nothing_in(&entries));
            }
            pages.sort_by(|a, b| natural(&a.name, &b.name));
            book.pages = pages;
            book.texts = entries
                .iter()
                .filter(|e| extension(&e.name) == "mokuro" && !is_junk(&e.name))
                .cloned()
                .collect();
        }
        if book.pages.is_empty() {
            return Err("This comic has no pages.".into());
        }
        if book.pages.len() > MAX_PAGES {
            return Err(too_many());
        }
        if let Some(e) = book.pages.iter().find(|e| e.bytes > MAX_FILE) {
            return Err(format!("A page is too large ({}).", e.name));
        }
        book.id = identity(&book.pages);
        let details = find("ComicInfo.xml").filter(|_| kind != Kind::Folder || entries.len() > 1);
        book.unpack_solid(details.as_ref(), cache, progress)?;
        if book.kind != Kind::Epub
            && let Some(details) = details
            && let Ok(bytes) = book.read(&details, MAX_INFO)
        {
            book.info = info::parse(&bytes).unwrap_or_default();
        }
        Ok(book)
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The same for the same pages, whatever the file is called and wherever
    /// it is.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Where a page is inside the comic.
    pub fn page_name(&self, page: usize) -> &str {
        self.pages.get(page).map_or("", |e| &e.name)
    }

    pub fn page_names(&self) -> Vec<&str> {
        self.pages.iter().map(|e| e.name.as_str()).collect()
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// A page's file, still encoded.
    pub fn page(&mut self, page: usize) -> Result<Vec<u8>, String> {
        let entry = self.pages.get(page).ok_or("There is no such page.")?;
        self.read(&entry.clone(), MAX_FILE)
    }

    /// The Mokuro text someone put inside the file.
    pub fn text_inside(&mut self) -> Option<Result<mokuro::Volume, String>> {
        Some(self.text_file()?.and_then(|b| mokuro::parse(&b)))
    }

    /// The same, to be parsed while pages are read.
    pub fn text_file(&mut self) -> Option<Result<Vec<u8>, String>> {
        let entry = self.texts.first()?.clone();
        Some(self.read(&entry, mokuro::MAX_BYTES))
    }

    /// Writes the pages into a new CBZ, as they are.
    pub fn write_cbz(&mut self, to: impl Write + Seek) -> Result<(), String> {
        let mut zip = zip::ZipWriter::new(to);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for entry in self.pages.clone() {
            let bytes = self.read(&entry, MAX_FILE)?;
            zip.start_file(entry.name.as_str(), options)
                .map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn read(&mut self, entry: &Entry, limit: u64) -> Result<Vec<u8>, String> {
        if entry.bytes > limit {
            return Err("This page is too large.".into());
        }
        match &mut self.backend {
            Backend::Zip(zip) => {
                let file = zip.by_index(entry.at as usize).map_err(damaged)?;
                read_all(file, limit)
            }
            Backend::Tar(source) => {
                source.seek(SeekFrom::Start(entry.at)).map_err(damaged)?;
                let bytes = read_all(source.take(entry.bytes), limit)?;
                if (bytes.len() as u64) < entry.bytes {
                    return Err(damaged("the file ends early"));
                }
                Ok(bytes)
            }
            Backend::SevenZip(archive, source) => {
                let wanted = entry.at as usize;
                let block = archive.stream_map.file_block_index[wanted];
                let block = block.ok_or_else(|| damaged("no data"))?;
                let first = archive.stream_map.block_first_file_index[block];
                let mut found = None;
                let mut at = first;
                seven_block(archive, source, block, &mut |reader| {
                    at += 1;
                    if at - 1 < wanted {
                        return Ok(true);
                    }
                    found = Some(read_all(reader, limit));
                    Ok(false)
                })?;
                found.unwrap_or_else(|| Err(damaged("no data")))
            }
            Backend::Rar(archive) => archive
                .read_member_at_with_options(entry.at as usize, rar_options(limit))
                .map_err(rar_error)?
                .ok_or_else(|| damaged("no data")),
            Backend::Folder(open) => {
                let file = open(entry.at as usize)
                    .map_err(|e| format!("This page cannot be opened: {e}"))?;
                read_all(file, limit)
            }
            Backend::Unpacked(dir) => {
                let file = File::open(dir.join(entry.at.to_string()))
                    .map_err(|e| format!("This page cannot be opened: {e}"))?;
                read_all(file, limit)
            }
        }
    }

    /// A page of a solid archive needs all pages before it. Such a comic is
    /// unpacked once.
    fn unpack_solid(
        &mut self,
        details: Option<&Entry>,
        cache: &Path,
        progress: Progress,
    ) -> Result<(), String> {
        let solid = match &self.backend {
            Backend::SevenZip(archive, _) => {
                let mut blocks: Vec<_> = self
                    .pages
                    .iter()
                    .map(|p| archive.stream_map.file_block_index[p.at as usize])
                    .collect();
                blocks.sort_unstable();
                blocks.windows(2).any(|b| b[0] == b[1])
            }
            Backend::Rar(archive) => archive.is_solid(),
            _ => false,
        };
        if !solid {
            return Ok(());
        }
        let dir = cache.join(&self.id);
        let done = dir.join("complete");
        if !done.is_file() {
            let wanted: BTreeMap<u64, u64> = self
                .pages
                .iter()
                .chain(self.texts.iter().filter(|t| t.bytes <= mokuro::MAX_BYTES))
                .chain(details.filter(|d| d.bytes <= MAX_INFO))
                .map(|e| (e.at, e.bytes))
                .collect();
            let total: u64 = wanted.values().sum();
            if total > MAX_UNPACKED {
                return Err("This comic is too large to unpack.".into());
            }
            // Finished under another name, so half of one never counts.
            let part = cache.join(format!("{}.part-{}", self.id, std::process::id()));
            let _ = fs::remove_dir_all(&part);
            let result = fs::create_dir_all(&part)
                .map_err(|e| e.to_string())
                .and_then(|()| self.unpack(&wanted, total, &part, progress))
                .and_then(|()| {
                    File::create(part.join("complete")).map_err(|e| e.to_string())?;
                    if dir.exists() {
                        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
                    }
                    fs::rename(&part, &dir).map_err(|e| e.to_string())
                });
            if result.is_err() {
                let _ = fs::remove_dir_all(&part);
            }
            // Another window may have been first.
            if !done.is_file() {
                result?;
            }
        }
        // `trim` removes the one opened longest ago.
        let _ = File::options()
            .write(true)
            .open(&done)
            .and_then(|f| f.set_modified(std::time::SystemTime::now()));
        self.backend = Backend::Unpacked(dir);
        Ok(())
    }

    fn unpack(
        &mut self,
        wanted: &BTreeMap<u64, u64>,
        total: u64,
        dir: &Path,
        progress: Progress,
    ) -> Result<(), String> {
        let mut done = 0;
        let mut save = |at: u64, bytes: &[u8]| {
            fs::write(dir.join(at.to_string()), bytes)
                .map_err(|e| format!("There is no room to unpack this comic: {e}"))?;
            done += bytes.len() as u64;
            if progress(done, total.max(done)) {
                Ok(())
            } else {
                Err(CANCELLED.to_owned())
            }
        };
        match &mut self.backend {
            Backend::Rar(archive) => {
                let indices: Vec<usize> = wanted.keys().map(|&at| at as usize).collect();
                let options = rar_options(MAX_FILE).with_max_total_output_bytes(MAX_UNPACKED);
                for item in archive
                    .read_members_iter(&indices, options)
                    .map_err(rar_error)?
                {
                    let (index, bytes) = item.map_err(rar_error)?;
                    save(index as u64, &bytes)?;
                }
                Ok(())
            }
            Backend::SevenZip(archive, source) => {
                for block in 0..archive.blocks.len() {
                    let mut at = archive.stream_map.block_first_file_index[block] as u64;
                    let mut failed = None;
                    seven_block(archive, source, block, &mut |reader| {
                        at += 1;
                        if !wanted.contains_key(&(at - 1)) {
                            return Ok(true);
                        }
                        failed = read_all(reader, MAX_FILE)
                            .and_then(|bytes| save(at - 1, &bytes))
                            .err();
                        Ok(failed.is_none())
                    })?;
                    if let Some(e) = failed {
                        return Err(e);
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn rar_options(limit: u64) -> rars::ArchiveReadOptions<'static> {
    rars::ArchiveReadOptions::new()
        .with_max_member_output_bytes(limit)
        .with_max_rar50_dictionary_bytes(MAX_DICTIONARY)
}

/// Every file of a block in turn, empty ones between them included. `each`
/// returns `false` to stop.
fn seven_block(
    archive: &sevenz_rust2::Archive,
    source: &mut BufReader<Box<dyn Source>>,
    block: usize,
    each: &mut dyn FnMut(&mut dyn Read) -> Result<bool, sevenz_rust2::Error>,
) -> Result<(), String> {
    let password = sevenz_rust2::Password::empty();
    sevenz_rust2::BlockDecoder::new_with_memory_limit(
        1,
        (MAX_DICTIONARY / 1024) as usize,
        block,
        archive,
        &password,
        source,
    )
    .for_each_entries(&mut |_, reader| each(reader))
    .map(drop)
    .map_err(seven_error)
}

/// What is inside instead of pages, said so the user can act on it.
fn nothing_in(entries: &[Entry]) -> String {
    let comics = entries.iter().filter(|e| is_comic(&e.name)).count();
    match comics {
        0 => "There are no pictures in this file.".into(),
        1 => "There is a comic inside this file. Unpack it first.".into(),
        n => format!("There are {n} comics inside this file. Unpack it first."),
    }
}

/// By extension. `.zip`, `.rar`, `.7z` and `.tar` may hold something else.
pub fn is_comic(path: &str) -> bool {
    matches!(
        extension(&path.replace('\\', "/")).as_str(),
        "cbz" | "cbr" | "cb7" | "cbt"
    )
}

pub fn is_archive(path: &str) -> bool {
    is_comic(path)
        || matches!(
            extension(&path.replace('\\', "/")).as_str(),
            "zip" | "rar" | "7z" | "tar"
        )
}

fn open_file(mut source: Box<dyn Source>) -> Result<(Kind, Backend, Vec<Entry>), String> {
    let mut head = Vec::new();
    source
        .rewind()
        .and_then(|()| source.by_ref().take(512).read_to_end(&mut head))
        .and_then(|_| source.rewind())
        .map_err(|e| format!("This comic cannot be read: {e}"))?;
    if head.starts_with(b"PK") {
        let zip = zip::ZipArchive::new(BufReader::new(source)).map_err(damaged)?;
        return open_zip(zip);
    }
    if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return open_seven(source);
    }
    if head.starts_with(b"Rar!\x1A\x07") || head.starts_with(b"RE~^") {
        return open_rar(source);
    }
    if head.get(257..262) == Some(b"ustar") {
        return open_tar(source);
    }
    // Tar files from before 1988 have no mark.
    if head.len() == 512
        && let Ok(tar) = open_tar(source)
    {
        return Ok(tar);
    }
    Err("This is not a comic file 夜读 can read.".into())
}

fn open_zip(
    mut zip: zip::ZipArchive<BufReader<Box<dyn Source>>>,
) -> Result<(Kind, Backend, Vec<Entry>), String> {
    if zip.len() > MAX_FILES {
        return Err(too_many());
    }
    let mut entries = Vec::with_capacity(zip.len());
    let mut any_locked = false;
    for i in 0..zip.len() {
        // One bad entry must not hide the others.
        let Ok(file) = zip.by_index_raw(i) else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        any_locked |= file.encrypted();
        // Many tools write UTF-8 without saying so.
        let name = match std::str::from_utf8(file.name_raw()) {
            Ok(name) => name.to_owned(),
            Err(_) => file.name().map(|n| n.into_owned()).unwrap_or_default(),
        };
        entries.push(Entry {
            name: name.replace('\\', "/"),
            bytes: file.size(),
            sum: file.crc32().to_le_bytes().to_vec(),
            at: i as u64,
        });
    }
    if any_locked {
        return Err(locked());
    }
    Ok((Kind::Zip, Backend::Zip(zip), entries))
}

fn open_seven(source: Box<dyn Source>) -> Result<(Kind, Backend, Vec<Entry>), String> {
    let mut source = BufReader::new(source);
    let archive = sevenz_rust2::Archive::read_with_memory_limit(
        &mut source,
        &sevenz_rust2::Password::empty(),
        (MAX_DICTIONARY / 1024) as usize,
    )
    .map_err(seven_error)?;
    if archive.files.len() > MAX_FILES {
        return Err(too_many());
    }
    if (0..archive.files.len()).any(|i| archive.is_file_encrypted(i)) {
        return Err(locked());
    }
    let entries = archive.files.iter().enumerate();
    let entries = entries
        .filter(|(_, f)| f.has_stream && !f.is_directory && !f.is_anti_item)
        .map(|(i, f)| Entry {
            name: f.name.replace('\\', "/"),
            bytes: f.size,
            sum: if f.has_crc {
                (f.crc as u32).to_le_bytes().to_vec()
            } else {
                Vec::new()
            },
            at: i as u64,
        })
        .collect();
    Ok((
        Kind::SevenZip,
        Backend::SevenZip(Box::new(archive), source),
        entries,
    ))
}

struct Boxed(Box<dyn Source>);

impl Read for Boxed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Seek for Boxed {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

fn open_rar(source: Box<dyn Source>) -> Result<(Kind, Backend, Vec<Entry>), String> {
    let options = rars::ArchiveReadOptions::new()
        .with_max_header_count(2 * MAX_FILES as u64)
        .with_max_header_bytes(64 << 20);
    let archive =
        rars::ArchiveReader::read_reader_with_options(Boxed(source), options).map_err(rar_error)?;
    if archive.is_volume() {
        return Err("This comic is split into several files. Join them first.".into());
    }
    let encoding = archive.detect_legacy_name_encoding();
    let mut entries = Vec::new();
    for (i, member) in archive.member_refs().enumerate() {
        if !member.has_payload() || member.is_directory() || member.is_redirection() {
            continue;
        }
        let name = member
            .decoded_name(encoding)
            .map(|n| String::from_utf8_lossy(&n).replace('\\', "/"))
            .unwrap_or_default();
        let sum = member.crc32();
        let meta = member.to_owned().meta;
        if meta.is_encrypted {
            return Err(locked());
        }
        entries.push(Entry {
            name,
            bytes: meta.unpacked_size,
            sum: sum.map_or(Vec::new(), |c| c.to_le_bytes().to_vec()),
            at: i as u64,
        });
    }
    Ok((Kind::Rar, Backend::Rar(Box::new(archive)), entries))
}

fn open_tar(mut source: Box<dyn Source>) -> Result<(Kind, Backend, Vec<Entry>), String> {
    let mut entries = Vec::new();
    {
        let mut tar = tar::Archive::new(BufReader::new(&mut source));
        for entry in tar.entries_with_seek().map_err(damaged)? {
            // What was read before the damage still opens.
            let Ok(entry) = entry else { break };
            if !entry.header().entry_type().is_file() {
                continue;
            }
            entries.push(Entry {
                name: String::from_utf8_lossy(&entry.path_bytes()).replace('\\', "/"),
                bytes: entry.size(),
                sum: Vec::new(),
                at: entry.raw_file_position(),
            });
            if entries.len() > MAX_FILES {
                return Err(too_many());
            }
        }
    }
    if entries.is_empty() {
        return Err(damaged("no files"));
    }
    Ok((Kind::Tar, Backend::Tar(source), entries))
}

/// SHA-256 over the pages' names, sizes and checksums. The archive has all of
/// them in its index, so this takes milliseconds.
fn identity(pages: &[Entry]) -> String {
    let root = shared_root(pages.iter().map(|p| p.name.as_str()));
    let mut pages: Vec<_> = pages
        .iter()
        .map(|p| (&p.name[root..], p.bytes, &p.sum))
        .collect();
    pages.sort_unstable();
    let mut hash = Sha256::new();
    for (name, bytes, sum) in pages {
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name);
        hash.update(bytes.to_le_bytes());
        hash.update([sum.len() as u8]);
        hash.update(sum);
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What a `.zip` is, which is also what Yomitan dictionaries come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZipHolds {
    Dictionary,
    Comic,
    /// Neither.
    Other,
}

pub fn zip_holds(source: impl Source + 'static) -> Result<ZipHolds, String> {
    let source: Box<dyn Source> = Box::new(source);
    let zip = zip::ZipArchive::new(BufReader::new(source)).map_err(damaged)?;
    let names: Vec<String> = zip
        .file_names_raw()
        .map(|n| String::from_utf8_lossy(n).replace('\\', "/"))
        .filter(|n| !n.ends_with('/') && !is_junk(n))
        .collect();
    if names.iter().any(|n| n == "index.json") {
        return Ok(ZipHolds::Dictionary);
    }
    let pictures = names.iter().filter(|n| is_picture(n)).count();
    Ok(if pictures > 0 && pictures * 2 >= names.len() {
        ZipHolds::Comic
    } else {
        ZipHolds::Other
    })
}

/// Deletes unpacked comics, those opened longest ago first, until at most
/// `limit` bytes are left. `keep` stays.
pub fn trim(cache: &Path, keep: Option<&str>, limit: u64) {
    let Ok(dirs) = fs::read_dir(cache) else {
        return;
    };
    let mut found: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    for dir in dirs.flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        // Only what `unpack_solid` made.
        let id = name.split(".part-").next().unwrap_or_default();
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || !dir.path().is_dir() {
            continue;
        }
        let opened = fs::metadata(dir.path().join("complete"))
            .or_else(|_| dir.metadata())
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let bytes = fs::read_dir(dir.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| f.metadata().ok())
            .map(|m| m.len())
            .sum();
        // An unfinished one may be under way in another window.
        let unfinished = name.contains(".part-");
        let fresh = opened.elapsed().is_ok_and(|t| t.as_secs() < 24 * 3600);
        if keep != Some(name.as_str()) && !(unfinished && fresh) {
            found.push((
                opened,
                if unfinished { u64::MAX / 4 } else { bytes },
                dir.path(),
            ));
        }
    }
    found.sort();
    let mut total: u64 = found.iter().map(|f| f.1).fold(0, u64::saturating_add);
    for (_, bytes, path) in found {
        if total <= limit {
            break;
        }
        if fs::remove_dir_all(path).is_ok() {
            total = total.saturating_sub(bytes);
        }
    }
}

/// Copies a file, so that a full disk or a crash never leaves half of one.
pub fn copy_file(
    from: &mut dyn Read,
    to: &Path,
    progress: Progress,
    total: u64,
) -> Result<(), String> {
    write_file(to, |out| {
        let mut buffer = vec![0; 1 << 20];
        let mut done = 0;
        loop {
            let n = from.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(());
            }
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            if !progress(done, total.max(done)) {
                return Err(CANCELLED.into());
            }
        }
    })
}

pub(crate) fn write_file(
    to: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let part = to.with_extension("part");
    let result = File::create(&part)
        .map_err(|e| e.to_string())
        .and_then(|file| {
            let mut out = BufWriter::new(file);
            write(&mut out)?;
            out.flush().map_err(|e| e.to_string())?;
            out.get_ref().sync_all().map_err(|e| e.to_string())
        })
        .and_then(|()| fs::rename(&part, to).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
#[path = "book_tests.rs"]
pub(crate) mod tests;

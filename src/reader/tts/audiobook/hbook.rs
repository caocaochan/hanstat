//! Portable, versioned read-aloud audio. Archive paths never select a library or cache directory.
use super::{Book, SourceBook, cached_azure_voices};
use crate::reader::tts::{
    MP3, OPUS, Speech, VoiceSlot, book_folder, cache_root, duchinese::DuBook, legacy_path_in, local,
};
use crate::reader::{Settings, epub::Epub};
use hanstat::{books, history};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, TempPath};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const MANIFEST: &str = "manifest.json";
const MAX_METADATA: u64 = 4 << 20;
const PREFERRED: &str = "imported-voice.json";

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    book_id: String,
    filename: String,
    includes_book: bool,
    profiles: Vec<Speech>,
    preferred: Option<u64>,
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn book_filename(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !device.is_empty()
        && !matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            device
                .strip_prefix(p)
                .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
        })
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && (ext.eq_ignore_ascii_case("epub") || ext.eq_ignore_ascii_case("txt"))
}

fn clip(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(key, ext)| hex(key, 16) && matches!(ext, MP3 | OPUS))
}

fn native(name: &str) -> Option<(usize, &str)> {
    let (index, ext) = name.strip_prefix("native/")?.split_once('.')?;
    let spine: usize = index.parse().ok()?;
    (index == spine.to_string() && matches!(ext, "json" | MP3)).then_some((spine, ext))
}

pub(crate) fn imported_voice(dir: &Path) -> Option<Speech> {
    serde_json::from_reader(File::open(dir.join(PREFERRED)).ok()?).ok()
}

pub(crate) fn forget_voice(dir: &Path) -> io::Result<()> {
    match fs::remove_file(dir.join(PREFERRED)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub(crate) fn export(
    path: &Path,
    id: Option<String>,
    traditional: bool,
    include: bool,
    dest: &Path,
    replace: bool,
) -> Result<usize> {
    export_from(&cache_root(), path, id, traditional, include, dest, replace)
}

fn export_from(
    root: &Path,
    path: &Path,
    id: Option<String>,
    traditional: bool,
    include: bool,
    dest: &Path,
    replace: bool,
) -> Result<usize> {
    let book_id = history::file_id(path)?;
    if id.as_ref().is_some_and(|id| id != &book_id) {
        return Err("The book has changed since analysis. Open it again before exporting.".into());
    }
    let source = SourceBook {
        path: path.into(),
        id: id.unwrap_or_else(|| path.display().to_string()),
        traditional,
    };
    let epub = Epub::open(path)?;
    let settings = Settings::load()
        .tts
        .for_language(VoiceSlot::for_book(traditional, epub.korean));
    let book = Book::scan(
        &epub,
        &source,
        root.join(book_folder(&epub.title, &source.id)),
        &settings,
        &cached_azure_voices(&settings.region),
        &local::VoiceStore::default().list_voices()?,
    );
    let coverage = book.coverage(None);
    let preferred = book
        .preferred(&vec![true; book.chapters.len()], &coverage)
        .map(|(speech, _, _)| speech.key(""));
    let mut files = BTreeMap::new();
    // Keep even per-book clips made before profiles were recorded.
    match fs::read_dir(&book.dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if clip(&name) && entry.file_type()?.is_file() {
                    files.insert(name, entry.path());
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    // Old Azure clips were shared across titles. Only include keys derived from this book.
    for profile in &coverage {
        if profile.speech.ext() != MP3 {
            continue;
        }
        for (ch, &count) in book.chapters.iter().zip(&profile.sentences) {
            if count == 0 {
                continue;
            }
            for sentence in &ch.sentences {
                let key = profile.speech.key(&sentence.text);
                let name = format!("{key:016x}.mp3");
                if let std::collections::btree_map::Entry::Vacant(entry) = files.entry(name) {
                    let old = legacy_path_in(root, key);
                    if old.is_file() {
                        entry.insert(old);
                    }
                }
            }
        }
    }
    if epub.duchinese {
        let du = DuBook::open(path, &epub.spine, traditional, &book.dir);
        for i in 0..epub.spine.len() {
            if let Some((timing, audio)) = du.chapter_files(i) {
                files.insert(format!("native/{i}.json"), timing);
                files.insert(format!("native/{i}.mp3"), audio);
            }
        }
    }
    let count = files.keys().filter(|name| !name.ends_with(".json")).count()
        + if include {
            embedded_narration(&epub)
        } else {
            0
        };
    if count == 0 {
        return Err("This book has no saved audio to export.".into());
    }
    let mut filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if !book_filename(&filename) {
        let mut magic = [0; 4];
        let epub = File::open(path)?.read(&mut magic)? == 4 && magic == *b"PK\x03\x04";
        filename = if epub { "Book.epub" } else { "Book.txt" }.into();
    }
    let manifest = Manifest {
        format: "hanstat-book-audio".into(),
        version: 1,
        book_id,
        filename,
        includes_book: include,
        profiles: coverage.into_iter().map(|p| p.speech).collect(),
        preferred,
    };
    if include {
        files.insert("book".into(), path.into());
    }
    write_bundle(dest, &manifest, &files, replace)?;
    Ok(count)
}

fn embedded_narration(epub: &Epub) -> usize {
    if !epub.korean {
        return 0;
    }
    epub.spine
        .iter()
        .filter(|page| {
            epub.overlays
                .get(*page)
                .is_some_and(|smil| epub.read_text(smil).is_some())
        })
        .count()
}

fn write_bundle(
    dest: &Path,
    manifest: &Manifest,
    files: &BTreeMap<String, PathBuf>,
    replace: bool,
) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(dest.parent().unwrap_or(Path::new(".")))?;
    let mut zip = ZipWriter::new(BufWriter::new(tmp.as_file_mut()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(MANIFEST, opts)?;
    let json = serde_json::to_vec(manifest)?;
    if json.len() as u64 > MAX_METADATA {
        return Err("Audio metadata is too large.".into());
    }
    zip.write_all(&json)?;
    for (name, path) in files {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        zip.start_file(name.as_str(), opts.large_file(size >= u32::MAX as u64))?;
        if io::copy(&mut file, &mut zip)? != size {
            return Err(format!("{} changed during export.", path.display()).into());
        }
    }
    zip.finish()?.flush()?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(dest)?;
    } else {
        tmp.persist_noclobber(dest)?;
    }
    Ok(())
}

pub(crate) enum Imported {
    NeedBook(String),
    Ready {
        path: PathBuf,
        count: usize,
        in_library: bool,
    },
}

pub(crate) fn import(
    bundle: &Path,
    books: &Path,
    library: &HashMap<String, PathBuf>,
    selected: Option<&Path>,
) -> Result<Imported> {
    import_into(bundle, books, &cache_root(), library, selected)
}

fn import_into(
    bundle: &Path,
    books: &Path,
    root: &Path,
    library: &HashMap<String, PathBuf>,
    selected: Option<&Path>,
) -> Result<Imported> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(bundle)?))?;
    zip.validate_header_consistency()?;
    let manifest: Manifest = {
        let entry = zip.by_name(MANIFEST)?;
        if entry.size() > MAX_METADATA || entry.compression() != CompressionMethod::Stored {
            return Err("Invalid audio package manifest.".into());
        }
        let mut bytes = Vec::new();
        entry.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_METADATA {
            return Err("Audio metadata is too large.".into());
        }
        serde_json::from_slice(&bytes)?
    };
    if manifest.format != "hanstat-book-audio" || manifest.version != 1 {
        return Err("Unsupported 夜读 audio package format or version.".into());
    }
    if !hex(&manifest.book_id, 64) || !book_filename(&manifest.filename) {
        return Err("Invalid book identity or filename in the audio package.".into());
    }
    let registered = library.get(&manifest.book_id).filter(|p| p.is_file());
    let existing = registered
        .cloned()
        .or_else(|| books::stored(books, &manifest.book_id));
    let scratch = tempfile::tempdir()?;
    let embedded = scratch.path().join(&manifest.filename);
    if manifest.includes_book != zip.index_for_name("book").is_some() {
        return Err("The package contents disagree with its book manifest.".into());
    }
    let source = if manifest.includes_book {
        copy_entry(zip.by_name("book")?, &embedded)?;
        verify_book(&embedded, &manifest.book_id)?;
        existing.as_deref().unwrap_or(&embedded)
    } else if let Some(path) = existing.as_deref().or(selected) {
        path
    } else {
        return Ok(Imported::NeedBook(manifest.filename));
    };
    if source != embedded {
        verify_book(source, &manifest.book_id)?;
    }

    // Stage and CRC-check every member before publishing. The temporary cache is on the
    // destination filesystem so complete files can be moved into place without copying.
    fs::create_dir_all(root)?;
    let stage = tempfile::tempdir_in(root)?;
    let mut members = Vec::new();
    let mut recordings = HashSet::new();
    let mut timings = HashSet::new();
    let epub = Epub::open(source)?;
    let mut count = if manifest.includes_book {
        embedded_narration(&epub)
    } else {
        0
    };
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        if name == MANIFEST || name == "book" {
            continue;
        }
        if let Some((index, ext)) = native(&name) {
            if !epub.duchinese
                || epub
                    .spine
                    .get(index)
                    .and_then(|p| crate::reader::tts::duchinese::lesson_from_spine(p))
                    .is_none()
            {
                return Err("Native recording refers to an unknown chapter.".into());
            }
            fs::create_dir_all(stage.path().join("native"))?;
            if ext == MP3 {
                recordings.insert(index);
            } else {
                timings.insert(index);
            }
        } else if !clip(&name) {
            return Err(format!("Unexpected audio package entry {name:?}.").into());
        }
        copy_entry(entry, &stage.path().join(&name))?;
        count += usize::from(!name.ends_with(".json"));
        members.push(name);
    }
    if count == 0 || recordings != timings {
        return Err("The package has no audio or is missing native chapter data.".into());
    }
    for profile in &manifest.profiles {
        if let Some(settings) = &profile.local {
            if settings.designed.as_ref().is_some_and(|id| !hex(id, 32))
                || !(40..=400).contains(&settings.chunk_chars)
                || !(1..=4).contains(&settings.parallel)
            {
                return Err("Invalid local voice settings in the audio package.".into());
            }
        } else if profile.voice.is_empty()
            || !profile
                .voice
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return Err("Invalid Azure voice name in the audio package.".into());
        }
        profile.record(stage.path())?;
        members.push(format!("profiles/{:016x}.json", profile.key("")));
    }
    if let Some(key) = manifest.preferred {
        let speech = manifest
            .profiles
            .iter()
            .find(|s| s.key("") == key)
            .ok_or("Missing preferred audio profile.")?;
        fs::write(stage.path().join(PREFERRED), serde_json::to_vec(speech)?)?;
        members.push(PREFERRED.into());
    }
    let path = if let Some(registered) = registered {
        registered.clone()
    } else {
        let imported = books::import(books, source, Some(&manifest.book_id))?;
        if imported.id != manifest.book_id {
            return Err("The book changed during import.".into());
        }
        imported.path
    };
    let title = if path.file_stem() != source.file_stem() {
        Epub::open(&path)?.title.clone()
    } else {
        epub.title.clone()
    };
    let dir = root.join(book_folder(&title, &manifest.book_id));
    // Publish the entire cache at once on a fresh instance. Merge by immutable clip key
    // otherwise, allowing interrupted imports to resume and preserving local recordings.
    if dir.exists() || fs::rename(stage.path(), &dir).is_err() {
        fs::create_dir_all(&dir)?;
        for name in members {
            let dest = dir.join(&name);
            if dest.is_file() {
                continue;
            }
            fs::create_dir_all(dest.parent().unwrap())?;
            let tmp = TempPath::try_from_path(stage.path().join(name))?;
            if let Err(e) = tmp.persist_noclobber(&dest)
                && !(e.error.kind() == io::ErrorKind::AlreadyExists && dest.is_file())
            {
                return Err(e.error.into());
            }
        }
    }
    Ok(Imported::Ready {
        path,
        count,
        in_library: registered.is_some(),
    })
}

fn verify_book(path: &Path, id: &str) -> Result<()> {
    if history::file_id(path)? != id {
        return Err(
            "The EPUB or TXT does not match the book used to make this audio package.".into(),
        );
    }
    Ok(())
}

fn copy_entry(mut entry: zip::read::ZipFile<'_, BufReader<File>>, dest: &Path) -> Result<()> {
    let size = entry.size();
    if !entry.is_file()
        || entry.compression() != CompressionMethod::Stored
        || size != entry.compressed_size()
        || size == 0
    {
        return Err(format!("Invalid package entry {:?}.", entry.name()?).into());
    }
    let mut out = File::create_new(dest)?;
    if io::copy(&mut entry, &mut out)? != size {
        return Err(format!("Incomplete package entry {:?}.", entry.name()?).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

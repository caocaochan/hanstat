//! Desktop-compatible `.hbook` audio package import/export, sentence splitting,
//! `xxh64` clip keying, and chapter audio coverage scanning for Android Media3 playback.

use crate::{ReaderBook, ReaderError};
use hanstat_reading_core::tree::{self, Chapter, SheetCache};
use hanstat_reading_core::xxh64::xxh64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MANIFEST: &str = "manifest.json";
const PREFERRED: &str = "imported-voice.json";
const MAX_METADATA: u64 = 4 << 20;
const SOFT_SPLIT: usize = 120;
const HARD_SPLIT: usize = 300;
const AZURE_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";
const OPUS_FORMAT: &str = "ogg-opus-24khz-mono-32kbps-vbr";
const QWEN_TTS_MODEL_ID: &str = "qwen3-tts-1.7b-customvoice-q8_0";
const LOCAL_CUTS: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct LocalSettings {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    korean: bool,
    speaker: String,
    designed: Option<String>,
    instruct: String,
    temperature: f32,
    top_k: u32,
    top_p: f32,
    repetition_penalty: f32,
    sub_temperature: f32,
    sub_top_k: u32,
    sub_top_p: f32,
    seed: u32,
    chunk_chars: usize,
    parallel: usize,
}

impl Default for LocalSettings {
    fn default() -> Self {
        Self {
            korean: false,
            speaker: "vivian".into(),
            designed: None,
            instruct: String::new(),
            temperature: 0.9,
            top_k: 50,
            top_p: 1.0,
            repetition_penalty: 1.05,
            sub_temperature: 0.9,
            sub_top_k: 50,
            sub_top_p: 1.0,
            seed: 42,
            chunk_chars: 180,
            parallel: 1,
        }
    }
}

impl LocalSettings {
    fn key_text(&self) -> String {
        let voice = match &self.designed {
            Some(id) => format!("qwen3-tts-1.7b-base-q8_0|{OPUS_FORMAT}|cuts-{LOCAL_CUTS}|{id}"),
            None => format!(
                "{QWEN_TTS_MODEL_ID}|{OPUS_FORMAT}|cuts-{LOCAL_CUTS}|{}|{}",
                self.speaker,
                self.instruct.trim()
            ),
        };
        let mut key = format!(
            "{voice}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.temperature,
            self.top_k,
            self.top_p,
            self.repetition_penalty,
            self.sub_temperature,
            self.sub_top_k,
            self.sub_top_p,
            self.seed,
            self.chunk_chars,
        );
        if self.korean {
            key.push_str("|korean");
        }
        key
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Speech {
    voice: String,
    rate: i32,
    local: Option<LocalSettings>,
}

impl Speech {
    fn key(&self, text: &str) -> u64 {
        let s = match &self.local {
            None => format!(
                "{}\u{1}{}\u{1}{AZURE_FORMAT}\u{1}{text}",
                self.voice, self.rate
            ),
            Some(l) => format!("{}\u{1}{text}", l.key_text()),
        };
        xxh64(s.as_bytes(), 0)
    }

    fn ext(&self) -> &'static str {
        if self.local.is_some() { "opus" } else { "mp3" }
    }

    fn profile_id(&self) -> String {
        format!("{:016x}", self.key(""))
    }

    fn label(&self) -> String {
        match &self.local {
            Some(local) => {
                if let Some(id) = &local.designed {
                    format!("Local voice ({})", &id[..id.len().min(8)])
                } else {
                    let speaker = local.speaker.trim();
                    let titled = if let Some(first) = speaker.chars().next() {
                        format!("{}{}", first.to_uppercase(), &speaker[first.len_utf8()..])
                    } else {
                        "Local".to_owned()
                    };
                    format!("Local · {titled}")
                }
            }
            None => {
                let short = self
                    .voice
                    .rsplit('-')
                    .next()
                    .unwrap_or(&self.voice)
                    .trim_end_matches("Neural");
                if self.rate != 0 {
                    format!("Azure · {short} ({:+}%)", self.rate)
                } else {
                    format!("Azure · {short}")
                }
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct HbookManifest {
    format: String,
    version: u32,
    book_id: String,
    filename: String,
    includes_book: bool,
    profiles: Vec<Speech>,
    preferred: Option<u64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SpokenSentence {
    pub index: u32,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub text: String,
    pub clip_path: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudioProfileSummary {
    pub profile_id: String,
    pub label: String,
    pub is_local: bool,
    pub ext: String,
    pub voice: String,
    pub rate: i32,
    pub cached_clips: u32,
    pub total_sentences: u32,
    pub preferred: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BookAudioSummary {
    pub total_sentences: u32,
    pub cached_files: u32,
    pub total_bytes: u64,
    pub preferred_profile_id: Option<String>,
    pub profiles: Vec<AudioProfileSummary>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HbookInspectInfo {
    pub book_id: String,
    pub filename: String,
    pub includes_book: bool,
    pub clip_count: u32,
    pub profile_labels: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HbookImportResult {
    pub book_id: String,
    pub filename: String,
    pub includes_book: bool,
    pub clip_count: u32,
    pub profile_count: u32,
    pub extracted_book_path: Option<String>,
}

// ---------------------------------------------------------------------------
// Desktop-exact sentence splitting (matches src/reader/tts/mod.rs & anki.rs)
// ---------------------------------------------------------------------------

fn ends_sentence(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

fn closer_char(c: char) -> bool {
    matches!(
        c,
        '」' | '』' | '”' | '’' | '）' | ')' | '》' | '】' | '〉' | '"' | '\''
    )
}

fn sentence_end(chars: &[char], at: usize, korean: bool) -> Option<usize> {
    let c = chars[at];
    let western = korean && matches!(c, '.' | '?' | '!');
    if !ends_sentence(c) && !western {
        return None;
    }
    let end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&ch| ends_sentence(ch) || closer_char(ch) || (korean && ch == '.'))
            .count();
    (!western
        || chars
            .get(end)
            .is_none_or(|ch| ch.is_whitespace() || *ch == '\0'))
    .then_some(end)
}

pub(crate) fn split_sentences_chars(chars: &[char], korean: bool) -> Vec<Range<u32>> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Range<u32>>, mut a: usize, mut b: usize| {
        let blank = |c: char| c.is_whitespace() || c == '\0';
        while a < b && blank(chars[a]) {
            a += 1;
        }
        while b > a && blank(chars[b - 1]) {
            b -= 1;
        }
        if chars[a..b].iter().any(|c| c.is_alphanumeric()) {
            out.push(a as u32..b as u32);
        }
    };
    let (n, mut start, mut i) = (chars.len(), 0, 0);
    while i < n {
        let c = chars[i];
        if c == '\0' || c == '\n' {
            push(&mut out, start, i);
            i += 1;
            start = i;
            continue;
        }
        i += 1;
        let len = i - start;
        if let Some(end) = sentence_end(chars, i - 1, korean) {
            i = end;
            push(&mut out, start, i);
            start = i;
        } else if (len >= SOFT_SPLIT && matches!(c, '，' | '、' | '：' | ',' | ':' | '—' | '…'))
            || len >= HARD_SPLIT
        {
            push(&mut out, start, i);
            start = i;
        }
    }
    push(&mut out, start, n);
    out
}

fn sentences_from_chapter(ch: &Chapter) -> Vec<Range<u32>> {
    let mut out = split_sentences_chars(&ch.chars, ch.korean);
    if !ch.spoiler_ranges.is_empty() {
        out.retain(|r| {
            !ch.spoiler_ranges
                .iter()
                .any(|s| r.start < s.end && s.start < r.end)
        });
    }
    out
}

fn sentence_text(chars: &[char], range: &Range<u32>) -> String {
    chars[range.start as usize..range.end as usize]
        .iter()
        .collect()
}

// ---------------------------------------------------------------------------
// Profile & file helpers
// ---------------------------------------------------------------------------

fn hex_str(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_book_filename(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && (ext.eq_ignore_ascii_case("epub") || ext.eq_ignore_ascii_case("txt"))
}

fn is_clip_filename(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(key, ext)| hex_str(key, 16) && matches!(ext, "mp3" | "opus"))
}

fn parse_native_entry(name: &str) -> Option<(usize, &str)> {
    let (index, ext) = name.strip_prefix("native/")?.split_once('.')?;
    let spine: usize = index.parse().ok()?;
    (index == spine.to_string() && matches!(ext, "json" | "mp3")).then_some((spine, ext))
}

fn sha256_file(path: &Path) -> Result<String, ReaderError> {
    let mut file = File::open(path).map_err(|e| ReaderError::Open {
        detail: format!("Could not open book file: {e}"),
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| ReaderError::Open {
            detail: format!("Could not read book file: {e}"),
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn load_profiles(audio_dir: &Path) -> (Vec<Speech>, Option<Speech>) {
    let mut profiles = Vec::new();
    let mut seen = HashSet::new();
    let profiles_dir = audio_dir.join("profiles");
    if let Ok(entries) = fs::read_dir(&profiles_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = fs::read(&path)
                && let Ok(speech) = serde_json::from_slice::<Speech>(&raw)
            {
                let id = speech.profile_id();
                if seen.insert(id) {
                    profiles.push(speech);
                }
            }
        }
    }
    let preferred = fs::read(audio_dir.join(PREFERRED))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Speech>(&raw).ok());
    if let Some(ref pref) = preferred
        && seen.insert(pref.profile_id())
    {
        profiles.push(pref.clone());
    }
    profiles.sort_by_key(Speech::label);
    (profiles, preferred)
}

fn save_speech_profile(audio_dir: &Path, speech: &Speech) -> Result<(), ReaderError> {
    let profiles_dir = audio_dir.join("profiles");
    fs::create_dir_all(&profiles_dir).map_err(|e| ReaderError::Open {
        detail: format!("Could not create audio profiles directory: {e}"),
    })?;
    let path = profiles_dir.join(format!("{}.json", speech.profile_id()));
    let json = serde_json::to_vec(speech).map_err(|e| ReaderError::Open {
        detail: format!("Could not encode audio profile: {e}"),
    })?;
    fs::write(&path, &json).map_err(|e| ReaderError::Open {
        detail: format!("Could not write audio profile: {e}"),
    })?;
    Ok(())
}

fn resolve_active_profile(audio_dir: &Path, preferred_profile_id: Option<&str>) -> Option<Speech> {
    let (profiles, preferred) = load_profiles(audio_dir);
    if let Some(req) = preferred_profile_id
        && let Some(found) = profiles.iter().find(|p| p.profile_id() == req)
    {
        return Some(found.clone());
    }
    preferred.or_else(|| profiles.into_iter().next())
}

// ---------------------------------------------------------------------------
// Exported UniFFI API
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn azure_clip_filename(voice: String, rate: i32, text: String) -> String {
    let speech = Speech {
        voice,
        rate,
        local: None,
    };
    format!("{:016x}.mp3", speech.key(&text))
}

#[uniffi::export]
pub fn record_azure_profile(
    audio_dir: String,
    voice: String,
    rate: i32,
    set_preferred: bool,
) -> Result<String, ReaderError> {
    let dir = Path::new(&audio_dir);
    let speech = Speech {
        voice,
        rate,
        local: None,
    };
    save_speech_profile(dir, &speech)?;
    if set_preferred {
        let json = serde_json::to_vec(&speech).map_err(|e| ReaderError::Open {
            detail: format!("Could not encode preferred voice: {e}"),
        })?;
        fs::write(dir.join(PREFERRED), &json).map_err(|e| ReaderError::Open {
            detail: format!("Could not write preferred voice: {e}"),
        })?;
    }
    Ok(speech.profile_id())
}

#[uniffi::export]
pub fn chapter_spoken_sentences(
    book: Arc<ReaderBook>,
    spine: u32,
    audio_dir: Option<String>,
    preferred_profile_id: Option<String>,
) -> Result<Vec<SpokenSentence>, ReaderError> {
    let active_dir = audio_dir.as_deref().map(Path::new);
    let active_speech =
        active_dir.and_then(|dir| resolve_active_profile(dir, preferred_profile_id.as_deref()));

    book.with_chapter(spine, |_, cached| {
        let ranges = sentences_from_chapter(&cached.tree);
        ranges
            .into_iter()
            .enumerate()
            .map(|(index, range)| {
                let text = sentence_text(&cached.tree.chars, &range);
                let utf16_start = cached.offsets.to_utf16(range.start).unwrap_or(0);
                let utf16_end = cached.offsets.to_utf16(range.end).unwrap_or(utf16_start);
                let clip_path = match (active_dir, active_speech.as_ref()) {
                    (Some(dir), Some(speech)) => {
                        let candidate =
                            dir.join(format!("{:016x}.{}", speech.key(&text), speech.ext()));
                        candidate
                            .is_file()
                            .then(|| candidate.to_string_lossy().into_owned())
                    }
                    _ => None,
                };
                SpokenSentence {
                    index: index as u32,
                    utf16_start,
                    utf16_end,
                    text,
                    clip_path,
                }
            })
            .collect()
    })
}

#[uniffi::export]
pub fn scan_book_audio(
    book: Arc<ReaderBook>,
    audio_dir: String,
) -> Result<BookAudioSummary, ReaderError> {
    let dir = Path::new(&audio_dir);
    let mut cached_names: HashSet<String> = HashSet::new();
    let mut total_bytes = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_clip_filename(&name)
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                total_bytes += meta.len();
                cached_names.insert(name);
            }
        }
    }

    let (profiles, preferred) = load_profiles(dir);
    let preferred_id = preferred.as_ref().map(Speech::profile_id);

    // Extract sentences across every chapter once to count exact clip coverage per profile.
    let mut all_sentences: Vec<String> = Vec::new();
    let mut sheets = SheetCache::default();
    let epub = book.epub_ref();
    for path in &epub.spine {
        let chapter = tree::build(epub, path, &mut sheets);
        for range in sentences_from_chapter(&chapter) {
            all_sentences.push(sentence_text(&chapter.chars, &range));
        }
    }
    let total_sentences = all_sentences.len() as u32;

    let profile_summaries: Vec<AudioProfileSummary> = profiles
        .into_iter()
        .map(|speech| {
            let ext = speech.ext();
            let mut hits = 0u32;
            for sentence in &all_sentences {
                let fname = format!("{:016x}.{ext}", speech.key(sentence));
                if cached_names.contains(&fname) {
                    hits += 1;
                }
            }
            let pid = speech.profile_id();
            AudioProfileSummary {
                preferred: preferred_id.as_deref() == Some(pid.as_str()),
                profile_id: pid,
                label: speech.label(),
                is_local: speech.local.is_some(),
                ext: ext.to_owned(),
                voice: speech.voice,
                rate: speech.rate,
                cached_clips: hits,
                total_sentences,
            }
        })
        .collect();

    Ok(BookAudioSummary {
        total_sentences,
        cached_files: cached_names.len() as u32,
        total_bytes,
        preferred_profile_id: preferred_id,
        profiles: profile_summaries,
    })
}

#[uniffi::export]
pub fn inspect_hbook(bundle_path: String) -> Result<HbookInspectInfo, ReaderError> {
    let file = File::open(&bundle_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not open audio package: {e}"),
    })?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| ReaderError::Open {
        detail: format!("Invalid .hbook archive: {e}"),
    })?;
    let manifest = read_hbook_manifest(&mut zip)?;
    let mut clip_count = 0u32;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i)
            && let Ok(name) = entry.name()
            && (is_clip_filename(&name)
                || parse_native_entry(&name).is_some_and(|(_, ext)| ext == "mp3"))
        {
            clip_count += 1;
        }
    }
    Ok(HbookInspectInfo {
        book_id: manifest.book_id,
        filename: manifest.filename,
        includes_book: manifest.includes_book,
        clip_count,
        profile_labels: manifest.profiles.iter().map(Speech::label).collect(),
    })
}

fn read_hbook_manifest(
    zip: &mut ZipArchive<BufReader<File>>,
) -> Result<HbookManifest, ReaderError> {
    let entry = zip.by_name(MANIFEST).map_err(|_| ReaderError::Open {
        detail: "Audio package is missing manifest.json.".to_owned(),
    })?;
    if entry.size() > MAX_METADATA || entry.compression() != CompressionMethod::Stored {
        return Err(ReaderError::Open {
            detail: "Invalid audio package manifest.".to_owned(),
        });
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_METADATA + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| ReaderError::Open {
            detail: format!("Failed to read audio manifest: {e}"),
        })?;
    let manifest: HbookManifest =
        serde_json::from_slice(&bytes).map_err(|e| ReaderError::Open {
            detail: format!("Invalid audio manifest JSON: {e}"),
        })?;
    if manifest.format != "hanstat-book-audio" || manifest.version != 1 {
        return Err(ReaderError::Open {
            detail: "Unsupported 夜读 audio package format or version.".to_owned(),
        });
    }
    if !hex_str(&manifest.book_id, 64) || !valid_book_filename(&manifest.filename) {
        return Err(ReaderError::Open {
            detail: "Invalid book identity or filename in the audio package.".to_owned(),
        });
    }
    if manifest.includes_book != zip.index_for_name("book").is_some() {
        return Err(ReaderError::Open {
            detail: "The package contents disagree with its book manifest.".to_owned(),
        });
    }
    Ok(manifest)
}

#[uniffi::export]
pub fn import_hbook(
    bundle_path: String,
    audio_root: String,
    extract_book_dir: String,
    existing_book_path: Option<String>,
) -> Result<HbookImportResult, ReaderError> {
    let file = File::open(&bundle_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not open audio package: {e}"),
    })?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| ReaderError::Open {
        detail: format!("Invalid .hbook archive: {e}"),
    })?;
    let manifest = read_hbook_manifest(&mut zip)?;

    let mut extracted_book_path: Option<String> = None;
    if manifest.includes_book {
        let out_dir = Path::new(&extract_book_dir);
        fs::create_dir_all(out_dir).map_err(|e| ReaderError::Open {
            detail: format!("Failed to create book staging directory: {e}"),
        })?;
        let book_out = out_dir.join(&manifest.filename);
        if book_out.exists() {
            let _ = fs::remove_file(&book_out);
        }
        {
            let mut entry = zip.by_name("book").map_err(|_| ReaderError::Open {
                detail: "Audio package is missing its embedded book.".to_owned(),
            })?;
            copy_stored_entry(&mut entry, &book_out)?;
        }
        let actual_hash = sha256_file(&book_out)?;
        if actual_hash != manifest.book_id {
            let _ = fs::remove_file(&book_out);
            return Err(ReaderError::Open {
                detail: "The embedded book hash does not match the audio package manifest."
                    .to_owned(),
            });
        }
        extracted_book_path = Some(book_out.to_string_lossy().into_owned());
    } else if let Some(ref existing) = existing_book_path {
        let actual_hash = sha256_file(Path::new(existing))?;
        if actual_hash != manifest.book_id {
            return Err(ReaderError::Open {
                detail:
                    "The selected book does not match the book used to create this audio package."
                        .to_owned(),
            });
        }
    } else {
        return Err(ReaderError::Open {
            detail: format!(
                "This audio package does not include the book file ({}). Import the matching book first.",
                manifest.filename
            ),
        });
    }

    let dest_dir = Path::new(&audio_root).join(&manifest.book_id);
    fs::create_dir_all(&dest_dir).map_err(|e| ReaderError::Open {
        detail: format!("Could not create audio cache directory: {e}"),
    })?;

    let mut clip_count = 0u32;
    let mut native_mp3 = HashSet::new();
    let mut native_json = HashSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| ReaderError::Open {
            detail: format!("Failed to read package entry: {e}"),
        })?;
        let name = entry
            .name()
            .map_err(|e| ReaderError::Open {
                detail: format!("Invalid package entry name: {e}"),
            })?
            .into_owned();
        if name == MANIFEST || name == "book" {
            continue;
        }
        let target: PathBuf = if let Some((spine, ext)) = parse_native_entry(&name) {
            fs::create_dir_all(dest_dir.join("native")).map_err(|e| ReaderError::Open {
                detail: format!("Could not create native audio directory: {e}"),
            })?;
            if ext == "mp3" {
                native_mp3.insert(spine);
                clip_count += 1;
            } else {
                native_json.insert(spine);
            }
            dest_dir.join(&name)
        } else if is_clip_filename(&name) {
            clip_count += 1;
            dest_dir.join(&name)
        } else {
            return Err(ReaderError::Open {
                detail: format!("Unexpected audio package entry {name:?}."),
            });
        };
        if target.is_file() {
            continue;
        }
        let tmp = target.with_extension("tmp");
        copy_stored_entry(&mut entry, &tmp)?;
        if fs::rename(&tmp, &target).is_err() {
            let _ = fs::copy(&tmp, &target);
            let _ = fs::remove_file(&tmp);
        }
    }

    if clip_count == 0 || native_mp3 != native_json {
        return Err(ReaderError::Open {
            detail: "The audio package contains no valid audio clips.".to_owned(),
        });
    }

    for profile in &manifest.profiles {
        save_speech_profile(&dest_dir, profile)?;
    }
    if let Some(pref_key) = manifest.preferred
        && let Some(speech) = manifest.profiles.iter().find(|s| s.key("") == pref_key)
        && let Ok(json) = serde_json::to_vec(speech)
    {
        let _ = fs::write(dest_dir.join(PREFERRED), json);
    }

    Ok(HbookImportResult {
        book_id: manifest.book_id,
        filename: manifest.filename,
        includes_book: manifest.includes_book,
        clip_count,
        profile_count: manifest.profiles.len() as u32,
        extracted_book_path,
    })
}

fn copy_stored_entry(
    entry: &mut zip::read::ZipFile<'_, BufReader<File>>,
    dest: &Path,
) -> Result<(), ReaderError> {
    let size = entry.size();
    if !entry.is_file()
        || entry.compression() != CompressionMethod::Stored
        || size != entry.compressed_size()
        || size == 0
    {
        return Err(ReaderError::Open {
            detail: format!("Invalid package entry {:?}.", entry.name()),
        });
    }
    let mut out = File::create(dest).map_err(|e| ReaderError::Open {
        detail: format!("Could not write extracted entry: {e}"),
    })?;
    let copied = io::copy(entry, &mut out).map_err(|e| ReaderError::Open {
        detail: format!("Could not extract package entry: {e}"),
    })?;
    if copied != size {
        return Err(ReaderError::Open {
            detail: format!("Incomplete package entry {:?}.", entry.name()),
        });
    }
    Ok(())
}

#[uniffi::export]
pub fn export_hbook(
    book_id: String,
    book_filename: String,
    book_file_path: String,
    audio_dir: String,
    dest_path: String,
    include_book: bool,
) -> Result<u32, ReaderError> {
    if !hex_str(&book_id, 64) {
        return Err(ReaderError::Open {
            detail: "Invalid book SHA-256 ID.".to_owned(),
        });
    }
    let dir = Path::new(&audio_dir);
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_clip_filename(&name) && entry.path().is_file() {
                files.insert(name, entry.path());
            }
        }
    }
    let native_dir = dir.join("native");
    if let Ok(entries) = fs::read_dir(&native_dir) {
        for entry in entries.flatten() {
            let sub = format!("native/{}", entry.file_name().to_string_lossy());
            if parse_native_entry(&sub).is_some() && entry.path().is_file() {
                files.insert(sub, entry.path());
            }
        }
    }
    let clip_count = files.keys().filter(|k| !k.ends_with(".json")).count() as u32;
    if clip_count == 0 {
        return Err(ReaderError::Open {
            detail: "This book has no saved audio to export.".to_owned(),
        });
    }
    let (profiles, preferred) = load_profiles(dir);
    let safe_name = if valid_book_filename(&book_filename) {
        book_filename
    } else if book_file_path.ends_with(".txt") {
        "Book.txt".to_owned()
    } else {
        "Book.epub".to_owned()
    };
    let manifest = HbookManifest {
        format: "hanstat-book-audio".to_owned(),
        version: 1,
        book_id,
        filename: safe_name,
        includes_book: include_book,
        profiles,
        preferred: preferred.map(|s| s.key("")),
    };
    if include_book {
        files.insert("book".to_owned(), PathBuf::from(&book_file_path));
    }

    let out_file = File::create(&dest_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not create export file: {e}"),
    })?;
    let mut zip = ZipWriter::new(BufWriter::new(out_file));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let manifest_bytes = serde_json::to_vec(&manifest).map_err(|e| ReaderError::Open {
        detail: format!("Could not encode manifest: {e}"),
    })?;
    zip.start_file(MANIFEST, opts)
        .and_then(|_| zip.write_all(&manifest_bytes).map_err(Into::into))
        .map_err(|e| ReaderError::Open {
            detail: format!("Could not write manifest: {e}"),
        })?;

    for (name, path) in &files {
        let mut src = File::open(path).map_err(|e| ReaderError::Open {
            detail: format!("Could not open audio file {name}: {e}"),
        })?;
        let size = src.metadata().map(|m| m.len()).unwrap_or(0);
        zip.start_file(name.as_str(), opts.large_file(size >= u32::MAX as u64))
            .map_err(|e| ReaderError::Open {
                detail: format!("Could not start zip entry {name}: {e}"),
            })?;
        io::copy(&mut src, &mut zip).map_err(|e| ReaderError::Open {
            detail: format!("Could not copy {name} into package: {e}"),
        })?;
    }
    zip.finish()
        .and_then(|mut w| w.flush().map_err(Into::into))
        .map_err(|e| ReaderError::Open {
            detail: format!("Could not finalize .hbook package: {e}"),
        })?;
    Ok(clip_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextEncoding, TextLanguage};

    #[test]
    fn sentence_splitting_and_xxh64_keys_match_desktop() {
        let chars: Vec<char> = "江面起雾时，渡口就只剩下那盏灯了。「快上船！」他说。"
            .chars()
            .collect();
        let spans = split_sentences_chars(&chars, false);
        let texts: Vec<String> = spans.iter().map(|r| sentence_text(&chars, r)).collect();
        assert_eq!(
            texts,
            vec![
                "江面起雾时，渡口就只剩下那盏灯了。",
                "「快上船！」",
                "他说。"
            ]
        );

        // Verify Azure clip filename matches exact desktop xxh64 format.
        let fname = azure_clip_filename("zh-CN-XiaoxiaoNeural".into(), 0, texts[0].clone());
        assert_eq!(fname.len(), 20);
        assert!(fname.ends_with(".mp3"));
        let expected_input = format!(
            "zh-CN-XiaoxiaoNeural\u{1}0\u{1}{AZURE_FORMAT}\u{1}{}",
            texts[0]
        );
        assert_eq!(
            fname,
            format!("{:016x}.mp3", xxh64(expected_input.as_bytes(), 0))
        );
    }

    #[test]
    fn hbook_export_inspect_import_and_scan_round_trip() {
        let dir = std::env::temp_dir().join(format!("yedu-hbook-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let txt_path = dir.join("story.txt");
        fs::write(
            &txt_path,
            "第一章 渡口\n江面起雾时，渡口就只剩下那盏灯了。小船驶进雾里。\n",
        )
        .unwrap();
        let book_id = sha256_file(&txt_path).unwrap();
        let book = ReaderBook::open(
            txt_path.to_string_lossy().into_owned(),
            TextEncoding::Utf8,
            TextLanguage::Chinese,
        )
        .unwrap();

        // Populate audio cache for sentence 0 and sentence 1 using an Azure voice.
        let src_audio = dir.join("src_audio");
        let pid = record_azure_profile(
            src_audio.to_string_lossy().into_owned(),
            "zh-CN-XiaoxiaoNeural".into(),
            0,
            true,
        )
        .unwrap();
        assert_eq!(pid.len(), 16);

        let sents = chapter_spoken_sentences(book.clone(), 0, None, None).unwrap();
        assert!(sents.len() >= 2);
        for s in &sents {
            let clip_name = azure_clip_filename("zh-CN-XiaoxiaoNeural".into(), 0, s.text.clone());
            fs::write(src_audio.join(clip_name), b"FAKE_MP3_BYTES_12345").unwrap();
        }

        // Export .hbook WITH embedded book.
        let hbook_path = dir.join("story.hbook");
        let exported = export_hbook(
            book_id.clone(),
            "story.txt".into(),
            txt_path.to_string_lossy().into_owned(),
            src_audio.to_string_lossy().into_owned(),
            hbook_path.to_string_lossy().into_owned(),
            true,
        )
        .unwrap();
        assert_eq!(exported as usize, sents.len());

        // Inspect .hbook.
        let info = inspect_hbook(hbook_path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(info.book_id, book_id);
        assert_eq!(info.filename, "story.txt");
        assert!(info.includes_book);
        assert_eq!(info.clip_count as usize, sents.len());

        // Import into a fresh audio root + extract dir.
        let dst_audio_root = dir.join("dst_audio");
        let extract_dir = dir.join("extracted");
        let imported = import_hbook(
            hbook_path.to_string_lossy().into_owned(),
            dst_audio_root.to_string_lossy().into_owned(),
            extract_dir.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
        assert_eq!(imported.book_id, book_id);
        assert!(imported.extracted_book_path.is_some());
        assert_eq!(imported.clip_count as usize, sents.len());

        // Scan and resolve chapter clips.
        let imported_book_audio_dir = dst_audio_root.join(&book_id);
        let summary = scan_book_audio(
            book.clone(),
            imported_book_audio_dir.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert_eq!(summary.cached_files as usize, sents.len());
        assert_eq!(summary.profiles.len(), 1);
        assert_eq!(summary.profiles[0].cached_clips as usize, sents.len());
        assert!(summary.profiles[0].preferred);

        let resolved = chapter_spoken_sentences(
            book,
            0,
            Some(imported_book_audio_dir.to_string_lossy().into_owned()),
            None,
        )
        .unwrap();
        assert!(resolved.iter().all(|s| s.clip_path.is_some()));

        let _ = fs::remove_dir_all(&dir);
    }
}

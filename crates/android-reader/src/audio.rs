//! Desktop-compatible `.hbook` audio package import/export, sentence splitting,
//! `xxh64` clip keying, and chapter audio coverage scanning for Android Media3 playback.

use crate::{ReaderBook, ReaderError};
use hanstat_reading_core::epub as core_epub;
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

#[derive(Clone, Debug, uniffi::Record)]
pub struct NativeAudioClip {
    pub audio_path: String,
    pub begin_ms: u64,
    pub end_ms: Option<u64>,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub text: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct NativeChapterAudio {
    pub label: String,
    pub clips: Vec<NativeAudioClip>,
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
    let mut out = split_sentences_chars(&ch.chars, ch.lang.is_ko());
    out.retain(|r| {
        let spoiler = !ch.spoiler_ranges.is_empty()
            && ch
                .spoiler_ranges
                .iter()
                .any(|s| r.start < s.end && s.start < r.end);
        !spoiler
            && ch.chars[r.start as usize..r.end as usize]
                .iter()
                .any(|&c| ch.counts(c))
    });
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

// ---------------------------------------------------------------------------
// Native EPUB 3 SMIL Media Overlay & DuChinese chapter narration
// ---------------------------------------------------------------------------

fn parse_smil_time_ms(value: &str) -> Option<u64> {
    let value = value.trim().strip_prefix("npt=").unwrap_or(value.trim());
    let seconds = if let Some(n) = value.strip_suffix("ms") {
        n.parse::<f64>().ok()? / 1000.0
    } else {
        value
            .strip_suffix('s')
            .unwrap_or(value)
            .split(':')
            .try_fold(0.0, |sum, n| Some(sum * 60.0 + n.parse::<f64>().ok()?))?
    };
    (seconds.is_finite() && seconds >= 0.0).then_some((seconds * 1000.0).round() as u64)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NativeCrdTiming {
    words: Vec<NativeCrdWord>,
    syllable_times: Vec<serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NativeCrdWord {
    hanzi: serde_json::Value,
    tc_hanzi: Option<String>,
    pinyin: serde_json::Value,
}

fn value_as_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn pinyin_syllables(pinyin: &str) -> usize {
    let trimmed = pinyin.trim();
    if trimmed.is_empty() {
        return 0;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = trimmed.parse::<usize>()
        && n > 0
    {
        return n;
    }
    trimmed.split_whitespace().count()
}

fn build_duchinese_native_audio(
    cached: &crate::CachedChapter,
    traditional: bool,
    mp3_path: &Path,
    crd_path: &Path,
) -> Option<NativeChapterAudio> {
    let raw = fs::read(crd_path).ok()?;
    let crd: NativeCrdTiming = serde_json::from_slice(&raw).ok()?;
    let times: Vec<f64> = crd
        .syllable_times
        .iter()
        .filter_map(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
        })
        .collect();
    if times.is_empty() {
        return None;
    }

    let total_syls: usize = crd
        .words
        .iter()
        .map(|w| pinyin_syllables(&value_as_str(&w.pinyin)))
        .sum();
    if total_syls == 0 {
        return None;
    }
    let n_times = times.len();
    // In DuChinese `.crd` v2 files, `syllable_times[k]` is the END timestamp of
    // syllable `k` (= start of syllable `k + 1`). Syllable 0 starts at 0 ms.
    let start_ms_at = |syl: usize| -> Option<u64> {
        if syl == 0 {
            return Some(0);
        }
        let prev = syl - 1;
        let idx = if n_times >= total_syls {
            prev.min(n_times - 1)
        } else {
            ((prev * n_times) / total_syls.max(1)).min(n_times - 1)
        };
        times
            .get(idx)
            .copied()
            .filter(|t| t.is_finite() && *t >= 0.0)
            .map(|t| (t * 1000.0).round() as u64)
    };

    // Build non-whitespace char -> start timestamp (ms) timeline from .crd words & syllable_times.
    let mut char_times: Vec<(char, Option<u64>)> = Vec::new();
    let mut syl_cursor = 0usize;
    for w in &crd.words {
        let py = value_as_str(&w.pinyin);
        let k = pinyin_syllables(&py);
        let text = if traditional {
            w.tc_hanzi
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| value_as_str(&w.hanzi))
        } else {
            value_as_str(&w.hanzi)
        };
        let non_ws: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        let m = non_ws.len();
        for (j, c) in non_ws.into_iter().enumerate() {
            let t_ms = if k == 0 {
                None
            } else {
                let offset = if k <= m {
                    j.min(k - 1)
                } else {
                    (j * k) / m.max(1)
                };
                start_ms_at(syl_cursor + offset)
            };
            char_times.push((c, t_ms));
        }
        syl_cursor = syl_cursor.saturating_add(k);
    }
    if char_times.is_empty() {
        return None;
    }

    let ranges = sentences_from_chapter(&cached.tree);
    if ranges.is_empty() {
        return None;
    }
    let mp3_str = mp3_path.to_string_lossy().into_owned();
    let mut starts_ms: Vec<u64> = Vec::with_capacity(ranges.len());
    let mut cursor = 0usize;
    let total_dur_ms = (times
        .get(total_syls.saturating_sub(1))
        .or_else(|| times.last())
        .copied()
        .unwrap_or(0.0)
        .max(0.0)
        * 1000.0)
        .round() as u64;

    for range in &ranges {
        let sent_non_ws: Vec<char> = cached.tree.chars[range.start as usize..range.end as usize]
            .iter()
            .copied()
            .filter(|c| !c.is_whitespace() && *c != '\0')
            .collect();
        let probe: Vec<char> = sent_non_ws.iter().copied().take(4).collect();
        let found = if !probe.is_empty() && cursor < char_times.len() {
            char_times[cursor..]
                .windows(probe.len())
                .position(|win| win.iter().map(|(c, _)| *c).eq(probe.iter().copied()))
                .map(|rel| cursor + rel)
        } else {
            None
        };
        let t_ms = if let Some(idx) = found {
            let end_idx = (idx + sent_non_ws.len()).min(char_times.len());
            cursor = end_idx;
            char_times[idx..end_idx]
                .iter()
                .filter_map(|(_, t)| *t)
                .next()
                .unwrap_or_else(|| starts_ms.last().copied().unwrap_or(0))
        } else {
            starts_ms.last().copied().unwrap_or(0)
        };
        starts_ms.push(t_ms);
    }

    let mut clips = Vec::with_capacity(ranges.len());
    for (idx, range) in ranges.iter().enumerate() {
        let begin_ms = starts_ms[idx];
        let end_ms = starts_ms
            .get(idx + 1)
            .copied()
            .filter(|&next| next > begin_ms)
            .or_else(|| (total_dur_ms > begin_ms).then_some(total_dur_ms));
        let utf16_start = cached.offsets.to_utf16(range.start).unwrap_or(0);
        let utf16_end = cached.offsets.to_utf16(range.end).unwrap_or(utf16_start);
        clips.push(NativeAudioClip {
            audio_path: mp3_str.clone(),
            begin_ms,
            end_ms,
            utf16_start,
            utf16_end,
            text: sentence_text(&cached.tree.chars, range),
        });
    }
    Some(NativeChapterAudio {
        label: "DuChinese audio".to_owned(),
        clips,
    })
}

#[uniffi::export]
pub fn chapter_native_narration(
    book: Arc<ReaderBook>,
    spine: u32,
    audio_dir: Option<String>,
    extract_dir: String,
) -> Option<NativeChapterAudio> {
    let epub = book.epub_ref();
    let page = epub.spine.get(spine as usize)?.clone();

    // 1. EPUB 3 SMIL Media Overlay (두루책방, Slow Chinese, and standard EPUB 3 read-alouds).
    if let Some(smil_path) = epub.overlays.get(&page).cloned()
        && let Some(smil_text) = epub.read_text(&smil_path)
        && let Some(page_html) = epub.read_text(&page)
        && let Ok(timing_doc) = roxmltree::Document::parse(&smil_text)
        && let Ok(markup_doc) =
            roxmltree::Document::parse_with_options(&page_html, core_epub::xml_opts())
    {
        let base = core_epub::dir_of(&smil_path);
        let out_dir = Path::new(&extract_dir);
        let _ = fs::create_dir_all(out_dir);

        let result = book
            .with_chapter(spine, |_, cached| -> Option<NativeChapterAudio> {
                let chars: Vec<(usize, char)> = cached
                    .tree
                    .chars
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|&(_, c)| c != '\0' && !c.is_whitespace())
                    .collect();
                let mut at = 0usize;
                let mut clips = Vec::new();
                let mut extracted_files: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();

                for par in timing_doc
                    .descendants()
                    .filter(|n| n.has_tag_name(("http://www.w3.org/ns/SMIL", "par")))
                {
                    let text_el = par.children().find(|n| n.tag_name().name() == "text")?;
                    let (html_ref, id) = text_el.attribute("src")?.split_once('#')?;
                    if core_epub::resolve(base, html_ref) != page {
                        continue;
                    }
                    let element = markup_doc
                        .descendants()
                        .find(|n| n.attribute("id") == Some(id))?;
                    let spoken: Vec<char> = element
                        .descendants()
                        .filter(|n| n.is_text())
                        .filter_map(|n| n.text())
                        .flat_map(str::chars)
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    if spoken.is_empty() {
                        continue;
                    }
                    let rel = chars[at..]
                        .windows(spoken.len())
                        .position(|win| win.iter().map(|(_, c)| *c).eq(spoken.iter().copied()))?;
                    let start_idx = at + rel;
                    at = start_idx + spoken.len();
                    let src_start = chars[start_idx].0 as u32;
                    let src_end = (chars[at - 1].0 + 1) as u32;
                    let utf16_start = cached.offsets.to_utf16(src_start).unwrap_or(0);
                    let utf16_end = cached.offsets.to_utf16(src_end).unwrap_or(utf16_start);

                    let audio_el = par.children().find(|n| n.tag_name().name() == "audio")?;
                    let audio_rel = core_epub::resolve(base, audio_el.attribute("src")?);
                    let local_path = match extracted_files.get(&audio_rel) {
                        Some(p) => p.clone(),
                        None => {
                            let bytes = epub.read(&audio_rel)?;
                            let key = xxh64(audio_rel.as_bytes(), 0);
                            let ext = Path::new(&audio_rel)
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("mp3");
                            let target = out_dir.join(format!("smil_{key:016x}.{ext}"));
                            if !target.is_file()
                                || target.metadata().map(|m| m.len()).unwrap_or(0)
                                    != bytes.len() as u64
                            {
                                fs::write(&target, &bytes).ok()?;
                            }
                            let p = target.to_string_lossy().into_owned();
                            extracted_files.insert(audio_rel, p.clone());
                            p
                        }
                    };
                    let begin_ms = audio_el
                        .attribute("clipBegin")
                        .map_or(Some(0), parse_smil_time_ms)?;
                    let end_ms = match audio_el.attribute("clipEnd") {
                        Some(end) => Some(parse_smil_time_ms(end)?),
                        None => None,
                    };
                    if end_ms.is_some_and(|e| e <= begin_ms) {
                        continue;
                    }
                    clips.push(NativeAudioClip {
                        audio_path: local_path,
                        begin_ms,
                        end_ms,
                        utf16_start,
                        utf16_end,
                        text: sentence_text(&cached.tree.chars, &(src_start..src_end)),
                    });
                }
                let label = if book.epub.slow_chinese {
                    "Slow Chinese audio"
                } else if book.epub.duru {
                    "두루책방 audio"
                } else if book.epub.duchinese {
                    "DuChinese audio"
                } else {
                    "EPUB narration"
                };
                (!clips.is_empty()).then_some(NativeChapterAudio {
                    label: label.to_owned(),
                    clips,
                })
            })
            .ok()
            .flatten();

        if result.is_some() {
            return result;
        }
    }

    // 2. DuChinese native chapter audio (`audio_dir/native/{spine}.{mp3,json}`).
    if let Some(dir_str) = audio_dir {
        let native_dir = Path::new(&dir_str).join("native");
        let mp3 = native_dir.join(format!("{spine}.mp3"));
        let crd = native_dir.join(format!("{spine}.json"));
        if mp3.is_file() && crd.is_file() {
            let traditional = book.info().traditional;
            return book
                .with_chapter(spine, |_, cached| {
                    build_duchinese_native_audio(cached, traditional, &mp3, &crd)
                })
                .ok()
                .flatten();
        }
    }

    None
}

// ---------------------------------------------------------------------------
// Pure-Rust MP3 frame scanner, sentence clip slicer & audiobook/subtitle export
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Mp3Frame {
    offset: usize,
    len: usize,
    start_ms: f64,
    duration_ms: f64,
}

fn id3v2_tag_size(bytes: &[u8]) -> usize {
    if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
        let flags = bytes[5];
        let size = (((bytes[6] & 0x7f) as usize) << 21)
            | (((bytes[7] & 0x7f) as usize) << 14)
            | (((bytes[8] & 0x7f) as usize) << 7)
            | ((bytes[9] & 0x7f) as usize);
        let footer = if (flags & 0x10) != 0 { 10 } else { 0 };
        return (10 + size + footer).min(bytes.len());
    }
    0
}

fn parse_mp3_frame_header(hdr: &[u8]) -> Option<(usize, f64)> {
    if hdr.len() < 4 || hdr[0] != 0xFF || (hdr[1] & 0xE0) != 0xE0 {
        return None;
    }
    let version_bits = (hdr[1] >> 3) & 0x03; // 0=2.5, 2=2, 3=1
    let layer_bits = (hdr[1] >> 1) & 0x03; // 1=Layer III
    if version_bits == 1 || layer_bits != 1 {
        return None;
    }
    let bitrate_idx = ((hdr[2] >> 4) & 0x0F) as usize;
    let sr_idx = ((hdr[2] >> 2) & 0x03) as usize;
    let padding = ((hdr[2] >> 1) & 0x01) as usize;
    if bitrate_idx == 0 || bitrate_idx == 15 || sr_idx == 3 {
        return None;
    }
    const BITRATES_V1_L3: [usize; 16] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ];
    const BITRATES_V2_L3: [usize; 16] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ];
    const SR_V1: [usize; 3] = [44100, 48000, 32000];
    const SR_V2: [usize; 3] = [22050, 24000, 16000];
    const SR_V25: [usize; 3] = [11025, 12000, 8000];

    let (bitrate_kbps, sample_rate, samples_per_frame, coeff) = match version_bits {
        3 => (
            BITRATES_V1_L3[bitrate_idx],
            SR_V1[sr_idx],
            1152usize,
            144usize,
        ),
        2 => (
            BITRATES_V2_L3[bitrate_idx],
            SR_V2[sr_idx],
            576usize,
            72usize,
        ),
        0 => (
            BITRATES_V2_L3[bitrate_idx],
            SR_V25[sr_idx],
            576usize,
            72usize,
        ),
        _ => return None,
    };
    if bitrate_kbps == 0 || sample_rate == 0 {
        return None;
    }
    let frame_len = (coeff * bitrate_kbps * 1000) / sample_rate + padding;
    if frame_len < 4 {
        return None;
    }
    let duration_ms = (samples_per_frame as f64 * 1000.0) / sample_rate as f64;
    Some((frame_len, duration_ms))
}

fn scan_mp3_frames(bytes: &[u8]) -> Vec<Mp3Frame> {
    let end = if bytes.len() >= 128 && &bytes[bytes.len() - 128..bytes.len() - 125] == b"TAG" {
        bytes.len() - 128
    } else {
        bytes.len()
    };
    let mut pos = id3v2_tag_size(bytes);
    let mut frames = Vec::new();
    let mut cur_ms = 0.0f64;
    while pos + 4 <= end {
        if let Some((len, dur_ms)) = parse_mp3_frame_header(&bytes[pos..])
            && pos + len <= end
        {
            // Skip leading Xing/Info metadata frame if present (first frame only).
            let is_xing = frames.is_empty()
                && len >= 40
                && (bytes[pos..pos + len]
                    .windows(4)
                    .any(|w| w == b"Xing" || w == b"Info"));
            if !is_xing {
                frames.push(Mp3Frame {
                    offset: pos,
                    len,
                    start_ms: cur_ms,
                    duration_ms: dur_ms,
                });
                cur_ms += dur_ms;
            }
            pos += len;
        } else {
            pos += 1;
        }
    }
    frames
}

/// Extract an exact `[start_ms, end_ms]` MP3 frame slice (e.g. for Anki `{sentence-audio}`
/// from DuChinese / Slow Chinese / 두루책방 native chapter narration).
#[uniffi::export]
pub fn extract_mp3_clip(
    src_path: String,
    start_ms: u64,
    end_ms: u64,
    dest_path: String,
) -> Result<bool, ReaderError> {
    if end_ms <= start_ms {
        return Ok(false);
    }
    let bytes = fs::read(&src_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not read source MP3: {e}"),
    })?;
    let frames = scan_mp3_frames(&bytes);
    if frames.is_empty() {
        return Ok(false);
    }
    let start_f = start_ms as f64;
    let end_f = end_ms as f64;
    let mut out = Vec::new();
    for f in &frames {
        let f_end = f.start_ms + f.duration_ms;
        if f_end > start_f && f.start_ms < end_f {
            out.extend_from_slice(&bytes[f.offset..f.offset + f.len]);
        }
    }
    if out.is_empty() {
        return Ok(false);
    }
    if let Some(parent) = Path::new(&dest_path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&dest_path, &out).map_err(|e| ReaderError::Open {
        detail: format!("Could not write MP3 clip: {e}"),
    })?;
    Ok(true)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudiobookExportResult {
    pub chapters: u32,
    pub cues: u32,
    pub duration_ms: u64,
    pub bytes: u64,
}

fn id3_text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    // ID3v2.3 UTF-16 with BOM (encoding = 1) for full CJK/Korean support.
    let mut payload = Vec::with_capacity(3 + text.len() * 2);
    payload.push(0x01);
    payload.extend_from_slice(&[0xFF, 0xFE]);
    for u in text.encode_utf16() {
        payload.extend_from_slice(&u.to_le_bytes());
    }
    id3_wrap_frame(id, &payload)
}

fn id3_wrap_frame(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0u8, 0u8]);
    out.extend_from_slice(payload);
    out
}

fn build_id3v23_header(
    title: &str,
    cover: Option<&[u8]>,
    chapters: &[(String, u64, u64)],
) -> Vec<u8> {
    let mut body = Vec::new();
    if !title.is_empty() {
        body.extend_from_slice(&id3_text_frame(b"TIT2", title));
    }
    if let Some(img) = cover
        && !img.is_empty()
    {
        let mime = if img.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        let mut apic = Vec::with_capacity(mime.len() + 4 + img.len());
        apic.push(0x00); // ISO-8859-1 description
        apic.extend_from_slice(mime.as_bytes());
        apic.push(0x00);
        apic.push(0x03); // Front cover
        apic.push(0x00); // Empty description
        apic.extend_from_slice(img);
        body.extend_from_slice(&id3_wrap_frame(b"APIC", &apic));
    }
    if !chapters.is_empty() {
        // CTOC frame
        let mut ctoc = Vec::new();
        ctoc.extend_from_slice(b"toc\0");
        ctoc.push(0x03); // top-level & ordered
        let count = chapters.len().min(255) as u8;
        ctoc.push(count);
        for i in 0..count {
            ctoc.extend_from_slice(format!("ch{i}").as_bytes());
            ctoc.push(0x00);
        }
        body.extend_from_slice(&id3_wrap_frame(b"CTOC", &ctoc));
        // CHAP frames
        for (i, (ch_title, start_ms, end_ms)) in chapters.iter().take(255).enumerate() {
            let mut chap = Vec::new();
            chap.extend_from_slice(format!("ch{i}").as_bytes());
            chap.push(0x00);
            chap.extend_from_slice(&((*start_ms).min(u32::MAX as u64) as u32).to_be_bytes());
            chap.extend_from_slice(&((*end_ms).min(u32::MAX as u64) as u32).to_be_bytes());
            chap.extend_from_slice(&u32::MAX.to_be_bytes());
            chap.extend_from_slice(&u32::MAX.to_be_bytes());
            chap.extend_from_slice(&id3_text_frame(b"TIT2", ch_title));
            body.extend_from_slice(&id3_wrap_frame(b"CHAP", &chap));
        }
    }
    let size = body.len();
    let syncsafe = [
        ((size >> 21) & 0x7F) as u8,
        ((size >> 14) & 0x7F) as u8,
        ((size >> 7) & 0x7F) as u8,
        (size & 0x7F) as u8,
    ];
    let mut header = Vec::with_capacity(10 + size);
    header.extend_from_slice(b"ID3");
    header.extend_from_slice(&[3, 0, 0]); // ID3v2.3.0
    header.extend_from_slice(&syncsafe);
    header.extend_from_slice(&body);
    header
}

fn format_srt_time(ms: u64, comma: bool) -> String {
    let hours = ms / 3_600_000;
    let mins = (ms % 3_600_000) / 60_000;
    let secs = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    let sep = if comma { ',' } else { '.' };
    format!("{hours:02}:{mins:02}:{secs:02}{sep}{millis:03}")
}

/// Export cached MP3 or native chapter narration as a chaptered MP3 audiobook (ID3v2.3 `CHAP`/`CTOC`
/// + embedded cover art) and/or synchronized `.srt` / `.vtt` subtitle tracks.
#[uniffi::export]
pub fn export_audiobook_mp3(
    book: Arc<ReaderBook>,
    title: String,
    audio_dir: String,
    preferred_profile_id: Option<String>,
    dest_mp3_path: Option<String>,
    dest_srt_path: Option<String>,
    dest_vtt_path: Option<String>,
) -> Result<AudiobookExportResult, ReaderError> {
    let dir = Path::new(&audio_dir);
    let chapter_count = book.info().chapter_count;
    let toc = book.info().contents;
    let chapter_title = |spine: u32| -> String {
        toc.iter()
            .find(|c| c.spine == spine)
            .map(|c| c.label.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Chapter {}", spine + 1))
    };

    let temp_extract = std::env::temp_dir().join(format!(
        "yedu-audiobook-smil-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let mut audio_frames: Vec<u8> = Vec::new();
    let mut chapters_meta: Vec<(String, u64, u64)> = Vec::new();
    let mut cues: Vec<(u64, u64, String)> = Vec::new();
    let mut cur_ms: f64 = 0.0;

    for spine in 0..chapter_count {
        let ch_start = cur_ms.round() as u64;
        let mut ch_added = false;

        // 1. Prefer native chapter narration (EPUB SMIL or DuChinese MP3) when available.
        if let Some(native) = chapter_native_narration(
            book.clone(),
            spine,
            Some(audio_dir.clone()),
            temp_extract.to_string_lossy().into_owned(),
        ) && let Some(first_clip) = native.clips.first()
            && first_clip.audio_path.to_lowercase().ends_with(".mp3")
            && let Ok(bytes) = fs::read(&first_clip.audio_path)
        {
            let frames = scan_mp3_frames(&bytes);
            if !frames.is_empty() {
                let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                if dest_mp3_path.is_some() {
                    for f in &frames {
                        audio_frames.extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                    }
                }
                for clip in &native.clips {
                    let text = clip.text.trim();
                    let end = clip.end_ms.unwrap_or(dur_ms.round() as u64);
                    if !text.is_empty() && end > clip.begin_ms {
                        cues.push((ch_start + clip.begin_ms, ch_start + end, text.to_owned()));
                    }
                }
                cur_ms += dur_ms;
                ch_added = true;
            }
        }

        // 2. Otherwise stitch cached per-sentence MP3 clips for this chapter.
        if !ch_added
            && let Ok(sentences) = chapter_spoken_sentences(
                book.clone(),
                spine,
                Some(audio_dir.clone()),
                preferred_profile_id.clone(),
            )
        {
            for sent in sentences {
                let Some(path) = sent.clip_path else {
                    continue;
                };
                if !path.to_lowercase().ends_with(".mp3") {
                    continue;
                }
                let Ok(bytes) = fs::read(&path) else {
                    continue;
                };
                let frames = scan_mp3_frames(&bytes);
                if frames.is_empty() {
                    continue;
                }
                let clip_start = cur_ms.round() as u64;
                let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                if dest_mp3_path.is_some() {
                    for f in &frames {
                        audio_frames.extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                    }
                }
                cur_ms += dur_ms;
                let clip_end = cur_ms.round() as u64;
                let text = sent.text.trim();
                if !text.is_empty() && clip_end > clip_start {
                    cues.push((clip_start, clip_end, text.to_owned()));
                }
                ch_added = true;
            }
        }

        if ch_added {
            let ch_end = cur_ms.round() as u64;
            if ch_end > ch_start {
                chapters_meta.push((chapter_title(spine), ch_start, ch_end));
            }
        }
    }
    let _ = fs::remove_dir_all(&temp_extract);
    let _ = dir;

    if chapters_meta.is_empty() {
        return Err(ReaderError::Open {
            detail: "No cached MP3 or native chapter audio found to export.".to_owned(),
        });
    }

    let mut written_bytes = 0u64;
    if let Some(mp3_path) = dest_mp3_path {
        if let Some(parent) = Path::new(&mp3_path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        let cover = book.cover();
        let header = build_id3v23_header(&title, cover.as_deref(), &chapters_meta);
        let file = File::create(&mp3_path).map_err(|e| ReaderError::Open {
            detail: format!("Could not create audiobook MP3: {e}"),
        })?;
        let mut writer = BufWriter::new(file);
        writer.write_all(&header).map_err(|e| ReaderError::Open {
            detail: format!("Could not write ID3 header: {e}"),
        })?;
        writer
            .write_all(&audio_frames)
            .map_err(|e| ReaderError::Open {
                detail: format!("Could not write MP3 audio frames: {e}"),
            })?;
        writer.flush().map_err(|e| ReaderError::Open {
            detail: format!("Could not flush audiobook MP3: {e}"),
        })?;
        written_bytes = (header.len() + audio_frames.len()) as u64;
    }

    if let Some(srt_path) = dest_srt_path {
        let mut srt = String::new();
        for (i, (start, end, text)) in cues.iter().enumerate() {
            srt.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                i + 1,
                format_srt_time(*start, true),
                format_srt_time(*end, true),
                text
            ));
        }
        fs::write(&srt_path, srt.as_bytes()).map_err(|e| ReaderError::Open {
            detail: format!("Could not write .srt subtitles: {e}"),
        })?;
        if written_bytes == 0 {
            written_bytes = srt.len() as u64;
        }
    }

    if let Some(vtt_path) = dest_vtt_path {
        let mut vtt = String::from("WEBVTT\n\n");
        for (start, end, text) in &cues {
            vtt.push_str(&format!(
                "{} --> {}\n{}\n\n",
                format_srt_time(*start, false),
                format_srt_time(*end, false),
                text
            ));
        }
        fs::write(&vtt_path, vtt.as_bytes()).map_err(|e| ReaderError::Open {
            detail: format!("Could not write .vtt subtitles: {e}"),
        })?;
        if written_bytes == 0 {
            written_bytes = vtt.len() as u64;
        }
    }

    Ok(AudiobookExportResult {
        chapters: chapters_meta.len() as u32,
        cues: cues.len() as u32,
        duration_ms: cur_ms.round() as u64,
        bytes: written_bytes,
    })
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

    #[test]
    fn native_narration_smil_and_duchinese_round_trip() {
        let dir =
            std::env::temp_dir().join(format!("yedu-native-audio-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Explicit EPUB 3 with SMIL Media Overlay (matches 두루책방 & Slow Chinese structure).
        let smil_epub = dir.join("smil_book.epub");
        {
            let file = File::create(&smil_epub).unwrap();
            let mut zip = ZipWriter::new(file);
            let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            let deflated =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file("mimetype", stored).unwrap();
            zip.write_all(b"application/epub+zip").unwrap();
            zip.start_file("META-INF/container.xml", deflated).unwrap();
            zip.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
            )
            .unwrap();
            zip.start_file("OEBPS/content.opf", deflated).unwrap();
            zip.write_all(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">smil-test</dc:identifier>
    <dc:title>SMIL 测试</dc:title>
    <dc:language>zh</dc:language>
  </metadata>
  <manifest>
    <item id="c1" href="chapter1.xhtml" media-type="application/xhtml+xml" media-overlay="c1_smil"/>
    <item id="c1_smil" href="chapter1.smil" media-type="application/smil+xml"/>
    <item id="a1" href="audio/ch1.mp3" media-type="audio/mpeg"/>
  </manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/chapter1.xhtml", deflated).unwrap();
            zip.write_all(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>一</title></head><body>
<p><span id="s1">江面起雾了。</span><span id="s2">渡口亮着灯。</span></p>
</body></html>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/chapter1.smil", deflated).unwrap();
            zip.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<smil xmlns="http://www.w3.org/ns/SMIL" version="3.0"><body><seq>
  <par><text src="chapter1.xhtml#s1"/><audio src="audio/ch1.mp3" clipBegin="0:00:01.250" clipEnd="0:00:04.500"/></par>
  <par><text src="chapter1.xhtml#s2"/><audio src="audio/ch1.mp3" clipBegin="4.5s" clipEnd="8200ms"/></par>
</seq></body></smil>"#,
            )
            .unwrap();
            zip.start_file("OEBPS/audio/ch1.mp3", stored).unwrap();
            zip.write_all(b"FAKE_SMIL_MP3_DATA").unwrap();
            zip.finish().unwrap();
        }
        let smil_book = ReaderBook::open(
            smil_epub.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let smil_extract = dir.join("smil_extract");
        let smil_native = chapter_native_narration(
            smil_book,
            0,
            None,
            smil_extract.to_string_lossy().into_owned(),
        )
        .expect("SMIL narration should resolve");
        assert_eq!(smil_native.label, "EPUB narration");
        assert_eq!(smil_native.clips.len(), 2);
        assert_eq!(smil_native.clips[0].begin_ms, 1250);
        assert_eq!(smil_native.clips[0].end_ms, Some(4500));
        assert_eq!(smil_native.clips[0].text, "江面起雾了。");
        assert_eq!(smil_native.clips[1].begin_ms, 4500);
        assert_eq!(smil_native.clips[1].end_ms, Some(8200));
        assert_eq!(smil_native.clips[1].text, "渡口亮着灯。");
        assert!(Path::new(&smil_native.clips[0].audio_path).is_file());

        // 2. DuChinese EPUB + native/{spine}.{mp3,json} timing alignment (Simplified).
        // `syllable_times[k]` is the END time of syllable k (= start of syllable k + 1).
        let crd = r#"{
            "version": "2",
            "words": [
                {"hanzi": "渡口", "tc_hanzi": "渡口", "pinyin": "du4 kou3"},
                {"hanzi": "起雾", "tc_hanzi": "起霧", "pinyin": "qi3 wu4"},
                {"hanzi": "了。", "tc_hanzi": "了。", "pinyin": "le5"},
                {"hanzi": "小船", "tc_hanzi": "小船", "pinyin": "xiao3 chuan2"},
                {"hanzi": "回来", "tc_hanzi": "回來", "pinyin": "hui2 lai2"},
                {"hanzi": "了。", "tc_hanzi": "了。", "pinyin": "le5"}
            ],
            "syllable_times": [0.4, 0.8, 1.2, 1.6, 2.5, 2.9, 3.3, 3.7, 4.1, 4.6],
            "sentence_indices": [3],
            "sentence_translations": ["Fog rose at the ferry.", "The boat came back."]
        }"#
        .as_bytes();
        let du_epub = dir.join("du.epub");
        crate::catalogues::build_duchinese_epub(
            77,
            "雾渡".into(),
            "Ferry".into(),
            "https://duchinese.net/lessons/courses/77".into(),
            false,
            false,
            "2026-12-07".into(),
            None,
            vec![crate::catalogues::DuChineseChapterInput {
                lesson_id: "7701".into(),
                label: "第一章".into(),
                crd_json: crd.to_vec(),
            }],
            du_epub.to_string_lossy().into_owned(),
        )
        .unwrap();
        let du_audio_dir = dir.join("du_audio");
        fs::create_dir_all(du_audio_dir.join("native")).unwrap();
        fs::write(du_audio_dir.join("native").join("0.mp3"), b"FAKE_DU_MP3").unwrap();
        fs::write(du_audio_dir.join("native").join("0.json"), crd).unwrap();

        let du_book = ReaderBook::open(
            du_epub.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let du_native = chapter_native_narration(
            du_book,
            0,
            Some(du_audio_dir.to_string_lossy().into_owned()),
            smil_extract.to_string_lossy().into_owned(),
        )
        .expect("DuChinese native narration should resolve");
        assert_eq!(du_native.label, "DuChinese audio");
        assert!(du_native.clips.len() >= 2);
        let first_spoken = du_native
            .clips
            .iter()
            .find(|c| c.text.contains("渡口起雾"))
            .unwrap();
        let second_spoken = du_native
            .clips
            .iter()
            .find(|c| c.text.contains("小船回来"))
            .unwrap();
        assert_eq!(first_spoken.begin_ms, 0);
        assert_eq!(second_spoken.begin_ms, 2500);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn spoken_sentences_filter_target_language_and_spoilers() {
        let dir =
            std::env::temp_dir().join(format!("yedu-spoken-filter-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Chinese book with mixed English translation/notes, pure numbers, and Chinese dialogue.
        let zh_txt = dir.join("zh.txt");
        fs::write(
            &zh_txt,
            "Chapter 1\n爸爸笑了，说：“一块钱。”\nWhen I was small, my dad opened a restaurant.\n12345\n小船驶进雾里。\n",
        )
        .unwrap();
        let zh_book = ReaderBook::open(
            zh_txt.to_string_lossy().into_owned(),
            TextEncoding::Utf8,
            TextLanguage::Chinese,
        )
        .unwrap();
        let zh_sents = chapter_spoken_sentences(zh_book, 0, None, None).unwrap();
        let zh_texts: Vec<&str> = zh_sents.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(zh_texts, vec!["爸爸笑了，说：“一块钱。”", "小船驶进雾里。"]);

        // Korean book with English note and Korean sentence.
        let ko_txt = dir.join("ko.txt");
        fs::write(
            &ko_txt,
            "Author Note: translated edition.\n등대 불빛이 새벽 바다를 비추었다.\n",
        )
        .unwrap();
        let ko_book = ReaderBook::open(
            ko_txt.to_string_lossy().into_owned(),
            TextEncoding::Utf8,
            TextLanguage::Korean,
        )
        .unwrap();
        let ko_sents = chapter_spoken_sentences(ko_book, 0, None, None).unwrap();
        let ko_texts: Vec<&str> = ko_sents.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(ko_texts, vec!["등대 불빛이 새벽 바다를 비추었다."]);

        let _ = fs::remove_dir_all(&dir);
    }

    fn make_test_mp3(frame_count: usize) -> Vec<u8> {
        // MPEG-1 Layer III, 128 kbps, 44100 Hz, mono, no padding -> 417 bytes/frame (~26.122 ms/frame).
        let mut out = Vec::with_capacity(frame_count * 417);
        for _ in 0..frame_count {
            let mut frame = vec![0u8; 417];
            frame[0] = 0xFF;
            frame[1] = 0xFB; // MPEG1, Layer III, no CRC
            frame[2] = 0x90; // 128 kbps (idx 9), 44100 Hz (idx 0), padding 0
            frame[3] = 0xC0; // Mono
            out.extend_from_slice(&frame);
        }
        out
    }

    #[test]
    fn mp3_clip_extraction_and_audiobook_export_with_subtitles() {
        let dir = std::env::temp_dir().join(format!("yedu-audiobook-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Test exact MP3 frame slicing (40 frames ~ 1045 ms -> slice 250..750 ms).
        let full_mp3 = dir.join("chapter.mp3");
        fs::write(&full_mp3, make_test_mp3(40)).unwrap();
        let sliced = dir.join("clip.mp3");
        let ok = extract_mp3_clip(
            full_mp3.to_string_lossy().into_owned(),
            250,
            750,
            sliced.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert!(ok);
        let sliced_frames = scan_mp3_frames(&fs::read(&sliced).unwrap());
        assert!(sliced_frames.len() >= 18 && sliced_frames.len() <= 22);

        // 2. Test chaptered MP3 audiobook + SRT + VTT export from cached sentence clips.
        let txt_path = dir.join("novel.txt");
        fs::write(&txt_path, "第一章 渡口\n江面起雾了。小船靠岸。\n").unwrap();
        let book = ReaderBook::open(
            txt_path.to_string_lossy().into_owned(),
            TextEncoding::Utf8,
            TextLanguage::Chinese,
        )
        .unwrap();
        let audio_dir = dir.join("audio");
        record_azure_profile(
            audio_dir.to_string_lossy().into_owned(),
            "zh-CN-XiaoxiaoNeural".into(),
            0,
            true,
        )
        .unwrap();
        let sents = chapter_spoken_sentences(book.clone(), 0, None, None).unwrap();
        assert_eq!(sents.len(), 3);
        for s in &sents {
            let name = azure_clip_filename("zh-CN-XiaoxiaoNeural".into(), 0, s.text.clone());
            fs::write(audio_dir.join(name), make_test_mp3(20)).unwrap();
        }

        let mp3_out = dir.join("novel.mp3");
        let srt_out = dir.join("novel.srt");
        let vtt_out = dir.join("novel.vtt");
        let res = export_audiobook_mp3(
            book,
            "渡口物语".into(),
            audio_dir.to_string_lossy().into_owned(),
            None,
            Some(mp3_out.to_string_lossy().into_owned()),
            Some(srt_out.to_string_lossy().into_owned()),
            Some(vtt_out.to_string_lossy().into_owned()),
        )
        .unwrap();
        assert_eq!(res.chapters, 1);
        assert_eq!(res.cues, 3);
        assert!(res.duration_ms >= 1400);
        let mp3_bytes = fs::read(&mp3_out).unwrap();
        assert!(mp3_bytes.starts_with(b"ID3"));
        assert!(mp3_bytes.windows(4).any(|w| w == b"CHAP"));
        assert!(mp3_bytes.windows(4).any(|w| w == b"CTOC"));
        assert_eq!(scan_mp3_frames(&mp3_bytes).len(), 60);
        let srt = fs::read_to_string(&srt_out).unwrap();
        assert!(srt.contains("1\n00:00:00,000 --> "));
        assert!(srt.contains("江面起雾了。"));
        let vtt = fs::read_to_string(&vtt_out).unwrap();
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("小船靠岸。"));

        let _ = fs::remove_dir_all(&dir);
    }
}

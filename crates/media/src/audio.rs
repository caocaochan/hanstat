//! Platform-independent audio, TTS profile/keying, pure Azure SSML/voice helpers,
//! streaming `.hbook` package inspect/import/export, native narration (EPUB 3 SMIL
//! + DuChinese `.crd`), Anki sentence audio matching, and pure-Rust MP3 frame
//!   scanning / lossless clip slicing / chaptered MP3 + SRT/VTT audiobook export.

use crate::catalogues::duchinese::{self, Crd};
use crate::models::sha256_file;
use hanstat_reading_core::chars::is_han;
use hanstat_reading_core::epub::{self, Epub};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::tree::{self, Chapter, SheetCache};
use hanstat_reading_core::tts_split;
use hanstat_reading_core::xxh64::xxh64;
use hanstat_sync::lan;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// 24 kHz mono MP3 at 48 kbit/s: about 6 KB a second, so a whole book's
/// audio stays in the hundreds of megabytes.
pub const AZURE_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";
/// Opus format tag mixed into local Qwen3-TTS clip keys.
pub const OPUS_FORMAT: &str = "ogg-opus-24khz-mono-32kbps-vbr";
/// Qwen3-TTS CustomVoice model id mixed into clip keys.
pub const QWEN_TTS_MODEL_ID: &str = "qwen3-tts-1.7b-customvoice-q8_0";
/// Sentence-cut algorithm revision mixed into local Qwen3-TTS clip keys.
pub const QWEN_TTS_CUTS: u32 = 2;

pub const HBOOK_MANIFEST: &str = "manifest.json";
pub const PREFERRED_VOICE_FILE: &str = "imported-voice.json";
const MAX_HBOOK_METADATA: u64 = 10 << 20;

/// Curated common Azure Speech regions for quick selection.
pub const AZURE_REGIONS: &[&str] = &[
    "eastus",
    "westus2",
    "eastasia",
    "southeastasia",
    "japaneast",
    "koreacentral",
    "westeurope",
    "uksouth",
];

// ---------------------------------------------------------------------------
// Local Qwen3-TTS settings & Speech clip keying
// ---------------------------------------------------------------------------

/// How the local voice reads. Everything but `parallel` is part of a
/// clip's cache key: changing it makes new audio, old audio stays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalSettings {
    /// Speech language, set from the book when creating a speech profile.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub korean: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub japanese: bool,
    /// Explicit language for European books (EN/DE/FR); `None` uses `korean`/`japanese`/Chinese.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    pub speaker: String,
    /// A kept sample's WAV hash. Base reads it in place of a named speaker.
    pub designed: Option<String>,
    /// Free-text style instruction (any language), e.g. "用温柔平稳的语气朗读".
    pub instruct: String,
    /// Sampling of the main model (the first codebook: what is said and how).
    pub temperature: f32,
    pub top_k: u32,
    pub top_p: f32,
    pub repetition_penalty: f32,
    /// Sampling of the code predictor (the other 15 codebooks: timbre detail).
    pub sub_temperature: f32,
    pub sub_top_k: u32,
    pub sub_top_p: f32,
    /// Mixed into every chunk's seed: another value, another take.
    pub seed: u32,
    /// Characters per request (whole paragraphs up to this).
    pub chunk_chars: usize,
    /// Requests the GPU works on at once (memory: about 0.9 GB each).
    pub parallel: usize,
}

impl Default for LocalSettings {
    fn default() -> Self {
        Self {
            korean: false,
            japanese: false,
            lang: None,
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
            seed: 0,
            chunk_chars: 200,
            parallel: 4,
        }
    }
}

impl LocalSettings {
    /// Language string passed to Qwen3-TTS `tts-server`.
    pub fn qwen_language(&self) -> &'static str {
        match self.lang {
            Some(Lang::En) => "english",
            Some(Lang::De) => "german",
            Some(Lang::Fr) => "french",
            Some(Lang::Es) => "spanish",
            Some(Lang::Id) => "indonesian",
            Some(Lang::Ja) => "japanese",
            Some(Lang::Ko) => "korean",
            Some(Lang::Zh) => "chinese",
            None if self.japanese => "japanese",
            None if self.korean => "korean",
            None => "chinese",
        }
    }

    /// The cache-key part: what the audio depends on.
    pub fn key_text(&self) -> String {
        let voice = match &self.designed {
            Some(id) => format!("qwen3-tts-1.7b-base-q8_0|{OPUS_FORMAT}|cuts-{QWEN_TTS_CUTS}|{id}"),
            None => format!(
                "{QWEN_TTS_MODEL_ID}|{OPUS_FORMAT}|cuts-{QWEN_TTS_CUTS}|{}|{}",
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
        let qwen_lang = self.qwen_language();
        if qwen_lang != "chinese" {
            key.push('|');
            key.push_str(qwen_lang);
        }
        key
    }
}

/// Canonical TTS voice profile serialized in `profiles/<id>.json`,
/// `imported-voice.json`, and `.hbook` `manifest.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speech {
    pub voice: String,
    pub rate: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalSettings>,
}

impl Speech {
    pub fn azure(voice: impl Into<String>, rate: i32) -> Self {
        Self {
            voice: voice.into(),
            rate,
            local: None,
        }
    }

    pub fn local(local: LocalSettings) -> Self {
        Self {
            voice: String::new(),
            rate: 0,
            local: Some(local),
        }
    }

    /// Canonical desktop/Android `xxh64` clip key.
    pub fn key(&self, text: &str) -> u64 {
        let s = match &self.local {
            Some(l) => format!("{}\u{1}{text}", l.key_text()),
            None => format!(
                "{}\u{1}{}\u{1}{AZURE_FORMAT}\u{1}{text}",
                self.voice, self.rate
            ),
        };
        xxh64(s.as_bytes(), 0)
    }

    /// Legacy desktop `|`-delimited `xxh64` clip key for transparent cache migration.
    pub fn legacy_key(&self, text: &str) -> u64 {
        match &self.local {
            Some(l) => xxh64(format!("{}|{text}", l.key_text()).as_bytes(), 0),
            None => {
                let input = if self.rate == 0 {
                    format!("{}|{text}", self.voice)
                } else {
                    format!("{}|{}|{text}", self.voice, self.rate)
                };
                xxh64(input.as_bytes(), 0)
            }
        }
    }

    pub fn ext(&self) -> &'static str {
        if self.local.is_some() { "opus" } else { "mp3" }
    }

    pub fn clip_filename(&self, text: &str) -> String {
        format!("{:016x}.{}", self.key(text), self.ext())
    }

    pub fn profile_id(&self) -> String {
        format!("{:016x}", self.key(""))
    }

    pub fn label(&self) -> String {
        if let Some(l) = &self.local {
            if let Some(id) = &l.designed {
                let short: String = id.chars().take(8).collect();
                format!("Local voice ({short})")
            } else {
                let speaker = l.speaker.trim();
                let titled = if let Some(first) = speaker.chars().next() {
                    format!("{}{}", first.to_uppercase(), &speaker[first.len_utf8()..])
                } else {
                    "Local".to_owned()
                };
                format!("Local · {titled}")
            }
        } else {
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

/// Canonical Azure clip hash matching [`Speech::key`].
pub fn azure_clip_hash(voice: &str, rate: i32, text: &str) -> u64 {
    let s = format!("{voice}\u{1}{rate}\u{1}{AZURE_FORMAT}\u{1}{text}");
    xxh64(s.as_bytes(), 0)
}

/// Canonical Local Qwen3-TTS clip hash matching [`Speech::key`].
pub fn local_clip_hash(key_prefix: &str, text: &str) -> u64 {
    let s = format!("{key_prefix}\u{1}{text}");
    xxh64(s.as_bytes(), 0)
}

/// Legacy desktop Azure `|`-delimited clip hash.
pub fn legacy_azure_clip_hash(voice: &str, rate: i32, text: &str) -> u64 {
    let input = if rate == 0 {
        format!("{voice}|{text}")
    } else {
        format!("{voice}|{rate}|{text}")
    };
    xxh64(input.as_bytes(), 0)
}

/// Legacy desktop Local `|`-delimited clip hash.
pub fn legacy_local_clip_hash(key_prefix: &str, text: &str) -> u64 {
    xxh64(format!("{key_prefix}|{text}").as_bytes(), 0)
}

// ---------------------------------------------------------------------------
// Profile & file helpers
// ---------------------------------------------------------------------------

pub fn hex_str(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn valid_book_filename(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && (ext.eq_ignore_ascii_case("epub") || ext.eq_ignore_ascii_case("txt"))
}

pub fn is_clip_filename(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(key, ext)| hex_str(key, 16) && matches!(ext, "mp3" | "opus"))
}

pub fn parse_native_entry(name: &str) -> Option<(usize, &str)> {
    let (index, ext) = name.strip_prefix("native/")?.split_once('.')?;
    let spine: usize = index.parse().ok()?;
    (index == spine.to_string() && matches!(ext, "json" | "mp3")).then_some((spine, ext))
}

/// The read-aloud audio of a book whose file was replaced goes to the new one's
/// folder. Clips are named by voice and sentence, so they fit any sentence that
/// stayed. A recorded chapter goes to the `chapter` that has its text now; one
/// without is deleted.
pub fn move_book_audio(
    from: &Path,
    to: &Path,
    chapter: impl Fn(usize) -> Option<usize>,
) -> io::Result<()> {
    if !from.is_dir() || from == to {
        return Ok(());
    }
    let files = |dir: &Path| -> Vec<PathBuf> {
        let all = fs::read_dir(dir).into_iter().flatten().flatten();
        all.map(|e| e.path()).filter(|p| p.is_file()).collect()
    };
    for sub in ["", "profiles", "native"] {
        for file in files(&from.join(sub)) {
            let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let name = match parse_native_entry(&format!("native/{name}")) {
                Some((spine, ext)) if sub == "native" => match chapter(spine) {
                    Some(now) => format!("{now}.{ext}"),
                    None => continue,
                },
                _ => name.to_owned(),
            };
            let target = to.join(sub).join(name);
            if !target.exists() {
                fs::create_dir_all(to.join(sub))?;
                fs::rename(&file, &target)?
            }
        }
    }
    fs::remove_dir_all(from)
}

pub fn load_profiles(audio_dir: &Path) -> (Vec<Speech>, Option<Speech>) {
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
    let preferred = fs::read(audio_dir.join(PREFERRED_VOICE_FILE))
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

pub fn save_speech_profile(
    audio_dir: &Path,
    speech: &Speech,
    set_preferred_if_missing: bool,
    force_preferred: bool,
) -> Result<(), String> {
    let profiles_dir = audio_dir.join("profiles");
    fs::create_dir_all(&profiles_dir)
        .map_err(|e| format!("Could not create audio profiles directory: {e}"))?;
    let json =
        serde_json::to_vec(speech).map_err(|e| format!("Could not encode audio profile: {e}"))?;
    let pfile = profiles_dir.join(format!("{}.json", speech.profile_id()));
    if !pfile.is_file() {
        fs::write(&pfile, &json).map_err(|e| format!("Could not write audio profile: {e}"))?;
    }
    let pref = audio_dir.join(PREFERRED_VOICE_FILE);
    if force_preferred || (set_preferred_if_missing && !pref.is_file()) {
        fs::write(&pref, &json).map_err(|e| format!("Could not write preferred voice: {e}"))?;
    }
    Ok(())
}

pub fn resolve_active_profile(
    audio_dir: &Path,
    preferred_profile_id: Option<&str>,
) -> Option<Speech> {
    let (profiles, preferred) = load_profiles(audio_dir);
    if let Some(req) = preferred_profile_id
        && let Some(found) = profiles.iter().find(|p| p.profile_id() == req)
    {
        return Some(found.clone());
    }
    preferred.or_else(|| profiles.into_iter().next())
}

/// Collect all syncable audio files inside a book's TTS cache directory
/// (`<hash>.{mp3,opus}`, `imported-voice.json`, `native/{spine}.{mp3,json}`, `profiles/<16hex>.json`).
pub fn collect_book_audio_dir_files(audio_dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    if let Ok(rd) = fs::read_dir(audio_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                if lan::is_valid_audio_rel_path(&name) && p.metadata().is_ok_and(|m| m.len() > 0) {
                    out.insert(name, p);
                }
            }
        }
    }
    for sub in ["native", "profiles"] {
        let sub_dir = audio_dir.join(sub);
        if let Ok(rd) = fs::read_dir(&sub_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    let rel = format!("{sub}/{}", e.file_name().to_string_lossy());
                    if lan::is_valid_audio_rel_path(&rel) && p.metadata().is_ok_and(|m| m.len() > 0)
                    {
                        out.insert(rel, p);
                    }
                }
            }
        }
    }
    out
}

/// Sentences in a chapter that should be spoken aloud (excluding spoilers and
/// sentences without counted target-language characters).
pub fn sentences_from_chapter(ch: &Chapter) -> Vec<Range<u32>> {
    let mut out = tts_split::split_sentences_chars_for_lang(&ch.chars, ch.lang);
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

pub fn sentence_text(chars: &[char], range: &Range<u32>) -> String {
    chars[range.start as usize..range.end as usize]
        .iter()
        .collect()
}

// ---------------------------------------------------------------------------
// Where in a sentence the voice is (turning the page within a sentence)
// ---------------------------------------------------------------------------

/// Quieter than this is silence (about -46 dBFS).
pub const VOICE_SILENCE: f32 = 0.005;

/// The samples from the first to the last one louder than silence (all of
/// them if none is).
pub fn voiced_range(samples: &[f32]) -> Range<usize> {
    let loud = |s: &f32| s.abs() > VOICE_SILENCE;
    match (
        samples.iter().position(loud),
        samples.iter().rposition(loud),
    ) {
        (Some(a), Some(z)) => a..z + 1,
        _ => 0..samples.len(),
    }
}

/// How far through its voice (0 to 1) a clip is at `pos`.
pub fn voice_fraction(pos: usize, voiced: &Range<usize>) -> f32 {
    if voiced.is_empty() {
        return 0.0;
    }
    (pos.saturating_sub(voiced.start) as f32 / voiced.len() as f32).min(1.0)
}

/// Spaces, quotes and brackets take no time to read. Other punctuation is
/// a pause, about as long as a character.
fn takes_time(c: char) -> bool {
    !c.is_whitespace() && !"\"'“”‘’«»‹›„‚()[]（）「」『』《》〈〉【】［］〔〕".contains(c)
}

/// How far through the voice (0 to 1) the character at byte `at` of a
/// sentence is reached, taking every character to last equally long.
pub fn spoken_fraction(sentence: &str, at: usize) -> f32 {
    let (mut before, mut all) = (0u32, 0u32);
    for (i, _) in sentence.char_indices().filter(|&(_, c)| takes_time(c)) {
        all += 1;
        before += u32::from(i < at);
    }
    before as f32 / all.max(1) as f32
}

/// The byte of the character being read when the voice is `fraction` of the
/// way through a sentence: the reverse of [`spoken_fraction`].
pub fn spoken_byte(sentence: &str, fraction: f32) -> usize {
    let spoken = || sentence.char_indices().filter(|&(_, c)| takes_time(c));
    let all = spoken().count();
    // The margin keeps a rounded-down product from landing one short.
    let read = (f64::from(fraction.clamp(0.0, 1.0)) * all as f64 + 1e-3) as usize;
    spoken()
        .nth(read.min(all.saturating_sub(1)))
        .map_or(0, |(i, _)| i)
}

// ---------------------------------------------------------------------------
// Pure Azure AI Speech helpers (zero HTTP)
// ---------------------------------------------------------------------------

/// Why an Azure TTS request failed.
#[derive(Clone, Debug, PartialEq)]
pub enum AzureFail {
    /// 429: too many requests; wait this long (Retry-After) and try again.
    Throttled(Option<Duration>),
    /// The key or region was refused: no use trying again.
    Refused(String),
    /// Anything else (network, 5xx): worth another try.
    Other(String),
}

impl std::fmt::Display for AzureFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AzureFail::Throttled(_) => f.write_str("Azure is busy (too many requests)"),
            AzureFail::Refused(s) | AzureFail::Other(s) => f.write_str(s),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AzureVoice {
    pub short_name: String,
    pub display_name: String,
    pub local_name: String,
    pub gender: String,
    pub locale: String,
    pub locale_name: String,
    pub voice_type: String,
    pub status: String,
    pub voice_tag: AzureVoiceTag,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AzureVoiceTag {
    pub tailored_scenarios: Vec<String>,
}

impl AzureVoice {
    pub fn is_korean(&self) -> bool {
        self.locale == "ko-KR"
    }

    pub fn is_japanese(&self) -> bool {
        self.locale == "ja-JP"
    }

    pub fn is_english(&self) -> bool {
        self.locale.starts_with("en-")
    }

    pub fn is_german(&self) -> bool {
        self.locale.starts_with("de-")
    }

    pub fn is_french(&self) -> bool {
        self.locale.starts_with("fr-")
    }

    pub fn is_spanish(&self) -> bool {
        self.locale.starts_with("es-")
    }

    pub fn is_indonesian(&self) -> bool {
        self.locale.starts_with("id-")
    }

    pub fn is_chinese(&self) -> bool {
        self.locale_name.starts_with("Chinese")
            || self.locale.starts_with("zh-")
            || self.locale.starts_with("yue-")
            || self.locale.starts_with("wuu-")
    }

    /// How the voice is listed: its local name, English name, gender and scenarios.
    pub fn label(&self) -> String {
        let mut s = if self.local_name.is_empty() || self.local_name == self.display_name {
            self.display_name.clone()
        } else {
            format!("{} {}", self.local_name, self.display_name)
        };
        if !self.gender.is_empty() {
            s.push_str(" · ");
            s.push_str(&self.gender);
        }
        if !self.voice_tag.tailored_scenarios.is_empty() {
            s.push_str(" · ");
            s.push_str(&self.voice_tag.tailored_scenarios.join(", "));
        }
        s
    }
}

fn azure_locale_rank(v: &AzureVoice) -> u8 {
    match v.locale.as_str() {
        "zh-CN" => 0,
        "zh-TW" => 1,
        "zh-HK" => 2,
        "yue-CN" => 3,
        "ko-KR" => 5,
        "ja-JP" => 6,
        "en-US" => 7,
        "en-GB" => 8,
        "de-DE" => 9,
        "de-AT" => 10,
        "de-CH" => 11,
        "fr-FR" => 12,
        "fr-CA" => 13,
        "es-ES" => 14,
        "es-MX" => 15,
        "es-US" => 16,
        "es-AR" => 17,
        "es-CO" => 18,
        "id-ID" => 19,
        _ => 20,
    }
}

/// Filter Azure voices for a single language, neural GA only.
pub fn available_azure_voices_for(all: Vec<AzureVoice>, lang: Lang) -> Vec<AzureVoice> {
    let mut v: Vec<AzureVoice> = all
        .into_iter()
        .filter(|v| {
            let lang_ok = match lang {
                Lang::Zh => v.locale_name.starts_with("Chinese"),
                Lang::Ko => v.is_korean(),
                Lang::Ja => v.is_japanese(),
                Lang::En => v.is_english(),
                Lang::De => v.is_german(),
                Lang::Fr => v.is_french(),
                Lang::Es => v.is_spanish(),
                Lang::Id => v.is_indonesian(),
            };
            lang_ok && v.voice_type.contains("Neural") && v.status.eq_ignore_ascii_case("GA")
        })
        .collect();
    v.sort_by(|a, b| {
        (azure_locale_rank(a), &a.locale_name, &a.short_name).cmp(&(
            azure_locale_rank(b),
            &b.locale_name,
            &b.short_name,
        ))
    });
    v
}

/// Filter Azure voices for all supported book languages, neural GA only.
pub fn available_azure_voices_all_cjk(all: Vec<AzureVoice>) -> Vec<AzureVoice> {
    let mut v: Vec<AzureVoice> = all
        .into_iter()
        .filter(|v| {
            (v.locale_name.starts_with("Chinese")
                || v.is_korean()
                || v.is_japanese()
                || v.is_english()
                || v.is_german()
                || v.is_french()
                || v.is_spanish()
                || v.is_indonesian())
                && v.voice_type.contains("Neural")
                && v.status.eq_ignore_ascii_case("GA")
        })
        .collect();
    v.sort_by(|a, b| {
        (azure_locale_rank(a), &a.locale_name, &a.short_name).cmp(&(
            azure_locale_rank(b),
            &b.locale_name,
            &b.short_name,
        ))
    });
    v
}

/// Built-in default Azure voices across Simplified, Traditional, Cantonese, Korean, and Japanese.
pub fn default_azure_voices() -> Vec<AzureVoice> {
    let rows: &[(&str, &str, &str, &str, &str, &str)] = &[
        (
            "zh-CN-XiaoxiaoNeural",
            "Xiaoxiao",
            "晓晓",
            "Female",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-CN-YunxiNeural",
            "Yunxi",
            "云希",
            "Male",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-CN-YunjianNeural",
            "Yunjian",
            "云健",
            "Male",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-CN-XiaoyiNeural",
            "Xiaoyi",
            "晓伊",
            "Female",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-CN-YunyangNeural",
            "Yunyang",
            "云扬",
            "Male",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-CN-XiaochenNeural",
            "Xiaochen",
            "晓辰",
            "Female",
            "zh-CN",
            "Chinese (Mandarin, Simplified)",
        ),
        (
            "zh-TW-HsiaoChenNeural",
            "HsiaoChen",
            "曉臻",
            "Female",
            "zh-TW",
            "Chinese (Taiwanese Mandarin)",
        ),
        (
            "zh-TW-YunJheNeural",
            "YunJhe",
            "雲哲",
            "Male",
            "zh-TW",
            "Chinese (Taiwanese Mandarin)",
        ),
        (
            "zh-TW-HsiaoYuNeural",
            "HsiaoYu",
            "曉雨",
            "Female",
            "zh-TW",
            "Chinese (Taiwanese Mandarin)",
        ),
        (
            "zh-HK-HiuMaanNeural",
            "HiuMaan",
            "曉曼",
            "Female",
            "zh-HK",
            "Chinese (Cantonese, Traditional)",
        ),
        (
            "ko-KR-SunHiNeural",
            "SunHi",
            "선희",
            "Female",
            "ko-KR",
            "Korean (Korea)",
        ),
        (
            "ko-KR-InJoonNeural",
            "InJoon",
            "인준",
            "Male",
            "ko-KR",
            "Korean (Korea)",
        ),
        (
            "ko-KR-HyunsuMultilingualNeural",
            "Hyunsu",
            "현수",
            "Male",
            "ko-KR",
            "Korean (Korea)",
        ),
        (
            "ko-KR-YuJinNeural",
            "YuJin",
            "유진",
            "Female",
            "ko-KR",
            "Korean (Korea)",
        ),
        (
            "ja-JP-NanamiNeural",
            "Nanami",
            "七海",
            "Female",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "ja-JP-KeitaNeural",
            "Keita",
            "圭太",
            "Male",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "ja-JP-AoiNeural",
            "Aoi",
            "碧衣",
            "Female",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "ja-JP-DaichiNeural",
            "Daichi",
            "大智",
            "Male",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "ja-JP-MayuNeural",
            "Mayu",
            "真夕",
            "Female",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "ja-JP-NaokiNeural",
            "Naoki",
            "直紀",
            "Male",
            "ja-JP",
            "Japanese (Japan)",
        ),
        (
            "en-US-AndrewMultilingualNeural",
            "Andrew Multilingual",
            "Andrew",
            "Male",
            "en-US",
            "English (United States)",
        ),
        (
            "en-US-AvaMultilingualNeural",
            "Ava Multilingual",
            "Ava",
            "Female",
            "en-US",
            "English (United States)",
        ),
        (
            "en-US-JennyNeural",
            "Jenny",
            "Jenny",
            "Female",
            "en-US",
            "English (United States)",
        ),
        (
            "en-GB-SoniaNeural",
            "Sonia",
            "Sonia",
            "Female",
            "en-GB",
            "English (United Kingdom)",
        ),
        (
            "en-GB-RyanNeural",
            "Ryan",
            "Ryan",
            "Male",
            "en-GB",
            "English (United Kingdom)",
        ),
        (
            "de-DE-KatjaNeural",
            "Katja",
            "Katja",
            "Female",
            "de-DE",
            "German (Germany)",
        ),
        (
            "de-DE-ConradNeural",
            "Conrad",
            "Conrad",
            "Male",
            "de-DE",
            "German (Germany)",
        ),
        (
            "de-DE-SeraphinaMultilingualNeural",
            "Seraphina Multilingual",
            "Seraphina",
            "Female",
            "de-DE",
            "German (Germany)",
        ),
        (
            "de-AT-IngridNeural",
            "Ingrid",
            "Ingrid",
            "Female",
            "de-AT",
            "German (Austria)",
        ),
        (
            "de-CH-LeniNeural",
            "Leni",
            "Leni",
            "Female",
            "de-CH",
            "German (Switzerland)",
        ),
        (
            "fr-FR-DeniseNeural",
            "Denise",
            "Denise",
            "Female",
            "fr-FR",
            "French (France)",
        ),
        (
            "fr-FR-HenriNeural",
            "Henri",
            "Henri",
            "Male",
            "fr-FR",
            "French (France)",
        ),
        (
            "fr-FR-VivienneMultilingualNeural",
            "Vivienne Multilingual",
            "Vivienne",
            "Female",
            "fr-FR",
            "French (France)",
        ),
        (
            "fr-CA-SylvieNeural",
            "Sylvie",
            "Sylvie",
            "Female",
            "fr-CA",
            "French (Canada)",
        ),
        (
            "es-ES-ElviraNeural",
            "Elvira",
            "Elvira",
            "Female",
            "es-ES",
            "Spanish (Spain)",
        ),
        (
            "es-ES-AlvaroNeural",
            "Alvaro",
            "Álvaro",
            "Male",
            "es-ES",
            "Spanish (Spain)",
        ),
        (
            "es-ES-ArabellaMultilingualNeural",
            "Arabella Multilingual",
            "Arabella",
            "Female",
            "es-ES",
            "Spanish (Spain)",
        ),
        (
            "es-MX-DaliaNeural",
            "Dalia",
            "Dalia",
            "Female",
            "es-MX",
            "Spanish (Mexico)",
        ),
        (
            "es-MX-JorgeNeural",
            "Jorge",
            "Jorge",
            "Male",
            "es-MX",
            "Spanish (Mexico)",
        ),
        (
            "es-US-PalomaNeural",
            "Paloma",
            "Paloma",
            "Female",
            "es-US",
            "Spanish (United States)",
        ),
        (
            "id-ID-GadisNeural",
            "Gadis",
            "Gadis",
            "Female",
            "id-ID",
            "Indonesian (Indonesia)",
        ),
        (
            "id-ID-ArdiNeural",
            "Ardi",
            "Ardi",
            "Male",
            "id-ID",
            "Indonesian (Indonesia)",
        ),
    ];
    rows.iter()
        .map(
            |&(short, display, local, gender, locale, locale_name)| AzureVoice {
                short_name: short.to_owned(),
                display_name: display.to_owned(),
                local_name: local.to_owned(),
                gender: gender.to_owned(),
                locale: locale.to_owned(),
                locale_name: locale_name.to_owned(),
                voice_type: "Neural".to_owned(),
                status: "GA".to_owned(),
                voice_tag: AzureVoiceTag::default(),
            },
        )
        .collect()
}

/// A region as Azure names it (`eastus`, `westeurope`): it goes into a host name.
pub fn valid_azure_region(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 40
        && r.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// XML 1.0 escape for Azure SSML (strips illegal control characters).
pub fn azure_escape_xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// The SSML for `text`: `rate` is the speed change in percent (0: the voice's own).
/// Preserves 3-part regional locales such as `zh-CN-henan-YundengNeural` -> `zh-CN-henan`
/// and supports `ja-JP-*`, `ko-KR-*`, `zh-TW-*`, `zh-HK-*`, etc.
pub fn azure_ssml(text: &str, voice: &str, rate: i32) -> String {
    let lang = voice.rsplit_once('-').map_or("zh-CN", |(l, _)| l);
    let body = if rate == 0 {
        azure_escape_xml(text)
    } else {
        format!(
            "<prosody rate='{rate:+}%'>{}</prosody>",
            azure_escape_xml(text)
        )
    };
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{}'>\
         <voice name='{}'>{body}</voice></speak>",
        azure_escape_xml(lang),
        azure_escape_xml(voice)
    )
}

/// Characters Azure bills for `text` read with `rate`: everything inside
/// `<voice>` (the prosody tag too), each Chinese character twice.
pub fn azure_billed(text: &str, rate: i32) -> usize {
    let tag = if rate == 0 {
        0
    } else {
        "<prosody rate='+00%'></prosody>".len()
    };
    tag + text
        .chars()
        .map(|c| if is_han(c) { 2 } else { 1 })
        .sum::<usize>()
}

/// Classify a non-200 HTTP status from Azure Speech REST API.
pub fn classify_azure_status(status: u16, body: &str, retry_after: Option<Duration>) -> AzureFail {
    let detail = body.trim();
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(": {}", detail.chars().take(200).collect::<String>())
    };
    match status {
        401 | 403 => AzureFail::Refused(format!(
            "Azure refused the key ({status}): check the key and that the region is the resource's own"
        )),
        429 => AzureFail::Throttled(retry_after),
        400 | 404 | 415 => {
            AzureFail::Refused(format!("Azure refused the request ({status}){detail}"))
        }
        _ => AzureFail::Other(format!("Azure answered {status}{detail}")),
    }
}

// ---------------------------------------------------------------------------
// Streaming `.hbook` (`hanstat-book-audio` v1) inspect / import / export
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HbookManifest {
    pub format: String,
    pub version: u32,
    pub book_id: String,
    pub filename: String,
    pub includes_book: bool,
    #[serde(default)]
    pub profiles: Vec<Speech>,
    #[serde(default)]
    pub preferred: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct HbookInspectInfo {
    pub book_id: String,
    pub filename: String,
    pub includes_book: bool,
    pub clip_count: u32,
    pub profile_labels: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct HbookImportResult {
    pub book_id: String,
    pub filename: String,
    pub includes_book: bool,
    pub clip_count: u32,
    pub profile_count: u32,
    pub extracted_book_path: Option<PathBuf>,
}

fn read_hbook_manifest(zip: &mut ZipArchive<BufReader<File>>) -> Result<HbookManifest, String> {
    let entry = zip
        .by_name(HBOOK_MANIFEST)
        .map_err(|_| "Audio package is missing manifest.json.".to_owned())?;
    if entry.size() > MAX_HBOOK_METADATA || entry.compression() != CompressionMethod::Stored {
        return Err("Invalid audio package manifest.".to_owned());
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_HBOOK_METADATA + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read audio manifest: {e}"))?;
    let manifest: HbookManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid audio manifest JSON: {e}"))?;
    if manifest.format != "hanstat-book-audio" || manifest.version != 1 {
        return Err("Unsupported 夜读 audio package format or version.".to_owned());
    }
    if !hex_str(&manifest.book_id, 64) || !valid_book_filename(&manifest.filename) {
        return Err("Invalid book identity or filename in the audio package.".to_owned());
    }
    if manifest.includes_book != zip.index_for_name("book").is_some() {
        return Err("The package contents disagree with its book manifest.".to_owned());
    }
    Ok(manifest)
}

fn copy_stored_entry(
    entry: &mut zip::read::ZipFile<'_, BufReader<File>>,
    dest: &Path,
) -> Result<(), String> {
    let size = entry.size();
    if !entry.is_file()
        || entry.compression() != CompressionMethod::Stored
        || size != entry.compressed_size()
        || size == 0
    {
        return Err(format!("Invalid package entry {:?}.", entry.name()));
    }
    let mut out =
        File::create(dest).map_err(|e| format!("Could not write extracted entry: {e}"))?;
    let copied =
        io::copy(entry, &mut out).map_err(|e| format!("Could not extract package entry: {e}"))?;
    if copied != size {
        return Err(format!("Incomplete package entry {:?}.", entry.name()));
    }
    Ok(())
}

/// Inspect a `.hbook` archive without extracting any files.
pub fn inspect_hbook(bundle_path: &Path) -> Result<HbookInspectInfo, String> {
    let file = File::open(bundle_path).map_err(|e| format!("Could not open audio package: {e}"))?;
    let mut zip = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid .hbook archive: {e}"))?;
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

/// Stream-import a `.hbook` package: verifies SHA-256 of the embedded or matched
/// book, extracts clips and native narration into `audio_root/<book_id>/`, and
/// restores `manifest.profiles` + `manifest.preferred` (`imported-voice.json`).
pub fn import_hbook(
    bundle_path: &Path,
    audio_root: &Path,
    extract_book_dir: &Path,
    existing_book_path: Option<&Path>,
) -> Result<HbookImportResult, String> {
    let file = File::open(bundle_path).map_err(|e| format!("Could not open audio package: {e}"))?;
    let mut zip = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid .hbook archive: {e}"))?;
    let manifest = read_hbook_manifest(&mut zip)?;

    let mut extracted_book_path: Option<PathBuf> = None;
    if manifest.includes_book {
        fs::create_dir_all(extract_book_dir)
            .map_err(|e| format!("Failed to create book staging directory: {e}"))?;
        let book_out = extract_book_dir.join(&manifest.filename);
        let tmp_book = extract_book_dir.join(format!(".{}.hbook.tmp", manifest.book_id));
        {
            let mut entry = zip
                .by_name("book")
                .map_err(|_| "Audio package is missing its embedded book.".to_owned())?;
            copy_stored_entry(&mut entry, &tmp_book)?;
        }
        let (actual_hash, _) =
            sha256_file(&tmp_book).map_err(|e| format!("Could not hash extracted book: {e}"))?;
        if actual_hash != manifest.book_id {
            let _ = fs::remove_file(&tmp_book);
            return Err(
                "The embedded book hash does not match the audio package manifest.".to_owned(),
            );
        }
        if book_out.exists() {
            let _ = fs::remove_file(&book_out);
        }
        if fs::rename(&tmp_book, &book_out).is_err() {
            fs::copy(&tmp_book, &book_out)
                .map_err(|e| format!("Could not install extracted book: {e}"))?;
            let _ = fs::remove_file(&tmp_book);
        }
        extracted_book_path = Some(book_out);
    } else if let Some(existing) = existing_book_path {
        let (actual_hash, _) =
            sha256_file(existing).map_err(|e| format!("Could not hash existing book: {e}"))?;
        if actual_hash != manifest.book_id {
            return Err(
                "The selected book does not match the book used to create this audio package."
                    .to_owned(),
            );
        }
    } else {
        return Err(format!(
            "This audio package does not include the book file ({}). Import the matching book first.",
            manifest.filename
        ));
    }

    let dest_dir = audio_root.join(&manifest.book_id);
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Could not create audio cache directory: {e}"))?;

    let mut clip_count = 0u32;
    let mut native_mp3 = HashSet::new();
    let mut native_json = HashSet::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| format!("Failed to read package entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid package entry name: {e}"))?
            .into_owned();
        if name == HBOOK_MANIFEST || name == "book" {
            continue;
        }
        let target: PathBuf = if let Some((spine, ext)) = parse_native_entry(&name) {
            fs::create_dir_all(dest_dir.join("native"))
                .map_err(|e| format!("Could not create native audio directory: {e}"))?;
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
            return Err(format!("Unexpected audio package entry {name:?}."));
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
        return Err("The audio package contains no valid audio clips.".to_owned());
    }

    for profile in &manifest.profiles {
        save_speech_profile(&dest_dir, profile, false, false)?;
    }
    if let Some(pref_key) = manifest.preferred
        && let Some(speech) = manifest.profiles.iter().find(|s| s.key("") == pref_key)
        && let Ok(json) = serde_json::to_vec(speech)
    {
        let _ = fs::write(dest_dir.join(PREFERRED_VOICE_FILE), json);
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

/// Stream-export a `.hbook` package from `audio_dir` plus any `extra_files`
/// (e.g. DuChinese cache files mapped to `native/{spine}.{mp3,json}`).
pub fn export_hbook(
    book_id: &str,
    book_filename: &str,
    book_file_path: &Path,
    audio_dir: &Path,
    extra_files: &BTreeMap<String, PathBuf>,
    dest_path: &Path,
    include_book: bool,
) -> Result<u32, String> {
    if !hex_str(book_id, 64) {
        return Err("Invalid book SHA-256 ID.".to_owned());
    }
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(audio_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if is_clip_filename(&name) && path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
            {
                files.insert(name, path);
            }
        }
    }
    let native_dir = audio_dir.join("native");
    if let Ok(entries) = fs::read_dir(&native_dir) {
        for entry in entries.flatten() {
            let sub = format!("native/{}", entry.file_name().to_string_lossy());
            let path = entry.path();
            if parse_native_entry(&sub).is_some()
                && path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
            {
                files.insert(sub, path);
            }
        }
    }
    for (rel, path) in extra_files {
        if (is_clip_filename(rel) || parse_native_entry(rel).is_some())
            && path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            files.entry(rel.clone()).or_insert_with(|| path.clone());
        }
    }

    let clip_count = files.keys().filter(|k| !k.ends_with(".json")).count() as u32;
    if clip_count == 0 {
        return Err("This book has no saved audio to export.".to_owned());
    }

    let (profiles, preferred) = load_profiles(audio_dir);
    let safe_name = if valid_book_filename(book_filename) {
        book_filename.to_owned()
    } else if book_file_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
    {
        "Book.txt".to_owned()
    } else {
        "Book.epub".to_owned()
    };
    let manifest = HbookManifest {
        format: "hanstat-book-audio".to_owned(),
        version: 1,
        book_id: book_id.to_owned(),
        filename: safe_name,
        includes_book: include_book,
        profiles,
        preferred: preferred.map(|s| s.key("")),
    };
    if include_book {
        files.insert("book".to_owned(), book_file_path.to_path_buf());
    }

    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let tmp_path = dest_path.with_extension("hbook.tmp");
    let out_file =
        File::create(&tmp_path).map_err(|e| format!("Could not create export file: {e}"))?;
    let mut zip = ZipWriter::new(BufWriter::new(out_file));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|e| format!("Could not encode manifest: {e}"))?;
    zip.start_file(HBOOK_MANIFEST, opts)
        .and_then(|_| zip.write_all(&manifest_bytes).map_err(Into::into))
        .map_err(|e| format!("Could not write manifest: {e}"))?;

    for (name, path) in &files {
        let mut src =
            File::open(path).map_err(|e| format!("Could not open audio file {name}: {e}"))?;
        let size = src.metadata().map(|m| m.len()).unwrap_or(0);
        zip.start_file(name.as_str(), opts.large_file(size >= u32::MAX as u64))
            .map_err(|e| format!("Could not start zip entry {name}: {e}"))?;
        io::copy(&mut src, &mut zip)
            .map_err(|e| format!("Could not copy {name} into package: {e}"))?;
    }
    zip.finish()
        .and_then(|mut w| w.flush().map_err(Into::into))
        .map_err(|e| format!("Could not finalize .hbook package: {e}"))?;

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    if fs::rename(&tmp_path, dest_path).is_err() {
        fs::copy(&tmp_path, dest_path).map_err(|e| format!("Could not write .hbook file: {e}"))?;
        let _ = fs::remove_file(&tmp_path);
    }
    Ok(clip_count)
}

// ---------------------------------------------------------------------------
// Native narration: EPUB 3 SMIL Media Overlays + DuChinese `.crd` + Anki match
// ---------------------------------------------------------------------------

/// Human-readable source label for built-in/native narration on a chapter.
pub fn native_source_label(epub: Option<&Epub>, from_smil: bool) -> &'static str {
    if epub.is_some_and(|e| e.slow_chinese) {
        "Slow Chinese audio"
    } else if epub.is_some_and(|e| e.duru) {
        "두루책방 audio"
    } else if epub.is_some_and(|e| e.duchinese) {
        "DuChinese audio"
    } else if from_smil {
        "EPUB narration"
    } else {
        "Book audio"
    }
}

/// Parse an EPUB 3 SMIL clock value (`npt=12.34s`, `450ms`, `01:02:03.5`) into seconds.
pub fn parse_smil_time_secs(value: &str) -> Option<f64> {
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
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
}

/// Parse an EPUB 3 SMIL clock value into milliseconds.
pub fn parse_smil_time_ms(value: &str) -> Option<u64> {
    parse_smil_time_secs(value).map(|s| (s * 1000.0).round() as u64)
}

/// A validated `<par>` entry parsed from an EPUB 3 SMIL media overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct SmilPar {
    pub elem_id: String,
    pub elem_text: String,
    pub audio_rel: String,
    pub begin_secs: f64,
    pub end_secs: Option<f64>,
    pub begin_ms: u64,
    pub end_ms: Option<u64>,
}

/// Parse all valid `<par>` entries in an EPUB 3 SMIL overlay for `spine_href`.
/// Uses a single O(N) ID-to-text map and skips malformed `<par>` nodes instead of
/// aborting the whole chapter.
pub fn parse_smil_chapter(epub: &Epub, spine_href: &str) -> Option<Vec<SmilPar>> {
    let smil_path = epub.overlays.get(spine_href)?;
    let timing_xml = epub.read_text(smil_path)?;
    let markup_xml = epub.read_text(spine_href)?;
    let timing = roxmltree::Document::parse(&timing_xml).ok()?;
    let markup = roxmltree::Document::parse_with_options(&markup_xml, epub::xml_opts()).ok()?;
    let base = epub::dir_of(smil_path);

    let mut id_text: HashMap<&str, String> = HashMap::new();
    for node in markup.descendants() {
        if let Some(id) = node.attribute("id") {
            let txt: String = node
                .descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            id_text.insert(id, txt);
        }
    }

    let mut out = Vec::new();
    for par in timing
        .descendants()
        .filter(|n| n.has_tag_name(("http://www.w3.org/ns/SMIL", "par")))
    {
        let Some(text_el) = par.children().find(|n| n.tag_name().name() == "text") else {
            continue;
        };
        let Some(audio_el) = par.children().find(|n| n.tag_name().name() == "audio") else {
            continue;
        };
        let Some((html_ref, id)) = text_el.attribute("src").and_then(|s| s.split_once('#')) else {
            continue;
        };
        if epub::resolve(base, html_ref) != spine_href {
            continue;
        }
        let Some(audio_src) = audio_el.attribute("src") else {
            continue;
        };
        let audio_rel = epub::resolve(base, audio_src);
        let Some(begin_secs) = audio_el
            .attribute("clipBegin")
            .map_or(Some(0.0), parse_smil_time_secs)
        else {
            continue;
        };
        let end_secs = match audio_el.attribute("clipEnd") {
            Some(e) => match parse_smil_time_secs(e) {
                Some(t) => Some(t),
                None => continue,
            },
            None => None,
        };
        if end_secs.is_some_and(|e| e <= begin_secs) {
            continue;
        }
        let begin_ms = (begin_secs * 1000.0).round() as u64;
        let end_ms = end_secs.map(|e| (e * 1000.0).round() as u64);
        if end_ms.is_some_and(|e| e <= begin_ms) {
            continue;
        }
        let elem_text = id_text.get(id).cloned().unwrap_or_default();
        out.push(SmilPar {
            elem_id: id.to_owned(),
            elem_text,
            audio_rel,
            begin_secs,
            end_secs,
            begin_ms,
            end_ms,
        });
    }
    (!out.is_empty()).then_some(out)
}

/// Aligned sentence start timestamp produced from a DuChinese `.crd` file.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignedCrdSentence {
    pub sentence_idx: usize,
    pub start_secs: f64,
    pub begin_ms: u64,
    pub end_ms: Option<u64>,
}

fn strip_ws_chars(s: &str) -> Vec<char> {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '\0')
        .collect()
}

/// Align spoken sentences to DuChinese `.crd` syllable timestamps using the
/// canonical `catalogues::duchinese::timing` mapper, with `!traditional` script
/// fallback and an optional 5% audio-duration sanity guard.
pub fn align_duchinese_crd(
    crd: &Crd,
    traditional: bool,
    sentences: &[&str],
    audio_duration_ms: Option<u64>,
) -> Option<Vec<AlignedCrdSentence>> {
    if sentences.is_empty() {
        return None;
    }
    for try_trad in [traditional, !traditional] {
        let Some(timing) = duchinese::timing(crd, try_trad) else {
            continue;
        };
        if let (Some(dur_ms), Some(crd_end)) = (audio_duration_ms, timing.end_time)
            && dur_ms > 0
            && crd_end > 0.5
        {
            let audio_secs = dur_ms as f64 / 1000.0;
            let diff_ratio = (audio_secs - crd_end).abs() / audio_secs.max(crd_end);
            if diff_ratio > 0.25 && (audio_secs - crd_end).abs() > 8.0 {
                // Timing track clearly belongs to a different recording.
                return None;
            }
        }
        let mut crd_chars: Vec<char> = Vec::new();
        let mut crd_times: Vec<Option<f64>> = Vec::new();
        for (blk_text, blk_times) in &timing.blocks {
            for (c, t) in blk_text.chars().zip(blk_times.iter().copied()) {
                if !c.is_whitespace() {
                    crd_chars.push(c);
                    crd_times.push(t);
                }
            }
        }
        if crd_chars.is_empty() {
            continue;
        }

        let mut matched: Vec<(usize, f64)> = Vec::new();
        let mut cursor = 0usize;
        for (sent_idx, text) in sentences.iter().enumerate() {
            let want = strip_ws_chars(text);
            if want.is_empty() {
                continue;
            }
            let find_from = |from: usize, needle: &[char]| -> Option<(usize, usize)> {
                if needle.is_empty() || from >= crd_chars.len() {
                    return None;
                }
                crd_chars[from..]
                    .windows(needle.len())
                    .position(|w| w == needle)
                    .map(|rel| (from + rel, from + rel + needle.len()))
            };
            let hit = find_from(cursor, &want)
                .or_else(|| {
                    let n = want.len().min(6);
                    find_from(cursor, &want[..n])
                        .map(|(s, _)| (s, (s + want.len()).min(crd_chars.len())))
                })
                .or_else(|| find_from(0, &want));
            let Some((m_start, m_end)) = hit else {
                continue;
            };
            if let Some(start_s) = crd_times[m_start..m_end].iter().flatten().copied().next() {
                matched.push((sent_idx, start_s.max(0.0)));
                cursor = m_end;
            }
        }

        if !matched.is_empty() {
            let total_dur_ms = audio_duration_ms
                .filter(|&d| d > 0)
                .or_else(|| {
                    timing
                        .end_time
                        .map(|t| (t.max(0.0) * 1000.0).round() as u64)
                })
                .unwrap_or(0);
            let mut out = Vec::with_capacity(matched.len());
            let mut prev_ms = 0u64;
            for (i, &(sentence_idx, start_secs)) in matched.iter().enumerate() {
                let raw_ms = (start_secs * 1000.0).round() as u64;
                let begin_ms = if i == 0 && start_secs <= 0.1 {
                    0
                } else {
                    raw_ms.max(prev_ms)
                };
                prev_ms = begin_ms;
                out.push(AlignedCrdSentence {
                    sentence_idx,
                    start_secs,
                    begin_ms,
                    end_ms: None,
                });
            }
            for i in 0..out.len() {
                let begin_ms = out[i].begin_ms;
                let end_ms = out
                    .get(i + 1)
                    .map(|next| next.begin_ms)
                    .filter(|&next| next > begin_ms)
                    .or_else(|| (total_dur_ms > begin_ms).then_some(total_dur_ms));
                out[i].end_ms = end_ms;
            }
            return Some(out);
        }
    }
    None
}

/// Generic timed clip span used to match an Anki `{sentence-audio}` sentence
/// against native narration clips (supports exact, containing, and multi-clause
/// merged spans).
#[derive(Clone, Debug)]
pub struct TimedSentenceSpan<'a> {
    pub start: u64,
    pub end: u64,
    pub text: &'a str,
}

/// Match `sentence` against timed native clips, returning the merged `(start, end)`
/// span when the sentence matches one clip or spans multiple split clauses.
pub fn match_sentence_in_native_clips(
    clips: &[TimedSentenceSpan<'_>],
    sentence: &str,
) -> Option<(u64, u64)> {
    let want = strip_ws_chars(sentence);
    if want.is_empty() {
        return None;
    }
    let mut first_sub: Option<u64> = None;
    let mut last_sub_e: u64 = 0;
    for clip in clips {
        if clip.end <= clip.start {
            continue;
        }
        let cue_chars = strip_ws_chars(clip.text);
        if cue_chars.is_empty() {
            continue;
        }
        if cue_chars == want
            || (cue_chars.len() >= want.len()
                && cue_chars.windows(want.len()).any(|w| w == want.as_slice()))
        {
            return Some((clip.start, clip.end));
        }
        if want.len() > cue_chars.len()
            && want
                .windows(cue_chars.len())
                .any(|w| w == cue_chars.as_slice())
        {
            if first_sub.is_none() {
                first_sub = Some(clip.start);
            }
            last_sub_e = last_sub_e.max(clip.end);
        }
    }
    first_sub
        .filter(|&s| last_sub_e > s)
        .map(|s| (s, last_sub_e))
}

// ---------------------------------------------------------------------------
// Pure-Rust MP3 frame scanner, lossless clip slicer & audiobook/subtitle export
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Mp3Frame {
    pub offset: usize,
    pub len: usize,
    pub start_ms: f64,
    pub duration_ms: f64,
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

/// Scan MPEG Layer III frames in an MP3 buffer (skipping ID3v2/ID3v1 tags and leading Xing/Info).
pub fn scan_mp3_frames(bytes: &[u8]) -> Vec<Mp3Frame> {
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
            let is_xing = frames.is_empty()
                && len >= 40
                && bytes[pos..pos + len]
                    .windows(4)
                    .any(|w| w == b"Xing" || w == b"Info");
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

/// Pure-Rust total MP3 audio duration in milliseconds.
pub fn mp3_duration_ms(bytes: &[u8]) -> u64 {
    let dur: f64 = scan_mp3_frames(bytes).iter().map(|f| f.duration_ms).sum();
    dur.round().max(0.0) as u64
}

/// Losslessly slice `[start_ms, end_ms]` MP3 frames from `src_path` to `dest_path`.
pub fn extract_mp3_clip(
    src_path: &Path,
    start_ms: u64,
    end_ms: u64,
    dest_path: &Path,
) -> Result<bool, String> {
    if end_ms <= start_ms {
        return Ok(false);
    }
    let bytes = fs::read(src_path).map_err(|e| format!("Could not read source MP3: {e}"))?;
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
    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(dest_path, &out).map_err(|e| format!("Could not write MP3 clip: {e}"))?;
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudiobookFormat {
    Mp3,
    Opus,
}

impl AudiobookFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Opus => "opus",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp3 => "MP3",
            Self::Opus => "Opus",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudiobookExportResult {
    pub chapters: u32,
    pub cues: u32,
    pub duration_ms: u64,
    pub bytes: u64,
    pub format: AudiobookFormat,
}

/// Sanitize a book title into a cross-platform filename stem safe for Windows,
/// macOS, Linux, and Android file pickers.
pub fn sanitize_export_stem(title: &str) -> String {
    let mut out = String::with_capacity(title.len().min(120));
    let mut last_space = false;
    for ch in title.chars() {
        let mapped = if ch.is_control()
            || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        {
            '_'
        } else {
            ch
        };
        if mapped.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(mapped);
            last_space = false;
        }
        if out.chars().count() >= 100 {
            break;
        }
    }
    let trimmed = out.trim().trim_end_matches(['.', ' ']).trim();
    if trimmed.is_empty() || trimmed.chars().all(|c| c == '_') {
        "audiobook".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn id3_text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut payload = Vec::with_capacity(3 + text.len() * 2);
    payload.push(0x01); // UTF-16 with BOM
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

/// Build an ID3v2.3 header with `TIT2`, optional `APIC` cover art, and `CTOC`/`CHAP` chapter table.
pub fn build_id3v23_header(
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
        apic.push(0x00);
        apic.extend_from_slice(mime.as_bytes());
        apic.push(0x00);
        apic.push(0x03); // Front cover
        apic.push(0x00);
        apic.extend_from_slice(img);
        body.extend_from_slice(&id3_wrap_frame(b"APIC", &apic));
    }
    if !chapters.is_empty() {
        let mut ctoc = Vec::new();
        ctoc.extend_from_slice(b"toc\0");
        ctoc.push(0x03);
        let count = chapters.len().min(255) as u8;
        ctoc.push(count);
        for i in 0..count {
            ctoc.extend_from_slice(format!("ch{i}").as_bytes());
            ctoc.push(0x00);
        }
        body.extend_from_slice(&id3_wrap_frame(b"CTOC", &ctoc));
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
    header.extend_from_slice(&[3, 0, 0]);
    header.extend_from_slice(&syncsafe);
    header.extend_from_slice(&body);
    header
}

pub fn format_srt_time(ms: u64, comma: bool) -> String {
    let hours = ms / 3_600_000;
    let mins = (ms % 3_600_000) / 60_000;
    let secs = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    let sep = if comma { ',' } else { '.' };
    format!("{hours:02}:{mins:02}:{secs:02}{sep}{millis:03}")
}

// ---------------------------------------------------------------------------
// Pure-Rust Ogg Opus (RFC 7845 / RFC 6716) lossless reader & chaptered writer
// ---------------------------------------------------------------------------

fn ogg_crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Exact number of 48 kHz samples decoded from one Opus packet (RFC 6716 §3.1).
pub fn opus_packet_samples_48k(packet: &[u8]) -> Option<u64> {
    let &toc = packet.first()?;
    let config = toc >> 3;
    let frame_samples: u64 = match config {
        0..=11 => [480, 960, 1920, 2880][(config % 4) as usize],
        12..=15 => [480, 960][(config & 1) as usize],
        _ => [120, 240, 480, 960][(config % 4) as usize],
    };
    let frame_count: u64 = match toc & 0x03 {
        0 => 1,
        1 | 2 => 2,
        _ => {
            let count = (*packet.get(1)? & 0x3F) as u64;
            if count == 0 {
                return None;
            }
            count
        }
    };
    Some(frame_samples * frame_count)
}

#[derive(Clone, Debug)]
struct ParsedOggOpus {
    channels: u8,
    pre_skip: u16,
    input_sample_rate: u32,
    output_gain: i16,
    mapping_family: u8,
    packets: Vec<(Vec<u8>, u64)>,
    total_samples_48k: u64,
}

fn parse_ogg_opus_clip(bytes: &[u8]) -> Option<ParsedOggOpus> {
    let mut pos = 0usize;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut cur_pkt: Vec<u8> = Vec::new();
    let mut in_packet = false;

    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] != b"OggS" || bytes[pos + 4] != 0 {
            pos += 1;
            continue;
        }
        let header_type = bytes[pos + 5];
        let seg_count = bytes[pos + 26] as usize;
        let seg_start = pos + 27;
        let data_start = seg_start + seg_count;
        if data_start > bytes.len() {
            break;
        }
        let segs = &bytes[seg_start..data_start];
        let body_len: usize = segs.iter().map(|&s| s as usize).sum();
        if data_start + body_len > bytes.len() {
            break;
        }
        if (header_type & 0x01) == 0 && in_packet {
            cur_pkt.clear();
            in_packet = false;
        }
        let mut cursor = data_start;
        for &seg in segs {
            let seg_len = seg as usize;
            cur_pkt.extend_from_slice(&bytes[cursor..cursor + seg_len]);
            cursor += seg_len;
            in_packet = true;
            if seg < 255 {
                packets.push(std::mem::take(&mut cur_pkt));
                in_packet = false;
            }
        }
        pos = data_start + body_len;
    }

    let head = packets.first()?;
    if head.len() < 19 || &head[..8] != b"OpusHead" || head[9] == 0 {
        return None;
    }
    let channels = head[9];
    let pre_skip = u16::from_le_bytes([head[10], head[11]]);
    let input_sample_rate = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
    let output_gain = i16::from_le_bytes([head[16], head[17]]);
    let mapping_family = head[18];

    let mut audio_packets = Vec::new();
    let mut total_samples_48k = 0u64;
    let mut skipped_tags = false;
    for pkt in packets.into_iter().skip(1) {
        if !skipped_tags {
            skipped_tags = true;
            if pkt.starts_with(b"OpusTags") {
                continue;
            }
        }
        if let Some(samples) = opus_packet_samples_48k(&pkt) {
            total_samples_48k += samples;
            audio_packets.push((pkt, samples));
        }
    }
    if audio_packets.is_empty() {
        return None;
    }
    Some(ParsedOggOpus {
        channels,
        pre_skip,
        input_sample_rate,
        output_gain,
        mapping_family,
        packets: audio_packets,
        total_samples_48k,
    })
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn build_opus_tags(title: &str, cover: Option<&[u8]>, chapters: &[(String, u64, u64)]) -> Vec<u8> {
    let mut comments: Vec<String> = Vec::new();
    if !title.is_empty() {
        comments.push(format!("TITLE={title}"));
    }
    for (idx, (ch_title, start_ms, _)) in chapters.iter().enumerate() {
        let n = idx + 1;
        comments.push(format!(
            "CHAPTER{n:03}={}",
            format_srt_time(*start_ms, false)
        ));
        comments.push(format!("CHAPTER{n:03}NAME={ch_title}"));
    }
    if let Some(img) = cover
        && !img.is_empty()
        && img.len() <= 8 * 1024 * 1024
    {
        let mime = if img.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        let mut pic = Vec::with_capacity(32 + mime.len() + img.len());
        pic.extend_from_slice(&3u32.to_be_bytes()); // Front cover
        pic.extend_from_slice(&(mime.len() as u32).to_be_bytes());
        pic.extend_from_slice(mime.as_bytes());
        pic.extend_from_slice(&0u32.to_be_bytes()); // description len
        pic.extend_from_slice(&0u32.to_be_bytes()); // width
        pic.extend_from_slice(&0u32.to_be_bytes()); // height
        pic.extend_from_slice(&0u32.to_be_bytes()); // color depth
        pic.extend_from_slice(&0u32.to_be_bytes()); // indexed colors
        pic.extend_from_slice(&(img.len() as u32).to_be_bytes());
        pic.extend_from_slice(img);
        comments.push(format!("METADATA_BLOCK_PICTURE={}", base64_encode(&pic)));
    }
    let vendor = b"hanstat";
    let mut out = Vec::new();
    out.extend_from_slice(b"OpusTags");
    out.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor);
    out.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in &comments {
        let bytes = c.as_bytes();
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

struct OggPageWriter<W: Write> {
    writer: W,
    serial: u32,
    seq: u32,
    written: u64,
}

impl<W: Write> OggPageWriter<W> {
    fn new(writer: W, serial: u32) -> Self {
        Self {
            writer,
            serial,
            seq: 0,
            written: 0,
        }
    }

    fn write_page(
        &mut self,
        header_type: u8,
        granule: u64,
        segments: &[u8],
        payload: &[u8],
    ) -> Result<(), String> {
        let mut page = Vec::with_capacity(27 + segments.len() + payload.len());
        page.extend_from_slice(b"OggS");
        page.push(0); // stream_structure_version
        page.push(header_type);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&self.serial.to_le_bytes());
        page.extend_from_slice(&self.seq.to_le_bytes());
        page.extend_from_slice(&0u32.to_le_bytes()); // CRC placeholder
        page.push(segments.len() as u8);
        page.extend_from_slice(segments);
        page.extend_from_slice(payload);
        let crc = ogg_crc32(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        self.writer
            .write_all(&page)
            .map_err(|e| format!("Could not write Ogg Opus page: {e}"))?;
        self.seq = self.seq.wrapping_add(1);
        self.written += page.len() as u64;
        Ok(())
    }

    fn write_single_packet_pages(
        &mut self,
        packet: &[u8],
        first_flags: u8,
        end_flags: u8,
        granule: u64,
    ) -> Result<(), String> {
        let mut lacing = Vec::with_capacity(packet.len() / 255 + 1);
        let mut rem = packet.len();
        while rem >= 255 {
            lacing.push(255u8);
            rem -= 255;
        }
        lacing.push(rem as u8);

        let mut seg_idx = 0usize;
        let mut byte_idx = 0usize;
        let mut first = true;
        while seg_idx < lacing.len() {
            let take = (lacing.len() - seg_idx).min(255);
            let page_segs = &lacing[seg_idx..seg_idx + take];
            let body_len: usize = page_segs.iter().map(|&s| s as usize).sum();
            let last = seg_idx + take == lacing.len();
            let mut flags = 0u8;
            if first {
                flags |= first_flags;
            } else {
                flags |= 0x01; // continued packet
            }
            if last {
                flags |= end_flags;
            }
            let page_granule = if last { granule } else { u64::MAX };
            self.write_page(
                flags,
                page_granule,
                page_segs,
                &packet[byte_idx..byte_idx + body_len],
            )?;
            seg_idx += take;
            byte_idx += body_len;
            first = false;
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn write_ogg_opus_audiobook<W: Write>(
    writer: W,
    channels: u8,
    pre_skip: u16,
    input_sample_rate: u32,
    output_gain: i16,
    mapping_family: u8,
    title: &str,
    cover: Option<&[u8]>,
    chapters: &[(String, u64, u64)],
    packets: &[(Vec<u8>, u64)],
) -> Result<u64, String> {
    let mut ogg = OggPageWriter::new(writer, 0x6873_7461);

    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(channels);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&input_sample_rate.to_le_bytes());
    head.extend_from_slice(&output_gain.to_le_bytes());
    head.push(mapping_family);
    ogg.write_single_packet_pages(&head, 0x02, 0x00, 0)?;

    let tags = build_opus_tags(title, cover, chapters);
    ogg.write_single_packet_pages(&tags, 0x00, 0x00, 0)?;

    let mut segs: Vec<u8> = Vec::with_capacity(255);
    let mut payload: Vec<u8> = Vec::with_capacity(16 * 1024);
    let mut granule = 0u64;
    let mut page_granule = 0u64;

    for (idx, (pkt, samples_48k)) in packets.iter().enumerate() {
        let is_last = idx + 1 == packets.len();
        let needed_segs = pkt.len() / 255 + 1;
        if needed_segs > 255 {
            if !segs.is_empty() {
                ogg.write_page(0x00, page_granule, &segs, &payload)?;
                segs.clear();
                payload.clear();
            }
            granule += *samples_48k;
            ogg.write_single_packet_pages(pkt, 0x00, if is_last { 0x04 } else { 0x00 }, granule)?;
            page_granule = granule;
            continue;
        }
        if !segs.is_empty()
            && (segs.len() + needed_segs > 255 || payload.len() + pkt.len() > 16_384)
        {
            ogg.write_page(0x00, page_granule, &segs, &payload)?;
            segs.clear();
            payload.clear();
        }
        let mut rem = pkt.len();
        while rem >= 255 {
            segs.push(255u8);
            rem -= 255;
        }
        segs.push(rem as u8);
        payload.extend_from_slice(pkt);
        granule += *samples_48k;
        page_granule = granule;

        if is_last {
            ogg.write_page(0x04, page_granule, &segs, &payload)?;
            segs.clear();
            payload.clear();
        }
    }

    ogg.writer
        .flush()
        .map_err(|e| format!("Could not flush audiobook Opus: {e}"))?;
    Ok(ogg.written)
}

#[derive(Clone, Debug)]
pub struct AudiobookVoiceOption {
    /// `None` for built-in/native narration (SMIL / DuChinese / imported `.hbook` native).
    pub profile_id: Option<String>,
    pub label: String,
    pub format: AudiobookFormat,
    /// Number of logical chapters with at least one clip in this source.
    pub chapters_with_audio: usize,
    /// Number of logical chapters that are 100% cached in this source.
    pub complete_chapters: usize,
}

#[derive(Clone, Debug)]
pub struct AudiobookChapterStatus {
    pub total_sentences: usize,
    pub has_native: bool,
    pub native_label: Option<String>,
    /// `(profile_id, cached_sentences)` for each TTS profile with >= 1 clip in this chapter.
    pub profile_hits: Vec<(String, usize)>,
}

#[derive(Clone, Debug)]
pub struct AudiobookScanResult {
    pub voices: Vec<AudiobookVoiceOption>,
    pub chapters: Vec<AudiobookChapterStatus>,
}

fn collect_candidate_profiles(
    audio_dir: &Path,
    preferred_profile_id: Option<&str>,
    fallback_profiles: &[Speech],
    format_filter: Option<AudiobookFormat>,
) -> Vec<Speech> {
    let (disk_profiles, preferred_disk) = load_profiles(audio_dir);
    let mut all: Vec<Speech> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_unique = |s: Speech| {
        if let Some(fmt) = format_filter
            && s.ext() != fmt.ext()
        {
            return;
        }
        let id = s.profile_id();
        if seen.insert(id) {
            all.push(s);
        }
    };

    // 1. Explicitly requested profile first (matching either disk or fallback).
    if let Some(req) = preferred_profile_id {
        if let Some(p) = disk_profiles.iter().find(|p| p.profile_id() == req) {
            push_unique(p.clone());
        } else if let Some(p) = fallback_profiles.iter().find(|p| p.profile_id() == req) {
            push_unique(p.clone());
        }
    }
    // 2. Book's preferred/imported voice.
    if let Some(pref) = preferred_disk {
        push_unique(pref);
    }
    // 3. All other disk profiles.
    for p in disk_profiles {
        push_unique(p);
    }
    // 4. Caller's current voice settings (handles legacy caches without `profiles/*.json`).
    for p in fallback_profiles {
        push_unique(p.clone());
    }
    all
}

fn index_audio_dir_clips(audio_dir: &Path) -> (HashSet<u64>, HashSet<u64>) {
    let mut mp3 = HashSet::new();
    let mut opus = HashSet::new();
    if let Ok(entries) = fs::read_dir(audio_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((stem, ext)) = name.to_str().and_then(|n| n.rsplit_once('.')) else {
                continue;
            };
            if stem.len() != 16 {
                continue;
            }
            let Ok(key) = u64::from_str_radix(stem, 16) else {
                continue;
            };
            if !entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
                continue;
            }
            match ext {
                "mp3" => {
                    mp3.insert(key);
                }
                "opus" => {
                    opus.insert(key);
                }
                _ => {}
            }
        }
    }
    (mp3, opus)
}

fn speech_has_clip(speech: &Speech, text: &str, mp3: &HashSet<u64>, opus: &HashSet<u64>) -> bool {
    let set = if speech.local.is_some() { opus } else { mp3 };
    set.contains(&speech.key(text)) || set.contains(&speech.legacy_key(text))
}

fn resolve_clip_path(audio_dir: &Path, speech: &Speech, text: &str) -> Option<PathBuf> {
    let ext = speech.ext();
    let canonical = audio_dir.join(format!("{:016x}.{ext}", speech.key(text)));
    if canonical.is_file() {
        return Some(canonical);
    }
    let legacy = audio_dir.join(format!("{:016x}.{ext}", speech.legacy_key(text)));
    legacy.is_file().then_some(legacy)
}

fn has_native_for_spine(
    epub: &Epub,
    spine: usize,
    audio_dir: &Path,
    extra_native: &BTreeMap<usize, (PathBuf, Option<PathBuf>)>,
) -> Option<&'static str> {
    let spine_href = epub.spine.get(spine)?;
    if let Some(pars) = parse_smil_chapter(epub, spine_href)
        && pars.iter().any(|p| {
            p.audio_rel.to_ascii_lowercase().ends_with(".mp3") && epub.read(&p.audio_rel).is_some()
        })
    {
        return Some(native_source_label(Some(epub), true));
    }
    let local_mp3 = audio_dir.join("native").join(format!("{spine}.mp3"));
    if local_mp3.is_file() || extra_native.contains_key(&spine) {
        return Some(native_source_label(Some(epub), false));
    }
    None
}

/// Inspect cached audio availability across logical chapter groups (or individual
/// spines) for an audiobook export dialog.
pub fn scan_audiobook_sources(
    epub: &Epub,
    audio_dir: &Path,
    fallback_profiles: &[Speech],
    extra_native: &BTreeMap<usize, (PathBuf, Option<PathBuf>)>,
    chapter_groups: &[(String, Vec<usize>)],
) -> AudiobookScanResult {
    let (mp3_clips, opus_clips) = index_audio_dir_clips(audio_dir);
    let candidates = collect_candidate_profiles(audio_dir, None, fallback_profiles, None);
    let mut sheets = SheetCache::default();

    let mut native_ch_count = 0usize;
    let mut native_complete_count = 0usize;
    let mut native_display_label: Option<&'static str> = None;
    let mut prof_ch_counts = vec![0usize; candidates.len()];
    let mut prof_complete_counts = vec![0usize; candidates.len()];
    let mut chapters = Vec::with_capacity(chapter_groups.len());

    for (_, spines) in chapter_groups {
        let mut total_sentences = 0usize;
        let mut native_spines = 0usize;
        let mut ch_native_label: Option<&'static str> = None;
        let mut prof_hits = vec![0usize; candidates.len()];

        for &spine in spines {
            let Some(href) = epub.spine.get(spine) else {
                continue;
            };
            if let Some(lbl) = has_native_for_spine(epub, spine, audio_dir, extra_native) {
                native_spines += 1;
                ch_native_label.get_or_insert(lbl);
                native_display_label.get_or_insert(lbl);
            }
            if !candidates.is_empty() && (!mp3_clips.is_empty() || !opus_clips.is_empty()) {
                let chapter = tree::build(epub, href, &mut sheets);
                for range in sentences_from_chapter(&chapter) {
                    let text = sentence_text(&chapter.chars, &range);
                    total_sentences += 1;
                    for (pi, speech) in candidates.iter().enumerate() {
                        if speech_has_clip(speech, &text, &mp3_clips, &opus_clips) {
                            prof_hits[pi] += 1;
                        }
                    }
                }
            }
        }

        let has_native = native_spines > 0;
        if has_native {
            native_ch_count += 1;
            if native_spines == spines.len() && !spines.is_empty() {
                native_complete_count += 1;
            }
        }
        let mut chapter_profile_hits = Vec::new();
        for (pi, &hits) in prof_hits.iter().enumerate() {
            if hits > 0 {
                prof_ch_counts[pi] += 1;
                if total_sentences > 0 && hits == total_sentences {
                    prof_complete_counts[pi] += 1;
                }
                chapter_profile_hits.push((candidates[pi].profile_id(), hits));
            }
        }
        chapters.push(AudiobookChapterStatus {
            total_sentences,
            has_native,
            native_label: ch_native_label.map(str::to_owned),
            profile_hits: chapter_profile_hits,
        });
    }

    let mut voices = Vec::new();
    if native_ch_count > 0 {
        voices.push(AudiobookVoiceOption {
            profile_id: None,
            label: native_display_label
                .unwrap_or("Native narration")
                .to_owned(),
            format: AudiobookFormat::Mp3,
            chapters_with_audio: native_ch_count,
            complete_chapters: native_complete_count,
        });
    }
    for (pi, speech) in candidates.iter().enumerate() {
        if prof_ch_counts[pi] > 0 {
            let format = if speech.local.is_some() {
                AudiobookFormat::Opus
            } else {
                AudiobookFormat::Mp3
            };
            voices.push(AudiobookVoiceOption {
                profile_id: Some(speech.profile_id()),
                label: speech.label(),
                format,
                chapters_with_audio: prof_ch_counts[pi],
                complete_chapters: prof_complete_counts[pi],
            });
        }
    }

    AudiobookScanResult { voices, chapters }
}

/// Options controlling chapter selection, voice selection, and audio format for
/// [`export_audiobook`].
#[derive(Clone, Debug, Default)]
pub struct AudiobookExportOptions<'a> {
    pub preferred_profile_id: Option<&'a str>,
    /// Extra candidate speech profiles (e.g. current desktop/Android voice
    /// settings) checked even when `profiles/*.json` is absent.
    pub fallback_profiles: &'a [Speech],
    /// When `Some`, only export these spine indices (in book order).
    pub selected_spines: Option<&'a [usize]>,
    /// Optional logical chapter groupings `(title, spine_indices)` so
    /// multi-spine TOC chapters produce a single chapter marker.
    pub chapter_groups: Option<&'a [(String, Vec<usize>)]>,
    /// Restrict export to a specific audio format, or `None` to auto-detect
    /// (prefers MP3 when MP3/native audio is present, otherwise Opus).
    pub format: Option<AudiobookFormat>,
    /// When `true`, skip native/SMIL audio and export only the TTS profile.
    pub tts_only: bool,
    /// When `true` (and `preferred_profile_id` is `None`), export only native/SMIL audio.
    pub native_only: bool,
    /// The cover the user chose, in place of the book's own. `Some(None)`: none.
    pub cover: Option<Option<Vec<u8>>>,
}

/// Export cached MP3, Local Qwen3-TTS Opus, or native chapter narration for an
/// `Epub` as a chaptered audiobook (`.mp3` with ID3v2.3 `CHAP`/`CTOC` + cover
/// art, or `.opus` with VorbisComment chapters + cover art) and/or synchronized
/// `.srt` / `.vtt` subtitle tracks.
#[allow(clippy::too_many_arguments)]
pub fn export_audiobook(
    epub: &Epub,
    title: &str,
    traditional: bool,
    audio_dir: &Path,
    extra_native: &BTreeMap<usize, (PathBuf, Option<PathBuf>)>,
    options: &AudiobookExportOptions<'_>,
    dest_audio_path: Option<&Path>,
    dest_srt_path: Option<&Path>,
    dest_vtt_path: Option<&Path>,
) -> Result<AudiobookExportResult, String> {
    let chapter_count = epub.spine.len();
    if chapter_count == 0 {
        return Err("This book has no readable chapters to export.".to_owned());
    }
    let chapter_title = |spine: usize| -> String {
        epub.toc
            .iter()
            .find(|c| c.spine == spine)
            .map(|c| c.label.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Chapter {}", spine + 1))
    };

    // Build ordered chapter groups `(label, spines)` to export.
    let groups: Vec<(String, Vec<usize>)> = if let Some(custom) = options.chapter_groups {
        let mut seen_spines = HashSet::new();
        custom
            .iter()
            .filter_map(|(lbl, spines)| {
                let kept: Vec<usize> = spines
                    .iter()
                    .copied()
                    .filter(|&s| s < chapter_count && seen_spines.insert(s))
                    .collect();
                (!kept.is_empty()).then(|| {
                    let title = if lbl.trim().is_empty() {
                        chapter_title(kept[0])
                    } else {
                        lbl.clone()
                    };
                    (title, kept)
                })
            })
            .collect()
    } else if let Some(selected) = options.selected_spines {
        let wanted: HashSet<usize> = selected.iter().copied().collect();
        (0..chapter_count)
            .filter(|s| wanted.contains(s))
            .map(|s| (chapter_title(s), vec![s]))
            .collect()
    } else {
        (0..chapter_count)
            .map(|s| (chapter_title(s), vec![s]))
            .collect()
    };

    if groups.is_empty() {
        return Err("No chapters were selected to export.".to_owned());
    }

    let (mp3_clips, opus_clips) = index_audio_dir_clips(audio_dir);
    let candidates = collect_candidate_profiles(
        audio_dir,
        options.preferred_profile_id,
        options.fallback_profiles,
        options.format,
    );

    // Resolve the actual target format & best matching TTS speech profile across
    // the selected spines so a stale/empty `imported-voice.json` never causes a
    // false "no audio found" error.
    let mut sheets = SheetCache::default();
    let allow_native = !options.tts_only && options.format != Some(AudiobookFormat::Opus);
    let has_any_native = allow_native
        && groups
            .iter()
            .flat_map(|(_, ss)| ss.iter().copied())
            .any(|spine| has_native_for_spine(epub, spine, audio_dir, extra_native).is_some());

    let selected_speech: Option<Speech> = if options.native_only
        || candidates.is_empty()
        || (mp3_clips.is_empty() && opus_clips.is_empty())
    {
        None
    } else {
        // Count sentence hits per candidate profile across the selected spines.
        let mut hit_counts = vec![0usize; candidates.len()];
        for (_, spines) in &groups {
            for &spine in spines {
                let Some(href) = epub.spine.get(spine) else {
                    continue;
                };
                let chapter = tree::build(epub, href, &mut sheets);
                for range in sentences_from_chapter(&chapter) {
                    let text = sentence_text(&chapter.chars, &range);
                    for (pi, speech) in candidates.iter().enumerate() {
                        if speech_has_clip(speech, &text, &mp3_clips, &opus_clips) {
                            hit_counts[pi] += 1;
                        }
                    }
                }
            }
        }
        // If the user explicitly requested a profile and it has clips, honor it.
        if let Some(req) = options.preferred_profile_id
            && let Some(idx) = candidates.iter().position(|p| p.profile_id() == req)
            && hit_counts[idx] > 0
        {
            Some(candidates[idx].clone())
        } else {
            // If native MP3 exists and format is auto, prefer MP3 TTS profiles so
            // native + TTS chapters stay in one homogeneous MP3 stream.
            let prefer_mp3 = options.format == Some(AudiobookFormat::Mp3) || has_any_native;
            let best_in = |want_mp3: bool| -> Option<usize> {
                candidates
                    .iter()
                    .enumerate()
                    .filter(|&(i, s)| hit_counts[i] > 0 && (s.local.is_none() == want_mp3))
                    .max_by(|&(ia, _), &(ib, _)| {
                        hit_counts[ia].cmp(&hit_counts[ib]).then(ib.cmp(&ia))
                    })
                    .map(|(i, _)| i)
            };
            let chosen_idx = if prefer_mp3 {
                best_in(true).or_else(|| {
                    if options.format.is_none() && !has_any_native {
                        best_in(false)
                    } else {
                        None
                    }
                })
            } else if options.format == Some(AudiobookFormat::Opus) {
                best_in(false)
            } else {
                best_in(true).or_else(|| best_in(false))
            };
            chosen_idx.map(|i| candidates[i].clone())
        }
    };

    let active_format = match options.format {
        Some(f) => f,
        None => {
            if has_any_native || selected_speech.as_ref().is_some_and(|s| s.local.is_none()) {
                AudiobookFormat::Mp3
            } else if selected_speech.as_ref().is_some_and(|s| s.local.is_some()) {
                AudiobookFormat::Opus
            } else {
                AudiobookFormat::Mp3
            }
        }
    };

    let mut mp3_frames_out: Vec<u8> = Vec::new();
    let mut opus_packets_out: Vec<(Vec<u8>, u64)> = Vec::new();
    let mut opus_head_meta: Option<(u8, u16, u32, i16, u8)> = None;
    let mut opus_granule_48k: u64 = 0;

    let mut chapters_meta: Vec<(String, u64, u64)> = Vec::new();
    let mut cues: Vec<(u64, u64, String)> = Vec::new();
    let mut cur_ms: f64 = 0.0;

    for (group_title, spines) in &groups {
        let ch_start = cur_ms.round() as u64;
        let mut group_added = false;

        for &spine in spines {
            let Some(spine_href) = epub.spine.get(spine) else {
                continue;
            };
            let mut spine_added = false;

            if active_format == AudiobookFormat::Mp3 && !options.tts_only {
                // 1. EPUB 3 SMIL Media Overlay (supports both single-file and multi-file SMIL)
                if let Some(pars) = parse_smil_chapter(epub, spine_href) {
                    let mut unique_rels: Vec<String> = Vec::new();
                    for par in &pars {
                        if par.audio_rel.to_ascii_lowercase().ends_with(".mp3")
                            && !unique_rels.contains(&par.audio_rel)
                        {
                            unique_rels.push(par.audio_rel.clone());
                        }
                    }
                    if unique_rels.len() == 1 {
                        let rel = &unique_rels[0];
                        if let Some(bytes) = epub.read(rel) {
                            let frames = scan_mp3_frames(&bytes);
                            if !frames.is_empty() {
                                let total_dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                                let min_begin = pars.iter().map(|p| p.begin_ms).min().unwrap_or(0);
                                let max_end = pars
                                    .iter()
                                    .filter_map(|p| p.end_ms)
                                    .max()
                                    .unwrap_or(total_dur_ms.round() as u64);
                                // If this MP3 is shared across multiple chapters (only a sub-range
                                // is referenced), slice just this chapter's frames.
                                let slice_subrange = min_begin > 2_000
                                    || (max_end > min_begin
                                        && (max_end as f64) + 2_000.0 < total_dur_ms);
                                let spine_start_ms = cur_ms.round() as u64;
                                let (used_dur_ms, base_offset_ms) = if slice_subrange {
                                    let start_f = min_begin as f64;
                                    let end_f = max_end as f64;
                                    let mut dur = 0.0f64;
                                    let mut actual_start: Option<f64> = None;
                                    for f in &frames {
                                        let f_end = f.start_ms + f.duration_ms;
                                        if f_end > start_f && f.start_ms < end_f {
                                            if actual_start.is_none() {
                                                actual_start = Some(f.start_ms);
                                            }
                                            if dest_audio_path.is_some() {
                                                mp3_frames_out.extend_from_slice(
                                                    &bytes[f.offset..f.offset + f.len],
                                                );
                                            }
                                            dur += f.duration_ms;
                                        }
                                    }
                                    (dur, actual_start.unwrap_or(start_f).round() as u64)
                                } else {
                                    if dest_audio_path.is_some() {
                                        for f in &frames {
                                            mp3_frames_out.extend_from_slice(
                                                &bytes[f.offset..f.offset + f.len],
                                            );
                                        }
                                    }
                                    (total_dur_ms, 0u64)
                                };
                                if used_dur_ms > 0.0 {
                                    for par in &pars {
                                        if par.audio_rel != *rel {
                                            continue;
                                        }
                                        let text = par.elem_text.trim();
                                        let rel_begin = par.begin_ms.saturating_sub(base_offset_ms);
                                        let rel_end = par
                                            .end_ms
                                            .map(|e| e.saturating_sub(base_offset_ms))
                                            .unwrap_or(used_dur_ms.round() as u64);
                                        if !text.is_empty() && rel_end > rel_begin {
                                            cues.push((
                                                spine_start_ms + rel_begin,
                                                spine_start_ms + rel_end,
                                                text.to_owned(),
                                            ));
                                        }
                                    }
                                    cur_ms += used_dur_ms;
                                    spine_added = true;
                                }
                            }
                        }
                    } else if unique_rels.len() > 1 {
                        // Multi-file SMIL chapter (e.g. one MP3 per paragraph/sentence).
                        for rel in &unique_rels {
                            let Some(bytes) = epub.read(rel) else {
                                continue;
                            };
                            let frames = scan_mp3_frames(&bytes);
                            if frames.is_empty() {
                                continue;
                            }
                            let file_start_ms = cur_ms.round() as u64;
                            let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                            if dest_audio_path.is_some() {
                                for f in &frames {
                                    mp3_frames_out
                                        .extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                                }
                            }
                            for par in &pars {
                                if par.audio_rel != *rel {
                                    continue;
                                }
                                let text = par.elem_text.trim();
                                let end = par.end_ms.unwrap_or(dur_ms.round() as u64);
                                if !text.is_empty() && end > par.begin_ms {
                                    cues.push((
                                        file_start_ms + par.begin_ms,
                                        file_start_ms + end,
                                        text.to_owned(),
                                    ));
                                }
                            }
                            cur_ms += dur_ms;
                            spine_added = true;
                        }
                    }
                }

                // 2. Native DuChinese / imported `.hbook` chapter MP3 (+ optional `.crd` json)
                if !spine_added {
                    let native_dir = audio_dir.join("native");
                    let local_mp3 = native_dir.join(format!("{spine}.mp3"));
                    let local_crd = native_dir.join(format!("{spine}.json"));
                    let pair = if local_mp3.is_file() {
                        Some((local_mp3, local_crd.is_file().then_some(local_crd)))
                    } else {
                        extra_native.get(&spine).cloned()
                    };
                    if let Some((mp3_path, crd_path)) = pair
                        && let Ok(bytes) = fs::read(&mp3_path)
                    {
                        let frames = scan_mp3_frames(&bytes);
                        if !frames.is_empty() {
                            let spine_start_ms = cur_ms.round() as u64;
                            let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                            if dest_audio_path.is_some() {
                                for f in &frames {
                                    mp3_frames_out
                                        .extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                                }
                            }
                            if let Some(crd_p) = crd_path
                                && let Ok(crd_bytes) = fs::read(&crd_p)
                                && let Ok(crd) = Crd::parse(&crd_bytes)
                            {
                                let chapter = tree::build(epub, spine_href, &mut sheets);
                                let ranges = sentences_from_chapter(&chapter);
                                let sents: Vec<String> = ranges
                                    .iter()
                                    .map(|r| sentence_text(&chapter.chars, r))
                                    .collect();
                                let refs: Vec<&str> = sents.iter().map(String::as_str).collect();
                                if let Some(aligned) = align_duchinese_crd(
                                    &crd,
                                    traditional,
                                    &refs,
                                    Some(dur_ms.round() as u64),
                                ) {
                                    for item in aligned {
                                        let text = sents[item.sentence_idx].trim();
                                        let end = item.end_ms.unwrap_or(dur_ms.round() as u64);
                                        if !text.is_empty() && end > item.begin_ms {
                                            cues.push((
                                                spine_start_ms + item.begin_ms,
                                                spine_start_ms + end,
                                                text.to_owned(),
                                            ));
                                        }
                                    }
                                }
                            }
                            cur_ms += dur_ms;
                            spine_added = true;
                        }
                    }
                }
            }

            // 3. Cached per-sentence TTS clips (Azure MP3 or Local Qwen3-TTS Opus)
            if !spine_added
                && !options.native_only
                && let Some(ref speech) = selected_speech
                && speech.ext() == active_format.ext()
            {
                let chapter = tree::build(epub, spine_href, &mut sheets);
                for range in sentences_from_chapter(&chapter) {
                    let text = sentence_text(&chapter.chars, &range);
                    let Some(path) = resolve_clip_path(audio_dir, speech, &text) else {
                        continue;
                    };
                    let Ok(bytes) = fs::read(&path) else {
                        continue;
                    };
                    match active_format {
                        AudiobookFormat::Mp3 => {
                            let frames = scan_mp3_frames(&bytes);
                            if frames.is_empty() {
                                continue;
                            }
                            let clip_start = cur_ms.round() as u64;
                            let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                            if dest_audio_path.is_some() {
                                for f in &frames {
                                    mp3_frames_out
                                        .extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                                }
                            }
                            cur_ms += dur_ms;
                            let clip_end = cur_ms.round() as u64;
                            let clean = text.trim();
                            if !clean.is_empty() && clip_end > clip_start {
                                cues.push((clip_start, clip_end, clean.to_owned()));
                            }
                            spine_added = true;
                        }
                        AudiobookFormat::Opus => {
                            let Some(parsed) = parse_ogg_opus_clip(&bytes) else {
                                continue;
                            };
                            let first_pre_skip = match opus_head_meta {
                                Some((ch, ps, _, _, mf)) => {
                                    if parsed.channels != ch || parsed.mapping_family != mf {
                                        continue;
                                    }
                                    ps as u64
                                }
                                None => {
                                    opus_head_meta = Some((
                                        parsed.channels,
                                        parsed.pre_skip,
                                        parsed.input_sample_rate,
                                        parsed.output_gain,
                                        parsed.mapping_family,
                                    ));
                                    parsed.pre_skip as u64
                                }
                            };
                            let clip_start = cur_ms.round() as u64;
                            opus_granule_48k += parsed.total_samples_48k;
                            cur_ms = opus_granule_48k.saturating_sub(first_pre_skip) as f64 / 48.0;
                            if dest_audio_path.is_some() {
                                opus_packets_out.extend(parsed.packets);
                            }
                            let clip_end = cur_ms.round() as u64;
                            let clean = text.trim();
                            if !clean.is_empty() && clip_end > clip_start {
                                cues.push((clip_start, clip_end, clean.to_owned()));
                            }
                            spine_added = true;
                        }
                    }
                }
            }

            group_added |= spine_added;
        }

        if group_added {
            let ch_end = cur_ms.round() as u64;
            if ch_end > ch_start {
                chapters_meta.push((group_title.clone(), ch_start, ch_end));
            }
        }
    }

    if chapters_meta.is_empty() {
        if options.format == Some(AudiobookFormat::Mp3) && !opus_clips.is_empty() {
            return Err(
                "Only local Qwen3-TTS (.opus) clips were found for the selected chapters; export as .opus instead."
                    .to_owned(),
            );
        }
        return Err(
            "No cached or native chapter audio found for the selected chapters. Pre-generate audio in the Reader first."
                .to_owned(),
        );
    }

    let mut written_bytes = 0u64;
    if let Some(audio_path) = dest_audio_path {
        if let Some(parent) = audio_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create export folder: {e}"))?;
        }
        let cover = match &options.cover {
            Some(chosen) => chosen.clone(),
            None => epub.cover.as_deref().and_then(|c| epub.read(c)),
        };
        match active_format {
            AudiobookFormat::Mp3 => {
                if mp3_frames_out.is_empty() {
                    return Err("No valid MP3 audio frames found to write.".to_owned());
                }
                let header = build_id3v23_header(title, cover.as_deref(), &chapters_meta);
                let file = File::create(audio_path)
                    .map_err(|e| format!("Could not create audiobook MP3: {e}"))?;
                let mut writer = BufWriter::new(file);
                writer
                    .write_all(&header)
                    .map_err(|e| format!("Could not write ID3 header: {e}"))?;
                writer
                    .write_all(&mp3_frames_out)
                    .map_err(|e| format!("Could not write MP3 audio frames: {e}"))?;
                writer
                    .flush()
                    .map_err(|e| format!("Could not flush audiobook MP3: {e}"))?;
                written_bytes = (header.len() + mp3_frames_out.len()) as u64;
            }
            AudiobookFormat::Opus => {
                let Some((channels, pre_skip, input_sr, gain, mapping)) = opus_head_meta else {
                    return Err("No valid Opus audio packets found to write.".to_owned());
                };
                if opus_packets_out.is_empty() {
                    return Err("No valid Opus audio packets found to write.".to_owned());
                }
                let file = File::create(audio_path)
                    .map_err(|e| format!("Could not create audiobook Opus: {e}"))?;
                let writer = BufWriter::new(file);
                written_bytes = write_ogg_opus_audiobook(
                    writer,
                    channels,
                    pre_skip,
                    input_sr,
                    gain,
                    mapping,
                    title,
                    cover.as_deref(),
                    &chapters_meta,
                    &opus_packets_out,
                )?;
            }
        }
    }

    if let Some(srt_path) = dest_srt_path {
        if let Some(parent) = srt_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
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
        fs::write(srt_path, srt.as_bytes())
            .map_err(|e| format!("Could not write .srt subtitles: {e}"))?;
        if written_bytes == 0 {
            written_bytes = srt.len() as u64;
        }
    }

    if let Some(vtt_path) = dest_vtt_path {
        if let Some(parent) = vtt_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let mut vtt = String::from("WEBVTT\n\n");
        for (start, end, text) in &cues {
            vtt.push_str(&format!(
                "{} --> {}\n{}\n\n",
                format_srt_time(*start, false),
                format_srt_time(*end, false),
                text
            ));
        }
        fs::write(vtt_path, vtt.as_bytes())
            .map_err(|e| format!("Could not write .vtt subtitles: {e}"))?;
        if written_bytes == 0 {
            written_bytes = vtt.len() as u64;
        }
    }

    Ok(AudiobookExportResult {
        chapters: chapters_meta.len() as u32,
        cues: cues.len() as u32,
        duration_ms: cur_ms.round() as u64,
        bytes: written_bytes,
        format: active_format,
    })
}

/// Export cached MP3 or native chapter narration for an `Epub` as a chaptered MP3
/// audiobook (ID3v2.3 `CHAP`/`CTOC` + embedded cover art) and/or synchronized
/// `.srt` / `.vtt` subtitle tracks.
#[allow(clippy::too_many_arguments)]
pub fn export_audiobook_mp3(
    epub: &Epub,
    title: &str,
    traditional: bool,
    audio_dir: &Path,
    preferred_profile_id: Option<&str>,
    extra_native: &BTreeMap<usize, (PathBuf, Option<PathBuf>)>,
    dest_mp3_path: Option<&Path>,
    dest_srt_path: Option<&Path>,
    dest_vtt_path: Option<&Path>,
) -> Result<AudiobookExportResult, String> {
    let options = AudiobookExportOptions {
        preferred_profile_id,
        format: dest_mp3_path.map(|_| AudiobookFormat::Mp3),
        ..Default::default()
    };
    export_audiobook(
        epub,
        title,
        traditional,
        audio_dir,
        extra_native,
        &options,
        dest_mp3_path,
        dest_srt_path,
        dest_vtt_path,
    )
}

// ---------------------------------------------------------------------------
// Acoustic quiet-cut cue snapping & Shared Sleep Timer
// ---------------------------------------------------------------------------

/// Find the quietest sample index in `[approx - 50ms, approx]` so random-access
/// jumps (e.g. DuChinese `.crd` cues) land in the pause just before a sentence's
/// first syllable rather than cutting into the syllable itself.
pub fn quiet_cut_before(pcm: &[f32], approx: usize, rate: u32) -> usize {
    let hi = approx.min(pcm.len());
    let lookback = ((rate as usize) * 50 / 1000).max(1);
    let win = ((rate as usize) * 4 / 1000).max(16);
    let lo = hi.saturating_sub(lookback);
    if hi.saturating_sub(lo) <= win {
        return hi;
    }
    let mut best_i = hi;
    let mut best_e = f32::INFINITY;
    let step = (win / 2).max(1);
    let mut p = lo;
    while p + win <= hi {
        let e: f32 = pcm[p..p + win].iter().map(|s| s * s).sum();
        // Prefer the latest quiet point (closest to speech onset) on near-ties.
        if e <= best_e {
            best_e = e;
            best_i = p + win / 2;
        }
        p += step;
    }
    best_i.min(hi)
}

/// Convenience millisecond wrapper over [`quiet_cut_before`] for Media3 / cue snapping.
pub fn quiet_cut_before_ms(pcm: &[f32], approx_ms: u64, rate: u32) -> u64 {
    if rate == 0 || pcm.is_empty() {
        return approx_ms;
    }
    let approx_sample = ((approx_ms as u128) * (rate as u128) / 1000) as usize;
    let snapped = quiet_cut_before(pcm, approx_sample, rate);
    ((snapped as u128) * 1000 / (rate as u128)) as u64
}

/// Duration (ms) of the gentle linear fade-out at sleep timer expiry.
pub const SLEEP_TIMER_FADE_MS: u64 = 10_000;
/// Standard sleep timer minute presets shared by Desktop and Android.
pub const SLEEP_TIMER_PRESET_MINUTES: &[u32] = &[15, 30, 45, 60];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SleepTimerPreset {
    #[default]
    Off,
    /// Countdown timer in minutes (`1..=180`).
    Minutes(u32),
    /// Pause automatically once the current chapter finishes.
    EndOfChapter,
}

impl SleepTimerPreset {
    pub fn clamped(self) -> Self {
        match self {
            Self::Off => Self::Off,
            Self::Minutes(m) => Self::Minutes(m.clamp(1, 180)),
            Self::EndOfChapter => Self::EndOfChapter,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Off => "Off".to_owned(),
            Self::Minutes(m) => format!("{m} min"),
            Self::EndOfChapter => "End of chapter".to_owned(),
        }
    }
}

/// Platform-independent runtime state of a Read Aloud sleep timer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SleepTimerState {
    pub preset: SleepTimerPreset,
    pub expires_at_ms: Option<u64>,
}

impl SleepTimerState {
    pub fn arm(preset: SleepTimerPreset, now_ms: u64) -> Self {
        let preset = preset.clamped();
        let expires_at_ms = match preset {
            SleepTimerPreset::Off | SleepTimerPreset::EndOfChapter => None,
            SleepTimerPreset::Minutes(m) => Some(now_ms.saturating_add(u64::from(m) * 60_000)),
        };
        Self {
            preset,
            expires_at_ms,
        }
    }

    pub fn is_active(&self) -> bool {
        self.preset != SleepTimerPreset::Off
    }

    pub fn is_end_of_chapter(&self) -> bool {
        self.preset == SleepTimerPreset::EndOfChapter
    }

    pub fn remaining_ms(&self, now_ms: u64) -> Option<u64> {
        self.expires_at_ms.map(|exp| exp.saturating_sub(now_ms))
    }

    pub fn remaining_secs(&self, now_ms: u64) -> Option<u32> {
        self.remaining_ms(now_ms).map(|ms| ms.div_ceil(1000) as u32)
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms.is_some_and(|exp| now_ms >= exp)
    }

    /// Linear volume multiplier (`1.0` normally, ramping linearly to `0.0` over
    /// the final [`SLEEP_TIMER_FADE_MS`] milliseconds before expiry).
    pub fn fade_gain(&self, now_ms: u64) -> f32 {
        let Some(rem) = self.remaining_ms(now_ms) else {
            return 1.0;
        };
        if rem == 0 {
            0.0
        } else if rem < SLEEP_TIMER_FADE_MS {
            (rem as f32 / SLEEP_TIMER_FADE_MS as f32).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// Compact countdown label for mini-bar & media notification badges.
    pub fn badge_label(&self, now_ms: u64) -> Option<String> {
        match self.preset {
            SleepTimerPreset::Off => None,
            SleepTimerPreset::EndOfChapter => Some("End of ch.".to_owned()),
            SleepTimerPreset::Minutes(_) => {
                let secs = self.remaining_secs(now_ms).unwrap_or(0);
                let mins = secs / 60;
                let rem = secs % 60;
                Some(format!("{mins}:{rem:02}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_settings_and_speech_keys_include_japanese_and_defaults() {
        let mut ls = LocalSettings::default();
        assert_eq!(ls.seed, 0);
        assert_eq!(ls.chunk_chars, 200);
        assert_eq!(ls.parallel, 4);
        assert!(!ls.key_text().ends_with("|korean"));
        assert!(!ls.key_text().ends_with("|japanese"));

        ls.japanese = true;
        assert!(ls.key_text().ends_with("|japanese"));
        let speech = Speech::local(ls.clone());
        assert_eq!(speech.ext(), "opus");
        assert_eq!(
            speech.key("こんにちは"),
            local_clip_hash(&ls.key_text(), "こんにちは")
        );

        let az = Speech::azure("ja-JP-NanamiNeural", 10);
        assert_eq!(az.ext(), "mp3");
        assert_eq!(
            az.key("こんにちは"),
            azure_clip_hash("ja-JP-NanamiNeural", 10, "こんにちは")
        );
    }

    #[test]
    fn azure_ssml_handles_regional_locales_and_control_chars() {
        let s = azure_ssml("你好\x07<b>&'", "zh-CN-henan-YundengNeural", 0);
        assert!(s.contains("xmlns='http://www.w3.org/2001/10/synthesis'"));
        assert!(s.contains("xml:lang='zh-CN-henan'"));
        assert!(s.contains("你好 &lt;b&gt;&amp;&apos;"));

        let ja = azure_ssml("こんにちは", "ja-JP-NanamiNeural", -15);
        assert!(ja.contains("xml:lang='ja-JP'"));
        assert!(ja.contains("<prosody rate='-15%'>こんにちは</prosody>"));
    }

    #[test]
    fn azure_voices_filter_includes_zh_ko_ja() {
        let all = default_azure_voices();
        assert!(
            available_azure_voices_for(all.clone(), Lang::Ja)
                .iter()
                .any(|v| v.short_name == "ja-JP-NanamiNeural")
        );
        let cjk = available_azure_voices_all_cjk(all);
        assert!(cjk.iter().any(|v| v.is_chinese()));
        assert!(cjk.iter().any(|v| v.is_korean()));
        assert!(cjk.iter().any(|v| v.is_japanese()));
    }

    #[test]
    fn smil_time_and_sentence_matching() {
        assert_eq!(parse_smil_time_ms("npt=1:02.5s"), Some(62_500));
        assert_eq!(parse_smil_time_ms("450ms"), Some(450));
        assert_eq!(parse_smil_time_ms("-1s"), None);

        let clips = [
            TimedSentenceSpan {
                start: 0,
                end: 1000,
                text: "第一句。",
            },
            TimedSentenceSpan {
                start: 1000,
                end: 2000,
                text: "第二句前半，",
            },
            TimedSentenceSpan {
                start: 2000,
                end: 3200,
                text: "第二句后半。",
            },
        ];
        assert_eq!(
            match_sentence_in_native_clips(&clips, "第一句。"),
            Some((0, 1000))
        );
        assert_eq!(
            match_sentence_in_native_clips(&clips, "第二句前半，第二句后半。"),
            Some((1000, 3200))
        );
    }

    #[test]
    fn mp3_frame_scanner_and_srt_format() {
        // MPEG-2 Layer III, 48 kbps, 24000 Hz, no padding: frame_len = 72*48000/24000 = 144 bytes, 24.0 ms
        let mut frame = vec![0u8; 144];
        frame[0] = 0xFF;
        frame[1] = 0xF3; // MPEG2 (10), Layer III (01), no CRC (1)
        frame[2] = 0x64; // bitrate idx 6 (48 kbps), sr idx 1 (24000 Hz), pad 0
        frame[3] = 0xC0;
        let mut two = Vec::new();
        two.extend_from_slice(&frame);
        two.extend_from_slice(&frame);
        let frames = scan_mp3_frames(&two);
        assert_eq!(frames.len(), 2);
        assert_eq!(mp3_duration_ms(&two), 48);
        assert_eq!(format_srt_time(3_661_234, true), "01:01:01,234");
        assert_eq!(format_srt_time(3_661_234, false), "01:01:01.234");
    }

    #[test]
    fn sanitize_export_stem_removes_illegal_chars() {
        assert_eq!(
            sanitize_export_stem("Book 1: The/Beginning? *Vol. 2*... "),
            "Book 1_ The_Beginning_ _Vol. 2_"
        );
        assert_eq!(sanitize_export_stem("///:::"), "audiobook");
        assert_eq!(sanitize_export_stem("三体"), "三体");
    }

    fn make_test_ogg_opus_clip(num_frames: usize) -> Vec<u8> {
        // Minimal valid 20ms mono SILK Opus packet: TOC byte 0x08 (config=1 -> 20ms, code=0 -> 1 frame)
        let pkt = vec![0x08u8, 0x01, 0x02, 0x03];
        let packets: Vec<(Vec<u8>, u64)> = (0..num_frames).map(|_| (pkt.clone(), 960u64)).collect();
        let mut out = Vec::new();
        write_ogg_opus_audiobook(&mut out, 1, 312, 24_000, 0, 0, "", None, &[], &packets).unwrap();
        out
    }

    fn make_test_mp3_clip(num_frames: usize) -> Vec<u8> {
        let mut frame = vec![0u8; 144];
        frame[0] = 0xFF;
        frame[1] = 0xF3;
        frame[2] = 0x64;
        frame[3] = 0xC0;
        let mut out = Vec::with_capacity(144 * num_frames);
        for _ in 0..num_frames {
            out.extend_from_slice(&frame);
        }
        out
    }

    #[test]
    fn ogg_opus_stitch_writes_chapters_and_cover_and_parses_back() {
        let clip1 = make_test_ogg_opus_clip(5); // 100 ms
        let clip2 = make_test_ogg_opus_clip(10); // 200 ms
        let p1 = parse_ogg_opus_clip(&clip1).expect("parse clip1");
        let p2 = parse_ogg_opus_clip(&clip2).expect("parse clip2");
        assert_eq!(p1.packets.len(), 5);
        assert_eq!(p1.total_samples_48k, 5 * 960);
        assert_eq!(p2.packets.len(), 10);

        let mut all = Vec::new();
        all.extend(p1.packets);
        all.extend(p2.packets);
        let fake_png = b"\x89PNG\r\n\x1a\nfake-cover";
        let chapters = vec![
            ("Chapter One".to_owned(), 0, 94),
            ("Chapter Two".to_owned(), 94, 294),
        ];
        let mut out = Vec::new();
        write_ogg_opus_audiobook(
            &mut out,
            1,
            312,
            24_000,
            0,
            0,
            "My Book",
            Some(fake_png),
            &chapters,
            &all,
        )
        .unwrap();

        assert!(out.starts_with(b"OggS"));
        let raw_str = String::from_utf8_lossy(&out);
        assert!(raw_str.contains("TITLE=My Book"));
        assert!(raw_str.contains("CHAPTER001=00:00:00.000"));
        assert!(raw_str.contains("CHAPTER001NAME=Chapter One"));
        assert!(raw_str.contains("CHAPTER002=00:00:00.094"));
        assert!(raw_str.contains("CHAPTER002NAME=Chapter Two"));
        assert!(raw_str.contains("METADATA_BLOCK_PICTURE="));

        let reparsed = parse_ogg_opus_clip(&out).expect("reparse stitched opus");
        assert_eq!(reparsed.packets.len(), 15);
        assert_eq!(reparsed.total_samples_48k, 15 * 960);
    }

    #[test]
    fn export_audiobook_filters_chapters_handles_fallback_profile_and_opus_and_english() {
        let dir = std::env::temp_dir().join(format!(
            "hanstat-ab-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let audio_dir = dir.join("audio");
        fs::create_dir_all(&audio_dir).unwrap();

        // Multi-chapter English TXT book -> Epub::open
        let txt = "Chapter 1\n\nDr. Smith arrived early. He opened the door.\n\nChapter 2\n\nThe room was quiet.\n";
        let txt_path = dir.join("english_story.txt");
        fs::write(&txt_path, txt.as_bytes()).unwrap();
        let epub = Epub::open(
            &txt_path,
            hanstat_reading_core::extract::EncodingChoice::Auto,
            hanstat_reading_core::extract::LanguageChoice::English,
        )
        .unwrap();
        assert!(
            epub.spine.len() >= 2,
            "expected >= 2 spines, got {}",
            epub.spine.len()
        );

        // Verify `sentences_from_chapter` matches `split_spoken_sentences` for English!
        let mut sheets = SheetCache::default();
        let ch0 = tree::build(&epub, &epub.spine[0], &mut sheets);
        let sents0: Vec<String> = sentences_from_chapter(&ch0)
            .iter()
            .map(|r| sentence_text(&ch0.chars, r))
            .collect();
        assert!(
            sents0.iter().any(|s| s == "Dr. Smith arrived early."),
            "Dr. should not split sentence: {sents0:?}"
        );

        let ch1 = tree::build(&epub, &epub.spine[1], &mut sheets);
        let sents1: Vec<String> = sentences_from_chapter(&ch1)
            .iter()
            .map(|r| sentence_text(&ch1.chars, r))
            .collect();

        // 1) Legacy Azure MP3 cache WITHOUT profiles/*.json (relies on fallback_profiles!)
        let az = Speech::azure("en-US-AvaMultilingualNeural", 0);
        let mp3_bytes = make_test_mp3_clip(4);
        for s in sents0.iter().chain(sents1.iter()) {
            fs::write(audio_dir.join(az.clip_filename(s)), &mp3_bytes).unwrap();
        }

        // Export ONLY spine 1 (chapter 2) using fallback_profiles!
        let out_mp3 = dir.join("ch2.mp3");
        let out_srt = dir.join("ch2.srt");
        let opts = AudiobookExportOptions {
            preferred_profile_id: Some(&az.profile_id()),
            fallback_profiles: std::slice::from_ref(&az),
            selected_spines: Some(&[1]),
            format: Some(AudiobookFormat::Mp3),
            ..Default::default()
        };
        let res = export_audiobook(
            &epub,
            "English Story",
            false,
            &audio_dir,
            &BTreeMap::new(),
            &opts,
            Some(&out_mp3),
            Some(&out_srt),
            None,
        )
        .expect("fallback Azure MP3 export for selected chapter");
        assert_eq!(res.format, AudiobookFormat::Mp3);
        assert_eq!(res.chapters, 1);
        assert!(out_mp3.is_file() && out_mp3.metadata().unwrap().len() > 0);
        let srt_text = fs::read_to_string(&out_srt).unwrap();
        assert!(srt_text.contains("The room was quiet."));
        assert!(!srt_text.contains("Dr. Smith"));

        // 2) Local Qwen3-TTS Opus cache (auto-detected & exported as .opus + .srt)
        let opus_dir = dir.join("audio_opus");
        fs::create_dir_all(&opus_dir).unwrap();
        let ls = LocalSettings {
            lang: Some(Lang::En),
            ..Default::default()
        };
        let local_speech = Speech::local(ls);
        save_speech_profile(&opus_dir, &local_speech, true, true).unwrap();
        let opus_bytes = make_test_ogg_opus_clip(5);
        for s in &sents0 {
            fs::write(opus_dir.join(local_speech.clip_filename(s)), &opus_bytes).unwrap();
        }

        let groups: Vec<(String, Vec<usize>)> = epub
            .spine
            .iter()
            .enumerate()
            .map(|(i, _)| (format!("Ch {}", i + 1), vec![i]))
            .collect();
        let scan = scan_audiobook_sources(&epub, &opus_dir, &[], &BTreeMap::new(), &groups);
        assert_eq!(scan.voices.len(), 1);
        assert_eq!(scan.voices[0].format, AudiobookFormat::Opus);
        assert_eq!(scan.voices[0].chapters_with_audio, 1);
        assert_eq!(scan.chapters[0].profile_hits.len(), 1);
        assert!(scan.chapters[1].profile_hits.is_empty());

        let out_opus = dir.join("ch1.opus");
        let out_vtt = dir.join("ch1.vtt");
        let opus_opts = AudiobookExportOptions {
            chapter_groups: Some(&groups[..1]),
            ..Default::default()
        };
        let res_opus = export_audiobook(
            &epub,
            "English Story",
            false,
            &opus_dir,
            &BTreeMap::new(),
            &opus_opts,
            Some(&out_opus),
            None,
            Some(&out_vtt),
        )
        .expect("local Opus audiobook export");
        assert_eq!(res_opus.format, AudiobookFormat::Opus);
        assert_eq!(res_opus.chapters, 1);
        assert!(out_opus.is_file());
        let reparsed = parse_ogg_opus_clip(&fs::read(&out_opus).unwrap()).expect("valid opus");
        assert!(reparsed.packets.len() >= 5);
        let vtt_text = fs::read_to_string(&out_vtt).unwrap();
        assert!(vtt_text.contains("Dr. Smith arrived early."));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quiet_cut_before_snaps_to_silent_pause_before_onset() {
        let rate = 24_000u32;
        // 100ms total: 0..60ms loud, 60..75ms silent gap, 75..100ms loud onset.
        let n = (rate as usize) / 10;
        let mut pcm = vec![0.4f32; n];
        let gap_start = (rate as usize) * 60 / 1000;
        let gap_end = (rate as usize) * 75 / 1000;
        for s in &mut pcm[gap_start..gap_end] {
            *s = 0.0;
        }
        let approx = (rate as usize) * 85 / 1000;
        let cut = quiet_cut_before(&pcm, approx, rate);
        assert!(
            (gap_start..=gap_end).contains(&cut),
            "expected cut inside [{gap_start}, {gap_end}], got {cut}"
        );
        let cut_ms = quiet_cut_before_ms(&pcm, 85, rate);
        assert!((60..=75).contains(&cut_ms), "cut_ms={cut_ms}");
    }

    #[test]
    fn sleep_timer_countdown_fade_and_end_of_chapter() {
        let off = SleepTimerState::arm(SleepTimerPreset::Off, 1_000);
        assert!(!off.is_active());
        assert_eq!(off.fade_gain(1_000), 1.0);
        assert_eq!(off.badge_label(1_000), None);

        let eoc = SleepTimerState::arm(SleepTimerPreset::EndOfChapter, 1_000);
        assert!(eoc.is_active());
        assert!(eoc.is_end_of_chapter());
        assert!(!eoc.is_expired(999_999));
        assert_eq!(eoc.badge_label(1_000).as_deref(), Some("End of ch."));

        // Clamping: 0 -> 1 min, 500 -> 180 min
        assert_eq!(
            SleepTimerPreset::Minutes(0).clamped(),
            SleepTimerPreset::Minutes(1)
        );
        assert_eq!(
            SleepTimerPreset::Minutes(500).clamped(),
            SleepTimerPreset::Minutes(180)
        );

        let t = SleepTimerState::arm(SleepTimerPreset::Minutes(15), 10_000);
        assert_eq!(t.remaining_secs(10_000), Some(900));
        assert_eq!(t.badge_label(10_000).as_deref(), Some("15:00"));
        assert!((t.fade_gain(10_000) - 1.0).abs() < 1e-6);

        // 5 seconds left -> 0.5 gain
        let exp = t.expires_at_ms.unwrap();
        assert!((t.fade_gain(exp - 5_000) - 0.5).abs() < 1e-4);
        assert_eq!(t.badge_label(exp - 5_000).as_deref(), Some("0:05"));
        assert!(!t.is_expired(exp - 1));
        assert!(t.is_expired(exp));
        assert_eq!(t.fade_gain(exp), 0.0);
    }

    #[test]
    fn voice_is_found_between_silences() {
        let mut x = vec![0.0f32; 100];
        x[20] = 0.3;
        x[70] = -0.2;
        x[90] = 0.001;
        let voiced = voiced_range(&x);
        assert_eq!(voiced, 20..71);
        assert_eq!(voiced_range(&[0.0; 5]), 0..5);
        assert_eq!(voiced_range(&[]), 0..0);

        assert_eq!(voice_fraction(5, &voiced), 0.0);
        assert!((voice_fraction(45, &voiced) - 25.0 / 51.0).abs() < 1e-6);
        assert_eq!(voice_fraction(99, &voiced), 1.0);
        assert_eq!(voice_fraction(3, &(0..0)), 0.0);
    }

    #[test]
    fn the_voice_reaches_each_character_in_turn() {
        for s in [
            "对比之下，风月无双更显得全方位无短板，剧粉对这部爆剧念念不忘。",
            "“你好，”他说：“走吧。”",
            "The quick brown fox (as they say) jumps over the lazy dog.",
        ] {
            assert_eq!(spoken_byte(s, 0.0), s.find(takes_time).unwrap());
            let last = s.rfind(takes_time).unwrap();
            assert_eq!(spoken_byte(s, 1.0), last);
            // A page starting at any character is turned to when the voice
            // gets there, and not before.
            for (at, _) in s.char_indices().skip(1).filter(|&(i, _)| i <= last) {
                let f = spoken_fraction(s, at);
                assert!(spoken_byte(s, f) >= at, "{s:?} at {at}");
                if f > 0.0 {
                    assert!(spoken_byte(s, f - 0.01) < at, "{s:?} at {at}");
                }
            }
        }
        assert_eq!(spoken_byte("", 0.5), 0);
        assert_eq!(spoken_byte("“”", 0.5), 0);
        assert_eq!(spoken_fraction("“”", 3), 0.0);
    }

    #[test]
    fn audio_moves_to_the_new_file_of_a_book() {
        let home = std::env::temp_dir().join(format!("yedu-moved-{}", std::process::id()));
        let (from, to) = (home.join("old"), home.join("new"));
        let put = |path: PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put(from.join("clip.opus"), "clip");
        put(from.join("both.opus"), "old");
        put(to.join("both.opus"), "new");
        put(from.join("profiles/a.json"), "{}");
        for spine in 0..3 {
            put(from.join(format!("native/{spine}.mp3")), &spine.to_string());
        }
        // The first chapter changed, and one was put before the others.
        move_book_audio(&from, &to, |spine| (spine > 0).then_some(spine + 1)).unwrap();
        assert!(!from.exists());
        let read = |name: &str| fs::read_to_string(to.join(name)).ok();
        assert_eq!(read("clip.opus").as_deref(), Some("clip"));
        assert_eq!(read("both.opus").as_deref(), Some("new"));
        assert!(read("profiles/a.json").is_some());
        assert_eq!(read("native/2.mp3").as_deref(), Some("1"));
        assert_eq!(read("native/3.mp3").as_deref(), Some("2"));
        assert_eq!(fs::read_dir(to.join("native")).unwrap().count(), 2);
        move_book_audio(&from, &to, Some).unwrap();
        fs::remove_dir_all(home).unwrap();
    }
}

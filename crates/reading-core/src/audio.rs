//! Platform-independent audio, TTS profile/keying, pure Azure SSML/voice helpers,
//! streaming `.hbook` package inspect/import/export, native narration (EPUB 3 SMIL
//! + DuChinese `.crd`), Anki sentence audio matching, and pure-Rust MP3 frame
//!   scanning / lossless clip slicing / chaptered MP3 + SRT/VTT audiobook export.

use crate::catalogues::duchinese::{self, Crd};
use crate::chars::is_han;
use crate::epub::{self, Epub};
use crate::lan;
use crate::lang::Lang;
use crate::models::sha256_file;
use crate::tree::{self, Chapter, SheetCache};
use crate::tts_split;
use crate::xxh64::xxh64;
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
        if self.japanese {
            key.push_str("|japanese");
        } else if self.korean {
            key.push_str("|korean");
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
    let mut out = tts_split::split_sentences_chars(&ch.chars, ch.lang.is_ko());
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
        _ => 4,
    }
}

/// Filter Azure voices for Chinese (and optionally Korean), neural GA only.
pub fn available_azure_voices(all: Vec<AzureVoice>, include_korean: bool) -> Vec<AzureVoice> {
    let mut v: Vec<AzureVoice> = all
        .into_iter()
        .filter(|v| {
            (v.locale_name.starts_with("Chinese") || (include_korean && v.is_korean()))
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

/// Filter Azure voices for a single language (`Zh`, `Ko`, `Ja`), neural GA only.
pub fn available_azure_voices_for(all: Vec<AzureVoice>, lang: Lang) -> Vec<AzureVoice> {
    let mut v: Vec<AzureVoice> = all
        .into_iter()
        .filter(|v| {
            let lang_ok = match lang {
                Lang::Zh => v.locale_name.starts_with("Chinese"),
                Lang::Ko => v.is_korean(),
                Lang::Ja => v.is_japanese(),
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

/// Filter Azure voices for all three supported book languages (Chinese, Korean, Japanese), neural GA only.
pub fn available_azure_voices_all_cjk(all: Vec<AzureVoice>) -> Vec<AzureVoice> {
    let mut v: Vec<AzureVoice> = all
        .into_iter()
        .filter(|v| {
            (v.locale_name.starts_with("Chinese") || v.is_korean() || v.is_japanese())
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

#[derive(Clone, Debug)]
pub struct AudiobookExportResult {
    pub chapters: u32,
    pub cues: u32,
    pub duration_ms: u64,
    pub bytes: u64,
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
    let chapter_count = epub.spine.len();
    let chapter_title = |spine: usize| -> String {
        epub.toc
            .iter()
            .find(|c| c.spine == spine)
            .map(|c| c.label.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Chapter {}", spine + 1))
    };

    let active_speech = resolve_active_profile(audio_dir, preferred_profile_id);
    let mut sheets = SheetCache::default();
    let mut audio_frames: Vec<u8> = Vec::new();
    let mut chapters_meta: Vec<(String, u64, u64)> = Vec::new();
    let mut cues: Vec<(u64, u64, String)> = Vec::new();
    let mut cur_ms: f64 = 0.0;

    for (spine, spine_href) in epub.spine.iter().enumerate() {
        let ch_start = cur_ms.round() as u64;
        let mut ch_added = false;

        // 1. EPUB 3 SMIL Media Overlay
        if let Some(pars) = parse_smil_chapter(epub, spine_href)
            && let Some(first_rel) = pars.first().map(|p| p.audio_rel.as_str())
            && first_rel.to_ascii_lowercase().ends_with(".mp3")
            && let Some(bytes) = epub.read(first_rel)
        {
            let frames = scan_mp3_frames(&bytes);
            if !frames.is_empty() {
                let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                if dest_mp3_path.is_some() {
                    for f in &frames {
                        audio_frames.extend_from_slice(&bytes[f.offset..f.offset + f.len]);
                    }
                }
                for par in &pars {
                    if par.audio_rel != first_rel {
                        continue;
                    }
                    let text = par.elem_text.trim();
                    let end = par.end_ms.unwrap_or(dur_ms.round() as u64);
                    if !text.is_empty() && end > par.begin_ms {
                        cues.push((ch_start + par.begin_ms, ch_start + end, text.to_owned()));
                    }
                }
                cur_ms += dur_ms;
                ch_added = true;
            }
        }

        // 2. Native DuChinese / imported `.hbook` chapter MP3 (+ optional `.crd` json)
        if !ch_added {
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
                    let dur_ms: f64 = frames.iter().map(|f| f.duration_ms).sum();
                    if dest_mp3_path.is_some() {
                        for f in &frames {
                            audio_frames.extend_from_slice(&bytes[f.offset..f.offset + f.len]);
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
                                        ch_start + item.begin_ms,
                                        ch_start + end,
                                        text.to_owned(),
                                    ));
                                }
                            }
                        }
                    }
                    cur_ms += dur_ms;
                    ch_added = true;
                }
            }
        }

        // 3. Cached per-sentence MP3 clips for the active speech profile
        if !ch_added
            && let Some(ref speech) = active_speech
            && speech.ext() == "mp3"
        {
            let chapter = tree::build(epub, spine_href, &mut sheets);
            for range in sentences_from_chapter(&chapter) {
                let text = sentence_text(&chapter.chars, &range);
                let canonical = audio_dir.join(format!("{:016x}.mp3", speech.key(&text)));
                let path = if canonical.is_file() {
                    canonical
                } else {
                    let legacy = audio_dir.join(format!("{:016x}.mp3", speech.legacy_key(&text)));
                    if legacy.is_file() {
                        legacy
                    } else {
                        continue;
                    }
                };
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
                let clean = text.trim();
                if !clean.is_empty() && clip_end > clip_start {
                    cues.push((clip_start, clip_end, clean.to_owned()));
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

    if chapter_count == 0 || chapters_meta.is_empty() {
        return Err("No cached MP3 or native chapter audio found to export.".to_owned());
    }

    let mut written_bytes = 0u64;
    if let Some(mp3_path) = dest_mp3_path {
        if let Some(parent) = mp3_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let cover = epub.cover.as_deref().and_then(|c| epub.read(c));
        let header = build_id3v23_header(title, cover.as_deref(), &chapters_meta);
        let file =
            File::create(mp3_path).map_err(|e| format!("Could not create audiobook MP3: {e}"))?;
        let mut writer = BufWriter::new(file);
        writer
            .write_all(&header)
            .map_err(|e| format!("Could not write ID3 header: {e}"))?;
        writer
            .write_all(&audio_frames)
            .map_err(|e| format!("Could not write MP3 audio frames: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("Could not flush audiobook MP3: {e}"))?;
        written_bytes = (header.len() + audio_frames.len()) as u64;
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
    })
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
}

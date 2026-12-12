//! Real Read Aloud (TTS) playback engine for the GPUI Reader:
//! - Reads the user's encrypted Azure Speech key via `hanstat::secret::Slot`
//!   (same DPAPI / Keychain / Secret Service slot as legacy hanstat) and
//!   persisted voice/region preferences from `tts.json`.
//! - Synthesizes paragraphs via Azure AI Speech REST (`24kHz mono MP3`),
//!   caching clips under `%LOCALAPPDATA%/hanstat/gpui-tts-cache/`.
//! - Decodes MP3 with `symphonia` and plays back on the default OS audio
//!   device via `cpal` with linear speed resampling (`0.75×`–`1.75×`),
//!   pause/resume (including `"Pause while popup is open"`), and live
//!   paragraph tracking.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hanstat::secret::Slot;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const AZURE_SLOT: Slot = Slot {
    what: "key",
    target: "Yedu/AzureSpeech",
    file: "azure-speech.key",
    entropy: b"hanstat azure speech key",
    service: "hanstat: Azure Speech",
    account: "azure-speech-key",
    purpose: "azure-speech-key",
    label: "hanstat: Azure Speech key",
};

const FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";

/// Built-in Qwen3-TTS CustomVoice speakers `(id, name, native_lang, description)`.
pub const LOCAL_SPEAKERS: &[(&str, &str, &str, &str)] = &[
    (
        "vivian",
        "Vivian",
        "Mandarin",
        "bright young woman, a little edgy",
    ),
    ("serena", "Serena", "Mandarin", "warm, gentle young woman"),
    (
        "uncle_fu",
        "Uncle Fu",
        "Mandarin",
        "seasoned man, low and mellow",
    ),
    (
        "dylan",
        "Dylan",
        "Beijing Mandarin",
        "youthful man, clear and natural",
    ),
    ("eric", "Eric", "Sichuanese", "lively man, slightly husky"),
    ("ryan", "Ryan", "English", "dynamic man, strong rhythm"),
    (
        "aiden",
        "Aiden",
        "English",
        "sunny American man, clear midrange",
    ),
    (
        "ono_anna",
        "Ono Anna",
        "Japanese",
        "playful, light young woman",
    ),
    ("sohee", "Sohee", "Korean", "warm woman, full of feeling"),
];

/// A user-saved custom designed Qwen3-TTS voice in `%LOCALAPPDATA%/hanstat/voices/`.
#[derive(Clone, Debug)]
pub struct SavedLocalVoice {
    pub id: String,
    pub name: String,
    pub description: String,
}

pub fn load_saved_local_voices() -> Vec<SavedLocalVoice> {
    hanstat::tts_core::local::VoiceStore::default()
        .list_voices()
        .unwrap_or_default()
        .into_iter()
        .map(|v| SavedLocalVoice {
            id: v.id,
            name: v.info.name,
            description: v.info.description,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TtsSource {
    Azure,
    Local,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceLangSlot {
    #[default]
    Simplified,
    Traditional,
    Korean,
}

impl VoiceLangSlot {
    pub const ALL: [Self; 3] = [Self::Simplified, Self::Traditional, Self::Korean];

    pub fn label(self) -> &'static str {
        match self {
            Self::Simplified => "Simplified Chinese",
            Self::Traditional => "Traditional Chinese",
            Self::Korean => "Korean",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Simplified => "simplified",
            Self::Traditional => "traditional",
            Self::Korean => "korean",
        }
    }

    #[allow(dead_code)]
    pub fn default_azure_voice(self) -> &'static str {
        match self {
            Self::Simplified => "zh-CN-XiaoxiaoNeural",
            Self::Traditional => "zh-TW-HsiaoChenNeural",
            Self::Korean => "ko-KR-SunHiNeural",
        }
    }

    pub fn preset_azure_voices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Simplified => &[
                ("zh-CN-XiaoxiaoNeural", "Xiaoxiao (Warm Female)"),
                ("zh-CN-YunxiNeural", "Yunxi (Natural Male)"),
                ("zh-CN-YunjianNeural", "Yunjian (Storyteller Male)"),
                ("zh-CN-XiaoyiNeural", "Xiaoyi (Lively Female)"),
                ("zh-CN-YunyangNeural", "Yunyang (News Male)"),
                ("zh-CN-XiaochenNeural", "Xiaochen (Calm Female)"),
            ],
            Self::Traditional => &[
                ("zh-TW-HsiaoChenNeural", "HsiaoChen (Female)"),
                ("zh-TW-YunJheNeural", "YunJhe (Male)"),
                ("zh-TW-HsiaoYuNeural", "HsiaoYu (Female)"),
                ("zh-HK-HiuMaanNeural", "HiuMaan (Cantonese Female)"),
            ],
            Self::Korean => &[
                ("ko-KR-SunHiNeural", "SunHi (Female)"),
                ("ko-KR-InJoonNeural", "InJoon (Male)"),
                ("ko-KR-HyunsuMultilingualNeural", "Hyunsu (Male)"),
                ("ko-KR-YuJinNeural", "YuJin (Female)"),
            ],
        }
    }
}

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

#[derive(Clone, Debug)]
pub struct TtsConfig {
    pub active_slot: VoiceLangSlot,
    pub source: TtsSource,
    pub region: String,
    pub voice_zh: String,
    pub voice_trad: String,
    pub voice_ko: String,
    pub azure_rate: i32,
    pub prefer_duchinese_audio: bool,
    pub local_speaker: String,
    pub local_designed: Option<String>,
    pub local_instruct: String,
    pub local_temperature: f32,
    pub local_top_k: u32,
    pub local_top_p: f32,
    pub local_repetition_penalty: f32,
    pub local_chunk_chars: usize,
    pub local_parallel: usize,
    pub local_seed: u32,
    pub saved_local_voices: Vec<SavedLocalVoice>,
    pub playback_speed: f32,
    pub pause_for_popup: bool,
    pub has_azure_key: bool,
    pub local_models_ready: bool,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            active_slot: VoiceLangSlot::Simplified,
            source: TtsSource::Azure,
            region: "eastus".to_owned(),
            voice_zh: "zh-CN-XiaoxiaoNeural".to_owned(),
            voice_trad: "zh-TW-HsiaoChenNeural".to_owned(),
            voice_ko: "ko-KR-SunHiNeural".to_owned(),
            azure_rate: 0,
            prefer_duchinese_audio: true,
            local_speaker: "vivian".to_owned(),
            local_designed: None,
            local_instruct: String::new(),
            local_temperature: 0.9,
            local_top_k: 50,
            local_top_p: 1.0,
            local_repetition_penalty: 1.05,
            local_chunk_chars: 200,
            local_parallel: 4,
            local_seed: 0,
            saved_local_voices: Vec::new(),
            playback_speed: 1.0,
            pause_for_popup: true,
            has_azure_key: false,
            local_models_ready: false,
        }
    }
}

impl TtsConfig {
    fn read_tts_json() -> Option<Value> {
        let reader_path = hanstat::models::app_dir().join("reader.json");
        if let Ok(raw) = hanstat::saver::read(&reader_path)
            && let Ok(v) = serde_json::from_slice::<Value>(&raw)
            && let Some(tts) = v.get("tts")
        {
            return Some(tts.clone());
        }
        let legacy_path = hanstat::models::app_dir().join("tts.json");
        std::fs::read_to_string(&legacy_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    }

    pub fn load() -> Self {
        Self::load_for_slot(VoiceLangSlot::Simplified)
    }

    pub fn load_for_slot(slot: VoiceLangSlot) -> Self {
        let val = Self::read_tts_json();
        let slot_val = val.as_ref().and_then(|v| v.get(slot.key()));
        let region = val
            .as_ref()
            .and_then(|v| v.get("region").and_then(Value::as_str))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("eastus")
            .trim()
            .to_owned();
        let voice_zh = val
            .as_ref()
            .and_then(|v| {
                v.get("simplified")
                    .and_then(|s| s.get("voice"))
                    .or_else(|| v.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("zh-CN-XiaoxiaoNeural")
            .to_owned();
        let voice_trad = val
            .as_ref()
            .and_then(|v| {
                v.get("traditional")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("zh-TW-HsiaoChenNeural")
            .to_owned();
        let voice_ko = val
            .as_ref()
            .and_then(|v| {
                v.get("korean")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("ko-KR-SunHiNeural")
            .to_owned();
        let playback_speed = slot_val
            .and_then(|s| s.get("playback"))
            .or_else(|| val.as_ref().and_then(|v| v.get("playback")))
            .and_then(Value::as_f64)
            .map(|f| (f as f32).clamp(0.5, 2.0))
            .unwrap_or(1.0);
        let azure_rate = slot_val
            .and_then(|s| s.get("rate"))
            .and_then(Value::as_i64)
            .map(|r| (r as i32).clamp(-30, 50))
            .unwrap_or(0);
        let pause_for_popup = slot_val
            .and_then(|s| s.get("pause_for_popup"))
            .or_else(|| val.as_ref().and_then(|v| v.get("pause_for_popup")))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let prefer_duchinese_audio = slot_val
            .and_then(|s| s.get("prefer_duchinese_audio"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let has_azure_key = AZURE_SLOT.load().ok().flatten().is_some();
        let local_models_ready = hanstat::models::QWEN_TTS.is_cached()
            && hanstat::models::QWEN_TTS_MODEL.is_cached()
            && hanstat::models::QWEN_TTS_CODEC.is_cached();
        let saved_source = slot_val
            .and_then(|s| s.get("source"))
            .or_else(|| val.as_ref().and_then(|v| v.get("source")))
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_lowercase());
        let source = match saved_source.as_deref() {
            Some("local") => TtsSource::Local,
            Some("azure") => TtsSource::Azure,
            _ if !has_azure_key && local_models_ready => TtsSource::Local,
            _ => TtsSource::Azure,
        };
        let local_obj = slot_val
            .and_then(|s| s.get("local"))
            .or_else(|| val.as_ref().and_then(|v| v.get("local")));
        let local_speaker = local_obj
            .and_then(|l| l.get("speaker"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if slot == VoiceLangSlot::Korean {
                "sohee"
            } else {
                "vivian"
            })
            .to_owned();
        let local_designed = local_obj
            .and_then(|l| l.get("designed"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let local_instruct = local_obj
            .and_then(|l| l.get("instruct"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let local_temperature = local_obj
            .and_then(|l| l.get("temperature"))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(0.1, 2.0))
            .unwrap_or(0.9);
        let local_top_k = local_obj
            .and_then(|l| l.get("top_k"))
            .and_then(Value::as_u64)
            .map(|x| (x as u32).clamp(1, 200))
            .unwrap_or(50);
        let local_top_p = local_obj
            .and_then(|l| l.get("top_p"))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(0.1, 1.0))
            .unwrap_or(1.0);
        let local_repetition_penalty = local_obj
            .and_then(|l| l.get("repetition_penalty"))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(1.0, 2.0))
            .unwrap_or(1.05);
        let local_chunk_chars = local_obj
            .and_then(|l| l.get("chunk_chars"))
            .and_then(Value::as_u64)
            .map(|x| (x as usize).clamp(60, 600))
            .unwrap_or(200);
        let local_parallel = local_obj
            .and_then(|l| l.get("parallel"))
            .and_then(Value::as_u64)
            .map(|x| (x as usize).clamp(1, 8))
            .unwrap_or(4);
        let local_seed = local_obj
            .and_then(|l| l.get("seed"))
            .and_then(Value::as_u64)
            .map(|x| x as u32)
            .unwrap_or(0);
        let saved_local_voices = load_saved_local_voices();

        Self {
            active_slot: slot,
            source,
            region,
            voice_zh,
            voice_trad,
            voice_ko,
            azure_rate,
            prefer_duchinese_audio,
            local_speaker,
            local_designed,
            local_instruct,
            local_temperature,
            local_top_k,
            local_top_p,
            local_repetition_penalty,
            local_chunk_chars,
            local_parallel,
            local_seed,
            saved_local_voices,
            playback_speed,
            pause_for_popup,
            has_azure_key,
            local_models_ready,
        }
    }

    pub fn active_azure_voice(&self) -> &str {
        match self.active_slot {
            VoiceLangSlot::Simplified => &self.voice_zh,
            VoiceLangSlot::Traditional => &self.voice_trad,
            VoiceLangSlot::Korean => &self.voice_ko,
        }
    }

    pub fn set_active_azure_voice(&mut self, voice: String) {
        match self.active_slot {
            VoiceLangSlot::Simplified => self.voice_zh = voice,
            VoiceLangSlot::Traditional => self.voice_trad = voice,
            VoiceLangSlot::Korean => self.voice_ko = voice,
        }
    }

    pub fn save_azure_key(&mut self, key: &str) -> Result<(), String> {
        AZURE_SLOT.store(key)?;
        self.has_azure_key = AZURE_SLOT.load().ok().flatten().is_some();
        Ok(())
    }

    pub fn switch_slot(&mut self, slot: VoiceLangSlot) {
        if slot == self.active_slot {
            return;
        }
        self.save();
        *self = Self::load_for_slot(slot);
    }

    /// Persist voice source, Azure region/voice/rate, selected local speaker / designed voice,
    /// and advanced local parameters into `%LOCALAPPDATA%\hanstat\reader.json` under `"tts"`
    /// (preserving all other `reader.json` fields and other language profiles).
    pub fn save(&self) {
        let p = hanstat::models::app_dir().join("reader.json");
        let mut reader_root = hanstat::saver::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();

        let tts_val = reader_root
            .entry("tts")
            .or_insert_with(|| Value::Object(Default::default()));
        if let Some(tts_obj) = tts_val.as_object_mut() {
            tts_obj.insert("region".to_owned(), Value::String(self.region.clone()));

            let src_str = match self.source {
                TtsSource::Azure => "Azure",
                TtsSource::Local => "Local",
            };
            let slot_entry = tts_obj
                .entry(self.active_slot.key())
                .or_insert_with(|| Value::Object(Default::default()));
            if let Some(obj) = slot_entry.as_object_mut() {
                obj.insert("source".to_owned(), Value::String(src_str.to_owned()));
                obj.insert(
                    "voice".to_owned(),
                    Value::String(self.active_azure_voice().to_owned()),
                );
                obj.insert("rate".to_owned(), serde_json::json!(self.azure_rate));
                obj.insert(
                    "playback".to_owned(),
                    serde_json::json!(self.playback_speed),
                );
                obj.insert(
                    "pause_for_popup".to_owned(),
                    Value::Bool(self.pause_for_popup),
                );
                obj.insert(
                    "prefer_duchinese_audio".to_owned(),
                    Value::Bool(self.prefer_duchinese_audio),
                );
                let local = obj
                    .entry("local")
                    .or_insert_with(|| Value::Object(Default::default()));
                if let Some(lobj) = local.as_object_mut() {
                    lobj.insert(
                        "speaker".to_owned(),
                        Value::String(self.local_speaker.clone()),
                    );
                    if let Some(d) = &self.local_designed {
                        lobj.insert("designed".to_owned(), Value::String(d.clone()));
                    } else {
                        lobj.remove("designed");
                    }
                    lobj.insert(
                        "instruct".to_owned(),
                        Value::String(self.local_instruct.clone()),
                    );
                    lobj.insert(
                        "temperature".to_owned(),
                        serde_json::json!(self.local_temperature),
                    );
                    lobj.insert("top_k".to_owned(), serde_json::json!(self.local_top_k));
                    lobj.insert("top_p".to_owned(), serde_json::json!(self.local_top_p));
                    lobj.insert(
                        "repetition_penalty".to_owned(),
                        serde_json::json!(self.local_repetition_penalty),
                    );
                    lobj.insert(
                        "chunk_chars".to_owned(),
                        serde_json::json!(self.local_chunk_chars),
                    );
                    lobj.insert(
                        "parallel".to_owned(),
                        serde_json::json!(self.local_parallel),
                    );
                    lobj.insert("seed".to_owned(), serde_json::json!(self.local_seed));
                }
            }
        }

        if let Ok(json) = serde_json::to_vec_pretty(&Value::Object(reader_root)) {
            let _ = hanstat::saver::write(&p, json);
        }
    }

    pub fn active_local_voice_name(&self) -> String {
        if let Some(did) = &self.local_designed
            && let Some(v) = self.saved_local_voices.iter().find(|v| &v.id == did)
        {
            return v.name.clone();
        }
        LOCAL_SPEAKERS
            .iter()
            .find(|&&(id, _, _, _)| id == self.local_speaker)
            .map(|&(_, name, _, _)| name.to_owned())
            .unwrap_or_else(|| self.local_speaker.clone())
    }
}

static AUDIO_CACHE_STAT: std::sync::Mutex<Option<(std::time::Instant, (u64, usize))>> =
    std::sync::Mutex::new(None);
static AUDIO_CACHE_REFRESHING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn scan_audio_cache_blocking() -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    for root in [
        hanstat::models::cache_dir().join("tts"),
        hanstat::models::app_dir().join("gpui-tts-cache"),
    ] {
        walk_dir_size(&root, &mut bytes, &mut files);
    }
    (bytes, files)
}

/// Total size in bytes of cached TTS clips (`cache_dir/tts` + `gpui-tts-cache`).
/// Returns the last cached scan immediately (0 ms on UI thread) and refreshes
/// asynchronously in the background when older than 15 seconds.
pub fn audio_cache_bytes() -> (u64, usize) {
    let cached = AUDIO_CACHE_STAT.lock().ok().and_then(|g| *g);
    let stale = cached
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() >= std::time::Duration::from_secs(15));
    if stale
        && AUDIO_CACHE_REFRESHING
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    {
        std::thread::spawn(|| {
            let res = scan_audio_cache_blocking();
            if let Ok(mut g) = AUDIO_CACHE_STAT.lock() {
                *g = Some((std::time::Instant::now(), res));
            }
            AUDIO_CACHE_REFRESHING.store(false, std::sync::atomic::Ordering::Release);
        });
    }
    cached.map(|(_, v)| v).unwrap_or((0, 0))
}

pub fn clear_audio_cache() -> usize {
    let mut removed = 0usize;
    for root in [
        hanstat::models::cache_dir().join("tts"),
        hanstat::models::app_dir().join("gpui-tts-cache"),
    ] {
        if root.is_dir() {
            let (_, n) = {
                let mut b = 0;
                let mut c = 0;
                walk_dir_size(&root, &mut b, &mut c);
                (b, c)
            };
            if std::fs::remove_dir_all(&root).is_ok() {
                removed += n;
            }
        }
    }
    if let Ok(mut g) = AUDIO_CACHE_STAT.lock() {
        *g = Some((std::time::Instant::now(), (0, 0)));
    }
    removed
}

fn walk_dir_size(dir: &std::path::Path, bytes: &mut u64, files: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_dir_size(&p, bytes, files);
        } else if let Ok(m) = entry.metadata() {
            *bytes += m.len();
            *files += 1;
        }
    }
}

/// Live progress handle for batch chapter/book audio pre-generation.
#[derive(Clone)]
pub struct BatchGenProgress {
    pub label: String,
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
    pub finished: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl BatchGenProgress {
    pub fn snapshot(&self) -> (usize, usize, bool, Option<String>) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
            self.finished.load(Ordering::Relaxed),
            self.error.lock().ok().and_then(|g| g.clone()),
        )
    }
}

/// Split a paragraph into `(byte_range, text)` sentence spans at CJK/Latin sentence boundaries,
/// keeping trailing closing quotes/brackets attached to the sentence.
pub fn split_sentences(para: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let chars: Vec<(usize, char)> = para.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (idx, ch) = chars[i];
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '…' | '\n') {
            let mut end = idx + ch.len_utf8();
            // Keep consecutive sentence-ending punctuation and closing quotes attached.
            while i + 1 < chars.len()
                && matches!(
                    chars[i + 1].1,
                    '。' | '！'
                        | '？'
                        | '!'
                        | '?'
                        | '…'
                        | '”'
                        | '’'
                        | '」'
                        | '』'
                        | '》'
                        | '）'
                        | '"'
                        | ')'
                )
            {
                i += 1;
                end = chars[i].0 + chars[i].1.len_utf8();
            }
            let seg = para[start..end].trim();
            if !seg.is_empty() {
                out.push((start..end, seg.to_owned()));
            }
            start = end;
        }
        i += 1;
    }
    if start < para.len() {
        let seg = para[start..].trim();
        if !seg.is_empty() {
            out.push((start..para.len(), seg.to_owned()));
        }
    }
    if out.is_empty() && !para.trim().is_empty() {
        out.push((0..para.len(), para.trim().to_owned()));
    }
    out
}

/// Split a paragraph into spoken sentences in the book's target language
/// (Han characters for Chinese books, Hangul syllables for Korean books),
/// skipping English translations, notes, and pure-punctuation fragments.
pub fn split_spoken_sentences(para: &str, korean: bool) -> Vec<(std::ops::Range<usize>, String)> {
    split_sentences(para)
        .into_iter()
        .filter(|(_, s)| {
            s.chars()
                .any(|c| hanstat_reading_core::tree::counted(korean, c))
        })
        .collect()
}

/// Book metadata needed to locate native human narration (DuChinese `.mp3`+`.crd`,
/// Slow Chinese / EPUB 3 Media Overlays SMIL, or `.hbook` `native/` clips).
#[derive(Clone, Default)]
pub struct NativeAudioCtx {
    pub book_path: PathBuf,
    pub epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    pub spine_idx: usize,
    pub spine_href: Option<String>,
}

type ActiveSentence = Arc<Mutex<Option<(usize, std::ops::Range<usize>)>>>;

#[derive(Clone, Copy)]
pub enum PlaybackScope {
    From(usize),
    Only(usize),
}

/// Shared playback state polled cleanly by the UI ticker.
pub struct TtsController {
    pub config: TtsConfig,
    pub playing: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub skip_req: Arc<AtomicIsize>,
    pub active_para: Arc<AtomicUsize>,
    pub active_sentence: ActiveSentence,
    pub completed_sentences: Arc<Mutex<Vec<(u64, f64)>>>,
    pub speed_bits: Arc<AtomicU32>,
    pub error: Arc<Mutex<Option<String>>>,
    pub active_source_label: Arc<Mutex<Option<String>>>,
    pub paused_by_popup: bool,
    pub batch: Option<BatchGenProgress>,
}

impl TtsController {
    /// Construct with default config (zero disk/DPAPI I/O on UI thread during startup);
    /// call [`Self::apply_loaded_config`] once background [`TtsConfig::load`] finishes.
    pub fn new_deferred() -> Self {
        let config = TtsConfig::default();
        let speed_bits = config.playback_speed.to_bits();
        Self {
            config,
            playing: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            skip_req: Arc::new(AtomicIsize::new(0)),
            active_para: Arc::new(AtomicUsize::new(usize::MAX)),
            active_sentence: Arc::new(Mutex::new(None)),
            completed_sentences: Arc::new(Mutex::new(Vec::new())),
            speed_bits: Arc::new(AtomicU32::new(speed_bits)),
            error: Arc::new(Mutex::new(None)),
            active_source_label: Arc::new(Mutex::new(None)),
            paused_by_popup: false,
            batch: None,
        }
    }

    pub fn apply_loaded_config(&mut self, config: TtsConfig) {
        self.speed_bits
            .store(config.playback_speed.to_bits(), Ordering::Relaxed);
        self.config = config;
    }

    #[allow(dead_code)]
    pub fn new() -> Self {
        let config = TtsConfig::load();
        let speed_bits = config.playback_speed.to_bits();
        Self {
            config,
            playing: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            skip_req: Arc::new(AtomicIsize::new(0)),
            active_para: Arc::new(AtomicUsize::new(usize::MAX)),
            active_sentence: Arc::new(Mutex::new(None)),
            completed_sentences: Arc::new(Mutex::new(Vec::new())),
            speed_bits: Arc::new(AtomicU32::new(speed_bits)),
            error: Arc::new(Mutex::new(None)),
            active_source_label: Arc::new(Mutex::new(None)),
            paused_by_popup: false,
            batch: None,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed) && !self.paused.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        self.playing.load(Ordering::Relaxed) && self.paused.load(Ordering::Relaxed)
    }

    pub fn is_active(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub fn toggle_pause(&mut self) {
        if self.is_active() {
            let next = !self.paused.load(Ordering::Relaxed);
            self.paused.store(next, Ordering::SeqCst);
            self.paused_by_popup = false;
        }
    }

    pub fn step_sentence(&self, delta: isize) {
        if self.is_active() {
            self.skip_req.store(delta, Ordering::SeqCst);
        }
    }

    pub fn current_para(&self) -> Option<usize> {
        if !self.is_active() {
            return None;
        }
        let v = self.active_para.load(Ordering::Relaxed);
        (v != usize::MAX).then_some(v)
    }

    pub fn current_sentence(&self) -> Option<(usize, std::ops::Range<usize>)> {
        if !self.is_active() {
            return None;
        }
        self.active_sentence.lock().ok().and_then(|g| g.clone())
    }

    pub fn drain_completed_sentences(&self) -> Vec<(u64, f64)> {
        self.completed_sentences
            .lock()
            .ok()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }

    pub fn last_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|g| g.clone())
    }

    pub fn active_source_label(&self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        self.active_source_label.lock().ok().and_then(|g| g.clone())
    }

    pub fn clear_error(&self) {
        if let Ok(mut g) = self.error.lock() {
            *g = None;
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        let s = speed.clamp(0.5, 2.0);
        self.config.playback_speed = s;
        self.speed_bits.store(s.to_bits(), Ordering::Relaxed);
        self.config.save();
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.playing.store(false, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.skip_req.store(0, Ordering::SeqCst);
        self.paused_by_popup = false;
        self.active_para.store(usize::MAX, Ordering::SeqCst);
        if let Ok(mut g) = self.active_sentence.lock() {
            *g = None;
        }
    }

    pub fn cancel_batch(&mut self) {
        if let Some(b) = &self.batch {
            b.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn start_batch_pregenerate(
        &mut self,
        label: String,
        book_id: String,
        paragraphs: Vec<String>,
        korean: bool,
        traditional: bool,
    ) {
        self.cancel_batch();
        let slot = if korean {
            VoiceLangSlot::Korean
        } else if traditional {
            VoiceLangSlot::Traditional
        } else {
            VoiceLangSlot::Simplified
        };
        let cfg = TtsConfig::load_for_slot(slot);
        let sentences: Vec<String> = paragraphs
            .iter()
            .flat_map(|p| {
                split_spoken_sentences(p, korean)
                    .into_iter()
                    .map(|(_, s)| s)
            })
            .collect();
        let total_n = sentences.len();
        let handle = BatchGenProgress {
            label,
            done: Arc::new(AtomicUsize::new(0)),
            total: Arc::new(AtomicUsize::new(total_n)),
            cancel: Arc::new(AtomicBool::new(false)),
            finished: Arc::new(AtomicBool::new(false)),
            error: Arc::new(Mutex::new(None)),
        };
        let h_clone = handle.clone();
        self.batch = Some(handle);

        std::thread::Builder::new()
            .name("yedu-tts-batch".into())
            .spawn(move || {
                let book_cache = book_audio_cache_dir(&book_id);
                let _ = std::fs::create_dir_all(&book_cache);
                if cfg.source == TtsSource::Local {
                    if !hanstat::tts_core::local::downloaded() {
                        if let Ok(mut g) = h_clone.error.lock() {
                            *g = Some("Local Qwen3-TTS models not downloaded".to_owned());
                        }
                        h_clone.finished.store(true, Ordering::SeqCst);
                        return;
                    }
                    let local_s = hanstat::tts_core::local::LocalSettings {
                        speaker: cfg.local_speaker.clone(),
                        designed: cfg.local_designed.clone(),
                        instruct: cfg.local_instruct.clone(),
                        temperature: cfg.local_temperature,
                        top_k: cfg.local_top_k,
                        top_p: cfg.local_top_p,
                        repetition_penalty: cfg.local_repetition_penalty,
                        chunk_chars: cfg.local_chunk_chars,
                        parallel: cfg.local_parallel,
                        seed: cfg.local_seed,
                        korean,
                        ..Default::default()
                    };
                    let key_prefix = local_s.key_text();
                    save_local_speech_profile(&book_cache, &local_s);
                    for text in sentences {
                        if h_clone.cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let opus_path = local_clip_path(&book_cache, &key_prefix, &text);
                        if !opus_path.is_file() {
                            if let Some(legacy) =
                                legacy_local_clip_path(&book_cache, &key_prefix, &text)
                                    .filter(|p| p.is_file())
                            {
                                let _ = std::fs::copy(&legacy, &opus_path);
                            } else {
                                match hanstat::tts_core::local::make_chunk(
                                    &[text],
                                    &[0],
                                    None,
                                    &local_s,
                                ) {
                                    Ok(mut clips) => {
                                        let pcm = clips.pop().unwrap_or_default();
                                        if let Ok(enc) = hanstat::tts_core::opus::encode(&pcm) {
                                            let _ = std::fs::write(&opus_path, enc);
                                        }
                                    }
                                    Err(e) => {
                                        if let Ok(mut g) = h_clone.error.lock() {
                                            *g = Some(e.to_string());
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        h_clone.done.fetch_add(1, Ordering::Relaxed);
                    }
                } else {
                    let key = match AZURE_SLOT.load() {
                        Ok(Some(k)) => k,
                        _ => {
                            if let Ok(mut g) = h_clone.error.lock() {
                                *g = Some("No Azure Speech key configured".to_owned());
                            }
                            h_clone.finished.store(true, Ordering::SeqCst);
                            return;
                        }
                    };
                    let agent: ureq::Agent = ureq::Agent::config_builder()
                        .timeout_global(Some(Duration::from_secs(25)))
                        .http_status_as_error(false)
                        .build()
                        .into();
                    let voice = cfg.active_azure_voice().to_owned();
                    for text in sentences {
                        if h_clone.cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Err(e) = fetch_or_cache_mp3(
                            &agent,
                            &book_cache,
                            &cfg.region,
                            &key,
                            &voice,
                            cfg.azure_rate,
                            &text,
                        ) {
                            if let Ok(mut g) = h_clone.error.lock() {
                                *g = Some(e);
                            }
                            break;
                        }
                        h_clone.done.fetch_add(1, Ordering::Relaxed);
                    }
                }
                h_clone.finished.store(true, Ordering::SeqCst);
            })
            .ok();
    }

    pub fn set_popup_pause(&mut self, popup_open: bool) {
        if !self.config.pause_for_popup || !self.is_active() {
            return;
        }
        if popup_open && !self.paused.load(Ordering::Relaxed) {
            self.paused.store(true, Ordering::SeqCst);
            self.paused_by_popup = true;
        } else if !popup_open && self.paused_by_popup {
            self.paused.store(false, Ordering::SeqCst);
            self.paused_by_popup = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_chapter(
        &mut self,
        book_id: String,
        chapter_idx: usize,
        paragraphs: Vec<String>,
        scope: PlaybackScope,
        korean: bool,
        traditional: bool,
        native: Option<NativeAudioCtx>,
    ) {
        self.stop();
        self.clear_error();
        let start_para = match scope {
            PlaybackScope::From(p) | PlaybackScope::Only(p) => p,
        };

        let slot = if korean {
            VoiceLangSlot::Korean
        } else if traditional {
            VoiceLangSlot::Traditional
        } else {
            VoiceLangSlot::Simplified
        };
        let cfg = TtsConfig::load_for_slot(slot);
        let prefer_native = cfg.prefer_duchinese_audio;
        let source = cfg.source;

        // Check for native human narration first:
        // 1. EPUB 3 Media Overlays / SMIL (Slow Chinese, etc.)
        // 2. DuChinese cached chapter audio (`cache/duchinese/audio/` + `.crd`)
        // 3. Imported `.hbook` native chapter audio (`cache/tts/{book_id}/native/`)
        let native_label = native_audio_label(&book_id, chapter_idx, native.as_ref());
        let use_native = prefer_native && native_label.is_some();
        if let Ok(mut g) = self.active_source_label.lock() {
            *g = if use_native {
                native_label.map(str::to_owned)
            } else {
                None
            };
        }

        if !use_native && source == TtsSource::Local && !hanstat::tts_core::local::downloaded() {
            if let Ok(mut g) = self.error.lock() {
                *g = Some(
                    "Local Qwen3-TTS models are not downloaded yet (download them in Settings → Storage & models)."
                        .to_owned(),
                );
            }
            return;
        }

        let azure_key = if !use_native && source == TtsSource::Azure {
            match AZURE_SLOT.load() {
                Ok(Some(k)) => Some(k),
                Ok(None) => {
                    if let Ok(mut g) = self.error.lock() {
                        *g = Some(
                            "No Azure Speech key configured yet. Add your key in Settings → Read aloud."
                                .to_owned(),
                        );
                    }
                    return;
                }
                Err(e) => {
                    if let Ok(mut g) = self.error.lock() {
                        *g = Some(format!("Cannot read Azure key: {e}"));
                    }
                    return;
                }
            }
        } else {
            None
        };

        let playing = Arc::new(AtomicBool::new(true));
        let paused = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let skip_req = Arc::new(AtomicIsize::new(0));
        let active_para = Arc::new(AtomicUsize::new(start_para));
        let active_sentence = Arc::new(Mutex::new(None));

        self.playing = playing.clone();
        self.paused = paused.clone();
        self.stop_flag = stop_flag.clone();
        self.skip_req = skip_req.clone();
        self.active_para = active_para.clone();
        self.active_sentence = active_sentence.clone();
        let speed_bits = self.speed_bits.clone();
        let err_slot = self.error.clone();
        let completed_sentences = self.completed_sentences.clone();
        if let Ok(mut g) = completed_sentences.lock() {
            g.clear();
        }

        // Flatten chapter into target-language spoken sentences only (skipping English
        // translations, spoilers, and pure-punctuation fragments) while preserving exact `para_idx`.
        let mut flat_sents: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
        for (p_idx, text) in paragraphs.iter().enumerate() {
            // Recorded narration needs the surrounding slides to align the
            // transcript and locate the first cue *after* this slide.
            if !use_native && matches!(scope, PlaybackScope::Only(p) if p != p_idx) {
                continue;
            }
            for (range, sent) in split_spoken_sentences(text, korean) {
                flat_sents.push((p_idx, range, sent));
            }
        }
        let start_sent_idx = flat_sents
            .iter()
            .position(|(p, _, _)| *p >= start_para)
            .unwrap_or(0);

        std::thread::Builder::new()
            .name("yedu-tts-worker".into())
            .spawn(move || {
                if use_native {
                    match resolve_native_track(
                        &book_id,
                        chapter_idx,
                        native.as_ref(),
                        traditional,
                        &flat_sents,
                        start_para,
                    )
                    .and_then(|track| match scope {
                        PlaybackScope::Only(p) => track
                            .ok_or_else(|| "No synchronized narration for this line.".to_owned())?
                            .only_slide(p)
                            .map(Some),
                        PlaybackScope::From(_) => Ok(track),
                    }) {
                        Ok(Some(track)) if !track.cues.is_empty() => {
                            let start_ci = track
                                .cues
                                .iter()
                                .position(|c| c.para_idx >= start_para)
                                .unwrap_or(0);
                            if let Err(e) = play_native_track_blocking(
                                &track,
                                start_ci,
                                &paragraphs,
                                korean,
                                &stop_flag,
                                &paused,
                                &skip_req,
                                &speed_bits,
                                &active_para,
                                &active_sentence,
                                &completed_sentences,
                            ) && let Ok(mut g) = err_slot.lock()
                            {
                                *g = Some(e);
                            }
                            playing.store(false, Ordering::SeqCst);
                            active_para.store(usize::MAX, Ordering::SeqCst);
                            if let Ok(mut g) = active_sentence.lock() {
                                *g = None;
                            }
                            return;
                        }
                        Err(e) => {
                            if let Ok(mut g) = err_slot.lock() {
                                *g = Some(e);
                            }
                            playing.store(false, Ordering::SeqCst);
                            active_para.store(usize::MAX, Ordering::SeqCst);
                            if let Ok(mut g) = active_sentence.lock() {
                                *g = None;
                            }
                            return;
                        }
                        Ok(_) => {}
                    }
                }

                let book_cache = book_audio_cache_dir(&book_id);
                let _ = std::fs::create_dir_all(&book_cache);

                let local_s =
                    (source == TtsSource::Local).then(|| hanstat::tts_core::local::LocalSettings {
                        speaker: cfg.local_speaker.clone(),
                        designed: cfg.local_designed.clone(),
                        instruct: cfg.local_instruct.clone(),
                        temperature: cfg.local_temperature,
                        top_k: cfg.local_top_k,
                        top_p: cfg.local_top_p,
                        repetition_penalty: cfg.local_repetition_penalty,
                        chunk_chars: cfg.local_chunk_chars,
                        parallel: cfg.local_parallel,
                        seed: cfg.local_seed,
                        korean,
                        ..Default::default()
                    });
                let key_prefix = local_s.as_ref().map(|s| s.key_text()).unwrap_or_default();
                let azure_agent: ureq::Agent = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(25)))
                    .http_status_as_error(false)
                    .build()
                    .into();
                let key = azure_key.unwrap_or_default();
                let region = cfg.region.clone();
                let voice = cfg.active_azure_voice().to_owned();
                let rate_pct = cfg.azure_rate;

                let mut si = start_sent_idx;
                while si < flat_sents.len() {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let (p_idx, ref range, ref trimmed) = flat_sents[si];
                    active_para.store(p_idx, Ordering::Relaxed);
                    if let Ok(mut g) = active_sentence.lock() {
                        *g = Some((p_idx, range.clone()));
                    }

                    let decoded = if let Some(ref ls) = local_s {
                        let opus_path = local_clip_path(&book_cache, &key_prefix, trimmed);
                        let cached_bytes = std::fs::read(&opus_path)
                            .ok()
                            .filter(|b| !b.is_empty())
                            .or_else(|| {
                                let legacy =
                                    legacy_local_clip_path(&book_cache, &key_prefix, trimmed)?;
                                let b = std::fs::read(&legacy).ok().filter(|b| !b.is_empty())?;
                                let _ = std::fs::write(&opus_path, &b);
                                save_local_speech_profile(&book_cache, ls);
                                Some(b)
                            });
                        if let Some(bytes) = cached_bytes {
                            let mut out = Vec::new();
                            hanstat::tts_core::opus::decode_into(&bytes, &mut out).map(|r| (out, r))
                        } else {
                            match hanstat::tts_core::local::make_chunk(
                                std::slice::from_ref(trimmed),
                                &[0],
                                None,
                                ls,
                            ) {
                                Ok(mut clips) => {
                                    let pcm = clips.pop().unwrap_or_default();
                                    if let Ok(encoded) = hanstat::tts_core::opus::encode(&pcm) {
                                        let _ = std::fs::write(&opus_path, encoded);
                                        save_local_speech_profile(&book_cache, ls);
                                    }
                                    let f32s: Vec<f32> =
                                        pcm.iter().map(|&s| s as f32 / 32768.0).collect();
                                    Ok((f32s, hanstat::tts_core::opus::RATE))
                                }
                                Err(e) => Err(e.to_string()),
                            }
                        }
                    } else {
                        fetch_or_cache_mp3(
                            &azure_agent,
                            &book_cache,
                            &region,
                            &key,
                            &voice,
                            rate_pct,
                            trimmed,
                        )
                        .and_then(decode_mp3_mono)
                    };

                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let played_dur = match decoded {
                        Ok((samples, rate)) => {
                            if let Err(e) = play_samples_blocking(
                                &samples,
                                rate,
                                &stop_flag,
                                &paused,
                                &skip_req,
                                &speed_bits,
                            ) {
                                if let Ok(mut g) = err_slot.lock() {
                                    *g = Some(e);
                                }
                                break;
                            }
                            let spd = f64::from(
                                f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.6, 2.0),
                            );
                            (samples.len() as f64 / f64::from(rate.max(1))) / spd
                        }
                        Err(e) => {
                            if let Ok(mut g) = err_slot.lock() {
                                *g = Some(e);
                            }
                            break;
                        }
                    };

                    let delta = skip_req.swap(0, Ordering::SeqCst);
                    if delta == 0 && !stop_flag.load(Ordering::Relaxed) {
                        let chars = crate::reader_state::count_counted_chars(trimmed, korean);
                        if chars > 0
                            && played_dur > 0.05
                            && let Ok(mut g) = completed_sentences.lock()
                        {
                            g.push((chars, played_dur));
                        }
                    }
                    if delta < 0 {
                        si = si.saturating_sub((-delta) as usize);
                    } else if delta > 0 {
                        si = si.saturating_add(delta as usize);
                    } else {
                        si += 1;
                    }
                }
                playing.store(false, Ordering::SeqCst);
                active_para.store(usize::MAX, Ordering::SeqCst);
                if let Ok(mut g) = active_sentence.lock() {
                    *g = None;
                }
            })
            .ok();
    }
}

pub fn fetch_azure_voices_blocking(
    region: &str,
    korean: bool,
) -> Result<Vec<(String, String)>, String> {
    let key = AZURE_SLOT
        .load()?
        .ok_or_else(|| "Save an Azure Speech key first".to_owned())?;
    let all = hanstat::tts_core::azure::Azure::new(region, &key)
        .voices()
        .map_err(|e| e.to_string())?;
    let filtered = hanstat::tts_core::azure::available_voices(all, korean);
    Ok(filtered
        .into_iter()
        .filter(|v| v.is_korean() == korean)
        .map(|v| {
            let lbl = v.label();
            (v.short_name, lbl)
        })
        .collect())
}

/// Fixed short sentence spoken when auditioning voices on selection.
pub const VOICE_PREVIEW_SIMPLIFIED: &str = "夏夜的风轻轻吹过窗台，远处的灯火如同散落的星辰。";
pub const VOICE_PREVIEW_TRADITIONAL: &str = "夏夜的風輕輕吹過窗台，遠處的燈火如同散落的星辰。";
pub const VOICE_PREVIEW_KOREAN: &str =
    "여름밤 바람이 창가를 스치고, 멀리 불빛이 별처럼 반짝입니다.";

#[derive(Clone, Debug)]
pub enum VoicePreviewTarget {
    Local(hanstat::tts_core::local::LocalSettings),
    Azure {
        region: String,
        voice: String,
        rate_pct: i32,
    },
}

#[derive(Clone, Debug)]
pub struct VoicePreviewRequest {
    pub id: String,
    pub sentence: &'static str,
    pub target: VoicePreviewTarget,
}

pub fn voice_preview_sentence(slot: VoiceLangSlot) -> &'static str {
    match slot {
        VoiceLangSlot::Simplified => VOICE_PREVIEW_SIMPLIFIED,
        VoiceLangSlot::Traditional => VOICE_PREVIEW_TRADITIONAL,
        VoiceLangSlot::Korean => VOICE_PREVIEW_KOREAN,
    }
}

pub fn voice_preview_sentence_for_azure(voice: &str, slot: VoiceLangSlot) -> &'static str {
    if voice.starts_with("ko-") {
        VOICE_PREVIEW_KOREAN
    } else if voice.starts_with("zh-TW") || voice.starts_with("zh-HK") {
        VOICE_PREVIEW_TRADITIONAL
    } else if voice.starts_with("zh-CN") {
        VOICE_PREVIEW_SIMPLIFIED
    } else {
        voice_preview_sentence(slot)
    }
}

pub fn voice_preview_cache_dir() -> PathBuf {
    hanstat::models::cache_dir().join("voice-previews")
}

pub fn voice_preview_request_for_config(cfg: &TtsConfig) -> VoicePreviewRequest {
    match cfg.source {
        TtsSource::Local => {
            let slot = cfg.active_slot;
            let ls = hanstat::tts_core::local::LocalSettings {
                speaker: cfg.local_speaker.clone(),
                designed: cfg.local_designed.clone(),
                instruct: cfg.local_instruct.clone(),
                temperature: cfg.local_temperature,
                top_k: cfg.local_top_k,
                top_p: cfg.local_top_p,
                repetition_penalty: cfg.local_repetition_penalty,
                chunk_chars: cfg.local_chunk_chars,
                parallel: cfg.local_parallel,
                seed: cfg.local_seed,
                korean: slot == VoiceLangSlot::Korean,
                ..Default::default()
            };
            let id = match &ls.designed {
                Some(did) => format!("local:designed:{did}"),
                None => format!("local:speaker:{}", ls.speaker),
            };
            VoicePreviewRequest {
                id,
                sentence: voice_preview_sentence(slot),
                target: VoicePreviewTarget::Local(ls),
            }
        }
        TtsSource::Azure => {
            let voice = cfg.active_azure_voice().to_owned();
            let sentence = voice_preview_sentence_for_azure(&voice, cfg.active_slot);
            VoicePreviewRequest {
                id: format!("azure:{voice}"),
                sentence,
                target: VoicePreviewTarget::Azure {
                    region: cfg.region.clone(),
                    voice,
                    rate_pct: cfg.azure_rate,
                },
            }
        }
    }
}

fn voice_preview_cache_path_in(dir: &std::path::Path, req: &VoicePreviewRequest) -> PathBuf {
    match &req.target {
        VoicePreviewTarget::Local(ls) => local_clip_path(dir, &ls.key_text(), req.sentence),
        VoicePreviewTarget::Azure {
            voice, rate_pct, ..
        } => {
            let h = azure_clip_hash(voice, *rate_pct, req.sentence);
            dir.join(format!("{h:016x}.mp3"))
        }
    }
}

pub fn voice_preview_cache_path(req: &VoicePreviewRequest) -> PathBuf {
    voice_preview_cache_path_in(&voice_preview_cache_dir(), req)
}

pub fn voice_preview_is_cached(req: &VoicePreviewRequest) -> bool {
    std::fs::metadata(voice_preview_cache_path(req))
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn write_preview_cache_atomic(path: &std::path::Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!(
        "{}.tmp.{}",
        path.extension().and_then(|e| e.to_str()).unwrap_or("bin"),
        std::process::id()
    ));
    if std::fs::write(&tmp, bytes).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::write(path, bytes);
        }
    } else {
        let _ = std::fs::write(path, bytes);
    }
}

fn prepare_voice_preview_in(
    dir: &std::path::Path,
    req: &VoicePreviewRequest,
) -> Result<(Vec<f32>, u32), String> {
    let path = voice_preview_cache_path_in(dir, req);
    if let Ok(bytes) = std::fs::read(&path)
        && !bytes.is_empty()
    {
        return match &req.target {
            VoicePreviewTarget::Local(_) => {
                let mut out = Vec::new();
                hanstat::tts_core::opus::decode_into(&bytes, &mut out).map(|r| (out, r))
            }
            VoicePreviewTarget::Azure { .. } => decode_mp3_mono(bytes),
        };
    }

    match &req.target {
        VoicePreviewTarget::Local(ls) => {
            let pcm = hanstat::tts_core::local::preview(req.sentence, ls)?;
            if pcm.is_empty() {
                return Err("Local TTS returned empty preview audio".to_owned());
            }
            if let Ok(encoded) = hanstat::tts_core::opus::encode(&pcm) {
                write_preview_cache_atomic(&path, &encoded);
            }
            let f32s: Vec<f32> = pcm.iter().map(|&s| s as f32 / 32768.0).collect();
            Ok((f32s, hanstat::tts_core::opus::RATE))
        }
        VoicePreviewTarget::Azure {
            region,
            voice,
            rate_pct,
        } => {
            let key = AZURE_SLOT
                .load()?
                .ok_or_else(|| "Save an Azure Speech key first".to_owned())?;
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(20)))
                .http_status_as_error(false)
                .build()
                .into();
            let bytes = synthesize_azure_mp3(&agent, region, &key, voice, *rate_pct, req.sentence)?;
            write_preview_cache_atomic(&path, &bytes);
            decode_mp3_mono(bytes)
        }
    }
}

/// Load a cached voice preview clip from disk, or synthesize and persist it on first use.
pub fn prepare_voice_preview_blocking(
    req: &VoicePreviewRequest,
) -> Result<(Vec<f32>, u32), String> {
    prepare_voice_preview_in(&voice_preview_cache_dir(), req)
}

pub fn design_voice_preview_blocking(
    description: &str,
    sample_text: &str,
    seed: u64,
) -> Result<(Vec<u8>, Vec<i16>), String> {
    let sample = hanstat::tts_core::local::design_sample(description, sample_text, seed)?;
    Ok((sample.wav, sample.pcm))
}

pub fn play_pcm_preview_blocking(pcm: &[i16]) -> Result<(), String> {
    let f32s: Vec<f32> = pcm.iter().map(|&s| s as f32 / 32768.0).collect();
    play_f32_samples_blocking(&f32s, hanstat::tts_core::opus::RATE)
}

pub fn play_f32_samples_blocking(samples: &[f32], rate: u32) -> Result<(), String> {
    let stop = Arc::new(AtomicBool::new(false));
    play_f32_samples_cancellable(samples, rate, &stop)
}

pub fn play_f32_samples_cancellable(
    samples: &[f32],
    rate: u32,
    stop: &Arc<AtomicBool>,
) -> Result<(), String> {
    let paused = Arc::new(AtomicBool::new(false));
    let skip = Arc::new(AtomicIsize::new(0));
    let speed = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
    play_samples_blocking_with_start(samples, rate, stop, &paused, &skip, &speed, None, false)
}

/// Play `samples` like [`play_f32_samples_cancellable`], invoking `on_start`
/// right after the OS audio stream begins playing and keeping the stream alive
/// until the final output buffer drains (for accurate lip-sync and zero tail clip).
pub fn play_f32_samples_with_start(
    samples: &[f32],
    rate: u32,
    stop: &Arc<AtomicBool>,
    on_start: impl FnOnce() + Send + 'static,
) -> Result<(), String> {
    let paused = Arc::new(AtomicBool::new(false));
    let skip = Arc::new(AtomicIsize::new(0));
    let speed = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
    play_samples_blocking_with_start(
        samples,
        rate,
        stop,
        &paused,
        &skip,
        &speed,
        Some(Box::new(on_start)),
        true,
    )
}

pub fn save_designed_voice_blocking(
    name: &str,
    description: &str,
    sample_text: &str,
    seed: u64,
    wav: &[u8],
) -> Result<String, String> {
    hanstat::tts_core::local::VoiceStore::default().save_voice(
        name,
        description,
        sample_text,
        seed,
        wav,
    )
}

pub fn delete_designed_voice_blocking(id: &str) -> Result<(), String> {
    hanstat::tts_core::local::VoiceStore::default().delete_voice(id)
}

/// Sanitize a saved voice display name into a portable `.voice` filename.
pub fn voice_export_filename(name: &str) -> String {
    let stem: String = name
        .chars()
        .take(60)
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let stem = stem.trim_matches([' ', '.']);
    if stem.is_empty() {
        "voice.voice".into()
    } else {
        // The prefix also rules out Windows device names such as CON and NUL.
        format!("voice-{stem}.voice")
    }
}

/// Ensure a user-chosen save path ends in `.voice`, returning `(path, replace)`.
///
/// When the user picked an existing `.voice` path in the native Save dialog,
/// the OS already confirmed overwrite (`replace = true`). When we append
/// `.voice` to a stem the user typed without an extension, `replace` stays
/// `false` so `VoiceStore::export_voice` will never silently clobber an
/// unconfirmed sibling `.voice` file.
pub fn normalize_voice_export_path(mut path: PathBuf) -> (PathBuf, bool) {
    let has_ext = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("voice"));
    if !has_ext {
        path.as_mut_os_string().push(".voice");
    }
    (path, has_ext)
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct VoiceImportSummary {
    pub imported: Vec<String>,
    pub already_kept: usize,
    pub errors: Vec<(String, String)>,
}

pub fn import_designed_voices_blocking(paths: &[PathBuf]) -> VoiceImportSummary {
    let store = hanstat::tts_core::local::VoiceStore::default();
    let mut summary = VoiceImportSummary::default();
    let mut tombstones = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
    let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
    let mut tombstones_dirty = false;
    for path in paths {
        match store.import_voice_with_id(path) {
            Ok(Some((id, name))) => {
                tombstones.record_voice_added_manual(&id, now_ms);
                tombstones_dirty = true;
                summary.imported.push(name);
            }
            Ok(None) => summary.already_kept += 1,
            Err(err) => {
                let file = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("voice file")
                    .to_owned();
                summary.errors.push((file, err));
            }
        }
    }
    if tombstones_dirty {
        let _ = tombstones.save();
    }
    summary
}

pub fn format_voice_import_toast(summary: &VoiceImportSummary) -> Option<String> {
    let total = summary.imported.len() + summary.already_kept + summary.errors.len();
    if total == 0 {
        return None;
    }
    if total == 1 {
        if let Some(name) = summary.imported.first() {
            return Some(format!("Imported voice “{name}”"));
        }
        if summary.already_kept == 1 {
            return Some("Voice is already imported".to_owned());
        }
        if let Some((_, err)) = summary.errors.first() {
            return Some(err.clone());
        }
    }
    let mut parts = Vec::new();
    match summary.imported.len() {
        0 => {}
        1 => parts.push(format!("Imported “{}”", summary.imported[0])),
        n => parts.push(format!("Imported {n} voices")),
    }
    if summary.already_kept > 0 {
        if summary.imported.is_empty() && summary.errors.is_empty() {
            return Some(format!(
                "All {} voices were already imported",
                summary.already_kept
            ));
        }
        parts.push(format!("{} already imported", summary.already_kept));
    }
    if let Some((first_file, first_err)) = summary.errors.first() {
        if summary.errors.len() == 1 {
            parts.push(format!("failed {first_file}: {first_err}"));
        } else {
            parts.push(format!(
                "{} failed (e.g. {first_file}: {first_err})",
                summary.errors.len()
            ));
        }
    }
    Some(parts.join(" · "))
}

pub fn export_designed_voice_blocking(
    id: &str,
    path: &std::path::Path,
    replace: bool,
) -> Result<(), String> {
    hanstat::tts_core::local::VoiceStore::default().export_voice(id, path, replace)
}

pub fn local_server_status_label() -> &'static str {
    match hanstat::tts_core::local::status() {
        hanstat::tts_core::local::Status::Loaded => "GPU Server Loaded",
        hanstat::tts_core::local::Status::Loading => "Loading GPU Model…",
        hanstat::tts_core::local::Status::Unloaded => "GPU Server Idle",
    }
}

pub fn unload_local_server() {
    hanstat::tts_core::local::unload();
}

pub fn book_audio_cache_dir(book_id: &str) -> PathBuf {
    if !book_id.is_empty() && book_id.chars().all(|c| c.is_ascii_hexdigit()) {
        hanstat::models::cache_dir().join("tts").join(book_id)
    } else {
        hanstat::models::app_dir().join("gpui-tts-cache")
    }
}

/// Canonical Azure clip key matching `crates/android-reader/src/audio.rs::Speech::key`.
fn azure_clip_hash(voice: &str, rate_pct: i32, text: &str) -> u64 {
    let s = format!("{voice}\u{1}{rate_pct}\u{1}{FORMAT}\u{1}{text}");
    hanstat_reading_core::xxh64::xxh64(s.as_bytes(), 0)
}

/// Canonical Local Qwen3-TTS clip key matching `crates/android-reader/src/audio.rs::Speech::key`.
fn local_clip_hash(key_prefix: &str, text: &str) -> u64 {
    let s = format!("{key_prefix}\u{1}{text}");
    hanstat_reading_core::xxh64::xxh64(s.as_bytes(), 0)
}

fn local_clip_path(dir: &std::path::Path, key_prefix: &str, text: &str) -> PathBuf {
    dir.join(format!("{:016x}.opus", local_clip_hash(key_prefix, text)))
}

fn legacy_local_clip_path(dir: &std::path::Path, key_prefix: &str, text: &str) -> Option<PathBuf> {
    let h = hanstat_reading_core::xxh64::xxh64(format!("{key_prefix}|{text}").as_bytes(), 0);
    Some(dir.join(format!("{h:016x}.opus")))
}

fn save_azure_speech_profile(dir: &std::path::Path, voice: &str, rate_pct: i32) {
    let profile_id = format!("{:016x}", azure_clip_hash(voice, rate_pct, ""));
    let speech = serde_json::json!({
        "voice": voice,
        "rate": rate_pct,
        "local": null,
    });
    let Ok(bytes) = serde_json::to_vec(&speech) else {
        return;
    };
    let profiles_dir = dir.join("profiles");
    let _ = std::fs::create_dir_all(&profiles_dir);
    let pfile = profiles_dir.join(format!("{profile_id}.json"));
    if !pfile.is_file() {
        let _ = std::fs::write(&pfile, &bytes);
    }
    let pref = dir.join("imported-voice.json");
    if !pref.is_file() {
        let _ = std::fs::write(&pref, &bytes);
    }
}

fn save_local_speech_profile(dir: &std::path::Path, ls: &hanstat::tts_core::local::LocalSettings) {
    let profile_id = format!("{:016x}", local_clip_hash(&ls.key_text(), ""));
    let speech = serde_json::json!({
        "voice": "",
        "rate": 0,
        "local": {
            "korean": ls.korean,
            "speaker": ls.speaker,
            "designed": ls.designed,
            "instruct": ls.instruct,
            "temperature": ls.temperature,
            "top_k": ls.top_k,
            "top_p": ls.top_p,
            "repetition_penalty": ls.repetition_penalty,
            "sub_temperature": ls.sub_temperature,
            "sub_top_k": ls.sub_top_k,
            "sub_top_p": ls.sub_top_p,
            "seed": ls.seed,
            "chunk_chars": ls.chunk_chars,
            "parallel": ls.parallel,
        },
    });
    let Ok(bytes) = serde_json::to_vec(&speech) else {
        return;
    };
    let profiles_dir = dir.join("profiles");
    let _ = std::fs::create_dir_all(&profiles_dir);
    let pfile = profiles_dir.join(format!("{profile_id}.json"));
    if !pfile.is_file() {
        let _ = std::fs::write(&pfile, &bytes);
    }
    let pref = dir.join("imported-voice.json");
    if !pref.is_file() {
        let _ = std::fs::write(&pref, &bytes);
    }
}

/// Collect ALL syncable audio files for a book (`rel_path -> disk PathBuf`), covering:
/// 1. Cached Azure MP3 / Local Qwen3-TTS Opus clips under `cache/tts/{book_id}/`
/// 2. Voice profile metadata (`profiles/<16hex>.json` and `imported-voice.json`)
/// 3. Imported / synced native narration under `cache/tts/{book_id}/native/{spine}.{mp3,json}`
/// 4. DuChinese native narration cached under `cache/duchinese/{audio,crd}/` mapped
///    to canonical `native/{spine}.{mp3,json}` so Android & other desktops play it natively.
pub fn collect_book_audio_files(
    book_id: &str,
    book_path: &std::path::Path,
) -> std::collections::BTreeMap<String, PathBuf> {
    use hanstat::duchinese_core::store as du_store;
    use hanstat_reading_core::lan::is_valid_audio_rel_path;

    let mut out = std::collections::BTreeMap::new();
    if !hanstat_reading_core::lan::is_book_id(book_id) {
        return out;
    }

    let book_dir = book_audio_cache_dir(book_id);
    if let Ok(rd) = std::fs::read_dir(&book_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                if is_valid_audio_rel_path(&name) && p.metadata().is_ok_and(|m| m.len() > 0) {
                    out.insert(name, p);
                }
            }
        }
    }
    for sub in ["native", "profiles"] {
        let sub_dir = book_dir.join(sub);
        if let Ok(rd) = std::fs::read_dir(&sub_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    let rel = format!("{sub}/{}", e.file_name().to_string_lossy());
                    if is_valid_audio_rel_path(&rel) && p.metadata().is_ok_and(|m| m.len() > 0) {
                        out.insert(rel, p);
                    }
                }
            }
        }
    }

    // Also resolve DuChinese native chapter audio stored in `cache/duchinese/{audio,crd}/`.
    let du_root = du_store::cache_root();
    let records = du_store::Records::load();
    let rec = records.by_path(book_path);
    let is_epub = book_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
    if is_epub
        && (rec.is_some() || du_root.join("audio").is_dir())
        && let Ok(epub) = hanstat_reading_core::epub::Epub::open_bounded(
            book_path,
            Default::default(),
            Default::default(),
        )
        && epub.duchinese
    {
        for (spine_idx, href) in epub.spine.iter().enumerate() {
            let mp3_key = format!("native/{spine_idx}.mp3");
            let json_key = format!("native/{spine_idx}.json");
            if out.contains_key(&mp3_key) && out.contains_key(&json_key) {
                continue;
            }
            let Some(lesson) = lesson_from_spine(href) else {
                continue;
            };
            let (crd_hash, audio_hash) = rec
                .and_then(|r| r.chapters.iter().find(|c| c.lesson == lesson))
                .map(|c| (c.crd.as_str(), c.audio.as_str()))
                .unwrap_or(("", ""));
            let mp3 = (!audio_hash.is_empty())
                .then(|| du_store::audio_path(&du_root, &lesson, audio_hash))
                .filter(|p| p.is_file())
                .or_else(|| du_store::find_lesson_file(&du_root.join("audio"), &lesson, "mp3"));
            let crd = (!crd_hash.is_empty())
                .then(|| du_store::crd_path(&du_root, &lesson, crd_hash))
                .filter(|p| p.is_file())
                .or_else(|| du_store::find_lesson_file(&du_root.join("crd"), &lesson, "json"));
            if let (Some(mp3_p), Some(crd_p)) = (mp3, crd)
                && mp3_p.metadata().is_ok_and(|m| m.len() > 0)
                && crd_p.metadata().is_ok_and(|m| m.len() > 0)
            {
                out.entry(mp3_key).or_insert(mp3_p);
                out.entry(json_key).or_insert(crd_p);
            }
        }
    }

    out
}

/// Atomically write a synced audio asset into `cache/tts/{book_id}/{rel_path}`.
pub fn write_synced_audio_file(
    book_id: &str,
    rel_path: &str,
    bytes: &[u8],
) -> Result<bool, String> {
    if !hanstat_reading_core::lan::is_book_id(book_id)
        || !hanstat_reading_core::lan::is_valid_audio_rel_path(rel_path)
    {
        return Err("Invalid book ID or audio file path.".to_owned());
    }
    if bytes.is_empty() {
        return Ok(false);
    }
    let target = book_audio_cache_dir(book_id).join(rel_path);
    if target.is_file()
        && target
            .metadata()
            .is_ok_and(|m| m.len() == bytes.len() as u64)
    {
        return Ok(false);
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Audio dir create failed: {e}"))?;
    }
    let tmp = target.with_extension("sync.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Audio write failed: {e}"))?;
    if std::fs::rename(&tmp, &target).is_err() {
        std::fs::copy(&tmp, &target).map_err(|e| format!("Audio install failed: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(true)
}

/// Export a book's cached TTS / native audio clips (plus optional book file)
/// as a canonical `.hbook` (`hanstat-book-audio` v1) archive compatible with Android & desktop.
pub fn export_hbook_package(
    book_path: &std::path::Path,
    book_id: &str,
    include_book: bool,
    dest: &std::path::Path,
) -> Result<usize, String> {
    use std::io::Write;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let all_files = collect_book_audio_files(book_id, book_path);
    let mut entries: std::collections::BTreeMap<String, PathBuf> =
        std::collections::BTreeMap::new();
    let mut profiles: Vec<Value> = Vec::new();
    let mut preferred_val: Option<Value> = None;

    for (rel, path) in all_files {
        if rel == "imported-voice.json" {
            if let Ok(raw) = std::fs::read(&path)
                && let Ok(v) = serde_json::from_slice::<Value>(&raw)
            {
                preferred_val = Some(v);
            }
        } else if rel.starts_with("profiles/") {
            if let Ok(raw) = std::fs::read(&path)
                && let Ok(v) = serde_json::from_slice::<Value>(&raw)
            {
                profiles.push(v);
            }
        } else {
            entries.insert(rel, path);
        }
    }
    if let Some(ref pref) = preferred_val
        && !profiles.contains(pref)
    {
        profiles.push(pref.clone());
    }

    let audio_count = entries.keys().filter(|k| !k.ends_with(".json")).count();
    if audio_count == 0 {
        return Err(
            "No cached audio clips for this book yet. Play Read Aloud in the Reader first."
                .to_owned(),
        );
    }

    let filename = book_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("book.epub")
        .to_owned();
    let manifest = serde_json::json!({
        "format": "hanstat-book-audio",
        "version": 1,
        "book_id": book_id,
        "filename": filename,
        "includes_book": include_book,
        "profiles": profiles,
        "preferred": null
    });

    let file = std::fs::File::create(dest).map_err(|e| format!("Cannot create .hbook: {e}"))?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("manifest.json", opts)
        .map_err(|e| format!("ZIP manifest failed: {e}"))?;
    let mbytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    zip.write_all(&mbytes).map_err(|e| e.to_string())?;

    if include_book && book_path.is_file() {
        zip.start_file("book", opts)
            .map_err(|e| format!("ZIP book failed: {e}"))?;
        let b = std::fs::read(book_path).map_err(|e| format!("Cannot read book file: {e}"))?;
        zip.write_all(&b).map_err(|e| e.to_string())?;
    }

    for (name, path) in &entries {
        zip.start_file(name, opts)
            .map_err(|e| format!("ZIP entry {name} failed: {e}"))?;
        let b = std::fs::read(path).map_err(|e| format!("Cannot read {name}: {e}"))?;
        zip.write_all(&b).map_err(|e| e.to_string())?;
    }

    zip.finish()
        .map_err(|e| format!("ZIP finalize failed: {e}"))?;
    Ok(audio_count)
}

fn synthesize_azure_mp3(
    agent: &ureq::Agent,
    region: &str,
    key: &str,
    voice: &str,
    rate_pct: i32,
    text: &str,
) -> Result<Vec<u8>, String> {
    let url = format!("https://{region}.tts.speech.microsoft.com/cognitiveservices/v1");
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let lang = if voice.starts_with("ko-") {
        "ko-KR"
    } else if voice.starts_with("zh-TW") {
        "zh-TW"
    } else if voice.starts_with("zh-HK") {
        "zh-HK"
    } else {
        "zh-CN"
    };
    let inner = if rate_pct == 0 {
        escaped
    } else {
        format!("<prosody rate='{rate_pct:+}%'>{escaped}</prosody>")
    };
    let ssml = format!(
        "<speak version='1.0' xml:lang='{lang}'><voice name='{voice}'>{inner}</voice></speak>"
    );

    let mut resp = agent
        .post(&url)
        .header("Ocp-Apim-Subscription-Key", key)
        .header("Content-Type", "application/ssml+xml")
        .header("X-Microsoft-OutputFormat", FORMAT)
        .send(ssml)
        .map_err(|e| format!("Azure TTS connection failed: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(format!(
            "Azure TTS returned HTTP {status} (check region “{region}” & key)"
        ));
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(16 << 20)
        .read_to_vec()
        .map_err(|e| format!("Azure TTS audio read failed: {e}"))?;
    if bytes.is_empty() {
        return Err("Azure TTS returned empty audio".to_owned());
    }
    Ok(bytes)
}

fn fetch_or_cache_mp3(
    agent: &ureq::Agent,
    dir: &std::path::Path,
    region: &str,
    key: &str,
    voice: &str,
    rate_pct: i32,
    text: &str,
) -> Result<Vec<u8>, String> {
    let canonical_h = azure_clip_hash(voice, rate_pct, text);
    let file = dir.join(format!("{canonical_h:016x}.mp3"));
    if let Ok(bytes) = std::fs::read(&file)
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }
    // Check legacy desktop `|`-hashed filename and migrate on hit so synced devices can share it.
    let legacy_input = if rate_pct == 0 {
        format!("{voice}|{text}")
    } else {
        format!("{voice}|{rate_pct}|{text}")
    };
    let legacy_h = hanstat_reading_core::xxh64::xxh64(legacy_input.as_bytes(), 0);
    let legacy_file = dir.join(format!("{legacy_h:016x}.mp3"));
    if let Ok(bytes) = std::fs::read(&legacy_file)
        && !bytes.is_empty()
    {
        let _ = std::fs::write(&file, &bytes);
        save_azure_speech_profile(dir, voice, rate_pct);
        return Ok(bytes);
    }

    let bytes = synthesize_azure_mp3(agent, region, key, voice, rate_pct, text)?;
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&file, &bytes);
    save_azure_speech_profile(dir, voice, rate_pct);
    Ok(bytes)
}

pub fn decode_mp3_mono(bytes: Vec<u8>) -> Result<(Vec<f32>, u32), String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let bad = |e: Error| format!("MP3 decode error: {e}");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(bad)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "No audio track in MP3".to_owned())?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| "No audio codec params in MP3".to_owned())?
        .clone();
    let track_id = track.id;
    let mut rate = params.sample_rate.unwrap_or(24_000);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(bad)?;

    let mut out = Vec::new();
    let mut buf: Vec<f32> = Vec::new();
    while let Some(packet) = format.next_packet().map_err(bad)? {
        if packet.track_id != track_id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(bad(e)),
        };
        rate = audio.spec().rate();
        let ch = audio.spec().channels().count().max(1);
        buf.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut buf);
        if ch == 1 {
            out.extend_from_slice(&buf);
        } else {
            out.extend(
                buf.chunks_exact(ch)
                    .map(|f| f.iter().sum::<f32>() / ch as f32),
            );
        }
    }
    Ok((out, rate))
}

fn select_output_device() -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let host = cpal::default_host();
    let default_dev = host.default_output_device();
    let mut default_err: Option<String> = None;

    if let Some(ref dev) = default_dev {
        match dev.default_output_config() {
            Ok(cfg) => return Ok((dev.clone(), cfg)),
            Err(e) => default_err = Some(format!("Audio config error: {e}")),
        }
    }

    // Fallback for Windows WASAPI `RPC_E_CHANGED_MODE` (cpal#1402) after Bluetooth
    // / audio endpoint switches: `default_output_device()` can fail permanently on
    // thread-pool STA conflicts, while explicitly enumerated `output_devices()`
    // activate directly via `IMMDevice::Activate` and keep working.
    let target_id = default_dev.as_ref().and_then(|d| d.id().ok());
    let target_name = default_dev
        .as_ref()
        .and_then(|d| d.description().ok())
        .map(|desc| desc.name().to_owned());

    if let Ok(devs) = host.output_devices() {
        let mut preferred = Vec::new();
        let mut others = Vec::new();
        for dev in devs {
            let matches_id = target_id
                .as_ref()
                .is_some_and(|tid| dev.id().ok().as_ref() == Some(tid));
            let matches_name = target_name.as_ref().is_some_and(|tn| {
                dev.description()
                    .ok()
                    .is_some_and(|desc| desc.name() == tn.as_str())
            });
            if matches_id || matches_name {
                preferred.push(dev);
            } else {
                others.push(dev);
            }
        }
        for dev in preferred.into_iter().chain(others) {
            if let Ok(cfg) = dev.default_output_config() {
                return Ok((dev, cfg));
            }
        }
    }

    Err(default_err.unwrap_or_else(|| "No audio output device found".to_owned()))
}

#[allow(clippy::too_many_arguments)]
fn build_typed_output_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    data: Arc<Vec<f32>>,
    pos: Arc<Mutex<usize>>,
    finished: Arc<AtomicBool>,
    stream_lost: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    skip_req: Arc<AtomicIsize>,
) -> Result<cpal::Stream, String> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels.max(1) as usize;
    let err_cb = {
        let stream_lost = stream_lost.clone();
        move |_e: cpal::Error| {
            stream_lost.store(true, Ordering::SeqCst);
        }
    };

    macro_rules! build {
        ($t:ty) => {{
            let data_c = data.clone();
            let pos_c = pos.clone();
            let fin_c = finished.clone();
            let stop_c = stop.clone();
            let paused_c = paused.clone();
            let skip_c = skip_req.clone();
            device.build_output_stream::<$t, _, _>(
                config,
                move |out: &mut [$t], _| {
                    let silence = <$t as cpal::Sample>::from_sample(0.0f32);
                    if stop_c.load(Ordering::Relaxed) || skip_c.load(Ordering::Relaxed) != 0 {
                        out.fill(silence);
                        fin_c.store(true, Ordering::Relaxed);
                        return;
                    }
                    if paused_c.load(Ordering::Relaxed) {
                        out.fill(silence);
                        return;
                    }
                    let mut p = pos_c.lock().unwrap();
                    for frame in out.chunks_mut(channels) {
                        if *p >= data_c.len() {
                            frame.fill(silence);
                            fin_c.store(true, Ordering::Relaxed);
                        } else {
                            let sample = <$t as cpal::Sample>::from_sample(data_c[*p]);
                            frame.fill(sample);
                            *p += 1;
                        }
                    }
                },
                err_cb,
                None,
            )
        }};
    }

    use cpal::SampleFormat as F;
    match format {
        F::F32 => build!(f32),
        F::F64 => build!(f64),
        F::I16 => build!(i16),
        F::U16 => build!(u16),
        F::I32 => build!(i32),
        F::U32 => build!(u32),
        F::I8 => build!(i8),
        F::U8 => build!(u8),
        other => return Err(format!("Unsupported audio output format: {other}")),
    }
    .map_err(|e| format!("Audio stream failed: {e}"))
}

fn play_samples_blocking(
    samples: &[f32],
    src_rate: u32,
    stop: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    skip_req: &Arc<AtomicIsize>,
    speed_bits: &Arc<AtomicU32>,
) -> Result<(), String> {
    play_samples_blocking_with_start(
        samples, src_rate, stop, paused, skip_req, speed_bits, None, false,
    )
}

#[allow(clippy::too_many_arguments)]
fn play_samples_blocking_with_start(
    samples: &[f32],
    src_rate: u32,
    stop: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    skip_req: &Arc<AtomicIsize>,
    speed_bits: &Arc<AtomicU32>,
    mut on_start: Option<Box<dyn FnOnce() + Send>>,
    drain_tail: bool,
) -> Result<(), String> {
    if samples.is_empty() {
        return Ok(());
    }

    // Pitch-preserving WSOLA time-stretch once; resampling happens per output device
    // so mid-clip Bluetooth disconnects can seamlessly resume on a new sample rate.
    let speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.6, 2.0);
    let stretched = hanstat::tts_core::audio::stretch_owned(samples.to_vec(), src_rate, speed);
    if stretched.is_empty() {
        return Ok(());
    }

    let mut resume_idx = 0usize;
    for attempt in 0..3 {
        if stop.load(Ordering::Relaxed)
            || skip_req.load(Ordering::Relaxed) != 0
            || resume_idx >= stretched.len()
        {
            return Ok(());
        }

        let (device, supported) = match select_output_device() {
            Ok(pair) => pair,
            Err(_) if attempt < 2 => {
                // Give Windows/macOS a moment to finish switching default output devices
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Err(e) => return Err(e),
        };
        let out_rate = supported.sample_rate();
        let ready = hanstat::tts_core::audio::resample_owned(
            stretched[resume_idx..].to_vec(),
            src_rate,
            out_rate,
        );
        if ready.is_empty() {
            return Ok(());
        }
        let ready_len = ready.len();
        let data = Arc::new(ready);
        let pos = Arc::new(Mutex::new(0usize));
        let finished = Arc::new(AtomicBool::new(false));
        let stream_lost = Arc::new(AtomicBool::new(false));

        let stream = match build_typed_output_stream(
            &device,
            supported,
            data,
            pos.clone(),
            finished.clone(),
            stream_lost.clone(),
            stop.clone(),
            paused.clone(),
            skip_req.clone(),
        ) {
            Ok(s) => s,
            Err(_) if attempt < 2 => {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Err(e) => return Err(e),
        };

        if let Err(e) = stream.play() {
            if attempt < 2 {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            return Err(format!("Audio play failed: {e}"));
        }

        let play_started_at = std::time::Instant::now();
        if let Some(cb) = on_start.take() {
            cb();
        }

        while !finished.load(Ordering::Relaxed)
            && !stream_lost.load(Ordering::Relaxed)
            && !stop.load(Ordering::Relaxed)
            && skip_req.load(Ordering::Relaxed) == 0
        {
            std::thread::sleep(Duration::from_millis(25));
        }

        if drain_tail
            && finished.load(Ordering::Relaxed)
            && !stream_lost.load(Ordering::Relaxed)
            && !stop.load(Ordering::Relaxed)
            && skip_req.load(Ordering::Relaxed) == 0
        {
            let clip_dur = Duration::from_secs_f64(ready_len as f64 / out_rate.max(1) as f64);
            let drain_end = play_started_at + clip_dur + Duration::from_millis(80);
            while std::time::Instant::now() < drain_end
                && !stop.load(Ordering::Relaxed)
                && !stream_lost.load(Ordering::Relaxed)
                && skip_req.load(Ordering::Relaxed) == 0
            {
                std::thread::sleep(Duration::from_millis(15));
            }
        }

        if !stream_lost.load(Ordering::Relaxed)
            || finished.load(Ordering::Relaxed)
            || stop.load(Ordering::Relaxed)
            || skip_req.load(Ordering::Relaxed) != 0
        {
            return Ok(());
        }

        // Device disappeared mid-clip (e.g. Bluetooth headphones disconnected):
        // drop the dead stream, advance `resume_idx`, and retry on the new output device.
        drop(stream);
        let played = pos.lock().map(|g| *g).unwrap_or(0).min(ready_len);
        let remaining = stretched.len().saturating_sub(resume_idx);
        let advance = ((played as f64 / ready_len.max(1) as f64) * remaining as f64) as usize;
        resume_idx = (resume_idx + advance).min(stretched.len());
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

struct NativeCue {
    para_idx: usize,
    range: std::ops::Range<usize>,
    start_sample: usize,
    end_sample: usize,
}

struct NativeTrack {
    pcm: Vec<f32>,
    rate: u32,
    cues: Vec<NativeCue>,
}

impl NativeTrack {
    fn only_slide(mut self, slide: usize) -> Result<Self, String> {
        // An untimed chapter fallback has an empty range. Never play the
        // entire recording in response to a single-line request.
        self.cues
            .retain(|c| c.para_idx == slide && !c.range.is_empty());
        let Some(first) = self.cues.first() else {
            return Err("No synchronized narration for this line.".into());
        };
        let start = first.start_sample;
        let end = self.cues.last().unwrap().end_sample;
        self.pcm.truncate(end);
        self.pcm.drain(..start);
        for cue in &mut self.cues {
            cue.start_sample -= start;
            cue.end_sample -= start;
        }
        Ok(self)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_continuous_output_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    data: Arc<Vec<f32>>,
    pos: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
    stream_lost: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels.max(1) as usize;
    let out_rate = config.sample_rate.max(1) as f32;
    let err_cb = {
        let stream_lost = stream_lost.clone();
        move |_e: cpal::Error| {
            stream_lost.store(true, Ordering::SeqCst);
        }
    };

    macro_rules! build {
        ($t:ty) => {{
            let data_c = data.clone();
            let pos_c = pos.clone();
            let fin_c = finished.clone();
            let stop_c = stop.clone();
            let paused_c = paused.clone();
            let mut gain = 0.0f32;
            let fade_step = 1.0f32 / (0.015 * out_rate).max(1.0);
            device.build_output_stream::<$t, _, _>(
                config,
                move |out: &mut [$t], _| {
                    let silence = <$t as cpal::Sample>::from_sample(0.0f32);
                    if stop_c.load(Ordering::Relaxed) {
                        out.fill(silence);
                        fin_c.store(true, Ordering::Relaxed);
                        return;
                    }
                    let is_paused = paused_c.load(Ordering::Relaxed);
                    let start_p = pos_c.load(Ordering::Acquire);
                    let mut p = start_p;
                    for frame in out.chunks_mut(channels) {
                        if is_paused {
                            gain = (gain - fade_step).max(0.0);
                            if gain <= 0.0 || p >= data_c.len() {
                                frame.fill(silence);
                                continue;
                            }
                        } else {
                            gain = (gain + fade_step).min(1.0);
                        }
                        if p >= data_c.len() {
                            frame.fill(silence);
                            fin_c.store(true, Ordering::Relaxed);
                        } else {
                            let sample = <$t as cpal::Sample>::from_sample(data_c[p] * gain);
                            frame.fill(sample);
                            p += 1;
                        }
                    }
                    if p != start_p {
                        // Only commit advanced cursor if the worker didn't seek elsewhere mid-buffer.
                        let _ = pos_c.compare_exchange(
                            start_p,
                            p,
                            Ordering::AcqRel,
                            Ordering::Relaxed,
                        );
                    }
                },
                err_cb,
                None,
            )
        }};
    }

    use cpal::SampleFormat as F;
    match format {
        F::F32 => build!(f32),
        F::F64 => build!(f64),
        F::I16 => build!(i16),
        F::U16 => build!(u16),
        F::I32 => build!(i32),
        F::U32 => build!(u32),
        F::I8 => build!(i8),
        F::U8 => build!(u8),
        other => return Err(format!("Unsupported audio output format: {other}")),
    }
    .map_err(|e| format!("Audio stream failed: {e}"))
}

fn push_completed_native_cue(
    cue: &NativeCue,
    rate: u32,
    speed: f32,
    paragraphs: &[String],
    korean: bool,
    completed_sentences: &Arc<Mutex<Vec<(u64, f64)>>>,
) {
    let clip_text = paragraphs
        .get(cue.para_idx)
        .map(|p| {
            if !cue.range.is_empty()
                && cue.range.end <= p.len()
                && p.is_char_boundary(cue.range.start)
                && p.is_char_boundary(cue.range.end)
            {
                &p[cue.range.clone()]
            } else {
                p.as_str()
            }
        })
        .unwrap_or("");
    let chars = crate::reader_state::count_counted_chars(clip_text, korean);
    let samples = cue.end_sample.saturating_sub(cue.start_sample);
    let audio_secs = (samples as f64 / f64::from(rate.max(1))) / f64::from(speed.clamp(0.6, 2.0));
    if chars > 0
        && audio_secs > 0.05
        && let Ok(mut g) = completed_sentences.lock()
    {
        g.push((chars, audio_secs));
    }
}

/// Play a continuous native chapter track through a single persistent `cpal`
/// stream, advancing sentence highlights and Prev/Next seeks via the sample
/// cursor with zero per-sentence stream teardown or boundary stutters.
#[allow(clippy::too_many_arguments)]
fn play_native_track_blocking(
    track: &NativeTrack,
    start_cue_idx: usize,
    paragraphs: &[String],
    korean: bool,
    stop: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    skip_req: &Arc<AtomicIsize>,
    speed_bits: &Arc<AtomicU32>,
    active_para: &Arc<AtomicUsize>,
    active_sentence: &ActiveSentence,
    completed_sentences: &Arc<Mutex<Vec<(u64, f64)>>>,
) -> Result<(), String> {
    if track.pcm.is_empty() || track.cues.is_empty() || track.rate == 0 {
        return Ok(());
    }

    let mut cur_cue = start_cue_idx.min(track.cues.len() - 1);
    let mut resume_src = track.cues[cur_cue].start_sample.min(track.pcm.len());
    let mut last_reported_cue: Option<usize> = None;

    let set_active = |ci: usize| {
        let cue = &track.cues[ci];
        active_para.store(cue.para_idx, Ordering::Relaxed);
        if let Ok(mut g) = active_sentence.lock() {
            *g = (!cue.range.is_empty()).then(|| (cue.para_idx, cue.range.clone()));
        }
    };
    set_active(cur_cue);

    let mut device_retries = 0u32;
    while !stop.load(Ordering::Relaxed) && resume_src < track.pcm.len() {
        let applied_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.6, 2.0);
        let stretched =
            hanstat::tts_core::audio::stretch_owned(track.pcm.clone(), track.rate, applied_speed);
        if stretched.is_empty() {
            return Ok(());
        }

        let (device, supported) = match select_output_device() {
            Ok(pair) => {
                device_retries = 0;
                pair
            }
            Err(_) if device_retries < 2 => {
                device_retries += 1;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Err(e) => return Err(e),
        };
        let out_rate = supported.sample_rate();
        let ready = hanstat::tts_core::audio::resample_owned(stretched, track.rate, out_rate);
        if ready.is_empty() {
            return Ok(());
        }
        let ready_len = ready.len();
        let src_len = track.pcm.len().max(1);
        let src_to_out = |s: usize| -> usize {
            ((s as f64 * ready_len as f64) / src_len as f64)
                .round()
                .clamp(0.0, ready_len as f64) as usize
        };
        let out_to_src = |o: usize| -> usize {
            ((o as f64 * src_len as f64) / ready_len.max(1) as f64)
                .round()
                .clamp(0.0, src_len as f64) as usize
        };

        let start_out = src_to_out(resume_src).min(ready_len);
        let data = Arc::new(ready);
        let pos = Arc::new(AtomicUsize::new(start_out));
        let finished = Arc::new(AtomicBool::new(start_out >= ready_len));
        let stream_lost = Arc::new(AtomicBool::new(false));

        let stream = match build_continuous_output_stream(
            &device,
            supported,
            data,
            pos.clone(),
            finished.clone(),
            stream_lost.clone(),
            stop.clone(),
            paused.clone(),
        ) {
            Ok(s) => s,
            Err(_) if device_retries < 2 => {
                device_retries += 1;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Err(e) => return Err(e),
        };
        if let Err(e) = stream.play() {
            if device_retries < 2 {
                device_retries += 1;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            return Err(format!("Audio play failed: {e}"));
        }

        let mut need_rebuild = false;
        while !stop.load(Ordering::Relaxed)
            && !finished.load(Ordering::Relaxed)
            && !stream_lost.load(Ordering::Relaxed)
        {
            let delta = skip_req.swap(0, Ordering::SeqCst);
            if delta != 0 {
                let target = if delta < 0 {
                    cur_cue.saturating_sub((-delta) as usize)
                } else {
                    cur_cue.saturating_add(delta as usize)
                };
                if target >= track.cues.len() {
                    return Ok(());
                }
                cur_cue = target;
                let target_out = src_to_out(track.cues[cur_cue].start_sample);
                pos.store(target_out, Ordering::SeqCst);
                finished.store(target_out >= ready_len, Ordering::SeqCst);
                set_active(cur_cue);
                continue;
            }

            let cur_out = pos.load(Ordering::Acquire).min(ready_len);
            let cur_src = out_to_src(cur_out);

            // Live playback speed adjustment: rebuild stretched buffer at current position.
            let live_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.6, 2.0);
            if (live_speed - applied_speed).abs() > 0.005 {
                resume_src = cur_src;
                need_rebuild = true;
                break;
            }

            // Update active sentence highlight & report sequentially completed sentences.
            let matched = track
                .cues
                .iter()
                .rposition(|c| cur_src >= c.start_sample)
                .unwrap_or(0);
            if matched != cur_cue {
                if matched > cur_cue {
                    for done_ci in cur_cue..matched {
                        if last_reported_cue != Some(done_ci) {
                            push_completed_native_cue(
                                &track.cues[done_ci],
                                track.rate,
                                applied_speed,
                                paragraphs,
                                korean,
                                completed_sentences,
                            );
                            last_reported_cue = Some(done_ci);
                        }
                    }
                }
                cur_cue = matched;
                set_active(cur_cue);
            }

            std::thread::sleep(Duration::from_millis(20));
        }

        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }

        if finished.load(Ordering::Relaxed) && !stream_lost.load(Ordering::Relaxed) {
            if last_reported_cue != Some(cur_cue) {
                push_completed_native_cue(
                    &track.cues[cur_cue],
                    track.rate,
                    applied_speed,
                    paragraphs,
                    korean,
                    completed_sentences,
                );
            }
            // Let the OS audio buffer finish draining the final syllable cleanly.
            let drain_deadline = std::time::Instant::now() + Duration::from_millis(90);
            while std::time::Instant::now() < drain_deadline
                && !stop.load(Ordering::Relaxed)
                && !stream_lost.load(Ordering::Relaxed)
            {
                std::thread::sleep(Duration::from_millis(15));
            }
            return Ok(());
        }

        if need_rebuild {
            drop(stream);
            continue;
        }

        // Device disappeared mid-chapter (e.g. Bluetooth headphones disconnected):
        // resume seamlessly on the new default output device at the exact source sample.
        let played_out = pos.load(Ordering::Acquire).min(ready_len);
        resume_src = out_to_src(played_out);
        drop(stream);
        device_retries += 1;
        if device_retries > 3 {
            return Err("Audio output device was disconnected".to_owned());
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    Ok(())
}

/// Extract DuChinese lesson id from an EPUB spine entry (`OEBPS/l1442.xhtml` -> `"1442"`).
fn lesson_from_spine(spine_path: &str) -> Option<String> {
    let file = spine_path.rsplit('/').next()?;
    let id = file.strip_prefix('l')?.strip_suffix(".xhtml")?;
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        Some(id.to_owned())
    } else {
        None
    }
}

fn has_smil_overlay(native: Option<&NativeAudioCtx>) -> bool {
    let Some(ctx) = native else { return false };
    let (Some(epub), Some(href)) = (&ctx.epub, &ctx.spine_href) else {
        return false;
    };
    epub.overlays.contains_key(href)
}

/// Locate `(mp3_path, optional_crd_path)` for DuChinese or imported `.hbook` native chapter audio.
fn find_duchinese_audio_files(
    book_id: &str,
    chapter_idx: usize,
    native: Option<&NativeAudioCtx>,
) -> Option<(PathBuf, Option<PathBuf>)> {
    use hanstat::duchinese_core::store as du_store;

    // 1. Imported `.hbook` native audio directory (`cache/tts/{book_id}/native/{spine}.mp3`)
    if !book_id.is_empty() && book_id.chars().all(|c| c.is_ascii_hexdigit()) {
        let dir = hanstat::models::cache_dir()
            .join("tts")
            .join(book_id)
            .join("native");
        let spine_candidates: Vec<usize> = match native {
            Some(ctx) if ctx.spine_idx != chapter_idx => vec![ctx.spine_idx, chapter_idx],
            _ => vec![chapter_idx],
        };
        for idx in spine_candidates {
            let mp3 = dir.join(format!("{idx}.mp3"));
            if mp3.is_file() {
                let crd = dir.join(format!("{idx}.json"));
                return Some((mp3, crd.is_file().then_some(crd)));
            }
        }
    }

    // 2. DuChinese cache (`cache/duchinese/audio/{lesson}-{hash}.mp3` + `crd/{lesson}-{hash}.json`)
    let ctx = native?;
    let href = ctx.spine_href.as_deref()?;
    let lesson = lesson_from_spine(href)?;
    let root = du_store::cache_root();
    let records = du_store::Records::load();
    let (crd_hash, audio_hash) = records
        .by_path(&ctx.book_path)
        .and_then(|rec| rec.chapters.iter().find(|c| c.lesson == lesson))
        .map(|c| (c.crd.as_str(), c.audio.as_str()))
        .unwrap_or(("", ""));

    let mp3 = (!audio_hash.is_empty())
        .then(|| du_store::audio_path(&root, &lesson, audio_hash))
        .filter(|p| p.is_file())
        .or_else(|| du_store::find_lesson_file(&root.join("audio"), &lesson, "mp3"))?;
    let crd = (!crd_hash.is_empty())
        .then(|| du_store::crd_path(&root, &lesson, crd_hash))
        .filter(|p| p.is_file())
        .or_else(|| du_store::find_lesson_file(&root.join("crd"), &lesson, "json"));
    Some((mp3, crd))
}

/// Identify the human-readable source label for built-in/native narration on
/// this chapter (`"DuChinese audio"`, `"Slow Chinese audio"`, `"두루책방 audio"`,
/// `"EPUB narration"`, or `"Book audio"`), or `None` if only TTS is available.
pub fn native_audio_label(
    book_id: &str,
    chapter_idx: usize,
    native: Option<&NativeAudioCtx>,
) -> Option<&'static str> {
    if has_smil_overlay(native) {
        let epub = native.and_then(|c| c.epub.as_deref());
        return Some(if epub.is_some_and(|e| e.slow_chinese) {
            "Slow Chinese audio"
        } else if epub.is_some_and(|e| e.duru) {
            "두루책방 audio"
        } else if epub.is_some_and(|e| e.duchinese) {
            "DuChinese audio"
        } else {
            "EPUB narration"
        });
    }
    if find_duchinese_audio_files(book_id, chapter_idx, native).is_some() {
        let epub = native.and_then(|c| c.epub.as_deref());
        return Some(if epub.is_some_and(|e| e.slow_chinese) {
            "Slow Chinese audio"
        } else if epub.is_some_and(|e| e.duru) {
            "두루책방 audio"
        } else if epub.is_some_and(|e| e.duchinese) {
            "DuChinese audio"
        } else {
            "Book audio"
        });
    }
    None
}

#[allow(dead_code)]
fn has_native_audio(book_id: &str, chapter_idx: usize, native: Option<&NativeAudioCtx>) -> bool {
    native_audio_label(book_id, chapter_idx, native).is_some()
}

fn parse_smil_time(value: &str) -> Option<f64> {
    let value = value.strip_prefix("npt=").unwrap_or(value).trim();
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

/// Find the quietest sample index in `[approx - 50ms, approx]` so random-access
/// jumps land in the pause just before a sentence's first syllable rather than
/// cutting into the syllable itself.
fn quiet_cut_before(pcm: &[f32], approx: usize, rate: u32) -> usize {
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

fn strip_ws(s: &str) -> Vec<char> {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Resolve EPUB 3 Media Overlays (SMIL — e.g. Slow Chinese / 두루책방) into a
/// single continuous PCM track with per-sentence cues for gapless playback.
fn resolve_smil_track(
    epub: &hanstat_reading_core::epub::Epub,
    spine_href: &str,
    flat_sents: &[(usize, std::ops::Range<usize>, String)],
    start_para: usize,
) -> Option<NativeTrack> {
    use hanstat_reading_core::epub as epub_mod;
    use std::collections::HashMap;

    let smil_path = epub.overlays.get(spine_href)?;
    let timing_xml = epub.read_text(smil_path)?;
    let markup_xml = epub.read_text(spine_href)?;
    let timing = roxmltree::Document::parse(&timing_xml).ok()?;
    let markup = roxmltree::Document::parse_with_options(&markup_xml, epub_mod::xml_opts()).ok()?;
    let base = epub_mod::dir_of(smil_path);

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

    let sent_chars: Vec<Vec<char>> = flat_sents.iter().map(|(_, _, s)| strip_ws(s)).collect();
    let mut decoded_files: HashMap<String, (Vec<f32>, u32)> = HashMap::new();
    let mut combined_pcm: Vec<f32> = Vec::new();
    let mut track_rate: u32 = 0;
    let mut cues: Vec<NativeCue> = Vec::new();
    let mut sent_cursor = 0usize;
    let mut last_para = start_para;

    for par in timing
        .descendants()
        .filter(|n| n.has_tag_name(("http://www.w3.org/ns/SMIL", "par")))
    {
        let Some(text_node) = par.children().find(|n| n.tag_name().name() == "text") else {
            continue;
        };
        let Some(audio_node) = par.children().find(|n| n.tag_name().name() == "audio") else {
            continue;
        };
        let Some((html, elem_id)) = text_node.attribute("src").and_then(|s| s.split_once('#'))
        else {
            continue;
        };
        if epub_mod::resolve(base, html) != spine_href {
            continue;
        }
        let Some(audio_src) = audio_node.attribute("src") else {
            continue;
        };
        let audio_file = epub_mod::resolve(base, audio_src);
        let Some(begin) = audio_node
            .attribute("clipBegin")
            .map_or(Some(0.0), parse_smil_time)
        else {
            continue;
        };
        let end_opt = match audio_node.attribute("clipEnd") {
            Some(e) => match parse_smil_time(e) {
                Some(t) => Some(t),
                None => continue,
            },
            None => None,
        };
        if end_opt.is_some_and(|e| e <= begin) {
            continue;
        }

        let (pcm, rate) = match decoded_files.entry(audio_file.clone()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let Some(bytes) = epub.read(e.key()) else {
                    continue;
                };
                let Ok(dec) = decode_mp3_mono(bytes) else {
                    continue;
                };
                e.insert(dec)
            }
        };

        let start_s = (begin * f64::from(*rate)).round() as usize;
        let end_s = end_opt
            .map_or(pcm.len(), |e| (e * f64::from(*rate)).round() as usize)
            .min(pcm.len());
        if start_s >= end_s {
            continue;
        }

        // Match this SMIL `<par>`'s element text onto `flat_sents` for live highlight.
        let spoken = id_text
            .get(elem_id)
            .map(|s| strip_ws(s))
            .unwrap_or_default();
        let (para_idx, range) = if !spoken.is_empty() {
            let probe_len = spoken.len().min(6);
            let probe = &spoken[..probe_len];
            let matched = (sent_cursor..sent_chars.len()).find(|&i| {
                sent_chars[i].windows(probe_len).any(|w| w == probe)
                    || (sent_chars[i].len() >= 3
                        && spoken
                            .windows(sent_chars[i].len().min(6))
                            .any(|w| w == &sent_chars[i][..sent_chars[i].len().min(6)]))
            });
            if let Some(mi) = matched {
                sent_cursor = mi;
                last_para = flat_sents[mi].0;
                (flat_sents[mi].0, flat_sents[mi].1.clone())
            } else {
                (last_para, 0..0)
            }
        } else {
            (last_para, 0..0)
        };

        if track_rate == 0 {
            track_rate = *rate;
        }
        let cue_start = combined_pcm.len();
        if *rate == track_rate {
            combined_pcm.extend_from_slice(&pcm[start_s..end_s]);
        } else {
            let resampled =
                hanstat::tts_core::audio::resample(&pcm[start_s..end_s], *rate, track_rate);
            combined_pcm.extend_from_slice(&resampled);
        }
        let cue_end = combined_pcm.len();
        if cue_start < cue_end {
            cues.push(NativeCue {
                para_idx,
                range,
                start_sample: cue_start,
                end_sample: cue_end,
            });
        }
    }

    (!cues.is_empty() && !combined_pcm.is_empty() && track_rate > 0).then_some(NativeTrack {
        pcm: combined_pcm,
        rate: track_rate,
        cues,
    })
}

/// Build sentence cues directly over a decoded DuChinese chapter PCM buffer
/// (keeping the original waveform intact for gapless single-stream playback).
fn build_duchinese_cues(
    pcm: &[f32],
    rate: u32,
    crd: &hanstat::duchinese_core::data::Crd,
    traditional: bool,
    flat_sents: &[(usize, std::ops::Range<usize>, String)],
) -> Option<Vec<NativeCue>> {
    if flat_sents.is_empty() || pcm.is_empty() || rate == 0 {
        return None;
    }
    for try_trad in [traditional, !traditional] {
        let Some(timing) = hanstat::duchinese_core::data::timing(crd, try_trad) else {
            continue;
        };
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

        let mut matched: Vec<(usize, std::ops::Range<usize>, f64)> = Vec::new();
        let mut cursor = 0usize;
        for (p_idx, range, text) in flat_sents {
            let want = strip_ws(text);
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
                .or_else(|| {
                    // Retry from the beginning for out-of-order transcript text.
                    find_from(0, &want)
                });
            let Some((m_start, m_end)) = hit else {
                continue;
            };
            if let Some(start_s) = crd_times[m_start..m_end].iter().flatten().copied().next() {
                matched.push((*p_idx, range.clone(), start_s));
                cursor = m_end;
            }
        }

        if !matched.is_empty() {
            let total_samples = pcm.len();
            let mut starts = Vec::with_capacity(matched.len());
            for (i, &(_, _, start_secs)) in matched.iter().enumerate() {
                let raw_start = (start_secs * f64::from(rate)).round() as usize;
                let s = if i == 0 && start_secs <= 0.1 {
                    0
                } else {
                    quiet_cut_before(pcm, raw_start, rate)
                };
                let prev = starts.last().copied().unwrap_or(0);
                starts.push(s.max(prev).min(total_samples));
            }
            let mut cues = Vec::with_capacity(matched.len());
            for i in 0..matched.len() {
                let (p_idx, ref range, _) = matched[i];
                let start_sample = starts[i];
                let end_sample = starts.get(i + 1).copied().unwrap_or(total_samples);
                if start_sample < end_sample {
                    cues.push(NativeCue {
                        para_idx: p_idx,
                        range: range.clone(),
                        start_sample,
                        end_sample,
                    });
                }
            }
            if !cues.is_empty() {
                return Some(cues);
            }
        }
    }
    None
}

/// Resolve DuChinese `.mp3` + `.crd` syllable timing into a continuous native track.
fn resolve_duchinese_track(
    mp3_path: &std::path::Path,
    crd_path: Option<&std::path::Path>,
    traditional: bool,
    flat_sents: &[(usize, std::ops::Range<usize>, String)],
    start_para: usize,
) -> Result<NativeTrack, String> {
    let mp3_bytes =
        std::fs::read(mp3_path).map_err(|e| format!("Cannot read native audio: {e}"))?;
    let (pcm, rate) = decode_mp3_mono(mp3_bytes)?;
    if pcm.is_empty() || rate == 0 {
        return Err("Native audio file is empty".to_owned());
    }

    if let Some(crd_file) = crd_path
        && let Ok(crd_bytes) = std::fs::read(crd_file)
        && let Ok(crd) = hanstat::duchinese_core::data::Crd::parse(&crd_bytes)
        && let Some(cues) = build_duchinese_cues(&pcm, rate, &crd, traditional, flat_sents)
    {
        return Ok(NativeTrack { pcm, rate, cues });
    }

    let total = pcm.len();
    Ok(NativeTrack {
        pcm,
        rate,
        cues: vec![NativeCue {
            para_idx: start_para,
            range: 0..0,
            start_sample: 0,
            end_sample: total,
        }],
    })
}

fn resolve_native_track(
    book_id: &str,
    chapter_idx: usize,
    native: Option<&NativeAudioCtx>,
    traditional: bool,
    flat_sents: &[(usize, std::ops::Range<usize>, String)],
    start_para: usize,
) -> Result<Option<NativeTrack>, String> {
    if let Some(ctx) = native
        && let (Some(epub), Some(href)) = (&ctx.epub, &ctx.spine_href)
        && epub.overlays.contains_key(href)
        && let Some(track) = resolve_smil_track(epub, href, flat_sents, start_para)
    {
        return Ok(Some(track));
    }
    if let Some((mp3, crd)) = find_duchinese_audio_files(book_id, chapter_idx, native) {
        return resolve_duchinese_track(&mp3, crd.as_deref(), traditional, flat_sents, start_para)
            .map(Some);
    }
    Ok(None)
}

/// Context needed to resolve native chapter narration (DuChinese / SMIL / `.hbook`)
/// and/or Read Aloud TTS clips when creating an Anki card.
#[derive(Clone)]
pub struct CardAudioContext {
    pub book_id: String,
    pub chapter_idx: usize,
    pub para_idx: usize,
    /// Byte range of the extracted sentence inside `chapter_paragraphs[para_idx]`.
    pub sentence_byte_range: Option<std::ops::Range<usize>>,
    /// Speakable chapter paragraphs aligned by `para_idx` (English translations blanked).
    pub chapter_paragraphs: Vec<String>,
    pub traditional: bool,
    pub korean: bool,
    pub native: Option<NativeAudioCtx>,
    pub tts_config: TtsConfig,
}

/// Encoded audio clip ready to upload to AnkiConnect via `storeMediaFile`.
#[derive(Clone, Debug)]
pub struct CardAudioClip {
    pub media_name: String,
    pub bytes: Vec<u8>,
}

/// Trim leading and trailing silence from a sentence PCM clip, keeping a natural
/// 80 ms leading / 100 ms trailing margin so speech onsets and tails aren't clipped.
fn trim_silence(pcm: &[f32], rate: u32) -> &[f32] {
    if pcm.is_empty() || rate == 0 {
        return pcm;
    }
    const THRESH: f32 = 0.012;
    let Some(first) = pcm.iter().position(|s| s.abs() >= THRESH) else {
        return pcm;
    };
    let last = pcm.iter().rposition(|s| s.abs() >= THRESH).unwrap_or(first);
    let pad_lead = (rate as usize * 80) / 1000;
    let pad_trail = (rate as usize * 100) / 1000;
    let start = first.saturating_sub(pad_lead);
    let end = (last + 1 + pad_trail).min(pcm.len());
    &pcm[start..end]
}

fn encode_card_clip_opus(pcm: &[f32], rate: u32) -> Result<Vec<u8>, String> {
    let trimmed = trim_silence(pcm, rate);
    if trimmed.is_empty() {
        return Err("Extracted audio clip is empty".to_owned());
    }
    let resampled;
    let at_opus_rate: &[f32] = if rate == hanstat::tts_core::opus::RATE {
        trimmed
    } else {
        resampled =
            hanstat::tts_core::audio::resample(trimmed, rate, hanstat::tts_core::opus::RATE);
        &resampled
    };
    let i16s: Vec<i16> = at_opus_rate
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();
    hanstat::tts_core::opus::encode(&i16s)
}

/// Find the `[start_sample, end_sample)` span in `cues` corresponding to the target sentence.
fn find_native_sentence_sample_range(
    cues: &[NativeCue],
    paragraphs: &[String],
    para_idx: usize,
    sentence_byte_range: Option<&std::ops::Range<usize>>,
    sentence: &str,
) -> Option<(usize, usize)> {
    // 1. Exact paragraph + byte-range overlap match (also merges split clauses of a long sentence).
    if let Some(sr) = sentence_byte_range
        && sr.start < sr.end
    {
        let mut first_s: Option<usize> = None;
        let mut last_e: usize = 0;
        for cue in cues {
            if cue.para_idx == para_idx
                && !cue.range.is_empty()
                && cue.range.start < sr.end
                && cue.range.end > sr.start
            {
                if first_s.is_none() {
                    first_s = Some(cue.start_sample);
                }
                last_e = last_e.max(cue.end_sample);
            }
        }
        if let Some(s) = first_s
            && last_e > s
        {
            return Some((s, last_e));
        }
    }

    // 2. Whitespace-stripped text match (same paragraph first, then whole chapter).
    let want = strip_ws(sentence);
    if want.is_empty() {
        return None;
    }
    let match_in = |only_para: Option<usize>| -> Option<(usize, usize)> {
        let mut first_sub: Option<usize> = None;
        let mut last_sub_e: usize = 0;
        for cue in cues {
            if let Some(p) = only_para
                && cue.para_idx != p
            {
                continue;
            }
            if cue.range.is_empty() {
                continue;
            }
            let Some(para) = paragraphs.get(cue.para_idx) else {
                continue;
            };
            let Some(slice) = para.get(cue.range.clone()) else {
                continue;
            };
            let cue_chars = strip_ws(slice);
            if cue_chars.is_empty() {
                continue;
            }
            if cue_chars == want
                || (cue_chars.len() >= want.len()
                    && cue_chars.windows(want.len()).any(|w| w == want.as_slice()))
            {
                return Some((cue.start_sample, cue.end_sample));
            }
            if want.len() > cue_chars.len()
                && want
                    .windows(cue_chars.len())
                    .any(|w| w == cue_chars.as_slice())
            {
                if first_sub.is_none() {
                    first_sub = Some(cue.start_sample);
                }
                last_sub_e = last_sub_e.max(cue.end_sample);
            }
        }
        first_sub
            .filter(|&s| last_sub_e > s)
            .map(|s| (s, last_sub_e))
    };

    match_in(Some(para_idx)).or_else(|| match_in(None))
}

/// Extract an Anki `{sentence-audio}` clip from native chapter narration
/// (DuChinese `.mp3` + `.crd`, imported `.hbook` native audio, or EPUB 3 SMIL overlays).
/// Returns `Ok(None)` when native narration is disabled, unavailable for this chapter,
/// or doesn't cover the sentence (e.g. non-spoken heading or English translation),
/// allowing the caller to fall back to TTS.
pub fn resolve_card_native_sentence_audio(
    ctx: &CardAudioContext,
    sentence: &str,
) -> Result<Option<CardAudioClip>, String> {
    let clean = sentence.trim();
    if !ctx.tts_config.prefer_duchinese_audio || clean.is_empty() {
        return Ok(None);
    }
    let mut flat_sents = Vec::new();
    for (pi, p) in ctx.chapter_paragraphs.iter().enumerate() {
        for (range, text) in split_spoken_sentences(p, ctx.korean) {
            flat_sents.push((pi, range, text));
        }
    }
    if flat_sents.is_empty() {
        return Ok(None);
    }
    let Some(track) = resolve_native_track(
        &ctx.book_id,
        ctx.chapter_idx,
        ctx.native.as_ref(),
        ctx.traditional,
        &flat_sents,
        0,
    )?
    else {
        return Ok(None);
    };
    let Some((start_sample, end_sample)) = find_native_sentence_sample_range(
        &track.cues,
        &ctx.chapter_paragraphs,
        ctx.para_idx,
        ctx.sentence_byte_range.as_ref(),
        clean,
    ) else {
        return Ok(None);
    };
    let end = end_sample.min(track.pcm.len());
    if start_sample >= end {
        return Ok(None);
    }
    let ogg = encode_card_clip_opus(&track.pcm[start_sample..end], track.rate)?;
    let key = format!(
        "{}\u{1}{}\u{1}{start_sample}\u{1}{end}\u{1}{clean}",
        ctx.book_id, ctx.chapter_idx
    );
    let h = hanstat_reading_core::xxh64::xxh64(key.as_bytes(), 0);
    Ok(Some(CardAudioClip {
        media_name: format!("hanstat_du_{h:016x}.opus"),
        bytes: ogg,
    }))
}

/// Resolve an Anki `{audio}` (word) or `{sentence-audio}` (sentence fallback) clip
/// using the active language slot's Read Aloud voice (reusing cached clips when available).
/// Returns `Ok(None)` if no voice is configured (no Azure key / no local Qwen3-TTS model).
pub fn resolve_card_tts_audio(
    ctx: &CardAudioContext,
    text: &str,
    is_sentence: bool,
) -> Result<Option<CardAudioClip>, String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Ok(None);
    }
    let want_slot = if ctx.korean {
        VoiceLangSlot::Korean
    } else if ctx.traditional {
        VoiceLangSlot::Traditional
    } else {
        VoiceLangSlot::Simplified
    };
    let tts_cfg = if ctx.tts_config.active_slot == want_slot {
        ctx.tts_config.clone()
    } else {
        TtsConfig::load_for_slot(want_slot)
    };
    let cache_dir = if is_sentence && !ctx.book_id.is_empty() {
        book_audio_cache_dir(&ctx.book_id)
    } else {
        hanstat::models::cache_dir().join("tts").join("anki-words")
    };

    match tts_cfg.source {
        TtsSource::Azure => {
            let voice = tts_cfg.active_azure_voice();
            let rate = tts_cfg.azure_rate;
            let h = azure_clip_hash(voice, rate, clean);
            let file = cache_dir.join(format!("{h:016x}.mp3"));
            if let Ok(bytes) = std::fs::read(&file)
                && !bytes.is_empty()
            {
                return Ok(Some(CardAudioClip {
                    media_name: format!("hanstat_{h:016x}.mp3"),
                    bytes,
                }));
            }
            if is_sentence {
                let legacy_input = if rate == 0 {
                    format!("{voice}|{clean}")
                } else {
                    format!("{voice}|{rate}|{clean}")
                };
                let legacy_h = hanstat_reading_core::xxh64::xxh64(legacy_input.as_bytes(), 0);
                let legacy_file = cache_dir.join(format!("{legacy_h:016x}.mp3"));
                if let Ok(bytes) = std::fs::read(&legacy_file)
                    && !bytes.is_empty()
                {
                    return Ok(Some(CardAudioClip {
                        media_name: format!("hanstat_{h:016x}.mp3"),
                        bytes,
                    }));
                }
            }
            let Some(key) = AZURE_SLOT.load()? else {
                return Ok(None);
            };
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(20)))
                .http_status_as_error(false)
                .build()
                .into();
            let bytes = fetch_or_cache_mp3(
                &agent,
                &cache_dir,
                &tts_cfg.region,
                &key,
                voice,
                rate,
                clean,
            )?;
            Ok(Some(CardAudioClip {
                media_name: format!("hanstat_{h:016x}.mp3"),
                bytes,
            }))
        }
        TtsSource::Local => {
            let ls = hanstat::tts_core::local::LocalSettings {
                speaker: tts_cfg.local_speaker.clone(),
                designed: tts_cfg.local_designed.clone(),
                instruct: tts_cfg.local_instruct.clone(),
                temperature: tts_cfg.local_temperature,
                top_k: tts_cfg.local_top_k,
                top_p: tts_cfg.local_top_p,
                repetition_penalty: tts_cfg.local_repetition_penalty,
                chunk_chars: tts_cfg.local_chunk_chars,
                parallel: tts_cfg.local_parallel,
                seed: tts_cfg.local_seed,
                korean: want_slot == VoiceLangSlot::Korean,
                ..Default::default()
            };
            let key_prefix = ls.key_text();
            let h = local_clip_hash(&key_prefix, clean);
            let file = local_clip_path(&cache_dir, &key_prefix, clean);
            if let Ok(bytes) = std::fs::read(&file)
                && !bytes.is_empty()
            {
                return Ok(Some(CardAudioClip {
                    media_name: format!("hanstat_{h:016x}.opus"),
                    bytes,
                }));
            }
            if is_sentence
                && let Some(legacy) = legacy_local_clip_path(&cache_dir, &key_prefix, clean)
                && let Ok(bytes) = std::fs::read(&legacy)
                && !bytes.is_empty()
            {
                return Ok(Some(CardAudioClip {
                    media_name: format!("hanstat_{h:016x}.opus"),
                    bytes,
                }));
            }
            if !hanstat::tts_core::local::downloaded() {
                return Ok(None);
            }
            let pcm = hanstat::tts_core::local::preview(clean, &ls)?;
            if pcm.is_empty() {
                return Err("Local TTS returned empty audio".to_owned());
            }
            let encoded = hanstat::tts_core::opus::encode(&pcm)?;
            let _ = std::fs::create_dir_all(&cache_dir);
            let _ = std::fs::write(&file, &encoded);
            if is_sentence {
                save_local_speech_profile(&cache_dir, &ls);
            }
            Ok(Some(CardAudioClip {
                media_name: format!("hanstat_{h:016x}.opus"),
                bytes: encoded,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_sentences_skip_english_and_keep_closing_quotes() {
        let zh = split_spoken_sentences(
            "爸爸笑了，说：“一块钱。”\nWhen I was small, my dad opened a restaurant.",
            false,
        );
        assert_eq!(zh.len(), 1);
        assert_eq!(zh[0].1, "爸爸笑了，说：“一块钱。”");

        let en_only = split_spoken_sentences("Click to reveal translation. Hello world!", false);
        assert!(en_only.is_empty());

        assert_eq!(
            lesson_from_spine("OEBPS/l1442.xhtml").as_deref(),
            Some("1442")
        );
        assert_eq!(lesson_from_spine("OEBPS/ch1.xhtml"), None);
    }

    #[test]
    fn duchinese_cues_start_at_zero_and_split_at_sentence_boundaries() {
        // Real DuChinese .crd end-timestamp format (syllable_times[k] = end of syllable k).
        let raw = r#"{
            "version": "2",
            "words": [
                {"hanzi": "中国", "pinyin": "zhōng guó"},
                {"hanzi": "吃", "pinyin": "chī"},
                {"hanzi": "辣", "pinyin": "là"},
                {"hanzi": "\n\n"},
                {"hanzi": "说起", "pinyin": "shuō qǐ"},
                {"hanzi": "2026", "pinyin": "4"},
                {"hanzi": "年", "pinyin": "nián"},
                {"hanzi": "。", "pinyin": ""},
                {"hanzi": "很", "pinyin": "hěn"},
                {"hanzi": "辣", "pinyin": "là"},
                {"hanzi": "。", "pinyin": ""}
            ],
            "syllable_times": [0.4, 0.8, 1.2, 2.5, 2.9, 3.3, 3.6, 3.9, 4.2, 4.5, 5.2, 5.6, 6.2]
        }"#;
        let crd = hanstat::duchinese_core::data::Crd::parse(raw.as_bytes()).unwrap();
        let rate = 1000u32;
        let mut pcm = vec![0.4f32; 6500];
        // Quiet pauses right before 2.5 s (heading -> sent 1) and 5.2 s (sent 1 -> sent 2).
        for s in &mut pcm[2470..2495] {
            *s = 0.0;
        }
        for s in &mut pcm[5170..5195] {
            *s = 0.0;
        }
        let paras = ["中国吃辣".to_owned(), "说起2026年。很辣。".to_owned()];
        let mut flat = Vec::new();
        for (pi, p) in paras.iter().enumerate() {
            for (r, s) in split_spoken_sentences(p, false) {
                flat.push((pi, r, s));
            }
        }
        let cues = build_duchinese_cues(&pcm, rate, &crd, false, &flat).unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].start_sample, 0, "first sentence must start at 0");
        assert!(
            (2470..=2500).contains(&cues[1].start_sample),
            "second sentence starts right after heading pause: {}",
            cues[1].start_sample
        );
        assert_eq!(cues[0].end_sample, cues[1].start_sample);
        assert!(
            (5170..=5200).contains(&cues[2].start_sample),
            "third sentence starts right after sentence 1 pause (accounting for 4-syllable '2026'): {}",
            cues[2].start_sample
        );
        assert_eq!(cues[1].end_sample, cues[2].start_sample);
        assert_eq!(cues[2].end_sample, pcm.len());
        let expected = pcm[cues[1].start_sample..cues[1].end_sample].to_vec();
        // VN mode splits the two sentences in the second paragraph into separate cards.
        let flat: Vec<_> = flat
            .into_iter()
            .enumerate()
            .map(|(i, (_, _, text))| (i, 0..text.len(), text))
            .collect();
        let cues = build_duchinese_cues(&pcm, rate, &crd, false, &flat).unwrap();
        let line = NativeTrack { pcm, rate, cues }.only_slide(1).unwrap();
        assert_eq!(line.pcm, expected);
        assert_eq!(line.cues.len(), 1);
        assert_eq!(line.cues[0].start_sample, 0);
        assert_eq!(line.cues[0].end_sample, line.pcm.len());
        assert!(line.only_slide(0).is_err());
    }

    #[test]
    fn voice_export_filename_and_path_rules() {
        assert_eq!(
            voice_export_filename("深夜 / Radio: narrator"),
            "voice-深夜 _ Radio_ narrator.voice"
        );
        assert_eq!(voice_export_filename("  ...  "), "voice.voice");
        assert_eq!(voice_export_filename("CON"), "voice-CON.voice");

        let (p1, replace1) = normalize_voice_export_path(PathBuf::from("narrator.voice"));
        assert_eq!(p1, PathBuf::from("narrator.voice"));
        assert!(replace1);

        let (p2, replace2) = normalize_voice_export_path(PathBuf::from("narrator.VOICE"));
        assert_eq!(p2, PathBuf::from("narrator.VOICE"));
        assert!(replace2);

        let (p3, replace3) = normalize_voice_export_path(PathBuf::from("narrator"));
        assert_eq!(p3, PathBuf::from("narrator.voice"));
        assert!(!replace3);
    }

    #[test]
    fn voice_import_toast_formatting() {
        assert_eq!(
            format_voice_import_toast(&VoiceImportSummary::default()),
            None
        );
        assert_eq!(
            format_voice_import_toast(&VoiceImportSummary {
                imported: vec!["Narrator".into()],
                already_kept: 0,
                errors: Vec::new(),
            })
            .as_deref(),
            Some("Imported voice “Narrator”")
        );
        assert_eq!(
            format_voice_import_toast(&VoiceImportSummary {
                imported: Vec::new(),
                already_kept: 1,
                errors: Vec::new(),
            })
            .as_deref(),
            Some("Voice is already imported")
        );
        assert_eq!(
            format_voice_import_toast(&VoiceImportSummary {
                imported: Vec::new(),
                already_kept: 2,
                errors: Vec::new(),
            })
            .as_deref(),
            Some("All 2 voices were already imported")
        );
        assert_eq!(
            format_voice_import_toast(&VoiceImportSummary {
                imported: vec!["A".into(), "B".into()],
                already_kept: 1,
                errors: vec![("bad.voice".into(), "not a voice".into())],
            })
            .as_deref(),
            Some("Imported 2 voices · 1 already imported · failed bad.voice: not a voice")
        );
    }

    #[test]
    fn voice_preview_sentences_and_cache_paths() {
        assert_eq!(
            voice_preview_sentence(VoiceLangSlot::Simplified),
            VOICE_PREVIEW_SIMPLIFIED
        );
        assert_eq!(
            voice_preview_sentence(VoiceLangSlot::Traditional),
            VOICE_PREVIEW_TRADITIONAL
        );
        assert_eq!(
            voice_preview_sentence(VoiceLangSlot::Korean),
            VOICE_PREVIEW_KOREAN
        );
        assert_eq!(
            voice_preview_sentence_for_azure("ko-KR-SunHiNeural", VoiceLangSlot::Simplified),
            VOICE_PREVIEW_KOREAN
        );
        assert_eq!(
            voice_preview_sentence_for_azure("zh-TW-HsiaoChenNeural", VoiceLangSlot::Simplified),
            VOICE_PREVIEW_TRADITIONAL
        );
        assert_eq!(
            voice_preview_sentence_for_azure("zh-CN-XiaoxiaoNeural", VoiceLangSlot::Traditional),
            VOICE_PREVIEW_SIMPLIFIED
        );

        let dir = tempfile::tempdir().unwrap();
        let cfg_a = TtsConfig {
            source: TtsSource::Local,
            local_speaker: "vivian".into(),
            ..Default::default()
        };
        let mut cfg_a_batch = cfg_a.clone();
        cfg_a_batch.local_parallel = 4;
        let mut cfg_b = cfg_a.clone();
        cfg_b.local_speaker = "serena".into();
        let mut cfg_custom = cfg_a.clone();
        cfg_custom.local_designed = Some("my-custom-voice".into());

        let req_a = voice_preview_request_for_config(&cfg_a);
        let req_a_batch = voice_preview_request_for_config(&cfg_a_batch);
        let req_b = voice_preview_request_for_config(&cfg_b);
        let req_custom = voice_preview_request_for_config(&cfg_custom);

        let p_a = voice_preview_cache_path_in(dir.path(), &req_a);
        let p_a_batch = voice_preview_cache_path_in(dir.path(), &req_a_batch);
        let p_b = voice_preview_cache_path_in(dir.path(), &req_b);
        let p_custom = voice_preview_cache_path_in(dir.path(), &req_custom);

        assert_eq!(p_a, p_a_batch);
        assert_ne!(p_a, p_b);
        assert_ne!(p_a, p_custom);
        assert_eq!(p_a.extension().and_then(|e| e.to_str()), Some("opus"));

        // Verify cached Opus file loads directly from disk without touching GPU/server.
        let pcm = vec![0i16; hanstat::tts_core::opus::RATE as usize / 10];
        let encoded = hanstat::tts_core::opus::encode(&pcm).unwrap();
        write_preview_cache_atomic(&p_a, &encoded);
        let (decoded, rate) = prepare_voice_preview_in(dir.path(), &req_a).unwrap();
        assert_eq!(rate, hanstat::tts_core::opus::RATE);
        assert!(!decoded.is_empty());

        let cfg_az = TtsConfig {
            source: TtsSource::Azure,
            ..Default::default()
        };
        let req_az = voice_preview_request_for_config(&cfg_az);
        let p_az = voice_preview_cache_path_in(dir.path(), &req_az);
        assert_eq!(p_az.extension().and_then(|e| e.to_str()), Some("mp3"));
    }

    #[test]
    fn card_clip_trim_silence_and_opus_encoding() {
        let rate = 24_000u32;
        let mut pcm = vec![0.0f32; rate as usize * 3];
        let tone_start = rate as usize;
        let tone_end = rate as usize * 3 / 2;
        for (i, sample) in pcm[tone_start..tone_end].iter_mut().enumerate() {
            let t = (tone_start + i) as f32 / rate as f32;
            *sample = (t * 440.0 * std::f32::consts::TAU).sin() * 0.4;
        }
        let trimmed = trim_silence(&pcm, rate);
        let want = (rate as usize * 680) / 1000;
        assert!(
            trimmed.len().abs_diff(want) <= 2,
            "trimmed len {} vs expected {}",
            trimmed.len(),
            want
        );
        let ogg = encode_card_clip_opus(&pcm, rate).unwrap();
        assert_eq!(&ogg[..4], b"OggS");
        let (decoded, out_rate) = hanstat::tts_core::opus::decode(ogg).unwrap();
        assert_eq!(out_rate, hanstat::tts_core::opus::RATE);
        assert_eq!(decoded.len(), trimmed.len());
    }

    #[test]
    fn find_native_sentence_sample_range_matches_exact_and_split_clauses() {
        let paras = vec![
            "标题".to_owned(),
            "第一句。第二句前半，第二句后半。".to_owned(),
        ];
        let p1 = &paras[1];
        let r0 = 0.."第一句。".len();
        let r1 = r0.end..r0.end + "第二句前半，".len();
        let r2 = r1.end..p1.len();
        let cues = vec![
            NativeCue {
                para_idx: 1,
                range: r0.clone(),
                start_sample: 100,
                end_sample: 500,
            },
            NativeCue {
                para_idx: 1,
                range: r1.clone(),
                start_sample: 500,
                end_sample: 900,
            },
            NativeCue {
                para_idx: 1,
                range: r2.clone(),
                start_sample: 900,
                end_sample: 1400,
            },
        ];
        // Non-spoken heading has no cue.
        assert_eq!(
            find_native_sentence_sample_range(&cues, &paras, 0, Some(&(0..paras[0].len())), "标题"),
            None
        );
        // Single sentence exact range.
        assert_eq!(
            find_native_sentence_sample_range(&cues, &paras, 1, Some(&r0), "第一句。"),
            Some((100, 500))
        );
        // Full second sentence spans both split clauses.
        let full_second = r1.start..r2.end;
        assert_eq!(
            find_native_sentence_sample_range(
                &cues,
                &paras,
                1,
                Some(&full_second),
                "第二句前半，第二句后半。"
            ),
            Some((500, 1400))
        );
        // Text-only fallback (no byte range) also spans both clauses.
        assert_eq!(
            find_native_sentence_sample_range(&cues, &paras, 1, None, "第二句前半，第二句后半。"),
            Some((500, 1400))
        );
    }
}

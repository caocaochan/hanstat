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
    let dir = hanstat::models::app_dir().join("voices");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.starts_with('.') {
            continue;
        }
        let info_path = path.join("voice.json");
        let Ok(raw) = std::fs::read_to_string(&info_path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        let description = v
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        out.push(SavedLocalVoice {
            id,
            name,
            description,
        });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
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

impl TtsConfig {
    fn read_tts_json() -> Option<Value> {
        let reader_path = hanstat::models::app_dir().join("reader.json");
        if let Ok(raw) = std::fs::read_to_string(&reader_path)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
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
        let mut reader_root = std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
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

        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&Value::Object(reader_root)) {
            let _ = std::fs::write(p, json);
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

/// Total size in bytes of cached TTS clips (`cache_dir/tts` + `gpui-tts-cache`).
pub fn audio_cache_bytes() -> (u64, usize) {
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

/// Split a paragraph into `(byte_range, text)` sentence spans at CJK/Latin sentence boundaries.
pub fn split_sentences(para: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (idx, ch) in para.char_indices() {
        let end = idx + ch.len_utf8();
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '…' | '\n') {
            let seg = para[start..end].trim();
            if !seg.is_empty() {
                out.push((start..end, seg.to_owned()));
            }
            start = end;
        }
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

type ActiveSentence = Arc<Mutex<Option<(usize, std::ops::Range<usize>)>>>;

/// Shared playback state polled cleanly by the UI ticker.
pub struct TtsController {
    pub config: TtsConfig,
    pub playing: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub skip_req: Arc<AtomicIsize>,
    pub active_para: Arc<AtomicUsize>,
    pub active_sentence: ActiveSentence,
    pub speed_bits: Arc<AtomicU32>,
    pub error: Arc<Mutex<Option<String>>>,
    pub paused_by_popup: bool,
    pub batch: Option<BatchGenProgress>,
}

impl TtsController {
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
            speed_bits: Arc::new(AtomicU32::new(speed_bits)),
            error: Arc::new(Mutex::new(None)),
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

    pub fn last_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|g| g.clone())
    }

    pub fn clear_error(&self) {
        if let Ok(mut g) = self.error.lock() {
            *g = None;
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        let s = speed.clamp(0.6, 2.0);
        self.config.playback_speed = s;
        self.speed_bits.store(s.to_bits(), Ordering::Relaxed);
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
            .flat_map(|p| split_sentences(p).into_iter().map(|(_, s)| s))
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
                    for text in sentences {
                        if h_clone.cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let h = hanstat_reading_core::xxh64::xxh64(
                            format!("{key_prefix}|{text}").as_bytes(),
                            0,
                        );
                        let opus_path = book_cache.join(format!("{h:016x}.opus"));
                        if !opus_path.is_file() {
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

    pub fn start_chapter(
        &mut self,
        book_id: String,
        chapter_idx: usize,
        paragraphs: Vec<String>,
        start_para: usize,
        korean: bool,
        traditional: bool,
    ) {
        self.stop();
        self.clear_error();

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

        // Check for pre-recorded DuChinese / `.hbook` native chapter MP3 first
        let native_mp3 = hanstat::models::cache_dir()
            .join("tts")
            .join(&book_id)
            .join("native")
            .join(format!("{chapter_idx}.mp3"));
        let use_native = prefer_native && native_mp3.is_file();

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

        // Flatten chapter into sentence items so we get exact sentence highlighting + Prev/Next skipping!
        let mut flat_sents: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
        for (p_idx, text) in paragraphs.iter().enumerate() {
            for (range, sent) in split_sentences(text) {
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
                    active_para.store(start_para, Ordering::Relaxed);
                    match std::fs::read(&native_mp3)
                        .map_err(|e| format!("Cannot read native audio: {e}"))
                        .and_then(decode_mp3_mono)
                    {
                        Ok((samples, rate)) => {
                            if let Err(e) = play_samples_blocking(
                                &samples,
                                rate,
                                &stop_flag,
                                &paused,
                                &skip_req,
                                &speed_bits,
                            ) && let Ok(mut g) = err_slot.lock()
                            {
                                *g = Some(e);
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = err_slot.lock() {
                                *g = Some(e);
                            }
                        }
                    }
                    playing.store(false, Ordering::SeqCst);
                    active_para.store(usize::MAX, Ordering::SeqCst);
                    return;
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
                        let h = hanstat_reading_core::xxh64::xxh64(
                            format!("{key_prefix}|{trimmed}").as_bytes(),
                            0,
                        );
                        let opus_path = book_cache.join(format!("{h:016x}.opus"));
                        if let Ok(bytes) = std::fs::read(&opus_path)
                            && !bytes.is_empty()
                        {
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
                    match decoded {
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
                        }
                        Err(e) => {
                            if let Ok(mut g) = err_slot.lock() {
                                *g = Some(e);
                            }
                            break;
                        }
                    }

                    let delta = skip_req.swap(0, Ordering::SeqCst);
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
    play_samples_blocking(samples, rate, stop, &paused, &skip, &speed)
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

fn book_audio_cache_dir(book_id: &str) -> PathBuf {
    if !book_id.is_empty() && book_id.chars().all(|c| c.is_ascii_hexdigit()) {
        hanstat::models::cache_dir().join("tts").join(book_id)
    } else {
        hanstat::models::app_dir().join("gpui-tts-cache")
    }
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

    let mut entries: std::collections::BTreeMap<String, PathBuf> =
        std::collections::BTreeMap::new();
    let book_dir = book_audio_cache_dir(book_id);
    if let Ok(rd) = std::fs::read_dir(&book_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".opus") || name.ends_with(".mp3") {
                    entries.insert(name, p);
                }
            }
        }
    }
    let native_dir = book_dir.join("native");
    if let Ok(rd) = std::fs::read_dir(&native_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".mp3") || name.ends_with(".json") {
                    entries.insert(format!("native/{name}"), p);
                }
            }
        }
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
        "profiles": [],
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

fn fetch_or_cache_mp3(
    agent: &ureq::Agent,
    dir: &std::path::Path,
    region: &str,
    key: &str,
    voice: &str,
    rate_pct: i32,
    text: &str,
) -> Result<Vec<u8>, String> {
    let hash_input = if rate_pct == 0 {
        format!("{voice}|{text}")
    } else {
        format!("{voice}|{rate_pct}|{text}")
    };
    let h = hanstat_reading_core::xxh64::xxh64(hash_input.as_bytes(), 0);
    let file = dir.join(format!("{h:016x}.mp3"));
    if let Ok(bytes) = std::fs::read(&file)
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }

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
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&file, &bytes);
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

fn play_samples_blocking(
    samples: &[f32],
    src_rate: u32,
    stop: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    skip_req: &Arc<AtomicIsize>,
    speed_bits: &Arc<AtomicU32>,
) -> Result<(), String> {
    if samples.is_empty() {
        return Ok(());
    }
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No audio output device found".to_owned())?;
    let config = device
        .default_output_config()
        .map_err(|e| format!("Audio config error: {e}"))?;
    let out_rate = config.sample_rate();
    let channels = config.channels() as usize;

    // Pitch-preserving WSOLA time-stretch + sample-rate match to output device
    let speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.6, 2.0);
    let stretched = hanstat::tts_core::audio::stretch_owned(samples.to_vec(), src_rate, speed);
    let ready = hanstat::tts_core::audio::resample_owned(stretched, src_rate, out_rate);
    if ready.is_empty() {
        return Ok(());
    }

    let data = Arc::new(ready);
    let pos = Arc::new(Mutex::new(0usize));
    let finished = Arc::new(AtomicBool::new(false));

    let data_c = data.clone();
    let pos_c = pos.clone();
    let fin_c = finished.clone();
    let stop_c = stop.clone();
    let paused_c = paused.clone();
    let skip_c = skip_req.clone();

    let stream = device
        .build_output_stream(
            config.into(),
            move |out: &mut [f32], _| {
                if stop_c.load(Ordering::Relaxed) || skip_c.load(Ordering::Relaxed) != 0 {
                    out.fill(0.0);
                    fin_c.store(true, Ordering::Relaxed);
                    return;
                }
                if paused_c.load(Ordering::Relaxed) {
                    out.fill(0.0);
                    return;
                }
                let mut p = pos_c.lock().unwrap();
                for frame in out.chunks_mut(channels) {
                    if *p >= data_c.len() {
                        frame.fill(0.0);
                        fin_c.store(true, Ordering::Relaxed);
                    } else {
                        frame.fill(data_c[*p]);
                        *p += 1;
                    }
                }
            },
            |_| {},
            None,
        )
        .map_err(|e| format!("Audio stream failed: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Audio play failed: {e}"))?;
    while !finished.load(Ordering::Relaxed)
        && !stop.load(Ordering::Relaxed)
        && skip_req.load(Ordering::Relaxed) == 0
    {
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

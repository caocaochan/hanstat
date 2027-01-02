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
use hanstat_reading_core::lang::Lang;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "chapter_audio.rs"]
pub mod chapters;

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

const FORMAT: &str = hanstat_media::audio::AZURE_FORMAT;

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
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceLangSlot {
    #[default]
    Simplified,
    Traditional,
    Korean,
    Japanese,
    English,
    German,
    French,
    Spanish,
    Indonesian,
}

impl VoiceLangSlot {
    pub const ALL: [Self; 9] = [
        Self::Simplified,
        Self::Traditional,
        Self::Korean,
        Self::Japanese,
        Self::English,
        Self::German,
        Self::French,
        Self::Spanish,
        Self::Indonesian,
    ];

    pub fn lang(self) -> Lang {
        match self {
            Self::Simplified | Self::Traditional => Lang::Zh,
            Self::Korean => Lang::Ko,
            Self::Japanese => Lang::Ja,
            Self::English => Lang::En,
            Self::German => Lang::De,
            Self::French => Lang::Fr,
            Self::Spanish => Lang::Es,
            Self::Indonesian => Lang::Id,
        }
    }

    pub fn from_lang(lang: Lang) -> Self {
        match lang {
            Lang::Zh => Self::Simplified,
            Lang::Ko => Self::Korean,
            Lang::Ja => Self::Japanese,
            Lang::En => Self::English,
            Lang::De => Self::German,
            Lang::Fr => Self::French,
            Lang::Es => Self::Spanish,
            Lang::Id => Self::Indonesian,
        }
    }

    /// True when the bundled Qwen3-TTS local engine speaks this language (§7.1).
    pub const fn supports_local(self) -> bool {
        !matches!(self, Self::Indonesian)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Simplified => "Simplified Chinese",
            Self::Traditional => "Traditional Chinese",
            Self::Korean => "Korean",
            Self::Japanese => "Japanese",
            Self::English => "English",
            Self::German => "German",
            Self::French => "French",
            Self::Spanish => "Spanish",
            Self::Indonesian => "Indonesian",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Simplified => "simplified",
            Self::Traditional => "traditional",
            Self::Korean => "korean",
            Self::Japanese => "japanese",
            Self::English => "english",
            Self::German => "german",
            Self::French => "french",
            Self::Spanish => "spanish",
            Self::Indonesian => "indonesian",
        }
    }

    #[allow(dead_code)]
    pub fn default_azure_voice(self) -> &'static str {
        match self {
            Self::Simplified => "zh-CN-XiaoxiaoNeural",
            Self::Traditional => "zh-TW-HsiaoChenNeural",
            Self::Korean => "ko-KR-SunHiNeural",
            Self::Japanese => "ja-JP-NanamiNeural",
            Self::English => "en-US-AndrewMultilingualNeural",
            Self::German => "de-DE-KatjaNeural",
            Self::French => "fr-FR-DeniseNeural",
            Self::Spanish => "es-ES-ElviraNeural",
            Self::Indonesian => "id-ID-GadisNeural",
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
            Self::Japanese => &[
                ("ja-JP-NanamiNeural", "Nanami (Warm Female)"),
                ("ja-JP-KeitaNeural", "Keita (Natural Male)"),
                ("ja-JP-AoiNeural", "Aoi (Clear Female)"),
                ("ja-JP-DaichiNeural", "Daichi (Calm Male)"),
                ("ja-JP-MayuNeural", "Mayu (Gentle Female)"),
                ("ja-JP-NaokiNeural", "Naoki (Storyteller Male)"),
            ],
            Self::English => &[
                ("en-US-AndrewMultilingualNeural", "Andrew (Natural US Male)"),
                ("en-US-AvaMultilingualNeural", "Ava (Warm US Female)"),
                ("en-US-JennyNeural", "Jenny (Clear US Female)"),
                ("en-GB-SoniaNeural", "Sonia (UK Female)"),
                ("en-GB-RyanNeural", "Ryan (UK Male)"),
            ],
            Self::German => &[
                ("de-DE-KatjaNeural", "Katja (Natural Female)"),
                ("de-DE-ConradNeural", "Conrad (Natural Male)"),
                (
                    "de-DE-SeraphinaMultilingualNeural",
                    "Seraphina (Expressive Female)",
                ),
                ("de-AT-IngridNeural", "Ingrid (Austrian Female)"),
                ("de-CH-LeniNeural", "Leni (Swiss Female)"),
            ],
            Self::French => &[
                ("fr-FR-DeniseNeural", "Denise (Natural Female)"),
                ("fr-FR-HenriNeural", "Henri (Natural Male)"),
                (
                    "fr-FR-VivienneMultilingualNeural",
                    "Vivienne (Expressive Female)",
                ),
                ("fr-CA-SylvieNeural", "Sylvie (Canadian Female)"),
            ],
            Self::Spanish => &[
                ("es-ES-ElviraNeural", "Elvira (Spain Female)"),
                ("es-ES-AlvaroNeural", "Álvaro (Spain Male)"),
                (
                    "es-ES-ArabellaMultilingualNeural",
                    "Arabella (Spain Expressive Female)",
                ),
                ("es-MX-DaliaNeural", "Dalia (Mexico Female)"),
                ("es-MX-JorgeNeural", "Jorge (Mexico Male)"),
                ("es-US-PalomaNeural", "Paloma (US Latin America Female)"),
            ],
            Self::Indonesian => &[
                ("id-ID-GadisNeural", "Gadis (Indonesian Female)"),
                ("id-ID-ArdiNeural", "Ardi (Indonesian Male)"),
            ],
        }
    }
}

/// Curated common Azure Speech regions for quick selection.
pub const AZURE_REGIONS: &[&str] = hanstat_media::audio::AZURE_REGIONS;

#[derive(Clone, Debug)]
pub struct TtsConfig {
    pub active_slot: VoiceLangSlot,
    pub source: TtsSource,
    pub region: String,
    pub voice_zh: String,
    pub voice_trad: String,
    pub voice_ko: String,
    pub voice_ja: String,
    pub voice_en: String,
    pub voice_de: String,
    pub voice_fr: String,
    pub voice_es: String,
    pub voice_id: String,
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
    pub system_voice: String,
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
            voice_ja: "ja-JP-NanamiNeural".to_owned(),
            voice_en: "en-US-AndrewMultilingualNeural".to_owned(),
            voice_de: "de-DE-KatjaNeural".to_owned(),
            voice_fr: "fr-FR-DeniseNeural".to_owned(),
            voice_es: "es-ES-ElviraNeural".to_owned(),
            voice_id: "id-ID-GadisNeural".to_owned(),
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
            system_voice: String::new(),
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
        Self::load_for_slot_from_value(val.as_ref(), slot)
    }

    fn load_for_slot_from_value(val: Option<&Value>, slot: VoiceLangSlot) -> Self {
        let slot_val = val.and_then(|v| v.get(slot.key()));
        let region = val
            .and_then(|v| v.get("region").and_then(Value::as_str))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("eastus")
            .trim()
            .to_owned();
        let voice_zh = val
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
            .and_then(|v| {
                v.get("traditional")
                    .and_then(|s| s.get("voice"))
                    .or_else(|| v.get("voice_trad"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("zh-TW-HsiaoChenNeural")
            .to_owned();
        let voice_ko = val
            .and_then(|v| {
                v.get("korean")
                    .and_then(|s| s.get("voice"))
                    .or_else(|| v.get("voice_ko"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("ko-KR-SunHiNeural")
            .to_owned();
        let voice_ja = val
            .and_then(|v| {
                v.get("japanese")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("ja-JP-NanamiNeural")
            .to_owned();
        let voice_en = val
            .and_then(|v| {
                v.get("english")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("en-US-AndrewMultilingualNeural")
            .to_owned();
        let voice_de = val
            .and_then(|v| {
                v.get("german")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("de-DE-KatjaNeural")
            .to_owned();
        let voice_fr = val
            .and_then(|v| {
                v.get("french")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("fr-FR-DeniseNeural")
            .to_owned();
        let voice_es = val
            .and_then(|v| {
                v.get("spanish")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("es-ES-ElviraNeural")
            .to_owned();
        let voice_id = val
            .and_then(|v| {
                v.get("indonesian")
                    .and_then(|s| s.get("voice"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("id-ID-GadisNeural")
            .to_owned();
        let playback_speed = slot_val
            .and_then(|s| s.get("playback"))
            .or_else(|| val.and_then(|v| v.get("playback")))
            .and_then(Value::as_f64)
            .map(|f| (f as f32).clamp(0.5, 2.5))
            .unwrap_or(1.0);
        let azure_rate = slot_val
            .and_then(|s| s.get("rate"))
            .or_else(|| val.and_then(|v| v.get("rate")))
            .and_then(Value::as_i64)
            .map(|r| (r as i32).clamp(-50, 100))
            .unwrap_or(0);
        let pause_for_popup = slot_val
            .and_then(|s| s.get("pause_for_popup"))
            .or_else(|| val.and_then(|v| v.get("pause_for_popup")))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let prefer_duchinese_audio = slot_val
            .and_then(|s| s.get("prefer_duchinese_audio"))
            .or_else(|| val.and_then(|v| v.get("prefer_duchinese_audio")))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let has_azure_key = AZURE_SLOT.load().ok().flatten().is_some();
        let local_models_ready = hanstat::models::QWEN_TTS.is_cached()
            && hanstat::models::QWEN_TTS_MODEL.is_cached()
            && hanstat::models::QWEN_TTS_CODEC.is_cached();
        let saved_source = slot_val
            .and_then(|s| s.get("source"))
            .or_else(|| val.and_then(|v| v.get("source")))
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_lowercase());
        let source = match saved_source.as_deref() {
            Some("local") if slot.supports_local() => TtsSource::Local,
            Some("local") => {
                if has_azure_key {
                    TtsSource::Azure
                } else {
                    TtsSource::System
                }
            }
            Some("system") => TtsSource::System,
            Some("azure") => TtsSource::Azure,
            _ if !has_azure_key && local_models_ready && slot.supports_local() => TtsSource::Local,
            _ if !has_azure_key => TtsSource::System,
            _ => TtsSource::Azure,
        };
        let system_voice = slot_val
            .and_then(|s| s.get("system_voice"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let local_obj = slot_val
            .and_then(|s| s.get("local"))
            .or_else(|| val.and_then(|v| v.get("local")));
        let local_speaker = local_obj
            .and_then(|l| l.get("speaker"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match slot {
                VoiceLangSlot::Korean => "sohee",
                VoiceLangSlot::Japanese => "ono_anna",
                VoiceLangSlot::English
                | VoiceLangSlot::German
                | VoiceLangSlot::French
                | VoiceLangSlot::Spanish
                | VoiceLangSlot::Indonesian => "ryan",
                VoiceLangSlot::Simplified | VoiceLangSlot::Traditional => "vivian",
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
            voice_ja,
            voice_en,
            voice_de,
            voice_fr,
            voice_es,
            voice_id,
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
            system_voice,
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
            VoiceLangSlot::Japanese => &self.voice_ja,
            VoiceLangSlot::English => &self.voice_en,
            VoiceLangSlot::German => &self.voice_de,
            VoiceLangSlot::French => &self.voice_fr,
            VoiceLangSlot::Spanish => &self.voice_es,
            VoiceLangSlot::Indonesian => &self.voice_id,
        }
    }

    pub fn set_active_azure_voice(&mut self, voice: String) {
        match self.active_slot {
            VoiceLangSlot::Simplified => self.voice_zh = voice,
            VoiceLangSlot::Traditional => self.voice_trad = voice,
            VoiceLangSlot::Korean => self.voice_ko = voice,
            VoiceLangSlot::Japanese => self.voice_ja = voice,
            VoiceLangSlot::English => self.voice_en = voice,
            VoiceLangSlot::German => self.voice_de = voice,
            VoiceLangSlot::French => self.voice_fr = voice,
            VoiceLangSlot::Spanish => self.voice_es = voice,
            VoiceLangSlot::Indonesian => self.voice_id = voice,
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
        let before = crate::sync_backend::export_desktop_tts_prefs(0);
        self.save_from_sync();
        let after = crate::sync_backend::export_desktop_tts_prefs(0);
        if after != before {
            crate::sync_backend::touch_sync_settings(&["tts_prefs"]);
        }
    }

    pub fn save_from_sync(&self) {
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
                TtsSource::System => "System",
            };
            let slot_entry = tts_obj
                .entry(self.active_slot.key())
                .or_insert_with(|| Value::Object(Default::default()));
            if let Some(obj) = slot_entry.as_object_mut() {
                obj.insert("source".to_owned(), Value::String(src_str.to_owned()));
                obj.insert(
                    "system_voice".to_owned(),
                    Value::String(self.system_voice.clone()),
                );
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

    fn local_settings(&self, lang: Lang) -> hanstat::tts_core::local::LocalSettings {
        hanstat::tts_core::local::LocalSettings {
            speaker: self.local_speaker.clone(),
            designed: self.local_designed.clone(),
            instruct: self.local_instruct.clone(),
            temperature: self.local_temperature,
            top_k: self.local_top_k,
            top_p: self.local_top_p,
            repetition_penalty: self.local_repetition_penalty,
            chunk_chars: self.local_chunk_chars,
            parallel: self.local_parallel,
            seed: self.local_seed,
            korean: lang.is_ko(),
            japanese: lang.is_ja(),
            lang: lang.is_latin().then_some(lang),
            ..Default::default()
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

    pub fn slot_for_book(lang: Lang, traditional: bool) -> VoiceLangSlot {
        match lang {
            Lang::Zh if traditional => VoiceLangSlot::Traditional,
            Lang::Zh => VoiceLangSlot::Simplified,
            Lang::Ko => VoiceLangSlot::Korean,
            Lang::Ja => VoiceLangSlot::Japanese,
            Lang::En => VoiceLangSlot::English,
            Lang::De => VoiceLangSlot::German,
            Lang::Fr => VoiceLangSlot::French,
            Lang::Es => VoiceLangSlot::Spanish,
            Lang::Id => VoiceLangSlot::Indonesian,
        }
    }

    /// Build fallback `Speech` candidates for `(lang, traditional)` from the
    /// book's language slot (and opposite Chinese script slot) so legacy caches
    /// without `profiles/*.json` still match cached Azure MP3 and Local Opus clips.
    pub fn fallback_speech_profiles(
        &self,
        lang: Lang,
        traditional: bool,
    ) -> Vec<hanstat_media::audio::Speech> {
        use hanstat_media::audio::Speech;
        let slot = Self::slot_for_book(lang, traditional);
        let slot_cfg = if self.active_slot == slot {
            self.clone()
        } else {
            Self::load_for_slot(slot)
        };
        let azure = Speech::azure(slot_cfg.active_azure_voice(), slot_cfg.azure_rate);
        let local = Speech::local(slot_cfg.local_settings(lang));
        let mut out = if slot_cfg.source == TtsSource::Local {
            vec![local, azure]
        } else {
            vec![azure, local]
        };
        if lang == Lang::Zh {
            let alt_slot = if traditional {
                VoiceLangSlot::Simplified
            } else {
                VoiceLangSlot::Traditional
            };
            let alt_cfg = if self.active_slot == alt_slot {
                self.clone()
            } else {
                Self::load_for_slot(alt_slot)
            };
            out.push(Speech::azure(
                alt_cfg.active_azure_voice(),
                alt_cfg.azure_rate,
            ));
            out.push(Speech::local(alt_cfg.local_settings(lang)));
        }
        out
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
#[derive(Clone, Default)]
pub struct BatchGenProgress {
    pub label: String,
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
    pub finished: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl BatchGenProgress {
    fn finish(&self, result: Result<(), String>) {
        if let Ok(mut error) = self.error.lock() {
            *error = result.err().or_else(|| {
                self.cancel
                    .load(Ordering::Relaxed)
                    .then(|| "Generation cancelled".to_owned())
            });
        }
        self.finished.store(true, Ordering::Release);
    }

    pub fn snapshot(&self) -> (usize, usize, bool, Option<String>) {
        let finished = self.finished.load(Ordering::Acquire);
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
            finished,
            self.error.lock().ok().and_then(|g| g.clone()),
        )
    }
}

pub use hanstat_reading_core::tts_split::{split_sentences, split_spoken_sentences};
pub type CompletedSentence = (u64, f64, usize, usize, String);

/// Book metadata needed to locate native human narration (DuChinese `.mp3`+`.crd`,
/// Slow Chinese / EPUB 3 Media Overlays SMIL, or `.hbook` `native/` clips).
#[derive(Clone, Default)]
pub struct NativeAudioCtx {
    pub book_path: PathBuf,
    pub epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    pub spine_idx: usize,
    pub spine_href: Option<String>,
}

/// The sentence heard: its paragraph, its bytes there, and how far through
/// it the voice is (0 to 1).
type ActiveSentence = Arc<Mutex<Option<(usize, std::ops::Range<usize>, f32)>>>;

/// Note how far through the sentence heard the voice is.
fn set_voice_at(active_sentence: &ActiveSentence, fraction: f32) {
    if let Ok(mut g) = active_sentence.lock()
        && let Some((_, _, at)) = g.as_mut()
    {
        *at = fraction;
    }
}

#[derive(Clone, Copy)]
pub enum PlaybackScope {
    From(usize),
    Only(usize),
}

/// Shared playback state polled cleanly by the UI ticker.
pub type JumpRequest = Arc<Mutex<Option<(usize, Option<usize>)>>>;

pub struct TtsController {
    pub config: TtsConfig,
    pub playing: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub skip_req: Arc<AtomicIsize>,
    pub restart_req: Arc<AtomicBool>,
    pub jump_req: JumpRequest,
    pub active_para: Arc<AtomicUsize>,
    pub active_sentence: ActiveSentence,
    pub sentence_index: Arc<AtomicUsize>,
    pub total_sentences: Arc<AtomicUsize>,
    pub current_sentence_text: Arc<Mutex<String>>,
    pub chapter_finished: Arc<AtomicBool>,
    pub sleep_timer: Arc<Mutex<hanstat_media::audio::SleepTimerState>>,
    pub completed_sentences: Arc<Mutex<Vec<CompletedSentence>>>,
    pub speed_bits: Arc<AtomicU32>,
    pub error: Arc<Mutex<Option<String>>>,
    pub active_source_label: Arc<Mutex<Option<String>>>,
    pub paused_by_popup: bool,
    pub paused_by_goal_sound: bool,
    pub paused_by_word_sound: bool,
    pub active_book_id: String,
    pub batch: Option<BatchGenProgress>,
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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
            restart_req: Arc::new(AtomicBool::new(false)),
            jump_req: Arc::new(Mutex::new(None)),
            active_para: Arc::new(AtomicUsize::new(usize::MAX)),
            active_sentence: Arc::new(Mutex::new(None)),
            sentence_index: Arc::new(AtomicUsize::new(0)),
            total_sentences: Arc::new(AtomicUsize::new(0)),
            current_sentence_text: Arc::new(Mutex::new(String::new())),
            chapter_finished: Arc::new(AtomicBool::new(false)),
            sleep_timer: Arc::new(Mutex::new(hanstat_media::audio::SleepTimerState::default())),
            completed_sentences: Arc::new(Mutex::new(Vec::new())),
            speed_bits: Arc::new(AtomicU32::new(speed_bits)),
            error: Arc::new(Mutex::new(None)),
            active_source_label: Arc::new(Mutex::new(None)),
            paused_by_popup: false,
            paused_by_goal_sound: false,
            paused_by_word_sound: false,
            active_book_id: String::new(),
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
        let mut s = Self::new_deferred();
        s.apply_loaded_config(TtsConfig::load());
        s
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
            self.paused_by_goal_sound = false;
            self.paused_by_word_sound = false;
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.is_active() {
            self.paused.store(paused, Ordering::SeqCst);
            self.paused_by_popup = false;
            self.paused_by_goal_sound = false;
            self.paused_by_word_sound = false;
        }
    }

    pub fn step_sentence(&self, delta: isize) {
        if self.is_active() {
            self.skip_req.store(delta, Ordering::SeqCst);
        }
    }

    pub fn restart_sentence(&self) {
        if self.is_active() {
            self.restart_req.store(true, Ordering::SeqCst);
        }
    }

    /// Jump live Read Aloud playback directly to the sentence containing `(para_idx, byte_offset)`.
    pub fn jump_to_sentence(&self, para_idx: usize, byte_offset: Option<usize>) {
        if self.is_active()
            && let Ok(mut g) = self.jump_req.lock()
        {
            *g = Some((para_idx, byte_offset));
        }
    }

    pub fn set_sleep_timer(&self, preset: hanstat_media::audio::SleepTimerPreset) {
        if let Ok(mut g) = self.sleep_timer.lock() {
            *g = hanstat_media::audio::SleepTimerState::arm(preset, now_unix_ms());
        }
    }

    pub fn sleep_timer_state(&self) -> hanstat_media::audio::SleepTimerState {
        self.sleep_timer.lock().map(|g| *g).unwrap_or_default()
    }

    pub fn sleep_timer_badge(&self) -> Option<String> {
        self.sleep_timer_state().badge_label(now_unix_ms())
    }

    pub fn sentence_progress(&self) -> (usize, usize, String) {
        let idx = self.sentence_index.load(Ordering::Relaxed);
        let total = self.total_sentences.load(Ordering::Relaxed);
        let text = self
            .current_sentence_text
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        (idx, total, text)
    }

    pub fn take_chapter_finished(&self) -> bool {
        self.chapter_finished.swap(false, Ordering::SeqCst)
    }

    pub fn set_goal_sound_pause(&mut self, active: bool) {
        if !self.is_active() {
            self.paused_by_goal_sound = false;
            return;
        }
        if active && !self.paused.load(Ordering::Relaxed) {
            self.paused.store(true, Ordering::SeqCst);
            self.paused_by_goal_sound = true;
        } else if !active && self.paused_by_goal_sound {
            self.paused_by_goal_sound = false;
            if !self.paused_by_popup && !self.paused_by_word_sound {
                self.paused.store(false, Ordering::SeqCst);
            }
        }
    }

    pub fn set_word_sound_pause(&mut self, active: bool) {
        if !self.is_active() {
            self.paused_by_word_sound = false;
            return;
        }
        if active && !self.paused.load(Ordering::Relaxed) {
            self.paused.store(true, Ordering::SeqCst);
            self.paused_by_word_sound = true;
        } else if !active && self.paused_by_word_sound {
            self.paused_by_word_sound = false;
            if !self.paused_by_popup && !self.paused_by_goal_sound {
                self.paused.store(false, Ordering::SeqCst);
            }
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
        self.voice_at().map(|(para, range, _)| (para, range))
    }

    /// The sentence heard and how far through it (0 to 1) the voice is.
    pub fn voice_at(&self) -> Option<(usize, std::ops::Range<usize>, f32)> {
        if !self.is_active() {
            return None;
        }
        self.active_sentence.lock().ok().and_then(|g| g.clone())
    }

    pub fn drain_completed_sentences(&self) -> Vec<CompletedSentence> {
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
        let s = speed.clamp(0.5, 2.5);
        self.config.playback_speed = s;
        self.speed_bits.store(s.to_bits(), Ordering::Relaxed);
        self.config.save();
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.playing.store(false, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.skip_req.store(0, Ordering::SeqCst);
        self.restart_req.store(false, Ordering::SeqCst);
        self.chapter_finished.store(false, Ordering::SeqCst);
        self.paused_by_popup = false;
        self.paused_by_goal_sound = false;
        self.paused_by_word_sound = false;
        self.active_para.store(usize::MAX, Ordering::SeqCst);
        self.sentence_index.store(0, Ordering::SeqCst);
        self.total_sentences.store(0, Ordering::SeqCst);
        if let Ok(mut g) = self.jump_req.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.active_sentence.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.current_sentence_text.lock() {
            g.clear();
        }
    }

    pub fn cancel_batch(&mut self) {
        if let Some(b) = &self.batch {
            b.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn start_batch_pregenerate(
        &mut self,
        open: crate::store::OpenBook,
        selected: Vec<chapters::ChapterChoice>,
    ) {
        self.cancel_batch();
        let label = match selected.as_slice() {
            [chapter] => chapter.label.clone(),
            _ => format!("{} chapters", selected.len()),
        };
        let handle = BatchGenProgress {
            label,
            ..Default::default()
        };
        let progress = handle.clone();
        let cfg = self.config.clone();
        let worker = std::thread::Builder::new()
            .name("yedu-tts-batch".into())
            .spawn(move || {
                let dir = book_audio_cache_dir(&open.id);
                let result = chapters::generate(&open, selected, &cfg, &progress, &dir);
                progress.finish(result);
            });
        if let Err(e) = worker {
            handle.finish(Err(e.to_string()));
        }
        self.batch = Some(handle);
    }

    pub fn set_popup_pause(&mut self, popup_open: bool) {
        if !self.config.pause_for_popup || !self.is_active() {
            return;
        }
        if popup_open && !self.paused.load(Ordering::Relaxed) {
            self.paused.store(true, Ordering::SeqCst);
            self.paused_by_popup = true;
        } else if !popup_open && self.paused_by_popup {
            self.paused_by_popup = false;
            if !self.paused_by_goal_sound && !self.paused_by_word_sound {
                self.paused.store(false, Ordering::SeqCst);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_chapter(
        &mut self,
        book_id: String,
        chapter_idx: usize,
        paragraphs: Vec<String>,
        scope: PlaybackScope,
        lang: Lang,
        traditional: bool,
        native: Option<NativeAudioCtx>,
    ) {
        self.stop();
        self.clear_error();
        self.active_book_id = book_id.clone();
        let start_para = match scope {
            PlaybackScope::From(p) | PlaybackScope::Only(p) => p,
        };
        let is_single_scope = matches!(scope, PlaybackScope::Only(_));

        let slot = match lang {
            Lang::Ko => VoiceLangSlot::Korean,
            Lang::Ja => VoiceLangSlot::Japanese,
            Lang::En => VoiceLangSlot::English,
            Lang::De => VoiceLangSlot::German,
            Lang::Fr => VoiceLangSlot::French,
            Lang::Es => VoiceLangSlot::Spanish,
            Lang::Id => VoiceLangSlot::Indonesian,
            Lang::Zh if traditional => VoiceLangSlot::Traditional,
            Lang::Zh => VoiceLangSlot::Simplified,
        };
        let cfg = TtsConfig::load_for_slot(slot);
        let prefer_native = cfg.prefer_duchinese_audio;
        let source = cfg.source;

        let book_cache_probe = book_audio_cache_dir(&book_id);
        let book_profile = hanstat_media::audio::resolve_active_profile(&book_cache_probe, None);

        // Check for native human narration first:
        // 1. EPUB 3 Media Overlays / SMIL (Slow Chinese, etc.)
        // 2. DuChinese cached chapter audio (`cache/duchinese/audio/` + `.crd`)
        // 3. Imported `.hbook` native chapter audio (`cache/tts/{book_id}/native/`)
        let native_label = native_audio_label(&book_id, chapter_idx, native.as_ref());
        let use_native = prefer_native && native_label.is_some();
        if let Ok(mut g) = self.active_source_label.lock() {
            *g = if use_native {
                native_label.map(str::to_owned)
            } else if let Some(ref prof) = book_profile {
                Some(prof.label())
            } else if source == TtsSource::System {
                let vname = if cfg.system_voice.is_empty() {
                    "System TTS".to_owned()
                } else {
                    format!("System · {}", cfg.system_voice)
                };
                Some(vname)
            } else {
                None
            };
        }

        // Only require local models / Azure key up-front if the book doesn't already
        // have a cached imported voice profile (`.hbook` offline playback works with zero keys!).
        let has_cached_profile = book_profile.is_some();
        if !use_native
            && !has_cached_profile
            && source == TtsSource::Local
            && !hanstat::tts_core::local::downloaded()
        {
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
                Ok(None) if has_cached_profile => None,
                Ok(None) => {
                    if let Ok(mut g) = self.error.lock() {
                        *g = Some(
                            "No Azure Speech key configured yet. Add your key in Settings → Read aloud, or switch to System TTS."
                                .to_owned(),
                        );
                    }
                    return;
                }
                Err(e) if has_cached_profile => {
                    let _ = e;
                    None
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
        let restart_req = Arc::new(AtomicBool::new(false));
        let jump_req: JumpRequest = Arc::new(Mutex::new(None));
        let active_para = Arc::new(AtomicUsize::new(start_para));
        let active_sentence = Arc::new(Mutex::new(None));
        let sentence_index = Arc::new(AtomicUsize::new(0));
        let total_sentences = Arc::new(AtomicUsize::new(0));
        let current_sentence_text = Arc::new(Mutex::new(String::new()));
        let chapter_finished = Arc::new(AtomicBool::new(false));

        self.playing = playing.clone();
        self.paused = paused.clone();
        self.stop_flag = stop_flag.clone();
        self.skip_req = skip_req.clone();
        self.restart_req = restart_req.clone();
        self.jump_req = jump_req.clone();
        self.active_para = active_para.clone();
        self.active_sentence = active_sentence.clone();
        self.sentence_index = sentence_index.clone();
        self.total_sentences = total_sentences.clone();
        self.current_sentence_text = current_sentence_text.clone();
        self.chapter_finished = chapter_finished.clone();
        let sleep_timer = self.sleep_timer.clone();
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
            for (range, sent) in split_spoken_sentences(text, lang) {
                flat_sents.push((p_idx, range, sent));
            }
        }
        total_sentences.store(flat_sents.len(), Ordering::Relaxed);
        let start_sent_idx = flat_sents
            .iter()
            .position(|(p, _, _)| *p >= start_para)
            .unwrap_or(0);

        std::thread::Builder::new()
            .name("yedu-tts-worker".into())
            .spawn(move || {
                let mark_chapter_end = || {
                    if !is_single_scope && !stop_flag.load(Ordering::Relaxed) {
                        let eoc = sleep_timer.lock().is_ok_and(|g| g.is_end_of_chapter());
                        if eoc {
                            if let Ok(mut g) = sleep_timer.lock() {
                                *g = hanstat_media::audio::SleepTimerState::default();
                            }
                        } else {
                            chapter_finished.store(true, Ordering::SeqCst);
                        }
                    }
                };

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
                            total_sentences.store(track.cues.len(), Ordering::Relaxed);
                            let start_ci = track
                                .cues
                                .iter()
                                .position(|c| c.para_idx >= start_para)
                                .unwrap_or(0);
                            let nat_res = play_native_track_blocking(
                                &track,
                                start_ci,
                                &paragraphs,
                                lang,
                                &stop_flag,
                                &paused,
                                &skip_req,
                                &restart_req,
                                &jump_req,
                                &speed_bits,
                                &sleep_timer,
                                &active_para,
                                &active_sentence,
                                &sentence_index,
                                &current_sentence_text,
                                &completed_sentences,
                            );
                            match nat_res {
                                Ok(reached_end) => {
                                    if reached_end {
                                        mark_chapter_end();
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

                let local_s = (source == TtsSource::Local).then(|| cfg.local_settings(lang));
                let _listening = local_s.as_ref().map(|_| hanstat::tts_core::local::listen());
                let key_prefix = local_s.as_ref().map(|s| s.key_text()).unwrap_or_default();
                let key = azure_key.unwrap_or_default();
                let region = cfg.region.clone();
                let voice = cfg.active_azure_voice().to_owned();
                let rate_pct = cfg.azure_rate;
                let sys_voice = cfg.system_voice.clone();

                // Synthesize / load a single sentence (checking per-book preferred profile first!).
                let resolve_one = {
                    let book_cache = book_cache.clone();
                    let book_profile = book_profile.clone();
                    let local_s = local_s.clone();
                    let key_prefix = key_prefix.clone();
                    let key = key.clone();
                    let region = region.clone();
                    let voice = voice.clone();
                    let sys_voice = sys_voice.clone();
                    Arc::new(move |trimmed: &str| -> Result<(Vec<f32>, u32), String> {
                        // 1. Check per-book selected / imported voice profile clip on disk first.
                        if let Some(ref prof) = book_profile
                            && let Some(decoded) =
                                try_decode_profile_clip(&book_cache, prof, trimmed)
                        {
                            return Ok(decoded);
                        }
                        // 2. Fall back to active configured TTS engine.
                        match source {
                            TtsSource::System => hanstat::tts_core::system::synth_pcm(
                                trimmed,
                                (!sys_voice.is_empty()).then_some(sys_voice.as_str()),
                                lang,
                                traditional,
                            ),
                            TtsSource::Local => {
                                let ls = local_s.as_ref().ok_or("Local TTS not configured")?;
                                let opus_path = local_clip_path(&book_cache, &key_prefix, trimmed);
                                let cached_bytes = std::fs::read(&opus_path)
                                    .ok()
                                    .filter(|b| !b.is_empty())
                                    .or_else(|| {
                                        let legacy = legacy_local_clip_path(
                                            &book_cache,
                                            &key_prefix,
                                            trimmed,
                                        )?;
                                        let b = std::fs::read(&legacy)
                                            .ok()
                                            .filter(|b| !b.is_empty())?;
                                        let _ = std::fs::write(&opus_path, &b);
                                        save_local_speech_profile(&book_cache, ls);
                                        Some(b)
                                    });
                                if let Some(bytes) = cached_bytes {
                                    let mut out = Vec::new();
                                    hanstat::tts_core::opus::decode_into(&bytes, &mut out)
                                        .map(|r| (out, r))
                                } else if hanstat::tts_core::local::downloaded() {
                                    match hanstat::tts_core::local::make_chunk(
                                        std::slice::from_ref(&trimmed.to_owned()),
                                        &[0],
                                        None,
                                        ls,
                                    ) {
                                        Ok(mut clips) => {
                                            let pcm = clips.pop().unwrap_or_default();
                                            if let Ok(encoded) =
                                                hanstat::tts_core::opus::encode(&pcm)
                                            {
                                                let _ = std::fs::write(&opus_path, encoded);
                                                save_local_speech_profile(&book_cache, ls);
                                            }
                                            let f32s: Vec<f32> =
                                                pcm.iter().map(|&s| s as f32 / 32768.0).collect();
                                            Ok((f32s, hanstat::tts_core::opus::RATE))
                                        }
                                        Err(e) => Err(e.to_string()),
                                    }
                                } else {
                                    Err("Clip not cached and local TTS models are not downloaded."
                                        .to_owned())
                                }
                            }
                            TtsSource::Azure => {
                                if key.is_empty() {
                                    return Err(
                                        "Clip not cached and no Azure Speech key configured."
                                            .to_owned(),
                                    );
                                }
                                let azure_agent: ureq::Agent = ureq::Agent::config_builder()
                                    .timeout_global(Some(Duration::from_secs(25)))
                                    .http_status_as_error(false)
                                    .build()
                                    .into();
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
                            }
                        }
                    })
                };

                // 2-sentence background prefetch queue for Azure / System TTS.
                type PrefetchMap =
                    Arc<Mutex<std::collections::HashMap<usize, Result<(Vec<f32>, u32), String>>>>;
                let prefetch_cache: PrefetchMap =
                    Arc::new(Mutex::new(std::collections::HashMap::new()));
                let prefetch_inflight: Arc<Mutex<std::collections::HashSet<usize>>> =
                    Arc::new(Mutex::new(std::collections::HashSet::new()));
                let schedule_prefetch = |target_idx: usize| {
                    if source == TtsSource::Local || target_idx >= flat_sents.len() {
                        return;
                    }
                    if prefetch_cache
                        .lock()
                        .is_ok_and(|g| g.contains_key(&target_idx))
                    {
                        return;
                    }
                    if let Ok(mut inf) = prefetch_inflight.lock()
                        && !inf.insert(target_idx)
                    {
                        return;
                    }
                    let text_c = flat_sents[target_idx].2.clone();
                    let resolver = resolve_one.clone();
                    let cache_c = prefetch_cache.clone();
                    let inf_c = prefetch_inflight.clone();
                    let stop_c = stop_flag.clone();
                    let _ = std::thread::Builder::new()
                        .name("yedu-tts-prefetch".into())
                        .spawn(move || {
                            if !stop_c.load(Ordering::Relaxed) {
                                let res = resolver(&text_c);
                                if let Ok(mut g) = cache_c.lock() {
                                    g.insert(target_idx, res);
                                }
                            }
                            if let Ok(mut inf) = inf_c.lock() {
                                inf.remove(&target_idx);
                            }
                        });
                };

                // Persistent output stream kept open across sentences for gapless transitions.
                let mut persistent_player = PersistentSentencePlayer::new(
                    stop_flag.clone(),
                    paused.clone(),
                    skip_req.clone(),
                    restart_req.clone(),
                    active_sentence.clone(),
                );

                let mut si = start_sent_idx;
                let mut reached_chapter_end = false;
                while si < flat_sents.len() {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let (p_idx, ref range, ref trimmed) = flat_sents[si];
                    active_para.store(p_idx, Ordering::Relaxed);
                    sentence_index.store(si, Ordering::Relaxed);
                    if let Ok(mut g) = active_sentence.lock() {
                        *g = Some((p_idx, range.clone(), 0.0));
                    }
                    if let Ok(mut g) = current_sentence_text.lock() {
                        *g = trimmed.clone();
                    }

                    // Kick off 2-sentence lookahead prefetch while current sentence prepares/plays.
                    schedule_prefetch(si + 1);
                    schedule_prefetch(si + 2);

                    let decoded = if let Some(prefetched) =
                        prefetch_cache.lock().ok().and_then(|mut g| g.remove(&si))
                    {
                        prefetched
                    } else {
                        resolve_one(trimmed)
                    };

                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let played_dur = match decoded {
                        Ok((samples, rate)) => {
                            if let Err(e) = persistent_player.play_sentence(
                                &samples,
                                rate,
                                &speed_bits,
                                &sleep_timer,
                                &jump_req,
                            ) {
                                if let Ok(mut g) = err_slot.lock() {
                                    *g = Some(e);
                                }
                                break;
                            }
                            let spd = f64::from(
                                f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5),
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

                    // Handle sentence-level click-to-jump.
                    if let Some((jp_para, jp_off)) = jump_req.lock().ok().and_then(|mut g| g.take())
                        && let Some(target_si) = flat_sents
                            .iter()
                            .position(|(p, r, _)| {
                                *p == jp_para
                                    && jp_off.is_none_or(|off| r.contains(&off) || r.start >= off)
                            })
                            .or_else(|| flat_sents.iter().position(|(p, _, _)| *p >= jp_para))
                    {
                        si = target_si;
                        continue;
                    }

                    // Handle "Restart current sentence".
                    if restart_req.swap(false, Ordering::SeqCst) {
                        continue;
                    }

                    let delta = skip_req.swap(0, Ordering::SeqCst);
                    if delta == 0 && !stop_flag.load(Ordering::Relaxed) {
                        let chars = crate::reader_state::count_counted_chars(trimmed, lang);
                        if chars > 0
                            && played_dur > 0.05
                            && let Ok(mut g) = completed_sentences.lock()
                        {
                            g.push((chars, played_dur, p_idx, range.start, trimmed.to_string()));
                        }
                    }
                    if delta < 0 {
                        si = si.saturating_sub((-delta) as usize);
                    } else if delta > 0 {
                        si = si.saturating_add(delta as usize);
                    } else {
                        si += 1;
                    }
                    if si >= flat_sents.len() {
                        reached_chapter_end = true;
                    }
                }
                drop(persistent_player);
                if reached_chapter_end {
                    mark_chapter_end();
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

fn try_decode_profile_clip(
    dir: &std::path::Path,
    speech: &hanstat_media::audio::Speech,
    text: &str,
) -> Option<(Vec<f32>, u32)> {
    let ext = speech.ext();
    let canonical = dir.join(format!("{:016x}.{ext}", speech.key(text)));
    let bytes = std::fs::read(&canonical)
        .ok()
        .filter(|b| !b.is_empty())
        .or_else(|| {
            let legacy = dir.join(format!("{:016x}.{ext}", speech.legacy_key(text)));
            std::fs::read(&legacy).ok().filter(|b| !b.is_empty())
        })?;
    if speech.local.is_some() {
        let mut out = Vec::new();
        hanstat::tts_core::opus::decode_into(&bytes, &mut out)
            .ok()
            .map(|r| (out, r))
    } else {
        decode_mp3_mono(bytes).ok()
    }
}

pub fn cached_azure_voices_path(region: &str) -> PathBuf {
    let clean: String = region
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let suffix = if clean.is_empty() { "default" } else { &clean };
    hanstat::models::cache_dir().join(format!("azure_voices_{suffix}.json"))
}

pub fn load_cached_azure_voices(region: &str, lang: Lang) -> Vec<(String, String)> {
    let path = cached_azure_voices_path(region);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(all) = serde_json::from_str::<Vec<hanstat::tts_core::azure::Voice>>(&raw) else {
        return Vec::new();
    };
    hanstat::tts_core::azure::available_voices_for(all, lang)
        .into_iter()
        .map(|v| {
            let lbl = v.label();
            (v.short_name, lbl)
        })
        .collect()
}

pub fn fetch_azure_voices_blocking(
    region: &str,
    lang: Lang,
) -> Result<Vec<(String, String)>, String> {
    let key = AZURE_SLOT
        .load()?
        .ok_or_else(|| "Save an Azure Speech key first".to_owned())?;
    let all = hanstat::tts_core::azure::Azure::new(region, &key)
        .voices()
        .map_err(|e| e.to_string())?;
    // Persist full region voice catalog to disk so Settings can restore it offline uncapped.
    let cache_path = cached_azure_voices_path(region);
    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(&all) {
        let _ = std::fs::write(&cache_path, json);
    }
    let filtered = hanstat::tts_core::azure::available_voices_for(all, lang);
    Ok(filtered
        .into_iter()
        .map(|v| {
            let lbl = v.label();
            (v.short_name, lbl)
        })
        .collect())
}

/// Summary of cached audio for a single book (for Desktop's per-book Audio Dashboard).
#[derive(Clone, Debug, Default)]
pub struct BookAudioProfileItem {
    pub profile_id: String,
    pub label: String,
    #[allow(dead_code)]
    pub is_local: bool,
    pub ext: String,
    pub cached_clips: usize,
    pub total_sentences: usize,
    pub preferred: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BookAudioDashboardInfo {
    pub book_id: String,
    pub book_title: String,
    pub total_sentences: usize,
    pub cached_files: usize,
    pub total_bytes: u64,
    pub profiles: Vec<BookAudioProfileItem>,
}

pub fn scan_book_audio_dashboard_blocking(
    book_id: &str,
    book_title: &str,
    book_path: &std::path::Path,
) -> Result<BookAudioDashboardInfo, String> {
    let dir = book_audio_cache_dir(book_id);
    let epub = hanstat_reading_core::epub::Epub::open(
        book_path,
        hanstat_reading_core::extract::EncodingChoice::Auto,
        hanstat_reading_core::extract::LanguageChoice::Auto,
    )
    .map_err(|e| e.to_string())?;
    let mut sentences = Vec::new();
    let mut sheets = hanstat_reading_core::tree::SheetCache::default();
    for href in &epub.spine {
        let ch = hanstat_reading_core::tree::build(&epub, href, &mut sheets);
        for range in hanstat_media::audio::sentences_from_chapter(&ch) {
            sentences.push(hanstat_media::audio::sentence_text(&ch.chars, &range));
        }
    }
    let mut cached_files = 0usize;
    let mut total_bytes = 0u64;
    let mut clip_set = std::collections::HashSet::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            if let Ok(meta) = ent.metadata()
                && meta.is_file()
                && meta.len() > 0
            {
                let name = ent.file_name().to_string_lossy().to_string();
                if hanstat_media::audio::is_clip_filename(&name) {
                    cached_files += 1;
                    total_bytes += meta.len();
                    clip_set.insert(name);
                }
            }
        }
    }
    let native_dir = dir.join("native");
    if let Ok(rd) = std::fs::read_dir(&native_dir) {
        for ent in rd.flatten() {
            if let Ok(meta) = ent.metadata()
                && meta.is_file()
            {
                total_bytes += meta.len();
            }
        }
    }
    let preferred =
        hanstat_media::audio::resolve_active_profile(&dir, None).map(|s| s.profile_id());
    let (loaded, _) = hanstat_media::audio::load_profiles(&dir);
    let mut profiles = Vec::new();
    for speech in loaded {
        let pid = speech.profile_id();
        let ext = speech.ext().to_owned();
        let hits = sentences
            .iter()
            .filter(|s| {
                clip_set.contains(&format!("{:016x}.{ext}", speech.key(s)))
                    || clip_set.contains(&format!("{:016x}.{ext}", speech.legacy_key(s)))
            })
            .count();
        profiles.push(BookAudioProfileItem {
            preferred: preferred.as_deref() == Some(pid.as_str()),
            profile_id: pid,
            label: speech.label(),
            is_local: speech.local.is_some(),
            ext,
            cached_clips: hits,
            total_sentences: sentences.len(),
        });
    }
    Ok(BookAudioDashboardInfo {
        book_id: book_id.to_owned(),
        book_title: book_title.to_owned(),
        total_sentences: sentences.len(),
        cached_files,
        total_bytes,
        profiles,
    })
}

pub fn set_book_preferred_profile(book_id: &str, profile_id: &str) -> Result<(), String> {
    let dir = book_audio_cache_dir(book_id);
    let (loaded, _) = hanstat_media::audio::load_profiles(&dir);
    let speech = loaded
        .into_iter()
        .find(|s| s.profile_id() == profile_id)
        .ok_or_else(|| "Voice profile not found for this book".to_owned())?;
    hanstat_media::audio::save_speech_profile(&dir, &speech, false, true).map_err(|e| e.to_string())
}

pub fn clear_book_audio_with_tombstone(book_id: &str) -> Result<(), String> {
    let dir = book_audio_cache_dir(book_id);
    let now = now_unix_ms();
    let mut files = Vec::new();
    if dir.exists() {
        for sub in ["", "native", "profiles"] {
            let sub_dir = if sub.is_empty() {
                dir.clone()
            } else {
                dir.join(sub)
            };
            if let Ok(rd) = std::fs::read_dir(&sub_dir) {
                for ent in rd.flatten() {
                    if ent.metadata().is_ok_and(|m| m.is_file()) {
                        let name = ent.file_name().to_string_lossy().to_string();
                        let rel = if sub.is_empty() {
                            name
                        } else {
                            format!("{sub}/{name}")
                        };
                        files.push(rel);
                    }
                }
            }
        }
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    if files.is_empty() {
        files.push("*".to_owned());
    }
    let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|tb| {
        for rel in &files {
            tb.record_audio_deleted(book_id, rel, now);
        }
    });
    Ok(())
}

/// Fixed short sentence spoken when auditioning voices on selection.
pub const VOICE_PREVIEW_SIMPLIFIED: &str = "夏夜的风轻轻吹过窗台，远处的灯火如同散落的星辰。";
pub const VOICE_PREVIEW_TRADITIONAL: &str = "夏夜的風輕輕吹過窗台，遠處的燈火如同散落的星辰。";
pub const VOICE_PREVIEW_KOREAN: &str =
    "여름밤 바람이 창가를 스치고, 멀리 불빛이 별처럼 반짝입니다.";
pub const VOICE_PREVIEW_JAPANESE: &str =
    "夏の夜の風が窓辺をそっと吹き抜け、遠くの灯りが星のように瞬いている。";

#[derive(Clone, Debug)]
pub enum VoicePreviewTarget {
    Local(hanstat::tts_core::local::LocalSettings),
    Azure {
        region: String,
        voice: String,
        rate_pct: i32,
    },
    System {
        voice: String,
        lang: Lang,
        traditional: bool,
    },
}

#[derive(Clone, Debug)]
pub struct VoicePreviewRequest {
    pub id: String,
    pub sentence: &'static str,
    pub target: VoicePreviewTarget,
}

const VOICE_PREVIEW_ENGLISH: &str =
    "The evening rain softened over the rooftops as she opened the book to the first chapter.";
const VOICE_PREVIEW_GERMAN: &str =
    "Der Abendregen fiel leise auf die Dächer, als sie das Buch im ersten Kapitel aufschlug.";
const VOICE_PREVIEW_FRENCH: &str = "La pluie du soir tombait doucement sur les toits tandis qu’elle ouvrait le livre au premier chapitre.";
const VOICE_PREVIEW_SPANISH: &str = "La lluvia de la tarde caía suavemente sobre los tejados mientras ella abría el libro por el primer capítulo.";
const VOICE_PREVIEW_INDONESIAN: &str =
    "Hujan sore turun perlahan di atas atap ketika ia membuka buku pada bab pertama.";

pub fn voice_preview_sentence(slot: VoiceLangSlot) -> &'static str {
    match slot {
        VoiceLangSlot::Simplified => VOICE_PREVIEW_SIMPLIFIED,
        VoiceLangSlot::Traditional => VOICE_PREVIEW_TRADITIONAL,
        VoiceLangSlot::Korean => VOICE_PREVIEW_KOREAN,
        VoiceLangSlot::Japanese => VOICE_PREVIEW_JAPANESE,
        VoiceLangSlot::English => VOICE_PREVIEW_ENGLISH,
        VoiceLangSlot::German => VOICE_PREVIEW_GERMAN,
        VoiceLangSlot::French => VOICE_PREVIEW_FRENCH,
        VoiceLangSlot::Spanish => VOICE_PREVIEW_SPANISH,
        VoiceLangSlot::Indonesian => VOICE_PREVIEW_INDONESIAN,
    }
}

pub fn voice_preview_sentence_for_azure(voice: &str, slot: VoiceLangSlot) -> &'static str {
    if voice.starts_with("ja-") {
        VOICE_PREVIEW_JAPANESE
    } else if voice.starts_with("ko-") {
        VOICE_PREVIEW_KOREAN
    } else if voice.starts_with("en-") {
        VOICE_PREVIEW_ENGLISH
    } else if voice.starts_with("de-") {
        VOICE_PREVIEW_GERMAN
    } else if voice.starts_with("fr-") {
        VOICE_PREVIEW_FRENCH
    } else if voice.starts_with("es-") {
        VOICE_PREVIEW_SPANISH
    } else if voice.starts_with("id-") {
        VOICE_PREVIEW_INDONESIAN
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
            let ls = cfg.local_settings(slot.lang());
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
        TtsSource::System => {
            let slot = cfg.active_slot;
            let voice = cfg.system_voice.clone();
            VoicePreviewRequest {
                id: format!("system:{}:{voice}", slot.key()),
                sentence: voice_preview_sentence(slot),
                target: VoicePreviewTarget::System {
                    voice,
                    lang: slot.lang(),
                    traditional: slot == VoiceLangSlot::Traditional,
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
        VoicePreviewTarget::System { voice, .. } => {
            let h = hanstat_reading_core::xxh64::xxh64(
                format!("sys|{}|{}", voice, req.sentence).as_bytes(),
                0,
            );
            dir.join(format!("{h:016x}.wav"))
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
            VoicePreviewTarget::System { .. } => hanstat::tts_core::system::decode_wav_mono(&bytes),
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
        VoicePreviewTarget::System {
            voice,
            lang,
            traditional,
        } => {
            let wav = hanstat::tts_core::system::synth_wav(
                req.sentence,
                (!voice.is_empty()).then_some(voice.as_str()),
                *lang,
                *traditional,
            )?;
            write_preview_cache_atomic(&path, &wav);
            hanstat::tts_core::system::decode_wav_mono(&wav)
        }
    }
}

/// Load a cached voice preview clip from disk, or synthesize and persist it on first use.
pub fn prepare_voice_preview_blocking(
    req: &VoicePreviewRequest,
) -> Result<(Vec<f32>, u32), String> {
    prepare_voice_preview_in(&voice_preview_cache_dir(), req)
}

/// Ready-to-use Qwen3-TTS VoiceDesign presets (native audiobook narrators).
#[derive(Clone, Copy, Debug)]
pub struct VoiceDesignPreset {
    pub label: &'static str,
    pub lang: Lang,
    pub name: &'static str,
    pub description: &'static str,
    pub sample_text: &'static str,
}

pub const VOICE_DESIGN_PRESETS: &[VoiceDesignPreset] = &[
    VoiceDesignPreset {
        label: "English Narrator",
        lang: Lang::En,
        name: "English Narrator",
        description: "A warm, clear native English audiobook narrator with calm, steady pacing and crisp diction.",
        sample_text: VOICE_PREVIEW_ENGLISH,
    },
    VoiceDesignPreset {
        label: "German Narrator",
        lang: Lang::De,
        name: "German Narrator",
        description: "A warm, clear native German audiobook narrator with natural standard Hochdeutsch pronunciation and calm pacing.",
        sample_text: VOICE_PREVIEW_GERMAN,
    },
    VoiceDesignPreset {
        label: "French Narrator",
        lang: Lang::Fr,
        name: "French Narrator",
        description: "A warm, clear native French audiobook narrator with natural Parisian French pronunciation and calm pacing.",
        sample_text: VOICE_PREVIEW_FRENCH,
    },
    VoiceDesignPreset {
        label: "Spanish (Spain) Narrator",
        lang: Lang::Es,
        name: "Spanish (Spain) Narrator",
        description: "A warm, clear native Castilian Spanish (Spain) audiobook narrator with natural Madrid pronunciation and calm pacing.",
        sample_text: VOICE_PREVIEW_SPANISH,
    },
    VoiceDesignPreset {
        label: "Spanish (Latin America) Narrator",
        lang: Lang::Es,
        name: "Spanish (Latin America) Narrator",
        description: "A warm, clear native Latin American Spanish audiobook narrator with neutral Mexican pronunciation and steady pacing.",
        sample_text: VOICE_PREVIEW_SPANISH,
    },
    VoiceDesignPreset {
        label: "Japanese Narrator",
        lang: Lang::Ja,
        name: "Japanese Narrator",
        description: "A calm, clear native Japanese audiobook narrator with natural Tokyo intonation and gentle pacing.",
        sample_text: VOICE_PREVIEW_JAPANESE,
    },
    VoiceDesignPreset {
        label: "Korean Narrator",
        lang: Lang::Ko,
        name: "Korean Narrator",
        description: "A warm, clear native Korean audiobook narrator with natural standard Seoul pronunciation and steady pacing.",
        sample_text: VOICE_PREVIEW_KOREAN,
    },
    VoiceDesignPreset {
        label: "Mandarin Narrator",
        lang: Lang::Zh,
        name: "Mandarin Narrator",
        description: "声音温和沉稳、吐字清晰、节奏自然的中文有声书旁白。",
        sample_text: VOICE_PREVIEW_SIMPLIFIED,
    },
];

pub fn design_voice_preview_for_lang_blocking(
    lang: Lang,
    description: &str,
    sample_text: &str,
    seed: u64,
) -> Result<(Vec<u8>, Vec<i16>), String> {
    let sample =
        hanstat::tts_core::local::design_sample_for_lang(lang, description, sample_text, seed)?;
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
    let res = hanstat::tts_core::local::VoiceStore::default().delete_voice(id);
    if res.is_ok() {
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|tb| {
            tb.record_voice_deleted(id, now_unix_ms());
        });
    }
    res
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
    let mut added = Vec::new();
    for path in paths {
        match store.import_voice_with_id(path) {
            Ok(Some((id, name))) => {
                added.push(id);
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
    let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|t| {
        for id in &added {
            t.record_voice_added_manual(id, now_unix_ms());
        }
    });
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

/// Canonical Azure clip key matching `hanstat_media::audio::Speech::key`.
fn azure_clip_hash(voice: &str, rate_pct: i32, text: &str) -> u64 {
    hanstat_media::audio::azure_clip_hash(voice, rate_pct, text)
}

/// Canonical Local Qwen3-TTS clip key matching `hanstat_media::audio::Speech::key`.
fn local_clip_hash(key_prefix: &str, text: &str) -> u64 {
    hanstat_media::audio::local_clip_hash(key_prefix, text)
}

fn local_clip_path(dir: &std::path::Path, key_prefix: &str, text: &str) -> PathBuf {
    dir.join(format!("{:016x}.opus", local_clip_hash(key_prefix, text)))
}

fn legacy_local_clip_path(dir: &std::path::Path, key_prefix: &str, text: &str) -> Option<PathBuf> {
    let h = legacy_local_clip_hash(key_prefix, text);
    Some(dir.join(format!("{h:016x}.opus")))
}

fn legacy_local_clip_hash(key_prefix: &str, text: &str) -> u64 {
    hanstat_media::audio::legacy_local_clip_hash(key_prefix, text)
}

fn legacy_azure_clip_hash(voice: &str, rate_pct: i32, text: &str) -> u64 {
    hanstat_media::audio::legacy_azure_clip_hash(voice, rate_pct, text)
}

fn save_azure_speech_profile(dir: &std::path::Path, voice: &str, rate_pct: i32) {
    let speech = hanstat_media::audio::Speech::azure(voice, rate_pct);
    let _ = hanstat_media::audio::save_speech_profile(dir, &speech, true, false);
}

fn save_local_speech_profile(dir: &std::path::Path, ls: &hanstat::tts_core::local::LocalSettings) {
    let speech = hanstat_media::audio::Speech::local(ls.clone());
    let _ = hanstat_media::audio::save_speech_profile(dir, &speech, true, false);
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

    if !hanstat_sync::lan::is_book_id(book_id) {
        return std::collections::BTreeMap::new();
    }

    let book_dir = book_audio_cache_dir(book_id);
    let mut out = hanstat_media::audio::collect_book_audio_dir_files(&book_dir);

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

/// Export a book's cached TTS / native audio clips (plus optional book file)
/// as a canonical streaming `.hbook` (`hanstat-book-audio` v1) archive compatible
/// with Android & desktop.
pub fn export_hbook_package(
    book_path: &std::path::Path,
    book_id: &str,
    include_book: bool,
    dest: &std::path::Path,
) -> Result<usize, String> {
    let extra_files = collect_book_audio_files(book_id, book_path);
    let filename = book_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("book.epub");
    let audio_dir = book_audio_cache_dir(book_id);
    hanstat_media::audio::export_hbook(
        book_id,
        filename,
        book_path,
        &audio_dir,
        &extra_files,
        dest,
        include_book,
    )
    .map(|n| n as usize)
}

fn lang_choice_for(lang: Lang) -> hanstat_reading_core::extract::LanguageChoice {
    hanstat_reading_core::extract::LanguageChoice::from_lang(lang)
}

fn collect_extra_native_for_epub(
    epub: &hanstat_reading_core::epub::Epub,
    book_path: &std::path::Path,
    book_id: &str,
) -> std::collections::BTreeMap<usize, (PathBuf, Option<PathBuf>)> {
    let mut extra_native = std::collections::BTreeMap::new();
    for (spine, href) in epub.spine.iter().enumerate() {
        let native_ctx = NativeAudioCtx {
            book_path: book_path.to_path_buf(),
            spine_idx: spine,
            spine_href: Some(href.clone()),
            epub: None,
        };
        if let Some(pair) = find_duchinese_audio_files(book_id, spine, Some(&native_ctx)) {
            extra_native.insert(spine, pair);
        }
    }
    extra_native
}

fn open_or_reuse_epub(
    existing_epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    book_path: &std::path::Path,
    lang: Lang,
) -> Result<Arc<hanstat_reading_core::epub::Epub>, String> {
    if let Some(ep) = existing_epub {
        return Ok(ep);
    }
    hanstat_reading_core::epub::Epub::open(
        book_path,
        hanstat_reading_core::extract::EncodingChoice::Auto,
        lang_choice_for(lang),
    )
    .map(Arc::new)
}

/// Normalize the chosen destination path to carry the target audio extension
/// without mangling dots in book titles (e.g. `Vol. 1`), and derive optional
/// sibling `.srt` / `.vtt` subtitle paths.
pub fn resolve_audiobook_output_paths(
    chosen: &std::path::Path,
    format: hanstat_media::audio::AudiobookFormat,
    write_srt: bool,
    write_vtt: bool,
) -> (PathBuf, Option<PathBuf>, Option<PathBuf>) {
    let want_ext = format.ext();
    let audio_path = if chosen
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(want_ext))
    {
        chosen.to_path_buf()
    } else {
        let mut os = chosen.as_os_str().to_os_string();
        os.push(".");
        os.push(want_ext);
        PathBuf::from(os)
    };
    let srt_path = write_srt.then(|| audio_path.with_extension("srt"));
    let vtt_path = write_vtt.then(|| audio_path.with_extension("vtt"));
    (audio_path, srt_path, vtt_path)
}

/// Scan available cached/native audiobook voices and per-chapter audio coverage
/// for the desktop Export Audiobook dialog.
#[allow(clippy::too_many_arguments)]
pub fn scan_book_audiobook_sources(
    existing_epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    book_path: &std::path::Path,
    book_id: &str,
    lang: Lang,
    fallback_profiles: &[hanstat_media::audio::Speech],
    chapter_groups: &[(String, Vec<usize>)],
) -> Result<hanstat_media::audio::AudiobookScanResult, String> {
    let epub = open_or_reuse_epub(existing_epub, book_path, lang)?;
    let audio_dir = book_audio_cache_dir(book_id);
    let extra_native = collect_extra_native_for_epub(&epub, book_path, book_id);
    Ok(hanstat_media::audio::scan_audiobook_sources(
        &epub,
        &audio_dir,
        fallback_profiles,
        &extra_native,
        chapter_groups,
    ))
}

/// Export selected chapters of a book as a chaptered MP3 or Ogg Opus audiobook
/// (with embedded chapters + cover art) plus optional synchronized `.srt` / `.vtt`
/// subtitle tracks.
#[allow(clippy::too_many_arguments)]
pub fn export_book_audiobook(
    existing_epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    book_path: &std::path::Path,
    book_id: &str,
    title: &str,
    lang: Lang,
    traditional: bool,
    preferred_profile_id: Option<&str>,
    fallback_profiles: &[hanstat_media::audio::Speech],
    chapter_groups: &[(String, Vec<usize>)],
    format: hanstat_media::audio::AudiobookFormat,
    native_only: bool,
    tts_only: bool,
    dest_chosen: &std::path::Path,
    write_srt: bool,
    write_vtt: bool,
) -> Result<(hanstat_media::audio::AudiobookExportResult, PathBuf), String> {
    let epub = open_or_reuse_epub(existing_epub, book_path, lang)?;
    let audio_dir = book_audio_cache_dir(book_id);
    let extra_native = collect_extra_native_for_epub(&epub, book_path, book_id);
    let (dest_audio, dest_srt, dest_vtt) =
        resolve_audiobook_output_paths(dest_chosen, format, write_srt, write_vtt);
    let opts = hanstat_media::audio::AudiobookExportOptions {
        preferred_profile_id,
        fallback_profiles,
        selected_spines: None,
        chapter_groups: Some(chapter_groups),
        format: Some(format),
        tts_only,
        native_only,
        cover: hanstat::covers::store().chosen(book_id),
    };
    let res = hanstat_media::audio::export_audiobook(
        &epub,
        title,
        traditional,
        &audio_dir,
        &extra_native,
        &opts,
        Some(&dest_audio),
        dest_srt.as_deref(),
        dest_vtt.as_deref(),
    )?;
    Ok((res, dest_audio))
}

fn synthesize_azure_mp3(
    agent: &ureq::Agent,
    region: &str,
    key: &str,
    voice: &str,
    rate_pct: i32,
    text: &str,
) -> Result<Vec<u8>, String> {
    let region = region.trim();
    if !hanstat_media::audio::valid_azure_region(region) {
        return Err(format!(
            "“{region}” isn't an Azure region name (such as eastus or westeurope)"
        ));
    }
    let url = format!("https://{region}.tts.speech.microsoft.com/cognitiveservices/v1");
    let ssml = hanstat_media::audio::azure_ssml(text, voice, rate_pct);

    let mut resp = agent
        .post(&url)
        .header("Ocp-Apim-Subscription-Key", key.trim())
        .header("Content-Type", "application/ssml+xml")
        .header("X-Microsoft-OutputFormat", FORMAT)
        .send(ssml)
        .map_err(|e| format!("Azure TTS connection failed: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 {
        let retry = resp
            .headers()
            .get("Retry-After")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(hanstat_media::audio::classify_azure_status(status, &body, retry).to_string());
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
    let legacy_h = legacy_azure_clip_hash(voice, rate_pct, text);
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
    decode_audio_mono(bytes, "mp3")
}

/// Sound in one of the usual formats. `ending`: of the file it is from.
pub fn decode_audio_mono(bytes: Vec<u8>, ending: &str) -> Result<(Vec<f32>, u32), String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ending);
    let bad = |e: Error| format!("Audio decode error: {e}");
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
        .ok_or_else(|| "No audio track in the file".to_owned())?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| "No audio codec params in the file".to_owned())?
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

#[allow(dead_code)]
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

    // Pitch-preserving WSOLA time-stretch; supports live mid-clip speed adjustments
    // and Bluetooth output device switches by resuming from the proportional source offset.
    let mut src_resume_idx = 0usize;
    let mut device_retries = 0u32;
    while !stop.load(Ordering::Relaxed)
        && skip_req.load(Ordering::Relaxed) == 0
        && src_resume_idx < samples.len()
    {
        let applied_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
        let stretched = hanstat::tts_core::audio::stretch_owned(
            samples[src_resume_idx..].to_vec(),
            src_rate,
            applied_speed,
        );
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
        let ready = hanstat::tts_core::audio::resample_owned(stretched, src_rate, out_rate);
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

        let play_started_at = std::time::Instant::now();
        if let Some(cb) = on_start.take() {
            cb();
        }

        let mut speed_changed = false;
        while !finished.load(Ordering::Relaxed)
            && !stream_lost.load(Ordering::Relaxed)
            && !stop.load(Ordering::Relaxed)
            && skip_req.load(Ordering::Relaxed) == 0
        {
            let live_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
            if (live_speed - applied_speed).abs() > 0.01 {
                speed_changed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        if drain_tail
            && !speed_changed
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

        if (!stream_lost.load(Ordering::Relaxed) && !speed_changed)
            || finished.load(Ordering::Relaxed)
            || stop.load(Ordering::Relaxed)
            || skip_req.load(Ordering::Relaxed) != 0
        {
            return Ok(());
        }

        drop(stream);
        let played = pos.lock().map(|g| *g).unwrap_or(0).min(ready_len);
        let remaining_src = samples.len().saturating_sub(src_resume_idx);
        let advance =
            ((played as f64 / ready_len.max(1) as f64) * remaining_src as f64).round() as usize;
        src_resume_idx = (src_resume_idx + advance).min(samples.len());
        if stream_lost.load(Ordering::Relaxed) {
            device_retries += 1;
            if device_retries >= 3 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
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

/// Persistent `cpal` output stream kept open across consecutive TTS sentences
/// for gapless transitions, live speed changes, and smooth sleep-timer fade-out.
struct PersistentSentencePlayer {
    stream: Option<cpal::Stream>,
    out_rate: u32,
    buf: Arc<Mutex<(Arc<Vec<f32>>, usize)>>,
    finished: Arc<AtomicBool>,
    stream_lost: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    skip_req: Arc<AtomicIsize>,
    restart_req: Arc<AtomicBool>,
    active_sentence: ActiveSentence,
}

impl PersistentSentencePlayer {
    fn new(
        stop: Arc<AtomicBool>,
        paused: Arc<AtomicBool>,
        skip_req: Arc<AtomicIsize>,
        restart_req: Arc<AtomicBool>,
        active_sentence: ActiveSentence,
    ) -> Self {
        Self {
            stream: None,
            out_rate: 0,
            buf: Arc::new(Mutex::new((Arc::new(Vec::new()), 0))),
            finished: Arc::new(AtomicBool::new(true)),
            stream_lost: Arc::new(AtomicBool::new(false)),
            gain_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            stop,
            paused,
            skip_req,
            restart_req,
            active_sentence,
        }
    }

    fn ensure_stream(&mut self) -> Result<u32, String> {
        if self.stream.is_some() && !self.stream_lost.load(Ordering::Relaxed) {
            return Ok(self.out_rate);
        }
        self.stream = None;
        self.stream_lost.store(false, Ordering::SeqCst);
        let (device, supported) = select_output_device()?;
        let out_rate = supported.sample_rate();
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let channels = config.channels.max(1) as usize;
        let err_cb = {
            let lost = self.stream_lost.clone();
            move |_e: cpal::Error| {
                lost.store(true, Ordering::SeqCst);
            }
        };
        macro_rules! build {
            ($t:ty) => {{
                let buf_c = self.buf.clone();
                let fin_c = self.finished.clone();
                let gain_c = self.gain_bits.clone();
                let stop_c = self.stop.clone();
                let paused_c = self.paused.clone();
                let skip_c = self.skip_req.clone();
                let restart_c = self.restart_req.clone();
                device.build_output_stream::<$t, _, _>(
                    config,
                    move |out: &mut [$t], _| {
                        let silence = <$t as cpal::Sample>::from_sample(0.0f32);
                        if stop_c.load(Ordering::Relaxed)
                            || skip_c.load(Ordering::Relaxed) != 0
                            || restart_c.load(Ordering::Relaxed)
                        {
                            out.fill(silence);
                            fin_c.store(true, Ordering::Relaxed);
                            return;
                        }
                        if paused_c.load(Ordering::Relaxed) {
                            out.fill(silence);
                            return;
                        }
                        let gain = f32::from_bits(gain_c.load(Ordering::Relaxed)).clamp(0.0, 1.0);
                        let Ok(mut g) = buf_c.lock() else {
                            out.fill(silence);
                            return;
                        };
                        let (ref data, ref mut p) = *g;
                        for frame in out.chunks_mut(channels) {
                            if *p >= data.len() {
                                frame.fill(silence);
                                fin_c.store(true, Ordering::Relaxed);
                            } else {
                                let sample = <$t as cpal::Sample>::from_sample(data[*p] * gain);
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
        let stream = match format {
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
        .map_err(|e| format!("Audio stream failed: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("Audio play failed: {e}"))?;
        self.out_rate = out_rate;
        self.stream = Some(stream);
        Ok(out_rate)
    }

    fn play_sentence(
        &mut self,
        samples: &[f32],
        src_rate: u32,
        speed_bits: &Arc<AtomicU32>,
        sleep_timer: &Arc<Mutex<hanstat_media::audio::SleepTimerState>>,
        jump_req: &JumpRequest,
    ) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }
        let voiced = hanstat_media::audio::voiced_range(samples);
        let mut src_resume_idx = 0usize;
        let mut device_retries = 0u32;
        while !self.stop.load(Ordering::Relaxed)
            && self.skip_req.load(Ordering::Relaxed) == 0
            && !self.restart_req.load(Ordering::Relaxed)
            && jump_req.lock().is_ok_and(|g| g.is_none())
            && src_resume_idx < samples.len()
        {
            let applied_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
            let stretched = hanstat::tts_core::audio::stretch_owned(
                samples[src_resume_idx..].to_vec(),
                src_rate,
                applied_speed,
            );
            if stretched.is_empty() {
                return Ok(());
            }
            let out_rate = match self.ensure_stream() {
                Ok(r) => {
                    device_retries = 0;
                    r
                }
                Err(_) if device_retries < 2 => {
                    device_retries += 1;
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
                Err(e) => return Err(e),
            };
            let ready = hanstat::tts_core::audio::resample_owned(stretched, src_rate, out_rate);
            if ready.is_empty() {
                return Ok(());
            }
            let ready_len = ready.len();
            // The sample of the clip that sample `played` of `ready` came from.
            let remaining_src = samples.len().saturating_sub(src_resume_idx);
            let src_at = |played: usize| {
                let advance = (played.min(ready_len) as f64 / ready_len as f64
                    * remaining_src as f64)
                    .round() as usize;
                (src_resume_idx + advance).min(samples.len())
            };
            if let Ok(mut g) = self.buf.lock() {
                *g = (Arc::new(ready), 0);
            }
            self.finished.store(false, Ordering::SeqCst);

            let mut speed_changed = false;
            while !self.finished.load(Ordering::Relaxed)
                && !self.stream_lost.load(Ordering::Relaxed)
                && !self.stop.load(Ordering::Relaxed)
                && self.skip_req.load(Ordering::Relaxed) == 0
                && !self.restart_req.load(Ordering::Relaxed)
                && jump_req.lock().is_ok_and(|g| g.is_none())
            {
                let now = now_unix_ms();
                if let Ok(mut st) = sleep_timer.lock() {
                    if st.is_expired(now) {
                        self.gain_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                        self.paused.store(true, Ordering::SeqCst);
                        *st = hanstat_media::audio::SleepTimerState::default();
                    } else {
                        self.gain_bits
                            .store(st.fade_gain(now).to_bits(), Ordering::Relaxed);
                    }
                }
                let live_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
                if (live_speed - applied_speed).abs() > 0.01 {
                    speed_changed = true;
                    break;
                }
                let played = self.buf.lock().map_or(0, |g| g.1);
                set_voice_at(
                    &self.active_sentence,
                    hanstat_media::audio::voice_fraction(src_at(played), &voiced),
                );
                std::thread::sleep(Duration::from_millis(20));
            }

            if (!self.stream_lost.load(Ordering::Relaxed) && !speed_changed)
                || self.finished.load(Ordering::Relaxed)
                || self.stop.load(Ordering::Relaxed)
                || self.skip_req.load(Ordering::Relaxed) != 0
                || self.restart_req.load(Ordering::Relaxed)
                || jump_req.lock().is_ok_and(|g| g.is_some())
            {
                return Ok(());
            }
            let played = self.buf.lock().map_or(0, |g| g.1);
            src_resume_idx = src_at(played);
            if self.stream_lost.load(Ordering::Relaxed) {
                self.stream = None;
                device_retries += 1;
                if device_retries >= 3 {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        Ok(())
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
    sleep_gain_bits: Arc<AtomicU32>,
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
            let sleep_gain_c = sleep_gain_bits.clone();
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
                    let sleep_gain =
                        f32::from_bits(sleep_gain_c.load(Ordering::Relaxed)).clamp(0.0, 1.0);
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
                            let sample =
                                <$t as cpal::Sample>::from_sample(data_c[p] * gain * sleep_gain);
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
    lang: Lang,
    completed_sentences: &Arc<Mutex<Vec<CompletedSentence>>>,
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
    let chars = crate::reader_state::count_counted_chars(clip_text, lang);
    let samples = cue.end_sample.saturating_sub(cue.start_sample);
    let audio_secs = (samples as f64 / f64::from(rate.max(1))) / f64::from(speed.clamp(0.5, 2.5));
    if chars > 0
        && audio_secs > 0.05
        && let Ok(mut g) = completed_sentences.lock()
    {
        g.push((
            chars,
            audio_secs,
            cue.para_idx,
            cue.range.start,
            clip_text.to_owned(),
        ));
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
    lang: Lang,
    stop: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    skip_req: &Arc<AtomicIsize>,
    restart_req: &Arc<AtomicBool>,
    jump_req: &JumpRequest,
    speed_bits: &Arc<AtomicU32>,
    sleep_timer: &Arc<Mutex<hanstat_media::audio::SleepTimerState>>,
    active_para: &Arc<AtomicUsize>,
    active_sentence: &ActiveSentence,
    sentence_index: &Arc<AtomicUsize>,
    current_sentence_text: &Arc<Mutex<String>>,
    completed_sentences: &Arc<Mutex<Vec<CompletedSentence>>>,
) -> Result<bool, String> {
    if track.pcm.is_empty() || track.cues.is_empty() || track.rate == 0 {
        return Ok(false);
    }

    let mut cur_cue = start_cue_idx.min(track.cues.len() - 1);
    let mut resume_src = track.cues[cur_cue].start_sample.min(track.pcm.len());
    let mut last_reported_cue: Option<usize> = None;
    let sleep_gain_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));

    let set_active = |ci: usize| {
        let cue = &track.cues[ci];
        active_para.store(cue.para_idx, Ordering::Relaxed);
        sentence_index.store(ci, Ordering::Relaxed);
        if let Ok(mut g) = active_sentence.lock() {
            *g = (!cue.range.is_empty()).then(|| (cue.para_idx, cue.range.clone(), 0.0));
        }
        if let Ok(mut g) = current_sentence_text.lock() {
            *g = paragraphs
                .get(cue.para_idx)
                .map(|p| {
                    if !cue.range.is_empty()
                        && cue.range.end <= p.len()
                        && p.is_char_boundary(cue.range.start)
                        && p.is_char_boundary(cue.range.end)
                    {
                        p[cue.range.clone()].trim().to_owned()
                    } else {
                        p.trim().to_owned()
                    }
                })
                .unwrap_or_default();
        }
    };
    set_active(cur_cue);
    let voice_of = |ci: usize| {
        let cue = &track.cues[ci];
        let end = cue.end_sample.min(track.pcm.len());
        let start = cue.start_sample.min(end);
        let voiced = hanstat_media::audio::voiced_range(&track.pcm[start..end]);
        (ci, start + voiced.start..start + voiced.end)
    };
    let mut voice = voice_of(cur_cue);

    let mut device_retries = 0u32;
    while !stop.load(Ordering::Relaxed) && resume_src < track.pcm.len() {
        let applied_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
        let stretched =
            hanstat::tts_core::audio::stretch_owned(track.pcm.clone(), track.rate, applied_speed);
        if stretched.is_empty() {
            return Ok(true);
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
            return Ok(true);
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
            sleep_gain_bits.clone(),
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
            let now = now_unix_ms();
            if let Ok(mut st) = sleep_timer.lock() {
                if st.is_expired(now) {
                    sleep_gain_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                    paused.store(true, Ordering::SeqCst);
                    *st = hanstat_media::audio::SleepTimerState::default();
                } else {
                    sleep_gain_bits.store(st.fade_gain(now).to_bits(), Ordering::Relaxed);
                }
            }

            if let Some((jp_para, jp_off)) = jump_req.lock().ok().and_then(|mut g| g.take())
                && let Some(target) = track
                    .cues
                    .iter()
                    .position(|c| {
                        c.para_idx == jp_para
                            && jp_off
                                .is_none_or(|off| c.range.contains(&off) || c.range.start >= off)
                    })
                    .or_else(|| track.cues.iter().position(|c| c.para_idx >= jp_para))
            {
                cur_cue = target;
                let target_out = src_to_out(track.cues[cur_cue].start_sample);
                pos.store(target_out, Ordering::SeqCst);
                finished.store(target_out >= ready_len, Ordering::SeqCst);
                set_active(cur_cue);
                continue;
            }

            if restart_req.swap(false, Ordering::SeqCst) {
                let target_out = src_to_out(track.cues[cur_cue].start_sample);
                pos.store(target_out, Ordering::SeqCst);
                finished.store(target_out >= ready_len, Ordering::SeqCst);
                continue;
            }

            let delta = skip_req.swap(0, Ordering::SeqCst);
            if delta != 0 {
                let target = if delta < 0 {
                    cur_cue.saturating_sub((-delta) as usize)
                } else {
                    cur_cue.saturating_add(delta as usize)
                };
                if target >= track.cues.len() {
                    return Ok(true);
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
            let live_speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.5);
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
                                lang,
                                completed_sentences,
                            );
                            last_reported_cue = Some(done_ci);
                        }
                    }
                }
                cur_cue = matched;
                set_active(cur_cue);
            }
            if voice.0 != cur_cue {
                voice = voice_of(cur_cue);
            }
            set_voice_at(
                active_sentence,
                hanstat_media::audio::voice_fraction(cur_src, &voice.1),
            );

            std::thread::sleep(Duration::from_millis(20));
        }

        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }

        if finished.load(Ordering::Relaxed) && !stream_lost.load(Ordering::Relaxed) {
            if last_reported_cue != Some(cur_cue) {
                push_completed_native_cue(
                    &track.cues[cur_cue],
                    track.rate,
                    applied_speed,
                    paragraphs,
                    lang,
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
            return Ok(true);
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

    Ok(false)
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
        return Some(hanstat_media::audio::native_source_label(epub, true));
    }
    if find_duchinese_audio_files(book_id, chapter_idx, native).is_some() {
        let epub = native.and_then(|c| c.epub.as_deref());
        return Some(hanstat_media::audio::native_source_label(epub, false));
    }
    None
}

#[allow(dead_code)]
fn has_native_audio(book_id: &str, chapter_idx: usize, native: Option<&NativeAudioCtx>) -> bool {
    native_audio_label(book_id, chapter_idx, native).is_some()
}

use hanstat_media::audio::quiet_cut_before;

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
    use std::collections::HashMap;

    let pars = hanstat_media::audio::parse_smil_chapter(epub, spine_href)?;
    let sent_chars: Vec<Vec<char>> = flat_sents.iter().map(|(_, _, s)| strip_ws(s)).collect();
    let mut decoded_files: HashMap<String, (Vec<f32>, u32)> = HashMap::new();
    let mut combined_pcm: Vec<f32> = Vec::new();
    let mut track_rate: u32 = 0;
    let mut cues: Vec<NativeCue> = Vec::new();
    let mut sent_cursor = 0usize;
    let mut last_para = start_para;

    for par in pars {
        let (pcm, rate) = match decoded_files.entry(par.audio_rel) {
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

        let start_s = (par.begin_secs * f64::from(*rate)).round() as usize;
        let end_s = par
            .end_secs
            .map_or(pcm.len(), |e| (e * f64::from(*rate)).round() as usize)
            .min(pcm.len());
        if start_s >= end_s {
            continue;
        }

        // Match this SMIL `<par>`'s element text onto `flat_sents` for live highlight.
        let spoken = strip_ws(&par.elem_text);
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
    let refs: Vec<&str> = flat_sents.iter().map(|(_, _, s)| s.as_str()).collect();
    let audio_dur_ms = ((pcm.len() as f64 * 1000.0) / f64::from(rate)).round() as u64;
    let aligned =
        hanstat_media::audio::align_duchinese_crd(crd, traditional, &refs, Some(audio_dur_ms))?;

    let total_samples = pcm.len();
    let mut starts = Vec::with_capacity(aligned.len());
    for (i, item) in aligned.iter().enumerate() {
        let raw_start = (item.start_secs * f64::from(rate)).round() as usize;
        let s = if i == 0 && item.start_secs <= 0.1 {
            0
        } else {
            quiet_cut_before(pcm, raw_start, rate)
        };
        let prev = starts.last().copied().unwrap_or(0);
        starts.push(s.max(prev).min(total_samples));
    }
    let mut cues = Vec::with_capacity(aligned.len());
    for (i, item) in aligned.iter().enumerate() {
        let (p_idx, ref range, _) = flat_sents[item.sentence_idx];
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
    (!cues.is_empty()).then_some(cues)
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
    pub lang: Lang,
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
    let match_in = |only_para: Option<usize>| -> Option<(usize, usize)> {
        let spans: Vec<hanstat_media::audio::TimedSentenceSpan<'_>> = cues
            .iter()
            .filter(|c| only_para.is_none_or(|p| c.para_idx == p) && !c.range.is_empty())
            .filter_map(|c| {
                let slice = paragraphs.get(c.para_idx)?.get(c.range.clone())?;
                Some(hanstat_media::audio::TimedSentenceSpan {
                    start: c.start_sample as u64,
                    end: c.end_sample as u64,
                    text: slice,
                })
            })
            .collect();
        hanstat_media::audio::match_sentence_in_native_clips(&spans, sentence)
            .map(|(s, e)| (s as usize, e as usize))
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
        for (range, text) in split_spoken_sentences(p, ctx.lang) {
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
    let want_slot = match ctx.lang {
        Lang::Ko => VoiceLangSlot::Korean,
        Lang::Ja => VoiceLangSlot::Japanese,
        Lang::En => VoiceLangSlot::English,
        Lang::De => VoiceLangSlot::German,
        Lang::Fr => VoiceLangSlot::French,
        Lang::Es => VoiceLangSlot::Spanish,
        Lang::Id => VoiceLangSlot::Indonesian,
        Lang::Zh if ctx.traditional => VoiceLangSlot::Traditional,
        Lang::Zh => VoiceLangSlot::Simplified,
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

    let synth_system_fallback = || -> Result<Option<CardAudioClip>, String> {
        let h = hanstat_reading_core::xxh64::xxh64(
            format!("sys|{}|{clean}", tts_cfg.system_voice).as_bytes(),
            0,
        );
        let file = cache_dir.join(format!("sys_{h:016x}.opus"));
        if let Ok(bytes) = std::fs::read(&file)
            && !bytes.is_empty()
        {
            return Ok(Some(CardAudioClip {
                media_name: format!("hanstat_sys_{h:016x}.opus"),
                bytes,
            }));
        }
        let Ok((pcm, rate)) = hanstat::tts_core::system::synth_pcm(
            clean,
            (!tts_cfg.system_voice.is_empty()).then_some(tts_cfg.system_voice.as_str()),
            want_slot.lang(),
            want_slot == VoiceLangSlot::Traditional,
        ) else {
            return Ok(None);
        };
        let encoded = encode_card_clip_opus(&pcm, rate)?;
        let _ = std::fs::create_dir_all(&cache_dir);
        let _ = std::fs::write(&file, &encoded);
        Ok(Some(CardAudioClip {
            media_name: format!("hanstat_sys_{h:016x}.opus"),
            bytes: encoded,
        }))
    };

    match tts_cfg.source {
        TtsSource::System => synth_system_fallback(),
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
                let legacy_h = legacy_azure_clip_hash(voice, rate, clean);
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
                return synth_system_fallback();
            };
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(20)))
                .http_status_as_error(false)
                .build()
                .into();
            let fetched = fetch_or_cache_mp3(
                &agent,
                &cache_dir,
                &tts_cfg.region,
                &key,
                voice,
                rate,
                clean,
            );
            let bytes = match fetched {
                Ok(bytes) => bytes,
                // The computer's voice stands in while Azure cannot be used.
                Err(e) => return synth_system_fallback()?.ok_or(e).map(Some),
            };
            Ok(Some(CardAudioClip {
                media_name: format!("hanstat_{h:016x}.mp3"),
                bytes,
            }))
        }
        TtsSource::Local => {
            let ls = tts_cfg.local_settings(want_slot.lang());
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

/// Synthesize (or load from the word-audio cache) and decode a single dictionary
/// popup word using the active language slot's selected Read Aloud voice.
pub fn synthesize_popup_word_audio(
    tts_config: &TtsConfig,
    lang: Lang,
    traditional: bool,
    text: &str,
) -> Result<(Vec<f32>, u32), String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Nothing to pronounce.".to_owned());
    }
    let want_slot = match lang {
        Lang::Ko => VoiceLangSlot::Korean,
        Lang::Ja => VoiceLangSlot::Japanese,
        Lang::En => VoiceLangSlot::English,
        Lang::De => VoiceLangSlot::German,
        Lang::Fr => VoiceLangSlot::French,
        Lang::Es => VoiceLangSlot::Spanish,
        Lang::Id => VoiceLangSlot::Indonesian,
        Lang::Zh if traditional => VoiceLangSlot::Traditional,
        Lang::Zh => VoiceLangSlot::Simplified,
    };
    let slot_cfg = if tts_config.active_slot == want_slot {
        tts_config.clone()
    } else {
        TtsConfig::load_for_slot(want_slot)
    };
    if slot_cfg.source == TtsSource::Local {
        if !want_slot.supports_local() {
            return Err(format!(
                "Local voice does not support {}. Choose Azure or System voice in Read aloud settings.",
                want_slot.label()
            ));
        }
        if !hanstat::tts_core::local::downloaded() {
            return Err(
                "Local voice model is not downloaded yet. Download it or pick another voice in Read aloud settings."
                    .to_owned(),
            );
        }
    }
    let ctx = CardAudioContext {
        book_id: String::new(),
        chapter_idx: 0,
        para_idx: 0,
        sentence_byte_range: None,
        chapter_paragraphs: Vec::new(),
        traditional,
        lang,
        native: None,
        tts_config: slot_cfg,
    };
    let Some(clip) = resolve_card_tts_audio(&ctx, clean, false)? else {
        return Err(format!(
            "No Read aloud voice is available for {}.",
            want_slot.label()
        ));
    };
    let start = &clip.bytes[..clip.bytes.len().min(256)];
    if start.windows(8).any(|w| w == b"OpusHead") {
        return hanstat::tts_core::opus::decode(clip.bytes);
    }
    let ext = clip.media_name.rsplit('.').next().unwrap_or("mp3");
    decode_audio_mono(clip.bytes, ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_sentences_skip_english_and_keep_closing_quotes() {
        let zh = split_spoken_sentences(
            "爸爸笑了，说：“一块钱。”\nWhen I was small, my dad opened a restaurant.",
            Lang::from_korean(false),
        );
        assert_eq!(zh.len(), 1);
        assert_eq!(zh[0].1, "爸爸笑了，说：“一块钱。”");

        let en_only = split_spoken_sentences(
            "Click to reveal translation. Hello world!",
            Lang::from_korean(false),
        );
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
            for (r, s) in split_spoken_sentences(p, Lang::from_korean(false)) {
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

    #[test]
    fn tts_config_reads_legacy_flat_voices_rate_and_duchinese_pref() {
        let legacy: Value = serde_json::json!({
            "region": "westus2",
            "voice": "zh-CN-YunxiNeural",
            "voice_trad": "zh-TW-YunJheNeural",
            "voice_ko": "ko-KR-InJoonNeural",
            "rate": 15,
            "prefer_duchinese_audio": false
        });
        let cfg = TtsConfig::load_for_slot_from_value(Some(&legacy), VoiceLangSlot::Korean);
        assert_eq!(cfg.region, "westus2");
        assert_eq!(cfg.voice_zh, "zh-CN-YunxiNeural");
        assert_eq!(cfg.voice_trad, "zh-TW-YunJheNeural");
        assert_eq!(cfg.voice_ko, "ko-KR-InJoonNeural");
        assert_eq!(cfg.azure_rate, 15);
        assert!(!cfg.prefer_duchinese_audio);

        // Per-language sub-objects still take precedence over legacy flat keys.
        let nested: Value = serde_json::json!({
            "region": "eastasia",
            "voice_ko": "ko-KR-InJoonNeural",
            "rate": 15,
            "prefer_duchinese_audio": false,
            "korean": {
                "voice": "ko-KR-YuJinNeural",
                "rate": -10,
                "prefer_duchinese_audio": true
            }
        });
        let cfg_ko = TtsConfig::load_for_slot_from_value(Some(&nested), VoiceLangSlot::Korean);
        assert_eq!(cfg_ko.voice_ko, "ko-KR-YuJinNeural");
        assert_eq!(cfg_ko.azure_rate, -10);
        assert!(cfg_ko.prefer_duchinese_audio);
    }

    #[test]
    fn resolve_audiobook_output_paths_preserves_dots_in_title() {
        use hanstat_media::audio::AudiobookFormat;
        let (a, s, v) = resolve_audiobook_output_paths(
            std::path::Path::new("Dr. Jekyll"),
            AudiobookFormat::Mp3,
            true,
            false,
        );
        assert_eq!(a, PathBuf::from("Dr. Jekyll.mp3"));
        assert_eq!(s, Some(PathBuf::from("Dr. Jekyll.srt")));
        assert_eq!(v, None);

        let (a2, s2, v2) = resolve_audiobook_output_paths(
            std::path::Path::new("Story.opus"),
            AudiobookFormat::Opus,
            true,
            true,
        );
        assert_eq!(a2, PathBuf::from("Story.opus"));
        assert_eq!(s2, Some(PathBuf::from("Story.srt")));
        assert_eq!(v2, Some(PathBuf::from("Story.vtt")));
    }

    #[test]
    fn stitched_local_opus_audiobook_decodes_cleanly_with_libopus() {
        use hanstat_media::audio::{
            AudiobookExportOptions, AudiobookFormat, LocalSettings, Speech, export_audiobook,
            save_speech_profile, sentence_text, sentences_from_chapter,
        };
        let dir = tempfile::tempdir().unwrap();
        let txt_path = dir.path().join("book.txt");
        std::fs::write(&txt_path, "第一章\n\n第一句话。\n\n第二章\n\n第二句话。\n").unwrap();
        let epub = hanstat_reading_core::epub::Epub::open(
            &txt_path,
            hanstat_reading_core::extract::EncodingChoice::Auto,
            hanstat_reading_core::extract::LanguageChoice::Chinese,
        )
        .unwrap();
        let audio_dir = dir.path().join("cache");
        std::fs::create_dir_all(&audio_dir).unwrap();
        let speech = Speech::local(LocalSettings::default());
        save_speech_profile(&audio_dir, &speech, true, true).unwrap();

        // Synthesize two real 0.25s 24 kHz sine clips using libopus!
        let n = 6000usize;
        let pcm: Vec<i16> = (0..n)
            .map(|i| {
                ((i as f32 / 24_000.0 * 440.0 * std::f32::consts::TAU).sin() * 10_000.0) as i16
            })
            .collect();
        let ogg_clip = hanstat::tts_core::opus::encode(&pcm).unwrap();
        let mut sheets = hanstat_reading_core::tree::SheetCache::default();
        for href in &epub.spine {
            let ch = hanstat_reading_core::tree::build(&epub, href, &mut sheets);
            for r in sentences_from_chapter(&ch) {
                let t = sentence_text(&ch.chars, &r);
                std::fs::write(audio_dir.join(speech.clip_filename(&t)), &ogg_clip).unwrap();
            }
        }

        let out_opus = dir.path().join("out.opus");
        let out_srt = dir.path().join("out.srt");
        let opts = AudiobookExportOptions {
            format: Some(AudiobookFormat::Opus),
            ..Default::default()
        };
        let res = export_audiobook(
            &epub,
            "测试有声书",
            false,
            &audio_dir,
            &std::collections::BTreeMap::new(),
            &opts,
            Some(&out_opus),
            Some(&out_srt),
            None,
        )
        .unwrap();
        assert_eq!(res.format, AudiobookFormat::Opus);
        assert!(res.chapters >= 2);
        let bytes = std::fs::read(&out_opus).unwrap();
        let (decoded, rate) = hanstat::tts_core::opus::decode(bytes).unwrap();
        assert_eq!(rate, 24_000);
        assert!(
            decoded.len() >= n * 2,
            "expected >= {} decoded samples, got {}",
            n * 2,
            decoded.len()
        );
    }
}

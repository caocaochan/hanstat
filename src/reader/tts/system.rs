//! Native OS offline Text-to-Speech (TTS):
//! - Windows: WinRT `SpeechSynthesizer` (OneCore / SAPI voices) synthesizing
//!   directly into in-memory WAV streams decoded to mono `f32` PCM.
//! - macOS: `AVSpeechSynthesisVoice` enumeration (`objc2-avf-audio`) + WAV synthesis.
//! - Linux: `espeak-ng` CLI fallback when installed on `PATH`.

use hanstat_reading_core::lang::Lang;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemVoice {
    pub id: String,
    pub name: String,
    pub language: String,
    pub gender: String,
}

impl SystemVoice {
    pub fn label(&self) -> String {
        let mut out = self.name.clone();
        if !self.gender.is_empty() {
            out.push_str(" · ");
            out.push_str(&self.gender);
        }
        if !self.language.is_empty() {
            out.push_str(" · ");
            out.push_str(&self.language);
        }
        out
    }
}

/// Whether `bcp47` matches `(lang, traditional)`.
pub fn language_matches(bcp47: &str, lang: Lang, traditional: bool) -> bool {
    let lower = bcp47.trim().to_ascii_lowercase().replace('_', "-");
    match lang {
        Lang::Zh if traditional => {
            lower.starts_with("zh-tw")
                || lower.starts_with("zh-hk")
                || lower.starts_with("zh-hant")
                || lower.starts_with("zh-mo")
                || lower == "zh"
        }
        Lang::Zh => {
            lower.starts_with("zh-cn")
                || lower.starts_with("zh-sg")
                || lower.starts_with("zh-hans")
                || lower == "zh"
        }
        Lang::Ko => lower.starts_with("ko"),
        Lang::Ja => lower.starts_with("ja"),
        Lang::En => lower.starts_with("en"),
        Lang::De => lower.starts_with("de"),
        Lang::Fr => lower.starts_with("fr"),
        Lang::Es => lower.starts_with("es"),
        Lang::Id => lower.starts_with("id") || lower == "in" || lower.starts_with("in-"),
    }
}

/// Filter installed OS voices for `(lang, traditional)`, falling back to any Chinese
/// voice when the requested Chinese script has none installed.
pub fn voices_for_lang(lang: Lang, traditional: bool) -> Vec<SystemVoice> {
    let all = list_voices();
    let mut matched: Vec<SystemVoice> = all
        .iter()
        .filter(|v| language_matches(&v.language, lang, traditional))
        .cloned()
        .collect();
    if matched.is_empty() && lang == Lang::Zh {
        matched = all
            .into_iter()
            .filter(|v| v.language.to_ascii_lowercase().starts_with("zh"))
            .collect();
    }
    matched
}

/// Decode a standard RIFF WAVE file (PCM 8/16/24/32-bit or IEEE float 32-bit,
/// mono or multi-channel) into mono `f32` samples and sample rate.
pub fn decode_wav_mono(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("System TTS output is not a valid WAV stream".to_owned());
    }
    let mut pos = 12usize;
    let mut audio_format: u16 = 0;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(size).min(bytes.len());
        let payload = &bytes[payload_start..payload_end];
        if id == b"fmt " && payload.len() >= 16 {
            audio_format = u16::from_le_bytes(payload[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(payload[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(payload[4..8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes(payload[14..16].try_into().unwrap());
            // WAVE_FORMAT_EXTENSIBLE (0xFFFE): check SubFormat GUID first two bytes.
            if audio_format == 0xFFFE && payload.len() >= 40 {
                audio_format = u16::from_le_bytes(payload[24..26].try_into().unwrap());
            }
        } else if id == b"data" {
            data_slice = Some(payload);
            break;
        }
        // Chunks are word-aligned (padded to even size).
        pos = payload_start.saturating_add(size + (size & 1));
    }

    let data = data_slice.ok_or_else(|| "WAV stream missing data chunk".to_owned())?;
    let ch = channels.max(1) as usize;
    if sample_rate == 0 {
        return Err("WAV stream missing valid fmt header".to_owned());
    }

    let bytes_per_sample = (bits_per_sample / 8) as usize;
    if bytes_per_sample == 0 {
        return Err(format!("Unsupported WAV bit depth: {bits_per_sample}"));
    }
    let frame_bytes = bytes_per_sample * ch;
    let mut out = Vec::with_capacity(data.len() / frame_bytes.max(1));

    for frame in data.chunks_exact(frame_bytes) {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let s = &frame[c * bytes_per_sample..(c + 1) * bytes_per_sample];
            let v = match (audio_format, bits_per_sample) {
                (1, 8) => (s[0] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
                (1, 24) => {
                    let sign = if s[2] & 0x80 != 0 { 0xFF } else { 0x00 };
                    let raw = i32::from_le_bytes([s[0], s[1], s[2], sign]);
                    raw as f32 / 8_388_608.0
                }
                (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                _ => {
                    return Err(format!(
                        "Unsupported WAV format {audio_format} / {bits_per_sample}-bit"
                    ));
                }
            };
            acc += v;
        }
        out.push((acc / ch as f32).clamp(-1.0, 1.0));
    }
    Ok((out, sample_rate))
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceGender, VoiceInformation};
    use windows::Storage::Streams::DataReader;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::HSTRING;

    fn ensure_com() {
        // Ignore RPC_E_CHANGED_MODE if the calling thread already initialized STA.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    fn voice_to_info(v: &VoiceInformation) -> Option<SystemVoice> {
        let id = v.Id().ok()?.to_string_lossy();
        let name = v.DisplayName().ok()?.to_string_lossy();
        let language = v.Language().ok()?.to_string_lossy();
        let gender = match v.Gender().ok() {
            Some(VoiceGender::Female) => "Female".to_owned(),
            Some(VoiceGender::Male) => "Male".to_owned(),
            _ => String::new(),
        };
        Some(SystemVoice {
            id,
            name,
            language,
            gender,
        })
    }

    pub fn list_voices() -> Vec<SystemVoice> {
        ensure_com();
        let Ok(all) = SpeechSynthesizer::AllVoices() else {
            return Vec::new();
        };
        let count = all.Size().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(v) = all.GetAt(i)
                && let Some(info) = voice_to_info(&v)
            {
                out.push(info);
            }
        }
        out
    }

    pub fn synth_wav(
        text: &str,
        voice_id: Option<&str>,
        lang: Lang,
        traditional: bool,
    ) -> Result<Vec<u8>, String> {
        ensure_com();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Empty text for system TTS".to_owned());
        }
        let synth = SpeechSynthesizer::new()
            .map_err(|e| format!("Windows SpeechSynthesizer unavailable: {e}"))?;

        if let Ok(all) = SpeechSynthesizer::AllVoices() {
            let count = all.Size().unwrap_or(0);
            let mut exact: Option<VoiceInformation> = None;
            let mut lang_match: Option<VoiceInformation> = None;
            let mut zh_fallback: Option<VoiceInformation> = None;
            for i in 0..count {
                let Ok(v) = all.GetAt(i) else { continue };
                let id = v.Id().map(|s| s.to_string_lossy()).unwrap_or_default();
                let vlang = v
                    .Language()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                if let Some(req) = voice_id
                    && !req.is_empty()
                    && (id == req || v.DisplayName().is_ok_and(|n| n.to_string_lossy() == req))
                {
                    exact = Some(v);
                    break;
                }
                if lang_match.is_none() && language_matches(&vlang, lang, traditional) {
                    lang_match = Some(v);
                } else if zh_fallback.is_none()
                    && lang == Lang::Zh
                    && vlang.to_ascii_lowercase().starts_with("zh")
                {
                    zh_fallback = Some(v);
                }
            }
            if let Some(chosen) = exact.or(lang_match).or(zh_fallback) {
                let _ = synth.SetVoice(&chosen);
            }
        }

        let stream = synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(trimmed))
            .map_err(|e| format!("Windows TTS synthesis failed: {e}"))?
            .join()
            .map_err(|e| format!("Windows TTS synthesis error: {e}"))?;

        let size = stream
            .Size()
            .map_err(|e| format!("Windows TTS stream size: {e}"))?;
        if size == 0 || size > 64 * 1024 * 1024 {
            return Err("Windows TTS returned empty audio".to_owned());
        }
        let reader = DataReader::CreateDataReader(&stream)
            .map_err(|e| format!("Windows TTS DataReader: {e}"))?;
        let loaded = reader
            .LoadAsync(size as u32)
            .map_err(|e| format!("Windows TTS LoadAsync: {e}"))?
            .join()
            .map_err(|e| format!("Windows TTS LoadAsync error: {e}"))?;
        let mut buf = vec![0u8; loaded as usize];
        reader
            .ReadBytes(&mut buf)
            .map_err(|e| format!("Windows TTS ReadBytes: {e}"))?;
        Ok(buf)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2_avf_audio::AVSpeechSynthesisVoice;

    pub fn list_voices() -> Vec<SystemVoice> {
        let voices = unsafe { AVSpeechSynthesisVoice::speechVoices() };
        let mut out = Vec::with_capacity(voices.len());
        for v in voices.iter() {
            let id = unsafe { v.identifier() }.to_string();
            let name = unsafe { v.name() }.to_string();
            let language = unsafe { v.language() }.to_string();
            out.push(SystemVoice {
                id,
                name,
                language,
                gender: String::new(),
            });
        }
        out
    }

    pub fn synth_wav(
        text: &str,
        voice_id: Option<&str>,
        lang: Lang,
        traditional: bool,
    ) -> Result<Vec<u8>, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Empty text for system TTS".to_owned());
        }
        let all = list_voices();
        let chosen_name = voice_id
            .filter(|id| !id.is_empty())
            .and_then(|req| {
                all.iter()
                    .find(|v| v.id == req || v.name == req)
                    .map(|v| v.name.clone())
            })
            .or_else(|| {
                all.iter()
                    .find(|v| language_matches(&v.language, lang, traditional))
                    .map(|v| v.name.clone())
            });
        let tmp = tempfile::Builder::new()
            .suffix(".wav")
            .tempfile()
            .map_err(|e| format!("macOS TTS temp file: {e}"))?;
        let mut cmd = std::process::Command::new("/usr/bin/say");
        if let Some(name) = chosen_name {
            cmd.arg("-v").arg(name);
        }
        cmd.arg("--file-format=WAVE")
            .arg("--data-format=LEI16@22050")
            .arg("-o")
            .arg(tmp.path())
            .arg(trimmed);
        let status = cmd
            .status()
            .map_err(|e| format!("macOS say unavailable: {e}"))?;
        if !status.success() {
            return Err(format!("macOS say exited with {status}"));
        }
        std::fs::read(tmp.path()).map_err(|e| format!("macOS TTS read wav: {e}"))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    pub fn list_voices() -> Vec<SystemVoice> {
        let Ok(out) = std::process::Command::new("espeak-ng")
            .arg("--voices")
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut voices = Vec::new();
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4 {
                let language = cols[1].to_owned();
                let gender = match cols[2].chars().next() {
                    Some('F') => "Female".to_owned(),
                    Some('M') => "Male".to_owned(),
                    _ => String::new(),
                };
                let name = cols[3].to_owned();
                voices.push(SystemVoice {
                    id: name.clone(),
                    name,
                    language,
                    gender,
                });
            }
        }
        voices
    }

    pub fn synth_wav(
        text: &str,
        voice_id: Option<&str>,
        lang: Lang,
        traditional: bool,
    ) -> Result<Vec<u8>, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Empty text for system TTS".to_owned());
        }
        let voice_arg = voice_id.filter(|v| !v.is_empty()).unwrap_or(match lang {
            Lang::Zh if traditional => "cmn-latn-pinyin",
            Lang::Zh => "cmn",
            Lang::Ko => "ko",
            Lang::Ja => "ja",
            Lang::En => "en",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::Id => "id",
        });
        let out = std::process::Command::new("espeak-ng")
            .arg("-v")
            .arg(voice_arg)
            .arg("--stdout")
            .arg(trimmed)
            .output()
            .map_err(|_| {
                "No Linux offline TTS found. Install `espeak-ng` to use System TTS.".to_owned()
            })?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err("espeak-ng failed to synthesize audio".to_owned());
        }
        Ok(out.stdout)
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;

    pub fn list_voices() -> Vec<SystemVoice> {
        Vec::new()
    }

    pub fn synth_wav(
        _text: &str,
        _voice_id: Option<&str>,
        _lang: Lang,
        _traditional: bool,
    ) -> Result<Vec<u8>, String> {
        Err("System TTS is not supported on this platform".to_owned())
    }
}

pub fn list_voices() -> Vec<SystemVoice> {
    platform::list_voices()
}

pub fn synth_wav(
    text: &str,
    voice_id: Option<&str>,
    lang: Lang,
    traditional: bool,
) -> Result<Vec<u8>, String> {
    platform::synth_wav(text, voice_id, lang, traditional)
}

pub fn synth_pcm(
    text: &str,
    voice_id: Option<&str>,
    lang: Lang,
    traditional: bool,
) -> Result<(Vec<f32>, u32), String> {
    let wav = synth_wav(text, voice_id, lang, traditional)?;
    decode_wav_mono(&wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_wav_mono_parses_16bit_pcm() {
        // Minimal 16-bit mono 16kHz WAV with 4 samples.
        let samples: [i16; 4] = [0, 16384, -16384, 32767];
        let data_len = (samples.len() * 2) as u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let (pcm, rate) = decode_wav_mono(&wav).unwrap();
        assert_eq!(rate, 16000);
        assert_eq!(pcm.len(), 4);
        assert!((pcm[1] - 0.5).abs() < 1e-4);
        assert!((pcm[2] + 0.5).abs() < 1e-4);
    }

    #[cfg(windows)]
    #[test]
    fn windows_system_tts_lists_voices_and_synthesizes_pcm() {
        let voices = list_voices();
        assert!(
            !voices.is_empty(),
            "Windows should expose at least one OneCore/SAPI voice"
        );
        let (pcm, rate) = synth_pcm("Hello world.", None, Lang::En, false)
            .expect("Windows WinRT SpeechSynthesizer should produce PCM");
        assert!(rate >= 8000, "unexpected rate {rate}");
        assert!(pcm.len() > 200, "unexpectedly short PCM: {}", pcm.len());
    }
}

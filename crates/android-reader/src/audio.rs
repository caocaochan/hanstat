//! Thin UniFFI bindings over `hanstat_media::audio` for Android Media3
//! playback, `.hbook` import/export, Azure TTS helpers, native SMIL/DuChinese
//! narration, MP3 clip slicing, and chaptered MP3 audiobook + subtitle export.

use crate::covers::BookCovers;
use crate::{ReaderBook, ReaderError};
use hanstat_media::audio as core_audio;
use hanstat_media::audio::{
    Speech, is_clip_filename, load_profiles, resolve_active_profile, save_speech_profile,
    sentence_text, sentences_from_chapter,
};
use hanstat_media::catalogues::duchinese::Crd;
use hanstat_reading_core::tree::{self, SheetCache};
use hanstat_reading_core::xxh64::xxh64;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn open_err(detail: String) -> ReaderError {
    ReaderError::Open { detail }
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

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudiobookExportResult {
    pub chapters: u32,
    pub cues: u32,
    pub duration_ms: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudiobookVoiceInfo {
    pub profile_id: Option<String>,
    pub label: String,
    pub format: String,
    pub chapters_with_audio: u32,
    pub complete_chapters: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudiobookChapterAudioInfo {
    pub spine: u32,
    pub total_sentences: u32,
    pub has_native: bool,
    pub native_label: Option<String>,
    pub best_cached_sentences: u32,
    pub ready: bool,
    pub partial: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AudiobookScanInfo {
    pub voices: Vec<AudiobookVoiceInfo>,
    pub chapters: Vec<AudiobookChapterAudioInfo>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AzureVoiceInfo {
    pub short_name: String,
    pub display_name: String,
    pub local_name: String,
    pub gender: String,
    pub locale: String,
    pub locale_name: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct NativeSentenceMatch {
    pub audio_path: String,
    pub begin_ms: u64,
    pub end_ms: u64,
}

impl From<core_audio::AzureVoice> for AzureVoiceInfo {
    fn from(v: core_audio::AzureVoice) -> Self {
        Self {
            short_name: v.short_name,
            display_name: v.display_name,
            local_name: v.local_name,
            gender: v.gender,
            locale: v.locale,
            locale_name: v.locale_name,
        }
    }
}

// ---------------------------------------------------------------------------
// Exported UniFFI API — Azure TTS pure helpers
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn azure_ssml(text: String, voice: String, rate: i32) -> String {
    core_audio::azure_ssml(&text, &voice, rate)
}

#[uniffi::export]
pub fn valid_azure_region(region: String) -> bool {
    core_audio::valid_azure_region(region.trim())
}

#[uniffi::export]
pub fn parse_azure_voices_json(raw_json: String) -> Result<Vec<AzureVoiceInfo>, ReaderError> {
    let all: Vec<core_audio::AzureVoice> =
        serde_json::from_str(&raw_json).map_err(|e| open_err(format!("Azure voice list: {e}")))?;
    Ok(core_audio::available_azure_voices_all_cjk(all)
        .into_iter()
        .map(Into::into)
        .collect())
}

#[uniffi::export]
pub fn default_azure_voices_list() -> Vec<AzureVoiceInfo> {
    core_audio::default_azure_voices()
        .into_iter()
        .map(Into::into)
        .collect()
}

// ---------------------------------------------------------------------------
// Exported UniFFI API — Clip keying, profiles & book scan
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn azure_clip_filename(voice: String, rate: i32, text: String) -> String {
    Speech::azure(voice, rate).clip_filename(&text)
}

#[uniffi::export]
pub fn record_azure_profile(
    audio_dir: String,
    voice: String,
    rate: i32,
    set_preferred: bool,
) -> Result<String, ReaderError> {
    let dir = Path::new(&audio_dir);
    let speech = Speech::azure(voice, rate);
    save_speech_profile(dir, &speech, false, set_preferred).map_err(open_err)?;
    Ok(speech.profile_id())
}

/// How far through the voice (0 to 1) the character at UTF-16 offset `at` of
/// a sentence is reached.
#[uniffi::export]
pub fn spoken_fraction(sentence: String, at: u32) -> f32 {
    let mut utf16 = 0;
    let byte = sentence
        .char_indices()
        .find(|&(_, c)| {
            let here = utf16 >= at as usize;
            utf16 += c.len_utf16();
            here
        })
        .map_or(sentence.len(), |(i, _)| i);
    core_audio::spoken_fraction(&sentence, byte)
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
                        let candidate = dir.join(speech.clip_filename(&text));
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

// ---------------------------------------------------------------------------
// Exported UniFFI API — `.hbook` inspect / import / export
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn inspect_hbook(bundle_path: String) -> Result<HbookInspectInfo, ReaderError> {
    let info = core_audio::inspect_hbook(Path::new(&bundle_path)).map_err(open_err)?;
    Ok(HbookInspectInfo {
        book_id: info.book_id,
        filename: info.filename,
        includes_book: info.includes_book,
        clip_count: info.clip_count,
        profile_labels: info.profile_labels,
    })
}

#[uniffi::export]
pub fn import_hbook(
    bundle_path: String,
    audio_root: String,
    extract_book_dir: String,
    existing_book_path: Option<String>,
) -> Result<HbookImportResult, ReaderError> {
    let res = core_audio::import_hbook(
        Path::new(&bundle_path),
        Path::new(&audio_root),
        Path::new(&extract_book_dir),
        existing_book_path.as_deref().map(Path::new),
    )
    .map_err(open_err)?;
    Ok(HbookImportResult {
        book_id: res.book_id,
        filename: res.filename,
        includes_book: res.includes_book,
        clip_count: res.clip_count,
        profile_count: res.profile_count,
        extracted_book_path: res
            .extracted_book_path
            .map(|p| p.to_string_lossy().into_owned()),
    })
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
    core_audio::export_hbook(
        &book_id,
        &book_filename,
        Path::new(&book_file_path),
        Path::new(&audio_dir),
        &BTreeMap::new(),
        Path::new(&dest_path),
        include_book,
    )
    .map_err(open_err)
}

// ---------------------------------------------------------------------------
// Exported UniFFI API — Native EPUB 3 SMIL & DuChinese chapter narration
// ---------------------------------------------------------------------------

fn decode_mp3_mono_for_snap(path: &Path) -> Option<(Vec<f32>, u32)> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let bytes = fs::read(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?.clone();
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .ok()?;
    let mut rate = params.sample_rate.unwrap_or(24_000);
    let mut out = Vec::new();
    let mut buf: Vec<f32> = Vec::new();
    while let Some(packet) = format.next_packet().ok()? {
        if packet.track_id != id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        rate = audio.spec().rate();
        let channels = audio.spec().channels().count().max(1);
        buf.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut buf);
        if channels == 1 {
            out.extend_from_slice(&buf);
        } else {
            out.extend(
                buf.chunks_exact(channels)
                    .map(|f| f.iter().sum::<f32>() / channels as f32),
            );
        }
    }
    (!out.is_empty() && rate > 0).then_some((out, rate))
}

fn build_duchinese_native_audio(
    cached: &crate::CachedChapter,
    traditional: bool,
    mp3_path: &Path,
    crd_path: Option<&Path>,
    label: &'static str,
) -> Option<NativeChapterAudio> {
    let mp3_str = mp3_path.to_string_lossy().into_owned();
    let audio_dur_ms = fs::read(mp3_path)
        .ok()
        .map(|b| core_audio::mp3_duration_ms(&b))
        .filter(|&d| d > 0);
    let ranges = sentences_from_chapter(&cached.tree);

    if let Some(crd_p) = crd_path
        && !ranges.is_empty()
        && let Ok(raw) = fs::read(crd_p)
        && let Ok(crd) = Crd::parse(&raw)
    {
        let sents: Vec<String> = ranges
            .iter()
            .map(|r| sentence_text(&cached.tree.chars, r))
            .collect();
        let refs: Vec<&str> = sents.iter().map(String::as_str).collect();
        if let Some(aligned) =
            core_audio::align_duchinese_crd(&crd, traditional, &refs, audio_dur_ms)
        {
            // Acoustic quiet-cut cue snapping (shared with Desktop) so DuChinese random-access
            // jumps land cleanly in the inter-sentence pause just before speech onset.
            let decoded_pcm = decode_mp3_mono_for_snap(mp3_path);
            let mut snapped_starts: Vec<u64> = Vec::with_capacity(aligned.len());
            for (i, item) in aligned.iter().enumerate() {
                let snapped = if i == 0 && item.begin_ms <= 100 {
                    0
                } else if let Some((ref pcm, rate)) = decoded_pcm {
                    core_audio::quiet_cut_before_ms(pcm, item.begin_ms, rate)
                } else {
                    item.begin_ms
                };
                let prev = snapped_starts.last().copied().unwrap_or(0);
                snapped_starts.push(snapped.max(prev));
            }
            let clips: Vec<NativeAudioClip> = aligned
                .into_iter()
                .enumerate()
                .map(|(i, item)| {
                    let range = &ranges[item.sentence_idx];
                    let utf16_start = cached.offsets.to_utf16(range.start).unwrap_or(0);
                    let utf16_end = cached.offsets.to_utf16(range.end).unwrap_or(utf16_start);
                    let begin_ms = snapped_starts[i];
                    let end_ms = snapped_starts
                        .get(i + 1)
                        .copied()
                        .or(item.end_ms)
                        .map(|e| e.max(begin_ms));
                    NativeAudioClip {
                        audio_path: mp3_str.clone(),
                        begin_ms,
                        end_ms,
                        utf16_start,
                        utf16_end,
                        text: sents[item.sentence_idx].clone(),
                    }
                })
                .collect();
            if !clips.is_empty() {
                return Some(NativeChapterAudio {
                    label: label.to_owned(),
                    clips,
                });
            }
        }
    }

    // Untimed native `.mp3` fallback (e.g. missing/unreadable `.crd` or mismatched timing).
    let total_utf16 = cached
        .offsets
        .to_utf16(cached.tree.chars.len() as u32)
        .unwrap_or(0);
    Some(NativeChapterAudio {
        label: label.to_owned(),
        clips: vec![NativeAudioClip {
            audio_path: mp3_str,
            begin_ms: 0,
            end_ms: audio_dur_ms,
            utf16_start: 0,
            utf16_end: total_utf16,
            text: String::new(),
        }],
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

    // 1. EPUB 3 SMIL Media Overlay (shared O(N+P) non-aborting parser).
    if let Some(pars) = core_audio::parse_smil_chapter(epub, &page) {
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
                let mut extracted_files: HashMap<String, String> = HashMap::new();

                for par in pars {
                    let spoken: Vec<char> = par
                        .elem_text
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    if spoken.is_empty() {
                        continue;
                    }
                    let Some(rel) = chars[at..]
                        .windows(spoken.len())
                        .position(|win| win.iter().map(|(_, c)| *c).eq(spoken.iter().copied()))
                    else {
                        continue;
                    };
                    let start_idx = at + rel;
                    at = start_idx + spoken.len();
                    let src_start = chars[start_idx].0 as u32;
                    let src_end = (chars[at - 1].0 + 1) as u32;
                    let utf16_start = cached.offsets.to_utf16(src_start).unwrap_or(0);
                    let utf16_end = cached.offsets.to_utf16(src_end).unwrap_or(utf16_start);

                    let local_path = match extracted_files.get(&par.audio_rel) {
                        Some(p) => p.clone(),
                        None => {
                            let Some(bytes) = epub.read(&par.audio_rel) else {
                                continue;
                            };
                            let key = xxh64(par.audio_rel.as_bytes(), 0);
                            let ext = Path::new(&par.audio_rel)
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("mp3");
                            let target = out_dir.join(format!("smil_{key:016x}.{ext}"));
                            if (!target.is_file()
                                || target.metadata().map(|m| m.len()).unwrap_or(0)
                                    != bytes.len() as u64)
                                && fs::write(&target, &bytes).is_err()
                            {
                                continue;
                            }
                            let p = target.to_string_lossy().into_owned();
                            extracted_files.insert(par.audio_rel, p.clone());
                            p
                        }
                    };
                    clips.push(NativeAudioClip {
                        audio_path: local_path,
                        begin_ms: par.begin_ms,
                        end_ms: par.end_ms,
                        utf16_start,
                        utf16_end,
                        text: sentence_text(&cached.tree.chars, &(src_start..src_end)),
                    });
                }
                let label = core_audio::native_source_label(Some(&book.epub), true);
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

    // 2. Native chapter audio (`audio_dir/native/{spine}.{mp3,json}`).
    if let Some(dir_str) = audio_dir {
        let native_dir = Path::new(&dir_str).join("native");
        let mp3 = native_dir.join(format!("{spine}.mp3"));
        let crd = native_dir.join(format!("{spine}.json"));
        if mp3.is_file() {
            let traditional = book.info().traditional;
            let label = core_audio::native_source_label(Some(epub), false);
            return book
                .with_chapter(spine, |_, cached| {
                    build_duchinese_native_audio(
                        cached,
                        traditional,
                        &mp3,
                        crd.is_file().then_some(crd.as_path()),
                        label,
                    )
                })
                .ok()
                .flatten();
        }
    }

    None
}

/// Match an Anki `{sentence-audio}` sentence against native chapter clips
/// (supports exact, containing, and multi-clause merged spans).
#[uniffi::export]
pub fn match_native_sentence_clip(
    clips: Vec<NativeAudioClip>,
    sentence: String,
) -> Option<NativeSentenceMatch> {
    let first_path = clips.first()?.audio_path.clone();
    let spans: Vec<core_audio::TimedSentenceSpan<'_>> = clips
        .iter()
        .filter(|c| c.audio_path == first_path)
        .filter_map(|c| {
            let end = c.end_ms.filter(|&e| e > c.begin_ms)?;
            Some(core_audio::TimedSentenceSpan {
                start: c.begin_ms,
                end,
                text: c.text.as_str(),
            })
        })
        .collect();
    let (begin_ms, end_ms) = core_audio::match_sentence_in_native_clips(&spans, &sentence)?;
    Some(NativeSentenceMatch {
        audio_path: first_path,
        begin_ms,
        end_ms,
    })
}

// ---------------------------------------------------------------------------
// Exported UniFFI API — MP3 clip slicing & chaptered audiobook/subtitle export
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn extract_mp3_clip(
    src_path: String,
    start_ms: u64,
    end_ms: u64,
    dest_path: String,
) -> Result<bool, ReaderError> {
    core_audio::extract_mp3_clip(
        Path::new(&src_path),
        start_ms,
        end_ms,
        Path::new(&dest_path),
    )
    .map_err(open_err)
}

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
    let traditional = book.info().traditional;
    let res = core_audio::export_audiobook_mp3(
        book.epub_ref(),
        &title,
        traditional,
        Path::new(&audio_dir),
        preferred_profile_id.as_deref(),
        &BTreeMap::new(),
        dest_mp3_path.as_deref().map(Path::new),
        dest_srt_path.as_deref().map(Path::new),
        dest_vtt_path.as_deref().map(Path::new),
    )
    .map_err(open_err)?;
    Ok(AudiobookExportResult {
        chapters: res.chapters,
        cues: res.cues,
        duration_ms: res.duration_ms,
        bytes: res.bytes,
    })
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn export_audiobook_chapters(
    book: Arc<ReaderBook>,
    title: String,
    audio_dir: String,
    preferred_profile_id: Option<String>,
    fallback_azure_voice: Option<String>,
    fallback_azure_rate: i32,
    selected_spines: Vec<u32>,
    format: String,
    covers: Arc<BookCovers>,
    book_id: String,
    dest_audio_path: Option<String>,
    dest_srt_path: Option<String>,
    dest_vtt_path: Option<String>,
) -> Result<AudiobookExportResult, ReaderError> {
    let traditional = book.info().traditional;
    let fallback: Vec<Speech> = fallback_azure_voice
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(|v| vec![Speech::azure(v, fallback_azure_rate)])
        .unwrap_or_default();
    let spines_usize: Vec<usize> = selected_spines.into_iter().map(|s| s as usize).collect();
    let parsed_fmt = match format.trim().to_ascii_lowercase().as_str() {
        "mp3" => Some(core_audio::AudiobookFormat::Mp3),
        "opus" => Some(core_audio::AudiobookFormat::Opus),
        _ => None,
    };
    let options = core_audio::AudiobookExportOptions {
        preferred_profile_id: preferred_profile_id.as_deref(),
        fallback_profiles: &fallback,
        selected_spines: (!spines_usize.is_empty()).then_some(spines_usize.as_slice()),
        chapter_groups: None,
        format: parsed_fmt,
        tts_only: false,
        native_only: false,
        cover: covers.chosen(&book_id),
    };
    let res = core_audio::export_audiobook(
        book.epub_ref(),
        &title,
        traditional,
        Path::new(&audio_dir),
        &BTreeMap::new(),
        &options,
        dest_audio_path.as_deref().map(Path::new),
        dest_srt_path.as_deref().map(Path::new),
        dest_vtt_path.as_deref().map(Path::new),
    )
    .map_err(open_err)?;
    Ok(AudiobookExportResult {
        chapters: res.chapters,
        cues: res.cues,
        duration_ms: res.duration_ms,
        bytes: res.bytes,
    })
}

#[uniffi::export]
pub fn scan_audiobook_sources_for_book(
    book: Arc<ReaderBook>,
    audio_dir: String,
    fallback_azure_voice: Option<String>,
    fallback_azure_rate: i32,
) -> AudiobookScanInfo {
    let epub = book.epub_ref();
    let fallback: Vec<Speech> = fallback_azure_voice
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(|v| vec![Speech::azure(v, fallback_azure_rate)])
        .unwrap_or_default();
    let groups: Vec<(String, Vec<usize>)> = epub
        .spine
        .iter()
        .enumerate()
        .map(|(i, _)| (format!("Chapter {}", i + 1), vec![i]))
        .collect();
    let scan = core_audio::scan_audiobook_sources(
        epub,
        Path::new(&audio_dir),
        &fallback,
        &BTreeMap::new(),
        &groups,
    );
    let voices = scan
        .voices
        .into_iter()
        .map(|v| AudiobookVoiceInfo {
            profile_id: v.profile_id,
            label: v.label,
            format: match v.format {
                core_audio::AudiobookFormat::Mp3 => "mp3".to_owned(),
                core_audio::AudiobookFormat::Opus => "opus".to_owned(),
            },
            chapters_with_audio: v.chapters_with_audio as u32,
            complete_chapters: v.complete_chapters as u32,
        })
        .collect();
    let chapters = scan
        .chapters
        .into_iter()
        .enumerate()
        .map(|(idx, ch)| {
            let best_tts = ch.profile_hits.iter().map(|(_, n)| *n).max().unwrap_or(0);
            let ready = ch.has_native || (ch.total_sentences > 0 && best_tts >= ch.total_sentences);
            let partial = !ready && best_tts > 0;
            AudiobookChapterAudioInfo {
                spine: idx as u32,
                total_sentences: ch.total_sentences as u32,
                has_native: ch.has_native,
                native_label: ch.native_label,
                best_cached_sentences: if ch.has_native {
                    ch.total_sentences as u32
                } else {
                    best_tts as u32
                },
                ready,
                partial,
            }
        })
        .collect();
    AudiobookScanInfo { voices, chapters }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextEncoding, TextLanguage};
    use hanstat_media::audio::{AZURE_FORMAT, scan_mp3_frames};
    use hanstat_media::models::sha256_file;
    use hanstat_reading_core::lang::Lang;
    use hanstat_reading_core::tts_split::split_sentences_chars_for_lang;
    use std::fs::File;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    #[test]
    fn sentence_splitting_and_xxh64_keys_match_desktop() {
        let chars: Vec<char> = "江面起雾时，渡口就只剩下那盏灯了。「快上船！」他说。"
            .chars()
            .collect();
        let spans = split_sentences_chars_for_lang(&chars, Lang::Zh);
        let texts: Vec<String> = spans.iter().map(|r| sentence_text(&chars, r)).collect();
        assert_eq!(
            texts,
            vec![
                "江面起雾时，渡口就只剩下那盏灯了。",
                "「快上船！」",
                "他说。"
            ]
        );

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
        let (book_id, _) = sha256_file(&txt_path).unwrap();
        let book = ReaderBook::open(
            txt_path.to_string_lossy().into_owned(),
            TextEncoding::Utf8,
            TextLanguage::Chinese,
        )
        .unwrap();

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

        let info = inspect_hbook(hbook_path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(info.book_id, book_id);
        assert_eq!(info.filename, "story.txt");
        assert!(info.includes_book);
        assert_eq!(info.clip_count as usize, sents.len());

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
        let mut out = Vec::with_capacity(frame_count * 417);
        for _ in 0..frame_count {
            let mut frame = vec![0u8; 417];
            frame[0] = 0xFF;
            frame[1] = 0xFB;
            frame[2] = 0x90;
            frame[3] = 0xC0;
            out.extend_from_slice(&frame);
        }
        out
    }

    #[test]
    fn mp3_clip_extraction_and_audiobook_export_with_subtitles() {
        let dir = std::env::temp_dir().join(format!("yedu-audiobook-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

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

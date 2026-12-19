//! Logical TOC chapters shared by the batch picker and cached narration indicators.
use super::*;
use crate::store::OpenBook;
use hanstat::tts_core::local::LocalSettings;
use hanstat_reading_core::tree::SheetCache;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::ops::Range;
use std::path::Path;

pub struct ChapterChoice {
    pub label: String,
    pub range: Range<usize>,
    pub checked: bool,
}

pub fn choices(open: &OpenBook) -> Vec<ChapterChoice> {
    // A TOC can alias a spine, omit front matter or span several XHTML files.
    let mut starts = BTreeMap::new();
    for item in open.toc.iter().filter(|t| t.spine < open.chapters.len()) {
        starts.entry(item.spine).or_insert(&item.label);
    }
    if let Some(first) = open.chapters.first() {
        starts.entry(0).or_insert(&first.label);
    }
    let mut entries = starts.into_iter().peekable();
    let mut chapters = Vec::new();
    while let Some((start, label)) = entries.next() {
        let end = entries.peek().map_or(open.chapters.len(), |e| e.0);
        let range = start..end;
        chapters.push(ChapterChoice {
            label: label.clone(),
            checked: range.contains(&open.current_chapter),
            range,
        });
    }
    chapters
}

// Background workers must also handle books opened before lazy hydration finishes.
fn sentences(open: &OpenBook, idx: usize, sheets: &mut SheetCache) -> Vec<String> {
    let ch = &open.chapters[idx];
    let hydrated;
    let ch = if !ch.loaded
        && let (Some(epub), Some(href)) = (&open.epub, &ch.spine_href)
    {
        hydrated =
            crate::store::build_epub_chapter_view(epub, ch.spine_idx, href, open.lang, sheets);
        &hydrated
    } else {
        ch
    };
    ch.speakable_paragraphs(open.lang)
        .into_iter()
        .flat_map(|p| split_spoken_sentences(&p, open.lang))
        .map(|(_, text)| text)
        .collect()
}

fn selected_sentences(
    open: &OpenBook,
    selected: Vec<ChapterChoice>,
    cancel: &AtomicBool,
) -> Vec<String> {
    let mut sheets = SheetCache::default();
    let mut queue = Vec::new();
    for idx in selected.into_iter().flat_map(|c| c.range) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        queue.extend(sentences(open, idx, &mut sheets));
    }
    queue
}

pub(super) fn generate(
    open: &OpenBook,
    selected: Vec<ChapterChoice>,
    cfg: &TtsConfig,
    progress: &BatchGenProgress,
    dir: &Path,
) -> Result<(), String> {
    let cancelled = || progress.cancel.load(Ordering::Relaxed);
    let queue = selected_sentences(open, selected, &progress.cancel);
    if cancelled() {
        return Ok(());
    }
    if queue.is_empty() {
        return Err("No speakable text in the selected chapters".into());
    }
    progress.total.store(queue.len(), Ordering::Relaxed);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if cfg.source == TtsSource::Local {
        let downloaded = hanstat::tts_core::local::downloaded();
        let local = cfg.local_settings(open.lang);
        let prefix = local.key_text();
        save_local_speech_profile(dir, &local);
        let batch_size = cfg.local_parallel.clamp(1, 8);
        let mut pending: Vec<(String, std::path::PathBuf)> = Vec::new();
        for text in queue {
            if cancelled() {
                break;
            }
            let path = local_clip_path(dir, &prefix, &text);
            if nonempty(&path) {
                progress.done.fetch_add(1, Ordering::Relaxed);
            } else if let Some(old) =
                legacy_local_clip_path(dir, &prefix, &text).filter(|p| nonempty(p))
            {
                fs::copy(old, path).map_err(|e| e.to_string())?;
                progress.done.fetch_add(1, Ordering::Relaxed);
            } else {
                if !downloaded {
                    return Err("Local Qwen3-TTS models not downloaded".into());
                }
                pending.push((text, path));
            }
        }
        for chunk in pending.chunks(batch_size) {
            if cancelled() {
                break;
            }
            let texts: Vec<String> = chunk.iter().map(|(t, _)| t.clone()).collect();
            let indices: Vec<usize> = (0..texts.len()).collect();
            let clips = hanstat::tts_core::local::make_chunk(&texts, &indices, None, &local)
                .map_err(|e| e.to_string())?;
            if clips.len() != chunk.len() {
                return Err("Local TTS batch returned mismatched clip count".into());
            }
            for ((_, path), pcm) in chunk.iter().zip(clips) {
                if pcm.is_empty() {
                    return Err("Empty local audio".into());
                }
                let encoded = hanstat::tts_core::opus::encode(&pcm)?;
                fs::write(path, encoded).map_err(|e| e.to_string())?;
                progress.done.fetch_add(1, Ordering::Relaxed);
            }
        }
    } else if cfg.source == TtsSource::System {
        return Err(
            "System TTS synthesizes offline on the fly. Choose Azure or Local Qwen3-TTS to pre-generate .hbook audio."
                .into(),
        );
    } else {
        let key = AZURE_SLOT
            .load()
            .ok()
            .flatten()
            .ok_or("No Azure Speech key configured")?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(25)))
            .http_status_as_error(false)
            .build()
            .into();
        let voice = cfg.active_azure_voice();
        save_azure_speech_profile(dir, voice, cfg.azure_rate);
        for text in queue {
            if cancelled() {
                break;
            }
            fetch_or_cache_mp3(&agent, dir, &cfg.region, &key, voice, cfg.azure_rate, &text)?;
            let h = azure_clip_hash(voice, cfg.azure_rate, &text);
            if !nonempty(&dir.join(format!("{h:016x}.mp3"))) {
                return Err("Could not save Azure audio".into());
            }
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn nonempty(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

#[derive(Default)]
struct Clips {
    mp3: HashSet<u64>,
    opus: HashSet<u64>,
}

impl Clips {
    // Enumerate once instead of a filesystem probe for every sentence × voice.
    fn read(dir: &Path) -> Self {
        let mut clips = Self::default();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some((stem, ext)) = name.to_str().and_then(|n| n.rsplit_once('.')) else {
                continue;
            };
            let Ok(key) = u64::from_str_radix(stem, 16) else {
                continue;
            };
            if stem.len() != 16 || !entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
                continue;
            }
            match ext {
                "mp3" => {
                    clips.mp3.insert(key);
                }
                "opus" => {
                    clips.opus.insert(key);
                }
                _ => {}
            }
        }
        clips
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Profile {
    voice: String,
    rate: i32,
    local: Option<LocalSettings>,
}

struct Voice {
    label: String,
    detail: String,
    key: String,
    rate: i32,
    local: bool,
}

impl Voice {
    fn new(profile: Profile, cfg: &TtsConfig) -> Option<Self> {
        if let Some(local) = profile.local {
            let label = if let Some(id) = &local.designed {
                cfg.saved_local_voices
                    .iter()
                    .find(|v| v.id == *id)
                    .map(|v| v.name.clone())
                    .unwrap_or_else(|| format!("Custom {}", id.chars().take(6).collect::<String>()))
            } else {
                LOCAL_SPEAKERS
                    .iter()
                    .find(|s| s.0 == local.speaker)
                    .map(|s| s.1.to_owned())
                    .unwrap_or_else(|| local.speaker.clone())
            };
            Some(Self {
                detail: format!("Qwen3 · {label}"),
                label,
                key: local.key_text(),
                rate: 0,
                local: true,
            })
        } else if !profile.voice.is_empty() {
            let key = profile.voice;
            let name = key.splitn(3, '-').nth(2).unwrap_or(&key);
            let label = name.strip_suffix("Neural").unwrap_or(name).to_owned();
            Some(Self {
                label,
                detail: format!("Azure · {key} ({:+}%)", profile.rate),
                key,
                rate: profile.rate,
                local: false,
            })
        } else {
            None
        }
    }

    fn has(&self, clips: &Clips, text: &str) -> bool {
        if self.local {
            clips.opus.contains(&local_clip_hash(&self.key, text))
                || clips
                    .opus
                    .contains(&legacy_local_clip_hash(&self.key, text))
        } else {
            clips
                .mp3
                .contains(&azure_clip_hash(&self.key, self.rate, text))
                || clips
                    .mp3
                    .contains(&legacy_azure_clip_hash(&self.key, self.rate, text))
        }
    }
}

fn voices(
    dir: &Path,
    cfg: &TtsConfig,
    lang: hanstat_reading_core::lang::Lang,
    clips: &Clips,
) -> Vec<Voice> {
    let files = fs::read_dir(dir.join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .chain(std::iter::once(dir.join("imported-voice.json")));
    let stored = files.filter_map(|p| serde_json::from_slice::<Profile>(&fs::read(p).ok()?).ok());
    // Older desktop caches may have clips but no profile JSON.
    let azure = Profile {
        voice: cfg.active_azure_voice().to_owned(),
        rate: cfg.azure_rate,
        local: None,
    };
    let local = Profile {
        local: Some(cfg.local_settings(lang)),
        ..Default::default()
    };
    let fallback = if cfg.source == TtsSource::Local {
        [local, azure]
    } else {
        [azure, local]
    };
    let mut seen = HashSet::new();
    fallback
        .into_iter()
        .chain(stored)
        .filter_map(|p| Voice::new(p, cfg))
        .filter(|v| {
            if v.local {
                !clips.opus.is_empty()
            } else {
                !clips.mp3.is_empty()
            }
        })
        .filter(|v| seen.insert((v.local, v.key.clone(), v.rate)))
        .collect()
}

pub struct ChapterAudio {
    pub label: String,
    pub detail: String,
}

pub fn scan(open: &OpenBook, cfg: &TtsConfig) -> Vec<Option<ChapterAudio>> {
    scan_in(open, cfg, &book_audio_cache_dir(&open.id))
}

fn scan_in(open: &OpenBook, cfg: &TtsConfig, dir: &Path) -> Vec<Option<ChapterAudio>> {
    let clips = Clips::read(dir);
    let voices = voices(dir, cfg, open.lang, &clips);
    let mut sheets = SheetCache::default();
    let mut result: Vec<_> = (0..open.chapters.len()).map(|_| None).collect();
    let has_native = dir.join("native").is_dir();
    for chapter in choices(open) {
        let mut native = None;
        let mut native_complete = true;
        let mut candidates: Vec<_> = voices.iter().collect();
        let mut spoken = false;
        for i in chapter.range.clone() {
            if native_complete {
                let ch = &open.chapters[i];
                let ctx = NativeAudioCtx {
                    book_path: open.path.clone(),
                    epub: open.epub.clone(),
                    spine_idx: ch.spine_idx,
                    spine_href: ch.spine_href.clone(),
                };
                let possible = has_native
                    || has_smil_overlay(Some(&ctx))
                    || ch
                        .spine_href
                        .as_deref()
                        .and_then(lesson_from_spine)
                        .is_some();
                native = possible
                    .then(|| native_audio_label(&open.id, i, Some(&ctx)))
                    .flatten();
                native_complete = native.is_some();
            }
            // One common line can occur in hundreds of otherwise uncached chapters.
            // Only advertise a voice that has every spoken sentence.
            if !candidates.is_empty() {
                let lines = sentences(open, i, &mut sheets);
                spoken |= !lines.is_empty();
                candidates.retain(|voice| lines.iter().all(|text| voice.has(&clips, text)));
            }
            if !native_complete && candidates.is_empty() {
                break;
            }
        }
        let mut matches: Vec<_> = candidates
            .into_iter()
            .filter(|_| spoken)
            .map(|voice| (voice.label.as_str(), voice.detail.as_str()))
            .collect();
        if let Some(label) = native {
            let pos = if cfg.prefer_duchinese_audio {
                0
            } else {
                matches.len()
            };
            let short = if label == "Book audio" {
                "Native"
            } else {
                label.trim_end_matches(" audio")
            };
            matches.insert(pos, (short, label));
        }
        if let Some(&(name, _)) = matches.first() {
            let mut label = name.to_owned();
            if matches.len() > 1 {
                label.push_str(&format!(" +{}", matches.len() - 1));
            }
            let detail = matches
                .into_iter()
                .map(|(_, detail)| detail)
                .collect::<Vec<_>>()
                .join("\n");
            result[chapter.range.start] = Some(ChapterAudio { label, detail });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::multi_spine_epub;

    #[test]
    fn picker_groups_continuations_and_only_queues_selected_chapters() {
        let dir = tempfile::tempdir().unwrap();
        let mut open = multi_spine_epub(dir.path());
        open.current_chapter = 12;
        // A second anchor into the same file must not generate the text twice.
        let alias = open.toc[2].clone();
        Arc::make_mut(&mut open.toc).push(alias);
        let mut picker = choices(&open);
        assert_eq!(picker.len(), 4);
        assert_eq!(picker[2].range, 9..13);
        assert!(picker[2].checked);
        assert_eq!(picker.iter().filter(|c| c.checked).count(), 1);
        picker[0].checked = true;
        picker.retain(|c| c.checked);
        let queue = selected_sentences(&open, picker, &AtomicBool::new(false));
        assert_eq!(queue.first().unwrap(), "段落内容0。");
        assert!(
            !queue
                .iter()
                .any(|s| s.contains("内容5") || s.contains("第四章"))
        );
        assert_eq!(queue.iter().filter(|s| s.contains("第三章正文")).count(), 1);
        assert!(queue.last().unwrap().contains("与花城联手"));
        assert!(!open.chapters[12].loaded);
        let all = selected_sentences(&open, choices(&open), &AtomicBool::new(false));
        assert!(all.last().unwrap().contains("第四章"));
        assert!(selected_sentences(&open, choices(&open), &AtomicBool::new(true)).is_empty());
    }

    #[test]
    fn selected_batch_migrates_only_requested_clips_and_reports_progress() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let open = multi_spine_epub(root);
        let cfg = TtsConfig {
            source: TtsSource::Local,
            ..Default::default()
        };
        let prefix = cfg
            .local_settings(hanstat_reading_core::lang::Lang::Zh)
            .key_text();
        for line in selected_sentences(&open, choices(&open), &AtomicBool::new(false)) {
            fs::write(
                legacy_local_clip_path(root, &prefix, &line).unwrap(),
                b"clip",
            )
            .unwrap();
        }
        let selected = choices(&open).into_iter().skip(3).collect();
        let progress = BatchGenProgress::default();
        progress.finish(generate(&open, selected, &cfg, &progress, root));
        assert_eq!(progress.snapshot(), (1, 1, true, None));
        assert!(local_clip_path(root, &prefix, "第四章正文直接开始。").is_file());
        assert!(!local_clip_path(root, &prefix, "段落内容0。").exists());
    }

    #[test]
    fn badges_require_complete_audio_in_one_voice_and_match_stored_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let open = multi_spine_epub(root);
        let voice = "zh-CN-YunxiNeural";
        save_azure_speech_profile(root, voice, -5);
        let local = LocalSettings {
            designed: Some("abc123".into()),
            ..Default::default()
        };
        save_local_speech_profile(root, &local);
        let mut cfg = TtsConfig::default();
        cfg.saved_local_voices.push(SavedLocalVoice {
            id: "abc123".into(),
            name: "Narrator".into(),
            description: String::new(),
        });
        let write_mp3 = |key: u64, bytes: &[u8]| {
            fs::write(root.join(format!("{key:016x}.mp3")), bytes).unwrap();
        };
        write_mp3(legacy_azure_clip_hash(voice, -5, "段落内容0。"), b"clip");
        write_mp3(azure_clip_hash(voice, -5, "段落内容5。"), b"");
        let text = "第四章正文直接开始。";
        fs::write(local_clip_path(root, &local.key_text(), text), b"clip").unwrap();
        let badges = scan_in(&open, &cfg, root);
        assert!(badges[0].is_none());
        assert!(badges[5].is_none());
        assert!(badges[9].is_none());
        let full = badges[13].as_ref().unwrap();
        assert_eq!(full.label, "Narrator");

        for i in 1..5 {
            write_mp3(
                azure_clip_hash(voice, -5, &format!("段落内容{i}。")),
                b"clip",
            );
        }
        write_mp3(azure_clip_hash(voice, -5, text), b"clip");
        let badges = scan_in(&open, &cfg, root);
        assert_eq!(badges[0].as_ref().unwrap().label, "Yunxi");
        let both = badges[13].as_ref().unwrap();
        assert!(both.label.ends_with(" +1"));
        assert!(both.detail.contains("Narrator") && both.detail.contains(voice));
    }
}

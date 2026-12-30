//! Logical TOC chapters shared by the batch picker and cached narration indicators.
use super::*;
use crate::store::OpenBook;
use hanstat::tts_core::local::{self, LocalSettings};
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

/// A spoken sentence and the paragraph it is in.
struct Line {
    para: usize,
    text: String,
}

// Background workers must also handle books opened before lazy hydration finishes.
fn sentences(open: &OpenBook, idx: usize, sheets: &mut SheetCache) -> Vec<Line> {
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
        .enumerate()
        .flat_map(|(para, p)| {
            split_spoken_sentences(&p, open.lang)
                .into_iter()
                .map(move |(_, text)| Line { para, text })
        })
        .collect()
}

fn selected_sentences(
    open: &OpenBook,
    selected: Vec<ChapterChoice>,
    cancel: &AtomicBool,
) -> Vec<Line> {
    let mut sheets = SheetCache::default();
    let mut queue: Vec<Line> = Vec::new();
    for idx in selected.into_iter().flat_map(|c| c.range) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // Paragraphs keep counting from one chapter to the next.
        let first = queue.last().map_or(0, |l| l.para + 1);
        queue.extend(sentences(open, idx, &mut sheets).into_iter().map(|l| Line {
            para: first + l.para,
            ..l
        }));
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
        let downloaded = local::downloaded();
        let local = cfg.local_settings(open.lang);
        let prefix = local.key_text();
        save_local_speech_profile(dir, &local);
        // What is still to be made, in runs without a saved sentence between.
        let mut runs: Vec<Vec<Pending>> = vec![Vec::new()];
        for Line { para, text } in queue {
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
                runs.last_mut().unwrap().push(Pending { para, text, path });
                continue;
            }
            if !runs.last().unwrap().is_empty() {
                runs.push(Vec::new());
            }
        }
        if runs[0].is_empty() {
            return Ok(());
        }
        let missed = make_runs(
            &runs,
            local.chunk_chars.clamp(40, 400),
            local::at_once(local.parallel.clamp(1, 8)),
            progress,
            |texts, paras| local::make_chunk(texts, paras, None, &local),
        )?;
        if missed > 0 && !cancelled() {
            let total = progress.total.load(Ordering::Relaxed);
            return Err(format!(
                "The local voice couldn't read {missed} of {total} sentences. The rest are saved."
            ));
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
        for Line { text, .. } in queue {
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

/// A sentence the local voice still has to read, and where its clip goes.
struct Pending {
    para: usize,
    text: String,
    path: PathBuf,
}

/// Have the local voice (`make`) read every run, in chunks of whole
/// paragraphs up to `limit` characters, `workers` of them at once. Returns
/// how many sentences it couldn't read; any other error stops the batch.
fn make_runs(
    runs: &[Vec<Pending>],
    limit: usize,
    workers: usize,
    progress: &BatchGenProgress,
    make: impl Fn(&[String], &[usize]) -> Result<Vec<Vec<i16>>, local::Fail> + Sync,
) -> Result<usize, String> {
    let mut jobs: Vec<&[Pending]> = Vec::new();
    for run in runs {
        let lens: Vec<usize> = run.iter().map(|p| p.text.chars().count()).collect();
        let paras: Vec<usize> = run.iter().map(|p| p.para).collect();
        let chunks = local::chunks(&lens, &paras, 0, |_| limit, usize::MAX);
        jobs.extend(chunks.into_iter().map(|r| &run[r]));
    }
    let next = AtomicUsize::new(0);
    let missed = AtomicUsize::new(0);
    let error = Mutex::new(None);
    let saving = Mutex::new(());
    let stopped = || progress.cancel.load(Ordering::Relaxed) || error.lock().unwrap().is_some();
    let workers = workers.clamp(1, jobs.len().max(1));
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let (jobs, next, missed, error, saving) = (&jobs, &next, &missed, &error, &saving);
            let (stopped, make) = (&stopped, &make);
            scope.spawn(move || {
                while !stopped() {
                    // Someone listening meanwhile gets the last worker's place.
                    if worker > 0 && worker + 1 == workers && local::listening() {
                        if next.load(Ordering::Relaxed) >= jobs.len() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    match make_job(job, progress, saving, stopped, make) {
                        Ok(n) => {
                            missed.fetch_add(n, Ordering::Relaxed);
                        }
                        Err(e) => {
                            error.lock().unwrap().get_or_insert(e);
                        }
                    }
                }
            });
        }
    });
    match error.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(missed.into_inner()),
    }
}

/// Read one chunk and save its clips. A chunk the voice runs on after fails
/// the same way every time, so its sentences are then read one by one, as
/// playback does. Returns how many of them couldn't be read either.
fn make_job(
    job: &[Pending],
    progress: &BatchGenProgress,
    saving: &Mutex<()>,
    stopped: &impl Fn() -> bool,
    make: &impl Fn(&[String], &[usize]) -> Result<Vec<Vec<i16>>, local::Fail>,
) -> Result<usize, String> {
    // Playback, or an earlier chunk with the same words, may have made it.
    if job.iter().all(|p| nonempty(&p.path)) {
        progress.done.fetch_add(job.len(), Ordering::Relaxed);
        return Ok(0);
    }
    let texts: Vec<String> = job.iter().map(|p| p.text.clone()).collect();
    let paras: Vec<usize> = job.iter().map(|p| p.para).collect();
    let clips = match make(&texts, &paras) {
        Ok(clips) => clips,
        Err(local::Fail::RanOn(_)) => Vec::new(),
        Err(local::Fail::Other(e)) => return Err(e),
    };
    if clips.len() != job.len() || clips.iter().any(Vec::is_empty) {
        if job.len() == 1 {
            return Ok(1);
        }
        let mut missed = 0;
        for one in job.chunks(1) {
            if stopped() {
                break;
            }
            missed += make_job(one, progress, saving, stopped, make)?;
        }
        return Ok(missed);
    }
    for (line, pcm) in job.iter().zip(clips) {
        let encoded = hanstat::tts_core::opus::encode(&pcm)?;
        // Two chunks may hold the same sentence, so the same file.
        let _one = saving.lock().unwrap();
        if !nonempty(&line.path) {
            fs::write(&line.path, encoded).map_err(|e| e.to_string())?;
        }
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    Ok(0)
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
                candidates.retain(|voice| lines.iter().all(|l| voice.has(&clips, &l.text)));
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
        assert_eq!(queue[0].text, "段落内容0。");
        // Every chapter begins a new paragraph.
        assert!(queue.windows(2).all(|w| w[0].para < w[1].para));
        assert!(
            !queue
                .iter()
                .any(|l| l.text.contains("内容5") || l.text.contains("第四章"))
        );
        let third = queue.iter().filter(|l| l.text.contains("第三章正文"));
        assert_eq!(third.count(), 1);
        assert!(queue.last().unwrap().text.contains("与花城联手"));
        assert!(!open.chapters[12].loaded);
        let all = selected_sentences(&open, choices(&open), &AtomicBool::new(false));
        assert!(all.last().unwrap().text.contains("第四章"));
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
                legacy_local_clip_path(root, &prefix, &line.text).unwrap(),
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

    fn pending(dir: &Path, lines: &[(usize, &str)]) -> Vec<Pending> {
        lines
            .iter()
            .enumerate()
            .map(|(i, &(para, text))| Pending {
                para,
                text: text.into(),
                path: dir.join(format!("{i}.opus")),
            })
            .collect()
    }

    fn clips(n: usize) -> Vec<Vec<i16>> {
        vec![vec![500; 2400]; n]
    }

    #[test]
    fn a_chunk_that_runs_on_is_read_sentence_by_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let runs = [pending(
            dir.path(),
            &[
                (0, "甲甲。"),
                (0, "乙乙。"),
                (1, "丙丙。"),
                (2, "丁丁丁丁丁丁。"),
            ],
        )];
        let asked = Mutex::new(Vec::new());
        let progress = BatchGenProgress::default();
        let missed = make_runs(&runs, 9, 1, &progress, |texts, paras| {
            asked.lock().unwrap().push((texts.concat(), paras.to_vec()));
            // The first chunk runs on, and so does one of its sentences alone.
            if texts.len() > 1 || texts[0] == "乙乙。" {
                return Err(local::Fail::RanOn(9));
            }
            Ok(clips(texts.len()))
        });
        assert_eq!(missed, Ok(1));
        assert_eq!(progress.done.load(Ordering::Relaxed), 3);
        assert_eq!(
            asked.into_inner().unwrap(),
            [
                ("甲甲。乙乙。丙丙。".to_owned(), vec![0, 0, 1]),
                ("甲甲。".into(), vec![0]),
                ("乙乙。".into(), vec![0]),
                ("丙丙。".into(), vec![1]),
                ("丁丁丁丁丁丁。".into(), vec![2]),
            ]
        );
        let made: Vec<bool> = runs[0].iter().map(|p| nonempty(&p.path)).collect();
        assert_eq!(made, [true, false, true, true]);
    }

    #[test]
    fn chunks_are_read_at_once_and_a_real_error_stops_the_batch() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<(usize, &str)> = (0..12).map(|i| (i, "字字字。")).collect();
        let runs = [pending(dir.path(), &lines)];
        let progress = BatchGenProgress::default();
        // Nobody gets past the barrier unless three chunks are read at once.
        let barrier = std::sync::Barrier::new(3);
        let missed = make_runs(&runs, 4, 3, &progress, |texts, _| {
            barrier.wait();
            Ok(clips(texts.len()))
        });
        assert_eq!(missed, Ok(0));
        assert_eq!(progress.done.load(Ordering::Relaxed), 12);

        let dir = tempfile::tempdir().unwrap();
        let runs = [pending(dir.path(), &lines)];
        let asked = AtomicUsize::new(0);
        let r = make_runs(&runs, 4, 1, &BatchGenProgress::default(), |_, _| {
            asked.fetch_add(1, Ordering::Relaxed);
            Err(local::Fail::Other("The local voice stopped".into()))
        });
        assert_eq!(r, Err("The local voice stopped".into()));
        assert_eq!(asked.into_inner(), 1);
    }

    /// The real voice reads a book's chapter as the app does. Needs the
    /// model (`HANSTAT_MODEL_DIR`), a book (`READER_EPUB`), a chapter
    /// (`READER_SPINE`) and `LOCALAPPDATA` pointed at a scratch folder.
    #[test]
    #[ignore = "needs the model, a graphics card and a book"]
    fn a_real_chapter() {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
        let book = PathBuf::from(env("READER_EPUB"));
        let mut open = crate::store::load_open_book_blocking(&book, Some("tts-test"), None, false)
            .unwrap()
            .0;
        open.current_chapter = env("READER_SPINE").parse().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = TtsConfig {
            source: TtsSource::Local,
            ..Default::default()
        };
        let mut selected = choices(&open);
        selected.retain(|c| c.checked);
        let progress = BatchGenProgress::default();
        let t = std::time::Instant::now();
        let result = generate(&open, selected, &cfg, &progress, dir.path());
        let (done, total, ..) = progress.snapshot();
        println!(
            "{done}/{total} sentences in {:.1} s: {result:?}",
            t.elapsed().as_secs_f64()
        );
        local::unload();
        result.unwrap();
        assert_eq!(done, total);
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

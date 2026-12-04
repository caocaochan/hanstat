//! Native DuChinese chapter audio synced to reader text via `.crd` `syllable_times`.
//!
//! When a DuChinese book has downloaded chapter MP3s and cached `.crd` files,
//! [`DuBook`] locates them per spine index, [`align_chapter`] maps each spoken
//! sentence of [`Chapter::chars`] to its start time in seconds, and
//! [`DecodedChapter`] decodes the chapter MP3 once and partitions its PCM
//! samples cleanly at quiet boundaries between sentences so the existing
//! read-aloud player (highlighting, click-to-jump, WSOLA speed, auto page-turn)
//! plays native audio seamlessly.

use super::audio;
use super::engine::Chapters;
use super::opus;
use crate::duchinese::data::{Crd, timing};
use crate::duchinese::store::{self, Records};
use crate::reader::tree::Chapter;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A sentence in [`Chapter::chars`] paired with its start time in the chapter's
/// native DuChinese recording.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedSentence {
    pub range: Range<u32>,
    pub start_secs: f64,
}

/// Extract the DuChinese lesson id from a spine entry (`OEBPS/l1442.xhtml` → `"1442"`).
pub fn lesson_from_spine(spine_path: &str) -> Option<String> {
    let file = spine_path.rsplit('/').next()?;
    let id = file.strip_prefix('l')?.strip_suffix(".xhtml")?;
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        Some(id.to_owned())
    } else {
        None
    }
}

/// Per-book resolver for downloaded DuChinese chapter audio and `.crd` files.
#[derive(Clone)]
pub struct DuBook {
    cache_root: PathBuf,
    /// Chapter audio restored from a portable book, scoped to that book.
    imported: Option<PathBuf>,
    traditional: bool,
    /// Lesson id per spine index (`None` for non-lesson spine items).
    lessons: Vec<Option<String>>,
    /// Known `(crd_hash, audio_hash)` per lesson from `duchinese.json`.
    hashes: HashMap<String, (String, String)>,
    overlay: Option<Arc<crate::reader::epub::Epub>>,
}

impl DuBook {
    /// Open a resolver for a DuChinese EPUB at `book_path` with `spine`.
    pub fn open(book_path: &Path, spine: &[String], traditional: bool, book_dir: &Path) -> DuBook {
        let cache_root = store::cache_root();
        let lessons: Vec<Option<String>> = spine.iter().map(|s| lesson_from_spine(s)).collect();
        let mut hashes = HashMap::new();
        let records = Records::load();
        if let Some(rec) = records.by_path(book_path) {
            for ch in &rec.chapters {
                hashes.insert(ch.lesson.clone(), (ch.crd.clone(), ch.audio.clone()));
            }
        }
        DuBook {
            cache_root,
            imported: Some(book_dir.join("native")),
            traditional,
            lessons,
            hashes,
            overlay: None,
        }
    }

    pub fn from_overlay(epub: Arc<crate::reader::epub::Epub>) -> Option<DuBook> {
        if epub.overlays.is_empty() || !epub.korean {
            return None;
        }
        Some(Self {
            cache_root: super::cache_root(),
            imported: None,
            traditional: false,
            lessons: Vec::new(),
            hashes: HashMap::new(),
            overlay: Some(epub),
        })
    }

    pub fn label(&self) -> &'static str {
        if self.overlay.is_some() {
            "EPUB narration"
        } else {
            "DuChinese audio"
        }
    }

    #[cfg(test)]
    pub fn for_test(
        cache_root: PathBuf,
        lessons: Vec<Option<String>>,
        hashes: HashMap<String, (String, String)>,
        traditional: bool,
    ) -> DuBook {
        DuBook {
            cache_root,
            imported: None,
            traditional,
            lessons,
            hashes,
            overlay: None,
        }
    }

    /// The `(crd_path, audio_path)` for chapter `spine`, if both files exist on disk.
    pub fn chapter_files(&self, spine: usize) -> Option<(PathBuf, PathBuf)> {
        let lesson = self.lessons.get(spine)?.as_deref()?;
        if let Some(dir) = &self.imported {
            let crd = dir.join(format!("{spine}.json"));
            let audio = dir.join(format!("{spine}.mp3"));
            if crd.is_file() && audio.is_file() {
                return Some((crd, audio));
            }
        }
        let (crd_hash, audio_hash) = self
            .hashes
            .get(lesson)
            .map(|(c, a)| (c.as_str(), a.as_str()))
            .unwrap_or(("", ""));
        let audio = (!audio_hash.is_empty())
            .then(|| store::audio_path(&self.cache_root, lesson, audio_hash))
            .filter(|p| p.is_file())
            .or_else(|| store::find_lesson_file(&self.cache_root.join("audio"), lesson, "mp3"))?;
        let crd = (!crd_hash.is_empty())
            .then(|| store::crd_path(&self.cache_root, lesson, crd_hash))
            .filter(|p| p.is_file())
            .or_else(|| store::find_lesson_file(&self.cache_root.join("crd"), lesson, "json"))?;
        Some((crd, audio))
    }

    /// `(chapters_with_audio, total_chapters)`.
    pub fn coverage(&self) -> (usize, usize) {
        if let Some(epub) = &self.overlay {
            return (
                epub.spine
                    .iter()
                    .filter(|page| epub.overlays.contains_key(*page))
                    .count(),
                epub.spine.len(),
            );
        }
        let have = (0..self.lessons.len())
            .filter(|&i| self.chapter_files(i).is_some())
            .count();
        (have, self.lessons.len())
    }

    pub fn chapter_has_audio(&self, spine: usize) -> bool {
        if let Some(epub) = &self.overlay {
            return epub
                .spine
                .get(spine)
                .is_some_and(|page| epub.overlays.contains_key(page));
        }
        self.chapter_files(spine).is_some()
    }

    pub(super) fn overlay_audio(
        &self,
        spine: usize,
        ch: &Chapter,
    ) -> Option<(Vec<TimedSentence>, DecodedChapter)> {
        super::overlay::prepare(self.overlay.as_deref()?, spine, ch)
    }

    pub(super) fn timed_files(&self, spine: usize, ch: &Chapter) -> Option<Vec<TimedSentence>> {
        let (crd, _) = self.chapter_files(spine)?;
        let bytes = std::fs::read(crd).ok()?;
        align_chapter(ch, &Crd::parse(&bytes).ok()?, self.traditional)
    }
}

/// Align `crd`'s syllable timestamps to the sentences of `ch` (from
/// [`super::sentences_of`]). Any synthetic `<h2>` heading not present in the
/// `.crd` is omitted so playback starts directly on spoken text.
pub fn align_chapter(ch: &Chapter, crd: &Crd, traditional: bool) -> Option<Vec<TimedSentence>> {
    let t = timing(crd, traditional)?;

    // Extract non-spoiler blocks from `ch.chars` (separated by '\0').
    let mut ch_blocks: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    let n = ch.chars.len();
    for i in 0..=n {
        if i == n || ch.chars[i] == '\0' {
            if i > start {
                let a = start as u32;
                let b = i as u32;
                let is_spoiler = ch.spoiler_ranges.iter().any(|s| a < s.end && s.start < b);
                if !is_spoiler && ch.chars[start..i].iter().any(|c| !c.is_whitespace()) {
                    ch_blocks.push((start, i));
                }
            }
            start = i + 1;
        }
    }
    if ch_blocks.is_empty() {
        return None;
    }

    // If the EPUB has a synthetic `<h2>` heading that did not come from `.crd`,
    // skip that leading block.
    let mut cursor = if !t.has_heading && ch_blocks.len() == t.blocks.len() + 1 {
        1
    } else {
        0
    };

    let mut char_times: Vec<Option<f64>> = vec![None; ch.chars.len()];
    let mut matched = 0usize;
    for (block_text, block_times) in &t.blocks {
        let want: Vec<(char, Option<f64>)> = block_text
            .chars()
            .zip(block_times.iter().copied())
            .filter(|(c, _)| !c.is_whitespace())
            .collect();
        if want.is_empty() {
            continue;
        }
        let found = ch_blocks[cursor..].iter().position(|&(a, b)| {
            let mut it = ch.chars[a..b]
                .iter()
                .copied()
                .filter(|c| !c.is_whitespace());
            want.iter().all(|(wc, _)| it.next() == Some(*wc)) && it.next().is_none()
        });
        let Some(rel) = found else {
            continue;
        };
        let (a, b) = ch_blocks[cursor + rel];
        let mut wi = 0usize;
        for pos in a..b {
            if !ch.chars[pos].is_whitespace() {
                char_times[pos] = want[wi].1;
                wi += 1;
            }
        }
        cursor += rel + 1;
        matched += 1;
    }
    if matched == 0 {
        return None;
    }

    let mut out = Vec::new();
    let mut prev_start = 0.0f64;
    for range in super::sentences_of(ch) {
        let a = range.start as usize;
        let b = (range.end as usize).min(char_times.len());
        let Some(s) = char_times[a..b].iter().flatten().copied().next() else {
            continue;
        };
        let start_secs = s.max(prev_start);
        prev_start = start_secs;
        out.push(TimedSentence { range, start_secs });
    }
    (!out.is_empty()).then_some(out)
}

/// A decoded DuChinese chapter MP3 partitioned into exact per-sentence sample
/// ranges.
pub struct DecodedChapter {
    pub samples: Vec<f32>,
    pub rate: u32,
    cuts: Vec<Range<usize>>,
}

impl DecodedChapter {
    pub(super) fn with_cuts(samples: Vec<f32>, rate: u32, cuts: Vec<Range<usize>>) -> Self {
        Self {
            samples,
            rate,
            cuts,
        }
    }
    /// Decode `audio_path` (MP3) and compute per-sentence cuts from `sentences`.
    pub fn load(audio_path: &Path, sentences: &[TimedSentence]) -> Result<DecodedChapter, String> {
        let bytes =
            std::fs::read(audio_path).map_err(|e| format!("Cannot read DuChinese audio: {e}"))?;
        let (samples, rate) = audio::decode_mp3(bytes)?;
        Ok(Self::from_pcm(samples, rate, sentences))
    }

    pub fn from_pcm(samples: Vec<f32>, rate: u32, sentences: &[TimedSentence]) -> DecodedChapter {
        let cuts = partition_samples(&samples, rate, sentences);
        DecodedChapter {
            samples,
            rate,
            cuts,
        }
    }

    /// PCM samples for sentence `idx`.
    pub fn slice(&self, idx: usize) -> Vec<f32> {
        self.cuts
            .get(idx)
            .map(|r| self.samples[r.clone()].to_vec())
            .unwrap_or_default()
    }

    /// PCM samples spanning sentences `first..=last` (inclusive).
    pub fn slice_span(&self, first: usize, last: usize) -> &[f32] {
        let (Some(a), Some(b)) = (self.cuts.get(first), self.cuts.get(last)) else {
            return &[];
        };
        if a.start <= b.end && b.end <= self.samples.len() {
            &self.samples[a.start..b.end]
        } else {
            &[]
        }
    }
}

/// Locate the timed sentence(s) covering character `src` (and, when a long
/// sentence was split across multiple timed clauses, all contiguous clauses
/// overlapping `sentence_range`).
pub fn sentence_span(
    timed: &[TimedSentence],
    src: u32,
    sentence_range: Option<Range<u32>>,
) -> Option<(usize, usize)> {
    let idx = timed
        .iter()
        .position(|t| t.range.start <= src && src < t.range.end)?;
    let (mut first, mut last) = (idx, idx);
    if let Some(sr) = sentence_range {
        while first > 0
            && timed[first - 1].range.start < sr.end
            && sr.start < timed[first - 1].range.end
        {
            first -= 1;
        }
        while last + 1 < timed.len()
            && timed[last + 1].range.start < sr.end
            && sr.start < timed[last + 1].range.end
        {
            last += 1;
        }
    }
    Some((first, last))
}

/// Keep up to 80 ms before the first voiced sample and 100 ms after the last
/// (about -46 dBFS); if silent throughout, keep as-is.
fn trim_silence(pcm: &[f32], rate: u32) -> &[f32] {
    const SILENCE: f32 = 0.005;
    let Some(first) = pcm.iter().position(|s| s.abs() > SILENCE) else {
        return pcm;
    };
    let Some(last) = pcm.iter().rposition(|s| s.abs() > SILENCE) else {
        return pcm;
    };
    let pad_lead = (rate as usize * 80) / 1000;
    let pad_tail = (rate as usize * 100) / 1000;
    let a = first.saturating_sub(pad_lead);
    let b = (last + 1 + pad_tail).min(pcm.len());
    &pcm[a..b]
}

/// Trim long leading/trailing silence, resample to 24 kHz, and encode as Ogg
/// Opus for Anki media.
pub fn encode_clip(pcm: &[f32], rate: u32) -> Result<Vec<u8>, String> {
    if pcm.is_empty() || rate == 0 {
        return Err("Empty DuChinese audio clip".into());
    }
    let trimmed = trim_silence(pcm, rate);
    let resampled = audio::resample(trimmed, rate, opus::RATE);
    let i16_pcm: Vec<i16> = resampled
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();
    opus::encode(&i16_pcm)
}

/// A temporary encoded DuChinese sentence clip ready for Anki's
/// `storeMediaFile`. Dropping it removes the temporary file.
pub struct CardClip {
    pub media_name: String,
    pub path: tempfile::TempPath,
}

struct CachedChapter {
    spine: usize,
    files: Option<(PathBuf, PathBuf)>,
    timed: Vec<TimedSentence>,
    decoded: DecodedChapter,
}

/// Extracts native DuChinese sentence audio clips for Anki cards.
pub struct CardAudio {
    du: Arc<DuBook>,
    chapters: Chapters,
    cache: Mutex<Option<CachedChapter>>,
}

impl CardAudio {
    pub fn new(du: Arc<DuBook>, chapters: Chapters) -> CardAudio {
        CardAudio {
            du,
            chapters,
            cache: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn for_test_decoded(
        cache_root: PathBuf,
        spine: usize,
        timed: Vec<TimedSentence>,
        decoded: DecodedChapter,
    ) -> CardAudio {
        let crd_path = store::crd_path(&cache_root, "test", "c0");
        let audio_path = store::audio_path(&cache_root, "test", "a0");
        store::write_cached(&crd_path, b"{}").unwrap();
        store::write_cached(&audio_path, b"mp3").unwrap();
        let mut lessons = vec![None; spine + 1];
        lessons[spine] = Some("test".to_owned());
        let mut hashes = HashMap::new();
        hashes.insert("test".to_owned(), ("c0".to_owned(), "a0".to_owned()));
        let du = Arc::new(DuBook::for_test(cache_root, lessons, hashes, false));
        CardAudio {
            du,
            chapters: Arc::new(Mutex::new(Vec::new())),
            cache: Mutex::new(Some(CachedChapter {
                spine,
                files: Some((crd_path, audio_path)),
                timed,
                decoded,
            })),
        }
    }

    /// Extract the native DuChinese audio clip for the sentence containing
    /// character `src` of chapter `spine`. Returns `Ok(None)` when this chapter
    /// has no downloaded DuChinese audio or `src` is not inside a spoken
    /// sentence (e.g. a synthetic heading or translation).
    pub fn clip(
        &self,
        spine: usize,
        src: u32,
        sentence_range: Option<Range<u32>>,
    ) -> Result<Option<CardClip>, String> {
        if !self.du.chapter_has_audio(spine) {
            return Ok(None);
        }
        let files = self.du.chapter_files(spine);
        let (pcm, rate) = {
            let mut cache = self.cache.lock().unwrap();
            let hit = cache
                .as_ref()
                .is_some_and(|c| c.spine == spine && c.files == files);
            if !hit {
                let Some(ch) = self.chapters.lock().unwrap().get(spine).cloned().flatten() else {
                    return Ok(None);
                };
                let (timed, decoded) = if let Some((crd, audio)) = &files {
                    let crd_bytes = std::fs::read(crd)
                        .map_err(|e| format!("Cannot read DuChinese timing: {e}"))?;
                    let crd = Crd::parse(&crd_bytes)?;
                    let Some(timed) = align_chapter(&ch, &crd, self.du.traditional) else {
                        return Ok(None);
                    };
                    let decoded = DecodedChapter::load(audio, &timed)?;
                    (timed, decoded)
                } else {
                    let Some(prepared) = self.du.overlay_audio(spine, &ch) else {
                        return Ok(None);
                    };
                    prepared
                };
                *cache = Some(CachedChapter {
                    spine,
                    files,
                    timed,
                    decoded,
                });
            }
            let c = cache.as_ref().unwrap();
            let Some((first, last)) = sentence_span(&c.timed, src, sentence_range) else {
                return Ok(None);
            };
            let pcm = c.decoded.slice_span(first, last).to_vec();
            if pcm.is_empty() {
                return Ok(None);
            }
            (pcm, c.decoded.rate)
        };
        let bytes = encode_clip(&pcm, rate)?;
        let hash = hanstat::dict::xxh64::xxh64(&bytes, 0);
        let media_name = format!("hanstat_du_{hash:016x}.{}", super::OPUS);
        let tmp_dir = self.du.cache_root.join("tmp");
        let path = (|| -> std::io::Result<tempfile::TempPath> {
            use std::io::Write;
            let mut file = if std::fs::create_dir_all(&tmp_dir).is_ok() {
                tempfile::Builder::new()
                    .prefix("card-")
                    .suffix(".opus")
                    .tempfile_in(&tmp_dir)?
            } else {
                tempfile::Builder::new()
                    .prefix("hanstat_du_")
                    .suffix(".opus")
                    .tempfile()?
            };
            file.write_all(&bytes)?;
            file.flush()?;
            Ok(file.into_temp_path())
        })()
        .map_err(|e| format!("The audio can't be saved: {e}"))?;
        Ok(Some(CardClip { media_name, path }))
    }
}

/// Partition `samples` into one contiguous range per timed sentence.
/// Adjacent ranges share an exact boundary snapped to the quietest point in a
/// short window just before each sentence's onset, so sequential playback at
/// 1.0× reproduces the original waveform continuously while random jumps start
/// cleanly in the pause before the sentence.
fn partition_samples(samples: &[f32], rate: u32, sentences: &[TimedSentence]) -> Vec<Range<usize>> {
    if sentences.is_empty() {
        return Vec::new();
    }
    let total = samples.len();
    let to_sample =
        |secs: f64| -> usize { ((secs.max(0.0) * rate as f64).round() as usize).min(total) };

    let mut boundaries = Vec::with_capacity(sentences.len() + 1);
    let first_start = if sentences[0].start_secs <= 2.0 {
        0
    } else {
        snap_quiet(samples, rate, to_sample(sentences[0].start_secs), 0)
    };
    boundaries.push(first_start);

    let min_gap = (rate as usize / 50).max(1); // 20 ms
    for s in &sentences[1..] {
        let prev = *boundaries.last().unwrap();
        let nom = to_sample(s.start_secs).max(prev);
        let floor = (prev + min_gap).min(nom);
        let cut = snap_quiet(samples, rate, nom, floor);
        boundaries.push(cut);
    }
    boundaries.push(total);

    boundaries.windows(2).map(|w| w[0]..w[1]).collect()
}

/// Find the quietest sample index in `[nom - 35ms, nom]` (clamped to `floor`),
/// using a 4 ms energy window.
fn snap_quiet(samples: &[f32], rate: u32, nom: usize, floor: usize) -> usize {
    let nom = nom.min(samples.len());
    let floor = floor.min(nom);
    let lookback = (rate as usize * 35) / 1000;
    let lo = nom.saturating_sub(lookback).max(floor);
    let win = ((rate as usize * 4) / 1000).max(1);
    if nom.saturating_sub(lo) <= win {
        return nom;
    }
    let step = (win / 2).max(1);
    let mut best_pos = nom;
    let mut best_energy = f32::INFINITY;
    let mut p = lo;
    while p + win <= nom {
        let energy: f32 = samples[p..p + win].iter().map(|s| s * s).sum();
        // Prefer the latest quiet point (closest to speech onset) on near-ties.
        if energy <= best_energy {
            best_energy = energy;
            best_pos = p + win / 2;
        }
        p += step;
    }
    best_pos.clamp(floor, nom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::css::RuleSet;
    use crate::reader::tree::{Source as TreeSource, build_doc, ua_rules};

    fn chapter_from_html(html: &str) -> Chapter {
        let doc = scraper::Html::parse_document(html);
        build_doc(
            &doc,
            &ua_rules(),
            &RuleSet::default(),
            TreeSource::Epub {
                base: String::new(),
                path: String::new(),
                duchinese: true,
                korean: false,
            },
        )
    }

    #[test]
    fn extracts_lesson_id_from_spine() {
        assert_eq!(
            lesson_from_spine("OEBPS/l1442.xhtml").as_deref(),
            Some("1442")
        );
        assert_eq!(lesson_from_spine("l99-a.xhtml").as_deref(), Some("99-a"));
        assert_eq!(lesson_from_spine("OEBPS/nav.xhtml"), None);
        assert_eq!(lesson_from_spine("text/00001.xhtml"), None);
    }

    #[test]
    fn aligns_heading_and_skips_translations() {
        let crd_json = r#"{
            "version": "2",
            "words": [
                {"hanzi": "小猫", "tc_hanzi": "小貓", "pinyin": "xiǎo māo"},
                {"hanzi": "\n\n", "tc_hanzi": "\n\n"},
                {"hanzi": "这", "tc_hanzi": "這", "pinyin": "zhè"},
                {"hanzi": "是", "tc_hanzi": "是", "pinyin": "shì"},
                {"hanzi": "猫", "tc_hanzi": "貓", "pinyin": "māo"},
                {"hanzi": "。", "tc_hanzi": "。"},
                {"hanzi": "它", "tc_hanzi": "它", "pinyin": "tā"},
                {"hanzi": "很", "tc_hanzi": "很", "pinyin": "hěn"},
                {"hanzi": "可爱", "tc_hanzi": "可愛", "pinyin": "kě ài"},
                {"hanzi": "。", "tc_hanzi": "。"}
            ],
            "syllable_times": [0.5, 0.9, 2.0, 2.4, 2.8, 4.0, 4.3, 4.6, 5.0, 5.8],
            "sentence_indices": [1, 2, 6],
            "sentence_translations": ["Kitten", "", "This is a cat.", "It is cute."]
        }"#;
        let crd = Crd::parse(crd_json.as_bytes()).unwrap();
        let html = r#"<html><body>
            <h2>小猫</h2>
            <p>这是猫。它很可爱。</p>
            <p class="tr" lang="en">This is a cat. It is cute.</p>
        </body></html>"#;
        let ch = chapter_from_html(html);
        let timed = align_chapter(&ch, &crd, false).unwrap();
        let got: Vec<(String, f64)> = timed
            .iter()
            .map(|t| {
                (
                    ch.chars[t.range.start as usize..t.range.end as usize]
                        .iter()
                        .collect(),
                    t.start_secs,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("小猫".to_owned(), 0.5),
                ("这是猫。".to_owned(), 2.0),
                ("它很可爱。".to_owned(), 4.0),
            ]
        );
    }

    #[test]
    fn skips_synthetic_heading_not_in_crd() {
        let crd_json = r#"{
            "version": "2",
            "words": [
                {"hanzi": "今天", "pinyin": "jīn tiān"},
                {"hanzi": "天气", "pinyin": "tiān qì"},
                {"hanzi": "好", "pinyin": "hǎo"},
                {"hanzi": "。", "pinyin": ""},
                {"hanzi": "\n"},
                {"hanzi": "我们", "pinyin": "wǒ men"},
                {"hanzi": "去", "pinyin": "qù"},
                {"hanzi": "玩", "pinyin": "wán"},
                {"hanzi": "。", "pinyin": ""}
            ],
            "syllable_times": [0.3, 0.6, 0.9, 1.2, 1.5, 2.8, 3.1, 3.4, 3.7, 4.2]
        }"#;
        let crd = Crd::parse(crd_json.as_bytes()).unwrap();
        // When `text.heading` is None, `duchinese/epub.rs` synthesizes `<h2>第1章</h2>`.
        let html = r#"<html><body>
            <h2>第1章</h2>
            <p>今天天气好。</p>
            <p>我们去玩。</p>
        </body></html>"#;
        let ch = chapter_from_html(html);
        let timed = align_chapter(&ch, &crd, false).unwrap();
        let got: Vec<(String, f64)> = timed
            .iter()
            .map(|t| {
                (
                    ch.chars[t.range.start as usize..t.range.end as usize]
                        .iter()
                        .collect(),
                    t.start_secs,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("今天天气好。".to_owned(), 0.3),
                ("我们去玩。".to_owned(), 2.8),
            ]
        );
    }

    #[test]
    fn partition_covers_whole_audio_without_gaps_or_overlaps() {
        let rate = 1000;
        let mut pcm = vec![0.4f32; 5000];
        // Quiet pause just before 2.0 s.
        for s in &mut pcm[1970..1995] {
            *s = 0.0;
        }
        let sents = vec![
            TimedSentence {
                range: 0..2,
                start_secs: 0.4,
            },
            TimedSentence {
                range: 3..8,
                start_secs: 2.0,
            },
            TimedSentence {
                range: 8..12,
                start_secs: 3.5,
            },
        ];
        let dec = DecodedChapter::from_pcm(pcm.clone(), rate, &sents);
        let mut rebuilt = Vec::new();
        for i in 0..sents.len() {
            rebuilt.extend(dec.slice(i));
        }
        assert_eq!(rebuilt, pcm, "exact partition preserves waveform");
        // Cut 1 landed inside the quiet gap [1970..1995].
        assert!((1970..=1995).contains(&dec.cuts[0].end), "{:?}", dec.cuts);
    }

    #[test]
    fn dubook_resolves_cached_files_by_hash_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let crd0 = store::crd_path(root, "101", "c0");
        let aud0 = store::audio_path(root, "101", "a0");
        let crd1 = store::crd_path(root, "102", "c1");
        let aud1 = store::audio_path(root, "102", "a1");
        store::write_cached(&crd0, b"{}").unwrap();
        store::write_cached(&aud0, b"mp3").unwrap();
        store::write_cached(&crd1, b"{}").unwrap();
        store::write_cached(&aud1, b"mp3").unwrap();

        let mut hashes = HashMap::new();
        hashes.insert("101".to_owned(), ("c0".to_owned(), "a0".to_owned()));
        // Lesson 102 intentionally has empty hashes to exercise directory fallback.
        let book = DuBook::for_test(
            root.to_path_buf(),
            vec![
                Some("101".to_owned()),
                Some("102".to_owned()),
                Some("103".to_owned()),
            ],
            hashes,
            false,
        );
        assert_eq!(book.chapter_files(0), Some((crd0, aud0)));
        assert_eq!(book.chapter_files(1), Some((crd1, aud1)));
        assert_eq!(book.chapter_files(2), None);
        assert_eq!(book.coverage(), (2, 3));
    }

    #[test]
    fn sentence_span_matches_single_and_split_clauses() {
        let timed = vec![
            TimedSentence {
                range: 5..12,
                start_secs: 0.5,
            },
            TimedSentence {
                range: 12..25,
                start_secs: 2.0,
            },
            TimedSentence {
                range: 25..35,
                start_secs: 4.0,
            },
        ];
        // Synthetic heading before range 5..12 has no timed sentence.
        assert_eq!(sentence_span(&timed, 2, Some(0..4)), None);
        // Single sentence match.
        assert_eq!(sentence_span(&timed, 7, Some(5..12)), Some((0, 0)));
        // Long sentence split into two timed clauses merges both.
        assert_eq!(sentence_span(&timed, 15, Some(12..35)), Some((1, 2)));
        assert_eq!(sentence_span(&timed, 30, Some(12..35)), Some((1, 2)));
    }

    #[test]
    fn trim_silence_and_encode_clip_produce_valid_opus() {
        let rate = 24_000u32;
        let mut pcm = vec![0.0f32; rate as usize * 3];
        // 0.5 s of 440 Hz tone from 1.0 s to 1.5 s (1.0 s leading, 1.5 s trailing silence).
        let tone_start = rate as usize;
        let tone_end = rate as usize * 3 / 2;
        for (offset, sample) in pcm[tone_start..tone_end].iter_mut().enumerate() {
            let t = (tone_start + offset) as f32 / rate as f32;
            *sample = (t * 440.0 * std::f32::consts::TAU).sin() * 0.4;
        }
        let trimmed = trim_silence(&pcm, rate);
        // Expected length: 80 ms + 500 ms + 100 ms = 680 ms.
        let want = (rate as usize * 680) / 1000;
        assert!(
            trimmed.len().abs_diff(want) <= 2,
            "trimmed len {} vs expected {}",
            trimmed.len(),
            want
        );
        let ogg = encode_clip(&pcm, rate).unwrap();
        assert_eq!(&ogg[..4], b"OggS");
        let (decoded, out_rate) = opus::decode(ogg).unwrap();
        assert_eq!(out_rate, opus::RATE);
        assert_eq!(decoded.len(), trimmed.len());
    }

    #[test]
    fn card_audio_extracts_sentence_clip_and_cleans_up_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let rate = 24_000u32;
        let mut pcm = vec![0.0f32; rate as usize * 2];
        for (i, s) in pcm.iter_mut().enumerate() {
            let t = i as f32 / rate as f32;
            *s = (t * 330.0 * std::f32::consts::TAU).sin() * 0.3;
        }
        let sents = vec![
            TimedSentence {
                range: 5..12,
                start_secs: 0.1,
            },
            TimedSentence {
                range: 12..20,
                start_secs: 1.0,
            },
        ];
        let dec = DecodedChapter::from_pcm(pcm, rate, &sents);
        let audio = CardAudio::for_test_decoded(dir.path().to_path_buf(), 0, sents, dec);

        // Chapter without audio -> None.
        assert!(audio.clip(1, 5, Some(5..12)).unwrap().is_none());
        // Synthetic heading outside timed ranges -> None.
        assert!(audio.clip(0, 1, Some(0..4)).unwrap().is_none());

        // Spoken sentence -> deterministic Ogg Opus clip, removed on drop.
        let clip1 = audio.clip(0, 7, Some(5..12)).unwrap().unwrap();
        let clip2 = audio.clip(0, 9, Some(5..12)).unwrap().unwrap();
        assert!(clip1.media_name.starts_with("hanstat_du_"));
        assert!(clip1.media_name.ends_with(".opus"));
        assert_eq!(clip1.media_name, clip2.media_name);
        let path = clip1.path.to_path_buf();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"OggS");
        drop(clip1);
        assert!(!path.exists(), "temporary clip file removed on drop");
    }
}

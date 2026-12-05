//! Slow Chinese catalogue and on-demand import from the transcript and audio mirrors.

mod epub;

pub(crate) use hanstat_reading_core::epub::SLOW_CHINESE_ID_PREFIX as EPUB_ID_PREFIX;

use crate::App;
use eframe::egui;
use percent_encoding::percent_decode_str;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const SITE: &str = "https://kitchenknif.github.io/SlowChinese/";
const ARCHIVE: &str = "https://kitchenknif.github.io/SlowChinese/menu/archive.html";
const ABOUT: &str = "https://kitchenknif.github.io/SlowChinese/menu/about.html";
const LICENSE: &str = "https://creativecommons.org/licenses/by-nc-nd/4.0/";
const AUDIO_EMBED: &str = "https://archive.org/embed/slowchinese_201909/";
const AUDIO_DOWNLOAD: &str = "https://archive.org/download/slowchinese_201909/";
const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const AUDIO_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone)]
struct Episode {
    path: String,
    title: String,
}

impl Episode {
    fn url(&self) -> String {
        format!("{SITE}{}", self.path)
    }
}

struct Transcript {
    author: String,
    modified: String,
    paragraphs: Vec<String>,
    audio_url: Option<String>,
}

#[derive(Deserialize)]
struct Timing {
    audio_sha256: String,
    audio_duration_ms: usize,
    text_sha256: String,
    // Per clip: paragraph index, UTF-8 byte offset and length, start and end in ms.
    clips: Vec<[usize; 5]>,
}

static TIMINGS: LazyLock<HashMap<String, Timing>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/Slow-Chinese-timings.json"))
        .expect("bundled Slow Chinese timing data must be valid")
});

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn download(http: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut response = http.get(url).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err("Unexpected download size".into());
    }
    Ok(bytes)
}

fn html(http: &ureq::Agent, url: &str) -> Result<Html, String> {
    let bytes = download(http, url, TEXT_LIMIT)?;
    let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    Ok(Html::parse_document(source))
}

fn catalogue(doc: &Html) -> Vec<Episode> {
    let links = Selector::parse(".post-container ul.posts > li > a[href]").unwrap();
    doc.select(&links)
        .filter_map(|link| {
            let path = link.value().attr("href")?.strip_prefix(SITE)?;
            let (categories, file) = path.rsplit_once('/')?;
            if categories.split('/').any(|part| part.is_empty()) || !file.ends_with(".html") {
                return None;
            }
            let title = link.text().collect::<String>().trim().to_owned();
            // The mirror also lists the companion podcast in the same archive.
            title
                .starts_with(|c: char| c.is_ascii_digit())
                .then(|| Episode {
                    title,
                    path: path.to_owned(),
                })
        })
        .collect()
}

fn audio_url(src: &str) -> Option<String> {
    let file = src.strip_prefix(AUDIO_EMBED)?;
    let file = percent_decode_str(file).decode_utf8().ok()?;
    if !file.to_ascii_lowercase().ends_with(".mp3") || file.contains(['/', '\\']) {
        return None;
    }
    Some(format!(
        "{AUDIO_DOWNLOAD}{}",
        percent_encoding::utf8_percent_encode(&file, percent_encoding::NON_ALPHANUMERIC)
    ))
}

fn finish_paragraph(text: &mut String, paragraphs: &mut Vec<String>) {
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        paragraphs.push(trimmed.to_owned());
    }
    text.clear();
}

fn transcript_text(
    node: ego_tree::NodeRef<'_, scraper::Node>,
    text: &mut String,
    paragraphs: &mut Vec<String>,
) {
    if let Some(content) = node.value().as_text() {
        // The source HTML collapses whitespace, except for explicit breaks.
        for character in content.chars() {
            if character.is_ascii_whitespace() {
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            } else {
                text.push(character);
            }
        }
    } else if let Some(element) = ElementRef::wrap(node) {
        let name = element.value().name();
        if matches!(name, "iframe" | "script" | "style" | "audio" | "video") {
            return;
        }
        let block = matches!(
            name,
            "p" | "br" | "div" | "li" | "blockquote" | "h2" | "h3" | "h4" | "tr" | "td" | "th"
        );
        if block {
            finish_paragraph(text, paragraphs);
        }
        for child in node.children() {
            transcript_text(child, text, paragraphs);
        }
        if block {
            finish_paragraph(text, paragraphs);
        }
    }
}

fn transcript(doc: &Html) -> Result<Transcript, String> {
    let select = |query: &str| doc.select(&Selector::parse(query).unwrap()).next();
    let post = select(".post-container").ok_or("The transcript page layout has changed")?;
    let mut paragraphs = Vec::new();
    let mut text = String::new();
    let mut recording = None;
    for node in post.children() {
        if let Some(el) = ElementRef::wrap(node) {
            if el.value().classes().any(|c| c == "post-date") {
                break;
            }
            match el.value().name() {
                "h1" => continue,
                "iframe" => {
                    recording = el.value().attr("src").and_then(audio_url);
                    continue;
                }
                _ => {}
            }
        }
        transcript_text(node, &mut text, &mut paragraphs);
    }
    finish_paragraph(&mut text, &mut paragraphs);
    if paragraphs.is_empty() {
        return Err("The archive has no written transcript for this episode".into());
    }
    let author = select("meta[name=author]")
        .and_then(|e| e.value().attr("content"))
        .unwrap_or("慢速中文 Slow Chinese")
        .to_owned();
    let modified = select("meta[property='article:published_time']")
        .and_then(|e| e.value().attr("content"))
        .and_then(|s| s.get(..10))
        .filter(|s| s.parse::<jiff::civil::Date>().is_ok())
        .unwrap_or("2018-08-13");
    Ok(Transcript {
        author,
        modified: format!("{modified}T00:00:00Z"),
        paragraphs,
        audio_url: recording,
    })
}

impl Timing {
    fn verified(&self, paragraphs: &[String], audio: &[u8]) -> bool {
        if self.clips.is_empty()
            || sha256(paragraphs.join("\n").as_bytes()) != self.text_sha256
            || sha256(audio) != self.audio_sha256
        {
            return false;
        }
        let mut previous_text = (0, 0);
        let mut previous_time = 0;
        for &[paragraph, offset, len, start, end] in &self.clips {
            let Some(stop) = offset.checked_add(len) else {
                return false;
            };
            if (paragraph, offset) < previous_text
                || !paragraphs
                    .get(paragraph)
                    .and_then(|text| text.get(offset..stop))
                    .is_some_and(|text| !text.trim().is_empty())
                || start < previous_time
                || end <= start
                || end > self.audio_duration_ms
            {
                return false;
            }
            previous_text = (paragraph, stop);
            previous_time = end;
        }
        true
    }
}

struct Imported {
    path: PathBuf,
    playback: &'static str,
}

fn import(
    http: &ureq::Agent,
    episode: &Episode,
    with_audio: bool,
    dir: &Path,
) -> Result<Imported, String> {
    let transcript = transcript(&html(http, &episode.url())?)?;
    let audio = if with_audio {
        transcript
            .audio_url
            .as_deref()
            .map(|url| download(http, url, AUDIO_LIMIT))
            .transpose()?
    } else {
        None
    };
    let timing = audio.as_deref().and_then(|bytes| {
        TIMINGS
            .get(&episode.path)
            .filter(|t| t.verified(&transcript.paragraphs, bytes))
    });
    let recording = audio
        .as_deref()
        .map(|bytes| {
            let duration = match timing {
                Some(map) => map.audio_duration_ms,
                None => crate::reader::recording_duration_ms(bytes)?,
            };
            Ok::<_, String>((bytes, duration))
        })
        .transpose()?;
    let bytes = epub::build(episode, &transcript, recording, timing).map_err(|e| e.to_string())?;
    let hash = sha256(&bytes);
    let slug = episode
        .path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .trim_end_matches(".html");
    let slug: String = slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(72)
        .collect();
    let dest = dir.join(format!("{slug}-{hash}.epub"));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if !hanstat::history::file_id(&dest).is_ok_and(|current| current == hash) {
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.persist(&dest).map_err(|e| e.to_string())?;
    }
    let playback = if timing.is_some() {
        "Sentence-synced audio"
    } else if audio.is_some() {
        "Episode audio"
    } else {
        "Transcript only"
    };
    Ok(Imported {
        path: dest,
        playback,
    })
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    episodes: Vec<Episode>,
    filter: String,
    selected: Option<usize>,
    transcript_only: bool,
    job: Option<Receiver<Result<Update, String>>>,
    error: Option<String>,
}

enum Update {
    Catalogue(Vec<Episode>),
    Import(Imported),
}

impl State {
    fn start(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce(&ureq::Agent) -> Result<Update, String> + Send + 'static,
    ) {
        self.error = None;
        let (send, receive) = mpsc::channel();
        self.job = Some(receive);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let http = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(90)))
                .build()
                .new_agent();
            let _ = send.send(work(&http));
            ctx.request_repaint();
        });
    }

    fn load_catalogue(&mut self, ctx: &egui::Context) {
        self.start(ctx, |http| {
            let episodes = catalogue(&html(http, ARCHIVE)?);
            if episodes.is_empty() {
                return Err("The archive did not return an episode list".into());
            }
            Ok(Update::Catalogue(episodes))
        });
    }
}

impl App {
    pub(crate) fn open_slow_chinese(&mut self, ctx: &egui::Context) {
        self.slow_chinese.open = true;
        if self.slow_chinese.episodes.is_empty() && self.slow_chinese.job.is_none() {
            self.slow_chinese.load_catalogue(ctx);
        }
    }

    pub(crate) fn poll_slow_chinese(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.slow_chinese.job else {
            return;
        };
        if self.pending_open.is_some() {
            return;
        }
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The Slow Chinese import stopped unexpectedly".into())
            }
        };
        self.slow_chinese.job = None;
        match result {
            Ok(Update::Catalogue(episodes)) => self.slow_chinese.episodes = episodes,
            Ok(Update::Import(episode)) => {
                self.slow_chinese.open = false;
                self.toast = Some((
                    episode.playback.to_owned(),
                    ctx.input(|input| input.time) + 4.0,
                ));
                self.open_files(vec![episode.path], ctx);
            }
            Err(error) => {
                self.slow_chinese.open = true;
                self.slow_chinese.error = Some(error);
            }
        }
    }

    pub(crate) fn slow_chinese_window(&mut self, ctx: &egui::Context) {
        let state = &mut self.slow_chinese;
        if !state.open {
            return;
        }
        let mut open = true;
        crate::palette::popup_window(ctx, "Slow Chinese · 慢速中文")
            .open(&mut open)
            .default_width(580.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.hyperlink_to("Podcast archive", ARCHIVE);
                    ui.hyperlink_to("CC BY-NC-ND 4.0", LICENSE);
                });
                if let Some(error) = &state.error {
                    ui.colored_label(crate::palette::error(), error);
                }
                if state.episodes.is_empty() {
                    if state.job.is_some() {
                        ui.spinner();
                    } else if ui.button("Retry").clicked() {
                        state.load_catalogue(ctx);
                    }
                    return;
                }
                if ui
                    .add(egui::TextEdit::singleline(&mut state.filter).hint_text("Filter by title"))
                    .changed()
                {
                    state.selected = None;
                }
                let query = state.filter.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (index, episode) in state.episodes.iter().enumerate() {
                            if !episode.title.to_lowercase().contains(&query) {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut state.selected,
                                    Some(index),
                                    &episode.title,
                                );
                                if TIMINGS.contains_key(&episode.path) {
                                    ui.weak("Sentence sync");
                                }
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    let episode = state.selected.and_then(|index| state.episodes.get(index));
                    if let Some(episode) = episode {
                        ui.hyperlink_to("Source", episode.url());
                    }
                    ui.checkbox(&mut state.transcript_only, "Transcript only");
                    if state.job.is_some() {
                        ui.spinner();
                        ui.label("Importing episode…");
                    } else if ui
                        .add_enabled(episode.is_some(), egui::Button::new("Import episode"))
                        .clicked()
                        && let Some(episode) = episode.cloned()
                    {
                        let with_audio = !state.transcript_only;
                        let dir = hanstat::models::app_dir().join("slow-chinese");
                        state.start(ctx, move |http| {
                            import(http, &episode, with_audio, &dir)
                                .map(Update::Import)
                                .map_err(|e| format!("{} · {e}", episode.title))
                        });
                    }
                });
            });
        state.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_accepts_nested_episode_paths_and_skips_the_companion_podcast() {
        let doc = Html::parse_fragment(&format!(
            "<div class='post-container'><ul class='posts'>\
             <li><a href='{SITE}language/modern-china/042.html'>42 - Episode</a></li>\
             <li><a href='{SITE}zhong-wen-tian-tian-du-001.html'>中文天天读 1</a></li>\
             </ul></div>"
        ));
        let episodes = catalogue(&doc);
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].path, "language/modern-china/042.html");
    }

    #[test]
    fn transcript_keeps_written_content_and_rejects_stale_timings() {
        let doc = Html::parse_document(&format!(
            "<meta name='author' content='作者'><div class='post-container'>\
             <h1>标题</h1><iframe src='{AUDIO_EMBED}Example%20File.mp3'></iframe>\
             <p>你好。<br>这是<em>正文</em>。</p><span class='post-date'>By 作者</span>\
             <p>Excluded footer text.</p></div>"
        ));
        let text = transcript(&doc).unwrap();
        assert_eq!(text.paragraphs, ["你好。", "这是正文。"]);
        assert_eq!(text.author, "作者");
        assert_eq!(
            text.audio_url.as_deref(),
            Some(format!("{AUDIO_DOWNLOAD}Example%20File%2Emp3").as_str())
        );
        let audio = b"original recording";
        let mut timing = Timing {
            audio_sha256: sha256(audio),
            audio_duration_ms: 1400,
            text_sha256: sha256(text.paragraphs.join("\n").as_bytes()),
            clips: vec![[0, 0, 9, 200, 900]],
        };
        assert!(timing.verified(&text.paragraphs, audio));
        assert!(!timing.verified(&text.paragraphs, b"replacement"));
        assert!(!timing.verified(&["你好！".to_owned()], audio));
        timing.clips[0][1] = 1;
        assert!(!timing.verified(&text.paragraphs, audio));
    }

    #[test]
    #[ignore = "downloads the original public transcript and MP3"]
    fn live_import_uses_bundled_timings() {
        let http = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .new_agent();
        let list = catalogue(&html(&http, ARCHIVE).unwrap());
        assert!(list.len() >= 200);
        if let Some(fixtures) = std::env::var_os("HANSTAT_SLOW_CHINESE_FIXTURES") {
            let fixtures = PathBuf::from(fixtures);
            let mut mismatched = Vec::new();
            for (path, timing) in TIMINGS.iter() {
                let title = &list.iter().find(|ep| ep.path == *path).unwrap().title;
                let number: u16 = title
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                let html =
                    std::fs::read_to_string(fixtures.join(format!("{number:03}.html"))).unwrap();
                let text = transcript(&Html::parse_document(&html)).unwrap();
                let audio = std::fs::read(fixtures.join(format!("{number:03}.mp3"))).unwrap();
                if !timing.verified(&text.paragraphs, &audio) {
                    mismatched.push(path);
                }
            }
            assert!(mismatched.is_empty(), "Source mismatch for {mismatched:?}");
        }
        let episode = list
            .iter()
            .find(|e| e.path == "modern-china/073-qiang-qiang-san-ren-xing.html")
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let imported = import(&http, episode, true, dir.path()).unwrap();
        assert_eq!(imported.playback, "Sentence-synced audio");
        let epub = crate::reader::epub::Epub::open(&imported.path).unwrap();
        assert!(epub.slow_chinese);
        let smil = epub.read_text("OEBPS/episode.smil").unwrap();
        let page = epub.read_text("OEBPS/episode.xhtml").unwrap();
        assert!(smil.matches("<par ").count() >= 30);
        let markup = roxmltree::Document::parse(&page).unwrap();
        for par in roxmltree::Document::parse(&smil)
            .unwrap()
            .descendants()
            .filter(|n| n.has_tag_name(("http://www.w3.org/ns/SMIL", "text")))
        {
            let anchor = par.attribute("src").unwrap().split_once('#').unwrap().1;
            assert!(
                markup
                    .descendants()
                    .any(|n| n.attribute("id") == Some(anchor))
            );
        }
        let recording = epub.read("OEBPS/episode.mp3").unwrap();
        let timing = &TIMINGS[&episode.path];
        assert_eq!(sha256(&recording), timing.audio_sha256);
        let decoded_duration = crate::reader::recording_duration_ms(&recording).unwrap();
        assert!(timing.clips.last().unwrap()[4] <= decoded_duration);
    }
}

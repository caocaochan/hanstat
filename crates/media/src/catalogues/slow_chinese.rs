//! Pure-Rust Slow Chinese archive scraper, transcript parser, and timing
//! verifier shared by desktop and Android.

pub use hanstat_reading_core::epub::SLOW_CHINESE_ID_PREFIX as EPUB_ID_PREFIX;

use percent_encoding::percent_decode_str;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const SITE: &str = "https://kitchenknif.github.io/SlowChinese/";
pub const ARCHIVE: &str = "https://kitchenknif.github.io/SlowChinese/menu/archive.html";
pub const ABOUT: &str = "https://kitchenknif.github.io/SlowChinese/menu/about.html";
pub const LICENSE: &str = "https://creativecommons.org/licenses/by-nc-nd/4.0/";
pub const AUDIO_EMBED: &str = "https://archive.org/embed/slowchinese_201909/";
pub const AUDIO_DOWNLOAD: &str = "https://archive.org/download/slowchinese_201909/";

#[derive(Clone, Debug)]
pub struct Episode {
    pub path: String,
    pub title: String,
}

impl Episode {
    pub fn url(&self) -> String {
        format!("{SITE}{}", self.path)
    }

    pub fn has_timing(&self) -> bool {
        TIMINGS.contains_key(&self.path)
    }
}

pub struct Transcript {
    pub author: String,
    pub modified: String,
    pub paragraphs: Vec<String>,
    pub audio_url: Option<String>,
}

#[derive(Deserialize)]
pub struct Timing {
    pub audio_sha256: String,
    pub audio_duration_ms: usize,
    pub text_sha256: String,
    // Per clip: paragraph index, UTF-8 byte offset and length, start and end in ms.
    pub clips: Vec<[usize; 5]>,
}

pub static TIMINGS: LazyLock<HashMap<String, Timing>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../data/Slow-Chinese-timings.json"))
        .expect("bundled Slow Chinese timing data must be valid")
});

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn catalogue(doc: &Html) -> Vec<Episode> {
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

pub fn audio_url(src: &str) -> Option<String> {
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

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let Ok(y) = s[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(m) = s[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(d) = s[8..10].parse::<u32>() else {
        return false;
    };
    y >= 1900 && (1..=12).contains(&m) && (1..=31).contains(&d)
}

pub fn transcript(doc: &Html) -> Result<Transcript, String> {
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
        .filter(|s| is_iso_date(s))
        .unwrap_or("2018-08-13");
    Ok(Transcript {
        author,
        modified: format!("{modified}T00:00:00Z"),
        paragraphs,
        audio_url: recording,
    })
}

impl Timing {
    pub fn verified(&self, paragraphs: &[String], audio: &[u8]) -> bool {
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

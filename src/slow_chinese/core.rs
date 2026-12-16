//! Pure-Rust Slow Chinese HTTP fetcher and filesystem importer over
//! [`hanstat_reading_core::catalogues::slow_chinese`].

pub mod epub;

pub use hanstat_reading_core::catalogues::slow_chinese::*;

use scraper::Html;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const AUDIO_LIMIT: u64 = 64 * 1024 * 1024;

pub fn download(http: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, String> {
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

pub fn html(http: &ureq::Agent, url: &str) -> Result<Html, String> {
    let bytes = download(http, url, TEXT_LIMIT)?;
    let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    Ok(Html::parse_document(source))
}

pub fn fetch_catalogue(http: &ureq::Agent) -> Result<Vec<Episode>, String> {
    Ok(catalogue(&html(http, ARCHIVE)?))
}

pub struct Imported {
    pub path: PathBuf,
    pub playback: &'static str,
}

pub fn import_with_duration(
    http: &ureq::Agent,
    episode: &Episode,
    with_audio: bool,
    dir: &Path,
    duration_ms: impl FnOnce(&[u8]) -> Result<usize, String>,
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
                None => duration_ms(bytes)?,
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

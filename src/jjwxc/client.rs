//! Talking to JJWXC over plain HTTP on desktop: book pages, free chapters,
//! covers, and sign-in checks. All pure HTML parsing, text cleaning, and
//! watermark/note splitting live in [`hanstat_reading_core::catalogues::jjwxc`].

use super::font::Decoder;
use hanstat_reading_core::catalogues::jjwxc as core;
pub use hanstat_reading_core::catalogues::jjwxc::{
    COVER_LIMIT, ChapterInfo, DESKTOP_UA, FreeChapterPage, Novel, PAGE_LIMIT, Text, font_name,
    html_lines, is_pua, is_watermark, note_html, parse_free_chapter_html, parse_novel,
    parse_novel_id, plain_text, resolve_redirect_url, split_note, tidy_line, uncensor,
};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Fetch {
    Ok(Text),
    /// Not bought, or JJWXC wants a sign-in first.
    Locked {
        sign_in: bool,
    },
    RateLimited,
    Failed(String),
}

/// The cookies sent with requests (name -> value; JJWXC's are all on .jjwxc.net).
#[derive(Clone, Default)]
pub struct Jar(Arc<Mutex<BTreeMap<String, String>>>);

impl Jar {
    pub fn set_all(&self, cookies: BTreeMap<String, String>) {
        *self.0.lock().unwrap() = cookies;
    }

    pub fn header(&self) -> String {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

pub struct Client {
    http: ureq::Agent,
    pub user_agent: String,
    pub jar: Jar,
    decoder: Decoder,
}

impl Client {
    pub fn new(user_agent: String, jar: Jar, cache_dir: std::path::PathBuf) -> Client {
        let http = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(40)))
            .build()
            .new_agent();
        Client {
            decoder: Decoder::new(http.clone(), cache_dir),
            http,
            user_agent,
            jar,
        }
    }

    pub fn fetch_novel(&self, id: &str) -> Result<Novel, String> {
        let html = self.fetch_text(
            &format!("https://www.jjwxc.net/onebook.php?novelid={id}"),
            DESKTOP_UA,
            false,
        )?;
        parse_novel(id, &html)
    }

    pub fn fetch_cover(&self, url: &str) -> Option<Vec<u8>> {
        let mut r = self
            .http
            .get(url)
            .header("User-Agent", DESKTOP_UA)
            .call()
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        r.body_mut()
            .as_reader()
            .take(COVER_LIMIT)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() > 1024).then_some(bytes)
    }

    pub fn fetch_free_chapter(&self, novel: &str, number: u32) -> Fetch {
        let html = match self.fetch_text(
            &format!("https://m.jjwxc.net/book2/{novel}/{number}"),
            &self.user_agent,
            true,
        ) {
            Ok(h) => h,
            Err(e) => return Fetch::Failed(e),
        };
        match parse_free_chapter_html(&html) {
            FreeChapterPage::RateLimited => Fetch::RateLimited,
            FreeChapterPage::Locked { sign_in } => Fetch::Locked { sign_in },
            FreeChapterPage::Failed(msg) => Fetch::Failed(msg),
            FreeChapterPage::Story {
                story_html,
                note_html,
                font,
            } => self.decode(&story_html, &note_html, font.as_deref()),
        }
    }

    pub fn decode(&self, story_html: &str, note_html_str: &str, font: Option<&str>) -> Fetch {
        let raw = html_lines(story_html);
        if raw.is_empty() {
            return Fetch::Failed("empty chapter".into());
        }
        let raw_note = html_lines(note_html_str);
        let pua: HashSet<char> = raw
            .iter()
            .chain(&raw_note)
            .flat_map(|l| l.chars())
            .filter(|c| is_pua(*c))
            .collect();
        let map = match font {
            Some(f) if !pua.is_empty() => match self.decoder.decode_font(f, &pua, &self.user_agent)
            {
                Ok(m) => m,
                Err(e) => return Fetch::Failed(format!("font {f}: {e}")),
            },
            _ => Default::default(),
        };
        let text = match core::clean_chapter_html(story_html, note_html_str, &map) {
            Ok(t) => t,
            Err(e) => return Fetch::Failed(e),
        };
        let left = text
            .lines
            .iter()
            .chain(&text.note)
            .flat_map(|l| l.chars())
            .filter(|c| is_pua(*c))
            .count();
        if left > 0 {
            eprintln!("JJWXC: chapter kept {left} undecoded glyphs ({font:?})");
        }
        Fetch::Ok(text)
    }

    pub fn check_signed_in(&self) -> Result<bool, String> {
        let cookies = self.jar.header();
        if cookies.is_empty() {
            return Ok(false);
        }
        let mut target = "https://m.jjwxc.net/my".to_owned();
        for _ in 0..4 {
            let mut r = self
                .http
                .get(&target)
                .header("User-Agent", &self.user_agent)
                .header("Cookie", &cookies)
                .call()
                .map_err(|e| e.to_string())?;
            let code = r.status().as_u16();
            if (300..400).contains(&code) {
                let to = r
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if to.is_empty() || to.contains("/login") || to.contains("login.php") {
                    return Ok(false);
                }
                target = resolve_redirect_url(&target, to).replacen("http://", "https://", 1);
                continue;
            }
            if !(200..300).contains(&code) {
                return Err(format!("JJWXC answered HTTP {code}"));
            }
            let utf8 = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.to_ascii_lowercase().contains("utf-8"));
            let body = read_limited(&mut r, PAGE_LIMIT)?;
            let enc = if utf8 {
                encoding_rs::UTF_8
            } else {
                encoding_rs::GB18030
            };
            let (text, _, _) = enc.decode(&body);
            return Ok(!text.contains("id=\"loginname\""));
        }
        Ok(false)
    }

    fn fetch_text(&self, url: &str, agent: &str, cookies: bool) -> Result<String, String> {
        let mut target = url.to_owned();
        for _ in 0..5 {
            let mut req = self
                .http
                .get(&target)
                .header("User-Agent", agent)
                .header("Referer", "https://m.jjwxc.net/");
            let jar = self.jar.header();
            if cookies && !jar.is_empty() {
                req = req.header("Cookie", &jar);
            }
            let mut r = req.call().map_err(|e| e.to_string())?;
            let code = r.status().as_u16();
            if (300..400).contains(&code) {
                let next = r
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or("JJWXC redirect without a target")?;
                target = resolve_redirect_url(&target, next).replacen("http://", "https://", 1);
                continue;
            }
            if !(200..300).contains(&code) {
                return Err(format!("JJWXC answered HTTP {code}"));
            }
            let utf8 = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.to_ascii_lowercase().contains("utf-8"));
            let bytes = read_limited(&mut r, PAGE_LIMIT)?;
            let enc = if utf8 {
                encoding_rs::UTF_8
            } else {
                encoding_rs::GB18030
            };
            return Ok(enc.decode(&bytes).0.into_owned());
        }
        Err("Too many redirects from JJWXC".into())
    }
}

fn read_limited(r: &mut ureq::http::Response<ureq::Body>, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    r.body_mut()
        .as_reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_jar_is_signed_out_without_network() {
        let c = Client::new(DESKTOP_UA.into(), Jar::default(), std::env::temp_dir());
        assert_eq!(c.check_signed_in(), Ok(false));
    }
}

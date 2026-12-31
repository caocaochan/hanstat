//! Talking to Gongzicp (长佩文学) over plain HTTP on desktop: novel info,
//! chapter lists, chapter info, covers, and sign-in checks. Pure JSON parsing,
//! AES-128-CBC decryption, and EPUB 3 building live in
//! [`hanstat_media::catalogues::gongzicp`].

use hanstat_media::catalogues::gongzicp as core;
pub use hanstat_media::catalogues::gongzicp::{
    AUTH_BASIC, AUTH_PROBE_JS, Built, CAPTCHA_PROBE_JS, COVER_LIMIT, Chapter, ChapterInfo,
    ChapterResponse, DESKTOP_UA, HOME_URL, Heading, LOGIN_URL, Novel, NovelMeta, PAGE_LIMIT,
    POLL_API_FETCH_JS, Text, TextMoves, chapter_id, file_name, heading_of, parse_chapter_info,
    parse_chapter_list, parse_novel_id, parse_novel_info, parse_user_info, start_api_fetch_js,
    text_moves, write_epub,
};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Auth {
    inner: Arc<Mutex<AuthState>>,
}

#[derive(Clone, Default)]
struct AuthState {
    token: String,
    cookies: BTreeMap<String, String>,
}

impl Auth {
    pub fn new(token: String, cookies: BTreeMap<String, String>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(AuthState { token, cookies })),
        }
    }

    pub fn set(&self, token: String, cookies: BTreeMap<String, String>) {
        let mut g = self.inner.lock().unwrap();
        g.token = token;
        g.cookies = cookies;
    }

    pub fn token(&self) -> String {
        self.inner.lock().unwrap().token.clone()
    }

    pub fn cookie_header(&self) -> String {
        self.inner
            .lock()
            .unwrap()
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

pub struct Client {
    http: ureq::Agent,
    pub user_agent: String,
    pub auth: Auth,
}

impl Client {
    pub fn new(user_agent: String, auth: Auth) -> Client {
        let http = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(40)))
            .build()
            .new_agent();
        Client {
            http,
            user_agent,
            auth,
        }
    }

    pub fn check_signed_in(&self) -> Result<Option<String>, String> {
        let token = self.auth.token();
        let cookies = self.auth.cookie_header();
        if token.is_empty() && cookies.is_empty() {
            return Ok(None);
        }
        let body = self.get_json(
            "https://www.gongzicp.com/webapi/user/getUserInfo",
            "https://www.gongzicp.com/",
        )?;
        core::parse_user_info(&body)
    }

    pub fn fetch_novel(&self, id: &str) -> Result<Novel, String> {
        let referer = format!("https://www.gongzicp.com/novel-{id}.html");
        let info_body = self.get_json(
            &format!("https://www.gongzicp.com/webapi/novel/novelInfo?id={id}"),
            &referer,
        )?;
        let meta = core::parse_novel_info(id, &info_body)?;
        let list_body = self.get_json(
            &format!(
                "https://www.gongzicp.com/webapi/novel/chapterGetList?nid={}",
                meta.id
            ),
            &referer,
        )?;
        let chapters = core::parse_chapter_list(&list_body, meta.page_view_status)?;
        Ok(Novel {
            id: meta.id,
            title: meta.title,
            author: meta.author,
            cover_url: meta.cover_url,
            tagline: meta.tagline,
            intro: meta.intro,
            tags: meta.tags,
            status: meta.status,
            page_view_status: meta.page_view_status,
            chapters,
        })
    }

    pub fn fetch_chapter(&self, cid: u64) -> ChapterResponse {
        let referer = format!("https://www.gongzicp.com/read-{cid}.html");
        match self.get_json(
            &format!("https://www.gongzicp.com/webapi/novel/chapterGetInfo?cid={cid}&server=0"),
            &referer,
        ) {
            Ok(body) => core::parse_chapter_info(&body),
            Err(e) => ChapterResponse::Failed(e),
        }
    }

    pub fn fetch_cover(&self, url: &str) -> Option<Vec<u8>> {
        let mut r = self
            .http
            .get(url)
            .header("User-Agent", DESKTOP_UA)
            .header("Referer", "https://www.gongzicp.com/")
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

    fn get_json(&self, url: &str, referer: &str) -> Result<String, String> {
        let mut req = self
            .http
            .get(url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json, text/plain, */*")
            .header("Client", "pc")
            .header("Lang", "cn")
            .header("Authorization", AUTH_BASIC)
            .header("Referer", referer);
        let token = self.auth.token();
        if !token.is_empty() {
            req = req.header("Token", &token).header("token", &token);
        }
        let cookies = self.auth.cookie_header();
        if !cookies.is_empty() {
            req = req.header("Cookie", &cookies);
        }
        let mut r = req.call().map_err(|e| e.to_string())?;
        let code = r.status().as_u16();
        if !(200..300).contains(&code) {
            return Err(format!("Gongzicp answered HTTP {code}"));
        }
        let mut bytes = Vec::new();
        r.body_mut()
            .as_reader()
            .take(PAGE_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_auth_is_signed_out_without_network() {
        let c = Client::new(DESKTOP_UA.into(), Auth::default());
        assert_eq!(c.check_signed_in(), Ok(None));
    }
}

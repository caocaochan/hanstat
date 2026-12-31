//! Talking to Myrics (米國度, `myrics.com`) over plain HTTPS on desktop:
//! native Email + Password sign-in (`POST /complete/email/`), session checks,
//! novel metadata, paginated chapter menus, chapter text fetching (with a hard
//! guard against requesting unbought paid chapters), and cover downloads.
//!
//! Pure JSON/HTML parsing and deterministic EPUB 3 building live in
//! [`hanstat_media::catalogues::myrics`].

use hanstat_media::catalogues::myrics as core;
pub use hanstat_media::catalogues::myrics::{
    BASE_URL, Built, COVER_LIMIT, CSRF_COOKIE, Chapter, ChapterInfo, ChapterResponse, DESKTOP_UA,
    Heading, LANG_COOKIE, LOGIN_SUBMIT_URL, LOGIN_URL, MenuPage, Novel, NovelMeta,
    ORIGINAL_SCRIPT_LANG, PAGE_LIMIT, SESSION_COOKIE, Text, TextMoves, chapter_id,
    extract_csrf_token, file_name, finalize_chapters, heading_of, is_login_page,
    parse_chapter_html, parse_login_error, parse_menu_page, parse_mobile_chapter_json,
    parse_novel_detail, parse_novel_id, parse_pasted_cookies, text_moves, write_epub,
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
    cookies: BTreeMap<String, String>,
    csrf_token: String,
}

impl Auth {
    pub fn new(cookies: BTreeMap<String, String>) -> Self {
        let csrf_token = cookies.get(CSRF_COOKIE).cloned().unwrap_or_default();
        Self {
            inner: Arc::new(Mutex::new(AuthState {
                cookies,
                csrf_token,
            })),
        }
    }

    pub fn cookies(&self) -> BTreeMap<String, String> {
        self.inner.lock().unwrap().cookies.clone()
    }

    pub fn has_session(&self) -> bool {
        self.inner
            .lock()
            .unwrap()
            .cookies
            .get(SESSION_COOKIE)
            .is_some_and(|v| !v.is_empty())
    }

    pub fn csrf_token(&self) -> String {
        let g = self.inner.lock().unwrap();
        if !g.csrf_token.is_empty() {
            g.csrf_token.clone()
        } else {
            g.cookies.get(CSRF_COOKIE).cloned().unwrap_or_default()
        }
    }

    pub fn set_csrf_token(&self, token: String) {
        if !token.is_empty() {
            self.inner.lock().unwrap().csrf_token = token;
        }
    }

    pub fn cookie_header(&self) -> String {
        let mut merged = self.inner.lock().unwrap().cookies.clone();
        // Always request `zh-hant` so Myrics returns each novel in its original
        // script instead of server-side converting Traditional -> Simplified.
        merged.insert(LANG_COOKIE.to_owned(), ORIGINAL_SCRIPT_LANG.to_owned());
        merged
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn absorb(&self, resp: &ureq::http::Response<ureq::Body>) {
        let mut g = self.inner.lock().unwrap();
        for v in resp.headers().get_all("set-cookie") {
            let Ok(v) = v.to_str() else { continue };
            let first = v.split(';').next().unwrap_or("");
            let Some((k, val)) = first.split_once('=') else {
                continue;
            };
            let (k, val) = (k.trim(), val.trim());
            if k.eq_ignore_ascii_case(LANG_COOKIE) {
                continue;
            }
            let lower = v.to_ascii_lowercase();
            let expired = lower.contains("max-age=0") || lower.contains("expires=thu, 01 jan 1970");
            if val.is_empty() || expired {
                g.cookies.remove(k);
            } else if !k.is_empty() {
                g.cookies.insert(k.to_owned(), val.to_owned());
            }
        }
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
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(0)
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

    /// Sign in with Email + Password via `POST /complete/email/`.
    /// The password is sent once over HTTPS and never retained; returns the
    /// live cookie map (`sessionid`, `csrftoken`, …).
    pub fn sign_in_email(
        &self,
        email: &str,
        password: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        let email = email.trim();
        if email.is_empty() || password.is_empty() {
            return Err("Enter both your Myrics email and password.".to_owned());
        }
        // 1. Seed csrftoken cookie + <meta name="csrf-token"> from /login.
        let (st, _, login_html) = self.get_page(LOGIN_URL, BASE_URL)?;
        if !(200..300).contains(&st) {
            return Err(format!("Myrics login page answered HTTP {st}"));
        }
        let csrf = extract_csrf_token(&login_html).unwrap_or_else(|| self.auth.csrf_token());
        self.auth.set_csrf_token(csrf.clone());

        // 2. Submit form POST to /complete/email/.
        let form = encode_form(&[
            ("email", email),
            ("password", password),
            ("csrfmiddlewaretoken", &csrf),
        ]);
        let (status, final_url, body) = self.post_form(LOGIN_SUBMIT_URL, &form, LOGIN_URL)?;
        if !(200..300).contains(&status) {
            return Err(format!("Myrics sign-in answered HTTP {status}"));
        }
        if is_login_page(&final_url, &body) {
            let reason = parse_login_error(&body)
                .unwrap_or_else(|| "Sign-in failed — check your email and password.".to_owned());
            return Err(reason);
        }
        if !self.auth.has_session() {
            return Err(
                "Myrics did not return a login session. Check your credentials.".to_owned(),
            );
        }
        Ok(self.auth.cookies())
    }

    /// Check whether the current cookies correspond to a signed-in session.
    pub fn check_signed_in(&self) -> Result<bool, String> {
        if !self.auth.has_session() {
            return Ok(false);
        }
        // `/novels/4384/buychapters` requires authentication and 302-redirects to
        // `/login` when signed out.
        let probe_url = format!("{BASE_URL}/novels/4384/buychapters");
        let (status, final_url, body) = self.get_page(&probe_url, BASE_URL)?;
        if is_login_page(&final_url, &body) {
            return Ok(false);
        }
        if (200..300).contains(&status) {
            return Ok(true);
        }
        // Fallback: inspect homepage navbar if the probe route ever changes.
        let (st2, url2, home) = self.get_page(BASE_URL, BASE_URL)?;
        if !(200..300).contains(&st2) {
            return Err(format!("Myrics answered HTTP {st2}"));
        }
        if is_login_page(&url2, &home) {
            return Ok(false);
        }
        Ok(core::page_looks_signed_in(&home))
    }

    /// Look up a novel's metadata, author, and full paginated chapter list.
    pub fn fetch_novel(
        &self,
        id: &str,
        mut on_page: impl FnMut(u32, u32),
    ) -> Result<Novel, String> {
        let referer = format!("{BASE_URL}/novels/{id}");
        self.ensure_csrf(&referer)?;

        let detail_json =
            self.post_json(&format!("/authors/api_novel_detailed/{id}"), "{}", &referer)?;
        let author_json = self
            .post_json(&format!("/novels/api_author_detailed/{id}"), "{}", &referer)
            .ok();
        let meta = parse_novel_detail(id, &detail_json, author_json.as_deref())?;

        let nid_num: u64 = meta
            .id
            .parse()
            .map_err(|_| format!("Invalid Myrics novel ID '{}'", meta.id))?;
        let first_body = format!(r#"{{"id":{nid_num},"sort":"asc","page":1}}"#);
        let first_json = self.post_json("/novels/menu", &first_body, &referer)?;
        let first = parse_menu_page(&first_json)?;
        let total_pages = first.total_page;
        on_page(1, total_pages);

        let mut all = first.chapters;
        for page in 2..=total_pages {
            std::thread::sleep(Duration::from_millis(120));
            let req_body = format!(r#"{{"id":{nid_num},"sort":"asc","page":{page}}}"#);
            let page_json = self.post_json("/novels/menu", &req_body, &referer)?;
            let parsed = parse_menu_page(&page_json)?;
            all.extend(parsed.chapters);
            on_page(page, total_pages);
        }

        let chapters = finalize_chapters(all)?;
        Ok(Novel {
            id: meta.id,
            title: meta.title,
            author: meta.author,
            cover_url: meta.cover_url,
            tagline: meta.tagline,
            intro: meta.intro,
            tags: meta.tags,
            status: meta.status,
            has_coin_chapter: meta.has_coin_chapter,
            chapters,
        })
    }

    /// Fetch a single chapter's text.
    ///
    /// **Auto-purchase safety guard**: refuses to make ANY network request if
    /// `!ch.owned` so subscribed novels can never accidentally spend Rice Coins.
    pub fn fetch_chapter(&self, ch: &ChapterInfo) -> ChapterResponse {
        if !ch.owned {
            return ChapterResponse::Unbought;
        }
        let referer = format!("{BASE_URL}/chapters/{}", ch.cid);
        if let Err(e) = self.ensure_csrf(&format!("{BASE_URL}/")) {
            return ChapterResponse::Failed(e);
        }
        let payload = format!(r#"{{"id":{}}}"#, ch.cid);
        match self.post_json("/chapters/api_mobile_chapter_content", &payload, &referer) {
            Ok(body) => match parse_mobile_chapter_json(&body, ch.adult) {
                ChapterResponse::Failed(err) => {
                    // Fallback to SSR HTML (still safe because `ch.owned` is guaranteed true).
                    match self.get_page(&referer, BASE_URL) {
                        Ok((st, final_url, html)) if (200..300).contains(&st) => {
                            let parsed = parse_chapter_html(&final_url, &html, ch.adult);
                            if matches!(parsed, ChapterResponse::Failed(_)) {
                                ChapterResponse::Failed(err)
                            } else {
                                parsed
                            }
                        }
                        _ => ChapterResponse::Failed(err),
                    }
                }
                other => other,
            },
            Err(e) => ChapterResponse::Failed(e),
        }
    }

    pub fn fetch_cover(&self, url: &str) -> Option<Vec<u8>> {
        let mut r = self
            .http
            .get(url)
            .header("User-Agent", DESKTOP_UA)
            .header("Referer", &format!("{BASE_URL}/"))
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
        (bytes.len() > 256).then_some(bytes)
    }

    fn ensure_csrf(&self, seed_url: &str) -> Result<(), String> {
        let has_cookie = self.auth.cookies().contains_key(CSRF_COOKIE);
        if has_cookie && !self.auth.csrf_token().is_empty() {
            return Ok(());
        }
        let (_, _, html) = self.get_page(seed_url, BASE_URL)?;
        if let Some(tok) = extract_csrf_token(&html) {
            self.auth.set_csrf_token(tok);
        }
        Ok(())
    }

    fn post_json(&self, path: &str, body_json: &str, referer: &str) -> Result<String, String> {
        let url = absolute_myrics_url(path);
        for attempt in 0..2 {
            let csrf = self.auth.csrf_token();
            let mut req = self
                .http
                .post(&url)
                .header("User-Agent", &self.user_agent)
                .header("Accept", "application/json")
                .header("Accept-Language", "zh-Hant,zh-TW;q=0.9,zh;q=0.8")
                .header("Content-Type", "application/json")
                .header("Origin", BASE_URL)
                .header("Referer", referer);
            if !csrf.is_empty() {
                req = req.header("X-CSRFToken", &csrf);
            }
            let cookie = self.auth.cookie_header();
            if !cookie.is_empty() {
                req = req.header("Cookie", &cookie);
            }
            let mut r = req.send(body_json).map_err(|e| e.to_string())?;
            self.auth.absorb(&r);
            let code = r.status().as_u16();
            if code == 403 && attempt == 0 {
                // CSRF token may have rotated; re-seed once and retry.
                let (_, _, html) = self.get_page(referer, BASE_URL)?;
                if let Some(tok) = extract_csrf_token(&html) {
                    self.auth.set_csrf_token(tok);
                }
                continue;
            }
            if !(200..300).contains(&code) {
                return Err(format!("Myrics answered HTTP {code}"));
            }
            let mut bytes = Vec::new();
            r.body_mut()
                .as_reader()
                .take(PAGE_LIMIT)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        Err("Myrics rejected CSRF token".to_owned())
    }

    fn post_form(
        &self,
        url: &str,
        form_body: &str,
        referer: &str,
    ) -> Result<(u16, String, String), String> {
        let mut req = self
            .http
            .post(url)
            .header("User-Agent", &self.user_agent)
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Origin", BASE_URL)
            .header("Referer", referer);
        let cookie = self.auth.cookie_header();
        if !cookie.is_empty() {
            req = req.header("Cookie", &cookie);
        }
        let mut r = req.send(form_body).map_err(|e| e.to_string())?;
        self.auth.absorb(&r);
        let status = r.status().as_u16();
        if (300..400).contains(&status)
            && let Some(loc) = r.headers().get("location").and_then(|v| v.to_str().ok())
        {
            let next = resolve_myrics_redirect(url, loc)?;
            return self.get_page(&next, url);
        }
        let mut bytes = Vec::new();
        r.body_mut()
            .as_reader()
            .take(PAGE_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok((
            status,
            url.to_owned(),
            String::from_utf8_lossy(&bytes).into_owned(),
        ))
    }

    fn get_page(&self, start_url: &str, referer: &str) -> Result<(u16, String, String), String> {
        let mut url = start_url.to_owned();
        let mut cur_ref = referer.to_owned();
        for _ in 0..6 {
            let mut req = self
                .http
                .get(&url)
                .header("User-Agent", &self.user_agent)
                .header(
                    "Accept",
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                )
                .header("Accept-Language", "zh-Hant,zh-TW;q=0.9,zh;q=0.8")
                .header("Referer", &cur_ref);
            let cookie = self.auth.cookie_header();
            if !cookie.is_empty() {
                req = req.header("Cookie", &cookie);
            }
            let mut r = req.call().map_err(|e| e.to_string())?;
            self.auth.absorb(&r);
            let status = r.status().as_u16();
            if (300..400).contains(&status)
                && let Some(loc) = r.headers().get("location").and_then(|v| v.to_str().ok())
            {
                let next = resolve_myrics_redirect(&url, loc)?;
                cur_ref = url;
                url = next;
                continue;
            }
            let mut bytes = Vec::new();
            r.body_mut()
                .as_reader()
                .take(PAGE_LIMIT)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            return Ok((status, url, String::from_utf8_lossy(&bytes).into_owned()));
        }
        Err(format!("Myrics redirected too often ({url})"))
    }
}

fn absolute_myrics_url(path: &str) -> String {
    if path.starts_with("https://") {
        path.to_owned()
    } else if path.starts_with('/') {
        format!("{BASE_URL}{path}")
    } else {
        format!("{BASE_URL}/{path}")
    }
}

fn resolve_myrics_redirect(base: &str, loc: &str) -> Result<String, String> {
    let resolved = hanstat_media::catalogues::jjwxc::resolve_redirect_url(base, loc);
    let rest = resolved
        .strip_prefix("https://")
        .or_else(|| resolved.strip_prefix("http://"))
        .ok_or_else(|| format!("Unexpected redirect URL: {resolved}"))?;
    let host = rest.split('/').next().unwrap_or("").to_ascii_lowercase();
    let allowed = core::KNOWN_HOSTS
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")));
    if !allowed {
        return Err(format!("Blocked redirect outside Myrics: {host}"));
    }
    Ok(resolved.replacen("http://", "https://", 1))
}

fn encode_form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", form_escape(k), form_escape(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn form_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_auth_is_signed_out_without_network() {
        let c = Client::new(DESKTOP_UA.into(), Auth::default());
        assert_eq!(c.check_signed_in(), Ok(false));
    }

    #[test]
    fn unbought_chapter_never_touches_network() {
        let c = Client::new(DESKTOP_UA.into(), Auth::default());
        let unbought = ChapterInfo {
            cid: 133162,
            order: 28,
            ordinal: 28,
            part: 1,
            name: "思念".into(),
            words: 2754,
            coin_type: 1,
            coin: 3,
            vip: true,
            owned: false,
            adult: false,
            available: true,
        };
        assert_eq!(c.fetch_chapter(&unbought), ChapterResponse::Unbought);
    }

    #[test]
    fn form_encoding_escapes_special_chars() {
        let encoded = encode_form(&[("email", "a+b@example.com"), ("password", "p&w=1 2")]);
        assert_eq!(encoded, "email=a%2Bb%40example.com&password=p%26w%3D1+2");
    }

    #[test]
    fn redirect_guard_blocks_external_hosts() {
        assert_eq!(
            resolve_myrics_redirect("https://www.myrics.com/login", "/").unwrap(),
            "https://www.myrics.com/"
        );
        assert!(
            resolve_myrics_redirect("https://www.myrics.com/login", "https://evil.example/")
                .is_err()
        );
    }

    #[test]
    fn cookie_header_always_pins_original_script_language() {
        let mut cookies = BTreeMap::new();
        cookies.insert("sessionid".into(), "sess123".into());
        cookies.insert("django_language".into(), "zh-hans".into());
        let auth = Auth::new(cookies);
        let hdr = auth.cookie_header();
        assert!(hdr.contains("django_language=zh-hant"), "got {hdr}");
        assert!(!hdr.contains("zh-hans"), "got {hdr}");
    }
}

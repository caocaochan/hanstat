//! Talking to duchinese.net: the catalogue, a story's chapters, a chapter's
//! text, cover images, and signing in.
//!
//! Signing in is the site's own form (`/accounts/sign_in`, Rails/Devise):
//! the password goes to duchinese.net once and is never kept; what is kept
//! is the session cookie it hands back ([`Session`], saved encrypted by the
//! window). Cookies are handled here, by hand, since ureq's cookie store is
//! a crate feature this build doesn't have (a new feature would change the
//! analysis fingerprint and re-analyse every Library).
//!
//! Requests are spaced out ([`GAP`], more for what nobody waits on:
//! [`BACKGROUND_GAP`]) so that fetching a whole story doesn't hammer the
//! site. When it refuses them ([`Error::Blocked`]), it is left alone for a
//! while. The catalogue comes from hanstat's own repository
//! ([`Client::published_catalogue`]), not from the site.

use super::data::{ArticleListing, Course, Lesson};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const BASE: &str = "https://duchinese.net";
/// Where chapter texts, audio and images are served from.
const STATIC: &str = "https://static.duchinese.net/";
/// The least time between two requests the user waits on.
const GAP: Duration = Duration::from_millis(400);
/// The least time between any request and one in the background, plus up to
/// [`BACKGROUND_SPREAD`] so that they don't come as a steady beat.
const BACKGROUND_GAP: Duration = Duration::from_millis(2000);
const BACKGROUND_SPREAD: Duration = Duration::from_millis(1000);
/// How long the site is left alone when it refuses without saying for how long.
const HOLD: Duration = Duration::from_secs(15 * 60);
/// A longer wait than this asked for by the site isn't taken literally.
const HOLD_MOST: Duration = Duration::from_secs(24 * 3600);
/// The list of stories, courses and articles, published by
/// `.github/workflows/duchinese-catalogue.yml`.
const PUBLISHED: &str =
    "https://raw.githubusercontent.com/caocaochan/hanstat/duchinese-catalogue/catalogue.json";
const USER_AGENT: &str = concat!("hanstat/", env!("CARGO_PKG_VERSION"));
/// The catalogue's two kinds of series. (`article_collections` is a subset
/// of `courses`.)
pub const CATEGORIES: [&str; 2] = ["short_stories", "courses"];
/// Pages of a catalogue listing followed at most.
const MAX_PAGES: usize = 40;
pub const ARTICLES: &str = "/lessons.json?only_articles=true&order=rank";
const ACCEPT: &str = "application/json, text/html;q=0.9, */*;q=0.5";

/// What the window keeps of a sign-in, encrypted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// `name=value` pairs, as sent back in `Cookie`.
    pub cookies: BTreeMap<String, String>,
    /// The email signed in with, shown in the window (empty when pasted).
    pub email: String,
}

impl Session {
    /// From what a browser's developer tools show: `a=b; c=d`, or one
    /// value alone, taken as the session cookie.
    pub fn from_pasted(s: &str) -> Option<Session> {
        let s = s.trim().trim_start_matches("Cookie:").trim();
        let mut cookies = BTreeMap::new();
        for part in s.split(';') {
            let part = part.trim();
            if let Some((k, v)) = part.split_once('=') {
                let (k, v) = (k.trim(), v.trim());
                if !k.is_empty() && !v.is_empty() && !k.contains(char::is_whitespace) {
                    cookies.insert(k.to_owned(), v.to_owned());
                }
            }
        }
        if cookies.is_empty() && !s.is_empty() && !s.contains(char::is_whitespace) {
            cookies.insert(SESSION_COOKIE.to_owned(), s.to_owned());
        }
        (!cookies.is_empty()).then_some(Session {
            cookies,
            email: String::new(),
        })
    }

    fn header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// The site's session cookie (seen 2026-11-23).
pub const SESSION_COOKIE: &str = "_reader-server_session";

#[derive(Debug)]
pub enum Error {
    /// The integration was turned off.
    Stopped,
    /// No network, or the site didn't answer.
    Offline(String),
    /// Signed in no longer (or never): the site asked for a sign-in.
    SignedOut,
    /// The site refuses requests: too many, or not from here.
    Blocked {
        status: u16,
        /// How long it is left alone.
        wait: Duration,
    },
    /// Anything else, said as is.
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Stopped => f.write_str("DuChinese was turned off"),
            Error::Offline(e) => write!(f, "DuChinese can't be reached ({e})"),
            Error::SignedOut => write!(f, "Your DuChinese session expired: sign in again"),
            Error::Blocked { status, wait } => {
                let minutes = wait.as_secs().div_ceil(60).max(1);
                let s = if minutes == 1 { "" } else { "s" };
                write!(
                    f,
                    "DuChinese refused the request ({status}): try again in {minutes} minute{s}"
                )
            }
            Error::Other(e) => f.write_str(e),
        }
    }
}

/// The site refused: leave it alone.
#[derive(Clone, Copy)]
struct Hold {
    status: u16,
    until: Instant,
    /// It asked for that itself (or said too many requests): nothing is sent,
    /// not even what the user asks for.
    all: bool,
}

/// One session with the site. Clones share it, and the spacing of requests.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    session: Arc<Mutex<Session>>,
    last: Arc<Mutex<Option<Instant>>>,
    hold: Arc<Mutex<Option<Hold>>>,
    stopped: Arc<AtomicBool>,
    background: bool,
}

impl Client {
    pub fn new(session: Session) -> Client {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            // Redirects are followed by hand, keeping the cookies they set.
            .max_redirects(0)
            .user_agent(USER_AGENT)
            .build()
            .into();
        Client {
            agent,
            session: Arc::new(Mutex::new(session)),
            last: Arc::default(),
            hold: Arc::default(),
            stopped: Arc::default(),
            background: false,
        }
    }

    /// The same session, for what nobody waits on: slower, and silent while
    /// the site refuses requests.
    pub fn background(&self) -> Client {
        Client {
            background: true,
            ..self.clone()
        }
    }

    pub fn session(&self) -> Session {
        self.session.lock().unwrap().clone()
    }

    pub fn set_session(&self, s: Session) {
        *self.session.lock().unwrap() = s;
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn check_running(&self) -> Result<(), Error> {
        if self.is_stopped() {
            return Err(Error::Stopped);
        }
        Ok(())
    }

    /// Wait so that requests are at least [`GAP`] apart ([`BACKGROUND_GAP`]
    /// in the background, giving way to others meanwhile).
    fn pace(&self) -> Result<(), Error> {
        let gap = if self.background {
            BACKGROUND_GAP + spread()
        } else {
            GAP
        };
        loop {
            self.check_running()?;
            let left = {
                let mut last = self.last.lock().unwrap();
                let left = last.map_or(Duration::ZERO, |t| gap.saturating_sub(t.elapsed()));
                if left.is_zero() {
                    *last = Some(Instant::now());
                    return Ok(());
                }
                left
            };
            std::thread::sleep(left);
        }
    }

    /// Whether the site is being left alone, for this client's requests.
    pub fn held(&self) -> Option<Error> {
        let hold = (*self.hold.lock().unwrap())?;
        let wait = hold.until.saturating_duration_since(Instant::now());
        if wait.is_zero() || !(hold.all || self.background) {
            return None;
        }
        Some(Error::Blocked {
            status: hold.status,
            wait,
        })
    }

    /// The user asks to try again: end a wait the site didn't ask for.
    pub fn release(&self) {
        let mut hold = self.hold.lock().unwrap();
        if hold.is_some_and(|h| !h.all) {
            *hold = None;
        }
    }

    /// Note a refusal, if `resp` is one.
    fn refused(&self, resp: &ureq::http::Response<ureq::Body>) -> Option<Error> {
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok());
        let status = resp.status().as_u16();
        let asked = header("retry-after").and_then(|v| retry_after(v, jiff::Timestamp::now()));
        if !is_refusal(status, asked.is_some(), header("server").unwrap_or("")) {
            return None;
        }
        let wait = asked.unwrap_or(HOLD).min(HOLD_MOST);
        *self.hold.lock().unwrap() = Some(Hold {
            status,
            until: Instant::now() + wait,
            all: asked.is_some() || status == 429,
        });
        Some(Error::Blocked { status, wait })
    }

    fn absorb(&self, resp: &ureq::http::Response<ureq::Body>) {
        let mut s = self.session.lock().unwrap();
        for v in resp.headers().get_all("set-cookie") {
            let Ok(v) = v.to_str() else { continue };
            let first = v.split(';').next().unwrap_or("");
            let Some((k, val)) = first.split_once('=') else {
                continue;
            };
            let (k, val) = (k.trim(), val.trim());
            let expired = v.to_ascii_lowercase().contains("max-age=0")
                || v.to_ascii_lowercase().contains("expires=thu, 01 jan 1970");
            if val.is_empty() || expired {
                s.cookies.remove(k);
            } else if !k.is_empty() {
                s.cookies.insert(k.to_owned(), val.to_owned());
            }
        }
    }

    /// GET `url` (a path on the site, or a full URL on it or the static
    /// host), following redirects on the site. Status and body.
    fn get(&self, url: &str, accept: &str) -> Result<(u16, Vec<u8>, String), Error> {
        let mut url = absolute(url)?;
        for _ in 0..5 {
            if let Some(e) = self.held() {
                return Err(e);
            }
            self.pace()?;
            let mut req = self.agent.get(&url);
            if on_site(&url) {
                let cookie = self.session.lock().unwrap().header();
                if !cookie.is_empty() {
                    req = req.header("Cookie", &cookie);
                }
                req = req.header("Accept", accept);
            }
            self.check_running()?;
            let mut resp = req.call().map_err(offline)?;
            self.check_running()?;
            if on_site(&url) {
                self.absorb(&resp);
            }
            let status = resp.status().as_u16();
            if (300..400).contains(&status)
                && let Some(loc) = resp.headers().get("location").and_then(|l| l.to_str().ok())
            {
                let next = absolute(loc)?;
                if next.contains("/accounts/sign_in") {
                    return Err(Error::SignedOut);
                }
                url = next;
                continue;
            }
            if let Some(e) = self.refused(&resp) {
                return Err(e);
            }
            let body = resp
                .body_mut()
                .with_config()
                .limit(50 << 20)
                .read_to_vec()
                .map_err(offline)?;
            self.check_running()?;
            return Ok((status, body, url));
        }
        Err(Error::Other(format!(
            "DuChinese redirected too often ({url})"
        )))
    }

    fn get_ok(&self, url: &str, accept: &str) -> Result<Vec<u8>, Error> {
        match self.get(url, accept)? {
            (200, body, _) => Ok(body),
            (401, _, _) => Err(Error::SignedOut),
            (s @ 500.., _, _) => Err(Error::Offline(format!("it answered {s}"))),
            (s, _, u) => Err(Error::Other(format!("DuChinese answered {s} for {u}"))),
        }
    }

    fn json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T, Error> {
        let body = self.get_ok(url, ACCEPT)?;
        serde_json::from_slice(&body).map_err(|e| {
            Error::Other(format!(
                "DuChinese sent something 夜读 can't read from {url} ({e})"
            ))
        })
    }

    /// Every series of `category` ([`CATEGORIES`]), following the pages.
    pub fn courses(&self, category: &str) -> Result<Vec<Course>, Error> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            courses: Vec<Course>,
            next_page_url: Option<String>,
        }
        let mut out = Vec::new();
        let mut url = Some(format!("/lessons/courses.json?category={category}"));
        for _ in 0..MAX_PAGES {
            let Some(u) = url.take() else { break };
            let page: Page = self.json(&u)?;
            out.extend(page.courses);
            url = page.next_page_url.filter(|u| !u.is_empty());
        }
        Ok(out)
    }

    /// The latest chapters released (they carry their series: ones too new
    /// for the catalogue's listings show up here).
    pub fn latest(&self) -> Result<Vec<Lesson>, Error> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            lessons: Vec<Lesson>,
        }
        Ok(self.json::<Page>("/lessons/latest.json")?.lessons)
    }

    pub fn article_page(&self, url: &str) -> Result<(Vec<Course>, Option<String>), Error> {
        #[derive(Deserialize)]
        struct Page {
            lessons: Vec<ArticleListing>,
            next_page_url: Option<String>,
        }
        let page: Page = self.json(url)?;
        let articles = page
            .lessons
            .into_iter()
            .filter_map(|row| row.into_course().transpose())
            .collect::<Result<_, _>>()
            .map_err(Error::Other)?;
        Ok((articles, page.next_page_url.filter(|u| !u.is_empty())))
    }

    /// A series' chapters, in reading order.
    pub fn lessons(&self, course: &Course) -> Result<Vec<Lesson>, Error> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            lessons: Vec<Lesson>,
        }
        if let Some(article) = &course.article {
            let page = self.get_ok(&course.lessons_url, "text/html")?;
            return Ok(vec![article_lesson(&page, &article.lesson_id)?]);
        }
        if !course.lessons_url.starts_with('/') {
            return Err(Error::Other(format!(
                "{} has no chapter list on DuChinese",
                course.title
            )));
        }
        let page: Page = self.json(&course.lessons_url)?;
        Ok(super::data::in_order(page.lessons))
    }

    /// A chapter's text file, or an image, from the static host.
    pub fn file(&self, url: &str) -> Result<Vec<u8>, Error> {
        if !url.starts_with(STATIC) {
            return Err(Error::Other(format!("not a DuChinese file: {url}")));
        }
        self.get_ok(url, ACCEPT)
    }

    /// Whether the session is signed in (`None`: the site couldn't tell).
    pub fn signed_in(&self) -> Result<bool, Error> {
        if self.session.lock().unwrap().cookies.is_empty() {
            return Ok(false);
        }
        match self.get("/flashcards/status.json", ACCEPT) {
            Ok((200, _, _)) => Ok(true),
            Ok((401, _, _)) | Err(Error::SignedOut) => Ok(false),
            Ok((s, _, _)) => Err(Error::Other(format!(
                "DuChinese answered {s} when asked who is signed in"
            ))),
            Err(e) => Err(e),
        }
    }

    /// Sign in with the site's form. On success the session holds the
    /// signed-in cookie.
    pub fn sign_in(&self, email: &str, password: &str) -> Result<(), Error> {
        let (status, page, _) = self.get("/accounts/sign_in", ACCEPT)?;
        if status != 200 {
            return Err(Error::Other(format!(
                "DuChinese's sign-in page answered {status}"
            )));
        }
        let page = String::from_utf8_lossy(&page);
        let token = form_token(&page).ok_or_else(|| {
            Error::Other("DuChinese's sign-in page has changed: 夜读 can't sign in".to_owned())
        })?;
        self.pace()?;
        let cookie = self.session.lock().unwrap().header();
        self.check_running()?;
        let resp = self
            .agent
            .post(format!("{BASE}/accounts/sign_in"))
            .header("Cookie", &cookie)
            .header("Origin", BASE)
            .header("Referer", format!("{BASE}/accounts/sign_in"))
            .send_form([
                ("authenticity_token", token.as_str()),
                ("account[email]", email.trim()),
                ("account[password]", password),
            ])
            .map_err(offline)?;
        self.absorb(&resp);
        let status = resp.status().as_u16();
        let to = resp
            .headers()
            .get("location")
            .and_then(|l| l.to_str().ok())
            .unwrap_or("");
        let accepted = (300..400).contains(&status) && !to.contains("/accounts/sign_in");
        if !accepted {
            return Err(Error::Other(match status {
                429 => "DuChinese refused for now (too many tries): wait a little".to_owned(),
                500.. => format!("DuChinese answered {status}: try again later"),
                _ => "DuChinese didn't accept that email and password".to_owned(),
            }));
        }
        if !self.signed_in()? {
            return Err(Error::Other(
                "DuChinese accepted the sign-in but doesn't show you signed in".to_owned(),
            ));
        }
        self.session.lock().unwrap().email = email.trim().to_owned();
        Ok(())
    }

    /// The published catalogue, as of when it was read from the site: one
    /// request to GitHub, with nothing of the session.
    pub fn published_catalogue(&self) -> Result<(u64, Vec<Course>), String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .user_agent(USER_AGENT)
            .build()
            .into();
        let check = || self.check_running().map_err(|e| e.to_string());
        check()?;
        let mut response = agent
            .get(PUBLISHED)
            .call()
            .map_err(|e| format!("The catalogue can't be fetched from GitHub ({e})"))?;
        check()?;
        let body = response
            .body_mut()
            .with_config()
            .limit(20 << 20)
            .read_to_vec()
            .map_err(|e| format!("The catalogue can't be fetched from GitHub ({e})"))?;
        check()?;
        parse_published(&body)
    }
}

fn parse_published(body: &[u8]) -> Result<(u64, Vec<Course>), String> {
    #[derive(Deserialize)]
    struct Published {
        format: u32,
        fetched: u64,
        courses: Vec<Course>,
        articles: Vec<ArticleListing>,
    }
    let p: Published = serde_json::from_slice(body)
        .map_err(|e| format!("夜读 can't read the catalogue on GitHub ({e})"))?;
    if p.format != 1 {
        return Err("The catalogue on GitHub needs a newer 夜读".to_owned());
    }
    let mut courses = p.courses;
    for a in p.articles {
        courses.extend(a.into_course()?);
    }
    Ok((p.fetched, courses))
}

/// Up to [`BACKGROUND_SPREAD`], different each time.
fn spread() -> Duration {
    use std::hash::{BuildHasher, Hasher};
    let n = std::hash::RandomState::new().build_hasher().finish();
    Duration::from_millis(n % BACKGROUND_SPREAD.as_millis() as u64)
}

/// Whether an answer means the site refuses requests. The static host also
/// answers 403 for a file that isn't there: S3 does, and a block would come
/// from what is in front of it.
fn is_refusal(status: u16, asked_to_wait: bool, server: &str) -> bool {
    match status {
        429 => true,
        403 => !server.eq_ignore_ascii_case("AmazonS3"),
        503 => asked_to_wait,
        _ => false,
    }
}

/// A `Retry-After` header: seconds, or a date.
fn retry_after(value: &str, now: jiff::Timestamp) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = jiff::fmt::rfc2822::parse(value).ok()?.timestamp();
    Some(Duration::from_secs(
        u64::try_from(at.as_second() - now.as_second()).unwrap_or(0),
    ))
}

/// The public reader bootstraps from a JSON object embedded in its HTML.
/// Decode only that object, including only the media links this session received.
fn article_lesson(page: &[u8], expected_id: &str) -> Result<Lesson, Error> {
    let missing = || {
        Error::Other(format!(
            "DuChinese's reader page is missing article {expected_id}"
        ))
    };
    let (_, json) = std::str::from_utf8(page)
        .ok()
        .and_then(|html| html.split_once("window.lesson = "))
        .ok_or_else(missing)?;
    let lesson = Lesson::deserialize(&mut serde_json::Deserializer::from_str(json))
        .map_err(|e| Error::Other(format!("Invalid DuChinese article {expected_id}: {e}")))?;
    if lesson.id != expected_id {
        return Err(missing());
    }
    Ok(lesson)
}

fn offline(e: ureq::Error) -> Error {
    match e {
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Io(_)
        | ureq::Error::Timeout(_) => Error::Offline(e.to_string()),
        e => Error::Other(format!("DuChinese can't be reached: {e}")),
    }
}

/// A path or URL as a URL on the site or its static host.
fn absolute(url: &str) -> Result<String, Error> {
    if url.starts_with('/') && !url.starts_with("//") {
        Ok(format!("{BASE}{url}"))
    } else if on_site(url) || url.starts_with(STATIC) {
        Ok(url.to_owned())
    } else {
        Err(Error::Other(format!(
            "DuChinese pointed outside its site ({url})"
        )))
    }
}

/// On duchinese.net itself (where the session cookie may go).
fn on_site(url: &str) -> bool {
    url.strip_prefix(BASE).is_some_and(|r| r.starts_with('/'))
}

/// The sign-in form's `authenticity_token`.
fn form_token(page: &str) -> Option<String> {
    let form = page
        .find("action=\"/accounts/sign_in\"")
        .map_or(page, |i| &page[i..]);
    let i = form.find("name=\"authenticity_token\"")?;
    // The input's attributes, on either side of its name.
    let start = form[..i].rfind('<')?;
    let end = i + form[i..].find('>')?;
    let tag = &form[start..end];
    let v = tag.find("value=\"")? + 7;
    let value = &tag[v..v + tag[v..].find('"')?];
    (!value.is_empty()).then(|| value.replace("&amp;", "&").replace("&#x2F;", "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_lesson_uses_the_selected_readers_media_links() {
        let page = br#"<script>
            window.lesson = {"id":"T039","crd_url":"https://static.duchinese.net/a.crd"};
            </script>"#;
        assert!(article_lesson(page, "T039").unwrap().readable());
        assert!(article_lesson(page, "39").is_err());
        assert!(
            !article_lesson(br#"window.lesson = {"id":39,"locked":true};"#, "39")
                .unwrap()
                .readable()
        );
    }

    #[test]
    fn refusals() {
        assert!(is_refusal(429, false, "nginx"));
        assert!(is_refusal(403, false, "CloudFront"));
        assert!(is_refusal(403, false, "nginx"));
        assert!(!is_refusal(403, false, "AmazonS3"), "a missing file");
        assert!(is_refusal(503, true, "nginx"));
        assert!(!is_refusal(503, false, "nginx"));
        assert!(!is_refusal(200, true, "nginx"));
        assert!(!is_refusal(401, false, "nginx"));
    }

    #[test]
    fn retry_after_is_seconds_or_a_date() {
        let now: jiff::Timestamp = "2026-11-30T12:00:00Z".parse().unwrap();
        assert_eq!(retry_after(" 120 ", now), Some(Duration::from_secs(120)));
        assert_eq!(
            retry_after("Mon, 30 Nov 2026 12:05:00 GMT", now),
            Some(Duration::from_secs(300))
        );
        assert_eq!(
            retry_after("Mon, 30 Nov 2026 11:00:00 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(retry_after("later", now), None);
    }

    #[test]
    fn a_hold_stops_the_background_or_everything() {
        let c = Client::new(Session::default());
        let bg = c.background();
        assert!(c.held().is_none() && bg.held().is_none());
        let hold = |all, until| {
            *c.hold.lock().unwrap() = Some(Hold {
                status: 403,
                until,
                all,
            });
        };
        let later = Instant::now() + Duration::from_secs(60);
        hold(false, later);
        assert!(c.held().is_none());
        assert!(matches!(
            bg.held(),
            Some(Error::Blocked { status: 403, .. })
        ));
        // Nothing is sent: a request would fail with no network too, but as
        // `Offline`.
        assert!(matches!(
            bg.get("/lessons/latest.json", ACCEPT),
            Err(Error::Blocked { .. })
        ));
        bg.release();
        assert!(bg.held().is_none());
        hold(true, later);
        assert!(c.held().is_some() && bg.held().is_some());
        c.release();
        assert!(c.held().is_some(), "the site asked for this wait");
        hold(true, Instant::now());
        assert!(c.held().is_none() && bg.held().is_none());
    }

    #[test]
    fn background_requests_are_further_apart() {
        for _ in 0..100 {
            assert!(spread() < BACKGROUND_SPREAD);
        }
        let c = Client::new(Session::default());
        let bg = c.background();
        bg.pace().unwrap();
        let t = Instant::now();
        c.pace().unwrap();
        assert!(t.elapsed() >= GAP - Duration::from_millis(50) && t.elapsed() < BACKGROUND_GAP);
        let t = Instant::now();
        bg.pace().unwrap();
        assert!(t.elapsed() >= BACKGROUND_GAP - Duration::from_millis(50));
    }

    #[test]
    fn stopping_the_client_blocks_requests_from_all_clones() {
        let client = Client::new(Session::default());
        let background = client.background();
        client.stop();
        assert!(matches!(background.latest(), Err(Error::Stopped)));
        assert!(matches!(client.sign_in("", ""), Err(Error::Stopped)));
        assert_eq!(
            client.published_catalogue().unwrap_err(),
            Error::Stopped.to_string()
        );
    }

    #[test]
    fn the_published_catalogue_parses() {
        let (fetched, c) = parse_published(
            r#"{"format":1,"fetched":1796043307,
                "courses":[{"id":148,"title":"Fan Li ","group":"short_stories","levels":["advanced"],
                  "lesson_count":24,"placeholder_count":0,
                  "lessons_url":"/lessons/courses/148-fan-li/lessons.json",
                  "medium_image_url":null,"release_at":"2026-05-11T07:00:00.000+02:00"}],
                "articles":[{"id":"T039","title":"Taishan Stone","free":true,"has_course":false,
                  "level":"advanced","canonical_url":"https://duchinese.net/lessons/T039-taishan-stone",
                  "medium_image_url":null,"release_at":null}]}"#
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(fetched, 1796043307);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].id, c[0].is_story()), (148, true));
        let a = c[1].article.as_ref().unwrap();
        assert_eq!((a.lesson_id.as_str(), a.free), ("T039", true));
        assert_eq!(c[1].lessons_url, "/lessons/T039-taishan-stone");
        assert!(
            parse_published(br#"{"format":2,"fetched":1,"courses":[],"articles":[]}"#).is_err()
        );
        assert!(parse_published(b"404: Not Found").is_err());
    }

    /// `cargo test --release --bin hanstat published_live -- --ignored --nocapture`
    #[test]
    #[ignore = "reads the published catalogue from GitHub"]
    fn published_live() {
        let (fetched, c) = Client::new(Session::default())
            .published_catalogue()
            .unwrap();
        let articles = c.iter().filter(|c| c.article.is_some()).count();
        println!(
            "{} series, {articles} articles, {fetched}",
            c.len() - articles
        );
        assert!(articles > 1000 && c.len() - articles > 100);
        assert!(c.iter().all(|c| c.lessons_url.starts_with("/lessons/")));
    }

    #[test]
    fn the_form_token_is_found() {
        let page = r#"<form action="/search"><input type="hidden" name="authenticity_token" value="wrong"></form>
            <form class="x" action="/accounts/sign_in" method="post">
            <input type="hidden" value="AbC+/1&amp;2" name="authenticity_token" autocomplete="off" />
            <input type="email" name="account[email]"></form>"#;
        assert_eq!(form_token(page).as_deref(), Some("AbC+/1&2"));
        assert_eq!(form_token("<html></html>"), None);
    }

    #[test]
    fn pasted_cookies() {
        let s = Session::from_pasted("Cookie: _reader-server_session=abc%3D; other=1").unwrap();
        assert_eq!(s.cookies["_reader-server_session"], "abc%3D");
        assert_eq!(s.cookies["other"], "1");
        assert_eq!(s.header(), "_reader-server_session=abc%3D; other=1");
        let s = Session::from_pasted("  justthevalue  ").unwrap();
        assert_eq!(s.cookies[SESSION_COOKIE], "justthevalue");
        assert!(Session::from_pasted("   ").is_none());
        assert!(Session::from_pasted("two words").is_none());
    }

    #[test]
    fn only_the_site_is_fetched() {
        assert_eq!(
            absolute("/lessons/latest.json").unwrap(),
            "https://duchinese.net/lessons/latest.json"
        );
        assert!(absolute("https://static.duchinese.net/documents/1/x.crd").is_ok());
        assert!(absolute("https://evil.example/x").is_err());
        assert!(absolute("//evil.example/x").is_err());
        assert!(absolute("https://duchinese.net.evil.example/x").is_err());
        assert!(on_site("https://duchinese.net/x") && !on_site("https://duchinese.netx/"));
    }
}

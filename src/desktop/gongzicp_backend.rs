//! Desktop background workers for Gongzicp (长佩文学): encrypted session
//! storage (`Yedu/Gongzicp`), WebView sign-in (supporting WeChat QR, App QR,
//! and email/phone login), novel/TOC lookup, paced chapter downloading with
//! interactive Aliyun Captcha recovery, and in-place EPUB 3 rebuilds.

use hanstat::gongzicp_core::client as cp_client;
use hanstat::gongzicp_core::store::{self as cp_store, BookState, Store};
use hanstat::jjwxc_core::web::{Site, Web};
use hanstat::secret::Slot;
use hanstat_media::catalogues::gongzicp as cp_data;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CP_SESSION_SLOT: Slot = Slot {
    what: "Gongzicp session",
    target: "Yedu/Gongzicp",
    file: "gongzicp.session",
    entropy: b"hanstat gongzicp session",
    service: "hanstat: Gongzicp",
    account: "gongzicp-session",
    purpose: "gongzicp-session",
    label: "hanstat: Gongzicp session",
};

static CP_WEBVIEW_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedCpSession {
    #[serde(default)]
    saved_at: u64,
    #[serde(default)]
    token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    cookies: BTreeMap<String, String>,
    #[serde(default)]
    nickname: String,
}

#[derive(Clone, Debug)]
pub struct GongzicpNovelPreview {
    pub id: String,
    pub title: String,
    pub author: String,
    pub free_count: usize,
    pub owned_vip_count: usize,
    pub unbought_vip_count: usize,
    pub novel: cp_client::Novel,
    pub saved_chapters: Vec<u64>,
    pub saved: Option<BookState>,
}

/// The library book an updated Gongzicp EPUB replaced: its old id, where each
/// old spine item sits in the new book, and how each chapter's text moved.
#[derive(Clone, Debug)]
pub struct GongzicpReplaced {
    pub id: String,
    pub spine: Vec<u32>,
    pub moves: BTreeMap<u32, cp_data::TextMoves>,
}

#[derive(Clone, Debug)]
pub struct GongzicpDownloadOutcome {
    pub path: Option<PathBuf>,
    pub book_id: Option<String>,
    pub before: Option<GongzicpReplaced>,
    pub message: String,
    pub problem: bool,
    pub signed_out: bool,
}

fn webview_profile() -> PathBuf {
    hanstat::models::app_dir().join("gongzicp").join("webview")
}

fn load_session() -> Option<SavedCpSession> {
    let raw = CP_SESSION_SLOT.load().ok().flatten()?;
    if raw.trim().is_empty() {
        return None;
    }
    serde_json::from_str::<SavedCpSession>(&raw)
        .ok()
        .filter(|s| !s.token.is_empty() || !s.refresh_token.is_empty() || !s.cookies.is_empty())
}

fn save_session(mut s: SavedCpSession) -> Result<(), String> {
    if s.token.is_empty() && s.refresh_token.is_empty() && s.cookies.is_empty() {
        return Ok(());
    }
    s.saved_at = crate::store::now_unix();
    let json = serde_json::to_string(&s).map_err(|e| e.to_string())?;
    CP_SESSION_SLOT.store(&json)
}

fn client_from(session: Option<&SavedCpSession>, ua: Option<&str>) -> cp_client::Client {
    let auth = match session {
        Some(s) => cp_client::Auth::new(s.token.clone(), s.cookies.clone()),
        None => cp_client::Auth::default(),
    };
    cp_client::Client::new(
        ua.filter(|u| !u.is_empty())
            .unwrap_or(cp_client::DESKTOP_UA)
            .to_owned(),
        auth,
    )
}

pub fn parse_gongzicp_novel_id(input: &str) -> Option<String> {
    cp_client::parse_novel_id(input)
}

fn probe_auth(web: &mut Web) -> Option<(String, String, String, String, String)> {
    let v = web.eval(cp_client::AUTH_PROBE_JS, Duration::from_secs(3))?;
    Some((
        v["host"].as_str().unwrap_or("").to_owned(),
        v["path"].as_str().unwrap_or("").to_owned(),
        v["ready"].as_str().unwrap_or("").to_owned(),
        v["token"].as_str().unwrap_or("").to_owned(),
        v["refreshToken"].as_str().unwrap_or("").to_owned(),
    ))
}

fn wait_for_gongzicp_origin(web: &mut Web, timeout: Duration) -> bool {
    let until = Instant::now() + timeout;
    while web.alive() && Instant::now() < until {
        web.poll();
        if let Some((host, _, ready, _, _)) = probe_auth(web)
            && host.ends_with("gongzicp.com")
            && matches!(ready.as_str(), "interactive" | "complete")
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    false
}

/// Restore saved cookies + `refresh_token` / `token` into the WebView on
/// `https://www.gongzicp.com/` and return the resulting live session (waiting
/// briefly for Gongzicp's SPA to mint a fresh `sessionStorage.token` from
/// `localStorage.refresh_token` if needed).
fn hydrate_webview_session(web: &mut Web) -> SavedCpSession {
    let saved = load_session().unwrap_or_default();
    if !saved.cookies.is_empty() {
        let current = web.cookies().unwrap_or_default();
        let missing: BTreeMap<String, String> = saved
            .cookies
            .iter()
            .filter(|(k, _)| !current.contains_key(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !missing.is_empty() {
            let _ = web.set_cookies(&missing);
        }
    }
    let _ = web.load(cp_client::HOME_URL);
    if !wait_for_gongzicp_origin(web, Duration::from_secs(15)) {
        return saved;
    }

    let (_, _, _, cur_tok, cur_ref) = probe_auth(web).unwrap_or_default();
    let mut injected_refresh = false;
    if cur_ref.is_empty() && !saved.refresh_token.is_empty() {
        let rt_js = serde_json::to_string(&saved.refresh_token).unwrap_or_else(|_| "\"\"".into());
        let _ = web.eval(
            &format!(
                "(() => {{ localStorage.setItem('refresh_token', {rt_js}); return true; }})()"
            ),
            Duration::from_secs(2),
        );
        injected_refresh = true;
    }
    if cur_tok.is_empty() && !saved.token.is_empty() {
        let tk_js = serde_json::to_string(&saved.token).unwrap_or_else(|_| "\"\"".into());
        let _ = web.eval(
            &format!("(() => {{ sessionStorage.setItem('token', {tk_js}); return true; }})()"),
            Duration::from_secs(2),
        );
    }
    if injected_refresh {
        // Reload once so Gongzicp's Vue SPA boots with `refresh_token` and calls `Au()`.
        let _ = web.load(cp_client::HOME_URL);
        let _ = wait_for_gongzicp_origin(web, Duration::from_secs(15));
    }

    // If `token` is still empty but `refresh_token` exists, wait briefly for SPA auto-refresh.
    let wait_until = Instant::now() + Duration::from_secs(6);
    while web.alive() && Instant::now() < wait_until {
        if let Some((_, _, _, tok, rtok)) = probe_auth(web)
            && (!tok.is_empty() || rtok.is_empty())
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let (_, _, _, tok, rtok) = probe_auth(web).unwrap_or_default();
    let mut cookies = saved.cookies.clone();
    if let Ok(fresh) = web.cookies() {
        cookies.extend(fresh);
    }
    SavedCpSession {
        saved_at: crate::store::now_unix(),
        token: if !tok.is_empty() { tok } else { saved.token },
        refresh_token: if !rtok.is_empty() {
            rtok
        } else {
            saved.refresh_token
        },
        cookies,
        nickname: saved.nickname,
    }
}

/// Check whether the user currently has a valid Gongzicp session, returning
/// `Ok(Some(nickname))` when signed in, `Ok(None)` when signed out.
/// Automatically refreshes an expired short-lived `token` via the hidden WebView
/// if a `refresh_token` is present.
pub fn check_gongzicp_session() -> Result<Option<String>, String> {
    if let Some(saved) = load_session() {
        let client = client_from(Some(&saved), None);
        match client.check_signed_in() {
            Ok(Some(nick)) => {
                let display = if nick.is_empty() {
                    saved.nickname.clone()
                } else {
                    nick.clone()
                };
                if !nick.is_empty() && nick != saved.nickname {
                    let mut updated = saved;
                    updated.nickname = nick;
                    let _ = save_session(updated);
                }
                return Ok(Some(display));
            }
            Err(_) => {
                // Offline or transient network error: keep signed-in badge if we have tokens.
                return Ok(Some(saved.nickname));
            }
            Ok(None) => {
                // Token likely expired (`code: 9996`); try refreshing via hidden WebView below.
            }
        }
    }

    let profile = webview_profile();
    let has_saved_refresh = load_session().is_some_and(|s| !s.refresh_token.is_empty());
    if !profile.exists() && !has_saved_refresh {
        return Ok(None);
    }

    let _guard = CP_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(&profile);
    let mut web = Web::start_for(Site::Gongzicp, &profile)?;
    let mut session = hydrate_webview_session(&mut web);
    if session.token.is_empty() && session.cookies.is_empty() {
        return Ok(None);
    }
    let client = client_from(Some(&session), Some(&web.user_agent));
    match client.check_signed_in() {
        Ok(Some(nick)) => {
            if !nick.is_empty() {
                session.nickname = nick.clone();
            }
            let _ = save_session(session);
            Ok(Some(nick))
        }
        Ok(None) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Open the visible Gongzicp sign-in WebView (`https://www.gongzicp.com/login/signIn`)
/// so the user can sign in via **WeChat QR**, Changpei App QR, or email/phone.
/// Returns `Ok(Some(nickname))` when sign-in succeeds, `Ok(None)` if cancelled.
pub fn open_gongzicp_signin_webview() -> Result<Option<String>, String> {
    let _guard = CP_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let profile = webview_profile();
    let _ = std::fs::create_dir_all(&profile);
    let mut web = Web::start_for(Site::Gongzicp, &profile)?;

    // Check if an existing session in the profile/slot is already valid.
    let initial = hydrate_webview_session(&mut web);
    if !initial.token.is_empty()
        && let Ok(Some(nick)) = client_from(Some(&initial), Some(&web.user_agent)).check_signed_in()
    {
        let mut s = initial;
        if !nick.is_empty() {
            s.nickname = nick.clone();
        }
        let _ = save_session(s);
        return Ok(Some(nick));
    }

    web.load(cp_client::LOGIN_URL)?;
    web.show("Sign in to 长佩文学 (Gongzicp) · 夜读")?;

    let deadline = Instant::now() + Duration::from_secs(600);
    let mut last_check = Instant::now() - Duration::from_secs(2);
    while web.alive() && !web.take_closed() && Instant::now() < deadline {
        web.poll();
        if last_check.elapsed() >= Duration::from_millis(700) {
            last_check = Instant::now();
            if let Some((host, path, _, tok, rtok)) = probe_auth(&mut web)
                && host.ends_with("gongzicp.com")
                && !path.starts_with("/login")
                && !tok.is_empty()
            {
                let cookies = web.cookies().unwrap_or_default();
                let mut sess = SavedCpSession {
                    saved_at: crate::store::now_unix(),
                    token: tok,
                    refresh_token: rtok,
                    cookies,
                    nickname: String::new(),
                };
                if let Ok(Some(nick)) =
                    client_from(Some(&sess), Some(&web.user_agent)).check_signed_in()
                {
                    sess.nickname = nick.clone();
                    let _ = save_session(sess);
                    let _ = web.hide();
                    return Ok(Some(nick));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    // One final check in case the user closed the window right after signing in.
    if web.alive()
        && let Some((host, _, _, tok, rtok)) = probe_auth(&mut web)
        && host.ends_with("gongzicp.com")
        && (!tok.is_empty() || !rtok.is_empty())
    {
        let cookies = web.cookies().unwrap_or_default();
        let mut sess = SavedCpSession {
            saved_at: crate::store::now_unix(),
            token: tok,
            refresh_token: rtok,
            cookies,
            nickname: String::new(),
        };
        if let Ok(Some(nick)) = client_from(Some(&sess), Some(&web.user_agent)).check_signed_in() {
            sess.nickname = nick.clone();
            let _ = save_session(sess);
            return Ok(Some(nick));
        }
    }
    Ok(None)
}

pub fn sign_out_gongzicp() -> Result<(), String> {
    let _ = CP_SESSION_SLOT.store("");
    let profile = webview_profile();
    if profile.exists() {
        let _guard = CP_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut web) = Web::start_for(Site::Gongzicp, &profile) {
            let _ = web.load(cp_client::HOME_URL);
            let _ = wait_for_gongzicp_origin(&mut web, Duration::from_secs(8));
            let _ = web.eval(
                "(() => { try { sessionStorage.removeItem('token'); localStorage.removeItem('refresh_token'); } catch (e) {} return true; })()",
                Duration::from_secs(2),
            );
            let _ = web.clear_cookies();
        }
    }
    Ok(())
}

pub fn fetch_gongzicp_novel(novel_id: &str) -> Result<GongzicpNovelPreview, String> {
    let saved = load_session();
    let client = client_from(saved.as_ref(), None);
    let novel = client.fetch_novel(novel_id)?;
    let free_count = novel
        .chapters
        .iter()
        .filter(|c| !c.vip && c.available)
        .count();
    let owned_vip_count = novel
        .chapters
        .iter()
        .filter(|c| c.vip && c.owned && c.available)
        .count();
    let unbought_vip_count = novel
        .chapters
        .iter()
        .filter(|c| c.vip && !c.owned && c.available)
        .count();
    let state = Store::new().state(&novel.id);
    let saved_chapters = state
        .as_ref()
        .map(|s| s.chapters.clone())
        .unwrap_or_default();
    Ok(GongzicpNovelPreview {
        id: novel.id.clone(),
        title: novel.title.clone(),
        author: novel.author.clone(),
        free_count,
        owned_vip_count,
        unbought_vip_count,
        novel,
        saved_chapters,
        saved: state,
    })
}

fn fetch_chapter_via_webview(web: &mut Web, req_id: u64, cid: u64) -> cp_client::ChapterResponse {
    let path = format!("/webapi/novel/chapterGetInfo?cid={cid}&server=0");
    let start_js = cp_client::start_api_fetch_js(req_id, &path);
    if web.eval(&start_js, Duration::from_secs(4)).is_none() {
        return cp_client::ChapterResponse::Failed("WebView did not accept chapter request".into());
    }
    let until = Instant::now() + Duration::from_secs(25);
    while web.alive() && Instant::now() < until {
        web.poll();
        if let Some(v) = web.eval(cp_client::POLL_API_FETCH_JS, Duration::from_secs(3))
            && v["id"].as_u64() == Some(req_id)
            && v["done"] == true
        {
            if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
                return cp_client::ChapterResponse::Failed(err.to_owned());
            }
            let status = v["status"].as_u64().unwrap_or(0);
            if !(200..300).contains(&status) {
                return cp_client::ChapterResponse::Failed(format!("Gongzicp HTTP {status}"));
            }
            let body = v["body"].as_str().unwrap_or("");
            return cp_client::parse_chapter_info(body);
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    cp_client::ChapterResponse::Failed("timed out".into())
}

enum CaptchaOutcome {
    /// Captcha cleared and the page itself already fetched the chapter JSON.
    Captured(String),
    /// Captcha cleared (`readCheck` returned 200); caller should fetch the chapter.
    Cleared,
    /// User closed the window or timed out without clearing.
    Cancelled,
}

/// Show `/read-<cid>.html` in the WebView so the user can solve Gongzicp's
/// Aliyun Captcha slider interactively. Waits until `/novel/readCheck` returns
/// `code: 200` or `/novel/chapterGetInfo` returns non-empty ciphertext (never
/// closes early on DOM heuristics).
fn resolve_captcha_in_webview(web: &mut Web, cid: u64) -> CaptchaOutcome {
    let _ = web.eval(
        "(() => { try { sessionStorage.removeItem('__yedu_cp_check_ok'); sessionStorage.removeItem('__yedu_cp_last_url'); sessionStorage.removeItem('__yedu_cp_last_ch'); } catch (e) {} return true; })()",
        Duration::from_secs(2),
    );
    let url = format!("https://www.gongzicp.com/read-{cid}.html");
    if web.load(&url).is_err() {
        return CaptchaOutcome::Cancelled;
    }
    if web.show("Complete Gongzicp verification · 夜读").is_err() {
        return CaptchaOutcome::Cancelled;
    }
    let cid_needle = format!("cid={cid}");
    let deadline = Instant::now() + Duration::from_secs(180);
    while web.alive() && !web.take_closed() && Instant::now() < deadline {
        web.poll();
        if let Some(v) = web.eval(cp_client::CAPTCHA_PROBE_JS, Duration::from_secs(3)) {
            let last_url = v["lastUrl"].as_str().unwrap_or("");
            let last_ch = v["lastCh"].as_str().unwrap_or("");
            if !last_ch.is_empty() && last_url.contains(&cid_needle) {
                let _ = web.hide();
                return CaptchaOutcome::Captured(last_ch.to_owned());
            }
            if v["checkOk"] == true {
                // Give Gongzicp's SPA a moment to finish any reload / readCheck cookie sync.
                std::thread::sleep(Duration::from_millis(900));
                if let Some(v2) = web.eval(cp_client::CAPTCHA_PROBE_JS, Duration::from_secs(2)) {
                    let u2 = v2["lastUrl"].as_str().unwrap_or("");
                    let c2 = v2["lastCh"].as_str().unwrap_or("");
                    if !c2.is_empty() && u2.contains(&cid_needle) {
                        let _ = web.hide();
                        return CaptchaOutcome::Captured(c2.to_owned());
                    }
                }
                let _ = web.hide();
                return CaptchaOutcome::Cleared;
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = web.hide();
    CaptchaOutcome::Cancelled
}

fn free_epub_path(folder: &std::path::Path, name: &str, id: &str) -> PathBuf {
    let p = folder.join(name);
    if !p.exists() {
        return p;
    }
    let stem = name.strip_suffix(".epub").unwrap_or(name);
    folder.join(format!("{stem} [{id}].epub"))
}

/// Download selected Gongzicp chapters into the local per-novel cache and
/// build/rebuild the deterministic EPUB 3 file in place.
pub fn download_gongzicp_chapters(
    novel: &cp_client::Novel,
    selected_cids: &[u64],
    previous: Option<&BookState>,
    include_notes: bool,
    blank_lines: bool,
    stop: &AtomicBool,
    mut on_progress: impl FnMut(usize, usize, String),
) -> GongzicpDownloadOutcome {
    let store = Store::new();
    let in_book: HashSet<u64> = previous
        .map(|p| p.chapters.iter().copied().collect())
        .unwrap_or_default();
    let selected_set: HashSet<u64> = selected_cids.iter().copied().collect();

    let missing = |cid: u64| {
        store.chapter(&novel.id, cid).is_none()
            || (include_notes && store.note(&novel.id, cid).is_none())
    };
    // Keep chapters in the novel's official `chapterGetList` order.
    let targets: Vec<&cp_client::ChapterInfo> = novel
        .chapters
        .iter()
        .filter(|c| {
            c.available
                && (selected_set.contains(&c.cid) || (in_book.contains(&c.cid) && missing(c.cid)))
        })
        .collect();

    let needs_network = targets.iter().any(|c| missing(c.cid));
    let _wv_guard = if needs_network {
        Some(CP_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    } else {
        None
    };

    let mut web: Option<Web> = None;
    let mut session = load_session().unwrap_or_default();
    if needs_network {
        let profile = webview_profile();
        let _ = std::fs::create_dir_all(&profile);
        match Web::start_for(Site::Gongzicp, &profile) {
            Ok(mut w) => {
                session = hydrate_webview_session(&mut w);
                web = Some(w);
            }
            Err(e) => {
                return GongzicpDownloadOutcome {
                    path: None,
                    book_id: None,
                    before: None,
                    message: format!("Couldn’t start Gongzicp WebView: {e}"),
                    problem: true,
                    signed_out: false,
                };
            }
        }
    }

    let (mut added, mut not_bought, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    let (mut sign_in, mut captcha_cancelled) = (false, false);
    let mut last_network: Option<Instant> = None;
    let mut req_id: u64 = 1;
    let total = targets.len();

    for (index, chapter) in targets.iter().enumerate() {
        if stop.load(Ordering::Relaxed) || sign_in || captcha_cancelled {
            break;
        }
        let label = cp_data::heading_of(chapter).toc_label();
        on_progress(index, total, label.clone());
        if !missing(chapter.cid) {
            added.push(chapter.cid);
            continue;
        }
        let mut attempt = 0;
        let mut captcha_tried = false;
        loop {
            // Conservative pacing: 4.0 s gap between chapter requests to stay below Aliyun Captcha thresholds.
            let gap = Duration::from_millis(4000);
            if let Some(t) = last_network {
                let since = t.elapsed();
                if since < gap {
                    std::thread::sleep(gap - since);
                }
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            req_id += 1;
            let result = if let Some(w) = web.as_mut() {
                fetch_chapter_via_webview(w, req_id, chapter.cid)
            } else {
                cp_client::ChapterResponse::Failed("Gongzicp WebView unavailable".into())
            };
            last_network = Some(Instant::now());

            match result {
                cp_client::ChapterResponse::Ok(text) => {
                    let saved = store
                        .save_chapter(&novel.id, chapter.cid, &text.lines)
                        .and_then(|_| store.save_note(&novel.id, chapter.cid, &text.note));
                    if let Err(e) = saved {
                        eprintln!("Gongzicp: {e}");
                        failed.push(chapter.order);
                    } else {
                        added.push(chapter.cid);
                    }
                }
                cp_client::ChapterResponse::Unbought => {
                    not_bought.push(chapter.order);
                }
                cp_client::ChapterResponse::NeedSignIn => {
                    if attempt == 0
                        && let Some(w) = web.as_mut()
                    {
                        attempt += 1;
                        session = hydrate_webview_session(w);
                        if !session.token.is_empty() {
                            let _ = save_session(session.clone());
                            continue;
                        }
                    }
                    sign_in = true;
                }
                cp_client::ChapterResponse::CaptchaRequired { .. } => {
                    if !captcha_tried && let Some(w) = web.as_mut() {
                        captcha_tried = true;
                        on_progress(
                            index,
                            total,
                            "Gongzicp requested verification — complete it in the popup window…"
                                .to_owned(),
                        );
                        match resolve_captcha_in_webview(w, chapter.cid) {
                            CaptchaOutcome::Captured(body) => {
                                if let cp_client::ChapterResponse::Ok(text) =
                                    cp_client::parse_chapter_info(&body)
                                {
                                    let saved = store
                                        .save_chapter(&novel.id, chapter.cid, &text.lines)
                                        .and_then(|_| {
                                            store.save_note(&novel.id, chapter.cid, &text.note)
                                        });
                                    if let Err(e) = saved {
                                        eprintln!("Gongzicp: {e}");
                                        failed.push(chapter.order);
                                    } else {
                                        added.push(chapter.cid);
                                    }
                                    last_network = Some(Instant::now());
                                    break;
                                }
                                std::thread::sleep(Duration::from_secs(2));
                                last_network = None;
                                continue;
                            }
                            CaptchaOutcome::Cleared => {
                                std::thread::sleep(Duration::from_secs(2));
                                last_network = None;
                                continue;
                            }
                            CaptchaOutcome::Cancelled => {}
                        }
                    }
                    captcha_cancelled = true;
                }
                cp_client::ChapterResponse::Failed(e) if attempt == 0 => {
                    eprintln!("Gongzicp: chapter {} ({}): {e}", chapter.order, chapter.cid);
                    attempt += 1;
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
                cp_client::ChapterResponse::Failed(e) => {
                    eprintln!("Gongzicp: chapter {} ({}): {e}", chapter.order, chapter.cid);
                    failed.push(chapter.order);
                }
            }
            break;
        }
    }

    if !sign_in
        && let Some(w) = web.as_mut()
        && let Some((_, _, _, tok, rtok)) = probe_auth(w)
    {
        if !tok.is_empty() {
            session.token = tok;
        }
        if !rtok.is_empty() {
            session.refresh_token = rtok;
        }
        if let Ok(fresh) = w.cookies() {
            session.cookies.extend(fresh);
        }
        let _ = save_session(session.clone());
    }
    let ua = web.as_ref().map(|w| w.user_agent.clone());
    drop(web);

    on_progress(total, total, "Building the book…".to_owned());

    let kept_cids: HashSet<u64> = in_book.iter().chain(&added).copied().collect();
    let final_chapters: Vec<&cp_client::ChapterInfo> = novel
        .chapters
        .iter()
        .filter(|c| kept_cids.contains(&c.cid))
        .collect();
    let new_count = final_chapters
        .iter()
        .filter(|c| !in_book.contains(&c.cid))
        .count();
    let notes_changed = previous.is_some_and(|p| p.notes != include_notes);
    let blank_lines_changed = previous.is_some_and(|p| p.blank_lines != blank_lines);

    let mut built_path: Option<PathBuf> = None;
    let mut built_id: Option<String> = None;
    let mut built_before: Option<GongzicpReplaced> = None;
    let mut build_error: Option<String> = None;

    if new_count > 0 || notes_changed || blank_lines_changed {
        let texts: Vec<(&cp_client::ChapterInfo, Vec<String>, Vec<String>)> = final_chapters
            .iter()
            .filter_map(|info| {
                let mut text = store.chapter(&novel.id, info.cid)?;
                let mut note = if include_notes {
                    store.note(&novel.id, info.cid).unwrap_or_default()
                } else {
                    Vec::new()
                };
                if !blank_lines {
                    text.retain(|l| !l.is_empty());
                    note.retain(|l| !l.is_empty());
                }
                Some((*info, text, note))
            })
            .collect();
        let ch_items: Vec<cp_data::Chapter<'_>> = texts
            .iter()
            .map(|(info, p, note)| cp_data::Chapter {
                info,
                paragraphs: p,
                note,
            })
            .collect();
        let client = client_from(Some(&session), ua.as_deref());
        let cover = store.cover(&novel.id).or_else(|| {
            let b = client.fetch_cover(novel.cover_url.as_deref()?)?;
            let _ = store.save_cover(&novel.id, &b);
            Some(b)
        });
        let now = crate::store::now_unix() as i64;
        match cp_data::write_epub(novel, cover.as_deref(), &ch_items, now) {
            Ok(built) => {
                let path = match store.state(&novel.id) {
                    Some(s) => s.path,
                    None => free_epub_path(
                        &Store::books_folder(),
                        &cp_store::file_name(&novel.title, &novel.id),
                        &novel.id,
                    ),
                };
                match cp_store::write_atomically(&path, &built.bytes).and_then(|()| {
                    hanstat::history::file_id(&path)
                        .map_err(|e| format!("Can't read {} back: {e}", path.display()))
                }) {
                    Ok(id) => {
                        let before = previous.map(|p| {
                            let map = p
                                .spine
                                .iter()
                                .enumerate()
                                .map(|(i, sid)| {
                                    built.spine.iter().position(|x| x == sid).unwrap_or(i) as u32
                                })
                                .collect();
                            GongzicpReplaced {
                                id: p.book_id.clone(),
                                spine: map,
                                moves: BTreeMap::new(),
                            }
                        });
                        let state = BookState {
                            novel_id: novel.id.clone(),
                            title: novel.title.clone(),
                            author: novel.author.clone(),
                            path: path.clone(),
                            book_id: id.clone(),
                            chapters: ch_items.iter().map(|c| c.info.cid).collect(),
                            spine: built.spine,
                            notes: include_notes,
                            blank_lines,
                        };
                        if let Err(e) = store.save_state(&state) {
                            build_error = Some(e);
                        } else {
                            built_path = Some(path);
                            built_id = Some(id);
                            built_before = before;
                        }
                    }
                    Err(e) => build_error = Some(e),
                }
            }
            Err(e) => build_error = Some(e),
        }
    }

    let list = |n: &[u32]| {
        let shown: Vec<String> = n.iter().take(8).map(|n| format!("第{n}章")).collect();
        let mut s = shown.join("、");
        if n.len() > 8 {
            s.push('…');
        }
        s
    };
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let stopped = stop.load(Ordering::Relaxed);
    let mut lines = Vec::new();
    match (&build_error, new_count, in_book.is_empty()) {
        (Some(e), _, _) => lines.push(format!("Couldn’t write the book: {e}")),
        (None, 0, _) if notes_changed || blank_lines_changed => {
            for (changed, on, what) in [
                (notes_changed, include_notes, "notes"),
                (blank_lines_changed, blank_lines, "blank lines"),
            ] {
                match (changed, on) {
                    (true, true) => lines.push(format!("Added the author’s {what} to the book.")),
                    (true, false) => {
                        lines.push(format!("Took the author’s {what} out of the book."));
                    }
                    (false, _) => {}
                }
            }
        }
        (None, 0, _) => lines.push("No new chapters were added.".to_owned()),
        (None, n, true) => lines.push(format!(
            "Downloaded 《{}》 ({n} chapter{}).",
            novel.title,
            plural(n)
        )),
        (None, n, false) => lines.push(format!(
            "Added {n} chapter{} to 《{}》.",
            plural(n),
            novel.title
        )),
    }
    if !not_bought.is_empty() {
        lines.push(format!("Not bought on Gongzicp: {}.", list(&not_bought)));
    }
    if !failed.is_empty() {
        lines.push(format!(
            "Couldn’t download: {}. Try them again later.",
            list(&failed)
        ));
    }
    if captcha_cancelled {
        lines.push(
            "Gongzicp requested verification that wasn’t completed, so the download stopped."
                .to_owned(),
        );
    }
    if sign_in {
        lines.push("Gongzicp signed you out. Sign in again to download VIP chapters.".to_owned());
    }
    if stopped {
        lines.push("Stopped early.".to_owned());
    }

    GongzicpDownloadOutcome {
        problem: built_path.is_none()
            || !not_bought.is_empty()
            || !failed.is_empty()
            || captcha_cancelled
            || sign_in,
        signed_out: sign_in,
        path: built_path,
        book_id: built_id,
        before: built_before,
        message: lines.join(" "),
    }
}

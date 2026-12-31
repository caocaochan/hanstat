//! Desktop background workers for Myrics (米國度, `myrics.com`): encrypted
//! session storage (`Yedu/Myrics`), native Email + Password sign-in (plain
//! HTTPS, no WebView), optional browser cookie import, paginated novel/TOC
//! lookup, paced chapter downloading with strict auto-purchase protection, and
//! in-place EPUB 3 rebuilds.

use hanstat::myrics_core::client as my_client;
use hanstat::myrics_core::store::{self as my_store, BookState, Store};
use hanstat::secret::Slot;
use hanstat_media::catalogues::myrics as my_data;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MYRICS_SESSION_SLOT: Slot = Slot {
    what: "Myrics session",
    target: "Yedu/Myrics",
    file: "myrics.session",
    entropy: b"hanstat myrics session",
    service: "hanstat: Myrics",
    account: "myrics-session",
    purpose: "myrics-session",
    label: "hanstat: Myrics session",
};

/// Minimum polite gap between chapter network fetches.
const CHAPTER_GAP: Duration = Duration::from_millis(950);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedMyricsSession {
    #[serde(default)]
    saved_at: u64,
    #[serde(default)]
    cookies: BTreeMap<String, String>,
    #[serde(default)]
    email: String,
}

#[derive(Clone, Debug)]
pub struct MyricsNovelPreview {
    pub id: String,
    pub title: String,
    pub author: String,
    pub free_count: usize,
    pub owned_vip_count: usize,
    pub unbought_vip_count: usize,
    pub adult_count: usize,
    pub novel: my_client::Novel,
    pub saved_chapters: Vec<u64>,
    pub saved: Option<BookState>,
}

/// The library book an updated Myrics EPUB replaced: its old id, where each
/// old spine item sits in the new book, and how each chapter's text moved.
#[derive(Clone, Debug)]
pub struct MyricsReplaced {
    pub id: String,
    pub spine: Vec<u32>,
    pub moves: BTreeMap<u32, my_data::TextMoves>,
}

#[derive(Clone, Debug)]
pub struct MyricsDownloadOutcome {
    pub path: Option<PathBuf>,
    pub book_id: Option<String>,
    pub before: Option<MyricsReplaced>,
    pub message: String,
    pub problem: bool,
    pub signed_out: bool,
}

fn load_session() -> Option<SavedMyricsSession> {
    let raw = MYRICS_SESSION_SLOT.load().ok().flatten()?;
    if raw.trim().is_empty() {
        return None;
    }
    serde_json::from_str::<SavedMyricsSession>(&raw)
        .ok()
        .filter(|s| {
            s.cookies
                .get(my_client::SESSION_COOKIE)
                .is_some_and(|v| !v.is_empty())
        })
}

fn save_session(mut s: SavedMyricsSession) -> Result<(), String> {
    if !s
        .cookies
        .get(my_client::SESSION_COOKIE)
        .is_some_and(|v| !v.is_empty())
    {
        return Ok(());
    }
    s.saved_at = crate::store::now_unix();
    let json = serde_json::to_string(&s).map_err(|e| e.to_string())?;
    MYRICS_SESSION_SLOT.store(&json)
}

fn client_from(session: Option<&SavedMyricsSession>) -> my_client::Client {
    let auth = match session {
        Some(s) => my_client::Auth::new(s.cookies.clone()),
        None => my_client::Auth::default(),
    };
    my_client::Client::new(my_client::DESKTOP_UA.to_owned(), auth)
}

pub fn parse_myrics_novel_id(input: &str) -> Option<String> {
    my_client::parse_novel_id(input)
}

/// Check whether the stored Myrics session is still active.
/// Returns `Ok(Some(email))` when signed in (`email` may be empty for cookie
/// imports) and `Ok(None)` when signed out.
pub fn check_myrics_session() -> Result<Option<String>, String> {
    let Some(saved) = load_session() else {
        return Ok(None);
    };
    let client = client_from(Some(&saved));
    match client.check_signed_in() {
        Ok(true) => {
            let mut updated = saved.clone();
            updated.cookies = client.auth.cookies();
            let _ = save_session(updated);
            Ok(Some(saved.email))
        }
        Ok(false) => Ok(None),
        Err(_) => {
            // Offline or transient error: keep signed-in badge if we have a sessionid.
            Ok(Some(saved.email))
        }
    }
}

/// Sign in natively with Email + Password over plain HTTPS.
pub fn sign_in_myrics_email(email: &str, password: &str) -> Result<String, String> {
    let email_trimmed = email.trim().to_owned();
    let client = client_from(None);
    let cookies = client.sign_in_email(&email_trimmed, password)?;
    save_session(SavedMyricsSession {
        saved_at: crate::store::now_unix(),
        cookies,
        email: email_trimmed.clone(),
    })?;
    Ok(email_trimmed)
}

/// Sign in using a pasted browser `Cookie` header or bare `sessionid` value.
pub fn sign_in_myrics_cookie(raw_cookie: &str) -> Result<String, String> {
    let cookies = my_client::parse_pasted_cookies(raw_cookie);
    if !cookies
        .get(my_client::SESSION_COOKIE)
        .is_some_and(|v| !v.is_empty())
    {
        return Err("Paste a valid Myrics Cookie header or sessionid value.".to_owned());
    }
    let client = my_client::Client::new(
        my_client::DESKTOP_UA.to_owned(),
        my_client::Auth::new(cookies),
    );
    match client.check_signed_in()? {
        true => {
            save_session(SavedMyricsSession {
                saved_at: crate::store::now_unix(),
                cookies: client.auth.cookies(),
                email: String::new(),
            })?;
            Ok(String::new())
        }
        false => Err("Myrics rejected that session cookie — try signing in again.".to_owned()),
    }
}

pub fn sign_out_myrics() -> Result<(), String> {
    MYRICS_SESSION_SLOT.store("")
}

pub fn fetch_myrics_novel(
    id: &str,
    on_page: impl FnMut(u32, u32),
) -> Result<MyricsNovelPreview, String> {
    let saved = load_session();
    let client = client_from(saved.as_ref());
    let novel = client.fetch_novel(id, on_page)?;
    if let Some(mut s) = saved {
        s.cookies = client.auth.cookies();
        let _ = save_session(s);
    }
    Ok(preview_from_novel(novel))
}

fn preview_from_novel(novel: my_client::Novel) -> MyricsNovelPreview {
    let free_count = novel.chapters.iter().filter(|c| !c.vip).count();
    let owned_vip_count = novel.chapters.iter().filter(|c| c.vip && c.owned).count();
    let unbought_vip_count = novel.chapters.iter().filter(|c| c.vip && !c.owned).count();
    let adult_count = novel.chapters.iter().filter(|c| c.adult).count();
    let saved = Store::new().state(&novel.id);
    let saved_chapters = saved
        .as_ref()
        .map(|s| s.chapters.clone())
        .unwrap_or_default();
    MyricsNovelPreview {
        id: novel.id.clone(),
        title: novel.title.clone(),
        author: novel.author.clone(),
        free_count,
        owned_vip_count,
        unbought_vip_count,
        adult_count,
        novel,
        saved_chapters,
        saved,
    }
}

fn free_epub_path(dir: &std::path::Path, base: &str, id: &str) -> PathBuf {
    let first = dir.join(format!("{base}.epub"));
    if !first.exists() {
        return first;
    }
    let with_id = dir.join(format!("{base} ({id}).epub"));
    if !with_id.exists() {
        return with_id;
    }
    for n in 2..1000 {
        let p = dir.join(format!("{base} ({id}-{n}).epub"));
        if !p.exists() {
            return p;
        }
    }
    with_id
}

fn sleep_paced(gap: Duration, stop: &AtomicBool) -> bool {
    let until = Instant::now() + gap;
    while Instant::now() < until {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let rem = until.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(100)));
    }
    stop.load(Ordering::Relaxed)
}

pub fn download_myrics_chapters(
    novel: &my_client::Novel,
    selected_cids: &[u64],
    previous: Option<&BookState>,
    blank_lines: bool,
    stop: &AtomicBool,
    mut on_progress: impl FnMut(usize, usize, String),
) -> MyricsDownloadOutcome {
    let store = Store::new();
    let session = load_session();
    let signed_in = session.is_some();
    let client = client_from(session.as_ref());

    let selected: HashSet<u64> = selected_cids.iter().copied().collect();
    let in_book: HashSet<u64> = previous
        .map(|s| s.chapters.iter().copied().collect())
        .unwrap_or_default();

    let wanted: Vec<&my_client::ChapterInfo> = novel
        .chapters
        .iter()
        .filter(|c| selected.contains(&c.cid) && !in_book.contains(&c.cid))
        .collect();

    let total = wanted.len();
    let mut added: Vec<u64> = Vec::new();
    let mut not_bought: Vec<u32> = Vec::new();
    let mut adult_blocked: Vec<u32> = Vec::new();
    let mut failed: Vec<u32> = Vec::new();
    let mut sign_in = false;
    let mut last_network: Option<Instant> = None;

    for (index, chapter) in wanted.iter().enumerate() {
        if stop.load(Ordering::Relaxed) || sign_in {
            break;
        }
        let label = format!("第{}章 {}", chapter.order, chapter.name);
        on_progress(index, total, label);

        // Reuse cached text if already downloaded in an earlier run.
        if store.chapter(&novel.id, chapter.cid).is_some() {
            added.push(chapter.cid);
            continue;
        }

        // CRITICAL auto-purchase protection: never request unbought paid chapters.
        if !chapter.owned {
            not_bought.push(chapter.order);
            continue;
        }
        if chapter.adult && !signed_in {
            sign_in = true;
            break;
        }

        if let Some(prev_t) = last_network {
            let elapsed = prev_t.elapsed();
            if elapsed < CHAPTER_GAP && sleep_paced(CHAPTER_GAP - elapsed, stop) {
                break;
            }
        }

        let mut attempt = 0;
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let resp = client.fetch_chapter(chapter);
            last_network = Some(Instant::now());
            match resp {
                my_client::ChapterResponse::Ok(text) => {
                    if let Err(e) = store.save_chapter(&novel.id, chapter.cid, &text.lines) {
                        eprintln!("Myrics: {e}");
                        failed.push(chapter.order);
                    } else {
                        added.push(chapter.cid);
                    }
                }
                my_client::ChapterResponse::Unbought => {
                    not_bought.push(chapter.order);
                }
                my_client::ChapterResponse::NeedSignIn => {
                    sign_in = true;
                }
                my_client::ChapterResponse::AdultRestricted => {
                    if !signed_in {
                        sign_in = true;
                    } else {
                        adult_blocked.push(chapter.order);
                    }
                }
                my_client::ChapterResponse::Failed(e) if attempt == 0 => {
                    eprintln!("Myrics: chapter {} ({}): {e}", chapter.order, chapter.cid);
                    attempt += 1;
                    if sleep_paced(Duration::from_secs(2), stop) {
                        break;
                    }
                    continue;
                }
                my_client::ChapterResponse::Failed(e) => {
                    eprintln!("Myrics: chapter {} ({}): {e}", chapter.order, chapter.cid);
                    failed.push(chapter.order);
                }
            }
            break;
        }
    }

    if !sign_in && let Some(mut s) = session {
        s.cookies = client.auth.cookies();
        let _ = save_session(s);
    }

    on_progress(total, total, "Building the book…".to_owned());

    let kept_cids: HashSet<u64> = in_book.iter().chain(&added).copied().collect();
    let final_chapters: Vec<&my_client::ChapterInfo> = novel
        .chapters
        .iter()
        .filter(|c| kept_cids.contains(&c.cid))
        .collect();
    let new_count = final_chapters
        .iter()
        .filter(|c| !in_book.contains(&c.cid))
        .count();
    let blank_lines_changed = previous.is_some_and(|p| p.blank_lines != blank_lines);

    let mut built_path: Option<PathBuf> = None;
    let mut built_id: Option<String> = None;
    let mut built_before: Option<MyricsReplaced> = None;
    let mut build_error: Option<String> = None;

    if new_count > 0 || blank_lines_changed {
        let texts: Vec<(&my_client::ChapterInfo, Vec<String>)> = final_chapters
            .iter()
            .filter_map(|info| {
                let mut text = store.chapter(&novel.id, info.cid)?;
                if !blank_lines {
                    text.retain(|l| !l.is_empty());
                }
                Some((*info, text))
            })
            .collect();
        let ch_items: Vec<my_data::Chapter<'_>> = texts
            .iter()
            .map(|(info, p)| my_data::Chapter {
                info,
                paragraphs: p,
            })
            .collect();
        let cover = store.cover(&novel.id).or_else(|| {
            let b = client.fetch_cover(novel.cover_url.as_deref()?)?;
            let _ = store.save_cover(&novel.id, &b);
            Some(b)
        });
        let now = crate::store::now_unix() as i64;
        match my_data::write_epub(novel, cover.as_deref(), &ch_items, now) {
            Ok(built) => {
                let path = match store.state(&novel.id) {
                    Some(s) => s.path,
                    None => free_epub_path(
                        &Store::books_folder(),
                        &my_store::file_name(&novel.title, &novel.id),
                        &novel.id,
                    ),
                };
                match my_store::write_atomically(&path, &built.bytes).and_then(|()| {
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
                            MyricsReplaced {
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
        (None, 0, _) if blank_lines_changed => {
            if blank_lines {
                lines.push("Added the author’s blank lines to the book.".to_owned());
            } else {
                lines.push("Took the author’s blank lines out of the book.".to_owned());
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
        lines.push(format!("Not bought on Myrics: {}.", list(&not_bought)));
    }
    if !adult_blocked.is_empty() {
        lines.push(format!(
            "18+ chapters restricted on your Myrics account: {}. Check your age setting on myrics.com.",
            list(&adult_blocked)
        ));
    }
    if !failed.is_empty() {
        lines.push(format!(
            "Couldn’t download: {}. Try them again later.",
            list(&failed)
        ));
    }
    if sign_in {
        lines.push("Sign in to Myrics to download paid or 18+ chapters.".to_owned());
    }
    if stopped {
        lines.push("Stopped early.".to_owned());
    }

    MyricsDownloadOutcome {
        problem: built_path.is_none()
            || !not_bought.is_empty()
            || !adult_blocked.is_empty()
            || !failed.is_empty()
            || sign_in,
        signed_out: sign_in,
        path: built_path,
        book_id: built_id,
        before: built_before,
        message: lines.join(" "),
    }
}

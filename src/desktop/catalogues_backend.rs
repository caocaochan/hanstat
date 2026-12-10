//! Live background catalogue workers for the GPUI Catalogues modal, wired
//! directly to `hanstat`'s canonical pure-Rust engines:
//! - DuChinese (`hanstat::duchinese_core`): `duchinese.session`, `courses`/`articles`
//!   catalogue, sign-in (email/password & cookie paste), and full EPUB + native audio import.
//! - Slow Chinese (`hanstat::slow_chinese_core`): live `https://` archive scraper,
//!   `.post-container` transcript parser, timing verifier, and audio-synced EPUB 3 + SMIL builder.
//! - 두루책방 (Duru, `hanstat::duru_core`): bundled Korean catalogue & strict byte-length +
//!   SHA-256 verified EPUB downloader into `cache_dir/duru/`.
//! - JJWXC (晋江文学城, `hanstat::jjwxc_core`): mobile & desktop URL parsing, novel metadata,
//!   free-chapter & VIP WebView (`--jjwxc-web`) fetching, and EPUB 3 builder.

use hanstat::duchinese_core::{api as du_api, data as du_data, epub as du_epub, store as du_store};
use hanstat::duru_core;
use hanstat::jjwxc_core::client as jj_client;
use hanstat::secret::Slot;
use hanstat::slow_chinese_core;
use std::path::PathBuf;
use std::time::Duration;

/// Canonical DuChinese encrypted session slot (`duchinese.session`, identical to legacy).
pub const DU_SESSION_SLOT: Slot = Slot {
    what: "DuChinese session",
    target: "Yedu/DuChinese",
    file: "duchinese.session",
    entropy: b"hanstat duchinese session",
    service: "hanstat: DuChinese",
    account: "duchinese-session",
    purpose: "duchinese-session",
    label: "hanstat: DuChinese session",
};

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into()
}

// ---------------------------------------------------------------------------
// DuChinese
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DuEntry {
    #[allow(dead_code)]
    pub course: du_data::Course,
    pub title: String,
    pub level: String,
    pub kind: String,
    pub chapters: usize,
    pub free: bool,
}

static DU_SESSION_CACHE: std::sync::Mutex<Option<(std::time::Instant, du_api::Session)>> =
    std::sync::Mutex::new(None);

fn invalidate_du_session_cache() {
    if let Ok(mut g) = DU_SESSION_CACHE.lock() {
        *g = None;
    }
}

fn load_du_session() -> du_api::Session {
    if let Ok(g) = DU_SESSION_CACHE.lock()
        && let Some((at, ref sess)) = *g
        && at.elapsed() < std::time::Duration::from_secs(30)
    {
        return sess.clone();
    }
    let sess = DU_SESSION_SLOT
        .load()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<du_api::Session>(&s).ok())
        .unwrap_or_default();
    if let Ok(mut g) = DU_SESSION_CACHE.lock() {
        *g = Some((std::time::Instant::now(), sess.clone()));
    }
    sess
}

pub fn duchinese_signed_in() -> bool {
    !load_du_session().cookies.is_empty()
}

#[allow(dead_code)]
pub fn duchinese_account_email() -> String {
    load_du_session().email
}

#[allow(dead_code)]
pub fn duchinese_sign_in(email: &str, password: &str) -> Result<String, String> {
    let client = du_api::Client::new(du_api::Session::default());
    client
        .sign_in(email, password)
        .map_err(|e| format!("{e:?}"))?;
    let sess = client.session();
    let json = serde_json::to_string(&sess).map_err(|e| e.to_string())?;
    DU_SESSION_SLOT.store(&json)?;
    invalidate_du_session_cache();
    Ok(if sess.email.is_empty() {
        "Signed in to DuChinese".to_owned()
    } else {
        format!("Signed in to DuChinese as {}", sess.email)
    })
}

#[allow(dead_code)]
pub fn duchinese_sign_in_cookie(raw_cookie: &str) -> Result<String, String> {
    let sess = du_api::Session::from_pasted(raw_cookie).ok_or_else(|| {
        "Paste a valid DuChinese Cookie header or _reader-server_session value".to_owned()
    })?;
    let client = du_api::Client::new(sess.clone());
    let ok = client.signed_in().map_err(|e| format!("{e:?}"))?;
    if !ok {
        return Err("DuChinese rejected that session cookie — try signing in again".to_owned());
    }
    let json = serde_json::to_string(&sess).map_err(|e| e.to_string())?;
    DU_SESSION_SLOT.store(&json)?;
    invalidate_du_session_cache();
    Ok("DuChinese session cookie verified and saved!".to_owned())
}

#[allow(dead_code)]
pub fn duchinese_sign_out() -> Result<(), String> {
    let res = DU_SESSION_SLOT.store("");
    invalidate_du_session_cache();
    res
}

fn course_to_entry(course: du_data::Course) -> DuEntry {
    let kind = match course.group.as_str() {
        "short_stories" => "Story",
        "courses" => "Course",
        "article_collections" => "Collection",
        "articles" => "Article",
        _ => "Story",
    }
    .to_owned();
    let level = course
        .levels
        .first()
        .cloned()
        .unwrap_or_else(|| "All".to_owned());
    let chapters = course.lesson_count.max(1) as usize;
    let free = course.article.as_ref().is_some_and(|a| a.free);
    let title = course.title.clone();
    DuEntry {
        course,
        title,
        level,
        kind,
        chapters,
        free,
    }
}

pub fn fetch_duchinese_catalogue() -> Result<Vec<DuEntry>, String> {
    let client = du_api::Client::new(load_du_session());
    let root = du_store::cache_root();
    let courses = match client.published_catalogue() {
        Ok((_ts, list)) => {
            let _ = du_store::write_catalogue_json(&root, "catalogue.json", &list);
            list
        }
        Err(err) => {
            // Fall back to cached catalogue if offline
            let cached = root.join("catalogue.json");
            std::fs::read_to_string(&cached)
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<du_data::Course>>(&s).ok())
                .ok_or_else(|| format!("Cannot fetch DuChinese catalogue: {err}"))?
        }
    };
    Ok(courses.into_iter().map(course_to_entry).collect())
}

/// Import a DuChinese story/course/article as a real EPUB (plus native `.crd`
/// and chapter audio when requested) using `hanstat::duchinese_core::epub::build`.
#[allow(dead_code)]
pub fn import_duchinese_course(
    course: &du_data::Course,
    traditional: bool,
    translations: bool,
    with_audio: bool,
) -> Result<PathBuf, String> {
    let client = du_api::Client::new(load_du_session());
    let root = du_store::cache_root();
    let lessons = du_data::in_order(
        client
            .lessons(course)
            .map_err(|e| format!("Failed to fetch chapters: {e:?}"))?,
    );
    let mut chapters_for_epub = Vec::new();
    for lesson in &lessons {
        let Some(crd_url) = lesson.crd_url.as_deref() else {
            continue;
        };
        let hash = du_data::crd_hash(crd_url);
        let crd_path = du_store::crd_path(&root, &lesson.id, hash);
        let crd_bytes = if let Some(b) = du_store::read_cached(&crd_path) {
            b
        } else {
            match client.file(crd_url) {
                Ok(b) => {
                    let _ = du_store::write_cached(&crd_path, &b);
                    b
                }
                Err(_) => continue,
            }
        };
        let Ok(crd) = serde_json::from_slice::<du_data::Crd>(&crd_bytes) else {
            continue;
        };
        if with_audio && let Some(audio_url) = lesson.audio_url.as_deref() {
            let ahash = du_data::audio_hash(audio_url);
            let apath = du_store::audio_path(&root, &lesson.id, ahash);
            if !apath.is_file()
                && let Ok(abytes) = client.file(audio_url)
            {
                let _ = du_store::write_cached(&apath, &abytes);
            }
        }
        let text = du_data::text(&crd, traditional);
        chapters_for_epub.push((lesson.clone(), text));
    }
    if chapters_for_epub.is_empty() {
        return Err(
            "No accessible chapters found (premium stories require a signed-in DuChinese account)"
                .to_owned(),
        );
    }
    let cover_bytes = course
        .large_image_url
        .as_deref()
        .or(course.medium_image_url.as_deref())
        .and_then(|url| {
            let p = du_store::cover_path(&root, course.id);
            du_store::read_cached(&p).or_else(|| {
                let b = client.file(url).ok()?;
                let _ = du_store::write_cached(&p, &b);
                Some(b)
            })
        });
    let epub_chapters: Vec<du_epub::Chapter<'_>> = chapters_for_epub
        .iter()
        .enumerate()
        .map(|(i, (l, t))| du_epub::Chapter {
            lesson: &l.id,
            label: format!("{}. {}", i + 1, l.title),
            text: t,
        })
        .collect();
    let modified = lessons
        .iter()
        .filter_map(|l| l.release_at.as_deref())
        .max()
        .unwrap_or("2026-01-01");
    let source = format!("{}{}", du_api::BASE, course.lessons_url);
    let epub_book = du_epub::Book {
        course: course.id,
        title: &course.title,
        description: &course.description,
        source: &source,
        traditional,
        translations,
        modified,
        cover: cover_bytes.as_deref(),
        chapters: epub_chapters,
    };
    let epub_bytes = du_epub::build(&epub_book)?;
    let dir = hanstat::models::app_dir().join("duchinese");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(du_store::file_name(&course.title, traditional));
    std::fs::write(&dest, &epub_bytes).map_err(|e| format!("Write EPUB failed: {e}"))?;

    // Save the canonical `duchinese.json` record so native audio & `.crd` hashes
    // resolve identically to pre-GPUI.
    let chapter_recs: Vec<du_store::ChapterRec> = chapters_for_epub
        .iter()
        .enumerate()
        .map(|(i, (l, _))| {
            let crd = l
                .crd_url
                .as_deref()
                .map_or("", du_data::crd_hash)
                .to_owned();
            let audio = if with_audio {
                let h = l.audio_url.as_deref().map_or("", du_data::audio_hash);
                if !h.is_empty() && du_store::audio_path(&root, &l.id, h).is_file() {
                    h.to_owned()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            du_store::ChapterRec {
                lesson: l.id.clone(),
                label: format!("{}. {}", i + 1, l.title),
                crd,
                audio,
                release: l.release_at.clone().unwrap_or_default(),
            }
        })
        .collect();
    let mut records = du_store::Records::load();
    records.put(du_store::Record {
        course: course.clone(),
        path: dest.clone(),
        traditional,
        translations,
        audio: with_audio,
        chapters: chapter_recs,
        locked: lessons.len().saturating_sub(chapters_for_epub.len()) as u32,
        checked: crate::store::now_unix(),
        added: 0,
        added_at: 0,
        pending: None,
    });
    let _ = records.save();
    Ok(dest)
}

// ---------------------------------------------------------------------------
// Slow Chinese (real https:// archive scraper + audio-synced EPUB 3 + SMIL)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct SlowEpisode {
    pub path: String,
    pub title: String,
    #[allow(dead_code)]
    pub has_timing: bool,
}

pub fn fetch_slow_chinese_catalogue() -> Result<Vec<SlowEpisode>, String> {
    let eps = slow_chinese_core::fetch_catalogue(&http_agent())?;
    Ok(eps
        .into_iter()
        .map(|e| {
            let has_timing = e.has_timing();
            SlowEpisode {
                path: e.path,
                title: e.title,
                has_timing,
            }
        })
        .collect())
}

fn mp3_duration_ms(mp3: &[u8]) -> Result<usize, String> {
    let (samples, rate) = crate::tts_engine::decode_mp3_mono(mp3.to_vec())?;
    if samples.is_empty() || rate == 0 {
        return Err("MP3 contains no playable audio".into());
    }
    Ok(((samples.len() as u64 * 1000) / u64::from(rate)).max(1) as usize)
}

pub fn download_slow_chinese_episode_opts(
    ep: &SlowEpisode,
    with_audio: bool,
) -> Result<PathBuf, String> {
    let dir = hanstat::models::cache_dir().join("slow-chinese");
    let core_ep = slow_chinese_core::Episode {
        path: ep.path.clone(),
        title: ep.title.clone(),
    };
    let imported = slow_chinese_core::import_with_duration(
        &http_agent(),
        &core_ep,
        with_audio,
        &dir,
        mp3_duration_ms,
    )?;
    Ok(imported.path)
}

// ---------------------------------------------------------------------------
// 두루책방 (Korean Duru) — canonical catalogue & strict SHA-256 verification
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DuruEdition {
    #[allow(dead_code)]
    pub id: u16,
    pub tier: u8,
    #[allow(dead_code)]
    pub file: &'static str,
    pub hash: &'static str,
    pub title: &'static str,
    pub credits: &'static str,
}

pub fn duru_catalogue() -> Vec<DuruEdition> {
    duru_core::EDITIONS
        .iter()
        .map(|e| DuruEdition {
            id: e.id,
            tier: e.tier,
            file: e.file,
            hash: e.hash,
            title: e.title,
            credits: e.credits,
        })
        .collect()
}

pub fn download_duru_edition(ed: &DuruEdition) -> Result<PathBuf, String> {
    let real =
        duru_core::by_hash(ed.hash).ok_or_else(|| format!("Unknown Duru edition {}", ed.title))?;
    let dir = hanstat::models::cache_dir().join("duru");
    real.download(&http_agent(), &dir)
}

// ---------------------------------------------------------------------------
// JJWXC (晋江文学城) — canonical URL parser + metadata + EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct JjwxcNovelPreview {
    pub id: String,
    pub title: String,
    pub author: String,
    pub free_chapters: Vec<(u32, String)>,
    pub vip_count: usize,
    pub novel: Option<jj_client::Novel>,
}

pub fn parse_jjwxc_novel_id(input: &str) -> Option<String> {
    jj_client::parse_novel_id(input)
}

fn jjwxc_client() -> jj_client::Client {
    jj_client::Client::new(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36".to_owned(),
        jj_client::Jar::default(),
        hanstat::models::cache_dir().join("jjwxc"),
    )
}

pub fn fetch_jjwxc_novel(novel_id: &str) -> Result<JjwxcNovelPreview, String> {
    let client = jjwxc_client();
    let novel = client.fetch_novel(novel_id)?;
    let mut free_chapters = Vec::new();
    let mut vip_count = 0usize;
    for ch in &novel.chapters {
        if ch.vip {
            vip_count += 1;
        } else {
            free_chapters.push((ch.number, ch.name.clone()));
        }
    }
    Ok(JjwxcNovelPreview {
        id: novel.id.clone(),
        title: novel.title.clone(),
        author: novel.author.clone(),
        free_chapters,
        vip_count,
        novel: Some(novel),
    })
}

/// Launch the embedded JJWXC WebView helper (`--jjwxc-web`) so the user can
/// sign in to their JJWXC account for VIP chapter access.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn open_jjwxc_signin_webview() -> Result<String, String> {
    let profile = hanstat::models::app_dir().join("jjwxc").join("webview");
    let _ = std::fs::create_dir_all(&profile);
    let mut web = hanstat::jjwxc_core::web::Web::start(&profile)?;
    web.load("https://my.jjwxc.net/login.php")?;
    web.show("Sign in to JJWXC (close window when signed in)")?;
    // Wait until the user closes the login window (up to 10 minutes)
    let deadline = std::time::Instant::now() + Duration::from_secs(600);
    while web.alive() && !web.take_closed() && std::time::Instant::now() < deadline {
        web.poll();
        std::thread::sleep(Duration::from_millis(120));
    }
    let cookies = web.cookies().unwrap_or_default();
    if cookies.is_empty() {
        Ok("JJWXC WebView closed".to_owned())
    } else {
        Ok(format!(
            "JJWXC session captured ({} cookies saved in WebView profile)",
            cookies.len()
        ))
    }
}

pub fn download_jjwxc_free_chapters(
    novel: &JjwxcNovelPreview,
    selected_nums: &[u32],
    include_notes: bool,
) -> Result<PathBuf, String> {
    let client = jjwxc_client();
    let targets: Vec<(u32, String)> = if selected_nums.is_empty() {
        novel.free_chapters.iter().take(25).cloned().collect()
    } else {
        novel
            .free_chapters
            .iter()
            .filter(|(n, _)| selected_nums.contains(n))
            .cloned()
            .collect()
    };
    let mut chapters_data = Vec::new();
    for (num, name) in &targets {
        if let jj_client::Fetch::Ok(text) = client.fetch_free_chapter(&novel.id, *num) {
            chapters_data.push((*num, name.clone(), text));
        }
        std::thread::sleep(Duration::from_millis(180));
    }
    if chapters_data.is_empty() {
        return Err("Could not download any selected chapters from JJWXC".to_owned());
    }
    if let Some(real_novel) = &novel.novel {
        let empty_note: Vec<String> = Vec::new();
        let mut ch_items: Vec<hanstat::jjwxc_core::epub::Chapter<'_>> = Vec::new();
        for (num, _, text) in &chapters_data {
            if let Some(info) = real_novel.chapters.iter().find(|c| c.number == *num) {
                ch_items.push(hanstat::jjwxc_core::epub::Chapter {
                    info,
                    paragraphs: &text.lines,
                    note: if include_notes {
                        &text.note
                    } else {
                        &empty_note
                    },
                });
            }
        }
        let now = crate::store::now_unix() as i64;
        let built = hanstat::jjwxc_core::epub::write(real_novel, None, &mut ch_items, now)?;
        let dir = hanstat::models::app_dir().join("jjwxc");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dest = dir.join(hanstat::jjwxc_core::store::file_name(
            &real_novel.title,
            &real_novel.id,
        ));
        hanstat::jjwxc_core::store::write_atomically(&dest, &built.bytes)?;
        return Ok(dest);
    }
    Err("Missing JJWXC novel metadata".to_owned())
}

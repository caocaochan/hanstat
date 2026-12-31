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
use hanstat_media::catalogues::jjwxc as jj_data;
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
    pub course: du_data::Course,
    pub title: String,
    pub level: String,
    pub level_rank: u8,
    pub kind: String,
    pub chapters: usize,
    pub free: bool,
}

static DU_SESSION_CACHE: std::sync::Mutex<Option<(std::time::Instant, du_api::Session)>> =
    std::sync::Mutex::new(None);
static DU_SHARED_CLIENT: std::sync::OnceLock<du_api::Client> = std::sync::OnceLock::new();

fn invalidate_du_session_cache() {
    if let Ok(mut g) = DU_SESSION_CACHE.lock() {
        *g = None;
    }
    if let Some(client) = DU_SHARED_CLIENT.get() {
        client.set_session(load_du_session());
    }
}

fn du_client(background: bool) -> du_api::Client {
    let sess = load_du_session();
    let base = DU_SHARED_CLIENT.get_or_init(|| du_api::Client::new(sess.clone()));
    base.set_session(sess);
    if background {
        base.background()
    } else {
        base.clone()
    }
}

pub fn release_duchinese_hold() {
    if let Some(client) = DU_SHARED_CLIENT.get() {
        client.release();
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
    let lv = course.level();
    let level = if lv == du_data::Level::Unknown {
        course
            .levels
            .first()
            .cloned()
            .unwrap_or_else(|| "All".to_owned())
    } else {
        lv.label().to_owned()
    };
    let level_rank = lv as u8;
    let chapters = course.lesson_count.max(1) as usize;
    let free = course.article.as_ref().is_some_and(|a| a.free);
    let title = course.title.clone();
    DuEntry {
        course,
        title,
        level,
        level_rank,
        kind,
        chapters,
        free,
    }
}

pub fn fetch_duchinese_catalogue() -> Result<Vec<DuEntry>, String> {
    let client = du_client(false);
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

/// Scan the desktop library (`(book_id, path)` pairs) and `duchinese.json` to find
/// every DuChinese course/article already imported, including EPUBs synced over
/// Dropbox or LAN from Android. Maps `(course_id, traditional) -> book_id`.
pub fn scan_imported_duchinese_books(
    books: &[(String, PathBuf)],
) -> std::collections::HashMap<(u64, bool), String> {
    let mut out = std::collections::HashMap::new();
    let records = du_store::Records::load();
    for rec in &records.books {
        if let Some((bid, _)) = books
            .iter()
            .find(|(_, p)| du_store::same_file(p, &rec.path))
        {
            out.insert((rec.course.id, rec.traditional), bid.clone());
        }
    }
    for (bid, path) in books {
        let is_epub = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if !is_epub {
            continue;
        }
        if let Some((course_id, traditional)) =
            hanstat_reading_core::epub::duchinese_urn_of_epub(path)
        {
            out.entry((course_id, traditional))
                .or_insert_with(|| bid.clone());
        }
    }
    out
}

/// Import a DuChinese story/course/article as a real EPUB (plus native `.crd`
/// and chapter audio when requested) using `hanstat::duchinese_core::epub::build`.
#[allow(dead_code)]
pub fn import_duchinese_course(
    course: &du_data::Course,
    traditional: bool,
    translations: bool,
    with_audio: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PathBuf, String> {
    let check = || {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            Err("DuChinese import cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    let client = du_client(false);
    let root = du_store::cache_root();
    let lessons = du_data::in_order(
        client
            .lessons(course)
            .map_err(|e| format!("Failed to fetch chapters: {e:?}"))?,
    );
    let _ = du_store::Chapters {
        fetched: crate::store::now_unix(),
        lessons: lessons.clone(),
    }
    .save(&root, course.id);
    let mut chapters_for_epub = Vec::new();
    for lesson in &lessons {
        check()?;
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
        check()?;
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
    check()?;
    if chapters_for_epub.is_empty() {
        return Err(
            "No accessible chapters found (premium stories require a signed-in DuChinese account)"
                .to_owned(),
        );
    }
    let cover_bytes = du_data::epub_cover_url(course).and_then(|url| {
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
            label: du_data::epub_chapter_label(i, &l.title),
            text: t,
        })
        .collect();
    let modified = du_data::epub_modified(lessons.iter().map(|l| l.release_at.as_deref()));
    let source = du_data::epub_source_url(course);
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
    let dir = hanstat::settings::Settings::load().duchinese.folder();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(du_store::file_name(&course.title, traditional));
    let mut staged = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut staged, &epub_bytes).map_err(|e| e.to_string())?;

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
    // Different titles can finish downloading at once while the catalogue stays open.
    static RECORD_UPDATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = RECORD_UPDATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = du_store::Records::load();
    check()?;
    if let Some(previous) = records
        .books
        .iter()
        .find(|r| r.course.id == course.id && r.traditional == traditional)
        && previous
            .chapters
            .iter()
            .any(|old| !chapter_recs.iter().any(|next| next.lesson == old.lesson))
    {
        return Err("Update incomplete. Kept the edition with all downloaded chapters.".into());
    }
    staged
        .persist(&dest)
        .map_err(|e| format!("Write EPUB failed: {e}"))?;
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
    records.save()?;
    Ok(dest)
}

/// Fetch (or read from cache) the cover image bytes for a DuChinese course.
pub fn fetch_duchinese_cover_bytes(course: &du_data::Course) -> Option<Vec<u8>> {
    let url = du_data::epub_cover_url(course)?;
    let root = du_store::cache_root();
    let p = du_store::cover_path(&root, course.id);
    if let Some(cached) = du_store::read_cached(&p) {
        return Some(cached);
    }
    let client = du_client(false);
    let bytes = client.file(url).ok()?;
    let _ = du_store::write_cached(&p, &bytes);
    Some(bytes)
}

/// Download any missing chapter audio MP3s (and `.crd` timing files) for an
/// already-imported DuChinese course, updating `duchinese.json` in place.
pub fn download_duchinese_missing_audio(
    course: &du_data::Course,
    traditional: bool,
) -> Result<usize, String> {
    let client = du_client(false);
    let root = du_store::cache_root();
    let lessons = du_data::in_order(
        client
            .lessons(course)
            .map_err(|e| format!("Failed to fetch chapters: {e:?}"))?,
    );
    let mut downloaded = 0usize;
    let mut audio_hashes: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for lesson in &lessons {
        if let Some(crd_url) = lesson.crd_url.as_deref() {
            let hash = du_data::crd_hash(crd_url);
            let crd_path = du_store::crd_path(&root, &lesson.id, hash);
            if !crd_path.is_file()
                && let Ok(b) = client.file(crd_url)
            {
                let _ = du_store::write_cached(&crd_path, &b);
            }
        }
        if let Some(audio_url) = lesson.audio_url.as_deref() {
            let ahash = du_data::audio_hash(audio_url);
            let apath = du_store::audio_path(&root, &lesson.id, ahash);
            if !apath.is_file()
                && let Ok(abytes) = client.file(audio_url)
            {
                let _ = du_store::write_cached(&apath, &abytes);
                downloaded += 1;
            }
            if apath.is_file() {
                audio_hashes.insert(lesson.id.clone(), ahash.to_owned());
            }
        }
    }
    if !audio_hashes.is_empty() {
        let mut records = du_store::Records::load();
        if let Some(rec) = records
            .books
            .iter_mut()
            .find(|r| r.course.id == course.id && r.traditional == traditional)
        {
            rec.audio = true;
            for ch in &mut rec.chapters {
                if let Some(h) = audio_hashes.get(&ch.lesson) {
                    ch.audio = h.clone();
                }
            }
            let _ = records.save();
        }
    }
    Ok(downloaded)
}

/// Cached chapter list freshness window for DuChinese fit estimates (7 days).
const DU_ESTIMATE_LESSONS_FOR: u64 = 7 * 24 * 3600;

/// Inputs needed to estimate how much of a DuChinese story/article the user knows.
#[derive(Clone)]
pub struct DuEstimateInputs {
    pub key: String,
    pub knowledge: std::sync::Arc<hanstat::anki::Knowledge>,
    pub kind: hanstat::segment::SegmenterKind,
    pub user_words: Vec<String>,
    pub known_words: Vec<String>,
    pub skip_hapax: bool,
    pub fold_chars: bool,
    pub traditional: bool,
}

/// Result of attempting to estimate a single DuChinese title.
#[derive(Clone, Debug)]
pub enum DuEstimateResult {
    /// Estimate computed or confirmed up-to-date.
    Ready(du_store::Estimate),
    /// No readable chapter text available without fetching (or requires subscription).
    Unavailable,
}

pub fn duchinese_estimate_matches(est: &du_store::Estimate, inputs_key: &str) -> bool {
    !inputs_key.is_empty()
        && est
            .key
            .strip_prefix(inputs_key)
            .is_some_and(|rest| rest.starts_with('|'))
}

pub fn load_cached_duchinese_estimates() -> std::collections::BTreeMap<u64, du_store::Estimate> {
    du_store::load_estimates(&du_store::cache_root())
}

pub fn save_cached_duchinese_estimates(
    estimates: &std::collections::BTreeMap<u64, du_store::Estimate>,
) {
    let _ = du_store::save_estimates(&du_store::cache_root(), estimates);
}

/// Build the snapshot of Chinese vocabulary knowledge and segmentation settings
/// used to compute DuChinese fit estimates. Returns `(inputs, has_knowledge)`.
pub fn build_duchinese_estimate_inputs(
    known: &hanstat::known::Settings,
    settings: &hanstat::settings::Settings,
    preferred_segmenter: hanstat::segment::SegmenterKind,
    traditional: bool,
) -> (DuEstimateInputs, bool) {
    use hanstat::segment::{self, SegmenterKind};
    use hanstat_reading_core::lang::Lang;

    let (knowledge, summary) = crate::stats_engine::load_combined_knowledge(known, Lang::Zh);
    let has_knowledge = summary.total_words > 0 || summary.total_chars > 0;
    let fold_chars = knowledge.fold;
    // Never block background estimates downloading the LTP model; use LTP if cached, else Jieba.
    let kind = match preferred_segmenter {
        SegmenterKind::Jieba => SegmenterKind::Jieba,
        _ if segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached()) => {
            SegmenterKind::Ltp
        }
        _ => SegmenterKind::Jieba,
    };
    let dig = crate::stats_engine::lang_inputs_digest(Lang::Zh, settings, known, &knowledge);
    let script_flag = u8::from(!fold_chars && traditional);
    let key = format!(
        "{}:{}:{}:{script_flag}",
        dig.analysis,
        dig.coverage,
        kind.label()
    );
    let user_words = crate::stats_engine::user_words_for(Lang::Zh, known);
    let known_words = known.segmenter_words();
    (
        DuEstimateInputs {
            key,
            knowledge,
            kind,
            user_words,
            known_words,
            skip_hapax: settings.skip_hapax,
            fold_chars,
            traditional,
        },
        has_knowledge,
    )
}

/// Percent of running words of a DuChinese chapter/article known, matching Library
/// coverage (excluding discovered/user names and applying `skip_hapax`).
pub fn duchinese_known_share(
    text: &du_data::Text,
    inputs: &DuEstimateInputs,
) -> Result<f64, String> {
    use hanstat::anki::BookCoverage;
    use hanstat::extract::{Book, Section, SectionKind};
    use hanstat::{analyze, discover};
    use hanstat_reading_core::lang::Lang;

    let mut paragraphs: Vec<String> = text.heading.iter().cloned().collect();
    paragraphs.extend(text.paragraphs.iter().map(|p| p.text.clone()));
    if paragraphs.is_empty() {
        return Err("Chapter contains no readable Chinese text".to_owned());
    }
    let book = Book {
        title: None,
        format: "EPUB",
        lang: Lang::Zh,
        locale: None,
        sections: vec![Section {
            label: "1".into(),
            href: None,
            kind: SectionKind::Body,
            paragraphs,
        }],
        notes: Vec::new(),
        cover: None,
    };
    let prep = analyze::analyze_book(
        &book,
        inputs.kind,
        &inputs.user_words,
        &inputs.known_words,
        &|_, _| {},
    )?;
    let report = analyze::build_report(&book, &prep, &[true], inputs.fold_chars);
    let mut have: std::collections::HashSet<String> = inputs.user_words.iter().cloned().collect();
    have.extend(report.auto_names.iter().cloned());
    let mut names: std::collections::HashSet<String> = have.clone();
    names.extend(
        discover::discover(
            &book,
            &[true],
            &report.word_freq,
            &have,
            &hanstat::analyze::discover_options(&report),
        )
        .into_iter()
        .filter(|c| c.recommended)
        .map(|c| c.word),
    );
    let cov = BookCoverage::compute(
        &inputs.knowledge,
        &report.char_freq,
        &report.word_freq,
        &names,
        inputs.skip_hapax,
    );
    Ok(cov.running_words.percent())
}

/// Estimate vocabulary coverage for a single DuChinese title using its first
/// readable chapter (or the full article). When `allow_fetch` is false, only
/// cached chapter lists and `.crd` files on disk are consulted.
pub fn estimate_duchinese_course(
    course: &du_data::Course,
    inputs: &DuEstimateInputs,
    existing: Option<&du_store::Estimate>,
    allow_fetch: bool,
    background: bool,
) -> Result<DuEstimateResult, du_api::Error> {
    let root = du_store::cache_root();
    let now = crate::store::now_unix();
    let kept = du_store::Chapters::load(&root, course.id);
    let signed_in = duchinese_signed_in();

    let kept_is_fresh = |ch: &du_store::Chapters| match ch.lessons.iter().find(|l| l.readable()) {
        Some(l) if du_store::crd_path(&root, &l.id, l.crd_hash()).is_file() => true,
        Some(_) => now.saturating_sub(ch.fetched) < DU_ESTIMATE_LESSONS_FOR,
        None => !signed_in && now.saturating_sub(ch.fetched) < DU_ESTIMATE_LESSONS_FOR,
    };

    let client = if allow_fetch {
        Some(du_client(background))
    } else {
        None
    };

    let lessons = match kept {
        Some(ch) if !allow_fetch || kept_is_fresh(&ch) => ch.lessons,
        None if !allow_fetch => return Ok(DuEstimateResult::Unavailable),
        _ => {
            let fetched = client.as_ref().expect("allow_fetch").lessons(course)?;
            let _ = du_store::Chapters {
                fetched: now,
                lessons: fetched.clone(),
            }
            .save(&root, course.id);
            fetched
        }
    };

    let Some((idx, first)) = lessons.iter().enumerate().find(|(_, l)| l.readable()) else {
        return Ok(DuEstimateResult::Unavailable);
    };
    let hash = first.crd_hash();
    let full_key = format!("{}|{}", inputs.key, hash);
    if let Some(prev) = existing
        && prev.key == full_key
    {
        return Ok(DuEstimateResult::Ready(prev.clone()));
    }

    let crd_path = du_store::crd_path(&root, &first.id, hash);
    let crd_bytes = if let Some(b) = du_store::read_cached(&crd_path) {
        b
    } else if allow_fetch {
        let Some(url) = first.crd_url.as_deref() else {
            return Ok(DuEstimateResult::Unavailable);
        };
        let b = client.as_ref().expect("allow_fetch").file(url)?;
        let _ = du_store::write_cached(&crd_path, &b);
        b
    } else {
        return Ok(DuEstimateResult::Unavailable);
    };

    let crd = du_data::Crd::parse(&crd_bytes).map_err(du_api::Error::Other)?;
    let text = du_data::text(&crd, inputs.traditional);
    let percent = duchinese_known_share(&text, inputs).map_err(du_api::Error::Other)?;
    Ok(DuEstimateResult::Ready(du_store::Estimate {
        key: full_key,
        percent,
        chapter: idx as u32 + 1,
    }))
}

pub fn duchinese_error_pauses_background(err: &du_api::Error) -> bool {
    matches!(
        err,
        du_api::Error::Blocked { .. }
            | du_api::Error::Offline(_)
            | du_api::Error::SignedOut
            | du_api::Error::Stopped
    )
}

/// Estimated Korean vocabulary coverage for a 두루책방 book before importing.
#[derive(Clone, Debug)]
pub struct DuruCoverageEstimate {
    pub coverage_pct: f64,
    pub total_chars: u64,
    pub unknown_unique_words: u64,
}

/// Download (or reuse cached) Duru EPUB and estimate Korean vocabulary coverage
/// against the user's current Korean `Knowledge`.
pub fn estimate_duru_coverage(
    ed: &DuruEdition,
    knowledge: &hanstat::anki::Knowledge,
) -> Result<DuruCoverageEstimate, String> {
    let path = download_duru_edition(ed)?;
    let opts = hanstat::extract::InputOptions {
        encoding: hanstat::extract::EncodingChoice::Auto,
        language: hanstat::extract::LanguageChoice::Korean,
    };
    let book = opts.load(&path, None)?;
    let prep = hanstat::analyze::analyze_book(
        &book,
        hanstat::segment::SegmenterKind::Kiwi,
        &[],
        &[],
        &|_, _| {},
    )?;
    let included = vec![true; book.sections.len()];
    let report = hanstat::analyze::build_report(&book, &prep, &included, false);
    let cov = hanstat::anki::BookCoverage::compute(
        knowledge,
        &report.char_freq,
        &report.word_freq,
        &Default::default(),
        false,
    );
    let unknown_unique_words = cov
        .unique_words
        .total
        .saturating_sub(cov.unique_words.known);
    Ok(DuruCoverageEstimate {
        coverage_pct: cov.running_words.percent(),
        total_chars: report.han_total,
        unknown_unique_words,
    })
}

// ---------------------------------------------------------------------------
// Slow Chinese (real https:// archive scraper + audio-synced EPUB 3 + SMIL)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SlowEpisode {
    pub path: String,
    pub title: String,
    #[allow(dead_code)]
    pub has_timing: bool,
}

pub fn cached_slow_archive() -> Vec<SlowEpisode> {
    hanstat::saver::load_json(&slow_archive_path()).unwrap_or_default()
}

fn slow_archive_path() -> PathBuf {
    hanstat::models::cache_dir()
        .join("slow-chinese")
        .join("archive.json")
}

pub fn slow_episode_key(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut opf = String::new();
    zip.by_name("OEBPS/content.opf")
        .ok()?
        .take(512 * 1024)
        .read_to_string(&mut opf)
        .ok()?;
    let key = opf
        .split_once(slow_chinese_core::EPUB_ID_PREFIX)?
        .1
        .split_once('<')?
        .0;
    Some(key.replace("&amp;", "&"))
}

pub fn fetch_slow_chinese_catalogue() -> Result<Vec<SlowEpisode>, String> {
    let eps = slow_chinese_core::fetch_catalogue(&http_agent())?;
    if eps.is_empty() {
        return Err("The archive returned no episodes.".into());
    }
    let entries: Vec<_> = eps
        .into_iter()
        .map(|e| {
            let has_timing = e.has_timing();
            SlowEpisode {
                path: e.path,
                title: e.title,
                has_timing,
            }
        })
        .collect();
    if let Ok(bytes) = serde_json::to_vec(&entries) {
        let _ = hanstat::saver::write(&slow_archive_path(), bytes);
    }
    Ok(entries)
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
    pub bytes: u64,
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
            bytes: e.bytes,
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
    duru_core::download(real, &http_agent(), &dir)
}

// ---------------------------------------------------------------------------
// JJWXC (晋江文学城) — canonical URL parser + metadata + EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct JjwxcNovelPreview {
    pub id: String,
    pub title: String,
    pub author: String,
    pub free_count: usize,
    pub vip_count: usize,
    pub novel: jj_client::Novel,
    pub saved_chapters: Vec<u32>,
    /// What was downloaded, if the book is in the Library.
    pub saved: Option<hanstat::jjwxc_core::store::BookState>,
    /// Chapters of the book that an earlier version saved without some of their
    /// text or the author's blank lines.
    pub incomplete: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct JjwxcDownloadOutcome {
    pub path: Option<PathBuf>,
    pub book_id: Option<String>,
    pub before: Option<JjwxcReplaced>,
    pub message: String,
    pub problem: bool,
    pub signed_out: bool,
}

/// The Library book a rebuilt one takes the place of.
#[derive(Clone, Debug)]
pub struct JjwxcReplaced {
    pub id: String,
    /// The new spine index of each old one.
    pub spine: Vec<u32>,
    /// How the text moved in the chapters fetched again, by new spine index.
    pub moves: std::collections::BTreeMap<u32, jj_data::TextMoves>,
}

/// Canonical JJWXC encrypted session slot (`jjwxc.session`, matching legacy DPAPI migration).
pub const JJ_SESSION_SLOT: Slot = Slot {
    what: "JJWXC session",
    target: "Yedu/JJWXC",
    file: "jjwxc.session",
    entropy: b"hanstat jjwxc session",
    service: "hanstat: JJWXC",
    account: "jjwxc-session",
    purpose: "jjwxc-session",
    label: "hanstat: JJWXC session",
};

const JJWXC_LOGIN_URL: &str = hanstat_media::catalogues::jjwxc::LOGIN_URL;
const JJWXC_DEFAULT_UA: &str = hanstat_media::catalogues::jjwxc::DESKTOP_UA;

/// Serialize access to the `--jjwxc-web` helper so two WebView instances never
/// contend for the same profile directory.
static JJ_WEBVIEW_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const JJ_LOGIN_PROBE: &str = hanstat_media::catalogues::jjwxc::LOGIN_PROBE_JS;
const JJ_VIP_PROBE: &str = hanstat_media::catalogues::jjwxc::VIP_PROBE_JS;

fn jjwxc_webview_profile() -> PathBuf {
    hanstat::models::app_dir().join("jjwxc").join("webview")
}

fn load_jj_session_cookies() -> Option<std::collections::BTreeMap<String, String>> {
    let text = JJ_SESSION_SLOT.load().ok()??;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let cookies: std::collections::BTreeMap<String, String> =
        serde_json::from_value(v.get("cookies")?.clone()).ok()?;
    (!cookies.is_empty()).then_some(cookies)
}

fn save_jj_session_cookies(
    cookies: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    if cookies.is_empty() {
        return Ok(());
    }
    let payload = serde_json::json!({
        "savedAt": crate::store::now_unix(),
        "cookies": cookies,
    });
    JJ_SESSION_SLOT.store(&payload.to_string())
}

fn jjwxc_client_with(
    user_agent: Option<&str>,
    cookies: std::collections::BTreeMap<String, String>,
) -> jj_client::Client {
    let jar = jj_client::Jar::default();
    if !cookies.is_empty() {
        jar.set_all(cookies);
    }
    jj_client::Client::new(
        user_agent
            .filter(|u| !u.is_empty())
            .unwrap_or(JJWXC_DEFAULT_UA)
            .to_owned(),
        jar,
        hanstat::models::cache_dir().join("jjwxc"),
    )
}

fn jjwxc_client() -> jj_client::Client {
    jjwxc_client_with(None, load_jj_session_cookies().unwrap_or_default())
}

/// Restore any cookies saved in `JJ_SESSION_SLOT` that the WebView jar lost,
/// and return the merged cookie map (WebView wins on clashes).
fn sync_webview_cookies(
    web: &mut hanstat::jjwxc_core::web::Web,
) -> std::collections::BTreeMap<String, String> {
    let saved = load_jj_session_cookies();
    let current = web.cookies().unwrap_or_default();
    if let Some(saved) = &saved {
        let missing: std::collections::BTreeMap<String, String> = saved
            .iter()
            .filter(|(k, _)| !current.contains_key(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !missing.is_empty()
            && let Err(e) = web.set_cookies(&missing)
        {
            eprintln!("JJWXC: {e}");
        }
    }
    let fresh = web.cookies().unwrap_or(current);
    let mut merged = saved.unwrap_or_default();
    merged.extend(fresh);
    merged
}

pub fn parse_jjwxc_novel_id(input: &str) -> Option<String> {
    jj_client::parse_novel_id(input)
}

pub fn fetch_jjwxc_novel(novel_id: &str) -> Result<JjwxcNovelPreview, String> {
    let client = jjwxc_client();
    let novel = client.fetch_novel(novel_id)?;
    let free_count = novel
        .chapters
        .iter()
        .filter(|c| !c.vip && c.available)
        .count();
    let vip_count = novel
        .chapters
        .iter()
        .filter(|c| c.vip && c.available)
        .count();
    let state = hanstat::jjwxc_core::store::Store::new().state(&novel.id);
    let saved_chapters = state
        .as_ref()
        .map(|s| s.chapters.clone())
        .unwrap_or_default();
    let incomplete = state
        .as_ref()
        .map(|s| hanstat::jjwxc_core::store::Store::new().incomplete(s, &novel))
        .unwrap_or_default();
    Ok(JjwxcNovelPreview {
        id: novel.id.clone(),
        title: novel.title.clone(),
        author: novel.author.clone(),
        free_count,
        vip_count,
        novel,
        saved_chapters,
        saved: state,
        incomplete,
    })
}

/// Check whether the user currently has a valid JJWXC session, checking the
/// saved encrypted slot first and falling back to any cookies already present
/// in the persistent WebView profile.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn check_jjwxc_session() -> Result<bool, String> {
    let saved = load_jj_session_cookies();
    if let Some(ref cookies) = saved {
        match jjwxc_client_with(None, cookies.clone()).check_signed_in() {
            Ok(true) => return Ok(true),
            Err(_) => return Ok(true), // offline: keep signed-in status
            Ok(false) => {}
        }
    }
    let profile = jjwxc_webview_profile();
    if !profile.exists() {
        return Ok(false);
    }
    let _guard = JJ_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut web = hanstat::jjwxc_core::web::Web::start(&profile)?;
    let current = web.cookies().unwrap_or_default();
    if current.is_empty() {
        return Ok(false);
    }
    let client = jjwxc_client_with(Some(&web.user_agent), current.clone());
    match client.check_signed_in() {
        Ok(true) => {
            if let Err(e) = save_jj_session_cookies(&current) {
                eprintln!("JJWXC: can't save the sign-in: {e}");
            }
            Ok(true)
        }
        Ok(false) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Launch the embedded JJWXC WebView helper (`--jjwxc-web`) so the user can
/// sign in to their JJWXC account for VIP chapter access. Automatically detects
/// completed sign-in, saves the session cookies, and closes the WebView.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn open_jjwxc_signin_webview() -> Result<bool, String> {
    let _guard = JJ_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let profile = jjwxc_webview_profile();
    let _ = std::fs::create_dir_all(&profile);
    let mut web = hanstat::jjwxc_core::web::Web::start(&profile)?;

    // If the WebView profile (or restored slot) already holds a valid session,
    // capture and persist it immediately without forcing the user to sign in again.
    let initial = sync_webview_cookies(&mut web);
    if !initial.is_empty()
        && jjwxc_client_with(Some(&web.user_agent), initial.clone())
            .check_signed_in()
            .unwrap_or(false)
    {
        if let Err(e) = save_jj_session_cookies(&initial) {
            eprintln!("JJWXC: can't save the sign-in: {e}");
        }
        return Ok(true);
    }

    web.load(JJWXC_LOGIN_URL)?;
    web.show("Sign in to JJWXC · 夜读")?;

    let deadline = std::time::Instant::now() + Duration::from_secs(600);
    let mut last_check = std::time::Instant::now();
    while web.alive() && !web.take_closed() && std::time::Instant::now() < deadline {
        web.poll();
        if last_check.elapsed() >= Duration::from_millis(1200) {
            last_check = std::time::Instant::now();
            if let Some(s) = web.eval(JJ_LOGIN_PROBE, Duration::from_secs(3))
                && s["ready"] == "complete"
                && s["form"] != true
                && s["code"] != true
                && s["challenge"] != true
                && s["host"].as_str().unwrap_or("").ends_with("jjwxc.net")
            {
                let current = web.cookies().unwrap_or_default();
                if !current.is_empty()
                    && jjwxc_client_with(Some(&web.user_agent), current.clone())
                        .check_signed_in()
                        .unwrap_or(false)
                {
                    if let Err(e) = save_jj_session_cookies(&current) {
                        eprintln!("JJWXC: can't save the sign-in: {e}");
                    }
                    let _ = web.hide();
                    return Ok(true);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    // Even if the user closed the window manually, check if they finished signing in.
    if web.alive() {
        let current = web.cookies().unwrap_or_default();
        if !current.is_empty()
            && jjwxc_client_with(Some(&web.user_agent), current.clone())
                .check_signed_in()
                .unwrap_or(false)
        {
            if let Err(e) = save_jj_session_cookies(&current) {
                eprintln!("JJWXC: can't save the sign-in: {e}");
            }
            return Ok(true);
        }
    }
    Ok(false)
}

/// Outcome from one step of the native JJWXC sign-in / device-code session.
#[derive(Clone, Debug)]
pub enum JjwxcNativeAuthOutcome {
    Success,
    CodeRequired {
        target: String,
        via_phone: bool,
        error: Option<String>,
    },
    Failed(String),
}

/// Commands sent to the persistent native JJWXC WebView login worker.
pub enum JjwxcAuthCmd {
    SendCode(std::sync::mpsc::Sender<Result<String, String>>),
    CodeStatus(std::sync::mpsc::Sender<(u64, Option<String>)>),
    VerifyCode {
        code: String,
        reply: std::sync::mpsc::Sender<JjwxcNativeAuthOutcome>,
    },
    Close,
}

fn take_jjwxc_alert(web: &mut hanstat::jjwxc_core::web::Web) -> Option<String> {
    let v = web.eval("window.__yeduAlerts?.shift() || ''", Duration::from_secs(2))?;
    let text = v.as_str()?.trim();
    (!text.is_empty()).then(|| text.chars().take(500).collect())
}

fn jjwxc_await_login_result(
    web: &mut hanstat::jjwxc_core::web::Web,
    baseline_err: &str,
) -> JjwxcNativeAuthOutcome {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while web.alive() && std::time::Instant::now() < deadline {
        web.poll();
        if let Some(s) = web.eval(JJ_LOGIN_PROBE, Duration::from_secs(3)) {
            if s["ready"] != "complete" {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            let alert = take_jjwxc_alert(web);
            if s["code"] == true {
                let target = s["target"].as_str().unwrap_or("").trim().to_owned();
                let via_phone = s["viaPhone"] == true;
                let err_txt = s["err"].as_str().unwrap_or("").trim().to_owned();
                let error = alert.or_else(|| {
                    (!err_txt.is_empty() && err_txt != baseline_err).then_some(err_txt)
                });
                return JjwxcNativeAuthOutcome::CodeRequired {
                    target,
                    via_phone,
                    error,
                };
            }
            if let Some(message) = alert {
                return JjwxcNativeAuthOutcome::Failed(message);
            }
            if s["challenge"] == true {
                let _ = web.show("Complete JJWXC verification · 夜读");
                let cap_deadline = std::time::Instant::now() + Duration::from_secs(180);
                while web.alive() && !web.take_closed() && std::time::Instant::now() < cap_deadline
                {
                    web.poll();
                    if let Some(cs) = web.eval(JJ_LOGIN_PROBE, Duration::from_secs(3))
                        && cs["ready"] == "complete"
                    {
                        if cs["code"] == true {
                            let _ = web.hide();
                            return JjwxcNativeAuthOutcome::CodeRequired {
                                target: cs["target"].as_str().unwrap_or("").trim().to_owned(),
                                via_phone: cs["viaPhone"] == true,
                                error: None,
                            };
                        }
                        if cs["form"] != true && cs["challenge"] != true {
                            let cookies = web.cookies().unwrap_or_default();
                            if !cookies.is_empty()
                                && jjwxc_client_with(Some(&web.user_agent), cookies.clone())
                                    .check_signed_in()
                                    .unwrap_or(false)
                            {
                                let _ = save_jj_session_cookies(&cookies);
                                let _ = web.hide();
                                return JjwxcNativeAuthOutcome::Success;
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                return JjwxcNativeAuthOutcome::Failed(
                    "JJWXC verification was cancelled before completing.".to_owned(),
                );
            }
            let err_txt = s["err"].as_str().unwrap_or("").trim().to_owned();
            if !err_txt.is_empty() && err_txt != baseline_err && s["form"] == true {
                return JjwxcNativeAuthOutcome::Failed(err_txt);
            }
            if s["form"] != true && s["host"].as_str().unwrap_or("").ends_with("jjwxc.net") {
                let cookies = web.cookies().unwrap_or_default();
                if !cookies.is_empty()
                    && jjwxc_client_with(Some(&web.user_agent), cookies.clone())
                        .check_signed_in()
                        .unwrap_or(false)
                {
                    let _ = save_jj_session_cookies(&cookies);
                    return JjwxcNativeAuthOutcome::Success;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let cookies = web.cookies().unwrap_or_default();
    if !cookies.is_empty()
        && jjwxc_client_with(Some(&web.user_agent), cookies.clone())
            .check_signed_in()
            .unwrap_or(false)
    {
        let _ = save_jj_session_cookies(&cookies);
        return JjwxcNativeAuthOutcome::Success;
    }
    JjwxcNativeAuthOutcome::Failed(
        "JJWXC sign-in timed out. You can also try “Open WebView login”.".to_owned(),
    )
}

/// Start a native JJWXC email/password sign-in driven through the embedded WebView.
/// If JJWXC requires a new-device verification code, keeps the WebView session
/// alive on a background thread and returns a command channel for `SendCode` / `VerifyCode`.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn start_jjwxc_native_signin(
    email: String,
    password: String,
) -> (
    JjwxcNativeAuthOutcome,
    Option<std::sync::mpsc::Sender<JjwxcAuthCmd>>,
) {
    let (init_tx, init_rx) = std::sync::mpsc::channel();
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<JjwxcAuthCmd>();
    let cmd_tx_ret = cmd_tx.clone();
    std::thread::Builder::new()
        .name("yedu-jjwxc-auth".into())
        .spawn(move || {
            let _guard = JJ_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let profile = jjwxc_webview_profile();
            let _ = std::fs::create_dir_all(&profile);
            let mut web = match hanstat::jjwxc_core::web::Web::start(&profile) {
                Ok(w) => w,
                Err(e) => {
                    let _ = init_tx.send(JjwxcNativeAuthOutcome::Failed(format!(
                        "Could not start JJWXC WebView: {e}"
                    )));
                    return;
                }
            };
            let initial = sync_webview_cookies(&mut web);
            if !initial.is_empty()
                && jjwxc_client_with(Some(&web.user_agent), initial.clone())
                    .check_signed_in()
                    .unwrap_or(false)
            {
                let _ = save_jj_session_cookies(&initial);
                let _ = init_tx.send(JjwxcNativeAuthOutcome::Success);
                return;
            }
            if let Err(e) = web.load(JJWXC_LOGIN_URL) {
                let _ = init_tx.send(JjwxcNativeAuthOutcome::Failed(e));
                return;
            }
            // Wait for login form
            let mut ready = false;
            for _ in 0..45 {
                web.poll();
                if let Some(s) = web.eval(JJ_LOGIN_PROBE, Duration::from_secs(3))
                    && s["ready"] == "complete"
                {
                    if s["form"] == true && s["code"] != true {
                        ready = true;
                        break;
                    }
                    if s["form"] != true {
                        let cookies = web.cookies().unwrap_or_default();
                        if !cookies.is_empty()
                            && jjwxc_client_with(Some(&web.user_agent), cookies.clone())
                                .check_signed_in()
                                .unwrap_or(false)
                        {
                            let _ = save_jj_session_cookies(&cookies);
                            let _ = init_tx.send(JjwxcNativeAuthOutcome::Success);
                            return;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            if !ready {
                let _ = init_tx.send(JjwxcNativeAuthOutcome::Failed(
                    "Could not load the JJWXC login form. Try “Open WebView login”.".to_owned(),
                ));
                return;
            }
            let email_js = serde_json::to_string(&email).unwrap_or_else(|_| "\"\"".to_owned());
            let pass_js = serde_json::to_string(&password).unwrap_or_else(|_| "\"\"".to_owned());
            let fill_js = format!(
                r#"(() => {{
                  const f = document.getElementById('login');
                  const u = document.getElementById('loginname');
                  const p = document.getElementById('loginpass');
                  if (!f || !u || !p) return 'missing';
                  window.__yeduAlerts = [];
                  window.alert = msg => window.__yeduAlerts.push(String(msg));
                  u.value = {email_js};
                  p.value = {pass_js};
                  const rule = document.getElementById('login_registerRule'); if (rule) rule.checked = true;
                  const keep = f.querySelector('input[name=cookietime]'); if (keep) keep.checked = true;
                  const err = document.getElementById('errormessage'); if (err) err.innerHTML = '';
                  const rid = f.querySelector('.shumei_captcha_rid');
                  if (document.getElementById('captcha_wrapper') && rid && !rid.value) {{
                    const t = setInterval(() => {{
                      if (!rid.value) return;
                      clearInterval(t);
                      document.getElementById('login_button').click();
                    }}, 300);
                    return 'captcha';
                  }}
                  document.getElementById('login_button').click();
                  return 'ok';
                }})()"#
            );
            let res = web.eval(&fill_js, Duration::from_secs(4));
            if res.as_ref().and_then(|v| v.as_str()) == Some("captcha") {
                let _ = web.show("Complete JJWXC verification · 夜读");
            }
            let outcome = jjwxc_await_login_result(&mut web, "");
            let keep_alive = matches!(outcome, JjwxcNativeAuthOutcome::CodeRequired { .. });
            let _ = init_tx.send(outcome);
            if !keep_alive {
                return;
            }
            // Wait for device-code commands until signed in, closed, or 10 minutes elapse.
            let session_deadline = std::time::Instant::now() + Duration::from_secs(600);
            while web.alive() && std::time::Instant::now() < session_deadline {
                web.poll();
                match cmd_rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(JjwxcAuthCmd::CodeStatus(reply)) => {
                        let Some(state) = web.eval(JJ_LOGIN_PROBE, Duration::from_secs(2)) else { continue };
                        let alert = take_jjwxc_alert(&mut web);
                        let _ = reply.send((state["countdown"].as_u64().unwrap_or_default(), alert));
                    }
                    Ok(JjwxcAuthCmd::SendCode(reply)) => {
                        let js = r#"(() => {
                          window.__yeduAlerts ||= [];
                          window.alert = msg => window.__yeduAlerts.push(String(msg));
                          if (typeof getCodeDevice === 'function') { getCodeDevice(); return 'ok'; }
                          const b = document.querySelector('.sendcode'); if (b) { b.click(); return 'ok'; }
                          return 'none';
                        })()"#;
                        let v = web.eval(js, Duration::from_secs(4));
                        if v.as_ref().and_then(|x| x.as_str()) == Some("ok") {
                            let _ = reply.send(Ok("Verification code requested from JJWXC.".to_owned()));
                        } else {
                            let _ = reply.send(Err("Could not find the Send Code button on JJWXC.".to_owned()));
                        }
                    }
                    Ok(JjwxcAuthCmd::VerifyCode { code, reply }) => {
                        let before_err = web
                            .eval(JJ_LOGIN_PROBE, Duration::from_secs(3))
                            .and_then(|v| v["err"].as_str().map(str::to_owned))
                            .unwrap_or_default();
                        let code_js = serde_json::to_string(&code).unwrap_or_else(|_| "\"\"".to_owned());
                        let verify_js = format!(
                            r#"(() => {{
                              const i = document.getElementById('checkdevicecode');
                              if (!i) return 'missing';
                              i.value = {code_js};
                              if (window.jQuery) jQuery(i).trigger('input');
                              const b = document.getElementById('login_button');
                              if (b) {{ b.removeAttribute('disabled'); b.click(); }}
                              return 'ok';
                            }})()"#
                        );
                        let _ = web.eval(&verify_js, Duration::from_secs(4));
                        let out = jjwxc_await_login_result(&mut web, &before_err);
                        let done = matches!(out, JjwxcNativeAuthOutcome::Success);
                        let _ = reply.send(out);
                        if done {
                            break;
                        }
                    }
                    Ok(JjwxcAuthCmd::Close) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok();
    match init_rx.recv() {
        Ok(out @ JjwxcNativeAuthOutcome::CodeRequired { .. }) => (out, Some(cmd_tx_ret)),
        Ok(out) => (out, None),
        Err(_) => (
            JjwxcNativeAuthOutcome::Failed("JJWXC sign-in worker stopped unexpectedly.".to_owned()),
            None,
        ),
    }
}

/// Sign out of JJWXC by clearing both the encrypted session slot and the
/// WebView's persistent cookie jar.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn sign_out_jjwxc() -> Result<(), String> {
    let _ = JJ_SESSION_SLOT.store("");
    let profile = jjwxc_webview_profile();
    if profile.exists() {
        let _guard = JJ_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut web) = hanstat::jjwxc_core::web::Web::start(&profile) {
            let _ = web.clear_cookies();
        }
    }
    Ok(())
}

fn jjwxc_fetch_vip(
    web: &mut hanstat::jjwxc_core::web::Web,
    client: &jj_client::Client,
    novel: &str,
    number: u32,
) -> jj_client::Fetch {
    let path = format!("/vip/{novel}/{number}");
    let path_js = serde_json::to_string(&path).unwrap_or_else(|_| "\"\"".to_owned());
    let probe = JJ_VIP_PROBE.replace("__PATH__", &path_js);
    let probe_wait = Duration::from_secs(3);
    // Mark the previous page so the probe never reads stale content.
    web.eval("window.__yeduStale = 1", probe_wait);
    if let Err(e) = web.load(&format!("https://m.jjwxc.net{path}")) {
        return jj_client::Fetch::Failed(e);
    }
    let until = std::time::Instant::now() + Duration::from_secs(25);
    while std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(300));
        let Some(v) = web.eval(&probe, probe_wait) else {
            continue;
        };
        match v["status"].as_str() {
            Some("ok") => {
                let font = v["font"].as_str().filter(|f| !f.is_empty());
                return client.decode(
                    v["html"].as_str().unwrap_or(""),
                    v["note"].as_str().unwrap_or(""),
                    font,
                );
            }
            Some("locked") => {
                return jj_client::Fetch::Locked {
                    sign_in: v["signIn"] == true,
                };
            }
            Some("rate") => return jj_client::Fetch::RateLimited,
            Some("error") => {
                return jj_client::Fetch::Failed(
                    v["detail"].as_str().unwrap_or("error").to_owned(),
                );
            }
            _ => {}
        }
    }
    jj_client::Fetch::Failed("timed out".to_owned())
}

fn jjwxc_free_path(folder: &std::path::Path, name: &str, id: &str) -> PathBuf {
    let p = folder.join(name);
    if !p.exists() {
        return p;
    }
    let stem = name.strip_suffix(".epub").unwrap_or(name);
    folder.join(format!("{stem} [{id}].epub"))
}

/// Download selected free and/or VIP chapters of a JJWXC novel, preserving any
/// previously downloaded chapters in `jjwxc_core::store::Store` and rebuilding
/// the EPUB in place. `blank_lines`: show the author's. Chapters that an earlier
/// version saved incomplete may be fetched again: see `BookState::fetch_again`.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn download_jjwxc_chapters(
    novel: &jj_client::Novel,
    selected_nums: &[u32],
    previous: Option<&hanstat::jjwxc_core::store::BookState>,
    include_notes: bool,
    blank_lines: bool,
    stop: &std::sync::atomic::AtomicBool,
    mut on_progress: impl FnMut(usize, usize, String),
) -> JjwxcDownloadOutcome {
    use hanstat::jjwxc_core::epub::{self, Heading};
    use hanstat::jjwxc_core::store::{self, BookState, Store};
    use std::collections::{BTreeMap, HashSet};
    use std::sync::atomic::Ordering;

    let store = Store::new();
    let in_book: HashSet<u32> = previous
        .map(|p| p.chapters.iter().copied().collect())
        .unwrap_or_default();
    let by_number: BTreeMap<u32, &jj_client::ChapterInfo> =
        novel.chapters.iter().map(|c| (c.number, c)).collect();

    let again = previous.map_or_else(Vec::new, |p| {
        let adding = !selected_nums.is_empty();
        let incomplete = store.incomplete(p, novel);
        p.fetch_again(&incomplete, novel, adding, include_notes, blank_lines)
    });

    let missing = |n: u32| {
        store.chapter(&novel.id, n).is_none()
            || (include_notes && store.note(&novel.id, n).is_none())
            || (again.contains(&n) && !store.is_complete(&novel.id, n))
    };
    let mut targets: Vec<u32> = selected_nums
        .iter()
        .copied()
        .chain(in_book.iter().copied().filter(|n| missing(*n)))
        .filter(|n| by_number.get(n).is_some_and(|c| c.available))
        .collect();
    targets.sort_unstable();
    targets.dedup();

    let needs_webview = targets
        .iter()
        .any(|n| missing(*n) && by_number.get(n).is_some_and(|c| c.vip));

    let _wv_guard = if needs_webview {
        Some(JJ_WEBVIEW_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    } else {
        None
    };

    let mut web: Option<hanstat::jjwxc_core::web::Web> = None;
    let mut client = jjwxc_client();
    if needs_webview {
        let profile = jjwxc_webview_profile();
        let _ = std::fs::create_dir_all(&profile);
        match hanstat::jjwxc_core::web::Web::start(&profile) {
            Ok(mut w) => {
                let merged = sync_webview_cookies(&mut w);
                client = jjwxc_client_with(Some(&w.user_agent), merged);
                web = Some(w);
            }
            Err(e) => {
                return JjwxcDownloadOutcome {
                    path: None,
                    book_id: None,
                    before: None,
                    message: format!("Couldn’t start JJWXC WebView for VIP chapters: {e}"),
                    problem: true,
                    signed_out: false,
                };
            }
        }
    }

    let (mut added, mut not_bought, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    let mut moves: BTreeMap<u32, jj_data::TextMoves> = BTreeMap::new();
    let (mut sign_in, mut rate_limited) = (false, false);
    let mut last_network: Option<std::time::Instant> = None;
    let total = targets.len();

    for (index, &number) in targets.iter().enumerate() {
        if stop.load(Ordering::Relaxed) || sign_in || rate_limited {
            break;
        }
        let chapter = by_number[&number];
        on_progress(index, total, Heading::of(chapter).toc_label());
        if !missing(number) {
            added.push(number);
            continue;
        }
        let mut attempt = 0;
        loop {
            let gap = Duration::from_millis(if chapter.vip { 2000 } else { 500 });
            if let Some(t) = last_network {
                let since = t.elapsed();
                if since < gap {
                    std::thread::sleep(gap - since);
                }
            }
            let result = if chapter.vip {
                if let Some(w) = web.as_mut() {
                    jjwxc_fetch_vip(w, &client, &novel.id, number)
                } else {
                    jj_client::Fetch::Failed("JJWXC WebView unavailable".to_owned())
                }
            } else {
                client.fetch_free_chapter(&novel.id, number)
            };
            last_network = Some(std::time::Instant::now());
            match result {
                jj_client::Fetch::Ok(text) => {
                    if let Some(p) = previous.filter(|_| in_book.contains(&number))
                        && let Some(old) = store.chapter(&novel.id, number)
                    {
                        let shown = |on: bool, note| if on { note } else { Vec::new() };
                        let old_note = store.note(&novel.id, number).unwrap_or_default();
                        let old_note = shown(p.notes, old_note);
                        let note = shown(include_notes, text.note.clone());
                        let new = (&text.lines[..], &note[..]);
                        let moved = jj_data::text_moves(chapter, (&old, &old_note), new);
                        moves.insert(number, moved);
                    }
                    let saved = store
                        .save_chapter(&novel.id, number, &text.lines)
                        .and_then(|_| store.save_note(&novel.id, number, &text.note));
                    if let Err(e) = saved {
                        eprintln!("JJWXC: {e}");
                        failed.push(number);
                    } else {
                        added.push(number);
                    }
                }
                jj_client::Fetch::Locked { sign_in: false } => not_bought.push(number),
                jj_client::Fetch::Locked { sign_in: true } => {
                    if let Some(w) = web.as_mut() {
                        let merged = sync_webview_cookies(w);
                        client.jar.set_all(merged);
                    }
                    match client.check_signed_in() {
                        Ok(false) => sign_in = true,
                        _ if attempt == 0 => {
                            attempt += 1;
                            std::thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                        _ => failed.push(number),
                    }
                }
                jj_client::Fetch::RateLimited if attempt == 0 => {
                    attempt += 1;
                    on_progress(
                        index,
                        total,
                        "JJWXC asked to slow down — waiting 30 s…".to_owned(),
                    );
                    std::thread::sleep(Duration::from_secs(30));
                    continue;
                }
                jj_client::Fetch::RateLimited => rate_limited = true,
                jj_client::Fetch::Failed(e) if attempt == 0 => {
                    eprintln!("JJWXC: chapter {number}: {e}");
                    attempt += 1;
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
                jj_client::Fetch::Failed(e) => {
                    eprintln!("JJWXC: chapter {number}: {e}");
                    failed.push(number);
                }
            }
            break;
        }
    }

    if !sign_in && let Some(w) = web.as_mut() {
        let merged = sync_webview_cookies(w);
        if !merged.is_empty() {
            let _ = save_jj_session_cookies(&merged);
        }
    }
    drop(web);

    on_progress(total, total, "Building the book…".to_owned());

    let mut final_numbers: Vec<u32> = in_book
        .iter()
        .chain(&added)
        .copied()
        .filter(|n| by_number.contains_key(n))
        .collect();
    final_numbers.sort_unstable();
    final_numbers.dedup();
    let new_ones: Vec<u32> = final_numbers
        .iter()
        .copied()
        .filter(|n| !in_book.contains(n))
        .collect();
    let notes_changed = previous.is_some_and(|p| p.notes != include_notes);
    // Turning them on changes nothing while no chapter could be fetched again.
    let is_complete = |n: &&u32| store.is_complete(&novel.id, **n);
    let blank_lines_changed = previous.is_some_and(|p| {
        p.blank_lines != blank_lines && (!blank_lines || in_book.iter().any(|n| is_complete(&n)))
    });
    let repaired = again.iter().filter(is_complete).count();

    let mut built_path: Option<PathBuf> = None;
    let mut built_id: Option<String> = None;
    let mut built_before: Option<JjwxcReplaced> = None;
    let mut build_error: Option<String> = None;

    if !new_ones.is_empty() || notes_changed || blank_lines_changed || repaired > 0 {
        let texts: Vec<(&jj_client::ChapterInfo, Vec<String>, Vec<String>)> = final_numbers
            .iter()
            .filter_map(|n| {
                let info = novel.chapters.iter().find(|c| c.number == *n)?;
                let mut note = if include_notes {
                    store.note(&novel.id, *n).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let mut text = store.chapter(&novel.id, *n)?;
                if !blank_lines {
                    text.retain(|l| !l.is_empty());
                    note.retain(|l| !l.is_empty());
                }
                Some((info, text, note))
            })
            .collect();
        let mut ch_items: Vec<epub::Chapter<'_>> = texts
            .iter()
            .map(|(info, p, note)| epub::Chapter {
                info,
                paragraphs: p,
                note,
            })
            .collect();
        let cover = store.cover(&novel.id).or_else(|| {
            let b = client.fetch_cover(novel.cover_url.as_deref()?)?;
            let _ = store.save_cover(&novel.id, &b);
            Some(b)
        });
        let now = crate::store::now_unix() as i64;
        match epub::write(novel, cover.as_deref(), &mut ch_items, now) {
            Ok(built) => {
                let path = match store.state(&novel.id) {
                    Some(s) => s.path,
                    None => jjwxc_free_path(
                        &Store::books_folder(),
                        &store::file_name(&novel.title, &novel.id),
                        &novel.id,
                    ),
                };
                match store::write_atomically(&path, &built.bytes).and_then(|()| {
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
                            let moves = std::mem::take(&mut moves).into_iter();
                            let moves = moves.filter_map(|(number, moved)| {
                                let id = jj_data::chapter_id(number);
                                let spine = built.spine.iter().position(|x| *x == id)?;
                                Some((spine as u32, moved))
                            });
                            JjwxcReplaced {
                                id: p.book_id.clone(),
                                spine: map,
                                moves: moves.collect(),
                            }
                        });
                        let state = BookState {
                            novel_id: novel.id.clone(),
                            title: novel.title.clone(),
                            author: novel.author.clone(),
                            path: path.clone(),
                            book_id: id.clone(),
                            chapters: ch_items.iter().map(|c| c.info.number).collect(),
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
    match (&build_error, new_ones.len(), in_book.is_empty()) {
        (Some(e), _, _) => lines.push(format!("Couldn’t write the book: {e}")),
        (None, 0, _) if notes_changed || blank_lines_changed || repaired > 0 => {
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
            if lines.is_empty() {
                lines.push(format!(
                    "Repaired {repaired} chapter{} of the book.",
                    plural(repaired)
                ));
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
        lines.push(format!("Not bought on JJWXC: {}.", list(&not_bought)));
    }
    if !failed.is_empty() {
        lines.push(format!(
            "Couldn’t download: {}. Try them again later.",
            list(&failed)
        ));
    }
    if rate_limited {
        lines.push(
            "JJWXC asked to slow down, so the download stopped. Try again in a few minutes."
                .to_owned(),
        );
    }
    if sign_in {
        lines.push("JJWXC signed you out. Sign in again to download VIP chapters.".to_owned());
    }
    if stopped {
        lines.push("Stopped early.".to_owned());
    }

    JjwxcDownloadOutcome {
        problem: built_path.is_none()
            || !not_bought.is_empty()
            || !failed.is_empty()
            || rate_limited
            || sign_in,
        signed_out: sign_in,
        path: built_path,
        book_id: built_id,
        before: built_before,
        message: lines.join(" "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn course_to_entry_normalizes_level_label_and_rank() {
        let course = du_data::Course {
            id: 42,
            title: "Test Story".into(),
            group: "short_stories".into(),
            levels: vec!["upper_intermediate".into()],
            lesson_count: 8,
            ..Default::default()
        };
        let entry = course_to_entry(course);
        assert_eq!(entry.level, "Upper intermediate");
        assert_eq!(entry.level_rank, du_data::Level::UpperIntermediate as u8);
        assert_eq!(entry.kind, "Story");
        assert_eq!(entry.chapters, 8);
    }

    #[test]
    fn duchinese_estimate_key_matching_requires_delimiter() {
        let est = du_store::Estimate {
            key: "abc123|deadbeef".into(),
            percent: 94.5,
            chapter: 1,
        };
        assert!(duchinese_estimate_matches(&est, "abc123"));
        assert!(!duchinese_estimate_matches(&est, "abc12"));
        assert!(!duchinese_estimate_matches(&est, ""));
    }

    #[test]
    fn duchinese_known_share_computes_running_word_coverage() {
        let crd = du_data::Crd::parse(
            r#"{"version":"2","words":[
                {"hanzi":"我们"},
                {"hanzi":"喜欢"},
                {"hanzi":"学习"},
                {"hanzi":"中文。"},
                {"hanzi":"\n"},
                {"hanzi":"朋友"},
                {"hanzi":"喜欢"},
                {"hanzi":"电影。"}
            ]}"#
            .as_bytes(),
        )
        .unwrap();
        let text = du_data::text(&crd, false);
        let mut knowledge = hanstat::anki::Knowledge::empty(true);
        knowledge.add_listed(["我们", "喜欢", "学习", "中文"], "Test".to_owned());
        let inputs = DuEstimateInputs {
            key: "k".into(),
            knowledge: std::sync::Arc::new(knowledge),
            kind: hanstat::segment::SegmenterKind::Jieba,
            user_words: Vec::new(),
            known_words: Vec::new(),
            skip_hapax: false,
            fold_chars: true,
            traditional: false,
        };
        let pct = duchinese_known_share(&text, &inputs).unwrap();
        assert!(pct > 50.0 && pct < 100.0, "unexpected coverage: {pct}");
        let mut all_known = hanstat::anki::Knowledge::empty(true);
        all_known.add_listed(
            ["我们", "喜欢", "学习", "中文", "朋友", "电影"],
            "Test".to_owned(),
        );
        let inputs_all = DuEstimateInputs {
            knowledge: std::sync::Arc::new(all_known),
            ..inputs
        };
        let pct_all = duchinese_known_share(&text, &inputs_all).unwrap();
        assert!(
            (pct_all - 100.0).abs() < 0.01,
            "expected 100%, got {pct_all}"
        );
    }

    /// A book from before blank lines were kept gets them back, and keeps its
    /// text and spine. Free chapters only, without a sign-in.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore = "needs JJWXC and a scratch HANSTAT_DATA_DIR"]
    fn jjwxc_restores_blank_lines_live() {
        use hanstat::jjwxc_core::store::Store;
        assert!(std::env::var_os("HANSTAT_DATA_DIR").is_some());
        let store = Store::new();
        let novel = fetch_jjwxc_novel("5555568").unwrap().novel;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let run = |chosen: &[u32], blank_lines| {
            let previous = store.state(&novel.id).filter(|_| chosen.is_empty());
            download_jjwxc_chapters(
                &novel,
                chosen,
                previous.as_ref(),
                false,
                blank_lines,
                &stop,
                |done, total, label| println!("{done}/{total} {label}"),
            )
        };
        let first = run(&[1, 2], true);
        assert!(!first.problem, "{}", first.message);
        let kept = [1, 2].map(|n| store.chapter(&novel.id, n).unwrap());
        assert!(kept.iter().all(|c| c.iter().any(String::is_empty)));

        // The book as an earlier version saved it.
        let dir = hanstat::models::app_dir()
            .join("jjwxc/novels")
            .join(&novel.id);
        for (n, lines) in (1..).zip(&kept) {
            let old: Vec<&String> = lines.iter().filter(|l| !l.is_empty()).collect();
            let file = dir.join(format!("ch_{n}.json"));
            std::fs::write(file, serde_json::to_string(&old).unwrap()).unwrap();
        }
        let mut state = store.state(&novel.id).unwrap();
        assert!(state.blank_lines);
        state.blank_lines = false;
        store.save_state(&state).unwrap();
        assert_eq!(store.incomplete(&state, &novel), [1, 2]);
        // Left out, they need no download.
        assert!(run(&[], false).path.is_none());
        assert!(!store.is_complete(&novel.id, 1));

        let again = run(&[], true);
        println!("{}", again.message);
        assert!(!again.problem, "{}", again.message);
        assert_eq!([1, 2].map(|n| store.chapter(&novel.id, n).unwrap()), kept);
        let before = again.before.unwrap();
        assert_eq!(before.id, state.book_id);
        assert!(before.moves.values().all(Vec::is_empty));
        assert!(before.spine.iter().copied().eq(0..state.spine.len() as u32));
        let with = std::fs::read(again.path.unwrap()).unwrap();
        assert!(store.state(&novel.id).unwrap().blank_lines);
        // Nothing is left to restore.
        assert!(run(&[], true).path.is_none());

        // Taken out and put back, from the saved text.
        let out = run(&[], false);
        assert!(!out.problem, "{}", out.message);
        assert!(!store.state(&novel.id).unwrap().blank_lines);
        assert!(std::fs::read(out.path.unwrap()).unwrap().len() < with.len());
        assert_eq!([1, 2].map(|n| store.chapter(&novel.id, n).unwrap()), kept);
        assert!(!run(&[], true).problem);
        assert!(store.state(&novel.id).unwrap().blank_lines);
    }
}

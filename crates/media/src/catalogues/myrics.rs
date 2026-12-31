//! Shared pure-Rust Myrics (米國度, `myrics.com`) JSON/HTML parser,
//! deterministic EPUB 3 + NCX builder, and auth/cookie helpers used by both
//! desktop (`src/myrics/`) and Android (`myrics/*.kt`).

use super::jjwxc::{lines_with_blanks, plain_text};
use super::webnovel_epub::{self, BookMeta, ChapterDoc};
pub use super::webnovel_epub::{
    Built, Heading, TextMoves, banner, chinese_numeral, format_utc_iso, is_extra, moved, moved_end,
    name_uuid,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

pub const BASE_URL: &str = "https://www.myrics.com";
pub const LOGIN_URL: &str = "https://www.myrics.com/login";
pub const LOGIN_SUBMIT_URL: &str = "https://www.myrics.com/complete/email/";
pub const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
pub const COVER_LIMIT: u64 = 8 * 1024 * 1024;
pub const SESSION_COOKIE: &str = "sessionid";
pub const CSRF_COOKIE: &str = "csrftoken";
/// Django's language cookie. On Myrics, `zh-hant` preserves each author's
/// original script (Traditional stays Traditional and Simplified stays
/// Simplified), whereas `zh-hans` runs server-side Trad -> Simp conversion.
pub const LANG_COOKIE: &str = "django_language";
pub const ORIGINAL_SCRIPT_LANG: &str = "zh-hant";

/// Known Myrics web hosts (primary + official mirrors seen in CORS headers).
pub const KNOWN_HOSTS: [&str; 4] = ["myrics.com", "myrics.club", "my-rics.club", "scirym.club"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterInfo {
    /// Globally unique Myrics chapter ID (`cid`).
    pub cid: u64,
    /// Display chapter order from `/novels/menu` `sort` (fallback: 1-based position).
    pub order: u32,
    /// Place among chapters proper, excluding extras (番外, 楔子, …).
    pub ordinal: u32,
    /// Part/volume number from `/novels/menu` `part` (typically `1`).
    pub part: u32,
    pub name: String,
    pub words: u32,
    pub coin_type: u32,
    pub coin: u32,
    /// True if the chapter requires Rice Coins (`coin > 0 || coin_type != 0`).
    pub vip: bool,
    /// True if free or already purchased (`had_paid`). Yedu NEVER requests a
    /// chapter with `!owned` so subscribed novels cannot auto-purchase it.
    pub owned: bool,
    /// True for 18+ (`is_adult`) chapters (require sign-in even when free).
    pub adult: bool,
    /// False if unpublished (`published_enable == false`).
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NovelMeta {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub has_coin_chapter: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Novel {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub has_coin_chapter: bool,
    pub chapters: Vec<ChapterInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuPage {
    pub page: u32,
    pub total_page: u32,
    pub chapters: Vec<ChapterInfo>,
}

/// A chapter's text, one paragraph per line. An empty line is a blank line
/// the author left (never two in a row, first or last).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChapterResponse {
    Ok(Text),
    Unbought,
    NeedSignIn,
    AdultRestricted,
    Failed(String),
}

pub struct Chapter<'a> {
    pub info: &'a ChapterInfo,
    pub paragraphs: &'a [String],
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid regex")
}

/// Accepts a bare novel ID or any Myrics novel link across known mirror domains
/// (`myrics.com`, `myrics.club`, `my-rics.club`, `scirym.club`). Rejects comic
/// links and unrelated websites.
pub fn parse_novel_id(input: &str) -> Option<String> {
    static FULL_URL: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r"(?i)^(?:https?://)?(?:[a-z0-9-]+\.)*(myrics\.com|myrics\.club|my-rics\.club|scirym\.club)/novels/(\d+)(?:/menu)?(?:[/?#].*)?$",
        )
    });
    static REL_PATH: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?i)^/novels/(\d+)(?:/menu)?(?:[/?#].*)?$"));

    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        let t = text.trim_start_matches('0');
        return (!t.is_empty()).then(|| t.to_owned());
    }
    if let Some(c) = FULL_URL.captures(text) {
        let t = c[2].trim_start_matches('0');
        return (!t.is_empty()).then(|| t.to_owned());
    }
    if let Some(c) = REL_PATH.captures(text) {
        let t = c[1].trim_start_matches('0');
        return (!t.is_empty()).then(|| t.to_owned());
    }
    None
}

/// Extract `<meta name="csrf-token" content="...">` from any Myrics HTML page.
pub fn extract_csrf_token(html: &str) -> Option<String> {
    static META_A: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?i)<meta[^>]*\bname\s*=\s*["']csrf-token["'][^>]*\bcontent\s*=\s*["']([^"']+)["']"#)
    });
    static META_B: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?i)<meta[^>]*\bcontent\s*=\s*["']([^"']+)["'][^>]*\bname\s*=\s*["']csrf-token["']"#)
    });
    static INPUT: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?i)name\s*=\s*["']csrfmiddlewaretoken["'][^>]*value\s*=\s*["']([^"']+)["']"#)
    });
    for r in [&*META_A, &*META_B, &*INPUT] {
        if let Some(c) = r.captures(html) {
            let tok = c[1].trim();
            if !tok.is_empty() {
                return Some(tok.to_owned());
            }
        }
    }
    None
}

/// Extract an error message from the `/login` Alpine `$popup` block
/// (e.g. `msg:'密碼輸入錯誤'`).
pub fn parse_login_error(html: &str) -> Option<String> {
    static MSG_SINGLE: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)x-data\s*=\s*"\{\s*msg\s*:\s*'([^']+)'"#));
    static MSG_DOUBLE: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)x-data\s*=\s*'\{\s*msg\s*:\s*"([^"]+)""#));
    for r in [&*MSG_SINGLE, &*MSG_DOUBLE] {
        if let Some(c) = r.captures(html) {
            let msg = c[1].trim();
            if !msg.is_empty() {
                return Some(msg.to_owned());
            }
        }
    }
    None
}

/// True if a final URL or HTML page is Myrics's `/login` page.
pub fn is_login_page(final_url: &str, html: &str) -> bool {
    let lower = final_url.to_ascii_lowercase();
    if lower.contains("/login") && !lower.contains("/login/facebook") && !lower.contains("oauth") {
        return true;
    }
    html.contains("complete/email/") && html.contains("會員登入")
}

/// Parse a pasted `Cookie` header (`sessionid=...; csrftoken=...`) or bare
/// `sessionid` cookie value into a cookie map.
pub fn parse_pasted_cookies(raw: &str) -> BTreeMap<String, String> {
    let s = raw
        .trim()
        .strip_prefix("Cookie:")
        .or_else(|| raw.trim().strip_prefix("cookie:"))
        .unwrap_or(raw.trim())
        .trim();
    if s.is_empty() {
        return BTreeMap::new();
    }
    let mut out = BTreeMap::new();
    if !s.contains('=') && !s.contains(';') {
        if !s.chars().any(char::is_whitespace) {
            out.insert(SESSION_COOKIE.to_owned(), s.to_owned());
        }
        return out;
    }
    for part in s.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    out
}

/// Parse `POST /authors/api_novel_detailed/<id>` (and optional
/// `POST /novels/api_author_detailed/<id>`) into [`NovelMeta`].
pub fn parse_novel_detail(
    id: &str,
    novel_json: &str,
    author_json: Option<&str>,
) -> Result<NovelMeta, String> {
    let v: Value =
        serde_json::from_str(novel_json).map_err(|e| format!("Invalid novel JSON: {e}"))?;
    if !v.get("isSuccess").and_then(Value::as_bool).unwrap_or(false) {
        let msg = v
            .get("message")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("novel not found");
        return Err(format!("Myrics novel {id}: {msg}"));
    }
    let d = v
        .get("data")
        .filter(|x| x.is_object())
        .ok_or_else(|| format!("Myrics has no novel {id} (or it was removed)."))?;

    let title = str_field(d, "title");
    if title.is_empty() {
        return Err(format!("Myrics has no novel {id} (or it was removed)."));
    }

    let author = author_json
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .filter(|av| {
            av.get("isSuccess")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .and_then(|av| {
            av.pointer("/data/pen_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_default();

    let cover_raw = str_field(d, "image");
    let cover_url = (!cover_raw.is_empty() && !cover_raw.to_lowercase().contains("default"))
        .then(|| normalize_url(&cover_raw));

    let tagline = str_field(d, "short_summary");
    let long_summary = d.get("long_summary").and_then(Value::as_str).unwrap_or("");
    let intro: Vec<String> = long_summary
        .split('\n')
        .map(|l| l.trim_matches([' ', '\t', '\r', '\u{a0}', '\u{3000}']))
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();

    let mut tags = Vec::new();
    let cat = str_field(d, "category");
    if !cat.is_empty() {
        tags.push(cat);
    }
    // Myrics spells the JSON field `geners`.
    for key in ["geners", "genres", "tags"] {
        if let Some(arr) = d.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty())
                    && !tags.iter().any(|t| t == s)
                {
                    tags.push(s.to_owned());
                }
            }
        }
    }

    let status = str_field(d, "finish_type");
    let has_coin_chapter = value_as_bool(d.get("has_coin_chapter"));
    let actual_id = d
        .get("id")
        .and_then(value_as_u64)
        .map(|n| n.to_string())
        .unwrap_or_else(|| id.to_owned());

    Ok(NovelMeta {
        id: actual_id,
        title,
        author,
        cover_url,
        tagline,
        intro,
        tags,
        status,
        has_coin_chapter,
    })
}

/// Parse one page of `POST /novels/menu` JSON.
pub fn parse_menu_page(json_str: &str) -> Result<MenuPage, String> {
    let v: Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid chapter list JSON: {e}"))?;
    if !v.get("isSuccess").and_then(Value::as_bool).unwrap_or(false) {
        let msg = v
            .get("message")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("failed to load chapter list");
        return Err(format!("Myrics chapter list failed: {msg}"));
    }
    let d = v
        .get("data")
        .filter(|x| x.is_object())
        .ok_or_else(|| "Myrics returned no chapter list.".to_owned())?;
    let page = d.get("page").and_then(value_as_u64).unwrap_or(1) as u32;
    let total_page = d
        .get("total_page")
        .and_then(value_as_u64)
        .unwrap_or(1)
        .max(1) as u32;
    let list = d
        .get("list")
        .and_then(Value::as_array)
        .ok_or_else(|| "Myrics returned no chapter entries.".to_owned())?;

    let mut chapters = Vec::with_capacity(list.len());
    for (idx, item) in list.iter().enumerate() {
        let Some(cid) = item.get("id").and_then(value_as_u64) else {
            continue;
        };
        let name = str_field(item, "title");
        let name = if name.is_empty() {
            str_field(item, "chapter_title")
        } else {
            name
        };
        let order = item
            .get("sort")
            .and_then(value_as_u64)
            .map(|n| n as u32)
            .unwrap_or((idx + 1) as u32);
        let part = item.get("part").and_then(value_as_u64).unwrap_or(1) as u32;
        let words = item.get("word_count").and_then(value_as_u64).unwrap_or(0) as u32;
        let coin_type = item.get("coin_type").and_then(value_as_u64).unwrap_or(0) as u32;
        let coin = item.get("coin").and_then(value_as_u64).unwrap_or(0) as u32;
        let vip = coin > 0 || coin_type != 0;
        let had_paid = value_as_bool(item.get("had_paid"));
        let owned = !vip || had_paid;
        let adult = value_as_bool(item.get("is_adult"));
        let available = item
            .get("published_enable")
            .map(|v| value_as_bool(Some(v)))
            .unwrap_or(true);

        chapters.push(ChapterInfo {
            cid,
            order,
            ordinal: 0,
            part,
            name,
            words,
            coin_type,
            coin,
            vip,
            owned,
            adult,
            available,
        });
    }

    Ok(MenuPage {
        page,
        total_page,
        chapters,
    })
}

/// Deduplicate chapters across pages in order and compute non-extra `ordinal`s.
pub fn finalize_chapters(raw: Vec<ChapterInfo>) -> Result<Vec<ChapterInfo>, String> {
    let mut seen = HashSet::new();
    let mut chapters = Vec::with_capacity(raw.len());
    let mut seq: u32 = 0;
    let mut ordinal: u32 = 0;
    for mut ch in raw {
        if !seen.insert(ch.cid) {
            continue;
        }
        seq += 1;
        if ch.order == 0 {
            ch.order = seq;
        }
        if !is_extra(&ch.name) {
            ordinal += 1;
        }
        ch.ordinal = ordinal.max(1);
        chapters.push(ch);
    }
    if chapters.is_empty() {
        return Err("This Myrics novel has no chapters yet.".to_owned());
    }
    Ok(chapters)
}

/// Parse `POST /chapters/api_mobile_chapter_content` JSON into a [`ChapterResponse`].
pub fn parse_mobile_chapter_json(json_str: &str, adult_chapter: bool) -> ChapterResponse {
    let v: Value = match serde_json::from_str(json_str) {
        Ok(v) => v,
        Err(e) => return ChapterResponse::Failed(format!("Invalid chapter JSON: {e}")),
    };
    let ok = v.get("isSuccess").and_then(Value::as_bool).unwrap_or(false);
    if !ok {
        let msg = v.get("message").and_then(Value::as_str).unwrap_or("");
        if msg.contains("登入") || msg.contains("登录") {
            return ChapterResponse::NeedSignIn;
        }
        if adult_chapter && (msg.contains("格式錯誤") || msg.contains("格式错误")) {
            return ChapterResponse::AdultRestricted;
        }
        let detail = if msg.is_empty() { "unknown error" } else { msg };
        return ChapterResponse::Failed(format!("Myrics error: {detail}"));
    }
    let Some(d) = v.get("data").filter(|x| x.is_object()) else {
        return ChapterResponse::Failed("Missing data in chapter response".to_owned());
    };
    let kind = d.get("type").and_then(value_as_u64).unwrap_or(0);
    if kind == 1 || kind == 2 {
        return ChapterResponse::Unbought;
    }
    if kind != 0 {
        return ChapterResponse::Failed(format!("Unsupported chapter response type {kind}"));
    }
    if let Some(rt) = d.get("read_type").and_then(Value::as_str)
        && !rt.is_empty()
        && rt != "chapter"
    {
        return ChapterResponse::Failed(format!("Unsupported Myrics content type: {rt}"));
    }
    let content = d.get("content").and_then(Value::as_str).unwrap_or("");
    match clean_chapter_html(content) {
        Ok(text) => ChapterResponse::Ok(text),
        Err(e) => ChapterResponse::Failed(e),
    }
}

/// Fallback parser for `GET /chapters/<cid>` SSR HTML (`<div class="wysiwyg">...</div>`).
pub fn parse_chapter_html(final_url: &str, html: &str, adult_chapter: bool) -> ChapterResponse {
    if is_login_page(final_url, html) {
        return if adult_chapter {
            ChapterResponse::AdultRestricted
        } else {
            ChapterResponse::NeedSignIn
        };
    }
    static WYSIWYG: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?is)<div[^>]*class="[^"]*\bwysiwyg\b[^"]*"[^>]*>(.*?)<div\s+x-html="content""#)
    });
    let Some(c) = WYSIWYG.captures(html) else {
        return ChapterResponse::Failed("Could not locate chapter content in page HTML".to_owned());
    };
    match clean_chapter_html(&c[1]) {
        Ok(text) => ChapterResponse::Ok(text),
        Err(e) => ChapterResponse::Failed(e),
    }
}

/// Strip leading chapter `<h1>` heading (returned by `api_mobile_chapter_content`),
/// extract clean UTF-8 paragraphs, and preserve intentional single blank lines.
pub fn clean_chapter_html(html: &str) -> Result<Text, String> {
    static LEADING_H1: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)^\s*<h1[^>]*>.*?</h1>\s*"));
    let body = LEADING_H1.replace(html, "");
    let raw = lines_with_blanks(&body);
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    for line in raw {
        let l = line.trim_matches([' ', '\t', '\r', '\u{a0}', '\u{3000}']);
        if l.is_empty() {
            if out.last().is_some_and(|p| !p.is_empty()) {
                out.push(String::new());
            }
        } else {
            out.push(l.to_owned());
        }
    }
    trim_blank(&mut out);
    if out.is_empty() {
        return Err("empty chapter".to_owned());
    }
    Ok(Text { lines: out })
}

fn trim_blank(lines: &mut Vec<String>) {
    let end = lines
        .iter()
        .rposition(|l| !l.is_empty())
        .map_or(0, |i| i + 1);
    lines.truncate(end);
    let start = lines.iter().position(|l| !l.is_empty()).unwrap_or(0);
    lines.drain(..start);
}

pub fn chapter_id(cid: u64) -> String {
    format!("ch_{cid}")
}

pub fn heading_of(info: &ChapterInfo) -> Heading {
    Heading::from_parts(&info.name, "", info.ordinal)
}

/// Show part banners only when a novel actually uses multiple distinct `part` numbers.
fn part_banners(chapters: &[Chapter<'_>]) -> Vec<Option<String>> {
    let distinct: HashSet<u32> = chapters.iter().map(|c| c.info.part).collect();
    if distinct.len() <= 1 {
        return vec![None; chapters.len()];
    }
    let mut prev: Option<u32> = None;
    chapters
        .iter()
        .map(|c| {
            if prev != Some(c.info.part) {
                prev = Some(c.info.part);
                Some(format!("第{}卷", chinese_numeral(c.info.part.max(1))))
            } else {
                None
            }
        })
        .collect()
}

/// Build a deterministic Myrics EPUB 3 + NCX byte buffer and spine list.
pub fn write_epub(
    novel: &Novel,
    cover: Option<&[u8]>,
    chapters: &[Chapter<'_>],
    modified: i64,
) -> Result<Built, String> {
    let uid_seed = format!("myrics:{}", novel.id);
    let source_url = format!("{BASE_URL}/novels/{}", novel.id);
    let meta = BookMeta {
        uid_seed: &uid_seed,
        publisher: "米國度",
        source_url: &source_url,
        title: &novel.title,
        author: &novel.author,
        tagline: &novel.tagline,
        intro: &novel.intro,
        tags: &novel.tags,
        status: &novel.status,
    };
    let banners = part_banners(chapters);
    let docs: Vec<ChapterDoc<'_>> = chapters
        .iter()
        .zip(&banners)
        .map(|(ch, vol)| ChapterDoc {
            id: chapter_id(ch.info.cid),
            heading: heading_of(ch.info),
            volume_banner: vol.as_deref(),
            paragraphs: ch.paragraphs,
            note: &[],
        })
        .collect();
    webnovel_epub::write_epub(&meta, cover, &docs, modified, str::to_owned)
}

pub fn text_moves(
    info: &ChapterInfo,
    volume_banner: Option<&str>,
    old: &[String],
    new: &[String],
) -> TextMoves {
    webnovel_epub::text_moves(
        &heading_of(info),
        volume_banner,
        (old, &[]),
        (new, &[]),
        str::to_owned,
    )
}

pub fn file_name(title: &str, id: &str) -> String {
    webnovel_epub::safe_file_name(title, "myrics", id)
}

/// Best-effort navbar inspection to detect whether a Myrics HTML page was
/// rendered for a signed-in user (no `/login` button in header).
pub fn page_looks_signed_in(html: &str) -> bool {
    if html.is_empty() || is_login_page("", html) {
        return false;
    }
    let has_login_link = html.contains("href=\"../../../login\"")
        || html.contains("href=\"/login\"")
        || html.contains(">登入</a>");
    let has_logout_or_personal = html.contains("/logout")
        || html.contains("/personal/")
        || html.contains("登出")
        || html.contains("個人中心")
        || html.contains("會員中心");
    !has_login_link && has_logout_or_personal
}

/// Extract a clean page title fallback if needed.
pub fn html_plain_text(s: &str) -> String {
    plain_text(s)
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_owned()
}

fn value_as_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn value_as_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim(), "1" | "true" | "TRUE"),
        _ => false,
    }
}

fn normalize_url(u: &str) -> String {
    if let Some(rest) = u.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        u.replacen("http://", "https://", 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn novel_id_parsing_handles_all_mirrors_and_rejects_comics() {
        assert_eq!(
            parse_novel_id("https://www.myrics.com/novels/5881").as_deref(),
            Some("5881")
        );
        assert_eq!(
            parse_novel_id("https://www.myrics.com/novels/5881/menu?page=2").as_deref(),
            Some("5881")
        );
        assert_eq!(
            parse_novel_id("https://www.myrics.club/novels/4384").as_deref(),
            Some("4384")
        );
        assert_eq!(
            parse_novel_id("http://my-rics.club/novels/004384").as_deref(),
            Some("4384")
        );
        assert_eq!(
            parse_novel_id("https://www.scirym.club/novels/173").as_deref(),
            Some("173")
        );
        assert_eq!(parse_novel_id("/novels/4384").as_deref(), Some("4384"));
        assert_eq!(parse_novel_id("5881").as_deref(), Some("5881"));
        assert_eq!(parse_novel_id("005881").as_deref(), Some("5881"));
        assert_eq!(parse_novel_id("https://www.myrics.com/comics/5881"), None);
        assert_eq!(parse_novel_id("https://example.com/novels/5881"), None);
        assert_eq!(parse_novel_id(""), None);
    }

    #[test]
    fn csrf_and_login_error_extraction() {
        let html = r#"<html><head><meta name="csrf-token" content="abc123XYZ"></head>
            <body><div x-data="{
                msg:'密碼輸入錯誤',
                type:'error'
            }"></div></body></html>"#;
        assert_eq!(extract_csrf_token(html).as_deref(), Some("abc123XYZ"));
        assert_eq!(parse_login_error(html).as_deref(), Some("密碼輸入錯誤"));
    }

    #[test]
    fn parses_novel_detail_and_paginated_menu() {
        let novel_json = r#"{
            "isSuccess": true,
            "message": "",
            "data": {
                "id": 5881,
                "title": " 结婚后发现自己是les怎么办？",
                "short_summary": "夫妻没感情不可怕",
                "long_summary": "第一行。\n\n第二行。",
                "category": "青文學",
                "finish_type": "連載中",
                "has_coin_chapter": true,
                "geners": ["禁忌/不倫戀", "現代", "百合", "青文學"],
                "image": "https://cdn.myrics.com/novel_cover_images/cover.png"
            }
        }"#;
        let author_json =
            r#"{"isSuccess": true, "message": "", "data": {"id": "4060", "pen_name": "宅宅居"}}"#;
        let meta = parse_novel_detail("5881", novel_json, Some(author_json)).unwrap();
        assert_eq!(meta.title, "结婚后发现自己是les怎么办？");
        assert_eq!(meta.author, "宅宅居");
        assert_eq!(meta.intro, ["第一行。", "第二行。"]);
        assert_eq!(meta.tags, ["青文學", "禁忌/不倫戀", "現代", "百合"]);
        assert!(meta.has_coin_chapter);

        let page1 = r#"{
            "isSuccess": true,
            "message": "",
            "data": {
                "page": 1,
                "total_page": 2,
                "list": [
                    {"id": "110236", "sort": "1", "part": 1, "title": "觉悟", "word_count": 619, "coin_type": 0, "coin": 0, "is_adult": false, "published_enable": true},
                    {"id": "131781", "sort": "25", "part": 1, "title": "因为喜欢", "word_count": 2584, "coin_type": 0, "coin": 0, "is_adult": true, "published_enable": true},
                    {"id": "133162", "sort": "28", "part": 1, "title": "思念", "word_count": 2754, "coin_type": 1, "coin": 3, "had_paid": true, "is_adult": false, "published_enable": true},
                    {"id": "133999", "sort": "29", "part": 1, "title": "番外一", "word_count": 1200, "coin_type": 1, "coin": 2, "had_paid": false, "is_adult": true, "published_enable": true}
                ]
            }
        }"#;
        let p = parse_menu_page(page1).unwrap();
        assert_eq!(p.page, 1);
        assert_eq!(p.total_page, 2);
        let chs = finalize_chapters(p.chapters).unwrap();
        assert_eq!(chs.len(), 4);
        assert!(!chs[0].vip && chs[0].owned && !chs[0].adult);
        assert!(!chs[1].vip && chs[1].owned && chs[1].adult);
        assert!(chs[2].vip && chs[2].owned && !chs[2].adult);
        assert!(chs[3].vip && !chs[3].owned && chs[3].adult);
        assert_eq!(chs[3].ordinal, 3); // extra doesn't advance ordinal
    }

    #[test]
    fn parses_mobile_chapter_responses_and_cleans_html() {
        let ok_json = r#"{
            "isSuccess": true,
            "message": "",
            "data": {
                "type": 0,
                "read_type": "chapter",
                "content": "<h1 class=\"font-bold text-xl mb-8\">1. 觉悟</h1><p>第一段&hellip;&hellip;&mdash;&ldquo;你好&rdquo;</p><p><br/></p><p><img src=\"https://cdn.myrics.com/x.png\"/></p><p>第二段&nbsp;&amp;&nbsp;第三段。</p>",
                "next": 114168
            }
        }"#;
        assert_eq!(
            parse_mobile_chapter_json(ok_json, false),
            ChapterResponse::Ok(Text {
                lines: vec![
                    "第一段……—“你好”".into(),
                    String::new(),
                    "第二段 & 第三段。".into()
                ],
            })
        );
        assert_eq!(
            parse_mobile_chapter_json(
                r#"{"isSuccess": false, "message": "請登入網站", "data": ""}"#,
                false
            ),
            ChapterResponse::NeedSignIn
        );
        assert_eq!(
            parse_mobile_chapter_json(
                r#"{"isSuccess": false, "message": "格式錯誤", "data": ""}"#,
                true
            ),
            ChapterResponse::AdultRestricted
        );
        assert_eq!(
            parse_mobile_chapter_json(
                r#"{"isSuccess": true, "message": "", "data": {"type": 1, "coin": 3}}"#,
                false
            ),
            ChapterResponse::Unbought
        );
    }

    #[test]
    fn epub_output_is_deterministic() {
        let ch_info = ChapterInfo {
            cid: 110236,
            order: 1,
            ordinal: 1,
            part: 1,
            name: "觉悟".into(),
            words: 619,
            coin_type: 0,
            coin: 0,
            vip: false,
            owned: true,
            adult: false,
            available: true,
        };
        let novel = Novel {
            id: "5881".into(),
            title: "測試小說".into(),
            author: "作者".into(),
            cover_url: None,
            tagline: "一句話".into(),
            intro: vec!["簡介。".into()],
            tags: vec!["青文學".into()],
            status: "連載中".into(),
            has_coin_chapter: false,
            chapters: vec![ch_info.clone()],
        };
        let paras = vec!["第一段。".into(), String::new(), "第二段。".into()];
        let chs = [Chapter {
            info: &ch_info,
            paragraphs: &paras,
        }];
        let a = write_epub(&novel, None, &chs, 1_767_225_600).unwrap();
        let b = write_epub(&novel, None, &chs, 1_767_225_600).unwrap();
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.spine, ["titlepage", "intro", "ch_110236"]);
    }

    #[test]
    fn pasted_cookie_parser() {
        let m = parse_pasted_cookies("Cookie: sessionid=abc123; csrftoken=xyz789");
        assert_eq!(m.get("sessionid").map(String::as_str), Some("abc123"));
        assert_eq!(m.get("csrftoken").map(String::as_str), Some("xyz789"));
        let bare = parse_pasted_cookies("rawsessionvalue");
        assert_eq!(
            bare.get("sessionid").map(String::as_str),
            Some("rawsessionvalue")
        );
    }
}

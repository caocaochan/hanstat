//! Shared pure-Rust Gongzicp (长佩文学, `gongzicp.com`) JSON API parser,
//! AES-128-CBC chapter decryptor, deterministic EPUB 3 + NCX builder, and
//! WebView probe scripts used by both desktop (`src/gongzicp/`) and Android.

use super::jjwxc::html_lines;
use super::webnovel_epub::{self, BookMeta, ChapterDoc};
pub use super::webnovel_epub::{
    Built, Heading, TextMoves, banner, chinese_numeral, format_utc_iso, is_extra, moved, moved_end,
    name_uuid,
};
use aes::Aes128;
use base64::Engine as _;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::LazyLock;

type Aes128CbcDec = cbc::Decryptor<Aes128>;

pub const LOGIN_URL: &str = "https://www.gongzicp.com/login/signIn";
pub const MOBILE_LOGIN_URL: &str = "https://m.gongzicp.com/login/signIn";
pub const HOME_URL: &str = "https://www.gongzicp.com/";
pub const AUTH_BASIC: &str = "Basic 6ZmI5aSn5a6dOmNwMTIzNDU2";
pub const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
pub const COVER_LIMIT: u64 = 8 * 1024 * 1024;

/// Static AES-128-CBC key & IV from Gongzicp's `class HL` (`new HL("iGzsYn", "dTBMUnJidSRFbg==")`).
const AES_KEY: &[u8; 16] = b"u0LRrbu$Enm84koA";
const AES_IV: &[u8; 16] = b"$h$b3!iGzsYnnshj";

/// Probe current WebView auth tokens and location.
pub const AUTH_PROBE_JS: &str = r#"(() => {
  try {
    return {
      host: location.host || '',
      path: location.pathname || '',
      ready: document.readyState || '',
      token: sessionStorage.getItem('token') || '',
      refreshToken: localStorage.getItem('refresh_token') || ''
    };
  } catch (e) {
    return { host: '', path: '', ready: '', token: '', refreshToken: '' };
  }
})()"#;

/// Probe whether a Gongzicp captcha challenge on `/read-<cid>.html` has been
/// cleared by checking the XHR hook flags in `sessionStorage` (`readCheck`
/// returning `code: 200`, or `chapterGetInfo` returning non-empty ciphertext).
pub const CAPTCHA_PROBE_JS: &str = r#"(() => {
  try {
    return {
      host: location.host || '',
      path: location.pathname || '',
      ready: document.readyState || '',
      checkOk: !!sessionStorage.getItem('__yedu_cp_check_ok'),
      lastUrl: sessionStorage.getItem('__yedu_cp_last_url') || '',
      lastCh: sessionStorage.getItem('__yedu_cp_last_ch') || ''
    };
  } catch (e) {
    return { host: '', path: '', ready: '', checkOk: false, lastUrl: '', lastCh: '' };
  }
})()"#;

/// Build a JS snippet that kicks off a same-origin `fetch()` inside the WebView
/// page context and stores the result in `window.__yeduCpFetch`.
pub fn start_api_fetch_js(req_id: u64, path_and_query: &str) -> String {
    let url_js = serde_json::to_string(path_and_query).unwrap_or_else(|_| "\"\"".to_owned());
    let auth_js = serde_json::to_string(AUTH_BASIC).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        r#"(() => {{
  const id = {req_id};
  window.__yeduCpFetch = {{ id, done: false, status: 0, body: '', error: '' }};
  const token = sessionStorage.getItem('token') || '';
  fetch({url_js}, {{
    method: 'GET',
    credentials: 'include',
    headers: {{
      'Accept': 'application/json, text/plain, */*',
      'Client': 'pc',
      'Lang': 'cn',
      'Authorization': {auth_js},
      'Token': token,
      'token': token
    }}
  }}).then(async r => {{
    const body = await r.text();
    if (window.__yeduCpFetch && window.__yeduCpFetch.id === id) {{
      window.__yeduCpFetch = {{ id, done: true, status: r.status, body, error: '' }};
    }}
  }}).catch(e => {{
    if (window.__yeduCpFetch && window.__yeduCpFetch.id === id) {{
      window.__yeduCpFetch = {{ id, done: true, status: 0, body: '', error: String(e) }};
    }}
  }});
  return true;
}})()"#
    )
}

/// Poll the result started by [`start_api_fetch_js`].
pub const POLL_API_FETCH_JS: &str = r#"(() => window.__yeduCpFetch || null)()"#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterInfo {
    /// Globally unique Gongzicp chapter ID (`cid`).
    pub cid: u64,
    /// Display order from `chapterGetList` (fallback: 1-based position).
    pub order: u32,
    /// Place among chapters proper, excluding extras (番外, 楔子, …).
    pub ordinal: u32,
    pub name: String,
    pub volume: String,
    pub words: u32,
    pub vip: bool,
    /// True if free, purchased (`is_sub` / `whole_book_is_bought`), or limited-time free.
    pub owned: bool,
    /// False if locked (`lock`) or abnormal status (`chapter_status != 1`).
    pub available: bool,
    /// True when the novel disables web viewing for paid chapters (`!page_view_status`).
    pub app_only: bool,
    pub price: u32,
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
    pub page_view_status: bool,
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
    pub page_view_status: bool,
    pub chapters: Vec<ChapterInfo>,
}

/// A chapter's text and author's note (`postscript`), one paragraph per line.
/// An empty line is a blank line the author left (never two in a row, first or last).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub lines: Vec<String>,
    pub note: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChapterResponse {
    Ok(Text),
    Unbought,
    NeedSignIn,
    CaptchaRequired { check: u32 },
    Failed(String),
}

pub struct Chapter<'a> {
    pub info: &'a ChapterInfo,
    pub paragraphs: &'a [String],
    pub note: &'a [String],
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid regex")
}

/// Accepts a bare novel ID, `CP<id>`, or any Gongzicp novel link that carries one.
pub fn parse_novel_id(input: &str) -> Option<String> {
    static NOVEL_HTML: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)/novel-(\d+)(?:\.html)?"));
    static NOVEL_PATH: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)/novel/(\d+)"));
    static QUERY_ID: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)[?&](?:nid|id)=(\d+)"));
    static CP_PREFIX: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bCP\s*(\d+)"));
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        let t = text.trim_start_matches('0');
        return (!t.is_empty()).then(|| t.to_owned());
    }
    for r in [&*NOVEL_HTML, &*NOVEL_PATH, &*QUERY_ID, &*CP_PREFIX] {
        if let Some(c) = r.captures(text) {
            let t = c[1].trim_start_matches('0');
            if !t.is_empty() {
                return Some(t.to_owned());
            }
        }
    }
    None
}

/// Parse `/webapi/user/getUserInfo` JSON -> `Ok(Some(nickname))` when signed in,
/// `Ok(None)` when signed out (`code == 9996`), or `Err` on unexpected response.
pub fn parse_user_info(json_str: &str) -> Result<Option<String>, String> {
    let v: Value = serde_json::from_str(json_str).map_err(|e| format!("Invalid user JSON: {e}"))?;
    let code = v.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 9996 {
        return Ok(None);
    }
    if code != 200 {
        let msg = v.get("msg").and_then(Value::as_str).unwrap_or("unknown");
        return Err(format!("Gongzicp user check failed ({code}): {msg}"));
    }
    let nick = v
        .pointer("/data/info/nick_name")
        .or_else(|| v.pointer("/data/info/account_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    Ok(Some(nick))
}

/// Parse `/webapi/novel/novelInfo?id=<id>` JSON into [`NovelMeta`].
pub fn parse_novel_info(id: &str, json_str: &str) -> Result<NovelMeta, String> {
    let v: Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid novel JSON: {e}"))?;
    let code = v.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 200 {
        let msg = v
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("novel not found");
        return Err(format!("Gongzicp novel {id}: {msg} (code {code})"));
    }
    let d = v
        .get("data")
        .filter(|x| x.is_object())
        .ok_or_else(|| format!("Gongzicp has no novel {id} (or it was removed)."))?;
    let title = str_field(d, "novel_name");
    if title.is_empty() {
        return Err(format!("Gongzicp has no novel {id} (or it was removed)."));
    }
    let author = str_field(d, "author_nickname");
    let cover_raw = str_field(d, "novel_cover");
    let cover_url = (!cover_raw.is_empty() && !cover_raw.to_lowercase().contains("default"))
        .then(|| normalize_url(&cover_raw));
    let tagline = str_field(d, "novel_desc");
    let intro_html = str_field(d, "novel_info");
    let intro = if intro_html.is_empty() {
        Vec::new()
    } else {
        html_lines(&intro_html)
    };
    let mut tags = Vec::new();
    for key in ["type_list", "tag_list"] {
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
    let status = str_field(d, "novel_process");
    let page_view_status = d
        .get("page_view_status")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let actual_id = d
        .get("novel_id")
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
        page_view_status,
    })
}

/// Parse `/webapi/novel/chapterGetList?nid=<id>` JSON into an ordered chapter list.
pub fn parse_chapter_list(
    json_str: &str,
    page_view_status: bool,
) -> Result<Vec<ChapterInfo>, String> {
    let v: Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid chapter list JSON: {e}"))?;
    let code = v.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 200 {
        let msg = v
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("failed to load chapter list");
        return Err(format!("Gongzicp chapter list failed ({code}): {msg}"));
    }
    let list = v
        .pointer("/data/list")
        .and_then(Value::as_array)
        .ok_or_else(|| "Gongzicp returned no chapter list.".to_owned())?;

    let mut chapters = Vec::new();
    let mut seen_cids = HashSet::new();
    let mut volume = String::new();
    let mut seq: u32 = 0;
    let mut ordinal: u32 = 0;

    for item in list {
        match item.get("type").and_then(Value::as_str) {
            Some("volume") => {
                volume = str_field(item, "name");
            }
            Some("item") => {
                let Some(cid) = item.get("id").and_then(value_as_u64) else {
                    continue;
                };
                if !seen_cids.insert(cid) {
                    continue;
                }
                seq += 1;
                let name = str_field(item, "name");
                let order = item
                    .get("order")
                    .and_then(value_as_u64)
                    .map(|n| n as u32)
                    .unwrap_or(seq);
                let words = parse_words(item.get("kt_number"));
                let pay = value_as_bool(item.get("pay"));
                let chapter_type = item.get("chapter_type").and_then(value_as_u64).unwrap_or(0);
                let vip = pay || chapter_type == 1;
                let is_sub = value_as_bool(item.get("is_sub"));
                let is_free_limit = item
                    .get("is_free_limit")
                    .and_then(value_as_u64)
                    .unwrap_or(0)
                    == 1;
                let whole_bought = item
                    .get("whole_book_is_bought")
                    .and_then(value_as_u64)
                    .unwrap_or(0)
                    == 1;
                let owned = !vip || is_sub || is_free_limit || whole_bought;
                let lock = value_as_bool(item.get("lock"));
                let chapter_status = item
                    .get("chapter_status")
                    .and_then(value_as_u64)
                    .unwrap_or(1);
                let available = !lock && chapter_status == 1;
                let app_only = !page_view_status && vip;
                let price = item.get("price").and_then(value_as_u64).unwrap_or(0) as u32;

                if !is_extra(&name) {
                    ordinal += 1;
                }
                chapters.push(ChapterInfo {
                    cid,
                    order,
                    ordinal: ordinal.max(1),
                    name,
                    volume: volume.clone(),
                    words,
                    vip,
                    owned,
                    available,
                    app_only,
                    price,
                });
            }
            _ => {}
        }
    }
    if chapters.is_empty() {
        return Err("This Gongzicp novel has no chapters yet.".to_owned());
    }
    Ok(chapters)
}

/// Decrypt a Base64 AES-128-CBC (PKCS#7) `chapterInfo.content` payload.
pub fn decrypt_content(b64: &str) -> Result<String, String> {
    let trimmed = b64.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut buf = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|e| format!("Invalid chapter base64: {e}"))?;
    if buf.is_empty() || !buf.len().is_multiple_of(16) {
        return Err(format!("Unexpected ciphertext length {}", buf.len()));
    }
    let plain = Aes128CbcDec::new(AES_KEY.into(), AES_IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| "Chapter decryption failed (padding mismatch)".to_owned())?;
    String::from_utf8(plain.to_vec()).map_err(|e| format!("Invalid UTF-8 after decrypt: {e}"))
}

/// Parse `/webapi/novel/chapterGetInfo?cid=<cid>&server=0` JSON and decrypt its text.
pub fn parse_chapter_info(json_str: &str) -> ChapterResponse {
    let v: Value = match serde_json::from_str(json_str) {
        Ok(v) => v,
        Err(e) => return ChapterResponse::Failed(format!("Invalid chapter JSON: {e}")),
    };
    let code = v.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 9996 {
        return ChapterResponse::NeedSignIn;
    }
    if code != 200 {
        let msg = v
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return ChapterResponse::Failed(format!("Gongzicp error {code}: {msg}"));
    }
    let check = v.pointer("/data/check").and_then(value_as_u64).unwrap_or(1) as u32;
    let Some(ci) = v.pointer("/data/chapterInfo").filter(|x| x.is_object()) else {
        return ChapterResponse::Failed("Missing chapterInfo in response".to_owned());
    };
    let lock = ci.get("lock").and_then(value_as_u64).unwrap_or(0);
    let status = ci.get("status").and_then(value_as_u64).unwrap_or(1);
    if lock != 0 || status != 1 {
        return ChapterResponse::Failed("Chapter is locked or unavailable".to_owned());
    }
    let is_sub = value_as_bool(ci.get("isSub"));
    let is_free_limit = ci.get("is_free_limit").and_then(value_as_u64).unwrap_or(0) == 1;
    let price = ci.get("chapterPrice").and_then(value_as_u64).unwrap_or(0);
    let chapter_ispay = ci.get("chapter_ispay").and_then(value_as_u64).unwrap_or(0);
    let chapter_type = ci.get("chapter_type").and_then(value_as_u64).unwrap_or(0);
    let allowed =
        is_sub || is_free_limit || (price == 0 && chapter_ispay == 0 && chapter_type == 0);

    let enc = str_field(ci, "content");
    if enc.is_empty() {
        return if !allowed {
            ChapterResponse::Unbought
        } else {
            ChapterResponse::CaptchaRequired { check }
        };
    }
    let plain = match decrypt_content(&enc) {
        Ok(p) => p,
        Err(e) => return ChapterResponse::Failed(e),
    };
    if plain.trim().is_empty() {
        return if allowed {
            ChapterResponse::CaptchaRequired { check }
        } else {
            ChapterResponse::Unbought
        };
    }
    let postscript = str_field(ci, "postscript");
    let text = clean_chapter_text(&plain, &postscript);
    if text.lines.is_empty() {
        return if allowed {
            ChapterResponse::CaptchaRequired { check }
        } else {
            ChapterResponse::Unbought
        };
    }
    ChapterResponse::Ok(text)
}

pub fn is_watermark(line: &str) -> bool {
    line.contains("长佩文学网（https://www.gongzicp.com")
        || line == "长佩文学网"
        || line == "长佩文学"
}

/// Clean plain UTF-8 chapter text and postscript, keeping intentional single blank lines.
pub fn clean_chapter_text(plain: &str, postscript: &str) -> Text {
    Text {
        lines: clean_lines(plain),
        note: clean_lines(postscript),
    }
}

fn clean_lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut after_watermark = false;
    for part in raw.split('\n') {
        let l = part
            .trim_end_matches('\r')
            .trim_matches([' ', '\t', '\u{a0}', '\u{3000}']);
        if l.is_empty() {
            if !after_watermark && out.last().is_some_and(|p| !p.is_empty()) {
                out.push(String::new());
            }
        } else if is_watermark(l) {
            if out.last().is_some_and(String::is_empty) {
                out.pop();
            }
            after_watermark = true;
        } else {
            out.push(l.to_owned());
            after_watermark = false;
        }
    }
    trim_blank(&mut out);
    out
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

/// Compute volume banners for an ordered list of chapters: show a volume label on
/// the first chapter of each new volume when the novel has multiple distinct
/// volumes or a non-generic volume name (other than `"正文"`).
fn volume_banners<'a>(chapters: &'a [Chapter<'a>]) -> Vec<Option<&'a str>> {
    let distinct: HashSet<&str> = chapters
        .iter()
        .map(|c| c.info.volume.trim())
        .filter(|v| !v.is_empty())
        .collect();
    let show = distinct.len() > 1 || distinct.iter().any(|v| *v != "正文");
    if !show {
        return vec![None; chapters.len()];
    }
    let mut prev: Option<&str> = None;
    chapters
        .iter()
        .map(|c| {
            let cur = c.info.volume.trim();
            if !cur.is_empty() && prev != Some(cur) {
                prev = Some(cur);
                Some(cur)
            } else {
                None
            }
        })
        .collect()
}

/// Build a deterministic Gongzicp EPUB 3 + NCX byte buffer and spine list.
/// Chapters are emitted in the order given (matching `chapterGetList` order).
pub fn write_epub(
    novel: &Novel,
    cover: Option<&[u8]>,
    chapters: &[Chapter<'_>],
    modified: i64,
) -> Result<Built, String> {
    let uid_seed = format!("gongzicp:{}", novel.id);
    let source_url = format!("https://www.gongzicp.com/novel-{}.html", novel.id);
    let meta = BookMeta {
        uid_seed: &uid_seed,
        publisher: "长佩文学",
        source_url: &source_url,
        title: &novel.title,
        author: &novel.author,
        tagline: &novel.tagline,
        intro: &novel.intro,
        tags: &novel.tags,
        status: &novel.status,
    };
    let banners = volume_banners(chapters);
    let docs: Vec<ChapterDoc<'_>> = chapters
        .iter()
        .zip(banners)
        .map(|(ch, vol)| ChapterDoc {
            id: chapter_id(ch.info.cid),
            heading: heading_of(ch.info),
            volume_banner: vol,
            paragraphs: ch.paragraphs,
            note: ch.note,
        })
        .collect();
    webnovel_epub::write_epub(&meta, cover, &docs, modified, str::to_owned)
}

pub fn text_moves(
    info: &ChapterInfo,
    volume_banner: Option<&str>,
    old: (&[String], &[String]),
    new: (&[String], &[String]),
) -> TextMoves {
    webnovel_epub::text_moves(&heading_of(info), volume_banner, old, new, str::to_owned)
}

pub fn file_name(title: &str, id: &str) -> String {
    webnovel_epub::safe_file_name(title, "gongzicp", id)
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

fn parse_words(v: Option<&Value>) -> u32 {
    let Some(v) = v else { return 0 };
    if let Some(n) = v.as_u64() {
        return n as u32;
    }
    if let Some(s) = v.as_str() {
        let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
        return digits.parse().unwrap_or(0);
    }
    0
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
    use cbc::cipher::BlockEncryptMut;

    type Aes128CbcEnc = cbc::Encryptor<Aes128>;

    fn encrypt_for_test(plain: &str) -> String {
        let data = plain.as_bytes();
        let mut buf = vec![0u8; data.len() + 16];
        buf[..data.len()].copy_from_slice(data);
        let ct = Aes128CbcEnc::new(AES_KEY.into(), AES_IV.into())
            .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
            .unwrap();
        base64::engine::general_purpose::STANDARD.encode(ct)
    }

    #[test]
    fn novel_id_parsing() {
        assert_eq!(
            parse_novel_id("https://www.gongzicp.com/novel-273600.html").as_deref(),
            Some("273600")
        );
        assert_eq!(
            parse_novel_id("https://m.gongzicp.com/novel-273600.html?foo=1").as_deref(),
            Some("273600")
        );
        assert_eq!(parse_novel_id("CP273600").as_deref(), Some("273600"));
        assert_eq!(parse_novel_id("cp 00273600").as_deref(), Some("273600"));
        assert_eq!(parse_novel_id("273600").as_deref(), Some("273600"));
        assert_eq!(parse_novel_id(""), None);
        assert_eq!(parse_novel_id("https://example.com/"), None);
    }

    #[test]
    fn decrypts_live_empty_captcha_ciphertext_and_round_trips_utf8() {
        // Exact ciphertext returned live by Gongzicp when soft-blocked by Aliyun Captcha.
        assert_eq!(decrypt_content("K0+6A7kw8NJQDwGfBBGjKg==").unwrap(), "");
        let sample = "第一段。\n\n第二段，包含中文标点！";
        let ct = encrypt_for_test(sample);
        assert_eq!(decrypt_content(&ct).unwrap(), sample);
    }

    #[test]
    fn parses_novel_info_and_chapter_list() {
        let info_json = r#"{
            "code": 200,
            "msg": "操作成功",
            "data": {
                "novel_id": 273600,
                "novel_name": "有名",
                "author_nickname": "木更木更",
                "novel_process": "完结",
                "novel_cover": "https://resourcecp-cdn.gongzicp.com/uploads/cover.png",
                "novel_desc": "无实。",
                "novel_info": "<p>第一行</p><p>第二行</p>",
                "type_list": ["纯爱", "现代"],
                "tag_list": ["甜宠", "HE", "现代"],
                "page_view_status": true
            }
        }"#;
        let meta = parse_novel_info("273600", info_json).unwrap();
        assert_eq!(meta.title, "有名");
        assert_eq!(meta.author, "木更木更");
        assert_eq!(meta.intro, ["第一行", "第二行"]);
        assert_eq!(meta.tags, ["纯爱", "现代", "甜宠", "HE"]);
        assert!(meta.page_view_status);

        let list_json = r#"{
            "code": 200,
            "data": {
                "list": [
                    {"type": "volume", "vid": "1", "name": "正文"},
                    {"type": "item", "id": 1896248, "name": "丑闻", "order": "1", "kt_number": "3,674", "lock": false, "chapter_status": 1, "pay": false, "is_sub": false, "price": 0, "is_free_limit": 0, "whole_book_is_bought": 0, "chapter_type": 0},
                    {"type": "item", "id": 1953142, "name": "真人秀", "order": "29", "kt_number": "3,372", "lock": false, "chapter_status": 1, "pay": true, "is_sub": true, "price": 11, "is_free_limit": 0, "whole_book_is_bought": 0, "chapter_type": 0},
                    {"type": "volume", "vid": "2", "name": "番外"},
                    {"type": "item", "id": 2000001, "name": "番外一", "order": "30", "kt_number": "2,100", "lock": false, "chapter_status": 1, "pay": true, "is_sub": false, "price": 9, "is_free_limit": 0, "whole_book_is_bought": 0, "chapter_type": 0}
                ]
            }
        }"#;
        let chs = parse_chapter_list(list_json, true).unwrap();
        assert_eq!(chs.len(), 3);
        assert_eq!(chs[0].words, 3674);
        assert!(!chs[0].vip && chs[0].owned && chs[0].available);
        assert!(chs[1].vip && chs[1].owned && !chs[1].app_only);
        assert!(chs[2].vip && !chs[2].owned && chs[2].volume == "番外");
        assert_eq!(chs[2].ordinal, 2); // extra doesn't advance ordinal
    }

    #[test]
    fn chapter_info_distinguishes_ok_unbought_captcha_and_signin() {
        assert_eq!(
            parse_chapter_info(r#"{"code": 9996, "msg": "请登录"}"#),
            ChapterResponse::NeedSignIn
        );
        // Unauthenticated VIP chapter
        assert_eq!(
            parse_chapter_info(
                r#"{"code":200,"data":{"check":2,"chapterInfo":{"isSub":0,"chapterPrice":11,"lock":0,"status":1,"content":""}}}"#
            ),
            ChapterResponse::Unbought
        );
        // Free/owned chapter soft-blocked with encrypted empty string
        assert_eq!(
            parse_chapter_info(
                r#"{"code":200,"data":{"check":2,"chapterInfo":{"isSub":1,"chapterPrice":0,"lock":0,"status":1,"content":"K0+6A7kw8NJQDwGfBBGjKg=="}}}"#
            ),
            ChapterResponse::CaptchaRequired { check: 2 }
        );
        // Normal decrypted chapter with postscript & blank line
        let enc = encrypt_for_test(
            "　　第一段。\n\n　　第二段。\n长佩文学网（https://www.gongzicp.com）",
        );
        let payload = serde_json::json!({
            "code": 200,
            "data": {
                "check": 1,
                "chapterInfo": {
                    "isSub": 1,
                    "chapterPrice": 0,
                    "lock": 0,
                    "status": 1,
                    "content": enc,
                    "postscript": "作者的话\n\n谢谢支持"
                }
            }
        })
        .to_string();
        assert_eq!(
            parse_chapter_info(&payload),
            ChapterResponse::Ok(Text {
                lines: vec!["第一段。".into(), String::new(), "第二段。".into()],
                note: vec!["作者的话".into(), String::new(), "谢谢支持".into()],
            })
        );
    }

    #[test]
    fn epub_is_deterministic_and_extracts_cleanly() {
        let ch1 = ChapterInfo {
            cid: 1896248,
            order: 1,
            ordinal: 1,
            name: "丑闻".into(),
            volume: "正文".into(),
            words: 100,
            vip: false,
            owned: true,
            available: true,
            app_only: false,
            price: 0,
        };
        let ch2 = ChapterInfo {
            cid: 2000001,
            order: 2,
            ordinal: 1,
            name: "番外一".into(),
            volume: "番外".into(),
            words: 80,
            vip: true,
            owned: true,
            available: true,
            app_only: false,
            price: 10,
        };
        let novel = Novel {
            id: "273600".into(),
            title: "有名".into(),
            author: "木更木更".into(),
            cover_url: None,
            tagline: "无实。".into(),
            intro: vec!["文案第一行".into()],
            tags: vec!["纯爱".into(), "甜宠".into()],
            status: "完结".into(),
            page_view_status: true,
            chapters: vec![ch1.clone(), ch2.clone()],
        };
        let p1 = vec!["第一段。".into(), String::new(), "第二段。".into()];
        let n1 = vec!["后记一".into()];
        let p2 = vec!["番外正文。".into()];
        let chapters = [
            Chapter {
                info: &ch1,
                paragraphs: &p1,
                note: &n1,
            },
            Chapter {
                info: &ch2,
                paragraphs: &p2,
                note: &[],
            },
        ];
        let a = write_epub(&novel, None, &chapters, 1_700_000_000).unwrap();
        let b = write_epub(&novel, None, &chapters, 1_700_000_000).unwrap();
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.spine, ["titlepage", "intro", "ch_1896248", "ch_2000001"]);
        let loaded = hanstat_reading_core::extract::epub::load(a.bytes).unwrap();
        assert!(!loaded.sections.is_empty());
    }
}

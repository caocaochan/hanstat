//! Shared pure-Rust JJWXC (晋江文学城) parser, VIP obfuscation font decoder,
//! deterministic EPUB 3 + NCX builder, and WebView probe constants used by both
//! desktop (`src/jjwxc/`) and Android (`jjwxc/*.kt`).

use hanstat_reading_core::chars::is_han;
use md5::{Digest as _, Md5};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub const LOGIN_URL: &str = "https://m.jjwxc.net/my/login?login_mode=jjwxc";
pub const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
pub const COVER_LIMIT: u64 = 8 * 1024 * 1024;
pub const FONT_LIMIT: u64 = 4 * 1024 * 1024;

pub const RENDER: usize = 48;
pub const GRID: usize = 16;
pub const GRID_LEN: usize = GRID * GRID;
pub const CACHE_MAGIC: u32 = 0x4A4A_4650; // "JJFP"

pub type Fingerprint = [f32; GRID_LEN];

pub const LOGIN_PROBE_JS: &str = r#"(() => {
  const visible = el => !!el && !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length);
  const captcha = document.querySelector('#captcha_wrapper *');
  const code = document.getElementById('checkdevicecode');
  const title = document.getElementById('current_device_title');
  const text = el => (el?.innerText || '').trim();
  const tip = text(document.querySelector('.deviceTip'));
  const send = document.querySelector('.sendcode');
  const err = text(document.getElementById('errormessage'));
  return {
    host: location.host,
    path: location.pathname,
    ready: document.readyState,
    form: !!document.getElementById('loginname'),
    target: tip.match(/[\w.*+-]+@[\w.-]+|\d[\d*]{6,}\d/)?.[0] || '',
    viaPhone: /手机|短信/.test(text(title)),
    err: err.startsWith('请根据提示输入验证码') ? '' : err,
    countdown: send?.disabled || ['disabled', 'true', ''].includes(send?.getAttribute('disabled'))
      ? Number(text(send).match(/\d+/)?.[0] || 1) : 0,
    code: visible(code),
    challenge: visible(captcha) || (visible(title) && !visible(code))
  };
})()"#;

pub const VIP_PROBE_JS: &str = r#"(() => {
  if (window.__yeduStale) return { status: 'navigating' };
  if (location.pathname.indexOf(__PATH__) !== 0) {
    if (location.pathname.indexOf('/login') >= 0) return { status: 'locked', signIn: true };
    return { status: 'navigating' };
  }
  const text = document.body ? document.body.innerText || '' : '';
  const li = document.querySelector('ul.content_ul > li');
  if (!li) {
    if (text.includes('请先登') || text.includes('请登入') || text.includes('请登录')) return { status: 'locked', signIn: true };
    if (text.includes('需要购买') || text.includes('购买本章') || text.includes('订阅本章')) return { status: 'locked', signIn: false };
    if (text.includes('访问过于频繁') || text.includes('操作过于频繁')) return { status: 'rate' };
    if (text.includes('Unable to Complete Request')) return { status: 'error', detail: 'unable to complete request' };
    return { status: 'waiting' };
  }
  const t = (li.textContent || '').trim();
  if (!t || t.includes('vip内容加载中') || t.length < 40) return { status: 'waiting' };
  if (t.includes('vip内容加载失败') || t.includes('vip内容解码错误')) return { status: 'error', detail: t.slice(0, 80) };
  // The text comes before the author's note, which is further down the page.
  if (document.readyState === 'loading') return { status: 'waiting' };
  const m = (document.documentElement.innerHTML || '').match(/jjwxcfont_[a-zA-Z0-9_]+/);
  // Some of the text is not in the page but in its styles, as what `::before`
  // and `::after` of a few <span>s show. Which pieces changes over time.
  let found = false;
  const shownBy = (e, which) => {
    const s = getComputedStyle(e, which);
    if (s.display === 'none' || s.visibility === 'hidden') return '';
    let out = '';
    for (const m of s.content.matchAll(/"((?:[^"\\]|\\[\s\S])*)"|attr\(\s*([\w-]+)\s*\)/g)) {
      out += m[2] ? e.getAttribute(m[2]) || '' : m[1].replace(/\\(?:([0-9a-fA-F]{1,6})\s?|([\s\S]))/g,
        (_, hex, c) => hex ? String.fromCodePoint(parseInt(hex, 16)) : c);
    }
    if (out) found = true;
    return out;
  };
  const whole = (root) => {
    const copy = root.cloneNode(true);
    const to = copy.querySelectorAll('*');
    root.querySelectorAll('*').forEach((e, i) => {
      if (getComputedStyle(e).display === 'none') return;
      const before = shownBy(e, '::before'), after = shownBy(e, '::after');
      if (before) to[i].prepend(before);
      if (after) to[i].append(after);
    });
    return copy.innerHTML || '';
  };
  const html = whole(li);
  if (!found && li.querySelector('span[class^="c_"]')) {
    // The styles may still be on their way.
    window.__yeduStyles = window.__yeduStyles || Date.now();
    if (Date.now() - window.__yeduStyles < 3000) return { status: 'waiting' };
  }
  const note = document.getElementById('note_str');
  return { status: 'ok', html, note: note ? whole(note) : '', font: m ? m[0] : '' };
})()"#;

/// Bundled `glyf` SHA-256 prefix -> character map (200 glyphs, shared by desktop and Android).
pub static EXACT_GLYF_MAP: LazyLock<HashMap<String, char>> = LazyLock::new(|| {
    let map: HashMap<String, String> = serde_json::from_str(include_str!(
        "../../../../android/app/src/main/assets/jjwxc/glyf_map.json"
    ))
    .expect("bundled JJWXC glyph map is valid JSON");
    map.into_iter()
        .filter_map(|(k, v)| Some((k, v.chars().next()?)))
        .collect()
});

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterInfo {
    pub number: u32,
    pub name: String,
    pub summary: String,
    pub words: u32,
    pub vip: bool,
    pub available: bool,
    pub ordinal: u32,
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
    pub chapters: Vec<ChapterInfo>,
}

/// A chapter's text and author's note, one paragraph per line. An empty line
/// is a blank line the author left: never two in a row, first or last.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub lines: Vec<String>,
    pub note: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FreeChapterPage {
    Story {
        story_html: String,
        note_html: String,
        font: Option<String>,
    },
    Locked {
        sign_in: bool,
    },
    RateLimited,
    Failed(String),
}

pub struct Chapter<'a> {
    pub info: &'a ChapterInfo,
    pub paragraphs: &'a [String],
    pub note: &'a [String],
}

pub struct Built {
    pub bytes: Vec<u8>,
    pub spine: Vec<String>,
}

struct Doc {
    id: String,
    href: String,
    title: String,
    body: String,
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid regex")
}

pub fn is_pua(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// Accepts a bare novel ID or any JJWXC link that carries one.
pub fn parse_novel_id(input: &str) -> Option<String> {
    static NOVELID: LazyLock<Regex> = LazyLock::new(|| re(r"novelid=(\d+)"));
    static PATH: LazyLock<Regex> = LazyLock::new(|| re(r"/(?:book2|vip|novel|book)/(\d+)"));
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| re(r"(\d{4,})"));
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        let t = text.trim_start_matches('0');
        return (!t.is_empty()).then(|| t.to_owned());
    }
    for r in [&*NOVELID, &*PATH, &*DIGITS] {
        if let Some(c) = r.captures(text) {
            return Some(c[1].to_owned());
        }
    }
    None
}

/// A redirect target resolved against the URL it came from.
pub fn resolve_redirect_url(base: &str, next: &str) -> String {
    if next.starts_with("http://") || next.starts_with("https://") {
        return next.to_owned();
    }
    if let Some(rest) = next.strip_prefix("//") {
        return format!("https://{rest}");
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let host_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| scheme_end + i);
    if next.starts_with('/') {
        format!("{}{next}", &base[..host_end])
    } else {
        let dir_end = base
            .rfind('/')
            .filter(|&i| i >= host_end)
            .unwrap_or(host_end);
        format!("{}/{next}", &base[..dir_end])
    }
}

/// The `jjwxcfont_…` a page's obfuscated glyphs come from.
pub fn font_name(html: &str) -> Option<String> {
    static FONT: LazyLock<Regex> = LazyLock::new(|| re(r"jjwxcfont_[a-zA-Z0-9_]+"));
    FONT.find(html).map(|m| m.as_str().to_owned())
}

/// The author's note of a chapter page (`<script id="note_str">` or `<div id="note_str">`).
pub fn note_html(page: &str) -> String {
    static NOTE: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r#"(?s)<script[^>]*id="note_str"[^>]*>(.*?)</script>|<div[^>]*id="note_str"[^>]*>(.*?)</div>"#,
        )
    });
    NOTE.captures(page).map_or(String::new(), |c| {
        c.get(1).or(c.get(2)).map_or("", |m| m.as_str()).to_owned()
    })
}

/// Parse a free chapter page's HTML into either its story/note fragments or a lock/rate-limit status.
pub fn parse_free_chapter_html(html: &str) -> FreeChapterPage {
    static STORY: LazyLock<Regex> = LazyLock::new(|| {
        re(r#"(?s)<ul[^>]*class="[^"]*content_ul[^"]*"[^>]*>\s*<li[^>]*>(.*?)</li>"#)
    });
    if html.contains("访问过于频繁") || html.contains("操作过于频繁") {
        return FreeChapterPage::RateLimited;
    }
    let Some(story_html) = STORY.captures(html).map(|c| c[1].to_owned()) else {
        if html.contains("需要购买") || html.contains("请先登") || html.contains("/my/login")
        {
            return FreeChapterPage::Locked {
                sign_in: html.contains("请先登"),
            };
        }
        return FreeChapterPage::Failed("no chapter text".into());
    };
    FreeChapterPage::Story {
        story_html,
        note_html: note_html(html),
        font: font_name(html),
    }
}

/// Older chapters carry the note in the text itself, after a "作者有话要说：" line.
pub fn split_note(mut lines: Vec<String>, note: Vec<String>) -> Text {
    const HEADS: [&str; 2] = ["作者有话要说", "作者有话说"];
    let at = lines
        .iter()
        .position(|l| HEADS.iter().any(|h| l.starts_with(h)));
    let mut inline = Vec::new();
    if let Some(i) = at.filter(|i| *i > 0) {
        let tail = lines.split_off(i);
        let head = &tail[0];
        let rest = HEADS
            .iter()
            .find_map(|h| head.strip_prefix(h))
            .unwrap_or("")
            .trim_start_matches([':', '：', ' ', '\u{3000}']);
        if !rest.is_empty() {
            inline.push(rest.to_owned());
        }
        inline.extend(tail.into_iter().skip(1));
    }
    trim_blank(&mut lines);
    trim_blank(&mut inline);
    inline.extend(note);
    Text {
        lines,
        note: inline,
    }
}

/// Drop the blank lines a text starts and ends with.
fn trim_blank(lines: &mut Vec<String>) {
    let end = lines
        .iter()
        .rposition(|l| !l.is_empty())
        .map_or(0, |i| i + 1);
    lines.truncate(end);
    let start = lines.iter().position(|l| !l.is_empty()).unwrap_or(0);
    lines.drain(..start);
}

pub fn is_watermark(line: &str) -> bool {
    line.contains("尽在晋江文学城") || line == "晋江文学城" || line.starts_with("@无限好文")
}

/// Replace PUA characters using `map` and drop JJWXC's trailing zero-width marks.
pub fn decode_text(raw: &str, map: &HashMap<char, char>) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\u{200C}' | '\u{200B}' | '\u{FEFF}'))
        .map(|c| *map.get(&c).unwrap_or(&c))
        .collect()
}

/// Apply `map`, clean watermarks/commas/censorship, and split inline author's notes.
/// The author's blank lines stay, as empty lines (see [`Text`]).
pub fn clean_chapter_html(
    story_html: &str,
    note_html_str: &str,
    map: &HashMap<char, char>,
) -> Result<Text, String> {
    let raw = lines_with_blanks(story_html);
    if raw.iter().all(String::is_empty) {
        return Err("empty chapter".to_owned());
    }
    let raw_note = lines_with_blanks(note_html_str);
    Ok(split_note(
        clean_lines(&raw, map),
        clean_lines(&raw_note, map),
    ))
}

/// Decoded and tidied lines without watermarks. Blank lines in a row become
/// one; those around a watermark go with it, as do the first and last.
fn clean_lines(raw: &[String], map: &HashMap<char, char>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    let mut after_watermark = false;
    for l in raw {
        let l = decode_text(l, map);
        let l = tidy_line(l.trim_matches([' ', '\t', '\u{a0}', '\u{3000}']));
        if l.is_empty() {
            if !after_watermark && out.last().is_some_and(|p| !p.is_empty()) {
                out.push(l);
            }
        } else if is_watermark(&l) {
            if out.last().is_some_and(String::is_empty) {
                out.pop();
            }
            after_watermark = true;
        } else {
            out.push(l);
            after_watermark = false;
        }
    }
    trim_blank(&mut out);
    out
}

/// Decode all exact `glyf` SHA-256 matches from a JJWXC TTF font and return
/// `(pua_to_char_map, unmapped_needed_pua)`.
pub fn decode_exact_from_ttf(
    ttf_bytes: &[u8],
    needed: &HashSet<char>,
) -> Result<(HashMap<char, char>, Vec<char>), String> {
    let hashes = glyf_hashes(ttf_bytes)?;
    let mut out = HashMap::new();
    let mut missing = Vec::new();
    for (cp, hash) in &hashes {
        let Some(ch) = char::from_u32(*cp).filter(|c| is_pua(*c)) else {
            continue;
        };
        match EXACT_GLYF_MAP.get(hash) {
            Some(&real) => {
                out.insert(ch, real);
            }
            None if needed.contains(&ch) => missing.push(ch),
            None => {}
        }
    }
    Ok((out, missing))
}

/// Code point -> first 16 hex digits of the SHA-256 of its raw `glyf` slice,
/// for every code point the (format 4) Unicode cmap maps.
pub fn glyf_hashes(data: &[u8]) -> Result<HashMap<u32, String>, String> {
    let u16_at = |i: usize| -> Result<u16, String> {
        data.get(i..i + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .ok_or_else(|| "truncated font".to_owned())
    };
    let u32_at = |i: usize| -> Result<u32, String> {
        data.get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "truncated font".to_owned())
    };
    let num_tables = u16_at(4)? as usize;
    let mut tables: HashMap<&[u8], usize> = HashMap::new();
    for i in 0..num_tables {
        let entry = 12 + i * 16;
        let tag = data.get(entry..entry + 4).ok_or("truncated font")?;
        tables.insert(tag, u32_at(entry + 8)? as usize);
    }
    let table = |t: &str| {
        tables
            .get(t.as_bytes())
            .copied()
            .ok_or_else(|| format!("missing {t} table"))
    };
    let (head, maxp, loca, glyf, cmap) = (
        table("head")?,
        table("maxp")?,
        table("loca")?,
        table("glyf")?,
        table("cmap")?,
    );
    let long_loca = u16_at(head + 50)? != 0;
    let num_glyphs = u16_at(maxp + 4)? as usize;
    let mut offsets = Vec::with_capacity(num_glyphs + 1);
    for g in 0..=num_glyphs {
        offsets.push(if long_loca {
            u32_at(loca + g * 4)? as usize
        } else {
            u16_at(loca + g * 2)? as usize * 2
        });
    }
    let subtables = u16_at(cmap + 2)? as usize;
    let mut sub = None;
    for i in 0..subtables {
        let rec = cmap + 4 + i * 8;
        let (platform, encoding) = (u16_at(rec)?, u16_at(rec + 2)?);
        if platform == 3 && (encoding == 1 || encoding == 10) {
            sub = Some(cmap + u32_at(rec + 4)? as usize);
            if encoding == 1 {
                break;
            }
        }
    }
    let sub = sub.ok_or("no Unicode cmap subtable")?;
    let format = u16_at(sub)?;
    if format != 4 {
        return Err(format!("unsupported cmap format {format}"));
    }
    let seg_count = u16_at(sub + 6)? as usize / 2;
    let end_base = sub + 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    let mut out = HashMap::new();
    for s in 0..seg_count {
        let start = u16_at(start_base + s * 2)? as u32;
        let end = u16_at(end_base + s * 2)? as u32;
        if start == 0xFFFF {
            break;
        }
        let delta = u16_at(delta_base + s * 2)? as i16 as i32;
        let range_offset = u16_at(range_base + s * 2)? as usize;
        for cp in start..=end {
            let gid = if range_offset == 0 {
                ((cp as i32 + delta) & 0xFFFF) as usize
            } else {
                let addr = range_base + s * 2 + range_offset + (cp - start) as usize * 2;
                match u16_at(addr)? {
                    0 => 0,
                    raw => ((raw as i32 + delta) & 0xFFFF) as usize,
                }
            };
            if gid == 0 || gid >= num_glyphs {
                continue;
            }
            let (a, b) = (offsets[gid], offsets[gid + 1]);
            if b > a && glyf + b <= data.len() {
                let digest = Sha256::digest(&data[glyf + a..glyf + b]);
                let hex: String = digest[..8].iter().map(|x| format!("{x:02x}")).collect();
                out.insert(cp, hex);
            }
        }
    }
    Ok(out)
}

/// The 3,755 level-1 characters of GB 2312 (rows 16–55).
pub fn gb2312_level1() -> Vec<char> {
    let mut bytes = Vec::with_capacity(7510);
    for hi in 0xB0..=0xD7_u8 {
        let max_lo = if hi == 0xD7 { 0xF9 } else { 0xFE };
        for lo in 0xA1..=max_lo {
            bytes.push(hi);
            bytes.push(lo);
        }
    }
    let (text, _, _) = encoding_rs::GB18030.decode(&bytes);
    let mut seen = HashSet::new();
    text.chars()
        .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c) && seen.insert(*c))
        .collect()
}

pub fn dot(a: &Fingerprint, b: &Fingerprint) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn read_ref_cache(path: &Path) -> Option<Vec<(char, Fingerprint)>> {
    let bytes = std::fs::read(path).ok()?;
    let u32_at = |i: usize| Some(u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    if u32_at(0)? != CACHE_MAGIC {
        return None;
    }
    let count = u32_at(4)? as usize;
    let mut out = Vec::with_capacity(count);
    let mut at = 8;
    for _ in 0..count {
        let ch =
            char::from_u32(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)?;
        let q = bytes.get(at + 2..at + 2 + GRID_LEN)?;
        at += 2 + GRID_LEN;
        let mut v = [0f32; GRID_LEN];
        let mut norm = 0f32;
        for (o, b) in v.iter_mut().zip(q) {
            *o = *b as f32 / 255.0;
            norm += *o * *o;
        }
        if norm > 1e-6 {
            let inv = 1.0 / norm.sqrt();
            v.iter_mut().for_each(|x| *x *= inv);
            out.push((ch, v));
        }
    }
    Some(out)
}

pub fn write_ref_cache(path: &Path, items: &[(char, Fingerprint)]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = Vec::with_capacity(8 + items.len() * (2 + GRID_LEN));
    out.extend_from_slice(&CACHE_MAGIC.to_be_bytes());
    out.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for (ch, v) in items {
        out.extend_from_slice(&(*ch as u32 as u16).to_be_bytes());
        let peak = v.iter().copied().fold(1e-6f32, f32::max);
        out.extend(
            v.iter()
                .map(|x| ((x / peak) * 255.0).clamp(0.0, 255.0) as u8),
        );
    }
    let tmp = path.with_extension("bin.tmp");
    std::fs::File::create(&tmp)?.write_all(&out)?;
    std::fs::rename(tmp, path)
}

/// The book page as a [`Novel`].
pub fn parse_novel(id: &str, html: &str) -> Result<Novel, String> {
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)itemprop="articleSection">(.*?)</span>"#));
    static AUTHOR: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)itemprop="author"[^>]*>(.*?)</span>"#));
    static COVER_TAG: LazyLock<Regex> =
        LazyLock::new(|| re(r#"<img[^>]*class="noveldefaultimage"[^>]*>"#));
    static SRC: LazyLock<Regex> = LazyLock::new(|| re(r#"\ssrc="([^"]+)""#));
    static LAZY_SRC: LazyLock<Regex> = LazyLock::new(|| re(r#"_src="([^"]+)""#));
    static INTRO: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)<div id="novelintro"[^>]*>(.*?)</div>"#));
    static TAGS: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)内容标签：</span>(.*?)<div"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| re(r">([^<>]+)</a>"));
    static TAGLINE: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)一句话简介：(.*?)</span>"));
    static STATUS: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)itemprop="updataStatus"[^>]*>(.*?)</span>"#));
    static CELL: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<td[^>]*>(.*?)</td>"));
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?s)<a[^>]*itemprop="url"[^>]*>(.*?)</a>"#));
    static WORDS: LazyLock<Regex> = LazyLock::new(|| re(r#"itemprop="wordCount">(\d+)"#));
    static SPACES: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));

    let first = |r: &Regex| r.captures(html).map(|c| c[1].to_owned());
    let title = first(&TITLE)
        .map(|t| plain_text(&t))
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| format!("JJWXC has no novel {id} (or it was removed)."))?;
    let author = first(&AUTHOR).map(|t| plain_text(&t)).unwrap_or_default();
    let cover_tag = COVER_TAG.find(html).map_or("", |m| m.as_str());
    let cover_url = [&*SRC, &*LAZY_SRC]
        .into_iter()
        .filter_map(|r| r.captures(cover_tag).map(|c| c[1].to_owned()))
        .find(|u| !u.trim().is_empty() && !u.to_lowercase().contains("default"))
        .map(|u| {
            if let Some(rest) = u.strip_prefix("//") {
                format!("https://{rest}")
            } else {
                u.replacen("http://", "https://", 1)
            }
        });
    let intro: Vec<String> = first(&INTRO)
        .map(|t| html_lines(&t).iter().map(|l| uncensor(l)).collect())
        .unwrap_or_default();
    let tags = first(&TAGS)
        .map(|block| {
            TAG.captures_iter(&block)
                .map(|c| plain_text(&c[1]))
                .filter(|t| !t.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let tagline = first(&TAGLINE)
        .map(|t| uncensor(&plain_text(&t)))
        .unwrap_or_default();
    let status = first(&STATUS).map(|t| plain_text(&t)).unwrap_or_default();

    let mut chapters: Vec<ChapterInfo> = Vec::new();
    for chunk in html.split("<tr itemprop=\"chapter\"").skip(1) {
        let row = chunk.split("</tr>").next().unwrap_or("");
        let cells: Vec<&str> = CELL
            .captures_iter(row)
            .map(|c| c.get(1).unwrap().as_str())
            .collect();
        let Some(number) = cells
            .first()
            .and_then(|c| plain_text(c).trim().parse::<u32>().ok())
        else {
            continue;
        };
        let name_cell = cells.get(1).copied().unwrap_or("");
        let name = NAME
            .captures(name_cell)
            .map(|c| plain_text(&c[1]))
            .unwrap_or_else(|| plain_text(name_cell).replace("[VIP]", ""));
        let vip = row.contains("onebook_vip") || row.contains("[VIP]");
        let locked = !name_cell.contains("itemprop=\"url\"");
        if chapters.iter().any(|c| c.number == number) {
            continue;
        }
        chapters.push(ChapterInfo {
            number,
            name: uncensor(SPACES.replace_all(&name, " ").trim()),
            summary: cells
                .get(2)
                .map(|c| uncensor(plain_text(c).trim()))
                .unwrap_or_default(),
            words: WORDS
                .captures(row)
                .and_then(|c| c[1].parse().ok())
                .unwrap_or(0),
            vip,
            available: !locked,
            ordinal: 0,
        });
    }
    chapters.sort_by_key(|c| c.number);
    let mut n = 0;
    for c in &mut chapters {
        if !is_extra(&c.name) {
            n += 1;
        }
        c.ordinal = n.max(1);
    }
    if chapters.is_empty() {
        return Err(format!("《{title}》 has no chapters yet."));
    }
    Ok(Novel {
        id: id.to_owned(),
        title,
        author,
        cover_url,
        tagline,
        intro,
        tags,
        status,
        chapters,
    })
}

const ALTERNATIVES: &[&str] = &[
    "男女", "女男", "是否", "对错", "真假", "有无", "公母", "雌雄", "阴阳", "正反", "上下", "左右",
    "前后", "好坏", "生死", "胜负", "输赢", "攻受", "受攻", "单双", "和或", "及或", "与或", "早晚",
];
const PRONOUNS: &str = "他她它祂牠你妳您我咱";

/// Rejoin Chinese words split past JJWXC's filter with `/`, `｜`, `\`, etc.
pub fn uncensor(line: &str) -> String {
    const SEPARATORS: &[char] = &['/', '／', '|', '｜', '\\'];
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if SEPARATORS.contains(&c) && i > 0 {
            let mut a = i;
            while a > 0 && chars[a - 1] == ' ' {
                a -= 1;
            }
            let mut z = i + 1;
            while z < chars.len() && chars[z] == ' ' {
                z += 1;
            }
            if a > 0 && z < chars.len() && is_han(chars[a - 1]) && is_han(chars[z]) {
                let (l, r) = (chars[a - 1], chars[z]);
                let pair: String = [l, r].iter().collect();
                let alternative = (PRONOUNS.contains(l) && PRONOUNS.contains(r))
                    || ALTERNATIVES.contains(&pair.as_str());
                if !alternative {
                    for _ in a..i {
                        out.pop();
                    }
                    i = z;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Swap ASCII `, ` between non-ASCII characters back to `，` and uncensor split words.
pub fn tidy_line(line: &str) -> String {
    let line = &uncensor(line);
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start_ok = i > 0 && !chars[i - 1].is_ascii();
        if start_ok {
            let mut j = i;
            if chars[j] == ' ' {
                j += 1;
            }
            if chars.get(j) == Some(&',') {
                let mut k = j + 1;
                if chars.get(k) == Some(&' ') && chars.get(k + 1).is_some_and(|c| !c.is_ascii()) {
                    k += 1;
                }
                if chars.get(k).is_some_and(|c| !c.is_ascii()) {
                    out.push('，');
                    i = k;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Lines of an HTML fragment split at `<br>`/`</p>`/`</div>`, tags dropped, entities decoded.
pub fn html_lines(html: &str) -> Vec<String> {
    let mut lines = lines_with_blanks(html);
    lines.retain(|l| !l.is_empty());
    lines
}

/// [`html_lines`] with an empty line for each blank line a browser shows: an
/// empty line ended by `<br>`, or a block holding only spaces. Line breaks in
/// the HTML source and the end of a block add none.
fn lines_with_blanks(html: &str) -> Vec<String> {
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<script[^>]*>.*?</script>"));
    static STYLE: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<style[^>]*>.*?</style>"));
    static BREAK: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)<br\s*/?>|</p\s*>|</div\s*>"));
    fn push(out: &mut Vec<String>, html: &str, ended_by_br: bool) {
        let text = decode_entities(&strip_tags(html));
        let before = out.len();
        out.extend(
            text.split('\n')
                .map(|l| l.trim_matches([' ', '\t', '\r', '\u{a0}', '\u{3000}']))
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
        );
        let spaces = || html.contains("&nbsp;") || text.contains(['\u{a0}', '\u{3000}']);
        if out.len() == before && (ended_by_br || spaces()) {
            out.push(String::new());
        }
    }
    let cleaned = SCRIPT.replace_all(html, "");
    let cleaned = STYLE.replace_all(&cleaned, "");
    let mut out = Vec::new();
    let mut at = 0;
    for m in BREAK.find_iter(&cleaned) {
        push(
            &mut out,
            &cleaned[at..m.start()],
            !m.as_str().starts_with("</"),
        );
        at = m.end();
    }
    push(&mut out, &cleaned[at..], false);
    out
}

pub fn plain_text(html: &str) -> String {
    decode_entities(&strip_tags(html))
        .replace('\u{a0}', " ")
        .trim_matches([' ', '\t', '\r', '\n', '\u{3000}'])
        .to_owned()
}

fn strip_tags(s: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"<[^>]+>"));
    TAG.replace_all(s, "").into_owned()
}

pub fn decode_entities(s: &str) -> String {
    static HEX: LazyLock<Regex> = LazyLock::new(|| re(r"&#x([0-9a-fA-F]+);"));
    static DEC: LazyLock<Regex> = LazyLock::new(|| re(r"&#(\d+);"));
    let s = s
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let s = HEX.replace_all(&s, |c: &regex::Captures| {
        u32::from_str_radix(&c[1], 16)
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| c[0].to_owned(), String::from)
    });
    let s = DEC.replace_all(&s, |c: &regex::Captures| {
        c[1].parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| c[0].to_owned(), String::from)
    });
    s.replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// Deterministic EPUB 3 + NCX builder
// ---------------------------------------------------------------------------

pub fn chapter_id(number: u32) -> String {
    format!("ch{number:04}")
}

/// Java's `UUID.nameUUIDFromBytes`: MD5, version 3, IETF variant.
pub fn name_uuid(bytes: &[u8]) -> String {
    let mut h: [u8; 16] = Md5::digest(bytes).into();
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;
    let hex: String = h.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Format Unix seconds as UTC ISO-8601 `YYYY-MM-DDTHH:MM:SSZ` (pure civil-date math).
pub fn format_utc_iso(unix_secs: i64) -> String {
    let secs = unix_secs.max(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Build a deterministic JJWXC EPUB 3 + NCX byte buffer and spine list.
/// `modified`: seconds since the Unix epoch.
/// Cover images are stored uncompressed (`Stored`) on both desktop and Android so
/// both platforms produce byte-identical EPUB SHA-256 hashes.
pub fn write_epub(
    novel: &Novel,
    cover: Option<&[u8]>,
    chapters: &mut [Chapter],
    modified: i64,
) -> Result<Built, String> {
    chapters.sort_by_key(|c| c.info.number);
    let cover = cover.and_then(|c| image_type(c).map(|t| (c, t)));
    let mut docs = Vec::new();
    if let Some((_, (ext, _))) = cover {
        docs.push(Doc {
            id: "cover".into(),
            href: "text/cover.xhtml".into(),
            title: "封面".into(),
            body: cover_page(novel, &format!("../images/cover.{ext}")),
        });
    }
    docs.push(Doc {
        id: "titlepage".into(),
        href: "text/titlepage.xhtml".into(),
        title: novel.title.clone(),
        body: title_page(novel),
    });
    if !novel.intro.is_empty() {
        docs.push(Doc {
            id: "intro".into(),
            href: "text/intro.xhtml".into(),
            title: "文案".into(),
            body: intro_page(novel),
        });
    }
    for ch in chapters.iter() {
        let heading = Heading::of(ch.info);
        let id = chapter_id(ch.info.number);
        docs.push(Doc {
            href: format!("text/{id}.xhtml"),
            id,
            title: heading.toc_label(),
            body: chapter_page(&heading, ch.paragraphs, ch.note),
        });
    }

    let uid = format!(
        "urn:uuid:{}",
        name_uuid(format!("jjwxc:{}", novel.id).as_bytes())
    );
    let modified_iso = format_utc_iso(modified);
    let first = chapters.first().map(|c| chapter_id(c.info.number));

    let mut opf = String::new();
    opf.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    opf.push_str("<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"zh-CN\" prefix=\"calibre: https://calibre-ebook.com\">\n");
    opf.push_str("<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:opf=\"http://www.idpf.org/2007/opf\">\n");
    opf.push_str(&format!(
        "<dc:identifier id=\"uid\">{uid}</dc:identifier>\n"
    ));
    opf.push_str(&format!(
        "<dc:title id=\"title\">{}</dc:title>\n",
        x(&novel.title)
    ));
    if !novel.author.trim().is_empty() {
        opf.push_str(&format!(
            "<dc:creator id=\"author\">{}</dc:creator>\n",
            x(&novel.author)
        ));
        opf.push_str(
            "<meta refines=\"#author\" property=\"role\" scheme=\"marc:relators\">aut</meta>\n",
        );
    }
    opf.push_str("<dc:language>zh-CN</dc:language>\n");
    opf.push_str("<dc:publisher>晋江文学城</dc:publisher>\n");
    opf.push_str(&format!(
        "<dc:source>https://www.jjwxc.net/onebook.php?novelid={}</dc:source>\n",
        novel.id
    ));
    let description: Vec<&str> = has_content(&novel.tagline)
        .then_some(novel.tagline.as_str())
        .into_iter()
        .chain(novel.intro.iter().map(String::as_str))
        .collect();
    let description = description.join("\n");
    if !description.trim().is_empty() {
        opf.push_str(&format!(
            "<dc:description>{}</dc:description>\n",
            x(&description)
        ));
    }
    for t in &novel.tags {
        opf.push_str(&format!("<dc:subject>{}</dc:subject>\n", x(t)));
    }
    opf.push_str(&format!(
        "<meta property=\"dcterms:modified\">{modified_iso}</meta>\n"
    ));
    if cover.is_some() {
        opf.push_str("<meta name=\"cover\" content=\"cover-image\"/>\n");
    }
    opf.push_str("</metadata>\n<manifest>\n");
    opf.push_str("<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n");
    opf.push_str("<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n");
    opf.push_str("<item id=\"css\" href=\"styles/book.css\" media-type=\"text/css\"/>\n");
    if let Some((_, (ext, mime))) = cover {
        opf.push_str(&format!(
            "<item id=\"cover-image\" href=\"images/cover.{ext}\" media-type=\"{mime}\" properties=\"cover-image\"/>\n"
        ));
    }
    for d in &docs {
        opf.push_str(&format!(
            "<item id=\"{}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>\n",
            d.id, d.href
        ));
    }
    opf.push_str("</manifest>\n<spine toc=\"ncx\">\n");
    for d in &docs {
        opf.push_str(&format!("<itemref idref=\"{}\"/>\n", d.id));
    }
    opf.push_str("</spine>\n<guide>\n");
    if cover.is_some() {
        opf.push_str("<reference type=\"cover\" title=\"封面\" href=\"text/cover.xhtml\"/>\n");
    }
    opf.push_str(&format!(
        "<reference type=\"title-page\" title=\"{}\" href=\"text/titlepage.xhtml\"/>\n",
        x(&novel.title)
    ));
    if let Some(f) = &first {
        opf.push_str(&format!(
            "<reference type=\"text\" title=\"正文\" href=\"text/{f}.xhtml\"/>\n"
        ));
    }
    opf.push_str("</guide>\n</package>\n");

    let mut nav_body =
        String::from("<nav epub:type=\"toc\" id=\"toc\"><h1 class=\"toc-title\">目录</h1><ol>\n");
    for d in docs.iter().filter(|d| d.id != "cover") {
        nav_body.push_str(&format!(
            "<li><a href=\"{}\">{}</a></li>\n",
            d.href,
            x(&d.title)
        ));
    }
    nav_body.push_str("</ol></nav>\n<nav epub:type=\"landmarks\" hidden=\"hidden\"><ol>\n");
    if cover.is_some() {
        nav_body.push_str("<li><a epub:type=\"cover\" href=\"text/cover.xhtml\">封面</a></li>\n");
    }
    nav_body
        .push_str("<li><a epub:type=\"titlepage\" href=\"text/titlepage.xhtml\">书名页</a></li>\n");
    if let Some(f) = &first {
        nav_body.push_str(&format!(
            "<li><a epub:type=\"bodymatter\" href=\"text/{f}.xhtml\">正文</a></li>\n"
        ));
    }
    nav_body.push_str("</ol></nav>\n");
    let nav = xhtml(&novel.title, "toc", &nav_body, "styles/book.css");

    let mut ncx = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    ncx.push_str("<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\" xml:lang=\"zh-CN\">\n");
    ncx.push_str(&format!(
        "<head><meta name=\"dtb:uid\" content=\"{uid}\"/><meta name=\"dtb:depth\" content=\"1\"/></head>\n"
    ));
    ncx.push_str(&format!(
        "<docTitle><text>{}</text></docTitle>\n",
        x(&novel.title)
    ));
    if !novel.author.trim().is_empty() {
        ncx.push_str(&format!(
            "<docAuthor><text>{}</text></docAuthor>\n",
            x(&novel.author)
        ));
    }
    ncx.push_str("<navMap>\n");
    for (i, d) in docs.iter().filter(|d| d.id != "cover").enumerate() {
        ncx.push_str(&format!(
            "<navPoint id=\"np{n}\" playOrder=\"{n}\"><navLabel><text>{}</text></navLabel><content src=\"{}\"/></navPoint>\n",
            x(&d.title),
            d.href,
            n = i + 1
        ));
    }
    ncx.push_str("</navMap>\n</ncx>\n");

    let e = |e: zip::result::ZipError| format!("Can't write the book: {e}");
    let io = |e: std::io::Error| format!("Can't write the book: {e}");
    let mut z = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let time = DateTime::from_date_and_time(2020, 1, 1, 0, 0, 0).unwrap_or_default();
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(time);
    let deflated = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(time);
    z.start_file("mimetype", stored).map_err(e)?;
    z.write_all(b"application/epub+zip").map_err(io)?;
    let mut put = |name: &str, body: &[u8], opts: SimpleFileOptions| -> Result<(), String> {
        z.start_file(name, opts).map_err(e)?;
        z.write_all(body).map_err(io)
    };
    put(
        "META-INF/container.xml",
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n",
        deflated,
    )?;
    put("OEBPS/content.opf", opf.as_bytes(), deflated)?;
    put("OEBPS/nav.xhtml", nav.as_bytes(), deflated)?;
    put("OEBPS/toc.ncx", ncx.as_bytes(), deflated)?;
    put("OEBPS/styles/book.css", CSS.as_bytes(), deflated)?;
    if let Some((bytes, (ext, _))) = cover {
        put(&format!("OEBPS/images/cover.{ext}"), bytes, stored)?;
    }
    for d in &docs {
        put(&format!("OEBPS/{}", d.href), d.body.as_bytes(), deflated)?;
    }
    let bytes = z.finish().map_err(e)?.into_inner();
    Ok(Built {
        bytes,
        spine: docs.into_iter().map(|d| d.id).collect(),
    })
}

fn has_content(s: &str) -> bool {
    let t = s.trim();
    t.chars().count() >= 2
        && t.chars().any(|c| c as u32 > 0x7F || c.is_alphanumeric())
        && !t.chars().all(|c| matches!(c, 'x' | 'X' | '.' | '无'))
}

fn cover_page(novel: &Novel, src: &str) -> String {
    xhtml(
        "封面",
        "cover",
        &format!(
            "<div class=\"cover\"><img src=\"{src}\" alt=\"{}\"/></div>\n",
            x(&novel.title)
        ),
        "../styles/book.css",
    )
}

fn title_page(novel: &Novel) -> String {
    let mut b = String::from("<section epub:type=\"titlepage\" class=\"titlepage\">\n");
    b.push_str(&format!(
        "<h1 class=\"book-title\">{}</h1>\n",
        x(&novel.title)
    ));
    if !novel.author.trim().is_empty() {
        b.push_str(&format!(
            "<p class=\"book-author\">{}<span class=\"by\">　著</span></p>\n",
            x(&novel.author)
        ));
    }
    b.push_str("<hr class=\"ornament\"/>\n");
    if has_content(&novel.tagline) {
        b.push_str(&format!(
            "<p class=\"book-tagline\">{}</p>\n",
            x(&novel.tagline)
        ));
    }
    if !novel.tags.is_empty() {
        let tags: Vec<String> = novel.tags.iter().map(|t| x(t)).collect();
        b.push_str(&format!("<p class=\"book-tags\">{}</p>\n", tags.join("　")));
    }
    let status = if novel.status.trim().is_empty() {
        String::new()
    } else {
        format!("　·　{}", x(&novel.status))
    };
    b.push_str(&format!(
        "<p class=\"book-source\">晋江文学城{status}</p>\n"
    ));
    b.push_str("</section>\n");
    xhtml(&novel.title, "titlepage", &b, "../styles/book.css")
}

fn intro_page(novel: &Novel) -> String {
    let mut b = String::from("<section epub:type=\"preface\" class=\"intro\">\n");
    b.push_str("<h2 class=\"intro-title\">文案</h2>\n<hr class=\"rule\"/>\n");
    for line in &novel.intro {
        if line
            .chars()
            .all(|c| matches!(c, '—' | '-' | '─' | '*' | '＊' | ' '))
        {
            b.push_str("<p class=\"break\">※</p>\n");
        } else {
            b.push_str(&format!("<p>{}</p>\n", x(line)));
        }
    }
    b.push_str("</section>\n");
    xhtml("文案", "intro", &b, "../styles/book.css")
}

fn chapter_page(h: &Heading, paragraphs: &[String], note: &[String]) -> String {
    let mut b = String::from(
        "<section epub:type=\"chapter\" class=\"chapter\">\n<header class=\"chapter-head\">\n",
    );
    if let Some(l) = &h.label {
        b.push_str(&format!("<p class=\"chapter-label\">{}</p>\n", x(l)));
    }
    b.push_str(&format!(
        "<h2 class=\"chapter-title\">{}</h2>\n",
        x(&h.title)
    ));
    if let Some(s) = &h.subtitle {
        b.push_str(&format!("<p class=\"chapter-summary\">{}</p>\n", x(s)));
    }
    b.push_str("<hr class=\"rule\"/>\n</header>\n");
    let spaced = blank_lines_are_spacing(paragraphs, MIN_SPACED_BREAKS);
    let mut gap = Gap::default();
    for line in paragraphs {
        if line.is_empty() {
            gap.blank();
            continue;
        }
        match banner(line) {
            None => {
                b.push_str(&gap.paragraph(!spaced, &tidy_line(line)));
            }
            Some(t) => {
                gap.ornament();
                b.push_str(&if t.is_empty() {
                    "<p class=\"break\">※</p>\n".to_owned()
                } else {
                    format!("<p class=\"banner\">{}</p>\n", x(&t))
                });
            }
        }
    }
    b.push_str(&note_block(note, spaced));
    b.push_str("</section>\n");
    xhtml(&h.toc_label(), "chapter", &b, "../styles/book.css")
}

/// How a chapter's text moved when it was fetched again: from each position
/// on, up to the next, the text is so many characters further on.
pub type TextMoves = Vec<(u32, i32)>;

/// The [`TextMoves`] between two versions of a chapter, each its lines and the
/// author's note shown with it. None if they have too little in common.
pub fn text_moves(
    info: &ChapterInfo,
    old: (&[String], &[String]),
    new: (&[String], &[String]),
) -> TextMoves {
    let mut out = TextMoves::new();
    let (mut start, mut by) = (0, 0);
    // The note on its own: it may be all new or gone.
    for (old, new) in [
        (text_chars(info, old.0), text_chars(info, new.0)),
        (note_chars(old.1), note_chars(new.1)),
    ] {
        let before = by;
        let mut moved = |from: u32, by: i32| match out.last_mut() {
            Some(last) if last.0 == from => last.1 = by,
            _ => out.push((from, by)),
        };
        for (at, change) in edits(&old, &new) {
            by += change;
            // What was taken out moves only the text behind it.
            moved(start + at as u32 + u32::from(change < 0), by);
        }
        start += old.len() as u32;
        let end = before + new.len() as i32 - old.len() as i32;
        if by != end {
            by = end;
            moved(start, by);
        }
    }
    out
}

/// Where a position in the old text is in the new one.
pub fn moved(moves: &[(u32, i32)], at: u32) -> u32 {
    let next = moves.partition_point(|m| m.0 <= at);
    let by = next.checked_sub(1).map_or(0, |i| moves[i].1);
    at.saturating_add_signed(by)
}

/// [`moved`] for the end of a passage: text put in right behind it stays out.
pub fn moved_end(moves: &[(u32, i32)], start: u32, end: u32) -> u32 {
    if end > start {
        moved(moves, end - 1) + 1
    } else {
        moved(moves, end)
    }
}

/// The headings and text of a [`chapter_page`] as the readers count them.
fn text_chars(info: &ChapterInfo, lines: &[String]) -> Vec<char> {
    let h = Heading::of(info);
    let mut blocks: Vec<String> = h.label.into_iter().collect();
    blocks.push(h.title);
    blocks.extend(h.subtitle);
    blocks.extend(
        lines
            .iter()
            .filter(|l| !l.is_empty())
            .map(|line| match banner(line) {
                None => tidy_line(line),
                Some(t) if t.is_empty() => "※".to_owned(),
                Some(t) => t,
            }),
    );
    counted(&blocks)
}

/// The author's note of a [`chapter_page`], which stands after its text.
fn note_chars(note: &[String]) -> Vec<char> {
    let lines = note.iter().filter(|l| !l.is_empty());
    let mut blocks: Vec<String> = lines.cloned().collect();
    if !blocks.is_empty() {
        blocks.insert(0, "作者有话说".to_owned());
    }
    counted(&blocks)
}

/// The readers put a `'\0'` after each block.
fn counted(blocks: &[String]) -> Vec<char> {
    blocks
        .iter()
        .flat_map(|b| b.chars().chain(['\0']))
        .collect()
}

/// The characters to put in (1) before a position of `a` or to take out (-1)
/// at it to get `b`, in order: the shortest such list (Myers, "An O(ND)
/// Difference Algorithm", 1986). Empty beyond [`MAX_EDITS`].
fn edits(a: &[char], b: &[char]) -> Vec<(usize, i32)> {
    const MAX_EDITS: i32 = 2000;
    let (n, m) = (a.len() as i32, b.len() as i32);
    let max = MAX_EDITS.min(n + m);
    let mid = max + 1;
    let mut far = vec![0i32; 2 * mid as usize + 1];
    // `far` around its middle before each round, to walk back through.
    let mut rounds: Vec<Vec<i32>> = Vec::new();
    let down =
        |far: &dyn Fn(i32) -> i32, k: i32, d: i32| k == -d || (k != d && far(k - 1) < far(k + 1));
    for d in 0..=max {
        rounds.push(far[(mid - d - 1) as usize..=(mid + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let at = |k: i32| far[(mid + k) as usize];
            let mut x = if down(&at, k, d) {
                at(k + 1)
            } else {
                at(k - 1) + 1
            };
            while x < n && x - k < m && x >= 0 && x >= k && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            far[(mid + k) as usize] = x;
            if x < n || x - k < m {
                continue;
            }
            let mut out = Vec::with_capacity(d as usize);
            let mut k = k;
            for d in (1..=d).rev() {
                let round = &rounds[d as usize];
                let at = |k: i32| round[(k + d + 1) as usize];
                if down(&at, k, d) {
                    k += 1;
                    out.push((at(k) as usize, 1));
                } else {
                    k -= 1;
                    out.push((at(k) as usize, -1));
                }
            }
            out.reverse();
            return out;
        }
    }
    Vec::new()
}

/// The breaks a text needs before blank lines at nearly all of them can be
/// told from a few that happen to be everywhere.
const MIN_SPACED_BREAKS: usize = 10;

/// Whether the blank lines only space the paragraphs out: they stand at 90%
/// or more of its breaks. In chapters of 13 novels they stood either at all
/// breaks (4 novels) or at 29 to 72% of them, between groups of paragraphs.
fn blank_lines_are_spacing(lines: &[String], min_breaks: usize) -> bool {
    let blank = lines.iter().filter(|l| l.is_empty()).count();
    let breaks = (lines.len() - blank).saturating_sub(1);
    breaks >= min_breaks && blank * 10 >= breaks * 9
}

/// Where the author's blank lines go: the paragraph after one is in a block
/// with a margin in [`CSS`]. The readers put their paragraph spacing in place
/// of a paragraph's own margin, so it has to be a block around it. An empty
/// paragraph would add text to the chapter and move the places saved in it.
/// Next to a ※ or a banner, which part the text already, a blank line adds
/// nothing.
#[derive(Default)]
struct Gap {
    after_text: bool,
    blank: bool,
}

impl Gap {
    fn blank(&mut self) {
        self.blank = true;
    }

    fn ornament(&mut self) {
        *self = Gap::default();
    }

    /// The next paragraph's HTML.
    fn paragraph(&mut self, keep: bool, text: &str) -> String {
        let gap = keep && self.blank && self.after_text;
        *self = Gap {
            after_text: true,
            blank: false,
        };
        let p = format!("<p>{}</p>", x(text));
        if gap {
            format!("<div class=\"gap\">{p}</div>\n")
        } else {
            format!("{p}\n")
        }
    }
}

/// `spaced`: the blank lines of the chapter's text only space it out.
fn note_block(note: &[String], spaced: bool) -> String {
    let lines: Vec<String> = note
        .iter()
        .map(|l| tidy_line(l).trim().to_owned())
        .collect();
    if lines.iter().all(String::is_empty) {
        return String::new();
    }
    // Notes are short: one spaced out like its chapter is only spaced too.
    let spaced = blank_lines_are_spacing(&lines, if spaced { 1 } else { MIN_SPACED_BREAKS });
    let mut b = format!(
        "<aside class=\"author-note\" {}=\"true\">\n<p class=\"author-note-label\">作者有话说</p>\n",
        hanstat_reading_core::tree::UNCOUNTED_ATTR
    );
    let mut gap = Gap::default();
    for line in &lines {
        if line.is_empty() {
            gap.blank();
        } else if banner(line).is_some_and(|t| t.is_empty()) {
            gap.ornament();
            b.push_str("<p class=\"break\">※</p>\n");
        } else {
            b.push_str(&gap.paragraph(!spaced, line));
        }
    }
    b.push_str("</aside>\n");
    b
}

fn xhtml(title: &str, body_class: &str, body: &str, css: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"zh-CN\" lang=\"zh-CN\">\n\
<head>\n<meta charset=\"UTF-8\"/>\n<title>{}</title>\n\
<link rel=\"stylesheet\" type=\"text/css\" href=\"{css}\"/>\n\
</head>\n<body class=\"{body_class}\">\n{body}</body>\n</html>\n",
        x(title)
    )
}

fn image_type(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.len() > 3 && b[0] == 0xFF && b[1] == 0xD8 {
        Some(("jpg", "image/jpeg"))
    } else if b.len() > 8 && b[0] == 0x89 && b[1] == b'P' {
        Some(("png", "image/png"))
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else if b.len() > 6 && &b[..3] == b"GIF" {
        Some(("gif", "image/gif"))
    } else {
        None
    }
}

fn x(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

const CSS: &str = r#"@charset "UTF-8";
@namespace epub "http://www.idpf.org/2007/ops";

body { margin: 0; padding: 0; text-align: justify; word-break: normal; }
p { margin: 0; text-indent: 2em; }

/* Cover */
body.cover { margin: 0; padding: 0; text-align: center; }
div.cover { margin: 0; padding: 0; text-align: center; height: 100%; }
div.cover img { max-width: 100%; max-height: 100%; height: auto; }

/* Title page */
section.titlepage { text-align: center; margin-top: 28%; }
h1.book-title { margin: 0; font-size: 2em; font-weight: bold; letter-spacing: 0.12em; line-height: 1.35; text-indent: 0; }
p.book-author { margin: 1.1em 0 0; font-size: 1.05em; letter-spacing: 0.15em; text-indent: 0; }
p.book-author span.by { font-size: 0.85em; opacity: 0.6; }
hr.ornament { width: 3em; margin: 2.2em auto 2em; border: 0; border-top: 1px solid currentColor; opacity: 0.35; height: 0; }
p.book-tagline { margin: 0 1.5em; font-size: 0.95em; line-height: 1.7; text-indent: 0; text-align: center; }
p.book-tags { margin: 1.4em 1em 0; font-size: 0.8em; letter-spacing: 0.05em; opacity: 0.65; text-indent: 0; text-align: center; }
p.book-source { margin: 3.5em 0 0; font-size: 0.75em; letter-spacing: 0.2em; opacity: 0.5; text-indent: 0; text-align: center; }

/* 文案 */
section.intro { margin-top: 3em; }
h2.intro-title { margin: 0; font-size: 1.25em; font-weight: bold; letter-spacing: 0.5em; text-indent: 0.5em; text-align: center; }
section.intro p { margin: 0 0 0.6em; }
section.intro p.break { margin: 1em 0; text-indent: 0; text-align: center; font-size: 0.8em; opacity: 0.45; }

/* Chapters */
section.chapter { margin: 0; }
header.chapter-head { margin: 2.6em 0 2.4em; text-align: center; page-break-inside: avoid; break-inside: avoid; }
p.chapter-label { margin: 0 0 0.9em; font-size: 0.8em; letter-spacing: 0.4em; text-indent: 0.4em; opacity: 0.55; text-align: center; }
h2.chapter-title { margin: 0 1em; font-size: 1.4em; font-weight: bold; line-height: 1.45; letter-spacing: 0.04em; text-indent: 0; text-align: center; }
p.chapter-summary { margin: 0.9em 2em 0; font-size: 0.85em; line-height: 1.6; opacity: 0.6; text-indent: 0; text-align: center; }
p.banner { margin: 1.2em 0; font-size: 0.9em; letter-spacing: 0.05em; opacity: 0.7; text-indent: 0; text-align: center; }
section.chapter p.break { margin: 1em 0; text-indent: 0; text-align: center; font-size: 0.8em; opacity: 0.45; }
/* After a blank line the author left: a line and the space between paragraphs */
div.gap { margin: 2.4em 0 0; }
hr.rule { width: 2.4em; margin: 1.5em auto 0; border: 0; border-top: 1px solid currentColor; opacity: 0.3; height: 0; }

/* 作者有话说: the author's note after the text, never counted */
aside.author-note { margin: 3em 0 0.5em; padding: 0.15em 0 0.15em 1.1em; border-left: 2px solid; font-family: "Kaiti SC", STKaiti, KaiTi, "楷体", serif; font-size: 0.92em; line-height: 1.75; opacity: 0.78; text-align: left; }
aside.author-note p { margin: 0 0 0.55em; text-indent: 0; }
aside.author-note p.author-note-label { margin: 0 0 0.9em; font-size: 0.78em; letter-spacing: 0.35em; opacity: 0.75; }
aside.author-note p.break { margin: 0.6em 0; text-align: center; font-size: 0.8em; opacity: 0.6; }

/* Contents */
h1.toc-title { font-size: 1.3em; letter-spacing: 0.5em; text-align: center; margin: 2em 0 1.5em; }
nav#toc ol { list-style-type: none; margin: 0; padding: 0; }
nav#toc li { margin: 0.45em 0; }
nav#toc a { text-decoration: none; color: inherit; }
"#;

const DECOR: &str = "—─━－=＝~～*＊·•-";

pub fn banner(line: &str) -> Option<String> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([—─━－=＝~～*＊·•\-]{2,})\s*(.*?)\s*([—─━－=＝~～*＊·•\-]{2,})?$").unwrap()
    });
    static BRACKETED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[【〖［\[「『《].*[】〗］\]」』》]$").unwrap());
    let t = line.trim_matches([' ', '\t', '\u{a0}', '\u{3000}']);
    let decor = |c: char| DECOR.contains(c);
    if t.chars().filter(|c| decor(*c)).count() >= 3
        && t.chars().all(|c| decor(c) || c == ' ' || c == '\u{3000}')
    {
        return Some(String::new());
    }
    let m = LINE.captures(t)?;
    let inner = m.get(2).map_or("", |g| g.as_str());
    let len = inner.chars().count();
    if inner.is_empty() || len > 24 {
        return None;
    }
    let left = m.get(1).map_or(0, |g| g.as_str().chars().count());
    let right = m.get(3).map_or(0, |g| g.as_str().chars().count());
    let framed = right > 0 && left.max(right) >= 3;
    if !framed && !BRACKETED.is_match(inner) {
        return None;
    }
    Some(if len <= 12 {
        format!("——　{inner}　——")
    } else {
        inner.to_owned()
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub label: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
}

impl Heading {
    pub fn toc_label(&self) -> String {
        match &self.label {
            Some(l) if *l != self.title => format!("{l}　{}", self.title),
            Some(l) => l.clone(),
            None => self.title.clone(),
        }
    }

    pub fn of(info: &ChapterInfo) -> Heading {
        static NUMBERED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^第\s*([0-9０-９零〇一二两三四五六七八九十百千]+)\s*([章回节卷])\s*[:：.、]?\s*(.*)$")
                .unwrap()
        });
        let name = info.name.trim();
        let summary = Some(info.summary.trim()).filter(|s| !s.is_empty());
        let other = |s: Option<&str>, t: &str| s.filter(|s| *s != t).map(str::to_owned);
        if let Some(m) = NUMBERED.captures(name) {
            let digits = &m[1];
            let ascii: String = digits
                .chars()
                .map(|c| match c {
                    '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
                    c => c,
                })
                .collect();
            let n = ascii.parse::<u32>().ok().map(chinese_numeral);
            let label = format!("第{}{}", n.as_deref().unwrap_or(digits), &m[2]);
            let rest = m[3].trim();
            return if !rest.is_empty() {
                Heading {
                    label: Some(label),
                    title: rest.to_owned(),
                    subtitle: other(summary, rest),
                }
            } else if let Some(s) = summary {
                Heading {
                    label: Some(label),
                    title: s.to_owned(),
                    subtitle: None,
                }
            } else {
                Heading {
                    label: None,
                    title: label,
                    subtitle: None,
                }
            };
        }
        if name.is_empty() {
            return Heading {
                label: None,
                title: summary
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("第{}章", chinese_numeral(info.ordinal))),
                subtitle: None,
            };
        }
        if is_extra(name) {
            return Heading {
                label: None,
                title: name.to_owned(),
                subtitle: other(summary, name),
            };
        }
        Heading {
            label: Some(format!("第{}章", chinese_numeral(info.ordinal))),
            title: name.to_owned(),
            subtitle: other(summary, name),
        }
    }
}

pub fn is_extra(name: &str) -> bool {
    static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(番外|楔子|序章|序言|序|引子|前言|尾声|后记|终章|完结感言|完结|特别篇|作者的话)",
        )
        .unwrap()
    });
    EXTRA.is_match(name.trim())
}

pub fn chinese_numeral(n: u32) -> String {
    if n == 0 {
        return "零".into();
    }
    if n >= 100_000 {
        return n.to_string();
    }
    let digits: Vec<char> = "零一二三四五六七八九".chars().collect();
    let units = ["", "十", "百", "千", "万"];
    let s = n.to_string();
    let mut out = String::new();
    let mut zero = false;
    for (i, ch) in s.chars().enumerate() {
        let d = ch.to_digit(10).unwrap() as usize;
        let unit = units[s.len() - 1 - i];
        if d == 0 {
            zero = true;
            continue;
        }
        if zero && !out.is_empty() {
            out.push('零');
        }
        zero = false;
        if !(d == 1 && unit == "十" && i == 0) {
            out.push(digits[d]);
        }
        out.push_str(unit);
    }
    out
}

pub fn file_name(title: &str, id: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        format!("jjwxc-{id}.epub")
    } else {
        format!("{clean}.epub")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_map_and_core_parsers() {
        assert_eq!(EXACT_GLYF_MAP.len(), 200);
        assert_eq!(EXACT_GLYF_MAP.get("02449098fe90197c"), Some(&'心'));
        assert_eq!(
            parse_novel_id("https://m.jjwxc.net/book2/5555568/1").as_deref(),
            Some("5555568")
        );
        assert_eq!(tidy_line("他说, 做/爱"), "他说，做爱");
        assert_eq!(uncensor("他/她来了"), "他/她来了");
        assert_eq!(name_uuid(b""), "d41d8cd9-8f00-3204-a980-0998ecf8427e");
        assert_eq!(format_utc_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_iso(1_765_000_000), "2025-12-06T05:46:40Z");
        assert_eq!(chinese_numeral(105), "一百零五");
        assert_eq!(gb2312_level1().len(), 3755);
    }

    fn clean(story: &str, note: &str) -> Text {
        clean_chapter_html(story, note, &HashMap::new()).unwrap()
    }

    #[test]
    fn blank_lines_of_the_author_stay() {
        // As m.jjwxc.net sends it: a line break in the source, then `<br>`s.
        let t = clean(
            "\n      　　第一行。<br>　　第二行。<br><br>　　“第三行。”<br>　　<br><br>&nbsp;<br>第四行。<br><br>",
            "谢谢<br><br>再见<br>",
        );
        assert_eq!(
            t.lines,
            ["第一行。", "第二行。", "", "“第三行。”", "", "第四行。"]
        );
        assert_eq!(t.note, ["谢谢", "", "再见"]);
        // The end of a block and line breaks in the source are no blank lines.
        let t = clean(
            "<div>\n<p>一<br></p>\n<p>二</p>\n</div><p><br/></p><p>三</p><p>　</p><p>四</p>",
            "",
        );
        assert_eq!(t.lines, ["一", "二", "", "三", "", "四"]);
        assert_eq!(html_lines("一<br><br>二\n三"), ["一", "二", "三"]);
        assert!(clean_chapter_html("<br><br>　", "", &HashMap::new()).is_err());
    }

    #[test]
    fn watermarks_and_inline_notes_leave_no_blank_lines() {
        let t = clean(
            "<br>一<br><br>本文内容尽在晋江文学城<br><br>二<br><br>三<br><br>晋江文学城",
            "",
        );
        assert_eq!(t.lines, ["一", "二", "", "三"]);
        let t = clean(
            "一<br><br>作者有话要说：<br><br>谢谢<br><br>再见<br><br>",
            "新的",
        );
        assert_eq!(t.lines, ["一"]);
        assert_eq!(t.note, ["谢谢", "", "再见", "新的"]);
    }

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| (*l).to_owned()).collect()
    }

    fn chapter_info() -> ChapterInfo {
        ChapterInfo {
            number: 1,
            name: "初遇".into(),
            summary: String::new(),
            words: 0,
            vip: false,
            available: true,
            ordinal: 1,
        }
    }

    fn built(paragraphs: &[String], note: &[String]) -> Built {
        let info = chapter_info();
        let novel = Novel {
            id: "1".into(),
            title: "书".into(),
            author: "作者".into(),
            cover_url: None,
            tagline: String::new(),
            intro: Vec::new(),
            tags: Vec::new(),
            status: String::new(),
            chapters: vec![info.clone()],
        };
        let mut chapters = [Chapter {
            info: &info,
            paragraphs,
            note,
        }];
        write_epub(&novel, None, &mut chapters, 0).unwrap()
    }

    /// The paragraphs of the chapter as both readers get them: the text and
    /// the room before it, with the chapter's whole text and its length.
    fn read(name: &str, book: &Built) -> (Vec<(String, f32)>, Vec<char>, u32) {
        use hanstat_reading_core::{
            chapter::ChapterDetails, epub::Epub, position::ChapterOffsets, tree,
        };
        let dir = std::env::temp_dir().join(format!("hanstat-jjwxc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.epub"));
        std::fs::write(&path, &book.bytes).unwrap();
        let epub = Epub::open(&path, Default::default(), Default::default()).unwrap();
        std::fs::remove_file(&path).unwrap();
        let _ = std::fs::remove_dir(&dir);
        let doc = epub
            .spine
            .iter()
            .find(|p| p.ends_with("ch0001.xhtml"))
            .unwrap();
        let chapter = tree::build(&epub, doc, &mut Default::default());
        let offsets = ChapterOffsets::new(&chapter.chars);
        let details = ChapterDetails::build(&chapter, &offsets, &epub.spine);
        let paragraphs = details
            .paragraphs
            .iter()
            .map(|p| {
                let from = offsets.to_source(p.start).unwrap() as usize;
                let text = chapter.chars[from..]
                    .iter()
                    .take_while(|c| **c != '\0')
                    .collect();
                (text, p.space_before)
            })
            .collect();
        let units = chapter.unit_count();
        (paragraphs, chapter.chars, units)
    }

    /// Which pieces of a VIP chapter JJWXC leaves out of its page changes.
    #[test]
    fn positions_follow_text_put_back() {
        let old = owned(&["谷”", "", "花城又抬头，", "他说他是雨师下属。", "随你。"]);
        let new = owned(&[
            "谷子道：“怎么办啊！”",
            "",
            "花城又抬头，对谢怜笑了。",
            "他说是下属。",
            "随你。",
        ]);
        let note = owned(&["谢谢"]);
        let info = chapter_info();
        let moves = text_moves(&info, (&old, &[]), (&new, &note));
        let texts = [(&old, &[][..]), (&new, &note[..])].map(|(lines, note)| {
            let chars = read("moves", &built(lines, note)).1;
            let mut ours = text_chars(&info, lines);
            ours.extend(note_chars(note));
            assert!(ours.starts_with(&chars));
            chars
        });
        let find = |i: usize, s: &str| {
            let s: Vec<char> = s.chars().collect();
            texts[i].windows(s.len()).position(|w| w == s).unwrap() as u32
        };
        for s in ["初遇", "谷", "”", "花城又抬头，", "他说", "随你。"] {
            let (was, is, len) = (find(0, s), find(1, s), s.chars().count() as u32);
            assert_eq!(moved(&moves, was), is, "{s}");
            assert_eq!(moved_end(&moves, was, was + len), is + len, "{s}");
        }
        assert!(text_moves(&info, (&new, &note), (&new, &note)).is_empty());
        // A long note that is new or gone leaves the text's moves alone.
        let long = owned(&["后记".repeat(1500).as_str()]);
        let added = text_moves(&info, (&old, &[]), (&new, &long));
        let gone = text_moves(&info, (&old, &long), (&new, &[]));
        for at in 0..text_chars(&info, &old).len() as u32 {
            let to = moved(&moves, at);
            assert_eq!((moved(&added, at), moved(&gone, at)), (to, to), "{at}");
        }
        assert_eq!(moved(&[], 7), 7);
    }

    #[test]
    fn blank_lines_are_room_and_no_text() {
        let text = owned(&[
            "一。",
            "二。",
            "",
            "三。",
            "",
            "——————",
            "",
            "四。",
            "",
            "五。",
        ]);
        let note = owned(&["谢谢。", "", "再见。"]);
        let without =
            |l: &[String]| -> Vec<String> { l.iter().filter(|l| !l.is_empty()).cloned().collect() };
        let (gaps, chars, units) = read("gaps", &built(&text, &note));
        let (plain, plain_chars, plain_units) =
            read("plain", &built(&without(&text), &without(&note)));
        // Places, highlights and counts are offsets in this text.
        assert_eq!((chars, units), (plain_chars, plain_units));
        // So is what the Library analyses.
        let analysed = |b: Built| -> Vec<Vec<String>> {
            let book = hanstat_reading_core::extract::epub::load(b.bytes).unwrap();
            book.sections.into_iter().map(|s| s.paragraphs).collect()
        };
        assert_eq!(
            analysed(built(&text, &note)),
            analysed(built(&without(&text), &without(&note)))
        );
        let room = |of: &[(String, f32)], t: &str| of.iter().find(|p| p.0 == t).unwrap().1;
        for t in ["三。", "五。"] {
            assert!((room(&gaps, t) - 2.4).abs() < 0.01, "{t} {gaps:?}");
        }
        assert!(
            (room(&gaps, "再见。") - 2.4 * 0.92).abs() < 0.01,
            "{gaps:?}"
        );
        for t in ["一。", "二。", "※", "四。", "谢谢。"] {
            assert_eq!(room(&gaps, t), room(&plain, t), "{t}");
        }
    }

    #[test]
    fn blank_lines_everywhere_are_only_spacing() {
        let page = |lines: &[String], note: &[String]| {
            let b = built(lines, note);
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(b.bytes)).unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(
                &mut zip.by_name("OEBPS/text/ch0001.xhtml").unwrap(),
                &mut s,
            )
            .unwrap();
            s.matches("class=\"gap\"").count()
        };
        let spaced: Vec<String> = (0..12)
            .flat_map(|i| [format!("第{i}段。"), String::new()])
            .collect();
        assert_eq!(page(&spaced[..23], &owned(&["一", "", "二"])), 0);
        // Few paragraphs tell nothing, and seven groups of ten are groups.
        assert_eq!(page(&spaced[..5], &[]), 2);
        let mut grouped = spaced[..23].to_vec();
        for i in [15, 9, 3] {
            grouped.remove(i);
        }
        assert_eq!(page(&grouped, &owned(&["一", "", "二"])), 9);
    }
}

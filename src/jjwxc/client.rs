//! Talking to JJWXC over plain HTTP: the book page (metadata and the chapter
//! list), free chapters, covers, and whether the saved sign-in still holds.
//! VIP chapters need JJWXC's own scripts: see [`super::web`].
//! Port of the Android app's `JjwxcClient.kt`.

use super::font::Decoder;
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// Desktop Chrome, for the www book page (which serves the full chapter list
/// with 内容提要 to desktops).
const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
const COVER_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct ChapterInfo {
    pub number: u32,
    /// JJWXC's chapter name, e.g. "第 1 章" or "初遇".
    pub name: String,
    /// 内容提要: JJWXC's one-line summary of the chapter.
    pub summary: String,
    pub words: u32,
    pub vip: bool,
    /// False for chapters JJWXC has locked (锁) or withdrawn.
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq)]
pub enum Fetch {
    Ok(Vec<String>),
    /// Not bought, or JJWXC wants a sign-in first.
    Locked {
        sign_in: bool,
    },
    RateLimited,
    Failed(String),
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid regex")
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

/// The cookies sent with requests: the saved sign-in topped up with what the
/// WebView holds (name → value; JJWXC's are all on .jjwxc.net).
#[derive(Clone, Default)]
pub struct Jar(Arc<Mutex<BTreeMap<String, String>>>);

impl Jar {
    pub fn set_all(&self, cookies: BTreeMap<String, String>) {
        *self.0.lock().unwrap() = cookies;
    }

    pub fn header(&self) -> String {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

pub struct Client {
    http: ureq::Agent,
    /// The WebView's own user agent, so requests look like its pages.
    pub user_agent: String,
    pub jar: Jar,
    decoder: Decoder,
}

impl Client {
    pub fn new(user_agent: String, jar: Jar, cache_dir: std::path::PathBuf) -> Client {
        let http = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(40)))
            .build()
            .new_agent();
        Client {
            decoder: Decoder::new(http.clone(), cache_dir),
            http,
            user_agent,
            jar,
        }
    }

    /// The book page on www.jjwxc.net: metadata and the full chapter list with 内容提要.
    pub fn fetch_novel(&self, id: &str) -> Result<Novel, String> {
        let html = self.fetch_text(
            &format!("https://www.jjwxc.net/onebook.php?novelid={id}"),
            DESKTOP_UA,
            false,
        )?;
        parse_novel(id, &html)
    }

    pub fn fetch_cover(&self, url: &str) -> Option<Vec<u8>> {
        let mut r = self
            .http
            .get(url)
            .header("User-Agent", DESKTOP_UA)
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

    /// A free chapter is plain HTML on the mobile site.
    pub fn fetch_free_chapter(&self, novel: &str, number: u32) -> Fetch {
        static STORY: LazyLock<Regex> = LazyLock::new(|| {
            re(r#"(?s)<ul[^>]*class="[^"]*content_ul[^"]*"[^>]*>\s*<li[^>]*>(.*?)</li>"#)
        });
        let html = match self.fetch_text(
            &format!("https://m.jjwxc.net/book2/{novel}/{number}"),
            &self.user_agent,
            true,
        ) {
            Ok(h) => h,
            Err(e) => return Fetch::Failed(e),
        };
        if html.contains("访问过于频繁") || html.contains("操作过于频繁") {
            return Fetch::RateLimited;
        }
        let Some(story) = STORY.captures(&html).map(|c| c[1].to_owned()) else {
            if html.contains("需要购买") || html.contains("请先登") || html.contains("/my/login")
            {
                return Fetch::Locked {
                    sign_in: html.contains("请先登"),
                };
            }
            return Fetch::Failed("no chapter text".into());
        };
        self.decode(&story, font_name(&html).as_deref())
    }

    /// The chapter text of a page JJWXC's scripts rendered (VIP chapters).
    pub fn decode(&self, story_html: &str, font: Option<&str>) -> Fetch {
        let raw = html_lines(story_html);
        if raw.is_empty() {
            return Fetch::Failed("empty chapter".into());
        }
        let pua: HashSet<char> = raw
            .iter()
            .flat_map(|l| l.chars())
            .filter(|c| is_pua(*c))
            .collect();
        let map = match font {
            Some(f) if !pua.is_empty() => match self.decoder.decode_font(f, &pua, &self.user_agent)
            {
                Ok(m) => m,
                Err(e) => return Fetch::Failed(format!("font {f}: {e}")),
            },
            _ => Default::default(),
        };
        let lines: Vec<String> = raw
            .iter()
            .map(|l| Decoder::decode_text(l, &map))
            .map(|l| tidy_line(l.trim_matches([' ', '\t', '\u{a0}', '\u{3000}'])))
            .filter(|l| !l.is_empty() && !is_watermark(l))
            .collect();
        let left = lines
            .iter()
            .flat_map(|l| l.chars())
            .filter(|c| is_pua(*c))
            .count();
        if left > 0 {
            eprintln!("JJWXC: chapter kept {left} undecoded glyphs ({font:?})");
        }
        Fetch::Ok(lines)
    }

    /// Signed in when the account page answers instead of redirecting to the
    /// login page. `Err`: JJWXC couldn't be asked.
    pub fn check_signed_in(&self) -> Result<bool, String> {
        let url = "https://m.jjwxc.net/my";
        let mut req = self.http.get(url).header("User-Agent", &self.user_agent);
        let cookies = self.jar.header();
        if !cookies.is_empty() {
            req = req.header("Cookie", &cookies);
        }
        let mut r = req.call().map_err(|e| e.to_string())?;
        let code = r.status().as_u16();
        if (300..400).contains(&code) {
            let to = r
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            return Ok(!to.contains("/login"));
        }
        if !(200..300).contains(&code) {
            return Err(format!("JJWXC answered HTTP {code}"));
        }
        let body = read_limited(&mut r, PAGE_LIMIT)?;
        let (text, _, _) = encoding_rs::GB18030.decode(&body);
        Ok(!text.contains("id=\"loginname\""))
    }

    fn fetch_text(&self, url: &str, agent: &str, cookies: bool) -> Result<String, String> {
        let mut target = url.to_owned();
        for _ in 0..5 {
            let mut req = self
                .http
                .get(&target)
                .header("User-Agent", agent)
                .header("Referer", "https://m.jjwxc.net/");
            let jar = self.jar.header();
            if cookies && !jar.is_empty() {
                req = req.header("Cookie", &jar);
            }
            let mut r = req.call().map_err(|e| e.to_string())?;
            let code = r.status().as_u16();
            if (300..400).contains(&code) {
                // JJWXC redirects to http://; follow over https instead.
                let next = r
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or("JJWXC redirect without a target")?;
                target = absolute(&target, next).replacen("http://", "https://", 1);
                continue;
            }
            if !(200..300).contains(&code) {
                return Err(format!("JJWXC answered HTTP {code}"));
            }
            let utf8 = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.to_ascii_lowercase().contains("utf-8"));
            let bytes = read_limited(&mut r, PAGE_LIMIT)?;
            let enc = if utf8 {
                encoding_rs::UTF_8
            } else {
                encoding_rs::GB18030
            };
            return Ok(enc.decode(&bytes).0.into_owned());
        }
        Err("Too many redirects from JJWXC".into())
    }
}

fn read_limited(r: &mut ureq::http::Response<ureq::Body>, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    r.body_mut()
        .as_reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// A redirect target against the URL it came from.
fn absolute(base: &str, next: &str) -> String {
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

pub fn is_pua(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// The `jjwxcfont_…` a page's obfuscated glyphs come from.
pub fn font_name(html: &str) -> Option<String> {
    static FONT: LazyLock<Regex> = LazyLock::new(|| re(r"jjwxcfont_[a-zA-Z0-9_]+"));
    FONT.find(html).map(|m| m.as_str().to_owned())
}

fn is_watermark(line: &str) -> bool {
    line.contains("尽在晋江文学城") || line == "晋江文学城" || line.starts_with("@无限好文")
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
    let intro = first(&INTRO).map(|t| html_lines(&t)).unwrap_or_default();
    let tags = first(&TAGS)
        .map(|block| {
            TAG.captures_iter(&block)
                .map(|c| plain_text(&c[1]))
                .filter(|t| !t.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let tagline = first(&TAGLINE).map(|t| plain_text(&t)).unwrap_or_default();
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
            name: SPACES.replace_all(&name, " ").trim().to_owned(),
            summary: cells
                .get(2)
                .map(|c| plain_text(c).trim().to_owned())
                .unwrap_or_default(),
            words: WORDS
                .captures(row)
                .and_then(|c| c[1].parse().ok())
                .unwrap_or(0),
            vip,
            available: !locked,
        });
    }
    chapters.sort_by_key(|c| c.number);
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

/// JJWXC's VIP text swaps some full-width commas for ", " (about 14 a
/// chapter, never in free chapters). Between Chinese characters that is
/// always a ，: a comma with at most one space either side, with non-ASCII
/// characters around.
pub fn tidy_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // A run " ?, ?" starting here, preceded by a non-ASCII character.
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

/// Lines of an HTML fragment split at <br>/<p>/<div>, tags dropped,
/// entities decoded.
pub fn html_lines(html: &str) -> Vec<String> {
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<script[^>]*>.*?</script>"));
    static STYLE: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<style[^>]*>.*?</style>"));
    static BREAK: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)<br\s*/?>|</p\s*>|</div\s*>"));
    let cleaned = SCRIPT.replace_all(html, "");
    let cleaned = STYLE.replace_all(&cleaned, "");
    let cleaned = BREAK.replace_all(&cleaned, "\n");
    decode_entities(&strip_tags(&cleaned))
        .split('\n')
        .map(|l| l.trim_matches([' ', '\t', '\r', '\u{a0}', '\u{3000}']))
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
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

fn decode_entities(s: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn novel_ids() {
        assert_eq!(parse_novel_id("5555568").as_deref(), Some("5555568"));
        assert_eq!(parse_novel_id(" 005555568 ").as_deref(), Some("5555568"));
        assert_eq!(
            parse_novel_id("https://www.jjwxc.net/onebook.php?novelid=5555568&chapterid=3")
                .as_deref(),
            Some("5555568")
        );
        assert_eq!(
            parse_novel_id("https://m.jjwxc.net/book2/5555568/1").as_deref(),
            Some("5555568")
        );
        assert_eq!(
            parse_novel_id("m.jjwxc.net/vip/123456/40").as_deref(),
            Some("123456")
        );
        assert_eq!(parse_novel_id("abc"), None);
        assert_eq!(parse_novel_id("000"), None);
    }

    #[test]
    fn ascii_commas_between_chinese() {
        assert_eq!(tidy_line("他说, 走吧"), "他说，走吧");
        assert_eq!(tidy_line("他说,走吧"), "他说，走吧");
        assert_eq!(tidy_line("他说 , 走吧"), "他说，走吧");
        assert_eq!(tidy_line("1, 2"), "1, 2");
        assert_eq!(tidy_line("他说, ok"), "他说, ok");
        assert_eq!(tidy_line("A,中"), "A,中");
    }

    #[test]
    fn lines_and_entities() {
        let lines = html_lines(
            "第一行<br/>　　第二行&amp;&lt;x&gt;<br>&#x4E2D;&#25991;<script>x</script><p>三</p>",
        );
        assert_eq!(
            lines,
            ["第一行", "第二行&<x>", "中文三"],
            "only closing tags break"
        );
        assert_eq!(plain_text("<b>标题</b>&nbsp;"), "标题");
    }

    #[test]
    fn redirects() {
        assert_eq!(
            absolute("https://m.jjwxc.net/my", "/my/login?x=1"),
            "https://m.jjwxc.net/my/login?x=1"
        );
        assert_eq!(
            absolute("https://m.jjwxc.net/a/b", "c"),
            "https://m.jjwxc.net/a/c"
        );
        assert_eq!(absolute("https://a.net/x", "//b.net/y"), "https://b.net/y");
    }

    #[test]
    fn book_page() {
        let html = r##"<span itemprop="articleSection">书名</span>
<span itemprop="author">作者</span>
<img class="noveldefaultimage" src="//i9-static.jjwxc.net/novelimage.php?x=1" />
<div id="novelintro">文案一<br>文案二</div>
<span>内容标签：</span><a href="#">甜文</a> <a href="#">校园</a><div>
<span>一句话简介：一句话</span>
<span itemprop="updataStatus"><font>连载</font></span>
<tr itemprop="chapter"><td>1</td><td><a itemprop="url" href="x">第 1 章</a></td><td>相遇</td><td><span itemprop="wordCount">3000</span></td></tr>
<tr itemprop="chapter"><td>2</td><td><span>[VIP]</span><a itemprop="url" href="y">初遇</a></td><td> 提要 </td><td><span itemprop="wordCount">3200</span></td></tr>
<tr itemprop="chapter"><td>3</td><td>锁</td><td></td></tr>
"##;
        let n = parse_novel("7", html).unwrap();
        assert_eq!(n.title, "书名");
        assert_eq!(n.author, "作者");
        assert_eq!(
            n.cover_url.as_deref(),
            Some("https://i9-static.jjwxc.net/novelimage.php?x=1")
        );
        assert_eq!(n.intro, ["文案一", "文案二"]);
        assert_eq!(n.tags, ["甜文", "校园"]);
        assert_eq!(n.tagline, "一句话");
        assert_eq!(n.status, "连载");
        assert_eq!(n.chapters.len(), 3);
        assert_eq!(n.chapters[0].name, "第 1 章");
        assert_eq!(n.chapters[0].words, 3000);
        assert!(!n.chapters[0].vip && n.chapters[0].available);
        assert!(n.chapters[1].vip);
        assert_eq!(n.chapters[1].summary, "提要");
        assert!(!n.chapters[2].available);
        assert!(parse_novel("8", "<html></html>").is_err());
    }

    /// The public book page and a free chapter of 《放学等我》, signed out.
    #[test]
    #[ignore = "talks to jjwxc.net"]
    fn live_book_page_and_free_chapter() {
        let c = Client::new(DESKTOP_UA.into(), Jar::default(), std::env::temp_dir());
        let n = c.fetch_novel("5555568").unwrap();
        assert!(n.chapters.len() >= 40, "{}", n.chapters.len());
        assert!(n.chapters.iter().any(|c| c.vip));
        assert!(n.cover_url.is_some());
        assert!(c.fetch_cover(n.cover_url.as_deref().unwrap()).is_some());
        match c.fetch_free_chapter("5555568", 1) {
            Fetch::Ok(p) => assert!(p.len() > 20 && p.iter().all(|l| !l.contains("晋江文学城"))),
            other => panic!("{other:?}"),
        }
        assert_eq!(c.check_signed_in(), Ok(false));
    }
}

//! A JJWXC novel as an EPUB 3 book (with an EPUB 2 NCX for older readers),
//! laid out like the Android app's (`JjwxcEpub.kt`): cover, title page
//! (title, author, 一句话简介, tags), 文案, then one file per chapter named by
//! JJWXC's chapter number, so a later edition with more chapters keeps every
//! old file and the reader's place can follow by spine item id.

use super::client::{ChapterInfo, Novel};
use md5::{Digest, Md5};
use regex::Regex;
use std::io::Write;
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub struct Chapter<'a> {
    pub info: &'a ChapterInfo,
    pub paragraphs: &'a [String],
    /// The author's note (作者有话说) to print after the text; empty: none.
    pub note: &'a [String],
}

pub struct Built {
    pub bytes: Vec<u8>,
    /// Spine item ids, in order.
    pub spine: Vec<String>,
}

struct Doc {
    id: String,
    href: String,
    title: String,
    body: String,
}

pub fn chapter_id(number: u32) -> String {
    format!("ch{number:04}")
}

/// Java's `UUID.nameUUIDFromBytes`: MD5, version 3, IETF variant (so the
/// book has the same identifier as the Android app gives it).
fn name_uuid(bytes: &[u8]) -> String {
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

/// `modified`: seconds since the Unix epoch.
pub fn write(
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
    let modified_iso = jiff::Timestamp::from_second(modified)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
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
    // 2020-01-01: fixed, so rebuilds of the same chapters are byte-identical.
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

/// Authors sometimes fill 一句话简介 with a placeholder such as "x".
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
    for line in paragraphs {
        match banner(line) {
            None => b.push_str(&format!("<p>{}</p>\n", x(&super::client::tidy_line(line)))),
            Some(t) if t.is_empty() => b.push_str("<p class=\"break\">※</p>\n"),
            Some(t) => b.push_str(&format!("<p class=\"banner\">{}</p>\n", x(&t))),
        }
    }
    b.push_str(&note_block(note));
    b.push_str("</section>\n");
    xhtml(&h.toc_label(), "chapter", &b, "../styles/book.css")
}

/// The author's note, set apart and marked so the readers show it but never
/// count it (lengths, reading stats, analysis).
fn note_block(note: &[String]) -> String {
    let lines: Vec<String> = note
        .iter()
        .map(|l| super::client::tidy_line(l))
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut b = format!(
        "<aside class=\"author-note\" {}=\"true\">\n<p class=\"author-note-label\">作者有话说</p>\n",
        hanstat_reading_core::tree::UNCOUNTED_ATTR
    );
    for line in &lines {
        if banner(line).is_some_and(|t| t.is_empty()) {
            b.push_str("<p class=\"break\">※</p>\n");
        } else {
            b.push_str(&format!("<p>{}</p>\n", x(line)));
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

/// (extension, media type)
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

/// Authors frame volume and section titles with dash runs, as in
/// "————【第一卷·启】————", or draw a scene break as a line of dashes.
/// Printed as body text the frame wraps mid-run. The title to centre with
/// short dashes either side, "" for a bare scene break, or `None` for an
/// ordinary paragraph.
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
    // A 破折号 is two dashes, so "——走吧" or "——他死了——" is speech: a frame
    // needs a bracketed title or a longer run on both sides.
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

/// How a JJWXC chapter is headed. JJWXC names many chapters only "第 1 章"
/// and puts the real title in 内容提要; then the summary becomes the title. A
/// real name becomes the title with the summary below it. Extras (番外,
/// 楔子, …) carry no 第N章 label.
#[derive(Debug, PartialEq)]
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

/// A chapter outside the numbered run: 楔子, 番外, 后记, ….
pub fn is_extra(name: &str) -> bool {
    static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(番外|楔子|序章|序言|序|引子|前言|尾声|后记|终章|完结感言|完结|特别篇|作者的话)",
        )
        .unwrap()
    });
    EXTRA.is_match(name.trim())
}

/// 1 → 一, 10 → 十, 15 → 十五, 20 → 二十, 105 → 一百零五, 1010 → 一千零一十.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn info(number: u32, name: &str, summary: &str) -> ChapterInfo {
        ChapterInfo {
            number,
            name: name.into(),
            summary: summary.into(),
            words: 0,
            vip: false,
            available: true,
            ordinal: number,
        }
    }

    #[test]
    fn numerals() {
        let cases = [
            (1, "一"),
            (10, "十"),
            (15, "十五"),
            (20, "二十"),
            (105, "一百零五"),
            (1010, "一千零一十"),
        ];
        for (n, s) in cases {
            assert_eq!(chinese_numeral(n), s);
        }
    }

    #[test]
    fn uuid_matches_java() {
        // UUID.nameUUIDFromBytes("".toByteArray())
        assert_eq!(name_uuid(b""), "d41d8cd9-8f00-3204-a980-0998ecf8427e");
    }

    #[test]
    fn headings() {
        let h = Heading::of(&info(1, "第 1 章", "初遇"));
        assert_eq!(h.label.as_deref(), Some("第一章"));
        assert_eq!(h.title, "初遇");
        assert_eq!(h.toc_label(), "第一章　初遇");
        let h = Heading::of(&info(3, "第3章 雨夜", "他来了"));
        assert_eq!(
            (h.title.as_str(), h.subtitle.as_deref()),
            ("雨夜", Some("他来了"))
        );
        let h = Heading::of(&info(4, "第 4 章", ""));
        assert_eq!(
            h,
            Heading {
                label: None,
                title: "第四章".into(),
                subtitle: None
            }
        );
        let h = Heading::of(&info(40, "番外一", "后来"));
        assert_eq!(h.label, None);
        assert_eq!(h.subtitle.as_deref(), Some("后来"));
        let h = Heading::of(&info(12, "初雪", ""));
        assert_eq!(h.label.as_deref(), Some("第十二章"));
        // After a 楔子, JJWXC's chapter 2 is the first chapter proper.
        let h = Heading::of(&ChapterInfo {
            ordinal: 1,
            ..info(2, "初遇", "")
        });
        assert_eq!(h.toc_label(), "第一章　初遇");
    }

    #[test]
    fn banners() {
        assert_eq!(
            banner("————【第一卷·启】————").as_deref(),
            Some("——　【第一卷·启】　——")
        );
        assert_eq!(banner("——————").as_deref(), Some(""));
        assert_eq!(banner("——走吧"), None);
        assert_eq!(banner("——他死了——"), None);
        assert_eq!(banner("————回忆————").as_deref(), Some("——　回忆　——"));
        assert_eq!(banner("普通段落"), None);
    }

    /// A sample book with an author's note, for looking at it in the reader:
    /// `JJWXC_SAMPLE=<file.epub>`, then `render_pages` with `READER_EPUB`.
    #[test]
    #[ignore = "writes a sample book where JJWXC_SAMPLE says"]
    fn sample_book_with_a_note() {
        let out = std::env::var("JJWXC_SAMPLE").expect("set JJWXC_SAMPLE");
        let novel = Novel {
            id: "5555568".into(),
            title: "放学等我".into(),
            author: "酱子贝".into(),
            cover_url: None,
            tagline: "一句话".into(),
            intro: vec![],
            tags: vec![],
            status: String::new(),
            chapters: vec![info(1, "第 1 章", "这么喜欢看")],
        };
        let text: Vec<String> = [
            "狭窄逼仄的小巷。",
            "两侧墙面斑驳，贴着被撕了一半的重金求子广告。巷内响动阵阵，伴随着拳肉的撞击声，时不时蹦出几道粗重的辱骂。",
            "王潞安赶到时里面正好传来一声撕心裂肺的凄惨呜咽。他停下脚步，扶着墙喘了口气。",
            "“这么喜欢看？”",
        ]
        .map(String::from)
        .to_vec();
        let note: Vec<String> = [
            "来了。",
            "太久没写文，复健中，手速似龟(摊牌)。",
            "我认真写，大家随便看。",
        ]
        .map(String::from)
        .to_vec();
        let mut chapters = vec![Chapter {
            info: &novel.chapters[0],
            paragraphs: &text,
            note: &note,
        }];
        let built = write(&novel, None, &mut chapters, 0).unwrap();
        std::fs::write(out, built.bytes).unwrap();
    }

    #[test]
    fn the_reader_and_analysis_read_it() {
        let novel = Novel {
            id: "7".into(),
            title: "书名".into(),
            author: "作者".into(),
            cover_url: None,
            tagline: "一句话".into(),
            intro: vec!["文案".into(), "———".into()],
            tags: vec!["甜文".into()],
            status: "连载".into(),
            chapters: vec![info(2, "第 2 章", "再遇"), info(1, "第 1 章", "初遇")],
        };
        let p1 = vec!["他说, 走吧".to_owned(), "————".to_owned()];
        let p2 = vec!["第二章的文字。".to_owned()];
        let note = vec!["感谢大家的营养液和雷。".to_owned()];
        let mut chapters = vec![
            Chapter {
                info: &novel.chapters[0],
                paragraphs: &p2,
                note: &note,
            },
            Chapter {
                info: &novel.chapters[1],
                paragraphs: &p1,
                note: &[],
            },
        ];
        let built = write(
            &novel,
            Some(b"\x89PNG\r\n\x1a\n not really"),
            &mut chapters,
            1_765_000_000,
        )
        .unwrap();
        assert_eq!(
            built.spine,
            ["cover", "titlepage", "intro", "ch0001", "ch0002"]
        );
        let again = write(
            &novel,
            Some(b"\x89PNG\r\n\x1a\n not really"),
            &mut chapters,
            1_765_000_000,
        )
        .unwrap();
        assert_eq!(built.bytes, again.bytes, "deterministic");

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("book.epub");
        std::fs::write(&p, &built.bytes).unwrap();
        let epub = hanstat_reading_core::epub::Epub::open(
            &p,
            hanstat::extract::EncodingChoice::Auto,
            hanstat::extract::LanguageChoice::Auto,
        )
        .unwrap();
        assert_eq!(epub.spine.len(), 5);
        let labels: Vec<&str> = epub.toc.iter().map(|t| t.label.as_str()).collect();
        // The reader shows the ideographic space as a plain one.
        assert_eq!(labels, ["书名", "文案", "第一章 初遇", "第二章 再遇"]);
        let book = hanstat::extract::load(&p, hanstat::extract::EncodingChoice::Auto).unwrap();
        assert_eq!(book.title.as_deref(), Some("书名"));
        let text: Vec<String> = book
            .sections
            .iter()
            .flat_map(|s| s.paragraphs.clone())
            .collect();
        assert!(text.iter().any(|t| t == "他说，走吧"), "{text:?}");
        assert!(
            !text
                .iter()
                .any(|t| t.contains("营养液") || t.contains("作者有话说")),
            "notes are never counted: {text:?}"
        );
        // The reader shows the note but leaves it out of the chapter's count.
        let mut sheets = hanstat_reading_core::tree::SheetCache::default();
        let ch = hanstat_reading_core::tree::build(&epub, &epub.spine[4], &mut sheets);
        let shown: String = ch.chars.iter().filter(|c| **c != '\0').collect();
        assert!(shown.contains("感谢大家的营养液和雷。"), "{shown}");
        let body: u32 = "第二章再遇第二章的文字".chars().count() as u32;
        assert_eq!(ch.han_len, body, "{shown}");
        assert_eq!(ch.uncounted_ranges.len(), 1);
    }
}

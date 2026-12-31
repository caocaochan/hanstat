//! Shared deterministic EPUB 3 + NCX builder, CSS, blank-line/banner formatting,
//! and Myers `TextMoves` diffing used by Chinese web-novel catalogues (JJWXC,
//! Gongzicp) so desktop and Android produce byte-identical EPUBs.

use md5::{Digest as _, Md5};
use regex::Regex;
use std::io::Write;
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub struct Built {
    pub bytes: Vec<u8>,
    pub spine: Vec<String>,
}

pub struct BookMeta<'a> {
    pub uid_seed: &'a str,
    pub publisher: &'a str,
    pub source_url: &'a str,
    pub title: &'a str,
    pub author: &'a str,
    pub tagline: &'a str,
    pub intro: &'a [String],
    pub tags: &'a [String],
    pub status: &'a str,
}

pub struct ChapterDoc<'a> {
    pub id: String,
    pub heading: Heading,
    pub volume_banner: Option<&'a str>,
    pub paragraphs: &'a [String],
    pub note: &'a [String],
}

struct Doc {
    id: String,
    href: String,
    title: String,
    body: String,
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

    pub fn from_parts(name: &str, summary: &str, ordinal: u32) -> Heading {
        static NUMBERED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^第\s*([0-9０-９零〇一二两三四五六七八九十百千]+)\s*([章回节卷])\s*[:：.、]?\s*(.*)$")
                .unwrap()
        });
        let name = name.trim();
        let summary = Some(summary.trim()).filter(|s| !s.is_empty());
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
                    .unwrap_or_else(|| format!("第{}章", chinese_numeral(ordinal))),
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
            label: Some(format!("第{}章", chinese_numeral(ordinal))),
            title: name.to_owned(),
            subtitle: other(summary, name),
        }
    }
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

pub fn write_epub(
    meta: &BookMeta<'_>,
    cover: Option<&[u8]>,
    chapters: &[ChapterDoc<'_>],
    modified: i64,
    tidy: impl Fn(&str) -> String,
) -> Result<Built, String> {
    let cover = cover.and_then(|c| image_type(c).map(|t| (c, t)));
    let mut docs = Vec::new();
    if let Some((_, (ext, _))) = cover {
        docs.push(Doc {
            id: "cover".into(),
            href: "text/cover.xhtml".into(),
            title: "封面".into(),
            body: cover_page(meta.title, &format!("../images/cover.{ext}")),
        });
    }
    docs.push(Doc {
        id: "titlepage".into(),
        href: "text/titlepage.xhtml".into(),
        title: meta.title.to_owned(),
        body: title_page(meta),
    });
    if !meta.intro.is_empty() {
        docs.push(Doc {
            id: "intro".into(),
            href: "text/intro.xhtml".into(),
            title: "文案".into(),
            body: intro_page(meta.intro),
        });
    }
    for ch in chapters {
        docs.push(Doc {
            href: format!("text/{}.xhtml", ch.id),
            id: ch.id.clone(),
            title: ch.heading.toc_label(),
            body: chapter_page(&ch.heading, ch.volume_banner, ch.paragraphs, ch.note, &tidy),
        });
    }

    let uid = format!("urn:uuid:{}", name_uuid(meta.uid_seed.as_bytes()));
    let modified_iso = format_utc_iso(modified);
    let first = chapters.first().map(|c| c.id.as_str());

    let mut opf = String::new();
    opf.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    opf.push_str("<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"zh-CN\" prefix=\"calibre: https://calibre-ebook.com\">\n");
    opf.push_str("<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:opf=\"http://www.idpf.org/2007/opf\">\n");
    opf.push_str(&format!(
        "<dc:identifier id=\"uid\">{uid}</dc:identifier>\n"
    ));
    opf.push_str(&format!(
        "<dc:title id=\"title\">{}</dc:title>\n",
        x(meta.title)
    ));
    if !meta.author.trim().is_empty() {
        opf.push_str(&format!(
            "<dc:creator id=\"author\">{}</dc:creator>\n",
            x(meta.author)
        ));
        opf.push_str(
            "<meta refines=\"#author\" property=\"role\" scheme=\"marc:relators\">aut</meta>\n",
        );
    }
    opf.push_str("<dc:language>zh-CN</dc:language>\n");
    opf.push_str(&format!(
        "<dc:publisher>{}</dc:publisher>\n",
        x(meta.publisher)
    ));
    opf.push_str(&format!("<dc:source>{}</dc:source>\n", x(meta.source_url)));
    let description: Vec<&str> = has_content(meta.tagline)
        .then_some(meta.tagline)
        .into_iter()
        .chain(meta.intro.iter().map(String::as_str))
        .collect();
    let description = description.join("\n");
    if !description.trim().is_empty() {
        opf.push_str(&format!(
            "<dc:description>{}</dc:description>\n",
            x(&description)
        ));
    }
    for t in meta.tags {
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
        x(meta.title)
    ));
    if let Some(f) = first {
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
    if let Some(f) = first {
        nav_body.push_str(&format!(
            "<li><a epub:type=\"bodymatter\" href=\"text/{f}.xhtml\">正文</a></li>\n"
        ));
    }
    nav_body.push_str("</ol></nav>\n");
    let nav = xhtml(meta.title, "toc", &nav_body, "styles/book.css");

    let mut ncx = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    ncx.push_str("<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\" xml:lang=\"zh-CN\">\n");
    ncx.push_str(&format!(
        "<head><meta name=\"dtb:uid\" content=\"{uid}\"/><meta name=\"dtb:depth\" content=\"1\"/></head>\n"
    ));
    ncx.push_str(&format!(
        "<docTitle><text>{}</text></docTitle>\n",
        x(meta.title)
    ));
    if !meta.author.trim().is_empty() {
        ncx.push_str(&format!(
            "<docAuthor><text>{}</text></docAuthor>\n",
            x(meta.author)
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

fn cover_page(title: &str, src: &str) -> String {
    xhtml(
        "封面",
        "cover",
        &format!(
            "<div class=\"cover\"><img src=\"{src}\" alt=\"{}\"/></div>\n",
            x(title)
        ),
        "../styles/book.css",
    )
}

fn title_page(meta: &BookMeta<'_>) -> String {
    let mut b = String::from("<section epub:type=\"titlepage\" class=\"titlepage\">\n");
    b.push_str(&format!(
        "<h1 class=\"book-title\">{}</h1>\n",
        x(meta.title)
    ));
    if !meta.author.trim().is_empty() {
        b.push_str(&format!(
            "<p class=\"book-author\">{}<span class=\"by\">　著</span></p>\n",
            x(meta.author)
        ));
    }
    b.push_str("<hr class=\"ornament\"/>\n");
    if has_content(meta.tagline) {
        b.push_str(&format!(
            "<p class=\"book-tagline\">{}</p>\n",
            x(meta.tagline)
        ));
    }
    if !meta.tags.is_empty() {
        let tags: Vec<String> = meta.tags.iter().map(|t| x(t)).collect();
        b.push_str(&format!("<p class=\"book-tags\">{}</p>\n", tags.join("　")));
    }
    let status = if meta.status.trim().is_empty() {
        String::new()
    } else {
        format!("　·　{}", x(meta.status))
    };
    b.push_str(&format!(
        "<p class=\"book-source\">{}{status}</p>\n",
        x(meta.publisher)
    ));
    b.push_str("</section>\n");
    xhtml(meta.title, "titlepage", &b, "../styles/book.css")
}

fn intro_page(intro: &[String]) -> String {
    let mut b = String::from("<section epub:type=\"preface\" class=\"intro\">\n");
    b.push_str("<h2 class=\"intro-title\">文案</h2>\n<hr class=\"rule\"/>\n");
    for line in intro {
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

fn chapter_page(
    h: &Heading,
    volume_banner: Option<&str>,
    paragraphs: &[String],
    note: &[String],
    tidy: &impl Fn(&str) -> String,
) -> String {
    let mut b = String::from(
        "<section epub:type=\"chapter\" class=\"chapter\">\n<header class=\"chapter-head\">\n",
    );
    if let Some(vol) = volume_banner.map(str::trim).filter(|v| !v.is_empty()) {
        b.push_str(&format!("<p class=\"chapter-volume\">{}</p>\n", x(vol)));
    }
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
                b.push_str(&gap.paragraph(!spaced, &tidy(line)));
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
    b.push_str(&note_block(note, spaced, tidy));
    b.push_str("</section>\n");
    xhtml(&h.toc_label(), "chapter", &b, "../styles/book.css")
}

/// How a chapter's text moved when it was fetched again: from each position
/// on, up to the next, the text is so many characters further on.
pub type TextMoves = Vec<(u32, i32)>;

/// The [`TextMoves`] between two versions of a chapter, each its lines and the
/// author's note shown with it.
pub fn text_moves(
    heading: &Heading,
    volume_banner: Option<&str>,
    old: (&[String], &[String]),
    new: (&[String], &[String]),
    tidy: impl Fn(&str) -> String,
) -> TextMoves {
    let mut out = TextMoves::new();
    let (mut start, mut by) = (0, 0);
    // The note on its own: it may be all new or gone.
    for (old, new) in [
        (
            text_chars(heading, volume_banner, old.0, &tidy),
            text_chars(heading, volume_banner, new.0, &tidy),
        ),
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
pub(crate) fn text_chars(
    h: &Heading,
    volume_banner: Option<&str>,
    lines: &[String],
    tidy: &impl Fn(&str) -> String,
) -> Vec<char> {
    let mut blocks: Vec<String> = Vec::new();
    if let Some(vol) = volume_banner.map(str::trim).filter(|v| !v.is_empty()) {
        blocks.push(vol.to_owned());
    }
    blocks.extend(h.label.clone());
    blocks.push(h.title.clone());
    blocks.extend(h.subtitle.clone());
    blocks.extend(
        lines
            .iter()
            .filter(|l| !l.is_empty())
            .map(|line| match banner(line) {
                None => tidy(line),
                Some(t) if t.is_empty() => "※".to_owned(),
                Some(t) => t,
            }),
    );
    counted(&blocks)
}

/// The author's note of a [`chapter_page`], which stands after its text.
pub(crate) fn note_chars(note: &[String]) -> Vec<char> {
    let lines = note.iter().filter(|l| !l.is_empty());
    let mut blocks: Vec<String> = lines.cloned().collect();
    if !blocks.is_empty() {
        blocks.insert(0, "作者有话说".to_owned());
    }
    counted(&blocks)
}

fn counted(blocks: &[String]) -> Vec<char> {
    blocks
        .iter()
        .flat_map(|b| b.chars().chain(['\0']))
        .collect()
}

fn edits(a: &[char], b: &[char]) -> Vec<(usize, i32)> {
    const MAX_EDITS: i32 = 2000;
    let (n, m) = (a.len() as i32, b.len() as i32);
    let max = MAX_EDITS.min(n + m);
    let mid = max + 1;
    let mut far = vec![0i32; 2 * mid as usize + 1];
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

const MIN_SPACED_BREAKS: usize = 10;

fn blank_lines_are_spacing(lines: &[String], min_breaks: usize) -> bool {
    let blank = lines.iter().filter(|l| l.is_empty()).count();
    let breaks = (lines.len() - blank).saturating_sub(1);
    breaks >= min_breaks && blank * 10 >= breaks * 9
}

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

fn note_block(note: &[String], spaced: bool, tidy: &impl Fn(&str) -> String) -> String {
    let lines: Vec<String> = note.iter().map(|l| tidy(l).trim().to_owned()).collect();
    if lines.iter().all(String::is_empty) {
        return String::new();
    }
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
p.chapter-volume { margin: 0 0 0.65em; font-size: 0.78em; letter-spacing: 0.25em; opacity: 0.5; text-indent: 0; text-align: center; }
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

pub fn safe_file_name(title: &str, fallback_prefix: &str, id: &str) -> String {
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
        format!("{fallback_prefix}-{id}.epub")
    } else {
        format!("{clean}.epub")
    }
}

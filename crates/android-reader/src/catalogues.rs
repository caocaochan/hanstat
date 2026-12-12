//! Live catalogue parsers and desktop-compatible EPUB 3 builders for
//! 두루책방 (Duru), Slow Chinese, and DuChinese.

use crate::ReaderError;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

const DURU_ROOT: &str = "http://xn--hu1b40go5ck8x.com";
const SLOW_SITE: &str = "https://kitchenknif.github.io/SlowChinese/";
const SLOW_ABOUT: &str = "https://kitchenknif.github.io/SlowChinese/menu/about.html";
const SLOW_LICENSE: &str = "https://creativecommons.org/licenses/by-nc-nd/4.0/";
const SLOW_AUDIO_EMBED: &str = "https://archive.org/embed/slowchinese_201909/";
const SLOW_AUDIO_DOWNLOAD: &str = "https://archive.org/download/slowchinese_201909/";
const SLOW_EPUB_ID_PREFIX: &str = "urn:hanstat:slow-chinese:";

const DURU_TSV: &str = include_str!("../../../data/Duru-catalogue.tsv");
const SLOW_TIMINGS_JSON: &str = include_str!("../../../data/Slow-Chinese-timings.json");

#[derive(Deserialize)]
struct SlowTiming {
    audio_sha256: String,
    audio_duration_ms: usize,
    text_sha256: String,
    clips: Vec<[usize; 5]>,
}

static SLOW_TIMINGS: LazyLock<HashMap<String, SlowTiming>> =
    LazyLock::new(|| serde_json::from_str(SLOW_TIMINGS_JSON).unwrap_or_default());

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuruEditionEntry {
    pub tier: u8,
    pub id: u32,
    pub filename: String,
    pub bytes: u64,
    pub sha256: String,
    pub title: String,
    pub credits: String,
    pub download_url: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SlowChineseEpisodeEntry {
    pub path: String,
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SlowChineseTranscript {
    pub author: String,
    pub modified: String,
    pub paragraphs: Vec<String>,
    pub audio_url: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseChapterInput {
    pub lesson_id: String,
    pub label: String,
    pub crd_json: Vec<u8>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn xml_escape(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{fffe}' | '\u{ffff}' => {}
            _ => escaped.push(c),
        }
    }
    escaped
}

// ---------------------------------------------------------------------------
// 두루책방 (Duru) verified catalogue
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn duru_catalogue_entries() -> Vec<DuruEditionEntry> {
    DURU_TSV
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 7 {
                return None;
            }
            let tier: u8 = fields[0].trim().parse().ok()?;
            let id: u32 = fields[1].trim().parse().ok()?;
            let filename = fields[2].trim().to_owned();
            let bytes: u64 = fields[3].trim().parse().ok()?;
            let sha256 = fields[4].trim().to_owned();
            let title = fields[5].trim().to_owned();
            let credits = fields[6].trim().to_owned();
            let download_url =
                format!("{DURU_ROOT}/e-book/download.php?kd=down2&cimg=1&sdir=1&fn={filename}");
            Some(DuruEditionEntry {
                tier,
                id,
                filename,
                bytes,
                sha256,
                title,
                credits,
                download_url,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Slow Chinese archive parser, transcript parser & EPUB 3 + SMIL builder
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn slow_chinese_synced_paths() -> Vec<String> {
    let mut paths: Vec<String> = SLOW_TIMINGS.keys().cloned().collect();
    paths.sort();
    paths
}

#[uniffi::export]
pub fn parse_slow_chinese_archive(html_text: String) -> Vec<SlowChineseEpisodeEntry> {
    let doc = Html::parse_document(&html_text);
    let Ok(links) = Selector::parse(".post-container ul.posts > li > a[href]") else {
        return Vec::new();
    };
    doc.select(&links)
        .filter_map(|link| {
            let path = link.value().attr("href")?.strip_prefix(SLOW_SITE)?;
            let (categories, file) = path.rsplit_once('/')?;
            if categories.split('/').any(|part| part.is_empty()) || !file.ends_with(".html") {
                return None;
            }
            let title = link.text().collect::<String>().trim().to_owned();
            title
                .starts_with(|c: char| c.is_ascii_digit())
                .then(|| SlowChineseEpisodeEntry {
                    url: format!("{SLOW_SITE}{path}"),
                    path: path.to_owned(),
                    title,
                })
        })
        .collect()
}

fn percent_decode_simple(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_encode_non_alnum(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn parse_slow_audio_url(src: &str) -> Option<String> {
    let file = src.strip_prefix(SLOW_AUDIO_EMBED)?;
    let decoded = percent_decode_simple(file);
    if !decoded.to_ascii_lowercase().ends_with(".mp3") || decoded.contains(['/', '\\']) {
        return None;
    }
    Some(format!(
        "{SLOW_AUDIO_DOWNLOAD}{}",
        percent_encode_non_alnum(&decoded)
    ))
}

fn finish_para(text: &mut String, paragraphs: &mut Vec<String>) {
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        paragraphs.push(trimmed.to_owned());
    }
    text.clear();
}

fn collect_transcript_text(
    node: ego_tree::NodeRef<'_, scraper::Node>,
    text: &mut String,
    paragraphs: &mut Vec<String>,
) {
    if let Some(content) = node.value().as_text() {
        for ch in content.chars() {
            if ch.is_ascii_whitespace() {
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            } else {
                text.push(ch);
            }
        }
    } else if let Some(element) = ElementRef::wrap(node) {
        let name = element.value().name();
        if matches!(name, "iframe" | "script" | "style" | "audio" | "video") {
            return;
        }
        let block = matches!(
            name,
            "p" | "br" | "div" | "li" | "blockquote" | "h2" | "h3" | "h4" | "tr" | "td" | "th"
        );
        if block {
            finish_para(text, paragraphs);
        }
        for child in node.children() {
            collect_transcript_text(child, text, paragraphs);
        }
        if block {
            finish_para(text, paragraphs);
        }
    }
}

#[uniffi::export]
pub fn parse_slow_chinese_transcript(
    html_text: String,
) -> Result<SlowChineseTranscript, ReaderError> {
    let doc = Html::parse_document(&html_text);
    let post_sel = Selector::parse(".post-container").unwrap();
    let post = doc
        .select(&post_sel)
        .next()
        .ok_or_else(|| ReaderError::Open {
            detail: "The Slow Chinese transcript page layout could not be read.".to_owned(),
        })?;
    let mut paragraphs = Vec::new();
    let mut text = String::new();
    let mut recording = None;
    for node in post.children() {
        if let Some(el) = ElementRef::wrap(node) {
            if el.value().classes().any(|c| c == "post-date") {
                break;
            }
            match el.value().name() {
                "h1" => continue,
                "iframe" => {
                    recording = el.value().attr("src").and_then(parse_slow_audio_url);
                    continue;
                }
                _ => {}
            }
        }
        collect_transcript_text(node, &mut text, &mut paragraphs);
    }
    finish_para(&mut text, &mut paragraphs);
    if paragraphs.is_empty() {
        return Err(ReaderError::Open {
            detail: "This Slow Chinese episode has no written transcript.".to_owned(),
        });
    }
    let author_sel = Selector::parse("meta[name=author]").unwrap();
    let author = doc
        .select(&author_sel)
        .next()
        .and_then(|e| e.value().attr("content"))
        .unwrap_or("慢速中文 Slow Chinese")
        .to_owned();
    let date_sel = Selector::parse("meta[property='article:published_time']").unwrap();
    let modified = doc
        .select(&date_sel)
        .next()
        .and_then(|e| e.value().attr("content"))
        .and_then(|s| s.get(..10))
        .filter(|s| s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-')
        .unwrap_or("2018-08-13");
    Ok(SlowChineseTranscript {
        author,
        modified: format!("{modified}T00:00:00Z"),
        paragraphs,
        audio_url: recording,
    })
}

impl SlowTiming {
    fn verified(&self, paragraphs: &[String], audio: &[u8]) -> bool {
        if self.clips.is_empty()
            || sha256_hex(paragraphs.join("\n").as_bytes()) != self.text_sha256
            || sha256_hex(audio) != self.audio_sha256
        {
            return false;
        }
        let mut previous_text = (0, 0);
        let mut previous_time = 0;
        for &[paragraph, offset, len, start, end] in &self.clips {
            let Some(stop) = offset.checked_add(len) else {
                return false;
            };
            if (paragraph, offset) < previous_text
                || !paragraphs
                    .get(paragraph)
                    .and_then(|text| text.get(offset..stop))
                    .is_some_and(|text| !text.trim().is_empty())
                || start < previous_time
                || end <= start
                || end > self.audio_duration_ms
            {
                return false;
            }
            previous_text = (paragraph, stop);
            previous_time = end;
        }
        true
    }
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn build_slow_chinese_epub(
    path: String,
    title: String,
    author: String,
    modified: String,
    paragraphs: Vec<String>,
    audio_url: Option<String>,
    audio_bytes: Option<Vec<u8>>,
    dest_path: String,
) -> Result<bool, ReaderError> {
    let timing = audio_bytes.as_deref().and_then(|audio| {
        SLOW_TIMINGS
            .get(&path)
            .filter(|t| t.verified(&paragraphs, audio))
    });
    let esc_title = xml_escape(&title);
    let esc_author = xml_escape(&author);
    let source = xml_escape(&format!("{SLOW_SITE}{path}"));
    let identifier = xml_escape(&path);

    let mut chapter_html = format!("<h1 id=\"title\">{esc_title}</h1>\n<section>\n");
    let mut clips = timing
        .into_iter()
        .flat_map(|t| t.clips.iter())
        .enumerate()
        .peekable();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        chapter_html.push_str("<p>");
        let mut at = 0;
        while let Some((id, &[p, offset, len, ..])) = clips.next_if(|(_, clip)| clip[0] == index) {
            debug_assert_eq!(p, index);
            chapter_html.push_str(&xml_escape(&paragraph[at..offset]));
            chapter_html.push_str(&format!(
                "<span id=\"s{id}\">{}</span>",
                xml_escape(&paragraph[offset..offset + len]),
            ));
            at = offset + len;
        }
        chapter_html.push_str(&xml_escape(&paragraph[at..]));
        chapter_html.push_str("</p>\n");
    }
    chapter_html.push_str("</section>\n");

    let audio_credit = audio_url
        .as_deref()
        .filter(|_| audio_bytes.is_some())
        .map_or_else(String::new, |url| {
            format!(" · <a href=\"{}\">Original recording</a>", xml_escape(url))
        });
    chapter_html.push_str(&format!(
        "<footer><p>Original Slow Chinese episode by {esc_author}. \
         <a href=\"{source}\">Transcript mirror</a>{audio_credit} · \
         <a href=\"{SLOW_ABOUT}\">Archive notice</a> · \
         <a href=\"{SLOW_LICENSE}\">CC BY-NC-ND 4.0</a>.</p></footer>\n"
    ));

    let xhtml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"zh-Hans\"><head><title>{esc_title}</title></head>\
         <body>{chapter_html}</body></html>"
    );

    let duration_meta = timing.map_or_else(String::new, |t| {
        let dur: usize = t.clips.iter().map(|[_, _, _, s, e]| e - s).sum();
        format!(
            "<meta property=\"media:duration\">{dur}ms</meta>\
             <meta property=\"media:duration\" refines=\"#sync\">{dur}ms</meta>"
        )
    });
    let assets = if audio_bytes.is_some() {
        "<item id=\"audio\" href=\"episode.mp3\" media-type=\"audio/mpeg\"/>\n\
         <item id=\"sync\" href=\"episode.smil\" media-type=\"application/smil+xml\"/>\n"
    } else {
        ""
    };
    let overlay_ref = if audio_bytes.is_some() {
        " media-overlay=\"sync\""
    } else {
        ""
    };

    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\">\n\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:identifier id=\"id\">{SLOW_EPUB_ID_PREFIX}{identifier}</dc:identifier>\n\
<dc:title>{esc_title}</dc:title>\n\
<dc:creator>{esc_author}</dc:creator>\n\
<dc:language>zh-Hans</dc:language>\n\
<dc:source>{source}</dc:source>\n\
<dc:rights>CC BY-NC-ND 4.0 ({SLOW_LICENSE})</dc:rights>\n\
<meta property=\"dcterms:modified\">{modified}</meta>{duration_meta}\n\
</metadata>\n\
<manifest>\n\
<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
<item id=\"episode\" href=\"episode.xhtml\" media-type=\"application/xhtml+xml\"{overlay_ref}/>\n\
{assets}</manifest>\n\
<spine><itemref idref=\"episode\"/></spine>\n\
</package>"
    );

    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"zh-Hans\">\n\
<head><title>{esc_title}</title></head>\n\
<body><nav epub:type=\"toc\"><ol><li><a href=\"episode.xhtml\">{esc_title}</a></li></ol></nav></body></html>"
    );

    let container = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
<rootfiles><rootfile full-path=\"OEBPS/package.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

    let fixed_time = DateTime::from_date_and_time(2020, 1, 1, 0, 0, 0).unwrap();
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(fixed_time);
    let deflated = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(fixed_time);

    let out = File::create(&dest_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not create Slow Chinese EPUB: {e}"),
    })?;
    let mut zip = ZipWriter::new(BufWriter::new(out));
    let mut write_entry =
        |name: &str, opts: SimpleFileOptions, data: &[u8]| -> Result<(), ReaderError> {
            zip.start_file(name, opts)
                .and_then(|_| zip.write_all(data).map_err(Into::into))
                .map_err(|e| ReaderError::Open {
                    detail: format!("Failed writing EPUB entry {name}: {e}"),
                })
        };

    write_entry("mimetype", stored, b"application/epub+zip")?;
    write_entry("META-INF/container.xml", deflated, container.as_bytes())?;
    write_entry("OEBPS/package.opf", deflated, opf.as_bytes())?;
    write_entry("OEBPS/nav.xhtml", deflated, nav.as_bytes())?;
    write_entry("OEBPS/episode.xhtml", deflated, xhtml.as_bytes())?;

    if let Some(audio) = audio_bytes.as_deref() {
        let mut body = String::new();
        if let Some(t) = timing {
            for (id, &[_, _, _, start, end]) in t.clips.iter().enumerate() {
                body.push_str(&format!(
                    "<par id=\"p{id}\"><text src=\"episode.xhtml#s{id}\"/>\
                     <audio src=\"episode.mp3\" clipBegin=\"{start}ms\" clipEnd=\"{end}ms\"/></par>\n"
                ));
            }
        } else {
            body.push_str(
                "<par id=\"full\"><text src=\"episode.xhtml#title\"/><audio src=\"episode.mp3\"/></par>\n",
            );
        }
        let smil = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <smil xmlns=\"http://www.w3.org/ns/SMIL\" version=\"3.0\"><body>{body}</body></smil>"
        );
        write_entry("OEBPS/episode.smil", deflated, smil.as_bytes())?;
        write_entry("OEBPS/episode.mp3", stored, audio)?;
    }

    zip.finish()
        .and_then(|mut w| w.flush().map_err(Into::into))
        .map_err(|e| ReaderError::Open {
            detail: format!("Failed to finalize Slow Chinese EPUB: {e}"),
        })?;
    Ok(timing.is_some())
}

// ---------------------------------------------------------------------------
// DuChinese .crd v2 parser & desktop-compatible EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct DuCrd {
    /// Served as `2` (every chapter checked 2026-12-07) or `"2"`.
    #[serde(deserialize_with = "de_str_or_num")]
    version: String,
    words: Vec<DuWord>,
    #[serde(deserialize_with = "de_usize_vec")]
    sentence_indices: Vec<usize>,
    #[serde(deserialize_with = "de_null_vec")]
    sentence_translations: Vec<String>,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct DuWord {
    #[serde(deserialize_with = "de_str_or_num")]
    hanzi: String,
    #[serde(deserialize_with = "de_opt_str_or_num")]
    tc_hanzi: Option<String>,
}

fn de_null_vec<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v: Option<Vec<Option<String>>> = Option::deserialize(d)?;
    Ok(v.unwrap_or_default()
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect())
}

fn de_usize_vec<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<usize>, D::Error> {
    let vals: Option<Vec<serde_json::Value>> = Option::deserialize(d)?;
    Ok(vals
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            v.as_u64()
                .map(|n| n as usize)
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .collect())
}

fn de_str_or_num<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

fn de_opt_str_or_num<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

struct DuText {
    heading: Option<String>,
    paragraphs: Vec<(String, String)>,
}

fn parse_du_crd(bytes: &[u8], traditional: bool) -> Result<DuText, ReaderError> {
    let crd: DuCrd = serde_json::from_slice(bytes).map_err(|e| ReaderError::Open {
        detail: format!("Invalid DuChinese chapter JSON: {e}"),
    })?;
    if crd.version != "2" || crd.words.is_empty() {
        return Err(ReaderError::Open {
            detail: "Unsupported or empty DuChinese chapter format.".to_owned(),
        });
    }
    let mut starts = crd.sentence_indices;
    starts.sort_unstable();
    starts.dedup();
    let mut paras: Vec<(String, Vec<usize>)> = vec![(String::new(), Vec::new())];
    let mut sentence = 0usize;
    let mut seen = vec![false; starts.len() + 1];
    for (i, w) in crd.words.iter().enumerate() {
        while sentence < starts.len() && starts[sentence] <= i {
            sentence += 1;
        }
        let s = if traditional {
            w.tc_hanzi
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&w.hanzi)
        } else {
            &w.hanzi
        };
        if s.contains('\n') {
            for (k, part) in s.split('\n').enumerate() {
                if k > 0 {
                    paras.push((String::new(), Vec::new()));
                }
                paras.last_mut().unwrap().0.push_str(part);
            }
            continue;
        }
        let p = paras.last_mut().unwrap();
        p.0.push_str(s);
        if !s.trim().is_empty() && !seen[sentence] {
            seen[sentence] = true;
            p.1.push(sentence);
        }
    }
    let mut paragraphs: Vec<(String, String)> = paras
        .into_iter()
        .filter_map(|(t, sents)| {
            let text = t.trim().trim_start_matches('\u{3000}').trim().to_owned();
            if text.is_empty() {
                return None;
            }
            let tr = sents
                .iter()
                .filter_map(|&idx| crd.sentence_translations.get(idx))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Some((text, tr))
        })
        .collect();
    let heading = paragraphs
        .first()
        .filter(|(p, _)| {
            paragraphs.len() > 1
                && p.chars().count() <= 30
                && !p.contains(['。', '！', '？', '!', '?', '…', '；'])
        })
        .map(|(p, _)| p.clone());
    if heading.is_some() {
        paragraphs.remove(0);
    }
    Ok(DuText {
        heading,
        paragraphs,
    })
}

fn du_chapter_filename(lesson_id: &str) -> String {
    let safe: String = lesson_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!("l{safe}.xhtml")
}

fn image_mime_ext(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", "jpg"))
    } else if b.starts_with(b"\x89PNG") {
        Some(("image/png", "png"))
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

#[uniffi::export]
pub fn epub_duchinese_key(path: String) -> Option<String> {
    let (course_id, traditional) =
        hanstat_reading_core::epub::duchinese_urn_of_epub(std::path::Path::new(&path))?;
    let script = if traditional { "trad" } else { "simp" };
    Some(format!("duchinese:{course_id}:{script}"))
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn build_duchinese_epub(
    course_id: u64,
    title: String,
    description: String,
    source_url: String,
    traditional: bool,
    translations: bool,
    modified: String,
    cover_bytes: Option<Vec<u8>>,
    chapters: Vec<DuChineseChapterInput>,
    dest_path: String,
) -> Result<u32, ReaderError> {
    if chapters.is_empty() {
        return Err(ReaderError::Open {
            detail: "No chapters were fetched for this DuChinese reading.".to_owned(),
        });
    }
    let lang = if traditional { "zh-Hant" } else { "zh-Hans" };
    let script_tag = if traditional { "trad" } else { "simp" };
    let ident = format!("urn:hanstat:duchinese:{course_id}:{script_tag}");
    let day: String = modified.chars().take(10).collect();
    let mod_date = if day.len() == 10 && day.as_bytes()[4] == b'-' && day.as_bytes()[7] == b'-' {
        format!("{day}T00:00:00Z")
    } else {
        "2026-01-01T00:00:00Z".to_owned()
    };

    let css = "h2 { text-align: center; margin: 1em 0 1.2em; }\n\
               p { text-indent: 2em; margin: 0 0 0.6em; }\n\
               p.tr { text-indent: 0; font-size: 0.8em; color: #777777; margin: -0.3em 0 0.9em; }\n";

    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
         <item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n",
    );
    let mut spine = String::new();
    let mut nav_items = String::new();
    let mut rendered_chapters: Vec<(String, String)> = Vec::with_capacity(chapters.len());

    let cover_meta = cover_bytes.as_deref().and_then(image_mime_ext);
    if let Some((mime, ext)) = cover_meta {
        manifest.push_str(&format!(
            "<item id=\"cover\" href=\"cover.{ext}\" media-type=\"{mime}\" properties=\"cover-image\"/>\n"
        ));
    }

    for (idx, ch) in chapters.iter().enumerate() {
        let parsed = parse_du_crd(&ch.crd_json, traditional)?;
        let file = du_chapter_filename(&ch.lesson_id);
        let heading = parsed.heading.as_deref().unwrap_or(&ch.label);
        let mut body = format!("<h2>{}</h2>\n", xml_escape(heading));
        for (p_text, p_tr) in &parsed.paragraphs {
            body.push_str(&format!("<p>{}</p>\n", xml_escape(p_text)));
            if translations && !p_tr.is_empty() {
                body.push_str(&format!(
                    "<p class=\"tr\" lang=\"en\">{}</p>\n",
                    xml_escape(p_tr)
                ));
            }
        }
        let xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
             <head><meta charset=\"utf-8\"/><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n\
             <body>\n{body}</body>\n</html>\n",
            xml_escape(heading)
        );
        manifest.push_str(&format!(
            "<item id=\"c{idx}\" href=\"{file}\" media-type=\"application/xhtml+xml\"/>\n"
        ));
        spine.push_str(&format!("<itemref idref=\"c{idx}\"/>\n"));
        nav_items.push_str(&format!(
            "<li><a href=\"{file}\">{}</a></li>\n",
            xml_escape(&ch.label)
        ));
        rendered_chapters.push((file, xhtml));
    }

    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\">\n\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:identifier id=\"id\">{ident}</dc:identifier>\n\
<dc:title>{}</dc:title>\n\
<dc:creator>DuChinese</dc:creator>\n\
<dc:language>{lang}</dc:language>\n\
<dc:description>{}</dc:description>\n\
<dc:source>{}</dc:source>\n\
<meta property=\"dcterms:modified\">{mod_date}</meta>\n\
</metadata>\n\
<manifest>\n{manifest}</manifest>\n\
<spine>\n{spine}</spine>\n\
</package>",
        xml_escape(&title),
        xml_escape(&description),
        xml_escape(&source_url),
    );
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\">\n\
<head><title>{}</title></head>\n\
<body><nav epub:type=\"toc\"><ol>\n{nav_items}</ol></nav></body></html>",
        xml_escape(&title),
    );
    let container = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
<rootfiles><rootfile full-path=\"OEBPS/package.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

    let fixed_time = DateTime::from_date_and_time(2020, 1, 1, 0, 0, 0).unwrap();
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(fixed_time);
    let deflated = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(fixed_time);

    let out = File::create(&dest_path).map_err(|e| ReaderError::Open {
        detail: format!("Could not create DuChinese EPUB: {e}"),
    })?;
    let mut zip = ZipWriter::new(BufWriter::new(out));
    let mut write_entry =
        |name: &str, opts: SimpleFileOptions, data: &[u8]| -> Result<(), ReaderError> {
            zip.start_file(name, opts)
                .and_then(|_| zip.write_all(data).map_err(Into::into))
                .map_err(|e| ReaderError::Open {
                    detail: format!("Failed writing DuChinese EPUB entry {name}: {e}"),
                })
        };

    write_entry("mimetype", stored, b"application/epub+zip")?;
    write_entry("META-INF/container.xml", deflated, container.as_bytes())?;
    write_entry("OEBPS/package.opf", deflated, opf.as_bytes())?;
    write_entry("OEBPS/nav.xhtml", deflated, nav.as_bytes())?;
    write_entry("OEBPS/style.css", deflated, css.as_bytes())?;
    if let (Some(bytes), Some((_, ext))) = (cover_bytes.as_deref(), cover_meta) {
        write_entry(&format!("OEBPS/cover.{ext}"), stored, bytes)?;
    }
    for (file, xhtml) in &rendered_chapters {
        write_entry(&format!("OEBPS/{file}"), deflated, xhtml.as_bytes())?;
    }
    zip.finish()
        .and_then(|mut w| w.flush().map_err(Into::into))
        .map_err(|e| ReaderError::Open {
            detail: format!("Failed to finalize DuChinese EPUB: {e}"),
        })?;
    Ok(rendered_chapters.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReaderBook, TextEncoding, TextLanguage};

    #[test]
    fn duru_catalogue_loads_all_verified_editions() {
        let entries = duru_catalogue_entries();
        assert_eq!(entries.len(), 124);
        assert_eq!(entries[0].tier, 1);
        assert_eq!(entries[0].filename, "101_ko-kr.epub");
        assert_eq!(entries[0].sha256.len(), 64);
    }

    #[test]
    fn slow_chinese_parse_and_epub_build_round_trip() {
        let archive_html = format!(
            r#"<div class="post-container"><ul class="posts">
               <li><a href="{SLOW_SITE}culture/ep1.html">1 咖啡馆</a></li>
               <li><a href="{SLOW_SITE}culture/other.html">About</a></li>
               </ul></div>"#
        );
        let eps = parse_slow_chinese_archive(archive_html);
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].title, "1 咖啡馆");

        let ep_html = r#"<meta name="author" content="Andrew"/>
            <meta property="article:published_time" content="2018-05-01"/>
            <div class="post-container"><h1>1 咖啡馆</h1>
            <iframe src="https://archive.org/embed/slowchinese_201909/ep1.mp3"></iframe>
            <p>今天我们聊聊咖啡馆。</p><p>很多人都喜欢去。</p>
            <div class="post-date">May 2018</div></div>"#;
        let tr = parse_slow_chinese_transcript(ep_html.into()).unwrap();
        assert_eq!(tr.paragraphs.len(), 2);
        assert!(tr.audio_url.unwrap().contains("ep1%2Emp3"));

        let dest = std::env::temp_dir().join(format!("slow-test-{}.epub", std::process::id()));
        build_slow_chinese_epub(
            "culture/ep1.html".into(),
            "1 咖啡馆".into(),
            tr.author,
            tr.modified,
            tr.paragraphs,
            None,
            Some(b"FAKE_MP3".to_vec()),
            dest.to_string_lossy().into_owned(),
        )
        .unwrap();
        let book = ReaderBook::open(
            dest.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        assert_eq!(book.info().title, "1 咖啡馆");
        assert_eq!(book.info().chapter_count, 1);
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn duchinese_crd_and_epub_build_round_trip() {
        let crd = r#"{
            "version": "2",
            "words": [
                {"hanzi": "第一章", "tc_hanzi": "第一章"},
                {"hanzi": "\n"},
                {"hanzi": "渡口", "tc_hanzi": "渡口"},
                {"hanzi": "起雾", "tc_hanzi": "起霧"},
                {"hanzi": "了。", "tc_hanzi": "了。"}
            ],
            "sentence_indices": [2],
            "sentence_translations": ["Chapter 1", "Fog rose at the ferry."]
        }"#
        .as_bytes();
        let dest = std::env::temp_dir().join(format!("du-test-{}.epub", std::process::id()));
        let count = build_duchinese_epub(
            42,
            "雾渡".into(),
            "A ferry story".into(),
            "https://duchinese.net/lessons/courses/42".into(),
            true,
            true,
            "2026-12-07".into(),
            None,
            vec![DuChineseChapterInput {
                lesson_id: "1001".into(),
                label: "第一章".into(),
                crd_json: crd.to_vec(),
            }],
            dest.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert_eq!(count, 1);
        let book = ReaderBook::open(
            dest.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        assert!(book.info().traditional);
        let ch = book.chapter(0).unwrap();
        assert!(ch.text.contains("起霧"));
        assert!(ch.text.contains("Fog rose at the ferry."));
        assert_eq!(
            epub_duchinese_key(dest.to_string_lossy().into_owned()).as_deref(),
            Some("duchinese:42:trad")
        );
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn duchinese_crd_accepts_numeric_fields() {
        // The live site sends `"version":2` (a number) after the words.
        let crd = r#"{"words":[{"hanzi":2000,"tc_hanzi":2000},{"hanzi":"年","tc_hanzi":"年"}],
            "sentence_indices":[],"sentence_translations":[null],"version":2}"#
            .as_bytes();
        let text = parse_du_crd(crd, true).unwrap();
        assert!(text.paragraphs.iter().any(|(p, _)| p.contains("2000年")));
        assert!(parse_du_crd(br#"{"version":3,"words":[{"hanzi":"x"}]}"#, false).is_err());
        // A real chapter, if one is given (e.g. a .crd saved from static.duchinese.net).
        if let Ok(path) = std::env::var("DUCHINESE_CRD") {
            let bytes = std::fs::read(path).unwrap();
            let text = parse_du_crd(&bytes, false).unwrap();
            assert!(!text.paragraphs.is_empty());
        }
    }

    #[test]
    fn slow_chinese_synced_paths_is_non_empty() {
        let paths = slow_chinese_synced_paths();
        assert!(!paths.is_empty());
        assert!(paths.iter().all(|p| p.ends_with(".html")));
    }
}

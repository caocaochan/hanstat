//! Write an attributed transcript and, when present, the original MP3 with an EPUB media overlay.

use super::slow_chinese::{ABOUT, EPUB_ID_PREFIX, Episode, LICENSE, Timing, Transcript};
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter, result::ZipResult};

fn xml(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\u{0}'..='\u{8}'
            | '\u{b}'
            | '\u{c}'
            | '\u{e}'..='\u{1f}'
            | '\u{fffe}'
            | '\u{ffff}' => {}
            _ => escaped.push(c),
        }
    }
    escaped
}

fn chapter(title: &str, paragraphs: &[String], timing: Option<&Timing>, credits: &str) -> String {
    let mut html = format!("<h1 id=\"title\">{title}</h1>\n<section>\n");
    let mut clips = timing
        .into_iter()
        .flat_map(|t| t.clips.iter())
        .enumerate()
        .peekable();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        html.push_str("<p>");
        let mut at = 0;
        while let Some((id, &[p, offset, len, ..])) = clips.next_if(|(_, clip)| clip[0] == index) {
            debug_assert_eq!(p, index);
            html.push_str(&xml(&paragraph[at..offset]));
            html.push_str(&format!(
                "<span id=\"s{id}\">{}</span>",
                xml(&paragraph[offset..offset + len]),
            ));
            at = offset + len;
        }
        html.push_str(&xml(&paragraph[at..]));
        html.push_str("</p>\n");
    }
    html.push_str("</section>\n");
    html.push_str(credits);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"zh-Hans\"><head><title>{title}</title></head>\
<body>{html}</body></html>"
    )
}

fn overlay(timing: Option<&Timing>) -> String {
    let mut body = String::new();
    if let Some(timing) = timing {
        for (id, &[_, _, _, start, end]) in timing.clips.iter().enumerate() {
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
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<smil xmlns=\"http://www.w3.org/ns/SMIL\" version=\"3.0\"><body>{body}</body></smil>"
    )
}

pub fn build(
    episode: &Episode,
    transcript: &Transcript,
    audio: Option<(&[u8], usize)>,
    timing: Option<&Timing>,
) -> ZipResult<Vec<u8>> {
    let title = xml(&episode.title);
    let author = xml(&transcript.author);
    let source = xml(&episode.url());
    let identifier = xml(&episode.path);
    let modified = &transcript.modified;
    let duration_meta = audio.map_or_else(String::new, |(mp3_bytes, duration)| {
        let fallback_ms = if duration > 0 {
            duration
        } else {
            crate::audio::mp3_duration_ms(mp3_bytes) as usize
        };
        let duration = timing.map_or(fallback_ms, |t| {
            t.clips
                .iter()
                .map(|[_, _, _, start, end]| end - start)
                .sum()
        });
        format!(
            "<meta property=\"media:duration\">{duration}ms</meta>\
             <meta property=\"media:duration\" refines=\"#sync\">{duration}ms</meta>"
        )
    });
    let assets = if audio.is_some() {
        "<item id=\"audio\" href=\"episode.mp3\" media-type=\"audio/mpeg\"/>\n\
         <item id=\"sync\" href=\"episode.smil\" media-type=\"application/smil+xml\"/>\n"
    } else {
        ""
    };
    let overlay_ref = if audio.is_some() {
        " media-overlay=\"sync\""
    } else {
        ""
    };
    let audio_credit = transcript
        .audio_url
        .as_deref()
        .filter(|_| audio.is_some())
        .map_or_else(String::new, |url| {
            format!(" · <a href=\"{}\">Original recording</a>", xml(url))
        });
    let credits = format!(
        "<footer xml:lang=\"en\"><p>{author} · <a href=\"{ABOUT}\">慢速中文 Slow Chinese</a><br/>\
         <a href=\"{source}\">Original transcript</a>{audio_credit} · \
         <a href=\"{LICENSE}\">CC BY-NC-ND 4.0</a></p></footer>"
    );
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\" xml:lang=\"zh-Hans\">\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
<dc:identifier id=\"id\">{EPUB_ID_PREFIX}{identifier}</dc:identifier><dc:title>{title}</dc:title>\
<dc:creator>{author}</dc:creator><dc:publisher>慢速中文 Slow Chinese</dc:publisher>\
<dc:language>zh-Hans</dc:language><dc:source>{source}</dc:source>\
<dc:rights>CC BY-NC-ND 4.0 ({LICENSE})</dc:rights>\
<meta property=\"dcterms:modified\">{modified}</meta>{duration_meta}</metadata>\
<manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\
<item id=\"episode\" href=\"episode.xhtml\" media-type=\"application/xhtml+xml\"{overlay_ref}/>{assets}\
</manifest><spine><itemref idref=\"episode\"/></spine></package>"
    );
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"zh-Hans\">\
<head><title>{title}</title></head><body><nav epub:type=\"toc\"><ol>\
<li><a href=\"episode.xhtml\">{title}</a></li></ol></nav></body></html>"
    );
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    let mut put = |name: &str, body: &str| -> ZipResult<()> {
        zip.start_file(name, deflated)?;
        zip.write_all(body.as_bytes())?;
        Ok(())
    };
    put(
        "META-INF/container.xml",
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
<rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\
</rootfiles></container>",
    )?;
    put("OEBPS/content.opf", &opf)?;
    put("OEBPS/nav.xhtml", &nav)?;
    put(
        "OEBPS/episode.xhtml",
        &chapter(&title, &transcript.paragraphs, timing, &credits),
    )?;
    if let Some((audio, _)) = audio {
        put("OEBPS/episode.smil", &overlay(timing))?;
        zip.start_file("OEBPS/episode.mp3", stored)?;
        zip.write_all(audio)?;
    }
    Ok(zip.finish()?.into_inner())
}

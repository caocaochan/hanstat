//! EPUBs that are comics: nearly every page is one picture.

use crate::info::{Info, language};

pub struct Comic {
    /// Pictures by their name in the file, in reading order.
    pub pages: Vec<String>,
    pub info: Info,
}

/// Letters a page may have besides its picture, for a page number or title.
const FEW_LETTERS: usize = 40;

/// `None` when it is a book, or cannot be read. `file` gives a file by name.
pub fn read(mut file: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Comic> {
    let mut text = |name: &str| Some(String::from_utf8_lossy(&file(name)?).into_owned());
    let container = text("META-INF/container.xml")?;
    let container = roxmltree::Document::parse(&container).ok()?;
    let opf_name = container
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")?
        .attribute("full-path")?
        .to_owned();
    let opf = text(&opf_name)?;
    let opf = roxmltree::Document::parse(&opf).ok()?;
    let first = |name: &str| opf.descendants().find(|n| n.tag_name().name() == name);
    let spine = first("spine")?;
    let manifest: std::collections::HashMap<_, _> = first("manifest")?
        .children()
        .filter_map(|n| Some((n.attribute("id")?, n)))
        .collect();

    let mut pages: Vec<String> = Vec::new();
    let mut documents = 0;
    let mut pictures = 0;
    for item in spine.children().filter_map(|n| n.attribute("idref")) {
        let Some(item) = manifest.get(item) else {
            continue;
        };
        let name = resolve(&opf_name, item.attribute("href")?);
        documents += 1;
        if item
            .attribute("media-type")
            .is_some_and(|t| t.starts_with("image/") && t != "image/svg+xml")
        {
            pictures += 1;
            pages.push(name);
            continue;
        }
        let Some(document) = text(&name) else {
            continue;
        };
        let (found, letters) = scan(&document);
        if !found.is_empty() && letters <= FEW_LETTERS {
            pictures += 1;
        }
        for picture in found {
            let picture = resolve(&name, &picture);
            if pages.last() != Some(&picture) {
                pages.push(picture);
            }
        }
    }
    // A few pages of text, such as the imprint, are normal.
    if documents < 4 || pictures * 10 < documents * 9 {
        return None;
    }
    let field = |name: &str| {
        first(name)
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
    };
    let series = hanstat_reading_core::series::from_opf(&opf);
    Some(Comic {
        pages,
        info: Info {
            title: field("title").map(str::to_owned),
            author: field("creator").map(str::to_owned),
            number: series.as_ref().map(|s| s.index.to_string()),
            series: series.map(|s| s.name),
            volume: None,
            lang: field("language").and_then(language),
            right_to_left: spine.attribute("page-progression-direction") == Some("rtl"),
        },
    })
}

/// The pictures of a page and how many letters it has. XHTML pages with
/// named entities are not XML without their DTD, so this does not parse them.
fn scan(document: &str) -> (Vec<String>, usize) {
    let body = document.find("<body").map_or(document, |i| &document[i..]);
    let mut pictures = Vec::new();
    let mut letters = 0;
    let mut rest = body;
    while let Some(open) = rest.find('<') {
        letters += rest[..open].chars().filter(|c| c.is_alphanumeric()).count();
        rest = &rest[open + 1..];
        // Neither is text of the page.
        for (tag, end) in [("!--", "-->"), ("style", "</style"), ("script", "</script")] {
            if rest.starts_with(tag) {
                rest = rest.find(end).map_or("", |i| &rest[i..]);
            }
        }
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        let source = match name.rsplit(':').next().unwrap_or_default() {
            "img" => attribute(tag, "src"),
            "image" => attribute(tag, "href"),
            _ => None,
        };
        if let Some(source) = source.filter(|s| !s.starts_with("data:")) {
            pictures.push(source);
        }
    }
    (pictures, letters)
}

/// `name="…"` in a tag, with or without a prefix such as `xlink:`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before = tag[..at].chars().next_back()?;
        let value = tag[from..].trim_start().strip_prefix('=');
        let Some(value) = value.map(str::trim_start) else {
            continue;
        };
        if !before.is_whitespace() && before != ':' {
            continue;
        }
        let quote = value.chars().next().filter(|q| matches!(q, '"' | '\''))?;
        let value = &value[1..];
        return Some(value[..value.find(quote)?].replace("&amp;", "&"));
    }
    None
}

/// A link inside the file, from the file it is in.
fn resolve(from: &str, link: &str) -> String {
    let link = link.split(['#', '?']).next().unwrap_or_default();
    let link = percent_decode(link);
    let mut path: Vec<&str> = match link.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => from.split('/').collect(),
    };
    path.pop();
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            part => path.push(part),
        }
    }
    path.join("/")
}

fn percent_decode(link: &str) -> String {
    let bytes = link.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|_| bytes[i] == b'%')
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_pictures() {
        assert_eq!(
            resolve("OPS/text/p1.xhtml", "../img/a%20b.jpg#x"),
            "OPS/img/a b.jpg"
        );
        assert_eq!(resolve("p.xhtml", "../../../etc/x"), "etc/x");
        assert_eq!(resolve("a/b", "100%.jpg"), "a/100%.jpg");
        let (pictures, letters) = scan(
            r#"<html><head><title>Not counted</title></head><body class="x">
            <!-- <img src="no.jpg"> --><style>p { color: red }</style>
            <svg:svg><image width="1" xlink:href="a.jpg"/></svg:svg>
            <img alt='src' data-src="wrong" src='b.png'/>&nbsp;12</body></html>"#,
        );
        assert_eq!(pictures, ["a.jpg", "b.png"]);
        assert!(letters <= FEW_LETTERS);
    }
}

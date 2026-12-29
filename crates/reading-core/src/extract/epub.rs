//! EPUB 2/3 loading: container → OPF → spine order, with TOC labels.

use super::html;
use super::{Book, LanguageChoice, Section, SectionKind};
use crate::lang::Lang;
use encoding_rs::Encoding;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

struct Zip {
    ar: zip::ZipArchive<Cursor<Vec<u8>>>,
    names: Vec<String>,
}

fn read_entry(ar: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<Vec<u8>> {
    let mut f = ar.by_name(name).ok()?;
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

impl Zip {
    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        if let Some(v) = read_entry(&mut self.ar, name) {
            return Some(v);
        }
        // Some EPUBs reference files with the wrong case.
        let real = self
            .names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(name))?
            .clone();
        read_entry(&mut self.ar, &real)
    }
}

/// Decode an XML/HTML document: BOM, then XML declaration / meta charset, else UTF-8.
pub fn decode_markup(bytes: &[u8]) -> (String, bool) {
    if let Some((enc, n)) = Encoding::for_bom(bytes) {
        let (s, e) = enc.decode_without_bom_handling(&bytes[n..]);
        return (s.into_owned(), e);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let label = ["encoding=", "charset="].iter().find_map(|k| {
        let i = head.find(k)? + k.len();
        let rest = head[i..].trim_start_matches(['"', '\'', ' ']);
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        Some(rest[..end].to_owned())
    });
    let enc = label
        .and_then(|l| Encoding::for_label(l.as_bytes()))
        // A UTF-16 label on a BOM-less ASCII-compatible stream is a lie; HTML spec says use UTF-8.
        .filter(|e| *e != encoding_rs::UTF_16LE && *e != encoding_rs::UTF_16BE)
        .unwrap_or(encoding_rs::UTF_8);
    let (s, e) = enc.decode_without_bom_handling(bytes);
    (s.into_owned(), e)
}

fn dir_of(path: &str) -> &str {
    path.rfind('/').map(|i| &path[..=i]).unwrap_or("")
}

/// Resolve an href relative to a base directory inside the ZIP.
fn resolve(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_encoding::percent_decode_str(href).decode_utf8_lossy();
    let joined = if let Some(abs) = href.strip_prefix('/') {
        abs.to_owned()
    } else {
        format!("{base_dir}{href}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn xml_opts<'a>() -> roxmltree::ParsingOptions<'a> {
    roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    }
}

struct Item {
    href: String,
    media_type: String,
    properties: String,
}

/// The EPUB's zip, its directory read.
fn open_zip(bytes: Vec<u8>) -> Result<Zip, String> {
    let ar = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Not a valid EPUB/ZIP: {e}"))?;
    let names: Vec<String> = ar
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .collect();
    Ok(Zip { ar, names })
}

/// The package document: its path in the zip (container.xml's rootfile,
/// else the first `.opf`) and its text.
fn package_document(z: &mut Zip) -> Result<(String, String), String> {
    let opf_path = z
        .read("META-INF/container.xml")
        .and_then(|b| {
            let (s, _) = decode_markup(&b);
            let doc = roxmltree::Document::parse_with_options(&s, xml_opts()).ok()?;
            let p = doc
                .descendants()
                .filter(|n| n.tag_name().name() == "rootfile")
                .find(|n| {
                    n.attribute("media-type")
                        .is_none_or(|m| m == "application/oebps-package+xml")
                })?
                .attribute("full-path")?
                .to_owned();
            Some(p)
        })
        .or_else(|| {
            z.names
                .iter()
                .find(|n| n.to_ascii_lowercase().ends_with(".opf"))
                .cloned()
        })
        .ok_or("No OPF package document found (META-INF/container.xml missing or broken).")?;
    let opf_bytes = z
        .read(&opf_path)
        .ok_or_else(|| format!("Package document {opf_path} missing from archive."))?;
    let (opf_src, _) = decode_markup(&opf_bytes);
    Ok((opf_path, opf_src))
}

/// The texts of a `<metadata>` element (`title`, `language`), trimmed, in
/// order (an element with no text as "").
fn metadata<'a>(opf: &'a roxmltree::Document, name: &'a str) -> impl Iterator<Item = &'a str> {
    opf.descendants()
        .filter(move |n| {
            n.tag_name().name() == name && n.ancestors().any(|a| a.tag_name().name() == "metadata")
        })
        .map(|n| n.text().unwrap_or("").trim())
}

/// The manifest's items by id, their hrefs resolved.
fn manifest_of(opf: &roxmltree::Document, opf_dir: &str) -> HashMap<String, Item> {
    let mut manifest: HashMap<String, Item> = HashMap::new();
    for n in opf.descendants().filter(|n| n.tag_name().name() == "item") {
        if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
            manifest.insert(
                id.to_owned(),
                Item {
                    href: resolve(opf_dir, href),
                    media_type: n.attribute("media-type").unwrap_or("").to_owned(),
                    properties: n.attribute("properties").unwrap_or("").to_owned(),
                },
            );
        }
    }
    manifest
}

/// The spine: (idref, linear) in reading order.
fn spine_of(spine_node: Option<roxmltree::Node>) -> Vec<(String, bool)> {
    spine_node
        .map(|s| {
            s.children()
                .filter(|n| n.tag_name().name() == "itemref")
                .filter_map(|n| {
                    Some((
                        n.attribute("idref")?.to_owned(),
                        n.attribute("linear") != Some("no"),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What is needed of a book before full analysis: its title, language,
/// optional regional BCP 47 locale tag, and cover.
#[derive(Debug, Default)]
pub struct Package {
    pub title: Option<String>,
    pub lang: Lang,
    pub locale: Option<String>,
    /// The cover image as stored in the book.
    pub cover: Option<Vec<u8>>,
}

/// Read an EPUB's [`Package`]: its package document, the cover image, and
/// enough leading spine documents to verify its language.
pub fn package(bytes: Vec<u8>) -> Result<Package, String> {
    let mut z = open_zip(bytes)?;
    let (opf_path, opf_src) = package_document(&mut z)?;
    let opf = roxmltree::Document::parse_with_options(&opf_src, xml_opts())
        .map_err(|e| format!("Cannot parse {opf_path}: {e}"))?;
    let opf_dir = dir_of(&opf_path).to_owned();
    let manifest = manifest_of(&opf, &opf_dir);
    let spine = spine_of(opf.descendants().find(|n| n.tag_name().name() == "spine"));
    let (lang, locale) = try_detect_lang_and_locale(
        metadata(&opf, "language"),
        spine
            .iter()
            .filter_map(|(id, _)| manifest.get(id))
            .filter_map(|i| z.read(&i.href))
            .map(|b| decode_markup(&b).0),
    )?;
    Ok(Package {
        title: first_title(&opf),
        lang,
        locale,
        cover: find_cover(&mut z, &opf, &manifest, &spine, &opf_dir),
    })
}

/// The first `<dc:title>`, unless it is empty.
fn first_title(opf: &roxmltree::Document) -> Option<String> {
    metadata(opf, "title")
        .next()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// The language of a book with these `dc:language` tags.
///
/// - An explicit CJK tag (`ko`, `zh`, `ja`) decides immediately (Korean first,
///   matching prior behaviour for bilingual metadata).
/// - A Latin tag (`en`, `de`, `fr`) is checked against the sampled body text so
///   CJK EPUBs emitted with a tool's default `<dc:language>en</dc:language>` are
///   still detected as Chinese/Korean/Japanese.
/// - With no recognized tag (`und`, empty, etc.), the text itself decides via
///   [`script_lang`].
pub fn detect_lang<'a>(
    tags: impl IntoIterator<Item = &'a str>,
    docs: impl IntoIterator<Item = String>,
) -> Lang {
    try_detect_lang_and_locale(tags, docs).map_or(Lang::Zh, |(l, _)| l)
}

fn is_undetermined_tag(tag: &str) -> bool {
    let primary = tag.split(['-', '_']).next().unwrap_or("");
    primary.is_empty()
        || primary.eq_ignore_ascii_case("und")
        || primary.eq_ignore_ascii_case("mul")
        || primary.eq_ignore_ascii_case("zxx")
        || primary.eq_ignore_ascii_case("mis")
        || primary.eq_ignore_ascii_case("root")
}

/// Detect the book's language and optional BCP 47 locale tag from OPF
/// `<dc:language>` tags and sampled body documents, returning an error for
/// explicitly unsupported language tags (e.g. `ms`, `it`, `pt`) or
/// unsupported Latin-script body text instead of silently treating it as Chinese.
pub fn try_detect_lang_and_locale<'a>(
    tags: impl IntoIterator<Item = &'a str>,
    docs: impl IntoIterator<Item = String>,
) -> Result<(Lang, Option<String>), String> {
    let mut cjk_tagged: Option<(Lang, String)> = None;
    let mut latin_tagged: Option<(Lang, String)> = None;
    let mut unsupported_tag: Option<String> = None;
    for t in tags {
        let trimmed = t.trim();
        match Lang::from_code(trimmed) {
            Some(Lang::Ko) => return Ok((Lang::Ko, Some(trimmed.to_owned()))),
            Some(l) if l.is_cjk() => {
                cjk_tagged.get_or_insert_with(|| (l, trimmed.to_owned()));
            }
            Some(l) => {
                latin_tagged.get_or_insert_with(|| (l, trimmed.to_owned()));
            }
            None if !is_undetermined_tag(trimmed) => {
                unsupported_tag.get_or_insert_with(|| trimmed.to_owned());
            }
            None => {}
        }
    }
    if let Some((l, loc)) = cjk_tagged {
        return Ok((l, Some(loc)));
    }
    if let Some((l, loc)) = latin_tagged {
        // Guard against CJK EPUBs carrying a tool's default `<dc:language>en</dc:language>`.
        let (hangul, kana, cjk, latin, _) = sample_scripts(docs, 4000);
        if cjk >= 20 && cjk * 5 >= (cjk + latin) {
            let detected = cjk_lang_from_counts(hangul, kana, cjk);
            return Ok((detected, None));
        }
        return Ok((l, Some(loc)));
    }
    if let Some(tag) = unsupported_tag {
        // Still guard against mistagged CJK EPUBs, otherwise honour the explicit unsupported tag
        // (e.g. `<dc:language>ms</dc:language>` for Malay).
        let (hangul, kana, cjk, latin, _) = sample_scripts(docs, 4000);
        if cjk >= 20 && cjk * 5 >= (cjk + latin) {
            return Ok((cjk_lang_from_counts(hangul, kana, cjk), None));
        }
        let primary = tag.split(['-', '_']).next().unwrap_or(&tag);
        let hint = if primary.eq_ignore_ascii_case("ms")
            || primary.eq_ignore_ascii_case("msa")
            || primary.eq_ignore_ascii_case("may")
            || primary.eq_ignore_ascii_case("zsm")
        {
            format!("Malay ({tag})")
        } else {
            tag
        };
        return Err(format!(
            "Unsupported book language: {hint}. Choose a supported language manually to open it anyway."
        ));
    }
    Ok((try_script_lang(docs)?, None))
}

/// Strip XML/HTML tags and `<head>`/`<style>`/`<script>` blocks when sampling
/// raw XHTML spine documents for language detection.
fn append_visible_text(src: &str, out: &mut String, max_chars: usize) {
    if !src.contains('<') {
        for c in src.chars().take(max_chars.saturating_sub(out.len())) {
            out.push(c);
        }
        return;
    }
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut skip_tag: Option<&'static [u8]> = None;
    while i < bytes.len() && out.len() < max_chars {
        if bytes[i] == b'<' {
            let end = src[i..].find('>').map_or(bytes.len(), |k| i + k + 1);
            let inner = src[i + 1..end.saturating_sub(1)].trim();
            if let Some(close) = skip_tag {
                if let Some(rest) = inner.strip_prefix('/')
                    && rest.len() >= close.len()
                    && rest.as_bytes()[..close.len()].eq_ignore_ascii_case(close)
                {
                    skip_tag = None;
                }
            } else if !inner.starts_with(['/', '!', '?']) {
                let name = inner
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");
                if name.eq_ignore_ascii_case("head") {
                    skip_tag = Some(b"head");
                } else if name.eq_ignore_ascii_case("style") {
                    skip_tag = Some(b"style");
                } else if name.eq_ignore_ascii_case("script") {
                    skip_tag = Some(b"script");
                }
            }
            if skip_tag.is_none() && !out.ends_with(' ') {
                out.push(' ');
            }
            i = end;
        } else {
            let next = src[i..].find('<').map_or(bytes.len(), |k| i + k);
            if skip_tag.is_none() {
                let chunk = &src[i..next];
                let remaining = max_chars.saturating_sub(out.len());
                if chunk.len() <= remaining {
                    out.push_str(chunk);
                } else {
                    for c in chunk.chars() {
                        if out.len() + c.len_utf8() > max_chars {
                            break;
                        }
                        out.push(c);
                    }
                }
            }
            i = next;
        }
    }
}

fn cjk_lang_from_counts(hangul: usize, kana: usize, cjk: usize) -> Lang {
    if cjk < 3 {
        Lang::Zh
    } else if hangul * 2 > cjk {
        Lang::Ko
    } else if kana * 20 >= cjk {
        Lang::Ja
    } else {
        Lang::Zh
    }
}

fn sample_scripts(
    docs: impl IntoIterator<Item = String>,
    latin_cap: usize,
) -> (usize, usize, usize, usize, String) {
    use unicode_normalization::UnicodeNormalization;
    use unicode_script::{Script, UnicodeScript};
    let (mut hangul, mut kana, mut cjk, mut latin) = (0usize, 0usize, 0usize, 0usize);
    let mut sample = String::new();
    for text in docs.into_iter().take(20) {
        let mut visible = String::new();
        append_visible_text(&text, &mut visible, 12_000);
        for c in visible.nfc() {
            if crate::chars::is_hangul_syllable(c) {
                hangul += 1;
                cjk += 1;
            } else if crate::chars::is_kana(c) {
                kana += 1;
                cjk += 1;
            } else if crate::chars::is_han(c) {
                cjk += 1;
            } else if c.script() == Script::Latin {
                latin += 1;
            }
        }
        if sample.len() < 16_000 {
            if !sample.is_empty() {
                sample.push('\n');
            }
            let take = 16_000 - sample.len();
            if visible.len() <= take {
                sample.push_str(&visible);
            } else {
                for c in visible.chars() {
                    if sample.len() + c.len_utf8() > 16_000 {
                        break;
                    }
                    sample.push(c);
                }
            }
        }
        if cjk >= 2000 || (cjk == 0 && latin >= latin_cap) {
            break;
        }
    }
    (hangul, kana, cjk, latin, sample)
}

/// The language the scripts of `docs` say: CJK rules when CJK letters are
/// present (Hangul > 50% → Ko, kana ≥ 5% → Ja, else Zh), or Latin language
/// identification (En / De / Fr / Es / Id) when Latin letters dominate.
pub fn script_lang(docs: impl IntoIterator<Item = String>) -> Lang {
    try_script_lang(docs).unwrap_or(Lang::Zh)
}

/// Like [`script_lang`], but returns an error for clearly unsupported
/// Latin-script text (such as Malay, Italian, Portuguese, or Dutch) instead of
/// silently falling back to Chinese.
pub fn try_script_lang(docs: impl IntoIterator<Item = String>) -> Result<Lang, String> {
    let (hangul, kana, cjk, latin, sample) = sample_scripts(docs, 4000);
    if cjk >= 3 && cjk * 4 >= latin {
        return Ok(cjk_lang_from_counts(hangul, kana, cjk));
    }
    if latin >= 20 {
        match super::latin_detect::detect_latin_lang_detailed(&sample) {
            super::latin_detect::LatinDetect::Supported(l) => return Ok(l),
            super::latin_detect::LatinDetect::Unsupported(Some(hint)) => {
                return Err(format!(
                    "Unsupported book language ({hint}). Choose a supported language manually to open it anyway."
                ));
            }
            super::latin_detect::LatinDetect::Unsupported(None) => {
                return Err(
                    "Unsupported Latin-script language. Supported languages: Chinese, Korean, Japanese, English, German, French, Spanish, Indonesian. Choose a language manually to open it anyway."
                        .into(),
                );
            }
            super::latin_detect::LatinDetect::TooShort => {}
        }
    }
    Ok(cjk_lang_from_counts(hangul, kana, cjk))
}

pub fn load(bytes: Vec<u8>) -> Result<Book, String> {
    load_for_language(bytes, LanguageChoice::Auto)
}

pub fn load_for_language(bytes: Vec<u8>, language: LanguageChoice) -> Result<Book, String> {
    let mut z = open_zip(bytes)?;
    let mut notes = Vec::new();

    check_drm(&mut z)?;

    // container.xml → OPF path.
    let (opf_path, opf_src) = package_document(&mut z)?;
    let opf = roxmltree::Document::parse_with_options(&opf_src, xml_opts())
        .map_err(|e| format!("Cannot parse {opf_path}: {e}"))?;
    let opf_dir = dir_of(&opf_path).to_owned();

    let title = first_title(&opf);

    let manifest = manifest_of(&opf, &opf_dir);
    let spine_node = opf.descendants().find(|n| n.tag_name().name() == "spine");
    let spine = spine_of(spine_node);
    if spine.is_empty() {
        return Err("EPUB spine is empty; nothing to read.".into());
    }

    // TOC labels: NCX (EPUB2) first, then EPUB3 nav.
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut toc_texts: HashSet<String> = HashSet::new();
    if let Some(ncx) = spine_node
        .and_then(|s| s.attribute("toc"))
        .and_then(|id| manifest.get(id))
    {
        let ncx_href = ncx.href.clone();
        if let Some(b) = z.read(&ncx_href) {
            let (s, _) = decode_markup(&b);
            if let Ok(doc) = roxmltree::Document::parse_with_options(&s, xml_opts()) {
                let base = dir_of(&ncx_href).to_owned();
                for np in doc
                    .descendants()
                    .filter(|n| n.tag_name().name() == "navPoint")
                {
                    let label = np
                        .children()
                        .find(|c| c.tag_name().name() == "navLabel")
                        .and_then(|l| l.descendants().find(|c| c.tag_name().name() == "text"))
                        .and_then(|t| t.text())
                        .map(html::collapse);
                    let src = np
                        .children()
                        .find(|c| c.tag_name().name() == "content")
                        .and_then(|c| c.attribute("src"));
                    if let (Some(l), Some(src)) = (label, src)
                        && !l.is_empty()
                    {
                        toc_texts.insert(l.clone());
                        labels.entry(resolve(&base, src)).or_insert(l);
                    }
                }
            }
        }
    }
    let nav_href = manifest
        .values()
        .find(|i| i.properties.split_whitespace().any(|p| p == "nav"))
        .map(|i| i.href.clone());
    if let Some(nav_href) = &nav_href
        && let Some(b) = z.read(nav_href)
    {
        let (s, _) = decode_markup(&b);
        let doc = scraper::Html::parse_document(&s);
        let sel = scraper::Selector::parse("nav a[href]").unwrap();
        let base = dir_of(nav_href).to_owned();
        for a in doc.select(&sel) {
            let l = html::collapse(&a.text().collect::<String>());
            if !l.is_empty() {
                toc_texts.insert(l.clone());
                labels
                    .entry(resolve(&base, a.value().attr("href").unwrap()))
                    .or_insert(l);
            }
        }
    }

    struct SpineItem {
        href: String,
        linear: bool,
        bytes: Vec<u8>,
    }
    let mut spine_items = Vec::new();
    let mut seen = HashSet::new();
    let (mut dupes, mut non_html, mut missing) = (0, 0, 0);
    for (idref, linear) in &spine {
        let Some(item) = manifest.get(idref) else {
            missing += 1;
            continue;
        };
        if !seen.insert(item.href.clone()) {
            dupes += 1;
            continue;
        }
        let is_html = matches!(
            item.media_type.as_str(),
            "application/xhtml+xml" | "text/html"
        ) || item.href.to_ascii_lowercase().ends_with("html")
            || item.href.to_ascii_lowercase().ends_with(".htm");
        if !is_html {
            non_html += 1;
            continue;
        }
        let Some(b) = z.read(&item.href) else {
            missing += 1;
            continue;
        };
        spine_items.push(SpineItem {
            href: item.href.clone(),
            linear: *linear,
            bytes: b,
        });
    }

    let toc_entries: Vec<(&str, usize)> = toc_texts
        .iter()
        .map(|t| (t.as_str(), t.chars().count()))
        .collect();
    let extracted: Vec<(Section, bool, bool)> = spine_items
        .into_par_iter()
        .map(|item| {
            let (src, _) = decode_markup(&item.bytes);
            let ex = html::extract(&src);
            let is_nav = nav_href.as_deref() == Some(item.href.as_str());
            // A hand-made "Contents" page in the spine: most of its paragraphs are TOC labels.
            let is_toc_page = !is_nav && is_toc_like(&ex.paragraphs, &toc_texts, &toc_entries);
            let is_nonlinear = !(is_nav || is_toc_page) && !item.linear;
            let kind = if is_nav || is_toc_page {
                SectionKind::Nav
            } else if !item.linear {
                SectionKind::NonLinear
            } else {
                SectionKind::Body
            };
            let label = labels
                .get(&item.href)
                .cloned()
                .or(ex.first_heading)
                .or(ex.title)
                .unwrap_or_else(|| {
                    item.href
                        .rsplit('/')
                        .next()
                        .unwrap_or(&item.href)
                        .to_owned()
                });
            let label: String = if label.chars().count() > 60 {
                label.chars().take(59).chain(['…']).collect()
            } else {
                label
            };
            let sec = Section {
                label,
                href: Some(item.href),
                kind,
                paragraphs: ex.paragraphs,
            };
            (sec, is_toc_page, is_nonlinear)
        })
        .collect();
    let mut sections = Vec::with_capacity(extracted.len());
    let (mut nonlinear, mut toc_pages) = (0, 0);
    for (sec, is_toc_page, is_nonlinear) in extracted {
        if is_toc_page {
            toc_pages += 1;
        }
        if is_nonlinear {
            nonlinear += 1;
        }
        sections.push(sec);
    }

    let spine_set: HashSet<&str> = sections.iter().filter_map(|s| s.href.as_deref()).collect();
    let orphan = manifest
        .values()
        .filter(|i| i.media_type == "application/xhtml+xml" && !spine_set.contains(i.href.as_str()))
        .filter(|i| nav_href.as_deref() != Some(i.href.as_str()))
        .count();

    notes.push(format!(
        "EPUB package {opf_path}: {} spine documents read in reading order.",
        sections.len()
    ));
    if sections
        .iter()
        .any(|s| s.kind == SectionKind::Nav && Some(s.href.as_deref()) == Some(nav_href.as_deref()))
    {
        notes.push(
            "The table-of-contents (nav) document is in the spine; excluded by default.".into(),
        );
    }
    if toc_pages > 0 {
        notes.push(format!(
            "{toc_pages} table-of-contents page(s) detected (most lines are chapter titles); excluded by default so titles are not counted twice."
        ));
    }
    if nonlinear > 0 {
        notes.push(format!("{nonlinear} spine documents are marked non-linear (notes/pop-ups); included by default."));
    }
    if dupes > 0 {
        notes.push(format!(
            "{dupes} duplicate spine references skipped (each document is counted once)."
        ));
    }
    if non_html > 0 {
        notes.push(format!(
            "{non_html} non-HTML spine items (e.g. SVG/images) contain no countable text."
        ));
    }
    if missing > 0 {
        notes.push(format!(
            "{missing} spine items reference files missing from the archive."
        ));
    }
    if orphan > 0 {
        notes.push(format!("{orphan} XHTML documents are in the manifest but not in the spine; not counted (not part of reading order)."));
    }

    let cover = find_cover(&mut z, &opf, &manifest, &spine, &opf_dir);
    let languages = metadata(&opf, "language");
    let (lang, locale) = match language {
        LanguageChoice::Auto => try_detect_lang_and_locale(
            languages,
            sections.iter().map(|section| section.paragraphs.join("\n")),
        )?,
        explicit => {
            let detected = try_detect_lang_and_locale(
                languages,
                sections.iter().map(|section| section.paragraphs.join("\n")),
            )
            .ok();
            let loc = detected
                .as_ref()
                .filter(|(l, _)| *l == explicit.resolve(*l))
                .and_then(|(_, loc)| loc.clone());
            (explicit.resolve(Lang::Zh), loc)
        }
    };

    Ok(Book {
        title,
        format: "EPUB",
        lang,
        locale,
        sections,
        notes,
        cover,
    })
}

/// The cover image, found as readers do: the EPUB 3 `cover-image` item, the
/// EPUB 2 `<meta name="cover">` item, the image on the guide's cover page,
/// an image item named "cover", and last the image on the first spine page
/// if that page has next to no text.
fn find_cover(
    z: &mut Zip,
    opf: &roxmltree::Document,
    manifest: &HashMap<String, Item>,
    spine: &[(String, bool)],
    opf_dir: &str,
) -> Option<Vec<u8>> {
    let is_image = |i: &Item| {
        i.media_type.starts_with("image/") && i.media_type != "image/svg+xml" || {
            let h = i.href.to_ascii_lowercase();
            [".jpg", ".jpeg", ".png", ".gif", ".webp"]
                .iter()
                .any(|e| h.ends_with(e))
        }
    };
    let mut hrefs: Vec<String> = Vec::new();
    // EPUB 3.
    hrefs.extend(
        manifest
            .values()
            .filter(|i| i.properties.split_whitespace().any(|p| p == "cover-image"))
            .map(|i| i.href.clone()),
    );
    // EPUB 2: the content is an item id (some books put the href there).
    if let Some(c) = opf
        .descendants()
        .find(|n| n.tag_name().name() == "meta" && n.attribute("name") == Some("cover"))
        .and_then(|n| n.attribute("content"))
    {
        match manifest.get(c) {
            Some(i) => hrefs.push(i.href.clone()),
            None => hrefs.extend(
                manifest
                    .values()
                    .filter(|i| i.href.ends_with(c))
                    .map(|i| i.href.clone()),
            ),
        }
    }
    for href in &hrefs {
        if let Some(i) = manifest.values().find(|i| &i.href == href)
            && is_image(i)
            && let Some(b) = z.read(href)
        {
            return Some(b);
        }
    }
    // A cover page: the guide's, then the first spine document if it is
    // (almost) all picture.
    let guide_page = opf
        .descendants()
        .find(|n| n.tag_name().name() == "reference" && n.attribute("type") == Some("cover"))
        .and_then(|n| n.attribute("href"))
        .map(|h| resolve(opf_dir, h));
    if let Some(page) = guide_page
        && let Some(img) = page_image(z, &page, false)
    {
        return Some(img);
    }
    let named = manifest
        .iter()
        .filter(|(_, i)| is_image(i))
        .find(|(id, i)| {
            id.to_ascii_lowercase().contains("cover")
                || i.href
                    .rsplit('/')
                    .next()
                    .is_some_and(|f| f.to_ascii_lowercase().contains("cover"))
        })
        .map(|(_, i)| i.href.clone());
    if let Some(href) = named
        && let Some(b) = z.read(&href)
    {
        return Some(b);
    }
    let first = spine.first().and_then(|(id, _)| manifest.get(id))?;
    page_image(z, &first.href.clone(), true)
}

/// The first image of an XHTML page (`<img>` or SVG `<image>`). With
/// `picture_only`, only if the page has hardly any text (a cover, not a chapter).
fn page_image(z: &mut Zip, page: &str, picture_only: bool) -> Option<Vec<u8>> {
    let (src, _) = decode_markup(&z.read(page)?);
    let doc = scraper::Html::parse_document(&src);
    if picture_only {
        let body = scraper::Selector::parse("body").unwrap();
        let text: usize = doc
            .select(&body)
            .flat_map(|b| b.text())
            .map(|t| t.chars().filter(|c| !c.is_whitespace()).count())
            .sum();
        if text > 40 {
            return None;
        }
    }
    let sel = scraper::Selector::parse("img, image").unwrap();
    let href = doc.select(&sel).find_map(|e| {
        let v = e.value();
        v.attr("src")
            .or_else(|| v.attr("href"))
            .or_else(|| v.attr("xlink:href"))
            .or_else(|| {
                v.attrs()
                    .find(|(k, _)| k.ends_with("href"))
                    .map(|(_, val)| val)
            })
    })?;
    z.read(&resolve(dir_of(page), href))
}

fn is_toc_like(paras: &[String], toc: &HashSet<String>, toc_entries: &[(&str, usize)]) -> bool {
    if paras.len() < 5 || toc.len() < 5 || paras.len() > toc.len() * 2 + 10 {
        return false;
    }
    let need = (paras.len() * 6).div_ceil(10);
    let mut hits = 0usize;
    for (idx, p) in paras.iter().enumerate() {
        let matched = if toc.contains(p.as_str()) {
            true
        } else {
            let p_len = p.chars().count();
            toc_entries
                .iter()
                .any(|&(t, t_len)| p_len <= t_len + 12 && (p.contains(t) || t.contains(p.as_str())))
        };
        if matched {
            hits += 1;
            if hits >= need {
                return true;
            }
        }
        let remaining = paras.len() - idx - 1;
        if hits + remaining < need {
            return false;
        }
    }
    hits >= need
}

/// Refuse DRM-encrypted content (font obfuscation is fine and common).
fn check_drm(z: &mut Zip) -> Result<(), String> {
    if z.names.iter().any(|n| n == "META-INF/rights.xml")
        && z.names.iter().any(|n| n == "META-INF/encryption.xml")
    {
        return Err(
            "This EPUB is DRM-protected (Adobe ADEPT rights.xml present); its text cannot be read."
                .into(),
        );
    }
    let Some(b) = z.read("META-INF/encryption.xml") else {
        return Ok(());
    };
    let (s, _) = decode_markup(&b);
    let Ok(doc) = roxmltree::Document::parse_with_options(&s, xml_opts()) else {
        return Ok(());
    };
    for ed in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "EncryptedData")
    {
        let alg = ed
            .descendants()
            .find(|n| n.tag_name().name() == "EncryptionMethod")
            .and_then(|n| n.attribute("Algorithm"))
            .unwrap_or("");
        let uri = ed
            .descendants()
            .find(|n| n.tag_name().name() == "CipherReference")
            .and_then(|n| n.attribute("URI"))
            .unwrap_or("")
            .to_ascii_lowercase();
        let font_obfuscation =
            alg == "http://www.idpf.org/2008/embedding" || alg == "http://ns.adobe.com/pdf/enc#RC";
        if !font_obfuscation && (uri.ends_with("html") || uri.ends_with(".htm")) {
            return Err(
                "This EPUB's text documents are encrypted (DRM); its text cannot be read.".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_paths() {
        assert_eq!(
            resolve("OEBPS/", "Text/ch%201.xhtml#p1"),
            "OEBPS/Text/ch 1.xhtml"
        );
        assert_eq!(
            resolve("OEBPS/Text/", "../Styles/a.css"),
            "OEBPS/Styles/a.css"
        );
        assert_eq!(resolve("", "/abs.xhtml"), "abs.xhtml");
    }
}

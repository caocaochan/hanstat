//! Export an EPUB copy with the user's chosen cover and edited metadata
//! (title, author, series, volume) embedded in the exported file.
//!
//! The Library's own stored EPUB is never modified — its SHA-256 stays the
//! book's id for reading places, analysis cache, sync and Dropbox.

use crate::picture;
use hanstat_reading_core::epub::{dir_of, resolve, xml_opts};
use hanstat_reading_core::extract::epub::decode_markup;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::ops::Range;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const MAX_XML_BYTES: u64 = 16 * 1024 * 1024;

/// Cover and metadata overrides applied only to the exported EPUB copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EpubExportEdits {
    /// New cover image as JPEG bytes. `None` keeps the EPUB's own cover.
    pub cover_jpeg: Option<Vec<u8>>,
    /// New `<dc:title>`. `None` keeps the EPUB's own title.
    pub title: Option<String>,
    /// New `<dc:creator>`. `Some("")` removes the author; `None` keeps the EPUB's own.
    pub author: Option<String>,
    /// Series override. `None` keeps the EPUB's own series metadata; `Some(None)`
    /// removes it; `Some(Some((name, volume_tenths)))` sets series and optional
    /// volume (in tenths, e.g. `25` → `"2.5"`).
    pub series: Option<Option<(String, Option<u32>)>>,
}

impl EpubExportEdits {
    pub fn is_empty(&self) -> bool {
        self.cover_jpeg.is_none()
            && self.title.is_none()
            && self.author.is_none()
            && self.series.is_none()
    }
}

/// Export `src` to `dest`, embedding `edits` when `src` is an EPUB and `edits`
/// is non-empty; otherwise copies `src` verbatim.
pub fn export_epub(src: &Path, dest: &Path, edits: &EpubExportEdits) -> Result<(), String> {
    if edits.is_empty() || !is_zip_file(src)? {
        std::fs::copy(src, dest)
            .map(|_| ())
            .map_err(|e| format!("Cannot write {}: {e}", dest.display()))?;
        return Ok(());
    }
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    }
    let tmp_name = format!(
        ".{}.{}.export.tmp",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("book.epub"),
        std::process::id()
    );
    let tmp = parent.join(tmp_name);
    let write_res = (|| -> Result<(), String> {
        let out =
            File::create(&tmp).map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
        export_epub_to_writer(src, out, edits)
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(windows)]
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot write {}: {e}", dest.display())
    })
}

/// Export `src` into `out`, applying `edits` if `src` is a valid EPUB with an OPF.
pub fn export_epub_to_writer<W: Write + Seek>(
    src: &Path,
    mut out: W,
    edits: &EpubExportEdits,
) -> Result<(), String> {
    if edits.is_empty() || !is_zip_file(src)? {
        let mut input =
            File::open(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
        std::io::copy(&mut input, &mut out).map_err(|e| format!("Cannot write export: {e}"))?;
        return Ok(());
    }

    let file = File::open(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    let mut archive =
        ZipArchive::new(BufReader::new(file)).map_err(|e| format!("Cannot read EPUB: {e}"))?;

    let names: Vec<String> = archive
        .file_names()
        .filter_map(|n| n.ok().map(|s| s.into_owned()))
        .collect();
    let names_lower: HashMap<String, String> = names
        .iter()
        .map(|n| (n.to_lowercase(), n.clone()))
        .collect();

    let Some(opf_path) = find_opf_path(&mut archive, &names, &names_lower) else {
        // Not a standard EPUB package: fall back to a verbatim copy.
        drop(archive);
        let mut input =
            File::open(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
        std::io::copy(&mut input, &mut out).map_err(|e| format!("Cannot write export: {e}"))?;
        return Ok(());
    };

    let opf_raw = read_entry_capped(&mut archive, &opf_path, MAX_XML_BYTES)
        .ok_or_else(|| "Cannot read EPUB package document".to_owned())?;
    let (mut opf_src, _) = decode_markup(&opf_raw);
    opf_src = normalize_xml_utf8_decl(&opf_src);

    let plan = build_patch_plan(
        &mut archive,
        &names,
        &names_lower,
        &opf_path,
        &opf_src,
        edits,
    )?;

    let mut writer = ZipWriter::new(out);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // OCF 3.3: `mimetype` must be the first ZIP entry, stored uncompressed.
    let mimetype_bytes = names_lower
        .get("mimetype")
        .and_then(|actual| read_entry_capped(&mut archive, actual, 1024))
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| b"application/epub+zip".to_vec());
    writer
        .start_file("mimetype", stored)
        .map_err(|e| format!("Cannot write EPUB mimetype: {e}"))?;
    writer
        .write_all(&mimetype_bytes)
        .map_err(|e| format!("Cannot write EPUB mimetype: {e}"))?;

    let mut cover_written = false;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Cannot read EPUB entry: {e}"))?;
        let name: String = entry
            .name()
            .map_err(|e| format!("Cannot read EPUB entry name: {e}"))?
            .into_owned();
        if name.eq_ignore_ascii_case("mimetype") {
            continue;
        }
        if plan.remove_entries.contains(&name) {
            continue;
        }
        if name == opf_path {
            drop(entry);
            writer
                .start_file(&name, deflated)
                .map_err(|e| format!("Cannot write OPF: {e}"))?;
            writer
                .write_all(plan.new_opf.as_bytes())
                .map_err(|e| format!("Cannot write OPF: {e}"))?;
        } else if let Some((cover_path, cover_bytes)) = &plan.cover_entry
            && name == *cover_path
        {
            drop(entry);
            writer
                .start_file(&name, stored)
                .map_err(|e| format!("Cannot write cover: {e}"))?;
            writer
                .write_all(cover_bytes)
                .map_err(|e| format!("Cannot write cover: {e}"))?;
            cover_written = true;
        } else if let Some(updated_xhtml) = plan.updated_xhtmls.get(&name) {
            drop(entry);
            writer
                .start_file(&name, deflated)
                .map_err(|e| format!("Cannot write cover page: {e}"))?;
            writer
                .write_all(updated_xhtml.as_bytes())
                .map_err(|e| format!("Cannot write cover page: {e}"))?;
        } else {
            writer
                .raw_copy_file(entry)
                .map_err(|e| format!("Cannot copy EPUB entry {name}: {e}"))?;
        }
    }

    if let Some((cover_path, cover_bytes)) = &plan.cover_entry
        && !cover_written
    {
        writer
            .start_file(cover_path, stored)
            .map_err(|e| format!("Cannot add cover: {e}"))?;
        writer
            .write_all(cover_bytes)
            .map_err(|e| format!("Cannot add cover: {e}"))?;
    }

    writer
        .finish()
        .map_err(|e| format!("Cannot finish EPUB: {e}"))?;
    Ok(())
}

struct PatchPlan {
    new_opf: String,
    cover_entry: Option<(String, Vec<u8>)>,
    updated_xhtmls: HashMap<String, String>,
    remove_entries: HashSet<String>,
}

struct ManifestItem {
    id: String,
    href: String,
    zip_path: String,
    media_type: String,
    properties: String,
    range: Range<usize>,
}

fn is_zip_file(path: &Path) -> Result<bool, String> {
    let mut f = File::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mut magic = [0u8; 4];
    Ok(f.read_exact(&mut magic).is_ok() && magic == *b"PK\x03\x04")
}

fn read_entry_capped<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Option<Vec<u8>> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > limit {
        return None;
    }
    let mut buf = Vec::new();
    entry.take(limit + 1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 <= limit).then_some(buf)
}

fn find_opf_path<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    names: &[String],
    names_lower: &HashMap<String, String>,
) -> Option<String> {
    let container_name = names_lower.get("meta-inf/container.xml")?;
    let from_container = read_entry_capped(archive, container_name, MAX_XML_BYTES).and_then(|b| {
        let (s, _) = decode_markup(&b);
        let doc = roxmltree::Document::parse_with_options(&s, xml_opts()).ok()?;
        let raw = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "rootfile")
            .find(|n| {
                n.attribute("media-type")
                    .is_none_or(|m| m == "application/oebps-package+xml")
            })?
            .attribute("full-path")?
            .trim();
        let resolved = resolve("", raw);
        names_lower
            .get(&resolved.to_lowercase())
            .or_else(|| names_lower.get(&raw.to_lowercase()))
            .cloned()
    });
    from_container.or_else(|| {
        names
            .iter()
            .find(|n| n.to_ascii_lowercase().ends_with(".opf"))
            .cloned()
    })
}

fn normalize_xml_utf8_decl(src: &str) -> String {
    let trimmed = src.trim_start_matches('\u{feff}');
    if let Some(rest) = trimmed.strip_prefix("<?xml")
        && let Some(end) = rest.find("?>")
    {
        let decl = &rest[..end];
        if decl.to_ascii_lowercase().contains("utf-16") {
            let fixed = replace_encoding_attr(decl, "UTF-8");
            return format!("<?xml{fixed}{}", &rest[end..]);
        }
    }
    trimmed.to_owned()
}

fn replace_encoding_attr(decl: &str, new_enc: &str) -> String {
    let lower = decl.to_ascii_lowercase();
    let Some(pos) = lower.find("encoding") else {
        return decl.to_owned();
    };
    let after = &decl[pos + "encoding".len()..];
    let Some(eq) = after.find('=') else {
        return decl.to_owned();
    };
    let val_part = &after[eq + 1..];
    let trimmed = val_part.trim_start();
    let Some(quote) = trimmed.bytes().next().filter(|&b| b == b'"' || b == b'\'') else {
        return decl.to_owned();
    };
    let q_offset = val_part.len() - trimmed.len();
    let rest = &trimmed[1..];
    let Some(close) = rest.find(quote as char) else {
        return decl.to_owned();
    };
    let start = pos + "encoding".len() + eq + 1 + q_offset + 1;
    let end = start + close;
    format!("{}{new_enc}{}", &decl[..start], &decl[end..])
}

fn build_patch_plan<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    names: &[String],
    names_lower: &HashMap<String, String>,
    opf_path: &str,
    opf_src: &str,
    edits: &EpubExportEdits,
) -> Result<PatchPlan, String> {
    let doc = roxmltree::Document::parse_with_options(opf_src, xml_opts())
        .map_err(|e| format!("Cannot parse EPUB package document: {e}"))?;

    let package = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "package")
        .ok_or_else(|| "EPUB package document has no <package> element".to_owned())?;
    let is_epub3 = package
        .attribute("version")
        .is_some_and(|v| v.trim().starts_with('3'));

    let metadata = package
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "metadata")
        .ok_or_else(|| "EPUB package document has no <metadata> element".to_owned())?;
    let manifest = package
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "manifest")
        .ok_or_else(|| "EPUB package document has no <manifest> element".to_owned())?;

    let opf_prefix = element_prefix(opf_src, metadata.range());
    let (dc_prefix, dc_needs_xmlns) = detect_dc_prefix(metadata);

    let opf_dir = dir_of(opf_path);
    let mut manifest_items = Vec::new();
    let mut manifest_ids = HashSet::new();
    for item in manifest
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
    {
        let Some(id) = item.attribute("id") else {
            continue;
        };
        let Some(href) = item.attribute("href") else {
            continue;
        };
        manifest_ids.insert(id.to_owned());
        let resolved = resolve(opf_dir, href);
        let zip_path = names_lower
            .get(&resolved.to_lowercase())
            .cloned()
            .unwrap_or(resolved);
        manifest_items.push(ManifestItem {
            id: id.to_owned(),
            href: href.to_owned(),
            zip_path,
            media_type: item.attribute("media-type").unwrap_or("").to_owned(),
            properties: item.attribute("properties").unwrap_or("").to_owned(),
            range: item.range(),
        });
    }
    let mut all_ids = manifest_ids.clone();
    for node in doc.descendants().filter(|n| n.is_element()) {
        if let Some(id) = node.attribute("id") {
            all_ids.insert(id.to_owned());
        }
    }

    let mut range_edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut metadata_append = String::new();
    let mut manifest_append = String::new();
    let mut cover_entry: Option<(String, Vec<u8>)> = None;
    let mut updated_xhtmls: HashMap<String, String> = HashMap::new();
    let mut remove_entries: HashSet<String> = HashSet::new();

    // --- 1. Cover ---
    if let Some(cover_jpeg) = &edits.cover_jpeg {
        let cover_dims = picture::size(cover_jpeg).ok();
        let meta_cover_nodes: Vec<roxmltree::Node<'_, '_>> = metadata
            .children()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().name() == "meta"
                    && n.attribute("name") == Some("cover")
            })
            .collect();
        let meta_cover_id = meta_cover_nodes
            .iter()
            .find_map(|n| n.attribute("content"))
            .map(str::to_owned);

        let cover_pages = find_cover_pages(&package, &manifest_items, names_lower, opf_dir);
        let existing_idx = find_existing_cover_item(
            archive,
            &manifest_items,
            meta_cover_id.as_deref(),
            &cover_pages,
            names_lower,
        );

        let chosen_cover_id: String;
        let old_cover_zip: Option<String>;
        let new_cover_zip: String;

        if let Some(idx) = existing_idx {
            let item = &manifest_items[idx];
            chosen_cover_id = item.id.clone();
            old_cover_zip = Some(item.zip_path.clone());
            let is_jpg = is_jpeg_path(&item.zip_path);
            let target_zip = if is_jpg {
                item.zip_path.clone()
            } else {
                pick_new_cover_zip(dir_of(&item.zip_path), &item.zip_path, names_lower)
            };
            let new_href = if is_jpg {
                item.href.clone()
            } else {
                relative_href(opf_dir, &target_zip)
            };
            let new_props = if is_epub3 {
                add_token(&item.properties, "cover-image")
            } else {
                item.properties.clone()
            };
            let updated_tag = rewrite_item_tag(
                &opf_src[item.range.clone()],
                Some(&new_href),
                Some("image/jpeg"),
                Some(&new_props),
            );
            range_edits.push((item.range.clone(), updated_tag));

            // Strip `cover-image` from any other item so only one has it.
            for (other_idx, other) in manifest_items.iter().enumerate() {
                if other_idx != idx && has_token(&other.properties, "cover-image") {
                    let stripped = remove_token(&other.properties, "cover-image");
                    let tag = rewrite_item_tag(
                        &opf_src[other.range.clone()],
                        None,
                        None,
                        Some(&stripped),
                    );
                    range_edits.push((other.range.clone(), tag));
                }
            }
            new_cover_zip = target_zip;
        } else {
            // Strip stale `cover-image` from any non-image item if present.
            for item in &manifest_items {
                if has_token(&item.properties, "cover-image") {
                    let stripped = remove_token(&item.properties, "cover-image");
                    let tag =
                        rewrite_item_tag(&opf_src[item.range.clone()], None, None, Some(&stripped));
                    range_edits.push((item.range.clone(), tag));
                }
            }
            chosen_cover_id = unique_id(&mut all_ids, "yedu-cover-image");
            old_cover_zip = None;
            new_cover_zip = pick_new_cover_zip(opf_dir, "", names_lower);
            let rel_href = relative_href(opf_dir, &new_cover_zip);
            let props = if is_epub3 {
                " properties=\"cover-image\""
            } else {
                ""
            };
            manifest_append.push_str(&format!(
                "\n    <{opf_prefix}item id=\"{}\" href=\"{}\" media-type=\"image/jpeg\"{props}/>",
                xml_escape_attr(&chosen_cover_id),
                xml_escape_attr(&rel_href),
            ));
        }

        // Ensure `<meta name="cover" content="{chosen_cover_id}"/>` is set.
        if let Some((first, rest)) = meta_cover_nodes.split_first() {
            let replacement = format!(
                "<{opf_prefix}meta name=\"cover\" content=\"{}\"/>",
                xml_escape_attr(&chosen_cover_id)
            );
            range_edits.push((first.range(), replacement));
            for extra in rest {
                range_edits.push((extra.range(), String::new()));
            }
        } else {
            metadata_append.push_str(&format!(
                "\n    <{opf_prefix}meta name=\"cover\" content=\"{}\"/>",
                xml_escape_attr(&chosen_cover_id)
            ));
        }

        // Update cover XHTML page(s) when the cover path changed or when an SVG wrapper
        // hard-codes old pixel dimensions.
        if let Some(old_zip) = &old_cover_zip {
            let path_changed = !old_zip.eq_ignore_ascii_case(&new_cover_zip);
            for page_zip in &cover_pages {
                if let Some(raw) = read_entry_capped(archive, page_zip, MAX_XML_BYTES) {
                    let (src_text, _) = decode_markup(&raw);
                    let src_text = normalize_xml_utf8_decl(&src_text);
                    if let Some(patched) = patch_cover_xhtml(
                        &src_text,
                        dir_of(page_zip),
                        old_zip,
                        &new_cover_zip,
                        cover_dims,
                    ) {
                        updated_xhtmls.insert(page_zip.clone(), patched);
                    }
                }
            }
            if path_changed
                && !is_referenced_elsewhere(archive, names, &updated_xhtmls, old_zip, opf_path)
            {
                remove_entries.insert(old_zip.clone());
            }
        }

        cover_entry = Some((new_cover_zip, cover_jpeg.clone()));
    }

    // --- 2. Title ---
    if let Some(title) = &edits.title {
        let trimmed = title.trim();
        if !trimmed.is_empty() {
            let titles: Vec<roxmltree::Node<'_, '_>> = metadata
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "title")
                .collect();
            let refined_subtitles: HashSet<String> = metadata
                .children()
                .filter(|n| {
                    n.is_element()
                        && n.tag_name().name() == "meta"
                        && n.attribute("property") == Some("title-type")
                        && n.text().is_some_and(|t| t.trim() == "subtitle")
                })
                .filter_map(|n| n.attribute("refines")?.strip_prefix('#').map(str::to_owned))
                .collect();
            let primary = titles
                .iter()
                .copied()
                .find(|t| {
                    t.attribute("id")
                        .is_none_or(|id| !refined_subtitles.contains(id))
                })
                .or_else(|| titles.first().copied());
            if let Some(node) = primary {
                let replacement =
                    replace_element_text(&opf_src[node.range()], &xml_escape_text(trimmed), false);
                range_edits.push((node.range(), replacement));
                if let Some(id) = node.attribute("id") {
                    remove_refines_property(metadata, id, "file-as", &mut range_edits);
                }
            } else {
                let xmlns = if dc_needs_xmlns {
                    format!(" xmlns:dc=\"{DC_NS}\"")
                } else {
                    String::new()
                };
                metadata_append.push_str(&format!(
                    "\n    <{dc_prefix}title{xmlns}>{}</{dc_prefix}title>",
                    xml_escape_text(trimmed)
                ));
            }
        }
    }

    // --- 3. Author ---
    if let Some(author) = &edits.author {
        let trimmed = author.trim();
        let creators: Vec<roxmltree::Node<'_, '_>> = metadata
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "creator")
            .collect();
        let author_creators: Vec<roxmltree::Node<'_, '_>> = creators
            .iter()
            .copied()
            .filter(|c| is_author_creator(metadata, *c))
            .collect();

        if trimmed.is_empty() {
            for c in author_creators {
                if let Some(id) = c.attribute("id") {
                    remove_all_refines(metadata, id, &mut range_edits);
                }
                range_edits.push((c.range(), String::new()));
            }
        } else if let Some((first, rest)) = author_creators.split_first() {
            let replacement =
                replace_element_text(&opf_src[first.range()], &xml_escape_text(trimmed), true);
            range_edits.push((first.range(), replacement));
            if let Some(id) = first.attribute("id") {
                remove_refines_property(metadata, id, "file-as", &mut range_edits);
            }
            for extra in rest {
                if let Some(id) = extra.attribute("id") {
                    remove_all_refines(metadata, id, &mut range_edits);
                }
                range_edits.push((extra.range(), String::new()));
            }
        } else {
            let xmlns = if dc_needs_xmlns {
                format!(" xmlns:dc=\"{DC_NS}\"")
            } else {
                String::new()
            };
            metadata_append.push_str(&format!(
                "\n    <{dc_prefix}creator{xmlns}>{}</{dc_prefix}creator>",
                xml_escape_text(trimmed)
            ));
        }
    }

    // --- 4. Series & volume ---
    if let Some(series_override) = &edits.series {
        for m in metadata
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "meta")
        {
            if m.attribute("property") == Some("belongs-to-collection") {
                if let Some(id) = m.attribute("id") {
                    remove_all_refines(metadata, id, &mut range_edits);
                }
                range_edits.push((m.range(), String::new()));
            } else if matches!(
                m.attribute("name"),
                Some("calibre:series" | "calibre:series_index")
            ) {
                range_edits.push((m.range(), String::new()));
            }
        }

        if let Some((name, volume_tenths)) = series_override {
            let name = name.trim();
            if !name.is_empty() {
                let vol = volume_tenths.filter(|&v| v > 0).map(format_tenths);
                if is_epub3 {
                    let sid = unique_id(&mut all_ids, "yedu-series");
                    metadata_append.push_str(&format!(
                        "\n    <{opf_prefix}meta property=\"belongs-to-collection\" id=\"{}\">{}</{opf_prefix}meta>",
                        xml_escape_attr(&sid),
                        xml_escape_text(name),
                    ));
                    metadata_append.push_str(&format!(
                        "\n    <{opf_prefix}meta refines=\"#{}\" property=\"collection-type\">series</{opf_prefix}meta>",
                        xml_escape_attr(&sid),
                    ));
                    if let Some(ref v) = vol {
                        metadata_append.push_str(&format!(
                            "\n    <{opf_prefix}meta refines=\"#{}\" property=\"group-position\">{v}</{opf_prefix}meta>",
                            xml_escape_attr(&sid),
                        ));
                    }
                }
                metadata_append.push_str(&format!(
                    "\n    <{opf_prefix}meta name=\"calibre:series\" content=\"{}\"/>",
                    xml_escape_attr(name),
                ));
                if let Some(ref v) = vol {
                    metadata_append.push_str(&format!(
                        "\n    <{opf_prefix}meta name=\"calibre:series_index\" content=\"{v}\"/>",
                    ));
                }
            }
        }
    }

    if !metadata_append.is_empty() {
        append_inside_element(
            opf_src,
            metadata.range(),
            &metadata_append,
            &mut range_edits,
        )?;
    }
    if !manifest_append.is_empty() {
        append_inside_element(
            opf_src,
            manifest.range(),
            &manifest_append,
            &mut range_edits,
        )?;
    }

    let new_opf = apply_range_edits(opf_src, range_edits);
    Ok(PatchPlan {
        new_opf,
        cover_entry,
        updated_xhtmls,
        remove_entries,
    })
}

fn format_tenths(volume: u32) -> String {
    match volume % 10 {
        0 => (volume / 10).to_string(),
        part => format!("{}.{part}", volume / 10),
    }
}

fn is_jpeg_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".jpg") || lower.ends_with(".jpeg")
}

fn has_token(list: &str, token: &str) -> bool {
    list.split_whitespace().any(|t| t == token)
}

fn add_token(list: &str, token: &str) -> String {
    if has_token(list, token) {
        return list.trim().to_owned();
    }
    let trimmed = list.trim();
    if trimmed.is_empty() {
        token.to_owned()
    } else {
        format!("{trimmed} {token}")
    }
}

fn remove_token(list: &str, token: &str) -> String {
    list.split_whitespace()
        .filter(|&t| t != token)
        .collect::<Vec<_>>()
        .join(" ")
}

fn unique_id(used: &mut HashSet<String>, base: &str) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    for n in 1..10_000 {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    format!("{base}-yedu")
}

fn pick_new_cover_zip(dir: &str, old_zip: &str, names_lower: &HashMap<String, String>) -> String {
    // If replacing `Images/cover.png`, prefer `Images/cover.jpg` when free.
    if !old_zip.is_empty()
        && let Some(stem) = old_zip
            .rsplit_once('.')
            .map(|(s, _)| s)
            .filter(|s| !s.is_empty())
    {
        let same_stem = format!("{stem}.jpg");
        if !names_lower.contains_key(&same_stem.to_lowercase()) {
            return same_stem;
        }
    }
    let first = format!("{dir}yedu-cover.jpg");
    if !names_lower.contains_key(&first.to_lowercase()) {
        return first;
    }
    for n in 1..10_000 {
        let candidate = format!("{dir}yedu-cover-{n}.jpg");
        if !names_lower.contains_key(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{dir}yedu-cover-exported.jpg")
}

fn relative_href(from_dir: &str, target_zip: &str) -> String {
    let from_parts: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to_parts: Vec<&str> = target_zip.split('/').filter(|s| !s.is_empty()).collect();
    let mut common = 0;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let mut rel = Vec::new();
    for _ in common..from_parts.len() {
        rel.push("..".to_owned());
    }
    for part in &to_parts[common..] {
        rel.push(percent_encode_segment(part));
    }
    rel.join("/")
}

fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn find_cover_pages(
    package: &roxmltree::Node<'_, '_>,
    manifest_items: &[ManifestItem],
    names_lower: &HashMap<String, String>,
    opf_dir: &str,
) -> Vec<String> {
    let mut pages = Vec::new();
    let mut push = |zip_path: String| {
        if !pages
            .iter()
            .any(|p: &String| p.eq_ignore_ascii_case(&zip_path))
        {
            pages.push(zip_path);
        }
    };
    // 1. EPUB 2 `<guide><reference type="cover" href="..."/>`
    if let Some(guide) = package
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "guide")
    {
        for r in guide
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "reference")
        {
            if r.attribute("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("cover"))
                && let Some(href) = r.attribute("href")
            {
                let resolved = resolve(opf_dir, href);
                if let Some(actual) = names_lower.get(&resolved.to_lowercase()) {
                    push(actual.clone());
                }
            }
        }
    }
    // 2. First spine document (many EPUB 2 & 3 books put the cover XHTML first).
    if let Some(spine) = package
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "spine")
        && let Some(first_idref) = spine
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "itemref")
            .and_then(|n| n.attribute("idref"))
        && let Some(item) = manifest_items.iter().find(|i| i.id == first_idref)
        && item.media_type.contains("html")
    {
        push(item.zip_path.clone());
    }
    pages
}

fn find_existing_cover_item<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    manifest_items: &[ManifestItem],
    meta_cover_id: Option<&str>,
    cover_pages: &[String],
    names_lower: &HashMap<String, String>,
) -> Option<usize> {
    // 1. EPUB 3 `properties="cover-image"`
    if let Some(idx) = manifest_items
        .iter()
        .position(|i| i.media_type.starts_with("image/") && has_token(&i.properties, "cover-image"))
    {
        return Some(idx);
    }
    // 2. EPUB 2 `<meta name="cover" content="..."/>`
    if let Some(id) = meta_cover_id {
        if let Some(idx) = manifest_items
            .iter()
            .position(|i| i.id == id && i.media_type.starts_with("image/"))
        {
            return Some(idx);
        }
        // Some EPUBs put an href instead of an id in `content`.
        if let Some(idx) = manifest_items
            .iter()
            .position(|i| i.href == id && i.media_type.starts_with("image/"))
        {
            return Some(idx);
        }
    }
    // 3. Cover XHTML page referencing a single image (e.g. guide cover / first spine cover page)
    for page in cover_pages {
        let is_cover_named = page.to_ascii_lowercase().contains("cover")
            || page.to_ascii_lowercase().contains("titlepage");
        let Some(raw) = read_entry_capped(archive, page, MAX_XML_BYTES) else {
            continue;
        };
        let (text, _) = decode_markup(&raw);
        let Ok(doc) = roxmltree::Document::parse_with_options(&text, xml_opts()) else {
            continue;
        };
        let imgs: Vec<String> = doc
            .descendants()
            .filter(|n| n.is_element() && matches!(n.tag_name().name(), "img" | "image"))
            .filter_map(|n| {
                n.attributes().find_map(|a| {
                    matches!(a.name(), "src" | "href")
                        .then(|| a.value().trim())
                        .filter(|v| !v.is_empty())
                })
            })
            .map(|href| resolve(dir_of(page), href))
            .collect();
        if imgs.len() == 1 {
            let text_chars: usize = doc
                .descendants()
                .filter(|n| n.is_text())
                .filter(|n| {
                    !n.ancestors()
                        .any(|a| matches!(a.tag_name().name(), "head" | "style" | "script"))
                })
                .map(|n| n.text().unwrap_or("").trim().chars().count())
                .sum();
            if is_cover_named || text_chars <= 40 {
                let target = names_lower
                    .get(&imgs[0].to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| imgs[0].clone());
                if let Some(idx) = manifest_items.iter().position(|i| {
                    i.media_type.starts_with("image/") && i.zip_path.eq_ignore_ascii_case(&target)
                }) {
                    return Some(idx);
                }
            }
        }
    }
    None
}

fn patch_cover_xhtml(
    src: &str,
    page_dir: &str,
    old_zip: &str,
    new_zip: &str,
    cover_dims: Option<(u32, u32)>,
) -> Option<String> {
    let doc = roxmltree::Document::parse_with_options(src, xml_opts()).ok()?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let new_rel = relative_href(page_dir, new_zip);
    let path_changed = !old_zip.eq_ignore_ascii_case(new_zip);
    let mut matched_svg_image = false;

    for node in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "img" | "image"))
    {
        let href_attr = node
            .attributes()
            .find(|a| matches!(a.name(), "src" | "href"));
        let Some(attr) = href_attr else {
            continue;
        };
        let resolved = resolve(page_dir, attr.value());
        if !resolved.eq_ignore_ascii_case(old_zip) {
            continue;
        }
        let tag_slice = &src[node.range()];
        let mut updated = tag_slice.to_owned();
        if path_changed {
            updated = replace_attr_in_tag(&updated, attr.name(), &new_rel);
        }
        if node.tag_name().name() == "image"
            && let Some((w, h)) = cover_dims
        {
            matched_svg_image = true;
            if node.attribute("width").is_some() {
                updated = replace_attr_in_tag(&updated, "width", &w.to_string());
            }
            if node.attribute("height").is_some() {
                updated = replace_attr_in_tag(&updated, "height", &h.to_string());
            }
        }
        if updated != tag_slice {
            edits.push((node.range(), updated));
        }
    }

    if matched_svg_image
        && let Some((w, h)) = cover_dims
        && let Some(svg) = doc.descendants().find(|n| {
            n.is_element() && n.tag_name().name() == "svg" && n.attribute("viewBox").is_some()
        })
        && let Some(open_end) = find_open_tag_end(&src[svg.range()])
    {
        let open_range = svg.range().start..svg.range().start + open_end;
        let open_tag = &src[open_range.clone()];
        let updated_open = replace_attr_in_tag(open_tag, "viewBox", &format!("0 0 {w} {h}"));
        if updated_open != open_tag {
            edits.push((open_range, updated_open));
        }
    }

    if edits.is_empty() {
        return None;
    }
    Some(apply_range_edits(src, edits))
}

fn is_referenced_elsewhere<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    names: &[String],
    updated_xhtmls: &HashMap<String, String>,
    old_zip: &str,
    opf_path: &str,
) -> bool {
    let needle = old_zip.rsplit('/').next().unwrap_or(old_zip).to_lowercase();
    let encoded_needle = percent_encode_segment(&needle).to_lowercase();
    for name in names {
        if name == opf_path || name.eq_ignore_ascii_case(old_zip) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let is_text = lower.ends_with(".xhtml")
            || lower.ends_with(".html")
            || lower.ends_with(".htm")
            || lower.ends_with(".svg")
            || lower.ends_with(".css")
            || lower.ends_with(".ncx");
        if !is_text {
            continue;
        }
        let text = if let Some(patched) = updated_xhtmls.get(name) {
            patched.clone()
        } else if let Some(raw) = read_entry_capped(archive, name, MAX_XML_BYTES) {
            decode_markup(&raw).0
        } else {
            continue;
        };
        let lower_text = text.to_lowercase();
        if lower_text.contains(&needle) || lower_text.contains(&encoded_needle) {
            return true;
        }
    }
    false
}

fn element_prefix(src: &str, range: Range<usize>) -> String {
    let slice = &src[range];
    let Some(rest) = slice.strip_prefix('<') else {
        return String::new();
    };
    let name_end = rest
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(rest.len());
    let name = &rest[..name_end];
    match name.split_once(':') {
        Some((prefix, _)) => format!("{prefix}:"),
        None => String::new(),
    }
}

fn detect_dc_prefix(metadata: roxmltree::Node<'_, '_>) -> (String, bool) {
    for ns in metadata.namespaces() {
        if ns.uri() == DC_NS {
            return match ns.name() {
                Some(prefix) => (format!("{prefix}:"), false),
                None => (String::new(), false),
            };
        }
    }
    ("dc:".to_owned(), true)
}

fn is_author_creator(metadata: roxmltree::Node<'_, '_>, creator: roxmltree::Node<'_, '_>) -> bool {
    // Check EPUB 2 `opf:role` attribute.
    if let Some(role) = creator
        .attributes()
        .find(|a| a.name() == "role")
        .map(|a| a.value().trim())
        && !role.is_empty()
        && !role.eq_ignore_ascii_case("aut")
    {
        return false;
    }
    // Check EPUB 3 `<meta refines="#id" property="role">...</meta>`.
    if let Some(id) = creator.attribute("id") {
        let target = format!("#{id}");
        for m in metadata
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "meta")
        {
            if m.attribute("refines") == Some(target.as_str())
                && m.attribute("property") == Some("role")
                && let Some(role) = m.text().map(str::trim)
                && !role.is_empty()
                && !role.eq_ignore_ascii_case("aut")
            {
                return false;
            }
        }
    }
    true
}

fn remove_all_refines(
    metadata: roxmltree::Node<'_, '_>,
    id: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let target = format!("#{id}");
    for m in metadata
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "meta")
    {
        if m.attribute("refines") == Some(target.as_str()) {
            edits.push((m.range(), String::new()));
        }
    }
}

fn remove_refines_property(
    metadata: roxmltree::Node<'_, '_>,
    id: &str,
    property: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let target = format!("#{id}");
    for m in metadata
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "meta")
    {
        if m.attribute("refines") == Some(target.as_str())
            && m.attribute("property") == Some(property)
        {
            edits.push((m.range(), String::new()));
        }
    }
}

fn append_inside_element(
    src: &str,
    range: Range<usize>,
    content: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    let slice = &src[range.clone()];
    if let Some(prefix) = slice.strip_suffix("/>") {
        // Self-closing `<metadata/>` or `<manifest/>` -> expand to open + close tags.
        let tag_name = prefix
            .strip_prefix('<')
            .and_then(|s| s.split(|c: char| c.is_whitespace() || c == '/').next())
            .ok_or_else(|| "Malformed XML tag in OPF".to_owned())?;
        let close_pos = range.end - 2;
        edits.push((close_pos..range.end, format!(">{content}\n  </{tag_name}>")));
    } else if let Some(rel_close) = slice.rfind("</") {
        let pos = range.start + rel_close;
        edits.push((pos..pos, format!("{content}\n  ")));
    } else {
        return Err("Malformed XML element in OPF".to_owned());
    }
    Ok(())
}

fn replace_element_text(el: &str, escaped_text: &str, strip_file_as: bool) -> String {
    let Some(open_end) = find_open_tag_end(el) else {
        return el.to_owned();
    };
    let open_raw = &el[..open_end];
    let open = if strip_file_as {
        remove_attr_from_tag(open_raw, "file-as")
    } else {
        open_raw.to_owned()
    };
    if let Some(before_slash) = open.strip_suffix("/>") {
        let tag_name = before_slash
            .strip_prefix('<')
            .and_then(|s| s.split(|c: char| c.is_whitespace() || c == '/').next())
            .unwrap_or("dc:title");
        return format!("{before_slash}>{escaped_text}</{tag_name}>");
    }
    let Some(close_start) = el.rfind("</") else {
        return el.to_owned();
    };
    format!("{open}{escaped_text}{}", &el[close_start..])
}

/// Find the byte index right after the closing `>` of the opening tag at index 0.
fn find_open_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i + 1),
            None => {}
        }
    }
    None
}

/// Rewrite `href`, `media-type`, and `properties` on a single `<item .../>` tag,
/// preserving all other attributes (and any namespace prefixes) intact.
fn rewrite_item_tag(
    tag: &str,
    href: Option<&str>,
    media_type: Option<&str>,
    properties: Option<&str>,
) -> String {
    let mut out = tag.to_owned();
    if let Some(h) = href {
        out = set_attr_in_tag(&out, "href", h);
    }
    if let Some(mt) = media_type {
        out = set_attr_in_tag(&out, "media-type", mt);
    }
    if let Some(props) = properties {
        if props.trim().is_empty() {
            out = remove_attr_from_tag(&out, "properties");
        } else {
            out = set_attr_in_tag(&out, "properties", props.trim());
        }
    }
    out
}

/// Locate an attribute's full span (`name="value"`) and value span inside an opening XML tag,
/// matching by local name (ignoring any namespace prefix like `xlink:` or `opf:`).
fn find_attr_in_tag(tag: &str, local_name: &str) -> Option<(Range<usize>, Range<usize>)> {
    let bytes = tag.as_bytes();
    let mut i = 1; // skip '<'
    // Skip tag name.
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    while i < bytes.len() {
        let ws_start = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let full_name = &tag[name_start..i];
        let attr_local = full_name.rsplit_once(':').map_or(full_name, |(_, l)| l);
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            break;
        }
        let q = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        let val_end = i;
        if i < bytes.len() {
            i += 1; // skip closing quote
        }
        if attr_local == local_name {
            return Some((ws_start..i, val_start..val_end));
        }
    }
    None
}

fn replace_attr_in_tag(tag: &str, local_name: &str, new_val: &str) -> String {
    if let Some((_, val_range)) = find_attr_in_tag(tag, local_name) {
        let escaped = xml_escape_attr(new_val);
        format!(
            "{}{escaped}{}",
            &tag[..val_range.start],
            &tag[val_range.end..]
        )
    } else {
        tag.to_owned()
    }
}

fn set_attr_in_tag(tag: &str, name: &str, new_val: &str) -> String {
    if let Some((_, val_range)) = find_attr_in_tag(tag, name) {
        let escaped = xml_escape_attr(new_val);
        return format!(
            "{}{escaped}{}",
            &tag[..val_range.start],
            &tag[val_range.end..]
        );
    }
    let Some(open_end) = find_open_tag_end(tag) else {
        return tag.to_owned();
    };
    let insert_at = if tag[..open_end].ends_with("/>") {
        open_end - 2
    } else {
        open_end - 1
    };
    format!(
        "{} {name}=\"{}\"{}",
        &tag[..insert_at],
        xml_escape_attr(new_val),
        &tag[insert_at..]
    )
}

fn remove_attr_from_tag(tag: &str, local_name: &str) -> String {
    let mut out = tag.to_owned();
    while let Some((full_range, _)) = find_attr_in_tag(&out, local_name) {
        out.replace_range(full_range, "");
    }
    out
}

fn apply_range_edits(src: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by(|a, b| a.0.start.cmp(&b.0.start).then(a.0.end.cmp(&b.0.end)));
    // Deduplicate/skip any overlapping edits conservatively.
    let mut clean: Vec<(Range<usize>, String)> = Vec::with_capacity(edits.len());
    let mut cursor = 0usize;
    for (range, text) in edits {
        if range.start < cursor || range.end > src.len() || range.start > range.end {
            continue;
        }
        cursor = range.end;
        clean.push((range, text));
    }
    let mut out = String::with_capacity(src.len() + 256);
    let mut pos = 0usize;
    for (range, text) in clean {
        out.push_str(&src[pos..range.start]);
        out.push_str(&text);
        pos = range.end;
    }
    out.push_str(&src[pos..]);
    out
}

fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

fn xml_escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::jpeg;
    use hanstat_reading_core::epub::Epub;
    use hanstat_reading_core::extract::{self, EncodingChoice, LanguageChoice};
    use image::{Rgba, RgbaImage};
    use tempfile::tempdir;

    fn make_jpeg(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
        jpeg(&RgbaImage::from_pixel(w, h, Rgba(color))).unwrap()
    }

    fn make_png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba(color));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn build_epub(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut z = ZipWriter::new(f);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        z.start_file("mimetype", stored).unwrap();
        z.write_all(b"application/epub+zip").unwrap();
        for &(name, bytes) in entries {
            z.start_file(name, deflated).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
    }

    fn container_xml(opf: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="{opf}" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#
        )
        .into_bytes()
    }

    #[test]
    fn empty_edits_copy_verbatim() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("in.epub");
        let dst = dir.path().join("out.epub");
        let opf = br#"<?xml version="1.0" encoding="utf-8"?>
<package version="3.0" xmlns="http://www.idpf.org/2007/opf">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>Original</dc:title>
  </metadata>
  <manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#;
        let ch1 =
            b"<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>Hello world.</p></body></html>";
        build_epub(
            &src,
            &[
                (
                    "META-INF/container.xml",
                    &container_xml("OEBPS/content.opf"),
                ),
                ("OEBPS/content.opf", opf),
                ("OEBPS/ch1.xhtml", ch1),
            ],
        );

        export_epub(&src, &dst, &EpubExportEdits::default()).unwrap();
        assert_eq!(std::fs::read(&src).unwrap(), std::fs::read(&dst).unwrap());
    }

    #[test]
    fn epub3_replaces_jpg_cover_updates_svg_and_all_metadata() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("in.epub");
        let dst = dir.path().join("out.epub");
        let old_cover = make_jpeg(300, 300, [10, 20, 30, 255]);
        let new_cover = make_jpeg(400, 600, [200, 40, 80, 255]);
        let opf = br##"<?xml version="1.0" encoding="utf-8"?>
<package version="3.0" xmlns="http://www.idpf.org/2007/opf">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title id="t1">Old Title</dc:title>
    <dc:creator id="c1" opf:file-as="Old, Author">Old Author</dc:creator>
    <meta refines="#c1" property="file-as">Old, Author</meta>
    <meta property="belongs-to-collection" id="old-ser">Old Series</meta>
    <meta refines="#old-ser" property="collection-type">series</meta>
    <meta refines="#old-ser" property="group-position">1</meta>
    <meta name="calibre:series" content="Old Series"/>
    <meta name="calibre:series_index" content="1"/>
  </metadata>
  <manifest>
    <item id="cov" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>
    <item id="covpage" href="text/cover.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="covpage"/>
    <itemref idref="ch1"/>
  </spine>
</package>"##;
        let covpage = br#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink">
  <body><svg viewBox="0 0 300 300"><image width="300" height="300" xlink:href="../images/cover.jpg"/></svg></body>
</html>"#;
        let ch1 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>第一章 正文内容。</p></body></html>".as_bytes();
        build_epub(
            &src,
            &[
                (
                    "META-INF/container.xml",
                    &container_xml("OEBPS/content.opf"),
                ),
                ("OEBPS/content.opf", opf),
                ("OEBPS/images/cover.jpg", &old_cover),
                ("OEBPS/text/cover.xhtml", covpage),
                ("OEBPS/text/ch1.xhtml", ch1),
            ],
        );

        let edits = EpubExportEdits {
            cover_jpeg: Some(new_cover.clone()),
            title: Some("New & Better <Title>".into()),
            author: Some("New Author".into()),
            series: Some(Some(("Great Saga".into(), Some(25)))),
        };
        export_epub(&src, &dst, &edits).unwrap();

        // Check mimetype is entry 0 and stored uncompressed.
        let mut ar = ZipArchive::new(File::open(&dst).unwrap()).unwrap();
        {
            let first = ar.by_index(0).unwrap();
            assert_eq!(first.name().unwrap(), "mimetype");
            assert_eq!(first.compression(), CompressionMethod::Stored);
        }
        // Check SVG cover wrapper updated to 400x600.
        let patched_cov = String::from_utf8(
            read_entry_capped(&mut ar, "OEBPS/text/cover.xhtml", MAX_XML_BYTES).unwrap(),
        )
        .unwrap();
        assert!(
            patched_cov.contains("viewBox=\"0 0 400 600\""),
            "{patched_cov}"
        );
        assert!(patched_cov.contains("width=\"400\""), "{patched_cov}");
        assert!(patched_cov.contains("height=\"600\""), "{patched_cov}");

        // Check OPF metadata and cover tags.
        let patched_opf = String::from_utf8(
            read_entry_capped(&mut ar, "OEBPS/content.opf", MAX_XML_BYTES).unwrap(),
        )
        .unwrap();
        assert!(!patched_opf.contains("Old Series"), "{patched_opf}");
        assert!(!patched_opf.contains("Old, Author"), "{patched_opf}");
        assert!(
            patched_opf.contains("belongs-to-collection"),
            "{patched_opf}"
        );
        assert!(patched_opf.contains("Great Saga"), "{patched_opf}");
        assert!(patched_opf.contains(">2.5</meta>"), "{patched_opf}");
        assert!(
            patched_opf.contains("calibre:series\" content=\"Great Saga\""),
            "{patched_opf}"
        );
        assert!(
            patched_opf.contains("calibre:series_index\" content=\"2.5\""),
            "{patched_opf}"
        );
        assert!(
            patched_opf.contains("name=\"cover\" content=\"cov\""),
            "{patched_opf}"
        );

        // Verify reading-core parses exported EPUB cleanly with new cover + title + author + identical text.
        let epub = Epub::open(&dst, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
        assert_eq!(epub.title, "New & Better <Title>");
        assert_eq!(epub.author, "New Author");
        assert_eq!(epub.cover.as_deref(), Some("OEBPS/images/cover.jpg"));
        assert_eq!(
            epub.read("OEBPS/images/cover.jpg").as_deref(),
            Some(new_cover.as_slice())
        );

        let before_book = extract::load(&src, EncodingChoice::Auto).unwrap();
        let after_book = extract::load(&dst, EncodingChoice::Auto).unwrap();
        fn texts(b: &extract::Book) -> Vec<(&str, &[String])> {
            b.sections
                .iter()
                .map(|s| (s.label.as_str(), s.paragraphs.as_slice()))
                .collect()
        }
        assert_eq!(texts(&before_book), texts(&after_book));
    }

    #[test]
    fn epub2_png_cover_is_replaced_with_jpg_and_old_png_removed() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("in.epub");
        let dst = dir.path().join("out.epub");
        let old_png = make_png(200, 300, [0, 128, 255, 255]);
        let new_cover = make_jpeg(480, 720, [255, 100, 0, 255]);
        let opf = br#"<?xml version="1.0" encoding="utf-8"?>
<package version="2.0" xmlns="http://www.idpf.org/2007/opf">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>Book 2</dc:title>
    <dc:creator>Someone</dc:creator>
    <meta name="cover" content="cover-img"/>
  </metadata>
  <manifest>
    <item id="cover-img" href="cover.png" media-type="image/png"/>
    <item id="cover-page" href="cover.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="cover-page"/>
    <itemref idref="ch1"/>
  </spine>
  <guide>
    <reference type="cover" href="cover.xhtml"/>
  </guide>
</package>"#;
        let cover_page = br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><img src="cover.png" alt="cover"/></body></html>"#;
        let ch1 =
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Body text</p></body></html>"#;
        build_epub(
            &src,
            &[
                ("META-INF/container.xml", &container_xml("content.opf")),
                ("content.opf", opf),
                ("cover.png", &old_png),
                ("cover.xhtml", cover_page),
                ("ch1.xhtml", ch1),
            ],
        );

        let edits = EpubExportEdits {
            cover_jpeg: Some(new_cover.clone()),
            title: None,
            author: Some(String::new()),
            series: Some(Some(("My Series".into(), Some(10)))),
        };
        export_epub(&src, &dst, &edits).unwrap();

        let mut ar = ZipArchive::new(File::open(&dst).unwrap()).unwrap();
        assert!(
            ar.by_name("cover.png").is_err(),
            "unreferenced old png should be dropped"
        );
        assert!(ar.by_name("cover.jpg").is_ok());

        let patched_page =
            String::from_utf8(read_entry_capped(&mut ar, "cover.xhtml", MAX_XML_BYTES).unwrap())
                .unwrap();
        assert!(patched_page.contains("src=\"cover.jpg\""), "{patched_page}");

        let patched_opf =
            String::from_utf8(read_entry_capped(&mut ar, "content.opf", MAX_XML_BYTES).unwrap())
                .unwrap();
        assert!(
            !patched_opf.contains("properties=\"cover-image\""),
            "EPUB 2 should not add properties"
        );
        assert!(
            !patched_opf.contains("belongs-to-collection"),
            "EPUB 2 should use calibre series metas"
        );
        assert!(
            patched_opf.contains("calibre:series\" content=\"My Series\""),
            "{patched_opf}"
        );
        assert!(
            patched_opf.contains("calibre:series_index\" content=\"1\""),
            "{patched_opf}"
        );

        let epub = Epub::open(&dst, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
        assert_eq!(epub.author, "");
        assert_eq!(epub.cover.as_deref(), Some("cover.jpg"));
        assert_eq!(
            epub.read("cover.jpg").as_deref(),
            Some(new_cover.as_slice())
        );
    }

    #[test]
    fn adds_cover_author_and_clears_series_on_bare_prefixed_opf() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("in.epub");
        let dst = dir.path().join("out.epub");
        let new_cover = make_jpeg(480, 720, [30, 180, 90, 255]);
        let opf = br##"<?xml version="1.0" encoding="utf-8"?>
<opf:package version="3.0" xmlns:opf="http://www.idpf.org/2007/opf">
  <opf:metadata>
    <opf:meta property="belongs-to-collection" id="s1">Old</opf:meta>
    <opf:meta refines="#s1" property="group-position">3</opf:meta>
    <opf:meta name="calibre:series" content="Old"/>
  </opf:metadata>
  <opf:manifest>
    <opf:item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
  </opf:manifest>
  <opf:spine>
    <opf:itemref idref="c1"/>
  </opf:spine>
</opf:package>"##;
        let ch1 = br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Text</p></body></html>"#;
        build_epub(
            &src,
            &[
                (
                    "META-INF/container.xml",
                    &container_xml("OEBPS/package.opf"),
                ),
                ("OEBPS/package.opf", opf),
                ("OEBPS/ch1.xhtml", ch1),
            ],
        );

        let edits = EpubExportEdits {
            cover_jpeg: Some(new_cover.clone()),
            title: Some("Added Title".into()),
            author: Some("Added Author".into()),
            series: Some(None),
        };
        export_epub(&src, &dst, &edits).unwrap();

        let mut ar = ZipArchive::new(File::open(&dst).unwrap()).unwrap();
        let patched_opf = String::from_utf8(
            read_entry_capped(&mut ar, "OEBPS/package.opf", MAX_XML_BYTES).unwrap(),
        )
        .unwrap();
        assert!(
            !patched_opf.contains("belongs-to-collection"),
            "{patched_opf}"
        );
        assert!(!patched_opf.contains("calibre:series"), "{patched_opf}");

        let epub = Epub::open(&dst, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
        assert_eq!(epub.title, "Added Title");
        assert_eq!(epub.author, "Added Author");
        assert_eq!(epub.cover.as_deref(), Some("OEBPS/yedu-cover.jpg"));
        assert_eq!(
            epub.read("OEBPS/yedu-cover.jpg").as_deref(),
            Some(new_cover.as_slice())
        );
    }
}

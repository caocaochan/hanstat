//! The reader's view of an EPUB: its files, reading order and table of
//! contents. ([`crate::extract::epub`] reads the text for counting; it is part
//! of the Library's fingerprint, so the reader keeps its own loader.)
//!
//! A plain-text book is read with the analysis's own TXT loader (encoding,
//! paragraphs, chapter headings) and turned into one XHTML document per
//! chapter, so the rest of the reader sees an EPUB like any other.

use crate::extract::{self, EncodingChoice, LanguageChoice, SectionKind};
use crate::lang::Lang;
use resvg::usvg::fontdb;
use std::collections::HashMap;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

pub const SLOW_CHINESE_ID_PREFIX: &str = "urn:hanstat:slow-chinese:";
pub const DUCHINESE_ID_PREFIX: &str = "urn:hanstat:duchinese:";

/// Parse a DuChinese EPUB `<dc:identifier>` URN into `(course_id, traditional)`.
/// Accepts both desktop (`:sc` / `:tc`) and Android (`:simp` / `:trad`) tags.
pub fn parse_duchinese_urn(identifier: &str) -> Option<(u64, bool)> {
    let rest = identifier.trim().strip_prefix(DUCHINESE_ID_PREFIX)?;
    let mut parts = rest.split(':');
    let course_id: u64 = parts.next()?.parse().ok()?;
    let traditional = match parts.next() {
        Some("tc") | Some("trad") => true,
        Some("sc") | Some("simp") | None => false,
        Some(_) => return None,
    };
    Some((course_id, traditional))
}

/// Fast metadata-only inspection of an `.epub` file to detect a DuChinese
/// `<dc:identifier>` URN without reading spine chapters or CSS.
pub fn duchinese_urn_of_epub(path: &std::path::Path) -> Option<(u64, bool)> {
    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).ok()?;

    fn read_zip_text(
        zip: &mut zip::ZipArchive<BufReader<std::fs::File>>,
        want: &str,
    ) -> Option<String> {
        let mut buf = Vec::new();
        if let Ok(f) = zip.by_name(want) {
            f.take(2 * 1024 * 1024).read_to_end(&mut buf).ok()?;
            return Some(extract::epub::decode_markup(&buf).0);
        }
        for i in 0..zip.len() {
            let f = zip.by_index(i).ok()?;
            if f.name().is_ok_and(|n| n.eq_ignore_ascii_case(want)) {
                f.take(2 * 1024 * 1024).read_to_end(&mut buf).ok()?;
                return Some(extract::epub::decode_markup(&buf).0);
            }
        }
        None
    }

    let container = read_zip_text(&mut zip, "META-INF/container.xml")?;
    let cdoc = roxmltree::Document::parse_with_options(&container, xml_opts()).ok()?;
    let opf_path = cdoc
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .and_then(|n| n.attribute("full-path"))?
        .to_owned();
    let opf = read_zip_text(&mut zip, &opf_path)?;
    let doc = roxmltree::Document::parse_with_options(&opf, xml_opts()).ok()?;
    for identifier in doc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "identifier"
                && n.ancestors().any(|a| a.tag_name().name() == "metadata")
        })
        .filter_map(|n| n.text().map(str::trim))
    {
        if let Some(parsed) = parse_duchinese_urn(identifier) {
            return Some(parsed);
        }
    }
    None
}

/// One entry of the table of contents.
#[derive(Clone, Debug)]
pub struct TocEntry {
    pub label: String,
    pub depth: usize,
    /// Index into [`Epub::spine`].
    pub spine: usize,
    /// The element id the entry points at, if any.
    pub fragment: Option<String>,
}

struct TextBook {
    title: String,
    chapters: Vec<TextChapter>,
}

struct TextChapter {
    /// Text, or XHTML elements when [`TextChapter::markup`].
    paragraphs: Vec<String>,
    first_is_heading: bool,
    /// The paragraphs are XHTML elements (an Aozora Bunko text).
    markup: bool,
    /// Paragraph indices of Korean headings within this portion of the spine.
    korean_headings: Vec<usize>,
}

trait ZipReader: Read + Seek + Send {}
impl<T: Read + Seek + Send> ZipReader for T {}

enum Files {
    Zip(Mutex<zip::ZipArchive<Box<dyn ZipReader>>>),
    /// A plain-text book's chapters, turned into XHTML on demand.
    Text(TextBook),
}

fn text_chapter_index(name: &str) -> Option<usize> {
    name.strip_prefix("text/")?
        .strip_suffix(".xhtml")?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
}

/// OCF font obfuscation algorithm declared in `META-INF/encryption.xml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FontObfuscation {
    Idpf,
    Adobe,
}

pub struct Epub {
    files: Files,
    /// Lower-cased name → name in the archive (some books get the case wrong).
    names: HashMap<String, String>,
    pub title: String,
    pub author: String,
    /// `<dc:subject>` entries, as the publisher wrote them.
    pub subjects: Vec<String>,
    /// EPUB language metadata, retained for reader typography.
    pub language: Option<String>,
    pub cover: Option<String>,
    pub text_encoding: Option<&'static str>,
    /// Content documents in reading order (ZIP paths), linear ones only.
    pub spine: Vec<String>,
    /// Non-linear spine documents (`linear="no"`): skipped during sequential paging
    /// but still addressable via internal hyperlinks and footnote popups (EPUB RS 3.3 §3.3.4).
    pub non_linear: Vec<String>,
    /// EPUB 3 `<nav epub:type="landmarks">` / EPUB 2 `<guide>` entries (type → `(spine, fragment)`).
    pub landmarks: HashMap<String, (usize, Option<String>)>,
    pub toc: Vec<TocEntry>,
    /// Imported from DuChinese (`urn:hanstat:duchinese:…`).
    pub duchinese: bool,
    /// Parsed `(course_id, traditional)` from `urn:hanstat:duchinese:…`, if present.
    pub duchinese_course: Option<(u64, bool)>,
    pub slow_chinese: bool,
    /// Imported from 두루책방 (Duru Korean picture books).
    pub duru: bool,
    /// The book's language ([`extract::epub::detect_lang`]).
    pub lang: Lang,
    /// EPUB 3 media overlay document keyed by its spine document.
    pub overlays: HashMap<String, String>,
    /// Package unique identifier (for IDPF/Adobe OCF font deobfuscation).
    unique_id: Option<String>,
    /// Lower-cased ZIP path → font obfuscation algorithm (`META-INF/encryption.xml`).
    obfuscated_fonts: HashMap<String, FontObfuscation>,
    entry_limit: Option<u64>,
}

impl Epub {
    pub fn open(
        path: &std::path::Path,
        encoding: EncodingChoice,
        language: LanguageChoice,
    ) -> Result<Epub, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        // Use the same format detection as the analysis loader.
        let is_zip = bytes.starts_with(b"PK\x03\x04");
        let epub_ext = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if !is_zip && !epub_ext {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Self::from_text_with_input(&bytes, &stem, encoding, language);
        }
        let mut epub = Self::from_zip(Box::new(Cursor::new(bytes)), None, language)?;
        epub.lang = language.resolve(epub.lang);
        if epub.title.is_empty()
            && let Some(stem) = path.file_stem()
        {
            epub.title = stem.to_string_lossy().trim().to_owned();
        }
        Ok(epub)
    }

    /// Open an imported book without retaining a second in-memory copy of its EPUB.
    pub fn open_bounded(
        path: &std::path::Path,
        encoding: EncodingChoice,
        language: LanguageChoice,
    ) -> Result<Epub, String> {
        const MAX_EPUB: u64 = 128 * 1024 * 1024;
        const MAX_TXT: u64 = 16 * 1024 * 1024;
        const MAX_ENTRY: u64 = 8 * 1024 * 1024;
        let file = std::fs::File::open(path).map_err(|e| format!("Cannot read book: {e}"))?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let mut file = BufReader::new(file);
        let mut magic = [0; 4];
        let is_zip = file.read_exact(&mut magic).is_ok() && magic == *b"PK\x03\x04";
        let epub_ext = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        if is_zip || epub_ext {
            if size > MAX_EPUB {
                return Err("The EPUB exceeds the 128 MiB import limit".into());
            }
            let mut epub = Self::from_zip(Box::new(file), Some(MAX_ENTRY), language)?;
            epub.lang = language.resolve(epub.lang);
            return Ok(epub);
        }
        let mut bytes = Vec::new();
        file.take(MAX_TXT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_TXT {
            return Err("The TXT exceeds the 16 MiB import limit".into());
        }
        if bytes.is_empty() {
            return Err("The text file is empty".into());
        }
        Self::from_text_with_input(&bytes, "", encoding, language)
    }

    fn from_zip(
        reader: Box<dyn ZipReader>,
        entry_limit: Option<u64>,
        language: LanguageChoice,
    ) -> Result<Self, String> {
        let zip = zip::ZipArchive::new(reader).map_err(|e| format!("Not an EPUB: {e}"))?;
        let names = zip
            .file_names()
            .filter_map(|n| n.ok())
            .map(|n| (n.to_lowercase(), n.into_owned()))
            .collect();
        let mut epub = Epub {
            files: Files::Zip(Mutex::new(zip)),
            names,
            title: String::new(),
            author: String::new(),
            subjects: Vec::new(),
            language: None,
            cover: None,
            text_encoding: None,
            spine: Vec::new(),
            non_linear: Vec::new(),
            landmarks: HashMap::new(),
            toc: Vec::new(),
            duchinese: false,
            duchinese_course: None,
            slow_chinese: false,
            duru: false,
            lang: Lang::Zh,
            overlays: HashMap::new(),
            unique_id: None,
            obfuscated_fonts: HashMap::new(),
            entry_limit,
        };
        epub.read_package(language)?;
        epub.read_encryption();
        Ok(epub)
    }

    /// Read an image file from the archive, rasterizing `.svg` Core Media Type
    /// resources to PNG bytes so both Android and Desktop can decode them uniformly.
    pub fn read_image(&self, name: &str) -> Option<Vec<u8>> {
        let raw = self.read(name)?;
        if name.to_ascii_lowercase().ends_with(".svg") {
            let text = extract::epub::decode_markup(&raw).0;
            self.draw_svg(&text, dir_of(name), 1280)
        } else {
            Some(raw)
        }
    }

    /// The width and height of an image file, in CSS pixels, from its first bytes.
    pub fn image_size(&self, name: &str) -> Option<(f32, f32)> {
        if name.to_ascii_lowercase().ends_with(".svg") {
            return svg_size(&extract::epub::decode_markup(&self.read(name)?).0);
        }
        let size = imagesize::blob_size(&self.read_start(name, 64 * 1024)?)
            .or_else(|_| imagesize::blob_size(&self.read(name).unwrap_or_default()))
            .ok()?;
        (size.width > 0 && size.height > 0).then_some((size.width as f32, size.height as f32))
    }

    /// The first `len` bytes of a file, or all of a shorter one.
    fn read_start(&self, name: &str, len: u64) -> Option<Vec<u8>> {
        let Files::Zip(zip) = &self.files else {
            return self.read(name);
        };
        let mut zip = zip.lock().unwrap_or_else(|e| e.into_inner());
        let file = zip.by_name(self.names.get(&name.to_lowercase())?).ok()?;
        let mut start = Vec::new();
        file.take(len).read_to_end(&mut start).ok()?;
        Some(start)
    }

    /// An inline `<svg>` (`tree::Chapter::inline_svgs`) as a PNG.
    pub fn inline_svg_image(&self, key: &str, svg: &str, max_dim: u32) -> Option<Vec<u8>> {
        let document = key
            .strip_prefix(super::tree::INLINE_SVG)
            .and_then(|k| Some(k.rsplit_once('/')?.0))
            .unwrap_or("");
        self.draw_svg(svg, dir_of(document), max_dim)
    }

    /// `base`: the directory that the image files in it are relative to.
    fn draw_svg(&self, svg: &str, base: &str, max_dim: u32) -> Option<Vec<u8>> {
        draw_svg(svg, max_dim, &|href| {
            let name = resolve(base, href);
            // No image of an SVG file draws another SVG file.
            (!name.to_ascii_lowercase().ends_with(".svg")).then(|| self.read(&name))?
        })
    }

    /// Read an embedded font file (`@font-face`), applying OCF 3.3 IDPF or Adobe
    /// deobfuscation if declared in `META-INF/encryption.xml`.
    pub fn read_font(&self, name: &str) -> Option<Vec<u8>> {
        let mut bytes = self.read(name)?;
        let Some(&algo) = self.obfuscated_fonts.get(&name.to_lowercase()) else {
            return Some(bytes);
        };
        let uid = self.unique_id.as_deref()?;
        match algo {
            FontObfuscation::Idpf => {
                use sha1::{Digest, Sha1};
                let cleaned: String = uid.chars().filter(|c| !c.is_whitespace()).collect();
                let key = Sha1::digest(cleaned.as_bytes());
                let limit = bytes.len().min(1040);
                for (i, b) in bytes[..limit].iter_mut().enumerate() {
                    *b ^= key[i % key.len()];
                }
            }
            FontObfuscation::Adobe => {
                // Adobe mangling strips `urn:uuid:` and non-hex chars into a 16-byte key.
                let hex: String = uid
                    .trim()
                    .trim_start_matches("urn:uuid:")
                    .chars()
                    .filter(|c| c.is_ascii_hexdigit())
                    .collect();
                if hex.len() >= 32 {
                    let mut key = [0u8; 16];
                    for i in 0..16 {
                        if let Ok(v) = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16) {
                            key[i] = v;
                        }
                    }
                    let limit = bytes.len().min(1024);
                    for (i, b) in bytes[..limit].iter_mut().enumerate() {
                        *b ^= key[i % 16];
                    }
                }
            }
        }
        Some(bytes)
    }

    /// Extract plain-text footnote content (a line for each paragraph, without readings) for a target `(zip_path, fragment_id)` —
    /// works for both linear chapters and `linear="no"` endnotes/footnotes files.
    pub fn extract_footnote_text(&self, path: &str, fragment: &str) -> Option<String> {
        let html = self.read_text(path)?;
        let doc = scraper::Html::parse_document(&extract::html::expand_self_closing(&html));
        let target = doc
            .tree
            .root()
            .descendants()
            .filter_map(scraper::ElementRef::wrap)
            // A link to a whole document: all of its text.
            .find(|e| match fragment {
                "" => e.value().name() == "body",
                id => e.value().id() == Some(id),
            })?;
        // If the anchor is an empty `<a id="fn1"/>` or small inline marker inside a
        // `<p>`, `<li>`, `<aside>`, or `<div>`, use that enclosing block's text.
        let container = if matches!(target.value().name(), "a" | "span" | "sup") {
            let own_text: String = target.text().collect();
            if own_text.trim().len() < 12 {
                target
                    .ancestors()
                    .filter_map(scraper::ElementRef::wrap)
                    .find(|a| matches!(a.value().name(), "aside" | "li" | "p" | "div" | "dd"))
                    .unwrap_or(target)
            } else {
                target
            }
        } else {
            target
        };
        let text = note_text(container);
        (!text.is_empty()).then_some(text)
    }

    /// Look up the spine index for a document path, including `linear="no"` documents
    /// (which are indexed at `spine.len() + non_linear_idx`).
    pub fn document_path(&self, index: usize) -> Option<&str> {
        self.spine
            .get(index)
            .or_else(|| self.non_linear.get(index.checked_sub(self.spine.len())?))
            .map(String::as_str)
    }

    /// All document paths (linear spine followed by non-linear spine) for link resolution.
    pub fn all_document_paths(&self) -> Vec<String> {
        let mut all = self.spine.clone();
        all.extend(self.non_linear.iter().cloned());
        all
    }

    fn read_encryption(&mut self) {
        let Some(enc) = self.read_text("META-INF/encryption.xml") else {
            return;
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(&enc, xml_opts()) else {
            return;
        };
        for ed in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "EncryptedData")
        {
            let algo = ed
                .descendants()
                .find(|n| n.tag_name().name() == "EncryptionMethod")
                .and_then(|n| n.attribute("Algorithm"))
                .and_then(|a| match a {
                    "http://www.idpf.org/2008/embedding" => Some(FontObfuscation::Idpf),
                    "http://ns.adobe.com/pdf/enc#RC" => Some(FontObfuscation::Adobe),
                    _ => None,
                });
            let uri = ed
                .descendants()
                .find(|n| n.tag_name().name() == "CipherReference")
                .and_then(|n| n.attribute("URI"));
            if let (Some(algo), Some(uri)) = (algo, uri) {
                let decoded = percent_encoding::percent_decode_str(uri).decode_utf8_lossy();
                self.obfuscated_fonts
                    .insert(decoded.trim_start_matches('/').to_lowercase(), algo);
            }
        }
    }

    /// A file of the archive by its full path.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let real = self.names.get(&name.to_lowercase())?;
        match &self.files {
            Files::Zip(zip) => {
                let mut zip = zip.lock().unwrap_or_else(|e| e.into_inner());
                let mut f = zip.by_name(real).ok()?;
                let mut v = Vec::new();
                if let Some(limit) = self.entry_limit {
                    if f.size() > limit {
                        return None;
                    }
                    f.take(limit + 1).read_to_end(&mut v).ok()?;
                    if v.len() as u64 > limit {
                        return None;
                    }
                } else {
                    v.reserve(f.size() as usize);
                    f.read_to_end(&mut v).ok()?;
                }
                Some(v)
            }
            Files::Text(tb) => {
                let chapter = tb.chapters.get(text_chapter_index(real)?)?;
                Some(chapter_xhtml(&tb.title, chapter).into_bytes())
            }
        }
    }

    /// A plain-text book (the file's bytes; `stem` its file name without the
    /// extension, the title) as chapter documents. Each detected chapter is
    /// one document, its heading drawn as one; a chapter longer than
    /// [`PART_CHARS`] is cut at paragraphs into several, so that no page
    /// layout has to take in a whole book that has no headings.
    #[cfg(test)]
    fn from_text(bytes: &[u8], stem: &str) -> Epub {
        Self::from_text_with_input(bytes, stem, EncodingChoice::Auto, LanguageChoice::Auto)
            .expect("test text should open")
    }

    fn from_text_with_input(
        bytes: &[u8],
        stem: &str,
        encoding: EncodingChoice,
        language: LanguageChoice,
    ) -> Result<Epub, String> {
        const PART_CHARS: usize = 20_000;
        let (book, decoded_as, markup) =
            extract::txt::load_reader_parts(bytes, encoding, language)?;
        let lang = language.resolve(book.lang);
        let title = stem.trim().to_owned();
        let mut chapters = Vec::new();
        let mut spine: Vec<String> = Vec::new();
        let mut toc = Vec::new();
        let mut doc = |spine: &mut Vec<String>, paragraphs: Vec<String>, heading: bool| {
            let name = format!("text/{:05}.xhtml", spine.len() + 1);
            let korean_headings = if lang.is_ko() {
                paragraphs
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| extract::txt::is_korean_heading(p).then_some(i))
                    .collect()
            } else {
                Vec::new()
            };
            chapters.push(TextChapter {
                paragraphs,
                first_is_heading: heading && !markup,
                korean_headings,
                markup,
            });
            spine.push(name);
        };
        for section in book.sections {
            // The TXT loader keeps a chapter's heading line as its first paragraph.
            let heading = section.kind == SectionKind::Body
                && section.paragraphs.first() == Some(&section.label);
            toc.push(TocEntry {
                label: section.label,
                depth: 0,
                spine: spine.len(),
                fragment: None,
            });
            let total_paras = section.paragraphs.len();
            let mut chunk = Vec::new();
            let mut chars = 0usize;
            let mut first_chunk = true;
            for (i, p) in section.paragraphs.into_iter().enumerate() {
                chars += p.chars().count();
                chunk.push(p);
                if chars >= PART_CHARS && i + 1 < total_paras {
                    doc(
                        &mut spine,
                        std::mem::take(&mut chunk),
                        heading && first_chunk,
                    );
                    first_chunk = false;
                    chars = 0;
                }
            }
            if !chunk.is_empty() {
                doc(&mut spine, chunk, heading && first_chunk);
            }
        }
        if spine.is_empty() {
            doc(&mut spine, Vec::new(), false);
        }
        // The only entry of a book without headings says nothing.
        if toc.len() == 1 {
            toc.clear();
        }
        // Keep the old chunk boundaries and paragraph count. Saved places and
        // annotations already address this spine and its source character offsets.
        for (index, chapter) in chapters.iter().enumerate() {
            toc.extend(chapter.korean_headings.iter().map(|&i| TocEntry {
                label: chapter.paragraphs[i].clone(),
                depth: 0,
                spine: index,
                fragment: Some(txt_heading_id(i)),
            }));
        }
        toc.sort_by_key(|entry| entry.spine);
        let names = spine
            .iter()
            .map(|n| (n.to_lowercase(), n.clone()))
            .collect();
        Ok(Epub {
            files: Files::Text(TextBook {
                title: title.clone(),
                chapters,
            }),
            names,
            title,
            author: String::new(),
            subjects: Vec::new(),
            language: None,
            cover: None,
            text_encoding: Some(decoded_as.name()),
            spine,
            non_linear: Vec::new(),
            landmarks: HashMap::new(),
            toc,
            duchinese: false,
            duchinese_course: None,
            slow_chinese: false,
            duru: false,
            lang,
            overlays: HashMap::new(),
            unique_id: None,
            obfuscated_fonts: HashMap::new(),
            entry_limit: None,
        })
    }

    pub fn read_text(&self, name: &str) -> Option<String> {
        if let Files::Text(tb) = &self.files {
            let real = self.names.get(&name.to_lowercase())?;
            let chapter = tb.chapters.get(text_chapter_index(real)?)?;
            return Some(chapter_xhtml(&tb.title, chapter));
        }
        // EPUB 3.3 Core Media Type: standalone SVG spine documents wrap cleanly as an image page.
        if name.to_ascii_lowercase().ends_with(".svg") {
            let base = dir_of(name);
            let rel = name.strip_prefix(base).unwrap_or(name);
            return Some(format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><svg viewBox=\"0 0 100 100\"><image href=\"{rel}\"/></svg></body></html>"
            ));
        }
        self.read(name).map(|b| extract::epub::decode_markup(&b).0)
    }

    fn read_package(&mut self, language: LanguageChoice) -> Result<(), String> {
        let container = self
            .read_text("META-INF/container.xml")
            .ok_or("No META-INF/container.xml")?;
        let doc = roxmltree::Document::parse_with_options(&container, xml_opts())
            .map_err(|e| format!("container.xml: {e}"))?;
        let opf_path = doc
            .descendants()
            .find(|n| n.tag_name().name() == "rootfile")
            .and_then(|n| n.attribute("full-path"))
            .ok_or("No rootfile in container.xml")?
            .to_owned();
        let opf = self
            .read_text(&opf_path)
            .ok_or("Cannot read the package document")?;
        let doc = roxmltree::Document::parse_with_options(&opf, xml_opts())
            .map_err(|e| format!("{opf_path}: {e}"))?;
        let base = dir_of(&opf_path);
        self.title = doc
            .descendants()
            .find(|n| {
                n.tag_name().name() == "title"
                    && n.ancestors().any(|a| a.tag_name().name() == "metadata")
            })
            .or_else(|| doc.descendants().find(|n| n.tag_name().name() == "title"))
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim()
            .to_owned();
        self.author = extract_author(&doc);
        self.subjects = doc
            .descendants()
            .filter(|n| {
                n.tag_name().name() == "subject"
                    && n.ancestors().any(|a| a.tag_name().name() == "metadata")
            })
            .filter_map(|n| n.text().map(str::trim))
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .take(12)
            .map(str::to_owned)
            .collect();
        let uid_attr = doc
            .root_element()
            .attribute("unique-identifier")
            .map(str::to_owned);
        for identifier in doc.descendants().filter(|n| {
            n.tag_name().name() == "identifier"
                && n.ancestors().any(|a| a.tag_name().name() == "metadata")
        }) {
            let Some(text) = identifier.text().map(str::trim) else {
                continue;
            };
            if self.unique_id.is_none()
                || uid_attr
                    .as_deref()
                    .is_some_and(|want| identifier.attribute("id") == Some(want))
            {
                self.unique_id = Some(text.to_owned());
            }
            if let Some(parsed) = parse_duchinese_urn(text) {
                self.duchinese = true;
                self.duchinese_course = Some(parsed);
            } else {
                self.duchinese |= text.starts_with(DUCHINESE_ID_PREFIX);
            }
            self.slow_chinese |= text.starts_with(SLOW_CHINESE_ID_PREFIX);
            self.duru |= text.contains("두루책방") || text.contains("see-art.org");
        }
        for meta_text in doc
            .descendants()
            .filter(|n| {
                matches!(n.tag_name().name(), "publisher" | "creator" | "source")
                    && n.ancestors().any(|a| a.tag_name().name() == "metadata")
            })
            .filter_map(|n| n.text().map(str::trim))
        {
            if meta_text.contains("두루책방") || meta_text.contains("see-art.org") {
                self.duru = true;
            }
        }
        // id → (path, media type, properties)
        let mut manifest: HashMap<&str, (String, &str, &str)> = HashMap::new();
        for n in doc.descendants().filter(|n| n.tag_name().name() == "item") {
            if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
                manifest.insert(
                    id,
                    (
                        resolve(base, href),
                        n.attribute("media-type").unwrap_or(""),
                        n.attribute("properties").unwrap_or(""),
                    ),
                );
            }
        }
        self.cover = manifest
            .values()
            .find(|(_, media, props)| {
                media.starts_with("image/") && props.split_whitespace().any(|p| p == "cover-image")
            })
            .or_else(|| {
                let id = doc
                    .descendants()
                    .find(|n| {
                        n.tag_name().name() == "meta" && n.attribute("name") == Some("cover")
                    })?
                    .attribute("content")?;
                manifest
                    .get(id)
                    .filter(|(_, media, _)| media.starts_with("image/"))
            })
            .map(|(path, _, _)| path.clone());
        for n in doc.descendants().filter(|n| n.tag_name().name() == "item") {
            if let Some((page, _, _)) = n.attribute("id").and_then(|id| manifest.get(id))
                && let Some((smil, "application/smil+xml", _)) =
                    n.attribute("media-overlay").and_then(|id| manifest.get(id))
            {
                self.overlays.insert(page.clone(), smil.clone());
            }
        }
        let spine_node = doc.descendants().find(|n| n.tag_name().name() == "spine");
        for n in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "itemref")
        {
            let Some((path, mt, _)) = n.attribute("idref").and_then(|id| manifest.get(id)) else {
                continue;
            };
            let is_content = mt.contains("html") || *mt == "image/svg+xml" || mt.is_empty();
            if !is_content {
                continue;
            }
            if n.attribute("linear") == Some("no") {
                if !self.non_linear.contains(path) {
                    self.non_linear.push(path.clone());
                }
                continue;
            }
            self.spine.push(path.clone());
        }
        // Also keep any other HTML documents from the manifest (e.g. unspined footnotes)
        // in `non_linear` so internal hyperlinks can still resolve them, excluding the nav doc.
        for (path, mt, props) in manifest.values() {
            let is_nav = props.split_whitespace().any(|p| p == "nav");
            if mt.contains("html")
                && !is_nav
                && !self.spine.contains(path)
                && !self.non_linear.contains(path)
            {
                self.non_linear.push(path.clone());
            }
        }
        if self.spine.is_empty() {
            return Err("The book has no pages".into());
        }
        let langs: Vec<&str> = doc
            .descendants()
            .filter(|n| {
                n.tag_name().name() == "language"
                    && n.ancestors().any(|a| a.tag_name().name() == "metadata")
            })
            .filter_map(|n| n.text())
            .collect();
        self.language = langs.first().map(|lang| lang.trim().to_owned());
        self.lang = match language {
            LanguageChoice::Auto => {
                extract::epub::try_detect_lang_and_locale(
                    langs,
                    self.spine.iter().filter_map(|p| self.read_text(p)),
                )?
                .0
            }
            explicit => explicit.resolve(Lang::Zh),
        };
        let index: HashMap<&str, usize> = self
            .spine
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_str(), i))
            .collect();
        let nav = manifest
            .values()
            .find(|(_, _, props)| props.split_whitespace().any(|p| p == "nav"))
            .map(|(p, _, _)| p.clone());
        let mut toc = Vec::new();
        if let Some(nav) = nav
            && let Some(text) = self.read_text(&nav)
        {
            let nav_base = dir_of(&nav);
            toc = nav_toc(&text, nav_base, &index);
            self.landmarks = nav_landmarks(&text, nav_base, &index);
        }
        if self.landmarks.is_empty() {
            for r in doc.descendants().filter(|n| {
                n.tag_name().name() == "reference"
                    && n.ancestors().any(|a| a.tag_name().name() == "guide")
            }) {
                if let (Some(kind), Some(href)) = (r.attribute("type"), r.attribute("href")) {
                    let resolved = resolve(base, href);
                    if let Some(&sp) = index.get(resolved.as_str()) {
                        let key = match kind.to_ascii_lowercase().as_str() {
                            "text" | "start" => "bodymatter".to_owned(),
                            other => other.to_owned(),
                        };
                        self.landmarks.entry(key).or_insert((sp, fragment(href)));
                    }
                }
            }
        }
        if toc.is_empty() {
            let ncx = spine_node
                .and_then(|s| s.attribute("toc"))
                .and_then(|id| manifest.get(id))
                .map(|(p, _, _)| p.clone())
                .or_else(|| {
                    manifest
                        .values()
                        .find(|(_, mt, _)| *mt == "application/x-dtbncx+xml")
                        .map(|(p, _, _)| p.clone())
                });
            if let Some(ncx) = ncx
                && let Some(text) = self.read_text(&ncx)
            {
                toc = ncx_toc(&text, dir_of(&ncx), &index);
            }
        }
        self.toc = toc;
        Ok(())
    }
}

/// Extract the book's author(s) from OPF `<metadata>` `<dc:creator>` elements.
/// Prefers primary authors (`role="aut"` or unspecified role) over translators
/// or editors, falling back to any non-empty `<creator>` if none match.
fn extract_author(doc: &roxmltree::Document<'_>) -> String {
    let mut refined_roles: HashMap<&str, String> = HashMap::new();
    for meta in doc.descendants().filter(|n| {
        n.tag_name().name() == "meta"
            && n.attribute("property") == Some("role")
            && n.ancestors().any(|a| a.tag_name().name() == "metadata")
    }) {
        if let (Some(refines), Some(role)) = (meta.attribute("refines"), meta.text()) {
            let id = refines.trim().trim_start_matches('#');
            let role = role.trim().to_ascii_lowercase();
            if !id.is_empty() && !role.is_empty() {
                refined_roles.insert(id, role);
            }
        }
    }

    let mut primary = Vec::new();
    let mut all = Vec::new();
    for n in doc.descendants().filter(|n| {
        n.tag_name().name() == "creator" && n.ancestors().any(|a| a.tag_name().name() == "metadata")
    }) {
        let Some(name) = n.text().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !all.iter().any(|s: &String| s == name) {
            all.push(name.to_owned());
        }
        let opf_role = n
            .attributes()
            .find(|a| a.name() == "role")
            .map(|a| a.value().trim().to_ascii_lowercase());
        let role = opf_role.or_else(|| {
            n.attribute("id")
                .and_then(|id| refined_roles.get(id))
                .cloned()
        });
        if role.as_deref().is_none_or(|r| r == "aut") && !primary.iter().any(|s: &String| s == name)
        {
            primary.push(name.to_owned());
        }
    }
    let chosen = if primary.is_empty() { all } else { primary };
    if chosen.is_empty() {
        return String::new();
    }
    let cjk = chosen
        .iter()
        .any(|s| s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)));
    chosen.join(if cjk { "、" } else { ", " })
}

fn txt_heading_id(paragraph: usize) -> String {
    format!("txt-heading-{paragraph}")
}

/// One portion of a plain-text book as XHTML with indented paragraphs and headings.
fn chapter_xhtml(title: &str, chapter: &TextChapter) -> String {
    fn escape(s: &str, out: &mut String) {
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                c => out.push(c),
            }
        }
    }
    let mut out = String::with_capacity(
        chapter
            .paragraphs
            .iter()
            .map(|p| p.len() + 8)
            .sum::<usize>()
            + 400,
    );
    out.push_str(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>",
    );
    escape(title, &mut out);
    if chapter.markup {
        // Aozora texts write their indents (a leading U+3000) and headings'
        // placement themselves.
        out.push_str(
            "</title><style>p { margin: 0; text-indent: 0 } \
             h2, h3, h4 { margin: 1em 0; font-weight: bold } h2 { font-size: 1.4em } \
             h3 { font-size: 1.2em } h4 { font-size: 1.05em }</style></head><body>\n",
        );
        for p in &chapter.paragraphs {
            out.push_str(p);
            out.push('\n');
        }
        out.push_str("</body></html>\n");
        return out;
    }
    out.push_str(
        "</title><style>p { margin: 0 0 0.4em; text-indent: 2em } \
         h2 { font-size: 1.3em; margin: 0.5em 0 1.5em; text-align: center }</style></head><body>\n",
    );
    for (i, p) in chapter.paragraphs.iter().enumerate() {
        let anchored = chapter.korean_headings.binary_search(&i).is_ok();
        let tag = if anchored || (chapter.first_is_heading && i == 0) {
            "h2"
        } else {
            "p"
        };
        out.push('<');
        out.push_str(tag);
        if anchored {
            out.push_str(" id=\"");
            out.push_str(&txt_heading_id(i));
            out.push('"');
        }
        out.push('>');
        escape(p, &mut out);
        out.push_str("</");
        out.push_str(tag);
        out.push_str(">\n");
    }
    out.push_str("</body></html>\n");
    out
}

pub fn xml_opts<'a>() -> roxmltree::ParsingOptions<'a> {
    roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    }
}

pub fn dir_of(path: &str) -> &str {
    path.rfind('/').map(|i| &path[..=i]).unwrap_or("")
}

/// The text of a note, each paragraph on a line of its own.
fn note_text(note: scraper::ElementRef) -> String {
    fn walk(node: ego_tree::NodeRef<scraper::Node>, lines: &mut Vec<String>) {
        for child in node.children() {
            match child.value() {
                scraper::Node::Text(t) => {
                    if let Some(line) = lines.last_mut() {
                        line.push_str(t);
                    }
                }
                scraper::Node::Element(e) => match e.name() {
                    "rt" | "rp" | "rtc" | "script" | "style" => {}
                    "br" => lines.push(String::new()),
                    "p" | "div" | "li" | "ul" | "ol" | "dl" | "dt" | "dd" | "blockquote"
                    | "aside" | "section" | "table" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5"
                    | "h6" => {
                        lines.push(String::new());
                        walk(child, lines);
                        lines.push(String::new());
                    }
                    "td" | "th" => {
                        walk(child, lines);
                        if let Some(line) = lines.last_mut() {
                            line.push(' ');
                        }
                    }
                    _ => walk(child, lines),
                },
                _ => {}
            }
        }
    }
    let mut lines = vec![String::new()];
    walk(*note, &mut lines);
    lines
        .iter()
        .map(|l| extract::html::collapse(l.trim()))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `href` (relative to the directory `base_dir`, fragment dropped) as a ZIP path.
pub fn resolve(base_dir: &str, href: &str) -> String {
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

/// The fragment of an href, percent-decoded.
pub fn fragment(href: &str) -> Option<String> {
    let f = href.split_once('#')?.1;
    (!f.is_empty()).then(|| {
        percent_encoding::percent_decode_str(f)
            .decode_utf8_lossy()
            .into_owned()
    })
}

/// The system's fonts, for text in SVG images.
fn svg_fonts() -> Arc<fontdb::Database> {
    static FONTS: std::sync::OnceLock<Arc<fontdb::Database>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            if cfg!(target_os = "android") {
                db.load_fonts_dir("/system/fonts");
                db.set_serif_family("Noto Serif");
                db.set_sans_serif_family("Roboto");
                db.set_monospace_family("Droid Sans Mono");
            } else {
                db.load_system_fonts();
            }
            Arc::new(db)
        })
        .clone()
}

/// Rasterize an SVG XML document (inline `<svg>` or standalone `.svg` file)
/// to PNG bytes bounded to `max_dim` on its longest side.
pub fn rasterize_svg_to_png(svg_xml: &str, max_dim: u32) -> Option<Vec<u8>> {
    draw_svg(svg_xml, max_dim, &|_| None)
}

/// An inline `<svg>` written out by the HTML parser may lack the namespaces that
/// the whole document declared, and has HTML's `&nbsp;`.
fn standalone_svg(svg: &str) -> std::borrow::Cow<'_, str> {
    let Some(start) = svg.find("<svg") else {
        return svg.into();
    };
    let tag = &svg[start..svg[start..].find('>').map_or(svg.len(), |e| start + e)];
    let mut missing = String::new();
    if !tag.contains("xmlns=") {
        missing.push_str(r#" xmlns="http://www.w3.org/2000/svg""#);
    }
    if svg.contains("xlink:") && !svg.contains("xmlns:xlink=") {
        missing.push_str(r#" xmlns:xlink="http://www.w3.org/1999/xlink""#);
    }
    if missing.is_empty() && !svg.contains("&nbsp;") {
        return svg.into();
    }
    let at = start + "<svg".len();
    format!("{}{missing}{}", &svg[..at], &svg[at..])
        .replace("&nbsp;", "\u{a0}")
        .into()
}

/// The width and height an SVG image asks for.
pub fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let size = resvg::usvg::Tree::from_str(&standalone_svg(svg), &Default::default())
        .ok()?
        .size();
    Some((size.width(), size.height()))
}

/// `read`: the image file an `href` in it names. Files outside the book are
/// never read.
fn draw_svg(
    svg_xml: &str,
    max_dim: u32,
    read: &(dyn Fn(&str) -> Option<Vec<u8>> + Sync),
) -> Option<Vec<u8>> {
    use resvg::usvg::{ImageHrefResolver, ImageKind, Options, Tree};
    let mut opt = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(move |href, _| {
                let bytes = Arc::new(read(href)?);
                match bytes.as_slice() {
                    [0x89, b'P', b'N', b'G', ..] => Some(ImageKind::PNG(bytes)),
                    [0xFF, 0xD8, 0xFF, ..] => Some(ImageKind::JPEG(bytes)),
                    [b'G', b'I', b'F', ..] => Some(ImageKind::GIF(bytes)),
                    [b'R', b'I', b'F', b'F', ..] => Some(ImageKind::WEBP(bytes)),
                    _ => None,
                }
            }),
        },
        ..Options::default()
    };
    if svg_xml.contains("<text") {
        opt.fontdb = svg_fonts();
    }
    let tree = Tree::from_str(&standalone_svg(svg_xml), &opt).ok()?;
    let sz = tree.size();
    let w = sz.width();
    let h = sz.height();
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let scale = (max_dim as f32 / w.max(h)).clamp(0.1, 4.0);
    let pw = (w * scale).round().clamp(1.0, max_dim as f32) as u32;
    let ph = (h * scale).round().clamp(1.0, max_dim as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    let transform = tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

/// EPUB 3 navigation document: `<nav epub:type="landmarks">`.
fn nav_landmarks(
    text: &str,
    base: &str,
    index: &HashMap<&str, usize>,
) -> HashMap<String, (usize, Option<String>)> {
    let doc = scraper::Html::parse_document(&extract::html::expand_self_closing(text));
    let mut out = HashMap::new();
    let Some(nav) = doc
        .tree
        .root()
        .descendants()
        .filter_map(scraper::ElementRef::wrap)
        .find(|e| {
            e.value().name() == "nav"
                && e.value().attrs().any(|(k, v)| {
                    k.contains("type") && v.split_whitespace().any(|t| t == "landmarks")
                })
        })
    else {
        return out;
    };
    for a in nav
        .descendants()
        .filter_map(scraper::ElementRef::wrap)
        .filter(|e| e.value().name() == "a")
    {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let resolved = resolve(base, href);
        let Some(&sp) = index.get(resolved.as_str()) else {
            continue;
        };
        for (k, v) in a.value().attrs() {
            if k.contains("type") {
                for tok in v.split_whitespace() {
                    out.entry(tok.to_ascii_lowercase())
                        .or_insert((sp, fragment(href)));
                }
            }
        }
    }
    out
}

/// EPUB 3 navigation document: the `toc` nav's nested lists.
fn nav_toc(text: &str, base: &str, index: &HashMap<&str, usize>) -> Vec<TocEntry> {
    let doc = scraper::Html::parse_document(&extract::html::expand_self_closing(text));
    let navs: Vec<_> = doc
        .tree
        .root()
        .descendants()
        .filter_map(scraper::ElementRef::wrap)
        .filter(|e| e.value().name() == "nav")
        .collect();
    let Some(nav) = navs
        .iter()
        .find(|n| {
            n.value()
                .attrs()
                .any(|(k, v)| k.contains("type") && v.split_whitespace().any(|t| t == "toc"))
        })
        .or(navs.first())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    fn walk(
        e: scraper::ElementRef,
        depth: usize,
        base: &str,
        index: &HashMap<&str, usize>,
        out: &mut Vec<TocEntry>,
    ) {
        for c in e.children().filter_map(scraper::ElementRef::wrap) {
            match c.value().name() {
                "li" => {
                    if let Some(a) = c
                        .children()
                        .filter_map(scraper::ElementRef::wrap)
                        .find(|x| matches!(x.value().name(), "a" | "span"))
                    {
                        let label: String = a
                            .text()
                            .collect::<String>()
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if let Some(href) = a.value().attr("href")
                            && let Some(&spine) = index.get(resolve(base, href).as_str())
                            && !label.is_empty()
                        {
                            out.push(TocEntry {
                                label,
                                depth,
                                spine,
                                fragment: fragment(href),
                            });
                        }
                    }
                    walk(c, depth + 1, base, index, out);
                }
                "ol" | "ul" => walk(c, depth, base, index, out),
                _ => {}
            }
        }
    }
    for list in nav
        .children()
        .filter_map(scraper::ElementRef::wrap)
        .filter(|c| matches!(c.value().name(), "ol" | "ul"))
    {
        walk(list, 0, base, index, &mut out);
    }
    out
}

/// EPUB 2 NCX: navPoints, nested.
fn ncx_toc(text: &str, base: &str, index: &HashMap<&str, usize>) -> Vec<TocEntry> {
    let Ok(doc) = roxmltree::Document::parse_with_options(text, xml_opts()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    fn walk(
        n: roxmltree::Node,
        depth: usize,
        base: &str,
        index: &HashMap<&str, usize>,
        out: &mut Vec<TocEntry>,
    ) {
        for c in n.children().filter(|c| c.tag_name().name() == "navPoint") {
            let label = c
                .descendants()
                .find(|x| x.tag_name().name() == "text")
                .and_then(|x| x.text())
                .unwrap_or("")
                .trim()
                .to_owned();
            if let Some(src) = c
                .children()
                .find(|x| x.tag_name().name() == "content")
                .and_then(|x| x.attribute("src"))
                && let Some(&spine) = index.get(resolve(base, src).as_str())
                && !label.is_empty()
            {
                out.push(TocEntry {
                    label,
                    depth,
                    spine,
                    fragment: fragment(src),
                });
            }
            walk(c, depth + 1, base, index, out);
        }
    }
    if let Some(map) = doc.descendants().find(|n| n.tag_name().name() == "navMap") {
        walk(map, 0, base, index, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_book_chapters() {
        let text = "书名\n作者\n\n第一章 起\n　　他说：“<你好> & 再见。”\n　　第二段。\n第2章 承\n　　正文二。\n";
        let e = Epub::from_text(text.as_bytes(), "书名");
        assert_eq!(e.title, "书名");
        assert_eq!(e.spine.len(), 3);
        let labels: Vec<_> = e.toc.iter().map(|t| (t.label.as_str(), t.spine)).collect();
        assert_eq!(
            labels,
            [("Front matter", 0), ("第一章 起", 1), ("第2章 承", 2)]
        );
        let front = e.read_text(&e.spine[0]).unwrap();
        assert!(front.contains("<p>书名</p>") && !front.contains("<h2>"));
        let one = e.read_text(&e.spine[1]).unwrap();
        assert!(one.contains("<h2>第一章 起</h2>"), "{one}");
        assert!(
            one.contains("<p>他说：“&lt;你好&gt; &amp; 再见。”</p>"),
            "{one}"
        );
        assert!(one.contains("<p>第二段。</p>"));
        // Laid out like any EPUB chapter (which counts letters and digits).
        let ch = super::super::tree::build(&e, &e.spine[1], &mut Default::default());
        assert_eq!(ch.text_len, "第一章起他说你好再见第二段".chars().count());
    }

    #[test]
    fn long_text_chapter_is_cut_at_paragraphs() {
        let para = "这是一个很长的段落。".repeat(500); // 5,000 characters
        let text = format!("第一章 长\n{}", format!("{para}\n").repeat(9));
        let e = Epub::from_text(text.as_bytes(), "长");
        // 9 × 5,000 characters in parts of at least 20,000: 4 + 4 + 1.
        assert_eq!(e.spine.len(), 3);
        assert!(e.toc.is_empty(), "one chapter needs no contents");
        assert!(e.read_text(&e.spine[0]).unwrap().contains("<h2>"));
        assert!(!e.read_text(&e.spine[1]).unwrap().contains("<h2>"));
        let paras: usize = e
            .spine
            .iter()
            .map(|p| e.read_text(p).unwrap().matches("<p>").count())
            .sum();
        assert_eq!(paras, 9);
    }

    #[test]
    fn korean_text_headings_keep_legacy_positions_across_chunks() {
        let body = "오늘도 길을 걸었다. ".repeat(1_800);
        let text = format!(
            "프롤로그\n{body}\n제 1 장: 마을\n첫 번째 이야기다.\n2화의 제목은 무엇일까?\n2화 — 귀가\n집에 돌아왔다.\n외전 1\n다음 날이었다."
        );
        let legacy = Epub::from_text_with_input(
            text.as_bytes(),
            "소설",
            EncodingChoice::Auto,
            LanguageChoice::Chinese,
        )
        .unwrap();
        let book = Epub::from_text(text.as_bytes(), "소설");
        assert!(book.lang.is_ko());
        assert_eq!(book.spine, legacy.spine);
        let toc: Vec<_> = book
            .toc
            .iter()
            .map(|t| (t.label.as_str(), t.spine))
            .collect();
        assert_eq!(
            toc,
            [
                ("프롤로그", 0),
                ("제 1 장: 마을", 1),
                ("2화 — 귀가", 1),
                ("외전 1", 1)
            ]
        );
        for (i, path) in book.spine.iter().enumerate() {
            let before = crate::tree::build(&legacy, path, &mut Default::default());
            let after = crate::tree::build(&book, path, &mut Default::default());
            assert_eq!(after.chars, before.chars);
            for entry in book.toc.iter().filter(|e| e.spine == i) {
                let offset = after.source_anchors[entry.fragment.as_ref().unwrap()];
                let text: String = after.chars[offset as usize..].iter().collect();
                assert!(text.starts_with(&entry.label), "{text}");
            }
        }
    }

    #[test]
    fn aozora_text_reads_like_a_typeset_book() {
        let text = "羅生門\n芥川龍之介\n\n-------------------------------------------------------\n【テキスト中に現れる記号について】\n\n《》：ルビ\n（例）下人《げにん》\n-------------------------------------------------------\n\n［＃３字下げ］一［＃「一」は中見出し］\n\n　或日《あるひ》の暮方の事である。一人の下人《げにん》が、確かに［＃「確かに」に傍点］羅生門の下で雨やみを待っていた。\n［＃改ページ］\n［＃３字下げ］二［＃「二」は中見出し］\n　下人は※［＃「巢」の異体、U+5DE2、1-2］を見た。\n\n底本：「芥川龍之介全集１」ちくま文庫、筑摩書房\n";
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(text);
        let e = Epub::from_text(&bytes, "rashomon");
        assert!(e.lang.is_ja());
        let labels: Vec<_> = e.toc.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Front matter", "一", "二"]);
        let one = e.read_text(&e.spine[1]).unwrap();
        assert!(
            one.contains(
                "<div style=\"margin-inline-start: 3em;\"><h3 style=\"margin-block-start: 1em;\">一</h3></div>"
            ),
            "{one}"
        );
        assert!(one.contains("<ruby>下人<rt>げにん</rt></ruby>"), "{one}");
        assert!(
            one.contains("text-emphasis: filled sesame;\">確かに</span>"),
            "{one}"
        );
        assert!(!one.contains('［') && !one.contains('《'), "{one}");
        let two = e.read_text(&e.spine[2]).unwrap();
        assert!(
            two.contains("break-before: page") && two.contains("巢"),
            "{two}"
        );
        assert!(two.contains("data-yedu-uncounted"), "{two}");

        // The reader counts what analysis counts: base text, no ruby, no colophon.
        let book = extract::txt::load(&bytes, EncodingChoice::Auto);
        assert_eq!(book.title.as_deref(), Some("羅生門"));
        let analysed: usize = book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .flat_map(|p| p.chars())
            .filter(|&c| crate::tree::counted(Lang::Ja, c))
            .count();
        let read: u32 = e
            .spine
            .iter()
            .map(|p| crate::tree::build(&e, p, &mut Default::default()).han_len)
            .sum();
        assert_eq!(read as usize, analysed);
        assert!(
            !book
                .sections
                .iter()
                .flat_map(|s| &s.paragraphs)
                .any(|p| p.contains("底本"))
        );
    }

    #[test]
    fn empty_text_has_a_page() {
        let e = Epub::from_text(b"", "x");
        assert_eq!(e.spine.len(), 1);
        assert!(e.read_text(&e.spine[0]).is_some());
    }

    #[test]
    fn extracts_author_from_opf_metadata() {
        let opf = r##"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0">
  <metadata>
    <dc:title>活着</dc:title>
    <dc:creator id="c1">余华</dc:creator>
    <meta refines="#c1" property="role">aut</meta>
    <dc:creator id="c2">某译者</dc:creator>
    <meta refines="#c2" property="role">trl</meta>
  </metadata>
</package>"##;
        let doc = roxmltree::Document::parse_with_options(opf, xml_opts()).unwrap();
        assert_eq!(extract_author(&doc), "余华");

        let multi = r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/">
  <metadata>
    <dc:creator>鲁迅</dc:creator>
    <dc:creator>周作人</dc:creator>
  </metadata>
</package>"#;
        let doc = roxmltree::Document::parse_with_options(multi, xml_opts()).unwrap();
        assert_eq!(extract_author(&doc), "鲁迅、周作人");

        let latin = r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/">
  <metadata>
    <dc:creator>Jane Austen</dc:creator>
    <dc:creator>Someone Else</dc:creator>
  </metadata>
</package>"#;
        let doc = roxmltree::Document::parse_with_options(latin, xml_opts()).unwrap();
        assert_eq!(extract_author(&doc), "Jane Austen, Someone Else");
    }

    #[test]
    fn parses_desktop_and_android_duchinese_urns() {
        assert_eq!(
            parse_duchinese_urn("urn:hanstat:duchinese:124:sc"),
            Some((124, false))
        );
        assert_eq!(
            parse_duchinese_urn("urn:hanstat:duchinese:124:tc"),
            Some((124, true))
        );
        assert_eq!(
            parse_duchinese_urn("urn:hanstat:duchinese:999:simp"),
            Some((999, false))
        );
        assert_eq!(
            parse_duchinese_urn("urn:hanstat:duchinese:999:trad"),
            Some((999, true))
        );
        assert_eq!(
            parse_duchinese_urn("urn:hanstat:duchinese:10000000000000000001:simp"),
            Some((10000000000000000001, false))
        );
        assert_eq!(parse_duchinese_urn("urn:hanstat:slow-chinese:foo"), None);
    }

    /// A real TXT from `HANSTAT_TEST_TXT`: chapters and their text agree
    /// with the analysis's loader, and how long opening takes (it is done
    /// on the UI thread). Skipped without one.
    #[test]
    fn real_text_book() {
        let Some(p) = std::env::var_os("HANSTAT_TEST_TXT") else {
            return;
        };
        let p = std::path::Path::new(&p);
        let t = std::time::Instant::now();
        let e = Epub::open(p, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
        let open = t.elapsed();
        let book = extract::load(p, EncodingChoice::Auto).unwrap();
        assert_eq!(e.toc.len(), book.sections.len());
        let t = std::time::Instant::now();
        let mut sheets = Default::default();
        let reader: usize = e
            .spine
            .iter()
            .map(|s| super::super::tree::build(&e, s, &mut sheets).text_len)
            .sum();
        let build = t.elapsed();
        let analysis: usize = book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .map(|p| p.chars().filter(|c| c.is_alphanumeric()).count())
            .sum();
        eprintln!(
            "{}: open {open:?}, {} documents, {} toc entries, {reader} characters laid out in {build:?} (analysis {analysis})",
            p.display(),
            e.spine.len(),
            e.toc.len(),
        );
        assert_eq!(reader, analysis);
    }
}

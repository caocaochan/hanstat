mod analysis;
mod audio;
mod catalogues;
mod cut;
mod dict;
mod fonts;
mod gloss;
mod korean;
mod library;
mod library_stats;
mod vocab;
pub use audio::{
    AudioProfileSummary, BookAudioSummary, HbookImportResult, HbookInspectInfo, NativeAudioClip,
    NativeChapterAudio, SpokenSentence, azure_clip_filename, chapter_native_narration,
    chapter_spoken_sentences, export_hbook, import_hbook, inspect_hbook, record_azure_profile,
    scan_book_audio,
};
pub use catalogues::{
    DuChineseChapterInput, DuruEditionEntry, SlowChineseEpisodeEntry, SlowChineseTranscript,
    build_duchinese_epub, build_slow_chinese_epub, duru_catalogue_entries,
    parse_slow_chinese_archive, parse_slow_chinese_transcript,
};
pub use dict::{DictError, DictFreqBadge, DictInfo, DictLookupGroup, DictSense, DictionaryEngine};
pub use fonts::{
    FontDownload, FontDownloadFile, FontFaceInfo, FontFamilyInfo, font_downloads, scan_font_files,
};
pub use library::{
    CollectionReport, MarkReadPreview, ReadingPathBookInput, ReadingPathResult, ReadingPathStep,
    ShelfBookSummary, build_and_save_book_profile, compute_across_books_learned,
    compute_collection_report, compute_reading_path, preview_mark_read,
    reading_path_step_study_tsv, summarize_cached_profiles,
};
pub use vocab::{
    AnalyzedCharRow, AnalyzedGrammarRow, AnalyzedSectionRow, AnalyzedWordRow, BookAnalysisReport,
    BookAnalysisSession, CurriculumKind, CurriculumLevelMeta, HighlightSpan, KnownWordEntry,
    PinyinToneSpan, SuggestedWord, VocabMatcher, VocabSnapshotInput, WordKnowledgeStatus,
    curriculum_level_metas, fold_chinese_t2s, parse_imported_word_list, pinyin_tone_spans,
    word_level_badges,
};

use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::position::{BookPosition, ChapterOffsets};
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use hanstat_reading_core::search;
use hanstat_reading_core::style::{Align, Len};
use hanstat_reading_core::tree::{self, Block, BlockKind, Chapter, Child, Img, Inline, SheetCache};
use std::path::Path;
use std::sync::{Arc, Mutex};

uniffi::setup_scaffolding!();

/// Expand a dictionary lookup term into deduplicated script variants
/// (`original`, OpenCC Traditional->Simplified, OpenCC Simplified->Traditional).
#[uniffi::export]
pub fn lookup_variants(text: String) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(3);
    out.push(trimmed.to_string());
    let simp = fold_t2s(trimmed);
    if !out.contains(&simp) {
        out.push(simp);
    }
    let trad = fold_s2t(trimmed);
    if !out.contains(&trad) {
        out.push(trad);
    }
    out
}

#[derive(thiserror::Error, Debug, uniffi::Error)]
pub enum ReaderError {
    #[error("{detail}")]
    Open { detail: String },
    #[error("Chapter {spine} is outside this book")]
    MissingChapter { spine: u32 },
    #[error("Could not access the current chapter")]
    ChapterUnavailable,
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum TextEncoding {
    Auto,
    Utf8,
    Gb18030,
    Big5,
    EucKr,
    Utf16Le,
    Utf16Be,
}

impl From<TextEncoding> for EncodingChoice {
    fn from(value: TextEncoding) -> Self {
        match value {
            TextEncoding::Auto => Self::Auto,
            TextEncoding::Utf8 => Self::Utf8,
            TextEncoding::Gb18030 => Self::Gb18030,
            TextEncoding::Big5 => Self::Big5,
            TextEncoding::EucKr => Self::EucKr,
            TextEncoding::Utf16Le => Self::Utf16Le,
            TextEncoding::Utf16Be => Self::Utf16Be,
        }
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum TextLanguage {
    Auto,
    Chinese,
    Korean,
}

impl From<TextLanguage> for LanguageChoice {
    fn from(value: TextLanguage) -> Self {
        match value {
            TextLanguage::Auto => Self::Auto,
            TextLanguage::Chinese => Self::Chinese,
            TextLanguage::Korean => Self::Korean,
        }
    }
}

#[derive(uniffi::Record)]
pub struct ContentsEntry {
    pub label: String,
    pub depth: u32,
    pub spine: u32,
    pub fragment: Option<String>,
}

#[derive(uniffi::Record)]
pub struct BookInfo {
    pub title: String,
    pub author: String,
    pub korean: bool,
    pub traditional: bool,
    pub text_encoding: Option<String>,
    pub chapter_count: u32,
    pub contents: Vec<ContentsEntry>,
}

#[derive(uniffi::Record)]
pub struct RubyAnnotation {
    pub start: u32,
    pub end: u32,
    pub reading: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(uniffi::Record)]
pub struct ReaderImage {
    pub path: String,
    pub fit_page: bool,
    /// UTF-16 offset into `ChapterSource::text` where this image appears.
    pub offset: u32,
    pub inline: bool,
}

#[derive(uniffi::Record)]
pub struct ParagraphStyle {
    /// UTF-16 start offset of the paragraph segment in `ChapterSource::text`.
    pub start: u32,
    pub heading: bool,
    pub align: TextAlign,
    pub indent: bool,
    pub quote: bool,
    pub break_before: bool,
}

#[derive(uniffi::Record)]
pub struct ChapterSource {
    pub path: String,
    /// NUL marks non-rendered separators in the shared chapter indexing.
    pub text: String,
    /// Annotation offsets use UTF-16 for the Android text renderer.
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
    /// UTF-16 offsets where horizontal rules (`<hr>`) appear.
    pub rules: Vec<u32>,
    /// Per-paragraph layout conventions mapped by UTF-16 start offset.
    pub paragraphs: Vec<ParagraphStyle>,
}

#[derive(uniffi::Record)]
pub struct SourcePosition {
    pub spine: u32,
    pub source: u32,
}

#[derive(uniffi::Record)]
pub struct ReaderMatch {
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub excerpt: String,
}

pub(crate) struct CachedChapter {
    pub(crate) spine: u32,
    pub(crate) tree: Chapter,
    pub(crate) offsets: ChapterOffsets,
}

#[derive(Default)]
struct ChapterCache {
    sheets: SheetCache,
    current: Option<CachedChapter>,
}

#[derive(uniffi::Object)]
pub struct ReaderBook {
    epub: Epub,
    cache: Mutex<ChapterCache>,
    /// The file and options it was opened with: analysis reads the text
    /// again the way the desktop does (`extract`).
    source: (std::path::PathBuf, EncodingChoice, LanguageChoice),
}

#[uniffi::export]
impl ReaderBook {
    #[uniffi::constructor]
    pub fn open(
        path: String,
        encoding: TextEncoding,
        language: TextLanguage,
    ) -> Result<Arc<Self>, ReaderError> {
        let epub = Epub::open_bounded(Path::new(&path), encoding.into(), language.into())
            .map_err(|detail| ReaderError::Open { detail })?;
        Ok(Arc::new(Self {
            epub,
            cache: Mutex::default(),
            source: (path.into(), encoding.into(), language.into()),
        }))
    }

    pub fn info(&self) -> BookInfo {
        BookInfo {
            title: self.epub.title.clone(),
            author: self.epub.author.clone(),
            korean: self.epub.korean,
            traditional: self.epub.language.as_deref().is_some_and(|tag| {
                tag.split(['-', '_']).any(|part| {
                    ["Hant", "TW", "HK", "MO"]
                        .iter()
                        .any(|code| part.eq_ignore_ascii_case(code))
                })
            }),
            text_encoding: self.epub.text_encoding.map(str::to_owned),
            chapter_count: self.epub.spine.len() as u32,
            contents: self
                .epub
                .toc
                .iter()
                .map(|entry| ContentsEntry {
                    label: entry.label.clone(),
                    depth: entry.depth as u32,
                    spine: entry.spine as u32,
                    fragment: entry.fragment.clone(),
                })
                .collect(),
        }
    }

    pub fn cover(&self) -> Option<Vec<u8>> {
        self.epub
            .cover
            .as_deref()
            .and_then(|path| self.epub.read(path))
    }

    pub fn image(&self, path: String) -> Option<Vec<u8>> {
        self.epub.read(&path)
    }

    pub fn fragment_offset(
        &self,
        spine: u32,
        fragment: String,
    ) -> Result<Option<u32>, ReaderError> {
        self.with_chapter(spine, |_, chapter| {
            chapter
                .tree
                .source_anchors
                .get(&fragment)
                .and_then(|&offset| chapter.offsets.to_utf16(offset))
        })
    }

    pub fn source_excerpt(&self, position: SourcePosition) -> Result<Option<String>, ReaderError> {
        self.with_chapter(position.spine, |_, chapter| {
            chapter.tree.source_excerpt(position.source)
        })
    }

    pub fn chapter(&self, spine: u32) -> Result<ChapterSource, ReaderError> {
        self.with_chapter(spine, |path, chapter| {
            let mut annotations = ChapterDetails::default();
            annotations.block(
                &chapter.tree.root,
                &chapter.tree,
                &chapter.offsets,
                BlockContext::default(),
            );
            ChapterSource {
                path: path.to_owned(),
                text: chapter.tree.chars.iter().collect(),
                ruby: annotations.ruby,
                images: annotations.images,
                rules: annotations.rules,
                paragraphs: annotations.paragraphs,
            }
        })
    }

    pub fn source_position(
        &self,
        spine: u32,
        utf16: u32,
    ) -> Result<Option<SourcePosition>, ReaderError> {
        self.with_chapter(spine, |_, chapter| {
            chapter
                .offsets
                .to_source(utf16)
                .map(|source| SourcePosition { spine, source })
        })
    }

    pub fn utf16_offset(&self, position: SourcePosition) -> Result<Option<u32>, ReaderError> {
        let position = BookPosition {
            spine: position.spine,
            source: position.source,
        };
        self.with_chapter(position.spine, |_, chapter| {
            chapter.offsets.to_utf16(position.source)
        })
    }

    pub fn find(&self, query: String, max_results: u32) -> Vec<ReaderMatch> {
        let query = search::norm_query(&query);
        let limit = (max_results as usize).min(search::MAX_HITS);
        let mut results = Vec::new();
        if query.is_empty() || limit == 0 {
            return results;
        }
        // Search has its own style cache so it does not hold the visible chapter lock.
        let mut sheets = SheetCache::default();
        for (spine, path) in self.epub.spine.iter().enumerate() {
            let chapter = tree::build(&self.epub, path, &mut sheets);
            let hits = search::find(&chapter.chars, &query, limit - results.len());
            if hits.is_empty() {
                continue;
            }
            let offsets = ChapterOffsets::new(&chapter.chars);
            results.extend(hits.into_iter().filter_map(|range| {
                let start = (range.start as usize).saturating_sub(18);
                let end = (range.end as usize + 36).min(chapter.chars.len());
                let excerpt = chapter.chars[start..end]
                    .iter()
                    .map(|&ch| if ch == '\0' { ' ' } else { ch })
                    .collect();
                Some(ReaderMatch {
                    spine: spine as u32,
                    start: range.start,
                    end: range.end,
                    utf16_start: offsets.to_utf16(range.start)?,
                    utf16_end: offsets.to_utf16(range.end)?,
                    excerpt,
                })
            }));
            if results.len() == limit {
                break;
            }
        }
        results
    }
}

impl ReaderBook {
    pub(crate) fn extract_all_chapters_for_analysis(&self) -> Vec<(u32, String, String)> {
        let mut titles: Vec<Option<String>> = vec![None; self.epub.spine.len()];
        for entry in &self.epub.toc {
            if let Some(slot) = titles.get_mut(entry.spine)
                && slot.is_none()
                && !entry.label.trim().is_empty()
            {
                *slot = Some(entry.label.trim().to_owned());
            }
        }
        let mut sheets = SheetCache::default();
        self.epub
            .spine
            .iter()
            .enumerate()
            .map(|(idx, path)| {
                let chapter = tree::build(&self.epub, path, &mut sheets);
                let text: String = chapter
                    .chars
                    .iter()
                    .copied()
                    .filter(|&c| c != '\0')
                    .collect();
                let title = titles[idx]
                    .clone()
                    .unwrap_or_else(|| format!("Chapter {}", idx + 1));
                (idx as u32, title, text)
            })
            .collect()
    }

    pub(crate) fn epub_ref(&self) -> &Epub {
        &self.epub
    }

    pub(crate) fn with_chapter<T>(
        &self,
        spine: u32,
        run: impl FnOnce(&str, &CachedChapter) -> T,
    ) -> Result<T, ReaderError> {
        let path = self
            .epub
            .spine
            .get(spine as usize)
            .ok_or(ReaderError::MissingChapter { spine })?;
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| ReaderError::ChapterUnavailable)?;
        if let Some(chapter) = cache
            .current
            .as_ref()
            .filter(|chapter| chapter.spine == spine)
        {
            return Ok(run(path, chapter));
        }
        let tree = tree::build(&self.epub, path, &mut cache.sheets);
        let offsets = ChapterOffsets::new(&tree.chars);
        Ok(run(
            path,
            cache.current.insert(CachedChapter {
                spine,
                tree,
                offsets,
            }),
        ))
    }
}

#[derive(Clone, Copy)]
struct BlockContext {
    heading: bool,
    align: TextAlign,
    indent: bool,
    quote: bool,
    break_before: bool,
}

impl Default for BlockContext {
    fn default() -> Self {
        Self {
            heading: false,
            align: TextAlign::Start,
            indent: true,
            quote: false,
            break_before: false,
        }
    }
}

#[derive(Default)]
struct ChapterDetails {
    ruby: Vec<RubyAnnotation>,
    images: Vec<ReaderImage>,
    rules: Vec<u32>,
    paragraphs: Vec<ParagraphStyle>,
    cursor_src: u32,
    pending_break: bool,
}

impl ChapterDetails {
    fn utf16_cursor(&self, offsets: &ChapterOffsets) -> u32 {
        offsets.to_utf16(self.cursor_src).unwrap_or(0)
    }

    fn image(&mut self, img: &Img, offsets: &ChapterOffsets, inline: bool) {
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page: img.fit_page,
            offset: self.utf16_cursor(offsets),
            inline,
        });
    }

    fn advance_separator(&mut self, chars: &[char]) {
        if chars.get(self.cursor_src as usize) == Some(&'\0') {
            self.cursor_src += 1;
        }
    }

    fn record_paragraph(&mut self, src: u32, ctx: BlockContext, offsets: &ChapterOffsets) {
        let Some(start) = offsets.to_utf16(src) else {
            return;
        };
        if self.paragraphs.last().is_some_and(|p| p.start == start) {
            return;
        }
        let break_before = self.pending_break || ctx.break_before;
        self.pending_break = false;
        self.paragraphs.push(ParagraphStyle {
            start,
            heading: ctx.heading,
            align: ctx.align,
            indent: ctx.indent,
            quote: ctx.quote,
            break_before,
        });
    }

    fn block(
        &mut self,
        block: &Block,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        parent: BlockContext,
    ) {
        let style = &chapter.styles[block.style as usize];
        let align = match style.align {
            Align::Center => TextAlign::Center,
            Align::End => TextAlign::End,
            Align::Start | Align::Justify => TextAlign::Start,
        };
        let heading = parent.heading || block.heading;
        let quote = parent.quote
            || style.border[3].visible()
            || (!block.paragraph
                && !heading
                && matches!(style.margin[3], Len::Base(v) if v >= 1.2));
        let indent = if heading || align == TextAlign::Center || quote {
            false
        } else {
            match style.indent {
                Some(Len::Base(v)) => v > 0.05,
                Some(Len::Pct(v)) => v > 0.5,
                _ => block.paragraph || parent.indent,
            }
        };
        if style.break_before {
            self.pending_break = true;
        }
        let ctx = BlockContext {
            heading,
            align,
            indent,
            quote,
            break_before: false,
        };
        match &block.kind {
            BlockKind::Image(img) => self.image(img, offsets, false),
            BlockKind::Rule => self.rules.push(self.utf16_cursor(offsets)),
            BlockKind::Flow => {}
        }
        for child in &block.children {
            match child {
                Child::Block(child_block) => self.block(child_block, chapter, offsets, ctx),
                Child::Inline(items) => self.inlines(items, chapter, offsets, ctx),
            }
            self.advance_separator(&chapter.chars);
        }
    }

    fn inlines(
        &mut self,
        items: &[Inline],
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        ctx: BlockContext,
    ) {
        let mut open_ruby = None;
        let mut at_segment_start = true;
        for item in items {
            match item {
                Inline::RubyStart { annotation, .. } => open_ruby = Some((annotation, None, None)),
                Inline::Text { text, src, .. } => {
                    if !text.is_empty() {
                        if at_segment_start {
                            self.record_paragraph(*src, ctx, offsets);
                            at_segment_start = false;
                        }
                        self.cursor_src = *src + text.chars().count() as u32;
                    }
                    if let Some((_, start, end)) = &mut open_ruby {
                        start.get_or_insert(*src);
                        *end = Some(*src + text.chars().count() as u32);
                    }
                }
                Inline::Break => {
                    self.advance_separator(&chapter.chars);
                    at_segment_start = true;
                }
                Inline::RubyEnd => {
                    if let Some((reading, Some(start), Some(end))) = open_ruby.take()
                        && let (Some(start), Some(end)) =
                            (offsets.to_utf16(start), offsets.to_utf16(end))
                    {
                        self.ruby.push(RubyAnnotation {
                            start,
                            end,
                            reading: reading.clone(),
                        });
                    }
                }
                Inline::Image { img, .. } => self.image(img, offsets, true),
                Inline::Box { items, .. } => self.inlines(items, chapter, offsets, ctx),
                Inline::Anchor(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn write_stored_zip(path: &std::path::Path, entries: &[(&str, &[u8])]) {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for &(name, data) in entries {
            let offset = out.len() as u32;
            let crc = crc32(data);
            let len = data.len() as u32;
            let name_bytes = name.as_bytes();
            let name_len = name_bytes.len() as u16;
            out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(data);

            central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&name_len.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let central_offset = out.len() as u32;
        let central_len = central.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&central_len.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn mixed_content_chapter_preserves_images_rules_and_paragraph_styles() {
        let path = std::env::temp_dir().join(format!(
            "yedu-mixed-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>图文混合</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="img1" href="fig1.png" media-type="image/png"/><item id="img2" href="fig2.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/></spine></package>"#.as_bytes(),
                ),
                (
                    "ch1.xhtml",
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h2>第一章 渡口</h2><p>正文𠀀<ruby>雾<rt>wù</rt></ruby>起。</p><div><img src=\"fig1.png\" style=\"display:block\"/></div><hr/><blockquote style=\"margin-left:2em\"><p>引文一句。</p></blockquote><p style=\"text-align:center;text-indent:0\">尾声</p><div><img src=\"fig2.png\" style=\"display:block\"/></div></body></html>".as_bytes(),
                ),
                ("fig1.png", b"PNG"),
                ("fig2.png", b"PNG"),
            ],
        );

        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let ch = book.chapter(0).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(ch.images.len(), 2);
        assert_eq!(ch.images[0].path, "fig1.png");
        assert_eq!(ch.images[1].path, "fig2.png");
        assert_eq!(ch.rules.len(), 1);

        let quote_start = ch.text.find("引文一句").unwrap();
        let quote_utf16 = ch.text[..quote_start].encode_utf16().count() as u32;
        assert_eq!(ch.images[0].offset, quote_utf16);
        assert_eq!(ch.rules[0], quote_utf16);
        assert!(ch.images[1].offset >= ch.text.encode_utf16().count() as u32 - 1);

        // Paragraph styles match heading, body, quote, and centered tail.
        assert!(ch.paragraphs.len() >= 4);
        assert!(ch.paragraphs[0].heading);
        assert!(!ch.paragraphs[0].indent);
        assert!(!ch.paragraphs[1].heading);
        assert!(ch.paragraphs[1].indent);
        assert!(ch.paragraphs[2].quote);
        assert!(!ch.paragraphs[2].indent);
        assert_eq!(ch.paragraphs[3].align, TextAlign::Center);
        assert!(!ch.paragraphs[3].indent);

        // Ruby and source offsets remain exact across supplementary CJK character 𠀀.
        let ruby = ch.ruby.first().unwrap();
        let utf16: Vec<u16> = ch.text.encode_utf16().collect();
        let base = String::from_utf16(&utf16[ruby.start as usize..ruby.end as usize]).unwrap();
        assert_eq!(base, "雾");
        assert_eq!(ruby.reading, "wù");
        let pos = book.source_position(0, quote_utf16).unwrap().unwrap();
        assert_eq!(book.utf16_offset(pos).unwrap(), Some(quote_utf16));
    }

    #[test]
    fn lookup_variants_folds_traditional_and_simplified() {
        assert_eq!(
            lookup_variants("我們說話".into()),
            vec!["我們說話".to_string(), "我们说话".to_string()]
        );
        assert_eq!(
            lookup_variants("以后头发".into()),
            vec!["以后头发".to_string(), "以後頭髮".to_string()]
        );
        assert_eq!(
            lookup_variants("겨울 바다".into()),
            vec!["겨울 바다".to_string()]
        );
        assert!(lookup_variants("   ".into()).is_empty());
    }

    #[test]
    fn dictionary_engine_imports_and_looks_up_multiple_dictionaries() {
        let root =
            std::env::temp_dir().join(format!("hanstat_android_dict_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_a = root.join("a.zip");
        let zip_b = root.join("b.zip");
        write_stored_zip(
            &zip_a,
            &[
                (
                    "index.json",
                    br#"{"title":"Dict A","format":3,"revision":"2026.12","sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["渡口","dùkǒu","n","",10,["ferry crossing","river pier"],1,""],["薄霧","bówù","n","",5,[{"type":"structured-content","content":{"tag":"ul","content":[{"tag":"li","content":"thin mist"},{"tag":"li","content":"light fog"}]}}],2,""]]"#.as_bytes(),
                ),
                (
                    "term_meta_bank_1.json",
                    r##"[["渡口","freq",{"value":1842,"displayValue":"#1842"}]]"##.as_bytes(),
                ),
            ],
        );
        write_stored_zip(
            &zip_b,
            &[
                (
                    "index.json",
                    br#"{"title":"Dict B","format":3,"revision":"2026.12","sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["渡口","dùkǒu","n","",20,["river crossing"],1,""]]"#.as_bytes(),
                ),
            ],
        );

        let engine =
            DictionaryEngine::open(root.join("store").to_string_lossy().into_owned()).unwrap();
        let a = engine
            .import_zip(zip_a.to_string_lossy().into_owned())
            .unwrap();
        let b = engine
            .import_zip(zip_b.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(a.term_count, 2);
        assert_eq!(a.freq_count, 1);
        assert_eq!(b.term_count, 1);

        // Longest-prefix + frequency badge + priority order.
        let hits = engine.lookup("渡口就只剩下".into());
        assert_eq!(hits[0].term, "渡口");
        assert_eq!(hits[0].freqs[0].display, "#1842");
        assert_eq!(hits[0].senses.len(), 2);
        assert_eq!(hits[0].senses[0].dictionary_title, "Dict A");
        assert_eq!(hits[0].senses[1].dictionary_title, "Dict B");

        // OpenCC S->T folding + structured-content flattening.
        let mist = engine.lookup("薄雾起时".into());
        assert_eq!(mist[0].term, "薄霧");
        assert_eq!(mist[0].senses[0].glosses, vec!["thin mist", "light fog"]);

        // Reorder and disable.
        engine.move_dictionary(b.id.clone(), -1).unwrap();
        let reordered = engine.lookup("渡口".into());
        assert_eq!(reordered[0].senses[0].dictionary_title, "Dict B");

        engine.set_enabled(a.id.clone(), false).unwrap();
        assert!(engine.lookup("薄雾".into()).is_empty());
        engine.set_enabled(a.id.clone(), true).unwrap();
        assert_eq!(engine.lookup("薄雾".into())[0].term, "薄霧");

        // Remove.
        engine.remove(b.id).unwrap();
        assert_eq!(engine.list().len(), 1);
        drop(engine);
        let _ = std::fs::remove_dir_all(&root);
    }
}

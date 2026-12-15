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
mod script;
pub use script::ScriptTarget;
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
    CollectionReport, MarkReadPreview, ReadingPathBookInput, ReadingPathOptions, ReadingPathResult,
    ReadingPathStep, ShelfBookSummary, build_and_save_book_profile, compute_across_books_learned,
    compute_collection_report, compute_reading_path, compute_reading_path_v2, preview_mark_read,
    reading_path_step_study_tsv, reading_path_step_study_tsv_v2, summarize_cached_profiles,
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
use hanstat_reading_core::style::{Align, Display, Emphasis, Family, Float, Len, Style, VAlign};
use hanstat_reading_core::tree::{
    self, Block, BlockKind, Chapter, Child, Img, Inline, LinkTarget, SheetCache,
};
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
    /// CSS width/height in multiples of the reader's text size; 0: auto.
    pub width: f32,
    /// CSS width as a fraction of page width (0..1); 0: auto.
    pub width_pct: f32,
    pub height: f32,
    /// CSS height as a fraction of page height (0..1); 0: auto.
    pub height_pct: f32,
    /// CSS max-width as a fraction of page width (0..1); 0: auto.
    pub max_width_pct: f32,
    /// CSS float: 0 = none, 1 = left, 2 = right.
    pub float_side: u8,
}

/// How the book's CSS sets a run of text (the desktop reader draws the same).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TextLook {
    /// Font size, a multiple of the reader's text size.
    pub scale: f32,
    pub bold: bool,
    pub italic: bool,
    /// CSS `opacity` (0–1), multiplied down from the ancestors.
    pub opacity: f32,
    /// CSS `letter-spacing`, a multiple of this text's own font size.
    pub letter_spacing: f32,
    /// CSS `color` as 0xAARRGGBB; None = theme ink.
    pub color: Option<u32>,
    /// Inline CSS `background-color` as 0xAARRGGBB; None = transparent.
    pub background: Option<u32>,
    pub underline: bool,
    pub strike: bool,
    /// CSS `text-emphasis`: "" = none, "\u{0001}" = auto filled, "\u{0002}" = auto open, else mark.
    pub emphasis: String,
    /// CSS `text-emphasis-color` as 0xAARRGGBB; None = current text color.
    pub emphasis_color: Option<u32>,
    pub emphasis_under: bool,
    /// CSS `vertical-align`: 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
    /// CSS `font-family` slot: 0 = default, 1 = serif, 2 = sans, 3 = kai.
    pub family: u8,
    /// CSS `text-combine-upright` (tate-chu-yoko in vertical text).
    pub combine: bool,
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            scale: 1.0,
            bold: false,
            italic: false,
            opacity: 1.0,
            letter_spacing: 0.0,
            color: None,
            background: None,
            underline: false,
            strike: false,
            emphasis: String::new(),
            emphasis_color: None,
            emphasis_under: false,
            valign: 0,
            family: 0,
            combine: false,
        }
    }
}

fn emphasis_code(e: &Emphasis) -> String {
    match e {
        Emphasis::None => String::new(),
        Emphasis::Auto(false) => "\u{0001}".to_owned(),
        Emphasis::Auto(true) => "\u{0002}".to_owned(),
        Emphasis::Mark(m) => (*m).to_owned(),
        Emphasis::Custom(m) => m.to_string(),
    }
}

impl TextLook {
    fn of(style: &Style, include_bg: bool) -> Self {
        let scale = if style.font.is_finite() && style.font > 0.0 {
            style.font.clamp(0.4, 4.0)
        } else {
            1.0
        };
        let spacing = if style.font > 0.0 {
            style.letter_spacing / style.font
        } else {
            0.0
        };
        let valign = match style.valign {
            VAlign::Baseline => 0,
            VAlign::Super => 1,
            VAlign::Sub => 2,
        };
        let family = match style.family {
            Family::Default => 0,
            Family::Serif => 1,
            Family::Sans => 2,
            Family::Kai => 3,
        };
        Self {
            scale,
            bold: style.weight >= 600,
            italic: style.italic,
            opacity: style.opacity.clamp(0.0, 1.0),
            letter_spacing: if spacing.is_finite() {
                spacing.clamp(-0.2, 2.0)
            } else {
                0.0
            },
            color: style.color.map(|c| {
                let [r, g, b, a] = c.to_srgba_unmultiplied();
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
            }),
            background: if include_bg {
                style.background.map(|c| {
                    let [r, g, b, a] = c.to_srgba_unmultiplied();
                    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                })
            } else {
                None
            },
            underline: style.underline,
            strike: style.strike,
            emphasis: emphasis_code(&style.emphasis),
            emphasis_color: style.emphasis_color.map(|c| {
                let [r, g, b, a] = c.to_srgba_unmultiplied();
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
            }),
            emphasis_under: style.emphasis_under,
            valign,
            family,
            combine: style.combine,
        }
    }

    fn same(&self, other: &Self) -> bool {
        (self.scale - other.scale).abs() < 0.005
            && self.bold == other.bold
            && self.italic == other.italic
            && (self.opacity - other.opacity).abs() < 0.005
            && (self.letter_spacing - other.letter_spacing).abs() < 0.005
            && self.color == other.color
            && self.background == other.background
            && self.underline == other.underline
            && self.strike == other.strike
            && self.emphasis == other.emphasis
            && self.emphasis_color == other.emphasis_color
            && self.emphasis_under == other.emphasis_under
            && self.valign == other.valign
            && self.family == other.family
            && self.combine == other.combine
    }
}

/// Inline text set differently from its paragraph (`<b>`, `<span style=…>`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct StyledRun {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
    pub look: TextLook,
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
    /// The paragraph's own text look; `runs` differ from it.
    pub look: TextLook,
    pub runs: Vec<StyledRun>,
    /// CSS `line-height` as a factor of the font size; 0: the reader's.
    pub line_height: f32,
    /// The book's space before the paragraph (CSS margins, collapsed, and
    /// padding), in multiples of the reader's text size …
    pub space_before: f32,
    /// … and as a fraction of the page width (percentage margins).
    pub space_before_pct: f32,
    /// A text paragraph: the reader's paragraph spacing follows it, as on
    /// the desktop; else the book's margins do (headings, title pages).
    pub reader_gap: bool,
    /// Side margins and padding of the enclosing blocks, in multiples of
    /// the reader's text size.
    pub inset_start: f32,
    pub inset_end: f32,
    /// Shown but never counted (an author's note, `Block::uncounted`):
    /// reading stats leave its letters out.
    pub uncounted: bool,
    /// CSS `break-after: page`.
    pub break_after: bool,
    /// Block CSS background colour (0xAARRGGBB).
    pub background: Option<u32>,
    /// Block CSS border colour (0xAARRGGBB); None = border/ink colour.
    pub border_color: Option<u32>,
    /// Block CSS border widths (top, right, bottom, left) in base units.
    pub border_top: f32,
    pub border_right: f32,
    pub border_bottom: f32,
    pub border_left: f32,
    /// Block CSS `border-radius` in base units.
    pub border_radius: f32,
    /// Inner vertical padding for boxed blocks (background or border), in base units.
    pub pad_top: f32,
    pub pad_bottom: f32,
    /// HTML `<li>` (`Display::ListItem`).
    pub list_item: bool,
}

/// An internal `<a href>` link inside a chapter pointing to another chapter or footnote anchor.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ChapterLink {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
    pub spine: u32,
    pub fragment: Option<String>,
}

/// A horizontal rule (`<hr>`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReaderRule {
    /// UTF-16 offset into `ChapterSource::text`.
    pub offset: u32,
    /// CSS width in multiples of the reader's text size; 0: not given.
    pub width: f32,
    /// CSS width as a fraction of the page width; 0: not given.
    pub width_pct: f32,
    /// Line thickness in multiples of the reader's text size.
    pub thickness: f32,
    pub opacity: f32,
    /// Space before, as for [`ParagraphStyle`].
    pub space_before: f32,
    pub space_before_pct: f32,
    pub inset_start: f32,
    pub inset_end: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SpoilerRange {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
}

#[derive(uniffi::Record)]
pub struct ChapterSource {
    pub path: String,
    /// NUL marks non-rendered separators in the shared chapter indexing.
    pub text: String,
    /// Annotation offsets use UTF-16 for the Android text renderer.
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
    /// Horizontal rules (`<hr>`) and where they appear.
    pub rules: Vec<ReaderRule>,
    /// Per-paragraph layout conventions mapped by UTF-16 start offset.
    pub paragraphs: Vec<ParagraphStyle>,
    /// Spoiler/translation ranges (UTF-16 offsets, e.g. DuChinese English translations).
    pub spoiler_ranges: Vec<SpoilerRange>,
    /// Internal EPUB `<a href>` chapter and footnote links.
    pub links: Vec<ChapterLink>,
    /// The book's own text while `text` shows the other script (same offsets):
    /// lookups, word marks and Anki sentences read this.
    pub original: Option<String>,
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

const CHAPTER_CACHE_CAP: usize = 3;

#[derive(Default)]
struct ChapterCache {
    sheets: SheetCache,
    /// Small LRU (most-recently-used at the back) so prefetching `N+1` does
    /// not evict the active chapter `N` or `N-1`.
    entries: Vec<CachedChapter>,
}

#[derive(uniffi::Object)]
pub struct ReaderBook {
    epub: Epub,
    cache: Mutex<ChapterCache>,
    /// The file and options it was opened with: analysis reads the text
    /// again the way the desktop does (`extract`).
    source: (std::path::PathBuf, EncodingChoice, LanguageChoice),
    script: Mutex<script::ScriptSlot>,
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
            script: Mutex::default(),
        }))
    }

    pub fn info(&self) -> BookInfo {
        BookInfo {
            title: self.epub.title.clone(),
            author: self.epub.author.clone(),
            korean: self.epub.lang.is_ko(),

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
        let spine_paths = &self.epub.spine;
        self.with_chapter(spine, |path, chapter| {
            let mut annotations = ChapterDetails::default();
            annotations.block(
                &chapter.tree.root,
                &chapter.tree,
                &chapter.offsets,
                spine_paths,
                BlockContext::default(),
            );
            let mut text: String = chapter.tree.chars.iter().collect();
            let original = self
                .shown_text(spine, chapter.tree.chars.len())
                .map(|shown| std::mem::replace(&mut text, shown));
            let text_utf16_len = text.encode_utf16().count() as u32;
            let spoiler_ranges = chapter
                .tree
                .spoiler_ranges
                .iter()
                .filter_map(|r| {
                    let start = chapter.offsets.to_utf16(r.start)?;
                    let end = chapter
                        .offsets
                        .to_utf16(r.end)
                        .unwrap_or(text_utf16_len)
                        .min(text_utf16_len);
                    (end > start).then_some(SpoilerRange { start, end })
                })
                .collect();
            ChapterSource {
                path: path.to_owned(),
                text,
                ruby: annotations.ruby,
                images: annotations.images,
                rules: annotations.rules,
                paragraphs: annotations.paragraphs,
                spoiler_ranges,
                links: annotations.links,
                original,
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
            let shown: Option<Vec<char>> = self
                .shown_text(spine as u32, chapter.chars.len())
                .map(|s| s.chars().collect());
            let shown_chars = shown.as_deref().unwrap_or(&chapter.chars);
            results.extend(hits.into_iter().filter_map(|range| {
                let start = (range.start as usize).saturating_sub(18);
                let end = (range.end as usize + 36).min(chapter.chars.len());
                let excerpt = shown_chars[start..end]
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

    /// Counted characters (Han or Hangul, excluding uncounted author notes) per spine chapter.
    pub fn chapter_char_counts(&self) -> Vec<u32> {
        let mut sheets = SheetCache::default();
        self.epub
            .spine
            .iter()
            .map(|path| {
                let chapter = tree::build(&self.epub, path, &mut sheets);
                chapter
                    .chars
                    .iter()
                    .enumerate()
                    .filter(|&(idx, &c)| chapter.counts_at(idx as u32, c))
                    .count() as u32
            })
            .collect()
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
        if let Some(pos) = cache.entries.iter().position(|c| c.spine == spine) {
            let last = cache.entries.len() - 1;
            if pos != last {
                let hit = cache.entries.remove(pos);
                cache.entries.push(hit);
            }
            return Ok(run(path, cache.entries.last().unwrap()));
        }
        let tree = tree::build(&self.epub, path, &mut cache.sheets);
        let offsets = ChapterOffsets::new(&tree.chars);
        if cache.entries.len() >= CHAPTER_CACHE_CAP {
            cache.entries.remove(0);
        }
        cache.entries.push(CachedChapter {
            spine,
            tree,
            offsets,
        });
        Ok(run(path, cache.entries.last().unwrap()))
    }
}

#[derive(Clone, Copy)]
struct BlockContext {
    heading: bool,
    align: TextAlign,
    indent: bool,
    quote: bool,
    break_before: bool,
    break_after: bool,
    /// A text paragraph's block (desktop `paragraph_kind`): reader spacing.
    reader_gap: bool,
    inset_start: f32,
    inset_end: f32,
    line_height: f32,
    uncounted: bool,
    background: Option<u32>,
    border_color: Option<u32>,
    border_top: f32,
    border_right: f32,
    border_bottom: f32,
    border_left: f32,
    border_radius: f32,
    pad_top: f32,
    pad_bottom: f32,
    list_item: bool,
}

impl Default for BlockContext {
    fn default() -> Self {
        Self {
            heading: false,
            align: TextAlign::Start,
            indent: true,
            quote: false,
            break_before: false,
            break_after: false,
            reader_gap: true,
            inset_start: 0.0,
            inset_end: 0.0,
            line_height: 0.0,
            uncounted: false,
            background: None,
            border_color: None,
            border_top: 0.0,
            border_right: 0.0,
            border_bottom: 0.0,
            border_left: 0.0,
            border_radius: 0.0,
            pad_top: 0.0,
            pad_bottom: 0.0,
            list_item: false,
        }
    }
}

/// Vertical space waiting for the next paragraph or rule: CSS margins
/// collapse (the largest positive plus the most negative), padding doesn't.
#[derive(Default)]
struct PendingSpace {
    fixed: f32,
    pos: f32,
    neg: f32,
    pct: f32,
}

impl PendingSpace {
    fn margin(&mut self, len: Len) {
        match len {
            Len::Base(v) if v.is_finite() && v >= 0.0 => self.pos = self.pos.max(v),
            Len::Base(v) if v.is_finite() => self.neg = self.neg.min(v),
            Len::Pct(p) if p.is_finite() && p > 0.0 => self.pct = self.pct.max(p / 100.0),
            _ => {}
        }
    }

    fn padding(&mut self, pad: f32) {
        if pad > 0.0 {
            self.fixed += self.pos + self.neg + pad;
            self.pos = 0.0;
            self.neg = 0.0;
        }
    }

    fn take(&mut self) -> (f32, f32) {
        let base = (self.fixed + self.pos + self.neg).clamp(0.0, 40.0);
        let pct = self.pct.clamp(0.0, 0.6);
        *self = Self::default();
        (base, pct)
    }
}

/// A block whose text the reader spaces with its paragraph spacing, as the
/// desktop's `paragraph_kind`: a flow block with text, not a heading, no
/// background or border.
fn text_paragraph(block: &Block, style: &Style) -> bool {
    if !matches!(block.kind, BlockKind::Flow)
        || block.heading
        || style.background.is_some()
        || style.border.iter().any(|b| b.visible())
    {
        return false;
    }
    let (mut any_inline, mut text, mut link_text, mut other) = (false, false, false, false);
    for child in &block.children {
        let Child::Inline(items) = child else {
            continue;
        };
        any_inline = true;
        for item in items {
            match item {
                Inline::Text { text: t, link, .. } if !t.trim().is_empty() => {
                    if link.is_some() {
                        link_text = true;
                    } else {
                        text = true;
                    }
                }
                Inline::Image { .. } | Inline::Box { .. } | Inline::RubyStart { .. } => {
                    other = true
                }
                _ => {}
            }
        }
    }
    // Text, or a blank line (`<p>　　</p>`, `<p><br/></p>`), which the
    // reader folds into its spacing; a contents entry (only a link) keeps
    // the book's spacing.
    any_inline && (text || (!link_text && !other))
}

fn base_len(len: Len) -> f32 {
    match len {
        Len::Base(v) if v.is_finite() => v,
        _ => 0.0,
    }
}

#[derive(Default)]
struct ChapterDetails {
    ruby: Vec<RubyAnnotation>,
    images: Vec<ReaderImage>,
    rules: Vec<ReaderRule>,
    paragraphs: Vec<ParagraphStyle>,
    links: Vec<ChapterLink>,
    cursor_src: u32,
    pending_break: bool,
    space: PendingSpace,
}

impl ChapterDetails {
    fn utf16_cursor(&self, offsets: &ChapterOffsets) -> u32 {
        offsets.to_utf16(self.cursor_src).unwrap_or(0)
    }

    fn image(&mut self, img: &Img, style: &Style, offsets: &ChapterOffsets, inline: bool) {
        if !inline {
            // Images keep the reader's own space around them.
            self.space = PendingSpace::default();
        }
        let (width, width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_w {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        let (height, height_pct) = match style.height {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => match img.attr_h {
                Some(px) if px.is_finite() && px > 0.0 && !img.fit_page => (px / 16.0, 0.0),
                _ => (0.0, 0.0),
            },
        };
        let max_width_pct = match style.max_width {
            Len::Pct(p) if p.is_finite() && p > 0.0 => (p / 100.0).min(1.0),
            _ => 0.0,
        };
        let float_side = match style.float {
            Float::None => 0,
            Float::Left => 1,
            Float::Right => 2,
        };
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page: img.fit_page,
            offset: self.utf16_cursor(offsets),
            inline,
            width,
            width_pct,
            height,
            height_pct,
            max_width_pct,
            float_side,
        });
    }

    fn advance_separator(&mut self, chars: &[char]) {
        if chars.get(self.cursor_src as usize) == Some(&'\0') {
            self.cursor_src += 1;
        }
    }

    fn record_paragraph(
        &mut self,
        src: u32,
        ctx: BlockContext,
        look: &TextLook,
        offsets: &ChapterOffsets,
    ) {
        let Some(start) = offsets.to_utf16(src) else {
            return;
        };
        if self.paragraphs.last().is_some_and(|p| p.start == start) {
            return;
        }
        let break_before = self.pending_break || ctx.break_before;
        self.pending_break = false;
        let (space_before, space_before_pct) = self.space.take();
        self.paragraphs.push(ParagraphStyle {
            start,
            heading: ctx.heading,
            align: ctx.align,
            indent: ctx.indent,
            quote: ctx.quote,
            break_before,
            look: look.clone(),
            runs: Vec::new(),
            line_height: ctx.line_height,
            space_before,
            space_before_pct,
            reader_gap: ctx.reader_gap,
            inset_start: ctx.inset_start,
            inset_end: ctx.inset_end,
            uncounted: ctx.uncounted,
            break_after: ctx.break_after,
            background: ctx.background,
            border_color: ctx.border_color,
            border_top: ctx.border_top,
            border_right: ctx.border_right,
            border_bottom: ctx.border_bottom,
            border_left: ctx.border_left,
            border_radius: ctx.border_radius,
            pad_top: ctx.pad_top,
            pad_bottom: ctx.pad_bottom,
            list_item: ctx.list_item,
        });
    }

    fn rule(&mut self, style: &Style, ctx: BlockContext, offsets: &ChapterOffsets) {
        let (space_before, space_before_pct) = self.space.take();
        let border = style
            .border
            .iter()
            .find(|b| b.visible())
            .copied()
            .unwrap_or_default();
        let (width, width_pct) = match style.width {
            Len::Base(v) if v.is_finite() && v > 0.0 => (v, 0.0),
            Len::Pct(p) if p.is_finite() && p > 0.0 => (0.0, (p / 100.0).min(1.0)),
            _ => (0.0, 0.0),
        };
        self.rules.push(ReaderRule {
            offset: self.utf16_cursor(offsets),
            width,
            width_pct,
            thickness: if border.visible() {
                border.width.clamp(0.0, 1.0)
            } else {
                0.0
            },
            opacity: style.opacity.clamp(0.0, 1.0),
            space_before,
            space_before_pct,
            inset_start: ctx.inset_start,
            inset_end: ctx.inset_end,
        });
    }

    /// Notes a run of `text` set as `look` in the current paragraph, when
    /// that differs from the paragraph's own look.
    fn run(&mut self, src: u32, len: u32, look: TextLook, offsets: &ChapterOffsets) {
        let Some(paragraph) = self.paragraphs.last_mut() else {
            return;
        };
        if look.same(&paragraph.look) {
            return;
        }
        let (Some(start), Some(end)) = (offsets.to_utf16(src), offsets.to_utf16(src + len)) else {
            return;
        };
        if end <= start || start < paragraph.start {
            return;
        }
        if let Some(last) = paragraph.runs.last_mut()
            && last.end == start
            && last.look.same(&look)
        {
            last.end = end;
            return;
        }
        paragraph.runs.push(StyledRun { start, end, look });
    }

    /// A paragraph set entirely in one run takes that run's look.
    fn settle_runs(&mut self, end_src: u32, offsets: &ChapterOffsets) {
        let Some(paragraph) = self.paragraphs.last_mut() else {
            return;
        };
        let Some(end) = offsets.to_utf16(end_src) else {
            return;
        };
        if let [only] = paragraph.runs.as_slice()
            && only.start == paragraph.start
            && only.end >= end
        {
            paragraph.look = only.look.clone();
            paragraph.runs.clear();
        }
    }

    fn record_link(
        &mut self,
        src: u32,
        len: u32,
        link_id: u32,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
    ) {
        let Some(LinkTarget::Chapter { path, fragment }) = chapter.links.get(link_id as usize)
        else {
            return;
        };
        let Some(spine) = spine_paths.iter().position(|p| p == path) else {
            return;
        };
        let (Some(start), Some(end)) = (offsets.to_utf16(src), offsets.to_utf16(src + len)) else {
            return;
        };
        if end <= start {
            return;
        }
        let spine = spine as u32;
        if let Some(last) = self.links.last_mut()
            && last.end == start
            && last.spine == spine
            && last.fragment == *fragment
        {
            last.end = end;
            return;
        }
        self.links.push(ChapterLink {
            start,
            end,
            spine,
            fragment: fragment.clone(),
        });
    }

    fn block(
        &mut self,
        block: &Block,
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        parent: BlockContext,
    ) {
        let style = &chapter.styles[block.style as usize];
        let align = match style.align {
            Align::Center => TextAlign::Center,
            Align::End => TextAlign::End,
            Align::Start | Align::Justify => TextAlign::Start,
        };
        let heading = parent.heading || block.heading;
        let list_item = parent.list_item || style.display == Display::ListItem;
        let has_box_border = style.border.iter().enumerate().any(|(i, b)| {
            b.visible()
                && !(i == 3
                    && !style.border[0].visible()
                    && !style.border[1].visible()
                    && !style.border[2].visible()
                    && style.background.is_none())
        });
        let own_quote = !parent.quote
            && !list_item
            && style.background.is_none()
            && !has_box_border
            && (style.border[3].visible()
                || (!block.paragraph
                    && !heading
                    && matches!(style.margin[3], Len::Base(v) if v >= 1.2)));
        let quote = parent.quote || own_quote;
        let indent = if heading || align == TextAlign::Center || quote || list_item {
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
            // A forced break drops the margins collapsed before it.
            self.space = PendingSpace::default();
        }
        let rule = matches!(block.kind, BlockKind::Rule);
        let reader_gap = text_paragraph(block, style);
        // A text paragraph: none of its own margins (the reader's spacing
        // after it stands in); other blocks keep the book's.
        if !reader_gap {
            self.space.margin(style.margin[0]);
        }
        let pad = |i: usize| base_len(style.padding[i]).max(0.0);
        let has_box = !rule && (style.background.is_some() || has_box_border);
        if !has_box {
            self.space.padding(pad(0));
        }
        // A quote's left margin is the reader's quote indent.
        let start_side = if own_quote {
            0.0
        } else {
            base_len(style.margin[3]).max(0.0)
        };
        let line_height = match (style.line_height, style.line_height_abs) {
            (Some(f), _) if f.is_finite() && f > 0.0 => f,
            (None, Some(abs)) if abs.is_finite() && abs > 0.0 && style.font > 0.0 => {
                abs / style.font
            }
            _ => parent.line_height,
        };
        let background = style
            .background
            .map(|c| {
                let [r, g, b, a] = c.to_srgba_unmultiplied();
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
            })
            .or(parent.background);
        let b_width = |i: usize| {
            if has_box_border && style.border[i].visible() {
                style.border[i].width.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let border_color = if has_box_border {
            style
                .border
                .iter()
                .find(|b| b.visible())
                .and_then(|b| b.color)
                .map(|c| {
                    let [r, g, b, a] = c.to_srgba_unmultiplied();
                    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                })
                .or(parent.border_color)
        } else {
            parent.border_color
        };
        let ctx = BlockContext {
            heading,
            align,
            indent,
            quote,
            break_before: false,
            break_after: parent.break_after || style.break_after,
            reader_gap,
            inset_start: if rule {
                parent.inset_start
            } else {
                parent.inset_start + start_side + pad(3)
            },
            inset_end: if rule {
                parent.inset_end
            } else {
                parent.inset_end + base_len(style.margin[1]).max(0.0) + pad(1)
            },
            line_height,
            uncounted: parent.uncounted || block.uncounted,
            background,
            border_color,
            border_top: if has_box_border {
                b_width(0)
            } else {
                parent.border_top
            },
            border_right: if has_box_border {
                b_width(1)
            } else {
                parent.border_right
            },
            border_bottom: if has_box_border {
                b_width(2)
            } else {
                parent.border_bottom
            },
            border_left: if has_box_border {
                b_width(3)
            } else {
                parent.border_left
            },
            border_radius: if has_box {
                style.radius.clamp(0.0, 2.0)
            } else {
                parent.border_radius
            },
            pad_top: if has_box {
                pad(0).max(0.35)
            } else {
                parent.pad_top
            },
            pad_bottom: if has_box {
                pad(2).max(0.35)
            } else {
                parent.pad_bottom
            },
            list_item,
        };
        match &block.kind {
            BlockKind::Image(img) => self.image(img, style, offsets, false),
            BlockKind::Rule => self.rule(style, parent, offsets),
            BlockKind::Flow => {}
        }
        let look = TextLook::of(style, false);
        for child in &block.children {
            match child {
                Child::Block(child_block) => {
                    self.block(child_block, chapter, offsets, spine_paths, ctx)
                }
                Child::Inline(items) => {
                    self.inlines(items, chapter, offsets, spine_paths, ctx, &look)
                }
            }
            self.advance_separator(&chapter.chars);
        }
        if style.break_after {
            self.pending_break = true;
            self.space = PendingSpace::default();
        } else {
            if !has_box {
                self.space.padding(pad(2));
            }
            if !reader_gap {
                self.space.margin(style.margin[2]);
            }
        }
    }

    fn inlines(
        &mut self,
        items: &[Inline],
        chapter: &Chapter,
        offsets: &ChapterOffsets,
        spine_paths: &[String],
        ctx: BlockContext,
        look: &TextLook,
    ) {
        let mut open_ruby = None;
        let mut at_segment_start = true;
        for item in items {
            match item {
                Inline::RubyStart { annotation, .. } => open_ruby = Some((annotation, None, None)),
                Inline::Text {
                    text,
                    src,
                    style,
                    link,
                } => {
                    let len = text.chars().count() as u32;
                    if !text.is_empty() {
                        if at_segment_start {
                            self.record_paragraph(*src, ctx, look, offsets);
                            at_segment_start = false;
                        }
                        let mut run_look = TextLook::of(&chapter.styles[*style as usize], true);
                        if let Some(link_id) = *link {
                            self.record_link(*src, len, link_id, chapter, offsets, spine_paths);
                            // Let the active reader theme's accent paint default UA-blue links.
                            if run_look.color == Some(0xFF26_8BD2) {
                                run_look.color = None;
                            }
                        }
                        self.run(*src, len, run_look, offsets);
                        self.cursor_src = *src + len;
                    }
                    if let Some((_, start, end)) = &mut open_ruby {
                        start.get_or_insert(*src);
                        *end = Some(*src + len);
                    }
                }
                Inline::Break => {
                    if !at_segment_start {
                        self.settle_runs(self.cursor_src, offsets);
                    }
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
                Inline::Image { img, style, .. } => {
                    self.image(img, &chapter.styles[*style as usize], offsets, true)
                }
                Inline::Box { items, .. } => {
                    self.inlines(items, chapter, offsets, spine_paths, ctx, look)
                }
                Inline::Anchor(_) => {}
            }
        }
        if !at_segment_start {
            self.settle_runs(self.cursor_src, offsets);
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
        assert_eq!(ch.rules[0].offset, quote_utf16);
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

    /// The book's CSS reaches the Android renderer: sizes, weight, opacity,
    /// letter spacing, margins (collapsed, reader spacing for text
    /// paragraphs), side insets, inline runs and rule geometry.
    #[test]
    fn chapter_carries_the_books_css() {
        let path = std::env::temp_dir().join(format!(
            "yedu-css-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let css = "p { margin: 0; text-indent: 2em; }
            header { margin: 2.6em 0 2.4em; text-align: center; }
            p.label { margin: 0 0 0.9em; font-size: 0.8em; letter-spacing: 0.4em; opacity: 0.55; text-indent: 0; }
            h2 { margin: 0 1em; font-size: 1.4em; font-weight: bold; line-height: 1.45; }
            hr.rule { width: 2.4em; margin: 1.5em auto 0; border: 0; border-top: 1px solid currentColor; opacity: 0.3; height: 0; }
            section.title { margin-top: 28%; }
            span.by { font-size: 0.85em; opacity: 0.6; }";
        let html = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><link rel=\"stylesheet\" href=\"s.css\"/></head><body><section class=\"title\"><p>酱子贝<span class=\"by\">　著</span></p></section><header><p class=\"label\">第一章</p><h2>标题</h2><hr class=\"rule\"/></header><p>正文一。</p><p>　　</p><p>正文二。</p></body></html>";
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>样式</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/></manifest><spine><itemref idref="c1"/></spine></package>"#.as_bytes(),
                ),
                ("ch1.xhtml", html.as_bytes()),
                ("s.css", css.as_bytes()),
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
        let at = |needle: &str| {
            let i = ch.text.find(needle).unwrap();
            ch.text[..i].encode_utf16().count() as u32
        };
        let para = |needle: &str| {
            let start = at(needle);
            ch.paragraphs.iter().find(|p| p.start == start).unwrap()
        };
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;

        // Title page: 28% before, the author's 著 in a smaller, fainter run.
        let author = para("酱子贝");
        assert!(
            close(author.space_before_pct, 0.28),
            "{}",
            author.space_before_pct
        );
        assert_eq!(author.runs.len(), 1);
        let by = &author.runs[0];
        assert_eq!((by.start, by.end), (at("　著"), at("　著") + 2));
        assert!(close(by.look.scale, 0.85) && close(by.look.opacity, 0.6));
        assert!(author.look.same(&TextLook::default()));

        // The label: header's 2.6em before; its own margin gives way to the
        // reader's spacing; small, spaced, faint.
        let label = para("第一章");
        assert!(close(label.space_before, 2.6), "{}", label.space_before);
        assert!(label.reader_gap);
        assert!(close(label.look.scale, 0.8));
        assert!(close(label.look.letter_spacing, 0.4));
        assert!(close(label.look.opacity, 0.55));
        assert_eq!(label.align, TextAlign::Center);

        // The title: a heading keeps its margins (none here), bold, 1.4×,
        // its own line height, 1em in from each side.
        let title = para("标题");
        assert!(!title.reader_gap && title.heading);
        assert!(title.look.bold && close(title.look.scale, 1.4));
        assert!(close(title.line_height, 1.45));
        assert!(close(title.inset_start, 1.4) && close(title.inset_end, 1.4));

        // The rule: 2.4em wide, a 1px line at 30%, 1.5em below the title.
        assert_eq!(ch.rules.len(), 1);
        let rule = &ch.rules[0];
        assert!(close(rule.width, 2.4) && close(rule.opacity, 0.3));
        assert!(rule.thickness > 0.0 && rule.thickness < 0.2);
        assert!(close(rule.space_before, 1.5), "{}", rule.space_before);

        // Body text after the header: its 2.4em bottom margin; the next
        // paragraph has none of its own (the reader's spacing).
        let first = para("正文一");
        assert!(close(first.space_before, 2.4), "{}", first.space_before);
        assert!(first.reader_gap && first.indent);
        assert!(close(para("正文二").space_before, 0.0));
        // A blank line between them is a text paragraph too: the reader folds it.
        assert!(para("　　").reader_gap);
    }

    #[test]
    fn chapter_carries_extended_css_and_internal_links() {
        let path = std::env::temp_dir().join(format!(
            "yedu-ext-css-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let css = "div.box { background: #f0f4f8; border: 2px solid #268bd2; border-radius: 6px; padding: 0.5em; }
            p.kai { font-family: KaiTi, serif; }
            span.red { color: #cc2222; text-decoration: underline line-through; }
            span.emph { text-emphasis: filled dot #aa3300; }
            span.tcy { text-combine-upright: all; }
            p.after { page-break-after: always; }
            img.half { width: 50%; max-width: 80%; }";
        let ch1 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><link rel=\"stylesheet\" href=\"s.css\"/></head><body><div class=\"box\"><p>框中正文</p></div><p class=\"kai\">楷体<span class=\"red\">重点</span><span class=\"emph\">着重</span><sup>1</sup><span class=\"tcy\">23</span><a href=\"ch2.xhtml#fn1\">注释</a></p><ul><li>条目一</li><li>条目二</li></ul><p class=\"after\">分页前</p><p>分页后</p><div><img class=\"half\" src=\"fig.png\" style=\"display:block\"/></div></body></html>";
        let ch2 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p id=\"fn1\">这里是脚注正文。</p></body></html>";
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>扩展样式</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="ch2.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/><item id="fig" href="fig.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#.as_bytes(),
                ),
                ("ch1.xhtml", ch1.as_bytes()),
                ("ch2.xhtml", ch2.as_bytes()),
                ("s.css", css.as_bytes()),
                ("fig.png", b"PNG"),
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
        let at = |needle: &str| {
            let i = ch.text.find(needle).unwrap();
            ch.text[..i].encode_utf16().count() as u32
        };
        let para = |needle: &str| {
            let start = at(needle);
            ch.paragraphs.iter().find(|p| p.start == start).unwrap()
        };

        let boxed = para("框中正文");
        assert_eq!(boxed.background, Some(0xFFF0_F4F8));
        assert_eq!(boxed.border_color, Some(0xFF26_8BD2));
        assert!(boxed.border_top > 0.0 && boxed.border_left > 0.0 && boxed.border_radius > 0.0);

        let kai = para("楷体");
        assert_eq!(kai.look.family, 3);
        let red_run = kai.runs.iter().find(|r| r.start == at("重点")).unwrap();
        assert_eq!(red_run.look.color, Some(0xFFCC_2222));
        assert!(red_run.look.underline && red_run.look.strike);

        let emph_run = kai.runs.iter().find(|r| r.start == at("着重")).unwrap();
        assert!(!emph_run.look.emphasis.is_empty());
        assert_eq!(emph_run.look.emphasis_color, Some(0xFFAA_3300));

        let sup_run = kai.runs.iter().find(|r| r.start == at("1")).unwrap();
        assert_eq!(sup_run.look.valign, 1);

        let tcy_run = kai.runs.iter().find(|r| r.start == at("23")).unwrap();
        assert!(tcy_run.look.combine);

        assert_eq!(ch.links.len(), 1);
        assert_eq!(ch.links[0].spine, 1);
        assert_eq!(ch.links[0].fragment.as_deref(), Some("fn1"));
        assert_eq!(
            (ch.links[0].start, ch.links[0].end),
            (at("注释"), at("注释") + 2)
        );

        let li = para("• 条目一");
        assert!(li.list_item && !li.indent);

        let after = para("分页后");
        assert!(after.break_before);

        assert_eq!(ch.images.len(), 1);
        assert!((ch.images[0].width_pct - 0.5).abs() < 0.01);
        assert!((ch.images[0].max_width_pct - 0.8).abs() < 0.01);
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

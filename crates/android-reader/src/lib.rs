use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::position::{BookPosition, ChapterOffsets};
use hanstat_reading_core::search;
use hanstat_reading_core::tree::{self, Block, BlockKind, Chapter, Child, Img, Inline, SheetCache};
use std::path::Path;
use std::sync::{Arc, Mutex};

uniffi::setup_scaffolding!();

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

#[derive(uniffi::Record)]
pub struct ReaderImage {
    pub path: String,
    pub fit_page: bool,
}

#[derive(uniffi::Record)]
pub struct ChapterSource {
    pub path: String,
    /// NUL marks non-rendered separators in the shared chapter indexing.
    pub text: String,
    /// Annotation offsets use UTF-16 for the Android text renderer.
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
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

struct CachedChapter {
    spine: u32,
    tree: Chapter,
    offsets: ChapterOffsets,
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
            annotations.block(&chapter.tree.root, &chapter.offsets);
            ChapterSource {
                path: path.to_owned(),
                text: chapter.tree.chars.iter().collect(),
                ruby: annotations.ruby,
                images: annotations.images,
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
    fn with_chapter<T>(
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

#[derive(Default)]
struct ChapterDetails {
    ruby: Vec<RubyAnnotation>,
    images: Vec<ReaderImage>,
}

impl ChapterDetails {
    fn image(&mut self, img: &Img) {
        self.images.push(ReaderImage {
            path: img.path.clone(),
            fit_page: img.fit_page,
        });
    }

    fn block(&mut self, block: &Block, offsets: &ChapterOffsets) {
        if let BlockKind::Image(img) = &block.kind {
            self.image(img);
        }
        for child in &block.children {
            match child {
                Child::Block(block) => self.block(block, offsets),
                Child::Inline(items) => self.inlines(items, offsets),
            }
        }
    }

    fn inlines(&mut self, items: &[Inline], offsets: &ChapterOffsets) {
        let mut open_ruby = None;
        for item in items {
            match item {
                Inline::RubyStart { annotation, .. } => open_ruby = Some((annotation, None, None)),
                Inline::Text { text, src, .. } => {
                    if let Some((_, start, end)) = &mut open_ruby {
                        start.get_or_insert(*src);
                        *end = Some(*src + text.chars().count() as u32);
                    }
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
                Inline::Image { img, .. } => self.image(img),
                Inline::Box { items, .. } => self.inlines(items, offsets),
                _ => {}
            }
        }
    }
}

#![allow(dead_code)]
//! Real Hanstat data store, cover image loader, dominant-colour extractor,
//! and persisted GPUI window geometry.

use crate::charts::HeatmapDay;
use crate::theme::hex;
use gpui::{Hsla, RenderImage, Rgba};
use hanstat::anki::Difficulty;
use hanstat::extract::{Book, InputOptions};
use hanstat::history::{Entry, History};
use hanstat::known;
use hanstat::reading_stats::{self as rs, Summary};
use hanstat::settings::Settings;
use hanstat_reading_core::epub::{Epub, TocEntry};
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::tree::{self, Block, BlockKind, Child, Inline, SheetCache};
use image::Frame;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Minimum persisted/restored desktop window dimensions (logical px).
pub const MIN_WINDOW_W: f32 = 820.0;
pub const MIN_WINDOW_H: f32 = 560.0;

/// Persisted GPUI desktop window geometry (`gpui-window.json` in `hanstat` app dir).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindow {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Default for SavedWindow {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1280.0,
            height: 820.0,
            maximized: false,
        }
    }
}

static LAST_SAVED_WINDOW: std::sync::Mutex<Option<SavedWindow>> = std::sync::Mutex::new(None);

pub fn load_window_geometry() -> SavedWindow {
    let p = hanstat::models::app_dir().join("gpui-window.json");
    let loaded = hanstat::saver::read(&p)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if let Ok(mut g) = LAST_SAVED_WINDOW.lock() {
        *g = Some(loaded);
    }
    loaded
}

pub fn save_window_geometry(w: SavedWindow) {
    if let Ok(mut g) = LAST_SAVED_WINDOW.lock() {
        *g = Some(w);
    }
    let dir = hanstat::models::app_dir();
    if let Ok(json) = serde_json::to_vec_pretty(&w) {
        let _ = hanstat::saver::write(&dir.join("gpui-window.json"), json);
    }
}

/// Snapshot of a window's bounds + maximized flag suitable for change detection.
pub fn window_bounds_snapshot(window: &gpui::Window) -> (i32, i32, i32, i32, bool) {
    let wb = window.window_bounds();
    let (maximized, b) = match wb {
        gpui::WindowBounds::Maximized(b) => (true, b),
        gpui::WindowBounds::Fullscreen(b) => (true, b),
        gpui::WindowBounds::Windowed(b) => (window.is_maximized(), b),
    };
    (
        f32::from(b.origin.x).round() as i32,
        f32::from(b.origin.y).round() as i32,
        f32::from(b.size.width).round() as i32,
        f32::from(b.size.height).round() as i32,
        maximized,
    )
}

/// Compute the `SavedWindow` snapshot from the live GPUI window without writing disk.
pub fn compute_window_bounds(window: &gpui::Window) -> Option<SavedWindow> {
    let wb = window.window_bounds();
    let (maximized, b) = match wb {
        gpui::WindowBounds::Maximized(b) => (true, b),
        gpui::WindowBounds::Fullscreen(b) => (true, b),
        gpui::WindowBounds::Windowed(b) => (window.is_maximized(), b),
    };
    let w = f32::from(b.size.width);
    let h = f32::from(b.size.height);
    if w < 300.0 || h < 240.0 {
        return None;
    }
    let prev = LAST_SAVED_WINDOW
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_else(load_window_geometry);
    let saved = if maximized {
        // `WindowBounds::Maximized(b)` carries the platform's restored normal rect
        // (`rcNormalPosition` on Windows), so persist it when valid rather than stale disk state.
        let (rx, ry, rw, rh) = if matches!(wb, gpui::WindowBounds::Maximized(_))
            && w >= MIN_WINDOW_W
            && h >= MIN_WINDOW_H
        {
            (
                Some(f32::from(b.origin.x)),
                Some(f32::from(b.origin.y)),
                w.clamp(MIN_WINDOW_W, 3840.0),
                h.clamp(MIN_WINDOW_H, 2400.0),
            )
        } else {
            (
                prev.x,
                prev.y,
                prev.width.clamp(MIN_WINDOW_W, 3840.0),
                prev.height.clamp(MIN_WINDOW_H, 2400.0),
            )
        };
        SavedWindow {
            x: rx,
            y: ry,
            width: rw,
            height: rh,
            maximized: true,
        }
    } else {
        SavedWindow {
            x: Some(f32::from(b.origin.x)),
            y: Some(f32::from(b.origin.y)),
            width: w.clamp(MIN_WINDOW_W, 3840.0),
            height: h.clamp(MIN_WINDOW_H, 2400.0),
            maximized: false,
        }
    };
    Some(saved)
}

/// Persist the live GPUI window position, size, and maximized state cleanly.
pub fn persist_window_bounds(window: &gpui::Window) {
    if let Some(saved) = compute_window_bounds(window) {
        save_window_geometry(saved);
    }
}

/// Decoded cover texture + dominant ambient aura colour.
#[derive(Clone)]
pub struct CoverAsset {
    pub image: Arc<RenderImage>,
    pub aura: Hsla,
}

/// Lightweight book view model combining `History::Entry` + `ReadingStats` + cover.
#[derive(Clone)]
pub struct BookRow {
    pub id: String,
    pub title: String,
    /// The one the user typed, else the file's; empty for none.
    pub author: String,
    pub path: PathBuf,
    pub lang: Lang,
    pub variant: String,
    pub format: String,
    pub segmenter: String,
    pub han_total: u64,
    pub han_unique: u64,
    pub words_total: u64,
    pub words_unique: u64,
    pub words_for_98: u64,
    pub known_pct: Option<f64>,
    pub unique_known_pct: Option<f64>,
    pub unknown_words: Option<u64>,
    pub difficulty: Option<Difficulty>,
    pub analysed: u64,
    pub last_read: Option<u64>,
    pub read_secs: f64,
    pub read_chars: u64,
    pub finished: bool,
    pub marked_read: bool,
    pub marked_read_at: Option<u64>,
    pub progress: f32,
    pub est_minutes_left: f64,
    /// Figures only the Library's optional columns show.
    pub extra: BookRowExtra,
}

/// A book's figures for the Library's optional columns.
#[derive(Clone, Debug, Default)]
pub struct BookRowExtra {
    pub sections_included: usize,
    pub sections_total: usize,
    /// Share of the unique characters known at the last analysis.
    pub unique_chars_known_pct: Option<f64>,
    /// The whole book at the reader speed, in minutes.
    pub est_minutes_total: f64,
    /// Reading in the reader, with listening folded in when it counts.
    pub time_read_secs: f64,
    pub chars_read: u64,
    pub listen_secs: f64,
    /// Characters per minute, once there is enough reading.
    pub speed: Option<f64>,
    pub sessions: usize,
    pub days_read: usize,
    /// Unix times.
    pub first_read: Option<u64>,
    pub finished_at: Option<u64>,
    /// Local day numbers.
    pub last_read_day: Option<i32>,
    /// The day it was finished, as given when marked read (else the day of the mark).
    pub read_day: Option<i32>,
}

impl BookRow {
    /// Whether this book is considered completed (either finished in the reader
    /// or explicitly marked read).
    pub fn is_completed(&self) -> bool {
        self.finished || self.marked_read
    }
}

/// One entry of the EPUB table of contents.
#[derive(Clone, Debug, Default)]
pub struct TocItem {
    pub label: String,
    pub depth: usize,
    pub spine: usize,
    /// Optional `#fragment` anchor id inside `spine`.
    pub fragment: Option<String>,
}

/// Structured content block inside a Reader chapter (from `hanstat_reading_core::tree`).
#[derive(Clone, Debug)]
pub enum ChapterBlock {
    Heading {
        text: String,
        uncounted: bool,
        /// `margin-inline-start` in em (字下げ, `［＃３字下げ］一［＃「一」は中見出し］`);
        /// used for Japanese books only, as for paragraphs.
        start_em: f32,
        /// CSS `text-align` (`start`, `center`, `end`).
        align: ParaAlign,
        pictures: Vec<LinePicture>,
    },
    Paragraph {
        para_idx: usize,
        uncounted: bool,
        spoiler: bool,
    },
    Image {
        path: String,
        fit_page: bool,
        /// Its own width and height, if the file says.
        size: Option<(f32, f32)>,
        /// How the book's CSS sets it.
        meta: Option<Box<hanstat_reading_core::chapter::ReaderImage>>,
        /// The paragraph it is in, `None` for a heading, and the byte it stands before.
        within: Option<(Option<usize>, usize)>,
    },
    Rule,
    /// A table of [`ChapterView::tables`]; its text is in [`ChapterView::table_cells`].
    Table(usize),
}

impl ChapterBlock {
    pub fn image(path: &str, fit_page: bool) -> Self {
        Self::Image {
            path: path.to_owned(),
            fit_page,
            size: None,
            meta: None,
            within: None,
        }
    }
}

/// A small picture that stands in the line as a character does.
#[derive(Clone, Debug, PartialEq)]
pub struct LinePicture {
    /// The byte it stands before.
    pub at: usize,
    /// Its width and height, em.
    pub size: (f32, f32),
    pub image: Box<hanstat_reading_core::chapter::ReaderImage>,
}

impl LinePicture {
    /// Its size in text of size `em`, px: `across` the line at most, and `along` it.
    /// `vertical`: the lines are columns.
    pub fn px(&self, em: f32, across: f32, along: f32, vertical: bool) -> (f32, f32) {
        let (w, h) = (self.size.0 * em, self.size.1 * em);
        let (most_w, most_h) = if vertical {
            (across * 0.95, along)
        } else {
            (along, across * 0.95)
        };
        let fit = (most_w / w).min(most_h / h).min(1.0);
        (w * fit, h * fit)
    }
}

/// The paragraphs and images in each cell of a table, by row.
pub type TableCells = Vec<Vec<Vec<ChapterBlock>>>;

pub type DecodedImageMap = HashMap<String, (Arc<RenderImage>, f32, f32)>;

/// Active loaded book for Book Analysis and Reader views.
#[derive(Clone)]
pub struct OpenBook {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    pub lang: Lang,
    pub format: String,
    pub epub: Option<Arc<Epub>>,
    pub toc: Arc<Vec<TocItem>>,
    pub chapters: Arc<Vec<ChapterView>>,
    /// Prefix sums of `char_count` across chapters (`len == chapters.len() + 1`).
    pub chapter_prefix_chars: Arc<Vec<u64>>,
    pub current_chapter: usize,
    pub current_page: usize,
    /// The source position in `current_chapter` (see `place`) to show once the
    /// chapter is laid out.
    pub pending_place: Option<u32>,
    /// That place if Scroll or Vertical saved it, for one that a version until
    /// 2026.12.31 saved: they stored another number than the other layouts.
    pub earlier_place: Option<u32>,
    /// The chapter and place that was shown last, which stays the place while
    /// its words are on screen: a page seldom starts with them.
    pub kept_place: Option<(usize, u32)>,
    pub word_freq: Arc<Vec<(String, u64)>>,
    pub char_freq: Arc<Vec<(char, u64)>>,
    pub images: Arc<DecodedImageMap>,
    pub image_lru: std::collections::VecDeque<String>,
    /// The 简/繁 switch: the converted text and whether it is shown.
    pub script: crate::script_view::ScriptState,
    /// Optional non-blocking notice when a lazily synced reading position couldn't
    /// relocate cleanly (e.g. mismatched TXT encoding across devices).
    pub relocate_warning: Option<String>,
}

impl OpenBook {
    pub fn build_chapter_prefix_chars(chapters: &[ChapterView]) -> Vec<u64> {
        let mut prefix = Vec::with_capacity(chapters.len() + 1);
        let mut acc = 0u64;
        prefix.push(0);
        for c in chapters {
            acc += c.char_count as u64;
            prefix.push(acc);
        }
        prefix
    }

    pub fn book_total_chars(&self) -> u64 {
        self.chapter_prefix_chars.last().copied().unwrap_or(0)
    }

    /// The active script/language variant currently displayed (`ZhHans`, `ZhHant`, `Ja`, `Ko`).
    /// Accounts for both the book's detected Chinese script and the 简/繁 display toggle.
    pub fn script_lang(&self) -> hanstat_reading_core::typeset::ScriptLang {
        use hanstat_reading_core::typeset::ScriptLang;
        match self.lang {
            Lang::Ja => ScriptLang::Ja,
            Lang::Ko => ScriptLang::Ko,
            l if l.is_latin() => ScriptLang::Latin,
            _ => {
                let dir = match &self.script.conversion {
                    Some(c) => hanconv::Direction::parse(&c.direction).ok(),
                    None => crate::script_view::book_direction_probing_epub(
                        &self.chapters,
                        self.epub.as_ref(),
                    ),
                };
                match dir {
                    Some(hanconv::Direction::Tw2s) => {
                        if self.script.shown {
                            ScriptLang::ZhHans
                        } else {
                            ScriptLang::ZhHant
                        }
                    }
                    Some(hanconv::Direction::S2tw) => {
                        if self.script.shown {
                            ScriptLang::ZhHant
                        } else {
                            ScriptLang::ZhHans
                        }
                    }
                    None => ScriptLang::ZhHans,
                }
            }
        }
    }

    /// The place that waits to be shown, now that it is.
    pub fn take_pending_place(&mut self) -> Option<u32> {
        let source = self.pending_place.take()?;
        self.kept_place = Some((self.current_chapter, source));
        Some(source)
    }

    pub fn chars_before_chapter(&self, ch_idx: usize) -> u64 {
        self.chapter_prefix_chars
            .get(ch_idx)
            .copied()
            .unwrap_or_else(|| self.book_total_chars())
    }

    /// Counted reading units (Han characters, Hangul syllables, kana+kanji, or Latin words,
    /// excluding uncounted author notes) for every chapter, computing lazy unloaded EPUB
    /// chapters on demand without mutating `self`.
    pub fn compute_all_chapter_char_counts(&self) -> Vec<usize> {
        let mut sheets = SheetCache::default();
        self.chapters
            .iter()
            .map(|ch| {
                if ch.loaded || ch.char_count > 0 {
                    ch.char_count
                } else if let (Some(epub), Some(href)) =
                    (self.epub.as_deref(), ch.spine_href.as_deref())
                {
                    let dom = hanstat_reading_core::tree::build(epub, href, &mut sheets);
                    dom.unit_count_for(self.lang) as usize
                } else {
                    ch.char_count
                }
            })
            .collect()
    }

    /// Format the book's table of contents including per-chapter reading-unit counts
    /// (matching Android `ReaderContents::copyToc`).
    pub fn format_toc_with_counts(&self, counts: &[usize]) -> String {
        let unit_for = |n: usize| -> &'static str {
            if self.lang.is_ko() {
                "syl"
            } else if self.lang.is_latin() {
                if n == 1 { "word" } else { "words" }
            } else if n == 1 {
                "char"
            } else {
                "chars"
            }
        };
        let mut out = String::new();
        out.push_str(self.title.trim());
        out.push('\n');
        if self.toc.is_empty() {
            for (idx, ch) in self.chapters.iter().enumerate() {
                out.push_str(&ch.label);
                if let Some(&n) = counts.get(idx).filter(|&&n| n > 0) {
                    out.push_str(&format!(" ({} {})", fmt_int(n as u64), unit_for(n)));
                }
                out.push('\n');
            }
        } else {
            for entry in self.toc.iter() {
                for _ in 0..entry.depth.min(4) {
                    out.push_str("  ");
                }
                out.push_str(&entry.label);
                if let Some(&n) = counts.get(entry.spine).filter(|&&n| n > 0) {
                    out.push_str(&format!(" ({} {})", fmt_int(n as u64), unit_for(n)));
                }
                out.push('\n');
            }
        }
        out.trim_end().to_owned()
    }

    /// Resolve which `self.toc` entry is active for chapter index `ch_idx`.
    /// Prefers the first exact `spine == ch_idx` match; otherwise returns the
    /// enclosing TOC entry (the last entry with the largest `spine < ch_idx`),
    /// so continuation spine files inside a chapter still highlight that chapter.
    pub fn active_toc_index(&self, ch_idx: usize) -> Option<usize> {
        if let Some(exact) = self.toc.iter().position(|t| t.spine == ch_idx) {
            return Some(exact);
        }
        let mut best: Option<(usize, usize)> = None;
        for (i, t) in self.toc.iter().enumerate() {
            if t.spine < ch_idx && best.is_none_or(|(_, best_spine)| t.spine >= best_spine) {
                best = Some((i, t.spine));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Collect missing embedded image paths for chapter `ch_idx` so they can be
    /// decoded on a background thread without blocking the UI thread.
    pub fn missing_chapter_image_paths(&self, ch_idx: usize) -> Option<(Arc<Epub>, Vec<String>)> {
        let epub = self.epub.clone()?;
        let ch = self.chapters.get(ch_idx)?;
        let in_lines = ch.layout.iter().flat_map(|l| &l.pictures);
        let in_headings = ch.leaves().filter_map(|b| match b {
            ChapterBlock::Heading { pictures, .. } => Some(pictures),
            _ => None,
        });
        let own = ch.leaves().filter_map(|b| match b {
            ChapterBlock::Image { path, .. } => Some(path),
            _ => None,
        });
        let mut paths: Vec<String> = in_lines
            .chain(in_headings.flatten())
            .map(|p| &p.image.path)
            .chain(own)
            .filter(|p| !p.starts_with(tree::INLINE_SVG) && !self.images.contains_key(*p))
            .cloned()
            .collect();
        paths.sort_unstable();
        paths.dedup();
        (!paths.is_empty()).then_some((epub, paths))
    }

    /// Collect missing inline vector `<svg>` sources for chapter `ch_idx`.
    pub fn missing_chapter_inline_svgs(
        &self,
        ch_idx: usize,
    ) -> Option<(Arc<Epub>, HashMap<String, String>)> {
        let epub = self.epub.clone()?;
        let ch = self.chapters.get(ch_idx)?;
        let mut out = HashMap::new();
        for (k, xml) in &ch.inline_svgs {
            if !self.images.contains_key(k) {
                out.insert(k.clone(), xml.clone());
            }
        }
        (!out.is_empty()).then_some((epub, out))
    }

    /// Extract plain text for a footnote/endnote target `(spine_idx, fragment)` from any
    /// linear or non-linear spine document.
    pub fn footnote_text(&self, spine_idx: usize, fragment: Option<&str>) -> Option<String> {
        let epub = self.epub.as_ref()?;
        let path = epub.document_path(spine_idx)?;
        epub.extract_footnote_text(path, fragment.unwrap_or(""))
    }

    /// Insert asynchronously decoded chapter images into a bounded 32-entry LRU cache
    /// so image-heavy books never leak GPU/RAM textures and never wipe the active chapter.
    pub fn insert_decoded_images(&mut self, decoded: Vec<(String, Arc<RenderImage>, f32, f32)>) {
        /// As many pixels as 32 pictures of the largest size have: a chapter may well show
        /// a hundred rare characters as small pictures.
        const MAX_CACHED_PIXELS: f32 = 32.0 * 960.0 * 960.0;
        if decoded.is_empty() {
            return;
        }
        let images_mut = Arc::make_mut(&mut self.images);
        for (p, img, w, h) in decoded {
            if let Some(pos) = self.image_lru.iter().position(|x| x == &p) {
                self.image_lru.remove(pos);
            }
            self.image_lru.push_back(p.clone());
            images_mut.insert(p, (img, w, h));
        }
        while images_mut.len() > 1
            && images_mut.values().map(|(_, w, h)| w * h).sum::<f32>() > MAX_CACHED_PIXELS
        {
            if let Some(oldest) = self.image_lru.pop_front() {
                images_mut.remove(&oldest);
            } else {
                break;
            }
        }
    }

    /// Ensure chapter `ch_idx` has its DOM parsed (instant no-op if already loaded).
    /// Returns `true` if the chapter was newly hydrated.
    pub fn ensure_chapter_loaded(&mut self, ch_idx: usize) -> bool {
        let Some(ch) = self.chapters.get(ch_idx) else {
            return false;
        };
        if ch.loaded {
            return false;
        }
        let Some(epub) = self.epub.clone() else {
            return false;
        };
        let Some(spine_href) = ch.spine_href.clone() else {
            return false;
        };
        let spine_idx = ch.spine_idx;
        let mut sheets = SheetCache::default();
        let hydrated =
            build_epub_chapter_view(&epub, spine_idx, &spine_href, self.lang, &mut sheets);
        let chapters_mut = Arc::make_mut(&mut self.chapters);
        if let Some(slot) = chapters_mut.get_mut(ch_idx) {
            *slot = hydrated;
            if self.script.shown
                && let Some(conv) = &self.script.conversion
            {
                conv.show(ch_idx, slot);
            }
        }
        self.chapter_prefix_chars = Arc::new(Self::build_chapter_prefix_chars(chapters_mut));
        true
    }

    /// Collect unloaded chapter descriptors for background hydration.
    #[allow(clippy::type_complexity)]
    pub fn unloaded_chapter_targets(
        &self,
    ) -> Option<(Arc<Epub>, Lang, Vec<(usize, usize, String)>)> {
        let epub = self.epub.clone()?;
        let targets: Vec<(usize, usize, String)> = self
            .chapters
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                if !c.loaded {
                    c.spine_href.as_ref().map(|h| (i, c.spine_idx, h.clone()))
                } else {
                    None
                }
            })
            .collect();
        (!targets.is_empty()).then_some((epub, self.lang, targets))
    }

    /// Merge background-hydrated chapters into `self.chapters` (preserving any already-loaded ones).
    pub fn apply_hydrated_chapters(&mut self, hydrated: Vec<(usize, ChapterView)>) {
        if hydrated.is_empty() {
            return;
        }
        let chapters_mut = Arc::make_mut(&mut self.chapters);
        for (idx, ch) in hydrated {
            if let Some(slot) = chapters_mut.get_mut(idx)
                && !slot.loaded
            {
                *slot = ch;
                if self.script.shown
                    && let Some(conv) = &self.script.conversion
                {
                    conv.show(idx, slot);
                }
            }
        }
        self.chapter_prefix_chars = Arc::new(Self::build_chapter_prefix_chars(chapters_mut));
    }

    /// Lazily decode an embedded EPUB chapter image (and inline `<svg>`s) to GPUI BGRA `RenderImage`s.
    pub fn ensure_chapter_images(&mut self, ch_idx: usize) {
        if let Some((epub, paths)) = self.missing_chapter_image_paths(ch_idx) {
            let decoded = decode_chapter_images_blocking(&epub, &paths);
            self.insert_decoded_images(decoded);
        }
        if let Some((epub, svgs)) = self.missing_chapter_inline_svgs(ch_idx) {
            let decoded = decode_inline_svgs_blocking(&epub, &svgs);
            self.insert_decoded_images(decoded);
        }
    }
}

/// Decode a batch of embedded EPUB images off the UI thread (including `.svg` rasterization).
pub fn decode_chapter_images_blocking(
    epub: &Epub,
    paths: &[String],
) -> Vec<(String, Arc<RenderImage>, f32, f32)> {
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        if let Some(bytes) = epub.read_image(p)
            && let Some((img, w, h)) = decode_chapter_image(&bytes)
        {
            out.push((p.clone(), img, w, h));
        }
    }
    out
}

/// Rasterize and decode inline vector `<svg>` elements collected in a chapter.
pub fn decode_inline_svgs_blocking(
    epub: &Epub,
    svgs: &HashMap<String, String>,
) -> Vec<(String, Arc<RenderImage>, f32, f32)> {
    let mut out = Vec::with_capacity(svgs.len());
    for (k, xml) in svgs {
        if let Some(png) = epub.inline_svg_image(k, xml, 960)
            && let Some((img, w, h)) = decode_chapter_image(&png)
        {
            out.push((k.clone(), img, w, h));
        }
    }
    out
}

#[derive(Clone, Default)]
pub struct ChapterView {
    pub spine_idx: usize,
    pub spine_href: Option<String>,
    /// Display label for chrome, bookmarks, search hits, and fallback TOC.
    /// Continuation spine files inside an EPUB chapter inherit the enclosing
    /// TOC chapter title instead of synthesizing `"Chapter {spine + 1}"`.
    pub label: String,
    /// Optional synthetic chapter title banner rendered at the top of page 1
    /// when a chapter starts a TOC/book section and its own DOM does not
    /// already begin with a heading. `None` for mid-chapter continuation spine
    /// files, image-only pages, and chapters with their own HTML heading.
    pub page_header: Option<String>,
    pub paragraphs: Vec<String>,
    /// How the book sets each paragraph ([`ChapterView::layout_of`]): ruby,
    /// emphasis, margins, indent, alignment. Shorter than `paragraphs` when
    /// the last ones have nothing to say.
    pub layout: Vec<ParaLayout>,
    /// Indices into `blocks` of the blocks that start a new page (`break-before`,
    /// Aozora 改ページ).
    pub page_breaks: Vec<usize>,
    /// Some paragraph of the chapter has a first-line indent of its own (CSS or
    /// leading U+3000), so the book indents by itself.
    pub has_indents: bool,
    pub blocks: Vec<ChapterBlock>,
    /// Exact counted characters (Han characters for Chinese, Hangul syllables for Korean,
    /// matching Library `han_total` and `tree::Chapter::han_len`).
    pub char_count: usize,
    /// Whether this chapter's DOM/blocks have been parsed (false for lazy EPUB stubs).
    pub loaded: bool,
    /// Portable `tree::Chapter::chars` source index of each counted character, or
    /// counted word, in this chapter (empty when unloaded).
    pub counted_to_source: Vec<u32>,
    /// Total length of `tree::Chapter::chars` when built from the shared chapter tree.
    pub source_len: u32,
    /// The source positions of the characters that take two UTF-16 units.
    pub wide: Vec<u32>,
    /// The book's own text while the 简/繁 switch shows this chapter converted
    /// (`script_view`); the fields above then hold the converted text.
    pub original: Option<Arc<crate::script_view::ChapterText>>,
    /// Element `#fragment` anchor id -> paragraph index in `paragraphs` (for EPUB links & TOC fragments).
    pub anchors: HashMap<String, usize>,
    /// UTF-16 offset of each paragraph start in the chapter's shared text, as on
    /// Android: the headings, which are no paragraphs here, count too.
    pub para_utf16_starts: Vec<u32>,
    /// Rich EPUB CSS metadata for `ChapterBlock::Rule` entries, keyed by block index.
    pub rule_meta: HashMap<usize, hanstat_reading_core::chapter::ReaderRule>,
    /// Structured HTML / CSS tables referenced by `ChapterBlock::Table(idx)`.
    pub tables: Vec<hanstat_reading_core::chapter::ReaderTable>,
    /// What is in the cells of those tables.
    pub table_cells: Vec<TableCells>,
    /// Inline vector `<svg>` markup, by [`tree::INLINE_SVG`] key.
    pub inline_svgs: HashMap<String, String>,
}

impl ChapterView {
    /// The ruby of paragraph `para`, if its text is shown as the book has it
    /// (the 简/繁 switch can change a paragraph's byte length).
    pub fn ruby_of(&self, para: usize) -> &[RubySpan] {
        if self.converted_len_differs(para) {
            return &[];
        }
        self.layout.get(para).map_or(&[][..], |l| l.ruby.as_slice())
    }

    /// The emphasis marks of paragraph `para` (as [`ChapterView::ruby_of`]).
    pub fn emphasis_of(&self, para: usize) -> &[EmphasisSpan] {
        if self.converted_len_differs(para) {
            return &[];
        }
        self.layout
            .get(para)
            .map_or(&[][..], |l| l.emphasis.as_slice())
    }

    /// Inline EPUB CSS visual spans (colour, background, underline, strike,
    /// opacity, scale, family) of paragraph `para`.
    pub fn css_spans_of(&self, para: usize) -> &[InlineCssSpan] {
        if self.converted_len_differs(para) {
            return &[];
        }
        self.layout
            .get(para)
            .map_or(&[][..], |l| l.css_spans.as_slice())
    }

    /// Internal EPUB `<a href>` links inside paragraph `para`.
    pub fn links_of(&self, para: usize) -> &[ParaLink] {
        if self.converted_len_differs(para) {
            return &[];
        }
        self.layout
            .get(para)
            .map_or(&[][..], |l| l.links.as_slice())
    }

    /// Resolve a `#fragment` anchor id to a paragraph index in this chapter.
    pub fn para_for_anchor(&self, fragment: &str) -> Option<usize> {
        let clean = fragment.trim().trim_start_matches('#');
        if clean.is_empty() {
            return None;
        }
        self.anchors
            .get(clean)
            .copied()
            .filter(|&p| p < self.paragraphs.len())
    }

    /// Convert `(para_idx, byte_offset)` into a chapter-wide UTF-16 offset.
    pub fn utf16_for_para_byte(&self, para: usize, byte_offset: usize) -> u32 {
        let base = self
            .para_utf16_starts
            .get(para)
            .copied()
            .unwrap_or_else(|| {
                let mut acc = 0u32;
                for p in self.paragraphs.iter().take(para) {
                    acc = acc.saturating_add(p.encode_utf16().count() as u32 + 1);
                }
                acc
            });
        let within = self
            .paragraphs
            .get(para)
            .map(|p| {
                let mut end = byte_offset.min(p.len());
                while end > 0 && !p.is_char_boundary(end) {
                    end -= 1;
                }
                p[..end].encode_utf16().count() as u32
            })
            .unwrap_or(0);
        base.saturating_add(within)
    }

    /// Where a saved passage is, in chapter-wide UTF-16 offsets. The computer
    /// stored them too far along until 2026.12.31, so its text decides.
    pub fn passage_range(&self, start: u32, end: u32, text: &str) -> (u32, u32) {
        let text = text.trim();
        if text.is_empty() || self.paragraphs.is_empty() {
            return (start, end);
        }
        let (para, byte) = self.para_and_byte_for_utf16(start);
        if self.paragraphs[para][byte..].starts_with(text) {
            return (start, end);
        }
        let found = self.paragraphs.iter().enumerate().flat_map(|(i, p)| {
            p.match_indices(text)
                .map(move |(at, _)| self.utf16_for_para_byte(i, at))
        });
        let len = text.encode_utf16().count() as u32;
        found
            .min_by_key(|at| at.abs_diff(start))
            .map_or((start, end), |at| (at, at + len))
    }

    /// Convert a chapter-wide UTF-16 offset into `(para_idx, utf8_byte_offset)`.
    pub fn para_and_byte_for_utf16(&self, utf16: u32) -> (usize, usize) {
        if self.paragraphs.is_empty() {
            return (0, 0);
        }
        if !self.para_utf16_starts.is_empty()
            && self.para_utf16_starts.len() == self.paragraphs.len()
        {
            let idx = self
                .para_utf16_starts
                .partition_point(|&s| s <= utf16)
                .saturating_sub(1)
                .min(self.paragraphs.len() - 1);
            let rel = utf16.saturating_sub(self.para_utf16_starts[idx]) as usize;
            let byte = utf16_to_utf8_byte(&self.paragraphs[idx], rel);
            return (idx, byte);
        }
        let mut acc = 0usize;
        let target = utf16 as usize;
        for (i, p) in self.paragraphs.iter().enumerate() {
            let len16 = p.encode_utf16().count();
            if target <= acc + len16 {
                return (i, utf16_to_utf8_byte(p, target.saturating_sub(acc)));
            }
            acc += len16 + 1;
        }
        (self.paragraphs.len() - 1, 0)
    }

    /// `block` itself, or what is in the cells of a table.
    pub fn leaves_of<'a>(
        &'a self,
        block: &'a ChapterBlock,
    ) -> Box<dyn DoubleEndedIterator<Item = &'a ChapterBlock> + 'a> {
        match block {
            ChapterBlock::Table(at) => Box::new(
                self.table_cells
                    .get(*at)
                    .into_iter()
                    .flat_map(|rows| rows.iter().flatten().flatten()),
            ),
            _ => Box::new(std::iter::once(block)),
        }
    }

    /// The blocks, those in the cells of tables too.
    pub fn leaves(&self) -> impl DoubleEndedIterator<Item = &ChapterBlock> {
        self.blocks.iter().flat_map(|b| self.leaves_of(b))
    }

    /// The text of a note, a paragraph for each of its lines.
    pub fn of_note(text: &str) -> Self {
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        let paragraphs: Vec<String> = lines.map(str::to_owned).collect();
        let layout = ParaLayout {
            own_indent: true,
            ..Default::default()
        };
        Self {
            blocks: (0..paragraphs.len())
                .map(|para_idx| ChapterBlock::Paragraph {
                    para_idx,
                    uncounted: true,
                    spoiler: false,
                })
                .collect(),
            layout: vec![layout; paragraphs.len()],
            paragraphs,
            loaded: true,
            ..Default::default()
        }
    }

    /// The block that paragraph `para` is or, in a table, is in.
    pub fn block_of_para(&self, para: usize) -> Option<usize> {
        let is = |b: &ChapterBlock| matches!(b, ChapterBlock::Paragraph { para_idx, .. } if *para_idx == para);
        self.blocks.iter().position(|b| self.leaves_of(b).any(is))
    }

    /// The number of what the book keeps on one page (`break-inside: avoid`) that
    /// `block` belongs to, or 0.
    pub fn keep_group(&self, block: &ChapterBlock) -> u32 {
        match block {
            ChapterBlock::Paragraph { para_idx, .. } => self.layout_of(*para_idx).keep_group,
            ChapterBlock::Image { meta, .. } => meta.as_ref().map_or(0, |m| m.keep_group),
            ChapterBlock::Table(at) => self.tables.get(*at).map_or(0, |t| t.keep_group),
            ChapterBlock::Heading { .. } | ChapterBlock::Rule => 0,
        }
    }

    /// How many characters, or words, are counted in `blocks`.
    pub fn counted_in(&self, blocks: &[ChapterBlock], lang: Lang) -> u64 {
        blocks
            .iter()
            .flat_map(|b| self.leaves_of(b))
            .filter_map(|b| match b {
                ChapterBlock::Heading {
                    text, uncounted, ..
                } if !uncounted => Some(text),
                ChapterBlock::Paragraph {
                    para_idx,
                    uncounted: false,
                    spoiler: false,
                } => self.paragraphs.get(*para_idx),
                _ => None,
            })
            .map(|text| crate::reader_state::count_counted_chars(text, lang))
            .sum()
    }

    /// How the book sets paragraph `para`; the default when it says nothing.
    pub fn layout_of(&self, para: usize) -> &ParaLayout {
        static NONE: std::sync::LazyLock<ParaLayout> =
            std::sync::LazyLock::new(ParaLayout::default);
        self.layout.get(para).unwrap_or(&NONE)
    }

    /// The first-line indent of paragraph `para` in a Japanese book, in em:
    /// delegates to the shared [`hanstat_reading_core::typeset::para_indent_em`].
    pub fn ja_indent_em(&self, para: usize) -> f32 {
        let l = self.layout_of(para);
        let align = match l.align {
            ParaAlign::Start => hanstat_reading_core::typeset::Align::Start,
            ParaAlign::Center => hanstat_reading_core::typeset::Align::Center,
            ParaAlign::End => hanstat_reading_core::typeset::Align::End,
        };
        hanstat_reading_core::typeset::para_indent_em(
            hanstat_reading_core::typeset::ScriptLang::Ja,
            align,
            l.own_indent,
            l.indent_em,
            self.has_indents,
            self.paragraphs.get(para).and_then(|p| p.chars().next()),
            hanstat_reading_core::typeset::KoIndent::None,
            false,
        )
    }

    /// The first-line indent of paragraph `para` in a Korean book, in em
    /// (KLREQ §7.2): delegates to the shared [`hanstat_reading_core::typeset::para_indent_em`].
    pub fn ko_indent_em(&self, para: usize, mode: hanstat_reading_core::typeset::KoIndent) -> f32 {
        let l = self.layout_of(para);
        let align = match l.align {
            ParaAlign::Start => hanstat_reading_core::typeset::Align::Start,
            ParaAlign::Center => hanstat_reading_core::typeset::Align::Center,
            ParaAlign::End => hanstat_reading_core::typeset::Align::End,
        };
        let mut prev_is_body_para = false;
        for blk in &self.blocks {
            match blk {
                ChapterBlock::Paragraph {
                    para_idx, spoiler, ..
                } => {
                    if *para_idx == para {
                        break;
                    }
                    if !*spoiler {
                        prev_is_body_para = true;
                    }
                }
                ChapterBlock::Heading { .. } | ChapterBlock::Rule | ChapterBlock::Table(_) => {
                    prev_is_body_para = false;
                }
                ChapterBlock::Image { .. } => {}
            }
        }
        hanstat_reading_core::typeset::para_indent_em(
            hanstat_reading_core::typeset::ScriptLang::Ko,
            align,
            l.own_indent,
            l.indent_em,
            self.has_indents,
            self.paragraphs.get(para).and_then(|p| p.chars().next()),
            mode,
            prev_is_body_para,
        )
    }

    /// The first-line indent of paragraph `para` in a Chinese book, in em (CLREQ §6.2.1.1).
    pub fn zh_indent_em(&self, para: usize) -> f32 {
        let l = self.layout_of(para);
        let align = match l.align {
            ParaAlign::Start => hanstat_reading_core::typeset::Align::Start,
            ParaAlign::Center => hanstat_reading_core::typeset::Align::Center,
            ParaAlign::End => hanstat_reading_core::typeset::Align::End,
        };
        hanstat_reading_core::typeset::para_indent_em(
            hanstat_reading_core::typeset::ScriptLang::ZhHans,
            align,
            l.own_indent,
            l.indent_em,
            self.has_indents,
            self.paragraphs.get(para).and_then(|p| p.chars().next()),
            hanstat_reading_core::typeset::KoIndent::None,
            false,
        )
    }

    /// First-line indent of paragraph `para` in an English/German/French book (`latinreq` §6):
    /// honors book CSS `text-indent`, else 1.25 em after another body paragraph and 0 after headings/rules.
    pub fn latin_indent_em(&self, para: usize) -> f32 {
        let l = self.layout_of(para);
        let align = match l.align {
            ParaAlign::Start => hanstat_reading_core::typeset::Align::Start,
            ParaAlign::Center => hanstat_reading_core::typeset::Align::Center,
            ParaAlign::End => hanstat_reading_core::typeset::Align::End,
        };
        let mut prev_is_body_para = false;
        for blk in &self.blocks {
            match blk {
                ChapterBlock::Paragraph {
                    para_idx, spoiler, ..
                } => {
                    if *para_idx == para {
                        break;
                    }
                    if !*spoiler {
                        prev_is_body_para = true;
                    }
                }
                ChapterBlock::Heading { .. } | ChapterBlock::Rule | ChapterBlock::Table(_) => {
                    prev_is_body_para = false;
                }
                ChapterBlock::Image { .. } => {}
            }
        }
        hanstat_reading_core::typeset::para_indent_em(
            hanstat_reading_core::typeset::ScriptLang::Latin,
            align,
            l.own_indent,
            l.indent_em,
            self.has_indents,
            self.paragraphs.get(para).and_then(|p| p.chars().next()),
            hanstat_reading_core::typeset::KoIndent::None,
            prev_is_body_para,
        )
    }

    /// The 简/繁 switch changed this paragraph's length, so byte ranges from
    /// the book's own text no longer fit it.
    fn converted_len_differs(&self, para: usize) -> bool {
        self.original.as_ref().is_some_and(|o| {
            o.paragraphs.get(para).map(String::len) != self.paragraphs.get(para).map(String::len)
        })
    }

    /// Paragraphs aligned by original `para_idx` with spoiler translations and
    /// non-target-language paragraphs blanked out so Read Aloud never reads
    /// English translations while keeping exact `para_idx` highlighting aligned.
    pub fn speakable_paragraphs(&self, lang: Lang) -> Vec<String> {
        let mut out = vec![String::new(); self.paragraphs.len()];
        for blk in self.leaves() {
            if let ChapterBlock::Paragraph {
                para_idx, spoiler, ..
            } = blk
                && !*spoiler
                && let Some(text) = self.paragraphs.get(*para_idx)
                && text
                    .chars()
                    .any(|c| hanstat_reading_core::tree::counted(lang, c))
            {
                out[*para_idx] = text.clone();
            }
        }
        out
    }
}

/// Snapshot of user's real Hanstat workspace state.
pub struct YeduStore {
    pub history: History,
    pub settings: Settings,
    pub known: known::Settings,
    pub plan_settings: hanstat::plan::Settings,
    pub columns: hanstat::library_columns::Columns,
    pub columns_rev: u64,
    pub summary: Summary,
    pub books: Vec<BookRow>,
    pub books_rev: u64,
    pub covers: HashMap<String, CoverAsset>,
    /// Authors in the files of books, as far as those were read.
    pub file_authors: HashMap<String, String>,
    pub open_book: Option<OpenBook>,
    pub known_words_total: usize,
    pub left_out: HashSet<String>,
    pub removed_undo: Option<(String, String)>,
    pub load_warning: Option<String>,
}

impl YeduStore {
    pub fn load() -> Self {
        let (history, hist_warn) = History::load();
        let settings = Settings::load();
        let (known, known_warn) = known::Settings::load();
        let (plan_settings, plan_warn) = hanstat::plan::Settings::load();
        let columns = hanstat::library_columns::Columns::load();
        let left_out: HashSet<String> = plan_settings.left_out.iter().cloned().collect();

        let now = now_unix();
        let (summary, book_stats_map, places_map, tracker) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            let sum = st.summary(today);
            (
                sum,
                st.books.clone(),
                st.places.clone(),
                st.settings.clone(),
            )
        });

        let marked_read_map: HashMap<&str, &known::ReadBook> =
            known.read.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut books = Vec::new();
        for entry in history.all() {
            let bs = book_stats_map.get(&entry.id);
            let place = places_map.get(&entry.id);
            books.push(build_book_row(
                entry,
                bs,
                place,
                marked_read_map.get(entry.id.as_str()).copied(),
                &settings,
                &tracker,
            ));
        }

        // Covers are decoded asynchronously in parallel batches after window creation
        // so startup doesn't stall ~400 ms decoding 48 JPEGs on the UI thread.
        let covers = HashMap::new();

        let authors = open_authors();
        let mut file_authors = HashMap::new();
        for row in &mut books {
            if let Some(author) = authors.author(&row.id) {
                file_authors.insert(row.id.clone(), author.to_owned());
            }
            row.author = author_of(&settings, &file_authors, &row.id).to_owned();
        }

        let known_words_total = estimate_known_total(&known);
        let load_warning = hist_warn.or(known_warn).or(plan_warn);

        Self {
            history,
            settings,
            known,
            plan_settings,
            columns,
            columns_rev: 0,
            summary,
            books,
            books_rev: 0,
            covers,
            file_authors,
            open_book: None,
            known_words_total,
            left_out,
            removed_undo: None,
            load_warning,
        }
    }

    pub fn save_left_out(&mut self, plan: &mut hanstat::plan::Settings) {
        let mut sorted: Vec<String> = self.left_out.iter().cloned().collect();
        sorted.sort();
        plan.left_out = sorted.clone();
        self.plan_settings = plan.clone();
        let _ = plan.save();
    }

    pub fn refresh_reading_summary(&mut self) {
        let now = now_unix();
        let (summary, book_stats_map, places_map, tracker) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            (
                st.summary(today),
                st.books.clone(),
                st.places.clone(),
                st.settings.clone(),
            )
        });
        self.summary = summary;
        for row in &mut self.books {
            let bs = book_stats_map.get(&row.id);
            let place = places_map.get(&row.id);
            apply_reading(row, bs, place, &self.settings, &tracker);
        }
    }

    /// Rebuild `self.books` from `self.history` + `reading_stats` + `known.read`
    /// (missing covers are decoded asynchronously via `load_missing_covers_async`).
    pub fn rebuild_books_from_history(&mut self) {
        self.books_rev = self.books_rev.wrapping_add(1);
        let now = now_unix();
        let (summary, book_stats_map, places_map, tracker) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            (
                st.summary(today),
                st.books.clone(),
                st.places.clone(),
                st.settings.clone(),
            )
        });
        self.summary = summary;
        let marked_read_map: HashMap<&str, &known::ReadBook> =
            self.known.read.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut books = Vec::new();
        for entry in self.history.all() {
            let bs = book_stats_map.get(&entry.id);
            let place = places_map.get(&entry.id);
            let mut row = build_book_row(
                entry,
                bs,
                place,
                marked_read_map.get(entry.id.as_str()).copied(),
                &self.settings,
                &tracker,
            );
            row.author = author_of(&self.settings, &self.file_authors, &row.id).to_owned();
            books.push(row);
        }
        self.books = books;
    }

    pub fn author(&self, id: &str) -> &str {
        author_of(&self.settings, &self.file_authors, id)
    }

    /// Whether the user gave book `id` its title, here or on another device.
    pub fn is_renamed(&self, id: &str) -> bool {
        self.settings.book_titles_updated.contains_key(id)
    }

    /// The title in the file of a renamed book, if that is known.
    pub fn file_title(&self, id: &str) -> Option<&str> {
        self.settings.book_file_titles.get(id).map(String::as_str)
    }

    /// A row from a new analysis has the title of the file. One the user gave
    /// stays, and the file's is kept beside it.
    fn keep_title(&mut self, entry: &mut Entry) {
        if !self.is_renamed(&entry.id) {
            return;
        }
        let Some(mine) = self.history.find(&entry.id).map(|e| e.title.clone()) else {
            return;
        };
        let theirs = std::mem::replace(&mut entry.title, mine);
        if self.file_title(&entry.id) != Some(theirs.as_str()) {
            let titles = &mut self.settings.book_file_titles;
            titles.insert(entry.id.clone(), theirs);
            let _ = self.settings.save();
        }
    }

    /// [`History::record`] for an analysis.
    pub fn record_analysed(&mut self, mut entry: Entry) -> Result<bool, String> {
        self.keep_title(&mut entry);
        self.history.record(entry, false)
    }

    /// [`History::refresh`] for an analysis.
    pub fn refresh_analysed(&mut self, mut entry: Entry) -> Result<bool, String> {
        self.keep_title(&mut entry);
        self.history.refresh(entry)
    }

    /// Renames a book at a time, `at` in Unix milliseconds. The settings are
    /// the caller's to save.
    pub fn rename(&mut self, id: &str, title: &str, at: u64) -> Result<(), String> {
        let Some(mut entry) = self.history.find(id).cloned() else {
            return Ok(());
        };
        if !self.is_renamed(id) {
            let titles = &mut self.settings.book_file_titles;
            titles.insert(id.to_owned(), entry.title.clone());
        }
        let titles = &mut self.settings.book_titles_updated;
        titles.insert(id.to_owned(), at);
        if entry.title != title {
            title.clone_into(&mut entry.title);
            self.history.record(entry, false)?;
        }
        if let Some(open) = self.open_book.as_mut().filter(|o| o.id == id) {
            title.clone_into(&mut open.title);
        }
        rs::rename(id, title);
        for mark in self.known.read.iter_mut().filter(|r| r.id == id) {
            title.clone_into(&mut mark.title);
        }
        Ok(())
    }

    /// Takes in the author another device was given. `true` when it is newer.
    pub fn merge_author(&mut self, id: &str, author: &str, at: u64) -> bool {
        let mine = self.settings.book_authors.get(id);
        if at == 0 || mine.is_some_and(|a| a.updated_at >= at) {
            return false;
        }
        let author = author.to_owned();
        let updated_at = at;
        self.settings.book_authors.insert(
            id.to_owned(),
            hanstat::settings::BookAuthor { author, updated_at },
        );
        true
    }

    /// What the user typed about a deleted book goes with it. Another device
    /// tells it again if the book comes back from there.
    pub fn forget_names(&mut self, id: &str) {
        let s = &mut self.settings;
        s.book_titles_updated.remove(id);
        s.book_file_titles.remove(id);
        s.book_authors.remove(id);
        self.file_authors.remove(id);
        self.covers.remove(id);
    }

    /// Return `(book_id, file_path, spine, offset)` for books that have a saved
    /// reader place without a cached book-progress fraction, prioritized by recency.
    pub fn missing_place_progress_targets(&self) -> Vec<(String, PathBuf, rs::LeftAt)> {
        let places = rs::with(|st| st.places.clone());
        let books_dir = hanstat::books::dir_in(&History::path());
        let mut items: Vec<(u64, String, PathBuf, rs::LeftAt)> = self
            .books
            .iter()
            .filter_map(|row| {
                let place = places.get(&row.id)?;
                if place.progress.is_some() {
                    return None;
                }
                let path =
                    hanstat::books::stored(&books_dir, &row.id).unwrap_or_else(|| row.path.clone());
                if !path.is_file() {
                    return None;
                }
                Some((
                    row.last_read.unwrap_or(place.saved),
                    row.id.clone(),
                    path,
                    *place,
                ))
            })
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        items
            .into_iter()
            .map(|(_, id, path, place)| (id, path, place))
            .collect()
    }

    /// Return book IDs that don't yet have a decoded cover in memory (prioritizing
    /// recently read books first so Home covers appear immediately).
    pub fn missing_cover_ids(&self) -> Vec<String> {
        let mut missing: Vec<(&BookRow, u64)> = self
            .books
            .iter()
            .filter(|b| !self.covers.contains_key(&b.id))
            .map(|b| (b, b.last_read.unwrap_or(0)))
            .collect();
        missing.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.analysed.cmp(&a.0.analysed)));
        missing.into_iter().map(|(b, _)| b.id.clone()).collect()
    }

    /// Hero book: most recently read (not hidden from Home), else newest analyzed book.
    fn hero_book_with_hidden<'a>(
        &'a self,
        hidden: &std::collections::BTreeSet<String>,
    ) -> Option<&'a BookRow> {
        self.books
            .iter()
            .filter(|b| b.last_read.is_some() && !hidden.contains(&b.id))
            .max_by_key(|b| b.last_read.unwrap_or(0))
            .or_else(|| self.books.iter().find(|b| !hidden.contains(&b.id)))
            .or_else(|| self.books.first())
    }

    pub fn hero_book(&self) -> Option<&BookRow> {
        rs::with(|st| {
            self.books
                .iter()
                .filter(|b| b.last_read.is_some() && !st.hidden_recent.contains(&b.id))
                .max_by_key(|b| b.last_read.unwrap_or(0))
                .or_else(|| {
                    self.books
                        .iter()
                        .find(|b| !st.hidden_recent.contains(&b.id))
                })
                .or_else(|| self.books.first())
        })
    }

    /// Up to 8 recently read books (excluding the hero book, hidden_recent,
    /// and any books without reading stats / whose stats were reset).
    pub fn recent_books(&self) -> Vec<&BookRow> {
        let hidden = rs::with(|st| st.hidden_recent.clone());
        let hero_id = self.hero_book_with_hidden(&hidden).map(|b| b.id.as_str());
        let mut list: Vec<&BookRow> = self
            .books
            .iter()
            .filter(|b| {
                b.last_read.is_some() && Some(b.id.as_str()) != hero_id && !hidden.contains(&b.id)
            })
            .collect();
        list.sort_by(|a, b| {
            b.last_read
                .unwrap_or(0)
                .cmp(&a.last_read.unwrap_or(0))
                .then_with(|| b.analysed.cmp(&a.analysed))
        });
        list.truncate(8);
        list
    }

    /// The books of language `lang`.
    pub fn books_for_language(&self, lang: Lang) -> Vec<&BookRow> {
        self.books.iter().filter(|b| b.lang == lang).collect()
    }

    /// The languages the Library has books in, in [`Lang::ALL`] order.
    pub fn book_langs(&self) -> Vec<Lang> {
        Lang::ALL
            .into_iter()
            .filter(|&l| self.books.iter().any(|b| b.lang == l))
            .collect()
    }

    /// Resolve the on-disk path + metadata for a library book ID (instant, no file parsing).
    pub fn resolve_book_open_target(&self, id: &str) -> Result<(PathBuf, String, String), String> {
        let Some(row) = self.books.iter().find(|b| b.id == id) else {
            return Err("Book not found in Library.".to_owned());
        };
        let path = hanstat::books::stored(&hanstat::books::dir_in(&History::path()), &row.id)
            .unwrap_or_else(|| row.path.clone());
        Ok((path, row.id.clone(), row.title.clone()))
    }

    /// Install an asynchronously loaded `OpenBook` + optional decoded cover into the store.
    pub fn install_open_book(&mut self, open: OpenBook, cover: Option<CoverAsset>) {
        if let Some(asset) = cover {
            self.covers.entry(open.id.clone()).or_insert(asset);
        }
        self.open_book = Some(open);
    }

    /// Load a book from disk (EPUB or TXT) into `open_book` for Book Analysis and Reader.
    pub fn open_book_by_id(&mut self, id: &str) -> Result<(), String> {
        let (path, rid, title) = self.resolve_book_open_target(id)?;
        self.open_book_from_path(&path, Some(&rid), Some(&title))
    }

    pub fn open_book_from_path(
        &mut self,
        path: &Path,
        existing_id: Option<&str>,
        title_override: Option<&str>,
    ) -> Result<(), String> {
        let need_cover = existing_id.is_none_or(|id| !self.covers.contains_key(id));
        let (open, cover) = load_open_book_blocking(path, existing_id, title_override, need_cover)?;
        self.install_open_book(open, cover);
        Ok(())
    }

    pub fn set_daily_goal(&mut self, minutes: u32, chars: u64) {
        let now = now_unix();
        rs::update_meta(|st| {
            let today = rs::day_of(now, &st.settings);
            st.set_goal(today, minutes, chars);
        });
        let _ = rs::save();
        crate::sync_backend::touch_sync_settings(&["tracker"]);
        self.refresh_reading_summary();
    }

    /// Update only the daily minutes goal while preserving any existing character goal.
    pub fn set_daily_goal_minutes(&mut self, minutes: u32) {
        let now = now_unix();
        let cur_chars = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            st.goal_on(today).map_or(0, |g| g.chars)
        });
        self.set_daily_goal(minutes, cur_chars);
    }

    /// Update only the daily characters goal while preserving any existing minutes goal.
    #[allow(dead_code)]
    pub fn set_daily_goal_chars(&mut self, chars: u64) {
        let now = now_unix();
        let cur_mins = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            st.goal_on(today).map_or(0, |g| g.minutes)
        });
        self.set_daily_goal(cur_mins, chars);
    }

    /// Snapshot of currently marked-read books for background rule / across-books recomputation.
    pub fn read_book_snapshots(&self) -> Vec<ReadBookSnapshot> {
        self.known
            .read
            .iter()
            .map(|rb| ReadBookSnapshot {
                id: rb.id.clone(),
                lang: rb.lang(),
                rule: (rb.percent, rb.min_count),
                no_words: rb.no_words,
                words: rb.words.clone(),
            })
            .collect()
    }

    /// Apply computed per-book word re-selections and per-language across-books
    /// words onto the live `known.json`. Returns `Ok(true)` if anything changed.
    pub fn apply_read_rule_update(&mut self, update: ReadRuleUpdate) -> Result<bool, String> {
        use hanstat::android_lan_core::tombstones::LocalSyncTombstones;
        let mut next = self.known.clone();
        let mut changed = false;
        let mut bumped_ids: HashSet<String> = HashSet::new();
        if update.reselect_books {
            let now = now_unix();
            let tombstones = LocalSyncTombstones::load();
            for rb in &mut next.read {
                if rb.no_words {
                    continue;
                }
                let Some(words) = update.reselected.get(&rb.id) else {
                    continue;
                };
                if rb.percent != update.percent
                    || rb.min_count != update.min_count
                    || rb.words != *words
                {
                    let read_ts = tombstones.synced.read_mark_secs(&rb.id, now);
                    rb.percent = update.percent;
                    rb.min_count = update.min_count;
                    rb.added = words.len();
                    rb.words = words.clone();
                    // Bump the mark timestamp (whole seconds) so LAN/Dropbox sync
                    // propagates the re-selected words to other devices.
                    rb.read = read_ts.max(rb.read.saturating_add(1));
                    bumped_ids.insert(rb.id.clone());
                    changed = true;
                }
            }
        }
        for (lang, snapshot) in update.across_by_lang {
            let active = next
                .read
                .iter()
                .filter(|b| b.lang() == lang && !b.no_words)
                .count();
            let previous = if next
                .read
                .iter()
                .any(|b| b.lang() == lang && bumped_ids.contains(&b.id))
            {
                Default::default()
            } else {
                next.across_snapshot(lang)
            };
            if next.set_across_snapshot(lang, snapshot.refresh(previous, active)) {
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        next.save()?;
        self.known = next;
        if !bumped_ids.is_empty() {
            for book in &mut self.books {
                if bumped_ids.contains(&book.id) {
                    book.marked_read_at = self.known.read_book(&book.id).map(|m| m.read);
                }
            }
            self.books_rev = self.books_rev.wrapping_add(1);
        }
        self.known_words_total = estimate_known_total(&self.known);
        Ok(true)
    }

    /// Apply marks atomically to known.json. Editing dates never re-selects words.
    pub fn save_read_marks(
        &mut self,
        ids: &[String],
        dates: Option<(Option<i32>, i32)>,
        percent: u8,
        min_count: u32,
        fold_zh: bool,
    ) -> Result<(), String> {
        use hanstat::android_lan_core::tombstones::{LocalSyncTombstones, now_unix_ms};
        let hist_path = History::path();
        let mut next = self.known.clone();
        let now = now_unix();
        let tombstones = LocalSyncTombstones::load();
        let mut unmarked = Vec::new();
        let mut touched_langs: HashSet<Lang> = HashSet::new();
        for id in ids {
            let Some((started, finished)) = dates else {
                // Remembered for sync, so a device that still has the mark (or
                // has the book no longer in its Library) doesn't bring it back.
                let removed_lang = next.read_book(id).map(known::ReadBook::lang);
                if next.unset_read(id) {
                    unmarked.push(id);
                    let _ =
                        std::fs::remove_file(hanstat::profile::read_copy_path_in(&hist_path, id));
                    if let Some(lang) = removed_lang {
                        touched_langs.insert(lang);
                    }
                }
                continue;
            };
            // After any earlier unmarking, so sync keeps this mark.
            let now = tombstones.synced.read_mark_secs(id, now);
            if let Some(record) = next.read.iter_mut().find(|r| r.id == *id) {
                record.started = started;
                record.finished = Some(finished);
                // LAN sync uses the mark timestamp as its version, in whole seconds.
                record.read = now.max(record.read.saturating_add(1));
                continue;
            }
            let book = self
                .books
                .iter()
                .find(|b| b.id == *id)
                .ok_or("Book no longer in library")?;
            let words: Vec<String> = load_or_freeze_read_profile(&hist_path, id)
                .map(|p| {
                    known::read_selection(&p.words, percent, min_count)
                        .into_iter()
                        .map(|(w, _)| w.clone())
                        .collect()
                })
                .unwrap_or_default();
            let mut rb = known::ReadBook {
                lang: None,
                id: id.clone(),
                korean: book.lang.is_ko(),
                title: book.title.clone(),
                read: now,
                percent,
                min_count,
                added: words.len(),
                words,
                no_words: false,
                started,
                finished: Some(finished),
                han: book.han_total,
            };
            rb.set_lang(book.lang);
            touched_langs.insert(book.lang);
            next.set_read(rb);
        }
        if !touched_langs.is_empty() {
            let snapshots: Vec<ReadBookSnapshot> = next
                .read
                .iter()
                .filter(|rb| touched_langs.contains(&rb.lang()))
                .map(|rb| ReadBookSnapshot {
                    id: rb.id.clone(),
                    lang: rb.lang(),
                    rule: (rb.percent, rb.min_count),
                    no_words: rb.no_words,
                    words: rb.words.clone(),
                })
                .collect();
            let langs: Vec<Lang> = touched_langs.into_iter().collect();
            let update = compute_read_rule_update_for_langs(
                &hist_path, &snapshots, &langs, percent, min_count, fold_zh, false,
            );
            for (lang, snapshot) in update.across_by_lang {
                let active = snapshots
                    .iter()
                    .filter(|b| b.lang == lang && !b.no_words)
                    .count();
                let previous = if unmarked.is_empty() {
                    next.across_snapshot(lang)
                } else {
                    Default::default()
                };
                next.set_across_snapshot(lang, snapshot.refresh(previous, active));
            }
        }
        next.save()?;
        // The start day outlives the mark: the book is only not finished after all.
        for id in &unmarked {
            if let Some(record) = self.known.read_book(id) {
                rs::set_started(std::slice::from_ref(*id), record.started);
            }
        }
        if !unmarked.is_empty() {
            rs::save()?;
        }
        LocalSyncTombstones::update(|t| {
            for id in unmarked {
                t.record_read_unmarked(id, now_unix_ms());
            }
        })?;
        self.known = next;
        let day_start = rs::with(|st| st.settings.day_start_hour);
        for book in &mut self.books {
            if ids.contains(&book.id) {
                let mark = self.known.read_book(&book.id);
                book.marked_read_at = mark.map(|m| m.read);
                book.marked_read = book.marked_read_at.is_some();
                book.extra.read_day = mark.map(|m| mark_day(m, day_start));
            }
        }
        self.books_rev = self.books_rev.wrapping_add(1);
        self.known_words_total = estimate_known_total(&self.known);
        self.refresh_reading_summary();
        Ok(())
    }

    pub fn cover_for(&self, id: &str) -> Option<&CoverAsset> {
        self.covers.get(id)
    }

    /// The part of [`crate::replace::Kept::move_book`] that this store and the
    /// files next to it keep: history entry, reading stats, place, saved items,
    /// read mark and more.
    pub fn rekey_book(&mut self, old: &str, new: &str, moved: crate::replace::Moved<'_>) {
        if old.is_empty() || new.is_empty() || old == new {
            return;
        }
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
            ts.record_book_rekeyed(old, new, now_ms);
        });
        let _ = hanstat::covers::store().rekey(old, new);
        // The new edition may be in the list already, under its own title.
        let given = self.is_renamed(old).then(|| self.history.find(old));
        let given = given.flatten().map(|e| e.title.clone());
        if let (Some(title), Some(mut entry)) = (given, self.history.find(new).cloned()) {
            let theirs = std::mem::replace(&mut entry.title, title);
            let titles = &mut self.settings.book_file_titles;
            titles.insert(new.to_owned(), theirs);
            let _ = self.history.record(entry, false);
        }
        let _ = self.history.rekey(old, new);
        if self.columns.rekey(old, new) {
            self.columns_rev = self.columns_rev.wrapping_add(1);
            let _ = self.columns.save();
        }
        let _ = hanstat::android_lan_core::saved::rekey_book(old, new, |items| {
            moved.items(items);
        });
        let _ = hanstat::android_lan_core::revisions::Revisions::update(|revs| {
            revs.rekey(old, new);
        });
        let _ = crate::saved_words::rekey_book(old, new);
        let _ = crate::script_view::SavedState::rekey(old, new);
        // Migrate settings overrides (book_inputs, book_series, timestamps) without touching history/row.rs.
        let mut settings_changed = false;
        if let Some(entry) = self.history.find(old) {
            crate::sync_backend::keep_own_sections(entry, &self.settings);
        }
        if let Some(mut inp) = self.settings.book_inputs.remove(old) {
            if let crate::replace::Moved::Text(_) = moved {
                // The encoding was that of the old file.
                inp.encoding = Default::default();
            }
            self.settings
                .book_inputs
                .entry(new.to_owned())
                .or_insert(inp);
            settings_changed = true;
        }
        if let Some(segmenter) = self.settings.book_segmenters.remove(old) {
            let segmenters = &mut self.settings.book_segmenters;
            segmenters.entry(new.to_owned()).or_insert(segmenter);
            settings_changed = true;
        }
        let other_text = matches!(moved, crate::replace::Moved::Text(_));
        let chapter = |n| moved.chapter(n);
        if crate::sync_backend::rekey_analysis_overrides(old, new, other_text, chapter) {
            // Analysed before the chapters left out were known.
            let _ = self.history.set_sections(new, None);
        }
        if let Some(ser) = self.settings.book_series.remove(old) {
            self.settings
                .book_series
                .entry(new.to_owned())
                .or_insert(ser);
            settings_changed = true;
        }
        if let Some(ts) = self.settings.book_inputs_updated.remove(old) {
            self.settings
                .book_inputs_updated
                .entry(new.to_owned())
                .or_insert(ts);
            settings_changed = true;
        }
        if let Some(ts) = self.settings.book_titles_updated.remove(old) {
            self.settings
                .book_titles_updated
                .entry(new.to_owned())
                .or_insert(ts);
            settings_changed = true;
        }
        if let Some(title) = self.settings.book_file_titles.remove(old) {
            let titles = &mut self.settings.book_file_titles;
            titles.entry(new.to_owned()).or_insert(title);
            settings_changed = true;
        }
        if let Some(author) = self.settings.book_authors.remove(old) {
            let authors = &mut self.settings.book_authors;
            authors.entry(new.to_owned()).or_insert(author);
            settings_changed = true;
        }
        if settings_changed {
            let _ = self.settings.save();
        }
        rs::rekey(old, new, |place| moved.place(place));
        if let Some(entry) = self.history.find(new) {
            rs::edit(|s| {
                let Some(book) = s.books.get_mut(new) else {
                    return;
                };
                // The time it takes to read goes by the length of the new file.
                book.title.clone_from(&entry.title);
                if entry.stats.han_total > 0 {
                    book.han_total = entry.stats.han_total
                }
            });
        }
        let _ = rs::save();
        let copy = |id| hanstat::profile::read_copy_path_in(&History::path(), id);
        if self.known.read_book(new).is_some() {
            // Both were marked read. The mark of the file that stays is kept.
            if self.known.unset_read(old) {
                let _ = std::fs::remove_file(copy(old));
                let _ = self.known.save();
            }
        } else if let Some(mark) = self.known.read.iter_mut().find(|r| r.id == old) {
            mark.id = new.to_owned();
            if copy(old).is_file() {
                let _ = std::fs::rename(copy(old), copy(new));
            }
            let _ = self.known.save();
        }
        if let Some(cov) = self.covers.remove(old) {
            self.covers.insert(new.to_owned(), cov);
        }
        if self.books.iter().any(|b| b.id == new) {
            self.books.retain(|b| b.id != old);
        } else if let Some(row) = self.books.iter_mut().find(|b| b.id == old) {
            row.id = new.to_owned();
        }
        self.books_rev = self.books_rev.wrapping_add(1);
        // The old file goes last. Until here a crash leaves both books.
        if self.history.find(old).is_some() {
            let _ = self.history.remove(old);
        } else {
            hanstat::books::delete(&hanstat::books::dir_in(&History::path()), old);
        }
        self.refresh_reading_summary();
    }
}

/// Move the place and the saved passages of book `id` along with text put back
/// in its chapters (by spine index).
pub fn move_with_text(
    id: &str,
    moves: &std::collections::BTreeMap<u32, hanstat_media::catalogues::jjwxc::TextMoves>,
) {
    use hanstat_media::catalogues::jjwxc::{moved, moved_end};
    if moves.values().all(Vec::is_empty) {
        return;
    }
    if let Some(p) = rs::left_at(id)
        && let Some(m) = moves.get(&p.spine)
    {
        let to = moved(m, p.offset.try_into().unwrap_or(u32::MAX));
        rs::set_left_at(id, p.spine as usize, to as usize, None);
        let _ = rs::save();
    }
    let mut items = hanstat::android_lan_core::saved::load_book(id);
    let mut changed = false;
    for item in &mut items {
        let Some(m) = moves.get(&item.spine) else {
            continue;
        };
        let (start, end) = (moved(m, item.start), moved_end(m, item.start, item.end));
        // Without a range, a passage is found by its text.
        if (start, end) != (item.start, item.end) && (item.end > 0 || item.passage.is_none()) {
            (item.start, item.end) = (start, end);
            item.updated_at = hanstat::android_lan_core::tombstones::now_unix_ms();
            changed = true;
        }
    }
    if changed && let Err(e) = hanstat::android_lan_core::saved::write_book(id, &items) {
        eprintln!("Saved passages not moved: {e}");
    }
}

/// Compute a book's displayed reading progress (`0.0..=1.0`):
/// 1. Completed (`finished` in reader or explicitly `marked_read`) -> `1.0`.
/// 2. Saved reader position (`LeftAt.progress`) -> clamped to `0.0..=0.99`.
/// 3. Fallback to cumulative read + read-aloud characters / total chars -> `0.0..=0.99`.
pub fn compute_book_progress(
    completed: bool,
    place_progress: Option<f32>,
    counted_chars: u64,
    total_chars: u64,
) -> f32 {
    if completed {
        return 1.0;
    }
    if let Some(p) = place_progress.filter(|v| v.is_finite()) {
        return p.clamp(0.0, 0.99);
    }
    if total_chars > 0 && counted_chars > 0 {
        (counted_chars as f32 / total_chars as f32).clamp(0.0, 0.99)
    } else {
        0.0
    }
}

/// Compute exact book-position progress (`0.0..=1.0`) for a saved `(spine, offset)`
/// place by counting chapter characters off the UI thread.
pub fn compute_place_progress_blocking(path: &Path, place: &rs::LeftAt) -> Option<f32> {
    let (spine, mut offset) = (place.spine, place.offset);
    let target_spine = spine as usize;
    if let Ok(epub) = Epub::open(path, EncodingChoice::Auto, LanguageChoice::Auto) {
        if epub.spine.is_empty() {
            return None;
        }
        let mut sheets = SheetCache::default();
        let mut total_chars: u64 = 0;
        let mut chars_before: u64 = 0;
        let mut target_chars: u64 = 0;
        for (si, spine_path) in epub.spine.iter().enumerate() {
            let chapter = tree::build(&epub, spine_path, &mut sheets);
            let len = chapter.unit_count() as u64;
            if si < target_spine {
                chars_before += len;
            } else if si == target_spine {
                target_chars = len;
                // The offset of a place from another device is not a count.
                if let Some(source) = place.source {
                    let counted = chapter.counted_sources(chapter.lang);
                    offset = counted.partition_point(|&at| at < source) as u64;
                }
            }
            total_chars += len;
        }
        if total_chars > 0 {
            let through = (chars_before + offset.min(target_chars)).min(total_chars);
            return Some((through as f32 / total_chars as f32).clamp(0.0, 1.0));
        }
        return Some(
            (target_spine.min(epub.spine.len()) as f32 / epub.spine.len() as f32).clamp(0.0, 1.0),
        );
    }

    let book: Book = InputOptions::default().load(path, None).ok()?;
    let mut total_chars: u64 = 0;
    let mut chars_before: u64 = 0;
    let mut target_chars: u64 = 0;
    for (si, sec) in book.sections.iter().enumerate() {
        let len: u64 = sec
            .paragraphs
            .iter()
            .map(|p| crate::reader_state::count_counted_chars(p, book.lang))
            .sum();
        if si < target_spine {
            chars_before += len;
        } else if si == target_spine {
            target_chars = len;
        }
        total_chars += len;
    }
    if total_chars > 0 {
        let through = (chars_before + offset.min(target_chars)).min(total_chars);
        Some((through as f32 / total_chars as f32).clamp(0.0, 1.0))
    } else {
        None
    }
}

fn build_book_row(
    e: &Entry,
    bs: Option<&rs::BookStats>,
    place: Option<&rs::LeftAt>,
    mark: Option<&known::ReadBook>,
    settings: &Settings,
    tracker: &rs::TrackerSettings,
) -> BookRow {
    let marked_read_at = mark.map(|m| m.read);
    let marked_read = marked_read_at.is_some();
    let known = e.stats.known.as_ref();
    let known_pct = known.map(|k| k.running_words);
    let difficulty = known.map(|k| k.difficulty());

    let mut row = BookRow {
        id: e.id.clone(),
        title: e.title.clone(),
        author: String::new(),
        path: e.path.clone(),
        lang: e.stats.language.lang(),
        variant: e.stats.variant.clone(),
        format: e.stats.format.clone(),
        segmenter: e.stats.segmenter.clone(),
        han_total: e.stats.han_total,
        han_unique: e.stats.han_unique,
        words_total: e.stats.words_total,
        words_unique: e.stats.words_unique,
        words_for_98: e.stats.words_for_98,
        known_pct,
        unique_known_pct: known.map(|k| k.unique_words),
        unknown_words: known.map(|k| k.unknown_words),
        difficulty,
        analysed: e.analysed,
        last_read: None,
        read_secs: 0.0,
        read_chars: 0,
        finished: false,
        marked_read,
        marked_read_at,
        progress: 0.0,
        est_minutes_left: 0.0,
        extra: BookRowExtra {
            sections_included: e.stats.sections_included,
            sections_total: e.stats.sections_total,
            unique_chars_known_pct: known.map(|k| k.unique_chars),
            read_day: mark.map(|m| mark_day(m, tracker.day_start_hour)),
            ..BookRowExtra::default()
        },
    };
    apply_reading(&mut row, bs, place, settings, tracker);
    row
}

/// The day a marked-read book counts as finished: the one given by hand,
/// else the day it was marked.
fn mark_day(m: &known::ReadBook, day_start_hour: u32) -> i32 {
    m.finished
        .unwrap_or_else(|| rs::local_day(m.read as f64, day_start_hour))
}

/// What Progress read from the files of books, shared with it.
fn open_authors() -> hanstat_progress::history::shelf::Authors {
    let path = hanstat::models::app_dir().join("progress-books.json");
    hanstat_progress::history::shelf::Authors::open(&path)
}

fn author_of<'a>(settings: &'a Settings, files: &'a HashMap<String, String>, id: &str) -> &'a str {
    let typed = settings.book_authors.get(id).map(|a| &a.author);
    typed.or_else(|| files.get(id)).map_or("", String::as_str)
}

/// Reads the authors of `books`, id and file, off the UI thread.
pub fn read_file_authors(books: Vec<(String, PathBuf)>) -> Vec<(String, String)> {
    let mut authors = open_authors();
    let dir = hanstat::books::dir_in(&History::path());
    let mut found = Vec::new();
    for (i, (id, path)) in books.into_iter().enumerate() {
        let file = hanstat::books::stored(&dir, &id).unwrap_or(path);
        if file.is_file() {
            let author = authors.read(&id, &file).to_owned();
            found.push((id, author));
        }
        if i % 50 == 49 {
            authors.save();
        }
    }
    authors.save();
    found
}

/// Makes the covers that show something else than they should: chosen here,
/// on another device, or for a new edition. Returns the ids of those books.
pub fn make_due_covers(books: &HashMap<String, PathBuf>) -> Vec<String> {
    let dir = hanstat::books::dir_in(&History::path());
    let due = hanstat::covers::store().due().into_iter();
    due.filter_map(|(id, wanted)| {
        let path = books.get(&id)?;
        let file = hanstat::books::stored(&dir, &id).unwrap_or_else(|| path.clone());
        hanstat::covers::make(&id, &wanted, &file).ok()?;
        // It goes by time in seconds and size.
        let _ = std::fs::remove_file(cover_thumb_cache_path(&id));
        Some(id)
    })
    .collect()
}

/// Fill in a row's reading figures from the reading stats.
fn apply_reading(
    row: &mut BookRow,
    bs: Option<&rs::BookStats>,
    place: Option<&rs::LeftAt>,
    settings: &Settings,
    tracker: &rs::TrackerSettings,
) {
    let totals = bs.map(|b| b.totals()).unwrap_or_default();
    row.read_secs = totals.read_secs;
    row.read_chars = totals.read_chars;
    row.last_read = bs
        .and_then(|b| b.sessions.last().map(|s| s.end).or(b.first_read))
        .max(place.map(|p| p.saved));
    row.finished =
        bs.is_some_and(|b| b.finished.is_some()) || place.is_some_and(|p| p.is_finished());
    let completed = row.is_completed();
    let total_chars = bs
        .map(|b| b.han_total)
        .filter(|&n| n > 0)
        .unwrap_or(row.han_total);
    let counted_chars = totals.read_chars.saturating_add(totals.listen_chars);
    row.progress = compute_book_progress(
        completed,
        place.and_then(|p| p.progress),
        counted_chars,
        total_chars,
    );
    let cpm = settings.effective_cpm_of(row.lang, rs::measured_now_of(row.lang));
    let rem_chars = (total_chars as f64 * (1.0 - row.progress as f64)).max(0.0);
    row.est_minutes_left = if completed { 0.0 } else { rem_chars / cpm };

    let counted = tracker.goal_day(&totals);
    let x = &mut row.extra;
    x.est_minutes_total = total_chars as f64 / cpm;
    x.time_read_secs = counted.read_secs;
    x.chars_read = counted.read_chars;
    x.listen_secs = totals.listen_secs;
    x.speed = bs.and_then(|b| b.speed(tracker.speed_audio));
    x.sessions = bs.map_or(0, |b| b.sessions.len());
    x.days_read = bs.map_or(0, |b| {
        b.days
            .values()
            .filter(|d| !tracker.goal_day(d).is_empty())
            .count()
    });
    x.first_read = bs.and_then(|b| b.first_read);
    x.finished_at = bs.and_then(|b| b.finished);
    x.last_read_day = bs.and_then(|b| b.days.keys().next_back().copied());
}

/// Load an EPUB or TXT book off the UI thread in a single pass (`Epub::open_bounded`
/// without double-parsing via `InputOptions::load` and without full-book bigram counting).
pub fn load_open_book_blocking(
    path: &Path,
    existing_id: Option<&str>,
    title_override: Option<&str>,
    need_cover: bool,
) -> Result<(OpenBook, Option<CoverAsset>), String> {
    let id = existing_id
        .map(str::to_owned)
        .or_else(|| hanstat::history::file_id(path).ok())
        .unwrap_or_else(|| format!("local:{}", path.display()));

    let mut chapters = Vec::new();
    let mut toc_items: Vec<TocItem> = Vec::new();
    let mut epub_arc: Option<Arc<Epub>> = None;
    let mut title_opt: Option<String> = title_override.map(str::to_owned);
    let mut lang = Lang::Zh;
    let mut format_str = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
    {
        "EPUB".to_owned()
    } else {
        "TXT".to_owned()
    };
    let mut cover_asset: Option<CoverAsset> = None;

    let input_opts = hanstat::settings::Settings::load().inputs_for(path, Some(&id));

    // Single-pass open (in-memory ZIP avoids 800+ BufReader<File> seek flushes across spine chapters;
    // still avoids double-parsing with InputOptions::load and skips count_preview_freq).
    if let Ok(epub) = Epub::open(path, input_opts.encoding, input_opts.language) {
        lang = epub.lang;
        if title_opt.is_none() && !epub.title.trim().is_empty() {
            title_opt = Some(epub.title.clone());
        }
        if need_cover
            && let Some(cover_path) = &epub.cover
            && let Some(bytes) = epub.read_image(cover_path)
        {
            cover_asset = match hanstat::covers::store().chosen(&id) {
                Some(chosen) => chosen.and_then(|c| decode_cover_bytes(&c)),
                None => decode_cover_bytes(&bytes),
            };
        }

        let saved_place = rs::left_at(&id);
        let mut sheets = SheetCache::default();
        for entry in &epub.toc {
            toc_items.push(TocItem {
                label: entry.label.clone(),
                depth: entry.depth,
                spine: entry.spine,
                fragment: entry.fragment.clone(),
            });
        }

        let spine_len = epub.spine.len();
        if spine_len > 8 {
            // Lazy per-chapter DOM build: parse only the starting chapter and its immediate
            // neighbors upfront (~1-3 ms for an 800-chapter novel), leaving remaining chapters
            // as lightweight stubs that hydrate in the background right after the Reader opens.
            let mut target_spine = saved_place
                .as_ref()
                .map(|p| (p.spine as usize).min(spine_len.saturating_sub(1)))
                .unwrap_or(0);
            let mut eager_set: HashSet<usize> = HashSet::new();
            if saved_place.is_none() {
                for probe in 0..spine_len.min(5) {
                    let ch = build_epub_chapter_view(
                        &epub,
                        probe,
                        &epub.spine[probe],
                        lang,
                        &mut sheets,
                    );
                    if !ch.blocks.is_empty() {
                        target_spine = probe;
                        break;
                    }
                }
            }
            eager_set.insert(target_spine);
            if target_spine > 0 {
                eager_set.insert(target_spine - 1);
            }
            if target_spine + 1 < spine_len {
                eager_set.insert(target_spine + 1);
            }
            for (si, spine_path) in epub.spine.iter().enumerate() {
                if eager_set.contains(&si) {
                    chapters.push(build_epub_chapter_view(
                        &epub,
                        si,
                        spine_path,
                        lang,
                        &mut sheets,
                    ));
                } else {
                    let label = enclosing_toc_label(&epub.toc, si)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Chapter {}", si + 1));
                    chapters.push(ChapterView {
                        spine_idx: si,
                        spine_href: Some(spine_path.clone()),
                        label,
                        page_header: None,
                        layout: Vec::new(),
                        page_breaks: Vec::new(),
                        has_indents: false,
                        paragraphs: Vec::new(),
                        blocks: Vec::new(),
                        char_count: 0,
                        loaded: false,
                        counted_to_source: Vec::new(),
                        source_len: 0,
                        original: None,
                        ..Default::default()
                    });
                }
            }
            toc_items.retain(|t| t.spine < chapters.len());
        } else {
            let mut spine_to_chapter: HashMap<usize, usize> = HashMap::new();
            for (si, spine_path) in epub.spine.iter().enumerate() {
                let mut ch = build_epub_chapter_view(&epub, si, spine_path, lang, &mut sheets);
                if ch.blocks.is_empty() {
                    continue;
                }
                let ch_idx = chapters.len();
                spine_to_chapter.insert(si, ch_idx);
                if ch.label.is_empty() {
                    ch.label = format!("Chapter {}", ch_idx + 1);
                }
                chapters.push(ch);
            }
            toc_items.retain_mut(|t| {
                if let Some(&mapped) = spine_to_chapter.get(&t.spine) {
                    t.spine = mapped;
                    true
                } else {
                    false
                }
            });
        }
        epub_arc = Some(Arc::new(epub));
    }

    // Fallback to plain extract::Book sections only if streaming EPUB DOM produced no chapters
    if chapters.is_empty() {
        let book: Book = input_opts.load(path, None)?;
        lang = book.lang;
        format_str = book.format.to_owned();
        if title_opt.is_none() {
            title_opt = book.title.clone();
        }
        if need_cover
            && cover_asset.is_none()
            && let Some(bytes) = &book.cover
        {
            cover_asset = decode_cover_bytes(bytes);
        }
        for (si, sec) in book.sections.iter().enumerate() {
            let raw_chars: usize = sec.paragraphs.iter().map(|p| p.chars().count()).sum();
            if raw_chars == 0 {
                continue;
            }
            let char_count: usize = sec
                .paragraphs
                .iter()
                .map(|p| crate::reader_state::count_counted_chars(p, book.lang) as usize)
                .sum();
            let blocks: Vec<ChapterBlock> = (0..sec.paragraphs.len())
                .map(|i| ChapterBlock::Paragraph {
                    para_idx: i,
                    uncounted: false,
                    spoiler: false,
                })
                .collect();
            let explicit_label = sec.label.trim();
            let label = if explicit_label.is_empty() {
                format!("Section {}", chapters.len() + 1)
            } else {
                explicit_label.to_owned()
            };
            let page_header = (!explicit_label.is_empty()
                && !leading_paragraph_matches_label(explicit_label, &blocks, &sec.paragraphs))
            .then(|| explicit_label.to_owned());
            let mut view = ChapterView {
                spine_idx: si,
                spine_href: None,
                label,
                page_header,
                layout: Vec::new(),
                page_breaks: Vec::new(),
                has_indents: false,
                paragraphs: sec.paragraphs.clone(),
                blocks,
                char_count,
                loaded: true,
                ..Default::default()
            };
            view.index_own_text(book.lang);
            chapters.push(view);
        }
    }

    let title = title_opt
        .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .unwrap_or_else(|| "Untitled Book".to_owned());

    if chapters.is_empty() {
        chapters.push(ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Chapter 1".to_owned(),
            page_header: None,
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: vec!["(No readable text sections found in this file.)".to_owned()],
            blocks: vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        });
    }

    if toc_items.is_empty() {
        toc_items = chapters
            .iter()
            .enumerate()
            .map(|(i, c)| TocItem {
                label: c.label.clone(),
                depth: 0,
                spine: i,
                fragment: None,
            })
            .collect();
    }

    let chapter_prefix_chars = OpenBook::build_chapter_prefix_chars(&chapters);
    let mut open = OpenBook {
        id: id.clone(),
        title,
        path: path.to_path_buf(),
        lang,
        format: format_str,
        epub: epub_arc,
        toc: Arc::new(toc_items),
        chapters: Arc::new(chapters),
        chapter_prefix_chars: Arc::new(chapter_prefix_chars),
        current_chapter: 0,
        current_page: 0,
        pending_place: None,
        earlier_place: None,
        kept_place: None,
        word_freq: Arc::new(Vec::new()),
        char_freq: Arc::new(Vec::new()),
        images: Arc::new(HashMap::new()),
        image_lru: std::collections::VecDeque::new(),
        script: Default::default(),
        relocate_warning: None,
    };

    if let Some(place) = rs::left_at(&id) {
        let spine = place.spine as usize;
        let ch_idx = open
            .chapters
            .iter()
            .position(|c| c.spine_idx == spine)
            .or_else(|| open.chapters.iter().rposition(|c| c.spine_idx <= spine))
            .unwrap_or_else(|| spine.min(open.chapters.len().saturating_sub(1)));
        open.current_chapter = ch_idx;
        open.current_page = 0;
        let ch = &open.chapters[ch_idx];
        let counted = ch.source_for_counted(place.offset);
        let mut source = place.source.filter(|_| ch.is_shared());
        // Lazy relocation: if this place was accepted from sync without opening the book,
        // verify encoding and relocate against its synced excerpt now that the book is open.
        if let Some(src_val) = source
            && ch.spine_idx == spine
            && let (Some(epub), Some(href)) = (&open.epub, &ch.spine_href)
            && let Some(synced) =
                hanstat::android_lan_core::revisions::Revisions::load().pending_relocate(&id)
            && let Some(proof) = &synced.passage
        {
            let opt_key = hanstat::android_lan_core::revisions::options_key(input_opts);
            let enc_matches = epub.text_encoding.map(str::to_owned) == proof.encoding;
            let tree = tree::build(epub, href, &mut SheetCache::default());
            let relocated = if enc_matches {
                tree.relocate(src_val, &proof.excerpt)
            } else {
                None
            };
            match relocated {
                Some(new_src) => {
                    source = Some(new_src);
                    let new_offset = ch.counted_before(new_src) as usize;
                    let fresh_passage = hanstat_sync::lan::Passage {
                        encoding: epub.text_encoding.map(str::to_owned),
                        chapter: epub
                            .toc
                            .iter()
                            .find(|entry| entry.spine == spine)
                            .map_or_else(
                                || format!("Chapter {}", spine + 1),
                                |entry| entry.label.chars().take(250).collect(),
                            ),
                        excerpt: tree.source_excerpt(new_src).unwrap_or_default(),
                    };
                    let _ = hanstat::android_lan_core::revisions::Revisions::update(|r| {
                        r.finish_relocate(
                            &id,
                            &synced.revision,
                            new_src,
                            new_offset,
                            Some(fresh_passage),
                            opt_key,
                        );
                    });
                }
                None => {
                    let safe_src = if enc_matches {
                        src_val.min(ch.source_len)
                    } else {
                        0
                    };
                    source = Some(safe_src);
                    let safe_offset = ch.counted_before(safe_src) as usize;
                    let _ = hanstat::android_lan_core::revisions::Revisions::update(|r| {
                        r.finish_relocate(
                            &id,
                            &synced.revision,
                            safe_src,
                            safe_offset,
                            None,
                            opt_key,
                        );
                    });
                    if !enc_matches {
                        open.relocate_warning = Some(
                            "The synced position used a different text encoding. Match this book’s reading options if needed."
                                .to_owned(),
                        );
                    }
                }
            }
        }
        let earlier = !place.exact && place.offset > 0 && ch.spine_idx == spine;
        // A place from another device has a right source position.
        let earlier = earlier
            && source.is_none_or(|source| {
                let (Some(epub), Some(href)) = (&open.epub, &ch.spine_href) else {
                    return false;
                };
                let tree = tree::build(epub, href, &mut SheetCache::default());
                source == crate::place::earlier_source(&tree, open.lang, place.offset)
            });
        open.pending_place = Some(source.filter(|_| !earlier).unwrap_or(counted));
        open.earlier_place = earlier.then(|| ch.source_for_utf16(place.offset as u32));
    } else if let Some(first_non_empty) = open
        .chapters
        .iter()
        .position(|c| c.loaded && !c.blocks.is_empty())
    {
        open.current_chapter = first_non_empty;
    }

    Ok((open, cover_asset))
}

/// First non-empty TOC label attached directly to `spine_idx`.
fn direct_toc_label(toc: &[TocEntry], spine_idx: usize) -> Option<&str> {
    toc.iter()
        .find(|e| e.spine == spine_idx && !e.label.trim().is_empty())
        .map(|e| e.label.trim())
}

/// Enclosing TOC label for `spine_idx`: prefers a direct TOC match on `spine_idx`,
/// otherwise inherits the nearest preceding TOC entry (largest `spine < spine_idx`,
/// breaking ties by last occurrence in `toc`).
fn enclosing_toc_label(toc: &[TocEntry], spine_idx: usize) -> Option<&str> {
    if let Some(direct) = direct_toc_label(toc, spine_idx) {
        return Some(direct);
    }
    let mut best: Option<(usize, &str)> = None;
    for entry in toc {
        let label = entry.label.trim();
        if entry.spine < spine_idx
            && !label.is_empty()
            && best.is_none_or(|(best_spine, _)| entry.spine >= best_spine)
        {
            best = Some((entry.spine, label));
        }
    }
    best.map(|(_, label)| label)
}

fn normalized_text_eq(a: &str, b: &str) -> bool {
    let mut ai = a.chars().filter(|c| !c.is_whitespace());
    let mut bi = b.chars().filter(|c| !c.is_whitespace());
    loop {
        match (ai.next(), bi.next()) {
            (Some(x), Some(y)) if x == y => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// True when the chapter's first text paragraph (or first two paragraphs joined,
/// for split `"第三章"` + `"雨停的憧憬"` titles) already spells out `toc_label`.
fn leading_paragraph_matches_label(
    toc_label: &str,
    blocks: &[ChapterBlock],
    paragraphs: &[String],
) -> bool {
    let mut first_two = blocks.iter().filter_map(|b| match b {
        ChapterBlock::Paragraph { para_idx, .. } => paragraphs.get(*para_idx).map(String::as_str),
        _ => None,
    });
    let Some(p0) = first_two.next() else {
        return false;
    };
    if normalized_text_eq(p0, toc_label) {
        return true;
    }
    if let Some(p1) = first_two.next() {
        let mut combined = String::with_capacity(p0.len() + p1.len());
        combined.push_str(p0);
        combined.push_str(p1);
        if normalized_text_eq(&combined, toc_label) {
            return true;
        }
    }
    false
}

/// Puts the small pictures among `blocks` into the lines they stand in.
/// `breaks`: numbers of the blocks that begin a page.
fn lift_line_pictures(
    blocks: &mut Vec<ChapterBlock>,
    layout: &mut Vec<ParaLayout>,
    breaks: &mut Vec<usize>,
) {
    let mut lifted = Vec::new();
    // Those before a heading's text come before the heading.
    let mut ahead: Vec<LinePicture> = Vec::new();
    let mut out: Vec<ChapterBlock> = Vec::with_capacity(blocks.len());
    for (at, mut block) in std::mem::take(blocks).into_iter().enumerate() {
        if let ChapterBlock::Heading { pictures, .. } = &mut block {
            pictures.append(&mut ahead);
        }
        if let ChapterBlock::Image {
            size: Some(own),
            meta,
            within: Some((para, byte)),
            ..
        } = &mut block
            && let Some(size) = meta.as_ref().and_then(|m| m.line_size(*own))
            && let Some(image) = meta.take()
        {
            let picture = LinePicture {
                at: *byte,
                size,
                image,
            };
            match (para, out.last_mut()) {
                (Some(para), _) => {
                    if layout.len() <= *para {
                        layout.resize(*para + 1, ParaLayout::default());
                    }
                    layout[*para].pictures.push(picture);
                }
                (None, Some(ChapterBlock::Heading { pictures, .. })) if *byte > 0 => {
                    pictures.push(picture);
                }
                _ => ahead.push(picture),
            }
            lifted.push(at);
            continue;
        }
        out.push(block);
    }
    *blocks = out;
    for at in breaks.iter_mut() {
        *at -= lifted.partition_point(|l| l < at);
    }
    breaks.dedup();
}

/// Build one EPUB chapter's flattened `ChapterView` from the open `Epub`.
pub fn build_epub_chapter_view(
    epub: &Epub,
    spine_idx: usize,
    spine_path: &str,
    lang: Lang,
    sheets: &mut SheetCache,
) -> ChapterView {
    let ch_dom = tree::build(epub, spine_path, sheets);
    let offsets = hanstat_reading_core::position::ChapterOffsets::new(&ch_dom.chars);
    let all_paths = epub.all_document_paths();
    let details =
        hanstat_reading_core::chapter::ChapterDetails::build(&ch_dom, &offsets, &all_paths);
    let mut flat = Flatten {
        styles: &ch_dom.styles,
        links: &ch_dom.links,
        spine_paths: &all_paths,
        blocks: Vec::new(),
        paras: Vec::new(),
        para_src: Vec::new(),
        layout: Vec::new(),
        page_breaks: Vec::new(),
        anchors: HashMap::new(),
        pending_anchors: Vec::new(),
        break_next: false,
        table_cells: Vec::new(),
        in_cell: false,
        leading_heading_img: false,
    };
    flat.block(&ch_dom.root, false, false, true, (0.0, 0.0));
    let Flatten {
        blocks: flat_blocks,
        paras: paragraphs,
        para_src,
        mut layout,
        page_breaks,
        anchors,
        leading_heading_img,
        mut table_cells,
        ..
    } = flat;
    let mut blocks = flat_blocks;
    // Enrich paragraphs, images, and rules with shared ChapterDetails CSS metadata.
    let mut para_utf16_starts = Vec::with_capacity(paragraphs.len());
    let mut acc_u16 = 0u32;
    for (pi, p) in paragraphs.iter().enumerate() {
        let shared_start = offsets.to_utf16(para_src[pi]);
        // Never before the paragraph above it, as lookups search this list.
        let start_u16 = shared_start.unwrap_or(acc_u16).max(acc_u16);
        para_utf16_starts.push(start_u16);
        acc_u16 = start_u16.saturating_add(p.encode_utf16().count() as u32);
        // The shared list has the headings too, so by place and not by number.
        let dpara = shared_start.and_then(|start| {
            let at = details.paragraphs.binary_search_by_key(&start, |d| d.start);
            details.paragraphs.get(at.ok()?)
        });
        if let Some(dpara) = dpara {
            if layout.len() <= pi {
                layout.resize(pi + 1, ParaLayout::default());
            }
            let l = &mut layout[pi];
            l.line_height = dpara.line_height;
            l.space_before = dpara.space_before;
            l.space_before_pct = dpara.space_before_pct;
            l.reader_gap = dpara.reader_gap;
            l.border_top = dpara.border_top;
            l.border_right = dpara.border_right;
            l.border_bottom = dpara.border_bottom;
            l.border_left = dpara.border_left;
            l.pad_top = dpara.pad_top;
            l.pad_bottom = dpara.pad_bottom;
            l.list_item = dpara.list_item;
            l.list_depth = dpara.list_depth;
            l.quote = dpara.quote;
            l.start_em = dpara.inset_start;
            l.end_em = dpara.inset_end;
            l.start_pct = dpara.inset_start_pct;
            l.end_pct = dpara.inset_end_pct;
            l.indent_pct = dpara.indent_pct;
            if dpara.own_indent && !l.own_indent {
                l.indent_em = dpara.indent_em;
                l.own_indent = true;
            }
            // Its marker begins the line, unless the book sets an indent.
            if dpara.list_item && !l.own_indent {
                l.indent_em = 0.0;
                l.own_indent = true;
            }
            l.justify = dpara.justify;
            l.box_id = dpara.box_id;
            l.keep_group = dpara.keep_group;
            l.drop_cap_chars = dpara.drop_cap_chars;
            l.drop_cap_lines = dpara.drop_cap_lines;
            l.lang = dpara.lang.clone();
            if dpara.quote && l.start_em < 1.0 && l.start_pct < 0.04 {
                l.start_em = 1.0;
            }
        }
    }
    // The shared list walks the same tree, so the images and rules come in the same order.
    let natural = |path: &str| match ch_dom.inline_svgs.get(path) {
        Some(svg) => hanstat_reading_core::epub::svg_size(svg),
        None => epub.image_size(path),
    };
    let set_image =
        |blk: &mut ChapterBlock,
         of: &mut dyn Iterator<Item = &hanstat_reading_core::chapter::ReaderImage>| {
            if let ChapterBlock::Image {
                path, size, meta, ..
            } = blk
            {
                // A file that is not in the book takes no room.
                *size = natural(path).or_else(|| {
                    let there = ch_dom.inline_svgs.contains_key(path) || epub.read(path).is_some();
                    (!there).then_some((1.0, 1.0))
                });
                *meta = of.next().filter(|m| m.path == *path).cloned().map(Box::new);
            }
        };
    let mut images = details.images.iter();
    let mut rules = details.rules.iter();
    let mut rule_meta = HashMap::new();
    for blk in &mut blocks {
        set_image(blk, &mut images);
    }
    let mut page_breaks = page_breaks;
    lift_line_pictures(&mut blocks, &mut layout, &mut page_breaks);
    for (bi, blk) in blocks.iter_mut().enumerate() {
        if matches!(blk, ChapterBlock::Rule)
            && let Some(rule) = rules.next()
        {
            rule_meta.insert(bi, rule.clone());
        }
    }
    for (table, rows) in table_cells.iter_mut().enumerate() {
        for (row, cells) in rows.iter_mut().enumerate() {
            for (at, cell) in cells.iter_mut().enumerate() {
                let of = details.tables.get(table).and_then(|t| t.rows.get(row));
                let mut images = of
                    .and_then(|r| r.cells.get(at))
                    .into_iter()
                    .flat_map(|c| &c.images);
                for blk in cell.iter_mut() {
                    set_image(blk, &mut images);
                }
                lift_line_pictures(cell, &mut layout, &mut Vec::new());
            }
        }
    }
    // Paragraphs of one box: its padding and lines are round all of them.
    for at in 1..layout.len() {
        if layout[at].box_id > 0 && layout[at].box_id == layout[at - 1].box_id {
            layout[at].pad_top = 0.0;
            layout[at].border_top = 0.0;
            layout[at - 1].pad_bottom = 0.0;
            layout[at - 1].border_bottom = 0.0;
        }
    }
    let has_indents = layout
        .iter()
        .any(|l| l.own_indent && !l.in_cell && !l.list_item);

    // Else counted below, once there is a view.
    let char_count = if lang == ch_dom.lang {
        ch_dom.unit_count() as usize
    } else {
        0
    };

    let direct_toc = direct_toc_label(&epub.toc, spine_idx);
    let enclosing_toc = enclosing_toc_label(&epub.toc, spine_idx);
    let first_heading = blocks.iter().find_map(|b| match b {
        ChapterBlock::Heading { text, .. } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    let has_leading_heading = leading_heading_img
        || blocks
            .iter()
            .take_while(|b| !matches!(b, ChapterBlock::Paragraph { .. }))
            .any(|b| matches!(b, ChapterBlock::Heading { text, .. } if !text.trim().is_empty()));
    let has_paragraph = blocks
        .iter()
        .any(|b| matches!(b, ChapterBlock::Paragraph { .. }));

    let label = direct_toc
        .map(str::to_owned)
        .or_else(|| first_heading.map(str::to_owned))
        .or_else(|| enclosing_toc.map(str::to_owned))
        .unwrap_or_else(|| format!("Chapter {}", spine_idx + 1));

    let page_header = direct_toc.and_then(|toc_lbl| {
        if !has_paragraph
            || has_leading_heading
            || leading_paragraph_matches_label(toc_lbl, &blocks, &paragraphs)
        {
            None
        } else {
            Some(toc_lbl.to_owned())
        }
    });

    let counted = ch_dom.counted_sources(lang);
    let tree_lang = ch_dom.lang;
    let chars = ch_dom.chars;
    let mut view = ChapterView {
        spine_idx,
        spine_href: Some(spine_path.to_owned()),
        label,
        page_header,
        paragraphs,
        layout,
        page_breaks,
        has_indents,
        blocks,
        char_count,
        loaded: true,
        anchors,
        para_utf16_starts,
        rule_meta,
        tables: details.tables,
        table_cells,
        inline_svgs: ch_dom.inline_svgs,
        ..Default::default()
    };
    if lang != tree_lang {
        view.char_count = view.counted_in(&view.blocks, lang) as usize;
    }
    view.index_text(&chars, counted);
    view
}

/// Background-hydrate any remaining unloaded EPUB chapters in a single pass with a shared `SheetCache`.
pub fn hydrate_unloaded_chapters_blocking(
    epub: &Epub,
    lang: Lang,
    targets: Vec<(usize, usize, String)>,
) -> Vec<(usize, ChapterView)> {
    let mut sheets = SheetCache::default();
    let mut out = Vec::with_capacity(targets.len());
    for (idx, spine_idx, spine_href) in targets {
        let ch = build_epub_chapter_view(epub, spine_idx, &spine_href, lang, &mut sheets);
        out.push((idx, ch));
    }
    out
}

fn count_preview_freq(
    para: &str,
    char_counts: &mut HashMap<char, u64>,
    token_counts: &mut HashMap<String, u64>,
) {
    let mut prev: Option<char> = None;
    for ch in para.chars() {
        let is_cjk = hanstat::chars::is_han(ch) || hanstat::korean::is_syllable(ch);
        if is_cjk {
            *char_counts.entry(ch).or_insert(0) += 1;
            if let Some(p) = prev {
                let mut s = String::with_capacity(8);
                s.push(p);
                s.push(ch);
                *token_counts.entry(s).or_insert(0) += 1;
            }
            prev = Some(ch);
        } else {
            prev = None;
        }
    }
}

/// Ruby over a paragraph's text: the base's byte range in the paragraph and
/// the annotation. Drawn over the laid-out text; it never moves it.
#[derive(Clone, Debug, PartialEq)]
pub struct RubySpan {
    pub bytes: std::ops::Range<usize>,
    pub text: String,
    /// `true` for Sudachi-generated furigana overlays (drawn in secondary ink);
    /// `false` for the book's own `<ruby>` annotations.
    pub generated: bool,
}

/// Emphasis marks (傍点, CSS `text-emphasis`) over a range of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct EmphasisSpan {
    pub bytes: std::ops::Range<usize>,
    pub mark: hanstat_reading_core::style::Emphasis,
    /// CSS `text-emphasis-color`; `None` = text colour.
    pub color: Option<hanstat_reading_core::style::Color32>,
    /// `None` = language default (`under` for Chinese, `over` for JA/KO);
    /// `Some(true)` = explicit `under`, `Some(false)` = explicit `over`.
    pub under: Option<bool>,
    /// `text-emphasis-position: left` (vertical text).
    pub left: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParaAlign {
    #[default]
    Start,
    Center,
    /// 地付き / 字上げ, `text-align: end`.
    End,
}

/// Internal EPUB `<a href>` link over a byte range of a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParaLink {
    pub bytes: std::ops::Range<usize>,
    pub spine: usize,
    pub fragment: Option<String>,
    pub footnote: bool,
}

/// Inline EPUB CSS styling over a byte range of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineCssSpan {
    pub bytes: std::ops::Range<usize>,
    pub color: Option<hanstat_reading_core::style::Color32>,
    pub background: Option<hanstat_reading_core::style::Color32>,
    pub underline: bool,
    pub underline_wavy: bool,
    pub overline: bool,
    pub strike: bool,
    pub italic: bool,
    pub bold: bool,
    pub small_caps: bool,
    pub text_transform: u8,
    pub opacity: f32,
    /// 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
    /// Font size multiplier relative to the reader's text size (1.0 = normal).
    pub scale: f32,
    /// CSS `letter-spacing` in em of this run's font size.
    pub letter_spacing: f32,
    /// CSS `font-family`: 0 = default, 1 = serif, 2 = sans, 3 = kai, 4 = mono, 5 = cursive.
    pub family: u8,
}

/// How the book sets one paragraph. Lengths are in em of the reader's text size.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaLayout {
    pub ruby: Vec<RubySpan>,
    pub emphasis: Vec<EmphasisSpan>,
    /// Inline EPUB CSS visual spans (colour, background, underline, strike, opacity, scale, family).
    pub css_spans: Vec<InlineCssSpan>,
    /// Internal EPUB `<a href>` links within this paragraph.
    pub links: Vec<ParaLink>,
    /// `text-combine-upright` runs (縦中横): set side by side in one cell of
    /// vertical text.
    pub tcy: Vec<std::ops::Range<usize>>,
    /// Small pictures in the text.
    pub pictures: Vec<LinePicture>,
    /// `margin-inline-start` of the paragraph and the blocks around it (字下げ).
    pub start_em: f32,
    /// `margin-inline-end` (字上げ).
    pub end_em: f32,
    /// Percentage side margins/padding as a fraction of page width.
    pub start_pct: f32,
    pub end_pct: f32,
    /// First-line indent, from the start margin: negative hangs (折り返して).
    pub indent_em: f32,
    /// Percentage first-line indent as a fraction of containing width.
    pub indent_pct: f32,
    /// The book gave the indent (CSS `text-indent` or leading U+3000).
    pub own_indent: bool,
    pub align: ParaAlign,
    /// Whether this paragraph is eligible for full justification.
    pub justify: bool,
    /// CSS `word-break` (`keep-all` / `break-all`), KLREQ §7.1.1.
    pub word_break: Option<hanstat_reading_core::style::WordBreak>,
    /// CSS `hyphens` (`none` / `manual` / `auto`), CSS Text 4 §6.3.1.
    pub hyphens: Option<hanstat_reading_core::style::Hyphens>,
    /// Block-level EPUB CSS visual properties.
    pub block_color: Option<hanstat_reading_core::style::Color32>,
    pub block_bg: Option<hanstat_reading_core::style::Color32>,
    pub block_border_color: Option<hanstat_reading_core::style::Color32>,
    pub block_border_width_em: f32,
    pub block_radius_em: f32,
    pub block_opacity: Option<f32>,
    /// Shared `ChapterDetails` CSS properties.
    pub line_height: f32,
    pub space_before: f32,
    pub space_before_pct: f32,
    pub reader_gap: bool,
    pub border_top: f32,
    pub border_right: f32,
    pub border_bottom: f32,
    pub border_left: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub list_item: bool,
    pub list_depth: u8,
    pub quote: bool,
    pub box_id: u32,
    pub keep_group: u32,
    pub drop_cap_chars: u8,
    pub drop_cap_lines: u8,
    pub lang: Option<String>,
    /// It is in a table's cell.
    pub in_cell: bool,
}

impl Default for ParaLayout {
    fn default() -> Self {
        Self {
            ruby: Vec::new(),
            emphasis: Vec::new(),
            css_spans: Vec::new(),
            links: Vec::new(),
            tcy: Vec::new(),
            pictures: Vec::new(),
            start_em: 0.0,
            end_em: 0.0,
            start_pct: 0.0,
            end_pct: 0.0,
            indent_em: 0.0,
            indent_pct: 0.0,
            own_indent: false,
            align: ParaAlign::Start,
            justify: true,
            word_break: None,
            hyphens: None,
            block_color: None,
            block_bg: None,
            block_border_color: None,
            block_border_width_em: 0.0,
            block_radius_em: 0.0,
            block_opacity: None,
            line_height: 0.0,
            space_before: 0.0,
            space_before_pct: 0.0,
            in_cell: false,
            reader_gap: true,
            border_top: 0.0,
            border_right: 0.0,
            border_bottom: 0.0,
            border_left: 0.0,
            pad_top: 0.0,
            pad_bottom: 0.0,
            list_item: false,
            list_depth: 0,
            quote: false,
            box_id: 0,
            keep_group: 0,
            drop_cap_chars: 0,
            drop_cap_lines: 0,
            lang: None,
        }
    }
}

impl ParaLayout {
    fn is_default(&self) -> bool {
        *self == ParaLayout::default()
    }
}

/// Flattens a chapter tree into the reader's blocks and paragraphs.
struct Flatten<'a> {
    styles: &'a [hanstat_reading_core::style::Style],
    links: &'a [hanstat_reading_core::tree::LinkTarget],
    spine_paths: &'a [String],
    blocks: Vec<ChapterBlock>,
    paras: Vec<String>,
    /// Where each paragraph's text starts in the chapter.
    para_src: Vec<u32>,
    layout: Vec<ParaLayout>,
    page_breaks: Vec<usize>,
    anchors: HashMap<String, usize>,
    pending_anchors: Vec<String>,
    /// The next block starts a new page.
    break_next: bool,
    table_cells: Vec<TableCells>,
    /// What is flattened now is in a table's cell.
    in_cell: bool,
    /// True if a leading `<h1>`–`<h6>` before any paragraph contained an image (e.g. chapter graphic).
    leading_heading_img: bool,
}

/// Inline start and end insets (margin + padding) of a block, in em.
fn inline_margins(st: &hanstat_reading_core::style::Style) -> (f32, f32) {
    use hanstat_reading_core::style::Len;
    let em = |l: Len| match l {
        Len::Base(x) if x.is_finite() => x.clamp(-20.0, 40.0),
        _ => 0.0,
    };
    (
        (em(st.margin[3]) + em(st.padding[3]).max(0.0)).clamp(-20.0, 40.0),
        (em(st.margin[1]) + em(st.padding[1]).max(0.0)).clamp(-20.0, 40.0),
    )
}

impl Flatten<'_> {
    fn style(&self, id: tree::StyleId) -> Option<&hanstat_reading_core::style::Style> {
        self.styles.get(id as usize)
    }

    fn mark_break(&mut self) {
        if self.break_next && !self.in_cell {
            self.break_next = false;
            let at = self.blocks.len();
            if at > 0 && self.page_breaks.last() != Some(&at) {
                self.page_breaks.push(at);
            }
        }
    }

    /// `margins`: the inline start/end margins of the enclosing blocks, in em.
    fn block(
        &mut self,
        block: &Block,
        parent_uncounted: bool,
        parent_spoiler: bool,
        root: bool,
        margins: (f32, f32),
    ) {
        if block.is_footnote {
            return;
        }
        if let Some(id) = block.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            self.pending_anchors.push(id.to_owned());
        }
        let uncounted = parent_uncounted || block.uncounted;
        let spoiler = parent_spoiler || block.spoiler.is_some();
        let mut st = self.style(block.style).cloned();
        if let Some(s) = st.as_mut().filter(|_| root && self.in_cell) {
            // The table draws its cells' fills and lines.
            s.background = None;
            s.border = Default::default();
        }
        if !root && st.as_ref().is_some_and(|s| s.break_before) {
            self.break_next = true;
        }

        match &block.kind {
            BlockKind::Rule => {
                self.mark_break();
                match st.as_ref().and_then(|s| s.background_image.as_deref()) {
                    Some(ornament) => self.blocks.push(ChapterBlock::image(ornament, false)),
                    None => self.blocks.push(ChapterBlock::Rule),
                }
                return;
            }
            BlockKind::Image(img) => {
                self.mark_break();
                self.blocks
                    .push(ChapterBlock::image(&img.path, img.fit_page));
                return;
            }
            BlockKind::Table(table) if self.in_cell => {
                for cell in table.rows.iter().flat_map(|r| &r.cells) {
                    self.block(&cell.block, uncounted, spoiler, false, (0.0, 0.0));
                }
                return;
            }
            BlockKind::Table(table) => {
                self.mark_break();
                let around = std::mem::take(&mut self.blocks);
                self.in_cell = true;
                let mut rows = TableCells::new();
                for row in table.rows.iter().filter(|r| !r.cells.is_empty()) {
                    let mut cells = Vec::new();
                    for cell in &row.cells {
                        self.block(&cell.block, uncounted, spoiler, true, (0.0, 0.0));
                        cells.push(std::mem::take(&mut self.blocks));
                    }
                    rows.push(cells);
                }
                self.in_cell = false;
                self.break_next = false;
                self.blocks = around;
                if !rows.is_empty() {
                    self.blocks
                        .push(ChapterBlock::Table(self.table_cells.len()));
                    self.table_cells.push(rows);
                }
                return;
            }
            BlockKind::Flow => {
                if block.children.is_empty()
                    && let Some(s) = &st
                {
                    if let Some(bg_img) = &s.background_image {
                        self.mark_break();
                        self.blocks.push(ChapterBlock::image(bg_img, false));
                        return;
                    } else if s.border[0].visible() || s.border[2].visible() {
                        self.mark_break();
                        self.blocks.push(ChapterBlock::Rule);
                        return;
                    }
                }
            }
        }

        let margins = match (&st, root) {
            (Some(s), false) => {
                let (a, b) = inline_margins(s);
                (margins.0 + a, margins.1 + b)
            }
            _ => margins,
        };
        let mut pending = Pending::default();
        let before_blocks = self.blocks.len();
        for child in &block.children {
            match child {
                Child::Block(sub) => {
                    self.flush(
                        &mut pending,
                        block,
                        st.as_ref(),
                        margins,
                        uncounted,
                        spoiler,
                    );
                    self.block(sub, uncounted, spoiler, false, margins);
                }
                Child::Inline(inlines) => self.inlines(inlines, &mut pending),
            }
        }
        self.flush(
            &mut pending,
            block,
            st.as_ref(),
            margins,
            uncounted,
            spoiler,
        );
        if block.heading
            && self.paras.is_empty()
            && self.blocks[before_blocks..]
                .iter()
                .any(|b| matches!(b, ChapterBlock::Image { .. }))
        {
            self.leading_heading_img = true;
        }
        if !root && st.as_ref().is_some_and(|s| s.break_after) {
            self.break_next = true;
        }
    }

    fn flush(
        &mut self,
        pending: &mut Pending,
        block: &Block,
        st: Option<&hanstat_reading_core::style::Style>,
        margins: (f32, f32),
        uncounted: bool,
        spoiler: bool,
    ) {
        let raw = std::mem::take(&mut pending.text);
        let src = pending.src.take().unwrap_or(0);
        let ruby = std::mem::take(&mut pending.ruby);
        let emphasis = std::mem::take(&mut pending.emphasis);
        let css_spans = std::mem::take(&mut pending.css_spans);
        let links = std::mem::take(&mut pending.links);
        let tcy = std::mem::take(&mut pending.tcy);
        let para_anchors = std::mem::take(&mut pending.anchors);
        let images = std::mem::take(&mut pending.images);
        pending.open_ruby = None;
        // Leading U+3000 is the book's own indent: counted before trimming.
        let after_ascii = raw.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let ideo = after_ascii.chars().take_while(|&c| c == '\u{3000}').count();
        let lead = raw.len() - raw.trim_start().len();
        let cleaned = raw.trim().to_owned();
        if !cleaned.is_empty() || !images.is_empty() {
            self.mark_break();
        }
        if cleaned.is_empty() {
            self.pending_anchors.extend(para_anchors);
            self.blocks
                .extend(images.into_iter().map(|(_, image)| image));
            return;
        }
        // A picture too large for the line goes above the text if that begins with it,
        // and else below.
        let of = (!block.heading || self.in_cell).then_some(self.paras.len());
        let mut below = Vec::new();
        for (byte, mut image) in images {
            let at = byte.clamp(lead, lead + cleaned.len()) - lead;
            if let ChapterBlock::Image { within, .. } = &mut image {
                *within = Some((of, at));
            }
            if at == 0 {
                self.blocks.push(image);
            } else {
                below.push(image);
            }
        }
        if block.heading && !self.in_cell {
            self.pending_anchors.extend(para_anchors);
            let align = match st.map(|s| s.align) {
                Some(hanstat_reading_core::style::Align::Center) => ParaAlign::Center,
                Some(hanstat_reading_core::style::Align::End) => ParaAlign::End,
                _ => ParaAlign::Start,
            };
            self.blocks.push(ChapterBlock::Heading {
                text: cleaned,
                uncounted: uncounted || spoiler,
                start_em: margins.0.max(0.0),
                align,
                pictures: Vec::new(),
            });
            self.blocks.append(&mut below);
            return;
        }
        let para_idx = self.paras.len();
        for a in self.pending_anchors.drain(..).chain(para_anchors) {
            self.anchors.entry(a).or_insert(para_idx);
        }
        let len = cleaned.len();
        let shift = |r: &std::ops::Range<usize>| -> Option<std::ops::Range<usize>> {
            let start = r.start.max(lead) - lead;
            let end = r.end.saturating_sub(lead).min(len);
            (start < end).then_some(start..end)
        };
        let mut layout = ParaLayout {
            ruby: ruby
                .into_iter()
                .filter(|r| r.bytes.start >= lead)
                .filter_map(|r| {
                    Some(RubySpan {
                        bytes: shift(&r.bytes)?,
                        text: r.text,
                        generated: false,
                    })
                })
                .collect(),
            emphasis: emphasis
                .into_iter()
                .filter_map(|e| {
                    Some(EmphasisSpan {
                        bytes: shift(&e.bytes)?,
                        ..e
                    })
                })
                .collect(),
            css_spans: css_spans
                .into_iter()
                .filter_map(|s| {
                    Some(InlineCssSpan {
                        bytes: shift(&s.bytes)?,
                        ..s
                    })
                })
                .collect(),
            links: links
                .into_iter()
                .filter_map(|lk| {
                    Some(ParaLink {
                        bytes: shift(&lk.bytes)?,
                        ..lk
                    })
                })
                .collect(),
            tcy: tcy.iter().filter_map(shift).collect(),
            start_em: margins.0,
            end_em: margins.1,
            in_cell: self.in_cell,
            // Narrow lines, set as the cell is aligned.
            own_indent: self.in_cell,
            justify: !self.in_cell,
            ..Default::default()
        };
        if let Some(s) = st {
            use hanstat_reading_core::style::{Align, Len};
            layout.align = match s.align {
                Align::Center => ParaAlign::Center,
                Align::End => ParaAlign::End,
                Align::Start | Align::Justify => ParaAlign::Start,
            };
            if let Some(Len::Base(x)) = s.indent
                && x.is_finite()
            {
                layout.indent_em = x.clamp(-20.0, 20.0);
                layout.own_indent = true;
            }
            layout.word_break = s.word_break;
            layout.hyphens = s.hyphens;
            layout.block_color = s.color;
            layout.block_bg = s.background.filter(|c| c.a() > 0);
            if let Some(b) = s.border.iter().find(|b| b.visible()) {
                layout.block_border_color = b.color;
                layout.block_border_width_em = b.width.clamp(0.0, 0.5);
            }
            if s.radius > 0.0 && s.radius.is_finite() {
                layout.block_radius_em = s.radius.clamp(0.0, 1.5);
            }
            if s.opacity < 0.999 && s.opacity.is_finite() {
                layout.block_opacity = Some(s.opacity.clamp(0.05, 1.0));
            }
        }
        if ideo > 0 {
            // The spaces were the indent; a CSS indent on top of them would
            // indent twice.
            layout.indent_em = if layout.own_indent && layout.indent_em < 0.0 {
                layout.indent_em + ideo as f32
            } else {
                ideo as f32
            };
            layout.own_indent = true;
        }
        if !layout.is_default() {
            self.layout.resize(para_idx, ParaLayout::default());
            self.layout.push(layout);
        }
        self.paras.push(cleaned);
        self.para_src.push(src);
        self.blocks.push(ChapterBlock::Paragraph {
            para_idx,
            uncounted,
            spoiler,
        });
        self.blocks.append(&mut below);
    }

    fn inlines(&mut self, inlines: &[Inline], p: &mut Pending) {
        for inl in inlines {
            match inl {
                Inline::Text {
                    text,
                    src,
                    style,
                    link,
                } => {
                    if !text.is_empty() {
                        p.src.get_or_insert(*src);
                    }
                    let start = p.text.len();
                    p.text.push_str(text);
                    if let Some(link_id) = *link
                        && !text.is_empty()
                        && let Some(hanstat_reading_core::tree::LinkTarget::Chapter {
                            path,
                            fragment,
                            footnote,
                        }) = self.links.get(link_id as usize)
                        && let Some(target_spine) = self.spine_paths.iter().position(|s| s == path)
                    {
                        let end = p.text.len();
                        match p.links.last_mut() {
                            Some(last)
                                if last.bytes.end == start
                                    && last.spine == target_spine
                                    && last.fragment == *fragment
                                    && last.footnote == *footnote =>
                            {
                                last.bytes.end = end;
                            }
                            _ => p.links.push(ParaLink {
                                bytes: start..end,
                                spine: target_spine,
                                fragment: fragment.clone(),
                                footnote: *footnote,
                            }),
                        }
                    }
                    if self.style(*style).is_some_and(|st| st.combine) && !text.trim().is_empty() {
                        match p.tcy.last_mut() {
                            Some(last) if last.end == start => last.end = p.text.len(),
                            _ => p.tcy.push(start..p.text.len()),
                        }
                    }
                    if let Some(st) = self.style(*style)
                        && st.emphasis != hanstat_reading_core::style::Emphasis::None
                        && !text.is_empty()
                    {
                        let end = p.text.len();
                        match p.emphasis.last_mut() {
                            Some(last)
                                if last.bytes.end == start
                                    && last.mark == st.emphasis
                                    && last.color == st.emphasis_color
                                    && last.under == st.emphasis_under
                                    && last.left == st.emphasis_left =>
                            {
                                last.bytes.end = end;
                            }
                            _ => p.emphasis.push(EmphasisSpan {
                                bytes: start..end,
                                mark: st.emphasis.clone(),
                                color: st.emphasis_color,
                                under: st.emphasis_under,
                                left: st.emphasis_left,
                            }),
                        }
                    }
                    if let Some(st) = self.style(*style)
                        && !text.is_empty()
                    {
                        let bg = st.background.filter(|c| c.a() > 0);
                        let op = if st.opacity.is_finite() {
                            st.opacity.clamp(0.05, 1.0)
                        } else {
                            1.0
                        };
                        let valign = match st.valign {
                            hanstat_reading_core::style::VAlign::Baseline => 0,
                            hanstat_reading_core::style::VAlign::Super => 1,
                            hanstat_reading_core::style::VAlign::Sub => 2,
                        };
                        let bold = st.weight >= 600;
                        let scale = if st.font.is_finite() && st.font > 0.0 {
                            st.font.clamp(0.4, 4.0)
                        } else {
                            1.0
                        };
                        let letter_spacing = if st.font > 0.0 && st.letter_spacing.is_finite() {
                            (st.letter_spacing / st.font).clamp(-0.2, 2.0)
                        } else {
                            0.0
                        };
                        let family = match st.family {
                            hanstat_reading_core::style::Family::Default => 0,
                            hanstat_reading_core::style::Family::Serif => 1,
                            hanstat_reading_core::style::Family::Sans => 2,
                            hanstat_reading_core::style::Family::Kai => 3,
                            hanstat_reading_core::style::Family::Mono => 4,
                            hanstat_reading_core::style::Family::Cursive => 5,
                        };
                        let text_transform = match st.text_transform {
                            hanstat_reading_core::style::TextTransform::None => 0,
                            hanstat_reading_core::style::TextTransform::Uppercase => 1,
                            hanstat_reading_core::style::TextTransform::Lowercase => 2,
                            hanstat_reading_core::style::TextTransform::Capitalize => 3,
                            hanstat_reading_core::style::TextTransform::FullWidth => 4,
                        };
                        let italic =
                            st.italic || st.family == hanstat_reading_core::style::Family::Cursive;
                        if st.color.is_some()
                            || bg.is_some()
                            || st.underline
                            || st.overline
                            || st.strike
                            || italic
                            || bold
                            || st.small_caps
                            || text_transform != 0
                            || valign != 0
                            || op < 0.999
                            || (scale - 1.0).abs() > 0.02
                            || letter_spacing.abs() > 0.005
                            || family != 0
                        {
                            let end = p.text.len();
                            match p.css_spans.last_mut() {
                                Some(last)
                                    if last.bytes.end == start
                                        && last.color == st.color
                                        && last.background == bg
                                        && last.underline == st.underline
                                        && last.underline_wavy == st.underline_wavy
                                        && last.overline == st.overline
                                        && !st.underline
                                        && last.strike == st.strike
                                        && last.italic == italic
                                        && last.bold == bold
                                        && last.small_caps == st.small_caps
                                        && last.text_transform == text_transform
                                        && last.valign == valign
                                        && (last.opacity - op).abs() < 0.005
                                        && (last.scale - scale).abs() < 0.005
                                        && (last.letter_spacing - letter_spacing).abs() < 0.005
                                        && last.family == family =>
                                {
                                    last.bytes.end = end;
                                }
                                _ => p.css_spans.push(InlineCssSpan {
                                    bytes: start..end,
                                    color: st.color,
                                    background: bg,
                                    underline: st.underline,
                                    underline_wavy: st.underline_wavy,
                                    overline: st.overline,
                                    strike: st.strike,
                                    italic,
                                    bold,
                                    small_caps: st.small_caps,
                                    text_transform,
                                    opacity: op,
                                    valign,
                                    scale,
                                    letter_spacing,
                                    family,
                                }),
                            }
                        }
                    }
                }
                Inline::Break => {
                    if !p.text.ends_with('\n') && !p.text.is_empty() {
                        p.text.push('\n');
                    }
                }
                Inline::Image { img, .. } => {
                    let image = ChapterBlock::image(&img.path, img.fit_page);
                    p.images.push((p.text.len(), image));
                }
                Inline::Box { style, items, .. } => {
                    let start = p.text.len();
                    self.inlines(items, p);
                    let end = p.text.len();
                    if end > start
                        && let Some(st) = self.style(*style)
                    {
                        let bg = st.background.filter(|c| c.a() > 0);
                        let op = if st.opacity.is_finite() {
                            st.opacity.clamp(0.05, 1.0)
                        } else {
                            1.0
                        };
                        let valign = match st.valign {
                            hanstat_reading_core::style::VAlign::Baseline => 0,
                            hanstat_reading_core::style::VAlign::Super => 1,
                            hanstat_reading_core::style::VAlign::Sub => 2,
                        };
                        let bold = st.weight >= 600;
                        let scale = if st.font.is_finite() && st.font > 0.0 {
                            st.font.clamp(0.4, 4.0)
                        } else {
                            1.0
                        };
                        let letter_spacing = if st.font > 0.0 && st.letter_spacing.is_finite() {
                            (st.letter_spacing / st.font).clamp(-0.2, 2.0)
                        } else {
                            0.0
                        };
                        let family = match st.family {
                            hanstat_reading_core::style::Family::Default => 0,
                            hanstat_reading_core::style::Family::Serif => 1,
                            hanstat_reading_core::style::Family::Sans => 2,
                            hanstat_reading_core::style::Family::Kai => 3,
                            hanstat_reading_core::style::Family::Mono => 4,
                            hanstat_reading_core::style::Family::Cursive => 5,
                        };
                        let text_transform = match st.text_transform {
                            hanstat_reading_core::style::TextTransform::None => 0,
                            hanstat_reading_core::style::TextTransform::Uppercase => 1,
                            hanstat_reading_core::style::TextTransform::Lowercase => 2,
                            hanstat_reading_core::style::TextTransform::Capitalize => 3,
                            hanstat_reading_core::style::TextTransform::FullWidth => 4,
                        };
                        let italic =
                            st.italic || st.family == hanstat_reading_core::style::Family::Cursive;
                        if bg.is_some()
                            || st.underline
                            || st.overline
                            || st.strike
                            || italic
                            || bold
                            || st.small_caps
                            || text_transform != 0
                            || valign != 0
                            || op < 0.999
                            || (scale - 1.0).abs() > 0.02
                            || letter_spacing.abs() > 0.005
                            || family != 0
                        {
                            p.css_spans.push(InlineCssSpan {
                                bytes: start..end,
                                color: st.color,
                                background: bg,
                                underline: st.underline,
                                underline_wavy: st.underline_wavy,
                                overline: st.overline,
                                strike: st.strike,
                                italic,
                                bold,
                                small_caps: st.small_caps,
                                text_transform,
                                opacity: op,
                                valign,
                                scale,
                                letter_spacing,
                                family,
                            });
                        }
                    }
                }
                Inline::RubyStart { annotation, .. } => {
                    p.open_ruby = Some((p.text.len(), annotation.trim().to_owned()));
                }
                Inline::RubyEnd => {
                    if let Some((start, text)) = p.open_ruby.take()
                        && p.text.len() > start
                        && !text.is_empty()
                    {
                        p.ruby.push(RubySpan {
                            bytes: start..p.text.len(),
                            text,
                            generated: false,
                        });
                    }
                }
                Inline::Anchor(id) => {
                    let clean = id.trim();
                    if !clean.is_empty() {
                        p.anchors.push(clean.to_owned());
                    }
                }
            }
        }
    }
}

/// Convert a UTF-16 code unit offset within `s` into a valid UTF-8 byte index.
fn utf16_to_utf8_byte(s: &str, utf16_offset: usize) -> usize {
    let mut u16_pos = 0usize;
    for (bi, ch) in s.char_indices() {
        if u16_pos >= utf16_offset {
            return bi;
        }
        u16_pos += ch.len_utf16();
    }
    s.len()
}

/// Text gathered for the paragraph being built.
#[derive(Default)]
struct Pending {
    text: String,
    /// The first text's place in the chapter.
    src: Option<u32>,
    ruby: Vec<RubySpan>,
    emphasis: Vec<EmphasisSpan>,
    css_spans: Vec<InlineCssSpan>,
    links: Vec<ParaLink>,
    anchors: Vec<String>,
    tcy: Vec<std::ops::Range<usize>>,
    open_ruby: Option<(usize, String)>,
    /// Pictures and the byte of `text` they stand before.
    images: Vec<(usize, ChapterBlock)>,
}

fn decode_chapter_image(bytes: &[u8]) -> Option<(Arc<RenderImage>, f32, f32)> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let resized = if dyn_img.width() > 960 || dyn_img.height() > 960 {
        dyn_img.thumbnail(960, 960)
    } else {
        dyn_img
    };
    let w = resized.width() as f32;
    let h = resized.height() as f32;
    let mut rgba = resized.to_rgba8();
    for px_bytes in rgba.as_chunks_mut::<4>().0 {
        px_bytes.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    Some((Arc::new(RenderImage::new(vec![frame])), w, h))
}

/// Decode a batch of cached disk covers in parallel using Rayon (off the UI thread).
pub fn decode_covers_parallel(ids: &[String]) -> Vec<(String, CoverAsset)> {
    use rayon::prelude::*;
    ids.par_iter()
        .filter_map(|id| load_cover_from_disk(id).map(|asset| (id.clone(), asset)))
        .collect()
}

fn cover_thumb_cache_path(id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    hanstat::models::cache_dir()
        .join("cover-thumbs")
        .join(format!("{safe}.yth1"))
}

fn try_load_cover_thumb(path: &Path, src_len: u64, src_mtime: u64) -> Option<CoverAsset> {
    const HEADER: usize = 4 + 8 + 8 + 12 + 8; // magic + len + mtime + rgb(3*f32) + w/h(2*u32)
    let raw = std::fs::read(path).ok()?;
    if raw.len() <= HEADER || &raw[0..4] != b"YTH1" {
        return None;
    }
    let len = u64::from_le_bytes(raw[4..12].try_into().ok()?);
    let mtime = u64::from_le_bytes(raw[12..20].try_into().ok()?);
    if len != src_len || mtime != src_mtime {
        return None;
    }
    let r = f32::from_le_bytes(raw[20..24].try_into().ok()?);
    let g = f32::from_le_bytes(raw[24..28].try_into().ok()?);
    let b = f32::from_le_bytes(raw[28..32].try_into().ok()?);
    let w = u32::from_le_bytes(raw[32..36].try_into().ok()?);
    let h = u32::from_le_bytes(raw[36..40].try_into().ok()?);
    if w == 0 || h == 0 || w > 640 || h > 840 {
        return None;
    }
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let bgra = zstd::bulk::decompress(&raw[HEADER..], expected).ok()?;
    if bgra.len() != expected {
        return None;
    }
    let img_buf = image::RgbaImage::from_raw(w, h, bgra)?;
    let image = Arc::new(RenderImage::new(vec![Frame::new(img_buf)]));
    let aura: Hsla = Rgba { r, g, b, a: 1.0 }.into();
    Some(CoverAsset { image, aura })
}

fn save_cover_thumb(
    path: &Path,
    src_len: u64,
    src_mtime: u64,
    aura: Hsla,
    w: u32,
    h: u32,
    bgra: &[u8],
) {
    let Ok(compressed) = zstd::bulk::compress(bgra, 1) else {
        return;
    };
    let rgb = aura.to_rgb();
    let mut buf = Vec::with_capacity(40 + compressed.len());
    buf.extend_from_slice(b"YTH1");
    buf.extend_from_slice(&src_len.to_le_bytes());
    buf.extend_from_slice(&src_mtime.to_le_bytes());
    buf.extend_from_slice(&rgb.r.to_le_bytes());
    buf.extend_from_slice(&rgb.g.to_le_bytes());
    buf.extend_from_slice(&rgb.b.to_le_bytes());
    buf.extend_from_slice(&w.to_le_bytes());
    buf.extend_from_slice(&h.to_le_bytes());
    buf.extend_from_slice(&compressed);
    let _ = hanstat::saver::write(path, buf);
}

pub fn load_cover_from_disk(id: &str) -> Option<CoverAsset> {
    let large = hanstat::history::large_cover_path(id);
    let small = hanstat::history::cover_path(id);
    let src_path = if large.is_file() {
        large
    } else if small.is_file() {
        small
    } else {
        return None;
    };
    let meta = std::fs::metadata(&src_path).ok()?;
    let src_len = meta.len();
    let src_mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let thumb_path = cover_thumb_cache_path(id);
    if let Some(hit) = try_load_cover_thumb(&thumb_path, src_len, src_mtime) {
        return Some(hit);
    }
    let bytes = std::fs::read(&src_path).ok()?;
    let (asset, w, h, bgra) = decode_cover_bytes_with_raw(&bytes)?;
    save_cover_thumb(&thumb_path, src_len, src_mtime, asset.aura, w, h, &bgra);
    Some(asset)
}

fn decode_cover_bytes(bytes: &[u8]) -> Option<CoverAsset> {
    decode_cover_bytes_with_raw(bytes).map(|(a, _, _, _)| a)
}

fn decode_cover_bytes_with_raw(bytes: &[u8]) -> Option<(CoverAsset, u32, u32, Vec<u8>)> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    // Resize large covers cleanly to max 420px tall for crisp Retina & low VRAM
    let resized = if dyn_img.height() > 420 || dyn_img.width() > 320 {
        dyn_img.thumbnail(320, 420)
    } else {
        dyn_img
    };
    let w = resized.width();
    let h = resized.height();
    let mut rgba = resized.to_rgba8();
    let aura = extract_dominant_aura(&rgba);

    // GPUI RenderImage expects BGRA pixel order on Windows/macOS/Linux
    for px_bytes in rgba.as_chunks_mut::<4>().0 {
        px_bytes.swap(0, 2);
    }
    let raw_bgra = rgba.as_raw().clone();
    let frame = Frame::new(rgba);
    let image = Arc::new(RenderImage::new(vec![frame]));
    Some((CoverAsset { image, aura }, w, h, raw_bgra))
}

/// Sample the cover's average vibrant colour for the Home Hero ambient glow.
fn extract_dominant_aura(rgba: &image::RgbaImage) -> Hsla {
    let mut r_sum = 0.0_f64;
    let mut g_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;
    let mut w_sum = 0.0_f64;
    for (i, p) in rgba.pixels().enumerate() {
        if i % 13 != 0 || p[3] < 200 {
            continue;
        }
        let r = p[0] as f64 / 255.0;
        let g = p[1] as f64 / 255.0;
        let b = p[2] as f64 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.01 { (max - min) / max } else { 0.0 };
        let weight = 0.25 + sat * 2.5;
        r_sum += r * weight;
        g_sum += g * weight;
        b_sum += b * weight;
        w_sum += weight;
    }
    if w_sum <= 0.0 {
        return hex(0xcba6f7);
    }
    Rgba {
        r: (r_sum / w_sum) as f32,
        g: (g_sum / w_sum) as f32,
        b: (b_sum / w_sum) as f32,
        a: 1.0,
    }
    .into()
}

pub fn build_heatmap_range(
    summary: &Summary,
    day_books: &std::collections::BTreeMap<i32, Vec<(String, f64, u64)>>,
    start_day: i32,
    end_day: i32,
) -> Vec<HeatmapDay> {
    let mut out = Vec::with_capacity((end_day - start_day).max(0) as usize);
    for day_num in start_day..end_day {
        let day = summary.days.get(&day_num).copied().unwrap_or_default();
        let counted = summary.goal_day(&day);
        let secs = counted.read_secs;
        let chars = counted.read_chars;
        let level = if secs < 60.0 && chars == 0 {
            0
        } else if secs < 15.0 * 60.0 {
            1
        } else if secs < 35.0 * 60.0 {
            2
        } else if secs < 75.0 * 60.0 {
            3
        } else {
            4
        };
        let books = day_books.get(&day_num).cloned().unwrap_or_default();
        out.push(HeatmapDay {
            level,
            is_today: day_num == summary.today,
            day_num,
            date_label: rs::long_date(day_num),
            secs,
            chars,
            goal_met: summary.goal_days.contains(&day_num),
            books,
        });
    }
    out
}

fn estimate_known_total(k: &known::Settings) -> usize {
    let mut n = k.marked.len();
    for &b in &k.levels {
        n += known::hsk_count(b);
    }
    for &b in &k.hsk2021 {
        n += known::hsk2021_count(b);
    }
    for &b in &k.hsk2 {
        n += known::hsk2_count(b);
    }
    for &b in &k.tocfl {
        n += known::tocfl_count(b);
    }
    for list in &k.lists {
        n += list.words.len();
    }
    for rb in &k.read {
        if !rb.no_words && rb.lang().is_zh() {
            n += rb.words.len();
        }
    }
    n += k.across.len();
    n
}

/// Snapshot of one `ReadBook` needed to recompute its selected words and
/// cross-book (`across_books`) words off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadBookSnapshot {
    pub id: String,
    pub lang: Lang,
    pub rule: (u8, u32),
    pub no_words: bool,
    pub words: Vec<String>,
}

/// Computed per-book word re-selections and per-language across-books words
/// ready to be merged onto the live `known::Settings`.
#[derive(Clone, Debug)]
pub struct ReadRuleUpdate {
    pub percent: u8,
    pub min_count: u32,
    pub reselect_books: bool,
    pub reselected: HashMap<String, Vec<String>>,
    pub across_by_lang: Vec<(Lang, hanstat_sync::lan::AcrossSync)>,
}

/// Load the word-count profile of a book marked read, freezing a copy under
/// `read/<id>.json.gz` from `profiles/<id>.json.gz` when missing or outdated so
/// removing the book from the Library later does not drop its counts from
/// across-books learning or the Reading Path.
pub(crate) fn load_or_freeze_read_profile(
    hist_path: &Path,
    id: &str,
) -> Option<hanstat::profile::Profile> {
    let copy = hanstat::profile::read_copy_path_in(hist_path, id);
    if let Some(p) = hanstat::profile::Profile::load(&copy) {
        return Some(p);
    }
    let live = hanstat::profile::path_in(hist_path, id);
    let p = hanstat::profile::Profile::load(&live)?;
    if let Ok(bytes) = hanstat::saver::read(&live) {
        if let Some(parent) = copy.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = hanstat::saver::write(&copy, bytes);
    }
    Some(p)
}

/// Recompute per-book read selections (when `reselect_books` is true) and
/// cross-book learned words ([`known::across_books`]) across all languages.
pub fn compute_read_rule_update(
    hist_path: &Path,
    books: &[ReadBookSnapshot],
    percent: u8,
    min_count: u32,
    fold_zh: bool,
    reselect_books: bool,
) -> ReadRuleUpdate {
    compute_read_rule_update_for_langs(
        hist_path,
        books,
        &Lang::ALL,
        percent,
        min_count,
        fold_zh,
        reselect_books,
    )
}

fn compute_read_rule_update_for_langs(
    hist_path: &Path,
    books: &[ReadBookSnapshot],
    langs: &[Lang],
    percent: u8,
    min_count: u32,
    fold_zh: bool,
    reselect_books: bool,
) -> ReadRuleUpdate {
    let percent = percent.clamp(1, 100);
    let min_count = min_count.max(1);
    let mut loaded = Vec::new();
    let mut reselected: HashMap<String, Vec<String>> = HashMap::new();
    for b in books {
        if b.no_words {
            continue;
        }
        let prof = load_or_freeze_read_profile(hist_path, &b.id);
        // A synced selection already made with this rule is authoritative.
        // Re-running a different local analyzer must not create a newer mark.
        let taken = if let Some(prof) = &prof
            && reselect_books
            && b.rule != (percent, min_count)
        {
            let words: Vec<String> = known::read_selection(&prof.words, percent, min_count)
                .into_iter()
                .map(|(w, _)| w.clone())
                .collect();
            reselected.insert(b.id.clone(), words.clone());
            words
        } else {
            b.words.clone()
        };
        loaded.push((b.lang, prof, taken));
    }
    let mut across_by_lang = Vec::with_capacity(langs.len());
    for &lang in langs {
        // Even a missing profile has a synced selection to exclude from across.
        let mut profiles = 0;
        let input: Vec<known::ReadCounts<'_>> = loaded
            .iter()
            .filter(|(l, _, _)| *l == lang)
            .map(|(_, prof, taken)| {
                profiles += usize::from(prof.is_some());
                (
                    prof.as_ref()
                        .map(|p| p.words.as_slice())
                        .unwrap_or_default(),
                    taken.as_slice(),
                )
            })
            .collect();
        let across = if profiles >= 2 {
            known::across_books(&input, min_count, lang.is_zh() && fold_zh)
        } else {
            Vec::new()
        };
        across_by_lang.push((
            lang,
            hanstat_sync::lan::AcrossSync {
                words: across,
                meta: hanstat_sync::lan::AcrossMeta {
                    profiles,
                    min_count,
                    fold: lang.is_zh() && fold_zh,
                },
            },
        ));
    }
    ReadRuleUpdate {
        percent,
        min_count,
        reselect_books,
        reselected,
        across_by_lang,
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Format an integer with thin comma thousands separators (`12,480`).
pub fn fmt_int(n: u64) -> String {
    hanstat_stats::stats::format_int_commas(n)
}

/// Format reading duration accurately (`0 min` for zero, `<1 min` only when 1..59s).
pub fn fmt_duration(secs: f64) -> String {
    hanstat_stats::stats::format_duration_hm(secs)
}

/// Deterministic pleasant Catppuccin accent for books without cover art.
pub fn book_fallback_accent(id: &str, th: &crate::theme::YeduTheme) -> Hsla {
    let hash: usize = id.bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(b as usize)
    });
    let palette = [
        th.mauve,
        th.blue,
        th.teal,
        th.peach,
        th.lavender,
        th.pink,
        th.green,
        th.sapphire,
    ];
    palette[hash % palette.len()]
}

/// Contextual greeting and formatted local date for Home.
pub fn greeting_and_date() -> (String, String) {
    let now = hanstat::reading_stats::local_now();
    let hour = now.hour();
    let greet = if hour < 5 {
        "Late night reading"
    } else if hour < 12 {
        "Good morning"
    } else if hour < 18 {
        "Good afternoon"
    } else {
        "Good evening"
    };
    let date = now.strftime("%A, %-d %B %Y").to_string();
    (greet.to_owned(), date)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        ChapterBlock, OpenBook, ReadBookSnapshot, TocItem, compute_book_progress,
        compute_read_rule_update, direct_toc_label, enclosing_toc_label,
        leading_paragraph_matches_label, load_open_book_blocking,
    };
    use hanstat_reading_core::epub::TocEntry;
    use hanstat_reading_core::lang::Lang;
    use std::collections::HashMap;
    use std::io::Write;
    use std::sync::Arc;

    #[test]
    fn book_progress_prefers_completed_then_place_then_read_and_listen_chars() {
        // Completed (finished or marked_read) always gives 100%.
        assert_eq!(compute_book_progress(true, Some(0.04), 8_000, 200_000), 1.0);
        assert_eq!(compute_book_progress(true, None, 0, 200_000), 1.0);

        // Saved place progress overrides cumulative read_chars (jumping ahead or re-reading).
        assert_eq!(
            compute_book_progress(false, Some(0.65), 8_000, 200_000),
            0.65
        );
        assert_eq!(
            compute_book_progress(false, Some(0.10), 500_000, 200_000),
            0.10
        );
        // Unfinished place progress caps at 0.99.
        assert_eq!(compute_book_progress(false, Some(1.0), 0, 200_000), 0.99);

        // Without saved place progress, falls back to combined read + listen chars.
        assert_eq!(compute_book_progress(false, None, 50_000, 200_000), 0.25);
        assert_eq!(compute_book_progress(false, None, 0, 200_000), 0.0);
    }

    #[test]
    fn toc_resolution_inherits_enclosing_chapter_for_continuation_spines() {
        let toc = vec![
            TocEntry {
                label: "书封".into(),
                depth: 0,
                spine: 0,
                fragment: None,
            },
            TocEntry {
                label: "第一章 单色的晴天".into(),
                depth: 0,
                spine: 2,
                fragment: None,
            },
            TocEntry {
                label: "第三章 雨停的憧憬".into(),
                depth: 0,
                spine: 10,
                fragment: None,
            },
            TocEntry {
                label: "第四章 少女的梦，少年的现实".into(),
                depth: 0,
                spine: 15,
                fragment: None,
            },
        ];

        assert_eq!(direct_toc_label(&toc, 10), Some("第三章 雨停的憧憬"));
        assert_eq!(direct_toc_label(&toc, 12), None);
        assert_eq!(enclosing_toc_label(&toc, 10), Some("第三章 雨停的憧憬"));
        assert_eq!(enclosing_toc_label(&toc, 12), Some("第三章 雨停的憧憬"));
        assert_eq!(
            enclosing_toc_label(&toc, 15),
            Some("第四章 少女的梦，少年的现实")
        );

        let open = OpenBook {
            id: "test".into(),
            title: "Test".into(),
            path: std::path::PathBuf::new(),
            lang: hanstat_reading_core::lang::Lang::Zh,
            format: "EPUB".into(),
            epub: None,
            toc: Arc::new(
                toc.iter()
                    .map(|e| TocItem {
                        label: e.label.clone(),
                        depth: e.depth,
                        spine: e.spine,
                        fragment: e.fragment.clone(),
                    })
                    .collect(),
            ),
            chapters: Arc::new(Vec::new()),
            chapter_prefix_chars: Arc::new(vec![0]),
            current_chapter: 0,
            current_page: 0,
            pending_place: None,
            earlier_place: None,
            kept_place: None,
            word_freq: Arc::new(Vec::new()),
            char_freq: Arc::new(Vec::new()),
            images: Arc::new(HashMap::new()),
            image_lru: std::collections::VecDeque::new(),
            script: Default::default(),
            relocate_warning: None,
        };
        assert_eq!(open.active_toc_index(10), Some(2));
        assert_eq!(open.active_toc_index(12), Some(2));
        assert_eq!(open.active_toc_index(14), Some(2));
        assert_eq!(open.active_toc_index(15), Some(3));
    }

    #[test]
    fn leading_paragraph_match_handles_fullwidth_spaces_and_split_titles() {
        let blocks = vec![
            ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            },
            ChapterBlock::Paragraph {
                para_idx: 1,
                uncounted: false,
                spoiler: false,
            },
        ];
        assert!(leading_paragraph_matches_label(
            "第三章 雨停的憧憬",
            &blocks,
            &["第三章　雨停的憧憬".into(), "正文开始。".into()],
        ));
        assert!(leading_paragraph_matches_label(
            "第三章 雨停的憧憬",
            &blocks,
            &["第三章".into(), "雨停的憧憬".into()],
        ));
        assert!(!leading_paragraph_matches_label(
            "第三章 雨停的憧憬",
            &blocks,
            &[
                "与花城联手的隔天放学后。".into(),
                "等了超过三十分钟。".into()
            ],
        ));
    }

    /// The book's paragraph layout reaches the reader: emphasis, 字下げ,
    /// 地付き, its own indents, page breaks.
    #[test]
    fn aozora_layout_reaches_the_reader() {
        use super::ParaAlign;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("雨.txt");
        let text = concat!(
            "雨の日\r\n\r\n",
            "　その日は確かに雨が降っていた。［＃「確かに」に傍点］\r\n",
            "「本当に、ここにいていいの？」\r\n",
            "［＃改ページ］\r\n",
            "［＃ここから２字下げ］\r\n",
            "引用の文です。それは長い長い文で、ずっと続いていきます。\r\n",
            "［＃ここで字下げ終わり］\r\n",
            "［＃地付き］山田たろう\r\n",
        );
        std::fs::write(&path, text).unwrap();
        let mut open = load_open_book_blocking(&path, Some("test-aozora-layout"), None, false)
            .unwrap()
            .0;
        assert_eq!(open.lang, Lang::Ja);
        let idx = open
            .chapters
            .iter()
            .position(|c| c.paragraphs.iter().any(|p| p.contains("確かに")))
            .unwrap();
        open.ensure_chapter_loaded(idx);
        let ch = &open.chapters[idx];
        let find = |needle: &str| {
            ch.paragraphs
                .iter()
                .position(|p| p.contains(needle))
                .unwrap()
        };

        let p = find("確かに");
        assert!(
            !ch.paragraphs[p].starts_with('\u{3000}'),
            "indent is layout, not text"
        );
        assert_eq!(ch.ja_indent_em(p), 1.0);
        let em = ch.emphasis_of(p);
        assert_eq!(em.len(), 1);
        assert_eq!(&ch.paragraphs[p][em[0].bytes.clone()], "確かに");
        assert_eq!(em[0].mark.mark(true), "﹅");

        // The book indents by itself, so a line with no indent of its own gets none.
        assert!(ch.has_indents);
        assert_eq!(ch.ja_indent_em(find("本当に")), 0.0);

        let quote = ch.layout_of(find("引用"));
        assert_eq!(quote.start_em, 2.0);
        let sign = ch.layout_of(find("山田"));
        assert_eq!(sign.align, ParaAlign::End);

        // 改ページ: the quote starts a page.
        let quote_block = ch
            .blocks
            .iter()
            .position(|b| matches!(b, ChapterBlock::Paragraph { para_idx, .. } if *para_idx == find("引用")))
            .unwrap();
        assert_eq!(ch.page_breaks, [quote_block]);
    }

    #[test]
    fn aozora_ruby_reaches_the_reader_without_entering_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("雨.txt");
        let text = concat!(
            "雨の日\r\n\r\n",
            "［＃３字下げ］一［＃「一」は中見出し］\r\n",
            "　その日は朝から雨が降っていた。放課後の図書室《としょしつ》には誰もいなかった。\r\n",
            "　古い硝子戸《ガラスど》の向こうで、｜校庭の水溜《みずたま》りが静かに広がっていく。\r\n",
            "　私は窓際の席に座り、借りたばかりの本を開いた。ページをめくるたびに、紙の匂いがした。\r\n",
        );
        std::fs::write(&path, text).unwrap();
        let mut open = load_open_book_blocking(&path, Some("test-aozora-ruby"), None, false)
            .unwrap()
            .0;
        assert_eq!(open.lang, Lang::Ja);
        let idx = open
            .chapters
            .iter()
            .position(|c| c.paragraphs.iter().any(|p| p.contains("図書室")))
            .unwrap();
        open.ensure_chapter_loaded(idx);
        let ch = &open.chapters[idx];
        assert!(ch.loaded);
        let mut seen = Vec::new();
        for (p, para) in ch.paragraphs.iter().enumerate() {
            assert!(!para.contains('《') && !para.contains("とし"), "{para}");
            for r in ch.ruby_of(p) {
                seen.push((para[r.bytes.clone()].to_owned(), r.text.clone()));
            }
        }
        assert_eq!(
            seen,
            [
                ("図書室".to_owned(), "としょしつ".to_owned()),
                ("硝子戸".to_owned(), "ガラスど".to_owned()),
                ("校庭の水溜".to_owned(), "みずたま".to_owned()),
            ]
        );
        // ［＃３字下げ］ reaches the heading.
        assert!(
            ch.blocks.iter().any(|b| matches!(
                b,
                ChapterBlock::Heading { text, start_em, .. } if text == "一" && *start_em == 3.0
            )),
            "{:?}",
            ch.blocks
        );
        // The ruby is not counted: the chapter counts what its blocks show.
        let shown: u64 = ch
            .blocks
            .iter()
            .map(|b| match b {
                ChapterBlock::Heading {
                    text, uncounted, ..
                } if !uncounted => crate::reader_state::count_counted_chars(text, Lang::Ja),
                ChapterBlock::Paragraph {
                    para_idx,
                    uncounted: false,
                    spoiler: false,
                } => crate::reader_state::count_counted_chars(&ch.paragraphs[*para_idx], Lang::Ja),
                _ => 0,
            })
            .sum();
        assert_eq!(ch.char_count as u64, shown);
    }

    pub(crate) fn multi_spine_epub(dir: &std::path::Path) -> OpenBook {
        spine_epub(dir, "<p>段落内容0。</p>")
    }

    /// Its first document holds `opening`.
    pub(crate) fn spine_epub(dir: &std::path::Path, opening: &str) -> OpenBook {
        let epub_path = dir.join("novel.epub");

        // Build a 14-spine EPUB (> 8 so lazy stubs + hydration run too) where Chapter 3
        // starts at spine 9 and continues across spines 10..=12 without extra TOC entries.
        let file = std::fs::File::create(&epub_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();

        zip.start_file("META-INF/container.xml", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
        )
        .unwrap();

        let mut manifest_items = String::from(
            r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
        );
        let mut spine_refs = String::new();
        for i in 0..14 {
            manifest_items.push_str(&format!(
                r#"<item id="s{i}" href="s{i}.xhtml" media-type="application/xhtml+xml"/>"#
            ));
            spine_refs.push_str(&format!(r#"<itemref idref="s{i}"/>"#));
        }

        zip.start_file("OEBPS/content.opf", opts).unwrap();
        zip.write_all(
            format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>隧道</dc:title></metadata>
  <manifest>{manifest_items}</manifest>
  <spine>{spine_refs}</spine>
</package>"#
            )
            .as_bytes(),
        )
        .unwrap();

        zip.start_file("OEBPS/nav.xhtml", opts).unwrap();
        zip.write_all(
            r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
  <li><a href="s0.xhtml">第一章</a></li>
  <li><a href="s5.xhtml">第二章</a></li>
  <li><a href="s9.xhtml">第三章 雨停的憧憬</a></li>
  <li><a href="s13.xhtml">第四章 少女的梦，少年的现实</a></li>
</ol></nav></body></html>"#
                .as_bytes(),
        )
        .unwrap();

        for i in 0..14 {
            let body = match i {
                0 => opening.to_owned(),
                // Direct TOC chapter with its own <h1> -> no duplicate synthetic page_header
                9 => "<h1>第三章 雨停的憧憬</h1><p>第三章正文第一段。</p>".to_owned(),
                // Continuation spine inside Chapter 3 (spine 12 -> would previously be "Chapter 13")
                12 => "<p>与花城联手的隔天放学后，我在浦岛隧道前等待花城。</p>".to_owned(),
                // Direct TOC chapter with NO heading in HTML -> synthetic page_header shown
                13 => "<p>第四章正文直接开始。</p>".to_owned(),
                _ => format!("<p>段落内容{i}。</p>"),
            };
            zip.start_file(format!("OEBPS/s{i}.xhtml"), opts).unwrap();
            zip.write_all(
                format!(
                    r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body>{body}</body></html>"#
                )
                .as_bytes(),
            )
            .unwrap();
        }
        zip.finish().unwrap();

        load_open_book_blocking(&epub_path, Some("test-multi-spine-epub"), None, false)
            .unwrap()
            .0
    }

    #[test]
    fn a_paragraph_after_a_heading_keeps_its_own_style() {
        let dir = tempfile::tempdir().unwrap();
        let mut open = spine_epub(
            dir.path(),
            r#"<h1 style="margin:0 0 2em">题</h1><p>一。</p><h2 style="margin:0">节</h2>
<blockquote><p style="line-height:2">引。</p></blockquote><p>末。</p>"#,
        );
        open.ensure_chapter_loaded(0);
        let ch = &open.chapters[0];
        assert_eq!(ch.paragraphs, ["一。", "引。", "末。"]);
        assert!(ch.layout_of(0).space_before > 1.0, "the heading's margin");
        assert!(!ch.layout_of(0).quote && ch.layout_of(0).line_height != 2.0);
        assert!(ch.layout_of(1).quote);
        assert_eq!(ch.layout_of(1).line_height, 2.0);
        assert!(!ch.layout_of(2).quote && ch.layout_of(2).line_height != 2.0);
    }

    #[test]
    fn webnovel_heading_alignment_and_author_note_insets() {
        let dir = tempfile::tempdir().unwrap();
        let mut open = spine_epub(
            dir.path(),
            r#"<header style="text-align:center"><p style="text-align:center">第一章</p>
<h2 style="margin:0 1em;text-align:center">结婚</h2><hr/></header>
<p>正文内容。</p>
<aside data-yedu-uncounted="true" style="margin:3em 0 0.5em;padding:0.15em 0 0.15em 1.1em;border-left:2px solid;opacity:0.78">
<p style="margin:0 0 0.9em;opacity:0.75;text-indent:0">作者有话说</p>
<p style="margin:0 0 0.55em;text-indent:0">下章两人就见面喽</p>
</aside>
<div style="margin:0;padding:0;border-left:2px solid"><p style="margin:0">无缩进引文</p></div>"#,
        );
        open.ensure_chapter_loaded(0);
        let ch = &open.chapters[0];

        // Centered <h2> carries ParaAlign::Center through both ChapterBlock and pagination.
        assert!(
            ch.blocks.iter().any(|b| matches!(
                b,
                ChapterBlock::Heading { text, align: super::ParaAlign::Center, .. }
                    if text == "结婚"
            )),
            "expected centered heading in {:?}",
            ch.blocks
        );
        let pages =
            crate::reader_state::paginate_chapter(ch, open.lang, 520.0, 700.0, 18.0, 1.6, None);
        assert!(
            pages.iter().flat_map(|p| &p.items).any(|item| matches!(
                item,
                crate::reader_state::PageItem::Heading(text, start, super::ParaAlign::Center, _)
                    if text == "结婚" && *start == 0.0
            )),
            "expected centered PageItem::Heading in {:?}",
            pages
        );

        // Author note paragraphs get quote styling with padding-left inset >= 1.1em (no bar-on-text clash).
        let label_idx = ch
            .paragraphs
            .iter()
            .position(|p| p == "作者有话说")
            .unwrap();
        let note_idx = ch
            .paragraphs
            .iter()
            .position(|p| p == "下章两人就见面喽")
            .unwrap();
        for idx in [label_idx, note_idx] {
            let lay = ch.layout_of(idx);
            assert!(lay.quote, "author note para {idx} should be quote-styled");
            assert!(
                (lay.start_em - 1.1).abs() < 0.01,
                "author note para {idx} should inherit padding-left 1.1em, got {}",
                lay.start_em
            );
            assert_eq!(lay.border_left, 0.0);
        }

        // Bare border-left quote with 0 margin/padding still reserves >= 1.0em so the bar clears text.
        let bare_idx = ch
            .paragraphs
            .iter()
            .position(|p| p == "无缩进引文")
            .unwrap();
        let bare = ch.layout_of(bare_idx);
        assert!(bare.quote);
        assert!(bare.start_em >= 1.0, "got {}", bare.start_em);
    }

    /// A highlight made here is on the same words on the phone, and the other way round.
    #[test]
    fn passages_are_where_the_shared_text_has_them() {
        let dir = tempfile::tempdir().unwrap();
        let text = "<h2>第一章 雨夜</h2><p>雨停了，他走出门去。</p><h3>𠮷野</h3><p>她说：“雨停了。”雨停了。</p>";
        let mut open = spine_epub(dir.path(), text);
        open.ensure_chapter_loaded(0);
        let ch = &open.chapters[0];
        let path = dir.path().join("novel.epub");
        let open = hanstat_reading_core::epub::Epub::open;
        let epub = open(&path, Default::default(), Default::default()).unwrap();
        let mut sheets = Default::default();
        let shared = hanstat_reading_core::tree::build(&epub, &epub.spine[0], &mut sheets).chars;
        let shared: String = shared.iter().collect();
        let utf16 = |byte: usize| shared[..byte].encode_utf16().count() as u32;
        for word in ["走出门去", "她说：“雨停了"] {
            let at = utf16(shared.find(word).unwrap());
            let end = at + word.encode_utf16().count() as u32;
            let find = |p: &String| p.find(word);
            let para = ch.paragraphs.iter().position(|p| find(p).is_some());
            let para = para.unwrap();
            let byte = find(&ch.paragraphs[para]).unwrap();
            assert_eq!(ch.utf16_for_para_byte(para, byte), at, "{word}");
            assert_eq!(ch.para_and_byte_for_utf16(at), (para, byte));
            assert_eq!(ch.passage_range(at, end, word), (at, end));
            // One that an earlier version stored too far along.
            assert_eq!(ch.passage_range(at + 3, end + 3, word), (at, end));
        }
        // Of equal words, the one it was made on.
        let last = utf16(shared.rfind("雨停了").unwrap());
        assert_eq!(ch.passage_range(last, last + 3, "雨停了"), (last, last + 3));
    }

    #[test]
    fn multi_spine_epub_continuation_never_synthesizes_chapter_number_header() {
        let dir = tempfile::tempdir().unwrap();
        let mut open = multi_spine_epub(dir.path());

        // Even before hydration, spine 12 inherits "第三章 雨停的憧憬" instead of "Chapter 13".
        assert_eq!(open.chapters[12].label, "第三章 雨停的憧憬");
        assert_eq!(open.chapters[12].page_header, None);

        // Hydrate chapters 9, 12, and 13 and verify exact labels & page headers.
        assert!(open.ensure_chapter_loaded(9));
        assert!(open.ensure_chapter_loaded(12));
        assert!(open.ensure_chapter_loaded(13));

        assert_eq!(open.chapters[9].label, "第三章 雨停的憧憬");
        assert_eq!(open.chapters[9].page_header, None);

        assert_eq!(open.chapters[12].label, "第三章 雨停的憧憬");
        assert_eq!(open.chapters[12].page_header, None);

        assert_eq!(open.chapters[13].label, "第四章 少女的梦，少年的现实");
        assert_eq!(
            open.chapters[13].page_header.as_deref(),
            Some("第四章 少女的梦，少年的现实")
        );

        assert_eq!(open.active_toc_index(12), Some(2));
        assert_eq!(open.toc[2].label, "第三章 雨停的憧憬");
    }

    #[test]
    fn latin_txt_open_book_counts_words_and_formats_toc_with_singular_units() {
        let dir = tempfile::tempdir().unwrap();
        let txt_path = dir.path().join("stories.txt");
        std::fs::write(
            &txt_path,
            "\
Chapter 1 - Enchanté !

Eddy is at the grocery store. A woman smiles at him.
Eddy
Bonjour! Je m'appelle Eddy.
Marie
Je m'appelle Marie.

Chapter 30 -
",
        )
        .unwrap();

        let (open, _) =
            load_open_book_blocking(&txt_path, Some("test-latin-txt"), None, false).unwrap();

        let counts = open.compute_all_chapter_char_counts();
        assert_eq!(counts, vec![22, 1]);
        assert_eq!(open.chapters[0].char_count, 22);
        assert_eq!(open.chapters[1].char_count, 1);

        let toc_text = open.format_toc_with_counts(&counts);
        assert!(toc_text.contains("Chapter 1 - Enchanté ! (22 words)"));
        assert!(toc_text.contains("Chapter 30 - (1 word)"));

        // Verify singular/plural formatting for Chinese/Japanese ("char"/"chars") and Korean ("syl").
        let mut zh = open.clone();
        zh.lang = Lang::Zh;
        let zh_toc = zh.format_toc_with_counts(&[22, 1]);
        assert!(zh_toc.contains("Chapter 1 - Enchanté ! (22 chars)"));
        assert!(zh_toc.contains("Chapter 30 - (1 char)"));

        let mut ko = open;
        ko.lang = Lang::Ko;
        let ko_toc = ko.format_toc_with_counts(&[22, 1]);
        assert!(ko_toc.contains("Chapter 1 - Enchanté ! (22 syl)"));
        assert!(ko_toc.contains("Chapter 30 - (1 syl)"));
    }

    #[test]
    fn compute_read_rule_update_reselects_already_marked_books_and_computes_across() {
        let dir = tempfile::tempdir().unwrap();
        let hist_path = dir.path().join("history.json");
        let make_profile = |id: &str, words: &[(&str, u32)]| {
            let p = hanstat::profile::Profile {
                format: hanstat::profile::FORMAT,
                id: id.to_owned(),
                variant: "Simplified".to_owned(),
                segmenter: "test".to_owned(),
                words: words.iter().map(|(w, n)| ((*w).to_owned(), *n)).collect(),
                names: Vec::new(),
                chars: None,
            };
            p.save(&hanstat::profile::path_in(&hist_path, id)).unwrap();
        };

        // Book A and Book B in Chinese:
        // - "苹果" occurs 35× in A (selected at ≥30×)
        // - "宝剑" occurs 20× in A + 15× in B = 35× across two books (not ≥30× in either alone,
        //   so it must be learned via `across_books` at min_count=30!)
        // - "這個"/"这个" occurs 18× in A + 14× in B = 32× when T/S folded!
        // - "孤立" occurs 25× in A only (neither ≥30× in A nor in 2 books -> never learned at 30×)
        // - Book C is marked `no_words: true` and must be excluded from both reselection & across.
        make_profile(
            "book_a",
            &[("苹果", 35), ("孤立", 25), ("宝剑", 20), ("這個", 18)],
        );
        make_profile("book_b", &[("宝剑", 15), ("这个", 14), ("天空", 40)]);
        make_profile("book_c", &[("孤立", 20), ("禁词", 50)]);
        // Japanese books to verify non-Chinese across-books works too.
        make_profile("ja_1", &[("食べる", 40), ("森", 18)]);
        make_profile("ja_2", &[("森", 15), ("海", 5)]);

        let snapshots = vec![
            ReadBookSnapshot {
                rule: (90, 10),
                id: "book_a".to_owned(),
                lang: Lang::Zh,
                no_words: false,
                // Previously marked under an older rule (e.g. ≥10×)
                words: vec!["苹果".into(), "孤立".into(), "宝剑".into(), "這個".into()],
            },
            ReadBookSnapshot {
                rule: (90, 10),
                id: "book_b".to_owned(),
                lang: Lang::Zh,
                no_words: false,
                words: vec!["天空".into(), "宝剑".into(), "这个".into()],
            },
            ReadBookSnapshot {
                rule: (90, 10),
                id: "book_c".to_owned(),
                lang: Lang::Zh,
                no_words: true,
                words: Vec::new(),
            },
            ReadBookSnapshot {
                rule: (90, 10),
                id: "ja_1".to_owned(),
                lang: Lang::Ja,
                no_words: false,
                words: vec!["食べる".into()],
            },
            ReadBookSnapshot {
                rule: (90, 10),
                id: "ja_2".to_owned(),
                lang: Lang::Ja,
                no_words: false,
                words: Vec::new(),
            },
        ];

        // Re-select already-marked books under 100% ≥ 30× with T/S folding on.
        let upd = compute_read_rule_update(&hist_path, &snapshots, 100, 30, true, true);
        assert_eq!(upd.reselected.get("book_a").unwrap(), &["苹果"]);
        assert_eq!(upd.reselected.get("book_b").unwrap(), &["天空"]);
        assert!(!upd.reselected.contains_key("book_c"));
        assert_eq!(upd.reselected.get("ja_1").unwrap(), &["食べる"]);
        assert!(upd.reselected.get("ja_2").unwrap().is_empty());

        let zh_across = upd
            .across_by_lang
            .iter()
            .find(|(l, _)| *l == Lang::Zh)
            .map(|(_, w)| w.words.as_slice())
            .unwrap();
        assert_eq!(zh_across, &["宝剑", "这个"]);
        assert!(!zh_across.contains(&"孤立".to_owned()));

        let ja_across = upd
            .across_by_lang
            .iter()
            .find(|(l, _)| *l == Lang::Ja)
            .map(|(_, w)| w.words.as_slice())
            .unwrap();
        assert_eq!(ja_across, &["森"]);

        // Frozen read copies were created; even if the live profile is removed
        // from the Library, recomputing still sees Book A's word counts!
        std::fs::remove_file(hanstat::profile::path_in(&hist_path, "book_a")).unwrap();
        assert!(hanstat::profile::read_copy_path_in(&hist_path, "book_a").is_file());
        let upd_after_delete =
            compute_read_rule_update(&hist_path, &snapshots, 100, 30, false, true);
        assert_eq!(
            upd_after_delete.reselected.get("book_a").unwrap(),
            &["苹果"]
        );
        // Without T/S folding, 這個 (18) and 这个 (14) stay separate, leaving only 宝剑 (35).
        let zh_across_unfolded = upd_after_delete
            .across_by_lang
            .iter()
            .find(|(l, _)| *l == Lang::Zh)
            .map(|(_, w)| w.words.as_slice())
            .unwrap();
        assert_eq!(zh_across_unfolded, &["宝剑"]);

        let mut synced = snapshots;
        synced.push(ReadBookSnapshot {
            rule: (100, 30),
            id: "missing".into(),
            lang: Lang::Zh,
            no_words: false,
            words: vec!["寶劍".into()],
        });
        let update = compute_read_rule_update(&hist_path, &synced, 100, 30, true, true);
        let (_, zh) = update
            .across_by_lang
            .iter()
            .find(|(lang, _)| *lang == Lang::Zh)
            .unwrap();
        assert_eq!(zh.meta.profiles, 2);
        assert_eq!(zh.words, ["这个"]);
    }
}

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
use hanstat::settings::{self, Settings};
use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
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

pub fn load_window_geometry() -> SavedWindow {
    let p = hanstat::models::app_dir().join("gpui-window.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_window_geometry(w: SavedWindow) {
    let dir = hanstat::models::app_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(&w) {
        let _ = std::fs::write(dir.join("gpui-window.json"), json);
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

/// Persist the live GPUI window position, size, and maximized state cleanly.
pub fn persist_window_bounds(window: &gpui::Window) {
    let wb = window.window_bounds();
    let (maximized, b) = match wb {
        gpui::WindowBounds::Maximized(b) => (true, b),
        gpui::WindowBounds::Fullscreen(b) => (true, b),
        gpui::WindowBounds::Windowed(b) => (window.is_maximized(), b),
    };
    let w = f32::from(b.size.width);
    let h = f32::from(b.size.height);
    if w < 300.0 || h < 240.0 {
        return;
    }
    let prev = load_window_geometry();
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
    save_window_geometry(saved);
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
    pub path: PathBuf,
    pub korean: bool,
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
    pub progress: f32,
    pub est_minutes_left: f64,
}

/// One entry of the EPUB table of contents.
#[derive(Clone, Debug)]
pub struct TocItem {
    pub label: String,
    pub depth: usize,
    pub spine: usize,
}

/// Structured content block inside a Reader chapter (from `hanstat_reading_core::tree`).
#[derive(Clone, Debug)]
pub enum ChapterBlock {
    Heading {
        text: String,
        uncounted: bool,
    },
    Paragraph {
        text: String,
        para_idx: usize,
        uncounted: bool,
        spoiler: bool,
    },
    Image {
        path: String,
        fit_page: bool,
    },
    Rule,
}

/// Active loaded book for Book Analysis and Reader views.
#[derive(Clone)]
pub struct OpenBook {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    pub korean: bool,
    pub format: String,
    pub epub: Option<Arc<Epub>>,
    pub toc: Vec<TocItem>,
    pub chapters: Vec<ChapterView>,
    pub current_chapter: usize,
    pub current_page: usize,
    /// Saved character offset inside `current_chapter` waiting to be mapped to a
    /// page / VN slide once pagination or VN slicing runs.
    pub pending_restore_offset: Option<usize>,
    pub word_freq: Vec<(String, u64)>,
    pub char_freq: Vec<(char, u64)>,
    pub images: HashMap<String, (Arc<RenderImage>, f32, f32)>,
}

impl OpenBook {
    /// Lazily decode an embedded EPUB chapter image to a GPUI BGRA `RenderImage`.
    pub fn ensure_chapter_images(&mut self, ch_idx: usize) {
        let Some(epub) = self.epub.clone() else {
            return;
        };
        let Some(ch) = self.chapters.get(ch_idx) else {
            return;
        };
        let paths: Vec<String> = ch
            .blocks
            .iter()
            .filter_map(|b| match b {
                ChapterBlock::Image { path, .. } if !self.images.contains_key(path) => {
                    Some(path.clone())
                }
                _ => None,
            })
            .collect();
        for p in paths {
            if let Some(bytes) = epub.read(&p)
                && let Some((img, w, h)) = decode_chapter_image(&bytes)
            {
                self.images.insert(p, (img, w, h));
            }
        }
    }
}

#[derive(Clone)]
pub struct ChapterView {
    pub spine_idx: usize,
    pub spine_href: Option<String>,
    pub label: String,
    pub paragraphs: Vec<String>,
    pub blocks: Vec<ChapterBlock>,
    /// Exact counted characters (Han characters for Chinese, Hangul syllables for Korean,
    /// matching Library `han_total` and `tree::Chapter::han_len`).
    pub char_count: usize,
}

impl ChapterView {
    /// Paragraphs aligned by original `para_idx` with spoiler translations and
    /// non-target-language paragraphs blanked out so Read Aloud never reads
    /// English translations while keeping exact `para_idx` highlighting aligned.
    pub fn speakable_paragraphs(&self, korean: bool) -> Vec<String> {
        let mut out = vec![String::new(); self.paragraphs.len()];
        for blk in &self.blocks {
            if let ChapterBlock::Paragraph {
                text,
                para_idx,
                spoiler,
                ..
            } = blk
                && !*spoiler
                && *para_idx < out.len()
                && text
                    .chars()
                    .any(|c| hanstat_reading_core::tree::counted(korean, c))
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
    pub summary: Summary,
    pub day_books: std::collections::BTreeMap<i32, Vec<(String, f64, u64)>>,
    pub books: Vec<BookRow>,
    pub covers: HashMap<String, CoverAsset>,
    pub heatmap_days: Vec<HeatmapDay>,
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
        let (summary, book_stats_map) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            let sum = st.summary(today);
            (sum, st.books.clone())
        });

        let marked_read_ids: HashSet<String> = known.read.iter().map(|r| r.id.clone()).collect();
        let mut books = Vec::new();
        for entry in history.entries.iter().chain(history.korean.iter()) {
            let bs = book_stats_map.get(&entry.id);
            books.push(build_book_row(
                entry,
                bs,
                marked_read_ids.contains(&entry.id),
                &settings,
            ));
        }

        // Load available disk covers (instant for cached thumbnails/large covers)
        let mut covers = HashMap::new();
        for b in books.iter().take(48) {
            if let Some(asset) = load_cover_from_disk(&b.id) {
                covers.insert(b.id.clone(), asset);
            }
        }

        let day_books = collect_day_books();
        let heatmap_days = build_heatmap(&summary, &day_books, 36);
        let known_words_total = estimate_known_total(&known);
        let load_warning = hist_warn.or(known_warn).or(plan_warn);

        Self {
            history,
            settings,
            known,
            plan_settings,
            columns,
            summary,
            day_books,
            books,
            covers,
            heatmap_days,
            open_book: None,
            known_words_total,
            left_out,
            removed_undo: None,
            load_warning,
        }
    }

    pub fn save_left_out(&mut self) {
        let mut sorted: Vec<String> = self.left_out.iter().cloned().collect();
        sorted.sort();
        self.plan_settings.left_out = sorted;
        let _ = self.plan_settings.save();
    }

    pub fn refresh_reading_summary(&mut self) {
        let now = now_unix();
        let (summary, book_stats_map) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            (st.summary(today), st.books.clone())
        });
        self.summary = summary;
        for row in &mut self.books {
            let bs = book_stats_map.get(&row.id);
            let totals = bs.map(|b| b.totals()).unwrap_or_default();
            row.read_secs = totals.read_secs;
            row.read_chars = totals.read_chars;
            row.last_read = bs.and_then(|b| b.sessions.last().map(|s| s.end).or(b.first_read));
            row.finished = bs.is_some_and(|b| b.finished.is_some());
            let total_chars = bs
                .map(|b| b.han_total)
                .filter(|&n| n > 0)
                .unwrap_or(row.han_total);
            row.progress = if row.finished {
                1.0
            } else if total_chars > 0 && row.read_chars > 0 {
                (row.read_chars as f32 / total_chars as f32).clamp(0.0, 0.99)
            } else {
                0.0
            };
            let cpm = if row.korean {
                self.settings.ko_cpm.max(40.0) as f64
            } else {
                self.settings.cpm.max(40.0) as f64
            };
            let rem_chars = (total_chars as f64 * (1.0 - row.progress as f64)).max(0.0);
            row.est_minutes_left = rem_chars / cpm;
        }
        self.day_books = collect_day_books();
        self.heatmap_days = build_heatmap(&self.summary, &self.day_books, 36);
    }

    /// Rebuild `self.books` from `self.history` + `reading_stats` + `known.read`
    /// (loading any newly saved covers from disk as well).
    pub fn rebuild_books_from_history(&mut self) {
        let now = now_unix();
        let (summary, book_stats_map) = rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            (st.summary(today), st.books.clone())
        });
        self.summary = summary;
        let marked_read_ids: HashSet<String> =
            self.known.read.iter().map(|r| r.id.clone()).collect();
        let mut books = Vec::new();
        for entry in self
            .history
            .entries
            .iter()
            .chain(self.history.korean.iter())
        {
            let bs = book_stats_map.get(&entry.id);
            books.push(build_book_row(
                entry,
                bs,
                marked_read_ids.contains(&entry.id),
                &self.settings,
            ));
            if !self.covers.contains_key(&entry.id)
                && let Some(asset) = load_cover_from_disk(&entry.id)
            {
                self.covers.insert(entry.id.clone(), asset);
            }
        }
        self.books = books;
        self.day_books = collect_day_books();
        self.heatmap_days = build_heatmap(&self.summary, &self.day_books, 36);
    }

    /// Hero book: most recently read (not hidden from Home), else newest analyzed book.
    pub fn hero_book(&self) -> Option<&BookRow> {
        let hidden = rs::with(|st| st.hidden_recent.clone());
        self.books
            .iter()
            .filter(|b| b.last_read.is_some() && !hidden.contains(&b.id))
            .max_by_key(|b| b.last_read.unwrap_or(0))
            .or_else(|| self.books.iter().find(|b| !hidden.contains(&b.id)))
            .or_else(|| self.books.first())
    }

    /// Up to 8 recently read books (excluding the hero book, hidden_recent,
    /// and any books without reading stats / whose stats were reset).
    pub fn recent_books(&self) -> Vec<&BookRow> {
        let hidden = rs::with(|st| st.hidden_recent.clone());
        let hero_id = self.hero_book().map(|b| b.id.as_str());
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

    /// Books filtered by language (`korean`).
    pub fn books_for_language(&self, korean: bool) -> Vec<&BookRow> {
        self.books.iter().filter(|b| b.korean == korean).collect()
    }

    /// Load a book from disk (EPUB or TXT) into `open_book` for Book Analysis and Reader.
    pub fn open_book_by_id(&mut self, id: &str) -> Result<(), String> {
        let Some(row) = self.books.iter().find(|b| b.id == id).cloned() else {
            return Err("Book not found in Library.".to_owned());
        };
        let path = hanstat::books::stored(&hanstat::books::dir_in(&History::path()), &row.id)
            .unwrap_or_else(|| row.path.clone());
        self.open_book_from_path(&path, Some(&row.id), Some(&row.title))
    }

    pub fn open_book_from_path(
        &mut self,
        path: &Path,
        existing_id: Option<&str>,
        title_override: Option<&str>,
    ) -> Result<(), String> {
        let book: Book = InputOptions::default().load(path, None)?;
        let title = title_override
            .map(str::to_owned)
            .or(book.title.clone())
            .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
            .unwrap_or_else(|| "Untitled Book".to_owned());
        let id = existing_id
            .map(str::to_owned)
            .or_else(|| hanstat::history::file_id(path).ok())
            .unwrap_or_else(|| format!("local:{}", path.display()));

        // Decode cover from EPUB if not already cached
        if !self.covers.contains_key(&id)
            && let Some(bytes) = &book.cover
            && let Some(asset) = decode_cover_bytes(bytes)
        {
            self.covers.insert(id.clone(), asset);
        }

        let mut chapters = Vec::new();
        let mut char_counts: HashMap<char, u64> = HashMap::new();
        let mut token_counts: HashMap<String, u64> = HashMap::new();
        let mut toc_items: Vec<TocItem> = Vec::new();
        let mut epub_arc: Option<Arc<Epub>> = None;

        // Try loading the rich EPUB/TXT DOM via hanstat_reading_core::epub + tree::build
        if let Ok(epub) = Epub::open(path, EncodingChoice::Auto, LanguageChoice::Auto) {
            let mut sheets = SheetCache::default();
            let mut spine_labels: HashMap<usize, String> = HashMap::new();
            for entry in &epub.toc {
                spine_labels
                    .entry(entry.spine)
                    .or_insert_with(|| entry.label.clone());
                toc_items.push(TocItem {
                    label: entry.label.clone(),
                    depth: entry.depth,
                    spine: entry.spine,
                });
            }

            let mut spine_to_chapter: HashMap<usize, usize> = HashMap::new();
            for (si, spine_path) in epub.spine.iter().enumerate() {
                let ch_dom = tree::build(&epub, spine_path, &mut sheets);
                let mut blocks = Vec::new();
                let mut paragraphs = Vec::new();
                flatten_block(&ch_dom.root, false, false, &mut blocks, &mut paragraphs);

                if blocks.is_empty() {
                    continue;
                }

                // Exact counted Han/Hangul characters (excludes punctuation, spaces,
                // ruby, spoilers, and `data-yedu-uncounted` blocks), matching Library `han_total`.
                let char_count = if book.korean == ch_dom.korean {
                    ch_dom.han_len as usize
                } else {
                    blocks
                        .iter()
                        .map(|b| match b {
                            ChapterBlock::Heading { text, uncounted } if !uncounted => {
                                crate::reader_state::count_counted_chars(text, book.korean) as usize
                            }
                            ChapterBlock::Paragraph {
                                text,
                                uncounted,
                                spoiler,
                                ..
                            } if !uncounted && !spoiler => {
                                crate::reader_state::count_counted_chars(text, book.korean) as usize
                            }
                            _ => 0,
                        })
                        .sum()
                };

                for para in &paragraphs {
                    count_preview_freq(para, &mut char_counts, &mut token_counts);
                }

                let ch_idx = chapters.len();
                spine_to_chapter.insert(si, ch_idx);
                let label = spine_labels
                    .get(&si)
                    .cloned()
                    .or_else(|| {
                        blocks.iter().find_map(|b| match b {
                            ChapterBlock::Heading { text, .. } => Some(text.clone()),
                            _ => None,
                        })
                    })
                    .unwrap_or_else(|| format!("Chapter {}", ch_idx + 1));

                chapters.push(ChapterView {
                    spine_idx: si,
                    spine_href: Some(spine_path.clone()),
                    label,
                    paragraphs,
                    blocks,
                    char_count,
                });
            }

            // Remap TOC spine indices to filtered chapter indices
            toc_items.retain_mut(|t| {
                if let Some(&mapped) = spine_to_chapter.get(&t.spine) {
                    t.spine = mapped;
                    true
                } else {
                    false
                }
            });
            epub_arc = Some(Arc::new(epub));
        }

        // Fallback to plain extract::Book sections if EPUB DOM produced no chapters
        if chapters.is_empty() {
            for (si, sec) in book.sections.iter().enumerate() {
                let raw_chars: usize = sec.paragraphs.iter().map(|p| p.chars().count()).sum();
                if raw_chars == 0 {
                    continue;
                }
                let char_count: usize = sec
                    .paragraphs
                    .iter()
                    .map(|p| crate::reader_state::count_counted_chars(p, book.korean) as usize)
                    .sum();
                for para in &sec.paragraphs {
                    count_preview_freq(para, &mut char_counts, &mut token_counts);
                }
                let blocks: Vec<ChapterBlock> = sec
                    .paragraphs
                    .iter()
                    .enumerate()
                    .map(|(i, p)| ChapterBlock::Paragraph {
                        text: p.clone(),
                        para_idx: i,
                        uncounted: false,
                        spoiler: false,
                    })
                    .collect();
                chapters.push(ChapterView {
                    spine_idx: si,
                    spine_href: None,
                    label: if sec.label.trim().is_empty() {
                        format!("Section {}", chapters.len() + 1)
                    } else {
                        sec.label.clone()
                    },
                    paragraphs: sec.paragraphs.clone(),
                    blocks,
                    char_count,
                });
            }
        }

        let mut char_freq: Vec<(char, u64)> = char_counts.into_iter().collect();
        char_freq.sort_by_key(|a| std::cmp::Reverse(a.1));
        char_freq.truncate(500);

        let mut word_freq: Vec<(String, u64)> = token_counts.into_iter().collect();
        word_freq.sort_by_key(|a| std::cmp::Reverse(a.1));
        word_freq.truncate(500);

        if chapters.is_empty() {
            chapters.push(ChapterView {
                spine_idx: 0,
                spine_href: None,
                label: "Chapter 1".to_owned(),
                paragraphs: vec!["(No readable text sections found in this file.)".to_owned()],
                blocks: vec![ChapterBlock::Paragraph {
                    text: "(No readable text sections found in this file.)".to_owned(),
                    para_idx: 0,
                    uncounted: false,
                    spoiler: false,
                }],
                char_count: 0,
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
                })
                .collect();
        }

        let mut open = OpenBook {
            id: id.clone(),
            title,
            path: path.to_path_buf(),
            korean: book.korean,
            format: book.format.to_owned(),
            epub: epub_arc,
            toc: toc_items,
            chapters,
            current_chapter: 0,
            current_page: 0,
            pending_restore_offset: None,
            word_freq,
            char_freq,
            images: HashMap::new(),
        };
        // Always restore the saved reading place (`LeftAt`) whenever opening a book
        // so entering the Reader via Home, Library, Book Analysis, or Shortcuts resumes
        // where the user left off.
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
            open.pending_restore_offset = Some(place.offset as usize);
            open.ensure_chapter_images(ch_idx);
        } else {
            open.ensure_chapter_images(0);
        }
        self.open_book = Some(open);
        Ok(())
    }

    pub fn set_daily_goal(&mut self, minutes: u32, chars: u64) {
        let now = now_unix();
        rs::update_meta(|st| {
            let today = rs::day_of(now, &st.settings);
            st.set_goal(today, minutes, chars);
        });
        let _ = rs::save();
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

    pub fn toggle_book_read(&mut self, id: &str) -> Option<(String, bool)> {
        let idx = self.books.iter().position(|b| b.id == id)?;
        let title = self.books[idx].title.clone();
        let korean = self.books[idx].korean;
        let han_total = self.books[idx].han_total;
        let new_state = !self.books[idx].marked_read;
        self.books[idx].marked_read = new_state;

        if new_state {
            let percent = self.plan_settings.read_percent;
            let min_count = self.plan_settings.read_min_count;
            let profile_path = hanstat::profile::path_in(&History::path(), id);
            let words: Vec<String> = hanstat::profile::Profile::load(&profile_path)
                .map(|p| {
                    known::read_selection(&p.words, percent, min_count)
                        .into_iter()
                        .map(|(w, _)| w.clone())
                        .collect()
                })
                .unwrap_or_default();
            let added = words.len();
            self.known.read.retain(|r| r.id != id);
            self.known.read.push(known::ReadBook {
                id: id.to_owned(),
                korean,
                title: title.clone(),
                read: now_unix(),
                percent,
                min_count,
                words,
                no_words: false,
                added,
                started: None,
                finished: None,
                han: han_total,
            });
        } else {
            self.known.read.retain(|r| r.id != id);
        }
        let _ = self.known.save();
        self.known_words_total = estimate_known_total(&self.known);
        Some((title, new_state))
    }

    pub fn save_theme(&mut self, dark: bool) {
        self.settings.theme = if dark {
            settings::Theme::Dark
        } else {
            settings::Theme::Light
        };
        let _ = self.settings.save();
    }

    pub fn cover_for(&self, id: &str) -> Option<&CoverAsset> {
        self.covers.get(id)
    }
}

fn build_book_row(
    e: &Entry,
    bs: Option<&rs::BookStats>,
    marked_read: bool,
    settings: &Settings,
) -> BookRow {
    let korean = e.stats.language.is_korean();
    let known = e.stats.known.as_ref();
    let known_pct = known.map(|k| k.running_words);
    let difficulty = known.map(|k| k.difficulty());
    let totals = bs.map(|b| b.totals()).unwrap_or_default();
    let read_secs = totals.read_secs;
    let read_chars = totals.read_chars;
    let last_read = bs.and_then(|b| b.sessions.last().map(|s| s.end).or(b.first_read));
    let finished = bs.is_some_and(|b| b.finished.is_some());
    let total_chars = bs
        .map(|b| b.han_total)
        .filter(|&n| n > 0)
        .unwrap_or(e.stats.han_total);
    let progress = if finished {
        1.0
    } else if total_chars > 0 && read_chars > 0 {
        (read_chars as f32 / total_chars as f32).clamp(0.0, 0.99)
    } else {
        0.0
    };
    let cpm = if korean {
        settings.ko_cpm.max(40.0) as f64
    } else {
        settings.cpm.max(40.0) as f64
    };
    let rem_chars = (total_chars as f64 * (1.0 - progress as f64)).max(0.0);
    let est_minutes_left = rem_chars / cpm;

    BookRow {
        id: e.id.clone(),
        title: e.title.clone(),
        path: e.path.clone(),
        korean,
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
        last_read,
        read_secs,
        read_chars,
        finished,
        marked_read,
        progress,
        est_minutes_left,
    }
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

fn flatten_block(
    block: &Block,
    parent_uncounted: bool,
    parent_spoiler: bool,
    out_blocks: &mut Vec<ChapterBlock>,
    out_paras: &mut Vec<String>,
) {
    let uncounted = parent_uncounted || block.uncounted;
    let spoiler = parent_spoiler || block.spoiler.is_some();

    match &block.kind {
        BlockKind::Rule => {
            out_blocks.push(ChapterBlock::Rule);
            return;
        }
        BlockKind::Image(img) => {
            out_blocks.push(ChapterBlock::Image {
                path: img.path.clone(),
                fit_page: img.fit_page,
            });
            return;
        }
        BlockKind::Flow => {}
    }

    let mut pending_text = String::new();
    let flush_text =
        |text_buf: &mut String, out_blocks: &mut Vec<ChapterBlock>, out_paras: &mut Vec<String>| {
            let cleaned = text_buf.trim().to_owned();
            text_buf.clear();
            if cleaned.is_empty() {
                return;
            }
            if block.heading {
                out_blocks.push(ChapterBlock::Heading {
                    text: cleaned,
                    uncounted: uncounted || spoiler,
                });
            } else {
                let para_idx = out_paras.len();
                out_paras.push(cleaned.clone());
                out_blocks.push(ChapterBlock::Paragraph {
                    text: cleaned,
                    para_idx,
                    uncounted,
                    spoiler,
                });
            }
        };

    for child in &block.children {
        match child {
            Child::Block(sub) => {
                flush_text(&mut pending_text, out_blocks, out_paras);
                flatten_block(sub, uncounted, spoiler, out_blocks, out_paras);
            }
            Child::Inline(inlines) => {
                collect_inlines(inlines, &mut pending_text, out_blocks);
            }
        }
    }
    flush_text(&mut pending_text, out_blocks, out_paras);
}

fn collect_inlines(inlines: &[Inline], buf: &mut String, out_blocks: &mut Vec<ChapterBlock>) {
    for inl in inlines {
        match inl {
            Inline::Text { text, .. } => buf.push_str(text),
            Inline::Break => {
                if !buf.ends_with('\n') && !buf.is_empty() {
                    buf.push('\n');
                }
            }
            Inline::Image { img, .. } => {
                out_blocks.push(ChapterBlock::Image {
                    path: img.path.clone(),
                    fit_page: img.fit_page,
                });
            }
            Inline::Box { items, .. } => collect_inlines(items, buf, out_blocks),
            Inline::Anchor(_) | Inline::RubyStart { .. } | Inline::RubyEnd => {}
        }
    }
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

fn load_cover_from_disk(id: &str) -> Option<CoverAsset> {
    let large = hanstat::history::large_cover_path(id);
    let small = hanstat::history::cover_path(id);
    let bytes = std::fs::read(&large)
        .or_else(|_| std::fs::read(&small))
        .ok()?;
    decode_cover_bytes(&bytes)
}

fn decode_cover_bytes(bytes: &[u8]) -> Option<CoverAsset> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    // Resize large covers cleanly to max 420px tall for crisp Retina & low VRAM
    let resized = if dyn_img.height() > 420 || dyn_img.width() > 320 {
        dyn_img.thumbnail(320, 420)
    } else {
        dyn_img
    };
    let mut rgba = resized.to_rgba8();
    let aura = extract_dominant_aura(&rgba);

    // GPUI RenderImage expects BGRA pixel order on Windows/macOS/Linux
    for px_bytes in rgba.as_chunks_mut::<4>().0 {
        px_bytes.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    let image = Arc::new(RenderImage::new(vec![frame]));
    Some(CoverAsset { image, aura })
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

/// Aggregate per-day book reading totals (`day -> [(title, secs, chars)]`, longest first).
pub fn collect_day_books() -> std::collections::BTreeMap<i32, Vec<(String, f64, u64)>> {
    let mut by_day: std::collections::BTreeMap<i32, HashMap<String, (f64, u64)>> =
        std::collections::BTreeMap::new();
    rs::with(|st| {
        for bs in st.books.values() {
            let title = if bs.title.trim().is_empty() {
                "Untitled book".to_owned()
            } else {
                bs.title.clone()
            };
            for sess in &bs.sessions {
                let secs = sess.totals.read_secs + sess.totals.listen_secs;
                let chars = sess.totals.read_chars + sess.totals.listen_chars;
                if secs < 1.0 && chars == 0 {
                    continue;
                }
                let day = rs::day_of(sess.start, &st.settings);
                let entry = by_day
                    .entry(day)
                    .or_default()
                    .entry(title.clone())
                    .or_insert((0.0, 0));
                entry.0 += secs;
                entry.1 += chars;
            }
        }
    });
    by_day
        .into_iter()
        .map(|(day, map)| {
            let mut list: Vec<(String, f64, u64)> = map
                .into_iter()
                .map(|(title, (secs, chars))| (title, secs, chars))
                .collect();
            list.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
            (day, list)
        })
        .collect()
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
        let secs = day.read_secs + day.listen_secs;
        let chars = day.read_chars + day.listen_chars;
        let level = if secs < 60.0 {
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

fn build_heatmap(
    summary: &Summary,
    day_books: &std::collections::BTreeMap<i32, Vec<(String, f64, u64)>>,
    weeks: usize,
) -> Vec<HeatmapDay> {
    let total_days = weeks * 7;
    let start_day = summary.today - (total_days as i32 - 1);
    build_heatmap_range(summary, day_books, start_day, summary.today + 1)
}

fn estimate_known_total(k: &known::Settings) -> usize {
    let mut n = k.marked.len();
    for &b in &k.levels {
        n += known::hsk_count(b);
    }
    for &b in &k.hsk2 {
        n += known::hsk2_count(b);
    }
    for list in &k.lists {
        n += list.words.len();
    }
    n
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Format an integer with thin comma thousands separators (`12,480`).
pub fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Format reading duration accurately (`0 min` for zero, `<1 min` only when 1..59s).
pub fn fmt_duration(secs: f64) -> String {
    if secs < 1.0 {
        "0 min".to_owned()
    } else if secs < 60.0 {
        "<1 min".to_owned()
    } else {
        let total_mins = (secs / 60.0).round() as u64;
        let h = total_mins / 60;
        let m = total_mins % 60;
        if h == 0 {
            format!("{m} min")
        } else if m == 0 {
            format!("{h} h")
        } else {
            format!("{h} h {m} min")
        }
    }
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
    let now = jiff::Zoned::now();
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

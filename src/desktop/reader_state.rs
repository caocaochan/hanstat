//! Reader state: bookmarks & saved passages persistence, in-book folded search
//! (`hanstat_reading_core::search`), word-status highlighting spans, and live
//! reading session timer synced to `hanstat::reading_stats`.

use crate::app::ReaderLayoutMode;
use crate::store::{ChapterBlock, ChapterView, OpenBook, ParaAlign};
use hanstat::anki::{Knowledge, Status};
use hanstat_analysis::reader_words;
use hanstat_reading_core::knowledge::Names;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::search::{find, norm_query};
use hanstat_sync::lan::SavedItem as LanSavedItem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

pub use hanstat::japanese::FuriganaMode;

/// How unknown/Anki words are highlighted inside the Reader page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WordHighlightMode {
    #[default]
    Off,
    UnknownOnly,
    ByAnkiStatus,
}

impl WordHighlightMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::UnknownOnly => "Unknown",
            Self::ByAnkiStatus => "Anki status",
        }
    }
}

/// Bitmask for per-status Anki highlight filtering in `WordHighlightMode::ByAnkiStatus`.
pub const HL_STATUS_NOT_IN_ANKI: u8 = 1 << 0;
pub const HL_STATUS_NEW: u8 = 1 << 1;
pub const HL_STATUS_LEARNING: u8 = 1 << 2;
pub const HL_STATUS_YOUNG: u8 = 1 << 3;
pub const HL_STATUS_MATURE: u8 = 1 << 4;
pub const HL_STATUS_DEFAULT: u8 =
    HL_STATUS_NOT_IN_ANKI | HL_STATUS_NEW | HL_STATUS_LEARNING | HL_STATUS_YOUNG;

pub fn highlight_status_visible(status: hanstat::anki::Status, mask: u8) -> bool {
    use hanstat::anki::Status;
    match status {
        Status::NotInAnki => (mask & HL_STATUS_NOT_IN_ANKI) != 0,
        Status::New => (mask & HL_STATUS_NEW) != 0,
        Status::Learning => (mask & HL_STATUS_LEARNING) != 0,
        Status::Young => (mask & HL_STATUS_YOUNG) != 0,
        Status::Mature => (mask & HL_STATUS_MATURE) != 0,
        // Known without a card.
        Status::Listed => false,
    }
}

fn default_hl_status_mask() -> u8 {
    HL_STATUS_DEFAULT
}

/// Active tab inside the slide-in Reader Contents drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentsTab {
    #[default]
    Chapters,
    Bookmarks,
    Passages,
}

/// A saved bookmark or literary passage for a book (drop-in compatible with
/// `%LOCALAPPDATA%\hanstat\saved-items\{book_id}.json` shared with Android LAN sync).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedItem {
    #[serde(default)]
    pub id: String,
    pub chapter: usize,
    #[serde(default)]
    pub start: u32,
    #[serde(default)]
    pub end: u32,
    pub chapter_label: String,
    pub excerpt: String,
    pub note: String,
    pub created: u64,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BookmarksStore {
    pub bookmarks: HashMap<String, Vec<SavedItem>>,
    pub passages: HashMap<String, Vec<SavedItem>>,
}

impl BookmarksStore {
    fn legacy_gpui_path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("gpui-saved-items.json")
    }

    fn book_path(book_id: &str) -> std::path::PathBuf {
        hanstat::models::app_dir()
            .join("saved-items")
            .join(format!("{book_id}.json"))
    }

    pub fn load() -> Self {
        let mut store = Self::default();
        let dir = hanstat::models::app_dir().join("saved-items");
        // A sync reloads at once, before the first notes of a book are on disk.
        for p in hanstat::saver::list(&dir) {
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(book_id) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let items = hanstat::android_lan_core::saved::load_book(book_id);
            for it in items {
                let is_passage = it.passage.is_some();
                let row = SavedItem {
                    id: it.id,
                    chapter: it.spine as usize,
                    start: it.start,
                    end: it.end,
                    chapter_label: format!("Chapter {}", it.spine + 1),
                    excerpt: it.passage.unwrap_or_default(),
                    note: it.note,
                    created: it.updated_at / 1000,
                    updated_at: it.updated_at,
                };
                if is_passage {
                    store
                        .passages
                        .entry(book_id.to_owned())
                        .or_default()
                        .push(row);
                } else {
                    store
                        .bookmarks
                        .entry(book_id.to_owned())
                        .or_default()
                        .push(row);
                }
            }
        }
        let legacy_path = Self::legacy_gpui_path();
        if let Ok(raw) = std::fs::read_to_string(&legacy_path)
            && let Ok(old) = serde_json::from_str::<Self>(&raw)
        {
            let mut migrated_books: HashSet<String> = HashSet::new();
            for (bid, list) in old.bookmarks {
                let target = store.bookmarks.entry(bid.clone()).or_default();
                for it in list {
                    if !target
                        .iter()
                        .any(|x| x.chapter == it.chapter && x.excerpt == it.excerpt)
                    {
                        target.push(it);
                        migrated_books.insert(bid.clone());
                    }
                }
            }
            for (bid, list) in old.passages {
                let target = store.passages.entry(bid.clone()).or_default();
                for it in list {
                    if !target
                        .iter()
                        .any(|x| x.chapter == it.chapter && x.excerpt == it.excerpt)
                    {
                        target.push(it);
                        migrated_books.insert(bid.clone());
                    }
                }
            }
            for bid in migrated_books {
                store.save_book(&bid);
            }
            // Rename legacy file after one-time migration so deleted items never resurrect on restart.
            let migrated_path = legacy_path.with_extension("json.migrated");
            let _ = std::fs::rename(&legacy_path, &migrated_path);
        }
        store
    }

    fn to_lan_bookmark(b: &SavedItem) -> LanSavedItem {
        LanSavedItem {
            id: if b.id.is_empty() {
                format!("bm-{}-{}", b.chapter, b.created)
            } else {
                b.id.clone()
            },
            spine: b.chapter as u32,
            start: b.start,
            end: b.end,
            passage: None,
            note: b.note.clone(),
            updated_at: if b.updated_at > 0 {
                b.updated_at
            } else {
                b.created.saturating_mul(1000)
            },
        }
    }

    fn to_lan_passage(p: &SavedItem) -> LanSavedItem {
        LanSavedItem {
            id: if p.id.is_empty() {
                format!("ps-{}-{}", p.chapter, p.created)
            } else {
                p.id.clone()
            },
            spine: p.chapter as u32,
            start: p.start,
            end: p.end,
            passage: Some(p.excerpt.clone()),
            note: p.note.clone(),
            updated_at: if p.updated_at > 0 {
                p.updated_at
            } else {
                p.created.saturating_mul(1000)
            },
        }
    }

    pub fn save_book(&self, book_id: &str) {
        let mut combined: Vec<LanSavedItem> = Vec::new();
        if let Some(bms) = self.bookmarks.get(book_id) {
            for b in bms {
                combined.push(Self::to_lan_bookmark(b));
            }
        }
        if let Some(ps) = self.passages.get(book_id) {
            for p in ps {
                combined.push(Self::to_lan_passage(p));
            }
        }
        if hanstat_sync::lan::is_book_id(book_id) {
            let _ = hanstat::android_lan_core::saved::write_book(book_id, &combined);
        } else {
            let path = Self::book_path(book_id);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(bytes) = serde_json::to_vec(&combined) {
                let _ = hanstat::saver::write(&path, bytes);
            }
        }
    }

    pub fn is_bookmarked(&self, book_id: &str, chapter: usize) -> bool {
        self.bookmarks
            .get(book_id)
            .is_some_and(|v| v.iter().any(|b| b.chapter == chapter))
    }

    #[allow(dead_code)]
    pub fn toggle_bookmark(
        &mut self,
        book_id: &str,
        chapter: usize,
        label: String,
        excerpt: String,
    ) -> bool {
        self.toggle_bookmark_at(book_id, chapter, 0, label, excerpt)
    }

    pub fn toggle_bookmark_at(
        &mut self,
        book_id: &str,
        chapter: usize,
        offset: u32,
        label: String,
        excerpt: String,
    ) -> bool {
        let list = self.bookmarks.entry(book_id.to_owned()).or_default();
        if let Some(pos) = list
            .iter()
            .position(|b| b.chapter == chapter && b.start.abs_diff(offset) <= 64)
        {
            let removed = list.remove(pos);
            let lan_item = Self::to_lan_bookmark(&removed);
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                ts.record_saved_item_deleted_item(book_id, &lan_item, now_ms);
            });
            self.save_book(book_id);
            false
        } else {
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let now = now_ms / 1000;
            list.push(SavedItem {
                id: format!("bm-{chapter}-{now_ms}"),
                chapter,
                start: offset,
                end: offset,
                chapter_label: label,
                excerpt,
                note: String::new(),
                created: now,
                updated_at: now_ms,
            });
            self.save_book(book_id);
            true
        }
    }

    pub fn update_note(&mut self, book_id: &str, item_id: &str, note: String) -> bool {
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let trimmed = note.trim().to_owned();
        if let Some(list) = self.bookmarks.get_mut(book_id)
            && let Some(item) = list.iter_mut().find(|b| b.id == item_id)
        {
            item.note = trimmed;
            item.updated_at = now_ms;
            self.save_book(book_id);
            return true;
        }
        if let Some(list) = self.passages.get_mut(book_id)
            && let Some(item) = list.iter_mut().find(|p| p.id == item_id)
        {
            item.note = trimmed;
            item.updated_at = now_ms;
            self.save_book(book_id);
            return true;
        }
        false
    }

    pub fn find_item(&self, book_id: &str, item_id: &str) -> Option<&SavedItem> {
        self.bookmarks
            .get(book_id)
            .and_then(|l| l.iter().find(|b| b.id == item_id))
            .or_else(|| {
                self.passages
                    .get(book_id)
                    .and_then(|l| l.iter().find(|p| p.id == item_id))
            })
    }

    pub fn remove_passage_by_id(&mut self, book_id: &str, item_id: &str) -> bool {
        if let Some(list) = self.passages.get_mut(book_id)
            && let Some(pos) = list.iter().position(|p| p.id == item_id)
        {
            let removed = list.remove(pos);
            let lan_item = Self::to_lan_passage(&removed);
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                ts.record_saved_item_deleted_item(book_id, &lan_item, now_ms);
            });
            self.save_book(book_id);
            return true;
        }
        false
    }

    /// Return `(item_id, byte_range_in_para)` for all saved passages falling inside `para_idx` of `chapter`.
    pub fn saved_passage_byte_ranges_for_para(
        &self,
        book_id: &str,
        chapter: usize,
        ch_view: &crate::store::ChapterView,
        para_idx: usize,
    ) -> Vec<(String, Range<usize>)> {
        let Some(list) = self.passages.get(book_id) else {
            return Vec::new();
        };
        let Some(para_text) = ch_view.paragraphs.get(para_idx) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let para_u16_start = ch_view.utf16_for_para_byte(para_idx, 0);
        let para_u16_end = para_u16_start.saturating_add(para_text.encode_utf16().count() as u32);
        for ps in list {
            if ps.chapter != chapter {
                continue;
            }
            let (start, end) = match ps.end > ps.start {
                true => ch_view.passage_range(ps.start, ps.end, &ps.excerpt),
                false => (ps.start, ps.end),
            };
            if end > start && end > para_u16_start && start < para_u16_end {
                let s_u16 = start.max(para_u16_start) - para_u16_start;
                let e_u16 = end.min(para_u16_end) - para_u16_start;
                let (mut sb, mut eb) = (0usize, para_text.len());
                let mut acc = 0u32;
                let mut found_s = false;
                for (bi, ch) in para_text.char_indices() {
                    if !found_s && acc >= s_u16 {
                        sb = bi;
                        found_s = true;
                    }
                    if acc >= e_u16 {
                        eb = bi;
                        break;
                    }
                    acc += ch.len_utf16() as u32;
                }
                if sb < eb {
                    out.push((ps.id.clone(), sb..eb));
                    continue;
                }
            }
            // Fallback for passages saved without exact UTF-16 offsets: match excerpt substring.
            let ex = ps.excerpt.trim();
            if ps.end <= ps.start
                && !ex.is_empty()
                && let Some(pos) = para_text.find(ex)
            {
                out.push((ps.id.clone(), pos..pos + ex.len()));
            }
        }
        out
    }

    #[allow(dead_code)]
    pub fn add_passage(&mut self, book_id: &str, chapter: usize, label: String, excerpt: String) {
        self.add_passage_with_offsets(book_id, chapter, 0, 0, label, excerpt);
    }

    pub fn add_passage_with_offsets(
        &mut self,
        book_id: &str,
        chapter: usize,
        start: u32,
        end: u32,
        label: String,
        excerpt: String,
    ) {
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let now = now_ms / 1000;
        let list = self.passages.entry(book_id.to_owned()).or_default();
        list.insert(
            0,
            SavedItem {
                id: format!("ps-{chapter}-{now_ms}"),
                chapter,
                start,
                end: end.max(start),
                chapter_label: label,
                excerpt,
                note: String::new(),
                created: now,
                updated_at: now_ms,
            },
        );
        self.save_book(book_id);
    }

    /// Remove a saved passage by index (legacy helper kept for callers/tests).
    #[allow(dead_code)]
    pub fn remove_passage(&mut self, book_id: &str, idx: usize) {
        if let Some(list) = self.passages.get_mut(book_id)
            && idx < list.len()
        {
            let removed = list.remove(idx);
            let lan_item = Self::to_lan_passage(&removed);
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                ts.record_saved_item_deleted_item(book_id, &lan_item, now_ms);
            });
            self.save_book(book_id);
        }
    }

    pub fn remove_bookmark_by_id(&mut self, book_id: &str, item_id: &str) -> bool {
        if let Some(list) = self.bookmarks.get_mut(book_id)
            && let Some(pos) = list.iter().position(|b| b.id == item_id)
        {
            let removed = list.remove(pos);
            let lan_item = Self::to_lan_bookmark(&removed);
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                ts.record_saved_item_deleted_item(book_id, &lan_item, now_ms);
            });
            self.save_book(book_id);
            return true;
        }
        false
    }
}

/// One in-book `Ctrl+F` search hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub chapter: usize,
    pub chapter_label: String,
    pub para_idx: usize,
    /// Exact UTF-8 byte range of the matched text inside `chapter.paragraphs[para_idx]`.
    pub byte_range: Range<usize>,
    /// Context snippet surrounding the match.
    pub snippet: String,
    /// Exact UTF-8 byte range of the matched substring inside `snippet`.
    pub snippet_match_range: Range<usize>,
}

/// Search across all chapters of `book` using Traditional↔Simplified folded matching.
#[allow(dead_code)]
pub fn search_book(book: &OpenBook, query: &str) -> Vec<SearchHit> {
    search_chapters(&book.chapters, query)
}

/// Merge sorted/unsorted byte ranges into sorted, non-overlapping ranges
/// (delegates to shared `hanstat_reading_core::search::merge_ranges`).
fn merge_search_ranges(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    hanstat_reading_core::search::merge_ranges(ranges)
}

/// Cached query lemma keys so rendering a page of Japanese paragraphs does not
/// re-tokenize the Ctrl+F query on every paragraph.
fn cached_ja_query_keys(query: &str) -> Vec<String> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    thread_local! {
        static LAST: std::cell::RefCell<(String, Vec<String>)> =
            const { std::cell::RefCell::new((String::new(), Vec::new())) };
    }
    LAST.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.0 == query {
            return guard.1.clone();
        }
        let keys = hanstat::japanese::shared_any()
            .map(|an| hanstat::japanese::query_lemma_keys(&an, query))
            .unwrap_or_default();
        guard.0 = query.to_owned();
        guard.1 = keys.clone();
        keys
    })
}

/// Find all UTF-8 byte ranges inside `text` matching a pre-normalized query `norm_q`
/// (Traditional↔Simplified folded, case- and whitespace-insensitive).
pub fn find_search_byte_ranges(text: &str, norm_q: &[char]) -> Vec<Range<usize>> {
    if norm_q.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut chars = Vec::with_capacity(text.len() / 2);
    let mut char_bytes = Vec::with_capacity(text.len() / 2 + 1);
    for (bi, ch) in text.char_indices() {
        chars.push(ch);
        char_bytes.push(bi);
    }
    char_bytes.push(text.len());
    find(&chars, norm_q, usize::MAX)
        .into_iter()
        .filter_map(|r| {
            let s = *char_bytes.get(r.start as usize)?;
            let e = *char_bytes.get(r.end as usize)?;
            (s < e).then_some(s..e)
        })
        .collect()
}

/// Like [`find_search_byte_ranges`], plus Sudachi lemma matching for Japanese
/// books (`食べる` highlights `食べた`, `食べていた`, etc.).
pub fn find_search_byte_ranges_for_lang(
    text: &str,
    raw_query: &str,
    norm_q: &[char],
    lang: Lang,
) -> Vec<Range<usize>> {
    let mut ranges = find_search_byte_ranges(text, norm_q);
    if lang.is_ja() && !text.is_empty() && !raw_query.trim().is_empty() {
        let keys = cached_ja_query_keys(raw_query);
        if !keys.is_empty()
            && let Some(tokens) = hanstat::japanese::tokens_cached(text)
        {
            let lemma = hanstat::japanese::find_lemma_ranges_in_tokens(&tokens, &keys);
            if !lemma.is_empty() {
                ranges.extend(lemma);
                return merge_search_ranges(ranges);
            }
        }
    } else if lang.is_latin() && !text.is_empty() && !raw_query.trim().is_empty() {
        let lemma = hanstat_reading_core::search::find_european_lemma_ranges(lang, text, raw_query);
        if !lemma.is_empty() {
            ranges.extend(lemma);
            return merge_search_ranges(ranges);
        }
    }
    ranges
}

/// Search across a slice of chapters without an artificial hit cap
/// (safe to run off the UI thread with `Arc<Vec<ChapterView>>`).
pub fn search_chapters(chapters: &[crate::store::ChapterView], query: &str) -> Vec<SearchHit> {
    search_chapters_for_lang(chapters, query, Lang::Zh)
}

/// Search across chapters with language-aware matching: Traditional↔Simplified
/// folded substring search for all languages, plus Sudachi lemma matching for
/// Japanese books (`食べる` finds `食べた`, `食べていた`).
pub fn search_chapters_for_lang(
    chapters: &[crate::store::ChapterView],
    query: &str,
    lang: Lang,
) -> Vec<SearchHit> {
    let q = norm_query(query);
    if q.is_empty() {
        return Vec::new();
    }
    let ja_analyzer = if lang.is_ja() {
        hanstat::japanese::shared_any()
    } else {
        None
    };
    let ja_keys = ja_analyzer
        .as_ref()
        .map(|an| hanstat::japanese::query_lemma_keys(an, query))
        .unwrap_or_default();

    let mut hits = Vec::new();
    let mut chars: Vec<char> = Vec::new();
    let mut char_bytes: Vec<usize> = Vec::new();
    for (ci, ch) in chapters.iter().enumerate() {
        let ja_tokens: Option<Vec<Result<Vec<hanstat::japanese::Token>, String>>> = if let Some(an) =
            &ja_analyzer
            && !ja_keys.is_empty()
        {
            let paras: Vec<&str> = ch.paragraphs.iter().map(String::as_str).collect();
            Some(an.tokens_many(&paras))
        } else {
            None
        };
        for (pi, para) in ch.paragraphs.iter().enumerate() {
            if para.is_empty() {
                continue;
            }
            chars.clear();
            char_bytes.clear();
            for (bi, c) in para.char_indices() {
                chars.push(c);
                char_bytes.push(bi);
            }
            char_bytes.push(para.len());
            let mut byte_ranges: Vec<Range<usize>> = find(&chars, &q, usize::MAX)
                .into_iter()
                .filter_map(|r| {
                    let s = *char_bytes.get(r.start as usize)?;
                    let e = *char_bytes.get(r.end as usize)?;
                    (s < e).then_some(s..e)
                })
                .collect();
            if let Some(toks) = ja_tokens
                .as_ref()
                .and_then(|v| v.get(pi))
                .and_then(|r| r.as_ref().ok())
            {
                let lemma = hanstat::japanese::find_lemma_ranges_in_tokens(toks, &ja_keys);
                if !lemma.is_empty() {
                    byte_ranges.extend(lemma);
                    byte_ranges = merge_search_ranges(byte_ranges);
                }
            } else if lang.is_latin() {
                let lemma =
                    hanstat_reading_core::search::find_european_lemma_ranges(lang, para, query);
                if !lemma.is_empty() {
                    byte_ranges.extend(lemma);
                    byte_ranges = merge_search_ranges(byte_ranges);
                }
            }
            for br in byte_ranges {
                let Ok(rs) = char_bytes.binary_search(&br.start) else {
                    continue;
                };
                let Ok(re) = char_bytes.binary_search(&br.end) else {
                    continue;
                };
                if rs >= re {
                    continue;
                }
                let snip = hanstat_reading_core::search::build_snippet(&chars, rs..re, 14, 28);
                hits.push(SearchHit {
                    chapter: ci,
                    chapter_label: ch.label.clone(),
                    para_idx: pi,
                    byte_range: br,
                    snippet: snip.text,
                    snippet_match_range: snip.match_utf8,
                });
            }
        }
    }
    hits
}

/// One word-status underline/mark inside a rendered paragraph.
#[derive(Clone, Debug)]
pub struct WordMark {
    pub byte_range: Range<usize>,
    pub status: Status,
}

/// The part of `range` in `start..start + len`, counted from `start`.
pub fn range_in_slice(range: &Range<usize>, start: usize, len: usize) -> Option<Range<usize>> {
    let s = range.start.max(start);
    let e = range.end.min(start + len);
    (s < e).then(|| s - start..e - start)
}

/// The marks of a whole text in `start..start + len`, counted from `start`: a word cut by the end
/// of a page keeps its mark on both.
pub fn marks_in_slice(
    marks: std::sync::Arc<Vec<WordMark>>,
    start: usize,
    len: usize,
) -> std::sync::Arc<Vec<WordMark>> {
    if start == 0 && marks.last().is_none_or(|m| m.byte_range.end <= len) {
        return marks;
    }
    let from = marks.partition_point(|m| m.byte_range.end <= start);
    let on_page = marks[from..]
        .iter()
        .map_while(|m| {
            Some(WordMark {
                byte_range: range_in_slice(&m.byte_range, start, len)?,
                status: m.status,
            })
        })
        .collect();
    std::sync::Arc::new(on_page)
}

static READER_JIEBA_WARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static KIWI_WARM_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static ACTIVE_CHINESE_CUTTER: RwLock<Option<Arc<reader_words::ChineseCutter>>> = RwLock::new(None);

/// Signal the desktop app to warm Kiwi in the background (coalesced; called
/// from non-blocking UI paths when Kiwi is cached on disk but not resident).
pub fn request_kiwi_warm() {
    KIWI_WARM_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
}

/// Consume a pending background Kiwi warm-up request, if any.
pub fn take_kiwi_warm_request() -> bool {
    KIWI_WARM_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// Build a book-accurate [`reader_words::ChineseCutter`] off the UI thread
/// (LTP when cached and preferred, else Jieba; never downloads on the UI path).
pub fn build_chinese_cutter_for_book(
    prof_path: &std::path::Path,
    user_names: &[String],
    preferred_kind: hanstat::segment::SegmenterKind,
) -> Option<Arc<reader_words::ChineseCutter>> {
    let profile = hanstat::profile::Profile::load(prof_path);
    let variant = match profile.as_ref().map(|p| p.variant.as_str()) {
        Some("Traditional") => hanstat::script::Variant::Traditional,
        _ => hanstat::script::Variant::Simplified,
    };
    build_chinese_cutter(profile.as_ref(), variant, user_names, preferred_kind)
}

/// [`build_chinese_cutter_for_book`] for text that may have no analysis.
pub fn build_chinese_cutter(
    profile: Option<&hanstat::profile::Profile>,
    variant: hanstat::script::Variant,
    user_names: &[String],
    preferred_kind: hanstat::segment::SegmenterKind,
) -> Option<Arc<reader_words::ChineseCutter>> {
    let use_ltp = !matches!(preferred_kind, hanstat::segment::SegmenterKind::Jieba)
        && hanstat::models::LTP.is_cached()
        && hanstat::segment::load_ltp_file(&hanstat::models::LTP.dir().join("cws_model.bin"))
            .is_ok();
    let kind = if use_ltp {
        hanstat::segment::SegmenterKind::Ltp
    } else {
        hanstat::segment::SegmenterKind::Jieba
    };
    let words = profile.map(|p| p.words.as_slice());
    let p_names = profile.map_or(&[][..], |p| p.names.as_slice());
    reader_words::ChineseCutter::new(kind, user_names, &[], words, p_names, variant)
        .ok()
        .map(Arc::new)
}

/// Install (or clear) the open Chinese book's [`reader_words::ChineseCutter`]
/// and invalidate cached paragraph word marks.
pub fn set_active_chinese_cutter(cutter: Option<Arc<reader_words::ChineseCutter>>) {
    if let Ok(mut guard) = ACTIVE_CHINESE_CUTTER.write() {
        *guard = cutter;
    }
    invalidate_word_mark_cache();
}

#[allow(clippy::too_many_arguments)]
pub fn history_span(
    book: &str,
    lang: Lang,
    session: &str,
    chapter: usize,
    paragraph: usize,
    start: usize,
    text: &str,
    duration: f64,
) {
    use hanstat::progress_history as history;
    if !history::DETAIL.load(std::sync::atomic::Ordering::Relaxed) || text.is_empty() {
        return;
    }
    let text = text.to_owned();
    let cutter = active_chinese_cutter();
    let input = serde_json::json!({"op":"event","kind":"span","clock":history::stamp(),"lang":lang.tag(),"book":book,"session":session,
 "extra":{"chapter":chapter,"paragraph":paragraph,"start":start,"units":count_counted_chars(&text,lang),"duration":(duration*1000.) as u32,"reason":if duration>0.{"audio"}else{"read"}}});
    history::enqueue(move || {
        let mut db = hanstat_progress::history::Store::open(&history::path())?;
        let ja = lang.is_ja().then(hanstat::japanese::shared_any).flatten();
        let ko = lang
            .is_ko()
            .then(hanstat::korean::Analyzer::shared_any)
            .flatten();
        db.span(input, &text, |t| {
            hanstat_analysis::encounters::words(t, lang, cutter.as_deref(), ja.as_deref(), |t| {
                ko.as_deref()?.analyze(t).ok()
            })
        })
    })
}

fn active_chinese_cutter() -> Option<Arc<reader_words::ChineseCutter>> {
    ACTIVE_CHINESE_CUTTER.read().ok().and_then(|g| g.clone())
}

/// Pre-warm the shared Jieba dictionary on a background thread so the user's
/// first Chinese hover/page never stalls the UI. Kiwi (~530–640 MB) and
/// Sudachi are warmed lazily when a Korean or Japanese book is opened.
pub fn prewarm_reader_jieba() {
    reader_words::prewarm_jieba();
    READER_JIEBA_WARM.store(true, std::sync::atomic::Ordering::Release);
}

/// The character length of the segmented book word starting at `byte_start` in `para`, and
/// a Korean word's dictionary form. (0 if `byte_start` is not at the start of a real word). Used to offer unlisted/custom
/// entries when a word in the book is not present in any installed dictionary.
pub fn segmented_word_at(
    para: &str,
    byte_start: usize,
    lang: hanstat_reading_core::lang::Lang,
) -> (usize, Option<String>) {
    let cutter = lang.is_zh().then(active_chinese_cutter).flatten();
    segmented_word_with(para, byte_start, lang, cutter.as_deref())
}

/// [`segmented_word_at`] for text outside the open book.
pub fn segmented_word_with(
    para: &str,
    byte_start: usize,
    lang: hanstat_reading_core::lang::Lang,
    cutter: Option<&reader_words::ChineseCutter>,
) -> (usize, Option<String>) {
    if lang.is_ko()
        && let Some(slice) = para.get(byte_start..)
        && slice.starts_with(|c| hanstat::korean::is_syllable(c) || hanstat::chars::is_han(c))
    {
        if let Some(kiwi) = hanstat::korean::Analyzer::try_loaded() {
            if let Ok(tokens) = kiwi.analyze(para)
                && let Some((i, lemma)) = tokens
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.bytes.start == byte_start)
                    .find_map(|(i, t)| Some((i, t.lemma()?)))
                && let Some(word) = para.get(byte_start..hanstat::korean::inflected_end(&tokens, i))
            {
                return (word.chars().count(), Some(lemma));
            }
        } else if hanstat::models::KIWI.is_some_and(|m| m.is_cached()) {
            request_kiwi_warm();
        }
    }
    (segmented_word_len_at(para, byte_start, lang, cutter), None)
}

fn segmented_word_len_at(
    para: &str,
    byte_start: usize,
    lang: hanstat_reading_core::lang::Lang,
    cutter: Option<&reader_words::ChineseCutter>,
) -> usize {
    if lang.is_ja() || lang.is_latin() {
        return 0;
    }
    let Some(slice) = para.get(byte_start..) else {
        return 0;
    };
    let Some(first) = slice.chars().next() else {
        return 0;
    };
    if lang.is_ko() {
        let is_w = |c: char| hanstat::korean::is_syllable(c) || hanstat::chars::is_han(c);
        if !is_w(first) {
            return 0;
        }
        // Only treat as a whole book word when at the start of a Hangul/Hanja run.
        if para[..byte_start].chars().next_back().is_some_and(is_w) {
            return 0;
        }
        return slice.chars().take_while(|&c| is_w(c)).count();
    }
    if !hanstat::chars::is_han(first) {
        return 0;
    }
    if let Some(cutter) = cutter
        && let Some(w) = cutter.word_around(para, byte_start)
        && w.start == byte_start
    {
        return w.word.chars().count();
    }
    // Never block the UI thread waiting for startup Jieba initialization.
    if READER_JIEBA_WARM.load(std::sync::atomic::Ordering::Acquire) {
        return reader_words::chinese_jieba_word_len_at(para, byte_start);
    }
    1
}

/// The [`hanstat::known::Settings::match_word_forms`] switch, wherever it is shown.
pub const WORD_FORMS_LABEL: &str = "Count every form of a known word as known";
pub const WORD_FORMS_HELP: &str = "Conjugations and other forms of a word you know are not underlined (먹었다 with 먹다, went with go). Turn off to mark each form on its own. Library counts always go by dictionary forms.";

type MarkCacheKey = (u64, usize, u8, u8, usize, usize, bool);
const MARK_CACHE_CAP: usize = 1024;

type FuriganaCacheKey = (u64, usize, u8, usize, usize);

struct MarkLruCache {
    clock: u64,
    entries: HashMap<MarkCacheKey, (u64, std::sync::Arc<Vec<WordMark>>)>,
}

struct FuriganaLruCache {
    clock: u64,
    entries: HashMap<FuriganaCacheKey, (u64, std::sync::Arc<Vec<crate::store::RubySpan>>)>,
}

impl FuriganaLruCache {
    fn new() -> Self {
        Self {
            clock: 0,
            entries: HashMap::with_capacity(256),
        }
    }

    fn get(
        &mut self,
        key: &FuriganaCacheKey,
    ) -> Option<std::sync::Arc<Vec<crate::store::RubySpan>>> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.0 = tick;
        Some(std::sync::Arc::clone(&entry.1))
    }

    fn insert(&mut self, key: FuriganaCacheKey, val: std::sync::Arc<Vec<crate::store::RubySpan>>) {
        if self.entries.len() >= MARK_CACHE_CAP && !self.entries.contains_key(&key) {
            let mut ticks: Vec<u64> = self.entries.values().map(|(t, _)| *t).collect();
            let evict_idx = ticks.len() / 4;
            let (_, cutoff, _) = ticks.select_nth_unstable(evict_idx);
            let cutoff = *cutoff;
            self.entries.retain(|_, (t, _)| *t > cutoff);
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, (self.clock, val));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

impl MarkLruCache {
    fn new() -> Self {
        Self {
            clock: 0,
            entries: HashMap::with_capacity(256),
        }
    }

    fn get(&mut self, key: &MarkCacheKey) -> Option<std::sync::Arc<Vec<WordMark>>> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.0 = tick;
        Some(std::sync::Arc::clone(&entry.1))
    }

    fn insert(&mut self, key: MarkCacheKey, val: std::sync::Arc<Vec<WordMark>>) {
        if self.entries.len() >= MARK_CACHE_CAP && !self.entries.contains_key(&key) {
            let mut ticks: Vec<u64> = self.entries.values().map(|(t, _)| *t).collect();
            let evict_idx = ticks.len() / 4;
            let (_, cutoff, _) = ticks.select_nth_unstable(evict_idx);
            let cutoff = *cutoff;
            self.entries.retain(|_, (t, _)| *t > cutoff);
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, (self.clock, val));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

thread_local! {
    static MARK_CACHE: std::cell::RefCell<MarkLruCache> =
        std::cell::RefCell::new(MarkLruCache::new());
    static FURIGANA_CACHE: std::cell::RefCell<FuriganaLruCache> =
        std::cell::RefCell::new(FuriganaLruCache::new());
}

static WORD_MARK_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn word_mark_cache_rev() -> u64 {
    WORD_MARK_REV.load(std::sync::atomic::Ordering::Relaxed)
}

/// Clear the cached per-paragraph word marks and generated furigana (called
/// when known words or user names change).
pub fn invalidate_word_mark_cache() {
    WORD_MARK_REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    MARK_CACHE.with(|c| c.borrow_mut().clear());
    FURIGANA_CACHE.with(|c| c.borrow_mut().clear());
}

/// Compute merged book + generated furigana spans for a paragraph (`Lang::Ja`).
/// Book ruby always wins over overlapping generated spans. Layout is never
/// changed; generated spans carry `generated: true` for secondary-ink painting.
pub fn compute_para_ruby(
    para_text: &str,
    book_ruby: &[crate::store::RubySpan],
    knowledge: Option<&Knowledge>,
    mode: FuriganaMode,
    lang: Lang,
) -> std::sync::Arc<Vec<crate::store::RubySpan>> {
    use std::hash::{Hash, Hasher};

    if !lang.is_ja() || mode == FuriganaMode::Off || para_text.is_empty() {
        return std::sync::Arc::new(book_ruby.to_vec());
    }

    let mode_u8 = match mode {
        FuriganaMode::Off => 0u8,
        FuriganaMode::UnknownOnly => 1,
        FuriganaMode::AllKanji => 2,
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    para_text.hash(&mut h);
    let known_len = knowledge.map_or(0, |k| k.words.len());
    let key = (
        h.finish(),
        para_text.len(),
        mode_u8,
        book_ruby.len(),
        known_len,
    );

    if let Some(hit) = FURIGANA_CACHE.with(|c| c.borrow_mut().get(&key)) {
        return hit;
    }

    let Some(tokens) = hanstat::japanese::tokens_cached(para_text) else {
        return std::sync::Arc::new(book_ruby.to_vec());
    };
    let empty_knowledge = Knowledge::empty(false);
    let k = knowledge.unwrap_or(&empty_knowledge);
    let book_ranges: Vec<Range<usize>> = book_ruby.iter().map(|r| r.bytes.clone()).collect();
    let generated = hanstat::japanese::generate_furigana(&tokens, k, mode, &book_ranges);
    let mut merged = Vec::with_capacity(book_ruby.len() + generated.len());
    merged.extend(book_ruby.iter().cloned());
    merged.extend(generated.into_iter().map(|g| crate::store::RubySpan {
        bytes: g.bytes,
        text: g.reading,
        generated: true,
    }));
    merged.sort_by_key(|r| r.bytes.start);
    let arc_out = std::sync::Arc::new(merged);
    FURIGANA_CACHE.with(|c| {
        c.borrow_mut().insert(key, std::sync::Arc::clone(&arc_out));
    });
    arc_out
}

/// Compute word-status highlights for `rendered_text` using the shared reader
/// word highlighter (`hanstat_analysis::reader_words`): Traditional-folding
/// Jieba + 4-token compound joining for Chinese, Kiwi dictionary lemmas
/// (`먹었다 → 먹다`, `학교에서 → 학교`) when cached for Korean (falling back to
/// particle-stripped runs otherwise), and skipping user-dictionary names.
/// `match_forms`: every form of a known word is known ([`hanstat::known::Settings::match_word_forms`]).
/// Cached per paragraph in thread-local LRU storage for instant 120 FPS rendering.
pub fn compute_word_marks(
    rendered_text: &str,
    knowledge: &Knowledge,
    user_names: &HashSet<String>,
    mode: WordHighlightMode,
    lang: Lang,
    match_forms: bool,
) -> std::sync::Arc<Vec<WordMark>> {
    use std::hash::{Hash, Hasher};

    static EMPTY_MARKS: OnceLock<std::sync::Arc<Vec<WordMark>>> = OnceLock::new();
    if mode == WordHighlightMode::Off || rendered_text.is_empty() {
        return std::sync::Arc::clone(EMPTY_MARKS.get_or_init(|| std::sync::Arc::new(Vec::new())));
    }

    let mode_u8 = match mode {
        WordHighlightMode::Off => 0u8,
        WordHighlightMode::UnknownOnly => 1,
        WordHighlightMode::ByAnkiStatus => 2,
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rendered_text.hash(&mut h);
    let key = (
        h.finish(),
        rendered_text.len(),
        mode_u8,
        lang as u8,
        knowledge.words.len(),
        user_names.len(),
        match_forms,
    );

    if let Some(hit) = MARK_CACHE.with(|c| c.borrow_mut().get(&key)) {
        return hit;
    }

    let cutter = lang.is_zh().then(active_chinese_cutter).flatten();
    let ko = if lang.is_ko() {
        let loaded = hanstat::korean::Analyzer::try_loaded();
        if loaded.is_none() && hanstat::models::KIWI.is_some_and(|m| m.is_cached()) {
            request_kiwi_warm();
        }
        loaded
    } else {
        None
    };
    let Some(marks) = word_marks(
        rendered_text,
        knowledge,
        user_names,
        mode,
        lang,
        match_forms,
        cutter.as_deref(),
        ko.as_deref(),
    ) else {
        return std::sync::Arc::clone(EMPTY_MARKS.get_or_init(|| std::sync::Arc::new(Vec::new())));
    };
    let arc_out = std::sync::Arc::new(marks);
    MARK_CACHE.with(|c| {
        c.borrow_mut().insert(key, std::sync::Arc::clone(&arc_out));
    });
    arc_out
}

/// [`compute_word_marks`] without its cache, for any thread. `None` while
/// Japanese cannot be cut into words.
#[allow(clippy::too_many_arguments)]
pub fn word_marks(
    rendered_text: &str,
    knowledge: &Knowledge,
    user_names: &HashSet<String>,
    mode: WordHighlightMode,
    lang: Lang,
    match_forms: bool,
    cutter: Option<&reader_words::ChineseCutter>,
    ko: Option<&hanstat::korean::Analyzer>,
) -> Option<Vec<WordMark>> {
    let should_show = |status: Status| -> bool {
        match mode {
            WordHighlightMode::Off => false,
            WordHighlightMode::UnknownOnly => !status.is_known(),
            // Which of them are drawn is up to `highlight_status_visible`.
            WordHighlightMode::ByAnkiStatus => status != Status::Listed,
        }
    };

    let names = Names::new(
        user_names.iter().map(String::as_str),
        lang.is_zh() && knowledge.fold,
    );
    let marks = if lang.is_latin() {
        reader_words::highlight_european(
            lang,
            rendered_text,
            knowledge,
            &names,
            match_forms,
            should_show,
        )
    } else if lang.is_ja() {
        let tokens = hanstat::japanese::tokens_cached(rendered_text)?;
        let units = hanstat::japanese::mode_b_units(&tokens);
        reader_words::highlight_japanese_units(&units, knowledge, &names, match_forms, should_show)
    } else if lang.is_ko() {
        if let Some(kiwi) = ko
            && let Ok(morphemes) = kiwi.analyze(rendered_text)
        {
            let mut m = Vec::new();
            reader_words::highlight_korean_morphemes(
                rendered_text,
                0,
                &morphemes,
                knowledge,
                &names,
                match_forms,
                should_show,
                &mut m,
            );
            m
        } else {
            reader_words::highlight_korean_fallback(
                rendered_text,
                knowledge,
                &names,
                true,
                match_forms,
                should_show,
            )
        }
    } else if let Some(cutter) = cutter {
        cutter.highlight(rendered_text, knowledge, &names, should_show)
    } else {
        reader_words::highlight_chinese_jieba(rendered_text, knowledge, &names, should_show)
    };

    Some(
        marks
            .into_iter()
            .map(|m| WordMark {
                byte_range: m.start..m.end,
                status: m.status,
            })
            .collect(),
    )
}

/// The words known at an earlier moment, for one book. Only the highlighting
/// uses it: marks, furigana and lookups follow today's vocabulary.
pub struct ReaderThen {
    pub book: String,
    pub day: String,
    pub knowledge: std::sync::Arc<Knowledge>,
}

/// Live reading timer for the current GPUI Reader session.
pub struct ReaderSessionTimer {
    pub active_secs: f64,
    pub chars_read: u64,
    pub listen_secs: f64,
    pub listen_chars: u64,
    pub audio_secs: f64,
    pub audio_chars: u64,
    pub last_tick: Instant,
    pub last_activity: Instant,
    /// Exact seconds ticked into `active_secs` since `last_activity`, so idle trimming
    /// only rewinds actual ticked time and never eats into earlier reading or menu/sleep gaps.
    pub idle_ticked_secs: f64,
    pub paused: bool,
    pub idle_paused: bool,
    pub last_counted: bool,
    pub last_taken_back_ms: u64,
    pub counted_pages: HashSet<(usize, usize)>,
    pub char_debt: u64,
    pub scroll_high_water: HashMap<usize, usize>,
    pub credited_finish: bool,
    /// Stable base session ID for periodic crash-safe upserts; spans crossing `day_start_hour`
    /// use `{session_id}-d{day}` per logical day.
    pub session_id: String,
    pub session_flushed_book_id: Option<String>,
    pub flushed_by_day: std::collections::BTreeMap<i32, hanstat::reading_stats::Day>,
    pub flushed_totals: hanstat::reading_stats::Day,
    pub last_flush_at: Instant,
    /// Unix timestamp (seconds) when active tracking began for this session.
    pub started_unix: Option<u64>,
    /// Book progress fraction (`0.0..=1.0`) captured when this session began.
    pub start_book_progress: Option<f32>,
}

fn next_gpui_session_id() -> String {
    static GPUI_SESSION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = GPUI_SESSION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("gpui-{now_ms}-{seq}")
}

impl ReaderSessionTimer {
    pub fn new() -> Self {
        let auto_start = hanstat::reading_stats::with(|st| st.settings.auto_start);
        let now = Instant::now();
        Self::new_at(now, auto_start)
    }

    pub fn new_at(now: Instant, auto_start: bool) -> Self {
        Self {
            active_secs: 0.0,
            chars_read: 0,
            listen_secs: 0.0,
            listen_chars: 0,
            audio_secs: 0.0,
            audio_chars: 0,
            last_tick: now,
            last_activity: now,
            idle_ticked_secs: 0.0,
            paused: !auto_start,
            idle_paused: false,
            last_counted: false,
            last_taken_back_ms: 0,
            counted_pages: HashSet::new(),
            char_debt: 0,
            scroll_high_water: HashMap::new(),
            credited_finish: false,
            session_id: next_gpui_session_id(),
            session_flushed_book_id: None,
            flushed_by_day: std::collections::BTreeMap::new(),
            flushed_totals: hanstat::reading_stats::Day::default(),
            last_flush_at: now,
            started_unix: None,
            start_book_progress: None,
        }
    }

    /// Active session ID for the current local study day, matching `session.rs::flush`
    /// (`{session_id}-d{day}` once a session crosses a day boundary).
    pub fn active_session_id(&self) -> String {
        let now = hanstat::reading_stats::now() as u64;
        let day =
            hanstat::reading_stats::with(|st| hanstat::reading_stats::day_of(now, &st.settings));
        match self.flushed_by_day.keys().next().copied() {
            Some(fd) if fd != day => format!("{}-d{day}", self.session_id),
            _ => self.session_id.clone(),
        }
    }

    pub fn reset(&mut self) {
        let auto_start = hanstat::reading_stats::with(|st| st.settings.auto_start);
        *self = Self::new_at(Instant::now(), auto_start);
    }

    /// End the current session and reset all counters with a fresh session ID, leaving tracking stopped.
    pub fn reset_paused(&mut self) {
        *self = Self::new_at(Instant::now(), false);
    }

    /// Record the session's wall-clock start timestamp and initial book progress once.
    pub fn ensure_started(&mut self, now_unix: u64, book_progress: Option<f32>) {
        if self.started_unix.is_none() {
            self.started_unix = Some(now_unix);
        }
        if self.start_book_progress.is_none() {
            self.start_book_progress = book_progress
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.0, 1.0));
        }
    }

    /// Clear current session counters while preserving the manual `paused` toggle.
    pub fn discard(&mut self) {
        let was_paused = self.paused;
        *self = Self::new_at(Instant::now(), !was_paused);
    }

    pub fn note_activity(&mut self) {
        self.note_activity_at(Instant::now());
    }

    pub fn note_activity_at(&mut self, now: Instant) {
        self.last_activity = now;
        self.idle_ticked_secs = 0.0;
        self.idle_paused = false;
    }

    /// Whether silent reading characters may be credited right now.
    pub fn can_count_chars(&self, tts_playing: bool) -> bool {
        !self.paused && !self.idle_paused && !tts_playing
    }

    pub fn add_chars(&mut self, chars: u64) {
        if chars == 0 || self.paused || self.idle_paused {
            return;
        }
        if self.char_debt >= chars {
            self.char_debt -= chars;
        } else {
            self.chars_read += chars - self.char_debt;
            self.char_debt = 0;
        }
    }

    pub fn subtract_chars(&mut self, chars: u64) {
        if chars == 0 || self.paused || self.idle_paused {
            return;
        }
        if self.chars_read >= chars {
            self.chars_read -= chars;
        } else {
            self.char_debt += chars - self.chars_read;
            self.chars_read = 0;
        }
    }

    /// Credit a page/slide once when stepping forward; returns true if newly credited.
    pub fn credit_page_once(
        &mut self,
        chapter: usize,
        page_idx: usize,
        chars: u64,
        tts_playing: bool,
    ) -> bool {
        if !self.can_count_chars(tts_playing) {
            return false;
        }
        if self.counted_pages.insert((chapter, page_idx)) {
            self.add_chars(chars);
            true
        } else {
            false
        }
    }

    /// Undo a previously credited page/slide when stepping backward within a chapter.
    pub fn uncredit_page(
        &mut self,
        chapter: usize,
        page_idx: usize,
        chars: u64,
        tts_playing: bool,
    ) {
        if !self.can_count_chars(tts_playing) {
            return;
        }
        if self.counted_pages.remove(&(chapter, page_idx)) {
            self.subtract_chars(chars);
        }
    }

    pub fn record_tts_sentence(&mut self, chars: u64, audio_secs_at_speed: f64) {
        if chars == 0 || !audio_secs_at_speed.is_finite() || audio_secs_at_speed <= 0.05 {
            return;
        }
        self.listen_chars += chars;
        self.audio_chars += chars;
        self.audio_secs += audio_secs_at_speed;
    }

    pub fn has_session_data(&self) -> bool {
        self.active_secs >= 1.0
            || self.chars_read > 0
            || self.listen_secs >= 1.0
            || self.listen_chars > 0
            || self.audio_chars > 0
    }

    pub fn current_day_totals(&self) -> hanstat::reading_stats::Day {
        hanstat::reading_stats::Day {
            read_secs: self.active_secs,
            read_chars: self.chars_read,
            listen_secs: self.listen_secs,
            listen_chars: self.listen_chars,
            audio_secs: self.audio_secs,
            audio_chars: self.audio_chars,
        }
    }

    /// Unflushed silent reading seconds (can be negative briefly after an idle trim, clamped at 0).
    pub fn unflushed_read_secs(&self) -> f64 {
        (self.active_secs - self.flushed_totals.read_secs).max(0.0)
    }

    pub fn unflushed_read_chars(&self) -> u64 {
        self.chars_read
            .saturating_sub(self.flushed_totals.read_chars)
    }

    pub fn tick(&mut self, menus_open: bool, peeking: bool, tts_playing: bool, idle_mins: u32) {
        self.tick_at(Instant::now(), menus_open, peeking, tts_playing, idle_mins);
    }

    pub fn tick_at(
        &mut self,
        now: Instant,
        menus_open: bool,
        peeking: bool,
        tts_playing: bool,
        idle_mins: u32,
    ) {
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        let since_activity = now
            .saturating_duration_since(self.last_activity)
            .as_secs_f64();
        let prev_active = self.active_secs;
        let prev_listen = self.listen_secs;
        let (reset_activity, trimmed) = hanstat_stats::stats::tick_option_a_secs(
            &mut self.active_secs,
            &mut self.listen_secs,
            &mut self.idle_ticked_secs,
            &mut self.idle_paused,
            dt,
            since_activity,
            menus_open || peeking || self.paused,
            tts_playing,
            idle_mins,
        );
        self.last_counted = self.active_secs > prev_active || self.listen_secs > prev_listen;
        self.last_taken_back_ms = if trimmed {
            ((prev_active - self.active_secs).max(0.0) * 1000.0).round() as u64
        } else {
            0
        };
        if reset_activity {
            self.last_activity = now;
        }
    }

    pub fn cpm(&self) -> Option<f64> {
        self.cpm_for(false)
    }

    pub fn cpm_for(&self, speed_audio: bool) -> Option<f64> {
        let (chars, secs) = if speed_audio {
            (
                self.chars_read + self.audio_chars,
                self.active_secs + self.audio_secs,
            )
        } else {
            (self.chars_read, self.active_secs)
        };
        if secs >= 15.0 && chars > 0 {
            Some(chars as f64 / (secs / 60.0))
        } else {
            None
        }
    }
}

/// Customizable Reader bottom-bar statistics (mirrors `src/reader/mod.rs::BottomBarSettings`,
/// stored inside `%LOCALAPPDATA%\hanstat\reader.json` under `"bottom_bar"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BottomBarConfig {
    pub page_number: bool,
    pub session_time: bool,
    pub session_chars: bool,
    pub session_speed: bool,
    pub chapter_time_left: bool,
    pub book_time_left: bool,
    pub chapter_chars: bool,
    pub book_chars: bool,
    pub chapter_percent: bool,
    pub book_percent: bool,
    pub goal_bar: bool,
}

impl Default for BottomBarConfig {
    fn default() -> Self {
        Self {
            page_number: true,
            session_time: true,
            session_chars: true,
            session_speed: true,
            chapter_time_left: true,
            book_time_left: true,
            chapter_chars: false,
            book_chars: false,
            chapter_percent: false,
            book_percent: false,
            goal_bar: true,
        }
    }
}

impl BottomBarConfig {
    pub fn has_any_text(&self) -> bool {
        self.page_number
            || self.session_time
            || self.session_chars
            || self.session_speed
            || self.chapter_time_left
            || self.book_time_left
            || self.chapter_chars
            || self.book_chars
            || self.chapter_percent
            || self.book_percent
    }

    #[allow(dead_code)]
    pub fn load() -> Self {
        ReaderPrefs::load().bottom_bar
    }
}

/// Per-book display overrides stored inside `reader.json` (synced / remembered per book ID).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookDisplayOverride {
    pub size: Option<f32>,
    pub line_spacing: Option<f32>,
    pub theme: Option<String>,
    pub vertical: Option<bool>,
}

impl BookDisplayOverride {
    pub fn is_empty(&self) -> bool {
        self.size.is_none()
            && self.line_spacing.is_none()
            && self.theme.is_none()
            && self.vertical.is_none()
    }
}

/// Persisted Quote Export dialog preferences in `reader.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedQuotePrefs {
    pub theme: String,
    pub direction: String,
    pub ratio: String,
    pub style: String,
    pub quote_font: Option<String>,
    pub title_font: Option<String>,
    /// A choice of the phones, passed on: here the author's field is emptied.
    pub show_author: Option<bool>,
    pub show_chapter: bool,
    pub show_date: bool,
    pub show_seal: bool,
}

impl Default for SavedQuotePrefs {
    fn default() -> Self {
        Self {
            theme: "follow".to_owned(),
            direction: "follow".to_owned(),
            ratio: "portrait".to_owned(),
            style: "classic".to_owned(),
            quote_font: None,
            title_font: None,
            show_author: None,
            show_chapter: true,
            show_date: true,
            show_seal: true,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Drop-in representation of `%LOCALAPPDATA%\hanstat\reader.json`.
/// Unknown fields (`tts`, `words`, `positions`, `quote_*`, etc.) are preserved
/// round-trip so existing users never lose any Reader setting.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderPrefs {
    pub serif: Option<String>,
    pub sans: Option<String>,
    pub kai: Option<String>,
    /// Separate Traditional Chinese (zh-Hant) font slots (fall back to `serif`/`sans`/`kai`).
    pub zh_hant_serif: Option<String>,
    pub zh_hant_sans: Option<String>,
    pub zh_hant_kai: Option<String>,
    pub ko_serif: Option<String>,
    pub ko_sans: Option<String>,
    pub ja_serif: Option<String>,
    pub ja_sans: Option<String>,
    pub ja_kai: Option<String>,
    pub latin_serif: Option<String>,
    pub latin_sans: Option<String>,
    /// Hyphenation mode for English/German/French books (`latinreq` §4.1).
    pub latin_hyphenation: hanstat_reading_core::typeset::HyphenationMode,
    /// Optical margin alignment / hanging punctuation for Latin books (CSS Text 4 §9.2.1).
    pub latin_optical_margins: bool,
    pub sans_default: bool,
    /// Normal body weight, remembered independently per canonical font family name.
    pub body_weights: std::collections::BTreeMap<String, u16>,
    pub size: f32,
    pub line_spacing: f32,
    pub paragraph_spacing: Option<f32>,
    /// Honor EPUB CSS `margin-top` / `reader_gap` paragraph spacing instead of fixed gap.
    pub use_book_paragraph_spacing: bool,
    /// Suppress positive first-line paragraph indents across all scripts.
    pub no_paragraph_indent: bool,
    /// Show `<ruby>` pronunciation guides (book ruby & generated furigana).
    #[serde(default = "default_true")]
    pub show_ruby: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    /// Where Korean lines break (KLREQ §7.1), as on Android.
    pub ko_breaks: hanstat_reading_core::typeset::KoBreaks,
    /// First-line indentation for Korean paragraphs (KLREQ §7.2), as on Android.
    pub ko_indent: hanstat_reading_core::typeset::KoIndent,
    pub margins: f32,
    /// Independent horizontal margin scale (`0.5..=2.0`; falls back to `margins`).
    pub margins_h: Option<f32>,
    /// Independent vertical margin scale (`0.5..=2.0`; falls back to `margins`).
    pub margins_v: Option<f32>,
    pub page_width: Option<f32>,
    pub page_height: Option<f32>,
    pub spread: bool,
    pub vertical: bool,
    /// Combine Visual Novel card presentation with vertical right-to-left CJK columns.
    pub vn_vertical: bool,
    pub mouse_wheel: bool,
    pub click_margins: bool,
    pub bottom_bar: BottomBarConfig,
    pub vn: crate::vn::VnSettings,
    pub theme: String,
    /// Follow the main app theme palette for Reader pages instead of a fixed theme ID.
    pub follow_app_theme: bool,
    /// Last applied global reader preset ID (device-local UI state for Modified detection).
    pub active_preset_id: Option<String>,
    /// Per-book display overrides (keyed by book ID).
    pub book_overrides: std::collections::BTreeMap<String, BookDisplayOverride>,
    /// Persisted Quote Export dialog options.
    pub quote_prefs: Option<SavedQuotePrefs>,
    /// Render reader word highlights as underlines instead of background tints.
    pub highlight_underline: bool,
    /// Bitmask of Anki statuses shown when `ByAnkiStatus` highlights are active.
    #[serde(default = "default_hl_status_mask")]
    pub highlight_statuses: u8,
    /// Focus mode: auto-hide the Reader top bar while reading and reveal it on top-edge hover.
    pub autohide_bar: bool,
    pub search_keep_open: bool,
    /// 简/繁 switch: Taiwan's official forms (臺, 祕, 瞭解) instead of the common ones (台, 秘, 了解).
    pub official_forms: bool,
    /// Target language for inline Hy-MT3 reader translations (`Auto` = English for non-EN books, Off for EN).
    pub translation_target: hanstat::llm::TranslationTarget,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ReaderPrefs {
    fn default() -> Self {
        Self {
            serif: None,
            sans: None,
            kai: None,
            zh_hant_serif: None,
            zh_hant_sans: None,
            zh_hant_kai: None,
            ko_serif: None,
            ko_sans: None,
            ja_serif: None,
            ja_sans: None,
            ja_kai: None,
            latin_serif: None,
            latin_sans: None,
            latin_hyphenation: hanstat_reading_core::typeset::HyphenationMode::Auto,
            latin_optical_margins: true,
            sans_default: false,
            body_weights: std::collections::BTreeMap::new(),
            size: 20.0,
            line_spacing: 1.75,
            paragraph_spacing: None,
            use_book_paragraph_spacing: false,
            no_paragraph_indent: false,
            show_ruby: true,
            squeeze_punct: true,
            latin_gap: true,
            ko_breaks: hanstat_reading_core::typeset::KoBreaks::Auto,
            ko_indent: hanstat_reading_core::typeset::KoIndent::None,
            margins: 1.0,
            margins_h: None,
            margins_v: None,
            page_width: None,
            page_height: None,
            spread: true,
            vertical: false,
            vn_vertical: false,
            mouse_wheel: true,
            click_margins: true,
            bottom_bar: BottomBarConfig::default(),
            vn: crate::vn::VnSettings::default(),
            theme: "catppuccin-mocha".to_owned(),
            follow_app_theme: false,
            active_preset_id: None,
            book_overrides: std::collections::BTreeMap::new(),
            quote_prefs: None,
            highlight_underline: false,
            highlight_statuses: HL_STATUS_DEFAULT,
            autohide_bar: false,
            search_keep_open: false,
            official_forms: false,
            translation_target: hanstat::llm::TranslationTarget::Auto,
            extra: Map::new(),
        }
    }
}

impl ReaderPrefs {
    pub fn path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("reader.json")
    }

    pub fn load() -> Self {
        let p = Self::path();
        hanstat::saver::read(&p)
            .ok()
            .and_then(|b| Self::parse_tolerant(&b))
            .unwrap_or_default()
    }

    /// Deserialize `reader.json`, falling back per field when a single field
    /// (e.g. an unrecognized legacy or future enum variant) fails to parse so
    /// all other saved reader settings are still preserved.
    fn parse_tolerant(bytes: &[u8]) -> Option<Self> {
        if let Ok(prefs) = serde_json::from_slice::<Self>(bytes) {
            return Some(prefs);
        }
        let Value::Object(map) = serde_json::from_slice::<Value>(bytes).ok()? else {
            return None;
        };
        let mut cleaned = Map::with_capacity(map.len());
        for (k, v) in map {
            let mut single = Map::new();
            single.insert(k.clone(), v.clone());
            if serde_json::from_value::<Self>(Value::Object(single)).is_ok() {
                cleaned.insert(k, v);
            } else if let Value::Object(sub) = v {
                let mut sub_clean = Map::new();
                for (sk, sv) in sub {
                    let mut sub_probe = Map::new();
                    sub_probe.insert(sk.clone(), sv.clone());
                    let mut outer = Map::new();
                    outer.insert(k.clone(), Value::Object(sub_probe));
                    if serde_json::from_value::<Self>(Value::Object(outer)).is_ok() {
                        sub_clean.insert(sk, sv);
                    }
                }
                if !sub_clean.is_empty() {
                    cleaned.insert(k, Value::Object(sub_clean));
                }
            }
        }
        serde_json::from_value::<Self>(Value::Object(cleaned)).ok()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Ok(mut value) = serde_json::to_value(self) {
            // Preserve the live `"tts"` section saved independently by `TtsConfig::save()`
            // so saving Reader prefs never clobbers TTS changes made during the session.
            if let Some(out_obj) = value.as_object_mut()
                && let Ok(existing_bytes) = hanstat::saver::read(&p)
                && let Ok(serde_json::Value::Object(existing_obj)) =
                    serde_json::from_slice::<serde_json::Value>(&existing_bytes)
                && let Some(tts) = existing_obj.get("tts")
            {
                out_obj.insert("tts".to_owned(), tts.clone());
            }
            if let Ok(json) = serde_json::to_vec_pretty(&value) {
                let _ = hanstat::saver::write(&p, json);
            }
        }
    }

    /// Look up the saved body weight for `family_name` (exact key first, then case-insensitive).
    pub fn body_weight_for(&self, family_name: &str) -> Option<u16> {
        self.body_weights.get(family_name).copied().or_else(|| {
            self.body_weights
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(family_name))
                .map(|(_, &w)| w)
        })
    }

    /// Save (or clear with `None`) the body weight for `family_name`.
    pub fn set_body_weight(&mut self, family_name: &str, weight: Option<u16>) {
        let stale_keys: Vec<String> = self
            .body_weights
            .keys()
            .filter(|k| k.eq_ignore_ascii_case(family_name))
            .cloned()
            .collect();
        for k in stale_keys {
            self.body_weights.remove(&k);
        }
        if let Some(w) = weight {
            self.body_weights.insert(family_name.to_owned(), w);
        }
    }
}

/// One visual block placed on a single paginated Reader page.
#[derive(Clone, Debug)]
pub enum PageItem {
    ChapterTitle(String),
    /// The text, its start margin in px (字下げ, Japanese books), CSS alignment, and the
    /// small pictures in it.
    Heading(String, f32, ParaAlign, Vec<crate::store::LinePicture>),
    Rule,
    Image {
        path: String,
        /// How large it is shown, px.
        size: (f32, f32),
        meta: Option<Box<hanstat_reading_core::chapter::ReaderImage>>,
        space_before: f32,
    },
    /// Rows of a table: those on this page.
    Table {
        table_idx: usize,
        rows: Vec<TableRow>,
        /// Of its columns, px.
        widths: Vec<f32>,
        space_before: f32,
    },
    Paragraph {
        text: String,
        para_idx: usize,
        /// Starting UTF-8 byte offset of `text` inside `chapter.paragraphs[para_idx]`.
        byte_offset: usize,
        indent: bool,
        uncounted: bool,
        spoiler: bool,
        /// The book's margin above it beyond the gap between paragraphs, px.
        space_before: f32,
        /// Which lines of the paragraph these are, if it was measured.
        on_page: Option<PageLines>,
    },
}

/// A row of a table, or the part of one on this page.
#[derive(Clone, Debug)]
pub struct TableRow {
    pub row: usize,
    pub cells: Vec<Vec<PageItem>>,
    /// A header row, shown again above the rest of the table.
    pub repeated: bool,
}

/// The size of the text in tables, a multiple of the reader's.
pub const CELL_SCALE: f32 = 0.92;
/// The space beside and above the text in a cell, px, and between what is in it.
pub const CELL_PAD: (f32, f32) = (8.0, 5.0);
pub const CELL_GAP: f32 = 4.0;
/// Above and below a table with its frame, px.
const TABLE_FRAME: f32 = 10.0;
/// Above and below an image, px.
pub const IMAGE_PAD: f32 = 4.0;

/// The margins of the blocks around an image, at most 45 % of the page together, px.
pub fn image_insets(
    meta: Option<&hanstat_reading_core::chapter::ReaderImage>,
    page_w: f32,
    em: f32,
) -> (f32, f32) {
    meta.map_or((0.0, 0.0), |m| {
        block_insets(
            (m.inset_start, m.inset_end),
            (m.inset_start_pct, m.inset_end_pct),
            page_w,
            em,
        )
    })
}

/// Margins given in em and as parts of the width, at most 45 % of it together, px.
fn block_insets(em: (f32, f32), pct: (f32, f32), page_w: f32, font_size: f32) -> (f32, f32) {
    let start = (em.0 * font_size + pct.0 * page_w).max(0.0);
    let end = (em.1 * font_size + pct.1 * page_w).max(0.0);
    let fit = (page_w * 0.45 / (start + end).max(1.0)).min(1.0);
    (start * fit, end * fit)
}

/// How large an image is shown on a page `max_w` by `page_h`, px, `insets` of the width
/// taken by the margins around it; `em` is the text size.
pub fn image_box(
    natural: (f32, f32),
    fit_page: bool,
    meta: Option<&hanstat_reading_core::chapter::ReaderImage>,
    max_w: f32,
    insets: f32,
    page_h: f32,
    em: f32,
) -> (f32, f32) {
    let (nw, nh) = (natural.0.max(1.0), natural.1.max(1.0));
    let tallest = page_h - 2.0 * IMAGE_PAD;
    let mut w = if fit_page { max_w } else { nw.min(max_w) };
    let mut h = if fit_page { tallest } else { tallest * 0.85 };
    if let Some(m) = meta.filter(|_| !fit_page) {
        if m.height > 0.0 {
            h = m.height * em;
        } else if m.height_pct > 0.0 {
            h = m.height_pct * page_h;
        }
        if m.width > 0.0 {
            w = m.width * em;
        } else if m.width_pct > 0.0 {
            w = m.width_pct * max_w;
        } else if m.height > 0.0 || m.height_pct > 0.0 {
            w = max_w;
        }
        if m.max_width_pct > 0.0 {
            w = w.min(m.max_width_pct * max_w);
        }
    }
    let scale = (w.min(max_w - insets) / nw).min(h.min(tallest) / nh);
    ((nw * scale).max(8.0), (nh * scale).max(8.0))
}

/// Lines of a paragraph on one page.
#[derive(Clone, Debug, PartialEq)]
pub struct PageLines {
    pub lines: Range<usize>,
    /// The width the paragraph was set to, px.
    pub width: f32,
    /// What it was not broken inside, as measured.
    pub keep: std::sync::Arc<[Range<usize>]>,
}

/// A paragraph as it will be drawn.
#[derive(Clone, Debug)]
pub struct MeasuredPara {
    pub lines: Vec<MeasuredLine>,
    /// px.
    pub line_h: f32,
    pub keep: std::sync::Arc<[Range<usize>]>,
    /// The lines beside a drop cap, which stay on one page.
    pub together: usize,
}

/// One line: its bytes in the paragraph.
#[derive(Clone, Copy, Debug)]
pub struct MeasuredLine {
    pub start: usize,
    pub end: usize,
    /// It ends with a hyphen, one of the word's own or one added.
    pub hyphen: bool,
}

/// One paginated page inside a chapter, with exact character counts for stats.
#[derive(Clone, Debug)]
pub struct PageSlice {
    pub items: Vec<PageItem>,
    pub chars_before: u64,
    pub chars_on_page: u64,
}

impl PageSlice {
    /// What is on the page in reading order, with what is in the cells of tables
    /// for the tables. Repeated header rows are left out.
    pub fn leaves(&self) -> impl Iterator<Item = &PageItem> {
        self.items.iter().flat_map(|item| {
            let (own, rows) = match item {
                PageItem::Table { rows, .. } => (None, rows.as_slice()),
                _ => (Some(item), &[][..]),
            };
            let cells = rows.iter().filter(|r| !r.repeated).flat_map(|r| &r.cells);
            own.into_iter().chain(cells.flatten())
        })
    }
}

/// Where the reader is, to the character. The size of a page can change, with
/// the window or the text size: then the page that holds this place is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct PagePlace {
    pub book: String,
    pub chapter: usize,
    pub layout: ReaderLayoutMode,
    /// The page that was shown. Another one shown now: the reader turned.
    pub page: usize,
    /// In vertical text a paragraph and a byte in it. Else the characters
    /// before, after how many pages with as many: pictures have none.
    pub at: (usize, usize),
    /// Vertical text: columns, columns on a page, characters in a column.
    pub measure: [usize; 3],
}

impl PagePlace {
    pub fn is_shown(
        &self,
        book: &str,
        chapter: usize,
        layout: ReaderLayoutMode,
        page: usize,
    ) -> bool {
        self.book == book && self.chapter == chapter && self.layout == layout && self.page == page
    }
}

/// The page that holds what comes after `chars` characters.
pub fn page_at_chars(pages: &[PageSlice], chars: u64, layout: ReaderLayoutMode) -> usize {
    let page = pages
        .iter()
        .rposition(|p| p.chars_before <= chars)
        .unwrap_or(0);
    if layout == ReaderLayoutMode::TwoPageSpread {
        page - page % 2
    } else {
        page
    }
}

/// The place where `page` begins, for [`PagePlace::at`].
pub fn place_of_page(pages: &[PageSlice], page: usize) -> Option<(usize, usize)> {
    let chars = pages.get(page)?.chars_before;
    let same = pages[..page]
        .iter()
        .rev()
        .take_while(|p| p.chars_before == chars)
        .count();
    Some((same, chars as usize))
}

/// The page that holds a place from [`place_of_page`].
pub fn page_of_place(pages: &[PageSlice], at: (usize, usize), layout: ReaderLayoutMode) -> usize {
    let chars = at.1 as u64;
    let last = page_at_chars(pages, chars, ReaderLayoutMode::SinglePage);
    let page = match pages.iter().position(|p| p.chars_before == chars) {
        Some(first) => (first + at.0).min(last),
        None => last,
    };
    if layout == ReaderLayoutMode::TwoPageSpread {
        page - page % 2
    } else {
        page
    }
}

/// Count the characters `lang` counts in `s` (Han, Hangul syllables, kana
/// and kanji), matching `hanstat_reading_core::tree::counted` and Library analysis.
pub fn count_counted_chars(s: &str, lang: Lang) -> u64 {
    hanstat_stats::stats::count_chars(s, lang)
}

pub fn char_width_em(c: char) -> f32 {
    if c.is_ascii() {
        if c.is_ascii_uppercase() || matches!(c, 'm' | 'w' | 'M' | 'W') {
            0.66
        } else if matches!(c, 'i' | 'l' | '1' | '.' | ',' | ':' | ';' | '!' | ' ') {
            0.34
        } else {
            0.54
        }
    } else {
        1.02
    }
}

/// What goes down with `ch` when it begins a line: the character before, if
/// `ch` may not begin one or that one may not end one. With its width.
/// Only where a line has few characters: elsewhere such a mark is squeezed in.
fn carried_down(prev: Option<(usize, char)>, ch: char, max_em: f32) -> Option<(usize, f32)> {
    let (at, before) = prev.filter(|_| max_em < 8.0)?;
    let stays = "，。、；：！？…—～·）》〉」』】〕］｝”’,.;:!?)]}".contains(ch)
        || "（《〈「『【〔［｛“‘([{".contains(before);
    stays.then(|| (at, char_width_em(before)))
}

fn estimate_wrapped_lines(text: &str, indent_em: f32, content_w: f32, font_size: f32) -> usize {
    let max_em = (content_w / font_size.max(8.0)).max(2.0);
    let mut lines = 1usize;
    let mut cur_em = indent_em;
    let mut prev = None;
    for (bi, ch) in text.char_indices() {
        if ch == '\n' {
            lines += 1;
            cur_em = 0.0;
            prev = None;
            continue;
        }
        let w = char_width_em(ch);
        if cur_em + w > max_em && cur_em > 0.0 {
            lines += 1;
            cur_em = w + carried_down(prev, ch, max_em).map_or(0.0, |(_, w)| w);
        } else {
            cur_em += w;
        }
        prev = Some((bi, ch));
    }
    lines
}

/// Split `text` so the first slice fits within `max_lines` wrapped lines.
fn split_paragraph_for_lines(
    text: &str,
    indent_em: f32,
    max_lines: usize,
    content_w: f32,
    font_size: f32,
    latin: bool,
) -> (String, String) {
    if max_lines == 0 {
        return (String::new(), text.to_owned());
    }
    let max_em = (content_w / font_size.max(8.0)).max(2.0);
    let mut lines = 1usize;
    let mut cur_em = indent_em;
    let mut split_byte = text.len();
    let mut prev = None;

    for (bi, ch) in text.char_indices() {
        if ch == '\n' {
            lines += 1;
            cur_em = 0.0;
            prev = None;
            if lines > max_lines {
                split_byte = bi;
                break;
            }
            continue;
        }
        let w = char_width_em(ch);
        if cur_em + w > max_em && cur_em > 0.0 {
            lines += 1;
            let down = carried_down(prev, ch, max_em);
            cur_em = w + down.map_or(0.0, |(_, w)| w);
            if lines > max_lines {
                split_byte = down.map_or(bi, |(at, _)| at);
                break;
            }
        } else {
            cur_em += w;
        }
        prev = Some((bi, ch));
    }

    if split_byte == text.len() {
        return (text.to_owned(), String::new());
    }
    if latin {
        // Snap Latin page break back to a clean word boundary and avoid ending a page on an
        // explicit hyphen (`latinreq` §5.5 recto/verso hyphen avoidance).
        let mut snap = split_byte;
        while snap > 0 && !text.is_char_boundary(snap) {
            snap -= 1;
        }
        let prefix = &text[..snap];
        if let Some(ws) = prefix.rfind(|c: char| c.is_whitespace()) {
            let mut end = ws;
            // If the word before the space ends with a trailing hyphen (`auf-` / soft hyphen),
            // pull back one more word so the page never turns mid-hyphenated word.
            let trimmed = text[..end].trim_end();
            if trimmed.ends_with(['-', '\u{2010}', '\u{00AD}'])
                && let Some(prev_ws) = trimmed.rfind(|c: char| c.is_whitespace())
                && prev_ws > 0
            {
                end = prev_ws;
            }
            if end > 0 {
                let head = text[..end].trim_end().to_owned();
                let tail = text[end..].trim_start().to_owned();
                if !head.is_empty() {
                    return (head, tail);
                }
            }
        }
    }
    if split_byte == 0 {
        // Take at least one character so pagination always makes progress.
        let first_end = text
            .char_indices()
            .nth(1)
            .map(|(i, _)| i)
            .unwrap_or(text.len());
        return (text[..first_end].to_owned(), text[first_end..].to_owned());
    }
    (
        text[..split_byte].to_owned(),
        text[split_byte..].trim_start_matches('\n').to_owned(),
    )
}

/// Resolve `ReaderPrefs::paragraph_spacing` (em multiplier, or `None` for the
/// default automatic gap) into pixels. Used identically by pagination and
/// rendering so page breaks match visual paragraph gaps.
pub fn resolved_paragraph_gap(font_size: f32, paragraph_spacing: Option<f32>) -> f32 {
    paragraph_spacing
        .map(|m| (font_size * m).clamp(0.0, font_size * 2.5))
        .unwrap_or_else(|| (font_size * 0.65).clamp(10.0, 20.0))
}

/// The pages of a chapter while they are filled.
#[derive(Default)]
struct Page {
    done: Vec<PageSlice>,
    items: Vec<PageItem>,
    /// How much of the page is taken, px.
    h: f32,
    chars: u64,
    before: u64,
}

impl Page {
    fn flush(&mut self) {
        if !self.items.is_empty() {
            self.done.push(PageSlice {
                items: std::mem::take(&mut self.items),
                chars_before: self.before,
                chars_on_page: self.chars,
            });
            self.before += std::mem::take(&mut self.chars);
            self.h = 0.0;
        }
    }
}

/// How wide a table is on a page `page_w` wide, within its margins.
pub fn table_width(
    table: &hanstat_reading_core::chapter::ReaderTable,
    page_w: f32,
    font_size: f32,
) -> f32 {
    let (start, end) = table_insets(table, page_w, font_size);
    page_w - start - end
}

/// The margins of a table, at most 45 % of the page together.
pub fn table_insets(
    table: &hanstat_reading_core::chapter::ReaderTable,
    page_w: f32,
    font_size: f32,
) -> (f32, f32) {
    block_insets(
        (table.inset_start, table.inset_end),
        (table.inset_start_pct, table.inset_end_pct),
        page_w,
        font_size,
    )
}

/// The part of a table that goes on the page being filled.
struct TablePart {
    table_idx: usize,
    widths: Vec<f32>,
    space_before: f32,
    rows: Vec<TableRow>,
    head: Vec<TableRow>,
    head_h: f32,
}

impl TablePart {
    fn cell_widths(
        &self,
        table: &hanstat_reading_core::chapter::ReaderTable,
        row: usize,
    ) -> Vec<f32> {
        cell_widths(table, row, &self.widths)
    }

    fn finish(&mut self, page: &mut Page) {
        if self.rows.iter().any(|r| !r.repeated) {
            page.items.push(PageItem::Table {
                table_idx: self.table_idx,
                rows: std::mem::take(&mut self.rows),
                widths: self.widths.clone(),
                space_before: std::mem::take(&mut self.space_before),
            });
        }
        self.rows.clear();
    }

    /// Go on at the top of the next page, below the header rows.
    fn next_page(&mut self, page: &mut Page) {
        let begun = !self.rows.is_empty();
        self.finish(page);
        page.flush();
        self.space_before = 0.0;
        page.h = TABLE_FRAME;
        if begun {
            self.rows.clone_from(&self.head);
            page.h += self.head_h;
        }
    }
}

/// The widths of the cells of a row, px.
pub fn cell_widths(
    table: &hanstat_reading_core::chapter::ReaderTable,
    row: usize,
    columns: &[f32],
) -> Vec<f32> {
    let mut at = 0;
    let cells = table.rows.get(row).map_or(&[][..], |r| &r.cells);
    cells
        .iter()
        .map(|c| {
            let end = (at + c.colspan.max(1) as usize).min(columns.len());
            let w = columns[at.min(end)..end].iter().sum();
            at = end;
            w
        })
        .collect()
}

fn count_items(cells: &[Vec<PageItem>], lang: Lang) -> u64 {
    cells
        .iter()
        .flatten()
        .map(|item| match item {
            PageItem::Paragraph {
                text,
                uncounted: false,
                spoiler: false,
                ..
            } => count_counted_chars(text, lang),
            _ => 0,
        })
        .sum()
}

/// What sets the content of a table's cells.
pub struct CellFlow<'a> {
    pub chapter: &'a ChapterView,
    pub lang: Lang,
    pub font_size: f32,
    pub line_h: f32,
    pub page_h: f32,
}

type Measure<'m> = dyn FnMut(usize, f32) -> Option<MeasuredPara> + 'm;

impl CellFlow<'_> {
    /// An image on a page or in a cell `width` wide, and its height with the space around it.
    fn image(&self, block: &ChapterBlock, width: f32) -> (PageItem, f32) {
        let ChapterBlock::Image {
            path,
            fit_page,
            size,
            meta,
            ..
        } = block
        else {
            return (PageItem::Rule, 0.0);
        };
        let (start, end) = image_insets(meta.as_deref(), width, self.font_size);
        let size = image_box(
            size.unwrap_or((width * 0.9, self.page_h * 0.45)),
            *fit_page,
            meta.as_deref(),
            width,
            start + end,
            self.page_h,
            self.font_size,
        );
        let item = PageItem::Image {
            path: path.clone(),
            size,
            meta: meta.clone(),
            space_before: 0.0,
        };
        (item, size.1 + 2.0 * IMAGE_PAD)
    }

    /// [`Self::image`] with a margin above it.
    pub fn image_item(&self, block: &ChapterBlock, width: f32, space: f32) -> PageItem {
        let mut item = self.image(block, width).0;
        if let PageItem::Image { space_before, .. } = &mut item {
            *space_before = space;
        }
        item
    }

    /// The whole of a table, for a page without an end.
    pub fn table(&self, table_idx: usize, width: f32) -> Option<PageItem> {
        let table = self.chapter.tables.get(table_idx)?;
        let cells = self.chapter.table_cells.get(table_idx)?;
        let widths = table.column_widths(
            table_width(table, width, self.font_size),
            self.font_size * CELL_SCALE,
            CELL_PAD.0 * 2.0,
        );
        let rows = cells.iter().enumerate().map(|(row, cells)| TableRow {
            row,
            cells: self
                .row(
                    cells,
                    &cell_widths(table, row, &widths),
                    &|_| f32::INFINITY,
                    &mut |_, _| None,
                )
                .into_iter()
                .next()
                .unwrap_or_default()
                .0,
            repeated: false,
        });
        Some(PageItem::Table {
            table_idx,
            rows: rows.collect(),
            widths,
            space_before: 0.0,
        })
    }

    /// A row of cells cut where the page ends: for each page its cells and its
    /// height. `room`: how much there is on the page the row begins on (0) and
    /// on each after it.
    fn row(
        &self,
        cells: &[Vec<ChapterBlock>],
        widths: &[f32],
        room: &dyn Fn(usize) -> f32,
        measure: &mut Measure,
    ) -> Vec<(Vec<Vec<PageItem>>, f32)> {
        let frame = CELL_PAD.1 * 2.0 + 1.0;
        let cut: Vec<Vec<(Vec<PageItem>, f32)>> = cells
            .iter()
            .zip(widths)
            .map(|(cell, w)| {
                let w = (w - CELL_PAD.0 * 2.0 - 1.0).max(self.font_size * 2.0);
                self.cell(cell, w, &|k| room(k) - frame, measure)
            })
            .collect();
        let pages = cut.iter().map(Vec::len).max().unwrap_or(0).max(1);
        (0..pages)
            .map(|k| {
                let on_page = || cut.iter().map(|c| c.get(k));
                let least = self.line_h * CELL_SCALE;
                let h = on_page().flatten().map(|p| p.1).fold(least, f32::max);
                let cells = on_page().map(|p| p.map(|p| p.0.clone()).unwrap_or_default());
                (cells.collect(), h + frame)
            })
            .collect()
    }

    fn cell(
        &self,
        blocks: &[ChapterBlock],
        width: f32,
        room: &dyn Fn(usize) -> f32,
        measure: &mut Measure,
    ) -> Vec<(Vec<PageItem>, f32)> {
        let mut done: Vec<(Vec<PageItem>, f32)> = Vec::new();
        let (mut items, mut h) = (Vec::new(), 0.0);
        for block in blocks {
            let ChapterBlock::Paragraph {
                para_idx,
                uncounted,
                spoiler,
            } = block
            else {
                if matches!(block, ChapterBlock::Image { .. }) {
                    let (item, image_h) = self.image(block, width);
                    if h + image_h > room(done.len()) && !(items.is_empty() && !done.is_empty()) {
                        done.push((std::mem::take(&mut items), std::mem::take(&mut h)));
                    }
                    items.push(item);
                    h += image_h + CELL_GAP;
                }
                continue;
            };
            let text = self
                .chapter
                .paragraphs
                .get(*para_idx)
                .map_or("", String::as_str);
            // As it is drawn: the paragraph's own margins are off the width of its lines.
            let lay = self.chapter.layout_of(*para_idx);
            let sides = (lay.start_em + lay.end_em) * self.font_size * CELL_SCALE
                + (lay.start_pct + lay.end_pct) * width;
            // What is drawn beside uncounted text takes room too.
            let bar = if *uncounted && !lay.quote && lay.border_left <= 0.0 {
                12.0
            } else {
                0.0
            };
            let width = (width - sides.clamp(0.0, width * 0.45) - bar).max(self.font_size * 2.0);
            let set = measure(*para_idx, width).filter(|m| !m.lines.is_empty());
            let measured = set.is_some();
            let set = set.unwrap_or_else(|| self.estimate(text, width));
            let mut from = 0;
            while from < set.lines.len() {
                let fit = ((room(done.len()) - h + 0.5) / set.line_h).max(0.0) as usize;
                // A page takes at least a line, or there would be no end.
                let least = usize::from(items.is_empty() && !done.is_empty());
                let n = fit.max(least).min(set.lines.len() - from);
                if n > 0 {
                    let (start, end) = (set.lines[from].start, set.lines[from + n - 1].end);
                    items.push(PageItem::Paragraph {
                        text: text[start..end].to_owned(),
                        para_idx: *para_idx,
                        byte_offset: start,
                        indent: from == 0,
                        uncounted: *uncounted,
                        spoiler: *spoiler,
                        space_before: 0.0,
                        on_page: measured.then(|| PageLines {
                            lines: from..from + n,
                            width,
                            keep: std::sync::Arc::clone(&set.keep),
                        }),
                    });
                    h += n as f32 * set.line_h;
                    from += n;
                }
                if from < set.lines.len() {
                    done.push((std::mem::take(&mut items), std::mem::take(&mut h)));
                }
            }
            h += CELL_GAP;
        }
        if !items.is_empty() || done.is_empty() {
            done.push((items, h));
        }
        for part in &mut done {
            // The gap follows only what something follows.
            if part.0.len() > 1 || part.1 > 0.0 {
                part.1 = (part.1 - CELL_GAP).max(0.0);
            }
        }
        done
    }

    /// The lines of a paragraph in a cell where it can't be set.
    fn estimate(&self, text: &str, width: f32) -> MeasuredPara {
        let size = self.font_size * CELL_SCALE;
        let mut lines = Vec::new();
        let mut rest = text.to_owned();
        while !rest.is_empty() {
            let start = text.len() - rest.len();
            let (head, tail) =
                split_paragraph_for_lines(&rest, 0.0, 1, width, size, self.lang.is_latin());
            lines.push(MeasuredLine {
                start,
                end: start + head.len(),
                hyphen: false,
            });
            rest = tail;
        }
        MeasuredPara {
            lines,
            line_h: self.line_h * CELL_SCALE,
            keep: std::sync::Arc::default(),
            together: 0,
        }
    }

    /// How high a block is on a page `width` wide.
    fn block_height(&self, block: &ChapterBlock, width: f32, measure: &mut Measure) -> f32 {
        match block {
            ChapterBlock::Image { .. } => self.image(block, width).1,
            ChapterBlock::Table(at) => {
                let table = &self.chapter.tables[*at];
                let widths = table.column_widths(
                    table_width(table, width, self.font_size),
                    self.font_size * CELL_SCALE,
                    CELL_PAD.0 * 2.0,
                );
                let rows = self.chapter.table_cells.get(*at).into_iter().flatten();
                TABLE_FRAME
                    + rows
                        .enumerate()
                        .map(|(row, cells)| {
                            let widths = cell_widths(table, row, &widths);
                            self.row(cells, &widths, &|_| f32::INFINITY, measure)[0].1
                        })
                        .sum::<f32>()
            }
            ChapterBlock::Paragraph { para_idx, .. } => {
                let lay = self.chapter.layout_of(*para_idx);
                let sides = (lay.start_em + lay.end_em) * self.font_size
                    + (lay.start_pct + lay.end_pct) * width;
                let inner = (width - sides.min(width * 0.45)).max(self.font_size * 2.0);
                let text = self
                    .chapter
                    .paragraphs
                    .get(*para_idx)
                    .map_or("", String::as_str);
                let h = match measure(*para_idx, inner).filter(|m| !m.lines.is_empty()) {
                    Some(set) => set.lines.len() as f32 * set.line_h,
                    None => {
                        estimate_wrapped_lines(text, 0.0, inner, self.font_size) as f32
                            * self.line_h
                    }
                };
                h + (lay.pad_top + lay.pad_bottom) * self.font_size
            }
            ChapterBlock::Heading { .. } | ChapterBlock::Rule => 20.0,
        }
    }
}

/// Paginate a chapter into pages sized cleanly to `(content_w, content_h)` so
/// every page fills the full viewport height without vertical scrollbars.
#[cfg(test)]
pub fn paginate_chapter(
    chapter: &ChapterView,
    lang: Lang,
    content_w: f32,
    content_h: f32,
    font_size: f32,
    line_height_mult: f32,
    paragraph_spacing: Option<f32>,
) -> Vec<PageSlice> {
    paginate_chapter_with_ko_indent(
        chapter,
        lang,
        content_w,
        content_h,
        font_size,
        line_height_mult,
        paragraph_spacing,
        hanstat_reading_core::typeset::KoIndent::None,
        &mut |_, _| None,
    )
}

/// Paginate a chapter using the active Korean paragraph-indent preference.
/// `measure` sets a paragraph to a width; where it returns `None` the lines
/// are estimated.
#[allow(dead_code, clippy::too_many_arguments)]
pub fn paginate_chapter_with_ko_indent(
    chapter: &ChapterView,
    lang: Lang,
    content_w: f32,
    content_h: f32,
    font_size: f32,
    line_height_mult: f32,
    paragraph_spacing: Option<f32>,
    ko_indent: hanstat_reading_core::typeset::KoIndent,
    measure: &mut dyn FnMut(usize, f32) -> Option<MeasuredPara>,
) -> Vec<PageSlice> {
    paginate_chapter_with_indent(
        chapter,
        lang,
        content_w,
        content_h,
        font_size,
        line_height_mult,
        paragraph_spacing,
        ko_indent,
        false,
        measure,
    )
}

/// Paginate a chapter using the active paragraph-indent preferences.
/// `measure` sets a paragraph to a width; where it returns `None` the lines
/// are estimated.
#[allow(clippy::too_many_arguments)]
pub fn paginate_chapter_with_indent(
    chapter: &ChapterView,
    lang: Lang,
    content_w: f32,
    content_h: f32,
    font_size: f32,
    line_height_mult: f32,
    paragraph_spacing: Option<f32>,
    ko_indent: hanstat_reading_core::typeset::KoIndent,
    no_paragraph_indent: bool,
    measure: &mut dyn FnMut(usize, f32) -> Option<MeasuredPara>,
) -> Vec<PageSlice> {
    let line_h = (font_size * line_height_mult).max(16.0);
    let para_gap = resolved_paragraph_gap(font_size, paragraph_spacing);
    let usable_h = content_h.max(line_h);
    let usable_w = content_w.max(220.0);

    let mut page = Page::default();
    let flow = CellFlow {
        chapter,
        lang,
        font_size,
        line_h,
        page_h: usable_h,
    };

    // Optional chapter title header on page 1 (only when the spine document
    // starts a section whose own DOM does not already begin with a heading).
    if let Some(header) = chapter
        .page_header
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let title_h = font_size + 26.0;
        page.items.push(PageItem::ChapterTitle(header.to_owned()));
        page.h += title_h + para_gap;
    }

    // Follow EPUB page breaks for all languages (removing the ja||latin restriction).
    let own_layout = lang.is_ja() || lang.is_latin();
    for (bi, blk) in chapter.blocks.iter().enumerate() {
        if !page.items.is_empty() && chapter.page_breaks.binary_search(&bi).is_ok() {
            page.flush();
        }
        // A figure and its caption, and what else the book keeps together, on one page.
        let group = chapter.keep_group(blk);
        if group > 0
            && !page.items.is_empty()
            && (bi == 0 || chapter.keep_group(&chapter.blocks[bi - 1]) != group)
        {
            let together = chapter.blocks[bi..]
                .iter()
                .take_while(|b| chapter.keep_group(b) == group);
            let h: f32 = together
                .map(|b| flow.block_height(b, usable_w, measure) + para_gap)
                .sum::<f32>()
                - para_gap;
            if h <= usable_h && page.h + h > usable_h {
                page.flush();
            }
        }
        match blk {
            ChapterBlock::Rule => {
                let rh = 20.0;
                if !page.items.is_empty() && page.h + rh > usable_h {
                    page.flush();
                }
                page.items.push(PageItem::Rule);
                page.h += rh + para_gap;
            }
            ChapterBlock::Heading {
                text,
                uncounted,
                start_em,
                align,
                pictures,
            } => {
                let start = if own_layout && *align == ParaAlign::Start {
                    start_em * font_size
                } else {
                    0.0
                };
                let lines = estimate_wrapped_lines(
                    text,
                    0.0,
                    (usable_w - start).max(font_size * 2.0),
                    font_size + 3.0,
                );
                let hh = lines as f32 * (font_size + 3.0) * 1.35 + 14.0;
                if !page.items.is_empty() && page.h + hh + line_h * 2.0 > usable_h {
                    page.flush();
                }
                let item = PageItem::Heading(text.clone(), start, *align, pictures.clone());
                page.items.push(item);
                page.h += hh + para_gap;
                if !*uncounted {
                    page.chars += count_counted_chars(text, lang);
                }
            }
            ChapterBlock::Image { meta, .. } => {
                let book_space = meta.as_ref().map_or(0.0, |m| {
                    (m.space_before * font_size)
                        .max(m.space_before_pct * usable_w)
                        .min(usable_h * 0.35)
                });
                let mut space_before = if !page.items.is_empty() {
                    (book_space - para_gap).max(0.0)
                } else if bi == 0 {
                    (book_space * 0.5).min(usable_h * 0.15)
                } else {
                    0.0
                };
                let (mut item, h) = flow.image(blk, usable_w);
                if page.h + space_before + h > usable_h {
                    if !page.items.is_empty() {
                        page.flush();
                    }
                    space_before = 0.0;
                }
                if let PageItem::Image {
                    space_before: s, ..
                } = &mut item
                {
                    *s = space_before;
                }
                page.items.push(item);
                page.h += space_before + h + para_gap;
            }
            ChapterBlock::Table(table_idx) => {
                let Some((tbl, cells)) = chapter
                    .tables
                    .get(*table_idx)
                    .zip(chapter.table_cells.get(*table_idx))
                else {
                    continue;
                };
                let book_space = (tbl.space_before * font_size)
                    .max(tbl.space_before_pct * usable_w)
                    .min(usable_h * 0.35);
                let widths = tbl.column_widths(
                    table_width(tbl, usable_w, font_size),
                    font_size * CELL_SCALE,
                    CELL_PAD.0 * 2.0,
                );
                let mut part = TablePart {
                    table_idx: *table_idx,
                    widths,
                    space_before: (book_space - para_gap).max(0.0),
                    rows: Vec::new(),
                    head: Vec::new(),
                    head_h: 0.0,
                };
                if page.items.is_empty() {
                    part.space_before = 0.0;
                }
                page.h += part.space_before + TABLE_FRAME;
                let head_rows = tbl.header_rows();
                if head_rows > 0 {
                    // The header rows stay with the first row under them.
                    let need: f32 = cells[..=head_rows]
                        .iter()
                        .enumerate()
                        .map(|(ri, row)| {
                            let cell_w = part.cell_widths(tbl, ri);
                            flow.row(row, &cell_w, &|_| f32::INFINITY, measure)[0].1
                        })
                        .sum();
                    if need > usable_h - page.h && need <= usable_h - TABLE_FRAME {
                        part.next_page(&mut page);
                    }
                }
                for (ri, row) in cells.iter().enumerate() {
                    let cell_w = part.cell_widths(tbl, ri);
                    let whole = flow.row(row, &cell_w, &|_| f32::INFINITY, measure);
                    let (row_items, h) = whole.into_iter().next().unwrap_or_default();
                    // Below the header on a page that begins within the table.
                    let full = usable_h - TABLE_FRAME - part.head_h;
                    let room = usable_h - page.h;
                    if h > room && (h <= full || room < line_h * 3.0) {
                        part.next_page(&mut page);
                    }
                    let room = usable_h - page.h;
                    let rows = if h <= room {
                        vec![(row_items, h)]
                    } else {
                        // Taller than a page: cut between the lines in it.
                        flow.row(row, &cell_w, &|k| if k == 0 { room } else { full }, measure)
                    };
                    for (k, (cells, h)) in rows.into_iter().enumerate() {
                        if k > 0 {
                            part.next_page(&mut page);
                        }
                        page.chars += count_items(&cells, lang);
                        page.h += h;
                        let row = TableRow {
                            row: ri,
                            cells,
                            repeated: false,
                        };
                        if ri < head_rows && part.head_h + h < usable_h * 0.3 {
                            part.head_h += h;
                            part.head.push(TableRow {
                                repeated: true,
                                ..row.clone()
                            });
                        }
                        part.rows.push(row);
                    }
                }
                part.finish(&mut page);
                page.h += para_gap;
            }
            ChapterBlock::Paragraph {
                para_idx,
                uncounted,
                spoiler,
            } => {
                let text = chapter
                    .paragraphs
                    .get(*para_idx)
                    .map(String::as_str)
                    .unwrap_or("");
                if *spoiler {
                    let trans_size = (font_size * 0.80).clamp(13.5, 19.5);
                    let trans_lh = (trans_size * 1.52).round();
                    let lines = estimate_wrapped_lines(text, 0.0, usable_w, trans_size).max(1);
                    let sh = lines as f32 * trans_lh + 6.0;
                    if !page.items.is_empty() && page.h + sh > usable_h {
                        page.flush();
                    }
                    page.items.push(PageItem::Paragraph {
                        text: text.to_owned(),
                        para_idx: *para_idx,
                        byte_offset: 0,
                        indent: false,
                        uncounted: *uncounted,
                        spoiler: true,
                        space_before: 0.0,
                        on_page: None,
                    });
                    page.h += sh + para_gap;
                    continue;
                }

                let mut remaining = text.to_owned();
                let mut cur_byte_offset = 0usize;
                let mut indent = true;
                let para_lay = chapter.layout_of(*para_idx);
                let para_line_h = if para_lay.line_height > 0.0 {
                    let raw = (font_size * para_lay.line_height.clamp(1.0, 3.0)).max(16.0);
                    let step = (line_h * 0.5).max(8.0);
                    (raw / step).round().max(1.0) * step
                } else {
                    line_h
                };
                // The book's own margin where it is wider than the gap
                // between paragraphs, which is there already.
                let book_space = (para_lay.space_before * font_size)
                    .max(para_lay.space_before_pct * usable_w)
                    .min(usable_h * 0.4);
                let mut space_before = if page.items.is_empty() {
                    0.0
                } else {
                    (book_space - para_gap).max(0.0)
                };
                let extra_pad = (para_lay.pad_top + para_lay.pad_bottom) * font_size;
                let side_insets = ((para_lay.start_em + para_lay.end_em) * font_size
                    + (para_lay.start_pct + para_lay.end_pct) * usable_w)
                    .min(usable_w * 0.45);
                let inner_w = (usable_w - side_insets).max(font_size * 2.0);
                let (first_em, usable_w) = if lang.is_ja() {
                    (chapter.ja_indent_em(*para_idx), inner_w)
                } else if lang.is_latin() {
                    (
                        chapter.latin_indent_em(*para_idx)
                            + para_lay.indent_pct * inner_w / font_size.max(1.0),
                        inner_w,
                    )
                } else if lang.is_ko() {
                    (chapter.ko_indent_em(*para_idx, ko_indent), inner_w)
                } else {
                    (2.04, inner_w)
                };
                let first_em = if no_paragraph_indent && first_em > 0.0 {
                    0.0
                } else {
                    first_em
                };
                if space_before > 0.0 && !page.items.is_empty() {
                    if page.h + space_before + para_line_h * 2.0 > usable_h {
                        page.flush();
                        space_before = 0.0;
                    } else {
                        page.h += space_before;
                    }
                }
                // What is drawn beside uncounted text without its own left bar takes room.
                let set_w = if *uncounted && !para_lay.quote && para_lay.border_left <= 0.0 {
                    usable_w - 12.0
                } else {
                    usable_w
                };
                if let Some(set) = (!text.is_empty())
                    .then(|| measure(*para_idx, set_w))
                    .flatten()
                    .filter(|m| !m.lines.is_empty())
                {
                    let count = |to: usize| count_counted_chars(&text[..to], lang);
                    let mut from = 0;
                    while from < set.lines.len() {
                        let rest = &set.lines[from..];
                        let room = (usable_h - page.h - extra_pad).max(0.0);
                        let fit = ((room + 0.5) / set.line_h).floor() as usize;
                        let hyphens: Vec<bool> = rest.iter().map(|l| l.hyphen).collect();
                        let n = hanstat_reading_core::typeset::lines_for_page(
                            &hyphens,
                            fit,
                            from == 0,
                            set.together,
                            page.items.is_empty(),
                        );
                        if n > 0 {
                            let start = rest[0].start;
                            let end = rest[n - 1].end;
                            if !*uncounted {
                                page.chars += count(end) - count(start);
                            }
                            page.items.push(PageItem::Paragraph {
                                text: text[start..end].to_owned(),
                                para_idx: *para_idx,
                                byte_offset: start,
                                indent: from == 0,
                                uncounted: *uncounted,
                                spoiler: false,
                                space_before: std::mem::take(&mut space_before),
                                on_page: Some(PageLines {
                                    lines: from..from + n,
                                    width: set_w,
                                    keep: std::sync::Arc::clone(&set.keep),
                                }),
                            });
                            page.h += n as f32 * set.line_h + extra_pad + para_gap;
                            from += n;
                        }
                        if from < set.lines.len() {
                            space_before = 0.0;
                            page.flush();
                        }
                    }
                    continue;
                }
                let indent_em = |indent: bool| if indent { first_em } else { 0.0 };
                while !remaining.is_empty() {
                    let lines_needed =
                        estimate_wrapped_lines(&remaining, indent_em(indent), usable_w, font_size);
                    let needed_h = lines_needed as f32 * para_line_h + extra_pad;
                    if page.h + needed_h <= usable_h {
                        if !*uncounted {
                            page.chars += count_counted_chars(&remaining, lang);
                        }
                        page.items.push(PageItem::Paragraph {
                            text: remaining,
                            para_idx: *para_idx,
                            byte_offset: cur_byte_offset,
                            indent,
                            uncounted: *uncounted,
                            spoiler: false,
                            space_before: std::mem::take(&mut space_before),
                            on_page: None,
                        });
                        page.h += needed_h + para_gap;
                        break;
                    }

                    let avail_h = (usable_h - page.h - extra_pad).max(0.0);
                    let mut avail_lines = (avail_h / para_line_h).floor() as usize;
                    // Cross-language widow/orphan prevention: never leave a 1-line widow on the next page
                    // when pulling 1 line back still leaves >= 2 lines on this page.
                    if avail_lines >= 3
                        && lines_needed >= 4
                        && lines_needed.saturating_sub(avail_lines) == 1
                    {
                        avail_lines -= 1;
                    }
                    if avail_lines >= 2 {
                        let (head, tail) = split_paragraph_for_lines(
                            &remaining,
                            indent_em(indent),
                            avail_lines,
                            usable_w,
                            font_size,
                            lang.is_latin(),
                        );
                        if !head.is_empty() {
                            if !*uncounted {
                                page.chars += count_counted_chars(&head, lang);
                            }
                            page.items.push(PageItem::Paragraph {
                                text: head,
                                para_idx: *para_idx,
                                byte_offset: cur_byte_offset,
                                indent,
                                uncounted: *uncounted,
                                spoiler: false,
                                space_before: std::mem::take(&mut space_before),
                                on_page: None,
                            });
                            page.flush();
                            cur_byte_offset += remaining.len().saturating_sub(tail.len());
                            remaining = tail;
                            indent = false;
                            continue;
                        }
                    }

                    if !page.items.is_empty() {
                        page.flush();
                    } else {
                        // Safety: single page can't fit full paragraph, take max lines for full page
                        let full_lines = (usable_h / line_h).floor().max(1.0) as usize;
                        let (head, tail) = split_paragraph_for_lines(
                            &remaining,
                            indent_em(indent),
                            full_lines,
                            usable_w,
                            font_size,
                            lang.is_latin(),
                        );
                        if !*uncounted {
                            page.chars += count_counted_chars(&head, lang);
                        }
                        page.items.push(PageItem::Paragraph {
                            text: head,
                            para_idx: *para_idx,
                            byte_offset: cur_byte_offset,
                            indent,
                            uncounted: *uncounted,
                            spoiler: false,
                            space_before: std::mem::take(&mut space_before),
                            on_page: None,
                        });
                        page.flush();
                        cur_byte_offset += remaining.len().saturating_sub(tail.len());
                        remaining = tail;
                        indent = false;
                    }
                }
            }
        }
    }

    page.flush();

    if page.done.is_empty() {
        page.done.push(PageSlice {
            items: vec![PageItem::ChapterTitle(chapter.label.clone())],
            chars_before: 0,
            chars_on_page: 0,
        });
    }
    page.done
}

/// Find the paginated page index containing `(para_idx, byte_offset)`.
pub fn find_page_for_para_byte(
    pages: &[PageSlice],
    para_idx: usize,
    byte_offset: usize,
) -> Option<usize> {
    let mut fallback: Option<usize> = None;
    for (pi, page) in pages.iter().enumerate() {
        for item in page.leaves() {
            if let PageItem::Paragraph {
                para_idx: p,
                byte_offset: off,
                text,
                ..
            } = item
                && *p == para_idx
            {
                if fallback.is_none() {
                    fallback = Some(pi);
                }
                if byte_offset >= *off && byte_offset < *off + text.len() {
                    return Some(pi);
                }
            }
        }
    }
    fallback
}

/// The page showing byte `byte` of paragraph `para_idx`, a byte that fell
/// between two pages (a space cut off at the break) counting for the first.
pub fn page_of_spoken_byte(pages: &[PageSlice], para_idx: usize, byte: usize) -> Option<usize> {
    let starts = |page: &PageSlice, upto: usize| {
        page.leaves().any(|it| {
            matches!(it, PageItem::Paragraph { para_idx: p, byte_offset, .. }
                if *p == para_idx && *byte_offset <= upto)
        })
    };
    pages
        .iter()
        .rposition(|p| starts(p, byte))
        .or_else(|| pages.iter().position(|p| starts(p, usize::MAX)))
}

/// The page the voice of Read Aloud is on, and the sentence it reads there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpokenPage {
    pub chapter: usize,
    pub para_idx: usize,
    /// First byte of the sentence in its paragraph.
    pub sentence: usize,
    /// Pages in the chapter: it changes when the text is laid out anew.
    pub pages: usize,
    pub page: usize,
}

impl SpokenPage {
    /// The page to turn to, if any. A new sentence is always turned to.
    /// Within a sentence the page turns with the voice, but only if the page
    /// it leaves is the one shown: pages turned by hand stay.
    pub fn turn_from(self, last: Option<Self>, shown: usize) -> Option<usize> {
        let place = |s: Self| (s.chapter, s.para_idx, s.sentence, s.pages);
        let within = last.filter(|l| place(*l) == place(self));
        let follow = within.is_none_or(|l| l.page == shown);
        (follow && self.page != shown).then_some(self.page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_turns_with_the_voice_within_a_paragraph() {
        let part = |para_idx, byte_offset, text: &str| PageItem::Paragraph {
            text: text.to_owned(),
            para_idx,
            byte_offset,
            indent: false,
            uncounted: false,
            spoiler: false,
            space_before: 0.0,
            on_page: None,
        };
        let page = |items| PageSlice {
            items,
            chars_before: 0,
            chars_on_page: 0,
        };
        // Paragraph 1 runs over three pages; a space is cut off at byte 5.
        let pages = [
            page(vec![part(0, 0, "Zero."), part(1, 0, "Aaaa.")]),
            page(vec![part(1, 6, "Bbbb bbbb")]),
            page(vec![part(1, 16, "bbbb."), part(2, 0, "Two.")]),
        ];
        let at = |para, byte| page_of_spoken_byte(&pages, para, byte);
        assert_eq!(at(1, 0), Some(0));
        assert_eq!(at(1, 5), Some(0));
        assert_eq!(at(1, 6), Some(1));
        assert_eq!(at(1, 20), Some(2));
        assert_eq!(at(2, 3), Some(2));
        assert_eq!(at(3, 0), None);

        let voice = |sentence, page| SpokenPage {
            chapter: 0,
            para_idx: 1,
            sentence,
            pages: 3,
            page,
        };
        // Playing starts on another page, then a sentence starts there.
        assert_eq!(voice(0, 0).turn_from(None, 2), Some(0));
        assert_eq!(voice(6, 1).turn_from(Some(voice(0, 0)), 0), Some(1));
        // The voice stays, reaches the next page, and starts again.
        assert_eq!(voice(6, 1).turn_from(Some(voice(6, 1)), 1), None);
        assert_eq!(voice(6, 2).turn_from(Some(voice(6, 1)), 1), Some(2));
        assert_eq!(voice(6, 1).turn_from(Some(voice(6, 2)), 2), Some(1));
        // Turned by hand: ahead of the voice, then away from it.
        assert_eq!(voice(6, 1).turn_from(Some(voice(6, 1)), 2), None);
        assert_eq!(voice(6, 2).turn_from(Some(voice(6, 1)), 2), None);
        assert_eq!(voice(6, 2).turn_from(Some(voice(6, 1)), 0), None);
        // Until the next sentence, or a new layout.
        assert_eq!(voice(16, 2).turn_from(Some(voice(6, 2)), 0), Some(2));
        let relaid = SpokenPage {
            pages: 5,
            ..voice(6, 3)
        };
        assert_eq!(relaid.turn_from(Some(voice(6, 1)), 2), Some(3));
    }

    #[test]
    fn paginator_splits_long_chapter_into_multiple_pages() {
        let paras: Vec<String> = (0..30)
            .map(|i| format!("第{i}段：暑假前的日子一眨眼就过去了，我们在教室领取成绩单。"))
            .collect();
        let blocks: Vec<ChapterBlock> = (0..paras.len())
            .map(|i| ChapterBlock::Paragraph {
                para_idx: i,
                uncounted: false,
                spoiler: false,
            })
            .collect();
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Chapter 1".to_owned(),
            page_header: Some("Chapter 1".to_owned()),
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: paras,
            blocks,
            char_count: 800,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let pages = paginate_chapter(&ch, Lang::Zh, 640.0, 560.0, 20.0, 1.75, None);
        assert!(
            pages.len() >= 2,
            "expected multiple pages, got {}",
            pages.len()
        );
        let total_counted: u64 = pages.iter().map(|p| p.chars_on_page).sum();
        assert!(total_counted > 400);
        // chars_before must be strictly monotonically increasing
        for w in pages.windows(2) {
            assert_eq!(w[1].chars_before, w[0].chars_before + w[0].chars_on_page);
        }
    }

    #[test]
    fn paginator_omits_chapter_title_when_page_header_is_none() {
        let ch = ChapterView {
            spine_idx: 12,
            spine_href: Some("OEBPS/s12.xhtml".to_owned()),
            label: "第三章 雨停的憧憬".to_owned(),
            page_header: None,
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: vec!["与花城联手的隔天放学后，我在浦岛隧道前等待花城。".to_owned()],
            blocks: vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
            char_count: 20,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let pages = paginate_chapter(&ch, Lang::Zh, 640.0, 560.0, 20.0, 1.75, None);
        assert_eq!(pages.len(), 1);
        assert!(
            !pages[0]
                .items
                .iter()
                .any(|item| matches!(item, PageItem::ChapterTitle(_))),
            "continuation spine should not emit a synthetic ChapterTitle"
        );
    }

    #[test]
    fn session_timer_reports_cpm_after_warmup() {
        let mut timer = ReaderSessionTimer::new();
        timer.paused = false;
        timer.active_secs = 10.0;
        timer.chars_read = 50;
        assert_eq!(timer.cpm(), None);

        timer.active_secs = 15.0;
        assert_eq!(timer.cpm(), Some(200.0));

        timer.chars_read = 0;
        assert_eq!(timer.cpm(), None);
    }

    #[test]
    fn search_chapters_has_no_200_or_1000_hit_cap_and_tracks_exact_ranges() {
        let paras: Vec<String> = (0..1200)
            .map(|i| format!("第{i}句：我们在隧道前再次遇见了花城。"))
            .collect();
        let blocks: Vec<ChapterBlock> = (0..paras.len())
            .map(|i| ChapterBlock::Paragraph {
                para_idx: i,
                uncounted: false,
                spoiler: false,
            })
            .collect();
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Chapter 1".to_owned(),
            page_header: Some("Chapter 1".to_owned()),
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: paras.clone(),
            blocks,
            char_count: 18000,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let hits = search_chapters(&[ch], "花城");
        assert_eq!(hits.len(), 1200);
        for (i, hit) in hits.iter().enumerate() {
            assert_eq!(hit.chapter, 0);
            assert_eq!(hit.para_idx, i);
            assert_eq!(&paras[i][hit.byte_range.clone()], "花城");
            assert_eq!(&hit.snippet[hit.snippet_match_range.clone()], "花城");
        }
    }

    #[test]
    fn find_search_byte_ranges_folds_traditional_and_simplified() {
        let text = "我們在浦島隧道遇见了我们曾经的梦想。";
        let q = norm_query("我们");
        let ranges = find_search_byte_ranges(text, &q);
        assert_eq!(ranges.len(), 2);
        assert_eq!(&text[ranges[0].clone()], "我們");
        assert_eq!(&text[ranges[1].clone()], "我们");
    }

    #[test]
    fn find_page_for_para_byte_locates_split_paragraph_tail() {
        let long_para = format!(
            "{}目标词在这里。",
            "这是一段很长的中文测试段落。".repeat(45)
        );
        let target_byte = long_para.find("目标词").unwrap();
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Chapter 1".to_owned(),
            page_header: Some("Chapter 1".to_owned()),
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            paragraphs: vec![long_para.clone()],
            blocks: vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
            char_count: 600,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let pages = paginate_chapter(&ch, Lang::Zh, 480.0, 320.0, 20.0, 1.75, None);
        assert!(pages.len() >= 2);
        // Every paginated slice must match its exact byte offset in the original paragraph
        for page in &pages {
            for item in &page.items {
                if let PageItem::Paragraph {
                    text,
                    para_idx,
                    byte_offset,
                    ..
                } = item
                {
                    assert_eq!(*para_idx, 0);
                    assert_eq!(&long_para[*byte_offset..*byte_offset + text.len()], text);
                }
            }
        }
        let target_page = find_page_for_para_byte(&pages, 0, target_byte).unwrap();
        assert_eq!(target_page, pages.len() - 1);
    }

    #[test]
    fn tracker_settings_default_idle_is_10_minutes() {
        assert_eq!(
            hanstat::reading_stats::TrackerSettings::default().idle_mins,
            10
        );
    }

    #[test]
    fn reader_session_timer_option_a_trims_only_actual_ticked_idle_seconds() {
        use std::time::Duration;
        let t0 = Instant::now();
        let mut timer = ReaderSessionTimer::new_at(t0, true);

        // Read actively for 120 seconds with interactions every 30s.
        let mut now = t0;
        for sec in 1..=120u64 {
            now += Duration::from_secs(1);
            timer.tick_at(now, false, false, false, 10);
            if sec % 30 == 0 {
                timer.note_activity_at(now);
            }
        }
        assert!((timer.active_secs - 120.0).abs() < 0.01);
        assert!(!timer.idle_paused);

        // Walk away for 10 minutes (600 ticks): Option A rewinds ONLY the 600 idle seconds,
        // preserving all 120 seconds of earlier active reading.
        for _ in 0..600 {
            now += Duration::from_secs(1);
            timer.tick_at(now, false, false, false, 10);
        }
        assert!(timer.idle_paused);
        assert!((timer.active_secs - 120.0).abs() < 0.01);

        // Resume, read 20s, then simulate a 15-minute OS sleep jump (no ticks during sleep):
        // must rewind at most the 20s actually ticked since last activity, NEVER 900s.
        timer.note_activity_at(now);
        for _ in 0..20 {
            now += Duration::from_secs(1);
            timer.tick_at(now, false, false, false, 10);
        }
        assert!((timer.active_secs - 140.0).abs() < 0.01);
        now += Duration::from_secs(900);
        timer.tick_at(now, false, false, false, 10);
        assert!(timer.idle_paused);
        assert!((timer.active_secs - 120.0).abs() < 0.01);
    }

    #[test]
    fn reader_session_timer_blocks_chars_while_paused_idle_or_tts_and_dedups_pages() {
        use std::time::Duration;
        let t0 = Instant::now();
        let mut timer = ReaderSessionTimer::new_at(t0, true);

        // Forward page 0 -> credits once; duplicate page 0 -> ignored.
        assert!(timer.credit_page_once(0, 0, 250, false));
        assert!(!timer.credit_page_once(0, 0, 250, false));
        assert_eq!(timer.chars_read, 250);

        // Back to page 0 subtracts; forward again restores to 250 (no double count).
        timer.uncredit_page(0, 0, 250, false);
        assert_eq!(timer.chars_read, 0);
        assert!(timer.credit_page_once(0, 0, 250, false));
        assert_eq!(timer.chars_read, 250);

        // Paused blocks char counting.
        timer.paused = true;
        assert!(!timer.credit_page_once(0, 1, 300, false));
        assert_eq!(timer.chars_read, 250);
        timer.paused = false;

        // TTS active blocks silent reading chars & ticks listen_secs instead of active_secs.
        assert!(!timer.credit_page_once(0, 1, 300, true));
        let mut now = t0;
        for _ in 0..15 {
            now += Duration::from_secs(1);
            timer.tick_at(now, false, false, true, 10);
        }
        timer.record_tts_sentence(40, 12.5);
        assert_eq!(timer.active_secs, 0.0);
        assert!((timer.listen_secs - 15.0).abs() < 0.01);
        assert_eq!(timer.listen_chars, 40);
        assert_eq!(timer.audio_chars, 40);
        assert!((timer.audio_secs - 12.5).abs() < 0.01);

        // Stopping tracking via reset_paused() ends the session with a new ID and leaves it paused.
        let prev_id = timer.session_id.clone();
        timer.ensure_started(1_770_000_000, Some(0.25));
        assert_eq!(timer.started_unix, Some(1_770_000_000));
        assert_eq!(timer.start_book_progress, Some(0.25));
        timer.reset_paused();
        assert!(timer.paused);
        assert_ne!(timer.session_id, prev_id);
        assert_eq!(timer.active_secs, 0.0);
        assert_eq!(timer.chars_read, 0);
        assert_eq!(timer.listen_secs, 0.0);
        assert_eq!(timer.started_unix, None);
        assert_eq!(timer.start_book_progress, None);
    }

    /// A Japanese chapter: kana count on every page, a page break starts a
    /// new page, and a 字下げ paragraph wraps in its narrower measure.
    #[test]
    fn japanese_pages_follow_the_book() {
        use crate::store::{ChapterBlock, ParaLayout};
        let para = |i: usize| ChapterBlock::Paragraph {
            para_idx: i,
            uncounted: false,
            spoiler: false,
        };
        let long = "あいうえおかきくけこ".repeat(6);
        let mut ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "一".into(),
            page_header: None,
            paragraphs: vec!["ひらがなの文。".into(), "次のページ。".into(), long.clone()],
            layout: vec![
                ParaLayout::default(),
                ParaLayout::default(),
                ParaLayout {
                    start_em: 10.0,
                    ..Default::default()
                },
            ],
            page_breaks: vec![1],
            has_indents: false,
            blocks: vec![para(0), para(1), para(2)],
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let pages = paginate_chapter(&ch, Lang::Ja, 640.0, 560.0, 20.0, 1.75, None);
        assert_eq!(pages.len(), 2, "the break starts a page");
        // Kana count: 6 letters, not the 1 kanji a Chinese count would see.
        assert_eq!(pages[0].chars_on_page, 6);
        // 32 em wide less 10 em of margin: 60 kana need 3 lines, not 2. A
        // page of 4 lines with one used leaves room for 2, so the paragraph
        // splits onto a third page only with the margin.
        let short = paginate_chapter(&ch, Lang::Ja, 640.0, 140.0, 20.0, 1.75, None);
        assert_eq!(short.len(), 3);
        ch.layout[2].start_em = 0.0;
        let wide = paginate_chapter(&ch, Lang::Ja, 640.0, 140.0, 20.0, 1.75, None);
        assert_eq!(wide.len(), 2);
        // Chinese also follows EPUB page breaks now (unified across all languages).
        ch.paragraphs[0] = "汉字的句子。".into();
        let zh = paginate_chapter(&ch, Lang::Zh, 640.0, 560.0, 20.0, 1.75, None);
        assert_eq!(zh.len(), 2);
    }

    #[test]
    fn reader_prefs_loads_legacy_pre_gpui_ko_breaks_and_indent() {
        use hanstat_reading_core::typeset::{KoBreaks, KoIndent};
        let legacy = br#"{
            "serif": "Source Han Serif SC",
            "size": 24.0,
            "line_spacing": 1.9,
            "margins": 1.2,
            "spread": false,
            "vertical": true,
            "theme": "solarized-light",
            "ko_breaks": "Words",
            "ko_indent": "EveryParagraph",
            "bottom_bar": {
                "page_number": false,
                "book_percent": true
            },
            "vn": {
                "style": "MoonGate",
                "typewriter": false
            },
            "view_mode": "Scroll",
            "marks": { "mode": "Unknown" },
            "tts": { "region": "eastus" }
        }"#;
        let prefs = ReaderPrefs::parse_tolerant(legacy).expect("legacy reader.json must parse");
        assert_eq!(prefs.serif.as_deref(), Some("Source Han Serif SC"));
        assert_eq!(prefs.size, 24.0);
        assert_eq!(prefs.line_spacing, 1.9);
        assert_eq!(prefs.margins, 1.2);
        assert!(!prefs.spread);
        assert!(prefs.vertical);
        assert_eq!(prefs.theme, "solarized-light");
        assert_eq!(prefs.ko_breaks, KoBreaks::Words);
        assert_eq!(prefs.ko_indent, KoIndent::EveryParagraph);
        assert!(!prefs.bottom_bar.page_number);
        assert!(prefs.bottom_bar.book_percent);
        assert_eq!(prefs.vn.style, crate::vn::VnStyle::MoonGate);
        assert!(!prefs.vn.typewriter);
        assert_eq!(
            prefs.extra.get("view_mode").and_then(Value::as_str),
            Some("Scroll")
        );
        assert!(prefs.extra.contains_key("tts"));
    }

    #[test]
    fn reader_prefs_tolerant_parse_preserves_valid_fields_when_one_field_is_invalid() {
        use hanstat_reading_core::typeset::{KoBreaks, KoIndent};
        let mixed = br#"{
            "serif": "Noto Serif SC",
            "size": 26.0,
            "theme": "nord",
            "ko_breaks": "UnknownFutureVariant",
            "ko_indent": "AfterHeading",
            "vn": {
                "style": "UnknownFutureStyle",
                "typewriter": false,
                "auto_seconds": 8
            },
            "view_mode": "VisualNovel"
        }"#;
        let prefs = ReaderPrefs::parse_tolerant(mixed).expect("valid fields must survive");
        assert_eq!(prefs.serif.as_deref(), Some("Noto Serif SC"));
        assert_eq!(prefs.size, 26.0);
        assert_eq!(prefs.theme, "nord");
        assert_eq!(prefs.ko_breaks, KoBreaks::Auto);
        assert_eq!(prefs.ko_indent, KoIndent::AfterHeading);
        assert_eq!(prefs.vn.style, crate::vn::VnStyle::default());
        assert!(!prefs.vn.typewriter);
        assert_eq!(prefs.vn.auto_seconds, 8);
        assert_eq!(
            prefs.extra.get("view_mode").and_then(Value::as_str),
            Some("VisualNovel")
        );
    }

    #[test]
    fn latin_pagination_avoids_single_line_widow() {
        use crate::store::{ChapterBlock, ParaLayout};
        let long_para = "It is a truth universally acknowledged, that a single man in possession \
            of a good fortune, must be in want of a wife. However little known the feelings \
            or views of such a man may be on his first entering a neighbourhood, this truth \
            is so well fixed in the minds of the surrounding families, that he is considered \
            the rightful property of some one or other of their daughters.";
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Chapter I".into(),
            page_header: None,
            paragraphs: vec![long_para.into(), "Second body paragraph.".into()],
            layout: vec![ParaLayout::default(), ParaLayout::default()],
            page_breaks: Vec::new(),
            has_indents: false,
            blocks: vec![
                ChapterBlock::Heading {
                    text: "Chapter I".into(),
                    uncounted: false,
                    start_em: 0.0,
                    align: ParaAlign::Start,
                    pictures: Vec::new(),
                },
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
            ],
            char_count: 0,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        // First body paragraph after heading gets 0 indent; second body paragraph gets 1.25 em.
        assert_eq!(ch.latin_indent_em(0), 0.0);
        assert_eq!(ch.latin_indent_em(1), 1.25);

        // Search heights to hit splits of paragraph 0 across pages and verify page 2
        // does not start with a tiny single-line widow fragment when 2+ lines could move.
        let mut saw_split = false;
        for h in [140.0, 160.0, 180.0, 200.0, 220.0, 240.0, 260.0] {
            let pages = paginate_chapter(&ch, Lang::En, 460.0, h, 18.0, 1.5, None);
            if pages.len() >= 2
                && let Some(PageItem::Paragraph {
                    para_idx: 0,
                    byte_offset,
                    text,
                    ..
                }) = pages[1].items.first()
                && *byte_offset > 0
            {
                saw_split = true;
                let est_lines = estimate_wrapped_lines(text, 0.0, 460.0, 18.0);
                assert!(
                    est_lines >= 2,
                    "height {h}: single-line widow on page 2 ({est_lines} line): {text:?}"
                );
            }
        }
        assert!(
            saw_split,
            "expected at least one height to split paragraph 0"
        );
    }

    #[test]
    fn latin_page_split_keeps_word_boundaries_and_avoids_trailing_hyphen() {
        let text = "Alpha beta gamma well-known delta epsilon zeta eta theta iota.";
        let (first, rest) = split_paragraph_for_lines(text, 0.0, 1, 260.0, 18.0, true);
        assert!(!first.is_empty() && !rest.is_empty());
        // Must split cleanly at a word boundary so joining with a space reconstructs `text`.
        assert_eq!(
            format!("{first} {rest}"),
            text,
            "sliced mid-word: {first:?} | {rest:?}"
        );

        // Explicit soft/hard hyphen at split boundary must pull back to the word before.
        let hyphen_para = "One two three super-";
        let (h_first, h_rest) =
            split_paragraph_for_lines(&format!("{hyphen_para} word"), 0.0, 1, 180.0, 18.0, true);
        assert!(
            !h_first.trim_end().ends_with('-'),
            "page ended on a hyphen: {h_first:?} | {h_rest:?}"
        );
    }

    #[test]
    fn resolved_paragraph_gap_uses_em_units_and_affects_pagination() {
        assert!((resolved_paragraph_gap(20.0, None) - 13.0).abs() < 1e-4);
        assert!((resolved_paragraph_gap(20.0, Some(0.0)) - 0.0).abs() < 1e-4);
        assert!((resolved_paragraph_gap(20.0, Some(1.5)) - 30.0).abs() < 1e-4);
        assert!((resolved_paragraph_gap(20.0, Some(5.0)) - 50.0).abs() < 1e-4);

        let paragraphs: Vec<String> = (0..12).map(|i| format!("第{i}段短文本。")).collect();
        let blocks = (0..paragraphs.len())
            .map(|para_idx| ChapterBlock::Paragraph {
                para_idx,
                uncounted: false,
                spoiler: false,
            })
            .collect();
        let ch = ChapterView {
            spine_idx: 0,
            spine_href: None,
            label: "Test".into(),
            page_header: None,
            paragraphs,
            blocks,
            layout: Vec::new(),
            page_breaks: Vec::new(),
            has_indents: false,
            char_count: 84,
            loaded: true,
            counted_to_source: Vec::new(),
            source_len: 0,
            original: None,
            ..Default::default()
        };
        let tight = paginate_chapter(&ch, Lang::Zh, 480.0, 460.0, 20.0, 1.75, Some(0.0));
        let loose = paginate_chapter(&ch, Lang::Zh, 480.0, 460.0, 20.0, 1.75, Some(2.0));
        assert!(
            loose.len() > tight.len(),
            "2.0 em paragraph spacing should take more pages than 0.0 em ({} vs {})",
            loose.len(),
            tight.len()
        );
    }

    #[test]
    fn autohide_bar_defaults_off_and_round_trips() {
        let def = ReaderPrefs::default();
        assert!(!def.autohide_bar);
        let legacy: ReaderPrefs = serde_json::from_str("{}").unwrap();
        assert!(!legacy.autohide_bar);

        let on = ReaderPrefs {
            autohide_bar: true,
            ..ReaderPrefs::default()
        };
        let json = serde_json::to_string(&on).unwrap();
        let parsed: ReaderPrefs = serde_json::from_str(&json).unwrap();
        assert!(parsed.autohide_bar);
    }

    #[test]
    fn bottom_bar_has_any_text_detects_empty_footer() {
        let mut bb = BottomBarConfig::default();
        assert!(bb.has_any_text());
        bb.page_number = false;
        bb.session_time = false;
        bb.session_chars = false;
        bb.session_speed = false;
        bb.chapter_time_left = false;
        bb.book_time_left = false;
        bb.chapter_percent = false;
        bb.book_percent = false;
        bb.chapter_chars = false;
        bb.book_chars = false;
        assert!(!bb.has_any_text());
        bb.page_number = true;
        assert!(bb.has_any_text());
    }

    #[test]
    fn large_text_stays_on_the_page() {
        // 3 characters on a line, 3 lines on a page.
        let text = "灯笼停在钟声，风从河面上吹过来。桥头看着雾气。她没有说话。";
        let (w, h, size) = (346.0, 558.0, 96.0);
        assert!(estimate_wrapped_lines(text, 2.04, w, size) >= 11);
        let mut rest = text.to_owned();
        let mut read = String::new();
        while !rest.is_empty() {
            let (head, tail) = split_paragraph_for_lines(&rest, 0.0, 3, w, size, false);
            assert!(!head.is_empty() && head.chars().count() <= 9);
            assert!(!tail.starts_with(['，', '。']));
            read += &head;
            rest = tail;
        }
        assert_eq!(read, text);
        let ch = ChapterView {
            paragraphs: vec![text.to_owned()],
            blocks: vec![ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            }],
            loaded: true,
            ..Default::default()
        };
        let pages = paginate_chapter(&ch, Lang::Zh, w, h, size, 1.75, None);
        assert!(pages.len() >= 4, "{}", pages.len());
    }

    #[test]
    fn a_word_cut_by_the_end_of_a_page_keeps_its_mark_on_both() {
        let para = "다시 읽게 됐을 때, 지금 기분이 어땠는지";
        let word = para.find("지금").unwrap();
        let cut = word + "지".len();
        let marks_of = |known: &Knowledge| {
            let marks = word_marks(
                para,
                known,
                &HashSet::new(),
                WordHighlightMode::UnknownOnly,
                Lang::Ko,
                true,
                None,
                None,
            );
            Arc::new(marks.unwrap())
        };
        let ranges = |marks: &[WordMark]| {
            marks
                .iter()
                .map(|m| m.byte_range.clone())
                .collect::<Vec<_>>()
        };

        let unknown = marks_of(&Knowledge::empty(false));
        let first = marks_in_slice(Arc::clone(&unknown), 0, cut);
        assert_eq!(ranges(&first).last(), Some(&(word..cut)));
        let second = marks_in_slice(Arc::clone(&unknown), cut, para.len() - cut);
        assert_eq!(ranges(&second).first(), Some(&(0.."금".len())));
        assert!(Arc::ptr_eq(
            &unknown,
            &marks_in_slice(Arc::clone(&unknown), 0, para.len())
        ));

        // Known as a whole, neither half is marked.
        let mut known = Knowledge::empty(false);
        known.add("지금", hanstat::anki::Status::Mature);
        let marks = marks_of(&known);
        let first = marks_in_slice(Arc::clone(&marks), 0, cut);
        assert!(ranges(&first).iter().all(|r| r.end <= word));
        let second = marks_in_slice(marks, cut, para.len() - cut);
        assert!(ranges(&second).iter().all(|r| r.start >= "금".len()));
    }

    #[test]
    fn every_anki_status_can_be_marked() {
        use hanstat::anki::Status::*;
        let mut known = Knowledge::empty(false);
        for (word, status) in [
            ("new", New),
            ("learning", Learning),
            ("young", Young),
            ("mature", Mature),
            ("listed", Listed),
        ] {
            known.add(word, status);
        }
        let marked = |mode, mask| {
            let text = "unseen new learning young mature listed";
            word_marks(
                text,
                &known,
                &HashSet::new(),
                mode,
                Lang::En,
                false,
                None,
                None,
            )
            .unwrap()
            .into_iter()
            .map(|m| m.status)
            .filter(|s| {
                mode != WordHighlightMode::ByAnkiStatus || highlight_status_visible(*s, mask)
            })
            .collect::<Vec<_>>()
        };
        let by_anki = WordHighlightMode::ByAnkiStatus;
        let all = HL_STATUS_DEFAULT | HL_STATUS_MATURE;
        assert_eq!(
            marked(by_anki, all),
            [NotInAnki, New, Learning, Young, Mature]
        );
        assert_eq!(
            marked(by_anki, HL_STATUS_DEFAULT),
            [NotInAnki, New, Learning, Young]
        );
        assert_eq!(marked(by_anki, HL_STATUS_MATURE), [Mature]);
        assert_eq!(
            marked(WordHighlightMode::UnknownOnly, 0),
            [NotInAnki, New, Learning]
        );
    }

    #[test]
    fn the_first_synced_notes_of_a_book_show_at_once() {
        use hanstat::android_lan_core::saved;
        const HOME: &str = "HANSTAT_NOTES_FIXTURE";
        let Some(home) = std::env::var_os(HOME) else {
            // The queue and the profile are the whole process's.
            let home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "reader_state::tests::the_first_synced_notes_of_a_book_show_at_once",
                    "--nocapture",
                ])
                .env(HOME, home.path())
                .env("HANSTAT_DATA_DIR", home.path())
                .env("HANSTAT_NO_SYNC", "1")
                .env("APPDATA", home.path())
                .env("LOCALAPPDATA", home.path())
                .status()
                .unwrap();
            assert!(status.success() && home.path().join("passed").exists());
            return;
        };
        let home = std::path::PathBuf::from(home);
        assert_eq!(home, hanstat::models::app_dir());
        hanstat::saver::defer();
        let book = "a".repeat(64);
        let note = LanSavedItem {
            id: "n1".into(),
            spine: 14,
            start: 3,
            end: 8,
            passage: Some("像还没……".into()),
            note: "from the phone".into(),
            updated_at: 1,
        };
        assert!(saved::merge_book(&book, &[note]).unwrap());
        let file = BookmarksStore::book_path(&book);
        let queued = BookmarksStore::load();
        assert!(!file.exists(), "loaded while the file was still queued");
        hanstat::saver::flush();
        assert!(file.exists());
        for store in [queued, BookmarksStore::load()] {
            let notes = &store.passages[&book];
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].note, "from the phone");
        }
        std::fs::write(home.join("passed"), []).unwrap();
    }

    #[test]
    fn removing_passage_and_bookmark_persists_and_records_tombstones() {
        const HOME: &str = "HANSTAT_DELETE_SAVED_FIXTURE";
        let Some(home) = std::env::var_os(HOME) else {
            let home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "reader_state::tests::removing_passage_and_bookmark_persists_and_records_tombstones",
                    "--nocapture",
                ])
                .env(HOME, home.path())
                .env("HANSTAT_DATA_DIR", home.path())
                .env("HANSTAT_NO_SYNC", "1")
                .env("APPDATA", home.path())
                .env("LOCALAPPDATA", home.path())
                .status()
                .unwrap();
            assert!(status.success() && home.path().join("passed").exists());
            return;
        };
        let home = std::path::PathBuf::from(home);
        assert_eq!(home, hanstat::models::app_dir());
        let book = "b".repeat(64);
        let mut store = BookmarksStore::default();
        store.add_passage_with_offsets(&book, 1, 10, 20, "Chapter 2".into(), "江面起雾时".into());
        let ps_id = store.passages[&book][0].id.clone();
        assert!(store.toggle_bookmark_at(&book, 2, 40, "Chapter 3".into(), "渡口灯火".into(),));
        let bm_id = store.bookmarks[&book][0].id.clone();
        assert!(store.update_note(&book, &bm_id, "remember this".into()));
        // Clearing only the bookmark note keeps the bookmark.
        assert!(store.update_note(&book, &bm_id, String::new()));
        assert_eq!(store.bookmarks[&book].len(), 1);
        assert!(store.bookmarks[&book][0].note.is_empty());

        assert!(store.remove_passage_by_id(&book, &ps_id));
        assert!(!store.remove_passage_by_id(&book, &ps_id));
        assert!(store.remove_bookmark_by_id(&book, &bm_id));
        assert!(!store.remove_bookmark_by_id(&book, &bm_id));

        let reloaded = BookmarksStore::load();
        assert!(reloaded.passages.get(&book).is_none_or(Vec::is_empty));
        assert!(reloaded.bookmarks.get(&book).is_none_or(Vec::is_empty));

        let ts = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
        let deleted = ts
            .synced
            .deleted_saved_items
            .get(&book)
            .expect("book should have saved-item tombstones");
        assert!(deleted.contains_key(&ps_id));
        assert!(deleted.contains_key(&bm_id));
        std::fs::write(home.join("passed"), []).unwrap();
    }

    #[test]
    fn page_size_changes_keep_the_place() {
        let slice = |before: u64, on: u64| PageSlice {
            items: Vec::new(),
            chars_before: before,
            chars_on_page: on,
        };
        let cut = |size: u64| {
            let mut pages = vec![slice(0, 0)];
            pages.extend((0..1000u64.div_ceil(size)).map(|i| slice(i * size, size)));
            pages
        };
        let (small, large) = (cut(90), cut(130));
        let single = ReaderLayoutMode::SinglePage;
        for start in 0..small.len() {
            let at = place_of_page(&small, start).unwrap();
            let other = page_of_place(&large, at, single);
            assert!(large[other].chars_before <= at.1 as u64);
            // There and back any number of times.
            assert_eq!(page_of_place(&small, at, single), start);
        }
        // A picture without text stays, and is not skipped.
        assert_eq!(page_of_place(&large, (0, 0), single), 0);
        assert_eq!(page_of_place(&large, (1, 0), single), 1);
        assert_eq!(
            page_of_place(&large, (0, 270), ReaderLayoutMode::TwoPageSpread),
            2
        );
    }

    /// The one chapter of a book with `body`, as the reader shows it.
    fn chapter_of(body: &str) -> ChapterView {
        let dir = tempfile::tempdir().unwrap();
        crate::store::tests::spine_epub(dir.path(), body);
        let path = dir.path().join("novel.epub");
        let epub =
            hanstat_reading_core::epub::Epub::open(&path, Default::default(), Default::default())
                .unwrap();
        let mut sheets = Default::default();
        crate::store::build_epub_chapter_view(&epub, 0, &epub.spine[0], Lang::Zh, &mut sheets)
    }

    #[test]
    fn tables_go_over_pages_with_all_their_text() {
        let long = "这一格的字很多，一页放不下。".repeat(60);
        let rows: String = (0..30)
            .map(|i| format!("<tr><td>第{i}行</td><td>内容{i}</td></tr>"))
            .collect();
        let ch = chapter_of(&format!(
            "<p>前文。</p><table><tr><th>名字</th><th>说明</th></tr>{rows}\
             <tr><td>长</td><td>{long}</td></tr></table><p>后文。</p>"
        ));
        assert_eq!(ch.blocks.len(), 3);
        assert_eq!(ch.paragraphs.len(), 2 + 2 * 32);
        assert!(ch.para_utf16_starts.is_sorted());
        let pages = paginate_chapter(&ch, Lang::Zh, 480.0, 400.0, 20.0, 1.75, None);
        assert!(pages.len() > 3);
        // Every character once, in order, but for the header.
        let mut shown = vec![String::new(); ch.paragraphs.len()];
        for item in pages.iter().flat_map(PageSlice::leaves) {
            if let PageItem::Paragraph {
                para_idx,
                byte_offset,
                text,
                ..
            } = item
            {
                assert_eq!(shown[*para_idx].len(), *byte_offset);
                shown[*para_idx].push_str(text);
            }
        }
        assert_eq!(shown, ch.paragraphs);
        let counted: u64 = pages.iter().map(|p| p.chars_on_page).sum();
        assert_eq!(counted, ch.counted_in(&ch.blocks, Lang::Zh));
        let begins: Vec<bool> = pages
            .iter()
            .filter_map(|p| match p.items.first()? {
                PageItem::Table { rows, .. } => Some(rows[0].repeated),
                _ => None,
            })
            .collect();
        assert!(begins.len() > 1 && begins.iter().all(|r| *r), "{begins:?}");
        // Each page has a place of its own.
        for (i, _) in pages.iter().enumerate() {
            let at = place_of_page(&pages, i).unwrap();
            assert_eq!(page_of_place(&pages, at, ReaderLayoutMode::SinglePage), i);
        }
    }

    /// Text set wider than it is drawn is cut off at the side of its cell.
    #[test]
    fn text_in_cells_is_set_within_its_own_margins() {
        let ch = chapter_of(
            "<table><tr><td style=\"border: 1px solid red; background: #ff0\">甲</td>\
             <td><p>乙</p><p style=\"padding-left: 2em\">丙</p></td></tr></table>",
        );
        let mut widths = HashMap::new();
        paginate_chapter_with_ko_indent(
            &ch,
            Lang::Zh,
            480.0,
            400.0,
            20.0,
            1.75,
            None,
            hanstat_reading_core::typeset::KoIndent::None,
            &mut |para, width| {
                widths.insert(para, width);
                None
            },
        );
        assert!((widths[&1] - widths[&2] - 40.0 * CELL_SCALE).abs() < 0.01);
        // The table draws the lines and fills of its cells.
        let own = ch.layout_of(0);
        assert!(own.block_bg.is_none() && own.block_border_width_em == 0.0);
    }

    #[test]
    fn what_the_book_keeps_together_is_on_one_page() {
        let filler = "<p>一段文字。</p>".repeat(5);
        for lines in 1..8 {
            let kept = "<p>图注。</p>".repeat(4);
            let ch = chapter_of(&format!(
                "{}{filler}<div style=\"break-inside: avoid\">{kept}</div>",
                "<p>又一段。</p>".repeat(lines)
            ));
            let pages = paginate_chapter(&ch, Lang::Zh, 480.0, 400.0, 20.0, 1.75, None);
            let first = ch.paragraphs.len() - 4;
            let on = |para: usize| {
                pages.iter().position(|p| {
                    p.leaves().any(
                        |i| matches!(i, PageItem::Paragraph { para_idx, .. } if *para_idx == para),
                    )
                })
            };
            assert!((first..first + 4).all(|p| on(p) == on(first)), "{lines}");
        }
    }

    #[test]
    fn images_keep_their_shape_within_the_page() {
        let shown = |natural, fit| image_box(natural, fit, None, 600.0, 0.0, 800.0, 20.0);
        // Small ones as they are, large ones to fit.
        assert_eq!(shown((100.0, 50.0), false), (100.0, 50.0));
        let (w, h) = shown((3000.0, 1500.0), false);
        assert_eq!((w, h), (600.0, 300.0));
        let (w, h) = shown((1000.0, 4000.0), true);
        assert!(h <= 800.0 && (h / w - 4.0).abs() < 0.01);
    }
}

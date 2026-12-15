//! Reader state: bookmarks & saved passages persistence, in-book folded search
//! (`hanstat_reading_core::search`), word-status highlighting spans, and live
//! reading session timer synced to `hanstat::reading_stats`.

use crate::store::{ChapterBlock, ChapterView, OpenBook};
use hanstat::anki::{Knowledge, Status};
use hanstat::script::{self, Variant};
use hanstat::segment::{Segmenter, SegmenterKind};
use hanstat_reading_core::lan::SavedItem as LanSavedItem;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::search::{find, norm_query};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;
use std::time::Instant;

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
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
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
        }
        if let Ok(raw) = std::fs::read_to_string(Self::legacy_gpui_path())
            && let Ok(old) = serde_json::from_str::<Self>(&raw)
        {
            for (bid, list) in old.bookmarks {
                let target = store.bookmarks.entry(bid).or_default();
                for it in list {
                    if !target
                        .iter()
                        .any(|x| x.chapter == it.chapter && x.excerpt == it.excerpt)
                    {
                        target.push(it);
                    }
                }
            }
            for (bid, list) in old.passages {
                let target = store.passages.entry(bid).or_default();
                for it in list {
                    if !target
                        .iter()
                        .any(|x| x.chapter == it.chapter && x.excerpt == it.excerpt)
                    {
                        target.push(it);
                    }
                }
            }
        }
        store
    }

    pub fn save_book(&self, book_id: &str) {
        let mut combined: Vec<LanSavedItem> = Vec::new();
        if let Some(bms) = self.bookmarks.get(book_id) {
            for b in bms {
                combined.push(LanSavedItem {
                    id: if b.id.is_empty() {
                        format!("bm-{}-{}", b.chapter, b.created)
                    } else {
                        b.id.clone()
                    },
                    spine: b.chapter as u32,
                    start: 0,
                    end: 0,
                    passage: None,
                    note: if b.note.is_empty() {
                        b.excerpt.clone()
                    } else {
                        b.note.clone()
                    },
                    updated_at: if b.updated_at > 0 {
                        b.updated_at
                    } else {
                        b.created.saturating_mul(1000)
                    },
                });
            }
        }
        if let Some(ps) = self.passages.get(book_id) {
            for p in ps {
                combined.push(LanSavedItem {
                    id: if p.id.is_empty() {
                        format!("ps-{}-{}", p.chapter, p.created)
                    } else {
                        p.id.clone()
                    },
                    spine: p.chapter as u32,
                    start: 0,
                    end: 0,
                    passage: Some(p.excerpt.clone()),
                    note: p.note.clone(),
                    updated_at: if p.updated_at > 0 {
                        p.updated_at
                    } else {
                        p.created.saturating_mul(1000)
                    },
                });
            }
        }
        let path = Self::book_path(book_id);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec(&combined) {
            let _ = hanstat::saver::write(&path, bytes);
        }
    }

    pub fn is_bookmarked(&self, book_id: &str, chapter: usize) -> bool {
        self.bookmarks
            .get(book_id)
            .is_some_and(|v| v.iter().any(|b| b.chapter == chapter))
    }

    pub fn toggle_bookmark(
        &mut self,
        book_id: &str,
        chapter: usize,
        label: String,
        excerpt: String,
    ) -> bool {
        let list = self.bookmarks.entry(book_id.to_owned()).or_default();
        if let Some(pos) = list.iter().position(|b| b.chapter == chapter) {
            let removed = list.remove(pos);
            let del_id = if removed.id.is_empty() {
                format!("bm-{}-{}", removed.chapter, removed.created)
            } else {
                removed.id
            };
            let mut ts = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
            ts.record_saved_item_deleted(
                book_id,
                &del_id,
                hanstat::android_lan_core::tombstones::now_unix_ms(),
            );
            let _ = ts.save();
            self.save_book(book_id);
            false
        } else {
            let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
            let now = now_ms / 1000;
            list.push(SavedItem {
                id: format!("bm-{chapter}-{now_ms}"),
                chapter,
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

    pub fn add_passage(&mut self, book_id: &str, chapter: usize, label: String, excerpt: String) {
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let now = now_ms / 1000;
        let list = self.passages.entry(book_id.to_owned()).or_default();
        list.insert(
            0,
            SavedItem {
                id: format!("ps-{chapter}-{now_ms}"),
                chapter,
                chapter_label: label,
                excerpt,
                note: String::new(),
                created: now,
                updated_at: now_ms,
            },
        );
        self.save_book(book_id);
    }

    pub fn remove_passage(&mut self, book_id: &str, idx: usize) {
        if let Some(list) = self.passages.get_mut(book_id)
            && idx < list.len()
        {
            let removed = list.remove(idx);
            let del_id = if removed.id.is_empty() {
                format!("ps-{}-{}", removed.chapter, removed.created)
            } else {
                removed.id
            };
            let mut ts = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
            ts.record_saved_item_deleted(
                book_id,
                &del_id,
                hanstat::android_lan_core::tombstones::now_unix_ms(),
            );
            let _ = ts.save();
            self.save_book(book_id);
        }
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

/// Search across a slice of chapters without an artificial hit cap
/// (safe to run off the UI thread with `Arc<Vec<ChapterView>>`).
pub fn search_chapters(chapters: &[crate::store::ChapterView], query: &str) -> Vec<SearchHit> {
    let q = norm_query(query);
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut chars: Vec<char> = Vec::new();
    let mut char_bytes: Vec<usize> = Vec::new();
    for (ci, ch) in chapters.iter().enumerate() {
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
            let found = find(&chars, &q, usize::MAX);
            for r in found {
                let rs = r.start as usize;
                let re = r.end as usize;
                let Some(&byte_start) = char_bytes.get(rs) else {
                    continue;
                };
                let Some(&byte_end) = char_bytes.get(re) else {
                    continue;
                };
                if byte_start >= byte_end {
                    continue;
                }
                let s = rs.saturating_sub(14);
                let e = (re + 28).min(chars.len());
                let mut snippet = String::with_capacity((e - s) * 3 + 6);
                if s > 0 {
                    snippet.push('…');
                }
                for &c in &chars[s..rs] {
                    snippet.push(c);
                }
                let match_start = snippet.len();
                for &c in &chars[rs..re] {
                    snippet.push(c);
                }
                let match_end = snippet.len();
                for &c in &chars[re..e] {
                    snippet.push(c);
                }
                if e < chars.len() {
                    snippet.push('…');
                }
                hits.push(SearchHit {
                    chapter: ci,
                    chapter_label: ch.label.clone(),
                    para_idx: pi,
                    byte_range: byte_start..byte_end,
                    snippet,
                    snippet_match_range: match_start..match_end,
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

static READER_JIEBA: OnceLock<Option<Segmenter>> = OnceLock::new();
static READER_JIEBA_WARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn reader_jieba() -> Option<&'static Segmenter> {
    READER_JIEBA
        .get_or_init(|| Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).ok())
        .as_ref()
}

/// Pre-warm the Jieba segmenter AND its lazy idiom/known-word tables on a background
/// thread so the user's first Chinese hover never stalls the UI thread (~90 ms).
pub fn prewarm_reader_jieba() {
    if let Some(seg) = reader_jieba() {
        let _ = seg.cut_many(&["测试一下"]);
    }
    READER_JIEBA_WARM.store(true, std::sync::atomic::Ordering::Release);
}

/// Return the character length of the segmented book word starting at `byte_start` in `para`
/// (0 if `byte_start` is not at the start of a real word). Used to offer unlisted/custom
/// entries when a word in the book is not present in any installed dictionary.
pub fn segmented_word_len_at(para: &str, byte_start: usize, korean: bool) -> usize {
    let Some(slice) = para.get(byte_start..) else {
        return 0;
    };
    let Some(first) = slice.chars().next() else {
        return 0;
    };
    if korean {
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
    // Never block the UI thread waiting for startup Jieba + idiom table initialization.
    if READER_JIEBA_WARM.load(std::sync::atomic::Ordering::Acquire)
        && let Some(Some(seg)) = READER_JIEBA.get()
    {
        let base_ptr = para.as_ptr() as usize;
        let toks = seg.cut_many(&[para]).into_iter().next().unwrap_or_default();
        for t in toks {
            let s0 = t.as_ptr() as usize - base_ptr;
            if s0 == byte_start && t.chars().any(hanstat::chars::is_han) {
                return t.chars().count();
            }
            if s0 > byte_start {
                break;
            }
        }
    }
    1
}

type MarkCacheKey = (u64, usize, u8, bool, usize, usize);
const MARK_CACHE_CAP: usize = 1024;

struct MarkLruCache {
    clock: u64,
    entries: HashMap<MarkCacheKey, (u64, std::sync::Arc<Vec<WordMark>>)>,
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
}

static WORD_MARK_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn word_mark_cache_rev() -> u64 {
    WORD_MARK_REV.load(std::sync::atomic::Ordering::Relaxed)
}

/// Clear the cached per-paragraph word marks (called when known words or user names change).
pub fn invalidate_word_mark_cache() {
    WORD_MARK_REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    MARK_CACHE.with(|c| c.borrow_mut().clear());
}

/// Compute word-status highlights for `rendered_text` using real word segmentation
/// (`hanstat::segment::Segmenter` Jieba for Chinese + token-joining up to 4 tokens for known
/// compounds, eojeol scanning for Korean) and skipping user-dictionary names.
/// Cached per paragraph in thread-local LRU storage for instant 120 FPS rendering.
pub fn compute_word_marks(
    rendered_text: &str,
    knowledge: &Knowledge,
    user_names: &HashSet<String>,
    mode: WordHighlightMode,
    lang: Lang,
) -> std::sync::Arc<Vec<WordMark>> {
    use std::hash::{Hash, Hasher};

    static EMPTY_MARKS: OnceLock<std::sync::Arc<Vec<WordMark>>> = OnceLock::new();
    // Japanese highlights come with its reader word features (J4).
    if mode == WordHighlightMode::Off || rendered_text.is_empty() || lang.is_ja() {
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
        lang.is_ko(),
        knowledge.words.len(),
        user_names.len(),
    );

    if let Some(hit) = MARK_CACHE.with(|c| c.borrow_mut().get(&key)) {
        return hit;
    }

    let is_name = |w: &str| -> bool {
        if user_names.contains(w) {
            return true;
        }
        if knowledge.fold && user_names.contains(&script::fold_t2s(w)) {
            return true;
        }
        false
    };

    let should_show = |status: Status| -> bool {
        match mode {
            WordHighlightMode::Off => false,
            WordHighlightMode::UnknownOnly => !status.is_known(),
            WordHighlightMode::ByAnkiStatus => !matches!(status, Status::Mature | Status::Listed),
        }
    };

    let mut out = Vec::new();

    if lang.is_ko() {
        // Segment Korean into contiguous Hangul/Hanja words.
        let mut start: Option<usize> = None;
        for (bi, ch) in rendered_text.char_indices() {
            let is_w = hanstat::korean::is_syllable(ch) || hanstat::chars::is_han(ch);
            if is_w {
                if start.is_none() {
                    start = Some(bi);
                }
            } else if let Some(s0) = start.take() {
                let tok = &rendered_text[s0..bi];
                if !is_name(tok) {
                    let st = knowledge.word(tok);
                    if should_show(st) {
                        out.push(WordMark {
                            byte_range: s0..bi,
                            status: st,
                        });
                    }
                }
            }
        }
        if let Some(s0) = start {
            let tok = &rendered_text[s0..];
            if !is_name(tok) {
                let st = knowledge.word(tok);
                if should_show(st) {
                    out.push(WordMark {
                        byte_range: s0..rendered_text.len(),
                        status: st,
                    });
                }
            }
        }
    } else if let Some(seg) = reader_jieba() {
        // Real Chinese word segmentation with Jieba, plus up to 4-token compound joining for
        // known words & user-dict character names (matching `src/reader/words.rs`).
        let base_ptr = rendered_text.as_ptr() as usize;
        let toks = seg
            .cut_many(&[rendered_text])
            .into_iter()
            .next()
            .unwrap_or_default();
        let spans: Vec<(usize, usize, &str)> = toks
            .into_iter()
            .map(|t| {
                let s0 = t.as_ptr() as usize - base_ptr;
                (s0, s0 + t.len(), t)
            })
            .collect();

        let mut i = 0usize;
        while i < spans.len() {
            let (s0, mut e0, first_tok) = spans[i];
            if !first_tok.chars().any(hanstat::chars::is_han) {
                i += 1;
                continue;
            }
            // Check if 2..=4 contiguous Han tokens form a known compound word or user-dict name.
            let mut best_join: Option<(usize, usize, Option<Status>)> = None;
            let mut joined = first_tok.to_owned();
            let mut n = 1usize;
            while n < 4 && i + n < spans.len() {
                let (ns, ne, ntok) = spans[i + n];
                if ns != e0 || !ntok.chars().any(hanstat::chars::is_han) {
                    break;
                }
                joined.push_str(ntok);
                e0 = ne;
                n += 1;
                if joined.chars().count() > 8 {
                    break;
                }
                if is_name(&joined) {
                    best_join = Some((n, e0, None));
                } else {
                    let st = knowledge.word(&joined);
                    if st != Status::NotInAnki {
                        best_join = Some((n, e0, Some(st)));
                    }
                }
            }

            if let Some((step, end_b, maybe_st)) = best_join {
                if let Some(st) = maybe_st
                    && should_show(st)
                {
                    out.push(WordMark {
                        byte_range: s0..end_b,
                        status: st,
                    });
                }
                i += step;
            } else {
                if !is_name(first_tok) {
                    let st = knowledge.word(first_tok);
                    if should_show(st) {
                        out.push(WordMark {
                            byte_range: s0..spans[i].1,
                            status: st,
                        });
                    }
                }
                i += 1;
            }
        }
    }

    let arc_out = std::sync::Arc::new(out);
    MARK_CACHE.with(|c| {
        c.borrow_mut().insert(key, std::sync::Arc::clone(&arc_out));
    });
    arc_out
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
            counted_pages: HashSet::new(),
            char_debt: 0,
            scroll_high_water: HashMap::new(),
            credited_finish: false,
            session_id: next_gpui_session_id(),
            session_flushed_book_id: None,
            flushed_by_day: std::collections::BTreeMap::new(),
            flushed_totals: hanstat::reading_stats::Day::default(),
            last_flush_at: now,
        }
    }

    pub fn reset(&mut self) {
        let auto_start = hanstat::reading_stats::with(|st| st.settings.auto_start);
        *self = Self::new_at(Instant::now(), auto_start);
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
        let valid_dt = dt > 0.0 && dt < 10.0;

        if tts_playing {
            if valid_dt {
                self.listen_secs += dt;
            }
            self.last_activity = now;
            self.idle_ticked_secs = 0.0;
            self.idle_paused = false;
            return;
        }

        if menus_open || peeking || self.paused {
            // Do not count menu/peek/paused time toward idle timeout so closing a panel
            // never triggers a spurious idle pause or trims earlier active reading.
            self.last_activity = now;
            self.idle_ticked_secs = 0.0;
            return;
        }

        if !self.idle_paused
            && idle_mins > 0
            && now.saturating_duration_since(self.last_activity).as_secs()
                >= u64::from(idle_mins) * 60
        {
            self.idle_paused = true;
            // Option A: rewind ONLY the exact seconds actually ticked since `last_activity`.
            let trim = self.idle_ticked_secs.min(self.active_secs);
            self.active_secs = (self.active_secs - trim).max(0.0);
            self.idle_ticked_secs = 0.0;
        }

        if !self.idle_paused && valid_dt {
            self.active_secs += dt;
            self.idle_ticked_secs += dt;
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
    #[allow(dead_code)]
    pub fn load() -> Self {
        ReaderPrefs::load().bottom_bar
    }

    pub fn save(&self) {
        let mut prefs = ReaderPrefs::load();
        prefs.bottom_bar = *self;
        prefs.save();
    }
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
    pub ko_serif: Option<String>,
    pub ko_sans: Option<String>,
    pub ja_serif: Option<String>,
    pub ja_sans: Option<String>,
    pub ja_kai: Option<String>,
    pub sans_default: bool,
    /// Normal body weight, remembered independently per canonical font family name.
    pub body_weights: std::collections::BTreeMap<String, u16>,
    pub size: f32,
    pub line_spacing: f32,
    pub paragraph_spacing: Option<f32>,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    pub margins: f32,
    pub page_width: Option<f32>,
    pub page_height: Option<f32>,
    pub spread: bool,
    pub vertical: bool,
    pub mouse_wheel: bool,
    pub click_margins: bool,
    pub bottom_bar: BottomBarConfig,
    pub vn: crate::vn::VnSettings,
    pub theme: String,
    pub search_keep_open: bool,
    /// 简/繁 switch: Taiwan's official forms (臺, 祕, 瞭解) instead of the common ones (台, 秘, 了解).
    pub official_forms: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ReaderPrefs {
    fn default() -> Self {
        Self {
            serif: None,
            sans: None,
            kai: None,
            ko_serif: None,
            ko_sans: None,
            ja_serif: None,
            ja_sans: None,
            ja_kai: None,
            sans_default: false,
            body_weights: std::collections::BTreeMap::new(),
            size: 20.0,
            line_spacing: 1.75,
            paragraph_spacing: None,
            squeeze_punct: true,
            latin_gap: true,
            margins: 1.0,
            page_width: None,
            page_height: None,
            spread: true,
            vertical: false,
            mouse_wheel: true,
            click_margins: true,
            bottom_bar: BottomBarConfig::default(),
            vn: crate::vn::VnSettings::default(),
            theme: "catppuccin-mocha".to_owned(),
            search_keep_open: false,
            official_forms: false,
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
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .unwrap_or_default()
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
    /// The text and its start margin in px (字下げ, Japanese books).
    Heading(String, f32),
    Rule,
    Image {
        path: String,
        fit_page: bool,
    },
    Paragraph {
        text: String,
        para_idx: usize,
        /// Starting UTF-8 byte offset of `text` inside `chapter.paragraphs[para_idx]`.
        byte_offset: usize,
        indent: bool,
        uncounted: bool,
        spoiler: bool,
    },
}

/// One paginated page inside a chapter, with exact character counts for stats.
#[derive(Clone, Debug)]
pub struct PageSlice {
    pub items: Vec<PageItem>,
    pub chars_before: u64,
    pub chars_on_page: u64,
}

/// Count the characters `lang` counts in `s` (Han, Hangul syllables, kana
/// and kanji), matching `hanstat_reading_core::tree::counted` and Library analysis.
pub fn count_counted_chars(s: &str, lang: Lang) -> u64 {
    s.chars()
        .filter(|&c| hanstat_reading_core::tree::counted(lang, c))
        .count() as u64
}

fn char_width_em(c: char) -> f32 {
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

fn estimate_wrapped_lines(text: &str, indent_em: f32, content_w: f32, font_size: f32) -> usize {
    let max_em = (content_w / font_size.max(8.0)).max(8.0);
    let mut lines = 1usize;
    let mut cur_em = indent_em;
    for ch in text.chars() {
        if ch == '\n' {
            lines += 1;
            cur_em = 0.0;
            continue;
        }
        let w = char_width_em(ch);
        if cur_em + w > max_em && cur_em > 0.0 {
            lines += 1;
            cur_em = w;
        } else {
            cur_em += w;
        }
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
) -> (String, String) {
    if max_lines == 0 {
        return (String::new(), text.to_owned());
    }
    let max_em = (content_w / font_size.max(8.0)).max(8.0);
    let mut lines = 1usize;
    let mut cur_em = indent_em;
    let mut split_byte = text.len();

    for (bi, ch) in text.char_indices() {
        if ch == '\n' {
            lines += 1;
            cur_em = 0.0;
            if lines > max_lines {
                split_byte = bi;
                break;
            }
            continue;
        }
        let w = char_width_em(ch);
        if cur_em + w > max_em && cur_em > 0.0 {
            lines += 1;
            cur_em = w;
            if lines > max_lines {
                split_byte = bi;
                break;
            }
        } else {
            cur_em += w;
        }
    }

    if split_byte == text.len() {
        return (text.to_owned(), String::new());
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

/// Paginate a chapter into pages sized cleanly to `(content_w, content_h)` so
/// every page fills the full viewport height without vertical scrollbars.
pub fn paginate_chapter(
    chapter: &ChapterView,
    lang: Lang,
    content_w: f32,
    content_h: f32,
    font_size: f32,
    line_height_mult: f32,
    paragraph_spacing: Option<f32>,
) -> Vec<PageSlice> {
    let line_h = (font_size * line_height_mult).max(16.0);
    let para_gap = paragraph_spacing
        .unwrap_or_else(|| (font_size * 0.65).clamp(10.0, 20.0))
        .clamp(0.0, 64.0);
    let usable_h = content_h.max(line_h * 4.0);
    let usable_w = content_w.max(220.0);

    let mut pages: Vec<PageSlice> = Vec::new();
    let mut cur_items: Vec<PageItem> = Vec::new();
    let mut cur_h = 0.0_f32;
    let mut cur_chars = 0u64;
    let mut total_before = 0u64;

    let flush_page = |pages: &mut Vec<PageSlice>,
                      cur_items: &mut Vec<PageItem>,
                      cur_h: &mut f32,
                      cur_chars: &mut u64,
                      total_before: &mut u64| {
        if !cur_items.is_empty() {
            pages.push(PageSlice {
                items: std::mem::take(cur_items),
                chars_before: *total_before,
                chars_on_page: *cur_chars,
            });
            *total_before += *cur_chars;
            *cur_chars = 0;
            *cur_h = 0.0;
        }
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
        cur_items.push(PageItem::ChapterTitle(header.to_owned()));
        cur_h += title_h + para_gap;
    }

    // A Japanese book is set as the book says: its margins, indents and page
    // breaks. Chinese and Korean keep the reader's own two-em indent.
    let own_layout = lang.is_ja();
    for (bi, blk) in chapter.blocks.iter().enumerate() {
        if own_layout && !cur_items.is_empty() && chapter.page_breaks.binary_search(&bi).is_ok() {
            flush_page(
                &mut pages,
                &mut cur_items,
                &mut cur_h,
                &mut cur_chars,
                &mut total_before,
            );
        }
        match blk {
            ChapterBlock::Rule => {
                let rh = 20.0;
                if !cur_items.is_empty() && cur_h + rh > usable_h {
                    flush_page(
                        &mut pages,
                        &mut cur_items,
                        &mut cur_h,
                        &mut cur_chars,
                        &mut total_before,
                    );
                }
                cur_items.push(PageItem::Rule);
                cur_h += rh + para_gap;
            }
            ChapterBlock::Heading {
                text,
                uncounted,
                start_em,
            } => {
                let start = if own_layout {
                    start_em * font_size
                } else {
                    0.0
                };
                let lines = estimate_wrapped_lines(
                    text,
                    0.0,
                    (usable_w - start).max(font_size * 4.0),
                    font_size + 3.0,
                );
                let hh = lines as f32 * (font_size + 3.0) * 1.35 + 14.0;
                if !cur_items.is_empty() && cur_h + hh + line_h * 2.0 > usable_h {
                    flush_page(
                        &mut pages,
                        &mut cur_items,
                        &mut cur_h,
                        &mut cur_chars,
                        &mut total_before,
                    );
                }
                cur_items.push(PageItem::Heading(text.clone(), start));
                cur_h += hh + para_gap;
                if !*uncounted {
                    cur_chars += count_counted_chars(text, lang);
                }
            }
            ChapterBlock::Image { path, fit_page } => {
                let img_h = if *fit_page {
                    (usable_h * 0.82).min(540.0)
                } else {
                    (usable_h * 0.55).min(380.0)
                };
                if !cur_items.is_empty() && cur_h + img_h > usable_h {
                    flush_page(
                        &mut pages,
                        &mut cur_items,
                        &mut cur_h,
                        &mut cur_chars,
                        &mut total_before,
                    );
                }
                cur_items.push(PageItem::Image {
                    path: path.clone(),
                    fit_page: *fit_page,
                });
                cur_h += img_h + para_gap;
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
                    if !cur_items.is_empty() && cur_h + sh > usable_h {
                        flush_page(
                            &mut pages,
                            &mut cur_items,
                            &mut cur_h,
                            &mut cur_chars,
                            &mut total_before,
                        );
                    }
                    cur_items.push(PageItem::Paragraph {
                        text: text.to_owned(),
                        para_idx: *para_idx,
                        byte_offset: 0,
                        indent: false,
                        uncounted: *uncounted,
                        spoiler: true,
                    });
                    cur_h += sh + para_gap;
                    continue;
                }

                let mut remaining = text.to_owned();
                let mut cur_byte_offset = 0usize;
                let mut indent = true;
                let (first_em, usable_w) = if own_layout {
                    let l = chapter.layout_of(*para_idx);
                    (
                        chapter.ja_indent_em(*para_idx),
                        (usable_w - (l.start_em + l.end_em) * font_size).max(font_size * 4.0),
                    )
                } else {
                    (2.04, usable_w)
                };
                let indent_em = |indent: bool| if indent { first_em } else { 0.0 };
                while !remaining.is_empty() {
                    let lines_needed =
                        estimate_wrapped_lines(&remaining, indent_em(indent), usable_w, font_size);
                    let needed_h = lines_needed as f32 * line_h;
                    if cur_h + needed_h <= usable_h {
                        if !*uncounted {
                            cur_chars += count_counted_chars(&remaining, lang);
                        }
                        cur_items.push(PageItem::Paragraph {
                            text: remaining,
                            para_idx: *para_idx,
                            byte_offset: cur_byte_offset,
                            indent,
                            uncounted: *uncounted,
                            spoiler: false,
                        });
                        cur_h += needed_h + para_gap;
                        break;
                    }

                    let avail_h = usable_h - cur_h;
                    let avail_lines = (avail_h / line_h).floor() as usize;
                    if avail_lines >= 2 {
                        let (head, tail) = split_paragraph_for_lines(
                            &remaining,
                            indent_em(indent),
                            avail_lines,
                            usable_w,
                            font_size,
                        );
                        if !head.is_empty() {
                            if !*uncounted {
                                cur_chars += count_counted_chars(&head, lang);
                            }
                            cur_items.push(PageItem::Paragraph {
                                text: head,
                                para_idx: *para_idx,
                                byte_offset: cur_byte_offset,
                                indent,
                                uncounted: *uncounted,
                                spoiler: false,
                            });
                            flush_page(
                                &mut pages,
                                &mut cur_items,
                                &mut cur_h,
                                &mut cur_chars,
                                &mut total_before,
                            );
                            cur_byte_offset += remaining.len().saturating_sub(tail.len());
                            remaining = tail;
                            indent = false;
                            continue;
                        }
                    }

                    if !cur_items.is_empty() {
                        flush_page(
                            &mut pages,
                            &mut cur_items,
                            &mut cur_h,
                            &mut cur_chars,
                            &mut total_before,
                        );
                    } else {
                        // Safety: single page can't fit full paragraph, take max lines for full page
                        let full_lines = (usable_h / line_h).floor().max(1.0) as usize;
                        let (head, tail) = split_paragraph_for_lines(
                            &remaining,
                            indent_em(indent),
                            full_lines,
                            usable_w,
                            font_size,
                        );
                        if !*uncounted {
                            cur_chars += count_counted_chars(&head, lang);
                        }
                        cur_items.push(PageItem::Paragraph {
                            text: head,
                            para_idx: *para_idx,
                            byte_offset: cur_byte_offset,
                            indent,
                            uncounted: *uncounted,
                            spoiler: false,
                        });
                        flush_page(
                            &mut pages,
                            &mut cur_items,
                            &mut cur_h,
                            &mut cur_chars,
                            &mut total_before,
                        );
                        cur_byte_offset += remaining.len().saturating_sub(tail.len());
                        remaining = tail;
                        indent = false;
                    }
                }
            }
        }
    }

    flush_page(
        &mut pages,
        &mut cur_items,
        &mut cur_h,
        &mut cur_chars,
        &mut total_before,
    );

    if pages.is_empty() {
        pages.push(PageSlice {
            items: vec![PageItem::ChapterTitle(chapter.label.clone())],
            chars_before: 0,
            chars_on_page: 0,
        });
    }
    pages
}

/// Find the paginated page index containing `(para_idx, byte_offset)`.
pub fn find_page_for_para_byte(
    pages: &[PageSlice],
    para_idx: usize,
    byte_offset: usize,
) -> Option<usize> {
    let mut fallback: Option<usize> = None;
    for (pi, page) in pages.iter().enumerate() {
        for item in &page.items {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        // Chinese ignores the book's breaks and margins, as before.
        ch.paragraphs[0] = "汉字的句子。".into();
        let zh = paginate_chapter(&ch, Lang::Zh, 640.0, 560.0, 20.0, 1.75, None);
        assert_eq!(zh.len(), 1);
    }
}
